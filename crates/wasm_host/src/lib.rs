//! The host for WASM mods (`docs/WASM.md`).
//!
//! A WASM mod is a module built for `wasm32-unknown-unknown` that offers
//! one or more of the five hooks of `sim_core::hooks`. The host runs it in
//! Wasmtime with these steps:
//! - `validate` checks the module's bytes and refuses a module that could
//!   keep state the host cannot reset, change a table, import anything but
//!   the trig functions, the queries of `kjk_sim` and the functions of a
//!   capability (`cold`, `campaign`), or use threads.
//! - `Compiled::new` compiles the module (through the compiled-module
//!   cache in `crates/store`) and links its imports. `Compiled::guest`
//!   starts a guest from it: it writes the init numbers, runs
//!   `init_post_load` once, and saves the image of its memory and its
//!   mutable globals. `Guest::load` does both for one guest.
//! - `Guest::call` restores that image, writes the inputs, runs one export
//!   with `CALL_FUEL` units of fuel, and reads the output back. The memory
//!   and the tables cannot grow during a call.
//! - The adapters (`WasmDamageHook`, `WasmStatusEffect`, `WasmPowerEffect`,
//!   `WasmAiTactic`, `WasmSaberMove`) implement the hook traits with one
//!   guest call each, so a guest goes into a `HookList` as a native hook
//!   does. The status hook makes one guest call per step for every
//!   `MOST_STATUS_ENTRIES` (85) entries.
//!
//! The crate does not depend on `sim`, and `sim` does not depend on it. The
//! game reaches it only through its cargo feature `wasm-mods`.

mod adapters;
mod campaign;
mod cold;
mod factions;
mod fault;
mod flat;
mod guest;
mod host;
mod interact;
mod pilots;
mod providers;
pub mod rpc;
mod screens;
mod sim_v7;
mod space;
mod validate;
mod vehicle;
pub mod view;

pub use adapters::{
    GuestHandle, WasmAiTactic, WasmCombatTick, WasmComponentTick, WasmDamageHook, WasmEvents,
    WasmModAction, WasmModeChange, WasmMotionHook, WasmPowerEffect, WasmPrices, WasmSaberMove,
    WasmSaveUpgrade, WasmStatusEffect, WasmSystem,
};
pub use fault::ModFault;
pub use guest::{CALL_FUEL, Compiled, Guest, INIT_FUEL};
pub use host::{CACHE_KIND, Host, WASM_STACK_BYTES, WASMTIME_VERSION};
pub use interact::WasmActors;
pub use mod_abi::wasm::COMBAT_TICK_FUEL;
pub use pilots::WasmPlans;
pub use providers::MOST_ROWS_OF_TRADER;
pub use rpc::{RpcCallOutcome, RpcHub, RpcProvider, RpcRequest, WasmServiceProvider};
pub use validate::{
    FEATURES, MOST_EXPORTED_MUTABLE_GLOBALS, MOST_FUNCTIONS, MOST_MEMORY_PAGES, MOST_TABLE_SLOTS,
    MOST_TABLES, Validated, validate,
};
pub use vehicle::{Around, GuestPool, WasmCraftDamage, WasmParts};
pub use view::screens::{TableWrite, ViewCell, ViewScreenCommand, ViewScreens};
pub use view::vehicles::VehicleView;
pub use view::{
    CompiledView, LosChecker, ScreenProjector, ValidatedView, ViewAudioLoop, ViewAudioTrigger,
    ViewBusValue, ViewCameraOutput, ViewCursorRequest, ViewFrameInput, ViewFrameOutput, ViewGuest,
    ViewGuestConfig, ViewLookSteer, ViewModActionCall, ViewStepResult, ViewVfxCommand,
    ViewWorldMarker, WorldPicker, validate_view,
};
