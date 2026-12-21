//! Universe-global campaign state (`PR 4.0a`).
//!
//! [`CampaignState`] owns every piece of simulation state that survives across
//! cell activations, demotions, and `StartNewModule` barriers — cleanly
//! separated from per-cell [`crate::CellWorld`] ECS entities and spatial state.
//!
//! In `UniverseMode::SingleCell`, `CampaignState` is extracted from and applied
//! to the active cell with zero encoding changes and zero `SIM_HASH` drift.
//! In `UniverseMode::MultiCell` (`PR 4.1a+`), [`crate::Universe`] holds the
//! single authoritative `CampaignState` and coordinates all active cells around
//! it via `CampaignOverlay` and ordered `CampaignIntent` op-logs.

use std::sync::Arc;

use crate::input::Seat;
use bevy_ecs::prelude::World;
use sim_core::cold_cx::DeferredModEvent;
use sim_world::components::ComponentSection;
use sim_world::mod_state::{DamageTaken, SeatsHeld};
use sim_world::modes::{ActiveSimModes, PendingModeSwitch};
use sim_world::party::PartyState;
use sim_world::{Clock, NextId, Rules, SharedSections};

use crate::combat::damage::Taken;
use crate::combat::saber::SaberRules;
use crate::components::ModComponentTables;
use crate::fog::Explored;
use crate::kv::{DeferredModEvents, ModKvStore};
use crate::persona::Persona;
use crate::script::CampaignScriptState;
use crate::snapshot::{Kept as KeptDriver, ModPause, Progress, ReadyCheck, Stash};
use crate::world::cheats::Cheats;
use crate::world::drivers::Kept;
use crate::world::falls::Lost;
use crate::world::sim_v7::ModPauseState;
use crate::world::{CheatState, Module, NextCell, Personas, Progressed, scripts::Scripts};

/// Universe-global campaign state partitioned out of [`crate::SimWorld`] (`PR 4.0a`).
#[derive(Clone)]
pub struct CampaignState {
    pub clock: Clock,
    pub next_id: u32,
    pub next_cell: u32,
    pub seats_held: u8,
    pub personas: Arc<Vec<Persona>>,
    pub progress: Arc<Progress>,
    pub kept: Vec<KeptDriver>,
    pub saber_rules: SaberRules,
    pub targeted_blocks: bool,
    pub damage_taken: Taken,
    pub cheats: Cheats,
    pub active_sim_modes: Vec<u16>,
    pub mode_epoch: u32,
    pub pending_mode_switch: Option<PendingModeSwitch>,
    pub deferred_mod_events: Vec<DeferredModEvent>,
    pub paused_by: Option<Seat>,
    pub ready: Option<ReadyCheck>,
    pub zero_dt: bool,
    pub mod_pause: Option<ModPause>,
    pub lost: Option<u64>,
    pub explored: Arc<Vec<Explored>>,
    pub video_effect: Option<u16>,
    /// Legacy single-cell stashed modules (unified with `scripts.left` in PR 4.1c / Seam 5).
    pub stash: Stash,
    pub mod_kv: ModKvStore,
    /// `ComponentLifetime::Game` mod component tables (`AllPeers`, `AuthorityOnly`).
    pub game_components_all: SharedSections<ComponentSection>,
    pub game_components_authority: SharedSections<ComponentSection>,
    /// Universe-global partition of `script::State`.
    pub scripts: CampaignScriptState,
}

impl CampaignState {
    /// Extracts the universe-global [`CampaignState`] from a live ECS [`World`].
    pub(crate) fn extract_from_world(world: &World) -> Self {
        let clock = *world.resource::<Clock>();
        let next_id = world.resource::<NextId>().0;
        let next_cell = world.resource::<NextCell>().0;
        let seats_held = world.resource::<SeatsHeld>().0;
        let personas = Arc::clone(&world.resource::<Personas>().0);
        let progress = Arc::clone(&world.resource::<Progressed>().0);
        let kept = world.resource::<Kept>().0.clone();
        let rules = world.resource::<Rules>();
        let saber_rules = rules.0;
        let targeted_blocks = rules.1;
        let damage_taken = world.resource::<DamageTaken>().0;
        let cheats = world.resource::<CheatState>().0;
        let modes = world.resource::<ActiveSimModes>();
        let active_sim_modes = modes.active.clone();
        let mode_epoch = modes.epoch;
        let pending_mode_switch = modes.pending;
        let deferred_mod_events = world.resource::<DeferredModEvents>().0.clone();
        let party_state = world.resource::<PartyState>();
        let paused_by = party_state.paused_by;
        let ready = party_state.ready.clone();
        let zero_dt = party_state.zero_dt;
        let mod_pause = world.resource::<ModPauseState>().to_snapshot();
        let lost = world.resource::<Lost>().0;
        let module = world.resource::<Module>();
        let explored = Arc::clone(&module.explored);
        let video_effect = module.video_effect;
        let stash = module.stash.clone();
        let mod_kv = world.resource::<ModKvStore>().clone();
        let (game_all, game_auth) = world.resource::<ModComponentTables>().to_game_sections();
        let (scripts, _cell_scripts) = world
            .resource::<Scripts>()
            .state
            .clone()
            .split_campaign_cell();

        Self {
            clock,
            next_id,
            next_cell,
            seats_held,
            personas,
            progress,
            kept,
            saber_rules,
            targeted_blocks,
            damage_taken,
            cheats,
            active_sim_modes,
            mode_epoch,
            pending_mode_switch,
            deferred_mod_events,
            paused_by,
            ready,
            zero_dt,
            mod_pause,
            lost,
            explored,
            video_effect,
            stash,
            mod_kv,
            game_components_all: SharedSections::from_vec(game_all),
            game_components_authority: SharedSections::from_vec(game_auth),
            scripts,
        }
    }

    /// Applies this universe-global [`CampaignState`] onto a live ECS [`World`],
    /// leaving all cell-local ECS entities, spatial tables, and `CellScriptState`
    /// intact.
    pub(crate) fn apply_to_world(&self, world: &mut World) {
        *world.resource_mut::<Clock>() = self.clock;
        // Preserve each cell's leased `NextId` block (`B3`): never overwrite it with
        // the campaign-wide high-water mark when syncing campaign state!
        world.resource_mut::<NextCell>().0 = self.next_cell;
        world.resource_mut::<SeatsHeld>().0 = self.seats_held;
        world.resource_mut::<Personas>().0 = Arc::clone(&self.personas);
        world.resource_mut::<Progressed>().0 = Arc::clone(&self.progress);
        world.resource_mut::<Kept>().0 = self.kept.clone();
        {
            let mut rules = world.resource_mut::<Rules>();
            rules.0 = self.saber_rules;
            rules.1 = self.targeted_blocks;
        }
        world.resource_mut::<DamageTaken>().0 = self.damage_taken;
        world.resource_mut::<CheatState>().0 = self.cheats;
        {
            let sim_modes = world.resource::<crate::hooks::Hooks>().sim_modes.clone();
            let mut modes = world.resource_mut::<ActiveSimModes>();
            modes.active = self.active_sim_modes.clone();
            modes.epoch = self.mode_epoch;
            modes.pending = self.pending_mode_switch;
            modes.refresh(&sim_modes);
        }
        world.resource_mut::<DeferredModEvents>().0 = self.deferred_mod_events.clone();
        {
            let mut party_state = world.resource_mut::<PartyState>();
            party_state.paused_by = self.paused_by;
            party_state.ready = self.ready.clone();
            party_state.zero_dt = self.zero_dt;
        }
        *world.resource_mut::<ModPauseState>() = ModPauseState::from_snapshot(self.mod_pause);
        world.resource_mut::<Lost>().0 = self.lost;
        {
            let mut module = world.resource_mut::<Module>();
            module.explored = Arc::clone(&self.explored);
            module.video_effect = self.video_effect;
            module.stash = self.stash.clone();
        }
        *world.resource_mut::<ModKvStore>() = self.mod_kv.clone();
        world
            .resource_mut::<ModComponentTables>()
            .replace_game_sections(&self.game_components_all, &self.game_components_authority);
        {
            let mut scripts = world.resource_mut::<Scripts>();
            // B1 (Opus review): preserve each cell's leased script ID counters
            // (`next_item`, `next_effect`, `next`) just like `NextId` so syncing
            // campaign globals never rewinds a cell's disjoint ID lease!
            let saved_next_item = scripts.state.next_item;
            let saved_next_effect = scripts.state.next_effect;
            let saved_next = scripts.state.next;
            let (_old_campaign, cell_scripts) =
                std::mem::take(&mut scripts.state).split_campaign_cell();
            scripts.state =
                crate::script::State::join_campaign_cell(self.scripts.clone(), cell_scripts);
            scripts.state.next_item = saved_next_item;
            scripts.state.next_effect = saved_next_effect;
            scripts.state.next = saved_next;
        }
    }
}
