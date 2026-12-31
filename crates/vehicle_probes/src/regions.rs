//! Checks of the cells of open space: two groups of ships that part get a cell
//! each, and one cell again when they meet. Nothing on a screen moves.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::BoxWorld;
use sim::action::{Action, HostOrder};
use sim::interest::{AddedInterest, Doors};
use sim::probe::{Checks, check};
use sim::{
    Command, FIRST_OWN_CELL, Seat, StepReason, THROUGH_SPACE, TickInput, Universe, UniverseHead,
    UniverseLoadPolicy, UniverseRecording, UniverseStep, WorldConfig, buttons, is_inside,
};
use sim_core::universe::FrameMotion;
use sim_core::{SimId, SnapshotHash};
use sim_world::craft::{CraftBody, vehicle_buttons};

use crate::alone::sits_in;
use crate::docks::{ABOARD, STATION, frame_of, level_at, level_of};
use crate::far_ships::{secrets, snapshots};
use crate::guns::{WHOLE, put, put_as};
use crate::rooms::drive_in;
use crate::{
    CELL as SPACE, COURIER, Drive, TICK_MS, TICKS_A_SECOND, ahead, holding, soles, turning,
    vehicles,
};

const FIRST: Seat = Seat(0);
const SECOND: Seat = Seat(1);

/// The numbers of `data/rules/space.toml`, in metres.
const MEETS_M: f64 = 10_000.0;
const PARTS_M: f64 = 20_000.0;
/// The same for a ship as big as a station.
const BIG_MEETS_M: f64 = 40_000.0;
const BIG_PARTS_M: f64 = 50_000.0;

/// Two players who fly a courier each, in open space.
struct Pair {
    drive: Drive,
    ships: [SimId; 2],
    /// How many cells of open space there were in each tick, when that changed.
    cells: Vec<usize>,
    /// Who went into another cell, for each tick in which somebody did.
    went: Vec<Vec<SimId>>,
    before: BTreeMap<SimId, [f64; 3]>,
    /// The worst difference between the way that a ship made in a tick and its
    /// velocity, in metres.
    worst_jump: f64,
    recording: Option<UniverseRecording>,
    backwards: bool,
}

/// Flies ahead as fast as the ship can.
fn away() -> Command {
    holding(ahead(1.0), vehicle_buttons::BOOST)
}

/// The place of a ship in the universe, in metres.
fn place(universe: &mut Universe, craft: SimId) -> Result<[f64; 3], String> {
    let body = body(universe, craft)?;
    let cell = universe.entity_cell(craft).ok_or("a ship is in no cell")?;
    let frame = (universe.frames().get(&cell)).ok_or("a cell has no frame")?;
    let at = frame.rot.turn(body.body.pos.metres());
    Ok(std::array::from_fn(|axis| {
        at[axis] + frame.origin_mm[axis] as f64 / 1_000.0
    }))
}

fn body(universe: &mut Universe, craft: SimId) -> Result<CraftBody, String> {
    let state = universe.craft(craft).ok_or("a ship is gone")?;
    state.body.ok_or("a ship has no body".into())
}

fn far(one: [f64; 3], other: [f64; 3]) -> f64 {
    (0..3)
        .map(|axis| (one[axis] - other[axis]).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// The way from one place to another.
fn way(from: [f64; 3], to: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| to[axis] - from[axis])
}

impl Pair {
    /// `lives` says whether the cells of open space part and meet. Without it
    /// both ships stay in one cell. That is what the others are compared with.
    fn new(lives: bool) -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let void = level_of("void", BoxWorld::new(), &catalog);
        let mut drive = Drive::with_seats(void, true, 2)?;
        drive.universe.set_space_lives(lives);
        let mut pair = Self {
            drive,
            ships: [SimId(u32::MAX); 2],
            cells: Vec::new(),
            went: Vec::new(),
            before: BTreeMap::new(),
            worst_jump: 0.0,
            recording: None,
            backwards: false,
        };
        // The second player gets in and flies out of the way first.
        pair.board(SECOND, 180.0)?;
        pair.fly([Command::default(), ahead(1.0)], 3.0)?;
        pair.board(FIRST, 0.0)?;
        pair.fly([Command::default(); 2], 1.0)?;
        pair.worst_jump = 0.0;
        Ok(pair)
    }

    /// Puts a courier around the player `seat` and lets the player sit down.
    fn board(&mut self, seat: Seat, yaw: f32) -> Result<(), String> {
        let cell = self.drive.universe.cell_mut(SPACE).ok_or("no cell")?;
        let snapshot = cell.snapshot();
        let state = (snapshot.body(seat))
            .and_then(|entity| entity.player)
            .ok_or("a player is gone")?;
        let turned = vehicle_api::turned([yaw, 0.0, 0.0]);
        // The pilot's seat is where the player stands.
        let to_seat = turned.turn_f32([6.5, 0.6, -0.4]);
        let at = soles(&state);
        let at = std::array::from_fn(|axis| at[axis] - to_seat[axis]);
        let ship = put(&mut self.drive, COURIER, at, (yaw, [0.0; 3]), (WHOLE, None))?;
        let mut input = TickInput::default();
        input.act(
            seat,
            Action::EnterSeat {
                vehicle: ship,
                seat: 0,
            },
        );
        self.tick(&input)?;
        self.ships[usize::from(seat.0)] = ship;
        self.seated(seat)
    }

    /// Whether the ship of `seat` knows the player, and the player the ship.
    fn seated(&mut self, seat: Seat) -> Result<(), String> {
        let ship = self.ships[usize::from(seat.0)];
        let universe = &mut self.drive.universe;
        let cell = universe.entity_cell(ship).ok_or("a ship is in no cell")?;
        if universe.seat_cell(seat) != Some(cell) {
            return Err(format!("{seat:?} is not in the cell of the ship, {cell:?}"));
        }
        let snapshot = universe.cell_mut(cell).ok_or("no cell")?.snapshot();
        let player = snapshot.body(seat).ok_or("a player is gone")?.id;
        let state = universe.craft(ship).ok_or("a ship is gone")?;
        let pilot = state.seats.and_then(|seats| seats.0[0].occupant);
        let on = universe.craft(player).and_then(|rider| rider.attached);
        if pilot == Some(player) && on.is_some_and(|on| on.parent == ship) {
            return Ok(());
        }
        Err(format!(
            "the pilot of {ship:?} is {pilot:?}, and {player:?} sits in {on:?}"
        ))
    }

    fn tick(&mut self, input: &TickInput) -> Result<UniverseStep, String> {
        let step = if self.backwards {
            self.drive.tick += 1;
            let tick = self.drive.tick;
            let reason = StepReason::Authority;
            (self.drive.universe).step_with_order(tick, input, TICK_MS, reason, true)
        } else {
            self.drive.tick(input)
        };
        if let Some(recording) = &mut self.recording {
            let tick = self.drive.tick;
            recording.push_tick(tick, TICK_MS, input.clone(), Vec::new(), &step);
        }
        // The rooms inside of the ships are no open space.
        let rooms = self.drive.universe.rooms();
        let space = (step.snapshots.keys())
            .filter(|cell| **cell == SPACE || cell.0 >= FIRST_OWN_CELL)
            .filter(|cell| !rooms.contains_key(cell))
            .count();
        if self.cells.last() != Some(&space) {
            self.cells.push(space);
        }
        let went: Vec<SimId> = (step.crossings.iter())
            .filter(|entry| entry.portal_id == THROUGH_SPACE)
            .map(|entry| entry.sim_id)
            .collect();
        if !went.is_empty() {
            self.went.push(went);
        }
        for ship in self.ships.into_iter().filter(|ship| ship.0 != u32::MAX) {
            let universe = &mut self.drive.universe;
            let (now, vel) = (place(universe, ship)?, body(universe, ship)?.body.vel);
            if let Some(before) = self.before.insert(ship, now) {
                let by = vel.map(|speed| f64::from(speed) * f64::from(TICK_MS) / 1_000.0);
                let jump = far(way(before, now), by);
                self.worst_jump = self.worst_jump.max(jump);
            }
        }
        Ok(step)
    }

    /// Both players do the same for `seconds`. The answer is the last hash.
    fn fly(&mut self, commands: [Command; 2], seconds: f32) -> Result<SnapshotHash, String> {
        let mut input = TickInput::default();
        input.insert(FIRST, commands[0]);
        input.insert(SECOND, commands[1]);
        let mut hash = SnapshotHash([0; 32]);
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            hash = self.tick(&input)?.universe_hash();
        }
        Ok(hash)
    }

    /// The host keeps the cell of `craft` active from now on, or not any longer.
    fn order(&mut self, craft: SimId, keeps: bool) -> Result<(), String> {
        let mut input = TickInput::default();
        let order = HostOrder::KeepActive { craft, keeps };
        input.act(FIRST, Action::Host(Box::new(order)));
        self.tick(&input).map(drop)
    }

    fn apart(&mut self) -> Result<f64, String> {
        let [one, other] = self.ships;
        let universe = &mut self.drive.universe;
        Ok(far(place(universe, one)?, place(universe, other)?))
    }

    /// Flies until the ships are nearer or further than `metres`.
    fn until(
        &mut self,
        commands: [Command; 2],
        is_there: impl Fn(f64) -> bool,
    ) -> Result<(), String> {
        for _ in 0..200 {
            if is_there(self.apart()?) {
                return Ok(());
            }
            self.fly(commands, 0.5)?;
        }
        Err(format!("the ships are {:.0} m apart", self.apart()?))
    }

    /// The two ships fly away from each other, turn round, meet and part again.
    /// Their guns fire all the time. `between` runs after each part.
    fn meets(&mut self, between: impl Fn(&mut Self) -> Result<(), String>) -> Result<(), String> {
        let firing = |command: Command| Command {
            buttons: command.buttons | buttons::ATTACK,
            ..command
        };
        let away = [firing(away()); 2];
        self.until(away, |far| far > PARTS_M + 500.0)?;
        between(self)?;
        self.fly(away, 12.0)?;
        between(self)?;
        // Half a turn to the left in 4 seconds.
        let back = Command::default();
        self.fly([turning(back, [0.0, 1.0, 0.0]); 2], 4.0)?;
        self.fly([Command::default(); 2], 1.0)?;
        self.until(away, |far| far < MEETS_M + 200.0)?;
        between(self)?;
        self.fly(away, 3.0)?;
        between(self)?;
        self.fly(away, 100.0)?;
        between(self)
    }

    fn all_shots(&mut self) -> Vec<(u64, SimId, u8)> {
        let universe = &mut self.drive.universe;
        let mut shots: Vec<(u64, SimId, u8)> = (universe.active_cell_ids().into_iter())
            .filter_map(|cell| Some(universe.cell_mut(cell)?.snapshot().shots))
            .flatten()
            .map(|shot| (shot.start_ms, shot.shooter, shot.gun))
            .collect();
        shots.sort_unstable();
        shots
    }

    /// The universe as it is after a save and a load.
    fn reload(&mut self) -> Result<(), String> {
        let head = self.drive.universe.to_head();
        let head = UniverseHead::decode(&head.encode()).map_err(|error| error.to_string())?;
        let level = self.drive.level.clone();
        self.drive.universe =
            Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
                .map_err(|error| error.to_string())?
                .universe;
        Ok(())
    }
}

/// The ships part, meet and part again. The same flight in one single cell is
/// the measure.
fn parts_and_meets() -> Result<String, String> {
    let mut lives = Pair::new(true)?;
    let mut still = Pair::new(false)?;
    let start = lives.cells.clone();
    lives.meets(|pair| {
        [FIRST, SECOND]
            .into_iter()
            .try_for_each(|seat| pair.seated(seat))
    })?;
    still.meets(|_| Ok(()))?;
    let mut off = 0.0f64;
    let mut speeds = Vec::new();
    for (own, other) in lives.ships.into_iter().zip(still.ships) {
        let here = place(&mut lives.drive.universe, own)?;
        let there = place(&mut still.drive.universe, other)?;
        off = off.max(far(here, there));
        speeds.push(
            body(&mut lives.drive.universe, own)?.body.vel
                == body(&mut still.drive.universe, other)?.body.vel,
        );
    }
    let shots = [lives.all_shots(), still.all_shots()];
    let is_right = start == [1]
        && lives.cells == [1, 2, 1, 2]
        && still.cells == [1]
        && lives.went.len() == 3
        && lives.went.iter().all(|went| went.len() == 2)
        && off < 0.001
        && lives.worst_jump < 0.001
        && speeds == [true; 2]
        && shots[0] == shots[1]
        && !shots[0].is_empty();
    check(
        is_right,
        format!(
            "the number of cells was {:?}, {:?} went into another cell each time. The ships end {:.3} mm from where they are in one single cell, with equal velocities {speeds:?} and {} and {} shots. No ship moved by more than {:.3} mm beside its velocity",
            lives.cells,
            lives.went.iter().map(Vec::len).collect::<Vec<_>>(),
            off * 1_000.0,
            shots[0].len(),
            shots[1].len(),
            lives.worst_jump * 1_000.0
        ),
    )
}

/// A game that is saved and loaded goes on in the same way, and so does one whose
/// cells step in another order. A recording repeats all of it.
fn repeats() -> Result<String, String> {
    let ends = |pair: &mut Pair| pair.fly([Command::default(); 2], 1.0);
    let mut plain = Pair::new(true)?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    plain.meets(|_| Ok(()))?;
    let hash = ends(&mut plain)?;

    let mut saved = Pair::new(true)?;
    saved.meets(Pair::reload)?;
    let loaded = ends(&mut saved)? == hash;

    let mut turned = Pair::new(true)?;
    turned.backwards = true;
    turned.meets(|_| Ok(()))?;
    let backwards = ends(&mut turned)? == hash;

    let recording = plain.recording.take().ok_or("there is no recording")?;
    let bytes = recording.encode();
    let level = plain.drive.level.clone();
    let replayed = UniverseRecording::decode(&bytes)
        .map_err(|error| error.to_string())?
        .replay(|_| level.clone());
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    check(
        loaded && backwards && replayed.is_ok(),
        format!(
            "equal after five loads {loaded}, with the cells in the other order {backwards}, in a recording of {} ticks {} {why}",
            recording.ticks.len(),
            replayed.is_ok()
        ),
    )
}

/// The player leaves an empty ship behind. Its cell is stored, and it is back
/// when the player comes near again.
fn sleeps_and_wakes() -> Result<String, String> {
    let mut pair = Pair::new(true)?;
    let first = |pair: &mut Pair| place(&mut pair.drive.universe, pair.ships[0]);
    let from = first(&mut pair)?.map(|metres| metres as f32);
    let at = [from[0] - 200.0, from[1], from[2]];
    let wreck = put(
        &mut pair.drive,
        STATION,
        at,
        (30.0, [0.0; 3]),
        (WHOLE, None),
    )?;
    let put_down = place(&mut pair.drive.universe, wreck)?;
    // The second player goes along, so that nobody stays with the station.
    let half_turn = turning(Command::default(), [0.0, 1.0, 0.0]);
    pair.fly([Command::default(), half_turn], 4.0)?;
    let left = |pair: &mut Pair| -> Result<f64, String> {
        let at = first(pair)?;
        Ok(far(at, put_down))
    };
    while left(&mut pair)? < BIG_PARTS_M + 500.0 {
        pair.fly([away(); 2], 1.0)?;
    }
    pair.fly([away(); 2], 12.0)?;
    let own = pair.drive.universe.entity_cell(wreck);
    let apart = pair.cells.clone();
    pair.fly([away(); 2], 12.0)?;
    let count = |pair: &Pair| {
        let stored = pair.drive.universe.stashed_cells().iter();
        let space = stored.filter(|(_, entry)| !is_inside(&entry.module_name));
        space.count()
    };
    let stored = count(&pair);
    let is_away = pair.drive.universe.entity_cell(wreck).is_none();
    pair.reload()?;
    pair.fly([half_turn; 2], 4.0)?;
    pair.fly([Command::default(); 2], 1.0)?;
    while left(&mut pair)? > BIG_MEETS_M - 500.0 {
        pair.fly([away(); 2], 1.0)?;
    }
    let back = place(&mut pair.drive.universe, wreck)?;
    let stored_now = count(&pair);
    let off = far(put_down, back);
    check(
        own.is_some_and(|cell| cell != SPACE)
            && apart.ends_with(&[2])
            && stored == 1
            && is_away
            && stored_now == 0
            && pair.cells.ends_with(&[2, 1])
            && off < 0.001,
        format!(
            "the station had the cell {own:?} for itself. {stored} cell was stored, and {stored_now} after the player came back. The station is {:.3} mm from where it was",
            off * 1_000.0
        ),
    )
}

/// The players leave two stations behind, and the host keeps the cell of one of them active. Then
/// the host lets it go, and later it wants it back. A replay does the same without the host.
fn host_keeps() -> Result<String, String> {
    let mut pair = Pair::new(true)?;
    let from = place(&mut pair.drive.universe, pair.ships[0])?.map(|metres| metres as f32);
    let mut station = |ahead_m: f32| {
        let at = [from[0] + ahead_m, from[1], from[2]];
        put(
            &mut pair.drive,
            STATION,
            at,
            (30.0, [0.0; 3]),
            (WHOLE, None),
        )
    };
    let (kept, other) = (station(-200.0)?, station(-BIG_PARTS_M as f32 - 2_000.0)?);
    pair.recording = Some(UniverseRecording::start(&mut pair.drive.universe));
    let half_turn = turning(Command::default(), [0.0, 1.0, 0.0]);
    pair.fly([Command::default(), half_turn], 4.0)?;
    pair.order(kept, true)?;
    let put_down = place(&mut pair.drive.universe, kept)?;
    loop {
        let at = place(&mut pair.drive.universe, pair.ships[0])?;
        if far(at, put_down) > BIG_PARTS_M + 500.0 {
            break;
        }
        pair.fly([away(); 2], 1.0)?;
    }
    let mut seen = Vec::new();
    let mut note = |pair: &mut Pair| {
        let universe = &pair.drive.universe;
        seen.push([kept, other].map(|ship| universe.entity_cell(ship).is_some()));
    };
    // The cells part after 10 seconds, and 10 seconds later the unused ones are stored.
    pair.fly([away(); 2], 24.0)?;
    note(&mut pair);
    let own = pair.drive.universe.entity_cell(kept);
    pair.reload()?;
    pair.fly([away(); 2], 12.0)?;
    note(&mut pair);
    pair.order(kept, false)?;
    pair.fly([away(); 2], 12.0)?;
    note(&mut pair);
    pair.order(kept, true)?;
    note(&mut pair);
    pair.fly([away(); 2], 12.0)?;
    note(&mut pair);
    let off = far(put_down, place(&mut pair.drive.universe, kept)?);
    let recording = pair.recording.take().ok_or("there is no recording")?;
    let level = pair.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|_| level.clone());
    let wanted = [true, true, false, true, true].map(|is_there| [is_there, false]);
    check(
        own.is_some_and(|cell| cell != SPACE) && seen == wanted && off < 0.001 && replayed.is_ok(),
        format!(
            "the kept station has the cell {own:?} for itself. Whether the cells of the two stations are active with the order, after a load, without it, right after a new one, and 12 seconds later: {seen:?}. The kept one is {:.3} mm from where it was, and a replay {:?}",
            off * 1_000.0,
            replayed.map(drop)
        ),
    )
}

/// A ship that is far from the origin gets it near.
fn moves_the_origin() -> Result<String, String> {
    let mut pair = Pair::new(true)?;
    let from = place(&mut pair.drive.universe, pair.ships[0])?.map(|metres| metres as f32);
    let mut put_at = |x: f32| {
        let at = [from[0] + x, from[1] + 3_000.0, from[2]];
        put(&mut pair.drive, STATION, at, (0.0, [0.0; 3]), (WHOLE, None))
    };
    // A chain of stations keeps all of them in one cell.
    let chain: Vec<SimId> = (1..=5)
        .map(|nth| put_at(nth as f32 * 15_000.0))
        .collect::<Result<_, _>>()?;
    let last = chain[4];
    let was = place(&mut pair.drive.universe, last)?;
    pair.fly([Command::default(); 2], 2.0)?;
    let universe = &mut pair.drive.universe;
    let frame = universe.frames()[&SPACE];
    let own = body(universe, last)?.body.pos.metres();
    let off = far(was, place(universe, last)?);
    check(
        frame.moved_steps == [37, 1, 0] && own[0].abs() < 40_000.0 && off < 0.001,
        format!(
            "the origin moved by {:?} steps. The last station is {:.0} m from it instead of {:.0} m, and {:.3} mm from where it was",
            frame.moved_steps,
            own[0],
            was[0],
            off * 1_000.0
        ),
    )
}

/// A player who walks about inside of a ship goes along with the ship into its
/// new cell.
fn takes_the_inside() -> Result<String, String> {
    let mut pair = Pair::new(true)?;
    let catalog = Arc::clone(pair.drive.level.vehicles());
    let level = level_at(ABOARD, &pair.drive.level, &catalog);
    let ship = pair.ships[0];
    let frame = frame_of(ABOARD, ship);
    (pair.drive.universe).activate_cell(ABOARD, frame, level, WorldConfig::one_seat())?;
    // The other player has a second ship, so that the cell stays with them.
    let near = place(&mut pair.drive.universe, pair.ships[1])?.map(|metres| metres as f32);
    let beside = [near[0], near[1] + 60.0, near[2]];
    put(
        &mut pair.drive,
        COURIER,
        beside,
        (180.0, [0.0; 3]),
        (WHOLE, None),
    )?;

    // The pilot of the first ship stands up while the ship is still fast, and
    // before it has a cell of its own.
    pair.until([away(), Command::default()], |far| far > PARTS_M + 300.0)?;
    let stand_up = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    pair.fly([stand_up, Command::default()], 0.05)?;
    let inside = pair.drive.universe.seat_cell(FIRST);
    let mut cells = BTreeSet::new();
    let mut held = 0.0f64;
    let standing = |pair: &mut Pair| -> Result<[f32; 3], String> {
        let cell = pair.drive.universe.cell_mut(ABOARD).ok_or("no inside")?;
        let state = cell.snapshot().body(FIRST).and_then(|body| body.player);
        Ok(soles(&state.ok_or("the player is not inside")?))
    };
    pair.fly([Command::default(); 2], 0.5)?;
    let stood = standing(&mut pair)?;
    for _ in 0..15 * TICKS_A_SECOND {
        pair.tick(&TickInput::default())?;
        let universe = &mut pair.drive.universe;
        cells.extend(universe.entity_cell(ship));
        let frame = universe.frames()[&ABOARD];
        let at = place(universe, ship)?;
        let home = universe.entity_cell(ship).ok_or("no ship")?;
        let parent = universe.frames()[&home];
        let seen: [f64; 3] = std::array::from_fn(|axis| {
            (frame.origin_mm[axis] + parent.origin_mm[axis]) as f64 / 1_000.0
        });
        held = held.max(far(at, seen));
        let follows = frame.motion
            == FrameMotion::Anchored {
                cell: home,
                entity: ship,
            };
        if !follows {
            return Err(format!("the inside does not follow the ship: {frame:?}"));
        }
        let now = standing(&mut pair)?.map(f64::from);
        held = held.max(far(now, stood.map(f64::from)));
    }
    check(
        inside == Some(ABOARD) && cells.len() == 2 && held < 0.003,
        format!(
            "the player stood up in {inside:?}. The ship was in the cells {cells:?}, and the inside was at most {:.2} mm from its place",
            held * 1_000.0
        ),
    )
}

/// A player is sent the cell of another ship before the two cells meet. With the switch for the
/// sensors, the ship in it stays unknown until they have found it.
fn keeps_secrets() -> Result<String, String> {
    let mut pair = Pair::new(true)?;
    let fast = [away(); 2];
    pair.until(fast, |far| far > PARTS_M + 500.0)?;
    pair.fly(fast, 12.0)?;
    pair.fly([turning(Command::default(), [0.0, 1.0, 0.0]); 2], 4.0)?;
    pair.fly([Command::default(); 2], 1.0)?;
    pair.drive.universe.set_portals_wait(true);
    pair.until(fast, |far| far < MEETS_M + 3_000.0)?;
    pair.fly([Command::default(); 2], 1.1)?;
    let far = pair.apart()?;
    let ships = pair.ships;
    let universe = &mut pair.drive.universe;
    let now = snapshots(universe);
    let mut seen = Vec::new();
    for seat in [FIRST, SECOND] {
        let other = ships[1 - usize::from(seat.0)];
        let home = universe.entity_cell(other).ok_or("a ship is gone")?;
        let of = Doors::of(universe).interest(seat, &now, &AddedInterest::default());
        let is_sent = of.cells.iter().any(|has| has.cell == home);
        let hides = [false, true].map(|by_sensors| {
            let [hidden, _] = secrets(universe, &now, (seat, by_sensors));
            hidden.contains(&other)
        });
        seen.push((is_sent, hides));
    }
    let sent: Vec<_> = seen.iter().filter(|(is_sent, _)| *is_sent).collect();
    check(
        pair.cells.last() == Some(&2)
            && !sent.is_empty()
            && sent.iter().all(|(_, hides)| *hides == [false, true]),
        format!(
            "the ships are {far:.0} m apart in {:?} cells. For each player, whether the cell of the other ship is sent, and whether the ship is hidden without the switch and with it: {seen:?}",
            pair.cells.last()
        ),
    )
}

/// Five ships come from all sides towards the ship of one player. The client of that player does
/// not get all of their cells, because a client gets only a few. It gets those of the ships that
/// are closest. The ships with the lowest numbers are the furthest away here.
fn closest_comes_first() -> Result<String, String> {
    const OTHERS: u8 = 5;
    const TELLS_M: f64 = 14_000.0;
    let catalog = Arc::new(vehicles()?);
    let void = level_of("void", BoxWorld::new(), &catalog);
    let players = OTHERS + 1;
    let mut drive = drive_in(&void, sim::cells_for(players), players)?;
    let mut others = Vec::new();
    for nth in 0..OTHERS {
        let yaw = 360.0 * f32::from(nth) / f32::from(OTHERS);
        let far_m = PARTS_M as f32 + 2_500.0 - 400.0 * f32::from(nth);
        let at = vehicle_api::turned([yaw, 0.0, 0.0]).turn_f32([far_m, 0.0, 0.0]);
        let ship = put_as(&mut drive, COURIER, at, (yaw + 180.0, [0.0; 3]), |_| {})?;
        sits_in(&mut drive, Seat(nth), ship)?;
        others.push(ship);
    }
    let own_seat = Seat(OTHERS);
    let own = put_as(&mut drive, COURIER, [0.0; 3], (0.0, [0.0; 3]), |_| {})?;
    sits_in(&mut drive, own_seat, own)?;
    drive.universe.set_space_lives(true);
    let split_ms = rules::RuleBook::defaults().space.cells.split_after_ms;
    for _ in 0..(split_ms / 1_000 + 4) * TICKS_A_SECOND {
        drive.tick(&TickInput::default());
    }
    drive.universe.set_portals_wait(true);

    let mut input = TickInput::default();
    for seat in (0..OTHERS).map(Seat) {
        input.insert(seat, away());
    }
    let mut ways = Vec::new();
    for _ in 0..100 * TICKS_A_SECOND {
        drive.tick(&input);
        let middle = place(&mut drive.universe, own)?;
        ways = (others.iter())
            .map(|ship| Ok(far(place(&mut drive.universe, *ship)?, middle)))
            .collect::<Result<_, String>>()?;
        if drive.universe.coming_cells(own_seat).count() == usize::from(OTHERS) {
            break;
        }
    }
    let universe = &mut drive.universe;
    let homes: Vec<_> = (others.iter().rev())
        .filter_map(|ship| universe.entity_cell(*ship))
        .collect();
    let coming: Vec<_> = universe.coming_cells(own_seat).collect();
    let now = snapshots(universe);
    let of = Doors::of(universe).interest(own_seat, &now, &AddedInterest::default());
    let sent: Vec<_> = of.cells.iter().map(|has| has.cell).collect();
    // The other cells are those of the player's own ship and of its inside.
    let of_others = sent.iter().filter(|cell| homes.contains(cell)).copied();
    let of_others: Vec<_> = of_others.collect();
    let are_near = ways.iter().all(|far| (MEETS_M..TELLS_M).contains(far));
    check(
        are_near
            && coming == homes
            && !of_others.is_empty()
            && of_others.len() < homes.len()
            && homes.starts_with(&of_others),
        format!(
            "five ships come closer and are {ways:.0?} m away. Their cells, with the closest ship first, are {homes:?}, and the universe names {coming:?}. The player is sent the cells {sent:?}"
        ),
    )
}

/// Nothing happens in a game whose host did not ask for it.
fn stays_off() -> Result<String, String> {
    let mut pair = Pair::new(false)?;
    pair.fly([away(); 2], 60.0)?;
    let far = pair.apart()?;
    check(
        far > PARTS_M && pair.cells == [1],
        format!("{:?} cell with ships that are {far:.0} m apart", pair.cells),
    )
}

/// The probe group `space cells`.
pub fn probes() -> Checks {
    vec![
        ("two ships part, meet and part again", parts_and_meets()),
        ("saves, recordings and the order of cells", repeats()),
        ("a cell without players sleeps", sleeps_and_wakes()),
        ("the host keeps a cell without players", host_keeps()),
        ("the origin follows the ships", moves_the_origin()),
        ("the inside of a ship goes along", takes_the_inside()),
        ("a game that did not ask for it", stays_off()),
        ("an unknown ship in a cell that comes near", keeps_secrets()),
        (
            "the closest of many ships comes first",
            closest_comes_first(),
        ),
    ]
}
