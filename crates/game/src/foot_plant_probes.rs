//! Feet planted on the floor (`foot_plant`; `kjk sim probes --only "foot
//! plant"`). On legs made here: a level floor leaves the pose within
//! `LEVEL_MM`; a foot over a ledge's 1 m drop keeps its offset of none and
//! the body is not lowered; on a 20° slope, across it and along it, both
//! soles (heel and toe) come within `SOLE_M` of the floor and no knee bends
//! backward, ankle nodes turned at rest (ported armour) too; walking across
//! a slope no ankle jumps more than `STEP_M` a frame from the pose's own
//! motion; and once the body leaves its feet (a jump, a roll) the drop and
//! offsets are back within `LET_GO_M` of none in 0.3 s. On K1's own body
//! (`pmbcm` in its standing clip) on a 20° slope: the soles of its foot
//! meshes within `SOLE_M`. With JA's skeleton too: a hand reaching for a
//! sim's blade and a gun aiming, posed over a body lowered by
//! `foot_plant::MOST_DROP_ARMED_M`, put the blade and the gun's line where
//! the body not lowered puts them, within `SOLE_M`. And twenty bodies
//! planted cost under `COST_MS` a frame. A man in JA's plain standing pose
//! and in its idle, asked to stand square, stands with his hips level over
//! the middle of his feet and his trunk upright, his feet where JA's pose
//! put them. A woman's body asked the same keeps her own stance.

use bevy::ecs::system::SystemState;
use bevy::prelude::*;

use crate::cast;
use crate::foot_plant::{self, Feet, Legs, Planted};
use crate::ground_lean::Floor;
use crate::probe_kit::{Checks, check, not_installed};

/// How far (millimetres) a level floor may move a node.
const LEVEL_MM: f32 = 1.0;
/// How far (metres) a sole may stand off its floor.
const SOLE_M: f32 = 0.01;
/// How far (metres) a frame's planting may move an ankle from the last's.
const STEP_M: f32 = 0.01;
/// How far (metres) from none what was planted may be 0.3 s after the body
/// leaves its feet.
const LET_GO_M: f32 = 0.01;
/// What twenty bodies' planting may cost a frame (ms).
const COST_MS: f64 = 0.1;
/// A frame (ms).
const FRAME_MS: f64 = 16.0;
/// The slope (degrees).
const SLOPE_DEG: f32 = 20.0;
/// Where the body stands (game space, metres) and which way it faces.
const AT: Vec3 = Vec3::new(3.0, -2.0, 1.5);
const YAW_DEG: f32 = 30.0;

pub fn probes() -> Checks {
    vec![
        ("feet on a level floor", level_floor()),
        ("feet over a ledge", ledge()),
        ("feet on a slope", slopes(false)),
        ("feet on a slope, ankles turned at rest", slopes(true)),
        ("feet on the drawn floor", drawn_floor()),
        ("feet in JA's slope stance", slope_stance()),
        ("feet walking across a slope", walking()),
        ("feet walking up and down a slope", walking_up_and_down()),
        ("standing clips kept", standing_clips()),
        ("feet let go", let_go()),
        ("feet cost", cost()),
        ("feet of K1's body on a slope", k1_slope()),
        ("reach and aim over a lowered body", reach_and_aim()),
        ("a man's square stance", man_stands_square()),
    ]
}

/// A body's model as the probes pose it: its nodes in a world of their own,
/// at rest, its legs, each foot's heel and toe in the foot node's space,
/// each leg's thigh, shin and foot nodes, and the clip it stands in.
struct Stand {
    world: World,
    nodes: Vec<Entity>,
    rest: Vec<(Option<usize>, Vec3, Quat)>,
    legs: Legs,
    soles: [[Vec3; 2]; 2],
    chains: [[usize; 3]; 2],
    clip: Option<crate::scene::Animator>,
    /// How much of the pose is JA's slope stance (`foot_plant::slope_stance`).
    slope: f32,
}

/// A pose laid over the clip each frame (`Stand::frame`): at `ms`, on the
/// nodes, by entity.
type Swing<'a> = &'a dyn Fn(f64, &mut Query<&mut Transform>, &[Entity]);

/// The legs' node names, left then right (`foot_plant`'s).
const LEGS: [[&str; 3]; 2] = [
    ["lthigh_g", "lshin_g", "lfoot_g"],
    ["rthigh_g", "rshin_g", "rfoot_g"],
];

impl Stand {
    /// Legs made here: hips 0.95 m up, thighs and shins 0.43 m and 0.42 m,
    /// ankles 0.1 m over the soles, heels 6 cm behind them and toes 16 cm
    /// before. `turned`: the ankle nodes turned a quarter about the up at
    /// rest, as a ported armour's are.
    fn made(turned: bool) -> Stand {
        let foot_turn = if turned {
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)
        } else {
            Quat::IDENTITY
        };
        let mut names = vec!["root".to_string(), "torso_g".to_string()];
        let mut rest = vec![
            (None, Vec3::ZERO, Quat::IDENTITY),
            (Some(0), Vec3::new(0.0, 0.0, 1.0), Quat::IDENTITY),
        ];
        for (side, x) in [(0usize, -0.1f32), (1, 0.1)] {
            let base = rest.len();
            names.extend(LEGS[side].map(String::from));
            rest.push((Some(0), Vec3::new(x, 0.0, 0.95), Quat::IDENTITY));
            rest.push((Some(base), Vec3::new(0.0, 0.0, -0.43), Quat::IDENTITY));
            rest.push((Some(base + 1), Vec3::new(0.0, 0.0, -0.42), foot_turn));
        }
        let sole = |offset: Vec3| foot_turn.inverse() * offset;
        let heel_toe = [
            sole(Vec3::new(0.0, -0.06, -0.1)),
            sole(Vec3::new(0.0, 0.16, -0.1)),
        ];
        Stand::new(names, rest, [heel_toe; 2], None).expect("legs made here")
    }

    fn new(
        names: Vec<String>,
        rest: Vec<(Option<usize>, Vec3, Quat)>,
        soles: [[Vec3; 2]; 2],
        clip: Option<(
            &crate::viewer::Placed,
            std::sync::Arc<asset_odyssey::anim::AnimationIr>,
        )>,
    ) -> Result<Stand, String> {
        let legs =
            Legs::of(|at| names.get(at).map(String::as_str), &rest).ok_or("no legs found")?;
        let find = |name: &str| {
            names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(name))
                .ok_or(format!("no {name}"))
        };
        let chain = |side: usize| -> Result<[usize; 3], String> {
            let [a, b, c] = LEGS[side];
            Ok([find(a)?, find(b)?, find(c)?])
        };
        let chains = [chain(0)?, chain(1)?];
        let mut world = World::new();
        let nodes: Vec<Entity> = (rest.iter())
            .map(|&(_, t, r)| {
                world
                    .spawn(Transform::from_translation(t).with_rotation(r))
                    .id()
            })
            .collect();
        let clip = clip.and_then(|(placed, clip)| crate::scene::animator(placed, &clip, &nodes));
        Ok(Stand {
            world,
            nodes,
            rest,
            legs,
            soles,
            chains,
            clip,
            slope: 0.0,
        })
    }

    /// Node `node` placed in the model's space as it stands now.
    fn placed(&self, node: usize) -> Transform {
        let mut chain = vec![node];
        while let Some(parent) = chain.last().and_then(|&at| self.rest[at].0) {
            chain.push(parent);
        }
        (chain.iter().rev()).fold(Transform::IDENTITY, |above, &at| {
            let own = self.world.get::<Transform>(self.nodes[at]).copied();
            above.mul_transform(own.unwrap_or(Transform::IDENTITY))
        })
    }

    /// One frame at `ms`: posed (at rest, or its clip, then `swing`), the
    /// body at `at` facing `YAW_DEG`, lowered as its feet last wanted, and
    /// its feet planted `share` of the way on `floor`. The root as drawn
    /// and what the planting did.
    fn frame(
        &mut self,
        feet: &mut Feet,
        (at, share, most): (Vec3, f32, f32),
        floor: &mut dyn FnMut(Vec3, f32) -> Option<Floor>,
        swing: Option<Swing>,
        ms: f64,
    ) -> (Transform, Option<Planted>) {
        let drop = feet.lowered(ms);
        let root = Transform::from_translation(at - Vec3::Z * drop)
            .with_rotation(Quat::from_rotation_z(YAW_DEG.to_radians()));
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut self.world);
        let mut transforms = state.get_mut(&mut self.world).expect("transforms");
        cast::at_rest((&self.nodes, &self.rest, &[]), None, &mut transforms);
        if let Some(clip) = &self.clip {
            let at = ((ms / 1000.0) as f32).rem_euclid(clip.length().max(1e-3));
            clip.pose_over(at, 1.0, &mut transforms);
        }
        if let Some(swing) = swing {
            swing(ms, &mut transforms, &self.nodes);
        }
        let planted = feet.plant(
            &self.legs,
            &self.nodes,
            (root, at.z, 0.0),
            (share, most, self.slope),
            floor,
            ms,
            &mut transforms,
        );
        (root, planted)
    }

    /// Each foot's heel and toe as drawn (game space) under `root`.
    fn soles(&self, root: Transform) -> [[Vec3; 2]; 2] {
        [0, 1].map(|side| {
            let foot = root.mul_transform(self.placed(self.chains[side][2]));
            self.soles[side].map(|point| foot.transform_point(point))
        })
    }

    /// Each ankle as drawn (game space) under `root`.
    fn ankles(&self, root: Transform) -> [Vec3; 2] {
        [0, 1].map(|side| root.transform_point(self.placed(self.chains[side][2]).translation))
    }

    /// How far (metres) each knee stands before the line from its hip to
    /// its ankle, along the way its foot points (less than none: bent
    /// backward), and how far the leg is from straight (metres).
    fn knees(&self) -> [(f32, f32); 2] {
        [0, 1].map(|side| {
            let [hip, knee, ankle] = self.chains[side].map(|node| self.placed(node));
            let (h, k, a) = (hip.translation, knee.translation, ankle.translation);
            let line = (a - h).normalize_or_zero();
            let off = (k - h) - line * (k - h).dot(line);
            let rest_foot = self.rest_placed(self.chains[side][2]).rotation;
            let forward = (ankle.rotation * rest_foot.inverse()) * Vec3::Y;
            (off.dot(forward), off.length())
        })
    }

    /// Node `node` placed in the model's space at rest.
    fn rest_placed(&self, node: usize) -> Transform {
        let mut chain = vec![node];
        while let Some(parent) = chain.last().and_then(|&at| self.rest[at].0) {
            chain.push(parent);
        }
        (chain.iter().rev()).fold(Transform::IDENTITY, |above, &at| {
            let (_, t, r) = self.rest[at];
            above.mul_transform(Transform::from_translation(t).with_rotation(r))
        })
    }

    /// Every node's transform as it stands.
    fn snapshot(&self) -> Vec<Transform> {
        (self.nodes.iter())
            .map(|&e| {
                self.world
                    .get::<Transform>(e)
                    .copied()
                    .unwrap_or(Transform::IDENTITY)
            })
            .collect()
    }
}

/// A plane floor through `through` (game space) whose up is `up`.
fn plane(through: Vec3, up: Vec3) -> impl FnMut(Vec3, f32) -> Option<Floor> {
    move |from: Vec3, bottom: f32| {
        let z = through.z - (up.x * (from.x - through.x) + up.y * (from.y - through.y)) / up.z;
        (bottom..=from.z)
            .contains(&z)
            .then_some(Floor { z, normal: up })
    }
}

/// The up of a floor sloping `SLOPE_DEG` down toward `downhill` (game
/// space, level).
fn sloped(downhill: Vec3) -> Vec3 {
    let axis = Vec3::Z.cross(downhill).normalize();
    Quat::from_axis_angle(axis, SLOPE_DEG.to_radians()) * Vec3::Z
}

/// How far (metres) `point` stands over the floor `floor` finds under it.
fn over(floor: &mut dyn FnMut(Vec3, f32) -> Option<Floor>, point: Vec3) -> f32 {
    floor(point + Vec3::Z * 2.0, point.z - 2.0).map_or(f32::NAN, |found| {
        // Along the floor's up: how far off its plane.
        (point.z - found.z) * found.normal.z
    })
}

/// Runs `frames` frames from `ms`, returning the last root and planting.
fn settle(
    stand: &mut Stand,
    feet: &mut Feet,
    (at, share, most): (Vec3, f32, f32),
    floor: &mut dyn FnMut(Vec3, f32) -> Option<Floor>,
    (from, frames): (f64, usize),
) -> (Transform, Option<Planted>, f64) {
    let mut last = (Transform::IDENTITY, None);
    let mut ms = from;
    for _ in 0..frames {
        last = stand.frame(feet, (at, share, most), floor, None, ms);
        ms += FRAME_MS;
    }
    (last.0, last.1, ms)
}

fn level_floor() -> Result<String, String> {
    let mut stand = Stand::made(false);
    let mut bare = Stand::made(false);
    let mut feet = Feet::default();
    let mut floor = plane(AT, Vec3::Z);
    let (root, planted, _) = settle(
        &mut stand,
        &mut feet,
        (AT, 1.0, foot_plant::MOST_DROP_M),
        &mut floor,
        (0.0, 60),
    );
    let mut none = Feet::default();
    let (bare_root, ..) = settle(
        &mut bare,
        &mut none,
        (AT, 0.0, foot_plant::MOST_DROP_M),
        &mut floor,
        (0.0, 60),
    );
    let moved = (stand.snapshot().iter().zip(bare.snapshot()))
        .map(|(a, b)| a.translation.distance(b.translation) + a.rotation.angle_between(b.rotation))
        .fold(root.translation.distance(bare_root.translation), f32::max);
    check(
        moved * 1000.0 <= LEVEL_MM,
        format!(
            "every node within {:.3} mm of the pose (drop {:?})",
            moved * 1000.0,
            planted.map(|p| p.drop)
        ),
    )
}

fn ledge() -> Result<String, String> {
    let mut stand = Stand::made(false);
    let mut feet = Feet::default();
    // The left foot (-x in the model, turned by the yaw) hangs over a drop
    // of 1 m: everything on the left of the body's middle.
    let left = Quat::from_rotation_z(YAW_DEG.to_radians()) * Vec3::NEG_X;
    let mut floor = move |from: Vec3, bottom: f32| {
        let z = if (from - AT).dot(left) > 0.0 {
            AT.z - 1.0
        } else {
            AT.z
        };
        (bottom..=from.z)
            .contains(&z)
            .then_some(Floor { z, normal: Vec3::Z })
    };
    let (root, planted, _) = settle(
        &mut stand,
        &mut feet,
        (AT, 1.0, foot_plant::MOST_DROP_M),
        &mut floor,
        (0.0, 60),
    );
    let planted = planted.ok_or("nothing planted")?;
    let [_, planted_foot] = stand.soles(root);
    let flat = planted_foot
        .iter()
        .map(|&p| over(&mut floor, p).abs())
        .fold(0.0, f32::max);
    check(
        planted.drop.abs() < 1e-4 && planted.offsets[0].abs() < 1e-4 && flat <= SOLE_M,
        format!(
            "drop {:.4} m, the hanging foot's offset {:.4} m, the planted sole {:.4} m off its floor",
            planted.drop, planted.offsets[0], flat
        ),
    )
}

/// On a slope down toward the body's left, then its front: each sole's
/// heel and toe within `SOLE_M` of the floor, no knee bent backward.
fn slopes(turned: bool) -> Result<String, String> {
    let yaw = Quat::from_rotation_z(YAW_DEG.to_radians());
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, downhill) in [("across", yaw * Vec3::NEG_X), ("along", yaw * Vec3::Y)] {
        let mut stand = Stand::made(turned);
        let mut feet = Feet::default();
        let mut floor = plane(AT, sloped(downhill));
        let (root, planted, _) = settle(
            &mut stand,
            &mut feet,
            (AT, 1.0, foot_plant::MOST_DROP_M),
            &mut floor,
            (0.0, 90),
        );
        let off = (stand.soles(root).iter().flatten())
            .map(|&p| over(&mut floor, p).abs())
            .fold(0.0, f32::max);
        let knees = stand.knees();
        let backward = knees
            .iter()
            .any(|&(ahead, bent)| bent > 0.005 && ahead < 0.0);
        ok &= off <= SOLE_M && !backward;
        lines.push(format!(
            "{name}: soles within {off:.4} m, knees {:.3}/{:.3} m ahead, drop {:.3} m",
            knees[0].0,
            knees[1].0,
            planted.map_or(0.0, |p| p.drop)
        ));
    }
    check(ok, lines.join("; "))
}

/// Level collision under a drawn dune sloping 12° across the body (the
/// collision leaves out drawn floor within a step of its walkmesh), with a
/// drawn console top 0.5 m up beside it: the feet stand on the dune, within
/// `SOLE_M`, never on the console; with the dune 0.4 m off the collision
/// (something else drawn there) they keep the collision's floor.
fn drawn_floor() -> Result<String, String> {
    use crate::drawn_floor::DrawnFloor;
    let yaw = Quat::from_rotation_z(YAW_DEG.to_radians());
    let downhill = yaw * Vec3::NEG_X;
    let up =
        Quat::from_axis_angle(Vec3::Z.cross(downhill).normalize(), 12f32.to_radians()) * Vec3::Z;
    // A drawn plane as two big triangles through `through` with up `up`.
    let quad = |through: Vec3, up: Vec3, half: f32| {
        let z =
            |x: f32, y: f32| through.z - (up.x * (x - through.x) + up.y * (y - through.y)) / up.z;
        let corner = |dx: f32, dy: f32| {
            let (x, y) = (through.x + dx, through.y + dy);
            Vec3::new(x, y, z(x, y))
        };
        let [a, b, c, d] = [
            corner(-half, -half),
            corner(half, -half),
            corner(half, half),
            corner(-half, half),
        ];
        [[a, b, c], [a, c, d]]
    };
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, lift, on_dune) in [("near", 0.0f32, true), ("off", 0.4, false)] {
        let dune = quad(AT + Vec3::Z * lift, up, 3.0);
        let console = quad(AT + yaw * Vec3::new(1.0, 0.0, 0.5), Vec3::Z, 0.4);
        let drawn = DrawnFloor::of_triangles(dune.into_iter().chain(console));
        let mut collision = plane(AT, Vec3::Z);
        let mut floor = |from: Vec3, bottom: f32| {
            foot_plant::standing_floor(collision(from, bottom), drawn.below(from, bottom))
        };
        let mut stand = Stand::made(false);
        let mut feet = Feet::default();
        let (root, planted, _) = settle(
            &mut stand,
            &mut feet,
            (AT, 1.0, foot_plant::MOST_DROP_M),
            &mut floor,
            (0.0, 90),
        );
        let mut dune_floor = plane(AT + Vec3::Z * lift, up);
        let mut level_floor = plane(AT, Vec3::Z);
        let wanted: &mut dyn FnMut(Vec3, f32) -> Option<Floor> = if on_dune {
            &mut dune_floor
        } else {
            &mut level_floor
        };
        let off = (stand.soles(root).iter().flatten())
            .map(|&p| over(wanted, p).abs())
            .fold(0.0, f32::max);
        ok &= off <= SOLE_M;
        lines.push(format!(
            "dune {name} the collision: soles within {off:.4} m of the {} (drop {:.3} m)",
            if on_dune { "dune" } else { "collision" },
            planted.map_or(0.0, |p| p.drop)
        ));
    }
    check(ok, lines.join("; "))
}

/// On a slope down toward the body's left, its uphill (right) leg already
/// bent up by the pose, as JA's slope stance bends it (`LEGS_RIGHTUP*`):
/// taken as the slope stance's, the soles still come within `SOLE_M` of the
/// floor, where the lift added to the planting's floats the uphill foot.
fn slope_stance() -> Result<String, String> {
    let yaw = Quat::from_rotation_z(YAW_DEG.to_radians());
    let mut lines = Vec::new();
    let mut offs = Vec::new();
    for slope in [1.0f32, 0.0] {
        let mut stand = Stand::made(false);
        stand.slope = slope;
        let [thigh, shin, foot] = stand.chains[1];
        let bend = move |_: f64, transforms: &mut Query<&mut Transform>, nodes: &[Entity]| {
            if let Ok(mut t) = transforms.get_mut(nodes[thigh]) {
                t.rotation = Quat::from_rotation_x(0.35);
            }
            if let Ok(mut t) = transforms.get_mut(nodes[shin]) {
                t.rotation = Quat::from_rotation_x(-0.7);
            }
            // The foot kept level, as JA's stance keeps it.
            if let Ok(mut t) = transforms.get_mut(nodes[foot]) {
                t.rotation = Quat::from_rotation_x(0.35);
            }
        };
        let mut feet = Feet::default();
        let mut floor = plane(AT, sloped(yaw * Vec3::NEG_X));
        let mut ms = 0.0;
        let mut root = Transform::IDENTITY;
        for _ in 0..90 {
            root = stand
                .frame(
                    &mut feet,
                    (AT, 1.0, foot_plant::MOST_DROP_M),
                    &mut floor,
                    Some(&bend),
                    ms,
                )
                .0;
            ms += FRAME_MS;
        }
        let off = (stand.soles(root).iter().flatten())
            .map(|&p| over(&mut floor, p).abs())
            .fold(0.0, f32::max);
        offs.push(off);
        lines.push(format!("slope stance {slope}: soles within {off:.4} m"));
    }
    check(offs[0] <= SOLE_M && offs[1] > SOLE_M, lines.join("; "))
}

/// The legs swinging as a walk does, while the body crosses a slope.
fn walking() -> Result<String, String> {
    let mut stand = Stand::made(false);
    let mut bare = Stand::made(false);
    let mut feet = Feet::default();
    let mut none = Feet::default();
    let yaw = Quat::from_rotation_z(YAW_DEG.to_radians());
    let up = sloped(yaw * Vec3::NEG_X);
    let mut floor = plane(AT, up);
    let thighs = [stand.chains[0][0], stand.chains[1][0]];
    let shins = [stand.chains[0][1], stand.chains[1][1]];
    let swing = move |ms: f64, transforms: &mut Query<&mut Transform>, nodes: &[Entity]| {
        let phase = (ms / 1000.0 * std::f64::consts::TAU) as f32;
        let halves = [0.0, std::f32::consts::PI];
        for ((&thigh, &shin), half) in thighs.iter().zip(&shins).zip(halves) {
            let s = phase + half;
            if let Ok(mut t) = transforms.get_mut(nodes[thigh]) {
                t.rotation = Quat::from_rotation_x(0.4 * s.sin());
            }
            if let Ok(mut t) = transforms.get_mut(nodes[shin]) {
                t.rotation = Quat::from_rotation_x(-0.6 * s.cos().max(0.0));
            }
        }
    };
    let mut worst: f32 = 0.0;
    let mut last: Option<[Vec3; 2]> = None;
    let mut ms = 0.0;
    for frame in 0..240 {
        // Across the slope (along it there is no height change to show).
        let at = AT + yaw * Vec3::Y * (frame as f32 * 0.02);
        let at = at.with_z(AT.z - (up.x * (at.x - AT.x) + up.y * (at.y - AT.y)) / up.z);
        let (root, _) = stand.frame(
            &mut feet,
            (at, 1.0, foot_plant::MOST_DROP_M),
            &mut floor,
            Some(&swing),
            ms,
        );
        let (bare_root, _) = bare.frame(
            &mut none,
            (at, 0.0, foot_plant::MOST_DROP_M),
            &mut floor,
            Some(&swing),
            ms,
        );
        // What planting adds to each ankle, frame to frame.
        let planted = stand.ankles(root);
        let posed = bare.ankles(bare_root);
        let added = [planted[0] - posed[0], planted[1] - posed[1]];
        if let Some(was) = last
            && frame > 30
        {
            worst = worst
                .max(added[0].distance(was[0]))
                .max(added[1].distance(was[1]));
        }
        last = Some(added);
        ms += FRAME_MS;
    }
    check(
        worst <= STEP_M,
        format!("planting moves an ankle at most {worst:.4} m a frame"),
    )
}

/// Walking up and down a 20° ramp at 1.4 m/s: smoothing floor height instead of
/// `found.z - ground` keeps planted soles within `SOLE_M` of the ramp without lag.
fn walking_up_and_down() -> Result<String, String> {
    let mut stand = Stand::made(false);
    let mut feet = Feet::default();
    let yaw = Quat::from_rotation_z(YAW_DEG.to_radians());
    let up = sloped(yaw * Vec3::NEG_X);
    let mut floor = plane(AT, up);
    let along = yaw * Vec3::X;
    let speed = 1.4f32;
    let mut at = AT;
    let mut worst_up: f32 = 0.0;
    let mut worst_down: f32 = 0.0;
    let mut ms = 0.0;
    for frame in 0..180 {
        let dir = if frame < 90 { 1.0 } else { -1.0 };
        at += along * (dir * speed * (FRAME_MS as f32 / 1000.0));
        at = at.with_z(AT.z - (up.x * (at.x - AT.x) + up.y * (at.y - AT.y)) / up.z);
        let (root, _) = stand.frame(
            &mut feet,
            (at, 1.0, foot_plant::MOST_DROP_M),
            &mut floor,
            None,
            ms,
        );
        if frame > 5 {
            let off = (stand.soles(root).iter().flatten())
                .map(|&p| over(&mut floor, p).abs())
                .fold(0.0, f32::max);
            if frame < 90 {
                worst_up = worst_up.max(off);
            } else {
                worst_down = worst_down.max(off);
            }
        }
        ms += FRAME_MS;
    }
    check(
        worst_up <= SOLE_M && worst_down <= SOLE_M,
        format!("uphill within {worst_up:.4} m, downhill within {worst_down:.4} m"),
    )
}

/// Denylist allows standing scripts/talks/powers/swings while disabling sitting,
/// kneeling, lying, incapacitation, and cutscene stunt clips.
fn standing_clips() -> Result<String, String> {
    let keep = [
        "talkinj",
        "listeninj",
        "throwgren",
        "throwsab",
        "forcecrush",
        "forcerage",
        "dance",
        "open",
        "g1a1",
        "cuthand",
    ];
    let drop = [
        "animloop01",
        "meditatesit",
        "meditate",
        "disablemine",
        "sleep",
        "prone",
        "dead",
        "choke",
        "diveroll",
        "cut001",
        "cut039wl",
    ];
    let bad_keep: Vec<_> = keep
        .into_iter()
        .filter(|name| !foot_plant::standing_clip(name))
        .collect();
    let bad_drop: Vec<_> = drop
        .into_iter()
        .filter(|name| foot_plant::standing_clip(name))
        .collect();
    check(
        bad_keep.is_empty() && bad_drop.is_empty(),
        format!("wrongly dropped {bad_keep:?}, wrongly kept {bad_drop:?}"),
    )
}

fn let_go() -> Result<String, String> {
    let mut stand = Stand::made(false);
    let mut feet = Feet::default();
    let yaw = Quat::from_rotation_z(YAW_DEG.to_radians());
    let mut floor = plane(AT, sloped(yaw * Vec3::NEG_X));
    let (_, planted, ms) = settle(
        &mut stand,
        &mut feet,
        (AT, 1.0, foot_plant::MOST_DROP_M),
        &mut floor,
        (0.0, 90),
    );
    let before = planted.ok_or("nothing planted")?;
    // 0.3 s after the body leaves its feet.
    let frames = (300.0 / FRAME_MS).round() as usize;
    let (_, after, _) = settle(
        &mut stand,
        &mut feet,
        (AT, 0.0, foot_plant::MOST_DROP_M),
        &mut floor,
        (ms, frames),
    );
    let after = after.unwrap_or(Planted::default());
    let left = after
        .offsets
        .iter()
        .map(|o| o.abs())
        .fold(after.drop.abs(), f32::max);
    check(
        before.drop > 0.02 && left <= LET_GO_M,
        format!(
            "drop {:.3} m and offsets {:.3}/{:.3} m planted; {left:.4} m left 0.3 s after letting go",
            before.drop, before.offsets[0], before.offsets[1]
        ),
    )
}

/// Twenty bodies walking across a 20° slope, each foot's floor traced
/// through the proving ground's collision as it moves (no trace kept from
/// the frame before), its height then taken from the slope so the legs
/// bend every frame.
fn cost() -> Result<String, String> {
    let level = sim::Level::arena();
    let ground = (0..40)
        .find_map(|n| {
            let at = Vec3::new(n as f32 * 0.5, 0.0, 10.0);
            crate::ground_lean::floor_down(&level, None, at, -20.0)
        })
        .ok_or("no floor found on the proving ground")?;
    let mut stands: Vec<(Stand, Feet, Feet)> = (0..20)
        .map(|_| (Stand::made(false), Feet::default(), Feet::default()))
        .collect();
    let mut slope = plane(Vec3::ZERO.with_z(ground.z), sloped(Vec3::NEG_X));
    let mut floor = |from: Vec3, bottom: f32| {
        let traced = crate::ground_lean::floor_down(
            &level,
            None,
            from.with_z(ground.z + 1.0),
            ground.z - 1.0,
        );
        std::hint::black_box(traced);
        slope(from, bottom)
    };
    let height = |at: Vec3| at.with_z(ground.z + at.x * SLOPE_DEG.to_radians().tan());
    let mut frames: Vec<f64> = Vec::new();
    for frame in 0..200 {
        let ms = frame as f64 * FRAME_MS;
        let (mut total, mut bare) = (0.0, 0.0);
        for (n, (stand, feet, none)) in stands.iter_mut().enumerate() {
            let at = height(Vec3::new(n as f32 * 0.7, frame as f32 * 0.03, 0.0));
            let started = std::time::Instant::now();
            stand.frame(
                feet,
                (at, 1.0, foot_plant::MOST_DROP_M),
                &mut floor,
                None,
                ms,
            );
            total += started.elapsed().as_secs_f64();
            // The posing at rest is the probe's own cost, not the
            // planting's: taken off as measured with nothing planted.
            let started = std::time::Instant::now();
            stand.frame(
                none,
                (at, 0.0, foot_plant::MOST_DROP_M),
                &mut floor,
                None,
                ms,
            );
            bare += started.elapsed().as_secs_f64();
        }
        frames.push((total - bare) * 1000.0);
    }
    // The middle frame: another program that takes the processor in the
    // middle of a frame makes that frame long, and not the planting.
    let mean = frames.iter().sum::<f64>() / frames.len() as f64;
    frames.sort_by(f64::total_cmp);
    let ms = frames[frames.len() / 2];
    check(
        ms < COST_MS,
        format!(
            "{ms:.4} ms a frame for 20 bodies ({:.2} µs each), {mean:.4} ms in the mean",
            ms * 1000.0 / 20.0
        ),
    )
}

/// The heel and toe of a body's foot mesh, in the foot node's space: the
/// lowest of the vertices the foot node carries most of, the furthest back
/// and forward among them.
fn mesh_soles(ir: &asset_odyssey::model::ModelIr, foot: usize) -> Option<[Vec3; 2]> {
    let mut points = Vec::new();
    for mesh in &ir.meshes {
        let Some(skin) = &mesh.skin else {
            continue;
        };
        let world = crate::scene::to_mat4(&ir.nodes[mesh.node].world);
        for (index, position) in mesh.positions.iter().enumerate() {
            let (joints, weights) = (
                skin.vertex_joints.get(index)?,
                skin.vertex_weights.get(index)?,
            );
            let carried: f32 = (joints.iter().zip(weights))
                .filter(|&(&joint, _)| skin.joints.get(usize::from(joint)) == Some(&foot))
                .map(|(_, &weight)| weight)
                .sum();
            if carried >= 0.5 {
                points.push(world.transform_point3(Vec3::from_array(*position)));
            }
        }
    }
    let lowest = points.iter().map(|p| p.z).reduce(f32::min)?;
    let sole: Vec<Vec3> = points
        .into_iter()
        .filter(|p| p.z <= lowest + 0.02)
        .collect();
    let heel = sole
        .iter()
        .copied()
        .reduce(|a, b| if b.y < a.y { b } else { a })?;
    let toe = sole
        .iter()
        .copied()
        .reduce(|a, b| if b.y > a.y { b } else { a })?;
    let foot_world = crate::scene::to_mat4(&ir.nodes[foot].world).inverse();
    Some([heel, toe].map(|p| foot_world.transform_point3(p)))
}

fn k1_slope() -> Result<String, String> {
    const BODY: &str = "pmbcm";
    let Some(index) = crate::k1_index() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let resolver = crate::k1_open(&index, None)?;
    let ir = crate::viewer::model(&resolver, BODY)?.ok_or(format!("{BODY}: no model"))?;
    let mut cache = std::collections::BTreeMap::new();
    let pause = crate::viewer::clip(&mut cache, &resolver, &ir, "pause1")?.ok_or("no pause1")?;
    let names: Vec<String> = ir.nodes.iter().map(|n| n.name.clone()).collect();
    let foot = |name: &str| names.iter().position(|n| n.eq_ignore_ascii_case(name));
    let soles = [
        mesh_soles(&ir, foot("lfoot_g").ok_or("no lfoot_g")?).ok_or("no left sole")?,
        mesh_soles(&ir, foot("rfoot_g").ok_or("no rfoot_g")?).ok_or("no right sole")?,
    ];
    let rest = cast::rest_of(&ir);
    let placed = crate::viewer::Placed::at(ir, [0.0; 3]);
    let yaw = Quat::from_rotation_z(YAW_DEG.to_radians());
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, downhill) in [
        ("level", None),
        ("across", Some(yaw * Vec3::NEG_X)),
        ("along", Some(yaw * Vec3::Y)),
    ] {
        let mut stand = Stand::new(
            names.clone(),
            rest.clone(),
            soles,
            Some((&placed, pause.clone())),
        )?;
        let mut feet = Feet::default();
        let mut floor = plane(AT, downhill.map_or(Vec3::Z, sloped));
        // Unplanted, for how far the sole stood off before.
        let mut bare = Feet::default();
        let (bare_root, ..) = settle(
            &mut stand,
            &mut bare,
            (AT, 0.0, foot_plant::MOST_DROP_M),
            &mut floor,
            (0.0, 1),
        );
        let before = (stand.soles(bare_root).iter().flatten())
            .map(|&p| over(&mut floor, p).abs())
            .fold(0.0, f32::max);
        let (root, planted, _) = settle(
            &mut stand,
            &mut feet,
            (AT, 1.0, foot_plant::MOST_DROP_M),
            &mut floor,
            (0.0, 90),
        );
        let off = (stand.soles(root).iter().flatten())
            .map(|&p| over(&mut floor, p).abs())
            .fold(0.0, f32::max);
        let knees = stand.knees();
        let backward = knees
            .iter()
            .any(|&(ahead, bent)| bent > 0.005 && ahead < -0.005);
        // A level floor: as it stood (the sole as the clip holds it).
        ok &= !backward
            && if downhill.is_some() {
                off <= SOLE_M
            } else {
                (off - before).abs() <= 0.001
            };
        lines.push(format!(
            "{name}: soles {before:.3} m off unplanted, {off:.4} m planted, knees {:.3}/{:.3} m ahead, drop {:.3} m",
            knees[0].0,
            knees[1].0,
            planted.map_or(0.0, |p| p.drop)
        ));
    }
    check(ok, lines.join("; "))
}

/// A K1 body on JA's skeleton in its base pose, its right hand reaching for
/// a blade held 10 cm off where its hand holds it, then its gun aiming at a
/// point 3 m before it: posed standing at the origin, then lowered by
/// `MOST_DROP_ARMED_M` with the reach and aim given from where it stands.
fn reach_and_aim() -> Result<String, String> {
    use asset_ja::rig::{Aim, Reach, Side};
    const BODY: &str = "pmbcm";
    let Some(index) = crate::k1_index() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let ja = match crate::aim_pose_probes::Ja::load() {
        Ok(ja) => ja,
        Err(why) => return Ok(format!("skipped: {why}")),
    };
    let resolver = crate::k1_open(&index, None)?;
    let ir = crate::viewer::model(&resolver, BODY)?.ok_or(format!("{BODY}: no model"))?;
    let rig = cast::BodyRig::new(&ir, &ja.rig, Vec::new());
    let gripped = rig
        .gripped(&ja.rig, [0.0, 0.0, 1.0], (false, false))
        .ok_or("no grip")?;
    let model = gripped.retargeter.node_names();
    let weapon = (model.iter())
        .position(|n| n.eq_ignore_ascii_case(crate::weapons::WEAPON_NODES[0]))
        .ok_or("no weapon node")?;
    let locals = vec![(Quat::IDENTITY, Vec3::ZERO); ja.rig.gla.bones.len()];
    // The weapon node placed in the model's space by a pose.
    let place = |posed: &asset_ja::rig::Posed| -> Transform {
        let rest = &gripped.rest;
        let mut local: Vec<Transform> = (rest.iter())
            .map(|&(_, t, r)| Transform::from_translation(t).with_rotation(r))
            .collect();
        for &(node, rotation) in &posed.rotations {
            if let Some(t) = local.get_mut(node) {
                t.rotation = rotation;
            }
        }
        for &(node, offset) in posed.root.iter().chain(&posed.weapons) {
            if let (Some(t), Some(&(_, at, _))) = (local.get_mut(node), rest.get(node)) {
                t.translation = at + gripped.animation_scale * offset;
            }
        }
        let mut chain = vec![weapon];
        while let Some(parent) = chain.last().and_then(|&at| rest[at].0) {
            chain.push(parent);
        }
        (chain.iter().rev()).fold(Transform::IDENTITY, |above, &at| {
            above.mul_transform(local[at])
        })
    };
    let free = gripped.retargeter.pose(
        &locals,
        Vec3::ZERO,
        (&[], &[], &[]),
        (&mut Default::default(), 0.0),
        0.0,
    );
    let held = place(&free);
    let drop = foot_plant::MOST_DROP_ARMED_M;
    // The sim's blade, 10 cm off the hand's (the model's space, standing).
    let blade = held.translation + Vec3::new(0.06, 0.05, 0.06);
    let reach = |lowered: f32| Reach {
        grip: 0,
        muzzle: blade + Vec3::Z * lowered,
        direction: held.rotation * Vec3::Z,
        origin: Vec3::ZERO,
        along: Vec3::Z,
        share: 1.0,
        most: asset_ja::rig::REACH,
        leash: f32::INFINITY,
        turn: 1.0,
        free: 0.0,
        carries: false,
        eye: false,
        both: false,
        gait: None,
    };
    let reached = |lowered: f32| {
        let posed = gripped.retargeter.pose(
            &locals,
            Vec3::ZERO,
            (&[reach(lowered)], &[], &[]),
            (&mut Default::default(), 0.0),
            0.0,
        );
        // As drawn: the root lowered that much.
        place(&posed).translation - Vec3::Z * lowered
    };
    let blade_off = reached(0.0).distance(reached(drop));
    // K1's blaster pistol, its line through what it aims at.
    const PISTOL: &str = "w_blstrpstl_001";
    let pistol = crate::viewer::model(&resolver, PISTOL)?.ok_or(format!("{PISTOL}: no model"))?;
    let shape = crate::weapons::GunShape::of(&pistol).ok_or(format!("{PISTOL}: no shape"))?;
    let target = Vec3::new(0.3, 3.0, 1.4);
    let aim = |lowered: f32| Aim {
        side: Side::Right,
        target: target + Vec3::Z * lowered,
        muzzle: shape.muzzle,
        barrel: shape.barrel,
        up: shape.up,
        upright: Vec3::Z,
        support: None,
        support_way: asset_ja::rig::SupportWay::Under,
        support_free: 0.0,
        butt: None,
        elbow: None,
        elbow_back: 0.0,
        view: None,
        forward: 0.0,
        kick: (0.0, 0.0),
        kick_pivot: 0.0,
        shoulder: 0.0,
        chest: 0.0,
        weight: 1.0,
        hold: None,
        stow: None,
        ease: None,
    };
    let unarmed = rig;
    let aimed = |lowered: f32| -> f32 {
        let posed = unarmed.retargeter.pose(
            &locals,
            Vec3::ZERO,
            (&[], &[aim(lowered)], &[]),
            (&mut Default::default(), 0.0),
            0.0,
        );
        let gun = place(&posed);
        let muzzle = gun.transform_point(shape.muzzle) - Vec3::Z * lowered;
        let barrel = (gun.rotation * shape.barrel).normalize();
        let to = target - muzzle;
        (to - barrel * to.dot(barrel)).length()
    };
    let (line, lowered_line) = (aimed(0.0), aimed(drop));
    check(
        blade_off <= SOLE_M && (lowered_line - line).abs() <= SOLE_M,
        format!(
            "the blade {blade_off:.4} m from where the standing body holds it; the pistol's line passes {line:.4} m from its target standing (JA's base pose), {lowered_line:.4} m lowered {drop} m"
        ),
    )
}

/// How far (metres) a man standing square may keep his hips' middle off
/// the middle of his feet from side to side, and one hip above the other.
const SQUARE_OFF_M: (f32, f32) = (0.01, 0.005);
/// How far (degrees) a man standing square may lean his trunk to a side.
const SQUARE_LEAN_DEG: f32 = 2.0;
/// How far (metres) JA's own stance stands the hips' middle off the feet's
/// middle at least, on Carth's body (7.5 cm measured), so the check bites.
const JA_OFF_M: f32 = 0.04;

/// A man in JA's plain standing pose and in its idle (`BOTH_STAND1`,
/// `BOTH_STAND1IDLE1`), asked to stand square
/// (`asset_ja::rig::Eased::stand_square`). On Carth's body (`p_carthbb`)
/// his hips' middle stands within `SQUARE_OFF_M` of his feet's middle from
/// side to side, one hip within `SQUARE_OFF_M` of the other's height, his
/// trunk within `SQUARE_LEAN_DEG` of upright from side to side, and each
/// foot within `SOLE_M` of where JA's pose puts it. Not asked, JA's stance
/// stands his hips at least `JA_OFF_M` to the side. A woman's body
/// (`pfbal`) asked the same is posed as she is not asked, within 0.1 mm.
fn man_stands_square() -> Result<String, String> {
    use asset_ja::rig::{Eased, Posed};
    let Some(index) = crate::k1_index() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let ja = match crate::aim_pose_probes::Ja::load() {
        Ok(ja) => ja,
        Err(why) => return Ok(format!("skipped: {why}")),
    };
    let resolver = crate::k1_open(&index, None)?;
    let rig_of = |body: &str| -> Result<cast::BodyRig, String> {
        let ir = crate::viewer::model(&resolver, body)?.ok_or(format!("{body}: no model"))?;
        Ok(cast::BodyRig::new(&ir, &ja.rig, Vec::new()))
    };
    let (man, woman) = (rig_of("p_carthbb")?, rig_of("pfbal")?);
    // JA's frames: the stance, and the idle at each quarter of its length.
    let first = |name: &str| ja.rig.sequences.get(name).ok_or(format!("no {name}"));
    let stand = first("BOTH_STAND1")?;
    let idle = first("BOTH_STAND1IDLE1")?;
    let mut frames = vec![("the stance".to_string(), stand.first_frame)];
    frames.extend((0..4).map(|quarter| {
        (
            format!("the idle at {quarter}/4"),
            idle.first_frame + idle.frame_count * quarter / 4,
        )
    }));
    let player = asset_ja::g2::Player::new(ja.rig.gla);
    let posed = |rig: &cast::BodyRig, frame: i32, square: bool| -> Posed {
        let mut eased = Eased::default();
        eased.stand_square(square);
        rig.retargeter.pose(
            &player.frame_pose(frame as f32),
            Vec3::ZERO,
            (&[], &[], &[]),
            (&mut eased, 0.0),
            0.0,
        )
    };
    let node = |rig: &cast::BodyRig, name: &str| {
        (rig.retargeter.node_names().iter())
            .position(|n| n.eq_ignore_ascii_case(name))
            .ok_or(format!("no {name}"))
    };
    let [lthigh, rthigh, lfoot, rfoot, torso, hook] = [
        "lthigh_g", "rthigh_g", "lfoot_g", "rfoot_g", "torso_g", "headhook",
    ]
    .map(|name| node(&man, name));
    let (lthigh, rthigh, lfoot, rfoot, torso, hook) =
        (lthigh?, rthigh?, lfoot?, rfoot?, torso?, hook?);
    // The hips' middle off the feet's middle across, one hip above the
    // other, the trunk's lean across (degrees), and the feet.
    let stance = |at: &[Vec3]| {
        let side = (at[rthigh] - at[lthigh]).with_z(0.0).normalize_or_zero();
        let hips = (at[lthigh] + at[rthigh]) / 2.0;
        let feet = (at[lfoot] + at[rfoot]) / 2.0;
        let line = at[hook] - at[torso];
        let lean = line.dot(side);
        let lean_deg = lean.atan2((line - side * lean).length()).to_degrees();
        (
            (feet - hips).dot(side),
            at[rthigh].z - at[lthigh].z,
            lean_deg,
            [at[lfoot], at[rfoot]],
        )
    };
    let mut worst = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut lines = Vec::new();
    let mut fails = Vec::new();
    for (what, frame) in &frames {
        let ja_pose = places(&man, &posed(&man, *frame, false));
        let square = places(&man, &posed(&man, *frame, true));
        let (ja_off, ja_tilt, ja_lean, ja_feet) = stance(&ja_pose);
        let (off, tilt, lean, feet) = stance(&square);
        let moved = feet
            .iter()
            .zip(&ja_feet)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0, f32::max);
        worst = (
            worst.0.max(off.abs()),
            worst.1.max(tilt.abs()),
            worst.2.max(lean.abs()),
            worst.3.max(moved),
        );
        lines.push(format!(
            "{what}: JA's hips {:.1} cm off and {:.1} cm tilted, lean {ja_lean:.1}°; square {:.1} cm off, {:.1} cm tilted, lean {lean:.1}°, feet moved {:.1} cm",
            ja_off * 100.0,
            ja_tilt * 100.0,
            off * 100.0,
            tilt * 100.0,
            moved * 100.0
        ));
        if *frame == stand.first_frame && ja_off.abs() < JA_OFF_M {
            fails.push(format!(
                "JA's stance stands the hips only {ja_off:.3} m off"
            ));
        }
    }
    let woman_frame = stand.first_frame;
    let as_is = places(&woman, &posed(&woman, woman_frame, false));
    let asked = places(&woman, &posed(&woman, woman_frame, true));
    let woman_moved = as_is
        .iter()
        .zip(&asked)
        .map(|(a, b)| a.distance(*b))
        .fold(0.0, f32::max);
    if worst.0 > SQUARE_OFF_M.0 || worst.1 > SQUARE_OFF_M.1 {
        fails.push(format!(
            "the square hips stand {:.3} m off and {:.3} m tilted at worst",
            worst.0, worst.1
        ));
    }
    if worst.2 > SQUARE_LEAN_DEG {
        fails.push(format!("the square trunk leans {:.1}° at worst", worst.2));
    }
    if worst.3 > SOLE_M {
        fails.push(format!("a foot moves {:.3} m at worst", worst.3));
    }
    if woman_moved > 1e-4 {
        fails.push(format!("the woman's body moved {woman_moved:.4} m"));
    }
    let detail = format!(
        "{}; the woman's body moved {:.2} mm",
        lines.join("; "),
        woman_moved * 1000.0
    );
    check(
        fails.is_empty(),
        if fails.is_empty() {
            detail
        } else {
            format!("{}. {detail}", fails.join("; "))
        },
    )
}

/// Each node's place in the model's space as `posed` puts it on `rig`'s
/// body (metres), from its rest pose.
fn places(rig: &cast::BodyRig, posed: &asset_ja::rig::Posed) -> Vec<Vec3> {
    let rest = &rig.rest;
    let mut local: Vec<Transform> = (rest.iter())
        .map(|&(_, t, r)| Transform::from_translation(t).with_rotation(r))
        .collect();
    for &(node, rotation) in &posed.rotations {
        if let Some(t) = local.get_mut(node) {
            t.rotation = rotation;
        }
    }
    for &(node, offset) in posed.root.iter().chain(&posed.weapons) {
        if let (Some(t), Some(&(_, at, _))) = (local.get_mut(node), rest.get(node)) {
            t.translation = at + rig.animation_scale * offset;
        }
    }
    (0..rest.len())
        .map(|node| {
            let mut chain = vec![node];
            while let Some(parent) = chain.last().and_then(|&at| rest[at].0) {
                chain.push(parent);
            }
            (chain.iter().rev())
                .fold(Transform::IDENTITY, |above, &at| {
                    above.mul_transform(local[at])
                })
                .translation
        })
        .collect()
}
