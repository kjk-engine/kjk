//! What a Tier-1 mod's folder can hold besides records and power shapes:
//! numbers of its own in its rule files (`mods.<mod id>.*`), talk-table
//! lines (`text/*.toml`) named in records by text keys, and NWScript
//! sources compiled when the profile is loaded.

use fmt_odyssey::text::CodePage;
use std::collections::BTreeMap;

use record::{
    FieldOp, FieldValue, LineNumbers, TextLine, assign, parse_record_toml, parse_text_toml,
    resolve_text_keys, text_key,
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
    approved_tests::init_stage_plugins();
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
        Err(
            "m/text/a.toml: line 2: the text `name` has the character '\u{6f22}', which no code page of the games can write",
        ),
    ),
];

/// A text file lists lines under `[lines]`, each a string under a key of
/// lower-case letters, digits and `_`, in characters one of the games'
/// code pages can write. (proposed 2026-12-05, awaiting approval)
#[test]
fn mod_text_files() {
    approved_tests::init_stage_plugins();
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
    approved_tests::init_stage_plugins();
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
/// page, and a character the code page lacks is refused. A line whose
/// number would reach 16,777,216 (`LENT_FLAG`), or pass the largest number,
/// is refused. A record's text keys become the numbers of their lines in
/// 2DA cells and as the `strref` of a GFF localized string. A text key that
/// is a GFF field's whole value, also inside a list, becomes a localized
/// string that names the line. The `text` of a localized string stays as
/// it is written. A key that no line has is refused. (proposed 2026-12-05,
/// changed 2026-12-06, awaiting approval)
#[test]
fn mod_text_lines_numbered() {
    approved_tests::init_stage_plugins();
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
    // A number must stay below the lent lines' flag, and the count must not
    // pass the largest number.
    let lent = fmt_odyssey::tlk::LENT_FLAG;
    for first in [lent - 2, u32::MAX - 1] {
        let refused = assign(&lines, first, CodePage::Western).expect_err("too many lines");
        assert!(refused.contains("at most"), "{first}: {refused}");
    }
    assert_eq!(
        assign(&lines[..2], lent - 2, CodePage::Western).map(|lines| lines[1].strref),
        Ok(lent - 1)
    );
    let numbers = LineNumbers::of(&numbered);

    let records = "[[records]]\nrecord = \"tsl:2da/spells/A\"\n[records.fields]\nname = \"@a.name\"\n\
                   spelldesc = \"@a.desc\"\nlabel = \"@ plain\"\n\n\
                   [[records]]\nrecord = \"tsl:override/uti/a_item\"\n[records.fields]\n\
                   LocalizedName = { strref = \"@b.name\" }\nDescription = \"@a.desc\"\n\
                   DescIdentified = { text = \"@a.desc\" }\n\
                   PropertiesList = [{ Name = \"@a.name\" }]\n";
    let mut patches = parse_record_toml(records, "a/records/a.rec.toml").expect("the records read");
    for patch in &mut patches {
        resolve_text_keys(patch, &numbers).expect("every key has a line");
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
    let names = |strref: i64| {
        FieldValue::Table(BTreeMap::from([("strref".into(), FieldValue::Int(strref))]))
    };
    assert_eq!(field(1, "Description"), FieldOp::Set(names(136_329)));
    assert_eq!(
        field(1, "DescIdentified"),
        FieldOp::Set(FieldValue::Table(BTreeMap::from([(
            "text".into(),
            FieldValue::Str("@a.desc".into())
        )])))
    );
    assert_eq!(
        field(1, "PropertiesList"),
        FieldOp::Set(FieldValue::Array(vec![FieldValue::Table(BTreeMap::from(
            [("Name".into(), names(136_330))]
        ))]))
    );

    let mut missing = parse_record_toml(
        "record = \"tsl:2da/spells/A\"\n[fields]\nname = \"@a.title\"\n",
        "a/records/b.rec.toml",
    )
    .expect("the record reads");
    let why = resolve_text_keys(&mut missing[0], &numbers).expect_err("no line has the key");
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

    const CASES: [Case; 14] = [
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
        (
            "impact script a later patch replaces",
            &[(
                "records/a_first.rec.toml",
                Some(
                    "record = \"tsl:2da/spells/SITH_BLEED\"\n[fields]\nimpactscript = \"no_such_script\"\n",
                ),
            )],
            true,
            true,
            None,
        ),
        (
            "text on Jedi Academy",
            &[
                (
                    "mod.toml",
                    Some(
                        "[mod]\nid = \"sith-bleed\"\nname = \"Sith Bleed\"\nversion = \"0.1.0\"\ngame = \"ja\"\nengine_api = \"0.1\"\n\n[capabilities]\nrules = true\nassets = true\n",
                    ),
                ),
                ("records/spells.rec.toml", None),
            ],
            false,
            false,
            Some("cannot add talk-table lines"),
        ),
    ];

    /// `kjk mod check` passes the sample Sith Bleed with `--strict`, and
    /// refuses each change in `CASES` that names a refusal. It reads a
    /// row's impact script from the merged `spells.2da`, so a patch whose
    /// script a later patch replaces is not reported. It refuses text files
    /// in a Jedi Academy mod, a file that is not a WebAssembly module, a hook
    /// the module does not export, and a WASM mod with neither a module nor
    /// a crate. The checks that compile scripts are left out without a
    /// KOTOR 2 install. Without the Rust target `wasm32-unknown-unknown` the
    /// sample's module cannot be built, and the test is skipped. (proposed
    /// 2026-12-05, changed 2026-12-06, awaiting approval)
    #[test]
    fn mod_check_scripts_text_rules() {
        approved_tests::init_stage_plugins();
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
            // Ignore any locally built gitignored module so every case starts from source.
            let _ = std::fs::remove_file(folder.join("sith_bleed.wasm"));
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

/// A Tier-1 mod's scripts as a loaded profile serves them, on made-up
/// installs and mod folders, so that the checks need no game data. One
/// check also runs on KOTOR 1's install when this machine has one.
mod scripts {
    use std::fs;
    use std::path::{Path, PathBuf};

    use fmt_odyssey::ResType;
    use record::{ModEntry, ModManifest, RecordDB, solve_order};
    use script_ncs::Catalog;
    use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
    use vfs::resolver::{Resolver, TextureQuality};
    use vfs::{DirIndex, Game};

    /// The made-up games' `nwscript.nss`, with one routine. It is the first
    /// routine of both games' own `nwscript.nss`, so a script compiles to
    /// the same bytes against either.
    const NWSCRIPT: &str = "int Random(int nMaxInteger);\n";

    /// What a file of a made-up mod folder holds.
    #[derive(Clone, Copy, Debug)]
    enum File {
        /// A script whose `main` passes this number to the routine.
        Entry(i32),
        /// A script whose `main` passes the constant `INC` of the file
        /// `inc.nss` that it includes.
        Including,
        /// The include `inc.nss`, with `INC` of this number.
        Include(i32),
        /// `File::Entry` of this number, compiled.
        Compiled(i32),
        /// A script whose `main` passes the row of `spells.2da` labelled
        /// `KJK_TEST`, through the name `ROW_SPELLS_KJK_TEST`.
        NamingRow,
        /// A record that adds the row `KJK_TEST` to `spells.2da`.
        AddsRow,
    }

    impl File {
        fn bytes(self, game: Game) -> Vec<u8> {
            let main = |argument: &str| {
                format!("void main()\n{{\n    Random({argument});\n}}\n").into_bytes()
            };
            match self {
                File::Entry(id) => main(&id.to_string()),
                File::Including => [b"#include \"inc\"\n".to_vec(), main("INC")].concat(),
                File::Include(id) => format!("const int INC = {id};\n").into_bytes(),
                File::Compiled(id) => compiled(&File::Entry(id).bytes(game), None),
                File::NamingRow => main("ROW_SPELLS_KJK_TEST"),
                File::AddsRow => format!(
                    "record = \"{}:2da/spells/KJK_TEST\"\n[fields]\nname = \"0\"\n",
                    game.key()
                )
                .into_bytes(),
            }
        }
    }

    /// `source` compiled against `NWSCRIPT`, with `include` as `inc.nss`.
    fn compiled(source: &[u8], include: Option<i32>) -> Vec<u8> {
        let catalog = Catalog::parse(NWSCRIPT).expect("the made-up nwscript.nss reads");
        let read = |name: &str| {
            let id = include.filter(|_| name == "inc")?;
            Some(File::Include(id).bytes(Game::Kotor2))
        };
        script_ncs::compile::compile("foo", source, &read, &catalog)
            .expect("the script compiles")
            .write()
    }

    /// One mod folder of a made-up profile: its name (also its mod ID),
    /// whether it is a Tier-1 mod with a `mod.toml`, the mods it loads
    /// after, and its files.
    type Folder = (
        &'static str,
        bool,
        &'static [&'static str],
        &'static [(&'static str, File)],
    );

    fn write(root: &Path, files: &[(&str, Vec<u8>)]) {
        for (rel, bytes) in files {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
            fs::write(path, bytes).expect("a file");
        }
    }

    fn scratch(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kjk-mod-scripts-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    /// A made-up install in `dir`: an empty `chitin.key`, and `files` and
    /// `NWSCRIPT` in its `override` folder.
    fn made_up_install(dir: &Path, files: &[(&str, Vec<u8>)]) -> DirIndex {
        let mut key = vec![0u8; 64];
        key[..8].copy_from_slice(b"KEY V1  ");
        key[16..20].copy_from_slice(&64u32.to_le_bytes());
        key[20..24].copy_from_slice(&64u32.to_le_bytes());
        write(dir, &[("chitin.key", key)]);
        let nwscript = [("nwscript.nss", NWSCRIPT.as_bytes().to_vec())];
        write(&dir.join("override"), &nwscript);
        write(&dir.join("override"), files);
        DirIndex::build(dir).expect("the made-up install indexes")
    }

    /// The resolver of a profile of `game`'s install `install` (indexed as
    /// `index`) with `folders` over it in this order, written in `root`,
    /// with the records and scripts of its Tier-1 mods, as loading the
    /// profile builds it. `uses_override` says whether the install's
    /// `override` folder is read.
    fn loaded(
        game: Game,
        install: &Path,
        index: &DirIndex,
        uses_override: bool,
        root: &Path,
        folders: &[Folder],
    ) -> Result<Resolver, String> {
        let layer = |name: &str, kind, path: Option<PathBuf>, enabled| ProfileLayer {
            name: name.into(),
            kind,
            path,
            namespace: None,
            enabled,
            hidden_files: Vec::new(),
        };
        let mut layers = vec![
            layer("base", LayerKind::Install, None, true),
            layer("override", LayerKind::Override, None, uses_override),
            layer("workshop", LayerKind::Workshop, None, false),
        ];
        let mut entries = Vec::new();
        for (name, tier1, after, files) in folders {
            let dir = root.join("mods").join(name);
            let mut written: Vec<(&str, Vec<u8>)> = files
                .iter()
                .map(|(rel, file)| (*rel, file.bytes(game)))
                .collect();
            if *tier1 {
                let after: Vec<String> = after.iter().map(|id| format!("{id:?}")).collect();
                let manifest = format!(
                    "[mod]\nid = \"{name}\"\nname = \"{name}\"\nversion = \"1.0\"\ngame = \"{}\"\nengine_api = \"0.1\"\n[order]\nafter = [{}]\n",
                    game.key(),
                    after.join(", ")
                );
                entries.push(ModEntry {
                    manifest: ModManifest::from_toml(&manifest)?,
                    root: dir.clone(),
                    profile_index: Some(layers.len()),
                });
                written.push(("mod.toml", manifest.into_bytes()));
            }
            write(&dir, &written);
            layers.push(layer(name, LayerKind::ModFolder, Some(dir), true));
        }
        let profile = Profile {
            schema_version: Profile::SCHEMA_VERSION,
            name: "mod-scripts".into(),
            game,
            layers,
            rules_override: None,
            foundation: Default::default(),
            manager: Default::default(),
        };
        let mount = ProfileMount::stage(profile, Some(root), install, None)
            .map_err(|err| err.to_string())?;
        let base = Resolver::base_with_profile(game, index, TextureQuality::High, &mount)
            .map_err(|err| err.to_string())?;
        let solved = solve_order(&entries, Some(game), &approved_tests::engine(Some(game)))
            .map_err(|err| err.to_string())?;
        let db =
            RecordDB::build(game, index, &base, &solved.mods).map_err(|err| err.to_string())?;
        Ok(match db.global_layer() {
            Some(layer) => base.with_layer(layer),
            None => base,
        })
    }

    /// What `foo.ncs` should be compiled from: a `File::Entry` of a number,
    /// `File::Including` with the `inc.nss` of a number, or nothing served.
    #[derive(Clone, Copy, Debug)]
    enum Served {
        Entry(i32),
        Including(i32),
        Nothing,
    }

    /// A case: its name, the game, the files of the install's `override`
    /// folder, the profile's mod folders in layer order, and the
    /// `foo.ncs` the loaded profile serves.
    type Case = (
        &'static str,
        Game,
        &'static [(&'static str, File)],
        &'static [Folder],
        Served,
    );

    const CASES: [Case; 9] = [
        (
            "a mod folder's top level comes before its override folder",
            Game::Kotor2,
            &[],
            &[(
                "a",
                true,
                &[],
                &[
                    ("foo.nss", File::Entry(1)),
                    ("override/foo.nss", File::Entry(2)),
                    ("override/sub/foo.nss", File::Entry(3)),
                ],
            )],
            Served::Entry(1),
        ),
        (
            "an override folder's top level comes before its subfolders",
            Game::Kotor2,
            &[],
            &[(
                "a",
                true,
                &[],
                &[
                    ("override/sub/foo.nss", File::Entry(3)),
                    ("override/foo.nss", File::Entry(2)),
                ],
            )],
            Served::Entry(2),
        ),
        (
            "subfolders come in name order",
            Game::Kotor2,
            &[],
            &[(
                "a",
                true,
                &[],
                &[
                    ("override/b/foo.nss", File::Entry(4)),
                    ("override/a/foo.nss", File::Entry(5)),
                ],
            )],
            Served::Entry(5),
        ),
        (
            "KOTOR 1 reads no subfolder of an override folder",
            Game::Kotor1,
            &[],
            &[("a", true, &[], &[("override/sub/foo.nss", File::Entry(6))])],
            Served::Nothing,
        ),
        (
            "a mod's source comes before the install's compiled script",
            Game::Kotor2,
            &[("foo.ncs", File::Compiled(7))],
            &[("a", true, &[], &[("override/foo.nss", File::Entry(8))])],
            Served::Entry(8),
        ),
        (
            "a mod's source comes before an earlier layer's compiled script",
            Game::Kotor2,
            &[],
            &[
                (
                    "plain",
                    false,
                    &[],
                    &[("override/foo.ncs", File::Compiled(9))],
                ),
                ("a", true, &[], &[("override/foo.nss", File::Entry(10))]),
            ],
            Served::Entry(10),
        ),
        (
            "a later layer's compiled script comes before a mod's source",
            Game::Kotor2,
            &[],
            &[
                ("a", true, &[], &[("override/foo.nss", File::Entry(11))]),
                (
                    "plain",
                    false,
                    &[],
                    &[("override/foo.ncs", File::Compiled(12))],
                ),
            ],
            Served::Entry(12),
        ),
        (
            "a later mod's source comes before an earlier mod's",
            Game::Kotor2,
            &[],
            &[
                ("a", true, &[], &[("override/foo.nss", File::Entry(13))]),
                ("b", true, &[], &[("override/foo.nss", File::Entry(14))]),
            ],
            Served::Entry(14),
        ),
        (
            "an include is read from the last mod in the solved order",
            Game::Kotor2,
            &[],
            &[
                (
                    "a",
                    true,
                    &["b"],
                    &[
                        ("override/foo.nss", File::Including),
                        ("override/inc.nss", File::Include(15)),
                    ],
                ),
                ("b", true, &[], &[("override/inc.nss", File::Include(16))]),
            ],
            Served::Including(15),
        ),
    ];

    /// A loaded profile serves a Tier-1 mod's compiled script exactly where
    /// it would serve the mod's other files. Inside one mod folder, a file
    /// at its top level comes before one in its `override` folder, the
    /// `override` folder's top level before its subfolders, and the
    /// subfolders in name order. KOTOR 1 reads no subfolder. Across the
    /// profile's layers, the compiled script stands in the place of its
    /// source, so a later layer's compiled script or source comes before
    /// it, and it comes before an earlier layer's. An include is read from
    /// the last mod in the solved load order that has it. (proposed
    /// 2026-12-06, awaiting approval)
    #[test]
    fn mod_script_precedence() {
        approved_tests::init_stage_plugins();
        for (at, (name, game, install_files, folders, served)) in CASES.iter().enumerate() {
            let root = scratch(&format!("case-{at}"));
            let install = root.join("install");
            let files: Vec<(&str, Vec<u8>)> = install_files
                .iter()
                .map(|(rel, file)| (*rel, file.bytes(*game)))
                .collect();
            let index = made_up_install(&install, &files);
            let resolver = loaded(*game, &install, &index, true, &root, folders)
                .unwrap_or_else(|why| panic!("{name}: {why}"));
            let wanted = match served {
                Served::Entry(id) => Some(compiled(&File::Entry(*id).bytes(*game), None)),
                Served::Including(id) => Some(compiled(&File::Including.bytes(*game), Some(*id))),
                Served::Nothing => None,
            };
            assert_eq!(
                resolver.read("foo", ResType::NCS),
                wanted,
                "{name}: wanted {served:?}"
            );
            let _ = fs::remove_dir_all(&root);
        }
    }

    /// The made-up KOTOR 1 `spells.2da`, with as many rows as KOTOR 1's own.
    fn kotor1_spells() -> Vec<u8> {
        let rows = 0..rules::rows::Table::Spells.kotor1_rows();
        fmt_odyssey::twoda::TwoDa {
            columns: vec![b"label".to_vec(), b"name".to_vec()],
            row_labels: rows
                .clone()
                .map(|row| row.to_string().into_bytes())
                .collect(),
            cells: rows
                .map(|row| vec![format!("ROW_{row}").into_bytes(), b"0".to_vec()])
                .collect(),
            column_separator: b'\t',
            row_separator: b'\t',
        }
        .write()
    }

    /// The mod that adds the row `KJK_TEST` and names it in a script.
    const NAMES_ROW: [Folder; 1] = [(
        "rows",
        true,
        &[],
        &[
            ("records/spells.rec.toml", File::AddsRow),
            ("override/foo.nss", File::NamingRow),
        ],
    )];

    /// On KOTOR 1 a mod's row past the game's own rows gets a canonical
    /// number past KOTOR 2's rows, but a mod's script speaks install
    /// numbers. The name `ROW_SPELLS_<LABEL>` is therefore the row's
    /// install number: the number of rows the install's table had before
    /// the mod added its row. This holds on a made-up KOTOR 1 install with
    /// KOTOR 1's count of rows, and on KOTOR 1's own install when this
    /// machine has one. (proposed 2026-12-06, awaiting approval)
    #[test]
    fn kotor1_row_names_are_install_rows() {
        approved_tests::init_stage_plugins();
        let root = scratch("kotor1-rows");
        let made_up = root.join("install");
        let made_up_index = made_up_install(&made_up, &[("spells.2da", kotor1_spells())]);
        let found = approved_tests::discovery().get(Game::Kotor1).cloned();
        let real = found.as_ref().map(|found| {
            let index = DirIndex::of_install(found).expect("KOTOR 1's install indexes");
            (found.data_root.clone(), index)
        });
        if real.is_none() {
            println!("no KOTOR 1 install: only the made-up install is checked");
        }
        let installs = real
            .map(|(path, index)| (path, index, false))
            .into_iter()
            .chain([(made_up.clone(), made_up_index, true)]);
        for (at, (install, index, uses_override)) in installs.enumerate() {
            let at_root = root.join(format!("profile-{at}"));
            let resolver = loaded(
                Game::Kotor1,
                &install,
                &index,
                uses_override,
                &at_root,
                &NAMES_ROW,
            )
            .unwrap_or_else(|why| panic!("{}: {why}", install.display()));
            let spells = resolver.two_da("spells").expect("spells.2da");
            let canonical = spells.find("label", "KJK_TEST").expect("the mod's row");
            let own = rules::rows::Table::Spells.kotor1_rows();
            let row = i32::from(own);
            assert!(
                canonical > usize::from(own),
                "{}: the mod's row has the canonical number {canonical}",
                install.display()
            );
            assert_eq!(
                resolver.read("foo", ResType::NCS),
                Some(compiled(&File::Entry(row).bytes(Game::Kotor1), None)),
                "{}: the script names install row {row}, not canonical row {canonical}",
                install.display()
            );
        }
        let _ = fs::remove_dir_all(&root);
    }
}
