//! Setting, locking and releasing train routes.
//!
//! A route locks its sections and switches before anything moves. The signal
//! clears only after all switches are confirmed, returns to stop as soon as the
//! train enters, and sections are released one by one behind the train.
//! Whenever reality differs from the plan, the signal goes to stop and the
//! route stays locked until the user cancels it.
//!
//! Automatic trains use the same routes. Those belong to their train: it gives
//! them back itself and also handles their failures, see `automation`.

use crate::lang::pick;
use crate::tr;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{json_list, Controller};
use crate::routes::{Route, Tracks};
use crate::signals::{Aspect, Limit, Next};

/// Trains briefly lose contact, so a section counts as free only after this.
const SETTLE: Duration = Duration::from_secs(4);
/// A train that nobody has seen for so long in front of the end of its route stops. Most bad
/// contacts are shorter, and after a longer one it just goes on.
const OUT_OF_SIGHT: Duration = Duration::from_millis(1500);
/// Detectors are not trusted for this long after track power returns.
const POWER_SETTLE: Duration = Duration::from_secs(3);
/// Gap between switches of a route, so their drives do not all draw current at once.
const SWITCH_GAP: Duration = Duration::from_millis(250);
/// Time a switch needs to move after the command station confirms the command.
const SWITCH_MOVE: Duration = Duration::from_secs(1);
const SWITCH_TIMEOUT: Duration = Duration::from_secs(10);
/// A route cancelled in front of a waiting train is released after this, in
/// case the train is already moving.
const CANCEL_DELAY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Phase {
    /// Switches are moving.
    Setting,
    /// Locked, waiting for the train.
    Ready,
    /// The train is on the route.
    Passing,
    /// Cancelled, released at the given time.
    Releasing(Instant),
    /// Something unexpected happened; stays locked until cancelled.
    Broken,
}

#[derive(Clone, Copy, Default)]
struct PartState {
    visited: bool,
    released: bool,
    /// No usable detection: no sensor, or the user vouched for a faulty one.
    blind: bool,
}

pub(super) struct Lock {
    id: u16,
    /// Automatic train for which the route is set.
    train: Option<u16>,
    /// Why the route is broken.
    why: String,
    index: usize,
    route: Arc<Route>,
    /// Sections beyond the end of the route that the train could reach, see `Move::beyond`.
    /// The route lasts until the train stands and they are given back.
    pub(super) beyond: BTreeSet<usize>,
    pub(super) phase: Phase,
    parts: Vec<PartState>,
    since: Instant,
    confirmed: Option<Instant>,
    /// False when the target is occupied: a clear signal would promise a free track.
    clear_signal: bool,
    pub(super) target_occupied: bool,
}

impl Lock {
    fn first(&self) -> usize {
        usize::from(self.route.approach)
    }

    /// Parts still locked, with their index.
    fn held(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.parts.len()).filter(|&i| !self.parts[i].released)
    }

    /// The train goes through the section of this part twice and may still be there with
    /// its end, so the sensor says nothing about its front.
    fn hides_end(&self, i: usize) -> bool {
        let before = self.route.earlier_pass(i);
        before.is_some_and(|k| self.parts[k].visited && !self.parts[k].released)
    }

    /// The train could reach the section if it stopped too late behind the signal.
    fn guards(&self, section: usize) -> bool {
        let coming = self.parts.last().is_some_and(|p| !p.released);
        coming && (self.beyond.contains(&section) || self.route.beyond().any(|s| s == section))
    }

    fn holds_section(&self, section: usize) -> bool {
        self.held().any(|i| self.route.parts[i].section == section)
    }

    /// Position in which the route needs the switch.
    fn holds_switch(&self, address: u16) -> Option<bool> {
        self.held()
            .flat_map(|i| &self.route.parts[i].switches)
            .find(|s| s.0 == address)
            .map(|s| s.1)
    }
}

/// Progress of a train on its route.
pub(super) struct RouteState {
    pub phase: Phase,
    pub why: String,
    /// How many sections it has reached.
    pub visited: usize,
    /// Index of the latest one among the parts of the route, and the section.
    pub current: usize,
    pub section: usize,
    /// The section where it goes next.
    pub next: usize,
    /// How many parts of the route are still in front of it.
    pub ahead: usize,
    /// It has reached the last one.
    pub arrived: bool,
}

/// What setting a route would involve.
pub(super) struct Check {
    blind: Vec<bool>,
    pub(super) target_occupied: bool,
    /// Doubts the user has to confirm.
    pub doubts: Vec<String>,
}

impl Controller {
    // ------------------------------------------------------------ occupancy

    pub(super) fn note_sensor(&mut self, now: Instant, sensor: u16, occupied: bool) {
        // survives a lost connection, unlike `state`
        let was = self.occupied_before.insert(sensor, occupied);
        if was == Some(true) && !occupied {
            self.cleared.insert(sensor, now);
        }
    }

    /// Without track power detectors report every section as free.
    pub(super) fn detection_valid(&self, now: Instant) -> bool {
        self.state.power != Some(false) && now >= self.distrust_until
    }

    /// Why the section can not be considered free; None = it is free.
    pub(super) fn not_free(&self, now: Instant, sensor: u16) -> Option<&'static str> {
        let settled = |t: &Instant| now.saturating_duration_since(*t) >= SETTLE;
        if !self.detection_valid(now) {
            return Some(pick(
                "can not be checked, because the tracks have no power (or have just got it)",
                "nejde ověřit, protože koleje nemají (nebo teprve dostaly) napájení", "kann nicht geprüft werden, weil die Gleise keine Spannung haben (oder sie gerade erst bekommen haben)",
            ));
        }
        match self.state.sensors.get(&sensor).and_then(|s| s.occupied) {
            None => Some(self.why_unknown()),
            Some(true) => Some(pick("is not free", "není volný", "ist nicht frei")),
            Some(false) if !self.cleared.get(&sensor).is_none_or(settled) => Some(pick(
                "is just being released, try again in a few seconds",
                "se teprve uvolňuje, zkuste to za pár sekund",
                "wird gerade freigegeben, versuchen Sie es in einigen Sekunden erneut",
            )),
            Some(false) => None,
        }
    }

    pub(super) fn sensor(&self, section: usize) -> Option<u16> {
        self.plan.sections.get(section).and_then(|u| u.sensor)
    }

    pub(super) fn occupied(&self, section: usize) -> bool {
        self.sensor(section)
            .and_then(|s| self.state.sensors.get(&s))
            .is_some_and(|s| s.occupied == Some(true))
    }

    // ------------------------------------------------------------ names

    pub(super) fn section_name(&self, section: usize) -> String {
        self.plan.section_name(section)
    }

    fn route_name(&self, r: &Route) -> String {
        let (from, to) = (
            &self.plan.signals[r.signal].name,
            self.section_name(r.target),
        );
        match r.shunting {
            true => tr!(
                "shunting route {from} → {to}",
                "posunová cesta {from} → {to}",
                "Rangierstraße {from} → {to}"
            ),
            false => tr!(
                "route {from} → {to}",
                "cesta {from} → {to}",
                "Fahrstraße {from} → {to}"
            ),
        }
    }

    fn switch_name(&self, address: u16) -> String {
        let v = self.plan.switches.iter().find(|v| v.address == address);
        match v.map(|v| v.name.as_str()) {
            None | Some("") => tr!("switch {address}", "výhybka {address}", "Weiche {address}"),
            Some(n) => n.into(),
        }
    }

    // ------------------------------------------------------------ setting

    /// Rebuilds the routes after the drawing has changed.
    pub(super) fn rebuild_tracks(&mut self) {
        self.tracks = Tracks::new(&self.plan);
        for p in self.tracks.problems.clone().into_iter().take(5) {
            self.notify(tr!(
                "Plan, train routes: {p}",
                "Plán, jízdní cesty: {p}",
                "Gleisplan, Fahrstraßen: {p}"
            ));
        }
    }

    /// Lists all routes of the plan for the panel.
    pub fn routes_json(&self) -> String {
        serde_json::to_string(&self.tracks.routes).expect("routes are plain data")
    }

    pub(super) fn set_route(
        &mut self,
        now: Instant,
        signal: usize,
        section: usize,
        shunting: bool,
        force: bool,
    ) -> Result<(), String> {
        let section = self.tracks.section(section).ok_or(pick(
            "this section is not in the plan",
            "tenhle úsek není v plánu",
            "dieser Abschnitt ist nicht im Gleisplan",
        ))?;
        let mut refused: Option<String> = None;
        let mut doubtful: Option<(usize, Check)> = None;
        for r in self.tracks.find(signal, section, shunting)? {
            match self.check(now, &self.tracks.routes[r], None) {
                Ok(c) if c.doubts.is_empty() => {
                    self.lock(now, r, c, None);
                    return Ok(());
                }
                Ok(c) => drop(doubtful.get_or_insert((r, c))),
                Err(e) => drop(refused.get_or_insert(e)),
            }
        }
        match doubtful {
            Some((r, c)) if force => {
                self.lock(now, r, c, None);
                Ok(())
            }
            Some((_, c)) => Err(format!("CONFIRM: {}", c.doubts.join("; "))),
            None => Err(refused.unwrap_or_default()),
        }
    }

    /// Err = the route can not be set now, not even by force. `train` = the
    /// automatic train that asks for the route.
    pub(super) fn check(
        &self,
        now: Instant,
        r: &Route,
        train: Option<u16>,
    ) -> Result<Check, String> {
        let mut c = Check {
            blind: vec![],
            target_occupied: false,
            doubts: vec![],
        };
        let taken = |section: usize| {
            let mut all = self.locks.iter();
            all.find(|l| l.holds_section(section) || l.guards(section))
        };
        let by = |l: &Lock| match l.train {
            Some(a) if l.train == train => {
                tr!(
                    "the end of train {} still reaches there",
                    "ještě tam zasahuje konec vlaku {}",
                    "das Ende des Zuges {} reicht noch hinein",
                    self.train_name(a)
                )
            }
            Some(a) => tr!(
                "{} is passing here",
                "tudy jede {}",
                "hier fährt gerade {}",
                self.train_name(a)
            ),
            None => tr!(
                "{} leads here",
                "tudy vede {}",
                "hier führt {}",
                self.route_name(&l.route)
            ),
        };
        if let Some(a) = self.owned_by_other(r.start, train) {
            return Err(tr!(
                "{}: {} runs automatically",
                "{}: {} jezdí automaticky",
                "{}: {} fährt automatisch",
                self.section_name(r.start),
                self.train_name(a)
            ));
        }
        for (i, p) in r.parts.iter().enumerate() {
            let sensor = self.sensor(p.section);
            let mut blind = sensor.is_none();
            let name = self.section_name(p.section);
            if i == 0 && r.approach {
                // the train that waits here came by a route ending at this signal
                if let Some(l) = taken(p.section)
                    .filter(|l| l.route.end_signal != Some(r.signal) || l.route.target != p.section)
                {
                    return Err(format!("{name}: {}", by(l)));
                }
                c.blind.push(blind);
                continue;
            }
            for &s in std::iter::once(&p.section).chain(&p.crossings) {
                if let Some(l) = taken(s) {
                    return Err(format!("{}: {}", self.section_name(s), by(l)));
                }
                if let Some(a) = self.owned_by_other(s, train) {
                    let name = self.section_name(s);
                    return Err(tr!(
                        "{name}: {} is there",
                        "{name}: je tam {}",
                        "{name}: Dort ist {}",
                        self.train_name(a)
                    ));
                }
            }
            for &s in &p.crossings {
                if let Some(why) = self.sensor(s).and_then(|x| self.not_free(now, x)) {
                    return Err(format!("{} {why}", self.section_name(s)));
                }
            }
            if let Some(s) = sensor {
                let wall = self.wall_at(now);
                let flickers = self.state.sensors.get(&s).is_some_and(|x| x.flickers(wall));
                if flickers {
                    blind = true;
                    c.doubts.push(tr!(
                        "{name}: the sensor flickers, so nobody can tell whether it is free. Look at \
                         the tracks", "{name}: snímač kmitá, takže nejde poznat, jestli je volno. Podívejte se na koleje", "{name}: Der Melder flackert, deshalb ist nicht bekannt, ob der Abschnitt frei ist. Sehen Sie auf der Anlage nach"
                    ));
                } else if let Some(why) = self.not_free(now, s) {
                    if i + 1 < r.parts.len() || !self.occupied(p.section) {
                        return Err(format!("{name} {why}"));
                    }
                    c.target_occupied = true;
                    c.doubts.push(tr!(
                        "{name} is occupied. The route will be set, but the signal will stay at stop", "{name} je obsazený. Cesta se postaví, ale návěstidlo zůstane na stůj", "{name} ist besetzt. Die Fahrstraße wird eingestellt, das Signal bleibt aber auf Halt"
                    ));
                }
            }
            c.blind.push(blind);
        }
        for &(address, position) in r.parts.iter().flat_map(|p| &p.switches) {
            for l in &self.locks {
                if l.holds_switch(address).is_some_and(|p| p != position) {
                    return Err(tr!(
                        "{} is locked, {} leads over it",
                        "{} je zamčená, vede přes ni {}",
                        "{} ist verschlossen, {} führt darüber",
                        self.switch_name(address),
                        self.route_name(&l.route)
                    ));
                }
            }
            if self.state.switches.get(&address) != Some(&position) {
                // a train waits in front of the switches of its own section
                let own = train.map(|_| r.start);
                if let Some(b) = self.under_train(now, address, own) {
                    c.doubts.push(tr!(
                        "{} lies in section {b}, which is not free, and has to be moved",
                        "{} leží v úseku {b}, který není volný, a musí se přestavit",
                        "{} liegt in Abschnitt {b}, der nicht frei ist, und muss gestellt werden",
                        self.switch_name(address)
                    ));
                }
            }
        }
        Ok(c)
    }

    /// Section with a train (or an unknown one) in which the switch lies,
    /// except the given one.
    fn under_train(&self, now: Instant, address: u16, except: Option<usize>) -> Option<u16> {
        let v = self.plan.switches.iter().find(|v| v.address == address)?;
        let mut sections = v.sensors.iter().copied();
        sections.find(|&b| {
            let section = self.plan.section_with(b);
            let owned = section.is_some_and(|s| self.owned_by_other(s, None).is_some());
            section != except && (owned || self.not_free(now, b).is_some())
        })
    }

    /// The route moves a switch of its start section that the train standing there
    /// has already passed. Its end may still be on it.
    pub(super) fn moves_switch_behind(&self, r: &Route) -> bool {
        let start = self.sensor(r.start);
        let beyond = r.parts.iter().skip(r.approach.into());
        beyond.flat_map(|p| &p.switches).any(|(address, position)| {
            let v = self.plan.switches.iter().find(|v| v.address == *address);
            let here = v.is_some_and(|v| start.is_some_and(|s| v.sensors.contains(&s)));
            here && self.state.switches.get(address) != Some(position)
        })
    }

    pub(super) fn lock(&mut self, now: Instant, index: usize, c: Check, train: Option<u16>) -> u16 {
        let route = Arc::new(self.tracks.routes[index].clone());
        self.show_signal(now, route.signal, Aspect::Stop);
        let mut switches: Vec<(u16, bool)> = vec![];
        for s in route.parts.iter().flat_map(|p| &p.switches) {
            // a switch already in position is not moved under a train
            let known = self.state.switches.get(&s.0) == Some(&s.1);
            let stays = known && self.under_train(now, s.0, None).is_some();
            if !stays && !switches.contains(s) {
                switches.push(*s);
            }
        }
        self.set_switches(now, switches);
        let id = self.new_lock_id();
        let shunting = self.plan.signals[route.signal].shunting;
        self.locks.push(Lock {
            id,
            train,
            why: String::new(),
            index,
            route,
            beyond: BTreeSet::new(),
            phase: Phase::Setting,
            parts: c
                .blind
                .into_iter()
                .map(|blind| PartState {
                    blind,
                    ..PartState::default()
                })
                .collect(),
            since: now,
            confirmed: None,
            clear_signal: !c.target_occupied || shunting,
            target_occupied: c.target_occupied,
        });
        id
    }

    /// Nobody else gets there until the train stands at the end of its route.
    pub(super) fn reserve(&mut self, id: u16, beyond: &BTreeSet<usize>) {
        if let Some(l) = self.locks.iter_mut().find(|l| l.id == id) {
            l.beyond.clone_from(beyond);
        }
    }

    pub(super) fn set_switches(&mut self, now: Instant, switches: Vec<(u16, bool)>) {
        for (i, (address, position)) in switches.into_iter().enumerate() {
            self.set_switch(now + SWITCH_GAP * i as u32, address, position);
        }
    }

    fn new_lock_id(&mut self) -> u16 {
        loop {
            self.last_route = self.last_route.wrapping_add(1);
            if !self.locks.iter().any(|l| l.id == self.last_route) {
                return self.last_route;
            }
        }
    }

    /// Locks a route again for an automatic train that has been standing on it
    /// since the program was closed. `current` = the section it has reached,
    /// `released` = those it had left by then.
    ///
    /// Positions of the switches are not known after the start, so all get their
    /// commands, even those under a train. It was the last command they got
    /// before, so they do not move; if one is known to differ, the user has to
    /// deal with the train by hand.
    pub(super) fn relock(
        &mut self,
        now: Instant,
        index: usize,
        train: u16,
        current: usize,
        released: &[bool],
    ) -> Result<u16, String> {
        let route = Arc::new(self.tracks.routes[index].clone());
        let state = |i: usize| PartState {
            visited: i <= current,
            released: i < current && released.get(i) == Some(&true),
            blind: self.sensor(route.parts[i].section).is_none(),
        };
        let mut l = Lock {
            id: 0,
            train: Some(train),
            why: String::new(),
            index,
            phase: Phase::Setting,
            parts: (0..route.parts.len()).map(state).collect(),
            since: now,
            confirmed: None,
            clear_signal: false,
            target_occupied: false,
            route: route.clone(),
            beyond: BTreeSet::new(),
        };
        // sections without a sensor depend on the next ones, so repeat it
        for _ in 0..l.parts.len() {
            self.release_passed(now, &mut l);
        }
        let own: Vec<usize> = l.held().map(|i| route.parts[i].section).collect();
        let mut switches = vec![];
        for i in l.held() {
            let p = &route.parts[i];
            for &s in std::iter::once(&p.section).chain(&p.crossings) {
                let name = self.section_name(s);
                if self.route_over(s).is_some() || self.owned_by_other(s, Some(train)).is_some() {
                    return Err(tr!(
                        "{name} already belongs to another train or route",
                        "{name} už patří jinému vlaku nebo cestě",
                        "{name} gehört bereits zu einem anderen Zug oder einer anderen Fahrstraße"
                    ));
                }
                let why = self.sensor(s).and_then(|x| self.not_free(now, x));
                let ahead = i > current && !l.hides_end(i);
                if let (Some(why), true) = (why, ahead || s != p.section) {
                    return Err(tr!(
                        "on its way {name} {why}",
                        "na jeho cestě {name} {why}",
                        "auf dem Weg: {name} {why}"
                    ));
                }
            }
            for &(address, position) in &p.switches {
                let name = self.switch_name(address);
                let other = |l: &Lock| l.holds_switch(address).is_some_and(|x| x != position);
                if self.locks.iter().any(other) {
                    return Err(tr!(
                        "{name} is locked by another route",
                        "{name} je zamčená jinou cestou",
                        "{name} ist durch eine andere Fahrstraße verschlossen"
                    ));
                }
                let known = self.state.switches.get(&address);
                if known == Some(&position) || switches.contains(&(address, position)) {
                    continue;
                }
                let v = self.plan.switches.iter().find(|v| v.address == address);
                let mut under = v.into_iter().flat_map(|v| &v.sensors).filter(|&&b| {
                    let section = self.plan.section_with(b);
                    !section.is_some_and(|s| own.contains(&s)) && self.not_free(now, b).is_some()
                });
                if known.is_some() && (i <= current || under.next().is_some()) {
                    return Err(tr!(
                        "{name} under the train is set the other way",
                        "{name} pod vlakem je přestavená jinak",
                        "{name} liegt unter dem Zug in der anderen Stellung"
                    ));
                }
                switches.push((address, position));
            }
        }
        self.show_signal(now, route.signal, Aspect::Stop);
        self.set_switches(now, switches);
        l.id = self.new_lock_id();
        let id = l.id;
        self.locks.push(l);
        Ok(id)
    }

    /// Route of a lock, sections already released, the latest one reached.
    pub(super) fn lock_progress(&self, id: u16) -> Option<(&Route, Vec<bool>, Option<usize>)> {
        let l = self.locks.iter().find(|l| l.id == id)?;
        let released = l.parts.iter().map(|p| p.released).collect();
        let reached = (l.first()..l.parts.len()).rev();
        let current = reached.into_iter().find(|&i| l.parts[i].visited);
        Some((&l.route, released, current))
    }

    /// Sections of routes that the end of the train has not left yet, without
    /// the given route.
    pub(super) fn tail(&self, train: u16, except: u16) -> Vec<usize> {
        let own = self.locks.iter();
        own.filter(|l| l.train == Some(train) && l.id != except)
            .flat_map(|l| {
                let passed = l.held().filter(|&i| l.parts[i].visited || i < l.first());
                passed.map(|i| l.route.parts[i].section)
            })
            .collect()
    }

    /// Signals without an address only change on the screen.
    pub(super) fn show_signal(&mut self, now: Instant, signal: usize, aspect: Aspect) {
        let n = &self.plan.signals[signal];
        let aspect = n.closest(aspect);
        let command = n.command(aspect);
        self.asked_aspects.insert(signal, aspect);
        match command {
            Some((address, position)) => self.set_switch(now, address, position),
            None => drop(self.aspects.insert(signal, aspect)),
        }
    }

    fn is_fast(&self, address: u16) -> bool {
        let mut all = self.plan.switches.iter();
        all.any(|v| v.address == address && v.fast)
    }

    /// The aspect for a train going by the route: 40 km/h over a diverging switch and
    /// a warning about the signal at its end.
    pub(super) fn route_aspect(&self, route: &Route) -> Aspect {
        let signals = &self.plan.signals;
        let siding = || self.tracks.is_siding(&self.plan, route.target);
        if route.shunting || signals[route.signal].shunting || siding() {
            return Aspect::Shunting;
        }
        let next = match route.end_signal {
            Some(e) if signals[e].distant => Next::Clear,
            // what the signal really shows, not what it was asked for
            Some(e) if !signals[e].shunting => match self.aspects.get(&e) {
                None | Some(Aspect::Stop | Aspect::Shunting | Aspect::CallOn) => Next::Stop,
                Some(a) => match a.limit() {
                    Limit::None => Next::Clear,
                    Limit::Kmh60 => Next::Medium,
                    Limit::Kmh40 => Next::Slow,
                },
            },
            // the end of the track, or nobody knows what comes next
            _ => Next::Stop,
        };
        // the slowest switch on the route decides
        let diverging = route
            .parts
            .iter()
            .flat_map(|p| &p.switches)
            .filter(|s| !s.1);
        let limits = diverging.map(|s| match self.is_fast(s.0) {
            true => Limit::Kmh60,
            false => Limit::Kmh40,
        });
        Aspect::main(limits.max().unwrap_or(Limit::None), next)
    }

    /// Signals follow the signals behind them. Only those that allow driving now:
    /// one put to stop by hand or by another throttle stays there.
    fn update_aspects(&mut self, now: Instant) {
        let ready = self.locks.iter().filter(|l| l.phase == Phase::Ready);
        let routes: Vec<Arc<Route>> = ready.map(|l| l.route.clone()).collect();
        for route in routes {
            let i = route.signal;
            let shown = self.aspects.get(&i).copied().unwrap_or(Aspect::Stop);
            let asked = self.asked_aspects.get(&i).copied();
            if shown == Aspect::Stop || asked == Some(Aspect::Stop) {
                continue;
            }
            let n = &self.plan.signals[i];
            let aspect = n.closest(self.route_aspect(&route));
            if asked == Some(aspect) {
                continue;
            }
            if asked.and_then(|a| n.command(a)) == n.command(aspect) {
                // the signal can not tell them apart, there is nothing to send
                self.asked_aspects.insert(i, aspect);
                self.aspects.insert(i, aspect);
            } else {
                self.show_signal(now, i, aspect);
            }
        }
    }

    // ------------------------------------------------------------ supervision

    /// Compares every route with what the sensors say. Called on every tick
    /// and after every sensor message, so that nothing slips through.
    pub(super) fn supervise(&mut self, now: Instant) {
        if self.state.power == Some(false) {
            self.distrust_until = now + POWER_SETTLE;
        }
        if self.locks.is_empty() || !self.state.connected {
            return;
        }
        if !self.detection_valid(now) {
            // the switches may not move without power, so the time does not count
            let setting = self.locks.iter_mut().filter(|l| l.phase == Phase::Setting);
            setting.for_each(|l| l.since = now);
            return;
        }
        let mut locks = std::mem::take(&mut self.locks);
        locks.retain_mut(|l| self.advance(now, l));
        self.locks = locks;
        self.update_aspects(now);
    }

    fn part_occupied(&self, l: &Lock, i: usize) -> bool {
        !l.parts[i].blind && self.occupied(l.route.parts[i].section)
    }

    fn part_free(&self, now: Instant, l: &Lock, i: usize) -> bool {
        let sensor = self.sensor(l.route.parts[i].section);
        sensor.is_some_and(|s| self.not_free(now, s).is_none())
    }

    /// Returns false when the route is finished.
    fn advance(&mut self, now: Instant, l: &mut Lock) -> bool {
        let route = l.route.clone();
        let (first, last) = (l.first(), l.parts.len() - 1);
        match l.phase {
            Phase::Broken => return true,
            Phase::Setting => {
                let entered = (first..=last)
                    .filter(|&i| i != last || !l.target_occupied)
                    .filter(|&i| !l.parts[i].visited && !l.hides_end(i))
                    .find(|&i| self.part_occupied(l, i));
                if let Some(i) = entered {
                    let name = self.section_name(route.parts[i].section);
                    self.fail(
                        now,
                        l,
                        &tr!(
                            "{name} became occupied before it was set",
                            "{name} se obsadil, než byla postavená",
                            "{name} wurde besetzt, bevor die Fahrstraße eingestellt war"
                        ),
                    );
                } else if self.switches_confirmed(l) {
                    let since = *l.confirmed.get_or_insert(now);
                    if now.duration_since(since) < SWITCH_MOVE {
                        // the switches are still moving
                    } else if l.parts[first..].iter().any(|p| p.visited) {
                        // the train already stands on it, see `relock`
                        l.phase = Phase::Passing;
                    } else {
                        l.phase = Phase::Ready;
                        if l.clear_signal {
                            let aspect = self.route_aspect(&route);
                            self.show_signal(now, route.signal, aspect);
                        }
                        if l.train.is_none() {
                            self.notify(tr!(
                                "{}: set",
                                "{}: postavena",
                                "{}: eingestellt",
                                self.route_name(&route)
                            ));
                        }
                    }
                } else {
                    l.confirmed = None;
                    if now.duration_since(l.since) > SWITCH_TIMEOUT {
                        self.fail(
                            now,
                            l,
                            pick(
                                "the command station did not confirm the switches",
                                "centrála nepotvrdila přestavení výhybek",
                                "die Zentrale hat die Weichen nicht bestätigt",
                            ),
                        );
                    }
                }
                return true;
            }
            Phase::Releasing(until) => {
                if !(first..=last).any(|i| self.part_occupied(l, i)) {
                    return now < until;
                }
                self.notify(tr!(
                    "{}: a train entered the route while it was being cancelled, it stays locked",
                    "{}: vlak vjel do rušené cesty, zůstává zamčená", "{}: Ein Zug ist während des Auflösens in die Fahrstraße eingefahren, sie bleibt verschlossen",
                    self.route_name(&route)
                ));
                l.phase = Phase::Passing;
            }
            Phase::Ready | Phase::Passing => {}
        }

        let moved = l
            .held()
            .flat_map(|i| &route.parts[i].switches)
            .find(|s| self.state.switches.get(&s.0) != Some(&s.1));
        if let Some(s) = moved {
            let name = self.switch_name(s.0);
            self.fail(
                now,
                l,
                &tr!(
                    "{name} was moved by another throttle",
                    "{name} se přestavila jiným ovladačem",
                    "{name} wurde von einem anderen Fahrregler gestellt"
                ),
            );
            return true;
        }

        for i in first..=last {
            if l.parts[i].visited || !self.part_occupied(l, i) {
                continue;
            }
            let before = (first..i).rev().find(|&j| !l.parts[j].blind);
            if l.hides_end(i) && !before.is_some_and(|j| l.parts[j].visited) {
                continue;
            }
            // a train that already stood on the target tells nothing about ours
            if i == last && l.target_occupied && !before.is_some_and(|j| l.parts[j].visited) {
                continue;
            }
            // an automatic train may slip over one short section unnoticed
            let missed = before.filter(|&j| {
                let earlier = (first..j).rev().find(|&k| !l.parts[k].blind);
                l.train.is_some() && earlier.is_none_or(|k| l.parts[k].visited)
            });
            if let Some(j) = missed.filter(|&j| !l.parts[j].visited) {
                l.parts[j].visited = true;
                let name = self.section_name(route.parts[j].section);
                self.notify(tr!(
                    "{name}: the sensor did not notice the passing train",
                    "{name}: snímač nezachytil projíždějící vlak",
                    "{name}: Der Melder hat den vorbeifahrenden Zug nicht bemerkt"
                ));
            }
            if !before.is_none_or(|j| l.parts[j].visited) {
                let name = self.section_name(route.parts[i].section);
                self.fail(
                    now,
                    l,
                    &tr!(
                        "{name} became occupied out of order",
                        "{name} se obsadil mimo pořadí",
                        "{name} wurde außer der Reihe besetzt"
                    ),
                );
                return true;
            }
            l.parts[i].visited = true;
            if l.phase == Phase::Ready {
                l.phase = Phase::Passing;
                self.show_signal(now, route.signal, Aspect::Stop);
            }
        }

        self.release_passed(now, l);
        let passed = l.parts[last].visited && l.parts[..last].iter().all(|p| p.released);
        !passed || !l.beyond.is_empty()
    }

    /// Releases sections that the whole train has left.
    fn release_passed(&self, now: Instant, l: &mut Lock) {
        let (first, last) = (l.first(), l.parts.len() - 1);
        for i in 0..last {
            let Some(next) = (i + 1..=last).find(|&j| !l.parts[j].blind) else {
                break;
            };
            let left = if l.parts[i].blind {
                // nobody sees the tail here, wait until it leaves the next section too
                l.parts[next].released
            } else {
                let was_here = l.parts[i].visited || i < first;
                was_here && l.parts[next].visited && self.part_free(now, l, i)
            };
            l.parts[i].released |= left;
        }
    }

    fn switches_confirmed(&self, l: &Lock) -> bool {
        l.held()
            .flat_map(|i| &l.route.parts[i].switches)
            .all(|&(address, position)| {
                let command = self.switch_command(address, position, true);
                self.state.switches.get(&address) == Some(&position)
                    && !self.queue.iter().any(|p| p.data == command)
                    && self.awaiting_ack.as_ref().is_none_or(|c| c.1 != command)
            })
    }

    fn fail(&mut self, now: Instant, l: &mut Lock, why: &str) {
        l.phase = Phase::Broken;
        l.why = why.into();
        self.show_signal(now, l.route.signal, Aspect::Stop);
        if l.train.is_some() {
            return;
        }
        self.notify(tr!(
            "Attention, {}: {why}. It stays locked, cancel it by a click on signal {}",
            "Pozor, {}: {why}. Zůstává zamčená, zrušte ji kliknutím na návěstidlo {}", "Achtung, {}: {why}. Die Fahrstraße bleibt verschlossen, lösen Sie sie mit einem Klick auf Signal {} auf",
            self.route_name(&l.route),
            self.plan.signals[l.route.signal].name
        ));
    }

    // ------------------------------------------------------------ cancelling

    pub(super) fn cancel_route(
        &mut self,
        now: Instant,
        id: u16,
        force: bool,
    ) -> Result<(), String> {
        let i = self.locks.iter().position(|l| l.id == id).ok_or(pick(
            "this route is not set any more",
            "tahle cesta už není postavená",
            "diese Fahrstraße ist nicht mehr eingestellt",
        ))?;
        let l = &self.locks[i];
        if let Some(a) = l.train {
            let name = self.train_name(a);
            return Err(tr!(
                "this route was set by the automatic operation, {name} uses it",
                "tuhle cestu postavil automatický provoz, jede po ní {name}",
                "diese Fahrstraße hat der Automatikbetrieb eingestellt, {name} benutzt sie"
            ));
        }
        let route = l.route.clone();
        match l.phase {
            Phase::Releasing(_) => return Ok(()),
            Phase::Ready
                if l.clear_signal
                    && self
                        .sensor(route.start)
                        .is_none_or(|s| self.not_free(now, s).is_some()) =>
            {
                self.locks[i].phase = Phase::Releasing(now + CANCEL_DELAY);
                self.notify(tr!(
                    "{}: will be released in {} s, in case the train is already starting",
                    "{}: uvolní se za {} s, kdyby se vlak už rozjížděl",
                    "{}: wird in {} s aufgelöst, falls der Zug schon anfährt",
                    self.route_name(&route),
                    CANCEL_DELAY.as_secs()
                ));
            }
            Phase::Setting | Phase::Ready => drop(self.locks.remove(i)),
            Phase::Passing | Phase::Broken => {
                let train = l
                    .held()
                    .filter(|&p| p >= l.first() && !l.parts[p].blind)
                    .find(|&p| !self.part_free(now, l, p));
                if let (Some(p), false) = (train, force) {
                    return Err(tr!(
                        "CONFIRM: {} is not free. After the route is cancelled, the switches under the \
                         train can be moved", "CONFIRM: {} není volný. Po zrušení cesty půjdou výhybky pod vlakem přestavit", "CONFIRM: {} ist nicht frei. Nach dem Auflösen der Fahrstraße lassen sich die Weichen unter dem Zug stellen",
                        self.section_name(route.parts[p].section)
                    ));
                }
                self.locks.remove(i);
            }
        }
        self.show_signal(now, route.signal, Aspect::Stop);
        Ok(())
    }

    /// Releases everything at once; signals go to stop.
    pub fn drop_routes(&mut self, now: Instant) {
        for l in std::mem::take(&mut self.locks) {
            self.show_signal(now, l.route.signal, Aspect::Stop);
        }
    }

    // ------------------------------------------------------------ automatic trains

    pub(super) fn route_state(&self, id: u16) -> Option<RouteState> {
        let l = self.locks.iter().find(|l| l.id == id)?;
        let last = l.parts.len() - 1;
        let current = (l.first()..=last).rev().find(|&i| l.parts[i].visited);
        let section = |i: usize| l.route.parts[i].section;
        let next = current.map_or(l.first(), |i| i + 1);
        Some(RouteState {
            phase: l.phase,
            why: l.why.clone(),
            visited: current.map_or(0, |i| i + 1 - l.first()),
            current: current.unwrap_or(l.first()),
            section: section(current.unwrap_or(l.first())),
            next: section(next.min(last)),
            ahead: last + 1 - next,
            arrived: l.parts[last].visited,
        })
    }

    /// The section where the train on the route was seen last, if it has left it and the
    /// next one does not report it. True = it has surely left, it was no bad contact.
    pub(super) fn out_of_sight(&self, now: Instant, id: u16) -> Option<(usize, bool)> {
        let l = self.locks.iter().find(|l| l.id == id)?;
        let mut parts = (l.first()..l.parts.len()).rev();
        let current = parts.find(|&i| l.parts[i].visited);
        let next = current.map_or(l.first(), |i| i + 1);
        if l.parts.get(next)?.blind {
            return None;
        }
        let seen = current.map_or(l.route.start, |i| l.route.parts[i].section);
        let sensor = self.sensor(seen)?;
        // it was there on this route, not only before
        let left = self.cleared.get(&sensor).filter(|t| **t >= l.since)?;
        let gone = now.saturating_duration_since(*left) >= OUT_OF_SIGHT && !self.occupied(seen);
        gone.then(|| (seen, self.not_free(now, sensor).is_none()))
    }

    /// The train has come to the end of its route, although the sensor there is silent.
    pub(super) fn reached_unseen(&mut self, now: Instant, id: u16) {
        let Some(l) = self.locks.iter_mut().find(|l| l.id == id) else {
            return;
        };
        let first = l.first();
        l.parts[first..].iter_mut().for_each(|p| p.visited = true);
        l.phase = Phase::Passing;
        let signal = l.route.signal;
        self.show_signal(now, signal, Aspect::Stop);
    }

    /// Name of the route set over the section.
    pub(super) fn route_over(&self, section: usize) -> Option<String> {
        let l = self.locks.iter().find(|l| l.holds_section(section))?;
        Some(self.route_name(&l.route))
    }

    /// Automatic train whose route leads over the section.
    pub(super) fn route_train(&self, section: usize) -> Option<u16> {
        let l = self.locks.iter().find(|l| l.holds_section(section))?;
        l.train
    }

    /// Failure of a route of the train other than the given one.
    pub(super) fn failed_route(&self, train: u16, except: Option<u16>) -> Option<String> {
        let mut own = self.locks.iter().filter(|l| l.train == Some(train));
        own.find(|l| l.phase == Phase::Broken && Some(l.id) != except)
            .map(|l| l.why.clone())
    }

    /// Releases routes of the train, all or one of them.
    pub(super) fn drop_train_routes(&mut self, now: Instant, train: u16, only: Option<u16>) {
        let mut signals = vec![];
        self.locks.retain(|l| {
            let drop = l.train == Some(train) && only.is_none_or(|id| id == l.id);
            if drop {
                signals.push(l.route.signal);
            }
            !drop
        });
        for s in signals {
            self.show_signal(now, s, Aspect::Stop);
        }
    }

    /// Keeps the routes of a faulty train locked.
    pub(super) fn break_train_routes(&mut self, now: Instant, train: u16) {
        let mut signals = vec![];
        for l in self.locks.iter_mut().filter(|l| l.train == Some(train)) {
            l.phase = Phase::Broken;
            signals.push(l.route.signal);
        }
        for s in signals {
            self.show_signal(now, s, Aspect::Stop);
        }
    }

    // ------------------------------------------------------------ connection

    /// Nobody watched the trains while the connection was down.
    pub(super) fn connection_lost(&mut self) {
        for l in &mut self.locks {
            l.phase = Phase::Broken;
            l.why = tr!(
                "the connection to the command station failed",
                "vypadlo spojení s centrálou",
                "die Verbindung zur Zentrale ist ausgefallen"
            );
        }
    }

    pub(super) fn connection_restored(&mut self, now: Instant) {
        let own = self.locks.iter().filter(|l| l.train.is_none());
        let signals: Vec<usize> = own.map(|l| l.route.signal).collect();
        if signals.is_empty() {
            return;
        }
        for s in signals {
            self.show_signal(now, s, Aspect::Stop);
        }
        self.notify(
            pick("Train routes stayed locked after the connection failed. Check where the trains \
             are and cancel them", "Jízdní cesty zůstaly po výpadku spojení zamčené. Zkontrolujte, kde jsou vlaky, a zrušte je", "Nach dem Verbindungsausfall sind Fahrstraßen verschlossen geblieben. Prüfen Sie, wo die Züge sind, und lösen Sie sie auf"),
        );
    }

    // ------------------------------------------------------------ manual control

    /// The route that keeps the switch locked, for a message to the user.
    pub(super) fn locked_by(&self, address: u16) -> Option<String> {
        self.locks
            .iter()
            .find(|l| l.holds_switch(address).is_some())
            .map(|l| self.route_name(&l.route))
    }

    /// What the signal shows when it is cleared by hand. `wanted` = None is the
    /// aspect that belongs to the route, or "clear" without one.
    pub(super) fn manual_aspect(
        &self,
        signal: usize,
        wanted: Option<Aspect>,
        force: bool,
    ) -> Result<Aspect, String> {
        let n = &self.plan.signals[signal];
        let name = &n.name;
        let own: Vec<&Lock> = self
            .locks
            .iter()
            .filter(|l| l.route.signal == signal)
            .collect();
        if own.is_empty() {
            let aspect = wanted.unwrap_or(Aspect::Clear);
            if n.stop.is_some() && wanted.is_some_and(|a| !n.proceed.contains_key(&a)) {
                let aspect = aspect.name(n.shunting);
                return Err(tr!(
                    "signal {name} has no command for the aspect {aspect}",
                    "návěstidlo {name} nemá povel pro návěst {aspect}",
                    "Signal {name} hat keinen Befehl für den Signalbegriff {aspect}"
                ));
            }
            return match force {
                true => Ok(aspect),
                false => Err(tr!(
                    "CONFIRM: no route is set from signal {name}, nobody watches the switches or \
                     free tracks", "CONFIRM: od návěstidla {name} nevede postavená cesta, výhybky ani volnost nikdo nehlídá", "CONFIRM: Von Signal {name} ist keine Fahrstraße eingestellt, niemand überwacht die Weichen und freie Gleise"
                )),
            };
        }
        let ready = own
            .iter()
            .find(|l| l.phase == Phase::Ready && l.clear_signal);
        match (ready, wanted) {
            (Some(l), None) => Ok(self.route_aspect(&l.route)),
            (Some(_), Some(_)) => Err(tr!(
                "the aspect of signal {name} is given by the route that is set",
                "návěst na návěstidle {name} určuje postavená cesta", "den Begriff von Signal {name} bestimmt die eingestellte Fahrstraße"
            )),
            (None, _) => Err(tr!(
                "the route from signal {name} does not allow a ride now, cancel it first",
                "cesta od návěstidla {name} teď jízdu nedovoluje, nejdřív ji zrušte", "die Fahrstraße von Signal {name} erlaubt jetzt keine Fahrt, lösen Sie sie zuerst auf"
            )),
        }
    }

    #[cfg(test)]
    pub(super) fn locks_from(&self, signal: usize) -> Vec<u16> {
        let own = self.locks.iter().filter(|l| l.route.signal == signal);
        own.map(|l| l.id).collect()
    }

    pub fn has_routes(&self) -> bool {
        !self.locks.is_empty()
    }

    pub(super) fn locks_json(&self) -> String {
        json_list(self.locks.iter().map(|l| {
            let phase = match l.phase {
                Phase::Setting => "setting",
                Phase::Ready => "ready",
                Phase::Passing => "passing",
                Phase::Releasing(_) => "releasing",
                Phase::Broken => "broken",
            };
            let released = json_list(l.parts.iter().map(|p| p.released.to_string()));
            format!(
                "{{\"id\":{},\"route\":{},\"train\":{},\"phase\":\"{phase}\",\"released\":[{released}]}}",
                l.id,
                l.index,
                l.train.map_or("null".into(), |a| a.to_string())
            )
        }))
    }
}
