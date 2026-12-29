//! One loaded WASM module, reset to the same image before every call.

use mod_abi::interop::FUEL_CALL;
use mod_abi::wasm::{
    ABI_VERSION, ABI_VERSION_V3, ABI_VERSION_V4, ABI_VERSION_V5, ABI_VERSION_V6, COMBAT_TICK_FUEL,
    EXPORT_ABI_VERSION, EXPORT_COMBAT_TICK, EXPORT_INIT, EXPORT_IO, EXPORT_MEMORY,
    EXPORT_MOVE_TICK, EXPORT_ON_EVENT, EXPORT_ON_MODE_CHANGE, EXPORT_SAVE_UPGRADE,
    EXPORT_SERVICE_CALL, EXPORT_SERVICE_IO, IO_BYTES, SERVICE_IO_BYTES, output_offset,
    put_init_numbers,
};
use mod_abi::{CombatStepCtx, ModeChangeCtx};
use sim_core::cold_cx::ColdCx;
use sim_core::costs::Peak;
use sim_core::hooks::SimV7Host;
use wasmtime::{
    Extern, Global, InstancePre, Memory, Mutability, ResourceLimiter, Store, Trap, TypedFunc, Val,
};

use crate::cold::{ColdCall, ColdGuard};
use crate::fault::ModFault;
use crate::flat::Put;
use crate::host::Host;
use crate::rpc::RpcHub;
use crate::validate::{
    HOOK_EXPORTS, MOST_MEMORY_PAGES, MOST_TABLE_SLOTS, MOST_TABLES, Validated, is_v7_two_arg_hook,
};
use crate::vehicle::{Around, AroundCall, AroundGuard};

/// The fuel of one hook call. Wasmtime 51 spends one unit for each
/// WebAssembly instruction it runs, except `nop`, `drop`, `block`, `loop`,
/// `unreachable`, `return`, `else` and `end`, which cost nothing. The bulk
/// memory instructions `memory.fill` and `memory.copy` also cost one unit
/// per byte they touch. A call therefore stops after at most a million
/// instructions or a million bytes filled or copied. The largest call of
/// the test guests uses 1,974 units. A guest that loops forever stops after
/// about 45 microseconds on an Apple M-series processor. Every peer uses
/// the same limit, so a call that runs out of fuel runs out on every peer.
pub const CALL_FUEL: u64 = 1_000_000;

/// The fuel of `init_post_load`, which runs once when the module is loaded.
pub const INIT_FUEL: u64 = 100_000_000;

/// The parameters and the result of a standard 4-arg hook function.
type HookFunc = TypedFunc<(i32, i32, i32, i32), i32>;

/// The parameters and the result of an ABI v7 2-arg hook function
/// (`kjk_combat_tick(ctx_ptr, dt_ms)`, `kjk_on_mode_change(ctx_ptr, is_active)`).
type V7HookFunc = TypedFunc<(i32, i32), i32>;

/// Active call-scoped `"kjk_sim"` ABI v7 host pointer stored in `Limits` only
/// for the synchronous stack frame of one WASM call.
pub(crate) struct SimV7CallState {
    host: *mut (dyn SimV7Host + 'static),
    pub(crate) mod_index: u32,
    pub(crate) cmds_emitted: usize,
}

// SAFETY: `SimV7CallState` is installed immediately before `func.call(...)` and
// cleared unconditionally by `SimV7Guard::drop` before returning or unwinding,
// so no non-null pointer ever outlives the synchronous call frame.
unsafe impl Send for SimV7CallState {}

impl SimV7CallState {
    /// # Safety
    /// Caller must ensure `self` lives strictly within the lexical scope of the
    /// `SimV7Guard` that installed `host`.
    pub(crate) unsafe fn host_mut(&mut self) -> &mut dyn SimV7Host {
        unsafe { &mut *self.host }
    }
}

struct SimV7Guard<'a>(&'a mut Store<Limits>);

impl<'a> SimV7Guard<'a> {
    unsafe fn enter(
        store: &'a mut Store<Limits>,
        mod_index: u32,
        host: &mut dyn SimV7Host,
    ) -> Self {
        let raw: *mut dyn SimV7Host = host;
        // SAFETY: Erased lifetime is strictly bounded by `SimV7Guard`'s drop.
        let static_ptr: *mut (dyn SimV7Host + 'static) = unsafe { std::mem::transmute(raw) };
        store.data_mut().sim_v7 = Some(SimV7CallState {
            host: static_ptr,
            mod_index,
            cmds_emitted: 0,
        });
        Self(store)
    }
}

impl Drop for SimV7Guard<'_> {
    fn drop(&mut self) {
        self.0.data_mut().sim_v7 = None;
    }
}

/// What a module's store may make: one instance, one memory and
/// `MOST_TABLES` tables. While the module starts, its memory may grow to
/// `MOST_MEMORY_PAGES` pages and a table to `MOST_TABLE_SLOTS` slots. Once
/// `init_post_load` has returned, any growth traps. A hook call can
/// therefore never change the size of the memory or of a table.
pub(crate) struct Limits {
    started: bool,
    pub(crate) sim_v7: Option<SimV7CallState>,
    /// The values and events of the mod, while a call may use them.
    pub(crate) cold: Option<ColdCall>,
    /// The services of the other mods of the world.
    pub(crate) hub: Option<RpcHub>,
    /// What is around the vehicle that `kjk_handling` moves.
    pub(crate) around: Option<AroundCall>,
}

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if self.started {
            return Err(wasmtime::Error::msg(
                "it grew its memory during a hook call, and a mod may grow its memory only in init_post_load",
            ));
        }
        Ok(desired as u64 <= MOST_MEMORY_PAGES * 65_536)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if self.started {
            return Err(wasmtime::Error::msg(
                "it grew a table during a hook call, and a mod may not grow a table",
            ));
        }
        Ok(desired as u64 <= MOST_TABLE_SLOTS)
    }

    fn instances(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        MOST_TABLES as usize
    }

    fn memories(&self) -> usize {
        1
    }
}

/// A running instance of the module and the handles the host resets.
struct Live {
    store: Store<Limits>,
    memory: Memory,
    globals: Vec<Global>,
    /// The 4-argument hook functions, at the index of their names in `HOOK_EXPORTS`.
    hooks: [Option<HookFunc>; HOOK_EXPORTS.len()],
    /// ABI v7 2-argument `kjk_combat_tick(ctx_ptr, dt_ms) -> i32`.
    v7_combat_tick: Option<V7HookFunc>,
    /// ABI v7 2-argument `kjk_on_mode_change(ctx_ptr, is_active) -> i32`.
    v7_mode_change: Option<V7HookFunc>,
    io: usize,
    /// Optional ABI v6 service RPC I/O buffer (`SERVICE_IO_BYTES`, 8,320 B).
    service_io: Option<usize>,
    /// The `kjk_abi_version()` reported by this guest (3..=7).
    abi_version: u32,
}

/// The state of the module right after `init_post_load`: its memory and
/// its exported mutable globals, in the order of the export names.
struct Image {
    memory: Vec<u8>,
    globals: Vec<Val>,
}

/// A WASM mod's module, loaded and ready to call.
///
/// The guest keeps no state between calls. Before each call the host puts
/// back the image it saved after `init_post_load`: the whole memory and
/// every exported mutable global. The tables need no reset, because
/// `validate` refuses every instruction that changes a table. The memory
/// and the tables cannot grow during a call (`Limits`).
pub struct Guest {
    mod_id: String,
    live: Live,
    image: Image,
    dirty: bool,
    fuel_used: u64,
    calls: u64,
    /// The function of the last call, and the fuel that it could use.
    last: Option<(&'static str, u64)>,
}

/// A WASM mod's module, compiled and linked to the host's imports, and the
/// init numbers its guests start with. Each guest it starts (`guest`) has
/// a memory and a fault state of its own, so two worlds that run the same
/// mod never share a guest. Starting a guest compiles nothing.
#[derive(Clone)]
pub struct Compiled {
    mod_id: String,
    pre: InstancePre<Limits>,
    hook_names: Vec<&'static str>,
    uses_sim_v7_imports: bool,
    numbers: Vec<f64>,
}

impl Compiled {
    /// `validated` compiled with `host`'s engine (through the cache) and
    /// linked, with the init numbers `numbers`. Numbers past
    /// `mod_abi::wasm::MOST_INIT_NUMBERS` are left out.
    pub fn new(host: &Host, validated: &Validated, numbers: &[f64]) -> Result<Compiled, ModFault> {
        let module = host.compile(validated)?;
        let pre = host
            .linker
            .instantiate_pre(&module)
            .map_err(|error| ModFault::invalid(&validated.mod_id, error))?;
        Ok(Compiled {
            mod_id: validated.mod_id.clone(),
            pre,
            hook_names: validated.hooks.clone(),
            uses_sim_v7_imports: validated.uses_sim_v7_imports,
            numbers: numbers.to_vec(),
        })
    }

    /// The ID of the mod the module belongs to.
    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    /// A new guest of the module: instantiated, with the init numbers
    /// written and `init_post_load` run once with `INIT_FUEL`, and its image
    /// saved.
    pub fn guest(&self) -> Result<Guest, ModFault> {
        let (live, image) = start(
            &self.mod_id,
            &self.pre,
            &self.hook_names,
            self.uses_sim_v7_imports,
            &self.numbers,
        )?;
        Ok(Guest {
            mod_id: self.mod_id.clone(),
            live,
            image,
            dirty: false,
            fuel_used: 0,
            calls: 0,
            last: None,
        })
    }
}

impl Guest {
    /// Loads `validated` with `host`'s engine and no init numbers
    /// (`load_with`).
    pub fn load(host: &Host, validated: &Validated) -> Result<Guest, ModFault> {
        Guest::load_with(host, validated, &[])
    }

    /// Loads `validated` with `host`'s engine and the init numbers
    /// `numbers`: compiles it (`Compiled::new`) and starts one guest
    /// (`Compiled::guest`).
    pub fn load_with(
        host: &Host,
        validated: &Validated,
        numbers: &[f64],
    ) -> Result<Guest, ModFault> {
        Compiled::new(host, validated, numbers)?.guest()
    }

    /// The ID of the mod the module belongs to.
    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    /// Whether the module exports the hook function `export`.
    pub fn has_hook(&self, export: &str) -> bool {
        match export {
            EXPORT_COMBAT_TICK => self.live.v7_combat_tick.is_some(),
            EXPORT_ON_MODE_CHANGE => self.live.v7_mode_change.is_some(),
            _ => hook_index(export).is_some_and(|at| self.live.hooks[at].is_some()),
        }
    }

    /// The bytes of the saved image's memory.
    pub fn image_bytes(&self) -> usize {
        self.image.memory.len()
    }

    /// The fuel the last call used. A call that ran out used `CALL_FUEL`.
    pub fn fuel_used(&self) -> u64 {
        self.fuel_used
    }

    /// The function of the last call with what it used and what it could use.
    pub fn last_call(&self) -> Option<(&'static str, Peak)> {
        let used = self.fuel_used;
        (self.last).map(|(function, limit)| (function, Peak { used, limit }))
    }

    /// How many functions of the guest have been called.
    pub fn calls(&self) -> u64 {
        self.calls
    }

    /// Lets the guest ask the services of `hub`.
    pub fn set_hub(&mut self, hub: RpcHub) {
        self.live.store.data_mut().hub = Some(hub);
    }

    /// Calls `kjk_on_event` or `kjk_on_save_upgrade`, the hook at `hook` in `HOOK_EXPORTS`,
    /// with `fuel` and the values and events of the mod in `cx`. Such a hook has no output.
    pub(crate) fn call_cold(
        &mut self,
        hook: usize,
        cold: (u32, &mut ColdCx<'_>),
        fuel: u64,
        in_len: usize,
        write: impl FnOnce(&mut [u8]),
    ) -> Result<(), ModFault> {
        self.call_cold_with(hook, cold, fuel, (in_len, 0), write, |status, _| {
            (status == 0).then_some(())
        })
    }

    /// The same for a hook with an output of `out_len` bytes. `read` gets the status and the
    /// output, and gives `None` when the status is an error.
    pub(crate) fn call_cold_with<R>(
        &mut self,
        hook: usize,
        (mod_index, cx): (u32, &mut ColdCx<'_>),
        fuel: u64,
        (in_len, out_len): (usize, usize),
        write: impl FnOnce(&mut [u8]),
        read: impl FnOnce(i32, &[u8]) -> Option<R>,
    ) -> Result<R, ModFault> {
        let out_at = output_offset(in_len);
        if out_at + out_len > IO_BYTES {
            return Err(ModFault::bad_output(
                &self.mod_id,
                format!(
                    "the call's values take {} bytes, more than the {IO_BYTES} of the I/O buffer",
                    out_at + out_len
                ),
            ));
        }
        let Some(func) = self.live.hooks[hook].clone() else {
            return Err(self.missing(HOOK_EXPORTS[hook]));
        };
        self.reset()?;
        self.dirty = true;
        self.calls += 1;
        let live = &mut self.live;
        let io = live.io;
        let buffer = &mut live.memory.data_mut(&mut live.store)[io..io + out_at + out_len];
        buffer.fill(0);
        write(&mut buffer[..in_len]);
        let mod_id = &self.mod_id;
        live.store
            .set_fuel(fuel)
            .map_err(|error| ModFault::invalid(mod_id, error))?;
        let called = {
            // SAFETY: the guard is dropped at the end of this block, before `cx` is used again.
            let guard = unsafe { ColdGuard::enter(&mut live.store, mod_index, cx) };
            let out = (io + out_at) as i32;
            func.call(
                &mut *guard.0,
                (io as i32, in_len as i32, out, out_len as i32),
            )
        };
        self.fuel_used = fuel - live.store.get_fuel().unwrap_or(0);
        self.last = Some((HOOK_EXPORTS[hook], fuel));
        cx.use_fuel(self.fuel_used.saturating_add(FUEL_CALL));
        let status = called.map_err(|error| trap(mod_id, error))?;
        let output = &live.memory.data(&live.store)[io + out_at..io + out_at + out_len];
        read(status, output).ok_or_else(|| {
            let why = format!("`{}` returned {status}", HOOK_EXPORTS[hook]);
            ModFault::bad_output(mod_id, why)
        })
    }

    /// The `kjk_abi_version()` reported by this guest (`3`, `4`, `5`, or `6`).
    pub fn abi_version(&self) -> u32 {
        self.live.abi_version
    }

    /// Size of the guest's post-init linear memory image in bytes (enforced
    /// against `MAX_PROVIDER_IMAGE_BYTES` = 128 KiB for RPC providers).
    pub fn image_memory_len(&self) -> usize {
        self.image.memory.len()
    }

    /// Executes `kjk_service_call` with an explicit fuel budget inside the
    /// dedicated `service_io_buffer()` (8,320 B), returning `(raw_resp_bytes,
    /// fuel_consumed)`.
    pub fn call_service_with_fuel(
        &mut self,
        ctx_bytes: &[u8; 64],
        req_payload: &[u8],
        fuel_budget: u64,
    ) -> Result<([u8; 64], Vec<u8>, u64), ModFault> {
        self.call_service(ctx_bytes, req_payload, fuel_budget, None)
    }

    /// `call_service_with_fuel` for a service that can read the values of its mod in `cold`.
    pub(crate) fn call_service(
        &mut self,
        ctx_bytes: &[u8; 64],
        req_payload: &[u8],
        fuel_budget: u64,
        cold: Option<(u32, &mut ColdCx<'_>)>,
    ) -> Result<([u8; 64], Vec<u8>, u64), ModFault> {
        let Some(sio) = self.live.service_io else {
            return Err(self.missing(EXPORT_SERVICE_IO));
        };
        let Some(func) = self.live.hooks[crate::validate::hook::SERVICE_CALL].clone() else {
            return Err(self.missing(EXPORT_SERVICE_CALL));
        };
        if req_payload.len() > mod_abi::wasm::MAX_SERVICE_PAYLOAD_BYTES {
            return Err(ModFault::bad_output(
                &self.mod_id,
                "service request exceeds MAX_SERVICE_PAYLOAD_BYTES",
            ));
        }
        self.reset()?;
        self.dirty = true;
        let in_len = 64 + req_payload.len();
        let out_off = 64 + mod_abi::wasm::MAX_SERVICE_PAYLOAD_BYTES;
        let out_cap = 64 + mod_abi::wasm::MAX_SERVICE_PAYLOAD_BYTES;
        {
            let mem = self.live.memory.data_mut(&mut self.live.store);
            mem[sio..sio + SERVICE_IO_BYTES].fill(0);
            mem[sio..sio + 64].copy_from_slice(ctx_bytes);
            mem[sio + 64..sio + 64 + req_payload.len()].copy_from_slice(req_payload);
        }
        self.live
            .store
            .set_fuel(fuel_budget)
            .map_err(|error| ModFault::invalid(&self.mod_id, error))?;
        self.calls += 1;
        let arguments = (
            sio as i32,
            in_len as i32,
            (sio + out_off) as i32,
            out_cap as i32,
        );
        let called = match cold {
            Some((mod_index, cx)) => {
                // SAFETY: the guard is dropped at the end of this block, before `cx` is used
                // again.
                let guard = unsafe { ColdGuard::enter(&mut self.live.store, mod_index, cx) };
                func.call(&mut *guard.0, arguments)
            }
            None => func.call(&mut self.live.store, arguments),
        };
        let remaining = self.live.store.get_fuel().unwrap_or(0);
        let consumed = fuel_budget.saturating_sub(remaining);
        self.fuel_used = consumed;
        self.last = Some((EXPORT_SERVICE_CALL, fuel_budget));
        let rc = called.map_err(|error| trap(&self.mod_id, error))?;
        if rc != 0 {
            return Err(ModFault::bad_output(
                &self.mod_id,
                format!("`{EXPORT_SERVICE_CALL}` returned {rc}"),
            ));
        }
        let mem = self.live.memory.data(&self.live.store);
        let mut resp_hdr = [0u8; 64];
        resp_hdr.copy_from_slice(&mem[sio + out_off..sio + out_off + 64]);
        let resp_len =
            u32::from_le_bytes([resp_hdr[4], resp_hdr[5], resp_hdr[6], resp_hdr[7]]) as usize;
        if resp_len > mod_abi::wasm::MAX_SERVICE_PAYLOAD_BYTES {
            return Err(ModFault::bad_output(
                &self.mod_id,
                format!("service response length {resp_len} exceeds 4096"),
            ));
        }
        let payload = mem[sio + out_off + 64..sio + out_off + 64 + resp_len].to_vec();
        Ok((resp_hdr, payload, consumed))
    }

    /// Calls the hook function `export`. The host restores the image,
    /// writes `input` at the start of the I/O buffer and `output` at
    /// `output_offset(input.len())` after it, sets the fuel to `CALL_FUEL`
    /// units, and runs the function. When the function returns 0, `output`
    /// becomes the bytes the guest left there and the result is its
    /// length. On a fault `output` is left as it was.
    pub fn call(
        &mut self,
        export: &str,
        input: &[u8],
        output: &mut [u8],
    ) -> Result<usize, ModFault> {
        let Some(hook) = hook_index(export) else {
            return Err(self.missing(export));
        };
        let written = self.call_at(
            hook,
            input.len(),
            output.len(),
            |guest_input, guest_output| {
                guest_input.copy_from_slice(input);
                guest_output.copy_from_slice(output);
            },
            |guest_output| Ok(guest_output.to_vec()),
        )?;
        output.copy_from_slice(&written);
        Ok(output.len())
    }

    /// Calls the hook at `hook` in `HOOK_EXPORTS` with an input of `in_len`
    /// bytes and an output of `out_len` bytes. The host restores the image
    /// and sets those bytes of the I/O buffer to 0. `write` then writes the
    /// input and the output straight into the guest's memory. After the
    /// function returns 0, `read` reads the output from the guest's memory.
    pub(crate) fn call_at<R>(
        &mut self,
        hook: usize,
        in_len: usize,
        out_len: usize,
        write: impl FnOnce(&mut [u8], &mut [u8]),
        read: impl FnOnce(&[u8]) -> Result<R, String>,
    ) -> Result<R, ModFault> {
        self.call_around(hook, (CALL_FUEL, None), in_len, out_len, write, read)
    }

    /// The same with another limit of fuel, and with what is around the vehicle of the call.
    pub(crate) fn call_around<R>(
        &mut self,
        hook: usize,
        (fuel, around): (u64, Option<&dyn Around>),
        in_len: usize,
        out_len: usize,
        write: impl FnOnce(&mut [u8], &mut [u8]),
        read: impl FnOnce(&[u8]) -> Result<R, String>,
    ) -> Result<R, ModFault> {
        let out_at = output_offset(in_len);
        if out_at + out_len > IO_BYTES {
            return Err(ModFault::bad_output(
                &self.mod_id,
                format!(
                    "the call's values take {} bytes, more than the {IO_BYTES} of the I/O buffer",
                    out_at + out_len
                ),
            ));
        }
        let Some(func) = self.live.hooks[hook].clone() else {
            return Err(self.missing(HOOK_EXPORTS[hook]));
        };
        self.reset()?;
        self.dirty = true;
        self.calls += 1;
        let live = &mut self.live;
        let io = live.io;
        let buffer = &mut live.memory.data_mut(&mut live.store)[io..io + out_at + out_len];
        buffer.fill(0);
        let (input, output) = buffer.split_at_mut(out_at);
        write(&mut input[..in_len], output);
        let mod_id = &self.mod_id;
        live.store
            .set_fuel(fuel)
            .map_err(|error| ModFault::invalid(mod_id, error))?;
        let address = |offset: usize| offset as i32;
        let called = {
            // SAFETY: the guard is dropped at the end of this block, and `around` lives longer.
            let guard = unsafe { AroundGuard::enter(&mut live.store, around) };
            func.call(
                &mut *guard.0,
                (
                    address(io),
                    address(in_len),
                    address(io + out_at),
                    address(out_len),
                ),
            )
        };
        self.fuel_used = fuel - live.store.get_fuel().unwrap_or(0);
        self.last = Some((HOOK_EXPORTS[hook], fuel));
        let status = called.map_err(|error| trap(mod_id, error))?;
        if status != 0 {
            return Err(ModFault::bad_output(
                mod_id,
                format!("`{}` returned {status}", HOOK_EXPORTS[hook]),
            ));
        }
        let at = io + out_at;
        read(&live.memory.data(&live.store)[at..at + out_len])
            .map_err(|why| ModFault::bad_output(mod_id, why))
    }

    /// Calls a 4-arg hook (`kjk_on_action`) with the ABI v7 `"kjk_sim"` host
    /// bound for the duration of the call.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_at_v7<R>(
        &mut self,
        hook: usize,
        mod_index: u32,
        host: &mut dyn SimV7Host,
        in_len: usize,
        out_len: usize,
        write: impl FnOnce(&mut [u8], &mut [u8]),
        read: impl FnOnce(&[u8]) -> Result<R, String>,
    ) -> Result<R, ModFault> {
        let out_at = output_offset(in_len);
        if out_at + out_len > IO_BYTES {
            return Err(ModFault::bad_output(
                &self.mod_id,
                format!(
                    "the call's values take {} bytes, more than the {IO_BYTES} of the I/O buffer",
                    out_at + out_len
                ),
            ));
        }
        let Some(func) = self.live.hooks[hook].clone() else {
            return Err(self.missing(HOOK_EXPORTS[hook]));
        };
        self.reset()?;
        self.dirty = true;
        self.calls += 1;
        let live = &mut self.live;
        let io = live.io;
        let buffer = &mut live.memory.data_mut(&mut live.store)[io..io + out_at + out_len];
        buffer.fill(0);
        let (input, output) = buffer.split_at_mut(out_at);
        write(&mut input[..in_len], output);
        let mod_id = &self.mod_id;
        live.store
            .set_fuel(CALL_FUEL)
            .map_err(|error| ModFault::invalid(mod_id, error))?;
        let address = |offset: usize| offset as i32;
        let called = {
            // SAFETY: `guard` drops immediately at the end of this block.
            let guard = unsafe { SimV7Guard::enter(&mut live.store, mod_index, host) };
            func.call(
                &mut *guard.0,
                (
                    address(io),
                    address(in_len),
                    address(io + out_at),
                    address(out_len),
                ),
            )
        };
        self.fuel_used = CALL_FUEL - live.store.get_fuel().unwrap_or(0);
        self.last = Some((HOOK_EXPORTS[hook], CALL_FUEL));
        let at = io + out_at;
        let called = called.map_err(|error| trap(mod_id, error));
        let done = called.and_then(|status| match status {
            0 => read(&live.memory.data(&live.store)[at..at + out_len])
                .map_err(|why| ModFault::bad_output(mod_id, why)),
            status => Err(ModFault::bad_output(
                mod_id,
                format!("`{}` returned {status}", HOOK_EXPORTS[hook]),
            )),
        });
        // A wrong output undoes what the call changed, as every other fault does.
        host.end_cold(mod_index, done.is_ok());
        done
    }

    /// Calls `kjk_combat_tick(ctx_ptr, dt_ms)` under `COMBAT_TICK_FUEL` (4,000,000).
    pub fn call_combat_tick(
        &mut self,
        mod_index: u32,
        ctx: &CombatStepCtx,
        host: &mut dyn SimV7Host,
    ) -> Result<(), ModFault> {
        let Some(func) = self.live.v7_combat_tick.clone() else {
            return Err(self.missing(EXPORT_COMBAT_TICK));
        };
        self.reset()?;
        self.dirty = true;
        self.calls += 1;
        let live = &mut self.live;
        let io = live.io;
        let ctx_size = ctx.size();
        {
            let buf = &mut live.memory.data_mut(&mut live.store)[io..io + ctx_size];
            buf.fill(0);
            ctx.put(buf);
        }
        let mod_id = &self.mod_id;
        live.store
            .set_fuel(COMBAT_TICK_FUEL)
            .map_err(|error| ModFault::invalid(mod_id, error))?;
        let called = {
            // SAFETY: `guard` clears `sim_v7` on drop before returning or unwinding.
            let guard = unsafe { SimV7Guard::enter(&mut live.store, mod_index, host) };
            func.call(&mut *guard.0, (io as i32, ctx.dt_ms as i32))
        };
        host.end_cold(mod_index, matches!(called, Ok(0)));
        self.fuel_used = COMBAT_TICK_FUEL - live.store.get_fuel().unwrap_or(0);
        self.last = Some((EXPORT_COMBAT_TICK, COMBAT_TICK_FUEL));
        let status = called.map_err(|error| trap(mod_id, error))?;
        if status != 0 {
            return Err(ModFault::bad_output(
                mod_id,
                format!("`{EXPORT_COMBAT_TICK}` returned {status}"),
            ));
        }
        Ok(())
    }

    /// Calls `kjk_on_mode_change(ctx_ptr, is_active)` under `CALL_FUEL`.
    pub fn call_mode_change(
        &mut self,
        mod_index: u32,
        ctx: &ModeChangeCtx,
        is_active: bool,
        host: &mut dyn SimV7Host,
    ) -> Result<(), ModFault> {
        let Some(func) = self.live.v7_mode_change.clone() else {
            return Err(self.missing(EXPORT_ON_MODE_CHANGE));
        };
        self.reset()?;
        self.dirty = true;
        self.calls += 1;
        let live = &mut self.live;
        let io = live.io;
        let ctx_size = ctx.size();
        {
            let buf = &mut live.memory.data_mut(&mut live.store)[io..io + ctx_size];
            buf.fill(0);
            ctx.put(buf);
        }
        let mod_id = &self.mod_id;
        live.store
            .set_fuel(CALL_FUEL)
            .map_err(|error| ModFault::invalid(mod_id, error))?;
        let called = {
            // SAFETY: `guard` clears `sim_v7` on drop before returning or unwinding.
            let guard = unsafe { SimV7Guard::enter(&mut live.store, mod_index, host) };
            func.call(&mut *guard.0, (io as i32, i32::from(is_active)))
        };
        host.end_cold(mod_index, matches!(called, Ok(0)));
        self.fuel_used = CALL_FUEL - live.store.get_fuel().unwrap_or(0);
        self.last = Some((EXPORT_ON_MODE_CHANGE, CALL_FUEL));
        let status = called.map_err(|error| trap(mod_id, error))?;
        if status != 0 {
            return Err(ModFault::bad_output(
                mod_id,
                format!("`{EXPORT_ON_MODE_CHANGE}` returned {status}"),
            ));
        }
        Ok(())
    }

    /// The fault for a call of a hook function the module does not export.
    fn missing(&self, export: &str) -> ModFault {
        ModFault::invalid(
            &self.mod_id,
            format!("it does not export the hook function `{export}`"),
        )
    }

    /// Puts back the saved image after a call.
    fn reset(&mut self) -> Result<(), ModFault> {
        if !self.dirty {
            return Ok(());
        }
        let live = &mut self.live;
        live.memory
            .data_mut(&mut live.store)
            .copy_from_slice(&self.image.memory);
        for (global, value) in live.globals.iter().zip(&self.image.globals) {
            global
                .set(&mut live.store, *value)
                .map_err(|error| ModFault::invalid(&self.mod_id, error))?;
        }
        self.dirty = false;
        Ok(())
    }
}

/// The index of the hook function `export` in `HOOK_EXPORTS`.
pub(crate) fn hook_index(export: &str) -> Option<usize> {
    HOOK_EXPORTS.iter().position(|name| *name == export)
}

/// A new instance of the module, with `numbers` written as the init
/// numbers and `init_post_load` run, and its image. The order is
/// `io_buffer`, the numbers, `init_post_load`, and then growth is refused.
fn start(
    mod_id: &str,
    pre: &InstancePre<Limits>,
    hook_names: &[&'static str],
    uses_sim_v7_imports: bool,
    numbers: &[f64],
) -> Result<(Live, Image), ModFault> {
    let invalid = |why: String| ModFault::invalid(mod_id, why);
    let mut store = Store::new(
        pre.module().engine(),
        Limits {
            started: false,
            sim_v7: None,
            cold: None,
            hub: None,
            around: None,
        },
    );
    store.limiter(|limits| limits);
    store
        .set_fuel(INIT_FUEL)
        .map_err(|error| invalid(error.to_string()))?;
    let instance = pre
        .instantiate(&mut store)
        .map_err(|error| trap(mod_id, error))?;
    let abi_version = instance
        .get_typed_func::<(), i32>(&mut store, EXPORT_ABI_VERSION)
        .and_then(|func| func.call(&mut store, ()))
        .map_err(|error| trap(mod_id, error))? as u32;
    if !matches!(
        abi_version,
        ABI_VERSION_V3 | ABI_VERSION_V4 | ABI_VERSION_V5 | ABI_VERSION_V6 | ABI_VERSION
    ) {
        return Err(invalid(format!(
            "`{EXPORT_ABI_VERSION}` returned {abi_version}, expected {ABI_VERSION_V3}..={ABI_VERSION} (rebuild this mod with the current kjk)"
        )));
    }
    if abi_version < ABI_VERSION_V5 && hook_names.contains(&EXPORT_MOVE_TICK) {
        return Err(invalid(format!(
            "`{EXPORT_MOVE_TICK}` requires ABI version {ABI_VERSION_V5}+, but `{EXPORT_ABI_VERSION}` returned {abi_version}"
        )));
    }
    if abi_version < ABI_VERSION_V6
        && (hook_names.contains(&EXPORT_SAVE_UPGRADE)
            || hook_names.contains(&EXPORT_SERVICE_CALL)
            || hook_names.contains(&EXPORT_ON_EVENT))
    {
        return Err(invalid(format!(
            "ABI v6 hooks require ABI version {ABI_VERSION_V6}+, but `{EXPORT_ABI_VERSION}` returned {abi_version}"
        )));
    }
    if abi_version < ABI_VERSION
        && (uses_sim_v7_imports
            || hook_names.contains(&EXPORT_COMBAT_TICK)
            || hook_names.contains(&EXPORT_ON_MODE_CHANGE))
    {
        return Err(invalid(format!(
            "ABI v7 hooks and `kjk_sim` imports require ABI version {ABI_VERSION}, but `{EXPORT_ABI_VERSION}` returned {abi_version}"
        )));
    }
    let io = instance
        .get_typed_func::<(), i32>(&mut store, EXPORT_IO)
        .and_then(|io_buffer| io_buffer.call(&mut store, ()))
        .map_err(|error| trap(mod_id, error))? as u32 as usize;
    let memory = instance
        .get_memory(&mut store, EXPORT_MEMORY)
        .ok_or_else(|| invalid(format!("it does not export `{EXPORT_MEMORY}`")))?;
    if !io.is_multiple_of(8) || io + IO_BYTES > memory.data_size(&store) {
        return Err(invalid(format!(
            "`{EXPORT_IO}` returned {io}, which is not a multiple of 8 with {IO_BYTES} bytes of memory after it"
        )));
    }
    put_init_numbers(&mut memory.data_mut(&mut store)[io..io + IO_BYTES], numbers);
    let init = instance
        .get_typed_func::<(), ()>(&mut store, EXPORT_INIT)
        .map_err(|error| invalid(error.to_string()))?;
    init.call(&mut store, ())
        .map_err(|error| trap(mod_id, error))?;
    let service_io = if let Ok(sio_fn) =
        instance.get_typed_func::<(), i32>(&mut store, EXPORT_SERVICE_IO)
    {
        let addr = sio_fn
            .call(&mut store, ())
            .map_err(|error| trap(mod_id, error))? as u32 as usize;
        if !addr.is_multiple_of(8) || addr + SERVICE_IO_BYTES > memory.data_size(&store) {
            return Err(invalid(format!(
                "`{EXPORT_SERVICE_IO}` returned {addr}, which is not 8-byte aligned with {SERVICE_IO_BYTES} bytes of memory after it"
            )));
        }
        Some(addr)
    } else {
        None
    };
    store.data_mut().started = true;
    let mut hooks = [const { None }; HOOK_EXPORTS.len()];
    let mut v7_combat_tick = None;
    let mut v7_mode_change = None;
    for name in hook_names {
        if is_v7_two_arg_hook(name) {
            let func: V7HookFunc = instance
                .get_typed_func(&mut store, name)
                .map_err(|error| invalid(error.to_string()))?;
            match *name {
                EXPORT_COMBAT_TICK => v7_combat_tick = Some(func),
                EXPORT_ON_MODE_CHANGE => v7_mode_change = Some(func),
                _ => {}
            }
        } else {
            let func: HookFunc = instance
                .get_typed_func(&mut store, name)
                .map_err(|error| invalid(error.to_string()))?;
            if let Some(at) = hook_index(name) {
                hooks[at] = Some(func);
            }
        }
    }

    let mut exports: Vec<(String, Extern)> = instance
        .exports(&mut store)
        .map(|export| (export.name().to_string(), export.into_extern()))
        .collect();
    exports.sort_by(|a, b| a.0.cmp(&b.0));
    let mut globals = Vec::new();
    let mut image = Image {
        memory: memory.data(&store).to_vec(),
        globals: Vec::new(),
    };
    for (_, export) in exports {
        if let Extern::Global(global) = export
            && global.ty(&store).mutability() == Mutability::Var
        {
            image.globals.push(global.get(&mut store));
            globals.push(global);
        }
    }
    Ok((
        Live {
            store,
            memory,
            globals,
            hooks,
            v7_combat_tick,
            v7_mode_change,
            io,
            service_io,
            abi_version,
        },
        image,
    ))
}

/// The fault for an error of a call: `FuelExhausted` when the fuel ran out,
/// `Trap` otherwise. A trap's reason is the error's root cause, for example
/// the refusal of `Limits`, without Wasmtime's backtrace.
fn trap(mod_id: &str, error: wasmtime::Error) -> ModFault {
    match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => ModFault::FuelExhausted {
            mod_id: mod_id.to_string(),
        },
        _ => ModFault::Trap {
            mod_id: mod_id.to_string(),
            why: error.root_cause().to_string(),
        },
    }
}
