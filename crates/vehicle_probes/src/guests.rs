//! A check of a player who is away in a world with ships. In a project with the rule
//! `absent = "sleeps_aboard"` the character sleeps in a ship.

use std::sync::Arc;

use sim::hooks::{Hooks, ModHooks};
use sim::probe::{Checks, check};
use sim::{Command, Seat, TickInput, buttons};
use sim_core::InternId;
use sim_core::campaign::{AbsentRule, SessionRules};
use sim_world::Absence;
use sim_world::craft::AttachSlot;

use crate::{COURIER, Drive, TICK_MS, ground, level_on, vehicles};

const GUEST: Seat = Seat(1);

struct Sleeps;

impl ModHooks for Sleeps {
    fn hooks(&self) -> Hooks {
        Hooks {
            session: SessionRules {
                absent: AbsentRule::SleepsAboard,
                ..SessionRules::default()
            },
            ..Hooks::default()
        }
    }

    fn digest(&self) -> [u8; 32] {
        [0x51; 32]
    }
}

/// The second player gives no command for a minute. The character sits down in the courier
/// beside it, and not in the pilot's seat. When the player is back, the character gets out.
fn sleeps_aboard() -> Result<String, String> {
    let level = level_on(ground(), vehicles()?)?.with_mods(Some(Arc::new(Sleeps)));
    let drive = Drive::with_seats(level, false, 2)?;
    let mut drive = drive.parked(COURIER, [14.0, 0.0, 3.0], false)?;
    let ship = drive.craft;
    let guest = drive.snapshot()?.body(GUEST).ok_or("no second player")?.id;
    let on = |drive: &mut Drive| {
        let state = drive.universe.craft(guest).and_then(|state| state.attached);
        state.filter(|on| on.parent == ship).map(|on| on.slot)
    };
    let keep_ms = rules::DEFAULTS.party.seats.keep_ms;
    let ticks = keep_ms / u64::from(TICK_MS);
    for _ in 0..ticks - 10 {
        drive.step(Command::default(), None);
    }
    let before = on(&mut drive);
    for _ in 0..20 {
        drive.step(Command::default(), None);
    }
    let (asleep, absence) = (on(&mut drive), drive.snapshot()?.absence(GUEST));
    let pilot = (drive.catalog().vehicle(InternId::of(COURIER))).and_then(|def| def.pilot_seat());
    let steers = match asleep {
        Some(AttachSlot::Seat(nth)) => pilot == Some(usize::from(nth)),
        _ => false,
    };
    let both = |drive: &mut Drive, buttons: u16, ticks: u32| {
        for _ in 0..ticks {
            let mut input = TickInput::default();
            input.insert(crate::PLAYER, Command::default());
            let command = Command {
                buttons,
                ..Command::default()
            };
            input.insert(GUEST, command);
            drive.tick(&input);
        }
    };
    both(&mut drive, 0, 5);
    let is_back = drive.snapshot()?.body(GUEST).map(|body| body.id) == Some(guest);
    let still = on(&mut drive) == asleep;
    both(&mut drive, buttons::USE, 1);
    both(&mut drive, 0, 400);
    let is_out = on(&mut drive).is_none();
    check(
        before.is_none()
            && asleep.is_some()
            && !steers
            && absence == Some(Absence::Asleep)
            && is_back
            && still
            && is_out,
        format!(
            "after {keep_ms} ms the character is in the seat {asleep:?} of the ship and {absence:?}. It is in the pilot's seat: {steers}. The player plays it again after the first command: {is_back}, in the same seat: {still}. It gets out with the use key: {is_out}"
        ),
    )
}

/// The probe group `sleeping players`.
pub fn probes() -> Checks {
    vec![("an absent player sleeps in the ship", sleeps_aboard())]
}
