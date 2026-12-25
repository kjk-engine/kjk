//! Always-on CI tests for World Streaming Addendum Seam 10:
//! 1. Sentinel forwarding test proving `session::RecordingSource` forwards ALL
//!    12 `asset_odyssey::module::Source` methods with non-default return values
//!    (`H6`).
//! 2. Synthetic zero-install `session::plan` art-isolation & bit-exact parity
//!    test proving `session::plan` reads 0 presentation art (`TPC`/`TGA`/`TXI`/
//!    `WAV`/`BIK`/`PLT`) even when `load_<module>.tpc`, door/placeable/creature
//!    blueprints, and decoy art/voice entries exist (`B2`, `H5`, `H6`).

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::made::{Files, gff, node, resref};
use asset_odyssey::module::{Source, StyleRow};
use fmt_odyssey::ResType;
use fmt_odyssey::bwm::{AabbEntry, WalkFace, Walkmesh};
use fmt_odyssey::gff::GffValue;
use fmt_odyssey::tlk::Tlk;
use fmt_odyssey::twoda::TwoDa;
use session::{RecordingSource, SIM_ALLOWED_RESTYPES, SourceOp, is_sim_allowed_restype};

fn make_twoda(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    TwoDa {
        columns: columns.iter().map(|c| c.as_bytes().to_vec()).collect(),
        row_labels: (0..rows.len())
            .map(|i| i.to_string().into_bytes())
            .collect(),
        cells: rows
            .iter()
            .map(|r| r.iter().map(|v| v.as_bytes().to_vec()).collect())
            .collect(),
        column_separator: b'\t',
        row_separator: b'\t',
    }
    .write()
}

fn make_flat_floor_wok() -> Vec<u8> {
    // 20m x 20m walkable floor at Z = 0 centered at the origin, surface 0.
    let vertices = vec![
        [-10.0, -10.0, 0.0],
        [10.0, -10.0, 0.0],
        [10.0, 10.0, 0.0],
        [-10.0, 10.0, 0.0],
    ];
    let faces = vec![
        WalkFace {
            vertices: [0, 1, 2],
            material: 0,
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
        },
        WalkFace {
            vertices: [0, 2, 3],
            material: 0,
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
        },
    ];
    let aabb = vec![
        AabbEntry {
            bounds: [-10.0, -10.0, -0.1, 10.0, 10.0, 0.1],
            face: -1,
            word: 0,
            plane: 1,
            children: [1, 2],
        },
        AabbEntry {
            bounds: [-10.0, -10.0, -0.1, 10.0, 10.0, 0.1],
            face: 0,
            word: 0,
            plane: 0,
            children: [0, 0],
        },
        AabbEntry {
            bounds: [-10.0, -10.0, -0.1, 10.0, 10.0, 0.1],
            face: 1,
            word: 0,
            plane: 0,
            children: [0, 0],
        },
    ];
    Walkmesh {
        area: true,
        use_positions: [[0.0; 3]; 4],
        position: [0.0; 3],
        vertices,
        faces,
        aabb,
        adjacency: vec![[-1, 1, -1], [0, -1, -1]],
        edges: Vec::new(),
        perimeters: Vec::new(),
        aabb_word: 0,
    }
    .write()
}

/// Sentinel `Source` returning distinct non-default values on ALL 12 methods so
/// `RecordingSource` can never silently drop a defaulted method override (`H6`).
struct SentinelSource {
    talk: Arc<Tlk>,
    style: StyleRow,
}

impl Source for SentinelSource {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        Some(format!("read:{resref}:{restype}").into_bytes())
    }
    fn exists(&self, resref: &str, _restype: ResType) -> bool {
        resref == "present"
    }
    fn names(&self, restype: ResType) -> Vec<String> {
        vec![format!("names:{restype}")]
    }
    fn own_names(&self, restype: ResType) -> Vec<String> {
        vec![format!("own:{restype}")]
    }
    fn override_names(&self, restype: ResType) -> Vec<String> {
        vec![format!("ovr:{restype}")]
    }
    fn voice(&self, resref: &str) -> Option<Vec<u8>> {
        Some(format!("voice:{resref}").into_bytes())
    }
    fn talk(&self) -> Option<Arc<Tlk>> {
        Some(Arc::clone(&self.talk))
    }
    fn lent_script(&self, resref: &str) -> bool {
        resref == "k_lent"
    }
    fn door_tag_from_git(&self) -> bool {
        true
    }
    fn lent_icon_map(&self) -> BTreeMap<u16, u16> {
        BTreeMap::from([(76, 99)])
    }
    fn power_shapes(&self) -> Vec<(String, String, u8)> {
        vec![("FORCE_PUSH".into(), "cone".into(), 2)]
    }
    fn saber_styles(&self) -> Vec<StyleRow> {
        vec![self.style.clone()]
    }
}

#[test]
fn seam10_recording_source_forwards_all_twelve_methods() {
    approved_tests::init_stage_plugins();
    let sentinel = SentinelSource {
        talk: Arc::new(Tlk {
            language: 0,
            entries: Vec::new(),
            lent: BTreeMap::new(),
        }),
        style: StyleRow {
            id: "shii_cho".into(),
            base: "default".into(),
            skeleton: "single".into(),
            moves: [1, 2, 3],
            player: true,
            templates: vec!["g_w_lghtsbr01".into()],
            tags: vec!["form1".into()],
            unlock_feats: vec!["feat_1".into()],
            display_name: Some("Shii-Cho".into()),
            hud_color: Some([255, 200, 50]),
            by: "sentinel-mod".into(),
            load_index: 7,
        },
    };
    let rec = RecordingSource::new(&sentinel);

    assert_eq!(
        rec.read("foo", ResType::ARE),
        Some(b"read:foo:are".to_vec())
    );
    assert!(rec.exists("present", ResType::TPC));
    assert!(!rec.exists("absent", ResType::TWO_DA));
    assert_eq!(rec.names(ResType::UTI), vec!["names:uti"]);
    assert_eq!(rec.own_names(ResType::NCS), vec!["own:ncs"]);
    assert_eq!(rec.override_names(ResType::DLG), vec!["ovr:dlg"]);
    assert_eq!(rec.voice("line_01"), Some(b"voice:line_01".to_vec()));
    assert!(Arc::ptr_eq(
        &rec.talk().expect("talk forwarded"),
        &sentinel.talk
    ));
    assert!(rec.lent_script("k_lent"));
    assert!(!rec.lent_script("other"));
    assert!(rec.door_tag_from_git());
    assert_eq!(rec.lent_icon_map(), BTreeMap::from([(76, 99)]));
    assert_eq!(
        rec.power_shapes(),
        vec![("FORCE_PUSH".into(), "cone".into(), 2)]
    );
    assert_eq!(rec.saber_styles(), vec![sentinel.style.clone()]);

    // Verify RecordingSource captured reads, disallowed TPC probe, and voice lookup.
    let disallowed = rec.disallowed_reads();
    assert_eq!(disallowed.len(), 1);
    assert_eq!(disallowed[0].op, SourceOp::Exists);
    assert_eq!(disallowed[0].resref, "present");
    assert_eq!(disallowed[0].restype, Some(ResType::TPC));
    assert_eq!(rec.voice_reads(), vec!["line_01".to_string()]);
}

#[test]
fn seam10_allowlist_and_synthetic_plan_art_isolation_parity() {
    approved_tests::init_stage_plugins();

    // 1. Allowlist invariants: every allowed type is sim-affecting, and every
    // presentation/art/audio/UI/video/unknown type is denied.
    for &rt in SIM_ALLOWED_RESTYPES {
        assert!(
            is_sim_allowed_restype(rt) && fmt_odyssey::is_sim_restype(rt),
            "allowlisted {rt} must also satisfy fmt_odyssey::is_sim_restype"
        );
    }
    for denied in [
        ResType::TPC,
        ResType::TGA,
        ResType::TXI,
        ResType::DDS,
        ResType::BMP,
        ResType::TEX,
        ResType::TXB,
        ResType::PLT,
        ResType::WAV,
        ResType::BMU,
        ResType::BIK,
        ResType::MVE,
        ResType::MPG,
        ResType::GUI,
        ResType::FNT,
        ResType::LIP,
        ResType::SSF,
        ResType(65535),
    ] {
        assert!(
            !is_sim_allowed_restype(denied),
            "presentation/unknown type {denied} must NOT be on SIM_ALLOWED_RESTYPES"
        );
    }

    // 2. Build a complete synthetic module with walkable WOK, surfacemat.2da,
    // loadscreens.2da, door/placeable/creature blueprints, plus decoy art files
    // (`load_synth.tpc`, `decoy.tga`, `decoy.txi`, `decoy.wav`).
    let f = |v: f32| GffValue::Float(v.to_bits());
    let s = |v: &str| GffValue::String(v.as_bytes().to_vec());

    let area_entry = node(vec![("Area_Name", resref("area"))]);
    let ifo = gff(
        b"IFO ",
        vec![
            ("Mod_Entry_Area", resref("area")),
            ("Mod_Entry_X", f(0.0)),
            ("Mod_Entry_Y", f(0.0)),
            ("Mod_Entry_Z", f(0.0)),
            ("Mod_Entry_Dir_X", f(1.0)),
            ("Mod_Entry_Dir_Y", f(0.0)),
            ("Mod_Area_list", GffValue::List(vec![area_entry])),
        ],
    );
    let are = gff(b"ARE ", vec![("LoadScreenID", GffValue::Dword(0))]);
    let door_inst = node(vec![
        ("TemplateResRef", resref("door01")),
        ("Tag", s("synth_door")),
        ("X", f(4.0)),
        ("Y", f(0.0)),
        ("Z", f(0.0)),
        ("Bearing", f(0.0)),
    ]);
    let plc_inst = node(vec![
        ("TemplateResRef", resref("plc01")),
        ("Tag", s("synth_plc")),
        ("X", f(-4.0)),
        ("Y", f(0.0)),
        ("Z", f(0.0)),
        ("Bearing", f(0.0)),
    ]);
    let git = gff(
        b"GIT ",
        vec![
            ("Door List", GffValue::List(vec![door_inst])),
            ("Placeable List", GffValue::List(vec![plc_inst])),
        ],
    );
    let utd = gff(
        b"UTD ",
        vec![("Tag", s("synth_door")), ("GenericType", GffValue::Byte(0))],
    );
    let utp = gff(
        b"UTP ",
        vec![("Tag", s("synth_plc")), ("Appearance", GffValue::Dword(0))],
    );
    let surfacemat = make_twoda(
        &["label", "walk", "walkcheck", "lineofsight", "sound"],
        &[&["Stone", "1", "1", "1", "stone"]],
    );
    let loadscreens = make_twoda(&["label", "bmpresref"], &[&["synth", "load_table_bmp"]]);
    let genericdoors = make_twoda(&["label", "modelname"], &[&["door0", "d_synth"]]);
    let placeables = make_twoda(&["label", "modelname"], &[&["plc0", "p_synth"]]);
    // Include an `appearance.2da` with both a type-B row (`modela` + `texa`) and
    // a type-F row (`race` + `racetex`) so `session::library::body_clips` runs
    // and proves it NEVER probes `TPC`/`TGA` textures (`Blocker #3`)!
    let appearance = make_twoda(
        &["label", "modeltype", "modela", "texa", "race", "racetex"],
        &[
            &["Human_B", "B", "pfbam", "pfbam", "****", "****"],
            &["Droid_F", "F", "****", "****", "c_drdast", "c_drdast"],
        ],
    );

    let files = Files(BTreeMap::from([
        ("module.ifo".into(), ifo),
        ("area.are".into(), are),
        ("area.git".into(), git),
        (
            "area.lyt".into(),
            b"beginlayout\nroomcount 1\nroom01 0 0 0\ndonelayout\n".to_vec(),
        ),
        ("room01.wok".into(), make_flat_floor_wok()),
        ("door01.utd".into(), utd),
        ("plc01.utp".into(), utp),
        ("surfacemat.2da".into(), surfacemat),
        ("loadscreens.2da".into(), loadscreens),
        ("genericdoors.2da".into(), genericdoors),
        ("placeables.2da".into(), placeables),
        ("appearance.2da".into(), appearance),
        // Decoy presentation art that `session::plan` MUST NEVER read or probe!
        ("load_synth.tpc".into(), vec![0xDE, 0xAD, 0xBE, 0xEF]),
        ("pfbam01.tpc".into(), vec![1, 2, 3, 4]),
        ("c_drdast.tga".into(), vec![1, 2, 3, 4]),
        ("decoy.tga".into(), vec![1, 2, 3, 4]),
        ("decoy.txi".into(), b"blending additive\n".to_vec()),
        ("decoy.wav".into(), vec![0; 16]),
    ]));

    let request = session::Request::new("k1", "synth", None, 1);
    let anims = Arc::new(sim::motion::AnimTable::stand_in());

    let raw_plan = session::plan(&files, &request, Arc::clone(&anims)).expect("raw synthetic plan");
    let rec = RecordingSource::new(&files);
    let rec_plan = session::plan(&rec, &request, anims).expect("recorded synthetic plan");

    let disallowed = rec.disallowed_reads();
    assert!(
        disallowed.is_empty(),
        "Seam 10 violation: session::plan accessed disallowed presentation assets: {disallowed:?}"
    );
    assert!(
        rec.voice_reads().is_empty(),
        "synthetic plan without voice dialogs should make 0 voice reads"
    );
    assert_eq!(
        rec_plan.facts.load_screen.as_deref(),
        Some("load_table_bmp"),
        "load_screen should come purely from loadscreens.2da without probing load_<module>.tpc"
    );
    assert_eq!(
        raw_plan.level.digest(),
        rec_plan.level.digest(),
        "RecordingSource must preserve bit-exact Plan level digest"
    );
    assert_eq!(
        raw_plan.facts.counts, rec_plan.facts.counts,
        "RecordingSource must preserve bit-exact object counts"
    );
}
