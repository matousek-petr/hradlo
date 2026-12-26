//! Simulates the command station and the layout: LbServer over TCP, slots, switches
//! and trains that run on the real track topology and report occupancy.

use crate::tr;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::decoders::Owner;
use crate::encode::with_checksum;
use crate::lbserver::LineAssembler;
use crate::loconet::{decode, Message, HIGHER, PROGRAMMER};
use crate::plan::{Plan, Section, Side};
use crate::routes::{Point, Step, Tracks};
use crate::sim_modules;
use crate::turntables::{Place, Turntable};

const STEP: Duration = Duration::from_millis(50);
/// Acceleration and braking of the decoder, share of full speed per second.
const ACCELERATION: f64 = 0.6;
/// Millimeters of track for one point of the drawing.
const SCALE: f64 = 5.0;
/// Plans show lines much shorter than they are. These are the least millimeters of a
/// section where no train stops, and of one with switches.
const LINE: f64 = 2000.0;
const THROAT: f64 = 500.0;
/// Where the front of a train usually stops, share of the length of the track.
const STOPS_AT: f64 = 0.7;

/// A locomotive of the plan with its train.
struct Stock {
    /// Which decoder it has, see `World::decoders`.
    decoder: u16,
    /// Where its timetable begins; others may stand on any track.
    home: Option<usize>,
    /// Which way it stands: going forward it heads to the right on the plan.
    faces_right: bool,
    length: f64,
    pub(crate) mm_s: f64,
}

pub struct Train {
    pub address: u16,
    /// Track under the train from its "minus" end to the "plus" end.
    way: Vec<Step>,
    /// Position of the "minus" end on the first step and of the "plus" end on the last one.
    minus: f64,
    plus: f64,
    forward_plus: bool,
    pub(crate) mm_s: f64,
    speed: f64,
    forward: bool,
    pub crashed: bool,
}

impl Train {
    pub fn place(&self) -> String {
        format!(
            "{:.0}..{:.0} of {} steps, {:.2}",
            self.minus,
            self.plus,
            self.way.len(),
            self.speed
        )
    }
}
/// Seconds of full speed until the train stands on a track, braking included.
fn ride(t: &crate::plan::Train, time: f64) -> f64 {
    let speed = f64::from(t.station_speed) / 100.0;
    time * speed + speed * speed / (2.0 * ACCELERATION)
}

fn near(a: Point, b: Point) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) <= 3.0
}

fn turned((edge, forward): Step) -> Step {
    (edge, !forward)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Slot {
    pub(crate) address: u16,
    stat: u8,
    pub(crate) speed: u8,
    pub(crate) dirf: u8,
    pub(crate) snd: u8,
}

/// CVs of a simulated decoder, those on pages see `on_page`.
pub type Cvs = BTreeMap<u32, u8>;

const ESU: u8 = 151;
/// Some are ESU LokPilot 5 micro with pages of CVs, the others are Kuehn N45.
fn with_pages(address: u16) -> bool {
    address.is_multiple_of(14)
}

/// CV257-512 exist many times, the page is chosen by CV31 and CV32.
fn on_page(cvs: &Cvs, cv: u16) -> u32 {
    let cv = u32::from(cv);
    match cvs[&8] {
        ESU if (257..=512).contains(&cv) => {
            u32::from(cvs[&31]) << 24 | u32::from(cvs[&32]) << 16 | cv
        }
        _ => cv,
    }
}

/// An ESU decoder answers for every page it has, also where nothing has been written.
fn read_cv(cvs: &Cvs, cv: u16) -> Option<u8> {
    let place = on_page(cvs, cv);
    let empty = place > 0xFFFF && matches!(cvs[&31], 0 | 16);
    cvs.get(&place).copied().or(empty.then_some(0))
}

fn new_decoder(address: u16) -> Cvs {
    let mut cvs: Cvs = (1..=68).map(|cv| (cv, 0)).collect();
    let long = address > 127;
    cvs.extend([
        (1, if long { 3 } else { address as u8 }),
        (2, 3),
        (3, 10),
        (4, 8),
        (5, 200),
        (6, 100),
        (7, 35),
        (8, 157),
        (17, 192 | (if long { address >> 8 } else { 0 }) as u8),
        (18, if long { address as u8 } else { 0 }),
        (29, if long { 0x22 } else { 0x02 }),
    ]);
    cvs
}

fn decoder_of(address: u16) -> Cvs {
    let mut cvs = new_decoder(address);
    if with_pages(address) {
        cvs.extend((69..=256).map(|cv| (cv, 0)));
        cvs.extend((0..28).map(|i| (67 + i, (i * 9 + 6) as u8)));
        cvs.extend([(7, 255), (8, ESU), (31, 16)]);
        // number of the product, 16777390
        for (i, v) in 16_777_390u32.to_le_bytes().into_iter().enumerate() {
            cvs.insert(255 << 16 | (261 + i as u32), v);
        }
    }
    cvs
}

fn decoder_address(cvs: &Cvs) -> u16 {
    if cvs[&29] & 0x20 == 0 {
        return cvs[&1].into();
    }
    u16::from(cvs[&17] & 0x3F) << 8 | u16::from(cvs[&18])
}

/// Stands on the programming track at the beginning: a decoder fresh from the shop.
const NEW_DECODER: u16 = 0;

/// How the occupancy detectors tell about free sections.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detectors {
    /// They answer questions.
    Answer,
    /// They answer only for occupied sections and report everything when the power is
    /// turned on, also when it is on already. Some layouts do so.
    ReportAfterPowerOn,
    /// The same, but only after the tracks have really been without power.
    ReportAfterPowerCut,
}

pub struct World {
    /// The bridges of turntables are added to its sections, see `with_bridges`.
    plan: Plan,
    tracks: Tracks,
    /// Turntables: the edge of the bridge, where it stands and until when it moves.
    bridges: Vec<Bridge>,
    /// Lengths of the edges of `tracks` in millimeters.
    lengths: Vec<f64>,
    /// Full speeds of the locomotives with a timetable, in mm/s.
    speeds: BTreeMap<u16, f64>,
    stock: Vec<Stock>,
    pub trains: Vec<Train>,
    /// Real positions, LT -> straight; signals as in the message.
    pub switches: BTreeMap<u16, bool>,
    pub power: bool,
    pub(crate) slots: BTreeMap<u8, Slot>,
    /// F9-F28 of decoders by their address, a slot does not have them.
    pub(crate) higher: BTreeMap<u16, u32>,
    reported: BTreeSet<u16>,
    /// Block whose sensor flickers as if it had a bad contact.
    pub flickers: Option<u16>,
    pub detectors: Detectors,
    /// When they report everything because the power has been turned on.
    wakes: Option<f64>,
    /// After an emergency stop.
    halted: bool,
    /// Slots go on claiming that the tracks have power, although a short circuit has
    /// turned it off. Real command stations do so.
    short: bool,
    time: f64,
    /// Decoders by the address with which their locomotive came; it stays the same even
    /// when the decoder gets another address.
    pub decoders: BTreeMap<u16, Cvs>,
    pub programming_track: Option<u16>,
    /// Programming task in progress: when it ends and what will be answered.
    task: Option<(f64, Vec<u8>)>,
    /// Accidents and other events for the user to read.
    pub notices: Vec<String>,
}

fn sensor_message(block: u16, occupied: bool) -> Vec<u8> {
    let n = block - 1;
    with_checksum(&[
        0xB2,
        (n >> 1 & 0x7F) as u8,
        0x40 | (n >> 8) as u8 | ((n & 1) as u8) << 5 | u8::from(occupied) << 4,
    ])
}

/// The simulator stores this when it ends.
#[derive(Serialize, Deserialize)]
struct Stored {
    trains: Vec<StoredTrain>,
    switches: BTreeMap<u16, bool>,
    decoders: BTreeMap<u16, Cvs>,
}

/// The track is stored as it is drawn, so that it can be found again in a changed plan.
#[derive(Serialize, Deserialize)]
struct StoredTrain {
    address: u16,
    way: Vec<[Point; 2]>,
    minus: f64,
    plus: f64,
    forward_plus: bool,
    forward: bool,
}

/// The bridge of a turntable. It is a track of its own that touches no other in the
/// drawing: its left end is the marked one.
#[derive(Clone, Copy, Default)]
struct Bridge {
    place: Option<Place>,
    until: f64,
}

/// It is shorter than the real one, so that the drawing does not join it with the tracks.
fn bridge_line(t: &Turntable) -> [Point; 2] {
    let half = 0.4 * t.radius;
    [[t.x - half, t.y], [t.x + half, t.y]]
}

/// The plan with the bridges of turntables as sections.
fn with_bridges(plan: &Plan) -> Plan {
    let bridges = plan.turntables.iter().map(|t| Section {
        sensor: t.sensor,
        name: t.name.clone(),
        lines: vec![bridge_line(t).to_vec()],
        length: Some((2.0 * t.radius * SCALE / 10.0) as u32),
        ..Section::default()
    });
    let mut plan = plan.clone();
    plan.sections.extend(bridges);
    plan
}

impl World {
    /// The layout of a plan with trains at home.
    pub fn new(plan: &Plan) -> Self {
        let mut s = World {
            plan: Plan::default(),
            tracks: Tracks::default(),
            bridges: vec![],
            lengths: vec![],
            speeds: BTreeMap::new(),
            stock: vec![],
            trains: vec![],
            switches: BTreeMap::new(),
            power: true,
            slots: BTreeMap::new(),
            higher: BTreeMap::new(),
            reported: BTreeSet::new(),
            flickers: None,
            detectors: Detectors::Answer,
            wakes: None,
            halted: false,
            short: false,
            time: 0.0,
            decoders: [(NEW_DECODER, new_decoder(3))]
                .into_iter()
                .chain(sim_modules::all())
                .collect(),
            programming_track: Some(NEW_DECODER),
            task: None,
            notices: vec![],
        };
        s.set_plan(plan);
        s.reported = s.occupied();
        s
    }

    /// The user has changed the plan. Trains stay where they are, if it is still there.
    pub fn set_plan(&mut self, plan: &Plan) {
        let plan = &with_bridges(plan);
        let before = std::mem::replace(&mut self.tracks, Tracks::new(plan));
        if self.plan.turntables != plan.turntables || self.bridges.is_empty() {
            self.bridges = plan.turntables.iter().map(|_| Bridge::default()).collect();
        }
        let old = std::mem::replace(&mut self.plan, plan.clone());
        for s in &plan.switches {
            self.switches.entry(s.address).or_insert(true);
        }
        self.measure();
        self.take_stock();
        for v in std::mem::take(&mut self.trains) {
            // a coupled one is a part of another train
            let own = self.locomotive(v.address);
            let Some(i) = own.filter(|_| plan.leader_of(v.address).is_none()) else {
                continue;
            };
            let drawn: Vec<_> = v.way.iter().map(|&s| before.ends(s)).collect();
            let way = self.find_way(&drawn);
            if let Some(way) = way.filter(|w| self.has_room(w, v.minus, v.plus)) {
                let mm_s = self.stock[i].mm_s;
                self.trains.push(Train { way, mm_s, ..v });
                continue;
            }
            // the track is drawn elsewhere now or is shorter, the sensor tells which one it is
            let sensor = old.sections[before.section_at(v.way[0].0)].sensor;
            let section = sensor.and_then(|s| self.plan.section_with(s));
            let section = section.filter(|&s| self.train_in(s).is_none());
            if let Some(mut new) = section.and_then(|s| self.standing(i, s)) {
                new.forward_plus = v.forward_plus;
                self.trains.push(new);
            }
        }
        self.fill();
    }

    fn find_way(&self, drawn: &[[Point; 2]]) -> Option<Vec<Step>> {
        let way: Option<Vec<Step>> = drawn.iter().map(|&e| self.tracks.step_between(e)).collect();
        way.filter(|w| !w.is_empty())
    }

    /// Do both ends of a train lie on its way? Lengths of tracks may have changed.
    fn has_room(&self, way: &[Step], minus: f64, plus: f64) -> bool {
        minus <= self.edge_length(way[0]) && plus <= self.edge_length(way[way.len() - 1])
    }

    /// Finds out how long the tracks are, unless the plan says it. The drawing says little
    /// about it, but where trains stop, the times in the timetables have to fit.
    fn measure(&mut self) {
        let drawn = |edge: usize| self.tracks.drawn_way(edge).max(1.0);
        let known = |s: &Section| s.length.map(|cm| 10.0 * f64::from(cm));
        let given = self.plan.sections.iter().rev();
        let given: BTreeMap<u16, f64> =
            given.filter_map(|s| Some((s.sensor?, known(s)?))).collect();
        let mut tracks: BTreeMap<u16, f64> = BTreeMap::new();
        for edge in self.tracks.edges() {
            if let Some(s) = self.plan.sections[self.tracks.section_at(edge)].sensor {
                let length = tracks.entry(s).or_insert(0.0);
                *length = length.max(SCALE * drawn(edge));
            }
        }
        tracks.extend(&given);
        // stops: train, sensor, how much longer the train rides there than for a second
        let mut stops: Vec<(u16, u16, f64)> = vec![];
        for t in &self.plan.trains {
            let all = t.stops.iter().flat_map(|s| &s.tracks);
            let known = all.filter(|k| tracks.contains_key(&k.sensor));
            stops.extend(known.map(|k| (t.address, k.sensor, ride(t, k.time))));
        }
        let mean = |all: Vec<f64>| {
            let sum: f64 = all.iter().map(|x| x.ln()).sum();
            (sum / all.len() as f64).exp()
        };
        let used: BTreeSet<u16> = stops.iter().map(|s| s.1).collect();
        let mut speeds: BTreeMap<u16, f64> = stops.iter().map(|s| (s.0, 0.0)).collect();
        for _ in 0..20 {
            for (address, speed) in &mut speeds {
                let own = stops.iter().filter(|s| s.0 == *address);
                *speed = mean(own.map(|s| STOPS_AT * tracks[&s.1] / s.2).collect());
            }
            for sensor in used.iter().filter(|s| !given.contains_key(s)) {
                let here = stops.iter().filter(|s| s.1 == *sensor);
                let length = mean(here.map(|s| speeds[&s.0] * s.2 / STOPS_AT).collect());
                tracks.insert(*sensor, length);
            }
        }
        // no train may run past the end of a track, neither of a known one
        for (address, sensor, ride) in &stops {
            if let (Some(length), Some(speed)) = (given.get(sensor), speeds.get_mut(address)) {
                *speed = speed.min(0.85 * length / ride);
            }
        }
        for (address, sensor, ride) in stops {
            if given.contains_key(&sensor) {
                continue;
            }
            let length = tracks.entry(sensor).or_default();
            *length = length.max(speeds[&address] * ride / 0.85);
        }
        let length = |edge: usize| {
            let section = self.tracks.section_at(edge);
            let plan = &self.plan.sections[section];
            let scale = match plan.sensor {
                _ if plan.length.is_some() => known(plan).unwrap_or_default() / drawn(edge),
                Some(s) if used.contains(&s) => tracks[&s] / drawn(edge),
                _ if self.tracks.has_switch(section) => SCALE.max(THROAT / drawn(edge)),
                _ if plan.dead_end => SCALE,
                _ => SCALE.max(LINE / drawn(edge)),
            };
            scale * self.tracks.drawn_length(edge)
        };
        self.lengths = self.tracks.edges().map(length).collect();
        self.speeds = speeds;
    }

    /// Locomotives of the plan: first those with a timetable. How fast and how long they
    /// are follows from the timetable, so that they stop where they should.
    fn take_stock(&mut self) {
        let plan = &self.plan;
        let with = plan.trains.iter().map(|t| (t.address, Some(t)));
        let known = |a: u16| plan.trains.iter().any(|t| t.address == a);
        let others = plan.locomotives.iter().map(|l| l.address);
        let others = others.filter(|&a| !known(a)).map(|a| (a, None));
        let all: Vec<_> = with.chain(others).collect();
        // the decoder that answers to the address, or did so when it came
        let mut taken = BTreeMap::new();
        let decoders = self.decoders.range(1..sim_modules::FIRST);
        let answers = decoders.map(|(&id, cvs)| (id, decoder_address(cvs)));
        for (id, now) in answers.collect::<Vec<_>>() {
            if all.iter().any(|x| x.0 == now) {
                taken.entry(now).or_insert(id);
            }
        }
        for &(address, _) in &all {
            if taken.contains_key(&address) {
                continue;
            }
            let used = |id: u16| taken.values().any(|&t| t == id);
            let mut ids = [address].into_iter().chain((1..sim_modules::FIRST).rev());
            let id =
                ids.find(|&id| !used(id) && (id == address || !self.decoders.contains_key(&id)));
            taken.insert(address, id.unwrap_or(address));
        }
        let mut stock: Vec<Stock> = vec![];
        for (address, train) in all {
            let decoder = taken[&address];
            self.decoders
                .entry(decoder)
                .or_insert_with(|| decoder_of(address));
            let mut new = Stock {
                decoder,
                home: None,
                faces_right: true,
                length: 100.0,
                mm_s: 250.0,
            };
            if let Some(t) = train {
                let home = t.stops[0].tracks[0].sensor;
                new.home = plan.section_with(home);
                new.faces_right = t.forward != (t.stops[0].departure == Side::Left);
                let stops = t.stops.iter().flat_map(|s| &s.tracks);
                new.mm_s = self.speeds.get(&address).copied().unwrap_or(new.mm_s);
                let speed = f64::from(t.station_speed) / 100.0;
                // the train may come slower, but its end has to get in as well
                let shortest = stops.map(|k| k.time).fold(10.0, f64::min);
                new.length = (0.7 * new.mm_s * speed * shortest).max(20.0);
            }
            stock.push(new);
        }
        self.stock = stock;
    }

    fn length(&self, way: &[Step]) -> f64 {
        way.iter().map(|s| self.edge_length(*s)).sum()
    }

    fn edge_length(&self, step: Step) -> f64 {
        self.lengths[step.0]
    }

    /// The layout as it stands, like a real one after the power is switched off.
    /// After an accident the next start begins with trains at home.
    pub fn store(&mut self) -> String {
        if self.trains.iter().any(|v| v.crashed) {
            self.place_home();
        }
        for v in &mut self.trains {
            v.speed = 0.0;
        }
        let trains = self.trains.iter().map(|v| StoredTrain {
            address: v.address,
            way: v.way.iter().map(|&s| self.tracks.ends(s)).collect(),
            minus: v.minus,
            plus: v.plus,
            forward_plus: v.forward_plus,
            forward: v.forward,
        });
        let stored = Stored {
            trains: trains.collect(),
            switches: self.switches.clone(),
            decoders: self.decoders.clone(),
        };
        serde_json::to_string(&stored).expect("the layout can always be serialized")
    }

    /// Err = the stored trains can not be used, they stay at home.
    pub fn restore(&mut self, text: &str) -> Result<(), String> {
        let stored: Stored = serde_json::from_str(text).map_err(|e| e.to_string())?;
        self.decoders
            .retain(|&id, _| id == NEW_DECODER || id >= sim_modules::FIRST);
        for (id, cvs) in stored.decoders {
            // the program knows by itself which modules there are
            let known = id < sim_modules::FIRST || self.decoders.contains_key(&id);
            if known && (1..=68).all(|cv| cvs.contains_key(&cv) || id >= sim_modules::FIRST) {
                self.decoders.insert(id, cvs);
            }
        }
        self.take_stock();
        // the signals are among them too, once they have been used
        self.switches.extend(stored.switches);
        let mut trains: Vec<Train> = vec![];
        for v in stored.trains {
            let way = self.find_way(&v.way);
            let (Some(way), Some(i)) = (way, self.locomotive(v.address)) else {
                return Err(tr!(
                    "the simulated layout is different now",
                    "simulované kolejiště je teď jiné",
                    "die simulierte Anlage ist inzwischen anders"
                ));
            };
            if !self.has_room(&way, v.minus, v.plus) {
                let section = self.tracks.section_at(way[0].0);
                trains.extend(self.standing(i, section).map(|new| Train {
                    forward_plus: v.forward_plus,
                    forward: v.forward,
                    ..new
                }));
                continue;
            }
            trains.push(Train {
                address: v.address,
                way,
                minus: v.minus,
                plus: v.plus,
                forward_plus: v.forward_plus,
                mm_s: self.stock[i].mm_s,
                speed: 0.0,
                forward: v.forward,
                crashed: false,
            });
        }
        trains.retain(|v| self.plan.leader_of(v.address).is_none());
        self.trains = trains;
        self.fill();
        self.reported = self.occupied();
        Ok(())
    }

    /// Puts all trains on their home tracks and stops the locomotives in slots.
    pub fn place_home(&mut self) {
        self.trains.clear();
        self.fill();
        self.slots.values_mut().for_each(|s| s.speed = 0);
    }

    /// Adds the locomotives that are not on the layout and have where to stand. Those
    /// without a timetable leave at least a half of the tracks free.
    fn fill(&mut self) {
        let sections = 0..self.plan.sections.len();
        let sections = sections.filter(|&s| self.tracks.section(s) == Some(s));
        let tracks: Vec<usize> = sections
            .filter(|&s| self.plan.sections[s].sensor.is_some())
            .filter(|&s| self.tracks.is_track(&self.plan, s))
            .collect();
        for i in 0..self.stock.len() {
            let address = decoder_address(&self.decoders[&self.stock[i].decoder]);
            let coupled = self.plan.leader_of(address).is_some();
            if coupled || self.trains.iter().any(|v| v.address == address) {
                continue;
            }
            let free = |s: &usize| self.train_in(*s).is_none();
            let place = match self.stock[i].home {
                Some(home) => Some(home).filter(free),
                None => {
                    let all: Vec<usize> = tracks.iter().copied().filter(free).collect();
                    all.first()
                        .copied()
                        .filter(|_| all.len() * 2 > tracks.len())
                }
            };
            self.trains.extend(place.and_then(|s| self.standing(i, s)));
        }
    }

    /// A train in the middle of a section.
    fn standing(&self, i: usize, section: usize) -> Option<Train> {
        let stock = &self.stock[i];
        let mut way = self.tracks.way_through(section);
        let room = self.length(&way);
        let length = stock.length.min(0.8 * room);
        let mut minus = (room - length) / 2.0;
        let mut plus = minus + length;
        while way.len() > 1 && minus > self.edge_length(way[0]) {
            let first = self.edge_length(way.remove(0));
            minus -= first;
            plus -= first;
        }
        let mut last = 0;
        while last + 1 < way.len() && plus > self.edge_length(way[last]) {
            plus -= self.edge_length(way[last]);
            last += 1;
        }
        way.truncate(last + 1);
        (!way.is_empty()).then(|| Train {
            address: decoder_address(&self.decoders[&stock.decoder]),
            way,
            minus,
            plus,
            forward_plus: stock.faces_right,
            mm_s: stock.mm_s,
            speed: 0.0,
            forward: true,
            crashed: false,
        })
    }

    /// Makes sure that the locomotive is on the layout: if not, it replaces the train
    /// standing at the given sensor, or on its home track.
    pub fn place(&mut self, address: u16, sensor: Option<u16>) {
        let Some(i) = self.locomotive(address) else {
            return;
        };
        if self.trains.iter().any(|v| v.address == address) {
            return;
        }
        let given = sensor.and_then(|s| self.plan.section_with(s));
        let Some(section) = given.or(self.stock[i].home) else {
            return;
        };
        let there = self.train_in(section);
        if there.is_some_and(|t| {
            let v = &self.trains[t];
            v.speed > 0.0 || v.way.iter().any(|s| self.tracks.section_at(s.0) != section)
        }) {
            return;
        }
        if let Some(new) = self.standing(i, section) {
            match there {
                Some(t) => self.trains[t] = new,
                None => self.trains.push(new),
            }
        }
    }

    /// The locomotive whose decoder has the address now.
    fn locomotive(&self, address: u16) -> Option<usize> {
        let has = |s: &Stock| decoder_address(&self.decoders[&s.decoder]) == address;
        self.stock.iter().position(has)
    }

    /// Which train is in the section.
    fn train_in(&self, section: usize) -> Option<usize> {
        let there = |v: &Train| v.way.iter().any(|s| self.tracks.section_at(s.0) == section);
        self.trains.iter().position(there)
    }

    #[cfg(test)]
    pub fn faces_left(&self, address: u16) -> bool {
        let train = self.trains.iter().find(|v| v.address == address);
        !train.unwrap().forward_plus
    }

    /// Sensors of the sections under a train, from its "minus" end.
    #[cfg(test)]
    pub fn sensors_under(&self, address: u16) -> Vec<u16> {
        let train = self.trains.iter().find(|v| v.address == address);
        let steps = train.into_iter().flat_map(|v| &v.way);
        let sensor = |s: &Step| self.plan.sections[self.tracks.section_at(s.0)].sensor;
        let mut all: Vec<u16> = steps.filter_map(sensor).collect();
        all.dedup();
        all
    }

    /// Is the section long enough for the train?
    #[cfg(test)]
    pub fn fits(&self, address: u16, sensor: u16) -> bool {
        let section = self.plan.section_with(sensor).unwrap();
        let stock = &self.stock[self.locomotive(address).unwrap()];
        stock.length + 50.0 <= self.length(&self.tracks.way_through(section))
    }

    /// Is the switch or the light wired the other way round?
    pub fn inverted(&self, address: u16) -> bool {
        self.plan.inverted_outputs().contains(&address)
    }

    /// Sensors of the detectors.
    pub fn sensors(&self) -> BTreeSet<u16> {
        self.plan.sections.iter().filter_map(|s| s.sensor).collect()
    }

    /// Puts a locomotive or a module on the programming track (instead of what was there).
    pub fn place_for_programming(&mut self, owner: Owner) {
        let found = match owner {
            Owner::Locomotive(a) => self.locomotive(a).map(|i| self.stock[i].decoder),
            Owner::Module(a) => {
                let mut modules = self.decoders.range(sim_modules::FIRST..);
                let found = modules.find(|(_, cvs)| sim_modules::address(cvs) == a);
                found.map(|(&id, _)| id)
            }
        };
        if found.is_some() {
            self.programming_track = found;
        }
    }

    fn write_cv(&mut self, decoder: u16, cv: u16, value: u8) -> bool {
        let Some(cvs) = self.decoders.get_mut(&decoder) else {
            return false;
        };
        if decoder >= sim_modules::FIRST {
            return sim_modules::write(cvs, cv, value);
        }
        let before = decoder_address(cvs);
        match (cv, read_cv(cvs, cv)) {
            (8, _) if value == 8 => {
                *cvs = decoder_of(decoder);
                cvs.extend([(1, 3), (29, 2)]);
            }
            (7 | 8, _) | (_, None) => return false,
            _ => {
                cvs.insert(on_page(cvs, cv), value);
            }
        }
        let now = decoder_address(cvs);
        if decoder != NEW_DECODER {
            for v in self.trains.iter_mut().filter(|v| v.address == before) {
                v.address = now;
            }
        }
        true
    }

    /// Programming task from slot 124: answers at once whether it was accepted.
    fn program(&mut self, b: &[u8]) -> Vec<Vec<u8>> {
        let answer = |status: u8| vec![with_checksum(&[0xB4, 0x6F, status])];
        if self.task.is_some() {
            return answer(0);
        }
        let mut result = b[..13].to_vec();
        result[0] = 0xE7;
        let Ok(Message::Programming { cv, value, .. }) = decode(&with_checksum(&result)) else {
            return answer(0x7F);
        };
        let write = b[3] & 0x40 != 0;
        if b[3] & 0x04 != 0 {
            let address = u16::from(b[5]) << 7 | u16::from(b[6]);
            if let (true, Some(i)) = (write, self.locomotive(address)) {
                self.write_cv(self.stock[i].decoder, cv, value);
            }
            return answer(0x40);
        }
        let on_track = self.programming_track;
        let known = on_track.and_then(|d| match &self.decoders[&d] {
            cvs if d >= sim_modules::FIRST => sim_modules::read(cvs, cv),
            cvs => read_cv(cvs, cv),
        });
        result[4] = match (on_track, known) {
            (None, _) => 1,
            (Some(d), _) if write => u8::from(!self.write_cv(d, cv, value)) << 1,
            (_, None) => 4,
            (_, Some(v)) => {
                result[8] = result[8] & !2 | v >> 6 & 2;
                result[10] = v & 0x7F;
                0
            }
        };
        let duration = if write { 0.2 } else { 0.5 };
        self.task = Some((self.time + duration, with_checksum(&result)));
        answer(1)
    }

    /// The command station turns the power off by itself. Returns its message.
    #[cfg(test)]
    pub fn short_circuit(&mut self) -> Vec<u8> {
        (self.power, self.short) = (false, true);
        crate::encode::power(false)
    }

    pub fn occupied(&self) -> BTreeSet<u16> {
        let all = self.trains.iter().flat_map(|v| &v.way);
        let sections = all.map(|s| &self.plan.sections[self.tracks.section_at(s.0)]);
        sections.filter_map(|s| s.sensor).collect()
    }

    fn slot(&self, c: u8) -> Vec<u8> {
        let s = self.slots.get(&c).copied().unwrap_or_default();
        with_checksum(&[
            0xE7,
            0x0E,
            c,
            s.stat,
            (s.address & 0x7F) as u8,
            s.speed,
            s.dirf,
            0x04 | u8::from(!self.halted) << 1 | u8::from(self.power || self.short),
            0,
            (s.address >> 7) as u8,
            s.snd,
            0,
            0,
        ])
    }

    fn report_all(&self) -> Vec<Vec<u8>> {
        let one = |n: u16| sensor_message(n, self.reported.contains(&n));
        self.sensors().into_iter().map(one).collect()
    }

    /// Handles a message and returns what the command station and detectors answer.
    pub fn receive(&mut self, b: &[u8]) -> Vec<Vec<u8>> {
        let Ok(z) = decode(b) else { return vec![] };
        let rejected = |op: u8| vec![with_checksum(&[0xB4, op & 0x7F, 0])];
        match (b[0], z) {
            (_, Message::Power(n)) => {
                let comes = n && !self.power;
                self.power = n;
                (self.halted, self.short) = (false, false);
                match self.detectors {
                    Detectors::ReportAfterPowerOn if n => self.wakes = Some(self.time + 2.0),
                    Detectors::ReportAfterPowerCut if comes => self.wakes = Some(self.time + 2.0),
                    _ => {}
                }
            }
            (_, Message::EmergencyStop) => {
                self.halted = true;
                self.slots.values_mut().for_each(|s| s.speed = 1);
            }
            (0xA0, _) => self.modify_slot(b[1], |s| s.speed = b[2]),
            (0xA1, _) => self.modify_slot(b[1], |s| s.dirf = b[2]),
            (0xA2, _) => self.modify_slot(b[1], |s| s.snd = b[2]),
            (
                0xED,
                Message::HigherFunctions {
                    locomotive,
                    mask,
                    functions,
                },
            ) => {
                if HIGHER.contains(&mask) {
                    let known = self.higher.entry(locomotive).or_default();
                    *known = *known & !mask | functions;
                }
                return vec![with_checksum(&[0xB4, 0x6D, 0x7F])];
            }
            // query for the detectors: four groups, all are answered on the first one
            (0xB0, _) if b[1] == 0x78 && b[2] == 0x27 => {
                let mut all = self.report_all();
                if self.detectors != Detectors::Answer {
                    all.retain(|b| b[2] & 0x10 != 0);
                }
                return all;
            }
            (0xB0, Message::Switch { address, .. }) if address > 1016 => {}
            (
                0xB0,
                Message::Switch {
                    address,
                    straight,
                    active,
                },
            ) => {
                let straight = straight != self.inverted(address);
                if active {
                    self.move_bridges((address, straight));
                }
                let changed = self
                    .switches
                    .insert(address, straight)
                    .is_some_and(|p| p != straight);
                if changed && self.trains.iter().any(|v| self.on_switch(v, address)) {
                    self.notices.push(tr!(
                        "switch LT{address} moved under a train",
                        "výhybka LT{address} přestavena pod vlakem",
                        "Weiche LT{address} wurde unter einem Zug gestellt"
                    ));
                }
            }
            (0xBF, _) => {
                let address = u16::from(b[1]) << 7 | u16::from(b[2]);
                let found = self.slots.iter().find(|s| s.1.address == address);
                let Some(c) = found
                    .map(|s| *s.0)
                    .or_else(|| (1..120).find(|c| !self.slots.contains_key(c)))
                else {
                    return rejected(b[0]);
                };
                self.slots.entry(c).or_insert(Slot {
                    address,
                    stat: 0x03,
                    ..Slot::default()
                });
                return vec![self.slot(c)];
            }
            (0xBA, _) if b[1] == b[2] => {
                if !self.slots.contains_key(&b[1]) {
                    return rejected(b[0]);
                }
                self.modify_slot(b[1], |s| s.stat |= 0x30);
                return vec![self.slot(b[1])];
            }
            (0xBB, _) => return vec![self.slot(b[1])],
            (0xB5, _) => self.modify_slot(b[1], |s| s.stat = b[2]),
            (0xEF, _) if b.len() == 14 && b[2] == PROGRAMMER => return self.program(b),
            _ => {}
        }
        vec![]
    }

    fn modify_slot(&mut self, slot: u8, f: impl FnOnce(&mut Slot)) {
        if let Some(s) = self.slots.get_mut(&slot) {
            f(s)
        }
    }

    /// Advances time and returns messages from the detectors and the programmer.
    pub fn step(&mut self, dt: f64) -> Vec<Vec<u8>> {
        self.time += dt;
        for i in 0..self.trains.len() {
            self.move_train(i, dt);
        }
        let mut now = self.occupied();
        if let Some(k) = self.flickers {
            if ((self.time * 1.5) as u64).is_multiple_of(2) {
                now.insert(k);
            } else {
                now.remove(&k);
            }
        }
        let mut messages: Vec<Vec<u8>> = now
            .symmetric_difference(&self.reported)
            .map(|&b| sensor_message(b, now.contains(&b)))
            .collect();
        self.reported = now;
        if self.wakes.is_some_and(|t| t <= self.time) {
            self.wakes = None;
            messages = self.report_all();
        }
        if self.task.as_ref().is_some_and(|t| t.0 <= self.time) {
            messages.extend(self.task.take().map(|t| t.1));
        }
        messages
    }

    /// Would moving the switch derail the train?
    fn on_switch(&self, v: &Train, address: u16) -> bool {
        let mut inner = v.way[..v.way.len() - 1].iter();
        inner.any(|&s| self.tracks.switch_after(s) == Some(address))
    }

    fn move_train(&mut self, i: usize, dt: f64) {
        let mut v = self.trains.remove(i);
        let slot = self.slots.values().find(|s| s.address == v.address);
        let (r, forward) = slot.map_or((0, v.forward), |s| (s.speed, s.dirf & 0x20 == 0));
        let target = f64::from(r.saturating_sub(1)) / 126.0;
        if !self.power || r == 1 || v.crashed {
            v.speed = 0.0;
        } else if forward != v.forward && v.speed > 0.0 {
            // the decoder brakes first and only then reverses
            v.speed = (v.speed - ACCELERATION * dt).max(0.0);
        } else {
            v.forward = forward;
            v.speed += (target - v.speed).clamp(-ACCELERATION * dt, ACCELERATION * dt);
        }
        if v.speed > 0.0 {
            let distance = v.speed * v.mm_s * dt;
            if let Err(accident) = self.advance(&mut v, distance) {
                v.crashed = true;
                v.speed = 0.0;
                self.notices.push(accident);
            }
        }
        self.trains.insert(i, v);
    }

    /// Moves a train that has been taken off the layout. After an accident it stands
    /// exactly at the end of the track.
    fn advance(&self, v: &mut Train, distance: f64) -> Result<(), String> {
        if v.forward == v.forward_plus {
            v.minus += distance;
            v.plus += distance;
            loop {
                let last = v.way[v.way.len() - 1];
                let length = self.edge_length(last);
                if v.plus <= length {
                    break;
                }
                match self.ahead(v.address, last) {
                    Ok(next) => v.way.push(next),
                    Err(accident) => {
                        v.plus = length;
                        return Err(accident);
                    }
                }
                v.plus -= length;
            }
            while v.way.len() > 1 && v.minus > self.edge_length(v.way[0]) {
                v.minus -= self.edge_length(v.way.remove(0));
            }
        } else {
            v.minus -= distance;
            v.plus -= distance;
            while v.minus < 0.0 {
                match self.ahead(v.address, turned(v.way[0])) {
                    Ok(next) => v.way.insert(0, turned(next)),
                    Err(accident) => {
                        v.minus = 0.0;
                        return Err(accident);
                    }
                }
                v.minus += self.edge_length(v.way[0]);
            }
            while v.way.len() > 1 && v.plus < 0.0 {
                v.way.pop();
                v.plus += self.edge_length(v.way[v.way.len() - 1]);
            }
        }
        Ok(())
    }

    fn move_bridges(&mut self, command: (u16, bool)) {
        for i in 0..self.bridges.len() {
            let (t, b) = (&self.plan.turntables[i], self.bridges[i]);
            let place = t.place_by(command, b.place);
            if place.is_none() || place == b.place {
                continue;
            }
            self.bridges[i] = Bridge {
                place,
                until: self.time + t.time,
            };
            // it has pulled the track away under a train that was only half on it
            let Some((edge, _)) = self.tracks.step_between(bridge_line(t)) else {
                continue;
            };
            let on_edge = |v: &Train| v.way.len() > 1 && v.way.iter().any(|s| s.0 == edge);
            if let Some(v) = self.trains.iter_mut().find(|v| on_edge(v)) {
                v.crashed = true;
                self.notices.push(tr!(
                    "{} moved under a train",
                    "{} se pohnula pod vlakem",
                    "{} hat sich unter einem Zug bewegt",
                    t.name
                ));
            }
        }
    }

    /// The next step from a track to the bridge that stands there, or from the bridge.
    fn over_bridge(&self, step: Step) -> Option<Step> {
        let [_, end] = self.tracks.ends(step);
        for (t, b) in self.plan.turntables.iter().zip(&self.bridges) {
            let line = bridge_line(t);
            let Some((track, other)) = b.place.filter(|_| self.time >= b.until) else {
                continue;
            };
            // what is at the marked end of the bridge and at the other one
            let mut ends = [Some(track), t.opposite(track)];
            if other {
                ends.reverse();
            }
            let on_bridge = self.tracks.step_between(line).map(|s| s.0) == Some(step.0);
            if on_bridge {
                let left = usize::from(end != line[0]);
                let k = &t.tracks[ends[left]?];
                let all = self.tracks.edges().flat_map(|e| [(e, true), (e, false)]);
                let mut all = all.filter(|&s| s.0 != step.0);
                return all.find(|&s| near(self.tracks.ends(s)[0], [k.x, k.y]));
            }
            let here =
                |i: &Option<usize>| i.is_some_and(|i| near(end, [t.tracks[i].x, t.tracks[i].y]));
            if let Some(left) = ends.iter().position(here) {
                let [a, b] = line;
                return self
                    .tracks
                    .step_between(if left == 0 { [a, b] } else { [b, a] });
            }
        }
        None
    }

    /// The next step of a train, or what happens to it there.
    fn ahead(&self, address: u16, step: Step) -> Result<Step, String> {
        let here = self.tracks.section_at(step.0);
        let set = |a: u16| self.switches.get(&a).copied().unwrap_or(true);
        let next = self.over_bridge(step);
        let next = next.or_else(|| self.tracks.onward(step, &set));
        let Some(next) = next else {
            let place = self.plan.section_name(here);
            return Err(tr!(
                "locomotive {address}: no track leads on from {place} (end of the track or a \
                 wrong switch)",
                "lokomotiva {address}: dál nevede kolej, stojí v místě {place} (konec koleje \
                 nebo špatná výhybka)", "Lok {address}: Von {place} führt kein Gleis weiter (Gleisende oder falsch gestellte Weiche)"
            ));
        };
        let there = self.tracks.section_at(next.0);
        match self.train_in(there).filter(|_| there != here) {
            None => Ok(next),
            Some(other) => {
                let (place, other) = (self.plan.section_name(there), self.trains[other].address);
                Err(tr!(
                    "Collision: locomotive {address} ran into locomotive {other} in {place}",
                    "Srážka: lokomotiva {address} najela do lokomotivy {other} v místě {place}",
                    "Zusammenstoß: Lok {address} ist in {place} auf Lok {other} aufgefahren"
                ))
            }
        }
    }
}

type Clients = Arc<Mutex<Vec<(u64, TcpStream)>>>;

fn broadcast(clients: &Clients, messages: &[Vec<u8>]) {
    if messages.is_empty() {
        return;
    }
    let mut text = String::new();
    for z in messages {
        text.push_str("RECEIVE");
        z.iter().for_each(|b| text.push_str(&format!(" {b:02X}")));
        text.push_str("\r\n");
    }
    clients
        .lock()
        .unwrap()
        .retain_mut(|k| k.1.write_all(text.as_bytes()).is_ok());
}

/// Starts the simulator on 127.0.0.1 (port 0 = any free one). It ends when nobody else
/// has the world any more.
pub fn start(port: u16, world: &Arc<Mutex<World>>) -> std::io::Result<SocketAddr> {
    let l = TcpListener::bind(("127.0.0.1", port))?;
    let address = l.local_addr()?;
    let clients: Clients = Arc::default();
    let world = Arc::downgrade(world);
    let (s, k) = (world.clone(), clients.clone());
    thread::spawn(move || {
        let mut previous = Instant::now();
        while let Some(s) = s.upgrade() {
            thread::sleep(STEP);
            let dt = previous.elapsed().as_secs_f64().min(0.5);
            previous = Instant::now();
            // the world stays locked while broadcasting, so that messages keep their order
            let mut s = s.lock().unwrap();
            let z = s.step(dt);
            broadcast(&k, &z);
        }
        // wakes up the other thread, which then ends too
        let _ = TcpStream::connect(address);
    });
    thread::spawn(move || {
        for (id, connection) in l.incoming().flatten().enumerate() {
            if world.strong_count() == 0 {
                return;
            }
            let (s, k) = (world.clone(), clients.clone());
            thread::spawn(move || serve(id as u64, connection, s, k));
        }
    });
    Ok(address)
}

fn serve(id: u64, mut connection: TcpStream, world: Weak<Mutex<World>>, clients: Clients) {
    let _ = connection.set_nodelay(true);
    let _ = connection.set_write_timeout(Some(Duration::from_secs(1)));
    let Ok(mut out) = connection.try_clone() else {
        return;
    };
    if out
        .write_all(b"VERSION Hradlo command station simulator 1\r\n")
        .is_err()
    {
        return;
    }
    clients.lock().unwrap().push((id, out));
    let mut assembler = LineAssembler::default();
    let mut buf = [0; 1024];
    while let Ok(n) = connection.read(&mut buf) {
        if n == 0 {
            break;
        }
        for line in assembler.push(&buf[..n]) {
            let mut words = line.split_whitespace();
            if words.next() != Some("SEND") {
                continue;
            }
            let b: Option<Vec<u8>> = words.map(|s| u8::from_str_radix(s, 16).ok()).collect();
            let valid = b.filter(|b| decode(b).is_ok());
            // a real LocoNet manages some 100-200 messages per second
            thread::sleep(Duration::from_millis(4));
            let Some(world) = world.upgrade() else {
                return;
            };
            let mut s = world.lock().unwrap();
            if let Some(b) = &valid {
                broadcast(&clients, std::slice::from_ref(b));
            }
            let response: &[u8] = if valid.is_some() {
                b"SENT OK\r\n"
            } else {
                b"SENT ERROR\r\n"
            };
            if let Some(k) = clients.lock().unwrap().iter_mut().find(|k| k.0 == id) {
                let _ = k.1.write_all(response);
            }
            if let Some(b) = valid {
                let o = s.receive(&b);
                broadcast(&clients, &o);
            }
        }
    }
    clients.lock().unwrap().retain(|k| k.0 != id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode;

    #[test]
    fn ends_with_the_world() {
        let world = Arc::new(Mutex::new(World::new(&Plan::test())));
        let address = start(0, &world).unwrap();
        drop(TcpStream::connect(address).unwrap());
        drop(world);
        let free = (0..50).any(|_| {
            thread::sleep(Duration::from_millis(20));
            TcpListener::bind(address).is_ok()
        });
        assert!(free);
    }

    fn drive(s: &mut World, address: u16, forward: bool, r: u8) {
        let o = s.receive(&encode::request_locomotive(address));
        let c = o[0][2];
        s.receive(&encode::acquire_slot(c));
        s.receive(&encode::direction_f0_f4(c, forward, 0));
        s.receive(&encode::speed(c, r));
    }

    fn train(s: &World, address: u16) -> &Train {
        s.trains.iter().find(|v| v.address == address).unwrap()
    }

    /// Drives until the train is only in the target block; returns the blocks passed.
    fn run_to_block(s: &mut World, address: u16, target: u16) -> Vec<u16> {
        let mut path = vec![];
        for _ in 0..20_000 {
            s.step(0.05);
            for b in s.sensors_under(address) {
                if !path.contains(&b) {
                    path.push(b);
                }
            }
            if s.sensors_under(address) == [target] {
                return path;
            }
            assert!(s.notices.is_empty(), "{:?} {path:?}", s.notices);
        }
        panic!("did not arrive: {path:?}");
    }

    #[test]
    fn train_11_from_lipova_to_bukova() {
        let mut s = World::new(&Plan::test());
        // Lipova 1 -> odd line -> Bukova 1
        for (lt, p) in [
            (203, true),
            (202, true),
            (200, true),
            (205, true),
            (206, true),
        ] {
            s.receive(&encode::switch(lt, p != s.inverted(lt), true));
        }
        s.notices.clear();
        drive(&mut s, 11, false, 80);
        let path = run_to_block(&mut s, 11, 11);
        assert_eq!(path[0], 5);
        assert!(path.contains(&15) && path.contains(&1), "{path:?}");
        // detector messages match the position
        assert!(s.reported.contains(&11) && !s.reported.contains(&5));
    }

    fn length_of(s: &World, sensor: u16) -> f64 {
        s.length(&s.tracks.way_through(s.plan.section_with(sensor).unwrap()))
    }

    #[test]
    fn lengths_from_the_plan() {
        let plan = Plan::measured();
        let s = World::new(&plan);
        for section in &plan.sections {
            let sensor = section.sensor.unwrap();
            let given = 10.0 * f64::from(section.length.unwrap());
            assert!((length_of(&s, sensor) - given).abs() < 0.1, "{sensor}");
        }
        // every train stops before the end of the track
        for t in &plan.trains {
            for k in t.stops.iter().flat_map(|s| &s.tracks) {
                let way = s.speeds[&t.address] * ride(t, k.time);
                assert!(way < 0.86 * length_of(&s, k.sensor), "{}", t.address);
            }
        }
        // one known length: that track has it, the others are still estimated
        let mut one = Plan::test();
        let i = one.section_with(5).unwrap();
        one.sections[i].length = Some(187);
        let s = World::new(&one);
        assert!((length_of(&s, 5) - 1870.0).abs() < 0.1);
        assert!(length_of(&s, 6) > 500.0);
        one.sections[i].length = Some(0);
        assert!(Plan::from_json(&one.json()).is_err());
    }

    /// A train must not jump into the next section when its track gets shorter.
    #[test]
    fn track_gets_shorter_under_a_train() {
        let mut plan = Plan::test();
        let mut s = World::new(&plan);
        let stored = s.store();
        let i = plan.section_with(5).unwrap();
        plan.sections[i].length = Some(30);
        let mut again = World::new(&plan);
        again.restore(&stored).unwrap();
        s.set_plan(&plan);
        for s in [&mut s, &mut again] {
            let v = train(s, 11);
            assert!(s.has_room(&v.way, v.minus, v.plus));
            drive(s, 11, false, 10);
            s.step(0.05);
            assert_eq!(s.sensors_under(11), [5]);
        }
    }

    #[test]
    fn collision_and_power_off() {
        let mut s = World::new(&Plan::test());
        s.receive(&encode::power(false));
        drive(&mut s, 11, false, 127);
        (0..200).for_each(|_| drop(s.step(0.05)));
        assert_eq!(s.sensors_under(11), [5]);
        s.receive(&encode::power(true));
        // Bukova 3 is occupied by Train 10
        s.receive(&encode::switch(205, s.inverted(205), true));
        (0..2000).for_each(|_| drop(s.step(0.05)));
        assert_eq!(s.notices.len(), 1, "{:?}", s.notices);
        assert!(s.notices[0].starts_with("Collision"));
        assert!(train(&s, 11).crashed);
    }

    #[test]
    fn sensors_on_query_and_flicker() {
        let mut s = World::new(&Plan::test());
        let o: Vec<_> = encode::query_sensors()
            .iter()
            .flat_map(|z| s.receive(z))
            .collect();
        assert_eq!(o.len(), 40);
        for (i, z) in o.iter().enumerate() {
            let address = i as u16 + 1;
            assert_eq!(
                decode(z),
                Ok(Message::Sensor {
                    address,
                    occupied: s.occupied().contains(&address)
                })
            );
        }
        s.flickers = Some(32);
        let n: usize = (0..200).map(|_| s.step(0.05).len()).sum();
        assert!(n >= 10, "{n}");
    }

    #[test]
    fn layout_survives_the_end_of_the_program() {
        let mut s = World::new(&Plan::test());
        s.receive(&crate::encode::request_locomotive(11));
        let slot = *s.slots.keys().next().unwrap();
        s.receive(&crate::encode::switch(150, true, true)); // a signal
        s.receive(&crate::encode::speed(slot, 60));
        for _ in 0..100 {
            s.step(0.05);
        }
        let train = |s: &World| {
            let v = s.trains.iter().find(|v| v.address == 11).unwrap();
            (s.sensors_under(11), (v.plus * 1000.0).round())
        };
        let text = s.store();
        let mut again = World::new(&Plan::test());
        assert_ne!(train(&again), train(&s));
        again.restore(&text).unwrap();
        assert_eq!(train(&again), train(&s));
        assert_eq!(again.occupied(), s.occupied());
        // nonsense changes nothing, and neither does a track that is not there any more
        assert!(again.restore("{}").is_err());
        let missing = text.replace("454.0", "455.0");
        assert_ne!(missing, text);
        assert!(again.restore(&missing).is_err());
        assert_eq!(train(&again), train(&s));
        // after an accident everybody starts at home
        s.trains[0].crashed = true;
        again.restore(&s.store()).unwrap();
        assert_eq!(train(&again), train(&World::new(&Plan::test())));
    }
}
