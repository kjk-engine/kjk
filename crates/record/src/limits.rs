//! The limits for the text files of a mod.
//!
//! kjk needs far more memory to read a text file than the file has bytes. A
//! script needs about 160 times as much, and a `.toml` file about 60 times. A
//! mod can come from anybody, so a mod with a larger file than these limits is
//! refused before kjk reads it. The largest script of the two games, KOTOR
//! II's `k_inc_force.nss`, has 325 KB, and the largest `.toml` file of kjk's
//! own rules has 114 KB.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use vfs::kjkm::{KjkmArchive, KjkmError};

const MB: u64 = 1_000_000;

/// The kinds of text files that have a limit, each with the most bytes of one
/// file.
pub const TEXT_FILES: [(&str, u64); 3] = [("nss", MB), ("toml", 4 * MB), ("json", 4 * MB)];

/// The most bytes of all the files of [`TEXT_FILES`] in one mod.
pub const MAX_TEXT_BYTES: u64 = 16 * MB;

/// The folder with what kjk Studio keeps about a mod. It is no part of the mod,
/// so [`check_files`] does not look there.
const STUDIO_DIR: &str = ".kjk-studio";

/// Checks the files of the mod at `root`, a folder or a packed mod, before
/// anything reads them. The error names a link to a place outside the folder,
/// a file that a link puts in the mod twice, or a text file that is larger than
/// its limit.
pub fn check_files(root: &Path) -> Result<(), String> {
    let files = sizes(root).map_err(|error| match error {
        KjkmError::InvalidPath { path, reason } => format!("{path}: {reason}"),
        other => format!("{}: {other}", root.display()),
    })?;
    let mut names = BTreeSet::new();
    if let Some((twice, _)) = files.iter().find(|(name, _)| !names.insert(name)) {
        return Err(format!(
            "{twice}: a link in the mod leads to this file, so a package would have it twice. Put a copy of the file in the place of the link"
        ));
    }
    text_files_checked(files.iter().map(|(name, bytes)| (name.as_str(), *bytes)))
}

/// Checks where the links in the `.kjk-studio/` folder of the mod in the folder
/// `root` lead, because kjk Studio uses the files there. The error names a link
/// that [`link_checked`] refuses.
pub fn studio_links_checked(root: &Path) -> Result<(), String> {
    let entries = |dir: &Path| {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        entries.map(|entry| entry.path())
    };
    let mut places: Vec<PathBuf> = entries(root)
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| name.eq_ignore_ascii_case(STUDIO_DIR))
        })
        .collect();
    while let Some(place) = places.pop() {
        if place.is_symlink() {
            link_checked(root, &place).map_err(|why| format!("{}: {why}", place.display()))?;
        } else if place.is_dir() {
            places.extend(entries(&place));
        }
    }
    Ok(())
}

/// Checks where the link `link` in the mod in the folder `root` leads. A link
/// to a place outside the folder and a link that leads nowhere are errors.
pub fn link_checked(root: &Path, link: &Path) -> Result<(), String> {
    let Ok(target) = link.canonicalize() else {
        return Err("it is a link that leads nowhere".to_string());
    };
    match root
        .canonicalize()
        .is_ok_and(|root| target.starts_with(root))
    {
        true => Ok(()),
        false => Err("it is a link to a place outside the mod's folder".to_string()),
    }
}

/// The files of the mod at `root`, each with its path in the mod and its
/// number of bytes.
fn sizes(root: &Path) -> Result<Vec<(String, u64)>, KjkmError> {
    if root.is_dir() {
        let size = |(name, path): (String, PathBuf)| Ok((name, path.metadata()?.len()));
        return KjkmArchive::dir_paths(root)?
            .into_iter()
            .map(size)
            .collect();
    }
    let archive = KjkmArchive::open(root)?;
    let entries = archive.entries().iter();
    Ok(entries
        .map(|entry| (entry.path.clone(), u64::from(entry.uncompressed_len)))
        .collect())
}

/// Checks `files`, each with its path in the mod and its number of bytes,
/// against [`TEXT_FILES`] and [`MAX_TEXT_BYTES`].
pub fn text_files_checked<'a>(
    files: impl IntoIterator<Item = (&'a str, u64)>,
) -> Result<(), String> {
    let mut all = 0;
    for (name, bytes) in files {
        let kind = |(ending, _): &&(&str, u64)| {
            let found = Path::new(name).extension();
            found.is_some_and(|found| found.eq_ignore_ascii_case(ending))
        };
        let Some((ending, most)) = TEXT_FILES.iter().find(kind) else {
            continue;
        };
        if bytes > *most {
            return Err(format!(
                "{name}: the file has {}, and kjk reads a .{ending} file of at most {}. Make the file smaller, or split it into several files",
                in_mb(bytes),
                in_mb(*most)
            ));
        }
        all += bytes;
        if all > MAX_TEXT_BYTES {
            return Err(format!(
                "{name}: with this file, the .nss, .toml and .json files of the mod have {} together, and kjk reads at most {}. Make them smaller, or make two mods",
                in_mb(all),
                in_mb(MAX_TEXT_BYTES)
            ));
        }
    }
    Ok(())
}

/// `bytes` as megabytes with one decimal, rounded up, so that a file that is
/// one byte too large does not seem to have the size of the limit.
fn in_mb(bytes: u64) -> String {
    let tenths = bytes.div_ceil(MB / 10);
    match tenths % 10 {
        0 => format!("{} MB", tenths / 10),
        rest => format!("{}.{rest} MB", tenths / 10),
    }
}
