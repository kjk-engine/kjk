//! The probes of `aim_assist` (`kjk sim probes`, group "aim assist").

use super::*;
use sim::probe::check;

pub(super) fn checks() -> sim::probe::Checks {
    vec![
        ("tuning defaults", tuning_defaults()),
        ("tuning limits", tuning_limits()),
        ("hands off", hands_off()),
        ("friction on target", friction_on_target()),
        ("weaker from the hip", weaker_from_hip()),
        ("push away", push_away()),
        ("same at any frame rate", frame_rate()),
        ("tracking follows drift", tracking()),
        ("hip eases in", hip_eases_in()),
        ("snap decays", snap_decays()),
        ("snap range", snap_range()),
        ("snap with a lagging camera", snap_lagging_camera()),
        ("turn across the yaw seam", yaw_seam()),
        ("snap same at any frame rate", snap_frame_rate()),
        ("presets round trip", presets_round_trip()),
        ("applies to", applies_to()),
        ("force level", force_level()),
    ]
}

/// An enemy `to` away from the reticle (degrees), standing still, with a
/// friction zone of `sticky` degrees.
fn locked(to: Vec2, sticky: f32) -> AimLock {
    AimLock {
        lock: Some(Lock {
            index: 1,
            to,
            want: Vec2::ZERO,
            drift: Vec2::ZERO,
            chest: Vec3::ZERO,
            sticky,
            point: Vec3::ZERO,
            eye: Vec3::ZERO,
            distance: 5.0,
        }),
        snap_left: 0.0,
        engaged: 1.0,
        range: 10.0,
        camera: None,
        raised: true,
    }
}

/// With no settings, aim assist is on, helps up to 10 metres from the hip
/// and 50 metres down the sights, and draws nothing.
fn tuning_defaults() -> Result<String, String> {
    let tune = AimAssistTune::default();
    check(
        tune.on
            && tune.max_range_hip == 10.0
            && tune.max_range_ads == 50.0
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
            && tune.max_range_hip == AimAssistTune::default().max_range_hip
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

/// The look starting at `look` (pitch, yaw) and turned by aim assist alone
/// for `seconds` at `fps` frames a second, the player moving, with an enemy
/// whose point is at the look `want` and the sights' snap starting. With
/// `stale`, the turn left is measured once, as a camera that never caught
/// up would measure it, and never again. Returns the look at the end, and
/// the furthest the look went past the enemy across (degrees).
fn snapped(look: Vec2, want: Vec2, fps: u32, seconds: f32, stale: bool) -> (Vec2, f32) {
    let tune = AimAssistTune {
        magnetism: 0.0,
        ..AimAssistTune::default()
    };
    let dt = 1.0 / fps as f32;
    let mut aim = locked(Vec2::ZERO, 1.0);
    if let Some(lock) = aim.lock.as_mut() {
        lock.want = want;
    }
    aim.snap_left = tune.snap_seconds;
    let first = aim.seen_from(look.x, look.y);
    let mut look = look;
    let mut past = 0.0f32;
    let frames = (seconds * fps as f32).round() as u32;
    for _ in 0..frames {
        let now = if stale {
            first
        } else {
            aim.seen_from(look.x, look.y)
        };
        let turn = assist(Vec2::ZERO, 0.0, true, &now, &tune, dt);
        // As `sim_host::Look::turn` turns a look.
        look.y -= turn.x;
        look.x += turn.y;
        past = past.max(want.y - look.y);
        aim.snap_left = (aim.snap_left - dt).max(0.0);
    }
    (look, past)
}

/// The sights' snap onto an enemy 2 degrees to the right closes the gap
/// without going past the enemy when the turn left is measured from play's
/// own look. Measured from a camera that lags behind the look, as it did
/// before, it goes past.
fn snap_lagging_camera() -> Result<String, String> {
    let want = Vec2::new(0.0, -2.0);
    let (look, past) = snapped(Vec2::ZERO, want, 60, 0.3, false);
    let (stale_look, stale_past) = snapped(Vec2::ZERO, want, 60, 0.3, true);
    check(
        past <= 1e-4 && look.y < 0.0 && stale_past > 0.0,
        format!(
            "from the look: ended at yaw {:.3}, went past by {past:.4}; from a lagging camera: ended at {:.3}, went past by {stale_past:.3}",
            look.y, stale_look.y
        ),
    )
}

/// An enemy just across the seam where the yaw wraps (the look at 179
/// degrees, the enemy at -179) is 2 degrees to the left, not 358 degrees
/// to the right.
fn yaw_seam() -> Result<String, String> {
    let mut aim = locked(Vec2::ZERO, 1.0);
    if let Some(lock) = aim.lock.as_mut() {
        lock.want = Vec2::new(0.0, -179.0);
    }
    let to = aim
        .seen_from(0.0, 179.0)
        .lock
        .map_or(Vec2::NAN, |lock| lock.to);
    check((to.x + 2.0).abs() < 1e-3, format!("turn left {to:?}"))
}

/// The sights' snap ends at the same look at 30, 60 and 144 frames a
/// second, to within a tenth of a degree.
fn snap_frame_rate() -> Result<String, String> {
    let want = Vec2::new(0.0, -2.0);
    let ends: Vec<f32> = [30, 60, 144]
        .into_iter()
        .map(|fps| snapped(Vec2::ZERO, want, fps, 0.3, false).0.y)
        .collect();
    let most = ends.iter().copied().fold(f32::MIN, f32::max);
    let least = ends.iter().copied().fold(f32::MAX, f32::min);
    check(most - least < 0.1, format!("yaw at the end: {ends:?}"))
}

/// From the hip, friction and magnetism are `HIP_STRENGTH` of their strength
/// down the sights: the stick on the enemy turns at 0.7 of its speed, not
/// 0.5, and a still stick's pull toward the enemy is smaller.
fn weaker_from_hip() -> Result<String, String> {
    let stick = Vec2::new(1.0, 0.0);
    let no_pull = AimAssistTune {
        magnetism: 0.0,
        ..AimAssistTune::default()
    };
    let raised = locked(Vec2::ZERO, 4.0);
    let hip = AimLock {
        raised: false,
        ..raised
    };
    let friction_ads = assist(stick, 0.3, false, &raised, &no_pull, 1.0 / 60.0);
    let friction_hip = assist(stick, 0.3, false, &hip, &no_pull, 1.0 / 60.0);
    let off = locked(Vec2::new(-5.0, 0.0), 0.0);
    let off_hip = AimLock {
        raised: false,
        ..off
    };
    let tune = AimAssistTune::default();
    let pull_ads = assist(Vec2::ZERO, 0.0, true, &off, &tune, 1.0 / 60.0);
    let pull_hip = assist(Vec2::ZERO, 0.0, true, &off_hip, &tune, 1.0 / 60.0);
    let wanted = 1.0 - (1.0 - tune.friction) * HIP_STRENGTH;
    check(
        (friction_ads.x - tune.friction).abs() < 1e-4
            && (friction_hip.x - wanted).abs() < 1e-4
            && pull_hip.x < 0.0
            && pull_hip.x.abs() < pull_ads.x.abs(),
        format!(
            "friction: sights {friction_ads}, hip {friction_hip} (wanted {wanted}); pull: sights {pull_ads}, hip {pull_hip}"
        ),
    )
}

/// From the hip, help on an enemy just found starts at nothing: the stick
/// turns as pushed and nothing pulls. Half come in, it slows the stick
/// less than fully come in. Down the sights it is whole at once.
fn hip_eases_in() -> Result<String, String> {
    let stick = Vec2::new(1.0, 0.0);
    let tune = AimAssistTune::default();
    let hip = |engaged: f32| AimLock {
        raised: false,
        engaged,
        ..locked(Vec2::new(0.5, 0.0), 4.0)
    };
    let turn = |aim: &AimLock| assist(stick, 0.3, true, aim, &tune, 1.0 / 60.0);
    let (none, half, whole) = (turn(&hip(0.0)), turn(&hip(0.5)), turn(&hip(1.0)));
    let sights = turn(&AimLock {
        engaged: 0.0,
        ..locked(Vec2::new(0.5, 0.0), 4.0)
    });
    check(
        none == stick && whole.x < half.x && half.x < none.x && sights.x < whole.x,
        format!("none {none}, half {half}, whole {whole}, sights {sights}"),
    )
}

/// Each preset's values read back as that preset; one value moved reads as
/// Custom; Custom and an unknown name set nothing; an unset tuning reads as
/// Default; Just Sensitivity keeps the friction and has no magnetism or
/// snap; High helps more than Default and Low less.
fn presets_round_trip() -> Result<String, String> {
    let read = |values: &[(&'static str, &'static str)]| {
        let values = values.to_vec();
        preset_named(move |key| {
            values
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| *value)
        })
    };
    let names = ["default", "high", "low", "sensitivity"];
    let round: Vec<_> = names
        .iter()
        .map(|name| read(&preset_values(name).map_or_else(Vec::new, |values| values.to_vec())))
        .collect();
    let mut moved = preset_values("default").map_or_else(Vec::new, |values| values.to_vec());
    if let Some(friction) = moved.iter_mut().find(|(key, _)| *key == FRICTION) {
        friction.1 = "0.6";
    }
    let tune = |name: &str| {
        let values = preset_values(name).map_or_else(Vec::new, |values| values.to_vec());
        AimAssistTune::read(|key| {
            values
                .iter()
                .find(|(set, _)| *set == key)
                .map(|(_, value)| *value)
        })
    };
    let (default, high, low, just) = (
        tune("default"),
        tune("high"),
        tune("low"),
        tune("sensitivity"),
    );
    check(
        round == names
            && read(&moved) == "custom"
            && preset_values("custom").is_none()
            && preset_values("nonsense").is_none()
            && preset_named(|_| None) == "default"
            && just.friction == default.friction
            && just.magnetism == 0.0
            && just.snap_seconds == 0.0
            && high.friction < default.friction
            && high.magnetism > default.magnetism
            && high.outer_cone > default.outer_cone
            && low.friction > default.friction
            && low.magnetism < default.magnetism
            && low.max_range_hip < default.max_range_hip
            && in_preset(FRICTION)
            && !in_preset(HEAD_BIAS),
        format!(
            "round trip {round:?}, moved {}, high {high:?}, low {low:?}, just {just:?}",
            read(&moved)
        ),
    )
}

/// "Aim assist applies to" (`APPLIES`) in each of its seven settings. Each
/// helps what it names: a blaster, a held Force power (whatever is in hand)
/// and a melee weapon drawn for a fight, in any mix. Unset, it is Blaster +
/// Force + Melee. Nothing in hand is never helped, and choosing it does not move the
/// preset off Default.
fn applies_to() -> Result<String, String> {
    let with =
        |applies: &'static str| AimAssistTune::read(move |key| (key == APPLIES).then_some(applies));
    // Each tuning's help for: a blaster, a Force power with a blaster drawn,
    // a Force power with nothing, a melee weapon, nothing.
    let cases = |tune: AimAssistTune| {
        [
            tune.helps(false, (true, false)),
            tune.helps(true, (true, false)),
            tune.helps(true, (false, false)),
            tune.helps(false, (false, true)),
            tune.helps(false, (false, false)),
        ]
    };
    let wanted: [(&str, [bool; 5]); 7] = [
        ("all", [true, true, true, true, false]),
        ("both", [true, true, true, false, false]),
        ("blaster_melee", [true, false, false, true, false]),
        ("force_melee", [false, true, true, true, false]),
        ("blaster", [true, false, false, false, false]),
        ("force", [false, true, true, false, false]),
        ("melee", [false, false, false, true, false]),
    ];
    let unset = cases(AimAssistTune::default());
    let wrong: Vec<_> = wanted
        .iter()
        .filter(|(setting, want)| cases(with(setting)) != *want)
        .map(|(setting, _)| *setting)
        .collect();
    let preset = preset_named(|key| (key == APPLIES).then_some("melee"));
    check(
        wrong.is_empty() && unset == wanted[0].1 && preset == "default" && !in_preset(APPLIES),
        format!("unset {unset:?}, wrong {wrong:?}, preset {preset}"),
    )
}

/// "Force Aim Assist Level" (`FORCE_LEVEL`): unset or Hipfire, a held Force
/// power is helped at the hip's tier; ADS helps it at the ADS tier. Choosing
/// it does not move the preset off Default.
fn force_level() -> Result<String, String> {
    let with = |level: &'static str| {
        AimAssistTune::read(move |key| (key == FORCE_LEVEL).then_some(level)).force_ads
    };
    let seen = (AimAssistTune::default().force_ads, with("ads"), with("hip"));
    let preset = preset_named(|key| (key == FORCE_LEVEL).then_some("hip"));
    check(
        seen == (false, true, false) && preset == "default" && !in_preset(FORCE_LEVEL),
        format!("(unset, ads, hip) {seen:?}, preset {preset}"),
    )
}

/// The sights' snap draws the view only onto an enemy within the snap range
/// (`SNAP_RANGE`, 30 metres unset), while friction and magnetism still reach
/// the ADS range (50 metres). The presets set it: High 40, Low 20, Default
/// and Just Sensitivity 30.
fn snap_range() -> Result<String, String> {
    let tune = AimAssistTune {
        magnetism: 0.0,
        ..AimAssistTune::default()
    };
    let at = |distance: f32| {
        let mut aim = locked(Vec2::new(2.0, 0.0), 1.0);
        if let Some(lock) = aim.lock.as_mut() {
            lock.distance = distance;
        }
        aim.snap_left = tune.snap_seconds;
        assist(Vec2::ZERO, 0.0, true, &aim, &tune, 1.0 / 60.0)
    };
    let (near, edge, far) = (at(20.0), at(30.0), at(40.0));
    let ranges: Vec<_> = ["default", "high", "low", "sensitivity"]
        .iter()
        .map(|name| {
            preset_values(name).and_then(|values| {
                values
                    .iter()
                    .find(|(key, _)| *key == SNAP_RANGE)
                    .map(|(_, value)| *value)
            })
        })
        .collect();
    check(
        tune.snap_range == 30.0
            && tune.max_range_ads == 50.0
            && near.x > 0.0
            && edge.x > 0.0
            && far == Vec2::ZERO
            && ranges == [Some("30"), Some("40"), Some("20"), Some("30")],
        format!("20 m {near:?}, 30 m {edge:?}, 40 m {far:?}, presets {ranges:?}"),
    )
}
