use std::fs;
use std::path::PathBuf;

use fmt_odyssey::ResType;
use fmt_odyssey::twoda::TwoDa;
use patcher::parity::compare_payload;
use record::{ModEntry, ModManifest, parse_record_toml, solve_order};
use rules::RuleBook;
use vfs::Game;

#[cfg(feature = "rig")]
fn make_temp_root(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("kjk-phase1-sdk-cli-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[cfg(feature = "rig")]
fn write_files(root: &std::path::Path, files: &[(&str, &[u8])]) {
    for (rel, bytes) in files {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        fs::write(p, bytes).expect("write");
    }
}

#[test]
fn sdk_docs_and_skill_exist_with_tier1_contracts() {
    approved_tests::init_stage_plugins();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();

    let readme = fs::read_to_string(repo.join("docs/modding-sdk/README.md")).expect("sdk README");
    let spec = fs::read_to_string(repo.join("docs/modding-sdk/tier1-spec.md")).expect("tier1-spec");
    let skill =
        fs::read_to_string(repo.join("skills/kjk-mod-tier1/SKILL.md")).expect("skill SKILL.md");
    assert!(
        !repo.join("skills/kjk-mod-tier1.md").exists(),
        "legacy top-level skill file must be removed"
    );

    assert!(readme.contains("engine_api = \"0.1\""));
    assert!(readme.contains("--only-source"));
    assert!(readme.contains("rules-only"));
    assert!(spec.contains("ref_row"));
    assert!(spec.contains("[records.fields]"));
    assert!(spec.contains("kjk mod check"));
    assert!(spec.contains("--only-source"));
    assert!(spec.contains("vpatch-v2"));
    assert!(spec.contains("[capabilities]"));
    assert!(spec.contains("informational metadata"));
    assert!(spec.contains("optional_after"));
    assert!(spec.contains("top-level"));
    assert!(skill.contains("kjk mod new"));
    assert!(skill.contains("kjk mod legacy-parity"));
    assert!(skill.contains("--only-source"));

    for doc in [&readme, &spec] {
        for forbidden in [
            "RuleBook",
            "RecordDB",
            "ConflictDiagnostic",
            "WorldData",
            "patcher::parity",
            "Kahn",
            "handshake_edition",
            "TslPatch",
        ] {
            assert!(
                !doc.contains(forbidden),
                "modder docs must not leak internal Rust symbol `{forbidden}`"
            );
        }
    }
}

#[test]
fn tier1_templates_and_parity_contracts_validate() {
    approved_tests::init_stage_plugins();
    let rules_mod = ModManifest::from_toml(
        include_str!("../../../kjk/templates/mod/tier1-rules/mod.toml")
            .replace("{{ID}}", "sample.rules")
            .replace("{{NAME}}", "Sample Rules")
            .replace("{{GAME}}", "k1")
            .as_str(),
    )
    .expect("tier1-rules manifest");
    let recs_mod = ModManifest::from_toml(
        &include_str!("../../../kjk/templates/mod/tier1-records/mod.toml")
            .replace("{{ID}}", "sample.records")
            .replace("{{NAME}}", "Sample Records")
            .replace("{{GAME}}", "tsl"),
    )
    .expect("tier1-records manifest");
    assert_eq!(rules_mod.engine_api, "0.1");
    assert_eq!(recs_mod.game, Game::Kotor2);

    let mut book = RuleBook::defaults();
    let changed = book
        .apply_toml(include_str!(
            "../../../kjk/templates/mod/tier1-rules/rules/balance.toml"
        ))
        .expect("tier1-rules rules must apply cleanly");
    assert!(changed >= 2);

    let rec_src = include_str!("../../../kjk/templates/mod/tier1-records/records/spells.rec.toml")
        .replace("{{GAME}}", "tsl");
    let patches = parse_record_toml(&rec_src, "spells.rec.toml").expect("template record patch");
    assert_eq!(patches.len(), 2);

    let solved = solve_order(
        &[ModEntry {
            manifest: recs_mod,
            root: PathBuf::from("records"),
            profile_index: Some(0),
        }],
        Some(Game::Kotor2),
        &approved_tests::engine(Some(Game::Kotor2)),
    )
    .expect("solve single");
    assert_eq!(solved.mods.len(), 1);

    let tda = TwoDa {
        columns: vec![b"label".to_vec(), b"cost".to_vec()],
        row_labels: vec![b"0".to_vec()],
        cells: vec![vec![b"ITEM_A".to_vec(), b"10".to_vec()]],
        column_separator: b'\t',
        row_separator: b'\t',
    };
    assert_eq!(
        compare_payload(Some(ResType::TWO_DA), &tda.write(), &tda.write()),
        None
    );
}

#[cfg(feature = "rig")]
#[test]
fn cli_mod_new_check_and_legacy_parity_smoke() {
    approved_tests::init_stage_plugins();
    use std::process::ExitCode;

    use kjk::cli_mod::{
        ModCommand, ModTemplate, OutputFormat, exec_check, exec_legacy_parity, exec_new,
        parse_mod_args,
    };

    // Finding 13 & 9: CLI flag aliases (`--json`, `--only-source`) parse and conflict cleanly.
    match parse_mod_args(&["mod", "check", "./m", "--json", "--strict"]).expect("check --json") {
        ModCommand::Check {
            json,
            format,
            strict,
            ..
        } => {
            assert!(json);
            assert_eq!(format, OutputFormat::Text);
            assert!(strict);
        }
        _ => panic!("expected Check"),
    }
    match parse_mod_args(&[
        "mod",
        "legacy-parity",
        "./src",
        "--against",
        "./ref",
        "--only-source",
        "--json",
    ])
    .expect("legacy-parity --only-source --json")
    {
        ModCommand::LegacyParity {
            only_source,
            json,
            format,
            ..
        } => {
            assert!(only_source);
            assert!(json);
            assert_eq!(format, OutputFormat::Text);
        }
        _ => panic!("expected LegacyParity"),
    }
    assert!(
        parse_mod_args(&["mod", "check", "./m", "--json", "--format", "text"]).is_err(),
        "--json must conflict with explicit --format"
    );

    let root = make_temp_root("rig");
    let mods_dir = root.join("mods");

    for (dir_name, template, game) in [
        ("m_rules", ModTemplate::Tier1Rules, "k1"),
        ("m_records", ModTemplate::Tier1Records, "k1"),
        ("m_hybrid", ModTemplate::Tier1Hybrid, "tsl"),
    ] {
        let mod_dir = mods_dir.join(dir_name);
        let (code, msg) = exec_new(&mod_dir, template, game, None, Some("Test Mod"));
        assert_eq!(code, ExitCode::SUCCESS, "new {dir_name}: {msg}");

        let (check_code, json_out) = exec_check(&mod_dir, OutputFormat::Json, true);
        assert_eq!(
            check_code,
            ExitCode::SUCCESS,
            "check {dir_name}: {json_out}"
        );
        let parsed: serde_json::Value = serde_json::from_str(&json_out).expect("json");
        assert_eq!(parsed["status"], "ok");
        assert_eq!(parsed["engine_api"], "0.1");
    }

    // Non-empty directory refuses `kjk mod new` with exit 2.
    let (dup_code, _) = exec_new(
        &mods_dir.join("m_rules"),
        ModTemplate::Tier1Rules,
        "k1",
        None,
        None,
    );
    assert_eq!(dup_code, ExitCode::from(2));

    // Profile combining rules + records validates cleanly.
    let prof_ok = root.join("ok_profile.toml");
    fs::write(
        &prof_ok,
        r#"
schema_version = 1
name = "sdk-ok"
game = "k1"

[[layers]]
name = "base"
kind = "install"
enabled = true

[[layers]]
name = "rules-mod"
kind = "mod_folder"
path = "mods/m_rules"
enabled = true

[[layers]]
name = "rec-mod"
kind = "mod_folder"
path = "mods/m_records"
enabled = true
"#,
    )
    .unwrap();
    let (prof_code, prof_json) = exec_check(&prof_ok, OutputFormat::Json, true);
    assert_eq!(prof_code, ExitCode::SUCCESS, "profile check: {prof_json}");
    let prof_val: serde_json::Value = serde_json::from_str(&prof_json).unwrap();
    assert_eq!(prof_val["status"], "ok");
    assert_eq!(prof_val["kind"], "profile");
    assert_eq!(prof_val["conflicts"].as_array().unwrap().len(), 0);

    // Negative cases return exit 2.
    let bad_api_dir = mods_dir.join("bad_api");
    write_files(
        &bad_api_dir,
        &[(
            "mod.toml",
            b"[mod]\nid = \"bad_api\"\nname = \"Bad\"\nversion = \"1\"\ngame = \"k1\"\nengine_api = \"9.9\"\n",
        )],
    );
    let (bad_code, bad_json) = exec_check(&bad_api_dir, OutputFormat::Json, false);
    assert_eq!(bad_code, ExitCode::from(2));
    assert!(bad_json.contains("9.9"));

    // Conflict + `--strict` profile returns exit 2.
    let c1 = mods_dir.join("c1");
    let c2 = mods_dir.join("c2");
    write_files(
        &c1,
        &[
            ("mod.toml", b"[mod]\nid = \"c1\"\nname = \"C1\"\nversion = \"1\"\ngame = \"k1\"\nengine_api = \"0.1\"\n"),
            ("records/x.rec.toml", b"record = \"k1:2da/spells/shared_spell\"\n[fields]\nforcepoints = \"10\"\n"),
        ],
    );
    write_files(
        &c2,
        &[
            ("mod.toml", b"[mod]\nid = \"c2\"\nname = \"C2\"\nversion = \"1\"\ngame = \"k1\"\nengine_api = \"0.1\"\n"),
            ("records/y.rec.toml", b"record = \"k1:2da/spells/shared_spell\"\n[fields]\nforcepoints = \"20\"\n"),
        ],
    );
    let prof_conflict = root.join("conflict_profile.toml");
    fs::write(
        &prof_conflict,
        r#"
schema_version = 1
name = "sdk-conflict"
game = "k1"

[[layers]]
name = "c1"
kind = "mod_folder"
path = "mods/c1"
enabled = true

[[layers]]
name = "c2"
kind = "mod_folder"
path = "mods/c2"
enabled = true
"#,
    )
    .unwrap();
    let (non_strict_code, non_strict_json) = exec_check(&prof_conflict, OutputFormat::Json, false);
    assert_eq!(non_strict_code, ExitCode::SUCCESS);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&non_strict_json).unwrap()["conflicts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (strict_code, _) = exec_check(&prof_conflict, OutputFormat::Json, true);
    assert_eq!(strict_code, ExitCode::from(2));

    // Legacy parity: matching 2DAs return exit 0; modified cell returns exit 2.
    let src_dir = root.join("parity_src");
    let ref_dir = root.join("parity_ref");
    let tda_a = TwoDa {
        columns: vec![b"label".to_vec(), b"val".to_vec()],
        row_labels: vec![b"0".to_vec()],
        cells: vec![vec![b"ROW0".to_vec(), b"1".to_vec()]],
        column_separator: b'\t',
        row_separator: b'\t',
    };
    let tda_b = TwoDa {
        cells: vec![vec![b"ROW0".to_vec(), b"99".to_vec()]],
        ..tda_a.clone()
    };
    write_files(&src_dir, &[("override/test.2da", &tda_a.write())]);
    write_files(
        &ref_dir,
        &[
            ("override/test.2da", &tda_a.write()),
            ("override/vanilla_untouched.2da", &tda_a.write()),
        ],
    );
    // Full-tree mode reports untouched file in `against` as missing in `source`.
    let (par_full_diff, par_full_json) =
        exec_legacy_parity(&src_dir, &ref_dir, false, OutputFormat::Json);
    assert_eq!(
        par_full_diff,
        ExitCode::from(2),
        "full parity with extra file: {par_full_json}"
    );
    assert!(par_full_json.contains("vanilla_untouched.2da: missing in source"));

    // `--only-source` ignores extra untouched files in `against`.
    let (par_ok, par_ok_json) = exec_legacy_parity(&src_dir, &ref_dir, true, OutputFormat::Json);
    assert_eq!(
        par_ok,
        ExitCode::SUCCESS,
        "only-source parity ok: {par_ok_json}"
    );

    write_files(&ref_dir, &[("override/test.2da", &tda_b.write())]);
    let (par_bad, par_bad_json) = exec_legacy_parity(&src_dir, &ref_dir, true, OutputFormat::Json);
    assert_eq!(
        par_bad,
        ExitCode::from(2),
        "parity mismatch: {par_bad_json}"
    );

    // Finding 1: TOML-escape `--name` with quotes and backslashes, round-tripping through `exec_check`.
    let special_dir = mods_dir.join("special_name");
    let special_name = r#"Revan "Reborn" \ 2"#;
    let (sp_new_code, sp_new_msg) = exec_new(
        &special_dir,
        ModTemplate::Tier1Rules,
        "k1",
        Some("revan.reborn"),
        Some(special_name),
    );
    assert_eq!(
        sp_new_code,
        ExitCode::SUCCESS,
        "special name new: {sp_new_msg}"
    );
    let (sp_chk_code, sp_chk_json) = exec_check(&special_dir, OutputFormat::Json, true);
    assert_eq!(
        sp_chk_code,
        ExitCode::SUCCESS,
        "special name check: {sp_chk_json}"
    );
    let sp_val: serde_json::Value = serde_json::from_str(&sp_chk_json).unwrap();
    assert_eq!(sp_val["name"], special_name);

    // Finding 2: `rules/` subfolder `.toml` files are NOT loaded (matching `LoadedProfile`).
    let sub_rules_dir = mods_dir.join("sub_rules");
    write_files(
        &sub_rules_dir,
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"sub_rules\"\nname = \"Sub Rules\"\nversion = \"1\"\ngame = \"k1\"\nengine_api = \"0.1\"\n",
            ),
            ("rules/top.toml", b"[movement.ground]\nbase_speed = 320.0\n"),
            (
                "rules/combat/ignored.toml",
                b"[movement.ground]\nbase_speed = 999999.0\n",
            ),
        ],
    );
    let (sub_code, sub_json) = exec_check(&sub_rules_dir, OutputFormat::Json, true);
    assert_eq!(sub_code, ExitCode::SUCCESS, "sub rules ignored: {sub_json}");
    let sub_val: serde_json::Value = serde_json::from_str(&sub_json).unwrap();
    assert_eq!(sub_val["rule_files"], serde_json::json!(["top.toml"]));
    assert_eq!(sub_val["rule_overrides"], 1);

    // Finding 3: missing `mod_folder` and `tsl_patch` paths in profile fail with exit 2.
    let prof_missing = root.join("missing_mod_folder.toml");
    fs::write(
        &prof_missing,
        r#"
schema_version = 1
name = "missing-folder"
game = "k1"

[[layers]]
name = "typo"
kind = "mod_folder"
path = "mods/does_not_exist"
enabled = true
"#,
    )
    .unwrap();
    let (miss_code, miss_json) = exec_check(&prof_missing, OutputFormat::Json, false);
    assert_eq!(miss_code, ExitCode::from(2), "missing folder: {miss_json}");

    let empty_tsl_dir = mods_dir.join("empty_tsl");
    fs::create_dir_all(&empty_tsl_dir).unwrap();
    let prof_empty_tsl = root.join("empty_tsl_profile.toml");
    fs::write(
        &prof_empty_tsl,
        r#"
schema_version = 1
name = "empty-tsl"
game = "k1"

[[layers]]
name = "tsl"
kind = "tsl_patch"
path = "mods/empty_tsl"
enabled = true
"#,
    )
    .unwrap();
    let (empty_tsl_code, empty_tsl_json) = exec_check(&prof_empty_tsl, OutputFormat::Json, false);
    assert_eq!(
        empty_tsl_code,
        ExitCode::from(2),
        "empty tsl_patch: {empty_tsl_json}"
    );

    // Finding 4: offline record validation catches 2DA list ops and >16-byte GFF labels in both mod and profile checks.
    let bad_2da_op = mods_dir.join("bad_2da_op");
    write_files(
        &bad_2da_op,
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"bad_2da_op\"\nname = \"Bad 2DA\"\nversion = \"1\"\ngame = \"k1\"\nengine_api = \"0.1\"\n",
            ),
            (
                "records/bad.rec.toml",
                b"record = \"k1:2da/spells/x\"\n[fields]\nforcepoints = { add = [\"a\"] }\n",
            ),
        ],
    );
    let (bad_2da_code, bad_2da_json) = exec_check(&bad_2da_op, OutputFormat::Json, false);
    assert_eq!(
        bad_2da_code,
        ExitCode::from(2),
        "2DA list op: {bad_2da_json}"
    );

    let prof_bad_2da = root.join("bad_2da_profile.toml");
    fs::write(
        &prof_bad_2da,
        r#"
schema_version = 1
name = "bad-2da"
game = "k1"

[[layers]]
name = "bad"
kind = "mod_folder"
path = "mods/bad_2da_op"
enabled = true
"#,
    )
    .unwrap();
    let (prof_bad_2da_code, prof_bad_2da_json) =
        exec_check(&prof_bad_2da, OutputFormat::Json, false);
    assert_eq!(
        prof_bad_2da_code,
        ExitCode::from(2),
        "profile 2DA list op: {prof_bad_2da_json}"
    );

    let bad_gff_lbl = mods_dir.join("bad_gff_lbl");
    write_files(
        &bad_gff_lbl,
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"bad_gff_lbl\"\nname = \"Bad GFF\"\nversion = \"1\"\ngame = \"k1\"\nengine_api = \"0.1\"\n",
            ),
            (
                "records/bad.rec.toml",
                b"record = \"k1:override/uti/my_item\"\n[fields]\nLabelExceedsSixteenBytes = 1\n",
            ),
        ],
    );
    let (bad_gff_code, bad_gff_json) = exec_check(&bad_gff_lbl, OutputFormat::Json, false);
    assert_eq!(
        bad_gff_code,
        ExitCode::from(2),
        "long GFF label: {bad_gff_json}"
    );

    // Finding 5: `--game ja` rejected for `tier1-records` and `tier1-hybrid`, accepted for `tier1-rules`.
    let ja_rules = mods_dir.join("ja_rules");
    let (ja_ok_code, ja_ok_msg) = exec_new(
        &ja_rules,
        ModTemplate::Tier1Rules,
        "ja",
        None,
        Some("JA Rules"),
    );
    assert_eq!(ja_ok_code, ExitCode::SUCCESS, "ja rules new: {ja_ok_msg}");
    let (ja_chk_code, ja_chk_json) = exec_check(&ja_rules, OutputFormat::Json, true);
    assert_eq!(
        ja_chk_code,
        ExitCode::SUCCESS,
        "ja rules check: {ja_chk_json}"
    );

    let (ja_rec_code, _) = exec_new(
        &mods_dir.join("ja_rec"),
        ModTemplate::Tier1Records,
        "ja",
        None,
        None,
    );
    assert_eq!(ja_rec_code, ExitCode::from(2));
    let (ja_hyb_code, _) = exec_new(
        &mods_dir.join("ja_hyb"),
        ModTemplate::Tier1Hybrid,
        "ja",
        None,
        None,
    );
    assert_eq!(ja_hyb_code, ExitCode::from(2));

    // Hand-authored JA mod with `records/*.rec.toml` also rejected by `exec_check`.
    let ja_bad_rec = mods_dir.join("ja_bad_rec");
    write_files(
        &ja_bad_rec,
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"ja_bad_rec\"\nname = \"JA Bad\"\nversion = \"1\"\ngame = \"ja\"\nengine_api = \"0.1\"\n",
            ),
            (
                "records/x.rec.toml",
                b"record = \"ja:2da/spells/x\"\n[fields]\ncost = 1\n",
            ),
        ],
    );
    let (ja_bad_code, ja_bad_json) = exec_check(&ja_bad_rec, OutputFormat::Json, false);
    assert_eq!(
        ja_bad_code,
        ExitCode::from(2),
        "ja records rejected: {ja_bad_json}"
    );

    // Finding 11: conflict field label consistency (`"(row)"` for 2DA row delete vs edit).
    let d1 = mods_dir.join("d1");
    let d2 = mods_dir.join("d2");
    write_files(
        &d1,
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"d1\"\nname = \"D1\"\nversion = \"1\"\ngame = \"k1\"\nengine_api = \"0.1\"\n",
            ),
            (
                "records/a.rec.toml",
                b"record = \"k1:2da/spells/del_target\"\n[fields]\nforcepoints = \"10\"\n",
            ),
        ],
    );
    write_files(
        &d2,
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"d2\"\nname = \"D2\"\nversion = \"1\"\ngame = \"k1\"\nengine_api = \"0.1\"\n",
            ),
            (
                "records/b.rec.toml",
                b"record = \"k1:2da/spells/del_target\"\ndeleted = true\n",
            ),
        ],
    );
    let prof_del = root.join("del_conflict_profile.toml");
    fs::write(
        &prof_del,
        r#"
schema_version = 1
name = "sdk-del-conflict"
game = "k1"

[[layers]]
name = "d1"
kind = "mod_folder"
path = "mods/d1"
enabled = true

[[layers]]
name = "d2"
kind = "mod_folder"
path = "mods/d2"
enabled = true
"#,
    )
    .unwrap();
    let (del_code, del_json) = exec_check(&prof_del, OutputFormat::Json, false);
    assert_eq!(del_code, ExitCode::SUCCESS, "del conflict json: {del_json}");
    let del_val: serde_json::Value = serde_json::from_str(&del_json).unwrap();
    assert_eq!(del_val["conflicts"][0]["field"], "(row)");

    let _ = fs::remove_dir_all(&root);
}
