//! kjk's tally of the graphics card's memory by what it holds. When the
//! environment variable `KJK_GPU_TALLY` is set, the Metal backend notes every
//! buffer, texture and acceleration structure it makes, with its label and
//! the bytes Metal allocated for it, and forgets it when it is destroyed.
//! `report` gives what is alive, summed by kind and label. Without the
//! variable nothing is noted.

use std::collections::HashMap;
use std::string::String;
use std::sync::{Mutex, OnceLock};
use std::vec::Vec;

/// What a noted resource is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Buffer,
    Texture,
    AccelerationStructure,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Buffer => "buffer",
            Kind::Texture => "texture",
            Kind::AccelerationStructure => "acceleration structure",
        }
    }
}

/// The resources alive, by the address of their Metal object.
static LIVE: Mutex<Option<HashMap<usize, (Kind, String, u64)>>> = Mutex::new(None);

/// Whether `KJK_GPU_TALLY` asked for the tally.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KJK_GPU_TALLY").is_some())
}

pub(crate) fn add(key: usize, kind: Kind, label: Option<&str>, bytes: u64) {
    let mut live = LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    live.get_or_insert_with(HashMap::new).insert(
        key,
        (kind, String::from(label.unwrap_or("(no label)")), bytes),
    );
}

pub(crate) fn remove(key: usize) {
    let mut live = LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(live) = live.as_mut() {
        live.remove(&key);
    }
}

/// One line of the report: a kind and a label, how many resources of them
/// are alive, and their bytes.
#[derive(Clone, Debug)]
pub struct Line {
    pub kind: Kind,
    pub label: String,
    pub count: u32,
    pub bytes: u64,
}

/// The resources alive now, summed by kind and label, the largest first.
pub fn report() -> Vec<Line> {
    let live = LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut sums: HashMap<(Kind, &str), (u32, u64)> = HashMap::new();
    for (kind, label, bytes) in live.iter().flat_map(|live| live.values()) {
        let sum = sums.entry((*kind, label.as_str())).or_default();
        sum.0 += 1;
        sum.1 += bytes;
    }
    let mut lines: Vec<Line> = sums
        .into_iter()
        .map(|((kind, label), (count, bytes))| Line {
            kind,
            label: String::from(label),
            count,
            bytes,
        })
        .collect();
    lines.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    lines
}
