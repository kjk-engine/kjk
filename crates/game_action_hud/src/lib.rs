//! Real-time action combat views and HUD plugins for `kjk`.
//!
//! `game` never depends on this crate. `launcher` adds [`ActionHudPlugin`] when
//! the `combat-action` Cargo feature is enabled.

use bevy::prelude::*;

pub mod aim_assist;
pub mod aim_fx;
pub mod bar_hud;
pub mod bar_setup_view;
pub mod bar_view;
pub mod block_reticle_view;
pub mod block_verdict;
pub mod duel_view;
pub mod feat_view;
pub mod grip_view;
pub mod hitmarker_view;
pub mod lock_on;
pub mod pick_view;
pub mod reticle_view;
pub mod wheel_view;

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
        ));
    }
}

/// Headless Bevy probes verifying capability gates on `wheel_view::steer` and
/// `bar_view::use_bar` when Classic mode replaces `force.cast` and
/// `items.combat` (`approved_tests::phase5_9c_client_mode_reset`).
#[cfg(feature = "probes")]
pub fn mode_gate_probes() -> sim::probe::Checks {
    use std::sync::Arc;

    use kjk_game::combat_modes::CombatModeIds;
    use kjk_game::hud_api::{
        Actions, ActiveModeCapabilities, BarUse, KeyAction, Outgoing, OwnSeat, PresentedSnapshot,
        SceneSwap,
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
            let wheel = wheel_view::Wheel {
                open: true,
                ..wheel_view::Wheel::default()
            };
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
                    body: None,
                    level: sim::Level::arena(),
                    scene: false,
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

    checks
}
