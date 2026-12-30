//! Synthetic regression tests for modded robe cloth compatibility:
//! - Shoulder-height back capes anchored on `torso_g` classify as `Kind::Cape`
//!   without turning a co-existing waist flap into `Kind::RobeSkirt`.
//! - Unindexed hip-level trousers + welded boots do not trigger `legs_skirt`.
//! - Merged boot/toe vertices in a real `legs_skirt` never hang from the pelvis,
//!   while shin-blended hems (Nihilus pattern) still hang when separate boots exist.
//! - Inert `legs_skirt` pieces whose vertices all quantize to zero hang share
//!   are pruned so they remain GPU-skinned.

use std::collections::BTreeMap;

use asset_ja::loose::{Kind, rig};
use asset_odyssey::model::{Matrix, MeshIr, ModelIr, NodeIr, SkinIr};
use loose_wear::Model;

fn translation_matrix(p: [f32; 3]) -> Matrix {
    [
        [1.0, 0.0, 0.0, p[0]],
        [0.0, 1.0, 0.0, p[1]],
        [0.0, 0.0, 1.0, p[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn inv_translation(p: [f32; 3]) -> Matrix {
    translation_matrix([-p[0], -p[1], -p[2]])
}

struct SkeletonIds {
    pelvis: usize,
    torso: usize,
    torsoupr: usize,
    lthigh: usize,
    lshin: usize,
    lfoot: usize,
    lfoott: usize,
    rthigh: usize,
    rshin: usize,
    rfoot: usize,
    rfoott: usize,
    mesh_node: usize,
    extra_mesh_node: usize,
}

fn add_node(model: &mut ModelIr, name: &str, parent: Option<usize>, world_pos: [f32; 3]) -> usize {
    let idx = model.nodes.len();
    let parent_pos = parent.map_or([0.0; 3], |p| {
        let w = model.nodes[p].world;
        [w[0][3], w[1][3], w[2][3]]
    });
    model.nodes.push(NodeIr {
        name: name.to_string(),
        parent,
        translation: [
            world_pos[0] - parent_pos[0],
            world_pos[1] - parent_pos[1],
            world_pos[2] - parent_pos[2],
        ],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: translation_matrix(world_pos),
        animated: true,
    });
    idx
}

fn base_humanoid() -> (ModelIr, SkeletonIds) {
    let mut model = ModelIr {
        id: 0,
        name: "pmbjm".to_string(),
        supermodel: None,
        nodes: Vec::new(),
        meshes: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    };
    let root = add_node(&mut model, "pmbjm", None, [0.0, 0.0, 0.0]);
    let pelvis = add_node(&mut model, "pelvis_g", Some(root), [0.0, 0.0, 1.05]);
    let torso = add_node(&mut model, "torso_g", Some(root), [0.0, 0.0, 1.14]);
    let torsoupr = add_node(&mut model, "torsoupr_g", Some(torso), [0.0, -0.05, 1.25]);
    let neck = add_node(&mut model, "neck_g", Some(torsoupr), [0.0, -0.03, 1.50]);
    add_node(&mut model, "head_g", Some(neck), [0.0, -0.02, 1.62]);
    for (side, x) in [("l", -1.0_f32), ("r", 1.0_f32)] {
        let collar = add_node(
            &mut model,
            &format!("{side}collar_g"),
            Some(torsoupr),
            [0.10 * x, 0.0, 1.45],
        );
        let bicep = add_node(
            &mut model,
            &format!("{side}bicep_g"),
            Some(collar),
            [0.20 * x, 0.0, 1.45],
        );
        let forearm = add_node(
            &mut model,
            &format!("{side}forearm_g"),
            Some(bicep),
            [0.40 * x, 0.0, 1.45],
        );
        add_node(
            &mut model,
            &format!("{side}hand_g"),
            Some(forearm),
            [0.60 * x, 0.0, 1.45],
        );
    }
    let lthigh = add_node(&mut model, "lthigh_g", Some(pelvis), [-0.10, 0.0, 0.98]);
    let lshin = add_node(&mut model, "lshin_g", Some(lthigh), [-0.17, -0.03, 0.54]);
    let lfoot = add_node(&mut model, "lfoot_g", Some(lshin), [-0.20, -0.09, 0.14]);
    let lfoott = add_node(&mut model, "lfoott_g", Some(lfoot), [-0.21, 0.03, 0.03]);
    let rthigh = add_node(&mut model, "rthigh_g", Some(pelvis), [0.10, 0.0, 0.98]);
    let rshin = add_node(&mut model, "rshin_g", Some(rthigh), [0.17, -0.03, 0.54]);
    let rfoot = add_node(&mut model, "rfoot_g", Some(rshin), [0.20, -0.09, 0.14]);
    let rfoott = add_node(&mut model, "rfoott_g", Some(rfoot), [0.21, 0.03, 0.03]);
    let mesh_node = add_node(&mut model, "legs", Some(root), [0.0, 0.0, 0.0]);
    let extra_mesh_node = add_node(&mut model, "boots", Some(root), [0.0, 0.0, 0.0]);

    let ids = SkeletonIds {
        pelvis,
        torso,
        torsoupr,
        lthigh,
        lshin,
        lfoot,
        lfoott,
        rthigh,
        rshin,
        rfoot,
        rfoott,
        mesh_node,
        extra_mesh_node,
    };
    (model, ids)
}

fn skinned_mesh(
    ir: &ModelIr,
    node: usize,
    joints: Vec<usize>,
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
    vertex_joints: Vec<[u16; 4]>,
    vertex_weights: Vec<[f32; 4]>,
) -> MeshIr {
    let inverse_binds: Vec<Matrix> = joints
        .iter()
        .map(|&j| {
            let w = ir.nodes[j].world;
            inv_translation([w[0][3], w[1][3], w[2][3]])
        })
        .collect();
    let count = positions.len();
    MeshIr {
        node,
        positions,
        normals: vec![[0.0, 1.0, 0.0]; count],
        uv1: vec![[0.0, 0.0]; count],
        uv2: Vec::new(),
        indices,
        texture: None,
        lightmap: None,
        transparency_hint: 0,
        skinned: true,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: Some(SkinIr {
            joints,
            inverse_binds: inverse_binds.clone(),
            rest_inverse_binds: inverse_binds,
            vertex_joints,
            vertex_weights,
        }),
        dangly: None,
        referenced: false,
    }
}

fn attach_chain(model: &mut ModelIr, parent: usize, specs: &[(&str, [f32; 3])]) {
    let mut joints = Vec::with_capacity(specs.len());
    let mut prev = parent;
    for &(name, pos) in specs {
        let id = add_node(model, name, Some(prev), pos);
        joints.push(id);
        prev = id;
    }
    let mesh_node = add_node(model, &format!("{}_mesh", specs[0].0), Some(0), [0.0; 3]);
    let positions: Vec<[f32; 3]> = specs
        .iter()
        .map(|&(_, p)| [p[0], p[1], p[2] - 0.15])
        .collect();
    let count = positions.len();
    let vertex_joints: Vec<[u16; 4]> = (0..count).map(|i| [i as u16, 0, 0, 0]).collect();
    let vertex_weights = vec![[1.0, 0.0, 0.0, 0.0]; count];
    let mesh = skinned_mesh(
        model,
        mesh_node,
        joints,
        positions,
        vec![0, 1, count.saturating_sub(1) as u32],
        vertex_joints,
        vertex_weights,
    );
    model.meshes.push(mesh);
}

/// Builds a grid of quads around a cylinder of radius `radius` from `z_top`
/// down to `z_bot`, optionally duplicating every triangle corner (unindexed
/// triangle soup, like KOTORMax/Blender exports).
fn cylinder_strip(
    radius: f32,
    z_top: f32,
    z_bot: f32,
    rings: usize,
    segs: usize,
    unindexed: bool,
) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut grid = Vec::new();
    for r in 0..=rings {
        let z = z_top + (z_bot - z_top) * (r as f32 / rings as f32);
        for s in 0..segs {
            let a = s as f32 * std::f32::consts::TAU / segs as f32;
            grid.push([radius * a.cos(), radius * a.sin(), z]);
        }
    }
    let mut tris = Vec::new();
    for r in 0..rings {
        for s in 0..segs {
            let next = (s + 1) % segs;
            let a = (r * segs + s) as u32;
            let b = (r * segs + next) as u32;
            let c = ((r + 1) * segs + s) as u32;
            let d = ((r + 1) * segs + next) as u32;
            tris.push([a, c, b]);
            tris.push([b, c, d]);
        }
    }
    if !unindexed {
        return (grid, tris.into_iter().flatten().collect());
    }
    let mut positions = Vec::with_capacity(tris.len() * 3);
    let mut indices = Vec::with_capacity(tris.len() * 3);
    for [a, b, c] in tris {
        for k in [a, b, c] {
            indices.push(positions.len() as u32);
            positions.push(grid[k as usize]);
        }
    }
    (positions, indices)
}

#[test]
fn shoulder_back_chain_on_torso_is_cape_not_flap() {
    approved_tests::init_stage_plugins();
    let (mut model, ids) = base_humanoid();
    attach_chain(
        &mut model,
        ids.torso,
        &[
            ("mrobe1_g", [0.0, -0.20, 1.36]),
            ("mrobe2_g", [0.0, -0.22, 0.85]),
            ("mrobe3_g", [0.0, -0.24, 0.35]),
        ],
    );

    let r = rig(&model, &[]);
    assert_eq!(r.trees.len(), 1);
    assert_eq!(r.trees[0].kind, Kind::Cape);
}

#[test]
fn shoulder_back_cape_does_not_turn_single_belt_flap_into_robe_skirt() {
    approved_tests::init_stage_plugins();
    let (mut model, ids) = base_humanoid();
    attach_chain(
        &mut model,
        ids.torso,
        &[
            ("mrobe1_g", [0.0, -0.20, 1.36]),
            ("mrobe2_g", [0.0, -0.22, 0.85]),
            ("mrobe3_g", [0.0, -0.24, 0.35]),
        ],
    );
    attach_chain(
        &mut model,
        ids.pelvis,
        &[
            ("belt01_g", [0.0, 0.18, 0.95]),
            ("belt02_g", [0.0, 0.19, 0.65]),
        ],
    );

    let r = rig(&model, &[]);
    assert_eq!(r.trees.len(), 2);
    let kinds: BTreeMap<&str, Kind> = r
        .trees
        .iter()
        .map(|t| (model.nodes[t.points[0].node].name.as_str(), t.kind))
        .collect();
    assert_eq!(kinds["mrobe1_g"], Kind::Cape);
    assert_eq!(kinds["belt01_g"], Kind::Flap);
}

#[test]
fn waist_height_robe_chains_stay_robe_skirt() {
    approved_tests::init_stage_plugins();
    let (mut model, ids) = base_humanoid();
    attach_chain(
        &mut model,
        ids.torso,
        &[
            ("mrobe1_g", [0.0, -0.18, 0.95]),
            ("mrobe2_g", [0.0, -0.20, 0.60]),
        ],
    );
    attach_chain(
        &mut model,
        ids.torso,
        &[
            ("lrobe1_g", [-0.18, -0.08, 0.95]),
            ("lrobe2_g", [-0.20, -0.09, 0.60]),
        ],
    );

    let r = rig(&model, &[]);
    assert_eq!(r.trees.len(), 2);
    assert!(r.trees.iter().all(|t| t.kind == Kind::RobeSkirt));
}

#[test]
fn unindexed_trousers_and_boots_are_not_a_legs_skirt() {
    approved_tests::init_stage_plugins();
    // Mimics Stormie97's Cloaked Journeyman Robes `legs` mesh (and high-poly
    // subdivided variants): hip-level tunic overhang above the knee
    // (`z = 0.68..0.95`, `radius = 0.25` -> >12cm from thigh) welded onto bare
    // trousers and boots with no separate trousers underneath. Even with >30
    // unique welded vertices and >0.25 m² area above the knees, bare-leg pieces
    // without below-knee skirt coverage stay GPU-skinned.
    let (mut ir, ids) = base_humanoid();
    let (mut pos, mut idx) = cylinder_strip(0.25, 0.95, 0.68, 5, 16, true);
    let joints = vec![
        ids.pelvis, ids.lthigh, ids.rthigh, ids.lshin, ids.lfoot, ids.lfoott,
    ];
    let mut v_j = Vec::with_capacity(pos.len() + 6);
    let mut v_w = Vec::with_capacity(pos.len() + 6);
    for &p in &pos {
        let thigh = if p[0] < 0.0 { 1 } else { 2 };
        if p[2] > 0.88 {
            // Pelvis+thigh blend near the hip seam (would keep share > 0 if not dropped).
            v_j.push([0, thigh, 0, 0]);
            v_w.push([0.5, 0.5, 0.0, 0.0]);
        } else {
            v_j.push([thigh, 0, 0, 0]);
            v_w.push([1.0, 0.0, 0.0, 0.0]);
        }
    }
    let seam = pos[pos.len() - 1];
    let base = pos.len() as u32;
    pos.extend_from_slice(&[seam, [-0.20, 0.05, 0.02], [-0.20, 0.20, 0.00]]);
    idx.extend_from_slice(&[base, base + 1, base + 2]);
    v_j.extend_from_slice(&[[3, 4, 0, 0], [4, 5, 0, 0], [5, 0, 0, 0]]);
    v_w.extend_from_slice(&[
        [0.5, 0.5, 0.0, 0.0],
        [0.5, 0.5, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
    ]);

    ir.meshes
        .push(skinned_mesh(&ir, ids.mesh_node, joints, pos, idx, v_j, v_w));

    let model = Model::new(&ir, None, &[], None);
    let skirt = model.as_ref().and_then(|m| m.sheet());
    assert!(
        skirt.is_none(),
        "bare-leg hip-level trousers+boots must not produce a legs_skirt cloth sheet"
    );
}

#[test]
fn knee_length_tunic_over_separate_trousers_simulates_as_cloth() {
    approved_tests::init_stage_plugins();
    // Mimics DeadMan's Movie-Style Jedi Master Robes and Kainzorus Prime's
    // Prequel Robes: a knee-length Jedi tunic (`z = 0.58..0.95`, stopping
    // slightly above `knees = 0.54`) worn over separate trousers and boots.
    let (mut ir, ids) = base_humanoid();
    let (pos, idx) = cylinder_strip(0.28, 0.95, 0.58, 4, 16, false);
    let joints = vec![ids.pelvis, ids.lthigh, ids.rthigh];
    let mut v_j = Vec::with_capacity(pos.len());
    let mut v_w = Vec::with_capacity(pos.len());
    for &p in &pos {
        let slot = if p[2] > 0.92 {
            0
        } else if p[0] < 0.0 {
            1
        } else {
            2
        };
        v_j.push([slot, 0, 0, 0]);
        v_w.push([1.0, 0.0, 0.0, 0.0]);
    }
    ir.meshes
        .push(skinned_mesh(&ir, ids.mesh_node, joints, pos, idx, v_j, v_w));
    // Separate trousers & boots underneath so legs are NOT bare.
    ir.meshes.push(skinned_mesh(
        &ir,
        ids.extra_mesh_node,
        vec![
            ids.lthigh, ids.rthigh, ids.lshin, ids.rshin, ids.lfoot, ids.rfoot,
        ],
        vec![
            [-0.10, 0.0, 0.80],
            [0.10, 0.0, 0.80],
            [-0.17, -0.03, 0.35],
            [0.17, -0.03, 0.35],
            [-0.20, 0.0, 0.05],
            [0.20, 0.0, 0.05],
        ],
        vec![0, 1, 2, 3, 4, 5],
        vec![
            [0, 0, 0, 0],
            [1, 0, 0, 0],
            [2, 0, 0, 0],
            [3, 0, 0, 0],
            [4, 0, 0, 0],
            [5, 0, 0, 0],
        ],
        vec![[1.0, 0.0, 0.0, 0.0]; 6],
    ));

    let model = Model::new(&ir, None, &[], None).expect("knee-length tunic produces cloth model");
    let skirt = model
        .sheet()
        .expect("knee-length tunic over separate trousers must simulate as cloth");
    assert!(
        skirt.hangs[0]
            .iter()
            .any(|h| h.is_some_and(|share| share > 0.5)),
        "tunic hem vertices should hang freely"
    );
}

#[test]
fn merged_boots_in_real_legs_skirt_never_hang_from_pelvis() {
    approved_tests::init_stage_plugins();
    // Real shin-length flared skirt (`z = 0.95..0.15`, `radius = 0.36`) with
    // separate trouser/shin coverage, AND merged boot/toe vertices welded
    // directly into the skirt's connected component.
    let (mut ir, ids) = base_humanoid();
    let (mut pos, mut idx) = cylinder_strip(0.36, 0.95, 0.15, 6, 16, false);
    let joints = vec![
        ids.pelvis,
        ids.lthigh,
        ids.rthigh,
        ids.lshin,
        ids.rshin,
        ids.lfoot,
        ids.lfoott,
        ids.rfoot,
        ids.rfoott,
        ids.torsoupr,
    ];
    let mut v_j = Vec::with_capacity(pos.len() + 6);
    let mut v_w = Vec::with_capacity(pos.len() + 6);
    for &p in &pos {
        let slot = if p[2] > 0.90 {
            0
        } else if p[2] > 0.54 {
            if p[0] < 0.0 { 1 } else { 2 }
        } else if p[0] < 0.0 {
            3
        } else {
            4
        };
        v_j.push([slot, 0, 0, 0]);
        v_w.push([1.0, 0.0, 0.0, 0.0]);
    }
    let skirt_hem_vert = (pos.len() - 1) as u32;
    let v_split_boot = pos.len();
    let v_pure_toe = pos.len() + 1;
    let v_nihilus_hem = pos.len() + 2;
    let v_upper_body = pos.len() + 3;
    pos.extend_from_slice(&[
        [-0.20, 0.15, 0.02],
        [-0.20, 0.22, 0.00],
        [-0.28, 0.14, 0.09],
        [0.0, 0.0, 1.45],
    ]);
    idx.extend_from_slice(&[
        skirt_hem_vert,
        v_split_boot as u32,
        v_pure_toe as u32,
        skirt_hem_vert,
        v_nihilus_hem as u32,
        v_upper_body as u32,
    ]);
    v_j.extend_from_slice(&[[5, 6, 3, 0], [6, 0, 0, 0], [6, 3, 0, 0], [9, 0, 0, 0]]);
    v_w.extend_from_slice(&[
        [0.4, 0.4, 0.2, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.55, 0.45, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
    ]);
    ir.meshes
        .push(skinned_mesh(&ir, ids.mesh_node, joints, pos, idx, v_j, v_w));
    // Separate trousers drawing thighs & shins, but NO separate boots yet.
    ir.meshes.push(skinned_mesh(
        &ir,
        ids.extra_mesh_node,
        vec![ids.lthigh, ids.rthigh, ids.lshin, ids.rshin],
        vec![
            [-0.10, 0.0, 0.80],
            [0.10, 0.0, 0.80],
            [-0.17, -0.03, 0.35],
            [0.17, -0.03, 0.35],
        ],
        vec![0, 1, 2],
        vec![[0, 0, 0, 0], [1, 0, 0, 0], [2, 0, 0, 0], [3, 0, 0, 0]],
        vec![[1.0, 0.0, 0.0, 0.0]; 4],
    ));

    // Case A: no separate boot mesh -> feet are bare, so split boot AND pure toe do not hang.
    let model = Model::new(&ir, None, &[], None).expect("real skirt produces cloth model");
    let skirt = model
        .sheet()
        .expect("real below-knee skirt must be detected");
    let hangs = &skirt.hangs[0];
    assert!(
        hangs[skirt_hem_vert as usize].is_some_and(|s| s > 0.5),
        "skirt hem should hang freely"
    );
    assert_eq!(
        hangs[v_pure_toe],
        Some(0.0),
        "pure toe vertex must never hang from pelvis"
    );
    assert!(
        hangs[v_split_boot].is_some_and(|s| s <= 0.25),
        "split foot+toe boot vertex loses its bare foot+toe weight: {:?}",
        hangs[v_split_boot]
    );
    assert_eq!(
        hangs[v_upper_body], None,
        "upper-body vertex above hips must stay outside legs_skirt"
    );

    // Case B: add separate boot meshes drawing left/right feet (even split foot+toe weight).
    // Now feet are NOT bare (Nihilus pattern): pure toes STILL stay at 0.0 via PURE_FOOT_WEIGHT,
    // while the shin-blended hem vertex retains its hang share.
    ir.meshes.push(skinned_mesh(
        &ir,
        ids.extra_mesh_node,
        vec![ids.lfoot, ids.lfoott, ids.rfoot, ids.rfoott],
        vec![[-0.20, 0.0, 0.05], [0.20, 0.0, 0.05], [-0.20, 0.05, 0.05]],
        vec![0, 1, 2],
        vec![[0, 1, 0, 0], [2, 3, 0, 0], [0, 1, 0, 0]],
        vec![[0.4, 0.4, 0.0, 0.0]; 3],
    ));
    let model_with_boots =
        Model::new(&ir, None, &[], None).expect("real skirt with boots produces cloth model");
    let hangs_with_boots = &model_with_boots
        .sheet()
        .expect("skirt stays detected")
        .hangs[0];
    assert_eq!(
        hangs_with_boots[v_pure_toe],
        Some(0.0),
        "pure toe vertex stays pinned even when separate boots exist"
    );
    assert!(
        hangs_with_boots[v_nihilus_hem].is_some_and(|s| s > 0.5),
        "shin-blended robe hem (Nihilus pattern) keeps hanging when separate boots exist: {:?}",
        hangs_with_boots[v_nihilus_hem]
    );
}

#[test]
fn zero_share_legs_skirt_piece_is_pruned() {
    approved_tests::init_stage_plugins();
    // Real skirt geometry with NO separate thighs, shins, or feet -> every
    // leg/foot bone is bare, so every vertex's share drops to 0 and the
    // entire inert piece is pruned instead of hijacking sway slots.
    let (mut ir, ids) = base_humanoid();
    let (pos, idx) = cylinder_strip(0.36, 0.95, 0.15, 6, 16, false);
    let joints = vec![ids.lthigh, ids.rthigh, ids.lshin, ids.rshin];
    let mut v_j = Vec::with_capacity(pos.len());
    let mut v_w = Vec::with_capacity(pos.len());
    for &p in &pos {
        let slot = match (p[2] > 0.54, p[0] < 0.0) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        };
        v_j.push([slot, 0, 0, 0]);
        v_w.push([1.0, 0.0, 0.0, 0.0]);
    }
    ir.meshes
        .push(skinned_mesh(&ir, ids.mesh_node, joints, pos, idx, v_j, v_w));

    let model = Model::new(&ir, None, &[], None);
    let skirt = model.as_ref().and_then(|m| m.sheet());
    assert!(
        skirt.is_none(),
        "a piece whose vertices all quantize to zero hang share must be pruned"
    );
}

#[test]
fn cloth_and_strands_ignore_floor_above_pelvis_during_drop() {
    approved_tests::init_stage_plugins();
    // Build a humanoid with a robe skirt hanging from pelvis-child robe bones.
    let (mut ir, ids) = base_humanoid();
    let robe_l1 = add_node(&mut ir, "robe_l1_g", Some(ids.pelvis), [-0.22, 0.0, 0.90]);
    let robe_l2 = add_node(&mut ir, "robe_l2_g", Some(robe_l1), [-0.24, 0.0, 0.50]);
    let robe_r1 = add_node(&mut ir, "robe_r1_g", Some(ids.pelvis), [0.22, 0.0, 0.90]);
    let robe_r2 = add_node(&mut ir, "robe_r2_g", Some(robe_r1), [0.24, 0.0, 0.50]);
    let (pos, idx) = cylinder_strip(0.32, 1.02, 0.25, 6, 12, false);
    let joints = vec![ids.pelvis, robe_l1, robe_l2, robe_r1, robe_r2];
    let mut v_j = Vec::with_capacity(pos.len());
    let mut v_w = Vec::with_capacity(pos.len());
    for &p in &pos {
        let slot = if p[2] > 0.95 {
            0
        } else if p[0] < 0.0 {
            if p[2] > 0.60 { 1 } else { 2 }
        } else if p[2] > 0.60 {
            3
        } else {
            4
        };
        v_j.push([slot, 0, 0, 0]);
        v_w.push([1.0, 0.0, 0.0, 0.0]);
    }
    ir.meshes
        .push(skinned_mesh(&ir, ids.mesh_node, joints, pos, idx, v_j, v_w));

    let model = Model::new(&ir, None, &[], None).expect("robe skirt builds a cloth model");
    let mut wearing = loose_wear::wearing::Wearing::new(&model);
    assert!(wearing.cloth.is_some(), "expected cloth sheet solver");

    let rest_locals: Vec<loose::Frame> = ir
        .nodes
        .iter()
        .map(|n| {
            loose::Frame::new(
                glam::Vec3::from_array(n.translation),
                glam::Quat::from_xyzw(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]),
            )
        })
        .collect();

    // Stand on a high ledge at z = 120.0.
    let mut locals = rest_locals.clone();
    wearing.step_locals(
        None,
        (
            loose::Frame::new(glam::Vec3::new(0.0, 0.0, 120.0), glam::Quat::IDENTITY),
            Some(120.0),
            0.0,
        ),
        &mut locals,
    );

    // Fall 3.5 m below the ledge while a stale floor height (120.0) is passed.
    for step in 1..=20 {
        let z = 120.0 - 3.5 * (step as f32 / 20.0);
        let mut locals = rest_locals.clone();
        wearing.step_locals(
            Some(1.0 / 30.0),
            (
                loose::Frame::new(glam::Vec3::new(0.0, 0.0, z), glam::Quat::IDENTITY),
                Some(120.0),
                0.0,
            ),
            &mut locals,
        );
    }

    let cloth = wearing.cloth.as_ref().expect("cloth");
    let pelvis_z = 116.5 + 1.05;
    let max_z = cloth
        .particles()
        .map(|(p, _)| p.z)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_z < pelvis_z + 1.0,
        "stale floor above pelvis stretched cloth upward to z={max_z:.3} (pelvis_z={pelvis_z:.3})"
    );
}

#[test]
fn strand_solver_ignores_floor_above_pelvis_during_drop() {
    approved_tests::init_stage_plugins();
    let (mut ir, ids) = base_humanoid();
    attach_chain(
        &mut ir,
        ids.torso,
        &[
            ("mrobe1_g", [0.0, -0.20, 1.36]),
            ("mrobe2_g", [0.0, -0.22, 0.85]),
            ("mrobe3_g", [0.0, -0.24, 0.35]),
        ],
    );
    let model = Model::new(&ir, None, &[], None).expect("cape chain builds a strand solver");
    let mut wearing = loose_wear::wearing::Wearing::new(&model);
    let rest_locals: Vec<loose::Frame> = ir
        .nodes
        .iter()
        .map(|n| {
            loose::Frame::new(
                glam::Vec3::from_array(n.translation),
                glam::Quat::from_xyzw(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]),
            )
        })
        .collect();

    let mut locals = rest_locals.clone();
    wearing.step_locals(
        None,
        (
            loose::Frame::new(glam::Vec3::new(0.0, 0.0, 120.0), glam::Quat::IDENTITY),
            Some(120.0),
            0.0,
        ),
        &mut locals,
    );

    for step in 1..=20 {
        let z = 120.0 - 3.5 * (step as f32 / 20.0);
        let mut locals = rest_locals.clone();
        wearing.step_locals(
            Some(1.0 / 30.0),
            (
                loose::Frame::new(glam::Vec3::new(0.0, 0.0, z), glam::Quat::IDENTITY),
                Some(120.0),
                0.0,
            ),
            &mut locals,
        );
    }

    if let Some(solver) = wearing.solver.as_ref() {
        let view = solver.view();
        let pelvis_z = view.anchor.translation.z;
        let max_z = view
            .positions
            .iter()
            .map(|&p| view.anchor.point(p).z)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_z < pelvis_z + 1.5,
            "stale floor above pelvis stretched cape strand upward to z={max_z:.3} (pelvis_z={pelvis_z:.3})"
        );
    } else if let Some(cloth) = wearing.cloth.as_ref() {
        let pelvis_z = 116.5 + 1.05;
        let max_z = cloth
            .particles()
            .map(|(p, _)| p.z)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_z < pelvis_z + 1.5,
            "stale floor above pelvis stretched cape cloth upward to z={max_z:.3} (pelvis_z={pelvis_z:.3})"
        );
    } else {
        panic!("expected either strand or cloth solver for cape chain");
    }
}

#[test]
fn cloth_respects_standing_and_lying_floor_within_pelvis_slack() {
    approved_tests::init_stage_plugins();
    let (mut ir, ids) = base_humanoid();
    let robe_l1 = add_node(&mut ir, "robe_l1_g", Some(ids.pelvis), [-0.22, 0.0, 0.90]);
    let robe_l2 = add_node(&mut ir, "robe_l2_g", Some(robe_l1), [-0.24, 0.0, 0.25]);
    let robe_r1 = add_node(&mut ir, "robe_r1_g", Some(ids.pelvis), [0.22, 0.0, 0.90]);
    let robe_r2 = add_node(&mut ir, "robe_r2_g", Some(robe_r1), [0.24, 0.0, 0.25]);
    let (pos, idx) = cylinder_strip(0.32, 1.02, 0.02, 6, 12, false);
    let joints = vec![ids.pelvis, robe_l1, robe_l2, robe_r1, robe_r2];
    let mut v_j = Vec::with_capacity(pos.len());
    let mut v_w = Vec::with_capacity(pos.len());
    for &p in &pos {
        let slot = if p[2] > 0.95 {
            0
        } else if p[0] < 0.0 {
            if p[2] > 0.55 { 1 } else { 2 }
        } else if p[2] > 0.55 {
            3
        } else {
            4
        };
        v_j.push([slot, 0, 0, 0]);
        v_w.push([1.0, 0.0, 0.0, 0.0]);
    }
    ir.meshes
        .push(skinned_mesh(&ir, ids.mesh_node, joints, pos, idx, v_j, v_w));

    let model = Model::new(&ir, None, &[], None).expect("robe skirt builds a cloth model");
    let rest_locals: Vec<loose::Frame> = ir
        .nodes
        .iter()
        .map(|n| {
            loose::Frame::new(
                glam::Vec3::from_array(n.translation),
                glam::Quat::from_xyzw(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]),
            )
        })
        .collect();

    // Standing body: floor at z = 0.20 (hem starts at 0.02, well below floor).
    let mut standing = loose_wear::wearing::Wearing::new(&model);
    let mut locals = rest_locals.clone();
    standing.step_locals(
        None,
        (
            loose::Frame::new(glam::Vec3::ZERO, glam::Quat::IDENTITY),
            Some(0.20),
            0.0,
        ),
        &mut locals,
    );
    for _ in 0..10 {
        let mut locals = rest_locals.clone();
        standing.step_locals(
            Some(1.0 / 60.0),
            (
                loose::Frame::new(glam::Vec3::ZERO, glam::Quat::IDENTITY),
                Some(0.20),
                0.0,
            ),
            &mut locals,
        );
    }
    let min_standing_z = standing
        .cloth
        .as_ref()
        .expect("cloth")
        .particles()
        .filter(|&(_, free)| free)
        .map(|(p, _)| p.z)
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_standing_z >= 0.20 + 0.005,
        "standing robe hem fell through floor: min_z={min_standing_z:.4} < 0.205"
    );

    // Lying body whose pelvis dips 0.10 m below the floor (within FLOOR_ABOVE_ANCHOR = 0.25 m):
    // floor must still keep free cloth particles from dropping through the ground.
    let mut lying = loose_wear::wearing::Wearing::new(&model);
    let lying_rot = glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let lying_frame = loose::Frame::new(glam::Vec3::new(0.0, 0.0, -0.10), lying_rot);
    let mut locals = rest_locals.clone();
    lying.step_locals(None, (lying_frame, Some(0.0), 0.0), &mut locals);
    for _ in 0..15 {
        let mut locals = rest_locals.clone();
        lying.step_locals(Some(1.0 / 60.0), (lying_frame, Some(0.0), 0.0), &mut locals);
    }
    let min_lying_z = lying
        .cloth
        .as_ref()
        .expect("cloth")
        .particles()
        .filter(|&(_, free)| free)
        .map(|(p, _)| p.z)
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_lying_z >= 0.005,
        "lying robe fell through floor despite pelvis within slack: min_z={min_lying_z:.4}"
    );
}

/// The strand solver moves Mission's lekku, which hang on a skinned mesh of
/// the head model. Of a new head's hair it moves the ponytails and the strands
/// that hang free, and leaves the hair that lies on the head alone.
#[test]
fn only_the_free_hair_of_a_new_head_is_a_strand() {
    approved_tests::init_stage_plugins();
    let head = |hair: &str| {
        let (mut model, _) = base_humanoid();
        let at = |model: &ModelIr, name: &str| model.node_index(name).expect("the node is there");
        let (neck, skull) = (at(&model, "neck_g"), at(&model, "head_g"));
        let node = add_node(&mut model, hair, Some(skull), [0.0, -0.02, 1.62]);
        let mesh = skinned_mesh(
            &model,
            node,
            vec![skull, neck],
            vec![[0.0, -0.1, 1.6], [0.02, -0.1, 1.6], [0.0, -0.1, 1.4]],
            vec![0, 1, 2],
            vec![[0, 0, 0, 0], [0, 0, 0, 0], [1, 0, 0, 0]],
            vec![[1.0, 0.0, 0.0, 0.0]; 3],
        );
        model.meshes.push(mesh);
        model
    };
    let (body, _) = base_humanoid();
    let moved = |hair: &str| loose_wear::hair::has_locks(&body, Some(&head(hair)));
    assert!(moved("MissionHair"), "the solver no longer moves lekku");
    assert!(!moved("hd_hair"), "the solver moves the hair of a new head");
    assert!(!moved("hd_hair_p1"), "the solver moves a part of that hair");
    assert!(
        moved("hd_tress"),
        "the solver leaves a new head's ponytails alone"
    );
}

/// Hair of a new head that lies on the nape keeps following the lower neck as
/// the skin under it does. Only the neck bone's share lets a point swing.
#[test]
fn hair_on_the_nape_bends_with_the_skin() {
    approved_tests::init_stage_plugins();
    let (body, _) = base_humanoid();
    let mut body = body;
    let neck = body.node_index("neck_g").expect("the body has a neck");
    add_node(&mut body, "headhook", Some(neck), [0.0, -0.02, 1.62]);
    let mut head = ModelIr {
        name: "p_test".to_string(),
        nodes: Vec::new(),
        ..base_humanoid().0
    };
    let root = add_node(&mut head, "p_test", None, [0.0, 0.0, 0.0]);
    let low = add_node(&mut head, "necklwr_g", Some(root), [0.0, 0.0, -0.10]);
    let neck = add_node(&mut head, "neck_g", Some(low), [0.0, 0.0, -0.05]);
    let skull = add_node(&mut head, "head_g", Some(neck), [0.0, 0.0, 0.0]);
    let node = add_node(&mut head, "hd_tress", Some(root), [0.0, 0.0, 0.0]);
    // A strip from the nape down. The shares are those of the lower neck, the
    // neck and the head.
    let mut places = Vec::new();
    let mut shares = Vec::new();
    let mut triangles = Vec::new();
    for k in 0..=10u32 {
        let free = (k as f32 - 3.0).max(0.0) / 7.0;
        let lies = if k < 5 { 0.4 } else { 0.0 };
        for x in [0.0, 0.004] {
            places.push([x, -0.06, 0.02 - 0.015 * k as f32]);
            shares.push([lies * (1.0 - free), free, (1.0 - lies) * (1.0 - free), 0.0]);
        }
        if k > 0 {
            let v = places.len() as u32;
            triangles.extend([v - 4, v - 3, v - 2, v - 3, v - 1, v - 2]);
        }
    }
    let count = places.len();
    let mesh = skinned_mesh(
        &head,
        node,
        vec![low, neck, skull],
        places,
        triangles,
        vec![[0, 1, 2, 0]; count],
        shares.clone(),
    );
    head.meshes.push(mesh);
    let model = Model::new(&body, Some(&head), &[], None).expect("the strip is a strand");
    let hair = model.hair.as_ref().expect("the strip is a strand");
    let loose_wear::hair::Drawn::Skinned(own) = &hair.locks[0].drawn else {
        panic!("the strip is not a skinned lock");
    };
    for (v, &[lies, free, head, _]) in shares.iter().enumerate() {
        let carried = hair.tresses.carried(0, v);
        let swings: f32 = carried.map_or(0.0, |all| all.iter().map(|&(_, share)| share).sum());
        assert!(
            swings <= free + 1e-4,
            "vertex {v} swings by {swings} of {free}"
        );
        let held = own.held[v];
        let of = |joint: u16| -> f32 {
            (held.iter().filter(|&&(j, _)| j == joint))
                .map(|&(_, share)| share)
                .sum()
        };
        assert!((of(0) - lies).abs() < 1e-6 && (of(2) - head).abs() < 1e-6);
    }
}

/// The cards of a braid move as one strand, also a card that nothing holds
/// to the head. A second braid beside it is a strand of its own.
#[test]
fn the_cards_of_a_braid_are_one_strand() {
    // A card 4 mm wide that hangs from `top` to `end` at `x`, both in metres.
    let mut lock = loose::Lock {
        node: 0,
        positions: Vec::new(),
        normals: Vec::new(),
        triangles: Vec::new(),
        freedom: Vec::new(),
        solid: true,
        bundle: 0.008,
    };
    let mut card = |x: f32, top: f32, end: f32| {
        let steps = 10;
        for k in 0..=steps {
            let z = top + (end - top) * k as f32 / steps as f32;
            for side in [0.0, 0.004] {
                lock.positions.push(glam::Vec3::new(x + side, 0.0, z));
                lock.normals.push(glam::Vec3::Y);
                lock.freedom.push(if z > -0.001 { 0.0 } else { 1.0 });
            }
            if k > 0 {
                let v = lock.positions.len() as u32;
                lock.triangles.push([v - 4, v - 3, v - 2]);
                lock.triangles.push([v - 3, v - 1, v - 2]);
            }
        }
    };
    for x in [0.0, 0.06] {
        card(x, 0.0, -0.15);
        card(x + 0.006, 0.0, -0.15);
        card(x + 0.003, -0.08, -0.18);
    }
    let skeleton = loose::Skeleton {
        parents: vec![None],
        rest: vec![loose::Frame::IDENTITY],
        anchor: 0,
    };
    let strands = |bundle: f32| {
        let lock = loose::Lock {
            bundle,
            ..lock.clone()
        };
        let hair = loose::Hair::default();
        loose::Tresses::new(&[lock], &skeleton, None, hair, loose::Settings::default())
            .expect("the lock is well made")
            .expect("it swings")
            .strands()
    };
    assert_eq!(
        strands(0.0),
        4,
        "each held card is a strand without a bundle"
    );
    assert_eq!(strands(0.008), 2, "each braid is one strand");
}

/// The metal band around a ponytail is a mesh of its own that nothing holds.
/// It rides on the ponytail as one stiff piece, and only part of the way.
#[test]
fn a_band_rides_on_its_ponytail_in_one_piece() {
    // A flat tail 15 cm long, and a ring 12 mm wide around it below its root.
    let mut tail = loose::Lock {
        node: 0,
        positions: Vec::new(),
        normals: Vec::new(),
        triangles: Vec::new(),
        freedom: Vec::new(),
        solid: true,
        bundle: 0.008,
    };
    for k in 0..=15u32 {
        for side in [-0.003, 0.003] {
            (tail.positions).push(glam::Vec3::new(side, 0.0, -0.01 * k as f32));
            tail.normals.push(glam::Vec3::Y);
            tail.freedom.push(if k == 0 { 0.0 } else { 1.0 });
        }
        if k > 0 {
            let v = 2 * k;
            tail.triangles.push([v - 2, v - 1, v]);
            tail.triangles.push([v - 1, v + 1, v]);
        }
    }
    let mut band = loose::Lock {
        positions: Vec::new(),
        normals: Vec::new(),
        triangles: Vec::new(),
        freedom: Vec::new(),
        ..tail.clone()
    };
    for k in 0..8u32 {
        let (y, x) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        for z in [-0.05, -0.07] {
            band.positions
                .push(glam::Vec3::new(0.012 * x, 0.012 * y, z));
            band.normals.push(glam::Vec3::new(x, y, 0.0));
            band.freedom.push(0.4);
        }
        let (a, b) = (2 * k, 2 * ((k + 1) % 8));
        band.triangles.push([a, a + 1, b]);
        band.triangles.push([b, a + 1, b + 1]);
    }
    let skeleton = loose::Skeleton {
        parents: vec![None],
        rest: vec![loose::Frame::IDENTITY],
        anchor: 0,
    };
    let tresses = loose::Tresses::new(
        &[tail, band.clone()],
        &skeleton,
        None,
        loose::Hair::default(),
        loose::Settings::default(),
    )
    .expect("the locks are well made")
    .expect("the tail swings");
    assert_eq!(tresses.strands(), 1, "the band is no strand of its own");
    let carried = tresses.carried(1, 0).expect("the tail carries the band");
    let share: f32 = carried.iter().map(|&(_, share)| share).sum();
    assert!((share - 0.4).abs() < 1e-4);
    for vertex in 1..band.positions.len() {
        assert_eq!(tresses.carried(1, vertex), Some(carried), "the band bends");
    }
    let mut tress = loose::Tress::new(std::sync::Arc::new(tresses));
    tress.set_wind(glam::Vec3::new(8.0, 0.0, 0.0));
    let rest = loose::Frame::IDENTITY;
    for _ in 0..120 {
        tress.step(1.0 / 60.0, rest, &[rest], None);
    }
    let drawn = tress.drawn();
    let tip = drawn[0].last().expect("the tail has a tip").0.x;
    let middle = |points: &[(glam::Vec3, glam::Vec3)]| {
        points.iter().map(|&(at, _)| at.x).sum::<f32>() / points.len() as f32
    };
    let moved = middle(&drawn[1]);
    assert!(tip > 0.03, "the wind hardly lifts the tail: {tip}");
    assert!(
        moved > 0.001 && moved < 0.5 * tip,
        "the band moves {moved} and the tip {tip}"
    );
}

/// The hair that runs through a metal band moves exactly as the band does,
/// so it never comes out through the metal. Below the band it is free again.
#[test]
fn hair_stays_inside_its_band() {
    use glam::Vec3;
    // Eight cards 15 cm long around one middle, each 8 mm from it, with
    // different lengths, so that each has its points at other heights.
    let empty = loose::Lock {
        node: 0,
        positions: Vec::new(),
        normals: Vec::new(),
        triangles: Vec::new(),
        freedom: Vec::new(),
        solid: true,
        bundle: 0.008,
    };
    let around = |k: u32| {
        let (y, x) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        Vec3::new(x, y, 0.0)
    };
    let mut tail = empty.clone();
    for card in 0..8u32 {
        let out = around(card);
        let side = 0.002 * Vec3::Z.cross(out);
        for k in 0..=20u32 {
            let deep = (0.0075 - 0.0002 * card as f32) * k as f32;
            for at in [0.008 * out - side, 0.008 * out + side] {
                tail.positions.push(at - deep * Vec3::Z);
                tail.normals.push(out);
                tail.freedom.push(if k == 0 { 0.0 } else { 0.3 + deep });
            }
            if k > 0 {
                let v = tail.positions.len() as u32;
                tail.triangles.push([v - 4, v - 3, v - 2]);
                tail.triangles.push([v - 3, v - 1, v - 2]);
            }
        }
    }
    let mut band = empty;
    const HALF: f32 = 0.0105;
    const MIDDLE: f32 = -0.05;
    for k in 0..8u32 {
        for z in [MIDDLE + HALF, MIDDLE - HALF] {
            band.positions.push(0.011 * around(k) + z * Vec3::Z);
            band.normals.push(around(k));
            band.freedom.push(0.3);
        }
        let (a, b) = (2 * k, 2 * ((k + 1) % 8));
        band.triangles.push([a, a + 1, b]);
        band.triangles.push([b, a + 1, b + 1]);
    }
    let rest = loose::Frame::IDENTITY;
    let skeleton = loose::Skeleton {
        parents: vec![None],
        rest: vec![rest],
        anchor: 0,
    };
    let locks = [tail.clone(), band];
    let (hair, settings) = (loose::Hair::default(), loose::Settings::default());
    let tresses = loose::Tresses::new(&locks, &skeleton, None, hair, settings)
        .expect("the locks are well made")
        .expect("the tail swings");
    let metal = tresses.carried(1, 0).expect("the tail carries the band");
    let (mut inside, mut below) = (0, 0);
    for (vertex, at) in tail.positions.iter().enumerate() {
        let off = |one: [(usize, f32); 3]| {
            (0..tresses.points())
                .map(|node| {
                    let of = |all: &[(usize, f32)]| {
                        (all.iter().filter(|&&(n, _)| n == node))
                            .map(|&(_, share)| share)
                            .sum::<f32>()
                    };
                    (of(&one) - of(&metal)).abs()
                })
                .sum::<f32>()
        };
        let Some(carried) = tresses.carried(0, vertex) else {
            continue;
        };
        if (at.z - MIDDLE).abs() <= HALF {
            inside += 1;
            assert!(off(carried) < 1e-4, "hair at {at} moves inside its band");
        } else if at.z < MIDDLE - 5.0 * HALF {
            below += 1;
            assert!(off(carried) > 0.1, "hair at {at} is stuck to the band");
        }
    }
    assert!(inside > 30 && below > 30, "{inside} inside, {below} below");
}

/// A ponytail that hangs beside the lower edge of a neck sways as calmly at
/// every height of that edge. A strand point just below the edge once took the
/// neck for farther away than it was. The neck then threw the ponytail out
/// again and again.
#[test]
fn a_ponytail_at_the_edge_of_the_neck_sways_calmly() {
    use glam::Vec3;
    use loose::Frame;
    const NECK: f32 = 0.05;
    const RING: u32 = 8;
    let around = |k: u32, count: u32| (k as f32 / count as f32 * std::f32::consts::TAU).sin_cos();
    // A ponytail 3 cm thick and 20 cm long that hangs close behind the neck.
    let mut tail = loose::Lock {
        node: 0,
        positions: Vec::new(),
        normals: Vec::new(),
        triangles: Vec::new(),
        freedom: Vec::new(),
        solid: true,
        bundle: 0.008,
    };
    for row in 0..=20u32 {
        for k in 0..RING {
            let (y, x) = around(k, RING);
            let level = Vec3::new(x, y, 0.0);
            let middle = Vec3::new(0.0, -NECK - 0.010, 0.12 - 0.01 * row as f32);
            tail.positions.push(middle + 0.015 * level);
            tail.normals.push(level);
            tail.freedom.push(if row == 0 { 0.0 } else { 1.0 });
            if row > 0 {
                let (a, b) = (row * RING + k, row * RING + (k + 1) % RING);
                tail.triangles.push([a - RING, b - RING, a]);
                tail.triangles.push([b - RING, b, a]);
            }
        }
    }
    let rest = Frame::IDENTITY;
    let skeleton = loose::Skeleton {
        parents: vec![None],
        rest: vec![rest],
        anchor: 0,
    };
    // How fast the tip moves (m/s) beside a neck whose lower edge lies at
    // `edge` behind it and is higher on one side than on the other.
    let speed = |edge: f32| {
        let at = |k: u32, top: bool| {
            let (y, x) = around(k, 32);
            let low = edge + 0.02 * x;
            Vec3::new(NECK * x, NECK * y, if top { 0.2 } else { low })
        };
        let neck = (0..32).flat_map(|k| {
            let [a, b] = [at(k, false), at(k + 1, false)];
            let [c, d] = [at(k, true), at(k + 1, true)];
            [[a, b, c], [b, d, c]]
        });
        let place = Frame::new(Vec3::Z * (edge - 0.02), glam::Quat::IDENTITY);
        let own = neck.map(|corners| corners.map(|p| p - place.translation));
        let mut body = loose::Body::default();
        body.relieve(loose::Relief::new(0, place, 0.2 - place.translation.z, own).expect("a neck"));
        let settings = loose::Settings {
            hair: true,
            ..loose::Settings::default()
        };
        let locks = [tail.clone()];
        let hair = loose::Hair::default();
        let tresses = loose::Tresses::new(&locks, &skeleton, Some(body), hair, settings)
            .expect("the ponytail is well made")
            .expect("it swings");
        let mut tress = loose::Tress::new(std::sync::Arc::new(tresses));
        tress.set_wind(Vec3::new(0.5, 2.0, 0.0));
        let (mut sum, mut was) = (0.0, Vec3::ZERO);
        for frame in 0..420 {
            tress.step(1.0 / 60.0, rest, &[rest], None);
            let tip = tress.drawn()[0].last().expect("the ponytail has a tip").0;
            if frame >= 120 {
                sum += (tip.distance(was) * 60.0).powi(2);
            }
            was = tip;
        }
        (sum / 300.0).sqrt()
    };
    let speeds: Vec<f32> = (0..40).map(|k| speed(0.001 * k as f32)).collect();
    let most = speeds.iter().copied().fold(0.0, f32::max);
    assert!(most < 0.03, "a ponytail flails: {speeds:.3?}");
}
