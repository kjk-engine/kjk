//! The outline of everything that the edges of a cut enclose together.
//!
//! The clothes of a limb are many open sheets. A plate lies over a sleeve, and
//! the cloth below the plate is often left out of the model because nobody
//! sees it. No single sheet then runs all the way around the limb, but all of
//! them do so together. This finds that common outline: the edges are split
//! where they cross, small gaps are bridged, and a walk goes around the outside.
//! Loose ends inside the outline do not matter.

use std::collections::{HashMap, HashSet};

use glam::{DVec2, Vec2};

/// How near a point lies to a line that counts as going through it.
const TOUCH_M: f64 = 1.0e-6;
/// How far an open end may lie from the next edge that it is joined to.
const GAP_M: f64 = 0.022;
/// How far apart two open ends of a shell may lie that are joined.
const SHELL_GAP_M: f64 = 0.085;
/// How wide the open side of a sheet may be that is closed with a straight
/// line, and how much area the line has to add in square metres.
const SHEET_GAP_M: f64 = 0.42;
const SHEET_AREA: f64 = 4.0e-4;
/// An end is joined to a place only when the way there along the edges is this
/// many times as long as the gap. The sheet beside the end itself is no gap.
const WAY_AROUND: f64 = 3.0;
/// A bridge that ends this near to a point of an edge ends at the point.
const SAME_M: f64 = 5.0e-4;

/// The closed lines around the area, and the points that they need.
#[derive(Default)]
pub(crate) struct Outline {
    /// The points of each line. It runs to the left around its area.
    pub(crate) loops: Vec<Vec<usize>>,
    /// Points that no edge had before, each with the number of a given point
    /// near it. Their own numbers follow those of the given points.
    pub(crate) added: Vec<(Vec2, usize)>,
}

impl Outline {
    /// The outline of what `edges` enclose. Each edge joins two of `points`, and
    /// its direction does not matter. When they leave an opening, the edges
    /// `inside` of the skin help to close it.
    pub(crate) fn of(edges: &[[usize; 2]], inside: &[[usize; 2]], points: &[Vec2]) -> Self {
        let mut net = Net {
            points: points.iter().map(|at| at.as_dvec2()).collect(),
            near: (0..points.len()).collect(),
            ways: vec![Vec::new(); points.len()],
            edges: Vec::with_capacity(edges.len() * 2),
        };
        for &[a, b] in edges {
            net.add(a, b);
        }
        let mut loops = net.loops();
        if !net.open_ends(&loops).is_empty() {
            net.bridge_gaps(&loops, GAP_M);
            loops = net.loops();
        }
        let given = points.len();
        if !net.open_ends(&loops).is_empty() {
            net.join_ends(&mut loops);
        }
        if !inside.is_empty() {
            let skin: Vec<usize> = inside.iter().map(|edge| edge[0]).collect();
            net.close_slits(&mut loops, &skin);
        }
        if !inside.is_empty() && !net.open_ends(&loops).is_empty() {
            for &[a, b] in inside {
                net.add(a, b);
            }
            loops = net.loops();
            net.bridge_gaps(&loops, GAP_M);
            loops = net.loops();
            net.join_ends(&mut loops);
            // What still ends in the open is cloth or a plate that stands off
            // from the skin.
            net.bridge_gaps(&loops, SHELL_GAP_M);
            loops = net.loops();
        }
        if !inside.is_empty() && !loops.is_empty() {
            net.join_runs(&mut loops);
        }
        if !inside.is_empty() {
            // Skin without clothes is not theirs to close.
            let mut is_cloth = vec![false; given];
            for &end in edges.iter().flatten() {
                is_cloth[end] = true;
            }
            loops.retain(|line| line.iter().any(|&point| is_cloth[net.near[point]]));
        }
        let added = (net.points[given..].iter().zip(&net.near[given..]))
            .map(|(at, near)| (at.as_vec2(), *near))
            .collect();
        Self { loops, added }
    }
}

/// Edges that only meet at their ends.
struct Net {
    points: Vec<DVec2>,
    /// The number of a given point near each point.
    near: Vec<usize>,
    /// The points that each point has an edge to.
    ways: Vec<Vec<usize>>,
    /// An edge from a point to itself was split and does not count.
    edges: Vec<[usize; 2]>,
}

impl Net {
    fn link(&mut self, a: usize, b: usize) {
        if a != b && !self.ways[a].contains(&b) {
            self.ways[a].push(b);
            self.ways[b].push(a);
            self.edges.push([a, b]);
        }
    }

    fn point(&mut self, at: DVec2, near: usize) -> usize {
        self.points.push(at);
        self.near.push(self.near[near]);
        self.ways.push(Vec::new());
        self.points.len() - 1
    }

    /// How far along the line from `a` to `b` the point `of` lies on it.
    fn share_on(&self, [a, b]: [usize; 2], of: usize) -> Option<f64> {
        if of == a || of == b {
            return None;
        }
        let (from, along) = (self.points[a], self.points[b] - self.points[a]);
        let long = along.length();
        let to = self.points[of] - from;
        let reach = to.dot(along);
        let beside = to.perp_dot(along);
        let is_on = reach > TOUCH_M * long
            && reach < (long - TOUCH_M) * long
            && beside.abs() < TOUCH_M * long;
        is_on.then(|| reach / (long * long))
    }

    /// Adds an edge, and splits it and the others where they meet.
    fn add(&mut self, a: usize, b: usize) {
        if a == b {
            return;
        }
        let (from, to) = (self.points[a], self.points[b]);
        let (low, high) = (from.min(to) - TOUCH_M, from.max(to) + TOUCH_M);
        // The points on this edge, by how far along it they lie.
        let mut on = vec![(0.0, a), (1.0, b)];
        for number in 0..self.edges.len() {
            let [c, d] = self.edges[number];
            let (c_at, d_at) = (self.points[c], self.points[d]);
            let is_far = c_at.x.max(d_at.x) < low.x
                || c_at.x.min(d_at.x) > high.x
                || c_at.y.max(d_at.y) < low.y
                || c_at.y.min(d_at.y) > high.y;
            if is_far || c == d {
                continue;
            }
            let mut there: Vec<(f64, usize)> = ([a, b].into_iter())
                .filter_map(|end| Some((self.share_on([c, d], end)?, end)))
                .collect();
            let here = [c, d].map(|end| Some((self.share_on([a, b], end)?, end)));
            let touches = !there.is_empty() || here.iter().any(Option::is_some);
            on.extend(here.into_iter().flatten());
            if !touches {
                // How far the ends of each edge lie to the left of the other.
                let side = |from: DVec2, to: DVec2, of: DVec2| (to - from).perp_dot(of - from);
                let (c_side, d_side) = (side(from, to, c_at), side(from, to, d_at));
                let (a_side, b_side) = (side(c_at, d_at, from), side(c_at, d_at, to));
                if c_side * d_side >= 0.0 || a_side * b_side >= 0.0 {
                    continue;
                }
                let share = a_side / (a_side - b_side);
                let crossing = self.point(from.lerp(to, share), if share < 0.5 { a } else { b });
                on.push((share, crossing));
                there.push((c_side / (c_side - d_side), crossing));
            }
            if !there.is_empty() {
                there.sort_by(|a, b| a.0.total_cmp(&b.0));
                self.edges[number] = [c, c];
                self.ways[c].retain(|&way| way != d);
                self.ways[d].retain(|&way| way != c);
                let mut last = c;
                for next in there.iter().map(|&(_, point)| point).chain([d]) {
                    self.link(last, next);
                    last = next;
                }
            }
        }
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in on.windows(2) {
            self.link(pair[0].1, pair[1].1);
        }
    }

    /// The outlines of all parts of the net, without those that lie inside of
    /// another one.
    fn loops(&self) -> Vec<Vec<usize>> {
        let mut order: Vec<usize> = (0..self.points.len())
            .filter(|&point| !self.ways[point].is_empty())
            .collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (self.points[a], self.points[b]);
            a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
        });
        let mut seen = vec![false; self.points.len()];
        let mut on_walk = vec![usize::MAX; self.points.len()];
        let mut loops: Vec<Vec<usize>> = Vec::new();
        for start in order {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut next = vec![start];
            while let Some(at) = next.pop() {
                for &way in &self.ways[at] {
                    if !seen[way] {
                        seen[way] = true;
                        next.push(way);
                    }
                }
            }
            // A part that starts inside of an area found before lies in it.
            // The parts come by their first point from the left, so no later
            // part can lie around an earlier one.
            if is_inside(&loops, &self.points, self.points[start]) {
                continue;
            }
            // The walk goes both ways along a loose end. It comes back to the
            // point where the end begins, and what lies between has no area.
            let mut walk: Vec<usize> = Vec::new();
            for at in self.around(start) {
                let back = on_walk[at];
                if back != usize::MAX {
                    if walk.len() - back >= 3 {
                        loops.push(walk[back..].to_vec());
                    }
                    for &left in &walk[back + 1..] {
                        on_walk[left] = usize::MAX;
                    }
                    walk.truncate(back + 1);
                } else {
                    on_walk[at] = walk.len();
                    walk.push(at);
                }
            }
            for at in walk {
                on_walk[at] = usize::MAX;
            }
        }
        loops
    }

    /// The points on the way around the outside of the part that `start` is the
    /// leftmost point of. The outside stays on the right.
    fn around(&self, start: usize) -> Vec<usize> {
        let mut walk = vec![start];
        let mut back = DVec2::NEG_X;
        let mut came = usize::MAX;
        let mut first = usize::MAX;
        for _ in 0..self.edges.len() * 2 + 1 {
            let at = walk[walk.len() - 1];
            // The first edge to the left of the way back borders the outside.
            let turn = |to: usize| {
                if to == came {
                    return std::f64::consts::TAU;
                }
                let way = self.points[to] - self.points[at];
                let turn = back.perp_dot(way).atan2(back.dot(way));
                match turn <= 0.0 {
                    true => turn + std::f64::consts::TAU,
                    false => turn,
                }
            };
            let next = (self.ways[at].iter().copied()).min_by(|&a, &b| turn(a).total_cmp(&turn(b)));
            let Some(next) = next else { break };
            if at == start && next == first {
                break;
            }
            if walk.len() == 1 {
                first = next;
            }
            back = self.points[at] - self.points[next];
            came = at;
            walk.push(next);
        }
        walk
    }

    /// The open ends that no outline encloses.
    fn open_ends(&self, loops: &[Vec<usize>]) -> Vec<usize> {
        (0..self.points.len())
            .filter(|&point| self.ways[point].len() == 1)
            .filter(|&point| !is_inside(loops, &self.points, self.points[point]))
            .collect()
    }

    /// Joins each open end to the nearest edge, the shortest gaps first.
    fn bridge_gaps(&mut self, loops: &[Vec<usize>], reach: f64) {
        let mut ends: Vec<(f64, usize)> = (self.open_ends(loops).into_iter())
            .filter_map(|end| Some((self.nearest(end, reach)?.0, end)))
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, end) in ends {
            // An end before this one may have been joined to this one.
            if self.ways[end].len() != 1 {
                continue;
            }
            let Some((_, [c, d], at)) = self.nearest(end, reach) else {
                continue;
            };
            let near = |point: usize| self.points[point].distance(at);
            let corner = if near(c) < near(d) { c } else { d };
            let to = match near(corner) < SAME_M {
                true => corner,
                false => self.point(at, corner),
            };
            self.add(end, to);
        }
    }

    /// The nearest place on another edge that the open end `end` can be joined
    /// to, up to `reach` away, with how far away it is and its edge.
    fn nearest(&self, end: usize, reach: f64) -> Option<(f64, [usize; 2], DVec2)> {
        let ways = self.ways_from(end, reach * WAY_AROUND);
        let from = self.points[end];
        let mut best: Option<(f64, [usize; 2], DVec2)> = None;
        for &[c, d] in &self.edges {
            let (c_at, d_at) = (self.points[c], self.points[d]);
            let along = d_at - c_at;
            let share = (from - c_at).dot(along) / along.length_squared().max(1.0e-18);
            let at = c_at + along * share.clamp(0.0, 1.0);
            let far = at.distance(from);
            if c == d || far > best.map_or(reach, |(best, ..)| best) {
                continue;
            }
            let around = (ways[c] + c_at.distance(at)).min(ways[d] + d_at.distance(at));
            if around >= far * WAY_AROUND && around > 0.0 {
                best = Some((far, [c, d], at));
            }
        }
        best
    }

    /// How long the way along the edges is from `start` to each point, up to
    /// `most`.
    fn ways_from(&self, start: usize, most: f64) -> Vec<f64> {
        let mut ways = vec![f64::INFINITY; self.points.len()];
        ways[start] = 0.0;
        let mut open = vec![start];
        while let Some(first) =
            (0..open.len()).min_by(|&a, &b| ways[open[a]].total_cmp(&ways[open[b]]))
        {
            let at = open.swap_remove(first);
            for &to in &self.ways[at] {
                let way = ways[at] + self.points[at].distance(self.points[to]);
                if way < ways[to] && way <= most {
                    ways[to] = way;
                    open.push(to);
                }
            }
        }
        ways
    }

    /// Joins the open ends that are left in pairs, the nearest ones first. Two
    /// ends that lie far apart have to belong to the same sheet, and the line
    /// between them has to add an area worth closing.
    fn join_ends(&mut self, loops: &mut Vec<Vec<usize>>) {
        let ends = self.open_ends(loops);
        let mut pairs: Vec<(f64, [usize; 2])> = Vec::new();
        for (first, &a) in ends.iter().enumerate() {
            for &b in &ends[first + 1..] {
                let far = self.points[a].distance(self.points[b]);
                if far <= SHEET_GAP_M {
                    pairs.push((far, [a, b]));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (far, [a, b]) in pairs {
            let is_open = [a, b].iter().all(|&end| {
                self.ways[end].len() == 1 && !is_inside(loops, &self.points, self.points[end])
            });
            if !is_open {
                continue;
            }
            let ways = self.ways_from(a, f64::INFINITY);
            if ways[b] < far * 1.05 || (far > SHELL_GAP_M && ways[b].is_infinite()) {
                continue;
            }
            let before = (self.points.len(), self.ways.clone(), self.edges.clone());
            self.add(a, b);
            let closed = self.loops();
            let size = |loops: &[Vec<usize>]| -> f64 {
                loops.iter().map(|lp| area(lp, &self.points)).sum()
            };
            let is_worth = ways[b].is_infinite() || size(&closed) - size(loops) >= SHEET_AREA;
            if is_worth {
                *loops = closed;
            } else {
                self.points.truncate(before.0);
                self.near.truncate(before.0);
                (self.ways, self.edges) = (before.1, before.2);
            }
        }
    }
}

/// How many slits of the clothes of one body are closed at the most, and how many
/// places are tried for each one.
const SLITS: usize = 6;
const TRIES: usize = 8;

impl Net {
    /// Closes the clothes around the points `skin` of the body where only a slit
    /// is open.
    ///
    /// The two halves of a coat lie on each other in front. Each of them is closed
    /// by itself, so there is no open end, and the outline would run through the
    /// slit and around the inner side of the coat. Two places of the outline that
    /// lie across a slit are joined when skin without clothes lies behind it. The
    /// opening between two legs has none, so it stays.
    fn close_slits(&mut self, loops: &mut Vec<Vec<usize>>, skin: &[usize]) {
        let bare = |net: &Self, loops: &[Vec<usize>]| -> Vec<DVec2> {
            (skin.iter().map(|&point| net.points[point]))
                .filter(|&at| !is_inside(loops, &net.points, at))
                .collect()
        };
        let mut open = bare(self, loops);
        // A few points beside a hem are no opening.
        let few = skin.len() / 50;
        if open.len() <= few {
            return;
        }
        let before = (self.points.len(), self.ways.clone(), self.edges.clone());
        let mut is_closed = false;
        self.join_parts();
        for _ in 0..SLITS {
            let Some([a, b]) = self.slit(&open) else {
                break;
            };
            is_closed = true;
            self.add(a, b);
            *loops = self.loops();
            open = bare(self, loops);
            if open.len() <= few {
                break;
            }
        }
        if !is_closed {
            self.points.truncate(before.0);
            self.near.truncate(before.0);
            (self.ways, self.edges) = (before.1, before.2);
        }
    }

    /// Pairs of `of` that lie less than `GAP_M` apart, the nearest ones first. The
    /// numbers are places in `of`.
    fn pairs(&self, of: &[usize]) -> Vec<(f64, [usize; 2])> {
        let cell = |at: DVec2| ((at.x / GAP_M).floor() as i64, (at.y / GAP_M).floor() as i64);
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (place, &point) in of.iter().enumerate() {
            cells
                .entry(cell(self.points[point]))
                .or_default()
                .push(place);
        }
        let mut pairs = Vec::new();
        for (place, &point) in of.iter().enumerate() {
            let (x, y) = cell(self.points[point]);
            for near in (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y))) {
                for &other in cells.get(&near).map_or(&[][..], Vec::as_slice) {
                    let far = self.points[point].distance(self.points[of[other]]);
                    if other > place && far <= GAP_M {
                        pairs.push((far, [place, other]));
                    }
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        pairs
    }

    /// Joins parts of the net that nothing joins yet and that lie near to each
    /// other. One line between two parts closes no area.
    fn join_parts(&mut self) {
        let used: Vec<usize> = (0..self.points.len())
            .filter(|&point| !self.ways[point].is_empty())
            .collect();
        let mut part = vec![usize::MAX; self.points.len()];
        for &start in &used {
            if part[start] != usize::MAX {
                continue;
            }
            part[start] = start;
            let mut next = vec![start];
            while let Some(at) = next.pop() {
                for &way in &self.ways[at] {
                    if part[way] == usize::MAX {
                        part[way] = start;
                        next.push(way);
                    }
                }
            }
        }
        let mut lines = Vec::new();
        for (_, pair) in self.pairs(&used) {
            let [a, b] = pair.map(|place| used[place]);
            let (own, other) = (part[a], part[b]);
            if own != other {
                lines.push([a, b]);
                for of in part.iter_mut().filter(|of| **of == other) {
                    *of = own;
                }
            }
        }
        for [a, b] in lines {
            self.add(a, b);
        }
    }

    /// The two points across the slit that most area lies behind, when some of
    /// `open` lies there too.
    fn slit(&self, open: &[DVec2]) -> Option<[usize; 2]> {
        let mut starts: Vec<usize> = (0..self.points.len())
            .filter(|&point| !self.ways[point].is_empty())
            .collect();
        starts.sort_by(|&a, &b| {
            let (a, b) = (self.points[a], self.points[b]);
            a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
        });
        let mut seen = vec![false; self.points.len()];
        let mut found: Vec<(f64, Vec<usize>)> = Vec::new();
        for start in starts {
            if seen[start] {
                continue;
            }
            let walk = self.around(start);
            let mut next = vec![start];
            seen[start] = true;
            while let Some(at) = next.pop() {
                for &way in &self.ways[at] {
                    if !seen[way] {
                        seen[way] = true;
                        next.push(way);
                    }
                }
            }
            // The area left of the walk from its start to each of its points.
            let first = self.points[start];
            let mut swept = vec![0.0; walk.len()];
            for at in 1..walk.len() {
                let [a, b] = [walk[at - 1], walk[at]].map(|point| self.points[point] - first);
                swept[at] = swept[at - 1] + a.perp_dot(b) / 2.0;
            }
            for (_, [from, to]) in self.pairs(&walk) {
                let [a, b] = [from, to].map(|place| self.points[walk[place]] - first);
                // The outside lies on the right, so an opening counts as less
                // than nothing.
                let behind = -(swept[to] - swept[from] + b.perp_dot(a) / 2.0);
                if behind >= SHEET_AREA {
                    found.push((behind, walk[from..=to].to_vec()));
                }
            }
            found.sort_by(|a, b| b.0.total_cmp(&a.0));
            found.truncate(TRIES);
        }
        (found.into_iter())
            .find(|(_, line)| {
                let line = std::slice::from_ref(line);
                open.iter().any(|&at| is_inside(line, &self.points, at))
            })
            .map(|(_, line)| [line[0], line[line.len() - 1]])
    }
}

/// A run of edges outside of every outline, as far as it lies beside the body.
type Run = Vec<(f64, usize)>;

impl Net {
    /// Closes the strips between the body and the clothes that stand off from it.
    ///
    /// The cloth of a belly can run from one plate to the next one. The plates are
    /// closed, so the cloth has no open end, but nothing joins it to the skin
    /// behind it. The first and the last point of such a run that are near enough
    /// to the largest outline are joined to it.
    fn join_runs(&mut self, loops: &mut Vec<Vec<usize>>) {
        for run in self.runs(loops) {
            let size = |net: &Self, loops: &[Vec<usize>]| -> f64 {
                loops.iter().map(|line| area(line, &net.points)).sum()
            };
            let Some(body) = (loops.iter())
                .max_by(|a, b| area(a, &self.points).total_cmp(&area(b, &self.points)))
                .cloned()
            else {
                return;
            };
            let beside = |&(way, point): &(f64, usize)| {
                let (far, side, at) = self.beside(&body, point)?;
                (far <= SHELL_GAP_M).then_some((way, point, far, side, at))
            };
            let near: Vec<_> = run.iter().filter_map(beside).collect();
            let ends = [
                near.iter().min_by(|a, b| a.0.total_cmp(&b.0)),
                near.iter().max_by(|a, b| a.0.total_cmp(&b.0)),
            ];
            let before = (self.points.len(), self.ways.clone(), self.edges.clone());
            for &(_, point, far, [c, d], at) in ends.into_iter().flatten() {
                if far < SAME_M {
                    continue;
                }
                let from = |point: usize| self.points[point].distance(at);
                let corner = if from(c) < from(d) { c } else { d };
                let to = match from(corner) < SAME_M {
                    true => corner,
                    false => self.point(at, corner),
                };
                self.add(point, to);
            }
            let closed = self.loops();
            if size(self, &closed) - size(self, loops) >= SHEET_AREA {
                *loops = closed;
            } else {
                self.points.truncate(before.0);
                self.near.truncate(before.0);
                (self.ways, self.edges) = (before.1, before.2);
            }
        }
    }

    /// The runs of edges that no outline has or encloses. Each point comes with
    /// how far along the run it lies from one of its ends.
    fn runs(&self, loops: &[Vec<usize>]) -> Vec<Run> {
        let key = |a: usize, b: usize| (a.min(b), a.max(b));
        let on: HashSet<(usize, usize)> = (loops.iter())
            .flat_map(|line| {
                (0..line.len()).map(move |at| key(line[at], line[(at + 1) % line.len()]))
            })
            .collect();
        let mut bare: HashMap<usize, Vec<usize>> = HashMap::new();
        for &[a, b] in &self.edges {
            let middle = (self.points[a] + self.points[b]) / 2.0;
            if a != b && !on.contains(&key(a, b)) && !is_inside(loops, &self.points, middle) {
                bare.entry(a).or_default().push(b);
                bare.entry(b).or_default().push(a);
            }
        }
        let mut starts: Vec<usize> = bare.keys().copied().collect();
        // The ends of the runs come first. A run without an end is a ring.
        starts.sort_by_key(|point| (bare[point].len() != 1, *point));
        let mut seen: HashSet<usize> = HashSet::new();
        let mut runs = Vec::new();
        for start in starts {
            if !seen.insert(start) {
                continue;
            }
            let mut run: Run = vec![(0.0, start)];
            let mut next = 0;
            while let Some(&(way, at)) = run.get(next) {
                next += 1;
                for &to in &bare[&at] {
                    if seen.insert(to) {
                        run.push((way + self.points[at].distance(self.points[to]), to));
                    }
                }
            }
            runs.push(run);
        }
        runs
    }

    /// The place on the line `body` that lies nearest to `point`: how far away it
    /// is, the edge that it is on, and the place itself.
    fn beside(&self, body: &[usize], point: usize) -> Option<(f64, [usize; 2], DVec2)> {
        let from = self.points[point];
        (0..body.len())
            .map(|at| {
                let side = [body[at], body[(at + 1) % body.len()]];
                let [c, d] = side.map(|end| self.points[end]);
                let along = d - c;
                let share = (from - c).dot(along) / along.length_squared().max(1.0e-18);
                let place = c + along * share.clamp(0.0, 1.0);
                (place.distance(from), side, place)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }
}

/// The area inside of a line that runs to the left around it.
fn area(line: &[usize], points: &[DVec2]) -> f64 {
    let first = points[line[0]];
    (line.windows(2))
        .map(|pair| (points[pair[0]] - first).perp_dot(points[pair[1]] - first))
        .sum::<f64>()
        / 2.0
}

fn is_inside(loops: &[Vec<usize>], points: &[DVec2], at: DVec2) -> bool {
    loops.iter().any(|line| {
        let mut within = false;
        let mut last = points[line[line.len() - 1]];
        for &next in line {
            let next = points[next];
            if (last.y > at.y) != (next.y > at.y)
                && at.x < last.x + (next.x - last.x) * (at.y - last.y) / (next.y - last.y)
            {
                within = !within;
            }
            last = next;
        }
        within
    })
}
