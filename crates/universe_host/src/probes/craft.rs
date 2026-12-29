//! A craft that a player flies. The sim has none yet, so this is the synthetic
//! one of experiment E3: a rigid body with 12 thrusters. The host and the
//! player's client step it with the commands that each of them has.

use std::collections::BTreeMap;

use sim::Command;

use super::corrections::Worst;
use super::player::Frame;
use super::rig::FRAME_US;

/// How hard a thruster pushes, in metres per second squared.
const THRUST: f32 = 9.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rigid {
    pub at: [f32; 3],
    turn: [f32; 4],
    velocity: [f32; 3],
    spin: [f32; 3],
}

impl Rigid {
    pub const REST: Rigid = Rigid {
        at: [0.0; 3],
        turn: [1.0, 0.0, 0.0, 0.0],
        velocity: [0.0; 3],
        spin: [0.0; 3],
    };

    /// One tick, in which `fires` says how hard each thruster pushes (0 to 1).
    pub fn step(&mut self, fires: impl Fn(u64) -> f32) {
        let dt = FRAME_US as f32 / 1e6;
        let (mut push, mut twist) = ([0.0f32; 3], [0.0f32; 3]);
        for n in 0..12u64 {
            let side = |k: u64| if n >> k & 1 == 0 { 1.0 } else { -1.0 };
            let place = [side(0) * 4.0, side(1) * 2.0, side(2)];
            let fires = fires(n) * THRUST;
            let way = [
                side(3) * fires,
                side(1) * fires * 0.3,
                side(2) * fires * 0.3,
            ];
            for i in 0..3 {
                push[i] += way[i];
                let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                twist[i] += place[j] * way[k] - place[k] * way[j];
            }
        }
        for i in 0..3 {
            self.velocity[i] += push[i] * dt;
            self.spin[i] = (self.spin[i] + twist[i] * 0.02 * dt) * 0.999;
            self.at[i] += self.velocity[i] * dt;
        }
        let [w, x, y, z] = self.turn;
        let [a, b, c] = self.spin.map(|spin| spin * dt * 0.5);
        self.turn = normal([
            w - x * a - y * b - z * c,
            x + w * a + y * c - z * b,
            y + w * b - x * c + z * a,
            z + w * c + x * b - y * a,
        ]);
    }

    /// One tick of the player who flies it. Each thruster follows one axis of
    /// the player's view.
    fn fly(&mut self, command: Command) {
        self.step(|n| {
            let axis = f32::from(command.angles[(n % 3) as usize]) / 32_768.0;
            (if n % 2 == 0 { axis } else { -axis }).max(0.0)
        });
    }
}

fn normal(turn: [f32; 4]) -> [f32; 4] {
    let length = turn.iter().map(|part| part * part).sum::<f32>().sqrt();
    turn.map(|part| part / length.max(1e-6))
}

/// The command of a player who flies about: it turns the view all the time, and
/// the character stays where it is.
pub fn stick(tick: u64) -> Command {
    let turns = [0.031, 0.017, 0.023].map(|speed| (tick as f32 * speed).sin());
    Command {
        angles: turns.map(|turn| (turn * 32_000.0) as i16),
        ..Command::default()
    }
}

/// Steps the craft of a player as the host and as the player's client. `used`
/// has the player's command of each tick as the host took it. The craft is at
/// rest until the tick that the first frame reached.
///
/// At each snapshot the client compares its craft with the host's. When they
/// differ, it goes back to the host's and steps its own commands again. Returns
/// how often that happened, and how far the craft moved then.
pub(super) fn corrections(frames: &[Frame], used: &BTreeMap<u64, Command>) -> Worst {
    let Some(first) = frames.first().map(|frame| frame.ahead) else {
        return Worst::default();
    };
    let last = frames.last().map_or(first, |frame| frame.host);
    let mut host = BTreeMap::new();
    let mut craft = Rigid::REST;
    for tick in first + 1..=last {
        craft.fly(used.get(&tick).copied().unwrap_or(Command::default()));
        host.insert(tick, craft);
    }
    // The craft and the command of each tick that the client stepped.
    let mut own: BTreeMap<u64, (Rigid, Command)> = BTreeMap::new();
    let (mut newest, mut worst) = (first, Worst::default());
    let mut craft = Rigid::REST;
    for frame in frames {
        for tick in newest + 1..=frame.ahead {
            craft.fly(frame.command);
            own.insert(tick, (craft, frame.command));
        }
        newest = newest.max(frame.ahead);
        let Some((right, seen)) = host.get(&frame.host).zip(own.get(&frame.host)) else {
            continue;
        };
        if seen.0 != *right {
            let before = craft;
            craft = *right;
            for (_, (own, command)) in own.range_mut(frame.host + 1..) {
                craft.fly(*command);
                *own = craft;
            }
            let squares = (0..3).map(|axis| (craft.at[axis] - before.at[axis]).powi(2));
            worst.add(squares.sum::<f32>().sqrt());
        }
        own.retain(|tick, _| *tick > frame.host);
    }
    worst
}
