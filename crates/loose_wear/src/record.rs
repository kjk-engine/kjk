//! Records of play (`KJK_LOOSE_RECORD`): the animated skeleton that each
//! solved body's solvers read in each frame of one run of the game.
//!
//! A record is binary. It starts with `MAGIC`, and each step of each body
//! follows as one frame of little-endian numbers:
//!
//! - the length of the body model's name (u16), and the name;
//! - the body's root entity (u64), `u64::MAX` for none;
//! - the game time (f64, milliseconds);
//! - the seconds stepped (f32), NaN for a reset;
//! - the floor's height (f32), NaN for none;
//! - how far the body rose up stairs (f32, metres);
//! - the flags (u8): `WIND` when the wind is known, `V2` for a record of v2
//!   of robe physics;
//! - the wind (3 × f32, metres per second);
//! - the model's place in the world (7 × f32, place then turn);
//! - the number of nodes (u32), and each node's frame in its parent's
//!   (7 × f32 each);
//! - with the flag `PUFFS`, the number of puffs of air near the body (u16),
//!   and each puff as its kind (u8: 0 a blast, 1 a swirl, 2 a blade) and
//!   `PUFF_FLOATS` numbers (`puff_numbers`);
//! - with the flag `HEAD`, the length of the head model's name (u16) and
//!   the name. The nodes then hold the head model's root and nodes after
//!   the body's, which its hair is made on.
//!
//! The records made before this format are JSON lines with the same
//! values, and read the same way.

use std::io::Write;
use std::path::Path;

use glam::Vec3;
use loose::Puff;

/// The first bytes of a binary record.
pub const MAGIC: &[u8; 8] = b"KJKLREC1";

const WIND: u8 = 1;
const V2: u8 = 2;
const PUFFS: u8 = 4;
const HEAD: u8 = 8;
/// The numbers each puff is written with, the most a kind needs.
const PUFF_FLOATS: usize = 13;

/// One step of one body.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The body model's name, lowercase.
    pub model: String,
    pub body: Option<u64>,
    pub ms: f64,
    /// `None` for a reset to the target pose.
    pub dt: Option<f32>,
    pub floor: Option<f32>,
    pub risen: f32,
    pub wind: Option<[f32; 3]>,
    /// Whether v2 of robe physics wrote it. A record of v1 also holds its
    /// generated skirt bones, after the model's own nodes.
    pub v2: bool,
    pub root: [f32; 7],
    /// Each node's frame in its parent's, 7 numbers each.
    pub locals: Vec<f32>,
    /// The puffs of air near the body that the step met: the Force powers',
    /// the grenades' and the blades' (`loose::Puff`).
    pub puffs: Vec<Puff>,
    /// The head model hung on the body, lowercase, when the record holds
    /// its nodes after the body's.
    pub head: Option<String>,
}

/// A puff's kind and its numbers, as a record keeps them.
fn puff_numbers(puff: &Puff) -> (u8, [f32; PUFF_FLOATS]) {
    let mut numbers = [0.0; PUFF_FLOATS];
    let (kind, values): (u8, Vec<f32>) = match *puff {
        Puff::Blast {
            centre,
            way,
            front,
            speed,
            reach,
            age,
        } => (
            0,
            [centre.to_array(), way.to_array()]
                .concat()
                .into_iter()
                .chain([front, speed, reach, age])
                .collect(),
        ),
        Puff::Swirl {
            centre,
            speed,
            reach,
        } => (
            1,
            centre
                .to_array()
                .into_iter()
                .chain([speed, reach])
                .collect(),
        ),
        Puff::Blade {
            ends,
            speeds,
            reach,
        } => (
            2,
            [ends[0], ends[1], speeds[0], speeds[1]]
                .iter()
                .flat_map(|v| v.to_array())
                .chain([reach])
                .collect(),
        ),
    };
    numbers[..values.len()].copy_from_slice(&values);
    (kind, numbers)
}

/// The puff of kind `kind` with `numbers` (`puff_numbers`).
fn puff_of(kind: u8, n: &[f32]) -> Option<Puff> {
    let v = |at: usize| Vec3::new(n[at], n[at + 1], n[at + 2]);
    match kind {
        0 => Some(Puff::Blast {
            centre: v(0),
            way: v(3),
            front: n[6],
            speed: n[7],
            reach: n[8],
            age: n[9],
        }),
        1 => Some(Puff::Swirl {
            centre: v(0),
            speed: n[3],
            reach: n[4],
        }),
        2 => Some(Puff::Blade {
            ends: [v(0), v(3)],
            speeds: [v(6), v(9)],
            reach: n[12],
        }),
        _ => None,
    }
}

/// Writes `step` as one frame of a binary record.
pub fn write(out: &mut impl Write, step: &Step) -> std::io::Result<()> {
    let mut bytes = Vec::with_capacity(64 + 4 * step.locals.len());
    let name = step.model.as_bytes();
    bytes.extend((name.len() as u16).to_le_bytes());
    bytes.extend(name);
    bytes.extend(step.body.unwrap_or(u64::MAX).to_le_bytes());
    bytes.extend(step.ms.to_le_bytes());
    for value in [step.dt, step.floor] {
        bytes.extend(value.unwrap_or(f32::NAN).to_le_bytes());
    }
    bytes.extend(step.risen.to_le_bytes());
    let flags = (u8::from(step.wind.is_some()) * WIND)
        | (u8::from(step.v2) * V2)
        | (u8::from(!step.puffs.is_empty()) * PUFFS)
        | (u8::from(step.head.is_some()) * HEAD);
    bytes.push(flags);
    let floats = (step.wind.unwrap_or([0.0; 3]).iter())
        .chain(&step.root)
        .copied()
        .collect::<Vec<f32>>();
    bytes.extend(floats.iter().flat_map(|f| f.to_le_bytes()));
    bytes.extend(((step.locals.len() / 7) as u32).to_le_bytes());
    bytes.extend(step.locals.iter().flat_map(|f| f.to_le_bytes()));
    if !step.puffs.is_empty() {
        let count = step.puffs.len().min(usize::from(u16::MAX));
        bytes.extend((count as u16).to_le_bytes());
        for puff in &step.puffs[..count] {
            let (kind, numbers) = puff_numbers(puff);
            bytes.push(kind);
            bytes.extend(numbers.iter().flat_map(|f| f.to_le_bytes()));
        }
    }
    if let Some(head) = &step.head {
        let name = head.as_bytes();
        bytes.extend((name.len() as u16).to_le_bytes());
        bytes.extend(name);
    }
    out.write_all(&bytes)
}

/// The head model that the record at `path` holds for the first body
/// that wears body model `body`, the one a replay follows, if any.
pub fn head_of(path: &Path, body: &str) -> Result<Option<String>, String> {
    let steps = read(path)?;
    let mut worn = steps
        .iter()
        .filter(|step| step.model.eq_ignore_ascii_case(body));
    let Some(first) = worn.next() else {
        return Ok(None);
    };
    Ok(std::iter::once(first)
        .chain(worn)
        .filter(|step| step.body == first.body)
        .find_map(|step| step.head.clone()))
}

/// Every step of the record at `path`, binary or JSON lines.
pub fn read(path: &Path) -> Result<Vec<Step>, String> {
    let bytes = std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))?;
    match bytes.strip_prefix(MAGIC) {
        Some(frames) => read_binary(frames).map_err(|why| format!("{}: {why}", path.display())),
        None => read_lines(&bytes).map_err(|why| format!("{}: {why}", path.display())),
    }
}

/// The frames of a binary record. A last frame cut short, as when the game
/// stopped in the middle of writing it, is left out.
fn read_binary(mut bytes: &[u8]) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    while !bytes.is_empty() {
        match read_frame(&mut bytes) {
            Some(step) => steps.push(step),
            None => {
                tracing::warn!("the record's last frame is cut short and left out");
                break;
            }
        }
    }
    Ok(steps)
}

/// The frame at the start of `bytes`, which then start after it, or `None`
/// when it is cut short.
fn read_frame(bytes: &mut &[u8]) -> Option<Step> {
    fn take<'a>(bytes: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = bytes.split_at_checked(count)?;
        *bytes = rest;
        Some(taken)
    }
    fn f32s(bytes: &mut &[u8], count: usize) -> Option<Vec<f32>> {
        Some(
            (take(bytes, 4 * count)?.as_chunks::<4>().0.iter())
                .map(|b| f32::from_le_bytes(*b))
                .collect(),
        )
    }
    let some = |f: f32| (!f.is_nan()).then_some(f);
    let length = u16::from_le_bytes(take(bytes, 2)?.try_into().ok()?);
    let model = String::from_utf8_lossy(take(bytes, usize::from(length))?).into_owned();
    let body = u64::from_le_bytes(take(bytes, 8)?.try_into().ok()?);
    let ms = f64::from_le_bytes(take(bytes, 8)?.try_into().ok()?);
    let [dt, floor, risen] = f32s(bytes, 3)?[..] else {
        return None;
    };
    let flags = take(bytes, 1)?[0];
    let floats = f32s(bytes, 10)?;
    let nodes = u32::from_le_bytes(take(bytes, 4)?.try_into().ok()?);
    let locals = f32s(bytes, 7 * nodes as usize)?;
    let mut puffs = Vec::new();
    if flags & PUFFS != 0 {
        let count = u16::from_le_bytes(take(bytes, 2)?.try_into().ok()?);
        for _ in 0..count {
            let kind = take(bytes, 1)?[0];
            puffs.extend(puff_of(kind, &f32s(bytes, PUFF_FLOATS)?));
        }
    }
    let mut head = None;
    if flags & HEAD != 0 {
        let length = u16::from_le_bytes(take(bytes, 2)?.try_into().ok()?);
        head = Some(String::from_utf8_lossy(take(bytes, usize::from(length))?).into_owned());
    }
    Some(Step {
        model,
        body: (body != u64::MAX).then_some(body),
        ms,
        dt: some(dt),
        floor: some(floor),
        risen,
        wind: (flags & WIND != 0).then(|| [floats[0], floats[1], floats[2]]),
        v2: flags & V2 != 0,
        root: floats[3..10].try_into().ok()?,
        locals,
        puffs,
        head,
    })
}

fn read_lines(bytes: &[u8]) -> Result<Vec<Step>, String> {
    let text = std::str::from_utf8(bytes).map_err(|why| why.to_string())?;
    let mut steps = Vec::new();
    for line in text.lines() {
        let value: serde_json::Value =
            serde_json::from_str(line).map_err(|why| format!("a record line: {why}"))?;
        let numbers = |key: &str| -> Vec<f32> {
            (value[key].as_array().into_iter().flatten())
                .filter_map(|n| n.as_f64().map(|n| n as f32))
                .collect()
        };
        let root = numbers("root");
        steps.push(Step {
            model: value["model"].as_str().unwrap_or("").to_string(),
            body: value["body"].as_u64(),
            ms: value["ms"].as_f64().unwrap_or(0.0),
            dt: value["dt"].as_f64().map(|dt| dt as f32),
            floor: value["floor"].as_f64().map(|f| f as f32),
            risen: value["risen"].as_f64().unwrap_or(0.0) as f32,
            wind: match numbers("wind")[..] {
                [x, y, z] => Some([x, y, z]),
                _ => None,
            },
            v2: value.get("v2").is_some(),
            root: root
                .get(..7)
                .and_then(|r| r.try_into().ok())
                .ok_or("a record line has no root")?,
            locals: numbers("locals"),
            puffs: Vec::new(),
            head: None,
        });
    }
    Ok(steps)
}
