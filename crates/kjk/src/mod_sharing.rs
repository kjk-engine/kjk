//! The parts of `kjk mod check` for a mod that other people get: file names in
//! `README.md` that are wrong, names that a package cannot have, rooms of the
//! game in a mod that others may share, and what is missing before a public
//! release.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use map_build::copied::{CopiedRoomError, check_dir_copied_stock_rooms};
use mod_manager::mod_folder::{FOLDERS, document};
use record::ModManifest;
use serde_json::{Value, json};
use vfs::Discovery;
use vfs::check_time::CheckTime;
use vfs::kjkm::{self, KjkmArchive};

/// The code of a file name in `README.md` that is not a file of the mod.
const README_CODE: &str = "KJK-M005";

/// What a person can do about it.
const README_HINT: &str = "Write README.md again, so that it names the files that the mod has now.";

/// The most bytes of a document of a mod that kjk reads.
const MOST_DOCUMENT_BYTES: u64 = 1024 * 1024;

/// What a check found out about a mod for other people.
#[derive(Debug, Default)]
pub struct Sharing {
    /// Mistakes in a mod that must not be shared as it is.
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// The file and the line of each warning that has them.
    pub diagnostics: Vec<Value>,
    /// What the maker can do before a public release. A mod without it is a
    /// good mod too, so this is no warning.
    pub notes: Vec<String>,
    /// What the check left out.
    pub skipped: Option<String>,
}

/// Checks the mod `manifest` in `dir` for other people. `rooms` says whether
/// kjk also looks for copied rooms of the game.
pub fn checked(manifest: &ModManifest, dir: &Path, discovery: &Discovery, rooms: bool) -> Sharing {
    let mut found = Sharing::default();
    let files: BTreeMap<String, PathBuf> = (KjkmArchive::dir_paths(dir).into_iter())
        .flatten()
        .collect();
    let text = |name: &str| {
        let path = &files[&document(&files.keys().cloned().collect(), name)?];
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some((read_text(path)?, name))
    };
    if let Some((readme, name)) = text("README.md") {
        for (line, path) in named_files(&readme) {
            if files.contains_key(&path.to_lowercase()) {
                continue;
            }
            let file = format!("{}/{name}", manifest.id);
            let message = format!("the mod has no file {path}, and the README names it");
            found
                .warnings
                .push(format!("{file}:{line}: {README_CODE}: {message}"));
            found.diagnostics.push(json!({
                "code": README_CODE,
                "severity": "warning",
                "file": name,
                "line": line,
                "message": message,
                "hint": README_HINT,
            }));
        }
    }
    let wrong = files
        .keys()
        .filter_map(|name| kjkm::validate_kjkm_path(name).err());
    found.warnings.extend(
        wrong.map(|why| format!("{}: a package cannot have this file. {why}", manifest.id)),
    );
    // The report of a check that ended early says nothing about rooms.
    if rooms && CheckTime::now().left_out().is_empty() {
        match copied_rooms(manifest, dir, discovery) {
            Ok(()) => {}
            Err(error @ CopiedRoomError::MissingInstall { .. }) => {
                found.skipped = Some(error.to_string());
            }
            Err(error) => found.errors.push(error.to_string()),
        }
    }
    found.notes = notes(manifest, &files, text("CHANGELOG.md").map(|(text, _)| text));
    found
}

/// Looks for rooms of the game in the mod `manifest` in `dir`, when others may
/// share the mod.
pub fn copied_rooms(
    manifest: &ModManifest,
    dir: &Path,
    discovery: &Discovery,
) -> Result<(), CopiedRoomError> {
    let ModManifest {
        id,
        game,
        redistributable,
        ..
    } = manifest;
    check_dir_copied_stock_rooms(id, *game, *redistributable, dir, discovery)
}

/// The start of the text file `path`.
fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(MOST_DOCUMENT_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The files of the mod that the text `readme` names between backticks, each
/// with its line. A name counts when it starts with a folder that a mod can
/// have ([`FOLDERS`]) and its last part has an ending. A name with a place to
/// fill in, such as `<name>` or `*`, does not count, and a block of code does
/// not either.
fn named_files(readme: &str) -> Vec<(usize, String)> {
    let mut in_code = false;
    let mut found = Vec::new();
    for (line, number) in readme.lines().zip(1..) {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        }
        if in_code {
            continue;
        }
        let quoted = line.split('`').skip(1).step_by(2);
        found.extend(
            quoted
                .filter(|text| is_file(text))
                .map(|text| (number, text.into())),
        );
    }
    found
}

/// Whether `text` is the path of a file in a folder that a mod can have.
fn is_file(text: &str) -> bool {
    let Some((folder, _)) = text.split_once('/') else {
        return false;
    };
    let last = text.rsplit('/').next().unwrap_or("");
    let has_ending = last
        .rsplit_once('.')
        .is_some_and(|(_, ending)| !ending.is_empty());
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    let known = |(name, _): &(&str, &str)| name.eq_ignore_ascii_case(folder);
    has_ending && text.chars().all(plain) && FOLDERS.iter().any(known)
}

/// What the maker of the mod can do before a public release.
fn notes(
    manifest: &ModManifest,
    files: &BTreeMap<String, PathBuf>,
    changelog: Option<String>,
) -> Vec<String> {
    let version = &manifest.version;
    let mut notes = Vec::new();
    if manifest.authors.iter().all(|name| name.trim().is_empty()) {
        notes.push(
            "`authors` in mod.toml is empty. Write the name there that other players see."
                .to_string(),
        );
    }
    if manifest.redistributable && manifest.license.is_none() {
        notes.push(
            "`redistributable = true` in mod.toml says that others may share the mod, but mod.toml has no `license`. Choose a licence, write its short name there, and put its text into a file with the name LICENSE."
                .to_string(),
        );
    }
    match changelog {
        None => notes.push(
            "The mod has no CHANGELOG.md, so nobody sees what a new version changes. `kjk mod init` adds the file."
                .to_string(),
        ),
        Some(text) if !has_part(&text, version) => notes.push(format!(
            "CHANGELOG.md has no part about the version {version}, which mod.toml names. Add a heading with this version and a line for each change."
        )),
        Some(_) => {}
    }
    notes.extend(too_large(files));
    notes
}

/// Whether the changelog `text` has a heading with the version `version`, such
/// as `## 1.2.0`, `## v1.2.0` or `## [1.2.0] - 2026-01-31`.
fn has_part(text: &str, version: &str) -> bool {
    let between = |c: char| c.is_whitespace() || "[](),:".contains(c);
    let headings = text.lines().filter(|line| line.starts_with('#'));
    headings
        .flat_map(|line| line.split(between))
        .any(|word| word == version || word.strip_prefix('v') == Some(version))
}

/// Why the mod with `files` does not fit into one package, when it is too
/// large. A folder has no such limit.
fn too_large(files: &BTreeMap<String, PathBuf>) -> Option<String> {
    const MIB: u64 = 1024 * 1024;
    let size = |path: &PathBuf| path.metadata().map_or(0, |data| data.len());
    let sizes = || files.iter().map(|(name, path)| (name, size(path)));
    let most = kjkm::MAX_ENTRY_UNCOMPRESSED as u64;
    let all: u64 = sizes().map(|(_, bytes)| bytes).sum();
    let why = if let Some((name, _)) = sizes().find(|(_, bytes)| *bytes > most) {
        format!("{name} is larger than {} MiB", most / MIB)
    } else if files.len() > kjkm::MAX_ENTRIES {
        format!("it has more than {} files", kjkm::MAX_ENTRIES)
    } else if all > kjkm::MAX_TOTAL_UNCOMPRESSED {
        format!(
            "its files have more than {} MiB together",
            kjkm::MAX_TOTAL_UNCOMPRESSED / MIB
        )
    } else {
        return None;
    };
    Some(format!(
        "The mod does not fit into one `.kjkmod` package, because {why}. Share it as a folder or as a .zip file."
    ))
}
