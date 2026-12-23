//! `cargo xtask duo --cells`: two games of players who walk through a doorway
//! between two modules, and a host without a picture (`kjk net host-cells`) in
//! which both modules run. All three are processes of their own on this
//! machine, over 127.0.0.1, headless.
//!
//! Each player walks through the doorway and back, on its own and not at the
//! same time as the other. The second player has a slow disk and a bad link:
//! each module takes 500 ms longer to load, 1 Mbit goes through in a second,
//! and 5% of the packets are lost.
//!
//! The run passes when
//! - each character went through the doorway as often as its player walked,
//! - the host's recording replays to its end, and no tick of it is more than 8 ms
//!   of work. In the session itself the two games load and draw on the same
//!   machine, so ticks that took longer then are only reported,
//! - no player was removed, and every snapshot that a player rebuilt had the
//!   check that the host sent with it,
//! - snapshots of both cells were the host's whole world, bit by bit. Others
//!   leave out what the player does not need, or what waits for the link,
//! - each player's game showed both modules.
//!
//! The results go to `kjk-artifacts/runs/<time>-duo-cells/duo.md`, beside the
//! logs and the screenshots.
//!
//! ```text
//! cargo xtask duo --cells [--game k1] [--modules korr_m33ab,tat_m17aa]
//!                         [--port 29172] [--rounds 3] [--binary PATH]
//! ```

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::duo::{build, run_folder, spawn, wait_for};
use crate::repo_root;

/// The host's end of both links.
const HOST_LINK: &str = "delay=40ms,jitter=5ms,loss=1%,burst=2,seed=1";
/// A way through the doorway takes so long, in seconds, and the time until the
/// next one.
const WALK_S: u32 = 3;
const REST_S: u32 = 5;

struct Player {
    name: &'static str,
    /// Its end of the link.
    link: &'static str,
    /// `KJK_STREAM_FAULT`.
    fault: Option<&'static str>,
    /// How long it stands before its first way, in seconds. The game shows its
    /// loading screen for a part of this time, and nobody can walk then.
    stands_s: u32,
}

const PLAYERS: [Player; 2] = [
    Player {
        name: "first",
        link: "delay=40ms,jitter=5ms,loss=1%,burst=2,seed=2",
        fault: None,
        stands_s: 30,
    },
    Player {
        name: "second",
        link: "delay=40ms,jitter=5ms,loss=5%,burst=2,rate=1mbit,seed=3",
        fault: Some("delay:500@plan"),
        stands_s: 25,
    },
];

impl Player {
    /// Its scripted input: `rounds` times through the doorway at `yaw` and back.
    fn moves(&self, yaw: u32, rounds: u32) -> String {
        let way = |yaw: u32| format!("{WALK_S}s w yaw {}; {REST_S}s; ", yaw % 360);
        let round = way(yaw) + &way(yaw + 180);
        let rounds = round.repeat(rounds as usize);
        format!("{}s yaw {yaw}; {rounds}600s", self.stands_s)
    }

    /// Its console commands. It takes a picture behind the doorway and one at the
    /// end.
    fn commands(&self, rounds: u32) -> String {
        let there = self.stands_s + WALK_S + 2;
        let rest = self.stands_s + rounds * 2 * (WALK_S + REST_S) + 4 - there;
        let name = self.name;
        format!(
            "wait world; wait {there}s; screenshot {name}-there; \
             wait {rest}s; screenshot {name}-ends; dump {name}; quit"
        )
    }
}

struct Options {
    game: String,
    modules: String,
    port: u16,
    rounds: u32,
    binary: Option<PathBuf>,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        game: "k1".into(),
        modules: "korr_m33ab,tat_m17aa".into(),
        port: 29_172,
        rounds: 3,
        binary: None,
    };
    let mut args = args.iter();
    while let Some(key) = args.next() {
        let mut value = || args.next().cloned().ok_or(format!("{key} needs a value"));
        let number = |value: String| value.parse().map_err(|_| format!("{key} needs a number"));
        match key.as_str() {
            "--cells" => {}
            "--game" => options.game = value()?,
            "--modules" => options.modules = value()?,
            "--port" => options.port = number(value()?)? as u16,
            "--rounds" => options.rounds = number(value()?)?,
            "--binary" => options.binary = Some(value()?.into()),
            _ => return Err(format!("{key} is not an option of duo --cells")),
        }
    }
    Ok(options)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let options = options(args)?;
    let binary = options.binary.clone().map_or_else(build, Ok)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let folder = (repo_root().join("kjk-artifacts/runs")).join(format!("{stamp}-duo-cells"));
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    println!("duo: {}", folder.display());

    let port = options.port.to_string();
    let host = [
        ["net", "host-cells"],
        ["--game", &options.game],
        ["--modules", &options.modules],
        ["--port", &port],
        ["--seconds", "600"],
        ["--netem", HOST_LINK],
    ];
    let host = host.as_flattened().iter().map(ToString::to_string);
    let mut host = spawn(
        &binary,
        &host.collect::<Vec<_>>(),
        &[],
        &repo_root(),
        &folder,
        "host",
    )?;
    let players = join(&binary, &folder, &options);
    if players.is_err() {
        let _ = host.kill();
    }
    let ended = players?.into_iter().chain([host]).map(|mut process| {
        let status = process.wait().map_err(|error| error.to_string())?;
        Ok(status.success())
    });
    let ended = ended.collect::<Result<Vec<bool>, String>>()?;

    let mut report = Report::default();
    report.check(
        ended.iter().all(|good| *good),
        "the host and both players ended without an error".into(),
    );
    let host = run_folder(&folder, "host")?;
    let worlds = of_the_host(&mut report, &host, options.rounds)?;
    for (seat, player) in PLAYERS.iter().enumerate() {
        of_a_player(
            &mut report,
            &run_folder(&folder, player.name)?,
            player,
            seat,
            &worlds,
        )?;
    }
    report.finish(&folder)
}

/// Starts the two players when the host listens.
fn join(binary: &Path, folder: &Path, options: &Options) -> Result<Vec<Child>, String> {
    let line = wait_for(
        folder,
        "host",
        "the doorway is at yaw",
        Duration::from_secs(300),
    )?;
    let yaw = line.rsplit(' ').next().and_then(|yaw| yaw.parse().ok());
    let yaw: u32 = yaw.ok_or(format!("no yaw in `{line}`"))?;
    let mut players: Vec<Child> = Vec::new();
    for player in &PLAYERS {
        let saves = folder.join(format!("{}-saves", player.name));
        std::fs::create_dir_all(&saves).map_err(|error| error.to_string())?;
        let saves = saves.to_string_lossy();
        let mut env = vec![
            ("KJK_NETEM", player.link),
            ("KJK_SAVES", &saves),
            ("KJK_NET_AUDIT", "1"),
        ];
        env.extend(player.fault.map(|fault| ("KJK_STREAM_FAULT", fault)));
        let args = [
            "join",
            &format!("127.0.0.1:{}", options.port),
            "--name",
            player.name,
            "--moves",
            &player.moves(yaw, options.rounds),
            "--headless",
            "--mute",
            "--cmds",
            &player.commands(options.rounds),
        ];
        let args = args.map(ToString::to_string);
        match spawn(binary, &args, &env, &repo_root(), folder, player.name) {
            Ok(child) => players.push(child),
            Err(error) => {
                for child in &mut players {
                    let _ = child.kill();
                }
                return Err(error);
            }
        }
        // The first one gets the first seat.
        std::thread::sleep(Duration::from_secs(2));
    }
    Ok(players)
}

/// The check of the whole world of each cell in each tick.
type Worlds = HashMap<(u64, u64), String>;

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn json(path: &Path) -> Result<Value, String> {
    serde_json::from_str(&read(path)?).map_err(|error| format!("{}: {error}", path.display()))
}

/// The numbers of a line `cell <number> <number> … <check>`, and the check.
fn cell_line(line: &str) -> Option<(Vec<u64>, String)> {
    let (numbers, check) = line.strip_prefix("cell ")?.rsplit_once(' ')?;
    let numbers = numbers.split(' ').map(str::parse).collect::<Result<_, _>>();
    Some((numbers.ok()?, check.into()))
}

fn of_the_host(report: &mut Report, run: &Path, rounds: u32) -> Result<Worlds, String> {
    let facts = json(&run.join("facts.json"))?;
    report.note(format!(
        "the host made {} ticks beside the two games, in milliseconds {}, those over 8 ms: {}; the cells ran for {} ticks",
        facts["ticks"], facts["tick_ms"], facts["ticks_over_8_ms"], facts["ticks_of_cells"]
    ));
    let replay = &facts["replay"];
    report.check(
        replay["ticks"].is_number() && replay["ticks"] == facts["ticks"],
        format!("the recording: {replay}"),
    );
    report.check(
        replay["ticks_over_8_ms"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "no tick of the recording is more than 8 ms of work".into(),
    );
    report.check(
        facts["events"].as_array().is_some_and(Vec::is_empty),
        format!("what the host could not do: {}", facts["events"]),
    );
    for (seat, player) in PLAYERS.iter().enumerate() {
        let crossings = facts["crossings"].as_array().into_iter().flatten();
        let ticks = crossings.filter(|crossing| crossing["seat"] == seat);
        let ticks: Vec<&Value> = ticks.map(|crossing| &crossing["tick"]).collect();
        let of_seat = |fact: &str| &facts[fact][seat.to_string()];
        let waited = of_seat("ticks_in_the_doorway").as_u64().unwrap_or(0);
        report.note(format!(
            "the {} player's character was so many metres behind the doorway in each second: {}",
            player.name,
            of_seat("metres_behind_the_doorway")
        ));
        report.check(
            ticks.len() as u32 == 2 * rounds,
            format!(
                "the {} player's character went through {} times and stood in the doorway for {waited} ticks",
                player.name,
                ticks.len()
            ),
        );
    }
    let hashes = read(&run.join("hashes.txt"))?;
    let lines = hashes.lines().filter_map(cell_line);
    Ok(lines
        .filter_map(|(numbers, check)| Some(((*numbers.first()?, *numbers.get(1)?), check)))
        .collect())
}

fn of_a_player(
    report: &mut Report,
    run: &Path,
    player: &Player,
    seat: usize,
    worlds: &Worlds,
) -> Result<(), String> {
    let (net, name) = (json(&run.join("net.json"))?, player.name);
    report.check(
        net["seat"] == seat && net["ended"].is_null(),
        format!(
            "the {name} player has seat {} and its end is {}",
            net["seat"], net["ended"]
        ),
    );
    report.check(
        net["check_failures"] == 0 && net["no_baseline"].is_number(),
        format!(
            "the {name} player rebuilt {} snapshots, {} of them keyframes, and {} had another check than the host's",
            net["rebuilt"], net["keyframes"], net["check_failures"]
        ),
    );
    report.note(format!(
        "the {name} player's predictions: {} compared, {} differed ({}); round trip {} ms, loss {}%",
        net["compared"], net["mismatches"], net["by_cause"], net["rtt_ms"], net["loss_percent"]
    ));
    report.check(
        net["cells"]["entered"].as_u64() > Some(0),
        format!("the {name} player's game entered cells: {}", net["cells"]),
    );
    // For each cell: how many snapshots, and how many of them were the whole
    // world.
    let mut cells: BTreeMap<u64, (u32, u32)> = BTreeMap::new();
    for (numbers, check) in read(&run.join("rebuilt.txt"))?
        .lines()
        .filter_map(cell_line)
    {
        let [cell, _, tick] = numbers[..] else {
            continue;
        };
        let is_whole = worlds.get(&(cell, tick)) == Some(&check);
        let seen = cells.entry(cell).or_default();
        *seen = (seen.0 + 1, seen.1 + u32::from(is_whole));
    }
    report.check(
        cells.len() == 2 && cells.values().all(|(_, whole)| *whole > 0),
        format!("the {name} player's snapshots by cell (all, the host's whole world): {cells:?}"),
    );
    Ok(())
}

/// What the run showed.
#[derive(Default)]
struct Report {
    text: String,
    failed: u32,
}

impl Report {
    fn note(&mut self, what: String) {
        println!("  {what}");
        let _ = writeln!(self.text, "- {what}");
    }

    fn check(&mut self, passed: bool, what: String) {
        self.failed += u32::from(!passed);
        self.note(format!("{} {what}", if passed { "ok:" } else { "FAILED:" }));
    }

    fn finish(self, folder: &Path) -> Result<(), String> {
        let path = folder.join("duo.md");
        std::fs::write(&path, self.text).map_err(|error| error.to_string())?;
        println!("{}", path.display());
        match self.failed {
            0 => Ok(()),
            failed => Err(format!("{failed} checks failed")),
        }
    }
}
