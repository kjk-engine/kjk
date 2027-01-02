//! Checks of the whole way to somebody else's ship. The players put it out of action or break into
//! it, go through the doorway, fight the crew, take the controls and fly away with it. Then the
//! game is saved and loaded, and the ship docks somewhere.
//!
//! The rooms of the ships are those that the universe makes by itself, as in a game.

use std::sync::Arc;

use collision::BoxWorld;
use sim::action::Action;
use sim::math::atan2_deg;
use sim::module::Repute;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::walk::{Walker, WalkerExt as _, floor_to_origin};
use sim::{
    Command, ObjectState, Seat, Snapshot, SnapshotHash, StepReason, TickInput, Universe,
    UniverseHead, UniverseLoadPolicy, buttons,
};
use sim_core::math::{Vec3, sub};
use sim_core::universe::FrameMotion;
use sim_core::{CellId, CraftPos, InternId, SimId};
use sim_world::combat::sheet::{Sheet, factions};
use sim_world::craft::{
    AttachSlot, Contact, CraftPilot, CraftState, Order, RigidState, vehicle_buttons,
};
use sim_world::motion::MotionState;
use sim_world::notice::Notice;
use vehicle_api::DockPort;

use crate::docks::{FLOOR_M, STATION, level_of};
use crate::forced::POD;
use crate::guns::{firing, put_as};
use crate::helm::{BRIDGE, FRIGATE};
use crate::openings::{axes, middle, seen};
use crate::rooms::drive_in;
use crate::scripts::library;
use crate::{COURIER, Drive, TICK_MS, TICKS_A_SECOND, ahead, holding, length, soles, vehicles};

/// The player who takes the controls, the one who helps, and the one to whom a ship belongs.
const CAPTAIN: Seat = Seat(0);
const MATE: Seat = Seat(1);
const OWNER: Seat = Seat(2);

const PILOT: u8 = 0;
const COPILOT: u8 = 1;

/// The most cells of the game.
const MOST_CELLS: u16 = 8;

/// How far apart two ports are when a pilot presses the key for docking, in metres.
const GAP_M: f64 = 2.0;

/// How far a dock port is over the floor of its doorway, in metres.
const PORT_UP_M: f32 = 1.25;

/// The hit points of a member of the crew who loses, and of one who wins. A fighter has them in
/// hundredths.
const WEAK: i32 = 3 * POINT;
const STRONG: i32 = 2_000 * POINT;
const POINT: i32 = 100;

/// How long nobody sits at the controls of a ship that was taken.
const EMPTY_S: f32 = 10.0;

/// How close somebody has to be to hit somebody else with bare hands, in metres.
const REACH_M: f32 = 1.3;

/// A script that uses vehicles. Open space keeps the scripts when one of them does that.
const COUNTS: &str = r#"Number("ships", GetIsVehicle(GetFirstVehicle()));"#;
/// The order of somebody in the crew of the enemy. In an area with scripts, creatures attack only
/// when a script tells them to.
const ATTACKS: &str = "ActionAttack(GetFirstPC());";

/// Some players in open space, with the ships that the check puts there.
struct Crews {
    drive: Drive,
    /// The characters of the players by their seats.
    who: Vec<SimId>,
    hash: SnapshotHash,
}

/// The pilot `skill` of an enemy, who carries out `order`.
fn enemy_pilot(skill: &str, order: Order) -> Option<CraftPilot> {
    Some(CraftPilot {
        order,
        ..CraftPilot::new(InternId::of(skill), factions::HOSTILE_1)
    })
}

/// The part of `craft` in the hardpoint `at`.
fn part<'a>(craft: &'a mut CraftState, at: &str) -> Option<&'a mut sim_world::craft::FittedPart> {
    let at = InternId::of(at);
    let systems = craft.systems.as_mut()?;
    systems.parts.iter_mut().find(|part| part.hardpoint == at)
}

fn heading(way: Vec3) -> f32 {
    atan2_deg(way[1], way[0])
}

/// `state` turned to `yaw` in degrees, with `command`.
fn looking(state: &MotionState, yaw: f32, command: Command) -> Command {
    let mut angles = view_angles(0.0, yaw);
    angles[1] = angles[1].wrapping_sub(state.view_offset[1]);
    Command { angles, ..command }
}

impl Crews {
    fn new(seats: u8) -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        // Open space and the rooms have the tables and the scripts of the area that the ships left.
        let mut module = crate::empty_module()?;
        module.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
        let area = level_of("port", BoxWorld::new(), &catalog)
            .with_module(module)
            .with_scripts(library(&[("counts", COUNTS), ("attacks", ATTACKS)])?)
            .with_stage_plugins(combat_builtin::stage_plugins());
        let mut drive = drive_in(&area.as_open_space(), MOST_CELLS, seats)?;
        drive.universe.set_space_lives(true);
        let snapshot = drive.snapshot()?;
        let who = (0..seats).map(|nth| Some(snapshot.body(Seat(nth))?.id));
        let who = who.collect::<Option<_>>().ok_or("a player is gone")?;
        Ok(Self {
            drive,
            who,
            hash: SnapshotHash([0; 32]),
        })
    }

    /// Puts the vehicle `name` around the players `crew`, who sit down in its first seats.
    fn seats_in(&mut self, name: &str, crew: &[Seat]) -> Result<SimId, String> {
        let first = *crew.first().ok_or("nobody gets in")?;
        let from = soles(&self.person(first)?.1);
        let vehicle = self.drive.catalog().vehicle(InternId::of(name));
        let seat = vehicle.ok_or("there is no such ship")?.seats[0].record.at;
        let at = [
            from[0] - seat[0],
            from[1] - seat[1],
            from[2] - seat[2] + 0.6,
        ];
        let ship = put_as(&mut self.drive, name, at, (0.0, [0.0; 3]), |_| {})?;
        let mut input = TickInput::default();
        for (seat, nth) in crew.iter().zip(0..) {
            let vehicle = ship;
            input.act(*seat, Action::EnterSeat { vehicle, seat: nth });
        }
        self.tick(input);
        self.waits(1.0);
        for (seat, nth) in crew.iter().zip(0..) {
            if self.seat_of(*seat)? != Some((ship, nth)) {
                return Err(format!("{seat:?} has no seat in {name}: {:?}", self.told()));
            }
        }
        Ok(ship)
    }

    /// A tick in which every player sends a command, as everybody with a connection does.
    fn tick(&mut self, input: TickInput) {
        let input = self.of_everybody(input);
        self.hash = self.drive.tick(&input).universe_hash();
    }

    fn of_everybody(&self, mut input: TickInput) -> TickInput {
        for nth in 0..self.who.len() as u8 {
            if input.get(Seat(nth)).is_none() {
                input.insert(Seat(nth), Command::default());
            }
        }
        input
    }

    fn does(&mut self, commands: &[(Seat, Command)]) {
        let mut input = TickInput::default();
        for (seat, command) in commands {
            input.insert(*seat, *command);
        }
        self.tick(input);
    }

    fn run(&mut self, commands: &[(Seat, Command)], seconds: f32) {
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            self.does(commands);
        }
    }

    fn waits(&mut self, seconds: f32) {
        self.run(&[], seconds);
    }

    /// Lets time pass until `is_so`. The answer is after how many seconds that was.
    fn until(
        &mut self,
        what: &str,
        most_s: u64,
        mut is_so: impl FnMut(&mut Self) -> Result<bool, String>,
    ) -> Result<f32, String> {
        for tick in 0..most_s * TICKS_A_SECOND {
            if is_so(self)? {
                return Ok(tick as f32 / TICKS_A_SECOND as f32);
            }
            self.waits(1.0 / TICKS_A_SECOND as f32);
        }
        Err(format!(
            "{what} did not happen in {most_s} s: {:?}",
            self.told()
        ))
    }

    fn told(&mut self) -> Vec<(Seat, Notice)> {
        let mut all = Vec::new();
        for cell in self.drive.universe.active_cell_ids() {
            let told = self.drive.universe.cell_mut(cell);
            all.extend(told.into_iter().flat_map(|cell| cell.take_notices()));
        }
        all
    }

    fn craft(&mut self, id: SimId) -> Result<CraftState, String> {
        let state = self.drive.universe.craft(id);
        state.ok_or_else(|| format!("the craft {} is gone", id.0))
    }

    fn body(&mut self, id: SimId) -> Result<RigidState, String> {
        Ok(self.craft(id)?.body.ok_or("the craft has no body")?.body)
    }

    fn change(&mut self, id: SimId, change: impl FnOnce(&mut CraftState)) -> Result<(), String> {
        let home = self.drive.universe.entity_cell(id);
        let home = home.ok_or("the craft is in no cell")?;
        let cell = self.drive.universe.cell_mut(home).ok_or("no cell")?;
        cell.sim_mut().change_craft(id, change);
        Ok(())
    }

    fn is_disabled(&mut self, id: SimId) -> Result<bool, String> {
        let craft = self.craft(id)?;
        let class = craft.body.ok_or("the craft has no body")?.class;
        let vehicle = self
            .drive
            .catalog()
            .vehicle(class)
            .ok_or("an unknown craft")?;
        Ok(vehicle.is_disabled(craft.systems.as_ref()))
    }

    /// Whether an AI pilot of the enemy flies the craft as soon as nobody else does.
    fn is_the_enemys(&mut self, id: SimId) -> Result<bool, String> {
        let pilot = self.craft(id)?.pilot;
        Ok(pilot.is_some_and(|pilot| !pilot.party && pilot.faction == factions::HOSTILE_1))
    }

    /// All the points of the hull and the shields of a craft.
    fn strength(&mut self, id: SimId) -> Result<i32, String> {
        let systems = self.craft(id)?.systems.ok_or("the craft has no parts")?;
        Ok(systems.hull + systems.shields.iter().sum::<i32>())
    }

    /// The cell of the character `who` and how it stands there.
    fn stands(&mut self, who: SimId) -> Result<(CellId, MotionState), String> {
        let universe = &mut self.drive.universe;
        let home = universe.entity_cell(who).ok_or("a character is gone")?;
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        let state = cell.entity(who).and_then(|entity| entity.player);
        Ok((home, state.ok_or("a character has no body")?))
    }

    fn id(&self, seat: Seat) -> SimId {
        self.who[usize::from(seat.0)]
    }

    fn person(&mut self, seat: Seat) -> Result<(CellId, MotionState), String> {
        self.stands(self.id(seat))
    }

    /// The hit points of a character. Somebody who is gone has none.
    fn hit_points(&mut self, who: SimId) -> i32 {
        let universe = &mut self.drive.universe;
        let home = universe.entity_cell(who);
        let cell = home.and_then(|home| universe.cell_mut(home));
        let fighter = cell.and_then(|cell| cell.entity(who)?.fighter);
        fighter.map_or(0, |fighter| fighter.hp)
    }

    /// The craft and the seat in which a player sits.
    fn seat_of(&mut self, seat: Seat) -> Result<Option<(SimId, u8)>, String> {
        let who = self.id(seat);
        let on = self.drive.universe.craft(who);
        let on = on.and_then(|state| state.attached);
        Ok(on.and_then(|on| match on.slot {
            AttachSlot::Seat(nth) => Some((on.parent, nth)),
            _ => None,
        }))
    }

    /// The room inside of a ship.
    fn room(&self, ship: SimId) -> Option<CellId> {
        let universe = &self.drive.universe;
        let mut rooms = universe.rooms().into_keys();
        rooms.find(|room| {
            let motion = universe.frames().get(room).map(|frame| frame.motion);
            matches!(motion, Some(FrameMotion::Anchored { entity, .. }) if entity == ship)
        })
    }

    fn needs_room(&mut self, ship: SimId) -> Result<CellId, String> {
        self.until("a room in a ship", 5, |crews| {
            Ok(crews.room(ship).is_some())
        })?;
        self.room(ship).ok_or("the room is gone".into())
    }

    /// The hit points of some characters as a player reads them.
    fn points_of(&mut self, who: &[SimId]) -> Vec<f32> {
        let points = |who: &SimId| self.hit_points(*who) as f32 / POINT as f32;
        who.iter().map(points).collect()
    }

    /// A member of the crew of the enemy who stands at `place` in the room of `ship`.
    fn mans(&mut self, ship: SimId, place: [f32; 3], points: i32) -> Result<SimId, String> {
        let room = self.needs_room(ship)?;
        let origin = floor_to_origin(place);
        let made = self.drive.universe.spawn_npc_in_cell(
            room,
            "CREW",
            "n_crew",
            origin,
            points,
            factions::HOSTILE_1,
        );
        let made = made.ok_or("no number is left")?;
        // A creature loses the hit points above the maximum of its sheet in its first step.
        let sheet = Sheet {
            max_hp: u16::try_from(points / POINT).map_err(|error| error.to_string())?,
            faction: factions::HOSTILE_1,
            ..Sheet::commoner()
        };
        let cell = self.drive.universe.cell_mut(room).ok_or("no cell")?;
        let gets_sheet = |snapshot: &mut Snapshot| {
            let own = snapshot.entities.iter_mut().find(|own| own.id == made);
            if let Some(own) = own {
                own.sheet = Some(sheet);
            }
        };
        let done = cell.sim_mut().change(gets_sheet);
        done.map_err(|error| format!("{error:?}"))?;
        Ok(made)
    }

    /// Somebody in the crew of the enemy attacks the player who is in the same room.
    fn attacks(&mut self, member: SimId) -> Result<(), String> {
        let room = self.drive.universe.entity_cell(member);
        let room = room.ok_or("the crew is gone")?;
        self.drive.calls(room, "attacks", member)
    }

    /// The first port of a craft, or the first place where boarders can break in.
    fn port(&mut self, craft: SimId, is_breach: bool) -> Result<DockPort, String> {
        let class = self
            .craft(craft)?
            .body
            .ok_or("the craft has no body")?
            .class;
        let vehicle = self
            .drive
            .catalog()
            .vehicle(class)
            .ok_or("an unknown craft")?;
        let port = vehicle.docks().find(|port| port.is_breach == is_breach);
        port.ok_or("the craft has no such port".into())
    }

    /// Puts `craft` in front of `port` of the craft `other`. Its own port looks at that one from
    /// 2 m away.
    fn puts_before(&mut self, craft: SimId, other: SimId, port: &DockPort) -> Result<(), String> {
        let own = self.port(craft, false)?;
        let there = self.body(other)?;
        let local = own.held_by(port).ok_or("the port is out of reach")?;
        let held = there.carry(&local).ok_or("the port is out of reach")?;
        let out = there.rot.turn(port.out()).map(|part| part * GAP_M);
        let pos = held.pos.past(out).ok_or("the port is out of reach")?;
        self.change(craft, |craft| {
            if let Some(craft) = &mut craft.body {
                craft.body = RigidState { pos, ..held };
            }
        })
    }

    /// Puts `craft` at the place `at` of the craft `other`, in metres. It looks the same way.
    fn puts_behind(&mut self, craft: SimId, other: SimId, at: [f32; 3]) -> Result<(), String> {
        let there = self.body(other)?;
        let at = CraftPos::from_metres(there.point(at)).ok_or("the place is out of reach")?;
        self.change(craft, |craft| {
            if let Some(craft) = &mut craft.body {
                craft.body = RigidState { pos: at, ..there };
            }
        })
    }

    /// The pilot `seat` of `craft` docks at `port` of `other`, right in front of it.
    fn docks(
        &mut self,
        seat: Seat,
        craft: SimId,
        (other, port): (SimId, DockPort),
    ) -> Result<(), String> {
        self.puts_before(craft, other, &port)?;
        self.does(&[(seat, holding(Command::default(), vehicle_buttons::DOCK))]);
        self.waits(0.1);
        let contact = self.craft(craft)?.body.map(|body| body.contact);
        match contact {
            Some(Contact::Docked(at, number)) if at == other && number == port.number => Ok(()),
            _ => {
                let own = self.port(craft, false)?.at.pos.metres_f32();
                let theirs = port.at.pos.metres_f32();
                let ways = [(self.body(craft)?, own), (self.body(other)?, theirs)];
                let [here, there] = ways.map(|(body, at)| body.point(at));
                let apart: Vec3 = std::array::from_fn(|axis| (there[axis] - here[axis]) as f32);
                Err(format!(
                    "the port took nobody: {contact:?}, {:?}. The ports are {:.1} m apart, and they move with {:.1} and {:.1} m/s. At the ship are {:?}",
                    self.told(),
                    length(apart),
                    length(ways[0].0.vel),
                    length(ways[1].0.vel),
                    self.docked_at(other)?,
                ))
            }
        }
    }

    /// The crafts at the ports of `ship`, and where they are docked.
    fn docked_at(&mut self, ship: SimId) -> Result<Vec<(SimId, u8)>, String> {
        let crafts = self.drive.snapshot()?.crafts;
        let docked = crafts
            .iter()
            .filter_map(|(id, craft)| match craft.body?.contact {
                Contact::Docked(at, number) if at == ship => Some((*id, number)),
                _ => None,
            });
        Ok(docked.collect())
    }

    /// The pilot `seat` of `craft` leaves the port that holds it.
    fn undocks(&mut self, seat: Seat, craft: SimId) -> Result<(), String> {
        self.does(&[(seat, holding(Command::default(), vehicle_buttons::DOCK))]);
        self.waits(0.5);
        match self.craft(craft)?.body.map(|body| body.contact) {
            Some(Contact::Docked(..)) | None => {
                Err(format!("the ship stays at the port: {:?}", self.told()))
            }
            Some(_) => Ok(()),
        }
    }

    fn gets_up(&mut self, seat: Seat, into: SimId) -> Result<(), String> {
        let press = Command {
            buttons: buttons::USE,
            ..Command::default()
        };
        self.does(&[(seat, press)]);
        self.waits(0.3);
        let (home, state) = self.person(seat)?;
        if Some(home) == self.room(into) && self.seat_of(seat)?.is_none() {
            return Ok(());
        }
        let at = soles(&state);
        Err(format!(
            "{seat:?} is in {home:?} at {at:.1?}: {:?}",
            self.told()
        ))
    }

    /// Asks for the seat `nth` of `vehicle`. The answer is whether the player sits there then.
    fn asks_for(&mut self, seat: Seat, vehicle: SimId, nth: u8) -> Result<bool, String> {
        let mut input = TickInput::default();
        input.act(seat, Action::EnterSeat { vehicle, seat: nth });
        self.tick(input);
        self.waits(0.5);
        Ok(self.seat_of(seat)? == Some((vehicle, nth)))
    }

    fn sits_down(&mut self, seat: Seat, vehicle: SimId, nth: u8) -> Result<(), String> {
        if self.asks_for(seat, vehicle, nth)? {
            return Ok(());
        }
        let at = soles(&self.person(seat)?.1);
        Err(format!(
            "{seat:?} at {at:.1?} does not get the seat {nth}: {:?}",
            self.told()
        ))
    }

    /// What a player presses to walk to `goal` in the cell where the player is. There is nothing
    /// when the player is there.
    fn step_to(&mut self, seat: Seat, walker: &mut Walker) -> Result<Option<Command>, String> {
        let (cell, state) = self.person(seat)?;
        let cell = self.drive.universe.cell(cell).ok_or("no cell")?;
        let level = cell.sim().level();
        if walker.arrived_with_rules(level, &state, &rules::DEFAULTS) {
            return Ok(None);
        }
        let now_ms = self.drive.tick * u64::from(TICK_MS);
        let no_state = |_: u32| ObjectState::default();
        Ok(Some(walker.command(level, &state, now_ms, &no_state)))
    }

    /// A player walks to `goal` in the room, in metres.
    fn walks(&mut self, seat: Seat, goal: [f32; 3]) -> Result<(), String> {
        let mut walker = Walker::new(floor_to_origin(goal));
        let start = self.person(seat)?.0;
        for _ in 0..60 * TICKS_A_SECOND {
            if self.person(seat)?.0 != start {
                return Err(format!("{seat:?} left the room on the way to {goal:?}"));
            }
            let Some(command) = self.step_to(seat, &mut walker)? else {
                return Ok(());
            };
            self.does(&[(seat, command)]);
        }
        let at = soles(&self.person(seat)?.1);
        Err(format!("{seat:?} stops at {at:.1?} on the way to {goal:?}"))
    }

    /// The place on the floor of the room `here` that is `back_m` in front of the doorway to the
    /// room `there`, and the way through this doorway.
    fn doorway(
        &mut self,
        (here, there): (CellId, CellId),
        back_m: f32,
    ) -> Result<([f32; 3], Vec3), String> {
        self.until("the doorway", 20, |crews| {
            let openings = seen(&crews.drive.universe, here);
            Ok(openings.iter().any(|one| one.cell == there))
        })?;
        let openings = seen(&self.drive.universe, here);
        let opening = openings.iter().find(|one| one.cell == there);
        let opening = opening.ok_or("there is no doorway")?;
        let (at, out) = (middle(opening), axes(opening)[0]);
        let floor = at[2] - PORT_UP_M;
        let place = [at[0] - back_m * out[0], at[1] - back_m * out[1], floor];
        Ok((place, out))
    }

    /// A player walks through the doorway from the ship that they are in to the ship `to`.
    fn goes_over(&mut self, seat: Seat, to: SimId) -> Result<(), String> {
        let there = self.needs_room(to)?;
        let here = self.person(seat)?.0;
        let (place, out) = self.doorway((here, there), 1.3)?;
        self.walks(seat, place)?;
        for _ in 0..5 * TICKS_A_SECOND {
            let (cell, state) = self.person(seat)?;
            if cell == there {
                return Ok(());
            }
            self.does(&[(seat, looking(&state, heading(out), ahead(1.0)))]);
        }
        let at = soles(&self.person(seat)?.1);
        Err(format!(
            "{seat:?} stops in front of the doorway at {at:.2?}"
        ))
    }

    /// The players `fighters` go to the nearest of `foes` in their room and hit it with their bare
    /// hands. Each of them begins after some seconds. It ends when one side is down. The answer
    /// is how long that takes.
    fn fights(
        &mut self,
        fighters: &[(Seat, u64)],
        foes: &[SimId],
        most_s: u64,
    ) -> Result<f32, String> {
        let mut walkers: Vec<Option<Walker>> = vec![None; fighters.len()];
        for tick in 0..most_s * TICKS_A_SECOND {
            let up: Vec<SimId> = (foes.iter().copied())
                .filter(|foe| self.hit_points(*foe) > 0)
                .collect();
            let mut is_over = true;
            let mut commands = Vec::new();
            for ((seat, after_s), walker) in fighters.iter().zip(&mut walkers) {
                let who = self.id(*seat);
                if self.hit_points(who) <= 0 {
                    continue;
                }
                is_over = false;
                if tick < after_s * TICKS_A_SECOND {
                    continue;
                }
                let (cell, state) = self.person(*seat)?;
                let own = soles(&state);
                let mut nearest: Option<(f32, Vec3)> = None;
                for foe in &up {
                    let (there, other) = self.stands(*foe)?;
                    let way = sub(soles(&other), own);
                    let far = length(way);
                    if there == cell && nearest.is_none_or(|(least, _)| far < least) {
                        nearest = Some((far, way));
                    }
                }
                let Some((far, way)) = nearest else {
                    continue;
                };
                if far > REACH_M {
                    if walker.is_none() || tick % (TICKS_A_SECOND / 4) == 0 {
                        let goal = std::array::from_fn(|axis| own[axis] + way[axis]);
                        *walker = Some(Walker::new(floor_to_origin(goal)));
                    }
                    if let Some(walker) = walker {
                        let command = self.step_to(*seat, walker)?;
                        commands.extend(command.map(|command| (*seat, command)));
                    }
                    continue;
                }
                // A click every half a second.
                let hits = tick % (TICKS_A_SECOND / 2) < 4;
                let command = Command {
                    buttons: if hits { buttons::ATTACK } else { 0 },
                    ..Command::default()
                };
                commands.push((*seat, looking(&state, heading(way), command)));
            }
            if up.is_empty() || is_over {
                return Ok(tick as f32 / TICKS_A_SECOND as f32);
            }
            self.does(&commands);
        }
        let points = self.points_of(foes);
        let own: Vec<SimId> = fighters.iter().map(|(seat, _)| self.id(*seat)).collect();
        let own = self.points_of(&own);
        Err(format!(
            "the fight goes on after {most_s} s. The players have {own:?} hit points, and the others {points:?}"
        ))
    }

    /// The game is saved, and the loaded one goes on with it for some seconds in the same way.
    /// The check goes on with the loaded one.
    fn saves(&mut self, commands: &[(Seat, Command)], seconds: u64) -> Result<(), String> {
        let bytes = self.drive.universe.to_head().encode();
        let head = UniverseHead::decode(&bytes).map_err(|error| error.to_string())?;
        let space = self.drive.level.clone();
        let loaded = Universe::from_head(&head, |_| space.clone(), UniverseLoadPolicy::default());
        let mut loaded = loaded.map_err(|error| error.to_string())?.universe;
        if loaded.to_head().encode() != bytes {
            return Err("a loaded game is not the same as the saved one".into());
        }
        let mut input = TickInput::default();
        for (seat, command) in commands {
            input.insert(*seat, *command);
        }
        let input = self.of_everybody(input);
        for tick in 0..seconds * TICKS_A_SECOND {
            self.tick(input.clone());
            let step = loaded.step(self.drive.tick, &input, TICK_MS, StepReason::Authority);
            if step.universe_hash() != self.hash {
                return Err(format!("the loaded game differs after {tick} ticks"));
            }
        }
        self.drive.universe = loaded;
        Ok(())
    }

    /// How fast a craft flies after its pilot `seat` flew straight on for some seconds.
    fn flies(&mut self, seat: Seat, craft: SimId, seconds: f32) -> Result<f32, String> {
        self.run(&[(seat, ahead(1.0))], seconds);
        Ok(length(self.body(craft)?.vel))
    }
}

/// The names of what is not as it has to be.
#[derive(Default)]
struct Wrong(Vec<String>);

impl Wrong {
    fn expect(&mut self, what: &str, is_so: bool) {
        if !is_so {
            self.0.push(what.into());
        }
    }
}

/// The place `at` metres from `body` along the axes of the cell.
fn beside(body: &RigidState, at: Vec3) -> [f32; 3] {
    let middle = body.pos.metres_f32();
    std::array::from_fn(|axis| middle[axis] + at[axis])
}

fn holds(at: [f32; 3]) -> Result<Order, String> {
    let at = CraftPos::from_metres(at.map(f64::from));
    Ok(Order::Hold(at.ok_or("the place is out of reach")?))
}

/// Two players shoot at a frigate until it is out of action, dock at it, beat its crew, repair it
/// and fly it.
fn shot_and_taken() -> Result<String, String> {
    let mut wrong = Wrong::default();
    let mut crews = Crews::new(2)?;
    let own = crews.seats_in(COURIER, &[CAPTAIN, MATE])?;
    let at = beside(&crews.body(own)?, [400.0, 0.0, 0.0]);
    let order = holds(at)?;
    let prize = put_as(&mut crews.drive, FRIGATE, at, (0.0, [0.0; 3]), |craft| {
        craft.pilot = enemy_pilot("kjk.vehicles:pilot/captain", order);
        for (at, integrity) in [("reactor", 0), ("engine_right", 0), ("engine_left", 40)] {
            if let Some(part) = part(craft, at) {
                part.integrity = integrity;
            }
        }
        if let Some(systems) = &mut craft.systems {
            systems.shields = [0; 4];
        }
    })?;
    let mut shots_s = 0.0;
    while !crews.is_disabled(prize)? {
        if shots_s > 20.0 {
            let systems = crews.craft(prize)?.systems.ok_or("no parts")?;
            let parts = systems.parts.iter().map(|part| part.integrity);
            return Err(format!(
                "the frigate still works. It has {} hull points and the shields {:?}, and its parts have {:?}",
                systems.hull,
                systems.shields,
                parts.collect::<Vec<_>>()
            ));
        }
        // The courier stays behind the left engine, which is the last part that works.
        crews.puts_behind(own, prize, [-150.0, 9.0, 1.2])?;
        for _ in 0..TICKS_A_SECOND / 4 {
            // The engineer of the frigate repairs the part that is damaged the most, and one ship
            // hits one part at a time. Two more ships would keep these parts down.
            crews.change(prize, |craft| {
                for at in ["reactor", "engine_right"] {
                    if let Some(part) = part(craft, at) {
                        part.integrity = 0;
                    }
                }
            })?;
            crews.does(&[(CAPTAIN, firing())]);
        }
        shots_s += 0.25;
    }
    let port = crews.port(prize, false)?;
    crews.docks(CAPTAIN, own, (prize, port))?;
    let foes = [
        crews.mans(prize, [42.0, 5.0, FLOOR_M], WEAK)?,
        crews.mans(prize, [30.0, 0.0, FLOOR_M], WEAK)?,
        crews.mans(prize, [-34.0, 0.0, 14.0], WEAK)?,
    ];

    // The captain goes over first, and the mate joins the fight later.
    crews.gets_up(CAPTAIN, own)?;
    crews.goes_over(CAPTAIN, prize)?;
    let first_s = crews.fights(&[(CAPTAIN, 0)], &foes[..1], 60)?;
    crews.gets_up(MATE, own)?;
    crews.goes_over(MATE, prize)?;
    let both = [(CAPTAIN, 0), (MATE, 0)];
    let then_s = crews.fights(&both, &foes[1..], 180)?;
    let points = crews.points_of(&[crews.id(CAPTAIN), crews.id(MATE)]);
    wrong.expect("a player fell", points.iter().all(|points| *points > 0.0));

    // The captain sits down at the controls, and the mate repairs the ship.
    crews.walks(CAPTAIN, [-34.0, 1.2, 14.0])?;
    crews.sits_down(CAPTAIN, prize, BRIDGE)?;
    let repairs = Command {
        buttons: buttons::USE_HELD,
        ..Command::default()
    };
    for place in [[-60.0, 3.0, FLOOR_M], [-86.0, 9.0, FLOOR_M]] {
        crews.walks(MATE, place)?;
        crews.run(&[(MATE, repairs)], 10.0);
    }
    wrong.expect("the repaired ship works", !crews.is_disabled(prize)?);
    let fast = crews.flies(CAPTAIN, prize, 6.0)?;
    wrong.expect("the taken ship flies", fast > 1.0);

    // The mate walks back while the ship flies, and leaves with the courier.
    crews.goes_over(MATE, own)?;
    crews.walks(MATE, [5.4, 0.6, FLOOR_M])?;
    crews.sits_down(MATE, own, PILOT)?;
    crews.undocks(MATE, own)?;
    crews.run(&[(MATE, ahead(1.0))], 4.0);
    crews.waits(1.0);

    // Nobody is at the controls any more. The old crew does not come back.
    let whole = crews.strength(own)?;
    crews.gets_up(CAPTAIN, prize)?;
    crews.waits(EMPTY_S);
    let lost = whole - crews.strength(own)?;
    wrong.expect(
        "the taken ship belongs to the enemy again after the captain got up",
        !crews.is_the_enemys(prize)?,
    );
    wrong.expect("the taken ship shoots at the mate", lost <= 0);
    crews.saves(&[], 5)?;
    crews.sits_down(CAPTAIN, prize, BRIDGE)?;
    crews.saves(&[(CAPTAIN, ahead(1.0))], 5)?;

    // The courier can dock at the taken ship, which is in working order.
    let port = crews.port(prize, false)?;
    let docked = crews.docks(MATE, own, (prize, port));
    wrong.expect(
        &format!("the taken ship lets the mate dock: {docked:?}"),
        docked.is_ok(),
    );
    check(
        wrong.0.is_empty(),
        format!(
            "The frigate was out of action after {shots_s:.1} s of shots. The captain beat the first of the crew in {first_s:.1} s, and both players beat the other two in {then_s:.1} s. They had {points:?} hit points then. The repaired frigate flew with {fast:.1} m/s. The courier lost {lost} points while nobody sat at the controls. Wrong: {:?}",
            wrong.0
        ),
    )
}

/// A courier of the enemy with its pilot and two of its crew, and two players in a boarding pod at
/// its hull. The answer has the ship, the pod and the crew.
fn boarders(crews: &mut Crews, points: i32) -> Result<(SimId, SimId, [SimId; 2]), String> {
    let pod = crews.seats_in(POD, &[CAPTAIN, MATE])?;
    let at = beside(&crews.body(pod)?, [60.0, 60.0, 0.0]);
    let order = holds(at)?;
    let ship = put_as(&mut crews.drive, COURIER, at, (0.0, [0.0; 3]), |craft| {
        craft.pilot = enemy_pilot("kjk.vehicles:pilot/regular", order);
    })?;
    let breach = crews.port(ship, true)?;
    crews.docks(CAPTAIN, pod, (ship, breach))?;
    crews.until("the way in", 10, |crews| {
        let scripts = &crews.drive.universe.campaign().scripts;
        Ok(!scripts.reputation.boardings.is_empty())
    })?;
    let crew = [
        crews.mans(ship, [-1.0, 1.0, FLOOR_M], points)?,
        crews.mans(ship, [5.0, 0.0, FLOOR_M], points)?,
    ];
    Ok((ship, pod, crew))
}

/// Two players break into a courier that works, beat its crew and fly it to a station.
fn boarded_and_taken() -> Result<String, String> {
    let mut wrong = Wrong::default();
    let mut crews = Crews::new(2)?;
    let (ship, pod, crew) = boarders(&mut crews, WEAK)?;
    crews.gets_up(CAPTAIN, ship)?;
    // The mate comes out of the pod while the captain fights already.
    let alone_s = 2;
    let begun = crews.fights(&[(CAPTAIN, 0)], &crew, alone_s);
    crews.gets_up(MATE, ship)?;
    let fight_s = match begun {
        Ok(took) => took,
        Err(_) => alone_s as f32 + crews.fights(&[(CAPTAIN, 0), (MATE, 0)], &crew, 90)?,
    };
    let points = crews.points_of(&[crews.id(CAPTAIN), crews.id(MATE)]);
    wrong.expect("a player fell", points.iter().all(|points| *points > 0.0));

    crews.walks(CAPTAIN, [5.4, 0.6, FLOOR_M])?;
    crews.sits_down(CAPTAIN, ship, PILOT)?;
    let fast = crews.flies(CAPTAIN, ship, 3.0)?;
    wrong.expect("the taken ship flies with the pod at its hull", fast > 20.0);
    crews.waits(3.0);

    // The mate leaves with the pod.
    crews.walks(MATE, [3.0, -1.4, FLOOR_M])?;
    crews.sits_down(MATE, pod, PILOT)?;
    crews.undocks(MATE, pod)?;
    crews.run(&[(MATE, ahead(1.0))], 3.0);
    let [before, whole] = [crews.body(ship)?.pos, crews.body(pod)?.pos];
    let points_of_pod = crews.strength(pod)?;
    crews.saves(&[], 3)?;

    // Nobody is at the controls any more. The old pilot does not come back.
    crews.gets_up(CAPTAIN, ship)?;
    crews.waits(EMPTY_S);
    wrong.expect(
        "the taken ship belongs to the enemy again after the captain got up",
        !crews.is_the_enemys(ship)?,
    );
    let lost = points_of_pod - crews.strength(pod)?;
    wrong.expect("the taken ship shoots at the mate", lost <= 0);
    let drifts = length(crews.body(ship)?.pos.minus(before));
    wrong.expect("the taken ship flies away by itself", drifts < 500.0);
    crews.saves(&[], 5)?;
    crews.sits_down(CAPTAIN, ship, PILOT)?;

    // The taken ship docks at a station, and the captain walks into it.
    let at = beside(&crews.body(ship)?, [600.0, 0.0, 0.0]);
    let station = put_as(&mut crews.drive, STATION, at, (0.0, [0.0; 3]), |_| {})?;
    let port = crews.port(station, false)?;
    crews.docks(CAPTAIN, ship, (station, port))?;
    crews.gets_up(CAPTAIN, ship)?;
    crews.goes_over(CAPTAIN, station)?;
    let far = length(crews.body(pod)?.pos.minus(whole));
    check(
        wrong.0.is_empty(),
        format!(
            "Two players beat the crew of the courier in {fight_s:.1} s and had {points:?} hit points then. The ship flew with {fast:.1} m/s. In {EMPTY_S} s without anybody at the controls it moved {drifts:.0} m, and the pod lost {lost} points and moved {far:.0} m. Wrong: {:?}",
            wrong.0
        ),
    )
}

/// The crew of a courier beats one of the two boarders. The other one flees with the pod, and the
/// ship stays with its crew.
fn crew_wins() -> Result<String, String> {
    let mut wrong = Wrong::default();
    let mut crews = Crews::new(2)?;
    let (ship, pod, crew) = boarders(&mut crews, STRONG)?;
    crews.gets_up(CAPTAIN, ship)?;
    for member in crew {
        crews.attacks(member)?;
    }
    let before = crews.points_of(&crew);
    let is_strong = before
        .iter()
        .all(|points| *points == (STRONG / POINT) as f32);
    wrong.expect("the crew has all its hit points", is_strong);
    let fight_s = crews.fights(&[(CAPTAIN, 0)], &crew, 240)?;
    let captain = crews.id(CAPTAIN);
    wrong.expect("the captain fell", crews.hit_points(captain) <= 0);
    let room = crews.room(ship).ok_or("the room is gone")?;
    // The mate looks into the ship and goes back at once.
    crews.gets_up(MATE, ship)?;
    crews.sits_down(MATE, pod, PILOT)?;
    crews.undocks(MATE, pod)?;
    crews.saves(&[], 5)?;
    crews.run(&[(MATE, ahead(1.0))], 3.0);
    crews.waits(10.0);
    wrong.expect("the crew keeps its ship", crews.is_the_enemys(ship)?);
    let seats = crews.craft(ship)?.seats.ok_or("the ship has no seats")?;
    wrong.expect(
        "nobody else sits in the ship",
        seats.0.iter().all(|seat| seat.occupant.is_none()),
    );
    let boardings = &crews.drive.universe.campaign().scripts.reputation.boardings;
    wrong.expect("the boarding is over", boardings.is_empty());
    wrong.expect("the room of the ship stays", crews.room(ship) == Some(room));
    let after = crews.points_of(&[captain]);
    let left = crews.points_of(&crew);
    check(
        wrong.0.is_empty(),
        format!(
            "The captain fell after {fight_s:.1} s in the ship. The mate got away with the pod. The captain has {after:?} hit points at the end, and the crew {left:?} of {}. Wrong: {:?}",
            STRONG / POINT,
            wrong.0
        ),
    )
}

/// Two players take the ship of a third one, who comes back in a pod and takes it again.
fn owner_comes_back() -> Result<String, String> {
    let mut wrong = Wrong::default();
    let mut crews = Crews::new(3)?;
    // The owner sits in a pod of their own, and nobody is in the courier.
    let own_pod = crews.seats_in(POD, &[OWNER])?;
    let away = crews.body(own_pod)?;
    crews.change(own_pod, |craft| {
        if let Some(craft) = &mut craft.body {
            craft.body.pos = (away.pos.past([0.0, 200.0, 0.0])).unwrap_or(away.pos);
        }
    })?;
    let pod = crews.seats_in(POD, &[CAPTAIN, MATE])?;
    let at = beside(&crews.body(pod)?, [60.0, -60.0, 0.0]);
    let ship = put_as(&mut crews.drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
    let breach = crews.port(ship, true)?;
    crews.docks(CAPTAIN, pod, (ship, breach))?;
    crews.until("the way in", 10, |crews| {
        let scripts = &crews.drive.universe.campaign().scripts;
        Ok(!scripts.reputation.boardings.is_empty())
    })?;
    crews.needs_room(ship)?;
    crews.gets_up(CAPTAIN, ship)?;
    crews.walks(CAPTAIN, [5.4, 0.6, FLOOR_M])?;
    crews.sits_down(CAPTAIN, ship, PILOT)?;
    // The mate leaves with the pod, so that the hole in the hull is free.
    crews
        .undocks(MATE, pod)
        .err()
        .ok_or("a passenger undocks the pod")?;
    let changes = crews.asks_for(MATE, pod, PILOT)?;
    wrong.expect("the mate changes to the seat of the pilot", changes);
    crews.undocks(MATE, pod)?;
    crews.puts_behind(pod, ship, [0.0, -150.0, 0.0])?;

    crews.docks(OWNER, own_pod, (ship, breach))?;
    crews.until("the way back in", 10, |crews| {
        let scripts = &crews.drive.universe.campaign().scripts;
        Ok(!scripts.reputation.boardings.is_empty())
    })?;
    crews.gets_up(OWNER, ship)?;
    crews.walks(OWNER, [4.0, 0.0, FLOOR_M])?;
    let is_taken = !crews.asks_for(OWNER, ship, PILOT)?;
    wrong.expect("nobody sits down on somebody else", is_taken);
    // The captain gets up to fight.
    crews.gets_up(CAPTAIN, ship)?;
    let captain = crews.id(CAPTAIN);
    let fight_s = crews.fights(&[(OWNER, 0)], &[captain], 120)?;
    wrong.expect("the captain fell", crews.hit_points(captain) <= 0);
    crews.walks(OWNER, [5.4, 0.6, FLOOR_M])?;
    crews.sits_down(OWNER, ship, PILOT)?;
    let fast = crews.flies(OWNER, ship, 3.0)?;
    wrong.expect("the owner flies the ship", fast > 20.0);
    crews.saves(&[(OWNER, ahead(1.0))], 5)?;
    let copilot = crews.asks_for(OWNER, ship, COPILOT)?;
    check(
        wrong.0.is_empty(),
        format!(
            "The owner beat the captain in {fight_s:.1} s and flew away with {fast:.1} m/s. The owner can take the other seat: {copilot}. Wrong: {:?}",
            wrong.0
        ),
    )
}

/// A frigate of the enemy pulls the courier of two players to its port. One of its crew comes
/// through the doorway to a player. The players beat it, go over and take the frigate.
fn pulled_and_boarded() -> Result<String, String> {
    let mut wrong = Wrong::default();
    let mut crews = Crews::new(2)?;
    let own = crews.seats_in(COURIER, &[CAPTAIN, MATE])?;
    // The airlock of the frigate looks at the players, who are 100 m away from it.
    let at = beside(&crews.body(own)?, [-40.0, -112.5, 0.0]);
    let order = holds(at)?;
    let catalog = Arc::clone(crews.drive.level.vehicles());
    let captor = put_as(&mut crews.drive, FRIGATE, at, (0.0, [0.0; 3]), |craft| {
        craft.pilot = enemy_pilot("kjk.vehicles:pilot/captain", order);
        // The beam is on.
        for part in craft
            .systems
            .iter_mut()
            .flat_map(|systems| &mut systems.parts)
        {
            let active = catalog.part(part.part).and_then(|part| part.active);
            if let Some(active) = active.filter(|active| active.beam.is_some()) {
                part.wait_ms = active.duration_ms + active.cooldown_ms;
            }
        }
    })?;
    let pull_s = crews.until("the way to the port", 30, |crews| {
        let contact = crews.craft(own)?.body.map(|body| body.contact);
        let doorways = crews
            .room(own)
            .map(|room| seen(&crews.drive.universe, room).len());
        Ok(matches!(contact, Some(Contact::Docked(by, _)) if by == captor) && doorways > Some(0))
    })?;
    // The first of the crew stands in the doorway, and the other one waits in the frigate.
    let room = crews.room(own).ok_or("the room is gone")?;
    let there = crews.needs_room(captor)?;
    let (place, _) = crews.doorway((there, room), 0.6)?;
    let foes = [
        crews.mans(captor, place, WEAK)?,
        crews.mans(captor, [42.0, 3.0, FLOOR_M], WEAK)?,
    ];
    // A player goes to the doorway, and the enemy there comes into the courier.
    crews.gets_up(CAPTAIN, own)?;
    crews.gets_up(MATE, own)?;
    let (place, _) = crews.doorway((room, there), 1.0)?;
    crews.walks(CAPTAIN, place)?;
    let came = crews.until("the crew of the frigate in the courier", 30, |crews| {
        let homes = foes.map(|foe| crews.drive.universe.entity_cell(foe));
        Ok(homes.contains(&Some(room)))
    });
    let came_s = match came {
        Ok(came_s) => format!("came over after {came_s:.1} s"),
        Err(why) => {
            wrong.expect(&format!("the crew comes over: {why}"), false);
            "never came over".into()
        }
    };
    let both = [(CAPTAIN, 0), (MATE, 0)];
    let there: Vec<SimId> = (foes.iter().copied())
        .filter(|foe| crews.drive.universe.entity_cell(*foe) == Some(room))
        .collect();
    crews.fights(&both, &there, 90)?;
    crews.goes_over(CAPTAIN, captor)?;
    crews.goes_over(MATE, captor)?;
    crews.fights(&both, &foes, 90)?;
    let points = crews.points_of(&[crews.id(CAPTAIN), crews.id(MATE)]);
    wrong.expect("a player fell", points.iter().all(|points| *points > 0.0));

    // The captain of the frigate lets the courier go, and the mate flies it.
    crews.walks(CAPTAIN, [-34.0, 1.2, 14.0])?;
    crews.sits_down(CAPTAIN, captor, BRIDGE)?;
    crews.goes_over(MATE, own)?;
    crews.walks(MATE, [5.4, 0.6, FLOOR_M])?;
    crews.sits_down(MATE, own, PILOT)?;
    crews.saves(&[], 3)?;
    crews.does(&[(CAPTAIN, holding(Command::default(), vehicle_buttons::DOCK))]);
    crews.waits(1.0);
    let contact = crews.craft(own)?.body.map(|body| body.contact);
    wrong.expect("the courier is free", contact == Some(Contact::Free));
    crews.run(&[(MATE, ahead(1.0))], 3.0);
    let whole = crews.strength(own)?;
    crews.gets_up(CAPTAIN, captor)?;
    crews.waits(EMPTY_S);
    let lost = whole - crews.strength(own)?;
    wrong.expect(
        "the taken frigate belongs to the enemy again after the captain got up",
        !crews.is_the_enemys(captor)?,
    );
    wrong.expect("the taken frigate shoots at the mate", lost <= 0);
    check(
        wrong.0.is_empty(),
        format!(
            "The courier was at the port after {pull_s:.1} s. The crew of the frigate {came_s}. The players had {points:?} hit points after the fight. The courier lost {lost} points while nobody sat at the controls of the frigate. Wrong: {:?}",
            wrong.0
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "two players shoot a frigate, board it and fly it",
            shot_and_taken(),
        ),
        (
            "two players break into a courier and fly it to a station",
            boarded_and_taken(),
        ),
        ("a crew that beats the boarders", crew_wins()),
        ("the owner of a ship comes back for it", owner_comes_back()),
        (
            "a frigate pulls a ship to its port and boards it",
            pulled_and_boarded(),
        ),
    ]
}
