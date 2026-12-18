//! Slice 1 integration tests (`--features rig`):
//! - `display.character_detail` & `display.texture_detail` settings & preset invariants
//! - Whole-mip capping (`cap_scene_texture` / `cap_companion_texture`) vs uncapped GUI (`texture_arc`), lightmaps & cubes
//! - 11-char vs 12-char vs 16-char LOD probing, `models/<base>.toml` `[lod]` & `_lod2` speech/eyelid preservation
//! - Corrupt LOD fallback in `viewer::load_lod_model`
//! - `AreaMaps::of` zeroing `params.paint` for living skin (`skin_sss > 0 || skin_sheen > 0`) & clamping `params.skin`
//! - `skin_micro::build_skin_micro_image()` deterministic 512x512 10-mip LEADR pyramid

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use fmt_odyssey::mdl::{FLAG_HEADER, Model, Node};
use fmt_odyssey::mdl_write::{AdjacencyMode, GameTarget, WriteOptions, write_model};
use fmt_odyssey::texture::PixelFormat;
use fmt_odyssey::tpc_write::{TpcWriteOptions, write_tpc};
use kjk_game::material_maps::{AreaMaps, MaterialLook, companion_key};
use kjk_game::model_file;
use kjk_game::scene::{self, DetailTier};
use kjk_game::settings::Settings;
use kjk_game::skin_micro;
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
    let mut rm_facts = TextureFacts::default();
    // Test `skin_sss = 0, skin_sheen = 0.5` AND out-of-range skin params.
    rm_facts.tuning = vec![
        ("skin_sss".into(), 0.0),
        ("skin_sheen".into(), 0.5),
        ("skin_micro_scale".into(), 500.0),
        ("skin_micro_strength".into(), 9.0),
        ("skin_oil_roughness".into(), 0.01),
        ("skin_oil_strength".into(), -2.0),
    ];
    // 4x4 RGBA8 `_rm` texture with alpha = 0 (full skin mask -> rm_has_coat == true).
    let rm_ir = TextureIr {
        width: 4,
        height: 4,
        encoding: Encoding::Rgba8,
        mips: vec![vec![128, 0, 255, 0].repeat(16)],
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
    assert_eq!(maps.params.skin.x, 80.0);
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
