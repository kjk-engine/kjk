//! The functions that think for AI pilots, AI gunners and missiles. Each kind has one that works
//! and one with the name `raves` that goes wrong.

use mod_abi::interop::method;
use mod_abi::pilots::{
    GuideRow, GuideWay, Plan, PlanRow, PreyRow, choice, choices, gunners, missiles, plans,
};
use mod_abi::vehicle::{ContactFacts, contact_level, vehicle};

/// Another planner of the mod than `hunter`, and another function than `careful`, `weakest` and
/// `climb`.
const RAVES: u32 = method("raves");
/// How long a missile climbs. After the climb it gives up a target that is farther away than this.
const CLIMBS_MS: u32 = 1_500;
const GIVES_UP_M: f32 = 2_000.0;

/// `[vehicle.planners.hunter]`: attacks the enemy that has the least left of its hull, among
/// those that the sensors have identified.
fn hunts(pilot: &PlanRow) -> Plan {
    let mut contacts = [ContactFacts::default(); 16];
    let contacts = vehicle::contacts(pilot.craft, 0, &mut contacts);
    let weakest = contacts
        .iter()
        .filter(|contact| contact.is_enemy != 0 && contact.level >= contact_level::IDENTIFIED)
        .min_by(|a, b| a.hull.total_cmp(&b.hull).then(a.craft.cmp(&b.craft)));
    weakest.map_or(Plan::AS_TOLD, |contact| Plan::attack(contact.craft))
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_pilot_plan(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let asked = unsafe { plans(input, output) };
    asked.answer(|_, pilot| match pilot.planner {
        RAVES => core::arch::wasm32::unreachable(),
        _ => hunts(pilot),
    })
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_pilot_decide(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let asked = unsafe { choices(input, output) };
    asked.answer(|_, pilot| match pilot.choices {
        // There is no such choice.
        RAVES => 99,
        // `careful` flees as soon as a tenth of the hull is gone.
        _ if pilot.hull < 0.9 => choice::FLEE,
        _ => choice::BY_RECORD,
    })
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_turret_choose(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let gunners = unsafe { gunners(input, output) };
    let weakest = |a: &&PreyRow, b: &&PreyRow| {
        (a.hull_share.total_cmp(&b.hull_share)).then(a.craft.cmp(&b.craft))
    };
    gunners.answer(|gunner, found| match gunner.policy {
        RAVES => core::arch::wasm32::unreachable(),
        _ => found.iter().min_by(weakest).map(|prey| prey.craft),
    })
}

/// `climb` flies upward first and then to its target.
fn climbs(missile: &GuideRow) -> GuideWay {
    let [x, y, z] = missile.to;
    let is_near = x * x + y * y + z * z < GIVES_UP_M * GIVES_UP_M;
    if missile.age_ms < CLIMBS_MS {
        GuideWay::toward([0.0, 0.0, 1.0])
    } else if is_near && missile.target != mod_abi::NO_ID {
        GuideWay::toward(missile.to)
    } else {
        GuideWay::lost()
    }
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_missile_guide(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let asked = unsafe { missiles(input, output) };
    asked.answer(|_, missile| match missile.guide {
        // This is no direction.
        RAVES => GuideWay::toward([f32::NAN; 3]),
        _ => climbs(missile),
    })
}
