//! `kjk save inspect` and `kjk save migrate` agent-friendly save tooling (PR 4.4).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use record::trust::hex_encode;
use serde_json::json;

use crate::cli_mod::OutputFormat;

#[derive(clap::Subcommand)]
pub enum SaveCommand {
    /// Inspect a `.kjkv` save file (versions, hashes, recorded mods, components, KV).
    Inspect {
        /// Path to a `save.kjkv` file or a save folder containing `save.kjkv`.
        path: PathBuf,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    /// Decode and re-encode a `.kjkv` save file to the current build's format.
    Migrate {
        /// Path to the source `save.kjkv` file or save folder.
        path: PathBuf,
        /// Destination `.kjkv` file path (never overwrites in place unless explicitly equal).
        #[arg(long)]
        out: PathBuf,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
}

fn resolve_save_file(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join("save.kjkv")
    } else {
        path.to_path_buf()
    }
}

pub(crate) fn run(cmd: SaveCommand) -> ExitCode {
    let (code, is_json, output) = match cmd {
        SaveCommand::Inspect { path, format, json } => {
            let effective = if json { OutputFormat::Json } else { format };
            let (code, text) = exec_inspect(&path, effective);
            (code, effective == OutputFormat::Json, text)
        }
        SaveCommand::Migrate {
            path,
            out,
            format,
            json,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let (code, text) = exec_migrate(&path, &out, effective);
            (code, effective == OutputFormat::Json, text)
        }
    };
    if is_json || code == ExitCode::SUCCESS {
        outln!("{output}");
    } else {
        eprintln!("{output}");
    }
    code
}

pub fn exec_inspect(path: &Path, format: OutputFormat) -> (ExitCode, String) {
    let file = resolve_save_file(path);
    let bytes = match fs::read(&file) {
        Ok(b) => b,
        Err(err) => {
            let msg = format!("reading {}: {err}", file.display());
            let out = match format {
                OutputFormat::Json => json!({
                    "schema_version": 1,
                    "status": "error",
                    "diagnostics": [{
                        "code": "KJK-S001",
                        "severity": "error",
                        "message": msg,
                        "hint": "Pass a valid `save.kjkv` file or save slot folder.",
                    }]
                })
                .to_string(),
                OutputFormat::Text => format!("error[KJK-S001]: {msg}"),
            };
            return (ExitCode::from(2), out);
        }
    };
    let (save, versions) = match sim::Save::decode_versioned(&bytes) {
        Ok(v) => v,
        Err(err) => {
            let msg = format!("decoding {}: {err}", file.display());
            let out = match format {
                OutputFormat::Json => json!({
                    "schema_version": 1,
                    "status": "error",
                    "diagnostics": [{
                        "code": "KJK-S001",
                        "severity": "error",
                        "message": msg,
                        "hint": "Verify the save file is not corrupted and its format version is supported.",
                    }]
                })
                .to_string(),
                OutputFormat::Text => format!("error[KJK-S001]: {msg}"),
            };
            return (ExitCode::from(2), out);
        }
    };
    let mods_json: Vec<_> = save
        .mods
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "version": m.version,
                "schema_version": m.schema_version,
                "digest": hex_encode(&m.digest),
            })
        })
        .collect();
    let tables = &save.snapshot.mod_data.tables;
    let tables: Vec<_> = (0..)
        .map_while(|nth| tables.table(nth))
        .map(|table| (table.mod_id(), table.name(), table.len(), table.bytes()))
        .collect();
    let tables_json: Vec<_> = (tables.iter())
        .map(|(of, name, rows, bytes)| json!({ "mod": of, "name": name, "rows": rows, "bytes": bytes }))
        .collect();
    let tables_text: String = (tables.iter())
        .map(|(of, name, rows, bytes)| format!("\n  table {of}:{name} rows={rows} bytes={bytes}"))
        .collect();
    let hash = save.snapshot.hash().to_string();
    let auth_hash = save.snapshot.authority_hash().to_string();
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "status": "ok",
            "path": file.display().to_string(),
            "save_version": versions.save,
            "snapshot_version": versions.snapshot,
            "pack_version": versions.pack,
            "hz": save.hz,
            "level": save.level.name,
            "tick": save.snapshot.tick,
            "time_ms": save.snapshot.time_ms,
            "entities": save.snapshot.entities.len(),
            "stashed_modules": save.snapshot.stash.len(),
            "hash": hash,
            "authority_hash": auth_hash,
            "mods": mods_json,
            "mod_components": save.snapshot.mod_components.len(),
            "authority_components": save.snapshot.authority_components.len(),
            "mod_kv": save.snapshot.mod_kv.len(),
            "authority_kv": save.snapshot.authority_kv.len(),
            "deferred_mod_events": save.snapshot.deferred_mod_events.len(),
            "mod_tables": tables_json,
        })
        .to_string(),
        OutputFormat::Text => format!(
            "Save {}\n  formats: save={} snapshot={} pack={}\n  level={} tick={} time_ms={} entities={} stashed={}\n  hash={hash}\n  authority_hash={auth_hash}\n  mods={} mod_components={} authority_components={} mod_kv={} authority_kv={} deferred_events={}{tables_text}",
            file.display(),
            versions.save,
            versions.snapshot,
            versions.pack,
            save.level.name,
            save.snapshot.tick,
            save.snapshot.time_ms,
            save.snapshot.entities.len(),
            save.snapshot.stash.len(),
            save.mods.len(),
            save.snapshot.mod_components.len(),
            save.snapshot.authority_components.len(),
            save.snapshot.mod_kv.len(),
            save.snapshot.authority_kv.len(),
            save.snapshot.deferred_mod_events.len(),
        ),
    };
    (ExitCode::SUCCESS, out)
}

pub fn exec_migrate(path: &Path, out_path: &Path, format: OutputFormat) -> (ExitCode, String) {
    let file = resolve_save_file(path);
    let bytes = match fs::read(&file) {
        Ok(b) => b,
        Err(err) => {
            let msg = format!("reading {}: {err}", file.display());
            return (ExitCode::from(2), msg);
        }
    };
    let (save, versions) = match sim::Save::decode_versioned(&bytes) {
        Ok(v) => v,
        Err(err) => {
            let msg = format!("decoding {}: {err}", file.display());
            return (ExitCode::from(2), msg);
        }
    };
    let encoded = save.encode();
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = fs::create_dir_all(parent)
    {
        return (
            ExitCode::from(2),
            format!("creating {}: {err}", parent.display()),
        );
    }
    if let Err(err) = fs::write(out_path, &encoded) {
        return (
            ExitCode::from(2),
            format!("writing {}: {err}", out_path.display()),
        );
    }
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "status": "ok",
            "from_save_version": versions.save,
            "to_save_version": sim::SAVE_FORMAT,
            "from_snapshot_version": versions.snapshot,
            "to_snapshot_version": sim::SNAPSHOT_FORMAT,
            "output": out_path.display().to_string(),
            "bytes": encoded.len(),
        })
        .to_string(),
        OutputFormat::Text => format!(
            "Migrated {} (save v{} -> v{}, snapshot v{} -> v{}) -> {} ({} bytes)",
            file.display(),
            versions.save,
            sim::SAVE_FORMAT,
            versions.snapshot,
            sim::SNAPSHOT_FORMAT,
            out_path.display(),
            encoded.len(),
        ),
    };
    (ExitCode::SUCCESS, out)
}
