//! Checks of the AI pilots: whom they attack, whether they hit, and that they do
//! not fly into anything.

use sim::probe::{Checks, check};
use sim::{Command, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy};
use sim_core::math::sub;
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::CraftPilot;

use crate::guns::{Fight, STATION, WHOLE, put};
use crate::{COURIER, PLAYER, TICK_MS, TICKS_A_SECOND, length};

/// The pilot that comes with kjk.
const REGULAR: &str = "kjk.vehicles:pilot/regular";

/// A courier with an AI pilot.
fn raider(fight: &mut Fight, at: [f32; 3], yaw: f32, faction: u8) -> Result<SimId, String> {
    let middle = fight.middle()?;
    let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
    let pilot = CraftPilot::new(InternId::of(REGULAR), faction);
    let start = (yaw, [0.0; 3]);
    put(&mut fight.drive, COURIER, at, start, (WHOLE, Some(pilot)))
}

/// How far two crafts are from each other, in metres from middle to middle.
fn apart(fight: &mut Fight, a: SimId, b: SimId) -> Result<f32, String> {
    let mut middle = |craft: SimId| -> Result<[f32; 3], String> {
        let body = (fight.drive.universe.craft(craft)).and_then(|craft| craft.body);
        Ok(body.ok_or("a ship is gone")?.body.pos.metres_f32())
    };
    Ok(length(sub(middle(a)?, middle(b)?)))
}

/// What happened in a fight.
struct Fought {
    seconds: f32,
    fired: usize,
    hits: i32,
    closest: f32,
}

/// Runs until `prey` is out of action or `most_s` are over. `command` is what the
/// player does.
fn hunted(
    fight: &mut Fight,
    hunter: SimId,
    prey: SimId,
    most_s: f32,
    command: Command,
) -> Result<Fought, String> {
    let whole = fight.hull(prey)?;
    let mut fought = Fought {
        seconds: 0.0,
        fired: 0,
        hits: 0,
        closest: f32::MAX,
    };
    while fight.hull(prey)? > 0 && fought.seconds < most_s {
        fight.drive.step(command, None);
        fought.seconds += TICK_MS as f32 / 1_000.0;
        fought.closest = fought.closest.min(apart(fight, hunter, prey)?);
        let now = fight.drive.snapshot()?;
        fought.fired += (now.shots.iter())
            .filter(|shot| shot.shooter == hunter && shot.start_ms == now.time_ms)
            .count();
    }
    fought.hits = (whole - fight.hull(prey)?) / 25;
    Ok(fought)
}

/// An enemy finds the player's ship, which stands still, and puts it out of
/// action. It never touches it.
fn attacks_still() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let hunter = raider(
        &mut fight,
        [2_500.0, 300.0, -200.0],
        40.0,
        factions::HOSTILE_1,
    )?;
    let prey = fight.drive.craft;
    let fought = hunted(&mut fight, hunter, prey, 90.0, Command::default())?;
    let hull = fight.hull(prey)?;
    check(
        hull == 0 && fought.closest > 20.0,
        format!(
            "the player's ship has {hull} points after {:.0} s. {} of {} shots hit, and the enemy came as close as {:.0} m",
            fought.seconds, fought.hits, fought.fired, fought.closest
        ),
    )
}

/// The player flies in a wide circle at full speed. That is harder to hit, but
/// not impossible.
fn attacks_moving() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let hunter = raider(
        &mut fight,
        [2_000.0, 0.0, 300.0],
        180.0,
        factions::HOSTILE_1,
    )?;
    let prey = fight.drive.craft;
    let circle = crate::turning(crate::ahead(1.0), [0.1, 0.3, 0.0]);
    let fought = hunted(&mut fight, hunter, prey, 120.0, circle)?;
    check(
        fought.hits > 0 && fought.closest > 20.0,
        format!(
            "{} of {} shots hit in {:.0} s, and the enemy came as close as {:.0} m",
            fought.hits, fought.fired, fought.seconds, fought.closest
        ),
    )
}

/// Two AI pilots of different sides fight. A third one of the enemy's side is not
/// attacked by its friend.
fn picks_sides() -> Result<String, String> {
    let mut fight = Fight::new()?;
    // The player is far away and out of sight.
    let far = 30_000.0;
    let friend = raider(&mut fight, [far, 0.0, 0.0], 0.0, factions::HOSTILE_1)?;
    let other = raider(
        &mut fight,
        [far + 900.0, 0.0, 0.0],
        90.0,
        factions::HOSTILE_1,
    )?;
    let whole = fight.hull(friend)?;
    fight.wait(20.0);
    let shots = fight.shots()?.len();
    let (a, b) = (fight.hull(friend)?, fight.hull(other)?);
    let moved = apart(&mut fight, friend, other)?;
    check(
        [a, b] == [whole; 2] && shots == 0 && (moved - 900.0).abs() < 1.0,
        format!(
            "two ships of one side have {a} and {b} points and are {moved:.0} m apart after 20 s"
        ),
    )
}

/// A station is between the pilot and its target. The pilot sees the target just
/// over the station, and flies around the station.
fn flies_around() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let station = fight.target(STATION, [900.0, 5.0, 3.0], 90.0, [0.0; 3])?;
    let hunter = raider(&mut fight, [2_400.0, 0.0, 60.0], 180.0, factions::HOSTILE_1)?;
    let mut closest = f32::MAX;
    let mut nearest = f32::MAX;
    let own = fight.drive.craft;
    for _ in 0..30 * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        closest = closest.min(apart(&mut fight, hunter, station)?);
        nearest = nearest.min(apart(&mut fight, hunter, own)?);
    }
    check(
        closest > 48.0 && nearest < 700.0,
        format!(
            "the ship came as close as {closest:.0} m to the middle of the station and {nearest:.0} m to the player"
        ),
    )
}

/// The regular pilot with an evasive pattern.
const EVASIVE: &str = "kjk.vehicles:pilot/evasive";

/// What a ship did while an enemy flew behind it.
struct Chased {
    /// How often the ship began to turn to the other side while it evaded.
    swings: usize,
    /// How long it evaded.
    evaded_s: f32,
    /// How many points it lost.
    lost: i32,
}

/// The ship of `pilot` flies on with an enemy 500 m behind it for eight seconds.
fn chased(pilot: &str) -> Result<Chased, String> {
    /// `mode::EVADE` of the model `fighter`.
    const EVADES: u8 = 5;
    let mut fight = Fight::new()?;
    // The player is far away and out of sight.
    let middle = fight.middle()?;
    let far = 30_000.0;
    let ahead = [90.0, 0.0, 0.0];
    let start = [middle[0] + far + 500.0, middle[1], middle[2]];
    let own = CraftPilot {
        party: true,
        ..CraftPilot::new(InternId::of(pilot), factions::PLAYER)
    };
    let prey = put(
        &mut fight.drive,
        COURIER,
        start,
        (0.0, ahead),
        (WHOLE, Some(own)),
    )?;
    raider(&mut fight, [far, 0.0, 0.0], 0.0, factions::HOSTILE_1)?;
    let whole = fight.hull(prey)?;
    let (mut before, mut turned): (Option<[f32; 3]>, f32) = (None, 0.0);
    let mut seen = Chased {
        swings: 0,
        evaded_s: 0.0,
        lost: 0,
    };
    for _ in 0..16 {
        fight.wait(0.5);
        let craft = fight.drive.universe.craft(prey).ok_or("the ship is gone")?;
        let (body, pilot) = craft.body.zip(craft.pilot).ok_or("the ship has no pilot")?;
        if pilot.mode != EVADES {
            before = None;
            continue;
        }
        seen.evaded_s += 0.5;
        let nose = body.body.rot.turn_f32([1.0, 0.0, 0.0]);
        if let Some(before) = before {
            // Positive to the left.
            let turn = before[0] * nose[1] - before[1] * nose[0];
            if turn * turned < 0.0 {
                seen.swings += 1;
            }
            turned = turn;
        }
        before = Some(nose);
    }
    seen.lost = whole - fight.hull(prey)?;
    Ok(seen)
}

/// A pilot with a pattern swings to both sides while an enemy is behind it. The regular pilot
/// does not do that.
fn evades() -> Result<String, String> {
    let (regular, evasive) = (chased(REGULAR)?, chased(EVASIVE)?);
    check(
        regular.evaded_s == 0.0 && evasive.evaded_s >= 3.0 && evasive.swings >= 1,
        format!(
            "the pilot with a pattern evaded for {:.1} s, turned to the other side {} times and lost {} points. The regular pilot evaded for {:.1} s and lost {} points",
            evasive.evaded_s, evasive.swings, evasive.lost, regular.evaded_s, regular.lost
        ),
    )
}

/// A saved fight goes on in the same way.
fn goes_on() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let hunter = raider(
        &mut fight,
        [1_500.0, 100.0, 0.0],
        180.0,
        factions::HOSTILE_1,
    )?;
    fight.wait(6.0);
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let mut saved = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
        .map_err(|error| error.to_string())?
        .universe;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    let mut fired = 0;
    for _ in 0..8 * TICKS_A_SECOND {
        let own = fight.drive.step(Command::default(), None);
        let tick = fight.drive.tick;
        let step = saved.step(tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in tick {tick}"));
        }
        fired = fired.max(fight.shots()?.len());
    }
    let target = (fight.drive.universe.craft(hunter))
        .and_then(|craft| craft.pilot?.target)
        .ok_or("the enemy has no target")?;
    check(
        fired > 0 && target == fight.drive.craft,
        format!("the same for 1,000 ticks with up to {fired} shots in the air"),
    )
}

/// The probe group `vehicle pilots`.
pub fn probes() -> Checks {
    vec![
        (
            "an enemy pilot beats a ship that stands still",
            attacks_still(),
        ),
        ("an enemy pilot hits a ship in a turn", attacks_moving()),
        ("a pilot leaves its own side alone", picks_sides()),
        ("a pilot flies around a station", flies_around()),
        ("a pilot evades an enemy behind it", evades()),
        ("a loaded fight goes on the same way", goes_on()),
    ]
}
