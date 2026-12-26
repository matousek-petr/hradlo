//! Memory of the places of automatic trains, so that the traffic can go on
//! after the program has been closed, and of the positions of switches.
//!
//! The places are stored continuously. After the next start they are only an
//! offer: the program compares them with the sensors and the user confirms them,
//! because somebody may have moved the trains by hand in the meantime. Confirmed
//! trains stay paused until the user lets the traffic go on. A train sent somewhere
//! is offered even when it has arrived, because only this memory knows where it stands.
//!
//! The direction in which a locomotive stands is remembered too, even when nobody
//! is on the way. It may have been turned round by a loop, and its timetable would
//! say something else.
//!
//! Switches are shown as they were last seen, but nothing relies on it: a route
//! sends its commands to them anyway. Nothing moves by itself after the start.
//!
//! Places are described by sensors, signals and switches, not by indexes, so
//! that a place that no longer exists on a changed plan is recognized.

use crate::lang::pick;
use crate::tr;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::clock::Clock;
use super::{json_list, text_json, Controller};
use crate::deadlock::Witness;
use crate::journey::Journey;
use crate::plan::{Plan, Train};
use crate::routes::Route;
use crate::trips::{Node, Trip};

/// How often the places are looked at.
const PERIOD: Duration = Duration::from_millis(200);
/// The model time is stored after this many seconds of it.
const CLOCK_STEP: f64 = 600.0;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Positions {
    /// Milliseconds since 1970 when the trains were last seen like this.
    pub time: u64,
    pub trains: Vec<Position>,
    /// Positions of the switches. The command station does not tell them after
    /// the start, and an unknown switch under a train would block the others.
    /// As the messages say it, without regard to `plan::Switch::inverted`.
    #[serde(default)]
    pub switches: BTreeMap<u16, bool>,
    /// The order in which they can all get home.
    #[serde(default)]
    pub witness: [Witness; 2],
    /// Model time.
    #[serde(default)]
    pub clock: Clock,
    /// Where trains sent by the user stop, if not as in the timetables.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub times: Vec<StopTime>,
    /// Address -> how the locomotive has been left on its track.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facing: BTreeMap<u16, Facing>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Facing {
    /// Sensor of the track. The direction is not known anywhere else.
    pub sensor: u16,
    /// Its front points left.
    pub left: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StopTime {
    pub address: u16,
    pub sensor: u16,
    /// Seconds from entering the track, at this percentage of full speed.
    pub time: f64,
    pub speed: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Position {
    pub address: u16,
    pub on: bool,
    /// It had finished at home. The others count with it, because it may be
    /// switched on again and will need a way out.
    #[serde(default)]
    pub parked: bool,
    /// Where the train stands or where its route starts.
    pub place: Place,
    /// The route the train has, if it has not reached its end.
    pub ride: Option<Ride>,
    /// Set if the train had just come there and was still moving.
    pub arriving: Option<Arrival>,
    /// Sensors of sections behind it that it has not left yet.
    pub leaving: Vec<u16>,
    /// Model time of its departure by the clock, the next one or the last one.
    #[serde(default)]
    pub due: Option<f64>,
    /// The train was not driving by its timetable, the user had sent it somewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journey: Option<Journey>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Arrival {
    /// Seconds since the train entered the track.
    pub seconds: f64,
    /// Direction of the locomotive; a train may leave its home the other way.
    pub forward: bool,
    /// Its speed as coded in LocoNet, 0 = not known.
    pub speed: u8,
}

/// Description of a node of a trip.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Place {
    pub stop: usize,
    pub standing: bool,
    pub sensor: Option<u16>,
    pub signal: Option<String>,
    pub forward: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Ride {
    pub signal: String,
    /// Sensors along the route and the switches with their positions.
    pub sensors: Vec<Option<u16>>,
    pub switches: Vec<(u16, bool)>,
    pub released: Vec<bool>,
    /// Index of the latest section reached by the train.
    pub current: Option<usize>,
}

/// The remembered place found on the current plan.
struct Known {
    train: Train,
    trip: Arc<Trip>,
    node: usize,
    /// Index of the move, if the train has a route.
    index: Option<usize>,
}

struct Offer {
    position: Position,
    known: Result<Known, String>,
}

/// Where the sensors see the train.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    /// At a node, maybe still on its way to the place where it stops.
    Node(usize, Option<Arrival>),
    /// On the route from the node: its move and the index of the section.
    Route(usize, usize, usize),
}

/// A train to be put back into traffic.
pub(super) struct Restored {
    pub train: Train,
    pub trip: Arc<Trip>,
    pub spot: Spot,
    pub on: bool,
    pub parked: bool,
    pub released: Vec<bool>,
    pub leaving: Vec<usize>,
    pub due: Option<f64>,
    pub journey: Option<Journey>,
}

#[derive(Default)]
pub(super) struct Memory {
    saved: Positions,
    pub(super) times: Vec<StopTime>,
    pub(super) facing: BTreeMap<u16, Facing>,
    version: u64,
    /// Nothing is remembered before the stored places are loaded and after the end.
    open: bool,
    looked: Option<Instant>,
    offers: Vec<Offer>,
    /// When the offered places were stored.
    since: u64,
}

fn describe(node: &Node, plan: &Plan) -> Place {
    Place {
        stop: node.stop,
        standing: node.standing,
        sensor: plan.sections[node.section].sensor,
        signal: node.signal.map(|s| plan.signals[s].name.clone()),
        forward: node.forward,
    }
}

impl Controller {
    // ------------------------------------------------------------ storing

    /// Places stored by the previous run of the program.
    pub fn set_positions(&mut self, stored: Positions) {
        self.memory.since = stored.time;
        self.clock = stored.clock.checked();
        // when everybody is home, there is nothing to go on with
        let finished = stored.trains.iter().all(|p| self.is_home(p));
        let offers = stored.trains.iter().filter(|_| !finished).cloned();
        self.memory.offers = offers
            .map(|position| Offer {
                known: self.recognize(&position),
                position,
            })
            .collect();
        self.memory.times = stored.times.clone();
        self.memory.facing = stored.facing.clone();
        self.memory.saved = stored;
        self.memory.open = true;
    }

    pub fn positions(&self) -> &Positions {
        &self.memory.saved
    }

    /// Grows with every change of the places.
    pub fn positions_version(&self) -> u64 {
        self.memory.version
    }

    /// The program ends; what happens from now on is not stored.
    pub(super) fn close_positions(&mut self, now: Instant) {
        self.remember(now, true);
        self.memory.open = false;
    }

    /// Stores where the trains are. `last` = they are not watched any longer.
    pub(super) fn remember(&mut self, now: Instant, last: bool) {
        let recent = |t: Instant| now.saturating_duration_since(t) < PERIOD;
        // the trains belong to somebody else
        if self.watches() || !self.memory.open || !last && self.memory.looked.is_some_and(recent) {
            return;
        }
        self.memory.looked = Some(now);
        self.watch_directions();
        let offers = self.memory.offers.iter().map(|o| o.position.clone());
        let mut trains: Vec<Position> = offers.collect();
        trains.extend(self.live_positions(&self.memory.saved.trains, last));
        trains.sort_by_key(|p| p.address);
        let mut switches = self.memory.saved.switches.clone();
        let plan = self.plan.switches.iter().map(|v| (v.address, v.inverted));
        let lights = self.plan.lights.iter().map(|l| (l.address, l.inverted));
        switches.extend(plan.chain(lights).filter_map(|(address, inverted)| {
            let position = self.state.switches.get(&address)?;
            Some((address, *position != inverted))
        }));
        let same = trains == self.memory.saved.trains;
        let moved = switches != self.memory.saved.switches;
        if !same || !trains.is_empty() && moved {
            let time = SystemTime::now().duration_since(UNIX_EPOCH);
            self.memory.saved = Positions {
                time: time.map_or(0, |d| d.as_millis() as u64),
                trains,
                switches,
                witness: self.witness(),
                clock: self.clock,
                times: self.memory.times.clone(),
                facing: self.memory.facing.clone(),
            };
            self.memory.version += 1;
        } else if moved
            || self.memory.times != self.memory.saved.times
            || self.memory.facing != self.memory.saved.facing
        {
            self.memory.saved.switches = switches;
            self.memory.saved.times.clone_from(&self.memory.times);
            self.memory.saved.facing.clone_from(&self.memory.facing);
            self.memory.version += 1;
        }
        let (old, new) = (self.memory.saved.clock, self.clock);
        let settings = (old.rate, old.running) != (new.rate, new.running);
        if settings || (new.time - old.time).abs() >= if last { 1.0 } else { CLOCK_STEP } {
            self.memory.saved.clock = new;
            self.memory.version += 1;
        }
    }

    /// Notes how the trains standing on tracks are turned.
    fn watch_directions(&mut self) {
        let runs = self.auto.runs.values().filter(|r| r.stands());
        let seen: Vec<(u16, Facing)> = runs
            .filter_map(|r| {
                let (section, left) = self.facing(r)?;
                let sensor = self.sensor(section)?;
                Some((r.address, Facing { sensor, left }))
            })
            .collect();
        for (address, f) in seen {
            // whoever stood there before has been taken away
            self.memory.facing.retain(|_, x| x.sensor != f.sensor);
            self.memory.facing.insert(address, f);
        }
        // A locomotive driven away by hand may come back turned round. A track that
        // looks free under a standing one means only a bad contact.
        let runs = &self.auto.runs;
        let (plan, state) = (&self.plan, &self.state);
        self.memory.facing.retain(|a, f| {
            let gone = plan.section_with(f.sensor).is_some_and(|_| {
                let sensor = state.sensors.get(&f.sensor);
                sensor.is_some_and(|s| s.occupied == Some(false))
            });
            let mut slots = state.slots.values();
            let moves = slots.any(|l| l.address == Some(*a) && l.speed > 1);
            !gone || !moves || runs.contains_key(a)
        });
    }

    /// The user has corrected the direction in a timetable, so what follows from the
    /// old one is wrong.
    pub(super) fn directions_changed(&mut self, new: &Plan) {
        for t in &self.plan.trains {
            let mut now = new.trains.iter().filter(|n| n.address == t.address);
            if now.any(|n| n.forward != t.forward) {
                self.memory.facing.remove(&t.address);
            }
        }
    }

    /// Last known positions of switches and states of lights about which the command station has said
    /// nothing since the start.
    pub(super) fn last_switches(&self) -> impl Iterator<Item = (u16, bool)> + '_ {
        let all = self.memory.saved.switches.iter();
        let all = all.map(|(a, p)| (*a, *p != self.is_inverted(*a)));
        all.filter(|(a, _)| !self.state.switches.contains_key(a))
    }

    pub(super) fn place(&self, node: &Node) -> Place {
        describe(node, &self.plan)
    }

    pub(super) fn ride_on(&self, r: &Route, released: Vec<bool>, current: Option<usize>) -> Ride {
        Ride {
            signal: self.plan.signals[r.signal].name.clone(),
            sensors: r.parts.iter().map(|p| self.sensor(p.section)).collect(),
            switches: r.parts.iter().flat_map(|p| p.switches.clone()).collect(),
            released,
            current,
        }
    }

    // ------------------------------------------------------------ offer after the start

    /// The plan or the timetables have changed.
    pub(super) fn recognize_positions(&mut self) {
        let mut offers = std::mem::take(&mut self.memory.offers);
        for o in &mut offers {
            o.known = self.recognize(&o.position);
        }
        self.memory.offers = offers;
    }

    /// It has finished where its timetable starts, so the user is not asked about it.
    fn is_home(&self, p: &Position) -> bool {
        let mut trains = self.plan.trains.iter().filter(|t| t.address == p.address);
        let home = |t: &Train| Some(t.stops.first()?.tracks.first()?.sensor);
        p.parked && (p.journey.is_none() || trains.any(|t| home(t) == p.place.sensor))
    }

    fn recognize(&self, p: &Position) -> Result<Known, String> {
        let (train, trip) = match p.journey.clone() {
            Some(mut j) => {
                let way = j.find(&self.plan, &self.tracks)?;
                j.trip(&way, &self.plan, &self.tracks)
            }
            None => {
                let train = self.plan.trains.iter().find(|t| t.address == p.address);
                let train = train
                    .ok_or(pick(
                        "it has no timetable any more",
                        "už nemá jízdní řád",
                        "der Zug hat keinen Fahrplan mehr",
                    ))?
                    .clone();
                let trip = Trip::new(&train, &self.plan, &self.tracks)?;
                (train, trip)
            }
        };
        let nodes = trip.nodes.iter().enumerate();
        let mut found = nodes.filter(|(_, n)| self.place(n) == p.place).map(|x| x.0);
        let (Some(node), None) = (found.next(), found.next()) else {
            return Err(tr!(
                "the plan or the timetable has changed in the meantime",
                "plán nebo jízdní řád se mezitím změnil",
                "der Gleisplan oder der Fahrplan hat sich inzwischen geändert"
            ));
        };
        let index = match &p.ride {
            None => None,
            Some(ride) => {
                let same = |r: &Route| {
                    self.ride_on(r, ride.released.clone(), ride.current) == *ride
                        && ride.released.len() == r.parts.len()
                };
                let mut moves = trip.nodes[node].moves.iter();
                let index = moves.position(|m| same(&self.tracks.routes[m.route]));
                Some(index.ok_or(pick(
                    "the tracks on its way have changed in the meantime",
                    "koleje na jeho cestě se mezitím změnily",
                    "die Gleise auf dem Weg haben sich inzwischen geändert",
                ))?)
            }
        };
        Ok(Known {
            train,
            trip: Arc::new(trip),
            node,
            index,
        })
    }

    /// Finds the train with the sensors. It may have rolled on a little.
    fn locate(&self, o: &Offer) -> Result<Spot, String> {
        let known = o.known.as_ref().map_err(Clone::clone)?;
        let origin = &known.trip.nodes[known.node];
        if let (Some(ride), Some(index)) = (&o.position.ride, known.index) {
            let m = &origin.moves[index];
            let route = &self.tracks.routes[m.route];
            let last = route.parts.len() - 1;
            let first = usize::from(route.approach);
            let occupied = |i: usize| self.occupied(route.parts[i].section);
            // where it goes through a section twice, its end in the first pass looks the
            // same as its front in the second one
            let passed = |i: usize| {
                let sensor = |j: &usize| self.sensor(route.parts[*j].section).is_some();
                let before = (first..i).rev().find(sensor);
                ride.current >= Some(i) || before.is_some_and(occupied)
            };
            let seen = (first..=last)
                .rev()
                .filter(|&i| !ride.released[i])
                .filter(|&i| route.earlier_pass(i).is_none() || passed(i))
                .find(|&i| occupied(i));
            match seen {
                // It rolled a little way into the track after it had been stopped.
                // About as much is lost when it starts again, so the time runs from zero.
                Some(i) if i == last => {
                    let arrival = Arrival {
                        seconds: 0.0,
                        forward: m.forward,
                        speed: 0,
                    };
                    return Ok(Spot::Node(m.to, Some(arrival)));
                }
                Some(i) if ride.current.is_none_or(|c| i >= c) => {
                    return Ok(Spot::Route(known.node, index, i))
                }
                _ if ride.current.is_some() => {
                    return Err(tr!(
                        "the sensor does not see it there",
                        "snímač ho tam nevidí",
                        "der Melder sieht den Zug dort nicht"
                    ))
                }
                _ => {}
            }
        }
        if !self.occupied(origin.section) {
            return Err(tr!(
                "the sensor does not see it there",
                "snímač ho tam nevidí",
                "der Melder sieht den Zug dort nicht"
            ));
        }
        Ok(Spot::Node(known.node, o.position.arriving))
    }

    /// The section shown to the user, known even if the train can not be restored.
    fn offered_section(&self, o: &Offer) -> Option<usize> {
        if let (Ok(known), Ok(spot)) = (&o.known, self.locate(o)) {
            return Some(match spot {
                Spot::Node(n, _) => known.trip.nodes[n].section,
                Spot::Route(n, index, part) => {
                    let route = known.trip.nodes[n].moves[index].route;
                    self.tracks.routes[route].parts[part].section
                }
            });
        }
        let ride = o.position.ride.as_ref();
        let on_route = ride.and_then(|r| *r.sensors.get(r.current?)?);
        self.plan
            .section_with(on_route.or(o.position.place.sensor)?)
    }

    /// The user has confirmed that these trains stand where they are offered.
    pub(super) fn restore_trains(&mut self, now: Instant, trains: &[u16]) -> Result<(), String> {
        if self.state.power == Some(false) {
            return Err(tr!(
                "turn on the track power first, sensors see nothing without it",
                "nejdřív zapněte napájení kolejí, bez něj snímače nic nevidí",
                "schalten Sie zuerst die Gleisspannung ein, ohne sie sehen die Melder nichts"
            ));
        }
        if !self.detection_valid(now) {
            return Err(tr!(
                "the sensors are not reliable yet, try again in a few seconds",
                "snímače ještě nehlásí spolehlivě, zkuste to za pár sekund", "die Melder sind noch nicht zuverlässig, versuchen Sie es in einigen Sekunden erneut"
            ));
        }
        let (chosen, rest): (Vec<Offer>, Vec<Offer>) = std::mem::take(&mut self.memory.offers)
            .into_iter()
            .partition(|o| trains.contains(&o.position.address));
        let (parked, rest): (Vec<Offer>, Vec<Offer>) =
            rest.into_iter().partition(|o| self.is_home(&o.position));
        self.memory.offers = rest;
        let witness = self.memory.saved.witness.clone();
        if chosen.iter().any(|o| !o.position.parked) {
            self.repeat_switches(now);
        }
        let (mut problems, mut restored): (Vec<String>, Vec<_>) = (vec![], vec![]);
        for o in chosen {
            match self.restore_offer(now, &o) {
                Ok(step) => restored.push((o.position.address, step)),
                Err(why) => {
                    let name = self.train_name(o.position.address);
                    problems.push(format!("{name}: {why}"));
                    self.memory.offers.push(o);
                }
            }
        }
        if restored.is_empty() {
            self.memory.offers.extend(parked);
            return Err(problems.join("; "));
        }
        for o in parked {
            // somebody may have taken it away, then it is not needed
            if self.restore_offer(now, &o).is_ok() {
                restored.push((o.position.address, None));
            }
        }
        self.resume_witness(witness, restored.iter().filter_map(|r| r.1).collect());
        for p in problems {
            self.notify(tr!(
                "Position not restored, {p}",
                "Poloha se neobnovila, {p}",
                "Position nicht wiederhergestellt, {p}"
            ));
        }
        self.pause(
            now,
            pick(
                "the trains wait where they were before Hradlo was closed",
                "vlaky čekají tam, kde byly před vypnutím",
                "die Züge warten dort, wo sie vor dem Beenden von Hradlo waren",
            ),
        );
        Ok(())
    }

    /// Sends switches of unknown position to the last known one. They are there
    /// already, so nothing moves, not even under a train.
    fn repeat_switches(&mut self, now: Instant) {
        let in_plan = |a: u16| self.plan.switches.iter().any(|v| v.address == a);
        let all = self.last_switches().filter(|s| in_plan(s.0)).collect();
        self.set_switches(now, all);
    }

    /// Returns the step of the deadlock guard that the train has not made after all.
    fn restore_offer(
        &mut self,
        now: Instant,
        o: &Offer,
    ) -> Result<Option<(u16, usize, usize)>, String> {
        let spot = self.locate(o)?;
        let known = o.known.as_ref().map_err(Clone::clone)?;
        let mut leaving = o.position.leaving.clone();
        let ride = o.position.ride.as_ref();
        if let Some(r) = ride.filter(|_| spot != Spot::Node(known.node, o.position.arriving)) {
            // the rest of the train is somewhere behind
            let held = r.sensors.iter().zip(&r.released).filter(|x| !x.1);
            leaving.extend(held.filter_map(|x| *x.0));
            // otherwise it is among the sections it has not left, or it is free
            leaving.extend(o.position.place.sensor.filter(|_| r.current.is_none()));
        }
        let mut leaving: Vec<usize> = leaving
            .into_iter()
            .filter_map(|s| self.plan.section_with(s))
            .collect();
        leaving.sort_unstable();
        leaving.dedup();
        self.restore_train(
            now,
            o.position.address,
            Restored {
                train: known.train.clone(),
                trip: known.trip.clone(),
                spot,
                on: o.position.on,
                parked: o.position.parked,
                released: ride.map_or(vec![], |r| r.released.clone()),
                leaving,
                due: o.position.due,
                journey: o.position.journey.clone(),
            },
        )?;
        let waits = matches!(spot, Spot::Node(n, _) if n == known.node);
        let index = known.index.filter(|_| waits);
        Ok(index.map(|i| (o.position.address, known.node, i)))
    }

    /// The place of one train is not valid any more, or of all of them.
    pub fn forget_positions(&mut self, only: Option<u16>) {
        let other = |a: u16| only.is_some_and(|x| x != a);
        if only.is_none() {
            // somebody has moved them, so they may be turned round as well
            for o in &self.memory.offers {
                self.memory.facing.remove(&o.position.address);
            }
        }
        self.memory.offers.retain(|o| other(o.position.address));
        if let Some(a) = only {
            // a faulty train would otherwise keep its last place, see `live_positions`
            let known = self.memory.saved.trains.iter().any(|p| p.address == a);
            if known {
                self.memory.saved.trains.retain(|p| p.address != a);
                self.memory.version += 1;
            }
        }
    }

    /// All locomotives stand as in the beginning again.
    pub fn forget_directions(&mut self) {
        self.memory.facing.clear();
    }

    pub(super) fn positions_json(&self) -> String {
        let offers = self
            .memory
            .offers
            .iter()
            .filter(|o| !self.is_home(&o.position));
        let trains = json_list(offers.map(|o| {
            let section = self.offered_section(o);
            let problem = self.locate(o).err();
            format!(
                "{{\"address\":{},\"section\":{},\"place\":{},\"moving\":{},\"parked\":{},\"problem\":{}}}",
                o.position.address,
                section.map_or("null".into(), |s| s.to_string()),
                text_json(&section.map_or("?".into(), |s| self.section_name(s))),
                o.position.ride.is_some(),
                o.position.parked,
                problem.map_or("null".into(), |p| text_json(&p)),
            )
        }));
        format!("{{\"time\":{},\"trains\":[{trains}]}}", self.memory.since)
    }
}

// ---------------------------------------------------------------- files

/// The file belonging to a plan. The simulator has its own, its trains are
/// elsewhere than the real ones.
pub fn file_for(plan: &Path, simulator: bool) -> PathBuf {
    plan.with_extension(if simulator {
        "simulated-trains.json"
    } else {
        "trains.json"
    })
}

pub fn load(file: &Path) -> Result<Positions, String> {
    match std::fs::read_to_string(file) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| e.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Positions::default()),
        Err(e) => Err(e.to_string()),
    }
}

/// Written often, so there is no backup; it is never left half written.
pub fn save(file: &Path, positions: &Positions) -> io::Result<()> {
    let text = serde_json::to_string(positions).expect("positions can always be serialized");
    let new_file = file.with_extension("new.json");
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(&new_file, text)?;
    std::fs::rename(new_file, file)
}

#[cfg(test)]
mod tests {
    use super::super::tests::Bench;
    use super::*;
    use crate::lbserver::Event;

    impl Bench {
        /// Closes the program, lets the trains roll to a stop and starts it again.
        /// Returns addresses of the trains that were on the way.
        pub fn restart(&mut self) -> Vec<u16> {
            self.r.shut_down(self.t);
            self.run(0.3);
            for _ in 0..(3.0 / self.dt) as usize {
                self.t += Duration::from_secs_f64(self.dt);
                self.s.step(self.dt);
            }
            let text = serde_json::to_string(self.r.positions()).unwrap();
            let plan = self.r.plan().clone();
            self.r = Controller::new("test".into(), true, self.t);
            self.r.set_plan(plan);
            self.r.set_positions(serde_json::from_str(&text).unwrap());
            self.r.handle_event(self.wall(), self.t, &Event::Connected);
            self.run(1.0);
            let offers = self.r.memory.offers.iter().filter(|o| !o.position.parked);
            offers.map(|o| o.position.address).collect()
        }

        pub fn restore(&mut self, trains: &[u16]) {
            if trains.is_empty() {
                return;
            }
            // and those that somebody has sent away from home
            let offers = self.r.memory.offers.iter().map(|o| &o.position);
            let away = offers.filter(|p| p.parked && !self.r.is_home(p));
            let all = trains.iter().copied().chain(away.map(|p| p.address));
            let all: Vec<String> = all.map(|a| a.to_string()).collect();
            self.command(&format!("restore {}", all.join(" "))).unwrap();
            // whoever is still offered was refused
            let left: Vec<_> = self.r.memory.offers.iter().map(|o| &o.position).collect();
            assert!(left.is_empty(), "{left:?} {:?}", self.r.notices);
            self.run(1.0);
            self.command("resume").unwrap();
        }

        /// Trains that the panel offers.
        pub fn offered(&self) -> Vec<serde_json::Value> {
            let all: serde_json::Value = serde_json::from_str(&self.r.positions_json()).unwrap();
            all["trains"].as_array().unwrap().clone()
        }

        fn problem(&self, a: u16) -> Option<String> {
            let mut offers = self.r.memory.offers.iter();
            let offer = offers.find(|o| o.position.address == a).unwrap();
            self.r.locate(offer).err()
        }

        /// Seconds until the train is in the block.
        fn until(&mut self, a: u16, block: u16) {
            for _ in 0..3000 {
                if self.at(a).contains(&block) {
                    return;
                }
                self.run(0.1);
            }
            panic!("train {a} has not got to {block}");
        }
    }

    #[test]
    fn positions_of_switches() {
        let mut z = Bench::with(&[]);
        assert!(z.r.positions().switches.is_empty());
        z.command("switch 200 0").unwrap();
        z.command("switch 203 1").unwrap();
        z.run(1.0);
        z.sent.clear();
        assert!(z.restart().is_empty());
        z.run(3.0);
        // they are shown, but the program neither moves them nor relies on them
        let state = z.state();
        assert!(state["switches"].as_object().unwrap().is_empty());
        let last = &state["lastSwitches"];
        assert_eq!((&last["200"], &last["203"]), (&false.into(), &true.into()));
        // the only messages like that ask the sensors about their state
        let asks = |b: &Vec<u8>| b[0] != 0xB0 || b[2] & 0x0F == 7;
        assert!(z.sent.iter().all(asks), "{:X?}", z.sent);
        z.route("Sig-2-C", 31, "").unwrap();
        z.run(2.0);
        assert!(z.r.state.switches[&200]);
        assert!(z.state()["lastSwitches"]["200"].is_null());
        // moved by somebody else
        assert!(z.restart().is_empty());
        z.receive(&z.r.switch_command(200, false, true));
        z.run(1.0);
        assert!(z.r.positions().switches[&200], "as in the message");
        assert!(!z.r.state.switches[&200]);
    }

    /// The program is closed again and again during one round, everywhere on the
    /// way, and the train still stops at all its tracks and gets home.
    fn round_with_restarts(address: u16, period: f64) {
        let mut z = Bench::with(&[address]);
        z.command(&format!("train {address} 1")).unwrap();
        z.run(20.0);
        z.command(&format!("train {address} 0")).unwrap();
        let (mut restarts, mut on_route) = (0, 0);
        loop {
            // sometimes long enough for a departure from a station
            z.run(period * f64::from(1 + restarts % 4));
            z.no_accident();
            let offered = z.restart();
            if offered.is_empty() {
                break;
            }
            restarts += 1;
            on_route += usize::from(z.r.memory.offers[0].position.ride.is_some());
            assert_eq!(z.problem(address), None);
            z.restore(&offered);
            assert!(restarts < 200);
        }
        let plan = z.r.plan();
        let train = plan.trains.iter().find(|t| t.address == address).unwrap();
        assert_eq!(z.at(address), [train.stops[0].tracks[0].sensor]);
        assert!(restarts > 5 && on_route > 2, "{restarts} {on_route}");
        z.run(5.0);
        assert!(z.r.locks.is_empty());
    }

    #[test]
    fn restarts_everywhere_on_the_way() {
        let runs: Vec<_> = [
            (11, 4.3),
            (1, 3.1),
            (10, 3.7),
            (16, 4.1),
            (13, 4.9),
            (7, 2.3),
        ]
        .map(|(a, period)| std::thread::spawn(move || round_with_restarts(a, period)))
        .into();
        runs.into_iter().for_each(|r| r.join().unwrap());
    }

    /// Train 11 stopped on the line by the end of the program.
    fn on_the_line() -> Bench {
        let mut z = Bench::with(&[11, 14]);
        z.command("train 11 1").unwrap();
        z.until(11, 15);
        assert_eq!(z.restart(), [11]);
        z
    }

    #[test]
    fn nothing_moves_before_the_user_agrees() {
        let mut z = on_the_line();
        let place = z.at(11);
        z.sent.clear();
        z.run(10.0);
        let quiet = |z: &Bench| z.sent.iter().all(|b| !matches!(b[0], 0xA0 | 0xA1 | 0xB0));
        assert!(quiet(&z), "{:X?}", z.sent);
        z.command("restore 11").unwrap();
        z.run(10.0);
        assert_eq!(z.at(11), place, "it waits for the other confirmation");
        let paused = z.r.automation_json();
        assert!(
            paused.contains("the trains wait where they were"),
            "{paused}"
        );
        z.command("resume").unwrap();
        z.run(15.0);
        assert_ne!(z.at(11), place);
        z.no_accident();
    }

    #[test]
    fn a_train_moved_by_hand_is_not_restored() {
        let mut z = on_the_line();
        z.s.place_home();
        z.run(1.0);
        assert_eq!(z.problem(11).unwrap(), "the sensor does not see it there");
        assert!(z.command("restore 11").is_err());
        assert!(!z.r.automated(11) && z.r.locks.is_empty());
        // switched on from home, the old place is forgotten
        z.command("train 11 1").unwrap();
        assert!(z.r.memory.offers.is_empty());
        z.run(20.0);
        z.no_accident();
    }

    #[test]
    fn the_offer_lasts_until_it_is_forgotten() {
        let mut z = on_the_line();
        assert_eq!(z.restart(), [11], "nobody has answered");
        z.command("forget-positions").unwrap();
        z.run(1.0);
        assert!(z.restart().is_empty());
        // driving by hand makes it invalid as well
        let mut z = on_the_line();
        z.command("acquire 11").unwrap();
        z.command("speed 11 30").unwrap();
        z.run(1.0);
        assert!(z.restart().is_empty());
    }

    /// The user often switches off the command station first.
    #[test]
    fn connection_lost_before_the_end() {
        let mut z = Bench::with(&[11, 14]);
        z.command("train 11 1").unwrap();
        z.until(11, 15);
        z.run(1.0);
        let lost = Event::Disconnected("command station is off".into());
        z.r.handle_event(z.wall(), z.t, &lost);
        z.s.place(0, None);
        z.s.receive(&crate::encode::power(false));
        z.run(1.0);
        assert_eq!(z.restart(), [11]);
        assert!(z.command("restore 11").is_err(), "sensors have no power");
        z.command("power 1").unwrap();
        z.run(5.0);
        z.restore(&[11]);
        z.run(20.0);
        z.no_accident();
    }

    /// Somebody has set a switch under the train meanwhile.
    #[test]
    fn a_switch_changed_under_the_train() {
        let mut z = on_the_line();
        let ride = z.r.memory.offers[0].position.ride.clone().unwrap();
        let &(address, position) = ride.switches.first().unwrap();
        z.receive(&z.r.switch_command(address, !position, true));
        z.run(1.0);
        let answer = z.command("restore 11");
        assert!(answer.unwrap_err().contains("is set the other way"));
        assert!(z.r.locks.is_empty() && !z.r.automated(11));
        assert_eq!(z.r.memory.offers.len(), 1);
    }

    #[test]
    fn a_changed_timetable_or_plan() {
        let mut z = on_the_line();
        let mut plan = z.r.plan().clone();
        plan.trains.retain(|t| t.address != 11);
        z.r.set_plan(plan);
        assert_eq!(z.problem(11).unwrap(), "it has no timetable any more");
        z.r.set_plan(Plan::test());
        assert_eq!(z.problem(11), None);
    }

    #[test]
    fn files() {
        let folder = std::env::temp_dir().join(format!("hradlo-trains-{}", std::process::id()));
        let plan = folder.join("layout.json");
        let file = file_for(&plan, false);
        assert_ne!(file, file_for(&plan, true));
        assert_eq!(load(&file), Ok(Positions::default()));
        let z = on_the_line();
        save(&file, z.r.positions()).unwrap();
        assert_eq!(load(&file).as_ref(), Ok(z.r.positions()));
        std::fs::write(&file, "{").unwrap();
        assert!(load(&file).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
