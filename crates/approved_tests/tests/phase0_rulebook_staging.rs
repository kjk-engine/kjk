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

fn proving_with_hostile_target() -> Level {
    let proving = sim::determinism::proving_ground();
    let mut module = (**proving.module().expect("proving ground module")).clone();
    module.entry.position = [0.0, 0.0, 0.0];
    module.entry.yaw = 90.0;

    let mut builder = LevelBuilder::new();
    let floor = Tag::level(Contents::SOLID, 1);
    let a = [-10.0f32, -10.0, 0.0];
    let b = [10.0f32, -10.0, 0.0];
    let c = [10.0f32, 10.0, 0.0];
    let d = [-10.0f32, 10.0, 0.0];
    builder.triangle([a, b, c], floor);
    builder.triangle([a, c, d], floor);

    let mut target = match &module.placements[0] {
        Placement::Own(gate) => gate.clone(),
        _ => panic!("expected own gate placement in proving ground"),
    };
    target.kind = ObjectKind::Creature;
    target.tag = "phase0_target".into();
    target.opens = Opens::Never;
    target.position = [0.0, 3.0, 0.0];
    target.faction = factions::HOSTILE_1;
    let mut target_sheet = Sheet::dev_soldier();
    target_sheet.faction = factions::HOSTILE_1;
    target_sheet.max_hp = 200;
    target_sheet.defence = 0;
    target.sheet = Some(target_sheet);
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

fn actor_position(world: &mut SimWorld, seat: Seat) -> [f32; 3] {
    let snap = world.snapshot();
    snap.entities
        .iter()
        .find(|e| e.kind == Kind::Avatar(seat))
        .expect("seat entity exists")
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
        let mut world = SimWorld::new_with_rules(cfg, Level::arena(), rules).expect("arena world");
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
        (world.snapshot().hash(), actor_position(&mut world, Seat(0)))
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
        let level = sim::determinism::proving_ground().with_scripts(sim::probe::library_of(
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

fn bench_config(label: &str, seats: u8, wanderers: u32) -> (f64, f64) {
    let mut base = Setup::pinned();
    base.world.seats = seats;
    base.world.wanderers = wanderers;
    let level = Level::arena();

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
    let (m40, _) = bench_config("arena 4 seats + 36 wanderers (40 actors)", 4, 36);
    let (m160, _) = bench_config("arena 4 seats + 156 wanderers (160 actors)", 4, 156);
    let _ = bench_config("arena 40 seats (40 actors)", 40, 0);
    let _ = bench_config("arena 64 seats (64 actors)", 64, 0);
    assert!(m40 > 0.0 && m160 > 0.0);
}
