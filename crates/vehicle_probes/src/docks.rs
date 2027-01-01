//! Checks of docking. A player flies the courier to a station that turns, docks,
//! walks from the ship into the station and back, and flies away again.

use std::sync::Arc;
pub use vehicle_fixtures::docks::{
    ABOARD, AIRLOCK, DOCK_FRONT, FLOOR_M, GAP_M, INSIDE, STATION, Voyage, frame_of, level_at,
    level_of, port_of,
};

use collision::BoxWorld;
use sim::action::Action;
use sim::hooks::{Hooks, ModHooks};
use sim::math::sub;
use sim::probe::{Checks, check};
use sim::{Command, Level, Universe, UniverseHead, UniverseLoadPolicy, buttons};
use sim_core::hooks::{ComponentDescriptor, ComponentSize, ComponentSync};
use sim_world::craft::{Contact, vehicle_buttons};
use sim_world::notice::Notice;

use crate::{CELL as SPACE, COURIER, Drive, PLAYER, TICKS_A_SECOND, holding, length, soles};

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
