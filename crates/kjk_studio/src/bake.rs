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
//!   bake such a module twice, and the levels are the same.
//!
//! The bake lands where the scripts put theirs,
//! `target/light-kinds/game/bake-<module>/bake/<label>`, with its dump,
//! levels and logs beside it, so the Baked view lists it with theirs. An
//! editor of a release package, which has no checkout, bakes into
//! `light-kinds/game/...` in kjk's own folder (`light_kinds_of`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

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

/// The tag of the lines `kjk detail-bake --serve` answers with
/// (`detail_bake::SERVE_TAG`).
const SERVE_TAG: &str = "detail-bake-serve";

/// A bake that stays open for an area and its settings (`kjk detail-bake
/// --serve`). Each bake after the first reuses what did not change, so a
/// lamp's edit is baked again in a few seconds instead of a minute.
struct OpenBake {
    /// Its command line, which a bake with other settings does not share.
    args: Vec<std::ffi::OsString>,
    child: std::sync::Arc<Mutex<std::process::Child>>,
    input: std::process::ChildStdin,
    /// Its answers, one a request (`SERVE_TAG`).
    answers: Receiver<String>,
    /// What it wrote since the last request.
    log: std::sync::Arc<Mutex<String>>,
}

/// The editor's open bake, at most one.
static OPEN: Mutex<Option<OpenBake>> = Mutex::new(None);

/// The command line of `plan`'s bake: everything but the lights, the output
/// folder and the levels files, which come with each request. These are
/// the flags `tools/light-kinds/bake.sh` passes for the same entry. The
/// editor bakes set `b` alone (`--b-only`), as it shows nothing else, with
/// the bounces' fields on the graphics card (`--gpu-fields`).
fn serve_args(plan: &Plan, levels: &Levels, weigh: bool) -> Vec<std::ffi::OsString> {
    let entry = &plan.entry;
    let mut args: Vec<std::ffi::OsString> = vec![crate::child::profile_arg(&plan.profile)];
    let mut push = |words: &[&str]| args.extend(words.iter().map(std::ffi::OsString::from));
    push(&["detail-bake", &format!("--game={}", plan.game), "--gpu"]);
    if let Some(sun) = &entry.sun_args {
        push(&["--sun", sun]);
    }
    if let Some(skylights) = &entry.skylights {
        push(&["--skylights", skylights]);
    }
    if !entry.even {
        push(&["--no-even"]);
    }
    if weigh {
        push(&["--weigh"]);
    }
    if entry.fill_stored {
        push(&["--fill-stored"]);
    }
    if entry.every_room {
        push(&["--every-room"]);
    }
    if entry.stored_backdrop {
        push(&["--stored-backdrop"]);
    }
    if entry.open_sky {
        push(&["--open-sky"]);
    }
    if !entry.sky_rooms.is_empty() {
        push(&["--sky-rooms", &entry.sky_rooms.join(",")]);
    }
    for (key, value) in [
        ("least", entry.least),
        ("most", entry.most),
        ("floor", entry.floor),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key.to_string(), value?)))
    .chain(entry.sky.iter().cloned())
    {
        push(&[&format!("--{}", key.replace('_', "-")), &value.to_string()]);
    }
    if let Levels::Share(share, _) = levels {
        push(&["--levels-of", &entry.of, "--share", &share.to_string()]);
        if let Some(ceiling) = entry.ceiling {
            push(&["--ceiling", &ceiling.to_string()]);
        }
    }
    push(&[
        "--placeables",
        "--placeable-light",
        "--gpu-fields",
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
    let (send, answers) = channel();
    let kept = log.clone();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(output)
            .lines()
            .map_while(Result::ok)
        {
            match line
                .strip_prefix(SERVE_TAG)
                .and_then(|rest| rest.strip_prefix('\t'))
            {
                Some(answer) => {
                    if send.send(answer.to_string()).is_err() {
                        return;
                    }
                }
                None => {
                    let mut log = kept
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    log.push_str(&line);
                    log.push('\n');
                }
            }
        }
    });
    let kept = log.clone();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(errors)
            .lines()
            .map_while(Result::ok)
        {
            let mut log = kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            log.push_str(&line);
            log.push('\n');
        }
    });
    let open = OpenBake {
        args,
        child,
        input,
        answers,
        log,
    };
    match open.answers.recv() {
        Ok(answer) if answer == "ready" => Ok(open),
        Ok(answer) => {
            crate::child::stop_kept(&open.child);
            Err(format!(
                "detail-bake did not start: {}",
                answer.replace('\t', " ")
            ))
        }
        Err(_) => {
            crate::child::stop_kept(&open.child);
            let log = open
                .log
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let tail: Vec<&str> = log.lines().rev().take(4).collect();
            Err(format!(
                "detail-bake stopped: {}",
                tail.into_iter().rev().collect::<Vec<_>>().join(" / ")
            ))
        }
    }
}

/// One bake of `plan` into `out`, by the editor's open bake, with its
/// output in `log`. The open bake is started first where there is none, or
/// where its settings differ.
fn detail_bake(
    plan: &Plan,
    levels: &Levels,
    weigh: bool,
    out: &Path,
    log: &Path,
) -> Result<String, String> {
    use std::io::Write as _;
    let args = serve_args(plan, levels, weigh);
    let mut open = OPEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if open.as_ref().is_some_and(|open| open.args != args) {
        if let Some(old) = open.take() {
            crate::child::stop_kept(&old.child);
        }
    }
    if open.is_none() {
        *open = Some(open_bake(&plan.program, args)?);
    }
    let Some(bake) = open.as_mut() else {
        return Err("no open bake".into());
    };
    bake.log
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    let path = |path: &Path| path.to_string_lossy().replace(['\t', '\n'], " ");
    let (levels_file, levels_out) = match levels {
        Levels::File(file) => (path(file), String::new()),
        Levels::Share(_, file) => (String::new(), path(file)),
    };
    let request = format!(
        "bake\t{}\t{}\t{levels_file}\t{levels_out}\n",
        path(&plan.dump),
        path(out)
    );
    let answer = bake
        .input
        .write_all(request.as_bytes())
        .and_then(|()| bake.input.flush())
        .ok()
        .and_then(|()| bake.answers.recv().ok());
    let text = bake
        .log
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let _ = std::fs::write(log, &text);
    match answer {
        Some(answer) if answer.starts_with("baked") => {
            // The bake's report, which the log of a bake of its own held.
            let report = std::fs::read_dir(out)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .find_map(|area| std::fs::read_to_string(area.path().join("detail-bake.txt")).ok())
                .unwrap_or_default();
            Ok(format!("{text}{report}"))
        }
        Some(answer) => Err(format!(
            "kjk detail-bake failed ({}): {}",
            log.display(),
            answer
                .trim_start_matches("failed")
                .trim()
                .replace('\t', " ")
        )),
        None => {
            // The open bake stopped. The next bake starts another.
            if let Some(old) = open.take() {
                crate::child::stop_kept(&old.child);
            }
            let tail: Vec<&str> = text.lines().rev().take(4).collect();
            Err(format!(
                "kjk detail-bake stopped ({}): {}",
                log.display(),
                tail.into_iter().rev().collect::<Vec<_>>().join(" / ")
            ))
        }
    }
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
