//! The host for WASM mods (`docs/WASM.md`).
//!
//! A WASM mod is a module built for `wasm32-unknown-unknown` that offers
//! one or more of the five hooks of `sim_core::hooks`. The host runs it in
//! Wasmtime with these steps:
//! - `validate` checks the module's bytes and refuses a module that could
//!   keep state the host cannot reset, import anything but the trig
//!   functions, or use threads.
//! - `Guest::load` compiles the module (through the compiled-module cache
//!   in `crates/store`), runs `init_post_load` once, and saves the image of
//!   its memory, its mutable globals and its tables.
//! - `Guest::call` restores that image, writes the inputs, runs one export
//!   with `CALL_FUEL` units of fuel, and reads the output back.
//! - The adapters (`WasmDamageHook`, `WasmStatusEffect`, `WasmPowerEffect`,
//!   `WasmAiTactic`, `WasmSaberMove`) implement the hook traits with one
//!   guest call each, so a guest goes into a `HookList` as a native hook
//!   does.
//!
//! The crate does not depend on `sim`, and `sim` does not depend on it. The
//! game reaches it only through its cargo feature `wasm-mods`.

mod adapters;
mod fault;
mod flat;
mod guest;
mod host;
mod validate;

pub use adapters::{
    GuestHandle, STEP_ALLOWANCE, WasmAiTactic, WasmDamageHook, WasmPowerEffect, WasmSaberMove,
    WasmStatusEffect,
};
pub use fault::ModFault;
pub use guest::{CALL_FUEL, Guest, INIT_FUEL};
pub use host::{CACHE_KIND, Host, WASMTIME_VERSION};
pub use validate::{FEATURES, MOST_MEMORY_PAGES, Validated, validate};
