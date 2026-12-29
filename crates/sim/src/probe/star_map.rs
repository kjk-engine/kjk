//! The galaxy map on the proving ground with two seats, and what its checks play there
//! (`sim_probes::galaxy`): scripts that show the map, a trip to a site of the star systems, and a
//! save that a newer program with other star systems loads. The checks of the star systems use
//! the last two (`vehicle_probes::systems`).

use fmt_odyssey::ncs::{Const, Ncs, Op};

use crate::action::Action;
use crate::input::Seat;
use crate::module::{ObjectData, Placement};
use crate::notice::{Notice, Screen};
use crate::world::SimWorld;
use crate::{Snapshot, StepReason, TickInput, WorldConfig};

const CATALOG: &str = r#"
int TRUE = 1;
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
string IntToString(int nInteger);
// 3
int GetSelectedPlanet();
// 4
void SetPlanetAvailable(int nPlanet, int bAvailable);
// 5
void SetPlanetSelectable(int nPlanet, int bSelectable);
// 6
void ShowGalaxyMap(int nPlanet);
// 7
void EndGame(int nShowEndGameGui=TRUE);
// 8
void StartCreditSequence(int bTransparentBackground);
// 9
void QueueMovie(string sMovie, int nSkippable = TRUE);
// 10
void PlayMovieQueue(int nAllowSkips = TRUE);
// 11
int GetIsLiveContentAvailable(int nPkg);
// 12
void SetGlobalBoolean(string sIdentifier, int nValue);
"#;

pub const TARIS: u8 = 1;
pub const DANTOOINE: u8 = 3;
/// The Xbox Live planets asked for: (package, `planetary.2da` row).
pub const LIVE: [(u8, u8); 2] = [(1, 11), (2, 12)];
/// The steps the map's scenario takes, and those the end's.
pub const STEPS: usize = 8;

pub fn int(asm: &mut script_ncs::probes::Asm, value: u8) -> &mut script_ncs::probes::Asm {
    asm.op(Op::Const(Const::Int(i32::from(value))))
}

/// `routine(planet, on)` for each.
fn planets(asm: &mut script_ncs::probes::Asm, calls: &[(u16, u8)]) {
    for &(routine, planet) in calls {
        int(asm, 1);
        int(asm, planet).op(Op::Action { routine, args: 2 });
    }
}

/// The map's spawn script, the map shown on Taris (so travelling to Dantooine changes planets).
pub fn map() -> Ncs {
    map_on(i32::from(TARIS))
}

/// The map's spawn script, the map shown on `planet`.
pub fn map_on(planet: i32) -> Ncs {
    let mut asm = script_ncs::probes::Asm::default();
    planets(&mut asm, &[(4, TARIS), (4, DANTOOINE), (5, DANTOOINE)]);
    // `SetPlanetAvailable(row, GetIsLiveContentAvailable(package))`.
    for (package, row) in LIVE {
        int(&mut asm, package).op(Op::Action {
            routine: 11,
            args: 1,
        });
        int(&mut asm, row).op(Op::Action {
            routine: 4,
            args: 2,
        });
    }
    asm.op(Op::Const(Const::Int(planet))).op(Op::Action {
        routine: 6,
        args: 1,
    });
    asm.op(Op::Retn);
    asm.build()
}

/// The travel script: tells the player the planet selected.
fn travel() -> Ncs {
    let mut asm = script_ncs::probes::Asm::default();
    for (routine, args) in [(3, 0), (2, 1), (1, 0), (0, 2)] {
        asm.op(Op::Action { routine, args });
    }
    asm.op(Op::Retn);
    asm.build()
}

/// Each step's snapshot, and the notices it told by seat.
pub type Ran = (Vec<Snapshot>, Vec<Vec<(Seat, Notice)>>);

/// Two seats on the ground (a module of `game`), a creature by the entry
/// running `spawn` as it spawns, the travel script beside it; each step's
/// actions by seat. Each step's snapshot and notices.
pub fn run(game: &str, spawn: Ncs, steps: &[Vec<(u8, Action)>]) -> Result<Ran, String> {
    run_in(game, spawn, steps, |level| level)
}

/// [`run`] in the level that `change` makes of it.
fn run_in(
    game: &str,
    spawn: Ncs,
    steps: &[Vec<(u8, Action)>],
    change: impl FnOnce(crate::Level) -> crate::Level,
) -> Result<Ran, String> {
    let level = change(ground(game, spawn)?);
    let mut world = SimWorld::new(two_seats(), level).map_err(|error| error.to_string())?;
    Ok(play(&mut world, 1, steps))
}

fn two_seats() -> WorldConfig {
    WorldConfig {
        seats: 2,
        guests: crate::Guests::Avatars,
        ..WorldConfig::one_seat()
    }
}

/// The ground of [`run`] with its creature and its scripts.
fn ground(game: &str, spawn: Ncs) -> Result<crate::Level, String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.game = game.into();
    let at = data.entry.position;
    data.placements.push(Placement::Own(ObjectData {
        scripts: vec![("ScriptSpawn".into(), "probe_spawn".into())],
        ..ObjectData::creature(
            "herald",
            "herald",
            [at[0] + 2.0, at[1], at[2]],
            crate::combat::Sheet::dev_soldier(),
        )
    }));
    let library = crate::probe::library(
        CATALOG,
        [
            ("probe_spawn", spawn),
            (crate::script::TRAVEL_SCRIPT, travel()),
            (SITE_SCRIPT, travel()),
        ],
    );
    Ok(ground.with_module(data).with_scripts(library))
}

/// Plays `steps` in `world`, the first one as the tick `first`.
fn play(world: &mut SimWorld, first: u64, steps: &[Vec<(u8, Action)>]) -> Ran {
    let (mut snapshots, mut notices) = (Vec::new(), Vec::new());
    for (at, actions) in steps.iter().enumerate() {
        let mut input = TickInput::default();
        for seat in [0, 1] {
            input.insert(Seat(seat), crate::Command::default());
        }
        for (seat, action) in actions {
            input.act(Seat(*seat), action.clone());
        }
        snapshots.push(crate::step(
            world,
            first + at as u64,
            &input,
            8,
            StepReason::Authority,
        ));
        notices.push(world.take_notices());
    }
    (snapshots, notices)
}

/// The script that a site of [`site_trip`] can name in place of a trip.
pub const SITE_SCRIPT: &str = "probe_site";

/// What came of a trip to a site of the star systems.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SiteTrip {
    /// The sites that the map showed to each seat.
    pub shown: Vec<(u8, Vec<sim_core::InternId>)>,
    /// The seat, the module and the tag of the party's leaving, when it leaves.
    pub to: Option<(u8, String, String)>,
    /// The movies that the first seat was shown.
    pub movies: Vec<String>,
    /// What the script [`SITE_SCRIPT`] said, which is the planet that
    /// `GetSelectedPlanet` answers with.
    pub said: Vec<String>,
}

/// The map shown on Taris in a game that has the star systems `universe`. The spawn
/// script sets the global variable `global` first. Then the player of the seat
/// `seat` chooses `site`.
pub fn site_trip(
    universe: std::sync::Arc<space_api::UniverseCatalog>,
    global: Option<&str>,
    (seat, site): (u8, sim_core::InternId),
) -> Result<SiteTrip, String> {
    let mut asm = script_ncs::probes::Asm::default();
    if let Some(global) = global {
        int(&mut asm, 1)
            .op(Op::Const(Const::String(global.into())))
            .op(Op::Action {
                routine: 12,
                args: 2,
            });
    }
    planets(&mut asm, &[(4, TARIS), (4, DANTOOINE), (5, DANTOOINE)]);
    int(&mut asm, TARIS).op(Op::Action {
        routine: 6,
        args: 1,
    });
    asm.op(Op::Retn);
    let mut steps = vec![Vec::new(); STEPS];
    steps[4] = vec![(seat, Action::TravelTo(site))];
    // Nobody fights, so the level needs no crate of combat.
    let (snapshots, notices) = run_in("k1", asm.build(), &steps, |level| {
        level.with_universe(universe).with_stage_plugins(Vec::new())
    })?;
    let mut trip = SiteTrip::default();
    for (seat, notice) in notices.into_iter().flatten() {
        match notice {
            Notice::Show(Screen::GalaxyMap { sites, .. }) => trip.shown.push((seat.0, sites)),
            Notice::Show(screen) if seat.0 == 0 => trip.movies.extend(screen.movie_name()),
            Notice::Said(words) if seat.0 == 0 => trip.said.push(words),
            _ => {}
        }
    }
    let left = (snapshots.iter()).find_map(|snapshot| snapshot.transition.as_ref());
    trip.to = left.map(|to| (to.seat.0, to.module.clone(), to.tag.clone()));
    Ok(trip)
}

/// A game begins with the star systems `first`. Its players were in the generated
/// galaxies `generated`. The game is saved. A newer program that has the star systems
/// `later` loads the bytes of the save and plays on. The result is what the game then
/// keeps of its generated galaxies.
pub fn galaxies_after_a_load(
    first: std::sync::Arc<space_api::UniverseCatalog>,
    generated: space_api::GeneratedGalaxies,
    later: std::sync::Arc<space_api::UniverseCatalog>,
) -> Result<space_api::GeneratedGalaxies, String> {
    let says = |error: &dyn std::fmt::Display| error.to_string();
    let level = |universe| -> Result<crate::Level, String> {
        // Nobody fights, so the level needs no crate of combat.
        Ok(ground("k1", map())?
            .with_universe(universe)
            .with_stage_plugins(Vec::new()))
    };
    let steps = vec![Vec::new(); STEPS];
    let ground = level(first)?;
    let id = ground.id();
    let mut world = SimWorld::new(two_seats(), ground).map_err(|error| says(&error))?;
    play(&mut world, 1, &steps);
    let mut script = world.script_state().clone();
    script.galaxy.generated = generated;
    world.set_script_state(script);
    let (snapshots, _) = play(&mut world, 1 + STEPS as u64, &steps);
    let save = crate::save::Save {
        hz: 125,
        level: id,
        snapshot: snapshots.last().ok_or("no step was played")?.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let save = crate::save::Save::decode(&save.encode()).map_err(|error| says(&error))?;
    let mut loaded = save.world(&level(later)?, 2, None)?;
    play(&mut loaded, save.snapshot.tick + 1, &steps);
    Ok(loaded.script_state().galaxy.generated.clone())
}
