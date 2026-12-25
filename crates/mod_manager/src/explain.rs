//! `kjk mod explain`: the facts that kjk can prove about one issue (plan
//! section 8.3).
//!
//! The answer names the issue's mods with their places in the load order,
//! each copy of the issue's files that those mods ship, with its size and
//! BLAKE3 digest, and for a TSLPatcher mod the rows and fields that its
//! install option changes in those files. For two mods that set the same
//! fields of records (`M201`), it has both values of each field. A warning can
//! name many files, so the caller can ask about one of them. It never says what
//! a change means or which copy is right, because kjk cannot know what an author
//! meant. The structural 2DA and GFF diffs come in milestone M7.
//!
//! File names, paths and the patcher's `changes.ini` values come from the
//! mods' archives, so they go in `untrusted_metadata`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value, json};
use vfs::profile::{LayerKind, Profile, ProfileLayer};

use crate::bus::{Service, Target};
use crate::issues::{FILES_SHOWN, Issue, Severity};
use crate::library;
use crate::mcp::call_hint;
use crate::{Error, ErrorCode, Result, Words, own, scan, store, untrusted};

/// How many folder entries `explain` reads in one mod, at most.
const WALK_LIMIT: usize = 50_000;

/// How many copies of the issue's files `explain` lists, at most. Each mod
/// of the issue can have the same number of them, so that kjk compares the
/// same files of every mod.
pub const COPY_LIMIT: usize = 64;

/// What kjk can prove about one issue.
#[derive(Clone, Debug, Serialize)]
pub struct Explanation {
    pub profile: String,
    pub code: &'static str,
    pub severity: Severity,
    #[serde(serialize_with = "untrusted::all_shown")]
    pub mods: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<String>,
    /// The issue's mods in the load order, top first.
    pub layers: Vec<LayerFact>,
    /// Plain sentences that kjk writes from the facts.
    #[serde(serialize_with = "untrusted::all_shown")]
    pub facts: Vec<String>,
    /// The issue's title and files, each copy of the files, and the
    /// patchers' edits of them.
    pub untrusted_metadata: Value,
}

/// One mod of the issue.
#[derive(Clone, Debug, Serialize)]
pub struct LayerFact {
    #[serde(serialize_with = "untrusted::shown")]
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
/// ones and those of the last full check (`kjk mod issues`). With `file`,
/// the answer is only about that file of the issue.
pub fn explain(
    service: &Service,
    target: &Target,
    code: &str,
    mods: &[String],
    file: Option<&str>,
) -> Result<Explanation> {
    let paths = &service.paths;
    let slug = service.resolve(target)?;
    let profile = store::read_profile(paths, &slug)?;
    let (found, _) = scan::check(paths, &slug, &profile);
    let issue = find(&found, code, mods).ok_or_else(|| not_found(&slug, code, mods))?;
    let files = asked_files(issue, file)?;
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
    let wanted: BTreeSet<String> = files.iter().map(|file| file_name(file)).collect();
    let room = (COPY_LIMIT / named.len().max(1)).max(1);
    let compared: BTreeSet<String> = files
        .iter()
        .take(room)
        .map(|file| file_name(file))
        .collect();
    let mut copies = Vec::new();
    let mut stopped = false;
    let mut edits = Vec::new();
    for (_, layer) in &named {
        let Some(root) = layer.path.as_ref().map(|path| base.join(path)) else {
            continue;
        };
        if !compared.is_empty() && root.is_dir() {
            let (found, more) = copies_in(&layer.name, &root, &compared, room);
            copies.extend(found);
            stopped |= more;
        }
        if layer.kind == LayerKind::TslPatch {
            edits.push(patch_edits(layer, &root, &wanted));
        }
    }
    let named_files = if file.is_some() { 1 } else { issue.files.len() };
    let facts = facts(
        issue.code,
        &profile,
        &layers,
        &Compared {
            named: named_files,
            files: compared.len(),
            copies: &copies,
            stopped,
        },
    );
    Ok(Explanation {
        profile: slug,
        code: issue.code,
        severity: issue.severity,
        mods: issue.mods.clone(),
        paused: issue.paused.as_deref().map(untrusted::clean),
        layers,
        facts,
        untrusted_metadata: untrusted::metadata([
            ("title", issue.title.clone().into()),
            ("file", files.first().cloned().into()),
            ("files", files.clone().into()),
            (
                "copies",
                Value::Array(copies.iter().map(FileCopy::json).collect()),
            ),
            ("patch_edits", Value::Array(edits)),
            ("fields", crate::patch::fields_of(paths, &profile, issue)),
        ]),
    })
}

/// The first issue of `found` with the code `code` that names every mod of
/// `mods`, by its name or by the name as kjk shows it.
fn find<'a>(found: &'a [Issue], code: &str, mods: &[String]) -> Option<&'a Issue> {
    let names = |issue: &Issue, name: &String| {
        (issue.mods.iter()).any(|each| each == name || untrusted::clean(each) == *name)
    };
    found.iter().find(|issue| {
        issue.code.eq_ignore_ascii_case(code) && mods.iter().all(|name| names(issue, name))
    })
}

/// `before` and the names `mods`, or nothing when there are none.
fn names(mods: &[String], before: &'static str) -> Words {
    (mods.iter().enumerate()).fold(Words::from(""), |words, (nth, name)| {
        words
            .then(if nth == 0 { before } else { " and " })
            .then(own!("{name}"))
    })
}

fn not_found(slug: &str, code: &str, mods: &[String]) -> Error {
    let message = own!("The profile {slug} has no issue {code}")
        .then(names(mods, " for "))
        .then(", but a new full check can find more issues.");
    Error::new(ErrorCode::IssueNotFound, message).hints("kjk mod issues", call_hint("issues", &[]))
}

/// The files of `issue` that the answer covers: `file` alone when the
/// caller asked about it, or else each file of the issue, up to
/// [`issues::FILES_SHOWN`].
fn asked_files(issue: &Issue, file: Option<&str>) -> Result<Vec<String>> {
    let Some(file) = file else {
        return Ok(issue.files.iter().take(FILES_SHOWN).cloned().collect());
    };
    let name = file_name(file);
    (issue.files.iter())
        .find(|each| file_name(each) == name)
        .map(|each| vec![each.clone()])
        .ok_or_else(|| {
            Error::new(
                ErrorCode::IssueNotFound,
                own!("The issue {}", issue.code)
                    .then(names(&issue.mods, " of "))
                    .then(own!(" names no file {file}.")),
            )
            .hints(
                "kjk mod issues --json lists the files of each issue",
                "call the tool issues, which lists the files of each issue",
            )
        })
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

/// The files in the folder `root` and its subfolders whose names, in lower
/// case, are in `wanted`, at most `room` of them, and whether kjk stopped
/// before it read them all. Links are not followed, so a mod cannot point
/// kjk at files outside it.
fn copies_in(
    layer: &str,
    root: &Path,
    wanted: &BTreeSet<String>,
    room: usize,
) -> (Vec<FileCopy>, bool) {
    let mut found: Vec<FileCopy> = Vec::new();
    let mut seen = 0;
    let mut stopped = false;
    let mut folders: Vec<PathBuf> = vec![root.to_path_buf()];
    'folders: while let Some(folder) = folders.pop() {
        let Ok(dir) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in dir.flatten() {
            seen += 1;
            if seen > WALK_LIMIT {
                stopped = true;
                break 'folders;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file()
                && wanted.contains(&entry.file_name().to_string_lossy().to_ascii_lowercase())
            {
                if found.len() == room {
                    stopped = true;
                    break 'folders;
                }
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
    (found, stopped)
}

/// The BLAKE3 digest of the file `path`, as hex.
fn digest(path: &Path) -> Option<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(std::fs::File::open(path).ok()?).ok()?;
    Some(hasher.finalize().to_hex().to_string())
}

/// What the install option of the TSLPatcher mod `layer` changes in the
/// files `wanted`, or every file that it changes when `wanted` is empty.
/// kjk reads the option's `changes.ini` and runs nothing.
fn patch_edits(layer: &ProfileLayer, root: &Path, wanted: &BTreeSet<String>) -> Value {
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
    let every = wanted.is_empty();
    let wanted = |name: &str| every || wanted.contains(&file_name(name));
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
        "tlk_lines": wanted("dialog.tlk")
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

/// The files that kjk compared for one answer.
struct Compared<'a> {
    /// How many files the answer covers.
    named: usize,
    /// How many of them kjk looked for in the mods' folders.
    files: usize,
    copies: &'a [FileCopy],
    /// Whether a mod has more copies than kjk lists.
    stopped: bool,
}

/// Plain sentences from the facts. They say what loads later and whether
/// the copies differ. They never say which copy is right.
fn facts(code: &str, profile: &Profile, layers: &[LayerFact], compared: &Compared) -> Vec<String> {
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
    if let ("M210", [patch, one, other]) = (code, layers) {
        facts.push(format!(
            "The patch {} is for {} and {}. One of these two mods changed after kjk made the patch.",
            patch.name, one.name, other.name
        ));
    } else if let [first, .., last] = layers {
        let (earlier, later) = if first.position < last.position {
            (first, last)
        } else {
            (last, first)
        };
        let (same, used) = match code {
            "M201" => ("set the same field of a record", "value"),
            _ => ("include the same file", "copy"),
        };
        facts.push(format!(
            "kjk loads {} after {}. When both mods {same}, the game uses {}'s {used}.",
            later.name, earlier.name, later.name
        ));
    }
    // The number of copies of each file, and its different contents.
    let mut found: BTreeMap<String, (usize, BTreeSet<&str>)> = BTreeMap::new();
    for copy in compared.copies {
        let each = found.entry(file_name(&copy.path)).or_default();
        each.0 += 1;
        each.1.extend(copy.blake3.as_deref());
    }
    if compared.named == 1 {
        let (n, digests) = found.values().next().map_or((0, 0), |(n, d)| (*n, d.len()));
        match (n, digests) {
            (0, _) => facts.push(
                "kjk found no copy of the file in the mods' folders. A .kjkmod archive or a patcher's output can have it.".to_string(),
            ),
            (n, 1) if n > 1 => facts.push(format!("The {n} copies of the file have the same bytes.")),
            (n, d) if n > 1 => facts.push(format!("The {n} copies of the file have {d} different contents.")),
            _ => {}
        }
    } else if compared.named > 1 {
        facts.push(format!("The issue names {} files.", compared.named));
        if compared.files < compared.named {
            facts.push(format!(
                "kjk compared only the first {} of these files. Ask about one file to compare its copies.",
                compared.files
            ));
        }
        facts.push(format!(
            "kjk found copies of {} of these files in the mods' folders.",
            found.len()
        ));
        if found.len() < compared.files {
            facts.push(
                "A .kjkmod archive or a patcher's output can have the other files.".to_string(),
            );
        }
        let differ = found.values().filter(|(_, d)| d.len() > 1).count();
        let same = found
            .values()
            .filter(|(n, d)| *n > 1 && d.len() == 1)
            .count();
        if differ > 0 {
            facts.push(format!(
                "{differ} of these files {} copies with different contents.",
                has(differ)
            ));
        }
        if same > 0 {
            facts.push(format!(
                "{same} of these files {} copies with the same bytes.",
                has(same)
            ));
        }
    }
    if compared.stopped {
        facts.push(format!(
            "kjk stopped after {} copies, so the real numbers of copies can be higher.",
            compared.copies.len()
        ));
    }
    facts
}

/// The verb "has" for one thing and "have" for any other number.
fn has(n: usize) -> &'static str {
    if n == 1 { "has" } else { "have" }
}
