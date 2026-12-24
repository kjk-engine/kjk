//! How a mask lies on the head of a hero.
//!
//! The faces of two heroes differ by up to a centimetre, and their hair can
//! reach farther out than a mask does. Three things happen when a hero head
//! (`docs/HERO-CHARACTERS-PLAN.md`) wears a mask:
//!
//! - A mask whose settings file has `[wear] face_gap` moves forward or back
//!   until its nearest place is that far from the skin (`place`). It is also as
//!   much larger or smaller as the sliders of the person make the head.
//! - The band around the back of the head, whose mesh node the settings file
//!   names in `[wear] band`, moves out or in until it lies `band_gap` from the
//!   skin at each angle around the head (`Band`).
//! - Hair that would come through the mask is pressed against the head
//!   (`wear`). The hair beside the mask rises from its edge as hair does beside
//!   the band of a pair of headphones. All other hair stays as it is.
//!
//! The heads of the original games have none of the parts that this file looks
//! for, so nothing changes on them.

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::hash::{BuildHasher, Hasher};

use asset_odyssey::hooks;
use asset_odyssey::model::{MADE, MeshIr, ModelIr};
use bevy::math::{FloatExt, Mat4, Vec3};
use bevy::platform::hash::FixedHasher;
use vfs::resolver::Resolver;

use crate::model_file::MaskWear;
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

/// The band is measured at this many angles around the head. Two of them are then
/// about 3 mm apart on the back of a head.
const ANGLES: usize = 180;

/// From the back of a head to its sides, the skin comes nearer to the middle.
/// Where it lies farther out than at the angle before by more than this, in
/// metres, an ear begins. The band leaves out this many angles before it too.
const EAR: f32 = 0.003;
const BEFORE_EAR: usize = 2;

/// The shift of the band at an angle is the mean over this many angles to each
/// side, so that a single point of the skin makes no bend.
const SMOOTH: usize = 3;

/// The band moves by at most this much, in metres. The sliders of the head can
/// move its back by 28 mm.
const BAND_MOST: f32 = 0.030;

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

/// Below the middle of the head, a direction that points 45 degrees down stands for
/// a place this far below the middle, in metres.
const DOWN: f32 = 0.1;

/// Triangles below the middle of the head are cut until no edge is longer than
/// this, in metres. A line there is a curve in the directions.
const STRAIGHT: f32 = 0.008;

/// The height of the hair falls by at most this much for each metre along the
/// head. The hair is pressed evenly then, and not strand by strand.
const EVEN: f32 = 1.5;

/// More than the radius of any head with its hair, in metres. A much larger
/// number would make the values between two directions inexact.
const FAR: f32 = 1.0;

/// How many heads under a mask and how many masks with a moved band stay in
/// memory.
const HEADS_KEPT: usize = 12;
const MASKS_KEPT: usize = 24;

static HEADS: Kept<Option<ModelIr>> = Kept::new(HEADS_KEPT);
static MASKS: Kept<Option<Moved>> = Kept::new(MASKS_KEPT);

/// A mask whose band was moved to a head, and the band.
struct Moved {
    full: ModelIr,
    band: Band,
    /// The place of the mask on the hook, and the name of the band's node.
    place: Mat4,
    node: String,
}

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

    /// The meshes of the mask `ir` that `wanted` wants, with the mask at the place
    /// `on_hook` in the space of the hook.
    fn mask(ir: &ModelIr, on_hook: Mat4, wanted: impl Fn(&MeshIr) -> bool) -> Self {
        let mut shell = Self::default();
        for mesh in ir.meshes.iter().filter(|mesh| wanted(mesh)) {
            let place = to_mat4(&ir.nodes[mesh.node].world);
            shell.add(mesh, on_hook * place);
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

/// How far triangles reach at each square of a grid with `across` times `high`
/// squares: the largest reach, or the smallest one for `inner`. The first two
/// numbers of a corner are its place on the grid, and the third is its reach.
/// Squares without a triangle stay at an infinite reach.
fn relief(
    triangles: impl Iterator<Item = [Vec3; 3]>,
    (across, high): (usize, usize),
    inner: bool,
) -> Vec<f32> {
    let empty = if inner {
        f32::INFINITY
    } else {
        f32::NEG_INFINITY
    };
    let mut reach = vec![empty; across * high];
    for flat in triangles {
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

/// How far forward a shell reaches at each square in front of the face, or how far
/// back for `inner`.
fn front(shell: &Shell, inner: bool) -> Vec<f32> {
    let (wide, below, above) = FRONT;
    let across = (2.0 * wide / SQUARE).round() as usize + 1;
    let high = ((below + above) / SQUARE).round() as usize + 1;
    let in_front = (shell.corners())
        .filter(|corners| !inner || corners.iter().all(|corner| corner.y >= -BEHIND));
    let flat = in_front.map(|corners| {
        corners.map(|at| Vec3::new((at.x + wide) / SQUARE, (at.z + below) / SQUARE, at.y))
    });
    relief(flat, (across, high), inner)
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

/// Where a mask lies on the skin `skin` of a head, in the space of the hook. The
/// head has `size` times the size that the mask was made for, and the mask gets the
/// same size. The hook moves with the face when the head grows, so the mask grows
/// around the hook. `firm` gives the mask without its band at a place, and `gap` is
/// the `face_gap` of its settings file.
fn place(skin: &Shell, size: f32, gap: Option<f32>, firm: impl Fn(Mat4) -> Shell) -> Mat4 {
    let sized = Mat4::from_scale(Vec3::splat(size));
    let Some(gap) = gap else {
        return sized;
    };
    let along = Vec3::Y * forward(skin, &firm(sized), gap);
    Mat4::from_translation(along) * sized
}

/// The middle of the skull with the skin `skin`. The neck is part of the skin
/// too.
fn middle_of(skin: &Shell) -> Option<Vec3> {
    let skull = skin.points.iter().filter(|point| point.z > -0.03);
    let ends = skull.fold(None, |ends: Option<(Vec3, Vec3)>, point| {
        let (low, high) = ends.unwrap_or((*point, *point));
        Some((low.min(*point), high.max(*point)))
    });
    ends.map(|(low, high)| (low + high) / 2.0)
}

/// How far the band of a mask has to move away from the middle of a head, at each
/// angle around the upright line through that middle. The first angle and the last
/// one are at the face, and the one in the middle is at the back of the head.
struct Band {
    middle: Vec3,
    shifts: Vec<f32>,
}

impl Band {
    /// The angle of `point`, as a place in the list of the angles, and how far
    /// the point is from the upright line.
    fn angle(middle: Vec3, point: Vec3) -> (f32, f32) {
        let out = (point - middle).truncate();
        let turn = out.x.atan2(-out.y) / TAU + 0.5;
        (turn * ANGLES as f32, out.length())
    }

    /// The band `band` on the skin `skin`, `gap` metres away from it.
    fn new(skin: &Shell, band: &Shell, gap: f32) -> Option<Self> {
        let middle = middle_of(skin)?;
        let low = band.points.iter().map(|at| at.z).reduce(f32::min)?;
        let high = band.points.iter().map(|at| at.z).reduce(f32::max)?;
        let rows = (((high - low) / SQUARE).ceil() as usize).max(1);
        let square = ((high - low) / rows as f32).max(1e-6);
        // Each row lies in the middle of its part of the band's height. A triangle
        // in front of the face may reach from the last angle to the first one, and
        // it does not count.
        let measure = |shell: &Shell, inner: bool| {
            let flat = shell.corners().filter_map(|corners| {
                let flat = corners.map(|at| {
                    let (angle, far) = Self::angle(middle, at);
                    Vec3::new(angle, (at.z - low) / square - 0.5, far)
                });
                let angles = flat.map(|corner| corner.x);
                let first = angles.into_iter().fold(f32::INFINITY, f32::min);
                let last = angles.into_iter().fold(0.0, f32::max);
                (last - first < ANGLES as f32 / 2.0).then_some(flat)
            });
            relief(flat, (ANGLES + 1, rows), inner)
        };
        let (skin, band) = (measure(skin, false), measure(band, true));
        // At each angle where both are, how far out the skin reaches and how far
        // the band has to move.
        let at_angle = |angle: usize| {
            let row = angle * rows..(angle + 1) * rows;
            (skin[row.clone()].iter().zip(&band[row]))
                .filter(|(skin, band)| skin.is_finite() && band.is_finite())
                .map(|(skin, band)| (*skin, skin + gap - band))
                .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
        };
        let back = ANGLES / 2;
        let first = at_angle(back)?;
        let mut shifts = vec![first.1; ANGLES + 1];
        // From the back of the head to each side until the ear begins. In front of
        // that, the shift stays as it is, so the band does not jump over the ear.
        for side in [-1, 1] {
            let place = |step: usize| back.checked_add_signed(side * step as isize);
            let mut known = vec![first.1];
            let mut reach = first.0;
            for angle in (1..back).filter_map(place) {
                let last = known[known.len() - 1];
                let Some((skin, shift)) = at_angle(angle) else {
                    known.push(last);
                    continue;
                };
                if skin > reach + EAR {
                    known.truncate(known.len().saturating_sub(BEFORE_EAR).max(1));
                    break;
                }
                reach = skin;
                known.push(shift);
            }
            for step in 1..=back {
                if let Some(angle) = place(step) {
                    shifts[angle] = known[step.min(known.len() - 1)];
                }
            }
        }
        let smooth = |angle: usize| {
            let near = &shifts[angle.saturating_sub(SMOOTH)..(angle + SMOOTH + 1).min(ANGLES + 1)];
            let mean = near.iter().sum::<f32>() / near.len() as f32;
            mean.clamp(-BAND_MOST, BAND_MOST)
        };
        Some(Self {
            middle,
            shifts: (0..=ANGLES).map(smooth).collect(),
        })
    }

    /// Where the point `point` of the band lies on the head. It moves on a level
    /// line away from the middle, so the band keeps its thickness and its height.
    fn point(&self, point: Vec3) -> Vec3 {
        let (angle, far) = Self::angle(self.middle, point);
        let first = (angle as usize).min(ANGLES - 1);
        let shift = self.shifts[first].lerp(self.shifts[first + 1], angle - first as f32);
        let out = (point - self.middle).with_z(0.0) / far.max(1e-6);
        point + out * shift
    }

    /// Moves the band of the mask `mask`, whose nodes have names that start with
    /// `node`. The mask lies at the place `on_hook` in the space of the hook.
    fn apply(&self, mask: &mut ModelIr, node: &str, on_hook: Mat4) {
        let bands: Vec<usize> = (0..mask.meshes.len())
            .filter(|&number| part_of(mask, &mask.meshes[number], &[node]))
            .collect();
        for number in bands {
            let place = on_hook * to_mat4(&mask.nodes[mask.meshes[number].node].world);
            let back = place.inverse();
            for at in &mut mask.meshes[number].positions {
                let now = self.point(place.transform_point3(Vec3::from_array(*at)));
                *at = back.transform_point3(now).to_array();
            }
        }
    }
}

/// The mask `mask` as it lies on the head `head` with the skin `skin`, and its
/// place in the space of the hook. A mask whose band moved has a name of its own.
fn fit(
    resolver: &Resolver,
    (head, skin): (&ModelIr, &Shell),
    mask: ModelIr,
) -> Result<(ModelIr, Mat4), String> {
    if skin.points.is_empty() {
        return Ok((mask, Mat4::IDENTITY));
    }
    let MaskWear { face_gap, band } = crate::model_file::mask_wear(resolver, &mask.name);
    let size = head.face.as_ref().map_or(1.0, |face| face.file.size());
    let is_band = |mesh: &MeshIr| (band.iter()).any(|(band, _)| part_of(&mask, mesh, &[band]));
    let place = place(skin, size, face_gap, |place| {
        Shell::mask(&mask, place, |mesh| !is_band(mesh))
    });
    let Some((node, gap)) = band else {
        return Ok((mask, place));
    };
    let mut sum = FixedHasher.build_hasher();
    skin.sum(&mut sum);
    Shell::mask(&mask, place, |_| true).sum(&mut sum);
    sum.write_u32(gap.to_bits());
    sum.write(node.as_bytes());
    let name = format!("{}{MADE}{:016x}", mask.name, sum.finish());
    let moved = MASKS.get(name.clone(), || {
        let shell = Shell::mask(&mask, place, |mesh| part_of(&mask, mesh, &[&node]));
        let Some(band) = Band::new(skin, &shell, gap) else {
            bevy::log::warn!("{}: no band {node} around the head", mask.name);
            return Ok(None);
        };
        let ends = band.shifts.iter().map(|shift| shift * 1000.0);
        bevy::log::debug!(
            "{name}: the band moves by {:.1} mm at the back and by {:.1} to {:.1} mm around the head",
            band.shifts[ANGLES / 2] * 1000.0,
            ends.clone().fold(f32::INFINITY, f32::min),
            ends.fold(f32::NEG_INFINITY, f32::max),
        );
        let mut full = mask.clone();
        band.apply(&mut full, &node, place);
        full.name.clone_from(&name);
        Ok(Some(Moved {
            full,
            band,
            place,
            node: node.clone(),
        }))
    })?;
    Ok(match moved.as_ref() {
        Some(moved) => (moved.full.clone(), place),
        None => (mask, place),
    })
}

/// The mask `mask` as it lies on the head `head`, and its place in the space of
/// the hook with the number `hook`. None when it lies as it hangs.
pub(crate) fn on_head(
    resolver: &Resolver,
    (head, hook): (&ModelIr, usize),
    mask: ModelIr,
) -> Result<(ModelIr, Option<Mat4>), String> {
    let skin = Shell::skin(head, to_mat4(&head.nodes[hook].world).inverse());
    let (mask, place) = fit(resolver, (head, &skin), mask)?;
    Ok((mask, (place != Mat4::IDENTITY).then_some(place)))
}

/// Moves the band of `smaller`, a smaller model of the mask `full`, by the same
/// shift as the band of `full`. The answer is whether it fits to `full` now.
pub(crate) fn same_band(full: &str, smaller: &mut ModelIr) -> bool {
    if !full.contains(MADE) {
        return true;
    }
    let moved = MASKS.find(full);
    let Some(moved) = moved.as_deref().and_then(Option::as_ref) else {
        return false;
    };
    moved.band.apply(smaller, &moved.node, moved.place);
    true
}

/// One number for each direction from the middle of the head.
struct Around(Vec<f32>);

/// The direction of a point and how far out it lies. `point` starts at the middle of
/// the head. Above the middle, all lines out start at the middle. Below it, they are
/// level and start at the upright line through the middle, because the neck and the
/// hair behind it go straight down there. A ponytail that hangs down behind a mask
/// then does not count as hair below the mask.
fn outward(point: Vec3) -> (Vec3, f32) {
    if point.z >= 0.0 {
        return (point, point.length());
    }
    let far = point.truncate().length();
    (point.with_z((point.z * far / DOWN).min(-1e-9)), far)
}

/// The line out in the direction `way`, as how far a point on it moves for each
/// metre, and its height at the start.
fn line(way: Vec3) -> (Vec3, f32) {
    if way.z >= 0.0 {
        return (way.normalize_or_zero(), 0.0);
    }
    let level = way.truncate().length().max(1e-6);
    ((way / level).with_z(0.0), way.z / level * DOWN)
}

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
    let mut open: Vec<[Vec3; 3]> = (shell.corners())
        .map(|corners| corners.map(|corner| corner - middle))
        .collect();
    while let Some([a, b, c]) = open.pop() {
        let long = |[a, b, _]: &[Vec3; 3]| a.distance_squared(*b);
        let [mut first, second, third] = [[a, b, c], [b, c, a], [c, a, b]];
        for other in [second, third] {
            if long(&other) > long(&first) {
                first = other;
            }
        }
        if a.z.min(b.z).min(c.z) < 0.0 && long(&first) > STRAIGHT * STRAIGHT {
            let [a, b, c] = first;
            let half = a.midpoint(b);
            open.extend([[a, half, c], [half, b, c]]);
            continue;
        }
        let corners = [a, b, c].map(|corner| {
            let (way, far) = outward(corner);
            way.normalize_or_zero() * far
        });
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

/// How the hair of a head has to lie below a mask, along the lines of `outward`.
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
        let middle = middle_of(skin)?;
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
            let (way, far) = outward(*point - middle);
            for (at, _) in around(way) {
                if far > surface[at] - IN_SKIN {
                    inner[at] = inner[at].min(far);
                }
            }
        }
        // The rim of an ear can lie between two directions too. Hair beside the
        // mask stays above it.
        for point in &skin.points {
            let (way, far) = outward(*point - middle);
            for (at, _) in around(way) {
                if inner[at] >= FAR {
                    surface[at] = surface[at].max(far);
                }
            }
        }
        let mut reach = vec![0.0f32; DIRECTIONS];
        for point in hair {
            let (way, far) = outward(*point - middle);
            for (at, _) in around(way) {
                reach[at] = reach[at].max(far);
            }
        }
        let lines: Vec<(Vec3, f32)> = (0..DIRECTIONS).map(|at| line(direction(at))).collect();
        let covered: Vec<usize> = (0..DIRECTIONS).filter(|&at| inner[at] < FAR).collect();
        let grown: Vec<usize> = (0..DIRECTIONS).filter(|&at| reach[at] > 0.0).collect();
        // How far two lines are apart at the distance `far`, when it is little enough
        // to matter.
        let apart = |a: usize, b: usize, far: f32| {
            let ((a, high), (b, low)) = (lines[a], lines[b]);
            let way = ((a - b) * far + Vec3::Z * (high - low)).length_squared();
            (way < REACH * REACH).then(|| way.sqrt())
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
        let from = point - self.middle;
        let (way, far) = outward(from);
        let floor = self.skin.at(way) + OVER_SKIN;
        let limit = self.limit.at(way).max(floor);
        let top = self.hair.at(way).max(far);
        if far <= floor || top <= limit {
            return point;
        }
        let pressed = floor + (far - floor) * (limit - floor) / (top - floor);
        let now = from * (pressed / far);
        self.middle
            + if from.z < 0.0 {
                now.with_z(from.z)
            } else {
                now
            }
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
        let (mask, place) = fit(resolver, (head, &skin), mask)?;
        let mask_shell = Shell::mask(&mask, place, |_| true);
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

/// A band that was made for a round head goes around a head that is 6.5 mm larger
/// and around one that is 6.5 mm smaller. Both heads have ears that stand 12 mm
/// out. A band with fewer corners moves by the same shift.
#[cfg(feature = "probes")]
fn band_probe() -> Result<String, String> {
    const MIDDLE: Vec3 = Vec3::new(0.0, -0.09, 0.01);
    /// A ring around the middle from the angle `from` to the angle `to`, both
    /// measured from the back in degrees. `radius` gives its radius there.
    fn ring(
        shell: &mut Shell,
        (from, to, steps): (f32, f32, u32),
        (low, high): (f32, f32),
        radius: impl Fn(f32) -> f32,
    ) {
        let first = shell.points.len() as u32;
        for step in 0..=steps {
            let angle = from + (to - from) * step as f32 / steps as f32;
            let (x, y) = angle.to_radians().sin_cos();
            let out = Vec3::new(x, -y, 0.0) * radius(angle);
            (shell.points).extend([low, high].map(|z| MIDDLE + out + Vec3::Z * z));
        }
        for step in 0..steps {
            let at = first + step * 2;
            (shell.triangles).extend([[at, at + 1, at + 2], [at + 1, at + 3, at + 2]]);
        }
    }
    let head = |size: f32| {
        let mut head = Shell::default();
        ring(&mut head, (-180.0, 180.0, 120), (-0.02, 0.02), |_| size);
        for side in [-85.0, 85.0] {
            let ear = (side - 12.0, side + 12.0, 12);
            ring(&mut head, ear, (-0.02, 0.02), |_| size + 0.012);
        }
        head
    };
    let strap = |steps: u32, radius: f32| {
        let mut strap = Shell::default();
        ring(&mut strap, (-100.0, 100.0, steps), (0.0007, 0.0053), |_| {
            radius
        });
        strap
    };
    let (inner, outer, smaller) = (strap(90, 0.1003), strap(90, 0.1012), strap(24, 0.1003));
    let mut wrong = Vec::new();
    let mut said = Vec::new();
    for size in [0.1065, 0.1, 0.0935] {
        let band = Band::new(&head(size), &inner, 0.0003).ok_or("no band")?;
        let far = |shell: &Shell| {
            let all = shell.points.iter().map(|at| {
                let out = band.point(*at) - MIDDLE;
                (out.truncate().length(), (out.z - (at.z - MIDDLE.z)).abs())
            });
            all.fold([f32::INFINITY, 0.0, 0.0], |[low, high, up], (far, z)| {
                [low.min(far), high.max(far), f32::max(up, z)]
            })
        };
        for (shell, thick) in [(&inner, 0.0), (&outer, 0.0009), (&smaller, 0.0)] {
            let [low, high, up] = far(shell);
            let wanted = size + 0.0003 + thick;
            if (low - wanted).abs() > 2e-4 || (high - wanted).abs() > 2e-4 || up > 1e-5 {
                wrong.push(format!("{size} m: {low} to {high} m, wanted {wanted} m"));
            }
            said.push(format!("{:.2} to {:.2}", low * 1000.0, high * 1000.0));
        }
    }
    sim::probe::check(
        wrong.is_empty(),
        format!("radius in mm, inside, outside and with fewer corners: {said:?}, wrong {wrong:?}"),
    )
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
            let from = *point - press.middle;
            let below = if from.z < 0.0 { from.z } else { from.z * 0.9 };
            let far = |from: Vec3| outward(press.point(press.middle + from) - press.middle).1;
            jump = jump.max(far((from * 0.9).with_z(below)) - far(from));
        }
    }
    let clear = Press::new(&head, &ball(middle, 0.14, on_side), &hair.points).is_none();

    // The mask ends 8 cm below the middle of the head, 7 cm behind the upright line
    // through it. A ponytail starts 4 cm below that edge, and 10 to 13 cm behind the
    // line. Seen from the middle of the head, it is right below the mask.
    let behind = |way: Vec3| way.y < -0.3 && (-0.78..0.2).contains(&way.z);
    let tail: Vec<Vec3> = (0..=24)
        .flat_map(|down| [0.10, 0.13].map(|out| Vec3::new(0.02, -out, -0.12 - down as f32 * 0.01)))
        .map(|from| middle + from)
        .collect();
    let mut all = ball(middle, 0.13, |way| way.z > -0.6).points;
    all.extend(&tail);
    let press = Press::new(&head, &ball(middle, 0.104, behind), &all);
    let tail_moved = press.as_ref().map(|press| {
        let moved = tail.iter().map(|at| press.point(*at).distance(*at));
        moved.fold(0.0, f32::max) * 1000.0
    });

    // Heads of three sizes. The hook grows with them, so their middle is farther
    // from it on the larger head. A mask that was 4 mm from the head at the first
    // size stays 4 mm times the size away from it, and a mask with a gap ends 0.3 mm
    // from the face.
    let mut wrong_size = Vec::new();
    for size in [0.92, 1.0, 1.08] {
        let head = ball(middle * size, 0.10 * size, |_| true);
        let at = |radius: f32| {
            move |place: Mat4| {
                let mut mask = ball(middle, radius, in_front);
                for point in &mut mask.points {
                    *point = place.transform_point3(*point);
                }
                mask
            }
        };
        let hangs = at(0.104)(place(&head, size, None, at(0.104)));
        let far = hangs.points.iter().map(|at| at.distance(middle * size));
        let off = far.fold(0.0, |most: f32, far| most.max((far - 0.104 * size).abs()));
        let lies = at(0.100)(place(&head, size, Some(0.0003), at(0.100)));
        let left = forward(&head, &lies, 0.0003);
        if off > 1e-5 || left.abs() > 2e-4 {
            wrong_size.push(format!("size {size}: {off} m, {left} m"));
        }
    }
    vec![
        (
            "headgear: a ponytail behind a mask keeps its form",
            check(
                tail_moved.is_some_and(|moved| moved < 0.1),
                format!("the ponytail moved by {tail_moved:.2?} mm"),
            ),
        ),
        (
            "headgear: a mask grows with the head",
            check(
                wrong_size.is_empty(),
                format!("heads of 92, 100 and 108%, wrong: {wrong_size:?}"),
            ),
        ),
        ("headgear: a band lies on heads of two sizes", band_probe()),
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
