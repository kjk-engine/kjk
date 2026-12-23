//! The one way in which an AI's command runs, from the inbox ([`crate::agent`])
//! and from MCP ([`crate::ai`]).
//!
//! A line of an AI runs only when it is in the command table
//! ([`studio_core::table`]). The table says what the line changes, and the
//! player's access mode says whether an AI may do that now ([`allowed`]). Then
//! the line runs as the same line of `--cmds` does, and the undo step that it
//! makes keeps the name of the AI.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use kjk_game::scene::FlyCamera;
use mod_manager::access::{Access, Mode, person_only};
use mod_manager::{Error, ErrorCode, Paths};
use serde_json::Value;
use studio_core::table::{self, Effect, Known};
use studio_core::{Target, agent_link};

use crate::state::{self, EditorState};
use crate::ui::UiState;

/// The name of the changes that come through the inbox. A program that writes
/// the inbox cannot prove its name.
pub(crate) const INBOX: &str = "AI (inbox)";

/// What a command works with.
pub(crate) struct Desk<'a, 'w, 's> {
    pub(crate) state: &'a mut EditorState,
    pub(crate) ui: &'a mut UiState,
    pub(crate) cameras:
        &'a Query<'w, 's, (&'static Camera, &'static GlobalTransform), With<FlyCamera>>,
    pub(crate) camera_request: &'a mut console::CameraRequest,
    /// Whether AI access is on.
    pub(crate) on: bool,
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
    /// Studio opens another level or project.
    Leave,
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
            Job::Bake => "kjk Studio works out the light",
            Job::Audit => "kjk Studio looks for holes in the walls",
            Job::Script => "kjk Studio tests the script",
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

/// A line's words. A part between double quotes is one word, spaces and
/// all, so a value can have a space in it. The word `edit` in front, which
/// `--cmds` needs, is left out.
pub(crate) fn words_of(line: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    if words.len() > 1 && words[0] == "edit" {
        words.remove(0);
    }
    words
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
    access.allows_ai_changes()?;
    if effect >= Effect::Writes && access.mode == Mode::Ask {
        return Err(person_only(
            "The player chose Ask first, so only the player saves the project and starts work that writes files, in kjk Studio's window.",
        ));
    }
    Ok(())
}

/// The command that `words` are, when an AI may run it now.
pub(crate) fn known(words: &[&str], character: bool, access: Access) -> Result<Known, Error> {
    if let Some(why) = agent_link::refusal(words) {
        return Err(person_only(why));
    }
    let Some(known) = table::find(words, character) else {
        let near = table::near(words, character);
        return Err(if near.is_empty() {
            Error::bad("kjk Studio has no such command.")
                .hint("read the guide topic studio-commands, which lists every command")
        } else {
            Error::bad(format!(
                "kjk Studio does not have the command in this form. These are its forms: {}",
                near.join("; ")
            ))
        });
    };
    allowed(known.effect, access)?;
    Ok(known)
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

/// Runs `line` for the AI `who`, and writes it into `log`.
pub(crate) fn line(
    desk: &mut Desk,
    log: &mut Log,
    (who, id): (&str, Option<&str>),
    line: &str,
) -> Result<Answer, No> {
    let owned = words_of(line);
    let words: Vec<&str> = owned.iter().map(String::as_str).collect();
    let before = selected_name(desk.state);
    let known = access()
        .and_then(|access| known(&words, desk.state.character_mode, access))
        .map_err(No::Refused);
    let (known, done) = match known {
        Ok(known) => {
            let done = run(desk, who, &words).map_err(No::Failed);
            (Some(known), done)
        }
        Err(no) => (None, Err(no)),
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

/// Runs `words` with `who` as the one who makes the change.
fn run(desk: &mut Desk, who: &str, words: &[&str]) -> Result<Answer, String> {
    desk.state.editor.set_actor(who);
    // The command's paths are kept to the folders that an AI may use, and it
    // does not publish (`state::save::link_path`).
    desk.state.from_link = true;
    let done = execute(desk, words);
    desk.state.from_link = false;
    desk.state.editor.set_actor(studio_core::editor::YOU);
    done
}

fn execute(desk: &mut Desk, words: &[&str]) -> Result<Answer, String> {
    let listed = |count: usize, file: &str| format!("{count} things listed in {file}");
    match words {
        ["camera", numbers @ ..] if numbers.len() == 5 => {
            let at: Vec<f32> = (numbers.iter())
                .map(|word| state::number(word))
                .collect::<Result<_, _>>()?;
            desk.camera_request.0 = Some(console::CameraPose {
                position: [at[0], at[1], at[2]],
                yaw: at[3],
                pitch: at[4],
                fov: None,
            });
            Ok(Answer::default())
        }
        ["reload"] => {
            desk.state.manual_reload_requested = true;
            Ok(Answer::says("the files are read again"))
        }
        [first, ..] if desk.state.character_mode && crate::character::takes(first) => {
            let words = words.iter().map(|word| (*word).to_string()).collect();
            desk.state.pending_char_commands.push(words);
            Ok(Answer::default())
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
        // The walkable floor as places a thing can stand on, and a new map's
        // rooms by their bounds.
        ["floormap", rest @ ..] => {
            let cell = rest.first().map_or(Ok(2.0), |cell| state::number(cell))?;
            let map = state::floor_map(desk.state, cell)?;
            let count = |name: &str| map[name].as_array().map_or(0, Vec::len);
            let says = format!(
                "{} places of the floor and {} rooms listed in floor.json",
                count("places"),
                count("rooms")
            );
            written(desk, "floor.json", map, says)
        }
        // The details of a thing, named as `select` names it, without selecting
        // it.
        ["details", rest @ ..] => {
            let kept = desk.state.editor.kept_selection();
            let select: Vec<&str> = [&["select"], rest].concat();
            let found = state::command(desk.state, &select, desk.cameras).and_then(|()| {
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
            heights(&found).ok_or_else(|| format!("nothing of the level is at {x} {y}"))
        }
        // The floor that can be walked on there, without the furniture, walls
        // and roofs that `ground` also finds.
        ["floor", x, y] => {
            let (x, y) = (state::number(x)?, state::number(y)?);
            heights(&state::walkable_at(desk.state, x, y, None))
                .ok_or_else(|| format!("no walkable floor is at {x} {y}"))
        }
        ["frame"] => {
            let selected = desk.state.editor.selected;
            if selected
                .and_then(|target| desk.state.editor.placement(target))
                .is_none()
            {
                return Err("nothing is selected".into());
            }
            crate::ui::frame_selection(desk.state, desk.camera_request, desk.cameras);
            Ok(Answer::default())
        }
        // A click of the view, as `--cmds` takes it: picked once this frame's
        // panels are done.
        ["pick", x, y] => {
            desk.state.pending_pick = Some(Vec2::new(state::number(x)?, state::number(y)?));
            desk.state.pending_pick_adds = false;
            Ok(Answer::default())
        }
        ["ui", rest @ ..] => {
            if let ["file", ..] = rest {
                desk.ui.file.closed = None;
            }
            crate::ui::ui_command(desk.state, desk.ui, rest)?;
            Ok(Answer {
                wait: match rest {
                    ["quit"] => Some(Wait::Quit),
                    ["file", _, _] => Some(Wait::Leave),
                    _ => None,
                },
                ..Answer::default()
            })
        }
        words => {
            let job = Job::of(words);
            if let Some(job) = job {
                desk.state.ended.remove(&job);
            }
            desk.state.answer = None;
            state::command(desk.state, words, desk.cameras)?;
            Ok(Answer {
                says: desk.state.answer.take().unwrap_or_else(String::new),
                json: None,
                wait: job.map(Wait::Job),
            })
        }
    }
}

/// Writes `json` as the file `name` of the link folder, and answers `says`.
fn written(
    desk: &Desk,
    name: &str,
    json: Value,
    says: impl Into<String>,
) -> Result<Answer, String> {
    let text = serde_json::to_string_pretty(&json).map_err(|error| error.to_string())?;
    let path = desk.folder.join(name);
    crate::write_atomic(&path, text.as_bytes())
        .map_err(|why| format!("{}: {why}", path.display()))?;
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
fn shot(desk: &mut Desk, words: &[&str]) -> Result<Answer, String> {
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
