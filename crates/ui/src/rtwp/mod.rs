//! Classic KOTOR combat HUD values and icons, written to [`crate::bus::UiDataBus`]
//! from plain frame inputs without depending on Bevy or any combat rules crate.

pub mod hud_vm;
pub mod icons;

pub use hud_vm::{HudInput, MOVE_CANCELLED_MS, QueuedSlot, banner_text, publish};
