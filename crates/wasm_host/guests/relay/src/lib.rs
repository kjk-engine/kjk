//! A guest that uses every function of `kjk.store@1` and `kjk.interop@1`, for the checks of the
//! session layer (`session::interop_probes`).
//!
//! Its service passes a question on. The question is a list of interfaces with spaces between
//! them. The service asks the first one with the rest of the list and answers with `>` and the
//! answer it got. An empty list is answered with `end`. `kjk_on_event` starts such a chain, or
//! tries the other functions, and keeps what came back.

#![no_std]

// The guests' panic handler.
use kit as _;

use mod_abi::interop::{
    Event, SCOPE_EVERYBODY, SCOPE_HOST, Value, interop, method, question, store,
};
use mod_abi::wasm::{NOTICE_SEAT_BROADCAST, RPC_ERR_UNKNOWN_METHOD, SIM_ERR_NOT_FOUND};

mod_abi::export_io_buffer!();
mod_abi::export_service_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

const PASS_ON: u32 = method("pass_on");
/// The most bytes of an answer that the guest keeps.
const ROOM: usize = 200;

/// Asks the first interface in `list` with the rest of it. An empty list gives `end`.
fn pass_on(list: &[u8], answer: &mut [u8; ROOM]) -> Result<usize, i32> {
    let list = core::str::from_utf8(list).unwrap_or("");
    if list.is_empty() {
        answer[..3].copy_from_slice(b"end");
        return Ok(3);
    }
    let (first, rest) = list.split_once(' ').unwrap_or((list, ""));
    let mut got = [0; ROOM];
    let length = interop::call(first, PASS_ON, rest.as_bytes(), &mut got[..ROOM - 1])?;
    answer[0] = b'>';
    answer[1..=length].copy_from_slice(&got[..length]);
    Ok(length + 1)
}

/// The service. The method `write` tries to change a value, which a service must not.
///
/// # Safety
/// The host calls it with the addresses in the service buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_service_call(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let question = unsafe { question(input, input_len, output, output_len) };
    if question.ctx.method_id == method("write") {
        let tried = store::set(SCOPE_HOST, "written", Value::Bool(true));
        return match tried {
            Ok(()) => question.answer(b"written"),
            Err(error) => question.refuse(error),
        };
    }
    if question.ctx.method_id != PASS_ON {
        return question.refuse(RPC_ERR_UNKNOWN_METHOD);
    }
    let mut answer = [0; ROOM];
    match pass_on(question.request, &mut answer) {
        Ok(length) => question.answer(&answer[..length]),
        Err(error) => question.refuse(error),
    }
}

/// Uses each function of the store and of the interop once, and counts those that did what
/// they should.
fn all(event: &Event<'_>) -> Result<i64, i32> {
    let mut buffer = store::EMPTY;
    let mut good = 0;
    let mut check = |is_good: bool| good += i64::from(is_good);
    for (key, value) in [
        ("bool", Value::Bool(true)),
        ("int", Value::Int(-5)),
        ("float", Value::Float(0.5)),
        ("text", Value::Text("ship")),
        ("bytes", Value::Bytes(&[1, 2, 3])),
    ] {
        store::set(SCOPE_HOST, key, value)?;
        check(store::get(SCOPE_HOST, key, &mut buffer)? == Some(value));
    }
    check(store::remove(SCOPE_HOST, "bool")? && !store::remove(SCOPE_HOST, "bool")?);
    check(store::get(SCOPE_HOST, "bool", &mut buffer)?.is_none());
    store::set(SCOPE_EVERYBODY, "seen", Value::Int(1))?;
    check(store::get(SCOPE_EVERYBODY, "seen", &mut buffer)?.is_some());
    check(store::get(SCOPE_HOST, "seen", &mut buffer)?.is_none());
    // Another mod exports `open.value` and keeps `own` to itself.
    let open = store::read_exported("teller", SCOPE_HOST, "open.value", &mut buffer)?;
    check(open == Some(Value::Int(7)));
    let own = store::read_exported("teller", SCOPE_HOST, "own", &mut buffer)?;
    check(own.is_none());
    if let [Some(actor), _] = event.actors() {
        let mut row = [0; 4];
        store::set_component(0, actor, &[1, 2, 3, 4])?;
        check(store::component(0, actor, &mut row)? == Some(4) && row == [1, 2, 3, 4]);
        check(store::remove_component(0, actor)?);
        check(store::component(0, actor, &mut row)?.is_none());
        store::set_component(0, actor, &[9, 0, 0, 0])?;
        let permanent = interop::permanent_id(actor)?;
        check(permanent != u64::from(actor) && interop::entity_of(permanent)? == actor);
        // This is the number of nothing that can be in an area.
        check(interop::entity_of(5) == Err(SIM_ERR_NOT_FOUND));
    }
    check(store::random()? != store::random()?);
    check(interop::has_service("probe.a@1") && !interop::has_service("probe.none@1"));
    interop::send("relay.done", b"yes", [None, None])?;
    interop::notify(NOTICE_SEAT_BROADCAST, 7, b"done")?;
    Ok(good)
}

/// Hears `test.chain`, whose payload is a list of interfaces, `test.write`, `test.all`,
/// `test.fail` and `test.spin`.
///
/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    let Some(event) = Event::read(input) else {
        return -100;
    };
    let mut answer = [0; ROOM];
    let kept = match event.topic {
        "test.chain" => match pass_on(event.payload, &mut answer) {
            Ok(length) => store::set(SCOPE_HOST, "answer", Value::Bytes(&answer[..length])),
            Err(error) => store::set(SCOPE_HOST, "answer", Value::Int(error.into())),
        },
        "test.write" => match interop::call("probe.a@1", method("write"), b"", &mut answer) {
            Ok(_) => store::set(SCOPE_HOST, "answer", Value::Int(1)),
            Err(error) => store::set(SCOPE_HOST, "answer", Value::Int(error.into())),
        },
        "test.all" => match all(&event) {
            Ok(good) => store::set(SCOPE_HOST, "good", Value::Int(good)),
            Err(error) => Err(error),
        },
        "test.fail" => {
            let _ = store::set(SCOPE_HOST, "lost", Value::Int(1));
            let _ = interop::send("relay.lost", b"", [None, None]);
            Err(-7)
        }
        "test.spin" => loop {
            let _ = store::set(SCOPE_HOST, "lost", Value::Int(2));
        },
        _ => Ok(()),
    };
    match kept {
        Ok(()) => 0,
        Err(error) => error,
    }
}
