//! What we know about the layout from what we have heard.

use crate::tr;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, SystemTime};

use crate::lbserver::{parse_line, Event, Line};
use crate::loconet::{decode, Message, PROGRAMMER};
use crate::plan::Plan;

/// A shorter "free" between two occupancies is most likely a loss of contact.
const DROPOUT: Duration = Duration::from_millis(4000);
const WINDOW: Duration = Duration::from_secs(60);
/// This many changes per WINDOW is not traffic any more but a fault.
const FLICKER_LIMIT: usize = 10;

#[derive(Default)]
pub struct Sensor {
    /// None = not heard from since connecting. Turns to free only after the delay set
    /// in the plan.
    pub occupied: Option<bool>,
    /// Since when an occupied section has been reported free, not believed yet.
    waiting: Option<SystemTime>,
    pub changes: u32,
    pub dropouts: u32,
    pub max_per_minute: usize,
    change_times: VecDeque<SystemTime>,
    free_since: Option<SystemTime>,
}

impl Sensor {
    fn report(&mut self, time: SystemTime, occupied: bool, delay: Duration) {
        if self.occupied.is_none() {
            self.occupied = Some(occupied); // the first report is not a change
        } else if self.occupied == Some(occupied) {
            if self.waiting.take().is_some() {
                self.dropouts += 1; // hidden by the delay
            }
        } else if occupied {
            self.change(time, true);
        } else {
            self.waiting.get_or_insert(time);
            self.settle(time, delay);
        }
    }

    /// Believes "free" that has lasted long enough. Returns for how long it has.
    fn settle(&mut self, now: SystemTime, delay: Duration) -> Option<Duration> {
        let since = self.waiting?;
        let Ok(lasts) = now.duration_since(since) else {
            self.waiting = Some(now); // somebody has turned the clock back
            return None;
        };
        if lasts < delay {
            return None;
        }
        self.waiting = None;
        self.change(since, false);
        Some(lasts)
    }

    fn change(&mut self, time: SystemTime, occupied: bool) {
        self.occupied = Some(occupied);
        self.changes += 1;
        self.change_times.push_back(time);
        self.drop_old(time);
        self.max_per_minute = self.max_per_minute.max(self.change_times.len());
        if occupied {
            let free = self
                .free_since
                .take()
                .and_then(|since| time.duration_since(since).ok());
            if free.is_some_and(|d| d < DROPOUT) {
                self.dropouts += 1;
            }
        } else {
            self.free_since = Some(time);
        }
    }

    fn drop_old(&mut self, now: SystemTime) {
        while self
            .change_times
            .front()
            .is_some_and(|&t| now.duration_since(t).is_ok_and(|d| d > WINDOW))
        {
            self.change_times.pop_front();
        }
    }

    pub fn per_minute(&self, now: SystemTime) -> usize {
        self.change_times
            .iter()
            .filter(|&&t| !now.duration_since(t).is_ok_and(|d| d > WINDOW))
            .count()
    }

    pub fn flickers(&self, now: SystemTime) -> bool {
        self.per_minute(now) >= FLICKER_LIMIT
    }

    pub fn flickered(&self) -> bool {
        self.max_per_minute >= FLICKER_LIMIT
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Locomotive {
    pub address: Option<u16>,
    pub speed: u8,
    pub forward: bool,
}

#[derive(Default)]
pub struct State {
    pub connected: bool,
    pub last_error: Option<String>,
    pub version: Option<String>,
    pub power: Option<bool>,
    /// The command station has reported that it turned the power off, for example after a
    /// short circuit. Its slots may go on claiming that the tracks have it.
    cut: bool,
    /// An emergency stop holds the trains, although the tracks have power.
    pub halted: bool,
    pub sensors: BTreeMap<u16, Sensor>,
    pub slots: BTreeMap<u8, Locomotive>,
    /// Last command to the switches since connecting; true = straight.
    pub switches: BTreeMap<u16, bool>,
    /// Switches and lights wired the other way round, see `plan::Switch::inverted`.
    inverted: BTreeSet<u16>,
    /// Names of the sections of the plan by their sensors.
    pub names: BTreeMap<u16, String>,
    /// Delays of the sensors, see `plan::Section::free_delay`.
    delays: BTreeMap<u16, Duration>,
    pub received: u64,
    pub invalid: u64,
    pub disconnects: u32,
    pub last_message: Option<SystemTime>,
    /// The command station does not speak LocoNet and `stations.rs` translates;
    /// the power in its slots is then only a guess.
    pub bridged: bool,
}

impl State {
    /// What the plan says about switches and sensors.
    pub fn follow(&mut self, plan: &Plan) {
        self.names = plan
            .sections
            .iter()
            .filter_map(|s| Some((s.sensor?, s.name.clone())))
            .collect();
        self.delays.clear();
        for s in &plan.sections {
            let Some(sensor) = s.sensor else { continue };
            let delay = Duration::try_from_secs_f64(s.free_delay).unwrap_or_default();
            let longest = self.delays.entry(sensor).or_default();
            *longest = delay.max(*longest);
        }
        self.set_inverted(plan.inverted_outputs());
    }

    /// Call it often: believes the reports of free whose delay is over. Returns these
    /// sensors and for how long they have really been free.
    pub fn settle(&mut self, now: SystemTime) -> Vec<(u16, Duration)> {
        let delays = &self.delays;
        let settled = self.sensors.iter_mut().filter_map(|(a, s)| {
            let delay = delays.get(a).copied().unwrap_or_default();
            Some((*a, s.settle(now, delay)?))
        });
        settled.collect()
    }

    fn set_inverted(&mut self, inverted: BTreeSet<u16>) {
        for a in self.inverted.symmetric_difference(&inverted) {
            if let Some(straight) = self.switches.get_mut(a) {
                *straight = !*straight;
            }
        }
        self.inverted = inverted;
    }

    /// The message with the real position of the switch.
    fn real_position(&self, mut z: Message) -> Message {
        if let Message::Switch {
            address, straight, ..
        } = &mut z
        {
            *straight ^= self.inverted.contains(address);
        }
        z
    }

    /// Handles an event and returns a text for the listing if it is worth mentioning.
    pub fn handle_event(&mut self, time: SystemTime, u: &Event) -> Option<String> {
        match u {
            Event::Connected => {
                self.connected = true;
                self.last_error = None;
                Some(tr!("connected", "připojeno", "verbunden"))
            }
            Event::Disconnected(reason) => {
                let is_new = self.last_error.as_ref() != Some(reason);
                if self.connected {
                    self.disconnects += 1;
                }
                self.connected = false;
                self.last_error = Some(reason.clone());
                // We do not know what happened without us; the statistics stay
                (self.power, self.cut) = (None, false);
                self.slots.clear();
                self.switches.clear();
                for s in self.sensors.values_mut() {
                    s.occupied = None;
                    s.free_since = None;
                    s.waiting = None;
                }
                is_new.then(|| {
                    tr!(
                        "no connection: {reason}",
                        "bez spojení: {reason}",
                        "keine Verbindung: {reason}"
                    )
                })
            }
            Event::Line(r) => match parse_line(r) {
                Line::Other | Line::Wire(_) => None,
                Line::Notice(text) => Some(text),
                Line::Version(v) => {
                    self.version = Some(v.clone());
                    Some(format!("server {v}"))
                }
                Line::Invalid => {
                    self.invalid += 1;
                    Some(tr!(
                        "unreadable line: {r}",
                        "nečitelný řádek: {r}",
                        "unlesbare Zeile: {r}"
                    ))
                }
                Line::Message(b) => match decode(&b) {
                    Err(e) => {
                        self.invalid += 1;
                        Some(tr!(
                            "bad message ({e}): {r}",
                            "vadná zpráva ({e}): {r}",
                            "fehlerhafte Meldung ({e}): {r}"
                        ))
                    }
                    Ok(z) => {
                        let z = self.real_position(z);
                        self.received += 1;
                        self.last_message = Some(time);
                        // slots carry the track power state too, but in the result
                        // of programming it can not be trusted
                        if b[0] == 0xE7 && b.len() == 14 && b[2] != PROGRAMMER && !self.bridged {
                            let on = b[7] & 1 != 0;
                            if !(on && self.cut) {
                                self.power = Some(on);
                            }
                            // it ends only with a message, not every station tells here
                            self.halted |= b[7] & 2 == 0;
                        }
                        self.apply(time, &z);
                        let name = match z {
                            Message::Sensor { address, .. } => self.names.get(&address),
                            _ => None,
                        };
                        let name = name.filter(|n| !n.is_empty());
                        Some(name.map_or(z.to_string(), |n| format!("{z} ({n})")))
                    }
                },
            },
        }
    }

    fn apply(&mut self, time: SystemTime, z: &Message) {
        match *z {
            Message::Power(n) => {
                (self.power, self.cut, self.halted) = (Some(n), !n, false);
            }
            Message::Sensor { address, occupied } => {
                let delay = self.delays.get(&address).copied().unwrap_or_default();
                let sensor = self.sensors.entry(address).or_default();
                sensor.report(time, occupied, delay);
            }
            Message::Speed { slot, speed } => self.slots.entry(slot).or_default().speed = speed,
            Message::DirectionFunctions { slot, forward, .. } => {
                self.slots.entry(slot).or_default().forward = forward
            }
            Message::Slot {
                slot,
                locomotive,
                speed,
                forward,
                in_use,
                ..
            } => {
                if in_use {
                    let l = Locomotive {
                        address: Some(locomotive),
                        speed,
                        forward,
                    };
                    self.slots.insert(slot, l);
                } else {
                    self.slots.remove(&slot);
                }
            }
            Message::Switch {
                address,
                straight,
                active: true,
            } => {
                self.switches.insert(address, straight);
            }
            Message::EmergencyStop => {
                self.halted = true;
                self.slots.values_mut().for_each(|l| l.speed = 1);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(ms: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_millis(1_000_000 + ms)
    }

    fn ls32(s: &mut State, ms: u64, occupied: bool) {
        let r = if occupied {
            "RECEIVE B2 0F 70 32"
        } else {
            "RECEIVE B2 0F 60 22"
        };
        s.handle_event(v(ms), &Event::Line(r.into()));
    }

    #[test]
    fn dropout_and_normal_passage() {
        let mut s = State::default();
        ls32(&mut s, 0, true);
        ls32(&mut s, 1000, false);
        ls32(&mut s, 1500, true); // dropout of 0.5 s
        ls32(&mut s, 9000, false);
        ls32(&mut s, 60_000, true); // the next train
        let x = &s.sensors[&32];
        assert_eq!((x.occupied, x.changes, x.dropouts), (Some(true), 4, 1));
        assert!(!x.flickers(v(60_000)));
    }

    #[test]
    fn flicker_is_detected_and_fades() {
        let mut s = State::default();
        for i in 0..30 {
            ls32(&mut s, i * 500, i % 2 == 0);
        }
        let x = &s.sensors[&32];
        assert!(x.flickers(v(15_000)));
        assert!(!x.flickers(v(200_000)));
        assert!(x.flickered());
    }

    /// The sensor 32 believed to be free only after 2 s.
    fn delayed() -> State {
        let mut plan = Plan::test();
        let u = plan.sections.iter_mut().find(|u| u.sensor == Some(32));
        u.unwrap().free_delay = 2.0;
        let mut s = State::default();
        s.follow(&plan);
        s
    }

    #[test]
    fn delay_hides_losses_of_contact() {
        let mut s = delayed();
        for i in 0..30 {
            ls32(&mut s, i * 500, i % 2 == 0);
            assert!(s.settle(v(i * 500 + 499)).is_empty());
            assert_eq!(s.sensors[&32].occupied, Some(true));
        }
        let x = &s.sensors[&32];
        // the last loss still lasts
        assert_eq!((x.changes, x.dropouts), (0, 14));
        assert!(!x.flickers(v(15_000)));
        assert!(s.settle(v(16_400)).is_empty());
        let lasts = Duration::from_millis(2100);
        assert_eq!(s.settle(v(16_600)), [(32, lasts)]);
        assert_eq!(s.sensors[&32].occupied, Some(false));
        assert!(s.settle(v(20_000)).is_empty());
        // occupied is believed at once
        ls32(&mut s, 30_000, true);
        assert_eq!(s.sensors[&32].occupied, Some(true));
    }

    #[test]
    fn clock_turned_back_does_not_block_a_delay() {
        let mut s = delayed();
        ls32(&mut s, 100_000, true);
        ls32(&mut s, 101_000, false);
        assert!(s.settle(v(1000)).is_empty());
        assert_eq!(s.settle(v(3000)).len(), 1);
    }

    /// Only a message turns the power on again after the station has turned it off.
    #[test]
    fn slots_do_not_turn_the_power_on() {
        let mut s = State::default();
        let slot = |s: &mut State, trk: u8| {
            let b = [0xE7, 0x0E, 3, 0x33, 3, 0, 0, trk, 0, 0, 0, 0, 0];
            let b = crate::encode::with_checksum(&b);
            let h: Vec<String> = b.iter().map(|x| format!("{x:02X}")).collect();
            s.handle_event(v(0), &Event::Line(format!("RECEIVE {}", h.join(" "))));
            s.power
        };
        assert_eq!(slot(&mut s, 7), Some(true));
        assert_eq!(slot(&mut s, 6), Some(false));
        assert_eq!(slot(&mut s, 7), Some(true));
        s.handle_event(v(0), &Event::Line("RECEIVE 82 7D".into()));
        assert_eq!(slot(&mut s, 7), Some(false));
        s.handle_event(v(0), &Event::Line("RECEIVE 83 7C".into()));
        assert_eq!(slot(&mut s, 7), Some(true));
        s.handle_event(v(0), &Event::Line("RECEIVE 82 7D".into()));
        s.handle_event(v(1), &Event::Disconnected("x".into()));
        s.handle_event(v(2), &Event::Connected);
        assert_eq!(
            slot(&mut s, 7),
            Some(true),
            "nobody knows about the message"
        );
    }

    #[test]
    fn repeated_report_is_no_change() {
        let mut s = State::default();
        (0..50).for_each(|i| ls32(&mut s, i * 100, true));
        assert_eq!(s.sensors[&32].changes, 0);
    }

    #[test]
    fn state_is_unknown_after_disconnect() {
        let mut s = State::default();
        s.handle_event(v(0), &Event::Connected);
        s.handle_event(v(0), &Event::Line("RECEIVE 83 7C".into()));
        ls32(&mut s, 0, true);
        assert_eq!(s.power, Some(true));
        assert!(s
            .handle_event(v(1), &Event::Disconnected("x".into()))
            .is_some());
        assert!(s
            .handle_event(v(2), &Event::Disconnected("x".into()))
            .is_none());
        assert_eq!(
            (s.power, s.sensors[&32].occupied, s.disconnects),
            (None, None, 1)
        );
        ls32(&mut s, 3000, false);
        assert_eq!(s.sensors[&32].changes, 0);
    }

    #[test]
    fn invalid_message_does_not_change_state() {
        let mut s = State::default();
        s.handle_event(v(0), &Event::Line("RECEIVE B2 0F 70 33".into()));
        assert!(s.sensors.is_empty());
        assert_eq!((s.received, s.invalid), (0, 1));
    }
}
