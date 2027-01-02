//! Tests for milestone M6 of the mod manager: an AI works in a real kjk
//! Studio, which runs without a window on the proving ground of kjk. The AI
//! uses `kjk mod mcp`, and a second one the pipe or the file inbox.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use mod_manager::studio::client::{Connection, Lost, hand_over};
use mod_manager::studio::{self, PREFIX};
use serde_json::{Value, json};

use crate::mod_manager_m1::{Kjk, kjk};
use crate::mod_manager_m2::set_access;
#[cfg(unix)]
use crate::mod_manager_m6_pipe::shell_program;
use crate::mod_manager_m6_pipe::{App, CLAUDE, link_of, soon, within};
use crate::studio_editor::studio_bin;

/// A kjk Studio without a window.
pub(crate) struct Studio {
    child: Child,
    pub(crate) link: PathBuf,
    pub(crate) projects: PathBuf,
}

impl Studio {
    /// Starts Studio on the kjk folder with `args`. AI access is on.
    pub(crate) fn start(kjk: &Kjk, args: &[&str]) -> Studio {
        Studio::start_as(&studio_bin(), kjk, args, &[])
    }

    pub(crate) fn start_as(
        program: &Path,
        kjk: &Kjk,
        args: &[&str],
        env: &[(&str, &Path)],
    ) -> Studio {
        let paths = kjk.paths();
        let root = &paths.root;
        let log = (std::fs::OpenOptions::new().create(true).append(true))
            .open(root.join("studio.log"))
            .expect("makes a log");
        let child = Command::new(program)
            .current_dir(root)
            .args(args)
            .args(["--headless", "--size", "640x360"])
            .env("KJK_HOME", root)
            .env("KJK_SETTINGS", root.join("settings.json"))
            .env("KJK_SAVES", root.join("saves"))
            .env("KJK_STUDIO_PROJECTS", &paths.projects)
            .env(studio::VAR, "1")
            .env_remove("KJK_LAUNCHER")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .expect("starts Studio");
        Studio {
            child,
            link: link_of(kjk),
            projects: paths.projects.clone(),
        }
    }

    /// Opens the pipe as `client`. Studio loads its level first, so this can
    /// take a while.
    pub(crate) fn connect(&mut self, client: &str) -> Connection {
        let end = Instant::now() + Duration::from_secs(120);
        loop {
            if let Some(connection) = Connection::open(&self.link, client) {
                return connection;
            }
            let ended = self.child.try_wait().expect("asks for Studio");
            assert!(ended.is_none(), "Studio ended: {ended:?}");
            assert!(Instant::now() < end, "Studio opened no pipe");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub(crate) fn live(&self) -> Value {
        soon("live.json", || {
            let text = std::fs::read_to_string(self.link.join("live.json")).ok()?;
            serde_json::from_str(&text).ok()
        })
    }

    /// Puts the file `name` into the inbox.
    pub(crate) fn inbox(&self, name: &str, bytes: &[u8]) {
        let fresh = self.link.join("inbox.tmp");
        std::fs::write(&fresh, bytes).expect("writes");
        std::fs::rename(fresh, self.link.join(name)).expect("renames");
    }

    /// Whether Studio ended by itself.
    fn ended(&mut self) -> bool {
        let ended = self.child.try_wait().expect("asks for Studio");
        assert!(ended.is_none_or(|ended| ended.success()), "{ended:?}");
        ended.is_some()
    }

    /// Waits until Studio ends by itself.
    pub(crate) fn ends(&mut self) {
        within(120, "end of Studio", || self.ended().then_some(()));
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Studio beside a stand-in for `kjk`. The stand-in writes down how it was
/// started, who started it and where a game would put a save. It answers
/// `mod check` and `mod issues` with the files `check.json` and `issues.json`
/// beside it.
#[cfg(unix)]
pub(crate) struct Program {
    studio: PathBuf,
    pub(crate) kjk: PathBuf,
}

#[cfg(unix)]
impl Program {
    pub(crate) fn new(kjk: &Kjk) -> Program {
        let folder = kjk.temp.0.join("program");
        std::fs::create_dir_all(&folder).expect("makes a folder");
        let studio = folder.join("kjk-studio");
        let real = studio_bin();
        for name in ["kjk-studio", "libsteam_api.dylib", "libsteam_api.so"] {
            let file = real.with_file_name(name);
            if file.is_file() {
                std::fs::hard_link(&file, folder.join(name))
                    .or_else(|_| std::fs::copy(&file, folder.join(name)).map(drop))
                    .expect("puts Studio beside the stand-in");
            }
        }
        let program = folder.join("kjk");
        let script = format!(
            "#!/bin/sh\ncd '{}'\n[ \"$1\" = mod ] || echo \"$KJK_SAVES\" > saves\necho \"$*\" >> runs\n[ \"$1\" = mod ] && echo \"$KJK_ACTOR$CLAUDECODE\" >> callers && cat \"$2.json\"\n",
            folder.display()
        );
        shell_program(&program, &script);
        Program {
            studio,
            kjk: program,
        }
    }

    pub(crate) fn start(&self, kjk: &Kjk, args: &[&str], env: &[(&str, &Path)]) -> Studio {
        Studio::start_as(&self.studio, kjk, args, env)
    }

    /// The answer of `kjk mod <name>` from now on.
    pub(crate) fn answers(&self, name: &str, answer: &str) {
        let file = self.kjk.with_file_name(format!("{name}.json"));
        std::fs::write(file, answer).expect("writes an answer");
    }

    /// The lines of the file `name` that the stand-in wrote.
    fn wrote(&self, name: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.kjk.with_file_name(name));
        let text = text.unwrap_or_else(|_| String::new());
        text.lines().map(String::from).collect()
    }

    /// The starts of the stand-in with the word `with`, the oldest first.
    pub(crate) fn runs(&self, with: &str) -> Vec<String> {
        let mut runs = self.wrote("runs");
        runs.retain(|line| line.split(' ').any(|word| word == with));
        runs
    }

    /// Who started the stand-in with `mod`, each name once: the value of
    /// `KJK_ACTOR`, and the variable of an AI tool behind it.
    pub(crate) fn callers(&self) -> Vec<String> {
        let mut callers = self.wrote("callers");
        callers.sort();
        callers.dedup();
        callers
    }
}

pub(crate) fn call(connection: &mut Connection, tool: &str, args: Value) -> Value {
    let call = json!({ "name": tool, "arguments": args });
    let answer = connection.ask("tools/call", call, &mut |_| {});
    answer.expect("an answer")["structuredContent"].clone()
}

/// The answers in `live`, the oldest first. An answer has texts of the mod and
/// of other programs, so all of them are in `untrusted_metadata`.
pub(crate) fn answers(live: &Value) -> Vec<Value> {
    let all = live["answers"].as_array().expect("the answers");
    (all.iter())
        .map(|answer| {
            let fields = answer.as_object().expect("an answer").keys();
            assert!(
                fields.eq(["n", "ok", "untrusted_metadata"]),
                "a text outside of untrusted_metadata: {answer}"
            );
            answer["untrusted_metadata"].clone()
        })
        .collect()
}

/// The names of the collision boxes in the answer about the level's objects.
pub(crate) fn names(objects: &Value) -> Vec<&str> {
    let answer = &objects["untrusted_metadata"]["answer"];
    let all = answer.as_array().unwrap_or_else(|| panic!("{objects}"));
    all.iter()
        .filter(|found| {
            found["target"]
                .as_str()
                .is_some_and(|it| it.starts_with("Box("))
        })
        .filter_map(|found| found["name"].as_str())
        .collect()
}

/// A quest that somebody makes in Studio is in the mod after the save, with its
/// entries. An undo takes a new quest back in one step. The save after the last
/// quest was deleted takes the file away.
#[test]
fn a_new_quest_is_in_the_saved_mod() {
    let kjk = kjk("m6-quest");
    let mut studio = Studio::start(&kjk, &["k1", "course", "--project", "demo"]);
    let mut claude = studio.connect(CLAUDE);
    let file = (studio.projects.join("demo")).join(studio_core::project::QUESTS_REC_REL);
    let mut run = |lines: &[&str]| {
        let done = call(&mut claude, "studio_run", json!({ "lines": lines }));
        assert_eq!(done["ok"], true, "{done}");
        std::fs::read_to_string(&file).ok()
    };
    let saved = run(&[
        "quest new lost_crate The Lost Crate",
        "quest entry lost_crate 10 Find the crate.",
        "save",
    ]);
    let text = saved.clone().expect("the file with the quests");
    for part in ["lost_crate", "The Lost Crate", "Find the crate."] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!(
        run(&["quest new second Another Quest", "undo", "save"]),
        saved
    );
    assert_eq!(run(&["quest drop lost_crate", "save"]), None);
}

/// The milestone: an AI adds something to a level, sees it in a picture, and
/// Studio names the AI. A second AI, the file inbox and the player's rules
/// work in the same Studio.
#[test]
fn an_ai_works_in_studio() {
    let kjk = kjk("m6-agent");
    let mut studio = Studio::start(&kjk, &["k1", "course", "--project", "demo"]);
    let mut codex = studio.connect("Codex");
    let mut claude = App::start(&kjk, "2025-11-25");
    let tools = claude.studios_tools();
    assert!(tools.len() > studio::ALWAYS.len(), "{tools:?}");
    assert!(tools.iter().all(|tool| tool.starts_with(PREFIX)));

    let mut ask = |tool: &str, args: Value| {
        let answer = claude.call(tool, args);
        answer["structuredContent"].clone()
    };
    let status = ask("studio_status", json!({}));
    assert_eq!(status["open"], true, "{status}");
    assert_eq!(status["ai_access"], true);
    assert_eq!(status["project"]["level"], "course");
    assert_eq!(status["project"]["unsaved"], false);
    assert_eq!(status["untrusted_metadata"]["project"], "demo");
    assert_eq!(status["last_change_by"], Value::Null);
    // Every tool of Studio refuses an argument that it does not have.
    for tool in ["studio_status", "studio_undo"] {
        let refused = call(&mut codex, tool, json!({ "mod": "demo" }));
        assert_eq!(refused["error_code"], "BAD_REQUEST", "{tool}: {refused}");
    }

    // Two lines of one call are one undo step.
    let lines = json!({ "lines": ["add box 1 2 0.5 2 2 1", "add box 5 2 0.5 1 1 1"] });
    let added = ask("studio_run", lines);
    assert_eq!(added["ok"], true, "{added}");
    assert_eq!(added["unsaved"], true, "{added}");
    let objects = json!({ "what": "objects" });
    let shown = ask("studio_query", objects.clone());
    assert_eq!(names(&shown), ["demo.box-1", "demo.box-2"], "{shown}");
    let status = ask("studio_status", json!({}));
    assert_eq!(status["last_change_by"], CLAUDE);
    let moved = call(
        &mut codex,
        "studio_move",
        json!({ "target": "box 0", "dx": 0, "dy": 0, "dz": 1 }),
    );
    assert_eq!(moved["ok"], true, "{moved}");
    assert_eq!(ask("studio_status", json!({}))["last_change_by"], "Codex");
    let undone = ask("studio_undo", json!({}));
    assert_eq!(undone["made_by"], "Codex", "{undone}");
    let undone = ask("studio_undo", json!({}));
    assert_eq!(undone["made_by"], CLAUDE, "{undone}");
    assert_eq!(
        names(&ask("studio_query", objects.clone())),
        Vec::<&str>::new()
    );
    let again = ask("studio_run", json!({ "lines": ["redo", "sing"] }));
    assert_eq!(again["ok"], false, "{again}");
    assert_eq!(names(&ask("studio_query", objects.clone())).len(), 2);

    // The picture is one that an AI can take.
    let shot = claude.call("studio_shot", json!({}));
    let picture = (shot["content"].as_array().expect("content").iter())
        .find(|part| part["type"] == "image")
        .unwrap_or_else(|| panic!("no picture: {shot}"));
    assert_eq!(picture["mimeType"], "image/jpeg");
    assert!(picture["data"].as_str().expect("the picture").len() > 1000);

    // The modes of the mod manager. Studio reads a new one within a second.
    let mut ask = |tool: &str, args: Value| {
        let answer = claude.call(tool, args);
        answer["structuredContent"].clone()
    };
    let mut until = |tool: &str, args: &Value, field: &str, value: Value| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let answer = ask(tool, args.clone());
            if answer[field] == value {
                return answer;
            }
            assert!(Instant::now() < end, "{tool} {args}: {answer}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let nudge = json!({ "target": "box 0", "dx": 1, "dy": 0, "dz": 0 });
    let saved = studio.projects.join("demo/areas/course.toml");
    for (mode, tool, args, code) in [
        ("ask", "studio_save", json!({}), "PERSON_ONLY"),
        (
            "ask",
            "studio_run",
            json!({ "lines": ["save"] }),
            "PERSON_ONLY",
        ),
        ("off", "studio_move", nudge.clone(), "ACCESS_DISABLED"),
        (
            "off",
            "studio_camera",
            json!({ "target": "box 0" }),
            "ACCESS_DISABLED",
        ),
        ("off", "studio_shot", json!({}), "ACCESS_DISABLED"),
        ("pause", "studio_undo", json!({}), "AI_PAUSED"),
        ("pause", "studio_shot", json!({}), "AI_PAUSED"),
    ] {
        if mode == "pause" {
            // The mode Off comes before the pause.
            set_access(&kjk, "allow");
        }
        set_access(&kjk, mode);
        until(tool, &args, "error_code", json!(code));
        assert!(!saved.is_file(), "{mode} {tool}");
        let read = until("studio_query", &objects, "ok", json!(true));
        assert_eq!(names(&read).len(), 2, "{mode}: {read}");
    }
    set_access(&kjk, "resume");
    set_access(&kjk, "ask");
    until("studio_move", &nudge, "ok", json!(true));
    set_access(&kjk, "allow");
    until("studio_save", &json!({}), "ok", json!(true));
    assert!(saved.is_file());

    // The inbox does the same. Two files at once run in the order of their
    // names, and each answer repeats the id of its file.
    for (name, text) in [
        ("inbox-2.txt", "id second\nselect box 0\nsing\n"),
        ("inbox-1.txt", "id first one\nbegin\nnudge 0 0 1\nend\n"),
        ("inbox.txt", "turn 90\n"),
    ] {
        studio.inbox(name, text.as_bytes());
    }
    let live = soon("the answers of the inbox", || {
        let live = studio.live();
        let mut answers = answers(&live).into_iter();
        let turned = answers.any(|answer| answer["command"] == "turn 90");
        turned.then_some(live)
    });
    assert_eq!(live["ai_access"], true);
    assert_eq!(live["last_change_by"], "AI (inbox)", "{live}");
    let of = |id: Value| -> Vec<(String, bool)> {
        let answers = answers(&live).into_iter();
        let mine = answers.filter(|answer| answer["id"] == id && answer["who"] == "AI (inbox)");
        let text = |answer: &Value, field: &str| answer[field].as_str().unwrap_or("").to_string();
        mine.map(|answer| {
            let ran = text(&answer, "answer").starts_with("ok");
            (text(&answer, "command"), ran)
        })
        .collect()
    };
    let ran = |lines: &[(&str, bool)]| -> Vec<(String, bool)> {
        lines
            .iter()
            .map(|(line, ran)| (line.to_string(), *ran))
            .collect()
    };
    assert_eq!(
        of(json!("first one")),
        ran(&[("begin", true), ("nudge 0 0 1", true), ("end", true)])
    );
    assert_eq!(
        of(json!("second")),
        ran(&[("select box 0", true), ("sing", false)])
    );
    assert_eq!(of(Value::Null), ran(&[("turn 90", true)]));

    // A folder that a second start hands over waits for the player, because
    // the project has unsaved changes.
    let other = studio.projects.join("other");
    copy(&studio.projects.join("demo"), &other);
    let says = hand_over(&studio.link, Some(&other)).expect("an answer");
    assert!(says.contains("has unsaved changes"), "{says}");
    let status = until("studio_status", &json!({}), "asks_player", json!(true));
    assert_eq!(status["project"]["unsaved"], true, "{status}");
    assert_eq!(status["untrusted_metadata"]["project"], "demo", "{status}");

    // The player turns AI access off. This is the command of the menu.
    let off = json!({ "lines": ["ui link off"] });
    until("studio_run", &off, "ok", json!(true));
    let refused = until("studio_query", &objects, "ok", json!(false));
    assert_eq!(refused["error_code"], "STUDIO_AI_OFF", "{refused}");
    until("studio_status", &json!({}), "ai_access", json!(false));
    assert_eq!(studio.live()["ai_access"], false);
}

/// Studio closes for an AI, and a call that still takes pictures ends at once.
#[test]
fn a_call_ends_when_studio_closes() {
    const PICTURES: usize = 400;
    let kjk = kjk("m6-agent-close");
    let mut studio = Studio::start(&kjk, &["k1", "course", "--project", "demo"]);
    let mut waits = studio.connect(CLAUDE);
    let mut closes = studio.connect("Codex");
    let waiting = std::thread::spawn(move || {
        let lines = vec!["shot view a.png"; PICTURES];
        let shots = json!({ "name": "studio_run", "arguments": { "lines": lines } });
        let answer = waits.ask("tools/call", shots, &mut |_| {});
        (answer, Instant::now())
    });
    // The first picture is there, so the call runs. It has hundreds to go.
    soon("the first picture", || {
        studio.link.join("a.png").is_file().then_some(())
    });
    let quit = json!({ "name": "studio_run", "arguments": { "lines": ["ui quit"] } });
    let _ = closes.ask("tools/call", quit, &mut |_| {});
    let asked = Instant::now();
    studio.ends();
    let (answer, at) = waiting.join().expect("the AI ends well");
    match answer {
        Err(Lost::Closed) => {}
        Ok(answer) => {
            // Studio said that it closes.
            let answer = &answer["structuredContent"];
            assert_eq!(answer["ok"], false, "{answer}");
        }
        Err(other) => panic!("{other:?}"),
    }
    assert!(at.saturating_duration_since(asked) < Duration::from_secs(5));
    assert!(Connection::open(&studio.link, CLAUDE).is_none());
}

/// A Studio with the project `first`. The project `second` is a copy of it.
pub(crate) fn with_two_projects(kjk: &Kjk) -> (Studio, Connection) {
    let mut studio = Studio::start(kjk, &["k1", "course", "--project", "first"]);
    let mut claude = studio.connect(CLAUDE);
    let saved = call(
        &mut claude,
        "studio_run",
        json!({ "lines": ["add box 1 2 0.5 2 2 1", "save"] }),
    );
    assert_eq!(saved["ok"], true, "{saved}");
    copy(
        &studio.projects.join("first"),
        &studio.projects.join("second"),
    );
    (studio, claude)
}

/// Waits until Studio shows the project `name`, and answers its status.
pub(crate) fn shows(claude: &mut Connection, name: &str) -> Value {
    soon(name, || {
        let status = call(claude, "studio_status", json!({}));
        let folder = status["untrusted_metadata"]["folder"].as_str()?;
        folder.ends_with(name).then(|| status.clone())
    })
}

/// Two starts at the same time are one Studio. The second one finds the first
/// one while that one still loads its project, hands its folder over and ends.
/// A later start without a folder ends too.
#[test]
fn two_starts_at_the_same_time_are_one_studio() {
    let kjk = kjk("m6-agent-twice");
    drop(with_two_projects(&kjk));
    let names = ["first", "second"];
    let start = |name: &str| {
        let folder = kjk.paths().projects.join(name).display().to_string();
        Studio::start(&kjk, &[&folder])
    };
    let mut both = names.map(start);
    let ended = within(120, "end of one Studio", || {
        both.iter_mut().position(Studio::ended)
    });
    let mut claude = both[1 - ended].connect(CLAUDE);
    let status = shows(&mut claude, names[ended]);
    assert_eq!(status["ai_access"], true, "{status}");
    Studio::start(&kjk, &[]).ends();
    assert!(!both[1 - ended].ended());
    shows(&mut claude, names[ended]);
}

pub(crate) fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("makes a folder");
    for entry in std::fs::read_dir(from).expect("reads a folder").flatten() {
        let (path, to) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy(&path, &to);
        } else {
            std::fs::copy(&path, &to).expect("copies a file");
        }
    }
}
