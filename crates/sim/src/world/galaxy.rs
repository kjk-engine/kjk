//! The galaxy map and the game's end, on the proving ground with two
//! seats, each a body, and scripts written here:
//!
//! - a creature's spawn script makes Taris (row 1) available and Dantooine
//!   (row 3) available and selectable, and shows the map on Dantooine:
//!   both seats are shown it, with those planets;
//! - the same script makes the Xbox Live planets (rows 11 and 12)
//!   available as `GetIsLiveContentAvailable` answers for their packages,
//!   as K1's `k_pebn_galaxy` does: K1 shows Yavin Station (package 1, row
//!   11) and no other, TSL neither;
//! - shown on -1, as `k_pebn_galaxy` asks where it knows no planet for
//!   `K_CURRENT_PLANET` (Yavin Station's 55, a player's party leaving
//!   it), the map still shows, on no planet, and its bytes say so;
//! - the guest's travel to Dantooine is the host's to make (I30 P6), and
//!   the host's to Taris is refused (not selectable): neither runs the
//!   travel script; the host's to Dantooine runs it, which hears the
//!   planet from `GetSelectedPlanet`;
//! - `EndGame(TRUE)`, and `EndGame()` as K1's older scripts call it, lose
//!   the game (`Snapshot::lost`) and show no end; `EndGame(FALSE)` (Manaan's
//!   sentence) shows both seats the end and loses nothing, and after
//!   `StartCreditSequence` (K1's ending) the credits come first; TSL's
//!   ending queues its last movie, MalMov12, whose second part is the
//!   credits' roll, before `EndGame(FALSE)`: the movie rolls the credits
//!   (`Screen::rolls_credits`) and the end follows it.
//!
//! For the approved test `galaxy_and_end`.

use fmt_odyssey::ncs::{Const, Ncs, Op};

use super::SimWorld;
use crate::action::Action;
use crate::input::Seat;
use crate::module::{ObjectData, Placement};
use crate::notice::{Notice, Screen};
use crate::probe::{Checks, check};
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

const TARIS: u8 = 1;
const DANTOOINE: u8 = 3;
/// The Xbox Live planets asked for: (package, `planetary.2da` row).
const LIVE: [(u8, u8); 2] = [(1, 11), (2, 12)];
/// K1's Yavin Station (package 1), the only one either game ships.
const YAVIN: u8 = 11;
/// The steps the map's scenario takes, and those the end's.
const STEPS: usize = 8;

fn int(asm: &mut script_ncs::probes::Asm, value: u8) -> &mut script_ncs::probes::Asm {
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
fn map() -> Ncs {
    map_on(i32::from(TARIS))
}

/// The map's spawn script, the map shown on `planet`.
fn map_on(planet: i32) -> Ncs {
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

/// What comes before the end: nothing, K1's credit sequence, or TSL's
/// light ending's movies.
#[derive(Clone, Copy)]
enum Before {
    Nothing,
    Sequence,
    Ending,
}

/// TSL's light ending's movies (`a_playgoodmovie`), the last one the
/// credits'.
const ENDING: [&str; 3] = ["MalMov11a", "MalMov11b", "MalMov12"];

/// `EndGame` with `shown` as its argument, or none, after `before`.
fn end(before: Before, shown: Option<u8>) -> Ncs {
    let mut asm = script_ncs::probes::Asm::default();
    match before {
        Before::Nothing => {}
        Before::Sequence => {
            int(&mut asm, 0).op(Op::Action {
                routine: 8,
                args: 1,
            });
        }
        Before::Ending => {
            for movie in ENDING {
                int(&mut asm, 1)
                    .op(Op::Const(Const::String(movie.into())))
                    .op(Op::Action {
                        routine: 9,
                        args: 2,
                    });
            }
            int(&mut asm, 0).op(Op::Action {
                routine: 10,
                args: 1,
            });
        }
    }
    if let Some(shown) = shown {
        int(&mut asm, shown);
    }
    asm.op(Op::Action {
        routine: 7,
        args: u8::from(shown.is_some()),
    })
    .op(Op::Retn);
    asm.build()
}

/// Each step's snapshot, and the notices it told by seat.
type Ran = (Vec<Snapshot>, Vec<Vec<(Seat, Notice)>>);

/// Two seats on the ground (a module of `game`), a creature by the entry
/// running `spawn` as it spawns, the travel script beside it; each step's
/// actions by seat. Each step's snapshot and notices.
fn run(game: &str, spawn: Ncs, steps: &[Vec<(u8, Action)>]) -> Result<Ran, String> {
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

/// The steps a script's notice is told at, and to which seats.
fn told(notices: &[Vec<(Seat, Notice)>], wanted: impl Fn(&Notice) -> bool) -> Vec<(usize, u8)> {
    notices
        .iter()
        .enumerate()
        .flat_map(|(at, step)| {
            step.iter()
                .filter(|(_, notice)| wanted(notice))
                .map(move |(seat, _)| (at, seat.0))
        })
        .collect()
}

/// The map shown on Taris: Taris and Dantooine available, the `live`
/// planets too, Dantooine selectable.
fn map_shown(live: u32) -> Notice {
    map_shown_on(Some(TARIS), live)
}

/// The same map shown on `planet`.
fn map_shown_on(planet: Option<u8>, live: u32) -> Notice {
    Notice::Show(Screen::GalaxyMap {
        planet,
        available: 1 << TARIS | 1 << DANTOOINE | live,
        selectable: 1 << DANTOOINE,
        sites: Vec::new(),
    })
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

/// A game begins with the star systems `first`, and somebody visits `sectors`. The
/// game is saved. A newer program that has the star systems `later` loads the bytes
/// of the save and plays on. The result is what the game then keeps of its generated
/// galaxies.
pub fn galaxies_after_a_load(
    first: std::sync::Arc<space_api::UniverseCatalog>,
    sectors: impl IntoIterator<Item = (sim_core::InternId, [i32; 3])>,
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
    script.galaxy.generated.sectors.extend(sectors);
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

fn galaxy() -> Checks {
    // The map shows in the first steps; travels from step 4, one a step.
    let mut steps = vec![Vec::new(); STEPS];
    steps[4] = vec![(1, Action::Travel(DANTOOINE)), (0, Action::Travel(TARIS))];
    steps[6] = vec![(0, Action::Travel(DANTOOINE))];
    let (_, notices) = match run("k1", map(), &steps) {
        Ok(ran) => ran,
        Err(why) => return vec![("galaxy_scenario", Err(why))],
    };
    let shown = told(&notices, |notice| *notice == map_shown(1 << YAVIN));
    let travelled = told(&notices, |notice| {
        *notice == Notice::Said(DANTOOINE.to_string())
    });
    let shown_at = shown.first().map(|(at, _)| *at);
    let tsl_live = run("tsl", map(), &vec![Vec::new(); 4]).and_then(|(_, notices)| {
        let shown = told(&notices, |notice| *notice == map_shown(0));
        check(shown.len() == 2, format!("shown {shown:?}"))
    });
    let unknown = run("k1", map_on(-1), &vec![Vec::new(); 4]).and_then(|(_, notices)| {
        let wanted = map_shown_on(None, 1 << YAVIN);
        let shown = told(&notices, |notice| *notice == wanted);
        let Notice::Show(screen) = wanted else {
            unreachable!()
        };
        let sent = Screen::from_bytes(&screen.to_bytes());
        check(
            shown.len() == 2 && sent.as_ref() == Ok(&screen),
            format!("shown {shown:?}, sent as {sent:?}"),
        )
    });
    vec![
        ("galaxy_no_live_planet_in_tsl", tsl_live),
        ("galaxy_shown_on_no_planet", unknown),
        (
            "galaxy_shown_to_both",
            check(
                shown.len() == 2
                    && shown_at.is_some_and(|at| at < 4)
                    && shown.iter().all(|(at, _)| Some(*at) == shown_at),
                format!("shown {shown:?}"),
            ),
        ),
        (
            "galaxy_host_travels",
            check(
                !travelled.is_empty() && travelled.iter().all(|(at, _)| *at >= 6),
                format!("the travel script told {travelled:?}"),
            ),
        ),
    ]
}

fn ending() -> Checks {
    let steps = vec![Vec::new(); STEPS];
    let both = |screens: &[Screen]| -> Vec<(u8, Screen)> {
        [0, 1]
            .iter()
            .flat_map(|seat| screens.iter().map(move |screen| (*seat, screen.clone())))
            .collect()
    };
    [
        (
            "end_lost_with_death_screen",
            Before::Nothing,
            Some(1),
            true,
            Vec::new(),
        ),
        (
            "end_lost_by_default",
            Before::Nothing,
            None,
            true,
            Vec::new(),
        ),
        (
            "end_without_death_screen",
            Before::Nothing,
            Some(0),
            true,
            Vec::new(),
        ),
        (
            "end_after_credits",
            Before::Sequence,
            Some(0),
            false,
            both(&[Screen::Credits, Screen::End]),
        ),
        (
            "end_after_ending_movie",
            Before::Ending,
            Some(0),
            false,
            both(&[Screen::queued_movie("malmov12", true, 1), Screen::End]),
        ),
    ]
    .into_iter()
    .map(|(name, before, shown, loses, wanted)| {
        let result = run("k1", end(before, shown), &steps).and_then(|(snapshots, notices)| {
            let lost = snapshots.last().and_then(|last| last.lost);
            let mut screens: Vec<(u8, Screen)> = notices
                .iter()
                .flatten()
                .filter_map(|(seat, notice)| match notice {
                    // The end, and what rolled the credits before it.
                    Notice::Show(screen @ Screen::End) => Some((seat.0, screen.clone())),
                    Notice::Show(screen) if screen.rolls_credits() => {
                        Some((seat.0, screen.clone()))
                    }
                    _ => None,
                })
                .collect();
            screens.sort_by_key(|(seat, _)| *seat);
            check(
                lost.is_some() == loses && screens == wanted,
                format!("lost at {lost:?}, shown {screens:?}"),
            )
        });
        (name, result)
    })
    .collect()
}

/// See the module documentation.
pub fn probes() -> Checks {
    let mut checks = galaxy();
    checks.extend(ending());
    checks
}

/// Travelling to `galaxy.current` (e.g. Ebon Hawk in `001ebo` when marked
/// selectable) is refused at the sim layer as well as in the UI.
pub fn current_planet_travel_refused_probes() -> Checks {
    let mut steps = vec![Vec::new(); STEPS];
    steps[4] = vec![(0, Action::Travel(DANTOOINE))];
    let ran = run("tsl", map_on(i32::from(DANTOOINE)), &steps);
    let check_res = ran.and_then(|(_, notices)| {
        let travelled = told(&notices, |notice| {
            *notice == Notice::Said(DANTOOINE.to_string())
        });
        check(
            travelled.is_empty(),
            format!("expected travel to current planet refused, got {travelled:?}"),
        )
    });
    vec![("current_planet_travel_refused", check_res)]
}
