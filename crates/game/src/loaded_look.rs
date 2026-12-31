//! Where the player looks when a world comes into play that somebody saved, in a
//! game whose world runs on a host (`net_join`).
//!
//! The sim keeps the angles of a player's last command with the character, and
//! the view after a load begins with them (`Look::resumed`). A vehicle steers to
//! where its pilot looks. With the view from before the load a ship would leave
//! its course, and so it would with a look that begins at 0.
//!
//! The first command for the loaded world must have these angles already. The
//! views can still show the world before then, because the scene of the loaded
//! one is not ready. Until they show it, the player turns neither the view nor
//! a vehicle.

use sim::moves::view_angles;
use sim::{Command, Seat, Snapshot, VehicleAxes};

use crate::sim_host::Look;

/// How far the look of the loaded world is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// No loaded world comes into play.
    Done,
    /// The host puts the world of a save in place of the one before.
    Awaited,
    /// The look comes from the next snapshot of the host that has the player's
    /// character.
    Unknown,
    /// The look is that of the host's world. The views do not show this world yet.
    Unseen,
}

/// The look of a world that comes into play.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LoadedLook {
    stage: Stage,
    /// The epoch of the session in the last frame. Each world that the host puts
    /// in place of another begins a new one.
    epoch: Option<u16>,
}

impl LoadedLook {
    /// For a player who has just joined the host.
    pub(crate) fn joined() -> LoadedLook {
        LoadedLook {
            stage: Stage::Unknown,
            epoch: None,
        }
    }

    /// The host of the player's own game has read a save. Its world comes with the
    /// next epoch.
    pub(crate) fn awaits_save(&mut self) {
        self.stage = Stage::Awaited;
    }

    /// A frame begins in `epoch`. A guest is not told whether the host went to
    /// another area or loaded a save. It takes the look of every new world, which
    /// on the way to another area is the one it had.
    pub(crate) fn begin_frame(&mut self, epoch: Option<u16>, is_guest: bool) {
        let is_new = epoch != self.epoch;
        self.epoch = epoch;
        if is_new && (is_guest || self.stage == Stage::Awaited) {
            self.stage = Stage::Unknown;
        }
    }

    /// Whether the mouse and the stick turn the view.
    pub(crate) fn turns(self) -> bool {
        self.stage != Stage::Unseen
    }

    /// Whether the views show the world that came into play last.
    pub(crate) fn is_shown(self) -> bool {
        self.stage == Stage::Done
    }

    /// The player's command of this frame, made with `look`. `newest` is the
    /// newest snapshot of the host, and `seat` that of the player.
    pub(crate) fn command(
        &mut self,
        look: &mut Look,
        (newest, seat): (Option<&Snapshot>, Seat),
        command: Command,
    ) -> Command {
        let has_view = |world: &&Snapshot| {
            let body = world.body(seat);
            body.is_some_and(|body| body.player.is_some())
        };
        if self.stage == Stage::Unknown
            && let Some(world) = newest.filter(has_view)
        {
            *look = Look::resumed(world, seat, look.yaw);
            self.stage = Stage::Unseen;
        }
        match self.stage {
            Stage::Unseen => Command {
                angles: view_angles(look.pitch, look.yaw),
                vehicle_axes: VehicleAxes::default(),
                ..command
            },
            Stage::Done | Stage::Awaited | Stage::Unknown => command,
        }
    }

    /// The views show the world of the host.
    pub(crate) fn shown(&mut self) {
        if self.stage == Stage::Unseen {
            self.stage = Stage::Done;
        }
    }
}

/// The checks of the group `look`. Each goes through the frames of `net_join` around a load.
#[cfg(feature = "probes")]
pub(crate) fn probes() -> sim::probe::Checks {
    vec![
        ("a save loaded at the start brings its look", at_the_start()),
        ("a save loaded in flight brings its look", in_flight()),
        ("a guest takes the look of every new world", of_a_guest()),
    ]
}

/// The look of the saved world of the checks.
#[cfg(feature = "probes")]
const SAVED: Look = Look {
    pitch: -10.0,
    yaw: 170.0,
};

/// A world whose one player looks where `look` says.
#[cfg(feature = "probes")]
fn world(look: Look) -> Result<Snapshot, String> {
    let level = sim::Level::arena();
    let world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level);
    let mut snapshot = world.map_err(|why| why.to_string())?.snapshot();
    let own = (snapshot.entities.iter_mut())
        .find(|entity| entity.kind == sim::Kind::Avatar(Seat(0)))
        .and_then(|entity| entity.player.as_mut());
    own.ok_or("no player")?.command_angles = view_angles(look.pitch, look.yaw);
    Ok(snapshot)
}

/// What a pilot with `look` sends, whose ship turns to it.
#[cfg(feature = "probes")]
fn turning(look: Look) -> Command {
    Command {
        angles: view_angles(look.pitch, look.yaw),
        vehicle_axes: VehicleAxes::new([0.5, -1.0, 0.0]),
        ..Command::default()
    }
}

/// What the look asks for in one frame, and whether it turns a vehicle.
#[cfg(feature = "probes")]
fn frame(
    loaded: &mut LoadedLook,
    look: &mut Look,
    (epoch, is_guest): (u16, bool),
    newest: Option<&Snapshot>,
) -> ([i16; 3], bool) {
    loaded.begin_frame(Some(epoch), is_guest);
    let command = loaded.command(look, (newest, Seat(0)), turning(*look));
    (
        command.angles,
        command.vehicle_axes != VehicleAxes::default(),
    )
}

/// The look begins at 0. The first command after the host's first snapshot has the look of the
/// save and turns nothing until the views show the world.
#[cfg(feature = "probes")]
fn at_the_start() -> Result<String, String> {
    let saved = world(SAVED)?;
    let wanted = view_angles(SAVED.pitch, SAVED.yaw);
    let mut look = Look {
        pitch: 0.0,
        yaw: 0.0,
    };
    let mut loaded = LoadedLook::joined();
    frame(&mut loaded, &mut look, (0, false), None);
    let first = frame(&mut loaded, &mut look, (0, false), Some(&saved));
    let held = !loaded.turns() && !loaded.is_shown();
    loaded.shown();
    let shown = frame(&mut loaded, &mut look, (0, false), Some(&saved));
    sim::probe::check(
        first == (wanted, false)
            && held
            && shown == (wanted, true)
            && loaded.turns()
            && loaded.is_shown(),
        format!(
            "the first command has the angles and turns the ship {first:?}, and with the picture {shown:?}. The save has {wanted:?}"
        ),
    )
}

/// The pilot looked elsewhere before the load. While the host still has the world from before, that
/// look stays. A way to another area changes nothing.
#[cfg(feature = "probes")]
fn in_flight() -> Result<String, String> {
    let before = Look {
        pitch: 5.0,
        yaw: 90.0,
    };
    let (old, saved) = (world(before)?, world(SAVED)?);
    let [was, wanted] = [before, SAVED].map(|look| view_angles(look.pitch, look.yaw));
    let playing = LoadedLook {
        stage: Stage::Done,
        epoch: Some(3),
    };
    let (mut loaded, mut look) = (playing, before);
    loaded.awaits_save();
    let waits = frame(&mut loaded, &mut look, (3, false), Some(&old));
    let nothing = frame(&mut loaded, &mut look, (4, false), None);
    let first = frame(&mut loaded, &mut look, (4, false), Some(&saved));
    let (mut walks, mut same) = (playing, before);
    let walked = frame(&mut walks, &mut same, (4, false), Some(&saved));
    sim::probe::check(
        waits == (was, true)
            && nothing.0 == was
            && first == (wanted, false)
            && walked == (was, true),
        format!(
            "the commands are {waits:?} before the load and {first:?} after it, with {wanted:?} in the save. After a way to another area they are {walked:?}"
        ),
    )
}

/// Nobody tells a guest that the host loaded a save.
#[cfg(feature = "probes")]
fn of_a_guest() -> Result<String, String> {
    let saved = world(SAVED)?;
    let wanted = view_angles(SAVED.pitch, SAVED.yaw);
    let mut look = Look {
        pitch: 5.0,
        yaw: 90.0,
    };
    let mut loaded = LoadedLook {
        stage: Stage::Done,
        epoch: Some(3),
    };
    let before = frame(&mut loaded, &mut look, (3, true), Some(&saved));
    let after = frame(&mut loaded, &mut look, (4, true), Some(&saved));
    sim::probe::check(
        before.0 != wanted && after == (wanted, false),
        format!("the commands are {before:?} and then {after:?}, with {wanted:?} in the save"),
    )
}
