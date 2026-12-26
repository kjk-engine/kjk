//! The prompt of the takedowns.
//!
//! `kjk_view_frame` runs once for each picture of the game. The prompt is on the screen while the
//! player's character is in stealth and an enemy within 2 metres looks the other way. The layout
//! in `ui/mipc28x6.toml` shows it. A module like this changes nothing in the game.

#![no_std]

use mod_abi::view::host::{self, EntitiesIter};
use mod_abi::view::{ViewEntity, entity_flags};

mod_abi::export_view_mod!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {}

/// The same numbers as in `wasm/src/lib.rs`.
const REACH_M: f32 = 2.0;
const BEHIND: f32 = -0.35;

/// Characters that the mod leaves alone.
const UNFIT: u32 =
    entity_flags::PROTECTED | entity_flags::DROID | entity_flags::BEAST | entity_flags::HELD;

fn is_in_reach(own: &ViewEntity, other: &ViewEntity) -> bool {
    let way = [0, 1, 2].map(|axis| own.pos[axis] - other.pos[axis]);
    way.iter().map(|way| way * way).sum::<f32>() <= REACH_M * REACH_M
}

/// Whether `own` is behind `other`.
fn is_behind(own: &ViewEntity, other: &ViewEntity) -> bool {
    let (sin, cos) = host::sin_cos_deg(other.yaw);
    let way = [own.pos[0] - other.pos[0], own.pos[1] - other.pos[1]];
    let along = way[0] * cos + way[1] * sin;
    let square = way[0] * way[0] + way[1] * way[1];
    along < 0.0 && along * along > BEHIND * BEHIND * square
}

/// Whether the player's character can surprise somebody.
fn is_ready() -> bool {
    let info = host::read_frame_info_checked();
    let own = info.and_then(|info| info.own_entity_id());
    let Some(own) = own.and_then(host::read_entity_by_id_checked) else {
        return false;
    };
    if !own.is_alive() || own.flags & entity_flags::STEALTH == 0 {
        return false;
    }
    let mut page = [ViewEntity::default(); 16];
    EntitiesIter::new(&mut page).any(|other| {
        other.is_alive()
            && other.is_hostile()
            && other.flags & UNFIT == 0
            && is_in_reach(&own, &other)
            && is_behind(&own, &other)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    host::set_bus_bool("is_ready", is_ready());
}
