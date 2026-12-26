//! The functions of `kjk.view_tables@1` that a module on the host can import
//! (`mod_abi::screens`). Those of a view module are in `view::screens`.

use mod_abi::NO_ID;
use mod_abi::campaign::FUEL_REQUEST;
use mod_abi::interop::MOST_VALUE_BYTES;
use mod_abi::screens::{
    IMPORT_CLOSE_SCREEN, IMPORT_LIST_VIEWERS, IMPORT_OPEN_SCREEN, IMPORT_SEND_PAGE,
    IMPORT_SET_SCREEN_VALUE, SCREENS_MODULE,
};
use mod_abi::wasm::{SIM_ERR_INVALID_CMD, SIM_ERR_UNAVAILABLE};
use sim_core::SimId;
use sim_core::campaign::Request;
use sim_core::screens::{
    MOST_NAME_BYTES, MOST_PAGE_BYTES, MOST_SCREEN_NAME_BYTES, Page, ScreenRequest, Viewer, is_name,
    whole_name,
};
use wasmparser::ValType;
use wasmtime::Linker;

use crate::campaign::{answer_rows, ask, campaign};
use crate::cold::{C, answer, decoded, read, text, with_cx, write};
use crate::guest::Limits;

const I: ValType = ValType::I32;

/// Every function with its parameters. All of them give an `i32`.
pub(crate) const IMPORTS: [(&str, &str, &[ValType]); 5] = [
    (SCREENS_MODULE, IMPORT_OPEN_SCREEN, &[I; 4]),
    (SCREENS_MODULE, IMPORT_CLOSE_SCREEN, &[I; 1]),
    (SCREENS_MODULE, IMPORT_SET_SCREEN_VALUE, &[I; 5]),
    (SCREENS_MODULE, IMPORT_SEND_PAGE, &[I; 3]),
    (SCREENS_MODULE, IMPORT_LIST_VIEWERS, &[I; 4]),
];

fn asks(caller: &mut C<'_>, request: ScreenRequest) -> Result<i32, i32> {
    ask(caller, Request::Screen(request))
}

const fn person(who: i32) -> SimId {
    SimId(who as u32)
}

/// The name of a screen with the mod that has it.
fn screen(caller: &mut C<'_>, ptr: i32, len: i32) -> Result<String, i32> {
    let name = text(caller, ptr, len, MOST_SCREEN_NAME_BYTES)?;
    let whole = with_cx(caller, |cx| whole_name(cx.mod_id(), &name));
    whole.ok_or(SIM_ERR_UNAVAILABLE)?.ok_or(SIM_ERR_INVALID_CMD)
}

/// Gives the functions to every module that imports them.
pub(crate) fn register(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        SCREENS_MODULE,
        IMPORT_OPEN_SCREEN,
        |mut caller: C<'_>, who: i32, name: i32, name_len: i32, about: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = ScreenRequest::Open {
                    who: person(who),
                    screen: screen(caller, name, name_len)?,
                    about: Some(person(about)).filter(|about| about.0 != NO_ID),
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        SCREENS_MODULE,
        IMPORT_CLOSE_SCREEN,
        |mut caller: C<'_>, who: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                asks(caller, ScreenRequest::Close { who: person(who) })
            })
        },
    )?;
    linker.func_wrap(
        SCREENS_MODULE,
        IMPORT_SET_SCREEN_VALUE,
        |mut caller: C<'_>, who: i32, key: i32, key_len: i32, value: i32, value_len: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let key = text(caller, key, key_len, MOST_NAME_BYTES)?;
                let bytes = read(caller, value, value_len, MOST_VALUE_BYTES)?;
                let request = ScreenRequest::Value {
                    who: person(who),
                    key: is_name(&key).then_some(key).ok_or(SIM_ERR_INVALID_CMD)?,
                    value: decoded(&bytes)?,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        SCREENS_MODULE,
        IMPORT_SEND_PAGE,
        |mut caller: C<'_>, who: i32, page: i32, page_len: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let page = read(caller, page, page_len, MOST_PAGE_BYTES)?;
                Page::read(&page).ok_or(SIM_ERR_INVALID_CMD)?;
                let request = ScreenRequest::Page {
                    who: person(who),
                    page: page.into(),
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        SCREENS_MODULE,
        IMPORT_LIST_VIEWERS,
        |mut caller: C<'_>, name: i32, name_len: i32, out: i32, most: i32| {
            answer_rows(&mut caller, |caller| {
                let most = usize::try_from(most).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let name = screen(caller, name, name_len)?;
                let all = campaign(caller, |campaign| campaign.viewers(&name))?;
                let rows = all.iter().take(most).map(|(who, about)| Viewer {
                    who: who.0,
                    about: about.map_or(NO_ID, |about| about.0),
                });
                let bytes: Vec<u8> = rows.flat_map(Viewer::to_bytes).collect();
                write(caller, out, bytes.len() as i32, &bytes)?;
                let count = bytes.len() / Viewer::BYTES;
                Ok((count as i32, count))
            })
        },
    )?;
    Ok(())
}
