//! The names and sizes of the WASM mod interface (`docs/WASM.md`).
//!
//! A WASM mod is a module built for `wasm32-unknown-unknown`. It exports its
//! memory as `memory`, a function `init_post_load` that the host runs once
//! after loading it, a function `io_buffer` that returns the address of
//! `IO_BYTES` bytes of its memory, and one function for each hook it
//! offers. It may import only the trig functions below.
//!
//! Every hook function has the C signature
//! `extern "C" fn(input: *const u8, input_len: u32, output: *mut u8, output_len: u32) -> i32`.
//! The host writes the hook's inputs at `input` and the value the hook
//! fills in at `output`, both inside the I/O buffer. The function changes
//! the value at `output` in place and returns 0. Any other return value is
//! a fault, and the host then keeps the value as it was before the call.
//!
//! What each hook receives and fills in:
//! - `kjk_on_damage`: the input is a `DamageCtx` followed by the target's
//!   running effects as `LastingView`s. The output is a `DamageMod`.
//! - `kjk_tick`: the input is a `StatusStep`, which names the step and the
//!   number of entries `count`. The output is `count` `StatusEntry`s
//!   followed by `count` `StatDelta`s, all zero. One call covers at most
//!   `MOST_STATUS_ENTRIES` entries. The host calls the hook several times
//!   in one step when the step has more entries. `status_call` reads the
//!   call's values for a Rust mod.
//! - `kjk_apply`: the input is a `CastCtx`. The output is an `EffectCmds`.
//! - `kjk_score`: the input is an `AiView`. The output is a `TacticBids`.
//! - `kjk_eval_move`: the input is a `MoveActor`. The output is a `MoveMod`.
//!
//! The output starts at the first multiple of 8 bytes after the end of the
//! input.

use crate::{StatDelta, StatusEntry};

/// The module that a mod's imports name.
pub const IMPORT_MODULE: &str = "kjk";

/// The import `sin_cos_deg(degrees: f32) -> u64`. The low 32 bits of the
/// result are the sine's bits and the high 32 bits the cosine's
/// (`collision::trig::sin_cos_deg`).
pub const IMPORT_SIN_COS_DEG: &str = "sin_cos_deg";

/// The import `sin_cos(radians: f32) -> u64`, packed as `sin_cos_deg`'s
/// result is (`collision::trig::sin_cos`).
pub const IMPORT_SIN_COS: &str = "sin_cos";

/// The import `atan2_deg(y: f32, x: f32) -> f32`
/// (`collision::trig::atan2_deg`). When `y` or `x` is infinite or NaN the
/// result is 0, as `sin_cos_deg` treats such an angle as 0.
pub const IMPORT_ATAN2_DEG: &str = "atan2_deg";

/// The current mod ABI version (Phase 2B.3: adds `kjk_component_tick`,
/// `DamageCtx::spell`/`lasting_count`/`comp_count`, and component buffers).
/// Every WASM mod must export `EXPORT_ABI_VERSION` returning this exact number.
pub const ABI_VERSION: u32 = 3;

/// The exported memory.
pub const EXPORT_MEMORY: &str = "memory";

/// The function `kjk_abi_version() -> u32` that returns the `ABI_VERSION`
/// the module was built against.
pub const EXPORT_ABI_VERSION: &str = "kjk_abi_version";

/// The function `init_post_load()` that the host runs once after loading
/// the module, before it saves the module's image.
pub const EXPORT_INIT: &str = "init_post_load";

/// The function `io_buffer() -> *mut u8` that returns the address of the
/// module's I/O buffer. The address must be a multiple of 8, and the
/// buffer must have `IO_BYTES` bytes.
pub const EXPORT_IO: &str = "io_buffer";

/// The damage hook's function.
pub const EXPORT_DAMAGE: &str = "kjk_on_damage";

/// The status hook's function.
pub const EXPORT_STATUS: &str = "kjk_tick";

/// The power hook's function.
pub const EXPORT_POWER: &str = "kjk_apply";

/// The enemy tactic hook's function.
pub const EXPORT_TACTIC: &str = "kjk_score";

/// The lightsaber move hook's function.
pub const EXPORT_SABER_MOVE: &str = "kjk_eval_move";

/// The mod action hook's function.
pub const EXPORT_ACTION: &str = "kjk_on_action";

/// The component tick hook's function.
pub const EXPORT_COMPONENT_TICK: &str = "kjk_component_tick";

/// The size of a mod's I/O buffer in bytes. A call of the enemy tactic hook
/// takes 1,116 bytes, and a call of the status hook with
/// `MOST_STATUS_ENTRIES` entries takes 4,096 bytes.
pub const IO_BYTES: usize = 4096;

/// The input of one call of the status hook `kjk_tick`. The step is `dt_ms`
/// long and ends at `now_ms`. `count` is the number of entries in the
/// call's output, at most `MOST_STATUS_ENTRIES`.
///
/// The layout is 16 bytes with an alignment of 8: `now_ms` at byte 0,
/// `dt_ms` at byte 8 and `count` at byte 12.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusStep {
    pub now_ms: u64,
    pub dt_ms: u32,
    pub count: u32,
}

/// The input of one call of the component tick hook `kjk_component_tick`.
/// The step is `dt_ms` long and ends at `now_ms`. `comp_index` is the 0-based
/// index of the component among the mod's declared components. `count` is the
/// number of rows in this batch, and `stride` is the padded row size (multiple
/// of 4 bytes) of each row slot in the output buffer.
///
/// The layout is 24 bytes with an alignment of 8: `now_ms` at byte 0,
/// `dt_ms` at byte 8, `comp_index` at byte 12, `count` at byte 14, `stride`
/// at byte 16, `reserved` at byte 18, `pad` at byte 20.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ComponentStep {
    pub now_ms: u64,
    pub dt_ms: u32,
    pub comp_index: u16,
    pub count: u16,
    pub stride: u16,
    pub reserved: u16,
    pub pad: u32,
}

/// Header preceding each component row in a `kjk_component_tick` output batch.
/// Immediately followed by `step.stride` bytes of row data (the first `len`
/// bytes are meaningful). Setting `flags |= COMP_FLAG_REMOVE` deletes the row.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ComponentRowHeader {
    pub entity: u32,
    pub len: u16,
    pub flags: u16,
}

/// Flag bit in `ComponentRowHeader::flags` asking the host to delete this row.
pub const COMP_FLAG_REMOVE: u16 = 1;

/// Rounds `n` up to a multiple of 4 bytes.
#[inline]
pub const fn align4(n: usize) -> usize {
    n.div_ceil(4) * 4
}

/// Maximum number of rows that fit in one `kjk_component_tick` call for a
/// component with padded `stride` bytes per row.
#[inline]
pub const fn most_component_rows(stride: usize) -> usize {
    let per_row = size_of::<ComponentRowHeader>() + stride + size_of::<StatDelta>();
    let avail = IO_BYTES - output_offset(size_of::<ComponentStep>());
    match avail.checked_div(per_row) {
        Some(n) => n,
        None => 0,
    }
}

/// Byte offset of the `StatDelta` array inside a `kjk_component_tick` output
/// buffer of `count` rows with padded `stride`.
#[inline]
pub const fn component_deltas_offset(count: usize, stride: usize) -> usize {
    count * (size_of::<ComponentRowHeader>() + stride)
}

/// The most entries one call of the status hook covers: 85. The call's
/// input and output then fit the I/O buffer. The host splits a step with
/// more entries into calls of at most this many, in order, with the same
/// `now_ms` and `dt_ms`.
pub const MOST_STATUS_ENTRIES: usize =
    (IO_BYTES - size_of::<StatusStep>()) / (size_of::<StatusEntry>() + size_of::<StatDelta>());

/// The values of one call of the status hook, as `status_call` reads them.
/// `entries[i]` is one running lasting effect and `out[i]` is what the hook
/// adds to its bearer. The hook may change the slot of each entry and must
/// leave `bearer` and `reserved` alone. The host ignores what the hook
/// writes there.
pub struct StatusCall<'a> {
    pub now_ms: u64,
    pub dt_ms: u32,
    pub entries: &'a mut [StatusEntry],
    pub out: &'a mut [StatDelta],
}

/// The values of a call of `kjk_tick`, from the hook function's `input`
/// and `output` arguments. A count above `MOST_STATUS_ENTRIES` is read as
/// `MOST_STATUS_ENTRIES`.
///
/// # Safety
/// `input` and `output` must be the addresses the host passed to
/// `kjk_tick`, and nothing else may refer to the output while the result
/// lives.
pub unsafe fn status_call<'a>(input: *const u8, output: *mut u8) -> StatusCall<'a> {
    // SAFETY: the host writes a `StatusStep` at `input`, aligned to 8.
    let step = unsafe { input.cast::<StatusStep>().read() };
    let count = (step.count as usize).min(MOST_STATUS_ENTRIES);
    let deltas = count * size_of::<StatusEntry>();
    // SAFETY: the host writes `count` entries at `output`, aligned to 8, and
    // `count` deltas right after them.
    let (entries, out) = unsafe {
        (
            core::slice::from_raw_parts_mut(output.cast::<StatusEntry>(), count),
            core::slice::from_raw_parts_mut(output.add(deltas).cast::<StatDelta>(), count),
        )
    };
    StatusCall {
        now_ms: step.now_ms,
        dt_ms: step.dt_ms,
        entries,
        out,
    }
}

/// The offset of a hook's output from the start of its input, for an
/// input of `input_len` bytes.
pub const fn output_offset(input_len: usize) -> usize {
    input_len.div_ceil(8) * 8
}

/// The most numbers the host passes to `init_post_load`.
///
/// Before the host runs `init_post_load`, it writes the mod's init numbers
/// at the start of the I/O buffer. The first 4 bytes are the count as a
/// little-endian `u32`, and the next 4 bytes are 0. Each number follows as
/// a little-endian `f64`, at offset `INIT_NUMBERS_AT + 8 * index`. The
/// numbers are the mod's rule numbers that `mod.toml` lists in
/// `[wasm].rules`, in that order, followed by the row numbers of the labels
/// it lists in `[wasm].rows`, in that order. A rule that the rule book does
/// not have is written as NaN, and so is a label that no row has.
///
/// The buffer is overwritten by the first hook call, so a mod copies the
/// numbers it needs into its own statics in `init_post_load`. The host
/// saves the module's image after `init_post_load`, so the statics keep
/// these values in every call.
pub const MOST_INIT_NUMBERS: usize = 64;

/// The offset in the I/O buffer of the first init number.
pub const INIT_NUMBERS_AT: usize = 8;

/// The init numbers in `buffer`, the start of a module's I/O buffer as the
/// host leaves it before `init_post_load`: the count, then each number.
/// A count above `MOST_INIT_NUMBERS` reads as `MOST_INIT_NUMBERS`.
pub fn init_numbers(buffer: &[u8; IO_BYTES]) -> impl Iterator<Item = f64> + '_ {
    let mut count = [0; 4];
    count.copy_from_slice(&buffer[..4]);
    let count = (u32::from_le_bytes(count) as usize).min(MOST_INIT_NUMBERS);
    (0..count).map(|index| {
        let at = INIT_NUMBERS_AT + 8 * index;
        let mut number = [0; 8];
        number.copy_from_slice(&buffer[at..at + 8]);
        f64::from_le_bytes(number)
    })
}

/// Writes `numbers` as the init numbers at the start of `buffer`, as the
/// host does before `init_post_load`. Numbers past `MOST_INIT_NUMBERS` are
/// left out.
pub fn put_init_numbers(buffer: &mut [u8], numbers: &[f64]) {
    let numbers = &numbers[..numbers.len().min(MOST_INIT_NUMBERS)];
    buffer[..4].copy_from_slice(&(numbers.len() as u32).to_le_bytes());
    buffer[4..INIT_NUMBERS_AT].fill(0);
    for (index, number) in numbers.iter().enumerate() {
        let at = INIT_NUMBERS_AT + 8 * index;
        buffer[at..at + 8].copy_from_slice(&number.to_le_bytes());
    }
}

/// The trig functions that the host provides, for a mod to call.
#[cfg(target_arch = "wasm32")]
pub mod host {
    #[link(wasm_import_module = "kjk")]
    unsafe extern "C" {
        #[link_name = "sin_cos_deg"]
        fn import_sin_cos_deg(degrees: f32) -> u64;
        #[link_name = "sin_cos"]
        fn import_sin_cos(radians: f32) -> u64;
        #[link_name = "atan2_deg"]
        fn import_atan2_deg(y: f32, x: f32) -> f32;
    }

    fn unpack(both: u64) -> (f32, f32) {
        (
            f32::from_bits(both as u32),
            f32::from_bits((both >> 32) as u32),
        )
    }

    /// The sine and cosine of `degrees`.
    pub fn sin_cos_deg(degrees: f32) -> (f32, f32) {
        // SAFETY: the host defines the import with this signature.
        unpack(unsafe { import_sin_cos_deg(degrees) })
    }

    /// The sine and cosine of `radians`.
    pub fn sin_cos(radians: f32) -> (f32, f32) {
        // SAFETY: the host defines the import with this signature.
        unpack(unsafe { import_sin_cos(radians) })
    }

    /// The angle of the vector (`x`, `y`) in degrees.
    pub fn atan2_deg(y: f32, x: f32) -> f32 {
        // SAFETY: the host defines the import with this signature.
        unsafe { import_atan2_deg(y, x) }
    }
}

/// Defines a mod's I/O buffer of `IO_BYTES` bytes, aligned to 8, and exports
/// the function `io_buffer` that returns its address. A mod's module calls
/// it once at its top level.
#[macro_export]
macro_rules! export_io_buffer {
    () => {
        #[repr(C, align(8))]
        struct KjkIoBuffer([u8; $crate::wasm::IO_BYTES]);

        static mut KJK_IO_BUFFER: KjkIoBuffer = KjkIoBuffer([0; $crate::wasm::IO_BYTES]);

        #[unsafe(no_mangle)]
        pub extern "C" fn io_buffer() -> *mut u8 {
            (&raw mut KJK_IO_BUFFER).cast()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn kjk_abi_version() -> u32 {
            $crate::wasm::ABI_VERSION
        }

        /// The init numbers the host wrote into the I/O buffer before
        /// `init_post_load` (`mod_abi::wasm::init_numbers`). They are there
        /// only while `init_post_load` runs.
        #[allow(dead_code)]
        fn kjk_init_numbers() -> impl Iterator<Item = f64> {
            // SAFETY: the guest runs on one thread, and the host does not
            // touch the buffer while the guest runs.
            $crate::wasm::init_numbers(unsafe { &(*(&raw const KJK_IO_BUFFER)).0 })
        }
    };
}
