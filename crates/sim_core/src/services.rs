//! Read-only synchronous services between mods and crates (`RpcHub`, PR 4.5).
//!
//! A mod offers a service with `[[provides]]` in its `mod.toml`, and a crate in native code with
//! `sim_world::NativeHooks::services`. A mod asks with the functions of its host, and a crate with
//! [`Services`].
//!
//! Enforces every deterministic safety invariant:
//! - A call stack `active_mods: [u32; MAX_RPC_DEPTH]`. A world has a hub of its own, and only
//!   the thread that steps the world uses it:
//!   - Direct or indirect cycle (`A -> B -> A`) immediately returns `RPC_ERR_CYCLE` (`-4`).
//!   - Nesting depth `> MAX_RPC_DEPTH` (`4`) immediately returns `RPC_ERR_DEPTH_LIMIT` (`-3`).
//! - Fuel accounting: callee receives `min(RPC_CALL_FUEL_CAP (250_000),
//!   caller_rem.saturating_sub(RPC_CALLER_FUEL_RESERVE (2_000)))`; if caller has
//!   `<= 2_000` fuel remaining, returns `RPC_ERR_OUT_OF_FUEL` (`-8`).
//! - Read-only by construction: a service runs against a read-only
//!   `ColdCx` (`read_only = true`), so mutations are rejected with `RPC_ERR_READ_ONLY`
//!   and must flow asynchronously through `ModEventBus`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

/// The number of a method in [`RpcRequest::method_id`].
pub use mod_abi::interop::method;
use mod_abi::wasm::{
    MAX_RPC_DEPTH, MAX_SERVICE_PAYLOAD_BYTES, RPC_CALL_FUEL_CAP, RPC_CALLER_FUEL_RESERVE, RPC_OK,
};
/// Why a service gave no answer.
pub use mod_abi::wasm::{
    RPC_ERR_CYCLE, RPC_ERR_DEPTH_LIMIT, RPC_ERR_INVALID_BUFFER, RPC_ERR_OUT_OF_FUEL,
    RPC_ERR_PROVIDER_FAULT, RPC_ERR_READ_ONLY, RPC_ERR_UNKNOWN_METHOD, RPC_ERR_UNKNOWN_SERVICE,
};

use crate::cold_cx::ColdCx;

/// Request metadata passed to an [`RpcProvider`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RpcRequest<'a> {
    pub caller_mod_index: u32,
    pub interface: &'a str,
    pub method_id: u32,
    pub payload: &'a [u8],
    pub now_ms: u64,
    pub tick: u64,
    pub fuel_budget: u64,
}

/// Outcome of one synchronous read-only service RPC invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcCallOutcome {
    pub status: i32,
    pub payload: Vec<u8>,
    pub fuel_consumed: u64,
}

/// Concrete provider backing one `<ns>.<name>@<major>` interface inside [`RpcHub`].
pub trait RpcProvider: Send {
    fn mod_index(&self) -> u32;
    fn mod_id(&self) -> &str;
    fn call_read_only(&mut self, req: RpcRequest<'_>, hub: &RpcHub) -> RpcCallOutcome;

    /// `call_read_only` with a context in which the provider can read the values of its own mod.
    fn call_in(
        &mut self,
        req: RpcRequest<'_>,
        hub: &RpcHub,
        _cx: &mut ColdCx<'_>,
    ) -> RpcCallOutcome {
        self.call_read_only(req, hub)
    }
}

/// A service that a crate in native code offers. It does what `kjk_service_call` does in a WASM
/// module.
pub trait NativeService: Send + Sync {
    /// Answers `request`. `request.method_id` is [`method`] of the name of the
    /// method. `cx` reads the values of the crate and can change nothing. An error is a number
    /// below 0, such as `RPC_ERR_UNKNOWN_METHOD`.
    fn call(&self, request: RpcRequest<'_>, cx: &mut ColdCx<'_>) -> Result<Vec<u8>, i32>;
}

/// The service of a crate in the hub. Native code uses no fuel.
struct NativeProvider {
    mod_index: u32,
    mod_id: String,
    service: Arc<dyn NativeService>,
}

impl RpcProvider for NativeProvider {
    fn mod_index(&self) -> u32 {
        self.mod_index
    }

    fn mod_id(&self) -> &str {
        &self.mod_id
    }

    /// A service of a crate always needs the context of the hook that asks.
    fn call_read_only(&mut self, _: RpcRequest<'_>, _: &RpcHub) -> RpcCallOutcome {
        RpcCallOutcome {
            status: RPC_ERR_PROVIDER_FAULT,
            payload: Vec::new(),
            fuel_consumed: 0,
        }
    }

    fn call_in(&mut self, req: RpcRequest<'_>, _: &RpcHub, cx: &mut ColdCx<'_>) -> RpcCallOutcome {
        let mut reader = cx.reader(&self.mod_id, self.mod_index);
        let (status, payload) = match self.service.call(req, &mut reader) {
            Ok(payload) => (RPC_OK, payload),
            Err(status) => (status, Vec::new()),
        };
        RpcCallOutcome {
            status,
            payload,
            fuel_consumed: 0,
        }
    }
}

/// How a crate in native code asks the services of mods and of other crates. It keeps one clone in
/// its hooks and gives another one to `sim_world::NativeHooks::asks`. The simulation connects it
/// before the first hook runs.
#[derive(Clone, Default)]
pub struct Services(Arc<OnceLock<(RpcHub, u32)>>);

impl Services {
    /// The simulation calls this once for each world. `mod_index` is the number of the crate that
    /// asks.
    pub fn connect(&self, hub: RpcHub, mod_index: u32) {
        let is_first = self.0.set((hub, mod_index)).is_ok();
        debug_assert!(is_first, "the hooks of a crate are for one world");
    }

    /// Whether somebody offers `interface`, such as `my_mod.prices@1`.
    pub fn has(&self, interface: &str) -> bool {
        self.0
            .get()
            .is_some_and(|(hub, _)| hub.has_service(interface))
    }

    /// Asks the service `interface` something. `cx` is the context of the hook that asks. An error
    /// is one of the numbers `RPC_ERR_*`, or what the service answered.
    pub fn ask(
        &self,
        (interface, method): (&str, &str),
        request: &[u8],
        cx: &mut ColdCx<'_>,
    ) -> Result<Vec<u8>, i32> {
        let (hub, own) = self.0.get().ok_or(RPC_ERR_UNKNOWN_SERVICE)?;
        let method = self::method(method);
        // The service gets as much as it can have. The crate itself has no fuel to lose.
        let mut fuel = RPC_CALL_FUEL_CAP + RPC_CALLER_FUEL_RESERVE;
        let answer = hub.call_in(*own, &mut fuel, interface, method, request, cx);
        match answer.status {
            RPC_OK => Ok(answer.payload),
            error => Err(error),
        }
    }
}

struct ProviderSlot {
    mod_index: u32,
    provider: Mutex<Box<dyn RpcProvider>>,
}

struct StackState {
    root_caller: Option<u32>,
    active_mods: [u32; MAX_RPC_DEPTH],
    depth: usize,
}

/// The services of the mods of one world. A clone is the same hub, for a service that asks
/// another one.
#[derive(Clone, Default)]
pub struct RpcHub {
    providers: Arc<Mutex<BTreeMap<String, Arc<ProviderSlot>>>>,
    stack: Arc<Mutex<StackState>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for StackState {
    fn default() -> Self {
        Self {
            root_caller: None,
            active_mods: [u32::MAX; MAX_RPC_DEPTH],
            depth: 0,
        }
    }
}

impl RpcHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a provider for canonical interface `<ns>.<name>@<major>`.
    pub fn register(&self, interface: impl Into<String>, provider: Box<dyn RpcProvider>) {
        let mod_index = provider.mod_index();
        locked(&self.providers).insert(
            interface.into().to_ascii_lowercase(),
            Arc::new(ProviderSlot {
                mod_index,
                provider: Mutex::new(provider),
            }),
        );
    }

    /// Registers the service of a crate in native code. The mod of a player goes before the crate,
    /// and the first crate goes before the others.
    pub fn offer(
        &self,
        interface: &str,
        (mod_index, mod_id): (u32, &str),
        service: Arc<dyn NativeService>,
    ) {
        if !self.has_service(interface) {
            let provider = NativeProvider {
                mod_index,
                mod_id: mod_id.to_owned(),
                service,
            };
            self.register(interface, Box::new(provider));
        }
    }

    /// Returns whether `interface` has a registered provider (`service_has`).
    pub fn has_service(&self, interface: &str) -> bool {
        locked(&self.providers).contains_key(&interface.to_ascii_lowercase())
    }

    /// Invokes a read-only synchronous service method on `interface`, enforcing
    /// cycle detection, `MAX_RPC_DEPTH` (4), and fuel budgeting (`min(250_000,
    /// caller_fuel_rem - 2_000)`).
    #[allow(clippy::too_many_arguments)]
    pub fn call(
        &self,
        caller_mod_index: u32,
        caller_fuel_rem: &mut u64,
        interface: &str,
        method_id: u32,
        payload: &[u8],
        now_ms: u64,
        tick: u64,
    ) -> RpcCallOutcome {
        let question = (interface, method_id, payload);
        self.ask(
            caller_mod_index,
            caller_fuel_rem,
            question,
            (now_ms, tick),
            None,
        )
    }

    /// `call` from a hook that has the context `cx`. The service can read the values of its own
    /// mod, and it learns the time from the context.
    pub fn call_in(
        &self,
        caller_mod_index: u32,
        caller_fuel_rem: &mut u64,
        interface: &str,
        method_id: u32,
        payload: &[u8],
        cx: &mut ColdCx<'_>,
    ) -> RpcCallOutcome {
        let question = (interface, method_id, payload);
        let moment = cx.moment();
        let at = (moment.now_ms, moment.tick);
        self.ask(caller_mod_index, caller_fuel_rem, question, at, Some(cx))
    }

    fn ask(
        &self,
        caller_mod_index: u32,
        caller_fuel_rem: &mut u64,
        (interface, method_id, payload): (&str, u32, &[u8]),
        (now_ms, tick): (u64, u64),
        cx: Option<&mut ColdCx<'_>>,
    ) -> RpcCallOutcome {
        if payload.len() > MAX_SERVICE_PAYLOAD_BYTES {
            return RpcCallOutcome {
                status: RPC_ERR_INVALID_BUFFER,
                payload: Vec::new(),
                fuel_consumed: 0,
            };
        }
        let iface_key = interface.to_ascii_lowercase();
        let slot = {
            let map = locked(&self.providers);
            map.get(&iface_key).cloned()
        };
        let Some(slot) = slot else {
            return RpcCallOutcome {
                status: RPC_ERR_UNKNOWN_SERVICE,
                payload: Vec::new(),
                fuel_consumed: 0,
            };
        };

        let target_mod = slot.mod_index;
        let pushed_root = {
            let mut st = locked(&self.stack);
            // Reject direct self-call, call back to root caller, or any active provider in stack.
            if target_mod == caller_mod_index
                || st.root_caller == Some(target_mod)
                || st.active_mods[..st.depth].contains(&target_mod)
            {
                return RpcCallOutcome {
                    status: RPC_ERR_CYCLE,
                    payload: Vec::new(),
                    fuel_consumed: 0,
                };
            }
            if st.depth >= MAX_RPC_DEPTH {
                return RpcCallOutcome {
                    status: RPC_ERR_DEPTH_LIMIT,
                    payload: Vec::new(),
                    fuel_consumed: 0,
                };
            }
            let is_root = st.depth == 0;
            if is_root {
                st.root_caller = Some(caller_mod_index);
            }
            let d = st.depth;
            st.active_mods[d] = target_mod;
            st.depth = d + 1;
            is_root
        };

        let cleanup = || {
            let mut st = locked(&self.stack);
            if st.depth > 0 {
                st.depth -= 1;
            }
            if pushed_root {
                st.root_caller = None;
            }
        };

        if *caller_fuel_rem <= RPC_CALLER_FUEL_RESERVE {
            cleanup();
            return RpcCallOutcome {
                status: RPC_ERR_OUT_OF_FUEL,
                payload: Vec::new(),
                fuel_consumed: 0,
            };
        }
        let budget = RPC_CALL_FUEL_CAP.min(caller_fuel_rem.saturating_sub(RPC_CALLER_FUEL_RESERVE));

        let Ok(mut provider) = slot.provider.try_lock() else {
            cleanup();
            return RpcCallOutcome {
                status: RPC_ERR_CYCLE,
                payload: Vec::new(),
                fuel_consumed: 0,
            };
        };

        let request = RpcRequest {
            caller_mod_index,
            interface: &iface_key,
            method_id,
            payload,
            now_ms,
            tick,
            fuel_budget: budget,
        };
        let outcome = match cx {
            Some(cx) => provider.call_in(request, self, cx),
            None => provider.call_read_only(request, self),
        };
        drop(provider);
        cleanup();

        let charged = outcome.fuel_consumed.min(budget);
        *caller_fuel_rem = caller_fuel_rem.saturating_sub(charged);

        if outcome.status == RPC_OK && outcome.payload.len() > MAX_SERVICE_PAYLOAD_BYTES {
            return RpcCallOutcome {
                status: RPC_ERR_INVALID_BUFFER,
                payload: Vec::new(),
                fuel_consumed: charged,
            };
        }
        RpcCallOutcome {
            status: outcome.status,
            payload: outcome.payload,
            fuel_consumed: charged,
        }
    }
}
