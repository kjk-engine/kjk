//! A character walks through the airlock of a ship that flies and turns. This
//! is experiment E2 of the design of space and vehicles, in a real `Universe`
//! with a real character.
//!
//! A second universe goes along in which the airlock is shut. It is the same up
//! to the tick in which the character goes through, and there it has the place
//! that the character would have had in the cell that it left. The ship's own
//! exact place says where that is in the other cell.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::{BoxWorld, UNIT};
use fmt_odyssey::ncs::Ncs;
use serde_json::json;
use sim_core::math::fmax_f64;
use sim_core::quat::{DVec3, dot};
use sim_core::universe::{CellFrame, CellKind, FrameForces, FrameMotion, PortalSpec};
use sim_core::{CellId, CraftPos, DetQuat, InternId, SimId};
use sim_world::craft::{
    AttachSlot, Attached, Contact, CraftBody, CraftState, RigidState, SeatState, Seats,
};
use sim_world::{Id, Player};
use vehicle_api::{Shapes, VehicleCatalog, VehicleModels};

use crate::module::{ObjectData, Placement};
use crate::motion::{AnimTable, MotionState};
use crate::probe::Checks;
use crate::script::dialogue_probes::talking;
use crate::world::{Level, StepReason, WorldConfig};
use crate::{Command, Seat, TickInput, Universe, UniverseHead, UniverseLoadPolicy, math, moves};

/// Open space, with a deck without walls, so that the character can walk there.
const SPACE: CellId = CellId(0);
/// The inside of the ship.
const SHIP: CellId = CellId(1);

/// Where the character walks to by turns, in sim units along the ship's axes:
/// into the ship, and out onto the deck.
const GOALS: [f32; 2] = [-60.0, 300.0];
/// It has arrived when it is this close, in sim units.
const ARRIVED: f32 = 20.0;
/// The outer side of the door, in sim units along the ship's X axis.
const DOOR: f32 = 115.0;
/// The record of the fighter in the check of the carrier, and where its pilot sits in metres.
const FIGHTER: &str = "lab:vehicle/fighter";
const FIGHTER_SEAT: [f64; 3] = [1.5, 0.0, 0.5];

/// How many walks out and back a probe does. The experiment does 1,000.
const PROBE_WALKS: u32 = 40;

const TICK_MS: u32 = 8;

/// A flight of the ship.
#[derive(Debug, Clone, Copy)]
pub struct Flight {
    /// Where the ship starts, in metres from the origin of its cell.
    pub at: [f64; 3],
    /// Metres per second.
    pub velocity: [f32; 3],
    /// Radians per second.
    pub spin: [f32; 3],
}

/// Slowly over the deck, close to the origin of the cell and turning.
pub const NEAR: Flight = Flight {
    at: [10.0, -20.0, 0.0],
    velocity: [0.021_37, 0.011_3, 0.0],
    spin: [0.0, 0.0, 0.21],
};

/// The same 3.5 km from the origin, where a character's place has steps of
/// 0.2 mm.
pub const FAR: Flight = Flight {
    at: [3_300.0, -1_100.0, 0.0],
    velocity: [-0.031_7, 0.017_9, 0.0],
    spin: [0.0, 0.0, -0.17],
};

/// What a character did and how exact its crossings were.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walked {
    pub walks: u32,
    pub ticks: u64,
    /// The furthest that the character was from where it should have been after
    /// it went through the airlock.
    pub wrong_mm: f64,
    /// The largest difference between its velocity through space before and
    /// after.
    pub wrong_mm_s: f64,
    /// The largest turn of its look that the crossing caused, in degrees.
    pub wrong_degrees: f64,
    /// Everything that happened, on every platform the same.
    pub digest: [u8; 32],
}

fn deck() -> Level {
    let floor = BoxWorld::floor(6_000.0, 0.0, 1.0);
    Level::new("deck", Arc::new(floor), Arc::new(AnimTable::stand_in()))
        .with_vehicles(Arc::new(vehicles()))
}

/// The fighter that a carrier takes along (`carrier`). Only a vehicle with a record keeps its
/// seats.
fn vehicles() -> VehicleCatalog {
    let fighter = json!({
        "name": "Fighter",
        "mass_kg": 5_000,
        "hull": [{ "at": [0.0, 0.0, 0.0], "half": [2.0, 1.0, 1.0] }],
        "seats": { "pilot": { "kind": "pilot", "at": FIGHTER_SEAT } },
    });
    VehicleCatalog::build(
        [(FIGHTER, &fighter)],
        &VehicleModels::default(),
        &Shapes::new(),
    )
    .unwrap_or_else(|errors| panic!("the record of the fighter: {errors:?}"))
}

/// The portal of the airlock for a ship at `ship`, before it turned. The box
/// into the ship is inside of its door, and the box out of the ship is outside
/// of it.
fn airlock(ship: CraftPos) -> PortalSpec {
    let at = math::scale(ship.metres_f32(), 1.0 / UNIT);
    PortalSpec {
        id: 1,
        cell_a: SPACE,
        cell_b: SHIP,
        a_to_b_min_units: math::add(at, [DOOR - 45.0, -60.0, -10.0]),
        a_to_b_max_units: math::add(at, [DOOR - 5.0, 60.0, 100.0]),
        b_to_a_min_units: [DOOR + 5.0, -60.0, -10.0],
        b_to_a_max_units: [DOOR + 45.0, 60.0, 100.0],
        band_half_depth_units: 160.0,
        open: true,
    }
}

struct Walker {
    universe: Universe,
    /// The same with the airlock shut.
    shut: Universe,
    ship: SimId,
    body: SimId,
    tick: u64,
}

impl Walker {
    fn new(flight: Flight) -> Result<Self, String> {
        let config = WorldConfig::one_seat();
        let frame = CellFrame::root(SPACE).of_kind(CellKind::Space);
        let mut universe = Universe::new_multi_cell(3, SPACE, frame, config, deck())
            .map_err(|error| format!("{error:?}"))?;
        let at = CraftPos::from_metres(flight.at).ok_or("the ship is out of reach")?;
        let body = RigidState {
            vel: flight.velocity,
            spin: flight.spin,
            ..RigidState::at(at, DetQuat::IDENTITY)
        };
        let class = InternId::of("lab:vehicle/ship");
        let ship = CraftState {
            body: Some(CraftBody::new(class, InternId::NONE, body)),
            ..CraftState::default()
        };
        let ship = (universe.spawn_craft_in_cell(SPACE, &ship)).ok_or("no number for the ship")?;
        let mut inside = CellFrame::root(SHIP).of_kind(CellKind::Interior);
        inside.motion = FrameMotion::Anchored {
            cell: SPACE,
            entity: ship,
        };
        (universe.activate_cell(SHIP, inside, deck(), config))
            .map_err(|error| format!("{error:?}"))?;
        (universe.add_portal(airlock(at))).map_err(|error| format!("{error:?}"))?;
        let body = (universe.cell_mut(SPACE))
            .and_then(|cell| {
                let snapshot = cell.snapshot();
                let is_player = |entity: &&crate::EntityState| entity.player.is_some();
                Some(snapshot.entities.iter().find(is_player)?.id)
            })
            .ok_or("nobody is there")?;
        // Onto the deck in front of the door.
        let deck = math::scale(at.metres_f32(), 1.0 / UNIT);
        let world = &mut universe.cell_mut(SPACE).ok_or("no space")?.sim_mut().world;
        let mut bodies = world.query::<(&Id, &mut Player)>();
        for (id, mut player) in bodies.iter_mut(world) {
            if id.0 == body {
                player.0.origin = math::add(deck, [GOALS[1], 0.0, 24.25]);
            }
        }
        let shut = shut(&mut universe)?;
        Ok(Self {
            universe,
            shut,
            ship,
            body,
            tick: 0,
        })
    }

    fn body(universe: &mut Universe, body: SimId) -> Result<(CellId, MotionState), String> {
        let cell = universe.entity_cell(body).ok_or("the body is gone")?;
        let world = universe.cell_mut(cell).ok_or("its cell is gone")?;
        let state = world.entity(body).and_then(|entity| entity.player);
        Ok((cell, state.ok_or("it is no character")?))
    }

    fn ship(&mut self) -> Result<RigidState, String> {
        let craft = self.universe.craft(self.ship).and_then(|craft| craft.body);
        Ok(craft.ok_or("the ship is gone")?.body)
    }

    /// The command that brings the character straight to `goal`, along the
    /// ship's X axis.
    fn towards(&mut self, goal: f32) -> Result<(TickInput, f32), String> {
        let ship = self.ship()?;
        let (cell, state) = Self::body(&mut self.universe, self.body)?;
        let goal = [goal * UNIT, 0.0, 0.0];
        let goal = match cell {
            SHIP => goal,
            _ => ship.point(goal).map(|metres| metres as f32),
        };
        let way = math::sub(math::scale(goal, 1.0 / UNIT), state.origin);
        let mut angles = moves::view_angles(0.0, math::atan2_deg(way[1], way[0]));
        angles[1] = angles[1].wrapping_sub(state.view_offset[1]);
        let command = Command {
            angles,
            forward: 127,
            ..Command::default()
        };
        let mut input = TickInput::default();
        input.insert(Seat(0), command);
        Ok((input, (way[0] * way[0] + way[1] * way[1]).sqrt()))
    }
}

/// How long the work with the frames takes in one tick, in milliseconds on average over
/// `rounds` ticks. Each of the `ships` flies and turns, has an inside with its own frame, and
/// has an airlock. The people in every frame feel how it moves.
pub fn frame_costs(ships: u16, rounds: u32) -> Result<f64, String> {
    let config = WorldConfig::one_seat();
    let frame = CellFrame::root(SPACE).of_kind(CellKind::Space);
    let mut universe = Universe::new_multi_cell(3, SPACE, frame, config, deck())
        .map_err(|error| format!("{error:?}"))?;
    for nth in 1..=ships {
        let at = CraftPos::from_metres([f64::from(nth) * 100.0, 0.0, 0.0]);
        let at = at.ok_or("the ship is out of reach")?;
        let body = RigidState {
            vel: FAR.velocity,
            spin: FAR.spin,
            ..RigidState::at(at, DetQuat::IDENTITY)
        };
        let class = InternId::of("lab:vehicle/ship");
        let ship = CraftState {
            body: Some(CraftBody::new(class, InternId::NONE, body)),
            ..CraftState::default()
        };
        let ship = (universe.spawn_craft_in_cell(SPACE, &ship)).ok_or("no number for the ship")?;
        let cell = CellId(u32::from(nth));
        let mut inside = CellFrame::root(cell).of_kind(CellKind::Interior);
        inside.forces = Some(FrameForces::default());
        inside.motion = FrameMotion::Anchored {
            cell: SPACE,
            entity: ship,
        };
        // A game has fewer active cells than this.
        universe.bring_up(cell, inside, deck(), config)?;
        let airlock = PortalSpec {
            id: u32::from(nth),
            cell_b: cell,
            ..airlock(at)
        };
        (universe.add_portal(airlock)).map_err(|error| format!("{error:?}"))?;
    }
    universe.step(1, &TickInput::default(), TICK_MS, StepReason::Authority);
    let active = universe.active_cell_ids().len();
    if active != usize::from(ships) + 1 {
        return Err(format!("only {active} cells are active"));
    }
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        universe.frame_work(TICK_MS as f32 / 1_000.0);
    }
    Ok(start.elapsed().as_secs_f64() * 1_000.0 / f64::from(rounds.max(1)))
}

/// `universe` as it is now, with its airlock shut.
fn shut(universe: &mut Universe) -> Result<Universe, String> {
    let mut head =
        UniverseHead::decode(&universe.to_head().encode()).map_err(|error| error.to_string())?;
    for portal in &mut head.portals {
        portal.spec.open = false;
    }
    let loaded = Universe::from_head(&head, |_| deck(), UniverseLoadPolicy::default());
    Ok(loaded.map_err(|error| error.to_string())?.universe)
}

fn length(way: DVec3) -> f64 {
    dot(way, way).sqrt()
}

fn apart(a: DVec3, b: DVec3) -> f64 {
    length(std::array::from_fn(|axis| a[axis] - b[axis]))
}

/// Where a character is in space, how it moves there and where it looks, when
/// `state` is what its cell knows of it.
fn in_space(ship: &RigidState, cell: CellId, state: &MotionState) -> [DVec3; 3] {
    let metres = |units: math::Vec3| units.map(|units| f64::from(units) * 0.0254);
    let (at, own) = (metres(state.origin), metres(state.velocity));
    let look = math::angle_vectors(state.view).0.map(f64::from);
    if cell == SPACE {
        return [at, own, look];
    }
    let middle = ship.pos.metres();
    let turned = ship.rot.turn(at);
    let around = sim_core::quat::cross(ship.spin.map(f64::from), at);
    let own = ship
        .rot
        .turn(std::array::from_fn(|axis| own[axis] + around[axis]));
    [
        std::array::from_fn(|axis| middle[axis] + turned[axis]),
        std::array::from_fn(|axis| f64::from(ship.vel[axis]) + own[axis]),
        ship.rot.turn(look),
    ]
}

/// Lets a character walk out of the ship and back `walks` times.
pub fn walk(flight: Flight, walks: u32) -> Result<Walked, String> {
    let mut walker = Walker::new(flight)?;
    let mut digest = blake3::Hasher::new();
    let mut walked = Walked {
        walks: 0,
        ticks: 0,
        wrong_mm: 0.0,
        wrong_mm_s: 0.0,
        wrong_degrees: 0.0,
        digest: [0; 32],
    };
    let (mut legs, mut crossings, mut leg_from) = (0u32, 0u32, 0u64);
    while legs < 2 * walks {
        let (input, far) = walker.towards(GOALS[(legs % 2) as usize])?;
        if far < ARRIVED {
            (legs, leg_from) = (legs + 1, walker.tick);
            if crossings != legs {
                return Err(format!("{crossings} crossings after {legs} ways"));
            }
            continue;
        }
        if walker.tick - leg_from > 2_000 {
            return Err(format!("it does not arrive, {far} units away"));
        }
        walker.tick += 1;
        let step = [&mut walker.universe, &mut walker.shut]
            .map(|universe| universe.step(walker.tick, &input, TICK_MS, StepReason::Authority));
        digest.update(&step[0].universe_hash().0);
        if step[0].crossings.is_empty() {
            continue;
        }
        crossings += 1;
        let ship = walker.ship()?;
        let (from, before) = Walker::body(&mut walker.shut, walker.body)?;
        let (to, after) = Walker::body(&mut walker.universe, walker.body)?;
        if from == to {
            return Err("the airlock was not shut in the other universe".into());
        }
        let expected = in_space(&ship, from, &before);
        let found = in_space(&ship, to, &after);
        let turn = apart(expected[2], found[2]).to_degrees();
        for (worst, now) in [
            (&mut walked.wrong_mm, 1_000.0 * apart(expected[0], found[0])),
            (
                &mut walked.wrong_mm_s,
                1_000.0 * apart(expected[1], found[1]),
            ),
            (&mut walked.wrong_degrees, turn),
        ] {
            *worst = fmax_f64(*worst, now);
        }
        walker.shut = shut(&mut walker.universe)?;
    }
    walked.walks = walks;
    walked.ticks = walker.tick;
    walked.digest = *digest.finalize().as_bytes();
    Ok(walked)
}

impl Walked {
    /// Whether the character was within 1 mm of its place every time. A look has
    /// steps of 0.0055 degrees.
    pub fn is_exact(&self) -> bool {
        self.wrong_mm < 1.0 && self.wrong_mm_s < 1.0 && self.wrong_degrees < 0.02
    }
}

impl std::fmt::Display for Walked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { walks, ticks, .. } = self;
        write!(
            f,
            "{walks} walks in {ticks} ticks, at most {:.4} mm, {:.4} mm/s and {:.4} degrees wrong",
            self.wrong_mm, self.wrong_mm_s, self.wrong_degrees,
        )
    }
}

/// A carrier flies out of a hangar with a fighter docked in it. The fighter's
/// pilot is the player. All three cross in the same tick, and the pilot keeps
/// the seat.
fn carrier() -> Result<String, String> {
    let mut walker = Walker::new(Flight {
        at: [-40.0, 0.0, 0.0],
        velocity: [6.0, 0.0, 0.0],
        spin: [0.0, 0.0, 0.3],
    })?;
    let (universe, pilot, carrier) = (&mut walker.universe, walker.body, walker.ship);
    let hangar = CellId(2);
    let frame = CellFrame::root(hangar).of_kind(CellKind::Space);
    (universe.activate_cell(hangar, frame, deck(), WorldConfig::one_seat()))
        .map_err(|error| format!("{error:?}"))?;
    let far = 4_000.0;
    let door = PortalSpec {
        id: 2,
        cell_a: SPACE,
        cell_b: hangar,
        a_to_b_min_units: [0.0, -far, -far],
        a_to_b_max_units: [200.0, far, far],
        b_to_a_min_units: [-400.0, -far, -far],
        b_to_a_max_units: [-200.0, far, far],
        band_half_depth_units: 160.0,
        open: true,
    };
    (universe.add_portal(door)).map_err(|error| format!("{error:?}"))?;
    let place = |at| CraftPos::from_metres(at).ok_or("out of reach");
    let quarter = std::f64::consts::FRAC_1_SQRT_2;
    let at_port = RigidState::at(
        place([4.0, 3.0, 1.0])?,
        DetQuat::about([0.0, 0.0, 1.0], quarter, quarter),
    );
    let mut fighter = CraftBody::new(InternId::of(FIGHTER), InternId::NONE, RigidState::default());
    fighter.contact = Contact::Docked(carrier, 0);
    let fighter = CraftState {
        body: Some(fighter),
        seats: Some(Seats(vec![SeatState {
            occupant: Some(pilot),
            ..SeatState::default()
        }])),
        attached: Some(Attached {
            parent: carrier,
            slot: AttachSlot::Dock(0),
            local: at_port,
        }),
        ..CraftState::default()
    };
    let fighter = (universe.spawn_craft_in_cell(SPACE, &fighter)).ok_or("no number")?;
    let seat = RigidState::at(place(FIGHTER_SEAT)?, DetQuat::IDENTITY);
    let world = &mut universe.cell_mut(SPACE).ok_or("no space")?.sim_mut().world;
    let mut everybody = world.query::<(bevy_ecs::prelude::Entity, &Id)>();
    let entity = everybody.iter(world).find(|(_, id)| id.0 == pilot);
    let entity = entity.ok_or("nobody is there")?.0;
    world.entity_mut(entity).insert(Attached {
        parent: fighter,
        slot: AttachSlot::Seat(0),
        local: seat,
    });
    let (mut crossed, mut worst) = (Vec::new(), 0.0f64);
    for tick in 1..=1_000 {
        let step = universe.step(tick, &TickInput::default(), TICK_MS, StepReason::Authority);
        crossed.extend(step.crossings.iter().map(|entry| (tick, entry.sim_id)));
        let body = |craft: Option<CraftState>| craft.and_then(|craft| craft.body);
        let carrier = body(universe.craft(carrier)).ok_or("the carrier is gone")?;
        let held = body(universe.craft(fighter)).ok_or("the fighter is gone")?;
        let expected = carrier.body.carry(&at_port).ok_or("out of reach")?;
        let (cell, player) = Walker::body(universe, pilot)?;
        let sits = expected.point(seat.pos.metres_f32());
        let homes = [pilot, fighter].map(|id| universe.entity_cell(id));
        if homes != [universe.entity_cell(walker.ship); 2] || homes[0] != Some(cell) {
            return Err(format!("they are in different cells in tick {tick}"));
        }
        let at = player.origin.map(|units| f64::from(units) * 0.0254);
        worst = fmax_f64(worst, 1_000.0 * apart(at, sits));
        let docked = apart(held.body.pos.metres(), expected.pos.metres());
        worst = fmax_f64(worst, 1_000.0 * docked);
    }
    let ticks: Vec<u64> = crossed.iter().map(|(tick, _)| *tick).collect();
    let mut who: Vec<SimId> = crossed.iter().map(|(_, id)| *id).collect();
    who.sort();
    let mut all = [pilot, walker.ship, fighter];
    all.sort();
    if who != all || ticks.iter().any(|tick| *tick != ticks[0]) {
        return Err(format!("crossings {crossed:?}, expected {all:?} once"));
    }
    match worst < 0.1 {
        true => Ok(format!(
            "all three in tick {}, at most {worst:.4} mm off",
            ticks[0]
        )),
        false => Err(format!("{worst:.4} mm away from the seat or the port")),
    }
}

/// Two cells that are open to each other. The player and somebody to talk to stand in the first one.
/// The answer has the universe, the player and the other one.
fn talkers() -> Result<(Universe, [SimId; 2]), String> {
    let ground = crate::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    let talker = ObjectData {
        tag: "talker".into(),
        name: "talker".into(),
        useable: true,
        conversation: "probe_talk".into(),
        ..ObjectData::unknown("", [1.0, 0.0, 0.0], 180.0)
    };
    module.placements = vec![Placement::Own(talker)];
    (module.entry.position, module.entry.yaw) = ([0.0; 3], 0.0);
    let talk = ("probe_talk".to_string(), talking(2, ""));
    let library = crate::probe::library("", std::iter::empty::<(String, Ncs)>())
        .with_dialogues([talk].into(), BTreeMap::new());
    let hall = deck().with_module(module).with_scripts(library);
    let (frame, config) = (CellFrame::root(SPACE), WorldConfig::one_seat());
    let mut universe = Universe::new_multi_cell(3, SPACE, frame, config, hall)
        .map_err(|error| format!("{error:?}"))?;
    (universe.activate_cell(SHIP, CellFrame::root(SHIP), deck(), config))
        .map_err(|error| format!("{error:?}"))?;
    let door = PortalSpec {
        id: 1,
        cell_a: SPACE,
        cell_b: SHIP,
        a_to_b_min_units: [DOOR + 5.0, -60.0, -10.0],
        a_to_b_max_units: [DOOR + 45.0, 60.0, 100.0],
        b_to_a_min_units: [DOOR - 45.0, -60.0, -10.0],
        b_to_a_max_units: [DOOR - 5.0, 60.0, 100.0],
        band_half_depth_units: 160.0,
        open: true,
    };
    (universe.add_portal(door)).map_err(|error| format!("{error:?}"))?;
    let snapshot = universe.cell_mut(SPACE).ok_or("no cell")?.snapshot();
    let who = |is_it: fn(&crate::Kind) -> bool| {
        let found = snapshot.entities.iter().find(|entity| is_it(&entity.kind));
        found.map(|entity| entity.id).ok_or("somebody is missing")
    };
    let player = who(|kind| matches!(kind, crate::Kind::Avatar(_)))?;
    let talker = who(|kind| matches!(kind, crate::Kind::Object(..)))?;
    Ok((universe, [player, talker]))
}

/// The player talks to somebody, and one of the two comes through the doorway into the other cell.
/// The conversation then ends, and the player can walk again.
fn talk_ends() -> Result<String, String> {
    let mut told = Vec::new();
    for (name, goes) in [("the player", 0), ("the other one", 1)] {
        let (mut universe, both) = talkers()?;
        let mut tick = 0;
        let mut step = |universe: &mut Universe, command: Command| {
            tick += 1;
            let mut input = TickInput::default();
            input.insert(Seat(0), command);
            universe.step(tick, &input, TICK_MS, StepReason::Authority);
        };
        let talks = |universe: &mut Universe| {
            [SPACE, SHIP].map(|cell| {
                let cell = universe.cell_mut(cell).map(|cell| cell.snapshot());
                cell.map_or(0, |snapshot| snapshot.talk.conversations.len())
            })
        };
        let heading = |universe: &mut Universe| -> Result<[i16; 3], String> {
            let (_, state) = Walker::body(universe, both[0])?;
            let mut angles = moves::view_angles(0.0, 0.0);
            angles[1] = angles[1].wrapping_sub(state.view_offset[1]);
            Ok(angles)
        };
        for held in [false, true] {
            let command = Command {
                angles: heading(&mut universe)?,
                buttons: if held { crate::buttons::USE } else { 0 },
                ..Command::default()
            };
            step(&mut universe, command);
        }
        for _ in 0..10 {
            step(&mut universe, Command::default());
        }
        let before = talks(&mut universe);
        let world = &mut (universe.cell_mut(SPACE).ok_or("no cell")?.sim_mut()).world;
        let mut bodies = world.query::<(&Id, &mut Player)>();
        for (id, mut player) in bodies.iter_mut(world) {
            if id.0 == both[goes] {
                player.0.origin[0] = DOOR + 25.0;
            }
        }
        let mut ticks = 0;
        while talks(&mut universe) != [0, 0] && ticks < 100 {
            step(&mut universe, Command::default());
            ticks += 1;
        }
        let homes = both.map(|id| universe.entity_cell(id));
        let (_, stood) = Walker::body(&mut universe, both[0])?;
        for _ in 0..125 {
            let command = Command {
                angles: heading(&mut universe)?,
                forward: 127,
                ..Command::default()
            };
            step(&mut universe, command);
        }
        let (_, state) = Walker::body(&mut universe, both[0])?;
        let walked = math::length(math::sub(state.origin, stood.origin)) * UNIT;
        let mut wanted = [Some(SPACE); 2];
        wanted[goes] = Some(SHIP);
        let line = format!(
            "{name} goes: {before:?} conversations before, none {ticks} ticks later, the two in {homes:?}, and the player walks {walked:.1} m"
        );
        if before != [1, 0] || ticks > 3 || homes != wanted || walked < 1.0 {
            return Err(line);
        }
        told.push(line);
    }
    Ok(told.join("; "))
}

pub fn probes() -> Checks {
    let check = |flight| {
        let walked = walk(flight, PROBE_WALKS)?;
        match walked.is_exact() {
            true => Ok(walked.to_string()),
            false => Err(walked.to_string()),
        }
    };
    vec![
        ("an airlock of a ship that turns", check(NEAR)),
        ("the same airlock 3.5 km from the origin", check(FAR)),
        ("a carrier crosses with a fighter and its pilot", carrier()),
        (
            "a conversation ends when one of the two goes into another cell",
            talk_ends(),
        ),
    ]
}
