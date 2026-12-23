//! Working with an agent (Claude, or any program on this machine): the
//! selection copied as text, and the agent link.
//!
//! The link is off until the toolbar's Agent link (or `KJK_EDITOR_LINK=1`)
//! turns it on. While it is on, the editor keeps `live.json` in
//! `<kjk's folder>/studio/editor-link/` up to date: the project, the level, the
//! selection as the details panel describes it, the camera, the last
//! messages, and the answers to the agent's commands. And it runs each line
//! an agent writes to `inbox.txt` there as a command, as `--cmds` runs
//! them. A line is an `edit` command (`docs/LEVEL-EDIT.md`, "Commands"), a
//! `ui` command, or one of the link's own, which `run_inbox` matches and
//! `docs/LEVEL-EDIT-AGENT.md` describes. Those are `camera`, `frame` and
//! `pick` for the view, `begin` and `end` for a batch that is one undo
//! step, `ground` and `floor` for heights, and the ones that write a file
//! of the folder (`list`, `level`, `details`, `catalog`, `properties`,
//! `floormap`, `conversation NAME show` and `shot`). Only programs that
//! can write to the user's own folder can reach it. Nothing listens on the
//! network.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use fmt_odyssey::ResType;
use kjk_game::scene::{FlyCamera, game_to_bevy};
use studio_core::Target;

use crate::state::{self, EditorState};

/// The variable that turns the link on as the editor starts (`1`), or
/// turns it on with a folder of its own (any other name, `Link::folder`).
pub const VAR: &str = "KJK_EDITOR_LINK";

/// How often the link writes the state and reads the inbox.
const EVERY: Duration = Duration::from_millis(250);

/// How many answers to commands `live.json` keeps.
const ANSWERS: usize = 200;

/// Built-in quick reference written to `README.md` inside the agent link folder.
const GUIDE: &str = "\
# kjk Studio Agent Link\n\n\
Write one command per line into `inbox.txt` inside this folder. kjk Studio\n\
polls `inbox.txt`, runs each command through its unified command bus, and\n\
writes the results to `live.json` (plus `objects.json` for the current level).\n\n\
Use `begin` and `end` around a batch of edits so they collapse into a single\n\
undo step and stop cleanly on the first error.\n\n\
See `docs/modding-sdk/studio/AGENT.md` and `docs/modding-sdk/studio/GUIDE.md`\n\
for the complete command reference.\n";

fn readme() -> String {
    GUIDE.to_string()
}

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

/// The command that selects `target` again, where there is one.
fn select_command(state: &EditorState, target: Target) -> Option<String> {
    Some(match target {
        Target::Sun => "select sun".to_string(),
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
                format!("edit select {} {index}", state::kind_name(kind))
            } else {
                format!("edit select {tag}")
            }
        }
        Target::Prop(n) => format!("edit select prop {n}"),
        Target::Panel(n) => format!("edit select panel {n}"),
        Target::Box(n) => format!("edit select box {n}"),
        Target::Room(n) => format!("edit select room {n}"),
        Target::Entry => "edit select entry".to_string(),
        Target::Light(n) => format!("edit select light {n}"),
        Target::Fitted(n) => format!("edit select fitted {n}"),
        Target::Lamp(n) => format!("edit select lamp {n}"),
        Target::Effect(n) => format!("edit select effect {n}"),
    })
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

/// The agent link, while it is on.
pub struct Link {
    pub folder: PathBuf,
    written: String,
    last: Instant,
    /// The last answers: each command's number, its line and its answer.
    answers: VecDeque<(u64, String, String)>,
    /// How many commands the link has answered since it was turned on: the
    /// number of the last one.
    answered: u64,
    /// Per-instance agent-link state (batch tracking, stopped-batch guard, and
    /// inbox retention; findings 46 and 47).
    link_state: studio_core::agent_link::AgentLinkState,
    /// A command turned the link off (`ui link off`): the window drops it
    /// once this turn's answers are written.
    pub(crate) off: bool,
}

/// The file and size of a picture the link asks for (`shot [view] [NAME.png]
/// [WIDTHxHEIGHT]`): a file of the link's folder, `view.png` when none is
/// named, and the size for a run without a window, the current one when
/// none is named.
fn picture_words(words: &[&str]) -> Result<(String, Option<(u32, u32)>), String> {
    let usage = "shot takes a file of the link's folder ending in .png and a size like \
                 1920x1080, both optional: shot view rock.png 1920x1080";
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
            return Err(usage.to_string());
        }
    }
    Ok((name.unwrap_or_else(|| "view.png".to_string()), size))
}

/// A line's words. A part between double quotes is one word, spaces and
/// all, so a value can have a space in it.
fn words_of(line: &str) -> Vec<String> {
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
    words
}

impl Link {
    /// The link's folder: `studio/editor-link` in kjk's own folder. An editor
    /// started with `KJK_EDITOR_LINK=NAME` (any name but `1`, of letters,
    /// digits, `-` and `_`) has `studio/editor-link-NAME`, so two editors open
    /// at once each have a folder of their own.
    pub fn folder() -> Option<PathBuf> {
        let named = std::env::var(VAR).ok().filter(|name| {
            !name.is_empty()
                && name != "1"
                && name.len() <= 32
                && (name.bytes()).all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        });
        let name = match named {
            Some(name) => format!("editor-link-{name}"),
            None => "editor-link".to_string(),
        };
        studio_core::studio_folder(|var| std::env::var(var).ok()).map(|folder| folder.join(name))
    }

    /// Turns the link on: its folder made, with the README for agents.
    ///
    /// The lines written to `inbox.txt` while the link was off do not run
    /// (`studio_core::agent_link::set_aside`), unless `keep_inbox` is true on
    /// this instance's [`studio_core::agent_link::AgentLinkState`]. Answer
    /// number 0 says that they were set aside.
    pub fn open(keep_inbox: bool) -> Result<Link, String> {
        let folder = Link::folder().ok_or("kjk's folder is not known (set KJK_HOME)")?;
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        std::fs::write(folder.join("README.md"), readme())
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        let link_state = studio_core::agent_link::AgentLinkState::new(keep_inbox);
        let mut answers = VecDeque::new();
        if studio_core::agent_link::set_aside(&folder, link_state.keep_inbox)? {
            answers.push_back((
                0,
                "inbox.txt".to_string(),
                studio_core::agent_link::SET_ASIDE.to_string(),
            ));
        }
        Ok(Link {
            folder,
            written: String::new(),
            last: Instant::now() - EVERY,
            answers,
            answered: 0,
            link_state,
            off: false,
        })
    }

    /// Number of inbox commands answered in this session.
    pub(crate) fn answered_count(&self) -> u64 {
        self.answered
    }

    /// Whether a `begin`/`end` undo batch is currently open.
    pub(crate) fn batch_open(&self) -> bool {
        self.link_state.batch_start.is_some()
    }

    /// Recent `(sequence, command, answer)` entries for the Agent workspace log.
    pub(crate) fn recent_answers(&self) -> &VecDeque<(u64, String, String)> {
        &self.answers
    }

    /// Runs the inbox's commands and writes the state, at most every
    /// `EVERY`.
    pub fn tick(
        &mut self,
        state: &mut EditorState,
        ui: &mut crate::ui::UiState,
        cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
        camera_request: &mut console::CameraRequest,
        char_state: Option<&crate::character::CharacterState>,
    ) {
        if self.last.elapsed() < EVERY {
            return;
        }
        self.last = Instant::now();
        self.run_inbox(state, ui, cameras, camera_request);
        self.write_state(state, cameras, char_state);
    }

    fn run_inbox(
        &mut self,
        state: &mut EditorState,
        ui: &mut crate::ui::UiState,
        cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
        camera_request: &mut console::CameraRequest,
    ) {
        let inbox = self.folder.join("inbox.txt");
        // Taken first, so lines the agent writes meanwhile wait for the
        // next turn.
        let taken = self.folder.join("inbox.taken");
        if std::fs::rename(&inbox, &taken).is_err() {
            return;
        }
        let text = std::fs::read_to_string(&taken).unwrap_or_else(|_| String::new());
        let _ = std::fs::remove_file(&taken);
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let owned = words_of(line);
            let words: Vec<&str> = owned.iter().map(String::as_str).collect();
            let words = match words.as_slice() {
                ["edit", rest @ ..] => rest.to_vec(),
                _ => words,
            };
            // Check stopped-batch guard, nested `begin`, and agent refusals
            // BEFORE `camera` and `begin` (finding 47).
            let answer = if let Err(why) = self.link_state.allow_command(&words) {
                if studio_core::agent_link::refusal(&words).is_some() {
                    self.link_state.record_error(line);
                }
                why
            } else {
                match words.as_slice() {
                    ["reload"] if state.character_mode => {
                        state.manual_reload_requested = true;
                        "ok: reloading assets".to_string()
                    }
                    ["camera", "preset", name] if state.character_mode => {
                        state.pending_char_commands.push(vec![
                            "camera".into(),
                            "preset".into(),
                            (*name).into(),
                        ]);
                        format!("ok: camera preset {name}")
                    }
                    ["lighting", ..]
                    | ["light_yaw", ..]
                    | ["stage", ..]
                    | ["character", ..]
                    | ["clip", ..]
                    | ["talk", ..]
                    | ["speech", ..]
                    | ["eyelids", ..]
                    | ["physics", ..]
                    | ["debug", ..]
                        if state.character_mode =>
                    {
                        state
                            .pending_char_commands
                            .push(words.iter().map(|w| (*w).to_string()).collect());
                        format!("ok: {}", words.join(" "))
                    }
                    ["camera", numbers @ ..] if matches!(numbers.len(), 5 | 6) => {
                        let parsed: Vec<f32> =
                            numbers.iter().filter_map(|n| n.parse().ok()).collect();
                        let fov_ok = parsed.get(5).is_none_or(|f| (5.0..=150.0).contains(f));
                        if parsed.len() == numbers.len()
                            && parsed.iter().all(|n| n.is_finite())
                            && fov_ok
                        {
                            camera_request.0 = Some(console::CameraPose {
                                position: [parsed[0], parsed[1], parsed[2]],
                                yaw: parsed[3],
                                pitch: parsed[4],
                                fov: parsed.get(5).copied(),
                            });
                            "ok".to_string()
                        } else {
                            self.link_state.record_error(line);
                            "camera takes five or six numbers: X Y Z YAW PITCH [FOV], the field of view in degrees from 5 to 150".to_string()
                        }
                    }
                    // The edits from `begin` to `end` are one undo step (routed through
                    // AgentLinkState and CommandBus, finding 47).
                    ["begin"] => match self.link_state.begin_batch(state.editor.state_id()) {
                        Ok(()) => match state.bus.dispatch(
                            &mut state.editor,
                            studio_core::bus::CommandSource::AgentLink,
                            studio_core::bus::Command::BeginBatch,
                        ) {
                            Ok(_) => "ok".to_string(),
                            Err(why) => {
                                self.link_state.batch_start = None;
                                why
                            }
                        },
                        Err(why) => why,
                    },
                    ["end"] => match self.link_state.end_batch() {
                        Ok((_start, stopped)) => {
                            let outcome = state.bus.dispatch(
                                &mut state.editor,
                                studio_core::bus::CommandSource::AgentLink,
                                studio_core::bus::Command::EndBatch,
                            );
                            let summary = outcome.map(|o| o.message).unwrap_or_else(|e| e);
                            match stopped {
                                None => format!("ok: {summary}"),
                                Some(line) => format!(
                                    "the batch stopped at `{line}`: {summary}, and the commands \
                                     after it did not run"
                                ),
                            }
                        }
                        Err(why) => why,
                    },
                    ["catalog"] => match self.write_catalog(state) {
                        Ok(count) => format!("ok: {count} names listed in catalog.json"),
                        Err(why) => {
                            self.link_state.record_error(line);
                            why
                        }
                    },
                    ["properties"] => {
                        match self.write_json("properties.json", &state::property_catalog(state)) {
                            Ok(()) => "ok: properties.json is written".to_string(),
                            Err(why) => {
                                self.link_state.record_error(line);
                                why
                            }
                        }
                    }
                    ["level"] => match self.write_json("level.json", &state::facts_of(state)) {
                        Ok(()) => "ok: level.json is written".to_string(),
                        Err(why) => why,
                    },
                    // The walkable floor as places a thing can stand on, and a
                    // new map's rooms by their bounds.
                    ["floormap", rest @ ..] => {
                        let cell = match rest {
                            [] => Ok(2.0),
                            [cell] => state::number(cell),
                            _ => {
                                Err("floormap takes how far apart the places are, in metres".into())
                            }
                        };
                        match cell.and_then(|cell| state::floor_map(state, cell)) {
                            Ok(map) => {
                                let places = map["places"].as_array().map_or(0, Vec::len);
                                let rooms = map["rooms"].as_array().map_or(0, Vec::len);
                                match self.write_json("floor.json", &map) {
                                    Ok(()) => format!(
                                        "ok: {places} places of the floor and {rooms} rooms listed in floor.json"
                                    ),
                                    Err(why) => why,
                                }
                            }
                            Err(why) => why,
                        }
                    }
                    // The details of a thing, named as `select` names it,
                    // without selecting it.
                    ["details", rest @ ..] if !rest.is_empty() => {
                        let kept = state.editor.kept_selection();
                        let mut select = vec!["select"];
                        select.extend(rest.iter().copied());
                        let found = state::command(state, &select, cameras).and_then(|()| {
                            state.editor.selected.ok_or("nothing is named so".into())
                        });
                        let answer = match found {
                            Ok(target) => {
                                let facts = state::describe(state, target);
                                match self.write_json("details.json", &facts) {
                                    Ok(()) => "ok: details.json is written".to_string(),
                                    Err(why) => why,
                                }
                            }
                            Err(why) => why,
                        };
                        state.editor.set_selection(kept);
                        answer
                    }
                    // A conversation of the project as its nodes, to read back
                    // what the commands built.
                    ["conversation", name, "show"] => {
                        match (state.editor.project.conversations)
                            .get(&name.to_ascii_lowercase())
                            .map(conversation_json)
                        {
                            Some(shown) => match self.write_json("conversation.json", &shown) {
                                Ok(()) => "ok: conversation.json is written".to_string(),
                                Err(why) => why,
                            },
                            None => format!("the project has no conversation {name}"),
                        }
                    }
                    // The area's remaster files read again (`reload_area_data`).
                    ["reload"] | ["remaster", "reload"] => match state::reload_area_data(state) {
                        Ok(answer) => answer,
                        Err(why) => {
                            self.link_state.record_error(line);
                            why
                        }
                    },
                    // Load-time work redone in the running Studio
                    // (`kjk_game::redo`).
                    ["redo", what] => match kjk_game::redo::RedoKind::named(what) {
                        Some(kind) => {
                            state.redos_asked.push(kind);
                            let asked = state.redos.1.get(&kind).copied().unwrap_or(0);
                            let waiting = state.redos_asked.iter().filter(|k| **k == kind).count();
                            let number = asked + waiting as u32;
                            format!(
                                "ok: redo {number} of the {what} is asked; live.json's redos.finished.{what} reaches {number} once it is drawn"
                            )
                        }
                        None => {
                            self.link_state.record_error(line);
                            "redo takes scene, walls, materials or ground".to_string()
                        }
                    },
                    ["redo", ..] => {
                        self.link_state.record_error(line);
                        "redo takes scene, walls, materials or ground".to_string()
                    }
                    // The watcher of the area's remaster files (`watch_area`).
                    ["watch", on @ ("on" | "off")] => {
                        state.watch = *on == "on";
                        format!("ok: the area's remaster files are watched: {on}")
                    }
                    ["watch", ..] => {
                        self.link_state.record_error(line);
                        "watch takes on or off".to_string()
                    }
                    // Every creature drawn in flat grey, or with its own
                    // textures again (`scene_build::clay`).
                    ["clay", on @ ("on" | "off")] => {
                        let on = *on == "on";
                        if state.clay != on {
                            state.clay = on;
                            state.reload_asked = true;
                        }
                        format!(
                            "ok: creatures are drawn in clay: {}",
                            if on { "on" } else { "off" }
                        )
                    }
                    ["clay", ..] => {
                        self.link_state.record_error(line);
                        "clay takes on or off".to_string()
                    }
                    // Every creature loops one clip (`scene_build::pose`).
                    ["pose", "off"] => {
                        if state.pose.take().is_some() {
                            state.reload_asked = true;
                        }
                        "ok: creatures play their own clips".to_string()
                    }
                    ["pose", clip] => {
                        let clip = clip.to_ascii_lowercase();
                        if state.pose.as_deref() != Some(clip.as_str()) {
                            state.pose = Some(clip.clone());
                            state.reload_asked = true;
                        }
                        format!("ok: creatures loop the clip {clip} where they have it")
                    }
                    ["pose", ..] => {
                        self.link_state.record_error(line);
                        "pose takes a clip's name, or off".to_string()
                    }
                    // Animation time held, or let run (`forward_anim`).
                    ["anim", "run"] => {
                        state.anim_asked = Some(None);
                        "ok: animation time runs with the clock".to_string()
                    }
                    ["anim", seconds] if seconds.parse::<f32>().is_ok_and(f32::is_finite) => {
                        let seconds = seconds.parse::<f32>().unwrap_or(0.0).max(0.0);
                        state.anim_asked = Some(Some(seconds));
                        format!("ok: animation time is held at {seconds} s")
                    }
                    ["anim", ..] => {
                        self.link_state.record_error(line);
                        "anim takes a time in seconds, or run".to_string()
                    }
                    // The flora drawn as plants or as a map of them.
                    ["flora", "view", view] => {
                        use kjk_game::grass_load::FloraView;
                        let chosen = match *view {
                            "layers" => Some(FloraView::Layers),
                            "kinds" => Some(FloraView::Kinds),
                            "off" | "plants" => Some(FloraView::Plants),
                            _ => None,
                        };
                        match chosen {
                            Some(chosen) => {
                                state.flora_view = chosen;
                                format!("ok: the flora is drawn as {view}")
                            }
                            None => {
                                self.link_state.record_error(line);
                                "flora view takes layers, kinds or off".to_string()
                            }
                        }
                    }
                    ["ground", "view", view] => match kjk_game::ground::GroundView::parse(view) {
                        Some(chosen) => {
                            state.ground_view = chosen;
                            format!("ok: the ground is drawn as {view}")
                        }
                        None => {
                            self.link_state.record_error(line);
                            "ground view takes masks, shade, kotor or off".to_string()
                        }
                    },
                    ["hanging", "view", view] => {
                        match kjk_game::hanging::HangingView::parse(view) {
                            Some(chosen) => {
                                state.hanging_view = chosen;
                                format!("ok: the hanging view is {view}")
                            }
                            None => {
                                self.link_state.record_error(line);
                                "hanging view takes holds, a measure name (up, floor, drop, lip, top, roof, crease, ledge, sky, shade, water, walk, trunk, height, girth) or off".to_string()
                            }
                        }
                    }
                    // A picture of the view alone, with no panel over it
                    // (`shot view`), or of the window as the person sees it
                    // (`shot`), to a file of the link's folder, at a size.
                    ["shot", rest @ ..] => {
                        let (bare, rest) = match rest {
                            ["view", rest @ ..] => (true, rest),
                            rest => (false, rest),
                        };
                        match picture_words(rest) {
                            Ok((name, size)) => {
                                let path = self.folder.join(&name);
                                state.pictures_asked.push(crate::picture::Asked {
                                    request: console::PictureRequest {
                                        path,
                                        of: None,
                                        size,
                                        settle: console::Settle::View,
                                    },
                                    bare,
                                    quit: false,
                                });
                                format!(
                                    "ok: {name} is written once the view has settled{}",
                                    if bare { ", without the panels" } else { "" }
                                )
                            }
                            Err(why) => {
                                self.link_state.record_error(line);
                                why
                            }
                        }
                    }
                    ["ground", x, y] => match (state::number(x), state::number(y)) {
                        (Ok(x), Ok(y)) => match state::surfaces_at(state, x, y) {
                            Some(found) if found.is_empty() => {
                                format!("nothing of the level is at {x} {y}")
                            }
                            Some(found) => {
                                let heights: Vec<String> =
                                    found.iter().map(|z| format!("{z:.2}")).collect();
                                format!("ok: {}", heights.join(" "))
                            }
                            None => "the level's collision does not build".to_string(),
                        },
                        _ => "ground takes a place of the level in metres: X Y".to_string(),
                    },
                    ["ground", ..] => {
                        "ground takes a place of the level in metres: X Y".to_string()
                    }
                    // The floor that can be walked on there, without the
                    // furniture, walls and roofs `ground` also finds.
                    ["floor", x, y] => match (state::number(x), state::number(y)) {
                        (Ok(x), Ok(y)) => {
                            let found = state::walkable_at(state, x, y, None);
                            if found.is_empty() {
                                format!("no walkable floor is at {x} {y}")
                            } else {
                                let heights: Vec<String> =
                                    found.iter().map(|z| format!("{z:.2}")).collect();
                                format!("ok: {}", heights.join(" "))
                            }
                        }
                        _ => "floor takes a place of the level in metres: X Y".to_string(),
                    },
                    ["floor", ..] => "floor takes a place of the level in metres: X Y".to_string(),
                    ["list"] => match self.write_objects(state) {
                        Ok(count) => format!("ok: {count} things listed in objects.json"),
                        Err(why) => why,
                    },
                    ["frame"] => {
                        let placed = (state.editor.selected)
                            .and_then(|target| state.editor.placement(target));
                        if placed.is_some() {
                            crate::ui::frame_selection(state, camera_request, cameras);
                            "ok".to_string()
                        } else {
                            "nothing is selected".to_string()
                        }
                    }
                    // A click of the view, as `--cmds` takes it: picked once
                    // this frame's panels are done.
                    ["pick", x, y] => match (state::number(x), state::number(y)) {
                        (Ok(x), Ok(y)) => {
                            state.pending_pick = Some(Vec2::new(x, y));
                            state.pending_pick_adds = false;
                            "ok".to_string()
                        }
                        _ => "pick takes a point of the view in pixels: X Y".to_string(),
                    },
                    // The window's own state, set at once, so the answer says
                    // whether the words were the window's. Refused words stop
                    // their batch as a refused edit does.
                    ["ui", rest @ ..] if !rest.is_empty() => {
                        match crate::ui::ui_command(state, ui, rest) {
                            Ok(()) => {
                                if rest == ["link", "off"] {
                                    self.off = true;
                                }
                                "ok".to_string()
                            }
                            Err(why) => {
                                self.link_state.record_error(line);
                                why
                            }
                        }
                    }
                    words => {
                        state.answer = None;
                        // The command's paths are kept to kjk's folder and the
                        // project's, and it does not publish (`link_path`).
                        state.from_link = true;
                        let done = state::command(state, words, cameras);
                        state.from_link = false;
                        match done {
                            Ok(()) => match state.answer.take() {
                                Some(more) => format!("ok: {more}"),
                                None => "ok".to_string(),
                            },
                            Err(why) => {
                                self.link_state.record_error(line);
                                why
                            }
                        }
                    }
                }
            };
            state.say(format!("agent: {line}: {answer}"));
            self.answered += 1;
            self.answers
                .push_back((self.answered, line.to_string(), answer));
            while self.answers.len() > ANSWERS {
                self.answers.pop_front();
            }
        }
        // A batch left open closes cleanly through both AgentLinkState and
        // CommandBus so neither is left stuck open at EOF (finding 47).
        if self.link_state.batch_start.is_some() {
            let _ = self.link_state.end_batch();
            let _ = state.bus.dispatch(
                &mut state.editor,
                studio_core::bus::CommandSource::AgentLink,
                studio_core::bus::Command::EndBatch,
            );
            state.sync_drafts_from_editor();
        }
    }

    /// Writes `value` as the file `name` of the link's folder, beside then
    /// over the old one.
    fn write_json(&self, name: &str, value: &serde_json::Value) -> Result<(), String> {
        let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
        let path = self.folder.join(name);
        let fresh = self.folder.join(format!("{name}.new"));
        std::fs::write(&fresh, text)
            .and_then(|()| std::fs::rename(&fresh, &path))
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    /// Writes `catalog.json`: every name a command can add or set, by what
    /// it is. How many names it lists.
    #[allow(clippy::too_many_lines)]
    fn write_catalog(&self, state: &EditorState) -> Result<usize, String> {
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
        let lamps: Vec<serde_json::Value> = (state.lamp_library.found.iter())
            .map(|lamp| {
                let mesh = if lamp.mesh.is_empty() {
                    "-"
                } else {
                    &lamp.mesh
                };
                serde_json::json!({
                    "add_command": format!("edit add lamp {} {mesh}", lamp.model),
                    "texture": lamp.texture,
                })
            })
            .collect();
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
        self.write_json("catalog.json", &serde_json::Value::Object(catalog))?;
        Ok(count)
    }

    /// Writes `objects.json`: everything the level holds that a command
    /// can select, each with the command that selects it. How many it
    /// lists.
    fn write_objects(&self, state: &EditorState) -> Result<usize, String> {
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
        self.write_json("objects.json", &serde_json::Value::Array(listed))?;
        Ok(count)
    }

    fn write_state(
        &mut self,
        state: &EditorState,
        cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
        char_state: Option<&crate::character::CharacterState>,
    ) {
        let project = &state.editor.project;
        let selected = state.editor.selected;
        let camera = camera_pose(cameras).map(|(at, yaw, pitch)| {
            serde_json::json!({
                "at": at,
                "yaw": yaw,
                "pitch": pitch,
                "command": format!("camera {:.2} {:.2} {:.2} {yaw:.1} {pitch:.1}", at[0], at[1], at[2]),
            })
        });
        let character_json = char_state.map(|cs| {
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
                "active_clip": cs.active_clip,
                "debug": cs.debug.label(),
                "compare_vanilla": cs.compare_vanilla,
                "stats": cs.stats,
                "available_clips": cs.available_clips.len(),
                "reload_history": reload_history,
            })
        });
        let mut live = serde_json::json!({
            "project": project.name,
            "folder": project.folder,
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
            "select_command": selected.and_then(|target| select_command(state, target)),
            "details": selected.map(|target| state::describe(state, target)),
            "camera": camera,
            "messages": state.messages,
            "script_errors": state.script_errors,
            "last_try": state.tried.as_ref().map(|tried| serde_json::json!({
                "script": tried.script,
                "on": tried.on,
                "ok": tried.ok,
                "lines": tried.lines.iter().take(200).collect::<Vec<_>>(),
                "debug_stops": tried.stops.len(),
            })),
            "trying": state.script_try.as_ref().map(|run| run.script.clone()),
            "recovery_found": state.recovery.is_some(),
            "lights_own": state::lights_own(state),
            "kinds_own": state::kinds_own(state)
                .iter()
                .map(|kind| format!("{} on {}s", kind.texture, kind.on.word()))
                .collect::<Vec<_>>(),
            "levels_own": state::levels_own(state),
            "markers_hidden": state
                .hidden
                .iter()
                .map(|kind| state::kind_name(*kind))
                .collect::<Vec<_>>(),
            "auditing": state.audit_job.is_some(),
            "audit": state.audit,
            "baking": state.bake_job.as_ref().map(|job| serde_json::json!({
                "label": job.label,
                "status": job.status,
            })),
            "bake_shown": state.bake.as_ref().map(|bake| bake.display().to_string()),
            "bake_kept": state::bake_kept(state).map(|bake| bake.display().to_string()),
            "bake_stale": state::bake_stale(state),
            "timings": {
                "frame_ms": (state.timings.frame_ms * 10.0).round() / 10.0,
                "frame_worst_ms": (state.timings.frame_worst_ms * 10.0).round() / 10.0,
                "redraw_ms": state.timings.redraw_ms.round(),
                "save_ms": state.timings.save_ms.round(),
            },
            "light_view": format!("{:?}", state.light_view),
            "lighting": kjk_game::rolloff::forced().unwrap_or("options"),
            "resting": state.resting,
            "memory": {
                "footprint_mb": state.memory_mb.0,
                "peak_mb": state.memory_mb.1,
            },
            "redos": state.redos.0,
            "watch": {
                "on": state.watch,
                "changes_applied": state.watched,
                "refused": state
                    .area_data
                    .as_deref()
                    .map(kjk_game::area_data::AreaData::refused)
                    .unwrap_or_else(Vec::new)
                    .into_iter()
                    .map(|(system, why)| serde_json::json!({"system": system.name(), "why": why}))
                    .collect::<Vec<_>>(),
            },
            "reload_generation": state.reload_generation,
            "last_reload_ms": (state.last_reload_ms * 100.0).round() / 100.0,
            "last_reload_tier": state.last_reload_tier,
            "reload_error": state.reload_error,
            "character": character_json,
            "pictures": state
                .pictures
                .iter()
                .rev()
                .map(|outcome| serde_json::json!({
                    "file": outcome.path.file_name().map(|name| name.to_string_lossy().into_owned()),
                    "error": outcome.error,
                    "note": outcome.note,
                }))
                .collect::<Vec<_>>(),
            "answered": self.answered,
            "answers": self
                .answers
                .iter()
                .map(|(n, command, answer)| serde_json::json!({"n": n, "command": command, "answer": answer}))
                .collect::<Vec<_>>(),
            "guide": "README.md in this folder (docs/modding-sdk/studio/AGENT.md)",
        });
        // Set apart, as the literal above is at `json!`'s recursion limit.
        live["clay"] = serde_json::json!(state.clay);
        live["pose"] = serde_json::json!(state.pose);
        live["distance"] = state.distance.json();
        // Whether a drawing of the area is asked and not yet made (a
        // change the watcher applied, `clay`, `pose`), and how many
        // drawings were made since Studio started.
        live["drawing"] = serde_json::json!({
            "asked": state.reload_asked,
            "made": state.redraws,
        });
        let text = serde_json::to_string_pretty(&live).unwrap_or_else(|_| live.to_string());
        if text == self.written {
            return;
        }
        let path = self.folder.join("live.json");
        let fresh = self.folder.join("live.json.new");
        if std::fs::write(&fresh, &text)
            .and_then(|()| std::fs::rename(&fresh, &path))
            .is_ok()
        {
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

/// A conversation as the agent link shows it (`conversation.json`): its
/// starting lines, and every line and reply by its number, with its text,
/// its scripts, its journal entry and where it leads.
fn conversation_json(gff: &fmt_odyssey::gff::Gff) -> serde_json::Value {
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
