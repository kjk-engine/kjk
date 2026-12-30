use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::erf::{Erf, ErfKind, write as erf_write};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::ncs::Ncs;
use fmt_odyssey::rim::write as rim_write;
use fmt_odyssey::ssf::Ssf;
use fmt_odyssey::tlk::{TEXT_PRESENT, Tlk, TlkEntry};
use fmt_odyssey::twoda::TwoDa;
use patcher::{
    BaseWorld, IniDoc, ModStep, NamespaceSelector, PatchError, TokenEnv, compare_overlays,
    compare_payload, discover_namespaces, materialize_cached, run_mod, run_mods,
};
use script_ncs::catalog::{Catalog, Routine};
use script_ncs::vm::{self, Host, ObjectId, Program, Routines, Value};
use store::Store;
use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount, blake3_file};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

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
        fs::create_dir_all(path.parent().expect("parent dir")).expect("mkdir");
        fs::write(&path, bytes).expect("write fixture file");
    }
}

fn snapshot_digests(root: &Path) -> BTreeMap<String, [u8; 32]> {
    let idx = DirIndex::build(root).expect("index directory");
    let mut map = BTreeMap::new();
    for (rel, path) in idx.iter() {
        map.insert(rel.to_string(), blake3_file(path).expect("hash file"));
    }
    map
}

fn make_temp_root(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("kjk-phase1-vpatch-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp root");
    dir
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

fn make_tlk_entry(text: &str) -> TlkEntry {
    TlkEntry {
        flags: if text.is_empty() { 0 } else { TEXT_PRESENT },
        sound: String::new(),
        volume_variance: 0,
        pitch_variance: 0,
        text: text.as_bytes().to_vec(),
        sound_length: 0,
    }
}

fn make_base_utc(tag: &str, name: &str, comment: &str) -> Gff {
    Gff {
        file_type: *b"UTC ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(tag.as_bytes().to_vec()),
                },
                GffField {
                    label: b"Comment".to_vec(),
                    value: GffValue::String(comment.as_bytes().to_vec()),
                },
                GffField {
                    label: b"FirstName".to_vec(),
                    value: GffValue::LocString(LocString {
                        strref: 0,
                        strings: vec![(0, name.as_bytes().to_vec()), (2, b"AltName".to_vec())],
                    }),
                },
                GffField {
                    label: b"ClassList".to_vec(),
                    value: GffValue::List(vec![GffStruct {
                        id: 0,
                        fields: vec![GffField {
                            label: b"Class".to_vec(),
                            value: GffValue::Int(1),
                        }],
                    }]),
                },
                GffField {
                    label: b"ItemList".to_vec(),
                    value: GffValue::List(Vec::new()),
                },
            ],
        },
    }
}

#[test]
fn ini_grammar_bom_crlf_comments_and_single_pass_tokens() {
    approved_tests::init_stage_plugins();
    let mut raw = vec![0xEF, 0xBB, 0xBF];
    raw.extend_from_slice(
        b"; leading comment\r\n\
        [Settings]\r\n\
        KeyWithSemi = Hello;World ; preserved\r\n\
        NonUtf8 = \xE9clair\r\n\
        [Repeated]\r\n\
        B = second\r\n\
        [repeated]\r\n\
        A = first\r\n",
    );
    let doc = IniDoc::parse(&raw).expect("parse INI with BOM, CRLF, and Windows-1252");
    let settings = doc.section("settings").expect("case-insensitive section");
    assert_eq!(settings.get("keywithsemi"), Some("Hello;World ; preserved"));
    assert_eq!(
        settings.get("NonUtf8"),
        Some(fmt_odyssey::text::code_page(b"\xE9clair").as_str())
    );
    let repeated = doc.section("REPEATED").expect("merged section");
    assert_eq!(
        repeated.entries(),
        &[
            ("B".to_string(), "second".to_string()),
            ("A".to_string(), "first".to_string()),
        ]
    );

    // Single-pass token expansion must not re-scan substituted output.
    let mut env = TokenEnv::default();
    env.bind_2da_memory("2damemory0", "#StrRef99#".to_string());
    env.bind_strref("strref0", 42);
    let out = env
        .expand_str("#include \"inc\"\nint r = #2DAMEMORY0#; // #StrRef0#\n")
        .expect("single-pass expand skips #include and stops after 1 pass");
    assert_eq!(out, "#include \"inc\"\nint r = #StrRef99#; // 42\n");

    // Bare token lookup resolves StrRef<n> and 2DAMEMORY<n>, and leaves literals untouched.
    assert_eq!(env.resolve_bare("StrRef0").expect("bare strref"), "42");
    assert_eq!(
        env.resolve_bare("LiteralText").expect("literal"),
        "LiteralText"
    );

    let err = env
        .expand_str("value=#StrRef99#")
        .expect_err("unbound token fails");
    assert!(matches!(err, PatchError::UndefinedToken(_)));
    let err = env
        .resolve_bare("2DAMEMORY99")
        .expect_err("unbound bare token fails");
    assert!(matches!(err, PatchError::UndefinedToken(_)));
}

#[test]
fn namespaces_multi_option_selection_and_path_safety() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("namespaces");
    let mod_dir = root.join("multi_mod");
    let install_dir = root.join("install");
    write_fixture_files(&install_dir, &[("chitin.key", &empty_chitin_key())]);

    // Namespace1 points to `[StandardOpt]` (`[<val>]` lookup first),
    // Namespace2 falls back to `[Namespace2]` (`[<key>]` fallback).
    write_fixture_files(
        &mod_dir,
        &[
            (
                "tslpatchdata/namespaces.ini",
                b"[Namespaces]\r\n\
                Namespace1=StandardOpt\r\n\
                Namespace2=Hardcore Variant\r\n\
                \r\n\
                [StandardOpt]\r\n\
                Name=Standard\r\n\
                DataPath=opt_std\r\n\
                IniName=std.ini\r\n\
                \r\n\
                [Namespace2]\r\n\
                Name=Hardcore\r\n\
                DataPath=tslpatchdata\\opt_hc\r\n\
                IniName=hc.ini\r\n",
            ),
            (
                "tslpatchdata/opt_std/std.ini",
                b"[InstallList]\r\ninstall_folder0=Override\r\n[install_folder0]\r\nFile0=choice.txt\r\n",
            ),
            ("tslpatchdata/opt_std/choice.txt", b"STD_CHOICE"),
            (
                "tslpatchdata/opt_hc/hc.ini",
                b"[InstallList]\r\ninstall_folder0=Override\r\n[install_folder0]\r\nFile0=choice.txt\r\n",
            ),
            ("tslpatchdata/opt_hc/choice.txt", b"HC_CHOICE"),
        ],
    );

    let options = discover_namespaces(&mod_dir).expect("discover namespaces");
    assert_eq!(options.len(), 2);
    assert_eq!(options[0].section_name, "StandardOpt");
    assert_eq!(options[0].name, "Standard");
    assert_eq!(options[1].section_name, "Namespace2");
    assert_eq!(options[1].name, "Hardcore");

    let index = DirIndex::build(&install_dir).expect("build install index");
    let resolver = Resolver::base(Game::Kotor2, &index, TextureQuality::High).expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
        mount: None,
    };

    // Omitting selector with multiple options must fail clearly.
    let err = run_mod(&world, &mod_dir, None).expect_err("ambiguous selection must fail");
    match err {
        PatchError::NamespaceSelectionRequired { available } => {
            assert_eq!(
                available,
                vec!["Standard".to_string(), "Hardcore".to_string()]
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // Unknown namespace name fails.
    let err = run_mod(
        &world,
        &mod_dir,
        Some(NamespaceSelector::ByName("Nonexistent")),
    )
    .expect_err("unknown namespace must fail");
    assert!(matches!(err, PatchError::UnknownNamespace(_)));

    // Selecting by name or index selects the right DataPath & IniName.
    let out_std = run_mod(
        &world,
        &mod_dir,
        Some(NamespaceSelector::ByName("standard")),
    )
    .expect("select standard");
    assert_eq!(
        out_std.files.get("override/choice.txt").map(Vec::as_slice),
        Some(b"STD_CHOICE".as_slice())
    );

    let out_hc =
        run_mod(&world, &mod_dir, Some(NamespaceSelector::ByIndex(1))).expect("select index 1");
    assert_eq!(
        out_hc.files.get("override/choice.txt").map(Vec::as_slice),
        Some(b"HC_CHOICE".as_slice())
    );

    // Path traversal (`..`) and Windows drive prefixes (`C:` / `c:evil.bat`) must be rejected.
    for bad_data_path in ["..\\escape", "C:\\Windows\\Temp", "c:evil"] {
        let bad_mod = root.join(format!(
            "bad_path_{}",
            bad_data_path.replace(['\\', ':', '.'], "_")
        ));
        write_fixture_files(
            &bad_mod,
            &[(
                "tslpatchdata/namespaces.ini",
                format!("[Namespaces]\nNamespace1=Bad\n[Bad]\nDataPath={bad_data_path}\n")
                    .as_bytes(),
            )],
        );
        let err = discover_namespaces(&bad_mod).expect_err("invalid DataPath must fail");
        assert!(matches!(err, PatchError::InvalidPath(_)), "got {err:?}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn end_to_end_real_tslpatcher_syntax_and_read_only_install() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("e2e");
    let install_dir = root.join("install");
    let mod_a_dir = root.join("mod_a");
    let mod_b_dir = root.join("mod_b");

    let base_tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Base Zero"), make_tlk_entry("Base One")],
        lent: BTreeMap::new(),
    };
    let base_spells = make_two_da(
        &["label", "name", "cost"],
        &[
            ("0", &["EXISTING_POWER", "0", "10"]),
            ("1", &["SECOND_POWER", "1", "20"]),
        ],
    );
    let base_nwscript = b"\
void RecordPatchValues(int nSpellRow, int nStrRef, int nItemIdx);
";
    let base_ssf = Ssf {
        offset: 12,
        strrefs: vec![u32::MAX; 28],
    };
    let base_erf_npc = make_base_utc("orig_erf", "Original ERF", "Orig Comment");
    let base_mod_bytes = erf_write(
        ErfKind::Mod,
        &[("mod_npc".to_string(), ResType::UTC, base_erf_npc.write())],
    )
    .expect("build base .mod");

    // Module m01aa has ONLY .rim, _s.rim, and _dlg.erf on disk (NO m01aa.mod) to test RIM-seeded .mod!
    let m01aa_rim_npc = make_base_utc("orig_m01", "M01AA Rim NPC", "Rim Comment");
    let m01aa_rim_bytes = rim_write(&[
        ("m01aa".to_string(), ResType::ARE, b"ARE V3.2".to_vec()),
        ("m01aa_npc".to_string(), ResType::UTC, m01aa_rim_npc.write()),
    ])
    .expect("build m01aa.rim");
    let m01aa_s_rim_bytes = rim_write(&[(
        "s_item".to_string(),
        ResType::UTI,
        b"S_RIM_RESOURCE".to_vec(),
    )])
    .expect("build m01aa_s.rim");
    let m01aa_dlg_bytes = erf_write(
        ErfKind::Erf,
        &[(
            "m01aa_dlg".to_string(),
            ResType::DLG,
            b"DLG_ERF_RESOURCE".to_vec(),
        )],
    )
    .expect("build m01aa_dlg.erf");

    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("dialog.tlk", &base_tlk.write().expect("write base tlk")),
            ("override/spells.2da", &base_spells.write()),
            ("override/nwscript.nss", base_nwscript),
            ("override/keep_me.ncs", b"BASE_KEEP_ME"),
            ("override/existing_script.ncs", b"EXISTING_NCS"),
            ("override/base_sound.ssf", &base_ssf.write()),
            ("modules/danm13.mod", &base_mod_bytes),
            ("modules/m01aa.rim", &m01aa_rim_bytes),
            ("modules/m01aa_s.rim", &m01aa_s_rim_bytes),
            ("modules/m01aa_dlg.erf", &m01aa_dlg_bytes),
        ],
    );

    let mod_a_append = Tlk {
        language: 0,
        entries: vec![
            make_tlk_entry("Mod A Power Name"),
            make_tlk_entry("Mod A Power Desc"),
        ],
        lent: BTreeMap::new(),
    };
    let mod_a_extra_tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Extra Append Line")],
        lent: BTreeMap::new(),
    };
    let mod_a_replace_tlk = Tlk {
        language: 0,
        entries: vec![
            make_tlk_entry("Replaced Base Zero"),
            make_tlk_entry("Replaced Base One"),
        ],
        lent: BTreeMap::new(),
    };
    let mod_a_injected_utc = make_base_utc("injected", "Injected UTC", "Injected");
    let mod_a_hack_bin = vec![0x00u8; 12];
    // Mod-local 2DA copy that must win over base archives when absent from override/.
    let mod_a_local_2da = make_two_da(&["label", "val"], &[("0", &["LOCAL_ROW", "10"])]);

    let mod_a_changes = "\
[Settings]
LookupGameNumber=2
Required=Override\\spells.2da;Modules\\danm13.mod
PlaintextLog=1
SaveProcessedScripts=1

[TLKList]
StrRef0=0
StrRef1=1
AppendFile0=extra.tlk
ReplaceFile0=replace.tlk

[extra.tlk]
StrRef2=0

[replace.tlk]
0=0
Replace1=1

[InstallList]
install_folder0=Override
install_folder1=Modules\\danm13.mod

[install_folder0]
File0=keep_me.ncs
Replace0=mod_header.nss
File1=raw_asset.ncs
File2=hack_target.bin

[raw_asset.ncs]
!Filename=renamed_asset.ncs

[install_folder1]
File0=inj_npc.utc

[2DAList]
Table0=spells.2da
Table1=modlocal.2da

[spells.2da]
!ReplaceFile=0
AddRow0=spell_new
AddRow1=spell_excl
CopyRow0=spell_copy
ChangeRow0=spell_change
AddColumn0=spell_col

[spell_new]
ExclusiveColumn=label
label=MOD_A_POWER
name=StrRef0
cost=High()
RowLabel=High()
2DAMEMORY0=RowIndex
2DAMEMORY1=RowLabel
2DAMEMORY2=LabelIndex

[spell_excl]
ExclusiveColumn=label
label=EXISTING_POWER
cost=99
2DAMEMORY4=RowIndex

[spell_copy]
RowIndex=0
NewRowLabel=High()
label=COPIED_POWER
cost=High()
2DAMEMORY3=RowIndex

[spell_change]
RowLabel=3
cost=77

[spell_col]
ColumnLabel=modflag
DefaultValue=0
I0=1
L2=2DAMEMORY0
2DAMEMORY5=L2

[modlocal.2da]
AddRow0=local_add

[local_add]
label=MOD_LOCAL_SECOND
val=High()

[GFFList]
File0=mod_npc.utc
File1=m01aa_npc.utc

[mod_npc.utc]
!Destination=Modules\\danm13.mod
Tag=PATCHED_MOD_NPC
Comment=2DAMEMORY0
FirstName(strref)=StrRef0
FirstName(lang0)=Bastila
ClassList\\0\\Class=3
AddField0=npc_add_item
AddField1=npc_pos
AddField2=npc_strref

[npc_add_item]
!FieldPath=ItemList
FieldType=Struct
TypeId=0
2DAMEMORY6=ListIndex
AddField0=item_resref
AddField1=item_slot

[item_resref]
Label=InventoryRes
FieldType=ResRef
Value=Mod_Item_01

[item_slot]
Label=Repos_PosX
FieldType=Short
Value=2DAMEMORY0

[npc_pos]
!FieldPath=
Label=Position
FieldType=Position
Value=1.5 | 2.5 | 3.5

[npc_strref]
!FieldPath=
Label=DescRef
FieldType=StrRef
Value=StrRef1

[m01aa_npc.utc]
!Destination=Modules\\m01aa.mod
Tag=SEEDED_MOD_NPC

[CompileList]
File0=existing_script.nss
File1=mod_power.nss
File2=trig_enter.nss

[existing_script.nss]
!Destination=Override\\

[mod_power.nss]
!Destination=Override\\

[trig_enter.nss]
!SourceFile=mod_power.nss
!Destination=Modules\\danm13.mod

[HACKList]
File0=hack_target.bin

[hack_target.bin]
!Destination=Override\\
0x00=2DAMEMORY0
0x04=StrRef0
0x04=0x0000002A
0x08=StrRef2

[SSFList]
File0=base_sound.ssf

[base_sound.ssf]
!Destination=Override\\
Battlecry 1=StrRef0
Place mine=StrRef1
Stealth on=2DAMEMORY0
Search=StrRef2
Pick lock start=0
Pick lock fail=1
Pick lock done=StrRef0
Leave party=2DAMEMORY5
Rejoin party=StrRef1
Dead=-1
Poisoned=2DAMEMORY0
";

    let mod_header_nss = b"const int HEADER_BASE = 100;\n";
    let mod_power_nss = b"\
#include \"mod_header\"
void main() {
    RecordPatchValues(#2DAMEMORY0#, #StrRef0#, #2DAMEMORY6# + HEADER_BASE);
}
";
    let existing_script_nss = b"void main() {}\n";

    write_fixture_files(
        &mod_a_dir,
        &[
            ("tslpatchdata/changes.ini", mod_a_changes.as_bytes()),
            (
                "tslpatchdata/append.tlk",
                &mod_a_append.write().expect("write append"),
            ),
            (
                "tslpatchdata/extra.tlk",
                &mod_a_extra_tlk.write().expect("write extra"),
            ),
            (
                "tslpatchdata/replace.tlk",
                &mod_a_replace_tlk.write().expect("write replace"),
            ),
            ("tslpatchdata/modlocal.2da", &mod_a_local_2da.write()),
            ("tslpatchdata/keep_me.ncs", b"SHOULD_BE_SKIPPED"),
            ("tslpatchdata/mod_header.nss", mod_header_nss),
            ("tslpatchdata/raw_asset.ncs", b"RAW_ASSET"),
            ("tslpatchdata/hack_target.bin", &mod_a_hack_bin),
            ("tslpatchdata/inj_npc.utc", &mod_a_injected_utc.write()),
            ("tslpatchdata/mod_power.nss", mod_power_nss),
            ("tslpatchdata/existing_script.nss", existing_script_nss),
        ],
    );

    // Mod B chains after Mod A, appending another TLK entry and another 2DA row.
    let mod_b_append = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Mod B Followup")],
        lent: BTreeMap::new(),
    };
    let mod_b_changes = "\
[TLKList]
StrRef0=0

[2DAList]
Table0=spells.2da

[spells.2da]
AddRow0=b_spell

[b_spell]
label=MOD_B_POWER
name=StrRef0
2DAMEMORY0=RowIndex
";
    write_fixture_files(
        &mod_b_dir,
        &[
            ("tslpatchdata/changes.ini", mod_b_changes.as_bytes()),
            (
                "tslpatchdata/append.tlk",
                &mod_b_append.write().expect("write mod b append"),
            ),
        ],
    );

    let before_install = snapshot_digests(&install_dir);
    let before_mod_a = snapshot_digests(&mod_a_dir);
    let before_mod_b = snapshot_digests(&mod_b_dir);

    let index = DirIndex::build(&install_dir).expect("index install");
    let resolver = Resolver::base(Game::Kotor2, &index, TextureQuality::High).expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
        mount: None,
    };

    let output = run_mods(
        &world,
        &[
            ModStep {
                mod_root: &mod_a_dir,
                selector: None,
            },
            ModStep {
                mod_root: &mod_b_dir,
                selector: None,
            },
        ],
    )
    .expect("chained virtual patch execution succeeds");

    // Verify zero writes to base install and source mods.
    assert_eq!(snapshot_digests(&install_dir), before_install);
    assert_eq!(snapshot_digests(&mod_a_dir), before_mod_a);
    assert_eq!(snapshot_digests(&mod_b_dir), before_mod_b);

    // Verify skipped existing files (`!ReplaceFile=0` default in InstallList & CompileList).
    assert!(
        output
            .report
            .skipped_existing
            .iter()
            .any(|s| s == "override/keep_me.ncs"),
        "expected override/keep_me.ncs skip, got {:?}",
        output.report.skipped_existing
    );
    assert!(
        output
            .report
            .skipped_existing
            .iter()
            .any(|s| s == "override/existing_script.ncs"),
        "expected override/existing_script.ncs skip, got {:?}",
        output.report.skipped_existing
    );
    assert!(!output.files.contains_key("override/keep_me.ncs"));
    assert!(!output.files.contains_key("override/existing_script.ncs"));
    assert_eq!(
        output
            .files
            .get("override/renamed_asset.ncs")
            .map(Vec::as_slice),
        Some(b"RAW_ASSET".as_slice())
    );
    assert!(output.report.plaintext_log.is_some());
    assert!(output.report.processed_scripts.contains_key("mod_power"));

    // Verify TLK: 2 base + 2 append.tlk + 1 extra.tlk + 1 Mod B = 6 entries; 0 & 1 replaced in place.
    let patched_tlk =
        Tlk::parse(output.files.get("dialog.tlk").expect("virtual dialog.tlk")).expect("parse tlk");
    assert_eq!(patched_tlk.entries.len(), 6);
    assert_eq!(patched_tlk.text(0), Some(b"Replaced Base Zero".as_slice()));
    assert_eq!(patched_tlk.text(1), Some(b"Replaced Base One".as_slice()));
    assert_eq!(patched_tlk.text(2), Some(b"Mod A Power Name".as_slice()));
    assert_eq!(patched_tlk.text(3), Some(b"Mod A Power Desc".as_slice()));
    assert_eq!(patched_tlk.text(4), Some(b"Extra Append Line".as_slice()));
    assert_eq!(patched_tlk.text(5), Some(b"Mod B Followup".as_slice()));

    // Verify 2DA (`!ReplaceFile=0` STILL wrote mutated spells.2da!).
    let patched_2da = TwoDa::parse(
        output
            .files
            .get("override/spells.2da")
            .expect("virtual spells.2da"),
    )
    .expect("parse 2da");
    assert_eq!(patched_2da.cells.len(), 5);
    assert_eq!(patched_2da.text(0, "cost").as_deref(), Some("99")); // ExclusiveColumn reuse
    assert_eq!(patched_2da.text(0, "modflag").as_deref(), Some("1"));
    assert_eq!(patched_2da.text(2, "label").as_deref(), Some("MOD_A_POWER"));
    assert_eq!(patched_2da.text(2, "name").as_deref(), Some("2")); // StrRef0 = 2
    assert_eq!(patched_2da.text(2, "cost").as_deref(), Some("21")); // High() = max(10, 20) + 1 = 21
    assert_eq!(patched_2da.row_labels[2], b"2");
    assert_eq!(patched_2da.text(2, "modflag").as_deref(), Some("2")); // L2=2DAMEMORY0
    assert_eq!(
        patched_2da.text(3, "label").as_deref(),
        Some("COPIED_POWER")
    );
    assert_eq!(patched_2da.row_labels[3], b"3"); // NewRowLabel=High() = 3
    assert_eq!(patched_2da.text(3, "cost").as_deref(), Some("77")); // ChangeRow RowLabel=3
    assert_eq!(patched_2da.text(4, "label").as_deref(), Some("MOD_B_POWER"));
    assert_eq!(patched_2da.text(4, "name").as_deref(), Some("5")); // Mod B StrRef0 = 5

    // Verify mod-local 2DA loaded from tslpatchdata/
    let local_2da = TwoDa::parse(
        output
            .files
            .get("override/modlocal.2da")
            .expect("virtual modlocal.2da"),
    )
    .expect("parse modlocal.2da");
    assert_eq!(local_2da.cells.len(), 2);
    assert_eq!(local_2da.text(1, "val").as_deref(), Some("11"));

    // Verify ERF (.mod) copy-on-write injection + direct GFF + AddField + compiled script.
    let mod_bytes = output
        .files
        .get("modules/danm13.mod")
        .expect("virtual modules/danm13.mod");
    let parsed_mod = Erf::parse(mod_bytes).expect("parse virtual .mod");
    let find_erf_entry = |parsed: &Erf, raw: &[u8], name: &str, rt: ResType| -> Vec<u8> {
        let e = parsed
            .entries
            .iter()
            .find(|e| e.resref == name && e.restype == rt)
            .unwrap_or_else(|| panic!("missing {name}.{rt} in .mod"));
        raw[e.offset as usize..(e.offset + e.size) as usize].to_vec()
    };
    assert!(parsed_mod.entries.iter().any(|e| e.resref == "inj_npc"));
    assert!(parsed_mod.entries.iter().any(|e| e.resref == "trig_enter"));
    let patched_utc = Gff::parse(&find_erf_entry(
        &parsed_mod,
        mod_bytes,
        "mod_npc",
        ResType::UTC,
    ))
    .expect("parse mod_npc");
    assert_eq!(
        patched_utc.root.bytes("Tag"),
        Some(b"PATCHED_MOD_NPC".as_slice())
    );
    assert_eq!(patched_utc.root.bytes("Comment"), Some(b"2".as_slice()));
    let loc = patched_utc.root.locstring("FirstName").expect("FirstName");
    assert_eq!(loc.strref, 2);
    assert_eq!(
        loc.strings,
        vec![(0, b"Bastila".to_vec()), (2, b"AltName".to_vec())]
    );
    let class_list = patched_utc.root.list("ClassList");
    assert_eq!(class_list[0].int("Class"), Some(3));
    assert!(matches!(
        patched_utc.root.get("DescRef"),
        Some(GffValue::StrRef(3))
    ));
    assert_eq!(patched_utc.root.vector("Position"), Some([1.5, 2.5, 3.5]));
    let item_list = patched_utc.root.list("ItemList");
    assert_eq!(item_list.len(), 1);
    assert_eq!(
        item_list[0].resref("InventoryRes").as_deref(),
        Some("mod_item_01")
    );
    assert_eq!(item_list[0].int("Repos_PosX"), Some(2));

    // Verify RIM-seeded modules/m01aa.mod contains .rim, _s.rim, _dlg.erf + patched m01aa_npc.utc.
    let seeded_mod_bytes = output
        .files
        .get("modules/m01aa.mod")
        .expect("RIM-seeded modules/m01aa.mod");
    let seeded_mod = Erf::parse(seeded_mod_bytes).expect("parse seeded m01aa.mod");
    assert_eq!(seeded_mod.kind, ErfKind::Mod);
    assert_eq!(
        find_erf_entry(&seeded_mod, seeded_mod_bytes, "m01aa", ResType::ARE),
        b"ARE V3.2"
    );
    assert_eq!(
        find_erf_entry(&seeded_mod, seeded_mod_bytes, "s_item", ResType::UTI),
        b"S_RIM_RESOURCE"
    );
    assert_eq!(
        find_erf_entry(&seeded_mod, seeded_mod_bytes, "m01aa_dlg", ResType::DLG),
        b"DLG_ERF_RESOURCE"
    );
    let seeded_npc = Gff::parse(&find_erf_entry(
        &seeded_mod,
        seeded_mod_bytes,
        "m01aa_npc",
        ResType::UTC,
    ))
    .expect("parse seeded m01aa_npc");
    assert_eq!(
        seeded_npc.root.bytes("Tag"),
        Some(b"SEEDED_MOD_NPC".as_slice())
    );

    // Verify [CompileList] compiled script runs cleanly on script_ncs::vm with expanded tokens!
    #[derive(Default)]
    struct CaptureHost {
        calls: Vec<(String, ObjectId, Vec<Value>)>,
    }
    impl Host for CaptureHost {
        fn action(
            &mut self,
            routine: &Routine,
            caller: ObjectId,
            args: Vec<Value>,
        ) -> Result<Value, String> {
            self.calls.push((routine.name.clone(), caller, args));
            Ok(Value::Int(0))
        }
    }
    let ncs_bytes = output
        .files
        .get("override/mod_power.ncs")
        .expect("compiled override/mod_power.ncs");
    let ncs = Ncs::parse(ncs_bytes).expect("parse compiled ncs");
    let catalog = Arc::new(
        Catalog::parse(std::str::from_utf8(base_nwscript).expect("utf8")).expect("parse catalog"),
    );
    let routines = Routines::new(catalog);
    let mut host = CaptureHost::default();
    vm::run(&Program::new(ncs), &routines, ObjectId(9), &mut host).expect("vm run");
    assert_eq!(host.calls.len(), 1);
    assert_eq!(host.calls[0].0, "RecordPatchValues");
    // 2DAMEMORY0=2, StrRef0=2, 2DAMEMORY6=0 (ListIndex 0) + HEADER_BASE(100) = 100
    assert_eq!(
        host.calls[0].2,
        vec![Value::Int(2), Value::Int(2), Value::Int(100)]
    );

    // Verify [HACKList] 4-byte big-endian u32 writes with last-write-wins overlap.
    let hacked = output
        .files
        .get("override/hack_target.bin")
        .expect("hacked binary");
    assert_eq!(&hacked[0..4], &2u32.to_be_bytes());
    assert_eq!(&hacked[4..8], &42u32.to_be_bytes()); // last-write-wins over StrRef0
    assert_eq!(&hacked[8..12], &4u32.to_be_bytes()); // StrRef2 = 4

    // Verify [SSFList] real 28-slot soundset names.
    let patched_ssf = Ssf::parse(
        output
            .files
            .get("override/base_sound.ssf")
            .expect("patched ssf"),
    )
    .expect("parse ssf");
    assert_eq!(patched_ssf.strrefs.len(), 28);
    assert_eq!(patched_ssf.strrefs[0], 2); // Battlecry 1 = StrRef0
    assert_eq!(patched_ssf.strrefs[15], u32::MAX); // Dead = -1
    assert_eq!(patched_ssf.strrefs[18], 3); // Place mine = StrRef1
    assert_eq!(patched_ssf.strrefs[20], 2); // Stealth on = 2DAMEMORY0
    assert_eq!(patched_ssf.strrefs[21], 4); // Search = StrRef2
    assert_eq!(patched_ssf.strrefs[22], 0); // Pick lock start = 0
    assert_eq!(patched_ssf.strrefs[23], 1); // Pick lock fail = 1
    assert_eq!(patched_ssf.strrefs[24], 2); // Pick lock done = StrRef0
    assert_eq!(patched_ssf.strrefs[25], 2); // Leave party = 2DAMEMORY5
    assert_eq!(patched_ssf.strrefs[26], 3); // Rejoin party = StrRef1
    assert_eq!(patched_ssf.strrefs[27], 2); // Poisoned = 2DAMEMORY0

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn hack_list_rejects_out_of_bounds_and_allows_overlap() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("hack_safety");
    let install_dir = root.join("install");
    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("override/target.bin", &[0u8; 8]),
        ],
    );
    let index = DirIndex::build(&install_dir).expect("index");
    let resolver = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
        mount: None,
    };

    let oob_mod = root.join("oob_mod");
    write_fixture_files(
        &oob_mod,
        &[(
            "tslpatchdata/changes.ini",
            b"[HACKList]\nFile0=target.bin\n[target.bin]\n0x06=1\n",
        )],
    );
    let err = run_mod(&world, &oob_mod, None).expect_err("OOB write must fail");
    assert!(matches!(
        err,
        PatchError::HackOutOfBounds {
            offset: 6,
            len: 4,
            file_len: 8,
            ..
        }
    ));

    let overlap_mod = root.join("overlap_mod");
    write_fixture_files(
        &overlap_mod,
        &[(
            "tslpatchdata/changes.ini",
            b"[HACKList]\nFile0=target.bin\n[target.bin]\n0x02=1\n0x04=0x11223344\n",
        )],
    );
    let out = run_mod(&world, &overlap_mod, None).expect("overlapping write uses last-write-wins");
    let hacked = out.files.get("override/target.bin").expect("hacked bin");
    assert_eq!(&hacked[2..4], &[0x00, 0x00]);
    assert_eq!(&hacked[4..8], &0x1122_3344u32.to_be_bytes());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn store_cache_manifest_collision_extra_files_and_invalidation() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("cache");
    let install_dir = root.join("install");
    let mod_dir = root.join("mod");
    let store_dir = root.join("store");

    let base_tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Stock")],
        lent: BTreeMap::new(),
    };
    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("dialog.tlk", &base_tlk.write().expect("write base tlk")),
            (
                "override/base.2da",
                &make_two_da(&["label"], &[("0", &["STOCK"])]).write(),
            ),
            ("lips/test.mod", b"LIP_V1"),
            ("streamwaves/test_line.wav", b"WAVE_V1"),
        ],
    );
    // Mod installs both `manifest.txt` into root `.` and `override/extra.txt`.
    write_fixture_files(
        &mod_dir,
        &[
            (
                "tslpatchdata/changes.ini",
                b"[Settings]\nPlaintextLog=1\n\
                [InstallList]\ninstall_folder0=.\ninstall_folder1=Override\n\
                [install_folder0]\nFile0=manifest.txt\n\
                [install_folder1]\nFile0=extra.txt\n",
            ),
            ("tslpatchdata/manifest.txt", b"MOD_MANIFEST_PAYLOAD"),
            ("tslpatchdata/extra.txt", b"VERSION_1"),
        ],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "PatchTest".to_string(),
        game: Game::Kotor2,
        layers: vec![ProfileLayer {
            name: "install".to_string(),
            kind: LayerKind::Install,
            path: None,
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let mount = ProfileMount::stage(profile, None, &install_dir, None).expect("stage mount");
    let index = DirIndex::build(&install_dir).expect("index");
    let resolver = Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount)
        .expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
        mount: Some(&mount),
    };
    let store = Store::at(&store_dir);
    let steps = [ModStep {
        mod_root: &mod_dir,
        selector: None,
    }];

    // Cold miss: mod's `manifest.txt` is preserved verbatim inside `first.dir`, and `meta.json` sits outside `first.dir`.
    let first = materialize_cached(&store, &world, &steps).expect("cold run");
    assert!(!first.cache_hit);
    assert_eq!(
        fs::read(first.dir.join("manifest.txt")).expect("read mod manifest.txt"),
        b"MOD_MANIFEST_PAYLOAD"
    );
    assert!(
        first
            .dir
            .parent()
            .expect("entry dir")
            .join("meta.json")
            .is_file()
    );
    assert_eq!(
        fs::read(first.dir.join("override/extra.txt")).expect("read cached file"),
        b"VERSION_1"
    );

    // Warm hit returns exact same PatchReport!
    let second = materialize_cached(&store, &world, &steps).expect("warm run");
    assert!(second.cache_hit);
    assert_eq!(second.digest, first.digest);
    assert_eq!(second.dir, first.dir);
    assert_eq!(second.report, first.report);

    // Unexpected extra file in cached overlay dir triggers clean rebuild.
    fs::write(first.dir.join("stale_leftover.txt"), b"EXTRA").expect("write extra file");
    let cleaned = materialize_cached(&store, &world, &steps).expect("rebuild after extra file");
    assert!(!cleaned.cache_hit);
    assert!(!cleaned.dir.join("stale_leftover.txt").exists());

    // Corrupting a cached output triggers automatic re-materialization.
    fs::write(first.dir.join("override/extra.txt"), b"CORRUPTED").expect("corrupt file");
    let repaired = materialize_cached(&store, &world, &steps).expect("repair run");
    assert!(!repaired.cache_hit);
    assert_eq!(
        fs::read(repaired.dir.join("override/extra.txt")).expect("read repaired file"),
        b"VERSION_1"
    );

    // Modifying `lips/` or `streamwaves/` invalidates the cache key.
    fs::write(install_dir.join("lips/test.mod"), b"LIP_V2").expect("mutate lips");
    let index_lips = DirIndex::build(&install_dir).expect("reindex lips");
    let resolver_lips =
        Resolver::base_with_profile(Game::Kotor2, &index_lips, TextureQuality::High, &mount)
            .expect("resolver");
    let world_lips = BaseWorld {
        index: &index_lips,
        resolver: &resolver_lips,
        mount: Some(&mount),
    };
    let lips_invalidated = materialize_cached(&store, &world_lips, &steps).expect("lips miss");
    assert!(!lips_invalidated.cache_hit);
    assert_ne!(lips_invalidated.digest, first.digest);

    fs::write(install_dir.join("streamwaves/test_line.wav"), b"WAVE_V2").expect("mutate stream");
    let index_stream = DirIndex::build(&install_dir).expect("reindex stream");
    let resolver_stream =
        Resolver::base_with_profile(Game::Kotor2, &index_stream, TextureQuality::High, &mount)
            .expect("resolver");
    let world_stream = BaseWorld {
        index: &index_stream,
        resolver: &resolver_stream,
        mount: Some(&mount),
    };
    let stream_invalidated =
        materialize_cached(&store, &world_stream, &steps).expect("stream miss");
    assert!(!stream_invalidated.cache_hit);
    assert_ne!(stream_invalidated.digest, lips_invalidated.digest);

    // Modifying mod input invalidates cache key and produces a new directory.
    fs::write(mod_dir.join("tslpatchdata/extra.txt"), b"VERSION_2").expect("mutate mod");
    let invalidated = materialize_cached(&store, &world_stream, &steps).expect("invalidated run");
    assert!(!invalidated.cache_hit);
    assert_ne!(invalidated.digest, stream_invalidated.digest);
    assert_eq!(
        fs::read(invalidated.dir.join("override/extra.txt")).expect("read updated file"),
        b"VERSION_2"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parity_compare_overlays_and_damaged_archive_bounds() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("parity");
    let dir_a = root.join("overlay_a");
    let dir_b = root.join("overlay_b");

    let gff_a = Gff {
        file_type: *b"UTC ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(b"hero".to_vec()),
                },
                GffField {
                    label: b"HitPoints".to_vec(),
                    value: GffValue::Short(42),
                },
            ],
        },
    };
    let gff_b = Gff {
        file_type: *b"UTC ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"HitPoints".to_vec(),
                    value: GffValue::Short(42),
                },
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(b"hero".to_vec()),
                },
            ],
        },
    };
    let two_da_a = make_two_da(&["label", "val"], &[("0", &["ROW_A", "****"])]);
    let mut two_da_b = make_two_da(&["LABEL", "Val"], &[("0", &["ROW_A", ""])]);
    two_da_b.column_separator = 0;

    let erf_a = erf_write(
        ErfKind::Mod,
        &[
            ("first".to_string(), ResType::UTC, gff_a.write()),
            ("second".to_string(), ResType::TWO_DA, two_da_a.write()),
        ],
    )
    .expect("erf a");
    let erf_b = erf_write(
        ErfKind::Mod,
        &[
            ("second".to_string(), ResType::TWO_DA, two_da_b.write()),
            ("first".to_string(), ResType::UTC, gff_b.write()),
        ],
    )
    .expect("erf b");

    let tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Hello")],
        lent: BTreeMap::new(),
    };
    let ssf = Ssf {
        offset: 12,
        strrefs: vec![u32::MAX; 28],
    };

    write_fixture_files(
        &dir_a,
        &[
            ("manifest.txt", b"ignored-in-overlay-comparison"),
            ("dialog.tlk", &tlk.write().expect("write tlk")),
            ("override/test.2da", &two_da_a.write()),
            ("override/test.utc", &gff_a.write()),
            ("override/test.ssf", &ssf.write()),
            ("modules/mod.mod", &erf_a),
        ],
    );
    write_fixture_files(
        &dir_b,
        &[
            ("dialog.tlk", &tlk.write().expect("write tlk")),
            ("override/test.2da", &two_da_b.write()),
            ("override/test.utc", &gff_b.write()),
            ("override/test.ssf", &ssf.write()),
            ("modules/mod.mod", &erf_b),
        ],
    );

    let report = compare_overlays(&dir_a, &dir_b).expect("compare identical semantics");
    assert!(
        report.is_equivalent,
        "expected semantic equivalence, got diffs: {:?}",
        report.differences
    );
    assert_eq!(report.files_checked, 5);

    // Flip one GFF field in dir_b and verify parity flags the exact file.
    let gff_changed = Gff {
        file_type: *b"UTC ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"HitPoints".to_vec(),
                    value: GffValue::Short(99),
                },
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(b"hero".to_vec()),
                },
            ],
        },
    };
    fs::write(dir_b.join("override/test.utc"), gff_changed.write()).expect("write modified utc");

    let diff_report = compare_overlays(&dir_a, &dir_b).expect("compare with diff");
    assert!(!diff_report.is_equivalent);
    assert_eq!(diff_report.differences.len(), 1);
    assert_eq!(diff_report.differences[0].path, "override/test.utc");
    assert!(diff_report.differences[0].detail.contains("HitPoints"));

    // Damaged ERF / RIM with an entry offset past the end of the file must return a clean diff, never panic.
    let mut bad_erf = erf_write(
        ErfKind::Mod,
        &[("x".to_string(), ResType::UTC, vec![1, 2, 3])],
    )
    .expect("build valid erf");
    // Truncate payload bytes after header/key/resource tables so entry offset is out of bounds.
    bad_erf.truncate(bad_erf.len() - 2);
    let diff = compare_payload(Some(ResType::MOD), &bad_erf, &erf_a)
        .expect("damaged ERF returns diff string");
    assert!(
        diff.contains("out of bounds"),
        "expected out of bounds diff, got: {diff}"
    );

    let mut bad_rim =
        rim_write(&[("x".to_string(), ResType::UTC, vec![1, 2, 3])]).expect("build valid rim");
    bad_rim.truncate(bad_rim.len() - 2);
    let valid_rim =
        rim_write(&[("x".to_string(), ResType::UTC, vec![1, 2, 3])]).expect("valid rim");
    let diff = compare_payload(Some(ResType::RIM), &bad_rim, &valid_rim)
        .expect("damaged RIM returns diff string");
    assert!(
        diff.contains("out of bounds"),
        "expected out of bounds diff, got: {diff}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn negative_and_utf8_safety_regressions() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("regressions");
    let install_dir = root.join("install");
    let base_spells = make_two_da(&["label", "desc"], &[("0", &["ROW_ZERO", "orig"])]);
    let base_utc = make_base_utc("hero", "Hero", "Orig");

    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("override/nwscript.nss", b"void main();\n"),
            ("override/spells.2da", &base_spells.write()),
            ("override/hero.utc", &base_utc.write()),
        ],
    );

    let index = DirIndex::build(&install_dir).expect("index");
    let resolver = Resolver::base(Game::Kotor2, &index, TextureQuality::High).expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
        mount: None,
    };

    // 1. Windows `C:` path escape rejection in `!Destination` and `!Filename`.
    for ini_text in [
        "[InstallList]\ninstall_folder0=C:\\Windows\\System32\n[install_folder0]\nFile0=f.txt\n",
        "[InstallList]\ninstall_folder0=Override\n[install_folder0]\nFile0=f.txt\n[f.txt]\n!Filename=c:evil.bat\n",
    ] {
        let m = root.join("win_escape");
        let _ = fs::remove_dir_all(&m);
        write_fixture_files(
            &m,
            &[
                ("tslpatchdata/changes.ini", ini_text.as_bytes()),
                ("tslpatchdata/f.txt", b"payload"),
            ],
        );
        let err = run_mod(&world, &m, None).expect_err("Windows drive path must fail");
        assert!(matches!(err, PatchError::InvalidPath(_)), "got {err:?}");
    }

    // 2. Self-including GFF cycle rejection (no stack overflow).
    let cycle_mod = root.join("gff_cycle");
    write_fixture_files(
        &cycle_mod,
        &[(
            "tslpatchdata/changes.ini",
            b"[GFFList]\nFile0=hero.utc\n[hero.utc]\nAddField0=self_cycle\n\
            [self_cycle]\nLabel=Sub\nFieldType=Struct\nAddField0=self_cycle\n",
        )],
    );
    let err = run_mod(&world, &cycle_mod, None).expect_err("GFF cycle must fail cleanly");
    assert!(
        matches!(err, PatchError::InvalidGffField { .. }),
        "got {err:?}"
    );

    // 3. Accented multi-byte UTF-8 (`Kraftüberlagerung` in 2DA cell + `xé123.nss` in CompileList).
    let utf8_mod = root.join("utf8_mod");
    write_fixture_files(
        &utf8_mod,
        &[
            (
                "tslpatchdata/changes.ini",
                "[2DAList]\nTable0=spells.2da\n[spells.2da]\nAddRow0=u_row\n\
                [u_row]\nlabel=KRAFT\ndesc=Kraftüberlagerung\n\
                [CompileList]\nFile0=xé123.nss\n"
                    .as_bytes(),
            ),
            ("tslpatchdata/xé123.nss", b"void main() {}\n"),
        ],
    );
    let out = run_mod(&world, &utf8_mod, None).expect("UTF-8 2DA cell and .nss name must work");
    let patched_2da = TwoDa::parse(out.files.get("override/spells.2da").expect("2da")).unwrap();
    let desc_col = patched_2da.column("desc").expect("desc column");
    assert_eq!(
        fmt_odyssey::text::code_page(patched_2da.get(1, desc_col).expect("desc cell")),
        "Kraftüberlagerung"
    );
    assert!(out.files.contains_key("override/xé123.ncs"));

    // 4. LookupGameNumber mismatch (`1` = K1 on a K2/TSL install).
    let game_mod = root.join("game_mismatch");
    write_fixture_files(
        &game_mod,
        &[(
            "tslpatchdata/changes.ini",
            b"[Settings]\nLookupGameNumber=1\n",
        )],
    );
    let err = run_mod(&world, &game_mod, None).expect_err("LookupGameNumber mismatch must fail");
    assert!(
        matches!(
            err,
            PatchError::GameMismatch {
                expected: Game::Kotor1,
                actual: Game::Kotor2
            }
        ),
        "got {err:?}"
    );

    // 5. Missing TLK file referenced by StrRef / ReplaceFile fails cleanly (no panic).
    let bad_tlk_mod = root.join("bad_tlk");
    write_fixture_files(
        &bad_tlk_mod,
        &[(
            "tslpatchdata/changes.ini",
            b"[TLKList]\nReplaceFile0=missing.tlk\n[missing.tlk]\n0=0\n",
        )],
    );
    let err = run_mod(&world, &bad_tlk_mod, None).expect_err("missing TLK must fail cleanly");
    assert!(matches!(err, PatchError::MissingModFile(_)), "got {err:?}");

    // 6. An include file in [CompileList] is skipped, as nwnnsscomp and
    // HoloPatcher skip it. Spice of Life lists its include file this way.
    let include_mod = root.join("compile_include");
    write_fixture_files(
        &include_mod,
        &[
            (
                "tslpatchdata/changes.ini",
                b"[CompileList]\nReplace0=inc_spice.nss\nReplace1=use_spice.nss\n",
            ),
            (
                "tslpatchdata/inc_spice.nss",
                b"int SpiceDose() { return 3; }\n",
            ),
            (
                "tslpatchdata/use_spice.nss",
                b"#include \"inc_spice\"\nvoid main() { int dose = SpiceDose(); }\n",
            ),
        ],
    );
    let out = run_mod(&world, &include_mod, None).expect("an include file must not fail the mod");
    assert!(out.files.contains_key("override/use_spice.ncs"));
    assert!(!out.files.contains_key("override/inc_spice.ncs"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gff_add_field_path_and_empty_resref() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("gff_path_empty_resref");
    let install_dir = root.join("install");
    write_fixture_files(&install_dir, &[("chitin.key", &empty_chitin_key())]);
    let index = DirIndex::build(&install_dir).expect("index");
    let resolver = Resolver::base(Game::Kotor2, &index, TextureQuality::High).expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
        mount: None,
    };
    let mod_dir = root.join("mod_path");
    let gff = Gff {
        file_type: *b"DLG ",
        root: GffStruct {
            id: 0xFFFF_FFFF,
            fields: vec![
                GffField {
                    label: b"EntryList".to_vec(),
                    value: GffValue::List(Vec::new()),
                },
                GffField {
                    label: b"EndConversation".to_vec(),
                    value: GffValue::ResRef(b"old_script".to_vec()),
                },
            ],
        },
    };
    let gff_bytes = gff.write();
    let ini = br#"[Settings]
FileExists=1
LookupGameNumber=2

[GFFList]
File0=test_path.dlg

[test_path.dlg]
!Destination=Override
!ReplaceFile=1
EndConversation=
AddField0=add_entry

[add_entry]
FieldType=Struct
Path=EntryList
TypeId=0
AddField0=child_resref

[child_resref]
FieldType=ResRef
Path=EntryList
Label=VO_ResRef
Value=
"#;
    write_fixture_files(
        &mod_dir,
        &[
            ("tslpatchdata/changes.ini", ini),
            ("tslpatchdata/test_path.dlg", &gff_bytes),
        ],
    );
    let out = run_mod(&world, &mod_dir, None).expect("Path= and empty ResRef patch succeeds");
    let patched = Gff::parse(
        out.files
            .get("override/test_path.dlg")
            .expect("patched dlg present"),
    )
    .expect("patched dlg parses");
    let end_conv = patched
        .root
        .fields
        .iter()
        .find(|f| f.label == b"EndConversation")
        .expect("EndConversation field");
    assert_eq!(end_conv.value, GffValue::ResRef(Vec::new()));
    let entry_list = patched
        .root
        .fields
        .iter()
        .find(|f| f.label == b"EntryList")
        .expect("EntryList field");
    let GffValue::List(items) = &entry_list.value else {
        panic!("expected EntryList");
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].fields.len(), 1);
    assert_eq!(items[0].fields[0].label, b"VO_ResRef");
    assert_eq!(items[0].fields[0].value, GffValue::ResRef(Vec::new()));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ssf_list_accepts_all_tslpatcher_slot_keys_including_death() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("ssf_all_slots");
    let install_dir = root.join("install");
    let base_tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("base")],
        lent: BTreeMap::new(),
    };
    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("dialog.tlk", &base_tlk.write().expect("write base tlk")),
        ],
    );
    let index = DirIndex::build(&install_dir).expect("index");
    let resolver = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
        mount: None,
    };

    let mod_dir = root.join("mod");
    let append_tlk = Tlk {
        language: 0,
        entries: vec![
            TlkEntry {
                flags: 2,
                sound: "n_trando_bat1".into(),
                volume_variance: 0,
                pitch_variance: 0,
                text: Vec::new(),
                sound_length: 0,
            },
            TlkEntry {
                flags: 2,
                sound: "n_trando_dead".into(),
                volume_variance: 0,
                pitch_variance: 0,
                text: Vec::new(),
                sound_length: 0,
            },
        ],
        lent: BTreeMap::new(),
    };
    let seed_ssf = Ssf {
        offset: 12,
        strrefs: vec![u32::MAX; 28],
    };
    let ini = br#"[Settings]
FileExists=1
LookupGameNumber=1

[TLKList]
StrRef0=0
StrRef1=1

[SSFList]
Replace0=n_trandoshan.ssf

[n_trandoshan.ssf]
Battlecry 1=StrRef0
Battlecry 2=102
Battlecry 3=103
Battlecry 4=104
Battlecry 5=105
Battlecry 6=106
Selected 1=107
Selected 2=108
Selected 3=109
Attack 1=110
Attack 2=111
Attack 3=112
Pain 1=113
Pain 2=114
Low health=115
Death=StrRef1
Critical hit=117
Target immune=118
Place mine=119
Disarm mine=120
Stealth on=121
Search=122
Pick lock start=123
Pick lock fail=124
Pick lock done=125
Leave party=126
Rejoin party=127
Poisoned=128
"#;
    write_fixture_files(
        &mod_dir,
        &[
            ("tslpatchdata/changes.ini", ini),
            (
                "tslpatchdata/append.tlk",
                &append_tlk.write().expect("write append tlk"),
            ),
            ("tslpatchdata/n_trandoshan.ssf", &seed_ssf.write()),
        ],
    );

    let out = run_mod(&world, &mod_dir, None).expect("all 28 TSLPatcher SSF keys succeed");
    let patched = Ssf::parse(
        out.files
            .get("override/n_trandoshan.ssf")
            .expect("patched ssf present"),
    )
    .expect("patched ssf parses");
    assert_eq!(patched.strrefs.len(), 28);
    assert_eq!(patched.strrefs[0], 1); // Battlecry 1 = StrRef0
    assert_eq!(patched.strrefs[15], 2); // Death = StrRef1
    for slot in 1..28 {
        if slot == 15 {
            continue;
        }
        assert_eq!(patched.strrefs[slot], 101 + slot as u32, "slot {slot}");
    }

    // Unknown SSF slot names still fail with InvalidDirectiveValue.
    let bad_dir = root.join("mod_bad");
    let bad_ini = br#"[Settings]
FileExists=1
LookupGameNumber=1

[SSFList]
File0=bad.ssf

[bad.ssf]
Not a slot=1
"#;
    write_fixture_files(&bad_dir, &[("tslpatchdata/changes.ini", bad_ini)]);
    let err = run_mod(&world, &bad_dir, None).expect_err("unknown SSF slot rejected");
    assert!(
        matches!(
            err,
            PatchError::InvalidDirectiveValue { ref key, .. } if key == "Not a slot"
        ),
        "unexpected error: {err:?}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gff_nested_lists_list_index_and_unprefixed_directives() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("gff_nested_unprefixed");
    let install_dir = root.join("install");
    let mod_dir = root.join("mod");
    let store_dir = root.join("store");

    let base_gff = Gff {
        file_type: *b"DLG ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![GffField {
                label: b"Tag".to_vec(),
                value: GffValue::String(b"base".to_vec()),
            }],
        },
    };
    let base_2da = make_two_da(&["label", "val"], &[("0", &["ZERO", "0"])]);
    let base_ssf = Ssf {
        offset: 12,
        strrefs: vec![u32::MAX; 28],
    };
    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("override/target.dlg", &base_gff.write()),
            ("override/test.2da", &base_2da.write()),
            ("override/test.ssf", &base_ssf.write()),
            ("override/hack.bin", &[0u8; 8]),
            ("override/nwscript.nss", b""),
        ],
    );

    let ini = br#"[Settings]
FileExists=1

[InstallList]
DefaultDestination=Override\
install_folder0=Override\

[install_folder0]
File0=plain.txt
Replace0=rep.txt

[plain.txt]
Destination=Override\
Filename=renamed_plain.txt
ReplaceFile=1

[2DAList]
DefaultDestination=Override\
Table0=test.2da

[test.2da]
Destination=Override\
ReplaceFile=0
AddRow0=row_add

[row_add]
ExclusiveColumn=label
label=ONE
val=1

[GFFList]
DefaultDestination=Override\
File0=target.dlg

[target.dlg]
Destination=Override\
ReplaceFile=0
AddField0=outer_list
AddField1=second_outer_slash
AddField2=second_outer_paren
AddField3=neg_type_struct

[outer_list]
FieldType=List
Label=OuterList
AddField0=outer_item_0
AddField1=outer_item_1

[outer_item_0]
FieldType=Struct
TypeId=ListIndex
2DAMEMORY0=ListIndex
AddField0=mid_list

[outer_item_1]
FieldType=Struct
TypeId=ListIndex
2DAMEMORY1=ListIndex
AddField0=item_1_label

[item_1_label]
FieldType=CExoString
Label=Name
Value=second

[mid_list]
FieldType=List
Label=MidList
AddField0=mid_item

[mid_item]
FieldType=Struct
TypeId=ListIndex
AddField0=leaf_list

[leaf_list]
FieldType=List
Label=LeafList
AddField0=leaf_item

[leaf_item]
FieldType=Struct
TypeId=ListIndex
AddField0=leaf_val

[leaf_val]
FieldType=INT
Label=DeepValue
Value=42

[second_outer_slash]
Path=OuterList\2DAMEMORY0
FieldType=CExoString
Label=ByPathSlash
Value=slash_ok

[second_outer_paren]
Path=OuterList(2DAMEMORY1)
FieldType=CExoString
Label=ByPathParen
Value=paren_ok

[neg_type_struct]
FieldType=Struct
Label=NegStruct
TypeId=-1

[CompileList]
DefaultDestination=Override\
File0=hello.nss

[hello.nss]
SourceFile=hello.nss
SaveName=hello_out.ncs
ReplaceFile=1

[HACKList]
DefaultDestination=Override\
File0=hack.bin

[hack.bin]
Destination=Override\
ReplaceFile=0
0x00=0x01020304

[SSFList]
DefaultDestination=Override\
File0=test.ssf

[test.ssf]
Destination=Override\
ReplaceFile=0
Battlecry 1=77
"#;
    write_fixture_files(
        &mod_dir,
        &[
            ("tslpatchdata/changes.ini", ini),
            ("tslpatchdata/plain.txt", b"PLAIN"),
            ("tslpatchdata/rep.txt", b"REPLACED"),
            ("tslpatchdata/hello.nss", b"void main() {}"),
        ],
    );

    let index = DirIndex::build(&install_dir).expect("index");
    let resolver = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
        mount: None,
    };

    let out = run_mod(&world, &mod_dir, None).expect("nested GFF lists and unprefixed keys pass");
    assert_eq!(
        out.files
            .get("override/renamed_plain.txt")
            .map(Vec::as_slice),
        Some(b"PLAIN".as_slice())
    );
    assert_eq!(
        out.files.get("override/rep.txt").map(Vec::as_slice),
        Some(b"REPLACED".as_slice())
    );
    assert!(out.files.contains_key("override/hello_out.ncs"));
    assert_eq!(
        &out.files.get("override/hack.bin").expect("hack.bin")[0..4],
        &0x0102_0304u32.to_be_bytes()
    );
    let patched_ssf =
        Ssf::parse(out.files.get("override/test.ssf").expect("patched ssf")).expect("parse ssf");
    assert_eq!(patched_ssf.strrefs[0], 77);

    let patched_gff =
        Gff::parse(out.files.get("override/target.dlg").expect("patched dlg")).expect("parse dlg");
    let outer = match &patched_gff
        .root
        .fields
        .iter()
        .find(|f| f.label == b"OuterList")
        .expect("OuterList present")
        .value
    {
        GffValue::List(items) => items,
        other => panic!("expected OuterList to be List, got {other:?}"),
    };
    assert_eq!(outer.len(), 2);
    assert_eq!(outer[0].id, 0);
    assert_eq!(outer[1].id, 1);
    let slash = outer[0]
        .fields
        .iter()
        .find(|f| f.label == b"ByPathSlash")
        .expect("2DAMEMORY backslash path edited outer[0]");
    assert_eq!(slash.value, GffValue::String(b"slash_ok".to_vec()));
    let paren = outer[1]
        .fields
        .iter()
        .find(|f| f.label == b"ByPathParen")
        .expect("2DAMEMORY paren path edited outer[1]");
    assert_eq!(paren.value, GffValue::String(b"paren_ok".to_vec()));
    let mid = match &outer[0]
        .fields
        .iter()
        .find(|f| f.label == b"MidList")
        .expect("MidList present")
        .value
    {
        GffValue::List(items) => items,
        other => panic!("expected MidList to be List, got {other:?}"),
    };
    assert_eq!(mid.len(), 1);
    assert_eq!(mid[0].id, 0);
    let leaf = match &mid[0]
        .fields
        .iter()
        .find(|f| f.label == b"LeafList")
        .expect("LeafList present")
        .value
    {
        GffValue::List(items) => items,
        other => panic!("expected LeafList to be List, got {other:?}"),
    };
    assert_eq!(leaf.len(), 1);
    assert_eq!(leaf[0].id, 0);
    let deep = leaf[0]
        .fields
        .iter()
        .find(|f| f.label == b"DeepValue")
        .expect("DeepValue present");
    assert_eq!(deep.value, GffValue::Int(42));
    let neg = match &patched_gff
        .root
        .fields
        .iter()
        .find(|f| f.label == b"NegStruct")
        .expect("NegStruct present")
        .value
    {
        GffValue::Struct(st) => st,
        other => panic!("expected NegStruct to be Struct, got {other:?}"),
    };
    assert_eq!(neg.id, u32::MAX);

    // TypeId=ListIndex outside a list must fail.
    let bad_dir = root.join("bad_listindex");
    write_fixture_files(
        &bad_dir,
        &[(
            "tslpatchdata/changes.ini",
            b"[Settings]\nFileExists=1\n[GFFList]\nFile0=target.dlg\n\
              [target.dlg]\nAddField0=bad_struct\n\
              [bad_struct]\nFieldType=Struct\nLabel=Bad\nTypeId=ListIndex\n",
        )],
    );
    let err = run_mod(&world, &bad_dir, None).expect_err("ListIndex outside list must fail");
    assert!(
        matches!(err, PatchError::InvalidGffField { .. }),
        "got {err:?}"
    );

    // Stale `kjk-vpatch-meta-v3` entry must be rebuilt on `materialize_cached`.
    let store = Store::at(&store_dir);
    let steps = [ModStep {
        mod_root: &mod_dir,
        selector: None,
    }];
    let first = materialize_cached(&store, &world, &steps).expect("cold patch");
    assert!(!first.cache_hit);
    let meta_path = first.dir.parent().expect("entry dir").join("meta.json");
    let meta_text = fs::read_to_string(&meta_path).expect("read meta.json");
    let stale_meta = meta_text.replace("kjk-vpatch-meta-v4", "kjk-vpatch-meta-v3");
    assert_ne!(stale_meta, meta_text);
    fs::write(&meta_path, stale_meta).expect("write stale meta.json");
    let rebuilt = materialize_cached(&store, &world, &steps).expect("rebuild stale meta");
    assert!(!rebuilt.cache_hit);

    let _ = fs::remove_dir_all(&root);
}
