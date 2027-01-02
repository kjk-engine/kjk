//! Sim ABI v7 `"kjk_sim"` WASM hostcall registration and `SimCmd` decoding (PR 5.2).
//!
//! Every hostcall:
//! - charges deterministic fuel (`FUEL_SIM_QUERY`, `FUEL_SIM_SHEET_QUERY`,
//!   `FUEL_SIM_LOS_QUERY`, `FUEL_SIM_CMD`), trapping with `Trap::OutOfFuel` when
//!   fuel is exhausted;
//! - validates guest pointers strictly inside linear memory without overflow;
//! - enforces `MAX_SIM_CMDS_PER_TICK` and pause-safety rules on `emit_sim_cmd`.

use std::mem::size_of;

use mod_abi::wasm::{
    EXPORT_MEMORY, FUEL_SIM_CMD, FUEL_SIM_LOS_QUERY, FUEL_SIM_QUERY, FUEL_SIM_SHEET_QUERY,
    IMPORT_CHECK_RELATION, IMPORT_DISTANCE_M, IMPORT_EMIT_SIM_CMD, IMPORT_HAS_FEAT, IMPORT_HAS_LOS,
    IMPORT_HAS_POWER, IMPORT_HAS_SEEN, IMPORT_LIST_ACTIVE_COMBATANTS,
    IMPORT_LIST_ACTIVE_COMBATANTS_FROM, IMPORT_MAY_COMMAND, IMPORT_QUERY_INVENTORY_CONSUMABLES,
    IMPORT_QUERY_ROUND_ANIM, IMPORT_READ_ACTOR_SUMMARY, IMPORT_READ_COMBAT_SHEET,
    IMPORT_READ_COMPONENT, IMPORT_READ_MOD_SETTING, IMPORT_READ_SCRIPT_QUEUE_HEAD,
    IMPORT_RNG_NEXT_U32, IMPORT_WRITE_COMPONENT, MAX_MOD_NOTICE_PAYLOAD, MAX_SIM_CMDS_PER_TICK,
    SIM_ERR_INVALID_CMD, SIM_ERR_INVALID_PTR, SIM_ERR_LIMIT, SIM_ERR_NOT_FOUND,
    SIM_ERR_PAUSED_FORBIDDEN, SIM_ERR_UNAVAILABLE, SIM_IMPORT_MODULE,
};
use mod_abi::{
    CombatantEntry, ConsumableEntry, ModSettingHeader, SimCmdAdvanceScriptAction,
    SimCmdApplyTempRoundMod, SimCmdCancelNavGoal, SimCmdDealCombatBlow, SimCmdEmitCombatLog,
    SimCmdEmitFloatingFeedback, SimCmdEmitModNotice, SimCmdFireScriptEvent, SimCmdForceLeap,
    SimCmdLayMine, SimCmdPlayCombatExchange, SimCmdRequestPause, SimCmdSetCombatUntil,
    SimCmdSetFighterTarget, SimCmdSetNavGoal, SimCmdStartCastPower, SimCmdSwitchWeaponSet,
    SimCmdUseConsumable, pause_flags, sim_cmd,
};
use sim_core::cold_cx::canon_f32;
use sim_core::hooks::{SimV7Host, ValidatedSimCmd};
use wasmtime::{Caller, Extern, Linker, Memory, Trap};

use crate::flat::{Put, Take};
use crate::guest::Limits;

/// Maximum UTF-8 bytes accepted for a mod setting key in `read_mod_setting`.
const MAX_SETTING_KEY_BYTES: usize = 128;

/// Charges deterministic fuel from the running store, trapping with
/// `Trap::OutOfFuel` if the call has insufficient fuel remaining.
pub(crate) fn consume_host_fuel(
    caller: &mut Caller<'_, Limits>,
    cost: u64,
) -> wasmtime::Result<()> {
    let rem = caller.get_fuel().unwrap_or(0);
    if rem < cost {
        let _ = caller.set_fuel(0);
        return Err(wasmtime::Error::new(Trap::OutOfFuel));
    }
    caller.set_fuel(rem - cost)
}

pub(crate) fn guest_memory(caller: &mut Caller<'_, Limits>) -> Option<Memory> {
    match caller.get_export(EXPORT_MEMORY) {
        Some(Extern::Memory(mem)) => Some(mem),
        _ => None,
    }
}

pub(crate) fn checked_range(
    mem_len: usize,
    ptr: i32,
    len: usize,
) -> Option<std::ops::Range<usize>> {
    let start = usize::try_from(ptr).ok()?;
    let end = start.checked_add(len)?;
    (end <= mem_len).then_some(start..end)
}

fn write_put<T: Put>(caller: &mut Caller<'_, Limits>, ptr: i32, val: &T) -> Result<i32, i32> {
    let Some(mem) = guest_memory(caller) else {
        return Err(SIM_ERR_INVALID_PTR);
    };
    let size = val.size();
    let data = mem.data_mut(caller);
    let Some(range) = checked_range(data.len(), ptr, size) else {
        return Err(SIM_ERR_INVALID_PTR);
    };
    data[range.clone()].fill(0);
    val.put(&mut data[range]);
    Ok(size as i32)
}

fn with_host<R>(
    caller: &mut Caller<'_, Limits>,
    f: impl FnOnce(u32, &mut dyn SimV7Host) -> R,
) -> Option<R> {
    let state = caller.data_mut().sim_v7.as_mut()?;
    let mod_index = state.mod_index;
    // SAFETY: `sim_v7` is only `Some` inside the lexical scope of a synchronous
    // `Guest::call_*` frame whose RAII guard clears it on return/unwind.
    let host = unsafe { state.host_mut() };
    Some(f(mod_index, host))
}

/// Decodes a raw `emit_sim_cmd` guest buffer into a [`ValidatedSimCmd`].
pub(crate) fn decode_sim_cmd(bytes: &[u8]) -> Result<ValidatedSimCmd, i32> {
    if bytes.len() < 4 {
        return Err(SIM_ERR_INVALID_CMD);
    }
    let kind = u16::take(&bytes[0..2]);
    let check_len = |want: usize| -> Result<(), i32> {
        if bytes.len() == want {
            Ok(())
        } else {
            Err(SIM_ERR_INVALID_CMD)
        }
    };
    match kind {
        sim_cmd::DEAL_COMBAT_BLOW => {
            check_len(size_of::<SimCmdDealCombatBlow>())?;
            Ok(ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow::take(
                bytes,
            )))
        }
        sim_cmd::PLAY_COMBAT_EXCHANGE => {
            check_len(size_of::<SimCmdPlayCombatExchange>())?;
            Ok(ValidatedSimCmd::PlayCombatExchange(
                SimCmdPlayCombatExchange::take(bytes),
            ))
        }
        sim_cmd::START_CAST_POWER => {
            check_len(size_of::<SimCmdStartCastPower>())?;
            Ok(ValidatedSimCmd::StartCastPower(SimCmdStartCastPower::take(
                bytes,
            )))
        }
        sim_cmd::USE_CONSUMABLE => {
            check_len(size_of::<SimCmdUseConsumable>())?;
            Ok(ValidatedSimCmd::UseConsumable(SimCmdUseConsumable::take(
                bytes,
            )))
        }
        sim_cmd::SET_NAV_GOAL => {
            check_len(size_of::<SimCmdSetNavGoal>())?;
            Ok(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal::take(bytes)))
        }
        sim_cmd::CANCEL_NAV_GOAL => {
            check_len(size_of::<SimCmdCancelNavGoal>())?;
            Ok(ValidatedSimCmd::CancelNavGoal(SimCmdCancelNavGoal::take(
                bytes,
            )))
        }
        sim_cmd::FORCE_LEAP => {
            check_len(size_of::<SimCmdForceLeap>())?;
            Ok(ValidatedSimCmd::ForceLeap(SimCmdForceLeap::take(bytes)))
        }
        sim_cmd::ADVANCE_SCRIPT_ACTION => {
            check_len(size_of::<SimCmdAdvanceScriptAction>())?;
            Ok(ValidatedSimCmd::AdvanceScriptAction(
                SimCmdAdvanceScriptAction::take(bytes),
            ))
        }
        sim_cmd::FIRE_SCRIPT_EVENT => {
            check_len(size_of::<SimCmdFireScriptEvent>())?;
            Ok(ValidatedSimCmd::FireScriptEvent(
                SimCmdFireScriptEvent::take(bytes),
            ))
        }
        sim_cmd::SET_FIGHTER_TARGET => {
            check_len(size_of::<SimCmdSetFighterTarget>())?;
            Ok(ValidatedSimCmd::SetFighterTarget(
                SimCmdSetFighterTarget::take(bytes),
            ))
        }
        sim_cmd::SET_COMBAT_UNTIL => {
            check_len(size_of::<SimCmdSetCombatUntil>())?;
            Ok(ValidatedSimCmd::SetCombatUntil(SimCmdSetCombatUntil::take(
                bytes,
            )))
        }
        sim_cmd::SWITCH_WEAPON_SET => {
            check_len(size_of::<SimCmdSwitchWeaponSet>())?;
            Ok(ValidatedSimCmd::SwitchWeaponSet(
                SimCmdSwitchWeaponSet::take(bytes),
            ))
        }
        sim_cmd::APPLY_TEMP_ROUND_MOD => {
            check_len(size_of::<SimCmdApplyTempRoundMod>())?;
            Ok(ValidatedSimCmd::ApplyTempRoundMod(
                SimCmdApplyTempRoundMod::take(bytes),
            ))
        }
        sim_cmd::EMIT_COMBAT_LOG => {
            check_len(size_of::<SimCmdEmitCombatLog>())?;
            Ok(ValidatedSimCmd::EmitCombatLog(SimCmdEmitCombatLog::take(
                bytes,
            )))
        }
        sim_cmd::EMIT_FLOATING_FEEDBACK => {
            check_len(size_of::<SimCmdEmitFloatingFeedback>())?;
            Ok(ValidatedSimCmd::EmitFloatingFeedback(
                SimCmdEmitFloatingFeedback::take(bytes),
            ))
        }
        sim_cmd::REQUEST_PAUSE => {
            check_len(size_of::<SimCmdRequestPause>())?;
            let cmd = SimCmdRequestPause::take(bytes);
            if cmd.flags & (pause_flags::RESUME | pause_flags::FORCE) != 0 {
                return Err(SIM_ERR_INVALID_CMD);
            }
            Ok(ValidatedSimCmd::RequestPause(cmd))
        }
        sim_cmd::EMIT_MOD_NOTICE => {
            let hdr_size = size_of::<SimCmdEmitModNotice>();
            if bytes.len() < hdr_size {
                return Err(SIM_ERR_INVALID_CMD);
            }
            let header = SimCmdEmitModNotice::take(&bytes[..hdr_size]);
            let payload_len = usize::from(header.payload_len);
            if payload_len > MAX_MOD_NOTICE_PAYLOAD || bytes.len() < hdr_size + payload_len {
                return Err(SIM_ERR_INVALID_CMD);
            }
            Ok(ValidatedSimCmd::EmitModNotice {
                header,
                payload: bytes[hdr_size..hdr_size + payload_len].to_vec(),
            })
        }
        sim_cmd::LAY_MINE => {
            check_len(size_of::<SimCmdLayMine>())?;
            Ok(ValidatedSimCmd::LayMine(SimCmdLayMine::take(bytes)))
        }
        _ => Err(SIM_ERR_INVALID_CMD),
    }
}

/// Registers every `"kjk_sim"` ABI v7 import on `linker`.
pub(crate) fn register_sim_v7_imports(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_LIST_ACTIVE_COMBATANTS,
        |mut caller: Caller<'_, Limits>, out_ptr: i32, cap: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Ok(cap) = usize::try_from(cap) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let mut entries = Vec::new();
            let Some(()) = with_host(&mut caller, |_, host| {
                host.list_active_combatants(&mut entries);
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let count = entries.len().min(cap);
            if count == 0 {
                return Ok(0);
            }
            let Some(mem) = guest_memory(&mut caller) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let stride = size_of::<CombatantEntry>();
            let Some(byte_len) = count.checked_mul(stride) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let data = mem.data_mut(&mut caller);
            let Some(range) = checked_range(data.len(), out_ptr, byte_len) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            data[range.clone()].fill(0);
            entries[..count].put(&mut data[range]);
            Ok(count as i32)
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_LIST_ACTIVE_COMBATANTS_FROM,
        |mut caller: Caller<'_, Limits>,
         start: i32,
         out_ptr: i32,
         cap: i32|
         -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let (Ok(start), Ok(cap)) = (usize::try_from(start), usize::try_from(cap)) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let mut entries = Vec::new();
            let Some(()) = with_host(&mut caller, |_, host| {
                host.list_active_combatants(&mut entries);
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let total = entries.len();
            let slice = entries.get(start..).unwrap_or(&[]);
            let count = slice.len().min(cap);
            if count > 0 {
                let Some(mem) = guest_memory(&mut caller) else {
                    return Ok(SIM_ERR_INVALID_PTR);
                };
                let stride = size_of::<CombatantEntry>();
                let Some(byte_len) = count.checked_mul(stride) else {
                    return Ok(SIM_ERR_INVALID_PTR);
                };
                let data = mem.data_mut(&mut caller);
                let Some(range) = checked_range(data.len(), out_ptr, byte_len) else {
                    return Ok(SIM_ERR_INVALID_PTR);
                };
                data[range.clone()].fill(0);
                slice[..count].put(&mut data[range]);
            }
            Ok(i32::try_from(total).unwrap_or(i32::MAX))
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_READ_ACTOR_SUMMARY,
        |mut caller: Caller<'_, Limits>, entity_id: i32, out_ptr: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Some(summary) = with_host(&mut caller, |_, host| {
                host.read_actor_summary(entity_id as u32)
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let Some(summary) = summary else {
                return Ok(SIM_ERR_NOT_FOUND);
            };
            Ok(match write_put(&mut caller, out_ptr, &summary) {
                Ok(n) => n,
                Err(code) => code,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_READ_COMBAT_SHEET,
        |mut caller: Caller<'_, Limits>, entity_id: i32, out_ptr: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_SHEET_QUERY)?;
            let Some(sheet) = with_host(&mut caller, |_, host| {
                host.read_combat_sheet(entity_id as u32)
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let Some(sheet) = sheet else {
                return Ok(SIM_ERR_NOT_FOUND);
            };
            Ok(match write_put(&mut caller, out_ptr, &sheet) {
                Ok(n) => n,
                Err(code) => code,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_HAS_FEAT,
        |mut caller: Caller<'_, Limits>, entity_id: i32, feat_row: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Ok(row) = u16::try_from(feat_row) else {
                return Ok(0);
            };
            let Some(res) = with_host(&mut caller, |_, host| host.has_feat(entity_id as u32, row))
            else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            Ok(match res {
                Some(true) => 1,
                Some(false) => 0,
                None => SIM_ERR_NOT_FOUND,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_HAS_POWER,
        |mut caller: Caller<'_, Limits>, entity_id: i32, spell_row: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Ok(row) = u16::try_from(spell_row) else {
                return Ok(0);
            };
            let Some(res) = with_host(&mut caller, |_, host| host.has_power(entity_id as u32, row))
            else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            Ok(match res {
                Some(true) => 1,
                Some(false) => 0,
                None => SIM_ERR_NOT_FOUND,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_QUERY_INVENTORY_CONSUMABLES,
        |mut caller: Caller<'_, Limits>,
         entity_id: i32,
         kind_filter: i32,
         out_ptr: i32,
         cap: i32|
         -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_SHEET_QUERY)?;
            let Ok(cap) = usize::try_from(cap) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let filter = u8::try_from(kind_filter).unwrap_or(0);
            let mut items = Vec::new();
            let Some(()) = with_host(&mut caller, |_, host| {
                host.query_inventory_consumables(entity_id as u32, filter, &mut items);
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let count = items.len().min(cap);
            if count == 0 {
                return Ok(0);
            }
            let Some(mem) = guest_memory(&mut caller) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let stride = size_of::<ConsumableEntry>();
            let Some(byte_len) = count.checked_mul(stride) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let data = mem.data_mut(&mut caller);
            let Some(range) = checked_range(data.len(), out_ptr, byte_len) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            data[range.clone()].fill(0);
            items[..count].put(&mut data[range]);
            Ok(count as i32)
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_CHECK_RELATION,
        |mut caller: Caller<'_, Limits>, a: i32, b: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Some(rel) = with_host(&mut caller, |_, host| {
                host.check_relation(a as u32, b as u32)
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            Ok(rel.unwrap_or(SIM_ERR_NOT_FOUND))
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_HAS_LOS,
        |mut caller: Caller<'_, Limits>, a: i32, b: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_LOS_QUERY)?;
            let Some(los) = with_host(&mut caller, |_, host| host.has_los(a as u32, b as u32))
            else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            Ok(match los {
                Some(true) => 1,
                Some(false) => 0,
                None => SIM_ERR_NOT_FOUND,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_HAS_SEEN,
        |mut caller: Caller<'_, Limits>, a: i32, b: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Some(seen) = with_host(&mut caller, |_, host| host.has_seen(a as u32, b as u32))
            else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            Ok(match seen {
                Some(true) => 1,
                Some(false) => 0,
                None => SIM_ERR_NOT_FOUND,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_DISTANCE_M,
        |mut caller: Caller<'_, Limits>, a: i32, b: i32| -> wasmtime::Result<f32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Some(dist) = with_host(&mut caller, |_, host| host.distance_m(a as u32, b as u32))
            else {
                return Ok(-1.0);
            };
            Ok(match dist {
                Some(d) => f32::from_bits(canon_f32(d)),
                None => -1.0,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_QUERY_ROUND_ANIM,
        |mut caller: Caller<'_, Limits>,
         attacker: i32,
         target: i32,
         feat_row: i32,
         answer: i32,
         variant_seed: i32,
         out_ptr: i32|
         -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let feat = u16::try_from(feat_row).unwrap_or(u16::MAX);
            let ans = u8::try_from(answer).unwrap_or(0);
            let seed = variant_seed as u8;
            let Some(anim) = with_host(&mut caller, |_, host| {
                host.query_round_anim(attacker as u32, target as u32, feat, ans, seed)
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let Some(anim) = anim else {
                return Ok(SIM_ERR_NOT_FOUND);
            };
            Ok(match write_put(&mut caller, out_ptr, &anim) {
                Ok(n) => n,
                Err(code) => code,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_READ_SCRIPT_QUEUE_HEAD,
        |mut caller: Caller<'_, Limits>, entity_id: i32, out_ptr: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Some(head) = with_host(&mut caller, |_, host| {
                host.read_script_queue_head(entity_id as u32)
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let Some(head) = head else {
                return Ok(SIM_ERR_NOT_FOUND);
            };
            Ok(match write_put(&mut caller, out_ptr, &head) {
                Ok(n) => n,
                Err(code) => code,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_READ_COMPONENT,
        |mut caller: Caller<'_, Limits>,
         entity_id: i32,
         comp_idx: i32,
         out_ptr: i32,
         cap: i32|
         -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Ok(comp) = u16::try_from(comp_idx) else {
                return Ok(SIM_ERR_NOT_FOUND);
            };
            let Ok(cap) = usize::try_from(cap) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let Some(result) = with_host(&mut caller, |mod_index, host| {
                host.read_component(mod_index, entity_id as u32, comp)
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let bytes = match result {
                Ok(Some(bytes)) => bytes,
                Ok(None) => return Ok(0),
                Err(code) => return Ok(code),
            };
            let to_copy = bytes.len().min(cap);
            if to_copy == 0 {
                return Ok(0);
            }
            let Some(mem) = guest_memory(&mut caller) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let data = mem.data_mut(&mut caller);
            let Some(range) = checked_range(data.len(), out_ptr, to_copy) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            data[range].copy_from_slice(&bytes[..to_copy]);
            Ok(to_copy as i32)
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_WRITE_COMPONENT,
        |mut caller: Caller<'_, Limits>,
         entity_id: i32,
         comp_idx: i32,
         bytes_ptr: i32,
         len: i32|
         -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Ok(comp) = u16::try_from(comp_idx) else {
                return Ok(SIM_ERR_NOT_FOUND);
            };
            // A negative length removes the row. A length of 0 sets a
            // zero-size component.
            let bytes = match usize::try_from(len) {
                Err(_) => None,
                Ok(len) if len > mod_abi::MAX_VAR_COMPONENT_BYTES => {
                    return Ok(SIM_ERR_INVALID_CMD);
                }
                Ok(0) => Some(Vec::new()),
                Ok(len) => {
                    let Some(mem) = guest_memory(&mut caller) else {
                        return Ok(SIM_ERR_INVALID_PTR);
                    };
                    let data = mem.data(&caller);
                    let Some(range) = checked_range(data.len(), bytes_ptr, len) else {
                        return Ok(SIM_ERR_INVALID_PTR);
                    };
                    Some(data[range].to_vec())
                }
            };
            let Some(result) = with_host(&mut caller, |mod_index, host| {
                host.write_component(mod_index, entity_id as u32, comp, bytes.as_deref())
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            Ok(match result {
                Ok(()) => 0,
                Err(code) => code,
            })
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_RNG_NEXT_U32,
        |mut caller: Caller<'_, Limits>| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Some(val) = with_host(&mut caller, |mod_index, host| host.rng_next_u32(mod_index))
            else {
                return Ok(0);
            };
            Ok(val as i32)
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_READ_MOD_SETTING,
        |mut caller: Caller<'_, Limits>,
         key_ptr: i32,
         key_len: i32,
         out_ptr: i32,
         out_cap: i32|
         -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Ok(key_len) = usize::try_from(key_len) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let Ok(out_cap) = usize::try_from(out_cap) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let hdr_size = size_of::<ModSettingHeader>();
            if key_len == 0 || key_len > MAX_SETTING_KEY_BYTES || out_cap < hdr_size {
                return Ok(SIM_ERR_INVALID_PTR);
            }
            let key = {
                let Some(mem) = guest_memory(&mut caller) else {
                    return Ok(SIM_ERR_INVALID_PTR);
                };
                let data = mem.data(&caller);
                let Some(range) = checked_range(data.len(), key_ptr, key_len) else {
                    return Ok(SIM_ERR_INVALID_PTR);
                };
                let Ok(s) = std::str::from_utf8(&data[range]) else {
                    return Ok(SIM_ERR_INVALID_PTR);
                };
                s.to_string()
            };
            let Some(val) = with_host(&mut caller, |mod_index, host| {
                host.read_mod_setting(mod_index, &key)
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            let Some(val) = val else {
                return Ok(SIM_ERR_NOT_FOUND);
            };
            let text_bytes = val.abi_text().map(str::as_bytes).unwrap_or(&[]);
            let copy_text = text_bytes.len().min(out_cap - hdr_size);
            let total = hdr_size + copy_text;
            let header = ModSettingHeader {
                kind: val.abi_kind(),
                pad: [0; 3],
                int_or_bits: val.abi_int_or_bits(),
                text_len: text_bytes.len() as u32,
                reserved: 0,
            };
            let Some(mem) = guest_memory(&mut caller) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            let data = mem.data_mut(&mut caller);
            let Some(range) = checked_range(data.len(), out_ptr, total) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            data[range.clone()].fill(0);
            header.put(&mut data[range.start..range.start + hdr_size]);
            if copy_text > 0 {
                data[range.start + hdr_size..range.end].copy_from_slice(&text_bytes[..copy_text]);
            }
            Ok(total as i32)
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_MAY_COMMAND,
        |mut caller: Caller<'_, Limits>, actor: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_QUERY)?;
            let Some(allowed) = with_host(&mut caller, |_, host| host.may_command(actor as u32))
            else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            Ok(i32::from(allowed))
        },
    )?;

    linker.func_wrap(
        SIM_IMPORT_MODULE,
        IMPORT_EMIT_SIM_CMD,
        |mut caller: Caller<'_, Limits>, cmd_ptr: i32, len: i32| -> wasmtime::Result<i32> {
            consume_host_fuel(&mut caller, FUEL_SIM_CMD)?;
            let Ok(len) = usize::try_from(len) else {
                return Ok(SIM_ERR_INVALID_PTR);
            };
            if !(4..=512).contains(&len) {
                return Ok(SIM_ERR_INVALID_CMD);
            }
            {
                let Some(state) = caller.data().sim_v7.as_ref() else {
                    return Ok(SIM_ERR_UNAVAILABLE);
                };
                if state.cmds_emitted >= MAX_SIM_CMDS_PER_TICK {
                    return Ok(SIM_ERR_LIMIT);
                }
            }
            let raw = {
                let Some(mem) = guest_memory(&mut caller) else {
                    return Ok(SIM_ERR_INVALID_PTR);
                };
                let data = mem.data(&caller);
                let Some(range) = checked_range(data.len(), cmd_ptr, len) else {
                    return Ok(SIM_ERR_INVALID_PTR);
                };
                data[range].to_vec()
            };
            let cmd = match decode_sim_cmd(&raw) {
                Ok(cmd) => cmd,
                Err(code) => return Ok(code),
            };
            let Some(result) = with_host(&mut caller, |mod_index, host| {
                if host.is_paused() && !cmd.pause_safe() {
                    return Err(SIM_ERR_PAUSED_FORBIDDEN);
                }
                host.emit_sim_cmd(mod_index, cmd)
            }) else {
                return Ok(SIM_ERR_UNAVAILABLE);
            };
            match result {
                Ok(()) => {
                    if let Some(state) = caller.data_mut().sim_v7.as_mut() {
                        state.cmds_emitted += 1;
                    }
                    Ok(0)
                }
                Err(code) => Ok(code),
            }
        },
    )?;

    Ok(())
}
