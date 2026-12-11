//! Scoped bridge connecting Rhai host callbacks to `sim_core::ColdCx`,
//! read-only custom record lookups, and read-only service RPC calls.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rhai::{Dynamic, EvalAltResult, Position};
use sim_core::cold_cx::{ColdCx, KvSync, KvValue, canon_f32};

use crate::limits::{CALL_OPS_BUDGET, TIER2_OP_FUEL_WEIGHT};

/// Outcome of a read-only `service_call` bridged from a Tier-2 script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptRpcOutcome {
    /// Status code (`0` = `RPC_OK`, negative = error).
    pub status: i32,
    /// UTF-8 or canonical response text.
    pub payload: String,
    /// WASM fuel consumed by the callee (charged back to the script's op counter).
    pub fuel_consumed: u64,
}

/// Optional read-only service RPC bridge plugged in by the host (e.g. backed
/// by `wasm_host::RpcHub` or native service providers).
pub trait ScriptRpcBridge {
    fn service_has(&self, interface: &str) -> bool;
    fn service_call(
        &self,
        interface: &str,
        method: &str,
        req_payload: &str,
        fuel_budget: u64,
    ) -> ScriptRpcOutcome;
}

/// Immutable read-only lookup table of custom records keyed by
/// `(interface, record_type, key) -> canonical text / JSON / TOML value`.
pub type ScriptRecordTable = BTreeMap<(String, String, String), String>;

/// Active call-scoped pointers installed in TLS only while a single Rhai hook
/// function is running on the current thread.
struct ActiveBridge {
    cx: *mut ColdCx<'static>,
    rpc: Option<*const dyn ScriptRpcBridge>,
    records: Option<*const ScriptRecordTable>,
    ops_counter: Arc<AtomicU64>,
    ops_budget: u64,
}

thread_local! {
    static ACTIVE: RefCell<Option<ActiveBridge>> = const { RefCell::new(None) };
}

/// RAII guard installing a `ColdCx` + optional RPC/record bridge for the
/// duration of one Rhai hook call and unconditionally clearing TLS on drop.
pub(crate) struct BridgeGuard;

impl BridgeGuard {
    /// # Safety
    /// Caller must ensure `guard` is dropped before `cx`, `rpc`, or `records`
    /// cease to be valid (guaranteed by lexical scoping inside `call_hook`).
    pub(crate) unsafe fn enter<'a>(
        cx: &'a mut ColdCx<'_>,
        rpc: Option<&'a dyn ScriptRpcBridge>,
        records: Option<&'a ScriptRecordTable>,
        ops_counter: Arc<AtomicU64>,
        ops_budget: u64,
    ) -> Self {
        let cx_ptr = (cx as *mut ColdCx<'_>).cast::<ColdCx<'static>>();
        let rpc_ptr = rpc.map(|r| {
            // Erase lifetime for the lexical scope of `BridgeGuard`.
            let raw: *const dyn ScriptRpcBridge = r;
            // SAFETY: Lifetime erased only for the synchronous stack frame guarded by `Self`.
            unsafe {
                std::mem::transmute::<
                    *const dyn ScriptRpcBridge,
                    *const (dyn ScriptRpcBridge + 'static),
                >(raw)
            }
        });
        let rec_ptr = records.map(|r| r as *const ScriptRecordTable);
        ACTIVE.with(|slot| {
            let mut borrow = slot.borrow_mut();
            debug_assert!(borrow.is_none(), "nested script BridgeGuard is forbidden");
            *borrow = Some(ActiveBridge {
                cx: cx_ptr,
                rpc: rpc_ptr,
                records: rec_ptr,
                ops_counter,
                ops_budget,
            });
        });
        Self
    }
}

impl Drop for BridgeGuard {
    fn drop(&mut self) {
        ACTIVE.with(|slot| {
            *slot.borrow_mut() = None;
        });
    }
}

fn rhai_err(msg: impl Into<String>) -> Box<EvalAltResult> {
    Box::new(EvalAltResult::ErrorRuntime(
        Dynamic::from(msg.into()),
        Position::NONE,
    ))
}

fn with_cx_ref<R>(f: impl FnOnce(&ColdCx<'_>) -> R) -> Result<R, Box<EvalAltResult>> {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let active = borrow
            .as_ref()
            .ok_or_else(|| rhai_err("ColdCx unavailable outside a cold hook call"))?;
        // SAFETY: `BridgeGuard` guarantees `active.cx` is live on the caller's stack
        // and no nested mutable access occurs while `borrow` is held.
        let cx = unsafe { &*active.cx };
        Ok(f(cx))
    })
}

fn with_cx_mut<R>(f: impl FnOnce(&mut ColdCx<'_>) -> R) -> Result<R, Box<EvalAltResult>> {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let active = borrow
            .as_ref()
            .ok_or_else(|| rhai_err("ColdCx unavailable outside a cold hook call"))?;
        // SAFETY: `BridgeGuard` guarantees exclusive stack-frame access to `active.cx`.
        let cx = unsafe { &mut *active.cx };
        Ok(f(cx))
    })
}

/// Converts a `KvValue` to a Rhai `Dynamic`.
pub fn kv_to_dynamic(v: &KvValue) -> Dynamic {
    match v {
        KvValue::Bool(b) => Dynamic::from(*b),
        KvValue::Int(i) => Dynamic::from(*i),
        KvValue::Float(bits) => Dynamic::from(f32::from_bits(*bits)),
        KvValue::Str(s) => Dynamic::from(s.clone()),
        KvValue::Bytes(b) => Dynamic::from(String::from_utf8_lossy(b).into_owned()),
    }
}

/// Converts a Rhai `Dynamic` into a canonical `KvValue`.
pub fn dynamic_to_kv(v: Dynamic) -> Result<KvValue, Box<EvalAltResult>> {
    if let Ok(b) = v.as_bool() {
        return Ok(KvValue::Bool(b));
    }
    if let Ok(i) = v.as_int() {
        return Ok(KvValue::Int(i));
    }
    if let Ok(f) = v.as_float() {
        return Ok(KvValue::Float(canon_f32(f)));
    }
    if let Ok(s) = v.into_immutable_string() {
        return Ok(KvValue::Str(s.to_string()));
    }
    Err(rhai_err(
        "kv_set only accepts bool, int (i64), float (f32), or string",
    ))
}

pub(crate) fn host_kv_get(sync: KvSync, key: &str) -> Result<Dynamic, Box<EvalAltResult>> {
    with_cx_ref(|cx| match cx.kv_get(sync, key) {
        Some(v) => kv_to_dynamic(v),
        None => Dynamic::UNIT,
    })
}

pub(crate) fn host_kv_read_exported(
    target_mod_id: &str,
    sync: KvSync,
    key: &str,
) -> Result<Dynamic, Box<EvalAltResult>> {
    with_cx_ref(|cx| match cx.kv_read_exported(target_mod_id, sync, key) {
        Some(v) => kv_to_dynamic(v),
        None => Dynamic::UNIT,
    })
}

pub(crate) fn host_kv_set(sync: KvSync, key: &str, val: Dynamic) -> Result<(), Box<EvalAltResult>> {
    let kv = dynamic_to_kv(val)?;
    with_cx_mut(|cx| cx.kv_set(sync, key, kv))?.map_err(|e| rhai_err(e.to_string()))
}

pub(crate) fn host_kv_remove(sync: KvSync, key: &str) -> Result<bool, Box<EvalAltResult>> {
    with_cx_mut(|cx| cx.kv_remove(sync, key))?.map_err(|e| rhai_err(e.to_string()))
}

pub(crate) fn host_rng_u32() -> Result<i64, Box<EvalAltResult>> {
    let val = with_cx_mut(|cx| cx.rng_u32())?.map_err(|e| rhai_err(e.to_string()))?;
    Ok(i64::from(val))
}

pub(crate) fn host_emit_event(topic: &str, payload: &str) -> Result<(), Box<EvalAltResult>> {
    with_cx_mut(|cx| cx.emit_event(topic.to_string(), payload.as_bytes().to_vec()))?
        .map_err(rhai_err)
}

pub(crate) fn host_emit_notice(tag: i64, payload: &str) -> Result<(), Box<EvalAltResult>> {
    let tag_u16 = u16::try_from(tag).map_err(|_| rhai_err("notice tag must fit in u16"))?;
    with_cx_mut(|cx| cx.emit_notice(None, tag_u16, payload.as_bytes().to_vec()))?.map_err(rhai_err)
}

pub(crate) fn host_service_has(interface: &str) -> bool {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let Some(active) = borrow.as_ref() else {
            return false;
        };
        let Some(rpc) = active.rpc else {
            return false;
        };
        // SAFETY: `BridgeGuard` guarantees `rpc` is live for this call.
        unsafe { (&*rpc).service_has(interface) }
    })
}

pub(crate) fn host_service_call(
    interface: &str,
    method: &str,
    req_payload: &str,
) -> Result<String, Box<EvalAltResult>> {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let active = borrow
            .as_ref()
            .ok_or_else(|| rhai_err("service_call unavailable outside a cold hook call"))?;
        let Some(rpc) = active.rpc else {
            return Err(rhai_err(format!(
                "no RPC provider registered for {interface}"
            )));
        };
        let used = active.ops_counter.load(Ordering::Relaxed);
        let budget = active.ops_budget.min(CALL_OPS_BUDGET);
        let rem_ops = budget.saturating_sub(used);
        if rem_ops == 0 {
            return Err(rhai_err("Tier-2 op budget exhausted before service_call"));
        }
        let fuel_budget = rem_ops.saturating_mul(TIER2_OP_FUEL_WEIGHT);
        // SAFETY: `BridgeGuard` guarantees `rpc` is live and read-only.
        let outcome = unsafe { (&*rpc).service_call(interface, method, req_payload, fuel_budget) };
        let charged_ops = outcome
            .fuel_consumed
            .saturating_add(TIER2_OP_FUEL_WEIGHT - 1)
            / TIER2_OP_FUEL_WEIGHT;
        let new_total = active
            .ops_counter
            .fetch_add(charged_ops.max(1), Ordering::Relaxed)
            .saturating_add(charged_ops.max(1));
        if new_total > budget {
            return Err(rhai_err(format!(
                "Tier-2 op budget exceeded ({new_total} > {budget}) during service_call"
            )));
        }
        if outcome.status != 0 {
            return Err(rhai_err(format!(
                "service_call({interface:?}, {method:?}) failed with status {}",
                outcome.status
            )));
        }
        Ok(outcome.payload)
    })
}

pub(crate) fn host_record_get(interface: &str, record_type: &str, key: &str) -> Dynamic {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let Some(active) = borrow.as_ref() else {
            return Dynamic::UNIT;
        };
        let Some(table) = active.records else {
            return Dynamic::UNIT;
        };
        // SAFETY: `BridgeGuard` guarantees `table` is live and immutable.
        let map = unsafe { &*table };
        match map.get(&(
            interface.to_string(),
            record_type.to_string(),
            key.to_string(),
        )) {
            Some(v) => Dynamic::from(v.clone()),
            None => Dynamic::UNIT,
        }
    })
}
