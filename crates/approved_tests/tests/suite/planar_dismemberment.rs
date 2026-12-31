//! Permanent regression tests and KOTOR 1 / KOTOR 2 creature model census for
//! swing-accurate planar lightsaber dismemberment (`ragdoll::slice` and
//! `ragdoll::World::slice`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use approved_tests::discovery;
use asset_odyssey::model::ModelIr;
use fmt_odyssey::ResType;
use fmt_odyssey::mdl::Model;
use glam::{Mat4, Quat, Vec3};
use ragdoll::slice::{Kin, MeshData, Side, SliceArgs, SlicePlane, slice_mesh};
use ragdoll::{Frame, Material, Solid, Template, World};

use crate::planar_dismemberment_pieces::{Tally, cut_and_check, model_body, sweep};
use vfs::resolver::{Resolver, TextureQuality};

/// Builds a closed cylinder centered on the Z axis (`z in [z0, z1]`, radius `r`),
/// optionally skinned to 2 bones (`0` at `z0`, `1` at `z1`) with smooth blend weights.
fn make_cylinder(z0: f32, z1: f32, r: f32, segs: usize, rings: usize, skinned: bool) -> MeshData {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut indices = Vec::new();

    for ri in 0..=rings {
        let t = ri as f32 / rings as f32;
        let z = z0 + (z1 - z0) * t;
        for si in 0..segs {
            let a = std::f32::consts::TAU * (si as f32 / segs as f32);
            let (s, c) = a.sin_cos();
            positions.push([r * c, r * s, z]);
            normals.push([c, s, 0.0]);
            uvs.push([si as f32 / segs as f32, t]);
            if skinned {
                joints.push([0, 1, 0, 0]);
                weights.push([1.0 - t, t, 0.0, 0.0]);
            }
        }
    }
    for ri in 0..rings {
        let base = (ri * segs) as u32;
        let next = ((ri + 1) * segs) as u32;
        for si in 0..segs {
            let s0 = si as u32;
            let s1 = ((si + 1) % segs) as u32;
            indices.extend_from_slice(&[base + s0, base + s1, next + s1]);
            indices.extend_from_slice(&[base + s0, next + s1, next + s0]);
        }
    }
    // Bottom & top end caps so the tube is watertight.
    let bot_c = positions.len() as u32;
    positions.push([0.0, 0.0, z0]);
    normals.push([0.0, 0.0, -1.0]);
    uvs.push([0.5, 0.0]);
    if skinned {
        joints.push([0, 0, 0, 0]);
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    for si in 0..segs {
        let s0 = si as u32;
        let s1 = ((si + 1) % segs) as u32;
        indices.extend_from_slice(&[bot_c, s1, s0]);
    }
    let top_c = positions.len() as u32;
    positions.push([0.0, 0.0, z1]);
    normals.push([0.0, 0.0, 1.0]);
    uvs.push([0.5, 1.0]);
    if skinned {
        joints.push([1, 0, 0, 0]);
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    let top_ring = (rings * segs) as u32;
    for si in 0..segs {
        let s0 = top_ring + si as u32;
        let s1 = top_ring + ((si + 1) % segs) as u32;
        indices.extend_from_slice(&[top_c, s0, s1]);
    }

    MeshData {
        positions,
        normals,
        uvs,
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints,
        weights,
        indices,
    }
}

/// Builds a hollow extruded annulus (outer radius `r_out`, inner radius `r_in`,
/// height `z in [0, 1]`) so slicing produces an outer CCW contour + inner CW hole.
fn make_hollow_annulus(r_out: f32, r_in: f32, segs: usize) -> MeshData {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    // Outer wall (0..2*segs)
    for &z in &[0.0f32, 1.0] {
        for si in 0..segs {
            let a = std::f32::consts::TAU * (si as f32 / segs as f32);
            let (s, c) = a.sin_cos();
            positions.push([r_out * c, r_out * s, z]);
            normals.push([c, s, 0.0]);
            uvs.push([si as f32 / segs as f32, z]);
        }
    }
    for si in 0..segs {
        let s0 = si as u32;
        let s1 = ((si + 1) % segs) as u32;
        let b1 = segs as u32;
        indices.extend_from_slice(&[s0, s1, b1 + s1]);
        indices.extend_from_slice(&[s0, b1 + s1, b1 + s0]);
    }

    // Inner wall (inward-facing normals!)
    let inner_base = positions.len() as u32;
    for &z in &[0.0f32, 1.0] {
        for si in 0..segs {
            let a = std::f32::consts::TAU * (si as f32 / segs as f32);
            let (s, c) = a.sin_cos();
            positions.push([r_in * c, r_in * s, z]);
            normals.push([-c, -s, 0.0]);
            uvs.push([si as f32 / segs as f32, z]);
        }
    }
    for si in 0..segs {
        let s0 = inner_base + si as u32;
        let s1 = inner_base + ((si + 1) % segs) as u32;
        let t0 = s0 + segs as u32;
        let t1 = s1 + segs as u32;
        // Reversed winding so normals point inward into the hole!
        indices.extend_from_slice(&[s0, t1, s1]);
        indices.extend_from_slice(&[s0, t0, t1]);
    }

    MeshData {
        positions,
        normals,
        uvs,
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints: Vec::new(),
        weights: Vec::new(),
        indices,
    }
}

/// Builds a C-shaped concave extruded prism in XY (`z in [0, 1]`).
fn make_concave_c_prism() -> MeshData {
    let poly: &[[f32; 2]] = &[
        [-0.20, -0.20],
        [0.20, -0.20],
        [0.20, -0.10],
        [-0.08, -0.10],
        [-0.08, 0.10],
        [0.20, 0.10],
        [0.20, 0.20],
        [-0.20, 0.20],
    ];
    let n = poly.len();
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    for &z in &[0.0f32, 1.0] {
        for (i, &[x, y]) in poly.iter().enumerate() {
            positions.push([x, y, z]);
            normals.push([x, y, 0.0]);
            uvs.push([i as f32 / n as f32, z]);
        }
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let a = i as u32;
        let b = j as u32;
        let c = (n + j) as u32;
        let d = (n + i) as u32;
        indices.extend_from_slice(&[a, b, c, a, c, d]);
    }
    MeshData {
        positions,
        normals,
        uvs,
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints: Vec::new(),
        weights: Vec::new(),
        indices,
    }
}

#[test]
fn planar_slice_skinned_and_rigid_roundtrip() {
    approved_tests::init_stage_plugins();
    let mesh = make_cylinder(0.0, 1.0, 0.16, 20, 8, true);
    let m0 =
        Mat4::from_rotation_translation(Quat::from_rotation_y(0.18), Vec3::new(0.2, -0.1, 0.5));
    let m1 =
        Mat4::from_rotation_translation(Quat::from_rotation_y(-0.22), Vec3::new(0.2, -0.1, 0.5));
    let mats = [m0, m1];
    let plane = SlicePlane::new(Vec3::new(0.2, -0.1, 1.0), Vec3::new(0.55, 0.15, 0.82));

    let out = slice_mesh(
        &mesh,
        &SliceArgs {
            plane,
            skin_matrices: &mats,
            slot_side: &|s| Some(if s == 0 { Side::Neg } else { Side::Pos }),
            slot_positions: &[],
            kin: &Kin::NONE,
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
    assert!(out.straddled);
    assert!(!out.neg.indices.is_empty());
    assert!(!out.pos.indices.is_empty());
    assert!(!out.neg_cap.indices.is_empty(), "neg cap must close");
    assert!(!out.pos_cap.indices.is_empty(), "pos cap must close");
    assert!(!out.neg_collar.indices.is_empty(), "neg collar must emit");
    assert!(!out.pos_collar.indices.is_empty(), "pos collar must emit");

    // Verify inset-ring rim_dist has BOTH outer rim (0.0) and interior (1.0) vertices (no flat disc!).
    for cap in [&out.neg_cap, &out.pos_cap] {
        let has_rim = cap.colors.iter().any(|c| c[0] < 0.05);
        let has_core = cap.colors.iter().any(|c| c[0] > 0.95);
        assert!(has_rim && has_core, "cap must have 0->1 rim_dist gradient");
        // Verify un-skinning round-trip back onto cut plane (rim within 1e-4 m,
        // interior matching its shallow rounded relief `colors[i][2]` within 1e-4 m).
        for i in 0..cap.positions.len() {
            let p = Vec3::from_array(cap.positions[i]);
            let mut m = Mat4::ZERO;
            for k in 0..4 {
                m += mats[usize::from(cap.joints[i][k])] * cap.weights[i][k];
            }
            let world_p = m.transform_point3(p);
            let expected_z = if cap.colors[i][0] < 0.05 {
                0.0
            } else {
                cap.colors[i][2]
            };
            let dist = (plane.signed_distance(world_p) - expected_z).abs();
            assert!(
                dist < 1.0e-4,
                "cap vertex drifted {dist} m off expected cut relief after re-skinning"
            );
            assert!(
                expected_z.abs() <= 0.004,
                "cap relief {expected_z} m exceeded 4 mm shallow dome bound"
            );
        }
    }

    // Rigid mesh (droid/turret hull) check.
    let rigid = make_cylinder(0.0, 1.0, 0.16, 16, 4, false);
    let rigid_mat =
        Mat4::from_rotation_translation(Quat::from_rotation_z(0.6), Vec3::new(1.0, 2.0, 0.0));
    let rigid_plane = SlicePlane::new(Vec3::new(1.0, 2.0, 0.5), Vec3::new(0.3, -0.2, 0.93));
    let r_out = slice_mesh(
        &rigid,
        &SliceArgs {
            plane: rigid_plane,
            skin_matrices: &[rigid_mat],
            slot_side: &|_| None,
            slot_positions: &[],
            kin: &Kin::NONE,
            slot_neg_island: &[],
            slot_pos_island: &[],
            fallback_slot: (0, 0),
            open_sheet: false,
            open_verts: None,
            allow_pos_slots: None,
            cut_seed: 0.71,
            collar_width: 0.025,
        },
    );
    assert!(r_out.straddled);
    assert!(!r_out.neg_cap.indices.is_empty());
    assert!(!r_out.pos_cap.indices.is_empty());
    assert!(
        r_out.neg_cap.joints.is_empty(),
        "rigid cap must stay non-skinned"
    );
    assert!(
        r_out.pos_cap.joints.is_empty(),
        "rigid cap must stay non-skinned"
    );
}

#[test]
fn planar_slice_concave_and_hollow_rings() {
    approved_tests::init_stage_plugins();
    // 1. Concave C-prism: exact cross-section area is 0.40*0.40 - 0.28*0.20 = 0.104 m^2!
    let c_mesh = make_concave_c_prism();
    let plane = SlicePlane::new(Vec3::new(0.0, 0.0, 0.5), Vec3::Z);
    let c_out = slice_mesh(
        &c_mesh,
        &SliceArgs {
            plane,
            skin_matrices: &[Mat4::IDENTITY],
            slot_side: &|_| None,
            slot_positions: &[],
            kin: &Kin::NONE,
            slot_neg_island: &[],
            slot_pos_island: &[],
            fallback_slot: (0, 0),
            open_sheet: false,
            open_verts: None,
            allow_pos_slots: None,
            cut_seed: 0.1,
            collar_width: 0.02,
        },
    );
    assert!(c_out.straddled);
    assert!(!c_out.neg_cap.indices.is_empty());
    assert!(
        (c_out.neg_cap.area - 0.104).abs() < 0.01,
        "concave C-shape cap area should be ~0.104 m^2, got {}",
        c_out.neg_cap.area
    );

    // 2. Hollow annulus: outer r=0.22, inner r=0.12 => net area pi*(0.22^2 - 0.12^2) ~= 0.1068 m^2.
    let ring = make_hollow_annulus(0.22, 0.12, 24);
    let r_out = slice_mesh(
        &ring,
        &SliceArgs {
            plane,
            skin_matrices: &[Mat4::IDENTITY],
            slot_side: &|_| None,
            slot_positions: &[],
            kin: &Kin::NONE,
            slot_neg_island: &[],
            slot_pos_island: &[],
            fallback_slot: (0, 0),
            open_sheet: false,
            open_verts: None,
            allow_pos_slots: None,
            cut_seed: 0.2,
            collar_width: 0.02,
        },
    );
    assert!(r_out.straddled);
    assert!(!r_out.neg_cap.indices.is_empty());
    assert!(!r_out.pos_cap.indices.is_empty());
    let expected = std::f32::consts::PI * (0.22f32 * 0.22 - 0.12 * 0.12);
    assert!(
        (r_out.neg_cap.area - expected).abs() < 0.015,
        "hollow annulus cap area should match ring (~{expected:.4}), not fill hole (got {:.4})",
        r_out.neg_cap.area
    );
}

#[test]
fn planar_slice_open_sheet_cloth_never_caps() {
    approved_tests::init_stage_plugins();
    let cloth = MeshData {
        positions: vec![
            [-0.25, 0.0, 0.0],
            [0.25, 0.0, 0.0],
            [0.25, 0.0, 1.0],
            [-0.25, 0.0, 1.0],
        ],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints: Vec::new(),
        weights: Vec::new(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let plane = SlicePlane::new(Vec3::new(0.0, 0.0, 0.5), Vec3::new(0.2, 0.0, 0.98));
    for open_flag in [true, false] {
        let out = slice_mesh(
            &cloth,
            &SliceArgs {
                plane,
                skin_matrices: &[Mat4::IDENTITY],
                slot_side: &|_| None,
                slot_positions: &[],
                kin: &Kin::NONE,
                slot_neg_island: &[],
                slot_pos_island: &[],
                fallback_slot: (0, 0),
                open_sheet: open_flag,
                open_verts: None,
                allow_pos_slots: None,
                cut_seed: 0.5,
                collar_width: 0.0,
            },
        );
        assert!(out.straddled);
        assert!(!out.neg.indices.is_empty());
        assert!(!out.pos.indices.is_empty());
        assert!(
            out.neg_cap.indices.is_empty() && out.pos_cap.indices.is_empty(),
            "open cloth sheet must never generate bogus cap triangles (open_sheet={open_flag})"
        );
    }
}

#[test]
fn planar_slice_fast_whole_side_bypass() {
    approved_tests::init_stage_plugins();
    let mesh = make_cylinder(0.0, 0.4, 0.12, 12, 2, false);
    let plane_above = SlicePlane::new(Vec3::new(0.0, 0.0, 1.5), Vec3::Z);
    let out = slice_mesh(
        &mesh,
        &SliceArgs {
            plane: plane_above,
            skin_matrices: &[Mat4::IDENTITY],
            slot_side: &|_| None,
            slot_positions: &[],
            kin: &Kin::NONE,
            slot_neg_island: &[],
            slot_pos_island: &[],
            fallback_slot: (0, 0),
            open_sheet: false,
            open_verts: None,
            allow_pos_slots: None,
            cut_seed: 0.0,
            collar_width: 0.025,
        },
    );
    assert!(!out.straddled);
    assert_eq!(out.whole_side, Some(Side::Neg));
    assert!(out.neg_cap.indices.is_empty());
    assert!(out.neg_collar.indices.is_empty());
}

#[test]
fn dual_half_ragdoll_waist_bisection_and_ray_bounce() {
    approved_tests::init_stage_plugins();
    // Build a simple 4-part humanoid chain (pelvis -> torso -> head + rarm) via Template::auto.
    let nodes = vec![
        ragdoll::Node {
            name: "pelvis_g".into(),
            parent: None,
            rest: Frame::new(Vec3::new(0.0, 0.0, 0.95), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "torso_g".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.25), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "head_g".into(),
            parent: Some(1),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.65), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "rarm_g".into(),
            parent: Some(1),
            rest: Frame::new(Vec3::new(0.32, 0.0, 1.42), Quat::IDENTITY),
        },
    ];
    let mut verts = Vec::new();
    for (ni, n) in nodes.iter().enumerate() {
        for dx in [-0.12f32, 0.0, 0.12] {
            for dy in [-0.10f32, 0.0, 0.10] {
                for dz in [-0.12f32, 0.0, 0.12] {
                    verts.push(ragdoll::Vertex {
                        node: ni,
                        at: n.rest.translation + Vec3::new(dx, dy, dz),
                        bones: [(ni, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)],
                    });
                }
            }
        }
    }
    let skeleton = ragdoll::Skeleton {
        nodes: &nodes,
        skin: &verts,
    };
    let template =
        Arc::new(Template::auto(&skeleton, Material::Flesh).expect("auto template fits"));
    assert!(template.parts.len() >= 2);

    let mut world = World::new();
    world.add_faces([
        (
            0,
            [
                Vec3::new(-10.0, -10.0, 0.0),
                Vec3::new(10.0, -10.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
            ],
        ),
        (
            0,
            [
                Vec3::new(-10.0, -10.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
                Vec3::new(-10.0, 10.0, 0.0),
            ],
        ),
    ]);

    let places: Vec<Frame> = template.parts.iter().map(|p| nodes[p.node].rest).collect();
    let id = world.spawn(template, &places, Vec3::ZERO, false);
    let plane = SlicePlane::new(Vec3::new(0.0, 0.0, 1.25), Vec3::new(0.25, 0.0, 0.97));
    let res = world
        .slice(id, plane, Vec3::new(3.5, 0.4, 0.2), Vec3::Y, 0.0)
        .expect("diagonal torso slice succeeds");
    assert!(world.is_sliced(id));
    assert!(res.pos_islands >= 1);

    let roots = world.island_roots(id);
    assert!(
        roots.len() >= 2,
        "must expose >=2 island roots for regathering"
    );
    let solids = world.active_solids(id);
    assert!(solids.iter().any(|s| s.2 == Side::Neg));
    assert!(solids.iter().any(|s| s.2 == Side::Pos));
    assert!(
        solids
            .iter()
            .all(|s| matches!(s.4, Solid::Capsule { .. } | Solid::Cuboid { .. }))
    );

    // Spark ray bounce off the floor triangle.
    let (hit, n) = world
        .ray_hit(Vec3::new(0.0, 0.0, 0.5), Vec3::new(0.0, 0.0, -0.5))
        .expect("floor ray hit");
    assert!(hit.z.abs() < 1.0e-3);
    assert!(n.z > 0.99);

    // Step 4.5 s: verify finite poses, above floor, and clean sleep.
    for _ in 0..270 {
        world.step(1.0 / 60.0);
    }
    let frames = world.body_frames(id).expect("body frames exist");
    assert!(!frames.is_empty());
    for &(_, _, f) in &frames {
        assert!(f.translation.is_finite());
        assert!(
            f.translation.z > -0.25,
            "body clipped through floor: {}",
            f.translation.z
        );
    }
}

/// Verifies that a vertical overhead cleave straight down the centre of a
/// humanoid splits spine capsules laterally and rewires joints on both sides so
/// left and right halves separate cleanly as articulated islands.
#[test]
fn ragdoll_world_vertical_overhead_cleave_splits_spine_laterally() {
    approved_tests::init_stage_plugins();
    let nodes = vec![
        ragdoll::Node {
            name: "pelvis_g".into(),
            parent: None,
            rest: Frame::new(Vec3::new(0.0, 0.0, 0.95), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "torso_g".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.32), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "head_g".into(),
            parent: Some(1),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.68), Quat::IDENTITY),
        },
    ];
    let mut verts = Vec::new();
    for (ni, n) in nodes.iter().enumerate() {
        for dx in [-0.14f32, 0.0, 0.14] {
            for dy in [-0.11f32, 0.0, 0.11] {
                for dz in [-0.14f32, 0.0, 0.14] {
                    verts.push(ragdoll::Vertex {
                        node: ni,
                        at: n.rest.translation + Vec3::new(dx, dy, dz),
                        bones: [(ni, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)],
                    });
                }
            }
        }
    }
    let skeleton = ragdoll::Skeleton {
        nodes: &nodes,
        skin: &verts,
    };
    let template =
        Arc::new(Template::auto(&skeleton, Material::Flesh).expect("auto template fits"));
    assert!(template.parts.len() >= 2);
    let mut world = World::new();
    world.add_faces([
        (
            0,
            [
                Vec3::new(-10.0, -10.0, 0.0),
                Vec3::new(10.0, -10.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
            ],
        ),
        (
            0,
            [
                Vec3::new(-10.0, -10.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
                Vec3::new(-10.0, 10.0, 0.0),
            ],
        ),
    ]);
    let places: Vec<Frame> = template.parts.iter().map(|p| nodes[p.node].rest).collect();
    let id = world.spawn(template.clone(), &places, Vec3::ZERO, false);
    // Vertical overhead cleave down X=0.01 (blade along +Y, downward swing along -Z).
    let plane = SlicePlane::new(Vec3::new(0.01, 0.0, 1.3), Vec3::X);
    let res = world
        .slice(id, plane, Vec3::Y, Vec3::new(0.0, 0.0, -6.0), 0.0)
        .expect("vertical overhead cleave succeeds");
    assert!(
        res.separated_pelvis_from_chest,
        "vertical torso bisection must trigger immediate collapse"
    );
    assert_eq!(
        res.pos_islands, 1,
        "vertically split spine must stay articulated as one coherent + half, got {} islands",
        res.pos_islands
    );
    let split_count = res
        .part_split
        .iter()
        .filter(|ps| matches!(ps, ragdoll::PartSplit::Split { .. }))
        .count();
    assert!(
        split_count >= 2,
        "vertical cleave through spine should split >= 2 capsules laterally, got {split_count}"
    );
    for _ in 0..120 {
        world.step(1.0 / 60.0);
    }
    let frames = world.body_frames(id).expect("body frames exist");
    let neg_xs: Vec<f32> = frames
        .iter()
        .filter(|&&(_, s, _)| s == Side::Neg)
        .map(|&(_, _, f)| f.translation.x)
        .collect();
    let pos_xs: Vec<f32> = frames
        .iter()
        .filter(|&&(_, s, _)| s == Side::Pos)
        .map(|&(_, _, f)| f.translation.x)
        .collect();
    let neg_x = neg_xs.iter().sum::<f32>() / neg_xs.len().max(1) as f32;
    let pos_x = pos_xs.iter().sum::<f32>() / pos_xs.len().max(1) as f32;
    assert!(
        pos_x > neg_x + 0.15,
        "left ({neg_x:.3}) and right ({pos_x:.3}) halves must peel cleanly apart sideways"
    );
}

/// Offline creature model census (as requested in `dismemberment-plan-review.md`):
/// slices real KOTOR 1 & KOTOR 2 creature/humanoid/droid models across waist,
/// diagonal chest, and neck planes, asserting 0 panics, finite geometry, valid
/// closed caps, and reporting per-cut timing statistics.
///
/// Every character model that a ragdoll fits is also cut as the game cuts
/// it, by those three planes and by a sweep of 24 more, with its skinned and
/// rigid meshes and the head and body halves that `split_mixed_head_mesh`
/// makes. Every piece must pass the checks of `planar_dismemberment_pieces`.
#[test]
fn creature_model_census_if_installed() {
    approved_tests::init_stage_plugins();
    let disc = discovery();
    let mut census = Tally::default();
    let mut fitted_models = 0usize;
    let mut failing_models: Vec<String> = Vec::new();
    let mut tested_models = 0usize;
    let mut total_slices = 0usize;
    let mut total_caps = 0usize;
    let mut max_ms = 0.0f64;
    let mut total_ms = 0.0f64;

    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let Some(install) = disc.get(game) else {
            println!("{}: no install, skipped", game.key());
            continue;
        };
        let index = vfs::DirIndex::of_install(install).expect("install indexes");
        let base = Resolver::base(game, &index, TextureQuality::High).expect("install opens");
        let mut models: BTreeMap<String, (Vec<u8>, Vec<u8>)> = BTreeMap::new();
        for layer in base.every_layer(&index).iter() {
            for ((name, restype), loc) in &layer.resources {
                if *restype != ResType::MDL {
                    continue;
                }
                let low = name.to_ascii_lowercase();
                // Sample creature, droid, and character models (`c_`, `p_`, `n_`, `pm`, `pf`).
                let is_char = low.starts_with("c_")
                    || low.starts_with("p_")
                    || low.starts_with("n_")
                    || low.starts_with("pm")
                    || low.starts_with("pf");
                if !is_char || models.contains_key(&low) {
                    continue;
                }
                let Ok(mdl) = loc.read() else {
                    continue;
                };
                let mdx = layer
                    .resources
                    .get(&(low.clone(), ResType::MDX))
                    .and_then(|l| l.read().ok())
                    .unwrap_or_else(Vec::new);
                models.insert(low, (mdl, mdx));
            }
        }

        let mut game_models = 0usize;
        for (name, (mdl, mdx)) in &models {
            let Ok(parsed) = Model::parse(mdl, mdx) else {
                continue;
            };
            let ir = ModelIr::from_model(&parsed);
            if ir.meshes.is_empty() {
                continue;
            }
            // Compute model bounds across all meshes to place waist, diagonal chest, and neck planes.
            let mut low_corner = Vec3::splat(f32::INFINITY);
            let mut high_corner = Vec3::splat(f32::NEG_INFINITY);
            for mesh in &ir.meshes {
                let nw = mat4_from_odyssey(ir.nodes[mesh.node].world);
                for &p in &mesh.positions {
                    let wp = nw.transform_point3(Vec3::from_array(p));
                    low_corner = low_corner.min(wp);
                    high_corner = high_corner.max(wp);
                }
            }
            let (z_min, z_max) = (low_corner.z, high_corner.z);
            let height = z_max - z_min;
            if !height.is_finite() || height < 0.25 {
                continue;
            }
            game_models += 1;
            tested_models += 1;

            let planes = [
                // Horizontal waist cut
                SlicePlane::new(Vec3::new(0.0, 0.0, z_min + height * 0.52), Vec3::Z),
                // Diagonal torso slice (Krinkmore signature 35 deg)
                SlicePlane::new(
                    Vec3::new(0.0, 0.0, z_min + height * 0.62),
                    Vec3::new(0.57, 0.08, 0.82),
                ),
                // Neck / upper cut
                SlicePlane::new(Vec3::new(0.0, 0.0, z_min + height * 0.84), Vec3::Z),
            ];

            if let Some(body) = model_body(name, &ir) {
                let middle = (low_corner + high_corner) * 0.5;
                let points: Vec<Vec3> = [0.3, 0.52, 0.62, 0.84]
                    .iter()
                    .map(|f| middle.with_z(z_min + height * f))
                    .collect();
                let mut tally = Tally::default();
                for plane in planes.iter().copied().chain(sweep(&points, 6)) {
                    cut_and_check(&body, plane, &mut tally);
                }
                fitted_models += 1;
                if tally.failures() > 0 {
                    let counts: Vec<usize> = tally.checks.iter().map(|c| c.pieces).collect();
                    failing_models.push(format!("{}:{name} {counts:?}", game.key()));
                }
                census.add(&tally);
            }
            // The cap checks below sample the first 80 models of each game.
            if game_models > 80 {
                continue;
            }
            for plane in planes {
                let t0 = Instant::now();
                let mut model_straddled = false;
                for mesh in &ir.meshes {
                    if mesh.positions.is_empty() || mesh.indices.is_empty() {
                        continue;
                    }
                    let (joints, weights, skin_mats): (Vec<[u16; 4]>, Vec<[f32; 4]>, Vec<Mat4>) =
                        if let Some(skin) = &mesh.skin {
                            let mats: Vec<Mat4> = skin
                                .joints
                                .iter()
                                .zip(&skin.inverse_binds)
                                .map(|(&bn, &ib)| {
                                    mat4_from_odyssey(ir.nodes[bn].world) * mat4_from_odyssey(ib)
                                })
                                .collect();
                            (
                                skin.vertex_joints.clone(),
                                skin.vertex_weights.clone(),
                                mats,
                            )
                        } else {
                            let nw = mat4_from_odyssey(ir.nodes[mesh.node].world);
                            (Vec::new(), Vec::new(), vec![nw])
                        };
                    let data = MeshData {
                        positions: mesh.positions.clone(),
                        normals: mesh.normals.clone(),
                        uvs: mesh.uv1.clone(),
                        uvs1: Vec::new(),
                        colors: Vec::new(),
                        joints,
                        weights,
                        indices: mesh.indices.clone(),
                    };
                    let slot_sides: Vec<Option<Side>> = skin_mats
                        .iter()
                        .map(|m| {
                            let p = m.transform_point3(Vec3::ZERO);
                            Some(if plane.signed_distance(p) >= 0.0 {
                                Side::Pos
                            } else {
                                Side::Neg
                            })
                        })
                        .collect();
                    let neg_fb = slot_sides
                        .iter()
                        .position(|&s| s == Some(Side::Neg))
                        .unwrap_or(0) as u16;
                    let pos_fb = slot_sides
                        .iter()
                        .position(|&s| s == Some(Side::Pos))
                        .unwrap_or(0) as u16;

                    let out = slice_mesh(
                        &data,
                        &SliceArgs {
                            plane,
                            skin_matrices: &skin_mats,
                            slot_side: &|s| slot_sides.get(usize::from(s)).copied().flatten(),
                            slot_positions: &[],
                            kin: &Kin::NONE,
                            slot_neg_island: &[],
                            slot_pos_island: &[],
                            fallback_slot: (neg_fb, pos_fb),
                            open_sheet: false,
                            open_verts: None,
                            allow_pos_slots: None,
                            cut_seed: 0.42,
                            collar_width: 0.025,
                        },
                    );
                    if out.straddled {
                        model_straddled = true;
                        for p in out
                            .neg
                            .positions
                            .iter()
                            .chain(&out.pos.positions)
                            .chain(&out.neg_cap.positions)
                            .chain(&out.pos_cap.positions)
                        {
                            assert!(
                                p.iter().all(|v| v.is_finite()),
                                "{name}: non-finite vertex produced during slice"
                            );
                        }
                        if !out.neg_cap.indices.is_empty() {
                            total_caps += 1;
                            let has_rim = out.neg_cap.colors.iter().any(|c| c[0] < 0.05);
                            let has_core = out.neg_cap.colors.iter().any(|c| c[0] > 0.95);
                            assert!(
                                has_rim && has_core,
                                "{name}: flat cap without rim_dist gradient"
                            );
                            // Ensure NO shared interior edge connects two `rim == 0` vertices
                            // (prevents glowing wireframe/spoke artifacts across caps!).
                            let mut edge_counts: std::collections::HashMap<(u32, u32), usize> =
                                std::collections::HashMap::new();
                            for tri in out.neg_cap.indices.as_chunks::<3>().0 {
                                for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])]
                                {
                                    let k = if u < v { (u, v) } else { (v, u) };
                                    *edge_counts.entry(k).or_insert(0) += 1;
                                }
                            }
                            for ((u, v), count) in edge_counts {
                                if count >= 2 {
                                    let ru = out.neg_cap.colors[u as usize][0];
                                    let rv = out.neg_cap.colors[v as usize][0];
                                    assert!(
                                        ru > 0.001 || rv > 0.001,
                                        "{name}: glowing interior spoke edge ({u},{v}) both at rim=0"
                                    );
                                }
                            }
                        }
                    }
                }
                if model_straddled {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    total_slices += 1;
                    total_ms += ms;
                    max_ms = max_ms.max(ms);
                }
            }
        }
        println!(
            "{}: sliced {game_models} character/creature/droid models",
            game.key()
        );
    }

    if fitted_models > 0 {
        println!(
            "census checks: {fitted_models} models with a ragdoll, {} with failures",
            failing_models.len()
        );
        for line in failing_models.iter().take(60) {
            println!("  {line}");
        }
        census.print("census checks");
        assert_eq!(
            census.failures(),
            0,
            "cut pieces of real models stretch (see the counts above)"
        );
    }
    if tested_models > 0 {
        let avg_ms = total_ms / total_slices.max(1) as f64;
        println!(
            "census summary: {tested_models} models, {total_slices} planar cuts, {total_caps} watertight caps, avg {avg_ms:.3} ms/cut, max {max_ms:.3} ms/cut"
        );
        assert!(
            total_caps > 0,
            "census should produce real cross-section caps"
        );
    }
}

/// Regression test: a vertical cleave spanning a multi-bone chain (e.g. a robed
/// Dark Jedi cut vertically from shoulder/torso down through the thigh) must
/// keep local per-bone skin weights on BOTH the cut rim and the wound cap so
/// bending the leg never drags the shoulder rim or glowing cap across the screen.
#[test]
fn multi_bone_vertical_cut_preserves_local_rim_and_cap_skinning() {
    approved_tests::init_stage_plugins();
    // Tall 2-bone skinned tube along Z (`z in [0.0, 1.0]`):
    // lower half (`z < 0.5`) bound to bone 0 (leg/pelvis), upper half (`z >= 0.5`)
    // bound to bone 1 (chest/shoulder). Slice vertically along X = 0 (`normal = +X`)
    // so BOTH bones remain valid on BOTH sides (lateral cleave!).
    let segs = 16usize;
    let rings = 10usize;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut indices = Vec::new();

    for r in 0..=rings {
        let z = r as f32 / rings as f32;
        let t_upper = ((z - 0.4) / 0.2).clamp(0.0, 1.0);
        let (j, w) = if t_upper <= 0.0 {
            ([0u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
        } else if t_upper >= 1.0 {
            ([1u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
        } else {
            ([0u16, 1, 0, 0], [1.0 - t_upper, t_upper, 0.0, 0.0])
        };
        for s in 0..segs {
            let ang = s as f32 * std::f32::consts::TAU / segs as f32;
            let (ca, sa) = (ang.cos(), ang.sin());
            positions.push([0.18 * ca, 0.18 * sa, z]);
            normals.push([ca, sa, 0.0]);
            uvs.push([s as f32 / segs as f32, z]);
            joints.push(j);
            weights.push(w);
        }
    }
    for r in 0..rings {
        for s in 0..segs {
            let next = (s + 1) % segs;
            let a = (r * segs + s) as u32;
            let b = (r * segs + next) as u32;
            let c = ((r + 1) * segs + next) as u32;
            let d = ((r + 1) * segs + s) as u32;
            indices.extend([a, b, c, a, c, d]);
        }
    }
    // Cap bottom and top of the tube so it is a closed manifold cylinder.
    let bot_c = positions.len() as u32;
    positions.push([0.0, 0.0, 0.0]);
    normals.push([0.0, 0.0, -1.0]);
    uvs.push([0.5, 0.0]);
    joints.push([0, 0, 0, 0]);
    weights.push([1.0, 0.0, 0.0, 0.0]);
    let top_c = positions.len() as u32;
    positions.push([0.0, 0.0, 1.0]);
    normals.push([0.0, 0.0, 1.0]);
    uvs.push([0.5, 1.0]);
    joints.push([1, 0, 0, 0]);
    weights.push([1.0, 0.0, 0.0, 0.0]);
    for s in 0..segs {
        let next = (s + 1) % segs;
        indices.extend([bot_c, next as u32, s as u32]);
        let top_r = (rings * segs) as u32;
        indices.extend([top_c, top_r + s as u32, top_r + next as u32]);
    }

    let mesh = MeshData {
        positions,
        normals,
        uvs,
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints,
        weights,
        indices,
    };
    let mats = [Mat4::IDENTITY, Mat4::IDENTITY];
    let slot_pos = [Vec3::new(0.0, 0.0, 0.2), Vec3::new(0.0, 0.0, 0.8)];
    let plane = SlicePlane::new(Vec3::ZERO, Vec3::X);
    let out = slice_mesh(
        &mesh,
        &SliceArgs {
            plane,
            skin_matrices: &mats,
            slot_side: &|_| None, // both bones split laterally across the plane
            slot_positions: &slot_pos,
            kin: &Kin::NONE,
            slot_neg_island: &[1, 1],
            slot_pos_island: &[1, 1],
            fallback_slot: (0, 0),
            open_sheet: false,
            open_verts: None,
            allow_pos_slots: None,
            cut_seed: 0.25,
            collar_width: 0.025,
        },
    );
    assert!(out.straddled);
    assert!(!out.neg_cap.indices.is_empty());
    assert!(!out.pos_cap.indices.is_empty());

    // Now bend bone 0 (leg) 60° away while bone 1 (chest) stays upright:
    // upper cap vertices (`rest z > 0.75`) MUST remain bound to bone 1 (not dragged
    // by bone 0!), and lower cap vertices (`rest z < 0.25`) MUST remain bound to bone 0!
    let mut upper_checked = 0usize;
    let mut lower_checked = 0usize;
    for (p, (j, w)) in out
        .neg_cap
        .positions
        .iter()
        .zip(out.neg_cap.joints.iter().zip(&out.neg_cap.weights))
    {
        let mut w0 = 0.0f32;
        let mut w1 = 0.0f32;
        for k in 0..4 {
            if j[k] == 0 {
                w0 += w[k];
            } else if j[k] == 1 {
                w1 += w[k];
            }
        }
        if p[2] > 0.75 {
            upper_checked += 1;
            assert!(
                w1 > 0.9,
                "upper cap vertex at z={} was pinned to lower bone (w0={w0}, w1={w1})",
                p[2]
            );
        } else if p[2] < 0.25 {
            lower_checked += 1;
            assert!(
                w0 > 0.9,
                "lower cap vertex at z={} was pinned to upper bone (w0={w0}, w1={w1})",
                p[2]
            );
        }
    }
    assert!(
        upper_checked > 0 && lower_checked > 0,
        "expected cap vertices on both ends of vertical cleave"
    );

    // Same check on the Neg body cut rim (`|x| < 1e-4`): upper rim must NOT pin to bone 0!
    let mut rim_upper = 0usize;
    let mut rim_lower = 0usize;
    for (p, (j, w)) in out
        .neg
        .positions
        .iter()
        .zip(out.neg.joints.iter().zip(&out.neg.weights))
    {
        if p[0].abs() < 1.0e-3 {
            let mut w0 = 0.0f32;
            let mut w1 = 0.0f32;
            for k in 0..4 {
                if j[k] == 0 {
                    w0 += w[k];
                } else if j[k] == 1 {
                    w1 += w[k];
                }
            }
            if p[2] > 0.75 {
                rim_upper += 1;
                assert!(
                    w1 > 0.9,
                    "upper cut rim vertex at z={} was pinned to lower bone (w0={w0}, w1={w1})",
                    p[2]
                );
            } else if p[2] < 0.25 {
                rim_lower += 1;
                assert!(
                    w0 > 0.9,
                    "lower cut rim vertex at z={} was pinned to upper bone (w0={w0}, w1={w1})",
                    p[2]
                );
            }
        }
    }
    assert!(rim_upper > 0 && rim_lower > 0);
}

/// Regression test: when a horizontal/diagonal waist slice severs BOTH the torso
/// and a hanging arm so the lower arm ends up as a disconnected `Side::Neg`
/// island (`island >= 128`), `world.cut_off` must return `true` for that arm
/// and it must go limp and drop freely under gravity instead of floating rigid
/// with the pelvis!
#[test]
fn disconnected_neg_arm_detaches_and_drops_freely() {
    approved_tests::init_stage_plugins();
    use ragdoll::{Material, Muscles, Template, World};

    // Build a 3-part T-shaped metal droid:
    // node 0: pelvis (`z in [0.1, 0.7]`)
    // node 1: torso  (`z in [0.7, 1.4]`, child of pelvis)
    // node 2: larm   (`x = -0.38, z in [0.45, 1.35]`, child of torso)
    let nodes = vec![
        ragdoll::Node {
            name: "pelvis_g".into(),
            parent: None,
            rest: Frame::new(Vec3::new(0.0, 0.0, 0.40), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "torso_g".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.05), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "larm_g".into(),
            parent: Some(1),
            rest: Frame::new(Vec3::new(-0.38, 0.0, 1.25), Quat::IDENTITY),
        },
    ];
    let mut verts = Vec::new();
    let mut add_box = |node: usize, center: Vec3, half: Vec3| {
        for dx in [-1.0f32, 0.0, 1.0] {
            for dy in [-1.0f32, 0.0, 1.0] {
                for dz in [-1.0f32, 0.0, 1.0] {
                    verts.push(ragdoll::Vertex {
                        node,
                        at: center + Vec3::new(dx * half.x, dy * half.y, dz * half.z),
                        bones: [(node, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)],
                    });
                }
            }
        }
    };
    add_box(0, Vec3::new(0.0, 0.0, 0.40), Vec3::new(0.16, 0.12, 0.30));
    add_box(1, Vec3::new(0.0, 0.0, 1.05), Vec3::new(0.18, 0.14, 0.35));
    add_box(2, Vec3::new(-0.38, 0.0, 0.85), Vec3::new(0.07, 0.07, 0.42));

    let skeleton = ragdoll::Skeleton {
        nodes: &nodes,
        skin: &verts,
    };
    let template = Arc::new(Template::auto(&skeleton, Material::Metal).expect("auto droid fits"));
    let larm_part = template
        .parts
        .iter()
        .position(|p| p.node == 2)
        .expect("larm is a physics part");
    let places: Vec<Frame> = template.parts.iter().map(|p| nodes[p.node].rest).collect();

    let mut world = World::new();
    world.add_faces([
        (
            1,
            [
                Vec3::new(-10.0, -10.0, 0.0),
                Vec3::new(10.0, -10.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
            ],
        ),
        (
            2,
            [
                Vec3::new(-10.0, -10.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
                Vec3::new(-10.0, 10.0, 0.0),
            ],
        ),
    ]);
    let id = world.spawn(template, &places, Vec3::ZERO, false);

    // Horizontal waist cut at z = 0.88: splits torso & larm; shoulder joint at z=1.25
    // is on Side::Pos, so larm's lower half (`larm_neg`) is a disconnected Side::Neg island!
    let plane = SlicePlane::new(Vec3::new(0.0, 0.0, 0.88), Vec3::Z);
    let res = world
        .slice(id, plane, Vec3::X, Vec3::new(0.0, 6.0, 0.0), 0.0)
        .expect("waist cut slices torso and hanging arm");

    assert!(
        world.cut_off(id, larm_part),
        "disconnected Side::Neg arm (`larm_neg`) must report cut_off=true so ragdolls.rs sets placed=true!"
    );
    let larm_neg_body = res.part_bodies[larm_part]
        .0
        .expect("larm has a Neg lower half");
    assert!(
        res.body_islands[larm_neg_body] >= 128,
        "detached Neg arm should get a secondary Neg island >= 128, got {}",
        res.body_islands[larm_neg_body]
    );

    // Keep strong muscle hold on the primary body (`pelvis`): the detached Neg arm
    // MUST ignore muscle hold and fall cleanly to the floor under gravity!
    for step in 0..80 {
        world.drive(
            id,
            &places,
            Muscles {
                hold: 1.0,
                tone: 1.0,
            },
            step as f64 / 60.0,
        );
        world.step(1.0 / 60.0);
    }
    let frames = world.body_frames(id).expect("body frames");
    let larm_neg_z = frames
        .iter()
        .find(|&&(p, s, _)| p == larm_part && s == Side::Neg)
        .map(|&(_, _, f)| f.translation.z)
        .expect("larm_neg frame present");
    assert!(
        larm_neg_z < 0.80,
        "detached Neg arm should fall under gravity instead of floating rigid with pelvis (z={larm_neg_z})"
    );
}

/// Verifies K1's `c_drdwar` (War Droid) waist cut caps `belly` cleanly and fits
/// `Template::auto` with independent arm physics parts.
#[test]
fn wardroid_torso_cross_section_if_installed() {
    approved_tests::init_stage_plugins();
    let disc = discovery();
    let Some(install) = disc.get(vfs::Game::Kotor1) else {
        return;
    };
    let index = vfs::DirIndex::of_install(install).expect("install indexes");
    let base = Resolver::base(vfs::Game::Kotor1, &index, TextureQuality::High).expect("opens");
    let mut found = None;
    for layer in base.every_layer(&index).iter() {
        for ((name, restype), loc) in &layer.resources {
            if *restype == ResType::MDL && name.eq_ignore_ascii_case("c_drdwar") {
                let mdl = loc.read().expect("mdl");
                let mdx = layer
                    .resources
                    .get(&(name.clone(), ResType::MDX))
                    .and_then(|l| l.read().ok())
                    .unwrap_or_else(Vec::new);
                found = Some((mdl, mdx));
                break;
            }
        }
    }
    let Some((mdl, mdx)) = found else {
        return;
    };
    let parsed = Model::parse(&mdl, &mdx).expect("parse c_drdwar");
    let ir = ModelIr::from_model(&parsed);
    let rag_nodes: Vec<ragdoll::Node> = ir
        .nodes
        .iter()
        .map(|n| {
            let m = mat4_from_odyssey(n.world);
            let (_, rot, tr) = m.to_scale_rotation_translation();
            ragdoll::Node {
                name: n.name.clone(),
                parent: n.parent,
                rest: Frame::new(tr, rot),
            }
        })
        .collect();
    let mut rag_verts = Vec::new();
    for mesh in &ir.meshes {
        let nw = mat4_from_odyssey(ir.nodes[mesh.node].world);
        for &p in &mesh.positions {
            rag_verts.push(ragdoll::Vertex {
                node: mesh.node,
                at: nw.transform_point3(Vec3::from_array(p)),
                bones: [(mesh.node, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)],
            });
        }
    }
    let skel = ragdoll::Skeleton {
        nodes: &rag_nodes,
        skin: &rag_verts,
    };
    let tmpl = ragdoll::Template::auto(&skel, ragdoll::Material::Metal).expect("c_drdwar auto");
    assert!(
        tmpl.parts
            .iter()
            .any(|p| ir.nodes[p.node].name.eq_ignore_ascii_case("l_lowerarm")),
        "l_lowerarm should be an independent physics part on c_drdwar"
    );
    let plane = SlicePlane::new(Vec3::new(0.0, 0.0, 1.05), Vec3::Z);
    let mut belly_capped = false;
    for mesh in &ir.meshes {
        let n = &ir.nodes[mesh.node];
        let nw = mat4_from_odyssey(n.world);
        let data = MeshData {
            positions: mesh.positions.clone(),
            normals: mesh.normals.clone(),
            uvs: mesh.uv1.clone(),
            uvs1: Vec::new(),
            colors: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
            indices: mesh.indices.clone(),
        };
        let out = slice_mesh(
            &data,
            &SliceArgs {
                plane,
                skin_matrices: &[nw],
                slot_side: &|_| None,
                slot_positions: &[],
                kin: &Kin::NONE,
                slot_neg_island: &[],
                slot_pos_island: &[],
                fallback_slot: (0, 0),
                open_sheet: false,
                open_verts: None,
                allow_pos_slots: None,
                cut_seed: 0.42,
                collar_width: 0.025,
            },
        );
        if out.straddled && n.name.eq_ignore_ascii_case("belly") {
            assert!(!out.neg_cap.indices.is_empty());
            assert!(!out.pos_cap.indices.is_empty());
            belly_capped = true;
        }
    }
    assert!(belly_capped, "c_drdwar belly should slice and cap cleanly");
}

/// Regression test for Option A (`Swing::due_with_early`): non-lethal contacts
/// wait until the blade leaves the body (C5), while guaranteed-lethal contacts
/// deliver immediately mid-swing and spend the single-swing budget so the same
/// pass never double-hits.
#[test]
fn saber_sweep_early_lethal_delivers_mid_swing_without_double_hit() {
    approved_tests::init_stage_plugins();
    use combat_action::sabers::sweep::SwingActionExt as _;
    use sim::SimId;
    use sim::combat::saber::Move;
    use sim::combat::saber::sweep::Swing;

    let mut swing = Swing::begin(&Swing::default(), Move::A_R2L, false, 300, 1500, 1000);
    let foe = SimId(7);

    // Tick 1 (t=1010): blade touches foe — non-lethal (`early = false`) must wait!
    swing.touch(foe, 60.0, [0.0, 0.0, 40.0], [1.0, 0.0, 0.0], 1010);
    let d1 = swing.due_with_early(1010, false, &rules::DEFAULTS, |_, _| false);
    assert!(
        d1.is_empty(),
        "non-lethal contact must stay held while blade is still inside body"
    );

    // Tick 2 (t=1020): blade still inside body (`touched_ms == now`), now guaranteed lethal!
    swing.touch(foe, 60.0, [5.0, 0.0, 40.0], [1.0, 0.0, 0.0], 1020);
    let d2 = swing.due_with_early(1020, false, &rules::DEFAULTS, |c, share| {
        c.victim == foe && share >= 500
    });
    assert_eq!(d2.len(), 1, "early lethal contact must deliver mid-swing");
    assert_eq!(d2[0].victim, foe);
    assert!(d2[0].share >= 500);

    // Tick 3 (t=1030): even if blade continues through body and exits at t=1040,
    // single-swing budget is already spent so it NEVER double-hits!
    swing.touch(foe, 80.0, [10.0, 0.0, 40.0], [1.0, 0.0, 0.0], 1030);
    let d3 = swing.due_with_early(1040, false, &rules::DEFAULTS, |_, _| true);
    assert!(
        d3.is_empty(),
        "early lethal delivery on a single swing must spend full budget and never double-hit"
    );
}

/// Regression test: vibroblade scoped mesh slicing (`allow_pos_slots`) slices
/// ONLY the targeted arm even when the infinite cut plane passes horizontally
/// straight through the torso and opposite arm.
#[test]
fn vibroblade_scoped_mesh_slice_never_cuts_torso_or_other_limb() {
    approved_tests::init_stage_plugins();
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut indices = Vec::new();

    // Build 3 parallel vertical cylinders at x = 0 (torso, slot 0),
    // x = -0.30 (left arm, slot 1), and x = +0.30 (right arm, slot 2).
    let tubes = [(0.0f32, 0.14f32, 0u16), (-0.30, 0.06, 1), (0.30, 0.06, 2)];
    for (cx, r, slot) in tubes {
        let base = positions.len() as u32;
        let cyl = make_cylinder(0.0, 1.0, r, 16, 4, false);
        for p in &cyl.positions {
            positions.push([p[0] + cx, p[1], p[2]]);
            joints.push([slot, 0, 0, 0]);
            weights.push([1.0, 0.0, 0.0, 0.0]);
        }
        normals.extend_from_slice(&cyl.normals);
        uvs.extend_from_slice(&cyl.uvs);
        indices.extend(cyl.indices.iter().map(|&i| i + base));
    }
    let mesh = MeshData {
        positions,
        normals,
        uvs,
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints,
        weights,
        indices,
    };
    let mats = [Mat4::IDENTITY; 3];
    // Horizontal plane at z = 0.50 (normal -Z) passes through ALL three tubes!
    let plane = SlicePlane::new(Vec3::new(-0.30, 0.0, 0.50), -Vec3::Z);
    let allow_left_arm = [false, true, false];
    let out = slice_mesh(
        &mesh,
        &SliceArgs {
            plane,
            skin_matrices: &mats,
            slot_side: &|s| match s {
                1 => None, // left arm is split
                _ => Some(Side::Neg),
            },
            slot_positions: &[
                Vec3::new(0.0, 0.0, 0.5),
                Vec3::new(-0.30, 0.0, 0.5),
                Vec3::new(0.30, 0.0, 0.5),
            ],
            kin: &Kin::NONE,
            slot_neg_island: &[1, 1, 1],
            slot_pos_island: &[0, 1, 0],
            fallback_slot: (0, 1),
            open_sheet: false,
            open_verts: None,
            allow_pos_slots: Some(&allow_left_arm),
            cut_seed: 0.25,
            collar_width: 0.0,
        },
    );

    assert!(out.straddled, "left arm should straddle the cut plane");
    assert!(
        !out.pos.indices.is_empty(),
        "severed left arm half must exist"
    );
    assert!(
        !out.neg_cap.indices.is_empty() && !out.pos_cap.indices.is_empty(),
        "severed left arm must have watertight caps"
    );
    // Every vertex in `out.pos` MUST belong exclusively to left arm (slot 1, x < -0.15)!
    for (p, j) in out.pos.positions.iter().zip(&out.pos.joints) {
        assert_eq!(j[0], 1, "non-left-arm slot {:?} leaked into pos mesh", j);
        assert!(
            p[0] < -0.15,
            "torso or right-arm vertex at x={} leaked into pos mesh",
            p[0]
        );
    }
    // Cap area must match ONE arm tube (pi * 0.06^2 ~= 0.0113 m^2), NOT torso!
    let arm_area = std::f32::consts::PI * 0.06 * 0.06;
    assert!(
        (out.neg_cap.area - arm_area).abs() < 0.003,
        "cap area {:.5} should match single left arm ({:.5}), not torso",
        out.neg_cap.area,
        arm_area
    );
    assert!(
        (out.neg_cap.centroid.x - (-0.30)).abs() < 0.02,
        "cap centroid should be on left arm (x=-0.30), got {:?}",
        out.neg_cap.centroid
    );
    // Torso (slot 0) and right arm (slot 2) vertices below z=0.50 MUST still be present in `out.neg`!
    let torso_below = out
        .neg
        .positions
        .iter()
        .zip(&out.neg.joints)
        .filter(|(p, j)| j[0] == 0 && p[2] < 0.25)
        .count();
    let rarm_below = out
        .neg
        .positions
        .iter()
        .zip(&out.neg.joints)
        .filter(|(p, j)| j[0] == 2 && p[2] < 0.25)
        .count();
    assert!(
        torso_below > 0,
        "torso below cut plane must stay intact on neg"
    );
    assert!(
        rarm_below > 0,
        "right arm below cut plane must stay intact on neg"
    );
}

/// Regression test: `World::slice_parts` scoped to a single arm, leg, or head
/// leaves ALL `Group::Core` (pelvis, belly, chest) and every other limb intact
/// on `Side::Neg` (`separated_pelvis_from_chest == false`).
#[test]
fn vibroblade_humanoid_world_slice_arms_legs_head_only() {
    approved_tests::init_stage_plugins();
    use ragdoll::{Group, PartSplit};

    // Standard upright KOTOR humanoid skeleton matching `ragdoll::humanoid::PLAN`.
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
    let template =
        Arc::new(Template::fit(&ragdoll::humanoid::PLAN, &skel).expect("humanoid plan fits"));
    let places: Vec<Frame> = template.parts.iter().map(|p| p.rest).collect();

    let cases: &[(&str, Group, SlicePlane)] = &[
        (
            "left arm horizontal through chest height",
            Group::ArmLeft,
            SlicePlane::new(Vec3::new(-0.22, 0.0, 1.24), -Vec3::Z),
        ),
        (
            "right leg horizontal through thigh height",
            Group::LegRight,
            SlicePlane::new(Vec3::new(0.11, 0.0, 0.72), -Vec3::Z),
        ),
        (
            "head at neck",
            Group::Head,
            SlicePlane::new(Vec3::new(0.0, 0.0, 1.555), Vec3::Z),
        ),
    ];

    for &(label, target_group, plane) in cases {
        let mut world = World::new();
        let id = world.spawn(template.clone(), &places, Vec3::ZERO, false);
        let mask: Vec<bool> = template
            .parts
            .iter()
            .map(|p| p.group == target_group)
            .collect();
        let res = world
            .slice_parts(
                id,
                plane,
                Vec3::Y,
                Vec3::new(4.0, 0.0, 0.0),
                0.0,
                Some(&mask),
            )
            .unwrap_or_else(|| panic!("{label}: slice_parts must succeed"));
        assert!(
            !res.separated_pelvis_from_chest,
            "{label}: vibroblade must never separate pelvis from chest"
        );
        let mut any_target_severed = false;
        for (i, part) in template.parts.iter().enumerate() {
            if part.group == target_group {
                if res.part_split[i] != PartSplit::Neg {
                    any_target_severed = true;
                }
            } else {
                assert_eq!(
                    res.part_split[i],
                    PartSplit::Neg,
                    "{label}: non-target part '{}' ({:?}) must stay intact on Neg",
                    part.name,
                    part.group
                );
            }
        }
        assert!(
            any_target_severed,
            "{label}: target group {target_group:?} must actually sever"
        );
        // Every remaining `-`-side body MUST stay connected in primary island 0
        // (no broken torso/other-limb joints creating detached `Neg` islands!).
        for (i, part) in template.parts.iter().enumerate() {
            if let Some(neg_body) = res.part_bodies[i].0 {
                assert_eq!(
                    res.body_islands[neg_body], 0,
                    "{label}: neg body for '{}' must stay in primary island 0 (got {})",
                    part.name, res.body_islands[neg_body]
                );
            }
            if target_group == Group::Head && part.group == Group::Head {
                assert_eq!(
                    res.part_split[i],
                    PartSplit::Pos,
                    "{label}: neck decapitation must sever the whole head cleanly onto Pos"
                );
            }
        }
    }
}

/// Regression test for review findings #2 & #3: joined shoulder-to-arm tube
/// with mixed-weight vertices (`95% chest / 5% arm`, `50/50`, `100% arm`) and
/// a tilted plane — chest-dominant vertices must NEVER leak into `out.pos`,
/// and every cap rim vertex must sit cleanly on the cut plane.
#[test]
fn vibroblade_joined_shoulder_mixed_weights_and_tilted_plane() {
    approved_tests::init_stage_plugins();
    let segs = 20usize;
    let rings = 8usize;
    let r = 0.07f32;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut indices = Vec::new();

    // Tube along +X from x = 0.0 (chest) to x = 0.40 (elbow).
    // Rings 0..=2: 100% chest (slot 0)
    // Ring 3 (x=0.15): 95% chest / 5% arm (chest-dominant shoulder skin!)
    // Ring 4 (x=0.20): 50% chest / 50% arm (shoulder seam)
    // Rings 5..=8 (x=0.25..0.40): 100% arm (slot 1)
    for ri in 0..=rings {
        let x = 0.40 * (ri as f32 / rings as f32);
        let (j, w) = match ri {
            0..=2 => ([0, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
            3 => ([0, 1, 0, 0], [0.95, 0.05, 0.0, 0.0]),
            4 => ([0, 1, 0, 0], [0.50, 0.50, 0.0, 0.0]),
            _ => ([1, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        };
        for si in 0..segs {
            let a = std::f32::consts::TAU * (si as f32 / segs as f32);
            let (s, c) = a.sin_cos();
            positions.push([x, r * c, r * s]);
            normals.push([0.0, c, s]);
            uvs.push([si as f32 / segs as f32, ri as f32 / rings as f32]);
            joints.push(j);
            weights.push(w);
        }
    }
    for ri in 0..rings {
        let base = (ri * segs) as u32;
        let next = ((ri + 1) * segs) as u32;
        for si in 0..segs {
            let s0 = si as u32;
            let s1 = ((si + 1) % segs) as u32;
            indices.extend_from_slice(&[base + s0, next + s1, base + s1]);
            indices.extend_from_slice(&[base + s0, next + s0, next + s1]);
        }
    }
    let mesh = MeshData {
        positions,
        normals,
        uvs,
        uvs1: Vec::new(),
        colors: Vec::new(),
        joints,
        weights,
        indices,
    };
    let mats = [Mat4::IDENTITY; 2];
    // 45° tilted plane at x = 0.30 (normal ~(0.707, 0.707, 0)): clears the chest
    // seam across the full limb radius while slicing the arm cleanly.
    let plane = SlicePlane::new(Vec3::new(0.30, 0.0, 0.0), Vec3::new(1.0, 0.65, 0.0));
    let out = slice_mesh(
        &mesh,
        &SliceArgs {
            plane,
            skin_matrices: &mats,
            slot_side: &|s| if s == 0 { Some(Side::Neg) } else { None },
            slot_positions: &[Vec3::new(0.05, 0.0, 0.0), Vec3::new(0.32, 0.0, 0.0)],
            kin: &Kin::NONE,
            slot_neg_island: &[1, 1],
            slot_pos_island: &[0, 1],
            fallback_slot: (0, 1),
            open_sheet: false,
            open_verts: None,
            allow_pos_slots: Some(&[false, true]),
            cut_seed: 0.3,
            collar_width: 0.0,
        },
    );
    assert!(out.straddled);
    assert!(!out.neg_cap.indices.is_empty() && !out.pos_cap.indices.is_empty());
    // No chest-dominant vertex (x <= 0.16) may ever enter `out.pos`.
    for p in &out.pos.positions {
        assert!(
            p[0] > 0.20,
            "chest/shoulder-dominant vertex at x={} leaked into out.pos",
            p[0]
        );
    }
    // Every cap rim vertex must lie within 1 mm of the cut plane, and interior
    // rounded-dome vertices within 4 mm!
    for cap in [&out.neg_cap, &out.pos_cap] {
        for (p, col) in cap.positions.iter().zip(&cap.colors) {
            let d = plane.signed_distance(Vec3::from_array(*p)).abs();
            let limit = if col[0] < 0.05 { 1.0e-3 } else { 4.0e-3 };
            assert!(
                d < limit,
                "cap vertex (rim={:.2}) drifted {d:.5} m off tilted cut plane (limit {limit})",
                col[0]
            );
        }
    }
}

/// Regression test locking in unmasked lightsaber joint preservation when two
/// connected parts both land wholly on `Side::Pos` while their joint anchor
/// lies slightly on `Side::Neg`.
#[test]
fn saber_unmasked_preserves_same_side_pos_joint_when_anchor_on_neg() {
    approved_tests::init_stage_plugins();
    let nodes = vec![
        ragdoll::Node {
            name: "pelvis_g".into(),
            parent: None,
            rest: Frame::new(Vec3::new(0.0, 0.0, 0.95), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "torso_g".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.08), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "torsoupr_g".into(),
            parent: Some(1),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.36), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "neck_g".into(),
            parent: Some(2),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.48), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "head_g".into(),
            parent: Some(3),
            rest: Frame::new(Vec3::new(0.0, 0.0, 1.54), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "lbicep_g".into(),
            parent: Some(2),
            rest: Frame::new(Vec3::new(-0.20, 0.0, 1.38), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "lforearm_g".into(),
            parent: Some(5),
            rest: Frame::new(Vec3::new(-0.24, 0.0, 1.10), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "lhand_g".into(),
            parent: Some(6),
            rest: Frame::new(Vec3::new(-0.25, 0.0, 0.85), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "rbicep_g".into(),
            parent: Some(2),
            rest: Frame::new(Vec3::new(0.20, 0.0, 1.38), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "rforearm_g".into(),
            parent: Some(8),
            rest: Frame::new(Vec3::new(0.24, 0.0, 1.10), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "rhand_g".into(),
            parent: Some(9),
            rest: Frame::new(Vec3::new(0.25, 0.0, 0.85), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "lthigh_g".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(-0.11, 0.0, 0.92), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "lshin_g".into(),
            parent: Some(11),
            rest: Frame::new(Vec3::new(-0.11, 0.0, 0.50), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "lfoot_g".into(),
            parent: Some(12),
            rest: Frame::new(Vec3::new(-0.11, 0.0, 0.08), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "rthigh_g".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(0.11, 0.0, 0.92), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "rshin_g".into(),
            parent: Some(14),
            rest: Frame::new(Vec3::new(0.11, 0.0, 0.50), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "rfoot_g".into(),
            parent: Some(15),
            rest: Frame::new(Vec3::new(0.11, 0.0, 0.08), Quat::IDENTITY),
        },
    ];
    let skel = ragdoll::Skeleton {
        nodes: &nodes,
        skin: &[],
    };
    let template = Arc::new(Template::fit(&ragdoll::humanoid::PLAN, &skel).expect("humanoid"));
    let mut places: Vec<Frame> = template.parts.iter().map(|p| p.rest).collect();
    // Pose upper arm & forearm in a V pointing +X at the elbow so BOTH tucked
    // capsules lie wholly on `Side::Pos` (`normal = -X`) while their shared
    // elbow joint anchor at the vertex lies slightly on `Side::Neg`.
    let upper = template
        .parts
        .iter()
        .position(|p| p.name == "upper arm left")
        .unwrap();
    let lower = template
        .parts
        .iter()
        .position(|p| p.name == "forearm left")
        .unwrap();
    places[upper].rotation = Quat::from_rotation_y(-0.65);
    places[lower].rotation = Quat::from_rotation_y(0.85);
    let mut world = World::new();
    let id = world.spawn(template.clone(), &places, Vec3::ZERO, false);
    let live = world.places(id).expect("spawned places");
    let elbow_joint = template.parts[lower].joint.expect("elbow joint");
    let elbow_w = live[upper].then(elbow_joint.on_parent).translation;
    let plane = SlicePlane::new(elbow_w + Vec3::new(-0.004, 0.0, 0.0), -Vec3::X);
    assert!(
        plane.signed_distance(elbow_w) < 0.0,
        "elbow anchor must lie on Neg for this regression test"
    );
    let res = world
        .slice(id, plane, Vec3::Y, Vec3::new(-4.0, 0.0, 0.0), 0.0)
        .expect("unmasked lightsaber slice must succeed");
    assert_eq!(res.part_split[upper], ragdoll::PartSplit::Pos);
    assert_eq!(res.part_split[lower], ragdoll::PartSplit::Pos);
    let up_pos = res.part_bodies[upper].1.expect("upper arm on Pos");
    let lo_pos = res.part_bodies[lower].1.expect("forearm on Pos");
    assert_eq!(
        res.body_islands[up_pos], res.body_islands[lo_pos],
        "same-side Pos upper arm and forearm must stay jointed in the same island even when elbow anchor is on Neg"
    );
}

fn mat4_from_odyssey(m: asset_odyssey::model::Matrix) -> Mat4 {
    Mat4::from_cols_array_2d(&[
        [m[0][0], m[1][0], m[2][0], m[3][0]],
        [m[0][1], m[1][1], m[2][1], m[3][1]],
        [m[0][2], m[1][2], m[2][2], m[3][2]],
        [m[0][3], m[1][3], m[2][3], m[3][3]],
    ])
}
