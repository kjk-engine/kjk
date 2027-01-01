//! Bones that a body shares with its clothes (`character_gen::dressing`,
//! docs/CLOTHES.md). The tests make small models of their own.

use asset_odyssey::model::{IDENTITY, Matrix, MeshIr, ModelIr, NodeIr, SkinIr, invert_rigid};
use character_gen::dressing::{REST_LIMIT, add_outfit, rest_apart, to_mat4};
use character_gen::shape::settle_worlds;
use glam::Vec3;

/// A mesh of one point at `point`, at the node `node`. It lists the
/// `bones` with their shares.
fn mesh(nodes: &[NodeIr], node: usize, point: [f32; 3], bones: &[(usize, f32)]) -> MeshIr {
    let binds: Vec<Matrix> = (bones.iter())
        .map(|(bone, _)| invert_rigid(&nodes[*bone].world))
        .collect();
    let mut weights = [0.0; 4];
    for (weight, (_, share)) in weights.iter_mut().zip(bones) {
        *weight = *share;
    }
    MeshIr {
        node,
        positions: vec![point],
        normals: vec![[0.0, 0.0, 1.0]],
        uv1: Vec::new(),
        uv2: Vec::new(),
        indices: vec![0; 3],
        texture: None,
        lightmap: None,
        transparency_hint: 0,
        skinned: true,
        shadow: true,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: Some(SkinIr {
            joints: bones.iter().map(|(bone, _)| *bone).collect(),
            rest_inverse_binds: binds.clone(),
            inverse_binds: binds,
            vertex_joints: vec![[0, 1, 2, 3]],
            vertex_weights: vec![weights],
        }),
        dangly: None,
        referenced: false,
    }
}

/// A trunk that is turned by a quarter, a neck at the place `neck` in the
/// space of the trunk, and a bone below the neck. The mesh `name` hangs on
/// `bones`.
fn model(name: &str, neck: [f32; 3], bones: &[(usize, f32)]) -> ModelIr {
    let node = |name: &str, parent, translation, rotation| NodeIr {
        name: name.into(),
        parent,
        translation,
        rotation,
        world: IDENTITY,
        animated: true,
    };
    let (half, still) = (0.5f32.sqrt(), [0.0, 0.0, 0.0, 1.0]);
    let mut ir = ModelIr {
        id: 0,
        name: name.into(),
        supermodel: None,
        nodes: vec![
            node("root", None, [0.0; 3], still),
            node("trunk", Some(0), [0.0, 0.1, 1.1], [half, 0.0, 0.0, half]),
            node("neck_g", Some(1), neck, still),
            node("below", Some(2), [0.0, 0.05, 0.0], still),
            node(name, Some(0), [0.0; 3], still),
        ],
        meshes: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    };
    settle_worlds(&mut ir);
    ir.meshes = vec![mesh(&ir.nodes, 4, [0.03, 0.05, 1.5], bones)];
    ir
}

/// Where the bones put the only point of a mesh.
fn drawn(ir: &ModelIr, mesh: usize) -> Vec3 {
    let mesh = &ir.meshes[mesh];
    let skin = mesh.skin.as_ref().unwrap();
    let point = Vec3::from_array(mesh.positions[0]);
    (skin.joints.iter().zip(&skin.inverse_binds))
        .zip(skin.vertex_weights[0])
        .map(|((bone, bind), share)| {
            let own = to_mat4(&ir.nodes[*bone].world) * to_mat4(bind);
            own.transform_point3(point) * share
        })
        .sum()
}

const OLD: [f32; 3] = [0.0, 0.3, 0.0];
const NEW: [f32; 3] = [0.0, 0.35, -0.036];

#[test]
fn a_bone_that_only_clothes_use_rests_where_the_outfit_has_it() {
    // The skin lists the neck, but no point of it hangs there.
    let mut body = model("skin", OLD, &[(1, 1.0), (2, 0.0)]);
    let collar = model("of_collar", NEW, &[(1, 0.25), (2, 0.75)]);
    let below = body.nodes[3].world;
    let at = add_outfit(&mut body, &collar).unwrap();
    assert!(rest_apart(&body.nodes[2].world, &collar.nodes[2].world) < 1e-6);
    assert!(drawn(&body, at.start).distance(Vec3::new(0.03, 0.05, 1.5)) < 1e-6);
    assert!(rest_apart(&body.nodes[3].world, &below) < 1e-6);
    // The sliders work out all places again from the places of the nodes in
    // the space of the node above them.
    let kept = body.clone();
    settle_worlds(&mut body);
    for (now, old) in body.nodes.iter().zip(&kept.nodes) {
        assert!(rest_apart(&now.world, &old.world) < 1e-6, "{}", old.name);
    }
}

#[test]
fn a_bone_under_the_skin_of_the_body_stays() {
    let mut body = model("skin", OLD, &[(1, 0.5), (2, 0.5)]);
    let before = body.clone();
    add_outfit(&mut body, &model("of_collar", NEW, &[(2, 1.0)])).unwrap();
    assert_eq!(body.nodes[2].world, before.nodes[2].world);
    assert_eq!(drawn(&body, 0), drawn(&before, 0));
}

#[test]
fn two_outfits_must_have_a_bone_at_the_same_place() {
    let mut body = model("skin", OLD, &[(1, 1.0)]);
    add_outfit(&mut body, &model("of_shirt", NEW, &[(2, 1.0)])).unwrap();
    let near = [NEW[0], NEW[1], NEW[2] + 0.5 * REST_LIMIT];
    add_outfit(&mut body, &model("of_scarf", near, &[(2, 1.0)])).unwrap();
    let far = [NEW[0], NEW[1], NEW[2] + 2.0 * REST_LIMIT];
    let count = body.meshes.len();
    let why = add_outfit(&mut body, &model("of_coat", far, &[(2, 1.0)])).unwrap_err();
    assert!(why.contains("neck_g") && why.contains("0.2 mm"), "{why}");
    assert_eq!(body.meshes.len(), count);
}
