//! Exporting and importing profiles as plain TOML `.kjkprofile` files
//! (plan section 6.5).
//!
//! A `.kjkprofile` file holds `format_version = 1`, the profile TOML with
//! every non-foundation layer's `path` removed so no local paths leak, and a
//! `[[mods]]` list naming each mod's library metadata (or `local = true`
//! when the mod lives outside the library). It contains no mod payloads.
//!
//! On import, every non-foundation `layer.path` from the file is discarded
//! and replaced from the local library (matching by content digest first,
//! then by `id` and `version`). A missing or local mod gets a non-existent
//! path inside the library folder so `issues::offline` reports `M109` and
//! pauses it.

use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};
use vfs::profile::{LayerKind, Profile};

use crate::access::Caller;
use crate::bus::{Service, Target};
use crate::library::{self, Entry};
use crate::{Error, ErrorCode, Paths, Result, fsio, query, store, untrusted};

/// The only `.kjkprofile` format version this build writes and reads.
pub const FORMAT_VERSION: i64 = 1;

/// The largest `.kjkprofile` file that kjk reads, in bytes (1 MiB).
pub const MAX_EXPORT_BYTES: u64 = 1024 * 1024;

/// One mod entry in a `.kjkprofile` file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportMod {
    pub layer: String,
    pub layer_kind: String,
    pub id: Option<String>,
    pub version: Option<String>,
    pub key: Option<String>,
    pub name: Option<String>,
    pub digest: Option<String>,
    pub files: Option<u64>,
    pub bytes: Option<u64>,
    pub source: Option<String>,
    /// True when the mod lived outside the library on the exporting machine.
    pub local: bool,
}

/// A parsed `.kjkprofile` file.
#[derive(Clone, Debug)]
pub struct ProfileExport {
    pub format_version: i64,
    pub profile: Profile,
    pub mods: Vec<ExportMod>,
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

/// Whether `text` is a safe single path segment slug (no `..`, no slashes).
fn safe_slug(text: &str) -> bool {
    crate::slug::is_slug(text) && !text.contains("..")
}

/// A short content stamp for a `.kjkprofile` file, stored inside waiting
/// plans so approval refuses a file that changed after the plan was made.
pub fn stamp(path: &Path) -> Result<String> {
    let bytes = read_bounded(path)?;
    Ok(format!("export:{}", blake3::hash(&bytes).to_hex()))
}

/// Reads `path` as UTF-8 bytes after enforcing [`MAX_EXPORT_BYTES`].
fn read_bounded(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::metadata(path).map_err(|error| Error::io(path.display(), error))?;
    if meta.len() > MAX_EXPORT_BYTES {
        return Err(Error::bad(format!(
            "the profile file is {} bytes, above the {} byte limit",
            meta.len(),
            MAX_EXPORT_BYTES
        )));
    }
    fs::read(path).map_err(|error| Error::io(path.display(), error))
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

/// Formats `profile` and `specs` as a `.kjkprofile` TOML document with all
/// non-foundation layer paths stripped.
pub fn format_export(profile: &Profile, specs: &[ExportMod]) -> String {
    let mut clean = profile.clone();
    for layer in &mut clean.layers {
        if !layer.kind.is_foundation() {
            // `Profile::from_toml` requires a `path` on mod layers. Store a
            // synthetic placeholder so no local machine path leaks; import
            // always replaces it from the local library.
            layer.path = Some(std::path::PathBuf::from(format!(
                "exported/{}",
                crate::slug::slug(&layer.name, "mod")
            )));
        }
    }
    let mut out = String::new();
    out.push_str(&format!("format_version = {FORMAT_VERSION}\n"));
    out.push_str(&format!("profile = {}\n", toml_string(&clean.to_toml())));
    for spec in specs {
        out.push_str("\n[[mods]]\n");
        out.push_str(&format!("layer = {}\n", toml_string(&spec.layer)));
        out.push_str(&format!("layer_kind = {}\n", toml_string(&spec.layer_kind)));
        if spec.local {
            out.push_str("local = true\n");
        }
        for (key, value) in [
            ("id", &spec.id),
            ("version", &spec.version),
            ("key", &spec.key),
            ("name", &spec.name),
            ("digest", &spec.digest),
            ("source", &spec.source),
        ] {
            if let Some(value) = value {
                out.push_str(&format!("{key} = {}\n", toml_string(value)));
            }
        }
        if let Some(files) = spec.files {
            out.push_str(&format!("files = {files}\n"));
        }
        if let Some(bytes) = spec.bytes {
            out.push_str(&format!("bytes = {bytes}\n"));
        }
    }
    out
}

/// Exports the profile named by `target` to `path`. When an AI runs the
/// command, `path` must lie inside the folders that an AI may name.
pub fn export_profile(
    service: &Service,
    target: &Target,
    path: &Path,
    caller: Caller,
) -> Result<Exported> {
    let out_path = if caller == Caller::Ai {
        service.check_ai_path(path)?
    } else {
        path.to_path_buf()
    };
    let paths = &service.paths;
    let slug = service.resolve(target)?;
    let profile = store::read_profile(paths, &slug)?;
    let entries = library::entries(paths)?;
    let base = paths.profiles();
    let lib = paths.library();
    let mut specs = Vec::new();
    let mut local_mods = 0;
    for layer in (profile.layers.iter()).filter(|layer| !layer.kind.is_foundation()) {
        let entry = layer.path.as_ref().and_then(|raw| {
            entries
                .iter()
                .find(|entry| query::points_into(&base, raw, &entry.dir_in(&lib)))
        });
        match entry {
            Some(entry) => specs.push(ExportMod {
                layer: layer.name.clone(),
                layer_kind: entry.layer_kind.clone(),
                id: Some(entry.id.clone()),
                version: Some(entry.version.clone()),
                key: Some(entry.key()),
                name: Some(entry.name.clone()),
                digest: Some(entry.digest.clone()),
                files: Some(entry.files),
                bytes: Some(entry.bytes),
                source: Some(entry.source.clone()),
                local: false,
            }),
            None => {
                local_mods += 1;
                specs.push(ExportMod {
                    layer: layer.name.clone(),
                    layer_kind: layer.kind.as_str().to_string(),
                    local: true,
                    ..ExportMod::default()
                });
            }
        }
    }
    let text = format_export(&profile, &specs);
    fsio::write_atomic(&out_path, text.as_bytes())
        .map_err(|error| Error::io(out_path.display(), error))?;
    Ok(Exported {
        profile: slug,
        game: profile.game.key(),
        path: out_path.display().to_string(),
        mods: specs.len(),
        local_mods,
    })
}

/// Parses and validates a `.kjkprofile` file from disk.
pub fn read_export(path: &Path) -> Result<ProfileExport> {
    let bytes = read_bounded(path)?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|error| Error::bad(format!("the profile file is not valid UTF-8: {error}")))?;
    let doc = toml_edit::Document::parse(text)
        .map_err(|error| Error::bad(format!("the profile file is not valid TOML: {error}")))?;
    let version = doc
        .get("format_version")
        .and_then(toml_edit::Item::as_integer)
        .ok_or_else(|| Error::bad("the profile file is missing format_version"))?;
    if version != FORMAT_VERSION {
        return Err(Error::bad(format!(
            "the profile file uses format version {version}, and kjk reads version {FORMAT_VERSION}"
        )));
    }
    let profile_text = doc
        .get("profile")
        .and_then(toml_edit::Item::as_str)
        .ok_or_else(|| Error::bad("the profile file is missing its profile table"))?;
    let profile = Profile::from_toml(profile_text)
        .map_err(|error| Error::bad(format!("the exported profile is not valid: {error}")))?;
    let mut mods = Vec::new();
    if let Some(array) = doc
        .get("mods")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for table in array {
            let text_field = |key: &str| {
                table
                    .get(key)
                    .and_then(toml_edit::Item::as_str)
                    .map(str::to_string)
            };
            let u64_field = |key: &str| {
                table
                    .get(key)
                    .and_then(toml_edit::Item::as_integer)
                    .and_then(|value| u64::try_from(value).ok())
            };
            let layer = text_field("layer")
                .ok_or_else(|| Error::bad("a mod entry in the profile file is missing layer"))?;
            let layer_kind = text_field("layer_kind").unwrap_or_else(|| "mod_folder".to_string());
            let id = text_field("id");
            let version_text = text_field("version");
            for (field, value) in [("id", &id), ("version", &version_text)] {
                if let Some(value) = value
                    && !safe_slug(value)
                {
                    return Err(Error::new(
                        ErrorCode::BadRequest,
                        format!("the mod entry {layer:?} has an unsafe {field} value"),
                    ));
                }
            }
            mods.push(ExportMod {
                layer,
                layer_kind,
                id,
                version: version_text,
                key: text_field("key"),
                name: text_field("name"),
                digest: text_field("digest"),
                files: u64_field("files"),
                bytes: u64_field("bytes"),
                source: text_field("source"),
                local: table
                    .get("local")
                    .and_then(toml_edit::Item::as_bool)
                    .unwrap_or(false),
            });
        }
    }
    Ok(ProfileExport {
        format_version: version,
        profile,
        mods,
    })
}

/// Rewrites every non-foundation layer path in `profile` from the local
/// library, ignoring any path that came from the `.kjkprofile` file. Returns
/// `(matched, missing)` JSON summaries.
pub fn resolve_import_layers(
    paths: &Paths,
    profile: &mut Profile,
    specs: &[ExportMod],
) -> Result<(Vec<Value>, Vec<Value>)> {
    let entries = library::entries(paths)?;
    let lib = paths.library();
    let mut matched = Vec::new();
    let mut missing = Vec::new();
    for layer in (profile.layers.iter_mut()).filter(|layer| !layer.kind.is_foundation()) {
        // Never trust a path embedded inside the imported file.
        layer.path = None;
        let spec = specs.iter().find(|spec| spec.layer == layer.name);
        let found = spec.and_then(|spec| find_match(&entries, spec));
        if let Some(entry) = found {
            if let Ok(kind) = LayerKind::parse(&entry.layer_kind) {
                layer.kind = kind;
            }
            layer.path = Some(paths.relative_to_profiles(&entry.content(paths)));
            matched.push(json!({
                "layer": layer.name,
                "library": entry.key(),
            }));
            continue;
        }
        let (target, local, id, version, key, name, source) = match spec {
            Some(spec) if !spec.local => match (&spec.id, &spec.version) {
                (Some(id), Some(version)) if safe_slug(id) && safe_slug(version) => {
                    let content = if spec.layer_kind == "kjkmod" {
                        format!("{id}.kjkmod")
                    } else {
                        "files".to_string()
                    };
                    (
                        lib.join(id).join(version).join(content),
                        false,
                        Some(id.clone()),
                        Some(version.clone()),
                        Some(format!("{id}@{version}")),
                        spec.name.clone(),
                        spec.source.clone(),
                    )
                }
                _ => (
                    lib.join(".missing")
                        .join(crate::slug::slug(&layer.name, "mod")),
                    spec.local,
                    spec.id.clone(),
                    spec.version.clone(),
                    spec.key.clone(),
                    spec.name.clone(),
                    spec.source.clone(),
                ),
            },
            Some(spec) => (
                lib.join(".missing")
                    .join(crate::slug::slug(&layer.name, "mod")),
                true,
                None,
                None,
                None,
                spec.name.clone(),
                spec.source.clone(),
            ),
            None => (
                lib.join(".missing")
                    .join(crate::slug::slug(&layer.name, "mod")),
                true,
                None,
                None,
                None,
                None,
                None,
            ),
        };
        layer.path = Some(paths.relative_to_profiles(&target));
        missing.push(json!({
            "layer": layer.name,
            "local": local,
            "id": id,
            "version": version,
            "library": key,
            untrusted::KEY: untrusted::metadata([
                ("name", name.into()),
                ("source", source.into()),
            ]),
        }));
    }
    Ok((matched, missing))
}

/// Finds a local library entry for `spec`: exact content digest first, then
/// exact `id` and `version`.
fn find_match<'a>(entries: &'a [Entry], spec: &ExportMod) -> Option<&'a Entry> {
    if spec.local {
        return None;
    }
    if let Some(digest) = spec.digest.as_deref()
        && let Some(entry) = entries.iter().find(|entry| entry.digest == digest)
    {
        return Some(entry);
    }
    if let (Some(id), Some(version)) = (spec.id.as_deref(), spec.version.as_deref()) {
        return entries
            .iter()
            .find(|entry| entry.id == id && entry.version == version);
    }
    None
}
