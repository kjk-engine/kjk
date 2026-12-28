//! The checks of the resting pose (`hang::rest_pose`) on the games' bodies
//! and hilts, with the thigh lifted as a walk, a run and a climb lift it.

use bevy::prelude::*;

use super::hang::{Around, CONTACT_MARGIN, Pose, rest_pose};
use super::{HiltKind, HiltStowShape, HipRig, closest_between_tapered};
use crate::probe_kit::{check, not_installed};
use crate::viewer::{self, Placed};
use crate::weapons::arm;

/// The hilts the pose is checked with: K1's single, short and
/// double-bladed hilts.
const HILTS: [&str; 3] = ["w_lghtsbr_001", "w_shortsbr_001", "w_dblsbr_001"];

/// The thigh is lifted forward by every whole degree up to this many, and
/// swung back by every whole degree up to `BACK_MOST`. A run lifts the
/// thigh about 60 degrees, and stairs and a crouch more.
const LIFT_MOST: i32 = 90;
const BACK_MOST: i32 = 30;

/// Up to this lift (degrees) the hilt must clear the legs: a walk and a
/// run. Past it, a body may fold so far that nothing clears.
const CLEAR_UP_TO: i32 = 60;

/// The most (degrees) the hilt may turn for one degree more of lift: more
/// would be a jump in the pose. Where a thigh swung back meets the hilt,
/// the hilt turns by up to about 8 degrees for each degree of swing.
const MOST_TURN_PER_DEGREE: f32 = 10.0;

/// A fitted hilt stands at most this far (metres) off the body's skin, as
/// a mean along its length, and a double-bladed hilt at most this far. A
/// staff is straight and reaches the knee, and the thigh narrows away from
/// it: on the slim body its mean is 4.9 cm.
const FITS_WITHIN: f32 = 0.03;
const STAFF_FITS_WITHIN: f32 = 0.06;

/// The hilt's shape as `arm` measures it for K1's model `name`.
pub(super) fn shape_of(
    resolver: &vfs::resolver::Resolver,
    name: &str,
) -> Result<HiltStowShape, String> {
    let ir = viewer::model(resolver, name)?.ok_or(format!("{name}: not read"))?;
    let mut models = vec![Placed::at(ir, [0.0; 3])];
    let [held, _] = arm(
        &mut models,
        &mut Vec::new(),
        [Some(0), None],
        [Some(true), None],
        &super::probes::plain_sabers(),
        &mut Vec::new(),
    );
    held.and_then(|held| held.stow)
        .ok_or(format!("{name}: no shape"))
}

/// The hilt's resting pose on each body of `probes::BODIES`, with each of
/// K1's hilts on the right hip (and the single one on the left too), as
/// its thigh lifts forward up to `LIFT_MOST` degrees and swings back up to
/// `BACK_MOST`. The hilt clears the hips, the thigh and (for a staff) the
/// shin by at least its own radius whenever the thigh is lifted no
/// more than `CLEAR_UP_TO` degrees, and it never turns by more than
/// `MOST_TURN_PER_DEGREE` for one degree of lift.
pub(super) fn rest_poses() -> Result<String, String> {
    let Some(k1) = crate::k1_resolver() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let shapes = HILTS
        .iter()
        .map(|name| shape_of(&k1, name).map(|shape| (*name, shape)))
        .collect::<Result<Vec<_>, _>>()?;
    let discovery = crate::discover();
    let (mut lines, mut wrong) = (Vec::new(), Vec::new());
    for (game, body) in super::probes::BODIES {
        let Ok(resolver) =
            crate::installs::open(&discovery, game).and_then(|install| install.resolver(None))
        else {
            lines.push(format!("{body}: {}", not_installed(game)));
            continue;
        };
        let ir = viewer::model(&resolver, body)?.ok_or(format!("{body}: no model"))?;
        let rig = HipRig::of(&ir).ok_or(format!("{body}: no rig"))?;
        let rest = crate::cast::rest_of(&ir);
        let local = |node: usize| {
            let (_, translation, rotation) = rest[node];
            Transform::from_translation(translation).with_rotation(rotation)
        };
        for (name, shape) in &shapes {
            let sides: &[usize] = if name.starts_with("w_lghtsbr") {
                &[0, 1]
            } else {
                &[0]
            };
            for &side in sides {
                let (thigh, shin) = (local(rig.thighs[side]), local(rig.shins[side]));
                let pose_at = |lift: i32| {
                    let lifted = Transform {
                        rotation: Quat::from_rotation_x((lift as f32).to_radians())
                            * thigh.rotation,
                        ..thigh
                    };
                    let around =
                        crate::hilt_stow::around(&rig, shape, side, (lifted, shin), Vec3::NEG_Z);
                    let pose = rest_pose(shape, &rig, side, &around);
                    (pose, pose.clearance(shape, &around.capsules))
                };
                let poses: Vec<(i32, Pose, f32)> = (-BACK_MOST..=LIFT_MOST)
                    .map(|lift| {
                        let (pose, gap) = pose_at(lift);
                        (lift, pose, gap)
                    })
                    .collect();
                let worst = (poses.iter())
                    .filter(|(lift, ..)| *lift <= CLEAR_UP_TO)
                    .map(|&(lift, _, gap)| (gap, lift))
                    .fold((f32::INFINITY, 0), |a, b| if b.0 < a.0 { b } else { a });
                let (jump, jump_at) = (poses.windows(2))
                    .map(|pair| {
                        let turn = pair[0].1.along.angle_between(pair[1].1.along);
                        (turn.to_degrees(), pair[1].0)
                    })
                    .fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a });
                let standing = poses.iter().find(|(lift, ..)| *lift == 0);
                let lean = standing.map_or(0.0, |(_, pose, _)| {
                    pose.along.angle_between(Vec3::NEG_Z).to_degrees()
                });
                let lifted = poses.iter().find(|(lift, ..)| *lift == CLEAR_UP_TO);
                let turned = lifted.map_or(0.0, |(_, pose, _)| {
                    pose.along.angle_between(Vec3::NEG_Z).to_degrees()
                });
                let label = format!("{body} {name} side {side}");
                let fit = super::fit::of(&rig, shape, side);
                let moved = (fit.belt.x - rig.belt(side, shape.kind).x) * rig.out[side];
                let fitted = fit.gap.map_or("no fit".to_owned(), |gap| {
                    format!(
                        "loop {:.1} cm further out, leaning {:.0}° back and {:.0}° out, {:.1} cm off the skin, capsules {:.1}, {:.1} and {:.1} cm narrower, {}",
                        moved * 100.0,
                        fit.lean.0,
                        fit.lean.1,
                        gap * 100.0,
                        fit.narrower[0] * 100.0,
                        fit.narrower[1] * 100.0,
                        fit.narrower[2] * 100.0,
                        if fit.clears_arm { "clear of the arm" } else { "inside the arm at rest" }
                    )
                });
                lines.push(format!(
                    "{label}: fitted {fitted}; leans {lean:.1}° standing, {turned:.1}° at a {CLEAR_UP_TO}° lift, nearest {:.1} cm at a {}° lift, largest turn {jump:.2}° a degree at a {jump_at}° lift",
                    worst.0 * 100.0,
                    worst.1
                ));
                let within = if shape.kind == super::HiltKind::Double {
                    STAFF_FITS_WITHIN
                } else {
                    FITS_WITHIN
                };
                let lies_off = fit.gap.is_none_or(|gap| gap > within);
                if lies_off || worst.0 < -CONTACT_MARGIN || jump > MOST_TURN_PER_DEGREE {
                    wrong.push(label);
                }
            }
        }
    }
    check(
        wrong.is_empty(),
        format!("wrong: {wrong:?}; {}", lines.join("; ")),
    )
}

/// The Jedi robes of both games, and TSL's armours `pfbmm` and `pmbmm`,
/// which hang a skirt behind. TSL's robes and skirts hang from bones of
/// their own.
const ROBES: [(vfs::Game, &str); 10] = [
    (vfs::Game::Kotor1, "pfbim"),
    (vfs::Game::Kotor1, "pmbim"),
    (vfs::Game::Kotor1, "pfbjm"),
    (vfs::Game::Kotor1, "pmbjm"),
    (vfs::Game::Kotor2, "pfbim"),
    (vfs::Game::Kotor2, "pmbim"),
    (vfs::Game::Kotor2, "pfbmm"),
    (vfs::Game::Kotor2, "pmbmm"),
    (vfs::Game::Kotor2, "pfbnm"),
    (vfs::Game::Kotor2, "pmbnm"),
];

/// On a robe, K1's single hilt leans out by at most this many degrees.
/// Measured over its robe, TSL's female Jedi robe `pfbnm` had the hilt
/// lean 12 degrees out.
const ROBE_LEAN_OUT_MOST: f32 = 9.0;

/// On a robe, with the legs in the rest pose, K1's single hilt stands at
/// most this many degrees off straight down. Measured over its robe,
/// `pfbnm` had it stand at 17.5 degrees.
const ROBE_STANDS_MOST: f32 = 16.0;

/// On a robe, the belt loop lies at most this far (metres) from the
/// body's middle. Measured over its robe, TSL's male Jedi robe `pmbnm` had
/// the loop 24 cm out.
const ROBE_LOOP_MOST: f32 = 0.19;

/// K1's single hilt on each side of each body of `ROBES`: it hangs from
/// the belt under the robe, as on a body without one.
pub(super) fn robes() -> Result<String, String> {
    let Some(k1) = crate::k1_resolver() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let shape = shape_of(&k1, "w_lghtsbr_001")?;
    let discovery = crate::discover();
    let (mut lines, mut wrong) = (Vec::new(), Vec::new());
    for (game, body) in ROBES {
        let Ok(resolver) =
            crate::installs::open(&discovery, game).and_then(|install| install.resolver(None))
        else {
            lines.push(format!("{body}: {}", not_installed(game)));
            continue;
        };
        let ir = viewer::model(&resolver, body)?.ok_or(format!("{body}: no model"))?;
        let rig = HipRig::of(&ir).ok_or(format!("{body}: no rig"))?;
        let rest = crate::cast::rest_of(&ir);
        let local = |node: usize| {
            let (_, translation, rotation) = rest[node];
            Transform::from_translation(translation).with_rotation(rotation)
        };
        for side in 0..2 {
            let fit = super::fit::of(&rig, &shape, side);
            let legs = (local(rig.thighs[side]), local(rig.shins[side]));
            let around = crate::hilt_stow::around(&rig, &shape, side, legs, Vec3::NEG_Z);
            let pose = rest_pose(&shape, &rig, side, &around);
            let stands = pose.along.angle_between(Vec3::NEG_Z).to_degrees();
            let to_loop = fit.belt.x.abs();
            let label = format!("{game:?} {body} side {side}");
            lines.push(format!(
                "{label}: loop {:.1} cm out, leaning {:.0}° out, standing at {stands:.1}°",
                to_loop * 100.0,
                fit.lean.1
            ));
            if fit.lean.1 > ROBE_LEAN_OUT_MOST
                || stands > ROBE_STANDS_MOST
                || to_loop > ROBE_LOOP_MOST
            {
                wrong.push(label);
            }
        }
    }
    check(
        wrong.is_empty(),
        format!("wrong: {wrong:?}; {}", lines.join("; ")),
    )
}

/// The deepest (metres) any point of `pose`'s whole length lies inside
/// `around`'s capsules.
fn whole_length_sink(shape: &HiltStowShape, pose: &Pose, around: &Around) -> f32 {
    let (from, to) = pose.ends(shape);
    let min_dist = around
        .capsules
        .iter()
        .map(|capsule| closest_between_tapered(from, to, capsule).distance)
        .fold(f32::INFINITY, f32::min);
    (shape.radius - min_dist).max(0.0)
}

/// Every player body (`pfb*`, `pmb*`) in K1 and TSL, on both hips, with
/// K1's single, short and double-bladed hilts, across a 2° grid of lateral
/// pelvis tilt (-20°..+20°) and thigh spread (-10°..+40°).
pub(super) fn survey() -> Result<String, String> {
    const TILT_MAX_HALF: i32 = 10; // -20..=+20 in 2° steps
    const SPREAD_RANGE: (i32, i32) = (-5, 20); // -10..=+40 in 2° steps
    const TILT_JUMP_MOST: f32 = 4.0;
    const SPREAD_JUMP_MOST: f32 = 8.0;
    const ZERO_LEAN_TOL: f32 = 1.5;

    let Some(k1) = crate::k1_resolver() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let shapes = HILTS
        .iter()
        .map(|name| shape_of(&k1, name).map(|shape| (*name, shape)))
        .collect::<Result<Vec<_>, _>>()?;
    let discovery = crate::discover();
    let games = [
        ("K1", vfs::Game::Kotor1, Some(k1)),
        (
            "TSL",
            vfs::Game::Kotor2,
            crate::installs::open(&discovery, vfs::Game::Kotor2)
                .and_then(|install| install.resolver(None))
                .ok(),
        ),
    ];

    let tilts: Vec<i32> = (-TILT_MAX_HALF..=TILT_MAX_HALF).map(|i| i * 2).collect();
    let spreads: Vec<i32> = (SPREAD_RANGE.0..=SPREAD_RANGE.1).map(|i| i * 2).collect();

    let mut bodies_checked = 0usize;
    let mut wrong = Vec::new();
    let mut worst_tilt_jump = (0.0_f32, String::new());
    let mut worst_spread_jump = (0.0_f32, String::new());
    let mut worst_zero = (0.0_f32, String::new());
    let mut worst_sink = [(0.0_f32, String::new()), (0.0_f32, String::new())];

    for (game_name, _game, resolver) in &games {
        let Some(resolver) = resolver else {
            continue;
        };
        let mut names: Vec<String> = resolver
            .names(fmt_odyssey::ResType::MDL)
            .into_iter()
            .filter(|name| name.starts_with("pfb") || name.starts_with("pmb"))
            .collect();
        names.sort();
        names.dedup();
        for body in names {
            let Some(ir) = viewer::model(resolver, &body)? else {
                continue;
            };
            let Some(rig) = HipRig::of(&ir) else {
                continue;
            };
            bodies_checked += 1;
            let rest = crate::cast::rest_of(&ir);
            let local = |node: usize| {
                let (_, translation, rotation) = rest[node];
                Transform::from_translation(translation).with_rotation(rotation)
            };
            for (hilt_name, shape) in &shapes {
                let sink_slot = usize::from(shape.kind == HiltKind::Double);
                for side in 0..2 {
                    let (thigh, shin) = (local(rig.thighs[side]), local(rig.shins[side]));
                    let fit = super::fit::of(&rig, shape, side);
                    let fit_lean = fit.lean.0.hypot(fit.lean.1);
                    let mut grid: Vec<Vec<(f32, Pose)>> = Vec::with_capacity(tilts.len());
                    for &tilt in &tilts {
                        let pelvis_rot = Quat::from_rotation_y((tilt as f32).to_radians());
                        let gravity = pelvis_rot.inverse() * Vec3::NEG_Z;
                        let mut row = Vec::with_capacity(spreads.len());
                        for &spread in &spreads {
                            let spread_hip = Quat::from_rotation_y(
                                (-(spread as f32) * rig.out[side]).to_radians(),
                            );
                            let spread_thigh = rig.turn * spread_hip * rig.turn.inverse();
                            let posed_thigh = Transform {
                                rotation: spread_thigh * thigh.rotation,
                                ..thigh
                            };
                            let around = crate::hilt_stow::around(
                                &rig,
                                shape,
                                side,
                                (posed_thigh, shin),
                                gravity,
                            );
                            let pose = rest_pose(shape, &rig, side, &around);
                            let turn_deg = pose.along.angle_between(around.down).to_degrees();
                            let sink = whole_length_sink(shape, &pose, &around);
                            let tag = format!(
                                "{game_name} {body} {hilt_name} s{side} tilt {tilt}° spread {spread}°"
                            );
                            if sink > worst_sink[sink_slot].0 {
                                worst_sink[sink_slot] = (sink, tag);
                            }
                            if tilt == 0 && spread == 0 {
                                let diff = (turn_deg - fit_lean).abs();
                                if diff > worst_zero.0 {
                                    worst_zero =
                                        (diff, format!("{game_name} {body} {hilt_name} s{side}"));
                                }
                                if diff > ZERO_LEAN_TOL {
                                    wrong.push(format!(
                                        "{game_name} {body} {hilt_name} s{side} zero {turn_deg:.2}° vs fit {fit_lean:.2}°"
                                    ));
                                }
                            }
                            row.push((turn_deg, pose));
                        }
                        grid.push(row);
                    }
                    let mut max_tilt_jump = 0.0_f32;
                    let mut tilt_jump_at = String::new();
                    let mut max_spread_jump = 0.0_f32;
                    let mut spread_jump_at = String::new();
                    for ti in 0..tilts.len() {
                        for si in 0..spreads.len() {
                            let cur = grid[ti][si].0;
                            if ti + 1 < tilts.len() {
                                let d = (grid[ti + 1][si].0 - cur).abs();
                                if d > max_tilt_jump {
                                    max_tilt_jump = d;
                                    tilt_jump_at = format!(
                                        "tilt {}..{}° spread {}°",
                                        tilts[ti],
                                        tilts[ti + 1],
                                        spreads[si]
                                    );
                                }
                            }
                            if si + 1 < spreads.len() {
                                let d = (grid[ti][si + 1].0 - cur).abs();
                                if d > max_spread_jump {
                                    max_spread_jump = d;
                                    spread_jump_at = format!(
                                        "tilt {}° spread {}..{}°",
                                        tilts[ti],
                                        spreads[si],
                                        spreads[si + 1]
                                    );
                                }
                            }
                        }
                    }
                    if max_tilt_jump > worst_tilt_jump.0 {
                        worst_tilt_jump = (
                            max_tilt_jump,
                            format!("{game_name} {body} {hilt_name} s{side} ({tilt_jump_at})"),
                        );
                    }
                    if max_spread_jump > worst_spread_jump.0 {
                        worst_spread_jump = (
                            max_spread_jump,
                            format!("{game_name} {body} {hilt_name} s{side} ({spread_jump_at})"),
                        );
                    }
                    if max_tilt_jump > TILT_JUMP_MOST {
                        wrong.push(format!(
                            "{game_name} {body} {hilt_name} s{side} tilt jump {max_tilt_jump:.2}° at {tilt_jump_at}"
                        ));
                    }
                    if max_spread_jump > SPREAD_JUMP_MOST {
                        wrong.push(format!(
                            "{game_name} {body} {hilt_name} s{side} spread jump {max_spread_jump:.2}° at {spread_jump_at}"
                        ));
                    }
                }
            }
        }
    }

    check(
        bodies_checked > 0 && wrong.is_empty(),
        format!(
            "bodies={bodies_checked}, wrong={wrong:?}, worst tilt jump {:.2}° ({}), worst spread jump {:.2}° ({}), worst zero diff {:.2}° ({}), worst whole-length sink single/short {:.2} cm ({}) double {:.2} cm ({})",
            worst_tilt_jump.0,
            worst_tilt_jump.1,
            worst_spread_jump.0,
            worst_spread_jump.1,
            worst_zero.0,
            worst_zero.1,
            worst_sink[0].0 * 100.0,
            worst_sink[0].1,
            worst_sink[1].0 * 100.0,
            worst_sink[1].1,
        ),
    )
}

/// On K1's `pfbam`, `pfbcm`, `pfbdm` and `pfbem`, with `s_female03`
/// `pause1`'s lateral pelvis roll (-13.5°) and the standing right thigh
/// held vertical in world space, the resting turn stays within 3° of the
/// fitted lean.
pub(super) fn reported_pose() -> Result<String, String> {
    const REPORTED: [&str; 4] = ["pfbam", "pfbcm", "pfbdm", "pfbem"];
    const PAUSE1_ROLL: f32 = -13.5;
    const TOLERANCE: f32 = 3.0;

    let Some(k1) = crate::k1_resolver() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let shape = shape_of(&k1, "w_lghtsbr_001")?;
    let pelvis_rot = Quat::from_rotation_y(PAUSE1_ROLL.to_radians());
    let gravity = pelvis_rot.inverse() * Vec3::NEG_Z;
    let mut lines = Vec::new();
    let mut wrong = Vec::new();
    for body in REPORTED {
        let ir = viewer::model(&k1, body)?.ok_or(format!("{body}: no model"))?;
        let rig = HipRig::of(&ir).ok_or(format!("{body}: no rig"))?;
        let rest = crate::cast::rest_of(&ir);
        let local = |node: usize| {
            let (_, translation, rotation) = rest[node];
            Transform::from_translation(translation).with_rotation(rotation)
        };
        let (thigh, shin) = (local(rig.thighs[0]), local(rig.shins[0]));
        let counter = rig.turn * pelvis_rot.inverse() * rig.turn.inverse();
        let posed_thigh = Transform {
            rotation: counter * thigh.rotation,
            ..thigh
        };
        let around = crate::hilt_stow::around(&rig, &shape, 0, (posed_thigh, shin), gravity);
        let pose = rest_pose(&shape, &rig, 0, &around);
        let fit = super::fit::of(&rig, &shape, 0);
        let fit_lean = fit.lean.0.hypot(fit.lean.1);
        let turn = pose.along.angle_between(around.down).to_degrees();
        let diff = (turn - fit_lean).abs();
        lines.push(format!("{body}: turn {turn:.2}° (fit {fit_lean:.2}°)"));
        if diff > TOLERANCE {
            wrong.push(format!("{body}: {turn:.2}° vs fit {fit_lean:.2}°"));
        }
    }
    check(
        wrong.is_empty(),
        format!("wrong: {wrong:?}; {}", lines.join(", ")),
    )
}
