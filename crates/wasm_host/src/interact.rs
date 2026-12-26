//! The functions of `kjk.interact@1` that a module can import (`mod_abi::interact`).

use mod_abi::campaign::FUEL_REQUEST;
use mod_abi::interact::{
    ACTOR_FUEL, ActorRow, ActorsCtx, HoldRow, IMPORT_BEGIN_PAIRED_ACTION, IMPORT_CANCEL_LOCK,
    IMPORT_DEAL_BLOW, IMPORT_EMIT_NOISE, IMPORT_HAS_NOTICED, IMPORT_LIST_NEAR, IMPORT_READ_HOLD,
    IMPORT_READ_STATE, IMPORT_SET_STEALTH, IMPORT_SET_UNCONSCIOUS, IMPORT_WAKE_ACTOR,
    INTERACT_MODULE, MOST_ANIMATION_NAME_BYTES, MOST_NEAR, MOST_NEAR_METRES, Noise, PairFacing,
    PairedAction, StateRow,
};
use mod_abi::interop::FUEL_READ;
use mod_abi::wasm::{SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND, SIM_ERR_UNAVAILABLE};
use sim_core::campaign::Request;
use sim_core::cold_cx::ColdCx;
use sim_core::interact::{ActorHook, FaintLeft, InteractRequest, PairedMove, millimetres};
use sim_core::{InternId, SimId};
use wasmparser::ValType;
use wasmtime::Linker;

use crate::adapters::GuestHandle;
use crate::campaign::{answer_rows, ask, campaign};
use crate::cold::{C, answer, read, text, with_cx, write};
use crate::flat::Put as _;
use crate::guest::Limits;
use crate::validate::hook;

const I: ValType = ValType::I32;
const F: ValType = ValType::F32;

/// Every function with its parameters. All of them give an `i32`.
pub(crate) const IMPORTS: [(&str, &str, &[ValType]); 11] = [
    (INTERACT_MODULE, IMPORT_READ_HOLD, &[I; 2]),
    (INTERACT_MODULE, IMPORT_READ_STATE, &[I; 2]),
    (INTERACT_MODULE, IMPORT_HAS_NOTICED, &[I; 2]),
    (INTERACT_MODULE, IMPORT_LIST_NEAR, &[I, F, I, I]),
    (INTERACT_MODULE, IMPORT_BEGIN_PAIRED_ACTION, &[I; 1]),
    (INTERACT_MODULE, IMPORT_CANCEL_LOCK, &[I; 1]),
    (INTERACT_MODULE, IMPORT_SET_UNCONSCIOUS, &[I; 3]),
    (INTERACT_MODULE, IMPORT_WAKE_ACTOR, &[I; 1]),
    (INTERACT_MODULE, IMPORT_SET_STEALTH, &[I; 3]),
    (INTERACT_MODULE, IMPORT_EMIT_NOISE, &[I; 1]),
    (INTERACT_MODULE, IMPORT_DEAL_BLOW, &[I; 4]),
];

/// Gives the functions to every module that imports them.
pub(crate) fn register(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    holds(linker)?;
    states(linker)
}

fn asks(caller: &mut C<'_>, request: InteractRequest) -> Result<i32, i32> {
    ask(caller, Request::Interact(request))
}

const fn person(who: i32) -> SimId {
    SimId(who as u32)
}

fn holds(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_READ_HOLD,
        |mut caller: C<'_>, who: i32, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let hold = campaign(caller, |campaign| campaign.hold_of(person(who)))?;
                let hold = hold.ok_or(SIM_ERR_NOT_FOUND)?;
                let own = with_cx(caller, |cx| InternId::of(cx.mod_id()));
                let own = own.ok_or(SIM_ERR_UNAVAILABLE)?;
                let row = HoldRow {
                    partner: hold.partner.map_or(u32::MAX, |partner| partner.0),
                    hold_left_ms: hold.hold_left_ms,
                    faint_left_ms: match hold.faint {
                        None => 0,
                        // 0 stands for a character that is awake.
                        Some(FaintLeft::Ms(left)) => left.max(1),
                        Some(FaintLeft::UntilWoken) => u32::MAX,
                    },
                    flags: hold.flags,
                    is_mine: u8::from(hold.of_mod == Some(own)),
                    reserved: 0,
                };
                write(caller, out, HoldRow::BYTES as i32, &row.to_bytes())?;
                Ok(i32::from(hold.is_bound()))
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_READ_STATE,
        |mut caller: C<'_>, who: i32, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let found = campaign(caller, |campaign| campaign.actor_state(person(who)))?;
                let found = found.ok_or(SIM_ERR_NOT_FOUND)?;
                let row = StateRow {
                    at_m: found.at_m,
                    yaw_deg: found.yaw_deg,
                    vitality: found.vitality,
                    most_vitality: found.most_vitality,
                    state: found.state,
                };
                write(caller, out, StateRow::BYTES as i32, &row.to_bytes())?;
                Ok(1)
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_HAS_NOTICED,
        |mut caller: C<'_>, who: i32, other: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let sees = campaign(caller, |campaign| {
                    campaign.has_noticed(person(who), person(other))
                })?;
                Ok(i32::from(sees))
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_LIST_NEAR,
        |mut caller: C<'_>, who: i32, radius_m: f32, out: i32, most: i32| {
            answer_rows(&mut caller, |caller| {
                if !(0.0..=MOST_NEAR_METRES).contains(&radius_m) {
                    return Err(SIM_ERR_INVALID_CMD);
                }
                let most = usize::try_from(most).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let all = campaign(caller, |campaign| campaign.near(person(who), radius_m))?;
                let all = all.iter().take(most.min(MOST_NEAR));
                let bytes: Vec<u8> = all.flat_map(|who| who.0.to_le_bytes()).collect();
                write(caller, out, bytes.len() as i32, &bytes)?;
                let count = bytes.len() / 4;
                Ok((count as i32, count))
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_BEGIN_PAIRED_ACTION,
        |mut caller: C<'_>, action: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let paired = paired_move(caller, action)?;
                asks(caller, InteractRequest::Begin(paired))
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_CANCEL_LOCK,
        |mut caller: C<'_>, who: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                asks(caller, InteractRequest::Cancel { who: person(who) })
            })
        },
    )?;
    Ok(())
}

/// Reads a [`PairedAction`] and the names of its animations.
fn paired_move(caller: &mut C<'_>, action: i32) -> Result<PairedMove, i32> {
    let len = PairedAction::BYTES;
    let bytes = read(caller, action, len as i32, len)?;
    let bytes = bytes.try_into().map_err(|_| SIM_ERR_INVALID_CMD)?;
    let row = PairedAction::from_bytes(&bytes);
    let mut name = |[ptr, len]: [u32; 2]| match len {
        0 => Ok(String::new()),
        _ => text(caller, ptr as i32, len as i32, MOST_ANIMATION_NAME_BYTES),
    };
    Ok(PairedMove {
        actors: [SimId(row.actor), SimId(row.target)],
        offset_mm: millimetres(row.offset_m).ok_or(SIM_ERR_INVALID_CMD)?,
        facing: PairFacing::of_number(row.facing).ok_or(SIM_ERR_INVALID_CMD)?,
        duration_ms: row.duration_ms,
        animations: [name(row.actor_animation)?, name(row.target_animation)?],
        flags: row.flags,
    })
}

fn states(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_SET_UNCONSCIOUS,
        |mut caller: C<'_>, who: i32, duration_ms: i32, wakes_on_damage: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                // A duration of 0 means that the character does not wake by itself.
                let duration_ms = Some(duration_ms as u32).filter(|ms| *ms > 0);
                let request = InteractRequest::Faint {
                    who: person(who),
                    duration_ms,
                    wakes_on_damage: wakes_on_damage != 0,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_WAKE_ACTOR,
        |mut caller: C<'_>, who: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                asks(caller, InteractRequest::Wake { who: person(who) })
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_SET_STEALTH,
        |mut caller: C<'_>, who: i32, enabled: i32, force: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = InteractRequest::Stealth {
                    who: person(who),
                    enabled: enabled != 0,
                    force: force != 0,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_EMIT_NOISE,
        |mut caller: C<'_>, noise: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let bytes = read(caller, noise, Noise::BYTES as i32, Noise::BYTES)?;
                let bytes = bytes.try_into().map_err(|_| SIM_ERR_INVALID_CMD)?;
                let row = Noise::from_bytes(&bytes);
                let [radius_mm] = millimetres([row.radius_m]).ok_or(SIM_ERR_INVALID_CMD)?;
                let request = InteractRequest::Noise {
                    source: SimId(row.source),
                    at_mm: millimetres(row.at_m).ok_or(SIM_ERR_INVALID_CMD)?,
                    radius_mm: u32::try_from(radius_mm).map_err(|_| SIM_ERR_INVALID_CMD)?,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        INTERACT_MODULE,
        IMPORT_DEAL_BLOW,
        |mut caller: C<'_>, by: i32, to: i32, damage: i32, silent: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = InteractRequest::Blow {
                    by: person(by),
                    to: person(to),
                    damage: u32::try_from(damage).map_err(|_| SIM_ERR_INVALID_CMD)?,
                    is_silent: silent != 0,
                };
                asks(caller, request)
            })
        },
    )?;
    Ok(())
}

/// `kjk_actor_tick`.
pub struct WasmActors {
    handle: GuestHandle,
    mod_index: u32,
    components: Vec<u16>,
}

impl WasmActors {
    /// `components` are those of `[wasm.actors]` in the mod's `mod.toml`.
    pub fn new(handle: GuestHandle, mod_index: u32, components: Vec<u16>) -> Self {
        Self {
            handle,
            mod_index,
            components,
        }
    }
}

impl ActorHook for WasmActors {
    fn components(&self) -> &[u16] {
        &self.components
    }

    fn on_actors(
        &self,
        dt_ms: u32,
        actors: &[ActorRow],
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        let moment = cx.moment();
        let head = ActorsCtx {
            now_ms: moment.now_ms,
            tick: moment.tick,
            rows: actors.len() as u32,
            dt_ms,
        };
        let sizes = (size_of::<ActorsCtx>() + size_of_val(actors), 0);
        let result = self.handle.with(|guest| {
            guest.call_cold_with(
                hook::ACTOR_TICK,
                (self.mod_index, &mut *cx),
                ACTOR_FUEL,
                sizes,
                |input| (head, actors).put(input),
                |status, _| (status == 0).then_some(()),
            )
        });
        result.map_err(|fault| {
            let why = fault.to_string();
            self.handle.report(fault);
            why
        })
    }
}
