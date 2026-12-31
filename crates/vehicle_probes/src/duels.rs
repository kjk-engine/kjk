//! Checks of duels between ships: who joins one by helping a side.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::BoxWorld;
use sim::combat::sheet::factions;
use sim::probe::{Checks, check};
use sim_core::campaign::{HelperRule, SessionRules};
use sim_core::{InternId, SimId};
use sim_world::craft::CraftPilot;

use crate::guns::{Fight, STATION, WHOLE, put};
use crate::landing::Duels;
use crate::{CELL, COURIER, Drive, TICKS_A_SECOND, level_on, vehicles};

/// The characters and ships that joined the only duel that runs, each with whether it is on the
/// second side.
fn helpers(fight: &Fight) -> Result<BTreeMap<u32, bool>, String> {
    let state = fight.drive.universe.cell_script_state(CELL);
    let ledger = &state.ok_or("the area has no scripts")?.mods.factions;
    let mut duels = ledger.agreements.values();
    match (duels.next(), duels.next()) {
        (Some(duel), None) => Ok(duel.helpers.clone()),
        _ => Err(format!("{} duels run", ledger.agreements.len())),
    }
}

/// The player fires at the station for half a second. The damage that all shots did.
fn attack(fight: &mut Fight, station: SimId) -> Result<i32, String> {
    let before = fight.hull(station)?;
    fight.fire(TICKS_A_SECOND / 2)?;
    fight.wait(2.0);
    match fight.shots()?.len() {
        0 => Ok(before - fight.hull(station)?),
        left => Err(format!("{left} shots still fly")),
    }
}

/// Whoever attacks a side of a duel joins the other side, and nobody has to accept a duel. The
/// player attacks a station, and two seconds later a mod starts a duel between the station and
/// another ship. The attack was before the duel, so the player is on no side. Then the player
/// attacks the station again and joins the side of the ship.
fn attack_before_a_duel() -> Result<String, String> {
    let duels = Duels {
        session: SessionRules {
            helpers: HelperRule::Joins,
            needs_consent: false,
            ..SessionRules::default()
        },
        ..Duels::default()
    };
    let level = level_on(BoxWorld::new(), vehicles()?)?.with_mods(Some(Arc::new(duels.clone())));
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    let middle = fight.middle()?;
    let mut ship = |vehicle: &str, at: [f32; 3]| {
        // A pilot without a record has a side and does nothing.
        let pilot = CraftPilot::new(InternId::of("nobody"), factions::NEUTRAL);
        let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
        let way = (0.0, [0.0; 3]);
        put(&mut fight.drive, vehicle, at, way, (WHOLE, Some(pilot)))
    };
    let station = ship(STATION, [300.0, 0.0, 0.0])?;
    let rival = ship(COURIER, [0.0, 600.0, 0.0])?;
    let first = attack(&mut fight, station)?;
    duels.ask([station, rival]);
    fight.wait(0.5);
    let before = helpers(&fight)?;
    let second = attack(&mut fight, station)?;
    let after = helpers(&fight)?;
    let own = [fight.drive.player, fight.drive.craft].map(|id| (id.0, true));
    check(
        first > 0 && second > 0 && before.is_empty() && after == BTreeMap::from(own),
        format!(
            "the player did {first} points of damage before the duel, and {before:?} joined a side when it began. After {second} more points of damage {after:?} were on a side. The player and the ship are {own:?}"
        ),
    )
}

/// The probe group `duels between ships`.
pub fn probes() -> Checks {
    vec![(
        "an attack before a duel is no help in it",
        attack_before_a_duel(),
    )]
}
