//! Issues with stable codes (plan section 8.2). A problem (`M1xx`) pauses
//! the mod that has it, and the game starts without that mod. A warning
//! (`M2xx`) pauses nothing.
//!
//! Each issue has a title and a body in game terms (plan section 8.3). The
//! title says what kjk found, and the body says what the game does about it
//! and what the player can do. Both state only what kjk can prove from the
//! files and the load order. They name mods and count files, and they never
//! show a path on this computer or a tool's error text. Those go in the
//! issue's `path` and `error`. The names of conversations, tables and
//! scripts in game terms come in milestone M7.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use vfs::Game;
use vfs::profile::{InstallPurity, JediAcademy, LayerKind, Profile, ProfileLayer, ProfileMount};

use crate::Paths;
use crate::patch::Mods;
use crate::text::quote;

/// Whether an issue pauses a mod.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// The mod is paused, and the game starts without it.
    Problem,
    /// Nothing is paused.
    Warning,
}

/// One way to fix an issue: commands for `kjk mod`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fix {
    pub label: String,
    pub commands: Vec<String>,
    /// Whether the player still has to choose something before the commands
    /// can run, such as the values of a patch. A program then shows the
    /// choices and does not run the commands as they are.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub choose: bool,
}

/// How many file names an issue sends in JSON, at most. The issue's
/// `file_count` says how many files it names in all.
pub const FILES_SHOWN: usize = 100;

/// How many files the fix "Use the files of" can name. A warning about more
/// files has no such fix, so the player decides with the load order.
pub const PREFER_LIMIT: usize = 16;

/// One issue of a profile.
///
/// In JSON, the title, the body, the files, the path and the error go in
/// `untrusted_metadata`, because the text names mods, an error quotes a
/// mod's tool and a file name comes from a mod's archive (plan section 9.5).
/// The code, the mods and the fixes are kjk's own: mod names are slugs, and
/// each fix is a command that kjk wrote. A profile that somebody wrote by hand
/// can have any name for a mod, so the names are cleaned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// The stable code, such as `M202`.
    pub code: &'static str,
    pub severity: Severity,
    /// What kjk found, in one sentence.
    pub title: String,
    /// What the game does about it and what the player can do, in plain
    /// sentences. It is empty in an issue of a full check that kjk stored
    /// before 19 December 2026.
    pub body: String,
    /// The layer names the issue is about.
    pub mods: Vec<String>,
    /// The layer that kjk turns off for the run, for a problem.
    pub paused: Option<String>,
    /// The files the issue is about, sorted. A warning that one mod
    /// replaces files of another mod lists each of those files, and a record
    /// conflict lists the files of the later mod that change the records.
    pub files: Vec<String>,
    /// A folder or file on this computer that the issue is about, such as
    /// the place where kjk looked for a missing mod.
    pub path: Option<String>,
    /// The error text of a mod's file or installer, word for word.
    pub error: Option<String>,
    pub fixes: Vec<Fix>,
}

impl Serialize for Issue {
    fn serialize<S: serde::Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        use crate::untrusted::clean;
        use serde::ser::SerializeMap;
        let mut map = out.serialize_map(None)?;
        map.serialize_entry("code", self.code)?;
        map.serialize_entry("severity", &self.severity)?;
        let mods: Vec<String> = (self.mods.iter()).map(|name| clean(name)).collect();
        map.serialize_entry("mods", &mods)?;
        if let Some(paused) = &self.paused {
            map.serialize_entry("paused", &clean(paused))?;
        }
        if !self.files.is_empty() {
            map.serialize_entry("file_count", &self.files.len())?;
        }
        // A fix command can name a file from a mod's archive, so its text is
        // cleaned too.
        let fixes: Vec<Fix> = (self.fixes.iter())
            .map(|fix| Fix {
                label: clean(&fix.label),
                commands: fix.commands.iter().map(|cmd| clean(cmd)).collect(),
                choose: fix.choose,
            })
            .collect();
        map.serialize_entry("fixes", &fixes)?;
        map.serialize_entry(
            crate::untrusted::KEY,
            &crate::untrusted::metadata([
                ("title", self.title.clone().into()),
                (
                    "body",
                    Some(self.body.clone())
                        .filter(|body| !body.is_empty())
                        .into(),
                ),
                // `file` is the first file, as replies before 19 December
                // 2026 sent it.
                ("file", self.files.first().cloned().into()),
                ("files", shown(&self.files)),
                ("path", self.path.clone().into()),
                ("error", self.error.clone().into()),
            ]),
        )?;
        map.end()
    }
}

/// Every issue code that kjk knows, problems first (plan section 8.2).
pub const CODES: [&str; 19] = [
    "M101", "M102", "M103", "M104", "M105", "M106", "M107", "M108", "M109", "M201", "M202", "M203",
    "M204", "M205", "M206", "M207", "M208", "M209", "M210",
];

/// The code of `CODES` that `text` names.
pub fn known_code(text: &str) -> Option<&'static str> {
    CODES
        .iter()
        .copied()
        .find(|code| code.eq_ignore_ascii_case(text))
}

/// Whether `text` names a warning code (`M2xx`) that the player may ignore.
pub fn is_warning_code(text: &str) -> bool {
    known_code(text).is_some_and(|code| code.starts_with("M2"))
}

impl Issue {
    pub fn new(code: &'static str, title: String, mods: Vec<String>) -> Issue {
        let severity = if code.starts_with("M1") {
            Severity::Problem
        } else {
            Severity::Warning
        };
        Issue {
            code,
            severity,
            title,
            body: String::new(),
            mods,
            paused: None,
            files: Vec::new(),
            path: None,
            error: None,
            fixes: Vec::new(),
        }
    }

    /// This issue with the body `body`.
    pub fn with_body(mut self, body: impl Into<String>) -> Issue {
        self.body = body.into();
        self
    }

    /// This issue as a problem that pauses the mod `layer`. The body starts
    /// with a sentence that says so, and `then` follows it.
    pub fn pausing(mut self, layer: &str, then: &str) -> Issue {
        self.paused = Some(layer.to_string());
        let paused = format!("kjk pauses {layer}, and the game starts without it.");
        self.with_body(join([paused.as_str(), then]))
    }

    /// This issue with one more way to fix it.
    pub fn fix(mut self, label: impl Into<String>, commands: &[String]) -> Issue {
        self.fixes.push(Fix {
            label: label.into(),
            commands: commands.to_vec(),
            choose: false,
        });
        self
    }

    /// This issue with one more way to fix it, for which the player first
    /// chooses something.
    fn choice(mut self, label: &str, command: String) -> Issue {
        self.fixes.push(Fix {
            label: label.to_string(),
            commands: vec![command],
            choose: true,
        });
        self
    }

    /// The key that tells two issues apart: the code and the mods. A profile
    /// has at most one issue with each code for the same mods, because the
    /// files of one pair of mods share one warning.
    pub fn key(&self) -> String {
        format!("{} {}", self.code, self.mods.join(","))
    }
}

/// The first [`FILES_SHOWN`] of `files` as JSON, or `null` when there are
/// none.
fn shown(files: &[String]) -> serde_json::Value {
    if files.is_empty() {
        return serde_json::Value::Null;
    }
    files
        .iter()
        .take(FILES_SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .into()
}

/// The sentences of `parts` that are not empty, with a space between them.
fn join<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(" ")
}

/// The name of the game of the mod `manifest`, or of both games when it is for
/// KOTOR and KOTOR II alike.
pub fn mod_game_name(manifest: &record::ModManifest) -> &'static str {
    if manifest.any_game {
        BOTH_GAMES_NAME
    } else {
        game_name(manifest.game)
    }
}

/// The name of `record::BOTH_GAMES` that the player knows.
pub const BOTH_GAMES_NAME: &str = "KOTOR and KOTOR II";

/// The name of `game` that the player knows.
pub fn game_name(game: Game) -> &'static str {
    match game {
        Game::Kotor1 => "KOTOR",
        Game::Kotor2 => "KOTOR II",
        Game::JediAcademy => "Jedi Academy",
    }
}

/// `one` when `n` is 1, and `many` for any other number.
fn one_or_many<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 { one } else { many }
}

/// `n` and the word `what`, with an `s` when `n` is not 1, such as `3 files`.
pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// How current the last check that used the game install is (`kjk mod
/// issues` without `--quick`). Only that check finds a failed patcher
/// (`M107`), a model that kjk cannot convert (`M209`) and the files that one
/// mod replaces in another (`M202`, `M207` and `M208`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallCheck {
    /// The check ran on the profile as it is now.
    Current,
    /// The check ran before the last change of the profile. Its issues
    /// count only for the mods that did not change since.
    Old,
    /// No check ran yet, and the profile has mods.
    Missing,
    /// The profile has no mods, so there is nothing to check.
    #[default]
    NotNeeded,
}

/// The one-line summary of a profile's issues (plan section 8.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Health {
    /// `ready`, or `cant_start` when the game itself cannot load.
    pub state: &'static str,
    pub problems: usize,
    pub warnings: usize,
    /// The layers that problems pause.
    pub paused: Vec<String>,
    /// How current the last check with the game install is.
    pub install_check: InstallCheck,
    /// The revision at which that check ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_check_rev: Option<u64>,
    /// The line that the launcher shows, such as `Ready · 1 paused`.
    pub line: String,
}

impl Health {
    /// The health of `issues`, with no note about the install check.
    pub fn of(issues: &[Issue], cant_start: bool) -> Health {
        Health::checked(issues, cant_start, InstallCheck::NotNeeded, None)
    }

    /// The health of `issues`. The line has the state and the counts, such
    /// as `Ready · 2 warnings · 1 paused`. `check` and `check_rev` say how
    /// old the last check with the game install is, and the line leaves them
    /// out ([`Health::check_note`]).
    pub fn checked(
        issues: &[Issue],
        cant_start: bool,
        check: InstallCheck,
        check_rev: Option<u64>,
    ) -> Health {
        let paused: BTreeSet<String> = issues
            .iter()
            .filter_map(|issue| issue.paused.clone())
            .collect();
        let problems = issues
            .iter()
            .filter(|issue| issue.severity == Severity::Problem)
            .count();
        let warnings = issues.len() - problems;
        let state = if cant_start { "cant_start" } else { "ready" };
        let mut line = if cant_start { "Can't start" } else { "Ready" }.to_string();
        let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        if warnings > 0 {
            line.push_str(&format!(" · {}", plural(warnings, "warning")));
        }
        if !paused.is_empty() {
            line.push_str(&format!(" · {} paused", paused.len()));
        }
        Health {
            state,
            problems,
            warnings,
            paused: paused.into_iter().collect(),
            install_check: check,
            install_check_rev: check_rev,
            line,
        }
    }

    /// A sentence for the player when the last full check is old or missing.
    /// The terminal shows it beside the line.
    pub fn check_note(&self) -> Option<&'static str> {
        match self.install_check {
            InstallCheck::Old => Some("The mods changed after the last full check."),
            InstallCheck::Missing => Some("kjk has not run the full check of these mods yet."),
            InstallCheck::Current | InstallCheck::NotNeeded => None,
        }
    }
}

/// The warnings that "Keep this order" answers. `M202` means that one mod
/// replaces a file of another mod. `M208` means that two mods have different
/// compiled scripts with the same name.
pub const ORDER_WARNINGS: [&str; 2] = ["M202", "M208"];

/// A short digest of what a layer loads: its kind, its path and its install
/// option. When `add` updates a mod, the new version gets its own folder in
/// the library, so the stamp changes.
pub fn layer_stamp(layer: &ProfileLayer) -> String {
    let path = layer
        .path
        .as_ref()
        .map_or_else(String::new, |path| path.to_string_lossy().into_owned());
    let text = format!(
        "{}\n{path}\n{}",
        layer.kind.as_str(),
        layer.namespace.as_deref().unwrap_or("")
    );
    blake3::hash(text.as_bytes()).to_hex()[..16].to_string()
}

/// The stamp of each layer `mods` of `profile`, or `None` when the profile
/// has no layer of one of the names.
pub fn stamps_of(profile: &Profile, mods: &[String]) -> Option<Vec<String>> {
    mods.iter()
        .map(|name| {
            (profile.layers.iter())
                .rfind(|layer| layer.name == *name)
                .map(layer_stamp)
        })
        .collect()
}

/// Whether the player ignored the warning `issue` in `profile`, and neither
/// of its mods changed since.
fn is_ignored(profile: &Profile, issue: &Issue) -> bool {
    issue.severity == Severity::Warning
        && profile.manager.ignored.iter().any(|ignored| {
            ignored.code == issue.code
                && ignored.mods == issue.mods
                && stamps_of(profile, &issue.mods).is_some_and(|stamps| stamps == ignored.stamps)
        })
}

/// Drops the warnings that the player chose to ignore (plan section 8.2).
/// A warning comes back when either of its mods changes.
pub fn drop_ignored(profile: &Profile, found: &mut Vec<Issue>) {
    found.retain(|issue| !is_ignored(profile, issue));
}

fn resolve(base_dir: &Path, raw: &Path) -> PathBuf {
    if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        base_dir.join(raw)
    }
}

/// The mods of a profile that are on and that have a manifest.
#[derive(Default)]
struct ReadMods {
    /// The missing and unreadable mods (`M109`).
    issues: Vec<Issue>,
    /// Each mod's layer name and its entry for the solver, in load order.
    entries: Vec<(String, record::ModEntry)>,
    sources: record::ModSources,
}

/// Reads the manifests of the mods of `profile` that are on. `base_dir` is
/// the profiles folder.
fn read_mods(profile: &Profile, base_dir: &Path) -> ReadMods {
    let ReadMods {
        mut issues,
        mut entries,
        mut sources,
    } = ReadMods::default();
    for (index, layer) in profile.layers.iter().enumerate() {
        let Some(raw) = layer.path.as_ref().filter(|_| layer.enabled) else {
            continue;
        };
        let path = resolve(base_dir, raw);
        let present = match layer.kind {
            LayerKind::ModFolder | LayerKind::TslPatch => path.is_dir(),
            LayerKind::KjkMod => path.is_file(),
            _ => true,
        };
        if !present {
            let mut issue = Issue::new(
                "M109",
                format!("The files of {} are missing.", layer.name),
                vec![layer.name.clone()],
            )
            .pausing(
                &layer.name,
                "Add the mod again, or remove it from the profile.",
            )
            .fix("Remove it", &[format!("remove {}", quote(&layer.name))]);
            issue.path = Some(crate::paths::clean(&path).display().to_string());
            issues.push(issue);
            continue;
        }
        let manifest = match layer.kind {
            LayerKind::ModFolder if path.join("mod.toml").is_file() => {
                sources.insert(path.clone(), record::ModSource::Dir(path.clone()));
                record::ModManifest::from_file(&path.join("mod.toml"))
            }
            LayerKind::KjkMod => record::ModSource::open(&path).and_then(|source| {
                let manifest = source.manifest();
                sources.insert(path.clone(), source);
                manifest
            }),
            _ => continue,
        };
        match manifest {
            Ok(manifest) => entries.push((
                layer.name.clone(),
                record::ModEntry {
                    manifest,
                    root: path,
                    profile_index: Some(index),
                },
            )),
            Err(error) => {
                let mut issue = Issue::new(
                    "M109",
                    format!("kjk cannot read the mod {}.", layer.name),
                    vec![layer.name.clone()],
                )
                .pausing(
                    &layer.name,
                    "Add a new copy of the mod, or remove it from the profile.",
                )
                .fix("Remove it", &[format!("remove {}", quote(&layer.name))]);
                issue.error = Some(error.to_string());
                issues.push(issue);
            }
        }
    }
    ReadMods {
        issues,
        entries,
        sources,
    }
}

/// The layer names of the mods that wait while Jedi Academy is off: the mods
/// of `profile` that are on and need it, and the mods that require one of
/// those. A mod that another problem pauses is not in the list.
pub fn wait_for_jedi_academy(profile: &Profile, base_dir: &Path) -> Vec<String> {
    let (layers, entries): (Vec<String>, Vec<record::ModEntry>) =
        read_mods(profile, base_dir).entries.into_iter().unzip();
    if !entries.iter().any(|e| e.manifest.needs_jedi_academy()) {
        return Vec::new();
    }
    let pauses = |jedi_academy| {
        let interfaces = record::EngineInterfaces::new(profile.game, jedi_academy);
        record::solve_order_pausing(&entries, Some(profile.game), &interfaces).1
    };
    let paused_anyway: BTreeSet<usize> = (pauses(JediAcademy::On).into_iter())
        .filter_map(|pause| pause.entry)
        .collect();
    // Without the mods that wait, another mod can load, and that mod can
    // pause a third one. The third mod does not need Jedi Academy.
    let waiting: BTreeSet<usize> = (pauses(JediAcademy::Off).into_iter())
        .filter(|pause| matches!(pause.error, record::SolveError::NeedsJediAcademy { .. }))
        .filter_map(|pause| pause.entry)
        .collect();
    (waiting.difference(&paused_anyway))
        .map(|entry| layers[*entry].clone())
        .collect()
}

/// Whether Jedi Academy is on, off or missing for `profile`, when a mod that
/// is on needs it. Without such a mod it changes nothing in the profile, and
/// the answer is `None`. kjk then does not look for Jedi Academy.
pub(crate) fn jedi_academy_for(profile: &Profile, paths: &Paths) -> Option<JediAcademy> {
    let mods = read_mods(profile, &paths.profiles()).entries;
    let entries: Vec<record::ModEntry> = mods.into_iter().map(|(_, entry)| entry).collect();
    jedi_academy_of(&entries, profile, paths)
}

/// [`jedi_academy_for`] with `entries`, the mods of `profile` that are on.
fn jedi_academy_of(
    entries: &[record::ModEntry],
    profile: &Profile,
    paths: &Paths,
) -> Option<JediAcademy> {
    (entries.iter())
        .any(|entry| entry.manifest.needs_jedi_academy())
        .then(|| profile.jedi_academy(paths.games.now().jedi_academy))
}

/// The name that `profile` has for a mod's ID, for the mods `entries`. When
/// two of them have the same ID, it is the name of the one in `solved`, which
/// the game loads.
fn names_of(
    profile: &Profile,
    entries: &[record::ModEntry],
    solved: &record::SolvedOrder,
) -> impl Fn(&str) -> String + use<> {
    let all = entries
        .iter()
        .map(|each| (&each.manifest.id, each.profile_index));
    let loads = (solved.mods.iter()).map(|each| (&each.manifest.id, each.profile_index));
    let layers: BTreeMap<String, String> = all
        .chain(loads)
        .filter_map(|(id, index)| Some((id.clone(), profile.layers[index?].name.clone())))
        .collect();
    move |id| layers.get(id).cloned().unwrap_or_else(|| id.to_string())
}

/// Whether `later` loads after `earlier` when the player moves `earlier` after
/// `later`. The rules of the mods can keep `earlier` first.
fn move_changes_order(
    entries: &[record::ModEntry],
    game: Game,
    interfaces: &record::EngineInterfaces,
    [earlier, later]: [Option<usize>; 2],
) -> bool {
    let place = |index| entries.iter().position(|each| each.profile_index == index);
    let (Some(from), Some(to)) = (place(earlier), place(later)) else {
        return false;
    };
    let mut moved = entries.to_vec();
    let entry = moved.remove(from);
    moved.insert(if from < to { to } else { to + 1 }, entry);
    let layers: Vec<Option<usize>> = moved.iter().map(|each| each.profile_index).collect();
    for (place, each) in moved.iter_mut().enumerate() {
        each.profile_index = Some(place);
    }
    let (solved, _) = record::solve_order_pausing(&moved, Some(game), interfaces);
    let place = |layer| {
        (solved.mods.iter()).position(|each| layers[each.profile_index.expect("set")] == layer)
    };
    place(earlier) > place(later)
}

/// The layer of `profile` that is off and has the mod `id`, when the mod in
/// the layer `waiting` loads after the player turns it on.
fn off_mod<'a>(
    profile: &'a Profile,
    base_dir: &Path,
    interfaces: &record::EngineInterfaces,
    id: &str,
    waiting: Option<usize>,
) -> Option<&'a ProfileLayer> {
    // The mods of the profile with the layer `index` on, and with every other
    // layer off when `alone` says so.
    let mods_with = |index: usize, alone: bool| -> Vec<record::ModEntry> {
        let mut with = profile.clone();
        for (each, layer) in with.layers.iter_mut().enumerate() {
            layer.enabled = each == index || (layer.enabled && !alone);
        }
        let found = read_mods(&with, base_dir).entries;
        found.into_iter().map(|(_, entry)| entry).collect()
    };
    let has_mod = |index: usize| {
        let found = mods_with(index, true);
        found.iter().any(|entry| entry.manifest.id == id)
    };
    let helps = |index: usize| {
        let entries = mods_with(index, false);
        let (_, pauses) = record::solve_order_pausing(&entries, Some(profile.game), interfaces);
        !pauses.iter().any(|pause| {
            let same = matches!(&pause.error, record::SolveError::MissingDependency { requires, .. } if requires == id);
            same && (pause.entry).is_some_and(|entry| entries[entry].profile_index == waiting)
        })
    };
    (profile.layers.iter().enumerate())
        .filter(|(_, layer)| !layer.enabled)
        .find(|(index, _)| has_mod(*index) && helps(*index))
        .map(|(_, layer)| layer)
}

/// The mods that the game loads with `profile`, in their order.
pub(crate) fn loaded(profile: &Profile, paths: &Paths) -> Mods {
    let ReadMods {
        entries, sources, ..
    } = read_mods(profile, &paths.profiles());
    let entries: Vec<record::ModEntry> = entries.into_iter().map(|(_, entry)| entry).collect();
    let jedi_academy = jedi_academy_of(&entries, profile, paths).unwrap_or(JediAcademy::On);
    let interfaces = record::EngineInterfaces::new(profile.game, jedi_academy);
    let (solved, _) = record::solve_order_pausing(&entries, Some(profile.game), &interfaces);
    let named = names_of(profile, &entries, &solved);
    Mods::of(&solved.mods, &sources, &named)
}

/// What kjk finds from the profile and the mods' files alone.
pub struct Offline {
    pub issues: Vec<Issue>,
    /// Whether Jedi Academy is on, off or missing, as in
    /// [`jedi_academy_for`].
    pub jedi_academy: Option<JediAcademy>,
}

/// The issues that kjk finds from the profile and the mods' files alone,
/// without opening a game install: missing layers (`M109`), the solver's
/// problems (`M101` to `M106`, and `M108`), record files that kjk cannot read
/// (`M109`), record conflicts (`M201`), client-only mods (`M206`) and patches
/// that no longer fit (`M210`). It leaves out the warnings that the player
/// ignored. kjk looks for Jedi Academy only when a mod needs it.
pub fn offline(profile: &Profile, paths: &Paths) -> Vec<Issue> {
    read_offline(profile, paths).issues
}

/// [`offline`], with the state of Jedi Academy that it read.
pub fn read_offline(profile: &Profile, paths: &Paths) -> Offline {
    let ReadMods {
        mut issues,
        entries,
        sources,
    } = read_mods(profile, &paths.profiles());
    let entries: Vec<record::ModEntry> = entries.into_iter().map(|(_, entry)| entry).collect();
    let jedi_academy = jedi_academy_of(&entries, profile, paths);
    let interfaces =
        record::EngineInterfaces::new(profile.game, jedi_academy.unwrap_or(JediAcademy::On));
    let (solved, pauses) = record::solve_order_pausing(&entries, Some(profile.game), &interfaces);
    let named = names_of(profile, &entries, &solved);
    for pause in pauses {
        let missing = match &pause.error {
            record::SolveError::MissingDependency { requires, .. } => {
                let waiting = pause.entry.and_then(|entry| entries[entry].profile_index);
                off_mod(profile, &paths.profiles(), &interfaces, requires, waiting)
            }
            _ => None,
        };
        issues.push(solve_issue(&pause, &entries, &named, profile, missing));
    }
    let scan = record::scan_records(profile.game, &solved.mods, &sources);
    let mut broken: BTreeMap<String, Vec<record::BrokenRecords>> = BTreeMap::new();
    for each in scan.broken {
        broken.entry(named(&each.mod_id)).or_default().push(each);
    }
    issues.extend(broken.into_iter().map(broken_records));
    let mods = Mods::of(&solved.mods, &sources, &named);
    // One warning for each pair of mods, with every value and file that both
    // change. A patch settles the values that it has.
    let mut pairs: BTreeMap<(String, String), Changed> = BTreeMap::new();
    for conflict in scan.conflicts {
        let (earlier, later) = (conflict.previous_mod, conflict.winner_mod);
        if !mods.differ(&earlier, &later, &conflict.record, &conflict.field) {
            continue;
        }
        let changed = pairs.entry((earlier, later)).or_default();
        changed
            .values
            .insert((conflict.record.to_string(), conflict.field.clone()));
        changed.files.insert(conflict.winner_file.clone());
    }
    let layer_of = |id: &str| {
        let found = solved.mods.iter().find(|each| each.manifest.id == id)?;
        found.profile_index
    };
    for ((earlier, later), changed) in pairs {
        let can_patch = mods.can_patch(&earlier, &later);
        let layers = [&earlier, &later].map(|id| layer_of(id));
        let can_move = move_changes_order(&entries, profile.game, &interfaces, layers);
        let (earlier, later) = (named(&earlier), named(&later));
        let mut issue = Issue::new(
            "M201",
            format!(
                "{later} changes {} that {earlier} also changes.",
                count(changed.values.len(), "value")
            ),
            vec![earlier.clone(), later.clone()],
        );
        let values = one_or_many(changed.values.len(), "value", "values");
        let mut body = format!("The game uses {later}'s {values}, because that mod loads later.");
        if can_move {
            issue = issue.fix(
                format!("Use {earlier}'s {values}"),
                &[format!("move {} after {}", quote(&earlier), quote(&later))],
            );
        } else {
            body.push_str(" The rules of the mods keep them in this order.");
        }
        issue = issue.with_body(body);
        if can_patch {
            issue = issue.choice(
                "Choose the value of each field",
                format!("patch {} {}", quote(&earlier), quote(&later)),
            );
        }
        issue.files = changed.files.into_iter().collect();
        issues.push(issue);
    }
    issues.extend(mods.unfitting());
    let sim: BTreeSet<usize> =
        record::sim_mod_indices_with_stock(&solved.mods, None, None, &sources)
            .into_iter()
            .map(|(_, position)| position)
            .collect();
    for (position, solved_mod) in solved.mods.iter().enumerate() {
        if !sim.contains(&position) {
            let layer = named(&solved_mod.manifest.id);
            let body = format!(
                "Co-op partners do not get the changes of {layer}, and they do not need the mod to play together."
            );
            issues.push(
                Issue::new(
                    "M206",
                    format!("{layer} changes only what this computer shows."),
                    vec![layer],
                )
                .with_body(body),
            );
        }
    }
    drop_ignored(profile, &mut issues);
    Offline {
        issues,
        jedi_academy,
    }
}

/// The values and files that a later mod changes after an earlier mod
/// changed them (`M201`). A value is a record and one of its fields.
#[derive(Default)]
struct Changed {
    values: BTreeSet<(String, String)>,
    files: BTreeSet<String>,
}

/// The problem that kjk cannot read the record files `files` of the mod
/// `layer` (`M109`). kjk does not pause the mod, because the game does not.
fn broken_records((layer, files): (String, Vec<record::BrokenRecords>)) -> Issue {
    let n = files.len();
    let mut issue = Issue::new(
        "M109",
        format!("kjk cannot read {} of {layer}.", count(n, "record file")),
        vec![layer.clone()],
    )
    .with_body(format!(
        "The game cannot load this profile while {} of {layer} {} broken. Correct {}, or turn off the mod.",
        one_or_many(n, "a record file", "record files"),
        one_or_many(n, "is", "are"),
        one_or_many(n, "the file", "the files"),
    ))
    .fix(
        format!("Turn off {layer}"),
        &[format!("disable {}", quote(&layer))],
    );
    let errors: Vec<&str> = files.iter().map(|each| each.why.as_str()).collect();
    issue.error = Some(errors.join("\n"));
    issue.files = files.into_iter().map(|each| each.file).collect();
    issue
}

/// The issue of a mod that the solver left out. `missing` is the mod that it
/// needs, when the profile has that mod and it is off.
fn solve_issue(
    pause: &record::SolvePause,
    entries: &[record::ModEntry],
    named: &dyn Fn(&str) -> String,
    profile: &Profile,
    missing: Option<&ProfileLayer>,
) -> Issue {
    use record::SolveError as E;
    let error = &pause.error;
    // Two mods can have the same ID, so the name of the paused mod comes from
    // its place in the profile.
    let paused = pause.entry.map(|entry| {
        let entry = &entries[entry];
        (entry.profile_index).map_or_else(
            || named(&entry.manifest.id),
            |index| profile.layers[index].name.clone(),
        )
    });
    let mods: Vec<String> = match error {
        E::WrongGame { mod_id, .. }
        | E::MissingDependency { mod_id, .. }
        | E::MissingInterface { mod_id, .. }
        | E::EngineInterface { mod_id, .. }
        | E::NeedsJediAcademy { mod_id, .. } => vec![named(mod_id)],
        E::DuplicateMod(mod_id) => {
            vec![paused.clone().unwrap_or_else(|| named(mod_id))]
        }
        E::Conflict { mod_a, mod_b }
        | E::DuplicateProvider { mod_a, mod_b, .. }
        | E::SameStage {
            earlier: mod_a,
            later: mod_b,
            ..
        } => vec![named(mod_a), named(mod_b)],
        E::NonOverridableInterface {
            provider,
            overrider,
            ..
        } => vec![named(provider), named(overrider)],
        E::Cycle(cycle) => cycle.iter().map(|id| named(id)).collect(),
    };
    let title = solve_reason(error, named);
    let then = solve_advice(error, named);
    let mut issue = Issue::new(error.code(), title, mods);
    issue = match &paused {
        Some(layer) => issue.pausing(layer, &then),
        None => issue.with_body(then),
    };
    if let Some(layer) = missing {
        issue = issue.fix(
            format!("Turn on {}", layer.name),
            &[format!("enable {}", quote(&layer.name))],
        );
    }
    // The command helps only when kjk finds Jedi Academy and the profile is
    // what turned it off.
    if matches!(
        error,
        E::NeedsJediAcademy {
            jedi_academy: JediAcademy::Off,
            ..
        }
    ) && profile.jedi_academy(JediAcademy::On) == JediAcademy::Off
    {
        issue = issue.fix("Turn on Jedi Academy", &["foundation ja on".to_string()]);
    }
    if let Some(layer) = &paused {
        issue = issue.fix(
            format!("Turn off {layer}"),
            &[format!("disable {}", quote(layer))],
        );
    }
    issue
}

/// What the player can do about what the solver found, after the sentence
/// that says which mod kjk pauses.
fn solve_advice(error: &record::SolveError, named: &dyn Fn(&str) -> String) -> String {
    use record::SolveError as E;
    use record::engine::is_engine_interface;
    match error {
        E::DuplicateMod(_) => "Remove one of the two copies from the profile.".to_string(),
        E::WrongGame { mod_id, found, .. } => format!(
            "Use {} in a profile for {}.",
            named(mod_id),
            game_name(*found)
        ),
        E::MissingDependency { requires, .. } => {
            format!("Add {requires} to the profile, or turn it on.")
        }
        E::MissingInterface { mod_id, interface } if is_engine_interface(interface) => {
            format!("Turn off {}, or use it in another profile.", named(mod_id))
        }
        E::MissingInterface { interface, .. } => {
            format!("Add a mod that provides {interface}, or turn one on.")
        }
        E::EngineInterface { mod_id, .. } => {
            format!("Ask the author of {} for a new version.", named(mod_id))
        }
        E::NeedsJediAcademy {
            mod_id,
            jedi_academy: JediAcademy::Missing,
        } => format!(
            "Install Jedi Academy, or choose its folder in Settings → Games, to use {}.",
            named(mod_id)
        ),
        E::NeedsJediAcademy { mod_id, .. } => {
            format!("Turn on Jedi Academy to use {}.", named(mod_id))
        }
        E::DuplicateProvider { .. } | E::Conflict { .. } | E::SameStage { .. } => {
            "Turn off one of the two mods.".to_string()
        }
        E::NonOverridableInterface { overrider, .. } => {
            format!("Turn off {}.", named(overrider))
        }
        E::Cycle(_) => {
            "kjk pauses no mod. It keeps the order of the list and leaves out the rules that form the cycle.".to_string()
        }
    }
}

/// What the solver found, in plain sentences with the mods' layer names.
fn solve_reason(error: &record::SolveError, named: &dyn Fn(&str) -> String) -> String {
    use record::SolveError as E;
    use record::engine::is_engine_interface;
    match error {
        E::DuplicateMod(id) => format!("Two mods in the profile have the ID {id}."),
        E::WrongGame {
            mod_id,
            found,
            expected,
        } => format!(
            "{} is a mod for {}, and the profile is for {}.",
            named(mod_id),
            game_name(*found),
            game_name(*expected)
        ),
        E::MissingDependency { mod_id, requires } => format!(
            "{} needs the mod {requires}, which is missing or turned off.",
            named(mod_id)
        ),
        E::MissingInterface { mod_id, interface } if is_engine_interface(interface) => format!(
            "{} needs {interface}, and kjk does not provide it in this profile.",
            named(mod_id)
        ),
        E::MissingInterface { mod_id, interface } => format!(
            "{} needs a mod that provides {interface}, and no mod in the profile provides it.",
            named(mod_id)
        ),
        E::EngineInterface { mod_id, interface } => format!(
            "{} tries to provide {interface}, which only kjk itself provides.",
            named(mod_id)
        ),
        E::NeedsJediAcademy {
            mod_id,
            jedi_academy,
        } => jedi_academy.pause_reason(&named(mod_id)),
        E::SameStage {
            stage,
            earlier,
            later,
        } => format!(
            "{} and {} both replace {stage}, and only one active mod can do that.",
            named(earlier),
            named(later)
        ),
        E::DuplicateProvider {
            interface,
            mod_a,
            mod_b,
        } => format!(
            "{} and {} both provide {interface}, and neither says that it replaces the other.",
            named(mod_a),
            named(mod_b)
        ),
        E::NonOverridableInterface {
            interface,
            provider,
            overrider,
        } => format!(
            "{} tries to replace {interface} of {}, and {} does not allow that.",
            named(overrider),
            named(provider),
            named(provider)
        ),
        E::Conflict { mod_a, mod_b } => format!(
            "{} and {} say that they cannot be used together.",
            named(mod_a),
            named(mod_b)
        ),
        E::Cycle(cycle) => {
            let names: Vec<String> = cycle.iter().map(|id| named(id)).collect();
            format!(
                "The load-order rules of {} form a cycle, so no order can follow all of them.",
                names.join(", ")
            )
        }
    }
}

/// `M205` when the game folder was changed before kjk (`InstallPurity`).
pub fn purity(purity: &InstallPurity) -> Option<Issue> {
    let InstallPurity::Dirty { modified, extra } = purity else {
        return None;
    };
    let found = |files: &[String], what: &str, happened: &str| {
        let n = files.len();
        let (files, were) = (count(n, what), one_or_many(n, "was", "were"));
        (n > 0).then(|| format!("{files} {were} {happened}."))
    };
    let in_override = extra.iter().any(|file| file.starts_with("override/"));
    let body: Vec<String> = [
        found(modified, "game file", "changed or deleted"),
        found(extra, "file", "added to the game folder"),
        Some("kjk never changes or deletes files in the game folder.".to_string()),
        in_override.then(|| {
            "Turn off the Override folder in the profile to leave out the files in it.".to_string()
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    let title = "The game folder has files from before kjk.".to_string();
    Some(Issue::new("M205", title, Vec::new()).with_body(body.join(" ")))
}

/// `M107` for each `tsl_patch` layer that failed or panicked: its name,
/// whether it panicked, and the error.
pub fn patch_failures<'a>(
    failures: impl IntoIterator<Item = (&'a str, bool, &'a str)>,
) -> Vec<Issue> {
    failures
        .into_iter()
        .map(|(layer, panicked, error)| {
            let what = if panicked {
                "stopped with an internal error"
            } else {
                "failed"
            };
            let mut issue = Issue::new(
                "M107",
                format!("The installer of {layer} {what}."),
                vec![layer.to_string()],
            )
            .pausing(
                layer,
                "Read the error. Then pick another install option if the mod has one, or turn the mod off.",
            )
            .fix(
                format!("Turn off {layer}"),
                &[format!("disable {}", quote(layer))],
            );
            issue.error = Some(error.to_string());
            issue
        })
        .collect()
}

/// `M209` for each mod with models or pictures that kjk could not convert:
/// the mod's layer name, and the file with what is wrong with it. The mod
/// stays on, because its other files work.
pub fn asset_failures<'a>(
    failures: impl IntoIterator<Item = (&'a str, &'a mod_assets::Failure)>,
) -> Vec<Issue> {
    let mut mods: BTreeMap<&str, BTreeMap<&str, String>> = BTreeMap::new();
    for (layer, failure) in failures {
        mods.entry(layer)
            .or_default()
            .insert(&failure.file, failure.to_string());
    }
    mods.into_iter()
        .map(|(layer, files)| {
            let n = files.len();
            let body = format!(
                "The game starts without {}, and the rest of {layer} works. A model or a picture that needs {} is missing in the game. The error says what is wrong with {}.",
                one_or_many(n, "this file", "these files"),
                one_or_many(n, "it", "them"),
                one_or_many(n, "the file", "each file"),
            );
            let title = format!("kjk cannot use {} of {layer}.", count(n, "file"));
            let mut issue = Issue::new("M209", title, vec![layer.to_string()]).with_body(body);
            let errors: Vec<&str> = files.values().map(String::as_str).collect();
            issue.error = Some(errors.join("\n"));
            issue.files = files.into_keys().map(str::to_string).collect();
            issue
        })
        .collect()
}

/// Cached BLAKE3 digests of file contents, keyed by where the bytes are and
/// when the file changed. The cache lives in `<kjk>/mods/cache/digests.json`.
#[derive(Default)]
pub struct DigestCache {
    path: Option<PathBuf>,
    digests: BTreeMap<String, String>,
    changed: bool,
}

impl DigestCache {
    /// The cache kept in `file`.
    pub fn load(file: PathBuf) -> DigestCache {
        let digests = crate::fsio::read_json(&file)
            .ok()
            .flatten()
            .unwrap_or_else(BTreeMap::new);
        DigestCache {
            path: Some(file),
            digests,
            changed: false,
        }
    }

    fn digest(&mut self, location: &vfs::resolver::Location) -> Option<String> {
        let stamp = std::fs::metadata(&location.path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos());
        // Two `.kjkmod` archives can have entries with the same path and
        // size, so an archive entry's key names the archive's digest too.
        let archive = location
            .kjkm
            .as_ref()
            .map_or_else(String::new, |(archive, entry)| {
                format!(
                    "{}:{entry}",
                    blake3::Hash::from(archive.mod_digest()).to_hex()
                )
            });
        let key = format!(
            "{}|{}|{}|{stamp}|{archive}",
            location.path.display(),
            location.offset,
            location.size,
        );
        if let Some(digest) = self.digests.get(&key) {
            return Some(digest.clone());
        }
        let digest = blake3::hash(&location.read().ok()?).to_hex().to_string();
        self.digests.insert(key, digest.clone());
        self.changed = true;
        Some(digest)
    }

    /// Writes the cache back, when it learned a digest.
    pub fn save(&self) {
        if let (true, Some(path)) = (self.changed, &self.path) {
            let _ = crate::fsio::write_json(path, &self.digests);
        }
    }
}

/// The name of the profile layer that a resolver layer belongs to. Mod
/// layers are named `mod/<layer>/…`.
pub fn mod_layer_of(layer: &vfs::resolver::Layer) -> Option<&str> {
    layer.name.strip_prefix("mod/")?.split('/').next()
}

/// Whether a fix command can name the mod's file `file` as it is. A file
/// name with other characters, or a long one, would change when the reply
/// cleans and cuts the command, so the fix that names it is left out.
fn plain_file(file: &str) -> bool {
    file.len() <= 64
        && file
            .bytes()
            .all(|byte| byte.is_ascii_graphic() || byte == b' ')
}

/// The profile-aware shadow report: `M202`, `M207` and `M208` for the files
/// that a later mod layer replaces with different bytes. Each pair of mods
/// has one warning for each code, and the warning lists the files. Two
/// copies with the same size and the same digest are the same and raise
/// nothing.
/// A patcher that edits a file starts from the copy of the mods before it,
/// so that file still has their changes and the patcher replaces nothing.
/// The report then compares the copy that the patcher started from with the
/// copies before it. A file that a patcher installs without an edit counts
/// as the mod's own copy.
/// The report also has the warnings that the player ignored. The stored
/// check keeps them, and [`drop_ignored`] removes them when kjk answers a
/// request, so that they return when the player takes the ignore back.
/// `resolver` is the install's resolver with the profile's layers, and
/// `mount` tells which layers are `tsl_patch` layers.
pub fn shadow_report(
    resolver: &vfs::resolver::Resolver,
    mount: &ProfileMount,
    cache: &mut DigestCache,
) -> Vec<Issue> {
    let kinds: BTreeMap<&str, LayerKind> = mount
        .active_layers
        .iter()
        .map(|layer| (layer.name.as_str(), layer.kind))
        .collect();
    let patch = |layer: &str| kinds.get(layer) == Some(&LayerKind::TslPatch);
    // A patcher reads each file that it edits from the layers before it, so
    // its copy still has their changes. Only a file that it wrote from the
    // mod's own copy replaces theirs (`PatchReport::whole_files`).
    let whole: BTreeMap<&str, BTreeSet<String>> = mount
        .active_layers
        .iter()
        .filter(|layer| layer.kind == LayerKind::TslPatch)
        .filter_map(|layer| {
            let report = patcher::cached_report(layer.materialized_path.as_deref()?)?;
            let files = report.whole_files.iter();
            let names = files.map(|rel| rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase());
            Some((layer.name.as_str(), names.collect()))
        })
        .collect();
    // Whether the patcher `layer` edited `file`. Nobody knows it for a
    // patcher without a report.
    let edited = |layer: &str, file: &str| Some(!whole.get(layer)?.contains(file));
    // `prefer` hides files only in mod folders and in patchers' output.
    let hides = |layer: &str| {
        matches!(
            kinds.get(layer),
            Some(LayerKind::ModFolder | LayerKind::TslPatch)
        )
    };
    // It hides a whole file, and not a file in an archive.
    let can_hide = |layer: &str, location: &vfs::resolver::Location| {
        hides(layer) && location.kjkm.is_none() && location.offset == 0
    };
    let mut found = Vec::new();
    // The files that `prefer` cannot make win, each with its mod.
    let mut stuck: BTreeSet<(String, String)> = BTreeSet::new();
    for ((resref, restype), resolved) in resolver.all() {
        if mod_layer_of(resolved.layer).is_none() {
            continue;
        }
        let file = format!("{resref}.{restype}");
        let lower = file.to_ascii_lowercase();
        // The mods' copies of the file, from the copy that the game uses
        // down to the copy that loads first.
        let mut copies = std::iter::once((resolved.layer, resolved.location))
            .chain(resolved.shadowed.iter().copied())
            .filter_map(|(layer, location)| Some((mod_layer_of(layer)?, location)))
            .skip_while(|(layer, _)| edited(layer, &lower) == Some(true));
        let Some((winner, used)) = copies.next() else {
            continue;
        };
        let mut hidden = can_hide(winner, used);
        for (loser, location) in copies {
            if loser == winner {
                continue;
            }
            if !hidden {
                stuck.insert((loser.to_string(), file.clone()));
            }
            hidden &= can_hide(loser, location);
            let differs =
                location.size != used.size || cache.digest(location) != cache.digest(used);
            if !differs {
                continue;
            }
            let code = if lower.ends_with(".ncs") {
                "M208"
            } else if edited(loser, &lower).unwrap_or(patch(loser)) {
                "M207"
            } else {
                "M202"
            };
            found.push(Replaced {
                code,
                loser: loser.to_string(),
                winner: winner.to_string(),
                file: file.clone(),
            });
        }
    }
    let mut warnings = replacement_warnings(found, hides);
    for issue in &mut warnings {
        let loser = &issue.mods[0];
        let is_stuck = |file: &String| stuck.contains(&(loser.clone(), file.clone()));
        if issue.files.iter().any(is_stuck) {
            let prefers = |command: &String| command.starts_with("prefer ");
            (issue.fixes).retain(|fix| !fix.commands.iter().any(prefers));
        }
    }
    warnings
}

/// One file that a later mod replaces in an earlier mod, as the shadow
/// report finds it.
#[derive(Clone, Debug)]
pub struct Replaced {
    /// `M202`, `M207` or `M208`.
    pub code: &'static str,
    /// The mod that loads first.
    pub loser: String,
    /// The mod that loads later, whose copy the game uses.
    pub winner: String,
    pub file: String,
}

/// The warnings for `found`: one for each code and pair of mods, with each
/// file of that pair. `hides` says whether `prefer` can hide files of a mod,
/// which it can in mod folders and in patchers' output.
pub fn replacement_warnings(
    found: impl IntoIterator<Item = Replaced>,
    hides: impl Fn(&str) -> bool,
) -> Vec<Issue> {
    let mut pairs: BTreeMap<(&'static str, String, String), BTreeSet<String>> = BTreeMap::new();
    for each in found {
        let pair = (each.code, each.loser, each.winner);
        pairs.entry(pair).or_default().insert(each.file);
    }
    (pairs.into_iter())
        .map(|((code, loser, winner), files)| {
            let hides = hides(&winner);
            replaced(code, &loser, &winner, files.into_iter().collect(), hides)
        })
        .collect()
}

/// The warning that the mod `winner` replaces `files` of the mod `loser`.
fn replaced(
    code: &'static str,
    loser: &str,
    winner: &str,
    files: Vec<String>,
    hides: bool,
) -> Issue {
    let n = files.len();
    let title = match code {
        "M208" => format!(
            "{winner} replaces {} of {loser}.",
            count(n, "compiled script")
        ),
        "M207" => format!(
            "{winner} replaces {} that the installer of {loser} changed.",
            count(n, "file")
        ),
        _ => format!("{winner} replaces {} of {loser}.", count(n, "file")),
    };
    let (these, copies) = (
        one_or_many(n, "this file", "these files"),
        one_or_many(n, "copy", "copies"),
    );
    let body = match code {
        "M208" => format!(
            "Both mods include {} with different contents. The game runs {winner}'s {}, because that mod loads later. kjk cannot merge compiled scripts.",
            one_or_many(n, "this script", "these scripts"),
            one_or_many(n, "script", "scripts"),
        ),
        "M207" => format!(
            "The game uses {winner}'s {copies}, so it ignores the changes that {loser}'s installer made to {these}. When {winner} loads first, {loser}'s installer changes {winner}'s {copies} instead."
        ),
        _ => format!(
            "Both mods include {these} with different contents. The game uses {winner}'s {copies}, because that mod loads later."
        ),
    };
    let mut issue =
        Issue::new(code, title, vec![loser.to_string(), winner.to_string()]).with_body(body);
    if code == "M207" {
        issue = issue.fix(
            format!("Load {winner} first"),
            &[format!("move {} before {}", quote(winner), quote(loser))],
        );
    } else {
        if hides && n <= PREFER_LIMIT && files.iter().all(|file| plain_file(file)) {
            let label = if n == 1 { "file" } else { "files" };
            let commands: Vec<String> = (files.iter())
                .map(|file| format!("prefer {} {}", quote(loser), quote(file)))
                .collect();
            issue = issue.fix(format!("Use {loser}'s {label}"), &commands);
        }
        issue = issue.fix(
            "Keep this order",
            &[format!("keep {} after {}", quote(winner), quote(loser))],
        );
    }
    issue.files = files;
    issue
}
