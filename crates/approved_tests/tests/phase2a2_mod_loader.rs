//! What a Tier-1 mod's folder can hold besides records and power shapes:
//! numbers of its own in its rule files (`mods.<mod id>.*`), talk-table
//! lines (`text/*.toml`) named in records by text keys, and NWScript
//! sources compiled when the profile is loaded.

use fmt_odyssey::text::CodePage;
use record::{
    FieldOp, FieldValue, TextLine, assign, parse_record_toml, parse_text_toml, resolve_text_keys,
    text_key,
};
use rules::RuleBook;

/// A rule file, the mod whose file it is (`None` for a file that is not a
/// mod's), and the numbers it defines or the words of its refusal.
type RuleCase = (
    &'static str,
    Option<&'static str>,
    Result<&'static [(&'static str, f64)], &'static str>,
);

const RULE_CASES: [RuleCase; 8] = [
    (
        "[mods.sith-bleed]\nsaber_bonus = 10\n",
        Some("sith-bleed"),
        Ok(&[("saber_bonus", 10.0)]),
    ),
    (
        "mods.sith-bleed.saber_bonus = 12.5\nmods.sith-bleed.every_ms = 1000\n",
        Some("sith-bleed"),
        Ok(&[("every_ms", 1000.0), ("saber_bonus", 12.5)]),
    ),
    (
        "[mods.\"author.mod\"]\nbonus = 2\n",
        Some("author.mod"),
        Ok(&[("bonus", 2.0)]),
    ),
    (
        "[mods.storm-bolt]\nbonus = 2\n",
        Some("sith-bleed"),
        Err("only under its own ID, `mods.sith-bleed`"),
    ),
    (
        "[mods.sith-bleed]\nsaber_bonus = 10\n",
        None,
        Err("only a mod's own rule files"),
    ),
    (
        "[mods.sith-bleed]\nsaber_bonus = \"ten\"\n",
        Some("sith-bleed"),
        Err("expected number"),
    ),
    (
        "[mods.sith-bleed]\nSaber = 1\n",
        Some("sith-bleed"),
        Err("lower-case letters, digits and `_`"),
    ),
    (
        "[mods.sith-bleed.saber]\nbonus = 1\n",
        Some("sith-bleed"),
        Err("must be a number"),
    ),
];

/// A mod's rule file defines numbers only under its own ID, each a number
/// under a key of lower-case letters, digits and `_`. A file that is not a
/// mod's defines none. A refused file leaves the book as it was. The book
/// keeps its edition while no mod defines a number, and another edition
/// once one does. (proposed 2026-12-05, awaiting approval)
#[test]
fn mod_rule_keys() {
    for (text, owner, wanted) in RULE_CASES {
        let mut book = RuleBook::defaults();
        let applied = match owner {
            Some(id) => book.apply_mod_toml(text, id),
            None => book.apply_toml(text),
        };
        match (applied, wanted) {
            (Ok(count), Ok(numbers)) => {
                let id = owner.expect("a mod's file");
                let got: Vec<(&str, f64)> = book
                    .mods
                    .iter()
                    .map(|(_, key, value)| (key, value))
                    .collect();
                assert_eq!(got, numbers, "{text}");
                assert_eq!(count, numbers.len(), "{text}");
                assert!(book.mods.iter().all(|(by, _, _)| by == id), "{text}");
                assert_eq!(
                    book.mod_number(id, numbers[0].0),
                    Some(numbers[0].1),
                    "{text}"
                );
                assert!(
                    !book.is_default(),
                    "{text}: a mod's number changes the edition"
                );
            }
            (Err(why), Err(words)) => {
                assert!(why.contains(words), "{text}: {why}");
                assert_eq!(
                    book,
                    RuleBook::defaults(),
                    "{text}: a refused file changes nothing"
                );
            }
            (got, wanted) => panic!("{text}: got {got:?}, wanted {wanted:?}"),
        }
    }
    assert!(RuleBook::defaults().mods.is_empty());
    assert_eq!(RuleBook::defaults().edition(), rules::DEFAULTS.edition());
    assert_eq!(RuleBook::defaults().handshake_edition(), rules::EDITION);
}

/// A text file, and the keys it defines or the words of its refusal.
const TEXT_CASES: [(&str, Result<&[&str], &str>); 6] = [
    (
        "[lines]\nname = \"Force Bleed\"\ndesc_2 = \"\"\"Two\nlines\"\"\"\n",
        Ok(&["name", "desc_2"]),
    ),
    ("", Ok(&[])),
    (
        "[lines]\nName = \"x\"\n",
        Err("lower-case letters, digits and `_`"),
    ),
    ("[lines]\nname = 5\n", Err("must be a string")),
    (
        "[strings]\nname = \"x\"\n",
        Err("unknown top-level key `strings`"),
    ),
    (
        "[lines]\nname = \"\u{6f22}\"\n",
        Err("no code page of the games can write"),
    ),
];

/// A text file lists lines under `[lines]`, each a string under a key of
/// lower-case letters, digits and `_`, in characters one of the games'
/// code pages can write. (proposed 2026-12-05, awaiting approval)
#[test]
fn mod_text_files() {
    for (text, wanted) in TEXT_CASES {
        match (parse_text_toml(text, "m/text/a.toml", "m"), wanted) {
            (Ok(lines), Ok(keys)) => {
                let got: Vec<&str> = lines.iter().map(|line| line.key.as_str()).collect();
                assert_eq!(got, keys, "{text}");
                assert!(lines.iter().all(|line| line.by == "m"), "{text}");
            }
            (Err(why), Err(words)) => assert!(why.contains(words), "{text}: {why}"),
            (got, wanted) => panic!("{text}: got {got:?}, wanted {wanted:?}"),
        }
    }
}

/// A string is a text key when it is `@`, a valid mod ID in lower case, a
/// dot and a key. The key is what follows the last dot, so a mod ID may hold
/// dots. (proposed 2026-12-05, awaiting approval)
#[test]
fn mod_text_keys() {
    let cases: [(&str, Option<(&str, &str)>); 8] = [
        ("@sith-bleed.name", Some(("sith-bleed", "name"))),
        ("@author.mod.desc_2", Some(("author.mod", "desc_2"))),
        ("sith-bleed.name", None),
        ("@sith-bleed", None),
        ("@Sith-Bleed.name", None),
        ("@sith-bleed.Name", None),
        ("@.name", None),
        ("@ hello.world", None),
    ];
    for (text, wanted) in cases {
        assert_eq!(text_key(text), wanted, "{text}");
    }
}

/// The lines of two mods are numbered after the talk table's own lines:
/// the first mod's lines, then the second's, each mod's in the order its
/// text lists them. The text is written as bytes of the talk table's code
/// page, and a character the code page lacks is refused. A record's text
/// keys become the numbers of their lines, in 2DA cells and inside a GFF
/// field's table, and a key that no line has is refused. (proposed
/// 2026-12-05, awaiting approval)
#[test]
fn mod_text_lines_numbered() {
    let line = |by: &str, key: &str, text: &str| TextLine {
        by: by.into(),
        key: key.into(),
        text: text.into(),
    };
    let lines = [
        line("a", "desc", "Caf\u{e9}"),
        line("a", "name", "Bleed"),
        line("b", "name", "Bolt"),
    ];
    let numbered =
        assign(&lines, 136_329, CodePage::Western).expect("Western writes every character");
    let got: Vec<(&str, &str, u32, &[u8])> = numbered
        .iter()
        .map(|l| (l.by.as_str(), l.key.as_str(), l.strref, l.text.as_slice()))
        .collect();
    assert_eq!(
        got,
        [
            ("a", "desc", 136_329, &b"Caf\xe9"[..]),
            ("a", "name", 136_330, b"Bleed"),
            ("b", "name", 136_331, b"Bolt"),
        ]
    );
    let refused = assign(&lines, 0, CodePage::Cyrillic).expect_err("Windows-1251 has no \u{e9}");
    assert!(refused.contains("'\u{e9}'"), "{refused}");

    let records = "[[records]]\nrecord = \"tsl:2da/spells/A\"\n[records.fields]\nname = \"@a.name\"\n\
                   spelldesc = \"@a.desc\"\nlabel = \"@ plain\"\n\n\
                   [[records]]\nrecord = \"tsl:override/uti/a_item\"\n[records.fields]\n\
                   LocalizedName = { strref = \"@b.name\" }\n";
    let mut patches = parse_record_toml(records, "a/records/a.rec.toml").expect("the records read");
    for patch in &mut patches {
        resolve_text_keys(patch, &numbered).expect("every key has a line");
    }
    let field = |at: usize, name: &str| patches[at].fields[name].clone();
    assert_eq!(field(0, "name"), FieldOp::Set(FieldValue::Int(136_330)));
    assert_eq!(
        field(0, "spelldesc"),
        FieldOp::Set(FieldValue::Int(136_329))
    );
    assert_eq!(
        field(0, "label"),
        FieldOp::Set(FieldValue::Str("@ plain".into()))
    );
    let FieldOp::Set(FieldValue::Table(name)) = field(1, "LocalizedName") else {
        panic!("a table");
    };
    assert_eq!(name["strref"], FieldValue::Int(136_331));

    let mut missing = parse_record_toml(
        "record = \"tsl:2da/spells/A\"\n[fields]\nname = \"@a.title\"\n",
        "a/records/b.rec.toml",
    )
    .expect("the record reads");
    let why = resolve_text_keys(&mut missing[0], &numbered).expect_err("no line has the key");
    assert!(why.contains("`@a.title`"), "{why}");
}

#[cfg(feature = "rig")]
mod check {
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;

    use kjk::cli_mod::{OutputFormat, exec_check};

    /// The sample mod Sith Bleed in the repository.
    fn sample() -> PathBuf {
        approved_tests::workspace().join("samples/mods/sith-bleed")
    }

    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).expect("a folder");
        for entry in std::fs::read_dir(from).expect("the sample") {
            let entry = entry.expect("an entry");
            let target = to.join(entry.file_name());
            if entry.file_type().expect("a type").is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).expect("a copy");
            }
        }
    }

    /// Makes the copy's module crate in `folder` name `mod_abi` by its full
    /// path, because the sample names it relative to the repository.
    fn point_at_mod_abi(folder: &Path) {
        let manifest = folder.join("wasm/Cargo.toml");
        let text = std::fs::read_to_string(&manifest).expect("the module crate's manifest");
        let mod_abi = approved_tests::workspace().join("crates/mod_abi");
        let mod_abi = mod_abi.canonicalize().expect("the crate mod_abi");
        let text = text.replace("../../../../crates/mod_abi", &mod_abi.to_string_lossy());
        std::fs::write(&manifest, text).expect("the module crate's manifest");
    }

    /// A change to the sample: a name, the files written (`None` removes
    /// one), whether the check is strict, whether it needs a KOTOR 2
    /// install, and the words of the refusal (`None` for a mod it passes).
    type Case = (
        &'static str,
        &'static [(&'static str, Option<&'static str>)],
        bool,
        bool,
        Option<&'static str>,
    );

    const CASES: [Case; 12] = [
        ("sample", &[], true, false, None),
        (
            "rule of another mod",
            &[("rules/balance.toml", Some("[mods.storm-bolt]\nx = 1\n"))],
            false,
            false,
            Some("only under its own ID"),
        ),
        (
            "rule not a number",
            &[(
                "rules/balance.toml",
                Some("[mods.sith-bleed]\nsaber_bonus = \"ten\"\n"),
            )],
            false,
            false,
            Some("expected number"),
        ),
        (
            "text key no line has",
            &[(
                "records/spells.rec.toml",
                Some(
                    "record = \"tsl:2da/spells/SITH_BLEED\"\n[fields]\nname = \"@sith-bleed.title\"\n",
                ),
            )],
            false,
            false,
            Some("no mod's text files define"),
        ),
        (
            "text key of another mod",
            &[(
                "records/spells.rec.toml",
                Some(
                    "record = \"tsl:2da/spells/SITH_BLEED\"\n[fields]\nname = \"@storm-bolt.name\"\n",
                ),
            )],
            true,
            false,
            Some("Another mod in the load order must define it"),
        ),
        (
            "bad text key",
            &[("text/strings.toml", Some("[lines]\nName = \"x\"\n"))],
            false,
            false,
            Some("lower-case letters"),
        ),
        (
            "override without assets",
            &[(
                "mod.toml",
                Some(
                    "[mod]\nid = \"sith-bleed\"\nname = \"Sith Bleed\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n[capabilities]\nrules = true\nrecords = true\nassets = false\n",
                ),
            )],
            true,
            false,
            Some("`capabilities.assets = false`"),
        ),
        (
            "script does not compile",
            &[(
                "override/sith_bleed.nss",
                Some("void main()\n{\n    int n = ROW_POISON_NO_SUCH_ROW;\n}\n"),
            )],
            false,
            true,
            Some("sith_bleed.nss line 3"),
        ),
        (
            "impact script no layer serves",
            &[("override/sith_bleed.nss", None)],
            true,
            true,
            Some("which no layer serves"),
        ),
        (
            "module not WebAssembly",
            &[("sith_bleed.wasm", Some("not a module"))],
            false,
            false,
            Some("the WASM module of mod sith-bleed was refused"),
        ),
        (
            "hook the module does not export",
            &[(
                "mod.toml",
                Some(
                    "[mod]\nid = \"sith-bleed\"\nname = \"Sith Bleed\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n[capabilities]\nrules = true\nrecords = true\nassets = true\nwasm = true\n\n[wasm]\nmodule = \"sith_bleed.wasm\"\n\n[wasm.hooks]\nkjk_tick = 0\n",
                ),
            )],
            false,
            false,
            Some("lists the hook function `kjk_tick`"),
        ),
        (
            "no module and no crate",
            &[("wasm/Cargo.toml", None)],
            false,
            false,
            Some("has no `wasm/` crate to build it from"),
        ),
    ];

    /// `kjk mod check` passes the sample Sith Bleed with `--strict`, and
    /// refuses each change in `CASES`. The checks that compile scripts are
    /// left out without a KOTOR 2 install. Without the Rust target
    /// `wasm32-unknown-unknown` the sample's module cannot be built, and the
    /// test is skipped. (proposed 2026-12-05, awaiting
    /// approval)
    #[test]
    fn mod_check_scripts_text_rules() {
        // The sample's WASM module is built from its `wasm/` crate when the
        // check runs (`kjk mod build`).
        if let Err(why) = kjk::cli_mod_wasm::target_ready(&sample().join("wasm")) {
            assert_ne!(
                std::env::var("KJK_WASM_TESTS").as_deref(),
                Ok("required"),
                "{why}"
            );
            println!("skipped: {why}");
            return;
        }
        let installed = kjk_game::discover().get(vfs::Game::Kotor2).is_some();
        let scratch = std::env::temp_dir().join(format!("kjk-mod-loader-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        for (name, files, strict, needs_install, refusal) in CASES {
            if needs_install && !installed {
                println!("{name}: skipped, no KOTOR 2 install");
                continue;
            }
            let folder = scratch.join(name.replace(' ', "-"));
            copy(&sample(), &folder);
            point_at_mod_abi(&folder);
            for (path, text) in files {
                let path = folder.join(path);
                match text {
                    Some(text) => std::fs::write(&path, text).expect("a file"),
                    None => std::fs::remove_file(&path).expect("a removed file"),
                }
            }
            let (code, out) = exec_check(&folder, OutputFormat::Text, strict);
            match refusal {
                None => assert_eq!(code, ExitCode::SUCCESS, "{name}: {out}"),
                Some(words) => assert!(
                    code != ExitCode::SUCCESS && out.contains(words),
                    "{name}: {out}"
                ),
            }
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
