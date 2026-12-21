//! The own blaster's crosshair in play (`ui::screens::hud::reticle`): its
//! shape by the gun in hand, its gap the spread the next shot may stray by
//! (`sim::combat::bloom::shot_cone`) through the camera's field of view.
//! The spread widens on the screen at once, so it never shows less than a
//! shot has, and narrows over `NARROW_MS`, so it doesn't twitch.

use bevy::prelude::*;
use kjk_game::hud_api::{
    ActiveModeCapabilities, ActiveRules, OwnFire, PlayViewDrawn, ReticleInput, TargetViewUpdated,
    Ui, UiFloated, UiSoundsHeard, photo_mode_off,
};
#[cfg(feature = "probes")]
use kjk_game::hud_api::{sheet as cast_sheet, weapon as cast_weapon};
#[cfg(feature = "probes")]
use sim::combat::Delivery;
use sim::combat::sheet::Blaster;
#[cfg(feature = "probes")]
use sim::{EntityState, Instances};
use ui::screens::hud::Family;
use ui::vm::ReticleView;

pub struct ReticleViewPlugin;

impl Plugin for ReticleViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            compute.after(PlayViewDrawn).before(TargetViewUpdated),
        )
        .add_systems(
            PostUpdate,
            ease_shown
                .run_if(photo_mode_off)
                .after(TargetViewUpdated)
                .before(UiFloated),
        );
    }
}

/// Tracks which Sniper Shot steady (`charging_from`) has already played its
/// ready tick so the sound plays once when each shot finishes steadying, never
/// repeats while queued or firing, and plays again for a second shot started
/// while the first is queued.
fn sniper_steady_tick(
    ticked_from: &mut Option<u64>,
    input: Option<ReticleInput>,
    book: &rules::RuleBook,
) -> bool {
    // A frame without a crosshair (a menu, a conversation) forgets nothing:
    // the shot that ticked before it does not tick again after it.
    let Some(input) = input else {
        return false;
    };
    let shooting = &input.shooting;
    if !shooting.steadying && !shooting.sniper_queued {
        *ticked_from = None;
        return false;
    }
    let Some(from) = shooting.charging_from else {
        return false;
    };
    let need = book.feats.specials.sniper_shot.steady_ms[usize::from(shooting.aiming)];
    if input.now_ms.saturating_sub(from) >= need && *ticked_from != Some(from) {
        *ticked_from = Some(from);
        return true;
    }
    false
}

/// Computes the raw blaster spread crosshair from the compact inputs written by `play_view`,
/// and emits a crisp interface tick once when each Sniper Shot finishes steadying.
fn compute(
    modes: Option<Res<ActiveModeCapabilities>>,
    rules: Option<Res<ActiveRules>>,
    fire: Option<ResMut<OwnFire>>,
    mut heard: Option<ResMut<UiSoundsHeard>>,
    mut ticked_from: Local<Option<u64>>,
) {
    let Some(mut fire) = fire else {
        *ticked_from = None;
        return;
    };
    if modes
        .as_deref()
        .is_some_and(|modes| modes.has(sim::hooks::ModeCaps::FREE_CURSOR))
    {
        fire.reticle = None;
        *ticked_from = None;
        return;
    }
    let book = rules.as_deref().map_or(&rules::DEFAULTS, |r| &r.0);
    if sniper_steady_tick(&mut ticked_from, fire.reticle_input, book)
        && let Some(heard) = heard.as_deref_mut()
    {
        heard.0.push(ui::intent::GuiSound::Check);
    }
    fire.reticle = fire
        .reticle_input
        .and_then(|input| of_input_with_rules(input, book));
}

/// Eases the shown blaster reticle spread after `target_view::target` decides
/// whether the reticle is visible.
fn ease_shown(ui: Option<ResMut<Ui>>, time: Res<Time<Real>>, mut spread: Local<Option<f32>>) {
    let Some(mut ui) = ui else {
        return;
    };
    let dt_ms = time.delta_secs() * 1000.0;
    ui.vm.reticle = ui.vm.reticle.map(|reticle| ReticleView {
        cone: spread.map_or(reticle.cone, |was| ease(was, reticle.cone, dt_ms)),
        ..reticle
    });
    *spread = ui.vm.reticle.map(|reticle| reticle.cone);
}

/// How long the crosshair takes to narrow most of the way (ms).
pub const NARROW_MS: f32 = 60.0;

/// The crosshair's shape for `blaster`.
pub fn family_of(blaster: Blaster) -> Family {
    match blaster {
        Blaster::Pistol | Blaster::Rifle => Family::Cross,
        Blaster::Repeater => Family::Prongs,
        Blaster::Bowcaster => Family::Brackets,
        Blaster::Disruptor => Family::Lines,
        Blaster::Ion => Family::Ring,
        Blaster::Sonic => Family::Dashes,
    }
}

/// The spread shown `dt_ms` after `shown`, toward `target`: wider at once,
/// narrower by easing.
pub fn ease(shown: f32, target: f32, dt_ms: f32) -> f32 {
    if target >= shown {
        target
    } else {
        target + (shown - target) * (-dt_ms * 3.0 / NARROW_MS).exp()
    }
}

/// What the own crosshair shows from compact [`ReticleInput`], before easing.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
fn of_input(input: ReticleInput) -> Option<ReticleView> {
    of_input_with_rules(input, &rules::DEFAULTS)
}

fn of_input_with_rules(input: ReticleInput, book: &rules::RuleBook) -> Option<ReticleView> {
    if input.blaster == Blaster::Disruptor && input.shooting.steadying {
        return None;
    }
    let cone =
        sim::combat::bloom::shot_cone(&input.ps, &input.shooting, input.blaster, input.now_ms);
    Some(ReticleView {
        family: family_of(input.blaster),
        cone,
        fov: input.fov,
        sniper_steady: input.shooting.sniper_ready_with_rules(input.now_ms, book),
    })
}

/// Whether `fighter`'s gun is out to shoot at `now`: alive, and the gun
/// neither holstered nor lowered out of a fight (`Fighter::weapon_away`).
#[cfg(feature = "probes")]
pub fn drawn(fighter: &sim::combat::Fighter, now: u64) -> bool {
    fighter.alive() && !fighter.weapon_away(now)
}

/// What the own crosshair shows of `own` (the own character at own time,
/// `own_ms`) through a camera of vertical field of view `fov` (degrees),
/// before easing. `None` without a blaster in hand and out, when down, or
/// when steadying a disruptor's Sniper Shot (its scope shows the dot alone).
/// The HUD then draws the round dot, as the Reticle options say
/// (`target_view`).
#[cfg(feature = "probes")]
pub fn of(own: &EntityState, objects: &Instances, own_ms: f64, fov: f32) -> Option<ReticleView> {
    let ps = own.player?;
    let now_ms = own_ms.max(0.0) as u64;
    let shooting = own
        .fighter
        .filter(|fighter| drawn(fighter, now_ms))?
        .shooting;
    let blaster = match cast_weapon(own, objects).delivery {
        Delivery::Blaster(blaster) => blaster,
        _ => cast_sheet(own, objects).hybrid_offhand_blaster()?.1,
    };
    of_input(ReticleInput {
        ps,
        shooting,
        blaster,
        now_ms,
        fov,
    })
}

/// The probes (`kjk sim probes --only "reticle view"`): each blaster's
/// shape, and the gap widening at once and narrowing by easing.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let shapes = [
        (Blaster::Pistol, Family::Cross),
        (Blaster::Rifle, Family::Cross),
        (Blaster::Repeater, Family::Prongs),
        (Blaster::Bowcaster, Family::Brackets),
        (Blaster::Disruptor, Family::Lines),
        (Blaster::Ion, Family::Ring),
        (Blaster::Sonic, Family::Dashes),
    ];
    let wrong: Vec<_> = shapes
        .iter()
        .filter(|(blaster, family)| family_of(*blaster) != *family)
        .collect();
    let fighter = |sheath| sim::combat::Fighter {
        sheath,
        combat_until: 5000,
        ..sim::combat::Fighter::fresh(10, 0)
    };
    let shown = [
        drawn(&fighter(sim::combat::Sheath::Fight), 1000),
        drawn(&fighter(sim::combat::Sheath::Holstered), 1000),
        drawn(&fighter(sim::combat::Sheath::Holstering), 1000),
        drawn(&fighter(sim::combat::Sheath::Fight), 9000),
        drawn(&fighter(sim::combat::Sheath::Drawn), 9000),
    ];
    let widened = ease(1.0, 2.0, 16.0);
    let narrowing = ease(2.0, 1.0, 16.0);
    let settled = ease(2.0, 1.0, 1000.0);
    let steady_hip = rules::feats::specials::sniper_shot::STEADY_MS[0];
    let steadying = sim::combat::specials::Shooting {
        charging_from: Some(1000),
        steadying: true,
        ..Default::default()
    };
    let ps = sim::motion::MotionState::standing([0.0; 3], 0.0);
    let before_ready = of_input(ReticleInput {
        ps,
        shooting: steadying,
        blaster: Blaster::Rifle,
        now_ms: 1000 + steady_hip - 1,
        fov: 60.0,
    })
    .map(|v| v.sniper_steady);
    let at_ready = of_input(ReticleInput {
        ps,
        shooting: steadying,
        blaster: Blaster::Rifle,
        now_ms: 1000 + steady_hip,
        fov: 60.0,
    })
    .map(|v| v.sniper_steady);
    vec![
        (
            "family_by_blaster",
            sim::probe::check(wrong.is_empty(), format!("wrong shapes: {wrong:?}")),
        ),
        (
            "dot_while_gun_away",
            sim::probe::check(
                shown == [true, false, false, false, true],
                format!(
                    "drawn in a fight, holstered, holstering, lowered after the fight, drawn by its player after the fight: {shown:?}"
                ),
            ),
        ),
        (
            "ease_widens_at_once",
            sim::probe::check(
                widened == 2.0
                    && narrowing > 1.0
                    && narrowing < 2.0
                    && (settled - 1.0).abs() < 1e-3,
                format!("1→2 in 16 ms: {widened}; 2→1 in 16 ms: {narrowing}, in 1 s: {settled}"),
            ),
        ),
        (
            "sniper_steady_indicator",
            sim::probe::check(
                before_ready == Some(false) && at_ready == Some(true),
                format!("before steady_ms: {before_ready:?}, at steady_ms: {at_ready:?}"),
            ),
        ),
        ("sniper_steady_tick_once_per_shot", {
            let mut ticked = None;
            let sample = |shooting, now_ms| {
                Some(ReticleInput {
                    ps,
                    shooting,
                    blaster: Blaster::Rifle,
                    now_ms,
                    fov: 60.0,
                })
            };
            let queued = sim::combat::specials::Shooting {
                steadying: true,
                sniper_queued: true,
                ..Default::default()
            };
            let second = sim::combat::specials::Shooting {
                charging_from: Some(1600),
                steadying: true,
                sniper_queued: true,
                ..Default::default()
            };
            let ticks = [
                // 1st shot: before steady -> false, at steady -> true, still held -> false
                sniper_steady_tick(
                    &mut ticked,
                    sample(steadying, 1000 + steady_hip - 1),
                    &rules::DEFAULTS,
                ),
                sniper_steady_tick(
                    &mut ticked,
                    sample(steadying, 1000 + steady_hip),
                    &rules::DEFAULTS,
                ),
                sniper_steady_tick(
                    &mut ticked,
                    sample(steadying, 1000 + steady_hip + 50),
                    &rules::DEFAULTS,
                ),
                // A frame without a crosshair -> false, and the shot does not tick again
                sniper_steady_tick(&mut ticked, None, &rules::DEFAULTS),
                sniper_steady_tick(
                    &mut ticked,
                    sample(steadying, 1000 + steady_hip + 40),
                    &rules::DEFAULTS,
                ),
                // Released and queued -> false (no duplicate tick)
                sniper_steady_tick(&mut ticked, sample(queued, 1580), &rules::DEFAULTS),
                // 2nd shot started while 1st queued -> false before steady, true once steady
                sniper_steady_tick(
                    &mut ticked,
                    sample(second, 1600 + steady_hip - 1),
                    &rules::DEFAULTS,
                ),
                sniper_steady_tick(
                    &mut ticked,
                    sample(second, 1600 + steady_hip),
                    &rules::DEFAULTS,
                ),
                // Idle resets cleanly
                sniper_steady_tick(
                    &mut ticked,
                    sample(Default::default(), 2200),
                    &rules::DEFAULTS,
                ),
            ];
            let want = [false, true, false, false, false, false, false, true, false];
            sim::probe::check(
                ticks == want && ticked.is_none(),
                format!("ticks {ticks:?}, want {want:?}, reset {:?}", ticked),
            )
        }),
    ]
}
