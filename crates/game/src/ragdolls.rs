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

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use collision::{Contents, UNIT};
use ragdoll::{Frame, Group, Material, Muscles, Side, SlicePlane, Solid, Template};
use sim::combat::fighter::{Location, Outcome};
use sim::combat::saber::Move;
use sim::combat::{Delivery, Fighter};
use sim::{SimId, Snapshot};

use crate::bolt_hits::BoltHit;
use crate::cast::{self, Blended, BodyRig, Rest};
use crate::settings::DismemberMode;
use crate::severing;

/// The level's faces are taken in around each falling island's root, in a
/// box (metres). The box reaches 6 m below and 3 m above. To each side, it
/// reaches as far as the body does plus `REGATHER`, and at least 5 m.
const GATHER: [f32; 3] = [5.0, 6.0, 3.0];
/// A falling island takes in the faces around it again once its root has
/// moved this far (metres) from where they were last taken in.
const REGATHER: f32 = 2.5;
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
struct SwingPass {
    ms: f64,
    part: usize,
    point: Vec3,
    blade: Vec3,
    velocity: Vec3,
    speed: f32,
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
fn blade_severable_parts(template: &Template) -> Vec<bool> {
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
fn blade_hit_part(template: &Template, location: Location, severable: &[bool]) -> Option<usize> {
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
fn blade_primary_part(template: &Template, part: usize, severable: &[bool]) -> usize {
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
fn part_subtree_mask(template: &Template, root_part: usize, severable: &[bool]) -> Vec<bool> {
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

/// World-space proximal joint anchor, distal bone axis, bone length, and
/// conservative cross-sectional radius of `part` at `place`.
fn blade_part_frame(part: &ragdoll::Part, place: Frame) -> Option<(Vec3, Vec3, f32, f32)> {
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
fn blade_joint_clears(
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
fn resolve_blade_local_plane(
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
fn build_blade_slice_plane(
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
    edge: severing::Edge,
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
}

/// A body model's ragdoll: its template, and its skeleton's rest pose (each
/// node's parent and place on it), which the ragdoll's poses are drawn on.
pub struct Doll {
    pub template: Arc<Template>,
    pub rest: Arc<Rest>,
}

/// How a dying body's nodes stand apart in its death animation: at rest
/// length but for the one node a retarget moved (it and its place), or as
/// its clip drew them.
#[derive(Clone, Copy)]
pub enum Lengths {
    Rest(Option<(usize, Vec3)>),
    Drawn,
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

/// Every ragdoll of a world.
#[derive(Default)]
pub struct Ragdolls {
    world: ragdoll::World,
    /// Each body model's doll, by model and how it is made (`None`: its
    /// skeleton has no ragdoll).
    dolls: BTreeMap<(String, &'static str), Option<Arc<Doll>>>,
    falls: BTreeMap<SimId, Fall>,
    /// A floor put under a level that has no faces (the course's boxes).
    floor: bool,
    stepped_ms: Option<f64>,
    /// The last step's cost (ms).
    pub step_ms: f64,
    /// Cuts ready for `severing::apply` this frame.
    pub severed: Vec<(SimId, severing::Sever)>,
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
fn parts_at(template: &Template, root: Frame, pose: &[Frame]) -> Vec<Frame> {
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
    lengths: Lengths,
) -> Vec<Frame> {
    model_space(rest, |index, _, rest| {
        let drawn = nodes.get(index).and_then(|&node| transforms.get(node).ok());
        let rotation = drawn.map_or(rest.rotation, |t| t.rotation);
        let translation = match (lengths, drawn) {
            (Lengths::Rest(Some((node, place))), _) if node == index => place,
            (Lengths::Drawn, Some(t)) => t.translation,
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
    pub fn register_pos_nodes(&mut self, id: SimId, pos_nodes: Vec<Option<Entity>>) {
        if let Some(fall) = self.falls.get_mut(&id) {
            fall.pos_nodes = Some(pos_nodes);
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

    /// Lets `id`'s fall go, if it has one.
    pub fn rise(&mut self, id: SimId) {
        if let Some(fall) = self.falls.remove(&id) {
            self.world.remove(fall.id);
        }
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

    /// A humanoid body's doll, by KOTOR's humanoid plan, fitted once per model.
    pub fn humanoid(&mut self, rig: &BodyRig) -> Option<Arc<Doll>> {
        self.doll(rig.model(), &rig.rest, "humanoid", |skeleton| {
            Template::fit(&ragdoll::humanoid::PLAN, skeleton)
        })
    }

    /// A creature's doll fitted to its skeleton alone (beasts; droids of metal).
    pub fn creature(&mut self, ir: &ModelIr, material: Material) -> Option<Arc<Doll>> {
        let rest = cast::rest_of(ir);
        let kind = match material {
            Material::Flesh => "flesh",
            Material::Metal => "metal",
        };
        self.doll(ir, &rest, kind, |skeleton| {
            Template::auto(skeleton, material)
        })
    }

    fn doll(
        &mut self,
        ir: &ModelIr,
        rest: &Rest,
        kind: &'static str,
        fit: impl FnOnce(&ragdoll::Skeleton) -> Result<Template, String>,
    ) -> Option<Arc<Doll>> {
        self.dolls
            .entry((ir.name.to_ascii_lowercase(), kind))
            .or_insert_with(|| match fitted(ir, rest, fit) {
                Ok(template) => Some(Arc::new(Doll {
                    template: Arc::new(template),
                    rest: Arc::from(rest),
                })),
                Err(why) => {
                    warn!("{}: no ragdoll ({why})", ir.name);
                    None
                }
            })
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
        let faces = built.faces_in(
            (min.to_array(), max.to_array()),
            Contents::SOLID | Contents::SHAPE,
            doors.as_deref(),
        );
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
        let mut fired: Vec<(SimId, severing::Sever)> = Vec::new();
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
                severing::Sever {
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
        let Some(edge) = severing::edge(hit, sheet.as_ref()) else {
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
                severing::Edge::Saber => true,
                severing::Edge::Blade => {
                    severing::roll_percent(d.id, hit.tick, 1) < BLADE_CHANCE_FULL + blade_bonus
                }
            },
            DismemberMode::Classic => match edge {
                severing::Edge::Saber => {
                    dramatic || multi_kill || severing::roll_percent(d.id, hit.tick, 1) < 33
                }
                severing::Edge::Blade => {
                    severing::roll_percent(d.id, hit.tick, 1) < BLADE_CHANCE_CLASSIC + blade_bonus
                }
            },
        };
        if !should_cut {
            debug!(victim = d.id.0, edge = ?edge, "cut skipped: chance roll");
            return StrikeCut::None;
        }

        let (pass, plane, blade_axis, swing_vel, part_mask, blade_local) = match edge {
            severing::Edge::Saber => {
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
            severing::Edge::Blade => {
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

    /// Places all fallen bodies (both original `-`-side nodes and `+`-side
    /// sibling nodes) as their ragdolls lie.
    pub fn draw<'a>(
        &mut self,
        bodies: impl Iterator<Item = (SimId, Entity, &'a [Entity])>,
        ms: f64,
        transforms: &mut Query<&mut Transform>,
    ) {
        for (id, root, nodes) in bodies {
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
                let pos_model =
                    model_space(rest, |index, above, rest_local| match pos_parts[index] {
                        Some((_, model)) => above.inverse().then(model),
                        None => rest_local,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_humanoid_template() -> Template {
        let raw: &[(&str, Option<usize>, [f32; 3])] = &[
            ("pelvis_g", None, [0.0, 0.0, 0.95]),
            ("torso_g", Some(0), [0.0, 0.0, 1.08]),
            ("torsoupr_g", Some(1), [0.0, 0.0, 1.36]),
            ("neck_g", Some(2), [0.0, 0.0, 1.48]),
            ("head_g", Some(3), [0.0, 0.0, 1.54]),
            ("lbicep_g", Some(2), [-0.20, 0.0, 1.38]),
            ("lforearm_g", Some(5), [-0.24, 0.0, 1.10]),
            ("lhand_g", Some(6), [-0.25, 0.0, 0.85]),
            ("rbicep_g", Some(2), [0.20, 0.0, 1.38]),
            ("rforearm_g", Some(8), [0.24, 0.0, 1.10]),
            ("rhand_g", Some(9), [0.25, 0.0, 0.85]),
            ("lthigh_g", Some(0), [-0.11, 0.0, 0.92]),
            ("lshin_g", Some(11), [-0.11, 0.0, 0.50]),
            ("lfoot_g", Some(12), [-0.11, 0.0, 0.08]),
            ("rthigh_g", Some(0), [0.11, 0.0, 0.92]),
            ("rshin_g", Some(14), [0.11, 0.0, 0.50]),
            ("rfoot_g", Some(15), [0.11, 0.0, 0.08]),
        ];
        let nodes: Vec<ragdoll::Node> = raw
            .iter()
            .map(|&(name, parent, pos)| ragdoll::Node {
                name: name.into(),
                parent,
                rest: Frame::new(Vec3::from_array(pos), Quat::IDENTITY),
            })
            .collect();
        let skel = ragdoll::Skeleton {
            nodes: &nodes,
            skin: &[],
        };
        Template::fit(&ragdoll::humanoid::PLAN, &skel).expect("humanoid template fits")
    }

    #[test]
    fn vibroblade_excludes_torso_and_targets_arms_legs_head_only() {
        let template = Arc::new(test_humanoid_template());
        let places: Vec<Frame> = template.parts.iter().map(|p| p.rest).collect();
        let severable = blade_severable_parts(&template);

        // Core parts (pelvis, belly, chest) are NEVER severable by vibroblade.
        for (i, part) in template.parts.iter().enumerate() {
            assert_eq!(
                severable[i],
                part.group != Group::Core,
                "part '{}' ({:?}) severable mismatch",
                part.name,
                part.group
            );
        }

        // Torso hit locations (including chest/back sides) map to None so they
        // only dismember when a swept blade genuinely crosses a limb/head.
        for torso_loc in [
            Location::None,
            Location::Chest,
            Location::Back,
            Location::Waist,
            Location::ChestLeft,
            Location::ChestRight,
            Location::BackLeft,
            Location::BackRight,
        ] {
            assert_eq!(
                blade_hit_part(&template, torso_loc, &severable),
                None,
                "torso location {torso_loc:?} must not map to a vibroblade cut part"
            );
        }

        // Every arm, leg, and head location builds a valid limb-scoped cut that
        // severs ONLY that limb/head while keeping torso 100% intact.
        for limb_loc in [
            Location::Head,
            Location::ArmLeft,
            Location::ArmRight,
            Location::HandLeft,
            Location::HandRight,
            Location::LegLeft,
            Location::LegRight,
            Location::FootLeft,
            Location::FootRight,
        ] {
            let raw_target = blade_hit_part(&template, limb_loc, &severable)
                .unwrap_or_else(|| panic!("{limb_loc:?} should map to a limb/head part"));
            let target = blade_primary_part(&template, raw_target, &severable);
            let mask = part_subtree_mask(&template, target, &severable);
            let (plane, blade_axis, swing_vel) = build_blade_slice_plane(
                &template,
                &places,
                None,
                target,
                &mask,
                Vec3::Y,
                (SimId(42), 100),
            )
            .unwrap_or_else(|| panic!("{limb_loc:?}: build_blade_slice_plane must succeed"));

            let mut world = ragdoll::World::new();
            let id = world.spawn(template.clone(), &places, Vec3::ZERO, false);
            let res = world
                .slice_parts(id, plane, blade_axis, swing_vel, 0.0, Some(&mask))
                .unwrap_or_else(|| panic!("{limb_loc:?}: World::slice_parts must succeed"));
            assert!(
                !res.separated_pelvis_from_chest,
                "{limb_loc:?}: torso must never separate"
            );
            for (i, part) in template.parts.iter().enumerate() {
                if part.group == Group::Core {
                    assert_eq!(
                        res.part_split[i],
                        ragdoll::PartSplit::Neg,
                        "{limb_loc:?}: core part '{}' must stay intact",
                        part.name
                    );
                }
            }
        }
    }

    #[test]
    fn vibroblade_steep_swing_pass_clears_joint_with_thickness() {
        let template = test_humanoid_template();
        let places: Vec<Frame> = template.parts.iter().map(|p| p.rest).collect();
        let severable = blade_severable_parts(&template);

        for (name, lean_cos) in [
            ("upper arm left", 0.50f32),
            ("upper arm left", 0.55f32),
            ("thigh right", 0.55f32),
            ("head", 0.72f32),
            ("head", 0.85f32),
        ] {
            let target = template
                .parts
                .iter()
                .position(|p| p.name == name)
                .expect("part exists");
            let mask = part_subtree_mask(&template, target, &severable);
            let (prox, bone_axis, bone_len, radius) =
                blade_part_frame(&template.parts[target], places[target]).expect("frame");
            let perp = bone_axis.any_orthonormal_vector();
            let sin_a = (1.0 - lean_cos * lean_cos).max(0.0).sqrt();
            let desired_normal = (bone_axis * lean_cos + perp * sin_a).normalize();
            let blade = desired_normal.any_orthonormal_vector();
            let velocity = desired_normal.cross(blade).normalize() * 5.0;
            let pass = SwingPass {
                ms: 100.0,
                part: target,
                // Worst case: pass right near proximal end (`t = 0.26` clamp).
                point: prox + bone_axis * (bone_len * 0.20),
                blade,
                velocity,
                speed: 5.0,
            };
            let (plane, _, _) = build_blade_slice_plane(
                &template,
                &places,
                Some(pass),
                target,
                &mask,
                Vec3::Y,
                (SimId(7), 200),
            )
            .unwrap_or_else(|| panic!("{name} (cos={lean_cos}): plane must build"));
            assert!(
                blade_joint_clears(
                    prox,
                    bone_axis,
                    radius,
                    plane.point,
                    plane.normal,
                    template.parts[target].group == Group::Head,
                ),
                "{name} (cos={lean_cos}): plane must clear proximal joint including limb thickness"
            );
        }
    }

    #[test]
    fn vibroblade_deferred_local_plane_tracks_moved_limb() {
        let template = Arc::new(test_humanoid_template());
        let places: Vec<Frame> = template.parts.iter().map(|p| p.rest).collect();
        let severable = blade_severable_parts(&template);
        let target = template
            .parts
            .iter()
            .position(|p| p.name == "upper arm left")
            .expect("upper arm left");
        let mask = part_subtree_mask(&template, target, &severable);
        let (plane, blade_axis, swing_vel) = build_blade_slice_plane(
            &template,
            &places,
            None,
            target,
            &mask,
            Vec3::Y,
            (SimId(9), 300),
        )
        .expect("initial plane");
        let inv = places[target].inverse();
        let local_pt = inv.point(plane.point);
        let local_n = (inv.rotation * plane.normal).normalize();

        // Simulate 150 ms of knockback + spin so the whole body & arm moved far
        // from the original strike-time world plane.
        let delta = Frame::new(Vec3::new(0.45, -0.35, 0.15), Quat::from_rotation_z(0.65));
        let moved_places: Vec<Frame> = places.iter().map(|&f| delta.then(f)).collect();

        let rebuilt =
            resolve_blade_local_plane(&template, &moved_places, target, local_pt, local_n)
                .expect("resolved local plane must remain valid after limb moves");
        let mut world = ragdoll::World::new();
        let id = world.spawn(template.clone(), &moved_places, Vec3::ZERO, false);
        let res = world
            .slice_parts(id, rebuilt, blade_axis, swing_vel, 0.0, Some(&mask))
            .expect("moved limb must still sever cleanly");
        assert!(!res.separated_pelvis_from_chest);
        assert_ne!(
            res.part_split[target],
            ragdoll::PartSplit::Neg,
            "moved target arm must sever cleanly"
        );
    }

    #[test]
    fn vibroblade_auto_template_excludes_root_and_heavy_subtrees() {
        // Synthetic Template::auto creature: heavy core (node 0), heavy thorax
        // child (node 1, >35% mass), and two light outer limbs (nodes 2 & 3).
        let nodes = vec![
            ragdoll::Node {
                name: "root".into(),
                parent: None,
                rest: Frame::new(Vec3::new(0.0, 0.0, 0.8), Quat::IDENTITY),
            },
            ragdoll::Node {
                name: "thorax".into(),
                parent: Some(0),
                rest: Frame::new(Vec3::new(0.0, 0.5, 0.9), Quat::IDENTITY),
            },
            ragdoll::Node {
                name: "claw_l".into(),
                parent: Some(1),
                rest: Frame::new(Vec3::new(-0.4, 0.6, 0.7), Quat::IDENTITY),
            },
            ragdoll::Node {
                name: "tail".into(),
                parent: Some(0),
                rest: Frame::new(Vec3::new(0.0, -0.5, 0.7), Quat::IDENTITY),
            },
        ];
        let mut skin = Vec::new();
        let add_box = |skin: &mut Vec<ragdoll::Vertex>, node: usize, c: Vec3, r: f32| {
            for dx in [-1.0f32, 0.0, 1.0] {
                for dy in [-1.0f32, 1.0] {
                    for dz in [-1.0f32, 0.0, 1.0] {
                        skin.push(ragdoll::Vertex::rigid(c + Vec3::new(dx, dy, dz) * r, node));
                    }
                }
            }
        };
        add_box(&mut skin, 0, Vec3::new(0.0, 0.0, 0.8), 0.30);
        add_box(&mut skin, 1, Vec3::new(0.0, 0.5, 0.9), 0.28);
        add_box(&mut skin, 2, Vec3::new(-0.4, 0.6, 0.7), 0.11);
        add_box(&mut skin, 3, Vec3::new(0.0, -0.5, 0.7), 0.11);

        let skel = ragdoll::Skeleton {
            nodes: &nodes,
            skin: &skin,
        };
        let tmpl = Template::auto(&skel, Material::Flesh).expect("auto template");
        let sev = blade_severable_parts(&tmpl);
        assert!(!sev[0], "auto root part 0 must never be severable");
        for (i, part) in tmpl.parts.iter().enumerate() {
            if i == 0 {
                assert!(!sev[i]);
            } else if part.mass > 0.35 {
                assert!(!sev[i], "heavy non-root part {i} must not be severable");
            }
        }
        assert!(
            sev.iter().any(|&b| b),
            "light peripheral appendages on Template::auto should remain severable"
        );
    }
}
