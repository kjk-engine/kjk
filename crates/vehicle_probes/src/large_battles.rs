//! Checks of the shortcuts that make large battles fast. None of them may change what
//! happens in a battle.

use sim::probe::{Checks, check};
use sim::{CellWorld, Command, craft_fitting_probes, craft_hull_probes, craft_range_probes};
use sim_core::math::dot;
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::CraftPilot;

use crate::battle::line_up;
use crate::guns::{Fight, put_as};
use crate::{CELL, TICKS_A_SECOND, vehicles};

const FRIGATE: &str = "kjk.vehicles:vehicle/frigate";
const FREIGHTER: &str = "kjk.vehicles:vehicle/freighter";

/// How many couriers fight in a battle of these checks.
const COURIERS: usize = 60;

/// How long such a battle goes on, in seconds. The two sides meet after 12 seconds.
const SECONDS: u64 = 24;

/// A battle of couriers around the player, with a frigate and a freighter on each side. AI
/// gunners fire the turrets of these four.
fn battle() -> Result<Fight, String> {
    let mut fight = Fight::new()?;
    line_up(&mut fight, COURIERS, 0.0)?;
    let large = [
        (FRIGATE, -900.0, 300.0, true),
        (FREIGHTER, -700.0, -300.0, true),
        (FRIGATE, 900.0, 300.0, false),
        (FREIGHTER, 700.0, -300.0, false),
    ];
    for (vehicle, x, y, party) in large {
        let yaw = if party { 0.0 } else { 180.0 };
        put_as(
            &mut fight.drive,
            vehicle,
            [x, y, 150.0],
            (yaw, [0.0; 3]),
            |craft| {
                craft.pilot = Some(CraftPilot {
                    party,
                    ..CraftPilot::new(
                        InternId::of("kjk.vehicles:pilot/regular"),
                        factions::HOSTILE_1,
                    )
                });
            },
        )?;
    }
    Ok(fight)
}

fn cell_of(fight: &mut Fight) -> Result<&mut CellWorld, String> {
    (fight.drive.universe.cell_mut(CELL)).ok_or_else(|| "the cell is gone".into())
}

/// The rows of hulls find the same ones as a test of every hull.
fn close_hulls() -> Result<String, String> {
    let [tested, close] = craft_hull_probes::rows_find_what_is_close(&vehicles()?)?;
    check(
        close > 0 && close < tested,
        format!("{close} of {tested} hulls were close, and the rows found the same ones"),
    )
}

/// The sorted list finds the same crafts for a shot as a test of every craft. All three axes
/// together leave fewer crafts for the exact test than one of them. Where the crafts are far apart,
/// only a few are left. In the last case they are so close together that a shot meets every fourth of
/// them.
fn close_shots() -> Result<String, String> {
    let cases = craft_range_probes::the_list_finds_what_is_close(&vehicles()?)?;
    let (last, others) = cases.split_last().ok_or("there are no cases")?;
    let is_right = (cases.iter()).all(|case| case.met > 0 && case.close < case.along)
        && others.iter().all(|case| case.close * 20 < case.along)
        && last.close < last.met * 2;
    let counts: Vec<String> = (cases.iter())
        .map(|case| {
            format!(
                "of {} pairs {} were close along the axis, {} were tested and {} met",
                case.pairs, case.along, case.close, case.met
            )
        })
        .collect();
    check(is_right, counts.join(". "))
}

/// A battle in which the stages keep what they know about the parts of the crafts is the same
/// as one in which they work it out anew each time. Once in a second a craft gets damage that
/// no stage knows about.
fn kept_fittings() -> Result<String, String> {
    let (mut kept, mut anew) = (battle()?, battle()?);
    craft_fitting_probes::keep_none(cell_of(&mut anew)?.sim_mut());
    let ships: Vec<SimId> = (kept.drive.snapshot()?.crafts.iter())
        .map(|(id, _)| *id)
        .collect();
    for tick in 0..SECONDS * TICKS_A_SECOND {
        let [own, other] =
            [&mut kept, &mut anew].map(|fight| fight.drive.step(Command::default(), None));
        if own.universe_hash() != other.universe_hash() {
            return Err(format!("the battles differ in tick {tick}"));
        }
        if tick % TICKS_A_SECOND == 0 {
            let second = (tick / TICKS_A_SECOND) as usize;
            let id = ships[second * 7 % ships.len()];
            for fight in [&mut kept, &mut anew] {
                (cell_of(fight)?.sim_mut()).change_craft(id, |craft| {
                    if let Some(systems) = &mut craft.systems {
                        let count = systems.parts.len().max(1);
                        if let Some(part) = systems.parts.get_mut(second % count) {
                            part.integrity /= 3;
                        }
                    }
                });
            }
        }
    }
    let [made, every] = [&mut kept, &mut anew]
        .map(|fight| cell_of(fight).map(|cell| craft_fitting_probes::made(cell.sim())));
    let (made, every) = (made?, every?);
    check(
        made > 0 && made * 3 < every * 2,
        format!(
            "the same for {SECONDS} s. The parts of a craft were worked out {made} times, and {every} times when nothing was kept"
        ),
    )
}

/// A pilot knows how far away the nearest of the missiles is that follow its craft.
fn nearest_missiles() -> Result<String, String> {
    let mut fight = battle()?;
    let (mut most, mut several) = (0, false);
    for tick in 0..SECONDS * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        if tick % 25 != 0 {
            continue;
        }
        let now = fight.drive.snapshot()?;
        let missiles: Vec<_> = (now.crafts.iter())
            .filter_map(|(_, craft)| Some((craft.missile.as_ref()?.target?, craft.body?.body.pos)))
            .collect();
        let mut right = Vec::new();
        for (id, craft) in now
            .crafts
            .iter()
            .filter(|(_, craft)| craft.missile.is_none())
        {
            let Some(own) = craft.body else { continue };
            let far = (missiles.iter())
                .filter(|(target, _)| target == id)
                .map(|(_, at)| {
                    let way = at.minus(own.body.pos);
                    dot(way, way).sqrt()
                });
            several |= far.clone().count() > 1;
            right.extend(far.reduce(f32::min).map(|far| (*id, far)));
        }
        let mut known = craft_fitting_probes::followed(cell_of(&mut fight)?.sim_mut());
        known.sort_by_key(|(id, _)| *id);
        right.sort_by_key(|(id, _)| *id);
        if known != right {
            return Err(format!(
                "in tick {tick} the pilots know of {known:?}, and the missiles are {right:?} m away"
            ));
        }
        most = most.max(right.len());
    }
    check(
        most > 1 && several,
        format!("up to {most} ships had missiles behind them at once, and some had several"),
    )
}

/// The probe group `large battles`.
pub fn probes() -> Checks {
    vec![
        ("close hulls", close_hulls()),
        ("close shots", close_shots()),
        ("kept fittings", kept_fittings()),
        ("the nearest missiles", nearest_missiles()),
        ("the memory of a ship", crate::targets::ship_is_small()),
    ]
}
