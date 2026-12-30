//! `kjk mod try`: a mod in the game itself, without a window. The game runs
//! in child processes with a time limit, so a mod that crashes or hangs it
//! ends as a message with the game's log.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use mod_manager::fsio::WriteFolder;
use mod_manager::{Error, ErrorCode, Result, Service, trials, untrusted};
use record::RecordId;
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use vfs::DirIndex;

use crate::child_run::{ChildRun, Ended, Open};
use crate::mod_checks;
use crate::mod_making::{self, Found, Who};
use crate::mod_pictures;
use crate::mod_scene::Picture;
use crate::mod_trial::{self, Job, Plan, TrialWish};

/// How long one run of the game may take.
const LIMIT: Duration = Duration::from_secs(180);

/// How long the game must go on after it began before [`Window::LeaveOpen`]
/// answers. It opens its window in this time.
const OPENS: Duration = Duration::from_secs(5);

/// The most lines of the log in an answer.
const MOST_LINES: usize = 40;

/// Who plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Window {
    /// kjk plays without a window and takes pictures.
    #[default]
    None,
    /// A person plays in a window. The command ends together with the game.
    UntilClosed,
    /// A person plays in a window. The command ends as soon as the game is
    /// open.
    LeaveOpen,
}

/// What `kjk mod try` does.
#[derive(Clone, Debug, Default)]
pub struct TryWish {
    /// The mod: a folder, or the name or ID of a mod in My mods or in the
    /// library.
    pub dir: PathBuf,
    pub trial: TrialWish,
    /// Whether the other mods of the active profile are there too.
    pub in_profile: bool,
    pub window: Window,
    /// Whether an MCP client asks ([`Job::mcp`]).
    pub mcp: bool,
    /// The folder for the pictures, or `None` for a folder that kjk empties
    /// by itself.
    pub out: Option<PathBuf>,
}

/// The answer of `kjk mod try`. In JSON, the parts that quote the mod go in
/// `untrusted_metadata`. After a failure `ok` is false, and `error_code`,
/// `message` and `hint` are there as in every refusal.
#[derive(Debug, Default)]
pub struct TryAnswer {
    pub id: String,
    pub game: &'static str,
    /// What the trial showed, in a sentence.
    pub tried: String,
    /// Every picture, in the order of `shown`.
    pub pictures: Vec<String>,
    pub shown: Vec<Picture>,
    /// The lines of a conversation, or what a script called.
    pub said: Vec<String>,
    /// What `kjk mod check` found in the mod.
    pub issues: Vec<String>,
    /// The warnings and errors of the game. Those that name something of the
    /// mod come first.
    pub log: Vec<LogLine>,
    /// How many more warnings and errors the log files have.
    pub log_left_out: usize,
    /// The whole log of each run.
    pub log_files: Vec<String>,
    pub notes: Vec<String>,
    /// Why the trial failed, in a sentence for the player.
    pub failure: Option<String>,
    /// Whether kjk did not start the game, because the mod has errors.
    pub not_started: bool,
    /// The last thing that the game printed before it failed.
    pub last_message: Option<String>,
}

/// The parts of the answer that quote the mod.
const ANSWER_TEXT: [&str; 5] = ["shown", "said", "issues", "log", "last_message"];

/// The field with a sentence of kjk's own ([`untrusted::for_ai`]). It is the
/// same sentence as `message`.
pub const KEPT: &[&str] = &["failure"];

impl Serialize for TryAnswer {
    fn serialize<S: Serializer>(&self, out: S) -> std::result::Result<S::Ok, S::Error> {
        let mut answer = json!({
            "ok": self.failure.is_none(),
            "mod": self.id,
            "game": self.game,
            "tried": self.tried,
            "pictures": self.pictures,
            "shown": self.shown,
            "said": self.said,
            "issues": self.issues,
            "log": self.log,
            "log_left_out": self.log_left_out,
            "log_files": self.log_files,
            "notes": self.notes,
            "failure": self.failure,
            "last_message": self.last_message,
        });
        if self.failure.is_some() {
            let (code, hint) = match self.not_started {
                true => (
                    ErrorCode::ModInvalid,
                    "correct the files that issues names, and try the mod again",
                ),
                false => (
                    ErrorCode::TrialFailed,
                    "read last_message, log and the files of log_files, correct the mod, and try it again",
                ),
            };
            answer["error_code"] = json!(code);
            answer["message"] = json!(self.failure);
            answer["hint"] = json!(hint);
        }
        untrusted::clean_value(untrusted::moved(answer, &ANSWER_TEXT)).serialize(out)
    }
}

/// A warning or an error in the game's log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LogLine {
    /// `warning` or `error`.
    pub level: &'static str,
    /// The part of the game that wrote the line.
    pub from: String,
    pub text: String,
    /// How many times the line is in the log.
    pub times: usize,
    /// Whether the line names a file or a record of the mod.
    pub names_mod: bool,
}

impl TryAnswer {
    /// The answer for an AI. The sentence about the trial and the notes can
    /// quote the mod, so they are in `untrusted_metadata` too.
    pub fn for_ai(&self) -> Value {
        untrusted::moved(untrusted::json(self), &["tried", "notes"])
    }

    /// The answer as text.
    pub fn said(&self) -> String {
        let mut lines = vec![self.tried.clone()];
        let pictures = self.shown.iter();
        lines.extend(pictures.map(|picture| format!("  {}: {}", picture.shows, picture.file)));
        let mut part = |title: &str, part: Vec<String>| {
            if !part.is_empty() {
                lines.push(title.into());
                lines.extend(part.into_iter().map(|line| format!("  {line}")));
            }
        };
        part("What was said and done:", self.said.clone());
        part("What kjk mod check found:", self.issues.clone());
        let mut log: Vec<String> = self.log.iter().map(LogLine::said).collect();
        if self.log_left_out > 0 {
            log.push(format!("The log has {} more.", self.log_left_out));
        }
        part("Warnings and errors of the game:", log);
        part("The game's log:", self.log_files.clone());
        lines.extend(self.notes.iter().cloned());
        lines.extend(self.failure.iter().cloned());
        lines.extend((self.last_message.iter()).map(|last| format!("The last message: {last}")));
        untrusted::clean_lines(&lines.join("\n"))
    }

    /// The exit code of the command: 2 when the game or a script failed.
    pub fn code(&self) -> ExitCode {
        match self.failure {
            Some(_) => ExitCode::from(2),
            None => ExitCode::SUCCESS,
        }
    }
}

impl LogLine {
    fn said(&self) -> String {
        let times = match self.times {
            1 => String::new(),
            times => format!(" ({times} times)"),
        };
        format!("{}: {}: {}{times}", self.level, self.from, self.text)
    }
}

/// Tries a mod in the game, and calls `waiting` several times a second while
/// it does so.
pub fn try_mod(
    service: &Service,
    wish: &TryWish,
    who: &Who,
    waiting: &mut dyn FnMut(),
) -> Result<TryAnswer> {
    let found = mod_making::find_mod(service, &wish.dir, who)?;
    let out = (wish.out.as_ref())
        .map(|out| mod_making::out_folder(service, out, who))
        .transpose()?;
    let mut answer = TryAnswer {
        id: found.manifest.id.clone(),
        game: found.manifest.game.key(),
        ..TryAnswer::default()
    };
    let issues = issues_of(&found, service);
    let checked = issues.is_ok();
    answer.issues = issues.unwrap_or_else(|errors| errors);
    if !checked {
        answer.tried = "kjk did not start the game, because the mod has errors.".into();
        answer.failure = Some("Correct the mistakes in the mod's files, and try it again.".into());
        answer.not_started = true;
        return Ok(answer);
    }
    let folder = trials::new_folder(&service.paths, &found.manifest.id)?;
    let profile = mod_making::trial_profile(service, &found, wish.in_profile, &folder)?;
    let window = wish.window != Window::None;
    let job = Job {
        mod_dir: found.dir.clone(),
        window,
        mcp: wish.mcp,
        wish: wish.trial.clone(),
    };
    mod_making::write_json(&folder.join(mod_trial::JOB), &job)?;
    let game = Trial {
        folder: &folder,
        home: trials::home(&service.paths),
        profile: &profile,
        window,
    };
    if wish.window == Window::LeaveOpen {
        let plan = game.leave_open(waiting)?;
        answer.tried = plan.tried;
        answer.notes = plan.notes;
        answer
            .notes
            .push("The game is open. The trial does not change the player's own saves.".into());
        return Ok(answer);
    }
    let names = names_of(&found);
    let to = out.map_or_else(|| mod_making::write_folder(&folder), Ok)?;
    let mut log = String::new();
    let (mut run, mut runs) = (0, 1);
    while run < runs {
        let ended = game.run(run, waiting)?;
        let plan = game.plan(&ended)?;
        if run == 0 {
            runs = plan.runs.len();
            answer.tried = plan.tried;
            answer.said = plan.said;
            answer.notes = plan.notes;
            answer.failure = plan.failure;
        }
        let run_folder = game.folder_of(run);
        answer.log_files.push(shown(&run_folder.join(LOG)));
        if let Some(planned) = plan.runs.get(run) {
            answer.collect(&planned.pictures, &ended, &to);
        }
        log.push_str(&ended.log);
        if let Some(failure) = Failure::of(&ended) {
            answer.failure = Some(failure.why);
            answer.last_message = failure.last;
            break;
        }
        run += 1;
    }
    let (lines, music) = read_log(&log, &names);
    answer.log_left_out = lines.len().saturating_sub(MOST_LINES);
    answer.log = lines.into_iter().take(MOST_LINES).collect();
    let played = music.into_iter();
    answer
        .said
        .extend(played.map(|file| format!("The game played the mod's music file {file}.")));
    mod_pictures::keep_cover(service, &found, for_card(&answer.pictures));
    Ok(answer)
}

/// The one of the `pictures` of a trial for the mod's card in the launcher:
/// the close-up of the item in the hand, or else the first one. A new game can
/// begin with a black screen, so its last picture is the one for the card.
pub fn for_card(pictures: &[String]) -> Option<&String> {
    let close_up =
        |file: &&String| Path::new(file).file_stem() == Some(mod_trial::CLOSE_UP.as_ref());
    let new_game = |file: &&String| {
        let name = Path::new(file).file_stem().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with(mod_trial::NEW_GAME_SHOT))
    };
    (pictures.iter().find(close_up))
        .or(pictures.iter().rfind(new_game))
        .or(pictures.first())
}

/// The log file in the folder of a run.
const LOG: &str = "log.txt";

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl TryAnswer {
    /// Copies the pictures `planned` of a run to the folder `to`. A run that
    /// stopped early does not have all of them.
    fn collect(&mut self, planned: &[Picture], ended: &Ended, to: &WriteFolder) {
        let Some(from) = &ended.run_folder else {
            return;
        };
        for picture in planned {
            let made = mod_making::copy_picture(&from.join(&picture.file), to, &picture.file);
            if let Some(file) = made {
                self.pictures.push(file.clone());
                self.shown.push(Picture {
                    file,
                    shows: picture.shows.clone(),
                });
            }
        }
    }
}

/// The runs of the game for one trial.
struct Trial<'a> {
    folder: &'a Path,
    home: PathBuf,
    profile: &'a Path,
    window: bool,
}

impl Trial<'_> {
    /// The working folder of the run `run`, with its log.
    fn folder_of(&self, run: usize) -> PathBuf {
        match run {
            0 => self.folder.to_path_buf(),
            run => self.folder.join(format!("run-{}", run + 1)),
        }
    }

    /// Runs `with` with the child process of the run `run`.
    fn child<T>(
        &self,
        run: usize,
        with: impl FnOnce(&ChildRun) -> std::result::Result<T, String>,
    ) -> Result<T> {
        let folder = self.folder_of(run);
        std::fs::create_dir_all(&folder).map_err(|error| Error::io(folder.display(), error))?;
        with(&ChildRun {
            args: vec![
                "--profile".into(),
                self.profile.into(),
                "run-trial".into(),
                self.folder.into(),
                run.to_string().into(),
            ],
            folder: &folder,
            home: &self.home,
            settings: self.settings()?,
            limit: (!self.window).then_some(LIMIT),
        })
        .map_err(Error::bad)
    }

    /// The settings of the trial. Pictures are made with kjk's own settings.
    /// A person plays with a copy of their settings.
    fn settings(&self) -> Result<PathBuf> {
        if !self.window {
            return Ok(self.home.join("settings.json"));
        }
        let copy = self.folder.join("settings.json");
        if let Some(own) = kjk_game::settings::file().filter(|own| own.is_file()) {
            std::fs::copy(&own, &copy).map_err(|error| Error::io(own.display(), error))?;
        }
        Ok(copy)
    }

    fn run(&self, run: usize, waiting: &mut dyn FnMut()) -> Result<Ended> {
        self.child(run, |child| child.wait(waiting))
    }

    /// What the child process decided. `ended` says why there is nothing,
    /// when it is so.
    fn plan(&self, ended: &Ended) -> Result<Plan> {
        match (self.planned(), Failure::of(ended)) {
            (Some(made), _) => made.map_err(not_tried),
            (None, Some(failure)) => Err(failure.error()),
            (None, None) => Err(Error::bad("The game did not start.")),
        }
    }

    fn planned(&self) -> Option<std::result::Result<Plan, String>> {
        let text = std::fs::read(self.folder.join(mod_trial::PLAN)).ok()?;
        serde_json::from_slice(&text).ok()
    }

    /// Opens the game for a person, and answers when it runs.
    fn leave_open(&self, waiting: &mut dyn FnMut()) -> Result<Plan> {
        let open = Open {
            ready: &|| self.planned().is_some(),
            within: LIMIT,
            more: OPENS,
        };
        match self.child(0, |child| child.leave_open(waiting, &open))? {
            Some(ended) => {
                self.plan(&ended)?;
                let failure = Failure::of(&ended).map(Failure::error);
                Err(failure.unwrap_or_else(|| Error::bad("The game closed at once.")))
            }
            None => (self.planned())
                .unwrap_or_else(|| Ok(Plan::default()))
                .map_err(not_tried),
        }
    }
}

/// The error of a trial that the game cannot start. `why` can quote the mod.
fn not_tried(why: String) -> Error {
    Error::bad("kjk could not try the mod.").quoting(why)
}

/// Why a run did not end as it should, in kjk's own words.
struct Failure {
    why: String,
    /// The last thing that the game printed outside its log.
    last: Option<String>,
}

impl Failure {
    fn of(ended: &Ended) -> Option<Failure> {
        Some(Failure {
            why: ended.failure.clone()?,
            last: last_message(&ended.log),
        })
    }

    fn error(self) -> Error {
        let error = Error::bad(self.why);
        match self.last {
            Some(last) => error.quoting(format!("The last message: {last}")),
            None => error,
        }
    }
}

/// The last thing in `log` that the game printed outside its log, or the
/// message of its crash.
fn last_message(log: &str) -> Option<String> {
    let log = untrusted::clean_lines(log);
    let panic = log.lines().position(|line| line.contains("panicked at"));
    let words = match panic {
        // The line after the place of the panic says what went wrong.
        Some(at) => log.lines().skip(at).take(2).collect::<Vec<_>>().join(" "),
        None => {
            let own = |line: &&str| !line.trim().is_empty() && entry(line).is_none();
            let failed = |line: &&str| line.contains(" ERROR console: failed: ");
            let mut lines = log.lines().rev();
            let last = lines.clone().find(failed).or_else(|| lines.find(own));
            last.unwrap_or("").trim().to_string()
        }
    };
    (!words.is_empty()).then_some(words)
}

/// What `kjk mod check` finds in the mod: warnings, or errors in `Err`.
fn issues_of(found: &Found, service: &Service) -> std::result::Result<Vec<String>, Vec<String>> {
    let report = mod_making::check_report(service, &found.dir);
    let warnings = report["warnings"].as_array().into_iter().flatten();
    let texts = warnings.filter_map(|text| text.as_str().map(str::to_string));
    match report["status"].as_str() {
        Some("ok") => Ok(texts.collect()),
        // The report has one line for each mistake.
        _ => Err((report["error"].as_str().unwrap_or("").lines())
            .map(str::to_string)
            .collect()),
    }
}

/// The names in the game's log that belong to the mod: its ID, its files and
/// its records. Short names are left out, because they are in other words
/// too.
fn names_of(found: &Found) -> Vec<String> {
    let index = DirIndex::of_mod_folder(&found.dir).ok();
    let files = (index.iter().flat_map(DirIndex::iter)).filter_map(|(rel, _)| {
        let file = rel.rsplit('/').next()?;
        Some(file.split('.').next()?.to_string())
    });
    let patches =
        mod_checks::patches_of(&found.manifest, &found.dir).unwrap_or_else(|_| Vec::new());
    let records = patches.iter().filter_map(|(_, patch)| match &patch.record {
        RecordId::OverrideGff { resref, .. } => Some(resref.clone()),
        RecordId::TwoDa { label, .. } => Some(label.clone()),
        _ => None,
    });
    files
        .chain(records)
        .chain([found.manifest.id.clone()])
        .filter(|name| name.len() > 4)
        .map(|name| name.to_ascii_lowercase())
        .collect()
}

/// Messages about the computer, the graphics driver, kjk itself, or a sound of
/// the test area. Every run has them, also a run without mods.
const NOISE: [&str; 8] = [
    "symphonia",
    "bevy_",
    "wgpu",
    "a pipeline compiled after the warm-up",
    "CompositingSpace",
    "Steam Workshop items",
    "sound pl_plastsm_lock not played",
    "sound *ssf/pc18/",
];

/// A line of the log: its level, the part of the game that wrote it, and the
/// message.
fn entry(line: &str) -> Option<(&str, &str, &str)> {
    let (time, rest) = line.split_once(' ')?;
    let dated = time.ends_with('Z') && time.starts_with(|c: char| c.is_ascii_digit());
    let (level, rest) = rest.trim_start().split_once(' ')?;
    let (from, text) = rest.split_once(": ")?;
    dated.then_some((level, from, text.trim()))
}

/// The warnings and errors in `log`, those with one of the names `names`
/// first, and the music files with such a name that the game played.
pub fn read_log(log: &str, names: &[String]) -> (Vec<LogLine>, Vec<String>) {
    let named = |text: &str| {
        let text = text.to_ascii_lowercase();
        names.iter().any(|name| text.contains(name.as_str()))
    };
    let mut lines: Vec<LogLine> = Vec::new();
    let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut music = Vec::new();
    for line in untrusted::clean_lines(log).lines() {
        let found = match entry(line) {
            Some(("WARN", from, text)) => ("warning", from, text),
            Some(("ERROR", from, text)) => ("error", from, text),
            Some((_, "sound", text)) => {
                let file = text.strip_prefix("plays track=music file=");
                let file = file.and_then(|rest| rest.split(' ').next());
                if let Some(file) = file.filter(|file| named(file))
                    && !music.iter().any(|played| played == file)
                {
                    music.push(file.to_string());
                }
                continue;
            }
            None if line.contains("panicked at") => ("error", "kjk", line.trim()),
            _ => continue,
        };
        let (level, from, text) = found;
        if NOISE.iter().any(|noise| line.contains(noise)) {
            continue;
        }
        let at = *(seen.entry((from.to_string(), text.to_string()))).or_insert(lines.len());
        match lines.get_mut(at) {
            Some(line) => line.times += 1,
            None => lines.push(LogLine {
                level,
                from: from.to_string(),
                text: text.to_string(),
                times: 1,
                names_mod: named(text),
            }),
        }
    }
    lines.sort_by_key(|line| (!line.names_mod, line.level != "error"));
    (lines, music)
}
