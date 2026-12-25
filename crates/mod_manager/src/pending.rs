//! Plans that wait for the player's approval (plan section 9.5).
//!
//! In "Ask first" mode every change that an AI sends waits as a plan in
//! `<kjk>/mods/pending/<id>.json`. In "Allow" mode a change that turns off,
//! removes or pauses a mod that saves need waits too (section 8.5). A plan belongs
//! to one profile and to the revision at which the AI made it. When a later
//! revision changes what the plan changes, the plan is `stale` and can no
//! longer be approved. A plan that nobody approves within 24 hours is
//! `expired`. Only the player approves or rejects a plan.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use vfs::Game;

use crate::access::{self, Caller};
use crate::bus::{ModCommand, Target};
use crate::mcp::call_hint;
use crate::projects::Project;
use crate::store::{Revision, State};
use crate::{Error, ErrorCode, Paths, Result, Words, fsio, live, own, untrusted};

/// How long a plan waits before it expires, in seconds.
pub const LIFETIME: u64 = 24 * 60 * 60;

/// How long a plan stays on disk after it was decided or expired, in
/// seconds.
pub const KEEP: u64 = 7 * 24 * 60 * 60;

/// Where a plan stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// It waits for the player.
    Waiting,
    /// The player approved it, and its change applied.
    Approved,
    /// The player rejected it.
    Rejected,
    /// The profile changed after the plan was made, so it cannot apply.
    Stale,
    /// Nobody approved it within 24 hours.
    Expired,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Approved => "approved",
            Status::Rejected => "rejected",
            Status::Stale => "stale",
            Status::Expired => "expired",
        }
    }
}

/// Why a change waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The player chose "Ask first".
    AskFirst,
    /// The change turns off, removes or pauses a mod that saves need.
    SavesNeedMod,
}

/// What a plan's change touches. A later revision that touches the same
/// makes the plan stale.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Touches {
    /// The profiles that the change reads or writes, and the profiles in
    /// which it brings back a mod whose files were missing, by slug.
    pub profiles: Vec<String>,
    /// The `settings.json` keys that the change writes.
    pub settings: Vec<String>,
    /// Whether the change is an undo, a redo or a restore. Those depend on
    /// the whole history, so any later revision makes the plan stale.
    pub history: bool,
}

impl Touches {
    /// Whether `revision` changed something that the plan touches.
    fn overlaps(&self, revision: &Revision) -> bool {
        self.history
            || revision
                .profiles
                .keys()
                .any(|slug| self.profiles.contains(slug))
            || revision
                .settings
                .keys()
                .any(|key| self.settings.contains(key))
    }
}

/// The saves that need a mod that a change turns off, removes or pauses
/// (plan section 8.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavesNeed {
    /// The mods that the change turns off, removes or pauses and that saves
    /// need.
    pub mods: Vec<String>,
    /// How many saves need one of them.
    pub count: usize,
    /// The newest of those saves: its folder name and its name.
    pub newest_id: String,
    pub newest_name: String,
}

/// One plan, as `<kjk>/mods/pending/<id>.json` keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    /// `waiting`, `approved` or `rejected` as stored. [`status`] also
    /// tells `stale` and `expired`.
    pub status: Status,
    pub reason: Reason,
    /// When the plan was made, in seconds since the Unix epoch.
    pub created: u64,
    /// When the plan expires.
    pub expires: u64,
    /// The AI that made the plan, such as "Claude Code".
    pub actor: String,
    #[serde(default)]
    pub session: Option<String>,
    /// The profile that the plan changes.
    #[serde(default)]
    pub profile: Option<String>,
    /// The revision at which the plan was made.
    pub expect_rev: u64,
    pub commands: Vec<ModCommand>,
    #[serde(default)]
    pub target: Target,
    /// The sentences that the history shows for the commands.
    pub summary: String,
    pub touches: Touches,
    /// The content digest or library entry of each `add`, in order. When an
    /// archive changed before the approval, the plan is stale.
    #[serde(default)]
    pub adds: Vec<String>,
    /// What the change would do: the health and the issues added or solved,
    /// as the dry run answered them.
    #[serde(default)]
    pub predicted: Value,
    #[serde(default)]
    pub saves: Option<SavesNeed>,
    #[serde(default)]
    pub decided: Option<u64>,
    #[serde(default)]
    pub decided_by: Option<String>,
    /// The revision that the approval made.
    #[serde(default)]
    pub rev: Option<u64>,
}

/// A new plan ID, such as `p3f9a2c81d0e4`.
pub fn new_id() -> String {
    crate::store::new_id("p")
}

/// Writes `plan`.
pub fn write(paths: &Paths, plan: &Plan) -> Result<()> {
    let file = paths.plan(&plan.id);
    fsio::write_json(&file, plan).map_err(|error| Error::io(file.display(), error))
}

/// The plan `id`.
pub fn read(paths: &Paths, id: &str) -> Result<Plan> {
    let missing = || {
        Error::new(
            ErrorCode::PlanNotFound,
            own!("No plan has the ID {}.", crate::text::quote(id)),
        )
        .hints("kjk mod pending", call_hint("pending", &[]))
    };
    if !crate::slug::is_slug(id) {
        return Err(missing());
    }
    let file = paths.plan(id);
    fsio::read_json(&file)
        .map_err(|error| Error::io(file.display(), error))?
        .ok_or_else(missing)
}

/// Every plan on disk, oldest first.
pub fn list(paths: &Paths) -> Vec<Plan> {
    let mut plans: Vec<Plan> = std::fs::read_dir(paths.pending())
        .map(|dir| {
            dir.flatten()
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
                .filter_map(|entry| fsio::read_json::<Plan>(&entry.path()).ok().flatten())
                .collect()
        })
        .unwrap_or_else(|_| Vec::new());
    plans.sort_by(|a, b| (a.created, &a.id).cmp(&(b.created, &b.id)));
    plans
}

/// Whether a revision after `plan.expect_rev`, up to `rev`, changed what the
/// plan touches. A revision file that cannot be read counts as a change.
fn stale(paths: &Paths, plan: &Plan, rev: u64) -> bool {
    (plan.expect_rev + 1..=rev).any(|later| match Revision::read(paths, later) {
        Ok(revision) => plan.touches.overlaps(&revision),
        Err(_) => paths.revision(later).exists(),
    })
}

/// Where `plan` stands at revision `rev` and at the time `now`.
pub fn status(paths: &Paths, plan: &Plan, rev: u64, now: u64) -> Status {
    match plan.status {
        Status::Waiting if now >= plan.expires => Status::Expired,
        Status::Waiting if stale(paths, plan, rev) => Status::Stale,
        other => other,
    }
}

/// A plan as the answers and `live.json` show it.
#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub plan_id: String,
    pub status: Status,
    pub reason: Reason,
    pub created: u64,
    pub expires: u64,
    pub actor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub expect_rev: u64,
    /// What the change would do, as the dry run answered it.
    pub predicted: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saves_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<u64>,
    /// What stays when the player rejects the plan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
    /// The summary and the commands name archive files, install options
    /// and file names from mods. The saves have names that the game or an
    /// import wrote.
    pub untrusted_metadata: Value,
}

impl View {
    pub fn of(paths: &Paths, plan: Plan, rev: u64, now: u64) -> View {
        let status = status(paths, &plan, rev, now);
        let newest_save = plan.saves.as_ref().map(|saves| saves.newest_name.clone());
        View {
            note: adds_my_mod(paths, &plan.commands).then_some(FOLDER_STAYS),
            untrusted_metadata: untrusted::metadata([
                ("summary", plan.summary.clone().into()),
                ("commands", untrusted::json(&plan.commands)),
                ("newest_save", newest_save.into()),
            ]),
            plan_id: plan.id,
            status,
            reason: plan.reason,
            created: plan.created,
            expires: plan.expires,
            // Each front end cleans the actor before a plan is written.
            // Plans from before that change are cleaned here.
            actor: untrusted::clean(&plan.actor),
            session: plan.session.as_deref().map(untrusted::clean),
            profile: plan.profile,
            expect_rev: plan.expect_rev,
            predicted: plan.predicted,
            saves_count: plan.saves.map(|saves| saves.count),
            decided: plan.decided,
            decided_by: plan.decided_by.as_deref().map(untrusted::clean),
            rev: plan.rev,
        }
    }
}

/// What a plan that adds a mod in My mods says about the mod's folder.
pub const FOLDER_STAYS: &str = "The folder of the mod is in My mods already. The plan is only about the profile, so the folder stays when the player rejects the plan.";

/// Whether one of `commands` adds a mod in My mods to a profile.
fn adds_my_mod(paths: &Paths, commands: &[ModCommand]) -> bool {
    (commands.iter()).any(|command| match command {
        ModCommand::Add { path, .. } => Project::folder(paths, path).is_some(),
        _ => false,
    })
}

/// Every plan as the answers show it, oldest first.
pub fn views(paths: &Paths) -> Result<Vec<View>> {
    Ok(views_at(paths, State::read(paths)?.rev))
}

/// Every plan as it stands at revision `rev`, oldest first.
fn views_at(paths: &Paths, rev: u64) -> Vec<View> {
    let now = fsio::now();
    list(paths)
        .into_iter()
        .map(|plan| View::of(paths, plan, rev, now))
        .collect()
}

/// The plan `id` as the answers show it.
pub fn view(paths: &Paths, id: &str) -> Result<View> {
    let plan = read(paths, id)?;
    Ok(View::of(paths, plan, State::read(paths)?.rev, fsio::now()))
}

/// Marks the plan `id` as rejected. Only the player may reject a plan. A
/// stale or expired plan can be rejected too, which dismisses it.
pub fn reject(paths: &Paths, id: &str, caller: Caller, by: &str) -> Result<View> {
    access::only_person(caller, access::ONLY_YOU_DECIDE)?;
    let _lock = crate::store::lock(paths)?;
    let mut plan = read(paths, id)?;
    if matches!(plan.status, Status::Approved | Status::Rejected) {
        return Err(Error::bad(own!(
            "The plan {id} is {} already.",
            plan.status.as_str()
        )));
    }
    plan.status = Status::Rejected;
    plan.decided = Some(fsio::now());
    plan.decided_by = Some(untrusted::clean(by));
    write(paths, &plan)?;
    live::write_locked(paths)?;
    view(paths, id)
}

/// Deletes the plans that were decided or expired more than [`KEEP`]
/// seconds ago.
pub fn prune(paths: &Paths, now: u64) {
    for plan in list(paths) {
        let ended = plan.decided.unwrap_or(plan.expires);
        let open = plan.status == Status::Waiting && now < plan.expires;
        if !open && now.saturating_sub(ended) > KEEP {
            let _ = fsio::remove_file(&paths.plan(&plan.id));
        }
    }
}

/// The few fields of a save's `meta.json` that the save check reads.
#[derive(Deserialize)]
struct SaveMeta {
    #[serde(default)]
    name: String,
    #[serde(default)]
    saved: u64,
    #[serde(default)]
    game: Option<String>,
    #[serde(default)]
    profile_layers: Vec<SaveLayer>,
    /// The mods of a save made before kjk wrote `profile_layers`.
    #[serde(default)]
    mods: Vec<SaveMod>,
}

#[derive(Deserialize)]
struct SaveLayer {
    name: String,
    #[serde(default)]
    fingerprint: String,
}

#[derive(Deserialize)]
struct SaveMod {
    id: String,
    #[serde(default)]
    digest: String,
}

impl SaveMeta {
    /// Whether the save needs the mod `name`. A save made before kjk wrote
    /// `profile_layers` names its mods in `mods`, and there a mod with a
    /// digest is one that can break a save.
    fn needs(&self, name: &str) -> bool {
        if self.profile_layers.is_empty() {
            (self.mods.iter()).any(|one| one.id == name && !one.digest.is_empty())
        } else {
            (self.profile_layers.iter())
                .any(|layer| layer.name == name && !layer.fingerprint.is_empty())
        }
    }
}

/// The saves in the saves folder `root` that need one of the mods in `gone`,
/// a list of games and mod names. A save needs a mod when the save is of
/// that game and its `profile_layers` list the mod with a fingerprint. Only
/// mods that can break a save have a fingerprint, so a mod with only
/// textures, models or sounds never counts (plan section 8.5). The saves
/// crate writes a save into a folder whose name starts with a dot and then
/// renames it, so those folders are skipped.
pub fn saves_needing(root: &Path, gone: &[(Game, String)]) -> Option<SavesNeed> {
    if gone.is_empty() {
        return None;
    }
    let mut needed = BTreeSet::new();
    let mut count = 0;
    let mut newest: Option<(u64, String, String)> = None;
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(Some(meta)) = fsio::read_json::<SaveMeta>(&entry.path().join("meta.json")) else {
            continue;
        };
        let game = meta.game.as_deref().and_then(Game::from_key);
        let uses: Vec<&String> = gone
            .iter()
            .filter(|(of, name)| game == Some(*of) && meta.needs(name))
            .map(|(_, name)| name)
            .collect();
        if uses.is_empty() {
            continue;
        }
        needed.extend(uses.into_iter().cloned());
        count += 1;
        let id = entry.file_name().to_string_lossy().into_owned();
        if newest
            .as_ref()
            .is_none_or(|(saved, _, _)| meta.saved > *saved)
        {
            newest = Some((meta.saved, id, meta.name));
        }
    }
    let (_, newest_id, newest_name) = newest?;
    Some(SavesNeed {
        mods: needed.into_iter().collect(),
        count,
        newest_id,
        newest_name,
    })
}

/// The part of a reply that says that a change waits as a plan.
#[derive(Clone, Debug, Serialize)]
pub struct Waiting {
    /// Always `pending`.
    pub status: &'static str,
    pub plan_id: String,
    pub reason: Reason,
    /// The revision that the plan belongs to.
    pub expect_rev: u64,
    /// Whether the launcher is open, so that the player sees the plan.
    pub launcher_open: bool,
    /// One sentence for the player, in kjk's own words.
    pub message: Words,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saves_count: Option<usize>,
}

impl Waiting {
    pub fn of(paths: &Paths, plan: &Plan) -> Waiting {
        let launcher_open = live::launcher_open(paths);
        let why = match (&plan.reason, &plan.saves) {
            (Reason::SavesNeedMod, Some(saves)) => {
                let (some, need) = match saves.count {
                    1 => ("save", "needs"),
                    _ => ("saves", "need"),
                };
                // The AI reads this sentence, so it names only mods whose
                // names can be nothing else.
                let names = match saves.mods.iter().all(|name| untrusted::plain(name)) {
                    true => saves.mods.join(" and "),
                    false => "the mods that the change takes away".to_string(),
                };
                own!("{} {some} {need} {names}", saves.count; &names)
            }
            _ => "You asked to approve AI changes first".into(),
        };
        let message = why.then(own!(
            ", so the change waits for your approval on the launcher's Mods page or with kjk mod approve {} --actor You.",
            plan.id
        ));
        Waiting {
            status: "pending",
            plan_id: plan.id.clone(),
            reason: plan.reason,
            expect_rev: plan.expect_rev,
            launcher_open,
            message,
            saves_count: plan.saves.as_ref().map(|saves| saves.count),
        }
    }
}

/// The JSON of the plans as they stand at revision `rev`, for `live.json`.
pub fn live_list(paths: &Paths, rev: u64) -> Vec<Value> {
    views_at(paths, rev)
        .into_iter()
        .map(|view| json!(view))
        .collect()
}
