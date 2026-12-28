//! Arms that stay out of thick clothes (`character_gen::arms_out`,
//! docs/CLOTHES.md). The tests make small skeletons of their own.

use asset_odyssey::model::NodeIr;
use character_gen::arms_out::{ArmsOut, HANDS_ON_ONE_M, Hold};
use character_gen::dressing::to_mat4;
use glam::{Mat4, Quat, Vec3};

/// The bones of the arms at the places of our woman, and one more bone
/// between the collar and the upper arm.
fn body() -> Vec<NodeIr> {
    let mut nodes: Vec<NodeIr> = Vec::new();
    let mut add = |name: &str, parent: Option<usize>, place: Vec3, turn: Quat| {
        let above = parent.map_or(Mat4::IDENTITY, |at: usize| to_mat4(&nodes[at].world));
        let world = above * Mat4::from_rotation_translation(turn, place);
        nodes.push(NodeIr {
            name: name.into(),
            parent,
            translation: place.to_array(),
            rotation: turn.to_array(),
            world: world.transpose().to_cols_array_2d(),
            animated: true,
        });
        nodes.len() - 1
    };
    let bent = Quat::from_rotation_x(0.3);
    let chest = add("TorsoUpr_g", None, Vec3::Z * 1.13, bent);
    for (side, x) in [("l", -1.0), ("r", 1.0)] {
        let in_chest = |at: Vec3| bent.inverse() * at;
        let collar = add(
            &format!("{side}collar_g"),
            Some(chest),
            in_chest(Vec3::new(0.03 * x, 0.05, 0.27)),
            bent.inverse(),
        );
        let upper = add(
            &format!("{side}bicep_g"),
            Some(collar),
            Vec3::new(0.13 * x, -0.08, 0.0),
            Quat::IDENTITY,
        );
        let fore = add(
            &format!("{side}forearm_g"),
            Some(upper),
            Vec3::new(0.02 * x, 0.0, -0.25),
            Quat::IDENTITY,
        );
        let hand = Vec3::new(0.05 * x, 0.03, -0.25);
        add(&format!("{side}hand_g"), Some(fore), hand, Quat::IDENTITY);
    }
    nodes
}

/// The bones of the arms of our man from the chest down, with their places
/// and rotations in the space of the bone above. Each arm has two bones
/// more than the rule names, and the axes of the right arm point other ways
/// than those of the left one.
fn man() -> Vec<NodeIr> {
    type Bone = (&'static str, [f32; 3], [f32; 4]);
    const LEFT: [Bone; 6] = [
        (
            "lcollar_dum",
            [-0.0007, 0.0839, 0.1565],
            [0.0, 0.0, 0.0, 1.0],
        ),
        (
            "lcollar_g",
            [-0.0264, 0.0190, 0.0384],
            [-0.0002, 0.5, -0.0001, 0.8660],
        ),
        (
            "lbicep_g",
            [-0.0829, -0.0977, -0.1255],
            [-0.0164, -0.2207, -0.0053, 0.9752],
        ),
        (
            "lbicepl_g",
            [-0.0101, -0.0027, -0.1721],
            [-0.0048, 0.0048, -0.0018, 1.0],
        ),
        (
            "lforearm_g",
            [-0.0036, -0.0004, -0.0738],
            [-0.0474, -0.0528, -0.0012, 0.9975],
        ),
        (
            "lhand_g",
            [-0.0408, 0.0385, -0.2669],
            [0.0162, 0.0084, 0.1635, 0.9864],
        ),
    ];
    const RIGHT: [Bone; 6] = [
        (
            "rcollar_dum",
            [-0.0007, 0.0839, 0.1565],
            [0.0, 0.0, 0.0, 1.0],
        ),
        (
            "rcollar_g",
            [0.0278, 0.0190, 0.0384],
            [0.8658, -0.0107, 0.4999, 0.0191],
        ),
        (
            "rbicep_g",
            [0.0829, 0.0921, 0.1296],
            [0.9724, 0.0013, 0.2335, -0.0005],
        ),
        (
            "rbicepl_g",
            [0.0056, 0.0005, -0.1723],
            [-0.0010, -0.0021, -0.0107, 0.9999],
        ),
        (
            "rforearm_g",
            [0.0021, 0.0004, -0.0738],
            [-0.0436, 0.0392, 0.0017, 0.9983],
        ),
        (
            "rhand_g",
            [0.0491, 0.0421, -0.2650],
            [0.0409, -0.0195, -0.1563, 0.9867],
        ),
    ];
    let mut nodes: Vec<NodeIr> = Vec::new();
    let chest = [("torsoupr_g", [0.0, -0.0416, 1.2085], [0.0, 0.0, 0.0, 1.0])];
    for bones in [&chest[..], &LEFT, &RIGHT] {
        for (at, &(name, place, turn)) in bones.iter().enumerate() {
            let parent = match (nodes.len(), at) {
                (0, _) => None,
                (_, 0) => Some(0),
                (all, _) => Some(all - 1),
            };
            let turn = Quat::from_array(turn).normalize();
            let above = parent.map_or(Mat4::IDENTITY, |up| to_mat4(&nodes[up].world));
            let world = above * Mat4::from_rotation_translation(turn, Vec3::from(place));
            nodes.push(NodeIr {
                name: name.into(),
                parent,
                translation: place,
                rotation: turn.to_array(),
                world: world.transpose().to_cols_array_2d(),
                animated: true,
            });
        }
    }
    nodes
}

fn node(nodes: &[NodeIr], name: &str) -> usize {
    (nodes
        .iter()
        .position(|node| node.name.eq_ignore_ascii_case(name)))
    .unwrap()
}

fn pose(nodes: &[NodeIr]) -> Vec<(Vec3, Quat)> {
    (nodes.iter())
        .map(|node| {
            (
                Vec3::from(node.translation),
                Quat::from_array(node.rotation),
            )
        })
        .collect()
}

/// The angle between two rotations in degrees. `Quat::angle_between` is off
/// by up to 0.06 degrees for small angles.
fn between(a: Quat, b: Quat) -> f32 {
    (a * b.inverse()).to_scaled_axis().length().to_degrees()
}

/// The place and the rotation of each node in the space of the model.
fn worlds(nodes: &[NodeIr], pose: &[(Vec3, Quat)]) -> Vec<(Vec3, Quat)> {
    let mut worlds: Vec<(Vec3, Quat)> = Vec::new();
    for (node, &(place, turn)) in nodes.iter().zip(pose) {
        let (at, above) = (node.parent).map_or((Vec3::ZERO, Quat::IDENTITY), |up| worlds[up]);
        worlds.push((at + above * place, above * turn));
    }
    worlds
}

#[test]
fn hanging_arms_go_outward_by_the_whole_angle() {
    let nodes = body();
    let rule = ArmsOut::new(&nodes, 4.0).unwrap();
    let mut turned = pose(&nodes);
    rule.apply(Hold::default(), &mut turned);
    let (old, new) = (worlds(&nodes, &pose(&nodes)), worlds(&nodes, &turned));
    for (side, sign) in [("l", -1.0), ("r", 1.0)] {
        let at = |name: &str| node(&nodes, &format!("{side}{name}"));
        assert_eq!(old[at("bicep_g")].0, new[at("bicep_g")].0);
        let turn = (new[at("hand_g")].1 * old[at("hand_g")].1.inverse()).to_scaled_axis();
        // The model faces along Y.
        let wanted = Vec3::Y * -sign * 4.0_f32.to_radians();
        assert!((turn - wanted).length() < 1e-4, "{side}: {turn}");
        let way = (new[at("hand_g")].0 - old[at("hand_g")].0) * sign;
        assert!((0.030..0.040).contains(&way.x), "{side}: {way}");
    }
}

#[test]
fn the_arms_of_a_man_turn_like_those_of_a_woman() {
    for (who, nodes) in [("woman", body()), ("man", man())] {
        let rule = ArmsOut::new(&nodes, 4.0).unwrap();
        // Both arms hang down, 10 degrees away from the body. The elbows are
        // bent as in the model.
        let mut hangs = pose(&nodes);
        for (side, sign) in [("l", -1.0), ("r", 1.0)] {
            let at = |name: &str| node(&nodes, &format!("{side}{name}"));
            let now = worlds(&nodes, &hangs);
            let (upper, above) = (at("bicep_g"), nodes[at("bicep_g")].parent.unwrap());
            let way = (now[at("forearm_g")].0 - now[upper].0).normalize();
            let down = Quat::from_rotation_y(-sign * 10.0_f32.to_radians()) * Vec3::NEG_Z;
            let lowers = Quat::from_rotation_arc(way, down);
            hangs[upper].1 = now[above].1.inverse() * lowers * now[upper].1;
        }
        let mut turned = hangs.clone();
        rule.apply(Hold::default(), &mut turned);
        let (old, new) = (worlds(&nodes, &hangs), worlds(&nodes, &turned));
        for (side, sign) in [("l", -1.0), ("r", 1.0)] {
            let at = |name: &str| node(&nodes, &format!("{side}{name}"));
            let shoulder = old[at("bicep_g")].0;
            let turn = Quat::from_rotation_y(-sign * 4.0_f32.to_radians());
            for bone in ["bicep_g", "forearm_g", "hand_g"].map(at) {
                let name = &nodes[bone].name;
                let place = shoulder + turn * (old[bone].0 - shoulder);
                let off = new[bone].0.distance(place);
                assert!(off < 1e-5, "{who}, {name}: {off} m");
                let way = between(new[bone].1, turn * old[bone].1);
                assert!(way < 0.01, "{who}, {name}: {way} degrees");
            }
            let hand = at("hand_g");
            let out = (new[hand].0.x - old[hand].0.x) * sign;
            assert!((0.025..0.045).contains(&out), "{who}, {side}: {out} m");
        }
    }
}

#[test]
fn a_hand_that_keeps_its_way_only_moves() {
    let nodes = body();
    let rule = ArmsOut::new(&nodes, 4.0).unwrap();
    let hold = Hold {
        free: [1.0, 0.0],
        keeps_way: [1.0; 2],
    };
    let mut turned = pose(&nodes);
    rule.apply(hold, &mut turned);
    let (old, new) = (worlds(&nodes, &pose(&nodes)), worlds(&nodes, &turned));
    let [left, right] = ["lhand_g", "rhand_g"].map(|name| node(&nodes, name));
    assert!(between(old[left].1, new[left].1) < 1e-3);
    assert!(old[left].0.distance(new[left].0) > 0.03);
    assert!(old[right].0.distance(new[right].0) < 1e-6);
}

#[test]
fn raised_arms_and_close_hands_stay() {
    let nodes = body();
    let rule = ArmsOut::new(&nodes, 4.0).unwrap();
    let [left, right] = ["lbicep_g", "rbicep_g"].map(|name| node(&nodes, name));
    let moved = |pose: &[(Vec3, Quat)]| {
        let mut turned = pose.to_vec();
        rule.apply(Hold::default(), &mut turned);
        [left, right].map(|at| between(turned[at].1, pose[at].1))
    };
    let mut raised = pose(&nodes);
    raised[left].1 = Quat::from_rotation_x(70.0_f32.to_radians());
    let [still, turns] = moved(&raised);
    assert!(
        still < 0.05 && (turns - 4.0).abs() < 0.05,
        "{still} {turns}"
    );
    let mut close = pose(&nodes);
    for (at, side) in [("lforearm_g", 1.0), ("rforearm_g", -1.0)] {
        let at = node(&nodes, at);
        close[at].1 = Quat::from_rotation_z(side * -1.0) * Quat::from_rotation_x(1.6);
    }
    let hands = worlds(&nodes, &close);
    let [a, b] = ["lhand_g", "rhand_g"].map(|name| hands[node(&nodes, name)].0);
    assert!(a.distance(b) < HANDS_ON_ONE_M, "{}", a.distance(b));
    assert!(moved(&close).iter().all(|turn| *turn < 0.05));
}

#[test]
fn the_turn_never_jumps() {
    let nodes = body();
    let rule = ArmsOut::new(&nodes, 4.0).unwrap();
    let left = node(&nodes, "lbicep_g");
    let mut last: Option<f32> = None;
    for step in 0..=1800 {
        let mut now = pose(&nodes);
        now[left].1 = Quat::from_rotation_x((step as f32 * 0.1).to_radians());
        let before = now[left].1;
        rule.apply(Hold::default(), &mut now);
        let turn = between(now[left].1, before);
        // The arm moves by 0.1 degrees in each step.
        assert!(
            last.is_none_or(|last| (turn - last).abs() < 0.04),
            "{step}: {turn}"
        );
        last = Some(turn);
    }
}

#[test]
fn no_number_means_no_turn() {
    let nodes = body();
    assert!(ArmsOut::new(&nodes, 0.0).is_none());
    assert!(ArmsOut::new(&nodes, f32::NAN).is_none());
    assert!(ArmsOut::new(&[], 4.0).is_none());
}
