//! The WASM part of `kjk mod` (`docs/WASM.md`): `kjk mod build`, which
//! builds a mod's module from the Rust source in its `wasm/` folder, and the
//! module's check in `kjk mod check`.

use std::path::{Path, PathBuf};
use std::process::Command;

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

/// The folder cargo builds the mod `id` in: outside the mod's folder, so
/// that the build's files are not part of the mod.
pub fn target_dir(id: &str) -> PathBuf {
    std::env::temp_dir().join("kjk-mod-build").join(id)
}

/// The manifest of the mod in `dir` and its `[wasm]` section.
fn wasm_manifest(dir: &Path) -> Result<(ModManifest, WasmSection), String> {
    let manifest = ModManifest::from_file(&dir.join("mod.toml"))?;
    let section = manifest
        .wasm
        .clone()
        .ok_or_else(|| format!("{}: mod.toml has no `[wasm]` section", manifest.id))?;
    Ok((manifest, section))
}

/// `kjk mod build <dir>`: builds the module of the mod in `dir` from its
/// `wasm/` folder and copies it to the file `[wasm].module` names. Returns
/// what it did.
pub fn build(dir: &Path) -> Result<String, String> {
    let (manifest, section) = wasm_manifest(dir)?;
    let source = dir.join(SOURCE);
    if !source.join("Cargo.toml").is_file() {
        return Err(format!(
            "{}: there is no Rust crate in {}",
            manifest.id,
            source.display()
        ));
    }
    let built = cargo_build(&source, &target_dir(&manifest.id))?;
    let module = dir.join(&section.module);
    std::fs::copy(&built, &module).map_err(|error| {
        format!(
            "copying {} to {}: {error}",
            built.display(),
            module.display()
        )
    })?;
    let bytes = std::fs::read(&module).map_err(|error| format!("{}: {error}", module.display()))?;
    let hooks = kjk_game::mod_hooks::checked_module(&manifest.id, &bytes, &section)?;
    Ok(format!(
        "built {} ({} bytes, BLAKE3 {}), which exports {}",
        module.display(),
        bytes.len(),
        blake3::hash(&bytes).to_hex(),
        hooks.join(", ")
    ))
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
    if module.is_file() {
        let bytes =
            std::fs::read(&module).map_err(|error| format!("{}: {error}", module.display()))?;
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
    let built = cargo_build(&source, &target_dir(&manifest.id)).map_err(|why| {
        format!(
            "{}: the module is not built, and building it failed: {why}",
            manifest.id
        )
    })?;
    let bytes = std::fs::read(&built).map_err(|error| format!("{}: {error}", built.display()))?;
    Ok((
        bytes,
        "the module built from `wasm/`, because the module file is not built",
    ))
}

/// The check of a mod's `[wasm]` section in `kjk mod check`: the module is
/// valid (`wasm_host::validate`) and exports every hook function that
/// `[wasm.hooks]` lists. Returns the hook functions and which module was
/// checked.
pub fn checked(
    manifest: &ModManifest,
    dir: &Path,
) -> Result<Option<(Vec<String>, &'static str)>, String> {
    let Some(section) = &manifest.wasm else {
        return Ok(None);
    };
    if !kjk_game::mod_hooks::WASM_MODS {
        return Err(kjk_game::mod_hooks::unsupported(&manifest.id));
    }
    let (bytes, which) = module_bytes(manifest, dir, section)?;
    let hooks = kjk_game::mod_hooks::checked_module(&manifest.id, &bytes, section)?;
    Ok(Some((hooks, which)))
}

/// The check of the `[wasm]` sections of `mods`, each a manifest and its
/// folder (`checked`). Returns the hook functions of all of them, each as
/// the mod's ID and the function's name.
pub fn mods_checked(mods: &[(&ModManifest, &Path)]) -> Result<Vec<String>, String> {
    let mut hooks = Vec::new();
    for (manifest, dir) in mods {
        if let Some((exported, _)) = checked(manifest, dir)? {
            hooks.extend(
                exported
                    .iter()
                    .map(|hook| format!("{}:{hook}", manifest.id)),
            );
        }
    }
    Ok(hooks)
}
