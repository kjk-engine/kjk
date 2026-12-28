//! A guest that uses `kjk.vehicle@1` and `kjk.space@1`, for the checks of the vehicles (`vehicle_probes::mods`).
//!
//! `kjk_handling` has two models. `stalls` floats where it is and goes wrong as soon as the pilot
//! gives full throttle. `raves` asks for far more than a vehicle may do.
//!
//! `kjk_on_event` puts the component `plates` on every vehicle that was hit. It counts the hits
//! that `kjk_on_craft_damage` was asked about. The first four hits do what they did, the next four
//! do half of it, four more do nothing, and each hit after them goes wrong.
//!
//! `kjk_part_tick` has three part functions. `looks` reads everything that a mod can read of
//! vehicles and keeps what it found in the component `looks`. `breaks` makes its vehicle heavier
//! and then goes wrong. `clerk` creates another ship and gives it orders, one step in each turn,
//! and keeps in the same component how far it is. A mod of a check has either the component
//! `plates` or `looks`.
//!
//! The functions that think for AI pilots, gunners and missiles are in `pilots`, and those that
//! take part in decisions about space are in `providers`. The function for keys is in `keys`.

#![no_std]

mod keys;
mod pilots;
mod providers;

// The guests' panic handler.
use kit as _;

use mod_abi::campaign::name_number;
use mod_abi::interop::{Event, method, store};
use mod_abi::space::{NewObject, journey, space};
use mod_abi::vehicle::{
    ContactFacts, CraftFacts, CraftHarm, HandlingOut, NewCraft, PartFacts, PartRow, SeatFacts,
    contact_level, craft_state, handling, hit, order, part_state, parts, seat_state, stat, vehicle,
};

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// `[vehicle.handling.stalls]`
const STALLS: u32 = method("stalls");
/// `[vehicle.handling.toils]`
const TOILS: u32 = method("toils");
/// The only component of the mod, `[components.plates]`.
const PLATES: u32 = 0;
/// `[vehicle.parts.looks]`, `[vehicle.parts.breaks]` and `[vehicle.parts.clerk]`
const LOOKS: u32 = method("looks");
const BREAKS: u32 = method("breaks");
const CLERK: u32 = method("clerk");
/// `[components.looks]`, in a mod without `plates`.
const FOUND: u32 = 0;
/// A number that no vehicle has.
const NOBODY: u32 = 0x3fff_ffff;
/// How many hits each kind of answer lasts.
const HITS: u32 = 4;

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_handling(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let handling = unsafe { handling(input, output) };
    let ctx = handling.ctx;
    // Every call counts itself, so that the checks see what is kept.
    let mut state = ctx.state;
    state[0] = state[0].wrapping_add(1);
    if ctx.model == TOILS {
        // It works until its fuel is gone.
        loop {
            state[0] = core::hint::black_box(state[0].wrapping_add(1));
        }
    }
    if ctx.model == STALLS {
        if ctx.translate[0] > 0.9 {
            core::arch::wasm32::unreachable()
        }
        return handling.answer(HandlingOut {
            accel: [0, 1, 2].map(|axis| -ctx.gravity[axis] - 5.0 * ctx.vel[axis]),
            state,
            ..HandlingOut::default()
        });
    }
    let forward = if ctx.translate[0] > 0.0 {
        f32::MAX
    } else {
        0.0
    };
    handling.answer(HandlingOut {
        accel: [forward, f32::NAN, -ctx.gravity[2]],
        spin_accel: [0.0, f32::INFINITY, 1.0e9],
        state,
        ..HandlingOut::default()
    })
}

fn heard(event: &Event<'_>) -> Result<(), i32> {
    let mut row = [0; 4];
    if event.topic == "vehicle.damaged"
        && let [Some(craft), _] = event.actors()
        && store::component(PLATES, craft, &mut row)?.is_none()
    {
        store::set_component(PLATES, craft, &row)?;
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
        None => -100,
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
    let (craft, harm) = (hit.ctx.craft, hit.ctx.harm);
    let mut row = [0; 4];
    match store::component(PLATES, craft, &mut row) {
        Ok(Some(4)) => {}
        Ok(_) => return -101,
        Err(error) => return error,
    }
    let count = u32::from_le_bytes(row);
    if let Err(error) = store::set_component(PLATES, craft, &(count + 1).to_le_bytes()) {
        return error;
    }
    match count / HITS {
        0 => hit.leave(),
        1 => hit.answer(CraftHarm {
            shield: harm.shield / 2,
            hull: harm.hull / 2,
            part: harm.part / 2,
        }),
        2 => hit.answer(CraftHarm::default()),
        _ => core::arch::wasm32::unreachable(),
    }
}

/// Everything that a mod can read of the vehicle of `part`, as 8 numbers.
fn found(part: &PartRow) -> Option<[u32; 8]> {
    let mut ids = [0; 16];
    let all = vehicle::list(0, &mut ids).len() as u32;
    let craft = vehicle::read(part.craft)?;
    let mut fitted = [PartFacts::default(); 32];
    let fitted = vehicle::parts(part.craft, 0, &mut fitted);
    let own = fitted
        .iter()
        .position(|own| own.part == part.part && own.state & part_state::WORKS != 0)?;
    // The same list from its second row on.
    let mut rest = [PartFacts::default(); 32];
    let is_shifted = vehicle::parts(part.craft, 1, &mut rest) == &fitted[1..];
    let mut seats = [SeatFacts::default(); 8];
    let seats = vehicle::seats(part.craft, 0, &mut seats);
    let pilot = seats
        .iter()
        .find(|seat| seat.state & seat_state::STEERS != 0)?;
    let mut contacts = [ContactFacts::default(); 8];
    let contacts = vehicle::contacts(part.craft, 0, &mut contacts);
    let scanned = contacts
        .iter()
        .filter(|contact| contact.level == contact_level::SCANNED && contact.vehicle != 0)
        .count();
    // Numbers that the host does not accept.
    let wrong = [
        vehicle::change_stat(part.craft, 1, 99, 10, 100),
        vehicle::change_stat(part.craft, 1, stat::MASS, 9_001, 100),
        vehicle::change_stat(part.craft, 1, stat::MASS, 10, 3_600_001),
        vehicle::read(NOBODY).is_some(),
    ];
    // The host accepts it, and the end of the tick shows that nobody has this number.
    let is_asked = vehicle::change_stat(NOBODY, 1, stat::MASS, 10, 100);
    let is_right = craft.parts == fitted.len() as u32
        && craft.seats == seats.len() as u32
        && craft.state & craft_state::IN_SPACE != 0
        && craft.pilot == pilot.occupant
        && craft.pilot == part.pilot
        && is_shifted
        && is_asked
        && wrong == [false; 4];
    Some([
        u32::from(is_right),
        all,
        craft.parts,
        own as u32,
        contacts.len() as u32,
        scanned as u32,
        craft.hull as u32,
        craft.state,
    ])
}

/// The next step of `clerk`. `row` has the number of the step, the ship that it created, how many
/// of its requests the host took, and how many wrong ones the host took.
fn order_about(part: &PartRow, row: &mut [u32; 4]) {
    const PILOT: u64 = name_number("kjk.vehicles:pilot/raider");
    let own = part.craft;
    let new = row[1];
    let (mut taken, mut wrong) = (0, 0);
    let mut asks = |is_taken: bool| taken += u32::from(is_taken);
    let mut never = |is_taken: bool| wrong += u32::from(is_taken);
    match row[0] {
        0 => {
            let ship = NewCraft {
                vehicle: name_number("kjk.vehicles:vehicle/courier"),
                pilot: PILOT,
                near: own,
                key: 42,
                faction: 3,
                turn_deg: 90.0,
                at: [300.0, 0.0, 50.0],
                reserved: 0,
            };
            asks(vehicle::create(&ship));
            never(vehicle::create(&NewCraft {
                at: [20_001.0, 0.0, 0.0],
                ..ship
            }));
            never(vehicle::create(&NewCraft {
                at: [0.0, f32::NAN, 0.0],
                ..ship
            }));
            never(vehicle::create(&NewCraft {
                turn_deg: 361.0,
                ..ship
            }));
            never(vehicle::create(&NewCraft {
                faction: 256,
                ..ship
            }));
        }
        1 => {
            // Newer ships have higher numbers.
            let mut ids = [0; 8];
            row[1] = vehicle::list(own, &mut ids).last().copied().unwrap_or(0);
            let new = row[1];
            asks(vehicle::change_hull(new, -100));
            asks(vehicle::set_part(new, name_number("engine_left"), 500));
            asks(vehicle::switch_part(new, name_number("gun_left"), false));
            let cloak = name_number("kjk.vehicles:part/sensor_cloak");
            asks(vehicle::refit_part(new, name_number("utility_2"), cloak));
            never(vehicle::set_part(new, name_number("engine_left"), 1_001));
            // The host takes this too. That nobody without a body can work in the seat shows at
            // the end of the tick.
            asks(vehicle::set_crew_skill(new, name_number("pilot"), 9));
            never(vehicle::set_crew_skill(new, name_number("pilot"), 256));
            let veteran = name_number("kjk.vehicles:gunner/veteran");
            asks(vehicle::set_gunner(new, name_number("pilot"), veteran));
            asks(vehicle::lock_seat(new, name_number("pilot"), true));
            asks(vehicle::set_cargo(new, 5_000));
            never(vehicle::set_cargo(new, 16_000_001));
            never(vehicle::set_cargo(new, -1));
        }
        2 => {
            asks(vehicle::cargo(new) == Some(5_000));
            never(vehicle::cargo(NOBODY).is_some());
            asks(vehicle::order(new, order::FOLLOW, own));
            asks(vehicle::order(new, order::ATTACK, own));
            asks(vehicle::send(new, order::HOLD, [100.0, 200.0, 300.0]));
            never(vehicle::order(new, 9, own));
            never(vehicle::order(new, order::ATTACK, mod_abi::NO_ID));
            never(vehicle::order(new, order::GO, mod_abi::NO_ID));
            never(vehicle::send(new, order::GO, [1.0e9, 0.0, 0.0]));
        }
        3 => {
            asks(vehicle::set_pilot(new, 0, 0));
            never(vehicle::set_pilot(new, PILOT, 300));
            let capsule = NewObject {
                object: name_number("kjk.vehicles:object/cargo_capsule"),
                near: own,
                key: 43,
                at: [0.0, 200.0, 0.0],
                vel: [2.0, 0.0, 0.0],
                turn_deg: [90.0, 0.0, 0.0],
                stays_ms: 60_000,
            };
            asks(space::create_object(&capsule));
            never(space::create_object(&NewObject {
                at: [20_001.0, 0.0, 0.0],
                ..capsule
            }));
            never(space::create_object(&NewObject {
                vel: [0.0, f32::NAN, 0.0],
                ..capsule
            }));
            never(space::create_object(&NewObject {
                vel: [3_001.0, 0.0, 0.0],
                ..capsule
            }));
            never(space::create_object(&NewObject {
                turn_deg: [0.0, 0.0, 361.0],
                ..capsule
            }));
        }
        4 => {
            // The capsule is the newest one now.
            let mut ids = [0; 8];
            let last = vehicle::list(own, &mut ids).last().copied().unwrap_or(0);
            let is_object = |craft: CraftFacts| craft.state & craft_state::OBJECT != 0;
            asks(vehicle::read(last).is_some_and(is_object));
            asks(vehicle::remove(last));
            // The host takes all of them. That they are not possible now shows at the end of the
            // tick.
            asks(vehicle::dock(own));
            asks(vehicle::undock(own));
            asks(vehicle::unseat(part.pilot));
            asks(vehicle::seat(part.pilot, new, 0));
            asks(space::travel(own, journey::STOP, 0));
            never(space::travel(own, 9, 0));
            never(space::travel(own, journey::JUMP, 0));
        }
        5 => asks(vehicle::remove(new)),
        _ => return,
    }
    row[0] += 1;
    row[2] += taken;
    row[3] += wrong;
}

/// `row` with 4 bytes for each number.
fn clerk(part: &PartRow) -> Result<(), i32> {
    let mut bytes = [0; 32];
    store::component(FOUND, part.craft, &mut bytes)?;
    let mut row = [0; 4];
    for (number, from) in row.iter_mut().zip(bytes.chunks_exact(4)) {
        *number = u32::from_le_bytes([from[0], from[1], from[2], from[3]]);
    }
    order_about(part, &mut row);
    for (number, into) in row.iter().zip(bytes.chunks_exact_mut(4)) {
        into.copy_from_slice(&number.to_le_bytes());
    }
    store::set_component(FOUND, part.craft, &bytes)
}

/// # Safety
/// The host calls it with its input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_part_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let parts = unsafe { parts(input) };
    for part in parts.rows {
        match part.hook {
            LOOKS => {
                let mut row = [0; 32];
                let numbers = found(part).unwrap_or_default();
                for (number, into) in numbers.iter().zip(row.chunks_exact_mut(4)) {
                    into.copy_from_slice(&number.to_le_bytes());
                }
                if let Err(error) = store::set_component(FOUND, part.craft, &row) {
                    return error;
                }
            }
            BREAKS => {
                vehicle::change_stat(part.craft, 1, stat::MASS, 1_000, 60_000);
                core::arch::wasm32::unreachable()
            }
            CLERK => {
                if let Err(error) = clerk(part) {
                    return error;
                }
            }
            _ => return -102,
        }
    }
    0
}
