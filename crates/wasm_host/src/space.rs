//! The functions of `kjk.space@1` (`mod_abi::space`).

use mod_abi::interop::FUEL_READ;
use mod_abi::space::{
    self as abi, IMPORT_CREATE_OBJECT, IMPORT_READ_SHIP, IMPORT_START_TRAVEL, SPACE_MODULE,
};
use mod_abi::wasm::{SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND};
use sim_core::craft::{CraftRequest, Journey, NewObject};
use sim_core::{InternId, SimId};
use wasmparser::ValType;
use wasmtime::Linker;

use crate::cold::{C, answer, read};
use crate::flat::Take;
use crate::guest::Limits;
use crate::vehicle::{asks, crafts, write_one};

/// Every function of this file with its parameters. All of them give an `i32`.
pub(crate) const IMPORTS: [(&str, &str, &[ValType]); 3] = [
    (
        SPACE_MODULE,
        IMPORT_READ_SHIP,
        &[ValType::I32, ValType::I32],
    ),
    (
        SPACE_MODULE,
        IMPORT_START_TRAVEL,
        &[ValType::I32, ValType::I32, ValType::I64],
    ),
    (SPACE_MODULE, IMPORT_CREATE_OBJECT, &[ValType::I32]),
];

/// Gives the functions to every module that imports them.
pub(crate) fn register(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        SPACE_MODULE,
        IMPORT_READ_SHIP,
        |mut caller: C<'_>, craft: i32, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let facts = crafts(caller, |crafts| {
                    crafts.ship(SimId(craft as u32)).ok_or(SIM_ERR_NOT_FOUND)
                })?;
                write_one(caller, out, &facts)
            })
        },
    )?;
    linker.func_wrap(
        SPACE_MODULE,
        IMPORT_START_TRAVEL,
        |mut caller: C<'_>, craft: i32, how: i32, place: i64| {
            asks(&mut caller, |_| {
                let journey = Journey::of(how as u32, InternId(place as u64));
                Ok(CraftRequest::Travel {
                    craft: SimId(craft as u32),
                    journey: journey.map_err(|_| SIM_ERR_INVALID_CMD)?,
                })
            })
        },
    )?;
    linker.func_wrap(
        SPACE_MODULE,
        IMPORT_CREATE_OBJECT,
        |mut caller: C<'_>, new: i32| {
            asks(&mut caller, |caller| {
                let size = size_of::<abi::NewObject>();
                let new = abi::NewObject::take(&read(caller, new, size as i32, size)?);
                let new = NewObject::of(&new).ok_or(SIM_ERR_INVALID_CMD)?;
                Ok(CraftRequest::CreateObject(new))
            })
        },
    )?;
    Ok(())
}
