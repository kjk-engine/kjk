use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::erf::{ErfKind, write as erf_write};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::ncs::Ncs;
use fmt_odyssey::rim::write as rim_write;
use fmt_odyssey::tlk::{TEXT_PRESENT, Tlk, TlkEntry};
use fmt_odyssey::twoda::TwoDa;
use patcher::{BaseWorld, ModStep, materialize_cached};
use script_ncs::catalog::{Catalog, Routine};
use script_ncs::vm::{self, Host, ObjectId, Program, Routines, Value};
use store::Store;
use vfs::fingerprint::{PROFILE_GROUP, world_fingerprint};
#[cfg(feature = "rig")]
use vfs::profile::{CleanManifest, InstallPurity};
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
    let dir = std::env::temp_dir().join(format!(
        "kjk-phase1-prof-tsl-{label}-{}",
        std::process::id()
    ));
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

fn make_base_utc(tag: &str) -> Gff {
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
                        strings: vec![(0, b"BaseName".to_vec())],
                    }),
                },
            ],
        },
    }
}

fn make_stub_gff(file_type: [u8; 4], tag: &str) -> Gff {
    Gff {
        file_type,
        root: GffStruct {
            id: u32::MAX,
            fields: vec![GffField {
                label: b"Tag".to_vec(),
                value: GffValue::String(tag.as_bytes().to_vec()),
            }],
        },
    }
}

fn build_synthetic_tsl_install(install_dir: &Path) {
    let base_tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Base Zero"), make_tlk_entry("Base One")],
        lent: BTreeMap::new(),
    }
    .write()
    .expect("write base tlk");

    let base_spells = make_two_da(
        &["label", "name", "impactscript"],
        &[
            ("0", &["base_force_0", "0", "k_sp_0"]),
            ("1", &["base_force_1", "1", "k_sp_1"]),
        ],
    )
    .write();

    let base_nwscript = b"void RecordRow(int row, int strref);\n";
    let base_utc = make_base_utc("BASE_NPC_0").write();
    let base_rim =
        rim_write(&[("base_area".to_string(), ResType::UTC, base_utc)]).expect("write rim");
    let base_mod = erf_write(
        ErfKind::Mod,
        &[(
            "base_area".to_string(),
            ResType::UTC,
            make_base_utc("BASE_MOD_NPC").write(),
        )],
    )
    .expect("write mod");

    write_fixture_files(
        install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("dialog.tlk", &base_tlk),
            ("override/spells.2da", &base_spells),
            ("override/nwscript.nss", base_nwscript),
            ("modules/m01aa.rim", &base_rim),
            ("modules/m01aa_base.mod", &base_mod),
        ],
    );
    fs::create_dir_all(install_dir.join("streamvoice")).expect("create streamvoice dir");
}

#[test]
fn profile_toml_tsl_patch_round_trip() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("roundtrip");
    let install_dir = root.join("install");
    let mod_a = root.join("mods/power_pack_a");
    let mod_b = root.join("mods/power_pack_b");
    build_synthetic_tsl_install(&install_dir);
    write_fixture_files(&mod_a, &[("tslpatchdata/changes.ini", b"[Settings]\n")]);
    write_fixture_files(
        &mod_b,
        &[("tslpatchdata/namespaces.ini", b"[Namespaces]\nN0=opt\n")],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "tsl-patch-roundtrip".into(),
        game: Game::Kotor2,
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
                name: "pack-a".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/power_pack_a")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "pack-b".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/power_pack_b")),
                namespace: Some("Option B".into()),
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "disabled-pack".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/nonexistent")),
                namespace: None,
                enabled: false,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };

    let toml_text = profile.to_toml();
    assert!(toml_text.contains("kind = \"tsl_patch\""));
    assert!(toml_text.contains("namespace = \"Option B\""));
    let reparsed = Profile::from_toml(&toml_text).expect("roundtrip TOML");
    assert_eq!(reparsed, profile);

    let missing_path_err = Profile::from_toml(
        "name = \"bad\"\ngame = \"tsl\"\n[[layers]]\nname = \"p\"\nkind = \"tsl_patch\"\n",
    )
    .expect_err("tsl_patch without path must be rejected");
    assert!(missing_path_err.contains("requires a `path`"));

    let mount = ProfileMount::stage(profile, Some(&root), &install_dir, None).expect("stage mount");
    let patches: Vec<_> = mount.tsl_patches().collect();
    assert_eq!(
        patches,
        vec![
            ("pack-a", mod_a.as_path(), None),
            ("pack-b", mod_b.as_path(), Some("Option B")),
        ]
    );
}

#[test]
fn resolver_virtual_overlay_overrides_tlk_and_modules() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("resolver");
    let install_dir = root.join("install");
    let mod_dir = root.join("mods/virtual_power");
    let store_dir = root.join("store");
    build_synthetic_tsl_install(&install_dir);
    let before = snapshot_digests(&install_dir);

    let append_tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Virtual Power Name")],
        lent: BTreeMap::new(),
    }
    .write()
    .expect("write append tlk");
    let area_utc_bytes = make_base_utc("PATCHED_AREA_NPC").write();
    let virt_mod_bytes = erf_write(
        ErfKind::Mod,
        &[("base_area".to_string(), ResType::UTC, area_utc_bytes)],
    )
    .expect("erf write");

    let mod_script = b"\
#include \"nwscript\"
void main() {
    RecordRow(#2DAMEMORY0#, #StrRef0#);
}
";
    let changes_ini = b"\
[Settings]
LookupGameNumber=2
LogLevel=3

[TLKList]
StrRef0=0

[2DAList]
Table0=spells.2da

[spells.2da]
AddRow0=add_virt_row

[add_virt_row]
RowLabel=VIRT_FORCE_WAVE
label=VIRT_FORCE_WAVE
name=StrRef0
impactscript=mod_wave
2DAMEMORY0=RowIndex

[CompileList]
File0=mod_wave.nss

[mod_wave.nss]
!Destination=Override

[InstallList]
install_folder0=modules

[install_folder0]
File0=m01aa.mod

[m01aa.mod]
!ReplaceFile=1
";

    write_fixture_files(
        &mod_dir,
        &[
            ("tslpatchdata/changes.ini", changes_ini),
            ("tslpatchdata/append.tlk", &append_tlk),
            ("tslpatchdata/mod_wave.nss", mod_script),
            ("tslpatchdata/m01aa.mod", &virt_mod_bytes),
        ],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "virt-resolver".into(),
        game: Game::Kotor2,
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
                name: "virt-mod".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/virtual_power")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };

    let mut mount =
        ProfileMount::stage(profile, Some(&root), &install_dir, None).expect("stage mount");
    let index = DirIndex::build(&install_dir).expect("index install");
    let pre = Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount)
        .expect("pre-patch resolver");
    let store = Store::at(&store_dir);
    let cached = materialize_cached(
        &store,
        &BaseWorld {
            index: &index,
            resolver: &pre,
            mount: Some(&mount),
        },
        &[ModStep {
            mod_root: &mod_dir,
            selector: None,
        }],
    )
    .expect("materialize patch");
    assert!(!cached.cache_hit);

    mount.with_materialized_overlay("virt-mod", cached.dir.clone());
    let patched = Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount)
        .expect("patched resolver");

    // 1. Virtual dialog.tlk resolved via Resolver::talk.
    let talk = patched.talk.get().expect("virtual dialog.tlk loaded");
    assert_eq!(talk.entries.len(), 3);
    assert_eq!(talk.text(2), Some(b"Virtual Power Name".as_slice()));

    // 2. Patched spells.2da + compiled mod_wave.ncs resolved via override/.
    let spells = patched.two_da("spells").expect("patched spells.2da");
    let virt_row = spells.find("label", "VIRT_FORCE_WAVE").expect("added row");
    assert_eq!(virt_row, 2);
    assert_eq!(spells.int(virt_row, "name"), Some(2));

    let ncs_bytes = patched
        .read("mod_wave", ResType::NCS)
        .expect("compiled mod_wave.ncs");
    let catalog =
        Arc::new(Catalog::parse("void RecordRow(int row, int strref);\n").expect("catalog"));
    #[derive(Default)]
    struct Capture(Vec<(String, Vec<Value>)>);
    impl Host for Capture {
        fn action(
            &mut self,
            routine: &Routine,
            _caller: ObjectId,
            args: Vec<Value>,
        ) -> Result<Value, String> {
            self.0.push((routine.name.clone(), args));
            Ok(Value::Int(0))
        }
    }
    let mut host = Capture::default();
    vm::run(
        &Program::new(Ncs::parse(&ncs_bytes).expect("parse ncs")),
        &Routines::new(catalog),
        ObjectId(1),
        &mut host,
    )
    .expect("run compiled script");
    assert_eq!(
        host.0,
        vec![("RecordRow".to_string(), vec![Value::Int(2), Value::Int(2)])]
    );

    // 3. Virtual modules/m01aa.mod beats base modules/m01aa.rim via with_module.
    assert!(patched.has_module(&index, "m01aa"));
    let mod_res = patched
        .with_module(&index, "m01aa")
        .expect("resolve virtual module");
    let utc_bytes = mod_res
        .read("base_area", ResType::UTC)
        .expect("read virtual utc");
    let utc = Gff::parse(&utc_bytes).expect("parse utc");
    assert_eq!(utc.root.bytes("Tag"), Some(b"PATCHED_AREA_NPC".as_slice()));
    // Scripts may create what the module of a mod has, as with a file in the
    // game's own folder. The list of a game's scripts has those of the mod too.
    let listed = |names: Vec<String>, name: &str| names.iter().any(|own| own == name);
    assert!(listed(mod_res.module_names(ResType::UTC), "base_area"));
    assert!(listed(mod_res.override_names(ResType::NCS), "mod_wave"));

    // 4. Materialized overlay changes co-op content_digest and leaves base install untouched.
    let digest = mount
        .content_digest()
        .expect("digest")
        .expect("materialized overlay produces profile digest");
    let base_fp = world_fingerprint(
        Game::Kotor2,
        &index,
        &root.join("fp_base.cache"),
        &mut |_, _| {},
    )
    .expect("base fp");
    let world_with = base_fp.world().with_profile(Some(digest));
    assert!(
        world_with
            .groups
            .iter()
            .any(|g| g.0 == PROFILE_GROUP && g.1 == digest)
    );
    assert_ne!(world_with.digest, base_fp.world().digest);
    assert_eq!(snapshot_digests(&install_dir), before);
}

#[cfg(feature = "rig")]
#[test]
fn game_open_with_profile_tsl_patch_end_to_end() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("rig-e2e");
    let install_dir = root.join("install");
    let mod_a = root.join("mods/mod_a");
    let mod_b = root.join("mods/mod_b");
    let store_dir = root.join("store");
    build_synthetic_tsl_install(&install_dir);

    let clean_manifest =
        CleanManifest::from_dir(Game::Kotor2, &install_dir, vec!["override/".into()])
            .expect("capture clean manifest");
    let before = snapshot_digests(&install_dir);

    // Mod A: appends StrRef and adds 2DA row.
    let append_a = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Power Alpha")],
        lent: BTreeMap::new(),
    }
    .write()
    .expect("write append_a");
    let ini_a = b"\
[Settings]
LookupGameNumber=2

[TLKList]
StrRef0=0

[2DAList]
Table0=spells.2da

[spells.2da]
AddRow0=alpha_row

[alpha_row]
RowLabel=CHAIN_ALPHA
label=CHAIN_ALPHA
name=StrRef0
impactscript=alpha_sc
";
    write_fixture_files(
        &mod_a,
        &[
            ("tslpatchdata/changes.ini", ini_a),
            ("tslpatchdata/append.tlk", &append_a),
        ],
    );

    // Mod B: multi-option namespaces.ini selecting "Alt", chains onto Mod A's TLK & 2DA + replaces module .mod.
    let append_b = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Power Beta Alt")],
        lent: BTreeMap::new(),
    }
    .write()
    .expect("write append_b");
    let namespaces_b = b"\
[Namespaces]
N0=std
N1=alt

[std]
Name=Standard
IniName=std.ini
DataPath=.

[alt]
Name=Alt
IniName=alt.ini
DataPath=alt_data
";
    let alt_ini = b"\
[Settings]
LookupGameNumber=2

[TLKList]
StrRef0=0

[2DAList]
Table0=spells.2da

[spells.2da]
AddRow0=beta_row

[beta_row]
RowLabel=CHAIN_BETA_ALT
label=CHAIN_BETA_ALT
name=StrRef0
impactscript=beta_sc

[CompileList]
File0=beta_sc.nss

[beta_sc.nss]
!Destination=Override

[InstallList]
install_folder0=modules

[install_folder0]
File0=m01aa.mod

[m01aa.mod]
!ReplaceFile=1
";
    let alt_mod = erf_write(
        ErfKind::Mod,
        &[(
            "base_area".to_string(),
            ResType::UTC,
            make_base_utc("ALT_MOD_NPC").write(),
        )],
    )
    .expect("alt mod");
    write_fixture_files(
        &mod_b,
        &[
            ("tslpatchdata/namespaces.ini", namespaces_b),
            ("tslpatchdata/std.ini", b"[Settings]\n"),
            ("tslpatchdata/alt_data/alt.ini", alt_ini),
            ("tslpatchdata/alt_data/append.tlk", &append_b),
            (
                "tslpatchdata/alt_data/beta_sc.nss",
                b"#include \"nwscript\"\nvoid main() { RecordRow(1, #StrRef0#); }\n",
            ),
            ("tslpatchdata/alt_data/m01aa.mod", &alt_mod),
        ],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "chained-tsl-patch".into(),
        game: Game::Kotor2,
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
                name: "mod-a".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/mod_a")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "mod-b".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/mod_b")),
                namespace: Some("Alt".into()),
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };

    let loaded =
        kjk_game::profile::LoadedProfile::from_profile(profile.clone(), Some(&root)).expect("load");
    let found_install = vfs::install_at(Game::Kotor2, &install_dir).expect("synthetic k2");
    let discovery = vfs::Discovery {
        installs: vec![found_install],
        refusals: Vec::new(),
    };
    let store = Store::at(&store_dir);

    let install = kjk_game::installs::open_with_profile_in_store(
        &discovery,
        Game::Kotor2,
        &loaded,
        Some(&clean_manifest),
        &store,
    )
    .expect("open profiled install");

    assert_eq!(install.purity(), InstallPurity::Clean);
    assert_eq!(install.patch_errors(), &[] as &[String]);
    assert_eq!(install.materialized_overlays().len(), 2);
    let talk = install.talk().expect("talk table");
    assert_eq!(talk.text(2), Some(b"Power Alpha".as_slice()));
    assert_eq!(talk.text(3), Some(b"Power Beta Alt".as_slice()));

    let base = install.base().expect("base resolver");
    let spells = base.two_da("spells").expect("spells.2da");
    assert_eq!(spells.find("label", "CHAIN_ALPHA"), Some(2));
    assert_eq!(spells.find("label", "CHAIN_BETA_ALT"), Some(3));
    assert!(base.read("beta_sc", ResType::NCS).is_some());

    let module_res = install.resolver(Some("m01aa")).expect("module resolver");
    let area_utc =
        Gff::parse(&module_res.read("base_area", ResType::UTC).expect("utc")).expect("gff");
    assert_eq!(area_utc.root.bytes("Tag"), Some(b"ALT_MOD_NPC".as_slice()));

    // World fingerprint includes virtual TSLPatcher outputs for co-op parity checks.
    let fp = world_fingerprint(
        Game::Kotor2,
        &install.index,
        &root.join("fp_e2e.cache"),
        &mut |_, _| {},
    )
    .expect("fp");
    let world = install.world(&fp);
    assert!(world.groups.iter().any(|g| g.0 == PROFILE_GROUP));

    // Compare against single-mod profile (without mod_b): co-op digests must differ.
    let single_profile = Profile {
        layers: profile.layers[..2].to_vec(),
        ..profile
    };
    let single_loaded =
        kjk_game::profile::LoadedProfile::from_profile(single_profile, Some(&root)).expect("load");
    let single_install = kjk_game::installs::open_with_profile_in_store(
        &discovery,
        Game::Kotor2,
        &single_loaded,
        Some(&clean_manifest),
        &store,
    )
    .expect("open single");
    assert_ne!(install.world(&fp).digest, single_install.world(&fp).digest);
    assert_ne!(
        install.fast_world_digest(),
        single_install.fast_world_digest()
    );

    // Base install directory remains byte-for-byte untouched.
    assert_eq!(snapshot_digests(&install_dir), before);
}

#[test]
fn rim_seeded_mod_preserves_base_are_ifo_git_and_patched_utc() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("rim-seeded");
    let install_dir = root.join("install");
    let mod_dir = root.join("mods/rim_patch");
    let store_dir = root.join("store");

    let base_tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("K1 Base 0"), make_tlk_entry("K1 Base 1")],
        lent: BTreeMap::new(),
    }
    .write()
    .expect("write base tlk");

    let m01aa_rim = rim_write(&[
        (
            "m01aa".to_string(),
            ResType::ARE,
            make_stub_gff(*b"ARE ", "AREA_STUB").write(),
        ),
        (
            "module".to_string(),
            ResType::IFO,
            make_stub_gff(*b"IFO ", "IFO_STUB").write(),
        ),
        (
            "m01aa".to_string(),
            ResType::GIT,
            make_stub_gff(*b"GIT ", "GIT_STUB").write(),
        ),
    ])
    .expect("write m01aa.rim");

    let m01aa_s_rim = rim_write(&[(
        "target_npc".to_string(),
        ResType::UTC,
        make_base_utc("ORIG_RIM_NPC").write(),
    )])
    .expect("write m01aa_s.rim");

    let m01aa_dlg_erf = erf_write(
        ErfKind::Erf,
        &[(
            "npc_chat".to_string(),
            ResType::DLG,
            make_stub_gff(*b"DLG ", "DLG_STUB").write(),
        )],
    )
    .expect("write m01aa_dlg.erf");

    write_fixture_files(
        &install_dir,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("dialog.tlk", &base_tlk),
            ("modules/m01aa.rim", &m01aa_rim),
            ("modules/m01aa_s.rim", &m01aa_s_rim),
            ("modules/m01aa_dlg.erf", &m01aa_dlg_erf),
        ],
    );
    fs::create_dir_all(install_dir.join("streamwaves")).expect("create streamwaves");

    let extra_tlk = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Patched Rim NPC")],
        lent: BTreeMap::new(),
    }
    .write()
    .expect("write extra tlk");

    let changes_ini = b"\
[Settings]
LookupGameNumber=1

[TLKList]
AppendFile0=extra.tlk

[extra.tlk]
StrRef0=0

[GFFList]
File0=target_npc.utc

[target_npc.utc]
!Destination=modules\\m01aa.mod
!ReplaceFile=0
Tag=PATCHED_RIM_NPC
FirstName(strref)=StrRef0
";
    write_fixture_files(
        &mod_dir,
        &[
            ("tslpatchdata/changes.ini", changes_ini),
            ("tslpatchdata/extra.tlk", &extra_tlk),
        ],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "rim-seeded".into(),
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
                name: "rim-patch".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/rim_patch")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };

    let mut mount =
        ProfileMount::stage(profile, Some(&root), &install_dir, None).expect("stage mount");
    let index = DirIndex::build(&install_dir).expect("index install");
    let pre = Resolver::base_with_profile(Game::Kotor1, &index, TextureQuality::High, &mount)
        .expect("pre resolver");
    let store = Store::at(&store_dir);
    let cached = materialize_cached(
        &store,
        &BaseWorld {
            index: &index,
            resolver: &pre,
            mount: Some(&mount),
        },
        &[ModStep {
            mod_root: &mod_dir,
            selector: None,
        }],
    )
    .expect("materialize rim-seeded patch");

    mount.with_materialized_overlay("rim-patch", cached.dir);
    let patched = Resolver::base_with_profile(Game::Kotor1, &index, TextureQuality::High, &mount)
        .expect("patched resolver");
    let mod_res = patched.with_module(&index, "m01aa").expect("with_module");

    // Base .are, .ifo, .git, and .dlg from RIMs / _dlg.erf must all survive inside seeded .mod.
    for (resref, restype, expected_tag) in [
        ("m01aa", ResType::ARE, b"AREA_STUB".as_slice()),
        ("module", ResType::IFO, b"IFO_STUB".as_slice()),
        ("m01aa", ResType::GIT, b"GIT_STUB".as_slice()),
        ("npc_chat", ResType::DLG, b"DLG_STUB".as_slice()),
    ] {
        let bytes = mod_res
            .read(resref, restype)
            .unwrap_or_else(|| panic!("missing {resref}.{restype}"));
        let gff = Gff::parse(&bytes).expect("parse gff");
        assert_eq!(gff.root.bytes("Tag"), Some(expected_tag));
    }

    // Patched .utc inside modules/m01aa.mod carries both Tag and StrRef updates.
    let utc_bytes = mod_res
        .read("target_npc", ResType::UTC)
        .expect("patched target_npc.utc");
    let utc = Gff::parse(&utc_bytes).expect("parse patched utc");
    assert_eq!(utc.root.bytes("Tag"), Some(b"PATCHED_RIM_NPC".as_slice()));
    let first_name = utc
        .root
        .get("FirstName")
        .and_then(|v| match v {
            GffValue::LocString(loc) => Some(loc.strref),
            _ => None,
        })
        .expect("FirstName LocString");
    assert_eq!(first_name, 2);
    let talk = patched.talk.get().expect("talk table");
    assert_eq!(talk.text(2), Some(b"Patched Rim NPC".as_slice()));
}

#[test]
fn overlay_dirs_respects_profile_order_between_tsl_patch_and_mod_folder() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("overlay-order");
    let install_dir = root.join("install");
    let pre_mod = root.join("mods/pre_folder");
    let patch_a = root.join("mods/patch_a");
    let patch_a_out = root.join("out/patch_a");
    let post_mod = root.join("mods/post_folder");

    build_synthetic_tsl_install(&install_dir);
    write_fixture_files(&pre_mod, &[("override/a.txt", b"pre")]);
    write_fixture_files(&patch_a, &[("tslpatchdata/changes.ini", b"[Settings]\n")]);
    write_fixture_files(
        &patch_a_out,
        &[("override/shared.utc", &make_base_utc("PATCH_A_TAG").write())],
    );
    write_fixture_files(
        &post_mod,
        &[("override/shared.utc", &make_base_utc("POST_B_TAG").write())],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "order-test".into(),
        game: Game::Kotor2,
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
                name: "pre".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/pre_folder")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "patch-a".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/patch_a")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "post".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/post_folder")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };

    let mut mount =
        ProfileMount::stage(profile, Some(&root), &install_dir, None).expect("stage mount");
    mount.attach_tsl_patch_overlay(2, patch_a_out.clone());
    let dirs: Vec<_> = mount.overlay_dirs().collect();
    assert_eq!(
        dirs,
        vec![
            ("pre", pre_mod.as_path()),
            ("patch-a", patch_a_out.as_path()),
            ("post", post_mod.as_path()),
        ]
    );

    let index = DirIndex::build(&install_dir).expect("index install");
    let resolver = Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount)
        .expect("resolver");
    let utc =
        Gff::parse(&resolver.read("shared", ResType::UTC).expect("shared.utc")).expect("parse utc");
    assert_eq!(utc.root.bytes("Tag"), Some(b"POST_B_TAG".as_slice()));
}

#[cfg(feature = "rig")]
#[test]
fn broken_tsl_patch_layer_is_isolated_and_reported() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("broken-layer");
    let install_dir = root.join("install");
    let mod_good_before = root.join("mods/good_before");
    let mod_bad_ns = root.join("mods/bad_ns");
    let mod_good_after = root.join("mods/good_after");
    let store_dir = root.join("store");
    build_synthetic_tsl_install(&install_dir);
    let before = snapshot_digests(&install_dir);

    let append_before = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("Before Broken")],
        lent: BTreeMap::new(),
    }
    .write()
    .expect("write append_before");
    write_fixture_files(
        &mod_good_before,
        &[
            (
                "tslpatchdata/changes.ini",
                b"[Settings]\nLookupGameNumber=2\n\n[TLKList]\nStrRef0=0\n\n\
                [2DAList]\nTable0=spells.2da\n\n[spells.2da]\nAddRow0=before_row\n\n\
                [before_row]\nRowLabel=BEFORE_OK\nlabel=BEFORE_OK\nname=StrRef0\nimpactscript=s_before\n",
            ),
            ("tslpatchdata/append.tlk", &append_before),
        ],
    );

    // Broken layer: selects a non-existent namespace.
    write_fixture_files(
        &mod_bad_ns,
        &[
            (
                "tslpatchdata/namespaces.ini",
                b"[Namespaces]\nN0=opt1\nN1=opt2\n\n\
                [opt1]\nName=Option 1\nIniName=changes.ini\n\n\
                [opt2]\nName=Option 2\nIniName=changes.ini\n",
            ),
            ("tslpatchdata/changes.ini", b"[Settings]\n"),
        ],
    );

    let append_after = Tlk {
        language: 0,
        entries: vec![make_tlk_entry("After Broken")],
        lent: BTreeMap::new(),
    }
    .write()
    .expect("write append_after");
    write_fixture_files(
        &mod_good_after,
        &[
            (
                "tslpatchdata/changes.ini",
                b"[Settings]\nLookupGameNumber=2\n\n[TLKList]\nAppendFile0=extra.tlk\n\n\
                [extra.tlk]\nStrRef0=0\n\n[2DAList]\nTable0=spells.2da\n\n\
                [spells.2da]\nAddRow0=after_row\n\n\
                [after_row]\nRowLabel=AFTER_OK\nlabel=AFTER_OK\nname=StrRef0\nimpactscript=s_after\n",
            ),
            ("tslpatchdata/extra.tlk", &append_after),
        ],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "broken-isolated".into(),
        game: Game::Kotor2,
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
                name: "good-before".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/good_before")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "bad-ns".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/bad_ns")),
                namespace: Some("DoesNotExist".into()),
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "good-after".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/good_after")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };

    let loaded =
        kjk_game::profile::LoadedProfile::from_profile(profile, Some(&root)).expect("load");
    let found_install = vfs::install_at(Game::Kotor2, &install_dir).expect("synthetic k2");
    let discovery = vfs::Discovery {
        installs: vec![found_install],
        refusals: Vec::new(),
    };
    let store = Store::at(&store_dir);

    let install = kjk_game::installs::open_with_profile_in_store(
        &discovery,
        Game::Kotor2,
        &loaded,
        None,
        &store,
    )
    .expect("broken tsl_patch layer must not stop install from opening");

    assert_eq!(install.patch_errors().len(), 1);
    assert!(install.patch_errors()[0].contains("bad-ns"));
    assert_eq!(install.materialized_overlays().len(), 2);

    let base = install.base().expect("base resolver");
    let spells = base.two_da("spells").expect("spells.2da");
    assert_eq!(spells.find("label", "BEFORE_OK"), Some(2));
    assert_eq!(spells.find("label", "AFTER_OK"), Some(3));

    let talk = install.talk().expect("talk table");
    assert_eq!(talk.text(2), Some(b"Before Broken".as_slice()));
    assert_eq!(talk.text(3), Some(b"After Broken".as_slice()));
    assert_eq!(snapshot_digests(&install_dir), before);
}

#[cfg(feature = "rig")]
#[test]
fn profile_layer_order_mod_folder_after_tsl_patch_wins_override_collisions() {
    approved_tests::init_stage_plugins();
    let root = make_temp_root("rig-layer-order");
    let install_dir = root.join("install");
    let pre_mod = root.join("mods/pre_mod");
    let patch_a = root.join("mods/patch_a");
    let post_mod = root.join("mods/post_mod");
    let store_dir = root.join("store");
    build_synthetic_tsl_install(&install_dir);
    write_fixture_files(
        &install_dir,
        &[(
            "override/shared.utc",
            &make_base_utc("BASE_OVERRIDE").write(),
        )],
    );
    let before = snapshot_digests(&install_dir);

    let pre_tbl = make_two_da(&["label", "val"], &[("0", &["PRE_ROW", "10"])]).write();
    write_fixture_files(&pre_mod, &[("override/pre_tbl.2da", &pre_tbl)]);

    write_fixture_files(
        &patch_a,
        &[
            (
                "tslpatchdata/changes.ini",
                b"[Settings]\nLookupGameNumber=2\n\n\
                [2DAList]\nTable0=pre_tbl.2da\n\n[pre_tbl.2da]\nAddRow0=a_row\n\n\
                [a_row]\nRowLabel=1\nlabel=PATCH_A_ROW\nval=20\n\n\
                [GFFList]\nFile0=shared.utc\n\n[shared.utc]\n!Destination=Override\n!ReplaceFile=1\nTag=PATCH_A_NPC\n",
            ),
            (
                "tslpatchdata/shared.utc",
                &make_base_utc("PATCH_A_SOURCE").write(),
            ),
        ],
    );

    write_fixture_files(
        &post_mod,
        &[("override/shared.utc", &make_base_utc("MOD_B_NPC").write())],
    );

    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "layer-precedence".into(),
        game: Game::Kotor2,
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
                name: "override".into(),
                kind: LayerKind::Override,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "pre-mod".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/pre_mod")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "patch-a".into(),
                kind: LayerKind::TslPatch,
                path: Some(PathBuf::from("mods/patch_a")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "post-mod-b".into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from("mods/post_mod")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };

    let loaded =
        kjk_game::profile::LoadedProfile::from_profile(profile, Some(&root)).expect("load");
    let found_install = vfs::install_at(Game::Kotor2, &install_dir).expect("synthetic k2");
    let discovery = vfs::Discovery {
        installs: vec![found_install],
        refusals: Vec::new(),
    };
    let store = Store::at(&store_dir);

    let install = kjk_game::installs::open_with_profile_in_store(
        &discovery,
        Game::Kotor2,
        &loaded,
        None,
        &store,
    )
    .expect("open profiled install");

    assert_eq!(install.patch_errors(), &[] as &[String]);
    let base = install.base().expect("base resolver");

    // mod_folder("post-mod-b") listed AFTER tsl_patch("patch-a") wins on override/ collisions.
    let shared = Gff::parse(&base.read("shared", ResType::UTC).expect("shared.utc"))
        .expect("parse shared.utc");
    assert_eq!(shared.root.bytes("Tag"), Some(b"MOD_B_NPC".as_slice()));

    // tsl_patch("patch-a") saw preceding mod_folder("pre-mod")'s pre_tbl.2da and appended to it.
    let pre_tbl_res = base.two_da("pre_tbl").expect("pre_tbl.2da");
    assert_eq!(pre_tbl_res.find("label", "PRE_ROW"), Some(0));
    assert_eq!(pre_tbl_res.find("label", "PATCH_A_ROW"), Some(1));

    assert_eq!(snapshot_digests(&install_dir), before);
}
