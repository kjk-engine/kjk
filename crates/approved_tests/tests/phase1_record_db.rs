use std::fs;
use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::rim::write as rim_write;
use fmt_odyssey::twoda::TwoDa;
use record::{
    ModEntry, ModManifest, RecordDB, RecordError, RecordId, SolveError, SolvedMod,
    parse_record_toml, solve_order,
};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

fn make_temp_root(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kjk-phase1-record-db-{label}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp root");
    dir
}

fn empty_chitin_key() -> Vec<u8> {
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    key
}

fn write_files(root: &Path, files: &[(&str, &[u8])]) {
    for (rel, bytes) in files {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(&path, bytes).expect("write");
    }
}

fn make_two_da(cols: &[&str], rows: &[(&str, &[&str])]) -> TwoDa {
    TwoDa {
        columns: cols.iter().map(|c| c.as_bytes().to_vec()).collect(),
        row_labels: rows.iter().map(|(l, _)| l.as_bytes().to_vec()).collect(),
        cells: rows
            .iter()
            .map(|(_, vals)| vals.iter().map(|v| v.as_bytes().to_vec()).collect())
            .collect(),
        column_separator: b'\t',
        row_separator: b'\t',
    }
}

fn make_item_uti(tag: &str, cost: u32, feats: &[u16]) -> Gff {
    let feat_list = feats
        .iter()
        .map(|&row| GffStruct {
            id: 0,
            fields: vec![GffField {
                label: b"Feat".to_vec(),
                value: GffValue::Word(row),
            }],
        })
        .collect();
    Gff {
        file_type: *b"UTI ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(tag.as_bytes().to_vec()),
                },
                GffField {
                    label: b"Cost".to_vec(),
                    value: GffValue::Dword(cost),
                },
                GffField {
                    label: b"LocalizedName".to_vec(),
                    value: GffValue::LocString(LocString {
                        strref: u32::MAX,
                        strings: vec![(0, tag.as_bytes().to_vec())],
                    }),
                },
                GffField {
                    label: b"FeatList".to_vec(),
                    value: GffValue::List(feat_list),
                },
            ],
        },
    }
}

fn build_synthetic_install(install_dir: &Path) -> DirIndex {
    let spells = make_two_da(
        &["label", "forcepoints", "name", "prerequisites"],
        &[
            ("0", &["FORCE_POWER_BASE", "10", "1", "****"]),
            ("1", &["FORCE_POWER_KEEP", "15", "2", "****"]),
        ],
    );
    let feats = make_two_da(
        &["label", "name", "spellid"],
        &[("0", &["FEAT_BASE", "10", "****"])],
    );
    let mod_a_rim = rim_write(&[(
        "g_i_datapad002".to_string(),
        ResType::UTI,
        make_item_uti("MOD_A_DATAPAD", 5, &[]).write(),
    )])
    .expect("mod_a rim");
    let mod_b_rim = rim_write(&[(
        "g_i_datapad002".to_string(),
        ResType::UTI,
        make_item_uti("MOD_B_DATAPAD", 7, &[]).write(),
    )])
    .expect("mod_b rim");
    let global_item = make_item_uti("GLOBAL_BLADE", 100, &[0]);

    let talk = fmt_odyssey::tlk::Tlk {
        language: 0,
        entries: Vec::new(),
        lent: Default::default(),
    };
    write_files(
        install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("dialog.tlk", &talk.write()),
            ("override/spells.2da", &spells.write()),
            ("override/feat.2da", &feats.write()),
            ("override/global_sword.uti", &global_item.write()),
            ("modules/mod_a.rim", &mod_a_rim),
            ("modules/mod_b.rim", &mod_b_rim),
        ],
    );
    DirIndex::build(install_dir).expect("index install")
}

#[test]
fn record_id_parsing_and_toml_patch_syntax() {
    let twoda = RecordId::parse("K1:2da/Spells/Force_Push").expect("2da id");
    assert_eq!(twoda.to_string(), "k1:2da/spells/force_push");
    assert_eq!(twoda.module(), None);

    let ov = RecordId::parse("tsl:override/UTI/My_Sword").expect("override gff");
    assert_eq!(ov.to_string(), "tsl:override/uti/my_sword");

    let mod_scoped = RecordId::parse("k1:mod/Tar_M02aa/uti/g_i_datapad002").expect("module gff");
    assert_eq!(
        mod_scoped.to_string(),
        "k1:mod/tar_m02aa/uti/g_i_datapad002"
    );
    assert_eq!(mod_scoped.module(), Some("tar_m02aa"));

    // Non-GFF extensions under override/mod must be rejected cleanly.
    assert!(RecordId::parse("k1:override/2da/spells").is_err());
    assert!(RecordId::parse("k1:2da/spells/../bad").is_err());

    // Valid TOML list ops, ref_row, clear, and deleted tombstone parse; invalid syntax fails.
    let parsed = parse_record_toml(
        r#"
[[records]]
record = "k1:override/uti/my_sword"
[records.fields]
Cost = 250
FeatList = { add = [{ Feat = { ref_row = "feat:duelist" } }], remove = [{ Feat = 0 }] }
OldField = { clear = true }

[[records]]
record = "k1:2da/spells/obsolete_spell"
deleted = true
"#,
        "test.rec.toml",
    )
    .expect("valid TOML ops");
    assert_eq!(parsed.len(), 2);
    assert!(parsed[1].deleted);

    assert!(
        parse_record_toml(
            r#"
record = "k1:override/uti/bad"
[fields]
x = { ref_row = "spells:push", extra = 1 }
"#,
            "bad.rec.toml",
        )
        .is_err()
    );
}

#[test]
fn solver_honors_profile_order_tie_breaking_dependencies_and_errors() {
    let manifest = |id: &str, game: &str, extra: &str| {
        ModManifest::from_toml(&format!(
            "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ngame = \"{game}\"\nengine_api = \"0.1\"\n{extra}\n"
        ))
        .expect("manifest")
    };

    // Profile index is primary tie-breaker (not alphabetical mod.id).
    let m_z = manifest("zeta", "k1", "");
    let m_a = manifest("alpha", "k1", "");
    let order1 = solve_order(
        &[
            ModEntry {
                manifest: m_z.clone(),
                root: PathBuf::from("z"),
                profile_index: Some(0),
            },
            ModEntry {
                manifest: m_a.clone(),
                root: PathBuf::from("a"),
                profile_index: Some(1),
            },
        ],
        Some(Game::Kotor1),
    )
    .expect("profile index 0 first");
    assert_eq!(order1.mods[0].manifest.id, "zeta");
    assert_eq!(order1.mods[1].manifest.id, "alpha");

    // Reversing player profile order flips solved order cleanly.
    let order2 = solve_order(
        &[
            ModEntry {
                manifest: m_z.clone(),
                root: PathBuf::from("z"),
                profile_index: Some(5),
            },
            ModEntry {
                manifest: m_a.clone(),
                root: PathBuf::from("a"),
                profile_index: Some(2),
            },
        ],
        Some(Game::Kotor1),
    )
    .expect("profile index 2 first");
    assert_eq!(order2.mods[0].manifest.id, "alpha");
    assert_eq!(order2.mods[1].manifest.id, "zeta");

    // Explicit `after` overrides player profile order.
    let m_first = manifest("first", "k1", "[order]\noptional_after = [\"second\"]");
    let m_second = manifest("second", "k1", "");
    let dep_order = solve_order(
        &[
            ModEntry {
                manifest: m_first,
                root: PathBuf::from("first"),
                profile_index: Some(0),
            },
            ModEntry {
                manifest: m_second,
                root: PathBuf::from("second"),
                profile_index: Some(1),
            },
        ],
        Some(Game::Kotor1),
    )
    .expect("optional_after enforces second before first");
    assert_eq!(dep_order.mods[0].manifest.id, "second");
    assert_eq!(dep_order.mods[1].manifest.id, "first");

    // Missing dependency error.
    let err_missing = solve_order(
        &[ModEntry {
            manifest: manifest("orphan", "k1", "[requires]\nmods = [\"base_pack\"]"),
            root: PathBuf::from("o"),
            profile_index: Some(0),
        }],
        Some(Game::Kotor1),
    )
    .expect_err("missing dep");
    assert!(matches!(err_missing, SolveError::MissingDependency { .. }));

    // Conflict error.
    let err_conflict = solve_order(
        &[
            ModEntry {
                manifest: manifest("a", "k1", "[requires]\nconflicts = [\"b\"]"),
                root: PathBuf::from("a"),
                profile_index: Some(0),
            },
            ModEntry {
                manifest: manifest("b", "k1", ""),
                root: PathBuf::from("b"),
                profile_index: Some(1),
            },
        ],
        Some(Game::Kotor1),
    )
    .expect_err("conflict");
    assert!(matches!(err_conflict, SolveError::Conflict { .. }));

    // Cycle error.
    let err_cycle = solve_order(
        &[
            ModEntry {
                manifest: manifest("x", "k1", "[order]\nafter = [\"y\"]"),
                root: PathBuf::from("x"),
                profile_index: Some(0),
            },
            ModEntry {
                manifest: manifest("y", "k1", "[order]\nafter = [\"x\"]"),
                root: PathBuf::from("y"),
                profile_index: Some(1),
            },
        ],
        Some(Game::Kotor1),
    )
    .expect_err("cycle");
    assert!(matches!(err_cycle, SolveError::Cycle(_)));

    // Wrong game error.
    let err_game = solve_order(
        &[ModEntry {
            manifest: manifest("tsl_only", "tsl", ""),
            root: PathBuf::from("t"),
            profile_index: Some(0),
        }],
        Some(Game::Kotor1),
    )
    .expect_err("wrong game");
    assert!(matches!(err_game, SolveError::WrongGame { .. }));
}

#[test]
fn record_db_merges_fields_resolves_ref_rows_and_isolates_modules() {
    let root = make_temp_root("merge");
    let install_dir = root.join("install");
    let mod_a_dir = root.join("mods/mod_a");
    let mod_b_dir = root.join("mods/mod_b");

    let index = build_synthetic_install(&install_dir);
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("base");

    let m_a = ModManifest::from_toml(
        "[mod]\nid = \"mod_a\"\nname = \"Mod A\"\nversion = \"1.0\"\ngame = \"k1\"\nengine_api = \"0.1\"\n",
    )
    .unwrap();
    let m_b = ModManifest::from_toml(
        "[mod]\nid = \"mod_b\"\nname = \"Mod B\"\nversion = \"1.0\"\ngame = \"k1\"\nengine_api = \"0.1\"\n[order]\nafter = [\"mod_a\"]\n",
    )
    .unwrap();

    // Unmodded / empty SolvedMod list leaves RecordDB empty.
    let empty_db = RecordDB::build(Game::Kotor1, &index, &base, &[]).expect("empty build");
    assert!(empty_db.is_empty());
    assert!(empty_db.global_layer().is_none());

    // Mod A: disjointly edits forcepoints on row 0, deletes row 0? No, deletes FORCE_POWER_KEEP (row 1)
    //Wait: keep row count invariant: Mod A deletes FORCE_POWER_BASE (row 0) tombstone (blank cells),
    // creates new feat + new spell referencing `{ ref_row = "feat:kjk_duelist" }`, edits global_sword Tag,
    // and edits mod_a's g_i_datapad002 Cost!
    write_files(
        &mod_a_dir,
        &[(
            "records/01_base.rec.toml",
            br#"
[[records]]
record = "k1:2da/spells/force_power_base"
deleted = true

[[records]]
record = "k1:2da/feat/kjk_duelist"
[records.fields]
name = "9001"
spellid = { ref_row = "spells:kjk_force_push" }

[[records]]
record = "k1:2da/spells/kjk_force_push"
[records.fields]
forcepoints = "25"
name = "8001"

[[records]]
record = "k1:override/uti/global_sword"
[records.fields]
Tag = "MERGED_BLADE"
FeatList = { add = [{ Feat = { ref_row = "feat:kjk_duelist" } }], remove = [{ Feat = 0 }] }

[[records]]
record = "k1:mod/mod_a/uti/g_i_datapad002"
[records.fields]
Cost = 42
"#,
        )],
    );

    // Mod B: cleanly edits `name` on kjk_force_push (CONFLICTs on `name`, disjointly adds `prerequisites`)
    // and edits `Cost` on global_sword (disjoint from Mod A's `Tag` and `FeatList`)!
    write_files(
        &mod_b_dir,
        &[(
            "records/01_override.rec.toml",
            br#"
[[records]]
record = "k1:2da/spells/kjk_force_push"
[records.fields]
name = "8888"
prerequisites = { ref_row = "spells:force_power_keep" }

[[records]]
record = "k1:override/uti/global_sword"
[records.fields]
Cost = 777

[[records]]
record = "k1:mod/mod_b/uti/g_i_datapad002"
[records.fields]
Tag = "MOD_B_ONLY_TAG"
"#,
        )],
    );

    let solved = vec![
        SolvedMod {
            manifest: m_a,
            root: mod_a_dir.clone(),
            profile_index: Some(0),
        },
        SolvedMod {
            manifest: m_b,
            root: mod_b_dir.clone(),
            profile_index: Some(1),
        },
    ];

    let db = RecordDB::build(Game::Kotor1, &index, &base, &solved).expect("build record db");
    assert!(!db.is_empty());

    // Exact 1 conflict: `spells/kjk_force_push.name` modified by mod_a then mod_b.
    // `global_sword` (`Tag`+`FeatList` vs `Cost`) and `kjk_force_push.prerequisites`/`forcepoints` merged cleanly!
    assert_eq!(db.conflicts().len(), 1, "conflicts: {:?}", db.conflicts());
    let conflict = &db.conflicts()[0];
    assert_eq!(conflict.record.to_string(), "k1:2da/spells/kjk_force_push");
    assert_eq!(conflict.field, "name");
    assert_eq!(conflict.previous_mod, "mod_a");
    assert_eq!(conflict.winner_mod, "mod_b");

    let push_id = RecordId::parse("k1:2da/spells/kjk_force_push").unwrap();
    assert_eq!(
        db.provenance(&push_id, "forcepoints")
            .map(|p| p.mod_id.as_str()),
        Some("mod_a")
    );
    assert_eq!(
        db.provenance(&push_id, "name").map(|p| p.mod_id.as_str()),
        Some("mod_b")
    );
    assert!(db.is_deleted(&RecordId::parse("k1:2da/spells/force_power_base").unwrap()));

    // Layer merged resources over base Resolver using `Location::held`.
    let global_layer = db.global_layer().expect("global layer");
    let res_global = base.with_layer(global_layer);
    let spells = res_global.two_da("spells").expect("merged spells.2da");
    // Tombstone preserved row indices: KEEP is still row 1, KJK_FORCE_PUSH is row 2!
    assert_eq!(spells.text(0, "label"), None);
    assert_eq!(spells.find("label", "FORCE_POWER_KEEP"), Some(1));
    assert_eq!(spells.find("label", "kjk_force_push"), Some(2));
    assert_eq!(spells.text(2, "forcepoints").as_deref(), Some("25"));
    assert_eq!(spells.text(2, "name").as_deref(), Some("8888"));
    assert_eq!(spells.text(2, "prerequisites").as_deref(), Some("1"));

    let feats = res_global.two_da("feat").expect("merged feat.2da");
    let duelist_row = feats.find("label", "kjk_duelist").expect("duelist row");
    assert_eq!(duelist_row, 1);
    assert_eq!(feats.text(1, "spellid").as_deref(), Some("2"));

    // Override UTI kept Mod A's Tag + resolved FeatList ({ add = duelist(1), remove = 0 }) AND Mod B's Cost!
    let sword_bytes = res_global.read("global_sword", ResType::UTI).expect("uti");
    let sword = Gff::parse(&sword_bytes).expect("parse uti");
    assert_eq!(sword.root.bytes("Tag"), Some(b"MERGED_BLADE".as_slice()));
    assert_eq!(sword.root.uint("Cost"), Some(777));
    let feat_rows: Vec<Option<u32>> = sword
        .root
        .list("FeatList")
        .iter()
        .map(|s| s.uint("Feat"))
        .collect();
    assert_eq!(feat_rows, vec![Some(1)]);

    // Module-scoped isolation: mod_a's g_i_datapad002 got Cost=42 & kept Tag="MOD_A_DATAPAD";
    // mod_b's g_i_datapad002 got Tag="MOD_B_ONLY_TAG" & kept Cost=7!
    let mod_a_res = res_global
        .with_module(&index, "mod_a")
        .expect("mod_a")
        .with_layer(db.module_layer("mod_a").expect("mod_a rec layer"));
    let pad_a = Gff::parse(&mod_a_res.read("g_i_datapad002", ResType::UTI).unwrap()).unwrap();
    assert_eq!(pad_a.root.bytes("Tag"), Some(b"MOD_A_DATAPAD".as_slice()));
    assert_eq!(pad_a.root.uint("Cost"), Some(42));

    let mod_b_res = res_global
        .with_module(&index, "mod_b")
        .expect("mod_b")
        .with_layer(db.module_layer("mod_b").expect("mod_b rec layer"));
    let pad_b = Gff::parse(&mod_b_res.read("g_i_datapad002", ResType::UTI).unwrap()).unwrap();
    assert_eq!(pad_b.root.bytes("Tag"), Some(b"MOD_B_ONLY_TAG".as_slice()));
    assert_eq!(pad_b.root.uint("Cost"), Some(7));

    // Unresolved `{ ref_row }` fails loudly.
    let bad_patches = parse_record_toml(
        r#"
record = "k1:2da/spells/kjk_bad"
[fields]
prerequisites = { ref_row = "spells:does_not_exist" }
"#,
        "bad.rec.toml",
    )
    .unwrap();
    let err = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("bad".to_string(), bad_patches)],
    )
    .expect_err("unresolved ref_row must error");
    assert!(matches!(err, RecordError::UnresolvedRowRef { .. }));

    let _ = fs::remove_dir_all(&root);
}

#[cfg(feature = "rig")]
#[test]
fn record_db_profile_coop_parity_and_module_isolation_end_to_end() {
    use net::NetTime;
    use net::handshake::{Credentials, GameFingerprint, Refusal};
    use net::link::Config as LinkConfig;
    use net::session::{Client, ClientConfig, ClientEvent, LevelRequest, Server, ServerConfig};
    use sim::combat::Sheet;
    use sim::{Level, SimWorld, TickInput, TickRate, WorldConfig};
    use store::Store;
    use vfs::fingerprint::world_fingerprint;
    use vfs::profile::{LayerKind, Profile, ProfileLayer};

    let root = make_temp_root("rig-e2e");
    let install_dir = root.join("install");
    let store_dir = root.join("store");
    let mod_host = root.join("mods_host/m1");
    let mod_diff = root.join("mods_diff/m1");

    let _ = build_synthetic_install(&install_dir);
    let mod_toml = b"[mod]\nid = \"kjk_pack\"\nname = \"Pack\"\nversion = \"1.0.0\"\ngame = \"k1\"\nengine_api = \"0.1\"\n[capabilities]\nrecords = true\nrules = true\n";
    write_files(
        &mod_host,
        &[
            ("mod.toml", mod_toml),
            (
                "records/01.rec.toml",
                b"[[records]]\nrecord = \"k1:mod/mod_a/uti/g_i_datapad002\"\n[records.fields]\nCost = 55\n[[records]]\nrecord = \"k1:mod/mod_b/uti/g_i_datapad002\"\n[records.fields]\nCost = 88\n",
            ),
        ],
    );
    write_files(
        &mod_diff,
        &[
            ("mod.toml", mod_toml),
            (
                "records/01.rec.toml",
                b"[[records]]\nrecord = \"k1:mod/mod_a/uti/g_i_datapad002\"\n[records.fields]\nCost = 999\n",
            ),
        ],
    );

    let profile_layers = |path: PathBuf| Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: format!("p-{}", path.display()),
        game: Game::Kotor1,
        rules_override: None,
        layers: vec![
            ProfileLayer {
                name: "base".into(),
                kind: LayerKind::Install,
                path: None,
                namespace: None,
                enabled: true,
            },
            ProfileLayer {
                name: "pack".into(),
                kind: LayerKind::ModFolder,
                path: Some(path),
                namespace: None,
                enabled: true,
            },
        ],
    };

    let found = vfs::install_at(Game::Kotor1, &install_dir).expect("install");
    let discovery = vfs::Discovery {
        installs: vec![found],
        refusals: Vec::new(),
    };
    let store = Store::at(&store_dir);

    let host_loaded =
        kjk_game::profile::LoadedProfile::from_profile(profile_layers(mod_host), Some(&root))
            .expect("host loaded");
    let diff_loaded =
        kjk_game::profile::LoadedProfile::from_profile(profile_layers(mod_diff), Some(&root))
            .expect("diff loaded");

    let host_install = kjk_game::installs::open_with_profile_in_store(
        &discovery,
        Game::Kotor1,
        &host_loaded,
        None,
        &store,
    )
    .expect("host open");
    let diff_install = kjk_game::installs::open_with_profile_in_store(
        &discovery,
        Game::Kotor1,
        &diff_loaded,
        None,
        &store,
    )
    .expect("diff open");

    // Module isolation through `Install::resolver`.
    let mod_a = host_install.resolver(Some("mod_a")).expect("mod_a");
    let mod_b = host_install.resolver(Some("mod_b")).expect("mod_b");
    let pad_a = Gff::parse(&mod_a.read("g_i_datapad002", ResType::UTI).unwrap()).unwrap();
    let pad_b = Gff::parse(&mod_b.read("g_i_datapad002", ResType::UTI).unwrap()).unwrap();
    assert_eq!(pad_a.root.uint("Cost"), Some(55));
    assert_eq!(pad_b.root.uint("Cost"), Some(88));

    let fp = world_fingerprint(
        Game::Kotor1,
        &host_install.index,
        &root.join("fp.cache"),
        &mut |_, _| {},
    )
    .expect("fp");
    let host_world = host_install.world(&fp);
    let diff_world = diff_install.world(&fp);
    assert_ne!(host_world.digest, diff_world.digest);
    assert_ne!(
        host_install.fast_world_digest(),
        diff_install.fast_world_digest()
    );

    // Co-op handshake refuses mismatched RecordDB state under `PROFILE_GROUP`.
    let creds = |name: &str, world: &vfs::fingerprint::WorldData| Credentials {
        build: format!("phase1-4a-coop:rules-{:016x}", rules::EDITION),
        games: vec![GameFingerprint {
            game: Game::Kotor1.key().to_string(),
            digest: world.digest,
            groups: world.groups.clone(),
        }],
        name: name.to_string(),
        reconnect: None,
    };

    let host_peer = net::Peer::Local(0);
    let bad_peer = net::Peer::Local(1);
    let level = Level::arena();
    let cfg = WorldConfig {
        seed: 7,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 0.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };
    let mut host_sim = SimWorld::new(cfg, level.clone()).expect("arena");
    let mut server = Server::new(
        ServerConfig {
            seats: 2,
            rate: TickRate::default(),
            every: 1,
            link: LinkConfig::loopback(),
            load_wait_us: 1_000_000,
            secret: [0x44; 32],
            join_key: None,
            credentials: creds("host", &host_world),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(level.id()),
    );
    let mut now = NetTime(0);
    server.stepped_shared(
        now,
        &TickInput::default(),
        std::sync::Arc::new(host_sim.snapshot()),
    );

    let mut bad_client = Client::connect(
        creds("diff-guest", &diff_world),
        host_peer,
        21,
        now,
        ClientConfig {
            link: LinkConfig::loopback(),
            ..ClientConfig::default()
        },
    )
    .expect("connect");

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
            groups: vec![vfs::fingerprint::PROFILE_GROUP.to_string()],
        })
    );

    let _ = fs::remove_dir_all(&root);
}
