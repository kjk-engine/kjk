//! The proof of a crew. Two players share one ship over a bad connection.
//!
//! The host runs three cells: open space, the inside of the ship, and the inside
//! of a station that turns. The first player flies the ship. The second one stands
//! up, walks about inside of it and goes through the airlock into the station.
//! While the second player is there, the game is saved and loaded. At the end the
//! two meet an enemy ship.
//!
//! Both players know only what their computers were sent, so they see everything
//! late and act later still. [`Rig`] compares every snapshot that their computers
//! rebuild with the host's own world, and it repeats the whole recording.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use collision::{BoxWorld, UNIT};
use net::netem::Conditions;
use net::probes::Probes;
use net::session::cells_msg::CellPlace;
use net::session::probes::conditions;
use net::session::server::CellAbout;
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::math::atan2_deg;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{Command, Level, Seat, Snapshot, TickInput, UniverseHead, WorldConfig, buttons};
use sim_core::quat::DVec3;
use sim_core::universe::CellFrame;
use sim_core::{CellId, DetQuat, InternId, Medium, PartInstanceId, SimId, SimRng};
use sim_world::combat::sheet::factions;
use sim_world::craft::{
    Contact, CraftBody, CraftPilot, CraftState, RigidState, triggers, vehicle_buttons,
};
use sim_world::input::VehicleAxes;
use universe_host::host::{CellChange, Cells, NewCell, Used};
use universe_host::probes::rig::{Begun, Levels, Rig, Saved};
use vehicle_api::{
    GunReach, HandlingStep, Orders, PilotRules, PilotView, SeenCraft, Surroundings, Touch,
    VehicleCatalog,
};

use crate::docks::{
    ABOARD, AIRLOCK, DOCK_FRONT, FLOOR_M, INSIDE, Voyage, frame_of, level_at, level_of, port_of,
};
use crate::{
    CELL as SPACE, COURIER, Drive, TICK_MS, ahead, empty_module, holding, length, soles, turning,
    vehicles,
};

/// The places of the two players in [`Rig::guests`]. They are their seats too.
pub const PILOT: usize = 0;
pub const WALKER: usize = 1;

/// The numbers of the seats in the courier.
const COPILOT_SEAT: u8 = 1;

const PLAYERS: u8 = 2;

/// How long a check may take for one part of a session, in seconds of the computer's clock.
const LONGEST_S: u64 = 300;

/// One frame of the players' games, in seconds.
pub const FRAME_S: f64 = 0.008;

/// An order works this many ticks after the host's newest one. It is the time that
/// the order needs to get to the host.
const ORDER_TICKS: u64 = 23;

/// After so many ticks a cell that no player uses is stored.
const UNUSED: u64 = 250;

/// How far the ports are apart when the players join, in metres.
const START_GAP_M: f64 = 9.0;

/// How near a character comes to the place where it goes, in metres.
const NEAR_M: f32 = 0.25;

/// The hull points of the enemy. A whole courier has 1,800, but this one has
/// been in a fight before.
const ENEMY_HULL: i32 = 300;

/// How far the enemy is away at first, in metres.
const ENEMY_M: f64 = 1_500.0;

/// The pilot that comes with kjk. The enemy flies like this one.
const REGULAR: &str = "kjk.vehicles:pilot/regular";

/// The bad connection: 250 ms there and back, and 8% of the packets are lost.
pub fn line() -> Conditions {
    conditions(125, 15, 8, 1)
}

/// What a player does in one frame.
#[derive(Default)]
pub struct Doing {
    pub command: Command,
    pub asks: Option<Action>,
    pub is_done: bool,
}

impl Doing {
    pub fn done() -> Self {
        Self {
            is_done: true,
            ..Self::default()
        }
    }

    pub fn steers(command: Command) -> Self {
        Self {
            command,
            ..Self::default()
        }
    }
}

/// The cells of the game: which of them run, and where they are.
pub struct ShipCells {
    cells: BTreeMap<CellId, (CellFrame, Level)>,
    /// Since when no player uses a cell that runs.
    unused: BTreeMap<CellId, u64>,
}

impl ShipCells {
    pub fn new(levels: &Levels, ship: SimId, station: SimId) -> Box<Self> {
        let frame = |cell| match cell {
            ABOARD => frame_of(ABOARD, ship),
            INSIDE => frame_of(INSIDE, station),
            // Space always runs, so nobody asks for its frame.
            cell => CellFrame::root(cell),
        };
        let cells = levels.iter();
        Box::new(Self {
            cells: cells
                .map(|(cell, level)| (*cell, (frame(*cell), level.clone())))
                .collect(),
            unused: BTreeMap::new(),
        })
    }
}

impl Cells for ShipCells {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        let (_, level) = self.cells.get(&cell)?;
        Some(CellAbout {
            place: CellPlace::Record(level.name().into()),
            level: None,
        })
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        let missing = used.keys().filter(|cell| !active.contains(cell));
        let mut changes: Vec<CellChange> = missing
            .filter_map(|cell| {
                let (frame, level) = self.cells.get(cell)?;
                Some(CellChange::Activate(Box::new(NewCell {
                    cell: *cell,
                    frame: *frame,
                    level: level.clone(),
                    config: WorldConfig::one_seat(),
                    digest: [0; 32],
                })))
            })
            .collect();
        self.unused
            .retain(|cell, _| active.contains(cell) && !used.contains_key(cell));
        // The ships are in space, so it runs even if everybody is inside.
        let idle = |cell: &&CellId| **cell != SPACE && !used.contains_key(cell);
        for cell in active.iter().filter(idle) {
            let since = *self.unused.entry(*cell).or_insert(tick);
            if tick - since >= UNUSED {
                changes.push(CellChange::Store(*cell));
            }
        }
        changes
    }

    fn failed(&mut self, cell: CellId, _: &str) {
        self.cells.remove(&cell);
    }
}

/// A player's own character, as the player's computer has it.
pub struct Own {
    pub cell: CellId,
    pub at: [f32; 3],
    vel: [f32; 3],
    /// What the sim adds to the direction of the command.
    turned: i16,
}

/// The number of the station in a session without one.
pub const NO_STATION: SimId = SimId(u32::MAX);

/// The session of the players in one ship.
pub struct Crew {
    pub rig: Rig,
    pub catalog: Arc<VehicleCatalog>,
    levels: Levels,
    pub ship: SimId,
    pub station: SimId,
    /// How often a cell was stored and ran again later.
    woke: u32,
    runs: BTreeSet<CellId>,
    /// The most that the feet of the second player were above or below the floor
    /// of the ship while it flew, in metres.
    off_floor_m: f32,
    /// The fastest speed of the ship while somebody walked in it, and its fastest
    /// turn in degrees per second.
    fastest: [f32; 2],
}

impl Crew {
    /// Both players sit in the ship, which waits in front of the station.
    fn gather() -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        // Only a session in a module can load a saved game.
        let space = level_of("void", BoxWorld::new(), &catalog).with_module(empty_module()?);
        let drive = Drive::with_seats(space.clone(), true, PLAYERS)?;
        let mut voyage = Voyage::from_drive(drive, START_GAP_M, 4.0)?;
        let ship = voyage.drive.craft;
        let mut input = TickInput::default();
        for seat in (0..PLAYERS).map(Seat) {
            input.insert(seat, Command::default());
        }
        let sit = Action::EnterSeat {
            vehicle: ship,
            seat: COPILOT_SEAT,
        };
        input.act(Seat(WALKER as u8), sit);
        voyage.drive.tick(&input);
        // From now on nobody gets into the ship from outside.
        let mut voyage = voyage.with_insides()?;
        let now = voyage.drive.snapshot()?;
        let sits = |seat: usize| {
            let body = now.body(Seat(seat as u8))?.id;
            craft_in(&now, body)?.attached
        };
        if [PILOT, WALKER].iter().any(|seat| sits(*seat).is_none()) {
            return Err("a player has no seat".into());
        }
        let levels: Levels = [SPACE, ABOARD, INSIDE]
            .map(|cell| (cell, level_at(cell, &space, &catalog)))
            .into();
        Ok(Self::begin(voyage, catalog, levels, PLAYERS))
    }

    /// The session of `seats` players with the ship and the station of `voyage`,
    /// which have their insides already.
    pub fn begin(voyage: Voyage, catalog: Arc<VehicleCatalog>, levels: Levels, seats: u8) -> Self {
        let (ship, station) = (voyage.drive.craft, voyage.station);
        let mut universe = voyage.drive.universe;
        universe.set_portals_wait(true);
        let mut rig = Rig::begin(Begun {
            seats,
            link: line(),
            universe,
            cells: ShipCells::new(&levels, ship, station),
            levels: levels.clone(),
            added: AddedInterest::default(),
        });
        rig.gather(usize::from(seats));
        Self {
            station,
            ..Self::over(rig, catalog, levels, ship)
        }
    }

    /// The crew of `ship` in a session without a station.
    pub fn over(rig: Rig, catalog: Arc<VehicleCatalog>, levels: Levels, ship: SimId) -> Self {
        Self {
            rig,
            catalog,
            levels,
            ship,
            station: NO_STATION,
            woke: 0,
            runs: BTreeSet::new(),
            off_floor_m: 0.0,
            fastest: [0.0; 2],
        }
    }

    /// The newest snapshot of `cell` that a player's computer has.
    pub fn sees(&self, player: usize, cell: CellId) -> Option<&Snapshot> {
        let cell = self.rig.guests[player].client.cells.cells.get(&cell)?;
        Some(&cell.ring.newest()?.snapshot)
    }

    pub fn own(&self, player: usize) -> Option<Own> {
        let client = &self.rig.guests[player].client;
        let cell = client.home()?;
        let state = self.sees(player, cell)?.body(client.seat?)?.player?;
        Some(Own {
            cell,
            at: soles(&state),
            vel: state.velocity.map(|units| units * UNIT),
            turned: state.view_offset[1],
        })
    }

    /// A craft in space, as the pilot's computer has it.
    pub fn craft(&self, id: SimId) -> Option<CraftBody> {
        craft_in(self.sees(PILOT, SPACE)?, id)?.body
    }

    /// How long it takes from what a player sees in `cell` until the player's next
    /// order works, in seconds. A good player gets used to it and acts for where
    /// things will be.
    pub fn late(&self, player: usize, cell: CellId) -> f32 {
        let works = self.rig.host.tick() + ORDER_TICKS;
        let seen = (self.sees(player, cell)).map_or(works, |snapshot| snapshot.tick);
        works.saturating_sub(seen) as f32 * FRAME_S as f32
    }

    /// Lets the players play until all of them are done. It ends with an error as soon as
    /// something is wrong for a client, and when the check itself takes longer than
    /// [`LONGEST_S`].
    pub fn play<const PLAYERS: usize>(
        &mut self,
        what: &str,
        most_s: f64,
        mut each: impl FnMut(&Self) -> Result<[Doing; PLAYERS], String>,
    ) -> Result<f64, String> {
        let frames = (most_s / FRAME_S) as u32;
        let begun = Instant::now();
        for frame in 0..frames {
            let doing = each(self)?;
            if doing.iter().all(|doing| doing.is_done) {
                return Ok(f64::from(frame) * FRAME_S);
            }
            for (guest, doing) in self.rig.guests.iter_mut().zip(doing) {
                guest.steers = Some(doing.command);
                if let Some(asks) = doing.asks {
                    guest.client.act(asks);
                }
            }
            self.rig.run(FRAME_S);
            self.watch();
            let (wrong, played) = (self.rig.faults(), f64::from(frame) * FRAME_S);
            if !wrong.is_empty() {
                return Err(format!("{what}: wrong after {played:.1} s: {wrong:?}"));
            }
            if begun.elapsed().as_secs() > LONGEST_S {
                return Err(format!(
                    "{what}: the check played only {played:.1} s of the game in {LONGEST_S} s"
                ));
            }
        }
        let at: Vec<_> = (0..PLAYERS)
            .map(|player| self.own(player).map(|own| (own.cell, own.at)))
            .collect();
        Err(format!(
            "{what} took more than {most_s} s. The players are at {at:.2?}, and wrong: {:?}",
            self.rig.faults()
        ))
    }

    /// Looks at the host's world after a frame.
    fn watch(&mut self) {
        let active = self.rig.host.active();
        let woke = active.difference(&self.runs).count() as u32;
        self.woke += if self.runs.is_empty() { 0 } else { woke };
        if *active != self.runs {
            self.runs = active.clone();
        }
        let seat = Seat(WALKER as u8);
        let walker = (self.rig.world(ABOARD))
            .filter(|_| self.rig.home(WALKER as u8) == Some(ABOARD))
            .and_then(|world| world.body(seat)?.player);
        let ship = (self.rig.world(SPACE)).and_then(|world| craft_in(world, self.ship)?.body);
        if let (Some(walker), Some(ship)) = (walker, ship) {
            let off = (soles(&walker)[2] - FLOOR_M).abs();
            // Whoever has just stood up falls a few millimetres.
            if walker.ground.is_some() {
                self.off_floor_m = self.off_floor_m.max(off);
            }
            let turn = length(ship.body.spin).to_degrees();
            let now = [length(ship.body.vel), turn];
            self.fastest = std::array::from_fn(|nth| self.fastest[nth].max(now[nth]));
        }
    }

    /// Saves the game, plays on for a moment, and loads it for everybody. The
    /// answer is the size of the saved game in bytes.
    fn save_and_load(&mut self) -> Result<usize, String> {
        let bytes = self.rig.change(|universe| universe.to_head().encode());
        self.rig.run(1.0);
        self.rig.begin_install();
        self.rig.run(0.5);
        let head = UniverseHead::decode(&bytes).map_err(|error| error.to_string())?;
        self.rig.load(Saved {
            head,
            area: None,
            levels: self.levels.clone(),
            cells: ShipCells::new(&self.levels, self.ship, self.station),
            added: AddedInterest::default(),
        });
        self.runs.clear();
        let plays = |rig: &Rig| {
            let mut guests = rig.guests.iter();
            guests.all(|guest| guest.client.switched && guest.client.plays())
        };
        self.rig.wait_for("everybody plays the loaded game", plays);
        Ok(bytes.len())
    }

    /// Puts the enemy to the right of the ship, which is the side away from the
    /// station. It looks at the ship.
    fn meet_enemy(&mut self) -> Result<SimId, String> {
        let (catalog, ship) = (Arc::clone(&self.catalog), self.ship);
        self.rig.change(|universe| {
            let own = (universe.craft(ship).and_then(|craft| craft.body)).ok_or("no ship")?;
            let def = (catalog.vehicle(InternId::of(COURIER))).ok_or("no such vehicle")?;
            let way = own.body.rot.turn([0.0, -ENEMY_M, 100.0]);
            let at = own.body.pos.past(way).ok_or("the place is out of reach")?;
            let left = vehicle_api::turned([90.0, 0.0, 0.0]);
            let body = RigidState::at(at, own.body.rot.after(left));
            let mut parts = 100;
            let mut craft = catalog.new_craft(def, body, Medium::Vacuum, || {
                parts += 1;
                PartInstanceId(parts)
            });
            // The fight has to end soon, so the enemy has no shields.
            crate::guns::only_guns(&catalog, &mut craft);
            if let Some(systems) = &mut craft.systems {
                systems.hull = ENEMY_HULL;
            }
            craft.pilot = Some(CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1));
            (universe.spawn_craft_in_cell(SPACE, &craft)).ok_or("no number is left".into())
        })
    }

    /// The hull points of a craft on the host.
    fn hull(&self, id: SimId) -> Option<i32> {
        let craft = craft_in(self.rig.world(SPACE)?, id)?;
        Some(craft.systems.as_ref()?.hull)
    }

    /// What the host sent to each player, in kilobytes per second.
    pub fn sent(&self) -> Vec<f64> {
        let seconds = self.rig.host.tick() as f64 * FRAME_S;
        let seats = 0..self.rig.guests.len() as u8;
        let links = seats.filter_map(|seat| self.rig.connection(seat));
        links
            .map(|view| view.link.bytes_sent as f64 / 1_000.0 / seconds)
            .collect()
    }
}

pub fn craft_in(snapshot: &Snapshot, id: SimId) -> Option<&CraftState> {
    let at = snapshot.crafts.binary_search_by_key(&id, |(id, _)| *id);
    Some(&snapshot.crafts[at.ok()?].1)
}

/// Where a body will be after so many seconds.
pub fn later(body: &RigidState, seconds: f32) -> RigidState {
    let way = body.vel.map(|vel| f64::from(vel * seconds));
    RigidState {
        pos: body.pos.past(way).unwrap_or(body.pos),
        rot: (body.rot).turned(body.spin.map(f64::from), f64::from(seconds)),
        ..*body
    }
}

/// A place that a character walks to.
#[derive(Clone, Copy)]
pub struct Goal {
    at: [f32; 2],
    /// The character goes on until it is in this cell. Without one it stops at the
    /// place.
    into: Option<CellId>,
}

pub const fn to(at: [f32; 2]) -> Goal {
    Goal { at, into: None }
}

pub const fn through(at: [f32; 2], cell: CellId) -> Goal {
    Goal {
        at,
        into: Some(cell),
    }
}

/// A player on foot.
pub struct Walk {
    player: usize,
    goals: VecDeque<Goal>,
    /// The character lets itself come to a stop. Orders arrive late, so somebody who only
    /// turned to the place would walk in a circle around it.
    stops: bool,
}

impl Walk {
    /// The way of the second player.
    fn along(goals: &[Goal]) -> Self {
        Self::of(WALKER, goals)
    }

    pub fn of(player: usize, goals: &[Goal]) -> Self {
        Self {
            player,
            goals: goals.iter().copied().collect(),
            stops: false,
        }
    }

    pub fn next(&mut self, crew: &Crew) -> Doing {
        let Some(goal) = self.goals.front().copied() else {
            return Doing::done();
        };
        let Some(own) = crew.own(self.player) else {
            return Doing::default();
        };
        if goal.into == Some(own.cell) {
            self.goals.pop_front();
            return Doing::default();
        }
        let late = crew.late(self.player, own.cell);
        let way: [f32; 2] =
            std::array::from_fn(|axis| goal.at[axis] - own.at[axis] - own.vel[axis] * late);
        let far = way[0].hypot(way[1]);
        let stands = length(own.vel) < 0.1;
        if goal.into.is_none() && far < NEAR_M && stands {
            self.goals.pop_front();
        }
        self.stops = goal.into.is_none() && !stands && (self.stops || far < 2.0 * NEAR_M);
        if self.stops || goal.into.is_none() && far < NEAR_M {
            return Doing::default();
        }
        let mut angles = view_angles(0.0, atan2_deg(way[1], way[0]));
        angles[1] = angles[1].wrapping_sub(own.turned);
        Doing::steers(Command {
            angles,
            // The character slows down before it is there. With a smaller number than
            // this one it would not move at all.
            forward: (far * 40.0).clamp(40.0, 127.0) as i8,
            ..Command::default()
        })
    }
}

/// A player leaves the seat. The key is pressed again when nothing happened for two
/// seconds.
pub struct StandUp {
    player: usize,
    /// The inside of the ship.
    into: CellId,
    frames: u32,
}

impl StandUp {
    pub const fn of(player: usize) -> Self {
        Self::into(player, ABOARD)
    }

    /// The same in a ship whose inside is the cell `into`.
    pub const fn into(player: usize, into: CellId) -> Self {
        Self {
            player,
            into,
            frames: 0,
        }
    }

    pub fn next(&mut self, crew: &Crew) -> Doing {
        if (crew.own(self.player)).is_some_and(|own| own.cell == self.into) {
            return Doing::done();
        }
        self.frames += 1;
        let press = Command {
            buttons: buttons::USE,
            ..Command::default()
        };
        if self.frames % 250 == 1 {
            Doing::steers(press)
        } else {
            Doing::default()
        }
    }
}

/// The share of a full turn, from -1 to 1, that brings `own` closer to the
/// direction `nose` and turns its top to `top`. The order is that of
/// [`VehicleAxes::new`].
pub fn turn_to(own: DetQuat, nose: DVec3, top: DVec3) -> [f32; 3] {
    let into = own.inverse();
    let (nose, top) = (into.turn(nose), into.turn(top));
    let errors = [
        nose[2].atan2(nose[0]),
        nose[1].atan2(nose[0]),
        (-top[1]).atan2(top[2]),
    ];
    errors.map(|radians| (radians * 1.2).clamp(-1.0, 1.0) as f32)
}

/// The first player docks the ship by hand.
#[derive(Default)]
pub struct Docking {
    /// The key is not pressed again for so many frames.
    waits: u32,
}

impl Docking {
    pub fn next(&mut self, crew: &Crew) -> Result<Doing, String> {
        let crafts = crew.craft(crew.ship).zip(crew.craft(crew.station));
        let Some((mut own, mut hub)) = crafts else {
            return Ok(Doing::default());
        };
        let is_held = own.contact == Contact::Docked(crew.station, DOCK_FRONT);
        if !is_held {
            let late = crew.late(PILOT, SPACE);
            (own.body, hub.body) = (later(&own.body, late), later(&hub.body, late));
        }
        let (port, _) = port_of(&crew.catalog, &own, AIRLOCK)?;
        let (theirs, out) = port_of(&crew.catalog, &hub, DOCK_FRONT)?;
        let way: DVec3 = std::array::from_fn(|axis| theirs[axis] - port[axis]);
        let far = size(way);
        if is_held {
            // The port draws the ship in now.
            return Ok(Doing {
                is_done: far < 0.001,
                ..Doing::default()
            });
        }
        // The ship goes to a place one metre in front of the port, which moves
        // because the station turns.
        let arm: DVec3 = std::array::from_fn(|axis| theirs[axis] - hub.body.pos.metres()[axis]);
        let turn = hub.body.rot.turn(hub.body.spin.map(f64::from));
        let moves = sim_core::quat::cross(turn, arm);
        let slow = (2.5 / size(way)).min(0.8);
        let wanted: DVec3 = std::array::from_fn(|axis| {
            let drift = f64::from(hub.body.vel[axis]) + moves[axis];
            drift + (way[axis] + out[axis]) * slow
        });
        let vel = own.body.rot.inverse().turn(wanted);
        // The airlock is on the left side, so the ship lies across the port.
        let nose = hub.body.rot.turn([0.0, 1.0, 0.0]);
        let top = hub.body.rot.turn([0.0, 0.0, 1.0]);
        let ahead = vel[0] / if vel[0] >= 0.0 { 180.0 } else { 40.0 };
        let sticks = [ahead, -vel[1] / 40.0, vel[2] / 40.0]
            .map(|share| (share.clamp(-1.0, 1.0) * 127.0).round() as i8);
        let command = Command {
            forward: sticks[0],
            right: sticks[1],
            up: sticks[2],
            vehicle_axes: VehicleAxes::new(turn_to(own.body.rot, nose, top)),
            ..Command::default()
        };
        self.waits = self.waits.saturating_sub(1);
        if far < 2.0 && self.waits == 0 {
            self.waits = 150;
            return Ok(Doing::steers(holding(command, vehicle_buttons::DOCK)));
        }
        Ok(Doing::steers(command))
    }
}

/// The first player leaves the port and flies to the right, away from the station.
#[derive(Default)]
pub struct Leaving {
    frames: u32,
}

impl Leaving {
    pub fn next(&mut self, crew: &Crew) -> Result<Doing, String> {
        let crafts = crew.craft(crew.ship).zip(crew.craft(crew.station));
        let Some((own, hub)) = crafts else {
            return Ok(Doing::default());
        };
        self.frames += 1;
        if own.contact != Contact::Free {
            let press = holding(Command::default(), vehicle_buttons::DOCK);
            let presses = self.frames % 150 == 1;
            return Ok(Doing::steers(if presses {
                press
            } else {
                Command::default()
            }));
        }
        let (port, _) = port_of(&crew.catalog, &own, AIRLOCK)?;
        let (theirs, _) = port_of(&crew.catalog, &hub, DOCK_FRONT)?;
        let far = size(std::array::from_fn(|axis| theirs[axis] - port[axis]));
        if far > 60.0 {
            return Ok(Doing::done());
        }
        Ok(Doing::steers(Command {
            right: 100,
            ..Command::default()
        }))
    }
}

fn size(way: DVec3) -> f64 {
    sim_core::quat::dot(way, way).sqrt()
}

/// What the first player does otherwise than the pilot [`REGULAR`]. The player
/// never breaks away and aims better.
const HABITS: [(&str, f32); 4] = [
    ("break_m", f32::MIN),
    ("aim_error_deg", 0.0),
    ("reaction_ms", 150.0),
    ("turn_share", 1.0),
];

/// Open space, as the player imagines it.
struct Empty;

impl Surroundings for Empty {
    fn ray(&self, _: [f32; 3], _: [f32; 3]) -> Option<Touch> {
        None
    }

    fn sweep(&self, _: [f32; 3], _: [f32; 3], _: f32) -> Option<Touch> {
        None
    }

    fn is_clear(&self, _: [f32; 3], _: f32) -> bool {
        true
    }
}

/// The first player fights `enemy`. The player aims like the AI pilot that comes
/// with kjk, but sees everything late. The ship stands still and turns towards the
/// enemy, because two ships that fly at each other are past each other too soon.
pub struct Fighting {
    enemy: SimId,
    mind: CraftPilot,
    dice: SimRng,
    numbers: Vec<f32>,
    /// What the player did with the stick, each with the tick in which it works. The
    /// player knows what the ship will do with the orders that are still on their way.
    /// Without that the nose would swing to and fro around the enemy.
    given: VecDeque<(u64, [i16; 3])>,
}

impl Fighting {
    pub fn new(enemy: SimId, catalog: &VehicleCatalog) -> Result<Self, String> {
        let skill = (catalog.pilot(InternId::of(REGULAR))).ok_or("no such pilot")?;
        let mut numbers = skill.numbers.to_vec();
        for (name, value) in HABITS {
            let mut keys = skill.model.keys().iter();
            let at = keys.position(|key| key.name == name).ok_or("no such key")?;
            numbers[at] = value;
        }
        Ok(Self {
            enemy,
            mind: CraftPilot::new(skill.id, factions::NEUTRAL),
            dice: SimRng::new(7, 7),
            numbers,
            given: VecDeque::new(),
        })
    }

    /// The player's ship in the tick `works`, when the next order gets to the host.
    /// `craft` is what the player saw of it in the tick `seen`.
    fn own_ship(
        &mut self,
        catalog: &VehicleCatalog,
        craft: &CraftState,
        (seen, works): (u64, u64),
    ) -> Option<RigidState> {
        while self.given.get(1).is_some_and(|(tick, _)| *tick <= seen) {
            self.given.pop_front();
        }
        let mut body = craft.body?;
        let vehicle = catalog.vehicle(body.class)?;
        let tuning = catalog.tuning(vehicle.tuning(Medium::Vacuum))?;
        let step = HandlingStep {
            msec: TICK_MS,
            numbers: &tuning.numbers,
            vehicle,
            path: None,
            stats: craft.stats.as_ref()?,
            medium: Medium::Vacuum,
            gravity: [0.0; 3],
            around: &Empty,
            book: &rules::DEFAULTS,
        };
        for tick in seen + 1..works {
            let given = self.given.iter().rev().find(|(at, _)| *at <= tick);
            body.control.rotate = given.map_or([0; 3], |(_, rotate)| *rotate);
            tuning.model.step(&mut body, &step);
        }
        Some(body.body)
    }

    pub fn next(&mut self, crew: &Crew) -> Result<Doing, String> {
        let Some(space) = crew.sees(PILOT, SPACE) else {
            return Ok(Doing::default());
        };
        let skill = (crew.catalog.pilot(self.mind.skill)).ok_or("no such pilot")?;
        let late = crew.late(PILOT, SPACE);
        let mut seen: Vec<SeenCraft<'_>> = (space.crafts.iter())
            .filter_map(|(id, craft)| {
                let body = craft.body?;
                let vehicle = crew.catalog.vehicle(body.class)?;
                Some(SeenCraft {
                    id: *id,
                    body: later(&body.body, late),
                    vehicle,
                    is_foe: *id == self.enemy,
                    is_disabled: vehicle.is_disabled(craft.systems.as_ref()),
                })
            })
            .collect();
        let enemy = seen.iter().find(|craft| craft.id == self.enemy);
        if enemy.is_some_and(|enemy| enemy.is_disabled) {
            return Ok(Doing::done());
        }
        let Some(at) = seen.iter().position(|craft| craft.id == crew.ship) else {
            return Ok(Doing::default());
        };
        let ship = craft_in(space, crew.ship).ok_or("no ship")?;
        let works = crew.rig.host.tick() + ORDER_TICKS;
        let body = self.own_ship(&crew.catalog, ship, (space.tick, works));
        let own = SeenCraft {
            body: body.ok_or("the ship cannot fly")?,
            ..seen.remove(at)
        };
        let stats = ship.stats.ok_or("no stats")?;
        let gun = InternId::of("kjk.vehicles:part/light_laser_cannon");
        let shot = &(crew.catalog.gun(gun)).ok_or("no such gun")?.shot.record;
        let view = PilotView {
            now_ms: space.time_ms,
            numbers: &self.numbers,
            rules: PilotRules::of(&rules::RuleBook::defaults()),
            own,
            stats: &stats,
            guns: Some(GunReach {
                speed_m_s: shot.speed_m_s,
                reach_m: shot.speed_m_s * shot.life_ms as f32 / 1_000.0,
            }),
            others: &seen,
            orders: Orders::default(),
            // The players of this check have no missiles.
            locked: None,
            missile_m: None,
        };
        (skill.model).plan(&mut self.mind, &view, &mut self.dice);
        let steering = skill.model.steer(&self.mind, &view);
        let control = steering.control;
        self.given.push_back((works, control.rotate));
        let fires = steering.fires & triggers::FIRST != 0;
        let command = Command {
            buttons: if fires { buttons::ATTACK } else { 0 },
            vehicle_axes: VehicleAxes::new(
                (control.rotate).map(|rate| f32::from(rate) / f32::from(i16::MAX)),
            ),
            ..Command::default()
        };
        Ok(Doing::steers(command))
    }
}

/// The whole game of the two.
fn plays() -> Result<String, String> {
    let mut crew = Crew::gather()?;
    let mut said = Vec::new();

    // The ship flies to the station while the second player walks to the airlock.
    let (mut docking, mut stand_up) = (Docking::default(), StandUp::of(WALKER));
    let mut stands = false;
    let mut walk = Walk::along(&[to([-5.0, 0.0]), to([3.0, 0.4])]);
    let took = crew.play("docking", 60.0, |crew| {
        let rises = if stands {
            Doing::done()
        } else {
            stand_up.next(crew)
        };
        stands = rises.is_done;
        let walks = if stands { walk.next(crew) } else { rises };
        Ok([docking.next(crew)?, walks])
    })?;
    said.push(format!("docked after {took:.0} s"));

    // Through the airlock into the station.
    let mut walk = Walk::along(&[through([3.0, 4.2], INSIDE), to([30.0, 0.5])]);
    crew.play("the way into the station", 30.0, |crew| {
        Ok([Doing::done(), walk.next(crew)])
    })?;
    let bytes = crew.save_and_load()?;
    let there = crew.own(WALKER).ok_or("no character after loading")?;
    let off = (there.at[0] - 30.0).hypot(there.at[1] - 0.5);
    if there.cell != INSIDE || off > 2.0 * NEAR_M {
        return Err(format!(
            "after loading the second player is at {:.2?} in {:?}",
            there.at, there.cell
        ));
    }
    said.push(format!(
        "a saved game of {} KB loaded",
        bytes.div_ceil(1_000)
    ));
    let mut walk = Walk::along(&[
        to([36.0, 0.0]),
        through([39.3, 0.0], ABOARD),
        to([3.0, 0.4]),
    ]);
    crew.play("the way back", 40.0, |crew| {
        Ok([Doing::done(), walk.next(crew)])
    })?;

    // The fight. The second player walks up and down the whole time.
    let mut leaving = Leaving::default();
    crew.play("leaving the port", 30.0, |crew| {
        Ok([leaving.next(crew)?, Doing::done()])
    })?;
    let enemy = crew.meet_enemy()?;
    let whole = crew.hull(crew.ship).ok_or("no hull")?;
    let mut fighting = Fighting::new(enemy, &crew.catalog)?;
    let mut walk = Walk::along(&[]);
    let took = crew.play("the fight", 180.0, |crew| {
        if walk.goals.is_empty() {
            walk = Walk::along(&[to([-6.0, 0.0]), to([4.0, 0.8])]);
        }
        let fights = fighting.next(crew)?;
        let walks = match fights.is_done {
            true => Doing::done(),
            false => walk.next(crew),
        };
        Ok([fights, walks])
    })?;
    let hull = crew.hull(crew.ship).ok_or("no hull")?;
    said.push(format!(
        "the enemy was out of action after {took:.0} s, which cost {} of {whole} hull points",
        whole - hull
    ));

    // The ship flies on in curves at full speed. The second player walks to the back
    // of it and then sits down again.
    let mut walk = Walk::along(&[to([-6.0, 0.0]), to([5.0, -0.6])]);
    let curves = turning(ahead(1.0), [0.15, 0.35, 0.3]);
    let mut waits = 0;
    let vehicle = crew.ship;
    crew.play("sitting down", 30.0, |crew| {
        if crew.own(WALKER).is_some_and(|own| own.cell == SPACE) {
            return Ok([Doing::done(), Doing::done()]);
        }
        let mut walks = walk.next(crew);
        if std::mem::take(&mut walks.is_done) {
            waits += 1;
            walks.asks = (waits % 250 == 1).then_some(Action::EnterSeat {
                vehicle,
                seat: COPILOT_SEAT,
            });
        }
        Ok([Doing::steers(curves), walks])
    })?;
    let [speed, turn] = crew.fastest;
    said.push(format!(
        "the second player walked in a ship with up to {speed:.0} m/s and {turn:.0} degrees per second and was at most {:.1} mm off its floor",
        crew.off_floor_m * 1_000.0
    ));

    let sent = crew.sent();
    said.push(format!("{sent:.0?} KB/s to the players"));
    let (crossings, woke) = (crew.rig.crossings, crew.woke);
    said.push(format!(
        "{crossings} changes of cell, and a cell was stored and used again {woke} times"
    ));
    let fine = crossings == 4 && hull > 0 && crew.off_floor_m < 0.01;
    let mut probes = Probes::default();
    crew.rig
        .end(&mut probes, "a crew", "", fine, &said.join(". "));
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

/// The probe group `vehicle crew`.
pub fn probes() -> Checks {
    vec![(
        "two players fly, dock, walk, load and fight with 250 ms of delay",
        plays(),
    )]
}
