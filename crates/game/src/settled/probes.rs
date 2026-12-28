//! A check of a body in clothes on the floor. The body is made here from square
//! tubes, one for each limb. Its clothes cover all of it but the hands, and its
//! boots have thick soles.

use asset_odyssey::model::{MADE, Matrix, NodeIr, SkinIr, matrix};
use character_gen::person::Dressed;
use sim::probe::{Checks, check};

use super::*;

/// How thick the soles of the boots are (metres).
const SOLE: f32 = 0.03;
/// How far a height may be off (metres).
const NEAR: f32 = 0.003;
/// The clip: how long it is and how long each of its poses is shown (seconds).
const LONG_S: f32 = 3.0;
const STEP_S: f32 = 1.0 / 60.0;
/// How far the knees bend in it (degrees).
const BEND: f32 = 25.0;

pub(crate) fn probes() -> Checks {
    vec![("a_body_in_clothes_stands_on_its_boots", stands())]
}

/// A limb as a square tube: where it starts and ends, half its side, and the
/// bone that moves it.
type Tube = (Vec3, Vec3, f32, usize);

/// The bones of a person with their places in the space of the model.
struct Bones(Vec<(String, Option<usize>, Vec3)>);

impl Bones {
    fn add(&mut self, name: &str, above: usize, at: Vec3) -> usize {
        self.0.push((name.into(), Some(above), at));
        self.0.len() - 1
    }

    fn nodes(&self) -> Vec<NodeIr> {
        (self.0.iter())
            .map(|(name, parent, at)| NodeIr {
                name: name.clone(),
                parent: *parent,
                translation: (*at - parent.map_or(Vec3::ZERO, |above| self.0[above].2)).to_array(),
                rotation: Quat::IDENTITY.to_array(),
                world: still(*at),
                animated: true,
            })
            .collect()
    }

    /// The limbs `tubes` as one mesh on the node `node`.
    fn mesh(&self, node: usize, tubes: &[Tube]) -> MeshIr {
        const RINGS: u32 = 6;
        let mut mesh = crate::remade::probes::strip(node, [0, 0], 2);
        let mut skin = SkinIr {
            joints: tubes.iter().map(|tube| tube.3).collect(),
            inverse_binds: tubes.iter().map(|tube| still(-self.0[tube.3].2)).collect(),
            rest_inverse_binds: Vec::new(),
            vertex_joints: Vec::new(),
            vertex_weights: Vec::new(),
        };
        skin.rest_inverse_binds.clone_from(&skin.inverse_binds);
        (mesh.positions, mesh.normals, mesh.indices) = (Vec::new(), Vec::new(), Vec::new());
        for (slot, &(from, to, half, _)) in tubes.iter().enumerate() {
            let first = mesh.positions.len() as u32;
            let way = (to - from).normalize();
            let side = way.cross(Vec3::X).try_normalize().unwrap_or(Vec3::Y);
            let across = side.cross(way);
            for ring in 0..RINGS {
                let middle = from.lerp(to, ring as f32 / (RINGS - 1) as f32);
                for corner in 0..8 {
                    let (sin, cos) = (corner as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    let out = (across * cos + side * sin) / sin.abs().max(cos.abs());
                    mesh.positions.push((middle + out * half).to_array());
                    mesh.normals.push(out.normalize().to_array());
                    skin.vertex_joints.push([slot as u16, 0, 0, 0]);
                    skin.vertex_weights.push([1.0, 0.0, 0.0, 0.0]);
                }
            }
            for ring in 0..RINGS - 1 {
                for corner in 0..8 {
                    let next = (corner + 1) % 8;
                    let [a, b] = [corner, next].map(|at| first + ring * 8 + at);
                    mesh.indices.extend([a, b, a + 8, a + 8, b, b + 8]);
                }
            }
        }
        mesh.uv1 = vec![[0.0; 2]; mesh.positions.len()];
        mesh.skin = Some(skin);
        mesh
    }
}

/// The matrix of a place without a turn.
fn still(at: Vec3) -> Matrix {
    matrix(at.to_array(), Quat::IDENTITY.to_array())
}

/// The undressed body, the same body in its clothes, and the number of the hips,
/// of the root and of a foot among their nodes.
fn bodies_made() -> (ModelIr, Dressed, [usize; 3]) {
    let mut bones = Bones(vec![("p_probe".into(), None, Vec3::ZERO)]);
    let root = bones.add("rootdummy", 0, Vec3::Z);
    let hips = bones.add("pelvis_g", root, Vec3::Z);
    let low = bones.add("torso_g", hips, Vec3::new(0.0, 0.0, 1.1));
    let chest = bones.add("torsoupr_g", low, Vec3::new(0.0, 0.0, 1.25));
    bones.add("headhook", chest, Vec3::new(0.0, 0.0, 1.55));
    // The limbs, the hands and the feet.
    let (mut limbs, mut hands, mut feet) = (Vec::new(), Vec::new(), Vec::new());
    limbs.push((
        Vec3::new(0.0, 0.0, 0.9),
        Vec3::new(0.0, 0.0, 1.15),
        0.13,
        hips,
    ));
    limbs.push((
        Vec3::new(0.0, 0.0, 1.15),
        Vec3::new(0.0, 0.0, 1.5),
        0.13,
        chest,
    ));
    let mut foot = 0;
    for (side, x) in [("l", -1.0), ("r", 1.0)] {
        let at = |across: f32, ahead: f32, up: f32| Vec3::new(across * x, ahead, up);
        let mut add = |name: &str, above: usize, at: Vec3| {
            (bones.add(&format!("{side}{name}"), above, at), at)
        };
        let (above, _) = add("collar_dum", chest, at(0.0, 0.0, 1.4));
        let (collar, _) = add("collar_g", above, at(0.05, 0.0, 1.45));
        let (upper, shoulder) = add("bicep_g", collar, at(0.2, 0.0, 1.45));
        let (lower, _) = add("bicepl_g", upper, at(0.22, 0.0, 1.3));
        let (fore, elbow) = add("forearm_g", lower, at(0.24, 0.0, 1.17));
        let (hand, wrist) = add("hand_g", fore, at(0.26, 0.02, 0.92));
        add("hand", hand, at(0.26, 0.05, 0.84));
        limbs.push((shoulder, elbow, 0.045, upper));
        limbs.push((elbow, wrist, 0.035, fore));
        hands.push((wrist, at(0.26, 0.02, 0.84), 0.03, hand));
        for (number, finger) in ["thumb", "afngr", "bfngr", "cfngr", "dfngr"]
            .into_iter()
            .enumerate()
        {
            let ahead = 0.06 - 0.02 * number as f32;
            let place = |up: f32| at(0.26, ahead, up);
            let (base, knuckle) = add(&format!("{finger}b_g"), hand, place(0.84));
            let (tip, middle) = add(&format!("{finger}t_g"), base, place(0.8));
            hands.push((knuckle, middle, 0.008, base));
            hands.push((middle, place(0.76), 0.008, tip));
        }
        let (thigh, hip) = add("thigh_g", hips, at(0.1, 0.0, 0.93));
        let (shin, knee) = add("shin_g", thigh, at(0.1, 0.0, 0.5));
        let (ankle, heel) = add("foot_g", shin, at(0.1, 0.0, 0.09));
        add("foott_g", ankle, at(0.1, 0.12, 0.03));
        limbs.push((hip, knee, 0.07, thigh));
        limbs.push((knee, heel, 0.05, shin));
        feet.push((at(0.1, -0.06, 0.04), at(0.1, 0.2, 0.04), 0.04, ankle));
        foot = ankle;
    }
    let [skin, bare, boots, coat] = ["mhr_body_clothed", "mhr_body_bare", "of_boots", "of_coat"]
        .map(|n| bones.add(n, 0, Vec3::ZERO));
    let whole = [limbs.clone(), hands.clone(), feet.clone()].concat();
    let wider = |tubes: &[Tube], by: f32| -> Vec<Tube> {
        (tubes.iter())
            .map(|&(from, to, half, bone)| (from, to, half + by, bone))
            .collect()
    };
    let body = |meshes: Vec<MeshIr>| ModelIr {
        id: asset_odyssey::model::fresh_id(),
        name: format!("p_probe{MADE}stands"),
        supermodel: None,
        nodes: bones.nodes(),
        meshes,
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    };
    let plain = ModelIr {
        name: "p_probe".into(),
        ..body(vec![bones.mesh(skin, &whole)])
    };
    let dressed = Dressed {
        ir: body(vec![
            bones.mesh(skin, &hands),
            bones.mesh(boots, &wider(&feet, SOLE)),
            bones.mesh(coat, &wider(&limbs, 0.01)),
        ]),
        level: 0,
        outfits: std::iter::once(1..3).collect(),
        kept: Vec::new(),
        core: vec![bones.mesh(bare, &whole)],
        swing: None,
        joints: Vec::new(),
        notes: Vec::new(),
    };
    (plain, dressed, [hips, root, foot])
}

/// A body stands and bends its knees, once without clothes and once in boots
/// with thick soles. In the boots its hips are higher by no more than the
/// soles, and the soles are on the floor.
fn stands() -> Result<String, String> {
    let (plain, dressed, [hips, root, foot]) = bodies_made();
    let worn = dressed.ir.clone();
    // The game finds a body that it dressed by its name.
    let _kept = crate::remade::probes::keep("stands", dressed)?;
    let parents: Vec<Option<usize>> = plain.nodes.iter().map(|node| node.parent).collect();
    let named = |name: &str| plain.node_index(name).ok_or("a bone is missing");
    let mut legs = Vec::new();
    for side in ["l", "r"] {
        for (bone, share) in [("thigh_g", 1.0), ("shin_g", -2.0), ("foot_g", 1.0)] {
            legs.push((named(&format!("{side}{bone}"))?, share));
        }
    }
    // The heights of the hips and of the lowest edge of the sole `low` under
    // the ankle, in every pose.
    let play = |body: Arc<dyn Body>, low: f32| -> Vec<[f32; 2]> {
        let mut fitting = body.clone().starts();
        let frames = (LONG_S / STEP_S) as usize;
        (0..frames)
            .map(|frame| {
                let turn = frame as f32 * STEP_S * std::f32::consts::TAU / LONG_S;
                let bend = BEND.to_radians() * (0.5 - 0.5 * turn.cos());
                let mut local = body.rest().to_vec();
                for &(bone, share) in &legs {
                    local[bone].turn = Quat::from_rotation_x(bend * share);
                }
                local[root].at.z -= 0.84 * (1.0 - bend.cos());
                let floor = Floor {
                    step: STEP_S,
                    moved: Joint::IDENTITY,
                    share: 1.0,
                    own: 0.0,
                    soles: None,
                };
                fitting.stand(&mut local, floor);
                let place = |bone: usize| {
                    let chain = std::iter::successors(Some(bone), |&at| parents[at]);
                    chain.fold(Joint::IDENTITY, |below, at| local[at].then(below))
                };
                let edge =
                    [-0.06, 0.2].map(|ahead| place(foot).point(Vec3::new(0.0, ahead, low)).z);
                [place(hips).at.z, edge[0].min(edge[1])]
            })
            .collect()
    };
    let measured = |ir: &ModelIr| -> Result<Arc<dyn Body>, String> {
        let fit = Fit::new(Arc::new(ir.clone()), None, HashMap::new());
        let fit = fit.ok_or("the program does not know the body")?;
        Ok(fit.body().ok_or("the body was not measured")?.clone())
    };
    let bare = play(measured(&plain)?, -0.09);
    let booted = play(measured(&worn)?, -0.09 - SOLE);
    // What the fault was that this check is for.
    let drawn = bodies().and_then(|bodies| bodies.body(&worn, &|_| None));
    let drawn = play(
        drawn.ok_or("the drawn body was not measured")?,
        -0.09 - SOLE,
    );
    let most = |values: &mut dyn Iterator<Item = f32>| {
        values.fold((f32::MAX, f32::MIN), |(low, high), value| {
            (low.min(value), high.max(value))
        })
    };
    let over =
        |poses: &[[f32; 2]]| most(&mut poses.iter().zip(&bare).map(|(on, off)| on[0] - off[0]));
    let (higher, fault) = (over(&booted), over(&drawn));
    let soles = [&bare, &booted].map(|poses| most(&mut poses.iter().map(|pose| pose[1])));
    let bent = most(&mut bare.iter().map(|pose| pose[0]));
    check(
        higher.0 > -NEAR
            && higher.1 < SOLE + NEAR
            && (soles.iter()).all(|(low, high)| *low > -NEAR && *high < NEAR)
            && bent.1 - bent.0 > 0.05,
        format!(
            "in boots with soles of {SOLE} m the hips are {:.3} to {:.3} m higher, the bare \
             soles are {:.3} to {:.3} m over the floor and the boots {:.3} to {:.3} m, and the \
             bare hips go from {:.3} to {:.3} m. Measured on the drawn model alone, the hips \
             would be {:.3} to {:.3} m higher",
            higher.0,
            higher.1,
            soles[0].0,
            soles[0].1,
            soles[1].0,
            soles[1].1,
            bent.0,
            bent.1,
            fault.0,
            fault.1
        ),
    )
}
