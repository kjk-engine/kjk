//! The WASM part of `kjk mod` (`docs/WASM.md`): `kjk mod build`, which
//! builds a mod's module from the Rust source in its `wasm/` folder, and the
//! module's check in `kjk mod check`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use mod_manager::fsio::WriteFolder;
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

/// Writes `bytes` to the relative path `module_rel` inside the mod folder
/// `dir`, and returns the file's path. A link in the place of a folder is an
/// error, and a link in the place of the file is replaced
/// ([`WriteFolder::write`]).
pub fn write_module(
    dir: &Path,
    id: &str,
    module_rel: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let module = dir.join(module_rel);
    WriteFolder::at(dir)
        .and_then(|folder| folder.write(module_rel, bytes))
        .map_err(|why| {
            let module = module.display();
            format!("The mod {id} could not write {module} ({why}).")
        })?;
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

/// Whether kjk may build the Rust crate of the mod in a folder while it checks
/// the mod. A build runs code of the mod, because the crate's build script and
/// its macros run on this computer.
pub type MayBuild<'a> = &'a dyn Fn(&Path) -> bool;

/// The [`MayBuild`] of a check that runs no code of a mod.
pub fn never(_: &Path) -> bool {
    false
}

/// The [`MayBuild`] of a check that a person runs on mods of their own.
pub fn always(_: &Path) -> bool {
    true
}

/// A WASM module of a mod: the file that `mod.toml` names, and the Rust crate
/// that kjk builds it from.
struct Module<'a> {
    id: &'a str,
    dir: &'a Path,
    /// `WASM module` or `view WASM module`.
    kind: &'static str,
    /// The file, as `mod.toml` names it.
    named: &'a str,
    /// The folder of the crate in the mod's folder, when it is there.
    source: Option<PathBuf>,
    /// The name of that folder.
    folder: &'static str,
}

/// The WASM modules of the mod `manifest` in `dir`.
fn modules<'a>(manifest: &'a ModManifest, dir: &'a Path) -> Vec<Module<'a>> {
    let sim = manifest.wasm.as_ref().map(|section| {
        let source = dir.join(SOURCE);
        Module {
            id: &manifest.id,
            dir,
            kind: "WASM module",
            named: &section.module,
            source: source.join("Cargo.toml").is_file().then_some(source),
            folder: SOURCE,
        }
    });
    let view = manifest.view_wasm.as_ref().map(|section| Module {
        id: &manifest.id,
        dir,
        kind: "view WASM module",
        named: &section.module,
        source: view_source_dir(dir, manifest.wasm.is_some()),
        folder: match manifest.wasm {
            Some(_) => VIEW_SOURCE,
            None => SOURCE,
        },
    });
    sim.into_iter().chain(view).collect()
}

/// The most files of a crate that kjk looks at to see whether the crate is
/// newer than its module.
const MOST_CRATE_FILES: usize = 4096;

/// How much newer than the module a file of the crate must be. A program that
/// unpacks or copies a whole mod writes the crate and the module at almost the
/// same time.
const NEWER: Duration = Duration::from_secs(2);

impl Module<'_> {
    fn file(&self) -> PathBuf {
        self.dir.join(self.named)
    }

    /// Whether the module is there. The mod can also be a package, which is one file.
    fn is_there(&self) -> bool {
        self.file().is_file() || self.dir.is_file()
    }

    /// Why the module cannot be loaded, when its file is not there.
    fn missing(&self) -> Option<String> {
        let file = self.file();
        if self.is_there() {
            return None;
        }
        Some(match &self.source {
            Some(_) => format!(
                "{id}: the {} {} is not built, so the game cannot load the mod. Build it with `kjk mod build {id}`.",
                self.kind,
                self.named,
                id = self.id
            ),
            None => format!(
                "{}: the {} {} is not there, and the mod has no `{}/` crate to build it from",
                self.id,
                self.kind,
                file.display(),
                self.folder
            ),
        })
    }

    /// Why the module is not the one that its crate makes now, when a file of
    /// the crate is newer than the module.
    fn outdated(&self) -> Option<String> {
        let changed = |path: &Path| {
            std::fs::metadata(path)
                .and_then(|data| data.modified())
                .ok()
        };
        let built = changed(&self.file())?;
        let source = self.source.as_ref()?;
        let newer = crate_files(source)
            .into_iter()
            .find(|file| changed(file).is_some_and(|time| time > built + NEWER))?;
        let newer = newer.strip_prefix(self.dir).unwrap_or(&newer);
        Some(format!(
            "{id}: the {} {} is older than {}, so it does not have the last changes of the code. Build it with `kjk mod build {id}`.",
            self.kind,
            self.named,
            newer.display(),
            id = self.id
        ))
    }

    /// The bytes of the module, which `read` reads from its file, and which
    /// module it is. When the file is not there and `may_build` allows it, the
    /// bytes are those of the module that kjk builds outside the mod's folder.
    /// `None` when the module is not there ([`Self::missing`]).
    fn bytes(
        &self,
        may_build: MayBuild,
        read: impl FnOnce() -> Result<Vec<u8>, String>,
    ) -> Result<Option<(Vec<u8>, &'static str)>, String> {
        if self.is_there() {
            return Ok(Some((read()?, "the module file")));
        }
        let Some(source) = self.source.as_ref().filter(|_| may_build(self.dir)) else {
            return Ok(None);
        };
        let built = cargo_build(source, &target_dir(self.id, source)).map_err(|why| {
            format!(
                "{}: the {} is not built, and building it failed: {why}",
                self.id, self.kind
            )
        })?;
        Ok(Some((
            built_bytes(&built)?,
            "the module built from its crate, because the module file is not built",
        )))
    }
}

/// The files of the crate in `source`, without what cargo builds, without
/// hidden files and without links. A crate with very many files has only the
/// first ones here.
fn crate_files(source: &Path) -> Vec<PathBuf> {
    let mut folders = vec![source.to_path_buf()];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name == "target" || name.to_string_lossy().starts_with('.') {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                Ok(kind) if kind.is_file() => files.push(entry.path()),
                _ => {}
            }
            if files.len() + folders.len() >= MOST_CRATE_FILES {
                return files;
            }
        }
    }
    files
}

/// Why the game cannot load the `mods`, each a manifest and its folder: a
/// line for each module that is not there and that `may_build` does not let a
/// check build.
pub fn missing(mods: &[(&ModManifest, &Path)], may_build: MayBuild) -> Vec<String> {
    (mods.iter())
        .flat_map(|(manifest, dir)| modules(manifest, dir))
        .filter(|module| module.source.is_none() || !may_build(module.dir))
        .filter_map(|module| module.missing())
        .collect()
}

/// What a person must know about the modules of the mod `manifest` in `dir`
/// before the game loads the mod: `Err` when a module is not there, and
/// otherwise a line for each module that is older than its code. kjk builds
/// nothing here.
pub fn ready(manifest: &ModManifest, dir: &Path) -> Result<Vec<String>, String> {
    match missing(&[(manifest, dir)], &never) {
        missing if missing.is_empty() => Ok(outdated(&modules(manifest, dir))),
        missing => Err(missing.join("\n")),
    }
}

/// A line for each module of the mod `manifest` in `dir` whose file is in a
/// folder that is not part of the mod, such as `target/`. The game finds such a
/// module here, but a clone and a package of the mod do not have it.
pub fn left_out(manifest: &ModManifest, dir: &Path) -> Vec<String> {
    let is_left_out = |module: &Module| {
        let named = module.named.replace('\\', "/");
        let mut folders = named.match_indices('/').map(|(end, _)| &named[..=end]);
        vfs::not_part_of_mod(&named)
            || folders.any(|folder| vfs::left_out_of_mod(&dir.join(folder), folder))
    };
    (modules(manifest, dir).iter())
        .filter(|module| is_left_out(module))
        .map(|module| {
            format!(
                "{}: the {} {} is in a folder that is not part of the mod, so a clone of the mod does not have it. Put the file beside mod.toml, and write its new place into mod.toml.",
                module.id, module.kind, module.named
            )
        })
        .collect()
}

fn outdated(modules: &[Module]) -> Vec<String> {
    modules.iter().filter_map(Module::outdated).collect()
}

/// The check of a mod's `[wasm]` section in `kjk mod check`: each rule key
/// of `[wasm].rules` is a number that the mod's rule files set in `book`
/// (`mods.<id>.<key>`), the module is valid (`wasm_host::validate`), and it
/// exports every hook function that `[wasm.hooks]` lists. Returns the hook
/// functions and which module was checked, or `None` when the mod has no
/// module. The rows of `[wasm].rows` need the game's tables, so `kjk mod
/// check` checks them with the install (`WasmSection::rows_checked`).
pub fn checked(
    manifest: &ModManifest,
    dir: &Path,
    book: &rules::RuleBook,
    may_build: MayBuild,
) -> Result<Option<(Vec<String>, &'static str)>, String> {
    let Some(section) = &manifest.wasm else {
        return Ok(None);
    };
    let id = &manifest.id;
    section.rules_checked(id, book)?;
    if !kjk_game::mod_hooks::WASM_MODS {
        return Err(kjk_game::mod_hooks::unsupported(id));
    }
    let modules = modules(manifest, dir);
    let read = || record::read_wasm_module(id, dir, section);
    let Some((bytes, which)) = modules[0].bytes(may_build, read)? else {
        return Ok(None);
    };
    let interfaces = &manifest.requires_interfaces;
    let hooks = kjk_game::mod_hooks::checked_module(id, &bytes, section, interfaces)?;
    Ok(Some((hooks, which)))
}

/// The check of the `[wasm]` sections of `mods`, each a manifest and its
/// folder (`checked`), with the rule numbers of `book`. Returns the hook
/// functions of all of them, each as the mod's ID and the function's name.
/// A warning names each module that is older than its code, and each hook
/// function that is never called.
pub fn mods_checked(
    mods: &[(&ModManifest, &Path)],
    book: &rules::RuleBook,
    may_build: MayBuild,
    warnings: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    let mut hooks = Vec::new();
    for (manifest, dir) in mods {
        let unused = manifest.unused_hooks().into_iter();
        warnings.extend(unused.map(|text| format!("{}: {text}", manifest.id)));
        if let Some((exported, _)) = checked(manifest, dir, book, may_build)? {
            hooks.extend(
                exported
                    .iter()
                    .map(|hook| format!("{}:{hook}", manifest.id)),
            );
        }
        warnings.extend(outdated(&modules(manifest, dir)));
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
/// what a mod may have. The systems run for a moment in an empty area, and so does the code that
/// changes the synced components, hears events, changes prices or works for characters.
/// `warnings` says what goes wrong there, and which functions use more than half of their fuel. `is_whole` says that
/// nothing that the mods need is missing. Otherwise nothing is run. Nothing is run either while a
/// module is not built.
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
    let has_code = (mods.iter()).any(|(of, _)| of.wasm.is_some() || of.scripts.is_some());
    if !has_code || !is_whole || !missing(mods, &never).is_empty() {
        return Ok(());
    }
    let roots: Vec<PathBuf> = mods.iter().map(|(_, dir)| dir.to_path_buf()).collect();
    let mounted = Arc::new(session::mod_hooks::opened(&roots, book)?);
    warnings.extend(session::mod_campaign::tried(&mounted)?);
    warnings.extend(session::mod_campaign::components_tried(&mounted)?);
    warnings.extend(session::mod_trials::calls_tried(&mounted)?);
    Ok(())
}

/// Whether a mod has code on the host. A module and a script can both send notices to a view module.
fn sends_notices(manifest: &ModManifest) -> bool {
    manifest.wasm.is_some() || manifest.sim.is_some() || manifest.scripts.is_some()
}

/// The warning that the mod `target` never sends the notices that the view module of `manifest`
/// waits for.
fn silent(manifest: &ModManifest, target: &str) -> String {
    format!(
        "{}: `[view_wasm].notices` subscribes to `{target}`, which has no `[wasm]`, `[sim]` or `[scripts]` section",
        manifest.id
    )
}

/// Validates `[view_wasm]` sections across `mods`, checking each module's
/// bytes against the view WASM sandbox (`wasm_host::validate_view` + ABI v1
/// initialization) and checking `[view_wasm].notices` subscriptions.
pub fn view_mods_checked(
    mods: &[(&ModManifest, &Path)],
    profile_check: bool,
    may_build: MayBuild,
    warnings: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for &(manifest, dir) in mods {
        let Some(section) = &manifest.view_wasm else {
            continue;
        };
        if !kjk_game::mod_hooks::WASM_MODS {
            return Err(kjk_game::mod_hooks::unsupported(&manifest.id));
        }
        for target_id in &section.notices {
            if target_id == &manifest.id && !sends_notices(manifest) {
                warnings.push(silent(manifest, target_id));
            } else if profile_check {
                match mods.iter().find(|(other, _)| &other.id == target_id) {
                    None => warnings.push(format!(
                        "{}: `[view_wasm].notices` subscribes to `{target_id}`, which is not in this profile",
                        manifest.id
                    )),
                    Some((other, _)) if !sends_notices(other) => {
                        warnings.push(silent(manifest, target_id));
                    }
                    Some(_) => {}
                }
            }
        }
        // The module of `[view_wasm]` is the last one of a mod.
        let modules = modules(manifest, dir);
        let Some(module) = modules.last() else {
            continue;
        };
        let read = || record::read_view_wasm_module(&manifest.id, dir, section);
        if let Some((bytes, _)) = module.bytes(may_build, read)? {
            kjk_game::mod_hooks::checked_view_module(
                &manifest.id,
                &bytes,
                &manifest.requires_interfaces,
            )?;
            // A few frames with 40 characters and 40 ships.
            let frames = session::mod_hooks::bench_view_module(&manifest.id, &bytes, 8);
            match frames {
                Ok(stats) if stats.most_fuel > mod_abi::view::VIEW_FRAME_FUEL / 2 => {
                    warnings.push(format!(
                        "{}: a frame of `{}` with 40 characters used {} of {} units of fuel. A mod should stay below half of every limit",
                        manifest.id,
                        section.module,
                        stats.most_fuel,
                        mod_abi::view::VIEW_FRAME_FUEL
                    ));
                }
                Ok(_) => {}
                Err(why) => warnings.push(format!("{}: {why}", manifest.id)),
            }
            found.push(format!("{}:{}", manifest.id, section.module));
        }
    }
    Ok(found)
}

/// The `[wasm]` sections of `mods` that list rows, each with its mod's ID.
pub fn with_rows(mods: &[record::SolvedMod]) -> Vec<(&str, &WasmSection)> {
    mods.iter()
        .filter_map(|solved| Some((solved.manifest.id.as_str(), solved.manifest.wasm.as_ref()?)))
        .filter(|(_, section)| !section.rows.is_empty())
        .collect()
}
