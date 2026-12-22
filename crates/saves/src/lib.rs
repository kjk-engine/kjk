//! Saved games on disk, in our own format (`docs/UI.md`):
//! a folder for each in the saves' folder, holding the world as `sim::Save`
//! has it (`save.kjkv`) and what the screens show of it (`meta.json`): its
//! name, the module and the area's name, when it was saved, its seats, and
//! the character made in character creation (whose name and portrait only
//! the view keeps). And when the game may not be saved, as KOTOR refuses.
//!
//! A folder's name is its id: `quick` for the quick save, `0001`, `0002`,
//! … for the rest, `r0001`, `r0002`, … for the copies of a host's
//! saves this machine received (`copies`, I30 P17), and `k1-01`, `tsl-01`,
//! … for the playtests' checkpoints a chain writes as saves (`checkpoint_id`,
//! `kjk chain`, docs/PLAYTESTS.md). Nothing else is read or
//! written, so an id from a script never leaves the folder. No Bevy: the
//! approved tests use it as it is.
//!
//! A save is written whole into `.<id>.new` and renamed into its place; a
//! save it replaces waits as `.<id>.old` until then, and is removed after.
//! Neither name is an id, so neither is listed; a save left aside by a
//! program that stopped between the two renames is put back when its id is
//! free (`restore`, at every listing and write).

pub mod copies;
pub mod corpus;
pub mod safety;
pub mod story;

pub use safety::{
    AUTOS, Formats, TSL_AUTOS, auto_slot, autos, backup_before_mod_strip, backup_on_new_version,
    write_auto,
};
pub use story::{STORY_SCHEMA, Story};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ui::intent::CharacterDesc;

/// KOTOR 1's quick save id.
pub const QUICK: &str = "quick";
/// KOTOR 2's quick save id. Each game has its own quick save, so that a
/// quick save in one game never replaces the other game's.
pub const TSL_QUICK: &str = "tsl-quick";

/// The quick save id of the game called `game` (`k1`, `tsl`). A game that
/// is not KOTOR 2 uses KOTOR 1's id.
pub fn quick(game: &str) -> &'static str {
    if game == "tsl" { TSL_QUICK } else { QUICK }
}

/// A KOTOR 2 save `id` in `root` left in one of KOTOR 1's quick save or
/// autosave slots (it was made before each game had its own) moved to the
/// same slot of KOTOR 2's, so that KOTOR 1's next quick save or autosave
/// does not replace it. Returns the save's new id. Nothing is moved for a
/// save of another game, a save in no such slot, or when KOTOR 2's slot is
/// taken already.
pub fn move_to_own_slot(root: &Path, id: &str, game: &str) -> Option<&'static str> {
    if game != "tsl" {
        return None;
    }
    let own = if id == QUICK {
        TSL_QUICK
    } else {
        TSL_AUTOS[AUTOS.iter().position(|slot| *slot == id)?]
    };
    let _io = SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (from, to) = (root.join(id), root.join(own));
    (!to.exists() && fs_retry(|| std::fs::rename(&from, &to)).is_ok()).then_some(own)
}

/// Where the saves are, as `var` (the environment) gives it: `KJK_SAVES`,
/// else `saves` in kjk's folder (`store::kjk_folder`).
pub fn folder(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    var("KJK_SAVES")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| store::kjk_folder(&var).map(|folder| folder.join("saves")))
}

const WORLD: &str = "save.kjkv";
const META: &str = "meta.json";
/// The player's progress by the games' names (`story`).
const STORY: &str = "story.json";
/// The ends of a save's folder being written (`.0001.new`) and of the one
/// it replaces, set aside meanwhile (`.0001.old`).
const FRESH: &str = ".new";
const ASIDE: &str = ".old";

/// One sim-affecting mod recorded in a save's `meta.json` (client-only mods
/// are excluded, PR 4.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedModMeta {
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub schema_version: u32,
    pub digest: String,
}

/// One layer that was on in the profile a save was made with (plan section
/// 8.5). Unlike [`SavedModMeta`], it also lists TSLPatcher mods, plain mod
/// folders, the Override folder and the Workshop items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileLayerMeta {
    /// The layer's name in the profile.
    pub name: String,
    /// The layer's kind, as the profile writes it, such as `tsl_patch`.
    pub kind: String,
    /// The mod's version, when its `mod.toml` names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The BLAKE3 hash (hex) of only the layer's files that can break a save.
    /// An update that changes only textures, models or sounds keeps it. It is
    /// empty for a part of the game, such as the Override folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fingerprint: String,
}

impl SavedModMeta {
    pub fn from_record(rec: &sim::SavedModRecord) -> Self {
        let mut digest = String::with_capacity(64);
        for b in rec.digest {
            use std::fmt::Write as _;
            let _ = write!(&mut digest, "{b:02x}");
        }
        Self {
            id: rec.id.clone(),
            version: rec.version.clone(),
            schema_version: rec.schema_version,
            digest,
        }
    }
}

/// What a save is, beside its world (`meta.json`, its fields by name).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub name: String,
    pub module: String,
    /// The area's name, as the game calls it.
    pub area: String,
    /// When it was saved (Unix seconds).
    pub saved: u64,
    /// The seats the game held when saved: shown, not kept to (a hosted
    /// save holds the seats its host asks for, I31).
    pub seats: u8,
    #[serde(default)]
    pub character: Option<CharacterDesc>,
    /// The world's hash (blake3, hex), checked before it loads; a save
    /// from before it is trusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blake3: Option<String>,
    /// The commit and release that wrote it, the game it is of, and its
    /// formats: what a refusal names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// True for an isolated Sandbox; game and module name its destination.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formats: Option<Formats>,
    /// A console command changed the game before it was saved
    /// (`sim::cheats::Cheats::used`): the save screens say "Cheats used".
    /// False in a save from before the console.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cheats: bool,
    /// Sim-affecting mods active when this save was written (PR 4.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<SavedModMeta>,
    /// Every layer that was on in the profile the save was made with (plan
    /// section 8.5). It is empty in a save made without a profile, or before
    /// kjk recorded it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile_layers: Vec<ProfileLayerMeta>,
    /// The player bookmarked it as a save to keep (`bookmark`). The save
    /// screens' Select All passes it by. A save written over a bookmarked
    /// one keeps the bookmark.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bookmarked: bool,
    /// The portraits of the party members when it was saved, the leader's
    /// first, as the HUD drew them (`portraits.2da`'s textures). The save
    /// screens show them under the save's picture. Empty in a save from
    /// before it, and left out of `meta.json` then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub party: Vec<String>,
    /// How long the game had been played when it was saved, in seconds,
    /// counted from its new game across every save it was loaded from. The
    /// save screens show it as "Time: 1H 43M". None in a save from before
    /// it, and in a save of a game loaded from such a save, whose earlier
    /// time is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played: Option<u64>,
    /// Where the save came from, when the save editor imported it from a
    /// save of the original KOTOR or KOTOR 2. None for every save kjk made,
    /// and left out of `meta.json` then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<Imported>,
}

/// The record of a save imported from the original games
/// (`docs/vanilla-save-import-plan.md`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Imported {
    /// The game the original save is of, `k1` or `tsl`.
    pub game: String,
    /// The original save's name, as the original game listed it, and the
    /// name of its folder.
    pub save: String,
    pub folder: String,
    /// The known mods the original save's game had, as the save's globals
    /// and modules show them.
    pub save_mods: Vec<ImportedMod>,
    /// The known mods kjk's install had when the save was imported, as its
    /// globals, modules and files show them.
    pub install_mods: Vec<ImportedMod>,
    /// When the import ran, in Unix seconds.
    pub date: u64,
    /// The release of the save editor that imported it.
    pub editor: String,
    /// The file in kjk's `logs` folder that holds the import's full report.
    /// Empty when the report was not written.
    pub report: String,
}

/// A known mod that an import found in the original save's game or in
/// kjk's install.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportedMod {
    /// The short name players know the mod by, such as `TSLRCM`.
    pub name: String,
    /// The mod's version in words, such as "in version 1.10.0 or later".
    /// Empty when the evidence does not tell the version.
    pub version: String,
    /// What showed the mod, in words, such as "67 of its globals".
    pub evidence: String,
}

/// The key the save screens group a save's character by: the number made
/// for the character (`CharacterDesc::id`), else, for a character made
/// before it had one, a hash of what was made (its class, sex, portrait,
/// scores, skill ranks, name and feats). Two characters with the same name
/// are told apart unless all of these are the same.
pub fn character_key(made: &CharacterDesc) -> String {
    if let Some(id) = made.id {
        return format!("id-{id:016x}");
    }
    let made = CharacterDesc {
        id: None,
        ..made.clone()
    };
    let text = serde_json::to_vec(&made).expect("a character serializes");
    format!("made-{}", &blake3::hash(&text).to_hex()[..16])
}

/// Bookmarks save `id` (`on`) or takes its bookmark away. Only its
/// `meta.json` changes (`change_meta`).
pub fn bookmark(root: &Path, id: &str, on: bool) -> Result<(), String> {
    change_meta(root, id, |meta| meta.bookmarked = on)
}

/// Gives save `id` the name `name`, as the save screens list it. Only its
/// `meta.json` changes (`change_meta`).
pub fn rename(root: &Path, id: &str, name: &str) -> Result<(), String> {
    change_meta(root, id, |meta| meta.name = name.to_string())
}

/// Writes `bytes` as the screenshot file `file` inside save `id`'s folder
/// atomically (temp file + rename) under `SAVE_IO`.
pub fn write_shot(root: &Path, id: &str, file: &str, bytes: &[u8]) -> Result<(), String> {
    let _io = SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let folder = checked(root, id)?;
    let fresh = folder.join(format!(".{file}.new"));
    fs_retry(|| std::fs::write(&fresh, bytes)).map_err(failed(&fresh))?;
    let target = folder.join(file);
    fs_retry(|| std::fs::rename(&fresh, &target)).map_err(failed(&target))
}

/// Save `id`'s `meta.json` changed by `change`, written beside it and
/// renamed over it. Nothing is written when `change` leaves it as it was.
fn change_meta(root: &Path, id: &str, change: impl FnOnce(&mut Meta)) -> Result<(), String> {
    let _io = SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let folder = checked(root, id)?;
    let (mut meta, received) =
        read_meta_received(&folder).map_err(|error| format!("{id}: {error}"))?;
    let was = meta.clone();
    change(&mut meta);
    if meta == was {
        return Ok(());
    }
    let text =
        serde_json::to_vec_pretty(&meta_file(&meta, received.as_ref())).expect("a meta serializes");
    let fresh = folder.join(".meta.json.new");
    fs_retry(|| std::fs::write(&fresh, &text)).map_err(failed(&fresh))?;
    let target = folder.join(META);
    fs_retry(|| std::fs::rename(&fresh, &target)).map_err(failed(&target))
}

/// `meta.json`: the meta, and where it came from if it is a copy
/// (`copies`; null, or missing in an older save, for one made here).
#[derive(Serialize, Deserialize)]
struct MetaFile {
    #[serde(flatten)]
    meta: Meta,
    #[serde(default)]
    received: Option<copies::Received>,
}

/// The ids of copies received start with it (`r0001`).
pub const RECEIVED: &str = "r";

/// A quick save or autosave slot of either game (`quick`, `tsl-auto-2`), a
/// number, `r` and a number (a copy received), or a game's key and a number
/// (a playtest's checkpoint, `k1-03`): an id that names a folder in the
/// saves' and nothing else.
pub fn valid_id(id: &str) -> bool {
    let number = |digits: &str| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    let checkpoint = id.split_once('-').is_some_and(|(game, digits)| {
        !game.is_empty()
            && game
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            && number(digits)
    });
    id == QUICK
        || id == TSL_QUICK
        || auto_slot(id).is_some()
        || number(id)
        || id.strip_prefix(RECEIVED).is_some_and(number)
        || checkpoint
}

/// The id the `number`th (from 1) of `game`'s playtest checkpoints is
/// saved under (`k1-03`).
pub fn checkpoint_id(game: &str, number: usize) -> String {
    format!("{}-{number:02}", game.to_ascii_lowercase())
}

fn checked(root: &Path, id: &str) -> Result<PathBuf, String> {
    if valid_id(id) {
        Ok(root.join(id))
    } else {
        Err(format!("{id:?} is not a save"))
    }
}

/// What the saves' folder holds.
#[derive(Debug, Default)]
pub struct Listing {
    /// Every save whose meta reads, the latest first.
    pub saves: Vec<(String, Meta)>,
    /// Those whose meta does not, and why.
    pub unread: Vec<String>,
    /// Those that are copies of another's game (I30 P17), by id.
    pub received: BTreeMap<String, copies::Received>,
    /// Those of `saves` whose world is not what their meta's hash says:
    /// shown, not loaded.
    pub damaged: Vec<String>,
}

/// Process-local lock serializing save folder structural mutations (`restore`,
/// `write_files`, `write_auto`, `delete`) against concurrent `list()` calls so
/// a background refresh never races a live `.id.old` rename.
pub(crate) static SAVE_IO: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Retries a filesystem operation briefly on transient sharing/access errors
/// (e.g. Windows antivirus or indexers holding a file handle for a few ms).
pub(crate) fn fs_retry<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut delay_ms = 5u64;
    for attempt in 0..6 {
        match op() {
            Ok(val) => return Ok(val),
            Err(err) => {
                #[cfg(windows)]
                let os_transient = matches!(err.raw_os_error(), Some(5 | 32 | 33));
                #[cfg(not(windows))]
                let os_transient = false;
                let transient = err.kind() == std::io::ErrorKind::PermissionDenied || os_transient;
                if !transient || attempt == 5 {
                    return Err(err);
                }
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                delay_ms = (delay_ms * 2).min(80);
            }
        }
    }
    unreachable!()
}

/// What `root` holds (nothing, when it is not there yet), a save left
/// aside put back first.
pub fn list(root: &Path) -> Listing {
    // Hold `SAVE_IO` only for the brief `restore` + directory snapshot so
    // slower metadata reads and world BLAKE3 hashing never block a main-thread
    // quick save or autosave behind a background listing.
    let candidates: Vec<(String, PathBuf)> = {
        let _io = SAVE_IO
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        restore_unlocked(root);
        let Ok(entries) = std::fs::read_dir(root) else {
            return Listing::default();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let id = entry.file_name().to_str().map(str::to_string)?;
                valid_id(&id).then(|| (id, entry.path()))
            })
            .collect()
    };
    let mut listing = Listing::default();
    for (id, path) in candidates {
        match read_meta_received(&path) {
            Ok((meta, received)) => {
                if let Some(received) = received {
                    listing.received.insert(id.clone(), received);
                }
                if damaged(&path, &meta) {
                    listing.damaged.push(id.clone());
                }
                listing.saves.push((id, meta));
            }
            Err(why) => {
                // Skip a save deleted or rotated away after our snapshot.
                if path.exists() {
                    listing.unread.push(format!("save {id}: {why}"));
                }
            }
        }
    }
    listing
        .saves
        .sort_by(|a, b| b.1.saved.cmp(&a.1.saved).then_with(|| b.0.cmp(&a.0)));
    flush_verdicts();
    listing
}

/// The save `id`: its world and its meta. A damaged one is refused; one
/// this build does not read is refused naming the build that made it.
pub fn read(root: &Path, id: &str) -> Result<(sim::Save, Meta), String> {
    let folder = checked(root, id)?;
    let meta = read_meta(&folder)?;
    let bytes = whole(&folder, &meta).map_err(|error| format!("save {id}: {error}"))?;
    let save = sim::Save::decode(&bytes).map_err(|error| {
        let made = match (&meta.version, &meta.build) {
            (Some(version), Some(build)) => {
                format!("; it was made with {version} ({})", &build[..8.min(build.len())])
            }
            _ => String::new(),
        };
        format!(
            "save {id}: {error}{made}. Copies from before each release are in {}; an autosave, or the release that made it, may load it",
            safety::BACKUPS
        )
    })?;
    Ok((save, meta))
}

/// Loads save `id` from `root` into `level` under `policy`, enforcing the
/// mandatory pre-strip backup invariant (PR 4.3):
/// - Always refuses schema downgrades (`SaveLoadError::DowngradeRefused`).
/// - Under `SaveLoadPolicy::Strict`, refuses any mod add/remove/schema mismatch.
/// - Whenever `diff.requires_backup()` is true (removed mods or schema
///   upgrades), atomically copies `root/<id>` into
///   `backups/mod-strip-<id>-<YYYYMMDD>-<seq>/` BEFORE stripping or upgrading.
///   If creating the backup fails (e.g. full disk or unwritable target), the
///   load is aborted immediately with an error.
#[allow(clippy::result_large_err, clippy::too_many_arguments)]
pub fn load_for_level(
    root: &Path,
    backups: &Path,
    id: &str,
    level: &sim::Level,
    seats: u8,
    tick: Option<u64>,
    rules: std::sync::Arc<sim::RuleBook>,
    policy: sim::SaveLoadPolicy,
) -> Result<(sim::SimWorld, Meta, Option<PathBuf>), sim::SaveLoadError> {
    let (save, meta) = read(root, id).map_err(sim::SaveLoadError::Other)?;
    let diff = save.diff_mods(level);
    if !diff.downgraded.is_empty() {
        return Err(sim::SaveLoadError::DowngradeRefused(diff));
    }
    if policy == sim::SaveLoadPolicy::Strict && diff.has_mod_changes() {
        return Err(sim::SaveLoadError::StrictPolicyRefused(diff));
    }
    let backup = if diff.requires_backup() {
        let path = safety::backup_before_mod_strip(root, backups, id).map_err(|err| {
            sim::SaveLoadError::Other(format!(
                "aborted save load: mandatory pre-strip backup failed for save {id:?}: {err}"
            ))
        })?;
        Some(path)
    } else {
        None
    };
    let world = save.world_with_policy(level, seats, tick, rules, policy)?;
    Ok((world, meta, backup))
}

/// What a listing found of a save's world, kept while its file and hash
/// stay as they were and persisted in `store`: a listing hashes each world
/// once across boots and screens.
type VerdictKey = (String, u64, u128, Option<String>);

struct VerdictsState {
    loaded: bool,
    dirty: bool,
    entries: BTreeMap<VerdictKey, bool>,
}

static VERDICTS: std::sync::Mutex<VerdictsState> = std::sync::Mutex::new(VerdictsState {
    loaded: false,
    dirty: false,
    entries: BTreeMap::new(),
});

const VERDICTS_CACHE_KIND: &str = "cache/saves-verdicts-v1";
const VERDICTS_CACHE_FILE: &str = "verdicts.tsv";

fn load_verdicts_into(state: &mut VerdictsState) {
    if state.loaded {
        return;
    }
    state.loaded = true;
    let Some(store) = store::Store::open() else {
        return;
    };
    let path = store.named(VERDICTS_CACHE_KIND, VERDICTS_CACHE_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    for line in text.lines() {
        let mut parts = line.splitn(5, '\t');
        let (Some(folder), Some(len), Some(mtime), Some(hash), Some(status)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        let (Ok(len), Ok(mtime)) = (len.parse::<u64>(), mtime.parse::<u128>()) else {
            continue;
        };
        let verdict = match status {
            "ok" => false,
            "damaged" => true,
            _ => continue,
        };
        let blake3 = (!hash.is_empty() && hash != "-").then(|| hash.to_string());
        state
            .entries
            .insert((folder.to_string(), len, mtime, blake3), verdict);
    }
}

static VERDICT_FLUSH: std::sync::Mutex<()> = std::sync::Mutex::new(());
static VERDICT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn flush_verdicts() {
    let _flush = VERDICT_FLUSH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Ok(mut state) = VERDICTS.lock() else {
        return;
    };
    if !state.dirty {
        return;
    }
    let Some(store) = store::Store::open() else {
        state.dirty = false;
        return;
    };
    let mut text = String::new();
    for ((folder, len, mtime, hash), &verdict) in &state.entries {
        if folder.contains(['\t', '\n', '\r'])
            || hash
                .as_deref()
                .is_some_and(|h| h.contains(['\t', '\n', '\r']))
        {
            continue;
        }
        let hash = hash.as_deref().unwrap_or("-");
        let status = if verdict { "damaged" } else { "ok" };
        let _ = std::fmt::Write::write_fmt(
            &mut text,
            format_args!("{folder}\t{len}\t{mtime}\t{hash}\t{status}\n"),
        );
    }
    state.dirty = false;
    drop(state);

    let path = store.named(VERDICTS_CACHE_KIND, VERDICTS_CACHE_FILE);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let seq = VERDICT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = path.with_file_name(format!("verdicts.{}.{}.partial", std::process::id(), seq));
    if std::fs::write(&partial, text).is_ok()
        && fs_retry(|| std::fs::rename(&partial, &path)).is_err()
    {
        let _ = std::fs::remove_file(&partial);
    }
}

/// Whether the world in `folder` is not what `meta`'s hash says.
fn damaged(folder: &Path, meta: &Meta) -> bool {
    let file = std::fs::metadata(folder.join(WORLD));
    let Some(key) = file.as_ref().ok().and_then(|file| {
        let mtime = file
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some((
            folder.to_string_lossy().into_owned(),
            file.len(),
            mtime,
            meta.blake3.clone(),
        ))
    }) else {
        return whole(folder, meta).is_err();
    };
    let known = VERDICTS.lock().ok().and_then(|mut state| {
        load_verdicts_into(&mut state);
        state.entries.get(&key).copied()
    });
    known.unwrap_or_else(|| {
        let verdict = whole(folder, meta).is_err();
        if let Ok(mut state) = VERDICTS.lock() {
            load_verdicts_into(&mut state);
            state.entries.insert(key, verdict);
            state.dirty = true;
        }
        verdict
    })
}

#[cfg(feature = "probes")]
thread_local! {
    /// How many worlds were hashed (`whole`) on this thread, for the
    /// probes: per thread, so saves read by tests running alongside them
    /// are not counted.
    pub(crate) static HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The world in `folder`, refused as damaged when it is not what `meta`'s
/// hash says.
fn whole(folder: &Path, meta: &Meta) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(folder.join(WORLD)).map_err(|error| error.to_string())?;
    #[cfg(feature = "probes")]
    HASHED.with(|hashed| hashed.set(hashed.get() + 1));
    match &meta.blake3 {
        Some(hash) if *hash != blake3::hash(&bytes).to_hex().as_str() => {
            Err("the save is damaged: its world is not the one saved".into())
        }
        _ => Ok(bytes),
    }
}

/// Save `id`'s world as written and its meta, undecoded, refused when
/// either is missing or the world is not what the meta's hash says: for a
/// tool that tells the decoder's refusals apart (`edit::open`).
pub fn read_bytes(root: &Path, id: &str) -> Result<(Vec<u8>, Meta), String> {
    let folder = checked(root, id)?;
    let meta = read_meta(&folder)?;
    Ok((whole(&folder, &meta)?, meta))
}

/// `save` written as `slot` (a new number without one), with `meta`; its
/// id.
pub fn write(
    root: &Path,
    slot: Option<&str>,
    save: &sim::Save,
    meta: &Meta,
) -> Result<String, String> {
    write_encoded(root, slot, &save.encode(), meta, None)
}

/// `world` (a save as `sim::Save::encode` makes it) written as `slot` (a
/// new number without one), with `meta` and the `story` of it if there is
/// one; its id.
pub fn write_encoded(
    root: &Path,
    slot: Option<&str>,
    world: &[u8],
    meta: &Meta,
    story: Option<&Story>,
) -> Result<String, String> {
    let _io = SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let id = match slot {
        Some(id) => id.to_string(),
        None => next_id_unlocked(root, "")?,
    };
    write_files_unlocked(root, &id, world, meta, story, None)?;
    Ok(id)
}

/// `world` (a save as `sim::Save::encode` makes it) written as a new save
/// with the number after the highest, with `meta`, the `story` of it, and
/// the picture `shot` (a PNG, the save screens' `ui::assets::SHOT_FILE`) if
/// there is one; its id. It never replaces a save: when a save of that
/// number appears while it is written, nothing is written and it says so.
pub fn write_new(
    root: &Path,
    world: &[u8],
    meta: &Meta,
    story: Option<&Story>,
    shot: Option<&[u8]>,
) -> Result<String, String> {
    let _io = SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let id = next_id_unlocked(root, "")?;
    let folder = checked(root, &id)?;
    let fresh = beside(root, &id, FRESH);
    let remove = |path: &Path| fs_retry(|| std::fs::remove_dir_all(path)).map_err(failed(path));
    if fresh.exists() {
        remove(&fresh)?;
    }
    std::fs::create_dir_all(&fresh).map_err(failed(&fresh))?;
    let filled = fill(&fresh, world, meta, story, None).and_then(|()| match shot {
        Some(bytes) => {
            let path = fresh.join(ui::assets::SHOT_FILE);
            std::fs::write(&path, bytes).map_err(failed(&path))
        }
        None => Ok(()),
    });
    // A save of this number made meanwhile, by another program, stays.
    let filled = filled.and_then(|()| {
        if folder.exists() {
            Err(format!("save {id} appeared while the new save was written"))
        } else {
            fs_retry(|| std::fs::rename(&fresh, &folder)).map_err(failed(&folder))
        }
    });
    if let Err(error) = filled {
        let _ = remove(&fresh);
        return Err(error);
    }
    Ok(id)
}

/// The playthrough checkpoint `bytes` written into the saves folder `root`
/// as save `id`, named and titled by `titles` (the Load screen's name, then
/// the area's title), saved at `saved` (seconds since 1970). Its module is
/// the one the checkpoint was made in. The save leaves out the test aids
/// the playthrough played with (`sim::Snapshot::without_test_aids`), so a
/// player loading it can be hurt and deals normal damage. The checkpoint
/// itself keeps them.
pub fn write_checkpoint(
    root: &Path,
    id: &str,
    bytes: &[u8],
    (name, title): (&str, &str),
    saved: u64,
) -> Result<(), String> {
    let mut save = sim::Save::decode(bytes).map_err(|error| error.to_string())?;
    save.snapshot.without_test_aids();
    let meta = Meta {
        name: name.to_string(),
        module: save
            .snapshot
            .place
            .as_ref()
            .map_or_else(|| save.level.name.clone(), |place| place.module.clone()),
        area: title.to_string(),
        saved,
        seats: save.snapshot.seats(),
        cheats: save.snapshot.cheats.used,
        ..Meta::default()
    };
    write(root, Some(id), &save, &meta).map(|_| ())
}

/// Save `id` written again as `world` (a save as `sim::Save::encode` makes
/// it) with `meta` and `story`, keeping where it came from when it is a
/// copy of another's game (`copies::Received`): for a tool that changes a
/// save in place (the save editor).
pub fn rewrite(
    root: &Path,
    id: &str,
    world: &[u8],
    meta: &Meta,
    story: Option<&Story>,
) -> Result<(), String> {
    let received = read_meta_received(&checked(root, id)?)
        .ok()
        .and_then(|(_, received)| received);
    write_files(root, id, world, meta, story, received.as_ref())
}

/// The story of save `id`; none where it has none or it does not read:
/// a load never fails for it.
pub fn read_story(root: &Path, id: &str) -> Option<Story> {
    let text = std::fs::read_to_string(checked(root, id).ok()?.join(STORY)).ok()?;
    serde_json::from_str(&text).ok()
}

/// What this machine last played, beside the saves (`played.json`): what
/// the main menu shows, kept by a guest as by a host, whoever's save it is
/// (KOTOR 2 keeps its menu's figure outside its saves too).
const PLAYED: &str = "played.json";

/// The game last played here: where, when, and how it was won.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Played {
    /// The game (`k1`, `tsl`) and module.
    pub game: String,
    pub module: String,
    /// When (Unix seconds).
    pub saved: u64,
    /// This player's own character as the game was won; none while it
    /// goes on.
    pub won: Option<Winner>,
    /// How many times KOTOR 2 has been completed on this machine
    /// (`GameCompleted` in `swkotor2.ini`), seeded into a new KOTOR 2 game's
    /// `GBL_GAME_COMPLETE` so its scripts unlock the multi-completion easter
    /// eggs once `GBL_GAME_COMPLETE > 2`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tsl_completed: u32,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// A player's character as its game was won.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Winner {
    /// Its `appearance.2da` row, the body armour it wore, and its
    /// alignment (0 dark to 100 light).
    pub appearance: u16,
    pub armour: Option<String>,
    pub alignment: u8,
}

/// Keeps `played` as what was last played here. The file is written whole
/// beside its place and then renamed into it, so a program that stops
/// while writing it leaves the old file.
pub fn write_played(root: &Path, played: &Played) -> Result<(), String> {
    let text = serde_json::to_string(played).map_err(|error| error.to_string())?;
    store::write_atomically(&root.join(PLAYED), text.as_bytes()).map_err(|error| error.to_string())
}

/// What was last played here. It is none before anything was played. A
/// file that does not read is moved aside (`store::set_aside`), so that the
/// next start does not read it again, and the error says why and where the
/// file went. The caller then goes on as if nothing was played.
pub fn read_played(root: &Path) -> Result<Option<Played>, String> {
    let path = root.join(PLAYED);
    let Ok(bytes) = std::fs::read(&path) else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|error| {
        let kept = match store::set_aside(&path) {
            Ok(aside) => format!("it was kept as {}", aside.display()),
            Err(why) => format!("it could not be moved aside: {why}"),
        };
        format!("{}: {error}; {kept}", path.display())
    })
}

/// What a player is asked when save `id` cannot be loaded exactly and has
/// a story to restore (spec 4b), with the release and commit its meta names;
/// none without a story, when the refusal is told as it is.
pub fn restore_prompt(root: &Path, id: &str) -> Option<String> {
    read_story(root, id)?;
    let meta = checked(root, id)
        .ok()
        .and_then(|folder| read_meta(&folder).ok());
    let meta = meta.unwrap_or_else(Meta::default);
    let version = meta.version.as_deref().unwrap_or("an earlier release");
    let made = match meta.build.as_deref() {
        Some(build) => format!("{version} ({})", build.chars().take(8).collect::<String>()),
        None => version.to_string(),
    };
    Some(format!(
        "This save was made with {made} and can't be loaded as it is. Restore your story progress? You keep your party, items, journal and choices. Areas you already visited may reset."
    ))
}

/// `root`'s folder for `id` ending in `end` (`FRESH`, `ASIDE`).
fn beside(root: &Path, id: &str, end: &str) -> PathBuf {
    root.join(format!(".{id}{end}"))
}

fn failed(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |error| format!("{}: {error}", path.display())
}

/// `world` (a save's bytes), `meta` and `story` written as `id`, with where
/// it came from when it is a copy: whole into a folder of its own, then
/// renamed into its place (the save there before set aside meanwhile, then
/// removed). The story is stamped with the meta's build and time.
fn write_files(
    root: &Path,
    id: &str,
    world: &[u8],
    meta: &Meta,
    story: Option<&Story>,
    received: Option<&copies::Received>,
) -> Result<(), String> {
    let _io = SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    write_files_unlocked(root, id, world, meta, story, received)
}

pub(crate) fn write_files_unlocked(
    root: &Path,
    id: &str,
    world: &[u8],
    meta: &Meta,
    story: Option<&Story>,
    received: Option<&copies::Received>,
) -> Result<(), String> {
    let folder = checked(root, id)?;
    restore_unlocked(root);
    // A save written over a bookmarked one keeps the bookmark.
    let kept;
    let meta = if !meta.bookmarked && read_meta(&folder).is_ok_and(|old| old.bookmarked) {
        kept = Meta {
            bookmarked: true,
            ..meta.clone()
        };
        &kept
    } else {
        meta
    };
    let (fresh, aside) = (beside(root, id, FRESH), beside(root, id, ASIDE));
    // Left by a write that stopped (an aside, once its save is in place).
    let remove = |path: &Path| fs_retry(|| std::fs::remove_dir_all(path)).map_err(failed(path));
    if fresh.exists() {
        remove(&fresh)?;
    }
    if aside.exists() && folder.exists() {
        remove(&aside)?;
    }
    std::fs::create_dir_all(&fresh).map_err(failed(&fresh))?;
    if let Err(error) = fill(&fresh, world, meta, story, received) {
        // A full disk: nothing half-written is left.
        let _ = remove(&fresh);
        return Err(error);
    }
    let replacing = folder.exists();
    if replacing {
        fs_retry(|| std::fs::rename(&folder, &aside)).map_err(failed(&folder))?;
    }
    if let Err(error) = fs_retry(|| std::fs::rename(&fresh, &folder)) {
        if replacing {
            let _ = fs_retry(|| std::fs::rename(&aside, &folder));
        }
        return Err(failed(&folder)(error));
    }
    // Saved: an aside not removed now is at the next write of `id`.
    if replacing {
        let _ = remove(&aside);
    }
    Ok(())
}

/// `world`, `meta` and `story` written as the files of `folder`, which
/// exists: the meta carrying the world's hash, the story stamped with the
/// meta's build and time.
fn fill(
    folder: &Path,
    world: &[u8],
    meta: &Meta,
    story: Option<&Story>,
    received: Option<&copies::Received>,
) -> Result<(), String> {
    let meta = Meta {
        blake3: Some(blake3::hash(world).to_hex().to_string()),
        ..meta.clone()
    };
    let text = serde_json::to_vec_pretty(&meta_file(&meta, received)).expect("a meta serializes");
    // On the disk before the renames: a power cut leaves the old save or
    // the new one whole.
    let story = story.map(|story| {
        let stamped = Story {
            build: meta.build.clone().unwrap_or_else(String::new),
            saved: meta.saved,
            ..story.clone()
        };
        serde_json::to_vec_pretty(&stamped).expect("a story serializes")
    });
    let files = [
        (WORLD, Some(world)),
        (META, Some(text.as_slice())),
        (STORY, story.as_deref()),
    ];
    for (name, bytes) in files
        .into_iter()
        .filter_map(|(name, bytes)| Some((name, bytes?)))
    {
        let path = folder.join(name);
        // The handle that wrote it: Windows refuses to flush a read-only one.
        std::fs::File::create(&path)
            .and_then(|mut file| {
                std::io::Write::write_all(&mut file, bytes)?;
                file.sync_all()
            })
            .map_err(failed(&path))?;
    }
    Ok(())
}

/// Each save set aside (`.0001.old`) whose id is free put back: the
/// program stopped before the save replacing it was in place.
fn restore_unlocked(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|name| name.strip_prefix('.')?.strip_suffix(ASIDE))
        else {
            continue;
        };
        let place = root.join(id);
        if valid_id(id) && !place.exists() {
            let _ = fs_retry(|| std::fs::rename(entry.path(), &place));
        }
    }
}

/// The save `id` gone.
pub fn delete(root: &Path, id: &str) -> Result<(), String> {
    let _io = SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let folder = checked(root, id)?;
    fs_retry(|| std::fs::remove_dir_all(&folder))
        .map_err(|error| format!("{}: {error}", folder.display()))
}

/// `prefix` and the number after the highest of the saves named so
/// (`""`: this machine's own, `RECEIVED`: the copies); refused when no
/// number is left after it.
fn next_id(root: &Path, prefix: &str) -> Result<String, String> {
    let _io = SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    next_id_unlocked(root, prefix)
}

fn next_id_unlocked(root: &Path, prefix: &str) -> Result<String, String> {
    restore_unlocked(root);
    let highest = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let digits = name.to_str()?.strip_prefix(prefix)?;
            digits
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| digits.parse::<u32>().ok())?
        })
        .max()
        .unwrap_or(0);
    let next = highest
        .checked_add(1)
        .ok_or_else(|| format!("no save number is left after {prefix}{highest}"))?;
    Ok(format!("{prefix}{next:04}"))
}

/// Now, in Unix seconds.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `meta.json` for `meta`, made here or `received`.
fn meta_file(meta: &Meta, received: Option<&copies::Received>) -> MetaFile {
    MetaFile {
        meta: meta.clone(),
        received: received.cloned(),
    }
}

pub(crate) fn read_meta(folder: &Path) -> Result<Meta, String> {
    read_meta_received(folder).map(|(meta, _)| meta)
}

fn read_meta_received(folder: &Path) -> Result<(Meta, Option<copies::Received>), String> {
    let text = std::fs::read_to_string(folder.join(META)).map_err(|error| error.to_string())?;
    parse_meta(&text)
}

/// A meta's text: the meta, and where it came from if it is a copy.
fn parse_meta(text: &str) -> Result<(Meta, Option<copies::Received>), String> {
    let file: MetaFile = serde_json::from_str(text).map_err(|error| format!("{META}: {error}"))?;
    Ok((file.meta, file.received))
}

/// Why the game cannot be saved now, as KOTOR refuses (its rules beside
/// these, a module loading and a movie, are the host's to know), and on an
/// arena's level (the combat arena or sandbox: a test bed, never a game to
/// keep; a save there would take the autosave's place): `seat`'s
/// body is down, a conversation is under way, the party is in combat
/// (`Snapshot::in_combat`, the one test), a break holds, a ready check
/// waits at an exit (`paused_by`, `ready`: the party's calls) or a minigame
/// is in play (a swoop race, the turret, a pazaak match: KOTOR saves none
/// [verify in the game]). Another player's conversation or match is told
/// in its body's name, its entity's in `level` (R11: "Carth is in a
/// conversation."); `seat`'s own, a party conversation, the host's, two
/// others', or a body with no name, in KOTOR's words.
pub fn refusal(snapshot: &sim::Snapshot, seat: sim::Seat, level: &sim::Level) -> Option<String> {
    refusal_with_arena(snapshot, seat, level, false)
}

/// The same restrictions for a persistent Sandbox with its own save root.
/// Only the arena test-bed restriction is relaxed; gameplay refusals remain.
pub fn sandbox_refusal(
    snapshot: &sim::Snapshot,
    seat: sim::Seat,
    level: &sim::Level,
) -> Option<String> {
    refusal_with_arena(snapshot, seat, level, true)
}

fn refusal_with_arena(
    snapshot: &sim::Snapshot,
    seat: sim::Seat,
    level: &sim::Level,
    persistent: bool,
) -> Option<String> {
    use sim::party::{IN_CONVERSATION, PLAYING_PAZAAK};
    let me = snapshot.body(seat);
    let own = me.map(|me| me.id.0);
    let down = me
        .and_then(|me| me.fighter.as_ref())
        .is_some_and(|fighter| !fighter.alive());
    // `body` is `doing` something: named, or `seat`'s own or nameless in
    // KOTOR's `words`.
    let busy = |body: u32, doing: &str, words: &str| {
        let objects = sim::Instances::in_snapshot(level, snapshot);
        let name = snapshot
            .get(sim::SimId(body))
            .filter(|_| Some(body) != own)
            .and_then(|entity| objects.of_entity(entity))
            .map(|facts| facts.name.as_str())
            .filter(|name| !name.is_empty());
        name.map_or_else(|| words.to_string(), |name| format!("{name} is {doing}."))
    };
    // A conversation under way, named for the first guest's body standing in
    // one, in seat order; in KOTOR's words when `seat`'s body stands in one,
    // a party one holds every seat (`talk_for`), only the host's character
    // talks, or only others do (two others talking, a guest's body none).
    let talking = (!snapshot.talk.conversations.is_empty()).then(|| {
        let mine = snapshot.talk_for(seat).is_some();
        let guest = (1..snapshot.seats())
            .map(sim::Seat)
            .find(|guest| snapshot.stands_in(*guest).is_some());
        guest
            .filter(|_| !mine)
            .and_then(|guest| snapshot.body(guest))
            .map(|body| body.id.0)
    });
    if level.arena_rules().is_some() && !persistent {
        Some(ARENA.into())
    } else if down {
        Some("You cannot save while you are down.".into())
    } else if let Some(theirs) = talking {
        let words = "You cannot save during a conversation.";
        Some(theirs.map_or_else(|| words.into(), |who| busy(who, IN_CONVERSATION, words)))
    } else if snapshot.in_combat {
        Some("You cannot save during combat.".into())
    } else if snapshot.paused_by.is_some() {
        Some("You cannot save during a break.".into())
    } else if snapshot.pending_mode_switch.is_some() {
        Some("You cannot save while the combat mode is changing.".into())
    } else if snapshot.ready.is_some() {
        Some("You cannot save while the party waits at an exit.".into())
    } else if snapshot.minigame.is_some() {
        Some(MINIGAME.into())
    } else if let Some(table) = snapshot.pazaak.first() {
        // The match `seat` plays, else another player's.
        let player = snapshot.pazaak_of(seat).unwrap_or(table).player;
        Some(busy(player, PLAYING_PAZAAK, MINIGAME))
    } else {
        None
    }
}

/// KOTOR's refusal during a minigame.
const MINIGAME: &str = "You cannot save during a minigame.";
/// What an arena's level refuses a save with (`refusal`).
const ARENA: &str = "The combat arena is not saved.";

#[cfg(feature = "probes")]
mod checkpoint_probes;
#[cfg(feature = "probes")]
pub use checkpoint_probes::probes as checkpoint_probes;
#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use corpus::probes as corpus_probes;
#[cfg(feature = "probes")]
pub use probes::{bookmark_probes, refusal_probes, story_probes};
#[cfg(feature = "probes")]
pub use safety::probes as safety_probes;
#[cfg(feature = "probes")]
mod startup_probes;
#[cfg(feature = "probes")]
pub use startup_probes::probes as startup_probes;
