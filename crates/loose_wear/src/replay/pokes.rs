//! The legs and boots poking through the robe (`Pokes`).

use std::collections::HashMap;

use asset_odyssey::model::ModelIr;
use glam::Vec3;

use super::{Mesh, Topology, crosses};

/// The side of a cell of the grid that finds the robe triangles near a
/// segment (metres).
const CELL: f32 = 0.05;
/// How far out from a leg vertex the robe is looked for (metres). A cape
/// over the leg robe still hides the vertex.
const OUT: f32 = 0.6;
/// The least distance of a leg vertex from its leg's line that it is
/// measured at (metres).
const OFF_LINE: f32 = 0.002;

/// The drawn leg and boot vertices of every measured mesh: those that a
/// leg's bones carry by half or more and the moved bones by less than
/// half, and that the robe covers at rest, with no robe between them and
/// the leg's line. A belt's strap drawn over the robe is not a leg vertex. A leg vertex pokes through the robe when the robe lies between it
/// and its leg's line, from the hip to the knee and the ankle, while no
/// robe lies farther out on the same line. The robe covers it from the
/// line's side, and the vertex is seen from outside. A shin out below the
/// hem has no robe between it and the line, so it is not counted.
pub(super) struct Pokes {
    /// Each leg vertex: its mesh, its number, and its leg, by its place in
    /// the legs' nodes.
    vertices: Vec<(usize, usize, usize)>,
}

/// One leg vertex that pokes through the robe in a frame: its mesh, its
/// number, where it is, and the point of its leg's line nearest to it.
pub(super) struct Poke {
    pub(super) mesh: usize,
    pub(super) vertex: usize,
    pub(super) at: Vec3,
    pub(super) on_line: Vec3,
    /// The robe triangle nearest to the vertex between it and the line, by
    /// its number in `Topology::triangles`.
    pub(super) triangle: usize,
}

impl Pokes {
    /// The leg vertices of `meshes`. `legs` is each leg's nodes, every node
    /// under its hip. `at` places the meshes at rest, and `lines` is each
    /// leg's hip, knee and ankle at rest.
    pub(super) fn new(
        ir: &ModelIr,
        (meshes, topology): (&[Option<Mesh>], &Topology),
        legs: &[Vec<usize>],
        (at, lines): (&[Vec<Vec3>], &[[Vec3; 3]]),
    ) -> Pokes {
        let mut vertices = Vec::new();
        for (index, (mesh, ir_mesh)) in meshes.iter().zip(&ir.meshes).enumerate() {
            let (Some(mesh), Some(skin)) = (mesh, ir_mesh.skin.as_ref()) else {
                continue;
            };
            for v in 0..ir_mesh.positions.len() {
                if mesh.loose[v] >= 0.5 {
                    continue;
                }
                let carried = |nodes: &[usize]| {
                    (skin.vertex_joints[v].iter().zip(&skin.vertex_weights[v]))
                        .filter(|&(&slot, _)| {
                            (skin.joints.get(usize::from(slot)))
                                .is_some_and(|node| nodes.contains(node))
                        })
                        .map(|(_, &weight)| weight)
                        .sum::<f32>()
                };
                let shares: Vec<f32> = legs.iter().map(|nodes| carried(nodes)).collect();
                let Some(leg) = (0..legs.len()).max_by(|&a, &b| shares[a].total_cmp(&shares[b]))
                else {
                    continue;
                };
                if shares[leg] >= 0.5 {
                    vertices.push((index, v, leg));
                }
            }
        }
        let robe = topology.robe(at);
        let grid = Grid::new(&robe);
        vertices.retain(|&(mesh, vertex, leg)| {
            let (Some(&p), Some(line)) = (at[mesh].get(vertex), lines.get(leg)) else {
                return false;
            };
            let Some(way) = (p - nearest_on_line(p, line)).try_normalize() else {
                return false;
            };
            let on_line = nearest_on_line(p, line);
            let meets = |from: Vec3, to: Vec3| {
                let mut found = false;
                grid.along(from, to, |t| {
                    found = found
                        || (!owns(topology, t, (mesh, vertex)) && crosses(from, to, &robe[t]));
                });
                found
            };
            meets(p, p + way * OUT) && !meets(on_line, p)
        });
        Pokes { vertices }
    }

    /// The leg of the leg vertex `vertex` of mesh `mesh`.
    pub(super) fn leg_of(&self, mesh: usize, vertex: usize) -> Option<usize> {
        (self.vertices.iter())
            .find(|&&(m, v, _)| m == mesh && v == vertex)
            .map(|&(.., leg)| leg)
    }

    /// The leg vertices that poke through the robe where `at` places the
    /// meshes. `lines` is each leg's hip, knee and ankle.
    pub(super) fn poking(
        &self,
        topology: &Topology,
        at: &[Vec<Vec3>],
        lines: &[[Vec3; 3]],
    ) -> Vec<Poke> {
        let robe = topology.robe(at);
        if robe.is_empty() {
            return Vec::new();
        }
        let grid = Grid::new(&robe);
        let mut seen = vec![0u32; robe.len()];
        let mut stamp = 0u32;
        let mut pokes = Vec::new();
        for &(mesh, vertex, leg) in &self.vertices {
            let (Some(&p), Some(line)) = (at[mesh].get(vertex), lines.get(leg)) else {
                continue;
            };
            let on_line = nearest_on_line(p, line);
            let off = p - on_line;
            let Some(way) = off.try_normalize() else {
                continue;
            };
            if off.length() < OFF_LINE {
                continue;
            }
            let own = |t: usize| owns(topology, t, (mesh, vertex));
            let mut nearest = |from: Vec3, to: Vec3| {
                stamp += 1;
                let mut found: Option<(usize, f32)> = None;
                grid.along(from, to, |t| {
                    if seen[t] == stamp {
                        return;
                    }
                    seen[t] = stamp;
                    if own(t) {
                        return;
                    }
                    if let Some(share) = hit(from, to, &robe[t])
                        && found.is_none_or(|(_, best)| share > best)
                    {
                        found = Some((t, share));
                    }
                });
                found.map(|(t, _)| t)
            };
            if let Some(triangle) = nearest(on_line, p)
                && nearest(p, p + way * OUT).is_none()
            {
                pokes.push(Poke {
                    mesh,
                    vertex,
                    at: p,
                    on_line,
                    triangle,
                });
            }
        }
        pokes
    }
}

/// Whether robe triangle `t` has the vertex `vertex` of mesh `mesh` as a
/// corner.
fn owns(topology: &Topology, t: usize, (mesh, vertex): (usize, usize)) -> bool {
    let (m, corners) = topology.triangles[t];
    m == mesh && corners.contains(&vertex)
}

/// The point nearest to `p` on the line from the hip through the knee to
/// the ankle.
fn nearest_on_line(p: Vec3, [hip, knee, ankle]: &[Vec3; 3]) -> Vec3 {
    let a = ragdoll::closest_on_segment(p, *hip, *knee);
    let b = ragdoll::closest_on_segment(p, *knee, *ankle);
    match p.distance_squared(a) <= p.distance_squared(b) {
        true => a,
        false => b,
    }
}

/// The robe's triangles by the cells of a grid that their bounds touch.
struct Grid {
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl Grid {
    fn new(robe: &[[Vec3; 3]]) -> Grid {
        let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (index, t) in robe.iter().enumerate() {
            let low = cell_of(t[0].min(t[1]).min(t[2]));
            let high = cell_of(t[0].max(t[1]).max(t[2]));
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        cells.entry([x, y, z]).or_default().push(index as u32);
                    }
                }
            }
        }
        Grid { cells }
    }

    /// Each triangle in the cells that the segment `from`..`to` passes
    /// through, and in their neighbours, some more than once.
    fn along(&self, from: Vec3, to: Vec3, mut each: impl FnMut(usize)) {
        let steps = ((from.distance(to) / (CELL / 2.0)).ceil() as usize).max(1);
        let mut last = None;
        for step in 0..=steps {
            let cell = cell_of(from.lerp(to, step as f32 / steps as f32));
            if last == Some(cell) {
                continue;
            }
            last = Some(cell);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let key = [cell[0] + dx, cell[1] + dy, cell[2] + dz];
                        for &t in self.cells.get(&key).into_iter().flatten() {
                            each(t as usize);
                        }
                    }
                }
            }
        }
    }
}

fn cell_of(p: Vec3) -> [i32; 3] {
    (p / CELL).floor().as_ivec3().to_array()
}

/// How far the robe lies from the leg vertex `vertex` of mesh `mesh`,
/// where `at` places the meshes: the nearest robe crossing toward its leg's
/// line (negative), or else the nearest outward (metres). A debugging aid.
pub(super) fn gap(
    topology: &Topology,
    at: &[Vec<Vec3>],
    line: &[Vec3; 3],
    (mesh, vertex): (usize, usize),
) -> Option<f32> {
    let p = *at[mesh].get(vertex)?;
    let on_line = nearest_on_line(p, line);
    let way = (p - on_line).try_normalize()?;
    let robe = topology.robe(at);
    let along = |from: Vec3, to: Vec3| {
        (robe.iter().enumerate())
            .filter(|&(t, _)| !owns(topology, t, (mesh, vertex)))
            .filter_map(|(_, t)| hit(from, to, t))
            .map(|share| from.distance(to) * share)
            .fold(None, |best: Option<f32>, d| {
                Some(best.map_or(d, |b| b.min(d)))
            })
    };
    along(p, on_line)
        .map(|d| -d)
        .or_else(|| along(p, p + way * OUT))
}

/// The share of the way from `p` to `q` where the segment meets `t`.
fn hit(p: Vec3, q: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    let [a, b, c] = *t;
    let normal = (b - a).cross(c - a);
    let (dp, dq) = ((p - a).dot(normal), (q - a).dot(normal));
    if dp * dq > 0.0 || dp == dq {
        return None;
    }
    crosses(p, q, t).then(|| dp / (dp - dq))
}

/// How far below which a particle's distance from a leg's axis counts as
/// sunk inside the radius it keeps (metres).
const SUNK: f32 = 0.002;

/// Why a leg vertex pokes through the robe (`cause`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Cause {
    /// A corner of the robe triangle keeps less than its contact's radius
    /// and less than the vertex's distance from the axis, because its
    /// skinned place lies closer to the leg (`Contact::now`).
    SkinnedInside,
    /// Every corner of the robe triangle keeps a radius beyond the vertex,
    /// and the vertex comes through the triangle's middle.
    BetweenCorners,
    /// The clips' own skin has no robe over the vertex either, as at an
    /// opening of the robe.
    Opening,
    /// A corner of the robe triangle lies inside the radius it keeps now.
    CornerSunk,
    /// The clips' own skin lays the robe inside the leg too, and only
    /// another garment farther out hides the vertex there.
    HiddenInSkin,
    /// A corner keeps less than the fitted radius and less than the
    /// vertex's distance from the axis, because it rests that close to the
    /// axis (`INSIDE_MARGIN`).
    RestInside,
    /// The vertex lies farther from a corner's capsule axis than the fitted
    /// radius there: the fit does not take it in.
    PastTheFit,
}

/// Why `poke` pokes through the robe where `at` places the meshes, against
/// the clips' own skin `skin`. `line` is its leg's hip, knee and ankle.
/// `hold` gives how a vertex's particle keeps off the legs, against the
/// poking vertex (`loose::Cloth::leg_hold`).
pub(super) fn cause(
    topology: &Topology,
    skin: &[Vec<Vec3>],
    line: &[Vec3; 3],
    poke: &Poke,
    hold: impl Fn(usize, usize, Vec3) -> Option<[f32; 5]>,
) -> Cause {
    match gap(topology, skin, line, (poke.mesh, poke.vertex)) {
        None => return Cause::Opening,
        Some(gap) if gap < 0.0 => return Cause::HiddenInSkin,
        Some(_) => {}
    }
    let (mesh, corners) = topology.triangles[poke.triangle];
    let holds: Vec<[f32; 5]> = (corners.iter())
        .filter_map(|&v| hold(mesh, v, poke.at))
        .collect();
    if holds.iter().any(|&[_, _, now, at, _]| at < now - SUNK) {
        Cause::CornerSunk
    } else if holds
        .iter()
        .any(|&[_, full, now, _, plate]| now < full - SUNK && now < plate)
    {
        Cause::SkinnedInside
    } else if holds
        .iter()
        .any(|&[fitted, full, _, _, plate]| full < fitted - SUNK && full < plate)
    {
        Cause::RestInside
    } else if holds.iter().any(|&[fitted, _, _, _, plate]| fitted < plate) {
        Cause::PastTheFit
    } else {
        Cause::BetweenCorners
    }
}
