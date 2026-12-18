//! Where movement runs: a level's collision, where the player starts, and
//! the JA skeleton's animation lengths the sim times holds by.
//!
//! The course is its own collision, and so is the duel floor (`duel`: two
//! players facing off, friendly fire full); a KOTOR module (`kjk play
//! --stage end_m01aa`) is installed as a game would: planned
//! (`lifecycle`), then committed into a new world (`Stage::world`), the
//! player arriving at the module's entry or at a door or waypoint
//! (`--arrive <tag>`).

use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use fmt_ja::animation_cfg::AnimationConfig;
use fmt_ja::ghoul2::Gla;
use sim::combat::sheet::factions;
use sim::motion::{AnimInfo, AnimTable};
use sim::{Announcement, SimWorld, WorldConfig};
use vfs::Discovery;

use crate::lifecycle::{Installer, Prepared};
use crate::viewer::LoadedScene;
use crate::viewer_ja::Files;

/// The JA body whose skeleton and `animation.cfg` time the moves (every
/// `_humanoid` model shares them).
pub const JA_BODY: &str = "models/players/kyle/model.glm";

/// How far below its arrival a body on an area played as the arena
/// (`Stage::module_arena`) has fallen when it dies (metres).
const ARENA_PIT_BELOW: f32 = 100.0;

/// A level to move in.
pub struct Stage {
    pub name: String,
    /// The sim's level: the course's, or the first module's.
    pub level: sim::Level,
    /// Where the player's soles start (metres) and which way it looks
    /// (degrees from +X), in the course; a module places the player itself.
    pub spawn: [f32; 3],
    pub yaw: f32,
    /// What to draw of it, with its textures, if the stage makes its own.
    pub model: Option<(ModelIr, Vec<(String, TextureIr)>)>,
    /// A module's scene (rooms, doors, creatures), if the stage is one.
    pub scene: Option<Box<LoadedScene>>,
    /// A module's plan, committed by `world`, and what plans the modules
    /// its doors lead to.
    pub plan: Option<Box<session::Plan>>,
    pub installer: Option<Arc<Installer>>,
    /// The players a world on this stage has (a module's plan made room for
    /// as many at the arrival).
    pub seats: u8,
    /// Every player's sheet (the dev soldier unless `with_sheet`).
    pub sheet: sim::combat::Sheet,
    /// What the seats past the first play (`Avatars` unless `with_guests`).
    pub guests: sim::Guests,
    /// A duel: seat 1 stands this many units ahead of seat 0, facing it.
    pub face_off: Option<f32>,
}

/// How far apart the duel stage's players start (units): in reach of a
/// swing.
const DUEL_APART: f32 = 56.0;

/// The duel stage's level: its floor (`course::duel`), friendly fire full
/// (players hurt, clash with and lock each other).
pub fn duel_level(anims: Arc<AnimTable>) -> sim::Level {
    sim::Level::new("duel", Arc::new(crate::course::duel()), anims)
        .with_friendly_fire(sim::combat::FriendlyFire::Full)
}

pub(crate) const SANDBOX_PREFIX: &str = "sandbox@";
pub(crate) const SANDBOX_TERMINAL_TEMPLATE: &str = "kjk_sb_terminal";
pub(crate) const SANDBOX_BENCH_TEMPLATE: &str = "kjk_sb_bench";
pub(crate) const BENCH_SOURCE_MODULE: &str = "tar_m02af";
pub(crate) const BENCH_SOURCE_TEMPLATE: &str = "reptab002";
pub(crate) const TSL_TERMINAL_MODULE: &str = "101per";
pub(crate) const TSL_TERMINAL_TEMPLATE: &str = "comppnl003";
pub(crate) const TSL_BENCH_MODULE: &str = "203tel";
pub(crate) const TSL_BENCH_TEMPLATE: &str = "plc_workb_rep";

pub(crate) fn isolated_sandbox(level: &sim::Level) -> bool {
    crate::save_view::sandbox()
        && level
            .arena_rules()
            .is_some_and(|rules| rules.workbench.is_some())
}

pub(crate) fn sandbox_destination(
    name: &str,
) -> Option<(vfs::Game, &'static ui::sandbox::Destination)> {
    let id = if name == "sandbox-dune" {
        "tat_m18aa"
    } else {
        name.strip_prefix(SANDBOX_PREFIX)?
    };
    if let Some((mode, id)) = id.split_once('/') {
        let game = vfs::Game::from_key(mode)?;
        if !matches!(game, vfs::Game::Kotor1 | vfs::Game::Kotor2) {
            return None;
        }
        Some((game, ui::sandbox::destination_by_id(id)?))
    } else {
        let destination = ui::sandbox::destination_by_id(id)?;
        Some((destination.game, destination))
    }
}

impl Stage {
    /// The I13 test course (`course`), for `seats` players.
    pub fn course(anims: Arc<AnimTable>, seats: u8) -> Stage {
        let world = crate::course::course();
        let model = crate::course::model(&world);
        Stage {
            name: "course".into(),
            level: sim::Level::new("course", Arc::new(world), anims),
            spawn: [0.0, 0.0, 0.0],
            yaw: 90.0,
            model: Some(model),
            scene: None,
            plan: None,
            installer: None,
            seats,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            face_off: None,
        }
    }

    /// The duel floor (`duel_level`) for `seats` players, seat 0 at its
    /// middle looking along +X, seat 1 facing it (`face_off`).
    pub fn duel(anims: Arc<AnimTable>, seats: u8) -> Stage {
        let level = duel_level(anims);
        Stage {
            name: "duel".into(),
            model: Some(crate::course::model(&crate::course::duel())),
            level,
            spawn: [0.0; 3],
            yaw: 0.0,
            scene: None,
            plan: None,
            installer: None,
            seats,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            face_off: Some(DUEL_APART),
        }
    }

    /// A Jedi Academy level (`ja:t1_sour`) for `seats` players: its
    /// collision and its floor's navigation mesh
    /// (`asset_ja::level_collision`), drawn as the viewer draws it
    /// (`viewer_ja::level_parts`), the player at the level's start. Its
    /// doors are a module's doors (`ja_module`), which a character opens
    /// by using them. Its lifts stay where they rest.
    pub fn ja_level(
        discovery: &Discovery,
        name: &str,
        anims: Arc<AnimTable>,
        seats: u8,
    ) -> Result<Stage, String> {
        let parts = crate::viewer_ja::level_parts(discovery, name)?;
        let (spawn, facing) = parts
            .start
            .ok_or(format!("{}: the level has no player start", parts.path))?;
        let built = asset_ja::level_collision::collision(&parts.bsp);
        let nav = built.nav(sim::walk::CLEARANCE * collision::UNIT);
        let name = format!("ja:{name}");
        let movers = asset_ja::movers::movers(&parts.bsp);
        let module = ja_module(&name, &movers, (spawn, facing), seats);
        // The level and its sky are drawn as the viewer draws them: the
        // stage's scene, as a module's is.
        let scene = crate::viewer_ja::level_scene(
            parts.path,
            parts.model,
            parts.sky,
            parts.doors,
            parts.textures,
            parts.start,
            Vec::new(),
        );
        Ok(Stage {
            level: sim::Level::new(&name, Arc::new(built.level), anims)
                .with_nav(nav)
                .with_module(module),
            name,
            spawn,
            yaw: facing[1].atan2(facing[0]).to_degrees(),
            model: None,
            scene: Some(Box::new(scene)),
            plan: None,
            installer: None,
            seats,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            face_off: None,
        })
    }

    /// The probes' ring (`stage::ring`) for `seats` players: what
    /// `kjk play --replay` draws a probe's bout on.
    pub fn ring(anims: Arc<AnimTable>, seats: u8) -> Stage {
        Stage {
            name: "ring".into(),
            model: Some(crate::course::model(&crate::course::ring())),
            level: crate::stage::ring(&anims),
            spawn: [0.0; 3],
            yaw: 0.0,
            scene: None,
            plan: None,
            installer: None,
            seats,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            face_off: None,
        }
    }

    /// A KOTOR module's entry area (K1's or TSL's, by which install has
    /// it: `installs::game_of_module`), `seats` players arriving at `arrival`
    /// (a door or waypoint tag) or its entry, its encounters planned for
    /// `players` (I30 P21); the scene only when `scene`.
    pub fn module(
        discovery: &Discovery,
        module: &str,
        arrival: Option<&str>,
        anims: Arc<AnimTable>,
        scene: bool,
        seats: u8,
        players: u8,
    ) -> Result<Stage, String> {
        Self::module_with_profile_and_modes(
            discovery,
            module,
            arrival,
            anims,
            scene,
            seats,
            players,
            None,
            None,
            &sim::CombatModeRegistry::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn module_with_profile_and_modes(
        discovery: &Discovery,
        module: &str,
        arrival: Option<&str>,
        anims: Arc<AnimTable>,
        scene: bool,
        seats: u8,
        players: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        bake: Option<&std::path::Path>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        let installer = crate::launch_times::timed("kotor stage/installer", || {
            let game = crate::installs::game_of_module_for(discovery, module, profile);
            Installer::open_with_profile(discovery, game, anims, true, profile).map(|installer| {
                installer
                    .with_bake_folder(bake.map(std::path::Path::to_path_buf))
                    .with_combat_modes(combat_modes.clone())
            })
        })?;
        Self::from_installer(installer, module, arrival, scene, seats, players)
    }

    fn from_installer(
        installer: Installer,
        module: &str,
        arrival: Option<&str>,
        scene: bool,
        seats: u8,
        players: u8,
    ) -> Result<Stage, String> {
        let installer = Arc::new(installer);
        let request = installer
            .request(module, arrival, seats)
            .with_players(players);
        let prepared = installer.prepare(&request, scene)?;
        prepared.record("kotor stage");
        let Prepared { plan, scene, .. } = prepared;
        let module_data = plan.level.module().cloned().expect("a plan has its module");
        // Looking the arrival's way from the start, the first commands'
        // angles are the world's.
        let (spot, _) = module_data.entry_for(arrival);
        Ok(Stage {
            name: module.to_string(),
            level: plan.level.clone(),
            spawn: spot.position,
            yaw: spot.yaw,
            model: None,
            scene: scene.map(Box::new),
            plan: Some(Box::new(plan)),
            installer: Some(installer),
            seats,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            face_off: None,
        })
    }

    /// The combat arena (`crate::arena`) for `seats` players, on the data
    /// of `module`'s plan (`arena::BASE_MODULE`, K1's, unless asked), the
    /// arena's Jedi playing.
    pub fn arena(
        discovery: &Discovery,
        module: &str,
        anims: Arc<AnimTable>,
        seats: u8,
    ) -> Result<Stage, String> {
        Self::arena_with_profile_and_modes(
            discovery,
            module,
            anims,
            seats,
            None,
            &sim::CombatModeRegistry::new(),
        )
    }

    fn arena_with_profile_and_modes(
        discovery: &Discovery,
        module: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::arena;
        let game = crate::installs::game_of_module_for(discovery, module, profile);
        let installer = Arc::new(
            Installer::open_with_profile(discovery, game, anims.clone(), true, profile)?
                .with_combat_modes(combat_modes.clone()),
        );
        let prepared = installer.prepare(&installer.request(module, None, seats), false)?;
        let level = arena::level(&prepared.plan.level, anims)?;
        let sheet = arena::sheet_for(&level);
        let world = arena::collision();
        Ok(Stage {
            name: "arena".into(),
            model: Some(crate::course::model(&world)),
            level,
            spawn: arena::SPAWN,
            yaw: arena::YAW,
            scene: None,
            plan: None,
            installer: Some(installer),
            seats,
            sheet,
            guests: sim::Guests::Avatars,
            face_off: None,
        })
    }

    /// The floors stage (`crate::floor_arena`): a patch of each floor of
    /// both games, on the arena's data, rules and Jedi.
    pub fn floors(
        discovery: &Discovery,
        anims: Arc<AnimTable>,
        seats: u8,
    ) -> Result<Stage, String> {
        Self::floors_with_profile_and_modes(
            discovery,
            anims,
            seats,
            None,
            &sim::CombatModeRegistry::new(),
        )
    }

    fn floors_with_profile_and_modes(
        discovery: &Discovery,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::{arena, floor_arena};
        let module = arena::BASE_MODULE;
        let game = crate::installs::game_of_module_for(discovery, module, profile);
        let installer = Arc::new(
            Installer::open_with_profile(discovery, game, anims.clone(), true, profile)?
                .with_combat_modes(combat_modes.clone()),
        );
        let prepared = installer.prepare(&installer.request(module, None, seats), false)?;
        let world = floor_arena::collision();
        let mut notes = Vec::new();
        let model = floor_arena::model(discovery, &world, &mut notes);
        for note in notes {
            bevy::log::warn!("{note}");
        }
        let level = arena::on_floor(
            &prepared.plan.level,
            anims,
            floor_arena::NAME,
            world,
            floor_arena::nav(),
        )?;
        Ok(Stage {
            name: floor_arena::NAME.into(),
            model: Some(model),
            level,
            spawn: arena::SPAWN,
            yaw: arena::YAW,
            scene: None,
            plan: None,
            installer: Some(installer),
            seats,
            sheet: arena::sheet_for(&prepared.plan.level),
            guests: sim::Guests::Avatars,
            face_off: None,
        })
    }

    /// The arena's rules and Jedi on a real area (`arena@MODULE`, and the
    /// sandbox): the module's rooms, lightmaps and lights as they are, its
    /// event scripts gone, so fights and their lights can be tried in a lit
    /// or a dark place. Its own creatures stay until `arena clear` (F6) takes them; a
    /// body falling far below the arrival dies there.
    pub fn module_arena(
        discovery: &Discovery,
        module: &str,
        arrival: Option<&str>,
        anims: Arc<AnimTable>,
        scene: bool,
        seats: u8,
    ) -> Result<Stage, String> {
        Self::module_arena_with_profile(
            discovery,
            module,
            arrival,
            anims,
            scene,
            seats,
            None,
            None,
            &sim::CombatModeRegistry::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn module_arena_with_profile(
        discovery: &Discovery,
        module: &str,
        arrival: Option<&str>,
        anims: Arc<AnimTable>,
        scene: bool,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        bake: Option<&std::path::Path>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        let mut stage = Stage::module_with_profile_and_modes(
            discovery,
            module,
            arrival,
            anims,
            scene,
            seats,
            1,
            profile,
            bake,
            combat_modes,
        )?;
        stage = stage.with_arena_rules()?;
        stage.sheet = crate::arena::sheet_for(&stage.level);
        Ok(stage)
    }

    fn with_arena_rules(mut self) -> Result<Stage, String> {
        let mut data = self
            .level
            .module()
            .ok_or("the module has no data")?
            .as_ref()
            .clone();
        data.module_scripts.clear();
        data.area_scripts.clear();
        let rules = sim::arena::Rules {
            respawn: self.spawn,
            yaw: self.yaw,
            pit: self.spawn[2] - ARENA_PIT_BELOW,
            respawn_ms: crate::arena::RESPAWN_MS,
            terminal: None,
            workbench: None,
        };
        self.level = self.level.clone().with_module(data).with_arena(rules);
        if let Some(plan) = &mut self.plan {
            plan.level = self.level.clone();
        }
        Ok(self)
    }

    /// `course`, `duel`, a Jedi Academy level (`ja:t1_sour`), or a KOTOR 1
    /// module (e.g. `end_m01aa`), for
    /// `seats` players; a module's encounters are planned for `players`
    /// (the stages without a module have none).
    pub fn named(
        discovery: &Discovery,
        name: &str,
        arrival: Option<&str>,
        anims: Arc<AnimTable>,
        scene: bool,
        seats: u8,
        players: u8,
    ) -> Result<Stage, String> {
        Self::named_with_profile(discovery, name, arrival, anims, scene, seats, players, None)
    }

    /// [`Self::named`] using `profile` (when provided) to mount virtual
    /// mod layers for KOTOR module installs.
    #[allow(clippy::too_many_arguments)]
    pub fn named_with_profile(
        discovery: &Discovery,
        name: &str,
        arrival: Option<&str>,
        anims: Arc<AnimTable>,
        scene: bool,
        seats: u8,
        players: u8,
        profile: Option<&crate::profile::LoadedProfile>,
    ) -> Result<Stage, String> {
        Self::named_with_profile_and_bake(
            discovery, name, arrival, anims, scene, seats, players, profile, None,
        )
    }

    /// [`Self::named_with_profile`] with an optional `--bake <folder>` override.
    #[allow(clippy::too_many_arguments)]
    pub fn named_with_profile_and_bake(
        discovery: &Discovery,
        name: &str,
        arrival: Option<&str>,
        anims: Arc<AnimTable>,
        scene: bool,
        seats: u8,
        players: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        bake: Option<&std::path::Path>,
    ) -> Result<Stage, String> {
        Self::named_with_profile_and_modes(
            discovery,
            name,
            arrival,
            anims,
            scene,
            seats,
            players,
            profile,
            bake,
            &sim::CombatModeRegistry::new(),
        )
    }

    /// [`Self::named_with_profile_and_bake`] attaching built-in native
    /// `combat_modes` to the stage's level and installer.
    #[allow(clippy::too_many_arguments)]
    pub fn named_with_profile_and_modes(
        discovery: &Discovery,
        name: &str,
        arrival: Option<&str>,
        anims: Arc<AnimTable>,
        scene: bool,
        seats: u8,
        players: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        bake: Option<&std::path::Path>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        if let Some((game, destination)) = sandbox_destination(name) {
            let other = if game == vfs::Game::Kotor1 {
                vfs::Game::Kotor2
            } else {
                vfs::Game::Kotor1
            };
            let map_install = if discovery.get(other).is_some() {
                Some(Installer::open_with_profile(
                    discovery,
                    other,
                    anims.clone(),
                    true,
                    None,
                )?)
            } else {
                None
            };
            let installer = Installer::open_with_profile(discovery, game, anims, true, profile)?
                .with_bake_folder(bake.map(std::path::Path::to_path_buf))
                .with_combat_modes(combat_modes.clone())
                .with_sandbox_travel(map_install);
            return Stage::from_installer(
                installer,
                destination.module,
                destination.arrival,
                scene,
                seats,
                players,
            );
        }
        if name.starts_with(SANDBOX_PREFIX) {
            return Err(format!("Unknown Sandbox destination: {name}"));
        }
        let mut stage = match name {
            "course" => Ok(Stage::course(anims, seats)),
            "duel" => Ok(Stage::duel(anims, seats)),
            "ring" => Ok(Stage::ring(anims, seats)),
            "arena" => Stage::arena_with_profile_and_modes(
                discovery,
                crate::arena::BASE_MODULE,
                anims,
                seats,
                profile,
                combat_modes,
            ),
            crate::floor_arena::NAME => {
                Stage::floors_with_profile_and_modes(discovery, anims, seats, profile, combat_modes)
            }
            crate::arena::SANDBOX => Stage::module_arena_with_profile(
                discovery,
                crate::arena::SANDBOX_MODULE,
                arrival.or(Some(crate::arena::SANDBOX_ARRIVAL)),
                anims,
                scene,
                seats,
                profile,
                bake,
                combat_modes,
            )
            .and_then(|stage| {
                let installer = stage.installer.clone().ok_or("Sandbox has no installer")?;
                stage.with_debug_terminal(&installer, false)
            })
            .and_then(Stage::isolate_sandbox),
            _ if let Some(level) = name.strip_prefix("ja:") => {
                Stage::ja_level(discovery, level, anims, seats)
            }
            _ if let Some(base) = name.strip_prefix("arena:") => {
                Stage::arena_with_profile_and_modes(
                    discovery,
                    base,
                    anims,
                    seats,
                    profile,
                    combat_modes,
                )
            }
            _ if let Some(module) = name.strip_prefix("arena@") => {
                Stage::module_arena_with_profile(
                    discovery,
                    module,
                    arrival,
                    anims,
                    scene,
                    seats,
                    profile,
                    bake,
                    combat_modes,
                )
            }
            module => Stage::module_with_profile_and_modes(
                discovery,
                module,
                arrival,
                anims,
                scene,
                seats,
                players,
                profile,
                bake,
                combat_modes,
            ),
        }?;
        if (!combat_modes.is_empty() || combat_modes.has_builtin_modes())
            && !stage.level.combat_modes().has_builtin_modes()
        {
            stage.level = stage.level.with_combat_modes(combat_modes.clone());
            if let Some(plan) = &mut stage.plan {
                plan.level = stage.level.clone();
            }
        }
        Ok(stage)
    }

    /// The stage with the module's creatures tagged in `hostile` and
    /// `allies` turned (`with_factions`) before its first install.
    pub fn with_factions(mut self, hostile: &[String], allies: &[String]) -> Stage {
        self.level = with_factions(&self.level, hostile, allies);
        if let Some(plan) = &mut self.plan {
            plan.level = self.level.clone();
        }
        self
    }

    /// Marks this stage (and its installer, for future area transitions) as
    /// running under a JA-free session policy that locks Odyssey-native combat
    /// modes non-switchable in the simulation.
    pub fn with_odyssey_only(mut self, odyssey_only: bool) -> Stage {
        self.level = self.level.with_odyssey_only(odyssey_only);
        if let Some(plan) = &mut self.plan {
            plan.level = self.level.clone();
        }
        if let Some(installer) = &self.installer {
            installer.set_odyssey_only(odyssey_only);
        }
        self
    }

    /// The stage with none of its module's own creatures: an empty floor
    /// to call foes onto (the sandbox; Malak waits in his hall otherwise).
    ///
    /// Creature placements are skipped when the module is installed rather
    /// than removed from `ModuleData::placements`, so every door, placeable,
    /// and trigger keeps the placement index that matches the collision level
    /// and scene models.
    pub fn without_creatures(mut self) -> Stage {
        if self.level.module().is_none() {
            return self;
        }
        self.level = self.level.clone().without_creatures();
        if let Some(plan) = &mut self.plan {
            plan.level = self.level.clone();
        }
        self
    }

    /// Prepare each destination with the same rules as the starting module.
    pub(crate) fn sandbox_level(
        installer: &Installer,
        level: sim::Level,
        arrival: Option<&str>,
        seats: u8,
    ) -> Result<sim::Level, String> {
        let module = level.module().ok_or("Sandbox has no module")?;
        let (spot, _) = module.entry_for(arrival);
        let stage = Stage {
            name: module.name.clone(),
            level,
            spawn: spot.position,
            yaw: spot.yaw,
            model: None,
            scene: None,
            plan: None,
            installer: None,
            seats,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            face_off: None,
        };
        let stage = stage.strip_sandbox_events()?.with_arena_rules()?;
        Ok(stage.with_debug_terminal(installer, true)?.level)
    }

    /// Keep collision and renderer object IDs fixed, even for removed actors.
    fn strip_sandbox_events(mut self) -> Result<Stage, String> {
        let mut module = self
            .level
            .module()
            .ok_or("Sandbox has no module")?
            .as_ref()
            .clone();
        module.module_scripts.clear();
        module.area_scripts.clear();
        use sim::combat::sheet::factions::{FRIENDLY_1, HOSTILE_1};
        for (side, enemy) in [(HOSTILE_1, FRIENDLY_1), (FRIENDLY_1, HOSTILE_1)] {
            let (side, enemy) = (usize::from(side), usize::from(enemy));
            while module.repute.rows.len() <= side {
                module.repute.rows.push(Vec::new());
            }
            let row = &mut module.repute.rows[side];
            if row.len() <= enemy {
                row.resize(enemy + 1, rules::world::factions::UNLISTED_OTHER);
            }
            row[enemy] = 0;
        }
        use sim::module::{ObjectData, ObjectKind};
        for index in 0..module.placements.len() {
            let Some(object) = module.object_mut(index) else {
                continue;
            };
            if matches!(
                object.kind,
                ObjectKind::Creature | ObjectKind::Trigger | ObjectKind::Encounter
            ) {
                *object = ObjectData {
                    kind: ObjectKind::Waypoint,
                    ..ObjectData::unknown("", object.position, object.yaw)
                };
                continue;
            }
            object.scripts.clear();
            object.conversation.clear();
            object.link = None;
            if object.kind == sim::module::ObjectKind::Door {
                // These doors normally depend on an area script or a panel.
                if object.is_static_door() && object.state == 0 {
                    object.state = object.opening(None);
                }
                object.opens = sim::module::Opens::Yes;
                object.lock = None;
            }
        }
        self.level = self.level.clone().with_module(module);
        if let Some(library) = self.level.scripts() {
            let catalog = library.items();
            let pistol = match self.level.game() {
                sim::combat::passive::Game::Tsl => "w_blaste_01",
                _ => "g_w_blstrpstl001",
            };
            if let Some(pistol) = catalog.get(pistol) {
                let mut tool = pistol.clone();
                tool.template = sim::inventory::TOOL_BLASTER.into();
                tool.tag = tool.template.clone();
                tool.cased_tag = tool.template.clone();
                tool.name = u32::MAX;
                tool.needs.clear();
                tool.limits.clear();
                tool.droids = None;
                tool.upgrades.clear();
                tool.slot_kinds.clear();
                tool.parts.clear();
                tool.upgrade_level = 0;
                for weapon in [&mut tool.weapon, &mut tool.bare].into_iter().flatten() {
                    weapon.dice = 0;
                    weapon.bonus_dice = 0;
                    weapon.damage_bonus = 0;
                    weapon.proficiency = None;
                    weapon.specialization = None;
                }
                let items = sim::inventory::Catalog::new(catalog.iter().cloned().chain([tool]));
                self.level = self
                    .level
                    .clone()
                    .with_scripts((**library).clone().with_items(items));
            }
        }
        if let Some(plan) = &mut self.plan {
            plan.level = self.level.clone();
        }
        Ok(self)
    }

    fn isolate_sandbox(self) -> Result<Stage, String> {
        let stage = self.strip_sandbox_events()?;
        stage
            .installer
            .as_ref()
            .ok_or("Sandbox has no installer")?
            .lock_sandbox(stage.level.clone())?;
        Ok(stage)
    }

    /// Pick a visible spot on the arrival's floor, starting with the
    /// ordinary offset and rotating it in rooms where a wall is in the way.
    fn station_site(&self, preferred: [f32; 3], other: Option<[f32; 3]>) -> [f32; 3] {
        let Some(nav) = self.level.nav() else {
            return preferred;
        };
        let [x, y, z] = self.spawn;
        let sight_height = rules::DEFAULTS.interaction.using.middle_m;
        let reach = rules::items::containers::REACH;
        let dx = preferred[0] - x;
        let dy = preferred[1] - y;
        for scale in [1.0, 0.65, 0.4] {
            for degrees in [0.0, 45.0, -45.0, 90.0, -90.0, 135.0, -135.0, 180.0] {
                let (sin, cos) = sim::math::sin_cos_deg(degrees);
                let candidate = [
                    x + (dx * cos - dy * sin) * scale,
                    y + (dx * sin + dy * cos) * scale,
                    z,
                ];
                let Some(at) =
                    nav.nearest_point(candidate, (sight_height, sight_height), reach * 0.08, None)
                else {
                    continue;
                };
                if other.is_some_and(|other| sim::math::flat_distance(at, other) < reach * 0.4) {
                    continue;
                }
                let from = [x, y, z + sight_height];
                let to = [at[0], at[1], at[2] + sight_height];
                let sight = self.level.line(None, from, to);
                if sim::math::flat_distance(self.spawn, at) < reach
                    && sight.fraction >= 1.0
                    && !sight.start_solid
                {
                    return at;
                }
            }
        }
        preferred
    }

    /// The stage with the Debug Mode terminal (`arena::terminal`): KOTOR 1's
    /// Rakatan computer (`sim::arena::TERMINAL_TEMPLATE`), read from the
    /// KOTOR 1 install, renamed, with no
    /// scripts, conversation, lock, items or hit points of its own, so that
    /// a use of it opens the character page and nothing else. The arena's
    /// step makes it beside the arrival (`Rules::terminal`).
    fn with_debug_terminal(
        mut self,
        installer: &Installer,
        persistent: bool,
    ) -> Result<Stage, String> {
        let rules = self
            .level
            .arena_rules()
            .cloned()
            .ok_or("the stage has no arena rules")?;
        let tsl = installer.game == vfs::Game::Kotor2;
        let terminal_resolver;
        let (resolver, template) = if tsl {
            terminal_resolver = installer.resolver(TSL_TERMINAL_MODULE)?;
            (&terminal_resolver, TSL_TERMINAL_TEMPLATE)
        } else {
            (installer.base_resolver()?, sim::arena::TERMINAL_TEMPLATE)
        };
        let source = crate::modules::ResolverSource(resolver);
        let facts = session::placeable_facts(&source, template)
            .ok_or(format!("the install has no {template}"))?;
        // Use Sandbox-owned names to keep snapshot resolution from
        // choosing a same-named placeable from the destination's archives.
        // Dune Sea retains its existing save layout and resource names.
        let place_on_walkmesh = persistent && self.name != "tat_m18aa";
        let facts = sim::module::ObjectData {
            template: if place_on_walkmesh {
                SANDBOX_TERMINAL_TEMPLATE.into()
            } else {
                facts.template.clone()
            },
            tag: sim::arena::TERMINAL_TAG.into(),
            cased_tag: String::new(),
            name: crate::arena::TERMINAL_NAME.into(),
            scripts: Vec::new(),
            conversation: String::new(),
            inventory: Vec::new(),
            container: false,
            useable: true,
            lock: None,
            hit_points: None,
            ..facts
        };
        let (mut at, yaw) = crate::arena::terminal(self.spawn, self.yaw);
        if persistent {
            // Keep both Sandbox stations within range of the arrival point.
            let reach = rules::items::containers::REACH;
            let dx = at[0] - self.spawn[0];
            let dy = at[1] - self.spawn[1];
            let scale = (reach * 0.8 / dx.hypot(dy)).min(1.0);
            at[0] = self.spawn[0] + dx * scale;
            at[1] = self.spawn[1] + dy * scale;
        }
        let reflected_from = at;
        if place_on_walkmesh {
            at = self.station_site(at, None);
        }
        bevy::log::info!("the Debug Mode terminal stands at {at:?}, facing {yaw}");
        let terminal = sim::arena::Terminal {
            at,
            yaw,
            facts: Arc::new(facts),
        };
        let workbench = if persistent {
            let (module, template) = if tsl {
                (TSL_BENCH_MODULE, TSL_BENCH_TEMPLATE)
            } else {
                (BENCH_SOURCE_MODULE, BENCH_SOURCE_TEMPLATE)
            };
            let bench_resolver = installer.resolver(module)?;
            let bench_source = crate::modules::ResolverSource(&bench_resolver);
            let bench = session::placeable_facts(&bench_source, template)
                .ok_or("Sandbox workbench template is missing")?;
            let facing = self.yaw;
            let (sin, cos) = sim::math::sin_cos_deg(facing);
            let [x, y, z] = self.spawn;
            let (dx, dy) = (reflected_from[0] - x, reflected_from[1] - y);
            // Reflect the console offset across the player's forward axis.
            let forward = dx * cos + dy * sin;
            let at = [
                x + 2.0 * forward * cos - dx,
                y + 2.0 * forward * sin - dy,
                z,
            ];
            let at = if place_on_walkmesh {
                self.station_site(at, Some(terminal.at))
            } else {
                at
            };
            let facts = sim::module::ObjectData {
                template: if place_on_walkmesh {
                    SANDBOX_BENCH_TEMPLATE.into()
                } else {
                    bench.template.clone()
                },
                tag: sim::arena::WORKBENCH_TAG.into(),
                placed_tag: String::new(),
                cased_tag: String::new(),
                name: "Upgrade Workbench".into(),
                scripts: Vec::new(),
                conversation: String::new(),
                inventory: Vec::new(),
                container: false,
                useable: true,
                lock: None,
                hit_points: None,
                ..bench
            };
            bevy::log::info!("the Sandbox workbench stands at {at:?}");
            Some(sim::arena::Terminal {
                at,
                yaw,
                facts: Arc::new(facts),
            })
        } else {
            None
        };
        let rules = sim::arena::Rules {
            terminal: Some(terminal),
            workbench,
            ..rules
        };
        self.level = self.level.clone().with_arena(rules);
        if let Some(plan) = &mut self.plan {
            plan.level = self.level.clone();
        }
        Ok(self)
    }

    /// The stage with every player as `sheet`.
    pub fn with_sheet(mut self, sheet: sim::combat::Sheet) -> Stage {
        self.sheet = sheet;
        // An arena's Jedi knows the KOTOR 2 powers its data casts too, and
        // no power its data lacks.
        if self.level.arena_rules().is_some()
            && self.sheet.powers.rows().next().is_some()
            && let Some(library) = self.level.scripts()
        {
            self.sheet.powers = crate::arena::with_level_powers(self.sheet.powers, library);
        }
        self
    }

    /// The stage with the seats past the first playing as `guests`.
    pub fn with_guests(mut self, guests: sim::Guests) -> Stage {
        self.guests = guests;
        self
    }

    /// A new world of the stage's players: in the course at its spawn (on
    /// the duel floor facing off), in a module committed from its plan
    /// (the first install).
    pub fn world(&self, seed: u64) -> Result<(SimWorld, Option<Announcement>), String> {
        self.world_with_rules(seed, Arc::new(rules::RuleBook::defaults()))
    }

    /// [`Self::world`] constructed with a runtime [`rules::RuleBook`].
    pub fn world_with_rules(
        &self,
        seed: u64,
        rulebook: Arc<rules::RuleBook>,
    ) -> Result<(SimWorld, Option<Announcement>), String> {
        let config = WorldConfig {
            seed,
            seats: self.seats,
            wanderers: 0,
            spawn: self.spawn,
            yaw: self.yaw,
            sheet: self.sheet,
            guests: self.guests,
        };
        match &self.plan {
            // A Jedi Academy level's doors are a module's objects: the world
            // installs the module, as a plan's commit would.
            None if self.level.module().is_some() => {
                let mut world = SimWorld::new_with_rules(config, sim::Level::arena(), rulebook)
                    .map_err(|e| e.to_string())?;
                (world.install(self.level.clone(), None)).map_err(|e| e.to_string())?;
                Ok((world, None))
            }
            None => {
                let mut world = SimWorld::new_with_rules(config, self.level.clone(), rulebook)
                    .map_err(|e| e.to_string())?;
                if let Some(apart) = self.face_off {
                    world = face_off(&mut world, apart)?;
                }
                Ok((world, None))
            }
            Some(plan) => {
                let mut world = SimWorld::new_with_rules(config, sim::Level::arena(), rulebook)
                    .map_err(|e| e.to_string())?;
                let announcement = plan.commit(&mut world).map_err(|e| e.to_string())?;
                Ok((world, Some(announcement)))
            }
        }
    }
}

/// A Jedi Academy level's module, named `name`: its doors as door objects,
/// object `n` door `n` (`asset_ja::movers::doors`, whose brushes the
/// level's collision gives entity `n`), each opened by using it. A door
/// stands at the middle of its foot where it is closed, with a place to
/// use it from a metre out from each face (`Mover::sides`), and starts
/// open when the level says so. A door with a name (`targetname`) is
/// tagged with it, and any other `door` and its number. The module's entry
/// is the level's start: its place (metres, at the feet) and the way it
/// faces.
pub fn ja_module(
    name: &str,
    movers: &[asset_ja::movers::Mover],
    (start, facing): ([f32; 3], [f32; 2]),
    players: u8,
) -> sim::module::ModuleData {
    use sim::module::{ModuleData, ObjectData, ObjectKind, Opens, Placement, Spot};
    let placements = (asset_ja::movers::doors(movers).into_iter().enumerate())
        .map(|(number, door)| {
            let tag = match door.name.is_empty() {
                true => format!("door{number}"),
                false => door.name.to_ascii_lowercase(),
            };
            let metres = |point: [f32; 3]| point.map(|part| part * collision::UNIT);
            let away = 1.0 / collision::UNIT;
            Placement::Own(ObjectData {
                kind: ObjectKind::Door,
                tag,
                opens: Opens::Yes,
                state: u8::from(door.starts_open),
                use_points: door.sides(away).map(metres).to_vec(),
                ..ObjectData::unknown("", metres(door.foot()), 0.0)
            })
        })
        .collect();
    ModuleData {
        minutes_per_hour: 0,
        game: "kjk".to_string(),
        name: name.to_string(),
        title: String::new(),
        area: name.to_string(),
        area_title: String::new(),
        area_tag: String::new(),
        entry: Spot {
            position: start,
            yaw: facing[1].atan2(facing[0]).to_degrees(),
        },
        placements,
        templates: Default::default(),
        repute: Default::default(),
        force_costs: Vec::new(),
        force_items: Vec::new(),
        globals: Default::default(),
        module_scripts: Vec::new(),
        area_scripts: Vec::new(),
        players,
        map: None,
        traps: Vec::new(),
        bags: Vec::new(),
        area_stealth: Default::default(),
        ranges: Default::default(),
        force: Default::default(),
        disable_transit: false,
        unescapable: false,
        encounter_tables: Default::default(),
    }
}

/// `world` with seat 1 `apart` units ahead of seat 0, turned to face it
/// (a world without seat 1 as it is).
fn face_off(world: &mut SimWorld, apart: f32) -> Result<SimWorld, String> {
    let mut start = world.snapshot();
    let ps = |seat: u8| {
        start
            .entities
            .iter()
            .position(|entity| entity.kind == sim::Kind::Avatar(sim::Seat(seat)))
    };
    if let (Some(first), Some(second)) = (ps(0), ps(1))
        && let Some(me) = start.entities[first].player
    {
        let (sin, cos) = sim::math::sin_cos_deg(me.view[1]);
        let ahead = sim::math::mad(me.origin, apart, [cos, sin, 0.0]);
        start.entities[second].player = Some(sim::motion::MotionState::standing(
            ahead,
            me.view[1] + 180.0,
        ));
    }
    SimWorld::from_snapshot_with_rules(
        &start,
        world.level().clone(),
        Arc::new(world.rules().clone()),
    )
    .map_err(|e| e.to_string())
}

/// `world` with its module's creatures tagged in `tags` in the party, as
/// `AddAvailableNPCByObject` and `AddPartyMember` leave them (a party by
/// hand, until saves carry one): each a companion of the party table
/// following the first seat in the player's faction, going where it goes,
/// into the next module too. Its `NPC_*` number is the one the game's
/// `npc.2da` gives its tag (Carth is 2 in KOTOR), as the story's
/// `AddAvailableNPCByTemplate` would, so the scripts that add or remove
/// another number (the Endar Spire's take Trask, 0, away) leave it be; a
/// creature the table does not name takes the first free number. Made
/// again from its snapshot and script state, as a save loads; without
/// tags, as it is.
pub fn with_followers(
    mut world: SimWorld,
    tags: &[String],
    installer: Option<&Installer>,
) -> Result<SimWorld, String> {
    if tags.is_empty() || world.level().module().is_none() {
        return Ok(world);
    }
    let numbers = installer.map_or_else(Vec::new, npc_tags);
    let mut start = world.snapshot();
    let objects = sim::Instances::in_snapshot(world.level(), &start);
    let mut state = world.script_state().clone();
    let party = &mut state.party;
    let mut followers = 0;
    for entity in &mut start.entities {
        let Some(object) = objects.of_entity(entity).filter(|object| {
            object.kind == sim::module::ObjectKind::Creature
                && tags.iter().any(|t| t.eq_ignore_ascii_case(&object.tag))
        }) else {
            continue;
        };
        let Some(fighter) = entity.fighter.as_mut() else {
            continue;
        };
        let free = |npc: &u8| !party.available.contains_key(npc);
        let npc = numbers
            .iter()
            .position(|tag| tag.eq_ignore_ascii_case(&object.tag))
            .and_then(|row| u8::try_from(row).ok())
            .filter(free)
            .or_else(|| (0..=u8::MAX).find(free))
            .ok_or("no free NPC number")?;
        let companion = sim::script::party::Npc {
            template: object.template.to_ascii_lowercase(),
            object: None,
            kept: None,
            template_data: None,
        };
        party.available.insert(npc, companion);
        if !party.join(npc, entity.id.0) {
            return Err(format!("--follow {}: the party is full", object.tag));
        }
        fighter.mind.leader = Some(sim::Seat(0));
        fighter.faction = Some(factions::PLAYER);
        followers += 1;
    }
    if followers == 0 {
        return Err(format!(
            "--follow {}: no creature has that tag",
            tags.join(", ")
        ));
    }
    let mut world =
        SimWorld::from_snapshot(&start, world.level().clone()).map_err(|e| e.to_string())?;
    world.set_script_state(state);
    Ok(world)
}

/// The companions' tags by `NPC_*` number, from the game's `npc.2da` (its
/// row is the number); none when the table cannot be read.
pub(crate) fn npc_tags(installer: &Installer) -> Vec<String> {
    let Some(table) = installer
        .base_resolver()
        .ok()
        .and_then(|resolver| resolver.two_da("npc"))
    else {
        return Vec::new();
    };
    (0..table.cells.len())
        .map(|row| table.resref(row, "tag").unwrap_or_else(String::new))
        .collect()
}

/// A module's level with the creatures tagged in `hostile` turned to the
/// first hostile faction and those in `allies` to the player's: what a
/// trigger's `ChangeToStandardFaction` does before a fight, until scripts
/// run (I16). The level's digest changes with it. A level without a
/// module, or no tags, comes back as it is.
pub fn with_factions(level: &sim::Level, hostile: &[String], allies: &[String]) -> sim::Level {
    let Some(module) = level
        .module()
        .filter(|_| !(hostile.is_empty() && allies.is_empty()))
    else {
        return level.clone();
    };
    let tagged = |tags: &[String], tag: &str| tags.iter().any(|t| t.eq_ignore_ascii_case(tag));
    let mut data = module.as_ref().clone();
    let picked = |object: &sim::module::ObjectData| {
        object.sheet.is_some() && (tagged(hostile, &object.tag) || tagged(allies, &object.tag))
    };
    data.change_each(picked, |_, object| {
        let hostile = tagged(hostile, &object.tag);
        if let Some(sheet) = object.sheet.as_mut() {
            sheet.faction = if hostile {
                factions::HOSTILE_1
            } else {
                factions::PLAYER
            };
        }
    });
    // Everything else the level has (its navigation mesh) stays.
    level.clone().with_module(data)
}

/// The movement animations' lengths from JA's `_humanoid` skeleton, and
/// where the soles stand in each one's first frame (the talus bones, in
/// the model's frame: +X forward, +Y left, units), with the sim's
/// skeleton as `anims` has it: a recording made with this table replays
/// with that one (the level's digest covers both).
pub fn anim_table(files: &Files, gla: &Gla, cfg: &AnimationConfig) -> Result<AnimTable, String> {
    let table = table_of(gla, cfg);
    let skeleton = crate::skeleton::skeleton_data(files, &sim::combat::saber::blades::SABERS)?;
    Ok(table.with_skeleton(Arc::new(skeleton)))
}

/// `anim_table` from a loaded skeleton and its `animation.cfg`.
pub fn table_of(gla: &Gla, cfg: &AnimationConfig) -> AnimTable {
    let feet = [
        gla.bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("ltalus")),
        gla.bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("rtalus")),
    ];
    let root = gla
        .bones
        .iter()
        .position(|b| b.name.eq_ignore_ascii_case("model_root"));
    AnimTable::from_lookup(|name| {
        let sequence = cfg
            .sequences
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))?;
        let timed = sim_sequence(sequence);
        let feet = match (feet, root) {
            ([Some(left), Some(right)], Some(root)) => {
                let mut player = asset_ja::g2::Player::new(gla);
                player.set(root, sequence, 0.0, 0.0, 1.0);
                let pose = player.pose(0.0);
                let sole = |bone| {
                    let p = player.bone_point(&pose, bone) / asset_ja::UNIT;
                    // JA's model space faces −Y with its left at +X.
                    [-p.y, p.x]
                };
                Some([sole(left), sole(right)])
            }
            _ => None,
        };
        Some(AnimInfo {
            first_frame: timed.first_frame,
            frames: timed.frames,
            frame_lerp: timed.frame_lerp,
            feet,
            looping: timed.looping,
        })
    })
}

/// An `animation.cfg` sequence as a part is handed it: its frames, its
/// milliseconds a frame (`ceil(1000 / fps)`, `floor` backward; a rate of
/// 0 read as 1), and whether it loops (a loop frame other than -1).
pub fn sim_sequence(sequence: &fmt_ja::animation_cfg::Sequence) -> sim::skeleton::Sequence {
    let fps = match sequence.frames_per_second {
        0 => 1.0,
        fps => fps as f32,
    };
    let frame_lerp = if fps < 0.0 {
        (1000.0 / fps).floor()
    } else {
        (1000.0 / fps).ceil()
    } as i32;
    sim::skeleton::Sequence {
        first_frame: sequence.first_frame,
        frames: sequence.frame_count,
        frame_lerp,
        looping: sequence.loop_frame != -1,
    }
}

/// JA's player skeleton and its `animation.cfg`, from the install.
#[cfg(feature = "probes")]
pub fn ja_skeleton(discovery: &Discovery) -> Result<(Gla, AnimationConfig), String> {
    let stack = crate::viewer_ja::stack(discovery)?;
    let files = Files::base(&stack);
    let (_, gla, gla_path) = crate::viewer_ja::glm_and_gla(&files, JA_BODY)?;
    Ok((gla, crate::viewer_ja::animation_cfg(&files, &gla_path)?))
}

/// The table from the JA install with the sim's skeleton (the hands'
/// bones and the sabers blades are placed from,
/// `sim::combat::saber::blades::SABERS`), or the stand-in (with why). With
/// Movie Duels installed and the sets wanted (`stance_sets::wanted`), the
/// table also holds Movie Duels' stance sets.
pub fn anims(discovery: &Discovery) -> (AnimTable, String) {
    let loaded = crate::viewer_ja::stack(discovery)
        .and_then(|stack| anims_of(&stack, crate::stance_sets::wanted()));
    match loaded {
        Ok((table, note)) => {
            let roll = table.get(sim::motion::Anim::BOTH_ROLL_F).length_ms();
            let lengths = format!("animation lengths from JA's {JA_BODY} (BOTH_ROLL_F {roll} ms)");
            (table, format!("{lengths}, {note}"))
        }
        Err(error) => (
            AnimTable::stand_in(),
            format!("stand-in animation lengths ({error})"),
        ),
    }
}

/// `anims`' table from `stack`, and what it holds besides the lengths. The
/// table and its skeleton come from JA's own files alone (`Files::base`),
/// so a mod folder (Movie Duels) never changes them. With `sets`, Movie
/// Duels' stance sets are attached and their frames lent to the skeleton.
fn anims_of(stack: &vfs::ja::JaStack, sets: bool) -> Result<(AnimTable, String), String> {
    let files = Files::base(stack);
    let (_, gla, gla_path) = crate::viewer_ja::glm_and_gla(&files, JA_BODY)?;
    let cfg = crate::viewer_ja::animation_cfg(&files, &gla_path)?;
    let table = table_of(&gla, &cfg);
    let skeleton = crate::skeleton::skeleton_data(&files, &sim::combat::saber::blades::SABERS);
    Ok(match skeleton {
        Ok(skeleton) => {
            let table = table.with_skeleton(Arc::new(skeleton));
            if sets {
                let (table, _, note) = with_stance_sets(table, &Files::new(stack), &gla, &cfg);
                (table, format!("its skeleton and sabers, {note}"))
            } else {
                (table, "its skeleton and sabers".into())
            }
        }
        Err(error) => (table, format!("no skeleton ({error})")),
    })
}

/// `table` with Movie Duels' stance sets from `all` (the whole stack's
/// files) attached and their frames lent to its skeleton, which `gla` and
/// `cfg` (JA's own) were made from. Also the view's skeleton with the same
/// frames lent, and a note of what was loaded. Each of the loader's notes
/// goes to the log. When the sets cannot be loaded, the table stays as it
/// is and the note says why.
pub fn with_stance_sets(
    table: AnimTable,
    all: &Files,
    gla: &Gla,
    cfg: &AnimationConfig,
) -> (AnimTable, Option<Gla>, String) {
    let Some(skeleton) = table.skeleton().cloned() else {
        return (table, None, "no stance sets (no skeleton)".into());
    };
    match crate::stance_sets::load(all, gla, cfg, skeleton) {
        Ok(loaded) => {
            for note in &loaded.notes {
                bevy::log::info!(target: "stance_sets", "{note}");
            }
            let note = loaded.notes.last().cloned().unwrap_or(String::new());
            let table = table
                .with_skeleton(Arc::new(loaded.skeleton))
                .with_stances(Arc::new(loaded.sets));
            (table, Some(loaded.gla), note)
        }
        Err(why) => {
            bevy::log::warn!(target: "stance_sets", "{why}");
            (table, None, format!("no stance sets ({why})"))
        }
    }
}

/// A mod folder beside JA's `base/` leaves the sim's animation table, its
/// skeleton and blades as they are. The table is built three ways: without
/// the mod folder, with it and the stance sets off, and with it and the
/// sets attached. All three have the same table digest, and a level built
/// from each has the same digest. The third holds at least one set.
/// Skipped where this machine's JA has no Movie Duels beside it.
#[cfg(feature = "probes")]
pub fn mod_probes() -> sim::probe::Checks {
    vec![("a mod leaves the sim's animations", mod_leaves_anims())]
}

#[cfg(feature = "probes")]
fn mod_leaves_anims() -> Result<String, String> {
    const GLA: &str = "models/players/_humanoid/_humanoid.gla";
    let discovery = crate::discover();
    let Some(install) = discovery
        .get(vfs::Game::JediAcademy)
        .filter(|install| install.movie_duels())
    else {
        return Ok("skipped: no Movie Duels beside Jedi Academy here".into());
    };
    let index = |plain: bool| {
        vfs::DirIndex::of_install(install)
            .map(|index| if plain { index.without_ja_mod() } else { index })
            .map_err(|error| error.to_string())
    };
    let build = |plain: bool, sets: bool| {
        let stack = vfs::ja::JaStack::open(&index(plain)?);
        let over = stack
            .all()
            .get(GLA)
            .is_some_and(|found| !found.shadowed.is_empty());
        let (table, _) = anims_of(&stack, sets)?;
        Ok::<_, String>((table, over))
    };
    let (without, _) = build(true, false)?;
    let (off, over) = build(false, false)?;
    let (with, _) = build(false, true)?;
    let hex = |digest: [u8; 32]| {
        digest[..6]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    if !over {
        return Err(format!(
            "Movie Duels' {GLA} does not lie over base/'s: nothing was tried"
        ));
    }
    let level = |table: &AnimTable| {
        let arena = sim::Level::arena();
        sim::Level::new("m6", arena.collision().clone(), Arc::new(table.clone())).digest()
    };
    let tables = [&without, &off, &with];
    let digests = tables.map(|table| (table.digest(), level(table)));
    let sets = with.stances().map_or(0, |sets| sets.len());
    if digests.iter().any(|digest| *digest != digests[0]) {
        return Err(format!(
            "the digests differ: without the mod {}, with it and the sets off {}, with the sets {}",
            hex(digests[0].0),
            hex(digests[1].0),
            hex(digests[2].0)
        ));
    }
    if sets == 0 || off.stances().is_some() || without.stances().is_some() {
        return Err(format!(
            "the table with the sets holds {sets}, and the others hold some: {} {}",
            off.stances().is_some(),
            without.stances().is_some()
        ));
    }
    Ok(format!(
        "the same table ({}) and level digest without Movie Duels, with it and the sets off, and with its {sets} stance sets",
        hex(digests[0].0)
    ))
}

/// The floor the bouts stand on: 40 m square, the JA skeleton's lengths
/// and sabers, friendly fire full (`kjk play --replay` draws it as the
/// `ring` stage).
pub fn ring(anims: &std::sync::Arc<sim::motion::AnimTable>) -> sim::Level {
    let floor = collision::BoxWorld::floor(RING_HALF, 0.0, 1.0);
    sim::Level::new("ring", std::sync::Arc::new(floor), anims.clone())
        .with_friendly_fire(sim::combat::damage::FriendlyFire::Full)
}

/// Half the ring's side (metres).
pub(crate) const RING_HALF: f32 = 20.0;
