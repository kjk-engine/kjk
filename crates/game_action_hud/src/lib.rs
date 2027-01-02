//! Real-time action combat views and HUD plugins for `kjk`.
//!
//! `game` never depends on this crate. `launcher` adds [`ActionHudPlugin`] when
//! the `combat-action` Cargo feature is enabled.

use bevy::prelude::*;
use kjk_game::hud_api::{
    ActionPickState, ActionWheelState, AimLock, HudShown, ModeGeneration, ModesPublished,
    SessionGen, SessionLifecycle, SessionTransition, UiStepped,
};

#[cfg(feature = "probes")]
pub mod aim_assist;
#[cfg(not(feature = "probes"))]
mod aim_assist;
mod aim_fx;
mod bar_hud;
mod bar_setup_view;
#[cfg(feature = "probes")]
pub mod bar_view;
#[cfg(not(feature = "probes"))]
mod bar_view;
#[cfg(feature = "probes")]
pub mod block_reticle_view;
#[cfg(not(feature = "probes"))]
mod block_reticle_view;
mod block_verdict;
#[cfg(feature = "probes")]
pub mod duel_view;
#[cfg(not(feature = "probes"))]
mod duel_view;
mod feat_view;
#[cfg(feature = "probes")]
pub mod grip_view;
#[cfg(not(feature = "probes"))]
mod grip_view;
#[cfg(feature = "probes")]
pub mod hitmarker_view;
#[cfg(not(feature = "probes"))]
mod hitmarker_view;
#[cfg(feature = "probes")]
pub mod lock_on;
#[cfg(not(feature = "probes"))]
mod lock_on;
#[cfg(feature = "probes")]
pub mod pick_view;
#[cfg(not(feature = "probes"))]
mod pick_view;
#[cfg(feature = "probes")]
pub mod reticle_view;
#[cfg(not(feature = "probes"))]
mod reticle_view;
#[cfg(feature = "probes")]
pub mod wheel_view;
#[cfg(not(feature = "probes"))]
mod wheel_view;

/// Registers real-time combat plugins that run in both full play sessions and
/// standalone sim sessions (`Scene::Sim`), matching `SimHostPlugin`.
pub struct ActionSimPlugin;

impl Plugin for ActionSimPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(aim_assist::AimAssistPlugin);
    }
}

/// Registers the real-time combat HUD and visual plugins for a play session.
pub struct ActionHudPlugin;

impl Plugin for ActionHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ActionSimPlugin,
            aim_fx::AimFxPlugin,
            lock_on::LockOnPlugin,
            duel_view::DuelViewPlugin,
            hitmarker_view::HitmarkerViewPlugin,
            block_reticle_view::BlockReticlePlugin,
            reticle_view::ReticleViewPlugin,
            grip_view::GripViewPlugin,
            feat_view::FeatViewPlugin,
            pick_view::PickViewPlugin,
            bar_view::BarViewPlugin,
            bar_hud::BarHudPlugin,
            wheel_view::WheelViewPlugin,
            bar_setup_view::BarSetupViewPlugin,
        ))
        .add_systems(
            Update,
            reset_action_hud_state
                .after(ModesPublished)
                .before(HudShown)
                .before(UiStepped)
                .before(wheel_view::show)
                .before(bar_setup_view::show),
        )
        .add_systems(
            SessionTransition,
            teardown_on_session_end.after(SessionLifecycle),
        );
    }
}

/// Tears down real-time action HUD resources and spawned shell entities when
/// `SessionGen` advances on an in-process return to the main menu. It runs in
/// `SessionTransition`, before `Last`, because it despawns entities that
/// `Last` systems may otherwise have queued commands on.
fn teardown_on_session_end(world: &mut World, mut seen: Local<u64>) {
    let current = world.get_resource::<SessionGen>().map_or(0, |g| g.0);
    if current == *seen {
        return;
    }
    *seen = current;
    duel_view::uninstall(world);
    if let Some(mut r) = world.get_resource_mut::<block_verdict::Verdicts>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<lock_on::LockOn>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<pick_view::Picking>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<wheel_view::Wheel>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<AimLock>() {
        *r = Default::default();
    }
}

/// Resets `Wheel`, `Picking`, and their `hud_api` mirrors in the same frame
/// that `ModeGeneration` reports a combat mode switch or scene change.
fn reset_action_hud_state(
    mode_gen: Option<Res<ModeGeneration>>,
    mut wheel: Option<ResMut<wheel_view::Wheel>>,
    mut wheel_state: Option<ResMut<ActionWheelState>>,
    mut picking: Option<ResMut<pick_view::Picking>>,
    mut pick_state: Option<ResMut<ActionPickState>>,
) {
    let changed = mode_gen
        .as_deref()
        .is_some_and(|g| g.scene_changed || g.mode_changed);
    if !changed {
        return;
    }
    if let Some(wheel) = wheel.as_deref_mut() {
        *wheel = wheel_view::Wheel::default();
    }
    if let Some(state) = wheel_state.as_deref_mut() {
        *state = ActionWheelState::default();
    }
    if let Some(picking) = picking.as_deref_mut() {
        *picking = pick_view::Picking::default();
    }
    if let Some(state) = pick_state.as_deref_mut() {
        *state = ActionPickState::default();
    }
}

/// Headless Bevy probes verifying capability gates on `wheel_view::steer` and
/// `bar_view::use_bar` when Classic mode replaces `force.cast` and
/// `items.combat` (`approved_tests::phase5_9c_client_mode_reset`).
#[cfg(feature = "probes")]
pub fn mode_gate_probes() -> sim::probe::Checks {
    use std::sync::Arc;

    use kjk_game::hud_api::{
        Actions, ActiveModeCapabilities, BarUse, CombatModeIds, KeyAction, Outgoing, OwnSeat,
        PresentedSnapshot, SceneSwap,
    };
    use sim::Seat;
    use sim::hooks::{ModeCaps, SimModeSpec};

    const TEST_MOD: &str = "test.phase5_9c_mode";
    let full_spec = |mod_index: u16| SimModeSpec {
        mod_index,
        caps: ModeCaps::COMBAT_ACTION
            | ModeCaps::COMBAT_AI
            | ModeCaps::FORCE_CAST
            | ModeCaps::ITEMS_COMBAT
            | ModeCaps::KOTOR_HUD
            | ModeCaps::KOTOR_CONTROLS
            | ModeCaps::KOTOR_RIG
            | ModeCaps::FREE_CURSOR,
        ground_nav: true,
        switchable: true,
    };

    let make_snapshot = |active: Vec<u16>, mode_epoch: u32| -> sim::Snapshot {
        let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
            .expect("arena world");
        let mut snap = world.snapshot();
        snap.active_sim_modes = active;
        snap.mode_epoch = mode_epoch;
        snap
    };

    let mut checks: sim::probe::Checks = Vec::new();

    // wheel_view::steer refuses opening and clears state while force.cast is replaced.
    checks.push((
        "wheel_view::steer refuses opening and resets while force.cast is replaced",
        {
            let mut app = App::new();
            let mut ids = CombatModeIds::default();
            ids.0.insert(0, TEST_MOD.to_string());
            let caps = ActiveModeCapabilities::of(&[full_spec(0)], &[0], &ids);
            let mut actions = Actions::default();
            actions.set_held(KeyAction::Wheel, true);
            let wheel = wheel_view::Wheel::opened();
            app.insert_resource(caps)
                .insert_resource(actions)
                .insert_resource(wheel)
                .insert_resource(Time::<Real>::default())
                .add_message::<bevy::input::mouse::MouseWheel>()
                .add_systems(Update, wheel_view::steer);
            app.update();
            let open_after = app.world().resource::<wheel_view::Wheel>().open;
            sim::probe::check(!open_after, format!("wheel.open={open_after}"))
        },
    ));

    // bar_view::use_bar refuses powers under force.cast and items under items.combat.
    checks.push((
        "bar_view::use_bar refuses powers under force.cast and items under items.combat",
        {
            let mut app = App::new();
            let mut ids = CombatModeIds::default();
            ids.0.insert(0, TEST_MOD.to_string());
            let caps = ActiveModeCapabilities::of(&[full_spec(0)], &[0], &ids);
            let mut snap = make_snapshot(vec![0], 0);
            if let Some(sheet) = snap.entities[0].sheet.as_mut() {
                sheet.bar.put(0, sim::combat::bar::Content::Power(1));
                sheet.bar.put(
                    1,
                    sim::combat::bar::Content::Item(sim::combat::items::Shelf::Medpac),
                );
            }
            let mut actions = Actions::default();
            actions.set_held(KeyAction::Bar1, true);
            actions.set_pressed(KeyAction::Bar1);
            app.insert_resource(caps)
                .insert_resource(actions)
                .insert_resource(OwnSeat(Seat(0)))
                .insert_resource(SceneSwap {
                    generation: 1,
                    session_generation: 1,
                    cell_rev: 0,
                    body: None,
                    level: sim::Level::arena(),
                    scene: false,
                    resolver: None,
                    step: None,
                })
                .insert_resource(PresentedSnapshot(
                    sim::Presented::shared(Arc::new(snap)),
                    Vec::new(),
                ))
                .insert_resource(Outgoing::default())
                .insert_resource(BarUse::default())
                .add_systems(Update, bar_view::use_bar);
            app.update();
            let power_buttons = app.world().resource::<BarUse>().buttons;
            let power_actions = app.world().resource::<Outgoing>().0.clone();

            {
                let mut actions = app.world_mut().resource_mut::<Actions>();
                *actions = Actions::default();
                actions.set_held(KeyAction::Bar2, true);
                actions.set_pressed(KeyAction::Bar2);
            }
            app.update();
            let item_buttons = app.world().resource::<BarUse>().buttons;
            let item_actions = app.world().resource::<Outgoing>().0.clone();

            sim::probe::check(
                power_buttons == 0
                    && power_actions.is_empty()
                    && item_buttons == 0
                    && item_actions.is_empty(),
                format!(
                    "power=({power_buttons}, {power_actions:?}) \
                     item=({item_buttons}, {item_actions:?})"
                ),
            )
        },
    ));

    // reset_action_hud_state clears Wheel, Picking, and their mirrors on mode and scene change.
    checks.push((
        "reset_action_hud_state clears Wheel, Picking, and mirrors on mode and scene change",
        {
            let dirty = |app: &mut App| {
                *app.world_mut().resource_mut::<wheel_view::Wheel>() = wheel_view::Wheel::opened();
                app.world_mut().resource_mut::<ActionWheelState>().open = true;
                app.world_mut().resource_mut::<pick_view::Picking>().say(
                    pick_view::LabelOn::Feat,
                    b"test".to_vec(),
                    1.0,
                );
                app.world_mut().resource_mut::<ActionPickState>().holding = true;
            };
            let clean = |app: &App| {
                !app.world().resource::<wheel_view::Wheel>().open
                    && !app.world().resource::<ActionWheelState>().open
                    && app
                        .world()
                        .resource::<pick_view::Picking>()
                        .label(1.0)
                        .is_none()
                    && !app.world().resource::<ActionPickState>().holding
            };

            let mut app = App::new();
            app.insert_resource(ModeGeneration::default())
                .insert_resource(wheel_view::Wheel::default())
                .insert_resource(ActionWheelState::default())
                .insert_resource(pick_view::Picking::default())
                .insert_resource(ActionPickState::default())
                .add_systems(Update, reset_action_hud_state);

            dirty(&mut app);
            app.world_mut()
                .resource_mut::<ModeGeneration>()
                .mode_changed = true;
            app.update();
            let on_mode = clean(&app);

            dirty(&mut app);
            {
                let mut mode_gen = app.world_mut().resource_mut::<ModeGeneration>();
                mode_gen.mode_changed = false;
                mode_gen.scene_changed = true;
            }
            app.update();
            let on_scene = clean(&app);

            sim::probe::check(
                on_mode && on_scene,
                format!("on_mode={on_mode} on_scene={on_scene}"),
            )
        },
    ));

    checks
}
