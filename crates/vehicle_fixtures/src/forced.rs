//! What the checks in `vehicle_probes::forced` and in other crates begin with.

use crate::CELL as SPACE;
use crate::COURIER;
use crate::Drive;
use crate::TICK_MS;
use crate::TICKS_A_SECOND;
use crate::boarding::stand_in;
use crate::docks::ABOARD;
use crate::docks::FLOOR_M;
use crate::docks::frame_of;
use crate::docks::level_at;
use crate::docks::level_of;
use crate::empty_module;
use crate::guns::put_as;
use crate::holding;
use crate::soles;
use crate::vehicles;
use collision::BoxWorld;
use sim::action::Action;
use sim::combat::Relation;
use sim::hooks::ModHooks;
use sim::math::atan2_deg;
use sim::moves::view_angles;
use sim::{
    Command, Level, Seat, Snapshot, SnapshotHash, StepReason, TickInput, Universe, UniverseHead,
    UniverseLoadPolicy, UniverseRecording, WorldConfig, buttons,
};
use sim_core::math::Vec3;
use sim_core::{CellId, CraftPos, InternId, SimId};
use sim_world::craft::{Contact, CraftState, RigidState, vehicle_buttons};
use sim_world::notice::Notice;
use std::sync::Arc;
use vehicle_api::VehicleCatalog;

pub const POD: &str = "kjk.vehicles:vehicle/boarding_pod";

/// The two players in the pod.
pub const RAIDER: Seat = Seat(0);

pub const BOARDER: Seat = Seat(1);

/// The two players in the ship. The first one flies it.
pub const OWNER: Seat = Seat(2);

pub const MATE: Seat = Seat(3);

/// Where the second player of the ship stands, in front of the place where boarders come out.
pub const MATE_AT: [f32; 2] = [1.6, -1.6];

/// How far the collar of the pod is from the hull at the start, in metres.
pub const GAP_M: f64 = 2.0;

/// Four players: two in a boarding pod, and two in a courier.
pub struct Raid {
    pub drive: Drive,
    pub ship: SimId,
    pub pod: SimId,
    /// The characters of the players by their seats.
    pub who: [SimId; 4],
    pub recording: Option<UniverseRecording>,
    pub backwards: bool,
    pub hash: SnapshotHash,
}

pub fn inside_of(cell: CellId, space: &Level) -> Level {
    let level = level_at(cell, space, space.vehicles());
    match cell {
        // Only a level with the tables of a module knows who is an enemy.
        ABOARD => empty_module().map_or(level.clone(), |module| {
            let level = level.with_module(module);
            level.with_stage_plugins(combat_builtin::stage_plugins())
        }),
        _ => level,
    }
}

impl Raid {
    pub fn new() -> Result<Self, String> {
        Self::with_mate(MATE_AT)
    }

    /// The second player of the ship stands at `mate`.
    pub fn with_mate(mate: [f32; 2]) -> Result<Self, String> {
        Self::with_mods(mate, None)
    }

    /// The same with the hooks of mods.
    pub fn with_mods(mate: [f32; 2], mods: Option<Arc<dyn ModHooks>>) -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let void = level_of("void", BoxWorld::new(), &catalog).with_module(empty_module()?);
        let void = void.with_mods(mods);
        let mut drive = Drive::with_seats(void, true, 4)?;
        let ship = put_as(
            &mut drive,
            COURIER,
            [0.0, 200.0, 0.0],
            (0.0, [0.0; 3]),
            |_| {},
        )?;
        drive.craft = ship;
        let inside = inside_of(ABOARD, &drive.level);
        let (frame, config) = (frame_of(ABOARD, ship), WorldConfig::one_seat());
        (drive.universe).activate_cell(ABOARD, frame, inside, config)?;
        let snapshot = drive.snapshot()?;
        let bodies = [RAIDER, BOARDER, OWNER, MATE].map(|seat| snapshot.body(seat).copied());
        let [Some(a), Some(b), Some(c), Some(d)] = bodies else {
            return Err("a player is gone".into());
        };
        let from = soles(&a.player.ok_or("the raider has no body")?);
        stand_in(&mut drive, OWNER, [6.0, 0.6])?;
        stand_in(&mut drive, MATE, mate)?;
        let around = [from[0] - 1.0, from[1], from[2] + 1.0];
        let pod = put_as(&mut drive, POD, around, (90.0, [0.0; 3]), |_| {})?;
        let mut raid = Self {
            drive,
            ship,
            pod,
            who: [a.id, b.id, c.id, d.id],
            recording: None,
            backwards: false,
            hash: SnapshotHash([0; 32]),
        };
        let mut input = TickInput::default();
        for (seat, vehicle, nth) in [(RAIDER, pod, 0), (BOARDER, pod, 1), (OWNER, ship, 0)] {
            input.act(seat, Action::EnterSeat { vehicle, seat: nth });
        }
        raid.tick(&input);
        raid.sits(RAIDER, pod, 0)?;
        raid.sits(BOARDER, pod, 1)?;
        raid.sits(OWNER, ship, 0)?;
        raid.flies_to_hull()?;
        raid.run(TickInput::default(), 0.2);
        Ok(raid)
    }

    /// Puts the pod in front of the place where it can break in.
    pub fn flies_to_hull(&mut self) -> Result<(), String> {
        let ship = self.craft(self.ship)?.body.ok_or("the ship has no body")?;
        let catalog = Arc::clone(self.drive.level.vehicles());
        let breach = breach(&catalog, COURIER)?;
        let [x, y, z] = breach.at.pos.metres();
        let nose = vehicle_api::turned([90.0, 0.0, 0.0]);
        let at = CraftPos::from_metres(ship.body.point([x as f32, y as f32, z as f32]))
            .and_then(|at| at.past([0.0, -3.0 - GAP_M, 0.0]))
            .ok_or("the place is out of reach")?;
        self.change(self.pod, |craft| {
            if let Some(craft) = &mut craft.body {
                craft.body = RigidState::at(at, nose);
            }
        })
    }

    pub fn change(
        &mut self,
        id: SimId,
        change: impl FnOnce(&mut CraftState),
    ) -> Result<(), String> {
        let cell = self.drive.universe.cell_mut(SPACE).ok_or("no cell")?;
        cell.sim_mut().change_craft(id, change);
        Ok(())
    }

    pub fn craft(&mut self, id: SimId) -> Result<CraftState, String> {
        let state = self.drive.universe.craft(id);
        state.ok_or_else(|| format!("the craft {} is gone", id.0))
    }

    /// One tick. A player who presses nothing still sends a command, as every player with a
    /// connection does.
    pub fn tick(&mut self, input: &TickInput) {
        let mut input = input.clone();
        for seat in [RAIDER, BOARDER, OWNER, MATE] {
            if input.get(seat).is_none() {
                input.insert(seat, Command::default());
            }
        }
        let step = if self.backwards {
            self.drive.tick += 1;
            let (tick, reason) = (self.drive.tick, StepReason::Authority);
            (self.drive.universe).step_with_order(tick, &input, TICK_MS, reason, true)
        } else {
            self.drive.tick(&input)
        };
        self.hash = step.universe_hash();
        if let Some(recording) = &mut self.recording {
            recording.push_tick(self.drive.tick, TICK_MS, input, Vec::new(), &step);
        }
    }

    pub fn run(&mut self, input: TickInput, seconds: f32) {
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            self.tick(&input);
        }
    }

    /// Presses keys once and lets them go.
    pub fn press(&mut self, pressed: &[(Seat, Command)]) {
        let mut input = TickInput::default();
        for (seat, command) in pressed {
            input.insert(*seat, *command);
        }
        self.tick(&input);
        let mut input = TickInput::default();
        for (seat, _) in pressed {
            input.insert(*seat, Command::default());
        }
        self.tick(&input);
    }

    pub fn docks(&mut self) {
        self.press(&[(RAIDER, holding(Command::default(), vehicle_buttons::DOCK))]);
    }

    /// Whether the pod is joined to the ship, and its two crews.
    pub fn boarding(&self) -> Option<[usize; 2]> {
        let scripts = &self.drive.universe.campaign().scripts;
        let boardings = &scripts.reputation.boardings;
        let own = (boardings.iter()).find(|own| own.ships == [self.pod.0, self.ship.0])?;
        Some([0, 1].map(|side| own.crews[side].len()))
    }

    /// The boarders dock and break through the hull. The answer is how long that takes.
    pub fn breaks_in(&mut self) -> Result<f32, String> {
        self.docks();
        let held = self.craft(self.pod)?.body.map(|body| body.contact);
        if !matches!(held, Some(Contact::Docked(ship, _)) if ship == self.ship) {
            let told = self.told();
            return Err(format!("the pod is not at the hull: {held:?}, {told:?}"));
        }
        for tick in 0..10 * TICKS_A_SECOND {
            if self.boarding().is_some() {
                return Ok(tick as f32 / TICKS_A_SECOND as f32);
            }
            self.tick(&TickInput::default());
        }
        Err("the pod never got to its place at the hull".into())
    }

    pub fn told(&mut self) -> Vec<(Seat, Notice)> {
        let mut all = Vec::new();
        for cell in self.drive.universe.active_cell_ids() {
            let told = self.drive.universe.cell_mut(cell);
            all.extend(told.into_iter().flat_map(|cell| cell.take_notices()));
        }
        all
    }

    /// How the players `a` and `b` stand to each other in the cell of `a`.
    pub fn stands(&mut self, a: Seat, b: Seat) -> Result<Relation, String> {
        let universe = &mut self.drive.universe;
        let cell = universe.seat_cell(a).ok_or("a player is gone")?;
        let world = universe.cell_mut(cell).ok_or("no cell")?;
        let [a, b] = [a, b].map(|seat| self.who[usize::from(seat.0)]);
        (world.sim().relation(a, b)).ok_or_else(|| "they are not in the same cell".into())
    }

    pub fn sits(&mut self, seat: Seat, craft: SimId, nth: usize) -> Result<(), String> {
        let who = self.who[usize::from(seat.0)];
        let seats = self.craft(craft)?.seats.ok_or("the craft has no seats")?;
        match seats.0.get(nth).and_then(|seat| seat.occupant) == Some(who) {
            true => Ok(()),
            false => {
                let told = self.told();
                Err(format!("{seat:?} is not in the seat {nth}: {told:?}"))
            }
        }
    }

    /// Where a player is: the cell, and the soles in metres.
    pub fn place(&mut self, seat: Seat) -> Result<(CellId, Vec3), String> {
        let universe = &mut self.drive.universe;
        let home = universe.seat_cell(seat).ok_or("a player is gone")?;
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        let state = cell.snapshot().body(seat).and_then(|body| body.player);
        Ok((home, soles(&state.ok_or("a player has no body")?)))
    }

    pub fn points(&mut self, seat: Seat) -> Result<i32, String> {
        let universe = &mut self.drive.universe;
        let home = universe.seat_cell(seat).ok_or("a player is gone")?;
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        let snapshot = cell.snapshot();
        let fighter = snapshot.body(seat).and_then(|body| body.fighter);
        Ok(fighter.ok_or("a player does not fight")?.hp)
    }

    /// The boarders stand up and come out in the ship.
    pub fn climb_in(&mut self) -> Result<[Vec3; 2], String> {
        let leave = Command {
            buttons: buttons::USE,
            ..Command::default()
        };
        self.press(&[(RAIDER, leave), (BOARDER, leave)]);
        self.run(TickInput::default(), 0.5);
        let [a, b] = [self.place(RAIDER)?, self.place(BOARDER)?];
        let is_on_deck = |at: Vec3| (at[2] - FLOOR_M).abs() < 0.02;
        if [a, b]
            .iter()
            .any(|(cell, at)| *cell != ABOARD || !is_on_deck(*at))
        {
            let told = self.told();
            return Err(format!("the boarders are at {a:.2?} and {b:.2?}: {told:?}"));
        }
        Ok([a.1, b.1])
    }

    /// The player `by` walks up to the player `foe` and strikes with bare hands for some
    /// seconds. The answer is how many points that costs.
    pub fn strikes(&mut self, by: Seat, foe: Seat, seconds: f32) -> Result<i32, String> {
        let before = self.points(foe)?;
        for tick in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            let [own, other] = [self.place(by)?.1, self.place(foe)?.1];
            let way = [other[0] - own[0], other[1] - own[1]];
            let cell = self.drive.universe.cell_mut(ABOARD).ok_or("no inside")?;
            let offset = (cell.snapshot().body(by)).and_then(|body| body.player);
            let offset = offset.map_or(0, |state| state.view_offset[1]);
            let mut angles = view_angles(0.0, atan2_deg(way[1], way[0]));
            angles[1] = angles[1].wrapping_sub(offset);
            let far = way[0].hypot(way[1]);
            // A click every half a second.
            let hits = far < 1.4 && tick % (TICKS_A_SECOND / 2) < 4;
            let mut input = TickInput::default();
            input.insert(
                by,
                Command {
                    angles,
                    forward: if far > 1.0 { 64 } else { 0 },
                    buttons: if hits { buttons::ATTACK } else { 0 },
                    ..Command::default()
                },
            );
            self.tick(&input);
        }
        Ok(before - self.points(foe)?)
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let head = self.drive.universe.to_head();
        let head = UniverseHead::decode(&head.encode()).map_err(|error| error.to_string())?;
        let space = self.drive.level.clone();
        let levels = |cell| inside_of(cell, &space);
        self.drive.universe = Universe::from_head(&head, levels, UniverseLoadPolicy::default())
            .map_err(|error| error.to_string())?
            .universe;
        Ok(())
    }

    /// The boarders break in, fight in the ship, get back into the pod and leave. `between`
    /// runs in the middle of each part.
    pub fn whole(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<(i32, [Relation; 3]), String> {
        self.docks();
        self.run(TickInput::default(), 0.5);
        between(self)?;
        for _ in 0..10 * TICKS_A_SECOND {
            self.tick(&TickInput::default());
            if self.boarding().is_some() {
                break;
            }
        }
        between(self)?;
        self.climb_in()?;
        between(self)?;
        let first = self.stands(BOARDER, MATE)?;
        let hurt = self.strikes(BOARDER, MATE, 3.0)?;
        between(self)?;
        let own = self.stands(BOARDER, RAIDER)?;
        self.back_to_pod()?;
        between(self)?;
        self.docks();
        self.run(TickInput::default(), 0.5);
        let after = self.stands(RAIDER, OWNER)?;
        between(self)?;
        self.run(TickInput::default(), 0.5);
        Ok((hurt, [first, own, after]))
    }

    /// Whether this raid ended as one that was saved and loaded in between, as one with its
    /// cells in the other order and as its own recording, and the words about it.
    pub fn is_like(&mut self, [saved, turned]: [&Self; 2]) -> Result<(bool, String), String> {
        let recording = self.recording.take().ok_or("there is no recording")?;
        let space = self.drive.level.clone();
        let replayed = UniverseRecording::decode(&recording.encode())
            .map_err(|error| error.to_string())?
            .replay(|cell| inside_of(cell, &space));
        let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
        let [loaded, backwards] = [saved, turned].map(|other| other.hash == self.hash);
        let says = format!(
            "equal after loads {loaded}, with the cells in the other order {backwards}, in a recording of {} ticks {} {why}",
            recording.ticks.len(),
            replayed.is_ok()
        );
        Ok((loaded && backwards && replayed.is_ok(), says))
    }

    /// Both boarders sit down in the pod again.
    pub fn back_to_pod(&mut self) -> Result<(), String> {
        let mut input = TickInput::default();
        for (seat, nth) in [(RAIDER, 0), (BOARDER, 1)] {
            let vehicle = self.pod;
            input.act(seat, Action::EnterSeat { vehicle, seat: nth });
        }
        self.tick(&input);
        self.sits(RAIDER, self.pod, 0)?;
        self.sits(BOARDER, self.pod, 1)
    }
}

/// Boarders who came out of their pod in a courier, as the game of one of them has the world.
pub struct Boarded {
    /// The cell in which the courier and the pod are.
    pub outside: Snapshot,
    /// The room of the courier with the boarders, and its level.
    pub room: Snapshot,
    pub level: Level,
    pub ship: SimId,
    pub pod: SimId,
    /// The player who has flown the pod.
    pub boarder: Seat,
}

/// The boarders right after they came out of the pod. The simulation lets them back into it from
/// the place where they stand.
pub fn boarded() -> Result<Boarded, String> {
    let mut raid = Raid::new()?;
    raid.breaks_in()?;
    raid.climb_in()?;
    let outside = raid.drive.snapshot()?;
    let room = raid.drive.universe.cell_mut(ABOARD).ok_or("no inside")?;
    let room = room.snapshot();
    let level = raid.drive.level.inside_of(InternId::of(COURIER));
    raid.back_to_pod()?;
    Ok(Boarded {
        outside,
        room,
        level: level.ok_or("the ship has no room")?,
        ship: raid.ship,
        pod: raid.pod,
        boarder: RAIDER,
    })
}

pub fn breach(catalog: &VehicleCatalog, vehicle: &str) -> Result<vehicle_api::DockPort, String> {
    let def = catalog.vehicle(InternId::of(vehicle));
    let port = def.and_then(|def| def.docks().find(|port| port.is_breach));
    port.ok_or_else(|| "the ship has no place to break in".into())
}
