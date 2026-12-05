//! The Wasmtime engine, the trig imports, and the compiled-module cache.

use mod_abi::wasm::{IMPORT_ATAN2_DEG, IMPORT_MODULE, IMPORT_SIN_COS, IMPORT_SIN_COS_DEG};
use wasmtime::{Config, Engine, Linker, Module, Strategy, WasmFeatures};

use crate::fault::ModFault;
use crate::validate::{FEATURES, Validated};

/// The Wasmtime version that `Cargo.toml` pins. It is part of the cache's
/// key. The approved test `phase2a3_wasm_host` checks it against
/// `Cargo.lock`.
pub const WASMTIME_VERSION: &str = "51.0.1";

/// The store's kind for compiled modules (`crates/store`). The number
/// changes when the engine's configuration in `Host::new` changes, so a
/// module compiled with the old configuration is never read.
pub const CACHE_KIND: &str = "wasm/module-v1";

/// The engine that compiles and runs every WASM mod, the imports a mod may
/// use, and the cache of compiled modules.
pub struct Host {
    pub(crate) engine: Engine,
    pub(crate) linker: Linker<()>,
    cache: Option<store::Store>,
}

impl Host {
    /// A host whose cache is the machine's store (`store::Store::open`), or
    /// that has no cache when the store's folder cannot be told.
    pub fn new() -> Result<Host, String> {
        Host::with_cache(store::Store::open())
    }

    /// A host with the compiled-module cache `cache`, or with none.
    ///
    /// The engine is configured so that every peer runs a module the same
    /// way:
    /// - Fuel is on, so a call that runs too long stops at the same
    ///   instruction on every peer.
    /// - NaN canonicalization is on, so a float operation that makes a NaN
    ///   makes the same bits on every processor.
    /// - Every feature outside `FEATURES` is off. `validate` checks a
    ///   module against `FEATURES` before the engine sees it.
    /// - Memory is initialized by copying, not by mapping the module's file
    ///   (`memory_init_cow` off).
    /// - Cranelift compiles every module. There is no WASI and no component
    ///   model.
    ///
    /// The result is an error only when Wasmtime refuses the configuration
    /// or the imports, which does not depend on any mod.
    pub fn with_cache(cache: Option<store::Store>) -> Result<Host, String> {
        let mut config = Config::new();
        config
            .strategy(Strategy::Cranelift)
            .consume_fuel(true)
            .cranelift_nan_canonicalization(true)
            .memory_init_cow(false)
            .wasm_features(WasmFeatures::all().difference(FEATURES), false);
        let engine = Engine::new(&config).map_err(|error| format!("the WASM engine: {error}"))?;
        let mut linker = Linker::new(&engine);
        let pack =
            |(sin, cos): (f32, f32)| u64::from(sin.to_bits()) | u64::from(cos.to_bits()) << 32;
        linker
            .func_wrap(IMPORT_MODULE, IMPORT_SIN_COS_DEG, move |degrees: f32| {
                pack(collision::trig::sin_cos_deg(degrees))
            })
            .and_then(|linker| {
                linker.func_wrap(IMPORT_MODULE, IMPORT_SIN_COS, move |radians: f32| {
                    pack(collision::trig::sin_cos(radians))
                })
            })
            .and_then(|linker| {
                linker.func_wrap(IMPORT_MODULE, IMPORT_ATAN2_DEG, collision::trig::atan2_deg)
            })
            .map_err(|error| format!("the WASM mods' imports: {error}"))?;
        Ok(Host {
            engine,
            linker,
            cache,
        })
    }

    /// The key of `validated`'s compiled module in the cache. It is the
    /// hash of the module's bytes, the Wasmtime version and the system the
    /// host runs on.
    pub fn cache_key(validated: &Validated) -> store::Key {
        let target = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
        store::Key::of(
            CACHE_KIND,
            &[
                &validated.digest,
                WASMTIME_VERSION.as_bytes(),
                target.as_bytes(),
            ],
        )
    }

    /// `validated` compiled for this engine. The module is read from the
    /// cache when the cache has it, and compiled and put in the cache
    /// otherwise. A cached file that Wasmtime refuses is compiled again.
    pub(crate) fn compile(&self, validated: &Validated) -> Result<Module, ModFault> {
        let key = Host::cache_key(validated);
        let cached = self
            .cache
            .as_ref()
            .and_then(|cache| cache.get(CACHE_KIND, &key))
            // SAFETY: the file is one that `Module::serialize` of this host
            // wrote into the machine's own store, under a key that names the
            // module's hash, the Wasmtime version and the system. Wasmtime
            // checks the file's header and refuses a file of another version
            // or configuration.
            .and_then(|bytes| unsafe { Module::deserialize(&self.engine, bytes) }.ok());
        if let Some(module) = cached {
            return Ok(module);
        }
        let module = Module::new(&self.engine, &validated.bytes)
            .map_err(|error| ModFault::invalid(&validated.mod_id, error))?;
        if let (Some(cache), Ok(bytes)) = (&self.cache, module.serialize()) {
            let _ = cache.put(CACHE_KIND, &key, &bytes);
        }
        Ok(module)
    }
}
