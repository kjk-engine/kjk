//! AI access: how AIs use kjk Studio through MCP (plan section 11.4).
//!
//! Studio has a pipe that only the player's own account can open
//! ([`mod_manager::studio`]). `kjk mod mcp` passes the calls of an AI through
//! it. Each frame, Studio takes the calls that came, runs their command lines
//! ([`crate::run`]) and answers them. A call whose command goes on, such as a
//! bake or a picture, waits here until the work ends, and other calls run in
//! the meantime.
//!
//! The pipe is open while Studio has a window, also when AI access is off. It
//! opens before Studio loads anything ([`Ai::start`]). A second start of Studio
//! hands its folder over through it, and an AI hears that the player turned AI
//! access off.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::EguiPrimaryContextPass;
use mod_manager::access::Access;
use mod_manager::making::Made;
use mod_manager::studio::pipe::NoPipe;
use mod_manager::studio::server::{Ask, SECOND_START, Server, Wants};
use mod_manager::studio::{self, client, tool};
use mod_manager::untrusted::{self, metadata};
use mod_manager::{Error, ErrorCode, ai_error_json, own, pictures};
use serde_json::{Map, Value, json};
use studio_core::table::{self, Effect};
use studio_core::tools::{self, QUERIES, TOOLS};

use crate::agent::{self, Link};
use crate::file::{Headless, Leave, Wish};
use crate::picker::Picker;
use crate::run::{self, Answer, Desk, Entry, Job, Log, No, Wait};
use crate::stage::Stage;
use crate::state::EditorState;
use crate::ui::UiState;

/// How long Studio waits before it tries to open the pipe again.
const AGAIN: Duration = Duration::from_secs(2);

/// How long a second start looks for the pipe of the Studio that has the link
/// folder, and how long it waits in between. That Studio opens its pipe within
/// a few milliseconds, so 10 seconds are enough on a slow computer too.
const LOOKS_FOR: Duration = Duration::from_secs(10);
const LOOKS_EVERY: Duration = Duration::from_millis(50);

/// How long a picture may take. The view of a large level settles in a few
/// seconds.
const PICTURE_LIMIT: Duration = Duration::from_secs(120);

/// The most lines of one `studio_run`.
const LINES: usize = 500;

/// The most entries of each list in an answer of `studio_query`, when the call
/// names no limit.
const LIMIT: usize = 50;

/// The most bytes that the answer of `studio_query` has.
const QUERY_BYTES: usize = 60 * 1024;

type Result<T, E = Error> = std::result::Result<T, E>;

/// The open pipe.
struct Pipe {
    server: Server,
    asks: Mutex<Receiver<Ask>>,
}

/// AI access in this Studio. It stays when Studio opens another project.
#[derive(Resource, Default)]
pub(crate) struct Ai {
    /// The link folder while AI access is on.
    pub(crate) link: Option<Link>,
    pipe: Option<Pipe>,
    /// When Studio last tried to open the pipe.
    tried: Option<Instant>,
    /// Why there is no pipe.
    pub(crate) no_pipe: Option<String>,
    /// Whether another Studio has the pipe.
    taken: bool,
    pub(crate) log: Log,
    calls: Vec<Call>,
    /// Whether a second start of Studio asked for the window.
    to_front: bool,
    /// The player's choice for AIs in the launcher, and when it was read.
    access: Option<(Instant, Result<Access, String>)>,
}

/// What the answer of a call is made from.
enum Shape {
    /// `studio_run`: an answer for each line.
    Lines,
    /// A typed tool: where the thing is now. With `undo`, it also says who
    /// made the step that is gone.
    Typed { undo: bool },
    /// `studio_query`: the JSON of its command.
    Query { find: Option<String>, limit: usize },
    /// `studio_query` about the commands themselves.
    Commands { find: Option<String>, limit: usize },
    /// `studio_shot`: the picture in this file of the link folder.
    Shot(PathBuf),
    /// `studio_open`: what Studio shows then.
    Open,
}

/// One call of a tool.
struct Call {
    ask: Ask,
    shape: Shape,
    /// The most that the tool may change ([`tools::most`]).
    most: Effect,
    /// The project that the call works on ([`EditorState::session`]).
    session: u64,
    lines: VecDeque<String>,
    /// The answers of the lines that ran.
    done: Vec<Answer>,
    failed: Option<No>,
    wait: Option<Waiting>,
    /// The state of the project before the undo step that is open.
    step: Option<u64>,
}

/// Work that a call waits for.
struct Waiting {
    wait: Wait,
    since: Instant,
    /// The level that was open when the work began ([`EditorState::session`]).
    session: u64,
}

/// The tools that Studio lists.
fn tools() -> Vec<Value> {
    let mut all = studio::always();
    let questions: Vec<&str> = QUERIES.iter().map(|query| query.what).collect();
    let of: Vec<String> = (QUERIES.iter())
        .filter(|query| !query.of.is_empty())
        .map(|query| format!("for {}, {}", query.what, query.of))
        .collect();
    all.push(tool(
        "studio_query",
        "Answers a question about the open project or the game in kjk Studio, and changes nothing. The question commands lists every command line for studio_run. The question objects lists the things of the level. The question catalog lists the templates and models that studio_add takes.",
        true,
        json!({
            "what": { "type": "string", "enum": questions, "description": "The question." },
            "of": {
                "type": "string",
                "description": format!("What the question is about: {}.", of.join("; ")),
            },
            "find": {
                "type": "string",
                "description": "A text that each entry of a list must have, such as footlocker.",
            },
            "limit": {
                "type": "integer",
                "minimum": 1,
                "description": format!("The most entries of each list. It is {LIMIT} when the call does not say it."),
            },
        }),
        &["what"],
    ));
    all.push(tool(
        "studio_shot",
        "Takes a picture of the level as kjk Studio shows it, and answers with the picture. With window, the picture shows the whole window with its panels. The tool does not work while the player's choice for AIs is Off or AI is paused.",
        true,
        json!({
            "window": {
                "type": "boolean",
                "description": "Whether the picture shows the whole window with its panels.",
            },
            "size": {
                "type": "string",
                "description": "The size of the picture when kjk Studio runs without a window, such as 1280x720.",
            },
        }),
        &[],
    ));
    all.extend(TOOLS.iter().map(|typed| {
        let reads = typed.effect() == Effect::Reads;
        tool(
            typed.name,
            typed.text,
            reads,
            typed.properties(),
            &typed.needed(),
        )
    }));
    all
}

fn access_is_off() -> Error {
    Error::new(
        ErrorCode::StudioAiOff,
        "AI access is off in kjk Studio, and only the player can turn it on.",
    )
    .hint("ask the player to turn on AI access at the top right of kjk Studio's window")
}

/// The fields of Studio's answers with nothing but numbers, kjk's own words,
/// and the names that people and AIs say for themselves. Studio puts every
/// text of the mod and of the game into `untrusted_metadata`
/// ([`untrusted::for_ai`]).
const KEPT: &[&str] = &[
    "camera",
    "commands",
    "last_change_by",
    "made_by",
    "selected",
    "shows",
    "works_on",
];

fn made(answer: Value) -> Made {
    Made {
        answer,
        kept: KEPT,
        ..Made::default()
    }
}

/// Adds AI access to Studio, with a project and without one.
pub(crate) fn register_systems(app: &mut App) {
    app.add_systems(Update, (keep_pipe, to_front))
        .add_systems(
            Update,
            without_project.run_if(not(resource_exists::<EditorState>)),
        )
        .add_systems(
            EguiPrimaryContextPass,
            work.after(crate::ui::panels)
                .run_if(resource_exists::<EditorState>),
        );
}

/// Without a window, the pipe opens when AI access is turned on. It stays open
/// after that, so an AI hears that AI access is off, as it does with a window.
fn keep_pipe(mut ai: ResMut<Ai>, headless: Res<Headless>) {
    if !headless.0 || ai.on() {
        ai.keep_pipe();
    }
}

/// Shows Studio's window in front of the others, for a second start.
fn to_front(mut ai: ResMut<Ai>, mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    if std::mem::take(&mut ai.to_front) {
        for mut window in &mut windows {
            window.set_minimized(false);
            window.focused = true;
        }
    }
}

/// Runs what AIs asked for since the last frame.
fn work(
    mut state: ResMut<EditorState>,
    mut ui: ResMut<UiState>,
    mut ai: ResMut<Ai>,
    mut stage: Stage,
    mut camera_request: ResMut<console::CameraRequest>,
    pictures: Res<console::Pictures>,
    headless: Res<Headless>,
) {
    let (state, ui, ai) = (&mut *state, &mut *ui, &mut *ai);
    if let Some(on) = ui.ai_wanted.take() {
        state.say(ai.switch(on));
    }
    let Some(folder) = agent::link_folder() else {
        return;
    };
    let mut desk = Desk {
        state,
        ui,
        stage: &mut stage,
        camera_request: &mut camera_request,
        on: ai.on(),
        headless: headless.0,
        folder: &folder,
    };
    ai.turn(&mut desk, &pictures);
    let place = ai.place();
    if let Some(link) = &mut ai.link {
        link.tick(&mut desk, &mut ai.log, place.as_deref());
    }
}

/// Answers AIs and a second start of Studio while no project is open.
fn without_project(
    mut ai: ResMut<Ai>,
    mut picker: Option<ResMut<Picker>>,
    mut commands: Commands,
    mut camera_request: ResMut<console::CameraRequest>,
) {
    while let Some(ask) = ai.next() {
        let mut open_mod = |folder: PathBuf| match &mut picker {
            Some(picker) => {
                crate::picker::open_mod(picker, &mut commands, &mut camera_request, folder)
            }
            None => Err(
                "kjk Studio is showing rooms of Jedi Academy. Close it, and open the mod again."
                    .to_string(),
            ),
        };
        match &ask.wants {
            Wants::Open { folder } => {
                ai.to_front = true;
                let Some(folder) = folder else {
                    ask.opened(IS_OPEN);
                    continue;
                };
                let opened = is_mod(folder).and_then(|()| open_mod(folder.clone()));
                ai.log.push(handed_over(folder, &opened));
                let done = opened.is_ok();
                ask.opened(&opened.map_or_else(|why| why, |()| OPENS.to_string()));
                // The project is there in the next frame.
                if done {
                    return;
                }
            }
            Wants::Call { tool, args } => {
                let folder = match ai.folder_to_open(tool, args) {
                    Ok(Some(folder)) => folder,
                    Ok(None) => {
                        ask.answer(Ok(made(about_studio(ai.on()))));
                        continue;
                    }
                    Err(why) => {
                        ask.answer(Err(why));
                        continue;
                    }
                };
                let opened = open_mod(folder);
                let who = ask.client.clone();
                ai.log.push(Entry {
                    n: 0,
                    says: format!("{who} opened a project"),
                    who,
                    id: None,
                    line: "ui file open".to_string(),
                    ok: opened.is_ok(),
                    answer: opened.clone().err().unwrap_or_else(|| "ok".to_string()),
                });
                if let Err(why) = opened {
                    ask.answer(Err(No::Failed(why).error()));
                    continue;
                }
                ai.calls.push(Call {
                    ask,
                    shape: Shape::Open,
                    most: Effect::View,
                    session: 0,
                    lines: VecDeque::new(),
                    done: vec![Answer::default()],
                    failed: None,
                    wait: Some(Waiting {
                        wait: Wait::Leave,
                        since: Instant::now(),
                        session: 0,
                    }),
                    step: None,
                });
                return;
            }
        }
    }
}

/// What a second start of Studio says when its mod opens.
const OPENS: &str = "kjk Studio is already open, and it is opening the mod.";

/// What a second start of Studio without a mod says.
const IS_OPEN: &str = "kjk Studio is already open.";

/// Refuses a folder that a second start of Studio hands over when it has no
/// `mod.toml`.
///
/// AI access can be off, and every program of the player's account can hand a
/// folder over. So Studio opens nothing here that is not a mod, and it writes
/// each folder into the Agent log ([`handed_over`]).
fn is_mod(folder: &Path) -> Result<(), String> {
    if folder.join("mod.toml").is_file() {
        return Ok(());
    }
    Err(format!(
        "kjk Studio does not open {}, because the folder has no mod.toml.",
        folder.display()
    ))
}

/// The line of the Agent log about a folder that a second start of Studio
/// handed over.
fn handed_over(folder: &Path, opened: &Result<(), String>) -> Entry {
    let did = if opened.is_ok() {
        "opened"
    } else {
        "did not open"
    };
    Entry {
        n: 0,
        who: SECOND_START.to_string(),
        id: None,
        line: format!("ui file open {}", folder.display()),
        ok: opened.is_ok(),
        answer: opened.clone().err().unwrap_or_else(|| "ok".to_string()),
        says: format!("{SECOND_START} {did} {}", folder.display()),
    }
}

/// The folder of the mod that `studio_open` names.
fn named_folder(args: &Map<String, Value>) -> Result<PathBuf> {
    let name = args.get("mod").and_then(Value::as_str).unwrap_or("");
    Ok(studio::find_mod(&run::paths()?, name)?.folder)
}

/// Checks `args` against what the tool `name` takes.
fn check(name: &str, args: &Map<String, Value>) -> Result<()> {
    let listed = tools();
    let schema = (listed.iter())
        .find(|tool| tool["name"] == name)
        .ok_or_else(|| Error::bad("kjk Studio has no tool with that name."))?;
    tools::check(name, &schema["inputSchema"], args).map_err(|why| wrong_call(args, why))
}

/// The refusal of a call with the wrong arguments `args`. The reason `why`
/// names arguments and what they take, and never the value of one. So it is in
/// kjk's own words, unless the call has an argument with a strange name.
fn wrong_call(args: &Map<String, Value>, why: String) -> Error {
    Error::bad(match args.keys().all(|name| untrusted::plain(name)) {
        true => own!("{why}"; &why),
        false => why.into(),
    })
}

impl Ai {
    /// AI access as Studio starts. It is off, except in a Studio without a
    /// window that starts with the environment variable [`studio::VAR`] set to
    /// `1`. With a window, only the player turns it on.
    ///
    /// Studio calls this before it loads anything, so one Studio at a time
    /// uses the link folder. `second` says that this start can be a second
    /// one, which hands the mod in this folder, or no mod, to the Studio that
    /// runs. The error is what that Studio says then, and this one ends.
    pub(crate) fn start(headless: bool, second: Option<Option<PathBuf>>) -> Result<Ai, String> {
        let mut ai = Ai::default();
        let on = headless && std::env::var(studio::VAR).is_ok_and(|on| on == "1");
        if headless && !on {
            return Ok(ai);
        }
        let began = Instant::now();
        loop {
            ai.open_pipe();
            let (true, Some(folder), Some(link)) = (ai.taken, &second, agent::link_folder()) else {
                break;
            };
            if let Some(says) = client::hand_over(&link, folder.as_deref()) {
                return Err(says);
            }
            if began.elapsed() > LOOKS_FOR {
                break;
            }
            std::thread::sleep(LOOKS_EVERY);
        }
        if on {
            eprintln!("kjk-studio: {}", ai.switch(true));
        } else {
            ai.say_off();
        }
        Ok(ai)
    }

    /// Whether AI access is on.
    pub(crate) fn on(&self) -> bool {
        self.link.is_some()
    }

    /// Turns AI access on or off, and answers with a sentence for the player.
    pub(crate) fn switch(&mut self, on: bool) -> String {
        if on {
            return match Link::open(&mut self.log) {
                Ok(link) => {
                    self.link = Some(link);
                    "AI access is on.".to_string()
                }
                Err(why) => format!("AI access did not turn on: {why}"),
            };
        }
        self.link = None;
        for call in self.calls.drain(..) {
            call.forget_picture();
            call.ask.answer(Err(access_is_off()));
        }
        self.say_off();
        "AI access is off.".to_string()
    }

    /// Writes into `live.json` that AI access is off. A Studio without the
    /// pipe writes nothing, because the file belongs to the Studio that has it.
    fn say_off(&self) {
        if let (Some(place), Some(folder)) = (self.place(), agent::link_folder()) {
            agent::write_off(&folder, Some(&place), &self.log);
        }
    }

    /// The mod that the tool `name` opens while Studio has no project, or
    /// nothing for `studio_status`. The other tools need a project.
    fn folder_to_open(&self, name: &str, args: &Map<String, Value>) -> Result<Option<PathBuf>> {
        check(name, args)?;
        if name == "studio_status" {
            return Ok(None);
        }
        if !self.on() {
            return Err(access_is_off());
        }
        if name != "studio_open" {
            return Err(Error::bad("No project is open in kjk Studio.")
                .hint("open a mod of My mods with studio_open"));
        }
        run::allowed(Effect::View, run::access()?)?;
        named_folder(args).map(Some)
    }

    /// Opens the pipe when Studio has none.
    fn keep_pipe(&mut self) {
        let waits = self.tried.is_some_and(|tried| tried.elapsed() < AGAIN);
        if self.pipe.is_some() || waits {
            return;
        }
        self.open_pipe();
        if !self.on() {
            self.say_off();
        }
    }

    /// Tries to open the pipe, and notes why it does not open.
    fn open_pipe(&mut self) {
        self.tried = Some(Instant::now());
        self.taken = false;
        let Some(folder) = agent::link_folder() else {
            return;
        };
        match Server::open(&folder, crate::version(), tools()) {
            Ok((server, asks)) => {
                self.no_pipe = None;
                self.pipe = Some(Pipe {
                    server,
                    asks: Mutex::new(asks),
                });
            }
            Err(NoPipe::Taken) => {
                self.taken = true;
                self.no_pipe = Some(
                    "Another kjk Studio is open, and AI tools use that one. Close it, and AI tools can use this one."
                        .into(),
                );
            }
            Err(NoPipe::Failed(why)) => {
                self.no_pipe = Some(format!("AI tools cannot reach this kjk Studio: {why}"));
            }
        }
    }

    /// Where the pipe is, for `live.json`.
    pub(crate) fn place(&self) -> Option<PathBuf> {
        (self.pipe.as_ref()).map(|pipe| pipe.server.place().to_path_buf())
    }

    /// The player's choice for AIs in the launcher, read once a second for the
    /// Agent workspace.
    pub(crate) fn access(&mut self) -> Result<Access, String> {
        if let Some((read, access)) = &self.access
            && read.elapsed() < Duration::from_secs(1)
        {
            return access.clone();
        }
        let access = run::access().map_err(|why| why.message.to_string());
        self.access = Some((Instant::now(), access.clone()));
        access
    }

    /// The names of the AIs that use the pipe now.
    pub(crate) fn clients(&self) -> Vec<String> {
        let mut names = (self.pipe.as_ref()).map_or_else(Vec::new, |pipe| pipe.server.clients());
        // `kjk mod mcp` looks for the pipe without a name before the first
        // call of its AI.
        names.retain(|name| name != mod_manager::mcp::UNNAMED);
        names.sort();
        names.dedup();
        names
    }

    /// The next request that came through the pipe.
    fn next(&self) -> Option<Ask> {
        let asks = self.pipe.as_ref()?.asks.lock().ok()?;
        asks.try_recv().ok()
    }

    /// Takes the calls that came and goes on with the ones that wait.
    ///
    /// While Studio leaves the project, new requests wait for the next frame.
    /// The project that is open then is the one that they are about.
    fn turn(&mut self, desk: &mut Desk, taken: &console::Pictures) {
        while !desk.ui.file.leaves()
            && let Some(ask) = self.next()
        {
            if let Wants::Open { folder } = &ask.wants {
                self.to_front = true;
                ask.opened(&match folder {
                    Some(folder) => hand_over(desk, &mut self.log, folder),
                    None => IS_OPEN.to_string(),
                });
                continue;
            }
            match begin(desk, ask) {
                Begun::Answered => {}
                Begun::Goes(call) => self.calls.push(*call),
            }
        }
        let mut calls = std::mem::take(&mut self.calls);
        calls.retain_mut(|call| {
            let over = call.advance(desk, &mut self.log, taken);
            if over {
                let answer = call.answer(desk);
                call.ask.answer(answer);
            }
            !over
        });
        self.calls = calls;
    }
}

enum Begun {
    Answered,
    Goes(Box<Call>),
}

/// Starts the work of `ask`, or answers it at once.
fn begin(desk: &mut Desk, ask: Ask) -> Begun {
    let Wants::Call { tool: name, args } = &ask.wants else {
        return Begun::Answered;
    };
    if name == "studio_status" {
        ask.answer(check(name, args).map(|()| made(status(desk))));
        return Begun::Answered;
    }
    match plan(desk, name, args) {
        Ok((shape, lines)) => Begun::Goes(Box::new(Call {
            shape,
            most: tools::most(name),
            session: desk.state.session,
            lines: lines.into(),
            done: Vec::new(),
            failed: None,
            wait: None,
            step: None,
            ask,
        })),
        Err(why) => {
            ask.answer(Err(why));
            Begun::Answered
        }
    }
}

/// The command lines of a call, and the shape of its answer.
fn plan(desk: &Desk, name: &str, args: &Map<String, Value>) -> Result<(Shape, Vec<String>)> {
    if !desk.on {
        return Err(access_is_off());
    }
    check(name, args)?;
    let text = |name: &str| args.get(name).and_then(Value::as_str);
    if let Some(typed) = TOOLS.iter().find(|typed| typed.name == name) {
        let undo = name == "studio_undo";
        return Ok((
            Shape::Typed { undo },
            typed.lines(args).map_err(|why| wrong_call(args, why))?,
        ));
    }
    Ok(match name {
        "studio_open" => {
            let folder = named_folder(args)?.display().to_string();
            let folder = tools::word(&folder).map_err(Error::bad)?;
            (Shape::Open, vec![format!("ui file open {folder}")])
        }
        "studio_run" => {
            let lines: Vec<String> = (args.get("lines").and_then(Value::as_array).into_iter())
                .flatten()
                .filter_map(|line| line.as_str().map(|line| line.trim().to_string()))
                .collect();
            if lines.is_empty() || lines.len() > LINES {
                return Err(Error::bad(own!(
                    "studio_run takes 1 to {LINES} lines at a time."
                )));
            }
            if lines.iter().any(|line| line.contains(['\n', '\r'])) {
                return Err(Error::bad(
                    "One of the lines has a line break. Send each command as a line of its own.",
                ));
            }
            (Shape::Lines, lines)
        }
        "studio_query" => {
            let query = (QUERIES
                .iter()
                .find(|query| Some(query.what) == text("what")))
            .ok_or_else(|| Error::bad("studio_query has no such question."))?;
            let find = text("find").map(str::to_lowercase);
            let limit = (args.get("limit").and_then(Value::as_u64))
                .map_or(LIMIT, |limit| usize::try_from(limit).unwrap_or(LIMIT));
            let line = (query.line(text("of"))).map_err(|why| wrong_call(args, why))?;
            if query.usage.is_empty() {
                (Shape::Commands { find, limit }, Vec::new())
            } else {
                (Shape::Query { find, limit }, vec![line])
            }
        }
        "studio_shot" => {
            let window = args.get("window").and_then(Value::as_bool) == Some(true);
            let view = if window { "" } else { " view" };
            let size = match text("size") {
                Some(size) => {
                    let (wide, high) = crate::parse_size(size).map_err(Error::bad)?;
                    format!(" {wide}x{high}")
                }
                None => String::new(),
            };
            // Two AIs can ask for a picture at once, so each has its own file.
            static SHOTS: AtomicU64 = AtomicU64::new(1);
            let file = format!("studio_shot-{}.png", SHOTS.fetch_add(1, Ordering::Relaxed));
            (
                Shape::Shot(desk.folder.join(&file)),
                vec![format!("shot{view} {file}{size}")],
            )
        }
        _ => return Err(Error::bad("kjk Studio has no tool with that name.")),
    })
}

/// Opens the mod in `folder`, which a second start of Studio hands over. The
/// answer is a sentence for the player.
///
/// This works while AI access is off, because it is the player who starts
/// Studio a second time. A program of the player could do the same, so it can
/// do no harm: it loses no unsaved work, it takes no question away from the
/// player, and it stands in the Agent log.
fn hand_over(desk: &mut Desk, log: &mut Log, folder: &Path) -> String {
    if crate::same_folder(&desk.state.editor.project.folder, folder) {
        return "This mod is already open in kjk Studio.".to_string();
    }
    let opened = is_mod(folder).and_then(|()| {
        let leave = Leave::OpenProject(folder.to_path_buf());
        match crate::file::want(desk.state, &mut desk.ui.file, leave) {
            Wish::Leaves => Ok(()),
            Wish::Asks => Err("kjk Studio is already open and has unsaved changes. Answer the question in its window."),
            Wish::Waits => Err("kjk Studio is still waiting for the answer to its question about unsaved changes. Answer it in the window, and open this mod again."),
        }
        .map_err(str::to_string)
    });
    log.push(handed_over(folder, &opened));
    opened.map_or_else(|why| why, |()| OPENS.to_string())
}

impl Call {
    /// Goes on with the work. Whether it is over.
    fn advance(&mut self, desk: &mut Desk, log: &mut Log, taken: &console::Pictures) -> bool {
        if let Some(waiting) = &self.wait {
            let Some(ended) = waiting.over(desk, taken) else {
                return false;
            };
            let script = matches!(waiting.wait, Wait::Job(Job::Script));
            if matches!(waiting.wait, Wait::Leave) {
                self.session = desk.state.session;
            }
            self.wait = None;
            // The test of a script has more to tell than one sentence.
            let more = script.then(|| agent::last_try(desk.state)).flatten();
            self.waited(ended, more);
        }
        while self.failed.is_none() && !self.lines.is_empty() {
            // Studio leaves the project at the end of this frame, and a change
            // that is made until then would be lost.
            if desk.ui.file.leaves() {
                self.end_step(desk);
                return false;
            }
            // `studio_open` is about no open project.
            if self.session != desk.state.session && !matches!(self.shape, Shape::Open) {
                self.failed = Some(OTHER_PROJECT.into());
                break;
            }
            let Some(line) = self.lines.pop_front() else {
                break;
            };
            let words = tools::words_of(&line);
            match words.first().map(String::as_str) {
                // Every call is one undo step by itself.
                Some("begin" | "end") => {
                    let words: Vec<&str> = words.iter().map(String::as_str).collect();
                    match run::permit(desk.state, &words, self.most) {
                        Ok(_) => self.done.push(Answer::default()),
                        Err(why) => self.failed = Some(why.into()),
                    }
                    continue;
                }
                // These work on whole undo steps.
                Some("undo" | "redo" | "save") => self.end_step(desk),
                _ if self.step.is_none() => {
                    let begin = |state: &mut EditorState| state.editor.begin_batch_undo();
                    self.step = Some(run::as_actor(desk.state, &self.ask.client, begin));
                }
                _ => {}
            }
            match run::line(desk, log, (&self.ask.client, None), &line, self.most) {
                Ok(mut answer) => {
                    let wait = answer.wait.take();
                    self.done.push(answer);
                    let Some(wait) = wait else { continue };
                    // The player can work while the call waits, so the undo
                    // step of the call ends here.
                    self.end_step(desk);
                    if matches!(wait, Wait::Quit) {
                        return true;
                    }
                    if let Wait::Job(job) = wait {
                        self.ask.says(job.doing());
                    }
                    self.wait = Some(Waiting {
                        wait,
                        since: Instant::now(),
                        session: desk.state.session,
                    });
                    return false;
                }
                Err(no) => self.failed = Some(no),
            }
            // `ui link off` ends AI access, so the lines after it do not run.
            if desk.ui.ai_wanted == Some(false) {
                break;
            }
        }
        self.end_step(desk);
        true
    }

    /// Joins the edits of the call since the step began into one undo step.
    fn end_step(&mut self, desk: &mut Desk) {
        if let Some(start) = self.step.take() {
            desk.state.editor.join_undo_since_id(start);
            desk.state.sync_drafts_from_editor();
        }
    }

    /// Notes how the work that the call waited for ended, and what `more` it
    /// has to tell.
    fn waited(&mut self, ended: Result<Option<String>, No>, more: Option<Value>) {
        let Some(last) = self.done.last_mut() else {
            return;
        };
        match ended {
            Ok(None) => {}
            Ok(Some(says)) => {
                last.says = says;
                last.json = more;
            }
            Err(why) => {
                self.done.pop();
                self.failed = Some(why);
            }
        }
    }

    /// Deletes the picture that Studio took for this call.
    fn forget_picture(&self) {
        if let Shape::Shot(file) = &self.shape {
            let _ = std::fs::remove_file(file);
        }
    }

    /// The answer of the call, which is over.
    fn answer(&mut self, desk: &Desk) -> Result<Made> {
        let made = self.make_answer(desk);
        self.forget_picture();
        made
    }

    fn make_answer(&mut self, desk: &Desk) -> Result<Made> {
        let failed = self.failed.take();
        let last = self.done.pop();
        match &self.shape {
            Shape::Lines => {
                self.done.extend(last);
                return self.lines_answer(desk, failed);
            }
            _ => {
                if let Some(no) = failed {
                    return Err(no.error());
                }
            }
        }
        let last = last.unwrap_or_else(Answer::default);
        match &self.shape {
            Shape::Query { find, limit } => Ok(query_answer(last, find.as_deref(), *limit)),
            Shape::Commands { find, limit } => Ok(commands_answer(find.as_deref(), *limit)),
            Shape::Shot(file) => {
                // The player can have paused AIs while the view settled.
                run::allowed(self.most, run::access()?)?;
                let shows = "the level in kjk Studio";
                Ok(Made {
                    pictures: pictures::for_answer([(file.as_path(), shows)])?,
                    ..made(json!({ "shows": shows }))
                })
            }
            Shape::Open => Ok(made(status(desk))),
            Shape::Lines | Shape::Typed { .. } => {
                let (mut answer, name) = selected(desk.state);
                if matches!(self.shape, Shape::Typed { undo: true }) {
                    answer["made_by"] = json!(desk.state.editor.undone_by());
                }
                answer["unsaved"] = json!(desk.state.unsaved());
                answer[untrusted::KEY] =
                    metadata([("selected", name), ("answer", text_or_null(&last.says))]);
                Ok(made(answer))
            }
        }
    }

    /// The answer of `studio_run`: one entry for each line that ran.
    fn lines_answer(&mut self, desk: &Desk, failed: Option<No>) -> Result<Made> {
        let ran = self.done.len();
        if ran == 0
            && let Some(no) = failed
        {
            return Err(no.error());
        }
        let (mut answer, name) = selected(desk.state);
        answer["ran"] = json!(ran);
        answer["unsaved"] = json!(desk.state.unsaved());
        let answers: Vec<Value> = (self.done.iter())
            .map(|answer| {
                answer
                    .json
                    .clone()
                    .unwrap_or_else(|| text_or_null(&answer.says))
            })
            .collect();
        let (answers, left_out) = fitted(json!(answers), None, LINES);
        // How many answers at the end are not in `answers`.
        answer["left_out"] = left_out;
        let mut error_text = Value::Null;
        if let Some(no) = failed {
            let mut why = ai_error_json(&no.error());
            answer["stopped_at_line"] = json!(ran + 1);
            for field in ["ok", "error_code", "message", "hint"] {
                answer[field] = why[field].take();
            }
            error_text = why[untrusted::KEY]["error"].take();
        }
        answer[untrusted::KEY] = metadata([
            ("selected", name),
            ("answers", answers),
            ("error", error_text),
        ]);
        Ok(made(answer))
    }
}

fn text_or_null(text: &str) -> Value {
    if text.is_empty() {
        Value::Null
    } else {
        json!(text)
    }
}

/// Why a call that worked on a project cannot go on in another one.
const OTHER_PROJECT: &str = "kjk Studio opened another level before the work ended.";

impl Waiting {
    /// How the work ended, or nothing while it goes on. A sentence comes with
    /// work that has a result.
    fn over(&self, desk: &Desk, taken: &console::Pictures) -> Option<Result<Option<String>, No>> {
        let failed = |why: &str| Err(No::Failed(why.to_string()));
        let switched = desk.state.session != self.session;
        match &self.wait {
            Wait::Quit => Some(Ok(None)),
            Wait::Leave => {
                let file = &desk.ui.file;
                match &file.left {
                    _ if switched => Some(Ok(None)),
                    _ if file.leaves() => None,
                    _ if file.asks() => Some(Err(run::asks_player().into())),
                    Some(Ok(())) => Some(Ok(None)),
                    Some(Err(why)) => Some(failed(why)),
                    None => Some(failed("kjk Studio did not open it.")),
                }
            }
            _ if switched => Some(failed(OTHER_PROJECT)),
            Wait::Reload if desk.stage.reloads(desk.state) => None,
            Wait::Reload => Some(match &desk.state.reload_error {
                Some(why) => failed(why),
                None => Ok(None),
            }),
            Wait::Job(job) if job.runs(desk.state) => None,
            Wait::Job(job) => Some(match desk.state.ended.get(job) {
                Some(Ok(says)) => Ok(Some(says.clone())),
                Some(Err(why)) => failed(why),
                None => failed("The work stopped before it was finished."),
            }),
            Wait::Triptych => {
                let character = desk.stage.character.as_deref();
                match character.map(|cs| (&cs.triptych, &cs.last_triptych)) {
                    Some((Some(_), _)) => None,
                    Some((None, Some(end))) => Some(match end.strip_prefix("error: ") {
                        Some(why) => failed(why),
                        None => Ok(None),
                    }),
                    _ => Some(failed("The pictures stopped before they were finished.")),
                }
            }
            Wait::Picture { file, ticket } => {
                let ticket = *ticket
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match ticket.and_then(|ticket| taken.outcome(ticket)) {
                    Some(outcome) => Some(match outcome.error {
                        Some(why) => failed(&format!("{}: {why}", file.display())),
                        None => Ok(None),
                    }),
                    None if self.since.elapsed() > PICTURE_LIMIT => Some(failed(
                        "The view did not settle in time, so there is no picture.",
                    )),
                    None => None,
                }
            }
        }
    }
}

/// Where the selected thing is, and its name.
fn selected(state: &EditorState) -> (Value, Value) {
    let Some(target) = state.editor.selected else {
        return (json!({ "selected": null }), Value::Null);
    };
    let more = state.editor.selection().len().saturating_sub(1);
    let placed = state.editor.placement(target);
    let answer = json!({
        "selected": {
            "target": agent::place_words(target),
            "at": placed.map(|(at, _)| at),
            "facing": placed.map(|(_, facing)| facing),
            "more": more,
        },
    });
    (answer, json!(run::name_of(state, target)))
}

/// What `studio_status` answers.
fn status(desk: &Desk) -> Value {
    let state = &*desk.state;
    let mut answer = about_studio(desk.on);
    if !desk.on {
        return answer;
    }
    let project = &state.editor.project;
    let (place, name) = selected(state);
    let problems = crate::problems::texts(state);
    let works: Vec<&str> = ([Job::Bake, Job::Audit, Job::Script].into_iter())
        .filter(|job| job.runs(state))
        .map(Job::doing)
        .collect();
    answer["project"] = json!({
        "game": project.game,
        "level": untrusted::checked_name(&project.module),
        "new_map": project.map.is_some(),
        "unsaved": state.unsaved(),
        "problems": problems.len(),
    });
    answer["selected"] = place["selected"].clone();
    answer["camera"] = json!(agent::camera(&desk.stage.cameras));
    answer["last_change_by"] = json!(state.editor.last_by());
    answer["works_on"] = json!(works);
    answer["asks_player"] = json!(desk.ui.file.asks());
    answer[untrusted::KEY] = metadata([
        ("project", json!(project.name)),
        ("folder", json!(project.folder)),
        ("selected", name),
        (
            "problems",
            json!(problems.iter().take(20).collect::<Vec<_>>()),
        ),
        ("messages", json!(state.messages)),
        ("script_errors", json!(state.script_errors)),
    ]);
    answer
}

/// What Studio says about itself.
fn about_studio(ai_access: bool) -> Value {
    let access = run::access().ok();
    json!({
        "open": true,
        "version": crate::version(),
        "ai_access": ai_access,
        "mode": access.map(|access| access.mode),
        "paused": access.map(|access| access.paused),
        "project": null,
        "hint": (!ai_access).then(|| access_is_off().hint),
    })
}

/// The answer of `studio_query` about the commands.
fn commands_answer(find: Option<&str>, limit: usize) -> Made {
    let rows: Vec<Value> = table::rows(false)
        .filter(|row| row.effect != Effect::Player)
        .map(|row| json!({ "line": row.shown(), "does": row.text, "changes": row.effect.word() }))
        .collect();
    // These are kjk's own words. The whole table fits into one answer when the
    // call asks for it.
    let limit = if find.is_none() && limit == LIMIT {
        rows.len()
    } else {
        limit
    };
    let (commands, left_out) = cut(&json!(rows), find, limit);
    made(json!({ "commands": commands, "left_out": left_out }))
}

/// The answer of `studio_query` about the project or the game.
fn query_answer(last: Answer, find: Option<&str>, limit: usize) -> Made {
    let json = last.json.unwrap_or_else(|| json!(last.says));
    let (answer, left_out) = fitted(json, find, limit);
    made(json!({
        "left_out": left_out,
        untrusted::KEY: metadata([("answer", answer)]),
    }))
}

/// `value` with at most `limit` entries in each list, and with fewer when it
/// is still too long for an answer.
fn fitted(value: Value, find: Option<&str>, limit: usize) -> (Value, Value) {
    let mut limit = limit.max(1);
    loop {
        let (short, left_out) = cut(&value, find, limit);
        if limit == 1 || short.to_string().len() <= QUERY_BYTES {
            return (short, left_out);
        }
        limit /= 2;
    }
}

/// The first `limit` entries with the text `find` of the list `value`, or of
/// each list in the object `value`, and how many entries with that text are
/// left out.
fn cut(value: &Value, find: Option<&str>, limit: usize) -> (Value, Value) {
    let short = |list: &[Value]| -> (Value, usize) {
        let has = |entry: &&Value| {
            find.is_none_or(|find| entry.to_string().to_lowercase().contains(find))
        };
        let found: Vec<&Value> = list.iter().filter(has).collect();
        let left = found.len().saturating_sub(limit);
        (
            json!(found.into_iter().take(limit).collect::<Vec<_>>()),
            left,
        )
    };
    match value {
        Value::Array(list) => {
            let (list, left) = short(list);
            (list, json!(left))
        }
        Value::Object(fields) => {
            let mut left_out = Map::new();
            let fields = (fields.iter())
                .map(|(name, value)| {
                    let Value::Array(list) = value else {
                        return (name.clone(), value.clone());
                    };
                    let (list, left) = short(list);
                    if left > 0 {
                        left_out.insert(name.clone(), json!(left));
                    }
                    (name.clone(), list)
                })
                .collect();
            (Value::Object(fields), Value::Object(left_out))
        }
        other => (other.clone(), json!(0)),
    }
}
