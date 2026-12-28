//! One run of a ship that every computer has to repeat exactly.
//!
//! A courier docks at a station that turns. Its pilot stands up, walks through the
//! airlock into the station and back, sits down again, leaves the port and flies
//! on with guns that fire. The origin of the space cell moves twice. So the run
//! needs almost all of the arithmetic of frames that turn, of docking and of
//! flight. A short drive with each of the other handling models follows.
//!
//! The workflow `sim-determinism` compares the hashes of this run between Linux on
//! x86-64, Linux on ARM and macOS on ARM.

use std::fmt::Write as _;
use std::sync::Arc;

use collision::BoxWorld;
use sim::probe::{Checks, check};
use sim::{Command, SnapshotHash, buttons};
use sim_world::craft::vehicle_buttons;

use crate::docks::{ABOARD, GAP_M, INSIDE, Voyage, level_of, reload};
use crate::{CELL as SPACE, Drive, TICKS_A_SECOND, air, holding, rolling, turning, vehicles};

/// Ticks and the hash of the universe after each of them.
type Hashes = Vec<(u64, SnapshotHash)>;

/// What a run ends with.
#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// The hash of the universe after each second of the game, and the last one.
    pub hashes: Hashes,
    /// The same for a drive with each handling model that this ship does not use.
    pub drives: Vec<(&'static str, Hashes)>,
}

impl Report {
    /// One line for each hash. When two computers differ, the first line that is
    /// not the same says when it began.
    pub fn lines(&self) -> String {
        let mut lines = String::new();
        let drives = self.drives.iter().map(|(name, hashes)| (*name, hashes));
        for (name, hashes) in std::iter::once(("voyage", &self.hashes)).chain(drives) {
            for (tick, hash) in hashes {
                let _ = writeln!(lines, "{name} tick {tick} = {hash}");
            }
        }
        lines
    }
}

/// Makes the run. `saves` says whether the game is saved and loaded between its
/// parts.
pub fn run(saves: bool) -> Result<Report, String> {
    let catalog = Arc::new(vehicles()?);
    let void = level_of("void", BoxWorld::new(), &catalog);
    let drive = Drive::in_level(void, true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 4.0)?.with_insides()?;
    let between = |voyage: &mut Voyage| -> Result<(), String> {
        if saves {
            let head = voyage.drive.universe.to_head();
            voyage.drive.universe = reload(voyage, &head)?;
        }
        Ok(())
    };

    voyage.dock()?;
    between(&mut voyage)?;
    let stand_up = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    voyage.drive.step(stand_up, None);
    voyage.stands_in(ABOARD)?;
    voyage.walk([3.0, 0.6])?;
    voyage.walk([3.0, 4.0])?;
    voyage.stands_in(INSIDE)?;
    // The station, the ship and the insides of both are carried along.
    (voyage.drive.universe).rebase_frame(SPACE, [3, -2, 1])?;
    between(&mut voyage)?;
    voyage.walk([30.0, 0.5])?;
    voyage.walk([36.0, 0.0])?;
    voyage.walk([39.0, 0.0])?;
    voyage.stands_in(ABOARD)?;
    voyage.walk([3.0, 0.6])?;
    voyage.walk([5.2, 0.6])?;
    voyage.drive.enter(0);
    voyage.drive.seated(0)?;
    between(&mut voyage)?;

    let undock = holding(Command::default(), vehicle_buttons::DOCK);
    voyage.drive.step(undock, None);
    let aside = Command {
        right: 60,
        ..Command::default()
    };
    voyage.drive.run(aside, 2.0);
    let ahead = Command {
        forward: 127,
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    voyage.drive.run(turning(ahead, [0.4, -0.7, 0.3]), 2.0);
    (voyage.drive.universe).rebase_frame(SPACE, [-1, 4, 0])?;
    between(&mut voyage)?;
    voyage.drive.run(turning(ahead, [-0.2, 0.5, -0.9]), 2.0);
    voyage.drive.run(Command::default(), 1.0);
    let away = voyage.gap()?;
    if away < 100.0 {
        return Err(format!("the ship is only {away:.0} m away at the end"));
    }
    let end = voyage.drive.step(Command::default(), None);
    let mut hashes = voyage.drive.hashes;
    hashes.push((voyage.drive.tick, end.universe_hash()));
    Ok(Report {
        hashes,
        drives: drives()?,
    })
}

/// Ten seconds with each handling model that is not the one for space.
fn drives() -> Result<Vec<(&'static str, Hashes)>, String> {
    let ahead = Command {
        forward: 127,
        ..Command::default()
    };
    let up = Command { up: 127, ..ahead };
    let vehicles = [
        ("hover", Drive::riding()?, ahead),
        ("atmosphere", air::courier()?, up),
        ("wheeled", rolling::uphill(rolling::ROVER, 1.6)?, ahead),
        ("walker", rolling::uphill(rolling::WALKER, 4.0)?, ahead),
        ("rail", rolling::racing()?, ahead),
    ];
    let mut hashes = Vec::new();
    for (model, mut drive, start) in vehicles {
        let from = drive.body()?.body.pos.metres_f32();
        drive.run(start, 4.0);
        let aside = Command { right: 90, ..ahead };
        drive.run(turning(aside, [0.2, -0.3, 0.5]), 4.0);
        drive.run(Command::default(), 2.0);
        let to = drive.body()?.body.pos.metres_f32();
        let way = (to[0] - from[0]).hypot(to[1] - from[1]);
        if way < 5.0 {
            return Err(format!("the vehicle with {model} moved only {way:.1} m"));
        }
        hashes.push((model, drive.hashes));
    }
    Ok(hashes)
}

fn repeats() -> Result<String, String> {
    let (first, second, saved) = (run(false)?, run(false)?, run(true)?);
    for (what, other) in [("a second run", &second), ("a run with saves", &saved)] {
        let differs = (first.hashes.iter())
            .zip(&other.hashes)
            .find(|(own, theirs)| own != theirs);
        if let Some(((tick, _), _)) = differs {
            return Err(format!("{what} differs in tick {tick} or before"));
        }
        let drives = first.drives.iter().zip(&other.drives);
        if let Some(((model, _), _)) = drives.into_iter().find(|(own, theirs)| own != theirs) {
            return Err(format!("{what} differs in the drive with {model}"));
        }
    }
    let (last, _) = first.hashes.last().ok_or("no hash")?;
    check(
        first == second && first == saved,
        format!(
            "{:.0} s of the game, also when it is saved and loaded four times, and drives with {} other handling models",
            *last as f32 / TICKS_A_SECOND as f32,
            first.drives.len()
        ),
    )
}

/// The probe group `voyage`.
pub fn probes() -> Checks {
    vec![("a ship docks, is walked through and flies on", repeats())]
}
