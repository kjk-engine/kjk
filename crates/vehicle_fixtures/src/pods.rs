//! What the checks in `vehicle_probes::pods` and in other crates begin with.

use crate::COURIER;
use crate::Drive;
use crate::checked;
use crate::forced::MATE;
use crate::forced::OWNER;
use crate::forced::RAIDER;
use crate::forced::Raid;
use crate::holding;
use crate::length;
use crate::level_on;
use crate::turrets::FREIGHTER;
use crate::vehicles;
use collision::BoxWorld;
use sim::probe::check;
use sim::{Command, LevelCraft, TickInput};
use sim_core::math::sub;
use sim_core::{InternId, SimId};
use sim_world::craft::{CraftState, vehicle_buttons};
use sim_world::notice::Notice;
use vehicle_api::{VehicleCatalog, VehicleDef};

pub const POD: &str = "kjk.vehicles:vehicle/escape_pod";

pub const ADRIFT: &str = "kjk.vehicles:object/person_adrift";

pub fn ejecting() -> Command {
    holding(Command::default(), vehicle_buttons::EJECT)
}

/// The craft that the player sits in.
pub fn ship_of(drive: &mut Drive) -> Option<SimId> {
    let player = drive.player();
    Some(drive.universe.craft(player)?.attached?.parent)
}

pub fn is_a(state: &CraftState, vehicle: &str) -> bool {
    (state.body).is_some_and(|body| body.class == InternId::of(vehicle))
}

pub fn wreck(craft: &mut CraftState) {
    if let Some(systems) = &mut craft.systems {
        systems.hull = 0;
    }
}

/// A pilot leaves a wreck without a pod, drifts in space, and another ship takes the pilot on
/// board as soon as it has a free seat.
pub fn drifts() -> Result<String, String> {
    let mut raid = Raid::with_mate([6.4, -1.7])?;
    let (ship, rescuer, who) = (raid.ship, raid.pod, raid.who[usize::from(OWNER.0)]);
    let parts = |raid: &mut Raid, hull: i32| {
        raid.change(ship, |craft| {
            if let Some(systems) = &mut craft.systems {
                systems.hull = hull;
                for part in &mut systems.parts {
                    part.integrity = 0;
                }
            }
        })
    };
    // Nobody jumps out of a ship that still works.
    parts(&mut raid, 100)?;
    raid.press(&[(OWNER, ejecting())]);
    let refused = raid.told();
    parts(&mut raid, 0)?;
    let before = raid.craft(ship)?.body.ok_or("no ship")?.body;
    raid.press(&[(OWNER, ejecting())]);
    let quiet = raid.told();
    let holds = |raid: &mut Raid| -> Result<SimId, String> {
        let on = raid.craft(who)?.attached.ok_or("the pilot sits nowhere")?;
        Ok(on.parent)
    };
    let object = holds(&mut raid)?;
    let new = raid.craft(object)?;
    let is_object = is_a(&new, ADRIFT) && new.object.is_some();
    let body = new.body.ok_or("the object has no body")?.body;
    let speed = length(sub(body.vel, before.vel));
    raid.reload()?;
    raid.run(TickInput::default(), 3.0);
    let later = raid.craft(object)?.body.ok_or("the object is gone")?.body;
    let far = length(sub(later.pos.metres_f32(), body.pos.metres_f32()));

    // The other ship has no free seat at first.
    let shut = |raid: &mut Raid, shut: bool| {
        raid.change(rescuer, |craft| {
            let seats = craft.seats.iter_mut().flat_map(|seats| &mut seats.0);
            seats.for_each(|seat| seat.shut = Some(shut));
        })
    };
    let rescues = holding(Command::default(), vehicle_buttons::USE_OBJECT);
    shut(&mut raid, true)?;
    raid.press(&[(RAIDER, rescues)]);
    let full = raid.told();
    let still = holds(&mut raid)?;
    shut(&mut raid, false)?;
    raid.press(&[(RAIDER, rescues)]);
    let told = raid.told();
    let home = holds(&mut raid)?;
    let seats = raid.craft(rescuer)?.seats.ok_or("the ship has no seats")?;
    let seat = seats.0.iter().position(|seat| seat.occupant == Some(who));
    let is_gone = raid.craft(object).is_err();
    check(
        refused == [(OWNER, Notice::CannotUse)]
            && quiet.is_empty()
            && is_object
            && (speed - 1.5).abs() < 0.05
            && (far - speed * 3.0).abs() < 0.5
            && full == [(RAIDER, Notice::CannotUse)]
            && still == object
            && told.is_empty()
            && home == rescuer
            && seat == Some(2)
            && is_gone,
        format!(
            "in a ship that works the key said {refused:?}. From the wreck the pilot drifted away with {speed:.2} m/s and was {far:.1} m farther away after 3 s. A ship without a free seat was told {full:?}. With free seats the pilot sat in the seat {seat:?} of it, and the object was gone: {is_gone}"
        ),
    )
}

/// A ship is in the level from the start and out of action, as the stage of the game has it that
/// shows how a ship breaks up. `stage` gives the changes of its record and its place there. The
/// player sits down in it and drifts in space afterwards.
pub fn on_a_stage(
    stage: impl Fn(&VehicleCatalog, &VehicleDef) -> (String, LevelCraft),
) -> Result<String, String> {
    let (mut done, mut wrong) = (Vec::new(), Vec::new());
    for name in [COURIER, FREIGHTER, "kjk.vehicles:vehicle/frigate"] {
        let whole = vehicles()?;
        let ship = whole.vehicle(InternId::of(name)).ok_or("no such ship")?;
        let (changes, start) = stage(&whole, ship);
        let changes = record::parse_record_toml(&changes, "stage.rec.toml")?;
        let records = crate::builtin()?
            .records()?
            .with(&[("probe.stage".to_string(), changes)])?;
        let catalog = checked(&records)?;
        let ship = catalog.vehicle(start.vehicle).ok_or("the ship is gone")?;
        let after_s = ship.record.breaks_up_ms.ok_or("the ship stays")? as f32 / 1_000.0;
        let here = LevelCraft {
            at: [0.0; 3],
            ..start
        };
        let level = level_on(BoxWorld::new(), catalog.clone())?.with_crafts(vec![here]);
        let mut drive = Drive::in_level(level, true)?;
        drive.step(Command::default(), None);
        let crafts = drive.snapshot()?.crafts;
        let (id, state) = crafts.first().ok_or("the level has no ship")?;
        let is_out = catalog
            .vehicle(start.vehicle)
            .is_some_and(|ship| ship.is_disabled(state.systems.as_ref()));
        drive.craft = *id;
        drive.enter(0);
        drive.seated(0)?;
        drive.run(Command::default(), after_s - 1.5);
        let stays = drive.state().is_ok();
        drive.run(Command::default(), 2.0);
        let is_gone = drive.state().is_err();
        let on = ship_of(&mut drive).and_then(|on| drive.universe.craft(on));
        let drifts = on.is_some_and(|on| is_a(&on, ADRIFT));
        let steps = [
            ("it starts as a wreck", start.is_wreck),
            ("it is out of action", is_out),
            ("it stays for a while", stays),
            ("it is gone afterwards", is_gone),
            ("its pilot drifts", drifts),
        ];
        let failed = steps.iter().filter(|(_, is_right)| !is_right);
        wrong.extend(failed.map(|(step, _)| format!("{name}: {step}")));
        done.push(name);
    }
    check(
        wrong.is_empty(),
        format!(
            "each ship breaks up at its time, and its pilot drifts in space: {done:?}. Not true: {wrong:?}"
        ),
    )
}

/// The crew of a ship leaves it. `between` runs in the middle of each part.
pub fn whole(raid: &mut Raid, between: fn(&mut Raid) -> Result<(), String>) -> Result<(), String> {
    raid.press(&[(MATE, ejecting())]);
    between(raid)?;
    raid.run(TickInput::default(), 0.5);
    raid.press(&[(OWNER, ejecting())]);
    between(raid)?;
    raid.run(TickInput::default(), 1.0);
    between(raid)?;
    raid.run(TickInput::default(), 1.0);
    Ok(())
}
