//! How a mask lies on the head of a hero.
//!
//! The faces of two heroes differ by up to a centimetre, and their hair can
//! reach farther out than a mask does. Two things happen to a hero head
//! (`docs/HERO-CHARACTERS-PLAN.md`) that wears a mask:
//!
//! - A mask whose settings file has `[wear] face_gap` moves forward or back
//!   until its nearest place is that far from the skin (`offset`).
//! - Hair that would come through the mask is pressed against the head
//!   (`wear`). The hair beside the mask rises from its edge as hair does beside
//!   the band of a pair of headphones. All other hair stays as it is.
//!
//! The heads of the original games have none of the parts that this file looks
//! for, so nothing changes on them.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher};

use asset_odyssey::hooks;
use asset_odyssey::model::{MADE, MeshIr, ModelIr};
use bevy::math::{Mat4, Vec3};
use bevy::platform::hash::FixedHasher;
use vfs::resolver::Resolver;

use crate::remade::Kept;
use crate::scene::to_mat4;

/// What the names of the nodes of a hero head start with, for the skin and for
/// the parts of the hair.
const SKIN: &str = "hd_face";
const HAIR: [&str; 4] = ["hd_hair", "hd_loose", "hd_gold", "hd_beard"];

/// The front of the face is measured on squares of this size, in metres, up to
/// this far to each side of the hook, below it and above it.
const SQUARE: f32 = 0.002;
const FRONT: (f32, f32, f32) = (0.080, 0.110, 0.090);

/// Only the parts of a mask that lie no farther behind the hook than this lie in
/// front of the face, in metres. The bands at the sides lie farther back.
const BEHIND: f32 = 0.060;

/// This share of the squares may lie nearer to the skin than the wanted gap,
/// because a single screw does not hold a mask off the face.
const NEARER: f32 = 0.003;

/// The distances between the mask and the skin that count, in metres.
const GAPS: std::ops::Range<f32> = -0.020..0.060;

/// A mask moves by at most this much, in metres.
const MOST: f32 = 0.010;

/// The hair is measured in the directions of the corners of a cube that has this
/// many squares along each edge. Two directions are then about 5 mm apart on the
/// surface of a head.
const SIDE: usize = 32;
const CORNERS: usize = SIDE + 1;
const DIRECTIONS: usize = 6 * CORNERS * CORNERS;

/// The hair stays this far below the inner side of the mask, and at least this
/// far above the skin, in metres.
const UNDER_MASK: f32 = 0.0015;
const OVER_SKIN: f32 = 0.0005;

/// A mask may lie this deep in the skin and still cover the hair, in metres.
const IN_SKIN: f32 = 0.003;

/// Beside the mask, the hair may rise by `RISE` metres for each metre from its
/// edge, and faster farther away. At `REACH` metres the mask has no effect.
const RISE: f32 = 0.8;
const REACH: f32 = 0.050;

/// The height of the hair falls by at most this much for each metre along the
/// head. The hair is pressed evenly then, and not strand by strand.
const EVEN: f32 = 1.5;

/// More than the radius of any head with its hair, in metres. A much larger
/// number would make the values between two directions inexact.
const FAR: f32 = 1.0;

/// How many heads under a mask stay in memory.
const HEADS_KEPT: usize = 12;

static HEADS: Kept<Option<ModelIr>> = Kept::new(HEADS_KEPT);

fn part_of(ir: &ModelIr, mesh: &MeshIr, names: &[&str]) -> bool {
    let node = &ir.nodes[mesh.node].name;
    (names.iter())
        .any(|name| (node.get(..name.len())).is_some_and(|start| start.eq_ignore_ascii_case(name)))
}

/// Triangles in the space of the hook, in metres. X points to the left side of
/// the character, Y forward out of the face, and Z up.
#[derive(Default)]
struct Shell {
    points: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

impl Shell {
    fn add(&mut self, mesh: &MeshIr, place: Mat4) {
        let first = self.points.len() as u32;
        let points = mesh.positions.iter();
        self.points
            .extend(points.map(|point| place.transform_point3(Vec3::from_array(*point))));
        let triangles = mesh.indices.as_chunks::<3>().0.iter();
        self.triangles
            .extend(triangles.map(|corners| corners.map(|corner| first + corner)));
    }

    /// The skin of the head `ir`.
    fn skin(ir: &ModelIr, from_model: Mat4) -> Self {
        let mut shell = Self::default();
        for mesh in ir.meshes.iter().filter(|mesh| part_of(ir, mesh, &[SKIN])) {
            shell.add(mesh, from_model * to_mat4(&ir.nodes[mesh.node].world));
        }
        shell
    }

    /// The mask `ir`, which hangs on the hook as it is.
    fn mask(ir: &ModelIr) -> Self {
        let mut shell = Self::default();
        for mesh in &ir.meshes {
            shell.add(mesh, to_mat4(&ir.nodes[mesh.node].world));
        }
        shell
    }

    fn corners(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        (self.triangles.iter()).map(|corners| corners.map(|at| self.points[at as usize]))
    }

    fn sum(&self, sum: &mut impl Hasher) {
        for number in self.points.iter().flat_map(|point| point.to_array()) {
            sum.write_u32(number.to_bits());
        }
        sum.write_usize(self.triangles.len());
    }
}

/// The part of a triangle that lies at the place `at` of the plane of its first
/// two coordinates, as the shares of the three corners. None outside of it.
fn shares(corners: [Vec3; 3], at: [f32; 2]) -> Option<[f32; 3]> {
    let [a, b, c] = corners.map(|corner| [corner.x - at[0], corner.y - at[1]]);
    let cross = |p: [f32; 2], q: [f32; 2]| p[0] * q[1] - p[1] * q[0];
    let parts = [cross(b, c), cross(c, a), cross(a, b)];
    let all: f32 = parts.iter().sum();
    let inside = parts.iter().all(|part| *part >= 0.0) || parts.iter().all(|part| *part <= 0.0);
    (inside && all.abs() > 1e-9).then(|| parts.map(|part| part / all))
}

/// The squares from `low` to `high`, as numbers of a row with `count` places.
fn between(low: f32, high: f32, count: usize) -> std::ops::Range<usize> {
    let first = low.ceil().clamp(0.0, count as f32) as usize;
    let last = (high.floor() + 1.0).clamp(0.0, count as f32) as usize;
    first..last.max(first)
}

/// How far forward a shell reaches at each square in front of the face: the
/// largest Y, or the smallest one for `inner`. Squares without a triangle stay
/// at an infinite place.
fn front(shell: &Shell, inner: bool) -> Vec<f32> {
    let (wide, below, above) = FRONT;
    let across = (2.0 * wide / SQUARE).round() as usize + 1;
    let high = ((below + above) / SQUARE).round() as usize + 1;
    let empty = if inner {
        f32::INFINITY
    } else {
        f32::NEG_INFINITY
    };
    let mut reach = vec![empty; across * high];
    for corners in shell.corners() {
        if inner && corners.iter().any(|corner| corner.y < -BEHIND) {
            continue;
        }
        let flat = corners.map(|at| {
            let square = [(at.x + wide) / SQUARE, (at.z + below) / SQUARE];
            Vec3::new(square[0], square[1], at.y)
        });
        let low = flat[0].min(flat[1]).min(flat[2]);
        let most = flat[0].max(flat[1]).max(flat[2]);
        for x in between(low.x, most.x, across) {
            for z in between(low.y, most.y, high) {
                let Some(shares) = shares(flat, [x as f32, z as f32]) else {
                    continue;
                };
                let y: f32 = (0..3).map(|n| shares[n] * flat[n].z).sum();
                let reach = &mut reach[x * high + z];
                *reach = if inner { reach.min(y) } else { reach.max(y) };
            }
        }
    }
    reach
}

/// How far forward the mask has to move so that its nearest place is `gap` metres
/// from the skin.
fn forward(skin: &Shell, mask: &Shell, gap: f32) -> f32 {
    let mut gaps: Vec<f32> = (front(skin, false).iter().zip(front(mask, true)))
        .map(|(skin, mask)| mask - skin)
        .filter(|gap| GAPS.contains(gap))
        .collect();
    if gaps.is_empty() {
        return 0.0;
    }
    let nearest = (gaps.len() as f32 * NEARER) as usize;
    let (_, nearest, _) = gaps.select_nth_unstable_by(nearest, f32::total_cmp);
    (gap - *nearest).clamp(-MOST, MOST)
}

/// Where the mask `mask` lies on the head `head`, as an offset in the space of
/// the hook with the number `hook`. None when it lies as it hangs.
pub(crate) fn offset(
    resolver: &Resolver,
    (head, hook): (&ModelIr, usize),
    mask: &ModelIr,
) -> Option<Vec3> {
    let gap = crate::model_file::face_gap(resolver, &mask.name)?;
    let skin = Shell::skin(head, to_mat4(&head.nodes[hook].world).inverse());
    if skin.points.is_empty() {
        return None;
    }
    let forward = forward(&skin, &Shell::mask(mask), gap);
    bevy::log::debug!(
        "{} moves forward by {:.1} mm on {}",
        mask.name,
        forward * 1000.0,
        head.name
    );
    (forward != 0.0).then_some(Vec3::Y * forward)
}

/// One number for each direction from the middle of the head.
struct Around(Vec<f32>);

/// The side of the cube that `way` points to, with its first axis and the axes
/// of its rows and columns.
fn axes(side: usize) -> [Vec3; 3] {
    let axis = [Vec3::X, Vec3::Y, Vec3::Z][side / 2];
    let sign = if side.is_multiple_of(2) { 1.0 } else { -1.0 };
    let [row, column] = [[Vec3::Y, Vec3::Z], [Vec3::Z, Vec3::X], [Vec3::X, Vec3::Y]][side / 2];
    [axis * sign, row, column]
}

/// The place of a direction on the side `side` of the cube, in squares.
fn on_side(way: Vec3, side: usize) -> Option<[f32; 2]> {
    let [axis, row, column] = axes(side);
    let out = way.dot(axis);
    let square = |along: f32| (along / out + 1.0) * SIDE as f32 / 2.0;
    (out > 1e-6).then(|| [square(way.dot(row)), square(way.dot(column))])
}

fn direction(number: usize) -> Vec3 {
    let (side, at) = (number / (CORNERS * CORNERS), number % (CORNERS * CORNERS));
    let [axis, row, column] = axes(side);
    let along = |at: usize| at as f32 * 2.0 / SIDE as f32 - 1.0;
    axis + row * along(at / CORNERS) + column * along(at % CORNERS)
}

/// The four directions around `way` and their shares.
fn around(way: Vec3) -> [(usize, f32); 4] {
    let far = way.abs().max_element();
    let axis = (0..3).find(|&axis| way[axis].abs() == far).unwrap_or(0);
    let side = 2 * axis + usize::from(way[axis] < 0.0);
    let [row, column] = on_side(way, side).unwrap_or_default();
    let cell = |at: f32| {
        let first = at.clamp(0.0, (SIDE - 1) as f32).floor();
        (first as usize, (at - first).clamp(0.0, 1.0))
    };
    let ((row, down), (column, along)) = (cell(row), cell(column));
    let number = |r: usize, c: usize| (side * CORNERS + row + r) * CORNERS + column + c;
    [
        (number(0, 0), (1.0 - down) * (1.0 - along)),
        (number(0, 1), (1.0 - down) * along),
        (number(1, 0), down * (1.0 - along)),
        (number(1, 1), down * along),
    ]
}

impl Around {
    fn at(&self, way: Vec3) -> f32 {
        around(way)
            .iter()
            .map(|(at, share)| self.0[*at] * share)
            .sum()
    }
}

/// Calls `hit` for each direction from `middle` that meets a triangle of `shell`,
/// with the number of the direction and the distance.
fn rays(shell: &Shell, middle: Vec3, mut hit: impl FnMut(usize, f32)) {
    for corners in shell.corners() {
        let corners = corners.map(|corner| corner - middle);
        let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        let height = normal.dot(corners[0]);
        for side in 0..6 {
            let flat = corners.map(|corner| on_side(corner, side));
            let (rows, columns) = match flat {
                [None, None, None] => continue,
                [Some(a), Some(b), Some(c)] => {
                    let [rows, columns] = [0, 1].map(|n| {
                        let low = a[n].min(b[n]).min(c[n]);
                        between(low, a[n].max(b[n]).max(c[n]), CORNERS)
                    });
                    (rows, columns)
                }
                // One corner lies behind this side, so the triangle may cover all of it.
                _ => (0..CORNERS, 0..CORNERS),
            };
            for number in rows.flat_map(|row| {
                (columns.clone()).map(move |column| (side * CORNERS + row) * CORNERS + column)
            }) {
                let way = direction(number);
                let along = height / normal.dot(way);
                let at = way * along;
                let inside = [(0, 1), (1, 2), (2, 0)].iter().all(|&(a, b)| {
                    let edge = corners[b] - corners[a];
                    edge.cross(at - corners[a]).dot(normal) >= 0.0
                });
                if along.is_finite() && along > 0.0 && inside {
                    hit(number, at.length());
                }
            }
        }
    }
}

/// How the hair of a head has to lie below a mask, from the middle of the head.
struct Press {
    middle: Vec3,
    skin: Around,
    /// How far out the hair may reach.
    limit: Around,
    /// How far out the hair reaches now.
    hair: Around,
}

impl Press {
    /// `hair` are the points of the hair. None when the mask covers none of it.
    fn new(skin: &Shell, mask: &Shell, hair: &[Vec3]) -> Option<Self> {
        // The middle of the skull. The neck is part of the skin too.
        let skull = skin.points.iter().filter(|point| point.z > -0.03);
        let ends = skull.fold(None, |ends: Option<(Vec3, Vec3)>, point| {
            let (low, high) = ends.unwrap_or((*point, *point));
            Some((low.min(*point), high.max(*point)))
        });
        let (low, high) = ends?;
        let middle = (low + high) / 2.0;
        let mut surface = vec![0.0f32; DIRECTIONS];
        rays(skin, middle, |at, far| surface[at] = surface[at].max(far));
        let mut inner = vec![FAR; DIRECTIONS];
        rays(mask, middle, |at, far| {
            if far > surface[at] - IN_SKIN {
                inner[at] = inner[at].min(far);
            }
        });
        // A narrow band can lie between two directions.
        for point in &mask.points {
            let (far, near) = ((*point - middle).length(), around(*point - middle));
            for (at, _) in near {
                if far > surface[at] - IN_SKIN {
                    inner[at] = inner[at].min(far);
                }
            }
        }
        // The rim of an ear can lie between two directions too. Hair beside the
        // mask stays above it.
        for point in &skin.points {
            for (at, _) in around(*point - middle) {
                if inner[at] >= FAR {
                    surface[at] = surface[at].max((*point - middle).length());
                }
            }
        }
        let mut reach = vec![0.0f32; DIRECTIONS];
        for point in hair {
            for (at, _) in around(*point - middle) {
                reach[at] = reach[at].max((*point - middle).length());
            }
        }
        let ways: Vec<Vec3> = (0..DIRECTIONS)
            .map(|at| direction(at).normalize())
            .collect();
        let covered: Vec<usize> = (0..DIRECTIONS).filter(|&at| inner[at] < FAR).collect();
        let grown: Vec<usize> = (0..DIRECTIONS).filter(|&at| reach[at] > 0.0).collect();
        // The angle between two directions, when it is small enough to matter.
        let apart = |a: usize, b: usize, far: f32| {
            let along = ways[a].dot(ways[b]);
            let angle = REACH / far;
            (along > 1.0 - angle * angle / 2.0).then(|| along.min(1.0).acos() * far)
        };
        let mut limit = vec![FAR; DIRECTIONS];
        let mut pressed = false;
        for &at in &grown {
            for &from in &covered {
                let Some(way) = apart(at, from, inner[from]) else {
                    continue;
                };
                let rise = RISE * way / (1.0 - way / REACH).max(1e-3);
                limit[at] = limit[at].min(inner[from] - UNDER_MASK + rise);
            }
            pressed |= reach[at] > limit[at];
        }
        if !pressed {
            return None;
        }
        let mut even = reach.clone();
        for &at in &grown {
            if limit[at] >= FAR {
                continue;
            }
            for &from in &grown {
                if let Some(way) = apart(at, from, reach[from]) {
                    even[at] = even[at].max(reach[from] - EVEN * way);
                }
            }
        }
        Some(Self {
            middle,
            skin: Around(surface),
            limit: Around(limit),
            hair: Around(even),
        })
    }

    /// Where a point of the hair lies under the mask.
    fn point(&self, point: Vec3) -> Vec3 {
        let way = point - self.middle;
        let far = way.length();
        let floor = self.skin.at(way) + OVER_SKIN;
        let limit = self.limit.at(way).max(floor);
        let top = self.hair.at(way).max(far);
        if far <= floor || top <= limit {
            return point;
        }
        let pressed = floor + (far - floor) * (limit - floor) / (top - floor);
        self.middle + way * (pressed / far)
    }
}

/// The head `ir` with its hair below the mask. None when the hair is clear of it.
fn pressed(
    ir: &ModelIr,
    from_model: Mat4,
    (skin, mask): (&Shell, &Shell),
    name: String,
) -> Option<ModelIr> {
    let place = |mesh: &MeshIr| from_model * to_mat4(&ir.nodes[mesh.node].world);
    let hairs = || (ir.meshes.iter().enumerate()).filter(|(_, mesh)| part_of(ir, mesh, &HAIR));
    let points: Vec<Vec3> = hairs()
        .flat_map(|(_, mesh)| {
            let place = place(mesh);
            (mesh.positions.iter()).map(move |at| place.transform_point3(Vec3::from_array(*at)))
        })
        .collect();
    let press = Press::new(skin, mask, &points)?;
    let mut made = ir.clone();
    made.name = name;
    for (number, mesh) in hairs() {
        let place = place(mesh);
        let back = place.inverse();
        let move_all = |points: &mut Vec<[f32; 3]>| {
            for at in points {
                let now = press.point(place.transform_point3(Vec3::from_array(*at)));
                *at = back.transform_point3(now).to_array();
            }
        };
        let mesh = &mut made.meshes[number];
        move_all(&mut mesh.positions);
        if let Some(dangly) = &mut mesh.dangly {
            move_all(&mut dangly.rest);
        }
    }
    Some(made)
}

/// Gets the head `head` ready for the mask `headgear`. When hair has to move, the
/// head becomes another model with a name of its own. `cache` then has it under
/// that name, because the solver of the loose hair asks for it there. The answer
/// is whether the head has another name now.
pub(crate) fn wear(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    head: &mut ModelIr,
    headgear: Option<&str>,
) -> Result<bool, String> {
    let hair = |ir: &ModelIr| ir.meshes.iter().any(|mesh| part_of(ir, mesh, &HAIR));
    if !hair(head) {
        return Ok(false);
    }
    let mut changed = false;
    if let Some(name) = headgear
        && let Some(hook) = head.node_index(hooks::HEADGEAR_HOOK)
        && let Some(mask) = crate::viewer::cached(cache, resolver, name)?
    {
        let from_model = to_mat4(&head.nodes[hook].world).inverse();
        let skin = Shell::skin(head, from_model);
        let mut mask_shell = Shell::mask(&mask);
        if let Some(offset) = offset(resolver, (head, hook), &mask) {
            (mask_shell.points.iter_mut()).for_each(|point| *point += offset);
        }
        let mut sum = FixedHasher.build_hasher();
        mask_shell.sum(&mut sum);
        for mesh in &head.meshes {
            for number in mesh.positions.iter().flatten() {
                sum.write_u32(number.to_bits());
            }
            sum.write(mesh.texture.as_deref().unwrap_or_default().as_bytes());
        }
        let between = if head.name.contains(MADE) { '.' } else { MADE };
        let name = format!("{}{between}{:016x}", head.name, sum.finish());
        let made = HEADS.get(name.clone(), || {
            Ok(pressed(
                head,
                from_model,
                (&skin, &mask_shell),
                name.clone(),
            ))
        })?;
        if let Some(made) = made.as_ref() {
            crate::remade::same_skin(&head.name, &name);
            head.clone_from(made);
            changed = true;
        }
    }
    if head.name.contains(MADE) && !cache.contains_key(&head.name) {
        cache.insert(head.name.clone(), Some(head.clone()));
    }
    Ok(changed)
}

/// Checks of the place of a mask and of the hair under it, with a round head, a
/// round shell of hair and a piece of a round mask.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    /// The part of a ball around `middle` whose points `keep` wants.
    fn ball(middle: Vec3, radius: f32, keep: impl Fn(Vec3) -> bool) -> Shell {
        const ROWS: u32 = 90;
        let at = |row: u32, column: u32| {
            let (down, turn) = [(row, 1.0), (column, 2.0)]
                .map(|(at, whole)| at as f32 / ROWS as f32 * whole * std::f32::consts::PI)
                .into();
            Vec3::new(down.sin() * turn.sin(), down.sin() * turn.cos(), down.cos())
        };
        let mut shell = Shell::default();
        for row in 0..ROWS {
            for column in 0..ROWS {
                let square = [(0, 0), (1, 0), (1, 1), (0, 1)];
                let corners = square.map(|(r, c)| at(row + r, column + c));
                if corners.iter().any(|way| !keep(*way)) {
                    continue;
                }
                let first = shell.points.len() as u32;
                shell
                    .points
                    .extend(corners.map(|way| middle + way * radius));
                (shell.triangles).extend([[0, 1, 2], [0, 2, 3]].map(|t| t.map(|n| first + n)));
            }
        }
        shell
    }
    // The hook lies between the eyes, so the middle of the head is behind it.
    let middle = Vec3::new(0.0, -0.09, 0.01);
    let head = ball(middle, 0.10, |_| true);
    let in_front = |way: Vec3| way.y > 0.75;
    let moved = [0.097, 0.100, 0.106].map(|radius| {
        let mask = ball(middle, radius, in_front);
        forward(&head, &mask, 0.0003) * 1000.0
    });
    // The mask that is too small lies deepest at its edge. The line forward
    // leaves the round head at a slant there, so 3 mm across are 3.9 mm forward.
    let wanted = [4.2, 0.3, -5.7];
    let lies = (moved.iter().zip(wanted)).all(|(moved, wanted)| (moved - wanted).abs() < 0.25);

    // The mask covers the left side, where the hair is 3 cm thick.
    let on_side = |way: Vec3| way.x > 0.85;
    let mask = ball(middle, 0.104, on_side);
    let hair = ball(middle, 0.13, |way| way.y < 0.5);
    let press = Press::new(&head, &mask, &hair.points);
    let (mut out, mut inside, mut others, mut jump) = (0.0f32, 1.0f32, 0.0f32, 0.0f32);
    if let Some(press) = &press {
        for point in &hair.points {
            let way = (*point - middle).normalize();
            let far = press.point(*point).distance(middle);
            inside = inside.min(far);
            // The triangles of the mask end a few degrees before 0.85.
            if way.x > 0.90 {
                out = out.max(far);
            }
            if way.x < 0.2 {
                others = others.max((far - 0.13).abs());
            }
            // A strand below another one stays below it. Where the hair has no
            // room at all, both end at the same place.
            let from = press.middle;
            let lower = press.point(from.lerp(*point, 0.9)).distance(from);
            let upper = press.point(*point).distance(from);
            jump = jump.max(lower - upper);
        }
    }
    let clear = Press::new(&head, &ball(middle, 0.14, on_side), &hair.points).is_none();
    vec![
        (
            "headgear: a mask lies on the face",
            check(
                lies,
                format!("moved forward by {moved:.1?} mm, and {wanted:?} mm were wanted"),
            ),
        ),
        (
            "headgear: hair stays below a mask",
            check(
                press.is_some() && out < 0.104 && inside > 0.10 && others < 1e-4 && jump < 1e-5,
                format!(
                    "under the mask it reaches {:.1} mm, the lowest place is {:.1} mm, \
                     the hair on the other side moved by {:.2} mm, and a lower strand came \
                     {:.3} mm above a higher one",
                    out * 1000.0,
                    inside * 1000.0,
                    others * 1000.0,
                    jump * 1000.0
                ),
            ),
        ),
        (
            "headgear: hair below the mask stays as it is",
            check(
                clear,
                format!("a mask outside of the hair moves nothing: {clear}"),
            ),
        ),
    ]
}
