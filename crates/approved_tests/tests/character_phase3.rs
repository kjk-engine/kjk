//! Phase 3 hermetic tests (default CI features — no retail game data or Bevy required):
//! - `.char.toml` & `.kjkequip.toml` round-trip, strict unknown-key / bounds / NaN / name rejection
//! - `.mhrpack` v2 binary round-trip + topology hash validation + SHA-256 provenance
//! - Pure-Rust head generation + `odyssey_mdl::pack_file --lods` (`<= 16` bones, `0.0000 mm` drift,
//!   idempotent `models/<name>.toml` merge, embedded Apache-2.0 `LICENSE-MHR.txt` + SHA-256 `NOTICE`)
//! - Dangly `_KOTOR_CONSTRAINT` intermediate value round-trip (`C4`: `0`, `64`, `128`, `255`)
//! - Mismatched head+body neck-ring freeze (`M12`: `< 0.1 mm` seam delta across presets)
//! - 5-Body Equipment Proof Slice (`slim`, `athletic`, `broad`, `stocky`, `heavy` x Jedi Robe + Republic Armor):
//!   clearance `>= 2.0 mm`, `dangly_vertices <= 300`, `dangly_fallback_vertices == 0`, `0.0000 mm` drift,
//!   valid LOD1/LOD2, and `loose_wear::model::Model::new` cloth particle budget `<= 300`
//! - Packed-MDL dismemberment gate (`ragdoll::slice::slice_mesh` in Game Z-up metres): watertight
//!   positive-area solid caps on limbs/waist + zero solid lid on open-cloth robe skirt

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use asset_odyssey::model::ModelIr;
use character_gen::body::evaluate_fitted_body;
use character_gen::glb_out::{GeneratedMesh, write_glb_from_reference};
use character_gen::head::generate_head_meshes;
use character_gen::mhr::MhrPack;
use character_gen::recipe::{CharacterRecipe, EquipManifest, HairMode, SkinSwatch};
use character_gen::{GenerateOptions, bind_equipment_mod, generate_head_mod};
use fmt_odyssey::mdl::{FLAG_HEADER, Model, Node};
use fmt_odyssey::mdl_write::{AdjacencyMode, GameTarget, WriteOptions, write_model};
use glam::{Mat4, Vec3};
use odyssey_mdl::pack::{PackOptions, pack_file};
use ragdoll::slice::{Kin, MeshData, Side, SliceArgs, SlicePlane, slice_mesh};

fn ir_mat4(m: &asset_odyssey::model::Matrix) -> Mat4 {
    // `asset_odyssey::model::Matrix` is row-major (`m[row][col]`); transpose for column-major `Mat4`.
    Mat4::from_cols_array_2d(m).transpose()
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kjk_p3_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

fn dummy_node(name: &str, number: u16, pos_kotor: [f32; 3], children: Vec<Node>) -> Node {
    Node {
        flags: FLAG_HEADER,
        number,
        name: name.into(),
        position: pos_kotor,
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children,
        animated: true,
    }
}

/// Builds a synthetic KOTOR head reference `.mdl`/`.mdx` with the exact 16-bone facial skeleton.
fn write_synthetic_head_ref(dir: &Path) -> PathBuf {
    let mut num = 1u16;
    let mut next_num = || {
        let n = num;
        num += 1;
        n
    };
    let head_children = vec![
        dummy_node("eyela", next_num(), [-0.031, 0.058, 0.065], Vec::new()),
        dummy_node("eyera", next_num(), [0.031, 0.058, 0.065], Vec::new()),
        dummy_node("eyellid", next_num(), [-0.031, 0.058, 0.065], Vec::new()),
        dummy_node("eyerlid", next_num(), [0.031, 0.058, 0.065], Vec::new()),
        dummy_node("f_jaw_g", next_num(), [0.0, 0.035, -0.025], Vec::new()),
        dummy_node("f_um_g", next_num(), [0.0, 0.070, 0.010], Vec::new()),
        dummy_node("f_llm_g", next_num(), [-0.015, 0.068, -0.010], Vec::new()),
        dummy_node("f_rlm_g", next_num(), [0.015, 0.068, -0.010], Vec::new()),
        dummy_node("f_lmc_g", next_num(), [-0.026, 0.062, 0.0], Vec::new()),
        dummy_node("f_rmc_g", next_num(), [0.026, 0.062, 0.0], Vec::new()),
        dummy_node("f_llweye_g", next_num(), [-0.031, 0.066, 0.052], Vec::new()),
        dummy_node("f_rlweye_g", next_num(), [0.031, 0.066, 0.052], Vec::new()),
        dummy_node("f_mdbrw_g", next_num(), [0.0, 0.072, 0.082], Vec::new()),
        dummy_node("f_lbrw_g", next_num(), [-0.030, 0.068, 0.085], Vec::new()),
        dummy_node("f_rbrw_g", next_num(), [0.030, 0.068, 0.085], Vec::new()),
        dummy_node("gogglehook", next_num(), [0.0, 0.060, 0.065], Vec::new()),
        dummy_node("talkdummy", next_num(), [0.0, 0.070, 0.005], Vec::new()),
    ];
    let head_g = dummy_node("head_g", next_num(), [0.0, 0.0, 0.08], head_children);
    let neck_g = dummy_node("neck_g", next_num(), [0.0, 0.0, 0.04], vec![head_g]);
    let necklwr_g = dummy_node("necklwr_g", next_num(), [0.0, 0.0, 0.0], vec![neck_g]);
    let root = dummy_node("p_testh", 0, [0.0; 3], vec![necklwr_g]);
    let model = Model {
        name: "p_testh".into(),
        supermodel: Some("s_female02".into()),
        classification: 4,
        subclassification: 0,
        affected_by_fog: true,
        animation_scale: 1.0,
        bounding_box: [-0.2, -0.2, -0.1, 0.2, 0.2, 0.3],
        radius: 0.3,
        root,
        animations: Vec::new(),
    };
    let (mdl, mdx) = write_model(
        &model,
        &WriteOptions {
            game: GameTarget::Kotor1,
            adjacency: AdjacencyMode::Compute,
            recompute_bounds: true,
            recompute_face_planes: true,
            tangent_basis: BTreeMap::new(),
        },
    )
    .expect("write synthetic head ref");
    let mdl_path = dir.join("p_testh.mdl");
    odyssey_mdl::write_mdl_mdx_atomic(&mdl_path, &mdl_path.with_extension("mdx"), &mdl, &mdx)
        .expect("save synthetic head ref");
    mdl_path
}

/// Builds a synthetic KOTOR humanoid body reference `.mdl`/`.mdx` with canonical KOTOR body bones.
fn write_synthetic_body_ref(dir: &Path) -> PathBuf {
    let mut num = 1u16;
    let mut mk = |name: &str, pos: [f32; 3], kids: Vec<Node>| {
        let n = num;
        num += 1;
        dummy_node(name, n, pos, kids)
    };
    let lfoot = mk("lfoot_g", [0.0, 0.0, -0.42], Vec::new());
    let lshin = mk("lshin_g", [0.0, 0.0, -0.44], vec![lfoot]);
    let lthigh = mk("lthigh_g", [-0.10, 0.0, -0.05], vec![lshin]);

    let rfoot = mk("rfoot_g", [0.0, 0.0, -0.42], Vec::new());
    let rshin = mk("rshin_g", [0.0, 0.0, -0.44], vec![rfoot]);
    let rthigh = mk("rthigh_g", [0.10, 0.0, -0.05], vec![rshin]);

    let lhand_hook = mk("lhand", [0.0; 3], Vec::new());
    let lhand = mk("lhand_g", [-0.22, 0.0, -0.12], vec![lhand_hook]);
    let lforearm = mk("lforearm_g", [-0.20, 0.0, -0.16], vec![lhand]);
    let lbicep = mk("lbicep_g", [-0.12, 0.0, 0.0], vec![lforearm]);
    let lcollar = mk("lcollar_g", [-0.05, 0.0, 0.14], vec![lbicep]);

    let rhand_hook = mk("rhand", [0.0; 3], Vec::new());
    let rhand = mk("rhand_g", [0.22, 0.0, -0.12], vec![rhand_hook]);
    let rforearm = mk("rforearm_g", [0.20, 0.0, -0.16], vec![rhand]);
    let rbicep = mk("rbicep_g", [0.12, 0.0, 0.0], vec![rforearm]);
    let rcollar = mk("rcollar_g", [0.05, 0.0, 0.14], vec![rbicep]);

    let headhook = mk("headhook", [0.0, 0.0, 0.23], Vec::new());
    let necklwr = mk("necklwr_g", [0.0, 0.0, 0.21], Vec::new());
    let torsoupr = mk(
        "torsoupr_g",
        [0.0, 0.0, 0.20],
        vec![lcollar, rcollar, necklwr, headhook],
    );
    let torso = mk("torso_g", [0.0, 0.0, 0.12], vec![torsoupr]);
    let pelvis = mk("pelvis_g", [0.0, 0.0, 0.92], vec![torso, lthigh, rthigh]);
    let rootdummy = mk("rootdummy", [0.0, 0.0, 0.0], vec![pelvis]);
    let root = dummy_node("pfbj01", 0, [0.0; 3], vec![rootdummy]);

    let model = Model {
        name: "pfbj01".into(),
        supermodel: Some("s_female02".into()),
        classification: 4,
        subclassification: 0,
        affected_by_fog: true,
        animation_scale: 1.0,
        bounding_box: [-0.6, -0.4, 0.0, 0.6, 0.4, 1.6],
        radius: 1.0,
        root,
        animations: Vec::new(),
    };
    let (mdl, mdx) = write_model(
        &model,
        &WriteOptions {
            game: GameTarget::Kotor1,
            adjacency: AdjacencyMode::Compute,
            recompute_bounds: true,
            recompute_face_planes: true,
            tangent_basis: BTreeMap::new(),
        },
    )
    .expect("write synthetic body ref");
    let mdl_path = dir.join("pfbj01.mdl");
    odyssey_mdl::write_mdl_mdx_atomic(&mdl_path, &mdl_path.with_extension("mdx"), &mdl, &mdx)
        .expect("save synthetic body ref");
    mdl_path
}

#[test]
fn recipe_and_equip_manifest_validation_and_roundtrip() {
    let mut r = CharacterRecipe::preset("broad").expect("broad preset");
    r.set_control("build", "0.425").expect("valid build");
    r.set_control("hair_mode", "under_hood")
        .expect("valid hair_mode");
    let toml = r.to_toml();
    let parsed = CharacterRecipe::from_toml(&toml).expect("round-trip .char.toml");
    assert_eq!(parsed, r);

    // Strict validation gates (m3): unknown keys, out-of-range, invalid game, invalid name, NaN hair_rgb
    assert!(r.set_control("build", "9.5").is_err());
    assert!(r.set_control("nonexistent", "0.5").is_err());
    assert!(CharacterRecipe::from_toml("[character]\nbogus_key = 1\n").is_err());
    assert!(CharacterRecipe::from_toml("[character]\ngame = \"k3\"\n").is_err());
    assert!(CharacterRecipe::from_toml("[character]\nname = \"bad name!\"\n").is_err());
    assert!(CharacterRecipe::from_toml("[character]\nhair_rgb = [nan, 0.2, 0.2]\n").is_err());

    // 8-swatch shared crowd skin palette stems must be <= 12 chars so `_n`/`_rm` fit Odyssey 16-char limit
    for swatch in SkinSwatch::ALL {
        let stem = swatch.shared_texture_stem();
        assert!(stem.len() <= 12, "swatch stem {stem} too long");
    }

    let eq = EquipManifest::starter_jedi_robe("pfbj_r01");
    let eq2 = EquipManifest::from_toml(&eq.to_toml()).expect("round-trip .kjkequip.toml");
    assert_eq!(eq2, eq);
}

#[test]
fn mhrpack_v2_roundtrip_and_topology_hash_verification() {
    let pack = MhrPack::synthetic_test_fixture();
    let bytes = pack.to_bytes();
    let decoded = MhrPack::from_bytes(&bytes).expect("decode .mhrpack v2");
    assert_eq!(decoded.mhr_version, "synthetic-v1");
    assert_eq!(decoded.topology_blake3, pack.topology_blake3);
    assert_eq!(decoded.vertex_count(), pack.vertex_count());
    assert_eq!(decoded.faces.len(), pack.faces.len());
    assert_eq!(decoded.joint_names.len(), pack.joint_names.len());
}

#[test]
fn dangly_constraint_intermediate_values_survive_gltf_pack_roundtrip() {
    let tmp = temp_dir("dangly_c4");
    let ref_path = write_synthetic_head_ref(&tmp);
    let (ref_mdl, ref_mdx) = odyssey_mdl::read_mdl_mdx(&ref_path).expect("read ref");
    let reference = Model::parse(&ref_mdl, &ref_mdx).expect("parse ref");

    // 4-vertex quad with distinct Odyssey dangly constraints: 0.0 (pinned), 64.0, 128.0, 255.0!
    let expected = [0.0_f32, 64.0, 128.0, 255.0];
    let mesh = GeneratedMesh {
        node_name: "test_flap".into(),
        parent_if_new: Some("head_g".into()),
        material_name: "c_skn_01".into(),
        positions_world: vec![
            [-0.05, 0.18, 0.0],
            [0.05, 0.18, 0.0],
            [0.05, 0.08, 0.0],
            [-0.05, 0.08, 0.0],
        ],
        normals_world: vec![[0.0, 0.0, -1.0]; 4],
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        skin_bones: Vec::new(),
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        dangly_constraints: expected.to_vec(),
    };
    let glb_path = tmp.join("flap.glb");
    write_glb_from_reference(&reference, &[mesh], &glb_path).expect("write glb");

    let sidecar = "\
[model]
name = \"p_testh\"
supermodel = \"s_female02\"
classification = 4
affected_by_fog = true
game = \"k1\"
anim_scale = 1.0

[[meshes]]
node = \"test_flap\"
kind = \"dangly\"
bitmap = \"c_skn_01\"
render = true
shadow = false
tangentspace = true
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0
dangly = { displacement = 0.03, tightness = 1.0, period = 2.0 }
";
    let sc_path = tmp.join("flap.kjkmdl.toml");
    std::fs::write(&sc_path, sidecar).expect("write sidecar");

    let mut opts = PackOptions::standard();
    opts.reference = Some(ref_path);
    opts.preserve_skeleton = true;
    opts.compile_textures = false;
    let out_dir = tmp.join("out");
    let packed = pack_file(&glb_path, &sc_path, &out_dir, &opts).expect("pack dangly");
    assert_eq!(packed.dangly_fallback_vertices, 0);

    let (mdl_b, mdx_b) = odyssey_mdl::read_mdl_mdx(&packed.mdl_path).expect("read packed");
    let model = Model::parse(&mdl_b, &mdx_b).expect("parse packed");
    fn find_dangly(n: &Node) -> Option<&[f32]> {
        if let Some(d) = n.mesh.as_ref().and_then(|m| m.dangly.as_ref()) {
            return Some(&d.constraints);
        }
        n.children.iter().find_map(find_dangly)
    }
    let got = find_dangly(&model.root).expect("dangly node present");
    assert_eq!(got.len(), 4);
    for target in expected {
        assert!(
            got.iter().any(|&v| (v - target).abs() < 0.5),
            "expected constraint {target} in packed dangly constraints {got:?} (C4 regression!)"
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn neck_ring_frozen_within_0_1mm_across_mismatched_presets() {
    let tmp = temp_dir("neck_m12");
    let head_ref_path = write_synthetic_head_ref(&tmp);
    let body_ref_path = write_synthetic_body_ref(&tmp);
    let (hm, hx) = odyssey_mdl::read_mdl_mdx(&head_ref_path).unwrap();
    let head_ref = Model::parse(&hm, &hx).unwrap();
    let (bm, bx) = odyssey_mdl::read_mdl_mdx(&body_ref_path).unwrap();
    let body_ref = Model::parse(&bm, &bx).unwrap();

    let pack = MhrPack::synthetic_test_fixture();
    let slim = CharacterRecipe::preset("slim").unwrap();
    let heavy = CharacterRecipe::preset("heavy").unwrap();

    // Head collar seam ring vertices must match within < 0.1 mm between `slim` and `heavy`!
    let h_slim = generate_head_meshes(&pack, &slim, &head_ref).unwrap();
    let h_heavy = generate_head_meshes(&pack, &heavy, &head_ref).unwrap();
    let pos_s = &h_slim.meshes[0].positions_world;
    let pos_h = &h_heavy.meshes[0].positions_world;
    let min_y_s = pos_s.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let mut checked = 0usize;
    let mut max_delta_mm = 0.0_f32;
    for p in pos_s {
        if p[1] <= min_y_s + 0.005 {
            let best = pos_h
                .iter()
                .map(|q| Vec3::from_array(*p).distance(Vec3::from_array(*q)))
                .fold(f32::INFINITY, f32::min);
            max_delta_mm = max_delta_mm.max(best * 1000.0);
            checked += 1;
        }
    }
    assert!(checked > 0, "must inspect collar vertices");
    assert!(
        max_delta_mm < 0.1,
        "head neck ring moved {max_delta_mm:.3} mm between slim & heavy (M12 requires < 0.1 mm)"
    );

    // Body collar seam ring vertices must also match within < 0.1 mm between `slim` and `heavy`!
    let b_slim = evaluate_fitted_body(&pack, &slim, &body_ref).unwrap();
    let b_heavy = evaluate_fitted_body(&pack, &heavy, &body_ref).unwrap();
    let max_y_b = b_slim
        .positions
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let mut b_checked = 0usize;
    let mut b_max_mm = 0.0_f32;
    for p in &b_slim.positions {
        if p[1] >= max_y_b - 0.006 {
            let best = b_heavy
                .positions
                .iter()
                .map(|q| Vec3::from_array(*p).distance(Vec3::from_array(*q)))
                .fold(f32::INFINITY, f32::min);
            b_max_mm = b_max_mm.max(best * 1000.0);
            b_checked += 1;
        }
    }
    assert!(b_checked > 0, "must inspect body collar vertices");
    assert!(
        b_max_mm < 0.1,
        "body neck ring moved {b_max_mm:.3} mm between slim & heavy (M12 requires < 0.1 mm)"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn head_generation_lods_notices_and_idempotent_model_toml() {
    let tmp = temp_dir("head_gen");
    let ref_path = write_synthetic_head_ref(&tmp);
    let pack = MhrPack::synthetic_test_fixture();
    let mut recipe = CharacterRecipe::preset("athletic").unwrap();
    recipe.texture_size = 256; // fast deterministic test
    recipe.hair_mode = HairMode::UnderHood;

    let mod_dir = tmp.join("mod_out");
    let opts = GenerateOptions {
        generate_lods: true,
        mhr_license_path: None, // M9: embedded Apache-2.0 LICENSE-MHR.txt MUST still be emitted!
    };
    let s1 = generate_head_mod(&pack, &recipe, &ref_path, &mod_dir, &opts).expect("gen head #1");
    assert!(s1.max_skin_bones <= 16);
    assert!(s1.max_bone_drift_mm <= 0.001);
    assert_eq!(s1.dangly_fallback_vertices, 0);
    assert_eq!(s1.lod_count, 2);
    assert!(
        mod_dir.join("LICENSE-MHR.txt").exists(),
        "embedded Apache-2.0 license required"
    );
    let notice = std::fs::read_to_string(&s1.notice_path).expect("read NOTICE");
    assert!(notice.contains("Apache License, Version 2.0"));
    assert!(notice.contains("SHA-256"));
    assert!(notice.contains("MIT License"));

    // Run a second time into the SAME mod_dir and ensure models/<name>.toml stays valid TOML (no duplicate tables!)
    let s2 = generate_head_mod(&pack, &recipe, &ref_path, &mod_dir, &opts).expect("gen head #2");
    assert_eq!(s2.lod_count, 2);
    assert!(mod_dir.join("override/c_athl_h_lod1.mdl").exists());
    assert!(mod_dir.join("override/c_athl_h_lod2.mdl").exists());
    let toml_text = std::fs::read_to_string(&s2.model_toml_path).expect("read model toml");
    assert!(toml_text.contains("[eyelids]"));
    assert!(toml_text.contains("[speech]"));
    assert_eq!(toml_text.matches("[eyelids]").count(), 1);
    assert_eq!(toml_text.matches("[speech]").count(), 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn five_body_equipment_proof_slice_loose_wear_and_packed_dismemberment() {
    let tmp = temp_dir("equip_5body");
    let body_ref = write_synthetic_body_ref(&tmp);
    let pack = MhrPack::synthetic_test_fixture();
    let opts = GenerateOptions {
        generate_lods: true,
        mhr_license_path: None,
    };

    let presets = ["slim", "athletic", "broad", "stocky", "heavy"];
    for (idx, preset_name) in presets.iter().enumerate() {
        let mut rec = CharacterRecipe::preset(preset_name).expect("preset");
        rec.texture_size = 256;

        // 1. Starter Jedi Robe (`pfbj_*` prefix -> recognized natively by `loose_wear`!)
        let robe_name = format!("pfbj_t0{idx}");
        let robe_mf = EquipManifest::starter_jedi_robe(&robe_name);
        let robe_out = tmp.join(format!("mod_robe_{preset_name}"));
        let robe_sum = bind_equipment_mod(&pack, &rec, &robe_mf, &body_ref, &robe_out, &opts)
            .unwrap_or_else(|e| panic!("bind robe for {preset_name}: {e}"));
        assert!(
            robe_sum.min_clearance_mm >= 2.0,
            "robe clearance {:.2}mm < 2.0mm on {preset_name}",
            robe_sum.min_clearance_mm
        );
        assert!(
            robe_sum.dangly_vertices <= 300,
            "robe dangly verts {} > 300 on {preset_name}",
            robe_sum.dangly_vertices
        );
        assert_eq!(robe_sum.dangly_fallback_vertices, 0);
        assert!(robe_sum.max_bone_drift_mm <= 0.001);
        assert_eq!(robe_sum.lod_count, 2);

        // Verify `loose_wear::model::Model::new` on the packed Jedi Robe (M5 + M6)!
        let (rmdl, rmdx) = odyssey_mdl::read_mdl_mdx(&robe_sum.mdl_path).expect("read packed robe");
        let rmodel = Model::parse(&rmdl, &rmdx).expect("parse packed robe");
        let rir = ModelIr::from_model(&rmodel);
        if let Some(lw) = loose_wear::model::Model::new(&rir, None, &[], None)
            && let Some(skirt) = lw.sheet()
        {
            let particles = skirt.pattern.particles();
            assert!(
                particles <= 300,
                "loose_wear skirt particles {particles} > 300 on {preset_name}"
            );
        }

        // 2. Starter Republic Armor (`pfbm_*`)
        let armr_name = format!("pfbm_t0{idx}");
        let armr_mf = EquipManifest::starter_republic_armor(&armr_name);
        let armr_out = tmp.join(format!("mod_armr_{preset_name}"));
        let armr_sum = bind_equipment_mod(&pack, &rec, &armr_mf, &body_ref, &armr_out, &opts)
            .unwrap_or_else(|e| panic!("bind armor for {preset_name}: {e}"));
        assert!(armr_sum.min_clearance_mm >= 2.0);
        assert_eq!(armr_sum.dangly_fallback_vertices, 0);
        assert!(armr_sum.max_bone_drift_mm <= 0.001);
        assert_eq!(armr_sum.lod_count, 2);

        // 3. Packed-MDL Dismemberment Gate (`M4`): slice packed Republic Armor torso in Game Z-up!
        if idx == 1 {
            let (amdl, amdx) =
                odyssey_mdl::read_mdl_mdx(&armr_sum.mdl_path).expect("read packed armor");
            let amodel = Model::parse(&amdl, &amdx).expect("parse packed armor");
            let air = ModelIr::from_model(&amodel);

            let cut_plane = SlicePlane::new(Vec3::new(0.0, 0.0, 1.05), Vec3::Z);
            let mut straddled_any = false;
            let mut total_neg_cap_area = 0.0_f32;
            let mut total_pos_cap_area = 0.0_f32;

            for mesh in &air.meshes {
                if mesh.positions.is_empty() || mesh.indices.is_empty() {
                    continue;
                }
                let node_world = ir_mat4(&air.nodes[mesh.node].world);
                let (skin_mats, slot_pos, slot_sides, joints, weights) =
                    if let Some(skin) = &mesh.skin {
                        let mats: Vec<Mat4> = skin
                            .joints
                            .iter()
                            .enumerate()
                            .map(|(j, &ni)| {
                                let w = ir_mat4(&air.nodes[ni].world);
                                let ib = ir_mat4(&skin.inverse_binds[j]);
                                w * ib
                            })
                            .collect();
                        let spos: Vec<Vec3> = skin
                            .joints
                            .iter()
                            .map(|&ni| ir_mat4(&air.nodes[ni].world).w_axis.truncate())
                            .collect();
                        let sides: Vec<Option<Side>> = spos
                            .iter()
                            .map(|&p| {
                                if cut_plane.signed_distance(p) >= 0.0 {
                                    Some(Side::Pos)
                                } else {
                                    Some(Side::Neg)
                                }
                            })
                            .collect();
                        (
                            mats,
                            spos,
                            sides,
                            skin.vertex_joints.clone(),
                            skin.vertex_weights.clone(),
                        )
                    } else {
                        let p = node_world.w_axis.truncate();
                        let side = if cut_plane.signed_distance(p) >= 0.0 {
                            Some(Side::Pos)
                        } else {
                            Some(Side::Neg)
                        };
                        (
                            vec![node_world],
                            vec![p],
                            vec![side],
                            Vec::new(),
                            Vec::new(),
                        )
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
                let neg_slot = slot_sides
                    .iter()
                    .position(|s| *s == Some(Side::Neg))
                    .unwrap_or(0) as u16;
                let pos_slot = slot_sides
                    .iter()
                    .position(|s| *s == Some(Side::Pos))
                    .unwrap_or(0) as u16;
                let islands = vec![1u8; skin_mats.len()];
                let out = slice_mesh(
                    &data,
                    &SliceArgs {
                        plane: cut_plane,
                        skin_matrices: &skin_mats,
                        slot_side: &|slot| slot_sides.get(slot as usize).copied().flatten(),
                        slot_positions: &slot_pos,
                        kin: &Kin::NONE,
                        slot_neg_island: &islands,
                        slot_pos_island: &islands,
                        fallback_slot: (neg_slot, pos_slot),
                        open_sheet: false,
                        open_verts: None,
                        allow_pos_slots: None,
                        cut_seed: 0.42,
                        collar_width: 0.02,
                    },
                );
                if out.straddled {
                    straddled_any = true;
                    total_neg_cap_area += out.neg_cap.area;
                    total_pos_cap_area += out.pos_cap.area;
                }
            }
            assert!(
                straddled_any,
                "waist cut plane Z=1.05 must straddle packed Republic Armor mesh"
            );
            assert!(
                total_neg_cap_area > 0.005 && total_pos_cap_area > 0.005,
                "packed Republic Armor waist cut must produce watertight positive-area caps (neg={total_neg_cap_area:.5}, pos={total_pos_cap_area:.5})"
            );

            // Also verify open-cloth skirt slice (`open_sheet = true`) emits ZERO solid lid!
            let skirt_mesh = rir
                .meshes
                .iter()
                .find(|m| {
                    rir.nodes[m.node]
                        .name
                        .to_ascii_lowercase()
                        .contains("skirt")
                })
                .expect("robe_skirt mesh in packed robe");
            let sk_plane = SlicePlane::new(Vec3::new(0.0, 0.0, 0.55), Vec3::Z);
            let (sk_mats, sk_spos, sk_sides, sk_joints, sk_weights) = if let Some(skin) =
                &skirt_mesh.skin
            {
                let mats: Vec<Mat4> = skin
                    .joints
                    .iter()
                    .enumerate()
                    .map(|(j, &ni)| ir_mat4(&rir.nodes[ni].world) * ir_mat4(&skin.inverse_binds[j]))
                    .collect();
                let spos: Vec<Vec3> = skin
                    .joints
                    .iter()
                    .map(|&ni| ir_mat4(&rir.nodes[ni].world).w_axis.truncate())
                    .collect();
                let sides: Vec<Option<Side>> = spos
                    .iter()
                    .map(|&p| {
                        if sk_plane.signed_distance(p) >= 0.0 {
                            Some(Side::Pos)
                        } else {
                            Some(Side::Neg)
                        }
                    })
                    .collect();
                (
                    mats,
                    spos,
                    sides,
                    skin.vertex_joints.clone(),
                    skin.vertex_weights.clone(),
                )
            } else {
                let sk_world = ir_mat4(&rir.nodes[skirt_mesh.node].world);
                (
                    vec![sk_world],
                    vec![sk_world.w_axis.truncate()],
                    vec![None],
                    Vec::new(),
                    Vec::new(),
                )
            };
            let sk_data = MeshData {
                positions: skirt_mesh.positions.clone(),
                normals: skirt_mesh.normals.clone(),
                uvs: skirt_mesh.uv1.clone(),
                uvs1: Vec::new(),
                colors: Vec::new(),
                joints: sk_joints,
                weights: sk_weights,
                indices: skirt_mesh.indices.clone(),
            };
            let sk_neg = sk_sides
                .iter()
                .position(|s| *s == Some(Side::Neg))
                .unwrap_or(0) as u16;
            let sk_pos = sk_sides
                .iter()
                .position(|s| *s == Some(Side::Pos))
                .unwrap_or(0) as u16;
            let sk_islands = vec![1u8; sk_mats.len()];
            let sk_out = slice_mesh(
                &sk_data,
                &SliceArgs {
                    plane: sk_plane,
                    skin_matrices: &sk_mats,
                    slot_side: &|slot| sk_sides.get(slot as usize).copied().flatten(),
                    slot_positions: &sk_spos,
                    kin: &Kin::NONE,
                    slot_neg_island: &sk_islands,
                    slot_pos_island: &sk_islands,
                    fallback_slot: (sk_neg, sk_pos),
                    open_sheet: true,
                    open_verts: None,
                    allow_pos_slots: None,
                    cut_seed: 0.42,
                    collar_width: 0.0,
                },
            );
            assert!(sk_out.straddled, "skirt cut must straddle robe_skirt");
            assert_eq!(
                sk_out.neg_cap.indices.len() + sk_out.pos_cap.indices.len(),
                0,
                "open-cloth robe skirt cut must produce ZERO solid lid triangles"
            );
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn fitted_body_preserves_uv_seam_splits_and_welded_normals() {
    let tmp = temp_dir("body_uv_seam");
    let body_ref_path = write_synthetic_body_ref(&tmp);
    let (bm, bx) = odyssey_mdl::read_mdl_mdx(&body_ref_path).unwrap();
    let body_ref = Model::parse(&bm, &bx).unwrap();

    // Inject a genuine UV seam into the synthetic fixture: duplicate texcoords on the first
    // body face's 3 corners with distinct U values while keeping the exact same vertex indices.
    let mut pack = MhrPack::synthetic_test_fixture();
    let base_uv_len = pack.texcoords.len();
    let target_fi = pack
        .faces
        .iter()
        .position(|&[a, b, c]| {
            pack.base_shape[a as usize][1] < 120.0
                && pack.base_shape[b as usize][1] < 120.0
                && pack.base_shape[c as usize][1] < 120.0
        })
        .expect("torso face below collar");
    let seam_verts = pack.faces[target_fi];
    for corner in 0..3 {
        let orig_uv_i = pack.texcoord_faces[target_fi][corner] as usize;
        let orig_uv = pack.texcoords[orig_uv_i];
        let shifted = [(orig_uv[0] + 0.37) % 1.0, orig_uv[1]];
        let new_uv_i = pack.texcoords.len() as u32;
        pack.texcoords.push(shifted);
        pack.texcoord_faces[target_fi][corner] = new_uv_i;
    }
    assert_eq!(pack.texcoords.len(), base_uv_len + 3);

    let recipe = CharacterRecipe::preset("athletic").unwrap();
    let body = evaluate_fitted_body(&pack, &recipe, &body_ref).expect("evaluate fitted body");

    // Count coincident vertex pairs (identical 3D position, distinct UV): must preserve all 3 seam splits!
    let mut by_pos: std::collections::HashMap<[u32; 3], Vec<usize>> =
        std::collections::HashMap::new();
    for (i, p) in body.positions.iter().enumerate() {
        by_pos
            .entry([p[0].to_bits(), p[1].to_bits(), p[2].to_bits()])
            .or_default()
            .push(i);
    }
    let split_groups: Vec<&Vec<usize>> = by_pos.values().filter(|g| g.len() > 1).collect();
    assert_eq!(
        split_groups.len(),
        seam_verts.len(),
        "all 3 injected UV seam vertices must be split instead of collapsed by vertex index"
    );
    for grp in split_groups {
        let i0 = grp[0];
        let i1 = grp[1];
        // Distinct UVs preserved across seam
        let uv_dist = (body.uvs[i0][0] - body.uvs[i1][0]).hypot(body.uvs[i0][1] - body.uvs[i1][1]);
        assert!(uv_dist > 0.1, "seam duplicates must preserve distinct UVs");
        // Identical welded normals & identical skin weights across seam
        let n0 = Vec3::from_array(body.normals[i0]);
        let n1 = Vec3::from_array(body.normals[i1]);
        assert!(
            n0.dot(n1) > 0.99999,
            "UV seam duplicates must share welded normals (dot={})",
            n0.dot(n1)
        );
        assert_eq!(body.skin_joints[i0], body.skin_joints[i1]);
        assert_eq!(body.skin_weights[i0], body.skin_weights[i1]);
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn equipment_sdf_clearance_detects_poke_through_and_conforms_cleanly() {
    use character_gen::equip::{
        conform_equipment, measure_min_signed_clearance_mm, min_signed_distance_to_surface_mm,
    };

    // 1. Exact SDF sign & magnitude check on an outward-oriented unit box [-0.5, 0.5]^3.
    let cube_pos = vec![
        [-0.5, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let cube_tris = vec![
        [0, 2, 1],
        [0, 3, 2], // -Z
        [4, 5, 6],
        [4, 6, 7], // +Z
        [0, 1, 5],
        [0, 5, 4], // -Y
        [3, 7, 6],
        [3, 6, 2], // +Y
        [0, 4, 7],
        [0, 7, 3], // -X
        [1, 2, 6],
        [1, 6, 5], // +X
    ];
    let out_face = min_signed_distance_to_surface_mm(&cube_pos, &cube_tris, &[[0.0, 0.0, 0.505]]);
    assert!(
        (out_face - 5.0).abs() < 0.05,
        "expected +5.0mm outside face, got {out_face:.3}mm"
    );
    let in_face = min_signed_distance_to_surface_mm(&cube_pos, &cube_tris, &[[0.0, 0.0, 0.4965]]);
    assert!(
        (in_face + 3.5).abs() < 0.05,
        "expected -3.5mm inside face (poke-through), got {in_face:.3}mm"
    );
    let out_corner =
        min_signed_distance_to_surface_mm(&cube_pos, &cube_tris, &[[0.503, 0.504, 0.5]]);
    assert!(
        (out_corner - 5.0).abs() < 0.05,
        "expected +5.0mm outside edge, got {out_corner:.3}mm"
    );

    // 2. Real FittedBody + conform_equipment: conformed garment clears cleanly, and an
    //    injected inward poke-through vertex immediately yields negative signed clearance!
    let tmp = temp_dir("equip_sdf");
    let body_ref_path = write_synthetic_body_ref(&tmp);
    let (bm, bx) = odyssey_mdl::read_mdl_mdx(&body_ref_path).unwrap();
    let body_ref = Model::parse(&bm, &bx).unwrap();
    let pack = MhrPack::synthetic_test_fixture();
    let recipe = CharacterRecipe::preset("athletic").unwrap();
    let body = evaluate_fitted_body(&pack, &recipe, &body_ref).unwrap();
    let armor = EquipManifest::starter_republic_armor("pfbm_sdf");
    let mut bound = conform_equipment(&body, &armor).expect("conform armor");
    assert!(
        bound.min_clearance_mm >= armor.clearance_mm - 0.1,
        "conformed armor SDF clearance {:.2}mm < {:.2}mm",
        bound.min_clearance_mm,
        armor.clearance_mm
    );

    // Push one mid-torso garment vertex 15mm inward along its body normal -> must report negative SDF!
    let mid_i = body
        .positions
        .iter()
        .position(|p| (p[1] - 1.15).abs() < 0.05 && p[0].abs() < 0.05)
        .expect("mid-torso vertex");
    let p_in = Vec3::from_array(body.positions[mid_i])
        - Vec3::from_array(body.normals[mid_i]).normalize() * 0.015;
    bound.meshes[0].positions_world[mid_i] = p_in.to_array();
    let poked_mm = measure_min_signed_clearance_mm(&body, &bound.meshes);
    assert!(
        poked_mm < -5.0,
        "injected inward poke-through must report negative SDF clearance, got {poked_mm:.2}mm"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn chest_fit_precedence_mhrpack_v3_and_streaming_sha256() {
    use character_gen::mhr::{MHRPACK_MAGIC_V3, MhrLod, sha256_hex};
    use character_gen::recipe::ChestFit;

    // 1. Chest layer precedence: Compressed > Supported > Natural regardless of order
    assert_eq!(ChestFit::resolve_effective(&[]), ChestFit::Natural);
    assert_eq!(
        ChestFit::resolve_effective(&[ChestFit::Natural, ChestFit::Supported]),
        ChestFit::Supported
    );
    assert_eq!(
        ChestFit::resolve_effective(&[ChestFit::Compressed, ChestFit::Natural]),
        ChestFit::Compressed
    );
    assert_eq!(
        ChestFit::resolve_effective(&[
            ChestFit::Supported,
            ChestFit::Compressed,
            ChestFit::Natural
        ]),
        ChestFit::Compressed
    );
    assert_eq!(ChestFit::Natural.jiggle_scale(), 1.0);
    assert_eq!(ChestFit::Supported.jiggle_scale(), 0.35);
    assert_eq!(ChestFit::Compressed.jiggle_scale(), 0.0);

    // Garment variant compatibility validation
    let robe = EquipManifest::starter_jedi_robe("pfbj_cf");
    assert!(robe.validate_chest_variant(ChestFit::Supported).is_ok());
    assert!(robe.validate_chest_variant(ChestFit::Compressed).is_ok());
    assert!(robe.validate_chest_variant(ChestFit::Natural).is_err());

    let armor = EquipManifest::starter_republic_armor("pfbm_cf");
    assert!(armor.validate_chest_variant(ChestFit::Compressed).is_ok());
    assert!(armor.validate_chest_variant(ChestFit::Supported).is_err());

    // 2. Streaming FIPS 180-4 SHA-256 NIST vectors
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    // 3. MHRPACK3 header & MhrLod round-trip
    let mut pack = MhrPack::synthetic_test_fixture();
    pack.lod = MhrLod::Lod0;
    let bytes = pack.to_bytes();
    assert_eq!(&bytes[..8], MHRPACK_MAGIC_V3);
    let decoded = MhrPack::from_bytes(&bytes).expect("decode MHRPACK3");
    assert_eq!(decoded.lod, MhrLod::Lod0);
    assert_eq!(decoded.topology_blake3, pack.topology_blake3);
}

#[test]
fn rig_options_move_style_and_collar_limits_defaults() {
    use asset_ja::rig::{CollarLimits, MoveStyle, Options};

    let def = Options::default();
    assert_eq!(def.style, MoveStyle::Auto);
    assert!(def.collar_limits.most_rise_m.is_none());
    assert!((def.collar_limits.hold_most_rad.to_degrees() - 40.0).abs() < 1e-4);
    assert!((def.collar_limits.reach_most_rad.to_degrees() - 45.0).abs() < 1e-4);

    let mhr = CollarLimits::MHR;
    assert_eq!(mhr.most_rise_m, Some(0.04));
    assert!((mhr.hold_most_rad.to_degrees() - 25.0).abs() < 1e-4);
    assert!((mhr.reach_most_rad.to_degrees() - 25.0).abs() < 1e-4);
}

/// A node of a small test model: no mesh, unturned.
fn rig_node(name: &str, position: [f32; 3], children: Vec<Node>) -> Node {
    Node {
        flags: 0,
        number: 0,
        name: name.into(),
        position,
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children,
        animated: false,
    }
}

/// One textured triangle, skinned if `skin` is given.
fn rig_mesh(texture: &str, skin: Option<fmt_odyssey::mdl::Skin>) -> fmt_odyssey::mdl::Mesh {
    fmt_odyssey::mdl::Mesh {
        bounds: [-1.0, -1.0, 0.0, 1.0, 1.0, 2.0],
        textures: [texture.into(), "".into(), "".into(), "".into()],
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        transparency_hint: 0,
        render: true,
        shadow: false,
        lightmapped: false,
        background: false,
        beaming: false,
        rotate_texture: false,
        animate_uv: None,
        positions: vec![[0.2, 0.0, 1.4], [0.2, 0.1, 1.4], [0.3, 0.0, 1.2]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: Vec::new(),
        faces: vec![fmt_odyssey::mdl::Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material: 0,
            adjacent: [u16::MAX; 3],
            vertices: [0, 1, 2],
        }],
        indices: vec![0, 1, 2],
        skin,
        dangly: None,
        aabb: None,
        saber: false,
    }
}

fn rig_model(root: Node) -> ModelIr {
    ModelIr::from_model(&Model {
        name: root.name.clone(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 1.0,
        animation_scale: 1.0,
        root,
        animations: Vec::new(),
    })
}

/// The MHR bodies carry a retail body's name, so their movement style and
/// collar limits come from their meshes. A retail body keeps the defaults.
#[test]
fn mhr_bodies_ask_for_their_own_move_style() {
    use asset_ja::rig::{CollarLimits, MoveStyle, body_traits};

    let body = |mesh_node: &str, texture: &str| {
        let mut skin = rig_node(mesh_node, [0.0; 3], Vec::new());
        skin.mesh = Some(rig_mesh("p_bastilaba01", None));
        let mut worn = rig_node("mhr_underwear", [0.0; 3], Vec::new());
        worn.mesh = Some(rig_mesh(texture, None));
        rig_model(rig_node("p_bastilaba", [0.0; 3], vec![skin, worn]))
    };
    let woman = body_traits(&body("mhr_body_bare", "mpfbf_undw"));
    assert_eq!(woman, (MoveStyle::Woman, CollarLimits::MHR));
    let man = body_traits(&body("mhr_body_clothed", "mpfbm_undw"));
    assert_eq!(man, (MoveStyle::Man, CollarLimits::MHR));
    let retail = body_traits(&body("torso", "p_bastilaba01"));
    assert_eq!(retail, (MoveStyle::Auto, CollarLimits::default()));
}

/// An arm mesh bound in another pose than the skeleton's rest pose (MHR's
/// arms, whose bind matrices turn them onto the retail rest pose) still
/// points where Jedi Academy's arm does. `rbicepl_g`, which no JA bone moves,
/// sits between the shoulder and the elbow as in every retail body.
#[test]
fn ja_arms_follow_through_a_turned_bind_pose() {
    use asset_ja::rig::{Options, Retargeter};
    use fmt_ja::ghoul2::{Bone, Gla};
    use fmt_odyssey::mdl::Skin;
    use glam::Quat;

    let bone = |name: &str, parent: i32, at_m: [f32; 3]| {
        let p = at_m.map(|v| v / asset_ja::UNIT);
        let placed = |s: f32| {
            [
                [1.0, 0.0, 0.0, s * p[0]],
                [0.0, 1.0, 0.0, s * p[1]],
                [0.0, 0.0, 1.0, s * p[2]],
            ]
        };
        Bone {
            name: name.into(),
            flags: 0,
            parent,
            base_pose: placed(1.0),
            base_pose_inverse: placed(-1.0),
            children: Vec::new(),
        }
    };
    // JA's right is -X, KOTOR's +X. JA's base pose holds the arm 45° out.
    let gla = Gla {
        name: "test_ja".into(),
        scale: 1.0,
        bones: vec![
            bone("pelvis", -1, [0.0, 0.0, 1.0]),
            bone("rclavical", 0, [0.0, 0.0, 1.4]),
            bone("rhumerus", 1, [-0.2, 0.0, 1.4]),
            bone("rradius", 2, [-0.4, 0.0, 1.2]),
            bone("rhand", 3, [-0.6, 0.0, 1.0]),
        ],
        frame_count: 1,
        frames: vec![0; 5],
        pool: vec![[0x8000; 7]],
    };

    // The skeleton rests with the arm straight down.
    for bound_out_deg in [0.0_f32, 8.0, 20.0, 40.0] {
        let hand = rig_node("rhand_g", [0.0, 0.0, -0.25], Vec::new());
        let forearm = rig_node("rforearm_g", [0.0, 0.0, -0.09], vec![hand]);
        let lower = rig_node("rbicepl_g", [0.0, 0.0, -0.21], vec![forearm]);
        let bicep = rig_node("rbicep_g", [0.2, 0.0, 0.0], vec![lower]);
        let collar = rig_node("rcollar_g", [0.0, 0.0, 1.4], vec![bicep]);
        let pelvis = rig_node("pelvis_g", [0.0, 0.0, 1.0], Vec::new());
        // The rule is for the new bodies, which are known by this node.
        let mut arm = rig_node("mhr_body_bare", [0.0; 3], Vec::new());
        // The mesh's upper arm points this far out from straight down, and
        // its bind matrix turns it back about the shoulder.
        let out = Quat::from_rotation_y(-bound_out_deg.to_radians());
        let back = out.inverse();
        let shoulder = Vec3::new(0.2, 0.0, 1.4);
        // Nodes in file order: body, pelvis_g, rcollar_g, rbicep_g, ...
        let mut skin = Skin {
            bone_map: vec![-1.0; 8],
            q_bones: vec![[1.0, 0.0, 0.0, 0.0]; 8],
            t_bones: vec![[0.0; 3]; 8],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            bones: vec![[0.0; 4]; 3],
        };
        skin.bone_map[3] = 0.0;
        skin.q_bones[3] = [back.w, back.x, back.y, back.z];
        skin.t_bones[3] = (-(back * shoulder)).to_array();
        arm.mesh = Some(rig_mesh("arm", Some(skin)));
        let ir = rig_model(rig_node("body", [0.0; 3], vec![pelvis, collar, arm]));
        assert!(ir.nodes[3].name.eq_ignore_ascii_case("rbicep_g"));

        let retargeter = Retargeter::new(&ir, &gla, &Options::default());
        let locals = vec![(Quat::IDENTITY, Vec3::ZERO); gla.bones.len()];
        let posed = retargeter.pose(
            &locals,
            Vec3::ZERO,
            (&[], &[], &[]),
            (&mut Default::default(), 0.0),
            0.0,
        );
        let mut local = vec![Quat::IDENTITY; ir.nodes.len()];
        for (node, rotation) in posed.rotations {
            local[node] = rotation;
        }
        let global = |mut node: usize| {
            let mut turn = local[node];
            while let Some(parent) = ir.nodes[node].parent {
                turn = local[parent] * turn;
                node = parent;
            }
            turn
        };
        let ja_arm = Vec3::new(0.2, 0.0, -0.2).normalize();
        let mesh_arm = global(3) * back * (out * Vec3::NEG_Z);
        let off = mesh_arm.angle_between(ja_arm).to_degrees();
        assert!(
            off < 2.6,
            "bound {bound_out_deg}° out, the arm is {off:.1}° off JA's"
        );
        let elbow = global(3) * Vec3::NEG_Z;
        let joint = elbow.angle_between(ja_arm).to_degrees();
        assert!(
            joint < 2.6,
            "bound {bound_out_deg}° out, the elbow is {joint:.1}° off JA's"
        );
    }
}
