//! Checks of the guns of vehicles: how fast they fire, what their shots hit and
//! what a hit does.

use std::sync::Arc;

use collision::{BoxWorld, Solid, UNIT};
use record::{ContentRecords, parse_record_toml};
use sim::combat::FriendlyFire;
use sim::hooks::ModeCaps;
use sim::math::scale;
use sim::probe::{Checks, check};
use sim::{Command, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy, buttons};
use sim_core::craft::Stat;
use sim_core::{CraftPos, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{CraftPilot, CraftShot, CraftState, CraftSystems, RigidState, StatEffect};
use vehicle_api::{VehicleCatalog, apart, turned};

use crate::{BIKE, CELL, COURIER, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, checked, vehicles};

pub const STATION: &str = "kjk.vehicles:vehicle/waystation";

/// How many guns the courier has.
const GUNS: usize = 2;

/// How far the hull of the station goes from its middle, in metres.
pub(crate) const HUB_M: f32 = 25.0;

/// A gun for the nose of the bike, as a mod adds it.
pub(crate) const ARMED: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.hardpoints.nose_gun]
kinds = ["weapon"]
size = 1
at = [3.4, 0.0, 0.0]
[records.fields.seats.pilot]
channels = ["flight", "weapons.0"]
[records.fields.loadout]
nose_gun = "kjk.vehicles:part/light_laser_cannon"
"#;

/// A courier whose two guns have a spread of 4 degrees.
const WILD: &str = r#"
schema = 1

[[records]]
record = "probe.guns:part/wild_gun"
[records.fields]
name = "Wild gun"
kind = "weapon"
[records.fields.gun]
shot = "kjk.vehicles:shot/light_laser"
interval_ms = 200
spread_deg = 4

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields.loadout]
gun_left = "probe.guns:part/wild_gun"
gun_right = "probe.guns:part/wild_gun"
"#;

/// The points of a new hull, or those of the record.
pub type Hull = Option<i32>;
pub const WHOLE: Hull = None;
const DEAD: Hull = Some(0);

/// The player at the guns of a courier.
pub struct Fight {
    pub drive: Drive,
}

/// A command that fires and does nothing else.
pub(crate) fn firing() -> Command {
    Command {
        buttons: buttons::ATTACK,
        ..Command::default()
    }
}

impl Fight {
    /// Open space with the player's courier in it.
    pub fn new() -> Result<Self, String> {
        Self::among(BoxWorld::new(), WHOLE)
    }

    fn among(solids: BoxWorld, state: Hull) -> Result<Self, String> {
        Self::with(Drive::on_foot(solids, vehicles()?, true)?, state)
    }

    /// Open space with the vehicles of `catalog`.
    pub(crate) fn among_vehicles(catalog: VehicleCatalog) -> Result<Self, String> {
        Self::with(Drive::on_foot(BoxWorld::new(), catalog, true)?, WHOLE)
    }

    /// A level without a module, as real open space is. The origin of its cell can
    /// move.
    pub fn in_the_void() -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let level = crate::docks::level_of("void", BoxWorld::new(), &catalog);
        Self::with(Drive::in_level(level, true)?, WHOLE)
    }

    pub(crate) fn with(mut drive: Drive, state: Hull) -> Result<Self, String> {
        let soles = crate::soles(&drive.character()?);
        let at = [soles[0] - 6.5, soles[1] - 0.6, soles[2] + 1.0];
        drive.craft = put(&mut drive, COURIER, at, (0.0, [0.0; 3]), (state, None))?;
        let mut fight = Self { drive };
        fight.drive.enter(0);
        fight.drive.seated(0)?;
        Ok(fight)
    }

    /// The middle of the player's ship.
    pub fn middle(&mut self) -> Result<[f32; 3], String> {
        Ok(self.drive.body()?.body.pos.metres_f32())
    }

    /// Puts another craft `at` metres from the player's ship, turned to the left
    /// by `yaw` degrees and with `vel` metres per second.
    pub fn target(
        &mut self,
        vehicle: &str,
        at: [f32; 3],
        yaw: f32,
        vel: [f32; 3],
    ) -> Result<SimId, String> {
        let middle = self.middle()?;
        let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
        put(&mut self.drive, vehicle, at, (yaw, vel), (WHOLE, None))
    }

    pub fn hull(&mut self, craft: SimId) -> Result<i32, String> {
        Ok(self.systems(craft)?.hull)
    }

    pub fn systems(&mut self, craft: SimId) -> Result<CraftSystems, String> {
        systems(self.drive.universe.craft(craft))
    }

    pub fn shots(&mut self) -> Result<Vec<CraftShot>, String> {
        Ok(self.drive.snapshot()?.shots)
    }

    /// Fires for `ticks` and returns the shots, each once.
    pub(crate) fn fire(&mut self, ticks: u64) -> Result<Vec<CraftShot>, String> {
        let mut fired = Vec::new();
        for _ in 0..ticks {
            self.drive.step(firing(), None);
            let shots = self.shots()?;
            let now = shots.last().map(|shot| shot.start_ms);
            let known = fired.last().map(|shot: &CraftShot| shot.start_ms);
            if now > known {
                fired.extend(shots.iter().filter(|shot| Some(shot.start_ms) == now));
            }
        }
        Ok(fired)
    }

    pub fn wait(&mut self, seconds: f32) {
        self.drive.run(Command::default(), seconds);
    }
}

fn systems(state: Option<CraftState>) -> Result<CraftSystems, String> {
    (state.and_then(|state| state.systems)).ok_or("the craft has no systems".into())
}

/// Puts a craft into the cell. Its shields are off, so every hit reaches the hull, and
/// so are its missile launchers.
pub fn put(
    drive: &mut Drive,
    vehicle: &str,
    at: [f32; 3],
    way: (f32, [f32; 3]),
    (hull, pilot): (Hull, Option<CraftPilot>),
) -> Result<SimId, String> {
    let catalog = Arc::clone(drive.level.vehicles());
    put_as(drive, vehicle, at, way, |craft| {
        only_guns(&catalog, craft);
        if let (Some(systems), Some(hull)) = (&mut craft.systems, hull) {
            systems.hull = hull;
        }
        craft.pilot = pilot;
    })
}

/// Switches the shield generators and the missile launchers of a new craft off.
pub(crate) fn only_guns(catalog: &VehicleCatalog, craft: &mut CraftState) {
    let Some(systems) = &mut craft.systems else {
        return;
    };
    systems.shields = [0; 4];
    for part in &mut systems.parts {
        let has_shield = (catalog.part(part.part)).is_some_and(|part| part.record.shield.is_some());
        let gun = catalog.gun(part.part);
        let is_launcher = gun.is_some_and(|gun| gun.shot.record.guidance.is_some());
        part.on = !has_shield && !is_launcher;
    }
}

/// Puts a craft into the cell after `change` had its way with it.
pub(crate) fn put_as(
    drive: &mut Drive,
    vehicle: &str,
    at: [f32; 3],
    (yaw, vel): (f32, [f32; 3]),
    change: impl FnOnce(&mut CraftState),
) -> Result<SimId, String> {
    let catalog = Arc::clone(drive.level.vehicles());
    let def = (catalog.vehicle(InternId::of(vehicle))).ok_or("there is no such vehicle")?;
    let at = CraftPos::from_metres(at.map(f64::from)).ok_or("the place is out of reach")?;
    let body = RigidState {
        vel,
        ..RigidState::at(at, turned([yaw, 0.0, 0.0]))
    };
    let mut parts = 0;
    let mut craft = catalog.new_craft(def, body, Medium::Vacuum, || {
        parts += 1;
        PartInstanceId(parts)
    });
    change(&mut craft);
    (drive.universe.spawn_craft_in_cell(CELL, &craft)).ok_or("no number is left".into())
}

/// The numbers of the courier's guns and of their shots.
pub(crate) struct Numbers {
    interval_ms: f32,
    pub damage: i32,
    pub speed: f32,
}

pub(crate) fn numbers(catalog: &VehicleCatalog) -> Result<Numbers, String> {
    let part = InternId::of("kjk.vehicles:part/light_laser_cannon");
    let gun = catalog.gun(part).ok_or("there is no such gun")?;
    Ok(Numbers {
        interval_ms: f32::from(gun.interval_ms),
        damage: i32::from(gun.shot.record.damage),
        speed: gun.shot.record.speed_m_s,
    })
}

/// The length of a tick does not change how many shots a gun fires.
fn rate() -> Result<String, String> {
    const RUN_MS: u32 = 4_800;
    let mut counted = Vec::new();
    for msec in [8, 12, 16, 48] {
        let mut fight = Fight::new()?;
        let mut input = TickInput::default();
        input.insert(PLAYER, firing());
        let mut fired = 0;
        for _ in 0..RUN_MS / msec {
            fight.drive.tick += 1;
            let tick = fight.drive.tick;
            (fight.drive.universe).step(tick, &input, msec, StepReason::Authority);
            let snapshot = fight.drive.snapshot()?;
            fired += (snapshot.shots.iter())
                .filter(|shot| shot.start_ms == snapshot.time_ms)
                .count();
        }
        counted.push(fired);
    }
    let interval = numbers(vehicles_of(&Fight::new()?))?.interval_ms;
    let wanted = GUNS * (RUN_MS as f32 / interval) as usize;
    check(
        counted.iter().all(|fired| *fired == wanted),
        format!(
            "{counted:?} shots in {RUN_MS} ms with ticks of 8, 12, 16 and 48 ms, and {wanted} are right"
        ),
    )
}

pub(crate) fn vehicles_of(fight: &Fight) -> &VehicleCatalog {
    fight.drive.catalog()
}

/// Shots meet a station that comes closer at 3,000 m/s. In one tick a shot and
/// the station come 29 m closer, which is more than some of its parts are long.
fn head_on() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let damage = numbers(vehicles_of(&fight))?.damage;
    let station = fight.target(STATION, [5_000.0, 0.0, 0.0], 0.0, [-3_000.0, 0.0, 0.0])?;
    let whole = fight.hull(station)?;
    let fired = fight.fire(4 * TICKS_A_SECOND / 5)?.len();
    fight.wait(0.75);
    let lost = whole - fight.hull(station)?;
    let left = fight.shots()?.len();
    check(
        lost == damage * fired as i32 && fired > 0 && left == 0,
        format!("{fired} shots took {lost} points of {whole}, and {left} still fly"),
    )
}

/// A station crosses the way of the shots. Only the shots that meet it hit, and
/// none hits the place where it was.
fn crossing() -> Result<String, String> {
    const FAR_M: f32 = 500.0;
    const SPEED: f32 = 200.0;
    const START_M: f32 = -220.0;
    let mut fight = Fight::new()?;
    let Numbers { damage, speed, .. } = numbers(vehicles_of(&fight))?;
    let station = fight.target(STATION, [FAR_M, START_M, 0.0], 0.0, [0.0, SPEED, 0.0])?;
    let whole = fight.hull(station)?;
    let middle = fight.middle()?;
    let start_ms = fight.drive.snapshot()?.time_ms;
    let fired = fight.fire(3 * TICKS_A_SECOND / 2)?;
    fight.wait(1.5);
    let hits = (whole - fight.hull(station)?) / damage;
    // Where the station is when the shot is at its middle, on its near and on its
    // far side.
    let meets = |shot: &&CraftShot| {
        let from = shot.from.metres_f32();
        let fired_at = (shot.start_ms - start_ms) as f32 / 1_000.0;
        let far = FAR_M - (from[0] - middle[0]);
        [far - HUB_M, far + HUB_M].iter().any(|far| {
            let y = START_M + SPEED * (fired_at + far / speed);
            (from[1] - middle[1] - y).abs() <= HUB_M
        })
    };
    let wanted = fired.iter().filter(meets).count() as i32;
    check(
        hits == wanted && wanted > 0 && (wanted as usize) < fired.len(),
        format!(
            "{hits} of {} shots hit, and {wanted} are right",
            fired.len()
        ),
    )
}

/// Two ships look at each other, so each gun of the player's ship hits a gun of
/// the other one. The other ship is out of action in the end.
fn wears_down() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let Numbers { damage, .. } = numbers(vehicles_of(&fight))?;
    let other = fight.target(COURIER, [200.0, 0.0, 0.0], 180.0, [0.0; 3])?;
    let whole = fight.hull(other)?;
    let cannon = InternId::of("kjk.vehicles:part/light_laser_cannon");
    let mut broken_at = None;
    let mut seconds = 0.0;
    while fight.hull(other)? > 0 && seconds < 30.0 {
        fight.fire(1)?;
        seconds += TICK_MS as f32 / 1_000.0;
        let parts = fight.systems(other)?.parts;
        let guns = parts.iter().filter(|part| part.part == cannon);
        if broken_at.is_none() && guns.clone().all(|part| part.integrity == 0) {
            broken_at = Some(fight.hull(other)?);
        }
    }
    let hull = fight.hull(other)?;
    let broken_at = broken_at.ok_or("the guns of the other ship still work")?;
    let own = fight.drive.craft;
    let unhurt = fight.hull(own)? == whole;
    check(
        hull == 0 && unhurt && broken_at > 0,
        format!(
            "the guns of the other ship broke at {broken_at} points of its {whole}, and its hull after {seconds:.1} s of shots with {damage} points each"
        ),
    )
}

/// A ship without hull points goes on without its engines. A ship with nobody in
/// it stops, because its flight assist works.
fn out_of_action() -> Result<String, String> {
    const SPEED: f32 = 10.0;
    let mut fight = Fight::among(BoxWorld::new(), DEAD)?;
    let vel = [0.0, 0.0, SPEED];
    let whole = fight.target(COURIER, [300.0, 0.0, 0.0], 0.0, vel)?;
    let before = fight.middle()?;
    let at = [before[0] + 400.0, before[1], before[2]];
    let dead = put(&mut fight.drive, COURIER, at, (0.0, vel), (DEAD, None))?;
    let command = Command {
        forward: 127,
        ..firing()
    };
    fight.drive.run(command, 5.0);
    let fired = fight.shots()?.len();
    let mut speed = |craft: SimId| -> Result<f32, String> {
        let body = (fight.drive.universe.craft(craft))
            .and_then(|craft| craft.body)
            .ok_or("a ship is gone")?;
        Ok(crate::length(body.body.vel))
    };
    let (whole, dead) = (speed(whole)?, speed(dead)?);
    let moved = {
        let after = fight.middle()?;
        crate::length(std::array::from_fn(|axis| after[axis] - before[axis]))
    };
    check(
        whole < 0.01 && dead == SPEED && moved < 0.01 && fired == 0,
        format!(
            "the whole ship has {whole:.2} m/s and the dead one {dead:.2} m/s after 5 s. The dead ship of the player moved {moved:.3} m and fired {fired} shots"
        ),
    )
}

/// A wall stops the shots, so the ship behind it stays whole.
fn behind_wall() -> Result<String, String> {
    let wall = Solid::level([100.0, -50.0, -50.0], [100.2, 50.0, 50.0]);
    let mut fight = Fight::among(BoxWorld::new().with(wall), WHOLE)?;
    let other = fight.target(COURIER, [200.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let whole = fight.hull(other)?;
    let fired = fight.fire(TICKS_A_SECOND)?;
    fight.wait(1.0);
    let (hull, left) = (fight.hull(other)?, fight.shots()?.len());
    check(
        hull == whole && left == 0 && !fired.is_empty(),
        format!(
            "the ship has {hull} of {whole} points after {} shots",
            fired.len()
        ),
    )
}

/// The gun of a bike hits somebody on foot.
fn hits_character() -> Result<String, String> {
    let own = parse_record_toml(ARMED, "armed.rec.toml")?;
    let records: ContentRecords =
        vehicle_builtin::records()?.with(&[("probe.armed".to_string(), own)])?;
    let floor = BoxWorld::floor(1_000.0, 0.0, 1.0);
    let mut drive = Drive::on_foot(floor, checked(&records)?, false)?;
    let level = drive.level.clone().with_friendly_fire(FriendlyFire::Full);
    drive.level = level;
    let soles = crate::soles(&drive.character()?);
    drive.craft = {
        let catalog = Arc::clone(drive.level.vehicles());
        let def = catalog.vehicle(InternId::of(BIKE)).ok_or("no bike")?;
        let at = [soles[0], soles[1] + 2.0, soles[2] + 0.9].map(f64::from);
        let at = CraftPos::from_metres(at).ok_or("the place is out of reach")?;
        let body = RigidState::at(at, sim_core::DetQuat::IDENTITY);
        let craft = catalog.new_craft(def, body, Medium::Air, || PartInstanceId(1));
        (drive.universe.spawn_craft_in_cell(CELL, &craft)).ok_or("no number is left")?
    };
    drive.enter(0);
    drive.seated(0)?;
    let ahead = [soles[0] + 40.0, soles[1] + 2.0, soles[2]];
    let mut origin = scale(ahead, 1.0 / UNIT);
    origin[2] -= sim::motion::SOLE_Z;
    let target = (drive.universe)
        .spawn_npc_in_cell(CELL, "TROOPER", "n_trooper", origin, 60_000, 1)
        .ok_or("no number is left")?;
    let hp = |drive: &mut Drive| -> Result<i32, String> {
        (drive.snapshot()?.entities.iter())
            .find(|entity| entity.id == target)
            .and_then(|entity| entity.fighter.map(|fighter| fighter.hp))
            .ok_or("the trooper is gone".into())
    };
    let before = hp(&mut drive)?;
    drive.run(firing(), 1.0);
    let after = hp(&mut drive)?;
    check(
        after < before,
        format!("the trooper has {after} of {before} hundredths of a point"),
    )
}

/// A saved game with shots in the air goes on in the same way. A client that
/// predicts its own ship has every shot that the host has.
fn goes_on() -> Result<String, String> {
    everywhere_the_same(Fight::new()?)
}

/// The same for guns whose shots stray by chance.
fn strays_everywhere_the_same() -> Result<String, String> {
    everywhere_the_same(Fight::among_vehicles(wild()?)?)
}

/// The vehicles with the mod in [`WILD`].
fn wild() -> Result<VehicleCatalog, String> {
    let own = [(
        "probe.guns".to_string(),
        parse_record_toml(WILD, "probe.rec.toml")?,
    )];
    let records: ContentRecords = vehicle_builtin::records()?.with(&own)?;
    checked(&records)
}

/// The shots of a gun with a spread stray by at most so many degrees, and in the middle by two
/// thirds of that. A mod changes the spread, and so does a gunner with skill.
fn spread() -> Result<String, String> {
    let strays = |change: &dyn Fn(&mut CraftSystems)| -> Result<(usize, f32, f32), String> {
        let mut fight = Fight::among_vehicles(wild()?)?;
        let own = fight.drive.craft;
        crate::parts::change_of(&mut fight, own, |systems| change(systems))?;
        let mut all = Vec::new();
        for shot in fight.fire(TICKS_A_SECOND * 4)? {
            let body = fight.drive.body()?.body;
            let way = std::array::from_fn(|axis| shot.vel[axis] - body.vel[axis]);
            all.push(apart(way, body.rot.turn_f32([1.0, 0.0, 0.0])));
        }
        let most = all.iter().copied().fold(0.0, f32::max);
        Ok((
            all.len(),
            most,
            all.iter().sum::<f32>() / all.len().max(1) as f32,
        ))
    };
    let tuned = |by: i16| {
        move |systems: &mut CraftSystems| {
            systems.tune(StatEffect {
                of: InternId::of("probe.guns"),
                key: 1,
                stat: Stat::Spread,
                by,
                until_ms: 60_000,
            });
        }
    };
    let (count, most, usual) = strays(&|_| {})?;
    let (_, _, half) = strays(&tuned(-500))?;
    let (_, none, _) = strays(&tuned(-1_000))?;
    check(
        count >= 30
            && most <= 4.05
            && (2.2..=3.1).contains(&usual)
            && (half / usual - 0.5).abs() < 0.12
            && none < 0.05,
        format!(
            "{count} shots of a gun with a spread of 4 degrees strayed by up to {most:.2} degrees and by {usual:.2} on average. A mod made that {half:.2}, and another one at most {none:.3}"
        ),
    )
}

/// `fight` after a load and on a client.
fn everywhere_the_same(mut fight: Fight) -> Result<String, String> {
    fight.target(COURIER, [400.0, 3.0, 0.0], 180.0, [0.0; 3])?;
    fight.fire(TICKS_A_SECOND / 2)?;
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let load = || {
        let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
        Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
            .map(|loaded| loaded.universe)
            .map_err(|error| error.to_string())
    };
    let (mut saved, mut client) = (load()?, load()?);
    let mut input = TickInput::default();
    input.insert(PLAYER, firing());
    let mut most = 0;
    for _ in 0..TICKS_A_SECOND {
        let own = fight.drive.step(firing(), None);
        let tick = fight.drive.tick;
        let step = saved.step(tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in tick {tick}"));
        }
        client.step(tick, &input, TICK_MS, StepReason::Predict);
        let theirs = (client.cell_mut(CELL).ok_or("no cell")?.snapshot()).shots;
        let ours = fight.shots()?;
        most = most.max(ours.len());
        // The client does not know which shots hit, so it has those too.
        if !ours.iter().all(|shot| theirs.contains(shot)) {
            return Err(format!(
                "the client has {} shots and lacks one of the {} of the host in tick {tick}",
                theirs.len(),
                ours.len()
            ));
        }
    }
    check(
        most > 0,
        format!("the same for {TICKS_A_SECOND} ticks with up to {most} shots in the air"),
    )
}

/// The origin of the cell moves while shots are in the air, and the same shots
/// hit as without that.
fn origin_moves() -> Result<String, String> {
    let run = |moves: bool| -> Result<(i32, usize), String> {
        let mut fight = Fight::in_the_void()?;
        let other = fight.target(COURIER, [500.0, 0.0, 0.0], 180.0, [0.0; 3])?;
        let whole = fight.hull(other)?;
        let fired = fight.fire(TICKS_A_SECOND / 2)?.len();
        if moves {
            fight.drive.universe.rebase_frame(CELL, [40, -25, 7])?;
        }
        fight.wait(1.0);
        Ok((whole - fight.hull(other)?, fired))
    };
    let ((still, fired), (moved, _)) = (run(false)?, run(true)?);
    check(
        still == moved && still > 0,
        format!("{fired} shots took {moved} points with a move of the origin and {still} without"),
    )
}

/// What a player does with a ship: the shots of one second and how far the ship rises in two
/// seconds, in metres. `kotor` turns on KOTOR's fights and KOTOR's way to walk. The last number
/// is how often the player's own character obeyed the attack key before it was on board.
fn at_the_controls(kotor: bool) -> Result<(usize, f32, usize), String> {
    let mut level = crate::level_on(BoxWorld::new(), vehicles()?)?;
    if kotor {
        level = crate::run_over::as_in_kotor(level, ModeCaps::COMBAT_ACTION);
    }
    let mut drive = Drive::in_level(level, true)?;
    let mut on_foot = 0;
    for _ in 0..10 {
        drive.step(firing(), None);
        let cell = drive.snapshot()?;
        let body = cell.entities.iter().find(|body| body.id == drive.player);
        let fighter = (body.and_then(|body| body.fighter)).ok_or("the player is gone")?;
        on_foot += usize::from(fighter.last_command.buttons & buttons::ATTACK != 0);
    }
    let mut fight = Fight::with(drive, WHOLE)?;
    let shots = fight.fire(TICKS_A_SECOND)?.len();
    let from = fight.middle()?;
    let up = Command {
        up: i8::MAX,
        ..Command::default()
    };
    fight.drive.run(up, 2.0);
    let rose = fight.middle()?[2] - from[2];
    Ok((shots, rose, on_foot))
}

/// KOTOR's rules for fights take the attack keys and the way up and down from a character on
/// foot. The pilot of a ship keeps them.
fn in_every_mode() -> Result<String, String> {
    let [games, kotors] = [at_the_controls(false)?, at_the_controls(true)?];
    let (shots, rose, on_foot) = games;
    check(
        shots > 0 && rose > 1.0 && on_foot > 0,
        format!("in the fights of kjk: {games:?}"),
    )?;
    check(
        kotors == (shots, rose, 0),
        format!(
            "{shots} shots in 1 s and {rose:.1} m up in 2 s in the fights of kjk, and {kotors:?} in KOTOR's"
        ),
    )
}

/// The probe group `vehicle guns`.
pub fn probes() -> Checks {
    vec![
        ("a gun fires as fast with long ticks", rate()),
        ("a pilot fires and rises in KOTOR's fights", in_every_mode()),
        ("shots hit a station that comes at 3,000 m/s", head_on()),
        ("shots hit only what is in their way", crossing()),
        ("hits break guns and then the ship", wears_down()),
        ("a ship without hull points drifts", out_of_action()),
        ("a wall stops shots", behind_wall()),
        ("the gun of a bike hits somebody on foot", hits_character()),
        ("a loaded game and a client have the same shots", goes_on()),
        ("a move of the origin changes no hit", origin_moves()),
        ("the shots of a gun stray", spread()),
        (
            "shots stray in the same way on a client",
            strays_everywhere_the_same(),
        ),
    ]
}
