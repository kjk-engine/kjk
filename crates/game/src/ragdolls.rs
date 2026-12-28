//! Deaths as active ragdolls (`ragdoll`) with swing-accurate planar
//! dismemberment (`severing`).
//!
//! The moment a character's snapshots say it died, its body becomes solids
//! joined at its bones, in the pose drawn that frame and moving as its
//! character moved, struck by the blow that killed it. When a killing slash
//! cuts through the body, the exact 3D plane of the blade's sweep (`pass`)
//! splits the ragdoll into articulated `-` and `+` halves (`ragdoll::World::slice`),
//! waiting up to `DEFER_MAX_MS` if the visual blade has not yet crossed the
//! plane. After a waist/torso bisection, the pelvis side drops `hold` to zero
//! within `WAIST_COLLAPSE_MS` so the legs buckle naturally. Bodies at rest
//! sleep and cost nothing.
//!
//! View-side only: the sim's corpse (its origin, its hits) does not move
//! with it.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use collision::{Contents, UNIT};
use ragdoll::{Frame, Group, Material, Muscles, Side, SlicePlane, Solid, Template};
use sim::combat::fighter::{Location, Outcome};
use sim::combat::saber::Move;
use sim::combat::{Delivery, Fighter};
use sim::{SimId, Snapshot};

use crate::bolt_hits::BoltHit;
use crate::cast::{self, Blended, BodyRig, Rest};
use crate::dismemberment;
use crate::settings::DismemberMode;

/// The level's faces are taken in around each falling island's root, in a
/// box (metres). The box reaches 6 m below and 3 m above. To each side, it
/// reaches as far as the body does plus `REGATHER`, and at least 5 m.
const GATHER: [f32; 3] = [5.0, 6.0, 3.0];
/// A falling island takes in the faces around it again once its root has
/// moved this far (metres) from where they were last taken in.
const REGATHER: f32 = 2.5;
/// How many brushes of the level one thread works out the faces of. The first
/// body that falls in a place needs those of several hundred brushes.
const BRUSHES_ALONE: usize = 64;
/// A death animation of unknown length is taken to last this long (ms).
const DEATH_MS: f64 = 1500.0;
/// A joint this close to its part's node (metres) is at it.
const JOINT_AT_NODE: f32 = 0.001;
/// The muscles let go over the death animation (shares of its length):
/// the hold, from `HOLD` at once to nothing by `HOLD_GONE`; the tone, full
/// until `TONE_TIRES`, `TONE_DOWN` by its end, nothing `LIMP_MS` after.
const HOLD: f32 = 0.85;
const HOLD_GONE: f32 = 0.6;
const TONE_TIRES: f32 = 0.45;
const TONE_DOWN: f32 = 0.3;
const LIMP_MS: f64 = 700.0;
/// After a waist/torso cut separates pelvis from chest, `hold` on the pelvis
/// half ramps to zero over this many ms so the legs buckle immediately.
const WAIST_COLLAPSE_MS: f64 = 120.0;
/// Maximum wait (ms) for the blade to visually cross the slice plane before
/// firing a deferred cut anyway.
const DEFER_MAX_MS: f64 = 150.0;
/// How much of the killing blow (`blow`) is upward.
const BLOW_LIFT: f32 = 0.15;
/// How long a living body takes to ease from its fall's last pose into its
/// own pose as it gets up (ms, `Ragdolls::rise_eased`).
pub(crate) const RISE_MS: f64 = 300.0;

/// How strongly a body still follows its death animation `since_ms` into
/// it (`length_ms` long).
fn muscles(since_ms: f64, length_ms: f64) -> Muscles {
    let t = (since_ms / length_ms.max(1.0)) as f32;
    let ease = |from: f32, to: f32| {
        let x = ((t - from) / (to - from)).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let tone = if t < 1.0 {
        1.0 - (1.0 - TONE_DOWN) * ease(TONE_TIRES, 1.0)
    } else {
        TONE_DOWN * (1.0 - ((since_ms - length_ms) / LIMP_MS) as f32).max(0.0)
    };
    Muscles {
        hold: HOLD * (1.0 - ease(0.0, HOLD_GONE)),
        tone,
    }
}

/// How hard a weapon's killing blow throws a body (N·s).
fn blow(weapon: Option<Delivery>) -> f32 {
    match weapon {
        Some(Delivery::Saber(_)) => 32.0,
        Some(Delivery::Melee) => 26.0,
        Some(Delivery::Blaster(_)) => 24.0,
        Some(Delivery::Unarmed | Delivery::Baton) => 16.0,
        None => 0.0,
    }
}

/// How far back from its hit a killing stroke's pass is searched (ms), how
/// near any body solid a blade must have passed (metres), and the most a
/// severed half is put ahead for being seen late (s).
const PASS_MS: f64 = 250.0;
const PASS_NEAR: f32 = 0.65;
/// Maximum surface distance (m) from a vibroblade's swept pass to an arm, leg,
/// or head solid when the sim hit landed on the torso or a different limb:
/// only severs a limb/head that the blade genuinely crossed.
const BLADE_LIMB_NEAR: f32 = 0.12;
/// Edged melee (vibroblade/sword) dismemberment chance (%) in `Full` and
/// `Classic` modes (arms, legs, and head only — never torso), plus a modest
/// bonus on dramatic/multi-kills instead of a lightsaber-style 100% guarantee.
const BLADE_CHANCE_FULL: u64 = 25;
const BLADE_CHANCE_CLASSIC: u64 = 16;
const BLADE_DRAMATIC_BONUS: u64 = 15;
const AHEAD: f64 = 0.03;
/// Minimum blade sweep speed (m/s) required for a genuine slashing cut.
const MIN_SWING_SPEED: f32 = 1.15;
/// Minimum `|blade_axis x swing_dir|` to distinguish a slash from a thrust/stab.
const MIN_SLASH_CROSS: f32 = 0.22;
/// Minimum solid extent (m) required on each side of a cut plane (anti-sliver).
const MIN_HALF_EXTENT: f32 = 0.075;
/// How much history the view keeps (ms): what a moment is blended from, and
/// a killing stroke's pass before its hit.
pub const KEPT_MS: f64 = PASS_MS + 100.0;

/// A blade's swept pass through a victim's solids (Game Z-up metres).
#[derive(Debug, Clone, Copy)]
pub struct SwingPass {
    pub ms: f64,
    pub part: usize,
    pub point: Vec3,
    pub blade: Vec3,
    pub velocity: Vec3,
    pub speed: f32,
}

/// Closest points between two 3D segments `(p1, q1)` and `(p2, q2)`.
fn closest_seg_seg(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (Vec3, Vec3, f32) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.length_squared();
    let e = d2.length_squared();
    let f = d2.dot(r);
    let (s, t) = if a <= 1.0e-10 && e <= 1.0e-10 {
        (0.0, 0.0)
    } else if a <= 1.0e-10 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1.0e-10 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > 1.0e-10 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let t_nom = b * s + f;
            let t = if t_nom < 0.0 {
                s = (-c / a).clamp(0.0, 1.0);
                0.0
            } else if t_nom > e {
                s = ((b - c) / a).clamp(0.0, 1.0);
                1.0
            } else {
                t_nom / e
            };
            (s, t)
        }
    };
    let c1 = p1 + d1 * s;
    let c2 = p2 + d2 * t;
    (c1, c2, s)
}

/// Closest point on `solid` (at world `place`) to blade segment `(hilt, tip)`:
/// returns `(distance_to_surface, point_on_solid_center, blade_t)`.
fn blade_to_solid(hilt: Vec3, tip: Vec3, solid: &Solid, place: Frame) -> (f32, Vec3, f32) {
    match *solid {
        Solid::Capsule {
            ends: [a, b],
            radius,
        } => {
            let wa = place.point(a);
            let wb = place.point(b);
            let (on_blade, on_cap, s) = closest_seg_seg(hilt, tip, wa, wb);
            let dist = (on_blade.distance(on_cap) - radius).max(0.0);
            (dist, on_cap, s)
        }
        Solid::Cuboid { centre, turn, half } => {
            let wc = place.point(centre);
            let ab = tip - hilt;
            let s = ((wc - hilt).dot(ab) / ab.length_squared().max(1.0e-10)).clamp(0.0, 1.0);
            let on_blade = hilt + ab * s;
            // Transform blade point into cuboid local space and clamp to box surface.
            let inv_rot = (place.rotation * turn).inverse();
            let local = inv_rot * (on_blade - wc);
            let clamped = local.clamp(-half, half);
            let dist = local.distance(clamped);
            let on_box = wc + (place.rotation * turn) * clamped;
            (dist, on_box, s)
        }
    }
}

/// Extends snapshot blade tracking (`blade_fx::blade_segments`) across every
/// solid of the victim's body, interpolating between the two snapshots around
/// the closest pass for smooth, co-op-deterministic swing-plane reconstruction.
#[allow(clippy::too_many_arguments)]
fn find_swing_pass(
    history: &[Arc<Snapshot>],
    level: &sim::Level,
    striker: SimId,
    (template, places): (&Template, &[Frame]),
    hit_ms: f64,
    prefer_part: usize,
    allowed_parts: Option<&[bool]>,
    prefer_group: Option<Group>,
    max_dist: f32,
    other_group_max_dist: f32,
) -> Option<SwingPass> {
    // Collect striker's blade segments over `[hit_ms - PASS_MS, hit_ms + 30 ms]`, grouped by blade slot.
    let mut by_slot: BTreeMap<usize, Vec<(f64, Vec3, Vec3)>> = BTreeMap::new();
    for s in history
        .iter()
        .filter(|s| (hit_ms - PASS_MS..=hit_ms + 30.0).contains(&(s.time_ms as f64)))
    {
        let objects = sim::Instances::in_snapshot(level, s);
        let Some(entity) = cast::entity(s, striker) else {
            continue;
        };
        for (slot, hilt, tip) in
            crate::blade_fx::blade_segments(entity, (&objects, s.time_ms), level)
        {
            by_slot
                .entry(slot)
                .or_default()
                .push((s.time_ms as f64, hilt * UNIT, tip * UNIT));
        }
    }

    let prefer_pos = places.get(prefer_part).map_or(places[0].translation, |f| {
        f.point(template.parts[prefer_part].solid.centre())
    });

    let mut best: Option<(f32, SwingPass)> = None;
    for samples in by_slot.values() {
        if samples.len() < 2 {
            continue;
        }
        // Test sub-interpolated steps between each consecutive pair of snapshots.
        const SUBS: usize = 4;
        for i in 0..(samples.len() - 1) {
            let (t0, h0, e0) = samples[i];
            let (t1, h1, e1) = samples[i + 1];
            let dt = ((t1 - t0) / 1000.0) as f32;
            if dt <= 1.0e-4 {
                continue;
            }
            for step in 0..=SUBS {
                let f = step as f32 / SUBS as f32;
                let ms = t0 + (t1 - t0) * f64::from(f);
                let hilt = h0.lerp(h1, f);
                let tip = e0.lerp(e1, f);
                let blade = (tip - hilt).normalize_or_zero();
                if blade.length_squared() < 0.5 {
                    continue;
                }
                for (pi, (part, &place)) in template.parts.iter().zip(places).enumerate() {
                    if allowed_parts.is_some_and(|m| !m.get(pi).copied().unwrap_or(false)) {
                        continue;
                    }
                    let limit = match prefer_group {
                        Some(g) if part.group != g => other_group_max_dist,
                        _ => max_dist,
                    };
                    let (surf_dist, solid_pt, along) =
                        blade_to_solid(hilt, tip, &part.solid, place);
                    if surf_dist > limit {
                        continue;
                    }
                    // Multi-snapshot chord velocity at `along` to eliminate single-frame jitter.
                    let before = i.saturating_sub(1);
                    let after = (i + 2).min(samples.len() - 1);
                    let chord_dt = ((samples[after].0 - samples[before].0) / 1000.0) as f32;
                    let vel = if chord_dt > 1.0e-4 {
                        let pb = samples[before].1.lerp(samples[before].2, along);
                        let pa = samples[after].1.lerp(samples[after].2, along);
                        (pa - pb) / chord_dt
                    } else {
                        let pb = h0.lerp(e0, along);
                        let pa = h1.lerp(e1, along);
                        (pa - pb) / dt
                    };
                    let speed = vel.length();
                    let time_penalty = ((ms - hit_ms).abs() as f32) * 0.0008;
                    let loc_penalty = if pi == prefer_part {
                        0.0
                    } else {
                        solid_pt.distance(prefer_pos) * 0.12
                    };
                    let score = surf_dist + time_penalty + loc_penalty;
                    let candidate = SwingPass {
                        ms,
                        part: pi,
                        point: solid_pt,
                        blade,
                        velocity: vel,
                        speed,
                    };
                    if best.is_none_or(|(bs, _)| score < bs) {
                        best = Some((score, candidate));
                    }
                }
            }
        }
    }
    best.map(|(_, pass)| pass)
}

/// Builds a validated, anti-sliver-guarded Game-Z-up [`SlicePlane`] from a
/// swing pass (or a deterministic angled fallback when no blade pass was found).
fn build_slice_plane(
    template: &Template,
    places: &[Frame],
    pass: Option<SwingPass>,
    prefer_part: usize,
    way: Vec3,
    (id, tick): (SimId, u64),
) -> Option<(SlicePlane, Vec3, Vec3)> {
    let (mut point, normal_raw, blade_axis, swing_vel) = match pass {
        Some(p) => {
            if p.speed < MIN_SWING_SPEED {
                return None;
            }
            let vel_dir = p.velocity / p.speed;
            let cross = p.blade.cross(vel_dir);
            if cross.length() < MIN_SLASH_CROSS {
                // Pure stab/thrust along blade axis — do not bisect.
                return None;
            }
            (p.point, cross.normalize(), p.blade, p.velocity)
        }
        None => {
            // Deterministic angled fallback plane through the struck part.
            let pt = places.get(prefer_part).map_or(places[0].translation, |f| {
                f.point(template.parts[prefer_part].solid.centre())
            });
            let roll = crate::view_rng::mix64(
                u64::from(id.0)
                    .wrapping_mul(crate::view_rng::GOLDEN_64)
                    .wrapping_add(tick),
            );
            let tilt = (((roll & 0xff) as f32 / 255.0) - 0.5) * 0.9;
            let side = way.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
            let normal = (Vec3::Z + side * tilt).normalize();
            let blade = way.try_normalize().unwrap_or(Vec3::Y);
            let vel = side * 5.0;
            (pt, normal, blade, vel)
        }
    };

    // Orient normal so root/pelvis stays on `-` side (or if plane cuts right
    // through the pelvis, `+` points upward so legs stay grounded on `-`).
    let pelvis = places[0].point(template.parts[0].solid.centre());
    let mut normal = normal_raw;
    let pelvis_d = (pelvis - point).dot(normal);
    if pelvis_d > 0.02 || (pelvis_d.abs() <= 0.02 && normal.z < 0.0) {
        normal = -normal;
    }

    // Anti-sliver guard: ensure both `-` and `+` sides have >= MIN_HALF_EXTENT
    // of real solid extent along `normal`, nudging `point` minimally along `normal`
    // while keeping the exact swing tilt angle!
    let mut d_min = f32::MAX;
    let mut d_max = f32::MIN;
    for (part, &place) in template.parts.iter().zip(places) {
        match part.solid {
            Solid::Capsule {
                ends: [a, b],
                radius,
            } => {
                for end in [a, b] {
                    let d = (place.point(end) - point).dot(normal);
                    d_min = d_min.min(d - radius);
                    d_max = d_max.max(d + radius);
                }
            }
            Solid::Cuboid { centre, turn, half } => {
                for corner in 0..8 {
                    let s = |bit: i32| if corner & bit == 0 { -1.0 } else { 1.0 };
                    let p = place.point(centre + turn * (Vec3::new(s(1), s(2), s(4)) * half));
                    let d = (p - point).dot(normal);
                    d_min = d_min.min(d);
                    d_max = d_max.max(d);
                }
            }
        }
    }
    let total_span = d_max - d_min;
    if total_span < MIN_HALF_EXTENT * 2.2 {
        return None;
    }
    if d_max < MIN_HALF_EXTENT {
        let shift = d_max - MIN_HALF_EXTENT * 1.25;
        point += normal * shift;
    } else if -d_min < MIN_HALF_EXTENT {
        let shift = d_min + MIN_HALF_EXTENT * 1.25;
        point += normal * shift;
    }

    Some((SlicePlane::new(point, normal), blade_axis, swing_vel))
}

/// Which parts of `template` an edged melee weapon (vibroblade/sword) may
/// sever:
/// - Humanoids: ONLY arms, legs, and head (`Group::ArmLeft`, `ArmRight`,
///   `LegLeft`, `LegRight`, `Head`) — NEVER `Group::Core` (pelvis, belly, chest).
/// - Auto-fitted beasts/droids (`Template::auto`, all `Group::Core`): never
///   root part `0`, and only peripheral appendages whose subtree carries at
///   most 35% of total body mass.
pub fn blade_severable_parts(template: &Template) -> Vec<bool> {
    let n = template.parts.len();
    let has_limb_groups = template.parts.iter().any(|p| p.group != Group::Core);
    if has_limb_groups {
        return template
            .parts
            .iter()
            .map(|p| p.group != Group::Core)
            .collect();
    }
    // `Template::auto`: accumulate subtree mass bottom-up (parts are parents-first).
    let mut subtree_mass: Vec<f32> = template.parts.iter().map(|p| p.mass).collect();
    for i in (0..n).rev() {
        if let Some(p) = template.parts[i].parent {
            subtree_mass[p] += subtree_mass[i];
        }
    }
    (0..n).map(|i| i != 0 && subtree_mass[i] <= 0.35).collect()
}

/// Maps an explicit limb or head sim hit [`Location`] to an allowed part index
/// for a vibroblade cut. Torso locations (`Chest`, `Back`, `Waist`, `ChestLeft`,
/// `ChestRight`, `BackLeft`, `BackRight`, `None`) return `None` so torso hits
/// only sever a limb if the swept blade actually crossed one within
/// `BLADE_LIMB_NEAR`.
pub fn blade_hit_part(
    template: &Template,
    location: Location,
    severable: &[bool],
) -> Option<usize> {
    let name = match location {
        Location::Head => "head",
        Location::ArmLeft => "upper arm left",
        Location::ArmRight => "upper arm right",
        Location::HandLeft => "forearm left",
        Location::HandRight => "forearm right",
        Location::LegLeft => "thigh left",
        Location::LegRight => "thigh right",
        Location::FootLeft => "shin left",
        Location::FootRight => "shin right",
        Location::None
        | Location::Chest
        | Location::Back
        | Location::Waist
        | Location::ChestLeft
        | Location::BackLeft
        | Location::ChestRight
        | Location::BackRight => return None,
    };
    template
        .parts
        .iter()
        .position(|p| p.name == name)
        .filter(|&i| severable.get(i).copied().unwrap_or(false))
}

/// Promotes a foot hit up to its parent shin so low vibroblade leg cuts sever
/// cleanly across the lower leg rather than clipping only a boot tip.
pub fn blade_primary_part(template: &Template, part: usize, severable: &[bool]) -> usize {
    if matches!(template.parts[part].name, "foot left" | "foot right")
        && let Some(parent) = template.parts[part].parent
        && severable.get(parent).copied().unwrap_or(false)
    {
        return parent;
    }
    part
}

/// Builds a part mask covering `root_part` and all of its severable descendants
/// (strictly excluding `Group::Core` torso and all other limbs).
pub fn part_subtree_mask(template: &Template, root_part: usize, severable: &[bool]) -> Vec<bool> {
    let n = template.parts.len();
    let mut mask = vec![false; n];
    for (i, slot) in mask.iter_mut().enumerate() {
        if !severable.get(i).copied().unwrap_or(false) {
            continue;
        }
        let mut cur = Some(i);
        while let Some(idx) = cur {
            if idx == root_part {
                *slot = true;
                break;
            }
            cur = template.parts[idx].parent;
        }
    }
    mask
}

/// Maps every skeleton node `0..rest.len()` to whether it belongs to the
/// allowed subtree of a scoped (`part_mask`) limb/head cut.
pub fn classify_scoped_nodes(doll: &Doll, part_mask: &[bool]) -> Vec<bool> {
    let n = doll.rest.len();
    let mut part_by_node: Vec<Option<usize>> = vec![None; n];
    for (pi, part) in doll.template.parts.iter().enumerate() {
        if part.node < n {
            part_by_node[part.node] = Some(pi);
        }
    }
    for rider in &doll.template.riders {
        if rider.node < n && part_by_node[rider.node].is_none() {
            part_by_node[rider.node] = Some(rider.part);
        }
    }
    let mut in_scope: Vec<bool> = (0..n)
        .map(|node| {
            let mut cur = Some(node);
            while let Some(ni) = cur {
                if let Some(pi) = part_by_node[ni] {
                    return part_mask.get(pi).copied().unwrap_or(false);
                }
                cur = doll.rest[ni].0;
            }
            false
        })
        .collect();
    // For integrated-head models (Type A: `torsoupr_g` -> `neck_g` -> `head_g`),
    // include intermediate non-part neck bones directly above a scoped `Head`
    // part so neck-level decapitations slice cleanly without pinching. Note
    // that `ragdoll::slice::node_drivers` still places `neck_g` on `Side::Neg` (inherited
    // from `chest`), so neck vertices above the cut plane are rebound onto
    // `head_g` by `filter_skin_for_side`, while sibling children of `neck_g`
    // (e.g. hood/hair bones) stay out of scope.
    for (pi, part) in doll.template.parts.iter().enumerate() {
        if part_mask.get(pi).copied().unwrap_or(false) && part.group == Group::Head {
            let mut cur = doll.rest.get(part.node).and_then(|r| r.0);
            while let Some(ni) = cur {
                if part_by_node[ni].is_some() {
                    break;
                }
                in_scope[ni] = true;
                cur = doll.rest[ni].0;
            }
        }
    }
    in_scope
}

/// World-space proximal joint anchor, distal bone axis, bone length, and
/// conservative cross-sectional radius of `part` at `place`.
pub fn blade_part_frame(part: &ragdoll::Part, place: Frame) -> Option<(Vec3, Vec3, f32, f32)> {
    let prox = part
        .joint
        .map_or(place.translation, |j| place.point(j.on_child.translation));
    let (dist, radius) = match part.solid {
        Solid::Capsule {
            ends: [a, b],
            radius,
        } => {
            let wa = place.point(a);
            let wb = place.point(b);
            let far = if wa.distance_squared(prox) >= wb.distance_squared(prox) {
                wa
            } else {
                wb
            };
            let dir = (far - prox)
                .try_normalize()
                .or_else(|| (wb - wa).try_normalize())
                .unwrap_or(Vec3::Z);
            (far + dir * radius, radius)
        }
        Solid::Cuboid { centre, turn, half } => {
            let wc = place.point(centre);
            let dir = (wc - prox).try_normalize().unwrap_or(Vec3::Z);
            let ext = ((place.rotation * turn).inverse() * dir).abs().dot(half);
            (wc + dir * ext, half.max_element())
        }
    };
    let bone_vec = dist - prox;
    let bone_len = bone_vec.length();
    if bone_len < 0.08 {
        return None;
    }
    Some((prox, bone_vec / bone_len, bone_len, radius))
}

/// Thickness-aware check that a vibroblade cut plane `(point, normal)` clears
/// `prox` across the full cross-section of radius `1.5 * radius`, so a tilted
/// plane cannot cross back into the torso/shoulder/hip weight seam and create
/// a gap between the mesh cut rim and the flat wound cap.
pub fn blade_joint_clears(
    prox: Vec3,
    bone_axis: Vec3,
    radius: f32,
    point: Vec3,
    normal: Vec3,
    is_head: bool,
) -> bool {
    let align = normal.dot(bone_axis);
    if is_head {
        align >= 0.85 && (point - prox).dot(normal) >= 0.010
    } else {
        if align < 0.55 {
            return false;
        }
        let sin_tilt = (1.0 - align * align).max(0.0).sqrt();
        let needed = radius * 1.5 * sin_tilt + 0.015;
        (point - prox).dot(normal) >= needed
    }
}

/// Rebuilds a world-space [`SlicePlane`] for a deferred vibroblade cut from
/// its target-local `(local_pt, local_n)` and the target part's live frame,
/// re-verifying proximal joint clearance so a moving limb never gets cut by a
/// stale world plane.
pub fn resolve_blade_local_plane(
    template: &Template,
    live_places: &[Frame],
    target: usize,
    local_pt: Vec3,
    local_n: Vec3,
) -> Option<SlicePlane> {
    let part = template.parts.get(target)?;
    let place = *live_places.get(target)?;
    let (prox, bone_axis, _, radius) = blade_part_frame(part, place)?;
    let point = place.point(local_pt);
    let normal = (place.rotation * local_n).try_normalize()?;
    if !blade_joint_clears(
        prox,
        bone_axis,
        radius,
        point,
        normal,
        part.group == Group::Head,
    ) {
        return None;
    }
    Some(SlicePlane::new(point, normal))
}

/// Builds a limb/head-scoped [`SlicePlane`] for a vibroblade (`Edge::Blade`)
/// cut through `target_part` so ONLY the targeted arm, leg, or head severs
/// cleanly while the torso (`Group::Core`) and every other limb stay intact.
pub fn build_blade_slice_plane(
    template: &Template,
    places: &[Frame],
    pass: Option<SwingPass>,
    target_part: usize,
    part_mask: &[bool],
    way: Vec3,
    (id, tick): (SimId, u64),
) -> Option<(SlicePlane, Vec3, Vec3)> {
    let part = template.parts.get(target_part)?;
    let place = *places.get(target_part)?;
    let (prox, bone_axis, bone_len, radius) = blade_part_frame(part, place)?;

    let (swing_normal, blade_axis, swing_vel) = match pass {
        Some(p) => {
            if p.speed < MIN_SWING_SPEED {
                return None;
            }
            let vel_dir = p.velocity / p.speed;
            let cross = p.blade.cross(vel_dir);
            if cross.length() < MIN_SLASH_CROSS {
                // Pure stab/thrust along blade axis — do not dismember.
                return None;
            }
            let mut n = cross.normalize();
            if n.dot(bone_axis) < 0.0 {
                n = -n;
            }
            (Some(n), p.blade, p.velocity)
        }
        None => {
            let side = way.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
            let blade = way.try_normalize().unwrap_or(Vec3::Y);
            (None, blade, side * 5.0)
        }
    };

    let is_head = part.group == Group::Head;
    let point = if is_head {
        // Slice cleanly just above `head_g` (integrated head) or `headhook`
        // (hung head) so the entire head severs intact and the chest stays `-`.
        prox + bone_axis * (0.015f32.min(bone_len * 0.15))
    } else {
        let t_raw = pass.map_or(0.42, |p| (p.point - prox).dot(bone_axis) / bone_len);
        let t = t_raw.clamp(0.26, 0.62);
        prox + bone_axis * (t * bone_len)
    };

    let mut normal = match swing_normal {
        Some(sn) => {
            let min_align = if is_head { 0.85 } else { 0.55 };
            if sn.dot(bone_axis) >= min_align {
                sn
            } else {
                let w_swing = if is_head { 0.25 } else { 0.45 };
                (bone_axis * 0.85 + sn * w_swing).normalize()
            }
        }
        None => {
            let roll = crate::view_rng::mix64(
                u64::from(id.0)
                    .wrapping_mul(crate::view_rng::GOLDEN_64)
                    .wrapping_add(tick),
            );
            let tilt_scale = if is_head { 0.14 } else { 0.22 };
            let tilt = (((roll & 0xff) as f32 / 255.0) - 0.5) * 2.0 * tilt_scale;
            let perp = bone_axis
                .cross(way.try_normalize().unwrap_or(Vec3::Y))
                .try_normalize()
                .unwrap_or_else(|| bone_axis.any_orthonormal_vector());
            (bone_axis + perp * tilt).normalize()
        }
    };

    // Enforce thickness-aware proximal joint clearance; if a steep tilt would
    // graze the shoulder/hip/neck seam, progressively straighten toward
    // `bone_axis` until the full limb cross-section clears `prox`.
    if !blade_joint_clears(prox, bone_axis, radius, point, normal, is_head) {
        let raw_n = normal;
        let mut straightened = bone_axis;
        for step in 1..=8 {
            let w = step as f32 / 8.0;
            let cand = raw_n.lerp(bone_axis, w).normalize_or_zero();
            if cand.length_squared() > 0.5
                && blade_joint_clears(prox, bone_axis, radius, point, cand, is_head)
            {
                straightened = cand;
                break;
            }
        }
        normal = straightened;
        if !blade_joint_clears(prox, bone_axis, radius, point, normal, is_head) {
            return None;
        }
    }

    // Anti-sliver guard across the scoped subtree: ensure enough distal limb/head
    // solid lies on `Side::Pos`.
    let mut d_max = f32::MIN;
    for (pi, (p_item, &p_place)) in template.parts.iter().zip(places).enumerate() {
        if !part_mask.get(pi).copied().unwrap_or(false) {
            continue;
        }
        match p_item.solid {
            Solid::Capsule {
                ends: [a, b],
                radius,
            } => {
                for end in [a, b] {
                    let d = (p_place.point(end) - point).dot(normal);
                    d_max = d_max.max(d + radius);
                }
            }
            Solid::Cuboid { centre, turn, half } => {
                for corner in 0..8 {
                    let s = |bit: i32| if corner & bit == 0 { -1.0 } else { 1.0 };
                    let q = p_place.point(centre + turn * (Vec3::new(s(1), s(2), s(4)) * half));
                    d_max = d_max.max((q - point).dot(normal));
                }
            }
        }
    }
    if d_max < MIN_HALF_EXTENT {
        return None;
    }

    Some((SlicePlane::new(point, normal), blade_axis, swing_vel))
}

/// Checks whether the striker's current attack move/animation is a thrust/stab.
fn is_stab_attack(striker: Option<&sim::EntityState>) -> bool {
    let Some(f) = striker.and_then(|e| e.fighter) else {
        return false;
    };
    if matches!(
        f.saber.current_move,
        Move::A_BACKSTAB
            | Move::A_BACK
            | Move::A_BACK_CR
            | Move::ROLL_STAB
            | Move::A_LUNGE
            | Move::A_FLIP_STAB
            | Move::STABDOWN
            | Move::STABDOWN_STAFF
            | Move::STABDOWN_DUAL
            | Move::PULL_ATTACK_STAB
    ) {
        return true;
    }
    if let Some(p) = striker.and_then(|e| e.player) {
        let name = p.torso.anim.name();
        if name.contains("STAB") || name.contains("IMPALE") {
            return true;
        }
    }
    false
}

/// Whether a killing blow qualifies as a guaranteed heavy/dramatic cut
/// (critical hit, strong-style or special saber move, or last enemy).
fn is_dramatic_kill(
    hit: &sim::combat::fighter::Event,
    striker: Option<&sim::EntityState>,
    newest: Option<&Snapshot>,
    victim: SimId,
) -> (bool, bool) {
    let crit = hit.result == Outcome::Critical;
    let power_move = striker.and_then(|e| e.fighter).is_some_and(|f| {
        f.saber.style == Some(sim::combat::saber::Style::Strong)
            || (f.saber.current_move.special() && !f.saber.current_move.kick())
    });
    let last_enemy = newest.is_some_and(|s| {
        let victim_faction = cast::entity(s, victim)
            .and_then(|e| e.fighter)
            .map(|f| f.faction);
        let Some(vf) = victim_faction else {
            return false;
        };
        !s.entities.iter().any(|e| {
            e.id != victim
                && e.fighter
                    .is_some_and(|f| f.hp > 0 && f.faction == vf && f.in_combat(s.time_ms))
        })
    });
    (crit || power_move || last_enemy, last_enemy)
}

/// A cut deferred briefly until the visual blade sweeps across the plane (up
/// to `DEFER_MAX_MS`).
struct PendingSlice {
    plane: SlicePlane,
    blade_axis: Vec3,
    swing_vel: Vec3,
    edge: dismemberment::Edge,
    part_mask: Option<Vec<bool>>,
    /// For deferred vibroblade cuts: `(target_part, local_point, local_normal)`
    /// in `places[target_part]`'s frame so the cut plane tracks the moving limb
    /// when it fires up to `DEFER_MAX_MS` later.
    blade_local: Option<(usize, Vec3, Vec3)>,
    striker: Option<SimId>,
    hit_tick: u64,
    own_player: bool,
    last_enemy: bool,
    deadline_ms: f64,
}

/// One body falling (or fallen).
struct Fall {
    id: ragdoll::Id,
    doll: Arc<Doll>,
    died_ms: f64,
    length_ms: f64,
    /// The body's root where it fell (game space): its nodes are placed
    /// from there on.
    root: Frame,
    /// Where the level's faces were last taken in around each island.
    arounds: Vec<Around>,
    /// At rest, and drawn so: nothing to do until something wakes it.
    still: bool,
    /// Pending blade-crossing cut waiting up to `DEFER_MAX_MS`.
    pending_slice: Option<PendingSlice>,
    /// When a waist/torso cut separated pelvis from chest (for fast leg buckle).
    waist_cut_ms: Option<f64>,
    /// Sibling `+`-side bone entities (one `Option<Entity>` per skeleton node),
    /// registered by `severing::apply` and posed every frame by `ragdolls::draw`.
    pos_nodes: Option<Vec<Option<Entity>>>,
    /// Every node's frame relative to its parent at the moment of the cut.
    /// `ragdolls::draw` poses a `+` sibling that no body moves with it.
    cut_locals: Option<Vec<Frame>>,
}

/// A living body getting up from its fall (`Ragdolls::rise_eased`): its
/// doll, its parts' and riders' last places (game space), and when it began
/// to get up (ms). The drawn body eases from those places into the pose its
/// own animation gives it over `RISE_MS` (`ease_up`).
pub(crate) struct Rise {
    pub(crate) doll: Arc<Doll>,
    pub(crate) body: Vec<(usize, Side, Frame)>,
    pub(crate) riders: Vec<(usize, Side, Frame)>,
    pub(crate) from_ms: f64,
}

/// A body model's ragdoll: its template, and its skeleton's rest pose (each
/// node's parent and place on it), which the ragdoll's poses are drawn on.
pub struct Doll {
    pub template: Arc<Template>,
    pub rest: Arc<Rest>,
}

impl Doll {
    /// Whether a fall places node `node` itself, as one of the ragdoll's
    /// parts or on one.
    pub fn places(&self, node: usize) -> bool {
        let Template { parts, riders, .. } = &*self.template;
        parts.iter().any(|part| part.node == node) || riders.iter().any(|rider| rider.node == node)
    }
}

/// How a dying body's nodes stand apart in its death animation: at rest
/// length but for the one node a retarget moved (it and its place), or as
/// its clips drew them, but for the nodes those clips throw out of sight
/// (`thrown_nodes`), which stay at their rest length. A body that fell from
/// where a clip threw it would start up to 10 km away.
#[derive(Clone, Copy)]
pub enum Lengths<'a> {
    Rest(Option<(usize, Vec3)>),
    Drawn { thrown: &'a [bool] },
}

/// Which of `ir`'s nodes any of `clips` throws out of sight
/// (`AnimationIr::thrown`).
pub(crate) fn thrown_nodes<'a>(
    ir: &ModelIr,
    clips: impl IntoIterator<Item = &'a AnimationIr>,
) -> Vec<bool> {
    let mut thrown = vec![false; ir.nodes.len()];
    for clip in clips {
        for (any, throws) in thrown.iter_mut().zip(clip.thrown(ir, ir.animation_scale)) {
            *any |= throws;
        }
    }
    thrown
}

/// A dying character this frame, as its view has it: its body's doll, the
/// root and pose its death animation was drawn in (game space, its nodes'
/// model space), and the moment.
pub struct Dying {
    pub id: SimId,
    pub doll: Arc<Doll>,
    pub root: Frame,
    pub pose: Vec<Frame>,
    pub at: Blended,
    /// When it died, and how long its death animation is if known (ms).
    pub died_ms: f64,
    pub length_ms: Option<f64>,
}

/// Reusable scratch buffers for `ease_up`, avoiding per-frame allocations
/// while living bodies ease out of ragdolls.
#[derive(Default)]
pub(crate) struct RiseScratch {
    fallen: Vec<Option<Frame>>,
    locals: Vec<Frame>,
    posed: Vec<Frame>,
    mixed: Vec<Frame>,
}

/// Every ragdoll of a world.
#[derive(Default)]
pub struct Ragdolls {
    world: ragdoll::World,
    /// Each body model's doll, by model and how it is made (`None`: its
    /// skeleton has no ragdoll).
    dolls: BTreeMap<(String, &'static str), Option<Arc<Doll>>>,
    falls: BTreeMap<SimId, Fall>,
    /// Living bodies getting up from their falls, by character
    /// (`rise_eased`).
    rises: BTreeMap<SimId, Rise>,
    /// Scratch buffers reused across frames by `ease_up`.
    rise_scratch: RiseScratch,
    /// A floor put under a level that has no faces (the course's boxes).
    floor: bool,
    stepped_ms: Option<f64>,
    /// The last step's cost (ms).
    pub step_ms: f64,
    /// Cuts ready for `severing::apply` this frame.
    pub severed: Vec<(SimId, dismemberment::Sever)>,
    /// Active dismemberment mode from settings (defaults to `Full`).
    pub dismember_mode: DismemberMode,
    /// The local player's `SimId` (for selective hit-stop and camera punch).
    pub own_player: Option<SimId>,
    /// Timestamp (ms) of the striker's previous cut in the same swing (multi-kill detect).
    last_cut_by: BTreeMap<SimId, f64>,
}

/// The first part of the piece that `part` is on, when a cut took the
/// parts in `severed` off their parents (`Ragdolls::severed`).
pub fn piece_of(parent: impl Fn(usize) -> Option<usize>, severed: u64, mut part: usize) -> usize {
    loop {
        match parent(part) {
            Some(parent) if severed & 1 << part == 0 => part = parent,
            _ => return part,
        }
    }
}

/// Each node of a body in model space, parents first: `local` gives a
/// node's place on its parent from its index, its parent's place (model
/// space) and its rest place on it.
pub fn model_space(rest: &Rest, mut local: impl FnMut(usize, Frame, Frame) -> Frame) -> Vec<Frame> {
    let mut pose: Vec<Frame> = Vec::with_capacity(rest.len());
    for (index, &(parent, translation, rotation)) in rest.iter().enumerate() {
        let above = parent
            .and_then(|p| pose.get(p).copied())
            .unwrap_or(Frame::IDENTITY);
        let local = local(index, above, Frame::new(translation, rotation));
        pose.push(above.then(local));
    }
    pose
}

/// Where each part of `template` is when the body's root is at `root` and
/// its nodes at `pose` (model space).
pub(crate) fn parts_at(template: &Template, root: Frame, pose: &[Frame]) -> Vec<Frame> {
    template
        .parts
        .iter()
        .map(|part| root.then(pose[part.node]))
        .collect()
}

/// Where the level's faces are taken in around a falling island.
#[derive(Debug, Clone, Copy)]
struct Around {
    pelvis: Vec3,
    reach: f32,
}

/// How far across (metres) a body placed at `places` reaches from its
/// pelvis, to the far extent of its solids.
fn span_across(template: &Template, places: &[Frame]) -> f32 {
    let Some(pelvis) = places.first().map(|place| place.translation.with_z(0.0)) else {
        return 0.0;
    };
    template
        .parts
        .iter()
        .zip(places)
        .map(|(part, place)| match part.solid {
            Solid::Capsule { ends, radius } => {
                ends.iter()
                    .map(|end| place.point(*end).with_z(0.0).distance(pelvis))
                    .fold(0.0, f32::max)
                    + radius
            }
            Solid::Cuboid { centre, turn, half } => (0..8)
                .map(|corner| {
                    let sign = |bit: i32| if corner & bit == 0 { -1.0 } else { 1.0 };
                    let corner = centre + turn * (Vec3::new(sign(1), sign(2), sign(4)) * half);
                    place.point(corner).with_z(0.0).distance(pelvis)
                })
                .fold(0.0, f32::max),
        })
        .fold(0.0, f32::max)
}

/// Each node's place in its model as the death animation drew it: turned
/// as its transform is now, apart as `lengths` says.
pub fn drawn_pose(
    rest: &Rest,
    nodes: &[Entity],
    transforms: &Query<&mut Transform>,
    lengths: Lengths<'_>,
) -> Vec<Frame> {
    model_space(rest, |index, _, rest| {
        let drawn = nodes.get(index).and_then(|&node| transforms.get(node).ok());
        let rotation = drawn.map_or(rest.rotation, |t| t.rotation);
        let translation = match (lengths, drawn) {
            (Lengths::Rest(Some((node, place))), _) if node == index => place,
            (Lengths::Drawn { thrown }, Some(t))
                if !thrown.get(index).copied().unwrap_or(false) =>
            {
                t.translation
            }
            _ => rest.translation,
        };
        Frame::new(translation, rotation)
    })
}

/// The ragdoll `fit` makes of body model `ir` (rest pose `rest`), or why
/// it has none.
pub(crate) fn fitted(
    ir: &ModelIr,
    rest: &Rest,
    fit: impl FnOnce(&ragdoll::Skeleton) -> Result<Template, String>,
) -> Result<Template, String> {
    loose_wear::skin::fitted(ir, rest, fit)
}

/// The doll `fit` makes of body model `ir` (rest pose `rest`).
fn doll_of(
    ir: &ModelIr,
    rest: &Rest,
    fit: impl FnOnce(&ragdoll::Skeleton) -> Result<Template, String>,
) -> Option<Arc<Doll>> {
    match fitted(ir, rest, fit) {
        Ok(template) => Some(Arc::new(Doll {
            template: Arc::new(template),
            rest: Arc::from(rest),
        })),
        Err(why) => {
            warn!("{}: no ragdoll ({why})", ir.name);
            None
        }
    }
}

/// The doll of the humanoid body `ir`, by KOTOR's humanoid plan.
pub(crate) fn humanoid_doll(ir: &ModelIr, rest: &Rest) -> Option<Arc<Doll>> {
    doll_of(ir, rest, |skeleton| {
        Template::fit(&ragdoll::humanoid::PLAN, skeleton)
    })
}

/// Body model `ir`'s nodes and the vertices of its skin, in its rest pose
/// (model space), as a ragdoll is fitted to them (`skeleton`).
pub(crate) fn rest_skin(ir: &ModelIr) -> (Vec<ragdoll::Node>, Vec<ragdoll::Vertex>) {
    loose_wear::skin::skeleton(ir, &cast::rest_of(ir))
}

/// The radius of the capsule KOTOR's humanoid ragdoll fits to node `node`
/// of body model `ir`, if it fits one there.
#[cfg(feature = "probes")]
pub(crate) fn humanoid_radius(ir: &ModelIr, node: usize) -> Option<f32> {
    let template = fitted(ir, &cast::rest_of(ir), |skeleton| {
        Template::fit(&ragdoll::humanoid::PLAN, skeleton)
    })
    .ok()?;
    template
        .parts
        .iter()
        .find(|part| part.node == node)
        .and_then(|part| match part.solid {
            Solid::Capsule { radius, .. } => Some(radius),
            Solid::Cuboid { .. } => None,
        })
}

/// Whether body model `ir` falls as a ragdoll when it dies, or why not.
pub fn doll_fits(ir: &ModelIr, humanoid: bool, droid: bool) -> Result<(), String> {
    let rest = cast::rest_of(ir);
    let material = if droid {
        Material::Metal
    } else {
        Material::Flesh
    };
    fitted(ir, &rest, |skeleton| match humanoid {
        true => Template::fit(&ragdoll::humanoid::PLAN, skeleton),
        false => Template::auto(skeleton, material),
    })
    .map(|_| ())
}

impl Ragdolls {
    /// Read-only access to the underlying ragdoll physics world (for spark
    /// bounce rays against the gathered level cell grid).
    pub fn world(&self) -> &ragdoll::World {
        &self.world
    }

    /// Whether `id` has fallen and lies still, drawn so.
    pub fn still(&self, id: SimId) -> bool {
        self.falls.get(&id).is_some_and(|fall| fall.still)
    }

    /// Registers the `+`-side sibling node entities spawned by `severing::apply`
    /// so `ragdolls::draw` updates both halves every frame until sleep.
    pub fn register_pos_nodes(
        &mut self,
        id: SimId,
        pos_nodes: Vec<Option<Entity>>,
        cut_locals: Vec<Frame>,
    ) {
        if let Some(fall) = self.falls.get_mut(&id) {
            fall.pos_nodes = Some(pos_nodes);
            fall.cut_locals = Some(cut_locals);
            fall.still = false;
        }
    }

    /// Returns the live per-island solids `(island, orig_part, side, world_frame, solid)`
    /// plus the `+`-side sibling node entities (if planar-sliced) for accurate
    /// dual-half dynamic shadow casting.
    #[allow(clippy::type_complexity)]
    pub fn shadow_solids(
        &self,
        id: SimId,
    ) -> Option<(
        Vec<(u8, usize, Side, Frame, Solid)>,
        Option<&[Option<Entity>]>,
    )> {
        let fall = self.falls.get(&id)?;
        if !self.world.is_sliced(fall.id) {
            return None;
        }
        Some((self.world.active_solids(fall.id), fall.pos_nodes.as_deref()))
    }

    /// Lets `id`'s fall go at once, if it has one, and ends any rise from
    /// one.
    pub fn rise(&mut self, id: SimId) {
        if let Some(fall) = self.falls.remove(&id) {
            self.world.remove(fall.id);
        }
        self.rises.remove(&id);
    }

    /// Lets the fall of `id`, a living body, go as the body gets up at `ms`
    /// (ms), if it has one. The drawn body then eases from where its fall
    /// left it into the pose its own animation gives it, over `RISE_MS`
    /// (`draw`). A body thrown by a blast falls so while it is down, and
    /// gets up from the ground where it lies. A fall that a cut split goes at
    /// once.
    pub fn rise_eased(&mut self, id: SimId, ms: f64) {
        let Some(fall) = self.falls.remove(&id) else {
            return;
        };
        let whole = !self.world.is_sliced(fall.id);
        let body = self.world.body_frames(fall.id);
        let riders = self.world.rider_frames(fall.id).unwrap_or_else(Vec::new);
        self.world.remove(fall.id);
        if let (true, Some(body)) = (whole, body) {
            self.rises.insert(
                id,
                Rise {
                    doll: fall.doll,
                    body,
                    riders,
                    from_ms: ms,
                },
            );
        }
    }

    /// Whether the body of `id` gets up from a fall (`rise_eased`).
    pub fn is_rising(&self, id: SimId) -> bool {
        self.rises.contains_key(&id)
    }

    /// The parts a cut took off `id`'s body (`ragdoll::World::severed`).
    pub fn severed(&self, id: SimId) -> u64 {
        self.falls
            .get(&id)
            .map_or(0, |fall| self.world.severed(fall.id))
    }

    /// How many bodies have fallen, and how many of their parts move.
    pub fn counts(&self) -> (usize, usize) {
        (self.falls.len(), self.world.counts().1)
    }

    /// Each fall, for dumps.
    pub fn facts(&self) -> serde_json::Value {
        let rows = self.falls.iter().map(|(id, fall)| {
            let pelvis = self
                .world
                .places(fall.id)
                .and_then(|places| Some(places.first()?.translation.to_array()));
            let template = &fall.doll.template;
            let cut: Vec<&str> = (1..template.parts.len())
                .filter(|&part| {
                    self.world.cut_off(fall.id, part)
                        && template.parts[part]
                            .parent
                            .is_none_or(|parent| !self.world.cut_off(fall.id, parent))
                })
                .map(|part| template.parts[part].name)
                .collect();
            serde_json::json!({
                "id": id.0,
                "died_ms": fall.died_ms,
                "pelvis_m": pelvis,
                "resting": self.world.resting(fall.id),
                "sliced": self.world.is_sliced(fall.id),
                "cut": cut,
            })
        });
        serde_json::Value::Array(rows.collect())
    }

    /// Attaches an extra zero-mass floor collider (e.g. a held gun or blade)
    /// to a live part body of character `id`'s ragdoll.
    pub fn add_extra_solid(&mut self, id: SimId, orig_part: usize, side: Side, solid: Solid) {
        if let Some(fall) = self.falls.get(&id) {
            self.world.add_extra_solid(fall.id, orig_part, side, solid);
        }
    }

    /// Takes over the dolls that `other` fitted. They fit the body models, and
    /// do not depend on what happened in the world.
    pub fn take_dolls(&mut self, other: &mut Ragdolls) {
        self.dolls = std::mem::take(&mut other.dolls);
    }

    /// A humanoid body's doll, by KOTOR's humanoid plan, fitted once per model.
    pub fn humanoid(&mut self, rig: &BodyRig) -> Option<Arc<Doll>> {
        let ir = rig.model();
        self.doll(ir, "humanoid", || {
            crate::body_ahead::doll(ir).or_else(|| humanoid_doll(ir, &rig.rest))
        })
    }

    /// A creature's doll fitted to its skeleton alone (beasts; droids of metal).
    pub fn creature(&mut self, ir: &ModelIr, material: Material) -> Option<Arc<Doll>> {
        let rest = cast::rest_of(ir);
        let kind = match material {
            Material::Flesh => "flesh",
            Material::Metal => "metal",
        };
        self.doll(ir, kind, || {
            doll_of(ir, &rest, |skeleton| Template::auto(skeleton, material))
        })
    }

    fn doll(
        &mut self,
        ir: &ModelIr,
        kind: &'static str,
        fit: impl FnOnce() -> Option<Arc<Doll>>,
    ) -> Option<Arc<Doll>> {
        self.dolls
            .entry((ir.name.to_ascii_lowercase(), kind))
            .or_insert_with(fit)
            .clone()
    }

    fn gather(
        &mut self,
        (level, snapshot): (&sim::Level, Option<&Snapshot>),
        Around { pelvis: at, reach }: Around,
        soles: f32,
    ) {
        let Some(built) = level.collision().level() else {
            if !self.floor {
                self.floor = true;
                let (w, z) = (500.0, soles - 0.02);
                let corners = [[-w, -w], [w, -w], [w, w], [-w, w]].map(|[x, y]| Vec3::new(x, y, z));
                self.world.add_faces([
                    (0, [corners[0], corners[1], corners[2]]),
                    (0, [corners[0], corners[2], corners[3]]),
                ]);
            }
            return;
        };
        let doors = snapshot.and_then(|s| level.states_in(s));
        let across = Vec3::new(reach, reach, 0.0);
        let min = at - across - Vec3::Z * GATHER[1];
        let max = at + across + Vec3::Z * GATHER[2];
        // The faces of a brush are worked out anew each time, so the brushes
        // that the ragdolls know are left out.
        let mut brushes = built.brushes_in(
            (min.to_array(), max.to_array()),
            Contents::SOLID | Contents::SHAPE,
            doors.as_deref(),
        );
        brushes.retain(|brush| !self.world.has_faces(*brush));
        let faces_of = &|brushes: &[u32]| -> Vec<(u32, [[f32; 3]; 3])> {
            (brushes.iter())
                .flat_map(|&brush| built.faces_of(brush).map(move |face| (brush, face)))
                .collect()
        };
        let pool = ComputeTaskPool::try_get().filter(|_| brushes.len() > BRUSHES_ALONE);
        let faces = match pool {
            Some(pool) => pool
                .scope(|scope| {
                    for some in brushes.chunks(BRUSHES_ALONE) {
                        scope.spawn(async move { faces_of(some) });
                    }
                })
                .concat(),
            None => faces_of(&brushes),
        };
        self.world.add_faces(
            faces
                .into_iter()
                .map(|(brush, corners)| (brush, corners.map(Vec3::from_array))),
        );
    }

    /// Updates all falling ragdolls, fires newly ready or deferred blade-crossing
    /// planar cuts, steps physics, and regathers level triangles around every
    /// active island.
    pub fn update(
        &mut self,
        (dying, bolt_hits): (&[Dying], &[BoltHit]),
        (level, history): (&sim::Level, &[Arc<Snapshot>]),
        ms: f64,
    ) {
        let started = std::time::Instant::now();
        let newest = history.last().map(|newest| &**newest);
        let mut ready_slices: Vec<(SimId, PendingSlice, Vec<Frame>, f32)> = Vec::new();

        for d in dying {
            let since = ms - d.died_ms;
            let is_new = !self.falls.contains_key(&d.id);
            if is_new {
                let template = d.doll.template.clone();
                let places = parts_at(&template, d.root, &d.pose);
                let pelvis = places[0].translation;
                let around = Around {
                    pelvis,
                    reach: GATHER[0].max(span_across(&template, &places) + REGATHER),
                };
                self.gather((level, newest), around, d.root.translation.z);
                let velocity = Vec3::from_array(d.at.state.velocity) * UNIT;
                let length_ms = d.length_ms.unwrap_or(DEATH_MS);
                let settled = muscles(since, length_ms) == Muscles::LIMP;
                let id = self
                    .world
                    .spawn(template.clone(), &places, velocity, settled);
                let mut pending = None;
                let mut immediate = None;
                if let Some(fighter) = &d.at.fighter {
                    let seen = (level, history, ms);
                    let struck = (fighter, bolt_hits);
                    let outcome = self.strike(id, (&template, &places), struck, (d, seen));
                    match outcome {
                        StrikeCut::Immediate(slice, ahead) => {
                            immediate = Some((slice, ahead));
                        }
                        StrikeCut::Deferred(slice) => {
                            pending = Some(slice);
                        }
                        StrikeCut::None => {}
                    }
                }
                self.falls.insert(
                    d.id,
                    Fall {
                        id,
                        doll: d.doll.clone(),
                        died_ms: d.died_ms,
                        length_ms,
                        root: d.root,
                        arounds: vec![around],
                        still: false,
                        pending_slice: pending,
                        waist_cut_ms: None,
                        pos_nodes: None,
                        cut_locals: None,
                    },
                );
                if let Some((slice, ahead)) = immediate {
                    ready_slices.push((d.id, slice, d.pose.clone(), ahead));
                }
            } else if let Some(fall) = self.falls.get_mut(&d.id) {
                // Check if a deferred blade-crossing slice is now ready to fire.
                let live_places = fall
                    .pending_slice
                    .as_ref()
                    .and_then(|_| self.world.places(fall.id));
                let live_plane = fall.pending_slice.as_ref().map(|p| {
                    if let (Some((target, lp, ln)), Some(w)) =
                        (p.blade_local, live_places.as_deref())
                    {
                        resolve_blade_local_plane(&fall.doll.template, w, target, lp, ln)
                            .unwrap_or(p.plane)
                    } else {
                        p.plane
                    }
                });
                let fire =
                    fall.pending_slice
                        .as_ref()
                        .zip(live_plane)
                        .is_some_and(|(p, check_plane)| {
                            ms >= p.deadline_ms
                                || newest.is_some_and(|s| {
                                    p.striker.and_then(|st| cast::entity(s, st)).is_some_and(
                                        |st_ent| {
                                            let objects = sim::Instances::in_snapshot(level, s);
                                            crate::blade_fx::blade_segments(
                                                st_ent,
                                                (&objects, s.time_ms),
                                                level,
                                            )
                                            .into_iter()
                                            .any(
                                                |(_, hilt, tip)| {
                                                    let h = hilt * UNIT;
                                                    let t = tip * UNIT;
                                                    let dh = check_plane.signed_distance(h);
                                                    let dt = check_plane.signed_distance(t);
                                                    (dh * dt <= 0.0
                                                        || dh.abs().min(dt.abs()) < 0.14)
                                                        && h.lerp(t, 0.5)
                                                            .distance(check_plane.point)
                                                            < 0.85
                                                },
                                            )
                                        },
                                    )
                                })
                        });
                if fire && let Some(mut slice) = fall.pending_slice.take() {
                    let valid = if let Some((target, lp, ln)) = slice.blade_local {
                        if let Some(w) = live_places.as_deref()
                            && let Some(rebuilt) =
                                resolve_blade_local_plane(&fall.doll.template, w, target, lp, ln)
                        {
                            slice.plane = rebuilt;
                            true
                        } else {
                            debug!(
                                victim = d.id.0,
                                "deferred blade cut dropped: moved limb failed joint clearance"
                            );
                            false
                        }
                    } else {
                        true
                    };
                    if valid {
                        let pre_pose = live_places
                            .as_deref()
                            .map(|w| pose_from_world_parts(&fall.doll, fall.root, w))
                            .unwrap_or_else(|| d.pose.clone());
                        ready_slices.push((d.id, slice, pre_pose, 0.0));
                    }
                }
            }

            if let Some(fall) = self.falls.get(&d.id) {
                let mut m = muscles(since, fall.length_ms);
                if fall.still && fall.pending_slice.is_none() && m == Muscles::LIMP {
                    continue;
                }
                let template = &fall.doll.template;
                let targets = parts_at(template, d.root, &d.pose);
                // After a waist/torso cut, drop BOTH `hold` AND `tone` to 0 over 120 ms
                // so the legs go completely limp and buckle flat instead of locking stiffly
                // in a bent mid-fall posture. For other sliced bodies, relax `tone` gently
                // alongside `hold` so severed limbs never freeze tilted in mid-air.
                if let Some(cut_ms) = fall.waist_cut_ms {
                    let remain = (1.0 - ((ms - cut_ms) / WAIST_COLLAPSE_MS) as f32).clamp(0.0, 1.0);
                    m.hold *= remain;
                    m.tone *= remain;
                } else if self.world.is_sliced(fall.id) {
                    m.tone *= (m.hold / HOLD).clamp(0.0, 1.0);
                }
                self.world.drive(fall.id, &targets, m, ms / 1000.0);
            }
        }

        // Execute all ready planar slices BEFORE stepping physics so pre-step poses
        // are snapshotted cleanly, then step physics once, then fill post-step frames!
        let mut fired: Vec<(SimId, dismemberment::Sever)> = Vec::new();
        for (victim, slice, cut_pose, ahead) in ready_slices {
            let Some(fall) = self.falls.get_mut(&victim) else {
                continue;
            };
            let Some(res) = self.world.slice_parts(
                fall.id,
                slice.plane,
                slice.blade_axis,
                slice.swing_vel,
                ahead,
                slice.part_mask.as_deref(),
            ) else {
                debug!(victim = victim.0, edge = ?slice.edge, "slice_parts returned None");
                continue;
            };
            if res.separated_pelvis_from_chest {
                fall.waist_cut_ms = Some(ms);
            }
            let multi_kill = slice.striker.is_some_and(|st| {
                let prev = self.last_cut_by.insert(st, ms);
                prev.is_some_and(|p| ms - p <= 280.0)
            });
            let wants_hitstop =
                slice.own_player && (res.heavy_bisection || multi_kill || slice.last_enemy);
            let hitstop_s = if slice.last_enemy { 0.095 } else { 0.055 };
            fired.push((
                victim,
                dismemberment::Sever {
                    victim,
                    doll: fall.doll.clone(),
                    plane: slice.plane,
                    blade_axis: slice.blade_axis,
                    swing_vel: slice.swing_vel,
                    edge: slice.edge,
                    cut_root: fall.root,
                    cut_pose,
                    slice_result: res,
                    part_mask: slice.part_mask,
                    post_body_frames: Vec::new(),
                    post_rider_frames: Vec::new(),
                    floor_z: fall.root.translation.z,
                    hit_tick: slice.hit_tick,
                    ms,
                    own_player: slice.own_player,
                    wants_hitstop,
                    hitstop_s,
                    heavy_bisection: false,
                },
            ));
        }

        // Regather level triangles around EVERY active island (prevents sliding
        // torsos from leaving the gathered box and falling through stairs!).
        // Resting corpses (`fall.still`) are already asleep and skip all work.
        let mut regather: Vec<(Around, f32)> = Vec::new();
        for fall in self.falls.values_mut() {
            if fall.still {
                continue;
            }
            let roots = self.world.island_roots(fall.id);
            let reach = fall.arounds.first().map_or(GATHER[0], |a| a.reach);
            for (idx, pos) in roots.into_iter().enumerate() {
                if let Some(around) = fall.arounds.get_mut(idx) {
                    if pos.distance(around.pelvis) > REGATHER {
                        around.pelvis = pos;
                        regather.push((*around, pos.z));
                    }
                } else {
                    let around = Around { pelvis: pos, reach };
                    fall.arounds.push(around);
                    regather.push((around, pos.z));
                }
            }
        }
        for (around, z) in regather {
            self.gather((level, newest), around, z);
        }

        let seconds = self
            .stepped_ms
            .map_or(0.0, |was| (ms - was).max(0.0) / 1000.0);
        self.stepped_ms = Some(ms);
        self.world.step(seconds as f32);

        // Attach post-step body & rider frames so `severing::apply` initializes
        // `+`-side sibling node `Transform`s cleanly on frame 0!
        for (victim, mut sever) in fired {
            if let Some(fall) = self.falls.get(&victim) {
                sever.heavy_bisection = sever.slice_result.heavy_bisection;
                sever.post_body_frames = self.world.body_frames(fall.id).unwrap_or_else(Vec::new);
                sever.post_rider_frames = self.world.rider_frames(fall.id).unwrap_or_else(Vec::new);
                self.severed.push((victim, sever));
            }
        }

        self.step_ms = started.elapsed().as_secs_f64() * 1000.0;
    }

    fn strike(
        &mut self,
        id: ragdoll::Id,
        (template, places): (&Template, &[Frame]),
        (fighter, bolt_hits): (&Fighter, &[BoltHit]),
        (d, (level, history, ms)): (&Dying, (&sim::Level, &[Arc<Snapshot>], f64)),
    ) -> StrikeCut {
        let newest = history.last().map(|newest| &**newest);
        let Some(hit) = fighter.newest().find(|e| {
            e.damage > 0
                && matches!(
                    e.result,
                    Outcome::Hit | Outcome::Critical | Outcome::Automatic
                )
        }) else {
            return StrikeCut::None;
        };
        let strength = blow(hit.weapon);
        let name = crate::cast::spot(hit.location).struck;
        let part = template
            .parts
            .iter()
            .position(|p| p.name == name)
            .unwrap_or(0);
        let victim = Vec3::from_array(d.at.origin) * UNIT;
        let from = hit
            .by
            .and_then(|by| cast::entity(newest?, by))
            .map(|striker| victim - Vec3::from_array(striker.position));
        let bolt = matches!(hit.weapon, Some(Delivery::Blaster(_)))
            .then(|| {
                bolt_hits
                    .iter()
                    .find(|record| record.victim == d.id && record.sequence == hit.sequence)
            })
            .flatten()
            .map(|record| record.way);
        let velocity = Vec3::from_array(d.at.state.velocity);
        let Some(way) = crate::bolt_hits::blow_way(bolt, from, velocity) else {
            return StrikeCut::None;
        };
        let point = places[part].point(template.parts[part].solid.centre());
        let impulse = (way + Vec3::Z * BLOW_LIFT).normalize() * strength;
        self.world.strike(id, part, impulse, point);

        if self.dismember_mode == DismemberMode::Off {
            return StrikeCut::None;
        }
        let Some(hit_ms) = history
            .first()
            .filter(|first| first.tick <= hit.tick)
            .and_then(|_| history.iter().find(|s| s.tick >= hit.tick))
            .map(|s| s.time_ms as f64)
        else {
            return StrikeCut::None;
        };
        let striker = hit.by.and_then(|by| cast::entity(newest?, by));
        let sheet = striker.zip(newest).map(|(striker, newest)| {
            cast::sheet(striker, &sim::Instances::in_snapshot(level, newest))
        });
        let Some(edge) = dismemberment::edge(hit, sheet.as_ref()) else {
            debug!(victim = d.id.0, weapon = ?hit.weapon, "cut skipped: no cutting edge");
            return StrikeCut::None;
        };
        if is_stab_attack(striker) {
            debug!(victim = d.id.0, edge = ?edge, "cut skipped: stab attack");
            return StrikeCut::None;
        }

        let (dramatic, last_enemy) = is_dramatic_kill(hit, striker, newest, d.id);
        let multi_kill = hit
            .by
            .and_then(|st| self.last_cut_by.get(&st))
            .is_some_and(|&prev| ms - prev <= 280.0);
        let blade_bonus = if dramatic || multi_kill {
            BLADE_DRAMATIC_BONUS
        } else {
            0
        };
        let should_cut = match self.dismember_mode {
            DismemberMode::Off => false,
            DismemberMode::Full => match edge {
                dismemberment::Edge::Saber => true,
                dismemberment::Edge::Blade => {
                    dismemberment::roll_percent(d.id, hit.tick, 1) < BLADE_CHANCE_FULL + blade_bonus
                }
            },
            DismemberMode::Classic => match edge {
                dismemberment::Edge::Saber => {
                    dramatic || multi_kill || dismemberment::roll_percent(d.id, hit.tick, 1) < 33
                }
                dismemberment::Edge::Blade => {
                    dismemberment::roll_percent(d.id, hit.tick, 1)
                        < BLADE_CHANCE_CLASSIC + blade_bonus
                }
            },
        };
        if !should_cut {
            debug!(victim = d.id.0, edge = ?edge, "cut skipped: chance roll");
            return StrikeCut::None;
        }

        let (pass, plane, blade_axis, swing_vel, part_mask, blade_local) = match edge {
            dismemberment::Edge::Saber => {
                let pass = hit.by.and_then(|by| {
                    find_swing_pass(
                        history,
                        level,
                        by,
                        (template, places),
                        hit_ms,
                        part,
                        None,
                        None,
                        PASS_NEAR,
                        PASS_NEAR,
                    )
                });
                let Some((plane, blade_axis, swing_vel)) =
                    build_slice_plane(template, places, pass, part, way, (d.id, hit.tick))
                else {
                    return StrikeCut::None;
                };
                (pass, plane, blade_axis, swing_vel, None, None)
            }
            dismemberment::Edge::Blade => {
                let severable = blade_severable_parts(template);
                if !severable.iter().any(|&b| b) {
                    debug!(
                        victim = d.id.0,
                        "blade cut skipped: no severable limb/head parts"
                    );
                    return StrikeCut::None;
                }
                let hit_limb = blade_hit_part(template, hit.location, &severable);
                let prefer_group = hit_limb.map(|hl| template.parts[hl].group);
                let max_dist = if hit_limb.is_some() {
                    PASS_NEAR
                } else {
                    BLADE_LIMB_NEAR
                };
                let prefer = hit_limb.unwrap_or(part);
                let pass = hit.by.and_then(|by| {
                    find_swing_pass(
                        history,
                        level,
                        by,
                        (template, places),
                        hit_ms,
                        prefer,
                        Some(&severable),
                        prefer_group,
                        max_dist,
                        BLADE_LIMB_NEAR,
                    )
                });
                let Some(raw_target) = pass.map(|p| p.part).or(hit_limb) else {
                    debug!(
                        victim = d.id.0,
                        location = ?hit.location,
                        "blade cut skipped: torso hit without limb/head pass"
                    );
                    return StrikeCut::None;
                };
                let target = blade_primary_part(template, raw_target, &severable);
                let mask = part_subtree_mask(template, target, &severable);
                let Some((plane, blade_axis, swing_vel)) = build_blade_slice_plane(
                    template,
                    places,
                    pass,
                    target,
                    &mask,
                    way,
                    (d.id, hit.tick),
                ) else {
                    debug!(
                        victim = d.id.0,
                        location = ?hit.location,
                        target = template.parts[target].name,
                        has_pass = pass.is_some(),
                        "blade cut skipped: build_blade_slice_plane returned None"
                    );
                    return StrikeCut::None;
                };
                let inv_target = places[target].inverse();
                let local_pt = inv_target.point(plane.point);
                let local_n = (inv_target.rotation * plane.normal).normalize_or_zero();
                debug!(
                    victim = d.id.0,
                    location = ?hit.location,
                    target = template.parts[target].name,
                    has_pass = pass.is_some(),
                    "blade cut queued"
                );
                (
                    pass,
                    plane,
                    blade_axis,
                    swing_vel,
                    Some(mask),
                    Some((target, local_pt, local_n)),
                )
            }
        };

        let own_player = hit.by.is_some() && hit.by == self.own_player;
        let pending = PendingSlice {
            plane,
            blade_axis,
            swing_vel,
            edge,
            part_mask,
            blade_local,
            striker: hit.by,
            hit_tick: hit.tick,
            own_player,
            last_enemy,
            deadline_ms: ms + DEFER_MAX_MS,
        };
        // If no pass was observed yet and the hit is fresh, wait briefly for the
        // drawn blade to cross the plane (up to DEFER_MAX_MS) so bodies never
        // fall apart before contact!
        if pass.is_none() && (ms - hit_ms).abs() < 35.0 && hit.by.is_some() {
            return StrikeCut::Deferred(pending);
        }
        let ahead = pass.map_or(0.0, |p| ((ms - p.ms) / 1000.0).clamp(0.0, AHEAD) as f32);
        StrikeCut::Immediate(pending, ahead)
    }

    /// The world position of an active ragdoll's pelvis (part 0),
    /// or `None` when `id` has no ragdoll.
    pub fn pelvis(&self, id: SimId) -> Option<Vec3> {
        let fall = self.falls.get(&id)?;
        self.world.root_translation(fall.id)
    }

    /// Places all fallen bodies (both original `-`-side nodes and `+`-side
    /// sibling nodes) as their ragdolls lie.
    pub fn draw<'a>(
        &mut self,
        bodies: impl Iterator<Item = (SimId, Entity, &'a [Entity])>,
        ms: f64,
        transforms: &mut Query<&mut Transform>,
    ) {
        for (id, root, nodes) in bodies {
            if let Some(from_ms) = self.rises.get(&id).map(|rise| rise.from_ms) {
                let share = ((ms - from_ms) / RISE_MS) as f32;
                if share >= 1.0 || self.falls.contains_key(&id) {
                    self.rises.remove(&id);
                } else if let Some(rise) = self.rises.get(&id) {
                    ease_up(
                        rise,
                        share.max(0.0),
                        (root, nodes),
                        &mut self.rise_scratch,
                        transforms,
                    );
                    continue;
                }
            }
            let Some(fall) = self.falls.get_mut(&id) else {
                continue;
            };
            let Doll { template, rest } = &*fall.doll;
            let resting = self.world.resting(fall.id)
                && muscles(ms - fall.died_ms, fall.length_ms) == Muscles::LIMP
                && fall.pending_slice.is_none();
            if fall.still && resting {
                continue;
            }
            let Some(body_frames) = self.world.body_frames(fall.id) else {
                continue;
            };
            let rider_frames = self.world.rider_frames(fall.id).unwrap_or_else(Vec::new);
            if let Ok(mut t) = transforms.get_mut(root) {
                *t = Transform::from_translation(fall.root.translation)
                    .with_rotation(fall.root.rotation);
            }
            let to_model = fall.root.inverse();

            // Pose original `-`-side skeleton nodes.
            let mut neg_parts = vec![None; rest.len()];
            let mut pos_parts = vec![None; rest.len()];
            for &(orig_part, side, place) in &body_frames {
                let part = &template.parts[orig_part];
                let straight = part
                    .parent
                    .is_some_and(|parent| rest[part.node].0 == Some(template.parts[parent].node))
                    && part
                        .joint
                        .is_some_and(|joint| joint.on_child.translation.length() < JOINT_AT_NODE);
                let placed = !straight
                    || side == Side::Pos
                    || !self.world.has_parent_joint(fall.id, orig_part, side);
                let target = (placed, to_model.then(place));
                match side {
                    Side::Neg => neg_parts[part.node] = Some(target),
                    Side::Pos => pos_parts[part.node] = Some(target),
                }
            }
            for (rider, &(_, side, place)) in template.riders.iter().zip(&rider_frames) {
                let target = (true, to_model.then(place).then(rider.on_part));
                match side {
                    Side::Neg => neg_parts[rider.node] = Some(target),
                    Side::Pos => pos_parts[rider.node] = Some(target),
                }
            }

            // Write `-` hierarchy.
            model_space(rest, |index, above, rest_local| {
                let transform = nodes.get(index).and_then(|&e| transforms.get_mut(e).ok());
                match (neg_parts[index], transform) {
                    (Some((placed, model)), Some(mut t)) => {
                        t.rotation = (above.rotation.inverse() * model.rotation).normalize();
                        t.translation = if placed {
                            above.inverse().point(model.translation)
                        } else {
                            rest_local.translation
                        };
                        Frame::new(t.translation, t.rotation)
                    }
                    (_, Some(t)) => Frame::new(t.translation, t.rotation),
                    (_, None) => rest_local,
                }
            });

            // Write `+` sibling nodes (all direct children of `body.root`, so
            // their local Transform IS their model-space `Frame`!).
            if let Some(pos_nodes) = &fall.pos_nodes {
                let cut_locals = fall.cut_locals.as_deref().unwrap_or(&[]);
                let pos_model =
                    model_space(rest, |index, above, rest_local| match pos_parts[index] {
                        Some((_, model)) => above.inverse().then(model),
                        None => cut_locals.get(index).copied().unwrap_or(rest_local),
                    });
                for (index, &opt_entity) in pos_nodes.iter().enumerate() {
                    if let Some(e) = opt_entity
                        && let Ok(mut t) = transforms.get_mut(e)
                    {
                        let m = pos_model[index];
                        t.translation = m.translation;
                        t.rotation = m.rotation;
                    }
                }
            }
            fall.still = resting;
        }
    }
}

enum StrikeCut {
    None,
    Immediate(PendingSlice, f32),
    Deferred(PendingSlice),
}

/// Draws a living body getting up from its fall, `share` of the way from
/// where its fall left it (at 0) to the pose its own animation gave it this
/// frame (at 1, its nodes' transforms as posed, `rise`). Both poses are
/// taken in the body's model space as its root now stands, so the body also
/// moves from where its fall lay to where it stands. Each node the fall
/// placed (a part or a rider) has its place and turn there mixed, eased in
/// and out, and its local transform written from the mix.
///
/// Every other node keeps its local transform as posed and is carried by
/// the node above it. A mix of two places in model space is not where a
/// node hangs from a mix of its parent's, so writing every node from such
/// a mix would bring each node nearer its parent than it hangs. A node no
/// clip puts back each frame (`cast::held_nodes`) would keep that, and be
/// mixed again from it on the next frame. Sith armour's `necklwr_g` is such
/// a node and carries the helmet, which would sink into the chest as the
/// soldier got up. The nodes the fall placed are put back at rest before
/// each frame's pose for the same reason (`cast::at_rest`).
pub(crate) fn ease_up(
    rise: &Rise,
    share: f32,
    (root, nodes): (Entity, &[Entity]),
    scratch: &mut RiseScratch,
    transforms: &mut Query<&mut Transform>,
) {
    let Doll { template, rest } = &*rise.doll;
    let Ok(root_now) = transforms.get(root) else {
        return;
    };
    let to_model = Frame::new(root_now.translation, root_now.rotation).inverse();
    scratch.fallen.clear();
    scratch.fallen.resize(rest.len(), None);
    for &(part, side, place) in &rise.body {
        if side == Side::Neg
            && let Some(part) = template.parts.get(part)
            && let Some(slot) = scratch.fallen.get_mut(part.node)
        {
            *slot = Some(to_model.then(place));
        }
    }
    for (rider, &(_, side, place)) in template.riders.iter().zip(&rise.riders) {
        if side == Side::Neg
            && let Some(slot) = scratch.fallen.get_mut(rider.node)
        {
            *slot = Some(to_model.then(place).then(rider.on_part));
        }
    }
    scratch.locals.clear();
    scratch.posed.clear();
    scratch.mixed.clear();
    for (index, &(parent, translation, rotation)) in rest.iter().enumerate() {
        let rest_local = Frame::new(translation, rotation);
        let local = nodes
            .get(index)
            .and_then(|&entity| transforms.get(entity).ok())
            .map_or(rest_local, |t| Frame::new(t.translation, t.rotation));
        let above = parent
            .and_then(|parent| scratch.posed.get(parent).copied())
            .unwrap_or(Frame::IDENTITY);
        scratch.locals.push(local);
        scratch.posed.push(above.then(local));
    }
    let w = share * share * (3.0 - 2.0 * share);
    // Parents first: each node's place in model space as the rise draws it,
    // writing back local transforms for the nodes the fall placed.
    for (index, &(parent, _, _)) in rest.iter().enumerate() {
        let above = parent
            .and_then(|parent| scratch.mixed.get(parent).copied())
            .unwrap_or(Frame::IDENTITY);
        let here = match scratch.fallen.get(index).copied().flatten() {
            Some(from) => {
                let to = scratch.posed[index];
                let here = Frame::new(
                    from.translation.lerp(to.translation, w),
                    from.rotation.slerp(to.rotation, w).normalize(),
                );
                let local = above.inverse().then(here);
                if let Some(&entity) = nodes.get(index)
                    && let Ok(mut t) = transforms.get_mut(entity)
                {
                    t.translation = local.translation;
                    t.rotation = local.rotation;
                }
                here
            }
            None => above.then(scratch.locals[index]),
        };
        scratch.mixed.push(here);
    }
}

/// Reconstructs model-space node poses from world-space ragdoll part frames
/// (used when a deferred blade-crossing slice fires a few frames after spawn).
pub(crate) fn pose_from_world_parts(doll: &Doll, root: Frame, places: &[Frame]) -> Vec<Frame> {
    let to_model = root.inverse();
    let mut overrides = vec![None; doll.rest.len()];
    for (part, &place) in doll.template.parts.iter().zip(places) {
        overrides[part.node] = Some(to_model.then(place));
    }
    for rider in &doll.template.riders {
        if let Some(&place) = places.get(rider.part) {
            overrides[rider.node] = Some(to_model.then(place).then(rider.on_part));
        }
    }
    model_space(&doll.rest, |index, above, rest_local| {
        overrides[index].map_or(rest_local, |model| above.inverse().then(model))
    })
}
