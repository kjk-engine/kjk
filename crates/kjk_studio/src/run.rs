//! The one way in which an AI's command runs, from the inbox ([`crate::agent`])
//! and from MCP ([`crate::ai`]).
//!
//! A line of an AI runs only when it is in the command table
//! ([`studio_core::table`]). The table says what the line changes. The tool
//! that sent the line and the player's access mode say whether an AI may
//! change that now ([`permit`]). Then the line runs as the same line of
//! `--cmds` does, and the undo step that it makes keeps the name of the AI.
//!
//! A button of the window can put work off to a later frame. The work of an AI
//! is done before its command is answered ([`finish`]), so it is in the undo
//! step of the AI, and the answer says what went wrong.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use mod_manager::access::{Access, Mode, person_only};
use mod_manager::issues::count;
use mod_manager::projects::Project;
use mod_manager::untrusted::{self, metadata};
use mod_manager::{Error, ErrorCode, Paths, own, studio};
use serde_json::Value;
use studio_core::table::{self, Effect, Known};
use studio_core::tools::words_of;
use studio_core::{Target, agent_link};

use crate::file::{Leave, Wish};
use crate::stage::Stage;
use crate::state::{self, EditorState};
use crate::ui::UiState;

/// The name of the changes that come through the inbox. A program that writes
/// the inbox cannot prove its name.
pub(crate) const INBOX: &str = "AI (inbox)";

/// What a command works with.
pub(crate) struct Desk<'a, 'w, 's> {
    pub(crate) state: &'a mut EditorState,
    pub(crate) ui: &'a mut UiState,
    pub(crate) stage: &'a mut Stage<'w, 's>,
    pub(crate) camera_request: &'a mut console::CameraRequest,
    /// Whether AI access is on.
    pub(crate) on: bool,
    /// Whether Studio runs without a window.
    pub(crate) headless: bool,
    /// The link folder, where commands write their files.
    pub(crate) folder: &'a Path,
}

/// Work that a command started and that goes on after its answer.
#[derive(Clone, Debug)]
pub(crate) enum Wait {
    /// A bake, an audit or the test of a script.
    Job(Job),
    /// A picture in `file`. The queue of the pictures writes its ticket.
    Picture {
        file: PathBuf,
        ticket: crate::picture::Ticket,
    },
    /// Studio opens another level or project, or shows the list of projects.
    Leave,
    /// Studio reads files or the character again.
    Reload,
    /// Studio closes.
    Quit,
}

/// Long work of Studio, one of each kind at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Job {
    Bake,
    Audit,
    Script,
}

impl Job {
    /// The work that `words` start.
    fn of(words: &[&str]) -> Option<Job> {
        match words {
            ["bake"] | ["bake", "renew"] => Some(Job::Bake),
            ["audit"] => Some(Job::Audit),
            ["script", "try" | "debug", ..] | ["conversation", "try", ..] => Some(Job::Script),
            _ => None,
        }
    }

    /// Whether the work still goes on.
    pub(crate) fn runs(self, state: &EditorState) -> bool {
        match self {
            Job::Bake => state.bake_job.is_some() || state.bake_request.is_some(),
            Job::Audit => state.audit_job.is_some(),
            Job::Script => state.script_try.is_some(),
        }
    }

    /// What Studio does, for the progress messages.
    pub(crate) fn doing(self) -> &'static str {
        match self {
            Job::Bake => "kjk Studio is baking the lightmaps",
            Job::Audit => "kjk Studio is running the audit for gaps in the walls",
            Job::Script => "kjk Studio is testing the script",
        }
    }
}

/// What a command answered.
#[derive(Debug, Default)]
pub(crate) struct Answer {
    /// The answer in words. It can quote the project.
    pub(crate) says: String,
    /// What a command that writes a file of the link folder wrote.
    pub(crate) json: Option<Value>,
    pub(crate) wait: Option<Wait>,
}

impl Answer {
    fn says(says: impl Into<String>) -> Answer {
        Answer {
            says: says.into(),
            ..Answer::default()
        }
    }

    /// The answer as the inbox and the Agent log show it.
    pub(crate) fn shown(&self) -> String {
        if self.says.is_empty() {
            "ok".to_string()
        } else {
            format!("ok: {}", self.says)
        }
    }
}

/// Why a command did not run.
#[derive(Debug)]
pub(crate) enum No {
    /// The rules of kjk refused it.
    Refused(Error),
    /// The command itself failed. The reason can quote the project.
    Failed(String),
}

impl From<Error> for No {
    fn from(why: Error) -> No {
        No::Refused(why)
    }
}

impl From<String> for No {
    fn from(why: String) -> No {
        No::Failed(why)
    }
}

impl From<&str> for No {
    fn from(why: &str) -> No {
        No::Failed(why.to_string())
    }
}

impl No {
    /// The reason as the inbox and the Agent log show it.
    pub(crate) fn shown(&self) -> String {
        match self {
            No::Refused(error) => format!("{}: {}", error.code.as_str(), error.message),
            No::Failed(why) => why.clone(),
        }
    }

    /// The reason as an MCP error.
    pub(crate) fn error(self) -> Error {
        match self {
            No::Refused(error) => error,
            No::Failed(why) => Error::bad("The command failed in kjk Studio.").quoting(why),
        }
    }
}

/// The folders of the mod manager.
pub(crate) fn paths() -> Result<Paths, Error> {
    kjk_game::profile::manager_paths().ok_or_else(|| {
        Error::new(
            ErrorCode::Io,
            "kjk cannot find its folder. Set KJK_HOME, or run kjk once.",
        )
    })
}

/// The player's choices for AIs.
pub(crate) fn access() -> Result<Access, Error> {
    Access::read(&paths()?)
}

/// Refuses a command with `effect` when an AI may not do that now.
///
/// With Ask first, an AI may change the open project, which stays in Studio's
/// memory until somebody saves it. Only the player saves it. So no file of the
/// mod changes without the player.
pub(crate) fn allowed(effect: Effect, access: Access) -> Result<(), Error> {
    if effect == Effect::Reads {
        return Ok(());
    }
    if effect == Effect::Player {
        return Err(person_only(
            "Only the player runs this command, in kjk Studio's window.",
        ));
    }
    access.allows_ai_changes()?;
    if effect >= Effect::Writes && access.mode == Mode::Ask {
        return Err(person_only(
            "The player chose Ask first, so only the player saves the project and starts work that writes files, in kjk Studio's window.",
        ));
    }
    Ok(())
}

/// Whether `words` add a level to the project, which writes the files of that
/// level at once.
fn adds_level(state: &EditorState, words: &[&str]) -> bool {
    let ["ui", "file", "level", module] = words else {
        return false;
    };
    let levels = state.editor.project.level_list();
    !(levels.iter()).any(|(level, _)| level.eq_ignore_ascii_case(module))
}

/// The command that `words` are, when an AI may run it now and the tool that
/// sent it may change at least `most` ([`studio_core::tools::most`]).
///
/// Every line of an AI comes through here, whichever tool it is from. So a
/// tool never does more than its own description says.
pub(crate) fn permit(state: &EditorState, words: &[&str], most: Effect) -> Result<Known, Error> {
    if let Some(why) = agent_link::refusal(words) {
        return Err(person_only(why));
    }
    let character = state.character_mode;
    let Some(mut known) = table::find(words, character) else {
        let near = table::near(words, character);
        let forms = near.join("; ");
        return Err(if near.is_empty() {
            Error::bad("kjk Studio has no such command.")
                .hint("read the guide topic studio-commands, which lists every command")
        } else {
            Error::bad(own!(
                "kjk Studio does not have the command in this form. These are its forms: {forms}";
                &forms
            ))
        });
    };
    if adds_level(state, words) {
        known.effect = known.effect.max(Effect::Writes);
    }
    allowed(known.effect, access()?)?;
    if known.effect > most {
        return Err(
            Error::bad("This command changes more than the tool that sent it may change.")
                .hint("send the command with studio_run"),
        );
    }
    Ok(known)
}

/// The folder of the mod in My mods that an AI names by its name, its ID or
/// its folder. An AI opens no other folder, because Studio reads and writes the
/// files of the folder that it opens.
pub(crate) fn own_mod(name: &str) -> Result<PathBuf, Error> {
    let paths = paths()?;
    let folder = Path::new(name);
    if !folder.is_absolute() {
        return Ok(studio::find_mod(&paths, name)?.folder);
    }
    match Project::at(&paths, folder)? {
        Some(project) => Ok(project.folder),
        None => Err(Error::new(
            ErrorCode::ModNotFound,
            "An AI can open only mods in My mods, and this folder is not in My mods.",
        )
        .hint("call my_mods, which lists the mods in My mods")),
    }
}

/// Why a command does not leave the project now.
pub(crate) fn asks_player() -> Error {
    person_only("kjk Studio asks the player whether to save the changes of the open project first. Only the player can answer.")
        .hint("studio_status shows in asks_player whether the question is still open")
}

/// The name of what is selected, for the Agent log.
fn selected_name(state: &EditorState) -> String {
    match state.editor.selection().as_slice() {
        [] => "the selection".to_string(),
        [one] => name_of(state, *one),
        more => format!("{} things", more.len()),
    }
}

/// The short name of `target`: its tag, or what Studio's lists call it.
pub(crate) fn name_of(state: &EditorState, target: Target) -> String {
    let tag = match target {
        Target::Object(kind, index) => {
            (state.editor.entry(kind, index)).map(|entry| state.tag_of(&entry))
        }
        _ => None,
    };
    tag.filter(|tag| !tag.is_empty())
        .unwrap_or_else(|| crate::ui::target_label(state, target))
}

/// What the Agent log says that `who` did.
fn told(who: &str, known: &Known, words: &[&str], names: [&str; 2]) -> String {
    if known.row.did.is_empty() {
        return format!("{who} ran {}", words.join(" "));
    }
    let [before, after] = names;
    let did = (known.row.did)
        .replace("{new}", after)
        .replace("{}", before);
    format!("{who} {did}")
}

/// Runs `line` for the AI `who`, and writes it into `log`. The tool that sent
/// the line may change at most `most`.
pub(crate) fn line(
    desk: &mut Desk,
    log: &mut Log,
    (who, id): (&str, Option<&str>),
    line: &str,
    most: Effect,
) -> Result<Answer, No> {
    let owned = words_of(line);
    let words: Vec<&str> = owned.iter().map(String::as_str).collect();
    let before = selected_name(desk.state);
    let (known, done) = match permit(desk.state, &words, most) {
        Ok(known) => (Some(known), run(desk, who, &words)),
        Err(why) => (None, Err(No::Refused(why))),
    };
    let says = match (&known, &done) {
        (Some(known), Ok(_)) => {
            let after = selected_name(desk.state);
            told(who, known, &words, [&before, &after])
        }
        _ => format!("{who} could not run {}", words.join(" ")),
    };
    let answer = match &done {
        Ok(answer) => answer.shown(),
        Err(no) => no.shown(),
    };
    // The player reads in the window what an AI changed, and what failed.
    let changes = known.is_some_and(|known| known.effect >= Effect::Edits);
    match &done {
        Ok(_) if changes => desk.state.say(says.clone()),
        Ok(_) => info!(target: "editor", "{says}: {answer}"),
        Err(_) => desk.state.say(format!("{says}: {answer}")),
    }
    log.push(Entry {
        n: 0,
        who: who.to_string(),
        id: id.map(str::to_string),
        line: line.to_string(),
        ok: done.is_ok(),
        answer,
        says,
    });
    done
}

/// Does `work` with `who` as the one who changes the project. The undo step
/// keeps that name.
pub(crate) fn as_actor<T>(
    state: &mut EditorState,
    who: &str,
    work: impl FnOnce(&mut EditorState) -> T,
) -> T {
    state.editor.set_actor(who);
    let done = work(state);
    state.editor.set_actor(studio_core::editor::YOU);
    done
}

/// Runs `words` with `who` as the one who makes the change.
fn run(desk: &mut Desk, who: &str, words: &[&str]) -> Result<Answer, No> {
    desk.state.editor.set_actor(who);
    // The command's paths are kept to the folders that an AI may use, and it
    // does not publish (`state::save::link_path`).
    desk.state.from_link = true;
    // What the player asked for in this frame stays the player's.
    let players = PutOff::take(desk.state);
    let done = execute(desk, words).and_then(|answer| finish(desk, answer));
    // A command that failed leaves nothing for a later frame.
    PutOff::take(desk.state);
    players.put_back(desk.state);
    desk.state.from_link = false;
    desk.state.editor.set_actor(studio_core::editor::YOU);
    done
}

/// The commands that wait for a system that runs later.
struct PutOff {
    ui: Vec<Vec<String>>,
    commands: Vec<String>,
    character: Vec<Vec<String>>,
    panel: Option<state::PanelMatch>,
}

impl PutOff {
    fn take(state: &mut EditorState) -> PutOff {
        PutOff {
            ui: std::mem::take(&mut state.pending_ui),
            commands: std::mem::take(&mut state.pending_commands),
            character: std::mem::take(&mut state.pending_char_commands),
            panel: state.pending_match.take(),
        }
    }

    fn put_back(self, state: &mut EditorState) {
        state.pending_ui = self.ui;
        state.pending_commands = self.commands;
        state.pending_char_commands = self.character;
        state.pending_match = self.panel;
    }

    fn is_empty(&self) -> bool {
        self.ui.is_empty()
            && self.commands.is_empty()
            && self.character.is_empty()
            && self.panel.is_none()
    }
}

/// Does what the command of an AI put off to a later frame, before the command
/// is answered with `answer`.
fn finish(desk: &mut Desk, mut answer: Answer) -> Result<Answer, No> {
    loop {
        let put_off = PutOff::take(desk.state);
        if put_off.is_empty() {
            return Ok(answer);
        }
        if let Some(wanted) = put_off.panel {
            let scene = desk.stage.scene().ok_or(NOT_DRAWN)?;
            answer.says = state::match_surface(desk.state, scene, wanted)?;
        }
        for words in put_off.ui {
            window(desk, &strs(&words))?;
        }
        for command in put_off.commands {
            let words: Vec<&str> = command.split_whitespace().collect();
            state::command(desk.state, &words, &desk.stage.cameras)?;
        }
        for words in put_off.character {
            let done = character(desk, &strs(&words))?;
            answer.says = done.says;
            answer.wait = answer.wait.or(done.wait);
        }
    }
}

/// Why a command that needs the drawn level failed.
const NOT_DRAWN: &str = "kjk Studio has not drawn the level yet. Send the command again.";

fn strs(words: &[String]) -> Vec<&str> {
    words.iter().map(String::as_str).collect()
}

/// Runs a command for what the window shows (`ui`).
fn window(desk: &mut Desk, words: &[&str]) -> Result<(), No> {
    crate::ui::ui_command(desk.state, desk.ui, words)?;
    crate::ui::take_select(
        desk.state,
        desk.ui,
        desk.camera_request,
        &desk.stage.cameras,
    );
    Ok(())
}

/// Runs a command of the character preview.
fn character(desk: &mut Desk, words: &[&str]) -> Result<Answer, No> {
    let said = (desk.stage)
        .run(words, desk.state, desk.camera_request)
        .ok_or("The character preview has no such command.")?;
    let says = said.strip_prefix("ok: ").ok_or(said.as_str())?.to_string();
    Ok(Answer {
        says,
        wait: reloads(desk),
        json: None,
    })
}

/// The wait for the files or the character that a command asked Studio to
/// read again.
fn reloads(desk: &mut Desk) -> Option<Wait> {
    desk.stage.reloads(desk.state).then(|| {
        // An error from before is not the error of this command.
        desk.state.reload_error = None;
        Wait::Reload
    })
}

/// Leaves the project for `leave`, or says that the player has to answer
/// first.
fn leaves(desk: &mut Desk, leave: Leave) -> Result<Answer, No> {
    let quits = leave == Leave::Quit || (leave == Leave::Picker && desk.headless);
    let says = match leave {
        _ if quits => "kjk Studio is closing",
        Leave::Picker => "kjk Studio is opening the list of projects",
        _ => "kjk Studio is opening it",
    };
    if crate::file::want(desk.state, &mut desk.ui.file, leave) != Wish::Leaves {
        return Err(asks_player().into());
    }
    Ok(Answer {
        says: says.to_string(),
        json: None,
        wait: Some(if quits { Wait::Quit } else { Wait::Leave }),
    })
}

/// The answer of a command for the drawn area's remaster files.
fn remaster(says: impl Into<String>) -> Result<Answer, No> {
    Ok(Answer::says(says))
}

fn execute(desk: &mut Desk, words: &[&str]) -> Result<Answer, No> {
    let listed = |found: usize, file: &str| format!("{} listed in {file}", count(found, "item"));
    match words {
        ["camera", numbers @ ..] if matches!(numbers.len(), 5 | 6) => {
            let at: Vec<f32> = (numbers.iter())
                .map(|word| state::number(word))
                .collect::<Result<_, _>>()?;
            let fov = at.get(5).copied();
            if fov.is_some_and(|fov| !(5.0..=150.0).contains(&fov)) {
                return Err("the field of view goes from 5 to 150 degrees".into());
            }
            desk.camera_request.0 = Some(console::CameraPose {
                position: [at[0], at[1], at[2]],
                yaw: at[3],
                pitch: at[4],
                fov,
            });
            Ok(Answer::default())
        }
        // The area's remaster files read again (`reload_area_data`). The
        // character preview reads its own files again.
        ["reload"] if desk.state.character_mode => {
            desk.state.manual_reload_requested = true;
            Ok(Answer {
                says: "the files are read again".to_string(),
                json: None,
                wait: reloads(desk),
            })
        }
        ["reload"] | ["remaster", "reload"] => remaster(state::reload_area_data(desk.state)?),
        // Load-time work redone in the running Studio (`kjk_game::redo`).
        ["redo", what @ ("scene" | "walls" | "materials" | "ground")] => {
            let state = &mut *desk.state;
            let kind = kjk_game::redo::RedoKind::named(what).ok_or("there is no such redo")?;
            state.redos_asked.push(kind);
            let asked = state.redos.1.get(&kind).copied().unwrap_or(0);
            let waiting = state.redos_asked.iter().filter(|k| **k == kind).count();
            let number = asked + waiting as u32;
            remaster(format!(
                "redo {number} of the {what} is asked; live.json's redos.finished.{what} reaches {number} once it is drawn"
            ))
        }
        // The watcher of the area's remaster files (`watch_area`).
        ["watch", on @ ("on" | "off")] => {
            desk.state.watch = *on == "on";
            remaster(format!("the area's remaster files are watched: {on}"))
        }
        // Every creature drawn in flat grey, or with its own textures again
        // (`scene_build::clay`).
        ["clay", on @ ("on" | "off")] => {
            let on = *on == "on";
            if desk.state.clay != on {
                desk.state.clay = on;
                desk.state.reload_asked = true;
            }
            let how = if on { "on" } else { "off" };
            remaster(format!("creatures are drawn in clay: {how}"))
        }
        // Every creature loops one clip (`scene_build::pose`).
        ["pose", "off"] => {
            if desk.state.pose.take().is_some() {
                desk.state.reload_asked = true;
            }
            remaster("creatures play their own clips")
        }
        ["pose", clip] => {
            let clip = clip.to_ascii_lowercase();
            if desk.state.pose.as_deref() != Some(clip.as_str()) {
                desk.state.pose = Some(clip.clone());
                desk.state.reload_asked = true;
            }
            remaster(format!("creatures loop the clip {clip} where they have it"))
        }
        // Animation time held, or let run (`forward_anim`).
        ["anim", "run"] => {
            desk.state.anim_asked = Some(None);
            remaster("animation time runs with the clock")
        }
        ["anim", seconds] => {
            let seconds = state::number(seconds)?.max(0.0);
            desk.state.anim_asked = Some(Some(seconds));
            remaster(format!("animation time is held at {seconds} s"))
        }
        // The flora drawn as plants or as a map of them.
        ["flora", "view", view @ ("layers" | "kinds" | "plants" | "off")] => {
            use kjk_game::grass_load::FloraView;
            desk.state.flora_view = match *view {
                "layers" => FloraView::Layers,
                "kinds" => FloraView::Kinds,
                _ => FloraView::Plants,
            };
            remaster(format!("the flora is drawn as {view}"))
        }
        ["ground", "view", view] => {
            desk.state.ground_view = kjk_game::ground::GroundView::parse(view)
                .ok_or("ground view takes masks, shade, kotor or off")?;
            remaster(format!("the ground is drawn as {view}"))
        }
        ["hanging", "view", view] => {
            desk.state.hanging_view = kjk_game::hanging::HangingView::parse(view).ok_or("hanging view takes holds, a measure name (up, floor, drop, lip, top, roof, crease, ledge, sky, shade, water, walk, trunk, height, girth) or off")?;
            remaster(format!("the hanging view is {view}"))
        }
        [first, ..] if desk.state.character_mode && crate::character::takes(first) => {
            character(desk, words)
        }
        ["list"] => {
            let (objects, count) = crate::agent::objects(desk.state);
            written(desk, "objects.json", objects, listed(count, "objects.json"))
        }
        ["catalog"] => {
            let (catalog, count) = crate::agent::catalog(desk.state);
            written(desk, "catalog.json", catalog, listed(count, "catalog.json"))
        }
        ["properties"] => {
            let properties = state::property_catalog(desk.state);
            written(
                desk,
                "properties.json",
                properties,
                "properties.json is written",
            )
        }
        ["level"] => {
            let level = state::facts_of(desk.state);
            written(desk, "level.json", level, "level.json is written")
        }
        ["lamps", "list"] => {
            state::find_lamps(desk.state);
            let lamps = crate::agent::lamps(desk.state);
            let says = listed(lamps.len(), "lamps.json");
            written(desk, "lamps.json", lamps.into(), says)
        }
        ["effects", "list", text @ ..] => {
            let effects = state::effects_named(desk.state, &text.join(" "));
            let says = listed(effects.len(), "effects.json");
            written(desk, "effects.json", effects.into(), says)
        }
        // The walkable floor as places a thing can stand on, and a new map's
        // rooms by their bounds.
        ["floormap", rest @ ..] => {
            let cell = rest.first().map_or(Ok(2.0), |cell| state::number(cell))?;
            let map = state::floor_map(desk.state, cell)?;
            let all =
                |name: &str, what: &str| count(map[name].as_array().map_or(0, Vec::len), what);
            let says = format!(
                "{} and {} listed in floor.json",
                all("places", "floor point"),
                all("rooms", "room")
            );
            written(desk, "floor.json", map, says)
        }
        // The details of a thing, named as `select` names it, without selecting
        // it.
        ["details", rest @ ..] => {
            let kept = desk.state.editor.kept_selection();
            let select: Vec<&str> = [&["select"], rest].concat();
            let found = state::command(desk.state, &select, &desk.stage.cameras).and_then(|()| {
                desk.state
                    .editor
                    .selected
                    .ok_or("nothing is named so".into())
            });
            let facts = found.map(|target| state::describe(desk.state, target));
            desk.state.editor.set_selection(kept);
            written(desk, "details.json", facts?, "details.json is written")
        }
        // A conversation of the project as its nodes, to read back what the
        // commands built.
        ["conversation", name, "show"] => {
            let shown = (desk.state.editor.project.conversations)
                .get(&name.to_ascii_lowercase())
                .map(crate::agent::conversation_json)
                .ok_or_else(|| format!("the project has no conversation {name}"))?;
            written(
                desk,
                "conversation.json",
                shown,
                "conversation.json is written",
            )
        }
        ["shot", rest @ ..] => shot(desk, rest),
        ["ground", x, y] => {
            let (x, y) = (state::number(x)?, state::number(y)?);
            let found = state::surfaces_at(desk.state, x, y)
                .ok_or("the level's collision does not build")?;
            Ok(heights(&found).ok_or_else(|| format!("nothing of the level is at {x} {y}"))?)
        }
        // The floor that can be walked on there, without the furniture, walls
        // and roofs that `ground` also finds.
        ["floor", x, y] => {
            let (x, y) = (state::number(x)?, state::number(y)?);
            Ok(heights(&state::walkable_at(desk.state, x, y, None))
                .ok_or_else(|| format!("no walkable floor is at {x} {y}"))?)
        }
        ["frame"] => {
            let selected = desk.state.editor.selected;
            if selected
                .and_then(|target| desk.state.editor.placement(target))
                .is_none()
            {
                return Err("nothing is selected".into());
            }
            crate::ui::frame_selection(desk.state, desk.camera_request, &desk.stage.cameras);
            Ok(Answer::default())
        }
        ["pick", x, y] => {
            let point = Vec2::new(state::number(x)?, state::number(y)?);
            let scene = desk.stage.scene().ok_or(NOT_DRAWN)?;
            let picked = crate::ui::pick_at(desk.state, scene, &desk.stage.cameras, point, false)?;
            Ok(Answer::says(picked))
        }
        ["ui", "file", "open", name] => leaves(desk, Leave::OpenProject(own_mod(name)?)),
        ["ui", "file", "open"] => leaves(desk, Leave::Picker),
        ["ui", "quit"] => leaves(desk, Leave::Quit),
        ["ui", "file", rest @ ..] => {
            let leave = crate::file::other_level(desk.state, rest)?;
            leaves(desk, leave)
        }
        ["ui", rest @ ..] => {
            window(desk, rest)?;
            Ok(Answer::default())
        }
        words => {
            let job = Job::of(words);
            if let Some(job) = job {
                desk.state.ended.remove(&job);
            }
            desk.state.answer = None;
            state::command(desk.state, words, &desk.stage.cameras)?;
            Ok(Answer {
                says: desk.state.answer.take().unwrap_or_else(String::new),
                json: None,
                wait: job.map(Wait::Job),
            })
        }
    }
}

/// Writes `json` as the file `name` of the link folder, and answers `says`. The
/// file has the names and the texts of the mod in the same place as the answer
/// of `studio_query`.
fn written(desk: &Desk, name: &str, json: Value, says: impl Into<String>) -> Result<Answer, No> {
    let file = serde_json::json!({ untrusted::KEY: metadata([("answer", json.clone())]) });
    crate::agent::write_for_ai(desk.folder, name, file)?;
    Ok(Answer {
        says: says.into(),
        json: Some(json),
        wait: None,
    })
}

/// The answer with the heights `found`, when there are any.
fn heights(found: &[f32]) -> Option<Answer> {
    let shown: Vec<String> = found.iter().map(|z| format!("{z:.2}")).collect();
    (!shown.is_empty()).then(|| Answer {
        says: shown.join(" "),
        json: Some(serde_json::json!(found)),
        wait: None,
    })
}

/// A picture of the view alone, with no panel over it (`shot view`), or of the
/// window as the player sees it (`shot`), to a file of the link folder.
fn shot(desk: &mut Desk, words: &[&str]) -> Result<Answer, No> {
    let (bare, words) = match words {
        ["view", rest @ ..] => (true, rest),
        rest => (false, rest),
    };
    let (name, size) = picture_words(words)?;
    let file = desk.folder.join(&name);
    let ticket = crate::picture::Ticket::default();
    desk.state.pictures_asked.push(crate::picture::Asked {
        request: console::PictureRequest {
            path: file.clone(),
            of: None,
            size,
            settle: console::Settle::View,
        },
        bare,
        quit: false,
        ticket: ticket.clone(),
    });
    let without = if bare { ", without the panels" } else { "" };
    Ok(Answer {
        says: format!("{name} is written once the view has settled{without}"),
        json: None,
        wait: Some(Wait::Picture { file, ticket }),
    })
}

/// The file and size of a picture: a file of the link folder, `view.png` when
/// none is named, and the size for a run without a window, the current one when
/// none is named.
fn picture_words(words: &[&str]) -> Result<(String, Option<(u32, u32)>), String> {
    let mut name = None;
    let mut size = None;
    for word in words {
        if let Ok(parsed) = crate::parse_size(word) {
            size = Some(parsed);
        } else if word.ends_with(".png")
            && word.len() > 4
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            && !word.starts_with('.')
            && name.is_none()
        {
            name = Some((*word).to_string());
        } else {
            return Err(
                "shot takes a file of the link folder that ends in .png and a size like \
                 1920x1080, both optional: shot view rock.png 1920x1080"
                    .to_string(),
            );
        }
    }
    Ok((name.unwrap_or_else(|| "view.png".to_string()), size))
}

/// One line of the Agent log.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// The number of the line, which [`Log::push`] sets.
    pub(crate) n: u64,
    /// The AI that sent it.
    pub(crate) who: String,
    /// The id of its batch in the inbox.
    pub(crate) id: Option<String>,
    pub(crate) line: String,
    pub(crate) ok: bool,
    pub(crate) answer: String,
    /// What the AI did, such as "Claude Code moved MetalBox".
    pub(crate) says: String,
}

/// How many lines the Agent log keeps.
const KEPT: usize = 200;

/// The Agent log: what AIs did in this Studio since it started.
#[derive(Debug, Default)]
pub(crate) struct Log {
    entries: std::collections::VecDeque<Entry>,
    count: u64,
}

impl Log {
    pub(crate) fn push(&mut self, entry: Entry) {
        self.count += 1;
        self.entries.push_back(Entry {
            n: self.count,
            ..entry
        });
        while self.entries.len() > KEPT {
            self.entries.pop_front();
        }
    }

    /// A note of Studio itself, which counts as line 0.
    pub(crate) fn note(&mut self, line: &str, answer: &str) {
        self.entries.push_back(Entry {
            n: 0,
            who: INBOX.to_string(),
            id: None,
            line: line.to_string(),
            ok: false,
            answer: answer.to_string(),
            says: answer.to_string(),
        });
    }

    /// How many lines ran or were refused.
    pub(crate) fn count(&self) -> u64 {
        self.count
    }

    /// The lines that the log keeps, oldest first.
    pub(crate) fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.entries.iter()
    }
}
