//! How `kjk mod mcp` passes Studio's tools through (plan section 11.4).
//!
//! A thread looks for Studio's pipe twice a second. When Studio opens or
//! closes, its tools join or leave the list, and the AI app hears that the
//! list changed. [`super::ALWAYS`] names the tools that stay in the list.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::client::{Connection, Lost};
use crate::access::Access;
use crate::making::Made;
use crate::projects::Project;
use crate::serve::{self, Out};
use crate::{Error, ErrorCode, Paths, Result, mcp};

/// How often the thread looks for the pipe.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// How often the AI hears that Studio still starts.
const SAYS_EVERY: Duration = Duration::from_secs(2);

/// How long Studio may take to start. It loads a whole level first.
const START: Duration = Duration::from_secs(180);

/// The pipe to Studio, while Studio is open.
#[derive(Default)]
struct Line {
    connection: Option<Connection>,
    /// The tools that this Studio listed.
    tools: Vec<Value>,
}

impl Line {
    /// Finds out whether Studio is open now, and opens its pipe when it is.
    fn look(&mut self, folder: &Path, client: &str) {
        if let Some(open) = &mut self.connection {
            if open.ask("ping", json!({}), &mut |_| {}).is_ok() {
                return;
            }
            self.close();
        }
        let Some(mut open) = Connection::open(folder, client) else {
            return;
        };
        let Ok(listed) = open.ask("tools/list", json!({}), &mut |_| {}) else {
            return;
        };
        let is_studios = |tool: &&Value| {
            (tool.get("name").and_then(Value::as_str))
                .is_some_and(|name| name.starts_with(super::PREFIX))
        };
        self.tools = (listed.get("tools").and_then(Value::as_array))
            .map(|tools| tools.iter().filter(is_studios).cloned().collect())
            .unwrap_or_else(Vec::new);
        self.connection = Some(open);
    }

    fn close(&mut self) {
        *self = Line::default();
    }
}

struct Shared {
    folder: PathBuf,
    out: Out,
    line: Mutex<Line>,
    /// Whether the AI app has read the list of the tools. Before that, no
    /// message about a changed list is of any use to it.
    listed: AtomicBool,
    /// Whether Studio was open in the last list or message.
    was_open: AtomicBool,
    stopped: Mutex<bool>,
    stop: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// Tells the AI app that the list changed, when it did.
    fn tell(&self, line: &Line) {
        let open = line.connection.is_some();
        let changed = self.was_open.swap(open, Ordering::Relaxed) != open;
        if changed && self.listed.load(Ordering::Relaxed) {
            let message = json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" });
            let _ = serve::send(&self.out, &message);
        }
    }

    fn watch(&self) {
        let mut stopped = lock(&self.stopped);
        while !*stopped {
            stopped = (self.stop.wait_timeout(stopped, LOOK_EVERY))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            // A call that runs now finds out by itself when Studio closes.
            if let Ok(mut line) = self.line.try_lock() {
                line.look(&self.folder, mcp::UNNAMED);
                self.tell(&line);
            }
        }
    }
}

/// What a tool of Studio answered.
pub(crate) enum Called {
    /// The whole result, as Studio wrote it.
    Studio(Value),
    /// An answer of `kjk mod mcp` while Studio is closed.
    Closed(Made),
}

/// The way from one AI app to Studio.
pub(crate) struct Relay {
    shared: Arc<Shared>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        *lock(&self.shared.stopped) = true;
        self.shared.stop.notify_all();
    }
}

impl Relay {
    /// Starts to look for the Studio of the kjk folder `paths`. Messages for
    /// the AI app go to `out`.
    pub(crate) fn start(paths: &Paths, out: Out) -> Relay {
        let shared = Arc::new(Shared {
            folder: super::link_folder_of(paths),
            out,
            line: Mutex::default(),
            listed: AtomicBool::new(false),
            was_open: AtomicBool::new(false),
            stopped: Mutex::new(false),
            stop: Condvar::new(),
        });
        let watched = shared.clone();
        // Without the thread, each call still looks for Studio itself.
        let _ = std::thread::Builder::new()
            .name("studio pipe".into())
            .spawn(move || watched.watch());
        Relay { shared }
    }

    /// Studio's tools for `tools/list`. `tells` says whether the AI app takes
    /// messages about a changed list.
    pub(crate) fn tools(&self, tells: bool) -> Vec<Value> {
        let mut line = lock(&self.shared.line);
        line.look(&self.shared.folder, mcp::UNNAMED);
        let open = line.connection.is_some();
        self.shared.was_open.store(open, Ordering::Relaxed);
        self.shared.listed.store(tells, Ordering::Relaxed);
        if open {
            line.tools.clone()
        } else {
            super::always()
        }
    }

    /// Passes the use of the tool `name` by the AI `client` to Studio, and its
    /// answer back.
    pub(crate) fn call(
        &self,
        paths: &Paths,
        client: &str,
        (name, args): (&str, &Map<String, Value>),
        says: &mut dyn FnMut(String),
    ) -> Result<Called> {
        let mut line = lock(&self.shared.line);
        line.look(&self.shared.folder, client);
        self.shared.tell(&line);
        if line.connection.is_none() {
            let answer = match name {
                "studio_status" => json!({ "open": false }),
                "studio_open" => self.start_studio(paths, client, args, &mut line, says)?,
                _ => {
                    return Err(closed("kjk Studio is closed.").hint(
                        "ask the player to open kjk Studio, or call the tool studio_open when the player asks for it",
                    ));
                }
            };
            return Ok(Called::Closed(Made {
                answer,
                pictures: Vec::new(),
            }));
        }
        let answer = pass(&mut line, client, (name, args), says);
        self.shared.tell(&line);
        answer.map(Called::Studio)
    }

    /// Starts Studio with the mod that `args` names, and answers what Studio
    /// then shows.
    fn start_studio(
        &self,
        paths: &Paths,
        client: &str,
        args: &Map<String, Value>,
        line: &mut Line,
        says: &mut dyn FnMut(String),
    ) -> Result<Value> {
        Access::read(paths)?.allows_ai_changes()?;
        let name = (args.get("mod").and_then(Value::as_str))
            .ok_or_else(|| Error::bad("The tool studio_open needs the argument mod."))?;
        let folder = find_mod(paths, name)?.folder;
        let mut studio = start(&program(paths)?, &folder)?;
        let began = Instant::now();
        let mut said = began;
        while began.elapsed() < START {
            line.look(&self.shared.folder, client);
            if line.connection.is_some() {
                self.shared.tell(line);
                let status = pass(line, client, ("studio_status", &Map::new()), says)?;
                // The player closes Studio, and nobody else waits for it.
                std::thread::spawn(move || studio.wait());
                return Ok(status
                    .get("structuredContent")
                    .cloned()
                    .unwrap_or(json!({})));
            }
            if let Ok(Some(ended)) = studio.try_wait()
                && !ended.success()
            {
                return Err(closed("kjk Studio stopped while it opened the mod.")
                    .hint("ask the player to open the mod in kjk Studio, which shows the reason"));
            }
            if said.elapsed() >= SAYS_EVERY {
                said = Instant::now();
                let seconds = began.elapsed().as_secs();
                says(format!("kjk Studio starts ({seconds} seconds so far)"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(closed("kjk Studio did not start in time."))
    }
}

/// Passes one use of a tool through the open pipe.
fn pass(
    line: &mut Line,
    client: &str,
    (name, args): (&str, &Map<String, Value>),
    says: &mut dyn FnMut(String),
) -> Result<Value> {
    let Some(open) = &mut line.connection else {
        return Err(closed("kjk Studio is closed."));
    };
    let params = json!({
        "name": name,
        "arguments": args,
        "_meta": { "progressToken": 1, mcp::META_CLIENT: { "name": client, "version": "" } },
    });
    let answer = open.ask("tools/call", params, &mut |message| {
        says(message.to_string())
    });
    match answer {
        Ok(result) => Ok(result),
        Err(Lost::Refused(why)) => Err(Error::bad(why)),
        Err(Lost::Closed) => {
            line.close();
            Err(closed(
                "kjk Studio closed before it answered. Changes that were not saved can be lost.",
            )
            .hint("call the tool studio_status to see whether kjk Studio is open again"))
        }
    }
}

fn closed(message: &str) -> Error {
    Error::new(ErrorCode::StudioClosed, message)
}

/// The mod in My mods that an AI names in `studio_open`.
pub fn find_mod(paths: &Paths, name: &str) -> Result<Project> {
    Project::find(paths, name)?.ok_or_else(|| {
        Error::new(ErrorCode::ModNotFound, "No mod in My mods has that name.")
            .hint("call the tool my_mods to see the names")
    })
}

/// The program of kjk Studio: the one that [`super::PROGRAM_VAR`] names, the
/// one beside this program, or the one that the launcher installed and named
/// in `<kjk>/launcher.json`.
fn program(paths: &Paths) -> Result<PathBuf> {
    let name = format!("kjk-studio{}", std::env::consts::EXE_SUFFIX);
    let in_app = Path::new("kjk Studio.app/Contents/MacOS").join(&name);
    let mut found: Vec<PathBuf> = Vec::new();
    found.extend(std::env::var_os(super::PROGRAM_VAR).map(PathBuf::from));
    if let Ok(me) = std::env::current_exe() {
        found.push(me.with_file_name(&name));
        // `kjk` is in `kjk.app/Contents/MacOS` on macOS.
        for folder in me.ancestors().skip(1).take(4) {
            found.push(folder.join(&in_app));
        }
    }
    let launcher = std::fs::read_to_string(paths.root.join("launcher.json")).ok();
    let launcher = launcher.and_then(|text| serde_json::from_str::<Value>(&text).ok());
    found.extend(launcher.and_then(|file| file.get("studio")?.as_str().map(PathBuf::from)));
    (found.into_iter().find(|program| program.is_file())).ok_or_else(|| {
        closed("kjk Studio is closed, and kjk cannot find its program.")
            .hint("ask the player to install and open kjk Studio with the launcher")
    })
}

/// Starts Studio on its own, so that it stays open when the AI app ends.
fn start(program: &Path, folder: &Path) -> Result<std::process::Child> {
    let mut studio = Command::new(program);
    (studio.arg(folder))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        studio.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        studio.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    studio
        .spawn()
        .map_err(|why| Error::io(program.display(), why))
}
