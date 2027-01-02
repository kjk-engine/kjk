//! The functions of `kjk.store@1` and `kjk.interop@1` that a module can import
//! (`mod_abi::interop`). Those of campaign tables are in `campaign`.
//!
//! A hook that runs only on the host has a `ColdCx`, which undoes everything when the call
//! fails. `kjk_on_event`, `kjk_on_save_upgrade`, `kjk_service_call`, `kjk_system_tick`,
//! `kjk_on_time_advance` and `kjk_price_quote` get theirs from the caller (`ColdCall`). `kjk_on_action`, `kjk_combat_tick` and `kjk_on_mode_change` ask their
//! host for one (`SimV7Host::with_cold`).

use mod_abi::interop::{
    FUEL_CHANGE, FUEL_READ, FUEL_SERVICE, IMPORT_COMP_GET, IMPORT_COMP_REMOVE, IMPORT_COMP_SET,
    IMPORT_EMIT_EVENT, IMPORT_EMIT_NOTICE, IMPORT_ENTITY_OF, IMPORT_KV_GET,
    IMPORT_KV_READ_EXPORTED, IMPORT_KV_REMOVE, IMPORT_KV_SET, IMPORT_PERMANENT_ID, IMPORT_RNG_U32,
    IMPORT_SERVICE_CALL, IMPORT_SERVICE_HAS, INTEROP_MODULE, MOST_VALUE_BYTES, SCOPE_EVERYBODY,
    SCOPE_HOST, SERVICE_STATUS, STORE_MODULE, Value,
};
use mod_abi::wasm::{
    MAX_MOD_NOTICE_PAYLOAD, MAX_SERVICE_PAYLOAD_BYTES, NOTICE_SEAT_BROADCAST,
    RPC_ERR_INVALID_BUFFER, RPC_ERR_UNKNOWN_SERVICE, SIM_ERR_INVALID_CMD, SIM_ERR_INVALID_PTR,
    SIM_ERR_LIMIT, SIM_ERR_NOT_FOUND, SIM_ERR_PERMISSION, SIM_ERR_UNAVAILABLE,
};
use mod_abi::{MAX_VAR_COMPONENT_BYTES, NO_ID};
use sim_core::cold_cx::{
    ColdCx, KvError, KvSync, KvValue, MAX_EVENT_PAYLOAD_BYTES, MAX_EVENT_TOPIC_BYTES,
    MAX_KV_KEY_BYTES,
};
use sim_core::{SimId, UniverseId};
use wasmparser::ValType;
use wasmtime::{Caller, Linker, Store};

use crate::guest::Limits;
use crate::sim_v7::{checked_range, consume_host_fuel, guest_memory};

/// The most bytes of the name of a mod or of an interface.
const MOST_NAME_BYTES: usize = 128;

/// The context of the running call. It is in the store's data only while the call runs.
pub(crate) struct ColdCall {
    cx: *mut ColdCx<'static>,
    mod_index: u32,
}

// SAFETY: `ColdGuard` puts a `ColdCall` into the store right before a call and takes it out
// again before the call returns or unwinds, so the pointer never outlives the call.
unsafe impl Send for ColdCall {}

/// Takes the context out of the store again when it is dropped.
pub(crate) struct ColdGuard<'a>(pub(crate) &'a mut Store<Limits>);

impl<'a> ColdGuard<'a> {
    /// # Safety
    /// The guard must be dropped before `cx` is used again.
    pub(crate) unsafe fn enter(
        store: &'a mut Store<Limits>,
        mod_index: u32,
        cx: &mut ColdCx<'_>,
    ) -> Self {
        let cx = (cx as *mut ColdCx<'_>).cast::<ColdCx<'static>>();
        store.data_mut().cold = Some(ColdCall { cx, mod_index });
        Self(store)
    }
}

impl Drop for ColdGuard<'_> {
    fn drop(&mut self) {
        self.0.data_mut().cold = None;
    }
}

/// Runs `f` with the context of the running call. `None` in a hook that has none.
pub(crate) fn with_cx<R>(
    caller: &mut Caller<'_, Limits>,
    f: impl FnOnce(&mut ColdCx<'_>) -> R,
) -> Option<R> {
    if let Some(call) = &caller.data().cold {
        // SAFETY: a `ColdCall` is in the store only while its `ColdGuard` lives, and nothing
        // else uses the context meanwhile.
        return Some(f(unsafe { &mut *call.cx }));
    }
    let state = caller.data_mut().sim_v7.as_mut()?;
    let mod_index = state.mod_index;
    // SAFETY: `sim_v7` is in the store only while its guard lives.
    let host = unsafe { state.host_mut() };
    let (mut f, mut out) = (Some(f), None);
    host.with_cold(mod_index, &mut |cx| {
        if let Some(f) = f.take() {
            out = Some(f(cx));
        }
    });
    out
}

/// The `len` bytes at `ptr` in the guest's memory, at most `most`.
pub(crate) fn read(
    caller: &mut Caller<'_, Limits>,
    ptr: i32,
    len: i32,
    most: usize,
) -> Result<Vec<u8>, i32> {
    let len = usize::try_from(len).map_err(|_| SIM_ERR_INVALID_PTR)?;
    if len > most {
        return Err(SIM_ERR_LIMIT);
    }
    let memory = guest_memory(caller).ok_or(SIM_ERR_INVALID_PTR)?;
    let data = memory.data(&*caller);
    let range = checked_range(data.len(), ptr, len).ok_or(SIM_ERR_INVALID_PTR)?;
    Ok(data[range].to_vec())
}

/// The text of `len` bytes at `ptr`.
pub(crate) fn text(
    caller: &mut Caller<'_, Limits>,
    ptr: i32,
    len: i32,
    most: usize,
) -> Result<String, i32> {
    String::from_utf8(read(caller, ptr, len, most)?).map_err(|_| SIM_ERR_INVALID_CMD)
}

/// Writes `bytes` at `ptr`, where the guest has room for `cap` bytes. Gives their length.
pub(crate) fn write(
    caller: &mut Caller<'_, Limits>,
    ptr: i32,
    cap: i32,
    bytes: &[u8],
) -> Result<i32, i32> {
    let cap = usize::try_from(cap).map_err(|_| SIM_ERR_INVALID_PTR)?;
    if bytes.len() > cap {
        return Err(SIM_ERR_LIMIT);
    }
    let memory = guest_memory(caller).ok_or(SIM_ERR_INVALID_PTR)?;
    let data = memory.data_mut(caller);
    let range = checked_range(data.len(), ptr, bytes.len()).ok_or(SIM_ERR_INVALID_PTR)?;
    data[range].copy_from_slice(bytes);
    Ok(bytes.len() as i32)
}

fn scope(scope: i32) -> Result<KvSync, i32> {
    match scope as u32 {
        SCOPE_HOST => Ok(KvSync::AuthorityOnly),
        SCOPE_EVERYBODY => Ok(KvSync::AllPeers),
        _ => Err(SIM_ERR_INVALID_CMD),
    }
}

/// The number that a guest gets for an error of the store.
fn number_of(error: &KvError) -> i32 {
    match error {
        KvError::ReadOnlyContext => SIM_ERR_PERMISSION,
        KvError::EmptyKey | KvError::NonCanonicalFloat => SIM_ERR_INVALID_CMD,
        _ => SIM_ERR_LIMIT,
    }
}

pub(crate) fn encoded(value: &KvValue) -> Result<Vec<u8>, i32> {
    let value = match value {
        KvValue::Bool(value) => Value::Bool(*value),
        KvValue::Int(value) => Value::Int(*value),
        KvValue::Float(bits) => Value::Float(f32::from_bits(*bits)),
        KvValue::Str(value) => Value::Text(value),
        KvValue::Bytes(value) => Value::Bytes(value),
    };
    let mut out = [0; MOST_VALUE_BYTES];
    let length = value.encode(&mut out).ok_or(SIM_ERR_LIMIT)?;
    Ok(out[..length].to_vec())
}

pub(crate) fn decoded(bytes: &[u8]) -> Result<KvValue, i32> {
    Ok(match Value::decode(bytes).ok_or(SIM_ERR_INVALID_CMD)? {
        Value::Bool(value) => KvValue::Bool(value),
        Value::Int(value) => KvValue::Int(value),
        Value::Float(value) => KvValue::float(value),
        Value::Text(value) => KvValue::Str(value.to_owned()),
        Value::Bytes(value) => KvValue::Bytes(value.to_vec()),
    })
}

/// Runs what a function does after it has paid for it. An error becomes its number.
pub(crate) fn answer(
    caller: &mut Caller<'_, Limits>,
    fuel: u64,
    run: impl FnOnce(&mut Caller<'_, Limits>) -> Result<i32, i32>,
) -> wasmtime::Result<i32> {
    consume_host_fuel(caller, fuel)?;
    Ok(run(caller).unwrap_or_else(|error| error))
}

/// What a function that changes something answers when the change was refused. The only reasons
/// besides a service that may only read are values outside of their limits.
pub(crate) fn refused(cx_is_read_only: bool) -> i32 {
    if cx_is_read_only {
        SIM_ERR_PERMISSION
    } else {
        SIM_ERR_LIMIT
    }
}

fn component(index: i32) -> Result<u16, i32> {
    u16::try_from(index).map_err(|_| SIM_ERR_INVALID_CMD)
}

const I: ValType = ValType::I32;
const L: ValType = ValType::I64;

/// Every function of this file with its parameters. All of them give an `i32`.
pub(crate) const IMPORTS: [(&str, &str, &[ValType]); 14] = [
    (STORE_MODULE, IMPORT_KV_GET, &[I; 5]),
    (STORE_MODULE, IMPORT_KV_SET, &[I; 5]),
    (STORE_MODULE, IMPORT_KV_REMOVE, &[I; 3]),
    (STORE_MODULE, IMPORT_KV_READ_EXPORTED, &[I; 7]),
    (STORE_MODULE, IMPORT_COMP_GET, &[I; 4]),
    (STORE_MODULE, IMPORT_COMP_SET, &[I; 4]),
    (STORE_MODULE, IMPORT_COMP_REMOVE, &[I; 2]),
    (STORE_MODULE, IMPORT_RNG_U32, &[I; 1]),
    (INTEROP_MODULE, IMPORT_SERVICE_HAS, &[I; 2]),
    (INTEROP_MODULE, IMPORT_SERVICE_CALL, &[I; 7]),
    (INTEROP_MODULE, IMPORT_EMIT_EVENT, &[I; 6]),
    (INTEROP_MODULE, IMPORT_EMIT_NOTICE, &[I; 4]),
    (INTEROP_MODULE, IMPORT_PERMANENT_ID, &[I; 2]),
    (INTEROP_MODULE, IMPORT_ENTITY_OF, &[L, I]),
];

pub(crate) type C<'a> = Caller<'a, Limits>;

/// Gives the functions to every module that imports them.
pub(crate) fn register(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    store(linker)?;
    interop(linker)
}

fn store(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_KV_GET,
        |mut caller: C<'_>, sync: i32, key: i32, key_len: i32, out: i32, cap: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let sync = scope(sync)?;
                let key = text(caller, key, key_len, MAX_KV_KEY_BYTES)?;
                let value = with_cx(caller, |cx| cx.kv_get(sync, &key).map(encoded))
                    .ok_or(SIM_ERR_UNAVAILABLE)?
                    .ok_or(SIM_ERR_NOT_FOUND)??;
                write(caller, out, cap, &value)
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_KV_SET,
        |mut caller: C<'_>, sync: i32, key: i32, key_len: i32, value: i32, len: i32| {
            answer(&mut caller, FUEL_CHANGE, |caller| {
                let sync = scope(sync)?;
                let key = text(caller, key, key_len, MAX_KV_KEY_BYTES)?;
                let value = decoded(&read(caller, value, len, MOST_VALUE_BYTES)?)?;
                with_cx(caller, |cx| cx.kv_set(sync, &key, value))
                    .ok_or(SIM_ERR_UNAVAILABLE)?
                    .map_err(|error| number_of(&error))?;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_KV_REMOVE,
        |mut caller: C<'_>, sync: i32, key: i32, key_len: i32| {
            answer(&mut caller, FUEL_CHANGE, |caller| {
                let sync = scope(sync)?;
                let key = text(caller, key, key_len, MAX_KV_KEY_BYTES)?;
                let was_there = with_cx(caller, |cx| cx.kv_remove(sync, &key))
                    .ok_or(SIM_ERR_UNAVAILABLE)?
                    .map_err(|error| number_of(&error))?;
                Ok(i32::from(was_there))
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_KV_READ_EXPORTED,
        |mut caller: C<'_>,
         sync: i32,
         of: i32,
         of_len: i32,
         key: i32,
         key_len: i32,
         out: i32,
         cap: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let sync = scope(sync)?;
                let of = text(caller, of, of_len, MOST_NAME_BYTES)?;
                let key = text(caller, key, key_len, MAX_KV_KEY_BYTES)?;
                let value = with_cx(caller, |cx| {
                    cx.kv_read_exported(&of, sync, &key).map(encoded)
                })
                .ok_or(SIM_ERR_UNAVAILABLE)?
                .ok_or(SIM_ERR_NOT_FOUND)??;
                write(caller, out, cap, &value)
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_COMP_GET,
        |mut caller: C<'_>, index: i32, entity: i32, out: i32, cap: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let index = component(index)?;
                let row = with_cx(caller, |cx| {
                    cx.comp_get(index, SimId(entity as u32)).map(<[u8]>::to_vec)
                })
                .ok_or(SIM_ERR_UNAVAILABLE)?
                .ok_or(SIM_ERR_NOT_FOUND)?;
                write(caller, out, cap, &row)
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_COMP_SET,
        |mut caller: C<'_>, index: i32, entity: i32, row: i32, len: i32| {
            answer(&mut caller, FUEL_CHANGE, |caller| {
                let index = component(index)?;
                let row = read(caller, row, len, MAX_VAR_COMPONENT_BYTES)?;
                with_cx(caller, |cx| {
                    let read_only = cx.is_read_only();
                    cx.comp_set(index, SimId(entity as u32), row)
                        .map_err(|_| refused(read_only))
                })
                .ok_or(SIM_ERR_UNAVAILABLE)??;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_COMP_REMOVE,
        |mut caller: C<'_>, index: i32, entity: i32| {
            answer(&mut caller, FUEL_CHANGE, |caller| {
                let index = component(index)?;
                let was_there = with_cx(caller, |cx| {
                    cx.comp_remove(index, SimId(entity as u32))
                        .map_err(|_| SIM_ERR_PERMISSION)
                })
                .ok_or(SIM_ERR_UNAVAILABLE)??;
                Ok(i32::from(was_there))
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_RNG_U32,
        |mut caller: C<'_>, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let number = with_cx(caller, |cx| cx.rng_u32())
                    .ok_or(SIM_ERR_UNAVAILABLE)?
                    .map_err(|error| number_of(&error))?;
                write(caller, out, 4, &number.to_le_bytes())?;
                Ok(0)
            })
        },
    )?;
    Ok(())
}

fn interop(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        INTEROP_MODULE,
        IMPORT_SERVICE_HAS,
        |mut caller: C<'_>, interface: i32, len: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let interface = text(caller, interface, len, MOST_NAME_BYTES)?;
                let hub = caller.data().hub.as_ref();
                Ok(i32::from(
                    hub.is_some_and(|hub| hub.has_service(&interface)),
                ))
            })
        },
    )?;
    linker.func_wrap(
        INTEROP_MODULE,
        IMPORT_SERVICE_CALL,
        |mut caller: C<'_>,
         interface: i32,
         interface_len: i32,
         method: i32,
         request: i32,
         request_len: i32,
         out: i32,
         cap: i32| {
            answer(&mut caller, FUEL_SERVICE, |caller| {
                let wrong = |_| RPC_ERR_INVALID_BUFFER;
                let interface =
                    text(caller, interface, interface_len, MOST_NAME_BYTES).map_err(wrong)?;
                let request =
                    read(caller, request, request_len, MAX_SERVICE_PAYLOAD_BYTES).map_err(wrong)?;
                let data = caller.data();
                let hub = data.hub.clone().ok_or(RPC_ERR_UNKNOWN_SERVICE)?;
                let mod_index = (data.cold.as_ref().map(|call| call.mod_index))
                    .or(data.sim_v7.as_ref().map(|state| state.mod_index))
                    .ok_or(RPC_ERR_UNKNOWN_SERVICE)?;
                let mut fuel = caller.get_fuel().unwrap_or(0);
                let outcome = with_cx(caller, |cx| {
                    hub.call_in(
                        mod_index,
                        &mut fuel,
                        &interface,
                        method as u32,
                        &request,
                        cx,
                    )
                })
                .ok_or(RPC_ERR_UNKNOWN_SERVICE)?;
                let _ = caller.set_fuel(fuel);
                match outcome.status {
                    0 => write(caller, out, cap, &outcome.payload).map_err(wrong),
                    status if status < 0 => Err(status),
                    status => Err(SERVICE_STATUS.saturating_add(status).saturating_neg()),
                }
            })
        },
    )?;
    linker.func_wrap(
        INTEROP_MODULE,
        IMPORT_EMIT_EVENT,
        |mut caller: C<'_>,
         topic: i32,
         topic_len: i32,
         payload: i32,
         payload_len: i32,
         first: i32,
         second: i32| {
            answer(&mut caller, FUEL_CHANGE, |caller| {
                let topic = text(caller, topic, topic_len, MAX_EVENT_TOPIC_BYTES)?;
                let payload = read(caller, payload, payload_len, MAX_EVENT_PAYLOAD_BYTES)?;
                let actors =
                    [first, second].map(|id| (id as u32 != NO_ID).then_some(SimId(id as u32)));
                with_cx(caller, |cx| {
                    let (read_only, moment) = (cx.is_read_only(), cx.moment());
                    cx.emit_event_in(moment.tick, moment.cell, actors, topic, payload)
                        .map_err(|_| refused(read_only))
                })
                .ok_or(SIM_ERR_UNAVAILABLE)??;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        INTEROP_MODULE,
        IMPORT_EMIT_NOTICE,
        |mut caller: C<'_>, seat: i32, tag: i32, payload: i32, payload_len: i32| {
            answer(&mut caller, FUEL_CHANGE, |caller| {
                let seat = u8::try_from(seat).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let seat = (seat != NOTICE_SEAT_BROADCAST).then_some(seat);
                let tag = u16::try_from(tag).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let payload = read(caller, payload, payload_len, MAX_MOD_NOTICE_PAYLOAD)?;
                with_cx(caller, |cx| {
                    cx.emit_notice(seat, tag, payload)
                        .map_err(|_| SIM_ERR_PERMISSION)
                })
                .ok_or(SIM_ERR_UNAVAILABLE)??;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        INTEROP_MODULE,
        IMPORT_PERMANENT_ID,
        |mut caller: C<'_>, id: i32, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let permanent = UniverseId::of(SimId(id as u32));
                permanent.entity().ok_or(SIM_ERR_NOT_FOUND)?;
                write(caller, out, 8, &permanent.0.to_le_bytes())?;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        INTEROP_MODULE,
        IMPORT_ENTITY_OF,
        |mut caller: C<'_>, permanent: i64, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let id = UniverseId(permanent as u64).entity();
                let SimId(id) = id.ok_or(SIM_ERR_NOT_FOUND)?;
                write(caller, out, 4, &id.to_le_bytes())?;
                Ok(0)
            })
        },
    )?;
    Ok(())
}
