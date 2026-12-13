//! Where a save's files come from: a folder on the disk, or a `.zip` read
//! in memory. A `.zip` is never extracted to the disk.

use std::io::{Cursor, Read};
use std::path::Path;

use crate::save::{
    MAX_FILE, MAX_ZIP, MAX_ZIP_ENTRIES, Part, Problem, SCREEN_FILE, SaveError, VanillaSave,
    assemble, is_zip, save_file,
};

/// Reads the save at `path`: a save folder, or a `.zip` that contains one.
/// Fails only when the folder cannot be listed or the `.zip` cannot be
/// read. A part of the save that does not read is a `SaveError` in its
/// field of the result.
pub fn read_path(path: &Path) -> Result<VanillaSave, SaveError> {
    if path.is_dir() {
        return read_folder(path);
    }
    let shown = path.display().to_string();
    if !is_zip(path) {
        return Err(SaveError::new(
            shown,
            Problem::Io("not a save folder or a .zip".into()),
        ));
    }
    let bytes = read_limited(path, &shown, MAX_ZIP)?;
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(String::new);
    read_zip(&bytes, &name)
}

/// Reads the save folder `folder`. Fails only when the folder cannot be
/// listed.
pub fn read_folder(folder: &Path) -> Result<VanillaSave, SaveError> {
    let shown = folder.display().to_string();
    let listing = std::fs::read_dir(folder)
        .map_err(|error| SaveError::new(shown.clone(), Problem::Io(error.to_string())))?;
    let mut files = Vec::new();
    for entry in listing {
        let entry =
            entry.map_err(|error| SaveError::new(shown.clone(), Problem::Io(error.to_string())))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(known) = save_file(&name) else {
            continue;
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        files.push((name, read_limited(&path, known, MAX_FILE)));
    }
    let name = folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(String::new);
    Ok(assemble(&name, files))
}

/// The bytes of file `path`, refused past `limit` bytes. `shown` names the
/// file in an error.
fn read_limited(path: &Path, shown: &str, limit: u64) -> Part<Vec<u8>> {
    let io = |error: std::io::Error| SaveError::new(shown, Problem::Io(error.to_string()));
    let file = std::fs::File::open(path).map_err(io)?;
    let size = file.metadata().map_err(io)?.len();
    if size > limit {
        return Err(SaveError::new(shown, Problem::TooLarge { size, limit }));
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(io)?;
    let size = bytes.len() as u64;
    if size > limit {
        return Err(SaveError::new(shown, Problem::TooLarge { size, limit }));
    }
    Ok(bytes)
}

/// Reads the save in the `.zip` `bytes`. The save is the shallowest folder
/// in the zip that contains one of a save's files other than the
/// screenshot. `name` names the save when
/// its files lie at the zip's root. Refused when the zip does not read, has
/// more than `MAX_ZIP_ENTRIES` entries, has a path that leaves the zip
/// with `..`, contains no save, or contains two saves at the shallowest level.
pub fn read_zip(bytes: &[u8], name: &str) -> Result<VanillaSave, SaveError> {
    let refused = |problem: Problem| SaveError::new(format!("{name}.zip"), problem);
    let zip_error = |error: zip::result::ZipError| refused(Problem::Zip(error.to_string()));
    let size = bytes.len() as u64;
    if size > MAX_ZIP {
        return Err(refused(Problem::TooLarge {
            size,
            limit: MAX_ZIP,
        }));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(zip_error)?;
    let count = archive.len() as u64;
    if count > MAX_ZIP_ENTRIES {
        return Err(refused(Problem::TooMany {
            count,
            limit: MAX_ZIP_ENTRIES,
        }));
    }
    // Each entry that is one of a save's files: its index, its folder's
    // parts, its file name, and whether it is the screenshot. A screenshot
    // alone does not make a folder a save, because the screenshot is found
    // by its name without the extension and `screen.png` is a common name.
    let mut found: Vec<(usize, Vec<String>, String, bool)> = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(zip_error)?;
        let path = entry.name().map_err(zip_error)?;
        let mut parts: Vec<String> = path
            .split(['/', '\\'])
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_string)
            .collect();
        if parts.iter().any(|part| part == "..") {
            return Err(refused(Problem::Zip(format!(
                "the path {path:?} leaves the zip"
            ))));
        }
        if entry.is_dir() {
            continue;
        }
        let Some(file) = parts.pop() else {
            continue;
        };
        if let Some(known) = save_file(&file) {
            found.push((index, parts, file, known == SCREEN_FILE));
        }
    }
    let saves = || {
        found
            .iter()
            .filter(|(_, _, _, screen)| !screen)
            .map(|(_, folder, _, _)| folder)
    };
    let Some(depth) = saves().map(Vec::len).min() else {
        return Err(refused(Problem::Zip("it contains no save".into())));
    };
    let mut folders: Vec<&Vec<String>> = saves().filter(|folder| folder.len() == depth).collect();
    folders.sort();
    folders.dedup();
    let [folder] = folders[..] else {
        return Err(refused(Problem::Zip(format!(
            "it contains {} saves",
            folders.len()
        ))));
    };
    let folder = folder.clone();
    let mut total = 0u64;
    let mut files = Vec::new();
    for (index, parts, file, _) in &found {
        if *parts != folder {
            continue;
        }
        let read = read_entry(&mut archive, *index, file, &mut total);
        files.push((file.clone(), read));
    }
    let save_name = folder.last().cloned().unwrap_or_else(|| name.to_string());
    Ok(assemble(&save_name, files))
}

/// The bytes of zip entry `index`, refused past `MAX_FILE` bytes or past
/// `MAX_ZIP` bytes read from the zip in total (`total`).
fn read_entry(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    index: usize,
    file: &str,
    total: &mut u64,
) -> Part<Vec<u8>> {
    let failed = |problem: Problem| SaveError::new(file, problem);
    let entry = archive
        .by_index(index)
        .map_err(|error| failed(Problem::Zip(error.to_string())))?;
    let limit = MAX_FILE.min(MAX_ZIP.saturating_sub(*total));
    let declared = entry.size();
    if declared > limit {
        return Err(failed(Problem::TooLarge {
            size: declared,
            limit,
        }));
    }
    let mut bytes = Vec::new();
    entry
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| failed(Problem::Zip(error.to_string())))?;
    let size = bytes.len() as u64;
    if size > limit {
        return Err(failed(Problem::TooLarge { size, limit }));
    }
    *total += size;
    Ok(bytes)
}
