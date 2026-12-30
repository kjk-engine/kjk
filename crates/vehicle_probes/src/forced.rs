//! Checks of ships that are joined by force. Boarders break into a ship with a pod, and a
//! frigate pulls a ship to its dock port with a tractor beam.

use std::sync::Arc;

use collision::BoxWorld;
use sim::action::Action;
use sim::combat::Relation;
use sim::hooks::ModHooks;
use sim::math::atan2_deg;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{
    Command, Level, Seat, Snapshot, SnapshotHash, StepReason, TickInput, Universe, UniverseHead,
    UniverseLoadPolicy, UniverseRecording, WorldConfig, buttons,
};
use sim_core::math::Vec3;
use sim_core::{CellId, CraftPos, InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{AttachSlot, Contact, CraftPilot, CraftState, RigidState, vehicle_buttons};
use sim_world::notice::Notice;
use vehicle_api::VehicleCatalog;

use crate::boarding::stand_in;
use crate::docks::{ABOARD, FLOOR_M, frame_of, level_at, level_of, shuts, with_a_lock};
use crate::guns::{Fight, put_as};
use crate::helm::{BRIDGE, FRIGATE, aboard, aboard_in};
use crate::{
    CELL as SPACE, COURIER, Drive, TICK_MS, TICKS_A_SECOND, ahead, empty_module, holding, length,
    soles, vehicles,
};

mod consent;
mod same_seat;

pub(crate) const POD: &str = "kjk.vehicles:vehicle/boarding_pod";

/// The two players in the pod.
pub(crate) const RAIDER: Seat = Seat(0);
pub(crate) const BOARDER: Seat = Seat(1);
/// The two players in the ship. The first one flies it.
pub(crate) const OWNER: Seat = Seat(2);
pub(crate) const MATE: Seat = Seat(3);

/// Where the second player of the ship stands, in front of the place where boarders come out.
const MATE_AT: [f32; 2] = [1.6, -1.6];

/// How far the collar of the pod is from the hull at the start, in metres.
const GAP_M: f64 = 2.0;

/// Four players: two in a boarding pod, and two in a courier.
pub(crate) struct Raid {
    pub drive: Drive,
    pub ship: SimId,
    pub pod: SimId,
    /// The characters of the players by their seats.
    pub who: [SimId; 4],
    pub recording: Option<UniverseRecording>,
    pub backwards: bool,
    pub hash: SnapshotHash,
}

pub(crate) fn inside_of(cell: CellId, space: &Level) -> Level {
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
    fn with_mods(mate: [f32; 2], mods: Option<Arc<dyn ModHooks>>) -> Result<Self, String> {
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
    fn flies_to_hull(&mut self) -> Result<(), String> {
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
    fn tick(&mut self, input: &TickInput) {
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

    fn docks(&mut self) {
        self.press(&[(RAIDER, holding(Command::default(), vehicle_buttons::DOCK))]);
    }

    /// Whether the pod is joined to the ship, and its two crews.
    fn boarding(&self) -> Option<[usize; 2]> {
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
    fn stands(&mut self, a: Seat, b: Seat) -> Result<Relation, String> {
        let universe = &mut self.drive.universe;
        let cell = universe.seat_cell(a).ok_or("a player is gone")?;
        let world = universe.cell_mut(cell).ok_or("no cell")?;
        let [a, b] = [a, b].map(|seat| self.who[usize::from(seat.0)]);
        (world.sim().relation(a, b)).ok_or_else(|| "they are not in the same cell".into())
    }

    fn sits(&mut self, seat: Seat, craft: SimId, nth: usize) -> Result<(), String> {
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
    fn place(&mut self, seat: Seat) -> Result<(CellId, Vec3), String> {
        let universe = &mut self.drive.universe;
        let home = universe.seat_cell(seat).ok_or("a player is gone")?;
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        let state = cell.snapshot().body(seat).and_then(|body| body.player);
        Ok((home, soles(&state.ok_or("a player has no body")?)))
    }

    fn points(&mut self, seat: Seat) -> Result<i32, String> {
        let universe = &mut self.drive.universe;
        let home = universe.seat_cell(seat).ok_or("a player is gone")?;
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        let snapshot = cell.snapshot();
        let fighter = snapshot.body(seat).and_then(|body| body.fighter);
        Ok(fighter.ok_or("a player does not fight")?.hp)
    }

    /// The boarders stand up and come out in the ship.
    fn climb_in(&mut self) -> Result<[Vec3; 2], String> {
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
    fn strikes(&mut self, by: Seat, foe: Seat, seconds: f32) -> Result<i32, String> {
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
    fn whole(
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
    fn back_to_pod(&mut self) -> Result<(), String> {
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

fn breach(catalog: &VehicleCatalog, vehicle: &str) -> Result<vehicle_api::DockPort, String> {
    let def = catalog.vehicle(InternId::of(vehicle));
    let port = def.and_then(|def| def.docks().find(|port| port.is_breach));
    port.ok_or_else(|| "the ship has no place to break in".into())
}

/// The way of a boarding party into a ship and back.
fn boards() -> Result<String, String> {
    let mut raid = Raid::new()?;
    let before = raid.stands(RAIDER, OWNER)?;
    let took = raid.breaks_in()?;
    let crews = raid.boarding();
    let during = raid.stands(RAIDER, OWNER)?;
    let places = raid.climb_in()?;
    let [foe, friend] = [raid.stands(BOARDER, MATE)?, raid.stands(BOARDER, RAIDER)?];
    let spared = raid.strikes(BOARDER, RAIDER, 3.0)?;
    let hurt = raid.strikes(BOARDER, MATE, 4.0)?;
    raid.back_to_pod()?;
    raid.docks();
    raid.run(TickInput::default(), 0.5);
    let (crews_after, after) = (raid.boarding(), raid.stands(RAIDER, OWNER)?);
    let free = raid.craft(raid.pod)?.body.map(|body| body.contact);
    check(
        [before, during, after] == [Relation::Party, Relation::Hostile, Relation::Party]
            && crews == Some([2, 2])
            && [foe, friend] == [Relation::Hostile, Relation::Party]
            && spared == 0
            && hurt > 0
            && crews_after.is_none()
            && free == Some(Contact::Free),
        format!(
            "the pod was at the hull after {took:.1} s, and the crews were {crews:?}. The boarders came out at {places:.2?}. The two crews were {before:?}, {during:?} and at the end {after:?}, and in the ship {foe:?}, but the boarders among themselves {friend:?}. Blows cost the other boarder {spared} points and a player of the ship {hurt}. The pod is {free:?} at the end"
        ),
    )
}

/// The same raid is the same after loads, with the cells in the other order, and in a
/// recording.
fn repeats() -> Result<String, String> {
    let mut plain = Raid::new()?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    let (hurt, stood) = plain.whole(|_| Ok(()))?;
    let mut saved = Raid::new()?;
    saved.whole(Raid::reload)?;
    let mut turned = Raid::new()?;
    turned.backwards = true;
    turned.whole(|_| Ok(()))?;
    let (is_same, says) = plain.is_like([&saved, &turned])?;
    check(
        is_same && hurt > 0 && stood == [Relation::Hostile, Relation::Party, Relation::Party],
        says,
    )
}

/// A player who commands a frigate, and another ship near its airlock.
struct Hunt {
    fight: Fight,
    prey: SimId,
}

impl Hunt {
    /// The other ship is at `at` seen from the airlock: ahead along the frigate, away from it
    /// and up. It has the speed `vel`.
    fn new(at: Vec3, vel: Vec3, change: impl FnOnce(&mut CraftState)) -> Result<Self, String> {
        Self::of(aboard(FRIGATE, BRIDGE)?, (at, vel), change)
    }

    /// The same for the frigate of `fight`.
    fn of(
        mut fight: Fight,
        (at, vel): (Vec3, Vec3),
        change: impl FnOnce(&mut CraftState),
    ) -> Result<Self, String> {
        let [x, y, z] = fight.middle()?;
        let there = [x + 40.0 + at[0], y + 12.5 + at[1], z + at[2]];
        let prey = put_as(&mut fight.drive, COURIER, there, (0.0, vel), change)?;
        Ok(Self { fight, prey })
    }

    fn drive(&mut self) -> &mut Drive {
        &mut self.fight.drive
    }

    fn prey(&mut self) -> Result<CraftState, String> {
        let state = self.fight.drive.universe.craft(self.prey);
        state.ok_or("the other ship is gone".into())
    }

    /// Switches the beam on.
    fn beams(&mut self) {
        let press = holding(Command::default(), vehicle_buttons::SPECIAL);
        self.drive().step(press, None);
        self.drive().step(Command::default(), None);
    }

    fn lets_go(&mut self) {
        let press = holding(Command::default(), vehicle_buttons::DOCK);
        self.drive().step(press, None);
        self.drive().step(Command::default(), None);
    }

    fn is_held(&mut self) -> Result<bool, String> {
        let slot = self.prey()?.attached.map(|on| on.slot);
        Ok(matches!(slot, Some(AttachSlot::Held(_))))
    }

    /// How far the airlocks are apart, in metres.
    fn gap(&mut self) -> Result<f64, String> {
        let catalog = Arc::clone(self.fight.drive.level.vehicles());
        let ship = self.fight.drive.body()?;
        let prey = self.prey()?.body.ok_or("the other ship has no body")?;
        let (a, _) = crate::docks::port_of(&catalog, &ship, 0)?;
        let (b, _) = crate::docks::port_of(&catalog, &prey, 0)?;
        let way: Vec3 = std::array::from_fn(|axis| (b[axis] - a[axis]) as f32);
        Ok(f64::from(length(way)))
    }

    /// Whether an active beam holds the other ship in the next tick.
    fn takes(&mut self) -> Result<bool, String> {
        self.beams();
        self.is_held()
    }
}

/// Somebody else's ship that nobody flies.
fn of_enemy(craft: &mut CraftState) {
    let mut pilot = CraftPilot::new(InternId::of("nobody"), factions::HOSTILE_1);
    pilot.party = false;
    craft.pilot = Some(pilot);
}

/// A frigate pulls a ship of the enemy to its airlock and lets it go again.
fn pulls() -> Result<String, String> {
    let mut hunt = Hunt::new([60.0, 250.0, 20.0], [15.0, 0.0, 0.0], of_enemy)?;
    if !hunt.takes()? {
        return Err(format!("the beam takes nothing at {:.0} m", hunt.gap()?));
    }
    let far = hunt.gap()?;
    let mut fastest = 0.0f64;
    let mut took = None;
    for tick in 0..20 * TICKS_A_SECOND {
        let before = hunt.gap()?;
        // The frigate can turn and fly while it pulls.
        let command = Command {
            forward: 40,
            ..Command::default()
        };
        hunt.drive().step(command, None);
        let now = hunt.gap()?;
        fastest = fastest.max((before - now) * TICKS_A_SECOND as f64);
        if now < 0.000_1 {
            took = Some(tick as f32 / TICKS_A_SECOND as f32);
            break;
        }
    }
    let took = took.ok_or("the ship never arrived")?;
    // The beam ends, and the port holds the ship all the same.
    hunt.fight.wait(22.0);
    let (held, gap) = (hunt.is_held()?, hunt.gap()?);
    hunt.lets_go();
    let free = !hunt.is_held()?;
    hunt.fight.wait(2.0);
    let pushed = hunt.gap()?;
    let stays_free = !hunt.is_held()?;
    check(
        held && gap < 0.000_1
            // The airlock also swings towards the port while the ship turns around.
            && (24.0..28.0).contains(&fastest)
            && took < 20.0
            && free
            && stays_free
            // The wing of the ship was 1.1 m inside of the hull of the frigate. The hull pushes it
            // out, and then the flight assist of the ship stops it.
            && (1.0..8.0).contains(&pushed),
        format!(
            "the beam took the ship {far:.0} m away and pulled it with up to {fastest:.1} m/s. It was at the port after {took:.1} s and stayed there after the beam had ended: {held}. When the captain let it go it was free: {free}, and {pushed:.1} m away after 2 s"
        ),
    )
}

/// What a beam does not take, and what ends it.
fn refuses() -> Result<String, String> {
    let mut wrong = Vec::new();
    let mut is_taken = |what: &str, wanted: bool, hunt: Result<Hunt, String>| {
        let taken = hunt?.takes()?;
        if taken != wanted {
            wrong.push(format!("{what} is taken: {taken}"));
        }
        Ok::<(), String>(())
    };
    let still = [0.0; 3];
    let near = [0.0, 100.0, 0.0];
    is_taken("an enemy", true, Hunt::new(near, still, of_enemy))?;
    is_taken(
        "a ship without a crew",
        false,
        Hunt::new(near, still, |_| {}),
    )?;
    is_taken(
        "a fast enemy",
        false,
        Hunt::new(near, [80.0, 0.0, 0.0], of_enemy),
    )?;
    is_taken(
        "an enemy behind the port",
        false,
        Hunt::new([0.0, -60.0, 0.0], still, of_enemy),
    )?;
    is_taken(
        "an enemy far away",
        false,
        Hunt::new([0.0, 420.0, 0.0], still, of_enemy),
    )?;
    let wreck = |craft: &mut CraftState| {
        if let Some(systems) = &mut craft.systems {
            systems.hull = 0;
        }
    };
    is_taken("a wreck", true, Hunt::new(near, still, wreck))?;
    // The mod shuts the airlock of the frigate, so that it takes no ship.
    for (state, what) in [
        (1, "an enemy at a locked airlock"),
        (2, "an enemy at a shut airlock"),
    ] {
        let drive = Drive::in_level(with_a_lock(FRIGATE)?, true)?;
        let fight = aboard_in(drive, FRIGATE, BRIDGE)?;
        let mut hunt = Hunt::of(fight, (near, still), of_enemy)?;
        shuts(hunt.drive(), state)?;
        is_taken(what, state < 2, Ok(hunt))?;
    }
    // The projector is destroyed while the ship is on its way.
    let mut broken = Hunt::new([0.0, 200.0, 0.0], still, of_enemy)?;
    broken.beams();
    broken.fight.wait(2.0);
    let on_the_way = broken.is_held()?;
    let ship = broken.fight.drive.craft;
    let catalog = Arc::clone(broken.fight.drive.level.vehicles());
    let cell = (broken.fight.drive.universe.cell_mut(SPACE)).ok_or("no cell")?;
    cell.sim_mut().change_craft(ship, |craft| {
        for part in craft
            .systems
            .iter_mut()
            .flat_map(|systems| &mut systems.parts)
        {
            let own = catalog.part(part.part).and_then(|part| part.active);
            if own.is_some_and(|active| active.beam.is_some()) {
                part.integrity = 0;
            }
        }
    });
    broken.fight.wait(0.1);
    let after = broken.is_held()?;
    check(
        wrong.is_empty() && on_the_way && !after,
        format!(
            "{}. A ship on its way was held: {on_the_way}, and after the projector was destroyed: {after}",
            match wrong.is_empty() {
                true => "the beam takes an enemy and a wreck, but no ship without a crew, no fast one, none behind the port and none too far away. It takes none to a port that a mod shut with the value 2".into(),
                false => wrong.join(", "),
            }
        ),
    )
}

/// The player flies the ship that is pulled to an enemy frigate.
fn captive() -> Result<String, String> {
    let mut fight = Fight {
        drive: Drive::flying()?,
    };
    let [x, y, z] = fight.middle()?;
    let own = fight.drive.craft;
    // The airlock of the frigate looks at the player, who is 150 m away from it.
    let there = [x - 40.0, y - 12.5 - 150.0, z];
    let catalog = Arc::clone(fight.drive.level.vehicles());
    let captor = put_as(&mut fight.drive, FRIGATE, there, (0.0, [0.0; 3]), |craft| {
        of_enemy(craft);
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
    // It sees the player as an enemy, but its guns keep quiet for a ship that it holds.
    let whole = fight.hull(own)?;
    let mut slot = None;
    let mut told = Vec::new();
    for tick in 0..12 * TICKS_A_SECOND {
        // The player tries to fly away, and to leave the port.
        let mut command = ahead(1.0);
        if tick % TICKS_A_SECOND == 0 {
            command = holding(command, vehicle_buttons::DOCK);
        }
        fight.drive.step(command, None);
        slot = slot.or(fight.drive.state()?.attached.map(|on| on.slot));
        told.extend(fight.drive.notices());
    }
    let contact = fight.drive.body()?.contact;
    let kept = fight.hull(own)?;
    // The captor goes out of action, and the port lets go.
    let cell = fight.drive.universe.cell_mut(SPACE).ok_or("no cell")?;
    cell.sim_mut().change_craft(captor, |craft| {
        for part in craft
            .systems
            .iter_mut()
            .flat_map(|systems| &mut systems.parts)
        {
            part.integrity = 0;
        }
    });
    fight.wait(0.1);
    let free = fight.drive.body()?.contact;
    check(
        matches!(slot, Some(AttachSlot::Held(_)))
            && matches!(contact, Contact::Docked(by, _) if by == captor)
            && told.contains(&Notice::CannotUse)
            && kept == whole
            && free == Contact::Free,
        format!(
            "the ship of the player was held by {slot:?} and is {contact:?}. The key that docks was refused: {}. It lost {} hull points. When the frigate went out of action it was {free:?}",
            told.contains(&Notice::CannotUse),
            whole - kept
        ),
    )
}

pub fn probes() -> Checks {
    let mut all: Checks = vec![
        ("boarders break into a ship and leave again", boards()),
        ("a frigate pulls a ship to its port", pulls()),
        ("what a tractor beam does not take", refuses()),
        ("a player in a ship that is held", captive()),
        ("a raid that is saved, turned round and replayed", repeats()),
    ];
    all.extend(same_seat::probes());
    all.extend(consent::probes());
    all
}
