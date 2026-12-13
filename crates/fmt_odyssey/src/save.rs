//! Saves of the original games, KOTOR and KOTOR 2: a save folder such as
//! `000002 - Game1`, or a `.zip` that contains one.
//!
//! The reader decodes a save into typed data. It does not decide what any
//! of the data means in kjk. A translator turns the result into a kjk save. These are the
//! files of a save folder and what the reader makes of each.
//!
//! - `savenfo.res`, a GFF file of type `NFO`, becomes `SaveInfo`.
//! - `GLOBALVARS.res`, a GFF file of type `GVT`, becomes `Globals`.
//! - `PARTYTABLE.res`, a GFF file of type `PT`, becomes `PartyTable`.
//! - `SAVEGAME.sav`, an ERF archive, becomes `SaveGame`. It contains one inner
//!   archive for each module the game keeps, each with its `Module.ifo`,
//!   its area's `.git` and its area's `.are`. It also contains each
//!   companion's `availnpcN.utc`, KOTOR 2's puppets in `availpupN.utc`, the
//!   party's `inventory.res`, the reputation table `repute.fac`, and
//!   `pc.utc`. `pc.utc` is the player character only while a companion is
//!   in control (`VanillaSave::player`).
//! - `Screen.tga`, the screenshot, becomes `Screenshot`.
//! - `pifo.ifo`, which only an autosave has, becomes `ModuleInfo`.
//!
//! The GFF files have the version `V3.2`. The K1 code asks for `V2.0` when
//! it writes `GLOBALVARS.res`, so the reader accepts both versions.
//!
//! The reader keeps the whole GFF tree of every creature, item, object and
//! area beside the fields it reads, so the translator can read any field.
//! The save format is described in `docs/VANILLA-SAVES.md`.
//!
//! The reader never panics. It checks every count and offset against the
//! bytes before it uses them, and it limits sizes and counts (the
//! constants below). Each part of a save is read on its own. A part that
//! does not read becomes a `SaveError` that names its file and field, and
//! the other parts still read. The owner's damaged K1 quicksave has only
//! `GLOBALVARS.res` and `PARTYTABLE.res`, and the reader still reads those
//! two.
//!
//! File names are matched without regard to case. The iOS and Android
//! versions write them in lower case, and K1 writes `AVAILNPC0.utc` where
//! KOTOR 2 writes `availnpc0.utc`. The Nintendo Switch versions compress
//! each file of the folder: the file starts with the 10 bytes `_ASPRCOMP_`,
//! and a zlib stream follows them. nadrino's KotOR Savegame Editor reads
//! them the same way.

mod archive;
mod records;
mod source;

use std::cell::Cell;
use std::fmt;
use std::path::Path;

pub use archive::{ModuleArchive, ModuleSave, Numbered, SaveGame};
pub use records::{
    AreaMap, AreaObject, AreaProperties, AreaState, AutosaveParams, Availability, Creature,
    Equipped, Event, Faction, GalaxyMap, Globals, Item, JournalEntry, Locals, Location, Member,
    ModuleInfo, PartyTable, Player, Points, Reputation, SaveInfo, Screenshot, Standing,
};
pub use source::{read_folder, read_path, read_zip};

use crate::FormatError;
use crate::gff::Gff;

/// The largest file the reader reads: a save folder's file, a file inside
/// a `.zip`, and a Switch file once it is decompressed. The largest
/// `SAVEGAME.sav` among 528 public saves and the owner's saves has 51 MB.
pub const MAX_FILE: u64 = 64 << 20;
/// The largest `.zip` the reader reads, and the most bytes it decompresses
/// from one in total.
pub const MAX_ZIP: u64 = 128 << 20;
/// The most entries a `.zip` may have.
pub const MAX_ZIP_ENTRIES: u64 = 64;
/// The most entries an ERF archive of a save may have. A late KOTOR 2 save
/// keeps about 30 modules, 12 companions, 3 puppets and 3 other files.
pub const MAX_ARCHIVE_ENTRIES: u64 = 1024;
/// The most bytes the reader takes from archive entries in one save. Two
/// entries can name the same bytes, so this limit stops a crafted archive
/// from making the reader decode the same bytes again and again. A real
/// save reads each byte of `SAVEGAME.sav` at most twice, once as an entry
/// of `SAVEGAME.sav` and once as an entry of a module's archive.
pub const MAX_ARCHIVE_BYTES: u64 = 256 << 20;

/// The most bytes of a decoded screenshot: four for each pixel of a picture
/// of 2048 by 2048. The games write 256 by 256.
pub const MAX_SCREEN_BYTES: u64 = 2048 * 2048 * 4;

/// The 10 bytes that start a file the Nintendo Switch versions compressed.
pub const SWITCH_MARK: &[u8; 10] = b"_ASPRCOMP_";

/// One part of a save, or why it did not read.
pub type Part<T> = Result<T, SaveError>;

/// A save of KOTOR or KOTOR 2, read.
#[derive(Debug, Clone, PartialEq)]
pub struct VanillaSave {
    /// The save folder's name, such as `000002 - Game1`. For a `.zip` whose
    /// files lie at its root, it is the zip's name without `.zip`.
    pub folder: String,
    /// Whether the files were compressed, as the Nintendo Switch versions
    /// write them.
    pub compressed: bool,
    /// `savenfo.res`.
    pub info: Part<SaveInfo>,
    /// `GLOBALVARS.res`.
    pub globals: Part<Globals>,
    /// `PARTYTABLE.res`.
    pub party: Part<PartyTable>,
    /// `SAVEGAME.sav`.
    pub game: Part<SaveGame>,
    /// `Screen.tga`. Autosaves have none.
    pub screen: Part<Screenshot>,
    /// `pifo.ifo`, or `None` when the folder has none. Only autosaves
    /// have one.
    pub pifo: Option<Part<ModuleInfo>>,
}

impl VanillaSave {
    /// Every part that did not read, inner parts of `SAVEGAME.sav`
    /// included, in the order of the fields.
    pub fn problems(&self) -> Vec<&SaveError> {
        let mut out: Vec<&SaveError> = [
            self.info.as_ref().err(),
            self.globals.as_ref().err(),
            self.party.as_ref().err(),
        ]
        .into_iter()
        .flatten()
        .collect();
        match &self.game {
            Ok(game) => game.problems(&mut out),
            Err(error) => out.push(error),
        }
        if let Err(error) = &self.screen {
            out.push(error);
        }
        if let Some(Err(error)) = &self.pifo {
            out.push(error);
        }
        out
    }

    /// The player character, from the place the game keeps it in. The
    /// result is `None` when the part that has the player character did not
    /// read.
    ///
    /// 1. While a companion is in control (`PT_CONTROLLED_NP` is 0 or
    ///    more), the player character is `pc.utc`. The current module's
    ///    `Mod_PlayerList` then has the companion.
    /// 2. Otherwise, in an autosave, it is the first player in
    ///    `pifo.ifo`'s `Mod_PlayerList`. No `pifo.ifo` among the real saves
    ///    has the field `Mod_IsPrimaryPlr`.
    /// 3. Otherwise, it is the primary player of the current module's
    ///    `Module.ifo`. The current module is `LASTMODULE`.
    ///
    /// KOTOR 2 writes `pc.utc` in every save, and K1 keeps it after the
    /// first switch to a companion. Outside a switch it is an old copy, so
    /// the file alone does not say who the player character is.
    pub fn player(&self) -> Option<&Creature> {
        if self.party.as_ref().ok()?.controlled_npc >= 0 {
            return self.game.as_ref().ok()?.pc.as_ref()?.as_ref().ok();
        }
        if let Some(pifo) = &self.pifo {
            let first = pifo.as_ref().ok()?.players.first()?;
            return Some(&first.creature);
        }
        let current = &self.info.as_ref().ok()?.last_module;
        let game = self.game.as_ref().ok()?;
        let module = game.modules.iter().find(|module| module.name == *current)?;
        module
            .archive
            .as_ref()
            .ok()?
            .info
            .as_ref()
            .ok()?
            .primary_player()
    }
}

/// Why one part of a save did not read.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveError {
    /// The file, as a path inside the save folder. A file inside an
    /// archive is named through the archive, such as
    /// `SAVEGAME.sav/233tel.sav/module.ifo`.
    pub file: String,
    /// The field or archive entry at fault, or `None` when the fault is in
    /// the whole file.
    pub field: Option<String>,
    pub problem: Problem,
}

/// What is wrong with one part of a save.
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// The file or field is not there.
    Missing,
    /// The file has more bytes than the reader reads (`MAX_FILE`,
    /// `MAX_ZIP`).
    TooLarge { size: u64, limit: u64 },
    /// The archive or `.zip` has more entries than the reader reads
    /// (`MAX_ARCHIVE_ENTRIES`, `MAX_ZIP_ENTRIES`).
    TooMany { count: u64, limit: u64 },
    /// The reader has already taken `MAX_ARCHIVE_BYTES` from the save's
    /// archives.
    OverLimit { limit: u64 },
    /// The bytes do not decode as the file's format.
    Format(FormatError),
    /// The file is of another type than its name says, such as a GFF of
    /// type `UTC` named `GLOBALVARS.res`.
    FileType { expected: String, found: String },
    /// The field is of another GFF type than the reader reads, or its value
    /// is out of range.
    FieldType { expected: &'static str },
    /// The field has another length than the reader expects. `unit` names
    /// what is counted, such as "bytes". When `exact` is false, a longer
    /// field is fine and only a shorter one is a fault.
    Length {
        unit: &'static str,
        expected: u64,
        found: u64,
        exact: bool,
    },
    /// A count field differs from the length of what it counts.
    Count { declared: i64, found: u64 },
    /// A Switch file whose zlib stream does not decompress.
    Compression(String),
    /// A `.zip` that does not read, or that contains no save or more than one.
    Zip(String),
    /// The file could not be read from the disk.
    Io(String),
    /// Two files whose names differ only in case.
    Duplicate,
}

impl SaveError {
    pub(crate) fn new(file: impl Into<String>, problem: Problem) -> SaveError {
        SaveError {
            file: file.into(),
            field: None,
            problem,
        }
    }

    pub(crate) fn field(
        file: impl Into<String>,
        field: impl Into<String>,
        problem: Problem,
    ) -> SaveError {
        SaveError {
            file: file.into(),
            field: Some(field.into()),
            problem,
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Missing => write!(f, "is missing"),
            Problem::TooLarge { size, limit } => {
                write!(f, "has {size} bytes, and the reader reads at most {limit}")
            }
            Problem::TooMany { count, limit } => write!(
                f,
                "has {count} entries, and the reader reads at most {limit}"
            ),
            Problem::OverLimit { limit } => write!(
                f,
                "is past the {limit} bytes the reader takes from a save's archives"
            ),
            Problem::Format(error) => write!(f, "does not decode ({error})"),
            Problem::FileType { expected, found } => {
                write!(f, "is of type {found:?}, not {expected:?}")
            }
            Problem::FieldType { expected } => write!(f, "is not {expected}"),
            Problem::Length {
                unit,
                expected,
                found,
                exact,
            } => {
                let how = if *exact { "exactly" } else { "at least" };
                write!(f, "has {found} {unit}, and {how} {expected} were expected")
            }
            Problem::Count { declared, found } => {
                write!(f, "says {declared}, but {found} were found")
            }
            Problem::Compression(error) => write!(f, "does not decompress ({error})"),
            Problem::Zip(error) => write!(f, "does not read as a save in a zip ({error})"),
            Problem::Io(error) => write!(f, "could not be read ({error})"),
            Problem::Duplicate => write!(f, "is there twice, with names in different cases"),
        }
    }
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.field {
            Some(field) => write!(f, "{}, field {field}, {}", self.file, self.problem),
            None => write!(f, "{} {}", self.file, self.problem),
        }
    }
}

impl std::error::Error for SaveError {}

/// The files of a save folder the reader reads, by their usual names.
pub const SAVE_FILES: [&str; 6] = [
    INFO_FILE,
    GLOBALS_FILE,
    PARTY_FILE,
    GAME_FILE,
    SCREEN_FILE,
    PIFO_FILE,
];
const INFO_FILE: &str = "savenfo.res";
const GLOBALS_FILE: &str = "GLOBALVARS.res";
const PARTY_FILE: &str = "PARTYTABLE.res";
const GAME_FILE: &str = "SAVEGAME.sav";
const SCREEN_FILE: &str = "Screen.tga";
const PIFO_FILE: &str = "pifo.ifo";

/// The usual name of the save file `name` names in any case, or `None`
/// for a file the reader does not read. The screenshot is found by its name
/// without the extension, because one K1 save among the public downloads
/// names it `Screen.`.
pub fn save_file(name: &str) -> Option<&'static str> {
    let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
    SAVE_FILES
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(name))
        .or_else(|| stem.eq_ignore_ascii_case("screen").then_some(SCREEN_FILE))
}

/// Reads a save from its files in memory: (file name, bytes). Files the
/// reader does not read are left out. A file that is there twice, with its
/// name in two cases, does not read.
pub fn read_files(folder: &str, files: impl IntoIterator<Item = (String, Vec<u8>)>) -> VanillaSave {
    assemble(
        folder,
        files.into_iter().map(|(name, bytes)| {
            let checked = match u64::try_from(bytes.len()) {
                Ok(size) if size > MAX_FILE => Err(SaveError::new(
                    name.clone(),
                    Problem::TooLarge {
                        size,
                        limit: MAX_FILE,
                    },
                )),
                _ => Ok(bytes),
            };
            (name, checked)
        }),
    )
}

/// The save from files already read from a folder or a `.zip`, each with
/// its bytes or the reason they could not be read.
pub(crate) fn assemble(
    folder: &str,
    files: impl IntoIterator<Item = (String, Part<Vec<u8>>)>,
) -> VanillaSave {
    let mut found: [Option<Part<Vec<u8>>>; 6] = Default::default();
    for (name, bytes) in files {
        let Some(slot) =
            save_file(&name).and_then(|known| SAVE_FILES.iter().position(|file| *file == known))
        else {
            continue;
        };
        found[slot] = Some(match found[slot].take() {
            None => bytes,
            Some(_) => Err(SaveError::new(SAVE_FILES[slot], Problem::Duplicate)),
        });
    }
    let mut compressed = false;
    // File `name`'s bytes, decompressed, or `None` when the save has none.
    let mut file = |name: &'static str| -> Option<Part<Vec<u8>>> {
        let slot = SAVE_FILES.iter().position(|known| *known == name)?;
        let bytes = found[slot].take()?;
        Some(bytes.and_then(|bytes| {
            let (bytes, was) = decompress(name, bytes)?;
            compressed |= was;
            Ok(bytes)
        }))
    };
    let mut needed = |name: &'static str| {
        file(name).unwrap_or_else(|| Err(SaveError::new(name, Problem::Missing)))
    };
    let info = needed(INFO_FILE);
    let globals = needed(GLOBALS_FILE);
    let party = needed(PARTY_FILE);
    let game = needed(GAME_FILE);
    let screen = needed(SCREEN_FILE);
    let pifo = file(PIFO_FILE);
    let limit = Limit::new();
    VanillaSave {
        folder: folder.to_string(),
        compressed,
        info: decode(INFO_FILE, borrowed(&info), b"NFO ", SaveInfo::read),
        globals: decode(GLOBALS_FILE, borrowed(&globals), b"GVT ", Globals::read),
        party: decode(PARTY_FILE, borrowed(&party), b"PT  ", PartyTable::read),
        game: game.and_then(|bytes| SaveGame::read(GAME_FILE, &bytes, &limit)),
        screen: screen.and_then(|bytes| Screenshot::read(SCREEN_FILE, &bytes)),
        pifo: pifo.map(|bytes| decode(PIFO_FILE, borrowed(&bytes), b"IFO ", ModuleInfo::read)),
    }
}

fn borrowed(bytes: &Part<Vec<u8>>) -> Part<&[u8]> {
    bytes.as_deref().map_err(Clone::clone)
}

/// The GFF file `file` of type `kind`, read into a record by `read`.
pub(crate) fn decode<T>(
    file: &str,
    bytes: Part<&[u8]>,
    kind: &[u8; 4],
    read: impl FnOnce(&str, Gff) -> Part<T>,
) -> Part<T> {
    read(file, gff(file, bytes?, kind)?)
}

/// `bytes` decompressed when they start with `SWITCH_MARK`, and whether
/// they did.
fn decompress(file: &str, bytes: Vec<u8>) -> Part<(Vec<u8>, bool)> {
    let Some(stream) = bytes.strip_prefix(SWITCH_MARK) else {
        return Ok((bytes, false));
    };
    let limit = usize::try_from(MAX_FILE).unwrap_or(usize::MAX);
    match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(stream, limit) {
        Ok(plain) => Ok((plain, true)),
        Err(error) if error.status == miniz_oxide::inflate::TINFLStatus::HasMoreOutput => {
            Err(SaveError::new(
                file,
                Problem::TooLarge {
                    size: MAX_FILE.saturating_add(1),
                    limit: MAX_FILE,
                },
            ))
        }
        Err(error) => Err(SaveError::new(
            file,
            Problem::Compression(format!("{:?}", error.status)),
        )),
    }
}

/// A GFF file of type `kind`.
pub(crate) fn gff(file: &str, bytes: &[u8], kind: &[u8; 4]) -> Part<Gff> {
    let gff = Gff::parse(bytes).map_err(|error| SaveError::new(file, Problem::Format(error)))?;
    if &gff.file_type != kind {
        return Err(SaveError::new(
            file,
            Problem::FileType {
                expected: type_name(kind),
                found: type_name(&gff.file_type),
            },
        ));
    }
    Ok(gff)
}

fn type_name(kind: &[u8]) -> String {
    String::from_utf8_lossy(kind).trim_end().to_string()
}

/// The bytes the reader may still take from a save's archives
/// (`MAX_ARCHIVE_BYTES`).
pub(crate) struct Limit {
    left: Cell<u64>,
}

impl Limit {
    pub(crate) fn new() -> Limit {
        Limit {
            left: Cell::new(MAX_ARCHIVE_BYTES),
        }
    }

    /// Takes `len` bytes of entry `entry` of `file` from what is left.
    pub(crate) fn take(&self, file: &str, entry: &str, len: usize) -> Part<()> {
        let len = u64::try_from(len).unwrap_or(u64::MAX);
        match self.left.get().checked_sub(len) {
            Some(left) => {
                self.left.set(left);
                Ok(())
            }
            None => Err(SaveError::field(
                file,
                entry,
                Problem::OverLimit {
                    limit: MAX_ARCHIVE_BYTES,
                },
            )),
        }
    }
}

/// Whether `path` names a `.zip`, by its extension in any case.
pub fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}
