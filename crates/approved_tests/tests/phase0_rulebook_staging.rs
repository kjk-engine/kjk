use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use rules::RuleBook;
use vfs::profile::{
    CleanManifest, InstallPurity, LayerKind, Profile, ProfileLayer, ProfileMount, blake3_file,
    check_install_purity,
};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game, WorkshopFolder};

#[test]
fn rulebook_apply_toml_validation_and_edition() {
    let base = RuleBook::defaults();
    assert!(base.is_default());
    assert_eq!(base.edition(), RuleBook::defaults().edition());
    assert_ne!(base.edition(), 0);
    assert_eq!(base.handshake_edition(), rules::EDITION);
    let book_rule_count = rules::BOOK.iter().filter(|entry| entry.is_rule()).count();
    assert_eq!(RuleBook::RULE_COUNT, book_rule_count);
    assert!(RuleBook::RULE_COUNT >= 1525);
    assert!(rules::BOOK.len() > RuleBook::RULE_COUNT);

    // Valid overrides via table and dotted keys update fields and change edition.
    let mut customized = base.clone();
    let base_speed = base.movement.ground.base_speed;
    let base_pace = base.combat.damage.pace;
    let patch = format!(
        "[movement.ground]\nbase_speed = {}\n[combat.damage]\npace = {}\n",
        base_speed * 2.0,
        base_pace * 2
    );
    let changed = customized
        .apply_toml(&patch)
        .expect("valid RuleBook TOML applies");
    assert_eq!(changed, 2);
    assert!((customized.movement.ground.base_speed - base_speed * 2.0).abs() < 1e-4);
    assert_eq!(customized.combat.damage.pace, base_pace * 2);
    assert!(!customized.is_default());
    assert_ne!(customized.edition(), base.edition());
    assert_ne!(customized.handshake_edition(), rules::EDITION);

    // Reverting to default values restores the exact default runtime & handshake edition.
    let mut reverted = customized.clone();
    reverted
        .apply_toml(&format!(
            "[movement.ground]\nbase_speed = {base_speed}\n[combat.damage]\npace = {base_pace}\n"
        ))
        .expect("revert patch applies");
    assert!(reverted.is_default());
    assert_eq!(reverted.edition(), base.edition());
    assert_eq!(reverted.handshake_edition(), rules::EDITION);

    // Applying a TOML containing a valid edit alongside an out-of-range edit
    // must fail atomically without leaving partial changes behind.
    let mut atomic = customized.clone();
    let edition_before = atomic.edition();
    let bad_range = "\
[movement.ground]
base_speed = 300.0
run_speed = -50.0
";
    let err = atomic
        .apply_toml(bad_range)
        .expect_err("negative speed must fail range validation");
    assert!(!err.is_empty());
    assert_eq!(atomic.edition(), edition_before);
    assert!(
        (atomic.movement.ground.base_speed - customized.movement.ground.base_speed).abs() < 1e-4
    );

    // Unknown path, type mismatch, and array length mismatch are rejected atomically.
    let bad_unknown = "[movement.ground]\ndoes_not_exist = 1.0\n";
    assert!(atomic.apply_toml(bad_unknown).is_err());
    assert_eq!(atomic.edition(), edition_before);

    let bad_type = "[movement.ground]\nbase_speed = \"fast\"\n";
    assert!(atomic.apply_toml(bad_type).is_err());
    assert_eq!(atomic.edition(), edition_before);

    let bad_arity = "[duel.perfect]\nwindow_ms = [100]\n";
    assert!(atomic.apply_toml(bad_arity).is_err());
    assert_eq!(atomic.edition(), edition_before);
}

fn empty_chitin_key() -> Vec<u8> {
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    key
}

fn write_fixture_files(root: &Path, files: &[(&str, &[u8])]) {
    for (rel, bytes) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent dir")).expect("mkdir");
        std::fs::write(&path, bytes).expect("write fixture file");
    }
}

fn snapshot_digests(root: &Path) -> BTreeMap<String, [u8; 32]> {
    let idx = DirIndex::build(root).expect("index install");
    let mut map = BTreeMap::new();
    for (rel, path) in idx.iter() {
        map.insert(rel.to_string(), blake3_file(path).expect("hash file"));
    }
    map
}

#[test]
fn vfs_profile_staging_and_dirty_install_detection() {
    let root = std::env::temp_dir().join(format!("kjk-phase0-vfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let install_root = root.join("install");
    let workshop_root = root.join("workshop/1001");
    let mod_a_root = root.join("mods/alpha");
    let mod_b_root = root.join("mods/beta");
    let mod_off_root = root.join("mods/disabled");

    write_fixture_files(
        &install_root,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("override/base_only.dlg", b"INSTALL_ONLY"),
            ("override/shared.dlg", b"FROM_INSTALL_OVERRIDE"),
        ],
    );
    write_fixture_files(
        &workshop_root,
        &[
            ("override/shared.dlg", b"FROM_WORKSHOP"),
            ("override/ws_only.dlg", b"WS"),
        ],
    );
    write_fixture_files(
        &mod_a_root,
        &[
            ("shared.dlg", b"FROM_MOD_A"),
            ("mod_order.dlg", b"FROM_MOD_A"),
        ],
    );
    write_fixture_files(&mod_b_root, &[("override/mod_order.dlg", b"FROM_MOD_B")]);
    write_fixture_files(
        &mod_off_root,
        &[
            ("shared.dlg", b"SHOULD_NOT_LOAD"),
            ("mod_order.dlg", b"SHOULD_NOT_LOAD"),
        ],
    );

    // 1) Unknown without manifest, Clean when checked against captured CleanManifest.
    assert_eq!(
        check_install_purity(&install_root, None).expect("unknown purity"),
        InstallPurity::Unknown
    );
    let manifest = CleanManifest::from_dir(Game::Kotor2, &install_root, vec!["override/".into()])
        .expect("capture manifest");
    let manifest_rt = CleanManifest::from_toml(&manifest.to_toml()).expect("manifest roundtrip");
    assert_eq!(manifest, manifest_rt);
    assert_eq!(
        check_install_purity(&install_root, Some(&manifest_rt)).expect("clean purity"),
        InstallPurity::Clean
    );

    // Record exact install hashes before staging & resolving.
    let before_digests = snapshot_digests(&install_root);

    // 2) Profile TOML parse/serialize + schema_version + scoped ProfileMount + Resolver precedence.
    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "phase0-test".into(),
        game: Game::Kotor2,
        rules_override: Some(PathBuf::from("rules_patch.toml")),
        layers: vec![
            ProfileLayer {
                name: "base-game".into(),
                kind: LayerKind::Install,
                path: None,
                enabled: true,
            },
            ProfileLayer {
                name: "base-override".into(),
                kind: LayerKind::Override,
                path: None,
                enabled: true,
            },
            ProfileLayer {
                name: "workshop".into(),
                kind: LayerKind::Workshop,
                path: None,
                enabled: true,
            },
            ProfileLayer {
                name: "alpha".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/alpha")),
                enabled: true,
            },
            ProfileLayer {
                name: "beta".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/beta")),
                enabled: true,
            },
            ProfileLayer {
                name: "disabled".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/disabled")),
                enabled: false,
            },
        ],
    };
    let parsed_profile = Profile::from_toml(&profile.to_toml()).expect("profile TOML roundtrip");
    assert_eq!(profile, parsed_profile);
    assert_eq!(parsed_profile.schema_version, Profile::SCHEMA_VERSION);
    assert_eq!(profile.digest(), parsed_profile.digest());

    // Omitting `schema_version` defaults cleanly to SCHEMA_VERSION; future versions fail.
    let omitted_version = Profile::from_toml("name = \"legacy\"\ngame = \"tsl\"\n")
        .expect("omitted schema_version defaults to v1");
    assert_eq!(omitted_version.schema_version, Profile::SCHEMA_VERSION);
    let err = Profile::from_toml("schema_version = 99\nname = \"future\"\ngame = \"tsl\"\n")
        .expect_err("unsupported schema_version must be rejected");
    assert!(err.contains("schema_version"), "unexpected err: {err}");

    let mount = ProfileMount::stage(
        parsed_profile.clone(),
        Some(&root),
        &install_root,
        Some(&manifest_rt),
    )
    .expect("stage profile");
    assert_eq!(mount.purity, InstallPurity::Clean);

    let ws_idx = DirIndex::build(&workshop_root).expect("workshop idx");
    let install_idx = DirIndex::build(&install_root)
        .expect("install idx")
        .with_workshop(vec![WorkshopFolder {
            id: 1001,
            files: ws_idx,
        }]);

    let resolver =
        Resolver::base_with_profile(Game::Kotor2, &install_idx, TextureQuality::High, &mount)
            .expect("resolve with profile");

    let read_dlg = |r: &Resolver, name: &str| {
        r.find(name, ResType::DLG)
            .expect("resource found")
            .location
            .read()
            .expect("resource bytes")
    };
    assert_eq!(read_dlg(&resolver, "base_only"), b"INSTALL_ONLY");
    assert_eq!(read_dlg(&resolver, "ws_only"), b"WS");
    assert_eq!(read_dlg(&resolver, "shared"), b"FROM_MOD_A");
    assert_eq!(read_dlg(&resolver, "mod_order"), b"FROM_MOD_B");

    // Disabled override layer in profile suppresses install override/ while keeping virtual mods.
    let mut no_override = parsed_profile;
    no_override.layers[1].enabled = false;
    assert_ne!(no_override.digest(), profile.digest());
    let mount_no_override =
        ProfileMount::stage(no_override, Some(&root), &install_root, Some(&manifest_rt))
            .expect("stage no override");
    let resolver_no_override = Resolver::base_with_profile(
        Game::Kotor2,
        &install_idx,
        TextureQuality::High,
        &mount_no_override,
    )
    .expect("resolve without install override");
    assert!(
        resolver_no_override
            .find("base_only", ResType::DLG)
            .is_none()
    );
    assert_eq!(read_dlg(&resolver_no_override, "mod_order"), b"FROM_MOD_B");

    // Verify zero writes / mutations to base install directory.
    assert_eq!(snapshot_digests(&install_root), before_digests);

    // 3) Dirty install detection catches modified + extra files cleanly.
    let dirty_root = root.join("dirty_install");
    write_fixture_files(
        &dirty_root,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("override/base_only.dlg", b"INSTALL_ONLY"),
            ("override/shared.dlg", b"PATCHED_IN_PLACE"),
            ("override/stray_mod.dlg", b"EXTRA_FILE"),
        ],
    );
    let dirty = check_install_purity(&dirty_root, Some(&manifest_rt)).expect("dirty purity");
    assert_eq!(
        dirty,
        InstallPurity::Dirty {
            modified: vec!["override/shared.dlg".into()],
            extra: vec!["override/stray_mod.dlg".into()],
        }
    );
    let dirty_mount = ProfileMount::stage(profile, Some(&root), &dirty_root, Some(&manifest_rt))
        .expect("dirty install still mounts");
    assert!(dirty_mount.purity.is_dirty());

    std::fs::remove_dir_all(&root).expect("cleanup temp vfs fixtures");
}
