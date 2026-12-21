//! The own blaster's crosshair in play (`ui::screens::hud::reticle`): its
//! shape by the gun in hand, its gap the spread the next shot may stray by
//! (`sim::combat::bloom::shot_cone`) through the camera's field of view.
//! The spread widens on the screen at once, so it never shows less than a
//! shot has, and narrows over `NARROW_MS`, so it doesn't twitch.

use bevy::prelude::*;
use kjk_game::hud_api::{
    ActiveModeCapabilities, OwnFire, PlayViewDrawn, ReticleInput, TargetViewUpdated, Ui, UiFloated,
    UiSoundsHeard, photo_mode_off,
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

/// Computes the raw blaster spread crosshair from the compact inputs written by `play_view`,
/// and emits a crisp interface tick once when a Sniper Shot finishes steadying.
fn compute(
    modes: Option<Res<ActiveModeCapabilities>>,
    fire: Option<ResMut<OwnFire>>,
    mut heard: Option<ResMut<UiSoundsHeard>>,
    mut was_steady: Local<bool>,
) {
    let Some(mut fire) = fire else {
        *was_steady = false;
        return;
    };
    if modes
        .as_deref()
        .is_some_and(|modes| modes.has(sim::hooks::ModeCaps::FREE_CURSOR))
    {
        fire.reticle = None;
        *was_steady = false;
        return;
    }
    let steady = fire
        .reticle_input
        .is_some_and(|input| input.shooting.sniper_ready(input.now_ms));
    if steady
        && !*was_steady
        && let Some(heard) = heard.as_deref_mut()
    {
        heard.0.push(ui::intent::GuiSound::Check);
    }
    *was_steady = steady;
    fire.reticle = fire.reticle_input.and_then(of_input);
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
fn of_input(input: ReticleInput) -> Option<ReticleView> {
    if input.blaster == Blaster::Disruptor && input.shooting.steadying {
        return None;
    }
    let cone =
        sim::combat::bloom::shot_cone(&input.ps, &input.shooting, input.blaster, input.now_ms);
    Some(ReticleView {
        family: family_of(input.blaster),
        cone,
        fov: input.fov,
        sniper_steady: input.shooting.sniper_ready(input.now_ms),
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
    ]
}
