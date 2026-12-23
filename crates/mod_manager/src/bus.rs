//! The command bus (plan section 5.1, part 3). Each change is a
//! [`ModCommand`]. [`Service::apply`] applies a [`Request`] of one or more
//! commands as one revision: either every command applies, or none does.
//! It takes the advisory lock, checks the expected revision, writes the
//! changed profiles and settings, records the revision in the history, and
//! rewrites `live.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use vfs::Game;
use vfs::profile::{IgnoredIssue, LayerKind, ManagerGroup, OrderRule, Profile, ProfileLayer};

use crate::access::{Access, Caller, Mode};
use crate::export::ProfileExport;
use crate::import::{self, Limits, Progress};
use crate::issues::{self, Health, Issue};
use crate::library::{self, Entry, Prepared};
use crate::mcp::call_hint;
use crate::patch::{self, NewPatch};
use crate::pending::{self, Plan, Reason, Touches};
use crate::projects::Project;
use crate::store::{self, Change, Revision, State};
use crate::{Error, ErrorCode, Paths, Result, folders, fsio, live, scan, untrusted};

/// Where `move` puts a mod.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Just before the named mod, so that the named mod wins over it.
    Before(String),
    /// Just after the named mod, so that it wins over the named mod.
    After(String),
    /// First among the mods, so that every other mod wins over it.
    Top,
    /// Last, so that it wins over every other mod.
    Bottom,
}

/// Where `add` puts a new mod.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum At {
    /// The place that kjk suggests. Until Sort exists (milestone M5), that is
    /// the end of the list.
    #[default]
    Suggested,
    /// The end of the list.
    End,
}

/// A foundation of the game that `foundation` switches on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Jedi Academy's assets (`jedi_academy`).
    Ja,
    /// The game folder's Override folder.
    Override,
    /// The Steam Workshop items.
    Workshop,
}

/// One change to the player's mods (plan section 9.2). In JSON the `cmd`
/// key names the command, such as `{"cmd": "enable", "name": "tslrcm"}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ModCommand {
    /// Adds the archive or folder `path` to the library and to the profile.
    /// `path` may also name a library entry (`<id>` or `<id>@<version>`), or
    /// a mod in My mods. The profile uses a mod in My mods where it is, and
    /// the library gets no copy of it.
    /// When the profile already has a mod with the same ID, the mod is
    /// updated in place and keeps its position and options.
    Add {
        path: PathBuf,
        /// The install option of a TSLPatcher mod.
        #[serde(default)]
        option: Option<String>,
        /// Adds the mod turned off.
        #[serde(default)]
        off: bool,
        #[serde(default)]
        at: At,
    },
    Enable {
        name: String,
    },
    Disable {
        name: String,
    },
    Move {
        name: String,
        to: Place,
    },
    /// Sets an option of a mod. M1 knows one key, `namespace`, which is the
    /// install option of a TSLPatcher mod.
    Option {
        name: String,
        key: String,
        value: String,
    },
    /// Removes a mod from the profile. Its files stay in the library.
    Remove {
        name: String,
    },
    Pin {
        name: String,
    },
    Unpin {
        name: String,
    },
    /// Makes the mod's copy of `file` win, by hiding the copies of the mods
    /// after it.
    Prefer {
        name: String,
        file: String,
    },
    /// Keeps the mod `then` after the mod `first`. It saves an order rule, so
    /// that sorting never swaps the two mods, and it ignores the warnings
    /// that `then` replaces files of `first`. The warnings come back when
    /// either mod changes.
    Keep {
        first: String,
        then: String,
    },
    /// Makes a small mod in My mods with chosen values, for two mods that set
    /// the same fields of records to different values (`M201`). `take` names
    /// for each field the mod whose value the patch has
    /// ([`crate::patch::view`] lists the fields). The patch loads after both
    /// mods, and it is on. When the profile has a patch of the two mods
    /// already, the new one keeps its other choices and takes its place.
    Patch {
        mods: [String; 2],
        #[serde(default)]
        take: BTreeMap<String, String>,
        /// Makes the patch that the profile has again, with the same choices
        /// and the values that the two mods have now.
        #[serde(default)]
        again: bool,
    },
    /// Ignores the warning `code` (`M2xx`) for `mods` until any of those
    /// mods changes. Stored in `[manager]`, so it never changes the profile
    /// digest.
    Ignore {
        code: String,
        mods: Vec<String>,
    },
    /// Stops ignoring the warning `code` for `mods`. Also clears entries
    /// made by `keep`.
    Unignore {
        code: String,
        mods: Vec<String>,
    },
    Foundation {
        part: Part,
        on: bool,
    },
    /// Chooses the combat mode of the profile (`combat_mode`): `ja`,
    /// `advanced`, `classic` or the ID of a mod that adds a mode. Without a
    /// `mode`, the profile has none, and the game plays the mode of
    /// `settings.json`.
    CombatMode {
        #[serde(default)]
        mode: Option<String>,
    },
    /// Turns the Steam Workshop item with the ID `item` on or off.
    WorkshopItem {
        item: String,
        on: bool,
    },
    /// Moves the Steam Workshop item with the ID `item` in the order in
    /// which the items load. `to` names another item by its ID.
    WorkshopMove {
        item: String,
        to: Place,
    },
    /// Makes an empty group of mods for the launcher's list (plan section
    /// 8.4). Groups live in the profile's `[manager]` table, so they never
    /// change what the game loads.
    GroupNew {
        name: String,
    },
    /// Gives the group `name` the new name `to`.
    GroupRename {
        name: String,
        to: String,
    },
    /// Removes the group `name`. Its mods stay in the profile, in no group.
    GroupRemove {
        name: String,
    },
    /// Puts the mods `mods` into the group `name`. A mod that was in another
    /// group leaves that group.
    GroupAdd {
        name: String,
        mods: Vec<String>,
    },
    /// Takes the mods `mods` out of their groups.
    Ungroup {
        mods: Vec<String>,
    },
    /// Turns the playthrough lock on or off. Only a person may turn it off.
    Lock {
        on: bool,
    },
    /// Makes a profile for `game` (`k1` or `tsl`). It loads what the game
    /// loads without mods, or a copy of the profile `from`.
    ProfileNew {
        name: String,
        game: String,
        #[serde(default)]
        from: Option<String>,
    },
    ProfileCopy {
        from: String,
        name: String,
    },
    /// Makes the profile `slug` the active profile of its game.
    ProfileUse {
        slug: String,
    },
    /// Changes the profile's name. Its slug stays the same.
    ProfileRename {
        slug: String,
        name: String,
    },
    /// Deletes the profile. The history keeps its text, so `undo` brings it
    /// back.
    ProfileDelete {
        slug: String,
    },
    /// Imports a `.kjkprofile` file as a new profile. Missing mods keep
    /// placeholder paths so kjk pauses them with `M109`.
    ProfileImport {
        path: PathBuf,
        #[serde(default)]
        name: Option<String>,
    },
    /// Deletes a mod's files from the library. Only a person may run it, and
    /// no profile may use the mod.
    LibraryDelete {
        key: String,
    },
    /// Takes back the newest change that is not taken back yet.
    Undo,
    /// Applies the newest taken-back change again.
    Redo,
    /// Puts every profile back as it was at revision `rev`.
    Restore {
        rev: u64,
    },
}

impl ModCommand {
    /// Whether the command changes the history stacks itself.
    fn is_history(&self) -> bool {
        matches!(
            self,
            ModCommand::Undo | ModCommand::Redo | ModCommand::Restore { .. }
        )
    }
}

/// The profile that a request is about: `profile`, or else the active
/// profile of `game`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    #[serde(default)]
    pub profile: Option<String>,
    /// The game key, `k1` or `tsl`.
    #[serde(default)]
    pub game: Option<String>,
}

/// A request to change the mods: one or more commands that apply as one
/// revision.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub commands: Vec<ModCommand>,
    #[serde(flatten)]
    pub target: Target,
    /// Who makes the change, such as `You`, `Command line` or `Claude Code`.
    #[serde(default)]
    pub actor: Option<String>,
    /// The revision that the sender last saw. When the mods changed since,
    /// the request is refused with `REV_CONFLICT`.
    #[serde(default)]
    pub expect_rev: Option<u64>,
    /// Answers what would change, and writes nothing.
    #[serde(default)]
    pub dry_run: bool,
    /// Who sent the request. Only the service's caller sets it, never the
    /// request's JSON. It is an AI unless the caller says otherwise.
    #[serde(skip)]
    pub caller: Caller,
    /// The AI's session, such as one MCP connection. When an AI's request
    /// has none, the command-line session of its actor is used
    /// ([`store::cli_session`]).
    #[serde(skip)]
    pub session: Option<String>,
}

/// The answer to a request (plan section 9.2).
#[derive(Clone, Debug, Serialize)]
pub struct Reply {
    pub ok: bool,
    /// Whether anything changed. A command that asks for the state that
    /// already is answers `false`.
    pub changed: bool,
    /// The newest revision after the request.
    pub rev: u64,
    /// Whether the change waits for the next start, because kjk is running
    /// with a changed profile.
    pub applies_on_next_start: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// The profile the request was about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<Health>,
    pub issues_added: Vec<Issue>,
    pub issues_solved: Vec<Issue>,
    /// The mods that are on and that kjk pauses because of the change, such
    /// as the mods that wait while Jedi Academy is off.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pauses: Vec<String>,
    /// The mods that kjk paused before the change and that load after it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub resumes: Vec<String>,
    /// The mods of the profile whose missing files the change puts back into
    /// the library, when it changes nothing else. Such a change makes no
    /// revision.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub restored: Vec<String>,
    /// One answer per command, such as the slug of a new profile.
    pub results: Vec<Value>,
    /// The AI session that the change belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// When the change waits for the player's approval: `status`
    /// (`pending`), `plan_id`, `expect_rev`, `launcher_open` and why.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub pending: Option<pending::Waiting>,
    /// The copies of the added archives in `<kjk>/mods/downloads`, when the
    /// player turned on keeping them ([`crate::folders::keep_download`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloads: Option<KeptDownloads>,
    /// The archives that the change added. kjk keeps a copy of each after
    /// the change, without the lock.
    #[serde(skip)]
    archives: Vec<PathBuf>,
}

/// How many copies of the added archives kjk kept, and how many it could
/// not keep, such as on a full disk. The change applies either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct KeptDownloads {
    pub kept: usize,
    pub failed: usize,
}

/// The default actor of a request without one.
pub const DEFAULT_ACTOR: &str = "Command line";

/// The actor of a command that an AI coding tool runs without a name.
pub const UNNAMED_AI: &str = "An AI";

/// The actor of a command without a name.
pub fn unnamed(in_ai_tool: bool) -> &'static str {
    if in_ai_tool {
        UNNAMED_AI
    } else {
        DEFAULT_ACTOR
    }
}

/// The mod service on the kjk folder `paths`.
#[derive(Clone, Debug)]
pub struct Service {
    pub paths: Paths,
    /// Whether an AI coding tool runs this program
    /// ([`crate::access::in_ai_tool`]). `kjk mod serve` then refuses a
    /// client that says it is the launcher.
    pub in_ai_tool: bool,
}

impl Service {
    pub fn new(paths: Paths) -> Service {
        Service {
            paths,
            in_ai_tool: false,
        }
    }

    /// Applies `request` as one revision. `progress` hears about long work,
    /// such as unpacking an archive.
    pub fn apply(&self, request: &Request, progress: &mut dyn FnMut(Progress)) -> Result<Reply> {
        self.apply_as(request, None, progress)
    }

    /// Applies `request`, which approves the plan `approving` when it is
    /// given.
    fn apply_as(
        &self,
        request: &Request,
        approving: Option<&str>,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Reply> {
        let mut reply = self
            .apply_inner(request, approving, progress)
            .map_err(|error| error.at_rev(State::read(&self.paths).map(|state| state.rev).ok()))?;
        let mut downloads = KeptDownloads::default();
        for archive in std::mem::take(&mut reply.archives) {
            match crate::folders::keep_download(&self.paths, &archive) {
                Ok(Some(_)) => downloads.kept += 1,
                Ok(None) => {}
                Err(_) => downloads.failed += 1,
            }
        }
        if downloads != KeptDownloads::default() {
            reply.downloads = Some(downloads);
        }
        Ok(reply)
    }

    fn apply_inner(
        &self,
        request: &Request,
        approving: Option<&str>,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Reply> {
        if request.commands.is_empty() {
            return Err(Error::bad("the request has no commands"));
        }
        if request.commands.len() > 1 && request.commands.iter().any(ModCommand::is_history) {
            return Err(Error::bad("undo, redo and restore must be sent alone"));
        }
        // The limits of plan section 9.5. An approved plan passed them when
        // the AI made it, and the player decided since.
        let ai = request.caller == Caller::Ai;
        crate::access::check_person_only(&request.commands, request.caller)?;
        let access = Access::read(&self.paths)?;
        if ai && approving.is_none() && !request.dry_run {
            access.allows_ai_changes()?;
        }
        // An AI's files are checked again when the player approves its plan,
        // because a file can change in the meantime.
        let commands = if ai {
            self.contain(&request.commands)?
        } else {
            request.commands.clone()
        };
        // Unpacking and copying a mod can take minutes, so it happens before
        // the lock is taken. The copy waits in a staging folder, and it moves
        // into the library only when the whole request applies.
        let mut adding = Vec::new();
        let mut imports = Vec::new();
        let mut adds = Vec::new();
        for cmd in &commands {
            match cmd {
                ModCommand::Add { path, .. } => {
                    let entry = self.library_entry(path, ai, progress)?;
                    adds.push(entry.stamp());
                    adding.push(entry);
                }
                ModCommand::ProfileImport { path, .. } => {
                    let export = crate::export::read_export(&self.file(path, ai)?)?;
                    adds.push(export.stamp.clone());
                    imports.push(export);
                }
                _ => {}
            }
        }
        // The archives that kjk unpacked, of which it keeps a copy when the
        // player turned that on. A folder and a `.kjkmod` are no such
        // archive, because the library keeps a `.kjkmod` whole.
        let archives: Vec<PathBuf> = (adding.iter())
            .filter_map(|adding| match adding {
                Adding::Files(prepared) if prepared.found.is_staged() => {
                    Some(prepared.found.source.clone())
                }
                _ => None,
            })
            .collect();
        let _lock = store::lock(&self.paths)?;
        let state = State::read(&self.paths)?;
        if let Some(expected) = request.expect_rev.filter(|expected| *expected != state.rev) {
            return Err(Error::new(
                ErrorCode::RevConflict,
                format!(
                    "the mods changed since revision {expected}. The newest revision is {}.",
                    state.rev
                ),
            )
            .hints(
                "read the changes with kjk mod history, and send the request again",
                format!(
                    "{}, then send this call again with \"expect_rev\": {}",
                    call_hint("history", &[]),
                    state.rev
                ),
            ));
        }
        let now = fsio::now();
        let plan = match approving {
            Some(id) => Some(self.approvable(id, &state, now, &adds)?),
            None => None,
        };
        // Every front end passes on the actor that its client sent, so the
        // service cleans it once for all of them.
        let actor = untrusted::clean(request.actor.as_deref().unwrap_or(DEFAULT_ACTOR));
        let session = match (&plan, ai) {
            (Some(plan), _) => plan.session.clone(),
            (None, true) => Some(
                (request.session.clone())
                    .unwrap_or_else(|| store::cli_session(&self.paths, &actor, now)),
            ),
            (None, false) => None,
        };
        // Each added mod's library entry: one that has the same content, or
        // a new one that `library::commit` makes below.
        let mut added = Vec::new();
        let mut new_entries: Vec<(Prepared, Entry)> = Vec::new();
        for adding in adding {
            match adding {
                Adding::Project(project) => added.push(Added::Project(project)),
                Adding::Library(entry) => added.push(Added::Library(entry, true)),
                Adding::Files(prepared) => {
                    let queued: Vec<Entry> =
                        new_entries.iter().map(|(_, entry)| entry.clone()).collect();
                    let (entry, had) = library::place(&self.paths, &prepared, &queued)?;
                    added.push(Added::Library(entry.clone(), had));
                    if !had {
                        new_entries.push((prepared, entry));
                    }
                }
            }
        }
        // A new entry's files are still in staging while kjk checks the
        // profiles, so the check reads them there.
        let mut staged: Vec<(PathBuf, PathBuf)> = new_entries
            .iter()
            .filter_map(|(prepared, entry)| {
                let content = self.paths.relative_to_profiles(&entry.content(&self.paths));
                Some((content, prepared.staged_content(entry)?))
            })
            .collect();
        let mut work = Work::new(&self.paths, &request.target)?;
        let target_before = work.target().ok();
        // A mod whose files are missing from the library counts as missing
        // before the change, although the change adds its files again.
        let before = target_before
            .as_deref()
            .map(|slug| work.look(slug, &[]))
            .unwrap_or_else(Look::default);
        let active_before = active_slugs(&work.settings);
        let mut results = Vec::new();
        let mut added = added.into_iter();
        let mut imports = imports.into_iter();
        for cmd in &commands {
            results.push(work.dispatch(cmd, &mut added, &mut imports, &state)?);
        }
        staged.extend(work.patches.iter().map(|patch| patch.staged(&self.paths)));
        adds.extend(work.patches.iter().map(NewPatch::stamp));
        if let Some(plan) = plan.as_ref().filter(|plan| plan.adds != adds) {
            return Err(refused(
                &plan.id,
                "one of the mods changed the values of its patch after the AI made the plan",
            ));
        }
        let (profiles, settings) = work.changes()?;
        let target = work.target().ok().filter(|slug| work.exists(slug));
        // The plan's touches make it stale when its profile changes. The
        // check here also covers a plan from before those touches.
        if let Some(plan) = &plan
            && plan.profile != target
        {
            return Err(refused(
                &plan.id,
                "the active profile changed after the AI made the plan",
            ));
        }
        let (after, health) = match target.as_deref() {
            Some(slug) => {
                let after = work.look(slug, &staged);
                let health = after.health.clone();
                (after, Some(health))
            }
            None => (Look::default(), None),
        };
        let ((issues_added, issues_solved), pauses, resumes) = if target == target_before {
            (
                diff_issues(&before.issues, &after.issues),
                after.paused_only_in(&after, &before),
                after.paused_only_in(&before, &after),
            )
        } else {
            ((after.issues.clone(), Vec::new()), Vec::new(), Vec::new())
        };
        // Adding a mod again can change its missing files alone, because the
        // profile names them already.
        let restored: Vec<String> = match target.as_deref() {
            Some(slug) if profiles.is_empty() && settings.is_empty() => {
                let profile = work.profile(slug)?;
                (profile.layers.iter())
                    .filter(|layer| {
                        staged
                            .iter()
                            .any(|(content, _)| layer.path.as_ref() == Some(content))
                    })
                    .map(|layer| layer.name.clone())
                    .collect()
            }
            _ => Vec::new(),
        };
        // The running game plays the profiles that were active when it
        // started. A change to one of them, or a change of the active
        // profile, waits for the next start.
        let running = live::running(&self.paths);
        let active: BTreeSet<String> = active_before
            .union(&active_slugs(&work.settings))
            .cloned()
            .collect();
        // The library is the same for every profile, so its new files can
        // bring back a mod in a profile that the change does not touch.
        let brought_back = self.brought_back(&staged);
        let mut reply = Reply {
            ok: true,
            changed: !profiles.is_empty()
                || !settings.is_empty()
                || !work.library_deletes.is_empty()
                || !restored.is_empty(),
            rev: state.rev,
            applies_on_next_start: running
                && (!settings.is_empty()
                    || (profiles.keys().chain(brought_back.keys()))
                        .any(|slug| active.contains(slug))),
            dry_run: request.dry_run,
            health,
            profile: target,
            issues_added,
            issues_solved,
            pauses,
            resumes,
            restored,
            results,
            session: session.clone(),
            pending: None,
            downloads: None,
            archives: Vec::new(),
        };
        // Only the player outside an AI coding tool may change or unlock a
        // locked profile, or bring back a mod in it.
        if request.caller != Caller::Person {
            let changed = (profiles.iter())
                .filter_map(|(slug, change)| Some((slug, parsed(&change.before)?)));
            let brought = (brought_back.iter()).map(|(slug, profile)| (slug, profile.clone()));
            for (slug, profile) in changed.chain(brought) {
                let locked = profile.manager.locked;
                if locked && request.caller == Caller::PersonInAiTool {
                    return Err(crate::access::in_ai_tool_refusal());
                }
                if locked {
                    return Err(Error::new(
                        ErrorCode::ProfileLocked,
                        format!(
                            "The profile {slug} is locked for a playthrough, so only you can change it or unlock it, in the launcher or with kjk profile unlock --profile {slug} --actor You in a terminal."
                        ),
                    )
                    .hint("ask the player to change it, or to unlock it"));
                }
            }
        }
        if request.dry_run || !reply.changed {
            // When the plan's change is in place already, approving it
            // changes nothing, and the plan counts as approved.
            if let Some(plan) = plan
                && !request.dry_run
            {
                self.decide(plan, state.rev, now)?;
                live::write_locked(&self.paths)?;
            }
            return Ok(reply);
        }
        // An AI's change waits for the player in "Ask first" mode, and in
        // "Allow" mode when it turns off or pauses a mod that saves need.
        if ai && approving.is_none() {
            let saves = self.saves_needing(&profiles, &brought_back, &active_before, &staged);
            let reason = match (access.mode, &saves) {
                (Mode::Ask, _) => Some(Reason::AskFirst),
                (_, Some(_)) => Some(Reason::SavesNeedMod),
                _ => None,
            };
            if let Some(reason) = reason {
                let plan = Plan {
                    id: pending::new_id(),
                    status: pending::Status::Waiting,
                    reason,
                    created: now,
                    expires: now + pending::LIFETIME,
                    actor,
                    session,
                    profile: reply.profile.clone(),
                    expect_rev: state.rev,
                    summary: summary(&commands),
                    // Every profile that the change read or that gets a mod
                    // back, and every settings key that named its profile, so
                    // that a later change to any of them makes the plan
                    // stale.
                    touches: Touches {
                        profiles: (work.disk.keys())
                            .chain(profiles.keys())
                            .chain(brought_back.keys())
                            .cloned()
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect(),
                        settings: (settings.keys().cloned().chain(work.target_keys()))
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect(),
                        history: commands.iter().any(ModCommand::is_history),
                    },
                    commands,
                    target: request.target.clone(),
                    adds,
                    predicted: json!({
                        "health": reply.health,
                        "issues_added": reply.issues_added,
                        "issues_solved": reply.issues_solved,
                        "pauses": reply.pauses,
                        "resumes": reply.resumes,
                    }),
                    saves,
                    decided: None,
                    decided_by: None,
                    rev: None,
                };
                pending::write(&self.paths, &plan)?;
                live::write_locked(&self.paths)?;
                reply.changed = false;
                reply.pending = Some(pending::Waiting::of(&self.paths, &plan));
                return Ok(reply);
            }
        }
        // The new library entries come first, so that no profile ever names
        // a folder that is not there. They are taken back when the revision
        // cannot be written.
        let mut stored = Vec::new();
        for (prepared, entry) in new_entries {
            if let Err(error) = library::commit(&self.paths, prepared, &entry) {
                remove_entries(&self.paths, &stored);
                return Err(error);
            }
            stored.push(entry);
        }
        let mut kept: Vec<&NewPatch> = Vec::new();
        let take_back = |kept: &[&NewPatch]| {
            remove_entries(&self.paths, &stored);
            for patch in kept {
                patch.take_back();
            }
        };
        for patch in &work.patches {
            if let Err(error) = patch.keep() {
                take_back(&kept);
                return Err(error);
            }
            kept.push(patch);
        }
        if !profiles.is_empty() || !settings.is_empty() {
            let who = Who {
                actor,
                ai,
                session,
                plan: plan.as_ref().map(|plan| plan.id.clone()),
                approved_by: plan.as_ref().map(|_| crate::access::PERSON.to_string()),
            };
            match self.commit(&commands, who, &state, &work, profiles, settings) {
                Ok(rev) => reply.rev = rev,
                Err(error) => {
                    take_back(&kept);
                    return Err(error);
                }
            }
        }
        if let Some(plan) = plan {
            self.decide(plan, reply.rev, now)?;
        }
        // A deleted library entry cannot come back, so the deletes come
        // last, after the revision is written.
        for key in &work.library_deletes {
            library::delete(&self.paths, key)?;
        }
        pending::prune(&self.paths, now);
        live::write_locked(&self.paths)?;
        reply.archives = archives;
        Ok(reply)
    }

    /// `commands` with each file that an AI names checked and resolved
    /// (plan section 9.5). An `add` of one plain name, such as `tslrcm` or
    /// `tslrcm@1.8.6`, names a library entry ([`bare_name`]). Any other
    /// `add` names a file, which must lie in the Downloads folder,
    /// `<kjk>/mods` or My mods, whether it exists or not. The commands keep
    /// the path that the check resolved, so a saved plan names the same
    /// file from any folder.
    fn contain(&self, commands: &[ModCommand]) -> Result<Vec<ModCommand>> {
        let mut checked = commands.to_vec();
        for cmd in &mut checked {
            match cmd {
                ModCommand::Add { path, .. } if !bare_name(path) => {
                    *path = self.check_ai_path(path)?;
                }
                ModCommand::ProfileImport { path, .. } => {
                    *path = self.check_ai_path(path)?;
                }
                _ => {}
            }
        }
        Ok(checked)
    }

    /// `path` resolved, when an AI may name it (plan section 9.5): inside
    /// the Downloads folder, `<kjk>/mods` or "My mods". Refused with
    /// `PATH_DENIED` otherwise.
    pub fn check_ai_path(&self, path: &Path) -> Result<PathBuf> {
        agent_guard::check_mod_path(path, &self.paths.ai_folders()).map_err(|message| {
            Error::new(ErrorCode::PathDenied, message)
                .hint("ask the player to move the file into the Downloads folder")
        })
    }

    /// `path` resolved, when an AI may write there: inside the Downloads
    /// folder or "My mods". An AI may read `<kjk>/mods` but not write to it,
    /// because the library and the rules for AIs are there. Refused with
    /// `PATH_DENIED` otherwise.
    pub fn check_ai_target(&self, path: &Path) -> Result<PathBuf> {
        let folders = agent_guard::ModFolders {
            mods: None,
            ..self.paths.ai_folders()
        };
        agent_guard::check_mod_path(path, &folders).map_err(|_| {
            let message = format!(
                "An AI may write only in My mods and in the Downloads folder, and {} is elsewhere.",
                path.display()
            );
            Error::new(ErrorCode::PathDenied, message)
                .hint("give the name of a mod in My mods, or a folder inside one of the two")
        })
    }

    /// The commands in the batch file `path`, for `kjk mod batch --file`
    /// and `kjk mod plan --file`. An AI's batch file must lie in the same
    /// folders as the files of `add` ([`Self::check_ai_path`]). kjk checks
    /// it because an error quotes the line that kjk could not read.
    pub fn batch_file(&self, path: &Path, caller: Caller) -> Result<Vec<ModCommand>> {
        let path = if caller == Caller::Ai {
            self.check_ai_path(path)?
        } else {
            path.to_path_buf()
        };
        let text =
            std::fs::read_to_string(&path).map_err(|error| Error::io(path.display(), error))?;
        crate::text::parse_batch(text.lines())
    }

    /// The profiles on disk with a mod that is on and waits for files that
    /// the change adds to the library. `staged` is as in [`Work::look`].
    /// kjk starts to load such a mod again, although its profile stays the
    /// same.
    fn brought_back(&self, staged: &[(PathBuf, PathBuf)]) -> BTreeMap<String, Profile> {
        if staged.is_empty() {
            return BTreeMap::new();
        }
        (store::profile_slugs(&self.paths).into_iter())
            .filter_map(|slug| {
                let profile = store::read_profile(&self.paths, &slug).ok()?;
                Some((slug, profile))
            })
            .filter(|(_, profile)| {
                (profile.layers.iter())
                    .filter(|layer| layer.enabled)
                    .any(|layer| {
                        (staged.iter()).any(|(content, _)| layer.path.as_ref() == Some(content))
                    })
            })
            .collect()
    }

    /// The saves that need a mod that the change turns off, removes or
    /// pauses in an active profile (plan section 8.5). A mod in
    /// `brought_back` ([`Self::brought_back`]) can pause another mod, because
    /// the files of the first mod were missing before the change. `staged`
    /// is as in [`Work::look`].
    fn saves_needing(
        &self,
        profiles: &BTreeMap<String, Change>,
        brought_back: &BTreeMap<String, Profile>,
        active_before: &BTreeSet<String>,
        staged: &[(PathBuf, PathBuf)],
    ) -> Option<pending::SavesNeed> {
        let paused = |profile: &Profile, staged| {
            let found = issues::offline(&with_staged(profile, staged), &self.paths);
            Look::of(profile, found, Health::default()).paused
        };
        let changed = (profiles.iter()).filter_map(|(slug, change)| {
            Some((slug, parsed(&change.before)?, parsed(&change.after)))
        });
        let brought = (brought_back.iter())
            .filter(|(slug, _)| !profiles.contains_key(*slug))
            .map(|(slug, profile)| (slug, profile.clone(), Some(profile.clone())));
        let mut gone = Vec::new();
        for (_, before, after) in
            (changed.chain(brought)).filter(|(slug, ..)| active_before.contains(*slug))
        {
            // The mods that are on after the change, and those that the
            // change pauses.
            let (on, pauses) = match after {
                Some(after) => (
                    (after.layers.iter().filter(|layer| layer.enabled))
                        .map(|layer| layer.name.clone())
                        .collect(),
                    paused(&after, staged)
                        .difference(&paused(&before, &[]))
                        .cloned()
                        .collect(),
                ),
                None => (BTreeSet::new(), BTreeSet::new()),
            };
            for layer in
                (before.layers.iter()).filter(|layer| layer.enabled && !layer.kind.is_foundation())
            {
                if !on.contains(&layer.name) || pauses.contains(&layer.name) {
                    gone.push((before.game, layer.name.clone()));
                }
            }
        }
        pending::saves_needing(&self.paths.saves, &gone)
    }

    /// Refuses `plan` unless it still waits at revision `rev` and at `now`.
    fn waiting(&self, plan: &Plan, rev: u64, now: u64) -> Result<()> {
        match pending::status(&self.paths, plan, rev, now) {
            pending::Status::Waiting => Ok(()),
            pending::Status::Stale => Err(refused(
                &plan.id,
                "the profile changed after the AI made the plan, and it is stale",
            )),
            pending::Status::Expired => Err(refused(&plan.id, "it expired")),
            other => Err(refused(
                &plan.id,
                &format!("it is {} already", other.as_str()),
            )),
        }
    }

    /// The plan `id`, when it still waits and its archives did not change.
    fn approvable(&self, id: &str, state: &State, now: u64, adds: &[String]) -> Result<Plan> {
        let plan = pending::read(&self.paths, id)?;
        self.waiting(&plan, state.rev, now)?;
        // The stamps of the patches come later, when kjk has made them again.
        if !plan.adds.starts_with(adds) {
            return Err(refused(
                id,
                "an archive that it adds changed after the AI made the plan",
            ));
        }
        Ok(plan)
    }

    /// Marks `plan` as approved at revision `rev`.
    fn decide(&self, mut plan: Plan, rev: u64, now: u64) -> Result<()> {
        plan.status = pending::Status::Approved;
        plan.decided = Some(now);
        plan.decided_by = Some(crate::access::PERSON.to_string());
        plan.rev = Some(rev);
        pending::write(&self.paths, &plan)
    }

    /// Approves the plan `id` and applies its change as one revision. The
    /// revision keeps the AI's actor and session, and it records that the
    /// player approved it. Only the player may approve a plan.
    pub fn approve(
        &self,
        id: &str,
        caller: Caller,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Reply> {
        crate::access::only_person(caller, crate::access::ONLY_YOU_DECIDE)?;
        let plan = pending::read(&self.paths, id)?;
        // A plan that no longer waits is refused before its archives are
        // unpacked. The service checks it again under the lock.
        self.waiting(&plan, State::read(&self.paths)?.rev, fsio::now())?;
        let request = Request {
            commands: plan.commands.clone(),
            target: plan.target.clone(),
            actor: Some(plan.actor.clone()),
            expect_rev: None,
            dry_run: false,
            caller: Caller::Ai,
            session: plan.session.clone(),
        };
        self.apply_as(&request, Some(&plan.id), progress)
    }

    /// Writes the history file, the profiles, the settings and the state of
    /// the new revision, and answers its number.
    fn commit(
        &self,
        commands: &[ModCommand],
        who: Who,
        state: &State,
        work: &Work,
        profiles: BTreeMap<String, Change>,
        settings: BTreeMap<String, Change>,
    ) -> Result<u64> {
        let rev = state.rev + 1;
        let revision = Revision {
            rev,
            time: fsio::now(),
            actor: who.actor,
            summary: summary(commands),
            commands: commands
                .iter()
                .map(|cmd| serde_json::to_value(cmd).unwrap_or(Value::Null))
                .collect(),
            profiles,
            settings,
            undo_of: work.undo_of,
            redo_of: work.redo_of,
            ai: who.ai,
            session: who.session,
            plan: who.plan,
            approved_by: who.approved_by,
        };
        let file = self.paths.revision(rev);
        let mut next = state.clone();
        next.rev = rev;
        match (work.undo_of, work.redo_of) {
            (Some(undone), _) => {
                next.undo.retain(|r| *r != undone);
                next.redo.push(undone);
            }
            (None, Some(redone)) => {
                next.redo.retain(|r| *r != redone);
                next.undo.push(rev);
            }
            (None, None) => {
                next.undo.push(rev);
                next.redo.clear();
            }
        }
        // Each step that worked is remembered, so that a step that fails
        // puts every file back as it was. The revision then never exists.
        let mut profiles_written = Vec::new();
        let mut settings_written = false;
        let written = (|| -> Result<()> {
            fsio::write_json(&file, &revision).map_err(|error| Error::io(file.display(), error))?;
            for (slug, change) in &revision.profiles {
                write_profile(&self.paths, slug, change.after.as_deref())?;
                profiles_written.push((slug, change.before.as_deref()));
            }
            if !revision.settings.is_empty() {
                // The game writes other keys of the file, so the file is read
                // again and only the changed keys are set.
                let current = store::read_settings(&self.paths)?;
                let mut changed = current.clone();
                set_keys(&mut changed, &revision.settings, |change| &change.after);
                store::write_settings(&self.paths, &changed)?;
                settings_written = true;
            }
            fsio::write_json(&self.paths.state(), &next)
                .map_err(|error| Error::io(self.paths.state().display(), error))
        })();
        if let Err(error) = written {
            for (slug, before) in profiles_written.into_iter().rev() {
                let _ = write_profile(&self.paths, slug, before);
            }
            if settings_written && let Ok(mut current) = store::read_settings(&self.paths) {
                set_keys(&mut current, &revision.settings, |change| &change.before);
                let _ = store::write_settings(&self.paths, &current);
            }
            let _ = fsio::remove_file(&file);
            return Err(error);
        }
        Ok(rev)
    }

    /// Inspects the archive or folder `path` for `caller`. An AI may name
    /// only the folders of plan section 9.5.
    pub fn inspect(
        &self,
        path: &Path,
        caller: Caller,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<import::Inspection> {
        let path = self.file(path, caller == Caller::Ai)?;
        import::inspect(&self.paths, &path, Limits::default(), progress)
    }

    /// The file `path` with its links resolved. An AI's file must lie in
    /// the folders of plan section 9.5. `import::inspect` refuses a link, so
    /// a file that turns into a link after this check is refused too.
    fn file(&self, path: &Path, ai: bool) -> Result<PathBuf> {
        if ai {
            self.check_ai_path(path)
        } else {
            Ok(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
        }
    }

    /// What an `add` of `path` adds: the archive or folder `path`, which is
    /// inspected and copied into a staging folder, or the library entry
    /// that `path` names (`<id>` or `<id>@<version>`). For a person, a path
    /// that exists is a file. For an AI, only a plain name names a library
    /// entry ([`bare_name`]). A mod in My mods stays where it is, whether
    /// `path` is its folder or its name. The library comes first when both
    /// have a mod of that name.
    fn library_entry(
        &self,
        path: &Path,
        ai: bool,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Adding> {
        let file = if ai { !bare_name(path) } else { path.exists() };
        if file {
            let path = self.file(path, ai)?;
            if let Some(project) = Project::at(&self.paths, &path)? {
                return Ok(Adding::Project(project));
            }
            let found = import::inspect(&self.paths, &path, Limits::default(), progress)?;
            return library::prepare(&self.paths, found, Limits::default()).map(Adding::Files);
        }
        let name = path.to_string_lossy();
        library::find(&self.paths, &name)
            .map(Adding::Library)
            .or_else(|error| match Project::find(&self.paths, &name)? {
                Some(project) => Ok(Adding::Project(project)),
                None => Err(error),
            })
    }

    /// The slug of the profile that `target` names.
    pub fn resolve(&self, target: &Target) -> Result<String> {
        Work::new(&self.paths, target)?.target()
    }
}

/// Whether `path` is one plain name with no folder in it, such as
/// `tslrcm@1.8.6` or `my-mod`. An AI's `add` of such a name names a library
/// entry, and `kjk mod new` makes a project of that name in My mods.
pub fn bare_name(path: &Path) -> bool {
    let separator = path.to_string_lossy().contains(['/', '\\']);
    let mut parts = path.components();
    !separator
        && matches!(
            (parts.next(), parts.next()),
            (Some(std::path::Component::Normal(_)), None)
        )
}

/// The refusal to approve the plan `id`, because `why`.
fn refused(id: &str, why: &str) -> Error {
    Error::bad(format!("The plan {id} cannot be approved, because {why}."))
        .hints("kjk mod pending", call_hint("pending", &[]))
}

/// Who makes a revision.
struct Who {
    actor: String,
    ai: bool,
    session: Option<String>,
    plan: Option<String>,
    approved_by: Option<String>,
}

/// The sentences that the history shows for `commands`.
pub fn summary(commands: &[ModCommand]) -> String {
    commands.iter().map(describe).collect::<Vec<_>>().join(" ")
}

/// The plain sentence that the history shows for a command.
pub fn describe(cmd: &ModCommand) -> String {
    match cmd {
        ModCommand::Add { path, .. } => format!(
            "Added {}.",
            path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned()
            )
        ),
        ModCommand::Enable { name } => format!("Turned on {name}."),
        ModCommand::Disable { name } => format!("Turned off {name}."),
        ModCommand::Move { name, to } => match to {
            Place::Before(other) => format!("Moved {name} before {other}."),
            Place::After(other) => format!("Moved {name} after {other}."),
            Place::Top => format!("Moved {name} to the top."),
            Place::Bottom => format!("Moved {name} to the bottom."),
        },
        ModCommand::Option { name, key, value } => format!("Set {key} of {name} to {value}."),
        ModCommand::Remove { name } => format!("Removed {name}."),
        ModCommand::Pin { name } => format!("Pinned {name}."),
        ModCommand::Unpin { name } => format!("Unpinned {name}."),
        ModCommand::Prefer { name, file } => format!("Made {name}'s copy of {file} win."),
        ModCommand::Keep { first, then } => format!("Kept {then} after {first}."),
        ModCommand::Patch { mods, .. } => {
            format!("Made a patch for {} and {}.", mods[0], mods[1])
        }
        ModCommand::Ignore { code, mods } => {
            format!("Ignored the warning {code} for {}.", mods.join(", "))
        }
        ModCommand::Unignore { code, mods } => {
            format!(
                "Stopped ignoring the warning {code} for {}.",
                mods.join(", ")
            )
        }
        ModCommand::Foundation { part, on } => format!(
            "Turned {} {}.",
            if *on { "on" } else { "off" },
            match part {
                Part::Ja => "Jedi Academy",
                Part::Override => "the Override folder",
                Part::Workshop => "the Steam Workshop items",
            }
        ),
        ModCommand::CombatMode { mode: None } => {
            "Removed the combat mode of the profile, so the game's settings choose it.".to_string()
        }
        ModCommand::CombatMode { mode: Some(mode) } => {
            format!("Set the combat mode to {}.", mode_name(mode))
        }
        ModCommand::WorkshopItem { item, on } => format!(
            "Turned {} the Steam Workshop item {item}.",
            if *on { "on" } else { "off" }
        ),
        ModCommand::WorkshopMove { item, to } => match to {
            Place::Before(other) => format!("Moved the Steam Workshop item {item} before {other}."),
            Place::After(other) => format!("Moved the Steam Workshop item {item} after {other}."),
            Place::Top => format!("Moved the Steam Workshop item {item} to the top."),
            Place::Bottom => format!("Moved the Steam Workshop item {item} to the bottom."),
        },
        ModCommand::GroupNew { name } => format!("Made the group {name}."),
        ModCommand::GroupRename { name, to } => format!("Renamed the group {name} to {to}."),
        ModCommand::GroupRemove { name } => format!("Removed the group {name}."),
        ModCommand::GroupAdd { name, mods } => {
            format!("Put {} into the group {name}.", mods.join(", "))
        }
        ModCommand::Ungroup { mods } => format!("Took {} out of their groups.", mods.join(", ")),
        ModCommand::Lock { on: true } => "Locked the profile for a playthrough.".to_string(),
        ModCommand::Lock { on: false } => "Unlocked the profile.".to_string(),
        ModCommand::ProfileNew { name, .. } => format!("Made the profile {name}."),
        ModCommand::ProfileCopy { from, name } => format!("Copied the profile {from} as {name}."),
        ModCommand::ProfileUse { slug } => format!("Started to use the profile {slug}."),
        ModCommand::ProfileRename { slug, name } => {
            format!("Renamed the profile {slug} to {name}.")
        }
        ModCommand::ProfileDelete { slug } => format!("Deleted the profile {slug}."),
        ModCommand::ProfileImport { path, .. } => format!(
            "Imported the profile from {}.",
            path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned()
            )
        ),
        ModCommand::LibraryDelete { key } => format!("Deleted {key} from the library."),
        ModCommand::Undo => "Took back a change.".to_string(),
        ModCommand::Redo => "Applied a change again.".to_string(),
        ModCommand::Restore { rev } => {
            format!("Put the profiles back as they were at revision {rev}.")
        }
    }
}

/// What one `add` brings into the library.
enum Adding {
    /// A mod in My mods, which the library does not get.
    Project(Project),
    /// An entry that the library already has.
    Library(Entry),
    /// A mod whose files wait in a staging folder.
    Files(Prepared),
}

impl Adding {
    /// The digest of the files that the `add` brings. A plan keeps it, so
    /// that a changed archive or library entry refuses the approval.
    fn stamp(&self) -> String {
        match self {
            Adding::Project(project) => project.entry().digest,
            Adding::Library(entry) => entry.digest.clone(),
            Adding::Files(prepared) => prepared.digest.clone(),
        }
    }
}

/// A mod that an `add` puts into the profile.
enum Added {
    /// A mod in My mods.
    Project(Project),
    /// A library entry, and whether the library already had it.
    Library(Entry, bool),
}

/// The slugs of the active profiles in `settings`.
fn active_slugs(settings: &serde_json::Map<String, Value>) -> BTreeSet<String> {
    [Game::Kotor1, Game::Kotor2]
        .into_iter()
        .filter_map(|game| store::active_in(settings, game))
        .collect()
}

/// Writes the profile `slug` with `text`, or deletes it when `text` is
/// `None`.
fn write_profile(paths: &Paths, slug: &str, text: Option<&str>) -> Result<()> {
    let path = paths.profile(slug);
    match text {
        Some(text) => fsio::write_atomic(&path, text.as_bytes()),
        None => fsio::remove_file(&path),
    }
    .map_err(|error| Error::io(path.display(), error))
}

/// Sets each key of `changes` in `settings` to the value that `pick`
/// chooses, or removes the key when that value is `None`.
fn set_keys(
    settings: &mut serde_json::Map<String, Value>,
    changes: &BTreeMap<String, Change>,
    pick: impl Fn(&Change) -> &Option<String>,
) {
    for (key, change) in changes {
        match pick(change) {
            Some(value) => settings.insert(key.clone(), Value::String(value.clone())),
            None => settings.remove(key),
        };
    }
}

/// Deletes the library entries that a request stored before it failed.
fn remove_entries(paths: &Paths, entries: &[Entry]) {
    for entry in entries {
        let _ = std::fs::remove_dir_all(entry.dir(paths));
    }
}

/// The most characters that the name of a profile or a group keeps.
pub const NAME_MAX: usize = 64;

/// The name `name` of a `what`, such as a group, without control characters
/// and without spaces at its ends. It needs one to [`NAME_MAX`] characters.
pub(crate) fn short_name(name: &str, what: &str) -> Result<String> {
    let name = untrusted::clean(name).trim().to_string();
    if name.is_empty() {
        return Err(Error::bad(format!("a {what} needs a name")));
    }
    if name.chars().count() > NAME_MAX {
        return Err(Error::bad(format!(
            "a {what}'s name has at most {NAME_MAX} characters"
        )));
    }
    Ok(name)
}

fn profile_name(name: &str) -> Result<String> {
    short_name(name, "profile")
}

/// The profile in the text of one side of a [`Change`].
fn parsed(text: &Option<String>) -> Option<Profile> {
    Profile::from_toml(text.as_deref()?).ok()
}

/// `profile` with the layers of the new library entries pointed at the
/// staging folders where their files wait. `staged` pairs the layer path of
/// each new entry with its staging place.
fn with_staged(profile: &Profile, staged: &[(PathBuf, PathBuf)]) -> Profile {
    let mut profile = profile.clone();
    for layer in &mut profile.layers {
        let waiting = (layer.path.as_ref())
            .and_then(|path| staged.iter().find(|(content, _)| content == path));
        if let Some((_, staging)) = waiting {
            layer.path = Some(staging.clone());
        }
    }
    profile
}

/// What kjk finds in one profile without the game.
#[derive(Default)]
struct Look {
    issues: Vec<Issue>,
    health: Health,
    /// The mods that are on, in load order.
    on: Vec<String>,
    /// The mods that kjk pauses.
    paused: BTreeSet<String>,
}

impl Look {
    fn of(profile: &Profile, issues: Vec<Issue>, health: Health) -> Look {
        Look {
            on: (profile.layers.iter().filter(|layer| layer.enabled))
                .map(|layer| layer.name.clone())
                .collect(),
            paused: (issues.iter())
                .filter_map(|issue| issue.paused.clone())
                .collect(),
            issues,
            health,
        }
    }

    /// The mods of this look that are paused in `there` and not in `other`,
    /// in load order.
    fn paused_only_in(&self, there: &Look, other: &Look) -> Vec<String> {
        (self.on.iter())
            .filter(|name| there.paused.contains(*name) && !other.paused.contains(*name))
            .cloned()
            .collect()
    }
}

/// The issues of `after` that `before` did not have, and the issues of
/// `before` that `after` no longer has.
fn diff_issues(before: &[Issue], after: &[Issue]) -> (Vec<Issue>, Vec<Issue>) {
    let keys = |issues: &[Issue]| issues.iter().map(Issue::key).collect::<BTreeSet<_>>();
    let (had, has) = (keys(before), keys(after));
    (
        after
            .iter()
            .filter(|issue| !had.contains(&issue.key()))
            .cloned()
            .collect(),
        before
            .iter()
            .filter(|issue| !has.contains(&issue.key()))
            .cloned()
            .collect(),
    )
}

/// The game of a game key that a profile can be for.
pub fn game_of(key: &str) -> Result<Game> {
    Game::from_key(key)
        .filter(|game| matches!(game, Game::Kotor1 | Game::Kotor2))
        .ok_or_else(|| Error::bad(format!("{key:?} is not a game key. Use k1 or tsl.")))
}

/// The profiles and settings as a request changes them, before they are
/// written.
struct Work<'a> {
    paths: &'a Paths,
    target: Target,
    /// Each profile that was read or changed, by slug. `None` means that the
    /// profile does not exist.
    profiles: BTreeMap<String, Option<String>>,
    /// The profiles' texts on disk before the request, by slug.
    disk: BTreeMap<String, Option<String>>,
    settings: serde_json::Map<String, Value>,
    settings_disk: serde_json::Map<String, Value>,
    library_deletes: Vec<String>,
    /// The new patches, whose folders kjk makes when the request applies.
    patches: Vec<NewPatch>,
    undo_of: Option<u64>,
    redo_of: Option<u64>,
}

impl<'a> Work<'a> {
    fn new(paths: &'a Paths, target: &Target) -> Result<Work<'a>> {
        let settings = store::read_settings(paths)?;
        Ok(Work {
            paths,
            target: target.clone(),
            profiles: BTreeMap::new(),
            disk: BTreeMap::new(),
            settings_disk: settings.clone(),
            settings,
            library_deletes: Vec::new(),
            patches: Vec::new(),
            undo_of: None,
            redo_of: None,
        })
    }

    /// The games whose active profile the target can name.
    fn target_games(&self) -> Result<Vec<Game>> {
        Ok(match &self.target.game {
            Some(key) => vec![game_of(key)?],
            None => vec![Game::Kotor1, Game::Kotor2],
        })
    }

    /// The settings keys that [`Work::target`] reads. A target that names
    /// its profile reads none.
    fn target_keys(&self) -> Vec<String> {
        if self.target.profile.is_some() {
            return Vec::new();
        }
        let games = self.target_games().unwrap_or_else(|_| Vec::new());
        games.into_iter().map(Paths::active_key).collect()
    }

    /// The slug of the profile the request is about.
    fn target(&self) -> Result<String> {
        if let Some(slug) = &self.target.profile {
            return Ok(slug.clone());
        }
        let active: Vec<String> = self
            .target_games()?
            .iter()
            .filter_map(|game| store::active_in(&self.settings, *game))
            .collect();
        match active.as_slice() {
            [slug] => Ok(slug.clone()),
            [] => Err(
                Error::new(ErrorCode::ProfileNotFound, "no profile is active")
                    .hints(
                        "kjk profile use <slug>, or run kjk once to make the Default profiles",
                        "call the tool profile_use with a \"slug\", or ask the player to start kjk once, which makes the Default profiles",
                    ),
            ),
            _ => Err(Error::bad("both games have an active profile")
                .hints(
                    "add --game k1, --game tsl or --profile <slug>",
                    "add \"game\": \"k1\", \"game\": \"tsl\" or a \"profile\" to the arguments of this call",
                )),
        }
    }

    fn text(&mut self, slug: &str) -> Result<Option<String>> {
        if let Some(text) = self.profiles.get(slug) {
            return Ok(text.clone());
        }
        if !crate::slug::is_slug(slug) {
            return Err(Error::new(
                ErrorCode::ProfileNotFound,
                format!("{slug:?} is not a profile slug"),
            )
            .hints(store::PROFILE_LIST, call_hint("profiles", &[])));
        }
        let text = store::read_profile_text(self.paths, slug)?;
        self.disk.insert(slug.to_string(), text.clone());
        self.profiles.insert(slug.to_string(), text.clone());
        Ok(text)
    }

    fn exists(&mut self, slug: &str) -> bool {
        self.text(slug).is_ok_and(|text| text.is_some())
    }

    fn profile(&mut self, slug: &str) -> Result<Profile> {
        let text = self.text(slug)?.ok_or_else(|| {
            Error::new(
                ErrorCode::ProfileNotFound,
                format!("there is no profile {slug:?}"),
            )
            .hints(store::PROFILE_LIST, call_hint("profiles", &[]))
        })?;
        Profile::from_toml(&text).map_err(|error| Error::bad(format!("profile {slug:?}: {error}")))
    }

    fn put(&mut self, slug: &str, profile: &Profile) -> Result<()> {
        self.text(slug)?;
        self.profiles
            .insert(slug.to_string(), Some(profile.to_toml()));
        Ok(())
    }

    /// Applies `edit` to the target profile and answers whether it changed.
    fn edit(&mut self, edit: impl FnOnce(&mut Profile) -> Result<()>) -> Result<bool> {
        let slug = self.target()?;
        let before = self.profile(&slug)?;
        let mut after = before.clone();
        edit(&mut after)?;
        if after == before {
            return Ok(false);
        }
        self.put(&slug, &after)?;
        Ok(true)
    }

    /// What kjk finds in the profile `slug` without the game. The check
    /// reads the files of a new library entry in its staging folder
    /// ([`with_staged`]).
    fn look(&mut self, slug: &str, staged: &[(PathBuf, PathBuf)]) -> Look {
        let Ok(profile) = self.profile(slug) else {
            return Look::default();
        };
        let profile = with_staged(&profile, staged);
        let offline = issues::read_offline(&profile, self.paths);
        let (issues, health) = scan::merged(self.paths, slug, &profile, offline);
        Look::of(&profile, issues, health)
    }

    /// The changed profiles and settings keys, compared with the disk.
    fn changes(&self) -> Result<(BTreeMap<String, Change>, BTreeMap<String, Change>)> {
        let profiles = self
            .profiles
            .iter()
            .filter_map(|(slug, after)| {
                let before = self.disk.get(slug).cloned().flatten();
                (before != *after).then(|| {
                    (
                        slug.clone(),
                        Change {
                            before,
                            after: after.clone(),
                        },
                    )
                })
            })
            .collect();
        let keys: BTreeSet<&String> = self
            .settings
            .keys()
            .chain(self.settings_disk.keys())
            .collect();
        let as_text = |value: Option<&Value>| {
            value.map(|value| {
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_string)
            })
        };
        let settings = keys
            .into_iter()
            .filter_map(|key| {
                let before = as_text(self.settings_disk.get(key));
                let after = as_text(self.settings.get(key));
                (before != after).then(|| (key.clone(), Change { before, after }))
            })
            .collect();
        Ok((profiles, settings))
    }

    /// A slug for the new profile `name` that no profile has yet.
    fn free_slug(&mut self, name: &str) -> Result<String> {
        let base = crate::slug::slug(name, "profile");
        let mut slug = base.clone();
        let mut n = 2;
        while self.exists(&slug) {
            slug = crate::slug::with_suffix(&base, &n.to_string());
            n += 1;
        }
        Ok(slug)
    }

    fn new_profile(&mut self, name: &str, game: Game, from: Option<&str>) -> Result<Value> {
        let name = profile_name(name)?;
        let mut profile = match from {
            Some(from) => self.profile(from)?,
            None => Profile::stock(&name, game),
        };
        if profile.game != game {
            return Err(Error::bad(format!(
                "the profile {:?} is for another game",
                from.unwrap_or("")
            )));
        }
        let slug = self.free_slug(&name)?;
        profile.name = name;
        profile.manager.locked = false;
        self.put(&slug, &profile)?;
        Ok(json!({ "profile": slug }))
    }

    fn dispatch(
        &mut self,
        cmd: &ModCommand,
        added: &mut impl Iterator<Item = Added>,
        imports: &mut impl Iterator<Item = ProfileExport>,
        state: &State,
    ) -> Result<Value> {
        let changed = |changed: bool| -> Result<Value> { Ok(json!({ "changed": changed })) };
        match cmd {
            ModCommand::Add {
                option, off, at, ..
            } => match added.next().expect("each add has a mod") {
                Added::Project(project) => {
                    let changed = self.add(
                        &project.entry(),
                        &project.folder,
                        option.as_deref(),
                        *off,
                        *at,
                    )?;
                    Ok(json!({ "changed": changed, "mod": project.manifest.id, "my_mods": true }))
                }
                Added::Library(entry, already_had) => {
                    let content = entry.content(self.paths);
                    self.add(&entry, &content, option.as_deref(), *off, *at)
                        .map(|changed| json!({ "changed": changed || !already_had, "mod": entry.id, "library": entry.key(), "already_in_library": already_had }))
                }
            },
            ModCommand::Enable { name } => changed(self.edit(|p| set_enabled(p, name, true))?),
            ModCommand::Disable { name } => changed(self.edit(|p| set_enabled(p, name, false))?),
            ModCommand::Move { name, to } => changed(self.edit(|p| move_layer(p, name, to))?),
            ModCommand::Option { name, key, value } => {
                let base = self.paths.profiles();
                changed(self.edit(|p| set_option(p, &base, name, key, value))?)
            }
            ModCommand::Remove { name } => changed(self.edit(|p| {
                let index = find_layer(p, name)?;
                if p.layers[index].kind.is_foundation() {
                    return Err(Error::bad(format!(
                        "{name} is part of the game, so it cannot be removed"
                    ))
                    .hints(
                        format!("kjk mod disable {name}"),
                        call_hint("disable", &[("name", json!(name))]),
                    ));
                }
                remove_layer(p, index);
                Ok(())
            })?),
            ModCommand::Pin { name } => changed(self.edit(|p| {
                let name = p.layers[find_layer(p, name)?].name.clone();
                if !p.manager.pins.contains(&name) {
                    p.manager.pins.push(name);
                    p.manager.pins.sort();
                }
                Ok(())
            })?),
            ModCommand::Unpin { name } => changed(self.edit(|p| {
                let name = p.layers[find_layer(p, name)?].name.clone();
                p.manager.pins.retain(|pin| *pin != name);
                Ok(())
            })?),
            ModCommand::Prefer { name, file } => {
                let base = self.paths.profiles();
                changed(self.edit(|p| prefer(p, &base, name, file))?)
            }
            ModCommand::Keep { first, then } => changed(self.edit(|p| keep_order(p, first, then))?),
            ModCommand::Patch { mods, take, again } => self.patch(mods, take, *again),
            ModCommand::Ignore { code, mods } => {
                changed(self.edit(|p| ignore_warning(p, code, mods))?)
            }
            ModCommand::Unignore { code, mods } => {
                changed(self.edit(|p| unignore_warning(p, code, mods))?)
            }
            ModCommand::Foundation { part, on } => changed(self.edit(|p| {
                set_foundation(p, *part, *on);
                Ok(())
            })?),
            ModCommand::CombatMode { mode } => changed(self.edit(|p| {
                p.foundation.combat_mode = mode.as_deref().map(combat_mode).transpose()?;
                Ok(())
            })?),
            ModCommand::WorkshopItem { item, on } => {
                let paths = self.paths;
                changed(self.edit(|p| set_workshop_item(p, paths, item, *on))?)
            }
            ModCommand::WorkshopMove { item, to } => {
                let paths = self.paths;
                changed(self.edit(|p| move_workshop_item(p, paths, item, to))?)
            }
            ModCommand::GroupNew { name } => changed(self.edit(|p| {
                let name = group_name(name)?;
                if let Ok(index) = find_group(p, &name) {
                    return Err(Error::bad(format!(
                        "the profile already has the group {}",
                        p.manager.groups[index].name
                    )));
                }
                p.manager.groups.push(ManagerGroup {
                    name,
                    mods: Vec::new(),
                });
                Ok(())
            })?),
            ModCommand::GroupRename { name, to } => changed(self.edit(|p| {
                let index = find_group(p, name)?;
                let to = group_name(to)?;
                if find_group(p, &to).is_ok_and(|other| other != index) {
                    return Err(Error::bad(format!(
                        "the profile already has the group {to}"
                    )));
                }
                p.manager.groups[index].name = to;
                Ok(())
            })?),
            ModCommand::GroupRemove { name } => changed(self.edit(|p| {
                let index = find_group(p, name)?;
                p.manager.groups.remove(index);
                Ok(())
            })?),
            ModCommand::GroupAdd { name, mods } => changed(self.edit(|p| {
                let index = find_group(p, name)?;
                let names = group_members(p, mods)?;
                for name in &names {
                    leave_groups(p, name);
                }
                p.manager.groups[index].mods.extend(names);
                sort_groups(p);
                Ok(())
            })?),
            ModCommand::Ungroup { mods } => changed(self.edit(|p| {
                for name in group_members(p, mods)? {
                    leave_groups(p, &name);
                }
                Ok(())
            })?),
            ModCommand::Lock { on } => changed(self.edit(|p| {
                p.manager.locked = *on;
                Ok(())
            })?),
            ModCommand::ProfileNew { name, game, from } => {
                self.new_profile(name, game_of(game)?, from.as_deref())
            }
            ModCommand::ProfileCopy { from, name } => {
                let game = self.profile(from)?.game;
                self.new_profile(name, game, Some(from))
            }
            ModCommand::ProfileUse { slug } => {
                let game = self.profile(slug)?.game;
                let key = Paths::active_key(game);
                let changed =
                    self.settings.get(&key).and_then(Value::as_str) != Some(slug.as_str());
                self.settings.insert(key, Value::String(slug.clone()));
                Ok(json!({ "changed": changed, "profile": slug, "game": game.key() }))
            }
            ModCommand::ProfileRename { slug, name } => {
                let name = profile_name(name)?;
                let mut profile = self.profile(slug)?;
                let changed = profile.name != name;
                profile.name = name;
                self.put(slug, &profile)?;
                Ok(json!({ "changed": changed }))
            }
            ModCommand::ProfileDelete { slug } => {
                let game = self.profile(slug)?.game;
                if store::active_in(&self.settings, game).as_deref() == Some(slug.as_str()) {
                    return Err(Error::bad(format!(
                        "{slug} is the active profile of {}",
                        game.key()
                    ))
                    .hints(
                        "kjk profile use <another profile>, then delete it",
                        "call the tool profile_use with the \"slug\" of another profile, then delete this one",
                    ));
                }
                self.profiles.insert(slug.clone(), None);
                Ok(json!({ "changed": true }))
            }
            ModCommand::ProfileImport { name, .. } => {
                let export = imports.next().expect("each import has a file");
                let mut profile = export.profile;
                if let Some(asked) = &self.target.game
                    && let asked = game_of(asked)?
                    && asked != profile.game
                {
                    return Err(Error::bad(format!(
                        "the profile file is for {}, and you asked for a profile for {}.",
                        issues::game_name(profile.game),
                        issues::game_name(asked)
                    )));
                }
                let in_file = untrusted::clean(&profile.name);
                let chosen = match name {
                    Some(name) => profile_name(name)?,
                    None => profile_name(&in_file.chars().take(NAME_MAX).collect::<String>())?,
                };
                let slug = self.free_slug(&chosen)?;
                profile.name = chosen.clone();
                let (matched, missing) =
                    crate::export::resolve_import_layers(self.paths, &mut profile, &export.mods)?;
                sort_groups(&mut profile);
                self.put(&slug, &profile)?;
                Ok(json!({
                    "changed": true,
                    "profile": slug,
                    "name": chosen,
                    "game": profile.game.key(),
                    "matched": matched,
                    "missing": missing,
                    untrusted::KEY: untrusted::metadata([("name", in_file.into())]),
                }))
            }
            ModCommand::LibraryDelete { key } => {
                let paths = self.paths;
                let entry = library::find(paths, key)?;
                if self.library_deletes.contains(&entry.key()) {
                    return Ok(json!({ "changed": false, "library": entry.key() }));
                }
                let dir = entry.dir(paths);
                // The profiles on disk, and the profiles that this request
                // made. A profile that this request deleted uses nothing.
                let mut slugs: BTreeSet<String> = store::profile_slugs(paths).into_iter().collect();
                slugs.extend(self.profiles.keys().cloned());
                let users: Vec<String> = slugs
                    .into_iter()
                    .filter(|slug| {
                        self.profile(slug)
                            .is_ok_and(|p| uses_dir(&p, &paths.profiles(), &dir))
                    })
                    .collect();
                if !users.is_empty() {
                    return Err(Error::bad(format!(
                        "the profiles {} use {}",
                        users.join(", "),
                        entry.key()
                    ))
                    .hint("remove the mod from those profiles first"));
                }
                self.library_deletes.push(entry.key());
                Ok(json!({ "changed": true, "library": entry.key() }))
            }
            ModCommand::Undo => {
                let rev = *state
                    .undo
                    .last()
                    .ok_or_else(|| Error::bad("there is no change to take back"))?;
                self.revert(Revision::read(self.paths, rev)?, true)?;
                self.undo_of = Some(rev);
                Ok(json!({ "changed": true, "undid": rev }))
            }
            ModCommand::Redo => {
                let rev = *state
                    .redo
                    .last()
                    .ok_or_else(|| Error::bad("there is no taken-back change to apply again"))?;
                self.revert(Revision::read(self.paths, rev)?, false)?;
                self.redo_of = Some(rev);
                Ok(json!({ "changed": true, "redid": rev }))
            }
            ModCommand::Restore { rev } => {
                if *rev > state.rev {
                    return Err(Error::bad(format!("revision {rev} does not exist yet"))
                        .hints("kjk mod history", call_hint("history", &[])));
                }
                // The state at `rev` is the `before` of the first later
                // revision that changed each profile or key.
                let mut profiles = BTreeMap::new();
                let mut settings = BTreeMap::new();
                for later in rev + 1..=state.rev {
                    let revision = Revision::read(self.paths, later)?;
                    for (slug, change) in revision.profiles {
                        profiles.entry(slug).or_insert(change.before);
                    }
                    for (key, change) in revision.settings {
                        settings.entry(key).or_insert(change.before);
                    }
                }
                let mut changed = false;
                for (slug, text) in profiles {
                    let text = text.map(|text| folders::relocate(self.paths, &text));
                    changed |= self.text(&slug)? != text;
                    self.profiles.insert(slug, text);
                }
                let settings_before = self.settings.clone();
                self.set_settings(settings);
                changed |= self.settings != settings_before;
                Ok(json!({ "changed": changed, "restored": rev }))
            }
        }
    }

    /// Applies `revision` backwards (`undo`) or forwards (`redo`). It is
    /// refused when the profiles changed since, because that would lose
    /// those changes.
    fn revert(&mut self, revision: Revision, undo: bool) -> Result<()> {
        let pick = |change: Change| {
            if undo {
                (change.after, change.before)
            } else {
                (change.before, change.after)
            }
        };
        // A profile from before a move of the library names the old folder.
        let paths = self.paths;
        let moved = |text: Option<String>| text.map(|text| folders::relocate(paths, &text));
        for (slug, change) in revision.profiles {
            let (now, then) = pick(change);
            let (now, then) = (moved(now), moved(then));
            if self.text(&slug)? != now {
                let before = revision.rev.saturating_sub(1);
                return Err(Error::bad(format!(
                    "the profile {slug} changed after revision {}. kjk cannot {} that revision without losing the later change.",
                    revision.rev,
                    if undo { "undo" } else { "redo" }
                ))
                .hints(
                    format!("kjk mod restore {before}"),
                    call_hint("restore", &[("rev", json!(before))]),
                ));
            }
            self.profiles.insert(slug, then);
        }
        let settings = revision
            .settings
            .into_iter()
            .map(|(key, change)| (key, pick(change).1))
            .collect();
        self.set_settings(settings);
        Ok(())
    }

    fn set_settings(&mut self, settings: BTreeMap<String, Option<String>>) {
        for (key, value) in settings {
            match value {
                Some(value) => self.settings.insert(key, Value::String(value)),
                None => self.settings.remove(&key),
            };
        }
    }

    /// Makes the patch of the mods `mods`, puts it after both of them, and
    /// turns it on.
    fn patch(
        &mut self,
        mods: &[String; 2],
        take: &BTreeMap<String, String>,
        again: bool,
    ) -> Result<Value> {
        let slug = self.target()?;
        let profile = self.profile(&slug)?;
        let made = patch::make(self.paths, &profile, mods, take, again)?;
        let path = self.paths.relative_to_profiles(&made.folder);
        let changed = self.edit(|profile| {
            let name = &made.layer;
            let place = |profile: &Profile, name: &str| {
                (profile.layers.iter()).position(|layer| layer.name == name)
            };
            let there = place(profile, name);
            if let Some(index) = there {
                let layer = &mut profile.layers[index];
                layer.kind = LayerKind::ModFolder;
                layer.path = Some(path);
                layer.enabled = true;
            } else {
                profile.layers.push(ProfileLayer {
                    name: name.clone(),
                    kind: LayerKind::ModFolder,
                    path: Some(path),
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                });
            }
            if there.is_none() || there < place(profile, &made.after) {
                move_layer(profile, name, &Place::After(made.after.clone()))?;
            }
            for old in &made.replaces {
                remove_layer(profile, find_layer(profile, old)?);
            }
            Ok(())
        })?;
        self.patches.extend(made.new);
        Ok(json!({
            "changed": changed,
            "mod": untrusted::clean(&made.layer),
            "my_mods": true,
            "values": made.values,
            "replaces": made.replaces.iter().map(|old| untrusted::clean(old)).collect::<Vec<_>>(),
        }))
    }

    /// Adds `entry`, whose files are at `content`, to the target profile, or
    /// updates the mod with the same ID in place.
    fn add(
        &mut self,
        entry: &Entry,
        content: &Path,
        option: Option<&str>,
        off: bool,
        at: At,
    ) -> Result<bool> {
        let kind = LayerKind::parse(&entry.layer_kind).map_err(Error::bad)?;
        let path = self.paths.relative_to_profiles(content);
        if let Some(option) = option
            && !entry.options.iter().any(|known| known.name == option)
        {
            return Err(
                Error::bad(format!("{} has no install option {option:?}", entry.id))
                    .hints(format!("kjk mod inspect {}", entry.key()), LISTS_OPTIONS),
            );
        }
        let namespace = option
            .map(str::to_string)
            .or_else(|| match entry.options.as_slice() {
                [only] => Some(only.name.clone()),
                _ => None,
            });
        self.edit(|profile| {
            if let Some(game) = entry.game.as_deref().and_then(Game::from_key)
                && game != profile.game
            {
                return Err(Error::bad(format!(
                    "{} is a mod for {}, and the profile is for {}",
                    entry.id,
                    game.key(),
                    profile.game.key()
                )));
            }
            if let Some(layer) = profile
                .layers
                .iter_mut()
                .find(|layer| !layer.kind.is_foundation() && layer.name == entry.id)
            {
                layer.kind = kind;
                layer.path = Some(path);
                if option.is_some() {
                    layer.namespace = namespace;
                }
                return Ok(());
            }
            let layer = ProfileLayer {
                name: entry.id.clone(),
                kind,
                path: Some(path),
                namespace,
                enabled: !off,
                hidden_files: Vec::new(),
            };
            match at {
                At::Suggested | At::End => profile.layers.push(layer),
            }
            Ok(())
        })
    }
}

/// Takes the layer at `index` out of `profile`, with its pin and its place in
/// a group.
fn remove_layer(profile: &mut Profile, index: usize) {
    let removed = profile.layers.remove(index).name;
    profile.manager.pins.retain(|pin| *pin != removed);
    leave_groups(profile, &removed);
}

/// Whether a layer of `profile` points into `dir`.
pub(crate) fn uses_dir(profile: &Profile, base: &Path, dir: &Path) -> bool {
    profile
        .layers
        .iter()
        .filter_map(|layer| layer.path.as_ref())
        .any(|path| crate::query::points_into(base, path, dir))
}

/// The index of the layer `name`: its exact name, or else its name in any
/// case. A name with control characters is also found as kjk shows it, without
/// them, when no other layer has the same name then.
pub fn find_layer(profile: &Profile, name: &str) -> Result<usize> {
    let place =
        |fits: &dyn Fn(&str) -> bool| (profile.layers.iter()).position(|layer| fits(&layer.name));
    let shown = |each: &str| crate::untrusted::clean(each).eq_ignore_ascii_case(name);
    let as_shown = || {
        let found = profile.layers.iter().filter(|layer| shown(&layer.name));
        (found.count() == 1).then(|| place(&shown))?
    };
    place(&|each| each == name)
        .or_else(|| place(&|each| each.eq_ignore_ascii_case(name)))
        .or_else(as_shown)
        .ok_or_else(|| {
            Error::new(
                ErrorCode::ModNotFound,
                format!("the profile {:?} has no mod {name:?}", profile.name),
            )
            .hints("kjk mod list", call_hint("list", &[]))
        })
}

/// The hint of an MCP call that names an unknown install option.
const LISTS_OPTIONS: &str =
    "call the tool library, which lists the install options of each mod in untrusted_metadata";

impl Error {
    /// This error with the hint to move the mod `name` after the mod `other`.
    fn move_after(self, name: &str, other: &str) -> Error {
        let quote = crate::text::quote;
        self.hints(
            format!("kjk mod move {} after {}", quote(name), quote(other)),
            call_hint(
                "move",
                &[
                    ("name", json!(name)),
                    ("place", json!("after")),
                    ("other", json!(other)),
                ],
            ),
        )
    }
}

fn set_enabled(profile: &mut Profile, name: &str, on: bool) -> Result<()> {
    let index = find_layer(profile, name)?;
    profile.layers[index].enabled = on;
    Ok(())
}

fn move_layer(profile: &mut Profile, name: &str, to: &Place) -> Result<()> {
    let from = find_layer(profile, name)?;
    if profile.layers[from].kind.is_foundation() {
        return Err(Error::bad(format!(
            "{name} is part of the game, so it cannot move. The parts of the game always load before every mod."
        )));
    }
    if let Place::Before(other) | Place::After(other) = to
        && find_layer(profile, other)? == from
    {
        return Ok(());
    }
    let layer = profile.layers.remove(from);
    let index = match to {
        Place::Before(other) | Place::After(other) => {
            find_layer(profile, other)? + usize::from(matches!(to, Place::After(_)))
        }
        Place::Top => profile
            .layers
            .iter()
            .position(|layer| !layer.kind.is_foundation())
            .unwrap_or(profile.layers.len()),
        Place::Bottom => profile.layers.len(),
    };
    // A mod never loads before the parts of the game.
    let first_mod = profile
        .layers
        .iter()
        .rposition(|layer| layer.kind.is_foundation())
        .map_or(0, |index| index + 1);
    profile.layers.insert(index.max(first_mod), layer);
    sort_groups(profile);
    Ok(())
}

fn set_option(
    profile: &mut Profile,
    base: &Path,
    name: &str,
    key: &str,
    value: &str,
) -> Result<()> {
    let index = find_layer(profile, name)?;
    let layer = &mut profile.layers[index];
    if key != "namespace" {
        return Err(Error::bad(format!(
            "kjk does not know the option {key:?} yet. It knows namespace."
        )));
    }
    if layer.kind != LayerKind::TslPatch {
        return Err(Error::bad(format!(
            "{name} is not a TSLPatcher mod, so it has no install options"
        )));
    }
    let folder = base.join(layer.path.as_deref().unwrap_or(Path::new("")));
    let known =
        patcher::discover_namespaces(&folder).map_err(|error| Error::bad(error.to_string()))?;
    // The names of the install options come from the mod, so the error
    // leaves them out. The library lists them in `untrusted_metadata`.
    if !known.iter().any(|namespace| namespace.name == value) {
        return Err(Error::bad(format!(
            "{name} has no install option {}.",
            crate::text::quote(value)
        ))
        .hints(
            "kjk mod library --json lists the install options of each mod in untrusted_metadata",
            LISTS_OPTIONS,
        ));
    }
    layer.namespace = Some(value.to_string());
    Ok(())
}

/// Hides `file` in each enabled mod after `name` that has the file, so that
/// `name`'s copy wins. It also shows the file again in `name` itself.
fn prefer(profile: &mut Profile, base: &Path, name: &str, file: &str) -> Result<()> {
    let index = find_layer(profile, name)?;
    let wanted = Wanted::new(file);
    profile.layers[index]
        .hidden_files
        .retain(|key| !wanted.matches(key));
    for layer in profile
        .layers
        .iter_mut()
        .skip(index + 1)
        .filter(|layer| layer.enabled)
    {
        let Some(folder) = layer.path.as_ref().map(|path| base.join(path)) else {
            continue;
        };
        let hidden: Vec<String> = match layer.kind {
            LayerKind::ModFolder => vfs::DirIndex::of_mod_folder(&folder)
                .map(|index| {
                    let sources = mod_assets::Sources::of(&index).convert;
                    let converted = sources.iter().flat_map(mod_assets::Source::outputs);
                    (index.iter().map(|(key, _)| key.to_string()))
                        .chain(converted)
                        .filter(|key| wanted.matches(key))
                        .collect()
                })
                .unwrap_or_else(|_| Vec::new()),
            LayerKind::TslPatch if patcher_makes(&folder, &wanted) => vec![wanted.patched_key()],
            LayerKind::KjkMod if kjkmod_ships(&folder, &wanted) => {
                return Err(Error::bad(format!(
                    "{} is a .kjkmod file, and kjk cannot hide the files of a .kjkmod yet.",
                    layer.name
                ))
                .move_after(name, &layer.name));
            }
            _ => Vec::new(),
        };
        for key in hidden {
            if !layer.hidden_files.contains(&key) {
                layer.hidden_files.push(key);
            }
        }
        layer.hidden_files.sort();
    }
    Ok(())
}

/// Keeps the mod `then` after the mod `first` (plan section 8.3). It saves
/// the order rule, and it ignores the warnings about replaced files for the
/// two mods in this order.
fn keep_order(profile: &mut Profile, first: &str, then: &str) -> Result<()> {
    let (early, late) = (find_layer(profile, first)?, find_layer(profile, then)?);
    if let Some(part) = [early, late]
        .into_iter()
        .find(|index| profile.layers[*index].kind.is_foundation())
    {
        return Err(Error::bad(format!(
            "{} is part of the game, and the parts of the game always load before every mod.",
            profile.layers[part].name
        )));
    }
    if early == late {
        return Err(Error::bad("keep needs two different mods"));
    }
    let mods = vec![
        profile.layers[early].name.clone(),
        profile.layers[late].name.clone(),
    ];
    let [first, then] = [&mods[0], &mods[1]];
    if early > late {
        return Err(Error::bad(format!(
            "{first} loads after {then} now, so kjk cannot keep {then} after it."
        ))
        .move_after(then, first));
    }
    let stamps = issues::stamps_of(profile, &mods).expect("both mods are in the profile");
    let manager = &mut profile.manager;
    manager
        .order_rules
        .retain(|rule| !(rule.first == *then && rule.then == *first));
    let rule = OrderRule {
        first: first.clone(),
        then: then.clone(),
    };
    if !manager.order_rules.contains(&rule) {
        manager.order_rules.push(rule);
    }
    for code in issues::ORDER_WARNINGS {
        let ignored = IgnoredIssue {
            code: code.to_string(),
            mods: mods.clone(),
            stamps: stamps.clone(),
        };
        match (manager.ignored.iter_mut()).find(|old| old.code == code && old.mods == mods) {
            Some(old) => *old = ignored,
            None => manager.ignored.push(ignored),
        }
    }
    Ok(())
}

/// Checks that `raw_code` names a known warning code (`M2xx`) and returns
/// its canonical upper-case spelling.
pub(crate) fn warning_code(raw_code: &str) -> Result<&'static str> {
    let trimmed = raw_code.trim();
    match issues::known_code(trimmed) {
        Some(code) if issues::is_warning_code(code) => Ok(code),
        Some(code) => Err(Error::bad(format!(
            "{code} is a problem that pauses a mod, so kjk cannot ignore it"
        ))),
        None => Err(Error::bad(format!(
            "kjk does not know the warning code {}",
            crate::text::quote(trimmed)
        ))
        .hint("use a warning code such as M202")),
    }
}

/// Ignores the warning `raw_code` for `mods` until any of those mods
/// changes.
fn ignore_warning(profile: &mut Profile, raw_code: &str, mods: &[String]) -> Result<()> {
    let code = warning_code(raw_code)?;
    if mods.is_empty() {
        return Err(Error::bad("ignore needs at least one mod"));
    }
    let mut resolved = Vec::with_capacity(mods.len());
    let mut seen = BTreeSet::new();
    for name in mods {
        let index = find_layer(profile, name)?;
        let layer_name = profile.layers[index].name.clone();
        if !seen.insert(layer_name.clone()) {
            return Err(Error::bad(format!(
                "ignore lists the mod {layer_name} more than once"
            )));
        }
        resolved.push(layer_name);
    }
    let stamps = issues::stamps_of(profile, &resolved).expect("every mod is in the profile");
    let ignored = IgnoredIssue {
        code: code.to_string(),
        mods: resolved.clone(),
        stamps,
    };
    let manager = &mut profile.manager;
    match (manager.ignored.iter_mut()).find(|old| old.code == code && old.mods == resolved) {
        Some(old) => *old = ignored,
        None => manager.ignored.push(ignored),
    }
    Ok(())
}

/// Stops ignoring the warning `raw_code` for `mods`. A layer that was
/// already removed matches by the name given, so stale entries can be
/// cleared too.
fn unignore_warning(profile: &mut Profile, raw_code: &str, mods: &[String]) -> Result<()> {
    let code = warning_code(raw_code)?;
    if mods.is_empty() {
        return Err(Error::bad("unignore needs at least one mod"));
    }
    let resolved: Vec<String> = mods
        .iter()
        .map(|name| {
            find_layer(profile, name)
                .map(|index| profile.layers[index].name.clone())
                .unwrap_or_else(|_| name.clone())
        })
        .collect();
    profile
        .manager
        .ignored
        .retain(|old| !(old.code == code && old.mods == resolved));
    Ok(())
}

fn group_name(name: &str) -> Result<String> {
    short_name(name, "group")
}

/// The index of the group `name`: its exact name, or else its name in any
/// case.
fn find_group(profile: &Profile, name: &str) -> Result<usize> {
    let groups = &profile.manager.groups;
    let name = name.trim();
    groups
        .iter()
        .position(|group| group.name == name)
        .or_else(|| {
            (groups.iter()).position(|group| group.name.to_lowercase() == name.to_lowercase())
        })
        .ok_or_else(|| {
            Error::bad(format!(
                "the profile has no group {}",
                crate::text::quote(name)
            ))
            .hints(
                "kjk mod list --json lists the groups",
                "call the tool list, which lists the groups",
            )
        })
}

/// The layer names of the mods `names`, each once. A part of the game
/// belongs to no group.
fn group_members(profile: &Profile, names: &[String]) -> Result<Vec<String>> {
    if names.is_empty() {
        return Err(Error::bad("name at least one mod"));
    }
    let mut members: Vec<String> = Vec::new();
    for name in names {
        let layer = &profile.layers[find_layer(profile, name)?];
        if layer.kind.is_foundation() {
            return Err(Error::bad(format!(
                "{} is part of the game, so it belongs to no group",
                layer.name
            )));
        }
        if !members.contains(&layer.name) {
            members.push(layer.name.clone());
        }
    }
    Ok(members)
}

/// Takes the mod `name` out of every group.
fn leave_groups(profile: &mut Profile, name: &str) {
    for group in &mut profile.manager.groups {
        group.mods.retain(|member| member != name);
    }
}

/// Puts the mods of each group in load order.
fn sort_groups(profile: &mut Profile) {
    let places: BTreeMap<&str, usize> = (profile.layers.iter().enumerate())
        .map(|(index, layer)| (layer.name.as_str(), index))
        .collect();
    for group in &mut profile.manager.groups {
        (group.mods).sort_by_key(|name| places.get(name.as_str()).copied().unwrap_or(usize::MAX));
    }
}

/// The file that a `prefer` names: a path such as `override/spells.2da`,
/// or a bare file name that matches the file in any folder.
struct Wanted {
    path: String,
    name: String,
}

impl Wanted {
    fn new(file: &str) -> Wanted {
        let path = file.replace('\\', "/").to_ascii_lowercase();
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        Wanted { path, name }
    }

    fn bare(&self) -> bool {
        !self.path.contains('/')
    }

    /// Whether the file `key`, a path in a mod, is the wanted file.
    fn matches(&self, key: &str) -> bool {
        let key = key.replace('\\', "/").to_ascii_lowercase();
        key == self.path || (self.bare() && key.rsplit('/').next() == Some(self.name.as_str()))
    }

    /// Where a patcher puts the file. A bare name of a module archive goes
    /// to `modules/`, and any other bare name goes to `override/`.
    fn patched_key(&self) -> String {
        if !self.bare() {
            return self.path.clone();
        }
        let folder = match self.name.rsplit('.').next() {
            Some("mod" | "rim" | "erf") => "modules",
            _ => "override",
        };
        format!("{folder}/{}", self.name)
    }
}

/// Whether the patcher in `folder` makes the file. A patcher makes each
/// file of its `tslpatchdata` folder. It also makes each file that one of
/// its `.ini` files names, such as a 2DA file that it edits.
fn patcher_makes(folder: &Path, wanted: &Wanted) -> bool {
    let Ok(index) = vfs::DirIndex::of_mod_folder(folder) else {
        return false;
    };
    index.iter().any(|(key, path)| {
        let Some(inner) = key.strip_prefix("tslpatchdata/") else {
            return false;
        };
        if inner.rsplit('/').next() == Some(wanted.name.as_str()) {
            return true;
        }
        inner.ends_with(".ini")
            && std::fs::read(path).is_ok_and(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .to_ascii_lowercase()
                    .contains(wanted.name.as_str())
            })
    })
}

/// Whether the `.kjkmod` file `path` ships the file.
fn kjkmod_ships(path: &Path, wanted: &Wanted) -> bool {
    vfs::kjkm::KjkmArchive::open(path).is_ok_and(|archive| {
        archive
            .entries()
            .iter()
            .any(|entry| wanted.matches(&entry.path))
    })
}

fn set_foundation(profile: &mut Profile, part: Part, on: bool) {
    let kind = match part {
        Part::Ja => {
            profile.foundation.jedi_academy = Some(on);
            return;
        }
        Part::Override => LayerKind::Override,
        Part::Workshop => LayerKind::Workshop,
    };
    // The last layer of a kind is the one that counts, as in
    // `Profile::uses_layer`.
    match profile
        .layers
        .iter_mut()
        .rev()
        .find(|layer| layer.kind == kind)
    {
        Some(layer) => layer.enabled = on,
        None => {
            let after_install = profile
                .layers
                .iter()
                .position(|layer| layer.kind == LayerKind::Install)
                .map_or(0, |index| index + 1);
            profile.layers.insert(
                after_install,
                ProfileLayer {
                    name: kind.as_str().to_string(),
                    kind,
                    path: None,
                    namespace: None,
                    enabled: on,
                    hidden_files: Vec::new(),
                },
            );
        }
    }
}

/// The ID of the built-in Classic combat mode. A profile's `combat_mode`
/// names the mode with it.
pub use combat_rtwp_types::MOD_ID as CLASSIC_MODE;

/// `mode` as the profile stores it: `ja`, `advanced` or the ID of a mod.
/// `classic` stands for the ID of the built-in Classic mode.
pub(crate) fn combat_mode(mode: &str) -> Result<String> {
    match record::validate_mod_id(mode) {
        Ok(mode) if mode == "classic" => Ok(CLASSIC_MODE.to_string()),
        Ok(mode) => Ok(mode),
        Err(_) => Err(Error::bad(format!(
            "{} is not a combat mode. Use ja, advanced, classic or the ID of a mod that adds one.",
            crate::text::quote(mode)
        ))),
    }
}

/// The name that the player knows for the combat mode `mode`.
fn mode_name(mode: &str) -> &str {
    match mode {
        "ja" => "Jedi Academy",
        "advanced" => "Advanced",
        "classic" | CLASSIC_MODE => "Classic",
        other => other,
    }
}

/// The ID of the Steam Workshop item that `word` names.
fn workshop_id(word: &str) -> Result<u64> {
    word.trim().parse().map_err(|_| {
        Error::bad(format!(
            "{} is not the ID of a Steam Workshop item. The ID is the number at the end of the item's address on Steam.",
            crate::text::quote(word)
        ))
    })
}

/// The Steam Workshop items that `profile` can turn on and off, in the order
/// in which they load: the items that the profile lists, and then the other
/// installed ones in Steam's order. The second answer says whether kjk found
/// the game, because without it kjk does not know which items are installed.
fn workshop_items(profile: &Profile, paths: &Paths) -> Result<(Vec<u64>, bool)> {
    if !profile.game.reads_workshop() {
        return Err(Error::bad(format!(
            "{} reads no Steam Workshop items, so the profile {:?} has none to change.",
            issues::game_name(profile.game),
            profile.name
        )));
    }
    let computer = paths.games.now();
    let install = computer.get(profile.game);
    let installed = install.map_or_else(Vec::new, |install| install.workshop_in(profile));
    let mut items: Vec<u64> = Vec::new();
    let listed =
        (profile.foundation.workshop_items.iter().flatten()).filter_map(|id| workshop_id(id).ok());
    for id in listed.chain(installed.iter().map(|choice| choice.item.id)) {
        if !items.contains(&id) {
            items.push(id);
        }
    }
    Ok((items, install.is_some()))
}

/// The refusal of a Steam Workshop item that is not installed.
fn no_workshop_item(id: u64) -> Error {
    Error::new(
        ErrorCode::ModNotFound,
        format!("Steam has not installed the Workshop item {id}."),
    )
    .hints(
        "kjk mod list --json lists the installed items in setup.workshop.items",
        "call the tool list, which lists the installed items in setup.workshop.items",
    )
}

/// `ids` as the profile stores them, or `None` when there is none.
fn stored_ids(ids: &[u64]) -> Option<Vec<String>> {
    (!ids.is_empty()).then(|| ids.iter().map(u64::to_string).collect())
}

fn set_workshop_item(profile: &mut Profile, paths: &Paths, item: &str, on: bool) -> Result<()> {
    let id = workshop_id(item)?;
    let (items, found_game) = workshop_items(profile, paths)?;
    let mut off: Vec<u64> = (profile.foundation.workshop_off.iter().flatten())
        .filter_map(|id| workshop_id(id).ok())
        .collect();
    let is_off = off.contains(&id);
    // The player can still take an item out of the profile's list after
    // Steam removed the item.
    if found_game && !items.contains(&id) && !(on && is_off) {
        return Err(no_workshop_item(id));
    }
    if is_off != on {
        return Ok(());
    }
    if on {
        off.retain(|other| *other != id);
    } else {
        off.push(id);
        off.sort();
    }
    profile.foundation.workshop_off = stored_ids(&off);
    Ok(())
}

/// Moves the item to its new place, and stores the whole order. An item that
/// is there already changes nothing.
fn move_workshop_item(profile: &mut Profile, paths: &Paths, item: &str, to: &Place) -> Result<()> {
    let id = workshop_id(item)?;
    let (before, _) = workshop_items(profile, paths)?;
    let place = |items: &[u64], id: u64| {
        (items.iter().position(|other| *other == id)).ok_or_else(|| no_workshop_item(id))
    };
    let mut items = before.clone();
    items.remove(place(&items, id)?);
    let index = match to {
        Place::Before(other) | Place::After(other) => {
            let other = workshop_id(other)?;
            if other == id {
                return Ok(());
            }
            place(&items, other)? + usize::from(matches!(to, Place::After(_)))
        }
        Place::Top => 0,
        Place::Bottom => items.len(),
    };
    items.insert(index, id);
    if items != before {
        profile.foundation.workshop_items = stored_ids(&items);
    }
    Ok(())
}
