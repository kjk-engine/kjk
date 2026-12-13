//! `perf-job`: the client of kjk's perf server. `crates/perf_job/README.md`
//! says how to use it.
//!
//! It keeps its files in its home folder, which `--home DIR` or
//! `KJK_PERF_HOME` names: the areas (`areas/<area>.json`), the server's
//! binary (`bin/`) and the server's folders (`server/`, `server-1/`, …).
//! When `--lock CMD` or `KJK_PERF_LOCK` names a lock command, perf-job runs
//! itself again under that lock before it starts a server or a job.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime};

use perf_job::{
    Area, BlockResult, Clock, Job, JobResult, LIVE_SETTINGS, Summary, Variant, paired, plan,
    summarize,
};
use serde_json::json;

const USAGE: &str = "perf-job: the client of kjk's perf server.

  perf-job run NAME --area AREA [--views a,b] [--variant \"A ...\"]...
               [--camera \"NAME X Y Z PITCH YAW [FOV] [own]\"]... [--cams FILE]
               [--exe PATH] [--frames 120] [--blocks 4] [--settle 60]
               [--view-settle 120] [--clock step|frozen|run] [--screenshots]
               [--pictures] [--out DIR] [--top 12]
      Takes the lock if there is one, starts the server if it is down, runs
      the job, prints its tables and writes OUT/NAME.json. The views
      default to every view of the area. --camera gives a photo mode camera
      in place of the area's views (note PITCH before YAW, unlike an area
      file); \"NAME own\" is the game's own camera. --cams FILE takes the
      cameras of a file whose lines are AREA NAME and a --camera's words.
      --pictures takes one picture of each view and variant, records no
      frames, and prints the pictures' paths.
  perf-job show RESULT.json [--top 40]     prints a result's tables again.
  perf-job start --area AREA [--exe PATH] [--env K=V]...   starts the server.
  perf-job status                          says what each server is doing.
  perf-job stop                            ends every server.

Every command takes --home DIR, the folder perf-job keeps its files in, or
reads it from KJK_PERF_HOME. --lock CMD, or KJK_PERF_LOCK, names a command
that runs perf-job under a lock shared with other users of the machine, as
CMD NAME PERF_JOB ARGS..., or CMD --shared NAME PERF_JOB ARGS... for a
--pictures job, which only draws. An area is the name of a file in HOME/areas, or the
path of an area file. The server's binary is --exe, or else HOME/bin/kjk-server.

A variant is one quoted string: its name, then any of
  shaders=DIR         a folder of .wesl files that replace the server's own;
  KJK_X=VALUE         a setting (live, with an area reload, or at start-up);
  display.x=VALUE     a graphics option, as the Graphics options screen sets it;
  preset=NAME         the graphics preset (classic, low, medium, high, ultra);
  startup.KJK_X=VALUE a setting given at start-up even if it could change live;
  exe=PATH            a kjk binary of its own, built with the server in it;
  timer=off           no pass timer, to measure the timer's own cost.
A variant with a start-up setting or its own binary runs on a server started
with it: the client restarts the server between such variants.";

/// Set by `KJK_PERF_LOCK_HELD=1` in a perf-job that its lock command runs.
const LOCK_HELD: &str = "KJK_PERF_LOCK_HELD";

struct Paths {
    home: PathBuf,
    server: PathBuf,
    lock: Option<PathBuf>,
}

impl Paths {
    /// The paths that `--home` and `--lock`, or `KJK_PERF_HOME` and
    /// `KJK_PERF_LOCK`, give.
    fn new(home: Option<String>, lock: Option<String>) -> Result<Paths, String> {
        let home = home
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("KJK_PERF_HOME").map(PathBuf::from))
            .ok_or("perf-job needs its home folder: give --home DIR or set KJK_PERF_HOME")?;
        let lock = lock
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("KJK_PERF_LOCK").map(PathBuf::from))
            .filter(|lock| !lock.as_os_str().is_empty());
        Ok(Paths {
            server: home.join("server"),
            home,
            lock,
        })
    }
    fn exe(&self) -> PathBuf {
        let name = if cfg!(windows) {
            "kjk-server.exe"
        } else {
            "kjk-server"
        };
        self.home.join("bin").join(name)
    }
    /// An area's file: `name` itself when it is a file, else
    /// `HOME/areas/<name>.json`.
    fn area(&self, name: &str) -> PathBuf {
        let file = PathBuf::from(name);
        if file.is_file() {
            return file;
        }
        self.home.join("areas").join(format!("{name}.json"))
    }
}

/// The value of `--key VALUE` in `args`, taken out of them. When the key
/// comes more than once, every one is taken out and the last value is kept,
/// as a run under the lock is given `--home` again in front of its own.
fn take_option(args: &mut Vec<String>, key: &str) -> Option<String> {
    let flag = format!("--{key}");
    let mut value = None;
    while let Some(at) = args.iter().position(|arg| *arg == flag) {
        value = args.get(at + 1).cloned();
        args.drain(at..(at + 2).min(args.len()));
    }
    value
}

/// The canonical path of the binary `--exe` or `exe=` names.
fn resolve_exe(exe: &str) -> Result<PathBuf, String> {
    let exe = exe.strip_prefix("exe=").unwrap_or(exe);
    std::fs::canonicalize(exe).map_err(|e| format!("--exe {exe}: {e}"))
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let home = take_option(&mut args, "home");
    let lock = take_option(&mut args, "lock");
    let paths = || Paths::new(home.clone(), lock.clone());
    let result = match args.first().map(String::as_str) {
        Some("show") => show_file(&args[1..]),
        Some("run") => paths().and_then(|paths| run(&paths, &args[1..])),
        Some("start") => paths().and_then(|paths| start_command(&paths, &args[1..])),
        Some("status") => paths().map(|paths| {
            for srv in server_folders(&paths) {
                let name = srv
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                match status(&srv) {
                    Some(status) => println!(
                        "{name}: {}",
                        serde_json::to_string_pretty(&status).unwrap_or_else(|_| String::new())
                    ),
                    None => println!("{name}: no server"),
                }
            }
        }),
        Some("stop") => paths().and_then(|paths| {
            let _client = client_lock(&paths)?;
            for srv in server_folders(&paths) {
                stop(&srv)?;
            }
            Ok(())
        }),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------------------
// Arguments.

struct Options {
    words: Vec<String>,
    pairs: Vec<(String, String)>,
    flags: Vec<String>,
}

/// Splits `--key value` pairs, `--flag`s and plain words.
fn options(args: &[String], flags: &[&str]) -> Options {
    let mut out = Options {
        words: Vec::new(),
        pairs: Vec::new(),
        flags: Vec::new(),
    };
    let mut at = 0;
    while at < args.len() {
        let arg = &args[at];
        if let Some(key) = arg.strip_prefix("--") {
            if flags.contains(&key) {
                out.flags.push(key.to_string());
            } else if let Some(value) = args.get(at + 1) {
                out.pairs.push((key.to_string(), value.clone()));
                at += 1;
            }
        } else {
            out.words.push(arg.clone());
        }
        at += 1;
    }
    out
}

impl Options {
    fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    fn all(&self, key: &str) -> Vec<&str> {
        self.pairs
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .collect()
    }
    fn number(&self, key: &str, default: u32) -> Result<u32, String> {
        self.get(key).map_or(Ok(default), |v| {
            v.parse().map_err(|_| format!("--{key} takes a number"))
        })
    }
    fn flag(&self, key: &str) -> bool {
        self.flags.iter().any(|f| f == key)
    }
}

fn parse_variant(text: &str) -> Result<Variant, String> {
    let mut words = text.split_whitespace();
    let name = words.next().ok_or("a variant needs a name")?;
    let mut variant = Variant {
        name: name.to_string(),
        timer: true,
        ..Variant::default()
    };
    for word in words {
        let (key, value) = word
            .split_once('=')
            .ok_or_else(|| format!("variant {name}: {word} is not KEY=VALUE"))?;
        match key {
            "shaders" => {
                let dir = PathBuf::from(value);
                let dir = std::fs::canonicalize(&dir)
                    .map_err(|e| format!("variant {name}: {value}: {e}"))?;
                variant.shaders = Some(dir);
            }
            "timer" => variant.timer = !matches!(value, "off" | "0" | "false"),
            "exe" => {
                let exe = std::fs::canonicalize(value)
                    .map_err(|e| format!("variant {name}: {value}: {e}"))?;
                variant.exe = Some(exe);
            }
            "preset" => {
                variant
                    .options
                    .insert("display.preset".into(), value.into());
            }
            key if key.starts_with("startup.") => {
                variant
                    .startup
                    .insert(key["startup.".len()..].into(), value.into());
            }
            key if key.starts_with("display.") => {
                variant.options.insert(key.into(), value.into());
            }
            key if LIVE_SETTINGS.contains(&key) => {
                variant.settings.insert(key.into(), value.into());
            }
            key if key.starts_with("KJK_") => {
                variant.startup.insert(key.into(), value.into());
            }
            _ => {
                return Err(format!(
                    "variant {name}: {key} is not shaders, timer, preset, display.* or KJK_*"
                ));
            }
        }
    }
    Ok(variant)
}

/// An area's file. A relative `settings` path in it is taken from the
/// file's folder.
fn load_area(paths: &Paths, name: &str) -> Result<Area, String> {
    let file = paths.area(name);
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut area: Area =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    if let (Some(settings), Some(dir)) = (&area.settings, file.parent())
        && settings.is_relative()
    {
        area.settings = Some(dir.join(settings));
    }
    Ok(area)
}

// ---------------------------------------------------------------------------
// The lock.

/// Runs this command again under the lock, when there is a lock command and
/// this process does not hold the lock yet. `None`: go on here.
fn under_lock(paths: &Paths, name: &str, shared: bool) -> Option<Result<(), String>> {
    if std::env::var(LOCK_HELD).as_deref() == Ok("1") {
        return None;
    }
    let lock = paths.lock.as_ref()?;
    let me = std::env::current_exe().ok()?;
    let mut command = Command::new(lock);
    if shared {
        // A pictures job only draws, so it asks for a shared turn.
        command.arg("--shared");
    }
    let status = command
        .arg(name)
        .arg(me)
        .arg("--home")
        .arg(&paths.home)
        .args(std::env::args().skip(1))
        .env(LOCK_HELD, "1")
        .status();
    Some(match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("the job ended with {status}")),
        Err(error) => Err(format!("the lock {}: {error}", lock.display())),
    })
}

// ---------------------------------------------------------------------------
// The server.

fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The server's status, when a server wrote one in the last 30 s.
fn status(srv: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(srv.join("status.json")).ok()?;
    let status: serde_json::Value = serde_json::from_str(&text).ok()?;
    let at = status.get("at")?.as_u64()?;
    (now().saturating_sub(at) <= 30).then_some(status)
}

fn state(srv: &Path) -> Option<String> {
    status(srv).and_then(|s| s.get("state")?.as_str().map(str::to_string))
}

/// What the running server was started with: its area and start-up settings.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Default, Clone, Debug)]
struct Started {
    area: String,
    /// `None`: the server's own binary (`bin/kjk-server`).
    #[serde(default)]
    exe: Option<PathBuf>,
    startup: BTreeMap<String, String>,
    /// The size and time of the binary the server copied at its start
    /// (`binary_stamp`). `None` in what a job wants.
    #[serde(default)]
    binary: Option<String>,
}

/// The binary a server started as `want` runs.
fn source_binary(paths: &Paths, want: &Started) -> PathBuf {
    want.exe.clone().unwrap_or_else(|| paths.exe())
}

/// The size and modification time of `path`, which change when the binary
/// is built again in place.
fn binary_stamp(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?;
    Some(format!("{} {}", meta.len(), modified.as_nanos()))
}

/// Whether a server started as `now` serves `want`: the same binary, not
/// built again since, the same start-up settings, and an area started with
/// the same settings and settings file. Another such area the server
/// travels to (`Job::area`).
fn same_start(paths: &Paths, now: &Started, want: &Started) -> bool {
    if now.exe != want.exe || now.startup != want.startup {
        return false;
    }
    let stamp = binary_stamp(&source_binary(paths, want));
    if stamp.is_none() || now.binary != stamp {
        return false;
    }
    if now.area == want.area {
        return true;
    }
    match (load_area(paths, &now.area), load_area(paths, &want.area)) {
        (Ok(a), Ok(b)) => a.env == b.env && a.settings == b.settings,
        _ => false,
    }
}

fn started(srv: &Path) -> Option<Started> {
    let text = std::fs::read_to_string(srv.join("started.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// A server that runs `want`, started (or started again) if need be.
fn ensure(
    paths: &Paths,
    srv: &Path,
    want: &Started,
    extra_env: &[(String, String)],
) -> Result<(), String> {
    let up = matches!(state(srv).as_deref(), Some("idle" | "busy" | "loading"));
    if up && started(srv).is_some_and(|now| same_start(paths, &now, want)) {
        return wait_ready(srv);
    }
    if up {
        println!(
            "restarting the server for {:?} {:?}",
            want.exe, want.startup
        );
        stop(srv)?;
    }
    launch(paths, srv, want, extra_env)?;
    wait_ready(srv)
}

fn launch(
    paths: &Paths,
    server: &Path,
    want: &Started,
    extra_env: &[(String, String)],
) -> Result<(), String> {
    let area = load_area(paths, &want.area)?;
    for sub in ["jobs", "results"] {
        std::fs::create_dir_all(server.join(sub)).map_err(|e| e.to_string())?;
    }
    if let Ok(entries) = std::fs::read_dir(server.join("jobs")) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let work = server.join("work");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    // The game's settings start from the area's file every time, so a
    // job's options never outlive the server.
    let home = server.join("home");
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(home.join("settings.json"));
    if let Some(settings) = &area.settings {
        std::fs::copy(settings, home.join("settings.json"))
            .map_err(|e| format!("{}: {e}", settings.display()))?;
    }
    let _ = std::fs::remove_file(server.join("status.json"));
    // One log per start, named by its time and binary, so a failed start
    // keeps its log. The newest 30 are kept.
    let logs = server.join("logs");
    std::fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    let binary = want
        .exe
        .as_ref()
        .and_then(|exe| exe.parent())
        .and_then(|dir| dir.file_name())
        .map_or_else(
            || "kjk-server".to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
    let log_path = logs.join(format!("{}-{binary}.log", now()));
    prune_logs(&logs, 30);
    let log = std::fs::File::create(&log_path).map_err(|e| e.to_string())?;
    let _ = std::fs::write(
        server.join("server.log.path"),
        log_path.display().to_string(),
    );
    // The server runs a copy of its binary, so a build that replaces the
    // binary never touches a running server.
    let source = source_binary(paths, want);
    let stamp = binary_stamp(&source);
    let run_dir = server.join("run");
    let _ = std::fs::remove_dir_all(&run_dir);
    std::fs::create_dir_all(&run_dir).map_err(|e| e.to_string())?;
    let exe = run_dir.join(source.file_name().ok_or("the binary has no file name")?);
    std::fs::copy(&source, &exe).map_err(|e| format!("{}: {e}", source.display()))?;
    // Steam's library, and on Windows the DXC shader compiler that D3D12
    // needs for kjk's shaders (`WGPU_DX12_COMPILER=dxc`), from beside the
    // binary or else from the perf home's bin folder.
    let dirs: Vec<PathBuf> = source
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .chain([paths.home.join("bin")])
        .collect();
    for library in [
        "libsteam_api.dylib",
        "libsteam_api.so",
        "steam_api64.dll",
        "dxcompiler.dll",
        "dxil.dll",
    ] {
        if let Some(dir) = dirs.iter().find(|dir| dir.join(library).is_file()) {
            std::fs::copy(dir.join(library), run_dir.join(library)).map_err(|e| e.to_string())?;
        }
    }
    let mut command = Command::new(&exe);
    command
        .args(["play", "--stage", &area.module, "--class", "jedi", "--no-splash", "--headless"])
        .args(["--size", "1920x1080", "--cmds", "wait world; wait 10000000s"])
        .current_dir(&work)
        .env_remove("KJK_PASS_TIMES")
        .env_remove(LOCK_HELD)
        .envs(&area.env)
        .env("KJK_UNCAPPED", "1")
        .env("KJK_MUTE", "1")
        .env("KJK_MOVIES", "0")
        .env("KJK_HOME", &home)
        .env("KJK_PERF_SERVE", server)
        // The server writes its own built-in shaders into this empty folder
        // as it loads them, so they always match the binary that runs.
        .env("KJK_SHADER_DIR", run_dir.join("shaders"))
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(|e| e.to_string())?)
        .stderr(log);
    for (key, value) in want
        .startup
        .iter()
        .chain(extra_env.iter().map(|(k, v)| (k, v)))
    {
        if value.is_empty() {
            command.env_remove(key);
        } else {
            command.env(key, value);
        }
    }
    detach(&mut command);
    let child = spawn(&mut command).map_err(|e| format!("{}: {e}", exe.display()))?;
    let pid = child.id();
    // The client keeps its child, to collect it when it ends: an ended
    // child that nobody collects still answers as a live process.
    if let Ok(mut children) = CHILDREN.lock() {
        children.push(child);
    }
    let started = Started {
        binary: stamp,
        ..want.clone()
    };
    let text = serde_json::to_string(&started).unwrap_or_else(|_| String::new());
    std::fs::write(server.join("started.json"), text).map_err(|e| e.to_string())?;
    std::fs::write(server.join("pid"), format!("{pid}\n{}", exe.display()))
        .map_err(|e| e.to_string())?;
    println!("server started (pid {pid}) on {}; loading", want.area);
    Ok(())
}

/// The servers this client started.
static CHILDREN: std::sync::Mutex<Vec<std::process::Child>> = std::sync::Mutex::new(Vec::new());

/// Collects the children of this client that ended. Gives whether `pid`
/// was one of them.
fn collect_ended(pid: u32) -> bool {
    let Ok(mut children) = CHILDREN.lock() else {
        return false;
    };
    let mut ended = false;
    children.retain_mut(|child| match child.try_wait() {
        Ok(Some(_)) | Err(_) => {
            ended |= child.id() == pid;
            false
        }
        Ok(None) => true,
    });
    ended
}

fn prune_logs(logs: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(logs) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    files.sort();
    let len = files.len();
    for old in files.into_iter().take(len.saturating_sub(keep)) {
        let _ = std::fs::remove_file(old);
    }
}

/// The process the client last started for `srv`, from its `pid` file:
/// its id and the binary it runs.
fn server_pid(srv: &Path) -> Option<(u32, PathBuf)> {
    let text = std::fs::read_to_string(srv.join("pid")).ok()?;
    let mut lines = text.lines();
    let pid = lines.next()?.trim().parse::<u32>().ok()?;
    let exe = PathBuf::from(lines.next()?.trim());
    Some((pid, exe))
}

/// Whether the process the client last started for `srv` still runs. A
/// process that ended but was not collected yet has ended. So has a
/// process that runs another binary: the system gave the server's id to
/// another program.
fn process_alive(srv: &Path) -> bool {
    let Some((pid, exe)) = server_pid(srv) else {
        return false;
    };
    if collect_ended(pid) {
        return false;
    }
    if cfg!(windows) {
        let Some(image) = exe
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
        else {
            return false;
        };
        Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .is_ok_and(|out| {
                let quoted = format!("\"{pid}\"");
                String::from_utf8_lossy(&out.stdout).lines().any(|line| {
                    let mut columns = line.split(',');
                    let name = columns
                        .next()
                        .map(|name| name.trim_matches('"').to_lowercase());
                    columns.next() == Some(quoted.as_str()) && name.as_deref() == Some(&image)
                })
            })
    } else {
        // `ps` gives the process's state, `Z` for one that ended, and its
        // command line, which starts with the binary's path.
        Command::new("ps")
            .args(["-o", "stat=", "-o", "args=", "-p", &pid.to_string()])
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|out| {
                let text = String::from_utf8_lossy(&out.stdout);
                let line = text.trim();
                let (state, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                !state.is_empty()
                    && !state.starts_with('Z')
                    && args.trim_start().starts_with(&*exe.to_string_lossy())
            })
    }
}

/// The log of the server's newest start.
fn server_log(srv: &Path) -> String {
    std::fs::read_to_string(srv.join("server.log.path"))
        .unwrap_or_else(|_| srv.join("logs").display().to_string())
}

#[cfg(unix)]
fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

/// Windows' SSH server ends every process of a session when the session
/// closes, unless the process breaks away from the session's job object.
#[cfg(windows)]
fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(DETACHED | BREAKAWAY);
}

#[cfg(windows)]
const DETACHED: u32 = 0x0000_0008 | 0x0000_0200;
#[cfg(windows)]
const BREAKAWAY: u32 = 0x0100_0000;

/// Starts `command`. On Windows, a job object that allows no breakaway
/// refuses the start, so it is tried again without.
fn spawn(command: &mut Command) -> std::io::Result<std::process::Child> {
    let first = command.spawn();
    #[cfg(windows)]
    if first.is_err() {
        use std::os::windows::process::CommandExt;
        command.creation_flags(DETACHED);
        println!(
            "the server could not break away from the SSH session's job; it may stop when the session ends"
        );
        return command.spawn();
    }
    first
}

fn wait_ready(srv: &Path) -> Result<(), String> {
    let started = Instant::now();
    loop {
        match state(srv).as_deref() {
            Some("idle") => return Ok(()),
            // A job whose client went away ends within 15 s; a server that
            // stays busy longer has a live client elsewhere.
            Some("busy") if started.elapsed() > Duration::from_secs(90) => {
                return Err("the server is busy with another job that has a live client; is a second client running without the lock?".into());
            }
            Some("busy") => {}
            Some(_) => {}
            // A server writes its first status only once its frames run, so
            // a slow start is told from a dead one by its process.
            None if !process_alive(srv) => {
                return Err(format!(
                    "the server ended while it started; see {}",
                    server_log(srv)
                ));
            }
            None if started.elapsed() > Duration::from_secs(600) => {
                return Err(format!(
                    "the server wrote no status in 600 s; see {}",
                    server_log(srv)
                ));
            }
            None => {}
        }
        if started.elapsed() > Duration::from_secs(900) {
            return Err("the server was not ready after 900 s".into());
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn stop(srv: &Path) -> Result<(), String> {
    if status(srv).is_some() {
        let _ = submit(
            srv,
            "zzzz-quit",
            &Job {
                quit: true,
                ..Job::default()
            },
        );
        let alive = srv.join("jobs").join("zzzz-quit.alive");
        for _ in 0..60 {
            std::thread::sleep(Duration::from_secs(1));
            if !matches!(state(srv).as_deref(), Some("idle" | "busy" | "loading")) {
                break;
            }
            // A busy or loading server takes the quit only later, and
            // only while its client is still there.
            let _ = touch(&alive);
        }
        let _ = std::fs::remove_file(&alive);
    } else if !process_alive(srv) {
        let _ = std::fs::remove_file(srv.join("pid"));
        println!("no server");
        return Ok(());
    }
    // The process ends a little after its last status, and on Windows its
    // binary cannot be replaced until it has.
    for _ in 0..30 {
        if !process_alive(srv) {
            let _ = std::fs::remove_file(srv.join("pid"));
            println!("server stopped");
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    // `process_alive` said the id still runs the server's binary.
    if let Some((pid, _)) = server_pid(srv) {
        let pid = pid.to_string();
        let _ = if cfg!(windows) {
            Command::new("taskkill").args(["/PID", &pid, "/F"]).status()
        } else {
            Command::new("kill").args(["-9", &pid]).status()
        };
        for _ in 0..10 {
            if !process_alive(srv) {
                let _ = std::fs::remove_file(srv.join("pid"));
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        println!("server killed");
    }
    Ok(())
}

/// Holds the client lock of the perf home (`HOME/client.lock`) until it is
/// dropped. Two clients would stop each other's servers or share their
/// folders, so a second client waits here for the first to finish. This
/// holds even when the machine's lock (`--lock`) gives both a shared turn.
fn client_lock(paths: &Paths) -> Result<std::fs::File, String> {
    std::fs::create_dir_all(&paths.home).map_err(|e| e.to_string())?;
    let path = paths.home.join("client.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            println!(
                "another perf-job client uses {}; waiting for it",
                paths.home.display()
            );
            file.lock()
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Err(std::fs::TryLockError::Error(error)) => {
            return Err(format!("{}: {error}", path.display()));
        }
    }
    Ok(file)
}

/// This process's parent, which becomes another (init) when the parent ends.
fn parent_id() -> Option<u32> {
    #[cfg(unix)]
    {
        Some(std::os::unix::process::parent_id())
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Writes `path` again, so its time is now.
fn touch(path: &Path) -> Result<(), String> {
    std::fs::write(path, now().to_string()).map_err(|e| format!("{}: {e}", path.display()))
}

fn submit(srv: &Path, name: &str, job: &Job) -> Result<PathBuf, String> {
    let jobs = srv.join("jobs");
    std::fs::create_dir_all(&jobs).map_err(|e| e.to_string())?;
    // The server takes and keeps a job only while its client touches this.
    touch(&jobs.join(format!("{name}.alive")))?;
    let temporary = jobs.join(format!("{name}.tmp"));
    std::fs::write(
        &temporary,
        serde_json::to_string(job).unwrap_or_else(|_| String::new()),
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(&temporary, jobs.join(format!("{name}.json"))).map_err(|e| e.to_string())?;
    Ok(srv.join("results").join(format!("{name}.json")))
}

/// Runs one job on the server and gives its result.
fn run_job(srv: &Path, name: &str, job: &Job) -> Result<JobResult, String> {
    let result = submit(srv, name, job)?;
    let alive = srv.join("jobs").join(format!("{name}.alive"));
    let started = Instant::now();
    let mut said = String::new();
    let parent = parent_id();
    while !result.is_file() {
        std::thread::sleep(Duration::from_secs(1));
        // A client whose caller was cancelled stops touching its heartbeat,
        // so the server drops the job.
        if parent_id() != parent {
            let _ = std::fs::remove_file(&alive);
            return Err("the job's caller ended, so the job was given up".into());
        }
        touch(&alive)?;
        let Some(status) = status(srv) else {
            return Err(format!(
                "the server died during the job; see {}",
                server_log(srv)
            ));
        };
        let detail = &status["detail"];
        let line = format!(
            "{} block {}/{}",
            status["state"].as_str().unwrap_or("?"),
            detail["block"],
            detail["blocks"]
        );
        if line != said && started.elapsed() > Duration::from_secs(2) {
            println!("  {:5} s {line}", started.elapsed().as_secs());
            said = line;
        }
    }
    let _ = std::fs::remove_file(&alive);
    let text = std::fs::read_to_string(&result).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&result);
    let parsed: JobResult = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if !parsed.ok {
        return Err(format!(
            "job refused: {}",
            parsed.error.unwrap_or_else(String::new)
        ));
    }
    Ok(parsed)
}

// ---------------------------------------------------------------------------
// Commands.

fn start_command(paths: &Paths, args: &[String]) -> Result<(), String> {
    if let Some(done) = under_lock(paths, "server-start", false) {
        return done;
    }
    let _client = client_lock(paths)?;
    let opts = options(args, &[]);
    let env: Vec<(String, String)> = opts
        .all("env")
        .iter()
        .filter_map(|kv| {
            kv.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect();
    let want = Started {
        area: opts
            .get("area")
            .ok_or("perf-job start takes --area")?
            .to_string(),
        exe: opts.get("exe").map(resolve_exe).transpose()?,
        startup: env.into_iter().collect(),
        binary: None,
    };
    ensure(paths, &paths.server, &want, &[])?;
    println!("server ready on {}", want.area);
    Ok(())
}

/// A pictures job's frames after a switch, once nothing compiles, and after
/// the camera moves: enough for the temporal anti-aliasing and the
/// exposure to settle (`Job::pictures`).
const PICTURE_SETTLE: u32 = 30;
const PICTURE_VIEW_SETTLE: u32 = 90;

fn run(paths: &Paths, args: &[String]) -> Result<(), String> {
    let opts = options(args, &["screenshots", "pictures"]);
    let pictures = opts.flag("pictures");
    let name = opts
        .words
        .first()
        .ok_or("perf-job run takes a name")?
        .clone();
    perf_job::check_name("the job", &name)?;
    let area_name = opts
        .get("area")
        .ok_or("perf-job run takes --area")?
        .to_string();
    let area = load_area(paths, &area_name)?;
    let all_views = area
        .views
        .iter()
        .map(|view| view.name.as_str())
        .collect::<Vec<_>>()
        .join(",");
    // Cameras given in the job: `--camera "NAME X Y Z PITCH YAW [FOV]"` (a
    // photo camera) or `--camera "NAME own"`, and every line of a camera
    // file (`--cams FILE`, lines `AREA NAME …`) for this area.
    let mut given: Vec<perf_job::View> = Vec::new();
    for file in opts.all("cams") {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        for line in (text.lines().map(str::trim)).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let words: Vec<&str> = line.split_whitespace().collect();
            if words
                .first()
                .is_some_and(|a| a.eq_ignore_ascii_case(&area.module))
            {
                given.push(
                    perf_job::View::from_words(&words[1..]).map_err(|e| format!("{file}: {e}"))?,
                );
            }
        }
    }
    for text in opts.all("camera") {
        let words: Vec<&str> = text.split_whitespace().collect();
        given.push(perf_job::View::from_words(&words)?);
    }
    let views: Vec<perf_job::View> = if !given.is_empty() {
        given
    } else {
        opts.get("views")
            .unwrap_or(&all_views)
            .split(',')
            .filter(|v| !v.is_empty())
            .map(|v| {
                area.views
                    .iter()
                    .find(|view| view.name == v)
                    .cloned()
                    .ok_or_else(|| {
                        let names: Vec<&str> =
                            area.views.iter().map(|view| view.name.as_str()).collect();
                        format!(
                            "{area_name} has no view {v}; its views are {}",
                            names.join(", ")
                        )
                    })
            })
            .collect::<Result<_, _>>()?
    };
    let mut variants: Vec<Variant> = opts
        .all("variant")
        .iter()
        .map(|text| parse_variant(text))
        .collect::<Result<_, _>>()?;
    if variants.is_empty() {
        variants.push(Variant {
            name: "base".into(),
            timer: true,
            ..Variant::default()
        });
    }
    let clock = match opts.get("clock").unwrap_or("step") {
        "step" => Clock::Step,
        "frozen" => Clock::Frozen,
        "run" => Clock::Run,
        other => return Err(format!("--clock {other}: step, frozen or run")),
    };
    let job = Job {
        name: String::new(),
        area: Some(area.module.clone()),
        views,
        variants,
        frames: if pictures {
            1
        } else {
            opts.number("frames", perf_job::default_frames())?
        },
        blocks: if pictures {
            1
        } else {
            opts.number("blocks", perf_job::default_blocks())?
        },
        settle: opts.number(
            "settle",
            if pictures {
                PICTURE_SETTLE
            } else {
                perf_job::default_settle()
            },
        )?,
        view_settle: opts.number(
            "view-settle",
            if pictures {
                PICTURE_VIEW_SETTLE
            } else {
                perf_job::default_view_settle()
            },
        )?,
        clock,
        screenshots: pictures || opts.flag("screenshots"),
        pictures,
        quit: false,
    };
    // Check the job here, so a mistake costs no turn of the lock.
    let mut checked = job.clone();
    for variant in &mut checked.variants {
        variant.startup.clear();
        variant.exe = None;
    }
    checked.check()?;
    if std::env::var(LOCK_HELD).as_deref() != Ok("1") {
        println!("estimate: {} s", estimate(&job));
    }
    if let Some(done) = under_lock(paths, &format!("server-{name}"), pictures) {
        return done;
    }
    let _client = client_lock(paths)?;
    // `--exe PATH`: the shared server runs this binary (built with the
    // server in it) and stays loaded for the next job that names it.
    let own_exe = opts.get("exe").map(resolve_exe).transpose()?;
    let stamp = now();
    let restarts = job
        .variants
        .iter()
        .any(|v| !v.startup.is_empty() || v.exe.is_some());
    let result = if restarts {
        run_with_restarts(paths, (&area_name, own_exe.as_deref()), &job, stamp, &name)?
    } else {
        let own = Started {
            area: area_name.clone(),
            exe: own_exe.clone(),
            startup: BTreeMap::new(),
            binary: None,
        };
        ensure(paths, &paths.server, &own, &[])?;
        run_job(&paths.server, &format!("{stamp}-{name}"), &job)?
    };
    let mut result = result;
    result.machine = machine();
    let out = PathBuf::from(opts.get("out").unwrap_or("."));
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    // Screenshots move next to the result.
    let mut shots_from: Vec<PathBuf> = Vec::new();
    for srv in server_folders(paths) {
        let Ok(entries) = std::fs::read_dir(srv.join("results")) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() && file_name.starts_with(&format!("{stamp}-{name}")) {
                shots_from.push(entry.path());
            }
        }
    }
    if !shots_from.is_empty() {
        let target = out.join(&name);
        let _ = std::fs::remove_dir_all(&target);
        std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        for dir in shots_from {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    move_file(&entry.path(), &target.join(entry.file_name()))?;
                }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    let summaries = summaries(&result);
    let file = out.join(format!("{name}.json"));
    let written = json!({ "result": result, "summary": summaries_json(&summaries) });
    std::fs::write(
        &file,
        serde_json::to_string_pretty(&written).unwrap_or_else(|_| String::new()),
    )
    .map_err(|e| e.to_string())?;
    if pictures {
        let shots = out.join(&name);
        for picture in &result.screenshots {
            println!("{}", shots.join(format!("{picture}.png")).display());
        }
        if !result.pipelines_failed.is_empty() {
            println!("PIPELINES FAILED: {:?}", result.pipelines_failed);
        }
    } else {
        print(&result, &summaries, opts.number("top", 12)? as usize);
    }
    println!("\nwritten {}", file.display());
    Ok(())
}

/// About how long a job takes at about 22 ms a frame:
/// every block's frames and settle frames, every view's settle frames, and
/// one server start for every binary or set of start-up settings.
fn estimate(job: &Job) -> u64 {
    let frame_s = 0.022;
    let views = job.views.len() as f64;
    let variants = job.variants.len() as f64;
    let blocks = f64::from(job.blocks);
    // A timed block runs its frames twice: as in the game, then one at a time.
    let block_frames = f64::from(job.frames * 2 + job.settle + 10);
    let mut seconds = views * variants * blocks * block_frames * frame_s
        + views * f64::from(job.view_settle) * frame_s;
    let mut servers: Vec<(&Option<PathBuf>, &BTreeMap<String, String>)> = Vec::new();
    for variant in job
        .variants
        .iter()
        .filter(|v| !v.startup.is_empty() || v.exe.is_some())
    {
        let key = (&variant.exe, &variant.startup);
        if !servers.contains(&key) {
            servers.push(key);
        }
    }
    // A loaded server takes about 25 s to start.
    seconds += (servers.len() as f64 + 1.0) * 25.0;
    seconds.round() as u64
}

/// The server folders: the shared one, and those a job made for other
/// binaries or start-up settings (`server-1`, `server-2`, …).
fn server_folders(paths: &Paths) -> Vec<PathBuf> {
    let mut folders = vec![paths.server.clone()];
    if let Ok(entries) = std::fs::read_dir(&paths.home) {
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_name.starts_with("server-") && entry.path().is_dir() {
                folders.push(entry.path());
            }
        }
    }
    folders
}

/// The memory a running server holds, in bytes.
fn server_memory(srv: &Path) -> Option<u64> {
    let pid = status(srv)?.get("pid")?.as_u64()?;
    if cfg!(windows) {
        let bytes: u64 = powershell(&format!("(Get-Process -Id {pid}).PrivateMemorySize64"))?
            .parse()
            .ok()?;
        return Some(bytes);
    }
    let out = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let kib: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(kib * 1024)
}

/// The trimmed output of one PowerShell command.
fn powershell(command: &str) -> Option<String> {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", command])
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The memory the system can still give, in bytes.
fn memory_available() -> Option<u64> {
    if cfg!(windows) {
        // Windows refuses an allocation when the commit limit is reached, so
        // a server is measured by the memory it committed (above), against
        // the commit that is left. Its working set can be far smaller.
        let kib: u64 = powershell("(Get-CimInstance Win32_OperatingSystem).FreeVirtualMemory")?
            .parse()
            .ok()?;
        return Some(kib * 1024);
    }
    if cfg!(target_os = "macos") {
        let out = Command::new("vm_stat").output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let page: u64 = text
            .split("page size of ")
            .nth(1)?
            .split_whitespace()
            .next()?
            .parse()
            .ok()?;
        let pages = |label: &str| -> u64 {
            text.lines()
                .find(|line| line.starts_with(label))
                .and_then(|line| line.rsplit(':').next())
                .and_then(|n| n.trim().trim_end_matches('.').parse().ok())
                .unwrap_or(0)
        };
        Some((pages("Pages free") + pages("Pages inactive") + pages("Pages speculative")) * page)
    } else {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kib: u64 = text
            .lines()
            .find(|line| line.starts_with("MemAvailable:"))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()?;
        Some(kib * 1024)
    }
}

/// A job whose variants need servers started with different binaries or
/// start-up settings. Each such server loads once, in a folder of its own
/// (`server-1`, `server-2`, …), and stays loaded for the whole job. Round by
/// round each variant runs as a job of one block on its server, in the
/// order A B, B A, …, while the other servers idle at two frames a second.
/// When memory does not allow another loaded server, one server is started
/// again for every block instead.
/// Moves a file, copying it when the two places are on different drives.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)
        .and_then(|_| std::fs::remove_file(from))
        .map_err(|e| format!("{} not moved to {}: {e}", from.display(), to.display()))
}

fn run_with_restarts(
    paths: &Paths,
    (area, own_exe): (&str, Option<&Path>),
    job: &Job,
    stamp: u64,
    name: &str,
) -> Result<JobResult, String> {
    // Every start-up key any variant sets; a variant without it runs with
    // the area's own value.
    let mut keys: Vec<String> = job
        .variants
        .iter()
        .flat_map(|v| v.startup.keys().cloned())
        .collect();
    keys.sort();
    keys.dedup();
    let area_file = load_area(paths, area)?;
    let wants: Vec<Started> = job
        .variants
        .iter()
        .map(|variant| Started {
            area: area.into(),
            exe: variant
                .exe
                .clone()
                .or_else(|| own_exe.map(Path::to_path_buf)),
            startup: keys
                .iter()
                .map(|key| {
                    let value = variant
                        .startup
                        .get(key)
                        .cloned()
                        .or_else(|| area_file.env.get(key).cloned())
                        .unwrap_or_else(String::new);
                    (key.clone(), value)
                })
                .collect(),
            binary: None,
        })
        .collect();
    let mut distinct: Vec<Started> = Vec::new();
    for want in &wants {
        if !distinct.contains(want) {
            distinct.push(want.clone());
        }
    }
    let folders: Vec<PathBuf> = (1..=distinct.len())
        .map(|n| paths.home.join(format!("server-{n}")))
        .collect();
    // The shared server would hold memory the job's servers need, and its
    // frames would run beside theirs.
    stop(&paths.server)?;
    // The job's servers end by themselves once idle for this long, even if
    // this client is killed before it stops them.
    let idle_exit = [("KJK_PERF_IDLE_EXIT".to_string(), "600".to_string())];
    let mut used = vec![false; folders.len()];
    // Load every server once, while memory allows.
    let mut kept = true;
    for (index, (want, folder)) in distinct.iter().zip(&folders).enumerate() {
        if index > 0 {
            let needed = server_memory(&folders[0]).map(|bytes| bytes + bytes / 5 + (4 << 30));
            let free = memory_available();
            let enough = matches!((needed, free), (Some(needed), Some(free)) if free > needed);
            if !enough {
                kept = false;
                let gb = |bytes: Option<u64>| {
                    bytes.map_or_else(
                        || "unknown".to_string(),
                        |b| format!("{:.1} GB", b as f64 / 1e9),
                    )
                };
                println!(
                    "memory does not allow another loaded server (it needs {}, and {} is free), so the server starts again for every block",
                    gb(needed),
                    gb(free)
                );
                for (folder, used) in folders.iter().zip(&mut used).skip(1) {
                    if std::mem::take(used) {
                        let _ = stop(folder);
                    }
                }
                break;
            }
        }
        println!(
            "loading server {} of {}: {:?} {:?}",
            index + 1,
            distinct.len(),
            want.exe,
            want.startup
        );
        used[index] = true;
        if let Err(error) = ensure(paths, folder, want, &idle_exit) {
            for (folder, _) in folders.iter().zip(&used).filter(|(_, used)| **used) {
                let _ = stop(folder);
            }
            return Err(error);
        }
    }
    let mut all = JobResult {
        ok: true,
        job: name.into(),
        clock: job.clock.name().into(),
        ..JobResult::default()
    };
    let started = Instant::now();
    let result = (|| -> Result<(), String> {
        for block in plan(1, job.variants.len(), job.blocks) {
            let variant = &job.variants[block.variant];
            let want = &wants[block.variant];
            let which = distinct.iter().position(|d| d == want).unwrap_or(0);
            let which = if kept { which } else { 0 };
            used[which] = true;
            ensure(paths, &folders[which], want, &idle_exit)?;
            let folder = &folders[which];
            let mut one = job.clone();
            one.blocks = 1;
            one.screenshots = job.screenshots && block.round == 0;
            let mut only = variant.clone();
            only.startup.clear();
            only.exe = None;
            one.variants = vec![only];
            println!("round {} variant {}", block.round + 1, variant.name);
            let part = run_job(
                folder,
                &format!("{stamp}-{name}-{}-{}", block.round, block.variant),
                &one,
            )?;
            for mut b in part.blocks {
                b.round = block.round;
                all.blocks.push(b);
            }
            all.pipelines_failed.extend(part.pipelines_failed);
            all.frames_over_pass_limit += part.frames_over_pass_limit;
            all.screenshots.extend(part.screenshots);
            all.timer = part.timer;
            all.adapter = part.adapter;
        }
        Ok(())
    })();
    // The job's own servers end with it, to give their memory back.
    for (folder, _) in folders.iter().zip(&used).filter(|(_, used)| **used) {
        let _ = stop(folder);
    }
    result?;
    all.seconds = started.elapsed().as_secs();
    Ok(all)
}

// ---------------------------------------------------------------------------
// Tables.

/// Each view's variants, in the order they first ran, with their summaries.
type Summaries = Vec<(String, Vec<(String, Summary)>)>;

fn summaries(result: &JobResult) -> Summaries {
    let mut views: Vec<String> = Vec::new();
    let mut variants: Vec<String> = Vec::new();
    for block in &result.blocks {
        if !views.contains(&block.view) {
            views.push(block.view.clone());
        }
        if !variants.contains(&block.variant) {
            variants.push(block.variant.clone());
        }
    }
    views
        .iter()
        .map(|view| {
            let of_view = variants
                .iter()
                .filter_map(|variant| {
                    let mut blocks: Vec<&BlockResult> = result
                        .blocks
                        .iter()
                        .filter(|b| &b.view == view && &b.variant == variant)
                        .collect();
                    blocks.sort_by_key(|b| b.round);
                    (!blocks.is_empty()).then(|| (variant.clone(), summarize(&blocks)))
                })
                .collect();
            (view.clone(), of_view)
        })
        .collect()
}

fn summaries_json(summaries: &Summaries) -> serde_json::Value {
    let mut views = serde_json::Map::new();
    for (view, variants) in summaries {
        let mut map = serde_json::Map::new();
        for (variant, summary) in variants {
            map.insert(
                variant.clone(),
                serde_json::to_value(summary).unwrap_or(serde_json::Value::Null),
            );
        }
        views.insert(view.clone(), serde_json::Value::Object(map));
    }
    serde_json::Value::Object(views)
}

fn ms(value: f64, width: usize, places: usize) -> String {
    if value.is_finite() {
        format!("{value:width$.places$}")
    } else {
        format!("{:>width$}", "-")
    }
}

fn print(result: &JobResult, summaries: &Summaries, top: usize) {
    let rounds = result.blocks.iter().map(|b| b.round + 1).max().unwrap_or(0);
    println!(
        "job {}: {rounds} rounds, clock {}, {} s",
        result.job, result.clock, result.seconds
    );
    println!(
        "machine: {}, adapter: {}",
        if result.machine.is_empty() {
            "?"
        } else {
            &result.machine
        },
        if result.adapter.is_empty() {
            "?"
        } else {
            &result.adapter
        }
    );
    if result.timer != "on" && !result.timer.is_empty() {
        println!(
            "THE PASS TIMER IS OFF: {}. Only frame, main and render times were measured.",
            result.timer
        );
    }
    for (name, failed) in &result.pipelines_failed {
        println!("VARIANT {name}: {failed} PIPELINES FAILED TO COMPILE; its numbers mean nothing");
    }
    if result.frames_over_pass_limit > 0 {
        println!(
            "{} frames had more passes than a frame can time (KJK_PERF_PASSES)",
            result.frames_over_pass_limit
        );
    }
    let mut untimed: BTreeMap<String, u32> = BTreeMap::new();
    for block in &result.blocks {
        for (why, n) in &block.untimed {
            *untimed.entry(why.clone()).or_default() += n;
        }
    }
    if !untimed.is_empty() {
        let frames: usize = result.blocks.iter().map(|block| block.wall.len()).sum();
        let list: Vec<String> = untimed
            .iter()
            .map(|(why, n)| format!("{n} with {why}"))
            .collect();
        println!(
            "Of {frames} frames, these were not timed: {}.",
            list.join(", ")
        );
    }
    for (view, variants) in summaries {
        println!("\n== {view}");
        println!(
            "  {:16} {:>9} {:>15} {:>9} {:>15} {:>9} {:>8} {:>8} {:>8} {:>8} {:>6}",
            "variant",
            "frame ms",
            "p25-p75",
            "GPU busy",
            "p25-p75",
            "GPU span",
            "main",
            "main cpu",
            "render",
            "rend cpu",
            "timed"
        );
        for (name, s) in variants {
            println!(
                "  {:16} {} {}-{} {} {}-{} {} {} {} {} {} {:6}",
                name,
                ms(s.frame_ms.median, 9, 2),
                ms(s.frame_ms.p25, 7, 2),
                ms(s.frame_ms.p75, 7, 2),
                ms(s.gpu_busy_ms.median, 9, 2),
                ms(s.gpu_busy_ms.p25, 7, 2),
                ms(s.gpu_busy_ms.p75, 7, 2),
                ms(s.gpu_span_ms.median, 9, 2),
                ms(s.main_ms.median, 8, 2),
                ms(s.main_cpu_ms.median, 8, 2),
                ms(s.render_ms.median, 8, 2),
                ms(s.render_cpu_ms.median, 8, 2),
                s.timed_frames
            );
        }
        let Some((base_name, base)) = variants.first() else {
            continue;
        };
        for (name, s) in &variants[1..] {
            for (label, a, b) in [
                ("frame", &base.frame_ms_blocks, &s.frame_ms_blocks),
                ("GPU busy", &base.gpu_busy_ms_blocks, &s.gpu_busy_ms_blocks),
                ("main", &base.main_ms_blocks, &s.main_ms_blocks),
            ] {
                if let Some((median, low, high)) = paired(a, b) {
                    println!(
                        "  {name} - {base_name} {label}: {median:+.3} ms (rounds {low:+.3} to {high:+.3})"
                    );
                }
            }
        }
        let timed: Vec<&(String, Summary)> = variants
            .iter()
            .filter(|(_, s)| !s.passes.is_empty())
            .collect();
        if timed.is_empty() {
            continue;
        }
        let mut labels: Vec<(String, f64)> = Vec::new();
        for (_, s) in &timed {
            for (label, mean) in &s.passes {
                match labels.iter_mut().find(|(l, _)| l == label) {
                    Some(entry) => entry.1 = entry.1.max(mean.exclusive),
                    None => labels.push((label.clone(), mean.exclusive)),
                }
            }
        }
        labels.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut head = format!("  {:36}", "pass (mean exclusive ms)");
        for (name, _) in &timed {
            head += &format!(" {:>10}", truncate(name, 10));
        }
        for (name, _) in &timed[1..] {
            head += &format!(" {:>10}", truncate(&format!("d {name}"), 10));
        }
        println!("{head}");
        let value = |s: &Summary, label: &str| s.passes.get(label).map_or(0.0, |p| p.exclusive);
        for (label, _) in labels.iter().take(top) {
            let mut row = format!("  {:36}", truncate(label, 36));
            for (_, s) in &timed {
                row += &format!(" {}", ms(value(s, label), 10, 3));
            }
            let first = value(&timed[0].1, label);
            for (_, s) in &timed[1..] {
                row += &format!(" {}", ms(value(s, label) - first, 10, 3));
            }
            println!("{row}");
        }
        if labels.len() > top {
            let rest = &labels[top..];
            let mut row = format!("  {:36}", format!("({} more passes)", rest.len()));
            for (_, s) in &timed {
                let sum: f64 = rest.iter().map(|(l, _)| value(s, l)).sum();
                row += &format!(" {}", ms(sum, 10, 3));
            }
            println!("{row}");
        }
    }
}

/// This machine's name: `KJK_PERF_MACHINE`, else its host name.
fn machine() -> String {
    if let Ok(name) = std::env::var("KJK_PERF_MACHINE") {
        return name;
    }
    Command::new("hostname")
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

fn truncate(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

fn show_file(args: &[String]) -> Result<(), String> {
    let opts = options(args, &[]);
    let file = opts
        .words
        .first()
        .ok_or("perf-job show takes a result file")?;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let result: JobResult = serde_json::from_value(value.get("result").cloned().unwrap_or(value))
        .map_err(|e| e.to_string())?;
    print(
        &result,
        &summaries(&result),
        opts.number("top", 40)? as usize,
    );
    Ok(())
}
