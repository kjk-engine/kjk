//! The checks of the resting pose (`hang::rest_pose`) on the games' bodies
//! and hilts, with the thigh lifted as a walk, a run and a climb lift it.

use bevy::prelude::*;

use super::hang::{Around, CONTACT_MARGIN, Pose, rest_pose};
use super::{HiltStowShape, HipRig};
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
                    let around = Around::of(&rig, shape, side, (lifted, shin), Vec3::NEG_Z);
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
