//! The services of WASM modules in the hub of a world (`sim_core::services`).
//!
//! `WasmServiceProvider` rejects any provider whose post-init linear memory image exceeds
//! `MAX_PROVIDER_IMAGE_BYTES` (128 KiB).

use std::sync::Arc;

use mod_abi::wasm::{MAX_PROVIDER_IMAGE_BYTES, RPC_ERR_PROVIDER_FAULT};
use sim_core::cold_cx::ColdCx;
use sim_core::costs::Meter;
pub use sim_core::services::{RpcCallOutcome, RpcHub, RpcProvider, RpcRequest};

use crate::adapters::GuestHandle;
use crate::fault::ModFault;
use crate::guest::Compiled;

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
