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
use sim::motion::AnimTable;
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

/// `--stage rooms:<ship>` shows the rooms inside of a ship (`Stage::rooms`).
pub const ROOMS: &str = "rooms:";

/// `--stage port:<planet>` shows the port on a planet (`Stage::port`).
pub const PORT: &str = "port:";

/// `--stage sky:<body>` shows a planet, a moon, a star or a belt from space (`Stage::sky`).
pub const SKY: &str = "sky:";

/// `--stage wreck:<ship>` shows a ship that breaks up (`Stage::wreck`).
pub const WRECK: &str = "wreck:";

/// `--stage ship:<ship>` shows a ship from outside (`Stage::ship`).
pub const SHIP: &str = "ship:";

/// `--stage hatch:<pod>` has a pod in front of a port of a station (`Stage::hatch`).
pub const HATCH: &str = "hatch:";

/// `--stage fleet:<body>` shows 64 ships and a station in front of a body (`Stage::fleet`).
pub const FLEET: &str = "fleet:";

/// What a stage near a body of a star system shows: `BODY[@RADII[@DEGREES[@SHIPS]]]`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View<'a> {
    /// The id of the record of the body, or the last part of it.
    body: &'a str,
    /// How far away the middle of the body is, in its radii.
    radii: f64,
    /// How far the viewer has gone around the body from its day side.
    turned_deg: f64,
    ships: Option<usize>,
}

impl<'a> View<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        let mut words = text.split('@');
        let body = words.next().unwrap_or_default();
        let mut number = |usual: f64| match words.next() {
            Some(word) => (word.parse::<f64>()).map_err(|_| format!("`{word}` is no number")),
            None => Ok(usual),
        };
        let (radii, turned_deg) = (number(4.0)?, number(55.0)?);
        let ships = (words.next())
            .map(|word| (word.parse()).map_err(|_| format!("`{word}` is no number of ships")))
            .transpose()?;
        Ok(Self {
            body,
            radii,
            turned_deg,
            ships,
        })
    }
}

/// An area of a game in a world with flights, such as `in-space:liv_m99aa`. A player who joins a
/// server and is in such an area loads it by this name.
pub const IN_SPACE: &str = "in-space:";

/// A small module of KOTOR 2, for a stage with the ships of that game.
const TSL_MODULE: &str = "001ebo";

/// The game that a stage in space takes its scripts, creatures and ships from. It is the game of
/// the profile. Without a profile it is KOTOR, or KOTOR 2 on a computer that has only KOTOR 2.
pub(crate) fn space_game(
    discovery: &Discovery,
    profile: Option<&crate::profile::LoadedProfile>,
) -> vfs::Game {
    let has = |game| discovery.get(game).is_some();
    match profile {
        Some(loaded) => loaded.profile.game,
        None if has(vfs::Game::Kotor2) && !has(vfs::Game::Kotor1) => vfs::Game::Kotor2,
        None => vfs::Game::Kotor1,
    }
}

/// The id of the record of a ship. `name` is this id, or the name of one of kjk's ships.
fn ship_id(name: &str) -> String {
    match name.contains(':') {
        true => name.to_string(),
        false => format!("kjk.vehicles:vehicle/{name}"),
    }
}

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

/// Whether the stage `name` is an area of a game, and none of the stages that
/// kjk builds itself (`Stage::named_with_profile_and_modes`).
pub fn is_area(name: &str) -> bool {
    let built = [
        "course",
        "duel",
        "ring",
        "arena",
        crate::floor_arena::NAME,
        crate::space_arena::NAME,
        crate::arena::SANDBOX,
    ];
    let of_others = [
        "ja:", "arena:", "arena@", ROOMS, SKY, WRECK, SHIP, HATCH, FLEET,
    ];
    !built.contains(&name)
        && !server_port::is_port(name)
        && !of_others.iter().any(|start| name.starts_with(start))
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
        let (spawn, yaw) = asset_ja::level::start_pose(&parts.bsp)
            .ok_or(format!("{}: the level has no player start", parts.path))?;
        let built = asset_ja::level_collision::collision(&parts.bsp);
        let nav = built.nav(sim::walk::CLEARANCE * collision::UNIT);
        let name = format!("ja:{name}");
        let movers = asset_ja::movers::movers(&parts.bsp);
        let module = ja_module(&name, &movers, (spawn, yaw), seats);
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
            yaw,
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
        let in_space = module.strip_prefix(IN_SPACE);
        let module = in_space.unwrap_or(module);
        let installer = crate::launch_times::timed("kotor stage/installer", || {
            let game = crate::installs::game_of_module_for(discovery, module, profile);
            Installer::open_with_profile(discovery, game, anims, true, profile).map(|installer| {
                let installer = match in_space {
                    Some(_) => installer.in_space(),
                    None => installer,
                };
                installer
                    .with_bake_folder(bake.map(std::path::Path::to_path_buf))
                    .with_combat_modes(combat_modes.clone())
            })
        })?;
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
            (world, floor_arena::nav()),
            arena::entry(),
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

    /// The space stage (`crate::space_arena`): a landing pad and ships in open
    /// space, on the arena's data and Jedi.
    fn space(
        discovery: &Discovery,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        let module = match space_game(discovery, profile) {
            vfs::Game::Kotor2 => TSL_MODULE,
            _ => crate::arena::BASE_MODULE,
        };
        Self::space_of(discovery, module, anims, seats, profile, combat_modes)
    }

    /// The same with the scripts, the creatures and the ships of the game that has `module`.
    fn space_of(
        discovery: &Discovery,
        module: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::{arena, space_arena};
        let game = crate::installs::game_of_module_for(discovery, module, profile);
        let installer =
            Installer::open_with_profile(discovery, game, anims.clone(), true, profile)?
                .with_combat_modes(combat_modes.clone());
        let universe = space_arena::universe(installer.install(), anims.clone());
        // Ships fly from the stage to areas of the game and back.
        let installer = Arc::new(installer.with_stars(Arc::clone(&universe)));
        let prepared = installer.prepare(&installer.request(module, None, seats), false)?;
        let world = space_arena::collision();
        let scene = space_arena::scene(&world, &universe);
        let base = &prepared.plan.level;
        let floor = (world, space_arena::nav());
        let level = arena::on_floor(base, anims, space_arena::NAME, floor, space_arena::entry())?
            .with_arena(space_arena::rules())
            .with_kind(sim::CellKind::Space)
            .with_universe(universe)
            .with_crafts(space_arena::crafts());
        Ok(Stage {
            name: space_arena::NAME.into(),
            model: None,
            level,
            spawn: space_arena::SPAWN,
            yaw: space_arena::YAW,
            scene: Some(Box::new(scene)),
            plan: None,
            installer: Some(installer),
            seats,
            sheet: arena::sheet_for(&prepared.plan.level),
            guests: sim::Guests::Avatars,
            face_off: None,
        })
    }

    /// The rooms inside of a ship without the ship around them, to look at them. `ship` is the id
    /// of the record of the ship, or the name of one of kjk's ships, such as `freighter`. The
    /// player stands where somebody gets up from the first seat. The windows show the sky of the
    /// space stage. With `@` and a number behind the name, the ship is turned to its left by so
    /// many degrees, and the star shines through other windows.
    fn rooms(
        discovery: &Discovery,
        ship: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::{arena, ship_inside, space_arena};
        let stage = Self::space(discovery, anims, seats, profile, combat_modes)?;
        let (ship, turned) = match ship.split_once('@') {
            Some((ship, degrees)) => {
                let degrees: f32 = (degrees.parse())
                    .map_err(|_| format!("`{degrees}` is no number of degrees"))?;
                (ship, degrees)
            }
            None => (ship, 0.0),
        };
        let id = ship_id(ship);
        let vehicle = (stage.level.vehicles().vehicle(sim::InternId::of(&id)))
            .ok_or_else(|| format!("there is no vehicle `{id}`"))?;
        let rooms = (stage.level.inside_of(vehicle.id))
            .ok_or_else(|| format!("the vehicle `{id}` has no rooms"))?;
        // A station has no seats, and people come into it through its dock ports.
        let spawn = (vehicle.seats.iter())
            .find_map(|seat| seat.record.exits.first().copied())
            .or_else(|| {
                let doors = vehicle.hardpoints.iter().map(|hardpoint| &hardpoint.record);
                let [x, y, z] = doors.map(|door| door.at).next()?;
                let from_middle = |at: f32| at - at.clamp(-2.0, 2.0);
                Some([from_middle(x), from_middle(y), z - 1.25])
            })
            .ok_or_else(|| format!("nobody can stand in the vehicle `{id}`"))?;
        let mut module = (stage
            .level
            .module()
            .ok_or("the stage has no module")?
            .as_ref())
        .clone();
        module.entry = sim::module::Spot {
            position: spawn,
            yaw: 0.0,
        };
        let name = rooms.name().to_string();
        let (sin, cos) = sim::math::sin_cos_deg(turned / 2.0);
        let turn = sim::DetQuat::about([0.0, 0.0, 1.0], sin.into(), cos.into());
        let at = space_arena::in_the_sky(rooms.universe()).map(|at| sim::InGalaxy {
            rot: at.rot.after(turn),
            ..at
        });
        let mut scene = ship_inside::scene(&name, &rooms, vehicle.id, at.as_ref());
        // The ship is in open space, so its windows are open.
        (scene.models).retain(|model| model.ir.name != crate::ship_rooms::SHUTTERS);
        // The stage gives the player a lightsaber, and items come from the scripts of the arena.
        let scripts = (stage.level.scripts().cloned()).ok_or("the stage has no scripts")?;
        let level = rooms.with_module(module).with_scripts(scripts);
        let level = level.with_arena(sim::arena::Rules {
            respawn: spawn,
            yaw: 0.0,
            ..arena::rules()
        });
        Ok(Stage {
            name,
            level,
            spawn,
            yaw: 0.0,
            scene: Some(Box::new(scene)),
            ..stage
        })
    }

    /// The space stage with a ship in the place of the courier that is out of action, to look at
    /// how it breaks up. `ship` is as in [`Self::rooms`]. The ship has no rooms and no escape pods
    /// here, so somebody who sits in it drifts in space afterwards.
    fn wreck(
        discovery: &Discovery,
        ship: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::space_arena;
        let stage = Self::space(discovery, anims, seats, profile, combat_modes)?;
        let id = ship_id(ship);
        let catalog = stage.level.vehicles();
        let vehicle = (catalog.vehicle(sim::InternId::of(&id)))
            .ok_or_else(|| format!("there is no vehicle `{id}`"))?;
        if vehicle.record.hull_points <= 0 {
            return Err(format!("nothing can put the vehicle `{id}` out of action"));
        }
        let install = stage.installer.as_ref().ok_or("the stage has no game")?;
        let changed = space_arena::breaks_up(catalog, vehicle);
        let wreck = space_arena::wreck(vehicle);
        let vehicles = install.install().vehicles_with(&changed)?;
        Ok(Stage {
            level: (stage.level.clone())
                .with_vehicles(vehicles)
                .with_crafts(vec![wreck]),
            ..stage
        })
    }

    /// The space stage with a ship in the place of the courier, to look at it from outside. `ship`
    /// is the id of its record, or the last part of it. A ship that only KOTOR 2 has is shown with
    /// the ships of that game.
    fn ship(
        discovery: &Discovery,
        ship: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::{arena, space_arena};
        let mut why = format!("there is no vehicle `{ship}`");
        for module in [arena::BASE_MODULE, TSL_MODULE] {
            let anims = Arc::clone(&anims);
            let stage = Self::space_of(discovery, module, anims, seats, profile, combat_modes);
            let stage = match stage {
                Ok(stage) => stage,
                Err(error) => {
                    why = error;
                    continue;
                }
            };
            let found = (stage.level.vehicles().vehicles())
                .find(|own| own.name == ship || own.name.rsplit('/').next() == Some(ship))
                .map(space_arena::whole);
            if let Some(found) = found {
                return Ok(Stage {
                    level: (stage.level.clone()).with_crafts(vec![found]),
                    ..stage
                });
            }
        }
        Err(why)
    }

    /// The space stage with a pod in front of a port of the waystation, to look out of the pod. `pod`
    /// is as in [`Self::rooms`]. The pod floats beside the pad in the place of the courier. A pilot
    /// who presses the key for docking is at the port in the next moment.
    fn hatch(
        discovery: &Discovery,
        pod: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        let stage = Self::space(discovery, anims, seats, profile, combat_modes)?;
        let crafts = crate::space_arena::before_port(stage.level.vehicles(), &ship_id(pod))?;
        Ok(Stage {
            level: (stage.level.clone()).with_crafts(crafts),
            ..stage
        })
    }

    /// The pad of the space stage near a body of a star system, to look at that body. `view` is the
    /// id of the record of the body or the last part of it, such as `grand_ammar`. The number
    /// behind an `@` is the distance from the middle of the body in its radii, which is 4 without
    /// it. The number behind a second `@` is how far the viewer has gone around the body from its
    /// day side, in degrees.
    fn sky(
        discovery: &Discovery,
        view: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        let view = View::parse(view)?;
        let stage = Self::space(discovery, anims, seats, profile, combat_modes)?;
        stage.near(&view, 90.0)
    }

    /// The same with the body ahead of the courier, `ships` more ships in front of it, and a
    /// station that is 5 km away. A third `@` behind the body is the number of ships, which is 63
    /// without it.
    fn fleet(
        discovery: &Discovery,
        view: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::space_arena;
        let view = View::parse(view)?;
        let ships = view.ships.unwrap_or(space_arena::FLEET);
        if ships > space_arena::MOST_FLEET {
            return Err(format!(
                "{ships} ships are too many. The stage has room for {}",
                space_arena::MOST_FLEET
            ));
        }
        let stage = Self::space(discovery, anims, seats, profile, combat_modes)?;
        let stage = stage.near(&view, 0.0)?;
        Ok(Stage {
            level: (stage.level.clone()).with_crafts(space_arena::fleet(ships)),
            ..stage
        })
    }

    /// The space stage with the sky near the body of `view`, which is in the direction `yaw_deg`.
    fn near(self, view: &View<'_>, yaw_deg: f64) -> Result<Stage, String> {
        use crate::space_arena;
        let (stage, body) = (self, view.body);
        let stars = stage.level.universe();
        let is_meant = |name: &str| name == body || name.rsplit('/').next() == Some(body);
        let at = (stars.places())
            .find(|place| {
                stars
                    .body(place.id)
                    .is_some_and(|body| is_meant(&body.name))
            })
            .and_then(|place| {
                let way = (view.radii, view.turned_deg);
                space_arena::near_body(stars, place.id, way, yaw_deg)
            })
            .ok_or_else(|| format!("there is no body `{body}`"))?;
        let scene = space_arena::scene_at(&space_arena::collision(), stars, Some(at));
        Ok(Stage {
            scene: Some(Box::new(scene)),
            ..stage
        })
    }

    /// The port `name` of a server without game files (`crate::server_ports`). The characters
    /// come from KOTOR 1, whose star systems the server has too.
    fn server_port(
        discovery: &Discovery,
        name: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::server_ports;
        let installer = Arc::new(
            Installer::open_with_profile(discovery, vfs::Game::Kotor1, anims, true, profile)?
                .with_combat_modes(combat_modes.clone())
                .in_space(),
        );
        let level = server_ports::level(&installer, name)?;
        Ok(Self::in_port(level, 0, installer, seats))
    }

    /// The port on a planet of the space stage, to look at it. `place` is the id of the record of
    /// the planet or the last part of it, such as `dantooine`. With `@` and a number behind it, it is
    /// that hour of the day there at the start. The star is highest at 12.
    fn port(
        discovery: &Discovery,
        place: &str,
        anims: Arc<AnimTable>,
        seats: u8,
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        use crate::{port_sky, server_ports};
        let (planet, hour) = match place.split_once('@') {
            Some((planet, hour)) => {
                let hour: f64 =
                    (hour.parse()).map_err(|_| format!("`{hour}` is no hour of a day"))?;
                (planet, Some(hour))
            }
            None => (place, None),
        };
        let installer = Arc::new(
            Installer::open_with_profile(discovery, vfs::Game::Kotor1, anims, true, profile)?
                .with_combat_modes(combat_modes.clone()),
        );
        let level = server_ports::on(&installer, planet)?;
        let galaxy_ms = match hour {
            Some(hour) => port_sky::Site::of(&level)
                .and_then(|site| site.at_hour(hour))
                .ok_or_else(|| format!("there is no day and no night at the port of `{planet}`"))?,
            None => 0,
        };
        Ok(Self::in_port(level, galaxy_ms, installer, seats))
    }

    /// The port `level` at `galaxy_ms` of the galaxy's time.
    fn in_port(level: sim::Level, galaxy_ms: u64, installer: Arc<Installer>, seats: u8) -> Stage {
        use crate::server_ports;
        Stage {
            name: level.name().to_string(),
            spawn: [0.0; 3],
            yaw: server_ports::YAW,
            model: None,
            scene: Some(Box::new(server_ports::scene(&level, galaxy_ms))),
            level,
            plan: None,
            installer: Some(installer),
            seats,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            face_off: None,
        }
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
        let mut data = stage
            .level
            .module()
            .ok_or("the module has no data")?
            .as_ref()
            .clone();
        data.module_scripts.clear();
        data.area_scripts.clear();
        let rules = sim::arena::Rules {
            respawn: stage.spawn,
            yaw: stage.yaw,
            pit: stage.spawn[2] - ARENA_PIT_BELOW,
            respawn_ms: crate::arena::RESPAWN_MS,
            terminal: None,
        };
        stage.level = stage.level.clone().with_module(data).with_arena(rules);
        if let Some(plan) = &mut stage.plan {
            plan.level = stage.level.clone();
        }
        stage.sheet = crate::arena::sheet_for(&stage.level);
        Ok(stage)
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
            crate::space_arena::NAME => {
                Stage::space(discovery, anims, seats, profile, combat_modes)
            }
            _ if let Some(ship) = name.strip_prefix(ROOMS) => {
                Stage::rooms(discovery, ship, anims, seats, profile, combat_modes)
            }
            _ if let Some(place) = name.strip_prefix(PORT) => {
                Stage::port(discovery, place, anims, seats, profile, combat_modes)
            }
            _ if let Some(view) = name.strip_prefix(SKY) => {
                Stage::sky(discovery, view, anims, seats, profile, combat_modes)
            }
            _ if let Some(ship) = name.strip_prefix(WRECK) => {
                Stage::wreck(discovery, ship, anims, seats, profile, combat_modes)
            }
            _ if let Some(ship) = name.strip_prefix(SHIP) => {
                Stage::ship(discovery, ship, anims, seats, profile, combat_modes)
            }
            _ if let Some(pod) = name.strip_prefix(HATCH) => {
                Stage::hatch(discovery, pod, anims, seats, profile, combat_modes)
            }
            _ if let Some(view) = name.strip_prefix(FLEET) => {
                Stage::fleet(discovery, view, anims, seats, profile, combat_modes)
            }
            _ if server_port::is_port(name) => {
                Stage::server_port(discovery, name, anims, seats, profile, combat_modes)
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
            .map(Stage::without_creatures)
            .and_then(|stage| stage.with_debug_terminal_with_profile(discovery, profile)),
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

    /// The stage with the Debug Mode terminal (`arena::terminal`): KOTOR 1's
    /// Rakatan computer (`sim::arena::TERMINAL_TEMPLATE`), read from the
    /// KOTOR 1 install, renamed, with no
    /// scripts, conversation, lock, items or hit points of its own, so that
    /// a use of it opens the character page and nothing else. The arena's
    /// step makes it beside the arrival (`Rules::terminal`).
    fn with_debug_terminal_with_profile(
        mut self,
        discovery: &Discovery,
        profile: Option<&crate::profile::LoadedProfile>,
    ) -> Result<Stage, String> {
        let rules = self
            .level
            .arena_rules()
            .cloned()
            .ok_or("the stage has no arena rules")?;
        let template = sim::arena::TERMINAL_TEMPLATE;
        let install = match profile.filter(|loaded| loaded.profile.game == vfs::Game::Kotor1) {
            Some(loaded) => {
                crate::installs::open_with_profile(discovery, vfs::Game::Kotor1, loaded, None)?
            }
            None => crate::installs::open(discovery, vfs::Game::Kotor1)?,
        };
        let source = crate::modules::ResolverSource(install.base()?);
        let facts = session::placeable_facts(&source, template)
            .ok_or(format!("the KOTOR 1 install has no {template}"))?;
        let facts = sim::module::ObjectData {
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
        let (at, yaw) = crate::arena::terminal(self.spawn, self.yaw);
        bevy::log::info!("the Debug Mode terminal stands at {at:?}, facing {yaw}");
        let terminal = sim::arena::Terminal {
            at,
            yaw,
            facts: Arc::new(facts),
        };
        let rules = sim::arena::Rules {
            terminal: Some(terminal),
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
    (start, yaw): ([f32; 3], f32),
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
            yaw,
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
    session::ja_anims::table_of(gla, cfg)
}

/// An `animation.cfg` sequence as a part is handed it: its frames, its
/// milliseconds a frame (`ceil(1000 / fps)`, `floor` backward; a rate of
/// 0 read as 1), and whether it loops (a loop frame other than -1).
pub fn sim_sequence(sequence: &fmt_ja::animation_cfg::Sequence) -> sim::skeleton::Sequence {
    session::ja_anims::sim_sequence(sequence)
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

/// What a session without a picture builds its levels from. A session
/// without Jedi Academy plays Classic KOTOR on the stand-in animations, and
/// the mods that need Jedi Academy pause, as in a session with a picture
/// (`play::load`).
pub struct SessionAssets {
    /// The animations of every level of the session.
    pub anims: Arc<AnimTable>,
    /// The profile with the mods that the session plays.
    pub profile: Option<Arc<crate::profile::LoadedProfile>>,
    /// Whether the session has Jedi Academy.
    pub ja_assets: bool,
}

impl SessionAssets {
    /// The assets of a session with Jedi Academy (`ja_assets`) or without
    /// it. The host decides that (`lobby_host::host_has_jedi_academy`).
    pub fn new(
        discovery: &Discovery,
        profile: Option<&Arc<crate::profile::LoadedProfile>>,
        ja_assets: bool,
    ) -> Result<SessionAssets, String> {
        let here = crate::jedi_academy_here(discovery);
        let profile = crate::profile::for_session(profile, here, !ja_assets)?;
        let anims = if ja_assets {
            anims(discovery).0
        } else {
            AnimTable::stand_in()
        };
        Ok(SessionAssets {
            anims: Arc::new(anims),
            profile,
            ja_assets,
        })
    }

    /// The rules of the session's mods.
    pub fn rules(&self) -> Arc<rules::RuleBook> {
        self.profile.as_ref().map_or_else(
            || Arc::new(rules::RuleBook::defaults()),
            |loaded| Arc::clone(&loaded.rules),
        )
    }

    /// The stage `name` of the session, without its scene.
    pub fn stage(
        &self,
        discovery: &Discovery,
        name: &str,
        arrive: Option<&str>,
        (seats, players): (u8, u8),
        combat_modes: &sim::CombatModeRegistry,
    ) -> Result<Stage, String> {
        let stage = Stage::named_with_profile_and_modes(
            discovery,
            name,
            arrive,
            Arc::clone(&self.anims),
            false,
            seats,
            players,
            self.profile.as_deref(),
            None,
            combat_modes,
        )?;
        Ok(stage.with_odyssey_only(!self.ja_assets))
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
