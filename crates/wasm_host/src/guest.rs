//! One loaded WASM module, reset to the same image before every call.

use mod_abi::wasm::{
    EXPORT_INIT, EXPORT_IO, EXPORT_MEMORY, IO_BYTES, output_offset, put_init_numbers,
};
use wasmtime::{
    Extern, Global, InstancePre, Memory, Mutability, Ref, Store, Table, Trap, TypedFunc, Val,
};

use crate::fault::ModFault;
use crate::host::Host;
use crate::validate::Validated;

/// The fuel of one hook call. Wasmtime 51 spends one unit for each
/// WebAssembly instruction it runs, except `nop`, `drop`, `block`, `loop`,
/// `unreachable`, `return`, `else` and `end`, which cost nothing. A call
/// therefore stops after about a million instructions. The largest call of the test guests uses 1,287
/// units. A guest that loops forever stops after about 45 microseconds on
/// an Apple M-series processor. Every peer uses the same limit, so a call
/// that runs out of fuel runs out on every peer.
pub const CALL_FUEL: u64 = 1_000_000;

/// The fuel of `init_post_load`, which runs once when the module is loaded.
pub const INIT_FUEL: u64 = 100_000_000;

/// The parameters and the result of a hook function.
type HookFunc = TypedFunc<(i32, i32, i32, i32), i32>;

/// A running instance of the module and the handles the host resets.
struct Live {
    store: Store<()>,
    memory: Memory,
    globals: Vec<Global>,
    tables: Vec<Table>,
    hooks: Vec<(&'static str, HookFunc)>,
    io: usize,
}

/// The state of the module right after `init_post_load`: its memory, its
/// exported mutable globals and its exported tables, in the order of the
/// export names.
struct Image {
    memory: Vec<u8>,
    globals: Vec<Val>,
    tables: Vec<Vec<Ref>>,
}

/// A WASM mod's module, loaded and ready to call.
///
/// The guest keeps no state between calls. Before each call the host puts
/// back the image it saved after `init_post_load`: the whole memory, every
/// exported mutable global and every slot of every exported table. When a
/// call grew the memory or a table, the host makes a new instance and runs
/// `init_post_load` again instead, which makes the same image.
pub struct Guest {
    mod_id: String,
    pre: InstancePre<()>,
    hook_names: Vec<&'static str>,
    numbers: Vec<f64>,
    live: Live,
    image: Image,
    dirty: bool,
    fuel_used: u64,
}

impl Guest {
    /// Loads `validated` with `host`'s engine and no init numbers
    /// (`load_with`).
    pub fn load(host: &Host, validated: &Validated) -> Result<Guest, ModFault> {
        Guest::load_with(host, validated, &[])
    }

    /// Loads `validated` with `host`'s engine: compiles it (through the
    /// cache), instantiates it, asks `io_buffer` for the I/O buffer, writes
    /// `numbers` there as the init numbers (`mod_abi::wasm::put_init_numbers`),
    /// runs `init_post_load` once with `INIT_FUEL`, and saves the image.
    /// Numbers past `mod_abi::wasm::MOST_INIT_NUMBERS` are left out.
    pub fn load_with(
        host: &Host,
        validated: &Validated,
        numbers: &[f64],
    ) -> Result<Guest, ModFault> {
        let module = host.compile(validated)?;
        let pre = host
            .linker
            .instantiate_pre(&module)
            .map_err(|error| ModFault::invalid(&validated.mod_id, error))?;
        let (live, image) = start(&validated.mod_id, &pre, &validated.hooks, numbers)?;
        Ok(Guest {
            mod_id: validated.mod_id.clone(),
            pre,
            hook_names: validated.hooks.clone(),
            numbers: numbers.to_vec(),
            live,
            image,
            dirty: false,
            fuel_used: 0,
        })
    }

    /// The ID of the mod the module belongs to.
    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    /// Whether the module exports the hook function `export`.
    pub fn has_hook(&self, export: &str) -> bool {
        self.hook_names.contains(&export)
    }

    /// The bytes of the saved image's memory.
    pub fn image_bytes(&self) -> usize {
        self.image.memory.len()
    }

    /// The fuel the last call used. A call that ran out used `CALL_FUEL`.
    pub fn fuel_used(&self) -> u64 {
        self.fuel_used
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
        let out_at = output_offset(input.len());
        if out_at + output.len() > IO_BYTES {
            return Err(ModFault::bad_output(
                &self.mod_id,
                format!(
                    "the call's values take {} bytes, more than the {IO_BYTES} of the I/O buffer",
                    out_at + output.len()
                ),
            ));
        }
        let Some(at) = self.hook_names.iter().position(|name| *name == export) else {
            return Err(ModFault::invalid(
                &self.mod_id,
                format!("it does not export the hook function `{export}`"),
            ));
        };
        self.reset()?;
        self.dirty = true;
        let live = &mut self.live;
        // The function is taken after the reset, because a reset that makes
        // a new instance makes new functions. `hooks` is in the order of
        // `hook_names`.
        let func = live.hooks[at].1.clone();
        let io = live.io;
        let memory = live.memory.data_mut(&mut live.store);
        memory[io..io + input.len()].copy_from_slice(input);
        memory[io + out_at..io + out_at + output.len()].copy_from_slice(output);
        let mod_id = &self.mod_id;
        live.store
            .set_fuel(CALL_FUEL)
            .map_err(|error| ModFault::invalid(mod_id, error))?;
        let address = |offset: usize| offset as i32;
        let called = func.call(
            &mut live.store,
            (
                address(io),
                address(input.len()),
                address(io + out_at),
                address(output.len()),
            ),
        );
        self.fuel_used = CALL_FUEL - live.store.get_fuel().unwrap_or(0);
        let status = called.map_err(|error| trap(&self.mod_id, error))?;
        if status != 0 {
            return Err(ModFault::bad_output(
                &self.mod_id,
                format!("`{export}` returned {status}"),
            ));
        }
        let memory = live.memory.data(&live.store);
        output.copy_from_slice(&memory[io + out_at..io + out_at + output.len()]);
        Ok(output.len())
    }

    /// Puts back the saved image, or makes a new instance when a call grew
    /// the memory or a table.
    fn reset(&mut self) -> Result<(), ModFault> {
        if !self.dirty {
            return Ok(());
        }
        let live = &mut self.live;
        let grown = live.memory.data_size(&live.store) != self.image.memory.len()
            || live
                .tables
                .iter()
                .zip(&self.image.tables)
                .any(|(table, slots)| table.size(&live.store) != slots.len() as u64);
        if grown {
            let (live, image) = start(&self.mod_id, &self.pre, &self.hook_names, &self.numbers)?;
            self.live = live;
            self.image = image;
        } else {
            let mod_id = &self.mod_id;
            let fail = |error: wasmtime::Error| ModFault::invalid(mod_id, error);
            live.memory
                .data_mut(&mut live.store)
                .copy_from_slice(&self.image.memory);
            for (global, value) in live.globals.iter().zip(&self.image.globals) {
                global.set(&mut live.store, *value).map_err(fail)?;
            }
            for (table, slots) in live.tables.iter().zip(&self.image.tables) {
                for (at, slot) in slots.iter().enumerate() {
                    table
                        .set(&mut live.store, at as u64, slot.clone())
                        .map_err(fail)?;
                }
            }
        }
        self.dirty = false;
        Ok(())
    }
}

/// A new instance of the module, with `numbers` written as the init numbers
/// and `init_post_load` run, and its image.
fn start(
    mod_id: &str,
    pre: &InstancePre<()>,
    hook_names: &[&'static str],
    numbers: &[f64],
) -> Result<(Live, Image), ModFault> {
    let invalid = |why: String| ModFault::invalid(mod_id, why);
    let mut store = Store::new(pre.module().engine(), ());
    store
        .set_fuel(INIT_FUEL)
        .map_err(|error| invalid(error.to_string()))?;
    let instance = pre
        .instantiate(&mut store)
        .map_err(|error| trap(mod_id, error))?;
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
    let mut hooks = Vec::new();
    for name in hook_names {
        let func = instance
            .get_typed_func(&mut store, name)
            .map_err(|error| invalid(error.to_string()))?;
        hooks.push((*name, func));
    }

    let mut exports: Vec<(String, Extern)> = instance
        .exports(&mut store)
        .map(|export| (export.name().to_string(), export.into_extern()))
        .collect();
    exports.sort_by(|a, b| a.0.cmp(&b.0));
    let mut globals = Vec::new();
    let mut tables = Vec::new();
    let mut image = Image {
        memory: memory.data(&store).to_vec(),
        globals: Vec::new(),
        tables: Vec::new(),
    };
    for (_, export) in exports {
        match export {
            Extern::Global(global) if global.ty(&store).mutability() == Mutability::Var => {
                image.globals.push(global.get(&mut store));
                globals.push(global);
            }
            Extern::Table(table) => {
                let slots = (0..table.size(&store))
                    .map(|at| table.get(&mut store, at))
                    .collect::<Option<Vec<Ref>>>()
                    .ok_or_else(|| invalid("a slot of a table could not be read".to_string()))?;
                image.tables.push(slots);
                tables.push(table);
            }
            _ => {}
        }
    }
    Ok((
        Live {
            store,
            memory,
            globals,
            tables,
            hooks,
            io,
        },
        image,
    ))
}

/// The fault for an error of a call: `FuelExhausted` when the fuel ran out,
/// `Trap` otherwise.
fn trap(mod_id: &str, error: wasmtime::Error) -> ModFault {
    match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => ModFault::FuelExhausted {
            mod_id: mod_id.to_string(),
        },
        _ => ModFault::Trap {
            mod_id: mod_id.to_string(),
            why: error.to_string(),
        },
    }
}
