//! Locomotion weight and inertia probes (`loco_weight`;
//! `kjk sim probes --only "loco weight"`).

use std::f32::consts::FRAC_PI_2;
use std::time::Instant;

use bevy::ecs::system::SystemState;
use bevy::prelude::*;

use crate::cast;
use crate::foot_plant::{Feet, FootAdjust, Legs};
use crate::ground_lean::Floor;
use crate::loco_weight::{LocoWeight, MAX_SQUASH_M, Sample, StrideKind};
use crate::probe_kit::{Checks, check};

const FRAME_MS: f64 = 16.0;
const SOLE_TOL_M: f32 = 0.005;
const COST_MS: f64 = 0.1;

pub fn probes() -> Checks {
    vec![
        ("standing still stays zero", standing_still()),
        ("acceleration, sprint and braking pitch", accel_and_brake()),
        (
            "turn banking and shoulder lag symmetry",
            turn_bank_and_lag(),
        ),
        ("landing compression and foot lock", landing_and_foot_lock()),
        (
            "head horizon stabilization and undo",
            head_stabilize_and_undo(),
        ),
        ("teleport and pause reset cleanly", teleport_and_pause()),
        ("combat and cutscene discipline", combat_discipline()),
        (
            "slope posture lean (uphill, downhill, cross)",
            slope_posture(),
        ),
        ("start/stop stride warping", stride_warping()),
        (
            "turn-in-place alternating pivot steps",
            turn_in_place_steps(),
        ),
        ("frame rate invariance", frame_rate_invariance()),
        ("turn_root axis invariance", turn_root_invariance()),
        ("twenty bodies cost", cost()),
    ]
}

fn base_sample(ms: f64) -> Sample {
    Sample {
        position: Vec3::ZERO,
        velocity: Vec3::ZERO,
        facing_rad: FRAC_PI_2,
        on_ground: true,
        active: true,
        near: 1.0,
        armed: false,
        crouched: false,
        raise_share: 0.0,
        saber_locked: false,
        can_squash: true,
        floor_normal: None,
        stride_kind: StrideKind::None,
        ms,
    }
}

fn standing_still() -> Result<String, String> {
    let mut loco = LocoWeight::default();
    let mut max_angle = 0.0f32;
    let mut max_squash = 0.0f32;
    for i in 0..120 {
        let out = loco.step(base_sample(i as f64 * FRAME_MS));
        max_angle = max_angle
            .max(out.pitch_rad.abs())
            .max(out.roll_rad.abs())
            .max(out.twist_rad.abs());
        max_squash = max_squash.max(out.squash_m.abs());
    }
    check(max_angle == 0.0, format!("angle {max_angle}"))?;
    check(max_squash == 0.0, format!("squash {max_squash}"))?;
    check(loco.settled(), "not settled".into())?;
    Ok("0.000 deg, 0.000 m".into())
}

fn accel_and_brake() -> Result<String, String> {
    let mut loco = LocoWeight::default();
    let mut pos = Vec3::ZERO;
    let mut vel = Vec3::ZERO;
    let mut peak_accel_pitch = 0.0f32;
    let mut steady_pitch = 0.0f32;
    let mut min_brake_pitch = 0.0f32;
    let mut peak_stop_squash = 0.0f32;
    let dt = (FRAME_MS / 1000.0) as f32;

    for i in 0..260 {
        let t = i as f32 * dt;
        let target_v = if t < 0.1 {
            0.0
        } else if t < 1.3 {
            6.35
        } else {
            0.0
        };
        let accel = if target_v > vel.y { 14.0 } else { -16.0 };
        vel.y = if target_v > vel.y {
            (vel.y + accel * dt).min(target_v)
        } else {
            (vel.y + accel * dt).max(target_v)
        };
        pos += vel * dt;
        let out = loco.step(Sample {
            position: pos,
            velocity: vel,
            ..base_sample(i as f64 * FRAME_MS)
        });
        let pitch_deg = out.pitch_rad.to_degrees();
        if (0.1..0.7).contains(&t) {
            peak_accel_pitch = peak_accel_pitch.max(pitch_deg);
        }
        if (1.0..1.25).contains(&t) {
            steady_pitch = pitch_deg;
        }
        if (1.3..2.0).contains(&t) {
            min_brake_pitch = min_brake_pitch.min(pitch_deg);
            peak_stop_squash = peak_stop_squash.max(out.squash_m);
        }
    }
    let settled_pitch = loco.output().pitch_rad.to_degrees().abs();
    check(
        peak_accel_pitch > 5.0 && peak_accel_pitch <= 12.5,
        format!("accel pitch {peak_accel_pitch:.2} deg"),
    )?;
    check(
        steady_pitch > 3.0 && steady_pitch < 6.5,
        format!("steady sprint pitch {steady_pitch:.2} deg"),
    )?;
    check(
        (-8.0..-2.0).contains(&min_brake_pitch),
        format!("brake pitch {min_brake_pitch:.2} deg"),
    )?;
    check(
        peak_stop_squash > 0.008 && peak_stop_squash <= 0.045,
        format!("stop squash {peak_stop_squash:.4} m"),
    )?;
    check(
        settled_pitch < 0.05,
        format!("did not settle: {settled_pitch:.3} deg"),
    )?;
    Ok(format!(
        "accel +{peak_accel_pitch:.1} deg, sprint +{steady_pitch:.1} deg, brake {min_brake_pitch:.1} deg, stop drop {:.1} mm",
        peak_stop_squash * 1000.0
    ))
}

fn turn_bank_and_lag() -> Result<String, String> {
    let run_turn = |omega: f32| -> (f32, f32) {
        let mut loco = LocoWeight::default();
        let dt = (FRAME_MS / 1000.0) as f32;
        let mut yaw = FRAC_PI_2;
        let mut pos = Vec3::ZERO;
        let speed = 6.35f32;
        let mut peak_roll = 0.0f32;
        let mut peak_twist = 0.0f32;
        for i in 0..90 {
            let t = i as f32 * dt;
            if (0.2..=0.9).contains(&t) {
                yaw += omega * dt;
            }
            let vel = Vec3::new(yaw.cos() * speed, yaw.sin() * speed, 0.0);
            pos += vel * dt;
            let out = loco.step(Sample {
                position: pos,
                velocity: vel,
                facing_rad: yaw,
                ..base_sample(i as f64 * FRAME_MS)
            });
            if out.roll_rad.abs() > peak_roll.abs() {
                peak_roll = out.roll_rad;
            }
            if out.twist_rad.abs() > peak_twist.abs() {
                peak_twist = out.twist_rad;
            }
        }
        (peak_roll.to_degrees(), peak_twist.to_degrees())
    };

    // Left turn (+omega): banks left (negative roll), chest trails right (negative twist).
    let (left_roll, left_twist) = run_turn(2.0);
    // Right turn (-omega): banks right (positive roll), chest trails left (positive twist).
    let (right_roll, right_twist) = run_turn(-2.0);

    check(
        (-12.5..-5.0).contains(&left_roll),
        format!("left roll {left_roll:.2} deg"),
    )?;
    check(
        right_roll > 5.0 && right_roll <= 12.5,
        format!("right roll {right_roll:.2} deg"),
    )?;
    check(
        (left_roll + right_roll).abs() < 0.25,
        format!("asymmetric roll: {left_roll:.2} vs {right_roll:.2}"),
    )?;
    check(
        left_twist < -2.0 && right_twist > 2.0 && (left_twist + right_twist).abs() < 0.25,
        format!("twist L={left_twist:.2}, R={right_twist:.2}"),
    )?;
    Ok(format!(
        "L/R bank {left_roll:.1}/{right_roll:.1} deg, lag {left_twist:.1}/{right_twist:.1} deg"
    ))
}

fn landing_and_foot_lock() -> Result<String, String> {
    let mut world = World::new();
    let names = vec![
        "root",
        "pelvis_g",
        "torso_g",
        "torsoupr_g",
        "lthigh_g",
        "lshin_g",
        "lfoot_g",
        "rthigh_g",
        "rshin_g",
        "rfoot_g",
    ];
    let rest: Vec<(Option<usize>, Vec3, Quat)> = vec![
        (None, Vec3::ZERO, Quat::IDENTITY),
        (Some(0), Vec3::new(0.0, 0.0, 0.95), Quat::IDENTITY),
        (Some(1), Vec3::new(0.0, 0.0, 0.15), Quat::IDENTITY),
        (Some(2), Vec3::new(0.0, 0.0, 0.25), Quat::IDENTITY),
        (Some(1), Vec3::new(-0.1, 0.0, 0.0), Quat::IDENTITY),
        (Some(4), Vec3::new(0.0, 0.0, -0.43), Quat::IDENTITY),
        (Some(5), Vec3::new(0.0, 0.0, -0.42), Quat::IDENTITY),
        (Some(1), Vec3::new(0.1, 0.0, 0.0), Quat::IDENTITY),
        (Some(7), Vec3::new(0.0, 0.0, -0.43), Quat::IDENTITY),
        (Some(8), Vec3::new(0.0, 0.0, -0.42), Quat::IDENTITY),
    ];
    let nodes: Vec<Entity> = rest
        .iter()
        .map(|&(_, t, r)| {
            world
                .spawn(Transform::from_translation(t).with_rotation(r))
                .id()
        })
        .collect();
    let legs = Legs::of(|i| names.get(i).copied(), &rest).expect("synthetic legs");
    let mut feet = Feet::default();
    let mut loco = LocoWeight::default();
    let dt = (FRAME_MS / 1000.0) as f32;
    let mut z = 0.0f32;
    let mut vz = 0.0f32;
    let mut peak_squash = 0.0f32;
    let mut max_sole_err = 0.0f32;
    let mut landed_once = false;

    for i in 0..140 {
        let ms = i as f64 * FRAME_MS;
        let t = i as f32 * dt;
        let on_ground = if (0.16..0.76).contains(&t) {
            if !landed_once && (t - 0.16).abs() < dt * 0.6 {
                vz = 5.7;
            }
            vz -= 19.0 * dt;
            z = (z + vz * dt).max(0.0);
            z <= 0.0 && vz <= 0.0
        } else {
            if t >= 0.76 {
                landed_once = true;
            }
            z = 0.0;
            vz = 0.0;
            true
        };
        let out = loco.step(Sample {
            position: Vec3::new(0.0, 0.0, z),
            velocity: Vec3::new(0.0, 0.0, vz),
            on_ground,
            can_squash: on_ground,
            ..base_sample(ms)
        });
        check(
            out.squash_m >= 0.0 && out.squash_m <= MAX_SQUASH_M,
            format!("squash out of range: {}", out.squash_m),
        )?;
        peak_squash = peak_squash.max(out.squash_m);

        let drop = feet.lowered(ms);
        let root = Transform::from_translation(Vec3::new(0.0, 0.0, z - drop - out.squash_m));
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
        let mut transforms = state.get_mut(&mut world).expect("transforms");
        cast::at_rest((&nodes, &rest, &[]), &mut transforms);
        let mut floor = |_: Vec3, _: f32| {
            Some(Floor {
                z: 0.0,
                normal: Vec3::Z,
            })
        };
        feet.plant(
            &legs,
            &nodes,
            (root, 0.0),
            (
                if on_ground { 1.0 } else { 0.0 },
                0.25,
                0.0,
                loco.foot_adjust(Vec3::Y),
            ),
            &mut floor,
            ms,
            &mut transforms,
        );
        if on_ground && out.squash_m > 0.005 {
            for foot_idx in [6usize, 9] {
                let mut chain = vec![foot_idx];
                while let Some(p) = chain.last().and_then(|&at| rest[at].0) {
                    chain.push(p);
                }
                let world_foot = chain.iter().rev().fold(root, |acc, &at| {
                    acc.mul_transform(*transforms.get(nodes[at]).expect("node"))
                });
                let sole_z = world_foot.transform_point(Vec3::new(0.0, 0.0, -0.1)).z;
                max_sole_err = max_sole_err.max(sole_z.abs());
            }
        }
    }
    check(
        peak_squash > 0.04 && peak_squash < 0.095,
        format!("landing squash {peak_squash:.4} m"),
    )?;
    check(
        max_sole_err <= SOLE_TOL_M,
        format!("sole error {max_sole_err:.4} m > {SOLE_TOL_M} m"),
    )?;
    Ok(format!(
        "peak drop {:.1} mm, max sole error {:.2} mm",
        peak_squash * 1000.0,
        max_sole_err * 1000.0
    ))
}

fn head_stabilize_and_undo() -> Result<String, String> {
    let mut world = World::new();
    let rest: Vec<(Option<usize>, Vec3, Quat)> = vec![
        (None, Vec3::ZERO, Quat::IDENTITY),
        (Some(0), Vec3::new(0.0, 0.0, 1.0), Quat::IDENTITY), // torso_g
        (Some(1), Vec3::new(0.0, 0.0, 0.3), Quat::IDENTITY), // torsoupr_g
    ];
    let body_nodes: Vec<Entity> = rest
        .iter()
        .map(|&(_, t, r)| {
            world
                .spawn(Transform::from_translation(t).with_rotation(r))
                .id()
        })
        .collect();
    // Hung head node (not reset by `at_rest` on `body_nodes`).
    let head_node = world
        .spawn(Transform::from_translation(Vec3::new(0.0, 0.0, 0.25)))
        .id();
    let head_above = [body_nodes[0], body_nodes[1], body_nodes[2]];

    let mut loco = LocoWeight::default();
    let dt = (FRAME_MS / 1000.0) as f32;
    let mut yaw = FRAC_PI_2;
    let mut pos = Vec3::ZERO;
    let mut chest_tilt = 0.0f32;
    let mut head_tilt = 0.0f32;

    for i in 0..80 {
        let ms = i as f64 * FRAME_MS;
        yaw += 2.0 * dt;
        let vel = Vec3::new(yaw.cos() * 6.0, yaw.sin() * 6.0, 0.0);
        pos += vel * dt;
        loco.step(Sample {
            position: pos,
            velocity: vel,
            facing_rad: yaw,
            ..base_sample(ms)
        });
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
        let mut transforms = state.get_mut(&mut world).expect("transforms");
        loco.undo_head(&mut transforms);
        let pre_head = transforms.get(head_node).expect("head").rotation;
        check(
            pre_head.angle_between(Quat::IDENTITY) < 1e-5,
            format!("undo_head leaked rotation: {pre_head:?}"),
        )?;
        cast::at_rest((&body_nodes, &rest, &[]), &mut transforms);
        loco.apply_spine(
            (&body_nodes, &rest),
            [Some(1), Some(2)],
            Vec3::Y,
            Some((&head_above, head_node)),
            &mut transforms,
        );
        let chest_rot = transforms.get(body_nodes[0]).unwrap().rotation
            * transforms.get(body_nodes[1]).unwrap().rotation
            * transforms.get(body_nodes[2]).unwrap().rotation;
        let head_rot = chest_rot * transforms.get(head_node).unwrap().rotation;
        chest_tilt = chest_tilt.max((chest_rot * Vec3::Z).angle_between(Vec3::Z).to_degrees());
        head_tilt = head_tilt.max((head_rot * Vec3::Z).angle_between(Vec3::Z).to_degrees());
    }
    check(
        chest_tilt > 4.0 && head_tilt < chest_tilt * 0.45,
        format!("chest {chest_tilt:.2} deg vs head {head_tilt:.2} deg"),
    )?;
    Ok(format!(
        "chest tilt {chest_tilt:.1} deg -> stabilized head {head_tilt:.1} deg, undo exact"
    ))
}

fn teleport_and_pause() -> Result<String, String> {
    let mut loco = LocoWeight::default();
    let _ = loco.step(base_sample(0.0));
    let _ = loco.step(Sample {
        position: Vec3::new(0.0, 0.1, 0.0),
        velocity: Vec3::new(0.0, 6.0, 0.0),
        ..base_sample(16.0)
    });
    // Teleport 50 m in one frame: must reset to exact zero.
    let tele = loco.step(Sample {
        position: Vec3::new(50.0, 0.1, 0.0),
        velocity: Vec3::new(0.0, 6.0, 0.0),
        ..base_sample(32.0)
    });
    check(tele.is_zero(), format!("teleport spiked: {tele:?}"))?;
    // 2 s pause: must reset to exact zero.
    let paused = loco.step(Sample {
        position: Vec3::new(50.0, 0.2, 0.0),
        velocity: Vec3::new(0.0, 0.0, 0.0),
        ..base_sample(2032.0)
    });
    check(paused.is_zero(), format!("pause spiked: {paused:?}"))?;
    Ok("teleport & pause reset cleanly to 0".into())
}

fn combat_discipline() -> Result<String, String> {
    let measure = |armed: bool, raise_share: f32, saber_locked: bool, active: bool| -> f32 {
        let mut loco = LocoWeight::default();
        let dt = (FRAME_MS / 1000.0) as f32;
        let mut yaw = FRAC_PI_2;
        let mut pos = Vec3::ZERO;
        let mut peak = 0.0f32;
        for i in 0..80 {
            yaw += 2.0 * dt;
            let vel = Vec3::new(yaw.cos() * 6.0, yaw.sin() * 6.0, 0.0);
            pos += vel * dt;
            let out = loco.step(Sample {
                position: pos,
                velocity: vel,
                facing_rad: yaw,
                armed,
                raise_share,
                saber_locked,
                active,
                ..base_sample(i as f64 * FRAME_MS)
            });
            peak = peak.max(out.roll_rad.abs().to_degrees());
        }
        peak
    };

    let holstered = measure(false, 0.0, false, true);
    let aiming = measure(true, 1.0, false, true);
    let cutting = measure(true, 0.0, true, true);
    let cutscene = measure(false, 0.0, false, false);

    check(holstered > 4.0, format!("holstered {holstered:.2}"))?;
    check(
        aiming < holstered * 0.4,
        format!("aiming {aiming:.2} vs holstered {holstered:.2}"),
    )?;
    check(cutting < 0.05, format!("cutting leaked {cutting:.3}"))?;
    check(cutscene < 0.05, format!("cutscene leaked {cutscene:.3}"))?;
    Ok(format!(
        "holstered {holstered:.1} deg, ADS {aiming:.1} deg, saber-cut {cutting:.2} deg, cutscene {cutscene:.2} deg"
    ))
}

fn slope_posture() -> Result<String, String> {
    let slope_rad = 20.0f32.to_radians();
    let (s, c) = slope_rad.sin_cos();
    let run_slope = |normal: Vec3, speed: f32| -> (f32, f32) {
        let mut loco = LocoWeight::default();
        let dt = (FRAME_MS / 1000.0) as f32;
        let mut pos = Vec3::ZERO;
        for i in 0..90 {
            let vel = Vec3::new(0.0, speed, 0.0);
            pos += vel * dt;
            loco.step(Sample {
                position: pos,
                velocity: vel,
                floor_normal: Some(normal),
                ..base_sample(i as f64 * FRAME_MS)
            });
        }
        let out = loco.output();
        (out.pitch_rad.to_degrees(), out.roll_rad.to_degrees())
    };
    // Facing +Y: uphill ramp normal tilts toward -Y; downhill tilts toward +Y;
    // right-side-uphill normal tilts toward -X.
    let (up_move, _) = run_slope(Vec3::new(0.0, -s, c), 2.0);
    let (down_move, _) = run_slope(Vec3::new(0.0, s, c), 2.0);
    let (up_stand, _) = run_slope(Vec3::new(0.0, -s, c), 0.0);
    let (_, cross_roll) = run_slope(Vec3::new(-s, 0.0, c), 2.0);

    check(
        (5.5..=11.0).contains(&up_move),
        format!("uphill climb pitch {up_move:.2} deg"),
    )?;
    check(
        (-8.0..=-3.5).contains(&down_move),
        format!("downhill brace pitch {down_move:.2} deg"),
    )?;
    check(
        (1.5..=5.0).contains(&up_stand),
        format!("uphill stand pitch {up_stand:.2} deg"),
    )?;
    check(
        (2.0..=4.0).contains(&cross_roll),
        format!("cross-slope bank {cross_roll:.2} deg"),
    )?;
    Ok(format!(
        "20 deg ramp: uphill +{up_move:.1} deg (stand +{up_stand:.1}), downhill {down_move:.1} deg, cross +{cross_roll:.1} deg"
    ))
}

fn stride_warping() -> Result<String, String> {
    let mut loco = LocoWeight::default();
    let dt = (FRAME_MS / 1000.0) as f32;
    let mut pos = Vec3::ZERO;
    let mut slow_scale = 1.0f32;
    for i in 0..50 {
        let vel = Vec3::new(0.0, 1.5, 0.0);
        pos += vel * dt;
        let out = loco.step(Sample {
            position: pos,
            velocity: vel,
            stride_kind: StrideKind::Run,
            ..base_sample(i as f64 * FRAME_MS)
        });
        slow_scale = out.stride_scale;
    }
    let mut full_scale = 0.0f32;
    for i in 50..110 {
        let vel = Vec3::new(0.0, 5.4, 0.0);
        pos += vel * dt;
        let out = loco.step(Sample {
            position: pos,
            velocity: vel,
            stride_kind: StrideKind::Run,
            ..base_sample(i as f64 * FRAME_MS)
        });
        full_scale = out.stride_scale;
    }
    check(
        (0.34..=0.50).contains(&slow_scale),
        format!("slow start stride_scale {slow_scale:.3}"),
    )?;
    check(
        (full_scale - 1.0).abs() < 0.02,
        format!("full sprint stride_scale {full_scale:.3}"),
    )?;

    // Verify FootAdjust stride warping shortens fore-aft ankle spread cleanly in foot_plant.
    let mut world = World::new();
    let names = [
        "root", "pelvis_g", "lthigh_g", "lshin_g", "lfoot_g", "rthigh_g", "rshin_g", "rfoot_g",
    ];
    let rest: Vec<(Option<usize>, Vec3, Quat)> = vec![
        (None, Vec3::ZERO, Quat::IDENTITY),
        (Some(0), Vec3::new(0.0, 0.0, 0.95), Quat::IDENTITY),
        (Some(1), Vec3::new(-0.1, 0.0, 0.0), Quat::IDENTITY),
        (Some(2), Vec3::new(0.0, 0.0, -0.43), Quat::IDENTITY),
        (Some(3), Vec3::new(0.0, 0.0, -0.42), Quat::IDENTITY),
        (Some(1), Vec3::new(0.1, 0.0, 0.0), Quat::IDENTITY),
        (Some(5), Vec3::new(0.0, 0.0, -0.43), Quat::IDENTITY),
        (Some(6), Vec3::new(0.0, 0.0, -0.42), Quat::IDENTITY),
    ];
    let nodes: Vec<Entity> = rest
        .iter()
        .map(|&(_, t, r)| {
            world
                .spawn(Transform::from_translation(t).with_rotation(r))
                .id()
        })
        .collect();
    let legs = Legs::of(|i| names.get(i).copied(), &rest).expect("synthetic legs");
    let measure_spread = |world: &mut World, scale: f32| -> f32 {
        let mut feet = Feet::default();
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(world);
        let mut transforms = state.get_mut(world).expect("transforms");
        cast::at_rest((&nodes, &rest, &[]), &mut transforms);
        // Pose a mid-stride split: left leg forward (+25 deg), right leg back (-25 deg).
        transforms.get_mut(nodes[2]).unwrap().rotation = Quat::from_rotation_x(0.42);
        transforms.get_mut(nodes[5]).unwrap().rotation = Quat::from_rotation_x(-0.42);
        let mut floor = |_: Vec3, _: f32| {
            Some(Floor {
                z: 0.0,
                normal: Vec3::Z,
            })
        };
        feet.plant(
            &legs,
            &nodes,
            (Transform::IDENTITY, 0.0),
            (
                1.0,
                0.25,
                0.0,
                FootAdjust {
                    stride_scale: scale,
                    stride_dir: Vec3::Y,
                    ..FootAdjust::default()
                },
            ),
            &mut floor,
            16.0,
            &mut transforms,
        );
        let ankle_y = |foot_idx: usize| -> f32 {
            let mut chain = vec![foot_idx];
            while let Some(p) = chain.last().and_then(|&at| rest[at].0) {
                chain.push(p);
            }
            chain
                .iter()
                .rev()
                .fold(Transform::IDENTITY, |acc, &at| {
                    acc.mul_transform(*transforms.get(nodes[at]).unwrap())
                })
                .translation
                .y
        };
        (ankle_y(4) - ankle_y(7)).abs()
    };
    let full_spread = measure_spread(&mut world, 1.0);
    let warped_spread = measure_spread(&mut world, 0.45);
    check(
        warped_spread < full_spread * 0.60,
        format!("warped spread {warped_spread:.3} m vs full {full_spread:.3} m"),
    )?;
    Ok(format!(
        "slow={slow_scale:.2}, full={full_scale:.2}; ankle spread {full_spread:.2} m -> {warped_spread:.2} m"
    ))
}

fn turn_in_place_steps() -> Result<String, String> {
    let mut loco = LocoWeight::default();
    let dt = (FRAME_MS / 1000.0) as f32;
    let mut yaw = FRAC_PI_2;
    let mut left_peak = 0.0f32;
    let mut right_peak = 0.0f32;
    let mut both_airborne = false;
    let mut planted_yaw_seen = 0.0f32;

    // Rotate 180 deg left over 1.0 s while standing still, then hold still 1.2 s.
    for i in 0..145 {
        let t = i as f32 * dt;
        if (0.05..=1.05).contains(&t) {
            yaw += std::f32::consts::PI * dt;
        }
        let out = loco.step(Sample {
            facing_rad: yaw,
            ..base_sample(i as f64 * FRAME_MS)
        });
        let [l, r] = out.steps;
        left_peak = left_peak.max(l.lift_m);
        right_peak = right_peak.max(r.lift_m);
        if l.lift_m > 0.005 && r.lift_m > 0.005 {
            both_airborne = true;
        }
        if l.lift_m == 0.0 && r.lift_m == 0.0 {
            planted_yaw_seen = planted_yaw_seen.max(l.yaw_rad.abs().to_degrees());
        }
    }
    let settled = loco.output();
    check(!both_airborne, "both feet lifted simultaneously".into())?;
    check(
        planted_yaw_seen > 10.0 && planted_yaw_seen <= 34.5,
        format!("planted lock yaw {planted_yaw_seen:.2} deg"),
    )?;
    check(
        left_peak > 0.025 && right_peak > 0.025,
        format!(
            "step lifts L={:.1} mm, R={:.1} mm",
            left_peak * 1000.0,
            right_peak * 1000.0
        ),
    )?;
    check(
        settled.steps[0].lift_m < 0.001
            && settled.steps[1].lift_m < 0.001
            && settled.steps[0].yaw_rad.abs().to_degrees() < 0.5
            && settled.steps[1].yaw_rad.abs().to_degrees() < 0.5,
        format!("did not settle: {:?}", settled.steps),
    )?;

    // Verify starting to run mid-step fades lift cleanly to 0 without sticking.
    let mut pos = Vec3::ZERO;
    for i in 115..145 {
        let t = (i - 115) as f32 * dt;
        if t < 0.12 {
            yaw += 3.5 * dt;
            let _ = loco.step(Sample {
                facing_rad: yaw,
                ..base_sample(i as f64 * FRAME_MS)
            });
        } else {
            let vel = Vec3::new(yaw.cos() * 5.0, yaw.sin() * 5.0, 0.0);
            pos += vel * dt;
            let _ = loco.step(Sample {
                position: pos,
                velocity: vel,
                facing_rad: yaw,
                stride_kind: StrideKind::Run,
                ..base_sample(i as f64 * FRAME_MS)
            });
        }
    }
    let running = loco.output();
    check(
        running.steps[0].lift_m < 0.002 && running.steps[1].lift_m < 0.002,
        format!("running did not clear turn step: {:?}", running.steps),
    )?;
    Ok(format!(
        "planted lock {planted_yaw_seen:.1} deg, L/R lift {:.1}/{:.1} mm, alternates cleanly, settles to 0",
        left_peak * 1000.0,
        right_peak * 1000.0
    ))
}

fn frame_rate_invariance() -> Result<String, String> {
    let run = |fps: u32| -> (f32, f32) {
        let mut loco = LocoWeight::default();
        let dt = 1.0 / fps as f32;
        let steps = fps * 2;
        let mut pos = Vec3::ZERO;
        let mut vel = Vec3::ZERO;
        let mut peak_pitch = 0.0f32;
        let mut peak_squash = 0.0f32;
        for i in 0..steps {
            let t = i as f32 * dt;
            let on_ground = !(0.8..1.3).contains(&t);
            if on_ground {
                vel.z = 0.0;
                vel.y = if t < 0.8 {
                    (vel.y + 12.0 * dt).min(6.35)
                } else {
                    6.35
                };
            } else {
                vel.z = 5.0 - 20.0 * (t - 0.8);
            }
            pos += vel * dt;
            let out = loco.step(Sample {
                position: pos,
                velocity: vel,
                on_ground,
                can_squash: on_ground,
                ..base_sample(t as f64 * 1000.0)
            });
            peak_pitch = peak_pitch.max(out.pitch_rad.to_degrees());
            peak_squash = peak_squash.max(out.squash_m);
        }
        (peak_pitch, peak_squash)
    };
    let (p30, s30) = run(30);
    let (p60, s60) = run(60);
    let (p125, s125) = run(125);
    check(
        (p30 - p125).abs() < 1.2 && (p60 - p125).abs() < 0.6,
        format!("pitch drift 30/60/125: {p30:.2}/{p60:.2}/{p125:.2}"),
    )?;
    check(
        (s30 - s125).abs() < 0.012 && (s60 - s125).abs() < 0.006,
        format!("squash drift 30/60/125: {s30:.4}/{s60:.4}/{s125:.4}"),
    )?;
    Ok(format!(
        "pitch 30/60/125fps = {p30:.1}/{p60:.1}/{p125:.1} deg; drop = {:.1}/{:.1}/{:.1} mm",
        s30 * 1000.0,
        s60 * 1000.0,
        s125 * 1000.0
    ))
}

fn turn_root_invariance() -> Result<String, String> {
    let facing_rad = 0.73f32;
    let eval = |turn_root: bool| -> Vec3 {
        let mut world = World::new();
        let yaw = if turn_root { facing_rad } else { 0.0 };
        let root_rot = Quat::from_rotation_z(yaw - FRAC_PI_2);
        let to_model = root_rot.inverse();
        let pelvis_rot = if turn_root {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_z(facing_rad)
        };
        let rest: Vec<(Option<usize>, Vec3, Quat)> = vec![
            (None, Vec3::ZERO, Quat::IDENTITY),
            (Some(0), Vec3::new(0.0, 0.0, 0.95), pelvis_rot),
            (Some(1), Vec3::new(0.0, 0.0, 0.2), Quat::IDENTITY),
            (Some(2), Vec3::new(0.0, 0.0, 0.25), Quat::IDENTITY),
        ];
        let nodes: Vec<Entity> = rest
            .iter()
            .map(|&(_, t, r)| {
                world
                    .spawn(Transform::from_translation(t).with_rotation(r))
                    .id()
            })
            .collect();
        let mut loco = LocoWeight::default();
        let dt = (FRAME_MS / 1000.0) as f32;
        let mut yaw_t = facing_rad;
        let mut pos = Vec3::ZERO;
        for i in 0..40 {
            yaw_t += 1.5 * dt;
            let vel = Vec3::new(yaw_t.cos() * 6.0, yaw_t.sin() * 6.0, 0.0);
            pos += vel * dt;
            loco.step(Sample {
                position: pos,
                velocity: vel,
                facing_rad: yaw_t,
                ..base_sample(i as f64 * FRAME_MS)
            });
        }
        let fwd_model = to_model * Vec3::new(facing_rad.cos(), facing_rad.sin(), 0.0);
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
        let mut transforms = state.get_mut(&mut world).expect("transforms");
        loco.apply_spine(
            (&nodes, &rest),
            [Some(2), Some(3)],
            fwd_model,
            None,
            &mut transforms,
        );
        let world_rot = (0..4).fold(root_rot, |acc, i| {
            acc * transforms.get(nodes[i]).unwrap().rotation
        });
        world_rot * Vec3::Z
    };
    let up_root = eval(true);
    let up_pelvis = eval(false);
    let diff_deg = up_root.angle_between(up_pelvis).to_degrees();
    check(
        diff_deg < 0.05,
        format!("world up mismatch {diff_deg:.3} deg"),
    )?;
    Ok(format!("world chest up agrees within {diff_deg:.4} deg"))
}

fn cost() -> Result<String, String> {
    let mut bodies: Vec<LocoWeight> = (0..20).map(|_| LocoWeight::default()).collect();
    let sample = base_sample(0.0);
    for body in &mut bodies {
        let _ = body.step(sample);
    }
    let start = Instant::now();
    let frames = 200;
    for f in 1..=frames {
        let t = f as f32 * 0.016;
        let yaw = FRAC_PI_2 + (t * 2.0).sin();
        let s = Sample {
            position: Vec3::new(yaw.cos() * t * 6.0, yaw.sin() * t * 6.0, 0.0),
            velocity: Vec3::new(yaw.cos() * 6.0, yaw.sin() * 6.0, 0.0),
            facing_rad: yaw,
            ..base_sample(f as f64 * FRAME_MS)
        };
        for body in &mut bodies {
            let _ = body.step(s);
        }
    }
    let per_frame_ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    check(
        per_frame_ms < COST_MS,
        format!("20 bodies took {per_frame_ms:.4} ms > {COST_MS} ms"),
    )?;
    Ok(format!("20 bodies: {per_frame_ms:.4} ms/frame"))
}
