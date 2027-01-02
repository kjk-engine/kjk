//! A world made, restored from a snapshot, and taken as one: what every
//! change to the snapshot's format touches.

use super::stages::staged;
use super::*;
use crate::combat::sheet::SheetSimExt as _;
use crate::hooks::Hooks;
use crate::visitors::Visitors;
use bevy_ecs::query::Allow;
use bevy_ecs::schedule::ScheduleConfigs;
use bevy_ecs::system::ScheduleSystem;
use sim_core::CellIds;
use sim_core::campaign::{AbsentRule, DefeatRule};
use sim_world::craft::CraftBody;
use sim_world::party::Pauses;
use sim_world::{Absence, Absent, Silent};

pub(super) type EntityRow = (
    &'static Id,
    Option<&'static Motion>,
    Option<&'static Player>,
    Option<&'static Avatar>,
    Option<&'static Wanderer>,
    Option<&'static Lifetime>,
    Option<&'static Object>,
    Option<&'static Placed>,
    Option<&'static Fighting>,
    Option<&'static PlayerSheet>,
    Option<&'static Bolt>,
    Option<&'static Benched>,
    Option<&'static CraftBody>,
);

/// An entity's state as plain values at `time_ms`. Inlined, so that a list of
/// them is made in place: a state is more than 5 KB.
#[inline(always)]
pub(super) fn entity_state(
    row: bevy_ecs::query::QueryItem<'_, '_, EntityRow>,
    time_ms: u64,
) -> EntityState {
    let (
        id,
        motion,
        player,
        avatar,
        wanderer,
        life,
        object,
        placed,
        fighting,
        sheet,
        bolt,
        benched,
        craft,
    ) = row;
    let player = player.map(|player| player.0);
    let (position, velocity) = match (&player, motion, placed, bolt) {
        (Some(player), ..) => (scale(player.origin, UNIT), scale(player.velocity, UNIT)),
        (None, Some(motion), ..) => (motion.position, motion.velocity),
        (None, None, Some(placed), _) => (placed.0, [0.0; 3]),
        (None, None, None, Some(bolt)) => (
            scale(bolt.0.at(time_ms), UNIT),
            scale(bolt.0.velocity, UNIT),
        ),
        (None, None, None, None) => craft.map_or(([0.0; 3], [0.0; 3]), |craft| {
            (craft.body.pos.metres_f32(), craft.body.vel)
        }),
    };
    EntityState {
        id: id.0,
        // A driven companion stays its object (its driver is
        // in its mind); a benched character its seat's avatar.
        kind: match (avatar.map(|a| a.0).or(benched.map(|b| b.0)), object, bolt) {
            (_, Some(object), _) => Kind::Object(object.kind, object.index),
            (Some(seat), None, _) => Kind::Avatar(seat),
            (None, None, Some(_)) => Kind::Missile,
            (None, None, None) if craft.is_some() => Kind::Craft,
            (None, None, None) => Kind::Wanderer,
        },
        position,
        velocity,
        player,
        retarget_ms: wanderer.map_or(0, |wanderer| wanderer.retarget_ms),
        life_ms: life.map(|life| life.left_ms),
        going: life.and_then(|life| life.going),
        object: object.map(|object| object.state),
        fighter: fighting.map(|fighting| fighting.0),
        sheet: sheet.map(|sheet| sheet.0),
        missile: bolt.map(|bolt| bolt.0),
    }
}

/// Deterministic ring-spawn offset in metres for `seat` out of `total_seats`.
/// Preserves the legacy linear X spacing (`seat * 2.0`) when `total_seats <= 4`
/// so 1–4 player worlds remain bit-identical.
pub(crate) fn spawn_offset_m(seat: u8, total_seats: u8) -> [f32; 2] {
    if total_seats <= 4 {
        return [f32::from(seat) * 2.0, 0.0];
    }
    let rings: [(u8, f32); 4] = [(8, 1.1), (16, 2.2), (20, 3.0), (20, 3.8)];
    let mut base = 0u8;
    for (cap, radius) in rings {
        let end = base.saturating_add(cap);
        if seat < end {
            let idx = seat - base;
            let count = cap.min(total_seats.saturating_sub(base)).max(1);
            let angle = std::f32::consts::TAU * f32::from(idx) / f32::from(count);
            let (sin, cos) = collision::trig::sin_cos(angle);
            return [radius * cos, radius * sin];
        }
        base = end;
    }
    let idx = seat.saturating_sub(base);
    let angle =
        std::f32::consts::TAU * f32::from(idx) / f32::from(total_seats.saturating_sub(base).max(1));
    let (sin, cos) = collision::trig::sin_cos(angle);
    [4.6 * cos, 4.6 * sin]
}

/// What a new world takes from the universe it joins (`SimWorld::make`).
pub(crate) struct Underway<'a> {
    pub cell: crate::CellId,
    pub campaign: &'a crate::CampaignState,
    /// Everything the campaign has not leased yet
    /// (`CampaignIdAllocator::open`).
    pub ids: CellIds,
    /// Where its deferred orders begin.
    pub first_order: u64,
    /// Its shared and its authority stream.
    pub streams: (SimRng, SimRng),
}

impl SimWorld {
    /// A new world: the players at `config.spawn`, or in a module's level
    /// at its entry, with the module's objects. Refused with more seats
    /// than `MAX_SEATS`, or when a module's entry has no room for them.
    pub fn new(config: WorldConfig, level: Level) -> Result<Self, InstallError> {
        Self::new_with_rules(config, level, Arc::new(rules::RuleBook::defaults()))
    }

    /// A new world using a custom runtime [`rules::RuleBook`].
    pub fn new_with_rules(
        config: WorldConfig,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<Self, InstallError> {
        Self::make(config, level, rules, None)
    }

    /// A new world. One that joins a universe under way as another cell
    /// takes its time, its campaign, its random streams and its ids from there
    /// before its module comes alive, so what the module makes is right.
    pub(crate) fn make(
        config: WorldConfig,
        level: Level,
        rules: Arc<rules::RuleBook>,
        underway: Option<Underway<'_>>,
    ) -> Result<Self, InstallError> {
        if config.seats > MAX_SEATS {
            return Err(InstallError::Seat(Seat(config.seats - 1)));
        }
        let (shared, mut authority) = match &underway {
            Some(underway) => underway.streams,
            None => (SimRng::new(config.seed, 0), SimRng::new(config.seed, 1)),
        };
        let campaign = underway.as_ref().map(|underway| underway.campaign);
        // The party may have left the module in a game that had one world.
        let is_this = |left: &&crate::snapshot::Stashed| {
            let name = level.module().map(|module| module.name.as_str());
            name.is_some_and(|name| left.place.module.eq_ignore_ascii_case(name))
        };
        let left: Vec<_> = campaign.map_or_else(Vec::new, |campaign| {
            campaign.stash.iter().filter(is_this).cloned().collect()
        });
        let returns = !left.is_empty();
        let clock = campaign.map(|campaign| campaign.clock);
        let mut entities = Vec::new();
        let mut ids = NextId {
            own: (underway.as_ref()).map_or_else(Default::default, |underway| underway.ids.entity),
            shared_end: None,
        };
        // Under `Guests::Companions` only seat 0 has a player of its own.
        let players = match config.guests {
            Guests::Avatars => config.seats,
            Guests::Companions => config.seats.min(1),
        };
        for seat in 0..players {
            let [x, y, z] = config.spawn;
            let [dx, dy] = spawn_offset_m(seat, config.seats);
            let soles = [x + dx, y + dy, z];
            let Some(id) = ids.take() else {
                break;
            };
            let who = (id, Seat(seat));
            entities.push(new_player(who, soles, config.yaw, &config.sheet, &rules));
        }
        for _ in 0..config.wanderers {
            let Some(id) = ids.take() else {
                break;
            };
            entities.push(EntityState {
                id,
                kind: Kind::Wanderer,
                position: [
                    authority.range(-ARENA, ARENA),
                    authority.range(-ARENA, ARENA),
                    0.0,
                ],
                velocity: [0.0; 3],
                player: None,
                retarget_ms: 0,
                life_ms: None,
                going: None,
                object: None,
                fighter: None,
                sheet: None,
                missile: None,
            });
        }
        let start = Snapshot {
            tick: clock.map_or(0, |clock| clock.tick),
            time_ms: clock.map_or(0, |clock| clock.time_ms),
            place: None,
            entities,
            transition: None,
            stash: match returns {
                true => Stash::new(left),
                false => Stash::default(),
            },
            talk: Told::default(),
            goods: Arc::default(),
            area_sound: crate::snapshot::AreaSound::default(),
            fade: None,
            world_fade_in: crate::snapshot::WorldFadeIn::Done,
            video_effect: None,
            spawned: Arc::default(),
            visitors: Arc::default(),
            roster: None,
            progress: Arc::default(),
            personas: Arc::default(),
            lost: None,
            in_combat: false,
            paused_by: None,
            ready: None,
            kept: Vec::new(),
            absent: Vec::new(),
            leading: None,
            solo: false,
            minigame: None,
            pazaak: Vec::new(),
            explored: Arc::default(),
            visuals: Vec::new(),
            departing: Vec::new(),
            screens: Default::default(),
            remotes: Vec::new(),
            puppets: Vec::new(),
            standing: Default::default(),
            saber_rules: Default::default(),
            targeted_blocks: false,
            waiting: Vec::new(),
            damage_taken: Default::default(),
            cheats: Default::default(),
            combat_exchanges: Vec::new(),
            force_leaps: Vec::new(),
            mod_pause: None,
            world_conversations: 0,
            ai_styles: Vec::new(),
            mod_nav_goals: Vec::new(),
            mod_facing_goals: Vec::new(),
            link_crossings: Vec::new(),
            crafts: Vec::new(),
            shots: Vec::new(),
            shared,
            authority,
            ids,
            next_cell: 0,
            active_sim_modes: campaign
                .map_or_else(Vec::new, |campaign| campaign.active_sim_modes.clone()),
            mode_epoch: 0,
            pending_mode_switch: None,
            mod_components: sim_world::SharedSections::new(),
            authority_components: sim_world::SharedSections::new(),
            mod_kv: sim_world::SharedSections::new(),
            authority_kv: sim_world::SharedSections::new(),
            deferred_mod_events: Vec::new(),
            contacts: Default::default(),
            mod_data: Default::default(),
            seats_held: config.seats,
        };
        let mut reconciled = None;
        let start = if level.module.is_some() {
            let made = crate::install::assemble(
                &start,
                &level,
                None,
                None,
                &[],
                &Default::default(),
                None,
                &Default::default(),
            )?;
            reconciled = made.1;
            made.0
        } else {
            start
        };
        let mut world = SimWorld::from_snapshot_with_rules(&start, level, rules)?;
        if let Some(underway) = &underway {
            let state = &mut world.world.resource_mut::<scripts::Scripts>().state;
            state.next_item = underway.ids.item;
            state.next_effect = underway.ids.effect;
            state.next = underway.first_order;
            underway.campaign.apply_to_world(&mut world.world);
            if returns {
                world.takes_back_module();
            }
            // Those wait in the cells they happened in.
            world
                .world
                .resource_mut::<crate::kv::DeferredModEvents>()
                .0
                .clear();
        }
        let carried = world.take_scripts();
        world.enter_module(carried);
        if let Some(report) = reconciled {
            world.reconciled_with(report);
        }
        if world.level().module.is_none() {
            world.spawn_level_crafts();
        }
        if let Some(underway) = &underway {
            world.starts_as(underway.cell);
            // Entering a module closes the party's screens (`enter_module`).
            // The party did not enter this one.
            let party = &underway.campaign.scripts.party;
            let state = &mut world.world.resource_mut::<scripts::Scripts>().state;
            state.party.selection.clone_from(&party.selection);
            state.party.restrict = party.restrict;
        }
        Ok(world)
    }

    /// This world has the objects of its module from the modules left, so the campaign lets go
    /// of them. The scripts that wait there and that the game no longer has are dropped.
    fn takes_back_module(&mut self) {
        let level = self.level().clone();
        let Some(module) = level.module() else {
            return;
        };
        let mut left = self.world.resource_mut::<Module>();
        let others = (left.stash.iter())
            .filter(|left| !left.place.module.eq_ignore_ascii_case(&module.name))
            .cloned()
            .collect();
        left.stash = Stash::new(others);
        if let Some(library) = level.scripts() {
            let state = &mut self.world.resource_mut::<scripts::Scripts>().state;
            crate::reconcile::drop_stale_left_code(library, state, &module.name);
        }
    }

    /// The counters of what this world makes.
    pub(crate) fn cell_ids(&self) -> CellIds {
        let state = &self.world.resource::<scripts::Scripts>().state;
        CellIds {
            entity: self.world.resource::<NextId>().own,
            item: state.next_item,
            effect: state.next_effect,
        }
    }

    pub(crate) fn set_cell_ids(&mut self, ids: CellIds) {
        self.world.resource_mut::<NextId>().own = ids.entity;
        let state = &mut self.world.resource_mut::<scripts::Scripts>().state;
        state.next_item = ids.item;
        state.next_effect = ids.effect;
    }

    /// Makes this new world the cell `cell`: all its scripts that wait to run
    /// are that cell's.
    pub(crate) fn starts_as(&mut self, cell: crate::CellId) {
        self.set_cell_id(cell);
        let state = &mut self.world.resource_mut::<scripts::Scripts>().state;
        state.current_cell = cell;
        let origins = (state
            .pending
            .iter_mut()
            .map(|pending| &mut pending.origin_cell))
        .chain(
            state
                .delayed
                .iter_mut()
                .map(|delayed| &mut delayed.origin_cell),
        );
        for origin in origins {
            *origin = cell;
        }
    }

    /// A world in exactly the state `snapshot` describes, in `level`,
    /// which must be the level it was taken in.
    ///
    /// What the snapshot names is its module (`place`), checked here: a
    /// module's snapshot restores only in that module's level, a snapshot
    /// without one only in a level without one. Which module-less level
    /// (the arena, the course) the snapshot says nothing of; a recording
    /// or save carries that (`LevelId`), checked by whoever restores it.
    /// Refused when it holds more seats than `MAX_SEATS`, or a player or
    /// driver's seat is past them.
    pub fn from_snapshot(snapshot: &Snapshot, level: Level) -> Result<Self, InstallError> {
        Self::from_snapshot_with_rules(snapshot, level, Arc::new(rules::RuleBook::defaults()))
    }

    /// [`Self::from_snapshot`] configured with a custom runtime [`rules::RuleBook`].
    pub fn from_snapshot_with_rules(
        snapshot: &Snapshot,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<Self, InstallError> {
        Self::from_snapshot_with_visitors(snapshot, &snapshot.visitors, level, rules)
    }

    /// [`Self::from_snapshot_with_rules`] for what keeps the visitors of a cell
    /// beside its snapshot.
    pub(crate) fn from_snapshot_with_visitors(
        snapshot: &Snapshot,
        visitors: &Visitors,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<Self, InstallError> {
        let instances = validate_snapshot(snapshot, visitors, &level)?;
        let mut world = World::new();
        world.register_disabling_component::<Away>();
        world.init_resource::<MadeFaces>();
        world.init_resource::<crate::kept::KeptQueries>();
        world.init_resource::<DespawnedIds>();
        world.insert_resource(super::RuleBookRes(rules));
        let mut hooks = level.make_hooks();
        let locked_odyssey = level
            .odyssey_only()
            .then(|| hooks.lock_odyssey_modes())
            .flatten();
        let odyssey_reconcile = locked_odyssey
            .is_some_and(|idx| snapshot.tick > 0 && !snapshot.active_sim_modes.contains(&idx));
        let mut mod_components =
            crate::components::ModComponentTables::new(hooks.components.clone());
        mod_components.set_lifetimes(&hooks.component_lifetimes);
        mod_components.set_kinds(&hooks.component_kinds);
        mod_components
            .replace_from_snapshot(&snapshot.mod_components, &snapshot.authority_components);
        let needs_full_prune = !mod_components.is_empty();
        world.resource_mut::<DespawnedIds>().track = needs_full_prune;
        let mut mod_kv =
            crate::kv::ModKvStore::new(snapshot.shared.stream_seed(), hooks.kv_specs.clone())
                .with_tables(hooks.table_specs.clone());
        mod_kv.replace_from_snapshot(&snapshot.mod_kv, &snapshot.authority_kv);
        mod_kv.replace_data(&snapshot.mod_data);
        let rows_gone = mod_kv.data_mut().tables.fit();
        let deferred_mod_events =
            crate::kv::DeferredModEvents(snapshot.deferred_mod_events.clone());
        let mut mod_settings = sim_v7::ModSettings::from_defaults(&hooks.mod_settings);
        mod_settings.register_mod_ids(&hooks.mod_ids);
        install_saber_move_hooks(&mut world, &hooks);
        world.insert_resource(Pauses(hooks.session.pause));
        world.insert_resource(hooks);
        world.insert_resource(mod_settings);
        world.insert_resource(sim_v7::ModNavGoals::from_snapshot(&snapshot.mod_nav_goals));
        world.insert_resource(sim_v7::ModFacingGoals::from_snapshot(
            &snapshot.mod_facing_goals,
        ));
        world.insert_resource(ground_nav::ActiveCombatExchanges::from_snapshot(
            &snapshot.combat_exchanges,
        ));
        world.insert_resource(ground_nav::ActiveForceLeaps::from_snapshot(
            &snapshot.force_leaps,
        ));
        world.insert_resource(sim_v7::ModPauseState::from_snapshot(snapshot.mod_pause));
        world.insert_resource(mod_components);
        world.insert_resource(mod_kv);
        world.insert_resource(deferred_mod_events);
        world.insert_resource(super::mod_systems::RowsGone(rows_gone));
        world.init_resource::<super::mod_systems::SystemTallies>();
        world.init_resource::<super::craft_hooks::CraftTallies>();
        world.init_resource::<super::mod_actors::ActorTallies>();
        world.init_resource::<super::mod_sync::SyncTallies>();
        world.init_resource::<super::mod_campaign::ModRequests>();
        world.init_resource::<super::mod_factions::Worked>();
        world.init_resource::<super::mod_screens::Sent>();
        world.init_resource::<super::mod_factions::CraftAttacks>();
        world.init_resource::<crate::events::EventTallies>();
        world.init_resource::<crate::events::KeptEvents>();
        world.init_resource::<super::craft_news::CraftNews>();
        world.insert_resource(snapshot.contacts.clone());
        populate_resources(&mut world, snapshot, &level, &instances);
        let allow_hybrid = world
            .resource::<super::RuleBookRes>()
            .0
            .weapons
            .pistol
            .allow_saber_blaster;
        // Sanitize any weapon pairs that violate the active RuleBook on load
        // paths (e.g. loading a save created with `saber-blaster-stance` after
        // disabling the mod). Never runs on steady-state client rewinds.
        if !allow_hybrid && let Some(library) = level.scripts() {
            let book = Arc::clone(&world.resource::<super::RuleBookRes>().0);
            let catalog = library.items();
            let party_holders: Vec<u32> = snapshot
                .entities
                .iter()
                .filter(|e| {
                    matches!(e.kind, Kind::Avatar(_))
                        || e.fighter.is_some_and(|f| f.mind.leader.is_some())
                })
                .map(|e| e.id.0)
                .collect();
            world
                .resource_mut::<scripts::Scripts>()
                .state
                .sanitize_weapon_pairs(catalog, &book, &party_holders);
        }
        let stage_plugins = level.stage_plugins();
        world.insert_resource(combat_level(&level));
        world.insert_resource(Static(level));
        let driving = driving_seats(snapshot);
        let absent = absent_in(snapshot, world.resource::<Hooks>());
        let game = world.resource::<Static>().0.game();
        let tsl = game == crate::combat::passive::Game::Tsl;
        let classes = world
            .resource::<Static>()
            .0
            .scripts()
            .map(|library| library.classes().clone());
        let away = switch::leaves_area_with_rules(game, &world.resource::<super::RuleBookRes>().0);
        for entity in &snapshot.entities {
            let mut spawned = world.spawn(Id(entity.id));
            sync_entity(
                &mut spawned,
                entity,
                &instances,
                &snapshot.progress.careers,
                classes.as_ref(),
                (&driving, absent),
                &snapshot.link_crossings,
                tsl,
                away,
                false,
            );
            if let Some(state) = crafts::of(&snapshot.crafts, entity.id) {
                crafts::put(&mut spawned, Some(state));
            }
        }
        if odyssey_reconcile {
            modes::reconcile_odyssey_load(&mut world, snapshot.time_ms);
        }
        let schedule = build_schedule(&stage_plugins);
        let rows = world.query_filtered::<EntityRow, bevy_ecs::query::Allow<Away>>();
        let restore_rows = world.query_filtered::<RestoreRow, bevy_ecs::query::Allow<Away>>();
        let craft_rows = world.query_filtered::<crafts::CraftRow, crafts::HasCraft>();
        let chart_rows = world.query();
        let absent_rows = world.query_filtered::<AbsentRow, Allow<Away>>();
        let mut world = SimWorld {
            cell_id: crate::CellId::ROOT,
            world,
            schedule,
            rows,
            restore_rows,
            craft_rows,
            chart_rows,
            absent_rows,
            live_ids_scratch: Vec::new(),
            needs_full_prune,
        };
        world.follow_charts();
        Ok(world)
    }

    /// Builder-style setter replacing the world's runtime [`rules::RuleBook`].
    pub fn with_rules(mut self, rules: Arc<rules::RuleBook>) -> Self {
        self.set_rules(rules);
        self
    }

    /// Replaces the world's runtime [`rules::RuleBook`].
    pub fn set_rules(&mut self, rules: Arc<rules::RuleBook>) {
        self.world.insert_resource(super::RuleBookRes(rules));
    }

    /// Replaces the world's mod hooks (`crate::hooks`), outside any step. A
    /// world starts with the hooks of its level's mods (`Level::with_mods`),
    /// or with none. `restore_from` keeps the hooks it has, unless it moves
    /// the world to a level built with other mods.
    pub fn set_hooks(&mut self, mut hooks: crate::hooks::Hooks) {
        let level = &self.world.resource::<Static>().0;
        let combat_modes = level.combat_modes().clone();
        let odyssey_only = level.odyssey_only();
        hooks.merge_combat_modes(&combat_modes);
        let locked_odyssey = odyssey_only.then(|| hooks.lock_odyssey_modes()).flatten();
        let descriptors = hooks.components.clone();
        let lifetimes = hooks.component_lifetimes.clone();
        let kinds = hooks.component_kinds.clone();
        let kv_specs = hooks.kv_specs.clone();
        let table_specs = hooks.table_specs.clone();
        let mod_settings_defaults = hooks.mod_settings.clone();
        let mod_ids = hooks.mod_ids.clone();
        {
            let mut active = self.world.resource_mut::<modes::ActiveSimModes>();
            if let Some(idx) = locked_odyssey
                && let Err(at) = active.active.binary_search(&idx)
            {
                active.active.insert(at, idx);
            }
            active.refresh(&hooks.sim_modes);
        }
        install_saber_move_hooks(&mut self.world, &hooks);
        let pauses = Pauses(hooks.session.pause);
        self.world.insert_resource(pauses);
        self.world.insert_resource(hooks);
        {
            let mut settings = self.world.resource_mut::<sim_v7::ModSettings>();
            settings.apply_defaults(&mod_settings_defaults);
            settings.register_mod_ids(&mod_ids);
        }
        {
            let mut tables = self
                .world
                .resource_mut::<crate::components::ModComponentTables>();
            tables.set_descriptors(descriptors);
            tables.set_lifetimes(&lifetimes);
            tables.set_kinds(&kinds);
        }
        let mut kv = self.world.resource_mut::<crate::kv::ModKvStore>();
        kv.set_specs(kv_specs);
        kv.set_table_specs(table_specs);
    }

    /// Merges the combat mode descriptions from `registry` into the world's
    /// hooks, component tables, active modes, and settings defaults outside
    /// any step.
    pub fn set_combat_modes(&mut self, registry: &combat_api::CombatModeRegistry) {
        let odyssey_only = self.world.resource::<Static>().0.odyssey_only();
        let (
            sim_modes,
            locked_odyssey,
            descriptors,
            lifetimes,
            kinds,
            mod_settings_defaults,
            mod_ids,
        ) = {
            let mut hooks = self.world.resource_mut::<crate::hooks::Hooks>();
            hooks.merge_combat_modes(registry);
            let locked_odyssey = odyssey_only.then(|| hooks.lock_odyssey_modes()).flatten();
            (
                hooks.sim_modes.clone(),
                locked_odyssey,
                hooks.components.clone(),
                hooks.component_lifetimes.clone(),
                hooks.component_kinds.clone(),
                hooks.mod_settings.clone(),
                hooks.mod_ids.clone(),
            )
        };
        {
            let mut active = self.world.resource_mut::<modes::ActiveSimModes>();
            if let Some(idx) = locked_odyssey
                && let Err(at) = active.active.binary_search(&idx)
            {
                active.active.insert(at, idx);
            }
            active.refresh(&sim_modes);
        }
        {
            let mut settings = self.world.resource_mut::<sim_v7::ModSettings>();
            settings.apply_defaults(&mod_settings_defaults);
            settings.register_mod_ids(&mod_ids);
        }
        {
            let mut tables = self
                .world
                .resource_mut::<crate::components::ModComponentTables>();
            tables.set_descriptors(descriptors);
            tables.set_lifetimes(&lifetimes);
            tables.set_kinds(&kinds);
        }
    }

    /// Applies the post-save-load module reset (`Part 1.9` and `Part 5.3`).
    ///
    /// Called only by save-load entry points (`Story::restore` and
    /// `Save::world_with_policy`), never by `from_snapshot_with_rules`,
    /// `restore_from`, late join, resync, rollback, or replays:
    /// - Drops every mod component row whose lifetime is `area`.
    /// - Closes the screens of mods, because no player sees one after a load.
    /// - While `rules.kotor` is replaced, ends any active pause and clears
    ///   `ModPauseState`. Real-time mode leaves any saved pause intact.
    pub fn after_save_load(&mut self) {
        self.world
            .resource_mut::<crate::components::ModComponentTables>()
            .drop_area_rows();
        super::mod_screens::close_all(&mut self.world);
        if self
            .active_sim_modes()
            .replaced(crate::hooks::ModeCaps::RULES_KOTOR)
        {
            let mut party = self.world.resource_mut::<party::PartyState>();
            party.paused_by = None;
            party.ready = None;
            *self.world.resource_mut::<sim_v7::ModPauseState>() = sim_v7::ModPauseState::default();
        }
    }

    /// Runtime typed mod settings (`[settings.<key>]`, PR 5.2).
    pub fn mod_settings(&self) -> &sim_v7::ModSettings {
        self.world.resource::<sim_v7::ModSettings>()
    }

    /// Mutable access to runtime typed mod settings, outside any step (PR 5.2).
    pub fn mod_settings_mut(&mut self) -> &mut sim_v7::ModSettings {
        self.world
            .resource_mut::<sim_v7::ModSettings>()
            .into_inner()
    }

    /// Drains structured combat log entries emitted by `SimCmd::EmitCombatLog` (PR 5.2).
    pub fn take_mod_combat_logs(&mut self) -> Vec<sim_core::hooks::ModCombatLogEntry> {
        std::mem::take(&mut self.world.resource_mut::<sim_v7::ModCombatLogBuffer>().0)
    }

    /// Drains structured floating feedback events emitted by `SimCmd::EmitFloatingFeedback` (PR 5.2).
    pub fn take_mod_floating_feedback(&mut self) -> Vec<sim_core::hooks::ModFloatingFeedbackEntry> {
        std::mem::take(
            &mut self
                .world
                .resource_mut::<sim_v7::ModFloatingFeedbackBuffer>()
                .0,
        )
    }

    /// Drains combat choreography exchanges emitted by `SimCmd::PlayCombatExchange` (PR 5.2).
    pub fn take_mod_exchanges(&mut self) -> Vec<sim_core::hooks::ModCombatExchangeEntry> {
        std::mem::take(
            &mut self
                .world
                .resource_mut::<sim_v7::ModCombatExchangeBuffer>()
                .0,
        )
    }

    /// Reason tag of the latest active mod-requested pause (`SimCmd::RequestPause`), if any.
    pub fn mod_pause_reason(&self) -> Option<u16> {
        self.world.resource::<party::PartyState>().paused_by?;
        self.world.resource::<sim_v7::ModPauseState>().reason_tag
    }

    /// The world's mod component tables (Phase 2B.3).
    pub fn mod_components(&self) -> &crate::components::ModComponentTables {
        self.world
            .resource::<crate::components::ModComponentTables>()
    }

    /// Mutable access to the world's mod component tables, outside any step.
    pub fn mod_components_mut(&mut self) -> &mut crate::components::ModComponentTables {
        self.needs_full_prune = true;
        self.world
            .resource_mut::<crate::components::ModComponentTables>()
            .into_inner()
    }

    /// The world's unified mod KV store and per-mod RNG state (PR 4.3).
    pub fn mod_kv(&self) -> &crate::kv::ModKvStore {
        self.world.resource::<crate::kv::ModKvStore>()
    }

    /// Mutable access to the world's unified mod KV store, outside any step.
    pub fn mod_kv_mut(&mut self) -> &mut crate::kv::ModKvStore {
        self.world
            .resource_mut::<crate::kv::ModKvStore>()
            .into_inner()
    }

    /// Authority-only deferred mod events waiting for subsequent ticks (PR 4.3 / 4.5).
    pub fn deferred_mod_events(&self) -> &[sim_core::cold_cx::DeferredModEvent] {
        &self.world.resource::<crate::kv::DeferredModEvents>().0
    }

    /// Mutable access to authority-only deferred mod events, outside any step.
    pub fn deferred_mod_events_mut(&mut self) -> &mut Vec<sim_core::cold_cx::DeferredModEvent> {
        &mut self
            .world
            .resource_mut::<crate::kv::DeferredModEvents>()
            .into_inner()
            .0
    }

    /// Sim-affecting mod manifest records to embed when saving this world (PR 4.3).
    pub fn saved_mods(&self) -> Vec<sim_core::cold_cx::SavedModRecord> {
        self.world
            .resource::<crate::hooks::Hooks>()
            .mod_records
            .clone()
    }

    /// Executes `f` inside an atomic [`sim_core::cold_cx::ColdCx`] savepoint
    /// over this world's live `ModKvStore`, `ModComponentTables`, and
    /// `DeferredModEvents`. If `f` returns `Err` (or drops without returning
    /// `Ok`), every mutation is rolled back cleanly.
    pub fn run_cold_tx<T, E>(
        &mut self,
        mod_id: &str,
        mod_index: u32,
        priority: i32,
        read_only: bool,
        f: impl FnOnce(&mut sim_core::cold_cx::ColdCx<'_>) -> Result<T, E>,
    ) -> Result<(T, Vec<sim_core::hooks::PendingModNotice>), E> {
        let mut kv = self
            .world
            .remove_resource::<crate::kv::ModKvStore>()
            .expect("ModKvStore resource missing");
        let mut components = self
            .world
            .remove_resource::<crate::components::ModComponentTables>()
            .expect("ModComponentTables resource missing");
        let mut events_res = self
            .world
            .remove_resource::<crate::kv::DeferredModEvents>()
            .expect("DeferredModEvents resource missing");
        let mut notices = Vec::new();
        let outcome = {
            let mut backend = crate::kv::WorldColdBackend {
                kv: &mut kv,
                components: &mut components,
                events: &mut events_res.0,
                notices: &mut notices,
            };
            let mut cx = sim_core::cold_cx::ColdCx::new(
                mod_id,
                mod_index,
                priority,
                read_only,
                &mut backend,
            );
            match f(&mut cx) {
                Ok(val) => {
                    cx.commit();
                    Ok(val)
                }
                Err(err) => {
                    cx.rollback();
                    Err(err)
                }
            }
        };
        if !components.is_empty() {
            self.needs_full_prune = true;
        }
        self.world.insert_resource(kv);
        self.world.insert_resource(components);
        self.world.insert_resource(events_res);
        outcome.map(|val| (val, notices))
    }

    /// How many events each mod received, dropped and failed at, by its index.
    pub fn event_tallies(&self) -> &crate::events::EventTallies {
        self.world.resource::<crate::events::EventTallies>()
    }

    /// What the code of each mod cost since the world was made, and how many events it
    /// received, in the order of the mods.
    pub fn mod_costs(&self) -> Vec<crate::events::ModCost> {
        self.mod_costs_beside(&mut std::collections::BTreeSet::new())
    }

    /// As [`Self::mod_costs`], without the meters in `counted`, and adds its own to them. The
    /// handling models of vehicles have one meter for all the cells of a universe.
    pub(crate) fn mod_costs_beside(
        &self,
        counted: &mut std::collections::BTreeSet<*const sim_core::costs::Meter>,
    ) -> Vec<crate::events::ModCost> {
        let (hooks, tallies) = (self.hooks(), self.event_tallies());
        let level = self.level();
        let models = level.vehicles().costs();
        let systems = &(self.world)
            .resource::<super::mod_systems::SystemTallies>()
            .0;
        let vehicles = &(self.world)
            .resource::<super::craft_hooks::CraftTallies>()
            .0;
        let characters = &(self.world).resource::<super::mod_actors::ActorTallies>().0;
        let synced = &(self.world).resource::<super::mod_sync::SyncTallies>().mods;
        let mods = hooks.mod_ids.iter().map(|(index, id)| {
            let own = hooks.costs.get(index);
            let of_models = models.iter().filter(|model| model.mod_index == *index);
            let meters: Vec<_> = own
                .into_iter()
                .chain(of_models.map(|model| &model.meter))
                .filter(|meter| counted.insert(std::sync::Arc::as_ptr(meter)))
                .collect();
            let mut heavy = sim_core::costs::Heavy::new();
            for meter in &meters {
                sim_core::costs::join_heavy(&mut heavy, meter.heavy());
            }
            crate::events::ModCost {
                mod_index: *index,
                mod_id: id.clone(),
                cost: meters.iter().map(|meter| meter.read()).sum(),
                heavy,
                events: tallies
                    .0
                    .get(index)
                    .cloned()
                    .unwrap_or_else(Default::default),
                system: (systems.iter().find(|(of, _)| of == index))
                    .map(|(_, tally)| tally.clone())
                    .unwrap_or_else(Default::default),
                vehicles: vehicles
                    .get(index)
                    .cloned()
                    .unwrap_or_else(Default::default),
                characters: characters
                    .get(index)
                    .cloned()
                    .unwrap_or_else(Default::default),
                synced: synced.get(index).cloned().unwrap_or_else(Default::default),
            }
        });
        mods.collect()
    }

    /// Keeps every event of the following ticks for `take_mod_events`, or stops it. A host in
    /// native code reads the events so. No filter and no limit of the mods counts for them.
    pub fn keep_mod_events(&mut self, on: bool) {
        self.world.resource_mut::<crate::events::KeptEvents>().0 = on.then(Vec::new);
        self.world.resource_mut::<scripts::Scripts>().is_watched = on;
    }

    /// The events since the last call. Those of the engine in one tick come first, in the order in
    /// which they happened, and then those of the mods. A host that keeps events should take them
    /// every tick.
    pub fn take_mod_events(&mut self) -> Vec<sim_core::cold_cx::DeferredModEvent> {
        let mut kept = self.world.resource_mut::<crate::events::KeptEvents>();
        kept.0.as_mut().map(std::mem::take).unwrap_or_else(Vec::new)
    }

    /// The rows of campaign tables that this world lost when it was made, because a table's
    /// form had changed and the mod did not convert them: the mod, the table and how many.
    pub fn rows_gone(&self) -> &[(String, String, u32)] {
        &self.world.resource::<super::mod_systems::RowsGone>().0
    }

    /// The trades of mods that wait for the project's approver, by the numbers that
    /// `Action::AnswerTrade` names.
    pub fn held_trades(&self) -> &std::collections::BTreeMap<u64, crate::script::mods::HeldTrade> {
        &self.script_state().mods.trades
    }

    /// The world's mod hooks.
    pub fn hooks(&self) -> &crate::hooks::Hooks {
        self.world.resource::<crate::hooks::Hooks>()
    }

    /// The switchable `[sim]` mods turned on, and the built-in stages the
    /// active `[sim]` mods replace (PR 5.1).
    pub fn active_sim_modes(&self) -> &modes::ActiveSimModes {
        self.world.resource::<modes::ActiveSimModes>()
    }

    /// Queues a blow that a `[sim]` mod resolved itself (PR 5.1): `attacker`
    /// strikes `target` with `blow`. It lands in the next step that runs, on
    /// the authority, before that step's own hits, through the same damage
    /// pipeline as every other blow (`hurt`). A client's predicted step
    /// drops it, as it drops every hit.
    pub fn queue_pre_resolved(
        &mut self,
        attacker: SimId,
        target: SimId,
        blow: crate::combat::PreResolved,
    ) {
        self.world.resource_mut::<Hits>().0.push(Hit {
            attacker,
            target,
            source: Source::PreResolved(blow),
            point: None,
            direction: None,
        });
    }

    /// The runtime [`rules::RuleBook`] bound to this world, shared.
    pub fn rule_book(&self) -> Arc<rules::RuleBook> {
        Arc::clone(&self.world.resource::<super::RuleBookRes>().0)
    }

    /// The runtime [`rules::RuleBook`] bound to this world.
    pub fn rules(&self) -> &rules::RuleBook {
        &self.world.resource::<super::RuleBookRes>().0
    }

    /// Rebuilds the world in place from `snapshot` in `level`, reusing the
    /// allocated ECS `World`, compiled `Schedule`, and query state.
    ///
    /// The world's hooks change exactly when the level's mods change. When
    /// `level` was built with other mods than the world's current level
    /// (`Level::same_mods`), the world takes the hooks of `level`'s mods, or
    /// no hooks when `level` has no mods. When both levels have the same
    /// mods, or both have none, the world keeps the hooks it has, including
    /// hooks a caller set with `set_hooks`.
    ///
    /// The world keeps what it knows of those who came and left, which is more
    /// than the visitors of `snapshot`, when it has the same objects as
    /// `snapshot`.
    pub fn restore_from(&mut self, snapshot: &Snapshot, level: &Level) -> Result<(), InstallError> {
        let now = &self.world.resource::<Module>().instances;
        let own = now.visitors();
        let same_objects = || {
            Arc::ptr_eq(&self.level().placed, &level.placed)
                && now.made() == snapshot.spawned.as_slice()
                && own.have_all_of(&snapshot.visitors)
        };
        let known = (!own.is_empty() && same_objects())
            .then(|| validate_snapshot(snapshot, &own, level).ok())
            .flatten();
        let instances = match known {
            Some(instances) => instances,
            None => validate_snapshot(snapshot, &snapshot.visitors, level)?,
        };
        self.restore_with(snapshot, level, &instances);
        Ok(())
    }

    /// [`Self::restore_from`] with the table of the area's objects at hand. A
    /// character that came from another cell keeps its facts in it, also when
    /// `level` has no template for it.
    pub(super) fn restore_with(
        &mut self,
        snapshot: &Snapshot,
        level: &Level,
        instances: &Instances,
    ) {
        let current = &self.world.resource::<Static>().0;
        let same_mods = current.same_mods(level);
        let same_combat_modes =
            current.same_combat_modes(level) && current.odyssey_only() == level.odyssey_only();
        let same_stage_plugins = current.same_stage_plugins(level);
        let same_level = (current.name(), current.digest()) == (level.name(), level.digest())
            && Arc::ptr_eq(&current.placed, &level.placed)
            && same_mods
            && same_combat_modes
            && same_stage_plugins;
        let preserve_faces = same_level
            && Arc::ptr_eq(
                self.world.resource::<Module>().instances.made_shared(),
                &snapshot.spawned,
            );
        if !same_level {
            *self.world.resource_mut::<sim_world::CombatLevel>() = combat_level(level);
            *self.world.resource_mut::<Static>() = Static(level.clone());
        }
        if !same_stage_plugins {
            // A fresh `from_snapshot` with `level` would build its schedule
            // from these plugins, so the restored world must too.
            self.schedule = build_schedule(&level.stage_plugins());
        }
        if !same_mods || !same_stage_plugins {
            let mut hooks = level.make_hooks();
            if level.odyssey_only() {
                hooks.lock_odyssey_modes();
            }
            let descriptors = hooks.components.clone();
            let lifetimes = hooks.component_lifetimes.clone();
            let kinds = hooks.component_kinds.clone();
            let kv_specs = hooks.kv_specs.clone();
            let table_specs = hooks.table_specs.clone();
            let mut mod_settings = sim_v7::ModSettings::from_defaults(&hooks.mod_settings);
            mod_settings.register_mod_ids(&hooks.mod_ids);
            install_saber_move_hooks(&mut self.world, &hooks);
            self.world.insert_resource::<crate::hooks::Hooks>(hooks);
            self.world.insert_resource(mod_settings);
            {
                let mut tables = self
                    .world
                    .resource_mut::<crate::components::ModComponentTables>();
                tables.set_descriptors(descriptors);
                tables.set_lifetimes(&lifetimes);
                tables.set_kinds(&kinds);
            }
            let mut kv = self.world.resource_mut::<crate::kv::ModKvStore>();
            kv.set_specs(kv_specs);
            kv.set_table_specs(table_specs);
        } else if !same_combat_modes {
            let (descriptors, lifetimes, kinds, mod_settings_defaults, mod_ids) = {
                let mut hooks = self.world.resource_mut::<crate::hooks::Hooks>();
                hooks.merge_combat_modes(level.combat_modes());
                if level.odyssey_only() {
                    hooks.lock_odyssey_modes();
                }
                (
                    hooks.components.clone(),
                    hooks.component_lifetimes.clone(),
                    hooks.component_kinds.clone(),
                    hooks.mod_settings.clone(),
                    hooks.mod_ids.clone(),
                )
            };
            {
                let mut settings = self.world.resource_mut::<sim_v7::ModSettings>();
                settings.apply_defaults(&mod_settings_defaults);
                settings.register_mod_ids(&mod_ids);
            }
            {
                let mut tables = self
                    .world
                    .resource_mut::<crate::components::ModComponentTables>();
                tables.set_descriptors(descriptors);
                tables.set_lifetimes(&lifetimes);
                tables.set_kinds(&kinds);
            }
        }
        self.world
            .resource_mut::<crate::components::ModComponentTables>()
            .replace_from_snapshot(&snapshot.mod_components, &snapshot.authority_components);
        {
            let mut kv = self.world.resource_mut::<crate::kv::ModKvStore>();
            kv.set_world_seed(snapshot.shared.stream_seed());
            if !kv.is_empty() || !snapshot.mod_kv.is_empty() || !snapshot.authority_kv.is_empty() {
                kv.replace_from_snapshot(&snapshot.mod_kv, &snapshot.authority_kv);
            }
            if *kv.data() != snapshot.mod_data {
                kv.replace_data(&snapshot.mod_data);
            }
        }
        {
            let mut ev = self.world.resource_mut::<crate::kv::DeferredModEvents>();
            if !ev.0.is_empty() || !snapshot.deferred_mod_events.is_empty() {
                ev.0.clear();
                ev.0.extend(snapshot.deferred_mod_events.iter().cloned());
            }
        }
        *(self.world).resource_mut::<sim_world::contacts::Contacts>() = snapshot.contacts.clone();
        self.needs_full_prune = !self
            .world
            .resource::<crate::components::ModComponentTables>()
            .is_empty();
        if !preserve_faces {
            *self.world.resource_mut::<MadeFaces>() = MadeFaces::default();
        }
        populate_resources(&mut self.world, snapshot, level, instances);

        let mut target_ids: Vec<SimId> = snapshot.entities.iter().map(|e| e.id).collect();
        target_ids.sort_unstable();
        let mut existing: Vec<(SimId, Entity, u8)> = self
            .restore_rows
            .iter(&self.world)
            .map(|(ent, id, obj, bolt, wand, craft)| {
                let tag = if obj.is_some() {
                    2
                } else if bolt.is_some() {
                    3
                } else if wand.is_some() {
                    1
                } else if craft.is_some() {
                    4
                } else {
                    0
                };
                (id.0, ent, tag)
            })
            .collect();
        existing.sort_unstable_by_key(|(id, ..)| *id);

        let mut keep = Vec::with_capacity(existing.len());
        let mut remove = Vec::new();
        for &(id, ent, tag) in &existing {
            if target_ids.binary_search(&id).is_ok() {
                keep.push((id, ent, tag));
            } else {
                remove.push(ent);
            }
        }
        for ent in remove {
            self.world.despawn(ent);
        }

        let driving = driving_seats(snapshot);
        let absent = absent_in(snapshot, self.world.resource::<Hooks>());
        let game = self.world.resource::<Static>().0.game();
        let tsl = game == crate::combat::passive::Game::Tsl;
        let allow_hybrid = self.rules().weapons.pistol.allow_saber_blaster;
        let away = switch::leaves_area_with_rules(game, self.rules());
        let mut any_hybrid_sheet = false;
        for entity in &snapshot.entities {
            if !allow_hybrid
                && entity
                    .sheet
                    .is_some_and(|s| s.hybrid_offhand_blaster().is_some())
            {
                any_hybrid_sheet = true;
            }
            let new_tag = match entity.kind {
                Kind::Avatar(_) => 0,
                Kind::Wanderer => 1,
                Kind::Object(..) => 2,
                Kind::Missile => 3,
                Kind::Craft => 4,
            };
            let matched = keep
                .binary_search_by_key(&entity.id, |(id, ..)| *id)
                .ok()
                .map(|i| keep[i]);
            let mut em = match matched {
                Some((_, ent, old_tag)) if old_tag == new_tag => self.world.entity_mut(ent),
                Some((_, ent, _)) => {
                    self.world.despawn(ent);
                    self.world.spawn(Id(entity.id))
                }
                None => self.world.spawn(Id(entity.id)),
            };
            sync_entity(
                &mut em,
                entity,
                instances,
                &snapshot.progress.careers,
                level.scripts().map(|library| library.classes()),
                (&driving, absent),
                &snapshot.link_crossings,
                tsl,
                away,
                !allow_hybrid,
            );
            crafts::put(&mut em, crafts::of(&snapshot.crafts, entity.id));
        }
        self.follow_charts();
        self.world.resource_mut::<DespawnedIds>().ids.clear();
        // Only sanitize script inventory pairs when restoring a snapshot that
        // actually carries an illegal hybrid weapon pair under the active rules
        // (zero cost on ordinary vanilla client rewinds).
        if any_hybrid_sheet && let Some(library) = level.scripts() {
            let book = self.rule_book();
            let catalog = library.items();
            let party_holders: Vec<u32> = snapshot
                .entities
                .iter()
                .filter(|e| {
                    matches!(e.kind, Kind::Avatar(_))
                        || e.fighter.is_some_and(|f| f.mind.leader.is_some())
                })
                .map(|e| e.id.0)
                .collect();
            self.world
                .resource_mut::<scripts::Scripts>()
                .state
                .sanitize_weapon_pairs(catalog, &book, &party_holders);
        }
    }

    /// The state as plain values, entities ordered by id.
    pub fn snapshot(&mut self) -> Snapshot {
        self.snapshot_in(Vec::new())
    }

    /// [`Self::snapshot`] with the memory of an older list of entities. The list of a
    /// large battle has several megabytes, and new memory for it in every tick costs more
    /// time than its content.
    pub(crate) fn snapshot_in(&mut self, mut entities: Vec<EntityState>) -> Snapshot {
        let clock = self.world.resource::<Clock>();
        let (tick, time_ms) = (clock.tick, clock.time_ms);
        let streams = self.world.resource::<Streams>();
        let (shared, authority) = (streams.shared, streams.authority);
        let ids = *self.world.resource::<NextId>();
        let next_cell = self.world.resource::<NextCell>().0;
        let seats_held = self.world.resource::<SeatsHeld>().0;
        let module = self.world.resource::<Module>();
        let (area_sound, fade, world_fade_in, video_effect) = (
            module.sound.clone(),
            module.fade,
            module.world_fade_in,
            module.video_effect,
        );
        let (place, transition, stash, spawned, visitors, roster, explored, visuals) = (
            module.place.clone(),
            module.pending.clone(),
            module.stash.clone(),
            module.instances.made_shared().clone(),
            module.instances.shown(),
            module.roster.clone(),
            module.explored.clone(),
            module.visuals.clone(),
        );
        let talk = self.world.resource::<Talking>().0.clone();
        let goods = self.world.resource::<Holding>().0.clone();
        let progress = self.world.resource::<Progressed>().0.clone();
        let personas = self.world.resource::<Personas>().0.clone();
        let minigame = self.world.resource::<minigame::Minigame>().0.clone();
        let pazaak = self.world.resource::<Tabled>().0.clone();
        let lost = self.world.resource::<falls::Lost>().0;
        let kept = self.world.resource::<drivers::Kept>().0.clone();
        let scripts = self.world.resource::<scripts::Scripts>();
        let script_state = &scripts.state;
        let leading = lent(&script_state.party);
        let solo = script_state.party.solo;
        let puppets = script_state
            .party
            .puppet_creatures()
            .map(|(_, body)| SimId(body))
            .collect();
        let standing = script_state.reputation.clone();
        let module = self
            .world
            .resource::<Static>()
            .0
            .module()
            .map(|module| &**module);
        let waiting = module
            .filter(|module| crate::script::party::at_base(&module.name))
            .map_or(Vec::new(), |_| {
                script_state.party.waiting_creatures().map(SimId).collect()
            });
        let screens = script_state.screens(module);
        let barred = script_state.transit_barred(module);
        let in_combat = self.world.resource::<InCombat>().0;
        let ai_styles = if !script_state.party.available.is_empty() {
            party_ai_styles(&script_state.party)
        } else if let Some(told) = &scripts.told_ai_styles {
            told.clone()
        } else {
            Vec::new()
        };
        let party = self.world.resource::<party::PartyState>();
        let (paused_by, ready) = (party.paused_by, party.ready.clone());
        // The rows (references) put in id order before each (large) state
        // is made; ids are unique, so an unstable sort orders them one way.
        let mut rows: Vec<_> = self.rows.iter(&self.world).collect();
        rows.sort_unstable_by_key(|row| row.0.0);
        entities.clear();
        entities.extend(rows.into_iter().map(|row| entity_state(row, time_ms)));
        let (mod_components, authority_components) = {
            let tables = self
                .world
                .resource::<crate::components::ModComponentTables>();
            if !tables.is_empty() {
                tables.to_shared_sections()
            } else {
                (
                    sim_world::SharedSections::new(),
                    sim_world::SharedSections::new(),
                )
            }
        };
        let (mod_kv, authority_kv) = {
            let kv = self.world.resource::<crate::kv::ModKvStore>();
            if !kv.is_empty() {
                kv.to_shared_sections()
            } else {
                (
                    sim_world::SharedSections::new(),
                    sim_world::SharedSections::new(),
                )
            }
        };
        let deferred_mod_events = {
            let ev = &self.world.resource::<crate::kv::DeferredModEvents>().0;
            if ev.is_empty() {
                Vec::new()
            } else {
                ev.clone()
            }
        };
        let mut snapshot = Snapshot {
            tick,
            time_ms,
            place,
            entities,
            transition,
            stash,
            talk,
            goods,
            area_sound,
            fade,
            world_fade_in,
            video_effect,
            spawned,
            visitors,
            roster,
            progress,
            personas,
            lost,
            in_combat,
            paused_by,
            ready,
            kept,
            leading,
            solo,
            minigame,
            pazaak,
            explored,
            visuals,
            departing: self.world.resource::<Leaving>().0.clone(),
            screens,
            remotes: self.world.resource::<remote::Remotes>().0.clone(),
            standing,
            puppets,
            waiting,
            saber_rules: self.world.resource::<super::Rules>().0,
            targeted_blocks: self.world.resource::<super::Rules>().1,
            damage_taken: self.world.resource::<super::DamageTaken>().0,
            cheats: self.world.resource::<super::CheatState>().0,
            combat_exchanges: self
                .world
                .resource::<ground_nav::ActiveCombatExchanges>()
                .entries
                .clone(),
            force_leaps: self
                .world
                .resource::<ground_nav::ActiveForceLeaps>()
                .to_snapshot(),
            mod_pause: self.world.resource::<sim_v7::ModPauseState>().to_snapshot(),
            world_conversations: self.world.resource::<scene::Held>().world_conversations,
            ai_styles,
            mod_nav_goals: self.world.resource::<sim_v7::ModNavGoals>().to_snapshot(),
            mod_facing_goals: self
                .world
                .resource::<sim_v7::ModFacingGoals>()
                .to_snapshot(),
            link_crossings: self
                .world
                .resource::<ground_nav::ActiveLinkCrossings>()
                .to_snapshot(),
            crafts: crafts::listed(&mut self.craft_rows, &self.world),
            absent: absent_now(&mut self.absent_rows, &self.world),
            shots: self
                .world
                .resource::<sim_world::craft::CraftShots>()
                .0
                .clone(),
            shared,
            authority,
            ids,
            next_cell,
            active_sim_modes: self
                .world
                .resource::<modes::ActiveSimModes>()
                .active
                .clone(),
            mode_epoch: self.world.resource::<modes::ActiveSimModes>().epoch,
            pending_mode_switch: self.world.resource::<modes::ActiveSimModes>().pending,
            mod_components,
            authority_components,
            mod_kv,
            authority_kv,
            deferred_mod_events,
            contacts: self
                .world
                .resource::<sim_world::contacts::Contacts>()
                .clone(),
            mod_data: (self.world.resource::<crate::kv::ModKvStore>().data()).clone(),
            seats_held,
        };
        snapshot.screens.transit.refused = snapshot.transit_refusal(barred);
        snapshot
    }

    /// The cell ID assigned to `module` (active or stashed), matching names
    /// case-insensitively.
    pub fn cell_of(&self, module: &str) -> Option<crate::snapshot::CellId> {
        let state = self.world.resource::<Module>();
        if let Some(place) = &state.place
            && place.module.eq_ignore_ascii_case(module)
        {
            return Some(place.cell);
        }
        state
            .stash
            .iter()
            .find(|stashed| stashed.place.module.eq_ignore_ascii_case(module))
            .map(|stashed| stashed.place.cell)
    }

    /// The module name that holds `cell` (active or stashed).
    pub fn module_of(&self, cell: crate::snapshot::CellId) -> Option<&str> {
        let state = self.world.resource::<Module>();
        if let Some(place) = &state.place
            && place.cell == cell
        {
            return Some(place.module.as_str());
        }
        state
            .stash
            .iter()
            .find(|stashed| stashed.place.cell == cell)
            .map(|stashed| stashed.place.module.as_str())
    }
}

/// Copies the saber-move hooks of `hooks` into the world and empties the
/// copied mod rows, so the saber code reads the hooks of the mods now
/// loaded. A new world, `set_hooks` and a restore onto a level with other
/// mods all call it.
fn install_saber_move_hooks(world: &mut World, hooks: &crate::hooks::Hooks) {
    let mut mod_indices: Vec<u32> = hooks.saber_move.keys().map(|key| key.mod_index).collect();
    mod_indices.sort_unstable();
    mod_indices.dedup();
    world.insert_resource(sim_world::SaberMoveHooks {
        hooks: hooks.saber_move.clone(),
        input_ranges: hooks.input_ranges.clone(),
        mod_indices,
    });
    world.insert_resource(sim_world::MoveComponents::default());
}

fn validate_snapshot(
    snapshot: &Snapshot,
    visitors: &Visitors,
    level: &Level,
) -> Result<Instances, InstallError> {
    let past = (snapshot.seats_held > MAX_SEATS)
        .then(|| Seat(snapshot.seats_held - 1))
        .or_else(|| {
            snapshot
                .entities
                .iter()
                .find_map(|entity| match entity.kind {
                    Kind::Avatar(seat) if seat.0 >= MAX_SEATS => Some(seat),
                    _ => entity
                        .fighter
                        .and_then(|fighter| fighter.mind.driver)
                        .filter(|seat| seat.0 >= MAX_SEATS),
                })
        });
    if let Some(seat) = past {
        return Err(InstallError::Seat(seat));
    }
    let place = level.place();
    let same = match (&snapshot.place, &place) {
        (None, None) => true,
        (Some(a), Some(b)) => a.same_level(b),
        _ => false,
    };
    if !same {
        let name = |place: &Option<Place>| {
            place
                .as_ref()
                .map_or_else(String::new, |place| place.module.clone())
        };
        return Err(InstallError::WrongLevel {
            snapshot: name(&snapshot.place),
            level: name(&place),
        });
    }
    let instances =
        Instances::with_visitors(level, snapshot, visitors).ok_or(InstallError::OtherVisitors)?;
    for entity in &snapshot.entities {
        if let Kind::Object(kind, index) = entity.kind
            && instances.kind(index) != Some(kind)
        {
            return Err(InstallError::UnknownObject { id: entity.id });
        }
    }
    Ok(instances)
}

/// The companions' AI styles as a snapshot lists them
/// (`Snapshot::ai_styles`).
fn party_ai_styles(party: &crate::script::party::Party) -> Vec<(SimId, u8)> {
    party
        .companion_ai_styles()
        .into_iter()
        .map(|(id, style)| (SimId(id), style))
        .collect()
}

/// The absent players of a snapshot. A project that wants nothing for them has them stand where
/// they were, also when the snapshot is of another project.
fn absent_in<'a>(snapshot: &'a Snapshot, hooks: &Hooks) -> &'a [Absent] {
    match hooks.session.absent {
        AbsentRule::Stays => &[],
        _ => &snapshot.absent,
    }
}

/// What the world knows of a character whose player is away or silent.
pub(super) type AbsentRow = (
    Option<&'static Avatar>,
    Option<&'static Silent>,
    Option<&'static Absent>,
);

fn absent_now(rows: &mut QueryState<AbsentRow, Allow<Away>>, world: &World) -> Vec<Absent> {
    if world.resource::<Hooks>().session.absent == AbsentRule::Stays {
        return Vec::new();
    }
    let mut absent: Vec<Absent> = (rows.iter(world))
        .filter_map(|row| match row {
            (_, _, Some(absent)) => Some(*absent),
            (Some(avatar), Some(silent), None) => Some(Absent {
                seat: avatar.0,
                since_ms: silent.0,
                is: Absence::Waits,
            }),
            _ => None,
        })
        .collect();
    absent.sort_unstable_by_key(|absent| absent.seat);
    absent
}

fn driving_seats(snapshot: &Snapshot) -> Vec<Seat> {
    snapshot
        .entities
        .iter()
        .filter(|entity| matches!(entity.kind, Kind::Object(..)))
        .filter_map(|entity| entity.fighter?.mind.driver)
        .collect()
}

fn populate_resources(
    world: &mut World,
    snapshot: &Snapshot,
    level: &Level,
    instances: &Instances,
) {
    world.insert_resource(Clock {
        tick: snapshot.tick,
        time_ms: snapshot.time_ms,
        msec: 0,
        reason: StepReason::Authority,
    });
    world.insert_resource(Streams {
        shared: snapshot.shared,
        authority: snapshot.authority,
    });
    world.insert_resource(snapshot.ids);
    world.insert_resource(NextCell(snapshot.next_cell));
    let sim_modes = &world.resource::<crate::hooks::Hooks>().sim_modes;
    let mut active_indices = snapshot.active_sim_modes.clone();
    if level.odyssey_only() {
        for spec in sim_modes {
            if !spec.switchable
                && (spec.ground_nav || spec.caps.contains(crate::hooks::ModeCaps::KOTOR_RIG))
                && let Err(at) = active_indices.binary_search(&spec.mod_index)
            {
                active_indices.insert(at, spec.mod_index);
            }
        }
    }
    let modes = modes::ActiveSimModes::from_snapshot(
        active_indices,
        snapshot.mode_epoch,
        snapshot.pending_mode_switch,
        sim_modes,
        snapshot.tick,
    );
    world.insert_resource(modes);
    world.insert_resource(sim_v7::ModNavGoals::from_snapshot(&snapshot.mod_nav_goals));
    world.insert_resource(sim_v7::ModFacingGoals::from_snapshot(
        &snapshot.mod_facing_goals,
    ));
    world.insert_resource(ground_nav::ActiveCombatExchanges::from_snapshot(
        &snapshot.combat_exchanges,
    ));
    world.insert_resource(ground_nav::ActiveForceLeaps::from_snapshot(
        &snapshot.force_leaps,
    ));
    world.insert_resource(ground_nav::ActiveLinkCrossings::from_snapshot(
        &snapshot.link_crossings,
    ));
    world.insert_resource(sim_v7::ModPauseState::from_snapshot(snapshot.mod_pause));
    rewind::Beside::default().put_into(world);
    world.insert_resource(crate::notice::Notices::default());
    world.insert_resource(sim_world::UniversePartyView::default());
    world.insert_resource(sim_world::PortalNeighborView::default());
    let (gravity, medium) = level.physics();
    world.insert_resource(sim_world::craft::CellPhysics {
        gravity,
        medium,
        forces: None,
        slows_people: false,
    });
    world.insert_resource(sim_world::craft::CraftShots(snapshot.shots.clone()));
    world.insert_resource(sim_world::craft::CraftHits::default());
    world.insert_resource(history::crafts_of(snapshot));
    world.insert_resource(super::craft_seats::Insides::default());
    world.insert_resource(super::craft_seats::Late::default());
    world.insert_resource(super::craft_facts::CellPlace::default());
    world.insert_resource(super::craft_facts::OwnShip::default());
    world.insert_resource(super::craft_detail::SimpleCrafts::default());
    world.insert_resource(super::craft_detail::LastPressed::default());
    world.insert_resource(super::craft_fittings::Fittings::default());
    world.insert_resource(super::craft_repairs::FromInside::default());
    world.insert_resource(sim_v7::classic_sim_ops());
    world.insert_resource(SeatsHeld(snapshot.seats_held));
    world.insert_resource(super::Rules(snapshot.saber_rules, snapshot.targeted_blocks));
    world.insert_resource(super::DamageTaken(snapshot.damage_taken));
    world.insert_resource(super::CheatState(snapshot.cheats));
    world.insert_resource(instances.to_instance_names());
    if let Some(mut history) = world.get_resource_mut::<history::History>() {
        history::reset_starting(&mut history, snapshot, instances);
    } else {
        world.insert_resource(history::starting(snapshot, instances));
    }
    let mut scripts = scripts::Scripts::default();
    scripts
        .state
        .take_told(snapshot, level.module().map(|module| &**module));
    let scene_held = scene::Held::from_snapshot(snapshot, &scripts.state.party);
    let mut talk_hold = sim_world::ConversationHold::default();
    let mut party_leader = sim_world::PartyLeader::default();
    let mut reputation = sim_world::FactionReputation::default();
    let mut regard_factions = sim_world::BashableRegard::default();
    let mut shootable_mines = sim_world::ShootableMines::default();
    let mut scene_strikes = sim_world::SceneStrikes::default();
    scene::sync_world_views(
        &snapshot.talk,
        scene_held.host,
        &scripts.state,
        &mut talk_hold,
        &mut party_leader,
        &mut reputation,
        &mut regard_factions,
        &mut shootable_mines,
        &mut scene_strikes,
    );
    world.insert_resource(scene_held);
    world.insert_resource(talk_hold);
    world.insert_resource(party_leader);
    world.insert_resource(reputation);
    world.insert_resource(regard_factions);
    world.insert_resource(shootable_mines);
    world.insert_resource(scene_strikes);
    scripts.told_ai_styles = Some(snapshot.ai_styles.clone());
    world.insert_resource(scripts);
    world.insert_resource(Talking(snapshot.talk.clone()));
    world.insert_resource(Holding(snapshot.goods.clone()));
    world.insert_resource(Progressed(snapshot.progress.clone()));
    world.insert_resource(Personas(snapshot.personas.clone()));
    world.insert_resource(minigame::Minigame(snapshot.minigame.clone()));
    world.insert_resource(Tabled(snapshot.pazaak.clone()));
    world.insert_resource(falls::Lost(snapshot.lost));
    world.insert_resource(InCombat(snapshot.in_combat));
    world.insert_resource(party::PartyState {
        paused_by: snapshot.paused_by,
        ready: snapshot.ready.clone(),
        zero_dt: false,
    });
    world.insert_resource(drivers::Kept(snapshot.kept.clone()));
    world.insert_resource(remote::Remotes(snapshot.remotes.clone()));
    world.insert_resource(Module {
        place: snapshot.place.clone(),
        pending: snapshot.transition.clone(),
        stash: snapshot.stash.clone(),
        sound: snapshot.area_sound.clone(),
        fade: snapshot.fade,
        world_fade_in: snapshot.world_fade_in,
        video_effect: snapshot.video_effect,
        instances: instances.clone(),
        roster: snapshot.roster.clone(),
        arrival: super::Arrival::default(),
        explored: snapshot.explored.clone(),
        visuals: snapshot.visuals.clone(),
    });
    world.insert_resource(Leaving(snapshot.departing.clone()));
}

/// A new character for a seat, whose feet are at `soles` in metres.
fn new_player(
    (id, seat): (SimId, Seat),
    soles: [f32; 3],
    yaw: f32,
    sheet: &Sheet,
    rules: &rules::RuleBook,
) -> EntityState {
    let mut origin = scale(soles, 1.0 / UNIT);
    // Standing where a landing leaves the box: an eighth of a unit
    // above the floor (`CONTACT_GAP`), not touching it,
    // which traces as inside it.
    origin[2] += 0.125 - rules.movement.body.sole_z;
    let mut player = MotionState::standing(origin, yaw);
    player.maxs_z = rules.movement.body.stand_height;
    player.eye_height = rules.movement.body.eye_height;
    player.run_speed = rules.movement.ground.base_speed;
    player.gravity = rules.movement.air.gravity;
    EntityState {
        id,
        kind: Kind::Avatar(seat),
        position: scale(player.origin, UNIT),
        velocity: [0.0; 3],
        player: Some(player),
        retarget_ms: 0,
        life_ms: None,
        going: None,
        object: None,
        fighter: Some(Fighter::of(sheet)),
        sheet: Some(*sheet),
        missile: None,
    }
}

/// Makes a new character for `seat`, as a new world does for its players. There is none when the
/// cell has no numbers left.
pub(crate) fn add_player(
    world: &mut World,
    seat: Seat,
    soles: [f32; 3],
    yaw: f32,
    sheet: &Sheet,
) -> Option<SimId> {
    let id = world.resource_mut::<NextId>().take()?;
    let rules = Arc::clone(&world.resource::<super::RuleBookRes>().0);
    let entity = new_player((id, seat), soles, yaw, sheet, &rules);
    let instances = world.resource::<Module>().instances.clone();
    let level = world.resource::<Static>().0.clone();
    let is_tsl = level.game() == crate::combat::passive::Game::Tsl;
    let classes = level.scripts().map(|library| library.classes());
    let mut spawned = world.spawn(Id(id));
    let nobody = Default::default();
    sync_entity(
        &mut spawned,
        &entity,
        &instances,
        &nobody,
        classes,
        (&[], &[]),
        &[],
        is_tsl,
        false,
        false,
    );
    Some(id)
}

impl SimWorld {
    /// [`add_player`] between two steps.
    pub(crate) fn add_player(
        &mut self,
        seat: Seat,
        soles: [f32; 3],
        yaw: f32,
        sheet: &Sheet,
    ) -> Option<SimId> {
        add_player(&mut self.world, seat, soles, yaw, sheet)
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_entity(
    em: &mut bevy_ecs::world::EntityWorldMut<'_>,
    entity: &EntityState,
    instances: &Instances,
    careers: &std::collections::BTreeMap<u32, crate::levels::Career>,
    classes: Option<&crate::levels::Classes>,
    (driving, absent): (&[Seat], &[Absent]),
    link_crossings: &[(SimId, crate::walk::LinkCrossing)],
    tsl: bool,
    away: bool,
    sanitize_hybrid: bool,
) {
    let link_crossing = link_crossings
        .binary_search_by_key(&entity.id, |(id, _)| *id)
        .ok()
        .map(|i| link_crossings[i].1);
    match entity.kind {
        Kind::Avatar(seat) => {
            let player = entity
                .player
                .unwrap_or_else(|| MotionState::standing(scale(entity.position, 1.0 / UNIT), 0.0));
            let mut sheet = entity.sheet.unwrap_or_else(Sheet::dev_soldier);
            if sanitize_hybrid && sheet.hybrid_offhand_blaster().is_some() {
                sheet.weapons[1] = None;
            }
            if tsl {
                sheet.flags |= flags::TSL;
            }
            sheet.flags |= flags::PLAYER_CHARACTER;
            sheet.mastery |= crate::combat::sheet::mastery::ELIGIBLE;
            if let Some(career) = careers.get(&entity.id.0) {
                if sheet.mastery & !crate::combat::sheet::mastery::ELIGIBLE == 0 {
                    sheet.mastery =
                        crate::combat::sheet::mastery::with_classes(sheet.mastery, career);
                }
                if sheet.force_levels == [0; 4] {
                    sheet.force_levels = Sheet::force_levels_of(career, classes);
                }
            }
            let mut fighter = entity.fighter.unwrap_or_else(|| Fighter::of(&sheet));
            if let Some(walker) = fighter.mind.walker.as_mut() {
                walker.link = link_crossing;
            }
            em.insert((Player(player), Fighting(fighter), PlayerSheet(sheet)));
            let absent = absent.iter().find(|absent| absent.seat == seat).copied();
            let is_silent = absent.is_some_and(|absent| absent.is == Absence::Waits);
            match absent.filter(|_| !is_silent) {
                Some(absent) => em.insert(absent),
                None => em.remove::<Absent>(),
            };
            match absent.filter(|_| is_silent) {
                Some(absent) => em.insert(Silent(absent.since_ms)),
                None => em.remove::<Silent>(),
            };
            let gone = absent
                .filter(|_| !is_silent)
                .map(|absent| absent.is == Absence::Gone);
            if driving.contains(&seat) || gone.is_some() {
                em.remove::<Avatar>();
                em.insert(Benched(seat));
                if gone.unwrap_or(away) {
                    em.insert(Away);
                } else {
                    em.remove::<Away>();
                }
            } else {
                em.remove::<(Benched, Away)>();
                em.insert(Avatar(seat));
            }
        }
        Kind::Wanderer => {
            em.insert((
                Wanderer {
                    retarget_ms: entity.retarget_ms,
                },
                Motion {
                    position: entity.position,
                    velocity: entity.velocity,
                },
            ));
        }
        Kind::Missile => {
            if let Some(missile) = entity.missile {
                em.insert(Bolt(missile));
            } else {
                em.remove::<Bolt>();
            }
        }
        // The rest of it comes after this (`crafts::put`).
        Kind::Craft => {
            em.insert(crafts::bare(entity.position, entity.velocity));
        }
        Kind::Object(kind, index) => {
            let facts = instances
                .facts(index)
                .map(|facts| match instances.made_from(index) {
                    Some(_) if kind != ObjectKind::Creature => Arc::new(ObjectData {
                        position: entity.position,
                        ..(**facts).clone()
                    }),
                    _ => facts.clone(),
                });
            em.insert((
                Object {
                    kind,
                    index,
                    state: entity.object.unwrap_or(ObjectState::default()),
                    facts,
                },
                Placed(entity.position),
            ));
            if let (Some(player), Some(mut fighter)) = (entity.player, entity.fighter) {
                if let Some(walker) = fighter.mind.walker.as_mut() {
                    walker.link = link_crossing;
                }
                em.insert((Player(player), Fighting(fighter)));
                if let Some(seat) = fighter.mind.driver {
                    em.insert(Avatar(seat));
                } else {
                    em.remove::<Avatar>();
                }
            } else {
                em.remove::<(Player, Fighting, Avatar)>();
            }
            if let Some(mut sheet) = entity.sheet {
                if sanitize_hybrid && sheet.hybrid_offhand_blaster().is_some() {
                    sheet.weapons[1] = None;
                }
                if kind == ObjectKind::Creature
                    && entity.fighter.is_some_and(|f| f.mind.leader.is_some())
                    && tsl
                {
                    sheet.mastery |= crate::combat::sheet::mastery::ELIGIBLE;
                }
                if sheet.mastery & !crate::combat::sheet::mastery::ELIGIBLE == 0 {
                    if let Some(career) = careers.get(&entity.id.0) {
                        sheet.mastery =
                            crate::combat::sheet::mastery::with_classes(sheet.mastery, career);
                    } else if let Some(facts) = instances.facts(index) {
                        sheet.mastery = crate::combat::sheet::mastery::with_classes(
                            sheet.mastery,
                            &facts.classes,
                        );
                    }
                }
                if sheet.force_levels == [0; 4] {
                    if let Some(career) = careers.get(&entity.id.0) {
                        sheet.force_levels = Sheet::force_levels_of(career, classes);
                    } else if let Some(facts) = instances.facts(index) {
                        sheet.force_levels = Sheet::force_levels_of(&facts.classes, classes);
                    }
                }
                em.insert(PlayerSheet(sheet));
            } else {
                em.remove::<PlayerSheet>();
            }
        }
    }
    if let Some(left_ms) = entity.life_ms {
        em.insert(Lifetime {
            left_ms,
            going: entity.going,
        });
    } else {
        em.remove::<Lifetime>();
    }
}

fn tick_opening_doors(clock: Res<Clock>, mut objects: Query<&mut Object>) {
    let step_ms = u16::try_from(clock.msec).unwrap_or(u16::MAX);
    if step_ms == 0 {
        return;
    }
    for mut object in &mut objects {
        if object.state.opening_ms > 0 {
            object.state.opening_ms = object.state.opening_ms.saturating_sub(step_ms);
        }
    }
}

/// Parent set for the 56 stages that run while the party is running
/// (`party::running`). Putting the condition on one parent set keeps
/// once-per-tick evaluation across all 56 stages.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RunningStages;

/// Parent set for the real-time combat block (`modes::combat_action_live`):
/// `CombatFire`, `CombatSabers`, `CombatStrikes`, `CombatGrapples`, and
/// (when a plugin provides real-time combat) `CombatBolts`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ActionCombatStages;

/// Parent set for the stages of vehicles (`craft_stages::any_craft`). A cell
/// without a craft asks once in a tick and leaves all of them out.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct VehicleStages;

/// The stages of vehicles, in tick order.
const VEHICLE_STAGES: [Stage; 9] = [
    Stage::InputVehicleSeats,
    Stage::InputVehicleControls,
    Stage::DecideVehiclePilots,
    Stage::MoveVehicleSteer,
    Stage::MoveVehicles,
    Stage::CombatVehicleWeapons,
    Stage::HitVehicles,
    Stage::PostVehicleSystems,
    Stage::PostAttach,
];

/// The stages of space, in tick order. They also run in a cell without a craft,
/// because a traveller may be on foot.
const SPACE_STAGES: [Stage; 3] = [
    Stage::MoveSpaceFrames,
    Stage::PostSpaceCrossings,
    Stage::StorySpaceTravel,
];

pub(super) fn build_schedule(plugins: &[Arc<dyn sim_world::SimPlugin>]) -> Schedule {
    use sim_world::{StageCoreSet, StageFlushSet, StagePluginSet, StageSet};

    let mut schedule = Schedule::default();
    schedule.set_executor(SingleThreadedExecutor::new());

    for pair in Stage::ALL.windows(2) {
        schedule.configure_sets(StageSet(pair[0]).before(StageSet(pair[1])));
    }

    for stage in [
        Stage::ModModeSwitch,
        Stage::ModPausedActions,
        Stage::ModCombat,
    ]
    .into_iter()
    .chain(VEHICLE_STAGES)
    .chain(SPACE_STAGES)
    {
        schedule.configure_sets(StageCoreSet(stage).before(StagePluginSet(stage)));
    }
    let needs_mod_combat_flush =
        sim_world::combat_stages(plugins).any(|plugin| plugin.needs_mod_combat_flush());
    if needs_mod_combat_flush {
        schedule.configure_sets(
            StagePluginSet(Stage::ModCombat).before(StageFlushSet(Stage::ModCombat)),
        );
    }

    schedule.configure_sets(RunningStages.run_if(party::running));
    schedule.configure_sets(ActionCombatStages.run_if(modes::combat_action_live));

    for stage in Stage::ALL {
        match stage {
            Stage::SessionBreaks => {}
            // Each of these stages checks its condition right before it runs.
            // A system earlier in the tick can pause the party, for example a
            // combat mode's auto-pause in `ModCombat`, and then `ModMirror`
            // must see the new state. A shared parent set would reuse the
            // answer from `ModModeSwitch` instead.
            Stage::ModModeSwitch | Stage::InputDrivers | Stage::ModMirror => {
                schedule.configure_sets(StageSet(stage).run_if(party::stepping));
            }
            Stage::ModPausedActions => {
                schedule.configure_sets(StageSet(stage).run_if(party::zero_dt));
            }
            _ => {
                schedule.configure_sets(StageSet(stage).in_set(RunningStages));
            }
        }
        if stage.authority_only() {
            schedule.configure_sets(StageSet(stage).run_if(super::on_authority));
        }
    }

    let has_action_combat =
        sim_world::combat_stages(plugins).any(|plugin| plugin.provides_action_combat());

    schedule.configure_sets(StageSet(Stage::PreStances).run_if(modes::combat_action_live));
    schedule.configure_sets(StageSet(Stage::PreFeatStyles).run_if(modes::combat_action_live));
    for stage in [
        Stage::CombatFire,
        Stage::CombatSabers,
        Stage::CombatStrikes,
        Stage::CombatGrapples,
    ] {
        schedule.configure_sets(StageSet(stage).in_set(ActionCombatStages));
    }
    schedule.configure_sets(VehicleStages.run_if(craft_stages::any_craft));
    for stage in VEHICLE_STAGES {
        schedule.configure_sets(StageSet(stage).in_set(VehicleStages));
    }

    schedule.add_systems((
        staged(party::breaks, Stage::SessionBreaks),
        staged(modes::mode_switch, Stage::ModModeSwitch).in_set(StageCoreSet(Stage::ModModeSwitch)),
        staged(modes::paused_actions, Stage::ModPausedActions)
            .in_set(StageCoreSet(Stage::ModPausedActions)),
        staged(drivers::assign, Stage::InputDrivers),
        staged(minigame::steer, Stage::InputMinigame),
        staged(scene::hold, Stage::InputSceneHold),
        staged(remote::launch, Stage::InputRemoteLaunch),
        staged(hold_talkers, Stage::InputHoldTalkers),
        staged(restrict_seats, Stage::InputRestrictSeats),
        staged(ready_grenades, Stage::InputReadyGrenades),
        staged(tick_opening_doors, Stage::InputOpeningDoors),
        staged(made_faces, Stage::DecideFaces),
        staged(minds::think, Stage::DecideMinds),
        staged(powers::force, Stage::PreForce),
    ));
    schedule.add_systems((
        staged(move_actors, Stage::MoveActors),
        staged(remote::flight::fly, Stage::MoveRemoteFlight),
        staged(remote::kit::kit, Stage::MoveRemoteKit),
        staged(modes::pre_combat_reset, Stage::PreCombatReset),
        staged(modes::mod_combat, Stage::ModCombat).in_set(StageCoreSet(Stage::ModCombat)),
    ));
    if needs_mod_combat_flush {
        schedule.add_systems(
            staged(modes::finish_mod_combat, Stage::ModCombat)
                .in_set(StageFlushSet(Stage::ModCombat)),
        );
    }
    schedule.add_systems((
        staged(hurt, Stage::HitHurt),
        staged(objects::objects, Stage::HitObjects),
        staged(party::combat, Stage::HitPartyCombat),
        staged(falls::falls, Stage::HitFalls),
        staged(interact, Stage::WorldInteract),
        staged(party::ready, Stage::WorldPartyReady),
        staged(containers::containers, Stage::WorldContainers),
        staged(locks::locks, Stage::WorldLocks),
        staged(covert::covert, Stage::WorldCovert),
        staged(wander, Stage::WorldWander),
        staged(spawn_wanderers, Stage::WorldSpawnWanderers),
        staged(integrate, Stage::PostIntegrate),
        staged(charting::explore, Stage::PostExplore),
        staged(expire, Stage::PostExpire),
        staged(history::remember, Stage::PostHistory),
    ));
    schedule.add_systems((
        staged(scripts::scripts, Stage::StoryScripts),
        staged(scene::hold, Stage::StorySceneHold),
        staged(scripts::apply, Stage::StoryApply),
        staged(locks::refused, Stage::StoryLocksRefused),
        staged(super::shut_in::free_shut_in, Stage::StoryFreeShutIn),
        staged(bars::settle, Stage::StoryBars),
        staged(super::mod_systems::mod_systems, Stage::ModSystems),
        staged(mod_events, Stage::ModEvents).run_if(has_mod_work),
        staged(mod_mirror, Stage::ModMirror),
    ));

    fn core<M>(
        system: impl IntoScheduleConfigs<ScheduleSystem, M>,
        stage: Stage,
    ) -> ScheduleConfigs<ScheduleSystem> {
        staged(system, stage).in_set(StageCoreSet(stage))
    }
    schedule.add_systems((
        core(super::craft_seats::vehicle_seats, Stage::InputVehicleSeats),
        core(craft_stages::vehicle_controls, Stage::InputVehicleControls),
        core(
            super::craft_pilots::vehicle_pilots,
            Stage::DecideVehiclePilots,
        ),
        core(craft_stages::space_frames, Stage::MoveSpaceFrames),
        core(super::craft_pilots::vehicle_steer, Stage::MoveVehicleSteer),
        core(craft_stages::vehicles, Stage::MoveVehicles),
        core(
            super::craft_guns::vehicle_weapons,
            Stage::CombatVehicleWeapons,
        ),
        core(super::craft_guns::vehicle_hits, Stage::HitVehicles),
        core(craft_stages::vehicle_systems, Stage::PostVehicleSystems),
        core(craft_stages::attach, Stage::PostAttach),
        core(craft_stages::space_crossings, Stage::PostSpaceCrossings),
        core(craft_stages::space_travel, Stage::StorySpaceTravel),
    ));

    for plugin in plugins {
        plugin.register_systems(&mut schedule);
    }

    if !has_action_combat {
        schedule.add_systems((
            staged(super::cutscene_combat::fire, Stage::CombatFire),
            staged(super::cutscene_combat::fly, Stage::CombatBolts),
        ));
    }

    schedule
}

/// The moment that the hooks of mods get in this tick.
pub(super) fn moment(world: &World) -> sim_core::cold_cx::Moment {
    let clock = world.resource::<Clock>();
    let party_view = world.get_resource::<sim_world::UniversePartyView>();
    let area = world.resource::<super::Module>();
    let skipped_ms = world.resource::<scripts::Scripts>().state.mods.skipped_ms;
    sim_core::cold_cx::Moment {
        now_ms: clock.time_ms,
        campaign_ms: clock.time_ms.saturating_add(skipped_ms),
        tick: clock.tick,
        cell: party_view
            .filter(|view| !view.entities.is_empty())
            .map(|view| view.local_cell)
            .or_else(|| area.place.as_ref().map(|place| place.cell))
            .unwrap_or(crate::CellId::ROOT),
    }
}

/// Whether [`mod_events`] has something to do in this tick. In a game without mods there is
/// nearly never anything, and then the stage reads only what is here. Each part of the stage has
/// its reasons to run in this list, so a new part needs its own reasons in it too.
#[allow(clippy::type_complexity)]
fn has_mod_work(
    (hooks, scripts, inputs, talking): (
        Res<Hooks>,
        Res<scripts::Scripts>,
        Res<Inputs>,
        Res<Talking>,
    ),
    (events, news, requests, attacks, sent): (
        Res<crate::kv::DeferredModEvents>,
        Res<super::craft_news::CraftNews>,
        Res<super::mod_campaign::ModRequests>,
        Res<super::mod_factions::CraftAttacks>,
        Res<super::mod_screens::Sent>,
    ),
    people: Query<&Fighting>,
) -> bool {
    let has_events = !scripts.told.is_empty() || !events.0.is_empty() || news.is_heard();
    let has_hooks = !hooks.craft_parts.is_empty()
        || !hooks.craft_planners.is_empty()
        || !hooks.actors.is_empty()
        || !hooks.prices.is_empty();
    has_events
        || has_hooks
        || !requests.0.is_empty()
        || super::mod_screens::has_work(&scripts, &inputs, &sent)
        || scripts.state.mods.waits_for_somebody()
        || !attacks.0.is_empty()
        || super::mod_factions::has_work_with(&scripts.state, &hooks, &talking)
        || hooks.session.defeat != DefeatRule::LoadSave
        || (people.iter()).any(|of| of.0.lock.is_some() || of.0.faint.is_some())
}

/// Authority-only lossless `ModEventBus` dispatch stage (`Stage::ModEvents`, PR 4.5). At its end
/// the changes happen that the hooks of the tick asked for. It runs only when there is something
/// to do ([`has_mod_work`]).
fn mod_events(world: &mut World) {
    super::mod_screens::obey(world);
    super::craft_hooks::run(world);
    super::mod_actors::run(world);
    tell_mods(world);
    super::mod_prices::quote_prices(world);
    settle_mods(world);
    super::mod_interact::keep_up(world);
    super::falls::defeat::defeats(world);
}

/// While a break holds, a player can still use the screen of a mod. The mod hears of it in the
/// same step and can answer. No time passes, and nothing else that mods do on their own runs.
pub(super) fn paused_screens(world: &mut World) {
    if !super::mod_screens::is_used(world) {
        return;
    }
    super::mod_screens::obey(world);
    tell_mods(world);
    settle_mods(world);
}

/// The mods hear the events of the tick.
fn tell_mods(world: &mut World) {
    let mut told = std::mem::take(&mut world.resource_mut::<scripts::Scripts>().told);
    if world.resource::<super::craft_news::CraftNews>().is_heard() {
        told.extend(super::craft_news::events(world));
    }
    if !told.is_empty() {
        super::craft_news::queue_scripts(world, &told);
        let moment = moment(world);
        let mut pending = world.resource_mut::<crate::kv::DeferredModEvents>();
        let mut pending = std::mem::take(&mut pending.0);
        let mut kept = std::mem::take(&mut *world.resource_mut::<crate::events::KeptEvents>());
        let hooks = world.resource::<crate::hooks::Hooks>();
        crate::events::announce(&mut pending, hooks, &mut kept, told, moment);
        world.resource_mut::<crate::kv::DeferredModEvents>().0 = pending;
        *world.resource_mut::<crate::events::KeptEvents>() = kept;
    }
    if !(world.resource::<crate::kv::DeferredModEvents>().0).is_empty() {
        hear_events(world);
    }
}

/// The changes happen that the mods asked for in this tick.
fn settle_mods(world: &mut World) {
    super::mod_campaign::hand_out(world);
    let requests = &world.resource::<super::mod_campaign::ModRequests>().0;
    if !requests.is_empty() || !super::mod_campaign::late(world).is_empty() {
        super::mod_campaign::settle(world);
    }
    super::mod_factions::finish(world);
}

/// Gives the events that wait to the mods.
fn hear_events(world: &mut World) {
    let moment = moment(world);
    let seat_count = world.resource::<SeatsHeld>().0;
    let players = match world
        .resource::<crate::hooks::Hooks>()
        .event_hooks
        .is_empty()
    {
        true => std::collections::BTreeSet::new(),
        false => players_and_vehicles(world),
    };
    let mut stores = super::mod_campaign::Stores::taken_from(world);
    let mut tallies = std::mem::take(&mut *world.resource_mut::<crate::events::EventTallies>());
    let mut kept = std::mem::take(&mut *world.resource_mut::<crate::events::KeptEvents>());
    let mut sink = crate::hooks::ModNoticeSink::new();
    {
        let world = &*world;
        let reader = super::mod_campaign::Reader::new(vec![world]);
        let _ = crate::events::drain_tick_events(
            &mut stores.events,
            world.resource::<crate::hooks::Hooks>(),
            crate::events::Drain {
                kv: &mut stores.kv,
                components: &mut stores.components,
                notices: &mut sink,
                tallies: &mut tallies,
                kept: &mut kept,
                players: &players,
                moment,
                seat_count,
                campaign: Some(&reader),
                requests: &mut stores.requests,
            },
        );
    }
    stores.put_back(world);
    *world.resource_mut::<crate::events::EventTallies>() = tallies;
    *world.resource_mut::<crate::events::KeptEvents>() = kept;
    let mut notices = world.resource_mut::<crate::notice::Notices>();
    for (seat, notice) in sink.drain() {
        notices.0.push((seat, crate::notice::Notice::Mod(notice)));
    }
}

/// The characters that players play, and the vehicles that they steer. A lent companion is played
/// as well, and the character that lent it still belongs to a player.
fn players_and_vehicles(world: &World) -> std::collections::BTreeSet<SimId> {
    let mut players = std::collections::BTreeSet::new();
    // The components are known as soon as the world has done a tick.
    if let Some(mut bodies) = world.try_query_filtered::<&Id, With<Avatar>>() {
        players.extend(bodies.iter(world).map(|id| id.0));
    }
    players.extend(super::lent(
        &world.resource::<scripts::Scripts>().state.party,
    ));
    if let Some(mut crafts) = world.try_query::<(&Id, &sim_world::craft::Seats)>() {
        let steered: Vec<SimId> = (crafts.iter(world))
            .filter(|(_, seats)| {
                let sits = |seat: &sim_world::craft::SeatState| seat.occupant;
                (seats.0.iter().filter_map(sits)).any(|who| players.contains(&who))
            })
            .map(|(id, _)| id.0)
            .collect();
        players.extend(steered);
    }
    players
}

/// Authority-only deterministic mirror stage (`Stage::ModMirror`, PR 4.2):
/// copies `AuthorityOnly` component tables into their paired `AllPeers` mirror
/// tables on a hash-staggered `(tick + phase) % k == 0` cadence so high-churn
/// mod state stays inside single-MTU deltas while keeping `Parts::hash() == Snapshot::hash()`.
/// After that it counts what the mods changed in this tick ([`super::mod_sync`]).
fn mod_mirror(
    clock: Res<Clock>,
    party: Res<party::PartyState>,
    hooks: Res<crate::hooks::Hooks>,
    mut tables: ResMut<crate::components::ModComponentTables>,
    mut tallies: ResMut<super::mod_sync::SyncTallies>,
) {
    let dt_ms = u64::from(clock.msec.max(1));
    // A zero-time step copies every mirror at once, so a pause-safe action's
    // change reaches the other players before the game resumes.
    let paused_step = party.zero_dt;
    for rule in &hooks.mirrors {
        let Some(from_idx) = tables.index_of(rule.mod_index, rule.from_local) else {
            continue;
        };
        let Some(to_idx) = tables.index_of(rule.mod_index, rule.to_local) else {
            continue;
        };
        let period_ticks = if paused_step {
            1
        } else {
            u64::from(rule.every_ms).div_ceil(dt_ms).max(1)
        };
        crate::components::mirror_staggered(
            &mut tables,
            from_idx,
            to_idx,
            rule.mod_index,
            rule.to_local,
            clock.tick,
            period_ticks,
        );
    }
    super::mod_sync::count(&clock, &mut tables, &mut tallies);
}

/// Builds the immutable `Arc`-backed [`sim_world::CombatLevel`] resource from a
/// [`Level`] without modifying `world/level.rs`.
pub fn combat_level(level: &Level) -> sim_world::CombatLevel {
    sim_world::CombatLevel {
        collision: Arc::clone(&level.collision),
        anims: Arc::clone(&level.anims),
        nav: level.nav.clone(),
        placed: Arc::clone(&level.placed),
        friendly_fire: level.friendly_fire,
        game: level.game(),
        repute: level.repute().cloned(),
        traps: level
            .script_module()
            .map_or_else(|| Arc::from([]), |module| Arc::from(&module.traps[..])),
        styles: Arc::clone(&level.styles),
        style_unlocks: Arc::clone(&level.style_unlocks),
        impact_spells: Arc::new(
            level
                .scripts
                .as_ref()
                .map_or_else(Default::default, |library| library.impact_rows()),
        ),
        force_items: level.script_module().map_or_else(
            || Arc::from([]),
            |module| Arc::from(&module.force_items[..]),
        ),
        force_costs: level.script_module().map_or_else(
            || Arc::from([]),
            |module| Arc::from(&module.force_costs[..]),
        ),
        rounds: level
            .scripts
            .as_ref()
            .map(|library| Arc::new(library.rounds().clone())),
        balance: level.scripts.as_ref().map_or_else(
            || Arc::from([]),
            |library| Arc::from(library.experience().balance_rows()),
        ),
    }
}
