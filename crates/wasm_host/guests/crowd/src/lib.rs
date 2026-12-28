//! A guest that many mods of one profile use at the same time, for the check of 50 mods
//! (`vehicle_probes::crowd`). Each mod names other hooks of it in its manifest.
//!
//! `kjk_on_event` counts the hits of every ship in the component `hits`, makes a ship that was hit
//! turn more slowly for two seconds, and sends the event `crowd.hit` for every eighth hit.
//! `kjk_on_craft_damage` takes a tenth of each hit away. `kjk_system_tick` reads all ships, 30 of
//! them in a call, and looks closely at the first of them. It stays below half of the fuel of a
//! call, as the guide for mods asks. `kjk_part_tick` reads the ship of each part.

#![no_std]

// The guests' panic handler.
use kit as _;

use mod_abi::campaign::work;
use mod_abi::interop::{Event, interop, store};
use mod_abi::vehicle::{ContactFacts, CraftHarm, PartFacts, hit, parts, stat, vehicle};

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The only component of the mod, `[components.hits]`.
const HITS: u32 = 0;
/// The ships that one call of the system reads.
const SHIPS_OF_CALL: usize = 30;
/// The most parts of a ship that a mod reads here.
const MOST_PARTS: usize = 32;
/// What the function gives back when the host refused something that it always allows.
const REFUSED: i32 = -100;

fn heard(event: &Event<'_>) -> Result<(), i32> {
    let [Some(craft), _] = event.actors() else {
        return Ok(());
    };
    let mut row = [0; 4];
    store::component(HITS, craft, &mut row)?;
    let count = u32::from_le_bytes(row) + 1;
    store::set_component(HITS, craft, &count.to_le_bytes())?;
    if !vehicle::change_stat(craft, 1, stat::TURN, -10, 2_000) {
        return Err(REFUSED);
    }
    if count.is_multiple_of(8) {
        interop::send("crowd.hit", &[], [Some(craft), None])?;
    }
    Ok(())
}

/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    match Event::read(input).map(|event| heard(&event)) {
        Some(Ok(())) => 0,
        Some(Err(error)) => error,
        None => REFUSED,
    }
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_craft_damage(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let hit = unsafe { hit(input, output) };
    let harm = hit.ctx.harm;
    hit.answer(CraftHarm {
        shield: harm.shield - harm.shield / 10,
        hull: harm.hull - harm.hull / 10,
        part: harm.part,
    })
}

/// Reads what the sensors of a ship have found, and its parts. Gives the number of the parts. A
/// ship can have no contacts, and an escape pod has no parts.
fn reads(craft: u32) -> usize {
    let mut contacts = [ContactFacts::default(); 64];
    let mut fitted = [PartFacts::default(); MOST_PARTS];
    vehicle::contacts(craft, 0, &mut contacts);
    vehicle::parts(craft, 0, &mut fitted).len()
}

/// Reads everything about a ship. False when the host does not know the ship, or when it gives
/// fewer parts than the ship has.
fn looks_closely(craft: u32) -> bool {
    vehicle::read(craft).is_some_and(|facts| reads(craft) == (facts.parts as usize).min(MOST_PARTS))
}

/// # Safety
/// The host calls it with its input and with room for the cursor.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_system_tick(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let work = unsafe { work(input, output) };
    let mut ids = [0; SHIPS_OF_CALL];
    let ships = vehicle::list(work.at() as u32, &mut ids);
    let (first, others) = match ships.split_first() {
        Some((first, others)) => (Some(first), others),
        None => (None, ships),
    };
    let is_known = first.is_none_or(|ship| looks_closely(*ship))
        && (others.iter()).all(|ship| vehicle::read(*ship).is_some());
    if !is_known {
        return REFUSED;
    }
    match ships.last() {
        Some(last) if ships.len() == SHIPS_OF_CALL => {
            let last = u64::from(*last);
            work.go_on(last)
        }
        _ => work.done(),
    }
}

/// # Safety
/// The host calls it with its input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_part_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let parts = unsafe { parts(input) };
    let is_right = parts.rows.iter().all(|part| reads(part.craft) > 0);
    if is_right { 0 } else { REFUSED }
}
