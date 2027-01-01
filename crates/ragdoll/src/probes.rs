//! Probes of the ragdolls on bodies made here (no game data): the approved
//! test `ragdoll_physics` runs them all.

use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};

use crate::cut::{Cut, SkinnedMesh, Wound};
use crate::{Frame, Material, Muscles, Node, Skeleton, Template, Vertex, World, humanoid};

/// One probe: what it checks, what it measured, whether it passed.
#[derive(Debug, Clone)]
pub struct Probe {
    pub name: &'static str,
    pub expect: &'static str,
    pub measured: String,
    pub pass: bool,
}

const STEP: f32 = 1.0 / 120.0;

/// A standing stick figure with KOTOR's humanoid node names (metres, facing
/// +Y, +X its right).
fn figure() -> Vec<Node> {
    let nodes: [(&str, Option<usize>, [f32; 3]); 17] = [
        ("pelvis_g", None, [0.0, 0.0, 1.0]),
        ("lthigh_g", Some(0), [-0.1, 0.0, 0.95]),
        ("lshin_g", Some(1), [-0.1, 0.0, 0.5]),
        ("lfoot_g", Some(2), [-0.1, 0.0, 0.08]),
        ("rthigh_g", Some(0), [0.1, 0.0, 0.95]),
        ("rshin_g", Some(4), [0.1, 0.0, 0.5]),
        ("rfoot_g", Some(5), [0.1, 0.0, 0.08]),
        ("torso_g", Some(0), [0.0, 0.0, 1.1]),
        ("torsoupr_g", Some(7), [0.0, 0.0, 1.3]),
        ("neck_g", Some(8), [0.0, 0.0, 1.5]),
        ("head_g", Some(9), [0.0, 0.0, 1.58]),
        ("lbicep_g", Some(8), [-0.2, 0.0, 1.45]),
        ("lforearm_g", Some(11), [-0.48, 0.0, 1.45]),
        ("lhand_g", Some(12), [-0.74, 0.0, 1.45]),
        ("rbicep_g", Some(8), [0.2, 0.0, 1.45]),
        ("rforearm_g", Some(14), [0.48, 0.0, 1.45]),
        ("rhand_g", Some(15), [0.74, 0.0, 1.45]),
    ];
    nodes
        .into_iter()
        .map(|(name, parent, at)| Node {
            name: name.into(),
            parent,
            rest: Frame::new(Vec3::from_array(at), Quat::IDENTITY),
        })
        .collect()
}

/// A walker droid: a body box on two legs of two pieces each, its mesh
/// rigid on its nodes.
fn droid() -> (Vec<Node>, Vec<Vertex>) {
    let nodes: [(&str, Option<usize>, [f32; 3]); 5] = [
        ("body", None, [0.0, 0.0, 1.0]),
        ("lthigh", Some(0), [-0.25, 0.0, 0.9]),
        ("lshin", Some(1), [-0.25, 0.0, 0.45]),
        ("rthigh", Some(0), [0.25, 0.0, 0.9]),
        ("rshin", Some(3), [0.25, 0.0, 0.45]),
    ];
    let boxes: [(usize, [f32; 3], [f32; 3]); 5] = [
        (0, [-0.3, -0.25, 0.95], [0.3, 0.25, 1.4]),
        (1, [-0.3, -0.05, 0.5], [-0.2, 0.05, 0.9]),
        (2, [-0.3, -0.08, 0.0], [-0.2, 0.12, 0.45]),
        (3, [0.2, -0.05, 0.5], [0.3, 0.05, 0.9]),
        (4, [0.2, -0.08, 0.0], [0.3, 0.12, 0.45]),
    ];
    let mut skin = Vec::new();
    for (node, min, max) in boxes {
        // A lattice through each box.
        for i in 0..4 {
            for j in 0..4 {
                for k in 0..4 {
                    let t = Vec3::new(i as f32, j as f32, k as f32) / 3.0;
                    let (min, max) = (Vec3::from_array(min), Vec3::from_array(max));
                    skin.push(Vertex::rigid(min + (max - min) * t, node));
                }
            }
        }
    }
    let nodes = nodes
        .into_iter()
        .map(|(name, parent, at)| Node {
            name: name.into(),
            parent,
            rest: Frame::new(Vec3::from_array(at), Quat::IDENTITY),
        })
        .collect();
    (nodes, skin)
}

/// A defense turret like Kashyyyk's Czerka ones: a root node with no mesh
/// of its own, four small plates on it, a heavy base and a heavy top, and a
/// thin barrel on the top. Its mesh is rigid on its nodes.
fn turret() -> (Vec<Node>, Vec<Vertex>) {
    let nodes: [(&str, Option<usize>, [f32; 3]); 8] = [
        ("root", None, [0.0, 0.0, 0.0]),
        ("plate1", Some(0), [0.0, -0.35, 0.2]),
        ("plate2", Some(0), [0.0, 0.35, 0.2]),
        ("plate3", Some(0), [0.35, 0.0, 0.2]),
        ("plate4", Some(0), [-0.35, 0.0, 0.2]),
        ("base", Some(0), [0.02, 0.01, 0.0]),
        ("top", Some(5), [0.02, 0.0, 0.54]),
        ("barrel", Some(6), [0.01, 0.69, 0.73]),
    ];
    let boxes: [(usize, [f32; 3], [f32; 3]); 7] = [
        (1, [-0.2, -0.55, 0.15], [0.2, -0.35, 0.25]),
        (2, [-0.2, 0.35, 0.15], [0.2, 0.55, 0.25]),
        (3, [0.35, -0.2, 0.15], [0.55, 0.2, 0.25]),
        (4, [-0.55, -0.2, 0.15], [-0.35, 0.2, 0.25]),
        (5, [-0.57, -0.58, 0.19], [0.61, 0.6, 0.56]),
        (6, [-0.78, -0.08, 0.55], [0.82, 0.42, 1.04]),
        (7, [-0.03, 0.32, 0.69], [0.05, 1.06, 0.77]),
    ];
    let mut skin = Vec::new();
    for (node, min, max) in boxes {
        let (min, max) = (Vec3::from_array(min), Vec3::from_array(max));
        for i in 0..4 {
            for j in 0..4 {
                for k in 0..4 {
                    let t = Vec3::new(i as f32, j as f32, k as f32) / 3.0;
                    skin.push(Vertex::rigid(min + (max - min) * t, node));
                }
            }
        }
    }
    let nodes = nodes
        .into_iter()
        .map(|(name, parent, at)| Node {
            name: name.into(),
            parent,
            rest: Frame::new(Vec3::from_array(at), Quat::IDENTITY),
        })
        .collect();
    (nodes, skin)
}

/// A world with a floor at z 0.
fn floored() -> World {
    let mut world = World::new();
    let s = 20.0;
    let [a, b, c, d] = [[-s, -s], [s, -s], [s, s], [-s, s]].map(|[x, y]| Vec3::new(x, y, 0.0));
    world.add_faces([(0, [a, b, c]), (0, [a, c, d])]);
    world
}

fn rest_places(template: &Template) -> Vec<Frame> {
    template.parts.iter().map(|part| part.rest).collect()
}

fn part(template: &Template, name: &str) -> usize {
    template
        .parts
        .iter()
        .position(|p| p.name == name)
        .expect("the humanoid plan has the part")
}

/// Runs `world` for `seconds`, driving `id` to `targets` with `muscles`
/// when given.
fn run(world: &mut World, (id, seconds): (crate::Id, f32), drive: Option<(&[Frame], Muscles)>) {
    let steps = (seconds / STEP).round() as u32;
    for step in 0..steps {
        if let Some((targets, muscles)) = drive {
            world.drive(id, targets, muscles, f64::from(step) * f64::from(STEP));
        }
        world.step(STEP);
    }
}

/// Every probe, in order.
pub fn all() -> Vec<Probe> {
    let nodes = figure();
    let skeleton = Skeleton {
        nodes: &nodes,
        skin: &[],
    };
    let template = Arc::new(Template::fit(&humanoid::PLAN, &skeleton).expect("the figure fits"));
    let places = rest_places(&template);
    let mut probes = Vec::new();

    // A knee kicked forward or back bends back only; an elbow, forward only.
    for (name, part_name, push, toward, expect) in [
        (
            "knee",
            "shin left",
            Vec3::Y,
            -1.0,
            "a shin kicked forward or back folds behind the thigh",
        ),
        (
            "elbow",
            "forearm right",
            Vec3::NEG_Y,
            1.0,
            "a forearm pushed back or forward folds in front",
        ),
    ] {
        let mut folds = Vec::new();
        for sign in [1.0, -1.0] {
            let mut world = floored();
            let id = world.spawn(template.clone(), &places, Vec3::ZERO, false);
            let child = part(&template, part_name);
            let parent = template.parts[child]
                .parent
                .expect("a limb hangs on a part");
            let solid = template.parts[child].solid;
            let point = places[child].point(solid.centre() + solid.axis() * 0.15);
            world.strike(id, child, push * sign * 6.0, point);
            run(&mut world, (id, 0.25), None);
            let now = world.places(id).expect("the ragdoll is there");
            let bone = solid.axis();
            let local = now[parent].rotation.inverse() * (now[child].rotation * bone);
            folds.push(local.y * toward);
        }
        probes.push(Probe {
            name,
            expect,
            measured: format!("{folds:.2?} (each ≥ 0)"),
            pass: folds.iter().all(|&f| f >= -0.02),
        });
    }

    // Held to its own standing pose, a body stands.
    let mut world = floored();
    let id = world.spawn(template.clone(), &places, Vec3::ZERO, false);
    let held = Muscles {
        hold: 1.0,
        tone: 1.0,
    };
    run(&mut world, (id, 2.0), Some((&places, held)));
    let now = world.places(id).expect("the ragdoll is there");
    let (pelvis, head) = (
        now[0].translation.z,
        now[part(&template, "head")].translation.z,
    );
    probes.push(Probe {
        name: "stands",
        expect: "held to its standing pose for 2 s, the pelvis stays within 10 cm of its height and the head above 1.4 m",
        measured: format!("pelvis {pelvis:.2} m, head {head:.2} m"),
        pass: (pelvis - 1.0).abs() < 0.1 && head > 1.4,
    });

    // Let go with a push, a body falls, comes to rest and sleeps.
    let mut world = floored();
    let id = world.spawn(template.clone(), &places, Vec3::new(0.0, 2.0, 0.0), false);
    let mut slept = None;
    for step in 0..(5.0 / STEP) as u32 {
        world.step(STEP);
        if slept.is_none() && world.resting(id) {
            slept = Some(step as f32 * STEP);
        }
    }
    let now = world.places(id).expect("the ragdoll is there");
    let pelvis = now[0].translation.z;
    probes.push(Probe {
        name: "rests",
        expect: "a limp body pushed over lies down (pelvis under 0.35 m) and sleeps within 3.5 s",
        measured: format!("pelvis {pelvis:.2} m, asleep after {slept:?} s"),
        pass: pelvis < 0.35 && slept.is_some_and(|s| s < 3.5),
    });

    // Driven in the air, a body falls as gravity says: the drives shape it
    // but never hold it up.
    let mut world = World::new();
    let high: Vec<Frame> = places
        .iter()
        .map(|p| Frame::new(p.translation + Vec3::Z * 10.0, p.rotation))
        .collect();
    let id = world.spawn(template.clone(), &high, Vec3::ZERO, false);
    run(&mut world, (id, 0.5), Some((&high, held)));
    let now = world.places(id).expect("the ragdoll is there");
    let fell = high[0].translation.z - now[0].translation.z;
    let free = 0.5 * 9.81 * 0.5 * 0.5;
    probes.push(Probe {
        name: "unheld",
        expect: "held at full strength to a pose 10 m up, a body still falls freely: 0.5 s drops it ½gt² (1.23 m) within 5%",
        measured: format!("fell {fell:.3} m"),
        pass: (fell - free).abs() < free * 0.05,
    });

    // A droid fitted without a plan is few, stiff parts; it falls over
    // whole and rests.
    let (nodes, skin) = droid();
    let skeleton = Skeleton {
        nodes: &nodes,
        skin: &skin,
    };
    let fitted = Template::auto(&skeleton, Material::Metal);
    let measured = match &fitted {
        Ok(droid) => {
            let template = Arc::new(droid.clone());
            let places = rest_places(&template);
            let mut world = floored();
            let id = world.spawn(template.clone(), &places, Vec3::new(1.5, 0.0, 0.0), false);
            run(&mut world, (id, 5.0), None);
            let now = world.places(id).expect("the ragdoll is there");
            // How far each leg bent from the body against how it stood.
            let bent = template
                .parts
                .iter()
                .enumerate()
                .skip(1)
                .map(|(i, p)| {
                    let parent = p.parent.unwrap_or(0);
                    let was = places[parent].rotation.inverse() * places[i].rotation;
                    let is = now[parent].rotation.inverse() * now[i].rotation;
                    was.angle_between(is).to_degrees()
                })
                .fold(0.0, f32::max);
            Some((template.parts.len(), droid.mass, bent, world.resting(id)))
        }
        Err(_) => None,
    };
    probes.push(Probe {
        name: "droid",
        expect: "a metal walker fitted from its mesh alone has its 5 pieces as parts, weighs more than a person, and toppled, no joint bends past 20° and it rests within 5 s",
        measured: measured.map_or("not fitted".into(), |(parts, mass, bent, rests)| {
            format!("{parts} parts, {mass:.0} kg, worst bend {bent:.1}°, rests {rests}")
        }),
        pass: measured.is_some_and(|(parts, mass, bent, rests)| {
            parts == 5 && mass > humanoid::MASS && bent < 20.0 && rests
        }),
    });

    // A metal turret is fitted without a plan. Its light plates hang on its
    // heavy base, and its root node carries no mesh. Pushed over, it falls
    // and sleeps.
    let (nodes, skin) = turret();
    let skeleton = Skeleton {
        nodes: &nodes,
        skin: &skin,
    };
    let measured = Template::auto(&skeleton, Material::Metal)
        .ok()
        .map(|turret| {
            let template = Arc::new(turret);
            let places = rest_places(&template);
            let mut world = floored();
            let id = world.spawn(template.clone(), &places, Vec3::new(1.5, 0.0, 0.0), false);
            let mut slept = None;
            for step in 0..(8.0 / STEP) as u32 {
                world.step(STEP);
                if slept.is_none() && world.resting(id) {
                    slept = Some(step as f32 * STEP);
                }
            }
            (template.parts.len(), slept)
        });
    probes.push(Probe {
        name: "turret",
        expect: "a metal turret fitted from its mesh alone has its 7 pieces as parts, and pushed over, it sleeps within 8 s",
        measured: measured.map_or("not fitted".into(), |(parts, slept)| {
            format!("{parts} parts, asleep after {slept:?} s")
        }),
        pass: measured.is_some_and(|(parts, slept)| parts == 7 && slept.is_some_and(|s| s < 8.0)),
    });

    probes.push(walled(&template, &places));
    probes.push(beside_corpse(&template, &places));
    probes.push(sever(&template, &places));
    probes.push(cut());
    probes.push(planar_slice_probe());
    probes.push(dual_half_ragdoll_probe(&template, &places));
    probes.push(low_cut());
    probes.push(still_asleep());
    probes
}

/// Where the probes' wall stands (x, metres): a single face, as a KOTOR
/// room's drawn wall is, through the standing figure's right forearm.
const WALL_X: f32 = 0.4;

/// A figure dying with its right arm through a wall (a face from the
/// floor up, facing the figure), as a creature killed against one is: it
/// falls on its side of the wall, no part of it left behind the wall. Let
/// go at once, and held for a second to its pose (the arm through the
/// wall) before it goes limp, as a death animation holds it.
fn walled(template: &Arc<Template>, places: &[Frame]) -> Probe {
    let behind = |held: bool| -> Vec<&'static str> {
        let mut world = floored();
        let s = 20.0;
        let [a, b, c, d] =
            [[-s, 0.0], [s, 0.0], [s, 3.0], [-s, 3.0]].map(|[y, z]| Vec3::new(WALL_X, y, z));
        world.add_faces([(1, [a, c, b]), (1, [a, d, c])]);
        let id = world.spawn(template.clone(), places, Vec3::ZERO, false);
        if held {
            let full = Muscles {
                hold: 1.0,
                tone: 1.0,
            };
            run(&mut world, (id, 1.0), Some((places, full)));
        }
        run(&mut world, (id, 3.0), None);
        let now = world.places(id).expect("the ragdoll is there");
        template
            .parts
            .iter()
            .zip(&now)
            .filter(|(part, place)| place.point(part.solid.centre()).x > WALL_X)
            .map(|(part, _)| part.name)
            .collect()
    };
    let (limp, held) = (behind(false), behind(true));
    Probe {
        name: "wall",
        expect: "a figure whose arm stands through a wall falls on the wall's near side, let go at once or held to its pose for a second, no part's middle behind it",
        measured: format!("behind the wall: let go {limp:?}, held {held:?}"),
        pass: limp.is_empty() && held.is_empty(),
    }
}

/// The game's muscle curve (`game::ragdolls::muscles`) `since_ms` into a
/// death clip `length_ms` long.
fn dying(since_ms: f64, length_ms: f64) -> Muscles {
    let t = (since_ms / length_ms) as f32;
    let ease = |from: f32, to: f32| {
        let x = ((t - from) / (to - from)).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let tone = if t < 1.0 {
        1.0 - 0.7 * ease(0.45, 1.0)
    } else {
        0.3 * (1.0 - ((since_ms - length_ms) / 700.0) as f32).max(0.0)
    };
    Muscles {
        hold: 0.85 * (1.0 - ease(0.0, 0.6)),
        tone,
    }
}

/// A figure dies standing 0.3 m beside a corpse asleep on the floor,
/// touching it. It is pushed at 0.4 m/s and driven toward its standing pose
/// by the game's muscle curve over a death clip of 1 s. A body that falls
/// asleep wakes no other body, so the dying figure must not be put to sleep
/// with the corpse while its muscles still hold it up.
fn beside_corpse(template: &Arc<Template>, places: &[Frame]) -> Probe {
    let mut world = floored();
    let lying: Vec<Frame> = places
        .iter()
        .map(|place| {
            let turn = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
            Frame::new(
                turn * place.translation + Vec3::new(0.0, 1.0, 0.25),
                turn * place.rotation,
            )
        })
        .collect();
    let corpse = world.spawn(template.clone(), &lying, Vec3::ZERO, false);
    for _ in 0..(10.0 / STEP) as u32 {
        if world.resting(corpse) {
            break;
        }
        world.step(STEP);
    }
    let standing: Vec<Frame> = places
        .iter()
        .map(|place| Frame::new(place.translation + Vec3::new(0.3, 1.0, 0.2), place.rotation))
        .collect();
    let id = world.spawn(
        template.clone(),
        &standing,
        Vec3::new(-0.4, 0.0, 0.0),
        false,
    );
    let mut slept = None;
    for step in 0..(12.0 / STEP) as u32 {
        let seconds = f64::from(step) * f64::from(STEP);
        world.drive(id, &standing, dying(seconds * 1000.0, 1000.0), seconds);
        world.step(STEP);
        if slept.is_none() && world.resting(id) {
            slept = Some(step as f32 * STEP);
        }
    }
    let now = world.places(id).expect("the ragdoll is there");
    let head = now[part(template, "head")].translation.z;
    Probe {
        name: "beside corpse",
        expect: "a figure dying beside a sleeping corpse, its muscles letting go over a 1 s death clip, lies down by 12 s (head under 0.8 m)",
        measured: format!("head {head:.2} m, asleep after {slept:?} s"),
        pass: head < 0.8,
    }
}

/// Arms cut off standing bodies, thrown a little differently each time,
/// leave their shoulders whole (their elbows hold) while the bodies fall
/// and rest; a part already cut, one hanging from it, or the root, is not
/// cut.
fn sever(template: &Arc<Template>, places: &[Frame]) -> Probe {
    let (chest, arm, forearm) = (
        part(template, "chest"),
        part(template, "upper arm left"),
        part(template, "forearm left"),
    );
    // Where the shoulder is on the chest, and the elbow on the arm.
    let shoulder = places[chest].inverse().point(places[arm].translation);
    let elbow = places[arm].inverse().point(places[forearm].translation);
    let (mut refused, mut gap, mut held, mut slowest) = (true, f32::MAX, 0.0f32, Some(0.0f32));
    for throw in 0..THROWS {
        let mut world = floored();
        let id = world.spawn(template.clone(), places, Vec3::ZERO, false);
        let side = throw as f32 * 0.02;
        let blow = (
            Vec3::new(-6.0 - side, side, 6.0),
            places[arm].translation,
            Vec3::ZERO,
        );
        let cut = world.sever(id, arm, blow, 0.05);
        refused &= cut
            && !(world.sever(id, arm, blow, 0.0)
                || world.sever(id, forearm, blow, 0.0)
                || world.sever(id, 0, blow, 0.0));
        let mut slept = None;
        for step in 0..(REST_WITHIN / STEP) as u32 {
            world.step(STEP);
            if slept.is_none() && world.resting(id) {
                slept = Some(step as f32 * STEP);
            }
        }
        let now = world.places(id).expect("the ragdoll is there");
        gap = gap.min(now[chest].point(shoulder).distance(now[arm].translation));
        held = held.max(now[arm].point(elbow).distance(now[forearm].translation));
        slowest = slowest.zip(slept).map(|(a, b)| a.max(b));
    }
    Probe {
        name: "sever",
        expect: "arms cut off and thrown 12 ways each land over 0.5 m from the shoulder with the elbow within 3 cm, every body rests within 5 s, and a second cut (of it, its forearm or the root) is refused",
        measured: format!(
            "refused {refused}, nearest shoulder gap {gap:.2} m, worst elbow {held:.3} m, slowest rest {slowest:?} s"
        ),
        pass: refused && gap > 0.5 && held < 0.03 && slowest.is_some(),
    }
}

/// How many throws `sever` tries, and how soon each body must rest (s).
const THROWS: u32 = 12;
const REST_WITHIN: f32 = 5.0;

/// A tube along +X skinned to two bones (slot 0 the body's below x 0.5,
/// slot 1 the limb's above, blended at 0.5), open at both ends: `RINGS`
/// rings of `SIDES` corners, its triangles facing out.
fn tube() -> SkinnedMesh {
    const RINGS: u32 = 5;
    const SIDES: u32 = 8;
    let mut mesh = SkinnedMesh::default();
    for ring in 0..RINGS {
        let x = ring as f32 / (RINGS - 1) as f32;
        let limb = ((x - 0.25) * 2.0).clamp(0.0, 1.0);
        for side in 0..SIDES {
            let turn = side as f32 / SIDES as f32 * std::f32::consts::TAU;
            let (y, z) = (turn.cos() * 0.1, turn.sin() * 0.1);
            mesh.positions.push([x, y, z]);
            mesh.normals.push([0.0, y * 10.0, z * 10.0]);
            mesh.uvs.push([0.0, 0.0]);
            mesh.joints.push([0, 1, 0, 0]);
            mesh.weights.push([1.0 - limb, limb, 0.0, 0.0]);
        }
    }
    for ring in 0..RINGS - 1 {
        for side in 0..SIDES {
            let corner = |r: u32, s: u32| r * SIDES + s % SIDES;
            let (a, b) = (corner(ring, side), corner(ring, side + 1));
            let (c, d) = (corner(ring + 1, side), corner(ring + 1, side + 1));
            mesh.indices.extend([a, b, d, a, d, c]);
        }
    }
    mesh
}

/// Two squares meeting at one corner (the origin), on one bone: two holes
/// pinched through a vertex, as a cut can leave them.
fn bow_tie() -> SkinnedMesh {
    let corners: [[f32; 3]; 7] = [
        [0.0, 0.0, 0.0],
        [0.1, 0.0, 0.0],
        [0.1, 0.1, 0.0],
        [0.0, 0.1, 0.0],
        [-0.1, 0.0, 0.0],
        [-0.1, -0.1, 0.0],
        [0.0, -0.1, 0.0],
    ];
    SkinnedMesh {
        positions: corners.to_vec(),
        normals: vec![[0.0, 0.0, 1.0]; 7],
        uvs: vec![[0.0, 0.0]; 7],
        joints: vec![[0; 4]; 7],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; 7],
        indices: vec![0, 1, 2, 0, 2, 3, 0, 4, 5, 0, 5, 6],
    }
}

/// A skinned tube cut at its joint: every triangle on one side, neither
/// side skinned to the other's bone (what stretches a cut), and the cut
/// closed on each side by one cap of the ring's 8 triangles facing out of
/// it; the tube's own open ends, away from the joint, left open.
fn cut() -> Probe {
    let whole = tube();
    let limb = |slot: u16| slot == 1;
    let (stays, goes) = whole.cut(&Cut {
        limb: &limb,
        stump: 0,
        root: 1,
    });
    let triangles = |mesh: &SkinnedMesh| mesh.indices.len() / 3;
    let on = |mesh: &SkinnedMesh, slot: u16| {
        mesh.joints
            .iter()
            .zip(&mesh.weights)
            .any(|(j, w)| (0..4).any(|i| j[i] == slot && w[i] > 0.0))
    };
    let wound = |slot| Wound {
        at: [0.5, 0.0, 0.0],
        within: 0.2,
        slot,
    };
    let (stump, end) = (stays.caps(&wound(0)), goes.caps(&wound(1)));
    // Which way a cap faces, along the tube.
    let facing = |cap: &SkinnedMesh| cap.normals.first().map_or(0.0, |n| n[0]);
    let (kept, gone) = (triangles(&stays), triangles(&goes));
    let crossed = on(&stays, 1) || on(&goes, 0);
    let (stump_caps, end_caps) = (triangles(&stump), triangles(&end));
    let (stump_faces, end_faces) = (facing(&stump), facing(&end));
    // Where the limb meets the body, had no node above the cut a slot.
    let blended = whole.blended(&limb);
    // Two holes through one corner: both capped.
    let pinched = triangles(&bow_tie().caps(&Wound {
        at: [0.0, 0.0, 0.0],
        within: 0.2,
        slot: 0,
    }));
    Probe {
        name: "cut",
        expect: "a two-bone tube of 64 triangles cut at its joint: 32 stay and 32 go, neither side skinned to the other's bone, each side's cut closed by 8 triangles facing out of it (+X on the stump, −X on the limb), the limb's skin blends into the body's bone, and two holes pinched through one corner are both capped (8 triangles)",
        measured: format!(
            "{kept} stay, {gone} go, crossed {crossed}, caps {stump_caps} facing {stump_faces:.2} and {end_caps} facing {end_faces:.2}, blends into {blended:?}, pinched caps {pinched}"
        ),
        pass: kept + gone == triangles(&whole)
            && kept == 32
            && !crossed
            && stump_caps == 8
            && end_caps == 8
            && stump_faces > 0.9
            && end_faces < -0.9
            && blended == Some(0)
            && pinched == 8,
    }
}

/// Planar slicing of a bent skinned tube at a 45° diagonal angle: verifies
/// watertight caps with non-zero inset rim gradient (no flat glowing disc),
/// exact `t = 0` un-skinning round-trip accuracy (< 1e-4 m), opposite cap
/// normals, and band-clipped exterior scorch collars on both halves.
fn planar_slice_probe() -> Probe {
    let base = tube();
    let mesh = crate::slice::MeshData {
        positions: base.positions,
        normals: base.normals,
        uvs: base.uvs,
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints: base.joints,
        weights: base.weights,
        indices: base.indices,
    };
    let m0 = glam::Mat4::IDENTITY;
    let m1 = glam::Mat4::from_translation(Vec3::new(0.5, 0.0, 0.0))
        * glam::Mat4::from_rotation_z(0.45)
        * glam::Mat4::from_translation(Vec3::new(-0.5, 0.0, 0.0));
    let mats = [m0, m1];
    let plane = crate::slice::SlicePlane::new(
        Vec3::new(0.48, 0.0, 0.0),
        Vec3::new(1.0, 0.4, 0.25).normalize(),
    );
    let out = crate::slice::slice_mesh(
        &mesh,
        &crate::slice::SliceArgs {
            plane,
            skin_matrices: &mats,
            slot_side: &|slot| match slot {
                0 => Some(crate::slice::Side::Neg),
                _ => Some(crate::slice::Side::Pos),
            },
            slot_positions: &[],
            kin: &crate::slice::Kin::NONE,
            slot_neg_island: &[],
            slot_pos_island: &[],
            fallback_slot: (0, 1),
            open_sheet: false,
            open_verts: None,
            allow_pos_slots: None,
            cut_seed: 0.37,
            collar_width: 0.025,
        },
    );
    let has_interior_rim = out.neg_cap.colors.iter().any(|c| c[0] >= 0.9)
        && out.neg_cap.colors.iter().any(|c| c[0] <= 0.05);
    // Round-trip: skinning every Neg cap vertex with its blended skin matrix
    // must land at the height above `plane` that the cap gave it (its colour's
    // blue), within 1e-4 m. Seam vertices lie on the plane, so the cap closes
    // the cut without cracks. The rest rise by at most the lip and the relief.
    let (mut max_err, mut seam_err, mut highest) = (0.0f32, 0.0f32, 0.0f32);
    for ((&p, (&j, &w)), c) in out
        .neg_cap
        .positions
        .iter()
        .zip(out.neg_cap.joints.iter().zip(&out.neg_cap.weights))
        .zip(&out.neg_cap.colors)
    {
        let mut m = glam::Mat4::ZERO;
        for k in 0..4 {
            if w[k] > 0.0 {
                m += mats[usize::from(j[k])] * w[k];
            }
        }
        let height = plane.signed_distance(m.transform_point3(Vec3::from_array(p)));
        max_err = max_err.max((height - c[2]).abs());
        highest = highest.max(height.abs());
        if c[0] < crate::slice::CAP_SEAM_RIM_DIST {
            seam_err = seam_err.max(height.abs());
        }
    }
    let max_height = crate::slice::CAP_DOME_M + crate::slice::CAP_RELIEF_M + 1.0e-4;
    let neg_tris = out.neg.indices.len() / 3;
    let pos_tris = out.pos.indices.len() / 3;
    let cap_tris = out.neg_cap.indices.len() / 3;
    let collar_tris = out.neg_collar.indices.len() / 3 + out.pos_collar.indices.len() / 3;
    Probe {
        name: "planar_slice",
        expect: "a 45° planar slice of a bent skinned tube splits both halves cleanly, builds inset-ring caps with rim-to-core gradient (0 and 1), un-skins each cap vertex to its height above the plane within 1e-4 m, keeps the seam on the plane within 1e-4 m and the rest within the lip and relief, and emits exterior scorch collars",
        measured: format!(
            "straddled={}, neg={neg_tris}, pos={pos_tris}, cap={cap_tris}, collar={collar_tris}, rim_grad={has_interior_rim}, max_err={max_err:.6}, seam_err={seam_err:.6}, highest={highest:.4}",
            out.straddled
        ),
        pass: out.straddled
            && neg_tris > 0
            && pos_tris > 0
            && cap_tris >= 8
            && collar_tris > 0
            && has_interior_rim
            && max_err < 1.0e-4
            && seam_err < 1.0e-4
            && highest <= max_height,
    }
}

/// A cut of one arm alone close to the shoulder. The plane is so oblique that
/// it leaves the arm on one side and runs into the shoulder. The line of the
/// cut has to be smooth there, and the closed ends have to meet it. The plane
/// that `plane_through_limb` finds has to give flat ends. `all` does not hold
/// this probe. `kjk sim probes "dressed bodies"` runs it.
pub fn limb_cut() -> Probe {
    use crate::slice::{
        Kin, LimbBone, MeshData, Side, SliceArgs, SlicePlane, limb_edges, plane_through_limb,
        slice_mesh,
    };

    const AROUND: usize = 24;
    const ALONG: usize = 51;
    const RADIUS: f32 = 0.06;
    const ENDS: [f32; 2] = [-0.2, 0.3];
    let mut mesh = MeshData::default();
    for ring in 0..ALONG {
        for spoke in 0..AROUND {
            let turn = spoke as f32 / AROUND as f32 * std::f32::consts::TAU;
            // The rings are not straight, as in a real body. The line of the cut
            // then never runs along the edges of the mesh.
            let is_end = ring == 0 || ring + 1 == ALONG;
            let wave = if is_end {
                0.0
            } else {
                0.004 * (turn * 3.0 + ring as f32).sin()
            };
            let along = ring as f32 / (ALONG - 1) as f32;
            let x = ENDS[0] + (ENDS[1] - ENDS[0]) * along + wave;
            let share = ((x + 0.02 * turn.cos() + 0.07) / 0.14).clamp(0.0, 1.0);
            let share = share * share * (3.0 - 2.0 * share);
            (mesh.positions).push([x, RADIUS * turn.cos(), RADIUS * turn.sin()]);
            mesh.normals.push([0.0, turn.cos(), turn.sin()]);
            mesh.uvs.push([along, turn]);
            mesh.joints.push([0, 1, 0, 0]);
            mesh.weights.push([1.0 - share, share, 0.0, 0.0]);
        }
    }
    let at = |ring: usize, spoke: usize| (ring * AROUND + spoke % AROUND) as u32;
    for ring in 0..ALONG - 1 {
        for spoke in 0..AROUND {
            let [a, b] = [at(ring, spoke), at(ring, spoke + 1)];
            let [c, d] = [at(ring + 1, spoke), at(ring + 1, spoke + 1)];
            mesh.indices.extend([a, b, d, a, d, c]);
        }
    }
    let still = [glam::Mat4::IDENTITY; 2];
    let limb = [false, true];
    let cut = |plane: SlicePlane| {
        slice_mesh(
            &mesh,
            &SliceArgs {
                plane,
                skin_matrices: &still,
                slot_side: &|slot| match slot {
                    0 => Some(Side::Neg),
                    _ => None,
                },
                slot_positions: &[Vec3::new(-0.1, 0.0, 0.0), Vec3::new(0.1, 0.0, 0.0)],
                kin: &Kin::NONE,
                slot_neg_island: &[1, 1],
                slot_pos_island: &[0, 1],
                fallback_slot: (0, 1),
                open_sheet: false,
                open_verts: None,
                allow_pos_slots: Some(&limb),
                cut_seed: 0.4,
                collar_width: 0.0,
            },
        )
    };
    let plane = SlicePlane::new(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 1.6, 0.0));
    let out = cut(plane);
    // The open edges that the cut made, and the outer edges of a closed end.
    let rim_of = |positions: &[[f32; 3]], indices: &[u32]| -> Vec<[Vec3; 2]> {
        let mut edges = std::collections::BTreeMap::new();
        for corners in indices.as_chunks::<3>().0 {
            for side in 0..3 {
                let (a, b) = (corners[side], corners[(side + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        (edges.into_iter())
            .filter(|(_, uses)| *uses == 1)
            .map(|((a, b), _)| [a, b].map(|at| Vec3::from_array(positions[at as usize])))
            .filter(|ends| (ends.iter()).all(|at| ENDS.iter().all(|end| (at.x - end).abs() > 1e-4)))
            .collect()
    };
    let mut widest_gap = 0.0f32;
    let mut off_plane = 0.0f32;
    let mut sharpest = 0.0f32;
    let mut edges = 0;
    for (half, cap) in [(&out.neg, &out.neg_cap), (&out.pos, &out.pos_cap)] {
        let rim = rim_of(&half.positions, &half.indices);
        let end = rim_of(&cap.positions, &cap.indices);
        edges += rim.len();
        for &[a, b] in &rim {
            let gap = (end.iter())
                .map(|&[c, d]| {
                    let along = d - c;
                    let part = (a - c).dot(along) / along.length_squared().max(1e-12);
                    a.distance(c + along * part.clamp(0.0, 1.0))
                })
                .fold(f32::INFINITY, f32::min);
            widest_gap = widest_gap.max(gap);
            off_plane = off_plane.max(plane.signed_distance(a).abs());
            // The turn from this edge to the ones that follow it. Very short
            // edges have no clear direction.
            for &[c, d] in &rim {
                let onward = match (c.distance(b) < 1e-5, d.distance(b) < 1e-5) {
                    (true, false) => d - b,
                    (false, true) => c - b,
                    _ => continue,
                };
                let back = onward.distance(a - b) < 1e-5;
                if !back && onward.length() > 2e-3 && a.distance(b) > 2e-3 {
                    sharpest = sharpest.max((b - a).angle_between(onward).to_degrees());
                }
            }
        }
    }
    let bone = LimbBone {
        joint: Vec3::new(-0.07, 0.0, 0.0),
        along: Vec3::X,
        length: 0.3,
    };
    let layers = [limb_edges(&mesh, &still, &limb, None)];
    let clear = plane_through_limb(plane, bone, &layers);
    let flat = cut(clear);
    let bent = [&flat.neg, &flat.pos]
        .into_iter()
        .flat_map(|half| rim_of(&half.positions, &half.indices))
        .map(|[a, _]| clear.signed_distance(a).abs())
        .fold(0.0, f32::max);
    let moved = clear.point.distance(plane.point);
    Probe {
        name: "limb_cut",
        expect: "an oblique cut of one arm next to the shoulder leaves the plane where the shoulder begins, runs on without a turn of more than 60 degrees, and its closed ends meet the open edges within 1 mm. The plane that goes through the arm alone lies at most 12 cm away, and its ends are flat within 1 mm",
        measured: format!(
            "straddled={}, open edges {edges}, farthest from the plane {off_plane:.4} m, widest gap {widest_gap:.5} m, sharpest turn {sharpest:.0} degrees. The plane through the arm alone moved {moved:.3} m, and its ends leave it by {bent:.5} m",
            out.straddled
        ),
        pass: out.straddled
            && edges > 40
            && off_plane > 0.01
            && widest_gap < 1e-3
            && sharpest < 60.0
            && flat.straddled
            && moved < 0.121
            && bent < 1.1e-3,
    }
}

/// A cut of a limb in heavy armor. The cloth of its sleeve is open below the
/// plates, and the plates dip into the cloth. No part of the armor is a closed
/// body, but the armor has to get one closed end over the whole limb. `all`
/// does not hold this probe. `kjk sim probes "dressed bodies"` runs it.
pub fn armor_cut() -> Probe {
    use crate::slice::{Kin, MeshData, SliceArgs, SlicePlane, slice_mesh};

    const RADIUS: f32 = 0.06;
    const LENGTH: f32 = 0.3;
    let mut mesh = MeshData::default();
    // A bent sheet from one angle to another. `dip` says how far its two long
    // edges lie below its middle.
    let mut sheet = |(from, to): (f32, f32), radius: f32, dip: f32| {
        let around = ((to - from) / 7.0).ceil() as usize;
        let along = 30;
        let first = mesh.positions.len();
        for ring in 0..=along {
            for spoke in 0..=around {
                let share = spoke as f32 / around as f32;
                let turn = (from + (to - from) * share).to_radians();
                let radius = radius - dip * (2.0 * share - 1.0).powi(2);
                let x = LENGTH * (ring as f32 / along as f32 - 0.5);
                (mesh.positions).push([x, radius * turn.cos(), radius * turn.sin()]);
                mesh.normals.push([0.0, turn.cos(), turn.sin()]);
                mesh.uvs.push([x, share]);
                mesh.joints.push([0; 4]);
                mesh.weights.push([1.0, 0.0, 0.0, 0.0]);
            }
        }
        let at = |ring: usize, spoke: usize| (first + ring * (around + 1) + spoke) as u32;
        for ring in 0..along {
            for spoke in 0..around {
                let [a, b] = [at(ring, spoke), at(ring, spoke + 1)];
                let [c, d] = [at(ring + 1, spoke), at(ring + 1, spoke + 1)];
                mesh.indices.extend([a, b, d, a, d, c]);
            }
        }
    };
    for (cloth, plate) in [
        ((35.0, 105.0), (-50.0, 48.0)),
        ((150.0, 230.0), (92.0, 166.0)),
        ((262.0, 328.0), (214.0, 280.0)),
    ] {
        sheet(cloth, RADIUS, 0.0);
        sheet(plate, RADIUS + 0.007, 0.012);
    }
    let still = [glam::Mat4::IDENTITY];
    let mut shares = Vec::new();
    for step in 0..60 {
        let tilt = (step % 6) as f32 * 7.0;
        let (turn, tilt) = ((step as f32 * 37.0).to_radians(), tilt.to_radians());
        let normal = Vec3::new(tilt.cos(), tilt.sin() * turn.cos(), tilt.sin() * turn.sin());
        let out = slice_mesh(
            &mesh,
            &SliceArgs {
                plane: SlicePlane::new(Vec3::new(step as f32 * 5e-4, 0.0, 0.0), normal),
                skin_matrices: &still,
                slot_side: &|_| None,
                slot_positions: &[Vec3::ZERO],
                kin: &Kin::NONE,
                slot_neg_island: &[1],
                slot_pos_island: &[1],
                fallback_slot: (0, 0),
                open_sheet: false,
                open_verts: None,
                allow_pos_slots: None,
                cut_seed: 0.4,
                collar_width: 0.0,
            },
        );
        let limb = std::f32::consts::PI * RADIUS * RADIUS / tilt.cos();
        shares.extend([&out.neg_cap, &out.pos_cap].map(|cap| cap.area / limb));
    }
    let least = shares.iter().copied().fold(f32::INFINITY, f32::min);
    let most = shares.iter().copied().fold(0.0, f32::max);
    let gaps = shares.iter().filter(|share| **share < 0.9).count();
    Probe {
        name: "armor_cut",
        expect: "each of 60 planes through a limb in armor of six open sheets gives both halves an end that is 0.9 to 1.3 times as large as the cross-section of the limb",
        measured: format!(
            "the ends are {least:.2} to {most:.2} times as large, and {gaps} of {} are too small",
            shares.len()
        ),
        pass: least > 0.9 && most < 1.3,
    }
}

/// A cut through the hem of a trouser leg. The hem is folded in, and its inner
/// edge lies before the plane on one side of the leg and behind it on the other
/// side. The end has to cover the whole leg. `all` does not hold this probe.
/// `kjk sim probes "dressed bodies"` runs it.
pub fn hem_cut() -> Probe {
    use crate::slice::{Kin, MeshData, SliceArgs, SlicePlane, slice_garment};

    const AROUND: usize = 24;
    const ALONG: usize = 30;
    const RADIUS: f32 = 0.06;
    let mut mesh = MeshData::default();
    // From the knee down the outer side, around the hem, and up the inner side.
    for ring in 0..=2 * ALONG {
        for spoke in 0..AROUND {
            let turn = spoke as f32 / AROUND as f32 * std::f32::consts::TAU;
            let is_inner = ring > ALONG;
            let (x, radius) = if is_inner {
                let up = (ring - ALONG) as f32 / ALONG as f32;
                (0.03 - up * (0.03 + 0.02 * turn.cos()), RADIUS - 0.004)
            } else {
                (0.03 - 0.2 * (1.0 - ring as f32 / ALONG as f32), RADIUS)
            };
            let way = if is_inner { -1.0 } else { 1.0 };
            (mesh.positions).push([x, radius * turn.cos(), radius * turn.sin()]);
            (mesh.normals).push([0.0, way * turn.cos(), way * turn.sin()]);
            mesh.uvs.push([x, turn]);
            mesh.joints.push([0; 4]);
            mesh.weights.push([1.0, 0.0, 0.0, 0.0]);
        }
    }
    let at = |ring: usize, spoke: usize| (ring * AROUND + spoke % AROUND) as u32;
    for ring in 0..2 * ALONG {
        for spoke in 0..AROUND {
            let [a, b] = [at(ring, spoke), at(ring, spoke + 1)];
            let [c, d] = [at(ring + 1, spoke), at(ring + 1, spoke + 1)];
            mesh.indices.extend([a, b, d, a, d, c]);
        }
    }
    let still = [glam::Mat4::IDENTITY];
    let mut shares = Vec::new();
    for step in 0..40 {
        // From above the whole hem to 5 mm before its lowest edge.
        let place = Vec3::new(-0.03 + step as f32 * 1.4e-3, 0.0, 0.0);
        let out = slice_garment(
            &mesh,
            &SliceArgs {
                plane: SlicePlane::new(place, Vec3::X),
                skin_matrices: &still,
                slot_side: &|_| None,
                slot_positions: &[Vec3::ZERO],
                kin: &Kin::NONE,
                slot_neg_island: &[1],
                slot_pos_island: &[1],
                fallback_slot: (0, 0),
                open_sheet: false,
                open_verts: None,
                allow_pos_slots: None,
                cut_seed: 0.4,
                collar_width: 0.0,
            },
        );
        let leg = std::f32::consts::PI * RADIUS * RADIUS;
        shares.extend([&out.neg_cap, &out.pos_cap].map(|cap| cap.area / leg));
    }
    let least = shares.iter().copied().fold(f32::INFINITY, f32::min);
    let most = shares.iter().copied().fold(0.0, f32::max);
    Probe {
        name: "hem_cut",
        expect: "each of 40 planes through and above a folded hem gives both halves an end that is 0.95 to 1.01 times as large as the cross-section of the leg",
        measured: format!("the ends are {least:.2} to {most:.2} times as large"),
        pass: least > 0.95 && most < 1.01,
    }
}

/// A cut through a sleeve that two meshes share. Each mesh has one half of the
/// outline, and they have different bone slots for the same bone. The two edges
/// closed together have to cover the whole arm. `all` does not hold this probe.
/// `kjk sim probes "dressed bodies"` runs it.
pub fn shared_sleeve_cut() -> Probe {
    use crate::slice::{Kin, MeshData, SliceArgs, SlicePlane, close_garments, slice_open_garment};

    const AROUND: u32 = 24;
    const RADIUS: f32 = 0.05;
    // One half of the sleeve, from 10 cm before the plane to 10 cm behind it.
    let half = |first: u32, slot: u16| {
        let mut mesh = MeshData::default();
        for x in [-0.1, 0.1] {
            for spoke in 0..=AROUND / 2 {
                let turn = (first + spoke) as f32 / AROUND as f32 * std::f32::consts::TAU;
                let (up, side) = turn.sin_cos();
                (mesh.positions).push([x, RADIUS * side, RADIUS * up]);
                mesh.normals.push([0.0, side, up]);
                mesh.joints.push([slot, 0, 0, 0]);
                mesh.weights.push([1.0, 0.0, 0.0, 0.0]);
            }
        }
        let row = AROUND / 2 + 1;
        for spoke in 0..AROUND / 2 {
            let [a, b, c, d] = [spoke, spoke + 1, row + spoke, row + spoke + 1];
            mesh.indices.extend([a, b, d, a, d, c]);
        }
        mesh
    };
    let still = [glam::Mat4::IDENTITY; 3];
    let kin = Kin::NONE;
    let args = |count: usize| SliceArgs {
        plane: SlicePlane::new(Vec3::ZERO, Vec3::X),
        skin_matrices: &still[..count],
        slot_side: &|_| None,
        slot_positions: &[Vec3::ZERO; 3][..count],
        kin: &kin,
        slot_neg_island: &[1; 3][..count],
        slot_pos_island: &[1; 3][..count],
        fallback_slot: (0, 0),
        open_sheet: false,
        open_verts: None,
        allow_pos_slots: None,
        cut_seed: 0.4,
        collar_width: 0.0,
    };
    let mut rims = Vec::new();
    for (first, slot) in [(0, 2), (AROUND / 2, 1)] {
        let (_, mut rim) = slice_open_garment(&half(first, slot), &args(3));
        // The arm has one bone.
        rim.rebind(&|own| (own == slot).then_some((0, 1.0)).into_iter().collect());
        rims.push(rim);
    }
    let ends = close_garments(rims, None, &args(1));
    let arm = std::f32::consts::PI * RADIUS * RADIUS;
    let shares = [0, 1].map(|side| ends[side].area / arm);
    let bones = (ends.iter().flat_map(|end| &end.joints)).all(|joints| *joints == [0; 4]);
    Probe {
        name: "shared_sleeve_cut",
        expect: "both ends are 0.95 to 1.01 times as large as the cross-section of the arm, and they move with its bone",
        measured: format!(
            "the ends are {:.2} and {:.2} times as large, with the bone of the arm: {bones}",
            shares[0], shares[1]
        ),
        pass: shares.iter().all(|share| (0.95..1.01).contains(share)) && bones,
    }
}

/// The outline of a sleeve that is open below a plate, because nobody sees the
/// cloth there. The plate is a thin shell with an open inner side, and its ends
/// stay 3 mm short of the cloth. The outline has to follow the outer side of
/// the plate and not a straight line below it. `all` does not hold this probe.
/// `kjk sim probes "dressed bodies"` runs it.
pub fn plate_over_sleeve() -> Probe {
    use crate::outline::Outline;

    const CLOTH: f32 = 0.050;
    const PLATE: [f32; 2] = [0.058, 0.064];
    let mut points: Vec<Vec2> = Vec::new();
    let mut edges: Vec<[usize; 2]> = Vec::new();
    let mut line = |places: &[(f32, f32)]| {
        for (number, &(degrees, far)) in places.iter().enumerate() {
            points.push(Vec2::from_angle(degrees.to_radians()) * far);
            if number > 0 {
                edges.push([points.len() - 2, points.len() - 1]);
            }
        }
    };
    let arc = |from: i32, to: i32, far: f32| -> Vec<(f32, f32)> {
        let steps = (to - from).abs() / 5;
        (0..=steps)
            .map(|step| ((from + step * (to - from).signum() * 5) as f32, far))
            .collect()
    };
    // The cloth is open for 80 degrees, and the plate covers 120 degrees.
    line(&arc(40, 320, CLOTH));
    let mut plate = vec![(-60.0, CLOTH + 0.003)];
    plate.extend(arc(-60, 60, PLATE[1]));
    plate.push((60.0, CLOTH + 0.003));
    line(&plate);
    // The inner side of the plate ends in the middle of it.
    line(&arc(-55, 10, PLATE[0]));
    // A sheet far away from the others encloses nothing.
    line(&[(120.0, 0.12), (130.0, 0.12), (140.0, 0.12)]);
    let found = Outline::of(&edges, &[], &points);
    let place = |number: usize| match points.get(number) {
        Some(at) => *at,
        None => found.added[number - points.len()].0,
    };
    let area = |lp: &Vec<usize>| -> f32 {
        let next = lp.iter().cycle().skip(1);
        (lp.iter().zip(next))
            .map(|(&a, &b)| place(a).perp_dot(place(b)) / 2.0)
            .sum()
    };
    // Both arcs have a corner every 5 degrees.
    let part = |degrees: f32, far: f32| {
        let steps = degrees / 5.0;
        steps * 5f32.to_radians().sin() * far * far / 2.0
    };
    let wanted = part(240.0, CLOTH) + part(120.0, PLATE[1]);
    let areas: Vec<f32> = found.loops.iter().map(area).collect();
    let share = areas.iter().sum::<f32>() / wanted;
    Probe {
        name: "plate_over_sleeve",
        expect: "one outline, 0.995 to 1.005 times as large as the sleeve and the plate over it",
        measured: format!("{} outlines, {share:.3} times as large", areas.len()),
        pass: areas.len() == 1 && (0.995..1.005).contains(&share),
    }
}

/// Diagonal torso bisection on a humanoid ragdoll: splits straddling parts,
/// keeps both halves articulated, reports `separated_pelvis_from_chest`,
/// separates islands cleanly, and sleeps within 8 s without exploding.
fn dual_half_ragdoll_probe(template: &Arc<Template>, places: &[Frame]) -> Probe {
    let mut world = floored();
    let id = world.spawn(template.clone(), places, Vec3::ZERO, false);
    let belly_at = places[1].point(template.parts[1].solid.centre());
    let plane = crate::slice::SlicePlane::new(belly_at, Vec3::new(0.35, 0.0, 0.936).normalize());
    let sliced = world.slice(id, plane, Vec3::Y, Vec3::new(4.0, 0.5, -0.3), 0.01);
    let mut slept = None;
    for step in 1..=(8 * 60) {
        world.step(1.0 / 60.0);
        if world.resting(id) {
            slept = Some(step as f32 / 60.0);
            break;
        }
    }
    let islands = world.island_roots(id).len();
    let ray_ok = world
        .ray_hit(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, -1.0))
        .is_some_and(|(hit, n)| hit.z.abs() < 0.05 && n.z > 0.9);
    let (sep_pc, heavy, pos_isl) = sliced.as_ref().map_or((false, false, 0), |r| {
        (
            r.separated_pelvis_from_chest,
            r.heavy_bisection,
            r.pos_islands,
        )
    });
    Probe {
        name: "dual_half_slice",
        expect: "a diagonal torso slice splits the ragdoll into >=2 islands, detects pelvis/chest separation, bounces rays off the floor, and comes to rest within 8 s",
        measured: format!(
            "sep_pc={sep_pc}, heavy={heavy}, pos_islands={pos_isl}, total_islands={islands}, ray_ok={ray_ok}, slept={slept:?}"
        ),
        pass: sliced.is_some()
            && sep_pc
            && heavy
            && pos_isl >= 1
            && islands >= 2
            && ray_ok
            && slept.is_some_and(|s| s < 8.0),
    }
}

/// How deep (metres) `low_cut` stands its droid in the floor, and the
/// heights above the floor it cuts the droid's shin at.
const LOW_CUTS: [(f32, f32); 6] = [
    (0.0, 0.1),
    (0.0, 0.2),
    (0.05, 0.05),
    (0.1, 0.03),
    (0.1, 0.1),
    (0.15, 0.05),
];

/// The droid sunk `depth` metres into the floor, with its left leg cut
/// `height` metres above the floor and the cut-off end pushed off by
/// `swing`, run on by `then`. Returns the height of the lowest middle of a
/// cut-off body. A settled body is not lifted out of the floor.
fn leg_cut(
    (depth, height): (f32, f32),
    swing: Vec3,
    then: impl Fn(&mut World, crate::Id),
) -> Option<f32> {
    let (nodes, skin) = droid();
    let skeleton = Skeleton {
        nodes: &nodes,
        skin: &skin,
    };
    let template = Arc::new(Template::auto(&skeleton, Material::Metal).ok()?);
    let mask: Vec<bool> = template
        .parts
        .iter()
        .map(|part| ["lthigh", "lshin"].contains(&nodes[part.node].name.as_str()))
        .collect();
    let leg = mask.iter().position(|&cut| cut)?;
    let middles: Vec<Vec3> = template.parts.iter().map(|p| p.solid.centre()).collect();
    let places: Vec<Frame> = rest_places(&template)
        .iter()
        .map(|p| Frame::new(p.translation - Vec3::Z * depth, p.rotation))
        .collect();
    let mut world = floored();
    let id = world.spawn(template, &places, Vec3::ZERO, true);
    let plane = crate::slice::SlicePlane::new(places[leg].translation.with_z(height), Vec3::NEG_Z);
    world.slice_parts(id, plane, Vec3::X, swing, 0.0, Some(&mask))?;
    then(&mut world, id);
    world
        .body_frames(id)?
        .iter()
        .filter(|(_, side, _)| *side == crate::slice::Side::Pos)
        .map(|&(part, _, place)| place.point(middles[part]).z)
        .reduce(f32::min)
}

/// A standing droid's left shin cut close to the floor, on feet that reach
/// into the floor as those of some creature models do. The cut-off end
/// stays on the floor. The solid of a thin end used to start with its
/// middle under the floor, and the end fell out of the level.
fn low_cut() -> Probe {
    let middles =
        LOW_CUTS.map(|cut| leg_cut(cut, Vec3::Y * 5.0, |world, id| run(world, (id, 3.0), None)));
    Probe {
        name: "low_cut",
        expect: "a droid's shin cut 3 to 20 cm above a floor that its feet reach up to 15 cm into leaves its cut-off end within 1 m of the floor after 3 s",
        measured: format!("{middles:.2?} m"),
        pass: middles.iter().all(|z| z.is_some_and(|z| z.abs() < 1.0)),
    }
}

/// Eight times, two dead droids fall over each other, and the second is
/// pushed twice a second for 8 s. No body marked as asleep moves. When one
/// of two touching ragdolls slept, its bodies used to fall without touching
/// the floor, and some fell out of the level.
fn still_asleep() -> Probe {
    let (nodes, skin) = droid();
    let skeleton = Skeleton {
        nodes: &nodes,
        skin: &skin,
    };
    let template = Arc::new(Template::auto(&skeleton, Material::Metal).expect("the droid fits"));
    let places = rest_places(&template);
    let (mut fastest, mut lowest) = (0.0f32, f32::MAX);
    for pair in 0..8 {
        let mut world = floored();
        let beside: Vec<Frame> = places
            .iter()
            .map(|p| Frame::new(p.translation + Vec3::X * 0.8, p.rotation))
            .collect();
        let under = world.spawn(template.clone(), &beside, Vec3::ZERO, false);
        let fall = Vec3::X * (2.0 + 0.25 * pair as f32);
        let over = world.spawn(template.clone(), &places, fall, false);
        for step in 0..(8.0 / STEP) as u32 {
            if step % 60 == 59 {
                let at = world.places(over).expect("the ragdoll is there")[0].translation;
                let side = if step % 120 == 59 { 1.0 } else { -1.0 };
                world.strike(over, 0, Vec3::new(0.0, 150.0 * side, 0.0), at);
            }
            world.step(STEP);
            fastest = fastest.max(world.asleep_speed());
        }
        lowest = [under, over]
            .into_iter()
            .filter_map(|id| world.places(id))
            .flatten()
            .map(|place| place.translation.z)
            .fold(lowest, f32::min);
    }
    Probe {
        name: "still_asleep",
        expect: "while one of two droids that lie on each other is pushed about for 8 s, no body marked as asleep moves faster than 1 cm/s, and no part is more than 0.5 m under the floor",
        measured: format!("fastest sleeping body {fastest:.3} m/s, lowest part {lowest:.2} m"),
        pass: fastest < 0.01 && lowest > -0.5,
    }
}
