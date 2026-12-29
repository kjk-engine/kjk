//! A large battle between AI pilots, to measure how long a tick takes.
//!
//! The program `battle` in `examples` runs it. No probe group has it, because the time
//! depends on the computer and on what else runs there.

use std::collections::BTreeMap;
use std::time::Instant;

use collision::BoxWorld;
use sim::{Command, LevelCraft, Written};
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftPilot, CraftState, CraftSystems, Wing};

use crate::guns::{Fight, put_as};
use crate::{CELL, COURIER, Drive, TICKS_A_SECOND, length, level_on, vehicles};

/// How many ships a squad has.
const SQUAD: usize = 5;

/// How far apart two squads start, in metres.
const APART_M: f32 = 500.0;

/// How many squads start beside each other.
const COLUMNS: usize = 6;

/// How far apart the two sides start, in metres.
const BETWEEN_M: f32 = 2_500.0;

/// The seconds at the start that do not count. The two sides meet in them.
const START_S: u32 = 12;

/// How long the ticks of a battle took.
#[derive(Debug, Clone, Default)]
pub struct Battle {
    pub ships: usize,
    /// The whole ticks in milliseconds, by rising time. A tick includes the snapshot and
    /// its hash.
    pub ticks: Vec<f64>,
    /// The snapshots alone.
    pub snapshots: Vec<f64>,
    /// The hashes of the snapshots alone.
    pub hashes: Vec<f64>,
    /// The copies of the universe for a database. The game waits for them.
    pub copies: Vec<f64>,
    /// The commits that another thread makes of these copies, one for each second.
    pub commits: Vec<f64>,
    /// The bytes of a commit, on average.
    pub written: f64,
    /// The mean number of shots in the air, and of missiles.
    pub shots: f64,
    pub missiles: f64,
    /// How often a ship was out of action and got new points.
    pub repairs: usize,
    /// The hash of the last snapshot. Two builds with the same rules have the same one.
    pub hash: String,
}

/// The mean, the middle one and the slowest 1% of `times`, which are by rising time.
pub fn spread(times: &[f64]) -> [f64; 3] {
    let at = |share: f64| {
        let last = times.len().saturating_sub(1);
        times
            .get((last as f64 * share) as usize)
            .copied()
            .unwrap_or(0.0)
    };
    let mean = times.iter().sum::<f64>() / times.len().max(1) as f64;
    [mean, at(0.5), at(0.99)]
}

/// Where the ship `nth` of its side starts, from the middle of the battle, in metres.
fn start(nth: usize, side: f32) -> [f32; 3] {
    let (squad, place) = (nth / SQUAD, nth % SQUAD);
    let middle = (COLUMNS as f32 - 1.0) / 2.0;
    let row = (squad / COLUMNS) as f32;
    let column = (squad % COLUMNS) as f32 - middle;
    let step: f32 = [0.0, 1.0, -1.0, 2.0, -2.0][place];
    [
        side * (BETWEEN_M / 2.0 + row * APART_M + step.abs() * 40.0),
        column * APART_M + step * 40.0,
        (row - 1.0) * 200.0,
    ]
}

/// Puts `ships` couriers with all of their parts in two sides into the space of `fight`. The
/// middle of the battle is `ahead_m` metres in front of the player. The ships, each with its
/// systems.
pub(crate) fn line_up(
    fight: &mut Fight,
    ships: usize,
    ahead_m: f32,
) -> Result<Vec<(SimId, CraftSystems)>, String> {
    let mut crafts: Vec<(SimId, CraftSystems)> = Vec::new();
    // The friends of the player fight against the player's enemies.
    for (side, party) in [(-1.0, true), (1.0, false)] {
        let count = ships / 2 + if side < 0.0 { ships % 2 } else { 0 };
        let mut leader = None;
        for nth in 0..count {
            if nth % SQUAD == 0 {
                leader = None;
            }
            let wing = leader.map(|leader| Wing {
                leader,
                slot: (nth % SQUAD) as u8,
                formation: InternId::of("kjk.vehicles:formation/arrowhead"),
            });
            let pilot = CraftPilot {
                wing,
                party,
                ..CraftPilot::new(
                    InternId::of("kjk.vehicles:pilot/regular"),
                    factions::HOSTILE_1,
                )
            };
            let yaw = if side < 0.0 { 0.0 } else { 180.0 };
            let way = (yaw, [-side * 100.0, 0.0, 0.0]);
            let mut whole = CraftSystems::default();
            let change = |craft: &mut CraftState| {
                craft.pilot = Some(pilot);
                whole = craft.systems.clone().unwrap_or_else(CraftSystems::default);
            };
            let [x, y, z] = start(nth, side);
            let at = [x + ahead_m, y, z];
            let id = put_as(&mut fight.drive, COURIER, at, way, change)?;
            leader = leader.or(Some(id));
            crafts.push((id, whole));
        }
    }
    Ok(crafts)
}

/// `crafts` stand in empty space for `seconds`, and nobody flies them. How many crafts there are, and
/// how far the one went that went the farthest, in metres. Crafts that touch push each other away.
pub fn drift(crafts: Vec<LevelCraft>, seconds: u32) -> Result<(usize, f32), String> {
    let level = level_on(BoxWorld::new(), vehicles()?)?.with_crafts(crafts);
    let mut drive = Drive::in_level(level, true)?;
    let places = |drive: &mut Drive| -> Result<BTreeMap<SimId, [f64; 3]>, String> {
        let crafts = drive.snapshot()?.crafts;
        let bodies = (crafts.iter())
            .filter_map(|(id, craft)| Some((*id, craft.body.as_ref()?.body.pos.metres())));
        Ok(bodies.collect())
    };
    drive.step(Command::default(), None);
    let before = places(&mut drive)?;
    for _ in 0..u64::from(seconds) * TICKS_A_SECOND {
        drive.step(Command::default(), None);
    }
    let after = places(&mut drive)?;
    let mut farthest = 0.0_f32;
    for (id, from) in &before {
        let to = after.get(id).ok_or("a craft is gone")?;
        let way = [0, 1, 2].map(|axis| (to[axis] - from[axis]) as f32);
        farthest = farthest.max(length(way));
    }
    Ok((before.len(), farthest))
}

/// `ships` couriers fight for `seconds` around the player. A ship that is out of action gets
/// all its points back within a second, so the battle stays as large as it is. With `full` so many
/// of them have full detail, and without it as many as the rule `vehicles.detail.crafts` says.
pub fn run(ships: usize, seconds: u32, full: Option<i32>) -> Result<Battle, String> {
    let mut fight = Fight::new()?;
    if let Some(full) = full {
        (fight.drive).change_rules(|rules| rules.vehicles.detail.crafts = full)?;
    }
    let catalog = std::sync::Arc::clone(fight.drive.level.vehicles());
    let courier = InternId::of(COURIER);
    let vehicle = catalog.vehicle(courier).ok_or("there is no courier")?;
    let crafts = line_up(&mut fight, ships, 0.0)?;
    let mut battle = Battle {
        ships,
        ..Battle::default()
    };
    let begin = u64::from(START_S) * TICKS_A_SECOND;
    let end = begin + u64::from(seconds) * TICKS_A_SECOND;
    let mut looks = 0;
    let mut database = Written::default();
    for tick in 0..end {
        let before = Instant::now();
        let step = fight.drive.step(Command::default(), None);
        let took = before.elapsed().as_secs_f64() * 1_000.0;
        if tick % TICKS_A_SECOND == 0 {
            let now = step.snapshots.get(&CELL).ok_or("the cell is gone")?;
            for (id, whole) in &crafts {
                let craft = now.crafts.iter().find(|(own, _)| own == id);
                let systems = craft.and_then(|(_, craft)| craft.systems.as_ref());
                if systems.is_none_or(|systems| !vehicle.is_disabled(Some(systems))) {
                    continue;
                }
                battle.repairs += 1;
                let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
                (cell.sim_mut()).change_craft(*id, |craft| craft.systems = Some(whole.clone()));
            }
        }
        if tick < begin {
            continue;
        }
        if tick % TICKS_A_SECOND == 0 {
            let before = Instant::now();
            let copy = fight.drive.universe.checkpoint();
            let copied = Instant::now();
            let head = copy.finish();
            let (changes, now) = head.changes(&database);
            database = now;
            battle
                .copies
                .push((copied - before).as_secs_f64() * 1_000.0);
            (battle.commits).push(copied.elapsed().as_secs_f64() * 1_000.0);
            let values = changes.iter().filter_map(|(_, value)| value.as_ref());
            battle.written += values.map(|value| value.len() as f64).sum::<f64>();
        }
        battle.ticks.push(took);
        if tick % 10 == 0 {
            let before = Instant::now();
            let snapshot = fight.drive.snapshot()?;
            let made = Instant::now();
            std::hint::black_box(snapshot.hash());
            let hashed = made.elapsed();
            (battle.snapshots).push((made - before).as_secs_f64() * 1_000.0);
            battle.hashes.push(hashed.as_secs_f64() * 1_000.0);
            battle.shots += snapshot.shots.len() as f64;
            let missiles = snapshot.crafts.iter();
            battle.missiles += missiles
                .filter(|(_, craft)| craft.missile.is_some())
                .count() as f64;
            looks += 1;
        }
    }
    battle.hash = fight.drive.snapshot()?.hash().short();
    let looks = f64::from(looks.max(1));
    (battle.shots, battle.missiles) = (battle.shots / looks, battle.missiles / looks);
    battle.written /= battle.commits.len().max(1) as f64;
    for times in [
        &mut battle.ticks,
        &mut battle.snapshots,
        &mut battle.hashes,
        &mut battle.copies,
        &mut battle.commits,
    ] {
        times.sort_by(f64::total_cmp);
    }
    Ok(battle)
}
