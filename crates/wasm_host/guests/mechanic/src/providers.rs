//! The functions that take part in decisions about space. `vehicle_probes::providers` has the
//! same rules in native code, and its checks compare the two.
//!
//! A freighter makes the rules about sensors, detail and travel go wrong, a hold for exactly 7
//! units the one about trade, the fourth visit the one about encounters, and the generator
//! `raves` is wrong in each of its versions.

use core::fmt::Write;

use mod_abi::campaign::name_number;
use mod_abi::interop::method;
use mod_abi::providers::{
    Deal, GroupRow, LookRow, Reading, SECTOR_KM, Sector, TravelRow, Way, details, look_state,
    prices, refusal, sector, sensors, side, trader, travel, visit, way,
};
use mod_abi::vehicle::contact_level;

const FREIGHTER: u64 = name_number("kjk.vehicles:vehicle/freighter");
const COURIER: u64 = name_number("kjk.vehicles:vehicle/courier");
const REGULAR: u64 = name_number("kjk.vehicles:pilot/regular");
const RAIDER: u64 = name_number("kjk.vehicles:pilot/raider");
const DUEL: u64 = name_number("mechanic:encounter/duel");
/// `[space.generators.raves]`. The other generator is `spiral`.
const RAVES: u32 = method("raves");

const HOUR_MS: u64 = 3_600_000;
/// How many times as far as usual a craft sees others.
const SEES: f32 = 1.5;
/// How many units a trader buys at most.
const BUYS: u32 = 5;
/// How many star systems `spiral` puts into a sector.
const SYSTEMS: u8 = 12;

/// A craft sees half as far again as usual, and it never finishes a scan.
fn sees(look: &LookRow) -> Reading {
    if look.other_vehicle == FREIGHTER {
        // There is no such level.
        return Reading {
            level: 9,
            scan_ms: 0,
        };
    }
    let [x, y, z] = look.at;
    let far = look.sensors_m * look.signature * SEES;
    let is_seen = !look.is(look_state::HIDDEN) && x * x + y * y + z * z <= far * far;
    match look.level {
        0 if is_seen => Reading {
            level: contact_level::DETECTED,
            scan_ms: 0,
        },
        contact_level::SCANNED => Reading {
            level: contact_level::IDENTIFIED,
            scan_ms: 0,
        },
        _ => look.so_far(),
    }
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_sensors(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    unsafe { sensors(input, output) }.answer(|_, look| sees(look))
}

/// The crafts that are the farthest away come first.
///
/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_detail(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    unsafe { details(input, output) }.answer(|_, craft| match craft.vehicle {
        FREIGHTER => f32::NAN,
        _ => 1.0e9 - craft.far_m,
    })
}

/// Jumps take twice as long, every lane has a trap, engines charge in half of the time and fly
/// half as fast, and everybody may land.
fn goes(ask: &TravelRow) -> Way {
    let mut way = ask.so_far;
    if ask.ship == FREIGHTER {
        return Way {
            number: f64::NAN,
            charge_ms: u32::MAX,
            refusal: refusal::NONE,
            ..way
        };
    }
    match ask.what {
        travel::JUMP => {
            way.charge_ms *= 2;
            way.way_ms *= 2;
            way.stages = 4;
        }
        travel::STAGE if ask.lane != 0 && ask.nth == 2 => way.refusal = refusal::NOT_NOW,
        travel::CHARGE => way.charge_ms /= 2,
        travel::CRUISE => way.number *= 0.5,
        travel::ARRIVE => way.number *= 2.0,
        travel::WAIT if ask.ships > 0 => way.refusal = refusal::NOT_NOW,
        travel::LAND => {
            way.refusal = refusal::NONE;
            way.charge_ms = 9_000;
        }
        travel::LAUNCH => way.charge_ms += 1_000,
        _ => {}
    }
    way
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_travel(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    unsafe { way(input, output, goes) }
}

/// Everything costs once, twice or three times as much, and that changes every hour.
///
/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_prices(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    unsafe { prices(input, output) }
        .answer(|_, good| good.so_far * (1 + (good.galaxy_ms / HOUR_MS % 3) as u32))
}

/// A trader goes to the place with the highest number and takes a little of the first good along.
///
/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_trade(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let trader = unsafe { trader(input, output) };
    let to = trader.places.iter().map(|place| place.place).max();
    let good = trader.here().iter().find(|shelf| shelf.stock >= 1.0);
    let good = good.filter(|_| trader.ctx.cargo == 0);
    let units = match trader.ctx.hold {
        // Such a hold has no room for so many.
        7 => 8,
        hold => hold.min(BUYS),
    };
    let deal = to.map(|to| Deal {
        to,
        good: good.map_or(0, |shelf| shelf.good),
        units: good.map_or(0, |_| units),
        reserved: 0,
    });
    trader.answer(deal)
}

/// Nobody is there at the first visit, a duel at the second one, and a raider with a few couriers
/// at the third one.
///
/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_encounter(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let visit = unsafe { visit(input, output) };
    let count = 1 + (visit.ctx.seed % 3) as u32;
    let raider = GroupRow {
        at: [1_500.0, 0.0, 200.0],
        after_s: 5.0,
        hull: [1.0, 0.5],
        faction: 1,
        attacks: 1,
        ..GroupRow::new(COURIER, RAIDER, 2)
    };
    let others = GroupRow {
        side: side::ALLY,
        after_s: 5.0,
        ..GroupRow::new(COURIER, REGULAR, count)
    };
    match visit.ctx.times {
        0 => visit.nobody(),
        1 => visit.record(DUEL),
        2 => visit.answer(&[raider, others]),
        // No record has the number of this ship.
        3 => visit.answer(&[GroupRow::new(1, RAIDER, 1)]),
        _ => visit.keep(),
    }
}

/// Writes the star system `nth` of a sector with its sun.
fn system(out: &mut Sector<'_>, nth: u8) -> core::fmt::Result {
    let [x, y, z] = out.ctx.sector;
    let at = (out.ctx.sector).map(|part| i64::from(part) * SECTOR_KM);
    let step = SECTOR_KM / 20 * (i64::from(nth) + 1);
    let radius_km = 500_000 + out.ctx.seed;
    write!(
        out,
        "[[records]]\nrecord = \"mechanic:system/s_{x}_{y}_{z}_{nth}\"\n[records.fields]\nname = \"S {nth}\"\ngalaxy = \"mechanic:galaxy/spiral\"\ngalaxy_km = [{}, {}, {}]\nstars = [\"mechanic:body/s_{x}_{y}_{z}_{nth}\"]\n",
        at[0] + step,
        at[1] + step,
        at[2] + step
    )?;
    write!(
        out,
        "[[records]]\nrecord = \"mechanic:body/s_{x}_{y}_{z}_{nth}\"\n[records.fields]\nname = \"Sun {nth}\"\nkind = \"star\"\nradius_km = {radius_km}\nspace_radius_km = 7000000\n"
    )
}

/// `[space.generators.raves]`: each version does something else that a generator may not do.
fn raves(mut out: Sector<'_>) -> i32 {
    let written = match out.ctx.version {
        1 => out.write_str("this is no record"),
        2 => out.write_str(
            "[[records]]\nrecord = \"kjk.space:good/stolen\"\n[records.fields]\nname = \"Stolen\"\nprice = 1\n",
        ),
        3 => {
            out.ctx.sector[0] += 1;
            system(&mut out, 0)
        }
        4 => return out.more([1; 16]),
        _ => core::arch::wasm32::unreachable(),
    };
    match written {
        Ok(()) => out.done(),
        Err(_) => -100,
    }
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_generate(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let mut out = unsafe { sector(input, output) };
    if out.ctx.generator == RAVES {
        return raves(out);
    }
    let mut nth = out.ctx.cursor[0];
    while nth < SYSTEMS {
        let used = out.used();
        if system(&mut out, nth).is_err() {
            out.back_to(used);
            let mut cursor = [0; 16];
            cursor[0] = nth;
            return out.more(cursor);
        }
        nth += 1;
    }
    out.done()
}
