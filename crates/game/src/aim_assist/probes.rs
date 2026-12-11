//! The probes of `aim_assist` (`kjk sim probes`, group "aim assist").

use super::*;
use sim::probe::check;

/// How far the right stick is pushed in checks where the player aims with it
/// but holds it still.
const AIMING_PUSH: f32 = 0.2;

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
        ("snap strength", snap_strength()),
        ("graded by closeness", graded()),
        ("snap with a lagging camera", snap_lagging_camera()),
        ("turn across the yaw seam", yaw_seam()),
        ("snap same at any frame rate", snap_frame_rate()),
        ("menu matches the settings", menu_matches()),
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
/// and 50 metres down the sights, and draws nothing. The sights' outer cone
/// is narrower than the hip's, and their friction and rotational assist stronger.
fn tuning_defaults() -> Result<String, String> {
    let tune = AimAssistTune::default();
    check(
        tune.on
            && tune.hip.range == 10.0
            && tune.ads.range == 50.0
            && !tune.debug
            && tune.inner_cone <= tune.ads.outer_cone
            && tune.ads.outer_cone < tune.hip.outer_cone
            && tune.ads.friction < tune.hip.friction
            && tune.ads.rotation > tune.hip.rotation,
        format!("{tune:?}"),
    )
}

/// Settings out of bounds are held within them, words that are not numbers
/// give the defaults, and "false" turns aim assist off.
fn tuning_limits() -> Result<String, String> {
    let values = [
        (ON, "false"),
        (FRICTION, "5"),
        (ROTATIONAL, "-1"),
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
            && tune.ads.friction == 1.0
            && tune.ads.rotation == 0.0
            && tune.hip.range == AimAssistTune::default().hip.range
            && tune.ads.outer_cone >= tune.inner_cone,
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
    let turn = assist(Vec2::ZERO, 0.0, 0.0, &aim, &tune, 1.0 / 60.0);
    check(turn == Vec2::ZERO, format!("turned {turn:?}"))
}

/// With the reticle on the enemy, the stick's turn is the friction's share
/// of itself. At the edge of the outer cone it is whole.
fn friction_on_target() -> Result<String, String> {
    let tune = AimAssistTune {
        hip: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().hip
        },
        ads: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().ads
        },
        ..AimAssistTune::default()
    };
    let stick = Vec2::new(1.0, 0.0);
    let on = assist(stick, 0.3, 0.0, &locked(Vec2::ZERO, 4.0), &tune, 1.0 / 60.0);
    let edge = assist(
        stick,
        0.3,
        0.0,
        &locked(Vec2::new(-tune.ads.outer_cone, 0.0), 4.0),
        &tune,
        1.0 / 60.0,
    );
    check(
        (on.x - tune.ads.friction).abs() < 1e-5 && (edge.x - 1.0).abs() < 1e-5,
        format!("on the enemy {on:?}, at the edge {edge:?}"),
    )
}

/// A hard push away from the enemy turns the view exactly as the stick
/// says, with no friction, rotational assist or snap.
fn push_away() -> Result<String, String> {
    let tune = AimAssistTune::default();
    let mut aim = locked(Vec2::new(2.0, 0.0), 4.0);
    aim.snap_left = tune.snap_seconds;
    let stick = Vec2::new(-3.0, 0.0);
    let turn = assist(stick, 0.9, 0.0, &aim, &tune, 1.0 / 60.0);
    check(turn == stick, format!("turned {turn:?}"))
}

/// How far from the reticle an enemy 5 degrees away still is after one
/// second of rotational assist at `fps` frames a second, with the player moving.
fn left_after_a_second(fps: u32) -> f32 {
    let tune = AimAssistTune::default();
    let dt = 1.0 / fps as f32;
    let mut to = Vec2::new(5.0, 0.0);
    for _ in 0..fps {
        let turn = assist(Vec2::ZERO, AIMING_PUSH, 1.0, &locked(to, 1.0), &tune, dt);
        to -= turn;
    }
    to.length()
}

/// Rotational assist closes the same share of the gap in a second at 30, 60 and
/// 144 frames a second.
fn frame_rate() -> Result<String, String> {
    let left: Vec<f32> = [30, 60, 144].into_iter().map(left_after_a_second).collect();
    let most = left.iter().copied().fold(f32::MIN, f32::max);
    let least = left.iter().copied().fold(f32::MAX, f32::min);
    check(
        most - least < 0.01 && most < 5.0,
        format!("degrees left after a second: {left:?}"),
    )
}

/// An enemy moving across the view is followed by the rotational assist's share of
/// its motion.
fn tracking() -> Result<String, String> {
    let tune = AimAssistTune::default();
    let mut aim = locked(Vec2::ZERO, 4.0);
    if let Some(lock) = aim.lock.as_mut() {
        lock.drift = Vec2::new(1.0, 0.0);
    }
    let turn = assist(Vec2::ZERO, AIMING_PUSH, 1.0, &aim, &tune, 1.0 / 60.0);
    check(
        (turn.x - tune.ads.rotation).abs() < 1e-5,
        format!("turned {turn:?}"),
    )
}

/// The snap draws the view only while it has time left.
fn snap_decays() -> Result<String, String> {
    let tune = AimAssistTune {
        hip: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().hip
        },
        ads: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().ads
        },
        snap_strength: 0.95,
        ..AimAssistTune::default()
    };
    let mut aim = locked(Vec2::new(2.0, 0.0), 1.0);
    aim.snap_left = tune.snap_seconds;
    let during = assist(Vec2::ZERO, 0.0, 1.0, &aim, &tune, 1.0 / 60.0);
    aim.snap_left = 0.0;
    let after = assist(Vec2::ZERO, 0.0, 1.0, &aim, &tune, 1.0 / 60.0);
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
        hip: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().hip
        },
        ads: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().ads
        },
        snap_strength: 0.95,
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
        let turn = assist(Vec2::ZERO, 0.0, 1.0, &now, &tune, dt);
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

/// From the hip, friction and rotational assist are the hip's own (`HIP_FRICTION`,
/// `HIP_ROTATIONAL`), lighter by default than the sights': the stick on the
/// enemy turns at the hip's friction, not the sights', and a pull toward
/// an enemy off the reticle is smaller.
fn weaker_from_hip() -> Result<String, String> {
    let stick = Vec2::new(1.0, 0.0);
    let no_pull = AimAssistTune {
        hip: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().hip
        },
        ads: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().ads
        },
        ..AimAssistTune::default()
    };
    let raised = locked(Vec2::ZERO, 4.0);
    let hip = AimLock {
        raised: false,
        ..raised
    };
    let friction_ads = assist(stick, 0.3, 0.0, &raised, &no_pull, 1.0 / 60.0);
    let friction_hip = assist(stick, 0.3, 0.0, &hip, &no_pull, 1.0 / 60.0);
    let off = locked(Vec2::new(-5.0, 0.0), 0.0);
    let off_hip = AimLock {
        raised: false,
        ..off
    };
    let tune = AimAssistTune::default();
    let pull_ads = assist(Vec2::ZERO, AIMING_PUSH, 1.0, &off, &tune, 1.0 / 60.0);
    let pull_hip = assist(Vec2::ZERO, AIMING_PUSH, 1.0, &off_hip, &tune, 1.0 / 60.0);
    check(
        (friction_ads.x - tune.ads.friction).abs() < 1e-4
            && (friction_hip.x - tune.hip.friction).abs() < 1e-4
            && pull_hip.x < 0.0
            && pull_hip.x.abs() < pull_ads.x.abs(),
        format!(
            "friction: sights {friction_ads}, hip {friction_hip}; pull: sights {pull_ads}, hip {pull_hip}"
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
    let turn = |aim: &AimLock| assist(stick, 0.3, 1.0, aim, &tune, 1.0 / 60.0);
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
/// Default; Just Sensitivity keeps the friction, in narrower outer cones,
/// and has no rotational assist or snap; COD is Default with a 95% snap; High snaps
/// gently; High helps more than Default and Low less, from the hip and down
/// the sights.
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
    let names = ["default", "cod", "high", "low", "sensitivity"];
    let round: Vec<_> = names
        .iter()
        .map(|name| read(&preset_values(name).map_or_else(Vec::new, |values| values.to_vec())))
        .collect();
    let mut moved = preset_values("default").map_or_else(Vec::new, |values| values.to_vec());
    if let Some(friction) = moved.iter_mut().find(|(key, _)| *key == FRICTION) {
        friction.1 = "0.7";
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
    let cod = tune("cod");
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
            && just.ads.friction == default.ads.friction
            && just.hip.friction == default.hip.friction
            && just.ads.rotation == 0.0
            && just.hip.rotation == 0.0
            && just.snap_seconds == 0.0
            && just.snap_strength == 0.0
            && just.ads.outer_cone < default.ads.outer_cone
            && just.hip.outer_cone < default.hip.outer_cone
            && default.snap_strength == 0.0
            && cod.snap_strength == 0.95
            && cod.hip.friction == 1.0
            && cod.hip.rotation == 0.0
            && cod.ads.friction == default.ads.friction
            && cod.ads.rotation == default.ads.rotation
            && high.snap_strength > 0.0
            && low.snap_strength == 0.0
            && high.ads.friction < default.ads.friction
            && high.hip.friction < default.hip.friction
            && high.ads.rotation > default.ads.rotation
            && high.hip.rotation > default.hip.rotation
            && high.ads.outer_cone > default.ads.outer_cone
            && high.hip.outer_cone > default.hip.outer_cone
            && low.ads.friction > default.ads.friction
            && low.hip.friction > default.hip.friction
            && low.ads.rotation < default.ads.rotation
            && low.hip.rotation < default.hip.rotation
            && low.hip.range < default.hip.range
            && low.ads.outer_cone < default.ads.outer_cone
            && in_preset(FRICTION)
            && !in_preset(HEAD_BIAS),
        format!(
            "round trip {round:?}, moved {}, cod {cod:?}, high {high:?}, low {low:?}, just {just:?}",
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
/// (`SNAP_RANGE`, 30 metres unset), while friction and rotational assist still reach
/// the ADS range (50 metres). The presets set it: High 40, Low 20, Default
/// and Just Sensitivity 30.
fn snap_range() -> Result<String, String> {
    let tune = AimAssistTune {
        hip: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().hip
        },
        ads: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().ads
        },
        snap_strength: 0.95,
        ..AimAssistTune::default()
    };
    let at = |distance: f32| {
        let mut aim = locked(Vec2::new(2.0, 0.0), 1.0);
        if let Some(lock) = aim.lock.as_mut() {
            lock.distance = distance;
        }
        aim.snap_left = tune.snap_seconds;
        assist(Vec2::ZERO, 0.0, 1.0, &aim, &tune, 1.0 / 60.0)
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
            && tune.ads.range == 50.0
            && near.x > 0.0
            && edge.x > 0.0
            && far == Vec2::ZERO
            && ranges == [Some("30"), Some("40"), Some("20"), Some("30")],
        format!("20 m {near:?}, 30 m {edge:?}, 40 m {far:?}, presets {ranges:?}"),
    )
}

/// How far the sights' snap turns the view onto an enemy 2 degrees to the
/// right, standing still, over the whole snap at 60 frames a second, as a
/// share of the way, at the snap strength `strength`. Also how far the
/// first frame alone turns it.
fn snap_closes(strength: f32) -> (f32, f32) {
    let tune = AimAssistTune {
        hip: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().hip
        },
        ads: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().ads
        },
        snap_strength: strength,
        ..AimAssistTune::default()
    };
    let dt = 1.0 / 60.0;
    let want = Vec2::new(0.0, -2.0);
    let mut aim = locked(Vec2::ZERO, 1.0);
    if let Some(lock) = aim.lock.as_mut() {
        lock.want = want;
    }
    aim.snap_left = tune.snap_seconds;
    let mut look = Vec2::ZERO;
    let mut first = None;
    while aim.snap_left > 0.0 {
        let turn = assist(
            Vec2::ZERO,
            0.0,
            1.0,
            &aim.seen_from(look.x, look.y),
            &tune,
            dt,
        );
        look.y -= turn.x;
        look.x += turn.y;
        first.get_or_insert(look.y / want.y);
        aim.snap_left = (aim.snap_left - dt).max(0.0);
    }
    (look.y / want.y, first.unwrap_or(0.0))
}

/// The snap strength (`SNAP_STRENGTH`, off unset) is how much of the way to
/// an enemy standing still the sights' snap turns the view: none when off,
/// about half at 50%, about 95% at 95%, and all of it in the first frame at
/// 100%. It is one of the values a preset sets.
fn snap_strength() -> Result<String, String> {
    let tune = AimAssistTune::default();
    let (off, _) = snap_closes(0.0);
    let (half, _) = snap_closes(0.5);
    let (default, _) = snap_closes(0.95);
    let (full, first) = snap_closes(1.0);
    check(
        tune.snap_strength == 0.0
            && off == 0.0
            && (half - 0.5).abs() < 0.03
            && (default - 0.95).abs() < 0.02
            && (full - 1.0).abs() < 1e-4
            && (first - 1.0).abs() < 1e-4
            && in_preset(SNAP_STRENGTH),
        format!(
            "off {off:.3}, 50% {half:.3}, default {default:.3}, 100% {full:.3} (first frame {first:.3})"
        ),
    )
}

/// Friction and rotational assist's following grow smoothly as the reticle nears an
/// enemy, from nothing at the edge of the outer cone to whole on the enemy,
/// with no step of more than a tenth between one degree and the next.
fn graded() -> Result<String, String> {
    let stick = Vec2::new(1.0, 0.0);
    let no_pull = AimAssistTune {
        hip: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().hip
        },
        ads: Tier {
            rotation: 0.0,
            ..AimAssistTune::default().ads
        },
        ..AimAssistTune::default()
    };
    let tune = AimAssistTune::default();
    let cone = tune.ads.outer_cone.round() as u32;
    let mut friction = Vec::new();
    let mut following = Vec::new();
    for degrees in 0..=cone {
        let off = degrees as f32;
        friction.push(
            assist(
                stick,
                0.3,
                0.0,
                &locked(Vec2::new(0.0, off), 4.0),
                &no_pull,
                1.0 / 60.0,
            )
            .x,
        );
        // The enemy off the reticle up or down and moving across, so the
        // pull toward it adds nothing across.
        let mut aim = locked(Vec2::new(0.0, off), 4.0);
        if let Some(lock) = aim.lock.as_mut() {
            lock.drift = Vec2::new(1.0, 0.0);
        }
        following.push(assist(Vec2::ZERO, AIMING_PUSH, 0.0, &aim, &tune, 1.0 / 60.0).x);
    }
    let smooth = |values: &[f32]| {
        values
            .windows(2)
            .all(|pair| (pair[1] - pair[0]).abs() <= 0.1)
    };
    let rising = friction.windows(2).all(|pair| pair[1] >= pair[0] - 1e-6);
    let falling = following.windows(2).all(|pair| pair[1] <= pair[0] + 1e-6);
    let ends = (friction[0] - tune.ads.friction).abs() < 1e-5
        && (friction[cone as usize] - 1.0).abs() < 1e-5
        && (following[0] - tune.ads.rotation).abs() < 1e-5
        && following[cone as usize].abs() < 1e-5;
    check(
        rising && falling && smooth(&friction) && smooth(&following) && ends,
        format!("stick's share by degree off: {friction:?}; following: {following:?}"),
    )
}

/// The Aim Assist Tuning, Hip Fire and Aim Down Sights pages against the
/// game's settings (`ui::screens::options::page_rows`): each page's Default
/// puts back exactly its own rows (`HIP_KEYS`, `ADS_KEYS`), and the Tuning
/// page's puts back its own and both tiers' (`TUNING_KEYS`). Each row shows
/// the game's default while unset, that default is one of the row's values,
/// and every value a preset sets is one the row offers, so a preset never
/// leaves a row showing a value it cannot step to.
fn menu_matches() -> Result<String, String> {
    use std::collections::BTreeSet;
    let rows = |page: &str| ui::screens::options::page_rows(page);
    let keys = |page: &str| {
        rows(page)
            .into_iter()
            .map(|(key, ..)| key)
            .collect::<BTreeSet<_>>()
    };
    let set = |list: &[&'static str]| list.iter().copied().collect::<BTreeSet<_>>();
    let (tuning, hip, ads) = (
        keys("options_aim_assist"),
        keys("options_aim_hip"),
        keys("options_aim_ads"),
    );
    let mut wrong = Vec::new();
    if hip != set(&HIP_KEYS) {
        wrong.push(format!(
            "Hip Fire rows {hip:?}, its Default {:?}",
            set(&HIP_KEYS)
        ));
    }
    if ads != set(&ADS_KEYS) {
        wrong.push(format!(
            "Aim Down Sights rows {ads:?}, its Default {:?}",
            set(&ADS_KEYS)
        ));
    }
    let all: BTreeSet<_> = tuning.iter().chain(&hip).chain(&ads).copied().collect();
    if all != set(&TUNING_KEYS) {
        wrong.push(format!(
            "the three pages' rows {all:?}, Tuning's Default {:?}",
            set(&TUNING_KEYS)
        ));
    }
    let default = |key: &str| DEFAULTS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let pages = ["options_aim_assist", "options_aim_hip", "options_aim_ads"];
    let every: Vec<_> = pages.iter().flat_map(|page| rows(page)).collect();
    for (key, values, unset) in &every {
        match default(key) {
            None => wrong.push(format!("{key} has no default")),
            Some(value) => {
                if !values.is_empty() && !values.contains(&value) {
                    wrong.push(format!("{key}'s default {value} is not among {values:?}"));
                }
                if unset.is_some_and(|unset| unset != value) {
                    wrong.push(format!(
                        "{key} shows {unset:?} unset, the game's default is {value}"
                    ));
                }
            }
        }
    }
    for name in ["default", "cod", "high", "low", "sensitivity"] {
        let Some(values) = preset_values(name) else {
            wrong.push(format!("no preset {name}"));
            continue;
        };
        for (key, value) in values {
            match every.iter().find(|(row, ..)| *row == key) {
                None => wrong.push(format!("{name} sets {key}, which no row shows")),
                Some((_, offered, _)) if !offered.is_empty() && !offered.contains(&value) => wrong
                    .push(format!(
                        "{name} sets {key} to {value}, not among {offered:?}"
                    )),
                _ => {}
            }
        }
    }
    check(
        wrong.is_empty(),
        format!("{} rows on three pages; wrong: {wrong:?}", every.len()),
    )
}
