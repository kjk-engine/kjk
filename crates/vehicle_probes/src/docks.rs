//! Checks of docking. A player flies the courier to a station that turns, docks,
//! walks from the ship into the station and back, and flies away again.

use std::sync::Arc;

use collision::{BoxWorld, Solid};
use sim::action::Action;
use sim::hooks::{Hooks, ModHooks};
use sim::math::{atan2_deg, sub};
use sim::motion::AnimTable;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{Command, Level, Universe, UniverseHead, UniverseLoadPolicy, WorldConfig, buttons};
use sim_core::hooks::{ComponentDescriptor, ComponentSize, ComponentSync};
use sim_core::universe::{CellFrame, CellKind, FrameMotion};
use sim_core::{CellId, CraftPos, DetQuat, InternId, Medium, SimId};
use sim_world::craft::{Contact, CraftBody, RigidState, vehicle_buttons};
use sim_world::motion::MotionState;
use sim_world::notice::Notice;
use vehicle_api::VehicleCatalog;

use crate::{
    CELL as SPACE, COURIER, Drive, PLAYER, TICKS_A_SECOND, holding, length, soles, vehicles,
};

pub const STATION: &str = "kjk.vehicles:vehicle/waystation";

/// The inside of the courier.
pub const ABOARD: CellId = CellId(1);
/// The inside of the station.
pub const INSIDE: CellId = CellId(2);

/// The numbers of the two ports among the hardpoints.
pub const AIRLOCK: u8 = 0;
pub const DOCK_FRONT: u8 = 0;

/// How far the two ports are from each other at the start, in metres.
pub const GAP_M: f64 = 6.0;

/// The height of the floor inside of both, in metres from the middle.
pub const FLOOR_M: f32 = -1.0;

/// How fast the station turns, in radians per second.
const SPIN: f32 = 0.01;

/// How many steps the stairs of the courier have.
const STEPS: usize = 5;

/// The deck of the courier with the wall that the airlock is in, and its stairs.
fn aboard() -> BoxWorld {
    let boxes = [
        ([-8.5, -2.6, FLOOR_M - 0.5], [8.5, 4.3, FLOOR_M]),
        ([-8.5, 2.6, FLOOR_M], [2.2, 3.0, 1.5]),
        ([3.8, 2.6, FLOOR_M], [8.5, 3.0, 1.5]),
    ];
    // The stairs on the right side go down to the ground that the ship stands on.
    let stairs = (0..STEPS).map(|nth| {
        let (top, near) = (FLOOR_M - 0.23 * (nth + 1) as f32, -2.6 - 0.6 * nth as f32);
        let far = near - if nth + 1 == STEPS { 2.0 } else { 0.6 };
        Solid::level([0.2, far, top - 0.3], [1.8, near, top])
    });
    stairs.fold(boxes_of(&boxes), BoxWorld::with)
}

/// The corridor behind the front dock of the station.
fn corridor() -> BoxWorld {
    let boxes = [
        ([24.0, -2.0, FLOOR_M - 0.5], [39.3, 2.0, FLOOR_M]),
        ([37.6, -2.0, FLOOR_M], [38.0, -0.8, 1.5]),
        ([37.6, 0.8, FLOOR_M], [38.0, 2.0, 1.5]),
    ];
    boxes_of(&boxes)
}

fn boxes_of(boxes: &[([f32; 3], [f32; 3])]) -> BoxWorld {
    (boxes.iter()).fold(BoxWorld::new(), |world, (low, high)| {
        world.with(Solid::level(*low, *high))
    })
}

pub fn level_of(name: &str, solids: BoxWorld, catalog: &Arc<VehicleCatalog>) -> Level {
    Level::new(name, Arc::new(solids), Arc::new(AnimTable::stand_in()))
        .with_stage_plugins(Vec::new())
        .with_vehicles(Arc::clone(catalog))
}

/// The level of `cell` in the universe of a [`Voyage`]. `space` is the level that
/// the ship and the station fly in. Its scripts also run in the insides when they know vehicles.
pub fn level_at(cell: CellId, space: &Level, catalog: &Arc<VehicleCatalog>) -> Level {
    let inside = |solids| {
        let level = level_of("inside", solids, catalog).with_mods(space.mods().cloned());
        let scripts = (space.scripts()).filter(|scripts| scripts.knows_vehicles());
        match (scripts, crate::empty_module()) {
            (Some(scripts), Ok(module)) => {
                (level.with_module(module)).with_scripts(Arc::clone(scripts))
            }
            _ => level,
        }
    };
    match cell {
        ABOARD => inside(aboard()),
        INSIDE => inside(corridor()),
        _ => space.clone(),
    }
}

/// Where the inside of `craft` is. It goes along with the craft.
pub fn frame_of(cell: CellId, craft: SimId) -> CellFrame {
    let mut frame = CellFrame::root(cell).of_kind(CellKind::Interior);
    frame.motion = FrameMotion::Anchored {
        cell: SPACE,
        entity: craft,
    };
    frame
}

/// Where the port `port` of `craft` is, in metres, and the direction in which it
/// looks.
pub fn port_of(
    catalog: &VehicleCatalog,
    craft: &CraftBody,
    port: u8,
) -> Result<([f64; 3], [f64; 3]), String> {
    let def = catalog.vehicle(craft.class).ok_or("an unknown vehicle")?;
    let port = def.dock(port).ok_or("no port")?;
    let (at, to_port) = (
        craft.body.pos.metres(),
        craft.body.rot.turn(port.at.pos.metres()),
    );
    Ok((
        std::array::from_fn(|axis| at[axis] + to_port[axis]),
        craft.body.rot.turn(port.out()),
    ))
}

/// The courier at the front dock of the station, with the player in the pilot's
/// seat.
pub struct Voyage {
    pub drive: Drive,
    pub station: SimId,
}

impl Voyage {
    /// `gap` is how far the ports are apart, in metres, and `askew` by how many
    /// degrees the ship is turned out of the right direction.
    pub fn new(gap: f64, askew: f32) -> Result<Self, String> {
        let drive = Drive::on_foot(BoxWorld::new(), vehicles()?, true)?;
        Self::from_drive(drive, gap, askew)
    }

    /// The same for a player who is alone in a level already.
    pub fn from_drive(mut drive: Drive, gap: f64, askew: f32) -> Result<Self, String> {
        let catalog = Arc::clone(drive.level.vehicles());
        let named = |name| (catalog.vehicle(InternId::of(name))).ok_or("there is no such vehicle");
        let (courier, station) = (named(COURIER)?, named(STATION)?);
        // The airlock is on the left side of the ship and looks at the station,
        // so the nose points along the Y axis.
        let nose = vehicle_api::turned([90.0 + askew, 0.0, 0.0]);
        let from = soles(&drive.character()?).map(f64::from);
        let seat = nose.turn(courier.seats[0].record.at.map(f64::from));
        let middle: [f64; 3] = std::array::from_fn(|axis| from[axis] - seat[axis]);
        let port = courier.dock(AIRLOCK).ok_or("the courier has no port")?;
        let theirs = station.dock(DOCK_FRONT).ok_or("the station has no port")?;
        let to_port = nose.turn(port.at.pos.metres());
        let away = [gap, 0.4, -0.3];
        let there: [f64; 3] = std::array::from_fn(|axis| {
            middle[axis] + to_port[axis] - away[axis] - theirs.at.pos.metres()[axis]
        });
        let place = |at| CraftPos::from_metres(at).ok_or("the place is out of reach");
        let ship = RigidState::at(place(middle)?, nose);
        let hub = RigidState {
            spin: [0.0, 0.0, SPIN],
            ..RigidState::at(place(there)?, DetQuat::IDENTITY)
        };
        let mut spawned = [(courier, ship), (station, hub)]
            .into_iter()
            .map(|(def, body)| {
                let craft =
                    catalog.new_craft(def, body, Medium::Vacuum, || sim_core::PartInstanceId(0));
                drive.universe.spawn_craft_in_cell(SPACE, &craft)
            });
        let ship = spawned.next().flatten().ok_or("no number is left")?;
        let station = spawned.next().flatten().ok_or("no number is left")?;
        drop(spawned);
        drive.craft = ship;
        drive.enter(0);
        drive.seated(0)?;
        Ok(Self { drive, station })
    }

    /// Makes the insides of the two crafts active cells.
    pub fn with_insides(mut self) -> Result<Self, String> {
        let catalog = Arc::clone(self.drive.level.vehicles());
        for (cell, craft) in [(ABOARD, self.drive.craft), (INSIDE, self.station)] {
            let level = level_at(cell, &self.drive.level, &catalog);
            let (frame, config) = (frame_of(cell, craft), WorldConfig::one_seat());
            (self.drive.universe).activate_cell(cell, frame, level, config)?;
        }
        Ok(self)
    }

    fn body(&mut self, craft: SimId) -> Result<CraftBody, String> {
        let state = self.drive.universe.craft(craft);
        state
            .and_then(|state| state.body)
            .ok_or_else(|| format!("{craft:?} has no body"))
    }

    /// The way from the port of the courier to that of the station in metres,
    /// and the angle between the directions in which they look, in degrees. It is
    /// 0 when they look at each other.
    fn ports(&mut self) -> Result<([f64; 3], f64), String> {
        let catalog = Arc::clone(self.drive.level.vehicles());
        let [own, other] = [(self.drive.craft, AIRLOCK), (self.station, DOCK_FRONT)].map(
            |(craft, port)| -> Result<([f64; 3], [f64; 3]), String> {
                port_of(&catalog, &self.body(craft)?, port)
            },
        );
        let ((own, out), (other, in_)) = (own?, other?);
        let way = std::array::from_fn(|axis| other[axis] - own[axis]);
        let sum = (0..3)
            .map(|axis| (out[axis] + in_[axis]).powi(2))
            .sum::<f64>();
        Ok((way, sum.sqrt().to_degrees()))
    }

    pub fn gap(&mut self) -> Result<f64, String> {
        let (way, _) = self.ports()?;
        Ok(way.iter().map(|part| part * part).sum::<f64>().sqrt())
    }

    fn contact(&mut self) -> Result<Contact, String> {
        Ok(self.drive.body()?.contact)
    }

    fn is_held(&mut self) -> Result<bool, String> {
        Ok(self.contact()? == Contact::Docked(self.station, DOCK_FRONT))
    }

    pub(crate) fn presses_dock(&mut self) {
        let press = holding(Command::default(), vehicle_buttons::DOCK);
        self.drive.step(press, None);
    }

    /// Flies to the left until the ports are `near` metres apart.
    pub(crate) fn approach(&mut self, near: f64) -> Result<(), String> {
        let left = Command {
            right: -10,
            ..Command::default()
        };
        for _ in 0..10 * TICKS_A_SECOND {
            if self.gap()? < near {
                return Ok(());
            }
            self.drive.step(left, None);
        }
        Err(format!("the ship stays {:.2} m away", self.gap()?))
    }

    /// Docks, and waits until the ship is in its place. The answer is how many
    /// seconds that took.
    pub fn dock(&mut self) -> Result<f32, String> {
        self.approach(2.0)?;
        self.presses_dock();
        if !self.is_held()? {
            let told = self.drive.notices();
            return Err(format!("the port did not catch the ship: {told:?}"));
        }
        for tick in 0..20 * TICKS_A_SECOND {
            let (gap, angle) = (self.gap()?, self.ports()?.1);
            if gap < 0.000_01 && angle < 0.000_1 {
                return Ok(tick as f32 / TICKS_A_SECOND as f32);
            }
            self.drive.step(Command::default(), None);
        }
        let (way, angle) = self.ports()?;
        Err(format!(
            "the ship does not arrive: {way:?}, {angle:.4} degrees"
        ))
    }

    /// The cell of the player's character and the character itself.
    fn character(&mut self) -> Result<(CellId, MotionState), String> {
        let player = self.drive.player;
        let universe: &mut Universe = &mut self.drive.universe;
        let cell = universe.entity_cell(player).ok_or("the player is gone")?;
        let snapshot = universe.cell_mut(cell).ok_or("no cell")?.snapshot();
        let state = (snapshot.entities.iter())
            .find(|entity| entity.id == player)
            .and_then(|entity| entity.player);
        Ok((cell, state.ok_or("the player has no body")?))
    }

    /// The universe with the ship, the station and the player's character.
    pub fn universe(&mut self) -> &mut Universe {
        &mut self.drive.universe
    }

    /// The pilot gets up and stands in the ship.
    pub fn stands_up(&mut self) -> Result<(), String> {
        let press = Command {
            buttons: buttons::USE,
            ..Command::default()
        };
        self.drive.step(press, None);
        self.stands_in(ABOARD)
    }

    /// The character walks to `goal` in its cell for one tick, in metres. The answer is whether it
    /// was there already.
    pub fn walk_a_tick(&mut self, goal: [f32; 2]) -> Result<bool, String> {
        let (_, state) = self.character()?;
        let at = soles(&state);
        let way = [goal[0] - at[0], goal[1] - at[1]];
        if way[0].hypot(way[1]) < 0.2 {
            return Ok(true);
        }
        let mut angles = view_angles(0.0, atan2_deg(way[1], way[0]));
        angles[1] = angles[1].wrapping_sub(state.view_offset[1]);
        let command = Command {
            angles,
            forward: 127,
            ..Command::default()
        };
        self.drive.step(command, None);
        Ok(false)
    }

    /// Walks to `goal` in the cell that the character is in, in metres, until it
    /// is there or in another cell.
    pub fn walk(&mut self, goal: [f32; 2]) -> Result<(), String> {
        let (start, _) = self.character()?;
        for _ in 0..15 * TICKS_A_SECOND {
            if self.character()?.0 != start || self.walk_a_tick(goal)? {
                return Ok(());
            }
        }
        let (cell, state) = self.character()?;
        let at = soles(&state);
        Err(format!(
            "the character stops at {at:.2?} in {cell:?} and not at {goal:?}"
        ))
    }

    /// Whether the character is in `cell` and stands on the floor there.
    pub fn stands_in(&mut self, wanted: CellId) -> Result<(), String> {
        for _ in 0..TICKS_A_SECOND / 4 {
            self.drive.step(Command::default(), None);
        }
        let (cell, state) = self.character()?;
        let at = soles(&state);
        if cell == wanted && state.ground.is_some() && (at[2] - FLOOR_M).abs() < 0.02 {
            return Ok(());
        }
        Err(format!(
            "the character is at {at:.2?} in {cell:?} and not in {wanted:?}"
        ))
    }
}

fn docks() -> Result<String, String> {
    let mut voyage = Voyage::new(GAP_M, 6.0)?;
    let took = voyage.dock()?;
    // It turns along with the station.
    let mut worst = 0.0f64;
    for _ in 0..5 * TICKS_A_SECOND {
        voyage.drive.step(Command::default(), None);
        worst = worst.max(voyage.gap()?);
    }
    let speed = length(voyage.drive.body()?.body.vel);
    check(
        worst < 0.000_01 && took < 5.0 && speed > 0.2,
        format!(
            "in its place after {took:.1} s, then at most {:.4} mm away while the station carried it with {speed:.2} m/s",
            worst * 1_000.0
        ),
    )
}

fn refused() -> Result<String, String> {
    let mut far = Voyage::new(GAP_M, 0.0)?;
    far.presses_dock();
    let mut askew = Voyage::new(2.0, 30.0)?;
    askew.presses_dock();
    let mut fast = Voyage::new(12.0, 0.0)?;
    let left = Command {
        right: -40,
        ..Command::default()
    };
    while fast.gap()? > 2.5 {
        fast.drive.step(left, None);
    }
    let speed = length(fast.drive.body()?.body.vel);
    fast.presses_dock();
    for (name, voyage, wanted) in [
        ("too far away", &mut far, Notice::OutOfReach),
        ("at a wrong angle", &mut askew, Notice::CannotUse),
        ("too fast", &mut fast, Notice::CannotUse),
    ] {
        let told = voyage.drive.notices();
        if voyage.is_held()? || !told.contains(&wanted) {
            return Err(format!(
                "the ship {name}: {:?}, {told:?}",
                voyage.contact()?
            ));
        }
    }
    Ok(format!(
        "{GAP_M} m away, turned by 30 degrees, and with {speed:.1} m/s"
    ))
}

fn leaves_the_port() -> Result<String, String> {
    let mut voyage = Voyage::new(GAP_M, 3.0)?;
    voyage.dock()?;
    // Held down, the key asks only once.
    let hold = holding(Command::default(), vehicle_buttons::DOCK);
    for _ in 0..TICKS_A_SECOND {
        voyage.drive.step(hold, None);
    }
    let (free, gap) = (voyage.contact()? == Contact::Free, voyage.gap()?);
    let right = Command {
        right: 40,
        ..Command::default()
    };
    voyage.drive.run(right, 2.0);
    let away = voyage.gap()?;
    check(
        free && gap > 0.3 && away > 10.0,
        format!("{gap:.2} m away after one second and {away:.1} m after two more"),
    )
}

/// The whole trip. The answer also says how often the character changed its cell.
fn walks_aboard() -> Result<String, String> {
    let mut voyage = Voyage::new(GAP_M, 4.0)?.with_insides()?;
    voyage.dock()?;
    let portals = voyage.drive.universe.portals().len();
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    voyage.drive.step(press, None);
    let stood = |error| format!("after standing up: {error}");
    voyage.stands_in(ABOARD).map_err(stood)?;
    voyage.walk([3.0, 0.6])?;
    voyage.walk([3.0, 4.0])?;
    voyage
        .stands_in(INSIDE)
        .map_err(|error| format!("in the station: {error}"))?;
    voyage.walk([30.0, 0.5])?;
    // A game that is saved in the station goes on in the same way.
    let head = voyage.drive.universe.to_head();
    let loaded = reload(&voyage, &head)?;
    voyage.stands_in(INSIDE)?;
    let alone = same_ticks(&mut voyage, loaded)?;
    voyage.walk([36.0, 0.0])?;
    voyage.walk([39.0, 0.0])?;
    voyage
        .stands_in(ABOARD)
        .map_err(|error| format!("back in the ship: {error}"))?;
    voyage.walk([3.0, 0.6])?;
    voyage.walk([5.2, 0.6])?;
    voyage.drive.enter(0);
    voyage.drive.seated(0)?;
    voyage.presses_dock();
    let right = Command {
        right: 40,
        ..Command::default()
    };
    voyage.drive.run(right, 2.0);
    let (away, left) = (voyage.gap()?, voyage.drive.universe.portals().len());
    check(
        portals == 1 && left == 0 && away > 10.0,
        format!(
            "{portals} doorway while docked and {left} afterwards, {alone} ticks the same after loading, {away:.1} m away at the end"
        ),
    )
}

pub fn reload(voyage: &Voyage, head: &UniverseHead) -> Result<Universe, String> {
    let head = UniverseHead::decode(&head.encode()).map_err(|error| error.to_string())?;
    let catalog = Arc::clone(voyage.drive.level.vehicles());
    let level = |cell| level_at(cell, &voyage.drive.level, &catalog);
    Universe::from_head(&head, level, UniverseLoadPolicy::default())
        .map(|loaded| loaded.universe)
        .map_err(|error| error.to_string())
}

fn same_ticks(voyage: &mut Voyage, mut loaded: Universe) -> Result<u64, String> {
    // The loaded game first catches up with the ticks since it was saved.
    let behind = TICKS_A_SECOND / 4;
    let mut input = sim::TickInput::default();
    input.insert(PLAYER, Command::default());
    let mut hash = None;
    for nth in (0..behind).rev() {
        let tick = voyage.drive.tick - nth;
        let step = loaded.step(tick, &input, crate::TICK_MS, sim::StepReason::Authority);
        hash = Some(step.universe_hash());
    }
    for nth in 0..TICKS_A_SECOND {
        let own = voyage.drive.step(Command::default(), None);
        let step = loaded.step(
            voyage.drive.tick,
            &input,
            crate::TICK_MS,
            sim::StepReason::Authority,
        );
        if own.universe_hash() != step.universe_hash() {
            return Err(format!(
                "the loaded game differs after {nth} ticks, {hash:?}"
            ));
        }
    }
    Ok(behind + TICKS_A_SECOND)
}

/// Nobody gets into a seat of a ship with an inside from outside, and nobody
/// inside gets into one that is too far away.
fn from_far() -> Result<String, String> {
    let mut voyage = Voyage::new(GAP_M, 0.0)?.with_insides()?;
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    voyage.drive.step(press, None);
    voyage.stands_in(ABOARD)?;
    voyage.walk([-6.0, 0.0])?;
    let vehicle = voyage.drive.craft;
    let enter = Action::EnterSeat { vehicle, seat: 0 };
    voyage.drive.step(Command::default(), Some(enter));
    let told: Vec<Notice> = (voyage.drive.universe.cell_mut(ABOARD))
        .map(|cell| cell.take_notices())
        .into_iter()
        .flatten()
        .map(|(_, notice)| notice)
        .collect();
    let (cell, state) = voyage.character()?;
    let off = sub(soles(&state), [-6.0, 0.0, FLOOR_M]);
    check(
        cell == ABOARD && told.contains(&Notice::OutOfReach) && length(off) < 0.5,
        format!("it stays {:.1} m behind the seat", 6.5 - soles(&state)[0]),
    )
}

/// The mod whose component shuts an airlock.
const LOCKS: &str = "probe.locks";

/// The airlock of a vehicle asks the component `hatch`.
const HATCH: &str = r#"
[fields.hardpoints.airlock]
shut_by = "probe.locks:hatch"
"#;

/// A mod with the component `hatch` of one byte.
pub(crate) struct Locks;

impl ModHooks for Locks {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        hooks.mod_ids.insert(0, LOCKS.to_string());
        hooks.components.push(ComponentDescriptor {
            mod_id: LOCKS.to_string(),
            component_id: "hatch".to_string(),
            size: ComponentSize::Fixed(1),
            sync: ComponentSync::AllPeers,
            mod_index: 0,
            local_index: 0,
        });
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x4C; 32]
    }
}

/// Empty space with a mod that can shut the airlock of `vehicle`.
pub(crate) fn with_a_lock(vehicle: &str) -> Result<Level, String> {
    void_with(vehicle, HATCH)
}

/// Empty space with the same mod, which changes the fields `fields` of `vehicle`.
pub(crate) fn void_with(vehicle: &str, fields: &str) -> Result<Level, String> {
    let hatch = format!("schema = 1\nrecord = \"{vehicle}\"\n{fields}");
    let own = record::parse_record_toml(&hatch, "hatch.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[(LOCKS.to_string(), own)])?;
    let catalog = Arc::new(crate::checked(&records)?);
    Ok(level_of("void", BoxWorld::new(), &catalog).with_mods(Some(Arc::new(Locks))))
}

/// The mod sets its component of the player's ship to `state`.
pub(crate) fn shuts(drive: &mut Drive, state: u8) -> Result<(), String> {
    let craft = drive.craft;
    let cell = drive.universe.cell_mut(SPACE).ok_or("no cell")?;
    (cell.sim_mut().mod_components_mut()).set(0, craft, vec![state]);
    Ok(())
}

/// A mod shuts the airlock of the courier with its component. While it is locked the doorway is
/// gone and the player stays in the ship. When the mod opens it, the player walks into the station.
/// With the value 2 the port does not take the ship at all.
fn shut_by_a_mod() -> Result<String, String> {
    let start = || -> Result<Voyage, String> {
        let level = with_a_lock(COURIER)?;
        Voyage::from_drive(Drive::in_level(level, true)?, GAP_M, 4.0)?.with_insides()
    };
    let mut voyage = start()?;
    voyage.dock()?;
    let doorways = |voyage: &Voyage| voyage.drive.universe.portals().len();
    let open = doorways(&voyage);
    shuts(&mut voyage.drive, 1)?;
    voyage.drive.run(Command::default(), 0.1);
    let locked = doorways(&voyage);
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    voyage.drive.step(press, None);
    voyage.stands_in(ABOARD)?;
    voyage.walk([3.0, 0.6])?;
    shuts(&mut voyage.drive, 0)?;
    voyage.drive.run(Command::default(), 0.1);
    let again = doorways(&voyage);
    voyage.walk([3.0, 4.0])?;
    voyage.stands_in(INSIDE)?;
    // The same way with a port that takes no ship.
    let mut refused = start()?;
    shuts(&mut refused.drive, 2)?;
    let stays_away = refused.dock().is_err() && !refused.is_held()?;
    check(
        [open, locked, again] == [1, 0, 1] && stays_away,
        format!(
            "{open} doorway after docking, {locked} while the mod locks it and {again} afterwards. A port with the value 2 takes no ship: {stays_away}"
        ),
    )
}

/// The probe group `docks`.
pub fn probes() -> Checks {
    vec![
        ("a ship docks at a station that turns", docks()),
        ("a port refuses a ship", refused()),
        ("a ship leaves its port", leaves_the_port()),
        ("a pilot walks into the station and back", walks_aboard()),
        ("a seat inside is out of reach", from_far()),
        ("a mod shuts an airlock", shut_by_a_mod()),
        (
            "every ship docks at every other one",
            crate::dock_pairs::every_pair(),
        ),
    ]
}
