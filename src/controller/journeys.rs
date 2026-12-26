//! Journeys: the user sends a train to a track, see `journey.rs` for its way.
//!
//! The train is then driven by the automatic operation, with the same routes,
//! owned sections and protection against blocking the others. When it arrives,
//! it keeps its track and can be sent on from there.

use crate::tr;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use super::automation::{coded, Resumed, Run, Stage, NO_ROUTE};
use super::positions::{Arrival, StopTime};
use super::{json_list, text_json, Controller};
use crate::journey::{Journey, Way, START, USUAL_TIME};
use crate::plan::Train;
use crate::trips::{Node, Trip};

/// By how many seconds a train that stopped too soon moves up.
const MOVE_UP: f64 = 0.5;

impl Controller {
    // ------------------------------------------------------------ what is known

    /// Does the front of the locomotive standing in the section point left?
    /// Known if the program has brought it there, even before it was closed, or from
    /// its timetable at home.
    pub(super) fn faces_left(&self, address: u16, section: usize) -> Option<bool> {
        let run = self.auto.runs.get(&address);
        if let Some(r) = run.filter(|r| r.journey.is_some()) {
            let (place, left) = self.facing(r)?;
            return (place == section).then_some(left);
        }
        let before = self.memory.facing.get(&address);
        if let Some(f) = before.filter(|f| self.sensor(section) == Some(f.sensor)) {
            return Some(f.left);
        }
        let train = self.plan.trains.iter().find(|t| t.address == address)?;
        let trip = Trip::new(train, &self.plan, &self.tracks).ok()?;
        let home = &trip.nodes[0];
        (home.section == section).then_some(self.leaves_left(home)? == home.forward)
    }

    /// To which side the train leaves its home by the timetable.
    fn leaves_left(&self, home: &Node) -> Option<bool> {
        let route = &self.tracks.routes[home.moves.first()?.route];
        Some(self.plan.signals[route.signal].left)
    }

    /// Section where the train is and whether the front of its locomotive points left.
    pub(super) fn facing(&self, run: &Run) -> Option<(usize, bool)> {
        let place = run.place();
        let ahead = match place.signal {
            Some(s) => self.plan.signals[s].left,
            // the direction of the home track in a timetable is the one of the departure
            None if run.journey.is_none() && run.node == 0 => self.leaves_left(place)?,
            // it has come to a dead end, all ways lead back
            None => {
                let mut all = self.tracks.routes.iter();
                let back = all.find(|x| x.start == place.section)?;
                !self.plan.signals[back.signal].left
            }
        };
        Some((place.section, ahead == place.forward))
    }

    /// Sections with something that will not go away by itself.
    fn standing(&self, start: Option<usize>) -> Vec<u16> {
        let sections = 0..self.plan.sections.len();
        let leaves = |a: u16| self.auto.runs.get(&a).is_some_and(Run::active);
        sections
            .filter(|&s| self.tracks.section(s) == Some(s) && Some(s) != start)
            .filter(|&s| match self.auto.owners.get(&s) {
                Some(&a) => !leaves(a),
                None => self.occupied(s) && !self.route_train(s).is_some_and(leaves),
            })
            .filter_map(|s| self.sensor(s))
            .collect()
    }

    /// Stopping time on the track: from an earlier journey, from the timetable of
    /// this train, or the shortest one of the others. A slower train needs more.
    pub(super) fn usual_time(&self, address: u16, sensor: u16, speed: u8) -> f64 {
        let mut before = self.memory.times.iter();
        let before = before.find(|t| (t.address, t.sensor) == (address, sensor));
        let before = before.map(|t| (t.time, t.speed));
        let own = || {
            let train = self.plan.trains.iter().find(|t| t.address == address)?;
            let mut tracks = train.stops.iter().flat_map(|s| &s.tracks);
            let track = tracks.find(|k| k.sensor == sensor)?;
            Some((track.time, train.station_speed))
        };
        let time = match before.or_else(own) {
            // how fast this locomotive really is may have been measured
            Some((time, at)) => match self.service().locomotives.get(&address) {
                Some(r) => r.time_at(time, at, speed),
                None => time * f64::from(at) / f64::from(speed.max(1)),
            },
            None => {
                let known = self.timetable_time(address, sensor);
                known.map_or(USUAL_TIME, |way| way / f64::from(speed.max(1)))
            }
        };
        (time * 10.0).round().min(3000.0) / 10.0
    }

    /// The same behind a signal where the train only turns. It goes on until its end has
    /// left the switches, but nobody sees a wagon without a sensor contact. Therefore at
    /// least as long as it needs to get in whole in the stations of its timetable.
    fn shunting_time(&self, address: u16, sensor: u16, speed: u8) -> f64 {
        let usual = self.usual_time(address, sensor, speed);
        let mut known = self.memory.times.iter();
        if known.any(|t| (t.address, t.sensor) == (address, sensor)) {
            return usual;
        }
        let train = self.plan.trains.iter().find(|t| t.address == address);
        let tracks = train.iter().flat_map(|t| &t.stops).flat_map(|s| &s.tracks);
        let times = tracks.map(|k| self.usual_time(address, k.sensor, speed));
        times.fold(usual, f64::max)
    }

    /// How long a train without its next route goes on along a track where it did
    /// not want to stop. In a station it has to get in whole, not to block others.
    pub(super) fn rolling_time(&self, run: &Run) -> f64 {
        let sensor = self.sensor(run.place().section);
        let sensor = sensor.filter(|_| run.journey.is_some() && !run.place().standing);
        let way = sensor.and_then(|s| self.timetable_time(run.address, s));
        way.map_or(0.0, |w| w / f64::from(run.train.station_speed.max(1)))
    }

    /// Stopping time from the timetables, multiplied by the speed in percent. On a
    /// track where this train does not stop it is estimated from the others: how
    /// much longer it needs than they do is known from the tracks they share.
    fn timetable_time(&self, address: u16, sensor: u16) -> Option<f64> {
        let times = |t: &Train| -> BTreeMap<u16, f64> {
            let tracks = t.stops.iter().flat_map(|s| &s.tracks);
            let speed = f64::from(t.station_speed);
            tracks.map(|k| (k.sensor, k.time * speed)).collect()
        };
        let middle = |mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            all.get(all.len().checked_sub(1)? / 2).copied()
        };
        let trains = self.plan.trains.iter();
        let own = trains.clone().find(|t| t.address == address);
        let own = own.map(times).unwrap_or_default();
        if let Some(time) = own.get(&sensor) {
            return Some(*time);
        }
        let others: Vec<_> = trains
            .map(times)
            .filter_map(|t| Some((*t.get(&sensor)?, t)))
            .collect();
        let estimates = others.iter().filter_map(|(time, other)| {
            let shared = own.iter().filter_map(|(s, t)| Some(t / other.get(s)?));
            let ratio = middle(shared.filter(|r| r.is_finite()).collect())?;
            Some(time * ratio)
        });
        // too short is better than too long
        let shortest = others.iter().map(|o| o.0).min_by(f64::total_cmp);
        middle(estimates.collect()).or(shortest)
    }

    /// The user may have changed the times, the next journey will use them.
    pub(super) fn remember_times(&mut self, run: &Run) {
        for p in run.journey.iter().flat_map(|j| &j.points) {
            // nobody has stopped at the start, its time means nothing
            let stops = run.train.stops.iter().enumerate().filter(|s| s.0 != START);
            let mut tracks = stops.flat_map(|(_, s)| &s.tracks);
            let Some(stop) = tracks.find(|k| k.sensor == p.sensor) else {
                continue;
            };
            let speed = run.train.station_speed;
            if (self.usual_time(run.address, p.sensor, speed) - stop.time).abs() < 0.05 {
                continue;
            }
            let place = (run.address, p.sensor);
            self.memory.times.retain(|t| (t.address, t.sensor) != place);
            self.memory.times.push(StopTime {
                address: run.address,
                sensor: p.sensor,
                time: stop.time,
                speed,
            });
        }
    }

    /// Finds the way and fills in everything the user has not said. Also returns
    /// whether the direction of the locomotive is known.
    pub(super) fn plan_journey(&self, j: &mut Journey) -> Result<(Way, bool), String> {
        let start = self.plan.section_with(j.from);
        if j.avoid.is_none() {
            j.avoid = Some(self.standing(start));
        }
        let way = j.find(&self.plan, &self.tracks)?;
        let shunted = way.shunted(j.points.len(), &self.tracks);
        for (p, shunted) in j.points.iter_mut().zip(shunted) {
            let time = match shunted {
                true => self.shunting_time(j.address, p.sensor, j.station_speed),
                false => self.usual_time(j.address, p.sensor, j.station_speed),
            };
            p.time.get_or_insert(time);
        }
        let facing = start.and_then(|s| self.faces_left(j.address, s));
        let known = j.faces_left.is_some() || facing.is_some();
        // otherwise it probably goes forward
        let forward = way.left(&self.plan, &self.tracks);
        j.faces_left = j.faces_left.or(facing).or(Some(forward));
        Ok((way, known))
    }

    /// What prevents the train from being sent there.
    fn journey_problem(&self, j: &Journey, way: &Way) -> Option<String> {
        let start = self.plan.section_with(j.from)?;
        if let Err(e) = self.ready_to_start(j.address, start) {
            return Some(e);
        }
        let goal = *way.sections(&self.tracks).last()?;
        let track = self.section_name(goal);
        if goal == start {
            return None;
        }
        match self.auto.owners.get(&goal) {
            Some(a) if !self.auto.runs.get(a).is_some_and(Run::active) => Some(tr!(
                "{} stands on track {track}",
                "na koleji {track} stojí {}",
                "{} steht auf Gleis {track}",
                self.train_name(*a)
            )),
            None if self.occupied(goal) && self.route_train(goal).is_none() => Some(tr!(
                "track {track} is occupied",
                "kolej {track} je obsazená",
                "Gleis {track} ist besetzt"
            )),
            _ => None,
        }
    }

    // ------------------------------------------------------------ requests of the panel

    /// Finds the way without starting anything. The answer contains the journey
    /// with everything filled in, to be sent back when the user confirms it.
    pub fn check_journey(&self, json: &str) -> Result<String, String> {
        let mut j = read(json)?;
        let (way, known) = self.plan_journey(&mut j)?;
        let (train, trip) = j.trip(&way, &self.plan, &self.tracks);
        let sections = way.sections(&self.tracks);
        let taken = j.avoid.iter().flatten();
        let taken: Vec<usize> = taken.filter_map(|&s| self.plan.section_with(s)).collect();
        let problem = self.journey_problem(&j, &way);
        let ready = problem.is_none();
        let warning = problem.or_else(|| {
            let s = sections.iter().find(|s| taken.contains(s))?;
            Some(tr!(
                "section {} on the way is occupied, the train will wait until it is free",
                "v cestě je obsazený úsek {}, vlak počká, až se uvolní",
                "Abschnitt {} auf dem Weg ist besetzt, der Zug wartet, bis er frei ist",
                self.section_name(*s)
            ))
        });
        let mut round = vec![];
        let mut node = START;
        while let Some(m) = trip.nodes[node].moves.first() {
            node = m.to;
            let to = &trip.nodes[node];
            let stop = to.standing.then_some(to.stop);
            let stop = stop.map_or("null".into(), |s| s.to_string());
            round.push(format!("[{},{stop},{}]", m.route, m.forward));
        }
        let turns = (0..j.points.len()).map(|i| way.turns_at(i).to_string());
        let shunted = way.shunted(j.points.len(), &self.tracks);
        let waits = train.stops.iter().map(|s| s.wait.to_string());
        Ok(format!(
            "{{\"journey\":{},\"sections\":[{}],\"round\":[{}],\"turns\":[{}],\"shunted\":[{}],\"waits\":[{}],\"left\":{},\
             \"forward\":{},\"known\":{known},\"ready\":{ready},\"warning\":{}}}",
            serde_json::to_string(&j).map_err(|e| e.to_string())?,
            json_list(sections.iter().map(usize::to_string)),
            json_list(round.into_iter()),
            json_list(turns),
            json_list(shunted.iter().map(bool::to_string)),
            json_list(waits),
            way.left(&self.plan, &self.tracks),
            trip.nodes[START].forward,
            warning.map_or("null".into(), |w| text_json(&w)),
        ))
    }

    /// Sends the train on its way.
    pub fn send_journey(&mut self, now: Instant, json: &str) -> Result<(), String> {
        let j = read(json)?;
        if self.measures(j.address) {
            return Err(tr!(
                "the speed of {} is being measured",
                "{} si právě měří rychlost",
                "die Geschwindigkeit von {} wird gerade gemessen",
                self.train_name(j.address)
            ));
        }
        self.panel = now;
        let (name, goal) = self.start_journey(now, j)?;
        self.notify(tr!(
            "{name}: going to track {goal}",
            "{name}: jízda na kolej {goal}",
            "{name}: fährt nach Gleis {goal}"
        ));
        Ok(())
    }

    /// Returns the names of the train and of its destination.
    pub(super) fn start_journey(
        &mut self,
        now: Instant,
        mut j: Journey,
    ) -> Result<(String, String), String> {
        self.may_control()?;
        if !self.state.connected {
            return Err(tr!(
                "there is no connection to the command station",
                "není spojení s centrálou",
                "keine Verbindung zur Zentrale"
            ));
        }
        if self.programming_on_track() {
            return Err(tr!(
                "the train can start only after the programming of the decoder ends",
                "vlak se rozjede, až skončí programování dekodéru",
                "der Zug kann erst nach dem Ende der Decoderprogrammierung losfahren"
            ));
        }
        self.can_drive(j.address)?;
        let name = self.train_name(j.address);
        if let Some(run) = self.auto.runs.get(&j.address) {
            match run.stage {
                Stage::Parked => {}
                Stage::Faulty(_) => {
                    return Err(tr!(
                        "{name} has a fault. Check it and release its sections",
                        "{name} má poruchu. Zkontrolujte ho a uvolněte jeho úseky", "{name} hat eine Störung. Prüfen Sie den Zug und geben Sie seine Abschnitte frei"
                    ))
                }
                _ if run.journey.is_some() => {
                    return Err(tr!(
                        "{name} is already going somewhere",
                        "{name} už někam jede", "{name} fährt bereits irgendwohin"
                    ))
                }
                _ => {
                    return Err(tr!(
                        "{name} runs by its timetable. End it and wait until it gets home",
                        "{name} jezdí podle jízdního řádu. Ukončete ho a počkejte, až vlak dojede domů", "{name} fährt nach dem Fahrplan. Beenden Sie ihn und warten Sie, bis der Zug zu Hause ist"
                    ))
                }
            }
            let place = run.place().section;
            if self.plan.section_with(j.from) != Some(place) {
                return Err(tr!(
                    "{name} stands on track {}. If somebody has moved it by hand, release its \
                     sections",
                    "{name} stojí na koleji {}. Jestli ho někdo přendal, uvolněte jeho úseky", "{name} steht auf Gleis {}. Wenn jemand den Zug von Hand versetzt hat, geben Sie seine Abschnitte frei",
                    self.section_name(place)
                ));
            }
        }
        let (way, _) = self.plan_journey(&mut j)?;
        if let Some(problem) = self.journey_problem(&j, &way) {
            return Err(problem);
        }
        let (train, trip) = j.trip(&way, &self.plan, &self.tracks);
        let goal = self.section_name(trip.nodes[0].section);
        self.start_run(now, train, Arc::new(trip), Some(j));
        Ok((name, goal))
    }

    // ------------------------------------------------------------ for the automatic operation

    /// Is the train still where its journey starts?
    pub(super) fn before_journey(&self, run: &Run) -> bool {
        run.journey.is_some()
            && match run.stage {
                Stage::Acquiring | Stage::Standing { .. } | Stage::Asking { .. } => {
                    run.node == START
                }
                Stage::Setting { .. } => run.last_move.0 == START && run.speed == 0,
                _ => false,
            }
    }

    /// The user has changed his mind before the train left. It stays where it is.
    pub(super) fn cancel_journey(
        &mut self,
        now: Instant,
        mut run: Run,
        force: bool,
    ) -> Result<(), String> {
        let (units, _, obstacles) = self.situation(now);
        let guard = &mut self.auto.guard;
        if !force && !guard.may_stay(&units, &obstacles, run.address, START) {
            return Err(tr!(
                "CONFIRM: the other trains count on {} leaving. If it stays on track {}, some \
                 of them will not get home",
                "CONFIRM: ostatní vlaky počítají s tím, že {} odjede. Když zůstane stát na \
                 koleji {}, některý z nich nedojede domů", "CONFIRM: Die anderen Züge rechnen damit, dass {} abfährt. Bleibt der Zug auf Gleis {} stehen, kommen einige von ihnen nicht nach Hause",
                self.train_name(run.address),
                self.section_name(run.trip.nodes[START].section)
            ));
        }
        if let Stage::Setting { .. } = run.stage {
            self.give_back(now, &mut run);
        }
        let mut place = run.trip.nodes[START].clone();
        (place.stop, place.moves, place.distance) = (0, vec![], 0);
        run.train.stops.remove(0);
        run.trip = Arc::new(Trip { nodes: vec![place] });
        run.node = 0;
        run.lock = 0;
        if let Some(j) = &mut run.journey {
            j.points.clear();
        }
        self.auto.guard.renew(run.address);
        self.park(now, &mut run);
        self.auto.runs.insert(run.address, run);
        Ok(())
    }

    /// The train stands somewhere on its journey, so it may have stopped too soon.
    pub(super) fn can_move_up(&self, run: &Run) -> bool {
        let points = run.journey.as_ref().is_some_and(|j| !j.points.is_empty());
        let stands = matches!(
            run.stage,
            Stage::Parked | Stage::Asking { .. } | Stage::Standing { .. }
        );
        points && stands && run.node != START && run.speed == 0 && run.lock > 0
    }

    /// Section into which a standing train still reaches.
    pub(super) fn reaches_into(&self, run: &Run) -> Option<usize> {
        let mut behind = self.behind(run).into_iter();
        behind.find(|&s| self.occupied(s))
    }

    /// Sections behind the train that are not surely free yet.
    pub(super) fn behind(&self, run: &Run) -> Vec<usize> {
        let mut sections = self.tail(run.address, 0);
        // the track that the train has left by its last route, too
        sections.extend(&run.leaving);
        sections.retain(|&s| s != run.place().section);
        sections
    }

    /// The train goes on a little on the track where it has stopped.
    pub(super) fn move_up(&mut self, now: Instant, address: u16) -> Result<(), String> {
        let name = self.train_name(address);
        let run = self.auto.runs.get(&address);
        let Some(mut run) = run.filter(|r| self.can_move_up(r)).cloned() else {
            return Err(tr!(
                "{name} can not move up now",
                "{name} teď popojet nemůže",
                "{name} kann jetzt nicht vorrücken"
            ));
        };
        if self.state.power == Some(false) {
            return Err(tr!(
                "turn on the track power first",
                "nejdřív zapněte napájení kolejí",
                "schalten Sie zuerst die Gleisspannung ein"
            ));
        }
        let place = run.place().clone();
        let seconds = if place.standing {
            let track = &mut run.train.stops[place.stop].tracks[0];
            track.time = (track.time + MOVE_UP).min(300.0);
            track.time
        } else {
            self.rolling_time(&run).max(NO_ROUTE)
        };
        let arrival = Arrival {
            seconds: seconds - MOVE_UP,
            forward: place.forward,
            speed: coded(run.train.station_speed.into()),
        };
        run.resumed = Some(Resumed::Arriving(arrival));
        run.stage = Stage::Acquiring;
        run.sent = None;
        if !self.throttles.contains_key(&address) {
            self.foreign.remove(&address);
            self.acquire(now, address, false);
            run.acquired = true;
        }
        self.auto.runs.insert(address, run);
        Ok(())
    }

    /// Why a train can not get to its destination at all now.
    pub(super) fn way_blocked(&self, now: Instant, run: &Run) -> String {
        let (_, _, obstacles) = self.situation(now);
        let mut node = run.node;
        while let Some(m) = run.trip.nodes[node].moves.first() {
            if let Some(&s) = m.sections.iter().find(|s| obstacles.contains(s)) {
                let track = self.section_name(s);
                return match self.auto.owners.get(&s) {
                    Some(&a) => tr!(
                        "{} stands in the way, {track}",
                        "v cestě stojí {}, {track}",
                        "{} steht im Weg, {track}",
                        self.train_name(a)
                    ),
                    None => tr!(
                        "section {track} on the way is not free",
                        "v cestě není volný úsek {track}",
                        "Abschnitt {track} auf dem Weg ist nicht frei"
                    ),
                };
            }
            node = m.to;
        }
        tr!(
            "it would not get there now because of the other trains",
            "teď by se tam kvůli ostatním vlakům nedostal",
            "der Zug käme jetzt wegen der anderen Züge nicht dorthin"
        )
    }
}

pub(super) fn read(json: &str) -> Result<Journey, String> {
    serde_json::from_str(json).map_err(|e| {
        tr!(
            "the way can not be read: {e}",
            "cestu nejde přečíst: {e}",
            "der Weg kann nicht gelesen werden: {e}"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::Bench;
    use super::*;
    use crate::journey::Point;
    use crate::plan::{Plan, Side, Stop, StopTrack};
    use crate::routes::Tracks;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    fn journey(address: u16, from: u16, points: &[u16]) -> Journey {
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
            departure: Side::Any,
            faces_left: None,
            avoid: None,
            station_speed: 40,
            line_speed: 60,
            functions: vec![0],
            shunting: true,
        }
    }

    fn json(j: &Journey) -> String {
        serde_json::to_string(j).unwrap()
    }

    impl Bench {
        fn check(&self, j: &Journey) -> serde_json::Value {
            let answer = self.r.check_journey(&json(j)).unwrap();
            serde_json::from_str(&answer).unwrap()
        }

        fn send_journey(&mut self, j: &Journey) -> Result<(), String> {
            self.r.send_journey(self.t, &json(j))
        }

        fn send(&mut self, address: u16, from: u16, points: &[u16]) {
            self.send_journey(&journey(address, from, points)).unwrap();
        }

        /// Lets the trains go until this one stands at its destination.
        fn arrives(&mut self, address: u16, at: u16) {
            for _ in 0..600 {
                if !self.r.auto.runs.contains_key(&address) {
                    panic!("{:#?}", self.r.notices);
                }
                if self.parked(address) {
                    self.run(6.0);
                    let there = self.at(address).contains(&at);
                    assert!(there, "{:#?}", self.r.notices);
                    return;
                }
                self.run(0.5);
                self.no_accident();
            }
            panic!("{}", self.r.automation_json());
        }

        fn sent(&self, address: u16) -> serde_json::Value {
            let all = self.state()["automation"]["trains"].clone();
            let mut all = all.as_array().unwrap().iter();
            all.find(|t| t["address"] == address).unwrap().clone()
        }
    }

    #[test]
    fn there_and_back() {
        let mut z = Bench::with(&[11]);
        z.send(11, 5, &[12]);
        assert_eq!(z.sent(11)["journey"], "start");
        z.run(10.0);
        assert_eq!(z.sent(11)["journey"], "way");
        assert!(z.r.automated(11));
        z.arrives(11, 12);
        // it keeps its track, but the locomotive is free
        assert_eq!(z.sent(11)["journey"], "end");
        assert!(z.r.throttles.is_empty());
        let track = z.r.plan.section_with(12).unwrap();
        assert_eq!(z.r.auto.owners.get(&track), Some(&11));
        assert!(z.said("stands on track Buková 3"));
        // the timetable starts elsewhere
        let e = z.command("train 11 1").unwrap_err();
        assert!(e.contains("Send it there first"), "{e}");
        z.send(11, 12, &[5]);
        let e = z.command("train 11 1").unwrap_err();
        assert!(e.contains("when it arrives"), "{e}");
        z.arrives(11, 5);
        z.command("train 11 1").unwrap();
        z.run(20.0);
        z.no_accident();
        assert_ne!(z.at(11), [5]);
        assert!(z.sent(11)["journey"].is_null());
    }

    #[test]
    fn answer_for_the_panel() {
        let mut z = Bench::with(&[11, 14]);
        let answer = z.check(&journey(11, 5, &[11, 5]));
        let j: Journey = serde_json::from_value(answer["journey"].clone()).unwrap();
        // it follows from the timetable how Train 11 is turned at home
        assert_eq!(answer["known"], true);
        assert_eq!(answer["left"], answer["forward"] == j.faces_left.unwrap());
        assert!(answer["warning"].is_null());
        // the tracks of its timetable, with its own times
        let train = &z.r.plan.trains.iter().find(|t| t.address == 11).unwrap();
        let usual = f64::from(train.station_speed) / 40.0;
        let time = train.stops[1].tracks[0].time * usual;
        assert!((j.points[0].time.unwrap() - time).abs() < 0.06);
        // the journey sent back leads the same way
        let again = z.check(&j);
        assert_eq!(answer["round"], again["round"]);
        assert_eq!(answer["journey"], again["journey"]);
        let round = answer["round"].as_array().unwrap();
        assert_eq!(round.last().unwrap()[1], 0);

        // what the program does not know, and what is in the way
        z.r.plan.trains.clear();
        let answer = z.check(&journey(11, 5, &[11]));
        assert_eq!(
            (&answer["known"], &answer["forward"]),
            (&false.into(), &true.into())
        );
        let warning = |z: &Bench, j: &Journey| z.check(j)["warning"].as_str().unwrap().to_string();
        assert!(warning(&z, &journey(11, 5, &[8])).contains("is occupied"));
        assert!(warning(&z, &journey(11, 6, &[11])).contains("the track is empty"));
        z.sensor(29, true);
        z.sensor(27, true);
        let text = warning(&z, &journey(11, 5, &[11]));
        assert!(text.contains("the train will wait"), "{text}");
    }

    #[test]
    fn locomotive_without_a_timetable() {
        let mut z = Bench::with(&[11]);
        let faces_left = z.r.faces_left(11, z.r.plan.section_with(5).unwrap());
        let mut plan = z.r.plan().clone();
        plan.trains.clear();
        z.r.set_plan(plan);
        let mut j = journey(11, 5, &[11]);
        j.faces_left = faces_left;
        z.send_journey(&j).unwrap();
        z.arrives(11, 11);
        assert_eq!(
            z.r.faces_left(11, z.r.plan.section_with(11).unwrap()),
            faces_left
        );
        // it can be driven away by hand
        z.command("acquire 11").unwrap();
        z.run(1.0);
        z.command("speed 11 20").unwrap();
        assert!(z.r.auto.runs.is_empty() && z.r.auto.owners.is_empty());
    }

    /// The train stops too soon, with its end over the switches. It moves up and
    /// next time it stops at the right place by itself.
    #[test]
    fn moving_up() {
        let mut z = Bench::with(&[9]);
        let mut j = journey(9, 35, &[36]);
        z.send_journey(&j).unwrap();
        let e = z.command("move-up 9").unwrap_err();
        assert!(e.contains("can not move up"), "{e}");
        z.arrives(9, 36);
        assert_eq!(z.at(9), [37, 36]);
        let text = z.sent(9)["text"].to_string();
        assert!(
            text.contains("reaches into section Lipová throat"),
            "{text}"
        );
        let mut clicks = 0;
        while z.at(9) != [36] {
            z.command("move-up 9").unwrap();
            z.arrives(9, 36);
            clicks += 1;
            assert!(clicks < 20);
        }
        assert!(z.r.locks.is_empty() && z.r.throttles.is_empty());
        assert!(!z.sent(9)["text"].to_string().contains("reaches into"));
        j = journey(9, 36, &[35]);
        z.send_journey(&j).unwrap();
        z.arrives(9, 35);
        // the program remembers it, even after it is closed
        z.r.end_automation();
        z.restart();
        z.send(9, 35, &[36]);
        z.arrives(9, 36);
        assert_eq!(z.at(9), [36]);
    }

    #[test]
    fn turning_on_the_way() {
        let mut z = Bench::with(&[9]);
        let mut j = journey(9, 35, &[36]);
        j.points[0].time = Some(1.5);
        z.send_journey(&j).unwrap();
        z.arrives(9, 36);
        z.send(9, 36, &[35]);
        z.arrives(9, 35);
        // the same direction as in the beginning, so the timetable can start
        z.command("train 9 1").unwrap();
        z.run(30.0);
        z.no_accident();
    }

    /// The train waits at its stop for the given time and goes on by itself.
    #[test]
    fn stop_on_the_way() {
        for (points, turn) in [([11, 27, 5], false), ([11, 31, 5], true)] {
            let mut z = Bench::with(&[11]);
            let mut j = journey(11, 5, &points);
            (j.points[0].wait, j.points[0].turn) = (Some(20.0), turn);
            let answer = z.check(&j);
            assert_eq!(answer["waits"], serde_json::json!([0, 0, 20]));
            assert_eq!(answer["turns"][0], turn);
            z.send_journey(&j).unwrap();
            let (mut stood, mut text) = (0.0, String::new());
            for _ in 0..1200 {
                z.run(0.5);
                z.no_accident();
                if z.sent(11)["stage"] == "standing" {
                    stood += 0.5;
                    text = z.sent(11)["text"].as_str().unwrap().into();
                    assert_eq!(z.at(11), [11]);
                }
                if z.parked(11) {
                    break;
                }
            }
            assert!((18.0..22.0).contains(&stood), "{stood}");
            assert!(text.starts_with("stands, Buková 1,"), "{text}");
            z.arrives(11, 5);
        }
    }

    impl Bench {
        /// Only this train on the layout, standing on the track.
        fn standing(plan: Plan, address: u16, at: u16) -> Bench {
            let mut z = Bench::on(plan, None);
            z.dt = 0.05;
            z.s.trains.clear();
            z.s.place(address, Some(at));
            z.run(5.0);
            assert_eq!(z.at(address), [at]);
            z
        }
    }

    /// Shunts and returns the time. `whole` = up to the destination, otherwise only until
    /// the train has left the line again.
    fn shunted(plan: &Plan, address: u16, ways: [u16; 2], departure: Side, whole: bool) -> f64 {
        let [from, to] = ways;
        let mut z = Bench::standing(plan.clone(), address, from);
        let mut j = journey(address, from, &[to]);
        let faces_left = Some(z.s.faces_left(address));
        (j.departure, j.faces_left) = (departure, faces_left);
        let answer = z.check(&j);
        assert_eq!(answer["shunted"], serde_json::json!([true, false]));
        assert_eq!(answer["turns"], serde_json::json!([true, false]));
        let behind = answer["journey"]["points"][0]["sensor"].as_u64().unwrap() as u16;
        let start = z.t;
        z.send_journey(&j).unwrap();
        let mut turned = false;
        while !z.parked(address) {
            z.run(0.2);
            z.no_accident();
            let stands = z.r.throttles.get(&address).is_some_and(|t| t.speed == 0);
            if stands && !turned && z.at(address).contains(&behind) {
                z.run(1.0);
                let mut at = z.at(address);
                // without real lengths or with a long train it may have to go a bit further
                let measured = plan.sections.iter().any(|s| s.length.is_some());
                at.retain(|&s| whole && measured || (behind, s) != (17, 14));
                assert_eq!(at, [behind], "{address} stands on the switches");
                turned = true;
            }
            // not every train fits on the track next to the switch
            let at = z.at(address);
            if turned && !whole && (!at.contains(&behind) || behind == 17 && at.contains(&to)) {
                return (z.t - start).as_secs_f64();
            }
            assert!((z.t - start).as_secs() < 240, "{}", z.r.automation_json());
        }
        assert!(turned, "{address} has not turned behind the signal");
        // the simulator tells when a switch moves under a train
        assert!(z.s.notices.is_empty(), "{:?}", z.s.notices);
        let time = (z.t - start).as_secs_f64();
        z.arrives(address, to);
        while behind == 17 && z.at(address).contains(&behind) {
            // its stopping time on this track is only a guess
            z.command(&format!("move-up {address}")).unwrap();
            z.run(0.5);
            z.arrives(address, to);
        }
        z.run(6.0);
        // it still faces the same way, and everything behind it is free
        let track = z.r.plan.section_with(to).unwrap();
        assert_eq!(z.r.faces_left(address, track), faces_left);
        assert!(z.r.locks.is_empty() && z.r.throttles.is_empty());
        time
    }

    /// From track 5 to track 4 of the same station and back, on both sides.
    #[test]
    fn shunting_behind_the_signal() {
        for (plan, address) in [(Plan::test(), 16), (Plan::measured(), 9)] {
            for side in [Side::Left, Side::Right] {
                let time = shunted(&plan, address, [7, 3], side, true);
                assert!(time < 120.0, "{time}");
                shunted(&plan, address, [3, 7], side, true);
            }
        }
    }

    /// Every train over every pair of tracks.
    #[test]
    #[ignore = "long"]
    fn shunting_of_all_trains() {
        let plan = Plan::measured();
        std::thread::scope(|scope| {
            for part in 0..4 {
                let plan = &plan;
                scope.spawn(move || {
                    for t in plan.trains.iter().skip(part).step_by(4) {
                        for ways in [[7, 3], [4, 5], [5, 7], [3, 6]] {
                            for side in [Side::Left, Side::Right] {
                                if (ways, side) != ([3, 6], Side::Right) {
                                    shunted(plan, t.address, ways, side, false);
                                }
                            }
                        }
                    }
                });
            }
        });
    }

    /// Trains that turn on the line above a switch and go back over it the other way.
    fn turning_above_a_switch(plan: &Plan, address: u16, whole: bool) {
        let time = shunted(plan, address, [21, 39], Side::Left, whole);
        assert!(time < 120.0, "{time}");
    }

    #[test]
    fn shunting_above_a_switch() {
        turning_above_a_switch(&Plan::test(), 16, true);
        turning_above_a_switch(&Plan::measured(), 9, true);
    }

    #[test]
    #[ignore = "long"]
    fn shunting_of_all_trains_above_a_switch() {
        for plan in [Plan::test(), Plan::measured()] {
            std::thread::scope(|scope| {
                for t in &plan.trains {
                    let plan = &plan;
                    scope.spawn(move || turning_above_a_switch(plan, t.address, false));
                }
            });
        }
    }

    /// By a timetable, however the user has chosen the stopping time.
    #[test]
    fn shunting_above_a_switch_in_a_timetable() {
        let run = |plan: &Plan, seconds: f64| {
            let mut plan = plan.clone();
            let t = plan.trains.iter_mut().find(|t| t.address == 9).unwrap();
            let stop = |sensor, time, departure, wait| Stop {
                tracks: vec![StopTrack { sensor, time }],
                departure,
                wait,
                departs: None,
            };
            t.stops = vec![
                stop(21, 4.0, Side::Left, 10.0),
                stop(17, seconds, Side::Right, 0.0),
                stop(39, 5.0, Side::Left, 10.0),
                stop(17, 9.0, Side::Right, 0.0),
            ];
            let mut z = Bench::standing(plan, 9, 21);
            z.command("train 9 1").unwrap();
            let (mut there, mut back) = (false, false);
            for _ in 0..2400 {
                z.run(0.1);
                z.no_accident();
                assert!(z.s.notices.is_empty(), "{seconds} s: {:?}", z.s.notices);
                assert!(!z.said("Fault"), "{seconds} s: {:#?}", z.r.notices);
                let at = z.at(9);
                there |= at == [39];
                back |= there && at == [21];
                let known = [21, 20, 17, 39, 14];
                assert!(at.iter().all(|s| known.contains(s)), "{at:?}");
            }
            assert!(there && back, "{seconds} s: {}", z.r.automation_json());
        };
        std::thread::scope(|scope| {
            for seconds in [0.0, 1.0, 4.0, 8.0, 12.0, 20.0] {
                scope.spawn(move || run(&Plan::measured(), seconds));
                scope.spawn(move || run(&Plan::test(), seconds));
            }
        });
    }

    /// The section in front of the place where it turns has to be free, because the train may
    /// get there. Nobody else is let in until it stands.
    #[test]
    fn turning_above_a_switch_waits() {
        let mut z = Bench::standing(Plan::measured(), 9, 21);
        z.sensor(14, true);
        let mut j = journey(9, 21, &[39]);
        (j.departure, j.faces_left) = (Side::Left, Some(z.s.faces_left(9)));
        // it goes around it, unless somebody has come there only after the way was chosen
        let answer = z.check(&j);
        assert_eq!(answer["shunted"], serde_json::json!([false, false]));
        j.avoid = Some(vec![]);
        z.send_journey(&j).unwrap();
        z.run(20.0);
        assert_eq!(z.at(9), [21], "{}", z.r.automation_json());
        z.sensor(14, false);
        let next = z.r.plan.section_with(14).unwrap();
        let into = |r: &&crate::routes::Route| r.parts.iter().any(|p| p.section == next);
        let into = z.r.tracks.routes.iter().find(into).unwrap().clone();
        let mut kept = false;
        while !z.parked(9) {
            z.run(0.2);
            z.no_accident();
            if z.at(9) == [17] && z.r.throttles[&9].speed > 0 && !kept {
                kept = z.r.check(z.t, &into, None).is_err();
                assert!(kept);
            }
        }
        assert!(kept);
        z.run(6.0);
        assert!(z.r.locks.is_empty(), "{}", z.r.automation_json());
    }

    /// Stop while the train is on its way to the turn: nobody knows how far it got, so it
    /// takes its time again or gives up, but no switch moves under it.
    #[test]
    fn stops_while_turning_above_a_switch() {
        for after in [4.0, 7.0, 10.0, 13.0, 15.0, 16.0, 17.0, 18.0, 20.0, 23.0] {
            let mut z = Bench::standing(Plan::measured(), 9, 21);
            let mut j = journey(9, 21, &[39]);
            (j.departure, j.faces_left) = (Side::Left, Some(z.s.faces_left(9)));
            z.send_journey(&j).unwrap();
            z.run(after);
            z.command("pause").unwrap();
            z.run(20.0);
            z.command("resume").unwrap();
            for _ in 0..1200 {
                z.run(0.1);
                assert!(z.s.notices.is_empty(), "{after} s: {:?}", z.s.notices);
            }
            let gave_up = z.said("it can not turn on");
            assert!(
                z.at(9).contains(&39) || gave_up,
                "{after} s: {:#?}",
                z.r.notices
            );
        }
    }

    /// A timetable may shunt as well: a stop without waiting on the section of the line.
    #[test]
    fn shunting_in_a_timetable() {
        let mut plan = Plan::test();
        let t = plan.trains.iter_mut().find(|t| t.address == 16).unwrap();
        let stop = |sensor, time, departure, wait| Stop {
            tracks: vec![StopTrack { sensor, time }],
            departure,
            wait,
            departs: None,
        };
        let home = t.stops[0].tracks[0].time;
        t.stops = vec![
            stop(3, home, Side::Left, 10.0),
            stop(30, 6.0, Side::Left, 0.0),
            stop(7, 4.0, Side::Left, 10.0),
            stop(30, 6.0, Side::Right, 0.0),
        ];
        t.stops[1].departure = Side::Right;
        let mut z = Bench::standing(plan, 16, 3);
        z.command("train 16 1").unwrap();
        let (mut there, mut back) = (false, false);
        for _ in 0..1600 {
            z.run(0.25);
            z.no_accident();
            let at = z.at(16);
            there |= at == [7];
            back |= there && at == [3];
            assert!(at.iter().all(|s| [3, 7, 15, 16, 30].contains(s)), "{at:?}");
        }
        assert!(there && back, "{}", z.r.automation_json());
    }

    /// The train must not run past a signal at stop only because the section in front of it
    /// is silent. It stops there and goes on when it gets the route.
    #[test]
    fn silent_section_in_front_of_a_signal() {
        for (plan, blocked) in [
            (Plan::test(), false),
            (Plan::test(), true),
            (Plan::measured(), false),
            (Plan::measured(), true),
        ] {
            let mut z = Bench::standing(plan, 11, 11);
            z.dead = Some(29);
            let mut j = journey(11, 11, &[5]);
            j.departure = Side::Right;
            z.send_journey(&j).unwrap();
            let throat = z.r.plan.section_with(15).unwrap();
            let line = z.r.plan.section_with(31).unwrap();
            let (mut stood, mut entered) = (0.0, false);
            while !z.parked(11) {
                if blocked && z.at(11) == [31] {
                    // another train has the throat of the station for a while
                    z.r.auto.owners.insert(throat, 99);
                }
                z.run(0.1);
                let at = z.at(11);
                assert!(!at.contains(&15) || !z.r.auto.owners.contains_key(&throat));
                entered |= at.contains(&15);
                if at == [29] && z.r.throttles[&11].speed == 0 {
                    stood += 0.1;
                    // nobody can tell yet whether it has left the line
                    let owner = z.r.auto.owners.get(&line);
                    assert!(owner == Some(&11) || z.r.route_over(line).is_some());
                }
                if stood > 30.0 && z.r.auto.owners.get(&throat) == Some(&99) {
                    z.r.auto.owners.remove(&throat);
                }
                assert!(stood < 60.0, "{}", z.r.automation_json());
            }
            assert!(z.said("does not report it"), "{:#?}", z.r.notices);
            assert!(!z.said("Fault"), "{:#?}", z.r.notices);
            assert!(entered && (stood > 30.0) == blocked, "{stood}");
            assert!(z.s.notices.is_empty(), "{:?}", z.s.notices);
            z.dead = None;
            z.arrives(11, 5);
            assert_eq!(z.r.auto.owners.len(), 1, "{:?}", z.r.auto.owners);
        }
    }

    /// Track 1 of the station is silent: the train does not run through it.
    #[test]
    fn silent_destination() {
        for plan in [Plan::test(), Plan::measured()] {
            let mut z = Bench::standing(plan, 11, 11);
            z.dead = Some(5);
            let mut j = journey(11, 11, &[5]);
            j.departure = Side::Right;
            z.send_journey(&j).unwrap();
            for _ in 0..1800 {
                z.run(0.1);
                let at = z.at(11);
                assert!(
                    at.iter().all(|s| [11, 1, 31, 29, 15, 5].contains(s)),
                    "{at:?}"
                );
            }
            assert_eq!(z.at(11), [5]);
            assert!(
                z.said("does not report it") && z.said("Fault"),
                "{:#?}",
                z.r.notices
            );
        }
    }

    /// Journeys between all tracks where a train may stand, on both sides, in several threads.
    /// The closure gets the sections of the way and whether it ends behind a signal.
    fn every_journey(plan: &Plan, ride: impl Fn(Bench, &Journey, &[u16], bool) + Sync) {
        let address = plan.locomotives[0].address;
        let mut ends: Vec<u16> = Tracks::new(plan)
            .routes
            .iter()
            .filter_map(|r| plan.sections[r.start].sensor)
            .collect();
        ends.sort_unstable();
        ends.dedup();
        std::thread::scope(|scope| {
            for part in 0..4 {
                let (ends, ride) = (&ends, &ride);
                scope.spawn(move || {
                    for &from in ends.iter().skip(part).step_by(4) {
                        for (to, side) in ends
                            .iter()
                            .flat_map(|&to| [(to, Side::Left), (to, Side::Right)])
                        {
                            let mut z = Bench::standing(plan.clone(), address, from);
                            let mut j = journey(address, from, &[to]);
                            (j.departure, j.faces_left) = (side, Some(z.s.faces_left(address)));
                            if from == to || z.send_journey(&j).is_err() {
                                continue;
                            }
                            let answer = z.check(&j);
                            let way: Vec<u16> = answer["sections"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .filter_map(|s| plan.sections[s.as_u64().unwrap() as usize].sensor)
                                .collect();
                            let shunts = answer["shunted"].as_array().unwrap();
                            ride(z, &j, &way, shunts.last() == Some(&true.into()));
                        }
                    }
                });
            }
        });
    }

    /// On another layout with short tracks: the train does not get beyond the end of its way
    /// when the sensor there is silent. Only behind a signal the next section, which is
    /// reserved for it, has to tell.
    #[test]
    fn silent_destination_everywhere() {
        let plan = crate::profiles::example();
        let rides = AtomicUsize::new(0);
        every_journey(&plan, |mut z, j, way, behind| {
            let to = j.points[0].sensor;
            if plan.sections[plan.section_with(to).unwrap()].dead_end {
                return;
            }
            z.dead = Some(to);
            for _ in 0..3000 {
                z.run(0.1);
                let at = z.at(j.address);
                let out = at.iter().filter(|s| **s != j.from && !way.contains(s));
                assert!(out.count() <= behind.into(), "{j:?} {at:?}");
                if z.said("Fault") {
                    break;
                }
            }
            let told = ["does not report it", "did not notice the train"];
            assert!(
                z.said(told[usize::from(behind)]),
                "{j:?} {:#?}",
                z.r.notices
            );
            assert!(z.s.notices.is_empty(), "{j:?} {:?}", z.s.notices);
            rides.fetch_add(1, Relaxed);
        });
        assert!(rides.into_inner() > 100);
    }

    /// Bad contact in any section of the way holds the train up at most for a moment.
    #[test]
    fn bad_contact_everywhere() {
        let plan = crate::profiles::example();
        let stops = AtomicUsize::new(0);
        every_journey(&plan, |mut z, j, _, _| {
            let mut before = vec![];
            for _ in 0..3000 {
                z.run(0.1);
                let at = z.at(j.address);
                if at.len() == 1 && at != before && !z.parked(j.address) {
                    z.dead = Some(at[0]);
                    z.sensor(at[0], false);
                    z.run(2.5);
                    let stands = z.r.throttles.get(&j.address).is_some_and(|t| t.speed == 0);
                    stops.fetch_add(stands.into(), Relaxed);
                    z.dead = None;
                    let still = z.at(j.address).contains(&at[0]);
                    z.sensor(at[0], still);
                }
                before = at;
                if z.parked(j.address) {
                    break;
                }
            }
            assert!(z.parked(j.address), "{j:?} {:#?}", z.r.notices);
            assert!(!z.said("Fault"), "{j:?} {:#?}", z.r.notices);
            assert!(!z.said("does not report it"), "{j:?} {:#?}", z.r.notices);
            assert!(z.s.notices.is_empty(), "{j:?} {:?}", z.s.notices);
        });
        assert!(stops.into_inner() > 20);
    }

    /// The section where a train turns is silent, so it goes on to the next one, which has
    /// to be free, and comes back from there.
    #[test]
    fn silent_section_behind_the_signal() {
        for plan in [Plan::test(), Plan::measured()] {
            let mut z = Bench::standing(plan, 16, 7);
            z.dead = Some(29);
            let mut j = journey(16, 7, &[5]);
            (j.departure, j.faces_left) = (Side::Left, Some(z.s.faces_left(16)));
            let answer = z.check(&j);
            assert_eq!(answer["journey"]["points"][0]["sensor"], 29, "{answer}");
            z.send_journey(&j).unwrap();
            let line = z.r.plan.section_with(31).unwrap();
            let mut over = 0.0;
            while !z.parked(16) {
                z.run(0.1);
                let at = z.at(16);
                assert!(at.iter().all(|s| [7, 15, 29, 31, 5].contains(s)), "{at:?}");
                if at.contains(&31) {
                    over += 0.1;
                    assert!(z.r.auto.owners.get(&line) == Some(&16) || over < 2.0);
                }
                assert!(over < 60.0, "{}", z.r.automation_json());
            }
            assert!(over > 0.0, "it was seen only there");
            assert!(!z.said("Fault"), "{:#?}", z.r.notices);
            assert!(z.s.notices.is_empty(), "{:?}", z.s.notices);
            z.dead = None;
            z.arrives(16, 5);
            assert_eq!(z.r.auto.owners.len(), 1, "{:?}", z.r.auto.owners);
        }
    }

    /// Closed while the train is shunting: it finishes after the start.
    #[test]
    fn restarts_while_shunting() {
        for period in [2.3, 3.7] {
            let mut z = Bench::standing(Plan::test(), 16, 7);
            let mut j = journey(16, 7, &[3]);
            (j.departure, j.faces_left) = (Side::Left, Some(z.s.faces_left(16)));
            z.send_journey(&j).unwrap();
            let mut restarts = 0;
            loop {
                z.run(period);
                z.no_accident();
                let offered = z.restart();
                if offered.is_empty() {
                    break;
                }
                assert_eq!(offered, [16]);
                z.restore(&offered);
                restarts += 1;
                assert!(restarts < 80, "{}", z.r.automation_json());
            }
            assert!(restarts > 5);
            assert_eq!(z.at(16), [3]);
        }
    }

    /// The section behind the one where the train turns belongs to it, too.
    #[test]
    fn shunting_waits_for_the_line() {
        let mut z = Bench::standing(Plan::test(), 16, 7);
        z.sensor(32, true);
        let mut j = journey(16, 7, &[30, 3]);
        (j.departure, j.faces_left) = (Side::Left, Some(z.s.faces_left(16)));
        z.send_journey(&j).unwrap();
        z.run(20.0);
        assert_eq!(z.at(16), [7], "{}", z.r.automation_json());
        z.sensor(32, false);
        z.arrives(16, 3);
    }

    /// A train that does not fit between the switches and the next section stops there.
    #[test]
    fn shunting_with_too_long_a_train() {
        let mut plan = Plan::measured();
        let line = plan.section_with(30).unwrap();
        plan.sections[line].length = Some(40);
        let mut z = Bench::standing(plan, 16, 7);
        let mut j = journey(16, 7, &[3]);
        (j.departure, j.faces_left) = (Side::Left, Some(z.s.faces_left(16)));
        z.send_journey(&j).unwrap();
        z.run(90.0);
        assert!(z.said("it can not turn here"), "{:#?}", z.r.notices);
        let before = z.at(16);
        assert!(before.contains(&30), "{before:?}");
        z.run(10.0);
        assert_eq!(z.at(16), before, "it stands");
    }

    /// Closed while the train stands at its stop: it goes on to the destination.
    #[test]
    fn restart_at_a_stop() {
        let mut z = Bench::with(&[11]);
        let mut j = journey(11, 5, &[11, 27, 5]);
        j.points[0].wait = Some(60.0);
        z.send_journey(&j).unwrap();
        for _ in 0..200 {
            z.run(0.5);
            if z.sent(11)["stage"] == "standing" {
                break;
            }
        }
        z.run(3.0);
        assert_eq!(z.restart(), [11]);
        z.restore(&[11]);
        z.arrives(11, 5);
    }

    /// Around the loop the train comes home turned the other way.
    #[test]
    fn turned_around_by_the_loop() {
        let mut z = Bench::with(&[17]);
        let home = z.r.plan.section_with(6).unwrap();
        let before = z.r.faces_left(17, home).unwrap();
        z.send(17, 6, &[7]);
        z.arrives(17, 7);
        z.send(17, 7, &[11, 6]);
        z.arrives(17, 6);
        assert_eq!(z.r.faces_left(17, home), Some(!before));
        let refused = |z: &mut Bench| {
            let e = z.command("train 17 1").unwrap_err();
            assert!(e.starts_with("CONFIRM: ") && e.contains("facing the other way"));
        };
        refused(&mut z);
        // released for the others it still stands the same way
        z.command("train-clear 17 1").unwrap();
        assert_eq!(z.r.faces_left(17, home), Some(!before));
        // and after the program is closed, more than once
        for _ in 0..2 {
            assert!(z.restart().is_empty(), "nobody is on the way");
            assert_eq!(z.r.faces_left(17, home), Some(!before));
            let answer = z.check(&journey(17, 6, &[27]));
            assert_eq!(answer["known"], true);
            assert_ne!(answer["forward"], answer["left"] == before);
            refused(&mut z);
        }
        // the user has turned it round by hand
        z.command("train 17 1 1").unwrap();
        assert!(z.r.automated(17));
        assert_eq!(z.r.faces_left(17, home), Some(before));
    }

    /// A train that somebody has sent to a track stands there after the start, too.
    #[test]
    fn arrived_before_the_end() {
        let mut z = Bench::with(&[17]);
        z.send(17, 6, &[7]);
        z.arrives(17, 7);
        let track = z.r.plan.section_with(7).unwrap();
        for confirmed in [false, true, true] {
            assert!(z.restart().is_empty(), "nobody is on the way");
            let offered = z.offered();
            assert_eq!(offered.len(), 1, "{offered:?}");
            assert_eq!(offered[0]["address"], 17);
            assert_eq!(offered[0]["section"], track);
            assert_eq!(offered[0]["parked"], true);
            assert_eq!(offered[0]["problem"], serde_json::Value::Null);
            assert!(!z.r.automated(17));
            if confirmed {
                z.sent.clear();
                z.command("restore 17").unwrap();
                z.run(5.0);
                assert!(z.parked(17) && z.offered().is_empty());
                assert_eq!(z.r.auto.owners.get(&track), Some(&17));
                assert!(!z.said("paused"), "nobody would go on");
                let moves = |b: &Vec<u8>| matches!(b[0], 0xA0 | 0xA1 | 0xB0);
                assert!(!z.sent.iter().any(moves), "{:X?}", z.sent);
            }
        }
        // back at home there is nothing to ask about
        z.send(17, 7, &[6]);
        z.arrives(17, 6);
        z.restart();
        assert!(z.offered().is_empty());
        // and the one who stood elsewhere has been taken away
        z.send(17, 6, &[7]);
        z.arrives(17, 7);
        z.s.place_home();
        z.restart();
        assert_eq!(
            z.offered()[0]["problem"],
            "the sensor does not see it there"
        );
        assert!(z.command("restore 17").is_err() && !z.r.automated(17));
    }

    /// The user has to agree with each of the trains, also when another one was on its way.
    #[test]
    fn arrived_before_the_end_among_others() {
        let mut z = Bench::with(&[11, 17]);
        z.send(17, 6, &[7]);
        z.arrives(17, 7);
        z.command("train 11 1").unwrap();
        while !z.at(11).contains(&15) {
            z.run(0.1);
        }
        assert_eq!(z.restart(), [11]);
        assert_eq!(z.offered().len(), 2);
        z.command("restore 11").unwrap();
        assert!(!z.r.automated(17) && z.offered().len() == 1);
        z.command("restore 17").unwrap();
        assert!(z.parked(17) && z.offered().is_empty());
        z.command("resume").unwrap();
        z.run(20.0);
        z.no_accident();
    }

    /// The shortest way to the neighboring track leads around the return loop.
    #[test]
    fn around_the_loop_to_the_next_track() {
        let mut z = Bench::with(&[17]);
        let track = |z: &Bench, s| z.r.plan.section_with(s).unwrap();
        let before = z.r.faces_left(17, track(&z, 6)).unwrap();
        let answer = z.check(&journey(17, 6, &[7]));
        let way: Vec<usize> = [37, 40, 38, 37, 7].map(|s| track(&z, s)).into();
        assert_eq!(answer["sections"], serde_json::json!(way));
        assert_eq!(answer["turns"], serde_json::json!([false]));
        z.send(17, 6, &[7]);
        z.arrives(17, 7);
        assert!(z.r.locks.is_empty() && !z.said("did not notice"));
        assert_eq!(z.r.faces_left(17, track(&z, 7)), Some(!before));
        // and back the other way round
        z.send(17, 7, &[6]);
        z.arrives(17, 6);
        assert_eq!(z.r.faces_left(17, track(&z, 6)), Some(before));
        z.command("train 17 1").unwrap();
    }

    #[test]
    fn closed_in_the_loop() {
        for period in [1.3, 2.1, 2.9] {
            let mut z = Bench::with(&[17]);
            z.send(17, 6, &[7]);
            let mut places = vec![];
            z.run(7.0);
            for i in 0.. {
                assert!(i < 100, "{}", z.r.automation_json());
                let offered = z.restart();
                if offered.is_empty() {
                    break;
                }
                places.push(z.at(17));
                z.restore(&offered);
                // long enough for a departure, too
                z.run(period * f64::from(1 + i % 4));
                z.no_accident();
            }
            assert_eq!(z.at(17), [7]);
            // its end was still in the throat, too
            let twice = |p: &Vec<u16>| p.len() > 1 && p.contains(&37);
            assert!(places.iter().filter(|p| twice(p)).count() > 1, "{places:?}");
            z.run(6.0);
            assert!(z.r.locks.is_empty());
        }
    }

    /// Driven by hand it may come back turned round.
    #[test]
    fn direction_after_driving_by_hand() {
        let mut z = Bench::with(&[17]);
        let home = z.r.plan.section_with(6).unwrap();
        let before = z.r.faces_left(17, home).unwrap();
        z.send(17, 6, &[7]);
        z.arrives(17, 7);
        z.send(17, 7, &[11, 6]);
        z.arrives(17, 6);
        z.restart();
        let known = |z: &Bench| z.r.memory.facing.contains_key(&17);
        // a bad contact of a standing locomotive means nothing
        z.sensor(6, false);
        z.run(10.0);
        z.sensor(6, true);
        z.run(1.0);
        assert!(known(&z));
        let ahead = |s: usize| z.r.plan.signals[s].left != before;
        let mut routes = z.r.tracks.routes.iter();
        let route = routes.find(|x| x.start == home && ahead(x.signal)).unwrap();
        let (signal, target) = (route.signal, route.target);
        z.command(&format!("route {signal} {target}")).unwrap();
        z.command("acquire 17").unwrap();
        z.run(3.0);
        z.command("speed 17 60").unwrap();
        z.run(1.0);
        assert!(known(&z), "it is still there");
        for _ in 0..600 {
            z.run(0.1);
            if !z.at(17).contains(&6) {
                break;
            }
        }
        z.run(1.0);
        assert!(!known(&z), "{:?}", z.at(17));
        assert_eq!(z.r.faces_left(17, home), Some(before));
        assert!(z.r.positions().facing.is_empty());
    }

    #[test]
    fn called_off_before_the_start() {
        for seconds in [0.0, 0.1, 0.6, 1.0, 1.4] {
            let mut z = Bench::with(&[11]);
            z.send(11, 5, &[11]);
            z.run(seconds);
            if z.sent(11)["journey"] != "start" {
                continue;
            }
            z.command("train-take 11").unwrap();
            assert!(z.parked(11) && z.r.locks.is_empty(), "{seconds}");
            z.run(5.0);
            assert_eq!(z.at(11), [5]);
            z.no_accident();
            assert!(z.r.throttles.is_empty());
            assert!(z.r.positions().trains.is_empty());
            // from the same place anywhere
            z.send(11, 5, &[11]);
            z.run(3.0);
            z.command("train-take 11").unwrap();
            assert!(z.said("manual control"), "it has left already");
        }
    }

    #[test]
    fn what_can_not_start() {
        let mut z = Bench::with(&[11, 14]);
        let refused = |z: &mut Bench, j: Journey, why: &str| {
            let e = z.send_journey(&j).unwrap_err();
            assert!(e.contains(why), "{why}: {e}");
            assert!(!z.r.auto.runs.contains_key(&j.address) || z.r.automated(j.address));
        };
        refused(&mut z, journey(11, 6, &[11]), "the track is empty");
        refused(&mut z, journey(11, 5, &[8]), "is occupied");
        refused(&mut z, journey(999, 5, &[11]), "is not in the list");
        z.command("power 0").unwrap();
        refused(&mut z, journey(11, 5, &[11]), "turn on the track power");
        z.command("power 1").unwrap();
        z.run(6.0);
        z.command("train 14 1").unwrap();
        refused(&mut z, journey(14, 8, &[11]), "by its timetable");
        z.send(11, 5, &[11]);
        refused(&mut z, journey(11, 5, &[12]), "is already going somewhere");
        assert!(z.r.send_journey(z.t, "{}").is_err());
    }

    /// The train does not leave until it can get all the way.
    #[test]
    fn waits_for_a_train_in_the_way() {
        let mut z = Bench::with(&[11, 17]);
        z.send(11, 5, &[11]);
        z.arrives(11, 11);
        z.send(17, 6, &[11, 27]);
        z.run(20.0);
        let train = z.sent(17);
        assert_eq!(train["journey"], "start");
        let text = train["text"].as_str().unwrap();
        assert!(text.contains("Train 11 stands in the way"), "{text}");
        z.send(11, 11, &[5]);
        z.arrives(11, 5);
        z.arrives(17, 27);
    }

    #[test]
    fn stop_and_continue() {
        let mut z = Bench::with(&[11]);
        z.send(11, 5, &[11]);
        z.run(12.0);
        z.command("stop").unwrap();
        z.run(5.0);
        let place = z.at(11);
        z.run(10.0);
        assert_eq!(z.at(11), place);
        z.command("resume").unwrap();
        z.arrives(11, 11);
    }

    #[test]
    fn changes_of_the_plan_on_the_way() {
        let mut z = Bench::with(&[11]);
        z.send(11, 5, &[11]);
        z.run(12.0);
        let mut plan = z.r.plan().clone();
        plan.trains.clear();
        z.r.can_change_plan(&plan).unwrap();
        z.r.set_plan(plan.clone());
        assert!(z.r.automated(11));
        plan.locomotives.retain(|l| l.address != 11);
        assert!(z.r.can_change_plan(&plan).is_err());
        plan = z.r.plan().clone();
        plan.sections[0].name = "x".into();
        assert!(z.r.can_change_plan(&plan).is_err());
        z.arrives(11, 11);
        plan.sections[0].name.clear();
        plan.locomotives.retain(|l| l.address != 11);
        z.r.can_change_plan(&plan).unwrap();
        z.r.set_plan(plan);
        assert!(z.r.auto.runs.is_empty() && z.r.auto.owners.is_empty());
    }

    /// Closed again and again on the way, the train still gets there.
    #[test]
    fn restarts_on_the_way() {
        for period in [2.1, 2.9, 4.3] {
            let mut z = Bench::with(&[9]);
            let mut plan = z.r.plan().clone();
            let faces_left = z.r.faces_left(9, plan.section_with(35).unwrap());
            plan.trains.clear();
            z.r.set_plan(plan);
            let mut j = journey(9, 35, &[36]);
            // nothing else tells how long the track is
            j.points[0].time = Some(1.5);
            j.faces_left = faces_left;
            z.send_journey(&j).unwrap();
            let mut restarts = 0;
            loop {
                z.run(period);
                z.no_accident();
                let offered = z.restart();
                if offered.is_empty() {
                    break;
                }
                assert_eq!(offered, [9]);
                z.restore(&offered);
                restarts += 1;
                assert!(restarts < 60);
            }
            assert_eq!(z.at(9), [36]);
            assert!(restarts > 2, "{restarts}");
        }
    }

    /// Trains with timetables and trains sent here and there at the same time.
    /// Nothing collides and everybody can always get home.
    /// The train would hit the buffer stop.
    fn too_short(z: &Bench, address: u16, sensor: u16) -> bool {
        const DEAD_ENDS: [u16; 7] = [8, 19, 21, 22, 35, 36, 39];
        DEAD_ENDS.contains(&sensor) && !z.s.fits(address, sensor)
    }

    fn busy(seed: u64) {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut random = |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        let sent = [11u16, 17, 9];
        let mut z = Bench::with(&[11, 17, 9, 16, 13, 14]);
        for a in [16, 13, 14] {
            z.command(&format!("train {a} 1")).unwrap();
        }
        // not the only tracks where the others can stop
        let goals = [4, 5, 6, 7, 11, 12, 13, 14, 27, 28, 29, 30, 35, 36, 39];
        let (mut arrived, mut called_off) = (0, 0);
        for _ in 0..500 {
            z.run(2.0);
            z.no_accident();
            for a in sent {
                // it has stopped too soon and somebody has to help it
                let train = z.r.auto.runs.contains_key(&a).then(|| z.sent(a));
                if train.is_some_and(|t| t["text"].to_string().contains("reaches into")) {
                    let _ = z.command(&format!("move-up {a}"));
                    continue;
                }
                let run = z.r.auto.runs.get(&a);
                if run.is_some_and(Run::active) {
                    // sometimes the user changes his mind
                    if z.sent(a)["journey"] == "start" && random(12) == 0 {
                        let answer = z.command(&format!("train-take {a}"));
                        called_off += usize::from(answer.is_ok());
                    }
                    continue;
                }
                arrived += usize::from(run.is_some_and(|r| r.lock > 0));
                let from = match run {
                    Some(r) => z.r.sensor(r.place().section).unwrap(),
                    None => z.at(a)[0],
                };
                let mut points = vec![goals[random(goals.len())]];
                if random(3) == 0 {
                    points.insert(0, goals[random(goals.len())]);
                }
                let mut j = journey(a, from, &points);
                if points.len() > 1 && random(2) == 0 {
                    j.points[0].wait = Some(random(40) as f64);
                }
                // people do not send a train to a track where it does not fit
                let way = j.find(&z.r.plan, &z.r.tracks);
                if way.is_err() || j.points.iter().any(|p| too_short(&z, a, p.sensor)) {
                    continue;
                }
                // occupied tracks are refused, then it tries another one
                let _ = z.send_journey(&j);
            }
        }
        for a in sent {
            if z.r.automated(a) && z.sent(a)["journey"] == "start" {
                let _ = z.command(&format!("train-take {a}"));
            }
        }
        z.command("trains-off").unwrap();
        for _ in 0..600 {
            if !z.r.auto.runs.values().any(Run::active) {
                println!("seed {seed}: {arrived} arrived, {called_off} called off");
                assert!(arrived > 4, "{seed}: {arrived}");
                return;
            }
            z.run(2.0);
            z.no_accident();
            for a in sent {
                let train = z.r.auto.runs.contains_key(&a).then(|| z.sent(a));
                if train.is_some_and(|t| t["text"].to_string().contains("reaches into")) {
                    let _ = z.command(&format!("move-up {a}"));
                }
            }
        }
        panic!("{seed}: {}", z.r.automation_json());
    }

    #[test]
    fn together_with_timetables() {
        let all: Vec<_> = (1..=4)
            .map(|seed| std::thread::spawn(move || busy(seed)))
            .collect();
        all.into_iter().for_each(|t| t.join().unwrap());
    }

    #[test]
    #[ignore = "long"]
    fn together_with_timetables_many() {
        // the last ones need more trains to stay away for a while
        let all: Vec<_> = (5..=12)
            .chain([58, 79, 121])
            .map(|seed| std::thread::spawn(move || busy(seed)))
            .collect();
        all.into_iter().for_each(|t| t.join().unwrap());
    }
}
