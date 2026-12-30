//! The files in the folder of a mod.
//!
//! A mod can come from anybody, and a link in it can lead to any file of the
//! computer. Studio reads, writes and deletes the files of a mod only with the
//! functions of this file. Each of them asks [`check`] about the path first.

use std::path::{Component, Path, PathBuf};

/// What Studio does with a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Read,
    /// Write, replace, rename or delete.
    Change,
}

/// An error when Studio must not use `path`, a file or a folder of the mod in
/// `folder`. Studio follows a link in the mod only to read, and only when it
/// leads to a place in the mod. The mod's own folder can be a link.
pub fn check(folder: &Path, path: &Path, to: To) -> Result<(), String> {
    let plain = |rest: &&Path| (rest.components()).all(|part| matches!(part, Component::Normal(_)));
    let Some(rest) = path.strip_prefix(folder).ok().filter(plain) else {
        return Err(format!("{} is not in the mod's folder", path.display()));
    };
    let mut place = folder.to_path_buf();
    for part in rest {
        place.push(part);
        if !place.is_symlink() {
            continue;
        }
        let name = inside(folder, &place);
        if to == To::Change {
            return Err(format!(
                "{name} is a link. kjk Studio never replaces a link and never writes through one"
            ));
        }
        record::limits::link_checked(folder, &place)
            .map_err(|why| format!("kjk Studio does not read {name}, because {why}"))?;
    }
    Ok(())
}

/// The path of `path` inside `folder`, with `/` between folders.
pub(crate) fn inside(folder: &Path, path: &Path) -> String {
    let name = path.strip_prefix(folder).unwrap_or(path);
    name.display().to_string().replace('\\', "/")
}

fn failed(path: &Path) -> impl Fn(std::io::Error) -> String {
    move |error| format!("{}: {error}", path.display())
}

/// The content of the file `path` of the mod in `folder`.
pub fn read(folder: &Path, path: &Path) -> Result<Vec<u8>, String> {
    check(folder, path, To::Read)?;
    std::fs::read(path).map_err(failed(path))
}

/// The content of the text file `path` of the mod in `folder`.
pub fn read_text(folder: &Path, path: &Path) -> Result<String, String> {
    String::from_utf8(read(folder, path)?)
        .map_err(|_| format!("{}: the file is not valid UTF-8", path.display()))
}

/// Everything directly in `dir`, a folder of the mod in `folder`, in the order
/// of the names. It is empty when `dir` does not exist or is a link out of the
/// mod.
pub fn list(folder: &Path, dir: &Path) -> Vec<PathBuf> {
    if check(folder, dir, To::Read).is_err() {
        return Vec::new();
    }
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    found.sort();
    found
}

/// Writes `bytes` into the file `path` of the mod in `folder`, and makes the
/// folders that it is in.
pub fn write(folder: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    check(folder, path, To::Change)?;
    write_atomic(path, bytes)
}

/// Deletes the file `path` of the mod in `folder`.
pub fn remove_file(folder: &Path, path: &Path) -> Result<(), String> {
    check(folder, path, To::Change)?;
    std::fs::remove_file(path).map_err(failed(path))
}

/// Deletes the folder `dir` of the mod in `folder` with everything in it, if
/// it exists. A link in it goes, and what the link leads to stays.
pub fn remove_dir(folder: &Path, dir: &Path) -> Result<(), String> {
    check(folder, dir, To::Change)?;
    match std::fs::remove_dir_all(dir) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(dir)(error)),
        _ => Ok(()),
    }
}

/// Makes the folder `dir` of the mod in `folder`, and the folders that it is
/// in.
pub fn make_dir(folder: &Path, dir: &Path) -> Result<(), String> {
    check(folder, dir, To::Change)?;
    std::fs::create_dir_all(dir).map_err(failed(dir))
}

/// Gives `path`, a file or a folder of the mod in `folder`, the path `new`.
pub fn rename(folder: &Path, path: &Path, new: &Path) -> Result<(), String> {
    check(folder, path, To::Change)?;
    check(folder, new, To::Change)?;
    std::fs::rename(path, new).map_err(failed(new))
}

/// The folder `name` in `place`, with any mix of uppercase and lowercase
/// letters in its name. `place` is the folder of a mod or a folder in it.
pub(crate) fn subfolder(place: &Path, name: &str) -> PathBuf {
    let plain = place.join(name);
    if plain.is_dir() {
        return plain;
    }
    let entries = std::fs::read_dir(place).into_iter().flatten().flatten();
    (entries.map(|entry| entry.path()))
        .find(|found| {
            let found_name = found.file_name().and_then(|name| name.to_str());
            found_name.is_some_and(|found| found.eq_ignore_ascii_case(name)) && found.is_dir()
        })
        .unwrap_or(plain)
}

/// Writes `bytes` to `path` via a sibling `.new` temporary file and atomic
/// rename, creating parent directories if needed. A link is refused, because
/// the rename would put a file in its place. A file of a mod needs [`write`].
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed(parent))?;
    }
    let mut temp_name = path
        .file_name()
        .map_or_else(std::ffi::OsString::new, |name| name.to_os_string());
    temp_name.push(".new");
    let temp = path.with_file_name(temp_name);
    for link in [path, &temp] {
        if link.is_symlink() {
            return Err(format!("{} is a link", link.display()));
        }
    }
    std::fs::write(&temp, bytes).map_err(failed(&temp))?;
    std::fs::rename(&temp, path).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        failed(path)(error)
    })
}
