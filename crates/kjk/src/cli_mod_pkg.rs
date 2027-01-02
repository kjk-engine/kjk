//! PR 4.4 Agent-first `kjk mod` packaging, Ed25519 trust, and automated
//! verification commands (`keygen`, `pack`, `sign`, `verify`, `test`) with
//! structured `KJK-*` diagnostic codes and fix hints.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use map_build::copied::CopiedRoomError;
use mod_assets::Converted;
use mod_manager::ErrorCode;
use mod_manager::fsio::WriteFolder;
use mod_manager::issues::count;
use mod_manager::text::size;
use record::pkg::{Compression, KjkmArchive, ModSource};
use record::trust::{
    TofuStore, TrustRing, generate_signing_key, hex_encode, read_key_file, sign_kjkm, verify_kjkm,
    write_key_file,
};
use serde_json::{Value, json};
use vfs::Discovery;
use vfs::kjkm::{
    KjkmError, MAX_ARCHIVE_BYTES, MAX_ENTRIES, MAX_ENTRY_UNCOMPRESSED, MAX_PATH_BYTES,
    MAX_TOTAL_UNCOMPRESSED,
};

use crate::cli_mod::{Among, OutputFormat, exec_check_among};

/// Compression CLI selector for `kjk mod pack`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum PackCompression {
    Store,
    Deflate,
    Lz4,
}

impl From<PackCompression> for Compression {
    fn from(c: PackCompression) -> Self {
        match c {
            PackCompression::Store => Compression::Store,
            PackCompression::Deflate => Compression::Deflate,
            PackCompression::Lz4 => Compression::Lz4,
        }
    }
}

/// The hint for a mod with a mistake in its files.
const CORRECT: &str =
    "Correct the files that the error names. `kjk mod check <dir>` finds the same mistakes.";

/// The error of a command, with the code `code` in `diagnostics`. The fields
/// `error_code`, `message` and `hint` are those of every other `kjk mod`
/// command.
fn diag_error(
    format: OutputFormat,
    code: &str,
    message: impl AsRef<str>,
    hint: &str,
) -> (ExitCode, String) {
    let message = crate::mod_reports::one_line_each(message.as_ref());
    let general = match code {
        "KJK-P001" => ErrorCode::Io,
        "KJK-P002" => ErrorCode::BadRequest,
        _ => ErrorCode::ModInvalid,
    };
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "ok": false,
            "status": "error",
            "error_code": general.as_str(),
            "message": message,
            "hint": hint,
            "diagnostics": [{
                "code": code,
                "severity": "error",
                "message": message,
                "hint": hint,
            }]
        })
        .to_string(),
        OutputFormat::Text => format!("error[{code}]: {message}\n  hint: {hint}"),
    };
    (ExitCode::from(2), out)
}

/// Generates a fresh Ed25519 mod signing keypair (`kjk mod keygen`).
pub fn exec_keygen(out_path: &Path, format: OutputFormat) -> (ExitCode, String) {
    let key = match generate_signing_key() {
        Ok(k) => k,
        Err(err) => {
            return diag_error(
                format,
                "KJK-P001",
                err,
                "Check OS cryptographic RNG availability and retry.",
            );
        }
    };
    if let Err(err) = write_key_file(out_path, &key) {
        return diag_error(
            format,
            "KJK-P001",
            err,
            "Ensure the output directory is writable.",
        );
    }
    let pubkey = hex_encode(key.verifying_key().as_bytes());
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "ok": true,
            "status": "ok",
            "key_file": out_path.display().to_string(),
            "public_key": pubkey,
        })
        .to_string(),
        OutputFormat::Text => format!(
            "Wrote Ed25519 signing keypair to {}\npublic_key = {pubkey}",
            out_path.display()
        ),
    };
    (ExitCode::SUCCESS, out)
}

/// The file of `kjk mod pack` without `--out`, in the folder `dist` of the mod's
/// folder `dir`. That folder is not part of the mod. The name has only text that
/// kjk checked.
pub(crate) fn default_package(
    manifest: &record::ModManifest,
    dir: &Path,
) -> Result<PathBuf, String> {
    Ok(dir.join("dist").join(record::package_name(manifest)?))
}

/// The folder and the name of the package `target`.
fn package_place(target: &Path) -> Result<(WriteFolder, &OsStr), String> {
    let name = (target.file_name()).ok_or("the path of the package has no file name")?;
    let parent = (target.parent()).filter(|parent| !parent.as_os_str().is_empty());
    let folder = WriteFolder::at(parent.unwrap_or(Path::new(".")))
        .map_err(|error| format!("the package's folder: {error}"))?;
    Ok((folder, name))
}

/// Packs a mod folder into a canonical `KJKM` v1 `.kjkmod` archive (`kjk mod pack`),
/// optionally signing it with an Ed25519 key in one step.
pub fn exec_pack(
    dir: &Path,
    out_path: Option<&Path>,
    compression: PackCompression,
    key_path: Option<&Path>,
    format: OutputFormat,
) -> (ExitCode, String) {
    let discovery = kjk_game::discover();
    exec_pack_with_discovery(dir, out_path, compression, key_path, format, &discovery)
}

/// Like [`exec_pack`], using an explicit [`vfs::Discovery`] to locate the stock
/// game install when checking `modules/*.mod` files for copied stock room files
/// (decision D26).
pub fn exec_pack_with_discovery(
    dir: &Path,
    out_path: Option<&Path>,
    compression: PackCompression,
    key_path: Option<&Path>,
    format: OutputFormat,
    discovery: &Discovery,
) -> (ExitCode, String) {
    if let Err(err) = record::limits::check_files(dir) {
        return diag_error(format, "KJK-M002", err, CORRECT);
    }
    let manifest_path = dir.join("mod.toml");
    let manifest = match record::ModManifest::from_file(&manifest_path) {
        Ok(m) => m,
        Err(err) => {
            return diag_error(
                format,
                "KJK-M001",
                err,
                "Fix mod.toml schema errors (`kjk mod check <dir>`) before packing.",
            );
        }
    };
    let default = match default_package(&manifest, dir) {
        Ok(default) => default,
        Err(err) => {
            let hint = "Correct the version in mod.toml before packing.";
            return diag_error(format, "KJK-M001", err, hint);
        }
    };
    let target = out_path.map_or(default, Path::to_path_buf);
    // The conversion of the models takes time. The package goes to the folder
    // that the path means now.
    let (folder, name) = match package_place(&target) {
        Ok(place) => place,
        Err(err) => {
            let hint = "Name a file in a folder that kjk can write to.";
            return diag_error(format, "KJK-P001", err, hint);
        }
    };
    if let Err(err) = record::check_level_files(&manifest, &ModSource::Dir(dir.to_path_buf())) {
        return diag_error(
            format,
            "KJK-M001",
            err,
            "Fix level file or capability errors (`kjk mod check <dir>`) before packing.",
        );
    }
    let mut map_warnings = Vec::new();
    if let Err(err) = crate::cli_mod::maps_and_cuts_checked(
        manifest.game,
        &[(&manifest, dir)],
        true,
        discovery,
        &mut map_warnings,
    ) {
        return diag_error(
            format,
            "KJK-M001",
            err,
            "Fix map recipe or cut reference errors (`kjk mod check <dir>`) before packing.",
        );
    }
    if let Err(err) = crate::cli_mod::ja_assets_checked(&[(&manifest, dir)], discovery) {
        return diag_error(
            format,
            "KJK-M001",
            err,
            "Fix Jedi Academy asset, cut digest or sky errors (`kjk mod check <dir>`) before packing.",
        );
    }
    if let Err((code, err, hint)) = check_redistributable_mod_archives(&manifest, dir, discovery) {
        return diag_error(format, code, err, hint);
    }
    // The package gets the modules that are there. Packing runs no code of
    // the mod.
    let outdated = match crate::cli_mod_wasm::ready(&manifest, dir) {
        Ok(outdated) => outdated,
        Err(err) => {
            let hint = "Build the mod's modules with `kjk mod build <mod>` before packing.";
            return diag_error(format, "KJK-W001", err, hint);
        }
    };
    let converted = match convert_all(dir, manifest.game) {
        Ok(converted) => converted,
        Err((code, err, hint)) => return diag_error(format, code, err, hint),
    };
    if let Some(err) = mistake_in(dir, discovery) {
        return diag_error(format, "KJK-M001", err, CORRECT);
    }
    let packed = package_files(dir, &converted)
        .and_then(|files| KjkmArchive::pack_entries(&files, compression.into()));
    let mut bytes = match packed {
        Ok(b) => b,
        Err(err) => return diag_error(format, "KJK-M002", err.to_string(), &pack_hint(&err)),
    };
    let mut signed_pubkey: Option<String> = None;
    if let Some(kp) = key_path {
        let sk = match read_key_file(kp) {
            Ok(k) => k,
            Err(err) => {
                return diag_error(
                    format,
                    "KJK-P002",
                    err,
                    "Generate a keypair with `kjk mod keygen --out <key.toml>`.",
                );
            }
        };
        bytes = match sign_kjkm(&bytes, &sk) {
            Ok(b) => b,
            Err(err) => {
                return diag_error(
                    format,
                    "KJK-P002",
                    err,
                    "Verify archive integrity before signing.",
                );
            }
        };
        signed_pubkey = Some(hex_encode(sk.verifying_key().as_bytes()));
    }
    let parsed = match KjkmArchive::from_bytes(Arc::from(bytes.as_slice())) {
        Ok(a) => Arc::new(a),
        Err(err) => {
            let hint = match err {
                KjkmError::LimitExceeded(_) => pack_limits_text(),
                _ => "Packed archive failed self-verification.".to_string(),
            };
            return diag_error(format, "KJK-P001", err.to_string(), &hint);
        }
    };
    if let Err(err) = folder.write(name, &bytes) {
        return diag_error(
            format,
            "KJK-P001",
            format!("writing {}: {err}", target.display()),
            "Check disk space and permissions for the output path.",
        );
    }
    folder.remove_left(name);
    let digest = hex_encode(&parsed.mod_digest());
    let affects_sim = record::classify_mod_sim_impact_in(
        &manifest,
        &ModSource::Archive(Arc::clone(&parsed)),
        None,
        None,
        None,
    )
    .is_sim_affecting();
    let sync = pack_sync_warnings(&manifest, &parsed, bytes.len() as u64, affects_sim);
    let warnings: Vec<String> = outdated.into_iter().chain(sync).collect();
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "ok": true,
            "status": "ok",
            "mod_id": manifest.id,
            "version": manifest.version,
            "output": target.display().to_string(),
            "bytes": bytes.len(),
            "entries": parsed.entries().len(),
            "converted": converted_names(&converted),
            "left_out": converted.sources,
            "mod_digest": digest,
            "signed_by": signed_pubkey,
            "redistributable": manifest.redistributable,
            "limits": {
                "compressed_bytes": vfs::kjkm::MAX_ARCHIVE_BYTES,
                "uncompressed_bytes": vfs::kjkm::MAX_TOTAL_UNCOMPRESSED,
                "entry_bytes": vfs::kjkm::MAX_ENTRY_UNCOMPRESSED,
                "entries": vfs::kjkm::MAX_ENTRIES,
                "path_bytes": vfs::kjkm::MAX_PATH_BYTES,
                "sync_limit_bytes": net::mod_sync::MAX_SYNC_ARCHIVE_BYTES,
            },
            "warnings": warnings,
        })
        .to_string(),
        OutputFormat::Text => format!(
            "Packed {} v{} ({}, {}) into {}.{}\nmod_digest = {digest}{}{}",
            manifest.id,
            manifest.version,
            count(parsed.entries().len(), "file"),
            size(bytes.len() as u64),
            target.display(),
            left_out_text(&converted),
            signed_pubkey
                .as_deref()
                .map_or_else(String::new, |pk| format!("\nsigned_by  = {pk}")),
            warnings
                .iter()
                .map(|warning| format!("\nwarning: {warning}"))
                .collect::<String>()
        ),
    };
    (ExitCode::SUCCESS, out)
}

/// The errors that `kjk mod check` finds in the mod folder `dir`, or `None`
/// when a game loads the mod. The check runs no code of the mod.
fn mistake_in(dir: &Path, discovery: &Discovery) -> Option<String> {
    let among = Among {
        paths: None,
        may_build: &crate::cli_mod_wasm::never,
        // `check_redistributable_mod_archives` looked for them.
        rooms: false,
    };
    let (code, report) = exec_check_among(dir, OutputFormat::Json, false, discovery, &among);
    let report: Value = serde_json::from_str(&report).unwrap_or(Value::Null);
    let wrong = || {
        report["message"]
            .as_str()
            .unwrap_or("The check of the mod failed.")
    };
    (code != ExitCode::SUCCESS).then(|| wrong().to_string())
}

/// The game files that kjk makes from the models and pictures of the mod
/// folder `dir`, or the error code, the message and the hint for the first
/// step that failed.
fn convert_all(
    dir: &Path,
    game: vfs::Game,
) -> Result<Converted, (&'static str, String, &'static str)> {
    let converted = mod_assets::convert_folder(dir, game, &kjk_game::installs::mod_store())
        .map_err(|error| {
            let message = format!("reading {}: {error}", dir.display());
            (
                "KJK-M002",
                message,
                "Check that the mod folder can be read.",
            )
        })?;
    if converted.failures.is_empty() {
        return Ok(converted);
    }
    let failures: Vec<String> = converted.failures.iter().map(ToString::to_string).collect();
    Err(("KJK-M004", failures.join("\n"), CORRECT))
}

/// The files for the package of the mod folder `dir`. The files that kjk
/// `converted` take the place of the models and pictures that they were made
/// from, so a packed mod loads without converting anything.
fn package_files(dir: &Path, converted: &Converted) -> Result<Vec<(String, Vec<u8>)>, KjkmError> {
    let mut files = KjkmArchive::dir_files(dir)?;
    files.retain(|(rel, _)| {
        let consumed = |source: &String| source.eq_ignore_ascii_case(rel);
        !converted.sources.iter().any(consumed)
    });
    for (rel, path) in &converted.files {
        files.push((rel.clone(), fs::read(path)?));
    }
    Ok(files)
}

/// The paths in the mod of the files that kjk made.
fn converted_names(converted: &Converted) -> Vec<&str> {
    converted
        .files
        .iter()
        .map(|(rel, _)| rel.as_str())
        .collect()
}

/// The line that says which files of the mod are not in its package.
fn left_out_text(converted: &Converted) -> String {
    if converted.sources.is_empty() {
        return String::new();
    }
    format!(
        "\nThe package has {} instead of {}.",
        converted_names(converted).join(", "),
        converted.sources.join(", ")
    )
}

/// `kjk mod build`: converts the models and pictures of the mod folder `dir`
/// ahead of time, and builds its WASM modules. A mod without any of them
/// needs no build step, and the answer says so.
pub fn exec_build(dir: &Path, format: OutputFormat) -> (ExitCode, String) {
    if let Err(err) = record::limits::check_files(dir) {
        return diag_error(format, "KJK-M002", err, CORRECT);
    }
    let manifest = match record::ModManifest::from_file(&dir.join("mod.toml")) {
        Ok(manifest) => manifest,
        Err(err) => {
            let hint = "Fix mod.toml schema errors (`kjk mod check <dir>`) before building.";
            return diag_error(format, "KJK-M001", err, hint);
        }
    };
    let converted = match convert_all(dir, manifest.game) {
        Ok(converted) => converted,
        Err((code, err, hint)) => return diag_error(format, code, err, hint),
    };
    let has_modules = manifest.wasm.is_some() || manifest.view_wasm.is_some();
    let modules = match has_modules.then(|| crate::cli_mod_wasm::build(dir)) {
        None => None,
        Some(Ok(report)) => Some(report),
        Some(Err(err)) => {
            let hint = "Correct the Rust crate in the mod's wasm/ or view_wasm/ folder.";
            return diag_error(format, "KJK-W001", err, hint);
        }
    };
    let names = converted_names(&converted);
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "ok": true,
            "status": "ok",
            "mod_id": manifest.id,
            "converted": names,
            "made_now": converted.made,
            "modules": modules.iter().flat_map(|report| report.lines()).collect::<Vec<_>>(),
        })
        .to_string(),
        OutputFormat::Text => {
            let models = (!names.is_empty()).then(|| {
                format!(
                    "Converted {} to {}. kjk keeps these files outside the mod's folder and uses them when it loads the mod.",
                    converted.sources.join(", "),
                    names.join(", ")
                )
            });
            let lines: Vec<String> = models.into_iter().chain(modules).collect();
            if lines.is_empty() {
                format!(
                    "{} has no models, pictures or WASM modules to build. kjk uses its files as they are.",
                    manifest.id
                )
            } else {
                lines.join("\n")
            }
        }
    };
    (ExitCode::SUCCESS, out)
}

/// Checks that a redistributable KOTOR mod does not contain copied stock room
/// files (models, walkmeshes or lightmap textures), delegating to the shared
/// checker in `map_build::copied` (plan section 5.10, decision D26). `kjk mod
/// check` finds the same mistakes.
fn check_redistributable_mod_archives(
    manifest: &record::ModManifest,
    dir: &Path,
    discovery: &Discovery,
) -> Result<(), (&'static str, String, &'static str)> {
    crate::mod_sharing::copied_rooms(manifest, dir, discovery).map_err(|err| match err {
        CopiedRoomError::MissingInstall { .. } => (
            "KJK-M003",
            err.to_string(),
            "Install the game (or set its directory environment variable) so `kjk mod pack` can verify `modules/*.mod`, or set `redistributable = false` in mod.toml.",
        ),
        CopiedRoomError::Copied(_) => (
            "KJK-M003",
            err.to_string(),
            "Store new maps as recipes in `maps/<module>.toml` instead of copying stock room files, or set `redistributable = false` in mod.toml.",
        ),
        CopiedRoomError::InvalidArchive { .. } => (
            "KJK-M002",
            err.to_string(),
            "Fix or rebuild the broken `modules/*.mod` archive.",
        ),
        CopiedRoomError::Io(_) => (
            "KJK-M002",
            err.to_string(),
            "Ensure the mod folder and stock game install are readable.",
        ),
    })
}

/// The limits of a packed mod. `kjk mod pack --help` shows them, and so does
/// the error about a mod that goes beyond one of them.
pub fn pack_limits_text() -> String {
    format!(
        "A packed mod can have at most {}. \
         Its files can have at most {} together before kjk packs them, and one file can have at most {}. \
         The mod can have at most {MAX_ENTRIES} files, and the path of a file can have at most {MAX_PATH_BYTES} bytes. \
         In co-op, kjk sends a mod of at most {} to the other players, and only when the mod is redistributable.",
        size(MAX_ARCHIVE_BYTES as u64),
        size(MAX_TOTAL_UNCOMPRESSED),
        size(MAX_ENTRY_UNCOMPRESSED as u64),
        size(net::mod_sync::MAX_SYNC_ARCHIVE_BYTES),
    )
}

/// The hint for a mod whose files do not fit into a package.
fn pack_hint(error: &KjkmError) -> String {
    match error {
        KjkmError::LimitExceeded(_) => pack_limits_text(),
        _ => "Ensure all entry paths are lowercase ASCII without Windows reserved names or symlinks escaping the mod folder.".to_string(),
    }
}

/// Advisory co-op sync warnings for a packed redistributable mod:
/// 1. Each entry denied by the co-op sync filename filter (`.rim`, `.erf`,
///    `.mod`, `dialog.tlk`, etc.).
/// 2. When a sim-affecting redistributable archive exceeds the 64 MiB co-op
///    sync limit, suggesting moving `bakes/` into a separate client-only mod.
pub fn pack_sync_warnings(
    manifest: &record::ModManifest,
    archive: &KjkmArchive,
    archive_bytes: u64,
    affects_sim: bool,
) -> Vec<String> {
    if !manifest.redistributable {
        return Vec::new();
    }
    let mut warnings: Vec<String> = archive
        .entries()
        .iter()
        .map(|entry| entry.path.as_str())
        .filter(|path| net::mod_sync::is_denied_sync_filename(path))
        .map(|path| {
            format!(
                "{path} is not sent to players who join a game. The mod is marked \
                 redistributable, but co-op mod sync refuses commercial game archive, save, and executable files."
            )
        })
        .collect();

    if affects_sim && archive_bytes > net::mod_sync::MAX_SYNC_ARCHIVE_BYTES {
        const MIB_F64: f64 = (1024 * 1024) as f64;
        // Round up to 0.1 MiB so an archive slightly above 64 MiB never prints "64.0 MiB".
        let archive_mib = ((archive_bytes as f64 / MIB_F64) * 10.0).ceil() / 10.0;
        let bake_bytes: u64 = archive
            .entries()
            .iter()
            .filter(|entry| entry.path.starts_with("bakes/"))
            .map(|entry| u64::from(entry.compressed_len))
            .fold(0u64, u64::saturating_add);
        if bake_bytes > 0 {
            let bake_mib = bake_bytes as f64 / MIB_F64;
            warnings.push(format!(
                "This packed mod is {archive_mib:.1} MiB (including {bake_mib:.1} MiB of lightmap bakes), \
                 which is larger than the 64 MiB co-op sync limit, so hosts cannot send it to joining players. \
                 Move the bakes into a separate client-only mod so co-op players can sync the main mod."
            ));
        } else {
            warnings.push(format!(
                "This packed mod is {archive_mib:.1} MiB, which is larger than the 64 MiB co-op sync limit, \
                 so hosts cannot send it to joining players. Move any lighting bakes or large visual assets into \
                 a separate client-only mod so co-op players can sync the main mod."
            ));
        }
    }

    warnings
}

/// Signs an existing `.kjkmod` archive with an Ed25519 secret key (`kjk mod sign`).
pub fn exec_sign(
    archive_path: &Path,
    key_path: &Path,
    out_path: Option<&Path>,
    format: OutputFormat,
) -> (ExitCode, String) {
    let raw = match fs::read(archive_path) {
        Ok(b) => b,
        Err(err) => {
            return diag_error(
                format,
                "KJK-P001",
                format!("reading {}: {err}", archive_path.display()),
                "Provide a valid `.kjkmod` archive created by `kjk mod pack`.",
            );
        }
    };
    let sk = match read_key_file(key_path) {
        Ok(k) => k,
        Err(err) => {
            return diag_error(
                format,
                "KJK-P002",
                err,
                "Generate a keypair with `kjk mod keygen --out <key.toml>`.",
            );
        }
    };
    let signed = match sign_kjkm(&raw, &sk) {
        Ok(b) => b,
        Err(err) => {
            return diag_error(
                format,
                "KJK-P002",
                err,
                "Ensure the input file is a valid KJKM v1 archive.",
            );
        }
    };
    let target = out_path.unwrap_or(archive_path);
    if let Err(err) = fs::write(target, &signed) {
        return diag_error(
            format,
            "KJK-P001",
            format!("writing {}: {err}", target.display()),
            "Ensure the destination path is writable.",
        );
    }
    let parsed = KjkmArchive::from_bytes(Arc::from(signed.as_slice())).expect("just signed");
    let pubkey = hex_encode(sk.verifying_key().as_bytes());
    let digest = hex_encode(&parsed.mod_digest());
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "ok": true,
            "status": "ok",
            "output": target.display().to_string(),
            "mod_digest": digest,
            "public_key": pubkey,
        })
        .to_string(),
        OutputFormat::Text => format!(
            "Signed {} (mod_digest={digest}, public_key={pubkey})",
            target.display()
        ),
    };
    (ExitCode::SUCCESS, out)
}

/// Verifies a `.kjkmod` archive's container integrity, manifest, and Ed25519
/// signature against the trust ring and TOFU key store (`kjk mod verify`).
pub fn exec_verify(
    archive_path: &Path,
    trust_ring_path: Option<&Path>,
    trusted_keys_path: Option<&Path>,
    trust_tofu: bool,
    format: OutputFormat,
) -> (ExitCode, String) {
    let archive = match KjkmArchive::open(archive_path) {
        Ok(a) => Arc::new(a),
        Err(err) => {
            return diag_error(
                format,
                "KJK-P001",
                err.to_string(),
                "Re-pack the mod with `kjk mod pack` or re-download the archive.",
            );
        }
    };
    let source = ModSource::Archive(Arc::clone(&archive));
    let manifest = match source.manifest() {
        Ok(m) => m,
        Err(err) => {
            return diag_error(
                format,
                "KJK-M001",
                err,
                "Archive contains an invalid mod.toml manifest.",
            );
        }
    };
    // Verify every entry decompresses and matches its BLAKE3 digest.
    for entry in archive.entries() {
        if let Err(err) = archive.read_entry(&entry.path) {
            return diag_error(
                format,
                "KJK-P001",
                err.to_string(),
                "Archive payload is corrupted; re-pack or re-download.",
            );
        }
    }
    let foreign: Vec<&str> = archive
        .entries()
        .iter()
        .map(|entry| entry.path.as_str())
        .filter(|path| vfs::not_part_of_mod(path))
        .collect();
    if !foreign.is_empty() {
        return diag_error(
            format,
            "KJK-P001",
            format!(
                "the archive has {} file(s) that are not part of a mod, such as {}",
                foreign.len(),
                foreign[0]
            ),
            &format!(
                "Re-pack the mod with `kjk mod pack`, which leaves out {}.",
                vfs::LEFT_OUT_OF_MODS
            ),
        );
    }
    if let Err(err) = record::check_level_files(&manifest, &source) {
        return diag_error(
            format,
            "KJK-M001",
            err,
            "Archive contains invalid level files or missing capabilities.",
        );
    }
    let ring = match trust_ring_path {
        Some(p) => match TrustRing::from_file(p) {
            Ok(r) => r,
            Err(err) => {
                return diag_error(
                    format,
                    "KJK-P003",
                    err,
                    "Check trust_ring.toml syntax and hex pubkeys.",
                );
            }
        },
        None => TrustRing::default(),
    };
    let mut tofu = match trusted_keys_path {
        Some(p) => match TofuStore::from_file(p) {
            Ok(t) => t,
            Err(err) => {
                return diag_error(
                    format,
                    "KJK-P003",
                    err,
                    "Check trusted_keys.toml syntax and hex pubkeys.",
                );
            }
        },
        None => TofuStore::default(),
    };
    let verdict = verify_kjkm(&archive, &manifest.id, &ring, &tofu);
    if verdict.is_hard_error() {
        return diag_error(
            format,
            "KJK-P003",
            verdict.to_string(),
            "Do NOT load this archive; signature is invalid, revoked, or conflicts with the pinned TOFU key.",
        );
    }
    if trust_tofu
        && let record::trust::TrustVerdict::UntrustedNewKey { pubkey } = verdict
        && let Some(tofu_path) = trusted_keys_path
        && let Err(err) = tofu
            .pin(&manifest.id, pubkey)
            .and_then(|()| tofu.save_to_file(tofu_path))
    {
        return diag_error(
            format,
            "KJK-P003",
            err,
            "Ensure trusted_keys.toml is writable.",
        );
    }
    let digest = hex_encode(&archive.mod_digest());
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "ok": true,
            "status": "ok",
            "mod_id": manifest.id,
            "version": manifest.version,
            "entries": archive.entries().len(),
            "mod_digest": digest,
            "trust": verdict.badge(),
            "trust_detail": verdict.to_string(),
        })
        .to_string(),
        OutputFormat::Text => format!(
            "Verified {} v{} ({} entries)\nmod_digest = {digest}\ntrust      = {} ({})",
            manifest.id,
            manifest.version,
            archive.entries().len(),
            verdict.badge(),
            verdict
        ),
    };
    (ExitCode::SUCCESS, out)
}

/// The mod at `path`, mounted as the only one of a profile, and the rule book with its rules.
fn mounted(
    path: &Path,
    source: &ModSource,
    id: &str,
) -> Result<(Arc<session::mod_hooks::ProfileMods>, Arc<rules::RuleBook>), String> {
    let mut book = rules::RuleBook::defaults();
    kjk_game::profile::apply_rule_files(source, path, Some(id), &mut book)?;
    let mods = session::mod_hooks::opened(&[path.to_path_buf()], &book)?;
    Ok((Arc::new(mods), Arc::new(book)))
}

/// The entry of the report for a moment that was played twice. `is_replay` says that the second
/// time began in the middle of the first one. An error is the entry of a test that failed.
fn played(
    check: &str,
    is_replay: bool,
    compared: Result<session::mod_trials::Compared, String>,
) -> Result<Value, Value> {
    let failed = |message: String, hint: &str| {
        json!({
            "code": "KJK-W001",
            "check": check,
            "message": message,
            "hint": hint,
        })
    };
    let compared = compared.map_err(|why| {
        let message = format!("the mod could not be played, so it was not tested: {why}");
        failed(
            message,
            "Run `kjk mod check <path>`. This test plays the mod alone, so it cannot test a mod that needs other mods.",
        )
    })?;
    if let Some(tick) = compared.differs_at {
        let message = match is_replay {
            true => format!(
                "the game went back {} ticks and played them again, and after tick {tick} the state was not the same as the first time",
                compared.ticks
            ),
            false => format!(
                "two games with the same inputs were not equal any more after tick {tick} of {}",
                compared.ticks
            ),
        };
        return Err(failed(
            message,
            "Keep everything that the mod remembers in its values, tables and components. A variable outside of the functions is not a part of the game's state.",
        ));
    }
    if compared.has_failed() {
        let why = (compared.last_fault.as_deref()).unwrap_or("the game has no reason for it");
        let message = format!(
            "{} of {} calls of the mod's functions failed: {why}",
            compared.faults, compared.calls
        );
        return Err(failed(
            message,
            "The game undoes what a failed call did, so two failed calls are always equal. The events of this test have no facts, so a function for events has to check that a fact is there before it uses it.",
        ));
    }
    let mut done = json!({
        "check": check,
        "ok": true,
        "status": "ok",
        "calls": compared.calls,
        "failed_calls": compared.faults,
        "last_fault": compared.last_fault,
    });
    let own = match is_replay {
        true => json!({ "rewind_ticks": compared.ticks }),
        false => json!({
            "ticks": compared.ticks,
            "hash": compared.hash.to_string(),
            "authority_hash": compared.authority_hash.to_string(),
            "campaign_hash": compared.campaign_hash.to_string(),
        }),
    };
    if let (Some(done), Value::Object(own)) = (done.as_object_mut(), own) {
        done.extend(own);
    }
    Ok(done)
}

/// Automated mod verification harness (`kjk mod test`).
pub fn exec_test(
    path: &Path,
    verify_stateless: bool,
    verify_determinism: bool,
    verify_rollback: bool,
    verify_view: bool,
    format: OutputFormat,
) -> (ExitCode, String) {
    let source = match ModSource::open(path) {
        Ok(s) => s,
        Err(err) => {
            return diag_error(
                format,
                "KJK-M001",
                err,
                "Pass a mod folder or `.kjkmod` archive path.",
            );
        }
    };
    let manifest = match source.manifest() {
        Ok(m) => m,
        Err(err) => {
            return diag_error(
                format,
                "KJK-M001",
                err,
                "Run `kjk mod check <path>` to fix manifest issues.",
            );
        }
    };

    let run_all = !verify_stateless && !verify_determinism && !verify_rollback && !verify_view;
    let mut checks: Vec<Value> = Vec::new();
    let mut failures: Vec<Value> = Vec::new();

    if (run_all || verify_stateless)
        && let Some(wasm) = &manifest.wasm
    {
        match source
            .read_file(&wasm.module, record::MOST_WASM_BYTES)
            .and_then(|bytes| {
                session::mod_hooks::checked_module(
                    &manifest.id,
                    &bytes,
                    wasm,
                    &manifest.requires_interfaces,
                )
            })
        {
            Ok(exports) => checks.push(json!({
                "check": "wasm_stateless_sandbox",
                "ok": true,
            "status": "ok",
                "exports": exports,
            })),
            Err(err) => failures.push(json!({
                "code": "KJK-W001",
                "check": "wasm_stateless_sandbox",
                "message": err,
                "hint": "Rebuild the guest with `kjk mod build` and ensure no forbidden imports/globals/floats are used.",
            })),
        }
    }

    if (run_all || verify_view)
        && let Some(view) = &manifest.view_wasm
    {
        match source
            .read_file(&view.module, record::MOST_WASM_BYTES)
            .and_then(|bytes| {
                session::mod_hooks::checked_view_module(
                    &manifest.id,
                    &bytes,
                    &manifest.requires_interfaces,
                )
            })
        {
            Ok(()) => checks.push(json!({
                "check": "view_wasm_sandbox",
                "ok": true,
            "status": "ok",
            })),
            Err(err) => failures.push(json!({
                "code": "KJK-W002",
                "check": "view_wasm_sandbox",
                "message": err,
                "hint": "Verify `[view_wasm]` exports `kjk_view_frame` and passes `wasm_host::validate_view`.",
            })),
        }
    }

    let wanted = [
        ("determinism", run_all || verify_determinism),
        ("rollback_rewind", run_all || verify_rollback),
    ];
    if wanted.iter().any(|(_, is_wanted)| *is_wanted) {
        let mounted = mounted(path, &source, &manifest.id);
        for (check, _) in wanted.into_iter().filter(|(_, is_wanted)| *is_wanted) {
            let is_replay = check == "rollback_rewind";
            let compared = mounted.as_ref().map_err(String::clone);
            let compared = compared.and_then(|(mods, rules)| match is_replay {
                true => session::mod_trials::played_again(mods, rules),
                false => session::mod_trials::played_twice(mods, rules),
            });
            match played(check, is_replay, compared) {
                Ok(done) => checks.push(done),
                Err(failed) => failures.push(failed),
            }
        }
    }

    let ok = failures.is_empty();
    let out = match format {
        OutputFormat::Json => crate::mod_reports::checked(json!({
            "schema_version": 1,
            "status": if ok { "ok" } else { "error" },
            "mod_id": manifest.id,
            "error": (!ok).then(|| {
                let all = checks.len() + failures.len();
                format!("{} of {all} tests of the mod failed.", failures.len())
            }),
            "hint": (!ok).then_some("read `diagnostics`, which has the reason for each test"),
            "checks": checks,
            "diagnostics": failures,
        }))
        .to_string(),
        OutputFormat::Text => {
            if ok {
                let is_faulty = |check: &&Value| check["failed_calls"].as_u64() > Some(0);
                let faulty = checks.iter().find(is_faulty).map(|check| {
                    format!(
                        "\n{} of {} calls for events failed. The events of this test have no facts. The last reason: {}",
                        check["failed_calls"], check["calls"], check["last_fault"]
                    )
                });
                format!(
                    "PASS {} ({} checks passed){}",
                    manifest.id,
                    checks.len(),
                    faulty.unwrap_or_else(String::new)
                )
            } else {
                format!(
                    "FAIL {} ({} passed, {} failed): {}",
                    manifest.id,
                    checks.len(),
                    failures.len(),
                    serde_json::to_string_pretty(&failures).unwrap_or_else(|_| "[]".to_string())
                )
            }
        }
    };
    (
        if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        },
        out,
    )
}
