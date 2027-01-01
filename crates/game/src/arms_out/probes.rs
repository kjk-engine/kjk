//! Checks of the turned arms on a body made here. A clip swings its arms, and
//! the right hand goes to a blade and back. The arms then go limp, and at the
//! end the body holds weapons.

use asset_odyssey::model::NodeIr;
use bevy::ecs::system::RunSystemOnce;
use sim::probe::{Checks, check};

use super::*;

const DEGREES: f32 = 4.0;
/// The frame rates that have to look the same, and the one that they are held
/// against. Each of their frames is also a frame of the fast one.
const RATES: [u32; 3] = [30, 60, 144];
const FAST: u32 = 720;
/// How long the played scene is, in seconds.
const LONG_S: u32 = 3;
/// How far a turn may be from the one at the fast rate, in degrees, when the
/// body changes what it does exactly on a frame of the slow rates.
const ALIKE_DEG: f32 = 0.35;
/// A change between two frames can only show in the next one, so a slow rate
/// may be one of its frames late. This is what a turn may be off beside that,
/// in degrees.
const BESIDE_DEG: f32 = 0.05;
/// How much later the whole scene starts, so that its changes fall between the
/// frames, in seconds.
const BETWEEN_S: f32 = 0.0113;

pub(crate) fn probes() -> Checks {
    vec![
        ("arms_turn_alike_at_every_frame_rate", rates()),
        ("arms_never_turn_twice", never_twice()),
        ("arms_change_outfits_without_a_jump", changes_outfit()),
    ]
}

/// The bones of a person from the chest down to the hands. Every bone lies as
/// the world does.
fn nodes() -> Vec<NodeIr> {
    let mut nodes = vec![("torsoupr_g".to_owned(), None, Vec3::ZERO)];
    for (side, x) in [("l", -1.0), ("r", 1.0)] {
        let mut above = 0;
        for (bone, place) in [
            ("collar_g", Vec3::new(0.03 * x, 0.05, 0.27)),
            ("bicep_g", Vec3::new(0.13 * x, -0.08, 0.0)),
            ("forearm_g", Vec3::new(0.02 * x, 0.0, -0.25)),
            ("hand_g", Vec3::new(0.05 * x, 0.03, -0.25)),
        ] {
            nodes.push((format!("{side}{bone}"), Some(above), place));
            above = nodes.len() - 1;
        }
    }
    (nodes.into_iter())
        .map(|(name, parent, place)| NodeIr {
            name,
            parent,
            translation: place.to_array(),
            rotation: Quat::IDENTITY.to_array(),
            world: Mat4::IDENTITY.transpose().to_cols_array_2d(),
            animated: true,
        })
        .collect()
}

/// One body in a world of its own.
struct Stage {
    world: World,
    root: Entity,
    nodes: Vec<NodeIr>,
    bones: Vec<Entity>,
}

impl Stage {
    fn new() -> Self {
        let mut world = World::new();
        world.init_resource::<DumpFacts>();
        world.insert_resource(DumpDue(false));
        let nodes = nodes();
        let bones = (nodes.iter())
            .map(|node| {
                let place = Transform::from_translation(Vec3::from(node.translation));
                world.spawn(place).id()
            })
            .collect();
        let root = world.spawn_empty().id();
        let mut stage = Self {
            world,
            root,
            nodes,
            bones,
        };
        stage.wear(DEGREES);
        stage
    }

    fn wear(&mut self, degrees: f32) {
        if let Some(arms) = ArmsSpread::new(&self.nodes, &self.bones, degrees) {
            let mut commands = self.world.commands();
            arms.put_on(&mut commands.entity(self.root));
            self.world.flush();
        }
    }

    fn turn(&self, bone: usize) -> Quat {
        (self.world.get::<Transform>(self.bones[bone])).map_or(Quat::NAN, |place| place.rotation)
    }

    /// One frame. `pose` gives the clip's rotation of each bone, or None when
    /// nothing poses the body. Returns how many bones the renderer is told of.
    fn frame(&mut self, pose: Option<(&dyn Fn(usize) -> Quat, Busy)>) -> Result<usize, String> {
        let failed = |why: bevy::ecs::system::RunSystemError| why.to_string();
        self.world.clear_trackers();
        self.world.run_system_once(gather).map_err(failed)?;
        if let Some((clip, busy)) = pose {
            for (number, bone) in self.bones.iter().enumerate() {
                if let Some(mut place) = self.world.get_mut::<Transform>(*bone) {
                    place.rotation = clip(number);
                }
            }
            if let Some(mut arms) = self.world.get_mut::<ArmsSpread>(self.root) {
                arms.busy = Some(busy);
            }
        }
        self.world.run_system_once(spread).map_err(failed)?;
        Ok((self.bones.iter())
            .filter_map(|bone| self.world.get_entity(*bone).ok()?.get_ref::<Transform>())
            .filter(|place| place.is_changed())
            .count())
    }
}

/// The numbers of the upper arms and of the hands in `nodes`.
const UPPER: [usize; 2] = [2, 6];
const HANDS: [usize; 2] = [4, 8];

/// The clip's rotation of a bone after `seconds`.
fn clip(bone: usize, seconds: f32) -> Quat {
    let swing = 0.3 * (seconds * std::f32::consts::TAU).sin();
    match bone {
        2 => Quat::from_rotation_x(swing),
        6 => Quat::from_rotation_x(-swing),
        _ => Quat::IDENTITY,
    }
}

/// What the body does after `seconds`.
fn busy(seconds: f32) -> Busy {
    let ramp = |from: f32| soft(((seconds - from) / 0.08).clamp(0.0, 1.0));
    Busy {
        ms: 0.0,
        led: [0.0, ramp(0.5) - ramp(0.9)],
        lets_go: (1.4..1.8).contains(&seconds),
        armed: seconds >= 2.3,
    }
}

/// How far a bone is turned against its clip, in degrees.
fn off(a: Quat, b: Quat) -> f32 {
    (a * b.inverse()).to_scaled_axis().length().to_degrees()
}

/// The turns of both upper arms and of both hands in each frame of the scene,
/// which starts `late` seconds after the first frame.
fn play(rate: u32, late: f32) -> Result<Vec<[f32; 4]>, String> {
    let mut stage = Stage::new();
    (0..=rate * LONG_S)
        .map(|frame| {
            let seconds = frame as f32 / rate as f32;
            let now = Busy {
                ms: f64::from(seconds) * 1000.0,
                ..busy(seconds - late)
            };
            stage.frame(Some((&|bone| clip(bone, seconds), now)))?;
            let [a, b] = UPPER.map(|bone| off(stage.turn(bone), clip(bone, seconds)));
            let [c, d] = HANDS.map(|bone| off(stage.turn(bone), clip(bone, seconds)));
            Ok([a, b, c, d])
        })
        .collect()
}

fn rates() -> Result<String, String> {
    let (fast, fast_between) = (play(FAST, 0.0)?, play(FAST, BETWEEN_S)?);
    let at = |seconds: f32| fast[(seconds * FAST as f32).round() as usize];
    // The hand on the blade, both arms limp, and a hand that holds a weapon.
    let (blade, limp, armed) = (at(0.75), at(1.7), at(2.9));
    let whole = |turn: f32| (turn - DEGREES).abs() < 0.01;
    let mut wrong = Vec::new();
    if !(whole(at(0.4)[0]) && whole(at(0.4)[1])) {
        wrong.push(format!("the arms are turned by {:?} degrees", at(0.4)));
    }
    if !(whole(blade[0]) && blade[1] < 1e-3) {
        wrong.push(format!("with a hand on a blade by {blade:?}"));
    }
    if limp[0].max(limp[1]) > 1e-3 {
        wrong.push(format!("with limp arms by {limp:?}"));
    }
    if !(whole(armed[2]) && whole(armed[3]) && at(0.4)[2] < 0.01) {
        wrong.push(format!("with weapons by {armed:?}"));
    }
    let quick = (fast.windows(2))
        .flat_map(|two| (0..2).map(|arm| (two[1][arm] - two[0][arm]).abs() * FAST as f32))
        .fold(0.0, f32::max);
    let mut told = vec![format!("at most {quick:.0} degrees per second")];
    for rate in RATES {
        let every = (FAST / rate) as usize;
        let (mut most, mut when) = (0.0_f32, 0.0);
        for (frame, now) in play(rate, 0.0)?.iter().enumerate() {
            for (one, other) in now.iter().zip(&fast[frame * every]) {
                if (one - other).abs() > most {
                    (most, when) = ((one - other).abs(), frame as f32 / rate as f32);
                }
            }
        }
        told.push(format!(
            "at {rate} frames per second {most:.2} degrees off after {when:.2} s"
        ));
        if most > ALIKE_DEG {
            wrong.push(told[told.len() - 1].clone());
        }
        let beside = (play(rate, BETWEEN_S)?.iter().enumerate())
            .flat_map(|(frame, now)| {
                let at = frame * every;
                let near =
                    &fast_between[at.saturating_sub(every)..=(at + every).min(fast.len() - 1)];
                now.iter().enumerate().map(move |(bone, turn)| {
                    let ends = (near.iter()).fold((f32::MAX, f32::MIN), |(low, high), all| {
                        (low.min(all[bone]), high.max(all[bone]))
                    });
                    (ends.0 - turn).max(turn - ends.1)
                })
            })
            .fold(0.0, f32::max);
        told.push(format!("{beside:.3} degrees beside one frame"));
        if beside > BESIDE_DEG {
            wrong.push(format!("{rate}: {}", told[told.len() - 1]));
        }
    }
    check(wrong.is_empty(), format!("{} {wrong:?}", told.join(", ")))
}

fn never_twice() -> Result<String, String> {
    let mut stage = Stage::new();
    let pose = |bone| clip(bone, 0.1);
    stage.frame(Some((&pose, Busy::default())))?;
    let first = UPPER.map(|bone| stage.turn(bone));
    let mut told = 0;
    for _ in 0..200 {
        told += stage.frame(None)?;
    }
    let last = UPPER.map(|bone| stage.turn(bone));
    let turned = off(last[0], pose(UPPER[0]));
    (stage.world.run_system_once(gather)).map_err(|why| why.to_string())?;
    let back = UPPER.iter().all(|&bone| stage.turn(bone) == pose(bone));
    check(
        first == last && back && told == 0 && (turned - DEGREES).abs() < 0.01,
        format!(
            "after 200 frames without a new pose the arm is turned by {turned:.3} degrees, \
             the renderer was told of {told} bones, and the clip came back {back}"
        ),
    )
}

fn changes_outfit() -> Result<String, String> {
    let mut stage = Stage::new();
    let pose = |bone| clip(bone, 0.1);
    let at = |ms| Busy {
        ms,
        ..Busy::default()
    };
    stage.frame(Some((&pose, at(0.0))))?;
    stage.wear(6.0);
    stage.frame(None)?;
    let still = off(stage.turn(UPPER[0]), pose(UPPER[0]));
    stage.frame(Some((&pose, at(16.0))))?;
    let posed = off(stage.turn(UPPER[0]), pose(UPPER[0]));
    check(
        (still - 6.0).abs() < 0.01 && (posed - 6.0).abs() < 0.01,
        format!("4 degrees became {still:.3} without a new pose and {posed:.3} with one"),
    )
}
