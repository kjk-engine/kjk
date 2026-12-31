//! How a mask lies on the head of a hero.
//!
//! The faces of two heroes differ by up to a centimetre, and their hair can
//! reach farther out than a mask does. These things happen when a hero head
//! (`docs/HERO-CHARACTERS-PLAN.md`) wears a mask:
//!
//! - A mask whose settings file has `[wear] face_gap` moves forward or back
//!   until its nearest place is that far from the skin (`place`). It is also as
//!   much larger or smaller as the sliders of the person make the head.
//! - A mask with `[wear] side_gap` gets narrower on a narrow head, until its nearest
//!   place is that far from the skin (`narrow`).
//! - Where the head is wider than a mask, that part of the mask moves out, and the mask
//!   around it bends along (`Wide`). No skin comes through a mask then.
//! - The band around the back of the head, whose mesh node the settings file
//!   names in `[wear] band`, moves out or in until it lies `band_gap` from the
//!   skin at each angle around the head (`Band`).
//! - Hair that would come through the mask is pressed against the head
//!   (`wear`). The hair beside the mask rises from its edge as hair does beside
//!   the band of a pair of headphones. All other hair stays as it is. Triangles
//!   that are too long to follow this form are cut into smaller ones (`cut`).
//!
//! The heads of the original games have none of the parts that this file looks
//! for, so nothing changes on them.

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::hash::{BuildHasher, Hasher};
use std::time::Instant;

use asset_odyssey::hooks;
use asset_odyssey::model::{MADE, MeshIr, ModelIr};
use bevy::log::info;
use bevy::math::{FloatExt, Mat4, Vec3};
use bevy::platform::collections::HashMap;
use bevy::platform::hash::FixedHasher;
use vfs::resolver::Resolver;

use crate::model_file::MaskWear;
use crate::remade::Kept;
use crate::scene::to_mat4;

/// What the names of the nodes of a hero head start with, for the skin, for the
/// lashes and for the parts of the hair.
const SKIN: &str = "hd_face";
const LASHES: &str = "hd_lash";
const HAIR: [&str; 5] = ["hd_hair", "hd_tress", "hd_loose", "hd_gold", "hd_beard"];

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

/// Skin that falls back to the side by more than this, in metres for each metre, is a
/// temple or a cheek and not the front of the face. The mask moves out there (`Wide`)
/// and not forward.
const STEEP: f32 = 1.0;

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

/// The directions in which the hair and the mask are measured. Two directions are
/// about 5 mm apart on the surface of a head.
const COARSE: Cube = Cube(32);

/// The directions in which the skin is measured below the pressed hair. The rim of
/// an ear is 4 mm wide, and two directions are about 1.3 mm apart here.
const FINE: Cube = Cube(128);

/// Where a head reaches farther out than the inner side of a mask, the mask moves out
/// until it is `CLEAR` from the skin, in metres. A thick cushion may take the skin in,
/// because nobody sees that. It moves only until its outer side is `COVER` above the skin.
/// A mask that lies less deep in the skin than `TOUCH` stays as it is.
const CLEAR: f32 = 0.0003;
const COVER: f32 = 0.0050;
const TOUCH: f32 = 0.0002;

/// A place that moves out takes the mask around it along, up to this far away, in
/// metres. The mask then bends over a long way, and nobody sees a dent.
const ALONG: f32 = 0.120;

/// A mask gets at most this much wider at a place, in metres. Skin that lies farther
/// out than this above a part of the mask is not above it but beside it.
const WIDE_MOST: f32 = 0.030;

/// On a narrow head, a mask with a `side_gap` gets narrower by at most this share of its
/// width. The game finds the share in this many steps, on the lines of `SIDES`.
const NARROW_MOST: f32 = 0.20;
const NARROW_STEPS: usize = 6;
const SIDES: Cube = Cube(64);

/// Moving a mask out can bring other places of it into the head, such as a strap below
/// the rim of an ear. This is how often the game looks again.
const ROUNDS: usize = 4;

/// The hair stays this far below the inner side of the mask, and at least this
/// far above the skin, in metres.
const UNDER_MASK: f32 = 0.0015;
const OVER_SKIN: f32 = 0.0005;

/// Beside the mask, the hair stays higher above the skin, by half of the distance to
/// the mask and by at most this much, in metres. Strands have gaps, and a layer that
/// lies directly on the rim of an ear would show it. Hair that is 1.2 mm higher reaches
/// the outer side of a thin strap beside it.
const BESIDE: f32 = 0.0006;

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

/// An edge of the hair is cut in the middle when a place on it would lie more than
/// `OVER` metres above the pressed hair, or more than `BELOW` metres under it. For
/// each metre from the edge of the mask, `LOOSE` metres more are allowed. Beside the
/// mask, an edge is also cut when it would go more than `THROUGH` metres below the
/// lowest place of the pressed hair. The edge is looked at every `STEP` metres. An
/// edge that is not longer than `SHORTEST` metres stays whole.
const OVER: f32 = 0.0008;
const BELOW: f32 = 0.003;
const THROUGH: f32 = 0.001;
const LOOSE: f32 = 0.3;
const STEP: f32 = 0.002;
const SHORTEST: f32 = 0.003;

/// How far apart the places are at which the hair is measured, in metres. It is less
/// than the squares of the directions are wide on a head.
const BETWEEN: f32 = 0.004;

/// More than the radius of any head with its hair, in metres. A much larger
/// number would make the values between two directions inexact.
const FAR: f32 = 1.0;

/// How many heads under a mask and how many masks with a moved band stay in
/// memory.
const HEADS_KEPT: usize = 12;
const MASKS_KEPT: usize = 24;

static HEADS: Kept<Option<ModelIr>> = Kept::new(HEADS_KEPT);
static MASKS: Kept<Moved> = Kept::new(MASKS_KEPT);

/// A mask as it lies on a head. It has a name of its own when its shape changed.
struct Moved {
    full: ModelIr,
    /// The place of the mask on the hook.
    place: Mat4,
    wide: Option<Wide>,
    /// The band, and the name of its node.
    band: Option<(Band, String)>,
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

    /// The parts of the head `ir` whose nodes have names that start with one of `names`.
    fn head(ir: &ModelIr, from_model: Mat4, names: &[&str]) -> Self {
        let mut shell = Self::default();
        for mesh in ir.meshes.iter().filter(|mesh| part_of(ir, mesh, names)) {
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

/// How far forward the mask has to move so that its nearest place in front of the face
/// is `gap` metres from the skin.
fn forward(skin: &Shell, mask: &Shell, gap: f32) -> f32 {
    let skin = front(skin, false);
    let high = ((FRONT.1 + FRONT.2) / SQUARE).round() as usize + 1;
    let level = |at: usize| {
        let beside = |at: Option<usize>| at.and_then(|at| skin.get(at)).copied();
        let sides = beside(at.checked_sub(high)).zip(beside(at.checked_add(high)));
        sides.is_some_and(|(a, b)| (a - b).abs() <= STEEP * 2.0 * SQUARE)
    };
    let mut gaps: Vec<f32> = (skin.iter().zip(front(mask, true)).enumerate())
        .filter(|(at, _)| level(*at))
        .map(|(_, (skin, mask))| mask - skin)
        .filter(|gap| GAPS.contains(gap))
        .collect();
    if gaps.is_empty() {
        return 0.0;
    }
    let nearest = (gaps.len() as f32 * NEARER) as usize;
    let (_, nearest, _) = gaps.select_nth_unstable_by(nearest, f32::total_cmp);
    (gap - *nearest).clamp(-MOST, MOST)
}

/// Where a mask lies on the skin and the lashes `skin` of a head, in the space of the
/// hook. The head has `size` times the size that the mask was made for, and the mask gets
/// the same size. The hook moves with the face when the head grows, so the mask grows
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

/// Where the lines out of the middle of a head meet its skin.
struct Lines {
    middle: Vec3,
    cube: Cube,
    /// The number of the line, the distance, and whether the line leaves the head there.
    /// The list goes from the inside to the outside.
    met: Vec<(usize, f32, bool)>,
}

impl Lines {
    fn new(skin: &Shell, cube: Cube) -> Option<Self> {
        let middle = middle_of(skin)?;
        let mut met = Vec::new();
        rays(skin, middle, cube, |at, far, leaves| {
            met.push((at, far, leaves))
        });
        met.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        Some(Self { middle, cube, met })
    }

    /// The places where the lines meet a mask: the number of the line, how far out the
    /// place is, and how far out the mask reaches on that line.
    fn on(&self, mask: &Shell) -> Vec<(usize, f32, f32)> {
        let mut all = Vec::new();
        let mut outer = vec![0.0f32; self.cube.directions()];
        rays(mask, self.middle, self.cube, |at, far, _| {
            all.push((at, far, 0.0));
            outer[at] = outer[at].max(far);
        });
        for (at, _, most) in &mut all {
            *most = outer[*at];
        }
        all
    }

    /// How far a place of a mask on the line `at` has to move out so that no skin comes
    /// through it. The mask reaches as far as `outer` there. None when nothing comes
    /// through.
    fn missing(&self, at: usize, far: f32, outer: f32) -> Option<f32> {
        let next = (self.met).partition_point(|met| (met.0, met.1) <= (at, far));
        let &(line, skin, leaves) = self.met.get(next)?;
        let deep = skin - far;
        let missing = (deep + CLEAR).min(skin + COVER - outer);
        let inside = line == at && leaves && (TOUCH..WIDE_MOST).contains(&deep);
        (inside && missing > TOUCH).then_some(missing)
    }
}

/// The width that a mask gets on a narrow head, as a share of its own width. Its nearest
/// place is then `gap` metres from the skin. `firm` gives the mask without its band at a
/// place.
fn narrow(skin: &Shell, place: Mat4, gap: f32, firm: impl Fn(Mat4) -> Shell) -> f32 {
    let Some(lines) = Lines::new(skin, SIDES) else {
        return 1.0;
    };
    let free = |share: f32| {
        let mask = lines.on(&firm(Mat4::from_scale(Vec3::new(share, 1.0, 1.0)) * place));
        let through = (mask.iter())
            .filter(|&&(at, far, outer)| lines.missing(at, far - gap, outer - gap).is_some())
            .count();
        through as f32 <= mask.len() as f32 * NEARER
    };
    if !free(1.0) {
        return 1.0;
    }
    let (mut low, mut high) = (1.0 - NARROW_MOST, 1.0);
    for _ in 0..NARROW_STEPS {
        let share = f32::midpoint(low, high);
        if free(share) {
            high = share;
        } else {
            low = share;
        }
    }
    high
}

/// How far a mask has to move out in each direction, so that a wide head does not come
/// through its sides. Lines out are those of `outward`.
struct Wide {
    middle: Vec3,
    shift: Around,
}

impl Wide {
    /// None when the head comes through no part of the mask.
    fn new(skin: &Shell, mask: &Shell) -> Option<Self> {
        let skin = Lines::new(skin, FINE)?;
        let mask = skin.on(mask);
        let all = || 0..COARSE.directions();
        let lines: Vec<(Vec3, f32)> = all().map(|at| line(COARSE.direction(at))).collect();
        let mut shift = Around {
            cube: COARSE,
            values: vec![0.0; COARSE.directions()],
        };
        for _ in 0..ROUNDS {
            // How far each direction still has to move, and how far out the mask is there.
            let mut more = vec![(0.0f32, 0.0f32); COARSE.directions()];
            for &(at, far, outer) in &mask {
                let way = FINE.direction(at);
                let moved = shift.at(way);
                let Some(missing) = skin.missing(at, far + moved, outer + moved) else {
                    continue;
                };
                for (near, _) in COARSE.around(way) {
                    if missing > more[near].0 {
                        more[near] = (missing, far);
                    }
                }
            }
            for (at, (more, _)) in more.iter_mut().enumerate().filter(|(_, more)| more.0 > 0.0) {
                *more += shift.values[at];
            }
            let mut done = true;
            for (from, &(whole, far)) in more.iter().enumerate().filter(|(_, more)| more.0 > 0.0) {
                done = false;
                for at in all() {
                    let ((a, high), (b, low)) = (lines[at], lines[from]);
                    let way = ((a - b) * far + Vec3::Z * (high - low)).length_squared();
                    let left = (1.0 - way / (ALONG * ALONG)).max(0.0);
                    let shift = &mut shift.values[at];
                    *shift = shift.max((whole * left * left).min(WIDE_MOST));
                }
            }
            if done {
                break;
            }
        }
        let middle = skin.middle;
        (shift.values.iter().any(|shift| *shift > 0.0)).then_some(Self { middle, shift })
    }

    /// Where the point `point` of the mask lies, and by how much it moved out.
    fn point(&self, point: Vec3) -> Vec3 {
        let (way, _) = outward(point - self.middle);
        point + line(way).0 * self.shift.at(way)
    }

    /// Moves the mask `mask`, which lies at the place `on_hook` in the space of the
    /// hook.
    fn apply(&self, mask: &mut ModelIr, on_hook: Mat4) {
        for mesh in &mut mask.meshes {
            let place = on_hook * to_mat4(&mask.nodes[mesh.node].world);
            let back = place.inverse();
            for at in &mut mesh.positions {
                let now = self.point(place.transform_point3(Vec3::from_array(*at)));
                *at = back.transform_point3(now).to_array();
            }
        }
    }
}

/// The mask `mask` as it lies on the head `head` with the skin `skin`, and its
/// place in the space of the hook. A mask whose shape changed has a name of its own.
/// `from_model` goes from the space of the head to that of the hook.
fn fit(
    resolver: &Resolver,
    (head, from_model, skin): (&ModelIr, Mat4, &Shell),
    mask: ModelIr,
) -> Result<(ModelIr, Mat4), String> {
    if skin.points.is_empty() {
        return Ok((mask, Mat4::IDENTITY));
    }
    let MaskWear {
        face_gap,
        side_gap,
        band,
    } = crate::model_file::mask_wear(resolver, &mask.name);
    let size = head.face.as_ref().map_or(1.0, |face| face.file.size());
    let is_band = |mesh: &MeshIr| (band.iter()).any(|(band, _)| part_of(&mask, mesh, &[band]));
    // The visor of a mask stays in front of the lashes too.
    let face = Shell::head(head, from_model, &[SKIN, LASHES]);
    let mut sum = FixedHasher.build_hasher();
    face.sum(&mut sum);
    Shell::mask(&mask, Mat4::IDENTITY, |_| true).sum(&mut sum);
    let band_gap = band.as_ref().map(|band| band.1);
    for number in [Some(size), face_gap, side_gap, band_gap] {
        sum.write_u32(number.map_or(u32::MAX, f32::to_bits));
    }
    sum.write(band.as_ref().map_or("", |band| &band.0).as_bytes());
    let name = format!("{}{MADE}{:016x}", mask.name, sum.finish());
    let moved = MASKS.get(name.clone(), || {
        let start = Instant::now();
        let firm = |place: Mat4| Shell::mask(&mask, place, |mesh| !is_band(mesh));
        let place = place(&face, size, face_gap, firm);
        let share = side_gap.map_or(1.0, |gap| narrow(skin, place, gap, firm));
        let place = Mat4::from_scale(Vec3::new(share, 1.0, 1.0)) * place;
        let mut full = mask.clone();
        let wide = Wide::new(skin, &firm(place));
        if let Some(wide) = &wide {
            wide.apply(&mut full, place);
        }
        bevy::log::debug!(
            "{name}: the mask is {:.1}% narrower and moves out by up to {:.1} mm, found in {} ms",
            (1.0 - share) * 100.0,
            (wide.iter().flat_map(|wide| &wide.shift.values)).fold(0.0, |a, b| f32::max(a, *b)) * 1000.0,
            start.elapsed().as_millis()
        );
        let band = band.as_ref().and_then(|(node, gap)| {
            let shell = Shell::mask(&full, place, is_band);
            let Some(band) = Band::new(skin, &shell, *gap) else {
                bevy::log::warn!("{}: no band {node} around the head", mask.name);
                return None;
            };
            let ends = band.shifts.iter().map(|shift| shift * 1000.0);
            bevy::log::debug!(
                "{name}: the band moves by {:.1} mm at the back and by {:.1} to {:.1} mm around the head",
                band.shifts[ANGLES / 2] * 1000.0,
                ends.clone().fold(f32::INFINITY, f32::min),
                ends.fold(f32::NEG_INFINITY, f32::max),
            );
            band.apply(&mut full, node, place);
            Some((band, node.clone()))
        });
        if wide.is_some() || band.is_some() {
            full.name.clone_from(&name);
        }
        Ok(Moved {
            full,
            place,
            wide,
            band,
        })
    })?;
    Ok((moved.full.clone(), moved.place))
}

/// The mask `mask` as it lies on the head `head`, and its place in the space of
/// the hook with the number `hook`. None when it lies as it hangs.
pub(crate) fn on_head(
    resolver: &Resolver,
    (head, hook): (&ModelIr, usize),
    mask: ModelIr,
) -> Result<(ModelIr, Option<Mat4>), String> {
    let from_model = to_mat4(&head.nodes[hook].world).inverse();
    let skin = Shell::head(head, from_model, &[SKIN]);
    let (mask, place) = fit(resolver, (head, from_model, &skin), mask)?;
    Ok((mask, (place != Mat4::IDENTITY).then_some(place)))
}

/// Gives `smaller`, a smaller model of the mask `full`, the same shape as `full` has on
/// a head. The answer is whether it fits to `full` now.
pub(crate) fn same_shape(full: &str, smaller: &mut ModelIr) -> bool {
    if !full.contains(MADE) {
        return true;
    }
    let moved = MASKS.find(full);
    let Some(moved) = moved.as_deref() else {
        return false;
    };
    if let Some(wide) = &moved.wide {
        wide.apply(smaller, moved.place);
    }
    if let Some((band, node)) = &moved.band {
        band.apply(smaller, node, moved.place);
    }
    true
}

/// The directions from the middle of the head to the corners of the squares on a
/// cube. The number is how many squares an edge of the cube has.
#[derive(Clone, Copy)]
struct Cube(usize);

/// One number for each direction from the middle of the head.
struct Around {
    cube: Cube,
    values: Vec<f32>,
}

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

impl Cube {
    fn corners(self) -> usize {
        self.0 + 1
    }

    fn directions(self) -> usize {
        6 * self.corners() * self.corners()
    }

    /// The place of a direction on the side `side` of the cube, in squares.
    fn on_side(self, way: Vec3, side: usize) -> Option<[f32; 2]> {
        let [axis, row, column] = axes(side);
        let out = way.dot(axis);
        let square = |along: f32| (along / out + 1.0) * self.0 as f32 / 2.0;
        (out > 1e-6).then(|| [square(way.dot(row)), square(way.dot(column))])
    }

    fn direction(self, number: usize) -> Vec3 {
        let corners = self.corners();
        let (side, at) = (number / (corners * corners), number % (corners * corners));
        let [axis, row, column] = axes(side);
        let along = |at: usize| at as f32 * 2.0 / self.0 as f32 - 1.0;
        axis + row * along(at / corners) + column * along(at % corners)
    }

    /// The four directions around `way` and their shares.
    fn around(self, way: Vec3) -> [(usize, f32); 4] {
        let far = way.abs().max_element();
        let axis = (0..3).find(|&axis| way[axis].abs() == far).unwrap_or(0);
        let side = 2 * axis + usize::from(way[axis] < 0.0);
        let [row, column] = self.on_side(way, side).unwrap_or([0.0; 2]);
        let cell = |at: f32| {
            let first = at.clamp(0.0, (self.0 - 1) as f32).floor();
            (first as usize, (at - first).clamp(0.0, 1.0))
        };
        let ((row, down), (column, along)) = (cell(row), cell(column));
        let corners = self.corners();
        let number = |r: usize, c: usize| (side * corners + row + r) * corners + column + c;
        [
            (number(0, 0), (1.0 - down) * (1.0 - along)),
            (number(0, 1), (1.0 - down) * along),
            (number(1, 0), down * (1.0 - along)),
            (number(1, 1), down * along),
        ]
    }

    /// How far out `shell` reaches in each direction, and 0 where it does not.
    fn farthest(self, shell: &Shell, middle: Vec3) -> Vec<f32> {
        let mut farthest = vec![0.0f32; self.directions()];
        rays(shell, middle, self, |at, far, _| {
            farthest[at] = farthest[at].max(far);
        });
        farthest
    }
}

impl Around {
    fn at(&self, way: Vec3) -> f32 {
        (self.cube.around(way).iter())
            .map(|(at, share)| self.values[*at] * share)
            .sum()
    }
}

/// Calls `hit` for each direction of `cube` from `middle` that meets a triangle of
/// `shell`, with the number of the direction, the distance and whether the line meets the
/// back of the triangle, so that it leaves what is inside of the shell.
fn rays(shell: &Shell, middle: Vec3, cube: Cube, mut hit: impl FnMut(usize, f32, bool)) {
    let count = cube.corners();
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
        // A corner of a small triangle lies behind a side only when all of the triangle
        // is far from the squares of that side.
        let near = corners
            .iter()
            .map(|corner| corner.length())
            .fold(FAR, f32::min);
        let small = [(0, 1), (1, 2), (2, 0)]
            .iter()
            .all(|&(a, b)| corners[a].distance(corners[b]) < near / 2.0);
        for side in 0..6 {
            let flat = corners.map(|corner| cube.on_side(corner, side));
            let (rows, columns) = match flat {
                [None, None, None] => continue,
                [Some(a), Some(b), Some(c)] => {
                    let [rows, columns] = [0, 1].map(|n| {
                        let low = a[n].min(b[n]).min(c[n]);
                        between(low, a[n].max(b[n]).max(c[n]), count)
                    });
                    (rows, columns)
                }
                _ if small => continue,
                // One corner lies behind this side, so the triangle may cover all of it.
                _ => (0..count, 0..count),
            };
            for number in rows.flat_map(|row| {
                (columns.clone()).map(move |column| (side * count + row) * count + column)
            }) {
                let way = cube.direction(number);
                let along = height / normal.dot(way);
                let at = way * along;
                // A line along the edge between two triangles has to meet one of them.
                let inside = [(0, 1), (1, 2), (2, 0)].iter().all(|&(a, b)| {
                    let edge = corners[b] - corners[a];
                    edge.cross(at - corners[a]).dot(normal) >= -1e-4 * normal.length_squared()
                });
                if along.is_finite() && along > 0.0 && inside {
                    hit(number, at.length(), height > 0.0);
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
    /// How far it is to the mask, and `REACH` at most.
    way: Around,
}

impl Press {
    /// `hair` are places all over the hair. None when the mask covers none of it.
    fn new(skin: &Shell, mask: &Shell, hair: &[Vec3]) -> Option<Self> {
        let middle = middle_of(skin)?;
        let surface = COARSE.farthest(skin, middle);
        let mut inner = vec![FAR; COARSE.directions()];
        rays(mask, middle, COARSE, |at, far, _| {
            if far > surface[at] - IN_SKIN {
                inner[at] = inner[at].min(far);
            }
        });
        // A narrow band can lie between two directions.
        for point in &mask.points {
            let (way, far) = outward(*point - middle);
            for (at, _) in COARSE.around(way) {
                if far > surface[at] - IN_SKIN {
                    inner[at] = inner[at].min(far);
                }
            }
        }
        let mut reach = vec![0.0f32; COARSE.directions()];
        for point in hair {
            let (way, far) = outward(*point - middle);
            for (at, _) in COARSE.around(way) {
                reach[at] = reach[at].max(far);
            }
        }
        let all = || 0..COARSE.directions();
        let lines: Vec<(Vec3, f32)> = all().map(|at| line(COARSE.direction(at))).collect();
        let covered: Vec<usize> = all().filter(|&at| inner[at] < FAR).collect();
        let grown: Vec<usize> = all().filter(|&at| reach[at] > 0.0).collect();
        // How far two lines are apart at the distance `far`, when it is little enough
        // to matter.
        let apart = |a: usize, b: usize, far: f32| {
            let ((a, high), (b, low)) = (lines[a], lines[b]);
            let way = ((a - b) * far + Vec3::Z * (high - low)).length_squared();
            (way < REACH * REACH).then(|| way.sqrt())
        };
        let mut limit = vec![FAR; COARSE.directions()];
        let mut near = vec![REACH; COARSE.directions()];
        let mut pressed = false;
        for &at in &grown {
            for &from in &covered {
                let Some(way) = apart(at, from, inner[from]) else {
                    continue;
                };
                near[at] = near[at].min(way);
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
        let mut fine = FINE.farthest(skin, middle);
        // The crest of a rim lies between two directions.
        for point in &skin.points {
            let (way, far) = outward(*point - middle);
            for (at, _) in FINE.around(way) {
                fine[at] = fine[at].max(far);
            }
        }
        // An ear can come close to the outer side of the mask, and the hair stays below
        // that side.
        for (skin, mask) in fine.iter_mut().zip(FINE.farthest(mask, middle)) {
            if mask > 0.0 {
                *skin = skin.min(mask - 2.0 * OVER_SKIN);
            }
        }
        let coarse = |values| Around {
            cube: COARSE,
            values,
        };
        Some(Self {
            middle,
            skin: Around {
                cube: FINE,
                values: fine,
            },
            limit: coarse(limit),
            hair: coarse(even),
            way: coarse(near),
        })
    }

    /// How far out the pressed hair lies at least.
    fn floor(&self, way: Vec3) -> f32 {
        self.skin.at(way) + OVER_SKIN + (self.way.at(way) * 0.5).min(BESIDE)
    }

    /// Where a point of the hair lies under the mask.
    fn point(&self, point: Vec3) -> Vec3 {
        let from = point - self.middle;
        let (way, far) = outward(from);
        let floor = self.floor(way);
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

/// Cuts the triangles of the hair where they would not follow the pressed hair. The
/// points of a strand can be 3 cm apart, and a straight piece between two of them
/// would run over a narrow band. `points` gets the new points at its end. The answer
/// has the two points between which each new point lies in the middle. The points are
/// not pressed yet.
fn cut(points: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>, press: &Press) -> Vec<[u32; 2]> {
    let strays = |from: Vec3, to: Vec3| {
        let long = from.distance(to);
        if long <= SHORTEST {
            return false;
        }
        let ends = [from, to].map(|end| press.point(end));
        let steps = (long / STEP).ceil();
        (1..steps as usize).any(|step| {
            let part = step as f32 / steps;
            let at = from.lerp(to, part);
            let (now, straight) = (press.point(at), ends[0].lerp(ends[1], part));
            let off = now.distance(straight);
            let [(_, now), (way, straight)] = [now, straight].map(|at| outward(at - press.middle));
            // The skin would come through the hair beside the mask, for example the rim
            // of an ear.
            let floor = press.floor(way);
            if straight < floor - THROUGH && now > floor - OVER_SKIN && press.way.at(way) > 0.0 {
                return true;
            }
            let fine = if straight > now { OVER } else { BELOW };
            off > fine && off > fine + LOOSE * press.way.at(outward(at - press.middle).0)
        })
    };
    let mut parents = Vec::new();
    // The new point on each edge that was looked at. Two triangles with the same
    // edge get the same point, so the cut leaves no gap between them.
    let mut known: HashMap<[u32; 2], Option<u32>> = HashMap::default();
    let edges = |[a, b, c]: [u32; 3]| {
        [[a, b], [b, c], [c, a]].map(|[from, to]| [from.min(to), from.max(to)])
    };
    // The triangles that may still have to be cut. The others are done.
    let mut open = std::mem::take(triangles);
    loop {
        if open.is_empty() {
            // A triangle was cut later than the one beside it, at the same edge.
            let (again, done) = (std::mem::take(triangles).into_iter())
                .partition(|triangle| edges(*triangle).iter().any(|edge| known[edge].is_some()));
            (open, *triangles) = (again, done);
            if open.is_empty() {
                return parents;
            }
        }
        for edge in open.iter().flat_map(|triangle| edges(*triangle)) {
            known.entry(edge).or_insert_with(|| {
                let [low, high] = edge.map(|end| points[end as usize]);
                strays(low, high).then(|| halve(points, &mut parents, edge))
            });
        }
        // Where an edge of a triangle is cut, its longest edge is cut too. Without
        // this rule, a thin triangle gets a new edge as long as the old one, and the
        // cutting never ends.
        loop {
            let before = points.len();
            for triangle in &open {
                let own = edges(*triangle);
                if own.iter().any(|edge| known[edge].is_some()) {
                    let longest = own[longest(points, *triangle)];
                    if known[&longest].is_none() {
                        known.insert(longest, Some(halve(points, &mut parents, longest)));
                    }
                }
            }
            if points.len() == before {
                break;
            }
        }
        let mut smaller = Vec::new();
        for triangle in open {
            let turn = longest(points, triangle);
            let [a, b, c] = [0, 1, 2].map(|at| triangle[(turn + at) % 3]);
            // The longest edge goes from a to b now.
            match edges([a, b, c]).map(|edge| known[&edge]) {
                [None, ..] => triangles.push(triangle),
                [Some(ab), None, None] => smaller.extend([[a, ab, c], [ab, b, c]]),
                [Some(ab), Some(bc), None] => {
                    smaller.extend([[a, ab, c], [ab, b, bc], [ab, bc, c]]);
                }
                [Some(ab), None, Some(ca)] => {
                    smaller.extend([[a, ab, ca], [ab, c, ca], [ab, b, c]]);
                }
                [Some(ab), Some(bc), Some(ca)] => {
                    smaller.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
                }
            }
        }
        open = smaller;
    }
}

/// Places all over the triangles of the hair, at most `BETWEEN` metres apart.
fn on_hair(points: &[Vec3], triangles: &[[u32; 3]]) -> Vec<Vec3> {
    let mut all = points.to_vec();
    for triangle in triangles {
        let [a, b, c] = triangle.map(|at| points[at as usize]);
        let long = a.distance(b).max(b.distance(c)).max(c.distance(a));
        let steps = (long / BETWEEN).ceil().clamp(1.0, 100.0);
        if steps > 1.0 {
            for one in 0..=steps as usize {
                all.extend(
                    (0..=steps as usize - one)
                        .map(|other| a + ((b - a) * one as f32 + (c - a) * other as f32) / steps),
                );
            }
        }
    }
    all
}

/// Adds the point in the middle of an edge, and gives its number.
fn halve(points: &mut Vec<Vec3>, parents: &mut Vec<[u32; 2]>, edge: [u32; 2]) -> u32 {
    let [from, to] = edge.map(|end| points[end as usize]);
    points.push(from.midpoint(to));
    parents.push(edge);
    points.len() as u32 - 1
}

/// Which edge of the triangle is the longest one. The first edge goes from the first
/// corner to the second one. Of two edges with the same length, both triangles
/// beside them choose the same one.
fn longest(points: &[Vec3], triangle: [u32; 3]) -> usize {
    let long = |at: usize| {
        let [a, b] = [triangle[at], triangle[(at + 1) % 3]];
        let far = points[a as usize].distance_squared(points[b as usize]);
        (far, a.min(b), a.max(b))
    };
    let mut most = 0;
    for at in 1..3 {
        let (one, other) = (long(at), long(most));
        if one
            .0
            .total_cmp(&other.0)
            .then((one.1, one.2).cmp(&(other.1, other.2)))
            .is_gt()
        {
            most = at;
        }
    }
    most
}

/// Gives the mesh the points that `cut` made. Each one is the mean of its parents.
fn grow(mesh: &mut MeshIr, parents: &[[u32; 2]]) {
    /// Adds the new values to a list with one value for each point.
    fn add<T: Copy>(list: &mut Vec<T>, old: usize, parents: &[[u32; 2]], mean: impl Fn(T, T) -> T) {
        if list.len() == old {
            for pair in parents {
                let [a, b] = pair.map(|at| list[at as usize]);
                list.push(mean(a, b));
            }
        }
    }
    fn mean<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] {
        std::array::from_fn(|at| (a[at] + b[at]) / 2.0)
    }
    let old = mesh.positions.len();
    add(&mut mesh.positions, old, parents, mean);
    add(&mut mesh.normals, old, parents, |a, b| {
        let sum = Vec3::from_array(a) + Vec3::from_array(b);
        sum.try_normalize().map_or(a, |normal| normal.to_array())
    });
    add(&mut mesh.uv1, old, parents, mean);
    add(&mut mesh.uv2, old, parents, mean);
    if let Some(dangly) = &mut mesh.dangly {
        add(&mut dangly.constraints, old, parents, |a, b| (a + b) / 2.0);
        add(&mut dangly.rest, old, parents, mean);
    }
    if let Some(skin) = &mut mesh.skin
        && skin.vertex_joints.len() == old
        && skin.vertex_weights.len() == old
    {
        for pair in parents {
            let mut held: Vec<(u16, f32)> = Vec::with_capacity(8);
            for at in pair.map(|at| at as usize) {
                for (joint, weight) in skin.vertex_joints[at]
                    .into_iter()
                    .zip(skin.vertex_weights[at])
                {
                    match held.iter_mut().find(|(own, _)| *own == joint) {
                        Some((_, own)) => *own += weight,
                        None => held.push((joint, weight)),
                    }
                }
            }
            held.sort_by(|a, b| b.1.total_cmp(&a.1));
            held.resize(4, (0, 0.0));
            let sum: f32 = held.iter().map(|(_, weight)| weight).sum();
            let at = |slot: usize| held[slot];
            skin.vertex_joints.push([0, 1, 2, 3].map(|slot| at(slot).0));
            (skin.vertex_weights).push([0, 1, 2, 3].map(|slot| at(slot).1 / sum.max(1e-6)));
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
    let start = Instant::now();
    let mut hair = Shell::default();
    for (_, mesh) in hairs() {
        hair.add(mesh, place(mesh));
    }
    let press = Press::new(skin, mask, &on_hair(&hair.points, &hair.triangles))?;
    let mut made = ir.clone();
    made.name = name;
    made.id = asset_odyssey::model::fresh_id();
    let (mut before, mut after) = (0, 0);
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
        let mut points: Vec<Vec3> = (mesh.positions.iter())
            .map(|at| place.transform_point3(Vec3::from_array(*at)))
            .collect();
        let mut triangles = mesh.indices.as_chunks::<3>().0.to_vec();
        before += triangles.len();
        let parents = cut(&mut points, &mut triangles, &press);
        after += triangles.len();
        if !parents.is_empty() {
            grow(mesh, &parents);
            mesh.indices = triangles.into_flattened();
        }
        move_all(&mut mesh.positions);
        if let Some(dangly) = &mut mesh.dangly {
            move_all(&mut dangly.rest);
        }
    }
    info!(
        target: "viewer",
        "pressed the hair of {} below a mask in {} ms; triangles of the hair: {before}, now {after}",
        ir.name,
        start.elapsed().as_millis()
    );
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
        let skin = Shell::head(head, from_model, &[SKIN]);
        let (mask, place) = fit(resolver, (head, from_model, &skin), mask)?;
        let mask_shell = Shell::mask(&mask, place, |_| true);
        let mut sum = FixedHasher.build_hasher();
        mask_shell.sum(&mut sum);
        for mesh in &head.meshes {
            for number in mesh.positions.iter().flatten() {
                sum.write_u32(number.to_bits());
            }
            sum.write(mesh.texture.as_deref().unwrap_or("").as_bytes());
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

/// The middle of the round head in the checks of the hair.
#[cfg(feature = "probes")]
const MIDDLE: Vec3 = Vec3::new(0.0, -0.09, 0.01);

/// A place around the round head. The angle 0 is at the back.
#[cfg(feature = "probes")]
fn beside(angle: f32, radius: f32, height: f32) -> Vec3 {
    let (x, y) = angle.to_radians().sin_cos();
    MIDDLE + Vec3::new(x * radius, -y * radius, height)
}

/// Rows of points around the round head, from one angle to another in a number of
/// steps. Each row has its height and its radius.
#[cfg(feature = "probes")]
fn sheet((from, to, steps): (f32, f32, u32), rows: &[(f32, f32)]) -> Shell {
    let mut shell = Shell::default();
    for &(height, radius) in rows {
        let angle = |at: u32| from + (to - from) * at as f32 / steps as f32;
        (shell.points).extend((0..=steps).map(|at| beside(angle(at), radius, height)));
    }
    for row in 0..rows.len() as u32 - 1 {
        for at in 0..steps {
            let [a, b] = [row, row + 1].map(|row| row * (steps + 1) + at);
            (shell.triangles).extend([[a, b, a + 1], [a + 1, b, b + 1]]);
        }
    }
    shell
}

/// A round head with a radius of 10 cm.
#[cfg(feature = "probes")]
fn round_head() -> Shell {
    let rows: Vec<(f32, f32)> = (-30..=30)
        .map(|at| at as f32 * 0.003)
        .map(|z| (z, (0.01 - z * z).max(1e-6).sqrt()))
        .collect();
    sheet((-180.0, 180.0, 120), &rows)
}

/// The rim of an ear beside a mask stays below the pressed hair. The rim is 3 mm wide
/// at its crest and 6 mm at its foot, and it stands 12 mm out of the head. The ear
/// piece of the mask begins 1 mm beside it, and its inner side lies 8 mm deeper than
/// the crest. The hair before the pressing lies 6 mm above the rim, in strands with
/// points every 32 mm.
#[cfg(feature = "probes")]
fn rim_probe() -> Result<String, String> {
    // One degree is about 2 mm on this head. The crest is at the angle 60.
    const CREST: f32 = 0.112;
    let mut head = round_head();
    let add = |shell: &mut Shell, more: Shell| {
        let first = shell.points.len() as u32;
        shell.points.extend(more.points);
        (shell.triangles).extend(more.triangles.iter().map(|all| all.map(|at| at + first)));
    };
    // The rim has a flank, a crest and another flank.
    let heights: Vec<f32> = (-8..=8).map(|at| at as f32 * 0.002).collect();
    let across = [(58.5, 0.095), (59.2, CREST), (60.8, CREST), (61.5, 0.095)];
    for sides in across.windows(2) {
        let points = (sides.iter())
            .flat_map(|&(angle, radius)| heights.iter().map(move |&z| beside(angle, radius, z)))
            .collect();
        let count = heights.len() as u32;
        let triangles = (0..count - 1)
            .flat_map(|at| {
                [
                    [at, at + 1, at + count],
                    [at + 1, at + count, at + count + 1],
                ]
            })
            .collect();
        add(&mut head, Shell { points, triangles });
    }
    let (inner, outer) = (0.104, 0.124);
    let mut piece = sheet((62.0, 95.0, 30), &[(-0.015, inner), (0.015, inner)]);
    add(
        &mut piece,
        sheet((62.0, 95.0, 30), &[(-0.015, outer), (0.015, outer)]),
    );
    let mut seen = Vec::new();
    // The strands hang at four heights, so the rim crosses them at other places.
    for down in [0.0, 0.008, 0.016, 0.024] {
        let rows: Vec<(f32, f32)> = (0..5)
            .map(|at| (0.07 - down - at as f32 * 0.032, 0.118))
            .collect();
        let mut hair = sheet((20.0, 100.0, 27), &rows);
        let press = Press::new(&head, &piece, &on_hair(&hair.points, &hair.triangles));
        let press = press.ok_or("the ear piece pressed no hair")?;
        cut(&mut hair.points, &mut hair.triangles, &press);
        let mut lowest = f32::INFINITY;
        for corners in hair.corners() {
            let corners = corners.map(|at| press.point(at) - MIDDLE);
            for [a, b] in (0..=20).flat_map(|a| (0..=20 - a).map(move |b| [a, b])) {
                let [a, b] = [a, b].map(|part| part as f32 / 20.0);
                let at = corners[0] * a + corners[1] * b + corners[2] * (1.0 - a - b);
                let angle = at.x.atan2(-at.y).to_degrees();
                if at.z.abs() < 0.010 && (angle - 60.0).abs() < 0.8 {
                    lowest = lowest.min(at.truncate().length() - CREST);
                }
            }
        }
        seen.push(lowest);
    }
    sim::probe::check(
        seen.iter().all(|lowest| (0.0..0.05).contains(lowest)),
        format!(
            "the hair stays {} mm or more above the crest of the rim beside the mask, with the \
             strands at four heights",
            (seen.iter().map(|lowest| format!("{:.2}", lowest * 1000.0)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    )
}

/// Strands of hair with points that are 32 mm apart hang behind a round head, and a
/// band goes around them that is 4.6 mm high and 0.9 mm thick. The pressed strands lie
/// between the skin and the outer side of the band. Strands far from the band keep
/// their triangles.
#[cfg(feature = "probes")]
fn strand_probe() -> Result<String, String> {
    const BAND: f32 = 0.1003;
    const OUTER: f32 = BAND + 0.0009;
    let head = round_head();
    let sides = [(0.0007, BAND), (0.0007, OUTER), (0.0053, OUTER)];
    let around = [sides[0], sides[1], sides[2], (0.0053, BAND), sides[0]];
    let band = sheet((-100.0, 100.0, 90), &around);
    let (mut out, mut inside) = (f32::NEG_INFINITY, f32::INFINITY);
    let mut counts = Vec::new();
    // The strands hang at four heights, so the band crosses them at other places.
    for down in [0.0, 0.008, 0.016, 0.024] {
        let rows: Vec<(f32, f32)> = (0..5)
            .map(|at| (0.07 - down - at as f32 * 0.032, 0.115))
            .collect();
        let mut hair = sheet((-60.0, 60.0, 30), &rows);
        let places = on_hair(&hair.points, &hair.triangles);
        let press = Press::new(&head, &band, &places).ok_or("the band pressed no hair")?;
        let (points, triangles) = (hair.points.len(), hair.triangles.len());
        let parents = cut(&mut hair.points, &mut hair.triangles, &press);
        if hair.points.len() != points + parents.len() {
            return Err("a new point has no parents".into());
        }
        counts.push((triangles, hair.triangles.len()));
        for corners in hair.corners() {
            let corners = corners.map(|at| press.point(at) - MIDDLE);
            for [a, b] in (0..=20).flat_map(|a| (0..=20 - a).map(move |b| [a, b])) {
                let [a, b] = [a, b].map(|part| part as f32 / 20.0);
                let at = corners[0] * a + corners[1] * b + corners[2] * (1.0 - a - b);
                if (0.0007..=0.0053).contains(&at.z) {
                    let far = at.truncate().length();
                    out = out.max(far - OUTER);
                    inside = inside.min(far - (0.01 - at.z * at.z).sqrt());
                }
            }
        }
    }
    let mut far = sheet((-60.0, 60.0, 30), &[(-0.08, 0.115), (-0.112, 0.115)]);
    let press = Press::new(
        &head,
        &band,
        &sheet((-60.0, 60.0, 30), &[(0.02, 0.115)]).points,
    );
    let press = press.ok_or("the band pressed no hair")?;
    let whole = cut(&mut far.points, &mut far.triangles, &press).is_empty();

    let mut mesh = crate::remade::probes::strip(0, [0, 1], 3);
    grow(&mut mesh, &[[0, 2], [2, 4]]);
    let skin = mesh.skin.as_ref().ok_or("the skin is gone")?;
    let lists = [
        mesh.positions.len(),
        mesh.normals.len(),
        mesh.uv1.len(),
        skin.vertex_joints.len(),
        skin.vertex_weights.len(),
    ];
    let held = skin.vertex_weights[6..].to_vec();
    let grown = lists == [8; 5]
        && mesh.uv2.is_empty()
        && held
            .iter()
            .all(|all| (all.iter().sum::<f32>() - 1.0).abs() < 1e-5)
        && (held[0][0] - 0.75).abs() < 1e-5
        && (held[1][0] - 0.75).abs() < 1e-5;
    sim::probe::check(
        out < -2e-4 && inside > 0.0 && whole && grown,
        format!(
            "the strands lie {:.2} mm or more inside of the outer side of the band and {:.2} mm \
             or more above the skin, triangles before and after {counts:?}, strands far away stay \
             whole: {whole}, lists {lists:?} with weights {held:?}",
            out * -1000.0,
            inside * 1000.0
        ),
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
        ("headgear: long strands stay below a band", strand_probe()),
        (
            "headgear: the hair beside a mask covers the ear",
            rim_probe(),
        ),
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
