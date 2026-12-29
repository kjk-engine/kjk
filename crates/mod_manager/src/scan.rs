//! The last check of a profile that used the game install.
//!
//! Some issues need the game install: a failed patcher (`M107`), a model or
//! picture that kjk cannot convert (`M209`), files in
//! the game folder (`M205`), and files that one mod replaces in another
//! (`M202`, `M207` and `M208`). `kjk mod issues` without `--quick` finds
//! them, and the service keeps what it found in
//! `<kjk>/mods/cache/scans/<slug>.json`, with the revision and the profile
//! digest of the check. Every health line then counts those issues too, so
//! that `list`, `status` and the replies never say `Ready` while a patcher
//! fails. When the profile changed after the check, `install_check` of the
//! health is `old`, and the stored issues count only for the mods that did
//! not change. When Jedi Academy was on, off or missing at the check and its
//! state is another one now, other mods load, and the check counts as
//! missing.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use vfs::profile::{Profile, ProfileLayer};

use crate::issues::{self, Health, InstallCheck, Issue};
use crate::{Error, Paths, Result, fsio};

/// One issue as a stored check keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    code: String,
    title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    body: String,
    mods: Vec<String>,
    paused: Option<String>,
    /// The one file of an issue that a check before 19 December 2026
    /// stored. Such a check has one warning for each file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    fixes: Vec<(String, Vec<String>)>,
}

/// A stored check of one profile.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scan {
    /// The revision of the profile that was checked.
    pub rev: u64,
    /// The digest of the profile that was checked (`Profile::digest`).
    pub digest: String,
    /// When the check started, in seconds since the Unix epoch. Checks
    /// before 19 December 2026 kept the time when they ended.
    pub time: u64,
    /// When the check started, in microseconds since the Unix epoch. A
    /// check that an older kjk stored has 0.
    #[serde(default)]
    pub started: u64,
    /// Whether Jedi Academy was on, off or missing at the check
    /// (`JediAcademy::key`). It is absent when the check read no mod that
    /// needs Jedi Academy, and in the checks that older versions of kjk
    /// stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jedi_academy: Option<String>,
    /// The stamp of each enabled mod layer ([`stamp`]).
    pub stamps: BTreeMap<String, String>,
    issues: Vec<Kept>,
}

impl Scan {
    /// The issues that the check found.
    pub fn issues(&self) -> Vec<Issue> {
        self.issues
            .iter()
            .filter_map(|kept| {
                let code = issues::known_code(&kept.code)?;
                let mut issue = Issue::new(code, kept.title.clone(), kept.mods.clone())
                    .with_body(kept.body.clone());
                issue.paused = kept.paused.clone();
                issue.path = kept.path.clone();
                issue.error = kept.error.clone();
                issue.files = kept.files.clone();
                issue.files.extend(kept.file.clone());
                for (label, commands) in &kept.fixes {
                    issue = issue.fix(label.clone(), commands);
                }
                Some(issue)
            })
            .collect()
    }
}

/// What a check of a profile depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Basis {
    /// The digest of the profile as text.
    digest: String,
    /// As in [`Scan::jedi_academy`]. `Profile::digest` leaves it out,
    /// because a profile that only turns Jedi Academy off loads the same
    /// files of the game.
    jedi_academy: Option<String>,
}

impl Basis {
    pub(crate) fn of(paths: &Paths, profile: &Profile) -> Basis {
        let state = issues::jedi_academy_for(profile, paths);
        Basis {
            digest: digest(profile),
            jedi_academy: state.map(|state| state.key().to_string()),
        }
    }
}

/// The digest of `profile` as text.
fn digest(profile: &Profile) -> String {
    blake3::Hash::from(profile.digest()).to_hex().to_string()
}

/// Whether `profile` has a mod that is on, so that a check with the game
/// install can find something.
fn has_mods(profile: &Profile) -> bool {
    profile
        .layers
        .iter()
        .any(|layer| layer.enabled && !layer.kind.is_foundation())
}

/// What a stored check remembers of a layer: its [`issues::layer_stamp`],
/// and the files that the layer hides. `prefer` hides a file, so a stored
/// warning about that file ends when the player follows its fix. A layer
/// that hides nothing keeps the stamp that older checks stored.
fn stamp(layer: &ProfileLayer) -> String {
    let stamp = issues::layer_stamp(layer);
    if layer.hidden_files.is_empty() {
        return stamp;
    }
    let mut hidden = layer.hidden_files.clone();
    hidden.sort();
    let text = format!("{stamp}\n{}", hidden.join("\n"));
    blake3::hash(text.as_bytes()).to_hex()[..16].to_string()
}

/// A check of a profile with the game install.
#[derive(Clone, Copy, Debug)]
pub struct Checked {
    /// The revision of the profile that the check read.
    pub rev: u64,
    /// When the check read the profile, in microseconds since the Unix
    /// epoch.
    pub started: u64,
}

impl Checked {
    /// Whether the stored check `stored` read the profile later than this
    /// check did. A start time that is still to come is from a clock that
    /// was set back, so such a stored check counts as older.
    pub fn is_older_than(&self, stored: &Scan) -> bool {
        (self.started + 1..=fsio::now_micros()).contains(&stored.started)
    }
}

/// Keeps `found`, the issues that a check of the profile `slug` found.
/// `profile` is the profile that the check read, and `basis` is what the
/// check depends on.
pub(crate) fn save(
    paths: &Paths,
    slug: &str,
    profile: &Profile,
    basis: &Basis,
    checked: Checked,
    found: &[Issue],
) -> Result<()> {
    let scan = Scan {
        rev: checked.rev,
        digest: basis.digest.clone(),
        jedi_academy: basis.jedi_academy.clone(),
        time: checked.started / 1_000_000,
        started: checked.started,
        stamps: profile
            .layers
            .iter()
            .filter(|layer| layer.enabled)
            .map(|layer| (layer.name.clone(), stamp(layer)))
            .collect(),
        issues: found
            .iter()
            .map(|issue| Kept {
                code: issue.code.to_string(),
                title: issue.title.clone(),
                body: issue.body.clone(),
                mods: issue.mods.clone(),
                paused: issue.paused.clone(),
                file: None,
                files: issue.files.clone(),
                path: issue.path.clone(),
                error: issue.error.clone(),
                fixes: (issue.fixes.iter())
                    .map(|fix| (fix.label.clone(), fix.commands.clone()))
                    .collect(),
            })
            .collect(),
    };
    let file = paths.scan(slug);
    fsio::write_json(&file, &scan).map_err(|error| Error::io(file.display(), error))
}

/// The stored check of the profile `slug`, when there is one.
pub fn load(paths: &Paths, slug: &str) -> Option<Scan> {
    fsio::read_json(&paths.scan(slug)).ok().flatten()
}

/// Whether each mod of `issue` is on in `profile` and loads what it loaded
/// at the check. A warning that one mod replaces a file of another
/// (`M202`, `M207` and `M208`) names the mod that loads first, then the mod
/// that wins. It counts only while the two mods keep that order, because
/// `move` is the fix that kjk suggests for `M207`.
fn still_holds(profile: &Profile, stamps: &BTreeMap<String, String>, issue: &Issue) -> bool {
    let place = |name: &String| {
        (profile.layers.iter()).rposition(|layer| layer.name == *name && layer.enabled)
    };
    let unchanged = issue.mods.iter().all(|name| {
        let now = place(name).map(|at| stamp(&profile.layers[at]));
        now.is_some() && now.as_ref() == stamps.get(name)
    });
    let ordered = match (issue.code, issue.mods.as_slice()) {
        ("M202" | "M207" | "M208", [first, then]) => place(first) < place(then),
        _ => true,
    };
    unchanged && ordered
}

/// The issues of the profile `slug` and their health. `offline` is what kjk
/// finds from the profile and the mods' files alone
/// ([`issues::read_offline`]). The issues of the stored check join it. When
/// the profile changed after the check, a stored issue counts only while each
/// of its mods is on and unchanged. While a mod that is on needs Jedi
/// Academy, a check from when Jedi Academy was in another state counts as
/// missing. So does a check that stored no state, because it did not read
/// that mod.
pub fn merged(
    paths: &Paths,
    slug: &str,
    profile: &Profile,
    offline: issues::Offline,
) -> (Vec<Issue>, Health) {
    let same_state = |scan: &Scan| {
        (offline.jedi_academy).is_none_or(|now| scan.jedi_academy.as_deref() == Some(now.key()))
    };
    let (check, rev, mut stored) = match load(paths, slug).filter(same_state) {
        None if has_mods(profile) => (InstallCheck::Missing, None, Vec::new()),
        None => (InstallCheck::NotNeeded, None, Vec::new()),
        Some(scan) => {
            let current = scan.digest == digest(profile);
            let kept = (scan.issues().into_iter())
                .filter(|issue| current || still_holds(profile, &scan.stamps, issue))
                .collect();
            let check = if current {
                InstallCheck::Current
            } else {
                InstallCheck::Old
            };
            (check, Some(scan.rev), kept)
        }
    };
    issues::drop_ignored(profile, &mut stored);
    let mut all = offline.issues;
    let mut seen: BTreeSet<String> = all.iter().map(Issue::key).collect();
    all.extend(stored.into_iter().filter(|issue| seen.insert(issue.key())));
    let health = Health::checked(&all, false, check, rev);
    (all, health)
}

/// The check of a profile that uses the game install. Only the kjk program
/// can run it, because it needs the game's code, so the program passes it
/// to the service.
pub trait Checks {
    /// The issues of `profile`, the profile `slug`, that only the game
    /// install shows: `M107`, `M202`, `M205` and `M207` to `M209`. The check
    /// reads `profile` and never the file again, so that the stored check
    /// names the profile that it checked.
    fn install_issues(&self, paths: &Paths, slug: &str, profile: &Profile) -> Result<Vec<Issue>>;
}

/// The issues and the health of the profile `slug` as it is on disk.
pub fn check(paths: &Paths, slug: &str, profile: &Profile) -> (Vec<Issue>, Health) {
    merged(paths, slug, profile, issues::read_offline(profile, paths))
}
