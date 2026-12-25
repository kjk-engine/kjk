//! The `check` request of `kjk mod serve`, which runs the full check of a
//! profile beside the other requests. A stand-in for the game's own check
//! runs here, so the tests need no game install.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use mod_manager::checker::SharedChecks;
use mod_manager::issues::Issue;
use mod_manager::scan::Checks;
use mod_manager::{Error, ErrorCode, Paths};
use serde_json::{Value, json};
use vfs::profile::Profile;

use super::mod_manager_m1::{Kjk, disable, kjk};
use super::mod_manager_m2::{Served, serve_with_checks};

const WAIT: Duration = Duration::from_secs(10);

/// A full check that waits until the test lets it end. It finds that beta
/// replaces a file of alpha.
struct Gate {
    started: Mutex<mpsc::Sender<()>>,
    end: Mutex<mpsc::Receiver<()>>,
    runs: AtomicUsize,
}

impl Checks for Gate {
    fn install_issues(&self, _: &Paths, _: &str, _: &Profile) -> mod_manager::Result<Vec<Issue>> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let _ = self.started.lock().expect("the start").send(());
        let ended = self.end.lock().expect("the end").recv_timeout(WAIT);
        ended.expect("the test ends the check");
        let mods = ["alpha", "beta"].map(String::from).to_vec();
        Ok(vec![Issue::new("M202", String::new(), mods)])
    }
}

/// `kjk mod serve` on a profile with alpha and beta, whose full check waits.
struct Session {
    // Dropped first, so that the service ends before its folder goes.
    served: Served,
    kjk: Kjk,
    gate: Arc<Gate>,
    started: mpsc::Receiver<()>,
    end: mpsc::Sender<()>,
}

impl Session {
    fn start(name: &str) -> Session {
        let kjk = kjk(name);
        kjk.add("alpha");
        kjk.add("beta");
        let (started_tx, started) = mpsc::channel();
        let (end, end_rx) = mpsc::channel();
        let gate = Arc::new(Gate {
            started: Mutex::new(started_tx),
            end: Mutex::new(end_rx),
            runs: AtomicUsize::new(0),
        });
        Session {
            served: Served::start_with(&kjk, Some(gate.clone() as SharedChecks)),
            kjk,
            gate,
            started,
            end,
        }
    }

    /// Sends the request `op` for the active KOTOR II profile.
    fn send(&mut self, op: &str, id: u64) {
        self.served
            .send(&json!({ "op": op, "id": id, "game": "tsl" }));
    }

    /// The result of the request `id`.
    fn result(&self, id: u64) -> Value {
        let reply = self
            .served
            .wait_for("reply", &format!("request {id}"), |reply| reply["id"] == id);
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"].clone()
    }

    fn check_started(&self) {
        self.started.recv_timeout(WAIT).expect("a check starts");
    }

    fn end_check(&self) {
        self.end.send(()).expect("the check waits");
    }

    fn runs(&self) -> usize {
        self.gate.runs.load(Ordering::SeqCst)
    }
}

/// The codes of the issues in the result of `list`.
fn codes(list: &Value) -> Vec<&str> {
    (list["issues"].as_array().expect("issues").iter())
        .filter_map(|issue| issue["code"].as_str())
        .collect()
}

#[test]
fn other_requests_go_on_while_the_full_check_runs() {
    let mut session = Session::start("check-beside");
    session.send("check", 1);
    session.check_started();
    session.send("list", 2);
    let list = session.result(2);
    assert_eq!(list["health"]["install_check"], "missing");
    assert!(codes(&list).is_empty());
    // A change by another program is told at once too.
    let reply = session.kjk.run(vec![disable("alpha")]);
    session
        .served
        .wait_for("change", "the change", |change| change["rev"] == reply.rev);
    session.kjk.run(vec![mod_manager::ModCommand::Undo]);
    assert!((session.served.messages("reply").iter()).all(|reply| reply["id"] != 1));

    session.end_check();
    let checked = session.result(1);
    assert_eq!(checked["profile"], "default-tsl");
    assert_eq!(checked["health"]["install_check"], "current");
    assert_eq!(checked["health"]["warnings"], 1);
    session.send("list", 3);
    let list = session.result(3);
    assert_eq!(codes(&list), ["M202"]);
    assert_eq!(list["health"], checked["health"]);
}

#[test]
fn a_second_request_waits_for_the_running_check() {
    for changed in [false, true] {
        let mut session = Session::start(&format!("check-twice-{changed}"));
        session.send("check", 1);
        session.check_started();
        session.send("check", 2);
        // The reply to a later request shows that the service read the second
        // check.
        session.send("status", 3);
        session.result(3);
        if changed {
            session.kjk.run(vec![disable("alpha")]);
        }
        session.end_check();
        session.result(1);
        if changed {
            session.check_started();
            session.end_check();
        }
        let health = &session.result(2)["health"];
        assert_eq!(health["install_check"], "current", "{changed}");
        assert_eq!(session.runs(), 1 + usize::from(changed), "{changed}");
        // A request after the check has ended starts a new one.
        session.send("check", 4);
        session.check_started();
        session.end_check();
        session.result(4);
        assert_eq!(session.runs(), 2 + usize::from(changed), "{changed}");
    }
}

/// A full check that ends as the function says.
struct Ends(fn() -> mod_manager::Result<Vec<Issue>>);

impl Checks for Ends {
    fn install_issues(&self, _: &Paths, _: &str, _: &Profile) -> mod_manager::Result<Vec<Issue>> {
        (self.0)()
    }
}

/// Each request gets its reply, also when the check fails, and when the
/// input ends before the check does.
#[test]
fn a_full_check_that_fails_tells_why() {
    let no_game = || Err(Error::new(ErrorCode::GameNotFound, "KOTOR II is missing."));
    let cases: [(&str, &str, Option<Ends>, Option<&str>); 5] = [
        (
            "tsl",
            "a check that ends",
            Some(Ends(|| Ok(Vec::new()))),
            None,
        ),
        (
            "tsl",
            "no game",
            Some(Ends(no_game)),
            Some("GAME_NOT_FOUND"),
        ),
        ("tsl", "a panic", Some(Ends(|| panic!("a bug"))), Some("IO")),
        ("tsl", "no check", None, Some("BAD_REQUEST")),
        (
            "ja",
            "another game",
            Some(Ends(no_game)),
            Some("BAD_REQUEST"),
        ),
    ];
    for (game, why, checks, code) in cases {
        let kjk = kjk("check-fails");
        kjk.add("alpha");
        let checks = checks.map(|checks| Arc::new(checks) as SharedChecks);
        let check = json!({ "op": "check", "id": 1, "game": game });
        let [reply] = &serve_with_checks(&kjk.service, checks, &[check])[..] else {
            panic!("one reply: {why}");
        };
        assert_eq!(reply["id"], 1, "{why}");
        assert_eq!(reply["ok"], code.is_none(), "{why}: {reply}");
        assert_eq!(reply["error_code"].as_str(), code, "{why}");
    }
}
