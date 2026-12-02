use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::erf::{Erf, ErfKind, write as erf_write};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::ncs::Ncs;
use fmt_odyssey::rim::{Rim, write as rim_write};
use fmt_odyssey::ssf::Ssf;
use fmt_odyssey::tlk::{TEXT_PRESENT, Tlk, TlkEntry};
use fmt_odyssey::twoda::TwoDa;
use patcher::{
    BaseWorld, IniDoc, ModStep, NamespaceSelector, PatchError, TokenEnv, compare_overlays,
    discover_namespaces, materialize_cached, run_mod, run_mods,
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

fn make_base_utc(tag: &str, name: &str) -> Gff {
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
                    label: b"FirstName".to_vec(),
                    value: GffValue::LocString(LocString {
                        strref: 0,
                        strings: vec![(0, name.as_bytes().to_vec()), (2, b"AltName".to_vec())],
                    }),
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

    let err = env
        .expand_str("value=#StrRef99#")
        .expect_err("unbound token fails");
    assert!(matches!(err, PatchError::UndefinedToken(_)));
}

#[test]
fn namespaces_multi_option_selection_and_errors() {
    let root = make_temp_root("namespaces");
    let mod_dir = root.join("multi_mod");
    let install_dir = root.join("install");
    write_fixture_files(&install_dir, &[("chitin.key", &empty_chitin_key())]);

    write_fixture_files(
        &mod_dir,
        &[
            (
                "tslpatchdata/namespaces.ini",
                b"[Namespaces]\r\n\
                Namespace1=Standard Install\r\n\
                Namespace2=Hardcore Variant\r\n\
                \r\n\
                [Namespace1]\r\n\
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
    assert_eq!(options[0].name, "Standard");
    assert_eq!(options[1].name, "Hardcore");

    let index = DirIndex::build(&install_dir).expect("build install index");
    let resolver = Resolver::base(Game::Kotor2, &index, TextureQuality::High).expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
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

    // Selecting by name (or alias / index) selects the right DataPath & IniName.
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

    // Path traversal (`..`) in DataPath must be rejected.
    let bad_mod = root.join("bad_path_mod");
    write_fixture_files(
        &bad_mod,
        &[(
            "tslpatchdata/namespaces.ini",
            b"[Namespaces]\nNamespace1=Bad\n[Namespace1]\nDataPath=..\\escape\n",
        )],
    );
    let err = discover_namespaces(&bad_mod).expect_err(".. in DataPath must fail");
    assert!(matches!(err, PatchError::InvalidPath(_)));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn end_to_end_virtual_patch_chain_and_read_only_install() {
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
void RecordPatchValues(int nSpellRow, int nStrRef, int nLinkVal);
";
    let base_ssf = Ssf {
        offset: 12,
        strrefs: vec![u32::MAX; 28],
    };
    let base_erf_npc = make_base_utc("orig_erf", "Original ERF");
    let base_mod_bytes = erf_write(
        ErfKind::Mod,
        &[("mod_npc".to_string(), ResType::UTC, base_erf_npc.write())],
    )
    .expect("build base .mod");
    let base_rim_npc = make_base_utc("orig_rim", "Original RIM");
    let base_rim_bytes = rim_write(&[
        ("m01aa".to_string(), ResType::ARE, b"ARE V3.2".to_vec()),
        ("rim_npc".to_string(), ResType::UTC, base_rim_npc.write()),
    ])
    .expect("build base .rim");

    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("dialog.tlk", &base_tlk.write()),
            ("override/spells.2da", &base_spells.write()),
            ("override/nwscript.nss", base_nwscript),
            ("override/keep_me.ncs", b"BASE_KEEP_ME"),
            ("override/base_sound.ssf", &base_ssf.write()),
            ("modules/danm13.mod", &base_mod_bytes),
            ("modules/m01aa.rim", &base_rim_bytes),
        ],
    );

    let mod_a_append = Tlk {
        language: 0,
        entries: vec![
            make_tlk_entry("Mod A Power Name"),
            make_tlk_entry("Mod A Power Desc"),
            make_tlk_entry("Modified Base Zero"),
        ],
        lent: BTreeMap::new(),
    };
    let mod_a_injected_utc = make_base_utc("injected", "Injected UTC");
    let mod_a_hack_bin = vec![0x00u8; 16];

    let mod_a_changes = "\
[Settings]
Required=Override\\spells.2da;Modules\\danm13.mod
PlaintextLog=1
SaveProcessedScripts=1

[TLKList]
StrRef0=0
StrRef1=1
Modify0=mod_tlk_0

[mod_tlk_0]
StrRef=0
AppendIndex=2

[InstallList]
install_folder0=Override
install_folder1=Modules\\danm13.mod
install_folder2=Modules\\m01aa.rim

[install_folder0]
File0=keep_me.ncs
Replace0=mod_header.nss
File1=raw_asset.ncs
File2=hack_target.bin

[raw_asset.ncs]
!Filename=renamed_asset.ncs

[install_folder1]
File0=inj_npc.utc

[install_folder2]
File0=rim_extra.utc

[2DAList]
Table0=spells.2da

[spells.2da]
AddRow0=spell_new
AddRow1=spell_excl
CopyRow0=spell_copy
ChangeRow0=spell_change
AddColumn0=spell_col

[spell_new]
ExclusiveColumn=label
label=MOD_A_POWER
name=#StrRef0#
cost=High()+1
RowLabel=High()
2DAMEMORY0=RowIndex
2DAMEMORY1=RowLabel
2DAMEMORY2=LabelIndex
Store2DALINK0=RowIndex

[spell_excl]
ExclusiveColumn=label
label=EXISTING_POWER
cost=99
2DAMEMORY4=RowIndex

[spell_copy]
RowIndex=0
label=COPIED_POWER
2DAMEMORY3=RowIndex

[spell_change]
RowLabel=High()
cost=77

[spell_col]
ColumnLabel=modflag
DefaultValue=0
I0=1
L2=#2DAMEMORY0#

[GFFList]
File0=mod_npc.utc
File1=rim_npc.utc

[mod_npc.utc]
!Destination=Modules\\danm13.mod
ModifyField0=npc_name
AddField0=npc_add_item
AddField1=npc_pos
AddField2=npc_strref

[npc_name]
Path=
Label=FirstName
FieldType=LocString
StrRef=StrRef0
lang0=Mod Hero #2DAMEMORY0#

[npc_add_item]
Path=ItemList
FieldType=Struct
TypeId=0
AddField0=item_resref
AddField1=item_slot

[item_resref]
Label=InventoryRes
FieldType=ResRef
Value=Mod_Item_01

[item_slot]
Label=Repos_PosX
FieldType=Short
Value=#2DAMEMORY0#

[npc_pos]
Path=
Label=Position
FieldType=Position
Value=1.5, 2.5, 3.5

[npc_strref]
Path=
Label=DescRef
FieldType=StrRef
Value=StrRef1

[rim_npc.utc]
!Destination=Modules\\m01aa.rim
ModifyField0=rim_tag

[rim_tag]
Label=Tag
FieldType=ExoString
Value=PATCHED_RIM_#2DAMEMORY3#

[CompileList]
File0=mod_power.nss
File1=trig_enter.nss

[mod_power.nss]
!Destination=Override\\

[trig_enter.nss]
!SourceFile=mod_power.nss
!Destination=Modules\\danm13.mod

[HACKList]
File0=hack_target.bin

[hack_target.bin]
!Destination=Override\\
0x00=Byte:0xAB
Patch0=hack_dword_mem
0x08=StrRef0
0x0C=DE AD BE EF

[hack_dword_mem]
Offset=0x04
Type=DWord
Endian=little
Value=#2DAMEMORY0#

[SSFList]
File0=base_sound.ssf

[base_sound.ssf]
!Destination=Override\\
Battlecry 1=StrRef0
Battlecry2=#StrRef1#
Death=-1
Poisoned=#2DAMEMORY0#
";

    let mod_header_nss = b"const int HEADER_BASE = 100;\n";
    let mod_power_nss = b"\
#include \"mod_header\"
void main() {
    RecordPatchValues(#2DAMEMORY0#, #StrRef0#, #2DALINK0# + HEADER_BASE);
}
";

    write_fixture_files(
        &mod_a_dir,
        &[
            ("tslpatchdata/changes.ini", mod_a_changes.as_bytes()),
            ("tslpatchdata/append.tlk", &mod_a_append.write()),
            ("tslpatchdata/keep_me.ncs", b"SHOULD_BE_SKIPPED"),
            ("tslpatchdata/mod_header.nss", mod_header_nss),
            ("tslpatchdata/raw_asset.ncs", b"RAW_ASSET"),
            ("tslpatchdata/hack_target.bin", &mod_a_hack_bin),
            ("tslpatchdata/inj_npc.utc", &mod_a_injected_utc.write()),
            ("tslpatchdata/rim_extra.utc", &mod_a_injected_utc.write()),
            ("tslpatchdata/mod_power.nss", mod_power_nss),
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
name=#StrRef0#
2DAMEMORY0=RowIndex
";
    write_fixture_files(
        &mod_b_dir,
        &[
            ("tslpatchdata/changes.ini", mod_b_changes.as_bytes()),
            ("tslpatchdata/append.tlk", &mod_b_append.write()),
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

    // Verify skipped existing file (`!ReplaceFile=0`).
    assert!(
        output
            .report
            .skipped_existing
            .iter()
            .any(|s| s == "override/keep_me.ncs"),
        "expected override/keep_me.ncs skip, got {:?}",
        output.report.skipped_existing
    );
    assert!(!output.files.contains_key("override/keep_me.ncs"));
    assert_eq!(
        output
            .files
            .get("override/renamed_asset.ncs")
            .map(Vec::as_slice),
        Some(b"RAW_ASSET".as_slice())
    );
    assert!(output.report.plaintext_log.is_some());
    assert!(output.report.processed_scripts.contains_key("mod_power"));

    // Verify TLK: 2 base + 2 Mod A + 1 Mod B = 5 entries, entry 0 modified in place.
    let patched_tlk =
        Tlk::parse(output.files.get("dialog.tlk").expect("virtual dialog.tlk")).expect("parse tlk");
    assert_eq!(patched_tlk.entries.len(), 5);
    assert_eq!(patched_tlk.text(0), Some(b"Modified Base Zero".as_slice()));
    assert_eq!(patched_tlk.text(2), Some(b"Mod A Power Name".as_slice()));
    assert_eq!(patched_tlk.text(3), Some(b"Mod A Power Desc".as_slice()));
    assert_eq!(patched_tlk.text(4), Some(b"Mod B Followup".as_slice()));

    // Verify 2DA: rows 0, 1 (base), 2 (MOD_A_POWER), 3 (COPIED_POWER), 4 (MOD_B_POWER).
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
    assert_eq!(patched_2da.text(2, "cost").as_deref(), Some("3")); // High()+1 = 2+1
    assert_eq!(patched_2da.text(2, "modflag").as_deref(), Some("2")); // L2=#2DAMEMORY0#
    assert_eq!(
        patched_2da.text(3, "label").as_deref(),
        Some("COPIED_POWER")
    );
    assert_eq!(patched_2da.text(3, "cost").as_deref(), Some("77")); // ChangeRow High()
    assert_eq!(patched_2da.text(4, "label").as_deref(), Some("MOD_B_POWER"));
    assert_eq!(patched_2da.text(4, "name").as_deref(), Some("4")); // Mod B StrRef0 = 4

    // Verify ERF (.mod) copy-on-write injection + GFF + compiled script.
    let mod_bytes = output
        .files
        .get("modules/danm13.mod")
        .expect("virtual modules/danm13.mod");
    let parsed_mod = Erf::parse(mod_bytes).expect("parse virtual .mod");
    let find_erf_entry = |name: &str, rt: ResType| -> Vec<u8> {
        let e = parsed_mod
            .entries
            .iter()
            .find(|e| e.resref == name && e.restype == rt)
            .unwrap_or_else(|| panic!("missing {name}.{rt} in .mod"));
        mod_bytes[e.offset as usize..(e.offset + e.size) as usize].to_vec()
    };
    assert!(parsed_mod.entries.iter().any(|e| e.resref == "inj_npc"));
    assert!(parsed_mod.entries.iter().any(|e| e.resref == "trig_enter"));
    let patched_utc = Gff::parse(&find_erf_entry("mod_npc", ResType::UTC)).expect("parse mod_npc");
    let loc = patched_utc.root.locstring("FirstName").expect("FirstName");
    assert_eq!(loc.strref, 2);
    assert_eq!(
        loc.strings,
        vec![(0, b"Mod Hero 2".to_vec()), (2, b"AltName".to_vec()),]
    );
    assert_eq!(patched_utc.root.uint("DescRef"), None); // StrRef variant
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

    // Verify RIM copy-on-write injection + GFF modification.
    let rim_bytes = output
        .files
        .get("modules/m01aa.rim")
        .expect("virtual modules/m01aa.rim");
    let parsed_rim = Rim::parse(rim_bytes).expect("parse virtual .rim");
    assert!(parsed_rim.entries.iter().any(|e| e.resref == "rim_extra"));
    let rim_npc_entry = parsed_rim
        .entries
        .iter()
        .find(|e| e.resref == "rim_npc" && e.restype == ResType::UTC)
        .expect("rim_npc in rim");
    let rim_npc = Gff::parse(
        &rim_bytes
            [rim_npc_entry.offset as usize..(rim_npc_entry.offset + rim_npc_entry.size) as usize],
    )
    .expect("parse rim_npc");
    assert_eq!(rim_npc.root.bytes("Tag"), Some(b"PATCHED_RIM_3".as_slice()));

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
    assert_eq!(
        host.calls[0].2,
        vec![Value::Int(2), Value::Int(2), Value::Int(102)]
    );

    // Verify [HACKList] byte patches.
    let hacked = output
        .files
        .get("override/hack_target.bin")
        .expect("hacked binary");
    assert_eq!(hacked[0], 0xAB);
    assert_eq!(&hacked[4..8], &2u32.to_le_bytes());
    assert_eq!(&hacked[8..12], &2u32.to_le_bytes());
    assert_eq!(&hacked[12..16], &[0xDE, 0xAD, 0xBE, 0xEF]);

    // Verify [SSFList] 28-slot soundset.
    let patched_ssf = Ssf::parse(
        output
            .files
            .get("override/base_sound.ssf")
            .expect("patched ssf"),
    )
    .expect("parse ssf");
    assert_eq!(patched_ssf.strrefs.len(), 28);
    assert_eq!(patched_ssf.strrefs[0], 2); // Battlecry 1 = StrRef0
    assert_eq!(patched_ssf.strrefs[1], 3); // Battlecry2 = #StrRef1#
    assert_eq!(patched_ssf.strrefs[15], u32::MAX); // Death = -1
    assert_eq!(patched_ssf.strrefs[27], 2); // Poisoned = #2DAMEMORY0#

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn hack_list_rejects_overlap_and_out_of_bounds() {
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
    };

    let oob_mod = root.join("oob_mod");
    write_fixture_files(
        &oob_mod,
        &[(
            "tslpatchdata/changes.ini",
            b"[HACKList]\nFile0=target.bin\n[target.bin]\n0x06=DWord:1\n",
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
            b"[HACKList]\nFile0=target.bin\n[target.bin]\n0x02=DWord:1\n0x04=Word:2\n",
        )],
    );
    let err = run_mod(&world, &overlap_mod, None).expect_err("overlapping write must fail");
    assert!(matches!(
        err,
        PatchError::HackOverlap {
            range_a: (2, 6),
            range_b: (4, 6),
            ..
        }
    ));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn store_cache_hit_and_invalidation_on_mod_change() {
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
            ("dialog.tlk", &base_tlk.write()),
            (
                "override/base.2da",
                &make_two_da(&["label"], &[("0", &["STOCK"])]).write(),
            ),
        ],
    );
    write_fixture_files(
        &mod_dir,
        &[
            (
                "tslpatchdata/changes.ini",
                b"[InstallList]\ninstall_folder0=Override\n[install_folder0]\nFile0=extra.txt\n",
            ),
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
            enabled: true,
        }],
        rules_override: None,
    };
    let mount = ProfileMount::stage(profile, None, &install_dir, None).expect("stage mount");
    let index = DirIndex::build(&install_dir).expect("index");
    let resolver = Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount)
        .expect("resolver");
    let world = BaseWorld {
        index: &index,
        resolver: &resolver,
    };
    let store = Store::at(&store_dir);
    let steps = [ModStep {
        mod_root: &mod_dir,
        selector: None,
    }];

    // Cold miss
    let first = materialize_cached(&store, &world, Some(&mount), &steps).expect("cold run");
    assert!(!first.cache_hit);
    assert!(first.dir.join("manifest.txt").is_file());
    assert_eq!(
        fs::read(first.dir.join("override/extra.txt")).expect("read cached file"),
        b"VERSION_1"
    );

    // Warm hit
    let second = materialize_cached(&store, &world, Some(&mount), &steps).expect("warm run");
    assert!(second.cache_hit);
    assert_eq!(second.digest, first.digest);
    assert_eq!(second.dir, first.dir);

    // Corrupting a cached output triggers automatic re-materialization
    fs::write(first.dir.join("override/extra.txt"), b"CORRUPTED").expect("corrupt file");
    let repaired = materialize_cached(&store, &world, Some(&mount), &steps).expect("repair run");
    assert!(!repaired.cache_hit);
    assert_eq!(
        fs::read(repaired.dir.join("override/extra.txt")).expect("read repaired file"),
        b"VERSION_1"
    );

    // Modifying mod input invalidates cache key and produces a new directory
    fs::write(mod_dir.join("tslpatchdata/extra.txt"), b"VERSION_2").expect("mutate mod");
    let invalidated =
        materialize_cached(&store, &world, Some(&mount), &steps).expect("invalidated run");
    assert!(!invalidated.cache_hit);
    assert_ne!(invalidated.digest, first.digest);
    assert_eq!(
        fs::read(invalidated.dir.join("override/extra.txt")).expect("read updated file"),
        b"VERSION_2"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parity_compare_overlays_semantic_equivalence_and_diff_detection() {
    let root = make_temp_root("parity");
    let dir_a = root.join("overlay_a");
    let dir_b = root.join("overlay_b");

    // Same GFF semantics with fields in different order, same 2DA with blank equivalent (`****` vs ``),
    // same ERF with entries in reversed order, same TLK/SSF/NCS.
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
            ("dialog.tlk", &tlk.write()),
            ("override/test.2da", &two_da_a.write()),
            ("override/test.utc", &gff_a.write()),
            ("override/test.ssf", &ssf.write()),
            ("modules/mod.mod", &erf_a),
        ],
    );
    write_fixture_files(
        &dir_b,
        &[
            ("dialog.tlk", &tlk.write()),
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

    let _ = fs::remove_dir_all(&root);
}
