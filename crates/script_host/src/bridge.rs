//! Scoped bridge connecting Rhai host callbacks to `sim_core::ColdCx`,
//! read-only custom record lookups, and read-only service RPC calls.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rhai::{Array, Dynamic, EvalAltResult, Map, Position};
use sim_core::cold_cx::{ColdCx, KvSync, KvValue, canon_f32};
use sim_core::sim_v7::{SimSettingValue, SimV7Host, ValidatedSimCmd};
use sim_core::{SimId, UniverseId};

use crate::binary::Binary;
use crate::limits::{CALL_OPS_BUDGET, TIER2_OP_FUEL_WEIGHT};
use crate::module::ScriptCaps;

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

/// What a service answered to a script, as bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryRpcOutcome {
    /// Like [`ScriptRpcOutcome::status`].
    pub status: i32,
    pub payload: Vec<u8>,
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

    /// `service_call` with the context of the running hook, from which the service can read
    /// the values of its own mod.
    fn service_call_in(
        &self,
        interface: &str,
        method: &str,
        req_payload: &str,
        fuel_budget: u64,
        _cx: &mut ColdCx<'_>,
    ) -> ScriptRpcOutcome {
        self.service_call(interface, method, req_payload, fuel_budget)
    }

    /// `service_call_in` with bytes instead of texts.
    fn service_call_binary(
        &self,
        interface: &str,
        method: &str,
        request: &[u8],
        fuel_budget: u64,
        cx: &mut ColdCx<'_>,
    ) -> BinaryRpcOutcome {
        let Ok(request) = std::str::from_utf8(request) else {
            return BinaryRpcOutcome {
                status: mod_abi::wasm::RPC_ERR_INVALID_BUFFER,
                payload: Vec::new(),
                fuel_consumed: 0,
            };
        };
        let outcome = self.service_call_in(interface, method, request, fuel_budget, cx);
        BinaryRpcOutcome {
            status: outcome.status,
            payload: outcome.payload.into_bytes(),
            fuel_consumed: outcome.fuel_consumed,
        }
    }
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
    sim_v7: Option<(*mut (dyn SimV7Host + 'static), u32)>,
    ops_counter: Arc<AtomicU64>,
    ops_budget: u64,
    caps: ScriptCaps,
}

thread_local! {
    static ACTIVE: RefCell<Option<ActiveBridge>> = const { RefCell::new(None) };
    /// The counter and the most operations of a script whose top level runs. There is no
    /// [`ActiveBridge`] then.
    static AT_TOP: RefCell<Option<(Arc<AtomicU64>, u64)>> = const { RefCell::new(None) };
}

/// While it lives, [`charge`] counts for the top level of a script.
pub(crate) struct TopGuard;

impl TopGuard {
    pub(crate) fn enter(ops_counter: Arc<AtomicU64>, ops_budget: u64) -> Self {
        AT_TOP.set(Some((ops_counter, ops_budget)));
        Self
    }
}

impl Drop for TopGuard {
    fn drop(&mut self) {
        AT_TOP.set(None);
    }
}

/// RAII guard installing a `ColdCx` + optional RPC/record bridge for the
/// duration of one Rhai hook call and unconditionally clearing TLS on drop.
pub(crate) struct BridgeGuard;

impl BridgeGuard {
    /// # Safety
    /// Caller must ensure `guard` is dropped before `cx`, `rpc`, or `records`
    /// cease to be valid (guaranteed by lexical scoping inside `call_hook`).
    pub(crate) unsafe fn enter(
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
        records: Option<&ScriptRecordTable>,
        sim_v7: Option<(&mut dyn SimV7Host, u32)>,
        ops_counter: Arc<AtomicU64>,
        ops_budget: u64,
        caps: ScriptCaps,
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
        let sim_ptr = sim_v7.map(|(h, mod_index)| {
            let raw: *mut dyn SimV7Host = h;
            // SAFETY: Lifetime erased only for the synchronous stack frame guarded by `Self`.
            let erased = unsafe {
                std::mem::transmute::<*mut dyn SimV7Host, *mut (dyn SimV7Host + 'static)>(raw)
            };
            (erased, mod_index)
        });
        let rec_ptr = records.map(|r| r as *const ScriptRecordTable);
        ACTIVE.with(|slot| {
            let mut borrow = slot.borrow_mut();
            debug_assert!(borrow.is_none(), "nested script BridgeGuard is forbidden");
            *borrow = Some(ActiveBridge {
                cx: cx_ptr,
                rpc: rpc_ptr,
                records: rec_ptr,
                sim_v7: sim_ptr,
                ops_counter,
                ops_budget,
                caps,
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

pub(crate) fn rhai_err(msg: impl Into<String>) -> Box<EvalAltResult> {
    Box::new(EvalAltResult::ErrorRuntime(
        Dynamic::from(msg.into()),
        Position::NONE,
    ))
}

pub(crate) fn with_cx_ref<R>(f: impl FnOnce(&ColdCx<'_>) -> R) -> Result<R, Box<EvalAltResult>> {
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

pub(crate) fn with_cx_mut<R>(
    f: impl FnOnce(&mut ColdCx<'_>) -> R,
) -> Result<R, Box<EvalAltResult>> {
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

/// Charges the running call, or the top level of a script, for what a function read or made for
/// it. Each number and each field of a row counts as one operation.
pub(crate) fn charge(fields: usize) -> Result<(), Box<EvalAltResult>> {
    let count = |ops_counter: &AtomicU64, most: u64, said: &str| {
        let before = ops_counter.fetch_add(fields as u64, Ordering::Relaxed);
        if before.saturating_add(fields as u64) > most {
            return Err(rhai_err(said));
        }
        Ok(())
    };
    let of_call = ACTIVE.with_borrow(|active| {
        active.as_ref().map(|active| {
            let said = "the script used up its operations while it read rows or bytes";
            count(&active.ops_counter, active.ops_budget, said)
        })
    });
    of_call.unwrap_or_else(|| {
        AT_TOP.with_borrow(|top| {
            let Some((ops_counter, most)) = top else {
                return Ok(());
            };
            let said = format!(
                "the script used up its {most} operations outside of its functions while it made \
                 `binary` values"
            );
            count(ops_counter, *most, &said)
        })
    })
}

/// Converts a `KvValue` to a Rhai `Dynamic`.
pub fn kv_to_dynamic(v: &KvValue) -> Dynamic {
    match v {
        KvValue::Bool(b) => Dynamic::from(*b),
        KvValue::Int(i) => Dynamic::from(*i),
        KvValue::Float(bits) => Dynamic::from(f32::from_bits(*bits)),
        KvValue::Str(s) => Dynamic::from(s.clone()),
        KvValue::Bytes(b) => Binary::new(b.clone()).map_or(Dynamic::UNIT, Dynamic::from),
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
    if let Some(bytes) = v.read_lock::<Binary>() {
        return Ok(KvValue::Bytes(bytes.as_slice().to_vec()));
    }
    if let Ok(s) = v.into_immutable_string() {
        return Ok(KvValue::Str(s.to_string()));
    }
    Err(rhai_err(
        "kv_set only accepts bool, int (i64), float (f32), string, or binary",
    ))
}

pub(crate) fn require_cap(
    check: impl FnOnce(ScriptCaps) -> bool,
    fn_name: &str,
    interface: &str,
) -> Result<(), Box<EvalAltResult>> {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let active = borrow
            .as_ref()
            .ok_or_else(|| rhai_err("ColdCx unavailable outside a cold hook call"))?;
        if !check(active.caps) {
            return Err(rhai_err(format!(
                "function `{fn_name}` requires capability `{interface}` in `[requires].interfaces` of `mod.toml`"
            )));
        }
        Ok(())
    })
}

fn require_kv(fn_name: &str) -> Result<(), Box<EvalAltResult>> {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let active = borrow
            .as_ref()
            .ok_or_else(|| rhai_err("ColdCx unavailable outside a cold hook call"))?;
        if !active.caps.kv {
            return Err(rhai_err(format!(
                "function `{fn_name}` requires `[capabilities] kv = true` or capability `{}` in `[requires].interfaces` of `mod.toml`",
                mod_abi::interop::STORE_CAPABILITY
            )));
        }
        Ok(())
    })
}

pub(crate) fn host_kv_get(sync: KvSync, key: &str) -> Result<Dynamic, Box<EvalAltResult>> {
    require_kv("kv_get")?;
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
    require_kv("kv_read_exported")?;
    with_cx_ref(|cx| match cx.kv_read_exported(target_mod_id, sync, key) {
        Some(v) => kv_to_dynamic(v),
        None => Dynamic::UNIT,
    })
}

pub(crate) fn host_kv_set(sync: KvSync, key: &str, val: Dynamic) -> Result<(), Box<EvalAltResult>> {
    require_kv("kv_set")?;
    let kv = dynamic_to_kv(val)?;
    with_cx_mut(|cx| cx.kv_set(sync, key, kv))?.map_err(|e| rhai_err(e.to_string()))
}

pub(crate) fn host_kv_remove(sync: KvSync, key: &str) -> Result<bool, Box<EvalAltResult>> {
    require_kv("kv_remove")?;
    with_cx_mut(|cx| cx.kv_remove(sync, key))?.map_err(|e| rhai_err(e.to_string()))
}

pub(crate) fn host_rng_u32() -> Result<i64, Box<EvalAltResult>> {
    let val = with_cx_mut(|cx| cx.rng_u32())?.map_err(|e| rhai_err(e.to_string()))?;
    Ok(i64::from(val))
}

/// The bytes of an event, a notice or a request: a text or a `binary`.
fn payload_of(payload: &Dynamic, fn_name: &str) -> Result<Vec<u8>, Box<EvalAltResult>> {
    Binary::read(payload, <[u8]>::to_vec)
        .ok_or_else(|| rhai_err(format!("`{fn_name}` sends a text or a `binary`")))
}

/// A character or a thing that an event is about, or `()` for nobody.
pub(crate) fn actor(who: &Dynamic) -> Result<Option<SimId>, Box<EvalAltResult>> {
    if who.is_unit() {
        return Ok(None);
    }
    let id = who.as_int().map_err(|_| {
        rhai_err("an actor of an event is the number of a character or a thing, or ()")
    })?;
    u32_arg(id, "an actor").map(|id| Some(SimId(id)))
}

pub(crate) fn host_emit_event(
    topic: &str,
    payload: Dynamic,
    actors: [Option<SimId>; 2],
) -> Result<(), Box<EvalAltResult>> {
    require_cap(
        |caps| caps.interop,
        "emit_event",
        mod_abi::interop::INTEROP_CAPABILITY,
    )?;
    let payload = payload_of(&payload, "emit_event")?;
    with_cx_mut(|cx| {
        let moment = cx.moment();
        cx.emit_event_in(moment.tick, moment.cell, actors, topic.to_string(), payload)
    })?
    .map_err(rhai_err)
}

pub(crate) fn host_emit_notice(tag: i64, payload: Dynamic) -> Result<(), Box<EvalAltResult>> {
    require_cap(
        |caps| caps.interop,
        "emit_notice",
        mod_abi::interop::INTEROP_CAPABILITY,
    )?;
    let tag_u16 = u16::try_from(tag).map_err(|_| rhai_err("notice tag must fit in u16"))?;
    let payload = payload_of(&payload, "emit_notice")?;
    with_cx_mut(|cx| cx.emit_notice(None, tag_u16, payload))?.map_err(rhai_err)
}

/// The permanent number of a character or of a thing, or `()` when nothing can have `id`.
pub(crate) fn host_permanent_id(id: i64) -> Dynamic {
    let id = u32::try_from(id).ok();
    let permanent = id.map(|id| UniverseId::of(SimId(id)));
    let permanent = permanent.filter(|permanent| permanent.entity().is_some());
    permanent.map_or(Dynamic::UNIT, |permanent| Dynamic::from(permanent.0 as i64))
}

/// Whose permanent number it is, or `()`.
pub(crate) fn host_entity_of(permanent: i64) -> Dynamic {
    let entity = UniverseId(permanent as u64).entity();
    entity.map_or(Dynamic::UNIT, |SimId(id)| Dynamic::from(i64::from(id)))
}

pub(crate) fn host_service_has(interface: &str) -> Result<bool, Box<EvalAltResult>> {
    require_cap(
        |caps| caps.interop,
        "service_has",
        mod_abi::interop::INTEROP_CAPABILITY,
    )?;
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let Some(active) = borrow.as_ref() else {
            return Ok(false);
        };
        let Some(rpc) = active.rpc else {
            return Ok(false);
        };
        // SAFETY: `BridgeGuard` guarantees `rpc` is live for this call.
        Ok(unsafe { (&*rpc).service_has(interface) })
    })
}

/// Asks a service. The answer is a text when the request is one, and otherwise a `binary`.
pub(crate) fn host_service_call(
    interface: &str,
    method: &str,
    request: Dynamic,
) -> Result<Dynamic, Box<EvalAltResult>> {
    let is_text = request.is_string();
    let request = payload_of(&request, "service_call")?;
    require_cap(
        |caps| caps.interop,
        "service_call",
        mod_abi::interop::INTEROP_CAPABILITY,
    )?;
    let answer = ask_service(interface, method, &request)?;
    if !is_text {
        return Binary::paid(&answer).map(Dynamic::from);
    }
    let answer = String::from_utf8(answer);
    (answer.map(Dynamic::from)).map_err(|_| rhai_err("the answer of the service is no text"))
}

fn ask_service(
    interface: &str,
    method: &str,
    request: &[u8],
) -> Result<Vec<u8>, Box<EvalAltResult>> {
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
        // SAFETY: `BridgeGuard` guarantees that `rpc` and `cx` are live and that nothing else
        // uses `cx` during this call.
        let (rpc, cx) = unsafe { (&*rpc, &mut *active.cx) };
        let outcome = rpc.service_call_binary(interface, method, request, fuel_budget, cx);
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

fn with_sim_ref<R>(f: impl FnOnce(&dyn SimV7Host, u32) -> R) -> Result<R, Box<EvalAltResult>> {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let active = borrow
            .as_ref()
            .ok_or_else(|| rhai_err("sim ABI v7 host unavailable outside a hook call"))?;
        let (ptr, mod_index) = active
            .sim_v7
            .ok_or_else(|| rhai_err("sim ABI v7 host not attached for this hook call"))?;
        // SAFETY: `BridgeGuard` guarantees `ptr` is live on the caller's stack.
        Ok(f(unsafe { &*ptr }, mod_index))
    })
}

fn with_sim_mut<R>(f: impl FnOnce(&mut dyn SimV7Host, u32) -> R) -> Result<R, Box<EvalAltResult>> {
    ACTIVE.with(|slot| {
        let borrow = slot.borrow();
        let active = borrow
            .as_ref()
            .ok_or_else(|| rhai_err("sim ABI v7 host unavailable outside a hook call"))?;
        let (ptr, mod_index) = active
            .sim_v7
            .ok_or_else(|| rhai_err("sim ABI v7 host not attached for this hook call"))?;
        // SAFETY: `BridgeGuard` guarantees exclusive stack-frame access to `ptr`.
        Ok(f(unsafe { &mut *ptr }, mod_index))
    })
}

pub(crate) fn u32_arg(v: i64, name: &str) -> Result<u32, Box<EvalAltResult>> {
    u32::try_from(v).map_err(|_| rhai_err(format!("{name} must fit in u32")))
}

fn u16_arg(v: i64, name: &str) -> Result<u16, Box<EvalAltResult>> {
    u16::try_from(v).map_err(|_| rhai_err(format!("{name} must fit in u16")))
}

pub(crate) fn host_list_active_combatants() -> Result<Array, Box<EvalAltResult>> {
    with_sim_ref(|host, _| {
        let mut entries = Vec::new();
        host.list_active_combatants(&mut entries);
        entries
            .into_iter()
            .map(|e| {
                let mut m = Map::new();
                m.insert("entity_id".into(), Dynamic::from(i64::from(e.entity_id)));
                m.insert("side_flags".into(), Dynamic::from(i64::from(e.side_flags)));
                m.insert("faction".into(), Dynamic::from(i64::from(e.faction)));
                Dynamic::from_map(m)
            })
            .collect()
    })
}

pub(crate) fn host_read_actor_summary(entity_id: i64) -> Result<Dynamic, Box<EvalAltResult>> {
    let id = u32_arg(entity_id, "entity_id")?;
    with_sim_ref(|host, _| match host.read_actor_summary(id) {
        Some(s) => {
            let mut m = Map::new();
            m.insert("entity_id".into(), Dynamic::from(i64::from(s.entity_id)));
            m.insert("target_id".into(), Dynamic::from(i64::from(s.target_id)));
            m.insert("hp".into(), Dynamic::from(i64::from(s.hp)));
            m.insert("max_hp".into(), Dynamic::from(i64::from(s.max_hp)));
            m.insert("fp".into(), Dynamic::from(i64::from(s.fp)));
            m.insert("max_fp".into(), Dynamic::from(i64::from(s.max_fp)));
            m.insert(
                "actor_flags".into(),
                Dynamic::from(i64::from(s.actor_flags)),
            );
            m.insert("cc_flags".into(), Dynamic::from(i64::from(s.cc_flags)));
            m.insert("life".into(), Dynamic::from(i64::from(s.life)));
            m.insert("faction".into(), Dynamic::from(i64::from(s.faction)));
            m.insert(
                "script_queue_len".into(),
                Dynamic::from(i64::from(s.script_queue_len)),
            );
            m.insert(
                "x".into(),
                Dynamic::from(f32::from_bits(canon_f32(s.pos_m[0]))),
            );
            m.insert(
                "y".into(),
                Dynamic::from(f32::from_bits(canon_f32(s.pos_m[1]))),
            );
            m.insert(
                "z".into(),
                Dynamic::from(f32::from_bits(canon_f32(s.pos_m[2]))),
            );
            m.insert(
                "yaw_deg".into(),
                Dynamic::from(f32::from_bits(canon_f32(s.yaw_deg))),
            );
            Dynamic::from_map(m)
        }
        None => Dynamic::UNIT,
    })
}

pub(crate) fn host_read_combat_sheet(entity_id: i64) -> Result<Dynamic, Box<EvalAltResult>> {
    let id = u32_arg(entity_id, "entity_id")?;
    with_sim_ref(|host, _| match host.read_combat_sheet(id) {
        Some(s) => {
            let mut m = Map::new();
            m.insert("defense".into(), Dynamic::from(i64::from(s.defense)));
            m.insert("bab".into(), Dynamic::from(i64::from(s.bab)));
            m.insert(
                "shield_remaining".into(),
                Dynamic::from(i64::from(s.shield_remaining)),
            );
            m.insert(
                "level_total".into(),
                Dynamic::from(i64::from(s.level_total)),
            );
            m.insert("size".into(), Dynamic::from(i64::from(s.size)));
            m.insert("fort".into(), Dynamic::from(i64::from(s.saves[0])));
            m.insert("reflex".into(), Dynamic::from(i64::from(s.saves[1])));
            m.insert("will".into(), Dynamic::from(i64::from(s.saves[2])));
            m.insert("str".into(), Dynamic::from(i64::from(s.abilities[0])));
            m.insert("dex".into(), Dynamic::from(i64::from(s.abilities[1])));
            m.insert("con".into(), Dynamic::from(i64::from(s.abilities[2])));
            m.insert("int".into(), Dynamic::from(i64::from(s.abilities[3])));
            m.insert("wis".into(), Dynamic::from(i64::from(s.abilities[4])));
            m.insert("cha".into(), Dynamic::from(i64::from(s.abilities[5])));
            m.insert(
                "sheet_flags".into(),
                Dynamic::from(i64::from(s.sheet_flags)),
            );
            m.insert("tsl_form".into(), Dynamic::from(i64::from(s.tsl_form)));
            Dynamic::from_map(m)
        }
        None => Dynamic::UNIT,
    })
}

pub(crate) fn host_has_feat(entity_id: i64, feat_row: i64) -> Result<bool, Box<EvalAltResult>> {
    let id = u32_arg(entity_id, "entity_id")?;
    let row = u16_arg(feat_row, "feat_row")?;
    with_sim_ref(|host, _| host.has_feat(id, row).unwrap_or(false))
}

pub(crate) fn host_has_power(entity_id: i64, spell_row: i64) -> Result<bool, Box<EvalAltResult>> {
    let id = u32_arg(entity_id, "entity_id")?;
    let row = u16_arg(spell_row, "spell_row")?;
    with_sim_ref(|host, _| host.has_power(id, row).unwrap_or(false))
}

pub(crate) fn host_check_relation(a: i64, b: i64) -> Result<i64, Box<EvalAltResult>> {
    let a = u32_arg(a, "a")?;
    let b = u32_arg(b, "b")?;
    with_sim_ref(|host, _| i64::from(host.check_relation(a, b).unwrap_or(-1)))
}

pub(crate) fn host_has_los(a: i64, b: i64) -> Result<bool, Box<EvalAltResult>> {
    let a = u32_arg(a, "a")?;
    let b = u32_arg(b, "b")?;
    with_sim_ref(|host, _| host.has_los(a, b).unwrap_or(false))
}

pub(crate) fn host_distance_m(a: i64, b: i64) -> Result<f32, Box<EvalAltResult>> {
    let a = u32_arg(a, "a")?;
    let b = u32_arg(b, "b")?;
    with_sim_ref(|host, _| {
        host.distance_m(a, b)
            .map(|d| f32::from_bits(canon_f32(d)))
            .unwrap_or(-1.0)
    })
}

pub(crate) fn host_read_script_queue_head(entity_id: i64) -> Result<Dynamic, Box<EvalAltResult>> {
    let id = u32_arg(entity_id, "entity_id")?;
    with_sim_ref(|host, _| match host.read_script_queue_head(id) {
        Some(head) => {
            let mut m = Map::new();
            m.insert("kind".into(), Dynamic::from(i64::from(head.kind)));
            m.insert("target_id".into(), Dynamic::from(i64::from(head.target_id)));
            m.insert(
                "spell_or_feat_row".into(),
                Dynamic::from(i64::from(head.spell_or_feat_row)),
            );
            m.insert("queue_len".into(), Dynamic::from(i64::from(head.queue_len)));
            m.insert("flags".into(), Dynamic::from(i64::from(head.flags)));
            Dynamic::from_map(m)
        }
        None => Dynamic::UNIT,
    })
}

pub(crate) fn host_read_mod_setting(key: &str) -> Result<Dynamic, Box<EvalAltResult>> {
    with_sim_ref(
        |host, mod_index| match host.read_mod_setting(mod_index, key) {
            Some(SimSettingValue::Bool(b)) => Dynamic::from(b),
            Some(SimSettingValue::Int(i)) => Dynamic::from(i64::from(i)),
            Some(SimSettingValue::Float(bits)) => Dynamic::from(f32::from_bits(bits)),
            Some(SimSettingValue::String(s)) => Dynamic::from(s),
            Some(SimSettingValue::Choice { value, .. }) => Dynamic::from(value),
            None => Dynamic::UNIT,
        },
    )
}

fn emit_rhai_cmd(cmd: ValidatedSimCmd) -> Result<(), Box<EvalAltResult>> {
    let res = with_sim_mut(|host, mod_index| host.emit_sim_cmd(mod_index, cmd))?;
    res.map_err(|code| rhai_err(format!("emit_sim_cmd failed with code {code}")))
}

pub(crate) fn host_request_pause(reason_tag: i64) -> Result<(), Box<EvalAltResult>> {
    let tag = u16_arg(reason_tag, "reason_tag")?;
    emit_rhai_cmd(ValidatedSimCmd::RequestPause(mod_abi::SimCmdRequestPause {
        kind: mod_abi::sim_cmd::REQUEST_PAUSE,
        flags: 0,
        reason_tag: tag,
        caller_seat: 0,
        pad: 0,
    }))
}

pub(crate) fn host_emit_combat_log(
    category: i64,
    actor: i64,
    target: i64,
    strref_or_key: i64,
) -> Result<(), Box<EvalAltResult>> {
    let category = u16_arg(category, "category")?;
    let actor = u32_arg(actor, "actor")?;
    let target = u32_arg(target, "target")?;
    let strref_or_key = u32_arg(strref_or_key, "strref_or_key")?;
    emit_rhai_cmd(ValidatedSimCmd::EmitCombatLog(
        mod_abi::SimCmdEmitCombatLog {
            kind: mod_abi::sim_cmd::EMIT_COMBAT_LOG,
            flags: 0,
            actor,
            target,
            strref_or_key,
            category,
            pad: 0,
            args: [0; 6],
        },
    ))
}

pub(crate) fn host_emit_floating_feedback(
    entity: i64,
    kind: i64,
    value: i64,
    strref_or_key: i64,
) -> Result<(), Box<EvalAltResult>> {
    let entity = u32_arg(entity, "entity")?;
    let feedback_kind = u16_arg(kind, "kind")?;
    let value = i32::try_from(value).map_err(|_| rhai_err("value must fit in i32"))?;
    let strref_or_key = u32_arg(strref_or_key, "strref_or_key")?;
    emit_rhai_cmd(ValidatedSimCmd::EmitFloatingFeedback(
        mod_abi::SimCmdEmitFloatingFeedback {
            kind: mod_abi::sim_cmd::EMIT_FLOATING_FEEDBACK,
            flags: 0,
            entity,
            strref_or_key,
            value,
            feedback_kind,
            pad: 0,
        },
    ))
}

pub(crate) fn host_fire_script_event(
    actor: i64,
    event_kind: i64,
    user_event_number: i64,
) -> Result<(), Box<EvalAltResult>> {
    let actor = u32_arg(actor, "actor")?;
    let event_kind = u16_arg(event_kind, "event_kind")?;
    let user_event_number = i32::try_from(user_event_number)
        .map_err(|_| rhai_err("user_event_number must fit in i32"))?;
    emit_rhai_cmd(ValidatedSimCmd::FireScriptEvent(
        mod_abi::SimCmdFireScriptEvent {
            kind: mod_abi::sim_cmd::FIRE_SCRIPT_EVENT,
            flags: 0,
            actor,
            event_kind,
            user_event_number,
            other: mod_abi::NO_ID,
            ..Default::default()
        },
    ))
}

pub(crate) fn host_set_fighter_target(actor: i64, target: i64) -> Result<(), Box<EvalAltResult>> {
    let actor = u32_arg(actor, "actor")?;
    let target = u32_arg(target, "target")?;
    emit_rhai_cmd(ValidatedSimCmd::SetFighterTarget(
        mod_abi::SimCmdSetFighterTarget {
            kind: mod_abi::sim_cmd::SET_FIGHTER_TARGET,
            flags: 0,
            actor,
            target,
        },
    ))
}
