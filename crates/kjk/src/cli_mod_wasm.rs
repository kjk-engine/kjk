//! The WASM part of `kjk mod` (`docs/WASM.md`): `kjk mod build`, which
//! builds a mod's module from the Rust source in its `wasm/` folder, and the
//! module's check in `kjk mod check`.

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use record::{ModManifest, WasmSection};

/// The Rust target a mod's module is built for.
pub const TARGET: &str = "wasm32-unknown-unknown";

/// The folder of a mod's module's Rust source, in the mod's folder.
pub const SOURCE: &str = "wasm";

/// Whether Rust and its target `TARGET` are installed for builds in
/// `folder`, or why not.
pub fn target_ready(folder: &Path) -> Result<(), String> {
    let sysroot = Command::new("rustc")
        .current_dir(folder)
        .args(["--print", "sysroot"])
        .output()
        .map_err(|error| {
            format!("rustc could not be run ({error}). Install Rust from https://rustup.rs")
        })?;
    if !sysroot.status.success() {
        return Err(format!(
            "rustc could not be run in {}: {}",
            folder.display(),
            String::from_utf8_lossy(&sysroot.stderr).trim()
        ));
    }
    let sysroot = PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim());
    if !sysroot.join("lib/rustlib").join(TARGET).is_dir() {
        return Err(format!(
            "the Rust target {TARGET} is not installed. Install it with `rustup target add {TARGET}`"
        ));
    }
    Ok(())
}

/// Builds the crate in `source` for `TARGET` in release, with its own
/// `.cargo/config.toml`, into `target_dir`, and returns the built module's
/// path. It says plainly when cargo cannot be run or the target is not
/// installed.
pub fn cargo_build(source: &Path, target_dir: &Path) -> Result<PathBuf, String> {
    target_ready(source)?;
    let mut cargo = Command::new("cargo");
    cargo
        .current_dir(source)
        .args(["build", "--release", "--target", TARGET])
        .args(["--message-format", "json-render-diagnostics"])
        .arg("--target-dir")
        .arg(target_dir)
        // A mod's link options are in its `.cargo/config.toml`. Flags of an
        // outer build would replace them.
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .env_remove("CARGO_TARGET_DIR");
    if source.join("Cargo.lock").is_file() {
        cargo.arg("--locked");
    }
    let built = cargo.output().map_err(|error| {
        format!("cargo could not be run ({error}). Install Rust from https://rustup.rs")
    })?;
    if !built.status.success() {
        return Err(format!(
            "cargo build in {} failed:\n{}",
            source.display(),
            String::from_utf8_lossy(&built.stderr)
        ));
    }
    // The last module cargo reports is the mod's own crate's.
    String::from_utf8_lossy(&built.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .flat_map(|message| {
            let files = message["filenames"]
                .as_array()
                .cloned()
                .unwrap_or_else(Vec::new);
            files
                .into_iter()
                .filter_map(|file| file.as_str().map(PathBuf::from))
                .collect::<Vec<_>>()
        })
        .rfind(|file| file.extension().is_some_and(|ext| ext == "wasm"))
        .ok_or_else(|| format!("cargo build in {} made no .wasm file", source.display()))
}

/// The folder cargo builds the mod `id` from `source` in: outside the mod's
/// folder, so that the build's files are not part of the mod, and keyed by
/// the canonical source path so two folders with the same mod ID never share
/// cargo fingerprints.
pub fn target_dir(id: &str, source: &Path) -> PathBuf {
    let real = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    let key = blake3::hash(real.to_string_lossy().as_bytes()).to_hex();
    std::env::temp_dir()
        .join("kjk-mod-build")
        .join(format!("{id}-{}", &key[..16]))
}

/// The bytes of the module cargo built at `built`, refused when the file is
/// larger than `record::MOST_WASM_BYTES`.
fn built_bytes(built: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(built)
        .map_err(|error| format!("{}: {error}", built.display()))?
        .len();
    if size > record::MOST_WASM_BYTES {
        return Err(format!(
            "the built module {} is {size} bytes long, and a mod's module may be at most {} bytes",
            built.display(),
            record::MOST_WASM_BYTES
        ));
    }
    std::fs::read(built).map_err(|error| format!("{}: {error}", built.display()))
}

/// Creates a unique temporary file in `folder` beside `file_name` without
/// following any existing symbolic link.
fn create_temp_sibling(
    folder: &Path,
    file_name: &OsStr,
) -> std::io::Result<(PathBuf, std::fs::File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let base = file_name.to_string_lossy();
    for _ in 0..64 {
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(".{base}.{pid}.{seq}.tmp"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not create a temporary file in the target folder",
    ))
}

/// Writes `bytes` to the relative path `module_rel` inside the mod folder
/// `dir`.
///
/// Every existing folder on the path is checked with `symlink_metadata` before
/// any missing folders are created. A symbolic link on any folder component or
/// a folder that resolves outside `dir` is rejected before anything is created
/// on disk. The file itself is written to a sibling temporary file and renamed
/// into place so an existing symbolic link at the module path is replaced
/// instead of followed.
pub fn write_module(
    dir: &Path,
    id: &str,
    module_rel: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let mut parts = Vec::new();
    for component in Path::new(module_rel).components() {
        match component {
            Component::Normal(part) => parts.push(part),
            _ => {
                return Err(format!(
                    "The mod {id} names an invalid module path {module_rel:?}."
                ));
            }
        }
    }
    let Some((file_name, dir_parts)) = parts.split_last() else {
        return Err(format!("The mod {id} names an empty module path."));
    };
    let mut module = dir.to_path_buf();
    for part in &parts {
        module.push(part);
    }
    let written = |error: std::io::Error| {
        format!(
            "The mod {id} could not write {} ({error}).",
            module.display()
        )
    };
    let root_real = dir.canonicalize().map_err(written)?;
    let mut cursor = dir.to_path_buf();
    for part in dir_parts {
        cursor.push(part);
        match std::fs::symlink_metadata(&cursor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(format!(
                        "The mod {id} cannot write {} because {} is a symbolic link.",
                        module.display(),
                        cursor.display()
                    ));
                }
                if !meta.is_dir() {
                    return Err(format!(
                        "The mod {id} cannot write {} because {} is not a folder.",
                        module.display(),
                        cursor.display()
                    ));
                }
                let real = cursor.canonicalize().map_err(written)?;
                if !real.starts_with(&root_real) {
                    return Err(format!(
                        "The mod {id} cannot write {} because {} leads outside the mod folder.",
                        module.display(),
                        cursor.display()
                    ));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => return Err(written(error)),
        }
    }
    let folder = module.parent().unwrap_or(dir);
    if !dir_parts.is_empty() {
        std::fs::create_dir_all(folder).map_err(written)?;
        let folder_real = folder.canonicalize().map_err(written)?;
        if !folder_real.starts_with(&root_real) {
            return Err(format!(
                "The mod {id} cannot write {} because {} leads outside the mod folder.",
                module.display(),
                folder.display()
            ));
        }
    }
    let (temp_path, mut temp_file) = create_temp_sibling(folder, file_name).map_err(written)?;
    let write_result = temp_file.write_all(bytes).and_then(|()| temp_file.flush());
    drop(temp_file);
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temp_path);
        return Err(written(error));
    }
    if let Err(error) = std::fs::rename(&temp_path, &module) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(written(error));
    }
    Ok(module)
}

/// Default folder containing a hybrid mod's client-side `[view_wasm]` Rust crate.
const VIEW_SOURCE: &str = "view_wasm";

/// Resolves the Rust crate directory for a mod's `[view_wasm]` section: prefers
/// `view_wasm/` whenever present, falling back to `wasm/` only when the mod has
/// no `[wasm]` section.
fn view_source_dir(dir: &Path, has_sim: bool) -> Option<PathBuf> {
    let dedicated = dir.join(VIEW_SOURCE);
    if dedicated.join("Cargo.toml").is_file() {
        return Some(dedicated);
    }
    if !has_sim {
        let shared = dir.join(SOURCE);
        if shared.join("Cargo.toml").is_file() {
            return Some(shared);
        }
    }
    None
}

/// `kjk mod build <dir>`: builds the module(s) of the mod in `dir` from its
/// `wasm/` and/or `view_wasm/` folders, checks them, and writes them to the
/// files `[wasm].module` and/or `[view_wasm].module` name. A module that fails
/// the check is not written. Returns what it did.
pub fn build(dir: &Path) -> Result<String, String> {
    let manifest = ModManifest::from_file(&dir.join("mod.toml"))?;
    if manifest.wasm.is_none() && manifest.view_wasm.is_none() {
        return Err(format!(
            "{}: mod.toml has neither a `[wasm]` nor a `[view_wasm]` section",
            manifest.id
        ));
    }
    let mut reports = Vec::new();
    if let Some(section) = manifest.wasm.clone() {
        let source = dir.join(SOURCE);
        if !source.join("Cargo.toml").is_file() {
            return Err(format!(
                "{}: there is no Rust crate in {}",
                manifest.id,
                source.display()
            ));
        }
        let built = cargo_build(&source, &target_dir(&manifest.id, &source))?;
        let bytes = built_bytes(&built)?;
        let hooks = kjk_game::mod_hooks::checked_module(
            &manifest.id,
            &bytes,
            &section,
            &manifest.requires_interfaces,
        )?;
        let module = write_module(dir, &manifest.id, &section.module, &bytes)?;
        reports.push(format!(
            "built {} ({} bytes, BLAKE3 {}), which exports {}",
            module.display(),
            bytes.len(),
            blake3::hash(&bytes).to_hex(),
            hooks.join(", ")
        ));
    }
    if let Some(section) = manifest.view_wasm.clone() {
        let Some(source) = view_source_dir(dir, manifest.wasm.is_some()) else {
            let expected = if manifest.wasm.is_some() {
                dir.join(VIEW_SOURCE)
            } else {
                dir.join(SOURCE)
            };
            return Err(format!(
                "{}: there is no view WASM Rust crate in {}",
                manifest.id,
                expected.display()
            ));
        };
        let built = cargo_build(&source, &target_dir(&manifest.id, &source))?;
        let bytes = built_bytes(&built)?;
        kjk_game::mod_hooks::checked_view_module(
            &manifest.id,
            &bytes,
            &manifest.requires_interfaces,
        )?;
        let module = write_module(dir, &manifest.id, &section.module, &bytes)?;
        reports.push(format!(
            "built view module {} ({} bytes, BLAKE3 {})",
            module.display(),
            bytes.len(),
            blake3::hash(&bytes).to_hex(),
        ));
    }
    Ok(reports.join("\n"))
}

/// The bytes of the module of the mod `manifest` in `dir`, for `kjk mod
/// check`: the file `[wasm].module` names, or, when that file is not there
/// and the mod has a `wasm/` crate, the module built from it outside the
/// mod's folder. The second value says which.
pub fn module_bytes(
    manifest: &ModManifest,
    dir: &Path,
    section: &WasmSection,
) -> Result<(Vec<u8>, &'static str), String> {
    let module = dir.join(&section.module);
    if module.is_file() || dir.is_file() {
        let bytes = record::read_wasm_module(&manifest.id, dir, section)?;
        return Ok((bytes, "the module file"));
    }
    let source = dir.join(SOURCE);
    if !source.join("Cargo.toml").is_file() {
        return Err(format!(
            "{}: the WASM module {} is not there, and the mod has no `{SOURCE}/` crate to build it from",
            manifest.id,
            module.display()
        ));
    }
    let built = cargo_build(&source, &target_dir(&manifest.id, &source)).map_err(|why| {
        format!(
            "{}: the module is not built, and building it failed: {why}",
            manifest.id
        )
    })?;
    let bytes = built_bytes(&built)?;
    Ok((
        bytes,
        "the module built from `wasm/`, because the module file is not built",
    ))
}

/// The check of a mod's `[wasm]` section in `kjk mod check`: each rule key
/// of `[wasm].rules` is a number that the mod's rule files set in `book`
/// (`mods.<id>.<key>`), the module is valid (`wasm_host::validate`), and it
/// exports every hook function that `[wasm.hooks]` lists. Returns the hook
/// functions and which module was checked. The rows of `[wasm].rows` need
/// the game's tables, so `kjk mod check` checks them with the install
/// (`WasmSection::rows_checked`).
pub fn checked(
    manifest: &ModManifest,
    dir: &Path,
    book: &rules::RuleBook,
) -> Result<Option<(Vec<String>, &'static str)>, String> {
    let Some(section) = &manifest.wasm else {
        return Ok(None);
    };
    let id = &manifest.id;
    section.rules_checked(id, book)?;
    if !kjk_game::mod_hooks::WASM_MODS {
        return Err(kjk_game::mod_hooks::unsupported(id));
    }
    let (bytes, which) = module_bytes(manifest, dir, section)?;
    let hooks = kjk_game::mod_hooks::checked_module(
        &manifest.id,
        &bytes,
        section,
        &manifest.requires_interfaces,
    )?;
    Ok(Some((hooks, which)))
}

/// The check of the `[wasm]` sections of `mods`, each a manifest and its
/// folder (`checked`), with the rule numbers of `book`. Returns the hook
/// functions of all of them, each as the mod's ID and the function's name.
pub fn mods_checked(
    mods: &[(&ModManifest, &Path)],
    book: &rules::RuleBook,
) -> Result<Vec<String>, String> {
    let mut hooks = Vec::new();
    for (manifest, dir) in mods {
        if let Some((exported, _)) = checked(manifest, dir, book)? {
            hooks.extend(
                exported
                    .iter()
                    .map(|hook| format!("{}:{hook}", manifest.id)),
            );
        }
    }
    Ok(hooks)
}

/// The check of the `[scripts]` sections of `mods`. Each script compiles, and it has at least
/// one of the functions that the game calls, else `warnings` says so. Returns those functions,
/// each as the mod's ID and the function's name.
pub fn scripts_checked(
    mods: &[(&ModManifest, &Path)],
    warnings: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    let mut called = Vec::new();
    for (manifest, dir) in mods {
        let Some(script) = session::mod_scripts::ScriptMod::of(manifest, dir, 0)? else {
            continue;
        };
        let functions = session::mod_scripts::checked_script(&script)?;
        if functions.is_empty() {
            warnings.push(format!(
                "{}: the script {} has no function that the game calls",
                manifest.id, script.section.entry
            ));
        }
        called.extend(
            functions
                .iter()
                .map(|name| format!("{}:{name}", manifest.id)),
        );
    }
    Ok(called)
}

/// The check of what `mods` do with a campaign. The tables of a mod should stay below half of
/// what a mod may have. The systems run for a moment in an empty area, and `warnings` says what
/// goes wrong there. `is_whole` says that nothing that the mods need is missing. Otherwise the
/// systems are not run.
pub fn campaigns_checked(
    mods: &[(&ModManifest, &Path)],
    book: &rules::RuleBook,
    is_whole: bool,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let most = mod_abi::campaign::MOST_TABLE_BYTES_OF_MOD;
    for (manifest, _) in mods {
        let bytes = manifest.campaign.table_bytes();
        if bytes > most / 2 {
            warnings.push(format!(
                "{}: the tables can have {bytes} bytes when all rows are used, and a mod may have {most}. Stay below half of it",
                manifest.id
            ));
        }
    }
    let has_system = mods.iter().any(|(of, _)| of.campaign.system.is_some());
    if !has_system || !is_whole {
        return Ok(());
    }
    let roots: Vec<PathBuf> = mods.iter().map(|(_, dir)| dir.to_path_buf()).collect();
    let mounted = session::mod_hooks::opened(&roots, book)?;
    warnings.extend(session::mod_campaign::tried(mounted)?);
    Ok(())
}

/// Validates `[view_wasm]` sections across `mods`, checking each module's
/// bytes against the view WASM sandbox (`wasm_host::validate_view` + ABI v1
/// initialization) and checking `[view_wasm].notices` subscriptions.
pub fn view_mods_checked(
    mods: &[(&ModManifest, &Path)],
    profile_check: bool,
    warnings: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    let mut modules = Vec::new();
    for &(manifest, dir) in mods {
        let Some(section) = &manifest.view_wasm else {
            continue;
        };
        if !kjk_game::mod_hooks::WASM_MODS {
            return Err(kjk_game::mod_hooks::unsupported(&manifest.id));
        }
        for target_id in &section.notices {
            if target_id == &manifest.id && manifest.wasm.is_none() && manifest.sim.is_none() {
                warnings.push(format!(
                    "{}: `[view_wasm].notices` subscribes to `{target_id}`, which has no `[wasm]` section",
                    manifest.id
                ));
            } else if profile_check {
                match mods.iter().find(|(other, _)| &other.id == target_id) {
                    None => warnings.push(format!(
                        "{}: `[view_wasm].notices` subscribes to `{target_id}`, which is not in this profile",
                        manifest.id
                    )),
                    Some((other, _)) if other.wasm.is_none() && other.sim.is_none() => {
                        warnings.push(format!(
                            "{}: `[view_wasm].notices` subscribes to `{target_id}`, which has no `[wasm]` section",
                            manifest.id
                        ))
                    }
                    Some(_) => {}
                }
            }
        }
        let module = dir.join(&section.module);
        let bytes = if module.is_file() || dir.is_file() {
            record::read_view_wasm_module(&manifest.id, dir, section)?
        } else {
            let Some(source) = view_source_dir(dir, manifest.wasm.is_some()) else {
                let hint = if manifest.wasm.is_some() {
                    VIEW_SOURCE
                } else {
                    SOURCE
                };
                return Err(format!(
                    "{}: the view WASM module {} is not there, and the mod has no `{hint}/` crate to build it from",
                    manifest.id,
                    module.display()
                ));
            };
            let built =
                cargo_build(&source, &target_dir(&manifest.id, &source)).map_err(|why| {
                    format!(
                        "{}: the view module is not built, and building it failed: {why}",
                        manifest.id
                    )
                })?;
            built_bytes(&built)?
        };
        kjk_game::mod_hooks::checked_view_module(
            &manifest.id,
            &bytes,
            &manifest.requires_interfaces,
        )?;
        modules.push(format!("{}:{}", manifest.id, section.module));
    }
    Ok(modules)
}

/// The `[wasm]` sections of `mods` that list rows, each with its mod's ID.
pub fn with_rows(mods: &[record::SolvedMod]) -> Vec<(&str, &WasmSection)> {
    mods.iter()
        .filter_map(|solved| Some((solved.manifest.id.as_str(), solved.manifest.wasm.as_ref()?)))
        .filter(|(_, section)| !section.rows.is_empty())
        .collect()
}
