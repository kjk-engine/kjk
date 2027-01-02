//! The capabilities `kjk.store@1` and `kjk.interop@1`.
//!
//! With `kjk.store@1` a mod keeps values that belong to the save. With `kjk.interop@1` it
//! sends events, tells players something, and asks the services of other mods. A mod names
//! the capabilities that it uses under `[requires] interfaces` in its `mod.toml`. Its module
//! then imports their functions from [`STORE_MODULE`] and [`INTEROP_MODULE`].
//!
//! Only the host runs these functions. They work in `kjk_on_event`, `kjk_on_save_upgrade`,
//! `kjk_service_call`, `kjk_system_tick`, `kjk_on_time_advance`, `kjk_price_quote`,
//! `kjk_on_action`, `kjk_combat_tick` and `kjk_on_mode_change`. In every other function they
//! answer [`SIM_ERR_UNAVAILABLE`]. A service and the function for prices can only read, so a
//! function that changes something answers them with [`SIM_ERR_PERMISSION`].

use crate::wasm::{
    EventCtx, MAX_SERVICE_PAYLOAD_BYTES, RPC_ERR_INVALID_BUFFER, SIM_ERR_INVALID_CMD,
    SaveUpgradeCtx, ServiceCallCtx, ServiceRespHeader,
};
#[allow(unused_imports)]
use crate::wasm::{SIM_ERR_PERMISSION, SIM_ERR_UNAVAILABLE};

/// The capability that lets a mod keep values in the save.
pub const STORE_CAPABILITY: &str = "kjk.store@1";
/// The capability that lets a mod send events and call the services of other mods.
pub const INTEROP_CAPABILITY: &str = "kjk.interop@1";

/// The module that the functions of `kjk.store@1` are imported from.
pub const STORE_MODULE: &str = "kjk_store_v1";
/// The module that the functions of `kjk.interop@1` are imported from.
pub const INTEROP_MODULE: &str = "kjk_interop_v1";

/// `kv_get(scope, key, key_len, out, out_cap) -> length`
pub const IMPORT_KV_GET: &str = "kv_get";
/// `kv_set(scope, key, key_len, value, value_len) -> 0`
pub const IMPORT_KV_SET: &str = "kv_set";
/// `kv_remove(scope, key, key_len) -> 1 if the key was there`
pub const IMPORT_KV_REMOVE: &str = "kv_remove";
/// `kv_read_exported(scope, mod, mod_len, key, key_len, out, out_cap) -> length`
pub const IMPORT_KV_READ_EXPORTED: &str = "kv_read_exported";
/// `comp_get(component, entity, out, out_cap) -> length`
pub const IMPORT_COMP_GET: &str = "comp_get";
/// `comp_set(component, entity, row, row_len) -> 0`
pub const IMPORT_COMP_SET: &str = "comp_set";
/// `comp_remove(component, entity) -> 1 if the row was there`
pub const IMPORT_COMP_REMOVE: &str = "comp_remove";
/// `rng_u32(out) -> 0`
pub const IMPORT_RNG_U32: &str = "rng_u32";

/// `service_has(interface, interface_len) -> 1 or 0`
pub const IMPORT_SERVICE_HAS: &str = "service_has";
/// `service_call(interface, interface_len, method, request, request_len, out, out_cap) -> length`
pub const IMPORT_SERVICE_CALL: &str = "service_call";
/// `emit_event(topic, topic_len, payload, payload_len, first_actor, second_actor) -> 0`
pub const IMPORT_EMIT_EVENT: &str = "emit_event";
/// `emit_notice(seat, tag, payload, payload_len) -> 0`
pub const IMPORT_EMIT_NOTICE: &str = "emit_notice";
/// `permanent_id(id, out) -> 0`
pub const IMPORT_PERMANENT_ID: &str = "permanent_id";
/// `entity_of(permanent_id, out) -> 0`
pub const IMPORT_ENTITY_OF: &str = "entity_of";

/// The scope of a value that only the host knows.
pub const SCOPE_HOST: u32 = 0;
/// The scope of a value that every player's game knows.
pub const SCOPE_EVERYBODY: u32 = 1;

/// What the host counts for a call of a mod's function itself, besides the fuel that the module
/// uses. A call begins with a new copy of the module's memory. It counts toward the limits for
/// all mods in a tick, and not toward the limit for the call.
///
/// The numbers of fuel for the functions of the host are measured. A million units take at most
/// 0.4 ms on a computer of the middle class (`docs/wasm-host-findings.md`).
pub const FUEL_CALL: u64 = 9_000;
/// The fuel of a function that reads a value.
pub const FUEL_READ: u64 = 800;
/// The fuel of a function that looks for something, such as a row of a table, the place of a
/// character or an object with a tag.
pub const FUEL_FIND: u64 = 2_000;
/// The fuel of a function that changes a value, or sends an event or a notice.
pub const FUEL_CHANGE: u64 = 3_000;
/// The fuel of `service_call`, besides the fuel that the service uses.
pub const FUEL_SERVICE: u64 = FUEL_CALL;

/// The fuel of one call of `kjk_on_event`.
pub const EVENT_FUEL: u64 = 250_000;

/// The most bytes of an encoded value: its kind and 256 bytes.
pub const MOST_VALUE_BYTES: usize = 257;

/// `service_call` adds this to a status above 0 that a service answered with, and turns it
/// negative. A service that answers with the status 2 gives -1,002.
pub const SERVICE_STATUS: i32 = 1_000;

/// A value that a mod keeps in the save.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<'a> {
    Bool(bool),
    Int(i64),
    Float(f32),
    Text(&'a str),
    Bytes(&'a [u8]),
}

impl<'a> Value<'a> {
    /// Writes the value into `out` and gives its length. The first byte is its kind.
    /// `None` when it is too long.
    pub fn encode(&self, out: &mut [u8]) -> Option<usize> {
        let mut put = |kind: u8, bytes: &[u8]| {
            let end = 1 + bytes.len();
            *out.get_mut(..end)?.first_mut()? = kind;
            out.get_mut(1..end)?.copy_from_slice(bytes);
            Some(end)
        };
        match self {
            Value::Bool(value) => put(0, &[u8::from(*value)]),
            Value::Int(value) => put(1, &value.to_le_bytes()),
            Value::Float(value) => put(2, &value.to_bits().to_le_bytes()),
            Value::Text(value) => put(3, value.as_bytes()),
            Value::Bytes(value) => put(4, value),
        }
    }

    /// The value in `bytes`, as `encode` wrote it.
    pub fn decode(bytes: &'a [u8]) -> Option<Value<'a>> {
        let (kind, rest) = bytes.split_first()?;
        Some(match kind {
            0 => match rest {
                [value] if *value <= 1 => Value::Bool(*value == 1),
                _ => return None,
            },
            1 => Value::Int(i64::from_le_bytes(rest.try_into().ok()?)),
            2 => Value::Float(f32::from_bits(u32::from_le_bytes(rest.try_into().ok()?))),
            3 => Value::Text(core::str::from_utf8(rest).ok()?),
            4 => Value::Bytes(rest),
            _ => return None,
        })
    }

    /// The whole number, if it is one.
    pub fn int(self) -> Option<i64> {
        match self {
            Value::Int(value) => Some(value),
            _ => None,
        }
    }

    /// The text, if it is one.
    pub fn text(self) -> Option<&'a str> {
        match self {
            Value::Text(value) => Some(value),
            _ => None,
        }
    }
}

/// The number of the method `name` of a service. A name that is a number, such as `7`, is that
/// number. Any other name gives its FNV-1a hash. Both the caller and the service work the
/// number out in this way, so they only have to agree about the name.
pub const fn method(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut number: u64 = 0;
    let mut hash: u32 = 0x811c_9dc5;
    let mut is_number = !bytes.is_empty() && bytes.len() <= 10;
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        hash = (hash ^ byte as u32).wrapping_mul(0x0100_0193);
        if byte.is_ascii_digit() {
            number = number.wrapping_mul(10).wrapping_add((byte - b'0') as u64);
        } else {
            is_number = false;
        }
        at += 1;
    }
    if is_number && number <= u32::MAX as u64 {
        number as u32
    } else {
        hash
    }
}

/// The value of the fact `name` in the payload of one of the engine's own events. The payload
/// has a fact on each line, such as `tag=bounty_target_taris`.
pub fn fact<'a>(payload: &'a [u8], name: &str) -> Option<&'a str> {
    core::str::from_utf8(payload)
        .ok()?
        .lines()
        .find_map(|line| {
            let (of, value) = line.split_once('=')?;
            (of == name).then_some(value)
        })
}

/// An event as `kjk_on_event` receives it.
#[derive(Debug, Clone, Copy)]
pub struct Event<'a> {
    pub ctx: EventCtx,
    pub topic: &'a str,
    pub payload: &'a [u8],
}

impl<'a> Event<'a> {
    /// Reads the input of `kjk_on_event`.
    pub fn read(input: &'a [u8]) -> Option<Event<'a>> {
        let head: &[u8; size_of::<EventCtx>()] = input.first_chunk()?;
        let half = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]);
        let word =
            |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let long = |at: usize| u64::from(word(at)) | u64::from(word(at + 4)) << 32;
        let ctx = EventCtx {
            now_ms: long(0),
            tick: long(8),
            emitter_mod_index: word(16),
            sequence: word(20),
            topic_len: half(24),
            payload_len: half(26),
            wave: half(28),
            flags: half(30),
            reserved: [long(32), long(40)],
        };
        let rest = input.get(size_of::<EventCtx>()..)?;
        let (topic, rest) = rest.split_at_checked(usize::from(ctx.topic_len))?;
        Some(Event {
            ctx,
            topic: core::str::from_utf8(topic).ok()?,
            payload: rest.get(..usize::from(ctx.payload_len))?,
        })
    }

    /// Whether the engine sent the event itself.
    pub fn is_of_engine(&self) -> bool {
        self.ctx.emitter_mod_index == u32::MAX
    }

    /// The characters or things that the event is about.
    pub fn actors(&self) -> [Option<u32>; 2] {
        self.ctx.actors().unwrap_or([None, None])
    }
}

/// Writes the input of `kjk_on_event` into `out`, which has room for it.
pub fn put_event(ctx: &EventCtx, topic: &[u8], payload: &[u8], out: &mut [u8]) {
    out[0..8].copy_from_slice(&ctx.now_ms.to_le_bytes());
    out[8..16].copy_from_slice(&ctx.tick.to_le_bytes());
    out[16..20].copy_from_slice(&ctx.emitter_mod_index.to_le_bytes());
    out[20..24].copy_from_slice(&ctx.sequence.to_le_bytes());
    out[24..26].copy_from_slice(&ctx.topic_len.to_le_bytes());
    out[26..28].copy_from_slice(&ctx.payload_len.to_le_bytes());
    out[28..30].copy_from_slice(&ctx.wave.to_le_bytes());
    out[30..32].copy_from_slice(&ctx.flags.to_le_bytes());
    out[32..40].copy_from_slice(&ctx.reserved[0].to_le_bytes());
    out[40..48].copy_from_slice(&ctx.reserved[1].to_le_bytes());
    let topic_end = 48 + topic.len();
    out[48..topic_end].copy_from_slice(topic);
    out[topic_end..topic_end + payload.len()].copy_from_slice(payload);
}

/// Writes the input of `kjk_on_save_upgrade` into `out`, which has room for it.
pub fn put_upgrade(ctx: &SaveUpgradeCtx, out: &mut [u8]) {
    out[0..4].copy_from_slice(&ctx.from_schema.to_le_bytes());
    out[4..8].copy_from_slice(&ctx.to_schema.to_le_bytes());
    out[8..16].copy_from_slice(&ctx.world_seed.to_le_bytes());
    out[16..20].copy_from_slice(&ctx.entity_count.to_le_bytes());
    out[20..24].copy_from_slice(&ctx.flags.to_le_bytes());
}

/// A question to a service, as `kjk_service_call` receives it.
pub struct Question<'a> {
    pub ctx: ServiceCallCtx,
    pub request: &'a [u8],
    answer: &'a mut [u8],
}

/// Reads the arguments of `kjk_service_call`.
///
/// # Safety
/// The arguments must be the ones that the host gave to `kjk_service_call`, and nothing else
/// may refer to the output while the question lives.
pub unsafe fn question<'a>(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> Question<'a> {
    let head = size_of::<ServiceCallCtx>();
    // SAFETY: the host writes a `ServiceCallCtx` at `input`, aligned to 8, and the request
    // after it. `input_len` counts both.
    let (ctx, request) = unsafe {
        (
            input.cast::<ServiceCallCtx>().read(),
            core::slice::from_raw_parts(input.add(head), (input_len as usize).saturating_sub(head)),
        )
    };
    // SAFETY: the host gives `output_len` bytes for the answer.
    let answer = unsafe { core::slice::from_raw_parts_mut(output, output_len as usize) };
    Question {
        ctx,
        request,
        answer,
    }
}

impl Question<'_> {
    /// Answers with `payload` and gives the result of `kjk_service_call`.
    pub fn answer(self, payload: &[u8]) -> i32 {
        self.finish(0, payload)
    }

    /// Answers with `status`, for example `RPC_ERR_UNKNOWN_METHOD`, and gives the result of
    /// `kjk_service_call`.
    pub fn refuse(self, status: i32) -> i32 {
        self.finish(status, &[])
    }

    fn finish(self, status: i32, payload: &[u8]) -> i32 {
        let head = size_of::<ServiceRespHeader>();
        let room = self.answer.len().saturating_sub(head);
        let fits = payload.len() <= room.min(MAX_SERVICE_PAYLOAD_BYTES);
        let (status, payload) = if fits {
            (status, payload)
        } else {
            (RPC_ERR_INVALID_BUFFER, &[][..])
        };
        if self.answer.len() < head {
            return SIM_ERR_INVALID_CMD;
        }
        self.answer[..4].copy_from_slice(&status.to_le_bytes());
        self.answer[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        self.answer[head..head + payload.len()].copy_from_slice(payload);
        0
    }
}

/// Defines the buffer for the questions to a mod's service, and exports the function
/// `service_io_buffer` that gives its address. A module that exports `kjk_service_call` calls
/// it once at its top level, besides `export_io_buffer!`.
#[macro_export]
macro_rules! export_service_buffer {
    () => {
        #[repr(C, align(8))]
        struct KjkServiceBuffer([u8; $crate::wasm::SERVICE_IO_BYTES]);

        static mut KJK_SERVICE_BUFFER: KjkServiceBuffer =
            KjkServiceBuffer([0; $crate::wasm::SERVICE_IO_BYTES]);

        #[unsafe(no_mangle)]
        pub extern "C" fn service_io_buffer() -> *mut u8 {
            (&raw mut KJK_SERVICE_BUFFER).cast()
        }
    };
}

/// The functions of `kjk.store@1`, for a mod to call. An error is one of the `SIM_ERR_*`
/// numbers.
#[cfg(target_arch = "wasm32")]
pub mod store {
    use super::{MOST_VALUE_BYTES, Value};
    use crate::wasm::{SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND};

    #[link(wasm_import_module = "kjk_store_v1")]
    unsafe extern "C" {
        fn kv_get(scope: u32, key: *const u8, key_len: u32, out: *mut u8, cap: u32) -> i32;
        fn kv_set(scope: u32, key: *const u8, key_len: u32, value: *const u8, len: u32) -> i32;
        fn kv_remove(scope: u32, key: *const u8, key_len: u32) -> i32;
        fn kv_read_exported(
            scope: u32,
            of: *const u8,
            of_len: u32,
            key: *const u8,
            key_len: u32,
            out: *mut u8,
            cap: u32,
        ) -> i32;
        fn comp_get(component: u32, entity: u32, out: *mut u8, cap: u32) -> i32;
        fn comp_set(component: u32, entity: u32, row: *const u8, len: u32) -> i32;
        fn comp_remove(component: u32, entity: u32) -> i32;
        fn rng_u32(out: *mut u32) -> i32;
    }

    /// Room for one value.
    pub type Buffer = [u8; MOST_VALUE_BYTES];

    /// Room for one value, empty.
    pub const EMPTY: Buffer = [0; MOST_VALUE_BYTES];

    fn length(status: i32) -> Result<Option<usize>, i32> {
        match status {
            SIM_ERR_NOT_FOUND => Ok(None),
            error if error < 0 => Err(error),
            length => Ok(Some(length as usize)),
        }
    }

    /// The value of `key`, read into `buffer`. `None` when the mod keeps no such value.
    pub fn get<'a>(
        scope: u32,
        key: &str,
        buffer: &'a mut Buffer,
    ) -> Result<Option<Value<'a>>, i32> {
        // SAFETY: the host defines the import with this signature and writes at most `cap`
        // bytes.
        let status = unsafe {
            kv_get(
                scope,
                key.as_ptr(),
                key.len() as u32,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
            )
        };
        Ok(length(status)?.and_then(|length| Value::decode(&buffer[..length])))
    }

    /// Keeps `value` as `key`.
    pub fn set(scope: u32, key: &str, value: Value<'_>) -> Result<(), i32> {
        let mut buffer = EMPTY;
        let length = value.encode(&mut buffer).ok_or(SIM_ERR_INVALID_CMD)?;
        // SAFETY: the host defines the import with this signature and only reads.
        let status = unsafe {
            kv_set(
                scope,
                key.as_ptr(),
                key.len() as u32,
                buffer.as_ptr(),
                length as u32,
            )
        };
        if status < 0 { Err(status) } else { Ok(()) }
    }

    /// Forgets `key`. Whether it was there.
    pub fn remove(scope: u32, key: &str) -> Result<bool, i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        let status = unsafe { kv_remove(scope, key.as_ptr(), key.len() as u32) };
        if status < 0 {
            Err(status)
        } else {
            Ok(status > 0)
        }
    }

    /// The value of `key` of another mod, which has to export it (`[kv] exported_prefixes`).
    pub fn read_exported<'a>(
        of: &str,
        scope: u32,
        key: &str,
        buffer: &'a mut Buffer,
    ) -> Result<Option<Value<'a>>, i32> {
        // SAFETY: the host defines the import with this signature and writes at most `cap`
        // bytes.
        let status = unsafe {
            kv_read_exported(
                scope,
                of.as_ptr(),
                of.len() as u32,
                key.as_ptr(),
                key.len() as u32,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
            )
        };
        Ok(length(status)?.and_then(|length| Value::decode(&buffer[..length])))
    }

    /// Reads the row of the mod's component `component` of `entity` into `row`, and gives its
    /// length.
    pub fn component(component: u32, entity: u32, row: &mut [u8]) -> Result<Option<usize>, i32> {
        // SAFETY: the host defines the import with this signature and writes at most `cap`
        // bytes.
        length(unsafe { comp_get(component, entity, row.as_mut_ptr(), row.len() as u32) })
    }

    /// Sets the row of the mod's component `component` of `entity`.
    pub fn set_component(component: u32, entity: u32, row: &[u8]) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        let status = unsafe { comp_set(component, entity, row.as_ptr(), row.len() as u32) };
        if status < 0 { Err(status) } else { Ok(()) }
    }

    /// Takes the row of the mod's component `component` from `entity`. Whether it had one.
    pub fn remove_component(component: u32, entity: u32) -> Result<bool, i32> {
        // SAFETY: the host defines the import with this signature.
        let status = unsafe { comp_remove(component, entity) };
        if status < 0 {
            Err(status)
        } else {
            Ok(status > 0)
        }
    }

    /// A random number. Every run of the same game gives the same one.
    pub fn random() -> Result<u32, i32> {
        let mut out = 0;
        // SAFETY: the host defines the import with this signature and writes 4 bytes.
        let status = unsafe { rng_u32(&raw mut out) };
        if status < 0 { Err(status) } else { Ok(out) }
    }
}

/// The functions of `kjk.interop@1`, for a mod to call. An error is one of the `SIM_ERR_*`
/// numbers.
#[cfg(target_arch = "wasm32")]
pub mod interop {
    use crate::NO_ID;

    #[link(wasm_import_module = "kjk_interop_v1")]
    unsafe extern "C" {
        fn service_has(interface: *const u8, interface_len: u32) -> i32;
        fn service_call(
            interface: *const u8,
            interface_len: u32,
            method: u32,
            request: *const u8,
            request_len: u32,
            out: *mut u8,
            cap: u32,
        ) -> i32;
        fn emit_event(
            topic: *const u8,
            topic_len: u32,
            payload: *const u8,
            payload_len: u32,
            first: u32,
            second: u32,
        ) -> i32;
        fn emit_notice(seat: u32, tag: u32, payload: *const u8, payload_len: u32) -> i32;
        #[link_name = "permanent_id"]
        fn read_permanent_id(id: u32, out: *mut u64) -> i32;
        #[link_name = "entity_of"]
        fn read_entity_of(permanent: u64, out: *mut u32) -> i32;
    }

    /// The permanent number of a character, a ship or another thing in an area. Nothing else
    /// ever gets it, on any server of the same world. Use it in a log and in tables.
    pub fn permanent_id(id: u32) -> Result<u64, i32> {
        let mut permanent = 0;
        // SAFETY: the host defines the import with this signature and writes 8 bytes.
        let status = unsafe { read_permanent_id(id, &mut permanent) };
        if status < 0 {
            Err(status)
        } else {
            Ok(permanent)
        }
    }

    /// Whose permanent number this is. The character or the thing can be somewhere else, or
    /// it can be gone.
    pub fn entity_of(permanent: u64) -> Result<u32, i32> {
        let mut id = NO_ID;
        // SAFETY: the host defines the import with this signature and writes 4 bytes.
        let status = unsafe { read_entity_of(permanent, &mut id) };
        if status < 0 { Err(status) } else { Ok(id) }
    }

    /// Whether a mod of the profile answers questions to `interface`, such as
    /// `kjk.bounty_prices@1`.
    pub fn has_service(interface: &str) -> bool {
        // SAFETY: the host defines the import with this signature and only reads.
        unsafe { service_has(interface.as_ptr(), interface.len() as u32) == 1 }
    }

    /// Asks `interface` with `method` (`super::method`) and writes the answer into `out`. Gives
    /// the length of the answer. An error is one of the `RPC_ERR_*` numbers.
    pub fn call(
        interface: &str,
        method: u32,
        request: &[u8],
        out: &mut [u8],
    ) -> Result<usize, i32> {
        // SAFETY: the host defines the import with this signature and writes at most `cap`
        // bytes.
        let status = unsafe {
            service_call(
                interface.as_ptr(),
                interface.len() as u32,
                method,
                request.as_ptr(),
                request.len() as u32,
                out.as_mut_ptr(),
                out.len() as u32,
            )
        };
        if status < 0 {
            Err(status)
        } else {
            Ok(status as usize)
        }
    }

    /// Sends an event to every mod that listens to `topic`.
    pub fn send(topic: &str, payload: &[u8], actors: [Option<u32>; 2]) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        let status = unsafe {
            emit_event(
                topic.as_ptr(),
                topic.len() as u32,
                payload.as_ptr(),
                payload.len() as u32,
                actors[0].unwrap_or(NO_ID),
                actors[1].unwrap_or(NO_ID),
            )
        };
        if status < 0 { Err(status) } else { Ok(()) }
    }

    /// Tells the player in `seat` something, or every player with `NOTICE_SEAT_BROADCAST`. The
    /// mod's own code in the players' games receives it.
    pub fn notify(seat: u8, tag: u16, payload: &[u8]) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        let status = unsafe {
            emit_notice(
                u32::from(seat),
                u32::from(tag),
                payload.as_ptr(),
                payload.len() as u32,
            )
        };
        if status < 0 { Err(status) } else { Ok(()) }
    }
}
