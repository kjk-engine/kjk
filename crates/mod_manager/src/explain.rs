//! `kjk mod explain`: the facts that kjk can prove about one issue (plan
//! section 8.3).
//!
//! The answer names the issue's mods with their places in the load order,
//! each copy of the issue's file that those mods ship, with its size and
//! BLAKE3 digest, and for a TSLPatcher mod the rows and fields that its
//! install option changes in that file. It never says what a change means
//! or which copy is right, because kjk cannot know what an author meant. The
//! structural 2DA and GFF diffs come in milestone M7.
//!
//! File names, paths and the patcher's `changes.ini` values come from the
//! mods' archives, so they go in `untrusted_metadata`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value, json};
use vfs::profile::{LayerKind, Profile, ProfileLayer};

use crate::bus::{Service, Target};
use crate::issues::{Issue, Severity};
use crate::library;
use crate::{Error, ErrorCode, Result, scan, store, untrusted};

/// How many folder entries `explain` reads in one mod, at most.
const WALK_LIMIT: usize = 50_000;

/// How many copies of a file `explain` lists, at most.
const COPY_LIMIT: usize = 32;

/// What kjk can prove about one issue.
#[derive(Clone, Debug, Serialize)]
pub struct Explanation {
    pub profile: String,
    pub code: &'static str,
    pub severity: Severity,
    pub mods: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<String>,
    /// The issue's mods in the load order, top first.
    pub layers: Vec<LayerFact>,
    /// Plain sentences that kjk writes from the facts.
    pub facts: Vec<String>,
    /// The issue's title and file, each copy of the file, and the patchers'
    /// edits of it.
    pub untrusted_metadata: Value,
}

/// One mod of the issue.
#[derive(Clone, Debug, Serialize)]
pub struct LayerFact {
    pub name: String,
    /// The mod's place in the profile's list, counted from 1 at the top.
    /// Mods lower in the list load later.
    pub position: usize,
    pub enabled: bool,
    pub kind: &'static str,
    /// The library entry that the mod's files come from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<String>,
}

/// The issue of the profile `target` with the code `code` that names every
/// mod of `mods`, and what kjk can prove about it. The issues are the quick
/// ones and those of the last full check (`kjk mod issues`).
pub fn explain(
    service: &Service,
    target: &Target,
    code: &str,
    mods: &[String],
) -> Result<Explanation> {
    let paths = &service.paths;
    let slug = service.resolve(target)?;
    let profile = store::read_profile(paths, &slug)?;
    let (found, _) = scan::check(paths, &slug, &profile);
    let issue = find(&found, code, mods).ok_or_else(|| not_found(&slug, code, mods))?;
    let entries = library::entries(paths).unwrap_or_else(|_| Vec::new());
    let base = paths.profiles();
    let named: Vec<(usize, &ProfileLayer)> = issue
        .mods
        .iter()
        .filter_map(|name| {
            (profile.layers.iter().enumerate()).rfind(|(_, layer)| layer.name == *name)
        })
        .collect();
    let layers: Vec<LayerFact> = named
        .iter()
        .map(|(index, layer)| LayerFact {
            name: layer.name.clone(),
            position: index + 1,
            enabled: layer.enabled,
            kind: layer.kind.as_str(),
            library: layer.path.as_ref().and_then(|path| {
                (entries.iter())
                    .find(|entry| crate::query::points_into(&base, path, &entry.dir(paths)))
                    .map(library::Entry::key)
            }),
        })
        .collect();
    let file = issue.file.as_deref().map(file_name);
    let mut copies = Vec::new();
    let mut edits = Vec::new();
    for (_, layer) in &named {
        let Some(root) = layer.path.as_ref().map(|path| base.join(path)) else {
            continue;
        };
        if let Some(file) = &file
            && root.is_dir()
        {
            copies.extend(copies_in(&layer.name, &root, file));
        }
        if layer.kind == LayerKind::TslPatch {
            edits.push(patch_edits(layer, &root, file.as_deref()));
        }
    }
    copies.truncate(COPY_LIMIT);
    let facts = facts(&profile, issue, &layers, &copies);
    Ok(Explanation {
        profile: slug,
        code: issue.code,
        severity: issue.severity,
        mods: issue.mods.clone(),
        paused: issue.paused.clone(),
        layers,
        facts,
        untrusted_metadata: untrusted::metadata([
            ("title", issue.title.clone().into()),
            ("file", issue.file.clone().into()),
            (
                "copies",
                Value::Array(copies.iter().map(FileCopy::json).collect()),
            ),
            ("patch_edits", Value::Array(edits)),
        ]),
    })
}

/// The first issue of `found` with the code `code` that names every mod of
/// `mods`.
fn find<'a>(found: &'a [Issue], code: &str, mods: &[String]) -> Option<&'a Issue> {
    found.iter().find(|issue| {
        issue.code.eq_ignore_ascii_case(code) && mods.iter().all(|name| issue.mods.contains(name))
    })
}

fn not_found(slug: &str, code: &str, mods: &[String]) -> Error {
    let named = match mods {
        [] => String::new(),
        mods => format!(" for {}", mods.join(" and ")),
    };
    Error::new(
        ErrorCode::IssueNotFound,
        format!(
            "The profile {slug} has no issue {}{named}, so read the issues with kjk mod issues, which also runs the full check.",
            untrusted::clean(code)
        ),
    )
    .hint("kjk mod issues")
}

/// The last part of a file name or path, in lower case.
fn file_name(file: &str) -> String {
    file.rsplit(['/', '\\'])
        .next()
        .unwrap_or(file)
        .to_ascii_lowercase()
}

/// One copy of the issue's file in a mod's folder.
#[derive(Clone, Debug)]
struct FileCopy {
    layer: String,
    /// The path inside the mod's folder, with `/` between the parts.
    path: String,
    bytes: u64,
    blake3: Option<String>,
}

impl FileCopy {
    fn json(&self) -> Value {
        json!({
            "mod": self.layer,
            "path": self.path,
            "bytes": self.bytes,
            "blake3": self.blake3,
        })
    }
}

/// The files named `file` in the folder `root` and its subfolders. Links
/// are not followed, so a mod cannot point kjk at files outside it.
fn copies_in(layer: &str, root: &Path, file: &str) -> Vec<FileCopy> {
    let mut found = Vec::new();
    let mut seen = 0;
    let mut folders: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(dir) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in dir.flatten() {
            seen += 1;
            if seen > WALK_LIMIT || found.len() >= COPY_LIMIT {
                return found;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file()
                && entry.file_name().to_string_lossy().to_ascii_lowercase() == file
            {
                let relative = path.strip_prefix(root).unwrap_or(&path);
                found.push(FileCopy {
                    layer: layer.to_string(),
                    path: relative.to_string_lossy().replace('\\', "/"),
                    bytes: entry.metadata().map_or(0, |meta| meta.len()),
                    blake3: digest(&path),
                });
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// The BLAKE3 digest of the file `path`, as hex.
fn digest(path: &Path) -> Option<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(std::fs::File::open(path).ok()?).ok()?;
    Some(hasher.finalize().to_hex().to_string())
}

/// What the install option of the TSLPatcher mod `layer` changes in `file`,
/// or every file that it changes when `file` is `None`. kjk reads the
/// option's `changes.ini` and runs nothing.
fn patch_edits(layer: &ProfileLayer, root: &Path, file: Option<&str>) -> Value {
    let selector = layer
        .namespace
        .as_deref()
        .map(patcher::NamespaceSelector::ByName);
    let read = patcher::select_namespace(root, selector).and_then(|option| {
        let ini = patcher::IniDoc::from_file(&option.resolved_ini_path)?;
        Ok((option, ini))
    });
    let (option, ini) = match read {
        Ok(read) => read,
        Err(error) => {
            return json!({
                "mod": layer.name,
                "error": error.to_string(),
            });
        }
    };
    let ini_path = option
        .resolved_ini_path
        .strip_prefix(root)
        .unwrap_or(&option.resolved_ini_path)
        .to_string_lossy()
        .replace('\\', "/");
    let wanted = |name: &str| file.is_none_or(|file| file_name(name) == file);
    json!({
        "mod": layer.name,
        "option": option.name,
        "ini": ini_path,
        "installs_whole": installs(&ini).into_iter().filter(|name| wanted(name)).collect::<Vec<_>>(),
        "tables": listed(&ini, "2DAList", &["table"]).into_iter()
            .filter(|(name, _)| wanted(name))
            .map(|(name, section)| table_edits(&ini, &name, section))
            .collect::<Vec<_>>(),
        "gff_files": listed(&ini, "GFFList", &["file", "replace"]).into_iter()
            .filter(|(name, _)| wanted(name))
            .map(|(name, section)| gff_edits(&ini, &name, section))
            .collect::<Vec<_>>(),
        "tlk_lines": file.is_none_or(|file| file == "dialog.tlk")
            .then(|| ini.section("TLKList").map_or(0, |list| {
                list.entries().iter().filter(|(key, _)| !key.starts_with('!')).count()
            })),
    })
}

/// The files that the `[InstallList]` of `ini` installs whole.
fn installs(ini: &patcher::IniDoc) -> Vec<String> {
    let Some(list) = ini.section("InstallList") else {
        return Vec::new();
    };
    let mut names = BTreeSet::new();
    for (folder, _) in list
        .entries()
        .iter()
        .filter(|(key, _)| !key.starts_with('!'))
    {
        let Some(section) = ini.section(folder) else {
            continue;
        };
        for (key, name) in section.entries() {
            let key = key.to_ascii_lowercase();
            if key.starts_with("file") || key.starts_with("replace") {
                let out = (ini.section(name))
                    .and_then(|sub| sub.get("!Filename").or_else(|| sub.get("!SaveName")))
                    .unwrap_or(name);
                names.insert(out.to_string());
            }
        }
    }
    names.into_iter().collect()
}

/// The files that the list section `list` of `ini` names with a key that
/// starts with one of `prefixes`, each with its own section.
fn listed<'a>(
    ini: &'a patcher::IniDoc,
    list: &str,
    prefixes: &[&str],
) -> Vec<(String, Option<&'a patcher::IniSection>)> {
    let Some(list) = ini.section(list) else {
        return Vec::new();
    };
    (list.entries().iter())
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            prefixes.iter().any(|prefix| key.starts_with(prefix))
        })
        .map(|(key, name)| {
            let section = ini.section(name).or_else(|| ini.section(key));
            let out = (section)
                .and_then(|sub| sub.get("!Filename").or_else(|| sub.get("!SaveName")))
                .unwrap_or(name);
            (out.to_string(), section)
        })
        .collect()
}

/// The keys of `section` that pick a 2DA row.
const ROW_KEYS: [&str; 3] = ["RowIndex", "RowLabel", "LabelIndex"];

/// The row edits of one table: for each action its kind, the row it picks
/// and the columns that it sets.
fn table_edits(ini: &patcher::IniDoc, name: &str, section: Option<&patcher::IniSection>) -> Value {
    let actions: Vec<Value> = section
        .map(|section| {
            (section.entries().iter())
                .filter(|(key, _)| !key.starts_with('!'))
                .map(|(key, action)| {
                    let kind = ["ChangeRow", "AddRow", "CopyRow", "AddColumn"]
                        .into_iter()
                        .find(|kind| {
                            key.to_ascii_lowercase()
                                .starts_with(&kind.to_ascii_lowercase())
                        })
                        .unwrap_or("Other");
                    let sub = ini.section(action);
                    let mut row = Map::new();
                    let mut columns = Map::new();
                    for (field, value) in sub.map_or(&[][..], |sub| sub.entries()) {
                        let target = if ROW_KEYS.iter().any(|key| key.eq_ignore_ascii_case(field)) {
                            &mut row
                        } else {
                            &mut columns
                        };
                        target.insert(field.clone(), Value::String(value.clone()));
                    }
                    json!({ "action": kind, "row": row, "columns": columns })
                })
                .collect()
        })
        .unwrap_or_else(Vec::new);
    json!({ "file": name, "actions": actions })
}

/// The field edits of one GFF file: each field path that it sets, and each
/// field that it adds.
fn gff_edits(ini: &patcher::IniDoc, name: &str, section: Option<&patcher::IniSection>) -> Value {
    let mut set = Map::new();
    let mut added = Vec::new();
    for (key, value) in section.map_or(&[][..], |section| section.entries()) {
        if key.starts_with('!') {
            continue;
        }
        if key.to_ascii_lowercase().starts_with("addfield") {
            let fields = ini.section(value).map_or_else(Map::new, |sub| {
                (sub.entries().iter())
                    .map(|(field, value)| (field.clone(), Value::String(value.clone())))
                    .collect()
            });
            added.push(Value::Object(fields));
        } else {
            set.insert(key.clone(), Value::String(value.clone()));
        }
    }
    json!({ "file": name, "sets": set, "adds": added })
}

/// Plain sentences from the facts. They say what loads later and whether
/// the copies differ. They never say which copy is right.
fn facts(
    profile: &Profile,
    issue: &Issue,
    layers: &[LayerFact],
    copies: &[FileCopy],
) -> Vec<String> {
    let mut facts = Vec::new();
    let total = profile.layers.len();
    for layer in layers {
        facts.push(format!(
            "{} is number {} of {total} in the list, and it is {}.",
            layer.name,
            layer.position,
            if layer.enabled { "on" } else { "off" }
        ));
    }
    if let [first, .., last] = layers {
        let (earlier, later) = if first.position < last.position {
            (first, last)
        } else {
            (last, first)
        };
        facts.push(format!(
            "kjk loads {} after {}. When both mods ship the same file, the game uses the copy of {}.",
            later.name, earlier.name, later.name
        ));
    }
    let digests: BTreeSet<&str> = copies
        .iter()
        .filter_map(|copy| copy.blake3.as_deref())
        .collect();
    match (copies.len(), digests.len()) {
        (0, _) if issue.file.is_some() => facts.push(
            "kjk found no copy of the file in the mods' folders. A .kjkmod archive or a patcher's output can have it.".to_string(),
        ),
        (0, _) => {}
        (n, 1) if n > 1 => facts.push(format!("The {n} copies of the file have the same bytes.")),
        (n, d) if n > 1 => facts.push(format!("The {n} copies of the file have {d} different contents.")),
        _ => {}
    }
    facts
}
