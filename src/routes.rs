//! Train routes derived from the drawn track plan.
//!
//! The drawing is turned into a graph: lines are edges, places where they meet
//! are nodes, and a switch symbol says how its three tracks connect. A route
//! starts at a signal and runs to the next signal for the same direction or to
//! the end of the track. Nothing here depends on one particular layout.

use crate::tr;
use std::collections::BTreeSet;

use serde::Serialize;

use crate::plan::{Plan, SwitchSymbol};

pub type Point = [f64; 2];
/// Edge and whether it is travelled from `from` to `to`.
pub type Step = (usize, bool);

/// Two points closer than this are the same point.
const SAME: f64 = 1.5;
/// A loose track end closer than this to another track is connected to it.
const SNAP: f64 = 6.0;
/// How far a switch or signal symbol may lie from its track.
const REACH: f64 = 12.0;
/// Limits that keep a nonsensical plan from blocking the program.
const MAX_EDGES: usize = 3000;
const MAX_STEPS: usize = 200_000;

/// One section of a route, in the direction of travel.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Part {
    /// Index of the section in the plan, see [`Tracks::section`].
    pub section: usize,
    /// Required switch positions: address, straight.
    pub switches: Vec<(u16, bool)>,
    /// The exact track used, for drawing.
    pub lines: Vec<Vec<Point>>,
    /// Other sections crossed on the level.
    #[serde(skip)]
    pub crossings: BTreeSet<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Route {
    /// Index of the signal where the route starts.
    pub signal: usize,
    /// Section in which the start signal stands.
    pub start: usize,
    /// Section in which the route ends.
    pub target: usize,
    /// Signal at the end of the route, if there is one.
    pub end_signal: Option<usize>,
    /// The first part is the start section itself, because it has switches
    /// beyond the signal. The waiting train may occupy it.
    pub approach: bool,
    /// The train goes only behind a signal for the opposite direction, turns there and
    /// comes back, usually to another track of the same station. The sections beyond the
    /// end are among the crossings of the last part: they have to be free, in case the
    /// train stops too late.
    pub shunting: bool,
    pub parts: Vec<Part>,
}

impl Part {
    /// Length of the track in the drawing.
    pub fn drawn_length(&self) -> f64 {
        let steps = self.lines.iter().flat_map(|l| l.windows(2));
        steps.map(|w| distance(w[0], w[1])).sum()
    }

    /// How far from the beginning of the track the point lies, if it lies on it.
    fn position(&self, p: Point) -> Option<f64> {
        let mut passed = 0.0;
        let mut best: Option<(f64, f64)> = None;
        for w in self.lines.iter().flat_map(|l| l.windows(2)) {
            let (gap, t) = project(p, w[0], w[1]);
            let long = distance(w[0], w[1]);
            if gap <= REACH && best.is_none_or(|b| gap < b.0) {
                best = Some((gap, passed + t * long));
            }
            passed += long;
        }
        best.map(|b| b.1)
    }

    /// From the beginning of the track to its end.
    fn way(&self) -> Point {
        let line = self.lines.first();
        let ends = line.and_then(|l| Some((*l.first()?, *l.last()?)));
        ends.map_or([0.0, 0.0], |(a, b)| sub(b, a))
    }
}

impl Route {
    pub fn diverging(&self) -> usize {
        let all = self.parts.iter().flat_map(|p| &p.switches);
        all.filter(|s| !s.1).count()
    }

    /// Sections beyond the end of a shunting route.
    pub fn beyond(&self) -> impl Iterator<Item = usize> + '_ {
        let last = self.parts.last().filter(|_| self.shunting);
        last.into_iter().flat_map(|p| p.crossings.iter().copied())
    }

    /// The train that has come by this route is to go on by the other one, which needs a
    /// switch moved in the section between them.
    pub fn switches_under(&self, next: &Route, plan: &Plan) -> Vec<u16> {
        let here = plan.sections[next.start].sensor;
        let came = self.parts.iter().flat_map(|p| &p.switches);
        let moves = |&&(address, position): &&(u16, bool)| {
            let v = plan.switches.iter().find(|v| v.address == address);
            let mut all = next.parts.iter().flat_map(|p| &p.switches);
            v.is_some_and(|v| here.is_some_and(|s| v.sensors.contains(&s)))
                && all.any(|s| *s == (address, !position))
        };
        came.filter(moves).map(|s| s.0).collect()
    }

    /// The train turns at the end of this route and goes back over a switch that it has just
    /// passed there. Its end has to get behind the signal for the way back first: over which
    /// part of the section, 0 to 1. None = no such switch has to be moved.
    pub fn clearance(&self, back: &Route, plan: &Plan) -> Option<f64> {
        if back.start != self.target || self.end_signal == Some(back.signal) {
            return None;
        }
        let switches = self.switches_under(back, plan);
        if switches.is_empty() {
            return None;
        }
        let last = self.parts.last()?;
        let signal = &plan.signals[back.signal];
        let symbols = plan
            .switches
            .iter()
            .filter(|v| switches.contains(&v.address));
        let symbols = symbols.flat_map(|v| &v.symbols).map(|m| [m.x, m.y]);
        let farthest = symbols.filter_map(|p| last.position(p)).fold(0.0, f64::max);
        let signal = last.position([signal.x, signal.y]);
        let until = signal.map(|s| s.max(farthest) / last.drawn_length());
        Some(until.filter(|u| u.is_finite()).unwrap_or(1.0))
    }

    /// The section before the last one, if the train passes the whole of it on this route.
    pub fn part_before_last(&self) -> Option<&Part> {
        let i = self.parts.len().checked_sub(2)?;
        (i >= usize::from(self.approach)).then(|| &self.parts[i])
    }

    /// The previous pass through the section of this part. A return loop may begin and
    /// end in the same section, on different tracks of it.
    pub fn earlier_pass(&self, part: usize) -> Option<usize> {
        let mut before = usize::from(self.approach)..part;
        before.find(|&k| self.parts[k].section == self.parts[part].section)
    }
}

struct Edge {
    nodes: [usize; 2],
    section: usize,
    from: Point,
    to: Point,
    /// Position along the edge, signal index, valid for travel `from` -> `to`.
    signals: Vec<(f64, usize, bool)>,
    crossings: BTreeSet<usize>,
    /// Connected piece of the section; a section may be drawn in several places.
    piece: usize,
}

struct Switch {
    address: u16,
    stem: usize,
    straight: usize,
    diverging: usize,
}

#[derive(Default)]
struct Node {
    edges: Vec<usize>,
    switch: Option<Switch>,
}

/// Everything the program knows about how the drawn tracks connect.
#[derive(Default)]
pub struct Tracks {
    pub routes: Vec<Route>,
    /// Mistakes in the drawing, for the user.
    pub problems: Vec<String>,
    sections: Vec<usize>,
    edges: Vec<Edge>,
    nodes: Vec<Node>,
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn distance(a: Point, b: Point) -> f64 {
    let d = sub(a, b);
    d[0].hypot(d[1])
}

fn unit(a: Point) -> Point {
    let l = a[0].hypot(a[1]).max(1e-9);
    [a[0] / l, a[1] / l]
}

fn along(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Nearest place on a line segment: distance and position 0..1.
fn project(p: Point, a: Point, b: Point) -> (f64, f64) {
    let d = sub(b, a);
    let t = (dot(sub(p, a), d) / dot(d, d).max(1e-9)).clamp(0.0, 1.0);
    (distance(p, along(a, b, t)), t)
}

/// Do two segments cross somewhere in the middle of both?
fn cross(a: &Edge, b: &Edge) -> bool {
    let (r, s, q) = (sub(a.to, a.from), sub(b.to, b.from), sub(b.from, a.from));
    let det = r[0] * s[1] - r[1] * s[0];
    if det.abs() < 1e-9 {
        return false;
    }
    let t = (q[0] * s[1] - q[1] * s[0]) / det;
    let u = (q[0] * r[1] - q[1] * r[0]) / det;
    (0.01..0.99).contains(&t) && (0.01..0.99).contains(&u)
}

fn root(parents: &[usize], mut i: usize) -> usize {
    while parents[i] != i {
        i = parents[i];
    }
    i
}

/// Directions in which the three tracks leave a switch symbol.
fn directions(m: &SwitchSymbol) -> [Point; 3] {
    let sx = if m.right { 1.0 } else { -1.0 };
    let sy = if m.down { 1.0 } else { -1.0 };
    let slant = |x: f64, y: f64| unit([x, 2.0 * y]);
    if m.slanted {
        [slant(-sx, sy), slant(sx, -sy), [sx, 0.0]]
    } else {
        [[-sx, 0.0], [sx, 0.0], slant(sx, sy)]
    }
}

/// Ends of the three legs of a switch symbol, as the panel draws them.
fn leg_ends(m: &SwitchSymbol) -> [Point; 3] {
    directions(m).map(|d| {
        let long = if d[1] == 0.0 { 12.0 } else { 500_f64.sqrt() };
        [m.x + d[0] * long, m.y + d[1] * long]
    })
}

/// Tracks under those legs of switches where the user has drawn none: up to the end of a track
/// that comes only to the edge of the symbol, and between two switches whose legs meet. On the
/// plan both look connected, so they have to be.
fn bare_legs(plan: &Plan) -> Vec<(usize, Vec<Point>)> {
    let lines: Vec<(usize, &Vec<Point>)> = plan
        .sections
        .iter()
        .enumerate()
        .flat_map(|(s, u)| u.lines.iter().map(move |line| (s, line)))
        .filter(|(_, line)| line.len() > 1)
        .collect();
    let gap = |p: Point, line: &[Point]| {
        line.windows(2)
            .map(|w| project(p, w[0], w[1]).0)
            .fold(f64::MAX, f64::min)
    };
    // is there a track at this place, besides the given one?
    let covered = |p: Point, except: Option<usize>| {
        lines
            .iter()
            .enumerate()
            .any(|(l, (_, line))| Some(l) != except && gap(p, line) <= SNAP)
    };
    let symbols: Vec<(Point, [Point; 3])> = plan
        .switches
        .iter()
        .flat_map(|v| &v.symbols)
        .map(|m| ([m.x, m.y], leg_ends(m)))
        .collect();
    let mut found = vec![];
    for (center, legs) in &symbols {
        for (l, (section, line)) in lines.iter().enumerate() {
            for end in [line[0], line[line.len() - 1]] {
                if legs.iter().any(|&leg| distance(end, leg) <= SNAP)
                    && distance(end, *center) > SNAP
                    && !covered(end, Some(l))
                {
                    found.push((*section, vec![end, *center]));
                }
            }
        }
    }
    let section_at = |center: Point| {
        let near = lines.iter().map(|(s, line)| (gap(center, line), *s));
        near.filter(|x| x.0 <= REACH)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    };
    for (i, (a, legs)) in symbols.iter().enumerate() {
        for (b, others) in &symbols[..i] {
            let meet = legs.iter().any(|&leg| {
                !covered(leg, None) && others.iter().any(|&other| distance(leg, other) <= SNAP)
            });
            let sections = (section_at(*a), section_at(*b));
            // each half belongs to the section of its switch
            if let (true, Some(x), Some(y)) =
                (meet, sections.0.or(sections.1), sections.1.or(sections.0))
            {
                let middle = along(*a, *b, 0.5);
                found.push((x, vec![*a, middle]));
                found.push((y, vec![middle, *b]));
            }
        }
    }
    found
}

/// Route under construction.
#[derive(Clone)]
struct Walk {
    step: Step,
    /// Where on the edge the walk begins.
    offset: f64,
    parts: Vec<Part>,
    /// Section travelled before the current one.
    previous: Option<usize>,
    /// Pieces of the current section already used.
    pieces: Vec<usize>,
    /// Edges travelled in every part.
    edges: Vec<Vec<usize>>,
    /// The part in which the train passes the first signal for the opposite direction.
    turn: Option<usize>,
}

impl Tracks {
    pub fn new(plan: &Plan) -> Self {
        let mut t = Tracks {
            sections: plan
                .sections
                .iter()
                .enumerate()
                .map(|(i, u)| {
                    let same =
                        |o: &crate::plan::Section| u.sensor.is_some() && o.sensor == u.sensor;
                    plan.sections.iter().position(same).unwrap_or(i)
                })
                .collect(),
            ..Tracks::default()
        };
        if !t.build_graph(plan) {
            t.problems.push(tr!(
                "the plan is too complicated",
                "plán je příliš složitý",
                "der Gleisplan ist zu kompliziert"
            ));
            return t;
        }
        t.place_switches(plan);
        t.place_signals(plan);
        t.find_pieces();
        t.check_branches();
        t.find_routes(plan);
        t
    }

    /// Sections sharing a sensor are one section; this is its first index.
    pub fn section(&self, i: usize) -> Option<usize> {
        self.sections.get(i).copied()
    }

    /// A dead end without main signals: used only for shunting.
    pub fn is_siding(&self, plan: &Plan, section: usize) -> bool {
        let edges = self.edges.iter().filter(|e| e.section == section);
        let mut signals = edges.flat_map(|e| &e.signals);
        plan.sections[section].dead_end && signals.all(|s| plan.signals[s.1].shunting)
    }

    /// Routes from a signal to a section, best first. A section in the middle
    /// of the only possible route selects that route as well.
    pub fn find(
        &self,
        signal: usize,
        section: usize,
        shunting: bool,
    ) -> Result<Vec<usize>, String> {
        let from: Vec<usize> = (0..self.routes.len())
            .filter(|&r| self.routes[r].signal == signal && self.routes[r].shunting == shunting)
            .collect();
        if shunting && !from.iter().any(|&r| self.routes[r].target == section) {
            return Err(tr!(
                "shunting from this signal does not lead here",
                "posun od tohoto návěstidla sem nevede",
                "Rangieren von diesem Signal führt nicht hierher"
            ));
        }
        if from.is_empty() {
            return Err(tr!(
                "no route leads from this signal",
                "od tohoto návěstidla nevede žádná cesta",
                "von diesem Signal führt keine Fahrstraße"
            ));
        }
        let pick = |f: &dyn Fn(&Route) -> bool| -> Vec<usize> {
            let mut v: Vec<usize> = from
                .iter()
                .copied()
                .filter(|&r| f(&self.routes[r]))
                .collect();
            v.sort_by_key(|&r| (self.routes[r].diverging(), self.routes[r].parts.len()));
            v
        };
        let direct = pick(&|r| r.target == section);
        if !direct.is_empty() {
            return Ok(direct);
        }
        let through = pick(&|r| {
            let first = usize::from(r.approach);
            r.parts[first..].iter().any(|p| p.section == section)
        });
        let targets: BTreeSet<usize> = through.iter().map(|&r| self.routes[r].target).collect();
        match targets.len() {
            0 => Err(tr!(
                "no route leads here from this signal",
                "sem od tohoto návěstidla cesta nevede",
                "von diesem Signal führt keine Fahrstraße hierher"
            )),
            1 => Ok(through),
            _ => Err(tr!(
                "several routes lead through this section, click the destination track",
                "přes tenhle úsek vede víc cest, klikněte až na cílovou kolej",
                "durch diesen Abschnitt führen mehrere Fahrstraßen, klicken Sie auf das Zielgleis"
            )),
        }
    }

    // ------------------------------------------------------------ graph

    fn build_graph(&mut self, plan: &Plan) -> bool {
        let mut points: Vec<Point> = vec![];
        let mut lines: Vec<(usize, Vec<usize>)> = vec![];
        let legs = bare_legs(plan);
        let drawn = plan.sections.iter().enumerate();
        let drawn = drawn.flat_map(|(i, u)| u.lines.iter().map(move |line| (i, line)));
        for (i, line) in drawn.chain(legs.iter().map(|(i, line)| (*i, line))) {
            if points.len() > MAX_EDGES {
                return false;
            }
            let mut ids: Vec<usize> = vec![];
            for &p in line {
                let id = points.iter().position(|&q| distance(p, q) <= SAME);
                let id = id.unwrap_or_else(|| {
                    points.push(p);
                    points.len() - 1
                });
                if ids.last() != Some(&id) {
                    ids.push(id);
                }
            }
            lines.push((self.sections[i], ids));
        }
        // (line, section, node, node), and places where other tracks join
        let segments: Vec<(usize, usize, usize, usize)> = lines
            .iter()
            .enumerate()
            .flat_map(|(l, (s, ids))| ids.windows(2).map(move |w| (l, *s, w[0], w[1])))
            .collect();
        if segments.len() > MAX_EDGES {
            return false;
        }
        let mut joints: Vec<Vec<(f64, usize)>> = vec![vec![]; segments.len()];
        let mut parents: Vec<usize> = (0..points.len()).collect();
        for (l, (_, ids)) in lines.iter().enumerate() {
            if ids.len() < 2 {
                continue;
            }
            for end in [ids[0], ids[ids.len() - 1]] {
                let shared = lines
                    .iter()
                    .enumerate()
                    .any(|(o, x)| o != l && x.1.contains(&end));
                let limit = if shared { SAME } else { SNAP };
                let nearest = segments
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.0 != l && s.2 != end && s.3 != end)
                    .map(|(i, s)| (i, project(points[end], points[s.2], points[s.3])))
                    .filter(|(_, (d, _))| *d <= limit)
                    .min_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
                let Some((i, (_, t))) = nearest else { continue };
                let (_, _, a, b) = segments[i];
                let place = along(points[a], points[b], t);
                let corner = [a, b]
                    .into_iter()
                    .find(|&c| distance(points[c], place) <= SAME);
                match corner {
                    Some(c) => {
                        let (x, y) = (root(&parents, end), root(&parents, c));
                        parents[x] = y;
                    }
                    None => joints[i].push((t, end)),
                }
            }
        }
        self.nodes = points.iter().map(|_| Node::default()).collect();
        for (&(_, section, a, b), joints) in segments.iter().zip(&mut joints) {
            joints.push((0.0, a));
            joints.push((1.0, b));
            joints.sort_by(|x, y| x.0.total_cmp(&y.0));
            for w in joints.windows(2) {
                let nodes = [root(&parents, w[0].1), root(&parents, w[1].1)];
                if nodes[0] == nodes[1] {
                    continue;
                }
                for n in nodes {
                    self.nodes[n].edges.push(self.edges.len());
                }
                self.edges.push(Edge {
                    nodes,
                    section,
                    from: along(points[a], points[b], w[0].0),
                    to: along(points[a], points[b], w[1].0),
                    signals: vec![],
                    crossings: BTreeSet::new(),
                    piece: 0,
                });
            }
        }
        if self.edges.len() > MAX_EDGES {
            return false;
        }
        for i in 0..self.edges.len() {
            for j in 0..i {
                let (a, b) = (self.edges[i].section, self.edges[j].section);
                if a != b && cross(&self.edges[i], &self.edges[j]) {
                    self.edges[i].crossings.insert(b);
                    self.edges[j].crossings.insert(a);
                }
            }
        }
        true
    }

    /// Where a node lies, seen from one of its edges.
    fn place(&self, node: usize, edge: usize) -> Point {
        let e = &self.edges[edge];
        if e.nodes[0] == node {
            e.from
        } else {
            e.to
        }
    }

    /// Direction in which an edge leaves the node.
    fn direction(&self, node: usize, edge: usize) -> Point {
        let e = &self.edges[edge];
        if e.nodes[0] == node {
            unit(sub(e.to, e.from))
        } else {
            unit(sub(e.from, e.to))
        }
    }

    fn place_switches(&mut self, plan: &Plan) {
        for v in &plan.switches {
            for m in &v.symbols {
                let node = (0..self.nodes.len())
                    .filter(|&n| self.nodes[n].edges.len() >= 3)
                    .map(|n| {
                        let d = distance(self.place(n, self.nodes[n].edges[0]), [m.x, m.y]);
                        (d, n)
                    })
                    .filter(|x| x.0 <= REACH)
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let name = tr!(
                    "switch {} (address {})",
                    "výhybka {} (adresa {})",
                    "Weiche {} (Adresse {})",
                    v.name,
                    v.address
                );
                let Some((_, n)) = node else {
                    self.problems.push(tr!(
                        "{name} does not lie where the tracks branch",
                        "{name} neleží na rozvětvení kolejí",
                        "{name} liegt nicht an einer Gleisverzweigung"
                    ));
                    continue;
                };
                if self.nodes[n].switch.is_some() {
                    self.problems.push(tr!(
                        "{name} lies at the same place as another one",
                        "{name} leží na stejném místě jako jiná",
                        "{name} liegt an derselben Stelle wie eine andere Weiche"
                    ));
                    continue;
                }
                let e = &self.nodes[n].edges;
                let fit = |edge: usize, d: Point| dot(self.direction(n, edge), d);
                let [stem, straight, diverging] = directions(m);
                let mut best: Option<(f64, [usize; 3])> = None;
                for &a in e {
                    for &b in e.iter().filter(|&&b| b != a) {
                        for &c in e.iter().filter(|&&c| c != a && c != b) {
                            let f = [fit(a, stem), fit(b, straight), fit(c, diverging)];
                            let sum: f64 = f.iter().sum();
                            if f.iter().all(|&x| x > 0.3) && best.is_none_or(|x| sum > x.0) {
                                best = Some((sum, [a, b, c]));
                            }
                        }
                    }
                }
                match best {
                    Some((_, [stem, straight, diverging])) => {
                        self.nodes[n].switch = Some(Switch {
                            address: v.address,
                            stem,
                            straight,
                            diverging,
                        })
                    }
                    None => self.problems.push(tr!(
                        "{name} is turned otherwise than the tracks under it",
                        "{name} je natočená jinak než koleje pod ní",
                        "{name} ist anders gedreht als die Gleise darunter"
                    )),
                }
            }
        }
    }

    fn place_signals(&mut self, plan: &Plan) {
        for (i, s) in plan.signals.iter().enumerate() {
            let forward = |e: &Edge| {
                let d = sub(e.to, e.from);
                let main = if d[0].abs() > 1e-6 { d[0] } else { d[1] };
                (main < 0.0) == s.left
            };
            // on a border it belongs to the section where a train waits in front of it
            let behind = |e: &Edge, t: f64| t < 1e-6 && forward(e) || t > 1.0 - 1e-6 && !forward(e);
            let near = self
                .edges
                .iter()
                .enumerate()
                .map(|(n, e)| (n, project([s.x, s.y], e.from, e.to)))
                .filter(|x| x.1 .0 <= REACH)
                .min_by(|a, b| {
                    let order = |x: &(usize, (f64, f64))| behind(&self.edges[x.0], x.1 .1);
                    let nearer = (a.1 .0 - b.1 .0).abs() > 1e-6;
                    match nearer {
                        true => a.1 .0.total_cmp(&b.1 .0),
                        false => order(a).cmp(&order(b)),
                    }
                });
            let Some((n, (_, t))) = near else {
                self.problems.push(tr!(
                    "signal {} does not lie on a track",
                    "návěstidlo {} neleží na koleji",
                    "Signal {} liegt nicht auf einem Gleis",
                    s.name
                ));
                continue;
            };
            let valid = forward(&self.edges[n]);
            self.edges[n].signals.push((t, i, valid));
        }
    }

    fn find_pieces(&mut self) {
        let mut next = 0;
        for i in 0..self.edges.len() {
            if self.edges[i].piece != 0 {
                continue;
            }
            next += 1;
            let mut open = vec![i];
            while let Some(e) = open.pop() {
                if self.edges[e].piece != 0 {
                    continue;
                }
                self.edges[e].piece = next;
                for n in self.edges[e].nodes {
                    open.extend(
                        self.nodes[n]
                            .edges
                            .iter()
                            .filter(|&&o| self.edges[o].section == self.edges[e].section),
                    );
                }
            }
        }
    }

    fn check_branches(&mut self) {
        for n in 0..self.nodes.len() {
            let node = &self.nodes[n];
            if node.edges.len() < 3 || node.switch.is_some() {
                continue;
            }
            // a plain crossing is fine: every track continues straight on
            if node.edges.iter().any(|&e| self.opposite(n, e).is_none()) {
                let [x, y] = self.place(n, node.edges[0]);
                self.problems.push(tr!(
                    "the tracks branch at {x:.0}, {y:.0}, but there is no switch",
                    "v místě {x:.0}, {y:.0} se koleje větví, ale není tam výhybka",
                    "bei {x:.0}, {y:.0} verzweigen sich die Gleise, dort ist aber keine Weiche"
                ));
            }
        }
    }

    /// The edge that continues straight on over the node.
    fn opposite(&self, node: usize, edge: usize) -> Option<usize> {
        let d = self.direction(node, edge);
        self.nodes[node]
            .edges
            .iter()
            .copied()
            .find(|&o| o != edge && dot(d, self.direction(node, o)) < -0.94)
    }

    /// Where a train can go from the end of an edge, and what it needs.
    fn next(&self, (edge, forward): Step) -> Vec<(Step, Option<(u16, bool)>)> {
        let n = self.edges[edge].nodes[usize::from(forward)];
        let node = &self.nodes[n];
        let go = |e: usize| (e, self.edges[e].nodes[0] == n);
        if let Some(s) = &node.switch {
            let (straight, diverging) = (Some((s.address, true)), Some((s.address, false)));
            return if edge == s.stem {
                vec![(go(s.straight), straight), (go(s.diverging), diverging)]
            } else if edge == s.straight {
                vec![(go(s.stem), straight)]
            } else if edge == s.diverging {
                vec![(go(s.stem), diverging)]
            } else {
                vec![]
            };
        }
        let other = if node.edges.len() == 2 {
            node.edges.iter().copied().find(|&e| e != edge)
        } else {
            self.opposite(n, edge)
        };
        other.map(|e| (go(e), None)).into_iter().collect()
    }

    // ------------------------------------------------------------ running

    /// Section in which an edge lies.
    pub fn section_at(&self, edge: usize) -> usize {
        self.edges[edge].section
    }

    /// Beginning and end of a step.
    pub fn ends(&self, (edge, forward): Step) -> [Point; 2] {
        let e = &self.edges[edge];
        if forward {
            [e.from, e.to]
        } else {
            [e.to, e.from]
        }
    }

    /// The step drawn between these two points.
    pub fn step_between(&self, ends: [Point; 2]) -> Option<Step> {
        let same = |s: Step| {
            let [a, b] = self.ends(s);
            distance(a, ends[0]) < 0.01 && distance(b, ends[1]) < 0.01
        };
        let all = (0..self.edges.len()).flat_map(|i| [(i, true), (i, false)]);
        all.into_iter().find(|&s| same(s))
    }

    /// Length of an edge in the drawing.
    pub fn drawn_length(&self, edge: usize) -> f64 {
        distance(self.edges[edge].from, self.edges[edge].to)
    }

    /// Address of the switch at the end of a step.
    pub fn switch_after(&self, (edge, forward): Step) -> Option<u16> {
        let node = self.edges[edge].nodes[usize::from(forward)];
        self.nodes[node].switch.as_ref().map(|s| s.address)
    }

    /// Where a train goes from the end of a step with the switches as they are set.
    pub fn onward(&self, step: Step, set: &dyn Fn(u16) -> bool) -> Option<Step> {
        let fits = |s: &Option<(u16, bool)>| s.is_none_or(|(a, position)| set(a) == position);
        let ahead = self.next(step).into_iter().find(|x| fits(&x.1))?.0;
        let (from, to) = (self.section_at(step.0), self.section_at(ahead.0));
        if from == to || self.leaves(ahead) {
            return Some(ahead);
        }
        // the drawing ends in there, but the same section may go on elsewhere
        let elsewhere = self
            .entries(from, to)
            .find(|s| self.edges[s.0].piece != self.edges[ahead.0].piece && self.leaves(*s));
        elsewhere.or(Some(ahead))
    }

    /// Steps by which a train gets from one section into another.
    fn entries(&self, from: usize, to: usize) -> impl Iterator<Item = Step> + '_ {
        let edges = (0..self.edges.len()).filter(move |&i| self.edges[i].section == from);
        edges
            .flat_map(|i| [(i, true), (i, false)])
            .flat_map(|s| self.next(s))
            .map(|x| x.0)
            .filter(move |s| self.edges[s.0].section == to)
    }

    /// Is there a way from the step out of its section?
    fn leaves(&self, step: Step) -> bool {
        let section = self.section_at(step.0);
        let mut seen = BTreeSet::from([step]);
        let mut open = vec![step];
        while let Some(s) = open.pop() {
            for (n, _) in self.next(s) {
                if self.section_at(n.0) != section {
                    return true;
                }
                if seen.insert(n) {
                    open.push(n);
                }
            }
        }
        false
    }

    /// The best place for a train in a section: the way through it that is open on more
    /// ends, then the longest one. It runs from the left to the right.
    pub fn way_through(&self, section: usize) -> Vec<Step> {
        self.way_over(section, |_| true)
    }

    /// First sections behind a signal.
    pub fn behind_signal(&self, signal: usize) -> BTreeSet<usize> {
        let from = self.routes.iter().filter(|r| r.signal == signal);
        from.map(|r| r.parts[usize::from(r.approach)].section)
            .collect()
    }

    /// Length of the way through the piece of a section where the edge lies.
    pub fn drawn_way(&self, edge: usize) -> f64 {
        let piece = self.edges[edge].piece;
        let way = self.way_over(self.section_at(edge), |i| self.edges[i].piece == piece);
        way.iter().map(|s| self.drawn_length(s.0)).sum()
    }

    pub fn edges(&self) -> std::ops::Range<usize> {
        0..self.edges.len()
    }

    /// Does the section contain a switch, other than on its border?
    pub fn has_switch(&self, section: usize) -> bool {
        self.nodes.iter().any(|n| {
            let inside = |e: &&usize| self.edges[**e].section == section;
            n.switch.is_some() && n.edges.iter().filter(inside).count() > 1
        })
    }

    fn way_over(&self, section: usize, allowed: impl Fn(usize) -> bool) -> Vec<Step> {
        let steps = (0..self.edges.len()).filter(|&i| self.edges[i].section == section);
        let steps = steps
            .filter(|&i| allowed(i))
            .flat_map(|i| [(i, true), (i, false)]);
        let inside = |s: &Step| self.section_at(s.0) == section;
        let begins = |s: Step| !self.next((s.0, !s.1)).iter().any(|n| inside(&n.0));
        let (first, others): (Vec<Step>, Vec<Step>) = steps.partition(|&s| begins(s));
        let mut best = ((0, 0.0), vec![]);
        let mut budget = 2000;
        for s in if first.is_empty() { others } else { first } {
            self.longest(vec![s], &mut best, &mut budget);
        }
        let mut way: Vec<Step> = best.1;
        let place = |s: Option<&Step>, end: usize| s.map(|&s| self.ends(s)[end]);
        if let (Some(a), Some(b)) = (place(way.first(), 0), place(way.last(), 1)) {
            if (b[0], b[1]) < (a[0], a[1]) {
                way = way
                    .iter()
                    .rev()
                    .map(|&(e, forward)| (e, !forward))
                    .collect();
            }
        }
        way
    }

    fn longest(&self, way: Vec<Step>, best: &mut ((u8, f64), Vec<Step>), budget: &mut u32) {
        *budget = budget.saturating_sub(1);
        let (first, last) = (way[0], way[way.len() - 1]);
        let section = self.section_at(first.0);
        let next = self.next(last).into_iter().map(|x| x.0);
        let used = |s: &Step| way.iter().any(|w| w.0 == s.0);
        let inside = next.filter(|s| self.section_at(s.0) == section && !used(s));
        let inside: Vec<Step> = inside.collect();
        if inside.is_empty() || *budget == 0 {
            let open = |s: Step| u8::from(!self.next(s).is_empty());
            let ends = open(last) + open((first.0, !first.1));
            let score = (ends, way.iter().map(|s| self.drawn_length(s.0)).sum());
            if score > best.0 {
                *best = (score, way);
            }
            return;
        }
        for s in inside {
            self.longest([&way[..], &[s]].concat(), best, budget);
        }
    }

    /// Can a train stand here for long? There is no switch, and there are signals for both
    /// directions or the end of the track. The open line has only the entry signal of
    /// the next station.
    pub fn is_track(&self, plan: &Plan, section: usize) -> bool {
        let signal = |left: bool| {
            let mut edges = self.edges.iter().filter(|e| e.section == section);
            edges.any(|e| e.signals.iter().any(|s| plan.signals[s.1].left == left))
        };
        let both = signal(true) && signal(false);
        (both || plan.sections[section].dead_end) && !self.has_switch(section)
    }

    // ------------------------------------------------------------ routes

    fn find_routes(&mut self, plan: &Plan) {
        let mut found = vec![];
        let mut budget = MAX_STEPS;
        for (i, e) in self.edges.iter().enumerate() {
            for &(offset, signal, forward) in &e.signals {
                let walk = Walk {
                    step: (i, forward),
                    offset,
                    parts: vec![Part {
                        section: e.section,
                        lines: vec![vec![along(e.from, e.to, offset)]],
                        ..Part::default()
                    }],
                    previous: None,
                    pieces: vec![e.piece],
                    edges: vec![vec![]],
                    turn: None,
                };
                self.walk(walk, signal, &mut found, &mut budget);
            }
        }
        if budget == 0 {
            self.problems.push(tr!(
                "the plan has too many possible routes, some are missing",
                "plán má příliš mnoho možných cest, některé chybí",
                "der Gleisplan hat zu viele mögliche Fahrstraßen, einige fehlen"
            ));
        }
        let sees = |s: usize| plan.sections[s].sensor.is_some();
        let same = |a: &Route, b: &Route| {
            let switches = |r: &Route| -> BTreeSet<(u16, bool)> {
                r.parts.iter().flat_map(|p| p.switches.clone()).collect()
            };
            (a.signal, a.target) == (b.signal, b.target) && switches(a) == switches(b)
        };
        let (shunting, mut found): (Vec<Route>, Vec<Route>) =
            found.into_iter().partition(|r: &Route| r.shunting);
        for r in shunting {
            // without switches it would only come back to the same track, and the program
            // has to see that the whole train has left them
            let useful = r.parts.iter().any(|p| !p.switches.is_empty());
            let watched = r.parts.iter().all(|p| sees(p.section)) && r.beyond().all(&sees);
            let room = !self.has_switch(r.target);
            if useful && watched && room && !found.iter().any(|x| same(x, &r)) {
                found.push(r);
            }
        }
        found.sort_by_key(|r| (r.signal, r.target));
        debug_assert!(found.iter().all(|r| r.signal < plan.signals.len()));
        self.routes = found;
    }

    /// First signal valid for this direction beyond the given place.
    fn signal_ahead(&self, (edge, forward): Step, offset: Option<f64>) -> Option<(f64, usize)> {
        let ahead = |t: f64| match offset {
            None => true,
            Some(o) if forward => t > o + 1e-6,
            Some(o) => t < o - 1e-6,
        };
        let e = &self.edges[edge];
        let valid = e.signals.iter().filter(|s| s.2 == forward && ahead(s.0));
        let order = |t: f64| if forward { t } else { -t };
        valid
            .min_by(|a, b| order(a.0).total_cmp(&order(b.0)))
            .map(|s| (s.0, s.1))
    }

    fn walk(&self, mut w: Walk, signal: usize, found: &mut Vec<Route>, budget: &mut usize) {
        let mut offset = Some(w.offset);
        let whole = |f: &[Route]| f.iter().filter(|r| !r.shunting).count();
        loop {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let (edge, forward) = w.step;
            let e = &self.edges[edge];
            let current = w.parts.len() - 1;
            w.edges[current].push(edge);
            let mut before = w.parts[..current].iter().zip(&w.edges);
            if before.any(|(p, used)| p.section == e.section && self.meets(edge, used)) {
                // the train would run into its own end
                return;
            }
            let part = &mut w.parts[current];
            part.crossings.extend(&e.crossings);
            let ahead = self.signal_ahead(w.step, offset.take());
            let stop = ahead.map_or(f64::from(u8::from(forward)), |a| a.0);
            if let Some(l) = part.lines.last_mut() {
                l.push(along(e.from, e.to, stop));
            }
            if let Some((_, end)) = ahead {
                return self.finish(w.parts, signal, Some(end), found);
            }
            if current > 0 && w.turn.is_none() && e.signals.iter().any(|s| s.2 != forward) {
                w.turn = Some(current);
            }
            let node = &self.nodes[e.nodes[usize::from(forward)]];
            let next = self.next(w.step);
            if node.switch.is_none() && node.edges.len() > 2 {
                w.parts[current]
                    .crossings
                    .extend(node.edges.iter().map(|&o| self.edges[o].section));
            }
            let onward = next.iter().map(|n| self.edges[n.0 .0].section);
            let onward: BTreeSet<usize> = onward.filter(|&s| s != e.section).collect();
            if w.turn == Some(current) && !onward.is_empty() {
                self.finish_behind(w.parts.clone(), signal, onward, found);
            }
            if next.is_empty() {
                if node.edges.len() > 1 {
                    return self.finish_early(w.parts, signal, found);
                }
                // The drawing ends here, but the same section may continue
                // elsewhere, e.g. at the opposite edge of the plan.
                let copy = w
                    .previous
                    .and_then(|p| self.other_piece(p, e.section, &w.pieces));
                let Some(step) = copy else {
                    return self.finish(w.parts, signal, None, found);
                };
                w.pieces.push(self.edges[step.0].piece);
                w.parts[current].lines.push(vec![self.start_of(step)]);
                w.step = step;
                continue;
            }
            for (step, switch) in next {
                let mut x = w.clone();
                let mut early = None;
                if let Some((address, position)) = switch {
                    let all = x.parts.iter().flat_map(|p| &p.switches);
                    if all.clone().any(|s| s.0 == address && s.1 != position) {
                        continue;
                    }
                    let s = &mut x.parts[current].switches;
                    if !s.contains(&(address, position)) {
                        s.push((address, position));
                    }
                }
                x.step = step;
                let to = self.edges[step.0].section;
                if to != e.section {
                    let (now, before) = x.parts.split_last().expect("it has the start");
                    let mut before = before.iter().filter(|p| p.section == now.section);
                    if before.any(|p| dot(p.way(), now.way()) >= 0.0) {
                        // only a detour, a loop brings the train back the other way
                        continue;
                    }
                    let seen = x.previous.and_then(|p| {
                        let from = self.other_piece(p, e.section, &x.pieces)?;
                        self.pass(from, to, 0)
                    });
                    if let Some((line, end)) = seen {
                        x.parts[current].lines.push(line);
                        if end.is_some() {
                            self.finish(x.parts, signal, end, found);
                            continue;
                        }
                    }
                    let passes: Vec<usize> = (0..x.parts.len())
                        .filter(|&i| x.parts[i].section == to)
                        .collect();
                    // behind a return loop the train may pass the section once more
                    let again = match passes[..] {
                        [] => false,
                        [i] if i > 0 && x.parts[i].lines.len() == 1 => true,
                        _ => {
                            self.finish_early(x.parts, signal, found);
                            continue;
                        }
                    };
                    early = again.then(|| (x.parts.clone(), whole(found)));
                    x.previous = Some(e.section);
                    x.pieces = vec![self.edges[step.0].piece];
                    x.parts.push(Part {
                        section: to,
                        switches: switch.into_iter().collect(),
                        lines: vec![vec![self.start_of(step)]],
                        ..Part::default()
                    });
                    x.edges.push(vec![]);
                }
                // the offset only matters on the first edge
                x.offset = if step.1 { -1.0 } else { 2.0 };
                self.walk(x, signal, found, budget);
                if let Some((parts, _)) = early.filter(|e| e.1 == whole(found)) {
                    // it leads nowhere, so the route ends before it
                    self.finish_early(parts, signal, found);
                }
            }
            return;
        }
    }

    /// Does an edge touch or cross any of the others?
    fn meets(&self, edge: usize, others: &[usize]) -> bool {
        let e = &self.edges[edge];
        others.iter().map(|&o| &self.edges[o]).any(|o| {
            let shared = o.nodes.iter().any(|n| e.nodes.contains(n));
            shared || cross(e, o)
        })
    }

    fn start_of(&self, (edge, forward): Step) -> Point {
        let e = &self.edges[edge];
        if forward {
            e.from
        } else {
            e.to
        }
    }

    /// Entry from section `from` into a differently drawn piece of `section`.
    fn other_piece(&self, from: usize, section: usize, used: &[usize]) -> Option<Step> {
        self.edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.section == from)
            .flat_map(|(i, _)| [(i, true), (i, false)])
            .flat_map(|s| self.next(s))
            .map(|x| x.0)
            .find(|s| {
                let e = &self.edges[s.0];
                e.section == section && !used.contains(&e.piece)
            })
    }

    /// Passes a piece of a section up to section `to`: its track and the first
    /// signal on the way.
    fn pass(&self, step: Step, to: usize, depth: usize) -> Option<(Vec<Point>, Option<usize>)> {
        if depth > 50 {
            return None;
        }
        let end = self.signal_ahead(step, None);
        self.next(step).into_iter().find_map(|(next, _)| {
            let (mut line, signal) = if self.edges[next.0].section == to {
                (vec![self.start_of(next)], None)
            } else if self.edges[next.0].section == self.edges[step.0].section {
                self.pass(next, to, depth + 1)?
            } else {
                return None;
            };
            line.insert(0, self.start_of(step));
            Some((line, end.map(|e| e.1).or(signal)))
        })
    }

    fn finish(&self, parts: Vec<Part>, signal: usize, end: Option<usize>, out: &mut Vec<Route>) {
        let (last, others) = parts.split_last().expect("a route has its start");
        // the sensor could not tell the arrival from the end of the train in the first pass
        if others.is_empty() || others.iter().any(|p| p.section == last.section) {
            return;
        }
        let start = parts[0].section;
        let approach = !parts[0].switches.is_empty();
        let own: BTreeSet<usize> = parts.iter().map(|p| p.section).collect();
        let mut parts: Vec<Part> = parts
            .into_iter()
            .skip(usize::from(!approach))
            .map(|mut p| {
                p.crossings.retain(|c| !own.contains(c));
                p
            })
            .collect();
        parts.iter_mut().for_each(|p| p.switches.dedup());
        out.push(Route {
            signal,
            start,
            target: parts[parts.len() - 1].section,
            end_signal: end,
            approach,
            shunting: false,
            parts,
        });
    }

    /// The train stops behind a signal for the opposite direction.
    fn finish_behind(
        &self,
        parts: Vec<Part>,
        signal: usize,
        beyond: BTreeSet<usize>,
        out: &mut Vec<Route>,
    ) {
        let known = out.len();
        self.finish(parts, signal, None, out);
        for r in &mut out[known..] {
            r.shunting = true;
            let own: Vec<usize> = r.parts.iter().map(|p| p.section).collect();
            let last = r.parts.last_mut().expect("a route has its end");
            last.crossings
                .extend(beyond.iter().filter(|s| !own.contains(s)));
        }
    }

    /// No signal and no end of track: stop at the last section without switches.
    fn finish_early(&self, mut parts: Vec<Part>, signal: usize, out: &mut Vec<Route>) {
        while parts.len() > 1 && !parts[parts.len() - 1].switches.is_empty() {
            parts.pop();
        }
        self.finish(parts, signal, None, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Section, Signal, Switch};

    /// Switches with their positions.
    type Positions = Vec<(u16, bool)>;
    /// (section, neighbors, switch positions); 0 = end of track.
    type Passage = (u16, [u16; 2], Positions);

    fn passages(t: &Tracks, plan: &Plan) -> BTreeSet<Passage> {
        fn follow(
            t: &Tracks,
            s: Step,
            mut sw: Positions,
            out: &mut Vec<(Option<usize>, Positions)>,
        ) {
            let next = t.next(s);
            if next.is_empty() {
                sw.sort();
                out.push((None, sw));
                return;
            }
            for (n, x) in next {
                let mut sw = sw.clone();
                if let Some(x) = x {
                    if sw.iter().any(|y| y.0 == x.0 && y.1 != x.1) {
                        continue;
                    }
                    if !sw.contains(&x) {
                        sw.push(x);
                    }
                }
                if t.edges[n.0].section == t.edges[s.0].section {
                    follow(t, n, sw, out);
                } else {
                    sw.sort();
                    out.push((Some(t.edges[n.0].section), sw));
                }
            }
        }
        let id = |s: usize| plan.sections[s].sensor.unwrap();
        let mut all = BTreeSet::new();
        for i in 0..t.edges.len() {
            for s in [(i, true), (i, false)] {
                for (n, _) in t.next(s) {
                    let (from, here) = (t.edges[i].section, t.edges[n.0].section);
                    if from == here {
                        continue;
                    }
                    let mut out = vec![];
                    follow(t, n, vec![], &mut out);
                    for (to, sw) in out {
                        if to.is_none() && !plan.sections[here].dead_end {
                            continue; // edge of the drawing
                        }
                        let mut sides = [id(from), to.map_or(0, id)];
                        sides.sort();
                        all.insert((id(here), sides, sw));
                    }
                }
            }
        }
        all
    }

    /// The drawing must give the passages listed in the test data.
    #[test]
    fn test_plan_matches_passages() {
        let plan = Plan::test();
        let t = Tracks::new(&plan);
        assert_eq!(t.problems, Vec::<String>::new());
        let mut listed: BTreeSet<Passage> =
            serde_json::from_str(include_str!("../tests/data/passages.json")).unwrap();
        // the list leaves out that a train can weave out of 34 over 33 and back
        listed.insert((33, [34, 34], vec![(208, false), (209, false)]));
        let drawn = passages(&t, &plan);
        let missing: Vec<_> = listed.difference(&drawn).collect();
        let extra: Vec<_> = drawn.difference(&listed).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "missing {missing:?}\nextra {extra:?}"
        );
    }

    fn describe(plan: &Plan, t: &Tracks, signal: &str) -> Vec<(Vec<u16>, Positions)> {
        let mut v: Vec<_> = t
            .routes
            .iter()
            .filter(|r| plan.signals[r.signal].name == signal && !r.shunting)
            .map(|r| {
                let ids = r.parts.iter().map(|p| plan.sections[p.section].sensor);
                let sw = r.parts.iter().flat_map(|p| p.switches.clone());
                (ids.map(Option::unwrap).collect(), sw.collect())
            })
            .collect();
        v.sort();
        v
    }

    /// From every track of a station behind the signal in front of it, where the train
    /// can turn and come back to another track.
    #[test]
    fn shunting_routes() {
        let plan = Plan::test();
        let t = Tracks::new(&plan);
        let sensor = |s: usize| plan.sections[s].sensor.unwrap();
        let all = || t.routes.iter().filter(|r| r.shunting);
        let from = |start: u16| -> BTreeSet<u16> {
            let mine = all().filter(|r| sensor(r.start) == start);
            mine.map(|r| sensor(r.target)).collect()
        };
        assert_eq!(from(7), BTreeSet::from([27, 28, 29, 30]));
        assert_eq!(from(3), BTreeSet::from([27, 28, 29, 30]));
        assert!(all().count() > 10);
        for r in all() {
            assert!(r.end_signal.is_none(), "it can only turn there");
            let last = &r.parts[r.parts.len() - 1];
            assert!(last.switches.is_empty() && r.parts.iter().any(|p| !p.switches.is_empty()));
            // the way back
            let left = plan.signals[r.signal].left;
            let mut back = t
                .routes
                .iter()
                .filter(|b| b.start == r.target && !b.shunting);
            assert!(back.any(|b| plan.signals[b.signal].left != left));
            // the train could run on into these
            assert!(r.beyond().count() > 0);
            assert!(r.beyond().all(|s| !r.parts.iter().any(|p| p.section == s)));
        }
        let ordinary = t.routes.iter().filter(|r| !r.shunting);
        assert!(ordinary.into_iter().all(|r| r.beyond().count() == 0));

        // by hand it has to be asked for
        let section = |s| plan.section_with(s).unwrap();
        let signal = all().find(|r| (sensor(r.start), sensor(r.target)) == (7, 30));
        let signal = signal.unwrap().signal;
        let by_hand = t.find(signal, section(30), false).unwrap();
        let through = |&r: &usize| !t.routes[r].shunting && t.routes[r].target != section(30);
        assert!(
            by_hand.iter().all(through),
            "the click chooses the route that leads through"
        );
        assert!(t.find(signal, section(30), true).is_ok());
        assert!(t.find(signal, section(1), true).is_err());
    }

    #[test]
    fn test_plan_routes() {
        let plan = Plan::test();
        let t = Tracks::new(&plan);
        let show = |s| describe(&plan, &t, s);
        // station to the line: up to the entry signal of the next station
        assert_eq!(
            show("Sig-1-C"),
            [(vec![1, 31, 29], vec![(205, true)])],
            "ends at Sig-3-F"
        );
        // entry to a station: every track it can reach
        let entry: Vec<u16> = show("Sig-3-F").iter().map(|r| r.0[r.0.len() - 1]).collect();
        assert_eq!(entry, [5, 6, 7, 3, 4]);
        // the line drawn at both edges of the plan is one track
        assert_eq!(
            show("Sig-1-G"),
            [(vec![25, 24, 27], vec![(206, true)])],
            "ends at Sig-3-H"
        );
        assert!(show("Sig-2-H").contains(&(
            vec![34, 27, 24],
            vec![(210, true), (209, true), (208, true)]
        )));
        assert!(show("Sig-3-D").contains(&(vec![25, 12], vec![(206, false)])));
        // start signal inside the section that also holds the switch
        assert_eq!(
            show("Sig-3-J"),
            [
                (vec![17, 20, 21], vec![(219, true), (220, true)]),
                (vec![17, 20, 22], vec![(219, true), (220, false)]),
                (vec![17, 39], vec![(219, false)]),
            ]
        );
        assert!(t
            .routes
            .iter()
            .all(|r| r.approach == (r.parts[0].section == r.start)));
        // around the return loop to the neighboring track, twice through the throat
        assert!(show("Sig-2-I").contains(&(
            vec![37, 40, 38, 37, 7],
            vec![(215, true), (214, true), (216, false), (216, false)]
        )));
        let twice = |r: &Route| (0..r.parts.len()).any(|i| r.earlier_pass(i).is_some());
        assert_eq!(t.routes.iter().filter(|r| twice(r)).count(), 1);
        // every signal leads somewhere
        for (i, n) in plan.signals.iter().enumerate() {
            assert!(t.routes.iter().any(|r| r.signal == i), "{}", n.name);
        }
    }

    #[test]
    fn target_selection() {
        let plan = Plan::test();
        let t = Tracks::new(&plan);
        let signal = |s: &str| plan.signals.iter().position(|n| n.name == s).unwrap();
        let section = |n: u16| {
            plan.sections
                .iter()
                .position(|u| u.sensor == Some(n))
                .unwrap()
        };
        let end = |s: &str, n: u16| {
            t.find(signal(s), section(n), false)
                .map(|r| plan.sections[t.routes[r[0]].target].sensor.unwrap())
        };
        assert_eq!(end("Sig-1-C", 29), Ok(29));
        assert_eq!(end("Sig-1-C", 31), Ok(29), "middle of the only route");
        assert!(end("Sig-3-F", 15).is_err(), "station throat is ambiguous");
        assert!(end("Sig-1-C", 11).is_err(), "behind the signal");
        assert!(end("Sig-1-C", 13).is_err(), "another line");
    }

    fn section(n: u16, lines: Vec<Vec<Point>>) -> Section {
        Section {
            sensor: Some(n),
            name: String::new(),
            lines,
            dead_end: false,
            slow: false,
            length: None,
            free_delay: 0.0,
        }
    }

    fn signal(x: f64, y: f64, left: bool) -> Signal {
        Signal {
            name: format!("{x}"),
            x,
            y,
            left,
            ..Signal::default()
        }
    }

    fn switch(address: u16, x: f64, y: f64) -> Switch {
        Switch {
            address,
            name: String::new(),
            symbols: vec![SwitchSymbol {
                x,
                y,
                right: true,
                down: true,
                slanted: false,
            }],
            sensors: vec![],
            inverted: false,
            fast: false,
        }
    }

    fn plan(sections: Vec<Section>, switches: Vec<Switch>, signals: Vec<Signal>) -> Plan {
        Plan {
            sections,
            switches,
            signals,
            ..Plan::default()
        }
    }

    /// A plan drawn by hand: ends a few points off, branch at another angle.
    #[test]
    fn hand_drawn_plan() {
        let p = plan(
            vec![
                section(1, vec![vec![[0.0, 100.0], [100.0, 100.0]]]),
                section(
                    2,
                    vec![
                        vec![[103.0, 101.0], [200.0, 100.0]],
                        vec![[130.0, 104.0], [170.0, 140.0]],
                    ],
                ),
                section(3, vec![vec![[200.0, 100.0], [300.0, 100.0]]]),
                section(4, vec![vec![[170.0, 140.0], [300.0, 140.0]]]),
            ],
            vec![switch(7, 128.0, 100.0)],
            vec![signal(80.0, 100.0, false), signal(250.0, 100.0, true)],
        );
        let t = Tracks::new(&p);
        assert_eq!(t.problems, Vec::<String>::new());
        assert_eq!(
            describe(&p, &t, "80"),
            [
                (vec![2, 3], vec![(7, true)]),
                (vec![2, 4], vec![(7, false)])
            ]
        );
        assert_eq!(
            describe(&p, &t, "250"),
            [(vec![2, 1], vec![(7, true)])],
            "back over the switch"
        );
    }

    #[test]
    fn crossing_and_loop() {
        // two lines crossing on the level
        let p = plan(
            vec![
                section(1, vec![vec![[0.0, 0.0], [50.0, 0.0]]]),
                section(2, vec![vec![[50.0, 0.0], [150.0, 0.0]]]),
                section(3, vec![vec![[80.0, -40.0], [120.0, 40.0]]]),
            ],
            vec![],
            vec![signal(20.0, 0.0, false)],
        );
        let t = Tracks::new(&p);
        assert_eq!(t.routes.len(), 1);
        assert_eq!(t.routes[0].parts[0].crossings, BTreeSet::from([2]));
        // a circle with a single signal: the route must not bite its own tail
        let p = plan(
            vec![
                section(1, vec![vec![[0.0, 0.0], [100.0, 0.0]]]),
                section(
                    2,
                    vec![vec![
                        [100.0, 0.0],
                        [120.0, 20.0],
                        [120.0, 80.0],
                        [100.0, 100.0],
                    ]],
                ),
                section(
                    3,
                    vec![vec![
                        [100.0, 100.0],
                        [0.0, 100.0],
                        [-20.0, 80.0],
                        [-20.0, 20.0],
                        [0.0, 0.0],
                    ]],
                ),
            ],
            vec![],
            vec![signal(80.0, 0.0, false)],
        );
        let t = Tracks::new(&p);
        assert_eq!(describe(&p, &t, "80"), [(vec![2, 3], vec![])]);
    }

    /// Tracks drawn only to the edges of two switches, and nothing between the switches.
    #[test]
    fn switches_joined_by_their_legs() {
        let turned = |address, x, y, right, down| {
            let mut v = switch(address, x, y);
            v.symbols[0].right = right;
            v.symbols[0].down = down;
            v
        };
        let p = plan(
            vec![
                section(1, vec![vec![[200.0, 140.0], [420.0, 140.0]]]),
                section(2, vec![vec![[440.0, 140.0], [600.0, 140.0]]]),
                section(3, vec![vec![[200.0, 100.0], [400.0, 100.0]]]),
                section(4, vec![vec![[420.0, 100.0], [600.0, 100.0]]]),
            ],
            vec![
                turned(7, 430.0, 140.0, false, false),
                turned(8, 410.0, 100.0, true, true),
            ],
            vec![signal(220.0, 100.0, false), signal(580.0, 140.0, true)],
        );
        let t = Tracks::new(&p);
        assert_eq!(t.problems, Vec::<String>::new());
        let ends = |signal: &str| -> Vec<(u16, Positions)> {
            let all = describe(&p, &t, signal).into_iter();
            // a switch on the border of two sections belongs to both of them
            let once = |mut v: Positions| {
                v.dedup();
                v
            };
            all.map(|(s, v)| (s[s.len() - 1], once(v))).collect()
        };
        assert_eq!(
            ends("220"),
            [(2, vec![(8, false), (7, false)]), (4, vec![(8, true)])]
        );
        assert_eq!(
            ends("580"),
            [(1, vec![(7, true)]), (3, vec![(7, false), (8, false)])]
        );
    }

    /// Where tracks lie under the whole switches, nothing is added.
    #[test]
    fn drawn_legs_stay_as_they_are() {
        for p in [Plan::test(), crate::profiles::example()] {
            assert_eq!(bare_legs(&p), []);
        }
    }

    #[test]
    fn mistakes_are_reported() {
        let p = plan(
            vec![section(
                1,
                vec![
                    vec![[0.0, 0.0], [100.0, 0.0]],
                    vec![[50.0, 0.0], [70.0, 40.0]],
                ],
            )],
            vec![switch(5, 300.0, 0.0)],
            vec![signal(50.0, 200.0, false)],
        );
        let t = Tracks::new(&p);
        assert_eq!(t.problems.len(), 3, "{:?}", t.problems);
        assert!(t.routes.is_empty());
        assert!(Tracks::new(&plan(vec![], vec![], vec![])).routes.is_empty());
    }
}
