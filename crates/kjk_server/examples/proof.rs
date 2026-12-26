//! The proof of a server with several processes: `cargo run -p kjk_server --features probes
//! --example proof` after `cargo build -p kjk_server` with the same profile. It starts the
//! program `kjk-server` once as the directory, once for the universe 0 and twice for the
//! universe 1, where the second process waits. Players in two star systems connect over UDP.
//! Two of them fly to the other universe. Then the process of that universe is killed, and the
//! waiting one goes on with its players.
//!
//! The first argument is the number of players, and 64 is the usual one.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant};

use kjk_server::probes::{Player, Players, replay_all, settings};
use kjk_server::{Ports, Settings};
use sim::SimId;

/// The processes. Those that still run are killed when the proof ends.
struct Processes {
    program: PathBuf,
    settings: PathBuf,
    running: Vec<(String, Child)>,
}

impl Processes {
    fn start(&mut self, name: &str, words: &[&str]) -> Result<(), String> {
        let child = Command::new(&self.program)
            .args(words)
            .arg(&self.settings)
            .spawn()
            .map_err(|why| format!("{} does not start: {why}", self.program.display()))?;
        self.running.push((name.to_string(), child));
        Ok(())
    }

    /// Kills the process `name`. It cannot save or say anything any more.
    fn kill(&mut self, name: &str) -> Result<(), String> {
        let at = self.running.iter().position(|(one, _)| one == name);
        let (_, mut child) = self.running.remove(at.ok_or("no such process")?);
        child.kill().map_err(|why| why.to_string())?;
        child.wait().map_err(|why| why.to_string())?;
        Ok(())
    }

    /// Asks all processes to stop, as systemd and Docker do, and waits for them. The answer is
    /// false where a program cannot ask another one.
    fn stop(&mut self) -> Result<bool, String> {
        if !cfg!(unix) {
            return Ok(false);
        }
        while let Some((name, child)) = self.running.last_mut() {
            let asked = Command::new("kill").arg(child.id().to_string()).status();
            asked.map_err(|why| why.to_string())?;
            let ended = child.wait().map_err(|why| why.to_string())?;
            if !ended.success() {
                return Err(format!("the process of {name} did not stop well: {ended}"));
            }
            self.running.pop();
        }
        Ok(true)
    }

    fn all_run(&mut self) -> Result<(), String> {
        for (name, child) in &mut self.running {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("the process of {name} ended: {status}"));
            }
        }
        Ok(())
    }
}

impl Drop for Processes {
    fn drop(&mut self) {
        for (_, child) in &mut self.running {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Everybody walks in a circle, but the crew of the ship.
fn walk(players: &mut [Player], after: usize, seconds: f32) {
    for (nth, player) in players.iter_mut().enumerate().skip(after) {
        let turned = seconds * 90.0 + nth as f32 * 37.0;
        player.walks = Some(turned % 360.0 - 180.0);
    }
}

/// Plays for `seconds`. The answer says how many ticks the servers made in a second, how much
/// a player received, and the longest time in which a player got nothing new.
fn measure(players: &mut Players, seconds: u64) -> Result<String, String> {
    let begun = Instant::now();
    let before: Vec<(u64, usize)> = players.all.iter().map(Player::progress).collect();
    let mut longest = vec![(0_u64, Instant::now(), Duration::ZERO); before.len()];
    let is_over = move |_: &[Player]| begun.elapsed() >= Duration::from_secs(seconds);
    let acts = |players: &mut [Player], _| {
        walk(players, 2, begun.elapsed().as_secs_f32());
        for (player, (tick, since, most)) in players.iter().zip(&mut longest) {
            *most = (*most).max(since.elapsed());
            if player.progress().0 != *tick {
                (*tick, *since) = (player.progress().0, Instant::now());
            }
        }
    };
    let took = players.until("the time is over", seconds + 5, acts, is_over)?;
    let gains = players.all.iter().zip(&before);
    let gains: Vec<(f64, f64)> = gains
        .map(|(player, (tick, bytes))| {
            let now = player.progress();
            let ticks = now.0.saturating_sub(*tick) as f64 / took;
            (ticks, (now.1 - bytes) as f64 / took / 1024.0)
        })
        .collect();
    let slowest = gains.iter().map(|one| one.0).fold(f64::MAX, f64::min);
    let most = gains.iter().map(|one| one.1).fold(0.0, f64::max);
    let longest = longest
        .iter()
        .map(|one| one.2)
        .max()
        .unwrap_or(Duration::ZERO);
    Ok(format!(
        "at least {slowest:.1} ticks in a second, at most {most:.1} KiB/s for a player, and at most {} ms without a new snapshot",
        longest.as_millis()
    ))
}

fn characters(players: &Players) -> Vec<Option<SimId>> {
    players.all.iter().map(Player::character).collect()
}

fn proof(folder: &Path, count: usize) -> Result<(), String> {
    let half = count / 2;
    // The crew needs two more seats on the other server.
    let seats = u8::try_from(half + 2).map_err(|_| "too many players")?;
    let settings: Settings = settings(folder, seats)?;
    let own = std::env::current_exe().map_err(|why| why.to_string())?;
    let built = own.parent().and_then(Path::parent);
    let program = built.ok_or("no folder of the program")?;
    let program = program.join(format!("kjk-server{}", std::env::consts::EXE_SUFFIX));
    let mut processes = Processes {
        program,
        settings: folder.join("server.toml"),
        running: Vec::new(),
    };
    processes.start("the directory", &["directory"])?;
    processes.start("universe 0", &["universe", "0"])?;
    processes.start("universe 1", &["universe", "1"])?;

    let [first, second] = [0, 1].map(|nth: usize| settings.universes[nth].address);
    let mut players = Players::default();
    players.join(first, half)?;
    players.join(second, half)?;
    let have_characters = |players: &[Player]| players.iter().all(|one| one.character().is_some());
    let took = players.until("everybody plays", 60, |_, _| {}, have_characters)?;
    println!("{count} players are in two star systems after {took:.1} s");
    // This one waits, because the first one has the universe.
    processes.start("the second process of universe 1", &["universe", "1"])?;

    println!("Everybody walks: {}", measure(&mut players, 8)?);
    println!("The ship: {}", players.cross(&settings)?);
    println!("After the flight: {}", measure(&mut players, 5)?);
    processes.all_run()?;

    let before = characters(&players);
    let returns: Vec<u32> = players.all.iter().map(|one| one.returns).collect();
    let on_second = |one: &Player| one.server == second;
    processes.kill("universe 1")?;
    let took = players.until(
        "the waiting process goes on",
        40,
        |_, _| {},
        |players| {
            let mut all = players
                .iter()
                .zip(&returns)
                .filter(|(one, _)| on_second(one));
            all.all(|(one, before)| one.returns > *before && one.character().is_some())
        },
    )?;
    println!("The process of universe 1 was killed. Its players play again after {took:.1} s");
    if characters(&players) != before {
        return Err("somebody has another character now".to_string());
    }
    let stayed = players.all.iter().zip(&returns);
    if stayed
        .filter(|(one, _)| !on_second(one))
        .any(|(one, before)| one.returns != *before)
    {
        return Err("a player of the other universe lost the connection too".to_string());
    }
    if players.all[..2].iter().any(|one| one.ship().is_none()) {
        return Err("the crew is not in its ship any more".to_string());
    }

    processes.kill("the directory")?;
    println!("Without the directory: {}", measure(&mut players, 7)?);
    processes.all_run()?;
    processes.start("the directory", &["directory"])?;
    println!("With it again: {}", measure(&mut players, 3)?);
    processes.all_run()?;
    if processes.stop()? {
        let world = Ports::new(&settings)?;
        println!("The recordings: {}", replay_all(&settings, &world)?);
    }
    let errors: Vec<_> = players.all.iter().flat_map(Player::errors).collect();
    match errors.is_empty() {
        true => Ok(()),
        false => Err(format!("wrong packets: {errors:?}")),
    }
}

fn main() -> ExitCode {
    let count = std::env::args().nth(1).and_then(|word| word.parse().ok());
    let folder = std::env::temp_dir().join(format!("kjk-server-{}", std::process::id()));
    let done = proof(&folder, count.unwrap_or(64));
    let _ = std::fs::remove_dir_all(&folder);
    match done {
        Ok(()) => {
            println!("The proof is complete.");
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!("The proof failed: {why}");
            ExitCode::FAILURE
        }
    }
}
