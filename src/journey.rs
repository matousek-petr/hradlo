//! A journey: the user sends a train to a track, once and without a timetable.
//!
//! The way is found from the track where the train stands over the points chosen
//! by the user; the last one is the destination. It is one fixed way, exactly
//! the one shown before the start. It becomes a [`Trip`] whose node 0 is the
//! destination, so the train is driven like one coming home by its timetable.

use crate::lang::pick;
use crate::tr;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use serde::{Deserialize, Serialize};

use crate::loconet::LAST_FUNCTION;
use crate::plan::{Plan, Side, Stop, StopTrack, Train};
use crate::routes::{Route, Tracks};
use crate::trips::{Move, Node, Trip};

/// Node of the trip where the train starts.
pub const START: usize = 1;
/// Stopping time on a track nobody knows yet; rather short.
pub const USUAL_TIME: f64 = 3.0;
const MAX_POINTS: usize = 40;
/// Turning somewhere is worth a way longer by this many routes.
const TURN: usize = 3;
/// And this much more on a track with a buffer stop: a long train may not fit there.
const TURN_AT_BUFFER: usize = 2;
/// Shunting is there only for the turn, so it costs much less than elsewhere.
const TURN_BEHIND_SIGNAL: usize = 1;
/// A train may turn above a switch only when it has to clear at most this part of the section,
/// so that some of the track is left in front of it.
const CLEARANCE: f64 = 0.5;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Journey {
    pub address: u16,
    /// Sensor of the track where the train stands.
    pub from: u16,
    /// Tracks on the way, the last one is the destination.
    pub points: Vec<Point>,
    /// Side to which the train leaves, as seen on the plan.
    #[serde(default)]
    pub departure: Side,
    /// The front of the locomotive points left on the plan; None = not known.
    #[serde(default)]
    pub faces_left: Option<bool>,
    /// Sensors of sections to keep away from, because something stood there when
    /// the way was chosen; None = not looked at yet.
    #[serde(default)]
    pub avoid: Option<Vec<u16>>,
    /// Percent of full speed, as in a timetable.
    pub station_speed: u8,
    pub line_speed: u8,
    #[serde(default)]
    pub functions: Vec<u8>,
    /// The train may go only behind a signal, turn there and come back, see
    /// `Route::shunting`, or turn just behind a switch and go back over it the other way.
    /// Otherwise it goes around.
    #[serde(default)]
    pub shunting: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub sensor: u16,
    /// Stop here and go back, even if the train could go on.
    #[serde(default)]
    pub turn: bool,
    /// Seconds from entering the track until the train has to stand.
    #[serde(default)]
    pub time: Option<f64>,
    /// The train stops here for so many seconds and then goes on; None = it only goes
    /// through, or turns at once. The destination does not need it.
    #[serde(default)]
    pub wait: Option<f64>,
}

/// The way found for a journey.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub routes: Vec<usize>,
    /// For every route the place where the train stands after it, except the destination.
    halts: Vec<Option<Halt>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Halt {
    point: usize,
    turns: bool,
    /// It goes back over a switch that it has just passed, see `Route::clearance`.
    above_switch: bool,
    wait: f64,
}

/// How the train goes on after a route.
#[derive(Clone, Copy, PartialEq)]
enum Turn {
    No,
    Usual,
    /// The section in front of it there is one of those to keep away from.
    AboveSwitch {
        blocked: bool,
    },
}

/// Obstacles, routes and turns, diverging switches, sections; the least is the best.
type Cost = (usize, usize, usize, usize);
/// The latest route and how many points have been passed.
type State = (usize, usize);

/// A point of the journey, as the search sees it.
struct Wish {
    section: usize,
    turn: bool,
    /// The train has to stand here, so a route has to end here.
    stands: bool,
}

struct Search<'a> {
    plan: &'a Plan,
    tracks: &'a Tracks,
    from: usize,
    points: Vec<Wish>,
    avoid: BTreeSet<usize>,
    departure: Side,
    shunting: bool,
}

impl Search<'_> {
    /// Points passed after the route. The train stands only where a route ends.
    fn passed(&self, r: &Route, mut done: usize) -> usize {
        let last = r.parts.len() - 1;
        for (i, p) in r.parts.iter().enumerate().skip(r.approach.into()) {
            let Some(wish) = self.points.get(done) else {
                break;
            };
            if wish.section == p.section && (i == last || !wish.stands) {
                done += 1;
            }
        }
        done
    }

    /// Routes on which the train can go on, and whether it has to turn first.
    fn next(&self, (route, done): State, before: Option<State>) -> Vec<(usize, Turn)> {
        let r = &self.tracks.routes[route];
        let here = done.checked_sub(1).map(|i| &self.points[i]);
        // the speed of the train is measured on the section before the last one
        let runs_through = before.is_some_and(|(b, done)| {
            let b = &self.tracks.routes[b];
            let stop = done.checked_sub(1).map(|i| &self.points[i]);
            let stops = stop.is_some_and(|p| p.stands && p.section == b.target);
            b.end_signal == Some(r.signal) && !stops
        });
        let measured = r.part_before_last().is_some() || runs_through;
        let must_turn = here.is_some_and(|p| p.section == r.target && p.turn);
        let all = self.tracks.routes.iter().enumerate();
        all.filter_map(|(i, n)| {
            let ahead = r.end_signal == Some(n.signal);
            if !ahead && n.start != r.target || ahead && must_turn {
                return None;
            }
            // nobody knows if the end of the train is clear of a switch in the section
            // between them, unless its speed is known
            if r.switches_under(n, self.plan).is_empty() {
                return Some((i, if ahead { Turn::No } else { Turn::Usual }));
            }
            let clears = r.clearance(n, self.plan).is_some_and(|c| c <= CLEARANCE);
            if !self.shunting || !clears || !measured {
                return None;
            }
            let ahead = self.tracks.behind_signal(r.end_signal?);
            let blocked = !ahead.is_disjoint(&self.avoid);
            Some((i, Turn::AboveSwitch { blocked }))
        })
        .collect()
    }

    /// Cost of a route, before which the train may have to turn.
    fn cost(&self, r: &Route, turn: Turn, done: usize) -> Cost {
        let parts = &r.parts[usize::from(r.approach)..];
        let taken = parts.iter().map(|p| p.section).chain(r.beyond());
        let taken = taken.filter(|s| self.avoid.contains(s));
        let chosen = done > 0 && self.points[done - 1].section == r.start;
        let behind_signal = |x: &Route| x.shunting && x.target == r.start;
        let blocked = usize::from(turn == Turn::AboveSwitch { blocked: true });
        let turn = match turn {
            Turn::No => 0,
            Turn::AboveSwitch { .. } => TURN_BEHIND_SIGNAL,
            _ if self.tracks.routes.iter().any(behind_signal) => TURN_BEHIND_SIGNAL,
            _ if self.plan.sections[r.start].dead_end && !chosen => TURN + TURN_AT_BUFFER,
            Turn::Usual => TURN,
        };
        (
            taken.count() + blocked,
            1 + turn,
            r.diverging(),
            r.parts.len(),
        )
    }

    /// The best way, or how many points can be reached.
    fn run(&self) -> Result<Vec<State>, usize> {
        let mut heap = BinaryHeap::new();
        let mut known: BTreeMap<State, Option<State>> = BTreeMap::new();
        let mut reached = 0;
        let add = |heap: &mut BinaryHeap<_>, before: Cost, i: usize, turn, done, from| {
            let r = &self.tracks.routes[i];
            // the train would not notice that it has arrived
            let allowed = self.shunting || !r.shunting;
            if allowed && self.plan.sections[r.target].sensor.is_some() {
                let c = self.cost(r, turn, done);
                let sum = (
                    before.0 + c.0,
                    before.1 + c.1,
                    before.2 + c.2,
                    before.3 + c.3,
                );
                heap.push(Reverse((sum, (i, self.passed(r, done)), from)));
            }
        };
        for (i, r) in self.tracks.routes.iter().enumerate() {
            let left = self.plan.signals[r.signal].left;
            let side = match self.departure {
                Side::Any => true,
                Side::Left => left,
                Side::Right => !left,
            };
            if r.start == self.from && side {
                add(&mut heap, Cost::default(), i, Turn::No, 0, None);
            }
        }
        while let Some(Reverse((cost, state, from))) = heap.pop() {
            if known.contains_key(&state) {
                continue;
            }
            known.insert(state, from);
            reached = reached.max(state.1);
            if state.1 == self.points.len() {
                let mut way = vec![state];
                while let Some(before) = known[&way[way.len() - 1]] {
                    way.push(before);
                }
                way.reverse();
                return Ok(way);
            }
            for (i, turn) in self.next(state, from) {
                add(&mut heap, cost, i, turn, state.1, Some(state));
            }
        }
        Err(reached)
    }
}

impl Journey {
    fn validate(&self, plan: &Plan) -> Result<(), String> {
        if !plan.locomotives.iter().any(|l| l.address == self.address) {
            return Err(tr!(
                "locomotive {} is not in the list of locomotives",
                "lokomotiva {} není v seznamu lokomotiv",
                "Lok {} ist nicht in der Liste der Loks",
                self.address
            ));
        }
        if self.points.is_empty() {
            return Err(tr!(
                "choose the destination track",
                "vyberte cílovou kolej",
                "wählen Sie das Zielgleis"
            ));
        }
        if self.points.len() > MAX_POINTS {
            return Err(tr!(
                "the way can have at most {MAX_POINTS} points",
                "cesta může mít nejvýš {MAX_POINTS} bodů",
                "der Weg darf höchstens {MAX_POINTS} Punkte haben"
            ));
        }
        let speeds = [self.station_speed, self.line_speed];
        if speeds.iter().any(|v| !(1..=100).contains(v)) {
            return Err(tr!(
                "the speed must be 1 to 100 %",
                "rychlost musí být 1 až 100 %",
                "die Geschwindigkeit muss 1 bis 100 % sein"
            ));
        }
        let times = self.points.iter().filter_map(|p| p.time);
        if !times.into_iter().all(|t| (0.0..=300.0).contains(&t)) {
            return Err(tr!(
                "the stopping time must be 0 to 300 s",
                "čas zastavení musí být 0 až 300 s",
                "die Anhaltezeit muss 0 bis 300 s sein"
            ));
        }
        let waits = self.points.iter().filter_map(|p| p.wait);
        if !waits.into_iter().all(|t| (0.0..=3600.0).contains(&t)) {
            return Err(tr!(
                "a stop can take 0 to 3600 s",
                "zastávka může trvat 0 až 3600 s",
                "ein Halt darf 0 bis 3600 s dauern"
            ));
        }
        if self.functions.iter().any(|&f| f > LAST_FUNCTION) {
            return Err(tr!(
                "only functions F0 to F28 are possible",
                "funkce mohou být jen F0 až F28",
                "nur die Funktionen F0 bis F28 sind möglich"
            ));
        }
        Ok(())
    }

    /// Finds the way. Places where the train has to turn are added to the points,
    /// so that the same way is found again for the same journey.
    pub fn find(&mut self, plan: &Plan, tracks: &Tracks) -> Result<Way, String> {
        loop {
            self.validate(plan)?;
            let known = self.points.len();
            let way = self.find_once(plan, tracks)?;
            if self.points.len() == known {
                return Ok(way);
            }
        }
    }

    fn find_once(&mut self, plan: &Plan, tracks: &Tracks) -> Result<Way, String> {
        let section = |sensor: u16| {
            plan.section_with(sensor).ok_or_else(|| {
                tr!(
                    "section {sensor} is not in the plan any more",
                    "úsek {sensor} už v plánu není",
                    "Abschnitt {sensor} ist nicht mehr im Gleisplan"
                )
            })
        };
        let from = section(self.from)?;
        let last = self.points.len() - 1;
        let points = self.points.iter().enumerate().map(|(i, p)| {
            Ok(Wish {
                section: section(p.sensor)?,
                turn: p.turn,
                stands: p.turn || p.wait.is_some() || i == last,
            })
        });
        let points = points.collect::<Result<Vec<_>, String>>()?;
        let avoid = self.avoid.iter().flatten();
        let search = Search {
            plan,
            tracks,
            from,
            avoid: avoid.filter_map(|&s| plan.section_with(s)).collect(),
            departure: self.departure,
            shunting: self.shunting,
            points,
        };
        let name = |s: usize| plan.section_name(s);
        if !tracks.routes.iter().any(|r| r.start == from) {
            return Err(tr!(
                "no route leads from track {}",
                "z koleje {} nevede žádná cesta",
                "von Gleis {} führt keine Fahrstraße",
                name(from)
            ));
        }
        let mut stops = search.points.iter().filter(|p| p.stands);
        if let Some(p) = stops.find(|p| !tracks.routes.iter().any(|r| r.target == p.section)) {
            return Err(tr!(
                "no route ends on track {}, the train can not stop there",
                "na koleji {} žádná cesta nekončí, vlak tam nemůže zastavit",
                "auf Gleis {} endet keine Fahrstraße, der Zug kann dort nicht anhalten",
                name(p.section)
            ));
        }
        let states = search.run().map_err(|reached| {
            let before = match reached {
                0 => from,
                n => search.points[n - 1].section,
            };
            let side = match self.departure {
                Side::Left if reached == 0 => pick(" to the left", " doleva", " nach links"),
                Side::Right if reached == 0 => pick(" to the right", " doprava", " nach rechts"),
                _ => "",
            };
            let side = match reached.checked_sub(1).map(|i| search.points[i].turn) {
                Some(true) => pick(
                    " after a change of direction",
                    " po změně směru",
                    " nach einem Fahrtrichtungswechsel",
                ),
                _ => side,
            };
            let next = name(search.points[reached].section);
            tr!(
                "there is no way from track {}{side} to {next}",
                "z koleje {}{side} se nedá dojet na {next}",
                "von Gleis {}{side} führt kein Weg nach {next}",
                name(before)
            )
        })?;
        // where the train stops or turns: after which route and at which point
        let mut way = Way {
            routes: states.iter().map(|s| s.0).collect(),
            halts: vec![None; states.len()],
        };
        let (mut added, mut before) = (0, 0);
        for (i, pair) in states.windows(2).enumerate() {
            let (r, done) = (&tracks.routes[pair[0].0], pair[0].1);
            let next = &tracks.routes[pair[1].0];
            let turns = r.end_signal != Some(next.signal);
            // it waits only when it gets there for the first time
            let new = (done > before).then(|| &self.points[done + added - 1]);
            let wait = new.and_then(|p| p.wait);
            before = done;
            if !turns && wait.is_none() {
                continue;
            }
            if done == 0 || search.points[done - 1].section != r.target {
                let point = Point {
                    sensor: plan.sections[r.target].sensor.unwrap_or_default(),
                    turn: true,
                    time: None,
                    wait: None,
                };
                self.points.insert(done + added, point);
                added += 1;
            }
            way.halts[i] = Some(Halt {
                point: done + added - 1,
                turns,
                above_switch: r.clearance(next, plan).is_some(),
                wait: wait.unwrap_or_default(),
            });
        }
        Ok(way)
    }

    /// The train and its trip. Stop 0 is the destination, stop 1 the start and
    /// the others are places where the train waits or turns.
    pub fn trip(&self, way: &Way, plan: &Plan, tracks: &Tracks) -> (Train, Trip) {
        let stop = |sensor: u16, time: Option<f64>, wait: f64| Stop {
            tracks: vec![StopTrack {
                sensor,
                time: time.unwrap_or(USUAL_TIME),
            }],
            departure: Side::Any,
            wait,
            departs: None,
        };
        let first = tracks.routes[way.routes[0]].signal;
        let last = &self.points[self.points.len() - 1];
        let mut forward = self
            .faces_left
            .is_none_or(|l| l == plan.signals[first].left);
        let mut train = Train {
            address: self.address,
            stops: vec![
                stop(last.sensor, last.time, 0.0),
                stop(self.from, None, 0.0),
            ],
            forward,
            station_speed: self.station_speed,
            line_speed: self.line_speed,
            functions: self.functions.clone(),
            give_way: 0,
            every: 60,
        };
        let count = way.routes.len();
        let node = |stop, section, signal, forward, distance| Node {
            stop,
            standing: true,
            section,
            signal,
            forward,
            moves: vec![],
            distance,
        };
        let start = tracks.routes[way.routes[0]].start;
        let mut nodes = vec![
            node(0, 0, None, forward, 0),
            node(1, start, Some(first), forward, count),
        ];
        for (i, &route) in way.routes.iter().enumerate() {
            let r = &tracks.routes[route];
            let from = nodes.len() - 1;
            let to = if i + 1 == count { 0 } else { nodes.len() };
            nodes[from].moves = vec![Move::new(route, r, forward, to)];
            let halt = way.halts[i].as_ref();
            if let Some(h) = halt {
                let p = &self.points[h.point];
                train.stops.push(stop(p.sensor, p.time, h.wait));
            }
            let place = train.stops.len() - 1;
            let mut arrival = node(place, r.target, r.end_signal, forward, count - i - 1);
            arrival.standing = halt.is_some();
            if to == 0 {
                (arrival.stop, arrival.standing) = (0, true);
                nodes[0] = arrival;
            } else {
                nodes.push(arrival);
            }
            // from here it may go the other way
            forward ^= halt.is_some_and(|h| h.turns);
        }
        (train, Trip::from_nodes(nodes, plan, tracks))
    }
}

impl Way {
    /// The train leaves to the left.
    pub fn left(&self, plan: &Plan, tracks: &Tracks) -> bool {
        plan.signals[tracks.routes[self.routes[0]].signal].left
    }

    /// Points to which the train comes only by shunting, to turn there behind a signal or
    /// behind a switch.
    pub fn shunted(&self, points: usize, tracks: &Tracks) -> Vec<bool> {
        let mut out = vec![false; points];
        for (&r, halt) in self.routes.iter().zip(&self.halts) {
            let above_switch = halt.as_ref().is_some_and(|h| h.above_switch);
            if tracks.routes[r].shunting || above_switch {
                // only the destination has no halt
                out[halt.as_ref().map_or(points - 1, |h| h.point)] = true;
            }
        }
        out
    }

    /// Does the train turn at the point?
    pub fn turns_at(&self, point: usize) -> bool {
        let mut halts = self.halts.iter().flatten();
        halts.any(|h| h.turns && h.point == point)
    }

    /// Sections on the way in the order in which the train gets there.
    pub fn sections(&self, tracks: &Tracks) -> Vec<usize> {
        let routes = self.routes.iter().map(|&r| &tracks.routes[r]);
        routes
            .flat_map(|r| &r.parts[usize::from(r.approach)..])
            .map(|p| p.section)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default() -> (Plan, Tracks) {
        let p = Plan::test();
        let t = Tracks::new(&p);
        (p, t)
    }

    pub fn journey(address: u16, from: u16, points: &[u16]) -> Journey {
        let points = points.iter().map(|&sensor| Point {
            sensor,
            turn: false,
            time: None,
            wait: None,
        });
        Journey {
            address,
            from,
            points: points.collect(),
            departure: Side::Left,
            faces_left: None,
            avoid: None,
            station_speed: 40,
            line_speed: 60,
            functions: vec![0],
            shunting: false,
        }
    }

    /// Sensors where the routes end, those where the train turns are negative.
    fn ends(j: &mut Journey) -> Result<Vec<i32>, String> {
        let (p, t) = default();
        let way = j.find(&p, &t)?;
        let (train, trip) = j.trip(&way, &p, &t);
        // the trip is one line of nodes from the start to the destination
        let (mut n, mut out, mut forward) = (START, vec![], trip.nodes[START].forward);
        while n != 0 {
            let node = &trip.nodes[n];
            let [m] = &node.moves[..] else {
                panic!("{node:?}");
            };
            assert_eq!(node.distance, trip.nodes[m.to].distance + 1);
            let r = &t.routes[m.route];
            assert_eq!(r.start, node.section);
            let turned = n != START && node.signal != Some(r.signal);
            assert_eq!(turned, node.standing && n != START);
            forward ^= turned;
            assert_eq!(m.forward, forward);
            let to = &trip.nodes[m.to];
            assert_eq!((to.section, to.signal), (r.target, r.end_signal));
            if to.standing {
                let stop = &train.stops[to.stop].tracks[0];
                assert_eq!(p.sections[to.section].sensor, Some(stop.sensor));
            }
            let sensor = i32::from(p.sections[r.target].sensor.unwrap());
            out.push(if to.standing && m.to != 0 {
                -sensor
            } else {
                sensor
            });
            n = m.to;
        }
        assert!(trip.nodes[0].moves.is_empty() && trip.nodes[0].standing);
        Ok(out)
    }

    #[test]
    fn the_shortest_way() {
        // Lipova 1 - Bukova 1, on either side of the circle
        let mut j = journey(11, 5, &[11]);
        assert_eq!(ends(&mut j).unwrap(), [31, 11]);
        assert_eq!(j.points.len(), 1);
        j.departure = Side::Right;
        assert_eq!(ends(&mut j).unwrap(), [24, 11]);
        j.departure = Side::Any;
        assert_eq!(ends(&mut j).unwrap().len(), 2);
        // Bukova 1 - Lipova 3
        assert_eq!(ends(&mut journey(11, 11, &[6])).unwrap(), [27, 6]);
    }

    #[test]
    fn over_the_points_of_the_user() {
        // all around and back to the same track
        let there = ends(&mut journey(11, 5, &[11, 27, 5])).unwrap();
        assert_eq!(there, [31, 11, 27, 5]);
        let mut j = journey(11, 5, &[12, 27, 5]);
        assert_eq!(ends(&mut j).unwrap(), [31, 12, 27, 5]);
        // a section in the middle of a route is enough
        let line = ends(&mut journey(11, 5, &[29, 11])).unwrap();
        assert_eq!(line, [31, 11]);
    }

    #[test]
    fn turning() {
        // from 5aK to 5bK in the depot; the program finds the place itself
        let mut j = journey(3, 35, &[36]);
        assert_eq!(ends(&mut j).unwrap(), [-7, 36]);
        assert_eq!(j.points.len(), 2);
        assert!(j.points[0].turn);
        // and the same way again with the place among the points
        let again = j.clone();
        assert_eq!(ends(&mut j).unwrap(), [-7, 36]);
        assert_eq!(j, again);
        // the user may choose it as well
        let mut j = journey(3, 35, &[7, 36]);
        assert_eq!(ends(&mut j).unwrap(), [-7, 36]);
        assert!(j.points.len() == 2 && !j.points[0].turn);
        // but nobody turns if it is possible to go on
        assert_eq!(ends(&mut journey(3, 35, &[7, 11])).unwrap(), [7, 31, 11]);
    }

    /// To the next track of the same station without a ride around the layout.
    #[test]
    fn shunting_to_another_track() {
        let (p, t) = default();
        for (side, behind) in [(Side::Left, -30), (Side::Right, -27)] {
            let mut j = journey(11, 7, &[3]);
            j.departure = side;
            let around = ends(&mut j.clone()).unwrap();
            assert_eq!(around.len(), 4, "{around:?}");
            assert!(around.iter().all(|&s| s > 0));
            j.shunting = true;
            assert_eq!(ends(&mut j).unwrap(), [behind, 3]);
            assert!(j.points.len() == 2 && j.points[0].turn);
            let way = j.find(&p, &t).unwrap();
            assert_eq!(way.shunted(2, &t), [true, false]);
            // forbidden later, the train turns elsewhere
            j.shunting = false;
            let e = j.find(&p, &t);
            assert!(e.is_err() || e.unwrap().shunted(2, &t) == [false, false]);
        }
        // nobody shunts where the train can go straight on
        let mut j = journey(11, 5, &[11]);
        j.shunting = true;
        assert_eq!(ends(&mut j).unwrap(), [31, 11]);
        // journeys stored by older versions keep their way
        let mut old = serde_json::to_value(&j).unwrap();
        old.as_object_mut().unwrap().remove("shunting");
        assert!(!serde_json::from_value::<Journey>(old).unwrap().shunting);
        // a train on the line behind the signal is in the way
        let mut j = journey(11, 7, &[3]);
        (j.shunting, j.departure, j.avoid) = (true, Side::Any, Some(vec![30, 29]));
        assert_eq!(ends(&mut j).unwrap(), [-27, 3]);
    }

    #[test]
    fn turning_on_request() {
        let (p, t) = default();
        let mut j = journey(11, 5, &[11, 5]);
        j.points[0].turn = true;
        let way = j.find(&p, &t).unwrap();
        assert!(way.turns_at(0) && !way.turns_at(1));
        let end = &t.routes[way.routes[1]];
        assert_eq!(p.sections[end.target].sensor, Some(11));
        assert_ne!(Some(t.routes[way.routes[2]].signal), end.end_signal);
    }

    #[test]
    fn stops_on_the_way() {
        let (p, t) = default();
        let stops = |j: &mut Journey| {
            let way = j.find(&p, &t).unwrap();
            let (train, trip) = j.trip(&way, &p, &t);
            let turns: Vec<_> = (0..j.points.len()).map(|i| way.turns_at(i)).collect();
            let standing = trip.nodes.iter().filter(|n| n.standing).count();
            assert_eq!(standing, train.stops.len());
            let stops = train.stops.iter().skip(2);
            let stops: Vec<_> = stops.map(|s| (s.tracks[0].sensor, s.wait)).collect();
            (stops, turns)
        };
        // it goes on in the same direction
        let mut j = journey(11, 5, &[11, 27, 5]);
        j.points[0].wait = Some(20.0);
        assert_eq!(stops(&mut j), (vec![(11, 20.0)], vec![false; 3]));
        // at every track, and the destination does not count
        j.points.iter_mut().for_each(|p| p.wait = Some(5.0));
        let all = vec![(11, 5.0), (27, 5.0)];
        assert_eq!(stops(&mut j), (all, vec![false; 3]));
        // it waits before it goes back
        j = journey(11, 5, &[11, 5]);
        (j.points[0].turn, j.points[0].wait) = (true, Some(30.0));
        let (all, turns) = stops(&mut j);
        assert!(all.contains(&(11, 30.0)) && turns[0], "{all:?}");
        // the place where it has to turn is added after the stop
        j = journey(3, 5, &[7, 36]);
        j.points[0].wait = Some(10.0);
        let (all, _) = stops(&mut j);
        assert_eq!(all.iter().filter(|s| s.1 > 0.0).count(), 1, "{all:?}");
        let again = j.clone();
        stops(&mut j);
        assert_eq!(j, again);
        // no route ends on the switches in front of a station
        j = journey(9, 35, &[34, 7]);
        j.departure = Side::Any;
        j.points[0].wait = Some(10.0);
        let e = j.find(&p, &t).unwrap_err();
        assert!(e.contains("can not stop there"), "{e}");
        j.points[0].wait = Some(-1.0);
        assert!(j.find(&p, &t).unwrap_err().contains("a stop can take"));
    }

    #[test]
    fn direction_of_the_locomotive() {
        let (p, t) = default();
        for faces_left in [true, false] {
            let mut j = journey(11, 5, &[11]);
            j.faces_left = Some(faces_left);
            let way = j.find(&p, &t).unwrap();
            assert!(way.left(&p, &t));
            let (train, trip) = j.trip(&way, &p, &t);
            assert_eq!(train.forward, faces_left);
            assert_eq!(trip.nodes[0].forward, faces_left);
        }
    }

    #[test]
    fn occupied_tracks_are_avoided() {
        let usual = [31, 11, 27, 5];
        assert_eq!(ends(&mut journey(11, 5, &[27, 5])).unwrap(), usual);
        let mut j = journey(11, 5, &[27, 5]);
        j.avoid = Some(vec![11]);
        assert_eq!(ends(&mut j).unwrap(), [31, 12, 27, 5]);
        // but there may be no other way
        j = journey(11, 5, &[11]);
        j.avoid = Some(vec![15, 11]);
        assert_eq!(ends(&mut j).unwrap(), [31, 11]);
    }

    /// From every track of a station somewhere, and never a panic.
    #[test]
    fn every_pair_of_tracks() {
        let (p, t) = default();
        let sensors: Vec<u16> = p.sections.iter().filter_map(|s| s.sensor).collect();
        let mut found = 0;
        for &from in &sensors {
            for &to in &sensors {
                let mut j = journey(11, from, &[to]);
                let Ok(way) = j.find(&p, &t) else { continue };
                found += 1;
                assert!(ends(&mut j).is_ok());
                assert_eq!(way.sections(&t).last(), p.section_with(to).as_ref());
            }
        }
        assert!(found > 500, "{found}");
    }

    #[test]
    fn mistakes() {
        let error = |change: &dyn Fn(&mut Journey)| {
            let mut j = journey(11, 5, &[11]);
            change(&mut j);
            ends(&mut j).unwrap_err()
        };
        assert!(error(&|j| j.points.clear()).contains("the destination track"));
        assert!(error(&|j| j.address = 9999).contains("is not in the list"));
        assert!(error(&|j| j.from = 999).contains("is not in the plan any more"));
        assert!(error(&|j| j.points[0].sensor = 999).contains("is not in the plan any more"));
        assert!(error(&|j| j.station_speed = 0).contains("the speed"));
        assert!(error(&|j| j.points[0].time = Some(f64::NAN)).contains("the stopping time"));
        assert!(error(&|j| j.functions = vec![29]).contains("F28"));
        // switches in front of a station
        assert!(error(&|j| j.points[0].sensor = 34).contains("can not stop"));
        assert!(error(&|j| j.from = 34).contains("no route leads"));
        // trains leave this track only to the left
        assert!(error(&|j| {
            j.from = 21;
            j.departure = Side::Right;
        })
        .contains("to the right"));
    }

    #[test]
    fn no_switch_moves_under_a_turning_train() {
        let (plan, tracks) = (Plan::test(), Tracks::new(&Plan::test()));
        // switch 18 lies in the middle of section 17
        let mut j = journey(11, 13, &[17, 14]);
        j.points[0].turn = true;
        let way = j.find(&plan, &tracks).unwrap();
        let id = |s: usize| plan.sections[s].sensor.unwrap();
        // so it turns before, and then it comes to 17 by the track where it goes
        let last = way.routes[way.routes.len() - 2..].iter();
        let last = last.map(|&r| (id(tracks.routes[r].start), id(tracks.routes[r].target)));
        assert_eq!(last.collect::<Vec<_>>(), [(14, 17), (17, 14)]);
        // without the wish it turns somewhere else, and back to 13 it may
        let mut j = journey(11, 13, &[14]);
        j.find(&plan, &tracks).unwrap();
        assert!(j.points.iter().all(|p| p.sensor != 17), "{:?}", j.points);
        let mut j = journey(11, 13, &[17, 13]);
        j.points[0].turn = true;
        j.find(&plan, &tracks).unwrap();
    }
}
