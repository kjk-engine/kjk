//! `SAVEGAME.sav` and the module archives inside it.
//!
//! Both are ERF archives. Real saves use the signature `MOD V1.0`. Other
//! tools also accept `SAV V1.0`, and so does this reader. A module's
//! archive is the second level. An archive inside a module's archive would
//! be a third, so the reader never opens one and lists it in `others`.

use std::collections::BTreeSet;

use crate::erf::{Erf, ErfKind};
use crate::gff::Gff;
use crate::save::records::{self, AreaState, Creature, Item, ModuleInfo, Reputation};
use crate::save::{Limit, MAX_ARCHIVE_ENTRIES, Part, Problem, SaveError, decode};
use crate::{ArchiveEntry, FormatError, ResType};

/// `SAVEGAME.sav`.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveGame {
    /// The archive's signature: `Mod` for `MOD V1.0`, `Sav` for `SAV V1.0`.
    pub kind: ErfKind,
    /// One inner archive for each module whose state the game keeps, in
    /// the archive's order.
    pub modules: Vec<ModuleSave>,
    /// `availnpcN.utc`, the companions' full creatures, in the archive's
    /// order. A file can be left over from a companion who is no longer
    /// available, so only the numbers the party table marks available
    /// count.
    pub companions: Vec<Numbered>,
    /// `availpupN.utc`, KOTOR 2's puppets, such as Bao-Dur's Remote.
    pub puppets: Vec<Numbered>,
    /// `pc.utc`. KOTOR 2 writes it in every save. K1 writes it at the first
    /// switch to a companion and never deletes it. It is the player
    /// character only while a companion is in control (`PT_CONTROLLED_NP`
    /// is 0 or more). At any other time it is an old copy, and the player
    /// character is in a `Mod_PlayerList`. `VanillaSave::player` finds the
    /// player character.
    pub pc: Option<Part<Creature>>,
    /// `inventory.res`, the party's shared inventory.
    pub inventory: Part<Vec<Item>>,
    /// `repute.fac`.
    pub reputation: Part<Reputation>,
    /// The entries the reader does not read, as `name.extension`. A second
    /// entry with the name and type of an earlier one is listed here too.
    pub others: Vec<String>,
}

/// A creature file with a number in its name, such as `availnpc3.utc`.
#[derive(Debug, Clone, PartialEq)]
pub struct Numbered {
    pub number: u32,
    pub creature: Part<Creature>,
}

/// One module's archive in `SAVEGAME.sav`, such as `233tel.sav`.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleSave {
    /// The module's name, lowercased.
    pub name: String,
    pub archive: Part<ModuleArchive>,
}

/// What a module's archive contains.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleArchive {
    pub kind: ErfKind,
    /// `Module.ifo`, with the module's locals and its `Mod_PlayerList`.
    pub info: Part<ModuleInfo>,
    /// The name of the area's `.git`, lowercased, when there is one. It
    /// can differ from the module's: K1's `end_m01aa` keeps `m01aa.git`.
    pub area: Option<String>,
    /// The area's `.git`: every object in the area as it is now, the
    /// area's own locals, its `AreaProperties` and its `AreaMap`.
    pub git: Part<AreaState>,
    /// The area's `.are`, as a GFF tree.
    pub are: Part<Gff>,
    /// The entries the reader does not read, as `name.extension`.
    pub others: Vec<String>,
}

impl SaveGame {
    pub(crate) fn read(file: &str, bytes: &[u8], limit: &Limit) -> Part<SaveGame> {
        let (kind, entries) = open(file, bytes)?;
        let mut game = SaveGame {
            kind,
            modules: Vec::new(),
            companions: Vec::new(),
            puppets: Vec::new(),
            pc: None,
            inventory: Err(missing(format!("{file}/inventory.res"), None)),
            reputation: Err(missing(format!("{file}/repute.fac"), None)),
            others: Vec::new(),
        };
        let mut seen = BTreeSet::new();
        for entry in &entries {
            let name = entry_name(entry);
            if !seen.insert((entry.resref.as_str(), entry.restype)) {
                game.others.push(name);
                continue;
            }
            let inner = format!("{file}/{name}");
            let data = || slice(file, &name, bytes, entry, limit);
            let resref = entry.resref.as_str();
            match entry.restype {
                ResType::SAV => game.modules.push(ModuleSave {
                    name: resref.to_string(),
                    archive: data().and_then(|bytes| ModuleArchive::read(&inner, bytes, limit)),
                }),
                ResType::UTC => {
                    let read = || decode(&inner, data(), b"UTC ", creature);
                    if resref == "pc" {
                        game.pc = Some(read());
                    } else if let Some(number) = numbered(resref, "availnpc") {
                        let creature = read();
                        game.companions.push(Numbered { number, creature });
                    } else if let Some(number) = numbered(resref, "availpup") {
                        let creature = read();
                        game.puppets.push(Numbered { number, creature });
                    } else {
                        game.others.push(name);
                    }
                }
                ResType::RES if resref == "inventory" => {
                    game.inventory = decode(&inner, data(), b"INV ", records::inventory);
                }
                ResType::FAC if resref == "repute" => {
                    game.reputation = decode(&inner, data(), b"FAC ", Reputation::read);
                }
                _ => game.others.push(name),
            }
        }
        Ok(game)
    }

    /// Adds every inner part that did not read to `out`.
    pub(crate) fn problems<'a>(&'a self, out: &mut Vec<&'a SaveError>) {
        for module in &self.modules {
            match &module.archive {
                Ok(archive) => out.extend(
                    [
                        archive.info.as_ref().err(),
                        archive.git.as_ref().err(),
                        archive
                            .git
                            .as_ref()
                            .ok()
                            .and_then(|git| git.map.as_ref()?.as_ref().err()),
                        archive.are.as_ref().err(),
                    ]
                    .into_iter()
                    .flatten(),
                ),
                Err(error) => out.push(error),
            }
        }
        let creatures = self.companions.iter().chain(&self.puppets);
        out.extend(creatures.filter_map(|numbered| numbered.creature.as_ref().err()));
        if let Some(Err(error)) = &self.pc {
            out.push(error);
        }
        out.extend(self.inventory.as_ref().err());
        out.extend(self.reputation.as_ref().err());
    }
}

impl ModuleArchive {
    fn read(file: &str, bytes: &[u8], limit: &Limit) -> Part<ModuleArchive> {
        let (kind, entries) = open(file, bytes)?;
        let mut info = None;
        let mut area = None;
        let mut git = None;
        let mut are = None;
        let mut others = Vec::new();
        for entry in &entries {
            let name = entry_name(entry);
            let inner = format!("{file}/{name}");
            let data = || slice(file, &name, bytes, entry, limit);
            match entry.restype {
                ResType::IFO if entry.resref == "module" && info.is_none() => {
                    info = Some(decode(&inner, data(), b"IFO ", ModuleInfo::read));
                }
                ResType::GIT if git.is_none() => {
                    area = Some(entry.resref.clone());
                    git = Some(decode(&inner, data(), b"GIT ", AreaState::read));
                }
                ResType::ARE if are.is_none() => {
                    are = Some(decode(&inner, data(), b"ARE ", |_, gff| Ok(gff)));
                }
                _ => others.push(name),
            }
        }
        Ok(ModuleArchive {
            kind,
            info: info.unwrap_or_else(|| Err(missing(file, Some("module.ifo")))),
            area,
            git: git.unwrap_or_else(|| Err(missing(file, Some("the area's .git")))),
            are: are.unwrap_or_else(|| Err(missing(file, Some("the area's .are")))),
            others,
        })
    }
}

/// File `file`, or its entry `entry`, is missing.
fn missing(file: impl Into<String>, entry: Option<&str>) -> SaveError {
    SaveError {
        file: file.into(),
        field: entry.map(str::to_string),
        problem: Problem::Missing,
    }
}

fn creature(_file: &str, gff: Gff) -> Part<Creature> {
    Ok(Creature::read(&gff.root))
}

/// The number after `prefix` in `resref`, such as 3 for `availnpc3`.
fn numbered(resref: &str, prefix: &str) -> Option<u32> {
    let digits = resref.strip_prefix(prefix)?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn entry_name(entry: &ArchiveEntry) -> String {
    format!("{}.{}", entry.resref, entry.restype)
}

/// The archive's kind and entries. The entry count is checked against
/// `MAX_ARCHIVE_ENTRIES` before the entries are read.
fn open(file: &str, bytes: &[u8]) -> Part<(ErfKind, Vec<ArchiveEntry>)> {
    let format = |error: FormatError| SaveError::new(file, Problem::Format(error));
    if let Some(count) = bytes.get(16..20) {
        let count = u64::from(u32::from_le_bytes([count[0], count[1], count[2], count[3]]));
        if count > MAX_ARCHIVE_ENTRIES {
            return Err(SaveError::new(
                file,
                Problem::TooMany {
                    count,
                    limit: MAX_ARCHIVE_ENTRIES,
                },
            ));
        }
    }
    let erf = Erf::parse(bytes).map_err(format)?;
    match erf.kind {
        ErfKind::Mod | ErfKind::Sav => Ok((erf.kind, erf.entries)),
        ErfKind::Erf | ErfKind::Hak => Err(SaveError::new(
            file,
            Problem::FileType {
                expected: "MOD or SAV".into(),
                found: String::from_utf8_lossy(bytes.get(..4).unwrap_or(&[])).into_owned(),
            },
        )),
    }
}

/// The bytes of `entry`, checked to lie inside the archive and taken from
/// `limit`.
fn slice<'a>(
    file: &str,
    name: &str,
    bytes: &'a [u8],
    entry: &ArchiveEntry,
    limit: &Limit,
) -> Part<&'a [u8]> {
    let start = entry.offset as usize;
    let end = start.checked_add(entry.size as usize);
    let data = end.and_then(|end| bytes.get(start..end)).ok_or_else(|| {
        SaveError::field(
            file,
            name,
            Problem::Format(FormatError::Truncated {
                format: "ERF",
                needed: end.unwrap_or(usize::MAX),
                len: bytes.len(),
            }),
        )
    })?;
    limit.take(file, name, data.len())?;
    Ok(data)
}
