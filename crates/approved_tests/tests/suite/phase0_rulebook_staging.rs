use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use collision::{Contents, LevelBuilder, Tag};
use fmt_odyssey::ResType;
use rules::RuleBook;
use sim::action::{Action, CheatOrder};
use sim::combat::Sheet;
use sim::combat::sheet::factions;
use sim::determinism::{Setup, pilot};
use sim::module::{ObjectKind, Opens, Placement};
use sim::motion::AnimTable;
use sim::{
    Command, Kind, Level, Seat, SimWorld, StepReason, TickInput, TickRate, WorldConfig, buttons,
    step,
};
use vfs::profile::{
    CleanManifest, InstallPurity, LayerKind, Profile, ProfileLayer, ProfileMount, blake3_file,
    check_install_purity,
};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game, WorkshopFolder};

#[test]
fn rulebook_apply_toml_validation_and_edition() {
    approved_tests::init_stage_plugins();
    let base = RuleBook::defaults();
    assert!(base.is_default());
    assert_eq!(base.edition(), RuleBook::defaults().edition());
    assert_ne!(base.edition(), 0);
    assert_eq!(base.handshake_edition(), rules::EDITION);
    let book_rule_count = rules::BOOK.iter().filter(|entry| entry.is_rule()).count();
    assert_eq!(RuleBook::RULE_COUNT, book_rule_count);
    assert!(book_rule_count >= 1525);
    assert!(rules::BOOK.len() > book_rule_count);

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
    approved_tests::init_stage_plugins();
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
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "base-override".into(),
                kind: LayerKind::Override,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "workshop".into(),
                kind: LayerKind::Workshop,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "alpha".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/alpha")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "beta".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/beta")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "disabled".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/disabled")),
                namespace: None,
                enabled: false,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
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

fn proving_with_hostile_target() -> Level {
    let mut sheet = Sheet::dev_soldier();
    sheet.max_hp = 200;
    sheet.defence = 0;
    proving_with_hostile(10.0, [0.0; 3], [0.0, 3.0, 0.0], sheet)
}

/// The two triangles of a flat square floor that reaches `half` metres from
/// the origin on each axis.
fn floor_triangles(half: f32) -> [[[f32; 3]; 3]; 2] {
    let a = [-half, -half, 0.0];
    let b = [half, -half, 0.0];
    let c = [half, half, 0.0];
    let d = [-half, half, 0.0];
    [[a, b, c], [a, c, d]]
}

/// A flat floor `half` metres from the origin on each axis, with the
/// player's entry at `entry` and one hostile creature at `target_at` that
/// fights with `sheet`.
fn proving_with_hostile(
    half: f32,
    entry: [f32; 3],
    target_at: [f32; 3],
    mut sheet: Sheet,
) -> Level {
    let proving = approved_tests::proving_ground();
    let mut module = (**proving.module().expect("proving ground module")).clone();
    module.entry.position = entry;
    module.entry.yaw = 90.0;

    let mut builder = LevelBuilder::new();
    let floor = Tag::level(Contents::SOLID, 1);
    for triangle in floor_triangles(half) {
        builder.triangle(triangle, floor);
    }

    let mut target = match &module.placements[0] {
        Placement::Own(gate) => gate.clone(),
        _ => panic!("expected own gate placement in proving ground"),
    };
    target.kind = ObjectKind::Creature;
    target.tag = "phase0_target".into();
    target.opens = Opens::Never;
    target.position = target_at;
    target.faction = factions::HOSTILE_1;
    sheet.faction = factions::HOSTILE_1;
    target.sheet = Some(sheet);
    module.placements = vec![Placement::Own(target)];
    module.repute.rows = vec![vec![100, 0], vec![0, 100]];

    let mut rebuilt = Level::new(
        "phase0_combat",
        Arc::new(builder.build()),
        Arc::new(AnimTable::stand_in()),
    );
    rebuilt = rebuilt.with_module(module);
    rebuilt
}

fn actor_position(world: &mut SimWorld, slot: sim::PcSlot) -> [f32; 3] {
    let snap = world.snapshot();
    snap.entities
        .iter()
        .find(|e| e.kind == Kind::Avatar(slot))
        .expect("the character exists")
        .position
}

fn target_hp(world: &mut SimWorld) -> i32 {
    let snap = world.snapshot();
    snap.entities
        .iter()
        .find(|e| matches!(e.kind, Kind::Object(ObjectKind::Creature, 0)))
        .and_then(|e| e.fighter.as_ref())
        .expect("phase0_target fighter exists")
        .hp
}

#[test]
fn live_simworld_rulebook_overrides_movement_and_combat() {
    approved_tests::init_stage_plugins();
    let rate = TickRate::default();

    // 1) Movement speed override: identical custom RuleBooks remain deterministic,
    // while raising movement.ground.base_speed visibly increases travel distance.
    let base_rules = Arc::new(RuleBook::defaults());
    let mut fast_book = RuleBook::defaults();
    let fast_patch = format!(
        "[movement.ground]\nbase_speed = {}\n",
        fast_book.movement.ground.base_speed * 2.0
    );
    fast_book
        .apply_toml(&fast_patch)
        .expect("valid speed patch");
    let fast_rules = Arc::new(fast_book);

    let cfg = WorldConfig {
        seed: 7,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };

    let run_walk = |rules: Arc<RuleBook>| {
        let mut world =
            SimWorld::new_with_rules(cfg, approved_tests::arena(), rules).expect("arena world");
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            Command {
                angles: sim::moves::view_angles(0.0, 90.0),
                forward: 127,
                ..Command::default()
            },
        );
        for tick in 1..=60 {
            step(
                &mut world,
                tick,
                &input,
                rate.msec(tick),
                StepReason::Authority,
            );
        }
        (
            world.snapshot().hash(),
            actor_position(&mut world, sim::PcSlot::PROTAGONIST),
        )
    };

    let (base_hash, base_pos) = run_walk(Arc::clone(&base_rules));
    let (fast_hash_1, fast_pos_1) = run_walk(Arc::clone(&fast_rules));
    let (fast_hash_2, fast_pos_2) = run_walk(Arc::clone(&fast_rules));

    assert_eq!(
        fast_hash_1, fast_hash_2,
        "custom RuleBook must stay deterministic"
    );
    assert_eq!(fast_pos_1, fast_pos_2);
    assert_ne!(
        base_hash, fast_hash_1,
        "movement override must affect world state"
    );
    assert!(
        fast_pos_1[1] > base_pos[1] * 1.4,
        "2x base_speed moved farther along +Y: base={}, fast={}",
        base_pos[1],
        fast_pos_1[1]
    );

    // 2) Combat damage override in live SimWorld: shoot a stationary hostile creature
    // with combat.damage.pace tripled and verify strictly greater HP loss + determinism.
    let mut high_dmg_book = RuleBook::defaults();
    let triple_pace = high_dmg_book.combat.damage.pace * 3;
    high_dmg_book
        .apply_toml(&format!("[combat.damage]\npace = {triple_pace}\n"))
        .expect("valid damage pace patch");
    let high_dmg_rules = Arc::new(high_dmg_book);

    let level = proving_with_hostile_target();
    let combat_cfg = WorldConfig {
        seed: 11,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };

    let run_shoot = |rules: Arc<RuleBook>| {
        let mut world =
            SimWorld::new_with_rules(combat_cfg, level.clone(), rules).expect("combat world");
        let start_hp = target_hp(&mut world);
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            Command {
                angles: sim::moves::view_angles(0.0, 90.0),
                buttons: buttons::ATTACK,
                ..Command::default()
            },
        );
        for tick in 1..=120 {
            step(
                &mut world,
                tick,
                &input,
                rate.msec(tick),
                StepReason::Authority,
            );
        }
        let end_hp = target_hp(&mut world);
        (world.snapshot().hash(), start_hp, end_hp)
    };

    let (base_c_hash, start_hp, base_end_hp) = run_shoot(base_rules);
    let (high_c_hash_1, high_start_hp, high_end_hp_1) = run_shoot(Arc::clone(&high_dmg_rules));
    let (high_c_hash_2, _, high_end_hp_2) = run_shoot(high_dmg_rules);

    assert_eq!(start_hp, high_start_hp);
    assert_eq!(
        high_c_hash_1, high_c_hash_2,
        "combat with custom RuleBook is deterministic"
    );
    assert_ne!(base_c_hash, high_c_hash_1);
    let base_dealt = start_hp - base_end_hp;
    let high_dealt = high_start_hp - high_end_hp_1;
    assert_eq!(high_end_hp_1, high_end_hp_2);
    assert!(
        base_dealt > 0,
        "baseline shot must damage target (dealt={base_dealt})"
    );
    assert!(
        high_dealt > base_dealt,
        "3x combat.damage.pace must deal strictly more damage in live SimWorld: base={base_dealt}, high={high_dealt}"
    );
}

#[test]
fn live_simworld_phase0b_rulebook_overrides() {
    approved_tests::init_stage_plugins();
    let rate = TickRate::default();

    // 1) Phase 0B combat location multiplier override (`Location::per_mille_with_rules`):
    // raising `[combat.location]` body/head multipliers from 1000‰ to 2500‰ strictly increases
    // damage dealt to the stationary target while preserving determinism.
    let base_rules = Arc::new(RuleBook::defaults());
    let mut loc_book = RuleBook::defaults();
    let changed = loc_book
        .apply_toml("[combat.location]\nbody = 2500\nhead = 2500\n")
        .expect("valid combat.location patch");
    assert_eq!(changed, 2);
    let loc_rules = Arc::new(loc_book);

    let level = proving_with_hostile_target();
    let combat_cfg = WorldConfig {
        seed: 19,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };

    let run_shoot = |rules: Arc<RuleBook>| {
        let mut world =
            SimWorld::new_with_rules(combat_cfg, level.clone(), rules).expect("combat world");
        let start_hp = target_hp(&mut world);
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            Command {
                angles: sim::moves::view_angles(0.0, 90.0),
                buttons: buttons::ATTACK,
                ..Command::default()
            },
        );
        for tick in 1..=120 {
            step(
                &mut world,
                tick,
                &input,
                rate.msec(tick),
                StepReason::Authority,
            );
        }
        let end_hp = target_hp(&mut world);
        (world.snapshot().hash(), start_hp - end_hp)
    };

    let (base_hash, base_dealt) = run_shoot(Arc::clone(&base_rules));
    let (loc_hash_1, loc_dealt_1) = run_shoot(Arc::clone(&loc_rules));
    let (loc_hash_2, loc_dealt_2) = run_shoot(loc_rules);
    assert_eq!(loc_hash_1, loc_hash_2);
    assert_eq!(loc_dealt_1, loc_dealt_2);
    assert_ne!(base_hash, loc_hash_1);
    assert!(base_dealt > 0);
    assert!(
        loc_dealt_1 > base_dealt,
        "2500‰ combat.location multiplier must deal strictly more damage: base={base_dealt}, loc={loc_dealt_1}"
    );

    // 2) Phase 0B arena console limit override (`world::cheats`):
    // capping `world.console.credits_most = 250` via TOML clamps a 1000-credit grant cleanly.
    let mut cap_book = RuleBook::defaults();
    cap_book
        .apply_toml("[world.console]\ncredits_most = 250\n")
        .expect("valid world.console patch");
    let cap_rules = Arc::new(cap_book);

    let grant_credits = |rules: Arc<RuleBook>| {
        let level = approved_tests::proving_ground().with_scripts(sim::probe::library_of(
            std::iter::empty(),
            Default::default(),
        ));
        let mut world = SimWorld::new_with_rules(
            WorldConfig {
                seed: 23,
                seats: 1,
                wanderers: 0,
                spawn: [0.0; 3],
                yaw: 0.0,
                sheet: Sheet::dev_soldier(),
                guests: sim::Guests::Avatars,
            },
            level,
            rules,
        )
        .expect("proving ground world");
        let mut policy = TickInput::default();
        policy.act(
            Seat(0),
            Action::Cheat(CheatOrder::Policy(sim::cheats::Rule::Host)),
        );
        step(&mut world, 1, &policy, rate.msec(1), StepReason::Authority);
        let mut credits = TickInput::default();
        credits.act(Seat(0), Action::Cheat(CheatOrder::Credits(1000)));
        let snap = step(&mut world, 2, &credits, rate.msec(2), StepReason::Authority);
        snap.goods.gold
    };

    assert_eq!(grant_credits(base_rules), 1000);
    assert_eq!(grant_credits(cap_rules), 250);
}

/// A hostile creature with bare hands, far from the player, walks to the
/// player on a path (`minds::engage`). The walk must read the world's own
/// rule book. With a short blocked time and a long step aside, the creature
/// steps sideways on its way instead of walking in a straight line.
#[test]
fn live_simworld_rulebook_steers_a_melee_walk() {
    approved_tests::init_stage_plugins();
    const HALF: f32 = 12.0;
    let rate = TickRate::default();
    let mut brawler = Sheet::dev_soldier();
    brawler.weapons = [None, None];
    brawler.items = [None; 5];
    let level = proving_with_hostile(HALF, [0.0, -10.0, 0.0], [0.0, 10.0, 0.0], brawler);
    let mut module = (**level.module().expect("module")).clone();
    module.repute = sim::module::Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    let mut nav = collision::nav::NavMesh::build(
        &floor_triangles(HALF),
        sim::walk::CLEARANCE * collision::UNIT,
    );
    if let Some(collision) = level.collision().level() {
        nav.mark(collision);
    }
    let level = level
        .with_module(module)
        .with_scripts(sim::probe::library_of(
            std::iter::empty(),
            Default::default(),
        ))
        .with_nav(nav);
    let cfg = WorldConfig {
        seed: 29,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };
    let mut sidestep_book = RuleBook::defaults();
    sidestep_book
        .apply_toml("[walking.route]\nstall_ms = 100\nheadway = 16.0\nsidestep_ms = 5000\n")
        .expect("valid walking.route patch");

    // The creature starts 20 m from the player, straight ahead along the y
    // axis. The run returns the world's hash at the end and the farthest the
    // creature got from that straight line.
    let run_walk = |rules: Arc<RuleBook>| {
        let mut world = SimWorld::new_with_rules(cfg, level.clone(), rules).expect("walk world");
        let start = world.snapshot();
        let player = start.body(Seat(0)).expect("the player's body").id.0;
        let creature = (start.entities.iter())
            .find(|e| matches!(e.kind, Kind::Object(ObjectKind::Creature, 0)))
            .expect("hostile creature exists")
            .id
            .0;
        let mut widest = 0.0f32;
        for tick in 1..=300 {
            // The creature's script tells it to attack the player.
            let mut state = world.script_state().clone();
            state.intents.insert(
                creature,
                sim::script::actions::Intent {
                    target: script_ncs::vm::ObjectId(player),
                    passive: false,
                    talent: None,
                },
            );
            world.set_script_state(state);
            let snap = step(
                &mut world,
                tick,
                &TickInput::default(),
                rate.msec(tick),
                StepReason::Authority,
            );
            let at = (snap.entities.iter())
                .find(|e| e.id.0 == creature)
                .expect("hostile creature exists")
                .position;
            widest = widest.max(at[0].abs());
        }
        (world.snapshot().hash(), widest)
    };

    let (base_hash, base_widest) = run_walk(Arc::new(RuleBook::defaults()));
    let sidestep_rules = Arc::new(sidestep_book);
    let (side_hash_1, side_widest) = run_walk(Arc::clone(&sidestep_rules));
    let (side_hash_2, _) = run_walk(sidestep_rules);
    assert_eq!(side_hash_1, side_hash_2, "the walk stays deterministic");
    assert_ne!(base_hash, side_hash_1, "the walking rules change the walk");
    assert!(
        side_widest > base_widest + 1.0,
        "the creature steps aside under the changed rules: default={base_widest}, changed={side_widest}"
    );
}

fn bench_config(label: &str, seats: u8, wanderers: u32) -> (f64, f64) {
    let mut base = Setup::pinned();
    base.world.seats = seats;
    base.world.wanderers = wanderers;
    let level = approved_tests::arena();

    // Warmup
    let mut warm = SimWorld::new(base.world, level.clone()).expect("warmup world");
    for tick in 1..=60 {
        let input = pilot(base.pilot, tick, seats);
        step(
            &mut warm,
            tick,
            &input,
            base.rate.msec(tick),
            StepReason::Authority,
        );
    }

    let mut samples_us_per_tick = Vec::with_capacity(7);
    let ticks_per_rep = 300u64;
    for rep in 0..7 {
        let mut world = SimWorld::new(base.world, level.clone()).expect("bench world");
        let start = Instant::now();
        for tick in 1..=ticks_per_rep {
            let input = pilot(base.pilot + rep, tick, seats);
            step(
                &mut world,
                tick,
                &input,
                base.rate.msec(tick),
                StepReason::Authority,
            );
        }
        let elapsed: Duration = start.elapsed();
        let us_per_tick = elapsed.as_secs_f64() * 1_000_000.0 / ticks_per_rep as f64;
        samples_us_per_tick.push(us_per_tick);
    }

    samples_us_per_tick.sort_by(f64::total_cmp);
    let median = samples_us_per_tick[samples_us_per_tick.len() / 2];
    let p95 = samples_us_per_tick[samples_us_per_tick.len() - 1];
    println!(
        "BENCH {label}: median={median:.2} us/tick, p95={p95:.2} us/tick, all={samples_us_per_tick:.2?}"
    );
    (median, p95)
}

#[test]
fn arena_step_end_to_end_benchmark() {
    approved_tests::init_stage_plugins();
    let (m40, _) = bench_config("arena 4 seats + 36 wanderers (40 actors)", 4, 36);
    let (m160, _) = bench_config("arena 4 seats + 156 wanderers (160 actors)", 4, 156);
    let _ = bench_config("arena 40 seats (40 actors)", 40, 0);
    let _ = bench_config("arena 64 seats (64 actors)", 64, 0);
    assert!(m40 > 0.0 && m160 > 0.0);
}

#[test]
fn net_client_handshake_and_prediction_with_runtime_rulebook() {
    approved_tests::init_stage_plugins();
    use net::NetTime;
    use net::handshake::{Credentials, Refusal};
    use net::link::Config as LinkConfig;
    use net::session::{Client, ClientConfig, ClientEvent, LevelRequest, Server, ServerConfig};

    let mut custom_book = RuleBook::defaults();
    let double_speed = custom_book.movement.ground.base_speed * 2.0;
    let changed = custom_book
        .apply_toml(&format!("[movement.ground]\nbase_speed = {double_speed}\n"))
        .expect("patch movement base_speed");
    assert_eq!(changed, 1);
    assert!(!custom_book.is_default());
    assert_ne!(custom_book.handshake_edition(), rules::EDITION);
    let custom_rules = Arc::new(custom_book);
    let default_rules = Arc::new(RuleBook::defaults());

    let net_creds = |name: &str, book: &RuleBook| Credentials {
        build: format!("phase0-net-test:rules-{:016x}", book.handshake_edition()),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: Vec::new(),
        name: name.to_string(),
        reconnect: None,
        client_mods: net::handshake::ClientModsSummary::default(),
        target: Default::default(),
        player: 0,
    };

    let host_peer = net::Peer::Local(0);
    let ok_peer = net::Peer::Local(1);
    let bad_peer = net::Peer::Local(2);
    let rate = TickRate::default();
    let level = approved_tests::arena();

    let world_cfg = WorldConfig {
        seed: 42,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };
    let mut host_world =
        SimWorld::new_with_rules(world_cfg, level.clone(), Arc::clone(&custom_rules))
            .expect("host arena");
    let snap0 = host_world.snapshot();

    let mut server = Server::new(
        ServerConfig {
            seats: 2,
            rate,
            every: 1,
            link: LinkConfig::loopback(),
            load_wait_us: 1_000_000,
            secret: [0x5a; 32],
            join_key: None,
            credentials: net_creds("host", &custom_rules),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(level.id()),
    );
    server.in_process(ok_peer);
    let mut now = NetTime(0);
    server.stepped_shared(now, &TickInput::default(), Arc::new(snap0));

    // 1) Client with default RuleBook handshake_edition must be refused with Refusal::Build.
    let mut bad_client = Client::connect(
        net_creds("mismatch", &default_rules),
        host_peer,
        101,
        now,
        ClientConfig {
            link: LinkConfig::loopback(),
            rules: Arc::clone(&default_rules),
            ..ClientConfig::default()
        },
    )
    .expect("bad client connect");
    let mut refused = None;
    for _ in 0..64 {
        server.can_step(now);
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == bad_peer {
                bad_client.receive(now, host_peer, &bytes);
            }
        }
        while let Some((_, bytes)) = bad_client.poll_transmit(now) {
            server.receive(now, bad_peer, &bytes);
        }
        while let Some(ev) = bad_client.poll_event() {
            if let ClientEvent::Ended(why) = ev {
                refused = Some(why);
            }
        }
        if refused.is_some() {
            break;
        }
        now = now.plus(1_000);
    }
    assert!(
        matches!(refused, Some(Refusal::Build { .. })),
        "mismatched RuleBook edition must be refused with Refusal::Build, got {refused:?}"
    );

    // 2) Client with matching custom RuleBook joins, steps, and predicts identically to host.
    let mut ok_client = Client::connect(
        net_creds("ok", &custom_rules),
        host_peer,
        202,
        now,
        ClientConfig {
            link: LinkConfig::loopback(),
            audit: true,
            nonce_key: [7; 32],
            rebase_every_us: 100_000,
            rules: Arc::clone(&custom_rules),
            ..ClientConfig::default()
        },
    )
    .expect("ok client connect");
    ok_client.in_process();

    for _ in 0..128 {
        server.can_step(now);
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == ok_peer {
                ok_client.receive(now, host_peer, &bytes);
            }
        }
        while let Some((_, bytes)) = ok_client.poll_transmit(now) {
            server.receive(now, ok_peer, &bytes);
        }
        while let Some(ev) = ok_client.poll_event() {
            if matches!(ev, ClientEvent::NeedLevel(_)) {
                ok_client.provide_level(now, Ok(level.clone()));
            }
        }
        if ok_client.awaits_level() {
            ok_client.provide_level(now, Ok(level.clone()));
        }
        if ok_client.running() && ok_client.next_tick().is_some() {
            break;
        }
        now = now.plus(1_000);
    }
    assert!(ok_client.running(), "matching client must reach Running");
    assert_eq!(ok_client.seat(), Some(Seat(0)));

    let move_cmd = Command {
        angles: sim::moves::view_angles(0.0, 90.0),
        forward: 127,
        ..Command::default()
    };
    let step_us = u64::from(rate.msec(1)) * 1_000;
    let mut host_tick = 0u64;
    let mut host_hashes = BTreeMap::new();

    for _ in 0..24 {
        now = now.plus(step_us);
        let _ = ok_client.frame(now, move_cmd);
        while let Some((_, bytes)) = ok_client.poll_transmit(now) {
            server.receive(now, ok_peer, &bytes);
        }
        if server.can_step(now) {
            host_tick += 1;
            let input = server.commands_for(host_tick);
            step(
                &mut host_world,
                host_tick,
                &input,
                rate.msec(host_tick),
                StepReason::Authority,
            );
            let snap = Arc::new(host_world.snapshot());
            host_hashes.insert(host_tick, snap.hash());
            server.stepped_shared(now, &input, snap);
        }
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == ok_peer {
                ok_client.receive(now, host_peer, &bytes);
            }
        }
        while ok_client.poll_event().is_some() {}
    }

    let cstats = ok_client.stats();
    assert_eq!(cstats.check_failures, 0);
    assert!(
        cstats.rebuilt > 0,
        "client must rebuild authority frames, stats={cstats:?}"
    );
    let audits = ok_client.take_audit();
    assert!(!audits.is_empty(), "client audit must record rebuilt ticks");
    for (_epoch, tick, hash) in audits {
        if let Some(expected) = host_hashes.get(&tick) {
            assert_eq!(hash, *expected, "authority mismatch at tick {tick}");
        }
    }

    // 3) Advance client prediction strictly locally (without delivering server datagrams)
    // and verify Client's predicted SimWorld uses custom_rules rather than RuleBook::defaults().
    let pred_base = ok_client
        .predicted()
        .expect("baseline predicted snapshot")
        .clone();
    let pred_ticks = 12u64;
    for _ in 0..pred_ticks {
        now = now.plus(step_us);
        let _ = ok_client.frame(now, move_cmd);
    }
    let client_pred = ok_client
        .predicted()
        .expect("post-step predicted snapshot")
        .clone();
    assert!(client_pred.tick > pred_base.tick);

    let mut replay_custom =
        SimWorld::from_snapshot_with_rules(&pred_base, level.clone(), Arc::clone(&custom_rules))
            .expect("custom prediction replay");
    let mut replay_default = SimWorld::from_snapshot_with_rules(&pred_base, level, default_rules)
        .expect("default prediction replay");
    let mut solo_input = TickInput::default();
    solo_input.insert(Seat(0), move_cmd);
    for t in (pred_base.tick + 1)..=client_pred.tick {
        step(
            &mut replay_custom,
            t,
            &solo_input,
            rate.msec(t),
            StepReason::Predict,
        );
        step(
            &mut replay_default,
            t,
            &solo_input,
            rate.msec(t),
            StepReason::Predict,
        );
    }
    assert_eq!(
        client_pred.hash(),
        replay_custom.snapshot().hash(),
        "Client prediction must match custom RuleBook bit-for-bit"
    );
    assert_ne!(
        client_pred.hash(),
        replay_default.snapshot().hash(),
        "Client prediction must diverge from default RuleBook"
    );
}

#[cfg(feature = "rig")]
#[test]
fn game_loaded_profile_rules_and_install_isolation() {
    approved_tests::init_stage_plugins();
    let root = std::env::temp_dir().join(format!("kjk-phase0-game-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let install_dir = root.join("kotor1");
    let dirty_install_dir = root.join("kotor1-dirty");
    let mod_a_dir = root.join("mods/01_base");
    let mod_b_dir = root.join("mods/02_balance");

    let k1_files: &[(&str, &[u8])] = &[
        ("chitin.key", &empty_chitin_key()),
        ("dialog.tlk", b"TLK V3.0"),
        ("modules/placeholder.txt", b"module-data"),
        ("override/base.dlg", b"BASE_DLG"),
    ];
    write_fixture_files(&install_dir, k1_files);
    write_fixture_files(&dirty_install_dir, k1_files);
    let clean_manifest =
        CleanManifest::from_dir(Game::Kotor1, &install_dir, vec!["override/".into()])
            .expect("capture clean manifest");
    // Dirty the second install copy after capturing the clean manifest.
    write_fixture_files(
        &dirty_install_dir,
        &[("override/untracked_dirty.dlg", b"DIRTY")],
    );

    write_fixture_files(
        &mod_a_dir,
        &[
            (
                "rules/01_move.toml",
                b"[movement.ground]\nbase_speed = 350.0\n",
            ),
            ("override/mod_file.dlg", b"MOD_01"),
        ],
    );
    write_fixture_files(
        &mod_b_dir,
        &[
            (
                "rules/02_move.toml",
                b"[movement.ground]\nbase_speed = 450.0\n",
            ),
            ("override/mod_file.dlg", b"MOD_02"),
            ("override/base.dlg", b"OVERRIDE_BY_MOD_02"),
        ],
    );
    write_fixture_files(
        &root,
        &[
            (
                "rules_final.toml",
                b"[movement.ground]\nbase_speed = 550.0\n",
            ),
            (
                "bad_override.toml",
                b"[nonexistent_section]\nbad_field = 1\n",
            ),
        ],
    );

    let mod_layers = vec![
        ProfileLayer {
            name: "base".into(),
            kind: LayerKind::Install,
            path: None,
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        },
        ProfileLayer {
            name: "override".into(),
            kind: LayerKind::Override,
            path: None,
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        },
        ProfileLayer {
            name: "mod-01".into(),
            kind: LayerKind::ModFolder,
            path: Some(PathBuf::from("mods/01_base")),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        },
        ProfileLayer {
            name: "mod-02".into(),
            kind: LayerKind::ModFolder,
            path: Some(PathBuf::from("mods/02_balance")),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        },
    ];

    // Without rules_override: mod-02's 02_move.toml wins over mod-01's 01_move.toml.
    let mods_only_profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "mods-only".into(),
        game: Game::Kotor1,
        rules_override: None,
        layers: mod_layers.clone(),
        foundation: Default::default(),
        manager: Default::default(),
    };
    let mods_only_path = root.join("mods_only.toml");
    std::fs::write(&mods_only_path, mods_only_profile.to_toml()).expect("write mods_only");
    let mods_only_loaded =
        kjk_game::profile::LoadedProfile::from_file(&mods_only_path).expect("load mods_only");
    assert!((mods_only_loaded.rules.movement.ground.base_speed - 450.0).abs() < 1e-6);
    assert_eq!(mods_only_loaded.applied_rule_files.len(), 2);

    // With rules_override: rules_final.toml wins last over both mod folders.
    let full_profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "full-profile".into(),
        game: Game::Kotor1,
        rules_override: Some(PathBuf::from("rules_final.toml")),
        layers: mod_layers.clone(),
        foundation: Default::default(),
        manager: Default::default(),
    };
    let full_path = root.join("full.toml");
    std::fs::write(&full_path, full_profile.to_toml()).expect("write full profile");
    let loaded = kjk_game::profile::LoadedProfile::from_file(&full_path).expect("load full");
    assert!((loaded.rules.movement.ground.base_speed - 550.0).abs() < 1e-6);
    assert_eq!(loaded.applied_rule_files.len(), 3);
    assert_eq!(loaded.applied_rule_count, 3);

    // Invalid override file fails with path context.
    let bad_profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "bad-profile".into(),
        game: Game::Kotor1,
        rules_override: Some(PathBuf::from("bad_override.toml")),
        layers: mod_layers,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let bad_path = root.join("bad.toml");
    std::fs::write(&bad_path, bad_profile.to_toml()).expect("write bad profile");
    let err = kjk_game::profile::LoadedProfile::from_file(&bad_path)
        .expect_err("invalid override must fail");
    assert!(
        err.contains("bad_override.toml"),
        "error should name failing file, got: {err}"
    );

    // Open clean install both vanilla and with profile; check cache isolation and zero disk writes.
    let before_digests = snapshot_digests(&install_dir);
    let clean_install = vfs::install_at(Game::Kotor1, &install_dir).expect("synthetic kotor1");
    let clean_discovery = vfs::Discovery {
        installs: vec![clean_install],
        refusals: Vec::new(),
    };

    let vanilla = kjk_game::installs::open(&clean_discovery, Game::Kotor1).expect("open vanilla");
    let profiled = kjk_game::installs::open_with_profile(
        &clean_discovery,
        Game::Kotor1,
        &loaded,
        Some(&clean_manifest),
    )
    .expect("open profiled");

    let read_dlg = |r: &Resolver, name: &str| {
        r.find(name, ResType::DLG)
            .expect("resource found")
            .location
            .read()
            .expect("resource bytes")
    };
    assert_eq!(
        read_dlg(vanilla.base().expect("vanilla base"), "base"),
        b"BASE_DLG"
    );
    assert!(
        vanilla
            .base()
            .expect("vanilla base")
            .find("mod_file", ResType::DLG)
            .is_none()
    );
    assert_eq!(
        read_dlg(profiled.base().expect("profiled base"), "base"),
        b"OVERRIDE_BY_MOD_02"
    );
    assert_eq!(
        read_dlg(profiled.base().expect("profiled base"), "mod_file"),
        b"MOD_02"
    );
    assert_eq!(profiled.purity(), InstallPurity::Clean);
    assert_eq!(snapshot_digests(&install_dir), before_digests);

    // Dirty install still opens (non-blocking) and surfaces InstallPurity::Dirty via purity().
    let dirty_install =
        vfs::install_at(Game::Kotor1, &dirty_install_dir).expect("synthetic dirty kotor1");
    let dirty_discovery = vfs::Discovery {
        installs: vec![dirty_install],
        refusals: Vec::new(),
    };
    let dirty_opened = kjk_game::installs::open_with_profile(
        &dirty_discovery,
        Game::Kotor1,
        &mods_only_loaded,
        Some(&clean_manifest),
    )
    .expect("dirty install opens non-blockingly");
    assert!(
        matches!(dirty_opened.purity(), InstallPurity::Dirty { .. }),
        "expected Dirty purity, got {:?}",
        dirty_opened.purity()
    );

    // solo::credentials_with_rules stamps the customized RuleBook handshake_edition()
    // into `rules_edition` while keeping `build` pure `KJK_GIT_SHA` (Protocol v19+).
    let vanilla_creds = kjk_game::solo::credentials("tester", Vec::new());
    let mod_creds = kjk_game::solo::credentials_with_rules("tester", Vec::new(), &loaded.rules);
    assert_eq!(vanilla_creds.build, mod_creds.build);
    assert_ne!(vanilla_creds.rules_edition, mod_creds.rules_edition);
    assert_eq!(mod_creds.rules_edition, loaded.rules.handshake_edition());

    // Co-op world/fast digests isolate profiled installs from vanilla ones.
    let fp = vfs::fingerprint::world_fingerprint(
        Game::Kotor1,
        &vanilla.index,
        &root.join("k1.world.fp"),
        &mut |_, _| {},
    )
    .expect("k1 world fingerprint");
    let vanilla_world = vanilla.world(&fp);
    let profiled_world = profiled.world(&fp);
    assert_ne!(vanilla_world.digest, profiled_world.digest);
    assert!(
        !vanilla_world
            .groups
            .iter()
            .any(|(g, _)| g == vfs::fingerprint::PROFILE_GROUP)
    );
    assert!(
        profiled_world
            .groups
            .iter()
            .any(|(g, _)| g == vfs::fingerprint::PROFILE_GROUP)
    );
    assert_ne!(vanilla.fast_world_digest(), profiled.fast_world_digest());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn vfs_profile_world_data_coop_fingerprint() {
    approved_tests::init_stage_plugins();
    use net::NetTime;
    use net::handshake::{Credentials, GameFingerprint, Refusal};
    use net::link::Config as LinkConfig;
    use net::session::{Client, ClientConfig, ClientEvent, LevelRequest, Server, ServerConfig};
    use vfs::fingerprint::{PROFILE_GROUP, world_fingerprint};

    let root = std::env::temp_dir().join(format!("kjk-phase1-0-coop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let install_dir = root.join("install");
    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("dialog.tlk", b"TLK V3.0"),
            ("modules/placeholder.txt", b"module-data"),
            ("override/base.dlg", b"BASE"),
        ],
    );
    let idx = DirIndex::build(&install_dir).expect("install idx");
    let base_print = world_fingerprint(Game::Kotor1, &idx, &root.join("world.fp"), &mut |_, _| {})
        .expect("world fingerprint");
    let vanilla_world = base_print.world();

    let mod_1 = root.join("host_mods/a");
    let mod_2 = root.join("host_mods/b");
    let mirror_1 = root.join("guest_mods/renamed_first");
    let mirror_2 = root.join("guest_mods/renamed_second");
    let diff_2 = root.join("bad_guest_mods/b");

    write_fixture_files(&mod_1, &[("override/shared.dlg", b"MOD1")]);
    write_fixture_files(&mod_2, &[("override/extra.dlg", b"MOD2")]);
    write_fixture_files(&mirror_1, &[("override/shared.dlg", b"MOD1")]);
    write_fixture_files(&mirror_2, &[("override/extra.dlg", b"MOD2")]);
    write_fixture_files(&diff_2, &[("override/extra.dlg", b"MOD2_DIFFERENT")]);

    let stock_layers = vec![
        ProfileLayer {
            name: "base".into(),
            kind: LayerKind::Install,
            path: None,
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        },
        ProfileLayer {
            name: "override".into(),
            kind: LayerKind::Override,
            path: None,
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        },
        ProfileLayer {
            name: "workshop".into(),
            kind: LayerKind::Workshop,
            path: None,
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        },
    ];

    // 1) Stock-equivalent profile leaves content_digest() as None and WorldData untouched.
    let stock_profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "stock-equiv".into(),
        game: Game::Kotor1,
        rules_override: None,
        layers: stock_layers.clone(),
        foundation: Default::default(),
        manager: Default::default(),
    };
    let stock_mount =
        ProfileMount::stage(stock_profile, Some(&root), &install_dir, None).expect("stage stock");
    assert_eq!(stock_mount.content_digest().expect("digest"), None);
    assert_eq!(vanilla_world.clone().with_profile(None), vanilla_world);

    // 2) Disabling Override without ModFolders still produces a distinct profile digest.
    let mut no_ovr_layers = stock_layers.clone();
    no_ovr_layers[1].enabled = false;
    let no_ovr_profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "no-override".into(),
        game: Game::Kotor1,
        rules_override: None,
        layers: no_ovr_layers,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let no_ovr_mount =
        ProfileMount::stage(no_ovr_profile, Some(&root), &install_dir, None).expect("no override");
    let no_ovr_digest = no_ovr_mount
        .content_digest()
        .expect("digest")
        .expect("override disabled must change profile digest");

    let make_mount = |name: &str, folders: &[(&str, PathBuf)]| {
        let mut layers = stock_layers.clone();
        for (layer_name, path) in folders {
            layers.push(ProfileLayer {
                name: (*layer_name).to_string(),
                kind: LayerKind::ModFolder,
                path: Some(path.clone()),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            });
        }
        ProfileMount::stage(
            Profile {
                schema_version: Profile::SCHEMA_VERSION,
                name: name.into(),
                game: Game::Kotor1,
                rules_override: None,
                layers,
                foundation: Default::default(),
                manager: Default::default(),
            },
            Some(&root),
            &install_dir,
            None,
        )
        .expect("stage mod profile")
    };

    let host_mount = make_mount("host", &[("alpha", mod_1.clone()), ("beta", mod_2.clone())]);
    let ok_guest_mount = make_mount(
        "guest-mirror",
        &[("custom-1", mirror_1), ("custom-2", mirror_2)],
    );
    let swapped_mount = make_mount("swapped", &[("beta", mod_2), ("alpha", mod_1.clone())]);
    let bad_guest_mount = make_mount("guest-bad", &[("alpha", mod_1), ("beta", diff_2)]);

    let d_host = host_mount.content_digest().expect("host").expect("some");
    let d_mirror = ok_guest_mount
        .content_digest()
        .expect("mirror")
        .expect("some");
    let d_swapped = swapped_mount
        .content_digest()
        .expect("swapped")
        .expect("some");
    let d_bad = bad_guest_mount
        .content_digest()
        .expect("bad")
        .expect("some");

    assert_eq!(
        d_host, d_mirror,
        "identical files in identical order must hash identically across folder/layer names"
    );
    assert_ne!(d_host, d_swapped, "swapping layer order must change digest");
    assert_ne!(d_host, d_bad, "modified mod file must change digest");
    assert_ne!(d_host, no_ovr_digest);

    let host_world = vanilla_world.clone().with_profile(Some(d_host));
    let ok_world = vanilla_world.clone().with_profile(Some(d_mirror));
    let bad_world = vanilla_world.clone().with_profile(Some(d_bad));
    assert_eq!(host_world, ok_world);
    assert_ne!(host_world.digest, vanilla_world.digest);
    assert_ne!(host_world.digest, bad_world.digest);
    assert!(
        host_world
            .groups
            .iter()
            .any(|(g, d)| g == PROFILE_GROUP && *d == d_host)
    );

    // 3) Co-op handshake with identical RuleBook refuses mismatched ModFolder via Refusal::GameData
    // and accepts matching ModFolder.
    let creds = |name: &str, world: &vfs::fingerprint::WorldData| Credentials {
        build: format!("phase1-0-coop:rules-{:016x}", rules::EDITION),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: vec![GameFingerprint {
            game: Game::Kotor1.key().to_string(),
            digest: world.digest,
            groups: world.groups.clone(),
        }],
        name: name.to_string(),
        reconnect: None,
        client_mods: net::handshake::ClientModsSummary::default(),
        target: Default::default(),
        player: 0,
    };

    let host_peer = net::Peer::Local(0);
    let bad_peer = net::Peer::Local(1);
    let ok_peer = net::Peer::Local(2);
    let level = approved_tests::arena();
    let cfg = WorldConfig {
        seed: 9,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };
    let mut host_sim = SimWorld::new(cfg, level.clone()).expect("host arena");
    let mut server = Server::new(
        ServerConfig {
            seats: 2,
            rate: TickRate::default(),
            every: 1,
            link: LinkConfig::loopback(),
            load_wait_us: 1_000_000,
            secret: [0x33; 32],
            join_key: None,
            credentials: creds("host", &host_world),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(level.id()),
    );
    let mut now = NetTime(0);
    server.stepped_shared(now, &TickInput::default(), Arc::new(host_sim.snapshot()));

    let mut bad_client = Client::connect(
        creds("bad-guest", &bad_world),
        host_peer,
        11,
        now,
        ClientConfig {
            link: LinkConfig::loopback(),
            ..ClientConfig::default()
        },
    )
    .expect("bad client connect");
    let mut refused = None;
    for _ in 0..64 {
        server.can_step(now);
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == bad_peer {
                bad_client.receive(now, host_peer, &bytes);
            }
        }
        while let Some((_, bytes)) = bad_client.poll_transmit(now) {
            server.receive(now, bad_peer, &bytes);
        }
        while let Some(ev) = bad_client.poll_event() {
            if let ClientEvent::Ended(why) = ev {
                refused = Some(why);
            }
        }
        if refused.is_some() {
            break;
        }
        now = now.plus(1_000);
    }
    assert_eq!(
        refused,
        Some(Refusal::GameData {
            game: "k1".to_string(),
            groups: vec![PROFILE_GROUP.to_string()],
        })
    );

    let mut ok_client = Client::connect(
        creds("ok-guest", &ok_world),
        host_peer,
        12,
        now,
        ClientConfig {
            link: LinkConfig::loopback(),
            ..ClientConfig::default()
        },
    )
    .expect("ok client connect");
    ok_client.in_process();
    server.in_process(ok_peer);
    for _ in 0..128 {
        server.can_step(now);
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == ok_peer {
                ok_client.receive(now, host_peer, &bytes);
            }
        }
        while let Some((_, bytes)) = ok_client.poll_transmit(now) {
            server.receive(now, ok_peer, &bytes);
        }
        while let Some(ev) = ok_client.poll_event() {
            if matches!(ev, ClientEvent::NeedLevel(_)) {
                ok_client.provide_level(now, Ok(level.clone()));
            }
        }
        if ok_client.awaits_level() {
            ok_client.provide_level(now, Ok(level.clone()));
        }
        if ok_client.running() {
            break;
        }
        now = now.plus(1_000);
    }
    assert!(
        ok_client.running(),
        "matching profile guest must reach Running"
    );
    assert_eq!(ok_client.seat(), Some(Seat(0)));

    let _ = std::fs::remove_dir_all(&root);
}

/// The Default profile that the mod manager makes for each game loads what
/// no profile loads. An install opened with it has the digests of an install
/// opened without a profile, so co-op, the area caches and the patch cache
/// see no change for a player who never touches mods (plan section 25).
/// It opens the install through the game crate, which only the `rig` feature
/// links, as `game_loaded_profile_rules_and_install_isolation` does.
#[cfg(feature = "rig")]
#[test]
fn default_profile_matches_no_profile() {
    approved_tests::init_stage_plugins();
    let root = std::env::temp_dir().join(format!("kjk-default-profile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    // The program's name tells the two games apart.
    for (game, program) in [
        (Game::Kotor1, "swkotor.exe"),
        (Game::Kotor2, "swkotor2.exe"),
    ] {
        let install_dir = root.join(game.key());
        write_fixture_files(
            &install_dir,
            &[
                ("chitin.key", &empty_chitin_key()),
                ("dialog.tlk", b"TLK V3.0"),
                ("modules/placeholder.txt", b"module-data"),
                ("override/base.dlg", b"BASE_DLG"),
                (program, b"MZ"),
            ],
        );
        let profile = Profile::stock("Default", game);
        assert!(profile.is_stock_equivalent(), "{game:?}");
        let path = root.join(format!("default-{}.toml", game.key()));
        std::fs::write(&path, profile.to_toml()).expect("write the Default profile");
        let loaded =
            kjk_game::profile::LoadedProfile::from_file(&path).expect("load the Default profile");
        let discovery = vfs::Discovery {
            installs: vec![vfs::install_at(game, &install_dir).expect("synthetic install")],
            refusals: Vec::new(),
        };
        let plain = kjk_game::installs::open(&discovery, game).expect("open without a profile");
        let profiled = kjk_game::installs::open_with_profile(&discovery, game, &loaded, None)
            .expect("open with the Default profile");
        assert_eq!(
            profiled.fast_world_digest(),
            plain.fast_world_digest(),
            "{game:?}"
        );
        assert_eq!(profiled.sim_profile_digest(), None, "{game:?}");
        assert_eq!(plain.sim_profile_digest(), None, "{game:?}");
        assert_eq!(profiled.full_profile_digest(), None, "{game:?}");
        assert_eq!(plain.full_profile_digest(), None, "{game:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
