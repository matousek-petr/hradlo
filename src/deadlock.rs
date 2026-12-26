//! Keeps automatic trains from blocking each other for good.
//!
//! The guard remembers a witness: a checked order of moves that brings the
//! trains home. A move is allowed only if a witness exists after it as well.
//! Following the witness is always allowed, so traffic never gets stuck, even
//! when a new search gives up.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::trips::{Move, Trip};

/// How many states to search before giving up.
const LIMIT: usize = 20_000;
const CACHE: usize = 1000;

/// A train for the purpose of the check: it stands in a node of its trip.
#[derive(Clone)]
pub struct Unit {
    pub id: u16,
    pub trip: Arc<Trip>,
    pub node: usize,
    /// A train that has finished does not leave home any more.
    pub may_leave: bool,
    /// A train sent somewhere by the user leaves this node only if it can get
    /// all the way. Until then the others must not count on it.
    pub waits_at: Option<usize>,
}

/// Train, its node, index of the move.
type Step = (u16, usize, usize);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Witness {
    /// Trains that get home.
    home: Vec<u16>,
    steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
enum Search {
    Found(Vec<Step>),
    Impossible,
    /// Too many possibilities.
    Unknown,
}

/// Address, node, may leave, has to get home.
type Situation = (Vec<(u16, usize, bool, bool)>, Vec<usize>);

#[derive(Default)]
pub struct Guard {
    /// For the trains switched on now, and as if all trains were switched on.
    witness: [Witness; 2],
    cache: HashMap<Situation, Search>,
}

#[cfg(test)]
impl Witness {
    /// The train gets where it has to.
    fn includes(&self, id: u16) -> bool {
        self.home.contains(&id)
    }
}

impl Unit {
    fn stays(&self, node: usize, goals: &[u16]) -> bool {
        self.waits_at == Some(node) && !goals.contains(&self.id)
    }

    fn moves(&self, node: usize) -> &[Move] {
        if node > 0 || self.may_leave {
            &self.trip.nodes[node].moves
        } else {
            &[]
        }
    }
}

impl Guard {
    /// Checks a move of train `who`. Returns the new witness when no train
    /// loses its way home by it.
    ///
    /// Trains that can not get home even now, for example because somebody
    /// parked on their track, do not count; otherwise they would stop the rest.
    pub fn check(
        &mut self,
        mode: usize,
        units: &[Unit],
        obstacles: &BTreeSet<usize>,
        who: u16,
        index: usize,
    ) -> Option<Witness> {
        let mover = units.iter().find(|u| u.id == who)?;
        let step = (who, mover.node, index);
        let to = mover.moves(mover.node).get(index)?.to;
        let mut after = units.to_vec();
        after
            .iter_mut()
            .filter(|u| u.id == who)
            .for_each(|u| u.node = to);

        let (home, steps) = self.known(mode, units, obstacles);
        let all = units.iter().map(|u| u.id).collect();
        if let Some(w) = self.continues(&after, obstacles, all, &steps, step) {
            return Some(w);
        }
        // not everybody gets home; whoever does now must be able to do so later too
        let unknown = self.renew_witness(mode, units, obstacles, home, steps);
        let Witness { home, steps } = self.witness[mode].clone();
        // it might block itself, nobody knows
        if unknown.contains(&who) || home.len() == units.len() || mover.stays(mover.node, &home) {
            return None;
        }
        self.continues(&after, obstacles, home, &steps, step)
    }

    /// The witness as far as it still holds: trains that get home by its steps.
    fn known(
        &self,
        mode: usize,
        units: &[Unit],
        obstacles: &BTreeSet<usize>,
    ) -> (Vec<u16>, Vec<Step>) {
        let ids = |f: &dyn Fn(&&Unit) -> bool| -> Vec<u16> {
            units.iter().filter(f).map(|u| u.id).collect()
        };
        let known = &self.witness[mode];
        let home = ids(&|u| u.node == 0 || known.home.contains(&u.id));
        if passes(units, obstacles, &home, &known.steps) {
            return (home, known.steps.clone());
        }
        (ids(&|u| u.node == 0), vec![])
    }

    /// Adds everybody else who can get home now to the known part of the witness.
    /// Returns the trains of which nobody knows.
    ///
    /// First of all come those that the others have already counted on: a train just
    /// leaving must not take the destination of one that is on its way.
    fn renew_witness(
        &mut self,
        mode: usize,
        units: &[Unit],
        obstacles: &BTreeSet<usize>,
        mut home: Vec<u16>,
        mut steps: Vec<Step>,
    ) -> Vec<u16> {
        let promised = self.witness[mode].home.clone();
        let mut order: Vec<u16> = units.iter().map(|u| u.id).collect();
        order.sort_by_key(|id| !promised.contains(id));
        let mut unknown = vec![];
        for id in order {
            if home.contains(&id) {
                continue;
            }
            let mut goals = home.clone();
            goals.push(id);
            match self.search(units, obstacles, &goals) {
                Search::Found(s) => (home, steps) = (goals, s),
                Search::Unknown => unknown.push(id),
                Search::Impossible => {}
            }
        }
        self.witness[mode] = Witness { home, steps };
        unknown
    }

    /// Does the move of train `who` lead by the shortest known way to the moment when
    /// all trains are at home? Then nobody waits for ever, because no train takes
    /// the way of the others again and again. If it does not, returns the first of
    /// the trains `late` that gets home by the witness and would have to wait on.
    pub fn delays(
        &mut self,
        units: &[Unit],
        obstacles: &BTreeSet<usize>,
        late: &[u16],
        who: u16,
        index: usize,
    ) -> Option<u16> {
        let (home, steps) = self.known(0, units, obstacles);
        self.renew_witness(0, units, obstacles, home, steps);
        let Witness { home, steps } = &self.witness[0];
        let first = *late.iter().find(|id| home.contains(id))?;
        let mut rest = steps.clone();
        let mut after = units.to_vec();
        let mover = after.iter_mut().find(|u| u.id == who)?;
        let next = steps.iter().position(|s| s.0 == who);
        let Some(i) = next.filter(|&i| steps[i] == (who, mover.node, index)) else {
            return Some(first);
        };
        rest.remove(i);
        mover.node = mover.moves(mover.node)[index].to;
        (!passes(&after, obstacles, home, &rest)).then_some(first)
    }

    /// May a train that has just finished stay on its home track? Not if the
    /// others could get home only after it leaves.
    pub fn may_rest(&mut self, units: &[Unit], obstacles: &BTreeSet<usize>, who: u16) -> bool {
        let all: Vec<u16> = units.iter().map(|u| u.id).collect();
        let mut reachable = |leaves: bool, goals: &[u16]| {
            let mut units = units.to_vec();
            units
                .iter_mut()
                .filter(|u| u.id == who)
                .for_each(|u| u.may_leave = leaves);
            self.search(&units, obstacles, goals)
        };
        let mut helps = |goals: &[u16]| {
            !matches!(reachable(false, goals), Search::Found(_))
                && reachable(true, goals) != Search::Impossible
        };
        // one hopeless train must not hide that another one can be helped
        !helps(&all) && !all.iter().any(|&id| helps(&[id]))
    }

    /// May a train stay in the node for good? Not if somebody who can get home
    /// now could not after that.
    pub fn may_stay(
        &mut self,
        units: &[Unit],
        obstacles: &BTreeSet<usize>,
        who: u16,
        node: usize,
    ) -> bool {
        let mut units = units.to_vec();
        for u in units.iter_mut().filter(|u| u.id == who) {
            (u.node, u.waits_at) = (node, Some(node));
        }
        let home = self.witness[0].home.iter().copied();
        let goals: Vec<u16> = home
            .filter(|&id| id != who && units.iter().any(|u| u.id == id))
            .collect();
        // `waits_at` is not a part of the key of the cache
        let found = search(&units, obstacles, &goals, LIMIT);
        matches!(found, Search::Found(_))
    }

    /// Accepts a checked move.
    pub fn accept(&mut self, witness: [Witness; 2]) {
        self.witness = witness;
    }

    pub fn witness(&self) -> &[Witness; 2] {
        &self.witness
    }

    /// Goes on with a witness stored earlier; `present` = trains that are back.
    /// It is verified before use, like any other.
    pub fn resume(&mut self, mut witness: [Witness; 2], present: &[u16]) {
        for w in &mut witness {
            w.home.retain(|id| present.contains(id));
            w.steps.retain(|s| present.contains(&s.0));
        }
        self.witness = witness;
    }

    /// An accepted move did not take place after all.
    pub fn undo(&mut self, step: Step) {
        self.witness
            .iter_mut()
            .for_each(|w| w.steps.insert(0, step));
    }

    fn continues(
        &mut self,
        after: &[Unit],
        obstacles: &BTreeSet<usize>,
        home: Vec<u16>,
        steps: &[Step],
        done: Step,
    ) -> Option<Witness> {
        let mut steps = steps.to_vec();
        if let Some(i) = steps.iter().position(|s| s.0 == done.0) {
            if steps[i] == done {
                steps.remove(i);
            }
        }
        if passes(after, obstacles, &home, &steps) {
            return Some(Witness { home, steps });
        }
        match self.search(after, obstacles, &home) {
            Search::Found(steps) => Some(Witness { home, steps }),
            _ => None,
        }
    }

    fn search(&mut self, units: &[Unit], obstacles: &BTreeSet<usize>, goals: &[u16]) -> Search {
        let state = units
            .iter()
            .map(|u| (u.id, u.node, u.may_leave, goals.contains(&u.id)))
            .collect();
        let key = (state, obstacles.iter().copied().collect());
        if let Some(s) = self.cache.get(&key) {
            return s.clone();
        }
        if self.cache.len() >= CACHE {
            self.cache.clear();
        }
        let s = search(units, obstacles, goals, LIMIT);
        self.cache.insert(key, s.clone());
        s
    }

    /// The train has got another trip, nothing found for the old one is valid.
    pub fn renew(&mut self, id: u16) {
        self.cache.clear();
        for w in &mut self.witness {
            w.home.retain(|&x| x != id);
            w.steps.retain(|s| s.0 != id);
        }
    }

    /// Timetables have changed, results for the old ones are not valid.
    pub fn reset(&mut self) {
        *self = Guard::default();
    }
}

/// Can the steps really be made, and are all goal trains home after them?
fn passes(units: &[Unit], obstacles: &BTreeSet<usize>, goals: &[u16], steps: &[Step]) -> bool {
    let mut at: Vec<usize> = units.iter().map(|u| u.node).collect();
    for &(id, node, index) in steps {
        let Some(i) = units.iter().position(|u| u.id == id) else {
            return false;
        };
        let Some(m) = units[i].moves(node).get(index) else {
            return false;
        };
        let blocked = |j: usize| m.sections.contains(&units[j].trip.nodes[at[j]].section);
        if at[i] != node
            || units[i].stays(node, goals)
            || !m.sections.is_disjoint(obstacles)
            || (0..units.len()).any(|j| j != i && blocked(j))
        {
            return false;
        }
        at[i] = m.to;
    }
    let home = |id: &u16| units.iter().zip(&at).any(|(u, n)| u.id == *id && *n == 0);
    goals.iter().all(home)
}

struct State {
    nodes: Box<[usize]>,
    occupied: u128,
    /// Previous state, train, move.
    from: Option<(usize, usize, usize)>,
}

/// Looks for moves after which all goal trains are home, the most promising
/// states first.
fn search(units: &[Unit], obstacles: &BTreeSet<usize>, goals: &[u16], limit: usize) -> Search {
    // only places where trains wait matter; every one gets a bit
    let places: BTreeSet<usize> = units
        .iter()
        .flat_map(|u| u.trip.nodes.iter().map(|n| n.section))
        .collect();
    let places: Vec<usize> = places.into_iter().collect();
    if places.len() > 128 {
        return Search::Unknown;
    }
    let bit = |s: usize| places.binary_search(&s).map_or(0, |i| 1u128 << i);
    // train -> node -> (blocking places, move)
    let moves: Vec<Vec<Vec<(u128, usize)>>> = units
        .iter()
        .map(|u| {
            let node = |n: usize| {
                let all = u.moves(n).iter().enumerate();
                all.filter(|_| !u.stays(n, goals))
                    .filter(|(_, m)| m.sections.is_disjoint(obstacles))
                    .map(|(i, m)| (m.sections.iter().fold(0, |x, &s| x | bit(s)), i))
                    .collect()
            };
            (0..u.trip.nodes.len()).map(node).collect()
        })
        .collect();
    // logarithm: a train may leave home and go round when it clears the way
    let weight = |i: usize, n: usize| -> i64 {
        let goal = goals.contains(&units[i].id);
        let distance = (1.0 + units[i].trip.nodes[n].distance as f64).ln();
        (distance * if goal { 2e6 } else { 1e6 }) as i64
    };
    let start: Box<[usize]> = units.iter().map(|u| u.node).collect();
    let occupied = units
        .iter()
        .fold(0, |x, u| x | bit(u.trip.nodes[u.node].section));
    let mut seen: HashSet<Box<[usize]>> = HashSet::from([start.clone()]);
    let mut states = vec![State {
        nodes: start,
        occupied,
        from: None,
    }];
    // newer states first among equal ones
    let mut open = BinaryHeap::from([(Reverse(0i64), 0usize)]);
    while let Some((Reverse(cost), s)) = open.pop() {
        let nodes = states[s].nodes.clone();
        if (0..units.len()).all(|i| nodes[i] == 0 || !goals.contains(&units[i].id)) {
            let mut steps = vec![];
            let mut at = s;
            while let Some((previous, i, index)) = states[at].from {
                steps.push((units[i].id, states[previous].nodes[i], index));
                at = previous;
            }
            steps.reverse();
            return Search::Found(steps);
        }
        if states.len() >= limit {
            return Search::Unknown;
        }
        for (i, &n) in nodes.iter().enumerate() {
            let trip = &units[i].trip;
            let others = states[s].occupied & !bit(trip.nodes[n].section);
            for &(mask, index) in &moves[i][n] {
                if mask & others != 0 {
                    continue;
                }
                let to = trip.nodes[n].moves[index].to;
                let mut next = nodes.clone();
                next[i] = to;
                if !seen.insert(next.clone()) {
                    continue;
                }
                states.push(State {
                    nodes: next,
                    occupied: others | bit(trip.nodes[to].section),
                    from: Some((s, i, index)),
                });
                let cost = cost + weight(i, to) - weight(i, n);
                open.push((Reverse(cost), states.len() - 1));
            }
        }
    }
    Search::Impossible
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trips::Node;

    /// Trip over the given sections and back home, one move for each step.
    fn trip(places: &[usize], ways: &[&[usize]]) -> Arc<Trip> {
        let n = places.len();
        let node = |i: usize| Node {
            stop: i,
            standing: true,
            section: places[i],
            signal: None,
            forward: true,
            moves: vec![Move {
                route: 0,
                forward: true,
                to: (i + 1) % n,
                sections: ways[i].iter().copied().collect(),
                beyond: BTreeSet::new(),
            }],
            distance: (n - i) % n,
        };
        Arc::new(Trip {
            nodes: (0..n).map(node).collect(),
        })
    }

    fn unit(id: u16, trip: &Arc<Trip>, node: usize) -> Unit {
        Unit {
            id,
            trip: trip.clone(),
            node,
            may_leave: true,
            waits_at: None,
        }
    }

    /// Two trains from opposite ends of a single line with a loop of two tracks.
    fn single_line() -> (Arc<Trip>, Arc<Trip>) {
        // homes 1 and 2, line 10 and 20, loop tracks 5 and 6
        let a = trip(&[1, 5, 2, 5], &[&[10, 5], &[20, 2], &[20, 5], &[10, 1]]);
        let b = trip(&[2, 5, 1, 5], &[&[20, 5], &[10, 1], &[10, 5], &[20, 2]]);
        (a, b)
    }

    #[test]
    fn head_on_trains_do_not_enter_the_line() {
        let (a, b) = single_line();
        let none = BTreeSet::new();
        // both want the home of the other, which is taken for good
        let units = [unit(1, &a, 0), unit(2, &b, 0)];
        assert!(Guard::default().check(0, &units, &none, 1, 0).is_none());
        // with the other one gone the way is free
        assert!(Guard::default()
            .check(0, &units[..1], &none, 1, 0)
            .is_some());
        // an obstacle at the far end
        let wall = BTreeSet::from([2]);
        assert!(Guard::default()
            .check(0, &units[..1], &wall, 1, 0)
            .is_none());
    }

    #[test]
    fn trains_give_way_to_each_other() {
        // each goes to the common track 5 and back
        let a = trip(&[1, 5], &[&[5], &[1]]);
        let b = trip(&[2, 5], &[&[5], &[2]]);
        let none = BTreeSet::new();
        let mut g = Guard::default();
        let units = [unit(1, &a, 0), unit(2, &b, 0)];
        let w = g.check(0, &units, &none, 1, 0).unwrap();
        assert_eq!(w.steps, [(1, 1, 0)]);
        g.accept([w.clone(), w]);
        // on the way home the witness is enough
        let units = [unit(1, &a, 1), unit(2, &b, 0)];
        let searches = g.cache.len();
        assert!(g.check(0, &units, &none, 1, 0).is_some());
        assert_eq!(g.cache.len(), searches);
    }

    #[test]
    fn hopeless_train_does_not_stop_the_others() {
        let a = trip(&[1, 5], &[&[5], &[1]]);
        let b = trip(&[2, 6], &[&[6], &[2]]);
        // somebody has parked on track 2, train 2 can not get home
        let parked = BTreeSet::from([2]);
        let units = [unit(1, &a, 0), unit(2, &b, 1)];
        assert!(Guard::default().check(0, &units, &parked, 1, 0).is_some());
        // but it does not leave its home if it could not return
        let units = [unit(1, &a, 0)];
        let closed = BTreeSet::from([1]);
        assert!(Guard::default().check(0, &units, &closed, 1, 0).is_none());
    }

    #[test]
    fn finished_train_makes_way() {
        // 1 lives on the track through which 2 has to pass
        let a = trip(&[5, 1], &[&[1], &[5]]);
        let b = trip(&[2, 9], &[&[5, 9], &[5, 2]]);
        let none = BTreeSet::new();
        let mut g = Guard::default();
        assert!(!g.may_rest(&[unit(1, &a, 0), unit(2, &b, 1)], &none, 1));
        assert!(g.may_rest(&[unit(1, &a, 0), unit(2, &b, 0)], &none, 1));
        // it can not help when its own way is closed
        let closed = BTreeSet::from([1]);
        assert!(g.may_rest(&[unit(1, &a, 0), unit(2, &b, 1)], &closed, 1));
        // a hopeless train does not matter
        let c = trip(&[3, 4], &[&[4], &[3]]);
        let units = [unit(1, &a, 0), unit(2, &b, 1), unit(3, &c, 1)];
        assert!(!g.may_rest(&units, &BTreeSet::from([3]), 1));
    }

    #[test]
    fn nobody_counts_on_a_train_that_waits() {
        // 1 stands on track 5, which 2 needs, and wants over 6 to track 9
        let a = trip(&[9, 5, 6], &[&[5], &[6], &[9]]);
        let b = trip(&[2, 5], &[&[5], &[2]]);
        let none = BTreeSet::new();
        let mut first = unit(1, &a, 1);
        first.waits_at = Some(1);
        let units = [first.clone(), unit(2, &b, 0)];
        let mut g = Guard::default();
        // it can go, so the other one waits for it
        let w = g.check(0, &units, &none, 1, 0).unwrap();
        assert!(w.includes(1) && w.includes(2));
        g.accept([w.clone(), w]);
        // the user would like to leave it there; 2 is at home and does not mind
        assert!(g.may_stay(&units, &none, 1, 1));
        let away = [first.clone(), unit(2, &trip(&[2, 6], &[&[6], &[5, 2]]), 1)];
        assert!(!g.may_stay(&away, &none, 1, 1));
        // its track is taken for good: it does not even start
        let taken = BTreeSet::from([9]);
        assert!(g.check(0, &units, &taken, 1, 0).is_none());
        // and nobody goes where it would have to make way
        let c = trip(&[3, 7], &[&[7], &[5, 3]]);
        let units = [first, unit(3, &c, 0)];
        assert!(g.check(0, &units, &none, 3, 0).is_some());
        assert!(g.check(0, &units, &taken, 3, 0).is_none());
    }

    #[test]
    fn nobody_takes_the_destination_of_a_train_on_its_way() {
        // 1 and 2 have been sent to the same track 9, 2 is on its way there
        let a = trip(&[9, 3], &[&[3], &[9]]);
        let b = trip(&[9, 6], &[&[6], &[7, 9]]);
        // 3 stands on the way of 2, but it can go away and come back
        let c = trip(&[7, 8], &[&[8], &[7]]);
        let mut first = unit(1, &a, 1);
        first.waits_at = Some(1);
        let units = [first, unit(2, &b, 1), unit(3, &c, 0)];
        let none = BTreeSet::new();
        let mut g = Guard::default();
        let on_its_way = Witness {
            home: vec![2],
            steps: vec![(2, 1, 0)],
        };
        g.accept([on_its_way.clone(), on_its_way]);
        assert!(g.check(0, &units, &none, 1, 0).is_none());
        assert!(g.check(0, &units, &none, 3, 0).is_some());
    }

    #[test]
    fn all_go_in_the_known_order_when_somebody_waits_too_long() {
        // 1 needs tracks 5 and 6 at once, 2 and 3 go there and back all the time
        let a = trip(&[9, 1], &[&[1], &[5, 6, 9]]);
        let b = trip(&[2, 5], &[&[5], &[2]]);
        let c = trip(&[3, 6], &[&[6], &[3]]);
        let none = BTreeSet::new();
        let at = |b_at, c_at| [unit(1, &a, 1), unit(2, &b, b_at), unit(3, &c, c_at)];
        let mut g = Guard::default();
        // 2 may go home, but it may not leave it again before 1 has gone
        assert_eq!(g.delays(&at(1, 0), &none, &[1], 2, 0), None);
        assert_eq!(g.delays(&at(0, 0), &none, &[1], 2, 0), Some(1));
        assert_eq!(g.delays(&at(0, 1), &none, &[1], 2, 0), Some(1));
        assert_eq!(g.delays(&at(0, 0), &none, &[1], 1, 0), None);
        // nothing helps when its destination is taken for good
        let taken = BTreeSet::from([9]);
        let mut g = Guard::default();
        assert_eq!(g.delays(&at(0, 0), &taken, &[1], 2, 0), None);
    }

    #[test]
    fn switched_off_train_stays() {
        let a = trip(&[1, 5], &[&[5], &[1]]);
        let mut u = unit(1, &a, 0);
        u.may_leave = false;
        assert!(Guard::default()
            .check(0, &[u], &BTreeSet::new(), 1, 0)
            .is_none());
    }

    #[test]
    fn search_gives_up_in_time() {
        let a = trip(&[1, 5], &[&[5], &[1]]);
        let units = [unit(1, &a, 1)];
        assert_eq!(search(&units, &BTreeSet::new(), &[1], 1), Search::Unknown);
        assert_eq!(
            search(&units, &BTreeSet::from([1]), &[1], 100),
            Search::Impossible
        );
    }
}
