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
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();

    let readme = fs::read_to_string(repo.join("docs/modding-sdk/README.md")).expect("sdk README");
    let spec = fs::read_to_string(repo.join("docs/modding-sdk/tier1-spec.md")).expect("tier1-spec");
    let skill = fs::read_to_string(repo.join("skills/kjk-mod-tier1.md")).expect("skill");

    assert!(readme.contains("engine_api = \"0.1\""));
    assert!(spec.contains("ref_row"));
    assert!(spec.contains("[records.fields]"));
    assert!(spec.contains("kjk mod check"));
    assert!(skill.contains("kjk mod new"));
    assert!(skill.contains("kjk mod legacy-parity"));
}

#[test]
fn tier1_templates_and_parity_contracts_validate() {
    let rules_mod = ModManifest::from_toml(
        include_str!("../../launcher/templates/mod/tier1-rules/mod.toml")
            .replace("{{ID}}", "sample.rules")
            .replace("{{NAME}}", "Sample Rules")
            .replace("{{GAME}}", "k1")
            .as_str(),
    )
    .expect("tier1-rules manifest");
    let recs_mod = ModManifest::from_toml(
        &include_str!("../../launcher/templates/mod/tier1-records/mod.toml")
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
            "../../launcher/templates/mod/tier1-rules/rules/balance.toml"
        ))
        .expect("tier1-rules rules must apply cleanly");
    assert!(changed >= 2);

    let rec_src =
        include_str!("../../launcher/templates/mod/tier1-records/records/spells.rec.toml")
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
    use std::process::ExitCode;

    use kjk::cli_mod::{ModTemplate, OutputFormat, exec_check, exec_legacy_parity, exec_new};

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
    write_files(&ref_dir, &[("override/test.2da", &tda_a.write())]);
    let (par_ok, par_ok_json) = exec_legacy_parity(&src_dir, &ref_dir, OutputFormat::Json);
    assert_eq!(par_ok, ExitCode::SUCCESS, "parity ok: {par_ok_json}");

    write_files(&ref_dir, &[("override/test.2da", &tda_b.write())]);
    let (par_bad, par_bad_json) = exec_legacy_parity(&src_dir, &ref_dir, OutputFormat::Json);
    assert_eq!(
        par_bad,
        ExitCode::from(2),
        "parity mismatch: {par_bad_json}"
    );

    let _ = fs::remove_dir_all(&root);
}
