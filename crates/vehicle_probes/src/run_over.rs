//! Checks of characters on foot that a vehicle drives into.

use std::sync::Arc;

use sim::Level;
use sim::combat::FriendlyFire;
use sim::combat::fighter::Fighter;
use sim::combat::sheet::{Sheet, factions};
use sim::hooks::{Hooks, ModHooks, ModeCaps, SimModeSpec};
use sim::module::{ObjectData, Placement, Repute};
use sim::motion::AnimTable;
use sim::probe::{Checks, check};
use sim_core::SimId;

use super::*;

/// Hit points of the person in the way. They live through every hit.
const HP: u16 = 1_000;

/// How far ahead of the bike the person stands, in metres.
const AHEAD_M: f32 = 30.0;

/// The setting `KOTOR` for how characters walk, or the whole of KOTOR's combat mode.
struct Walks([SimModeSpec; 1]);

impl ModHooks for Walks {
    fn hooks(&self) -> Hooks {
        Hooks {
            sim_modes: self.0.to_vec(),
            ..Hooks::default()
        }
    }

    fn digest(&self) -> [u8; 32] {
        [7; 32]
    }

    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.0
    }
}

/// The ground with somebody of `faction` who stands at `at`, in metres. With `walks`
/// characters walk as in KOTOR.
fn level(walks: bool, person: Option<([f32; 3], u8)>) -> Result<Level, String> {
    let mut module = empty_module()?;
    module.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    module.placements.extend(person.map(|(at, faction)| {
        let sheet = Sheet {
            max_hp: HP,
            faction,
            ..Sheet::commoner()
        };
        Placement::Own(ObjectData {
            sheet: Some(sheet),
            faction,
            ..ObjectData::unknown("probe_person", at, 180.0)
        })
    }));
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let level = Level::new(
        "ground",
        Arc::new(ground()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_stage_plugins(Vec::new())
    .with_module(module)
    .with_scripts(library)
    .with_vehicles(Arc::new(vehicles()?));
    match walks {
        true => Ok(as_in_kotor(level, ModeCaps::NONE)),
        false => Ok(level),
    }
}

/// `level` in a mode in which characters walk as in KOTOR and that replaces `caps`.
pub(crate) fn as_in_kotor(level: Level, caps: ModeCaps) -> Level {
    let mode = SimModeSpec {
        mod_index: 0,
        caps,
        ground_nav: true,
        switchable: false,
    };
    level.with_mods(Some(Arc::new(Walks([mode]))))
}

/// The player on a bike, and somebody on foot.
struct Road {
    drive: Drive,
    person: SimId,
    /// Where the bike started, in metres.
    from: [f32; 3],
}

/// The person as the cell has them now.
struct Seen {
    fighter: Fighter,
    at: [f32; 3],
}

impl Seen {
    /// How often the player's vehicle hurt the person.
    fn hits(&self, by: SimId) -> usize {
        let events = self.fighter.newest();
        events.filter(|event| event.by == Some(by)).count()
    }
}

/// What a drive past or into the person did.
#[derive(Debug)]
struct Crossing {
    /// The speed of the bike in the tick of the first hit, in metres per second.
    speed: f32,
    /// The hit points that the person lost, in hundredths.
    lost: i32,
    hits: usize,
    was_down: bool,
    /// How far the person is from where they stood, in metres, along the way of the bike and
    /// to its side.
    moved: [f32; 2],
    /// How far the bike went.
    drove: f32,
}

impl Road {
    /// `beside` is how far to the left of the bike's way the person stands, in metres.
    fn new(walks: bool, faction: u8, beside: f32) -> Result<Self, String> {
        let level = level(walks, Some(([AHEAD_M, 2.0 + beside, 0.0], faction)))?;
        let mut drive = Drive::in_level(level, false)?.parked(BIKE, [0.0, 2.0, 0.9], false)?;
        drive.enter(0);
        drive.seated(0)?;
        Self::with(drive)
    }

    fn with(mut drive: Drive) -> Result<Self, String> {
        // These people pay no attention to vehicles. The group `people and vehicles` checks what
        // the others do.
        on_foot::dodging(&mut drive.universe, 0)?;
        drive.step(Command::default(), None);
        let person = (drive.snapshot()?.entities.iter())
            .find(|entity| entity.id != drive.player && entity.fighter.is_some())
            .map(|entity| entity.id);
        Ok(Self {
            from: drive.body()?.body.pos.metres_f32(),
            person: person.ok_or("there is nobody on foot")?,
            drive,
        })
    }

    fn seen(&mut self) -> Result<Seen, String> {
        let person = self.person;
        let snapshot = self.drive.snapshot()?;
        let entity = (snapshot.entities.into_iter()).find(|entity| entity.id == person);
        let entity = entity.ok_or("the person is gone")?;
        let state = entity.player.ok_or("the person has no body")?;
        Ok(Seen {
            fighter: entity.fighter.ok_or("the person cannot be hit")?,
            at: soles(&state),
        })
    }

    /// Drives ahead with `share` of the bike's throttle for `seconds`.
    fn drive(&mut self, share: f32, seconds: f32) -> Result<Crossing, String> {
        let before = self.seen()?;
        let (mut speed, mut was_down) = (0.0, false);
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            let going = length(self.drive.body()?.body.vel);
            self.drive.step(ahead(share), None);
            let now = self.seen()?;
            was_down |= now.fighter.saber.floored();
            let went = [0, 1].map(|axis| now.at[axis] - before.at[axis]);
            if speed == 0.0 && length([went[0], went[1], 0.0]) > 0.02 {
                speed = going;
            }
        }
        let after = self.seen()?;
        Ok(Crossing {
            speed,
            lost: before.fighter.hp - after.fighter.hp,
            hits: after.hits(self.drive.player),
            was_down,
            moved: [0, 1].map(|axis| after.at[axis] - before.at[axis]),
            drove: self.drive.body()?.body.pos.metres_f32()[0] - self.from[0],
        })
    }
}

fn hurts_and_throws() -> Result<String, String> {
    let mut said = Vec::new();
    for (walks, name) in [(false, "Jedi Academy"), (true, "KOTOR")] {
        let mut road = Road::new(walks, factions::HOSTILE_1, 0.0)?;
        let crossing = road.drive(1.0, 4.0)?;
        let wanted = (crossing.speed - 5.0) * 4.0;
        let lost = crossing.lost as f32 / 100.0;
        let is_right = (lost - wanted).abs() <= 6.0
            && crossing.hits == 1
            && crossing.was_down
            && crossing.moved[0] > 2.0
            && crossing.drove > AHEAD_M + 10.0;
        let line = format!(
            "with the walk of {name} a bike at {:.1} m/s took {lost} points in {} hit and threw the person {:.1} m",
            crossing.speed, crossing.hits, crossing.moved[0]
        );
        if !is_right {
            return Err(format!("{line}: {crossing:?}"));
        }
        said.push(line);
    }
    Ok(said.join(", and "))
}

fn slow_ones_push() -> Result<String, String> {
    let mut said = Vec::new();
    for (walks, name) in [(false, "Jedi Academy"), (true, "KOTOR")] {
        let mut road = Road::new(walks, factions::HOSTILE_1, 0.0)?;
        let crossing = road.drive(0.05, 30.0)?;
        let is_right = crossing.lost == 0
            && !crossing.was_down
            && crossing.speed > 0.5
            && crossing.moved[0].abs() + crossing.moved[1].abs() > 0.5;
        let line = format!(
            "with the walk of {name} a bike at {:.1} m/s pushed the person {:.1} m",
            crossing.speed,
            length([crossing.moved[0], crossing.moved[1], 0.0])
        );
        if !is_right {
            return Err(format!("{line}: {crossing:?}"));
        }
        said.push(line);
    }
    Ok(said.join(", and "))
}

/// A person beside the way of the bike is not touched. Somebody neutral is hurt, as by the
/// guns of a vehicle. Somebody of the own party is only pushed aside with friendly fire off.
fn spares() -> Result<String, String> {
    let mut beside = Road::new(false, factions::HOSTILE_1, 2.0)?;
    let beside = beside.drive(1.0, 4.0)?;
    if beside.lost != 0 || beside.moved != [0.0; 2] {
        return Err(format!("somebody 2 m beside the way: {beside:?}"));
    }
    let mut neutral = Road::new(false, factions::NEUTRAL, 0.0)?;
    let neutral = neutral.drive(1.0, 4.0)?;
    if neutral.lost == 0 || !neutral.was_down {
        return Err(format!("somebody neutral: {neutral:?}"));
    }
    let mut said = Vec::new();
    for fire in [FriendlyFire::Off, FriendlyFire::Full] {
        let level = level(false, None)?.with_friendly_fire(fire);
        said.push(over_the_other_player(level)?);
    }
    check(
        said[0] == 0 && said[1] > 0,
        format!(
            "nobody 2 m beside the way was hurt. Somebody neutral lost {} points. The other player lost {} points without friendly fire and {} with it",
            neutral.lost / 100,
            said[0] / 100,
            said[1] / 100
        ),
    )
}

/// The points that the second player loses, in hundredths, when the first one drives into
/// them. Both are of one party.
fn over_the_other_player(level: Level) -> Result<i32, String> {
    const OTHER: Seat = Seat(1);
    let mut drive = Drive::with_seats(level, false, 2)?;
    let own = soles(&drive.character()?);
    let other = |drive: &mut Drive| -> Result<([f32; 3], i32), String> {
        let snapshot = drive.snapshot()?;
        let other = snapshot.body(OTHER).ok_or("there is no second player")?;
        let state = other.player.ok_or("the second player has no body")?;
        let at = soles(&state);
        let hp = other.fighter.ok_or("nobody can hurt the second player")?.hp;
        Ok((std::array::from_fn(|axis| at[axis] - own[axis]), hp))
    };
    // First to the left, and then far ahead.
    for (yaw, axis, far) in [(90.0, 1, 2.0), (0.0, 0, AHEAD_M)] {
        while other(&mut drive)?.0[axis] < far {
            let mut input = TickInput::default();
            let walks = Command {
                forward: 127,
                angles: sim::moves::view_angles(0.0, yaw),
                ..Command::default()
            };
            input.insert(OTHER, walks);
            drive.tick(&input);
            if drive.tick > 60 * TICKS_A_SECOND {
                return Err("the second player does not get to their place".into());
            }
        }
    }
    let ([_, beside, _], before) = other(&mut drive)?;
    let mut drive = drive.parked(BIKE, [0.0, f64::from(beside), 0.9], false)?;
    drive.enter(0);
    drive.seated(0)?;
    drive.run(ahead(1.0), 4.0);
    Ok(before - other(&mut drive)?.1)
}

/// Somebody who runs into a vehicle that stands still is not hurt.
fn parked_ones_do_nothing() -> Result<String, String> {
    let mut drive =
        Drive::in_level(level(false, None)?, false)?.parked(BIKE, [6.0, 0.0, 0.9], false)?;
    let points = |drive: &mut Drive| -> Result<i32, String> {
        let snapshot = drive.snapshot()?;
        let own = snapshot.body(PLAYER).ok_or("the player is gone")?;
        Ok(own.fighter.ok_or("no fighter")?.hp)
    };
    let before = points(&mut drive)?;
    drive.run(ahead(1.0), 3.0);
    let ran = soles(&drive.character()?)[0];
    let after = points(&mut drive)?;
    check(
        before == after && ran < 6.0,
        format!("the player ran {ran:.1} m into a bike and has all points"),
    )
}

/// A ship that comes down on somebody pushes them out from under it.
fn lands_on_somebody() -> Result<String, String> {
    let mut said = Vec::new();
    for walks in [false, true] {
        let level = level(walks, Some(([40.0, 0.0, 0.0], factions::NEUTRAL)))?;
        let mut drive = Drive::in_level(level, false)?;
        drive.craft = guns::put(
            &mut drive,
            COURIER,
            [41.0, 0.5, 1.5],
            (0.0, [0.0; 3]),
            (guns::WHOLE, None),
        )?;
        let mut road = Road::with(drive)?;
        let before = road.seen()?;
        road.drive.run(Command::default(), 8.0);
        let (after, ship) = (road.seen()?, road.drive.body()?.body.pos.metres_f32());
        let way: [f32; 3] = std::array::from_fn(|axis| after.at[axis] - ship[axis]);
        let line = format!(
            "the ship is at {:.1} m, and the person is {:.1} m along and {:.1} m beside its middle",
            ship[2],
            way[0].abs(),
            way[1].abs()
        );
        let lost = before.fighter.hp - after.fighter.hp;
        if lost != 0 || way[0].abs() < 5.0 && way[1].abs() < 1.0 {
            return Err(format!("{line}, {lost} points lost"));
        }
        said.push(line);
    }
    Ok(said.join(", and "))
}

/// A saved game goes on in the same way right after somebody was run over. A client that
/// predicts its own bike hurts nobody.
fn goes_on() -> Result<String, String> {
    let mut road = Road::new(false, factions::HOSTILE_1, 0.0)?;
    let whole = road.seen()?.fighter.hp;
    let mut ticks = 0;
    while road.seen()?.fighter.hp == whole {
        road.drive.step(ahead(1.0), None);
        ticks += 1;
        if ticks > 1_000 {
            return Err("nobody was hit".into());
        }
    }
    let head = road.drive.universe.to_head().encode();
    let own_level = road.drive.level.clone();
    let load = || {
        let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
        Universe::from_head(&head, |_| own_level.clone(), UniverseLoadPolicy::default())
            .map(|loaded| loaded.universe)
            .map_err(|error| error.to_string())
    };
    let mut saved = load()?;
    on_foot::dodging(&mut saved, 0)?;
    let mut input = TickInput::default();
    input.insert(PLAYER, ahead(1.0));
    for _ in 0..3 * TICKS_A_SECOND {
        let own = road.drive.step(ahead(1.0), None);
        let tick = road.drive.tick;
        let step = saved.step(tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in tick {tick}"));
        }
    }
    Ok(format!(
        "the same for 3 s after a hit in tick {ticks} of the drive"
    ))
}

/// The probe group `run over`.
pub fn probes() -> Checks {
    vec![
        ("a fast vehicle hurts and throws", hurts_and_throws()),
        ("a slow vehicle only pushes", slow_ones_push()),
        ("who is not hurt", spares()),
        ("a parked vehicle does nothing", parked_ones_do_nothing()),
        ("a ship lands on somebody", lands_on_somebody()),
        ("a saved game goes on", goes_on()),
    ]
}
