//! Binary data for scripts ([`Binary`]).
//!
//! A script that shares rows, events or services with a WASM module needs the same bytes as the
//! module, and a text cannot hold every byte. Numbers are written with their lowest byte first,
//! as in the memory of a module.

use std::sync::Arc;

use rhai::{Array, Dynamic, Engine, EvalAltResult, ImmutableString};
use sim_core::cold_cx::canon_f32;

use crate::bridge::{charge, rhai_err};

/// The most bytes that one value has. The request of a service has as many at most.
pub const MOST_BINARY_BYTES: usize = mod_abi::wasm::MAX_SERVICE_PAYLOAD_BYTES;

/// How many bytes a script gets or copies for one operation.
const BYTES_OF_OP: usize = 16;

type Answer<T> = Result<T, Box<EvalAltResult>>;

/// The type `binary` of a script. Copies share the memory until one of them changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Binary(Arc<Vec<u8>>);

impl Binary {
    /// `None` when they are too many.
    pub fn new(bytes: Vec<u8>) -> Option<Self> {
        (bytes.len() <= MOST_BINARY_BYTES).then(|| Self(Arc::new(bytes)))
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    /// `bytes` for a script, which pays for the memory.
    pub(crate) fn paid(bytes: &[u8]) -> Answer<Self> {
        pay(bytes.len())?;
        Self::new(bytes.to_vec()).ok_or_else(too_many)
    }

    /// The bytes of `value`, when it is a text or has the type `binary`.
    pub(crate) fn read<R>(value: &Dynamic, read: impl FnOnce(&[u8]) -> R) -> Option<R> {
        if let Some(bytes) = value.read_lock::<Binary>() {
            return Some(read(bytes.as_slice()));
        }
        let text = value.read_lock::<ImmutableString>()?;
        Some(read(text.as_bytes()))
    }

    fn add(&mut self, more: &[u8]) -> Answer<()> {
        if self.0.len() + more.len() > MOST_BINARY_BYTES {
            return Err(too_many());
        }
        self.changed(more.len())?.extend_from_slice(more);
        Ok(())
    }

    /// The bytes, to change them. The script pays for `more` new ones, and for a copy when
    /// another value has the same memory.
    fn changed(&mut self, more: usize) -> Answer<&mut Vec<u8>> {
        let is_shared = Arc::get_mut(&mut self.0).is_none();
        pay(more + if is_shared { self.0.len() } else { 0 })?;
        Ok(Arc::make_mut(&mut self.0))
    }

    fn get<const N: usize>(&self, at: i64) -> Answer<[u8; N]> {
        let from = usize::try_from(at).ok();
        let found = from.and_then(|from| self.0.get(from..)?.first_chunk());
        (found.copied()).ok_or_else(|| {
            rhai_err(format!(
                "the bytes from {at} to {} are not all there, because there are only {}",
                at.saturating_add(N as i64 - 1),
                self.0.len()
            ))
        })
    }
}

fn pay(bytes: usize) -> Answer<()> {
    match bytes / BYTES_OF_OP {
        0 => Ok(()),
        ops => charge(ops),
    }
}

fn too_many() -> Box<EvalAltResult> {
    rhai_err(format!("a value has at most {MOST_BINARY_BYTES} bytes"))
}

fn byte(value: i64) -> Answer<u8> {
    u8::try_from(value).map_err(|_| rhai_err(format!("a byte is from 0 to 255, not {value}")))
}

fn of_length(length: i64) -> Answer<Binary> {
    let length = usize::try_from(length).map_err(|_| rhai_err("a length is not negative"))?;
    if length > MOST_BINARY_BYTES {
        return Err(too_many());
    }
    pay(length)?;
    Ok(Binary(Arc::new(vec![0; length])))
}

fn of_numbers(numbers: Array) -> Answer<Binary> {
    let number = |value: Dynamic| {
        let value = (value.as_int()).map_err(|_| rhai_err("the bytes are whole numbers"))?;
        byte(value)
    };
    pay(numbers.len())?;
    let bytes = numbers
        .into_iter()
        .map(number)
        .collect::<Answer<Vec<_>>>()?;
    Binary::new(bytes).ok_or_else(too_many)
}

/// Gives the type `binary` and its functions to a script engine.
pub(crate) fn register(engine: &mut Engine) {
    engine.register_type_with_name::<Binary>("binary");
    engine.register_fn("binary", Binary::default);
    engine.register_fn("binary", of_length);
    engine.register_fn("binary", of_numbers);
    engine.register_fn("binary", |text: &str| Binary::paid(text.as_bytes()));

    engine.register_fn("==", |a: Binary, b: Binary| a == b);
    engine.register_fn("!=", |a: Binary, b: Binary| a != b);
    let len = |bytes: &mut Binary| bytes.0.len() as i64;
    engine.register_fn("len", len);
    engine.register_get("len", len);
    engine.register_indexer_get(|bytes: &mut Binary, at: i64| -> Answer<i64> {
        bytes.get::<1>(at).map(|[value]| i64::from(value))
    });
    engine.register_indexer_set(|bytes: &mut Binary, at: i64, value: i64| -> Answer<()> {
        bytes.get::<1>(at)?;
        bytes.changed(0)?[at as usize] = byte(value)?;
        Ok(())
    });

    engine.register_fn("read_u16", |bytes: &mut Binary, at: i64| {
        (bytes.get(at)).map(|value| i64::from(u16::from_le_bytes(value)))
    });
    engine.register_fn("read_u32", |bytes: &mut Binary, at: i64| {
        (bytes.get(at)).map(|value| i64::from(u32::from_le_bytes(value)))
    });
    engine.register_fn("read_i32", |bytes: &mut Binary, at: i64| {
        (bytes.get(at)).map(|value| i64::from(i32::from_le_bytes(value)))
    });
    engine.register_fn("read_i64", |bytes: &mut Binary, at: i64| {
        bytes.get(at).map(i64::from_le_bytes)
    });
    engine.register_fn("read_f32", |bytes: &mut Binary, at: i64| {
        (bytes.get(at)).map(|value| f32::from_bits(canon_f32(f32::from_le_bytes(value))))
    });

    engine.register_fn("push", |bytes: &mut Binary, value: i64| {
        bytes.add(&[byte(value)?])
    });
    macro_rules! push_whole {
        ($($name:literal: $number:ty),+ $(,)?) => {$(
            engine.register_fn($name, |bytes: &mut Binary, value: i64| {
                let value = <$number>::try_from(value).map_err(|_| {
                    let (least, most) = (<$number>::MIN, <$number>::MAX);
                    rhai_err(format!("the number is from {least} to {most}, not {value}"))
                })?;
                bytes.add(&value.to_le_bytes())
            });
        )+};
    }
    push_whole!("push_u16": u16, "push_u32": u32, "push_i32": i32, "push_i64": i64);
    engine.register_fn("push_f32", |bytes: &mut Binary, value: f32| {
        bytes.add(&canon_f32(value).to_le_bytes())
    });
    engine.register_fn("append", |bytes: &mut Binary, more: Binary| {
        bytes.add(more.as_slice())
    });
    engine.register_fn("append", |bytes: &mut Binary, text: &str| {
        bytes.add(text.as_bytes())
    });

    engine.register_fn("slice", |bytes: &mut Binary, at: i64, length: i64| {
        let part = (usize::try_from(at).ok())
            .zip(usize::try_from(length).ok())
            .and_then(|(at, length)| bytes.0.get(at..at.checked_add(length)?));
        Binary::paid(part.ok_or_else(|| {
            let all = bytes.0.len();
            rhai_err(format!(
                "there are no {length} bytes from {at} on, because there are only {all}"
            ))
        })?)
    });
    engine.register_fn("to_text", |bytes: &mut Binary| -> Answer<String> {
        pay(bytes.0.len())?;
        let text = std::str::from_utf8(&bytes.0);
        (text.map(str::to_owned)).map_err(|_| rhai_err("the bytes are no text"))
    });
    engine.register_fn("to_array", |bytes: &mut Binary| -> Answer<Array> {
        charge(bytes.0.len())?;
        let numbers = bytes.0.iter();
        Ok(numbers
            .map(|value| Dynamic::from(i64::from(*value)))
            .collect())
    });
}
