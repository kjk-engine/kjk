//! Read-only synchronous cross-mod Service RPC hub (`RpcHub`, PR 4.5).
//!
//! Enforces every deterministic safety invariant:
//! - A call stack `active_mods: [u32; MAX_RPC_DEPTH]`. A world has a hub of its own, and only
//!   the thread that steps the world uses it:
//!   - Direct or indirect cycle (`A -> B -> A`) immediately returns `RPC_ERR_CYCLE` (`-4`).
//!   - Nesting depth `> MAX_RPC_DEPTH` (`4`) immediately returns `RPC_ERR_DEPTH_LIMIT` (`-3`).
//! - Fuel accounting: callee receives `min(RPC_CALL_FUEL_CAP (250_000),
//!   caller_rem.saturating_sub(RPC_CALLER_FUEL_RESERVE (2_000)))`; if caller has
//!   `<= 2_000` fuel remaining, returns `RPC_ERR_OUT_OF_FUEL` (`-8`).
//! - Provider post-init image cap: `WasmServiceProvider` rejects any provider
//!   whose post-init linear memory image exceeds `MAX_PROVIDER_IMAGE_BYTES` (128 KiB).
//! - Read-only by construction: `kjk_service_call` runs against read-only
//!   `ColdCx` (`read_only = true`), so mutations are rejected with `RPC_ERR_READ_ONLY`
//!   and must flow asynchronously through `ModEventBus`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mod_abi::wasm::{
    MAX_PROVIDER_IMAGE_BYTES, MAX_RPC_DEPTH, MAX_SERVICE_PAYLOAD_BYTES, RPC_CALL_FUEL_CAP,
    RPC_CALLER_FUEL_RESERVE, RPC_ERR_CYCLE, RPC_ERR_DEPTH_LIMIT, RPC_ERR_INVALID_BUFFER,
    RPC_ERR_OUT_OF_FUEL, RPC_ERR_PROVIDER_FAULT, RPC_ERR_UNKNOWN_SERVICE, RPC_OK,
};

use sim_core::cold_cx::ColdCx;
use sim_core::costs::Meter;

use crate::adapters::GuestHandle;
use crate::fault::ModFault;
use crate::guest::Compiled;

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

/// WASM-backed read-only service provider wrapping an ABI v6 [`Guest`] whose
/// post-init linear memory image is capped at `MAX_PROVIDER_IMAGE_BYTES` (128 KiB).
pub struct WasmServiceProvider {
    mod_index: u32,
    mod_id: String,
    guest: GuestHandle,
    image: usize,
}

impl WasmServiceProvider {
    /// Instantiates a provider from `compiled` and enforces the 128 KiB
    /// post-init memory image ceiling at load time.
    pub fn from_compiled(mod_index: u32, compiled: &Compiled) -> Result<Self, ModFault> {
        Self::metered(mod_index, compiled, Arc::default(), None)
    }

    /// `from_compiled` with the meter that counts what the mod costs, and the hub that the
    /// service can ask other services of.
    pub fn metered(
        mod_index: u32,
        compiled: &Compiled,
        meter: Arc<Meter>,
        hub: Option<RpcHub>,
    ) -> Result<Self, ModFault> {
        let mut guest = compiled.guest()?;
        if let Some(hub) = hub {
            guest.set_hub(hub);
        }
        if guest.image_memory_len() > MAX_PROVIDER_IMAGE_BYTES {
            return Err(ModFault::invalid(
                compiled.mod_id(),
                format!(
                    "service RPC provider post-init memory image is {} bytes (limit {MAX_PROVIDER_IMAGE_BYTES} B)",
                    guest.image_memory_len()
                ),
            ));
        }
        Ok(Self {
            mod_index,
            mod_id: compiled.mod_id().to_string(),
            image: guest.image_memory_len(),
            guest: GuestHandle::metered(guest, meter),
        })
    }

    pub fn image_memory_len(&self) -> usize {
        self.image
    }

    fn ask(&self, req: RpcRequest<'_>, cold: Option<(u32, &mut ColdCx<'_>)>) -> RpcCallOutcome {
        let mut ctx_bytes = [0u8; 64];
        ctx_bytes[0..4].copy_from_slice(&req.caller_mod_index.to_le_bytes());
        ctx_bytes[4..8].copy_from_slice(&req.method_id.to_le_bytes());
        ctx_bytes[8..12].copy_from_slice(&(req.payload.len() as u32).to_le_bytes());
        ctx_bytes[12..16].copy_from_slice(&0u32.to_le_bytes());
        ctx_bytes[16..24].copy_from_slice(&req.now_ms.to_le_bytes());
        ctx_bytes[24..32].copy_from_slice(&req.tick.to_le_bytes());
        let iface_hash = blake3::hash(req.interface.as_bytes());
        ctx_bytes[32..40].copy_from_slice(&iface_hash.as_bytes()[..8]);
        let answered = self
            .guest
            .with(|guest| guest.call_service(&ctx_bytes, req.payload, req.fuel_budget, cold));
        match answered {
            Ok((resp_hdr, payload, fuel_consumed)) => {
                let status =
                    i32::from_le_bytes([resp_hdr[0], resp_hdr[1], resp_hdr[2], resp_hdr[3]]);
                RpcCallOutcome {
                    status,
                    payload,
                    fuel_consumed,
                }
            }
            Err(fault) => {
                self.guest.report(fault);
                RpcCallOutcome {
                    status: RPC_ERR_PROVIDER_FAULT,
                    payload: Vec::new(),
                    fuel_consumed: req.fuel_budget,
                }
            }
        }
    }
}

impl RpcProvider for WasmServiceProvider {
    fn mod_index(&self) -> u32 {
        self.mod_index
    }

    fn mod_id(&self) -> &str {
        &self.mod_id
    }

    fn call_read_only(&mut self, req: RpcRequest<'_>, _hub: &RpcHub) -> RpcCallOutcome {
        self.ask(req, None)
    }

    fn call_in(
        &mut self,
        req: RpcRequest<'_>,
        _hub: &RpcHub,
        cx: &mut ColdCx<'_>,
    ) -> RpcCallOutcome {
        let mut reader = cx.reader(&self.mod_id, self.mod_index);
        self.ask(req, Some((self.mod_index, &mut reader)))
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
