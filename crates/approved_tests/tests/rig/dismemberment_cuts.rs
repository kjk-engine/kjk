//! The steps of a dismemberment cut inside the game's library: the parts an
//! edged weapon may sever and the plane it cuts along (`ragdolls`), and which
//! nodes and meshes fall on each side of the cut (`severing`). They read the
//! game's library, so they run by hand with `--features rig`.

use std::sync::Arc;

use game_effects::{bevy_mesh_odyssey, classify_bevy_mesh_side, classify_scoped_nodes};
use glam::{Mat4, Quat, Vec3};
use kjk_game::{
    Doll, SwingPass, blade_hit_part, blade_joint_clears, blade_part_frame, blade_primary_part,
    blade_severable_parts, build_blade_slice_plane, part_subtree_mask, resolve_blade_local_plane,
};
use ragdoll::slice::{Kin, MeshData, Side, SliceArgs, SlicePlane, slice_mesh};
use ragdoll::{Frame, Group, Material, Template};
use sim::SimId;
use sim::combat::fighter::Location;

fn test_humanoid_template() -> Template {
    let raw: &[(&str, Option<usize>, [f32; 3])] = &[
        ("pelvis_g", None, [0.0, 0.0, 0.95]),
        ("torso_g", Some(0), [0.0, 0.0, 1.08]),
        ("torsoupr_g", Some(1), [0.0, 0.0, 1.36]),
        ("neck_g", Some(2), [0.0, 0.0, 1.48]),
        ("head_g", Some(3), [0.0, 0.0, 1.54]),
        ("lbicep_g", Some(2), [-0.20, 0.0, 1.38]),
        ("lforearm_g", Some(5), [-0.24, 0.0, 1.10]),
        ("lhand_g", Some(6), [-0.25, 0.0, 0.85]),
        ("rbicep_g", Some(2), [0.20, 0.0, 1.38]),
        ("rforearm_g", Some(8), [0.24, 0.0, 1.10]),
        ("rhand_g", Some(9), [0.25, 0.0, 0.85]),
        ("lthigh_g", Some(0), [-0.11, 0.0, 0.92]),
        ("lshin_g", Some(11), [-0.11, 0.0, 0.50]),
        ("lfoot_g", Some(12), [-0.11, 0.0, 0.08]),
        ("rthigh_g", Some(0), [0.11, 0.0, 0.92]),
        ("rshin_g", Some(14), [0.11, 0.0, 0.50]),
        ("rfoot_g", Some(15), [0.11, 0.0, 0.08]),
    ];
    let nodes: Vec<ragdoll::Node> = raw
        .iter()
        .map(|&(name, parent, pos)| ragdoll::Node {
            name: name.into(),
            parent,
            rest: Frame::new(Vec3::from_array(pos), Quat::IDENTITY),
        })
        .collect();
    let skel = ragdoll::Skeleton {
        nodes: &nodes,
        skin: &[],
    };
    Template::fit(&ragdoll::humanoid::PLAN, &skel).expect("humanoid template fits")
}

#[test]
fn vibroblade_excludes_torso_and_targets_arms_legs_head_only() {
    let template = Arc::new(test_humanoid_template());
    let places: Vec<Frame> = template.parts.iter().map(|p| p.rest).collect();
    let severable = blade_severable_parts(&template);

    // Core parts (pelvis, belly, chest) are NEVER severable by vibroblade.
    for (i, part) in template.parts.iter().enumerate() {
        assert_eq!(
            severable[i],
            part.group != Group::Core,
            "part '{}' ({:?}) severable mismatch",
            part.name,
            part.group
        );
    }

    // Torso hit locations (including chest/back sides) map to None so they
    // only dismember when a swept blade genuinely crosses a limb/head.
    for torso_loc in [
        Location::None,
        Location::Chest,
        Location::Back,
        Location::Waist,
        Location::ChestLeft,
        Location::ChestRight,
        Location::BackLeft,
        Location::BackRight,
    ] {
        assert_eq!(
            blade_hit_part(&template, torso_loc, &severable),
            None,
            "torso location {torso_loc:?} must not map to a vibroblade cut part"
        );
    }

    // Every arm, leg, and head location builds a valid limb-scoped cut that
    // severs ONLY that limb/head while keeping torso 100% intact.
    for limb_loc in [
        Location::Head,
        Location::ArmLeft,
        Location::ArmRight,
        Location::HandLeft,
        Location::HandRight,
        Location::LegLeft,
        Location::LegRight,
        Location::FootLeft,
        Location::FootRight,
    ] {
        let raw_target = blade_hit_part(&template, limb_loc, &severable)
            .unwrap_or_else(|| panic!("{limb_loc:?} should map to a limb/head part"));
        let target = blade_primary_part(&template, raw_target, &severable);
        let mask = part_subtree_mask(&template, target, &severable);
        let (plane, blade_axis, swing_vel) = build_blade_slice_plane(
            &template,
            &places,
            None,
            target,
            &mask,
            Vec3::Y,
            (SimId(42), 100),
        )
        .unwrap_or_else(|| panic!("{limb_loc:?}: build_blade_slice_plane must succeed"));

        let mut world = ragdoll::World::new();
        let id = world.spawn(template.clone(), &places, Vec3::ZERO, false);
        let res = world
            .slice_parts(id, plane, blade_axis, swing_vel, 0.0, Some(&mask))
            .unwrap_or_else(|| panic!("{limb_loc:?}: World::slice_parts must succeed"));
        assert!(
            !res.separated_pelvis_from_chest,
            "{limb_loc:?}: torso must never separate"
        );
        for (i, part) in template.parts.iter().enumerate() {
            if part.group == Group::Core {
                assert_eq!(
                    res.part_split[i],
                    ragdoll::PartSplit::Neg,
                    "{limb_loc:?}: core part '{}' must stay intact",
                    part.name
                );
            }
        }
    }
}

#[test]
fn vibroblade_steep_swing_pass_clears_joint_with_thickness() {
    let template = test_humanoid_template();
    let places: Vec<Frame> = template.parts.iter().map(|p| p.rest).collect();
    let severable = blade_severable_parts(&template);

    for (name, lean_cos) in [
        ("upper arm left", 0.50f32),
        ("upper arm left", 0.55f32),
        ("thigh right", 0.55f32),
        ("head", 0.72f32),
        ("head", 0.85f32),
    ] {
        let target = template
            .parts
            .iter()
            .position(|p| p.name == name)
            .expect("part exists");
        let mask = part_subtree_mask(&template, target, &severable);
        let (prox, bone_axis, bone_len, radius) =
            blade_part_frame(&template.parts[target], places[target]).expect("frame");
        let perp = bone_axis.any_orthonormal_vector();
        let sin_a = (1.0 - lean_cos * lean_cos).max(0.0).sqrt();
        let desired_normal = (bone_axis * lean_cos + perp * sin_a).normalize();
        let blade = desired_normal.any_orthonormal_vector();
        let velocity = desired_normal.cross(blade).normalize() * 5.0;
        let pass = SwingPass {
            ms: 100.0,
            part: target,
            // Worst case: pass right near proximal end (`t = 0.26` clamp).
            point: prox + bone_axis * (bone_len * 0.20),
            blade,
            velocity,
            speed: 5.0,
        };
        let (plane, _, _) = build_blade_slice_plane(
            &template,
            &places,
            Some(pass),
            target,
            &mask,
            Vec3::Y,
            (SimId(7), 200),
        )
        .unwrap_or_else(|| panic!("{name} (cos={lean_cos}): plane must build"));
        assert!(
            blade_joint_clears(
                prox,
                bone_axis,
                radius,
                plane.point,
                plane.normal,
                template.parts[target].group == Group::Head,
            ),
            "{name} (cos={lean_cos}): plane must clear proximal joint including limb thickness"
        );
    }
}

#[test]
fn vibroblade_deferred_local_plane_tracks_moved_limb() {
    let template = Arc::new(test_humanoid_template());
    let places: Vec<Frame> = template.parts.iter().map(|p| p.rest).collect();
    let severable = blade_severable_parts(&template);
    let target = template
        .parts
        .iter()
        .position(|p| p.name == "upper arm left")
        .expect("upper arm left");
    let mask = part_subtree_mask(&template, target, &severable);
    let (plane, blade_axis, swing_vel) = build_blade_slice_plane(
        &template,
        &places,
        None,
        target,
        &mask,
        Vec3::Y,
        (SimId(9), 300),
    )
    .expect("initial plane");
    let inv = places[target].inverse();
    let local_pt = inv.point(plane.point);
    let local_n = (inv.rotation * plane.normal).normalize();

    // Simulate 150 ms of knockback + spin so the whole body & arm moved far
    // from the original strike-time world plane.
    let delta = Frame::new(Vec3::new(0.45, -0.35, 0.15), Quat::from_rotation_z(0.65));
    let moved_places: Vec<Frame> = places.iter().map(|&f| delta.then(f)).collect();

    let rebuilt = resolve_blade_local_plane(&template, &moved_places, target, local_pt, local_n)
        .expect("resolved local plane must remain valid after limb moves");
    let mut world = ragdoll::World::new();
    let id = world.spawn(template.clone(), &moved_places, Vec3::ZERO, false);
    let res = world
        .slice_parts(id, rebuilt, blade_axis, swing_vel, 0.0, Some(&mask))
        .expect("moved limb must still sever cleanly");
    assert!(!res.separated_pelvis_from_chest);
    assert_ne!(
        res.part_split[target],
        ragdoll::PartSplit::Neg,
        "moved target arm must sever cleanly"
    );
}

#[test]
fn vibroblade_auto_template_excludes_root_and_heavy_subtrees() {
    // Synthetic Template::auto creature: heavy core (node 0), heavy thorax
    // child (node 1, >35% mass), and two light outer limbs (nodes 2 & 3).
    let nodes = vec![
        ragdoll::Node {
            name: "root".into(),
            parent: None,
            rest: Frame::new(Vec3::new(0.0, 0.0, 0.8), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "thorax".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(0.0, 0.5, 0.9), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "claw_l".into(),
            parent: Some(1),
            rest: Frame::new(Vec3::new(-0.4, 0.6, 0.7), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "tail".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(0.0, -0.5, 0.7), Quat::IDENTITY),
        },
    ];
    let mut skin = Vec::new();
    let add_box = |skin: &mut Vec<ragdoll::Vertex>, node: usize, c: Vec3, r: f32| {
        for dx in [-1.0f32, 0.0, 1.0] {
            for dy in [-1.0f32, 1.0] {
                for dz in [-1.0f32, 0.0, 1.0] {
                    skin.push(ragdoll::Vertex::rigid(c + Vec3::new(dx, dy, dz) * r, node));
                }
            }
        }
    };
    add_box(&mut skin, 0, Vec3::new(0.0, 0.0, 0.8), 0.30);
    add_box(&mut skin, 1, Vec3::new(0.0, 0.5, 0.9), 0.28);
    add_box(&mut skin, 2, Vec3::new(-0.4, 0.6, 0.7), 0.11);
    add_box(&mut skin, 3, Vec3::new(0.0, -0.5, 0.7), 0.11);

    let skel = ragdoll::Skeleton {
        nodes: &nodes,
        skin: &skin,
    };
    let tmpl = Template::auto(&skel, Material::Flesh).expect("auto template");
    let sev = blade_severable_parts(&tmpl);
    assert!(!sev[0], "auto root part 0 must never be severable");
    for (i, part) in tmpl.parts.iter().enumerate() {
        if i == 0 {
            assert!(!sev[i]);
        } else if part.mass > 0.35 {
            assert!(!sev[i], "heavy non-root part {i} must not be severable");
        }
    }
    assert!(
        sev.iter().any(|&b| b),
        "light peripheral appendages on Template::auto should remain severable"
    );
}

#[test]
fn classify_scoped_nodes_includes_neck_excludes_hood_and_handles_headhook() {
    // Type A: torsoupr_g (2) -> neck_g (3) -> head_g (4), plus sibling hood (5) under neck_g.
    let raw_a: &[(&str, Option<usize>, [f32; 3])] = &[
        ("pelvis_g", None, [0.0, 0.0, 0.95]),
        ("torso_g", Some(0), [0.0, 0.0, 1.08]),
        ("torsoupr_g", Some(1), [0.0, 0.0, 1.36]),
        ("neck_g", Some(2), [0.0, 0.0, 1.48]),
        ("head_g", Some(3), [0.0, 0.0, 1.54]),
        ("hood_g", Some(3), [0.0, -0.05, 1.50]),
        ("lbicep_g", Some(2), [-0.20, 0.0, 1.38]),
        ("lforearm_g", Some(6), [-0.24, 0.0, 1.10]),
        ("lhand_g", Some(7), [-0.25, 0.0, 0.85]),
        ("rbicep_g", Some(2), [0.20, 0.0, 1.38]),
        ("rforearm_g", Some(9), [0.24, 0.0, 1.10]),
        ("rhand_g", Some(10), [0.25, 0.0, 0.85]),
        ("lthigh_g", Some(0), [-0.11, 0.0, 0.92]),
        ("lshin_g", Some(12), [-0.11, 0.0, 0.50]),
        ("lfoot_g", Some(13), [-0.11, 0.0, 0.08]),
        ("rthigh_g", Some(0), [0.11, 0.0, 0.92]),
        ("rshin_g", Some(15), [0.11, 0.0, 0.50]),
        ("rfoot_g", Some(16), [0.11, 0.0, 0.08]),
    ];
    let nodes_a: Vec<ragdoll::Node> = raw_a
        .iter()
        .map(|&(name, parent, pos)| ragdoll::Node {
            name: name.into(),
            parent,
            rest: Frame::new(Vec3::from_array(pos), Quat::IDENTITY),
        })
        .collect();
    let rest_a: Vec<(Option<usize>, Vec3, Quat)> = raw_a
        .iter()
        .map(|&(_, parent, pos)| (parent, Vec3::from_array(pos), Quat::IDENTITY))
        .collect();
    let tmpl_a = ragdoll::Template::fit(
        &ragdoll::humanoid::PLAN,
        &ragdoll::Skeleton {
            nodes: &nodes_a,
            skin: &[],
        },
    )
    .expect("type A humanoid fits");
    let doll_a = Doll {
        template: Arc::new(tmpl_a),
        rest: Arc::from(rest_a),
    };
    let head_mask: Vec<bool> = doll_a
        .template
        .parts
        .iter()
        .map(|p| p.group == ragdoll::Group::Head)
        .collect();
    let scoped_a = classify_scoped_nodes(&doll_a, &head_mask);
    assert!(scoped_a[4], "head_g must be in scope");
    assert!(
        scoped_a[3],
        "intermediate neck_g must be in scope for Head cut"
    );
    assert!(!scoped_a[2], "chest (torsoupr_g) must stay out of scope");
    assert!(
        !scoped_a[5],
        "sibling hood_g under neck_g must stay out of scope"
    );

    // Type B: torsoupr_g (2) -> headhook (3) with no neck_g / head_g.
    let raw_b: &[(&str, Option<usize>, [f32; 3])] = &[
        ("pelvis_g", None, [0.0, 0.0, 0.95]),
        ("torso_g", Some(0), [0.0, 0.0, 1.08]),
        ("torsoupr_g", Some(1), [0.0, 0.0, 1.36]),
        ("headhook", Some(2), [0.0, 0.0, 1.48]),
        ("lbicep_g", Some(2), [-0.20, 0.0, 1.38]),
        ("lforearm_g", Some(4), [-0.24, 0.0, 1.10]),
        ("lhand_g", Some(5), [-0.25, 0.0, 0.85]),
        ("rbicep_g", Some(2), [0.20, 0.0, 1.38]),
        ("rforearm_g", Some(7), [0.24, 0.0, 1.10]),
        ("rhand_g", Some(8), [0.25, 0.0, 0.85]),
        ("lthigh_g", Some(0), [-0.11, 0.0, 0.92]),
        ("lshin_g", Some(10), [-0.11, 0.0, 0.50]),
        ("lfoot_g", Some(11), [-0.11, 0.0, 0.08]),
        ("rthigh_g", Some(0), [0.11, 0.0, 0.92]),
        ("rshin_g", Some(13), [0.11, 0.0, 0.50]),
        ("rfoot_g", Some(14), [0.11, 0.0, 0.08]),
    ];
    let nodes_b: Vec<ragdoll::Node> = raw_b
        .iter()
        .map(|&(name, parent, pos)| ragdoll::Node {
            name: name.into(),
            parent,
            rest: Frame::new(Vec3::from_array(pos), Quat::IDENTITY),
        })
        .collect();
    let rest_b: Vec<(Option<usize>, Vec3, Quat)> = raw_b
        .iter()
        .map(|&(_, parent, pos)| (parent, Vec3::from_array(pos), Quat::IDENTITY))
        .collect();
    let tmpl_b = ragdoll::Template::fit(
        &ragdoll::humanoid::PLAN,
        &ragdoll::Skeleton {
            nodes: &nodes_b,
            skin: &[],
        },
    )
    .expect("type B humanoid fits");
    let doll_b = Doll {
        template: Arc::new(tmpl_b),
        rest: Arc::from(rest_b),
    };
    let head_mask_b: Vec<bool> = doll_b
        .template
        .parts
        .iter()
        .map(|p| p.group == ragdoll::Group::Head)
        .collect();
    let scoped_b = classify_scoped_nodes(&doll_b, &head_mask_b);
    assert!(scoped_b[3], "headhook must be in scope for Head cut");
    assert!(!scoped_b[2], "torsoupr_g must stay out of scope");
}

#[test]
fn classify_bevy_mesh_side_matches_slice_mesh_on_scoped_and_bent_pos_decals() {
    let plane = SlicePlane::new(Vec3::new(0.0, 0.0, 0.5), Vec3::Z);
    let mats = [Mat4::IDENTITY; 3];
    // Slot 0 = chest (Neg, out of scope), Slot 1 = split arm (in scope), Slot 2 = bent hand (Pos, in scope).
    let allow = [false, true, true];
    let slot_sides = [Some(Side::Neg), None, Some(Side::Pos)];

    // Case 1: Decal on bent hand (slot 2 = wholly Pos) whose geometry sits BELOW the plane (z = 0.2)!
    let bent_hand_data = MeshData {
        positions: vec![[0.0, 0.0, 0.2], [0.05, 0.0, 0.2], [0.0, 0.05, 0.2]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uvs: vec![[0.0, 0.0]; 3],
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints: vec![[2, 0, 0, 0]; 3],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
        indices: vec![0, 1, 2],
    };
    let bent_hand_mesh = bevy_mesh_odyssey(&bent_hand_data);
    let fast = classify_bevy_mesh_side(
        &bent_hand_mesh,
        &mats,
        true,
        plane,
        Some(&allow),
        Some(&slot_sides),
    );
    let full = slice_mesh(
        &bent_hand_data,
        &SliceArgs {
            plane,
            skin_matrices: &mats,
            slot_side: &|s| slot_sides[usize::from(s)],
            slot_positions: &[],
            kin: &Kin::NONE,
            slot_neg_island: &[],
            slot_pos_island: &[],
            fallback_slot: (0, 2),
            open_sheet: true,
            open_verts: None,
            allow_pos_slots: Some(&allow),
            cut_seed: 0.0,
            collar_width: 0.0,
        },
    );
    assert_eq!(fast, Some(Some(Side::Pos)));
    assert_eq!(full.whole_side, Some(Side::Pos));

    // Case 2: Chest-dominant vertex (95% chest, 5% arm) ABOVE the plane must stay Neg in BOTH.
    let chest_flap_data = MeshData {
        positions: vec![[0.0, 0.0, 0.8], [0.05, 0.0, 0.8], [0.0, 0.05, 0.8]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uvs: vec![[0.0, 0.0]; 3],
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints: vec![[0, 1, 0, 0]; 3],
        weights: vec![[0.95, 0.05, 0.0, 0.0]; 3],
        indices: vec![0, 1, 2],
    };
    let chest_flap_mesh = bevy_mesh_odyssey(&chest_flap_data);
    let fast2 = classify_bevy_mesh_side(
        &chest_flap_mesh,
        &mats,
        true,
        plane,
        Some(&allow),
        Some(&slot_sides),
    );
    let full2 = slice_mesh(
        &chest_flap_data,
        &SliceArgs {
            plane,
            skin_matrices: &mats,
            slot_side: &|s| slot_sides[usize::from(s)],
            slot_positions: &[],
            kin: &Kin::NONE,
            slot_neg_island: &[],
            slot_pos_island: &[],
            fallback_slot: (0, 1),
            open_sheet: true,
            open_verts: None,
            allow_pos_slots: Some(&allow),
            cut_seed: 0.0,
            collar_width: 0.0,
        },
    );
    assert_eq!(fast2, Some(Some(Side::Neg)));
    assert_eq!(full2.whole_side, Some(Side::Neg));
}
