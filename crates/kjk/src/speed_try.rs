//! How fast the player's character runs. `kjk mod try` measures it for a mod
//! that changes a rule of movement or the table of the walking and running
//! speeds. The character runs in the test area, without the game's graphics.

use std::sync::Arc;

use kjk_game::arena;
use kjk_game::lifecycle::Installer;
use kjk_game::profile::LoadedProfile;
use sim::{Command, Seat, SimWorld, TickInput};
use vfs::{Discovery, Game};

/// The steps of the world in which the character gets up to speed, and those
/// in which the run is measured.
const START: u64 = 60;
const MEASURED: u64 = 60;

/// How long a fight goes on, in milliseconds. It is longer than the run.
const FIGHT_MS: u64 = 60_000;

/// How fast the player's character runs, in metres per second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speeds {
    pub out_of_combat: f32,
    pub in_combat: f32,
}

/// How fast the player's character runs in `game` with the mods of `profile`.
pub fn speeds(
    discovery: &Discovery,
    game: Game,
    profile: Option<&LoadedProfile>,
) -> Result<Speeds, String> {
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let installer = Installer::open_with_profile(discovery, game, anims.clone(), true, profile)?;
    let module = match game {
        Game::Kotor2 => "001ebo",
        _ => arena::BASE_MODULE,
    };
    let level = arena::level(&installer.prepare_one(module, None)?.plan.level, anims)?;
    Ok(Speeds {
        out_of_combat: run(&level, false)?,
        in_combat: run(&level, true)?,
    })
}

/// How fast the player's character runs in `level`, in a fight when it is
/// `in_combat`.
fn run(level: &sim::Level, in_combat: bool) -> Result<f32, String> {
    let config = sim::WorldConfig {
        spawn: arena::SPAWN,
        yaw: arena::YAW,
        ..sim::WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level.clone()).map_err(|error| error.to_string())?;
    let mut tick = 0;
    let mut go = |world: &mut SimWorld, steps: u64, forward: i8| {
        let command = Command {
            forward,
            ..Command::default()
        };
        for _ in 0..steps {
            tick += 1;
            let mut input = TickInput::default();
            input.insert(Seat(0), command);
            let ms = sim::TickRate::default().msec(tick);
            sim::step(world, tick, &input, ms, sim::StepReason::Authority);
        }
        let now = world.snapshot();
        let player = now.own(Seat(0)).ok_or("the test area has no player")?;
        let fighter = player.fighter.ok_or("the player has no body")?;
        Ok::<_, String>((player.position, fighter.in_combat(now.time_ms)))
    };
    go(&mut world, 1, 0)?;
    if in_combat {
        let mut now = world.snapshot();
        let until = now.time_ms + FIGHT_MS;
        for fighter in now
            .entities
            .iter_mut()
            .filter_map(|one| one.fighter.as_mut())
        {
            fighter.combat_until = until;
        }
        world = SimWorld::from_snapshot(&now, level.clone()).map_err(|error| error.to_string())?;
    }
    let (from, _) = go(&mut world, START, 127)?;
    let (to, fights) = go(&mut world, MEASURED, 127)?;
    if fights != in_combat {
        return Err("the character of the test area did not stay in or out of combat".into());
    }
    Ok(sim::math::flat_distance(from, to) * sim::TICK_HZ as f32 / MEASURED as f32)
}
