//! Checks of the keys in a vehicle.
//!
//! A character sits in a vehicle of a real simulation. Every tick takes the
//! command that [`steer`] makes from the keys that are held and from where the
//! player looks, as the host's own ticks do.

use sim::probe::{Checks, check};
use sim::{Command, UniverseStep, buttons};
use vehicle_probes::{Drive, TICK_MS};

use super::{
    Actions, DetQuat, Key, Look, VehicleUse, look_view_angles, seated, side_turn, steer, turn_rates,
};

/// How near to the player's view the nose has to be in the end, in degrees.
const NEAR_DEG: f32 = 1.0;
/// How far the nose may swing past the view, in degrees.
const PAST_DEG: f32 = 5.0;

/// The player at the keys of a vehicle.
struct Pilot {
    drive: Drive,
    used: VehicleUse,
    keys: Actions,
    look: Look,
}

impl Pilot {
    fn new(drive: Drive) -> Self {
        Self {
            drive,
            used: VehicleUse::default(),
            keys: Actions::default(),
            look: Look {
                pitch: 0.0,
                yaw: 0.0,
            },
        }
    }

    /// The command of this moment.
    fn command(&mut self) -> Result<Command, String> {
        let snapshot = self.drive.snapshot()?;
        let player = self.drive.player();
        self.used.seated = seated(&snapshot, self.drive.catalog(), player);
        let seated = self.used.seated.ok_or("the player sits in no vehicle")?;
        // `take_keys` turns the view with the keys for left and right.
        let side = side_turn(&seated, &self.keys) * TICK_MS as f32 / 1_000.0;
        self.look.yaw -= side.to_degrees();
        let command = Command::default();
        Ok(steer(
            Some(&self.used),
            &self.keys,
            (self.look, [0.0; 2]),
            command,
        ))
    }

    fn step(&mut self) -> Result<UniverseStep, String> {
        let command = self.command()?;
        Ok(self.drive.step(command, None))
    }

    /// Where the player looks from the vehicle, in degrees to the left of its
    /// nose and up from it, and how far the vehicle leans to its left.
    fn off(&mut self) -> Result<[f32; 3], String> {
        let rot: DetQuat = self.drive.body()?.body.rot;
        let view = look_view_angles(self.look, [0.0; 2]);
        let (forward, _, _) = sim::math::angle_vectors(view);
        let [x, y, z] = rot.inverse().turn_f32(forward);
        let left = rot.turn_f32([0.0, 1.0, 0.0]);
        let up = z.atan2(x.hypot(y));
        Ok([y.atan2(x), up, -left[2].asin()].map(f32::to_degrees))
    }

    /// Runs for `seconds` and returns the most that the vehicle was off to the
    /// other side of the view than at the start.
    fn settle(&mut self, seconds: f32) -> Result<f32, String> {
        let start = self.off()?[0];
        let mut past: f32 = 0.0;
        for _ in 0..(seconds * 1_000.0 / TICK_MS as f32) as u32 {
            self.step()?;
            past = past.max(-self.off()?[0] * start.signum());
        }
        Ok(past)
    }
}

fn follows_view() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(1.0)?;
    pilot.look.yaw += 90.0;
    let past = pilot.settle(3.0)?;
    let [left, ..] = pilot.off()?;
    check(
        left.abs() < NEAR_DEG && past < PAST_DEG,
        format!(
            "3 s after a look to the left by 90 degrees the nose is {left:.2} degrees off, and it swung {past:.2} degrees past"
        ),
    )
}

fn side_keys() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(1.0)?;
    let before = pilot.look.yaw;
    pilot.keys.set_held(Key::Left, true);
    let mut most: f32 = 0.0;
    for _ in 0..2_000 / TICK_MS {
        pilot.step()?;
        most = most.max(pilot.off()?[0].abs());
    }
    let turned = pilot.look.yaw - before;
    pilot.keys.set_held(Key::Left, false);
    pilot.settle(1.5)?;
    let [left, ..] = pilot.off()?;
    check(
        turned > 60.0 && most < 20.0 && left.abs() < NEAR_DEG,
        format!(
            "2 s of the key turned the view by {turned:.0} degrees, the nose was at most {most:.1} degrees behind, and it ended {left:.2} degrees off"
        ),
    )
}

fn ship_follows_view() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.keys.set_held(Key::Forward, true);
    // Up and away from the ground first.
    pilot.look.pitch = -30.0;
    pilot.settle(3.0)?;
    let mut worst = [0.0_f32; 3];
    // To the side, behind the ship, and steeply down and up.
    for (pitch, yaw) in [(-30.0, 90.0), (10.0, -170.0), (60.0, 0.0), (-80.0, 20.0)] {
        pilot.look.pitch = pitch;
        pilot.look.yaw += yaw;
        pilot.settle(8.0)?;
        for (worst, off) in worst.iter_mut().zip(pilot.off()?) {
            *worst = worst.max(off.abs());
        }
    }
    let [left, up, lean] = worst;
    check(
        left < NEAR_DEG && up < NEAR_DEG && lean < NEAR_DEG,
        format!(
            "8 s after each of four looks the nose is at most {left:.2} degrees to the side and {up:.2} degrees up or down of the view, and the ship leans by at most {lean:.2} degrees"
        ),
    )
}

/// The press of the use key that got the character into the seat does not get
/// it out again, and the next one does.
fn use_key() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Use, true);
    let first = pilot.command()?.buttons & buttons::USE != 0;
    pilot.used.use_was_up = true;
    let next = pilot.command()?.buttons & buttons::USE != 0;
    check(
        !first && next,
        format!("the first press leaves: {first}, the next press leaves: {next}"),
    )
}

/// The attack button and the walking keys do nothing for a passenger, and on
/// foot the command stays as it is.
fn others() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    let walks = Command {
        forward: 127,
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    let view = (pilot.look, [0.0; 2]);
    let on_foot = steer(Some(&VehicleUse::default()), &pilot.keys, view, walks);
    pilot.command()?;
    let mut rides = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let rates = turn_rates(&rides, [0.0, 90.0, 0.0], 0.0);
    rides.steers = false;
    pilot.used.seated = Some(rides);
    let passenger = steer(Some(&pilot.used), &pilot.keys, view, walks);
    check(
        on_foot == walks
            && passenger.forward == 0
            && passenger.buttons == 0
            && passenger.vehicle_axes == Default::default()
            && rates == [0.0, 1.0, 0.0],
        format!(
            "a passenger sends {} forward and the buttons {:#x}, and a pilot who looks 90 degrees to the left asks for the turn {rates:?}",
            passenger.forward, passenger.buttons
        ),
    )
}

/// The probe group `vehicle keys`.
pub fn probes() -> Checks {
    vec![
        ("the bike turns to where the player looks", follows_view()),
        ("the keys for left and right turn the bike", side_keys()),
        (
            "the ship turns to where the player looks",
            ship_follows_view(),
        ),
        ("the use key leaves on its second press", use_key()),
        ("a passenger and a character on foot do not steer", others()),
    ]
}
