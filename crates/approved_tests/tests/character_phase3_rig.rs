//! Phase 3 engine-coupled integration tests (`--features rig`):
//! - Global `loose_wear` active-character crowd cap (`kjk_game::loose_parts`):
//!   20-character cantina crowd across `Off`/`Low`/`Medium`/`High`, 64-seat co-op player
//!   exemption (`M2`), and `TIER_MARGIN` hysteresis stability (`M1`)
//! - VFS mod-compatibility gate: generated Phase 3 character mod mounted alongside a
//!   vanilla armor retexture override + `heads.2da` / `appearance.2da` override mod +
//!   `kjk_game::model_file::load` ownership isolation!

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy_ecs::entity::Entity;
use character_gen::mhr::MhrPack;
use character_gen::recipe::CharacterRecipe;
use character_gen::{GenerateOptions, generate_head_mod};
use fmt_odyssey::ResType;
use fmt_odyssey::mdl::{FLAG_HEADER, Model, Node};
use fmt_odyssey::mdl_write::{AdjacencyMode, GameTarget, WriteOptions, write_model};
use kjk_game::loose_parts::{
    ClothPhysics, CrowdCandidate, MAX_ACTIVE_HIGH, MAX_ACTIVE_MEDIUM, Tier, apply_crowd_cap,
    max_active_cloth_bodies,
};
use kjk_game::model_file;
use vfs::profile::{Profile, ProfileMount};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kjk_p3_rig_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

fn ent(n: u32) -> Entity {
    Entity::from_raw_u32(n).expect("valid entity")
}

#[test]
fn loose_parts_crowd_cap_never_caps_players_and_limits_20_char_cantina() {
    assert_eq!(max_active_cloth_bodies(ClothPhysics::Off), 0);
    assert_eq!(
        max_active_cloth_bodies(ClothPhysics::Medium),
        MAX_ACTIVE_MEDIUM
    );
    assert_eq!(max_active_cloth_bodies(ClothPhysics::High), MAX_ACTIVE_HIGH);

    // 1. 20-character cantina with 2 distant players + 18 closer NPCs -> players always win!
    let mut crowd: Vec<CrowdCandidate> = (1..=20u32)
        .map(|i| CrowdCandidate {
            root: ent(i),
            player: i == 19 || i == 20,
            distance: i as f32,
            was_active: false,
            tier: Tier::Full,
        })
        .collect();
    let capped_med = apply_crowd_cap(ClothPhysics::Medium, &mut crowd);
    assert_eq!(capped_med, 20 - MAX_ACTIVE_MEDIUM);
    let active: Vec<u32> = crowd
        .iter()
        .filter(|c| c.tier != Tier::Animated)
        .map(|c| c.root.index_u32())
        .collect();
    assert_eq!(active.len(), MAX_ACTIVE_MEDIUM);
    assert!(active.contains(&19) && active.contains(&20));
    assert!(
        active.contains(&1) && active.contains(&2) && active.contains(&3) && active.contains(&4)
    );

    // 2. High tier caps 20-character cantina at MAX_ACTIVE_HIGH (12)
    for c in &mut crowd {
        c.tier = Tier::Full;
    }
    let capped_high = apply_crowd_cap(ClothPhysics::High, &mut crowd);
    assert_eq!(capped_high, 20 - MAX_ACTIVE_HIGH);
    assert_eq!(
        crowd.iter().filter(|c| c.tier != Tier::Animated).count(),
        MAX_ACTIVE_HIGH
    );

    // 3. M2: 8-player co-op session at Low (cap=4) NEVER demotes any player!
    let mut coop: Vec<CrowdCandidate> = (1..=12u32)
        .map(|i| CrowdCandidate {
            root: ent(i),
            player: i <= 8,
            distance: i as f32,
            was_active: false,
            tier: Tier::Full,
        })
        .collect();
    let capped_coop = apply_crowd_cap(ClothPhysics::Low, &mut coop);
    assert_eq!(capped_coop, 4, "all 4 NPCs demoted, zero players demoted");
    assert!(
        coop[..8].iter().all(|c| c.tier == Tier::Full),
        "players must NEVER be capped even when active players > MAX_ACTIVE_LOW"
    );
    assert!(coop[8..].iter().all(|c| c.tier == Tier::Animated));

    // 4. TIER_MARGIN hysteresis prevents equal-distance thrashing
    let mut tie_crowd: Vec<CrowdCandidate> = (1..=8u32)
        .map(|i| CrowdCandidate {
            root: ent(i),
            player: false,
            distance: if i == 7 {
                5.4
            } else if i == 6 {
                5.1
            } else {
                i as f32
            },
            was_active: i == 7,
            tier: Tier::Full,
        })
        .collect();
    let capped_tie = apply_crowd_cap(ClothPhysics::Medium, &mut tie_crowd);
    assert_eq!(capped_tie, 2);
    assert_ne!(tie_crowd[6].tier, Tier::Animated);
    assert_eq!(tie_crowd[5].tier, Tier::Animated);
}

fn write_minimal_head_ref(path: &Path) {
    let mut num = 1u16;
    let mut leaf = |name: &str, pos: [f32; 3]| {
        let n = num;
        num += 1;
        Node {
            flags: FLAG_HEADER,
            number: n,
            name: name.into(),
            position: pos,
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: None,
            children: Vec::new(),
            animated: true,
        }
    };
    let head_g = Node {
        flags: FLAG_HEADER,
        number: 2,
        name: "head_g".into(),
        position: [0.0, 0.0, 0.08],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children: vec![
            leaf("eyela", [-0.031, 0.058, 0.065]),
            leaf("eyera", [0.031, 0.058, 0.065]),
            leaf("eyellid", [-0.031, 0.058, 0.065]),
            leaf("eyerlid", [0.031, 0.058, 0.065]),
            leaf("f_jaw_g", [0.0, 0.035, -0.025]),
            leaf("neck_g", [0.0, 0.0, -0.04]),
        ],
        animated: true,
    };
    let root = Node {
        flags: FLAG_HEADER,
        number: 0,
        name: "p_testh".into(),
        position: [0.0; 3],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children: vec![head_g],
        animated: true,
    };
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
    .expect("write minimal head ref");
    odyssey_mdl::write_mdl_mdx_atomic(path, &path.with_extension("mdx"), &mdl, &mdx)
        .expect("save head ref");
}

#[test]
fn generated_character_mod_coexists_with_vanilla_armor_and_2da_override_mods() {
    let root = temp_dir("mod_compat");
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).expect("mkdir install");
    let mut key = vec![0u8; 64];
    key[0..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    std::fs::write(install_dir.join("chitin.key"), &key).expect("write chitin.key");

    // Layer 1: Generated Phase 3 parametric head mod
    let char_mod = root.join("mod_char_gen");
    let ref_path = root.join("p_testh.mdl");
    write_minimal_head_ref(&ref_path);
    let pack = MhrPack::synthetic_test_fixture();
    let mut rec = CharacterRecipe::preset("slim").unwrap();
    rec.texture_size = 256;
    let sum = generate_head_mod(
        &pack,
        &rec,
        &ref_path,
        &char_mod,
        &GenerateOptions {
            generate_lods: true,
            mhr_license_path: None,
        },
    )
    .expect("generate head mod");
    std::fs::write(
        char_mod.join("mod.toml"),
        "schema_version = 1\nengine_api = \"0.4\"\nid = \"p3-char\"\nname = \"Phase 3 Char\"\nversion = \"0.1.0\"\ngame = \"k1\"\n",
    )
    .expect("write mod.toml");

    // Layer 2: Independent community armor retexture + heads.2da/appearance.2da override mod
    let other_mod = root.join("mod_vanilla_retex");
    std::fs::create_dir_all(other_mod.join("override")).expect("mkdir override");
    std::fs::write(
        other_mod.join("mod.toml"),
        "schema_version = 1\nengine_api = \"0.4\"\nid = \"vanilla-retex\"\nname = \"Vanilla Armor Retex\"\nversion = \"0.1.0\"\ngame = \"k1\"\n",
    )
    .expect("write other mod.toml");
    std::fs::write(other_mod.join("override/pmbam01.tga"), b"FAKE_ARMOR_TEX").expect("write tex");
    std::fs::write(other_mod.join("override/heads.2da"), b"2DA V2.b\0").expect("write heads.2da");
    std::fs::write(other_mod.join("override/appearance.2da"), b"2DA V2.b\0")
        .expect("write appearance.2da");

    let profile_toml = format!(
        "schema_version = 1\nname = \"compat-test\"\ngame = \"k1\"\n\n\
         [[layers]]\nname = \"p3-char\"\nkind = \"mod_folder\"\npath = {:?}\n\n\
         [[layers]]\nname = \"vanilla-retex\"\nkind = \"mod_folder\"\npath = {:?}\n",
        char_mod.to_string_lossy(),
        other_mod.to_string_lossy(),
    );
    let profile = Profile::from_toml(&profile_toml).expect("parse profile");
    let mount = ProfileMount::stage(profile, None, &install_dir, None).expect("stage mount");
    let index = DirIndex::build(&install_dir).expect("index install");
    let resolver = Resolver::base_with_profile(Game::Kotor1, &index, TextureQuality::High, &mount)
        .expect("open resolver");

    // Both mods coexist with zero conflict:
    assert!(resolver.read(&sum.model_name, ResType::MDL).is_some());
    assert!(
        resolver
            .read(&format!("{}_lod1", sum.model_name), ResType::MDL)
            .is_some()
    );
    assert!(resolver.read(&sum.skin_texture, ResType::TPC).is_some());
    assert!(resolver.read("pmbam01", ResType::TGA).is_some());
    assert!(resolver.read("heads", ResType::TWO_DA).is_some());
    assert!(resolver.read("appearance", ResType::TWO_DA).is_some());

    // `model_file::load` binds `models/<head>.toml` cleanly to our generated head mod!
    let mf = model_file::load(&resolver, &sum.model_name)
        .expect("model_file::load must resolve generated models/<name>.toml");
    assert!(mf.speech);
    assert!(mf.eyelids.is_some());

    let _ = std::fs::remove_dir_all(&root);
}
