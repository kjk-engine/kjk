use std::fs;
use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::rim::write as rim_write;
use fmt_odyssey::twoda::TwoDa;
use record::{
    FieldOp, FieldValue, ModEntry, ModManifest, RecordDB, RecordError, RecordId, RecordPatch,
    SolveError, SolvedMod, parse_record_toml, scan_static_conflicts, solve_order,
    validate_patch_offline,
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
            ("dialog.tlk", &talk.write().expect("tlk")),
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
    approved_tests::init_stage_plugins();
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
    approved_tests::init_stage_plugins();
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
        &approved_tests::engine(Some(Game::Kotor1)),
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
        &approved_tests::engine(Some(Game::Kotor1)),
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
        &approved_tests::engine(Some(Game::Kotor1)),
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
        &approved_tests::engine(Some(Game::Kotor1)),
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
        &approved_tests::engine(Some(Game::Kotor1)),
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
        &approved_tests::engine(Some(Game::Kotor1)),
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
        &approved_tests::engine(Some(Game::Kotor1)),
    )
    .expect_err("wrong game");
    assert!(matches!(err_game, SolveError::WrongGame { .. }));
}

#[test]
fn record_db_merges_fields_resolves_ref_rows_and_isolates_modules() {
    approved_tests::init_stage_plugins();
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

#[test]
fn cancelled_ref_row_on_later_overwrite_clear_and_delete() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("cancel-ref-row");
    let install_dir = root.join("install");
    let index = build_synthetic_install(&install_dir);
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("base");

    // Case 1: Mod A queues `ref_row`, Mod B overwrites with scalar "5".
    // Case 2: Mod A queues `ref_row`, Mod B clears with `{ clear = true }`.
    // Case 3: Mod A queues `ref_row`, Mod B deletes the row.
    let mod_a = parse_record_toml(
        r#"
[[records]]
record = "k1:2da/feat/kjk_overwrite"
[records.fields]
spellid = { ref_row = "spells:force_power_keep" }

[[records]]
record = "k1:2da/feat/kjk_clear"
[records.fields]
spellid = { ref_row = "spells:force_power_keep" }

[[records]]
record = "k1:2da/feat/kjk_del"
[records.fields]
spellid = { ref_row = "spells:force_power_keep" }
"#,
        "mod_a.rec.toml",
    )
    .unwrap();

    let mod_b = parse_record_toml(
        r#"
[[records]]
record = "k1:2da/feat/kjk_overwrite"
[records.fields]
spellid = "5"

[[records]]
record = "k1:2da/feat/kjk_clear"
[records.fields]
spellid = { clear = true }

[[records]]
record = "k1:2da/feat/kjk_del"
deleted = true
"#,
        "mod_b.rec.toml",
    )
    .unwrap();

    let db = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("mod_a".into(), mod_a), ("mod_b".into(), mod_b)],
    )
    .expect("build");

    let res = base.with_layer(db.global_layer().expect("global layer"));
    let feats = res.two_da("feat").expect("feat.2da");
    let row_ow = feats.find("label", "kjk_overwrite").unwrap();
    let row_cl = feats.find("label", "kjk_clear").unwrap();
    assert_eq!(feats.text(row_ow, "spellid").as_deref(), Some("5"));
    assert_eq!(feats.text(row_cl, "spellid"), None);
    // Row deleted by mod_b remains completely blank (****) and was not rewritten by mod_a's ref_row.
    let del_row_idx = 3;
    assert_eq!(feats.text(del_row_idx, "label"), None);
    assert_eq!(feats.text(del_row_idx, "spellid"), None);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gff_deleted_hides_base_resource_and_can_be_revived() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("gff-tombstone");
    let install_dir = root.join("install");
    let index = build_synthetic_install(&install_dir);
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("base");

    // Profile with ONLY GFF deletions (no resource writes at all).
    let delete_only = parse_record_toml(
        r#"
[[records]]
record = "k1:override/uti/global_sword"
deleted = true

[[records]]
record = "k1:mod/mod_a/uti/g_i_datapad002"
deleted = true
"#,
        "del.rec.toml",
    )
    .unwrap();

    let db = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("mod_del".into(), delete_only.clone())],
    )
    .expect("delete-only build");
    assert!(!db.is_empty());

    let global_layer = db.global_layer().expect("global layer with hidden entry");
    let res_global = base.with_layer(global_layer);
    assert!(
        res_global.find("global_sword", ResType::UTI).is_none(),
        "deleted override GFF must hide base override/ resource"
    );

    let mod_a_layer = db
        .module_layer("mod_a")
        .expect("module layer with hidden entry");
    let res_mod_a = res_global
        .with_module(&index, "mod_a")
        .expect("mod_a")
        .with_layer(mod_a_layer);
    assert!(
        res_mod_a.find("g_i_datapad002", ResType::UTI).is_none(),
        "deleted module GFF must hide base module RIM resource"
    );

    // Later mod editing the tombstoned GFF revives it, clears hidden, and emits conflict.
    let revive = parse_record_toml(
        r#"
record = "k1:override/uti/global_sword"
[fields]
Tag = "REVIVED_SWORD"
"#,
        "revive.rec.toml",
    )
    .unwrap();
    let db_revived = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("mod_del".into(), delete_only), ("mod_rev".into(), revive)],
    )
    .expect("revive build");
    let sword_id = RecordId::parse("k1:override/uti/global_sword").unwrap();
    assert!(!db_revived.is_deleted(&sword_id));
    assert!(
        db_revived.conflicts().iter().any(|c| c.record == sword_id
            && c.previous_mod == "mod_del"
            && c.winner_mod == "mod_rev")
    );
    let res_revived = base.with_layer(db_revived.global_layer().unwrap());
    let gff = Gff::parse(&res_revived.read("global_sword", ResType::UTI).unwrap()).unwrap();
    assert_eq!(gff.root.bytes("Tag"), Some(b"REVIVED_SWORD".as_slice()));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn twoda_double_delete_and_revive_preserves_row_count_and_label() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("twoda-double-del");
    let install_dir = root.join("install");
    let index = build_synthetic_install(&install_dir);
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("base");
    let base_rows = base.two_da("spells").unwrap().cells.len();

    let del_a = parse_record_toml(
        "record = \"k1:2da/spells/force_power_base\"\ndeleted = true\n",
        "a.rec.toml",
    )
    .unwrap();
    let del_b = parse_record_toml(
        "record = \"k1:2da/spells/force_power_base\"\ndeleted = true\n",
        "b.rec.toml",
    )
    .unwrap();

    let db_del = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[
            ("mod_a".into(), del_a.clone()),
            ("mod_b".into(), del_b.clone()),
        ],
    )
    .expect("double delete");
    let spells_del = base
        .with_layer(db_del.global_layer().unwrap())
        .two_da("spells")
        .unwrap();
    assert_eq!(
        spells_del.cells.len(),
        base_rows,
        "double delete must not append a blank row"
    );
    assert_eq!(db_del.conflicts().len(), 1);

    // A third mod edits the deleted row: revives row 0 and restores its `label` cell.
    let revive_c = parse_record_toml(
        "record = \"k1:2da/spells/force_power_base\"\n[fields]\nforcepoints = \"99\"\n",
        "c.rec.toml",
    )
    .unwrap();
    let db_rev = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[
            ("mod_a".into(), del_a),
            ("mod_b".into(), del_b),
            ("mod_c".into(), revive_c),
        ],
    )
    .expect("revive");
    let spells_id = RecordId::parse("k1:2da/spells/force_power_base").unwrap();
    assert!(!db_rev.is_deleted(&spells_id));
    let spells_rev = base
        .with_layer(db_rev.global_layer().unwrap())
        .two_da("spells")
        .unwrap();
    assert_eq!(spells_rev.cells.len(), base_rows);
    assert_eq!(spells_rev.find("label", "force_power_base"), Some(0));
    assert_eq!(spells_rev.text(0, "forcepoints").as_deref(), Some("99"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn labelless_twoda_preserves_numeric_addressing_after_row_insertion() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("labelless-2da");
    let install_dir = root.join("install");
    let _ = build_synthetic_install(&install_dir);
    let portraits = make_two_da(
        &["baseresref", "sex"],
        &[
            ("0", &["po_0", "0"]),
            ("1", &["po_1", "1"]),
            ("2", &["po_2", "0"]),
            ("3", &["po_3", "1"]),
        ],
    );
    write_files(
        &install_dir,
        &[("override/portraits.2da", &portraits.write())],
    );
    let index = DirIndex::build(&install_dir).unwrap();
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).unwrap();

    // Mod A inserts a new named row `kjk_new`; Mod B then addresses numeric row `3`
    // AND references `portraits:kjk_new` via `ref_row`.
    let mod_a = parse_record_toml(
        r#"
record = "k1:2da/portraits/kjk_new"
[fields]
baseresref = "po_kjk"
sex = "0"
"#,
        "a.rec.toml",
    )
    .unwrap();
    let mod_b = parse_record_toml(
        r#"
[[records]]
record = "k1:2da/portraits/3"
[records.fields]
baseresref = "po_edited_3"

[[records]]
record = "k1:2da/feat/kjk_portrait_feat"
[records.fields]
name = { ref_row = "portraits:kjk_new" }
"#,
        "b.rec.toml",
    )
    .unwrap();

    let db = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("mod_a".into(), mod_a), ("mod_b".into(), mod_b)],
    )
    .expect("build labelless");
    let res = base.with_layer(db.global_layer().unwrap());
    let merged = res.two_da("portraits").unwrap();
    assert!(
        merged.column("label").is_none(),
        "must never synthesize a `label` column on a native label-less table"
    );
    assert_eq!(merged.cells.len(), 5);
    assert_eq!(merged.text(3, "baseresref").as_deref(), Some("po_edited_3"));
    assert_eq!(merged.text(4, "baseresref").as_deref(), Some("po_kjk"));
    let feats = res.two_da("feat").unwrap();
    let f_row = feats.find("label", "kjk_portrait_feat").unwrap();
    assert_eq!(feats.text(f_row, "name").as_deref(), Some("4"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gff_field_label_validation_and_offline_patch_checks() {
    approved_tests::init_stage_plugins();
    // >16-byte top-level, nested, list-entry, empty-segment, and non-ASCII GFF labels fail parse.
    for bad in [
        "record = \"k1:override/uti/x\"\n[fields]\nThisLabelIsTooLong = 1\n",
        "record = \"k1:override/uti/x\"\n[fields]\n\"Struct.ThisLabelIsTooLong\" = 1\n",
        "record = \"k1:override/uti/x\"\n[fields]\n\"Struct..Leaf\" = 1\n",
        "record = \"k1:override/uti/x\"\n[fields]\nFeatList = { add = [{ ThisLabelIsTooLong = 1 }] }\n",
        "record = \"k1:override/uti/x\"\n[fields]\n\"Bad\u{00e9}\" = 1\n",
    ] {
        assert!(
            parse_record_toml(bad, "bad.rec.toml").is_err(),
            "expected parse error for:\n{bad}"
        );
    }

    // `__struct_id` inside nested/list struct is allowed.
    let valid_struct_id = parse_record_toml(
        "record = \"k1:override/uti/x\"\n[fields]\nFeatList = { add = [{ __struct_id = 3, Feat = 1 }] }\n",
        "ok.rec.toml",
    )
    .expect("__struct_id allowed");
    validate_patch_offline(&valid_struct_id[0]).expect("offline validation ok");

    // 2DA column names > 16 bytes (e.g. `prerequisitefeat1`) remain valid.
    let valid_twoda = parse_record_toml(
        "record = \"k1:2da/feat/x\"\n[fields]\nprerequisitefeat1 = \"5\"\n",
        "ok2da.rec.toml",
    )
    .expect("long 2da column allowed");
    validate_patch_offline(&valid_twoda[0]).expect("2da offline validation ok");

    // `validate_patch_offline` catches 2DA ListMut and manual >16-byte GFF labels.
    let bad_twoda_list = parse_record_toml(
        "record = \"k1:2da/feat/x\"\n[fields]\nspellid = { add = [{ a = 1 }] }\n",
        "bad2da.rec.toml",
    )
    .unwrap();
    assert!(validate_patch_offline(&bad_twoda_list[0]).is_err());

    let manual_bad_gff = RecordPatch {
        record: RecordId::parse("k1:override/uti/global_sword").unwrap(),
        deleted: false,
        fields: [(
            "SeventeenBytesLng".to_string(),
            FieldOp::Set(FieldValue::Int(1)),
        )]
        .into_iter()
        .collect(),
        source_file: "manual.rec.toml".to_string(),
        lines: std::collections::BTreeMap::new(),
    };
    assert!(validate_patch_offline(&manual_bad_gff).is_err());

    let root = make_temp_root("gff-label-db");
    let install_dir = root.join("install");
    let index = build_synthetic_install(&install_dir);
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).unwrap();
    let err = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("bad".into(), vec![manual_bad_gff])],
    )
    .expect_err("RecordDB must also reject >16-byte GFF labels");
    assert!(matches!(err, RecordError::InvalidPatch { .. }));
    let _ = fs::remove_dir_all(&root);
}

/// The work for one record does not grow with the number of the other records.
/// Each field used to look at the fields of every record, and a mod with
/// 40,000 records took 43 seconds. Now it takes less than 2 seconds.
#[test]
fn many_records_merge_in_a_short_time() {
    let root = make_temp_root("many-records");
    let index = build_synthetic_install(&root.join("install"));
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("base");
    let records: String = (0..40_000)
        .map(|at| {
            format!(
                "[[records]]\nrecord = \"k1:override/uti/it_{at:06}\"\n[records.fields]\nBaseItem = 10\nCost = {at}\n"
            )
        })
        .collect();
    let patches = parse_record_toml(&records, "many.rec.toml").expect("the records");
    let begun = std::time::Instant::now();
    let db = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("ours".into(), patches)],
    )
    .expect("merges the records");
    let took = begun.elapsed();
    assert!(took.as_secs() < 20, "{took:?}");
    assert!(db.conflicts().is_empty());
    let last = RecordId::parse("k1:override/uti/it_039999").expect("an id");
    let origin = db
        .provenance(&last, "cost")
        .expect("where the field is from");
    assert_eq!(origin.mod_id, "ours");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn conflict_detection_delete_edit_nested_paths_and_clean_list_add() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("conflicts");
    let install_dir = root.join("install");
    let index = build_synthetic_install(&install_dir);
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).unwrap();

    // 1. Two mods both `add`-ing to FeatList = 0 conflicts and both entries preserved.
    let add_a = parse_record_toml(
        "record = \"k1:override/uti/global_sword\"\n[fields]\nFeatList = { add = [{ Feat = 10 }] }\n",
        "a.rec.toml",
    )
    .unwrap();
    let add_b = parse_record_toml(
        "record = \"k1:override/uti/global_sword\"\n[fields]\nFeatList = { add = [{ Feat = 20 }] }\n",
        "b.rec.toml",
    )
    .unwrap();
    let db_clean = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("mod_a".into(), add_a), ("mod_b".into(), add_b)],
    )
    .expect("clean list add merge");
    assert!(
        db_clean.conflicts().is_empty(),
        "expected 0 conflicts for disjoint list adds, got {:?}",
        db_clean.conflicts()
    );
    let sword = Gff::parse(
        &base
            .with_layer(db_clean.global_layer().unwrap())
            .read("global_sword", ResType::UTI)
            .unwrap(),
    )
    .unwrap();
    let feats: Vec<Option<u32>> = sword
        .root
        .list("FeatList")
        .iter()
        .map(|s| s.uint("Feat"))
        .collect();
    assert_eq!(feats, vec![Some(0), Some(10), Some(20)]);

    // 2. Non-empty `remove` in ListMut STILL emits a conflict.
    let rem_a = parse_record_toml(
        "record = \"k1:override/uti/global_sword\"\n[fields]\nFeatList = { add = [{ Feat = 10 }] }\n",
        "a.rec.toml",
    )
    .unwrap();
    let rem_b = parse_record_toml(
        "record = \"k1:override/uti/global_sword\"\n[fields]\nFeatList = { add = [{ Feat = 20 }], remove = [{ Feat = 0 }] }\n",
        "b.rec.toml",
    )
    .unwrap();
    let db_rem = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("mod_a".into(), rem_a), ("mod_b".into(), rem_b)],
    )
    .unwrap();
    assert_eq!(db_rem.conflicts().len(), 1);

    // 3. Edit vs delete emits conflict; nested `a.b` vs `a` (both orders) emits conflict.
    let edit_then_del = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[
            (
                "mod_a".into(),
                parse_record_toml(
                    "record = \"k1:override/uti/global_sword\"\n[fields]\nTag = \"A\"\n",
                    "a.rec.toml",
                )
                .unwrap(),
            ),
            (
                "mod_b".into(),
                parse_record_toml(
                    "record = \"k1:override/uti/global_sword\"\ndeleted = true\n",
                    "b.rec.toml",
                )
                .unwrap(),
            ),
        ],
    )
    .unwrap();
    assert_eq!(edit_then_del.conflicts().len(), 1);
    assert_eq!(edit_then_del.conflicts()[0].previous_mod, "mod_a");
    assert_eq!(edit_then_del.conflicts()[0].winner_mod, "mod_b");

    let nested_overlap_1 = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[
            (
                "mod_a".into(),
                parse_record_toml(
                    "record = \"k1:override/uti/global_sword\"\n[fields]\n\"Sub.Leaf\" = 1\n",
                    "a.rec.toml",
                )
                .unwrap(),
            ),
            (
                "mod_b".into(),
                parse_record_toml(
                    "record = \"k1:override/uti/global_sword\"\n[fields]\nSub = { Leaf = 2 }\n",
                    "b.rec.toml",
                )
                .unwrap(),
            ),
        ],
    )
    .unwrap();
    assert_eq!(nested_overlap_1.conflicts().len(), 1);

    let nested_overlap_2 = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[
            (
                "mod_a".into(),
                parse_record_toml(
                    "record = \"k1:override/uti/global_sword\"\n[fields]\nSub = { Leaf = 2 }\n",
                    "a.rec.toml",
                )
                .unwrap(),
            ),
            (
                "mod_b".into(),
                parse_record_toml(
                    "record = \"k1:override/uti/global_sword\"\n[fields]\n\"Sub.Leaf\" = 1\n",
                    "b.rec.toml",
                )
                .unwrap(),
            ),
        ],
    )
    .unwrap();
    assert_eq!(nested_overlap_2.conflicts().len(), 1);

    // 4. `scan_static_conflicts` parity check on disk.
    let mod_x = root.join("mods/x");
    let mod_y = root.join("mods/y");
    let m_x = ModManifest::from_toml(
        "[mod]\nid = \"x\"\nname = \"X\"\nversion = \"1.0\"\ngame = \"k1\"\nengine_api = \"0.1\"\n",
    )
    .unwrap();
    let m_y = ModManifest::from_toml(
        "[mod]\nid = \"y\"\nname = \"Y\"\nversion = \"1.0\"\ngame = \"k1\"\nengine_api = \"0.1\"\n",
    )
    .unwrap();
    write_files(
        &mod_x,
        &[(
            "records/01.rec.toml",
            b"[[records]]\nrecord = \"k1:override/uti/global_sword\"\n[records.fields]\nFeatList = { add = [{ Feat = 1 }] }\n\"Sub.Leaf\" = 1\n",
        )],
    );
    write_files(
        &mod_y,
        &[(
            "records/01.rec.toml",
            b"[[records]]\nrecord = \"k1:override/uti/global_sword\"\n[records.fields]\nFeatList = { add = [{ Feat = 2 }] }\nSub = { Leaf = 2 }\n",
        )],
    );
    let (files, patches, static_conflicts) = scan_static_conflicts(
        Game::Kotor1,
        &[
            SolvedMod {
                manifest: m_x,
                root: mod_x,
                profile_index: Some(0),
            },
            SolvedMod {
                manifest: m_y,
                root: mod_y,
                profile_index: Some(1),
            },
        ],
    )
    .expect("scan static conflicts");
    assert_eq!(files, 2);
    assert_eq!(patches, 2);
    assert_eq!(static_conflicts.len(), 1);
    assert_eq!(static_conflicts[0].previous_mod, "x");
    assert_eq!(static_conflicts[0].winner_mod, "y");

    let _ = fs::remove_dir_all(&root);
}

/// One record can set a whole field and a part of it. The game applies the
/// whole field first, whatever the capitals of the names are, so the part
/// always counts.
#[test]
fn a_whole_field_applies_before_its_parts() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("whole-first");
    let index = build_synthetic_install(&root.join("install"));
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).unwrap();
    for fields in [
        "sub = { Leaf = 1, Other = 2, __struct_id = 7 }\n\"Sub.Leaf\" = 3",
        "Sub = { Leaf = 1, Other = 2 }\n\"sub.leaf\" = 3\n\"sub.__struct_id\" = 7",
    ] {
        let text = format!("record = \"k1:override/uti/global_sword\"\n[fields]\n{fields}\n");
        let patches = parse_record_toml(&text, "a.rec.toml").unwrap();
        let mods = [("mod_a".to_string(), patches)];
        let db = RecordDB::build_from_patches(Game::Kotor1, &index, &base, &[], &mods).unwrap();
        assert!(db.conflicts().is_empty(), "{:?}", db.conflicts());
        let layer = db.global_layer().unwrap();
        let bytes = base.with_layer(layer).read("global_sword", ResType::UTI);
        let sword = Gff::parse(&bytes.unwrap()).unwrap();
        let sub = (sword.root.fields.iter())
            .find(|field| field.label.eq_ignore_ascii_case(b"sub"))
            .expect("the field");
        let GffValue::Struct(sub) = &sub.value else {
            panic!("{sub:?}");
        };
        assert_eq!(
            (
                sub.id,
                sub.uint("Leaf"),
                sub.uint("Other"),
                sub.fields.len()
            ),
            (7, Some(3), Some(2), 2),
            "{fields}"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn override_gff_refuses_module_only_and_module_gff_propagates_typo_error() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("module-only-err");
    let install_dir = root.join("install");
    let index = build_synthetic_install(&install_dir);
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).unwrap();

    // `g_i_datapad002` only exists in `mod_a.rim` and `mod_b.rim`, NOT in base/override.
    let bad_ov = parse_record_toml(
        "record = \"k1:override/uti/g_i_datapad002\"\n[fields]\nCost = 99\n",
        "bad_ov.rec.toml",
    )
    .unwrap();
    let err_ov =
        RecordDB::build_from_patches(Game::Kotor1, &index, &base, &[], &[("m".into(), bad_ov)])
            .expect_err("override GFF must refuse module-only template");
    match err_ov {
        RecordError::InvalidPatch { detail, .. } => {
            assert!(detail.contains("mod_a"), "detail: {detail}");
            assert!(detail.contains("k1:mod/mod_a/uti/g_i_datapad002"));
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // Typo in module name must return InvalidPatch instead of creating an empty GFF.
    let bad_mod = parse_record_toml(
        "record = \"k1:mod/mod_typo/uti/g_i_datapad002\"\n[fields]\nCost = 99\n",
        "bad_mod.rec.toml",
    )
    .unwrap();
    let err_mod =
        RecordDB::build_from_patches(Game::Kotor1, &index, &base, &[], &[("m".into(), bad_mod)])
            .expect_err("module GFF typo must error");
    assert!(matches!(err_mod, RecordError::InvalidPatch { .. }));

    let _ = fs::remove_dir_all(&root);
}

#[cfg(feature = "rig")]
#[test]
fn loaded_profile_preserves_plain_folder_rules_precedence() {
    approved_tests::init_stage_plugins();
    use vfs::profile::{LayerKind, Profile, ProfileLayer};

    let root = make_temp_root("profile-rules-order");
    let mod_with_manifest = root.join("mods/manifest_mod");
    let plain_after = root.join("mods/plain_after");

    write_files(
        &mod_with_manifest,
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"m_one\"\nname = \"M1\"\nversion = \"1.0\"\ngame = \"k1\"\nengine_api = \"0.1\"\n[capabilities]\nrules = true\n",
            ),
            ("rules/01.toml", b"[combat.damage]\npace = 10\n"),
        ],
    );
    write_files(
        &plain_after,
        &[("rules/01.toml", b"[combat.damage]\npace = 15\n")],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "rules-order".into(),
        game: Game::Kotor1,
        rules_override: None,
        layers: vec![
            ProfileLayer {
                name: "base".into(),
                kind: LayerKind::Install,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "manifest_mod".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/manifest_mod")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "plain_after".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/plain_after")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };

    let loaded =
        kjk_game::profile::LoadedProfile::from_profile(profile, Some(&root)).expect("load profile");
    assert_eq!(loaded.solved_mods.len(), 1);
    assert_eq!(
        loaded.rules.combat.damage.pace, 15,
        "plain ModFolder placed after manifest mod in profile must win in rules/*.toml"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn solver_distinguishes_hard_after_from_cycle_safe_optional_after_and_inline_tables() {
    approved_tests::init_stage_plugins();
    // Inline tables in mod.toml must parse cleanly (top-level before `[mod]`).
    let inline = ModManifest::from_toml(
        r#"
requires = { mods = ["base_a"] }
order = { after = ["base_a"], optional_after = ["opt_b"] }
capabilities = { rules = true, records = true }

[mod]
id = "inline_mod"
name = "Inline"
version = "0.1.0"
game = "k1"
engine_api = "0.1"
"#,
    )
    .expect("inline tables in mod.toml");
    assert_eq!(inline.requires_mods, vec!["base_a"]);
    assert_eq!(inline.after, vec!["base_a"]);
    assert_eq!(inline.optional_after, vec!["opt_b"]);
    assert!(inline.capabilities.rules && inline.capabilities.records);

    let manifest = |id: &str, top_extra: &str| {
        ModManifest::from_toml(&format!(
            "{top_extra}\n[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ngame = \"k1\"\nengine_api = \"0.1\"\n"
        ))
        .unwrap()
    };

    // Hard `order.after` requires target to be active.
    let err_missing_after = solve_order(
        &[ModEntry {
            manifest: manifest("a", "order = { after = [\"missing\"] }"),
            root: PathBuf::from("a"),
            profile_index: Some(0),
        }],
        Some(Game::Kotor1),
        &approved_tests::engine(Some(Game::Kotor1)),
    )
    .expect_err("missing hard `after` must fail");
    assert!(matches!(
        err_missing_after,
        SolveError::MissingDependency { .. }
    ));

    // Soft `optional_after` ignores missing target AND skips cyclic edges against hard `after`.
    let order = solve_order(
        &[
            ModEntry {
                manifest: manifest("a", "order = { after = [\"b\"] }"),
                root: PathBuf::from("a"),
                profile_index: Some(0),
            },
            ModEntry {
                manifest: manifest("b", "order = { optional_after = [\"a\", \"missing\"] }"),
                root: PathBuf::from("b"),
                profile_index: Some(1),
            },
        ],
        Some(Game::Kotor1),
        &approved_tests::engine(Some(Game::Kotor1)),
    )
    .expect("optional_after cycle against hard edge must be skipped cleanly");
    assert_eq!(order.mods[0].manifest.id, "b");
    assert_eq!(order.mods[1].manifest.id, "a");

    // Mutual `optional_after` resolves deterministically without Cycle error.
    let mutual = solve_order(
        &[
            ModEntry {
                manifest: manifest("m1", "order = { optional_after = [\"m2\"] }"),
                root: PathBuf::from("m1"),
                profile_index: Some(0),
            },
            ModEntry {
                manifest: manifest("m2", "order = { optional_after = [\"m1\"] }"),
                root: PathBuf::from("m2"),
                profile_index: Some(1),
            },
        ],
        Some(Game::Kotor1),
        &approved_tests::engine(Some(Game::Kotor1)),
    )
    .expect("mutual optional_after must not fail");
    assert_eq!(mutual.mods.len(), 2);
}

#[test]
fn float_list_removal_locstring_extra_keys_and_symlink_loop_guard() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("float-loc-sym");
    let install_dir = root.join("install");
    let _ = build_synthetic_install(&install_dir);

    let float_uti = Gff {
        file_type: *b"UTI ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"FloatList".to_vec(),
                    value: GffValue::List(vec![
                        GffStruct {
                            id: 0,
                            fields: vec![GffField {
                                label: b"Val".to_vec(),
                                value: GffValue::Float(1.5f32.to_bits()),
                            }],
                        },
                        GffStruct {
                            id: 0,
                            fields: vec![GffField {
                                label: b"Val".to_vec(),
                                value: GffValue::Double(2.5f64.to_bits()),
                            }],
                        },
                        GffStruct {
                            id: 0,
                            fields: vec![GffField {
                                label: b"Val".to_vec(),
                                value: GffValue::Float(3.5f32.to_bits()),
                            }],
                        },
                    ]),
                },
                GffField {
                    label: b"LocalizedName".to_vec(),
                    value: GffValue::LocString(LocString {
                        strref: u32::MAX,
                        strings: vec![(0, b"Base".to_vec())],
                    }),
                },
            ],
        },
    };
    write_files(
        &install_dir,
        &[("override/float_item.uti", &float_uti.write())],
    );
    let index = DirIndex::build(&install_dir).unwrap();
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).unwrap();

    let patch = parse_record_toml(
        r#"
record = "k1:override/uti/float_item"
[fields]
FloatList = { remove = [{ Val = 1.5 }, { Val = 2.5 }] }
"#,
        "f.rec.toml",
    )
    .unwrap();
    let db = RecordDB::build_from_patches(Game::Kotor1, &index, &base, &[], &[("m".into(), patch)])
        .expect("float removal");
    let res = base.with_layer(db.global_layer().unwrap());
    let parsed = Gff::parse(&res.read("float_item", ResType::UTI).unwrap()).unwrap();
    let remaining = parsed.root.list("FloatList");
    assert_eq!(remaining.len(), 1);
    assert_eq!(
        remaining[0].fields[0].value,
        GffValue::Float(3.5f32.to_bits())
    );

    // Extra keys alongside `text` or `strref` on an existing LocString field must error, not drop keys.
    let bad_loc = parse_record_toml(
        r#"
record = "k1:override/uti/float_item"
[fields]
LocalizedName = { text = "Hi", extra = 1 }
"#,
        "badloc.rec.toml",
    )
    .unwrap();
    let err =
        RecordDB::build_from_patches(Game::Kotor1, &index, &base, &[], &[("m".into(), bad_loc)])
            .expect_err("extra key in LocString table must error");
    assert!(matches!(err, RecordError::InvalidPatch { .. }));

    // Extra keys on a NEW field treat `{ text = "Hi", extra = 1 }` as a GffStruct (not LocString).
    let struct_patch = parse_record_toml(
        r#"
record = "k1:override/uti/float_item"
[fields]
CustomBox = { text = "Hi", extra = 1 }
"#,
        "struct.rec.toml",
    )
    .unwrap();
    let db_struct = RecordDB::build_from_patches(
        Game::Kotor1,
        &index,
        &base,
        &[],
        &[("m".into(), struct_patch)],
    )
    .expect("new struct with text+extra");
    let parsed_struct = Gff::parse(
        &base
            .with_layer(db_struct.global_layer().unwrap())
            .read("float_item", ResType::UTI)
            .unwrap(),
    )
    .unwrap();
    let custom_field = parsed_struct
        .root
        .fields
        .iter()
        .find(|f| f.label == b"CustomBox")
        .expect("CustomBox");
    assert!(matches!(custom_field.value, GffValue::Struct(_)));

    // Symlink loop inside records/ terminates cleanly without stack overflow.
    #[cfg(unix)]
    {
        let rec_dir = root.join("sym_mod/records");
        write_files(
            &rec_dir,
            &[(
                "01.rec.toml",
                b"record = \"k1:2da/spells/x\"\ndeleted = true\n",
            )],
        );
        std::os::unix::fs::symlink(&rec_dir, rec_dir.join("loop")).expect("symlink");
        let files = record::collect_rec_files(&rec_dir, &rec_dir).expect("symlink loop guarded");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "01.rec.toml");
    }

    let _ = fs::remove_dir_all(&root);
}

#[cfg(feature = "rig")]
#[test]
fn record_db_profile_coop_parity_and_module_isolation_end_to_end() {
    approved_tests::init_stage_plugins();
    use net::NetTime;
    use net::handshake::{Credentials, GameFingerprint, Refusal};
    use net::link::Config as LinkConfig;
    use net::session::{Client, ClientConfig, ClientEvent, LevelRequest, Server, ServerConfig};
    use sim::combat::Sheet;
    use sim::{SimWorld, TickInput, TickRate, WorldConfig};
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
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "pack".into(),
                kind: LayerKind::ModFolder,
                path: Some(path),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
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
    };

    let host_peer = net::Peer::Local(0);
    let bad_peer = net::Peer::Local(1);
    let level = approved_tests::arena();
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
