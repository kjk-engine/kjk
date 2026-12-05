//! The probes of `aim_assist` (`kjk sim probes`, group "aim assist").

use super::*;
use sim::probe::check;

pub(super) fn checks() -> sim::probe::Checks {
    vec![
        ("tuning defaults", tuning_defaults()),
        ("tuning limits", tuning_limits()),
        ("hands off", hands_off()),
        ("friction on target", friction_on_target()),
        ("push away", push_away()),
        ("same at any frame rate", frame_rate()),
        ("tracking follows drift", tracking()),
        ("snap decays", snap_decays()),
    ]
}

/// An enemy `to` away from the reticle (degrees), standing still, with a
/// friction zone of `sticky` degrees.
fn locked(to: Vec2, sticky: f32) -> AimLock {
    AimLock {
        lock: Some(Lock {
            index: 1,
            to,
            drift: Vec2::ZERO,
            sticky,
            point: Vec3::ZERO,
            eye: Vec3::ZERO,
            distance: 5.0,
        }),
        snap_left: 0.0,
        range: 10.0,
        camera: None,
    }
}

/// With no settings, aim assist is on, helps up to 10 metres from the hip
/// and 30 metres down the sights, and draws nothing.
fn tuning_defaults() -> Result<String, String> {
    let tune = AimAssistTune::default();
    check(
        tune.on
            && tune.max_range_hip == 10.0
            && tune.max_range_ads == 30.0
            && !tune.debug
            && tune.inner_cone <= tune.outer_cone,
        format!("{tune:?}"),
    )
}

/// Settings out of bounds are held within them, words that are not numbers
/// give the defaults, and "false" turns aim assist off.
fn tuning_limits() -> Result<String, String> {
    let values = [
        (ON, "false"),
        (FRICTION, "5"),
        (MAGNETISM, "-1"),
        (HIP_RANGE, "far"),
        (INNER_CONE, "12"),
        (OUTER_CONE, "4"),
    ];
    let tune = AimAssistTune::read(|key| {
        values
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| *value)
    });
    check(
        !tune.on
            && tune.friction == 1.0
            && tune.magnetism == 0.0
            && tune.max_range_hip == 10.0
            && tune.outer_cone >= tune.inner_cone,
        format!("{tune:?}"),
    )
}

/// With both sticks at rest, the view does not move, even with an enemy
/// just off the reticle and the snap under way.
fn hands_off() -> Result<String, String> {
    let tune = AimAssistTune::default();
    let mut aim = locked(Vec2::new(2.0, 1.0), 4.0);
    aim.snap_left = tune.snap_seconds;
    if let Some(lock) = aim.lock.as_mut() {
        lock.drift = Vec2::new(0.5, 0.0);
    }
    let turn = assist(Vec2::ZERO, 0.0, false, &aim, &tune, 1.0 / 60.0);
    check(turn == Vec2::ZERO, format!("turned {turn:?}"))
}

/// With the reticle on the enemy, the stick's turn is the friction's share
/// of itself. At the edge of the friction zone it is whole.
fn friction_on_target() -> Result<String, String> {
    let tune = AimAssistTune {
        magnetism: 0.0,
        ..AimAssistTune::default()
    };
    let stick = Vec2::new(1.0, 0.0);
    let on = assist(
        stick,
        0.3,
        false,
        &locked(Vec2::ZERO, 4.0),
        &tune,
        1.0 / 60.0,
    );
    let edge = assist(
        stick,
        0.3,
        false,
        &locked(Vec2::new(-4.0, 0.0), 4.0),
        &tune,
        1.0 / 60.0,
    );
    check(
        (on.x - tune.friction).abs() < 1e-5 && (edge.x - 1.0).abs() < 1e-5,
        format!("on the enemy {on:?}, at the edge {edge:?}"),
    )
}

/// A hard push away from the enemy turns the view exactly as the stick
/// says, with no friction, magnetism or snap.
fn push_away() -> Result<String, String> {
    let tune = AimAssistTune::default();
    let mut aim = locked(Vec2::new(2.0, 0.0), 4.0);
    aim.snap_left = tune.snap_seconds;
    let stick = Vec2::new(-3.0, 0.0);
    let turn = assist(stick, 0.9, false, &aim, &tune, 1.0 / 60.0);
    check(turn == stick, format!("turned {turn:?}"))
}

/// How far from the reticle an enemy 8 degrees away still is after one
/// second of magnetism at `fps` frames a second, with the player moving.
fn left_after_a_second(fps: u32) -> f32 {
    let tune = AimAssistTune::default();
    let dt = 1.0 / fps as f32;
    let mut to = Vec2::new(8.0, 0.0);
    for _ in 0..fps {
        let turn = assist(Vec2::ZERO, 0.0, true, &locked(to, 1.0), &tune, dt);
        to -= turn;
    }
    to.length()
}

/// Magnetism closes the same share of the gap in a second at 30, 60 and
/// 144 frames a second.
fn frame_rate() -> Result<String, String> {
    let left: Vec<f32> = [30, 60, 144].into_iter().map(left_after_a_second).collect();
    let most = left.iter().copied().fold(f32::MIN, f32::max);
    let least = left.iter().copied().fold(f32::MAX, f32::min);
    check(
        most - least < 0.01 && most < 8.0,
        format!("degrees left after a second: {left:?}"),
    )
}

/// An enemy moving across the view is followed by the magnetism's share of
/// its motion.
fn tracking() -> Result<String, String> {
    let tune = AimAssistTune::default();
    let mut aim = locked(Vec2::ZERO, 4.0);
    if let Some(lock) = aim.lock.as_mut() {
        lock.drift = Vec2::new(1.0, 0.0);
    }
    let turn = assist(Vec2::ZERO, 0.0, true, &aim, &tune, 1.0 / 60.0);
    check(
        (turn.x - tune.magnetism).abs() < 1e-5,
        format!("turned {turn:?}"),
    )
}

/// The snap draws the view only while it has time left.
fn snap_decays() -> Result<String, String> {
    let tune = AimAssistTune {
        magnetism: 0.0,
        ..AimAssistTune::default()
    };
    let mut aim = locked(Vec2::new(2.0, 0.0), 1.0);
    aim.snap_left = tune.snap_seconds;
    let during = assist(Vec2::ZERO, 0.0, true, &aim, &tune, 1.0 / 60.0);
    aim.snap_left = 0.0;
    let after = assist(Vec2::ZERO, 0.0, true, &aim, &tune, 1.0 / 60.0);
    check(
        during.x > 0.0 && after == Vec2::ZERO,
        format!("during {during:?}, after {after:?}"),
    )
}
