//! The check of the sample project Settlers. It needs no files of a game:
//!
//! ```sh
//! cargo build --release -p settlers_host
//! cargo run --release -p settlers_host --features checks --example settle
//! ```
//!
//! It starts the program `settlers-server` once as the directory and once for each of the two
//! universes. Three players connect over UDP. Everybody gets the first credits and pays the tax.
//! Two of them fly the ferry to the other universe, where the pilot buys an engine. The third one
//! calls a speeder and sits down in it. Then all processes are killed, and the files get half a
//! line at their end. The processes start again, and the credits are the same as before. At last all
//! recordings are replayed. Windows is an exception, because a server there is killed before it can
//! write its last recording.
//!
//! The ledgers have to have every trade once. The journals have to have the event of every trade, with
//! the permanent number of the character. With the argument `keep` the folder with the saves
//! and the messages of the processes stays.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use kjk_server::Settings;
use kjk_server::probes::{Player, Players, Processes, Role, replay_all};
use settlers_host::{purses, world};
use sim::SimId;
use sim_core::campaign::credits;
use sim_core::{InternId, UniverseId};

const DATAPAD: &str = "settlers:datapad";
const TOWN: &str = "settlers:faction/town";
/// The numbers of the script `scripts/settlers.rhai`.
const FIRST_CREDITS: i64 = 1_000;
const TAX: i64 = 50;
const ENGINE: i64 = 600;
/// Ships travel fast here, so that the check does not take long.
const FAST: &str = r#"
schema = 1
record = "kjk.space:travel/hyperdrive"
[fields]
charge_s = 1
light_years_per_s = 100000
well_radii = 0.01
"#;

/// The settings with ports of this computer that are free now.
fn settings(folder: &Path) -> Result<(PathBuf, Settings), String> {
    std::fs::create_dir_all(folder).map_err(text)?;
    std::fs::write(folder.join("fast.rec.toml"), FAST).map_err(text)?;
    let free = || -> std::io::Result<u16> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        Ok(socket.local_addr()?.port())
    };
    let mut ports = [0; 3];
    for port in &mut ports {
        *port = free().map_err(text)?;
    }
    let [directory, first, second] = ports;
    let settings = format!(
        r#"
folder = "saves"
secret = "only for a check on this computer"
directory = "127.0.0.1:{directory}"
seats = 8
traffic = false
build = "session-probe"
ship = "settlers:vehicle/ferry"
ships = 2
records = ["fast.rec.toml"]
save_every_s = 1
recordings = 10

[[universes]]
planet = "settlers:body/farhold"
systems = ["settlers:system/farhold"]
listen = "127.0.0.1:{first}"

[[universes]]
planet = "settlers:body/brine"
systems = ["settlers:system/brine"]
listen = "127.0.0.1:{second}"
"#
    );
    let file = folder.join("server.toml");
    std::fs::write(&file, settings).map_err(text)?;
    let read = Settings::read(&file)?;
    Ok((file, read))
}

/// What the ledgers and the journals say.
struct Books {
    folder: PathBuf,
    journals: PathBuf,
}

impl Books {
    fn trades(&self) -> usize {
        purses(&self.folder).map_or(0, |(trades, _)| trades)
    }

    /// How many trades of the character `who` are in the journals of both universes. The script of
    /// the project tells of each one with the event `settlers.traded`.
    fn told_of(&self, who: SimId) -> Result<usize, String> {
        let who = UniverseId::of(who).0.to_string();
        let mut count = 0;
        for nth in 0..2 {
            let path = self.journals.join(format!("journal-{nth}.txt"));
            let journal = std::fs::read_to_string(path).map_err(text)?;
            let events = journal
                .lines()
                .map(|line| line.split('\t').collect::<Vec<_>>());
            let traded = events.filter(
                |event| matches!(event[..], [_, _, "settlers.traded", own, _] if own == who),
            );
            count += traded.count();
        }
        Ok(count)
    }

    /// Leaves half a line at the end of each ledger and journal, as a crash in the middle of a
    /// write does.
    fn cut_off(&self) -> Result<(), String> {
        for nth in 0..2 {
            for path in [
                self.folder.join(format!("ledger-{nth}.txt")),
                self.journals.join(format!("journal-{nth}.txt")),
            ] {
                let mut file = OpenOptions::new().append(true).open(path).map_err(text)?;
                file.write_all(b"9999\tcharacter:1 no").map_err(text)?;
            }
        }
        Ok(())
    }

    /// The credits of the characters `who`, and those of the town.
    fn credits(&self, who: &[SimId]) -> Result<Vec<i64>, String> {
        let (_, purses) = purses(&self.folder)?;
        let money = format!("money:{:x}", credits().0);
        let of = |owner: String| purses.get(&(owner, money.clone())).copied().unwrap_or(0);
        let characters = who
            .iter()
            .map(|id| format!("character:{}", UniverseId::of(*id).0));
        let town = format!("faction:{:x}", InternId::of(TOWN).0);
        Ok(characters.chain([town]).map(of).collect())
    }
}

/// Starts the directory and both universes.
fn starts(processes: &mut Processes) -> Result<(), String> {
    for role in [Role::Directory, Role::Universe(0), Role::Universe(1)] {
        processes.start(role)?;
    }
    Ok(())
}

fn plays(folder: &Path) -> Result<String, String> {
    let mod_folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mod");
    let own = std::env::current_exe().map_err(text)?;
    let programs = own.parent().and_then(Path::parent).ok_or("no folder")?;
    let program = programs.join(format!("settlers-server{}", std::env::consts::EXE_SUFFIX));
    if !program.is_file() {
        return Err(format!(
            "{} is missing. Run `cargo build` for this crate first",
            program.display()
        ));
    }
    let (file, settings) = settings(folder)?;
    let world = world(&settings, &mod_folder)?;
    let books = Books {
        folder: settings.folder.join("ledgers"),
        journals: settings.folder.join("journals"),
    };
    let mut processes = Processes::new(program, file)
        .with_words(vec![mod_folder.display().to_string()])
        .with_logs(folder.join("messages"))?;
    starts(&mut processes)?;

    let mut players = Players::default();
    players.join(settings.universes[0].address, 3)?;
    let has_character = |players: &[Player]| players.iter().all(|one| one.character().is_some());
    players.until("everybody has a character", 60, |_, _| {}, has_character)?;
    let who: Vec<SimId> = players.all.iter().filter_map(Player::character).collect();

    // The first credits, and then the tax. The ledger has each trade before the game does it.
    for player in &mut players.all {
        player.opens(DATAPAD);
    }
    let has = |trades: usize| {
        let books = &books;
        move |_: &[Player]| books.trades() == trades
    };
    players.until("everybody has the first credits", 15, |_, _| {}, has(3))?;
    waits(&mut players, 1)?;
    for player in &mut players.all {
        player.presses("BTN_TAX", None, 0);
    }
    players.until("everybody has paid the tax", 15, |_, _| {}, has(6))?;
    let left = FIRST_CREDITS - TAX;
    is_equal(
        "the tax",
        &books.credits(&who)?,
        &[left, left, left, 3 * TAX],
    )?;

    let flight = players.cross(&settings)?;

    // The third player calls a speeder and sits down in it.
    let before = players.all[2].sees().0;
    players.all[2].opens(DATAPAD);
    players.all[2].presses("BTN_CALL", None, 0);
    players.until(
        "the speeder is there",
        15,
        |_, _| {},
        |players| players[2].sees().0 == before + 1,
    )?;
    players.until(
        "the third player sits in the speeder",
        15,
        |players, now| players[2].boards(now, 0),
        |players| players[2].ship().is_some(),
    )?;

    // The pilot buys an engine in the other universe, and has too few credits for a second one.
    players.all[0].opens(DATAPAD);
    players.all[0].presses("BTN_ENGINE", None, 0);
    players.until("the pilot has paid the engine", 15, |_, _| {}, has(7))?;
    waits(&mut players, 1)?;
    players.all[0].presses("BTN_ENGINE", None, 0);
    waits(&mut players, 3)?;
    let after_engine = [left - ENGINE, left, left, 3 * TAX];
    is_equal("the engine", &books.credits(&who)?, &after_engine)?;

    // Everything is killed and starts again. The pilot can still pay what is left.
    processes.all_run()?;
    waits(&mut players, 3)?;
    processes.kill_all()?;
    books.cut_off()?;
    let returns: Vec<u32> = players.all.iter().map(|one| one.returns).collect();
    starts(&mut processes)?;
    let back = players.until(
        "everybody is back",
        90,
        |_, _| {},
        |players| {
            let mut all = players.iter().zip(&returns).zip(&who);
            all.all(|((one, before), own)| one.returns > *before && one.character() == Some(*own))
        },
    )?;
    waits(&mut players, 2)?;
    players.all[0].opens(DATAPAD);
    players.all[0].presses("BTN_TAX", None, 0);
    players.until("the pilot has paid the tax again", 15, |_, _| {}, has(8))?;
    let at_end = [left - ENGINE - TAX, left, left, 4 * TAX];
    is_equal("the end", &books.credits(&who)?, &at_end)?;
    waits(&mut players, 2)?;
    processes.all_run()?;
    let stopped = processes.stop_all()?;
    if !stopped {
        processes.kill_all()?;
    }
    let errors: Vec<_> = players.all.iter().flat_map(Player::errors).collect();
    if !errors.is_empty() {
        return Err(format!("wrong packets: {errors:?}"));
    }
    let told: Result<Vec<usize>, String> = who.iter().map(|one| books.told_of(*one)).collect();
    let told = told?;
    if told != [4, 2, 2] {
        return Err(format!(
            "the journals have {told:?} trades of the three characters and not [4, 2, 2]"
        ));
    }
    // A server writes its last recording when it stops, and a killed one cannot do that. This check
    // is shorter than one recording.
    let replayed = match stopped {
        true => replay_all(&settings, &world)?,
        false => {
            "Nothing was replayed, because a program cannot ask another one to stop on this system"
                .to_string()
        }
    };
    Ok(format!(
        "{flight}. 8 trades are in the ledgers and in the journals, and the credits are {at_end:?}. Everybody was back {back:.1} s after a crash. {replayed}"
    ))
}

/// Plays on for so many seconds.
fn waits(players: &mut Players, seconds: u64) -> Result<(), String> {
    let begun = std::time::Instant::now();
    let is_over = move |_: &[Player]| begun.elapsed() >= Duration::from_secs(seconds);
    (players.until("the time is over", seconds + 5, |_, _| {}, is_over)).map(drop)
}

fn is_equal(after: &str, has: &[i64], wanted: &[i64]) -> Result<(), String> {
    match has == wanted {
        true => Ok(()),
        false => Err(format!(
            "after {after} the ledgers have {has:?} credits and not {wanted:?}"
        )),
    }
}

fn text(why: impl ToString) -> String {
    why.to_string()
}

fn main() -> ExitCode {
    let folder = std::env::temp_dir().join(format!("kjk-settlers-{}", std::process::id()));
    let keeps = std::env::args().nth(1).as_deref() == Some("keep");
    let done = plays(&folder);
    if done.is_ok() && !keeps {
        // The folder is in the way of nobody when it stays.
        let _ = std::fs::remove_dir_all(&folder);
    }
    match done {
        Ok(said) => {
            println!("pass: {said}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!("FAIL: {why}");
            println!("The saves and the messages are in {}", folder.display());
            ExitCode::FAILURE
        }
    }
}
