//! Turns a timetable into the moves a train can make on the train routes.
//!
//! A trip is a graph. Its nodes are places where the train may be when it asks
//! for the next route: tracks where it stops, and signals it passes on the way.
//! A move is one train route from a node to another. Node 0 is the home track.

use crate::lang::pick;
use crate::tr;
use std::collections::BTreeSet;

use crate::plan::{Plan, Side, Train};
use crate::routes::{Route, Tracks};

#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    /// Index of the train route.
    pub route: usize,
    /// Direction of the locomotive.
    pub forward: bool,
    pub to: usize,
    /// Sections that must not be used by anybody else.
    pub sections: BTreeSet<usize>,
    /// Those of them that lie beyond the end of the route. The train turns there above
    /// a switch, so it stops later than elsewhere, see `Route::clearance`.
    pub beyond: BTreeSet<usize>,
}

impl Move {
    pub fn new(index: usize, route: &Route, forward: bool, to: usize) -> Move {
        Move {
            route: index,
            forward,
            to,
            sections: Self::sections_of(route),
            beyond: BTreeSet::new(),
        }
    }

    fn sections_of(route: &Route) -> BTreeSet<usize> {
        let parts = route.parts[usize::from(route.approach)..].iter();
        parts
            .flat_map(|p| std::iter::once(p.section).chain(p.crossings.clone()))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The stop where the train stands, or the last one it left.
    pub stop: usize,
    /// False = the train only passes and needs the next route at once.
    pub standing: bool,
    pub section: usize,
    /// Signal in front of the train.
    pub signal: Option<usize>,
    /// Direction of the locomotive on arrival.
    pub forward: bool,
    /// Possible continuations, the preferred one first.
    pub moves: Vec<Move>,
    /// How many moves the train needs to get home.
    pub distance: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trip {
    pub nodes: Vec<Node>,
}

/// Place reached while looking for the way to the next stop.
struct Way {
    section: usize,
    signal: Option<usize>,
    forward: bool,
    depth: usize,
    /// Previous place and the route from there.
    links: Vec<(usize, usize)>,
}

struct Builder<'a> {
    train: &'a Train,
    plan: &'a Plan,
    tracks: &'a Tracks,
    stops: Vec<Vec<usize>>,
    nodes: Vec<Node>,
    /// Tracks of every stop that the train can get to.
    reached: Vec<BTreeSet<usize>>,
    /// How the train comes home: signal in front of it, direction.
    arrivals: Vec<(Option<usize>, bool)>,
}

impl Trip {
    pub fn from_nodes(mut nodes: Vec<Node>, plan: &Plan, tracks: &Tracks) -> Self {
        for n in 0..nodes.len() {
            let mut moves = std::mem::take(&mut nodes[n].moves);
            for m in &mut moves {
                let (route, place) = (&tracks.routes[m.route], &nodes[m.to]);
                // the moves of this very node are out, but nobody turns where he has started
                let backs = place.moves.iter().filter(|b| b.forward != place.forward);
                let mut backs = backs.map(|b| &tracks.routes[b.route]);
                let above = place.standing && backs.any(|b| route.clearance(b, plan).is_some());
                if let Some(signal) = place.signal.filter(|_| above) {
                    m.beyond = tracks.behind_signal(signal);
                    m.beyond.retain(|s| !m.sections.contains(s));
                    m.sections.extend(&m.beyond);
                }
            }
            nodes[n].moves = moves;
        }
        Trip { nodes }
    }

    /// Err = what is wrong with the timetable, for the user.
    pub fn new(train: &Train, plan: &Plan, tracks: &Tracks) -> Result<Self, String> {
        train.validate()?;
        let section = |sensor: u16| {
            plan.section_with(sensor).ok_or_else(|| {
                tr!(
                    "section {sensor} is not in the plan any more",
                    "úsek {sensor} už v plánu není",
                    "Abschnitt {sensor} ist nicht mehr im Gleisplan"
                )
            })
        };
        let stops = train
            .stops
            .iter()
            .map(|s| s.tracks.iter().map(|t| section(t.sensor)).collect())
            .collect::<Result<Vec<Vec<usize>>, _>>()?;
        let mut b = Builder {
            nodes: vec![Node {
                stop: 0,
                standing: true,
                section: stops[0][0],
                signal: None,
                forward: train.forward,
                moves: vec![],
                distance: 0,
            }],
            reached: vec![BTreeSet::new(); stops.len()],
            arrivals: vec![],
            train,
            plan,
            tracks,
            stops,
        };
        let mut next = 0;
        while next < b.nodes.len() {
            if b.nodes[next].standing {
                b.leave(next)?;
            }
            next += 1;
        }
        b.check()?;
        Ok(b.finish())
    }

    /// Moves that end at the node, and the nodes where they start.
    pub fn moves_to(&self, node: usize) -> impl Iterator<Item = (usize, &Move)> {
        let all = self.nodes.iter().enumerate();
        all.flat_map(|(i, n)| n.moves.iter().map(move |m| (i, m)))
            .filter(move |(_, m)| m.to == node)
    }

    /// One round by the preferred ways: moves and the stops where they end.
    pub fn round(&self) -> Vec<(&Move, Option<usize>)> {
        let mut out = vec![];
        let mut node = 0;
        while let Some(m) = self.nodes[node].moves.first() {
            node = m.to;
            let to = &self.nodes[node];
            out.push((m, to.standing.then_some(to.stop)));
            if node == 0 || out.len() > self.nodes.len() {
                break;
            }
        }
        out
    }

    /// Sections the train may use, in the order in which it gets there.
    pub fn sections(&self) -> Vec<usize> {
        let mut out: Vec<usize> = vec![];
        for n in &self.nodes {
            let all = n.moves.iter().flat_map(|m| &m.sections);
            for &s in std::iter::once(&n.section).chain(all) {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out
    }
}

impl Builder<'_> {
    /// Adds the shortest ways from a stop to every track of the next one.
    fn leave(&mut self, n: usize) -> Result<(), String> {
        let node = self.nodes[n].clone();
        let goal = (node.stop + 1) % self.stops.len();
        let goals = self.stops[goal].clone();
        let side = self.train.stops[node.stop].departure;
        let fits = |r: &Route| {
            let left = self.plan.signals[r.signal].left;
            let side = match side {
                Side::Any => true,
                Side::Left => left,
                Side::Right => !left,
            };
            side && r.start == node.section
        };
        let mut ways = vec![Way {
            section: node.section,
            signal: node.signal,
            forward: node.forward,
            depth: 0,
            links: vec![],
        }];
        let mut i = 0;
        while i < ways.len() {
            let (from, forward, depth) = (ways[i].signal, ways[i].forward, ways[i].depth + 1);
            let end = i > 0 && (from.is_none() || goals.contains(&ways[i].section));
            for (r, route) in self.tracks.routes.iter().enumerate() {
                let starts = if i == 0 {
                    fits(route)
                } else {
                    from == Some(route.signal)
                };
                if end || !starts || self.plan.sections[route.target].sensor.is_none() {
                    continue;
                }
                // leaving a stop towards another signal means going back
                let turns = i == 0 && n > 0 && from != Some(route.signal);
                let forward = forward != turns;
                let place = (route.target, route.end_signal, forward);
                let known = ways[1..]
                    .iter()
                    .position(|w| (w.section, w.signal, w.forward) == place);
                match known.map(|x| &mut ways[x + 1]) {
                    Some(w) if w.depth == depth => w.links.push((i, r)),
                    Some(_) => {}
                    None => ways.push(Way {
                        section: place.0,
                        signal: place.1,
                        forward,
                        depth,
                        links: vec![(i, r)],
                    }),
                }
            }
            i += 1;
        }
        let mut used = vec![];
        for g in &goals {
            let found = |w: &&Way| w.depth > 0 && w.section == *g;
            let Some(depth) = ways.iter().filter(found).map(|w| w.depth).min() else {
                continue;
            };
            self.reached[goal].insert(*g);
            used.extend(
                (1..ways.len()).filter(|&w| ways[w].section == *g && ways[w].depth == depth),
            );
        }
        if used.is_empty() {
            let side = match side {
                Side::Any => "",
                Side::Left => pick(" to the left", " doleva", " nach links"),
                Side::Right => pick(" to the right", " doprava", " nach rechts"),
            };
            let turn = self.turning_place(&ways, &goals);
            let goals: Vec<String> = goals.iter().map(|&g| self.plan.section_name(g)).collect();
            let why = tr!(
                "there is no way without a stop from track {}{side} to {}",
                "z koleje {}{side} se bez zastavení nedá dojet na {}",
                "von Gleis {}{side} führt kein Weg ohne Halt nach {}",
                self.plan.section_name(node.section),
                goals.join(", ")
            );
            return Err(match turn.map(|s| self.plan.section_name(s)) {
                None => why,
                Some(turn) => tr!(
                    "{why}. The train can turn on {turn}: add a stop there that waits 0 s",
                    "{why}. Vlak se může otočit na {turn}: přidejte tam zastávku s čekáním 0 s",
                    "{why}. Der Zug kann auf {turn} wenden: Fügen Sie dort einen Halt mit 0 s Wartezeit ein"
                ),
            });
        }
        // from the goals back to the start
        let mut place = 0;
        while place < used.len() {
            for &(from, _) in &ways[used[place]].links {
                if from > 0 && !used.contains(&from) {
                    used.push(from);
                }
            }
            place += 1;
        }
        for w in used {
            let way = &ways[w];
            let to = if !goals.contains(&way.section) {
                self.node(node.stop, false, way)
            } else if goal > 0 {
                self.node(goal, true, way)
            } else {
                self.arrivals.push((way.signal, way.forward));
                0
            };
            for &(from, route) in &way.links {
                let from = match from {
                    0 => n,
                    f => self.node(node.stop, false, &ways[f]),
                };
                let m = Move::new(route, &self.tracks.routes[route], way.forward, to);
                if !self.nodes[from].moves.contains(&m) {
                    self.nodes[from].moves.push(m);
                }
            }
        }
        Ok(())
    }

    /// The first place on the ways from which the train gets to the goals when it turns.
    fn turning_place(&self, ways: &[Way], goals: &[usize]) -> Option<usize> {
        let back = |w: &&Way| {
            let mut all = self.tracks.routes.iter();
            all.any(|r| {
                let turns = r.start == w.section && Some(r.signal) != w.signal;
                turns && goals.contains(&r.target)
            })
        };
        ways[1..].iter().find(back).map(|w| w.section)
    }

    /// Finds or adds a node.
    fn node(&mut self, stop: usize, standing: bool, w: &Way) -> usize {
        let place = (stop, standing, w.section, w.signal, w.forward);
        let known = self.nodes.iter().skip(1);
        let mut known =
            known.map(|n| (n.stop, n.standing, n.section, n.signal, n.forward) == place);
        if let Some(i) = known.position(|same| same) {
            return i + 1;
        }
        self.nodes.push(Node {
            stop,
            standing,
            section: w.section,
            signal: w.signal,
            forward: w.forward,
            moves: vec![],
            distance: usize::MAX,
        });
        self.nodes.len() - 1
    }

    fn check(&self) -> Result<(), String> {
        for (k, stop) in self.stops.iter().enumerate() {
            if let Some(&s) = stop.iter().find(|s| !self.reached[k].contains(s)) {
                return Err(tr!(
                    "there is no way to track {} from the previous stop",
                    "na kolej {} se z předchozí zastávky nedá dojet",
                    "vom vorigen Halt führt kein Weg nach Gleis {}",
                    self.plan.section_name(s)
                ));
            }
        }
        let signals = || {
            let moves = self.nodes[0].moves.iter();
            moves.map(|m| self.tracks.routes[m.route].signal)
        };
        let left = |s: usize| self.plan.signals[s].left;
        if signals().any(left) && !signals().all(left) {
            return Err(tr!(
                "choose the side to which the train leaves its home track",
                "vyberte, na kterou stranu vlak z výchozí koleje odjíždí",
                "wählen Sie, nach welcher Seite der Zug vom Heimatgleis abfährt"
            ));
        }
        for &(signal, forward) in &self.arrivals {
            if signals().any(|s| (forward == (signal == Some(s))) != self.train.forward) {
                return Err(tr!(
                    "the train would come home facing the other way than it left",
                    "vlak by se domů vrátil otočený opačně, než odjel",
                    "der Zug käme andersherum nach Hause, als er abgefahren ist"
                ));
            }
        }
        Ok(())
    }

    /// Order of the tracks as the user wants them; a passed signal leads to the best one.
    fn rank(&self, n: usize) -> usize {
        let node = &self.nodes[n];
        if node.standing {
            let tracks = &self.stops[node.stop];
            return tracks.iter().position(|&s| s == node.section).unwrap_or(0);
        }
        let next = node.moves.iter().filter(|m| m.to != n);
        next.map(|m| self.rank(m.to)).min().unwrap_or(usize::MAX)
    }

    fn finish(mut self) -> Trip {
        for n in 0..self.nodes.len() {
            let mut moves = std::mem::take(&mut self.nodes[n].moves);
            moves.sort_by_cached_key(|m| {
                let r = &self.tracks.routes[m.route];
                (self.rank(m.to), r.diverging(), r.parts.len())
            });
            self.nodes[n].moves = moves;
        }
        loop {
            let mut changed = false;
            for n in 1..self.nodes.len() {
                let next = self.nodes[n].moves.iter();
                let nearest = next.map(|m| self.nodes[m.to].distance).min();
                let distance = nearest.unwrap_or(usize::MAX).saturating_add(1);
                if distance < self.nodes[n].distance {
                    self.nodes[n].distance = distance;
                    changed = true;
                }
            }
            if !changed {
                return Trip::from_nodes(self.nodes, self.plan, self.tracks);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Section, Signal, Stop, StopTrack, Switch, SwitchSymbol};

    fn default() -> (Plan, Tracks) {
        let p = Plan::test();
        let t = Tracks::new(&p);
        (p, t)
    }

    fn trip(address: u16, change: impl Fn(&mut Train)) -> Result<(Plan, Tracks, Trip), String> {
        let (p, t) = default();
        let mut train = p
            .trains
            .iter()
            .find(|t| t.address == address)
            .unwrap()
            .clone();
        change(&mut train);
        let trip = Trip::new(&train, &p, &t)?;
        Ok((p, t, trip))
    }

    /// Sensors on the way when the train always takes its preferred move.
    fn way(address: u16) -> Vec<Vec<u16>> {
        let (p, t, trip) = trip(address, |_| {}).unwrap();
        let mut out = vec![];
        let mut n = 0;
        loop {
            let m = &trip.nodes[n].moves[0];
            let r = &t.routes[m.route];
            let parts = r.parts[usize::from(r.approach)..].iter();
            out.push(
                parts
                    .map(|x| p.sections[x.section].sensor.unwrap())
                    .collect(),
            );
            n = m.to;
            if n == 0 {
                return out;
            }
        }
    }

    #[test]
    fn all_default_trains_have_a_way() {
        let (p, t) = default();
        assert_eq!(p.trains.len(), 16);
        for train in &p.trains {
            let trip = Trip::new(train, &p, &t);
            let trip = trip.unwrap_or_else(|e| panic!("{}: {e}", p.loco_name(train.address)));
            assert!(trip
                .nodes
                .iter()
                .all(|n| !n.moves.is_empty() && n.distance < 20));
            assert_eq!(trip.nodes.iter().filter(|n| n.distance == 0).count(), 1);
        }
    }

    #[test]
    fn ways_match_the_scripts() {
        // Train 11 circles: Lipova 1 - Bukova 1 - Lipova 1
        assert_eq!(
            way(11),
            [vec![15, 29, 31], vec![1, 11], vec![25, 24, 27], vec![34, 5]]
        );
        // Train 16 runs the other way round
        let railjet = way(16);
        assert_eq!(railjet[0].last(), Some(&23));
        assert_eq!(railjet[1].last(), Some(&10));
        assert_eq!(railjet[3].last(), Some(&3));
        // Train 14 shunts between 4K and 4
        let arriva: Vec<u16> = way(14).iter().map(|x| *x.last().unwrap()).collect();
        assert_eq!(arriva, [3, 31, 12, 27, 3, 8]);
    }

    #[test]
    fn direction_of_the_locomotive() {
        // Train 1 reverses in Dubová and Lipova, and comes home as it left
        let (_, t, trip) = trip(1, |_| {}).unwrap();
        let mut n = 0;
        let mut turns = vec![];
        loop {
            let m = &trip.nodes[n].moves[0];
            if n > 0 && m.forward != trip.nodes[n].forward {
                turns.push(trip.nodes[n].section);
                assert_ne!(trip.nodes[n].signal, Some(t.routes[m.route].signal));
            }
            n = m.to;
            if n == 0 {
                break;
            }
        }
        assert!(turns.len() % 2 == 1, "{turns:?}: home track is a dead end");
    }

    #[test]
    fn preferred_track_first() {
        let (p, _, trip) = trip(10, |_| {}).unwrap();
        // the line signal before Lipova leads to 2, 4, 3, 5, 1
        let before = trip.nodes.iter().find(|n| !n.standing).unwrap();
        let mut order: Vec<u16> = vec![];
        for m in &before.moves {
            let s = p.sections[trip.nodes[m.to].section].sensor.unwrap();
            if !order.contains(&s) {
                order.push(s);
            }
        }
        assert_eq!(order, [4, 3, 6, 7, 5]);
    }

    #[test]
    fn mistakes_are_explained() {
        let fails = |address, text: &str, change: &dyn Fn(&mut Train)| {
            let e = trip(address, change).err().unwrap_or_default();
            assert!(e.contains(text), "{text}: {e}");
        };
        // the buffer stop is on the right
        fails(1, "to the right", &|t| t.stops[0].departure = Side::Right);
        fails(11, "is not in the plan", &|t| {
            t.stops[1].tracks[0].sensor = 999
        });
    }

    /// Track with a balloon loop at its end.
    #[test]
    fn train_must_not_come_home_reversed() {
        let section = |n, line: &[[f64; 2]]| Section {
            sensor: Some(n),
            lines: vec![line.to_vec()],
            ..Section::default()
        };
        let signal = |x, y, left| Signal {
            name: format!("{x}"),
            x,
            y,
            left,
            ..Signal::default()
        };
        let symbol = SwitchSymbol {
            x: 100.0,
            right: true,
            down: true,
            ..SwitchSymbol::default()
        };
        let stop = |sensor| Stop {
            tracks: vec![StopTrack { sensor, time: 1.0 }],
            departure: Side::Any,
            wait: 1.0,
            departs: None,
        };
        let p = Plan {
            sections: vec![
                section(1, &[[0.0, 0.0], [100.0, 0.0]]),
                section(
                    2,
                    &[
                        [100.0, 0.0],
                        [200.0, 0.0],
                        [260.0, 60.0],
                        [200.0, 120.0],
                        [140.0, 80.0],
                        [100.0, 0.0],
                    ],
                ),
            ],
            switches: vec![Switch {
                address: 200,
                symbols: vec![symbol],
                ..Switch::default()
            }],
            signals: vec![signal(80.0, 0.0, false), signal(120.0, 40.0, true)],
            ..Plan::default()
        };
        let t = Tracks::new(&p);
        assert!(t.problems.is_empty(), "{:?}", t.problems);
        let mut train = Train {
            address: 1,
            stops: vec![stop(1), stop(2)],
            forward: true,
            station_speed: 40,
            line_speed: 60,
            functions: vec![],
            give_way: 0,
            every: 60,
        };
        let e = Trip::new(&train, &p, &t).unwrap_err();
        assert!(e.contains("facing the other way"), "{e}");
        // two rounds bring it home as it left
        train.stops.extend(train.stops.clone());
        let e = Trip::new(&train, &p, &t);
        assert_eq!(e.map(|t| t.nodes.len()), Ok(4));
    }

    /// The way back leads over the switch that the train has just passed, so it has to turn on
    /// the line. The section beyond is then kept free.
    #[test]
    fn turning_above_a_switch() {
        let p = Plan::test();
        let t = Tracks::new(&p);
        let stop = |sensor, departure| Stop {
            tracks: vec![StopTrack { sensor, time: 3.0 }],
            departure,
            wait: 0.0,
            departs: None,
        };
        let mut train = p.trains[0].clone();
        train.stops = vec![stop(21, Side::Left), stop(39, Side::Left)];
        let e = Trip::new(&train, &p, &t).unwrap_err();
        let turn = p.section_name(p.section_with(17).unwrap());
        assert!(e.contains(&format!("can turn on {turn}")), "{e}");
        train.stops.insert(1, stop(17, Side::Right));
        train.stops.push(stop(17, Side::Right));
        let trip = Trip::new(&train, &p, &t).unwrap();
        let next = p.section_with(14).unwrap();
        let moves = trip.nodes.iter().flat_map(|n| &n.moves);
        let kept = moves.filter(|m| m.beyond.contains(&next)).count();
        assert_eq!(kept, 2, "{trip:?}");
    }
}
