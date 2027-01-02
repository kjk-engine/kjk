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
//! The scenes are in `sim::probe::star_map`.
//!
//! For the approved test `galaxy_and_end`.

use fmt_odyssey::ncs::{Const, Ncs, Op};

use crate::action::Action;
use crate::input::Seat;
use crate::notice::{Notice, Screen};
use crate::probe::star_map::{DANTOOINE, STEPS, TARIS, int, map, map_on, run};
use crate::probe::{Checks, check};

/// K1's Yavin Station (package 1), the only one either game ships.
const YAVIN: u8 = 11;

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
