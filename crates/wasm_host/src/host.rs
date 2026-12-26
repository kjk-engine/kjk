//! The Wasmtime engine, the trig imports, and the compiled-module cache.

use mod_abi::wasm::{IMPORT_ATAN2_DEG, IMPORT_MODULE, IMPORT_SIN_COS, IMPORT_SIN_COS_DEG};
use std::hash::{Hash, Hasher};

use wasmtime::{Config, Engine, Linker, Module, Strategy, WasmFeatures};

use crate::fault::ModFault;
use crate::guest::Limits;
use crate::validate::{FEATURES, Validated};

/// The Wasmtime version that `Cargo.toml` pins. It is part of the cache's
/// key. The approved test `phase2a3_wasm_host` checks it against
/// `Cargo.lock`.
pub const WASMTIME_VERSION: &str = "51.0.1";

/// The store's kind for compiled modules (`crates/store`). The number
/// changes when the engine's configuration in `Host::new` changes, so a
/// module compiled with the old configuration is never read.
pub const CACHE_KIND: &str = "wasm/module-v2";

/// The most bytes of the native stack that WebAssembly code may use in one
/// call, which is Wasmtime 51's default of 512 KiB. It is set in
/// `Host::with_cache` so that a newer Wasmtime with another default does not
/// change it. A call that needs more traps.
pub const WASM_STACK_BYTES: usize = 512 * 1024;

/// The length of the BLAKE3 hash in front of a compiled module in the
/// cache.
const CACHE_HASH_BYTES: usize = 32;

/// The engine that compiles and runs every WASM mod, the imports a mod may
/// use, and the cache of compiled modules.
pub struct Host {
    pub(crate) engine: Engine,
    pub(crate) linker: Linker<Limits>,
    cache: Option<store::Store>,
    /// The hash of every setting of the engine that a compiled module
    /// depends on (`Engine::precompile_compatibility_hash`).
    compatibility: [u8; 32],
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
    /// - WebAssembly code may use `WASM_STACK_BYTES` of the native stack.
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
            .max_wasm_stack(WASM_STACK_BYTES)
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
            .and_then(|linker| linker.func_wrap(IMPORT_MODULE, IMPORT_ATAN2_DEG, atan2_deg))
            .map_err(|error| format!("the WASM mods' imports: {error}"))?;
        crate::sim_v7::register_sim_v7_imports(&mut linker)
            .map_err(|error| format!("the WASM mods' kjk_sim imports: {error}"))?;
        crate::cold::register(&mut linker)
            .and_then(|()| crate::campaign::register(&mut linker))
            .and_then(|()| crate::vehicle::register(&mut linker))
            .and_then(|()| crate::factions::register(&mut linker))
            .and_then(|()| crate::interact::register(&mut linker))
            .and_then(|()| crate::screens::register(&mut linker))
            .and_then(|()| crate::space::register(&mut linker))
            .map_err(|error| format!("the WASM mods' store and event imports: {error}"))?;
        let mut hasher = Blake3Hasher(blake3::Hasher::new());
        engine.precompile_compatibility_hash().hash(&mut hasher);
        let compatibility = *hasher.0.finalize().as_bytes();
        Ok(Host {
            engine,
            linker,
            cache,
            compatibility,
        })
    }

    /// The key of `validated`'s compiled module in the cache. It is the
    /// hash of the module's bytes, the Wasmtime version, the system the
    /// host runs on, and the engine's compatibility hash. That last hash
    /// changes with every setting of the engine and of the processor that a
    /// compiled module depends on.
    pub fn cache_key(&self, validated: &Validated) -> store::Key {
        self.cache_key_for_digest(&validated.digest)
    }

    pub(crate) fn cache_key_for_digest(&self, digest: &[u8; 32]) -> store::Key {
        let target = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
        store::Key::of(
            CACHE_KIND,
            &[
                digest,
                WASMTIME_VERSION.as_bytes(),
                target.as_bytes(),
                &self.compatibility,
            ],
        )
    }

    pub(crate) fn compile(&self, validated: &Validated) -> Result<Module, ModFault> {
        self.compile_raw(&validated.mod_id, &validated.digest, &validated.bytes)
    }

    pub(crate) fn compile_raw(
        &self,
        mod_id: &str,
        digest: &[u8; 32],
        bytes: &[u8],
    ) -> Result<Module, ModFault> {
        let key = self.cache_key_for_digest(digest);
        let cached = self
            .cache
            .as_ref()
            .and_then(|cache| cache.get(CACHE_KIND, &key))
            .filter(|file| {
                file.len() >= CACHE_HASH_BYTES
                    && blake3::hash(&file[CACHE_HASH_BYTES..]).as_bytes()[..]
                        == file[..CACHE_HASH_BYTES]
            })
            // SAFETY: The cache of compiled modules is trusted like the
            // game's own files, so only `Module::serialize` writes to it.
            // The BLAKE3 hash in front of the bytes only detects damaged
            // files, such as a file cut short when the machine lost power.
            // The cache key includes the engine's compatibility hash, and
            // Wasmtime also checks the header and refuses a file from
            // another version or configuration.
            .and_then(|file| {
                unsafe { Module::deserialize(&self.engine, &file[CACHE_HASH_BYTES..]) }.ok()
            });
        if let Some(module) = cached {
            return Ok(module);
        }
        let module =
            Module::new(&self.engine, bytes).map_err(|error| ModFault::invalid(mod_id, error))?;
        if let (Some(cache), Ok(compiled)) = (&self.cache, module.serialize()) {
            let mut file = Vec::with_capacity(CACHE_HASH_BYTES + compiled.len());
            file.extend_from_slice(blake3::hash(&compiled).as_bytes());
            file.extend_from_slice(&compiled);
            let _ = cache.put(CACHE_KIND, &key, &file);
        }
        Ok(module)
    }
}

/// The import `atan2_deg`. When `y` or `x` is infinite or NaN the result is
/// 0, as `collision::trig::sin_cos_deg` treats such an angle as 0. Without
/// this check the division inside `collision::trig::atan2_deg` could make a
/// NaN, and a NaN made by the host is not canonicalized, so its bits would
/// differ between x86 and ARM processors.
pub(crate) fn atan2_deg(y: f32, x: f32) -> f32 {
    if y.is_finite() && x.is_finite() {
        collision::trig::atan2_deg(y, x)
    } else {
        0.0
    }
}

/// A `Hasher` that feeds BLAKE3, so the compatibility hash is the same in
/// every build of the game.
struct Blake3Hasher(blake3::Hasher);

impl Hasher for Blake3Hasher {
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    fn finish(&self) -> u64 {
        let mut first = [0; 8];
        first.copy_from_slice(&self.0.finalize().as_bytes()[..8]);
        u64::from_le_bytes(first)
    }
}
