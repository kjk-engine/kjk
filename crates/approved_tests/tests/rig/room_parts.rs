//! A room's parts (`game::replacement`, `rooms/<room>/<part>.glb`): a room
//! with no parts draws as its own file says, the parts replace, hide and add
//! meshes after the room's own file in the order of their names, the later
//! of two files that replace one mesh wins, a part that does not fit is left
//! out, a file over the one ceiling of triangles is left out, and no
//! part applies where no bake lights the area, as under Classic lighting.
//! `kjk room-part` hides a node's meshes and adds a file's meshes in their
//! place, each with its own rectangle of the part's new lightmap.
//! A generated trunk keeps the facts its file gives, and two loads of one
//! room share its replacement.
//!
//! Proposed 2026-12-18, approved 2026-12-21, but for
//! `two_loads_of_a_room_share_its_replacement`, proposed 2026-12-22,
//! awaiting approval. Built only with `--features rig`, as it reads the
//! game's library.

use std::path::PathBuf;
use std::sync::Arc;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use kjk_game::area_data::AreaData;
use kjk_game::level_data::LevelData;
use kjk_game::model_glb::{GlbMesh, write_glb};
use kjk_game::replacement::{MOST_TRIANGLES, draw_meshes, new_lightmaps, unbaked_meshes};
use record::ModSource;
use serde_json::{Value, json};

/// A scratch mod folder, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir =
            std::env::temp_dir().join(format!("kjk-room-parts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    // LevelData has private fields, so it cannot be built with `..Default::default()`.
    #[allow(clippy::field_reassign_with_default)]
    fn area_data(&self) -> AreaData {
        let mut level_data = LevelData::default();
        level_data.mods = vec![ModSource::Dir(self.0.clone())];
        AreaData::load(&level_data, "area")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn node(name: &str) -> NodeIr {
    NodeIr {
        name: name.into(),
        parent: None,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: IDENTITY,
        animated: false,
    }
}

fn mesh(node: usize, texture: &str, lightmap: Option<&str>) -> MeshIr {
    MeshIr {
        node,
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: if lightmap.is_some() {
            vec![[0.0; 2]; 3]
        } else {
            Vec::new()
        },
        indices: vec![0, 1, 2],
        texture: Some(texture.into()),
        lightmap: lightmap.map(str::to_string),
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        dangly: None,
        referenced: false,
        skin: None,
    }
}

/// A room of a floor (mesh 0) and a tree (mesh 1).
fn room(name: &str) -> ModelIr {
    ModelIr {
        id: 0,
        name: name.into(),
        supermodel: None,
        nodes: vec![node("floor"), node("bigtree_01")],
        meshes: vec![
            mesh(0, "dxn_grs6", None),
            mesh(1, "dxn_clif3", Some("room_lm0")),
        ],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

/// `triangles` triangles in a row, `x` metres along.
fn strip(name: &str, material: &str, extras: Value, triangles: usize, x: f32) -> GlbMesh {
    let mut glb = GlbMesh {
        name: name.into(),
        material: material.into(),
        extras,
        ..Default::default()
    };
    for t in 0..triangles {
        let at = t as f32 * 0.01;
        for p in [
            [x + at, 0.0, 0.0],
            [x + at + 0.01, 0.0, 0.0],
            [x + at, 1.0, 0.0],
        ] {
            glb.indices.push(glb.positions.len() as u32);
            glb.positions.push(p);
            glb.normals.push([0.0, 0.0, 1.0]);
            glb.uv1.push([0.0; 2]);
            glb.uv2.push([0.5; 2]);
        }
    }
    glb
}

/// What a mesh draws: its node, corners, triangles, texture and lightmap.
type Shape = (
    usize,
    Vec<[f32; 3]>,
    Vec<u32>,
    Option<String>,
    Option<String>,
);

fn shape(mesh: &MeshIr) -> Shape {
    (
        mesh.node,
        mesh.positions.clone(),
        mesh.indices.clone(),
        mesh.texture.clone(),
        mesh.lightmap.clone(),
    )
}

fn shapes(meshes: &[MeshIr]) -> Vec<Shape> {
    meshes.iter().map(shape).collect()
}

fn file(meshes: &[GlbMesh]) -> Vec<u8> {
    write_glb(meshes, json!({}))
}

/// The room file that moves the floor 5 metres along.
fn floor_file() -> Vec<u8> {
    file(&[strip("floor", "dxn_grs6|", json!({"kjk_index": 0}), 1, 5.0)])
}

fn hide_tree() -> GlbMesh {
    GlbMesh {
        name: "hide".into(),
        extras: json!({"kjk_index": 1}),
        ..Default::default()
    }
}

#[test]
fn a_room_without_parts_draws_as_before() {
    let ir = room("room_a");
    let none = Folder::new("none");
    assert!(
        draw_meshes(&none.area_data(), &ir, true).is_none(),
        "no file, so the room's own meshes"
    );
    let alone = Folder::new("alone");
    alone.put("rooms/room_a.glb", &floor_file());
    let before = draw_meshes(&alone.area_data(), &ir, true).expect("the room's file fits");
    let beside = Folder::new("beside");
    beside.put("rooms/room_a.glb", &floor_file());
    beside.put("rooms/room_b/trunks.glb", &file(&[hide_tree()]));
    beside.put("models/room_a/trunks.glb", &file(&[hide_tree()]));
    beside.put("rooms/room_a/deeper/trunks.glb", &file(&[hide_tree()]));
    let after = draw_meshes(&beside.area_data(), &ir, true).expect("the room's file fits");
    assert_eq!(
        shapes(&before),
        shapes(&after),
        "another room's part, a model's folder and a deeper folder change nothing"
    );
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].positions[0], [5.0, 0.0, 0.0]);
    assert_eq!(shape(&after[1]), shape(&ir.meshes[1]));
}

#[test]
fn parts_hide_and_add_after_the_room_file() {
    let ir = room("room_c");
    let folder = Folder::new("parts");
    folder.put("rooms/room_c.glb", &floor_file());
    let trunk = strip(
        "trunk",
        "dxn_clif3|room_c_tr",
        json!({"kjk_add": true, "template": 1}),
        3,
        0.0,
    );
    folder.put("rooms/room_c/trunks.glb", &file(&[hide_tree(), trunk]));
    let drawn =
        draw_meshes(&folder.area_data(), &ir, true).expect("the room's file and its part fit");
    assert_eq!(drawn.len(), 3);
    assert_eq!(
        drawn[0].positions[0],
        [5.0, 0.0, 0.0],
        "the room's file still moves the floor"
    );
    assert!(drawn[1].indices.is_empty(), "the part hides the tree");
    assert_eq!(
        drawn[2].node, 1,
        "the added trunk stands on the tree's node"
    );
    assert_eq!(drawn[2].indices.len(), 9);
    assert_eq!(drawn[2].lightmap.as_deref(), Some("room_c_tr"));
    let new = new_lightmaps(&ir, &drawn);
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].name, "room_c_tr");
    let only_part = Folder::new("only-part");
    only_part.put("rooms/room_c/trunks.glb", &file(&[hide_tree()]));
    let drawn = draw_meshes(&only_part.area_data(), &ir, true).expect("a part with no room file");
    assert_eq!(shape(&drawn[0]), shape(&ir.meshes[0]));
    assert!(drawn[1].indices.is_empty());
}

#[test]
fn the_later_part_wins() {
    let ir = room("room_d");
    let folder = Folder::new("later");
    let moved = |x: f32| file(&[strip("floor", "dxn_grs6|", json!({"kjk_index": 0}), 1, x)]);
    folder.put("rooms/room_d/b.glb", &moved(7.0));
    folder.put("rooms/room_d/a.glb", &moved(3.0));
    let drawn = draw_meshes(&folder.area_data(), &ir, true).expect("both parts fit");
    assert_eq!(
        drawn[0].positions[0],
        [7.0, 0.0, 0.0],
        "b comes after a, so b's floor is drawn"
    );
}

#[test]
fn a_part_that_does_not_fit_is_left_out() {
    let ir = room("room_e");
    let folder = Folder::new("unfit");
    folder.put("rooms/room_e.glb", &floor_file());
    folder.put(
        "rooms/room_e/broken.glb",
        &file(&[GlbMesh {
            name: "far".into(),
            extras: json!({"kjk_index": 9}),
            ..Default::default()
        }]),
    );
    let drawn = draw_meshes(&folder.area_data(), &ir, true).expect("the room's file fits");
    assert_eq!(drawn.len(), 2);
    assert_eq!(drawn[0].positions[0], [5.0, 0.0, 0.0]);
    assert_eq!(
        shape(&drawn[1]),
        shape(&ir.meshes[1]),
        "the broken part changes nothing"
    );
}

/// A mesh of `triangles` triangles on the same three corners, so that a
/// very big mesh is made and read quickly. Its 300,000 corners are 12 MB.
fn heap(extras: Value, triangles: usize) -> GlbMesh {
    let mut glb = strip("heap", "dxn_clif3|", extras, 100_000, 0.0);
    glb.indices = [0, 1, 2].repeat(triangles);
    glb
}

#[test]
fn every_file_has_one_ceiling() {
    let ir = room("room_f");
    let added = |triangles| file(&[hide_tree(), heap(json!({"kjk_add": true, "template": 1}), triangles)]);
    // The room has 2 triangles of its own. 700,000 is far more than any
    // multiple of that, and more than the sandcrawler's whole mesh holds.
    let big = Folder::new("big");
    big.put("rooms/room_f.glb", &added(700_000));
    let most = added(MOST_TRIANGLES);
    assert!(most.len() > 32 << 20, "the file is over the limit of a packed mod");
    big.put("rooms/room_f/trunks.glb", &most);
    let drawn = draw_meshes(&big.area_data(), &ir, true).expect("both files are under the ceiling");
    assert_eq!(drawn[2].indices.len(), 700_000 * 3, "the room's file is drawn whole");
    assert_eq!(drawn[3].indices.len(), MOST_TRIANGLES * 3, "each file is counted by itself");
    let over = Folder::new("over");
    over.put("rooms/room_f/trunks.glb", &added(MOST_TRIANGLES + 1));
    assert!(draw_meshes(&over.area_data(), &ir, true).is_none(), "a file over {MOST_TRIANGLES} triangles is refused");
    let models = Folder::new("models");
    models.put("models/room_f.glb", &added(700_000));
    let drawn = draw_meshes(&models.area_data(), &ir, false).expect("a model has the same ceiling");
    assert_eq!(drawn[2].indices.len(), 700_000 * 3);
    let over_model = Folder::new("over-model");
    over_model.put("models/room_f.glb", &added(MOST_TRIANGLES + 1));
    assert!(draw_meshes(&over_model.area_data(), &ir, false).is_none(), "and is refused over it");
}

#[test]
fn parts_never_apply_without_a_bake() {
    let ir = room("room_g");
    let folder = Folder::new("unbaked");
    folder.put("rooms/room_g.glb", &floor_file());
    folder.put("rooms/room_g/trunks.glb", &file(&[hide_tree()]));
    let area_data = folder.area_data();
    let baked = draw_meshes(&area_data, &ir, true).expect("both files fit");
    assert!(
        baked[1].indices.is_empty(),
        "under a bake, the part hides the tree"
    );
    let unbaked = unbaked_meshes(&area_data, &ir, true).expect("the room's own file fits");
    assert_eq!(
        unbaked[0].positions[0],
        [5.0, 0.0, 0.0],
        "the room's own file still applies"
    );
    assert_eq!(
        shape(&unbaked[1]),
        shape(&ir.meshes[1]),
        "with no bake, the tree stands"
    );
    let only_part = Folder::new("unbaked-part");
    only_part.put("rooms/room_g/trunks.glb", &file(&[hide_tree()]));
    assert!(
        unbaked_meshes(&only_part.area_data(), &ir, true).is_none(),
        "a room with only parts is drawn as KOTOR's with no bake"
    );
}

/// A file for `kjk room-part --from` that stands in for the tree: a trunk
/// and its limbs, each laid out over the whole lightmap layout.
fn stand() -> kjk::room_part::Stand {
    let laid = |name: &str, x: f32| {
        let mut mesh = strip(name, "dxn_clif3|", json!({"kjk_trunk": {"seed": 7}}), 2, x);
        mesh.uv2 = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        mesh
    };
    kjk::room_part::Stand {
        file: "tree.glb".into(),
        replaces: "bigtree_01".into(),
        meshes: vec![laid("trunk", 0.0), laid("limbs", 3.0)],
        root_tips: json!([{"pos": [1.0, 2.0, 0.0], "dir": [1.0, 0.0, 0.0], "width_m": 0.2}]),
    }
}

#[test]
fn room_part_puts_a_stand_in_place_of_a_node() {
    let ir = room("room_h");
    let made = kjk::room_part::part_of_room(&ir, "room_h", "tr", &[], &[stand()], 0.5).expect("the stand fits");
    assert_eq!(made.hidden, 1);
    assert_eq!(made.added, 2);
    assert_eq!(made.meshes.len(), 3);
    let hide = &made.meshes[0];
    assert_eq!(hide.extras["kjk_index"], 1, "the tree's mesh is hidden");
    assert!(hide.indices.is_empty());
    let (trunk, limbs) = (&made.meshes[1], &made.meshes[2]);
    for mesh in [trunk, limbs] {
        assert_eq!(mesh.material, "dxn_clif3|room_h_tr");
        assert_eq!(mesh.extras["kjk_add"], true);
        assert_eq!(mesh.extras["template"], 1, "it stands on the tree's node");
        assert_eq!(mesh.extras["kjk_trunk"]["seed"], 7, "its own extras are kept");
        assert_eq!(mesh.extras["kjk_trunk"]["root_tips"][0]["width_m"], 0.2, "the file's root tips ride on its trunk");
    }
    let rect = |mesh: &GlbMesh| {
        let xs = mesh.uv2.iter().map(|t| t[0]);
        let ys = mesh.uv2.iter().map(|t| t[1]);
        [xs.clone().fold(f32::MAX, f32::min), ys.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max)]
    };
    let (a, b) = (rect(trunk), rect(limbs));
    for r in [a, b] {
        assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[2] <= 1.0 && r[3] <= 1.0, "{r:?} is inside the lightmap");
    }
    let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
    assert!(apart, "the trunk {a:?} and the limbs {b:?} have rectangles of their own");
    let canopy = kjk::room_part::part_of_room(&ir, "room_h", "canopy", &[], &[stand()], 0.5).unwrap();
    assert_eq!(canopy.meshes[1].material, "dxn_clif3|room_h_canopy", "another part has another lightmap");
}

#[test]
fn room_part_refuses_what_does_not_fit() {
    let ir = room("room_i");
    let hidden = kjk::room_part::part_of_room(&ir, "room_i", "tr", &["bigtree_01".into()], &[], 0.5).unwrap();
    assert_eq!(hidden.meshes.len(), 1, "--hide adds nothing");
    assert_eq!(hidden.report["lightmap"], Value::Null, "and needs no lightmap");
    assert!(kjk::room_part::part_of_room(&ir, "room_i", "tr", &["oak_01".into()], &[], 0.5).is_err(), "no node of that name");
    let twice = kjk::room_part::part_of_room(&ir, "room_i", "tr", &["bigtree_01".into()], &[stand()], 0.5);
    assert!(twice.is_err(), "a node is hidden only once");
    let mut broken = stand();
    broken.meshes[0].indices.push(99);
    broken.meshes[0].indices.extend([0, 1]);
    assert!(kjk::room_part::part_of_room(&ir, "room_i", "tr", &[], &[broken], 0.5).is_err(), "bad indices are refused");
}

/// Each load gives a room another identity (`ModelIr::id`). Two loads of the
/// same room share one built replacement. A room of the same name with one
/// other fact in a mesh gets a replacement of its own.
#[test]
fn two_loads_of_a_room_share_its_replacement() {
    let folder = Folder::new("shared");
    folder.put("rooms/room_h.glb", &floor_file());
    let area_data = folder.area_data();
    let drawn = |ir: &ModelIr| draw_meshes(&area_data, ir, true).expect("the room's file fits");
    let load = |id: u64| ModelIr {
        id,
        ..room("room_h")
    };
    let first = drawn(&load(1));
    assert!(
        Arc::ptr_eq(&first, &drawn(&load(2))),
        "the second load built the replacement again"
    );
    let mut other = load(3);
    other.meshes[1].shadow = true;
    let other = drawn(&other);
    assert!(other[1].shadow, "the tree keeps its own shadow");
    assert!(!first[1].shadow);
}

/// A part that puts a generated trunk with its facts in place of the tree.
fn trunk_part(facts: Value) -> Vec<u8> {
    let mut trunk = strip(
        "trunk",
        "dxn_clif3|room_tr",
        json!({"kjk_add": true, "template": 1, "kjk_trunk": facts}),
        2,
        0.0,
    );
    trunk.rise_m = vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let limbs = strip(
        "limbs",
        "dxn_clif3|room_tr",
        json!({"kjk_add": true, "template": 1}),
        1,
        3.0,
    );
    file(&[hide_tree(), trunk, limbs])
}

#[test]
fn a_generated_trunk_keeps_its_facts() {
    let ir = room("room_j");
    let folder = Folder::new("trunk");
    folder.put("rooms/room_j/trunks.glb", &trunk_part(json!({"girth_m": 4.2, "v_per_m": 1.0, "seed": 3, "root_tips": [{"pos": [1.0, 2.0, 0.5], "dir": [0.0, 1.0, 0.0], "width_m": 0.3, "source": "buttress"}]})));
    let area_data = folder.area_data();
    let drawn = draw_meshes(&area_data, &ir, true).expect("the part fits");
    let trunks =
        kjk_game::replacement::generated_trunks(&area_data, &ir).expect("the part has a trunk");
    assert_eq!(trunks.len(), drawn.len());
    assert!(
        trunks[0].is_none() && trunks[1].is_none(),
        "the room's own meshes are KOTOR's"
    );
    let trunk = trunks[2]
        .as_ref()
        .expect("the added trunk is a generated one");
    assert_eq!(trunk.girth_m, 4.2);
    assert_eq!(
        trunk.rise_m,
        vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
        "each corner's height over the ground"
    );
    assert!(
        trunks[3].is_none(),
        "KOTOR's cut limbs are not a generated trunk"
    );
    let tips = &trunk.root_tips;
    assert_eq!(tips.len(), 1, "the trunk's root tips");
    assert_eq!(
        (tips[0].pos, tips[0].dir, tips[0].width_m),
        ([1.0, 2.0, 0.5], [0.0, 1.0, 0.0], 0.3)
    );
    let wide = Folder::new("trunk-wide-tip");
    wide.put("rooms/room_j/trunks.glb", &trunk_part(json!({"girth_m": 4.2, "root_tips": [{"pos": [0, 0, 0], "dir": [1, 0, 0], "width_m": 9.0}]})));
    assert!(
        draw_meshes(&wide.area_data(), &ir, true).is_none(),
        "a root tip 9 m wide is refused"
    );
    let bad = Folder::new("trunk-bad");
    bad.put(
        "rooms/room_j/trunks.glb",
        &trunk_part(json!({"v_per_m": 1.0})),
    );
    assert!(
        draw_meshes(&bad.area_data(), &ir, true).is_none(),
        "a trunk with no girth is refused"
    );
    let kotor = Folder::new("trunk-none");
    kotor.put("rooms/room_j/trunks.glb", &file(&[hide_tree()]));
    assert!(kjk_game::replacement::generated_trunks(&kotor.area_data(), &ir).is_none());
}

#[test]
fn the_bark_reads_a_generated_trunk_by_its_own_coordinates() {
    let file = std::path::Path::new("/nowhere/surface/materials.toml");
    let text = "[[bark]]\nname = \"bark\"\ntextures = [\"dxn_clif3\"]\nmeshes = [\"*tree*\"]\npicture = \"bark.png\"\npbr = \"bark_pbr.png\"\ntile_m = 1.0\n";
    let materials = kjk_game::surface_walls::Materials::parse(text, file).expect("the bark reads");
    let bark = &materials.barks[0];
    let mut part = mesh(1, "dxn_clif3", Some("room_tr"));
    part.positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 4.0]];
    part.uv1 = vec![[0.0, 18.0], [0.5, 18.0], [0.0, 14.0]];
    let trunk = kjk_game::replacement::Trunk { girth_m: 4.4, v_per_m: 1.0, rise_m: vec![0.2, 0.0, 4.0], root_tips: Vec::new(), foot: None };
    let (drawn, tangents) =
        kjk_game::surface_bark::shaped_trunk(bark, &part, glam::Mat4::IDENTITY, &trunk).expect("it has coordinates");
    let repeat = kjk_game::surface_bark::BARK_REPEAT_SCALE;
    assert_eq!(repeat, 1.25);
    assert_eq!(
        drawn.uv1[1],
        [0.5 * 4.0 * repeat, 18.0],
        "4.4 m around makes 4 whole repeats of a 1 m bark, which the shader draws 1.25 m wide"
    );
    assert_eq!(drawn.uv1[2], [0.0, 14.0], "V counts metres, one unit of the bark's tile to a metre");
    assert_eq!(drawn.positions, part.positions, "its outline is its own");
    let w = tangents.iter().map(|t| t[3]).collect::<Vec<_>>();
    let steps = kjk_game::surface_bark::SCALE_STEPS;
    assert!(w.iter().all(|w| w.floor() == steps), "one repeat to a unit: {w:?}");
    assert!(w[0] > w[1], "the corner 0.2 m over the ground stands higher than the one on it");
    let coarse = "[[bark]]\nname = \"bark\"\ntextures = [\"dxn_clif3\"]\nmeshes = [\"*tree*\"]\npicture = \"bark.png\"\npbr = \"bark_pbr.png\"\ntile_m = 2.0\n";
    let coarse = kjk_game::surface_walls::Materials::parse(coarse, file).expect("the bark reads");
    let halves = kjk_game::replacement::Trunk { v_per_m: 0.5, ..trunk.clone() };
    let (wide, _) =
        kjk_game::surface_bark::shaped_trunk(&coarse.barks[0], &part, glam::Mat4::IDENTITY, &halves).unwrap();
    assert_eq!(wide.uv1[1], [0.5 * 2.0 * repeat, 18.0 * 2.0 / 2.0], "4.4 m around makes 2 repeats of a 2 m bark; 18 units at 0.5 a metre are 36 m, 18 tiles of 2 m");
    let lowest = kjk_game::replacement::Trunk { rise_m: Vec::new(), ..trunk };
    let (_, from_low) = kjk_game::surface_bark::shaped_trunk(bark, &part, glam::Mat4::IDENTITY, &lowest).unwrap();
    assert_eq!(from_low[0][3], from_low[1][3], "with no heights from the generator, both corners stand on the lowest");
}
