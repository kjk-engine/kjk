//! `living/clips.bin`: the clips of ordinary life. The file begins with an
//! index, which is all the simulation reads: each clip's name, length and
//! kind. After it come the clips themselves, which the views put onto the
//! bodies (`life_clips`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sim_world::combat::idle::{LIFE_LOOP, LIFE_ONCE, LIFE_OVER};

/// The file in a mod.
pub const FILE: &str = "living/clips.bin";
const SIGNATURE: &[u8; 8] = b"KJKLIFE1";
/// The most clips of one kind (`LIFE_OVER` apart).
const MOST: usize = LIFE_OVER as usize;

/// A clip as the index lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub ms: u32,
    pub loops: bool,
    /// It moves the upper body alone.
    pub over: bool,
    /// What happens in it (ms), such as a foot that meets the ground.
    #[serde(default)]
    pub events: Vec<(u32, String)>,
    /// What it has in its hands.
    #[serde(default)]
    pub holds: Vec<Hold>,
    /// How many bytes its data takes, packed.
    size: usize,
    /// The number it is played by (`sim_world::combat::idle`), worked out
    /// from its place in the index.
    #[serde(skip)]
    pub animation: u16,
}

/// A thing in a hand of a clip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// `L` or `R`.
    pub side: char,
    pub thing: String,
    /// It is there all the time, whatever the clip's events say about
    /// another one.
    #[serde(default)]
    pub kept: bool,
}

/// The events at which a thing comes into the hands, and at which it leaves
/// them.
pub const TAKES: [&str; 2] = ["take", "grip"];
pub const LEAVES: [&str; 3] = ["put", "give", "lets_go"];

impl Entry {
    /// When (ms) the first of the events `names` comes.
    pub fn when(&self, names: &[&str]) -> Option<u32> {
        (self.events.iter())
            .find(|(_, name)| names.contains(&name.as_str()))
            .map(|&(ms, _)| ms)
    }

    /// The things that are in its hands `ms` into it.
    pub fn held(&self, ms: u64) -> impl Iterator<Item = &Hold> {
        let has = self.has_hold(ms);
        self.holds.iter().filter(move |hold| has || hold.kept)
    }

    fn has_hold(&self, ms: u64) -> bool {
        let came = self.when(&TAKES).is_none_or(|at| ms >= u64::from(at));
        let left = self.when(&LEAVES).is_some_and(|at| ms >= u64::from(at));
        came && !left
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    entries: Vec<Entry>,
    by_name: BTreeMap<String, usize>,
    data: Vec<u8>,
}

/// A clip on its way into the file: its entry, and its data.
pub struct Page {
    pub entry: Entry,
    pub data: Vec<u8>,
}

impl Page {
    /// The clip `data`, as `tools/life_clips` writes it.
    pub fn of(clip: &serde_json::Value) -> Option<Page> {
        let ms = |seconds: &serde_json::Value| Some((seconds.as_f64()? * 1000.0).round() as u32);
        let list = |name: &str| clip[name].as_array().into_iter().flatten();
        Some(Page {
            entry: Entry {
                name: clip["name"].as_str()?.to_string(),
                ms: ms(&clip["length"])?,
                loops: clip["loops"].as_bool()?,
                over: clip["upper"].as_bool().unwrap_or(false),
                events: list("events")
                    .map(|event| Some((ms(&event[0])?, event[1].as_str()?.to_string())))
                    .collect::<Option<_>>()?,
                holds: list("holds")
                    .map(|hold| {
                        Some(Hold {
                            side: hold["side"].as_str()?.chars().next()?,
                            thing: hold["thing"].as_str()?.to_string(),
                            kept: hold["kept"].as_bool().unwrap_or(false),
                        })
                    })
                    .collect::<Option<_>>()?,
                size: 0,
                animation: 0,
            },
            data: clip.to_string().into_bytes(),
        })
    }
}

impl Book {
    /// The file of `pages`, in the order of their names.
    pub fn bind(mut pages: Vec<Page>) -> Vec<u8> {
        pages.sort_by(|a, b| a.entry.name.cmp(&b.entry.name));
        let mut data = Vec::new();
        let entries: Vec<Entry> = (pages.into_iter())
            .map(|page| {
                let packed = miniz_oxide::deflate::compress_to_vec(&page.data, 9);
                data.extend_from_slice(&packed);
                Entry {
                    size: packed.len(),
                    ..page.entry
                }
            })
            .collect();
        let index = serde_json::to_vec(&entries).expect("an index is plain data");
        let mut file = SIGNATURE.to_vec();
        file.extend_from_slice(&(index.len() as u32).to_le_bytes());
        file.extend_from_slice(&index);
        file.extend_from_slice(&data);
        file
    }

    pub fn read(file: &[u8]) -> Result<Book, String> {
        let wrong = |what: &str| format!("{FILE}: {what}");
        let rest = (file.strip_prefix(SIGNATURE)).ok_or_else(|| wrong("not a file of clips"))?;
        let (length, rest) = (rest.split_first_chunk::<4>()).ok_or_else(|| wrong("cut short"))?;
        let length = u32::from_le_bytes(*length) as usize;
        if rest.len() < length {
            return Err(wrong("cut short"));
        }
        let (index, data) = rest.split_at(length);
        let mut entries: Vec<Entry> =
            serde_json::from_slice(index).map_err(|why| wrong(&why.to_string()))?;
        let mut counts = [0usize; 4];
        for entry in &mut entries {
            let kind = usize::from(entry.loops) * 2 + usize::from(entry.over);
            if counts[kind] >= MOST {
                return Err(wrong("too many clips"));
            }
            let from = if entry.loops { LIFE_LOOP } else { LIFE_ONCE };
            let over = if entry.over { LIFE_OVER } else { 0 };
            entry.animation = from + over + counts[kind] as u16;
            counts[kind] += 1;
        }
        let size = entries
            .iter()
            .try_fold(0usize, |sum, entry| sum.checked_add(entry.size));
        if size != Some(data.len()) {
            return Err(wrong("the index does not fit the clips"));
        }
        let by_name = (entries.iter().enumerate())
            .map(|(at, entry)| (entry.name.clone(), at))
            .collect();
        Ok(Book {
            entries,
            by_name,
            data: data.to_vec(),
        })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.by_name.get(name).map(|&at| &self.entries[at])
    }

    /// The clip with the number `animation`.
    pub fn played_by(&self, animation: u16) -> Option<&Entry> {
        (self.entries.iter()).find(|entry| entry.animation == animation)
    }

    /// The hand that the clips have `thing` in: 'L' or 'R'.
    pub fn side_of(&self, thing: &str) -> char {
        let mut holds = self.entries.iter().flat_map(|entry| &entry.holds);
        holds
            .find(|hold| hold.thing == thing)
            .map_or('R', |hold| hold.side)
    }

    /// The data of clip `at`, unpacked.
    pub fn data(&self, at: usize) -> Result<Vec<u8>, String> {
        let from: usize = self.entries[..at].iter().map(|entry| entry.size).sum();
        let packed = &self.data[from..from + self.entries[at].size];
        miniz_oxide::inflate::decompress_to_vec(packed)
            .map_err(|why| format!("{FILE}: {}: {why}", self.entries[at].name))
    }

    /// The clips of `family`: how it begins, what it goes on with and how
    /// it ends, those of them there are. A clip of the family's own name is
    /// its whole.
    pub fn family(&self, family: &str) -> Family<'_> {
        let part = |part: &str| self.get(&format!("{family}_{part}"));
        let whole = self.get(family);
        Family {
            start: part("start").or(whole.filter(|whole| !whole.loops)),
            goes_on: part("loop").or(whole.filter(|whole| whole.loops)),
            end: part("end"),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Family<'a> {
    pub start: Option<&'a Entry>,
    pub goes_on: Option<&'a Entry>,
    pub end: Option<&'a Entry>,
}

impl<'a> Family<'a> {
    pub fn parts(&self) -> impl Iterator<Item = &'a Entry> + use<'a> {
        [self.start, self.goes_on, self.end].into_iter().flatten()
    }
}
