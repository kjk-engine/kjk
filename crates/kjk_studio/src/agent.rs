//! The link folder of AI access: `live.json`, which shows what Studio works
//! on, and the inbox, where a program without MCP writes commands.
//!
//! AI access is off until the player turns it on ([`crate::ai`]). While it is
//! on, Studio keeps `live.json` in `<kjk's folder>/studio/editor-link/` up to
//! date: the project, the level, the selection as the details panel describes
//! it, the camera, the last messages, and the answers to the commands of AIs.
//! And it runs each line of the files `inbox*.txt` there as a command
//! ([`crate::run`]).
//! `docs/modding-sdk/studio/AGENT.md` describes both. Only programs that can
//! write to the user's own folder can reach the inbox. Nothing listens on the
//! network.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use fmt_odyssey::ResType;
use kjk_game::scene::{FlyCamera, game_to_bevy};
use mod_manager::studio;
use mod_manager::untrusted::{self, metadata};
use serde_json::{Value, json};
use studio_core::Target;
use studio_core::agent_link::{self, SET_ASIDE, inboxes, set_aside};
use studio_core::bus::{Command, CommandSource};
use studio_core::table::Effect;
use studio_core::tools::words_of;

use crate::run::{self, Desk, Entry, INBOX, Log, No};
use crate::state::{self, EditorState};

/// How often Studio writes the state and reads the inbox.
const EVERY: Duration = Duration::from_millis(250);

/// The file `README.md` of the link folder.
const README: &str = "\
# AI access of kjk Studio

An AI app with MCP needs nothing from this folder. Set it up once with
`kjk mod mcp`, and it has the tools of kjk Studio, such as `studio_run`.

A program without MCP writes its commands into a file of this folder with a
name such as `inbox-20261223-1.txt`, one command on each line. The first line
can be `id` and a text, and every answer then repeats that text. kjk Studio
runs the lines and writes the answers to `live.json`.

`kjk mod guide studio-commands` shows the list of all commands.
";

/// The file of the link folder that shows what Studio works on.
const LIVE: &str = "live.json";

/// The selected object, or the level when nothing is selected, as text to
/// paste to an agent: what it is, where it is, the command that selects it
/// again, and everything the details panel knows of it.
pub fn selection_text(
    state: &EditorState,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> String {
    let project = &state.editor.project;
    let mut out = format!(
        "kjk Studio: project {}, {} module {} (area {}){}.\n",
        project.name,
        project.game,
        project.module,
        project.area,
        if state.unsaved() { ", not saved" } else { "" }
    );
    match state.editor.selected {
        Some(target) => {
            let facts = state::describe(state, target);
            if let Some(again) = select_command(state, target) {
                out.push_str(&format!(
                    "Selected: {target:?}. To select it again: {again}\n"
                ));
            } else {
                out.push_str(&format!("Selected: {target:?}.\n"));
            }
            out.push_str(
                &serde_json::to_string_pretty(&facts).unwrap_or_else(|_| facts.to_string()),
            );
            out.push('\n');
        }
        None => out.push_str("Nothing is selected.\n"),
    }
    if let Some((at, yaw, pitch)) = camera_pose(cameras) {
        out.push_str(&format!(
            "Camera: camera {:.2} {:.2} {:.2} {yaw:.1} {pitch:.1}\n",
            at[0], at[1], at[2]
        ));
    }
    out
}

/// The kind and the number of `target`, as `select` takes them.
pub(crate) fn place_words(target: Target) -> String {
    match target {
        Target::Sun => "sun".to_string(),
        Target::Entry => "entry".to_string(),
        Target::Object(kind, index) => format!("{} {index}", state::kind_name(kind)),
        Target::Prop(n) => format!("prop {n}"),
        Target::Panel(n) => format!("panel {n}"),
        Target::Box(n) => format!("box {n}"),
        Target::Room(n) => format!("room {n}"),
        Target::Light(n) => format!("light {n}"),
        Target::Fitted(n) => format!("fitted {n}"),
        Target::Lamp(n) => format!("lamp {n}"),
        Target::Effect(n) => format!("effect {n}"),
    }
}

/// The command that selects `target` again, where there is one.
fn select_command(state: &EditorState, target: Target) -> Option<String> {
    let words = match target {
        Target::Object(kind, index) => {
            let entry = state.editor.entry(kind, index)?;
            let tag = state.tag_of(&entry);
            // A tag that names more than one object selects the first.
            let first = state
                .editor
                .entries()
                .into_iter()
                .find(|other| state.tag_of(other).eq_ignore_ascii_case(&tag))
                .is_some_and(|other| other.kind == kind && other.index == index);
            // An object no tag names alone is named by its kind and place.
            if tag.is_empty() || tag.contains(' ') || !first {
                place_words(target)
            } else {
                tag
            }
        }
        _ => place_words(target),
    };
    Some(format!("edit select {words}"))
}

/// Where the camera is (game space), and its yaw and pitch in degrees.
fn camera_pose(
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Option<([f32; 3], f32, f32)> {
    let (_, eye) = cameras.iter().next()?;
    let to_game = game_to_bevy().inverse();
    let at = to_game * eye.translation();
    let look = (to_game * eye.forward().as_vec3()).normalize_or_zero();
    Some((
        at.to_array(),
        look.y.atan2(look.x).to_degrees(),
        look.z.clamp(-1.0, 1.0).asin().to_degrees(),
    ))
}

/// Where the camera is, for `live.json` and `studio_status`.
pub(crate) fn camera(
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Option<Value> {
    let (at, yaw, pitch) = camera_pose(cameras)?;
    Some(json!({
        "at": at,
        "yaw": yaw,
        "pitch": pitch,
        "command": format!("camera {:.2} {:.2} {:.2} {yaw:.1} {pitch:.1}", at[0], at[1], at[2]),
    }))
}

/// The link folder of this Studio, inside kjk's own folder. A Studio that
/// started with `KJK_EDITOR_LINK=NAME` has one of its own
/// ([`studio::instance`]), so two of them can be open at once.
pub(crate) fn link_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var(name).ok();
    let named = var(studio::VAR);
    Some(studio::link_folder(
        &studio_core::studio_folder(var)?,
        studio::instance(named.as_deref()),
    ))
}

/// The fields of `live.json` with more than names, in which no text of a mod can
/// be. The camera and the selection have numbers and kjk's own words, and
/// `mcp_socket` is a place in kjk's own folder.
const KEPT: &[&str] = &[
    "camera",
    "guide",
    "last_change_by",
    "mcp_socket",
    "selected",
    "selection",
];

/// Writes `answer` as the file `name` of the link folder. An AI reads these
/// files, so each of them goes through the same function as an answer through
/// the pipe ([`untrusted::for_ai`]).
pub(crate) fn write_for_ai(folder: &Path, name: &str, answer: Value) -> Result<(), String> {
    write(folder, name, &for_ai(answer))
}

fn for_ai(answer: Value) -> Value {
    untrusted::for_ai(answer, None, KEPT)
}

fn write(folder: &Path, name: &str, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    let path = folder.join(name);
    crate::write_atomic(&path, text.as_bytes()).map_err(|why| format!("{}: {why}", path.display()))
}

/// The answers of `log`, as `live.json` has them.
fn answers(log: &Log) -> Vec<Value> {
    (log.entries())
        .map(|entry| {
            json!({
                "n": entry.n,
                "ok": entry.ok,
                untrusted::KEY: metadata([
                    ("who", json!(entry.who)),
                    ("id", json!(entry.id)),
                    ("command", json!(entry.line)),
                    ("answer", json!(entry.answer)),
                ]),
            })
        })
        .collect()
}

/// Writes `live.json` for the time while AI access is off. It says so, and
/// where the pipe is.
pub(crate) fn write_off(folder: &Path, place: Option<&Path>, log: &Log) {
    let live = json!({
        "ai_access": false,
        "mcp_socket": place,
        "answered": log.count(),
        "answers": answers(log),
    });
    if let Err(why) = write_for_ai(folder, LIVE, live) {
        warn!(target: "studio", "live.json of the link folder is not written: {why}");
    }
}

/// The most that a line of the inbox may change, as a line of `studio_run`.
const MOST: Effect = Effect::Writes;

/// The link folder while AI access is on.
pub(crate) struct Link {
    pub(crate) folder: PathBuf,
    written: String,
    last: Instant,
    /// The file of the inbox whose lines run.
    file: Option<Inbox>,
    /// How often Studio tried to take each file that it could not take yet.
    blocked: BTreeMap<PathBuf, u32>,
}

/// After how many tries Studio says that it cannot take a file of the inbox.
/// It tries 4 times a second. The program that writes the file can still have
/// it open at the first try.
const STUCK: u32 = 8;

/// What the Agent log says about a file of the inbox that is no text.
const NO_TEXT: &str =
    "This file is not UTF-8 text, so none of its lines ran. Write the lines again as UTF-8.";

/// The lines of one file of the inbox that did not run yet. Some stay while
/// Studio opens the project that one of the lines asked for.
struct Inbox {
    id: Option<String>,
    lines: VecDeque<String>,
    /// The project that the lines are for ([`EditorState::session`]).
    session: u64,
    /// The line that made Studio leave the project, and whether a batch was
    /// open then.
    left: Option<(String, bool)>,
}

impl Link {
    /// Makes the folder ready, with the README for AIs.
    ///
    /// The lines that were written to the inbox while AI access was off do not
    /// run ([`set_aside`]). A line in `log` says that.
    pub(crate) fn open(log: &mut Log) -> Result<Link, String> {
        let folder = link_folder().ok_or("kjk's folder is not known (set KJK_HOME)")?;
        let named = |error: std::io::Error| format!("{}: {error}", folder.display());
        std::fs::create_dir_all(&folder).map_err(named)?;
        std::fs::write(folder.join("README.md"), README).map_err(named)?;
        if set_aside(&folder)? {
            log.note("inbox", SET_ASIDE);
        }
        Ok(Link {
            folder,
            written: String::new(),
            last: Instant::now() - EVERY,
            file: None,
            blocked: BTreeMap::new(),
        })
    }

    /// Runs the commands of the inbox and writes the state, at most every
    /// [`EVERY`].
    pub(crate) fn tick(&mut self, desk: &mut Desk, log: &mut Log, place: Option<&Path>) {
        // Studio leaves the project at the end of this frame, so the next
        // lines wait for what is open then.
        if self.last.elapsed() < EVERY || desk.ui.file.leaves() {
            return;
        }
        self.last = Instant::now();
        self.run_inbox(desk, log);
        self.write_state(desk, log, place);
    }

    /// Runs the files of the inbox in the order of their names. Two programs
    /// that write at once each write a file of their own.
    fn run_inbox(&mut self, desk: &mut Desk, log: &mut Log) {
        if let Some(file) = self.file.take() {
            self.run_file(desk, log, file);
        }
        for inbox in inboxes(&self.folder) {
            // `ui link off` ends AI access, so the lines after it do not run.
            if desk.ui.file.leaves() || desk.ui.ai_wanted == Some(false) {
                return;
            }
            let name =
                (inbox.file_name()).map_or_else(String::new, |name| name.display().to_string());
            match self.take(&inbox) {
                Ok(text) => {
                    self.blocked.remove(&inbox);
                    match text {
                        Ok(text) => {
                            self.run_file(desk, log, Inbox::of(&text, desk.state.session));
                        }
                        Err(why) => log.push(entry(None, &name, Err(why))),
                    }
                }
                // The file is still there, so Studio tries again.
                Err(why) => {
                    let tries = self.blocked.entry(inbox.clone()).or_insert(0);
                    *tries += 1;
                    if *tries == STUCK {
                        log.note(&name, &format!("kjk Studio cannot take this file: {why}"));
                    }
                }
            }
        }
    }

    /// Takes the file `inbox` out of the link folder, and answers with its
    /// text, or with why it has none.
    ///
    /// It is renamed first, so lines that a program writes meanwhile wait for
    /// the next turn.
    fn take(&self, inbox: &Path) -> Result<Result<String, String>, String> {
        let taken = agent_link::taken(&self.folder)?;
        std::fs::rename(inbox, &taken).map_err(|why| why.to_string())?;
        let read = std::fs::read(&taken).map_err(|why| why.to_string());
        let _ = std::fs::remove_file(&taken);
        Ok(read.and_then(|bytes| String::from_utf8(bytes).map_err(|_| NO_TEXT.to_string())))
    }

    /// Runs the lines of `file`. The ones that come after a line that leaves
    /// the project wait here for the project that opens.
    fn run_file(&mut self, desk: &mut Desk, log: &mut Log, mut file: Inbox) {
        if let Some((left, batch)) = file.left.take() {
            // Studio did not open what the lines after it are for.
            let failed = match &desk.ui.file.left {
                _ if desk.state.session != file.session => None,
                Some(Ok(())) => None,
                Some(Err(why)) => Some(why.clone()),
                None => Some(run::asks_player().message.to_string()),
            };
            if let Some(why) = failed {
                // The first answer to the line was that Studio opens it.
                log.push(entry(file.id.as_deref(), &left, Err(why.clone())));
                return file.stops(log, &left, &why);
            }
            file.session = desk.state.session;
            if batch {
                let _ = dispatch(desk, Command::BeginBatch);
            }
        }
        while let Some(line) = file.lines.pop_front() {
            let done = run_line(desk, log, file.id.as_deref(), &line);
            if desk.ui.ai_wanted == Some(false) {
                break;
            }
            let batch = desk.state.bus.agent.batch_start.is_some();
            match done {
                _ if desk.ui.file.leaves() => {
                    file.left = Some((line, batch));
                    self.file = Some(file);
                    break;
                }
                Err(why) if leaves_project(&line) => {
                    file.stops(log, &line, &why);
                    break;
                }
                _ => {}
            }
        }
        // A batch left open closes with the file.
        if desk.state.bus.agent.batch_start.is_some() {
            let _ = end(desk);
        }
    }
}

impl Inbox {
    /// The lines of `text`, for the project that is open as `session`.
    fn of(text: &str, session: u64) -> Inbox {
        let (id, lines) = batch_of(text);
        Inbox {
            id,
            lines,
            session,
            left: None,
        }
    }

    /// Drops the lines that are left, because they are for the project that
    /// `line` did not open, and says so in `log`.
    fn stops(self, log: &mut Log, line: &str, why: &str) {
        for left in self.lines {
            let why = format!("did not run, because `{line}` did not open another project: {why}");
            log.push(entry(self.id.as_deref(), &left, Err(why)));
        }
    }
}

/// Whether `line` opens another level or project.
fn leaves_project(line: &str) -> bool {
    let words = words_of(line);
    matches!(words.as_slice(), [ui, file, ..] if ui == "ui" && file == "file")
}

/// Runs one line of the inbox. `begin` and `end` are the inbox's own: every
/// call through MCP is one undo step by itself.
fn run_line(desk: &mut Desk, log: &mut Log, id: Option<&str>, line: &str) -> Result<(), String> {
    let owned = words_of(line);
    let words: Vec<&str> = owned.iter().map(String::as_str).collect();
    let done = match (words.as_slice(), &desk.state.bus.agent.stopped) {
        (["end"], _) => {
            // The batch ends also when the player has paused AIs since.
            let allowed = run::permit(desk.state, &words, MOST);
            end(desk).and_then(|says| allowed.map(|_| says).map_err(|why| No::from(why).shown()))
        }
        (_, Some(why)) => Err(format!("did not run, because the batch stopped: {why}")),
        (["begin"], _) => match run::permit(desk.state, &words, MOST) {
            Ok(_) => dispatch(desk, Command::BeginBatch),
            Err(why) => Err(No::from(why).shown()),
        },
        _ => {
            let done = run::line(desk, log, (INBOX, id), line, MOST).map_err(|no| no.shown());
            if let Err(why) = &done {
                desk.state.bus.agent.record_error(why);
            }
            return done.map(|_| ());
        }
    };
    let ended = done.as_ref().map(|_| ()).map_err(String::clone);
    log.push(entry(id, line, done));
    ended
}

/// The line of the Agent log about `line` of the inbox.
fn entry(id: Option<&str>, line: &str, done: Result<String, String>) -> Entry {
    let ran = if done.is_ok() { "ran" } else { "could not run" };
    Entry {
        n: 0,
        who: INBOX.to_string(),
        id: id.map(str::to_string),
        line: line.to_string(),
        ok: done.is_ok(),
        answer: done.map_or_else(|why| why, |says| format!("ok: {says}")),
        says: format!("{INBOX} {ran} {line}"),
    }
}

/// Joins the edits since `begin` into one undo step.
fn end(desk: &mut Desk) -> Result<String, String> {
    let done = dispatch(desk, Command::EndBatch);
    desk.state.sync_drafts_from_editor();
    done
}

/// The longest id of a batch, in characters.
const ID: usize = 64;

/// The id of a file of the inbox, when its first line is `id <text>`, and its
/// command lines.
fn batch_of(text: &str) -> (Option<String>, VecDeque<String>) {
    // Some programs on Windows begin a UTF-8 file with this mark.
    let text = text.trim_start_matches('\u{feff}');
    let mut lines: VecDeque<String> = (text.lines().map(str::trim))
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    let id = (lines.front())
        .and_then(|line| line.strip_prefix("id "))
        .map(|id| id.trim().chars().take(ID).collect());
    if id.is_some() {
        lines.pop_front();
    }
    (id, lines)
}

fn dispatch(desk: &mut Desk, command: Command) -> Result<String, String> {
    run::as_actor(desk.state, INBOX, |state| {
        (state.bus)
            .dispatch(&mut state.editor, CommandSource::AgentLink, command)
            .map(|outcome| outcome.message)
    })
}

/// The lamps of the game's rooms that Studio found so far, each with the
/// command that places it.
pub(crate) fn lamps(state: &EditorState) -> Vec<Value> {
    (state.lamp_library.found.iter())
        .map(|lamp| {
            let mesh = if lamp.mesh.is_empty() {
                "-"
            } else {
                &lamp.mesh
            };
            json!({
                "add_command": format!("edit add lamp {} {mesh}", lamp.model),
                "texture": lamp.texture,
            })
        })
        .collect()
}

/// Every name that a command can add or set, by what it is, and how many
/// names there are (`catalog.json`).
#[allow(clippy::too_many_lines)]
pub(crate) fn catalog(state: &EditorState) -> (Value, usize) {
    let setup = &state.setup;
    let rooms: Vec<serde_json::Value> = (setup.rooms.iter())
        .map(|room| match &room.ja {
            Some(ja) => serde_json::json!({
                "model": room.model,
                "ja_level": ja.level,
                "ja_room": ja.room,
            }),
            None => serde_json::json!({"model": room.model, "area": room.area}),
        })
        .collect();
    let lamps = lamps(state);
    // Templates, each with the name the game shows for it. One only
    // another level has says which level: adding it copies it into the
    // project.
    let templates: [(&str, &Vec<String>, ResType); 9] = [
        ("placeables", &setup.placeables, ResType::UTP),
        ("creatures", &setup.creatures, ResType::UTC),
        ("doors", &setup.doors, ResType::UTD),
        ("waypoints", &setup.waypoints, ResType::UTW),
        ("triggers", &setup.triggers, ResType::UTT),
        ("sounds", &setup.sounds, ResType::UTS),
        ("stores", &setup.stores, ResType::UTM),
        ("encounters", &setup.encounters, ResType::UTE),
        ("items", &setup.items, ResType::UTI),
    ];
    let lists: [(&str, &Vec<String>); 3] = [
        ("scripts", &setup.scripts),
        ("modules", &setup.modules),
        ("props", &setup.models),
    ];
    let mut count =
        lists.iter().map(|(_, names)| names.len()).sum::<usize>() + rooms.len() + lamps.len();
    let mut catalog = serde_json::Map::new();
    let elsewhere = state.elsewhere();
    let discovery = kjk_game::discover();
    let mut opened: BTreeMap<String, Option<vfs::resolver::Resolver>> = BTreeMap::new();
    for (list, names, restype) in templates {
        let mut entries = Vec::with_capacity(names.len());
        for name in names {
            let gff = state.template_gff(name, restype);
            entries.push(template_entry(state, name, restype, gff.as_ref(), None));
        }
        for (name, module) in elsewhere.names(restype) {
            let source = opened.entry(module.to_string()).or_insert_with(|| {
                kjk_game::viewer::resolver(&discovery, setup.game, Some(module)).ok()
            });
            let gff = (source.as_ref())
                .and_then(|source| source.read(name, restype))
                .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok());
            entries.push(template_entry(
                state,
                name,
                restype,
                gff.as_ref(),
                Some(module),
            ));
        }
        count += entries.len();
        catalog.insert(list.to_string(), serde_json::json!(entries));
    }
    for (name, names) in lists {
        catalog.insert(name.to_string(), serde_json::json!(names));
    }
    // The kinds of logic block, each with the values it takes in order.
    let blocks: Vec<serde_json::Value> = (studio_core::blocks::KINDS.iter())
        .map(|kind| {
            let values: Vec<&str> = kind.params.iter().map(|(name, _)| *name).collect();
            serde_json::json!({
                "kind": kind.key,
                "does": kind.title,
                "values": values,
                "command": format!(
                    "edit blocks EVENT add {}{}",
                    kind.key,
                    values.iter().map(|_| " VALUE").collect::<String>()
                ),
            })
        })
        .collect();
    catalog.insert("blocks".into(), serde_json::json!(blocks));
    catalog.insert(
            "blocks_note".into(),
            serde_json::json!(
                "EVENT is one of the selected object's events: `details` lists them under behaviour.events. The blocks of an event run in order from the first, and a block that begins with `if` or is `once` stops the rest when it does not hold."
            ),
        );
    catalog.insert(
            "templates_note".into(),
            serde_json::json!(
                "Each template has its name, which a command takes, and `shown`, the name the game shows for it. One with `level` is in that level's files only: adding it copies it into the project with the items, the conversation and the scripts it names."
            ),
        );
    catalog.insert("rooms".into(), serde_json::json!(rooms));
    catalog.insert("ja_skies".into(), serde_json::json!(setup.ja_skies));
    catalog.insert("lamps".into(), serde_json::json!(lamps));
    catalog.insert(
        "lamps_note".into(),
        serde_json::json!(
            "The lamps found so far. Send `lamps list` first to look through the whole install."
        ),
    );
    (Value::Object(catalog), count)
}

/// Everything of the level that a command can select, each with the command
/// that selects it, and how many things there are (`objects.json`).
pub(crate) fn objects(state: &EditorState) -> (Value, usize) {
    let mut listed: Vec<serde_json::Value> = Vec::new();
    // Finding 60: precompute tag counts once so building `objects.json` is O(N)
    // instead of O(N^2).
    let entries = state.editor.entries();
    let mut first_by_tag: BTreeMap<String, (studio_core::Kind, usize)> = BTreeMap::new();
    for entry in &entries {
        let tag = state.tag_of(entry);
        if !tag.is_empty() {
            first_by_tag
                .entry(tag.to_ascii_lowercase())
                .or_insert((entry.kind, entry.index));
        }
    }
    for entry in &entries {
        let target = Target::Object(entry.kind, entry.index);
        let tag = state.tag_of(entry);
        let is_first = !tag.is_empty()
            && !tag.contains(' ')
            && first_by_tag.get(&tag.to_ascii_lowercase()) == Some(&(entry.kind, entry.index));
        let select = if is_first {
            format!("edit select {tag}")
        } else {
            format!(
                "edit select {} {}",
                state::kind_name(entry.kind),
                entry.index
            )
        };
        listed.push(serde_json::json!({
            "target": format!("{target:?}"),
            "name": format!("{tag} ({})", entry.template),
            "position": entry.position,
            "facing": entry.facing,
            "select_command": select,
        }));
    }
    let mut list = |target: Target, name: String| {
        let placed = state.editor.placement(target);
        listed.push(serde_json::json!({
            "target": format!("{target:?}"),
            "name": name,
            "position": placed.map(|(at, _)| at),
            "facing": placed.map(|(_, facing)| facing),
            "select_command": select_command(state, target),
        }));
    };
    let project = &state.editor.project;
    for (at, prop) in project.area_file.props.iter().enumerate() {
        list(Target::Prop(at), format!("{} ({})", prop.name, prop.model));
    }
    for (at, panel) in project.area_file.panels.iter().enumerate() {
        list(
            Target::Panel(at),
            format!("{} ({})", panel.name, panel.texture),
        );
    }
    for (at, shape) in project.area_file.boxes.iter().enumerate() {
        list(Target::Box(at), shape.name.clone());
    }
    for (at, lamp) in project.area_file.lamps.iter().enumerate() {
        list(Target::Lamp(at), lamp.name.clone());
    }
    for (at, light) in project.area_file.lights.iter().enumerate() {
        let label = if light.reason.is_empty() {
            light.name.clone()
        } else {
            light.reason.clone()
        };
        list(Target::Light(at), label);
    }
    if let Some(map) = &project.map {
        for (at, room) in map.rooms.iter().enumerate() {
            list(
                Target::Room(at),
                map_build::kotor::source_model(&room.source),
            );
        }
        list(Target::Entry, "entry".to_string());
    }
    let count = listed.len();
    (Value::Array(listed), count)
}

/// How the last test of a script or a conversation went.
pub(crate) fn last_try(state: &EditorState) -> Option<Value> {
    let tried = state.tried.as_ref()?;
    Some(json!({
        "script": tried.script,
        "on": tried.on,
        "ok": tried.ok,
        "lines": tried.lines.iter().take(200).collect::<Vec<_>>(),
        "debug_stops": tried.stops.len(),
    }))
}

impl Link {
    fn write_state(&mut self, desk: &Desk, log: &Log, place: Option<&Path>) {
        let state = &*desk.state;
        let project = &state.editor.project;
        let selected = state.editor.selected;
        let character_json = desk.stage.character.as_deref().map(|cs| {
            let reload_history: Vec<serde_json::Value> = cs
                .reload_history_ms
                .iter()
                .rev()
                .take(20)
                .map(|(g, t, ms)| {
                    serde_json::json!({
                        "generation": g,
                        "tier": t,
                        "ms": (ms * 100.0).round() / 100.0,
                    })
                })
                .collect();
            serde_json::json!({
                "stage": cs.stage,
                "at": cs.at,
                "yaw_deg": cs.yaw_deg,
                "light_yaw_deg": cs.light_yaw_deg,
                "light_set": cs.light_set,
                "active_clip": cs.active_clip,
                "active_clip_title": cs.active_clip_title(),
                "clip_playing": cs.clip_playing,
                "clip_speed": cs.clip_speed,
                "clip_time": cs.clip_time,
                "reel": {
                    "active": cs.reel.active,
                    "preset": cs.reel.preset.key(),
                    "index": cs.reel.index,
                    "total": cs.reel.steps.len(),
                },
                "debug": cs.debug.label(),
                "face": cs.face.report,
                "compare_vanilla": cs.compare_vanilla,
                "lod": cs.lod_override,
                "last_triptych": cs.last_triptych,
                "stats": cs.stats,
                "available_clips": cs.available_clips.len(),
                "catalog_clips": cs.clip_catalog.len(),
                "ja_clips_available": cs.ja_available,
                "repro": crate::repro::format_repro(cs),
                "reload_history": reload_history,
                "builder": {
                    "name": cs.builder_recipe.name,
                    "recipe_hash": cs.builder_recipe.recipe_hash(),
                    "skin_swatch": cs.builder_recipe.skin_swatch.name(),
                    "skin_texture": cs.builder_recipe.skin_swatch.shared_texture_stem(),
                    "hair_style": cs.builder_recipe.hair_style.name(),
                    "hair_mode": cs.builder_recipe.hair_mode.name(),
                    "eye_color": cs.builder_recipe.eye_color.name(),
                    "equipment": cs.builder_equip.map(|e| e.name()),
                    "last_export": cs.builder_last_export,
                },
            })
        });
        let pictures: Vec<Value> = (state.pictures.iter().rev())
            .map(|outcome| {
                let file = outcome.path.file_name();
                json!({
                    "file": file.map(|name| name.to_string_lossy().into_owned()),
                    "error": outcome.error,
                    "note": outcome.note,
                })
            })
            .collect();
        let timings = json!({
            "frame_ms": (state.timings.frame_ms * 10.0).round() / 10.0,
            "frame_worst_ms": (state.timings.frame_worst_ms * 10.0).round() / 10.0,
            "redraw_ms": state.timings.redraw_ms.round(),
            "save_ms": state.timings.save_ms.round(),
        });
        let mut live = json!({
            "ai_access": true,
            "mcp_socket": place,
            "game": project.game,
            "module": project.module,
            "area": project.area,
            "new_map": project.map.is_some(),
            "unsaved": state.unsaved(),
            "selected": selected.map(|target| format!("{target:?}")),
            "selection": state
                .editor
                .selection()
                .iter()
                .map(|target| format!("{target:?}"))
                .collect::<Vec<_>>(),
            "camera": camera(&desk.stage.cameras),
            "last_change_by": state.editor.last_by(),
            "trying": state.script_try.as_ref().map(|run| run.script.clone()),
            "recovery_found": state.recovery.is_some(),
            "lights_own": state::lights_own(state),
            "levels_own": state::levels_own(state),
            "markers_hidden": state
                .hidden
                .iter()
                .map(|kind| state::kind_name(*kind))
                .collect::<Vec<_>>(),
            "auditing": state.audit_job.is_some(),
            "baking": state.bake_job.is_some(),
            "bake_stale": state::bake_stale(state),
            "timings": timings,
            "light_view": format!("{:?}", state.light_view),
            "reload_generation": state.reload_generation,
            "last_reload_ms": (state.last_reload_ms * 100.0).round() / 100.0,
            "last_reload_tier": state.last_reload_tier,
            "answered": log.count(),
            "answers": answers(log),
            "guide": "Run kjk mod guide studio-commands to see the list of all commands.",
        });
        let kinds_own: Vec<String> = (state::kinds_own(state).iter())
            .map(|kind| format!("{} on {}s", kind.texture, kind.on.word()))
            .collect();
        let bake_job = (state.bake_job.as_ref())
            .map(|job| json!({ "label": job.label, "status": job.status }));
        live[untrusted::KEY] = metadata([
            ("project", json!(project.name)),
            ("folder", json!(project.folder)),
            (
                "select_command",
                json!(selected.and_then(|target| select_command(state, target))),
            ),
            (
                "details",
                json!(selected.map(|target| state::describe(state, target))),
            ),
            ("messages", json!(state.messages)),
            ("script_errors", json!(state.script_errors)),
            ("last_try", json!(last_try(state))),
            ("kinds_own", json!(kinds_own)),
            ("audit", json!(state.audit)),
            ("bake_job", json!(bake_job)),
            ("bake_shown", json!(state.bake)),
            ("bake_kept", json!(state::bake_kept(state))),
            ("reload_error", json!(state.reload_error)),
            ("character", json!(character_json)),
            ("pictures", json!(pictures)),
        ]);
        let live = for_ai(live);
        let text = live.to_string();
        if text != self.written && write(&self.folder, LIVE, &live).is_ok() {
            self.written = text;
        }
    }
}

/// One template in `catalog.json`: its name, the name the game shows for
/// it, a creature's level, and the level whose files alone hold it.
fn template_entry(
    state: &EditorState,
    name: &str,
    restype: ResType,
    gff: Option<&fmt_odyssey::gff::Gff>,
    module: Option<&str>,
) -> serde_json::Value {
    let talk = state.setup.talk.as_deref();
    let line = |strref: u32| {
        talk?
            .text(strref)
            .map(|text| studio_core::game_text(text).trim().to_string())
    };
    let mut entry = serde_json::Map::new();
    entry.insert("name".into(), serde_json::json!(name));
    if let Some(gff) = gff {
        let shown = ["FirstName", "LocName", "LocalizedName"]
            .iter()
            .map(|label| studio_core::fields::name_of(gff, label, &line))
            .find(|shown| !shown.is_empty())
            .unwrap_or_else(String::new);
        entry.insert("shown".into(), serde_json::json!(shown));
        if restype == ResType::UTC {
            let level: u32 = (studio_core::fields::classes(gff).iter())
                .map(|(_, levels, _)| u32::from(*levels))
                .sum();
            entry.insert("creature_level".into(), serde_json::json!(level));
        }
    }
    if let Some(module) = module {
        entry.insert("level".into(), serde_json::json!(module));
    } else if let Some(from) = state::mod_tag(state, name, restype) {
        entry.insert("from".into(), serde_json::json!(from));
    }
    serde_json::Value::Object(entry)
}

/// A conversation as an AI sees it (`conversation.json`): its
/// starting lines, and every line and reply by its number, with its text,
/// its scripts, its journal entry and where it leads.
pub(crate) fn conversation_json(gff: &fmt_odyssey::gff::Gff) -> serde_json::Value {
    let dlg = fmt_odyssey::dlg::Dlg::read(&gff.root);
    let own = |text: &fmt_odyssey::gff::LocString| {
        (text.strings.first()).map_or_else(String::new, |(_, bytes)| studio_core::game_text(bytes))
    };
    let links = |links: &[fmt_odyssey::dlg::Link]| -> Vec<serde_json::Value> {
        links
            .iter()
            .map(|link| {
                serde_json::json!({
                    "to": link.index,
                    "condition": link.active.script,
                    "shown_elsewhere": link.is_child,
                })
            })
            .collect()
    };
    let nodes = |nodes: &[fmt_odyssey::dlg::Node], leads: &str| -> Vec<serde_json::Value> {
        nodes
            .iter()
            .enumerate()
            .map(|(at, node)| {
                let mut shown = serde_json::Map::new();
                shown.insert("number".into(), serde_json::json!(at));
                shown.insert("text".into(), serde_json::json!(own(&node.text)));
                if node.text.strref != u32::MAX {
                    shown.insert(
                        "talk_table_line".into(),
                        serde_json::json!(node.text.strref),
                    );
                }
                if !node.script.script.is_empty() {
                    shown.insert("script".into(), serde_json::json!(node.script.script));
                }
                if !node.quest.is_empty() {
                    shown.insert(
                        "journal".into(),
                        serde_json::json!({"quest": node.quest, "entry": node.quest_entry}),
                    );
                }
                if !node.speaker.is_empty() {
                    shown.insert("speaker".into(), serde_json::json!(node.speaker));
                }
                shown.insert(leads.into(), serde_json::json!(links(&node.links)));
                serde_json::Value::Object(shown)
            })
            .collect()
    };
    serde_json::json!({
        "note": "A line is what the conversation's owner says. A reply is what the player may answer. A line leads to the replies offered after it, and a reply leads to the lines tried after it, the first whose condition holds being said.",
        "screen": match (dlg.kind, dlg.computer) {
            (fmt_odyssey::dlg::Kind::Computer, 0) => "computer",
            (fmt_odyssey::dlg::Kind::Computer, _) => "rakatan",
            _ => "talk",
        },
        "starts_with_lines": links(&dlg.starts),
        "lines": nodes(&dlg.entries, "replies"),
        "replies": nodes(&dlg.replies, "lines"),
        "script_at_end": dlg.on_end,
        "script_when_cut_short": dlg.on_abort,
    })
}
