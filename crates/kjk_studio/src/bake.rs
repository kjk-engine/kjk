//! Baking the fitted lights from the editor (`docs/LEVEL-EDIT.md`, "Bakes"):
//! what `tools/light-kinds/bake.sh` does, with the editor's own scene in
//! place of a launch of the game.
//!
//! The editor saves, then writes the lights of the scene it draws to a
//! dump (`fitted_lights::dump_lights`), as the game writes them for
//! `KJK_FITTED_DUMP`. `kjk detail-bake --gpu` bakes from it on a thread of
//! its own while the editor keeps working, set as `data/lights/bake.toml`
//! sets the module:
//!
//! - a module with a levels file bakes once, held to that file;
//! - a module with a share bakes once too, held to the share of each room's
//!   level, which the bake works out itself (`--levels-of`). The scripts
//!   bake such a module twice, and the levels are the same. A module whose
//!   bake lights fewer rooms than the scripts' measuring run
//!   (`BakeEntry::lights_fewer_rooms`) is measured first by a run of its
//!   own, as the scripts measure it, and then baked held to those levels.
//!
//! The bake lands where the scripts put theirs,
//! `target/light-kinds/game/bake-<module>/bake/<label>`, with its dump,
//! levels and logs beside it, so the Baked view lists it with theirs. An
//! editor of a release package, which has no checkout, bakes into
//! `light-kinds/game/...` in kjk's own folder (`light_kinds_of`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

use studio_core::bake_serve::{Answer, Request, RequestLevels};

/// A bake running.
pub struct BakeJob {
    pub label: String,
    pub started: std::time::Instant,
    /// What it is doing now.
    pub status: String,
    steps: Mutex<Receiver<Step>>,
}

/// What a bake's thread says.
enum Step {
    Status(String),
    /// The baked lightmaps' folder (`.../<area>/b`), or why there is none.
    Done(Result<PathBuf, String>),
}

/// What a bake needs, gathered before its thread starts.
pub struct Plan {
    /// The `kjk` program, which `detail-bake` is a verb of.
    pub program: PathBuf,
    /// The temporary `--profile` file for the project, so `kjk detail-bake`
    /// reads the project's mod folder directly.
    pub profile: PathBuf,
    pub project: String,
    pub module: String,
    pub game: String,
    /// The light data folder, which the module's levels file is relative
    /// to.
    pub light_data: PathBuf,
    pub entry: studio_core::levels::BakeEntry,
    /// The level each room aims at as the project has changed them, when
    /// it has: the bake is held to these, not to the light data's.
    pub own_levels: Option<std::collections::BTreeMap<String, f32>>,
    /// The area's scratch folder (`target/light-kinds/game/bake-<module>`).
    pub folder: PathBuf,
    pub label: String,
    /// The dump of the scene's lights, written already.
    pub dump: PathBuf,
}

/// The folder of a module's bakes in the bakes' folder `light_kinds` (`light_kinds_of`).
pub fn folder_of(light_kinds: &Path, module: &str) -> PathBuf {
    light_kinds.join("game").join(format!("bake-{module}"))
}

/// A label for a bake made now: the month, day and time, as `bake.sh`
/// makes them, with the seconds, and `ed` for the editor.
pub fn label_now() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // The day's number since 1970 and the time of day, in UTC.
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    let (_, month_day) = civil(days);
    format!(
        "{month_day}-{:02}{:02}{:02}-ed",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

/// The month and day (`MMDD`) of the day `days` after 1 January 1970, with
/// its year.
fn civil(days: u64) -> (i64, String) {
    // Howard Hinnant's civil-from-days, for the proleptic Gregorian
    // calendar.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, format!("{month:02}{day:02}"))
}

impl BakeJob {
    /// Starts `plan`'s bake on a thread of its own.
    pub fn start(plan: Plan) -> BakeJob {
        let (send, steps) = channel();
        let label = plan.label.clone();
        std::thread::Builder::new()
            .name("bake".into())
            .spawn(move || {
                let done = run(&plan, &send);
                let _ = send.send(Step::Done(done));
            })
            .expect("a thread starts");
        BakeJob {
            label,
            started: std::time::Instant::now(),
            status: "Starting…".into(),
            steps: Mutex::new(steps),
        }
    }

    /// What the thread said since: its new status, and at its end the bake
    /// (`Some`).
    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        use std::sync::mpsc::TryRecvError;
        let Ok(steps) = self.steps.lock() else {
            return Some(Err("Bake thread crashed.".into()));
        };
        loop {
            match steps.try_recv() {
                Ok(Step::Status(status)) => self.status = status,
                Ok(Step::Done(done)) => return Some(done),
                Err(TryRecvError::Empty) => return None,
                // The thread is gone and sent no end: the bake is over, so
                // another can start.
                Err(TryRecvError::Disconnected) => {
                    return Some(Err("Bake exited unexpectedly.".into()));
                }
            }
        }
    }
}

/// Where a bake's rooms take their levels from.
enum Levels<'a> {
    /// A levels file.
    File(&'a Path),
    /// A share of each room's own level, which the bake works out itself
    /// and writes to the file.
    Share(f32, &'a Path),
}

/// How long the open bake may write nothing before Studio takes it as hung.
/// It is then stopped, the bake fails, and the next bake starts another.
/// A bake writes a line at the end of each stage, and the graphics card's
/// own wait for one chunk of work is at most 30 seconds (`WAIT_LIMIT` in
/// `detail_bake/gpu.rs`).
const SILENT_MOST: std::time::Duration = std::time::Duration::from_secs(600);

/// A bake that stays open for an area and its settings (`kjk detail-bake
/// --serve`). Each bake after the first reuses what did not change, so a
/// lamp's edit is baked again in a few seconds instead of a minute.
struct OpenBake {
    /// Its command line, which a bake with other settings does not share.
    args: Vec<std::ffi::OsString>,
    child: std::sync::Arc<Mutex<std::process::Child>>,
    input: std::process::ChildStdin,
    /// Its answers, one for each request (`studio_core::bake_serve`), or
    /// why a line it tagged as an answer is not one.
    answers: Receiver<Result<Answer, String>>,
    /// What it wrote since the last request.
    log: std::sync::Arc<Mutex<String>>,
    /// When it last wrote a line.
    heard: std::sync::Arc<Mutex<std::time::Instant>>,
}

/// Why an open bake gave no answer.
enum NoAnswer {
    /// It ended, killed or crashed, or Studio stopped its runs.
    Ended,
    /// It wrote nothing for `SILENT_MOST`, and was stopped.
    Silent,
    /// It wrote a line tagged as an answer that is not one, for this
    /// reason, and was stopped.
    Garbled(String),
}

impl OpenBake {
    /// Whether its process still runs.
    fn alive(&self) -> bool {
        matches!(
            self.child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .try_wait(),
            Ok(None)
        )
    }

    /// Sends one request and waits for its answer. It returns the answer
    /// and what the bake wrote meanwhile, or `None` where the request
    /// could not be sent. The silence before the answer is counted from
    /// the request, not from the bake's last line before it.
    fn ask(&mut self, request: &str) -> Option<(Result<Answer, NoAnswer>, String)> {
        use std::io::Write as _;
        self.log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        *self
            .heard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = std::time::Instant::now();
        (self.input.write_all(request.as_bytes()))
            .and_then(|()| self.input.flush())
            .ok()?;
        let answer = self.next_answer();
        let text = self
            .log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Some((answer, text))
    }

    /// Its next answer. An open bake that writes nothing for `SILENT_MOST`,
    /// or that writes an answer that is not understood, is stopped.
    fn next_answer(&self) -> Result<Answer, NoAnswer> {
        use std::sync::mpsc::RecvTimeoutError;
        loop {
            match self.answers.recv_timeout(std::time::Duration::from_secs(1)) {
                Ok(Ok(answer)) => return Ok(answer),
                Ok(Err(why)) => {
                    crate::child::stop_kept(&self.child);
                    return Err(NoAnswer::Garbled(why));
                }
                Err(RecvTimeoutError::Disconnected) => return Err(NoAnswer::Ended),
                Err(RecvTimeoutError::Timeout) => {
                    let heard = *self
                        .heard
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if heard.elapsed() > SILENT_MOST {
                        crate::child::stop_kept(&self.child);
                        return Err(NoAnswer::Silent);
                    }
                }
            }
        }
    }

    /// The last lines it wrote, joined, for an error.
    fn log_tail(&self) -> String {
        let log = self
            .log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tail: Vec<&str> = log.lines().rev().take(4).collect();
        tail.into_iter().rev().collect::<Vec<_>>().join(" / ")
    }
}

/// The editor's open bake. There is at most one at a time.
static OPEN: Mutex<Option<OpenBake>> = Mutex::new(None);

/// The command line of `plan`'s bake: everything but the lights, the output
/// folder and the levels files, which come with each request. These are
/// the flags `tools/light-kinds/bake.sh` passes for the same entry, which
/// keep the bounces' fields on the graphics card unless the entry says
/// otherwise (`BakeEntry::measure_flags`). The editor bakes set `b` alone
/// (`--b-only`), as it shows nothing else.
fn serve_args(plan: &Plan, levels: &Levels, weigh: bool) -> Vec<std::ffi::OsString> {
    let entry = &plan.entry;
    let mut args: Vec<std::ffi::OsString> = vec![crate::child::profile_arg(&plan.profile)];
    let mut push = |words: &[&str]| args.extend(words.iter().map(std::ffi::OsString::from));
    push(&["detail-bake", &format!("--game={}", plan.game), "--gpu"]);
    // The suns themselves come with each request, so that the bake stays open
    // while they move. These only say that there are some.
    if entry.sun_args.is_some() {
        push(&["--sun", "0 0 1 0 0 0 0 0 0"]);
    }
    if let Some(skylights) = &entry.skylights {
        push(&["--skylights", skylights]);
    }
    if weigh {
        push(&["--weigh"]);
    }
    let flags = entry.flags();
    push(&flags.iter().map(String::as_str).collect::<Vec<_>>());
    if let Levels::Share(share, _) = levels {
        push(&["--levels-of", &entry.of, "--share", &share.to_string()]);
        if let Some(ceiling) = entry.ceiling {
            push(&["--ceiling", &ceiling.to_string()]);
        }
    }
    push(&[
        "--placeables",
        "--placeable-light",
        "--b-only",
        "--serve",
        "--",
        &plan.module,
    ]);
    args
}

/// Starts a bake that stays open with `args`, and waits for it to say it
/// is ready.
fn open_bake(program: &Path, args: Vec<std::ffi::OsString>) -> Result<OpenBake, String> {
    use std::io::BufRead as _;
    let mut command = std::process::Command::new(program);
    command.args(&args);
    let child = crate::child::spawn_kept(command)
        .map_err(|error| format!("Failed to start detail-bake: {error}"))?;
    let (input, output, errors) = {
        let mut guard = child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (guard.stdin.take(), guard.stdout.take(), guard.stderr.take())
    };
    let (Some(input), Some(output), Some(errors)) = (input, output, errors) else {
        crate::child::stop_kept(&child);
        return Err("detail-bake started without its pipes".into());
    };
    let log: std::sync::Arc<Mutex<String>> = std::sync::Arc::default();
    let heard = std::sync::Arc::new(Mutex::new(std::time::Instant::now()));
    let (send, answers) = channel();
    // Each line the bake writes is when it was last heard. A line that is
    // not an answer goes in its log.
    let note = {
        let (log, heard) = (log.clone(), heard.clone());
        move |line: Option<&str>| {
            *heard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = std::time::Instant::now();
            if let Some(line) = line {
                let mut log = log
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                log.push_str(line);
                log.push('\n');
            }
        }
    };
    let note_out = note.clone();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(output)
            .lines()
            .map_while(Result::ok)
        {
            match Answer::parse(&line) {
                Some(answer) => {
                    note_out(None);
                    if send.send(answer).is_err() {
                        return;
                    }
                }
                None => note_out(Some(&line)),
            }
        }
    });
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(errors)
            .lines()
            .map_while(Result::ok)
        {
            note(Some(&line));
        }
    });
    let open = OpenBake {
        args,
        child,
        input,
        answers,
        log,
        heard,
    };
    match open.next_answer() {
        Ok(Answer::Ready) => Ok(open),
        Ok(answer) => {
            crate::child::stop_kept(&open.child);
            let why = match answer {
                Answer::Failed(why) => why,
                _ => "it answered before it was ready".into(),
            };
            Err(format!("detail-bake did not start: {why}"))
        }
        Err(NoAnswer::Ended) => {
            crate::child::stop_kept(&open.child);
            Err(format!("detail-bake stopped: {}", open.log_tail()))
        }
        Err(NoAnswer::Silent) => Err(format!(
            "detail-bake wrote nothing for {} seconds while it started, and was stopped: {}",
            SILENT_MOST.as_secs(),
            open.log_tail()
        )),
        Err(NoAnswer::Garbled(why)) => Err(format!(
            "detail-bake did not start, and was stopped, because {why}"
        )),
    }
}

/// One bake of `plan` into `out`, by the editor's open bake, with its
/// output in `log`. The open bake is started first where there is none,
/// where its settings differ, or where it ended since the last bake, as
/// when Studio stopped its runs on a switch of project or the bake was
/// killed. When it turns out to have ended as the request is sent, one
/// more is started for the request.
fn detail_bake(
    plan: &Plan,
    levels: &Levels,
    weigh: bool,
    out: &Path,
    log: &Path,
) -> Result<String, String> {
    let args = serve_args(plan, levels, weigh);
    let request = Request::Bake {
        lights: plan.dump.clone(),
        out: out.to_path_buf(),
        levels: match levels {
            Levels::File(file) => RequestLevels::File(file.to_path_buf()),
            Levels::Share(_, file) => RequestLevels::WorkOutInto(file.to_path_buf()),
        },
    }
    .line()?;
    let request = match &plan.entry.sun_args {
        Some(suns) => Request::Suns(suns.clone()).line()? + request.as_str(),
        None => request,
    };
    let mut open = OPEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut tries = 0;
    let (answer, text) = loop {
        tries += 1;
        if open
            .as_ref()
            .is_some_and(|open| open.args != args || !open.alive())
            && let Some(old) = open.take()
        {
            crate::child::stop_kept(&old.child);
        }
        let fresh = open.is_none();
        if fresh {
            *open = Some(open_bake(&plan.program, args.clone())?);
        }
        let Some(bake) = open.as_mut() else {
            return Err("no open bake".into());
        };
        match bake.ask(&request) {
            Some(asked) => break asked,
            None if !fresh && tries == 1 => {
                if let Some(old) = open.take() {
                    crate::child::stop_kept(&old.child);
                }
            }
            None => break (Err(NoAnswer::Ended), String::new()),
        }
    };
    let _ = std::fs::write(log, &text);
    match answer {
        Ok(Answer::Baked(_)) => {
            // The bake's report, which the log of a bake of its own held.
            let report = std::fs::read_dir(out)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .find_map(|area| std::fs::read_to_string(area.path().join("detail-bake.txt")).ok())
                .unwrap_or_else(String::new);
            Ok(format!("{text}{report}"))
        }
        Ok(Answer::Failed(why)) => {
            Err(format!("kjk detail-bake failed ({}): {why}", log.display()))
        }
        Ok(Answer::Ready) => Err(format!(
            "kjk detail-bake answered that it is ready, and not with a bake ({})",
            log.display()
        )),
        Err(stopped) => {
            // The open bake stopped. The next bake starts another.
            if let Some(old) = open.take() {
                crate::child::stop_kept(&old.child);
            }
            let tail: Vec<&str> = text.lines().rev().take(4).collect();
            let tail = tail.into_iter().rev().collect::<Vec<_>>().join(" / ");
            Err(match stopped {
                NoAnswer::Ended => format!("kjk detail-bake stopped ({}): {tail}", log.display()),
                NoAnswer::Silent => format!(
                    "kjk detail-bake wrote nothing for {} seconds, and was stopped ({}): {tail}",
                    SILENT_MOST.as_secs(),
                    log.display()
                ),
                NoAnswer::Garbled(why) => format!(
                    "kjk detail-bake was stopped, because {why} ({}): {tail}",
                    log.display()
                ),
            })
        }
    }
}

/// A folder that is removed, with everything in it, when this is dropped.
struct RemoveDirOnDrop(PathBuf);

impl Drop for RemoveDirOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Measures each room's level for `plan` into the levels file `levels`, at
/// `share` of it, as the measuring run of `tools/light-kinds/rebake.sh`
/// measures it: a bake of its own with the sun and the measuring run's
/// flags (`BakeEntry::measure_flags`), and without the placeables. Its
/// lightmaps go beside the bake's, in the folder `<label>-first`, which is
/// removed when the measuring run ends or fails. Its log stays, as
/// `first-<label>.log`.
fn measure_levels(plan: &Plan, share: f32, weigh: bool, levels: &Path) -> Result<(), String> {
    let entry = &plan.entry;
    let label = &plan.label;
    let out = plan.folder.join("bake").join(format!("{label}-first"));
    let _removed = RemoveDirOnDrop(out.clone());
    let log = plan.folder.join(format!("first-{label}.log"));
    let mut command = std::process::Command::new(&plan.program);
    command.arg(crate::child::profile_arg(&plan.profile));
    command.args(["detail-bake", &format!("--game={}", plan.game), "--gpu"]);
    if let Some(sun) = &entry.sun_args {
        command.args(["--sun", sun]);
    }
    if let Some(skylights) = &entry.skylights {
        command.args(["--skylights", skylights]);
    }
    if weigh {
        command.arg("--weigh");
    }
    command.args(entry.measure_flags());
    command.args(["--levels-of", &entry.of, "--share", &share.to_string()]);
    if let Some(ceiling) = entry.ceiling {
        command.args(["--ceiling", &ceiling.to_string()]);
    }
    command.arg("--levels-out").arg(levels);
    command.arg("--lights").arg(&plan.dump);
    command.arg("--out").arg(&out);
    command.args(["--b-only", "--", &plan.module]);
    let ran = crate::child::output(command)
        .map_err(|error| format!("Failed to start detail-bake to measure the levels: {error}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    let _ = std::fs::write(&log, &text);
    if !ran.status.success() {
        let tail: Vec<&str> = text.lines().rev().take(4).collect();
        let tail = tail.into_iter().rev().collect::<Vec<_>>().join(" / ");
        return Err(format!(
            "kjk detail-bake failed to measure the levels ({}): {tail}",
            log.display()
        ));
    }
    Ok(())
}

/// The bake (`bake.sh`'s two ways), telling `send` how far it is.
fn run(plan: &Plan, send: &Sender<Step>) -> Result<PathBuf, String> {
    let say = |status: String| {
        let _ = send.send(Step::Status(status));
    };
    let bakes = plan.folder.join("bake");
    std::fs::create_dir_all(&bakes).map_err(|error| format!("{}: {error}", bakes.display()))?;
    let label = &plan.label;
    let levels_path = plan.folder.join(format!("levels-{label}.txt"));
    let weigh = plan.entry.of == "lit";
    // The levels file is read from inside the light data alone.
    let mut levels = Levels::File(&levels_path);
    match (plan.entry.levels_file()?, plan.entry.share) {
        _ if plan.own_levels.is_some() => {
            let levels = (plan.own_levels.clone()).unwrap_or_else(std::collections::BTreeMap::new);
            let text = studio_core::levels::write_levels(
                None,
                &levels,
                &format!(
                    "The level each room of {} aims at, as the project {} has them.",
                    plan.module, plan.project
                ),
            );
            std::fs::write(&levels_path, text)
                .map_err(|error| format!("{}: {error}", levels_path.display()))?;
            say(format!("Baking ({} custom room targets)…", levels.len()));
        }
        (Some(file), _) => {
            // Each level of the file times the entry's `scale`, as
            // `bake.sh` writes them.
            let source = plan.light_data.join(file);
            let scale = plan.entry.scale.unwrap_or(1.0);
            let text = std::fs::read_to_string(&source)
                .map_err(|error| format!("{}: {error}", source.display()))?;
            let mut scaled = String::new();
            for line in text.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                let level = match parts.as_slice() {
                    [_, level] if !line.starts_with('#') => level.parse::<f32>().ok(),
                    _ => None,
                };
                match level {
                    Some(level) => {
                        scaled.push_str(&format!("{} {:.4}\n", parts[0], level * scale));
                    }
                    None => {
                        scaled.push_str(line);
                        scaled.push('\n');
                    }
                }
            }
            std::fs::write(&levels_path, scaled)
                .map_err(|error| format!("{}: {error}", levels_path.display()))?;
            say(format!("Baking (targets from {file})…"));
        }
        (None, Some(share)) if plan.entry.lights_fewer_rooms() => {
            // The bake's one run would measure fewer rooms than the
            // scripts' measuring run, so the levels are measured first by
            // a run of their own, with the measuring run's rooms.
            say(format!("Measuring each room's {} level…", plan.entry.of));
            measure_levels(plan, share, weigh, &levels_path)?;
            say(format!(
                "Baking ({share} of each room's {} level)…",
                plan.entry.of
            ));
        }
        (None, Some(share)) => {
            levels = Levels::Share(share, &levels_path);
            say(format!(
                "Baking ({share} of each room's {} level)…",
                plan.entry.of
            ));
        }
        (None, None) => {
            return Err(format!(
                "No bake brightness target configured for {} in bake.toml.",
                plan.module
            ));
        }
    }
    let out = bakes.join(label);
    let log = detail_bake(
        plan,
        &levels,
        weigh,
        &out,
        &plan.folder.join(format!("bake-{label}.log")),
    )?;
    let mean = log
        .lines()
        .find(|line| line.contains("mean stored level"))
        .map(str::trim)
        .unwrap_or("");
    say(format!("baked {mean}"));
    // The bake writes one folder, its area's, with set `b` in it.
    let area = std::fs::read_dir(&out)
        .map_err(|error| format!("{}: {error}", out.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.join("b").is_dir())
        .ok_or_else(|| format!("Bake output missing set b in {}.", out.display()))?;
    let set = area.join("b");
    // A level whose entry asks for dark surfaces with no lightmap gets
    // `unlit.txt` in its set, as `bake.sh` writes it.
    if plan.entry.dark_unlit {
        let note = set.join("unlit.txt");
        std::fs::write(&note, "dark\n").map_err(|error| format!("{}: {error}", note.display()))?;
    }
    Ok(set)
}
