//! The function `scanner` of the cargo scanner.
//!
//! `kjk_part_tick` runs once a second for each scanner in the game. A ship of the patrol flies
//! to the ships of the players that it finds. The game's own sensors scan a ship that stays near
//! for some seconds. After that the function knows what the party carries.
//!
//! When there are smuggled goods, the players have 20 seconds to stop their ship. The patrol then
//! takes the goods and a fine. It attacks a ship that does not stop.
//!
//! `kjk_on_event` hears whether the game carried out the trade for the goods and the fine. It
//! also hears when a player enters a ship. In open space without star systems it sends a ship of
//! the patrol there, because nobody else would.

#![no_std]

mod text;

use mod_abi::NO_ID;
use mod_abi::campaign::{CREDITS, Good, ItemRow, Leg, MOST_LEGS, Owner, economy, name_number};
use mod_abi::interop::{Event, fact, interop, method, store};
use mod_abi::space::space;
use mod_abi::vehicle::{
    ContactFacts, CraftFacts, NewCraft, PartRow, SeatFacts, contact_level, craft_state, order,
    part_state, parts, vehicle,
};

use text::Facts;

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// `[vehicle.parts.scanner]`.
const SCANNER: u32 = method("scanner");
/// `[components.case]`, `[components.cleared]` and `[components.notice]`. The components have
/// numbers in the order of their names.
const CASE: u32 = 0;
const CLEARED: u32 = 1;
const NOTICE: u32 = 2;

/// Items whose names begin like this are smuggled goods.
const CONTRABAND: &str = "contra_";
/// How many kinds of items the module reads with one call. Each call uses fuel for all kinds that
/// the party has, also for those that it does not return. So two calls for many of them use much less
/// than many calls for a few. These rows take 20 KB of the 32 KB that a module has for its variables.
const KINDS: usize = 512;
/// The fine for each of them, in credits.
const FINE: u32 = 250;
/// In these star systems nobody cares about smuggled goods.
const LAWLESS: [u64; 1] = [name_number("kjk.space:system/nar_shaddaa")];

/// How long the players have to stop their ship, in milliseconds.
const STOP_MS: u64 = 20_000;
/// A ship that is slower than this has stopped, in metres per second.
const STANDS_M_S: f32 = 10.0;
/// How long the patrol attacks a ship that did not stop, in milliseconds.
const ATTACK_MS: u64 = 180_000;
/// How long a searched ship is left alone, in milliseconds.
const CLEARED_MS: u64 = 600_000;
/// The patrol flies closer to a ship that is further away than this, in metres.
const BESIDE_M: f32 = 600.0;
/// It flies to a place so far above the ship, in metres.
const ABOVE_M: f32 = 150.0;

/// The ship of the patrol, its pilot and its faction, as in `records/patrol.rec.toml`.
const CUTTER: u64 = name_number("customs:loadout/cutter");
const PILOT: u64 = name_number("kjk.vehicles:pilot/patrol");
const FACTION: u32 = 5;
/// Where a ship of the patrol appears: forward, to the left and up from the ship of the player,
/// in metres.
const COMES_AT: [f32; 3] = [2_500.0, 600.0, 200.0];

/// What the function gives back when the host refused something that it always allows.
const REFUSED: i32 = -100;

/// What a ship of the patrol does with a ship that has smuggled goods.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// It told the other ship to stop.
    Stop,
    Attack,
}

#[derive(Clone, Copy)]
struct Case {
    ship: u32,
    stage: Stage,
    until_ms: u64,
}

impl Case {
    const BYTES: usize = 16;

    fn of(patrol: u32) -> Result<Option<Case>, i32> {
        let mut row = [0; Self::BYTES];
        if store::component(CASE, patrol, &mut row)?.is_none() {
            return Ok(None);
        }
        let word = |at: usize| u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
        Ok(Some(Case {
            ship: word(0),
            stage: if word(4) == 0 {
                Stage::Stop
            } else {
                Stage::Attack
            },
            until_ms: u64::from(word(8)) | u64::from(word(12)) << 32,
        }))
    }

    fn keep(self, patrol: u32) -> Result<(), i32> {
        let mut row = [0; Self::BYTES];
        row[..4].copy_from_slice(&self.ship.to_le_bytes());
        row[4] = u8::from(self.stage == Stage::Attack);
        row[8..].copy_from_slice(&self.until_ms.to_le_bytes());
        store::set_component(CASE, patrol, &row)
    }

    /// The patrol is done with it and flies as before.
    fn close(self, patrol: u32) -> Result<(), i32> {
        store::remove_component(CASE, patrol)?;
        store::remove_component(NOTICE, self.ship)?;
        done(vehicle::order(patrol, order::FREE, NO_ID))
    }

    /// Tells the players on the ship about it. Their display reads it (`view_wasm/src/lib.rs`).
    fn tell(self, fine: u32) -> Result<(), i32> {
        let mut row = [0; 16];
        row[..8].copy_from_slice(&self.until_ms.to_le_bytes());
        row[8..12].copy_from_slice(&fine.to_le_bytes());
        row[12] = u8::from(self.stage == Stage::Attack);
        store::set_component(NOTICE, self.ship, &row)
    }
}

/// An order is refused here only when its numbers are wrong or the mod asked for too much.
fn done(is_asked: bool) -> Result<(), i32> {
    if is_asked { Ok(()) } else { Err(REFUSED) }
}

/// Until when the patrol leaves a ship alone.
fn cleared(ship: u32) -> Result<Option<u64>, i32> {
    let mut until = [0; 8];
    let row = store::component(CLEARED, ship, &mut until)?;
    Ok(row.map(|_| u64::from_le_bytes(until)))
}

/// Whether a ship was searched a short time ago, or another ship of the patrol deals with it.
fn is_cleared(ship: u32, now_ms: u64) -> Result<bool, i32> {
    Ok(cleared(ship)?.is_some_and(|until_ms| now_ms < until_ms))
}

fn clear(ship: u32, until_ms: u64) -> Result<(), i32> {
    store::set_component(CLEARED, ship, &until_ms.to_le_bytes())
}

/// The character who answers for a ship: the one who steers it, or else the first one on board.
fn master(ship: &CraftFacts) -> Option<u32> {
    if ship.pilot != NO_ID {
        return Some(ship.pilot);
    }
    let mut seats = [SeatFacts::default(); 32];
    let seats = vehicle::seats(ship.craft, 0, &mut seats);
    let taken = seats.iter().find(|seat| seat.occupant != NO_ID);
    taken.map(|seat| seat.occupant)
}

/// The smuggled goods of the party. Gives how many kinds and how many pieces there are, and puts
/// the first kinds into `found`.
// The large list has to be there only once.
#[inline(never)]
fn contraband(master: u32, found: &mut [ItemRow]) -> Result<(usize, u32), i32> {
    let (mut kinds, mut pieces, mut skip) = (0, 0, 0);
    let mut rows = [ItemRow::EMPTY; KINDS];
    loop {
        let count = economy::items(Owner::Holder(master), skip, &mut rows)?;
        // The items are sorted by their names.
        let rows = &rows[..count];
        let first = rows.partition_point(|row| row.template.as_str() < CONTRABAND);
        for row in &rows[first..] {
            if !row.template.as_str().starts_with(CONTRABAND) {
                return Ok((kinds, pieces));
            }
            if let Some(place) = found.get_mut(kinds) {
                *place = *row;
                kinds += 1;
                pieces += row.count;
            }
        }
        if count < KINDS {
            return Ok((kinds, pieces));
        }
        skip += count as u32;
    }
}

/// How far `to` is from `from`, in metres and squared.
fn square(from: [f32; 3], to: [f32; 3]) -> f32 {
    (0..3)
        .map(|axis| (to[axis] - from[axis]) * (to[axis] - from[axis]))
        .sum()
}

/// Sends the patrol to a place beside a ship that is far away.
fn come_near(patrol: &CraftFacts, at: [f32; 3]) -> Result<(), i32> {
    if square(patrol.at, at) > BESIDE_M * BESIDE_M {
        let beside = [at[0], at[1], at[2] + ABOVE_M];
        done(vehicle::send(patrol.craft, order::GO, beside))?;
    }
    Ok(())
}

/// Looks for a ship of the players that was not searched yet, flies to it and searches it.
fn look(patrol: &CraftFacts, now_ms: u64) -> Result<(), i32> {
    let mut contacts = [ContactFacts::default(); 64];
    for contact in vehicle::contacts(patrol.craft, 0, &mut contacts) {
        if contact.level < contact_level::IDENTIFIED || is_cleared(contact.craft, now_ms)? {
            continue;
        }
        let Some(ship) = vehicle::read(contact.craft) else {
            continue;
        };
        let is_free =
            ship.state & (craft_state::OUT | craft_state::DOCKED | craft_state::TRAVELS) == 0;
        if ship.state & craft_state::PARTY == 0 || !is_free {
            continue;
        }
        let Some(master) = master(&ship) else {
            continue;
        };
        if space::ship(ship.craft).is_some_and(|place| LAWLESS.contains(&place.system)) {
            continue;
        }
        if contact.level < contact_level::SCANNED {
            return come_near(patrol, ship.at);
        }
        return search(patrol.craft, ship.craft, master, now_ms);
    }
    Ok(())
}

/// The scan of a ship is complete.
fn search(patrol: u32, ship: u32, master: u32, now_ms: u64) -> Result<(), i32> {
    let mut found = [ItemRow::EMPTY; MOST_LEGS - 1];
    let (_, pieces) = contraband(master, &mut found)?;
    let actors = [Some(patrol), Some(ship)];
    if pieces == 0 {
        clear(ship, now_ms + CLEARED_MS)?;
        done(vehicle::order(patrol, order::FREE, NO_ID))?;
        return interop::send("customs.cleared", &[], actors);
    }
    let case = Case {
        ship,
        stage: Stage::Stop,
        until_ms: now_ms + STOP_MS,
    };
    let fine = pieces.saturating_mul(FINE);
    case.keep(patrol)?;
    case.tell(fine)?;
    // The other ships of the patrol leave the matter to this one.
    clear(ship, case.until_ms + ATTACK_MS)?;
    let facts = Facts::new()
        .with("pieces", pieces)
        .with("fine", fine)
        .with("seconds", (STOP_MS / 1_000) as u32);
    interop::send("customs.stop", facts.bytes(), actors)
}

/// The ship has stopped. The patrol takes the goods and as much of the fine as the party has.
fn fine(ship: u32, master: u32, now_ms: u64) -> Result<(), i32> {
    let mut found = [ItemRow::EMPTY; MOST_LEGS - 1];
    let (kinds, pieces) = contraband(master, &mut found)?;
    clear(ship, now_ms + CLEARED_MS)?;
    if pieces == 0 {
        return Ok(());
    }
    let owner = Some(Owner::Holder(master));
    let has = u32::try_from(economy::money(Owner::Holder(master), CREDITS)?).unwrap_or(0);
    let amount = has.min(pieces.saturating_mul(FINE));
    let mut legs = [Leg {
        from: owner,
        to: Some(Owner::World),
        good: Good::Money {
            currency: CREDITS,
            amount,
        },
    }; MOST_LEGS];
    for (leg, row) in legs[1..].iter_mut().zip(&found[..kinds]) {
        // Something without a new owner is gone.
        *leg = Leg {
            from: owner,
            to: None,
            good: Good::Items {
                template: row.template,
                count: row.count,
            },
        };
    }
    // Somebody without money has nothing to pay.
    let first = usize::from(amount == 0);
    economy::trade(ship, master, &legs[first..=kinds])
}

/// The work for a ship of the patrol that knows of smuggled goods.
fn go_on(patrol: &CraftFacts, case: Case, now_ms: u64) -> Result<(), i32> {
    let ship = vehicle::read(case.ship);
    let Some((ship, master)) = ship.and_then(|ship| Some((ship, master(&ship)?))) else {
        // The ship is gone, or nobody is left who could answer.
        return case.close(patrol.craft);
    };
    let is_out = ship.state & craft_state::OUT != 0;
    if is_out || square([0.0; 3], ship.vel) < STANDS_M_S * STANDS_M_S {
        fine(ship.craft, master, now_ms)?;
        return case.close(patrol.craft);
    }
    if now_ms < case.until_ms {
        return match case.stage {
            Stage::Stop => come_near(patrol, ship.at),
            Stage::Attack => Ok(()),
        };
    }
    if case.stage == Stage::Attack {
        // It got away.
        return case.close(patrol.craft);
    }
    let attack = Case {
        stage: Stage::Attack,
        until_ms: now_ms + ATTACK_MS,
        ..case
    };
    let mut found = [ItemRow::EMPTY; MOST_LEGS - 1];
    let (_, pieces) = contraband(master, &mut found)?;
    attack.keep(patrol.craft)?;
    attack.tell(pieces.saturating_mul(FINE))?;
    done(vehicle::order(patrol.craft, order::ATTACK, ship.craft))?;
    interop::send(
        "customs.attack",
        &[],
        [Some(patrol.craft), Some(ship.craft)],
    )
}

/// The work for one scanner.
fn work(part: &PartRow, now_ms: u64) -> Result<(), i32> {
    let Some(patrol) = vehicle::read(part.craft) else {
        return Ok(());
    };
    // Only an AI pilot carries out the orders of this function.
    let is_ready = patrol.state & craft_state::STEERED != 0
        && patrol.state & (craft_state::PARTY | craft_state::OUT) == 0;
    let case = Case::of(part.craft)?;
    if !is_ready {
        return case.map_or(Ok(()), |case| case.close(part.craft));
    }
    match case {
        Some(case) => go_on(&patrol, case, now_ms),
        None if part.is(part_state::WORKS) => look(&patrol, now_ms),
        None => Ok(()),
    }
}

/// # Safety
/// The host calls it with its input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_part_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let parts = unsafe { parts(input) };
    for part in parts.rows.iter().filter(|part| part.hook == SCANNER) {
        if let Err(error) = work(part, parts.ctx.now_ms) {
            return error;
        }
    }
    0
}

/// A player has entered a ship. The patrol comes once to each ship that is in open space and in no
/// star system.
fn entered(event: &Event<'_>) -> Result<(), i32> {
    let ship = event.actors().into_iter().flatten();
    let Some(ship) = ship.filter_map(vehicle::read).next() else {
        return Ok(());
    };
    let is_known = cleared(ship.craft)?.is_some();
    let is_there = ship.state & (craft_state::IN_SPACE | craft_state::PARTY)
        == craft_state::IN_SPACE | craft_state::PARTY;
    if is_known || !is_there || space::ship(ship.craft).is_some() {
        return Ok(());
    }
    // The ship is not searched yet, so its time is over already.
    clear(ship.craft, 0)?;
    done(vehicle::create(&NewCraft {
        vehicle: CUTTER,
        pilot: PILOT,
        near: ship.craft,
        faction: FACTION,
        turn_deg: 180.0,
        at: COMES_AT,
        ..NewCraft::default()
    }))
}

/// The answer of the game to a trade. The number of the trade is the ship that pays.
fn answered(event: &Event<'_>) -> Result<(), i32> {
    let number = fact(event.payload, "number").and_then(|number| number.parse().ok());
    let Some(ship) = number else {
        return Ok(());
    };
    if event.topic == "trade.accepted" {
        return interop::send("customs.paid", &[], [None, Some(ship)]);
    }
    // The goods or the money were gone in the meantime. The patrol searches the ship again.
    store::remove_component(CLEARED, ship)?;
    Ok(())
}

/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    let Some(event) = Event::read(input) else {
        return REFUSED;
    };
    let result = match event.topic {
        "vehicle.entered" => entered(&event),
        _ => answered(&event),
    };
    match result {
        Ok(()) => 0,
        Err(error) => error,
    }
}
