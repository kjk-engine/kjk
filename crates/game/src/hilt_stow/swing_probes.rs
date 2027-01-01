//! The checks of the swing (`swing::Swing`): a hilt on K1's slim body
//! (`pfbbm`) through a made-up run that starts, runs with the thigh
//! swinging and stops, and through an idle, at several frame rates.

use bevy::prelude::*;

use super::hang::{Around, CONTACT_MARGIN, Pose, rest_pose};
use super::skin::Surface;
use super::swing::{Moment, Swing};
use super::{HiltKind, HiltStowShape, HipRig, Tapered, closest_between_tapered};
use crate::probe_kit::{Checks, check, not_installed};
use crate::viewer;

/// The made-up run: the body speeds up to `RUN_SPEED` (metres a second)
/// over `SPEED_UP` seconds, runs until `STOP` seconds, stops over
/// `SLOW_DOWN` seconds and stands until `END`. While it runs, the pelvis
/// bobs up and down by `BOB` metres at `STRIDES` strides a second and the
/// thigh swings from `THIGH_BACK` degrees back to `THIGH_FORE` forward.
const RUN_SPEED: f32 = 5.0;
const SPEED_UP: f32 = 0.4;
const STOP: f32 = 2.0;
const SLOW_DOWN: f32 = 0.25;
const END: f32 = 5.0;
const BOB: f32 = 0.03;
const STRIDES: f32 = 1.3;
const THIGH_BACK: f32 = 25.0;
const THIGH_FORE: f32 = 50.0;

/// The idle: the pelvis rises and falls by `BREATH` metres every
/// `BREATH_SECONDS` as the body breathes, for `IDLE_END` seconds.
const BREATH: f32 = 0.005;
const BREATH_SECONDS: f32 = 4.0;
const IDLE_END: f32 = 4.0;

/// The frame rates the swing is stepped at.
const RATES: [f32; 4] = [30.0, 60.0, 144.0, 240.0];

/// The least swing (degrees) a run must give: the hilt is not glued.
const SWINGS_AT_LEAST: f32 = 3.0;

/// After the stop, the hilt's turn slows below `STILL` degrees a second
/// within `SETTLES_IN` seconds and stays below it, and its swing turns
/// back at most `TURNS_BACK_MOST` times while it turns faster than `STILL`.
const STILL: f32 = 0.5;
const SETTLES_IN: f32 = 1.5;
const TURNS_BACK_MOST: usize = 4;

/// At idle the hilt stays within this many degrees of its resting pose.
const IDLE_MOST: f32 = 1.0;

/// The frame rates end within this many degrees of one another.
const RATES_AGREE: f32 = 1.5;

/// A double-bladed hilt's upper end stays at most this far (metres) above
/// its belt loop.
const STAFF_ABOVE_MOST: f32 = 0.16;

/// A crossguard's side blades stay within this many degrees of fore and
/// aft.
const SIDE_BLADES_MOST: f32 = 15.0;

/// The checks' names, in the order `probes` runs them.
const NAMES: [&str; 9] = [
    "swings in a run, within its cone",
    "settles after a run and a put-away",
    "still at idle",
    "the same at every frame rate",
    "a staff on the right hip",
    "a crossguard's side blades fore and aft",
    "time a step takes",
    "still at tilted idle",
    "above-loop contact turns lower end toward body",
];

pub(super) fn probes() -> Checks {
    let Some(k1) = crate::k1_resolver() else {
        return (NAMES.iter())
            .map(|&name| (name, Ok(not_installed(vfs::Game::Kotor1))))
            .collect();
    };
    let setup = || -> Result<(HipRig, ModelRest, [HiltStowShape; 3]), String> {
        let ir = viewer::model(&k1, "pfbbm")?.ok_or("pfbbm: no model")?;
        let rig = HipRig::of(&ir).ok_or("pfbbm: no rig")?;
        let rest = crate::cast::rest_of(&ir);
        let local = |node: usize| {
            let (_, translation, rotation) = rest[node];
            Transform::from_translation(translation).with_rotation(rotation)
        };
        let legs = ModelRest {
            thigh: [local(rig.thighs[0]), local(rig.thighs[1])],
            shin: [local(rig.shins[0]), local(rig.shins[1])],
        };
        let shape = |name: &str| super::rest_probes::shape_of(&k1, name);
        let shapes = [
            shape("w_lghtsbr_001")?,
            shape("w_dblsbr_001")?,
            super::probes::crossguard_shape(),
        ];
        Ok((rig, legs, shapes))
    };
    let (rig, legs, [single, staff, cross]) = match setup() {
        Ok(found) => found,
        Err(error) => return vec![("swing on K1's body", Err(error))],
    };
    let body = Body {
        rig: &rig,
        legs: &legs,
    };
    let results = [
        swings_in_a_run(&body, &[single, staff]),
        settles(&body, &single),
        still_at_idle(&body, &single),
        rates_agree(&body, &single),
        staff_bounds(&body, &staff),
        crossguard_side(&body, &cross),
        step_time(&body, &single),
        still_at_tilted_idle(&k1, &[single, staff]),
        above_loop_contact(&staff),
    ];
    NAMES.into_iter().zip(results).collect()
}

/// The thighs and shins in the rest pose, in their parents' space.
struct ModelRest {
    thigh: [Transform; 2],
    shin: [Transform; 2],
}

struct Body<'a> {
    rig: &'a HipRig,
    legs: &'a ModelRest,
}

/// One frame of a made-up motion: the pelvis's place in the world and the
/// thigh's lift forward (degrees).
type Motion = fn(f32) -> (Vec3, f32);

/// The made-up run (see `RUN_SPEED`).
fn run(t: f32) -> (Vec3, f32) {
    // How far the body has gone along +Y.
    let gone = if t < SPEED_UP {
        RUN_SPEED * t * t / (2.0 * SPEED_UP)
    } else if t < STOP {
        RUN_SPEED * (SPEED_UP / 2.0 + (t - SPEED_UP))
    } else {
        let at_stop = RUN_SPEED * (SPEED_UP / 2.0 + (STOP - SPEED_UP));
        let s = (t - STOP).min(SLOW_DOWN);
        at_stop + RUN_SPEED * (s - s * s / (2.0 * SLOW_DOWN))
    };
    let running = t > 0.0 && t < STOP;
    let phase = (std::f32::consts::TAU * STRIDES * t).sin();
    let bob = if running { BOB * phase.abs() } else { 0.0 };
    let lift = if running {
        let middle = (THIGH_FORE - THIGH_BACK) / 2.0;
        middle + (THIGH_FORE + THIGH_BACK) / 2.0 * phase
    } else {
        0.0
    };
    (Vec3::new(0.0, gone, bob), lift)
}

/// The idle (see `BREATH`).
fn idle(t: f32) -> (Vec3, f32) {
    let rise = BREATH * (std::f32::consts::TAU * t / BREATH_SECONDS).sin();
    (Vec3::Z * rise, 0.0)
}

/// One frame of a swing: the time, the pose, the resting pose and how far
/// the hilt is from the body (`Pose::clearance`).
struct Frame {
    t: f32,
    pose: Pose,
    rest: Pose,
    clearance: f32,
}

/// `shape` on `side` of `body` through `motion` until `end` seconds at
/// `rate` frames a second, started at rest (settling, if `settle`).
fn swing(
    body: &Body,
    (shape, side): (&HiltStowShape, usize),
    (motion, end, rate): (Motion, f32, f32),
    settle: bool,
) -> Vec<Frame> {
    let frames = (end * rate).round() as usize;
    let mut swing: Option<Swing> = None;
    (0..=frames)
        .map(|frame| {
            let t = frame as f32 / rate;
            let (place, lift) = motion(t);
            let thigh = body.legs.thigh[side];
            let lifted = Transform {
                rotation: Quat::from_rotation_x(lift.to_radians()) * thigh.rotation,
                ..thigh
            };
            let around = crate::hilt_stow::around(
                body.rig,
                shape,
                side,
                (lifted, body.legs.shin[side]),
                Vec3::NEG_Z,
            );
            let rest = rest_pose(shape, body.rig, side, &around);
            let at = Moment {
                shape,
                rig: body.rig,
                side,
                around: &around,
                rest,
                pelvis: (place, Quat::IDENTITY),
                pelvis_ms: f64::from(t) * 1000.0,
                gravity: Vec3::NEG_Z,
                ms: f64::from(t) * 1000.0,
            };
            let pose = match &mut swing {
                Some(swing) => swing.step(&at),
                None => {
                    let fresh = Swing::new(&at, settle);
                    let pose = fresh.pose();
                    swing = Some(fresh);
                    pose
                }
            };
            Frame {
                t,
                pose,
                rest,
                clearance: pose.clearance(shape, &around.capsules),
            }
        })
        .collect()
}

/// How far (degrees) the hilt is from its resting pose.
fn off_rest(frame: &Frame) -> f32 {
    degrees_between(frame.pose.along, frame.rest.along)
}

/// The angle (degrees) between two ways of unit length, exact for small
/// angles too (`Vec3::angle_between`, by its cosine, cannot tell apart
/// angles below about 0.02 degrees).
fn degrees_between(a: Vec3, b: Vec3) -> f32 {
    a.cross(b).length().atan2(a.dot(b)).to_degrees()
}

/// How fast (degrees a second) the hilt turns between two frames.
fn turn_speed(was: &Frame, now: &Frame) -> f32 {
    degrees_between(was.pose.along, now.pose.along) / (now.t - was.t)
}

/// A single and a double-bladed hilt through the run at 60 frames a
/// second. Each swings away from its resting pose by at least
/// `SWINGS_AT_LEAST`, never past its cone's widest side (`CONE_AFT`
/// or, for the staff, `CONE_AFT_DOUBLE`), and keeps at least its own
/// radius from the body on every frame.
fn swings_in_a_run(body: &Body, shapes: &[HiltStowShape]) -> Result<String, String> {
    let (mut lines, mut wrong) = (Vec::new(), Vec::new());
    for shape in shapes {
        let frames = swing(body, (shape, 0), (run, STOP, 60.0), false);
        let most = frames.iter().map(off_rest).fold(0.0, f32::max);
        let nearest = frames
            .iter()
            .map(|f| f.clearance)
            .fold(f32::INFINITY, f32::min);
        let aft = if shape.kind == HiltKind::Double {
            45.0_f32
        } else {
            25.0
        };
        lines.push(format!(
            "{:?}: swings up to {most:.1}°, nearest {:.1} cm",
            shape.kind,
            nearest * 100.0
        ));
        // The cone's limits are each way's own: back and out together
        // reach farther than either.
        let cone = aft
            .to_radians()
            .tan()
            .hypot(25.0_f32.to_radians().tan())
            .atan()
            .to_degrees();
        if most < SWINGS_AT_LEAST || most > cone || nearest < -CONTACT_MARGIN {
            wrong.push(format!("{:?}", shape.kind));
        }
    }
    check(
        wrong.is_empty(),
        format!("wrong: {wrong:?}; {}", lines.join("; ")),
    )
}

/// After the run stops, and after the hilt is put on the belt at rest
/// (settling against the leg), its turn slows below `STILL` within
/// `SETTLES_IN` and stays below it. After the stop, its swing back and
/// forth turns back at most `TURNS_BACK_MOST` times.
fn settles(body: &Body, shape: &HiltStowShape) -> Result<String, String> {
    let stopped = STOP + SLOW_DOWN;
    let after_run = swing(body, (shape, 0), (run, END, 60.0), false);
    let put_away = swing(body, (shape, 0), (idle, IDLE_END, 60.0), true);
    let settled = |frames: &[Frame], from: f32| {
        (frames.windows(2))
            .filter(|pair| pair[1].t >= from + SETTLES_IN)
            .map(|pair| turn_speed(&pair[0], &pair[1]))
            .fold(0.0, f32::max)
    };
    // The swing's way forward or back, frame to frame, after the stop.
    let fore = |frame: &Frame| frame.pose.along.dot(Vec3::Y).asin().to_degrees();
    let ways: Vec<f32> = (after_run.windows(2))
        .filter(|pair| pair[0].t >= stopped)
        .map(|pair| (fore(&pair[1]) - fore(&pair[0])) / (pair[1].t - pair[0].t))
        .filter(|speed| speed.abs() >= STILL)
        .collect();
    let turns_back = ways
        .windows(2)
        .filter(|pair| pair[0] * pair[1] < 0.0)
        .count();
    let (run_late, put_late) = (settled(&after_run, stopped), settled(&put_away, 0.0));
    let kicked = put_away.iter().map(off_rest).fold(0.0, f32::max);
    check(
        run_late < STILL && put_late < STILL && turns_back <= TURNS_BACK_MOST,
        format!(
            "after the run: at most {run_late:.2}°/s from {SETTLES_IN} s after the stop, turned back {turns_back} times; put away: swung {kicked:.1}°, at most {put_late:.2}°/s after {SETTLES_IN} s"
        ),
    )
}

/// Through the idle at 60 frames a second the hilt stays within
/// `IDLE_MOST` of its resting pose.
fn still_at_idle(body: &Body, shape: &HiltStowShape) -> Result<String, String> {
    let frames = swing(body, (shape, 0), (idle, IDLE_END, 60.0), false);
    let most = frames.iter().map(off_rest).fold(0.0, f32::max);
    check(most <= IDLE_MOST, format!("at most {most:.2}° from rest"))
}

/// The run stepped at each of `RATES` ends with the hilt within
/// `RATES_AGREE` of where it ends at 60 frames a second, and each frame is
/// stepped at least once (`Swing::step`).
fn rates_agree(body: &Body, shape: &HiltStowShape) -> Result<String, String> {
    let ends: Vec<(f32, Vec3, f32)> = RATES
        .iter()
        .map(|&rate| {
            let frames = swing(body, (shape, 0), (run, END, rate), false);
            let most = frames.iter().map(off_rest).fold(0.0, f32::max);
            let last = frames.last().map_or(Vec3::NEG_Z, |f| f.pose.along);
            (rate, last, most)
        })
        .collect();
    let base = ends
        .iter()
        .find(|(rate, ..)| *rate == 60.0)
        .map_or(Vec3::NEG_Z, |e| e.1);
    let apart: Vec<String> = (ends.iter())
        .map(|(rate, last, most)| {
            format!(
                "{rate} fps ends {:.2}° from 60 fps's, swung up to {most:.1}°",
                degrees_between(*last, base)
            )
        })
        .collect();
    let agree = ends
        .iter()
        .all(|(_, last, _)| degrees_between(*last, base) <= RATES_AGREE);
    check(agree, apart.join("; "))
}

/// A double-bladed hilt through the run: its upper end stays at most
/// `STAFF_ABOVE_MOST` above its belt loop.
fn staff_bounds(body: &Body, shape: &HiltStowShape) -> Result<String, String> {
    let belt = super::fit::of(body.rig, shape, 0).belt;
    let frames = swing(body, (shape, 0), (run, END, 60.0), false);
    let highest = (frames.iter())
        .map(|frame| frame.pose.ends(shape).0.z - belt.z)
        .fold(f32::NEG_INFINITY, f32::max);
    let nearest = frames
        .iter()
        .map(|f| f.clearance)
        .fold(f32::INFINITY, f32::min);
    check(
        highest <= STAFF_ABOVE_MOST && nearest >= -CONTACT_MARGIN,
        format!(
            "upper end at most {:.1} cm above the loop, nearest {:.1} cm to the hips, thigh and shin",
            highest * 100.0,
            nearest * 100.0
        ),
    )
}

/// A crossguard hilt through the run: its side blades (along the
/// model's X, `probes::crossguard_shape`) stay within `SIDE_BLADES_MOST`
/// of the plane square to the body's side, that is fore and aft along the
/// thigh.
fn crossguard_side(body: &Body, shape: &HiltStowShape) -> Result<String, String> {
    let frames = swing(body, (shape, 0), (run, END, 60.0), false);
    let worst = (frames.iter())
        .map(|frame| {
            let placed = super::placed(&frame.pose, shape, body.rig);
            let side = (body.rig.turn.inverse() * placed.rotation) * Vec3::X;
            side.dot(Vec3::X).abs().asin().to_degrees()
        })
        .fold(0.0, f32::max);
    check(
        worst <= SIDE_BLADES_MOST,
        format!("side blades at most {worst:.1}° off fore and aft"),
    )
}

/// The mean time one frame's step of the swing takes, at 60 frames a
/// second through the run, with the resting pose worked out too. It is
/// shown, not checked.
fn step_time(body: &Body, shape: &HiltStowShape) -> Result<String, String> {
    let started = std::time::Instant::now();
    let frames = swing(body, (shape, 0), (run, END, 60.0), false);
    let each = started.elapsed().as_nanos() / frames.len().max(1) as u128;
    Ok(format!(
        "{each} ns a frame for one hilt (the resting pose and up to 4 steps), {} frames",
        frames.len()
    ))
}

/// On K1's `pfbem` and `pfbam`, holding `s_female03` `pause1`'s lateral
/// pelvis roll (-13.5°) for 5 seconds at each frame rate leaves both a
/// single hilt and a double-bladed hilt settled within 1° of rest and
/// turning less than 0.05° per frame after the first second.
fn still_at_tilted_idle(
    k1: &vfs::resolver::Resolver,
    shapes: &[HiltStowShape],
) -> Result<String, String> {
    const BODIES: [&str; 2] = ["pfbem", "pfbam"];
    const PAUSE1_ROLL: f32 = -13.5;
    const HOLD_SECONDS: f32 = 5.0;
    const SETTLE_AFTER: f32 = 1.0;
    const FRAME_TURN_MOST: f32 = 0.05;

    let pelvis_rot = Quat::from_rotation_y(PAUSE1_ROLL.to_radians());
    let gravity = pelvis_rot.inverse() * Vec3::NEG_Z;
    let mut wrong = Vec::new();
    let mut worst_end = 0.0_f32;
    let mut worst_step = 0.0_f32;

    for body_name in BODIES {
        let ir = viewer::model(k1, body_name)?.ok_or(format!("{body_name}: no model"))?;
        let rig = HipRig::of(&ir).ok_or(format!("{body_name}: no rig"))?;
        let rest = crate::cast::rest_of(&ir);
        let local = |node: usize| {
            let (_, translation, rotation) = rest[node];
            Transform::from_translation(translation).with_rotation(rotation)
        };
        let thigh = local(rig.thighs[0]);
        let shin = local(rig.shins[0]);
        for shape in shapes {
            let around = crate::hilt_stow::around(&rig, shape, 0, (thigh, shin), gravity);
            let rest_pose = rest_pose(shape, &rig, 0, &around);
            for &rate in &RATES {
                let count = (HOLD_SECONDS * rate).round() as usize;
                let mut swing: Option<Swing> = None;
                let mut frames = Vec::with_capacity(count + 1);
                for frame in 0..=count {
                    let t = frame as f32 / rate;
                    let at = Moment {
                        shape,
                        rig: &rig,
                        side: 0,
                        around: &around,
                        rest: rest_pose,
                        pelvis: (Vec3::ZERO, pelvis_rot),
                        pelvis_ms: f64::from(t) * 1000.0,
                        gravity,
                        ms: f64::from(t) * 1000.0,
                    };
                    let pose = match &mut swing {
                        Some(swing) => swing.step(&at),
                        None => {
                            let fresh = Swing::new(&at, false);
                            let pose = fresh.pose();
                            swing = Some(fresh);
                            pose
                        }
                    };
                    frames.push((t, pose));
                }
                let end_off = frames.last().map_or(0.0, |(_, pose)| {
                    degrees_between(pose.along, rest_pose.along)
                });
                let late_step = frames
                    .windows(2)
                    .filter(|pair| pair[1].0 >= SETTLE_AFTER)
                    .map(|pair| degrees_between(pair[0].1.along, pair[1].1.along))
                    .fold(0.0, f32::max);
                worst_end = worst_end.max(end_off);
                worst_step = worst_step.max(late_step);
                if end_off > IDLE_MOST || late_step >= FRAME_TURN_MOST {
                    wrong.push(format!(
                        "{body_name} {:?} {rate}fps: end {end_off:.2}°, step {late_step:.3}°",
                        shape.kind
                    ));
                }
            }
        }
    }
    check(
        wrong.is_empty(),
        format!(
            "wrong: {wrong:?}; worst end {worst_end:.2}°, worst late step {worst_step:.4}°/frame"
        ),
    )
}

/// A made-up capsule against the upper end of a double-bladed hilt (on the
/// body's `-X` side) turns the hilt's lower end inward toward the capsule's
/// side while lifting the upper end out of the capsule.
fn above_loop_contact(staff: &HiltStowShape) -> Result<String, String> {
    let dummy_capsule = Tapered {
        ends: [Vec3::ZERO, Vec3::NEG_Z * 0.4],
        radii: [0.05, 0.05],
    };
    let rig = HipRig {
        pelvis: 0,
        thighs: [1, 2],
        shins: [3, 4],
        turn: Quat::IDENTITY,
        out: [1.0, -1.0],
        belt: [Vec3::new(0.18, 0.0, 0.0), Vec3::new(-0.18, 0.0, 0.0)],
        hips: dummy_capsule,
        thigh: [dummy_capsule, dummy_capsule],
        shin: [dummy_capsule, dummy_capsule],
        rest_legs: [
            [dummy_capsule, dummy_capsule],
            [dummy_capsule, dummy_capsule],
        ],
        cloth: Surface::default(),
        arms: Surface::default(),
    };
    let rest = Pose {
        top: Vec3::new(0.18, 0.0, 0.0),
        along: Vec3::NEG_Z,
        out: Vec3::X,
    };
    // Capsule on the -X (body) side overlapping the staff's upper end by 4 mm
    // (clearable within CONE_IN = 4°).
    let cap_radius = 0.03;
    let overlap = 0.004;
    let upper_capsule = Tapered {
        ends: [
            Vec3::new(rest.top.x - staff.radius - cap_radius + overlap, 0.0, 0.12),
            Vec3::new(rest.top.x - staff.radius - cap_radius + overlap, 0.0, 0.20),
        ],
        radii: [cap_radius, cap_radius],
    };
    let around = Around {
        fit: super::fit::of(&rig, staff, 0),
        capsules: vec![upper_capsule],
        down: Vec3::NEG_Z,
    };
    let upper_dist = |pose: &Pose| {
        let (from, _) = pose.ends(staff);
        let to = pose.top - pose.along * super::hang::LEVER_LEAST;
        closest_between_tapered(from, to, &upper_capsule).distance
    };
    let before_dist = upper_dist(&rest);
    let mut swing: Option<Swing> = None;
    let mut pose = rest;
    for frame in 0..=60 {
        let t = frame as f32 / 60.0;
        let at = Moment {
            shape: staff,
            rig: &rig,
            side: 0,
            around: &around,
            rest,
            pelvis: (Vec3::ZERO, Quat::IDENTITY),
            pelvis_ms: f64::from(t) * 1000.0,
            gravity: Vec3::NEG_Z,
            ms: f64::from(t) * 1000.0,
        };
        pose = match &mut swing {
            Some(swing) => swing.step(&at),
            None => {
                let fresh = Swing::new(&at, false);
                let pose = fresh.pose();
                swing = Some(fresh);
                pose
            }
        };
    }
    let after_dist = upper_dist(&pose);
    let lower_turned_in = pose.along.x < rest.along.x - 0.01;
    let upper_cleared = after_dist > before_dist && after_dist >= staff.radius;
    check(
        lower_turned_in && upper_cleared,
        format!(
            "along.x {:.3} -> {:.3}, upper dist {:.2} cm -> {:.2} cm (radius {:.2} cm)",
            rest.along.x,
            pose.along.x,
            before_dist * 100.0,
            after_dist * 100.0,
            staff.radius * 100.0,
        ),
    )
}
