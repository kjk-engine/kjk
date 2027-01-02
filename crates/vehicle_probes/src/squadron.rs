//! The proof of the cells of open space in a session. Six players fly in one star
//! system over bad connections. They part in three pairs, meet again, and part in
//! two groups of three. The cells part and meet with them, and no player sees a
//! ship jump.
//!
//! The players know only what their computers were sent. [`Rig`] compares every
//! snapshot that their computers rebuild with the host's own world, and it repeats
//! the whole recording.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::BoxWorld;
use net::netem::Conditions;
use net::probes::Probes;
use net::session::cells_msg::CellPlace;
use net::session::probes::conditions;
use net::session::server::CellAbout;
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::probe::{Checks, check};
use sim::{Command, Seat, Snapshot, TickInput};
use sim_core::universe::CellFrame;
use sim_core::{CellId, SimId};
use sim_world::craft::{CraftBody, vehicle_buttons};
use universe_host::host::{CellChange, Cells, Used};
use universe_host::probes::rig::{Begun, Rig};

use crate::docks::level_of;
use crate::guns::{WHOLE, put};
use crate::{CELL as SPACE, COURIER, Drive, ahead, holding, length, soles, turning, vehicles};

const PLAYERS: u8 = 6;

/// One frame of the players' games, in seconds.
const FRAME_S: f64 = 0.008;

/// The most cells that the host steps: one for each pair, and as many that end.
const MOST_CELLS: u16 = 6;

/// The bad connection: 250 ms there and back, and 5% of the packets are lost.
fn line() -> Conditions {
    conditions(125, 15, 5, 1)
}

/// The host's own cells. There is only open space, which the universe parts by
/// itself.
struct OneSystem;

impl Cells for OneSystem {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        (cell == SPACE).then_some(CellAbout {
            place: CellPlace::Space { like: None },
            level: None,
        })
    }

    fn choose(
        &mut self,
        _: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        // The host does not ask about cells that it does not have to run.
        debug_assert!(used.is_empty() && active.is_empty(), "{used:?} {active:?}");
        Vec::new()
    }

    fn failed(&mut self, _: CellId, _: &str) {}
}

/// Where a ship is in the universe, in metres, and how fast it is.
#[derive(Debug, Clone, Copy)]
struct Seen {
    tick: u64,
    at: [f64; 3],
    vel: [f64; 3],
    /// Whether the player's computer has the ship as the host has it, and not a rounded place.
    is_exact: bool,
}

fn seen(frame: &CellFrame, craft: &CraftBody, tick: u64, is_exact: bool) -> Seen {
    let at = frame.rot.turn(craft.body.pos.metres());
    Seen {
        tick,
        at: std::array::from_fn(|axis| at[axis] + frame.origin_mm[axis] as f64 / 1_000.0),
        vel: frame.rot.turn(craft.body.vel.map(f64::from)),
        is_exact,
    }
}

/// What was measured on the players' computers.
#[derive(Debug, Default)]
struct Watched {
    /// The ships as each player saw them last.
    last: BTreeMap<(u8, SimId), Seen>,
    /// The most that a ship was beside the place where its velocity had taken it
    /// since the snapshot before, in metres.
    jump_m: f64,
    /// The same of the ships that a player only sees: the most, the sum, and how many times.
    /// Each new place corrects where the player's computer has such a ship.
    seen_jump_m: f64,
    seen_jumps_m: f64,
    seen_jumps: u32,
    /// The longest time for which a player got nothing new of the own ship, in
    /// ticks.
    gap: u64,
    /// The same in the two seconds after the player went into another cell.
    gap_after: u64,
    /// How often a player went into a cell that the player's computer did not
    /// have.
    too_early: u32,
    changes: u32,
    changed_at: BTreeMap<u8, u64>,
    homes: BTreeMap<u8, CellId>,
}

struct Squadron {
    rig: Rig,
    ships: Vec<SimId>,
    /// Where each ship was at the start.
    from: Vec<[f64; 3]>,
    watched: Watched,
}

impl Squadron {
    /// Six ships that stand around one point in space, with a player in each.
    fn gather() -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let space = level_of("void", BoxWorld::new(), &catalog);
        let mut drive = Drive::with_seats(space.clone(), true, PLAYERS)?;
        drive
            .universe
            .set_mode(sim::UniverseMode::MultiCell {
                max_active_cells: MOST_CELLS,
            })
            .map_err(|error| error.to_string())?;
        drive.universe.set_space_lives(true);
        // The recording has to begin with it.
        drive.universe.set_portals_wait(true);
        let mut ships = Vec::new();
        for seat in 0..PLAYERS {
            ships.push(board(&mut drive, Seat(seat), 60.0 * f32::from(seat))?);
        }
        let frame = drive.universe.frames()[&SPACE];
        let from = (ships.iter())
            .map(|ship| {
                let craft = drive.universe.craft(*ship).and_then(|craft| craft.body);
                Ok(seen(&frame, &craft.ok_or("a ship has no body")?, 0, true).at)
            })
            .collect::<Result<_, String>>()?;
        let levels = [(SPACE, space)].into();
        let mut rig = Rig::begin(Begun {
            seats: PLAYERS,
            link: line(),
            universe: drive.universe,
            levels,
            cells: Box::new(OneSystem),
            added: AddedInterest::default(),
        });
        // It checks a session that keeps its one cell.
        rig.mirror = None;
        rig.gather(usize::from(PLAYERS));
        Ok(Self {
            rig,
            ships,
            from,
            watched: Watched::default(),
        })
    }

    /// The cells that the players' computers have, each with its newest snapshot. The first one is
    /// what the player is shown, and the second one is what the host sent.
    fn has(&self, player: u8) -> Vec<(CellFrame, [Arc<Snapshot>; 2])> {
        let client = &self.rig.guests[usize::from(player)].client;
        if !client.switched {
            let newest = client.newest_classic().cloned();
            return newest
                .map(Arc::new)
                .map(|snapshot| (CellFrame::root(SPACE), [snapshot.clone(), snapshot]))
                .into_iter()
                .collect();
        }
        (client.cells.cells.values())
            .filter_map(|cell| cell.ring.newest())
            .map(|made| (made.frame, [&made.shown, &made.snapshot].map(Arc::clone)))
            .collect()
    }

    /// Every ship as a player's computer has it. When two cells have it, the newer
    /// snapshot counts.
    fn sees(&self, player: u8) -> BTreeMap<SimId, (Seen, CraftBody)> {
        let mut all: BTreeMap<SimId, (Seen, CraftBody)> = BTreeMap::new();
        for (frame, [snapshot, sent]) in self.has(player) {
            for ((id, craft), (_, sent)) in snapshot.crafts.iter().zip(&sent.crafts) {
                let Some(body) = craft.body else { continue };
                let new = seen(&frame, &body, snapshot.tick, craft.body == sent.body);
                if all.get(id).is_none_or(|(old, _)| old.tick < new.tick) {
                    all.insert(*id, (new, body));
                }
            }
        }
        all
    }

    /// The cells in which the players are.
    fn homes(&self) -> BTreeSet<CellId> {
        let homes = (0..PLAYERS).filter_map(|seat| self.rig.home(seat));
        homes.collect()
    }

    /// One frame of everybody's game.
    fn frame(&mut self, goals: &[[f64; 3]]) {
        for seat in 0..PLAYERS {
            let own = self.sees(seat).remove(&self.ships[usize::from(seat)]);
            let command = own.map_or_else(Command::default, |(seen, body)| {
                fly_to(&seen, &body, goals[usize::from(seat)])
            });
            self.rig.guests[usize::from(seat)].steers = Some(command);
        }
        let before: Vec<Vec<CellId>> = (0..PLAYERS)
            .map(|seat| {
                let views = self.rig.cells_of(seat).into_iter();
                views
                    .filter(|view| view.live)
                    .map(|view| view.cell)
                    .collect()
            })
            .collect();
        self.rig.run(FRAME_S);
        self.watch(&before);
    }

    fn watch(&mut self, before: &[Vec<CellId>]) {
        let now = self.rig.host.tick();
        for seat in 0..PLAYERS {
            let home = self.rig.home(seat);
            if let Some(home) = home
                && let Some(was) = self.watched.homes.insert(seat, home)
                && was != home
            {
                self.watched.changes += 1;
                self.watched.changed_at.insert(seat, now);
                let had = before[usize::from(seat)].contains(&home);
                self.watched.too_early += u32::from(!had);
            }
            let own = self.ships[usize::from(seat)];
            for (ship, (new, _)) in self.sees(seat) {
                let old = self.watched.last.get(&(seat, ship)).copied();
                if old.is_some_and(|old| old.tick >= new.tick) {
                    continue;
                }
                self.watched.last.insert((seat, ship), new);
                let Some(old) = old else { continue };
                let seconds = (new.tick - old.tick) as f64 * FRAME_S;
                // The velocity in between is unknown after many lost packets.
                if seconds < 0.2 {
                    let beside = |axis: usize| {
                        let flown = 0.5 * (old.vel[axis] + new.vel[axis]) * seconds;
                        (new.at[axis] - old.at[axis] - flown).powi(2)
                    };
                    let jump = (0..3).map(beside).sum::<f64>().sqrt();
                    let watched = &mut self.watched;
                    if old.is_exact && new.is_exact {
                        watched.jump_m = watched.jump_m.max(jump);
                    } else {
                        watched.seen_jump_m = watched.seen_jump_m.max(jump);
                        watched.seen_jumps_m += jump;
                        watched.seen_jumps += 1;
                    }
                }
            }
            let Some(last) = self.watched.last.get(&(seat, own)) else {
                continue;
            };
            let gap = now.saturating_sub(last.tick);
            self.watched.gap = self.watched.gap.max(gap);
            let changed = self.watched.changed_at.get(&seat);
            if changed.is_some_and(|at| now - at < 250) {
                self.watched.gap_after = self.watched.gap_after.max(gap);
            }
        }
    }

    /// Everybody flies to the own goal until the players are in `cells` cells. The
    /// answer is how many seconds that took.
    fn until(&mut self, what: &str, goals: &[[f64; 3]], cells: usize) -> Result<f64, String> {
        let most = 200.0;
        let mut seconds = 0.0;
        while seconds < most {
            if self.homes().len() == cells {
                return Ok(seconds);
            }
            self.frame(goals);
            seconds += FRAME_S;
        }
        Err(format!(
            "{what} took more than {most:.0} s. The players are in {:?}, and wrong: {:?}",
            self.homes(),
            self.rig.faults()
        ))
    }

    /// The goals of groups that fly away in different directions. `group` says to
    /// which one a player belongs, of `count`.
    fn away(&self, count: u8, group: impl Fn(u8) -> u8) -> Vec<[f64; 3]> {
        (0..PLAYERS)
            .zip(&self.from)
            .map(|(seat, from)| {
                let turn = 360.0 * f32::from(group(seat)) / f32::from(count);
                let way = vehicle_api::turned([turn, 0.0, 0.0]).turn([100_000.0, 0.0, 0.0]);
                std::array::from_fn(|axis| from[axis] + way[axis])
            })
            .collect()
    }
}

/// Puts a courier around the player `seat`, who sits down and flies out of the
/// others' way.
pub fn board(drive: &mut Drive, seat: Seat, yaw: f32) -> Result<SimId, String> {
    let snapshot = drive.snapshot()?;
    let state = (snapshot.body(seat)).and_then(|body| body.player);
    let from = soles(&state.ok_or("a player is gone")?);
    let to_seat = vehicle_api::turned([yaw, 0.0, 0.0]).turn_f32([6.5, 0.6, -0.4]);
    let at = std::array::from_fn(|axis| from[axis] - to_seat[axis]);
    let ship = put(drive, COURIER, at, (yaw, [0.0; 3]), (WHOLE, None))?;
    let mut input = TickInput::default();
    let vehicle = ship;
    input.act(seat, Action::EnterSeat { vehicle, seat: 0 });
    drive.tick(&input);
    let mut fly = TickInput::default();
    fly.insert(seat, ahead(1.0));
    for _ in 0..3 * crate::TICKS_A_SECOND {
        drive.tick(&fly);
    }
    for _ in 0..6 * crate::TICKS_A_SECOND {
        drive.tick(&TickInput::default());
    }
    let cell = drive.universe.seat_cell(seat).ok_or("a player is gone")?;
    let sits = drive.universe.craft(ship).and_then(|craft| craft.seats);
    let is_in = sits.is_some_and(|seats| seats.0[0].occupant.is_some());
    (is_in && cell == SPACE)
        .then_some(ship)
        .ok_or(format!("{seat:?} has no seat"))
}

/// Turns the ship to `goal` and flies there as fast as it can. The ships are level,
/// so only the direction to the left or right counts.
fn fly_to(own: &Seen, body: &CraftBody, goal: [f64; 3]) -> Command {
    let way = std::array::from_fn(|axis| (goal[axis] - own.at[axis]) as f32);
    let side = body.body.rot.inverse().turn_f32(way);
    let left = side[1].atan2(side[0]).to_degrees();
    let turn = (left / 40.0).clamp(-1.0, 1.0);
    let far = length(way);
    let command = match left.abs() < 10.0 && far > 1_500.0 {
        true => holding(ahead(1.0), vehicle_buttons::BOOST),
        false => Command::default(),
    };
    turning(command, [0.0, turn, 0.0])
}

fn plays() -> Result<String, String> {
    let mut all = Squadron::gather()?;
    let mut said = Vec::new();
    let pairs = all.away(3, |seat| seat / 2);
    let took = all.until("parting in pairs", &pairs, 3)?;
    said.push(format!("three pairs had a cell each after {took:.0} s"));
    for _ in 0..500 {
        all.frame(&pairs);
    }
    let home = all.from.clone();
    let took = all.until("meeting", &home, 1)?;
    said.push(format!("all were in one cell again after {took:.0} s"));
    for _ in 0..500 {
        all.frame(&home);
    }
    let threes = all.away(2, |seat| seat % 2);
    let took = all.until("parting in threes", &threes, 2)?;
    said.push(format!("two groups of three after {took:.0} s"));
    for _ in 0..1_500 {
        all.frame(&threes);
    }

    let seconds = all.rig.host.tick() as f64 * FRAME_S;
    let sent: Vec<f64> = (0..PLAYERS)
        .filter_map(|seat| all.rig.connection(seat))
        .map(|view| view.link.bytes_sent as f64 / 1_000.0 / seconds)
        .collect();
    // The host sends differences to a keyframe before the player's computer has it.
    // When the keyframe is lost, the computer drops them.
    let dropped: u32 = (all.rig.guests.iter_mut())
        .filter_map(|guest| guest.client.cells.errors.remove("no baseline"))
        .sum();
    let watched = &all.watched;
    said.push(format!(
        "{} changes of cell, {} of them before the player's computer had the cell",
        watched.changes, watched.too_early
    ));
    let seen_jump_m = watched.seen_jumps_m / f64::from(watched.seen_jumps.max(1));
    said.push(format!(
        "no exact ship was more than {:.1} mm beside its way on a screen. A ship that the player only sees was {:.1} mm beside it on average and {:.2} m at most, in {} snapshots. The own ship was at most {} ms old, and {} ms after a change",
        watched.jump_m * 1_000.0,
        seen_jump_m * 1_000.0,
        watched.seen_jump_m,
        watched.seen_jumps,
        watched.gap * 8,
        watched.gap_after * 8
    ));
    said.push(format!(
        "{sent:.0?} KB/s to the players, who dropped {dropped} snapshots because a keyframe was lost"
    ));
    said.push(all.rig.times());
    // The rooms inside of the ships are no open space.
    let host = &all.rig.host;
    let is_space = |cell: &&CellId| !host.rooms().contains_key(cell);
    let runs = host.active().iter().filter(is_space).count();
    let fine = watched.jump_m < 0.05
        && seen_jump_m < 0.05
        && watched.seen_jump_m < 10.0
        && watched.too_early == 0
        && watched.changes >= 11
        && watched.gap_after <= watched.gap
        && runs == 2;
    said.push(format!("{runs} cells of open space at the end"));
    let mut probes = Probes::default();
    all.rig
        .end(&mut probes, "six pilots", "", fine, &said.join(". "));
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

/// The probe group `six pilots`.
pub fn probes() -> Checks {
    vec![(
        "six players part, meet and part again with 250 ms of delay",
        plays(),
    )]
}
