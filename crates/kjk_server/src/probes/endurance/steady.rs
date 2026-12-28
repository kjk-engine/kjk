//! A long run of a server that nobody harms. It shows whether the server stays as it is.
//!
//! The players do the same as in the check whose processes are killed. Here all processes have to
//! run until the end. The check measures their memory every ten seconds. It replays all of their
//! recordings while the server goes on, so each tick of the server is done a second time and has
//! to end with the same hash. At the end it counts the ships, the characters and the credits.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use net::NetTime;
use sim::SimRng;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use universe_host::recorder::recordings;

use super::super::{Player, Players, Processes, Role, settings};
use super::{Bank, Cast, Count, Fate, Plan, UNIVERSES, begin, missing, text};
use crate::run::Say;
use crate::{Settings, replay};

/// So many recordings of each universe are kept. That is an hour, in case the replays are slower
/// than the server for a while.
const KEPT: u16 = 60;
/// The time between two looks at the memory.
const LOOKS_EVERY: Duration = Duration::from_secs(10);
/// The time between two messages about how it goes.
const SAYS_EVERY: Duration = Duration::from_secs(600);
/// A player who does not play the own character for so long is lost.
const LOST_US: u64 = 90_000_000;

/// The memory is judged only when a run lasts at least so long. In a shorter one it still grows
/// because the players see new places.
const JUDGED: Duration = Duration::from_secs(3_600);
/// The memory of a process stays level when its middle value in the last quarter of the run is
/// at most this share larger than in the second quarter, and [`MOST_MIB`] more.
const MOST_SHARE: f64 = 0.05;
const MOST_MIB: f64 = 16.0;

/// The memory of one process, in MiB, by rising time.
struct Used {
    role: Role,
    process: Pid,
    all: Vec<f64>,
}

impl Used {
    /// The middle values of the second and of the last quarter.
    fn quarters(&self) -> [f64; 2] {
        let quarter = self.all.len() / 4;
        [
            middle(&self.all[quarter..2 * quarter]),
            middle(&self.all[3 * quarter..]),
        ]
    }

    fn is_level(&self) -> bool {
        let [before, after] = self.quarters();
        after <= before * (1.0 + MOST_SHARE) + MOST_MIB
    }
}

fn middle(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

/// Looks at the memory of the processes again and again.
struct Watch {
    system: System,
    used: Vec<Used>,
}

impl Watch {
    fn of(processes: &Processes) -> Self {
        let used = processes.ids().into_iter().map(|(role, id)| Used {
            role,
            process: Pid::from_u32(id),
            all: Vec::new(),
        });
        Self {
            system: System::new(),
            used: used.collect(),
        }
    }

    fn look(&mut self) -> Result<(), String> {
        let all: Vec<Pid> = self.used.iter().map(|one| one.process).collect();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&all),
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        for one in &mut self.used {
            let process = self.system.process(one.process);
            let process = process.ok_or_else(|| format!("{} is gone", one.role))?;
            one.all.push(process.memory() as f64 / 1_048_576.0);
        }
        Ok(())
    }

    fn now(&self) -> String {
        let all = self.used.iter().map(|one| {
            let now = one.all.last().copied().unwrap_or(0.0);
            format!("{} {now:.0} MiB", one.role)
        });
        all.collect::<Vec<_>>().join(", ")
    }
}

/// The settings of the check with more recordings.
fn with_recordings(folder: &Path, seats: u8) -> Result<Settings, String> {
    settings(folder, seats)?;
    let file = folder.join("server.toml");
    let text = std::fs::read_to_string(&file).map_err(super::text)?;
    let few = "recordings = 5\n";
    if !text.contains(few) {
        return Err("the settings of the check have no recordings".to_string());
    }
    let text = text.replace(few, &format!("recordings = {KEPT}\n"));
    std::fs::write(&file, text).map_err(super::text)?;
    Settings::read(&file)
}

/// Replays each recording as soon as it is there, until `is_over`. The answer is how many
/// recordings and ticks it did.
fn replay_all(settings: &Settings, is_over: &AtomicBool) -> Result<(usize, usize), String> {
    let world = Bank::new(settings)?;
    let mut done = BTreeSet::new();
    let mut ticks = 0;
    loop {
        // The server writes nothing any more when it is over, so this turn finds the last ones.
        let is_last = is_over.load(Ordering::Relaxed);
        for nth in UNIVERSES {
            let folder = replay::folder(settings, nth);
            if !folder.exists() {
                continue;
            }
            for file in recordings(&folder).map_err(text)? {
                if done.insert(file.clone()) {
                    let same = replay::whole(&world, nth, &file);
                    ticks += same.map_err(|why| format!("{}: {why}", file.display()))?;
                }
            }
        }
        if is_last {
            return Ok((done.len(), ticks));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn start(processes: &mut Processes) -> Result<(), String> {
    for role in Fate::roles() {
        processes.start(role)?;
    }
    Ok(())
}

fn stop(processes: &mut Processes) -> Result<(), String> {
    if !processes.stop_all()? {
        processes.kill_all()?;
    }
    Ok(())
}

/// The check. The answer says what happened in it.
pub fn stays_level(plan: &Plan, say: Say<'_>) -> Result<String, String> {
    let count = plan.crowd()?;
    let settings = with_recordings(&plan.folder, plan.players)?;
    let world = Bank::new(&settings)?;
    let mut random = SimRng::new(plan.seed, 0);
    let program = std::env::current_exe().map_err(text)?;
    let processes = Processes::new(program, plan.folder.join("server.toml"));
    let mut processes = processes.with_logs(plan.folder.join("logs"))?;
    let mut players = Players::default();
    let mut cast = Cast::new(&settings, count);

    start(&mut processes)?;
    for universe in &settings.universes {
        players.join(universe.address, count / 2)?;
    }
    begin(&mut players, &mut cast)?;
    stop(&mut processes)?;
    let first = Count::at_start(&settings, &world, plan)?;
    start(&mut processes)?;

    let begun = Instant::now();
    let is_over = AtomicBool::new(false);
    let mut watch = Watch::of(&processes);
    let (played, replayed) = std::thread::scope(|scope| {
        let replays = scope.spawn(|| replay_all(&settings, &is_over));
        let mut said_at = Instant::now();
        let mut played = Ok(());
        while played.is_ok() && begun.elapsed() < plan.lasts && !replays.is_finished() {
            let time = LOOKS_EVERY.min(plan.lasts.saturating_sub(begun.elapsed()));
            played = play(&mut players, &mut cast, &mut random, time)
                .and_then(|()| processes.all_run())
                .and_then(|()| watch.look());
            if said_at.elapsed() > SAYS_EVERY {
                said_at = Instant::now();
                say(&format!(
                    "after {} s: {}",
                    begun.elapsed().as_secs(),
                    watch.now()
                ));
            }
        }
        let stopped = stop(&mut processes);
        is_over.store(true, Ordering::Relaxed);
        let replayed = replays.join();
        let replayed = replayed.map_err(|_| "a replay panicked".to_string());
        (played.and(stopped), replayed.and_then(|done| done))
    });
    let (files, ticks) = replayed?;
    played?;
    let last = Count::of(&settings, &world)?;
    let wrong = last.compare(&first);
    if !wrong.is_empty() {
        return Err(wrong.join("\n"));
    }
    if last.purses == first.purses {
        return Err("nobody paid anybody".to_string());
    }
    let errors: Vec<_> = players.all.iter().flat_map(Player::errors).collect();
    if !errors.is_empty() {
        return Err(format!("wrong packets: {errors:?}"));
    }
    let memory = judge(&watch, begun.elapsed())?;
    let moves: u32 = players.all.iter().map(|one| one.moves).sum();
    Ok(format!(
        "{count} players for {} s. Everything is there once. {files} recordings with {ticks} ticks replay with the same hashes. The players moved to the other universe {moves} times. {memory}",
        begun.elapsed().as_secs(),
    ))
}

/// The players play for `time`. It is an error when one of them is lost.
fn play(
    players: &mut Players,
    cast: &mut Cast,
    random: &mut SimRng,
    time: Duration,
) -> Result<(), String> {
    let begun = Instant::now();
    players.until(
        "the players have played",
        time.as_secs() + 60,
        |all, now| {
            cast.walk(all, now);
            cast.fly(all, now);
            cast.pay(all, now, random);
            cast.note_who_plays(all, now);
        },
        |_| begun.elapsed() >= time,
    )?;
    let now = players.now();
    let is_lost = |at: &NetTime| now.since(*at) > LOST_US;
    match cast.played_at.iter().any(is_lost) {
        true => Err(format!(
            "a player is lost. {}",
            missing(&players.all, &cast.characters, now)
        )),
        false => Ok(()),
    }
}

/// Whether the memory of all processes stays level.
fn judge(watch: &Watch, lasted: Duration) -> Result<String, String> {
    let all = watch.used.iter().map(|one| {
        let [before, after] = one.quarters();
        format!("{} {before:.0} and {after:.0} MiB", one.role)
    });
    let all = all.collect::<Vec<_>>().join(", ");
    let told = format!("The memory in the second and in the last quarter: {all}");
    match watch.used.iter().all(Used::is_level) {
        _ if lasted < JUDGED => Ok(format!(
            "{told}. It was not judged, because the run was shorter than an hour"
        )),
        true => Ok(told),
        false => Err(format!("The memory does not stay level. {told}")),
    }
}
