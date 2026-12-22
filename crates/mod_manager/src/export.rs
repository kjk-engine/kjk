//! Exporting and importing profiles as plain TOML `.kjkprofile` files
//! (plan section 6.5).
//!
//! A `.kjkprofile` file contains `format_version = 1`, the profile's TOML
//! without any path of this computer, and a `[[mods]]` list that names each
//! mod's library entry (or `local = true` when the mod is outside the
//! library). It contains none of the mods' files.
//!
//! The file can come from a stranger, so an import takes only what
//! [`checked`] and [`mod_entries`] allow: the parts of the game, and mods
//! whose names are mod IDs. kjk finds each mod's files in the local library,
//! first by content digest, then by `id` and `version`. A mod that is not
//! there gets a path that does not exist, so `issues::offline` reports
//! `M109` and pauses it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use vfs::Game;
use vfs::profile::{LayerKind, Profile};

use crate::access::{Access, Caller};
use crate::bus::{self, Service, Target};
use crate::issues::game_name;
use crate::library::{self, Entry};
use crate::{Error, ErrorCode, Paths, Result, fsio, query, store, untrusted};

/// The only `.kjkprofile` format version this build writes and reads.
pub const FORMAT_VERSION: i64 = 1;

/// The end of a profile file's name, after its last dot.
pub const EXTENSION: &str = "kjkprofile";

/// The largest `.kjkprofile` file that kjk reads, in bytes (1 MiB).
pub const MAX_EXPORT_BYTES: u64 = 1024 * 1024;

/// The most mods that a `.kjkprofile` file may have.
pub const MAX_MODS: usize = 2000;

/// The `[[mods]]` entry of one mod in a `.kjkprofile` file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportMod {
    pub id: Option<String>,
    pub version: Option<String>,
    pub name: Option<String>,
    pub digest: Option<String>,
    pub files: Option<u64>,
    pub bytes: Option<u64>,
    pub source: Option<String>,
    /// True when the mod was outside the library on the exporting computer.
    pub local: bool,
}

/// A `.kjkprofile` file that kjk read and checked.
#[derive(Clone, Debug)]
pub struct ProfileExport {
    /// The profile. Its name is the text in the file, and no mod in it has
    /// a path.
    pub profile: Profile,
    /// The `[[mods]]` entries by layer name.
    pub mods: BTreeMap<String, ExportMod>,
    /// A digest of the file. A waiting plan keeps it, so that an approval
    /// refuses a file that changed after the AI made the plan.
    pub stamp: String,
}

/// The answer of `profile_export`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Exported {
    pub profile: String,
    pub game: &'static str,
    pub path: String,
    pub mods: usize,
    pub local_mods: usize,
}

/// Whether `text` is a slug that is safe as one part of a path.
fn safe_slug(text: &str) -> bool {
    crate::slug::is_slug(text) && !text.contains("..")
}

/// Whether `name` names a part of the game, such as `override`.
fn is_game_part(name: &str) -> bool {
    LayerKind::parse(name).is_ok_and(LayerKind::is_foundation)
}

/// The bytes of the file `path`. A folder, a link, a pipe and a file larger
/// than [`MAX_EXPORT_BYTES`] are refused.
fn read_bounded(path: &Path) -> Result<Vec<u8>> {
    let failed = |error: io::Error| Error::io(path.display(), error);
    let regular = |meta: fs::Metadata| {
        if meta.is_file() {
            Ok(())
        } else {
            Err(Error::bad(format!("{} is not a file", path.display())))
        }
    };
    // Opening a pipe waits for its writer, so the kind is checked first.
    regular(path.symlink_metadata().map_err(failed)?)?;
    let file = File::open(path).map_err(failed)?;
    regular(file.metadata().map_err(failed)?)?;
    let mut bytes = Vec::new();
    (file.take(MAX_EXPORT_BYTES + 1).read_to_end(&mut bytes)).map_err(failed)?;
    Ok(bytes)
}

/// Escapes `text` as a TOML basic string, including surrounding quotes.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\x7f' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `profile` and the entries `mods` as the text of a `.kjkprofile` file,
/// without any path of this computer.
fn format_export(profile: &Profile, mods: &BTreeMap<String, ExportMod>) -> String {
    let mut clean = profile.clone();
    clean.rules_override = None;
    for layer in &mut clean.layers {
        // `Profile::from_toml` requires a `path` on each mod layer, so the
        // file has one that means nothing. An import never uses it.
        layer.path = (!layer.kind.is_foundation())
            .then(|| PathBuf::from(format!("exported/{}", layer.name)));
    }
    let mut out = format!(
        "format_version = {FORMAT_VERSION}\nprofile = {}\n",
        toml_string(&clean.to_toml())
    );
    for (layer, entry) in mods {
        out.push_str(&format!("\n[[mods]]\nlayer = {}\n", toml_string(layer)));
        if entry.local {
            out.push_str("local = true\n");
        }
        for (key, value) in [
            ("id", &entry.id),
            ("version", &entry.version),
            ("name", &entry.name),
            ("digest", &entry.digest),
            ("source", &entry.source),
        ] {
            if let Some(value) = value {
                out.push_str(&format!("{key} = {}\n", toml_string(value)));
            }
        }
        for (key, value) in [("files", entry.files), ("bytes", entry.bytes)] {
            if let Some(value) = value {
                out.push_str(&format!("{key} = {value}\n"));
            }
        }
    }
    out
}

/// Where `caller` may write the export `path` (plan sections 6.5 and 9.5).
/// The player may write anywhere except in kjk's own folders. Any other
/// program may write only in the Downloads folder, and only while the player
/// lets an AI change the mods. The name must end in `.kjkprofile`.
fn export_path(paths: &Paths, path: &Path, caller: Caller) -> Result<PathBuf> {
    if !path
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case(EXTENSION))
    {
        return Err(Error::bad(format!(
            "the name of an exported profile must end in .{EXTENSION}"
        )));
    }
    let denied = |message: String| Error::new(ErrorCode::PathDenied, message);
    if caller == Caller::Person {
        let own = [paths.mods(), paths.library()];
        return if agent_guard::inside(path, &own).is_ok() {
            Err(denied(format!(
                "{} is in a folder that only kjk writes to, so choose another folder.",
                path.display()
            )))
        } else {
            agent_guard::resolved(path).map_err(denied)
        };
    }
    Access::read(paths)?.allows_ai_changes()?;
    let downloads: Vec<PathBuf> = paths.user_downloads.iter().cloned().collect();
    agent_guard::inside(path, &downloads).map_err(|_| {
        denied(format!(
            "An AI may export a profile only into the Downloads folder, and {} is elsewhere.",
            path.display()
        ))
    })
}

/// Exports the profile that `target` names to `path` for `caller`
/// ([`export_path`]). The player's export replaces an existing file, because
/// the system's save dialog already asked. Any other program's export only
/// ever makes a new file.
pub fn export_profile(
    service: &Service,
    target: &Target,
    path: &Path,
    caller: Caller,
) -> Result<Exported> {
    let paths = &service.paths;
    let out_path = export_path(paths, path, caller)?;
    let slug = service.resolve(target)?;
    let mut profile = store::read_profile(paths, &slug)?;
    use_plain_names(&mut profile);
    let entries = library::entries(paths)?;
    let (base, library) = (paths.profiles(), paths.library());
    let mods: BTreeMap<String, ExportMod> = (profile.layers.iter())
        .filter(|layer| !layer.kind.is_foundation())
        .map(|layer| {
            let entry = layer.path.as_ref().and_then(|raw| {
                (entries.iter())
                    .find(|entry| query::points_into(&base, raw, &entry.dir_in(&library)))
            });
            let named = match entry {
                Some(entry) => ExportMod {
                    id: Some(entry.id.clone()),
                    version: Some(entry.version.clone()),
                    name: Some(entry.name.clone()),
                    digest: Some(entry.digest.clone()),
                    files: Some(entry.files),
                    bytes: Some(entry.bytes),
                    source: Some(entry.source.clone()),
                    local: false,
                },
                None => ExportMod {
                    local: true,
                    ..ExportMod::default()
                },
            };
            (layer.name.clone(), named)
        })
        .collect();
    let text = format_export(&profile, &mods);
    // kjk never writes a file that it would refuse to import.
    parse(text.as_bytes())?;
    let written = if caller == Caller::Person {
        fsio::write_atomic(&out_path, text.as_bytes())
    } else {
        fsio::write_new(&out_path, text.as_bytes())
    };
    written.map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => Error::bad(format!(
            "{} exists already, and only the player may replace it",
            out_path.display()
        ))
        .hint("choose another file name"),
        _ => Error::io(out_path.display(), error),
    })?;
    Ok(Exported {
        profile: slug,
        game: profile.game.key(),
        path: out_path.display().to_string(),
        mods: mods.len(),
        local_mods: mods.values().filter(|entry| entry.local).count(),
    })
}

/// Renames each mod of `profile` whose name an import would refuse, such as
/// a mod that the player named by hand in the profile's file. The groups,
/// pins, order rules, ignored warnings and notes follow the new names.
fn use_plain_names(profile: &mut Profile) {
    let mut taken = BTreeSet::new();
    let mut renamed = BTreeMap::new();
    for layer in &mut profile.layers {
        let name = if layer.kind.is_foundation() {
            layer.kind.as_str().to_string()
        } else {
            let base = crate::slug::slug(&layer.name.replace("..", "."), "mod");
            (1..)
                .map(|n| match n {
                    1 => base.clone(),
                    n => crate::slug::with_suffix(&base, &n.to_string()),
                })
                .find(|name| safe_slug(name) && !is_game_part(name) && !taken.contains(name))
                .expect("one of endless names is free")
        };
        taken.insert(name.clone());
        let old = std::mem::replace(&mut layer.name, name.clone());
        renamed.entry(old).or_insert(name);
    }
    let rename = |name: &mut String| {
        if let Some(new) = renamed.get(name) {
            name.clone_from(new);
        }
    };
    let manager = &mut profile.manager;
    manager.pins.iter_mut().for_each(rename);
    (manager.groups.iter_mut()).for_each(|group| group.mods.iter_mut().for_each(rename));
    for rule in &mut manager.order_rules {
        rename(&mut rule.first);
        rename(&mut rule.then);
    }
    (manager.ignored.iter_mut()).for_each(|ignored| ignored.mods.iter_mut().for_each(rename));
    manager.notes = std::mem::take(&mut manager.notes)
        .into_iter()
        .map(|(mut name, note)| {
            rename(&mut name);
            (name, note)
        })
        .collect();
}

/// Reads and checks the `.kjkprofile` file `path`. It reads the file once,
/// so the stamp is the stamp of the profile that it answers.
pub fn read_export(path: &Path) -> Result<ProfileExport> {
    parse(&read_bounded(path)?)
}

/// The checked profile in `bytes`. No error repeats the file's text, because
/// a stranger may have written it and an AI may read the error.
fn parse(bytes: &[u8]) -> Result<ProfileExport> {
    if bytes.len() as u64 > MAX_EXPORT_BYTES {
        return Err(Error::bad(format!(
            "the profile file is larger than {MAX_EXPORT_BYTES} bytes, and kjk reads none that large"
        )));
    }
    let not_one = || Error::bad("the file is not a profile that kjk exported");
    let text = std::str::from_utf8(bytes).map_err(|_| not_one())?;
    let doc = toml_edit::Document::parse(text).map_err(|_| not_one())?;
    let version = doc
        .get("format_version")
        .and_then(toml_edit::Item::as_integer)
        .ok_or_else(not_one)?;
    if version != FORMAT_VERSION {
        return Err(Error::bad(format!(
            "the profile file uses format version {version}, and this kjk reads version {FORMAT_VERSION}"
        )));
    }
    let profile = doc
        .get("profile")
        .and_then(toml_edit::Item::as_str)
        .and_then(|text| Profile::from_toml(text).ok())
        .ok_or_else(not_one)?;
    let mods = match doc.get("mods") {
        Some(mods) => mod_entries(mods.as_array_of_tables().ok_or_else(not_one)?)?,
        None => BTreeMap::new(),
    };
    Ok(ProfileExport {
        profile: checked(profile)?,
        mods,
        stamp: format!("export:{}", blake3::hash(bytes).to_hex()),
    })
}

/// Refuses a file with `count` mods when that is more than [`MAX_MODS`].
fn check_count(count: usize) -> Result<()> {
    if count > MAX_MODS {
        return Err(Error::bad(format!(
            "the profile file has {count} mods, and kjk imports at most {MAX_MODS}"
        )));
    }
    Ok(())
}

/// The `[[mods]]` entries `tables` by layer name. Each name, ID and version
/// must be a slug, because kjk makes paths of them.
fn mod_entries(tables: &toml_edit::ArrayOfTables) -> Result<BTreeMap<String, ExportMod>> {
    check_count(tables.len())?;
    let mut mods = BTreeMap::new();
    for (index, table) in tables.iter().enumerate() {
        let raw = |key: &str| table.get(key).and_then(toml_edit::Item::as_str);
        let text = |key: &str| raw(key).map(untrusted::clean);
        let number = |key: &str| {
            (table.get(key))
                .and_then(toml_edit::Item::as_integer)
                .and_then(|value| u64::try_from(value).ok())
        };
        let unsafe_name = |key: &str| {
            Error::bad(format!(
                "entry {} of the profile file's mods has no usable {key}",
                index + 1
            ))
        };
        let slug = |key: &str| match raw(key) {
            Some(value) if !safe_slug(value) => Err(unsafe_name(key)),
            value => Ok(value.map(str::to_string)),
        };
        let layer = slug("layer")?.ok_or_else(|| unsafe_name("layer"))?;
        let local = (table.get("local"))
            .and_then(toml_edit::Item::as_bool)
            .unwrap_or(false);
        let entry = ExportMod {
            id: slug("id")?.filter(|_| !local),
            version: slug("version")?.filter(|_| !local),
            name: text("name"),
            digest: text("digest").filter(|_| !local),
            files: number("files"),
            bytes: number("bytes"),
            source: text("source"),
            local,
        };
        if mods.insert(layer.clone(), entry).is_some() {
            return Err(Error::bad(format!(
                "the profile file lists the mod {layer} more than once"
            )));
        }
    }
    Ok(mods)
}

/// `profile` with only what a file from another player may decide. Every
/// name must be one that kjk's own commands would make. A path, a rules file
/// and an entry that names no mod of the profile are left out.
fn checked(mut profile: Profile) -> Result<Profile> {
    if !matches!(profile.game, Game::Kotor1 | Game::Kotor2) {
        return Err(Error::bad(format!(
            "the profile file is for {}, and kjk imports only profiles for KOTOR and KOTOR II",
            game_name(profile.game)
        )));
    }
    profile.rules_override = None;
    let mut names = BTreeSet::new();
    let mut mods = BTreeSet::new();
    check_count(
        (profile
            .layers
            .iter()
            .filter(|layer| !layer.kind.is_foundation()))
        .count(),
    )?;
    for (index, layer) in profile.layers.iter_mut().enumerate() {
        layer.path = None;
        if layer.kind.is_foundation() {
            layer.name = layer.kind.as_str().to_string();
        } else if !safe_slug(&layer.name) {
            return Err(Error::bad(format!(
                "entry {} of the profile's list has a name that is no mod ID",
                index + 1
            )));
        } else if is_game_part(&layer.name) {
            return Err(Error::bad(format!(
                "the profile file has a mod with the name {}, which is a part of the game",
                layer.name
            )));
        } else {
            mods.insert(layer.name.clone());
        }
        if !names.insert(layer.name.clone()) {
            return Err(Error::bad(format!(
                "the profile file has {} more than once",
                layer.name
            )));
        }
        layer.namespace = (layer.namespace.as_deref())
            .map(untrusted::clean)
            .filter(|name| !name.is_empty());
        for file in &mut layer.hidden_files {
            *file = untrusted::clean(file);
        }
    }
    let foundation = &mut profile.foundation;
    foundation.combat_mode =
        (foundation.combat_mode.take()).and_then(|mode| bus::combat_mode(&mode).ok());
    let lists = [&mut foundation.workshop_items, &mut foundation.workshop_off];
    for items in lists.into_iter().flatten() {
        items.retain(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()));
    }
    let manager = &mut profile.manager;
    manager.locked = false;
    manager.pins.retain(|name| names.contains(name));
    let (mut group_names, mut grouped) = (BTreeSet::new(), BTreeSet::new());
    for group in &mut manager.groups {
        group.name = bus::short_name(&group.name, "group")?;
        if !group_names.insert(group.name.to_lowercase()) {
            return Err(Error::bad(
                "the profile file has two groups with the same name",
            ));
        }
        // A mod is in one group at most.
        (group.mods).retain(|name| mods.contains(name) && grouped.insert(name.clone()));
    }
    (manager.order_rules).retain(|rule| {
        rule.first != rule.then && mods.contains(&rule.first) && mods.contains(&rule.then)
    });
    manager.ignored.retain(|ignored| {
        bus::warning_code(&ignored.code).is_ok_and(|code| code == ignored.code)
            && ignored.mods.iter().all(|name| mods.contains(name))
            && (ignored.stamps.iter()).all(|stamp| stamp.bytes().all(|b| b.is_ascii_hexdigit()))
    });
    manager.notes.retain(|name, note| {
        *note = untrusted::clean(note);
        mods.contains(name)
    });
    Ok(profile)
}

/// Points each mod of `profile` at its files in the local library. `mods`
/// are the entries of the profile's file. Returns `(matched, missing)` JSON
/// summaries.
pub fn resolve_import_layers(
    paths: &Paths,
    profile: &mut Profile,
    mods: &BTreeMap<String, ExportMod>,
) -> Result<(Vec<Value>, Vec<Value>)> {
    let entries = library::entries(paths)?;
    let library = paths.library();
    let game = profile.game;
    let mut matched = Vec::new();
    let mut missing = Vec::new();
    for layer in (profile.layers.iter_mut()).filter(|layer| !layer.kind.is_foundation()) {
        let named = mods.get(&layer.name);
        if let Some(entry) = named.and_then(|named| find_match(&entries, game, named)) {
            if let Ok(kind) = LayerKind::parse(&entry.layer_kind) {
                layer.kind = kind;
            }
            layer.path = Some(paths.relative_to_profiles(&entry.content(paths)));
            matched.push(json!({ "layer": layer.name, "library": entry.key() }));
            continue;
        }
        let version = named.and_then(|named| named.id.as_ref().zip(named.version.as_ref()));
        // The place where the mod's files will be when the player adds the
        // same version. When a mod for the other game is there now, the
        // layer gets a place that stays empty.
        let place = version.filter(|(id, version)| {
            !(entries.iter()).any(|entry| entry.id == **id && entry.version == **version)
        });
        let content = match place {
            Some((id, version)) if layer.kind == LayerKind::KjkMod => {
                (library.join(id).join(version)).join(format!("{id}.kjkmod"))
            }
            Some((id, version)) => library.join(id).join(version).join("files"),
            None => library.join(".missing").join(&layer.name),
        };
        layer.path = Some(paths.relative_to_profiles(&content));
        missing.push(json!({
            "layer": layer.name,
            "local": named.is_none_or(|named| named.local),
            "id": named.and_then(|named| named.id.as_ref()),
            "version": named.and_then(|named| named.version.as_ref()),
            "library": version.map(|(id, version)| format!("{id}@{version}")),
            untrusted::KEY: untrusted::metadata([
                ("name", json!(named.and_then(|named| named.name.as_ref()))),
                ("source", json!(named.and_then(|named| named.source.as_ref()))),
            ]),
        }));
    }
    Ok((matched, missing))
}

/// The library entry for the mod `named` of a profile for `game`: one with
/// the same content digest, or else one with the same `id` and `version`. An
/// entry for the other game never matches.
fn find_match<'a>(entries: &'a [Entry], game: Game, named: &ExportMod) -> Option<&'a Entry> {
    let for_game = || {
        (entries.iter()).filter(|entry| entry.game.as_deref().is_none_or(|key| key == game.key()))
    };
    (named.digest.as_ref())
        .and_then(|digest| for_game().find(|entry| entry.digest == *digest))
        .or_else(|| {
            let (id, version) = (named.id.as_ref()?, named.version.as_ref()?);
            for_game().find(|entry| entry.id == *id && entry.version == *version)
        })
}
