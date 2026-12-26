//! Slice 1 integration tests (`--features rig`):
//! - `display.character_detail` & `display.texture_detail` settings & preset invariants
//! - Whole-mip capping (`cap_scene_texture` / `cap_companion_texture`) vs uncapped GUI (`texture_arc`), lightmaps & cubes
//! - 11-char vs 12-char vs 16-char LOD probing, `models/<base>.toml` `[lod]` & `_lod2` speech/eyelid preservation
//! - Corrupt LOD fallback in `viewer::load_lod_model`
//! - `AreaMaps::of` zeroing `params.paint` for living skin (`skin_sss > 0 || skin_sheen > 0`) & clamping `params.skin`
//! - `skin_micro::build_skin_micro_image()` deterministic 512x512 10-mip LEADR pyramid
//! - The surface kinds eye, wet line and hair: their TXI keys, what the shader gets from them
//!   (`AreaMaps::of`), and the directions their vertices carry (`surface_frames::tangents`)

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use asset_odyssey::model::MeshIr;
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use fmt_odyssey::mdl::{FLAG_HEADER, Model, Node};
use fmt_odyssey::mdl_write::{AdjacencyMode, GameTarget, WriteOptions, write_model};
use fmt_odyssey::texture::PixelFormat;
use fmt_odyssey::tpc_write::{TpcWriteOptions, write_tpc};
use glam::{EulerRot, Quat, Vec3};
use kjk_game::material_maps::{
    AreaMaps, MaterialLook, SurfaceKind, companion_key, mean_brightness, own_tuning_of, tuning_of,
};
use kjk_game::model_file;
use kjk_game::scene::{self, DetailTier};
use kjk_game::settings::Settings;
use kjk_game::skin_micro;
use kjk_game::surface_frames;
use kjk_game::viewer;
use vfs::profile::{Profile, ProfileMount};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

fn make_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kjk_slice1_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

fn minimal_mdl_bytes(name: &str) -> (Vec<u8>, Vec<u8>) {
    let model = Model {
        name: name.into(),
        supermodel: None,
        classification: 4,
        subclassification: 0,
        affected_by_fog: true,
        animation_scale: 1.0,
        bounding_box: [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0],
        radius: 1.0,
        root: Node {
            flags: FLAG_HEADER,
            number: 0,
            name: name.into(),
            position: [0.0; 3],
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: None,
            children: Vec::new(),
            animated: false,
        },
        animations: Vec::new(),
    };
    write_model(
        &model,
        &WriteOptions {
            game: GameTarget::Kotor1,
            adjacency: AdjacencyMode::Compute,
            recompute_bounds: true,
            recompute_face_planes: true,
            tangent_basis: BTreeMap::new(),
        },
    )
    .expect("write minimal mdl")
}

fn mount_synthetic_k1_mod(root: &Path, mod_dir: &Path) -> (DirIndex, ProfileMount, Resolver) {
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).expect("create synthetic install");
    let mut key = vec![0u8; 64];
    key[0..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    std::fs::write(install_dir.join("chitin.key"), &key).expect("write chitin.key");

    std::fs::create_dir_all(mod_dir.join("override")).expect("create mod override");
    std::fs::write(
        mod_dir.join("mod.toml"),
        "schema_version = 1\nengine_api = \"0.4\"\nid = \"slice1-test\"\nname = \"Slice1 Test\"\nversion = \"0.1.0\"\ngame = \"k1\"\n",
    )
    .expect("write mod.toml");

    let profile_toml = format!(
        "schema_version = 1\nname = \"test\"\ngame = \"k1\"\n\n\
         [[layers]]\nname = \"slice1-test\"\nkind = \"mod_folder\"\npath = {:?}\n",
        mod_dir.to_string_lossy()
    );
    let profile = Profile::from_toml(&profile_toml).expect("parse profile");
    let mount = ProfileMount::stage(profile, None, &install_dir, None).expect("stage mount");
    let index = DirIndex::build(&install_dir).expect("index synthetic install");
    let resolver = Resolver::base_with_profile(Game::Kotor1, &index, TextureQuality::High, &mount)
        .expect("open synthetic resolver");
    (index, mount, resolver)
}

#[test]
fn settings_presets_cover_character_and_texture_detail() {
    let mut s = Settings::defaults();
    assert_eq!(s.character_detail(), DetailTier::High);
    assert_eq!(s.texture_detail(), DetailTier::High);

    // Classic is a visual style, NOT low-end: keeps High/High!
    s.apply("display.preset", "classic");
    assert_eq!(s.character_detail(), DetailTier::High);
    assert_eq!(s.texture_detail(), DetailTier::High);

    s.apply("display.preset", "low");
    assert_eq!(s.character_detail(), DetailTier::Low);
    assert_eq!(s.texture_detail(), DetailTier::Low);

    s.apply("display.preset", "medium");
    assert_eq!(s.character_detail(), DetailTier::Medium);
    assert_eq!(s.texture_detail(), DetailTier::Medium);

    s.apply("display.preset", "high");
    assert_eq!(s.character_detail(), DetailTier::High);
    assert_eq!(s.texture_detail(), DetailTier::High);

    s.apply("display.preset", "ultra");
    assert_eq!(s.character_detail(), DetailTier::High);
    assert_eq!(s.texture_detail(), DetailTier::High);

    // Manual edit flips display.preset to custom.
    s.apply("display.character_detail", "low");
    assert_eq!(s.value("display.preset"), Some("custom"));
    assert_eq!(s.character_detail(), DetailTier::Low);

    // Resetting quality tab restores High/High.
    s.apply("reset", "options_graphics_quality");
    assert_eq!(s.character_detail(), DetailTier::High);
    assert_eq!(s.texture_detail(), DetailTier::High);
}

#[test]
fn gui_texture_arc_stays_uncapped_while_scene_and_companion_cap_mips() {
    let root = make_temp_dir("texcap");
    let mod_dir = root.join("mod");
    let ovr = mod_dir.join("override");
    std::fs::create_dir_all(&ovr).expect("mkdir override");

    // Write a 2048x2048 DXT5 TPC with full mip chain.
    let w = 2048usize;
    let h = 2048usize;
    let pixels = vec![128u8; w * h * 4];
    let tpc = write_tpc(
        w,
        h,
        &pixels,
        &TpcWriteOptions {
            format: PixelFormat::Dxt5,
            mipmaps: true,
            normal_map: false,
            txi: None,
            header_key: None,
        },
    )
    .expect("encode 2K DXT5 TPC");
    std::fs::write(ovr.join("ui_icon_2k.tpc"), &tpc).expect("write tpc");

    let (_index, _mount, resolver) = mount_synthetic_k1_mod(&root, &mod_dir);
    scene::set_texture_detail(DetailTier::Low);

    // GUI path (`texture_arc`) MUST remain full 2048x2048 even under Low!
    let gui_tex = viewer::texture_arc(&resolver, "ui_icon_2k").expect("load gui texture");
    assert_eq!((gui_tex.width, gui_tex.height), (2048, 2048));
    assert_eq!(gui_tex.encoding, Encoding::Bc3);

    // 3D scene diffuse path caps 2048 -> 1024 under Low, keeping BC3 intact.
    let scene_tex = scene::cap_scene_texture((*gui_tex).clone(), false);
    assert_eq!((scene_tex.width, scene_tex.height), (1024, 1024));
    assert_eq!(scene_tex.encoding, Encoding::Bc3);

    // Lightmaps & cube maps stay uncapped under Low.
    let lm_tex = scene::cap_scene_texture((*gui_tex).clone(), true);
    assert_eq!((lm_tex.width, lm_tex.height), (2048, 2048));
    let mut cube_tex = (*gui_tex).clone();
    cube_tex.cube = true;
    let cube_kept = scene::cap_scene_texture(cube_tex, false);
    assert_eq!((cube_kept.width, cube_kept.height), (2048, 2048));

    // Companion PBR map caps 2048 -> 512 under Low.
    let comp_tex = scene::cap_companion_texture((*gui_tex).clone());
    assert_eq!((comp_tex.width, comp_tex.height), (512, 512));
    assert_eq!(comp_tex.encoding, Encoding::Bc3);

    scene::set_texture_detail(DetailTier::High);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn lod_resolution_11_vs_12_char_corrupt_fallback_and_model_file_on_lod2() {
    let root = make_temp_dir("lodres");
    let mod_dir = root.join("mod");
    let ovr = mod_dir.join("override");
    let models = mod_dir.join("models");
    std::fs::create_dir_all(&ovr).expect("mkdir override");
    std::fs::create_dir_all(&models).expect("mkdir models");

    let write_pair = |stem: &str| {
        let (mdl, mdx) = minimal_mdl_bytes(stem);
        std::fs::write(ovr.join(format!("{stem}.mdl")), mdl).expect("write mdl");
        std::fs::write(ovr.join(format!("{stem}.mdx")), mdx).expect("write mdx");
    };

    // 11-char stem (`elevenchars`) -> auto-probes `elevenchars_lod1` (16 chars) & `elevenchars_lod2`.
    write_pair("elevenchars");
    write_pair("elevenchars_lod1");
    write_pair("elevenchars_lod2");
    std::fs::write(
        models.join("elevenchars.toml"),
        "[eyelids]\ngain = 1.4\nmax_turn = 28.0\n\n[speech]\ncoarticulation = true\n",
    )
    .expect("write model toml");

    // 12-char stem (`twelvechar12`) -> does NOT auto-probe `twelvechar12_lod1`, ONLY `[lod]` mapping.
    write_pair("twelvechar12");
    write_pair("twelve_l1");
    write_pair("twelve_l2");
    std::fs::write(
        models.join("twelvechar12.toml"),
        "[lod]\nlod1 = \"twelve_l1\"\nlod2 = \"twelve_l2\"\n",
    )
    .expect("write long model toml");

    // Corrupt LOD2 test (`badlod_lod2.mdl` has garbage bytes -> must fall back cleanly to `badlod`).
    write_pair("badlod");
    std::fs::write(ovr.join("badlod_lod2.mdl"), b"NOT_A_VALID_MDL_FILE").expect("write corrupt");
    std::fs::write(ovr.join("badlod_lod2.mdx"), b"").expect("write empty mdx");

    let (_index, _mount, resolver) = mount_synthetic_k1_mod(&root, &mod_dir);

    assert_eq!(
        viewer::resolve_lod_model(&resolver, "elevenchars", DetailTier::High),
        "elevenchars"
    );
    assert_eq!(
        viewer::resolve_lod_model(&resolver, "elevenchars", DetailTier::Medium),
        "elevenchars_lod1"
    );
    assert_eq!(
        viewer::resolve_lod_model(&resolver, "elevenchars", DetailTier::Low),
        "elevenchars_lod2"
    );

    // `model_file::load` on `_lod2` strips suffix and preserves `[speech]` + `[eyelids]`!
    let cfg = model_file::load(&resolver, "elevenchars_lod2").expect("load model_file for _lod2");
    assert!(cfg.speech, "speech.coarticulation must carry over to _lod2");
    assert!(
        cfg.eyelids.is_some(),
        "eyelids gain must carry over to _lod2"
    );

    // 12-char stem resolves via `[lod]` table.
    assert_eq!(
        viewer::resolve_lod_model(&resolver, "twelvechar12", DetailTier::Medium),
        "twelve_l1"
    );
    assert_eq!(
        viewer::resolve_lod_model(&resolver, "twelvechar12", DetailTier::Low),
        "twelve_l2"
    );

    // Corrupt LOD2 logs warning and falls back cleanly to base `badlod`.
    let mut cache = BTreeMap::new();
    let (loaded_name, loaded_ir) =
        viewer::load_lod_model(&mut cache, &resolver, "badlod", DetailTier::Low)
            .expect("corrupt LOD must fall back rather than error");
    assert_eq!(loaded_name, "badlod");
    assert!(loaded_ir.is_some());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn area_maps_zeroes_paint_on_skin_and_clamps_skin_params() {
    let mut irs = BTreeMap::new();
    // Test `skin_sss = 0, skin_sheen = 0.5` AND out-of-range skin params.
    let rm_facts = TextureFacts {
        tuning: vec![
            ("skin_sss".into(), 0.0),
            ("skin_sheen".into(), 0.5),
            ("skin_micro_scale".into(), 500.0),
            ("skin_micro_strength".into(), 9.0),
            ("skin_oil_roughness".into(), 0.01),
            ("skin_oil_strength".into(), -2.0),
        ],
        ..Default::default()
    };
    // 4x4 RGBA8 `_rm` texture with alpha = 0 (full skin mask -> rm_has_coat == true).
    let rm_ir = TextureIr {
        width: 4,
        height: 4,
        encoding: Encoding::Rgba8,
        mips: vec![[128, 0, 255, 0].repeat(16)],
        cube: false,
        frames: 1,
        facts: rm_facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    irs.insert(companion_key("pfhb04", "_rm"), rm_ir);

    let area = AreaMaps::default();
    let maps = area
        .of("pfhb04", true, false, |_| None, &irs)
        .expect("skin maps should activate coat path");
    assert!(maps.coat);
    assert_eq!(
        maps.params.paint.to_array(),
        [0.0, 0.0, 0.0, 0.0],
        "default clear_coat = 1.0 MUST be zeroed when skin_sss > 0 || skin_sheen > 0"
    );
    assert_eq!(maps.params.glow.z, 0.0);
    assert_eq!(maps.params.glow.w, 0.5);
    assert_eq!(maps.params.skin.x, 160.0);
    assert_eq!(maps.params.skin.y, 1.5);
    assert_eq!(maps.params.skin.z, 0.12);
    assert_eq!(maps.params.skin.w, 0.0);

    // Verify `MaterialLook::default()` skin defaults match Slice 1 spec.
    let def = MaterialLook::default();
    assert_eq!(def.skin_micro_scale, 22.0);
    assert_eq!(def.skin_micro_strength, 0.42);
    assert_eq!(def.skin_oil_roughness, 0.28);
    assert_eq!(def.skin_oil_strength, 0.45);
}

#[test]
fn skin_micro_image_builds_valid_10_mip_leadr_pyramid() {
    let img = skin_micro::build_skin_micro_image();
    assert_eq!(img.texture_descriptor.size.width, 512);
    assert_eq!(img.texture_descriptor.size.height, 512);
    assert_eq!(img.texture_descriptor.mip_level_count, 10);
    let data = img.data.as_deref().expect("pixel data");
    let expected: usize = (0..10).map(|m| (512usize >> m) * (512usize >> m) * 4).sum();
    assert_eq!(data.len(), expected);

    // Mip 0 has varied slopes and pore cavity < 255, variance == 0.
    let mip0 = &data[..512 * 512 * 4];
    let (mut min_r, mut max_r, mut min_b) = (u8::MAX, u8::MIN, u8::MAX);
    for px in mip0.as_chunks::<4>().0 {
        min_r = min_r.min(px[0]);
        max_r = max_r.max(px[0]);
        min_b = min_b.min(px[2]);
    }
    assert!(
        min_r < 90 && max_r > 165,
        "slope spread too flat: {min_r}..{max_r}"
    );
    assert!(
        min_b < 235,
        "pore cavity should darken micro-recesses (min_b={min_b})"
    );

    // Higher mips (e.g. mip 2 = 128x128) carry non-zero LEADR slope variance in alpha.
    let mip2_off = (512 * 512 + 256 * 256) * 4;
    let mip2 = &data[mip2_off..mip2_off + 128 * 128 * 4];
    let max_var = mip2
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| px[3])
        .max()
        .unwrap_or(0);
    assert!(
        max_var > 5,
        "LEADR variance in mip 2 should be non-zero (got {max_var})"
    );
}

#[test]
fn skin_micro_scale_clamps_up_to_160() {
    let look = MaterialLook::default();
    assert_eq!(look.skin_micro_scale, 22.0);

    let mid = look.tuned(&[("skin_micro_scale".into(), 120.0)]);
    assert_eq!(mid.skin_micro_scale, 120.0);

    let high = look.tuned(&[("skin_micro_scale".into(), 500.0)]);
    assert_eq!(high.skin_micro_scale, 160.0);

    let low = look.tuned(&[("skin_micro_scale".into(), 0.1)]);
    assert_eq!(low.skin_micro_scale, 1.0);
}

#[test]
fn skin_micro_organic_pores_bounds_and_leadr_pyramid() {
    use kjk_game::skin_micro::probes::{CACHE_KEY, MIP_COUNT, SIZE};

    assert_eq!(CACHE_KEY, "skin-micro-512-v3");

    let img = skin_micro::build_skin_micro_image();
    assert_eq!(img.texture_descriptor.size.width, 512);
    assert_eq!(img.texture_descriptor.size.height, 512);
    assert_eq!(img.texture_descriptor.mip_level_count, MIP_COUNT);

    let data = img.data.as_deref().expect("pixel data");
    let expected: usize = (0..MIP_COUNT).map(|m| (SIZE >> m) * (SIZE >> m) * 4).sum();
    assert_eq!(data.len(), expected);

    let mip0 = &data[..SIZE * SIZE * 4];
    let (mut min_r, mut max_r) = (u8::MAX, u8::MIN);
    let (mut min_g, mut max_g) = (u8::MAX, u8::MIN);
    let (mut min_b, mut max_b) = (u8::MAX, u8::MIN);
    let mut max_a0 = 0u8;
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut unoccluded = 0usize;

    for px in mip0.as_chunks::<4>().0 {
        min_r = min_r.min(px[0]);
        max_r = max_r.max(px[0]);
        min_g = min_g.min(px[1]);
        max_g = max_g.max(px[1]);
        min_b = min_b.min(px[2]);
        max_b = max_b.max(px[2]);
        max_a0 = max_a0.max(px[3]);
        sum_r += u64::from(px[0]);
        sum_g += u64::from(px[1]);
        sum_b += u64::from(px[2]);
        if px[2] == 255 {
            unoccluded += 1;
        }
    }

    assert_eq!(max_a0, 0, "mip 0 LEADR variance must be 0");

    let count = (SIZE * SIZE) as f64;
    let mean_r = sum_r as f64 / count;
    let mean_g = sum_g as f64 / count;
    assert!(
        (mean_r - 127.5).abs() < 1.0 && (mean_g - 127.5).abs() < 1.0,
        "slopes should be zero-mean: mean_r={mean_r:.2}, mean_g={mean_g:.2}"
    );
    assert!(
        min_r < 90 && max_r > 165 && min_g < 90 && max_g > 165,
        "slope spread too flat: r={min_r}..{max_r}, g={min_g}..{max_g}"
    );

    let mean_b = sum_b as f64 / count;
    assert!(
        (229..235).contains(&min_b) && max_b == 255,
        "cavity bounds out of range: min_b={min_b}, max_b={max_b}"
    );
    assert!(
        mean_b > 250.0,
        "skin cavity should only darken tiny pore centers (mean_b={mean_b:.2})"
    );
    assert!(
        unoccluded > (SIZE * SIZE) / 2,
        "majority of texels between pores should have cavity=1.0 (got {unoccluded})"
    );

    let mip2_off = (SIZE * SIZE + (SIZE / 2) * (SIZE / 2)) * 4;
    let mip2 = &data[mip2_off..mip2_off + (SIZE / 4) * (SIZE / 4) * 4];
    let max_var = mip2
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| px[3])
        .max()
        .unwrap_or(0);
    assert!(
        max_var > 5,
        "LEADR variance in mip 2 should be non-zero (got {max_var})"
    );
}

#[test]
fn skin_micro_periodic_helpers_wrap_seamlessly() {
    use kjk_game::skin_micro::probes::{periodic_grad_noise, periodic_pores};

    for i in 0..32 {
        let t = i as f32 / 32.0;
        let n0 = periodic_grad_noise(t, 0.27, 18, 32, 853);
        let nu = periodic_grad_noise(t + 1.0, 0.27, 18, 32, 853);
        let nv = periodic_grad_noise(t, 1.27, 18, 32, 853);
        assert!((n0 - nu).abs() < 1e-5, "u wrap mismatch: {n0} vs {nu}");
        assert!((n0 - nv).abs() < 1e-5, "v wrap mismatch: {n0} vs {nv}");

        let r0 = periodic_grad_noise(t + 0.27, t - 0.27, 18, 32, 853);
        let ru = periodic_grad_noise((t + 1.0) + 0.27, (t + 1.0) - 0.27, 18, 32, 853);
        let rv = periodic_grad_noise(t + 1.27, t - 1.27, 18, 32, 853);
        assert!((r0 - ru).abs() < 1e-5, "rot u wrap mismatch: {r0} vs {ru}");
        assert!((r0 - rv).abs() < 1e-5, "rot v wrap mismatch: {r0} vs {rv}");

        let p0 = periodic_pores(t, 0.41, 42, 0.52, 0.13, 0.09, 307);
        let pu = periodic_pores(t + 1.0, 0.41, 42, 0.52, 0.13, 0.09, 307);
        let pv = periodic_pores(t, 1.41, 42, 0.52, 0.13, 0.09, 307);
        assert!((p0 - pu).abs() < 1e-5, "pore u wrap mismatch: {p0} vs {pu}");
        assert!((p0 - pv).abs() < 1e-5, "pore v wrap mismatch: {p0} vs {pv}");
    }
}

fn tri_mesh(texture: Option<&str>) -> asset_odyssey::model::MeshIr {
    asset_odyssey::model::MeshIr {
        node: 0,
        positions: Vec::new(),
        normals: Vec::new(),
        uv1: Vec::new(),
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        texture: texture.map(str::to_string),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    }
}

fn model_of(
    name: &str,
    meshes: Vec<asset_odyssey::model::MeshIr>,
) -> asset_odyssey::model::ModelIr {
    asset_odyssey::model::ModelIr {
        id: 0,
        name: name.to_string(),
        supermodel: None,
        nodes: Vec::new(),
        meshes,
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    }
}

#[test]
fn retexture_replaces_single_material_retail_body() {
    let mut body = model_of("p_bastilaba", vec![tri_mesh(Some("p_bastilaba01"))]);
    viewer::retexture(&mut body, Some("p_bastilaba02"));
    assert_eq!(body.meshes[0].texture.as_deref(), Some("p_bastilaba02"));
}

#[test]
fn retexture_replaces_untextured_and_primary_tsl_soldier_meshes() {
    let mut body = model_of(
        "n_sithsol",
        vec![tri_mesh(None), tri_mesh(Some("n_sithsol01"))],
    );
    viewer::retexture(&mut body, Some("n_sithsol02"));
    assert_eq!(body.meshes[0].texture.as_deref(), Some("n_sithsol02"));
    assert_eq!(body.meshes[1].texture.as_deref(), Some("n_sithsol02"));
}

#[test]
fn retexture_preserves_distinct_secondary_material_on_multimat_body() {
    let mut body = model_of(
        "p_carthba",
        vec![tri_mesh(Some("p_carthba01")), tri_mesh(Some("mpfbm_undw"))],
    );
    viewer::retexture(&mut body, Some("p_carthba01"));
    assert_eq!(body.meshes[0].texture.as_deref(), Some("p_carthba01"));
    assert_eq!(body.meshes[1].texture.as_deref(), Some("mpfbm_undw"));

    viewer::retexture(&mut body, Some("p_carthba02"));
    assert_eq!(body.meshes[0].texture.as_deref(), Some("p_carthba02"));
    assert_eq!(body.meshes[1].texture.as_deref(), Some("mpfbm_undw"));
}

#[test]
fn transparency_hint_above_one_blocks_worn_envmap_and_preserves_blend() {
    use asset_odyssey::texture::Blending;
    use game_render::spawn::allows_worn_envmap_probe;
    use kjk_game::surface::{Surface, surface_for_lighting};

    let lash_facts = TextureFacts {
        alpha: true,
        blending: Blending::Default,
        ..Default::default()
    };
    assert!(allows_worn_envmap_probe(&lash_facts, 0));
    assert!(allows_worn_envmap_probe(&lash_facts, 1));
    assert!(!allows_worn_envmap_probe(&lash_facts, 2));

    let surface = surface_for_lighting((2, false), 1.0, (Some(&lash_facts), &[&lash_facts]), true);
    assert_eq!(surface, Surface::Blend);

    let punch = TextureFacts {
        alpha: true,
        blending: Blending::PunchThrough,
        ..Default::default()
    };
    assert!(!allows_worn_envmap_probe(&punch, 0));
    let empty = TextureFacts {
        alpha: true,
        all_transparent: true,
        ..Default::default()
    };
    assert!(!allows_worn_envmap_probe(&empty, 0));
}

fn txi(text: &str) -> fmt_odyssey::txi::Txi {
    fmt_odyssey::txi::Txi::parse(text.as_bytes())
}

/// A 4x4 texture of one colour, with the numbers `text` sets as a TXI.
fn flat_texture(texel: [u8; 4], text: &str) -> TextureIr {
    TextureIr {
        width: 4,
        height: 4,
        encoding: Encoding::Rgba8,
        mips: vec![texel.repeat(16)],
        cube: false,
        frames: 1,
        facts: TextureFacts {
            tuning: tuning_of(&txi(text)),
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

#[test]
fn surface_kind_keys_reach_the_shader() {
    let kind = |text: &str| MaterialLook::default().tuned(&tuning_of(&txi(text))).kind();
    assert_eq!(kind("mipmap 0"), SurfaceKind::Plain);
    assert_eq!(kind("wet_shader 1"), SurfaceKind::WetLine);
    assert_eq!(kind("wet_shader 1\nhair_shader 1"), SurfaceKind::Hair);
    assert_eq!(
        kind("hair_shader 1\neye_shader 1\nwet_shader 1"),
        SurfaceKind::Eye
    );

    // A colour is three numbers. One with fewer is left out.
    let look = MaterialLook::default().tuned(&tuning_of(&txi(
        "eye_tint 0.5 9 0.25\nsclera_tint 1 0.9\neye_pupil 7",
    )));
    assert_eq!(look.eye_tint, [0.5, 4.0, 0.25]);
    assert_eq!(look.sclera_tint, [1.0; 3]);
    assert_eq!(look.eye_pupil, 0.8);

    // A texture's own TXI sets the kinds' keys alone.
    let own = own_tuning_of(&txi("hair_shader 1\nskin_sss 1\nclear_coat 1"));
    assert_eq!(own, vec![("hair_shader".to_string(), 1.0)]);

    // An eye with a colour of its own is weighed against its texture, and
    // one with a tint is not.
    let mut irs = BTreeMap::new();
    irs.insert("eye".to_string(), flat_texture([102, 102, 102, 255], ""));
    let text = "eye_shader 1\neye_color 0.2 0.4 0.6\neye_tint 1 0.5 1\neye_pupil 0.5";
    irs.insert(
        companion_key("eye", "_rm"),
        flat_texture([100, 0, 255, 255], text),
    );
    let maps = AreaMaps::default()
        .of("eye", true, true, |_| None, &irs)
        .expect("an eye has maps");
    assert_eq!(maps.kind, SurfaceKind::Eye);
    assert!(!maps.coat);
    assert_eq!(maps.params.kind_a.to_array(), [0.141, 0.5, 0.04, 0.55]);
    let [r, g, b, bright] = maps.params.kind_b.to_array();
    assert_eq!([r, g, b], [0.2, 0.2, 0.6]);
    assert!((bright - 0.35).abs() < 0.06, "{bright}");
    let whole = mean_brightness(&irs["eye"], |_| true).expect("a mean");
    assert!((whole - 0.4).abs() < 1e-3, "{whole}");

    // A texture without a kind has no maps to pay for.
    irs.insert("wall".to_string(), flat_texture([102, 102, 102, 255], ""));
    assert!(
        AreaMaps::default()
            .of("wall", true, true, |_| None, &irs)
            .is_none()
    );
}

#[test]
fn skin_tone_is_the_same_on_head_and_body() {
    let mut irs = BTreeMap::new();
    let tone = "skin_sss 0.56\nskin_tone 0.8 0.7 0.6\nskin_thin 0.9\n";
    for (name, more) in [("head", ""), ("body", "skin_def_masks 1")] {
        irs.insert(
            companion_key(name, "_rm"),
            flat_texture([128, 0, 255, 0], &format!("{tone}{more}")),
        );
    }
    let [head, body] = ["head", "body"].map(|name| {
        AreaMaps::default()
            .of(name, true, false, |_| None, &irs)
            .expect("skin has maps")
            .params
            .tone
            .to_array()
    });
    assert_eq!(head, [0.8, 0.7, 0.6, 0.9]);
    // The body's green holds its muscles, so it is no thickness.
    assert_eq!(body, [0.8, 0.7, 0.6, 0.0]);
}

/// A mesh with nothing in it.
fn empty_mesh() -> MeshIr {
    MeshIr {
        node: 0,
        positions: Vec::new(),
        normals: Vec::new(),
        uv1: Vec::new(),
        uv2: Vec::new(),
        indices: Vec::new(),
        texture: None,
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: true,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    }
}

/// An eyeball of 12 mm that looks along `turn * Z`, with its texture laid out
/// as docs/TEXTURE-MAPS.md says, mirrored or not.
fn eyeball(turn: Quat, centre: Vec3, mirrored: bool) -> MeshIr {
    let (rings, sides) = (24u32, 32u32);
    let mut part = empty_mesh();
    for ring in 0..=rings {
        let angle = std::f32::consts::PI * 0.98 * ring as f32 / rings as f32;
        let radius = 0.5 * (angle / std::f32::consts::PI).powf(0.7);
        let bulge = 1.0 + 0.09 * (1.0 - angle / 0.514).max(0.0).sqrt();
        for side in 0..sides {
            let round = std::f32::consts::TAU * side as f32 / sides as f32;
            let (s, c) = round.sin_cos();
            let place = Vec3::new(angle.sin() * c, angle.sin() * s, angle.cos());
            part.positions
                .push((centre + turn * place * 0.012 * bulge).to_array());
            part.normals.push((turn * place).to_array());
            let u = if mirrored { -c } else { c };
            part.uv1.push([0.5 + radius * u, 0.5 - radius * s]);
        }
    }
    for ring in 0..rings {
        for side in 0..sides {
            let next = (side + 1) % sides;
            let [a, b] = [side, next].map(|at| ring * sides + at);
            part.indices
                .extend([a, b, a + sides, b, b + sides, a + sides]);
        }
    }
    part
}

#[test]
fn eye_axes_follow_each_eyeball() {
    let left = Quat::from_rotation_y(0.3);
    let right = Quat::from_euler(EulerRot::XYZ, 0.2, -1.1, 0.7);
    let mut both = eyeball(left, Vec3::new(-0.031, 1.6, 0.09), false);
    let other = eyeball(right, Vec3::new(0.031, 1.6, 0.09), true);
    let first = both.positions.len();
    both.positions.extend(&other.positions);
    both.uv1.extend(&other.uv1);
    both.normals.extend(&other.normals);
    both.indices
        .extend(other.indices.iter().map(|at| at + first as u32));
    let axes = surface_frames::tangents(&both, SurfaceKind::Eye).expect("an eye has axes");
    for (vertex, axis) in axes.iter().enumerate() {
        let (turn, hand) = if vertex < first {
            (left, 1.0)
        } else {
            (right, -1.0)
        };
        let apart = Vec3::new(axis[0], axis[1], axis[2]).angle_between(turn * Vec3::Z);
        assert!(apart < 1e-3, "vertex {vertex} is {apart} radians off");
        assert_eq!(axis[3], hand, "vertex {vertex}");
    }
}

#[test]
fn strands_run_from_root_to_tip() {
    // A card that hangs down and faces +Z. Its u runs toward +X.
    let mut card = MeshIr {
        positions: vec![
            [0.0, 1.0, 0.0],
            [0.1, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.1, 0.0, 0.0],
        ],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
        indices: vec![0, 2, 1, 1, 2, 3],
        ..empty_mesh()
    };
    assert!(surface_frames::tangents(&card, SurfaceKind::Plain).is_none());
    for hand in [-1.0, 1.0] {
        for tangent in surface_frames::tangents(&card, SurfaceKind::Hair).expect("hair has strands")
        {
            assert_eq!(tangent, [0.0, -1.0, 0.0, hand]);
        }
        for uv in &mut card.uv1 {
            uv[0] = 1.0 - uv[0];
        }
    }
}
