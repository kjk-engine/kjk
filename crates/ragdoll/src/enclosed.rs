//! The closed ends of the clothes in a cut through the whole body.
//!
//! The clothes are many open sheets that lie over each other, and some of them
//! stand off from the skin. This triangulates the edges that a cut leaves, and
//! takes away every triangle that the open air reaches from outside. An edge
//! stops the air, and so does a gap that is too narrow to be an opening. What
//! is left is what the edges enclose, so an end has no hole, and each of its
//! corners lies on an edge.

use std::collections::HashMap;

use glam::{DVec2, Vec2};
use spade::handles::{DirectedEdgeHandle, FixedVertexHandle};
use spade::{ConstrainedDelaunayTriangulation, HasPosition, Point2, Triangulation as _};

use crate::Group;

/// How wide a gap between two edges may be that the end closes.
const GAP_M: f64 = 0.022;
/// How far the end of a sheet may stand off from the next edge.
const SHELL_GAP_M: f64 = 0.085;
/// The same between an arm and the trunk, or between two legs. Both move on
/// their own, so only what touches is closed.
const LIMB_GAP_M: f64 = 0.002;

/// Two corners that are nearer to each other than this are one corner.
const SAME_PLACE_M: f64 = 1e-7;

/// The points in the plane of a cut.
#[derive(Default)]
pub(crate) struct Points {
    pub(crate) at: Vec<Vec2>,
    /// The arm or the leg that each point moves with.
    pub(crate) limb: Vec<Group>,
    /// The number of the point of a mesh next to each one. Where two edges
    /// cross, there is a point that no mesh has.
    pub(crate) near: Vec<usize>,
}

struct Corner {
    at: Point2<f64>,
    /// The number of the point, or of the nearest end of the edge where two
    /// edges cross.
    number: usize,
    is_crossing: bool,
    /// Whether a sheet ends here.
    is_open: bool,
}

impl HasPosition for Corner {
    type Scalar = f64;
    fn position(&self) -> Point2<f64> {
        self.at
    }
}

type Net = ConstrainedDelaunayTriangulation<Corner>;
type Way<'a> = DirectedEdgeHandle<'a, Corner, (), spade::CdtEdge<()>, ()>;

/// How many crossings one edge may have. Rounding could otherwise split the same
/// two edges without an end.
const MOST_CROSSINGS: usize = 2000;

/// Joins two corners with an edge. Where it crosses an edge that is there
/// already, both get a corner.
///
/// `add_constraint_and_split` does the same, but it panics when a crossing lies so
/// near to a corner that rounding puts it on the wrong side.
fn join(net: &mut Net, from: FixedVertexHandle, to: FixedVertexHandle) {
    let mut left = vec![[from, to]];
    for _ in 0..MOST_CROSSINGS {
        let Some([a, b]) = left.pop() else {
            return;
        };
        if a == b {
            continue;
        }
        let crossed = net.get_conflicting_edges_between_vertices(a, b).next();
        let Some((edge, [c, d])) = crossed.map(|edge| {
            (
                edge.fix().as_undirected(),
                edge.vertices().map(|end| end.fix()),
            )
        }) else {
            net.try_add_constraint(a, b);
            continue;
        };
        let place = |corner: FixedVertexHandle| {
            let at = net.vertex(corner).position();
            DVec2::new(at.x, at.y)
        };
        let [at_a, at_b, at_c, at_d] = [a, b, c, d].map(place);
        let (along, other) = (at_b - at_a, at_d - at_c);
        let share = (at_c - at_a).perp_dot(other) / along.perp_dot(other);
        let at = at_a + along * share;
        if !at.is_finite() {
            continue;
        }
        let near = [(a, at_a), (b, at_b), (c, at_c), (d, at_d)]
            .map(|(end, place)| (end, place.distance_squared(at)))
            .into_iter()
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((nearest, away)) = near else {
            continue;
        };
        let at = Point2::new(at.x, at.y);
        let known = (away < SAME_PLACE_M * SAME_PLACE_M).then_some(nearest);
        let known = known.or_else(|| net.locate_vertex(at).map(|corner| corner.fix()));
        net.remove_constraint_edge(edge);
        let middle = known.map_or_else(
            || {
                net.insert(Corner {
                    at,
                    number: net.vertex(nearest).data().number,
                    is_crossing: true,
                    is_open: false,
                })
            },
            Ok,
        );
        if let Ok(middle) = middle {
            left.extend([[a, middle], [middle, b], [c, middle], [middle, d]]);
        }
    }
}

impl Points {
    /// The lines around everything that `cloth` and `skin` enclose together, to
    /// the left around each area. An edge joins two points, and its direction does
    /// not matter. Skin without clothes around it is left out.
    pub(crate) fn enclosed(
        &mut self,
        cloth: &[[usize; 2]],
        skin: &[[usize; 2]],
    ) -> Vec<Vec<usize>> {
        let mut ends: HashMap<usize, Vec<usize>> = HashMap::new();
        for &[a, b] in cloth.iter().filter(|[a, b]| a != b) {
            for (from, to) in [(a, b), (b, a)] {
                let ways = ends.entry(from).or_default();
                if !ways.contains(&to) {
                    ways.push(to);
                }
            }
        }
        let mut net = Net::new();
        let mut known: HashMap<usize, FixedVertexHandle> = HashMap::new();
        let mut corners: Vec<usize> = cloth.iter().chain(skin).flatten().copied().collect();
        corners.sort_unstable();
        corners.dedup();
        for number in corners {
            let at = self.at[number].as_dvec2();
            let corner = Corner {
                at: Point2::new(at.x, at.y),
                number,
                is_crossing: false,
                is_open: ends.get(&number).is_some_and(|ways| ways.len() == 1),
            };
            if let Ok(handle) = net.insert(corner) {
                known.insert(number, handle);
            }
        }
        for &[a, b] in cloth.iter().chain(skin) {
            let (Some(&from), Some(&to)) = (known.get(&a), known.get(&b)) else {
                continue;
            };
            join(&mut net, from, to);
        }
        if net.num_inner_faces() == 0 {
            return Vec::new();
        }

        // The numbers of the places where edges cross.
        let numbers: Vec<usize> = (net.vertices())
            .map(|corner| {
                let Corner { at, number, .. } = *corner.data();
                if !corner.data().is_crossing {
                    return number;
                }
                self.at.push(Vec2::new(at.x as f32, at.y as f32));
                self.limb.push(self.limb[number]);
                self.near.push(self.near[number]);
                self.at.len() - 1
            })
            .collect();
        let number = |corner: FixedVertexHandle| numbers[corner.index()];

        // The air comes in from outside.
        let is_gap = |way: &Way| {
            if way.is_constraint_edge() {
                return false;
            }
            let (from, to) = (way.from(), way.to());
            let is_open = from.data().is_open || to.data().is_open;
            let most = match self.limb[number(from.fix())] == self.limb[number(to.fix())] {
                false => LIMB_GAP_M,
                true if is_open => SHELL_GAP_M,
                true => GAP_M,
            };
            way.length_2() > most * most
        };
        let mut is_air = vec![false; net.num_all_faces()];
        let outside = net.outer_face();
        is_air[outside.index()] = true;
        let mut next: Vec<Way> = (net.convex_hull())
            .flat_map(|way| [way, way.rev()])
            .collect();
        while let Some(way) = next.pop() {
            let face = way.face();
            if is_air[face.index()] || !is_gap(&way) {
                continue;
            }
            is_air[face.index()] = true;
            next.extend([way.next().rev(), way.prev().rev()]);
        }

        // The lines between what is left and the air.
        let is_line = |way: &Way| !is_air[way.face().index()] && is_air[way.rev().face().index()];
        let mut seen = vec![false; net.num_directed_edges()];
        let mut loops = Vec::new();
        for start in net.directed_edges().filter(is_line) {
            if seen[start.fix().index()] {
                continue;
            }
            let mut walk: Vec<usize> = Vec::new();
            let mut on_walk: HashMap<usize, usize> = HashMap::new();
            let mut way = start;
            while !std::mem::replace(&mut seen[way.fix().index()], true) {
                let at = number(way.from().fix());
                if let Some(back) = on_walk.insert(at, walk.len()) {
                    // The area hangs together by one point here.
                    for left in &walk[back + 1..] {
                        on_walk.remove(left);
                    }
                    loops.push(walk[back..].to_vec());
                    walk.truncate(back);
                    on_walk.insert(at, walk.len());
                }
                walk.push(at);
                // The next edge around the same corner of the area.
                let mut turn = way.next();
                while !is_line(&turn) {
                    turn = turn.rev().next();
                }
                way = turn;
            }
            loops.push(walk);
        }
        loops.retain(|line| {
            line.len() >= 3
                && line
                    .iter()
                    .any(|&point| ends.contains_key(&self.near[point]))
        });
        loops
    }
}
