//! Tests for milestone M6 of the mod manager: the pipe between `kjk mod mcp`
//! and kjk Studio. A small stand-in takes the place of Studio here, so that
//! these tests need no graphics card.

use std::io::{BufRead as _, BufReader, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use mod_manager::lines::LINE_BYTES;
use mod_manager::making::{Image, Made};
use mod_manager::mcp;
use mod_manager::studio::client::{Connection, Lost, hand_over};
use mod_manager::studio::pipe::{self, Listener, NoPipe, Stream};
use mod_manager::studio::server::{Ask, GREETING, PROGRAMS, SECOND_STARTS, Server, Wants};
use mod_manager::studio::{self, link_folder};
use mod_manager::{Error, ErrorCode};
use serde_json::{Value, json};

#[cfg(unix)]
use crate::mod_manager_m1::write_files;
use crate::mod_manager_m1::{Kjk, Temp, kjk};
use crate::mod_manager_m2::Served;
#[cfg(unix)]
use crate::mod_manager_m2::set_access;
#[cfg(unix)]
use crate::mod_manager_m5_models::mod_toml;

pub(crate) const CLAUDE: &str = "Claude Code";

/// The link folder of the Studio of a kjk folder.
pub(crate) fn link_of(kjk: &Kjk) -> PathBuf {
    link_folder(&kjk.paths().root.join("studio"), None)
}

/// What the stand-in lists: the tools that every Studio has, and one more.
fn tools() -> Vec<Value> {
    let mut tools = studio::always();
    tools.push(studio::tool(
        "studio_shot",
        "Takes a picture.",
        true,
        json!({}),
        &[],
    ));
    tools
}

/// An answer whose texts are all the stand-in's own.
fn made(answer: Value) -> Made {
    Made {
        answer,
        kept: &["client", "tool", "args", "lines"],
        ..Made::default()
    }
}

/// Answers each request like a Studio: `studio_status` and `studio_run` say
/// who asked, `studio_shot` sends a picture, and `studio_run` with the line
/// `wait` gets no answer. With `refuses`, `studio_status` is an error.
fn stand_in(asked: &Receiver<Ask>, refuses: bool) {
    let mut waiting = Vec::new();
    for ask in asked {
        match &ask.wants {
            Wants::Open { folder } => ask.opened(&format!("opens {folder:?}")),
            Wants::Call { tool, args } if tool == "studio_shot" => {
                ask.says(format!("a picture with {} arguments", args.len()));
                ask.answer(Ok(Made {
                    pictures: vec![Image {
                        shows: "the level".into(),
                        mime: "image/jpeg",
                        bytes: vec![1, 2, 3],
                    }],
                    ..made(json!({ "client": ask.client }))
                }));
            }
            Wants::Call { args, .. } if args.get("lines") == Some(&json!(["wait"])) => {
                waiting.push(ask);
            }
            Wants::Call { tool, .. } if refuses && tool == "studio_status" => {
                let why = "This Studio refuses.";
                ask.answer(Err(Error::new(ErrorCode::StudioAiOff, why)));
            }
            Wants::Call { tool, args } => {
                ask.answer(Ok(made(
                    json!({ "client": ask.client, "tool": tool, "args": args }),
                )));
            }
        }
    }
}

/// The variable that makes the test below a Studio for other tests. Its value
/// is a link folder.
const STAND_IN: &str = "KJK_TEST_STUDIO";

/// What goes wrong in that Studio. With `stops`, it stops at its first
/// request, as one does that cannot load its mod. With `refuses`, it answers
/// `studio_status` with an error.
const FAULT: &str = "KJK_TEST_STUDIO_FAULT";

/// This is no test of its own. [`StandIn`] starts it in a second process, and
/// it answers there until that process is stopped.
#[test]
fn a_studio_for_the_other_tests() {
    if let Some(folder) = std::env::var_os(STAND_IN) {
        let (_server, asked) =
            Server::open(Path::new(&folder), "test", tools()).expect("opens the pipe");
        let fault = std::env::var(FAULT).unwrap_or_else(|_| String::new());
        if fault == "stops" {
            let _ = asked.recv();
            std::process::exit(3);
        }
        stand_in(&asked, fault == "refuses");
    }
}

/// The arguments that make the program of these tests a stand-in.
const ARGS: [&str; 3] = [
    "--exact",
    "mod_manager_m6_pipe::a_studio_for_the_other_tests",
    "--nocapture",
];

/// A Studio in another process, which can crash.
struct StandIn(Child);

impl StandIn {
    fn start(link: &Path) -> StandIn {
        let program = std::env::current_exe().expect("this program");
        let mut child = Command::new(program);
        (child.args(ARGS).env(STAND_IN, link))
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        StandIn(child.spawn().expect("starts the stand-in"))
    }

    /// Ends the process at once, as a crash does.
    fn crash(&mut self) {
        self.0.kill().expect("stops the stand-in");
        self.0.wait().expect("the stand-in ends");
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Tries `make` for up to ten seconds until it has something.
pub(crate) fn soon<T>(what: &str, make: impl FnMut() -> Option<T>) -> T {
    within(10, what, make)
}

/// Tries `make` for up to `seconds` until it has something.
pub(crate) fn within<T>(seconds: u64, what: &str, mut make: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(made) = make() {
            return made;
        }
        assert!(Instant::now() < end, "no {what} in {seconds} seconds");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn connect(link: &Path, client: &str) -> Connection {
    soon("pipe", || Connection::open(link, client))
}

fn run(connection: &mut Connection, line: &str) -> Result<Value, Lost> {
    let call = json!({ "name": "studio_run", "arguments": { "lines": [line] } });
    connection.ask("tools/call", call, &mut |_| {})
}

/// An AI app that uses `kjk mod mcp` over its input and output.
pub(crate) struct App {
    served: Served,
    asked: u64,
}

impl App {
    /// `version` is the version of MCP that the app speaks in the handshake.
    pub(crate) fn start(kjk: &Kjk, version: &str) -> App {
        let served = Served::run(kjk, |service, input, out| {
            mcp::serve(service, None, None, "test", BufReader::new(input), out).expect("serves");
        });
        let mut app = App { served, asked: 0 };
        let hello = json!({
            "protocolVersion": version,
            "capabilities": {},
            "clientInfo": { "name": CLAUDE, "version": "1" },
        });
        let answer = app.ask("initialize", hello);
        assert_eq!(answer["capabilities"]["tools"]["listChanged"], true);
        app
    }

    /// Sends a request and waits for its result. A real Studio can take a
    /// while for its first picture on a slow computer.
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let id = self.asked;
        let what = format!("answer to {method} {params}");
        self.served
            .send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let answer = within(60, &what, || {
            (self.served.lines().into_iter()).find(|message| message["id"] == id)
        });
        answer["result"].clone()
    }

    pub(crate) fn call(&mut self, tool: &str, args: Value) -> Value {
        let params = json!({
            "name": tool,
            "arguments": args,
            "_meta": { "progressToken": "p" },
        });
        self.ask("tools/call", params)
    }

    pub(crate) fn studios_tools(&mut self) -> Vec<String> {
        let list = self.ask("tools/list", json!({}));
        (list["tools"].as_array().expect("tools").iter())
            .filter_map(|tool| tool["name"].as_str())
            .filter(|name| name.starts_with(studio::PREFIX))
            .map(str::to_string)
            .collect()
    }

    /// The messages of `method` that came without a request.
    fn told(&self, method: &str) -> Vec<Value> {
        let lines = self.served.lines().into_iter();
        lines.filter(|line| line["method"] == method).collect()
    }
}

/// Two AIs that ask at the same time get their own answers, and Studio knows
/// the name of each one.
#[test]
fn two_ais_at_once_get_their_own_answers() {
    let kjk = kjk("m6-pipe-two");
    let link = link_of(&kjk);
    let (server, asked) = Server::open(&link, "test", tools()).expect("opens the pipe");
    let studio = std::thread::spawn(move || {
        // The answers go out in the other order.
        let both: Vec<Ask> = asked.iter().take(2).collect();
        for ask in both.iter().rev() {
            let Wants::Call { args, .. } = &ask.wants else {
                panic!("{:?}", ask.wants);
            };
            ask.answer(Ok(made(
                json!({ "client": ask.client, "lines": args["lines"] }),
            )));
        }
    });
    let asks: Vec<_> = [(CLAUDE, "select a"), ("Codex", "select b"), ("You", "")]
        .into_iter()
        .map(|(client, line)| {
            let mut connection = connect(&link, client);
            std::thread::spawn(move || {
                if line.is_empty() {
                    return connection;
                }
                let answer = run(&mut connection, line).expect("an answer");
                let wanted = json!({ "ok": true, "client": client, "lines": [line] });
                assert_eq!(answer["structuredContent"], wanted);
                connection
            })
        })
        .collect();
    let connections: Vec<Connection> = (asks.into_iter())
        .map(|ask| ask.join().expect("the AI ends well"))
        .collect();
    studio.join().expect("the stand-in ends well");
    // An AI cannot call itself by the player's name.
    assert_eq!(server.clients(), [CLAUDE, "Codex", "You (AI)"]);
    drop(connections);
    soon("empty list", || server.clients().is_empty().then_some(()));
}

/// A request that Studio cannot answer any more ends, and so does one that
/// the pipe does not know.
#[test]
fn a_request_without_an_answer_ends() {
    let kjk = kjk("m6-pipe-ends");
    let link = link_of(&kjk);
    let (_server, asked) = Server::open(&link, "test", tools()).expect("opens the pipe");
    let mut connection = connect(&link, CLAUDE);
    match connection.ask("prompts/list", json!({}), &mut |_| {}) {
        Err(Lost::Refused(why)) => assert_eq!(why, "kjk has no method prompts/list."),
        other => panic!("{other:?}"),
    }
    std::thread::spawn(move || drop(asked.recv()));
    assert!(matches!(run(&mut connection, "undo"), Err(Lost::Closed)));
}

/// The open pipe of the Studio of `link`, before the first message.
fn raw(link: &Path) -> Stream {
    soon("pipe", || pipe::connect(link, None).ok())
}

/// Sends `message` as one line and reads the next line of the answer.
fn ask_raw(stream: &mut Stream, message: &Value) -> Value {
    writeln!(stream, "{message}").expect("sends");
    next_line(stream)
}

fn next_line(stream: &Stream) -> Value {
    let mut lines = BufReader::new(stream.try_clone().expect("a second end"));
    let mut line = String::new();
    // One read of the pipe ends after a quarter of a second.
    soon("line", || lines.read_line(&mut line).is_ok().then_some(()));
    serde_json::from_str(&line).unwrap_or_else(|why| panic!("{why}: {line:?}"))
}

/// Whether Studio closed its end of `stream`. The answers that are still in the
/// stream do not matter.
fn is_closed(stream: &Stream) -> bool {
    let mut lines = BufReader::new(stream.try_clone().expect("a second end"));
    loop {
        match lines.read_line(&mut String::new()) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(why) => {
                return !matches!(why.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut);
            }
        }
    }
}

fn request(method: &str, params: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

/// A program that opens the pipe and does not greet Studio loses its place
/// after ten seconds. It does not matter what else it sends. Until then, a
/// second start of Studio still finds a free place. An AI that said who it is
/// keeps its place, however long it is quiet.
#[test]
fn silent_programs_lose_their_places() {
    let kjk = kjk("m6-pipe-silent");
    let link = link_of(&kjk);
    let (server, asked) = Server::open(&link, "test", tools()).expect("opens the pipe");
    std::thread::spawn(move || stand_in(&asked, false));
    let mut quiet = connect(&link, CLAUDE);
    let began = Instant::now();
    let undo = json!({ "name": "studio_undo", "arguments": {} });
    let sends = [
        String::new(),
        "{\"jsonrpc\"".to_string(),
        "no JSON\n".to_string(),
        // A greeting without the version of MCP is no greeting.
        format!("{}\n", request("initialize", &json!({}))),
        format!("{}\n", request("ping", &json!({}))),
        format!("{}\n", request("tools/call", &undo)),
    ];
    let silent: Vec<(&String, Stream)> = (sends.iter().cycle())
        .take(PROGRAMS - 1)
        .map(|sent| {
            let mut stream = raw(&link);
            stream.write_all(sent.as_bytes()).expect("sends");
            (sent, stream)
        })
        .collect();
    // The server takes the connections one after the other.
    soon("a full pipe", || {
        Connection::open(&link, "Codex").is_none().then_some(())
    });
    let folder = Path::new("/mods/my-mod");
    let says = hand_over(&link, Some(folder)).expect("a place for the second start");
    assert_eq!(says, format!("opens {:?}", Some(folder)));
    assert_eq!(server.clients(), [CLAUDE], "a second start is no AI");
    assert!(began.elapsed() < GREETING, "{:?}", began.elapsed());
    let codex = within(20, "free place", || Connection::open(&link, "Codex"));
    assert!(began.elapsed() >= GREETING, "{:?}", began.elapsed());
    for (sent, stream) in &silent {
        let what = format!("end of the connection that sent {sent:?}");
        soon(&what, || is_closed(stream).then_some(()));
    }
    assert!(run(&mut quiet, "undo").is_ok());
    drop(codex);
}

/// Second starts of Studio that wait for their answer leave every place of the
/// AIs free. The connection of a second start ends with its answer.
#[test]
fn second_starts_take_no_place_of_an_ai() {
    let kjk = kjk("m6-pipe-places");
    let link = link_of(&kjk);
    let (server, asked) = Server::open(&link, "test", tools()).expect("opens the pipe");
    let opens = request(studio::OPEN, &json!({}));
    let waiting: Vec<(Stream, Ask)> = (0..SECOND_STARTS)
        .map(|_| {
            let mut stream = raw(&link);
            writeln!(stream, "{opens}").expect("sends");
            let ask = asked.recv_timeout(Duration::from_secs(10));
            (stream, ask.expect("the second start"))
        })
        .collect();
    let ais: Vec<Connection> = (0..PROGRAMS).map(|_| connect(&link, CLAUDE)).collect();
    assert_eq!(server.clients().len(), PROGRAMS);
    for (stream, ask) in waiting {
        assert!(!is_closed(&stream));
        ask.opened("opens it");
        let opened = next_line(&stream);
        assert_eq!(opened["result"]["says"], "opens it", "{opened}");
        soon("end of the second start", || {
            is_closed(&stream).then_some(())
        });
    }
    assert_eq!(server.clients().len(), PROGRAMS);
    drop(ais);
}

/// A connection uses the tools or hands over a mod. It cannot do both, and
/// `kjk mod mcp` hands over nothing.
#[test]
fn a_connection_that_uses_the_tools_hands_over_nothing() {
    let kjk = kjk("m6-pipe-kinds");
    let link = link_of(&kjk);
    let (_server, asked) = Server::open(&link, "test", tools()).expect("opens the pipe");
    std::thread::spawn(move || stand_in(&asked, false));
    let mut claude = connect(&link, CLAUDE);
    match claude.ask(studio::OPEN, json!({ "folder": "/mods/x" }), &mut |_| {}) {
        Err(Lost::Refused(why)) => assert!(why.contains("cannot hand over"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(run(&mut claude, "undo").is_ok());

    let mut second = raw(&link);
    let opened = ask_raw(&mut second, &request(studio::OPEN, &json!({})));
    assert_eq!(opened["result"]["says"], "opens None", "{opened}");
    soon("end of the second start", || {
        is_closed(&second).then_some(())
    });

    let mut app = App::start(&kjk, "2025-11-25");
    assert!(app.studios_tools().contains(&"studio_shot".to_string()));
    assert_eq!(app.ask(studio::OPEN, json!({})), Value::Null);
}

/// A message without an end does not fill the memory. The one who reads it
/// says why, and the connection ends.
#[test]
fn a_message_has_at_most_16_mb() {
    let kjk = kjk("m6-pipe-long");
    let link = link_of(&kjk);
    let long = vec![b' '; LINE_BYTES + 1];
    let is_told = |answer: &Value| answer.to_string().contains("longer than 16 MB");
    {
        let (_server, _asked) = Server::open(&link, "test", tools()).expect("opens the pipe");
        let mut stream = raw(&link);
        stream.write_all(&long).expect("sends");
        let answer = next_line(&stream);
        assert!(is_told(&answer), "{answer}");
    }

    // The same from Studio's side of the pipe.
    let listener = Listener::open(&link).expect("opens the pipe");
    let studio = std::thread::spawn({
        let long = long.clone();
        move || {
            let mut stream = listener.accept().expect("a program");
            let _ = stream.write_all(&long);
            next_line(&stream)
        }
    });
    assert!(Connection::open(&link, CLAUDE).is_none());
    assert_eq!(studio.join().expect("ends")["method"], "initialize");

    // The input of the two servers of kjk.
    type Runs = fn(&mod_manager::Service, std::io::PipeReader, mod_manager::serve::Out);
    let serve: Runs = |service, input, out| {
        let ended = mod_manager::serve::serve(service, None, "test", BufReader::new(input), out);
        assert!(ended.is_err());
    };
    let mcp: Runs = |service, input, out| {
        let ended = mcp::serve(service, None, None, "test", BufReader::new(input), out);
        assert!(ended.is_err());
    };
    for server in [serve, mcp] {
        let mut served = Served::run(&kjk, server);
        served.send_raw(&long);
        soon("answer about the long message", || {
            served.lines().iter().any(is_told).then_some(())
        });
    }
}

/// A Studio that hangs does not stop `kjk mod mcp` for ever.
#[test]
fn a_studio_that_hangs_is_closed_for_the_ai_app() {
    let kjk = kjk("m6-pipe-hangs");
    let listener = Listener::open(&link_of(&kjk)).expect("opens the pipe");
    let mut app = App::start(&kjk, "2025-11-25");
    // The listener accepts nobody, and the system still opens the connection.
    assert_eq!(app.studios_tools(), studio::ALWAYS);
    drop(listener);
    let status = app.call("studio_status", json!({}));
    assert_eq!(status["structuredContent"]["open"], false, "{status}");
}

/// A Studio that hangs in the middle of a call does not stop the AI for ever
/// either. A Studio that works says every two seconds how far it is, so this
/// one is closed for the AI after 30 seconds of silence.
#[test]
fn a_call_ends_when_studio_says_nothing_more() {
    let kjk = kjk("m6-pipe-quiet");
    let link = link_of(&kjk);
    let listener = Listener::open(&link).expect("opens the pipe");
    let studio = std::thread::spawn(move || {
        let mut stream = listener.accept().expect("a program");
        let greeting = next_line(&stream);
        let hello = json!({ "jsonrpc": "2.0", "id": greeting["id"], "result": {} });
        writeln!(stream, "{hello}").expect("answers");
        // It takes the call, and then it hangs.
        (next_line(&stream), stream)
    });
    let mut claude = connect(&link, CLAUDE);
    let began = Instant::now();
    let ended = run(&mut claude, "undo");
    assert!(matches!(ended, Err(Lost::Closed)), "{ended:?}");
    assert!(began.elapsed() < Duration::from_secs(60));
    let (call, _stream) = studio.join().expect("the Studio that hangs");
    assert_eq!(call["method"], "tools/call");
}

/// The folder is free for the next Studio as soon as this one closes its pipe,
/// also while programs are connected.
#[test]
fn a_closed_pipe_frees_the_folder() {
    let kjk = kjk("m6-pipe-free");
    let link = link_of(&kjk);
    for _ in 0..3 {
        let (server, _asked) = Server::open(&link, "test", tools()).expect("opens the pipe");
        let _open = [raw(&link), raw(&link)];
        drop(server);
    }
}

/// Studio's tools join the list of `kjk mod mcp` when Studio opens. After a
/// crash, the call that waits ends within a second, the tools leave the list,
/// and the next Studio opens its pipe in the same folder.
#[test]
fn the_ai_app_sees_studio_open_and_crash() {
    const CHANGED: &str = "notifications/tools/list_changed";
    let kjk = kjk("m6-pipe-app");
    let link = link_of(&kjk);
    let mut app = App::start(&kjk, "2025-06-18");
    assert_eq!(app.studios_tools(), studio::ALWAYS);
    let closed = app.call("studio_status", json!({}));
    assert_eq!(
        closed["structuredContent"],
        json!({ "ok": true, "open": false })
    );
    let refused = app.call("studio_run", json!({ "lines": ["undo"] }));
    assert_eq!(refused["isError"], true);
    assert_eq!(refused["structuredContent"]["error_code"], "STUDIO_CLOSED");
    for round in 1..=2 {
        let mut studio = StandIn::start(&link);
        soon("message about the list", || {
            (app.told(CHANGED).len() == 2 * round - 1).then_some(())
        });
        assert_eq!(
            app.studios_tools(),
            ["studio_status", "studio_open", "studio_run", "studio_shot"]
        );
        let shot = app.call("studio_shot", json!({ "a": 1 }));
        assert_eq!(
            shot["structuredContent"],
            json!({ "ok": true, "client": CLAUDE })
        );
        let kinds: Vec<&Value> = (shot["content"].as_array().expect("content").iter())
            .map(|part| &part["type"])
            .collect();
        assert_eq!(kinds, ["text", "text", "image"]);
        let progress = app.told("notifications/progress").pop().expect("progress");
        assert_eq!(progress["params"]["message"], "a picture with 1 arguments");
        assert_eq!(progress["params"]["progressToken"], "p");

        app.served.send(&json!({
            "jsonrpc": "2.0",
            "id": "waits",
            "method": "tools/call",
            "params": { "name": "studio_run", "arguments": { "lines": ["wait"] } },
        }));
        std::thread::sleep(Duration::from_millis(300));
        let answers = |app: &App| {
            let lines = app.served.lines().into_iter();
            let waited: Vec<Value> = lines.filter(|line| line["id"] == "waits").collect();
            waited
        };
        assert_eq!(answers(&app).len(), round - 1);
        studio.crash();
        let crashed = Instant::now();
        let answer = soon("answer after the crash", || {
            answers(&app).get(round - 1).cloned()
        });
        assert!(
            crashed.elapsed() < Duration::from_secs(1),
            "{:?}",
            crashed.elapsed()
        );
        let answer = &answer["result"]["structuredContent"];
        assert_eq!(answer["error_code"], "STUDIO_CLOSED", "{answer}");
        soon("second message about the list", || {
            (app.told(CHANGED).len() == 2 * round).then_some(())
        });
        assert_eq!(app.studios_tools(), studio::ALWAYS);
    }
}

/// One link folder has one Studio at a time, and a Studio with a name has its
/// own folder.
#[test]
fn each_studio_has_a_pipe_of_its_own() {
    let temp = Temp::new("m6-pipe-names");
    let studio_folder = temp.0.join("studio");
    let open = |instance: Option<&str>| {
        Server::open(&link_folder(&studio_folder, instance), "test", tools())
    };
    let first = open(None).expect("opens the pipe");
    assert!(matches!(open(None), Err(NoPipe::Taken)));
    let second = open(Some("second")).expect("opens a pipe of its own");
    assert_ne!(first.0.place(), second.0.place());
    for (value, name) in [
        (None, None),
        (Some("1"), None),
        (Some(""), None),
        (Some("second"), Some("second")),
        (Some("../x"), None),
        (Some("a b"), None),
    ] {
        assert_eq!(studio::instance(value), name, "{value:?}");
    }
}

/// Only the player's account can open the pipe. The pipe of a folder with a
/// long path is in the temporary folder, where the same rule holds.
#[cfg(unix)]
#[test]
fn only_the_players_account_opens_the_pipe() {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = |path: &Path| {
        let found = std::fs::symlink_metadata(path).expect("is there");
        found.permissions().mode() & 0o777
    };
    let temp = Temp::new("m6-pipe-account");
    let long = temp.0.join("a-long-name".repeat(8));
    for (studio_folder, inside) in [(temp.0.clone(), None), (long, Some(false))] {
        let link = link_folder(&studio_folder, None);
        let (server, _asked) = Server::open(&link, "test", tools()).expect("opens the pipe");
        let socket = server.place();
        let own = link.canonicalize().expect("the link folder");
        if let Some(inside) = inside {
            assert_eq!(socket.starts_with(own), inside, "{}", socket.display());
        }
        assert!(socket.as_os_str().len() <= 103);
        assert_eq!(mode(socket), 0o600, "{}", socket.display());
        assert_eq!(mode(socket.parent().expect("a folder")), 0o700);
        connect(&link, CLAUDE);
        // A file that is no pipe is not opened.
        std::fs::remove_file(socket).expect("removes the pipe");
        std::fs::write(socket, "").expect("writes a file");
        assert!(Connection::open(&link, CLAUDE).is_none());
        std::fs::remove_file(socket).expect("removes the file");
    }
}

/// Writes the program `path`, which runs a shell script.
#[cfg(unix)]
pub(crate) fn shell_program(path: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, script).expect("writes a program");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .expect("makes it a program");
}

/// `studio_open` starts the program that the launcher names, and answers what
/// that Studio shows. It starts nothing for an AI that may not change mods.
#[cfg(unix)]
#[test]
fn studio_open_starts_the_program_of_the_launcher() {
    let kjk = kjk("m6-pipe-open");
    let link = link_of(&kjk);
    let paths = kjk.paths();
    write_files(
        &paths.projects.join("my-mod"),
        &[("mod.toml", mod_toml("my-mod", vfs::Game::Kotor1).as_bytes())],
    );
    let mut app = App::start(&kjk, "2025-11-25");
    let mut refused = |name: &str, code: &str, says: &str| {
        let answer = app.call("studio_open", json!({ "mod": name }));
        assert_eq!(answer["structuredContent"]["error_code"], code, "{answer}");
        assert!(answer.to_string().contains(says), "{answer}");
    };
    refused("another-mod", "MOD_NOT_FOUND", "my_mods");
    refused("my-mod", "STUDIO_CLOSED", "launcher");
    set_access(&kjk, "off");
    refused("my-mod", "ACCESS_DISABLED", "");
    set_access(&kjk, "ask");
    let started = kjk.temp.0.join("started");
    let program = |name: &str, does: &str| {
        let program = kjk.temp.0.join(name);
        let script = format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\n{does}\n",
            started.display()
        );
        shell_program(&program, &script);
        let launcher = json!({ "path": "/nowhere", "studio": program });
        std::fs::write(paths.root.join("launcher.json"), launcher.to_string())
            .expect("writes the launcher's file");
    };
    // A Studio that ends well before it opens its pipe is no open Studio.
    for (name, does) in [("broken", "exit 3"), ("quits", "exit 0")] {
        program(name, does);
        let began = Instant::now();
        refused("my-mod", "STUDIO_CLOSED", "stopped while it opened");
        assert!(began.elapsed() < Duration::from_secs(20), "{name}");
    }
    let test = std::env::current_exe().expect("this program");
    // macOS takes this variable away from a shell, and the test needs it.
    let libraries = "DYLD_FALLBACK_LIBRARY_PATH";
    let folders = std::env::var(libraries).unwrap_or_else(|_| String::new());
    let stand_in = |name: &str, env: &str| {
        let does = format!(
            "echo $$ > '{}'\n{libraries}='{folders}' {STAND_IN}='{}' {env} exec '{}' {}",
            kjk.temp.0.join("pid").display(),
            link.display(),
            test.display(),
            ARGS.join(" ")
        );
        program(name, &does);
    };
    // The pipe is open while Studio loads the mod, and it closes when that
    // fails.
    stand_in("stops", &format!("{FAULT}=stops"));
    refused("my-mod", "STUDIO_CLOSED", "stopped while it opened");
    let stop = || {
        let pid = std::fs::read_to_string(kjk.temp.0.join("pid")).expect("the process");
        let ended = Command::new("kill").arg(pid.trim()).status();
        assert!(ended.expect("runs kill").success());
        soon("closed pipe", || {
            Listener::open(&link).is_ok().then_some(())
        });
    };
    // The AI hears why Studio refuses its status.
    stand_in("refuses", &format!("{FAULT}=refuses"));
    refused("my-mod", "STUDIO_AI_OFF", "This Studio refuses.");
    stop();
    stand_in("studio", "");
    let opened = app.call("studio_open", json!({ "mod": "my-mod" }));
    assert_eq!(
        opened["structuredContent"]["tool"], "studio_status",
        "{opened}"
    );
    assert_eq!(opened["structuredContent"]["client"], CLAUDE);
    let folder = paths.projects.join("my-mod");
    let started = std::fs::read_to_string(started).expect("the starts");
    assert_eq!(started, format!("{}\n", folder.display()).repeat(5));
    stop();
}
