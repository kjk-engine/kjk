//! Approved and proposed data tests for `studio_core` (kjk Studio core,
//! milestone M4 part 1). None of these tests needs Bevy, egui, or a game
//! install.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use level_data::area::{
    AreaFile, BoxRole, CollisionBox, EntryKind, EntryRef, Fixture, Light, LinkKind, NavLink, Prop,
    Source, Sun,
};
use level_data::kinds::{LightKind, Shine};
use level_data::map::{MapFile, MapRoom, RoomSource};
use record::{ModManifest, ModSource, check_level_files};
use studio_core::agent_link::{AgentLinkState, Folders, Use as LinkUse};
use studio_core::area::{
    effect_forward, effect_path, new_effect, new_lamp, new_panel, sun_placed, sun_seen_from,
};
use studio_core::blocks::{self, Block};
use studio_core::bus::{Command, CommandBus, CommandSource};
use studio_core::checks::{self, Check};
use studio_core::clip::Clip;
use studio_core::dialog::{self, Edit as DialogEdit, LinkAt, Side};
use studio_core::editor::{Edit, Editor, Target, UNDO_STEPS};
use studio_core::export::{COOP_SYNC_LIMIT_BYTES, plan_export};
use studio_core::fields::{FieldChange, TSL_PLAIN_LOCK_DIFF};
use studio_core::git::{self, Kind};
use studio_core::import::{import_old_project, import_override_export};
use studio_core::item_props::{self, Property};
use studio_core::items::{self, ItemChange};
use studio_core::journal;
use studio_core::launch::{
    build_test_profile, temp_profile_path, test_saves_folder, write_temp_profile,
};
use studio_core::levels;
use studio_core::nav;
use studio_core::project::{self, Project, TestPlayMode};
use studio_core::recover;
use studio_core::scripts;
use studio_core::settings::{self, AreaChange};
use studio_core::template::{self, Change, Link, Template};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("kjk-studio-core-test-{pid}-{n}-{label}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn sample_project(label: &str, game: &str, module: &str, area: &str) -> (PathBuf, Project) {
    let root = temp_dir(label);
    let folder = root.join("my-adventure");
    let project = Project::new(
        "my-adventure",
        "My Adventure",
        folder,
        game,
        module,
        area,
        git::empty(),
    )
    .expect("create sample project");
    (root, project)
}

fn sample_are(rooms: &[&str]) -> Gff {
    let room_structs = rooms
        .iter()
        .enumerate()
        .map(|(i, name)| GffStruct {
            id: i as u32,
            fields: vec![
                GffField {
                    label: b"RoomName".to_vec(),
                    value: GffValue::ResRef(name.as_bytes().to_vec()),
                },
                GffField {
                    label: b"DisableWeather".to_vec(),
                    value: GffValue::Byte(0),
                },
            ],
        })
        .collect();
    Gff {
        file_type: *b"ARE ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"SunFogOn".to_vec(),
                    value: GffValue::Byte(0),
                },
                GffField {
                    label: b"ChanceRain".to_vec(),
                    value: GffValue::Int(0),
                },
                GffField {
                    label: b"WindPower".to_vec(),
                    value: GffValue::Int(0),
                },
                GffField {
                    label: b"Rooms".to_vec(),
                    value: GffValue::List(room_structs),
                },
            ],
        },
    }
}

fn sample_utp(tag: &str) -> Gff {
    Gff {
        file_type: *b"UTP ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(tag.as_bytes().to_vec()),
                },
                GffField {
                    label: b"OnUsed".to_vec(),
                    value: GffValue::ResRef(Vec::new()),
                },
                GffField {
                    label: b"OnOpen".to_vec(),
                    value: GffValue::ResRef(Vec::new()),
                },
                GffField {
                    label: b"Useable".to_vec(),
                    value: GffValue::Byte(1),
                },
                GffField {
                    label: b"HasInventory".to_vec(),
                    value: GffValue::Byte(0),
                },
                GffField {
                    label: b"Conversation".to_vec(),
                    value: GffValue::ResRef(Vec::new()),
                },
            ],
        },
    }
}

fn sample_utd(tag: &str) -> Gff {
    Gff {
        file_type: *b"UTD ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(tag.as_bytes().to_vec()),
                },
                GffField {
                    label: b"OnOpen".to_vec(),
                    value: GffValue::ResRef(Vec::new()),
                },
                GffField {
                    label: b"OnFailToOpen".to_vec(),
                    value: GffValue::ResRef(Vec::new()),
                },
                GffField {
                    label: b"Conversation".to_vec(),
                    value: GffValue::ResRef(Vec::new()),
                },
            ],
        },
    }
}

fn sample_utt(tag: &str, trigger_type: i32) -> Gff {
    Gff {
        file_type: *b"UTT ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(tag.as_bytes().to_vec()),
                },
                GffField {
                    label: b"Type".to_vec(),
                    value: GffValue::Int(trigger_type),
                },
                GffField {
                    label: b"ScriptOnEnter".to_vec(),
                    value: GffValue::ResRef(Vec::new()),
                },
            ],
        },
    }
}

fn sample_utc(tag: &str) -> Gff {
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
                    label: b"ScriptHeartbeat".to_vec(),
                    value: GffValue::ResRef(Vec::new()),
                },
                GffField {
                    label: b"MaxHitPoints".to_vec(),
                    value: GffValue::Short(40),
                },
            ],
        },
    }
}

fn sample_ute(tag: &str, creature_resrefs: &[&str]) -> Gff {
    let list = creature_resrefs
        .iter()
        .enumerate()
        .map(|(i, resref)| GffStruct {
            id: i as u32,
            fields: vec![GffField {
                label: b"ResRef".to_vec(),
                value: GffValue::ResRef(resref.as_bytes().to_vec()),
            }],
        })
        .collect();
    Gff {
        file_type: *b"UTE ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(tag.as_bytes().to_vec()),
                },
                GffField {
                    label: b"CreatureList".to_vec(),
                    value: GffValue::List(list),
                },
            ],
        },
    }
}

fn sample_light(at: [f32; 3], radius: f32) -> Light {
    Light {
        name: String::new(),
        at,
        colour: [1.0, 0.8, 0.6],
        radius,
        aim: [0.0, 0.0, -1.0],
        cone: 0.4,
        way: [1.0, 0.0, 0.0],
        half: 0.5,
        texture: String::new(),
        reason: "test light".to_string(),
    }
}

fn sample_map(module: &str) -> MapFile {
    MapFile {
        module: module.to_string(),
        title: "Test Map".to_string(),
        base: "danm13".to_string(),
        entry: [0.0, 0.0, 0.0],
        entry_facing: 0.0,
        module_scripts: BTreeMap::new(),
        ja_sky: None,
        rooms: vec![MapRoom {
            source: RoomSource::Kotor {
                model: "m13aa_01a".to_string(),
            },
            from: [0.0, 0.0, 0.0],
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            dry: false,
        }],
    }
}

fn sample_catalog() -> script_ncs::Catalog {
    let nwscript = r#"
int TRUE = 1;
int FALSE = 0;
void AddJournalQuestEntry(string szPlotID, int nState, int bAllowOverrideHigher = FALSE);
void GiveItem(object oItem, object oTarget);
object GetFirstPC();
object GetPCSpeaker();
object GetObjectByTag(string sTag, int nNth = 0);
int GetSkillRank(int nSkill, object oTarget = OBJECT_INVALID);
int GetIsObjectValid(object oObject);
object GetItemPossessedBy(object oCreature, string sItemTag);
int GetNumStackedItems(object oItem);
void SetItemStackSize(object oItem, int nStackSize);
void DestroyObject(object oDestroy, float fDelay = 0.0, int nNoFade = 0, float fDelayUntilFade = 0.0);
void AssignCommand(object oActionSubject, action aActionToAssign);
void ActionOpenDoor(object oDoor);
void ActionCloseDoor(object oDoor);
void ActionUnlockObject(object oTarget);
void SetLocked(object oTarget, int bLocked);
void PlaySound(string sSoundName);
void FloatingTextStringOnCreature(string sStringToDisplay, object oCreatureToFloatAbove, int bBroadcastToFaction = TRUE);
void ActionStartConversation(object oObjectToConverse, string sDialogResRef = "", int bPrivateConversation = FALSE, int nConversationType = 0, int bIgnoreStartRange = FALSE, string sNameObjectToIgnore1 = "", string sNameObjectToIgnore2 = "", string sNameObjectToIgnore3 = "", string sNameObjectToIgnore4 = "", string sNameObjectToIgnore5 = "", string sNameObjectToIgnore6 = "", int bUseLeader = FALSE);
void StartNewModule(string sModuleName, string sWayPoint = "", string sMovie1 = "", string sMovie2 = "", string sMovie3 = "", string sMovie4 = "", string sMovie5 = "", string sMovie6 = "");
int GetLocalBoolean(object oObject, int nIndex);
void SetLocalBoolean(object oObject, int nIndex, int nValue);
void CreateItemOnObject(string sItemTemplate, object oTarget = OBJECT_SELF, int nStackSize = 1);
void GiveGoldToCreature(object oCreature, int nGP);
void AdjustAlignment(object oSubject, int nAlignment, int nShift);
void ChangeToStandardFaction(object oCreatureToChange, int nStandardFaction);
int SKILL_PERSUADE = 3;
int SKILL_COMPUTER_USE = 0;
int SKILL_REPAIR = 4;
int SKILL_SECURITY = 5;
int ALIGNMENT_LIGHT_SIDE = 4;
int ALIGNMENT_DARK_SIDE = 5;
int STANDARD_FACTION_HOSTILE_1 = 1;
"#;
    script_ncs::Catalog::parse(nwscript).expect("parse sample nwscript catalog")
}

/// Weather settings, dry rooms on both installed AREs and new maps, and
/// ambient effects (normalised path, forward vector, pitch/pace bounds,
/// and `areas/<module>.toml` round trip). No installs.
#[test]
fn studio_weather_and_effects() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("weather", "tsl", "danm13", "m13aa");
    let mut editor = Editor::new(project);
    let base_are = sample_are(&["m13aa_01a", "m13aa_02a"]);

    // Valid weather + dry room on an installed level
    editor
        .apply(Edit::Area {
            change: AreaChange::Are("ChanceRain".into(), GffValue::Int(75)),
            base: Some(base_are.clone()),
        })
        .expect("set rain chance");
    editor
        .apply(Edit::Area {
            change: AreaChange::Are("WindPower".into(), GffValue::Int(2)),
            base: None,
        })
        .expect("set wind");
    editor
        .apply(Edit::Area {
            change: AreaChange::DryRoom("m13aa_02a".into(), true),
            base: None,
        })
        .expect("mark dry room");
    // Out-of-range weather refused
    assert!(
        editor
            .apply(Edit::Area {
                change: AreaChange::Are("ChanceRain".into(), GffValue::Int(101)),
                base: None,
            })
            .is_err()
    );
    assert!(
        editor
            .apply(Edit::Area {
                change: AreaChange::Are("WindPower".into(), GffValue::Int(3)),
                base: None,
            })
            .is_err()
    );

    // Ambient effect creation, normalisation, bounds, and forward direction
    let eff = new_effect("", "env\\Fire", [1.0, 2.0, 3.0]);
    assert_eq!(eff.effect, "effects/env/fire.efx");
    let fwd = effect_forward(&eff);
    assert!(
        (fwd[2] - 1.0).abs() < 1e-4,
        "90-deg pitch points straight up"
    );
    editor.apply(Edit::AddEffect(eff)).expect("add effect");
    assert!(
        editor.project.area_file.effects[0]
            .name
            .starts_with("my-adventure.")
    );

    // Pitch past 90 and pace below 0.05s refused
    let mut bad_pitch = new_effect("bad", "env/fire", [0.0; 3]);
    bad_pitch.pitch = 95.0;
    assert!(editor.apply(Edit::AddEffect(bad_pitch)).is_err());

    let mut bad_pace = new_effect("bad2", "env/fire", [0.0; 3]);
    bad_pace.every = 0.01;
    assert!(editor.apply(Edit::AddEffect(bad_pace)).is_err());

    // Dry room flag on a new map
    let map = sample_map("my_map");
    editor
        .project
        .add_map(map, git::empty(), Some(sample_are(&["my_map_01"])))
        .expect("add new map");
    editor
        .apply(Edit::Area {
            change: AreaChange::DryRoom("my_map_01".into(), true),
            base: None,
        })
        .expect("mark new map room dry");
    assert!(editor.project.map.as_ref().expect("map").rooms[0].dry);

    editor.save().expect("save");
    let reopened = Project::open_on(&editor.project.folder, Some("my_map")).expect("reopen map");
    assert!(reopened.map.as_ref().expect("map").rooms[0].dry);
    let reopened_home =
        Project::open_on(&editor.project.folder, Some("danm13")).expect("reopen home");
    assert_eq!(reopened_home.area_file.effects.len(), 1);
    assert_eq!(
        reopened_home.area_file.effects[0].effect,
        effect_path("env/fire")
    );
    let dry = settings::dry_rooms(reopened_home.are.as_ref().expect("are"));
    assert_eq!(dry[1], ("m13aa_02a".to_string(), true));

    let _ = std::fs::remove_dir_all(root);
}

/// Light fitting kinds, room brightness targets, `bake.toml` parsing, and
/// undo/redo of kind and room-level edits. No installs.
#[test]
fn studio_light_rules() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("lights", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);

    // levels read/write round-trip
    let mut targets = BTreeMap::new();
    targets.insert("m13aa_01a".to_string(), 0.42);
    targets.insert("m13aa_02a".to_string(), 0.75);
    let text = levels::write_levels(None, &targets, "room brightness");
    let back = levels::read_levels(&text);
    assert!((back["m13aa_01a"] - 0.42).abs() < 1e-3);
    assert!((back["m13aa_02a"] - 0.75).abs() < 1e-3);

    // plain_file rejects traversal
    assert!(levels::plain_file("levels/danm13.txt"));
    assert!(!levels::plain_file("../../outside.txt"));
    assert!(!levels::plain_file("/etc/passwd"));

    // bake_entry reads module entry and rejects unsafe levels path
    let bake_toml =
        "[default]\nshare = 0.5\n[modules.danm13]\nlevels = \"levels/danm13.txt\"\neven = false\n";
    let entry = levels::bake_entry(bake_toml, "danm13");
    assert!(entry.own);
    assert_eq!(entry.levels_file().expect("ok"), Some("levels/danm13.txt"));
    assert!(!entry.even);

    // SetKind + SetLevel + undo + save round-trip
    let kind = LightKind {
        texture: "PLC_BED1".to_string(),
        on: Fixture::Placeable,
        shine: Some(Shine {
            form: "point".to_string(),
            colour: [1.0, 0.9, 0.8],
            reach: 4.0,
            strength: 1.2,
            cone: 0.0,
            line: false,
            gather: false,
            off: None,
            bright: false,
            longest: None,
            tint: false,
            always: false,
            grow: false,
            dark: false,
            lift: None,
            door: false,
        }),
        reason: "brighter bunk light".to_string(),
    };
    editor.apply(Edit::SetKind(kind.clone())).expect("set kind");
    assert_eq!(editor.project.kinds[0].texture, "plc_bed1");
    editor
        .apply(Edit::SetLevel("m13aa_01a".into(), Some(0.65)))
        .expect("set room level");
    assert!(editor.undo());
    assert!(editor.project.levels.is_empty());
    assert!(editor.undo());
    assert!(editor.project.kinds.is_empty());
    assert!(editor.redo());
    assert!(editor.redo());

    editor.save().expect("save");
    let reopened = Project::open(&editor.project.folder).expect("reopen");
    assert_eq!(reopened.kinds.len(), 1);
    assert_eq!(reopened.kinds[0].texture, "plc_bed1");
    assert!((reopened.levels["m13aa_01a"] - 0.65).abs() < 1e-4);

    let _ = std::fs::remove_dir_all(root);
}

/// Placed lights: add, move, turn (normalised aim and rotated strip `way`
/// per finding 71), negative cone/half refused, duplicate, delete, undo.
/// No installs.
#[test]
fn studio_fitted_lights() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("fitted_lights", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);

    // Negative cone and negative half refused (finding 71)
    let mut bad_cone = sample_light([1.0, 2.0, 3.0], 5.0);
    bad_cone.cone = -0.1;
    assert!(editor.apply(Edit::AddLight(bad_cone)).is_err());

    let mut bad_half = sample_light([1.0, 2.0, 3.0], 5.0);
    bad_half.half = -0.5;
    assert!(editor.apply(Edit::AddLight(bad_half)).is_err());

    // Straight-down spotlight turned 90 deg keeps unit aim and rotates strip way (finding 71)
    let light = sample_light([1.0, 2.0, 3.0], 5.0);
    editor.apply(Edit::AddLight(light)).expect("add light");
    editor
        .apply(Edit::Turn(Target::Light(0), 90.0))
        .expect("turn light");
    let turned = &editor.project.area_file.lights[0];
    let aim_len = (turned.aim[0].powi(2) + turned.aim[1].powi(2) + turned.aim[2].powi(2)).sqrt();
    assert!((aim_len - 1.0).abs() < 1e-4, "aim must stay normalised");
    assert!(turned.aim[1] > 0.99 && turned.aim[2].abs() < 1e-4);
    assert!(
        turned.way[1].abs() > 0.99 && turned.way[0].abs() < 1e-4,
        "strip way rotated by +90 deg"
    );

    // Fitted light is read-only
    editor
        .seen_lights
        .push((sample_light([0.0; 3], 4.0), "room".into()));
    assert!(
        editor
            .apply(Edit::Move(Target::Fitted(0), [1.0, 0.0, 0.0]))
            .is_err()
    );

    // Duplicate + Delete + Undo
    editor
        .apply(Edit::Duplicate(Target::Light(0)))
        .expect("dup");
    assert_eq!(editor.project.area_file.lights.len(), 2);
    assert_ne!(
        editor.project.area_file.lights[0].name,
        editor.project.area_file.lights[1].name
    );
    editor.apply(Edit::Delete(Target::Light(1))).expect("del");
    assert_eq!(editor.project.area_file.lights.len(), 1);
    assert!(editor.undo());
    assert_eq!(editor.project.area_file.lights.len(), 2);

    editor.save().expect("save");
    let reopened = Project::open(&editor.project.folder).expect("reopen");
    assert_eq!(reopened.area_file.lights.len(), 2);

    let _ = std::fs::remove_dir_all(root);
}

/// Navigation mesh edits: walkable and floor box tops join nav faces,
/// blockers cut them away, box roles round-trip in `areas/<module>.toml`,
/// and link geometry checks enforce jump rise and drop direction.
/// No installs.
#[test]
fn studio_nav_edits() {
    approved_tests::init_stage_plugins();
    let floor = vec![
        [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0]],
        [[0.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0]],
    ];
    let boxes = vec![
        CollisionBox {
            name: "my-adventure.walk-1".into(),
            centre: [2.0, 2.0, 0.5],
            size: [2.0, 2.0, 1.0],
            yaw: 0.0,
            role: BoxRole::Walkable,
        },
        CollisionBox {
            name: "my-adventure.block-1".into(),
            centre: [7.0, 7.0, 0.0],
            size: [2.0, 2.0, 1.0],
            yaw: 0.0,
            role: BoxRole::Block,
        },
        CollisionBox {
            name: "my-adventure.floor-1".into(),
            centre: [12.0, 2.0, 0.0],
            size: [2.0, 2.0, 0.2],
            yaw: 0.0,
            role: BoxRole::Floor,
        },
    ];
    let edited = nav::edited(floor, &boxes);
    // Top of walkable + top of floor added (4 triangles) and blocker region cut out
    assert!(edited.iter().any(|tri| (tri[0][2] - 1.0).abs() < 1e-4));
    assert!(
        !edited.iter().any(|tri| {
            let cx = (tri[0][0] + tri[1][0] + tri[2][0]) / 3.0;
            let cy = (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0;
            (6.0..=8.0).contains(&cx) && (6.0..=8.0).contains(&cy)
        }),
        "blocker interior must be cut out"
    );

    // NavLink geometry validation (D6: plain jump limit 1.27 m, drop downward)
    let ok_jump = NavLink {
        name: "my-adventure.j1".into(),
        kind: LinkKind::Jump,
        from: [0.0, 0.0, 0.0],
        to: [2.0, 0.0, 1.0],
    };
    assert!(nav::link_problem(&ok_jump).is_none());
    // Downward jumps of any drop height are allowed (matching level_data::NavLink::check)
    let down_jump = NavLink {
        name: "my-adventure.j_down".into(),
        kind: LinkKind::Jump,
        from: [0.0, 0.0, 3.0],
        to: [3.0, 0.0, 1.0],
    };
    assert!(
        nav::link_problem(&down_jump).is_none(),
        "downward jump should be accepted: {:?}",
        nav::link_problem(&down_jump)
    );
    // Zero-length links (from == to) must be rejected
    let zero_link = NavLink {
        name: "my-adventure.j_zero".into(),
        kind: LinkKind::Jump,
        from: [1.0, 2.0, 0.0],
        to: [1.0, 2.0, 0.0],
    };
    assert!(
        nav::link_problem(&zero_link).is_some(),
        "zero-length link must be rejected"
    );
    let high_jump = NavLink {
        to: [2.0, 0.0, 2.0],
        ..ok_jump
    };
    assert!(nav::link_problem(&high_jump).is_some());
    let up_drop = NavLink {
        name: "my-adventure.d1".into(),
        kind: LinkKind::Drop,
        from: [0.0, 0.0, 0.0],
        to: [2.0, 0.0, 0.5],
    };
    assert!(nav::link_problem(&up_drop).is_some());
}

/// File-name, project-name, and resource-name validation, including Windows
/// reserved device names (finding 84) and refusing unsafe template or
/// conversation names on save with nothing written. No installs.
#[test]
fn studio_file_names() {
    approved_tests::init_stage_plugins();
    for reserved in [
        "con", "CON", "nul", "aux", "prn", "com1", "com9", "lpt1", "lpt9",
    ] {
        assert!(!studio_core::valid_name(reserved), "{reserved} valid_name");
        assert!(
            studio_core::file_name_problem(reserved).is_some(),
            "{reserved} file_name_problem"
        );
        assert!(
            !studio_core::resource_name(reserved),
            "{reserved} resource_name"
        );
        assert!(!studio_core::one_file(reserved), "{reserved} one_file");
    }
    assert!(studio_core::resource_name("k_hmis_talk6-8"));
    assert!(studio_core::resource_name("k_pkor_!knexcav"));
    assert!(!studio_core::resource_name("../escape"));
    assert!(!studio_core::resource_name("has space"));
    assert!(!studio_core::one_file("a/b"));
    assert!(!studio_core::one_file("C:foo"));

    // Unsafe template or conversation name blocks save with nothing written
    let (root, mut project) = sample_project("bad_names", "k1", "danm13", "m13aa");
    project.templates.insert(
        "../outside".into(),
        Template {
            restype: ResType::UTP,
            from: "x".into(),
            gff: sample_utp("x"),
        },
    );
    assert!(project.save().is_err());
    assert!(!project.folder.exists());

    // Mixed-case existing files on APFS/NTFS must survive save() and normalize
    // to lowercase when Studio changed them.
    let (case_root, mut made) = sample_project("mixed_case_save", "k1", "ebo_m12aa", "m12aa");
    let npc = |tag: &str| Template {
        restype: ResType::UTC,
        from: "mynpc".into(),
        gff: sample_utc(tag),
    };
    let solid = |name: &str| CollisionBox {
        name: name.into(),
        centre: [0.0; 3],
        size: [1.0; 3],
        yaw: 0.0,
        role: BoxRole::Solid,
    };
    made.templates.insert("mynpc".into(), npc("OLD_NPC"));
    made.area_file.boxes.push(solid("test-mod.box-1"));
    made.save().expect("save the mod");
    let ov_dir = made.folder.join("override");
    let areas_dir = made.folder.join("areas");
    for (dir, small, mixed) in [
        (&ov_dir, "mynpc.utc", "MyNpc.utc"),
        (&ov_dir, "m12aa.git", "M12AA.git"),
        (&areas_dir, "ebo_m12aa.toml", "EBO_M12AA.toml"),
    ] {
        std::fs::rename(dir.join(small), dir.join(mixed)).expect("rename to mixed case");
    }
    let mut case_proj = Project::open(&made.folder).expect("open the mixed-case mod");
    case_proj.templates.insert("mynpc".into(), npc("NEW_NPC"));
    case_proj.area_file.boxes.push(solid("test-mod.box-2"));
    git::add(&mut case_proj.git, Kind::Waypoint, "wp_new", [0.0; 3], 0.0);
    let left = case_proj.save().expect("save preserves mixed-case files");
    assert_eq!(left, Vec::<String>::new());
    let ov_names: Vec<String> = std::fs::read_dir(&ov_dir)
        .expect("read override")
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    assert!(
        ov_names.contains(&"mynpc.utc".to_string()),
        "mynpc.utc must survive and be lowercase: {ov_names:?}"
    );
    assert!(
        ov_names.contains(&"m12aa.git".to_string()),
        "m12aa.git must survive and be lowercase: {ov_names:?}"
    );
    assert!(
        !ov_names.contains(&"MyNpc.utc".to_string()),
        "MyNpc.utc must not remain beside mynpc.utc: {ov_names:?}"
    );
    let area_names: Vec<String> = std::fs::read_dir(&areas_dir)
        .expect("read areas")
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    assert!(
        area_names.contains(&"ebo_m12aa.toml".to_string()),
        "ebo_m12aa.toml must survive and be lowercase: {area_names:?}"
    );
    let reopened = Project::open(&case_proj.folder).expect("reopen mixed-case project");
    let npc = reopened.templates.get("mynpc").expect("mynpc reopened");
    assert_eq!(npc.gff.root.bytes("Tag"), Some(b"NEW_NPC".as_slice()));
    assert_eq!(reopened.area_file.boxes.len(), 2);

    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(case_root);
}

/// Agent-link command refusals, folder path containment (including rejecting
/// dangling symlinks inside allowed folders per finding 3), inbox set-aside,
/// per-state `keep_inbox` (finding 46), and batch guard / 200-step batch
/// joining (finding 47). No installs.
#[test]
fn agent_link_limits() {
    approved_tests::init_stage_plugins();
    assert!(studio_core::agent_link::refusal(&["ui", "confirm", "save"]).is_some());
    assert!(studio_core::agent_link::refusal(&["recover"]).is_some());
    assert!(studio_core::agent_link::refusal(&["recover", "discard"]).is_some());
    assert!(studio_core::agent_link::refusal(&["keys", "set", "undo", "z"]).is_some());
    assert!(studio_core::agent_link::refusal(&["select", "sun"]).is_none());

    let root = temp_dir("agent_link");
    let link_dir = root.join("link");
    let proj_dir = root.join("project");
    let exports_dir = root.join("exports");
    #[cfg(unix)]
    let outside = root.join("outside.txt");
    std::fs::create_dir_all(&link_dir).expect("mkdir link");
    std::fs::create_dir_all(&proj_dir).expect("mkdir proj");
    std::fs::create_dir_all(&exports_dir).expect("mkdir exports");
    let folders = Folders {
        link: Some(link_dir.clone()),
        project: Some(proj_dir.clone()),
        exports: Some(exports_dir.clone()),
        bakes: None,
    };

    assert!(
        studio_core::agent_link::check(&link_dir.join("clip.txt"), LinkUse::Write, &folders)
            .is_ok()
    );
    assert!(
        studio_core::agent_link::check(&proj_dir.join("clip.txt"), LinkUse::Write, &folders)
            .is_err()
    );
    assert!(
        studio_core::agent_link::check(&proj_dir.join("a.nss"), LinkUse::Read, &folders).is_ok()
    );
    assert!(studio_core::agent_link::check(&exports_dir, LinkUse::Export, &folders).is_err());
    assert!(
        studio_core::agent_link::check(&exports_dir.join("my-mod"), LinkUse::Export, &folders)
            .is_ok()
    );

    // Finding 3: dangling symlink planted inside allowed folder MUST be rejected
    #[cfg(unix)]
    {
        let dangling = link_dir.join("dangling.txt");
        std::os::unix::fs::symlink(&outside, &dangling).expect("create dangling symlink");
        assert!(
            studio_core::agent_link::check(&dangling, LinkUse::Write, &folders).is_err(),
            "dangling symlink inside allowed folder must be refused"
        );
    }

    // set_aside moves inbox.txt -> inbox-old.txt unless keep_inbox is true
    std::fs::write(link_dir.join("inbox.txt"), "save\n").expect("write inbox");
    assert!(studio_core::agent_link::set_aside(&link_dir, false).expect("set_aside"));
    assert!(!link_dir.join("inbox.txt").exists());
    assert!(link_dir.join("inbox-old.txt").exists());
    std::fs::write(link_dir.join("inbox.txt"), "save\n").expect("write inbox 2");
    assert!(!studio_core::agent_link::set_aside(&link_dir, true).expect("keep_inbox"));
    assert!(link_dir.join("inbox.txt").exists());

    // Finding 46 & 47: AgentLinkState keeps keep_inbox in state, enforces
    // stopped-batch guard ahead of camera/begin, refuses nested begin, and
    // joins batches at UNDO_STEPS (200) via State::id.
    let mut state = AgentLinkState::new(true);
    assert!(state.keep_inbox);
    state.begin_batch(10).expect("begin");
    assert!(
        state.allow_command(&["begin"]).is_err(),
        "nested begin refused"
    );
    state.record_error("bad coord");
    assert!(
        state.allow_command(&["camera", "0", "0", "0"]).is_err(),
        "camera blocked after batch error"
    );
    assert!(
        state.allow_command(&["begin"]).is_err(),
        "begin blocked after batch error"
    );
    assert!(state.allow_command(&["end"]).is_ok());
    let (start_id, err) = state.end_batch().expect("end");
    assert_eq!(start_id, 10);
    assert!(err.is_some());

    // Batch joining at UNDO_STEPS = 200
    let (proot, proj) = sample_project("batch200", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(proj);
    for i in 0..UNDO_STEPS {
        editor
            .apply(Edit::SetLevel(format!("r{i}"), Some(0.5)))
            .expect("fill undo stack");
    }
    assert_eq!(editor.undo_depth(), UNDO_STEPS);
    let mut bus = CommandBus::new(false);
    bus.run_agent_line(&mut editor, "begin")
        .expect("begin at 200");
    bus.run_agent_line(&mut editor, "add box 0 0 0 1 1 1")
        .expect("box 1");
    bus.run_agent_line(&mut editor, "add box 3 0 0 1 1 1")
        .expect("box 2");
    bus.run_agent_line(&mut editor, "end").expect("end at 200");
    assert_eq!(editor.project.area_file.boxes.len(), 2);
    assert!(
        editor.undo(),
        "one undo reverts entire batch even at UNDO_STEPS"
    );
    assert_eq!(editor.project.area_file.boxes.len(), 0);

    // Mid-batch parse error and refused command must stop remaining lines in the batch
    bus.run_agent_line(&mut editor, "begin")
        .expect("begin parse-error batch");
    bus.run_agent_line(&mut editor, "add box 0 0 0 1 1 1")
        .expect("first box before parse error");
    assert!(
        bus.run_agent_line(&mut editor, "add box bad_float 0 0 1 1 1")
            .is_err(),
        "bad float fails parse"
    );
    let skipped = bus
        .run_agent_line(&mut editor, "add box 5 0 0 1 1 1")
        .expect_err("line after mid-batch parse error must be skipped");
    assert!(
        skipped.contains("Skipped"),
        "expected skipped error, got: {skipped}"
    );
    assert!(
        bus.run_agent_line(&mut editor, "end").is_err(),
        "end reports batch stopped on error"
    );
    assert_eq!(
        editor.project.area_file.boxes.len(),
        1,
        "only the command before the parse error ran"
    );
    assert!(editor.undo());
    assert_eq!(editor.project.area_file.boxes.len(), 0);

    // Mid-batch refused command (`recover`) must also stop the batch
    bus.run_agent_line(&mut editor, "begin")
        .expect("begin refusal batch");
    assert!(bus.run_agent_line(&mut editor, "recover").is_err());
    let skipped_refusal = bus
        .run_agent_line(&mut editor, "add box 2 0 0 1 1 1")
        .expect_err("line after refused command must be skipped");
    assert!(skipped_refusal.contains("Skipped"));
    assert!(bus.run_agent_line(&mut editor, "end").is_err());
    assert_eq!(editor.project.area_file.boxes.len(), 0);

    // Batch exceeding UNDO_STEPS (205 edits) must still collapse into 1 undo step
    bus.run_agent_line(&mut editor, "begin")
        .expect("begin 205-edit batch");
    for i in 0..205 {
        let line = format!("add box {i} 0 0 1 1 1");
        bus.run_agent_line(&mut editor, &line)
            .expect("add box in large batch");
    }
    bus.run_agent_line(&mut editor, "end")
        .expect("end 205-edit batch");
    assert_eq!(editor.project.area_file.boxes.len(), 205);
    assert!(
        editor.undo(),
        "one undo must revert all 205 edits of a large batch"
    );
    assert_eq!(editor.project.area_file.boxes.len(), 0);

    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(proot);
}

/// New map recipe creation, room addition, entry placement, module scripts,
/// Jedi Academy sky, save/reopen round-trip in `maps/<module>.toml`, and
/// refusing invalid map names. No installs.
#[test]
fn studio_new_map() {
    approved_tests::init_stage_plugins();
    let root = temp_dir("new_map");
    let map = sample_map("my_hangar");
    let project = Project::new_map(
        "hangar-mod",
        "Hangar Mod",
        root.join("hangar-mod"),
        "k1",
        map,
        git::empty(),
        Some(sample_are(&["my_hangar_01"])),
    )
    .expect("create new map project");
    let mut editor = Editor::new(project);
    editor
        .apply(Edit::AddRoom(MapRoom {
            source: RoomSource::Kotor {
                model: "m13aa_02a".into(),
            },
            from: [0.0; 3],
            position: [15.0, 0.0, 0.0],
            yaw: 90.0,
            dry: false,
        }))
        .expect("add room");
    editor
        .apply(Edit::Move(Target::Entry, [2.0, 3.0, 0.0]))
        .expect("move entry");
    editor
        .apply(Edit::Turn(Target::Entry, 180.0))
        .expect("turn entry");
    editor
        .apply(Edit::Area {
            change: AreaChange::ModuleScript("Mod_OnModLoad".into(), "my_onload".into()),
            base: None,
        })
        .expect("set module script");
    editor
        .apply(Edit::Area {
            change: AreaChange::JaSky(Some("textures/skies/hoth".into())),
            base: None,
        })
        .expect("set ja sky");
    editor.save().expect("save");

    let reopened = Project::open(&editor.project.folder).expect("reopen");
    let m = reopened.map.as_ref().expect("map");
    assert_eq!(m.rooms.len(), 2);
    assert_eq!(m.entry, [2.0, 3.0, 0.0]);
    assert_eq!(m.entry_facing, 180.0);
    assert_eq!(
        m.module_scripts.get("Mod_OnModLoad").map(String::as_str),
        Some("my_onload")
    );
    assert_eq!(m.ja_sky.as_deref(), Some("textures/skies/hoth"));

    // Invalid map names (>12 chars or capitals) refused
    let mut too_long = sample_map("thirteenchars");
    assert!(too_long.check().is_err());
    too_long.module = "MyMap".into();
    assert!(too_long.check().is_err());

    let _ = std::fs::remove_dir_all(root);
}

/// Room yaw edited and persisted in `maps/<module>.toml`, plus turning a
/// synthetic room model through `fmt_odyssey::mdl::turned`. No installs.
#[test]
fn studio_turned_rooms() {
    approved_tests::init_stage_plugins();
    let root = temp_dir("turned_rooms");
    let project = Project::new_map(
        "turn-mod",
        "Turn Mod",
        root.join("turn-mod"),
        "k1",
        sample_map("turn_map"),
        git::empty(),
        None,
    )
    .expect("create");
    let mut editor = Editor::new(project);
    editor
        .apply(Edit::Turn(Target::Room(0), 270.0))
        .expect("turn room");
    editor.save().expect("save");
    let reopened = Project::open(&editor.project.folder).expect("reopen");
    assert_eq!(reopened.map.as_ref().expect("map").rooms[0].yaw, 270.0);

    let _ = std::fs::remove_dir_all(root);
}

/// Multi-selection, group move/turn/duplicate/delete, and `apply_run`
/// coalescing (including finding 74: save ends the current edit run).
/// No installs.
#[test]
fn studio_selection() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("selection", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);
    let mk_box = |x: f32| CollisionBox {
        name: String::new(),
        centre: [x, 0.0, 0.0],
        size: [1.0, 1.0, 1.0],
        yaw: 0.0,
        role: BoxRole::Solid,
    };
    editor.apply(Edit::AddBox(mk_box(0.0))).expect("box 0");
    editor.apply(Edit::AddBox(mk_box(4.0))).expect("box 1");
    editor.select_all(vec![Target::Box(0), Target::Box(1)]);
    assert_eq!(editor.selection_centre(), Some([2.0, 0.0, 0.0]));

    let moves = editor.moves_by([1.0, 2.0, 0.0]);
    editor.apply_many(moves).expect("move both");
    assert_eq!(editor.project.area_file.boxes[0].centre, [1.0, 2.0, 0.0]);
    assert_eq!(editor.project.area_file.boxes[1].centre, [5.0, 2.0, 0.0]);

    // apply_run coalesces within RUN_GAP and splits after save (finding 74)
    let depth_before = editor.undo_depth();
    editor
        .apply_run(
            "box0.x",
            Duration::from_millis(100),
            Edit::Move(Target::Box(0), [2.0, 2.0, 0.0]),
        )
        .expect("run 1");
    editor
        .apply_run(
            "box0.x",
            Duration::from_millis(200),
            Edit::Move(Target::Box(0), [3.0, 2.0, 0.0]),
        )
        .expect("run 2 joins");
    assert_eq!(editor.undo_depth(), depth_before + 1);

    editor.save().expect("save ends run");
    assert!(!editor.unsaved());
    editor
        .apply_run(
            "box0.x",
            Duration::from_millis(300),
            Edit::Move(Target::Box(0), [4.0, 2.0, 0.0]),
        )
        .expect("run 3 after save starts new step");
    assert_eq!(editor.undo_depth(), depth_before + 2);
    assert!(editor.undo());
    assert!(
        !editor.unsaved(),
        "undo after post-save edit returns cleanly to saved state (finding 74)"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Area sun placement, turning around `level_middle`, exclusion from
/// multi-selection move/copy/centre, and `project_sun_args` NaN guard
/// (finding 84). No installs.
#[test]
fn studio_sun() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("sun", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);
    editor.level_middle = [10.0, 10.0, 0.0];
    let sun = Sun {
        at: [110.0, 10.0, 100.0],
        colour: [1.0, 0.95, 0.9],
        multiplier: 1.5,
        radius: 300.0,
    };
    editor
        .apply(Edit::SetSun(Some(sun.clone())))
        .expect("set sun");
    let (bearing, height, dist) = sun_seen_from(&sun, editor.level_middle);
    assert!(bearing.abs() < 1e-3);
    assert!((height - 45.0).abs() < 1e-2);
    let placed = sun_placed(
        &sun,
        editor.level_middle,
        (90.0, height, dist),
        &collision::trig::sin_cos_deg,
    );
    assert!((placed.at[0] - 10.0).abs() < 1e-2);
    assert!(placed.at[1] > 100.0);

    // Sun cannot be moved directly; excluded from selection centre with a box
    assert!(editor.apply(Edit::Move(Target::Sun, [0.0; 3])).is_err());
    editor
        .apply(Edit::AddBox(CollisionBox {
            name: String::new(),
            centre: [5.0, 5.0, 0.0],
            size: [1.0; 3],
            yaw: 0.0,
            role: BoxRole::Solid,
        }))
        .expect("add box");
    editor.select_all(vec![Target::Box(0), Target::Sun]);
    assert_eq!(editor.selection_centre(), Some([5.0, 5.0, 0.0]));
    let clip = Clip::of(&editor.project, &editor.selection(), [5.0, 5.0, 0.0]);
    assert_eq!(clip.area.boxes.len(), 1);
    assert!(clip.area.sun.is_none());

    // Finding 84: NaN sun returns None from project_sun_args
    assert!(levels::project_sun_args(&sun, editor.level_middle).is_some());
    let nan_sun = Sun {
        at: [f32::NAN, 0.0, 0.0],
        ..sun
    };
    assert!(levels::project_sun_args(&nan_sun, editor.level_middle).is_none());

    let _ = std::fs::remove_dir_all(root);
}

/// Project save/reopen round-trip covering GIT objects (including moving
/// doors), props, panels, boxes, lights, lamps, effects, and validation
/// refusals. No installs.
#[test]
fn studio_round_trip() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("round_trip", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);

    // Doors can be added and moved cleanly
    editor
        .apply(Edit::AddObject {
            kind: Kind::Door,
            template: "dan_door01".into(),
            position: [1.0, 2.0, 0.0],
            facing: 45.0,
            base: None,
        })
        .expect("add door");
    editor
        .apply(Edit::Move(Target::Object(Kind::Door, 0), [4.0, 5.0, 0.0]))
        .expect("move door");

    // Box thinner than 2 cm is refused
    assert!(
        editor
            .apply(Edit::AddBox(CollisionBox {
                name: String::new(),
                centre: [0.0; 3],
                size: [0.01, 1.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Solid,
            }))
            .is_err()
    );

    editor
        .apply(Edit::AddProp(Prop {
            name: String::new(),
            source: Source::Kotor,
            model: "plc_crate01".into(),
            position: [2.0, 3.0, 0.0],
            yaw: 15.0,
            scale: 1.0,
            solid: true,
            bounds: Some(([-0.5, -0.5, 0.0], [0.5, 0.5, 1.0])),
        }))
        .expect("add kotor prop");
    editor
        .apply(Edit::AddPanel(new_panel(
            String::new(),
            "nar_wall03",
            [6.0, 0.0, 0.0],
        )))
        .expect("add panel");

    // Tag longer than 32 chars blocks save with nothing written
    let mut bad_git = git::empty();
    let idx = git::add_from(&mut bad_git, Kind::Waypoint, ("wp_1", None), [0.0; 3], 0.0);
    git::set_entry_field(
        &mut bad_git,
        Kind::Waypoint,
        idx,
        "Tag",
        GffValue::String(vec![b'a'; 33]),
    );
    let bad_root = temp_dir("bad_tag");
    let bad_proj = Project::new(
        "bad-tag",
        "Bad",
        bad_root.join("bad-tag"),
        "k1",
        "danm13",
        "m13aa",
        bad_git,
    )
    .expect("proj");
    assert!(bad_proj.save().is_err());
    assert!(!bad_proj.folder.exists());

    editor.save().expect("save");
    let reopened = Project::open(&editor.project.folder).expect("reopen");
    assert_eq!(reopened.area_file.props.len(), 1);
    assert_eq!(reopened.area_file.panels.len(), 1);
    assert_eq!(
        git::entry_at(&reopened.git, Kind::Door, 0)
            .expect("door")
            .position,
        [4.0, 5.0, 0.0]
    );

    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(bad_root);
}

/// `studio_core::scripts::compile_all` compiles scripts with includes AND
/// reports scripts with lexer errors as failed outcomes instead of skipping
/// them (finding 32). No installs.
#[test]
fn studio_project_scripts() {
    approved_tests::init_stage_plugins();
    let dir = temp_dir("scripts");
    let ov_dir = dir.join("override");
    let debug_dir = dir.join(".kjk-studio").join("debug");
    std::fs::create_dir_all(&ov_dir).expect("mkdir override");
    std::fs::write(
        ov_dir.join("inc_helper.nss"),
        "int HelperVal() { return 1; }\n",
    )
    .expect("write inc");
    std::fs::write(
        ov_dir.join("good_script.nss"),
        "#include \"inc_helper\"\nvoid main() { int x = HelperVal(); }\n",
    )
    .expect("write good");
    std::fs::write(
        ov_dir.join("broken_lex.nss"),
        "void main() { string s = \"unclosed string; }\n",
    )
    .expect("write broken");

    let catalog = sample_catalog();
    let results = scripts::compile_all(&ov_dir, &debug_dir, None, &|_| None, &catalog);
    // Include file skipped; good script compiled; lexer error reported!
    assert_eq!(results.len(), 2);
    let good = results
        .iter()
        .find(|r| r.name == "good_script")
        .expect("good");
    assert_eq!(
        good.outcome.as_deref(),
        Ok(debug_dir.join("good_script.ndb").as_path()),
        "good_script writes .ndb to .kjk-studio/debug/"
    );
    assert!(
        debug_dir.join("good_script.ndb").is_file(),
        ".ndb written inside debug folder"
    );
    assert!(
        !ov_dir.join("good_script.ncs").exists(),
        ".ncs must not be written into override/"
    );
    assert!(
        !ov_dir.join("good_script.ndb").exists(),
        ".ndb must not be written into override/"
    );
    let broken = results
        .iter()
        .find(|r| r.name == "broken_lex")
        .expect("broken");
    assert!(
        broken.outcome.is_err(),
        "lexer error must be reported as failed outcome (finding 32)"
    );

    // Optional scratch .ncs folder writes bytecode there without polluting override/
    let scratch_ncs = dir.join("scratch-ncs");
    let with_ncs =
        scripts::compile_all(&ov_dir, &debug_dir, Some(&scratch_ncs), &|_| None, &catalog);
    let good_ncs = with_ncs
        .iter()
        .find(|r| r.name == "good_script")
        .expect("good ncs");
    assert_eq!(
        good_ncs.outcome.as_deref(),
        Ok(scratch_ncs.join("good_script.ncs").as_path())
    );
    assert!(scratch_ncs.join("good_script.ncs").is_file());
    assert!(!ov_dir.join("good_script.ncs").exists());

    let _ = std::fs::remove_dir_all(dir);
}

/// Door/trigger linking (finding 4: module default entry sets
/// `LinkedToFlags = 2`), other-area links, trigger outlines, spawn points,
/// and area settings (finding 27: undoing ARE edits deletes stale `.are`
/// file on save). No installs.
#[test]
fn studio_ways_and_settings() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("ways", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);
    let no_read = |_: &str, _: ResType| None;
    let no_taken = |_: &str| false;

    editor
        .apply(Edit::AddObject {
            kind: Kind::Door,
            template: "dan_door01".into(),
            position: [0.0; 3],
            facing: 0.0,
            base: None,
        })
        .expect("add door");

    // Finding 4: linking a door to a module's default entry (empty `to`) writes LinkedToFlags = 2
    editor
        .change_template(
            Target::Object(Kind::Door, 0),
            &Change::Link(Link {
                module: "danm14aa".into(),
                to: String::new(),
                to_door: false,
            }),
            (&no_read, &no_taken),
        )
        .expect("link door to default entry");
    let door_item = git::item(&editor.project.git, Kind::Door, 0).expect("door");
    assert_eq!(
        door_item.uint("LinkedToFlags"),
        Some(2),
        "default-entry link must write LinkedToFlags = 2 (finding 4)"
    );
    let read_back = template::link_of(door_item);
    assert_eq!(read_back.module, "danm14aa");
    assert!(read_back.to.is_empty());

    // LinkedToFlags == 0 reads as unlinked
    let mut zero_flags = door_item.clone();
    git::set_field(&mut zero_flags, "LinkedToFlags", GffValue::Byte(0));
    assert!(!template::link_of(&zero_flags).leads());

    // Finding 27: edit ARE, save (writes override/m13aa.are), undo, save again -> .are deleted!
    let base_are = sample_are(&["m13aa_01a"]);
    editor
        .apply(Edit::Area {
            change: AreaChange::Are("SunFogOn".into(), GffValue::Byte(1)),
            base: Some(base_are),
        })
        .expect("edit are");
    editor.save().expect("save with are");
    let are_path = editor.project.folder.join("override").join("m13aa.are");
    assert!(are_path.is_file());
    assert!(editor.undo());
    assert!(editor.project.are.is_none());
    editor.save().expect("save after undo");
    assert!(
        !are_path.exists(),
        "undoing area settings must remove stale .are on save (finding 27)"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Logic blocks round-trip (`blocks::write` / `blocks::read`) AND routing
/// logic blocks through the command bus so both draft and template event
/// undo together in one step (finding 48). No installs.
#[test]
fn studio_logic_blocks() {
    approved_tests::init_stage_plugins();
    let sample_blocks = vec![
        Block {
            key: "once".to_string(),
            values: Vec::new(),
        },
        Block {
            key: "open_door".to_string(),
            values: vec!["MY_DOOR".to_string()],
        },
    ];
    assert!(blocks::problems(&sample_blocks).is_empty());
    let src = blocks::write(&sample_blocks);
    assert!(blocks::is_blocks(&src));
    let parsed = blocks::read(&src).expect("read back blocks");
    assert_eq!(parsed, sample_blocks);

    // Compile generated script against sample catalog
    let catalog = sample_catalog();
    assert!(script_ncs::compile::compile("kjb_test", src.as_bytes(), &|_| None, &catalog).is_ok());

    // Finding 48: Command::SetBlocks updates both draft and template in 1 undo step
    let (root, project) = sample_project("blocks_bus", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);
    editor
        .apply(Edit::AddObject {
            kind: Kind::Placeable,
            template: "plc_box01".into(),
            position: [0.0; 3],
            facing: 0.0,
            base: None,
        })
        .expect("add placeable");
    let utp_bytes = sample_utp("box").write();
    let read = |name: &str, rt: ResType| {
        (name == "plc_box01" && rt == ResType::UTP).then(|| utp_bytes.clone())
    };
    let taken = |_: &str| false;

    let mut bus = CommandBus::new(false);
    bus.dispatch_with_install(
        &mut editor,
        CommandSource::Window,
        Command::SetBlocks {
            target: Target::Object(Kind::Placeable, 0),
            event: "OnUsed".into(),
            script_name: "kjb_box".into(),
            blocks: sample_blocks,
        },
        (&read, &taken),
    )
    .expect("set blocks via bus");
    assert!(editor.drafts.contains_key("kjb_box"));
    assert_eq!(editor.project.templates.len(), 1);

    assert!(editor.undo(), "single undo reverts both draft and template");
    assert!(!editor.drafts.contains_key("kjb_box"));
    assert!(editor.project.templates.is_empty());

    let _ = std::fs::remove_dir_all(root);
}

/// Conversation editing: add, move, shift, link/unlink (finding 73:
/// `IsChild` set only when a primary link already exists, and `Unlink` /
/// `Delete` promote remaining links so branches stay reachable), and
/// clearing stale TSL condition/script fields (finding 31). No installs.
#[test]
fn studio_conversations() {
    approved_tests::init_stage_plugins();
    let mut dlg = dialog::empty();
    let e0 = dialog::apply(&mut dlg, &DialogEdit::Add { under: None })
        .expect("add e0")
        .expect("node");
    let r0 = dialog::apply(&mut dlg, &DialogEdit::Add { under: Some(e0) })
        .expect("add r0")
        .expect("node");
    let e1 = dialog::apply(&mut dlg, &DialogEdit::Add { under: Some(r0) })
        .expect("add e1")
        .expect("node");
    let r1 = dialog::apply(&mut dlg, &DialogEdit::Add { under: Some(e0) })
        .expect("add r1")
        .expect("node");
    assert_eq!(e0, (Side::Entry, 0));
    assert_eq!(r0, (Side::Reply, 0));
    assert_eq!(e1, (Side::Entry, 1));
    assert_eq!(r1, (Side::Reply, 1));

    // Finding 31: inject stale TSL condition & action script fields, then edit
    {
        let start_link = match dlg
            .root
            .fields
            .iter_mut()
            .find(|f| f.label == b"StartingList")
        {
            Some(f) => match &mut f.value {
                GffValue::List(items) => &mut items[0],
                _ => unreachable!(),
            },
            None => unreachable!(),
        };
        start_link.fields.push(GffField {
            label: b"Not".to_vec(),
            value: GffValue::Byte(1),
        });
        start_link.fields.push(GffField {
            label: b"Active2".to_vec(),
            value: GffValue::ResRef(b"c_old_tsl".to_vec()),
        });
        start_link.fields.push(GffField {
            label: b"Param1".to_vec(),
            value: GffValue::Int(7),
        });
    }
    dialog::apply(
        &mut dlg,
        &DialogEdit::Condition(LinkAt::Start(0), "c_new".into()),
    )
    .expect("replace condition");
    let start_link = &dlg.root.list("StartingList")[0];
    assert_eq!(start_link.resref("Active").as_deref(), Some("c_new"));
    assert!(start_link.get("Not").is_none(), "stale TSL Not cleared");
    assert!(
        start_link.get("Active2").is_none(),
        "stale TSL Active2 cleared"
    );
    assert!(
        start_link.get("Param1").is_none(),
        "stale TSL Param1 cleared"
    );

    {
        let entry0 = match dlg.root.fields.iter_mut().find(|f| f.label == b"EntryList") {
            Some(f) => match &mut f.value {
                GffValue::List(items) => &mut items[0],
                _ => unreachable!(),
            },
            None => unreachable!(),
        };
        entry0.fields.push(GffField {
            label: b"Script2".to_vec(),
            value: GffValue::ResRef(b"a_old_tsl".to_vec()),
        });
        entry0.fields.push(GffField {
            label: b"ActionParam1".to_vec(),
            value: GffValue::Int(42),
        });
    }
    dialog::apply(
        &mut dlg,
        &DialogEdit::Script(Side::Entry, 0, "a_new".into()),
    )
    .expect("replace script");
    let entry0 = &dlg.root.list("EntryList")[0];
    assert_eq!(entry0.resref("Script").as_deref(), Some("a_new"));
    assert!(entry0.get("Script2").is_none(), "stale TSL Script2 cleared");
    assert!(
        entry0.get("ActionParam1").is_none(),
        "stale TSL ActionParam1 cleared"
    );

    // Finding 73: LinkTo e1 from r1 -> already has primary from r0, so IsChild = 1.
    dialog::apply(
        &mut dlg,
        &DialogEdit::LinkTo {
            from: Some(r1),
            to: e1.1,
        },
    )
    .expect("link r1 -> e1");
    let r1_link = &dlg.root.list("ReplyList")[r1.1].list("EntriesList")[0];
    assert_eq!(r1_link.uint("IsChild"), Some(1));

    // Unlink primary r0 -> e1: r1 -> e1 must be promoted to IsChild = 0!
    dialog::apply(
        &mut dlg,
        &DialogEdit::Unlink(LinkAt::From(Side::Reply, r0.1, 0)),
    )
    .expect("unlink primary");
    let r1_link_after = &dlg.root.list("ReplyList")[r1.1].list("EntriesList")[0];
    assert_eq!(
        r1_link_after.uint("IsChild"),
        Some(0),
        "remaining link promoted to primary on Unlink (finding 73)"
    );
}

/// Template edits: door `Change::Script` forks `.utd` (finding 28), trigger
/// & K1 door `Tag` writes to both GIT and template and trigger link sets
/// `.utt` `Type = 1` (finding 29), item property add sets neutral
/// `UpgradeType = 255` (finding 30), and TSL door `OpenLockDC` sets
/// `OpenLockDiff = 4` (finding 33). No installs.
#[test]
fn studio_templates() {
    approved_tests::init_stage_plugins();
    // Finding 28 + 29: K1 door script forks .utd, door & trigger Tag write both GIT + template,
    // trigger link sets Type = 1 on .utt.
    let (root, project) = sample_project("templates_k1", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);
    editor
        .apply(Edit::AddObject {
            kind: Kind::Door,
            template: "dan_door01".into(),
            position: [0.0; 3],
            facing: 0.0,
            base: None,
        })
        .expect("add door");
    editor
        .apply(Edit::AddObject {
            kind: Kind::Trigger,
            template: "dan_trig01".into(),
            position: [5.0, 0.0, 0.0],
            facing: 0.0,
            base: None,
        })
        .expect("add trigger");

    let utd_bytes = sample_utd("door_orig").write();
    let utt_bytes = sample_utt("trig_orig", 0).write(); // Type = 0 (generic)
    let read = |name: &str, rt: ResType| match (name, rt) {
        ("dan_door01", ResType::UTD) => Some(utd_bytes.clone()),
        ("dan_trig01", ResType::UTT) => Some(utt_bytes.clone()),
        _ => None,
    };
    let taken = |_: &str| false;

    // Finding 28: Change::Script on a vanilla door succeeds by forking .utd
    editor
        .change_template(
            Target::Object(Kind::Door, 0),
            &Change::Script("OnOpen".into(), "my_door_open".into()),
            (&read, &taken),
        )
        .expect("door Change::Script must succeed via .utd (finding 28)");
    let door_resref = editor.entry(Kind::Door, 0).expect("door").template;
    let door_tpl = editor
        .project
        .templates
        .get(&door_resref)
        .expect("forked utd");
    assert_eq!(door_tpl.restype, ResType::UTD);
    assert_eq!(
        door_tpl.gff.root.resref("OnOpen").as_deref(),
        Some("my_door_open")
    );

    // Finding 29: Door Tag written to BOTH GIT and .utd
    editor
        .change_template(
            Target::Object(Kind::Door, 0),
            &Change::Tag("MY_K1_DOOR".into()),
            (&read, &taken),
        )
        .expect("door tag");
    assert_eq!(editor.entry(Kind::Door, 0).expect("door").tag, "MY_K1_DOOR");
    let door_tpl = editor.project.templates.get(&door_resref).expect("utd");
    assert_eq!(
        door_tpl
            .gff
            .root
            .bytes("Tag")
            .map(studio_core::game_text)
            .as_deref(),
        Some("MY_K1_DOOR")
    );

    // Finding 29: Trigger Tag writes to both GIT & .utt, and Link sets Type = 1 on .utt
    editor
        .change_template(
            Target::Object(Kind::Trigger, 0),
            &Change::Tag("MY_TRIG".into()),
            (&read, &taken),
        )
        .expect("trigger tag");
    let trig_resref = editor.entry(Kind::Trigger, 0).expect("trig").template;
    assert_eq!(editor.entry(Kind::Trigger, 0).expect("trig").tag, "MY_TRIG");
    let trig_tpl = editor.project.templates.get(&trig_resref).expect("utt");
    assert_eq!(
        trig_tpl
            .gff
            .root
            .bytes("Tag")
            .map(studio_core::game_text)
            .as_deref(),
        Some("MY_TRIG")
    );
    assert_eq!(template::trigger_type(&trig_tpl.gff), Some(0));

    editor
        .change_template(
            Target::Object(Kind::Trigger, 0),
            &Change::Link(Link {
                module: "danm14aa".into(),
                to: "wp_in".into(),
                to_door: false,
            }),
            (&read, &taken),
        )
        .expect("trigger link");
    let trig_tpl = editor.project.templates.get(&trig_resref).expect("utt");
    assert_eq!(
        template::trigger_type(&trig_tpl.gff),
        Some(1),
        "linking trigger must set Type = 1 on .utt (finding 29)"
    );

    // Finding 33: TSL door OpenLockDC also sets OpenLockDiff = 4
    let (tsl_root, tsl_proj) = sample_project("templates_tsl", "tsl", "101per", "101per");
    let mut tsl_editor = Editor::new(tsl_proj);
    tsl_editor
        .apply(Edit::AddObject {
            kind: Kind::Door,
            template: "per_door01".into(),
            position: [0.0; 3],
            facing: 0.0,
            base: None,
        })
        .expect("add tsl door");
    tsl_editor
        .change_template(
            Target::Object(Kind::Door, 0),
            &Change::Field(FieldChange::Number("OpenLockDC".into(), 22.0)),
            (&read, &taken),
        )
        .expect("set tsl lock dc");
    let tsl_door = git::item(&tsl_editor.project.git, Kind::Door, 0).expect("tsl door");
    assert_eq!(tsl_door.uint("OpenLockDC"), Some(22));
    assert_eq!(
        tsl_door.uint("OpenLockDiff"),
        Some(u32::from(TSL_PLAIN_LOCK_DIFF)),
        "TSL door OpenLockDC must also set OpenLockDiff = 4 (finding 33)"
    );

    // Finding 30: item_props::add sets neutral UpgradeType = 255 and does not overwrite upgrade slot
    let mut uti = Gff {
        file_type: *b"UTI ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![GffField {
                label: b"PropertiesList".to_vec(),
                value: GffValue::List(vec![GffStruct {
                    id: 0,
                    fields: vec![
                        GffField {
                            label: b"PropertyName".to_vec(),
                            value: GffValue::Word(1),
                        },
                        GffField {
                            label: b"Subtype".to_vec(),
                            value: GffValue::Word(2),
                        },
                        GffField {
                            label: b"CostTable".to_vec(),
                            value: GffValue::Byte(3),
                        },
                        GffField {
                            label: b"CostValue".to_vec(),
                            value: GffValue::Word(4),
                        },
                        GffField {
                            label: b"Param1".to_vec(),
                            value: GffValue::Byte(255),
                        },
                        GffField {
                            label: b"Param1Value".to_vec(),
                            value: GffValue::Byte(0),
                        },
                        GffField {
                            label: b"ChanceAppear".to_vec(),
                            value: GffValue::Byte(50),
                        },
                        GffField {
                            label: b"UpgradeType".to_vec(),
                            value: GffValue::Byte(3),
                        },
                    ],
                }]),
            }],
        },
    };
    item_props::add(
        &mut uti,
        Property {
            name: 1,
            subtype: 2,
            cost_table: 3,
            value: 9,
            param_table: 255,
            param: 0,
        },
    );
    let props = uti.root.list("PropertiesList");
    assert_eq!(props.len(), 2, "must not overwrite upgrade-gated entry");
    assert_eq!(props[0].uint("UpgradeType"), Some(3));
    assert_eq!(
        props[1].uint("UpgradeType"),
        Some(255),
        "new base property has neutral UpgradeType 255"
    );
    assert_eq!(props[1].uint("ChanceAppear"), Some(100));

    // Windows-1252 byte length check for accented tags in Change::Tag, Change::Link, and Project::save
    let accented = "é".repeat(20); // 20 Windows-1252 bytes, 40 UTF-8 bytes
    tsl_editor
        .change_template(
            Target::Object(Kind::Door, 0),
            &Change::Tag(accented.clone()),
            (&read, &taken),
        )
        .expect("20-char accented tag fits Windows-1252");
    tsl_editor
        .change_template(
            Target::Object(Kind::Door, 0),
            &Change::Link(Link {
                module: "danm13".into(),
                to: accented.clone(),
                to_door: true,
            }),
            (&read, &taken),
        )
        .expect("linking to 20-char accented tag fits Windows-1252");
    assert!(
        tsl_editor.project.problems().is_empty(),
        "20-char accented tag must not fail project validation: {:?}",
        tsl_editor.project.problems()
    );
    tsl_editor
        .save()
        .expect("saving 20-char accented tag succeeds");
    let too_long = "é".repeat(33);
    assert!(
        tsl_editor
            .change_template(
                Target::Object(Kind::Door, 0),
                &Change::Link(Link {
                    module: "danm13".into(),
                    to: too_long,
                    to_door: true,
                }),
                (&read, &taken),
            )
            .is_err(),
        "33-char accented link tag must still be rejected"
    );

    // Finding 29: Edit::AddOther placing a linked trigger with a generic Type=0
    // `.utt` forks `.utt` with Type=1; a Type=1 `.utt` is not forked.
    editor
        .apply(Edit::AddOther {
            module: "ebo_m12aa".into(),
            area: "m12aa".into(),
            base: Some(git::empty()),
            template: "g_tr_gen0".into(),
            trigger_template: Some(sample_utt("GEN0", 0)),
            position: [1.0, 2.0, 0.0],
            tag: "TO_DAN".into(),
            link: Link {
                module: "danm13".into(),
                to: "DEST_ENTRY".into(),
                to_door: false,
            },
        })
        .expect("add other linked trigger with Type=0 utt");
    let other_entry =
        git::entry_at(&editor.project.others["m12aa"].git, Kind::Trigger, 0).expect("other trig");
    assert_ne!(
        other_entry.template, "g_tr_gen0",
        "vanilla Type=0 trigger template must be forked so vanilla is not overwritten"
    );
    let forked_utt = editor
        .project
        .templates
        .get(&other_entry.template)
        .expect("forked other trigger .utt in project.templates");
    assert_eq!(
        template::trigger_type(&forked_utt.gff),
        Some(1),
        "forked other-area trigger .utt must have Type = 1 (transition)"
    );
    let templates_before = editor.project.templates.len();
    editor
        .apply(Edit::AddOther {
            module: "ebo_m12aa".into(),
            area: "m12aa".into(),
            base: None,
            template: "g_tr_trans1".into(),
            trigger_template: Some(sample_utt("TRANS1", 1)),
            position: [4.0, 2.0, 0.0],
            tag: "TO_DAN2".into(),
            link: Link {
                module: "danm13".into(),
                to: "DEST_ENTRY".into(),
                to_door: false,
            },
        })
        .expect("add other linked trigger with Type=1 utt");
    assert_eq!(
        editor.project.templates.len(),
        templates_before,
        "Type=1 trigger template should not be forked unnecessarily"
    );

    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(tsl_root);
}

/// Multi-level projects, reopening on any level, refusing duplicate area
/// resrefs (finding 26), keeping parked `.git` files on save (finding 65),
/// and shared-area resref warning (plan section 5.3). No installs.
#[test]
fn studio_levels() {
    approved_tests::init_stage_plugins();
    let (root, mut project) = sample_project("levels", "k1", "ebo_m12aa", "m12aa");
    // Shared area warning (plan section 5.3)
    let warn = project.shared_area_warning(|area| {
        if area == "m12aa" {
            vec!["ebo_m12aa".into(), "ebo_m40aa".into()]
        } else {
            Vec::new()
        }
    });
    assert!(warn.as_deref().is_some_and(|w| w.contains("ebo_m40aa")));

    // Finding 26: duplicate area resref (ebo_m40aa also uses m12aa) refused!
    assert!(
        project
            .switch_to("ebo_m40aa", || Ok(("m12aa".into(), git::empty())))
            .is_err()
    );

    // Distinct area succeeds
    project
        .switch_to("danm13", || Ok(("m13aa".into(), git::empty())))
        .expect("switch to danm13");
    assert_eq!(project.level_list().len(), 2);
    project.save().expect("save both levels");

    // Both override/m12aa.git (parked) and override/m13aa.git (active) exist (finding 65)
    assert!(project.folder.join("override").join("m12aa.git").is_file());
    assert!(project.folder.join("override").join("m13aa.git").is_file());

    let reopened = Project::open_on(&project.folder, Some("ebo_m12aa")).expect("open home");
    assert_eq!(reopened.module, "ebo_m12aa");
    assert!(reopened.parked.contains_key("danm13"));

    let _ = std::fs::remove_dir_all(root);
}

/// Windows-1252 typed text round-trip on conversations, items, journal,
/// map titles, and GIT tags (finding 84). No installs.
#[test]
fn studio_typed_text() {
    approved_tests::init_stage_plugins();
    let text = "Café — “Revän’s” trail…";
    let bytes = studio_core::game_bytes(text);
    assert_eq!(studio_core::game_text(&bytes), text);

    // GIT Tag decoded through game_text (finding 84)
    let mut g = git::empty();
    let idx = git::add_from(&mut g, Kind::Waypoint, ("wp_1", None), [0.0; 3], 0.0);
    git::set_entry_field(&mut g, Kind::Waypoint, idx, "Tag", GffValue::String(bytes));
    assert_eq!(
        git::entry_at(&g, Kind::Waypoint, idx).expect("wp").tag,
        text
    );

    // Item name + description round-trip
    let base_uti = Gff {
        file_type: *b"UTI ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(b"old".to_vec()),
                },
                GffField {
                    label: b"TemplateResRef".to_vec(),
                    value: GffValue::ResRef(b"old".to_vec()),
                },
            ],
        },
    };
    let mut item = items::new_item(&base_uti, "my_blade").expect("new item");
    items::apply(&mut item, &ItemChange::Name(text.into())).expect("set item name");
    assert_eq!(items::shown(&item).0, text);
}

/// Non-finite (`NaN` / `inf`) numbers refused across every editor operation.
/// No installs.
#[test]
fn studio_real_numbers() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("real_numbers", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);
    editor
        .apply(Edit::AddBox(CollisionBox {
            name: String::new(),
            centre: [0.0; 3],
            size: [1.0; 3],
            yaw: 0.0,
            role: BoxRole::Solid,
        }))
        .expect("add box");
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            editor
                .apply(Edit::Move(Target::Box(0), [bad, 0.0, 0.0]))
                .is_err()
        );
        assert!(editor.apply(Edit::Turn(Target::Box(0), bad)).is_err());
        assert!(editor.apply(Edit::Resize(0, [bad, 1.0, 1.0])).is_err());
        let mut lamp = new_lamp("", "plc_lamp", "", [0.0; 3]);
        lamp.pitch = bad;
        assert!(editor.apply(Edit::AddLamp(lamp)).is_err());
    }
    let _ = std::fs::remove_dir_all(root);
}

/// Placed lamps: whole model defaults to `Fixture::Placeable`, room mesh
/// defaults to `Fixture::Room`, and lamps save/reopen in `areas/<module>.toml`.
/// No installs.
#[test]
fn studio_lamps() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("lamps", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);
    let placeable_lamp = new_lamp("", "plc_lamp01", "", [1.0, 2.0, 3.0]);
    assert_eq!(placeable_lamp.on, Fixture::Placeable);
    let room_lamp = new_lamp("", "m13aa_01a", "lamp_mesh01", [4.0, 5.0, 6.0]);
    assert_eq!(room_lamp.on, Fixture::Room);

    editor
        .apply(Edit::AddLamp(placeable_lamp))
        .expect("add placeable lamp");
    editor
        .apply(Edit::AddLamp(room_lamp))
        .expect("add room lamp");
    editor.save().expect("save");

    let reopened = Project::open(&editor.project.folder).expect("reopen");
    assert_eq!(reopened.area_file.lamps.len(), 2);
    assert_eq!(reopened.area_file.lamps[0].on, Fixture::Placeable);
    assert_eq!(reopened.area_file.lamps[1].on, Fixture::Room);
    let _ = std::fs::remove_dir_all(root);
}

/// Party-post waypoint detection (`git::is_post`). No installs.
#[test]
fn studio_posts() {
    approved_tests::init_stage_plugins();
    for yes in [
        "wp_bastila_01",
        "wp_PC_start",
        "m13_party_02",
        "post_hk47",
        "POST",
    ] {
        assert!(git::is_post(yes), "{yes} should be a post");
    }
    for no in ["wp_bastilamob", "wp_poster", "wp_door_exit", "npc_carthos"] {
        assert!(!git::is_post(no), "{no} should not be a post");
    }
}

/// Quest entry detection in script source (`journal::added_by_source`) and
/// generated entry script (`journal::entry_script`). No installs.
#[test]
fn scripts_that_add_quest_entries() {
    approved_tests::init_stage_plugins();
    let source = r#"
// AddJournalQuestEntry("ignored_comment", 10);
/* AddJournalQuestEntry("ignored_block", 20); */
void main() {
    string dynTag = "var_tag";
    AddJournalQuestEntry(dynTag, 5);
    AddJournalQuestEntry("My_Quest", 10);
}
"#;
    assert_eq!(
        journal::added_by_source(source),
        vec![("my_quest".to_string(), 10)]
    );
    let generated = journal::entry_script("q_step", "my_quest", 30, "Found the tomb.", true);
    assert_eq!(
        journal::added_by_source(&generated),
        vec![("my_quest".to_string(), 30)]
    );
}

/// Conversation skill checks (`checks::condition` / `checks::payment`) for
/// Persuade, Computer Use, Repair, and Security. No installs.
#[test]
fn skill_checks_of_conversations() {
    approved_tests::init_stage_plugins();
    let catalog = sample_catalog();
    let cases = [
        ("persuade", 8, 0, None),
        ("computer", 10, 2, Some("K_COMPUTER_SPIKE")),
        ("repair", 12, 3, Some("K_REPAIR_PART")),
        ("security", 14, 1, Some("g_i_secspike01")),
    ];
    for (skill, score, cost, expected_item) in cases {
        let check = Check {
            skill: skill.to_string(),
            score,
            cost,
        };
        assert!(checks::problem(&check).is_none(), "{skill} check valid");
        let cond = checks::condition(&check).expect("condition");
        assert!(checks::is_condition(&cond));
        assert_eq!(checks::read_condition(&cond), Some(check.clone()));
        assert!(
            script_ncs::compile::compile("kjc_test", cond.as_bytes(), &|_| None, &catalog).is_ok(),
            "{skill} condition compiles"
        );
        if let Some(item_tag) = expected_item {
            let pay = checks::payment(&check, "").expect("payment");
            assert!(pay.contains(item_tag), "{skill} spends {item_tag}");
            assert!(checks::is_payment(&pay));
        }
    }
}

/// Project save + reopen round trip as a valid `engine_api = "0.4"` mod
/// folder with verified `mod.toml` capabilities and `export::plan_export`
/// archive / co-op sync checks. No installs.
#[test]
fn studio_mod_folder_round_trip_and_capabilities() {
    approved_tests::init_stage_plugins();
    let (root, mut project) = sample_project("mod_round_trip", "k1", "danm13", "m13aa");
    project.put_box(CollisionBox {
        name: project.entry_name("box-1"),
        centre: [1.0, 2.0, 0.0],
        size: [2.0, 2.0, 1.0],
        yaw: 0.0,
        role: BoxRole::Solid,
    });
    project.put_prop(Prop {
        name: project.entry_name("ja-prop-1"),
        source: Source::Ja,
        model: "models/map_objects/imperial/crate_h.md3".into(),
        position: [3.0, 0.0, 0.0],
        yaw: 0.0,
        scale: 1.0,
        solid: false,
        bounds: None,
    });
    project.kinds.push(LightKind {
        texture: "plc_bed1".into(),
        on: Fixture::Placeable,
        shine: None,
        reason: "not a lamp".into(),
    });
    project.save().expect("save project");

    // Verify mod.toml parses through ModManifest and passes record::check_level_files
    let manifest_text =
        std::fs::read_to_string(project.folder.join("mod.toml")).expect("read mod.toml");
    let manifest = ModManifest::from_toml(&manifest_text).expect("valid mod.toml");
    assert_eq!(manifest.engine_api, "0.4");
    assert!(manifest.capabilities.assets);
    assert!(manifest.capabilities.areas);
    assert!(manifest.capabilities.lighting);
    assert!(manifest.capabilities.ja_assets);
    assert!(!manifest.capabilities.maps);
    let summary = check_level_files(&manifest, &ModSource::Dir(project.folder.clone()))
        .expect("check_level_files");
    assert!(summary.changes_sim);

    // Reopen round trip matches saved state
    let reopened = Project::open(&project.folder).expect("reopen");
    assert_eq!(reopened.id, project.id);
    assert_eq!(reopened.area_file, project.area_file);
    assert_eq!(reopened.kinds, project.kinds);

    // Export planner passes on small project and accounts for in-mod file symlinks
    let plan = plan_export(&project.folder).expect("plan export");
    assert!(plan.can_pack());
    assert!(plan.warnings.is_empty());

    #[cfg(unix)]
    {
        let payload = vec![0xABu8; 4096];
        let real_asset = project.folder.join("override").join("real_asset.bin");
        let link_asset = project.folder.join("override").join("linked_asset.bin");
        let studio_link = project.folder.join("override").join("studio_leak.toml");
        std::fs::write(&real_asset, &payload).expect("write real asset");
        std::os::unix::fs::symlink(&real_asset, &link_asset).expect("symlink in-mod file");
        std::os::unix::fs::symlink(
            project.folder.join(".kjk-studio").join("project.toml"),
            &studio_link,
        )
        .expect("symlink editor-only file");

        let sym_plan = plan_export(&project.folder).expect("plan export with file symlinks");
        assert!(sym_plan.can_pack());
        let linked = sym_plan
            .entries
            .iter()
            .find(|e| e.rel_path == "override/linked_asset.bin")
            .expect("in-mod file symlink must be included in ExportPlan");
        assert_eq!(linked.bytes, payload.len() as u64);
        assert!(
            !sym_plan
                .entries
                .iter()
                .any(|e| e.rel_path == "override/studio_leak.toml"),
            "symlink to .kjk-studio/ must be skipped matching kjk mod pack"
        );
        let _ = std::fs::remove_file(&link_asset);
        let _ = std::fs::remove_file(&studio_link);
        let _ = std::fs::remove_file(&real_asset);
    }

    // Simulate kept bakes > 64 MiB (using 3 x 22 MiB entries, each <= 32 MiB per-entry limit)
    let bake_dir = project.folder.join("bakes").join("danm13");
    std::fs::create_dir_all(&bake_dir).expect("mkdir bake");
    let chunk = vec![0u8; (COOP_SYNC_LIMIT_BYTES / 3 + 1024 * 1024) as usize];
    for i in 0..3 {
        std::fs::write(bake_dir.join(format!("room_{i}.klm")), &chunk).expect("write bake");
    }
    let big_plan = plan_export(&project.folder).expect("plan big export");
    assert!(big_plan.can_pack());
    assert!(big_plan.has_kept_bakes);
    assert!(
        big_plan
            .warnings
            .iter()
            .any(|w| w.contains("64 MiB") && w.contains("client-only")),
        "expected co-op sync warning suggesting separate client-only mod: {:?}",
        big_plan.warnings
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Opening a second project sequentially in the same process with zero
/// global leakage. No installs.
#[test]
fn studio_two_projects_sequentially_no_global_leak() {
    approved_tests::init_stage_plugins();
    let root = temp_dir("two_projects");
    let p1_dir = root.join("proj-one");
    let p2_dir = root.join("proj-two");

    let mut p1 = Project::new(
        "proj-one",
        "Project One",
        p1_dir.clone(),
        "k1",
        "danm13",
        "m13aa",
        git::empty(),
    )
    .expect("p1");
    p1.put_box(CollisionBox {
        name: p1.entry_name("box-1"),
        centre: [1.0, 0.0, 0.0],
        size: [1.0; 3],
        yaw: 0.0,
        role: BoxRole::Solid,
    });
    p1.save().expect("save p1");

    let mut p2 = Project::new(
        "proj-two",
        "Project Two",
        p2_dir.clone(),
        "tsl",
        "101per",
        "101per",
        git::empty(),
    )
    .expect("p2");
    p2.put_box(CollisionBox {
        name: p2.entry_name("box-1"),
        centre: [9.0, 9.0, 0.0],
        size: [2.0; 3],
        yaw: 45.0,
        role: BoxRole::Walkable,
    });
    p2.save().expect("save p2");

    let e1 = Editor::new(Project::open(&p1_dir).expect("open p1"));
    let e2 = Editor::new(Project::open(&p2_dir).expect("open p2"));
    assert_eq!(e1.project.id, "proj-one");
    assert_eq!(e1.project.game, "k1");
    assert_eq!(e1.project.area_file.boxes[0].centre, [1.0, 0.0, 0.0]);
    assert_eq!(e2.project.id, "proj-two");
    assert_eq!(e2.project.game, "tsl");
    assert_eq!(e2.project.area_file.boxes[0].centre, [9.0, 9.0, 0.0]);

    let _ = std::fs::remove_dir_all(root);
}

/// Ephemeral test-play profile builder (decision D8): the mode with only the
/// game omits `override/` and Workshop, puts required mods in order and project
/// last, writes atomically, and supports base-profile and install-overrides
/// modes plus `studio/test-saves/<mod-id>`. No installs.
#[test]
fn studio_ephemeral_test_play_profile_modes() {
    approved_tests::init_stage_plugins();
    let (root, mut project) = sample_project("test_profile", "k1", "danm13", "m13aa");
    let req_dir = root.join("dep-mod");
    std::fs::create_dir_all(&req_dir).expect("mkdir dep");
    project.requires_mods.push("dep-mod".into());
    let mut req_map = BTreeMap::new();
    req_map.insert("dep-mod".into(), req_dir.clone());

    // CleanInstall mode: override/ and Workshop disabled!
    assert_eq!(project.test_play, TestPlayMode::ActiveProfile);
    project.test_play = TestPlayMode::CleanInstall;
    let clean = build_test_profile(&project, None, &req_map).expect("clean profile");
    assert!(
        !clean.uses_override(),
        "clean test play must omit override/"
    );
    assert!(!clean.uses_workshop(), "clean test play must omit Workshop");
    let last = clean.layers.last().expect("project layer last");
    assert_eq!(last.name, "my-adventure");
    assert_eq!(last.path.as_deref(), Some(project.folder.as_path()));

    // Atomic write & reload
    let home = root.join("kjk-home");
    let env = |k: &str| (k == "KJK_HOME").then(|| home.to_string_lossy().into_owned());
    let prof_path = temp_profile_path(&project.id, env).expect("temp profile path");
    write_temp_profile(&prof_path, &clean).expect("write temp profile");
    let reloaded = vfs::profile::Profile::from_file(&prof_path).expect("reload profile");
    assert_eq!(reloaded, clean);

    // Test-play saves folder helper
    let saves = test_saves_folder(&project.id, env).expect("test saves folder");
    assert!(saves.ends_with("studio/test-saves/my-adventure"));

    // BaseProfile mode strips any pre-existing layer matching project.id
    // (by layer name or by mod.toml id) before appending project.folder last.
    let installed_copy = root.join("installed-copy");
    std::fs::create_dir_all(&installed_copy).expect("mkdir installed copy");
    std::fs::write(installed_copy.join("mod.toml"), project.mod_toml())
        .expect("write installed copy mod.toml");
    let other_mod = root.join("other-mod");
    std::fs::create_dir_all(&other_mod).expect("mkdir other mod");
    let base_profile = vfs::profile::Profile {
        schema_version: vfs::profile::Profile::SCHEMA_VERSION,
        name: "k1cp-base".into(),
        game: vfs::Game::from_key("k1").expect("k1"),
        layers: vec![
            vfs::profile::ProfileLayer {
                name: "install".into(),
                kind: vfs::profile::LayerKind::Install,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            vfs::profile::ProfileLayer {
                name: "other-mod".into(),
                kind: vfs::profile::LayerKind::ModFolder,
                path: Some(other_mod.clone()),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            vfs::profile::ProfileLayer {
                name: "my-adventure".into(),
                kind: vfs::profile::LayerKind::KjkMod,
                path: Some(root.join("my-adventure.kjkmod")),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
            vfs::profile::ProfileLayer {
                name: "custom-alias".into(),
                kind: vfs::profile::LayerKind::ModFolder,
                path: Some(installed_copy.clone()),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            },
        ],
        rules_override: None,
        foundation: vfs::profile::Foundation {
            jedi_academy: Some(false),
            combat_mode: Some("advanced".into()),
            workshop_items: Some(vec!["22".into(), "11".into()]),
            workshop_off: Some(vec!["33".into()]),
        },
        manager: Default::default(),
    };
    project.test_play = TestPlayMode::BaseProfile("k1cp-base".into());
    let based = build_test_profile(&project, Some(&base_profile), &req_map)
        .expect("base profile test play");
    assert!(
        based.layers.iter().any(|l| l.name == "other-mod"),
        "unrelated base profile layer kept"
    );
    assert!(
        !based.layers.iter().any(|l| l.name == "custom-alias"),
        "base profile layer whose mod.toml matches project.id must be stripped"
    );
    let self_layers: Vec<_> = based
        .layers
        .iter()
        .filter(|l| l.name == "my-adventure")
        .collect();
    assert_eq!(
        self_layers.len(),
        1,
        "project.id must appear only once in BaseProfile mode: {:?}",
        based.layers
    );
    assert_eq!(
        based.layers.last().and_then(|l| l.path.as_deref()),
        Some(project.folder.as_path()),
        "project.folder must be mounted last"
    );
    assert_eq!(
        based.foundation, base_profile.foundation,
        "the test play uses the Game setup of its base profile"
    );
    assert!(clean.foundation.is_empty());

    // WithInstallOverrides mode turns override/ and Workshop back on
    project.test_play = TestPlayMode::WithInstallOverrides;
    let modded = build_test_profile(&project, None, &req_map).expect("with overrides");
    assert!(modded.uses_override());
    assert!(modded.uses_workshop());

    // test_play_args emits --stage (not --module) matching kjk play CLI
    let args = studio_core::launch::test_play_args(&prof_path, "ebo_m12aa", None, true);
    assert_eq!(
        args,
        vec![
            "--profile".to_string(),
            prof_path.to_string_lossy().into_owned(),
            "play".to_string(),
            "--stage".to_string(),
            "ebo_m12aa".to_string(),
            "--headless".to_string(),
        ]
    );
    let bake_dir = root.join("bake");
    let bake_args =
        studio_core::launch::test_play_args(&prof_path, "danm13", Some(&bake_dir), false);
    assert_eq!(
        bake_args,
        vec![
            "--profile".to_string(),
            prof_path.to_string_lossy().into_owned(),
            "--bake".to_string(),
            bake_dir.to_string_lossy().into_owned(),
            "play".to_string(),
            "--stage".to_string(),
            "danm13".to_string(),
        ]
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Layered editing of lower-mod entries (decision D19): editing writes a
/// replacement entry of the same name into `areas/<module>.toml`, deleting
/// writes `remove = [...]` (including `"sun"`), and the lower mod's file on
/// disk is never modified. No installs.
#[test]
fn studio_layered_lower_mod_area_edit_and_delete() {
    approved_tests::init_stage_plugins();
    let (root, mut project) = sample_project("layered", "k1", "danm13", "m13aa");
    let lower_dir = root.join("lower-mod");
    let lower_area_path = lower_dir.join("areas").join("danm13.toml");
    let lower_area = AreaFile {
        module: "danm13".into(),
        own_lights: None,
        remove: Vec::new(),
        props: Vec::new(),
        panels: Vec::new(),
        boxes: vec![
            CollisionBox {
                name: "lower-mod.box-keep".into(),
                centre: [0.0, 0.0, 0.0],
                size: [1.0, 1.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Solid,
            },
            CollisionBox {
                name: "lower-mod.box-edit".into(),
                centre: [5.0, 0.0, 0.0],
                size: [1.0, 1.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Solid,
            },
            CollisionBox {
                name: "lower-mod.box-delete".into(),
                centre: [10.0, 0.0, 0.0],
                size: [1.0, 1.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Solid,
            },
        ],
        links: Vec::new(),
        effects: Vec::new(),
        lights: Vec::new(),
        lamps: Vec::new(),
        sun: Some(Sun {
            at: [0.0, 0.0, 200.0],
            colour: [1.0, 1.0, 1.0],
            multiplier: 1.0,
            radius: 300.0,
        }),
    };
    let lower_original_text = lower_area.write();
    std::fs::create_dir_all(lower_area_path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&lower_area_path, &lower_original_text).expect("write lower mod");

    project.lower_area = Some(lower_area.clone());
    assert!(project.is_lower_entry(EntryKind::Box, "lower-mod.box-edit"));

    // Edit lower-mod.box-edit -> writes replacement of same name into project
    project.put_box(CollisionBox {
        name: "lower-mod.box-edit".into(),
        centre: [6.0, 1.0, 0.0],
        size: [2.0, 2.0, 1.0],
        yaw: 0.0,
        role: BoxRole::Walkable,
    });
    // Delete lower-mod.box-delete and sun -> writes remove = [...]
    assert!(project.remove_area_entry(EntryKind::Box, "lower-mod.box-delete"));
    project.set_sun(None);
    project.save().expect("save");

    // Lower mod file untouched!
    assert_eq!(
        std::fs::read_to_string(&lower_area_path).expect("read lower"),
        lower_original_text
    );

    // Project's own areas/danm13.toml holds ONLY replacement + remove entries
    let saved_proj = Project::open(&project.folder).expect("reopen");
    assert_eq!(saved_proj.area_file.boxes.len(), 1);
    assert_eq!(saved_proj.area_file.boxes[0].name, "lower-mod.box-edit");
    assert!(saved_proj.area_file.remove.contains(&EntryRef::Entry(
        EntryKind::Box,
        "lower-mod.box-delete".into()
    )));
    assert!(saved_proj.area_file.remove.contains(&EntryRef::Sun));

    // Merging lower + saved project gives the exact effective area
    let merged = level_data::merge::merge_areas([
        ("lower-mod", &lower_area),
        (saved_proj.id.as_str(), &saved_proj.area_file),
    ])
    .expect("merge")
    .value;
    assert_eq!(merged.boxes.len(), 2);
    assert!(merged.boxes.iter().any(|b| b.name == "lower-mod.box-keep"));
    assert!(
        merged
            .boxes
            .iter()
            .any(|b| b.name == "lower-mod.box-edit" && b.role == BoxRole::Walkable)
    );
    assert!(merged.sun.is_none());

    // Edit::PutLowerBox returns and selects the updated index (not always len - 1)
    let mut ed_layer = Editor::new(project);
    ed_layer
        .apply(Edit::PutLowerBox(CollisionBox {
            name: "lower-mod.box-keep".into(),
            centre: [1.0, 0.0, 0.0],
            size: [1.0, 1.0, 1.0],
            yaw: 0.0,
            role: BoxRole::Solid,
        }))
        .expect("add second box");
    assert_eq!(ed_layer.project.area_file.boxes.len(), 2);
    assert_eq!(ed_layer.selected, Some(Target::Box(1)));
    ed_layer
        .apply(Edit::PutLowerBox(CollisionBox {
            name: "lower-mod.box-edit".into(),
            centre: [7.0, 1.0, 0.0],
            size: [2.0, 2.0, 1.0],
            yaw: 0.0,
            role: BoxRole::Walkable,
        }))
        .expect("update first box in place");
    assert_eq!(
        ed_layer.selected,
        Some(Target::Box(0)),
        "updating box at index 0 must select Target::Box(0)"
    );

    // clip::paste checks lower_area and mints a fresh <mod-id>.* name instead of
    // shadowing a lower-mod entry, and rejects overflowing paste offsets before mutating.
    let foreign_clip = Clip {
        game: "k1".into(),
        centre: [-f32::MAX, 0.0, 0.0],
        entries: Vec::new(),
        templates: Vec::new(),
        area: AreaFile {
            module: "clip".into(),
            boxes: vec![CollisionBox {
                name: "lower-mod.box-keep".into(),
                centre: [0.0; 3],
                size: [1.0; 3],
                yaw: 0.0,
                role: BoxRole::Solid,
            }],
            ..AreaFile::default()
        },
    };
    assert!(
        studio_core::clip::paste(
            &mut ed_layer.project,
            &foreign_clip,
            [f32::MAX, 0.0, 0.0],
            &|_| false
        )
        .is_err(),
        "overflowing paste offset (at - centre = inf) must fail before mutating"
    );
    assert_eq!(ed_layer.project.area_file.boxes.len(), 2);

    let valid_foreign_clip = Clip {
        centre: [0.0; 3],
        ..foreign_clip
    };
    let pasted = studio_core::clip::paste(
        &mut ed_layer.project,
        &valid_foreign_clip,
        [3.0, 0.0, 0.0],
        &|_| false,
    )
    .expect("paste foreign box");
    assert_eq!(pasted, vec![Target::Box(2)]);
    assert!(
        ed_layer.project.area_file.boxes[2]
            .name
            .starts_with("my-adventure.box-"),
        "pasted box must get a fresh <mod-id>.* name instead of shadowing lower_area: {:?}",
        ed_layer.project.area_file.boxes[2].name
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Quest editing and isolation (finding 68): editing a game quest writes it
/// into `records/quests.rec.toml` with the same tag, adding an own quest
/// writes it too, and third-party inline quests in the working journal are
/// never exported. No installs.
#[test]
fn studio_game_quest_edit_and_foreign_quest_isolation() {
    approved_tests::init_stage_plugins();
    let (root, mut project) = sample_project("quests", "k1", "danm13", "m13aa");
    let mut jrl = journal::empty();
    // Simulate a vanilla game quest (with a talk-table strref)
    let vanilla = GffStruct {
        id: 0,
        fields: vec![
            GffField {
                label: b"Tag".to_vec(),
                value: GffValue::String(b"dan_star_map".to_vec()),
            },
            GffField {
                label: b"Name".to_vec(),
                value: GffValue::LocString(LocString {
                    strref: 12345,
                    strings: Vec::new(),
                }),
            },
            GffField {
                label: b"Priority".to_vec(),
                value: GffValue::Dword(1),
            },
            GffField {
                label: b"EntryList".to_vec(),
                value: GffValue::List(Vec::new()),
            },
        ],
    };
    journal::upsert_category(&mut jrl, vanilla);
    // Simulate a third-party mod's inline quest (strref = u32::MAX, inline text)
    journal::add_quest(&mut jrl, "m478_other_mod", "Third-Party Quest").expect("add foreign");
    // Now add the project's own quest AND edit the vanilla game quest
    journal::add_quest(&mut jrl, "my_own_quest", "My Own Quest").expect("add own");
    journal::set_entry(&mut jrl, "my_own_quest", 10, "Begin the search.", false)
        .expect("own entry");
    journal::set_entry(&mut jrl, "dan_star_map", 20, "Updated vanilla step.", false)
        .expect("edit vanilla");

    project.templates.insert(
        journal::NAME.into(),
        Template {
            restype: ResType::JRL,
            from: journal::NAME.into(),
            gff: jrl,
        },
    );
    project.mark_quest_owned("my_own_quest");
    project.mark_quest_owned("dan_star_map");
    // Deliberately do NOT mark m478_other_mod as owned!
    project.save().expect("save");

    // No override/global.jrl written; quests live in records/quests.rec.toml
    assert!(!project.folder.join("override").join("global.jrl").exists());
    let rec_path = project.folder.join("records").join("quests.rec.toml");
    let rec_text = std::fs::read_to_string(&rec_path).expect("read quests.rec.toml");
    assert!(rec_text.contains("my_own_quest"));
    assert!(rec_text.contains("dan_star_map"));
    assert!(
        !rec_text.contains("m478_other_mod"),
        "third-party mod's inline quest must never be exported (finding 68)"
    );
    // Valid Tier-1 record patch
    let patches =
        record::parse_record_toml(&rec_text, "records/quests.rec.toml").expect("parse rec");
    assert_eq!(patches.len(), 1);

    let reopened = Project::open(&project.folder).expect("reopen");
    assert!(reopened.own_quest_tags.contains("my_own_quest"));
    assert!(reopened.own_quest_tags.contains("dan_star_map"));
    assert!(!reopened.own_quest_tags.contains("m478_other_mod"));

    let _ = std::fs::remove_dir_all(root);
}

/// Blocker finding 5 regression test: editing a templated object must NOT
/// delete `.utc` creature templates referenced by an encounter's
/// `CreatureList`, and editing a placed creature that shares an encounter's
/// `.utc` must fork a new `.utc` instead of mutating the encounter's in
/// place. No installs.
#[test]
fn studio_finding_5_encounter_creatures_preserved() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("finding5", "k1", "danm13", "m13aa");
    let mut editor = Editor::new(project);

    // Import cross-level encounter `.ute` referencing `enc_kath` + its `.utc`
    editor
        .apply(Edit::ImportTemplate {
            name: "enc_kath".into(),
            template: Box::new(Template {
                restype: ResType::UTC,
                from: "enc_kath".into(),
                gff: sample_utc("KATH_ORIG"),
            }),
        })
        .expect("import encounter creature utc");
    editor
        .apply(Edit::ImportTemplate {
            name: "enc_pack".into(),
            template: Box::new(Template {
                restype: ResType::UTE,
                from: "enc_pack".into(),
                gff: sample_ute("PACK", &["enc_kath"]),
            }),
        })
        .expect("import encounter ute");
    editor
        .apply(Edit::AddObject {
            kind: Kind::Encounter,
            template: "enc_pack".into(),
            position: [10.0, 0.0, 0.0],
            facing: 0.0,
            base: None,
        })
        .expect("place encounter");
    editor
        .apply(Edit::AddObject {
            kind: Kind::Placeable,
            template: "plc_crate01".into(),
            position: [0.0, 0.0, 0.0],
            facing: 0.0,
            base: None,
        })
        .expect("place crate");

    let utp_bytes = sample_utp("CRATE").write();
    let read = |name: &str, rt: ResType| {
        (name == "plc_crate01" && rt == ResType::UTP).then(|| utp_bytes.clone())
    };
    let taken = |_: &str| false;

    // Editing another templated object triggers template GC: `enc_kath` MUST survive!
    editor
        .change_template(
            Target::Object(Kind::Placeable, 0),
            &Change::Script("OnUsed".into(), "my_open".into()),
            (&read, &taken),
        )
        .expect("edit placeable");
    assert!(
        editor.project.templates.contains_key("enc_kath"),
        "encounter creature .utc must not be deleted by template GC (finding 5)"
    );
    assert_eq!(editor.users("enc_kath"), 1);

    // Placing a creature sharing `enc_kath` brings users to 2, so editing it
    // must fork a new `.utc` and leave `enc_kath` unchanged!
    editor
        .apply(Edit::AddObject {
            kind: Kind::Creature,
            template: "enc_kath".into(),
            position: [2.0, 2.0, 0.0],
            facing: 0.0,
            base: None,
        })
        .expect("place creature");
    assert_eq!(editor.users("enc_kath"), 2);
    editor
        .change_template(
            Target::Object(Kind::Creature, 0),
            &Change::Tag("PLACED_KATH".into()),
            (&read, &taken),
        )
        .expect("edit placed creature");
    let forked = editor.entry(Kind::Creature, 0).expect("creature").template;
    assert_ne!(forked, "enc_kath", "shared encounter .utc must be forked");
    assert_eq!(
        editor.project.templates["enc_kath"]
            .gff
            .root
            .bytes("Tag")
            .map(studio_core::game_text)
            .as_deref(),
        Some("KATH_ORIG")
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Legacy importer (decision D10): converts BOTH an old `kjk-editor` 0.20.x
/// project folder (naming unnamed links/lights/lamps and marking legacy
/// `modules/*.mod` as `redistributable = false`) AND a legacy
/// `override/kjk-*` export (listing old removable files) into valid
/// `engine_api = "0.4"` Studio mod folders. No installs.
#[test]
fn studio_importer_old_project_and_override_export() {
    approved_tests::init_stage_plugins();
    let root = temp_dir("importer");

    // 1. Legacy 0.20.x project folder (real c85128f65 schema including `others = [[module, area]]`)
    let old_proj = root.join("old-proj");
    std::fs::create_dir_all(old_proj.join("modules")).expect("mkdir old");
    std::fs::write(
        old_proj.join("project.toml"),
        "game = \"k1\"\nmodule = \"danm13\"\narea = \"m13aa\"\nversion = \"2\"\nothers = [[\"danm14\", \"m14aa\"]]\n",
    )
    .expect("project.toml");
    std::fs::write(old_proj.join("m13aa.git"), git::empty().write()).expect("git");
    let mut other_git = git::empty();
    git::add_from(
        &mut other_git,
        Kind::Trigger,
        ("my_trig", None),
        [3.0, 4.0, 0.0],
        0.0,
    );
    std::fs::write(old_proj.join("m14aa.git"), other_git.write()).expect("other git");
    std::fs::write(
        old_proj.join("kjk-area.toml"),
        r#"
[[box]]
name = "ledge-1"
centre = [1.0, 2.0, 0.5]
size = [2.0, 1.0, 0.5]
yaw = 0.0
role = "walkable"

[[link]]
kind = "jump"
from = [0.0, 0.0, 0.0]
to = [2.0, 0.0, 0.8]

[[light]]
at = [1.0, 2.0, 3.0]
colour = [1.0, 0.9, 0.8]
radius = 5.0

[[lamp]]
model = "plc_lamp01"
at = [1.0, 2.0, 2.5]
"#,
    )
    .expect("kjk-area.toml");
    std::fs::write(old_proj.join("modules").join("legacy_map.mod"), b"ERF ").expect("legacy mod");

    let dest_proj = root.join("imported-proj");
    let report = import_old_project(&old_proj, &dest_proj, None).expect("import old project");
    assert!(
        !report.redistributable,
        "legacy .mod without recipe sets redistributable = false"
    );
    let opened = Project::open(&dest_proj).expect("open imported project");
    assert_eq!(opened.area_file.links.len(), 1);
    assert!(!opened.area_file.links[0].name.is_empty());
    assert_eq!(opened.area_file.lights.len(), 1);
    assert!(!opened.area_file.lights[0].name.is_empty());
    assert_eq!(opened.area_file.lamps.len(), 1);
    assert!(!opened.area_file.lamps[0].name.is_empty());
    let imported_other = opened
        .others
        .get("m14aa")
        .expect("others = [[module, area]] must be imported");
    assert_eq!(imported_other.module, "danm14");
    assert_eq!(git::entries(&imported_other.git).len(), 1);
    let manifest = ModManifest::from_toml(
        &std::fs::read_to_string(dest_proj.join("mod.toml")).expect("mod.toml"),
    )
    .expect("valid manifest");
    assert!(!manifest.redistributable);
    check_level_files(&manifest, &ModSource::Dir(dest_proj.clone())).expect("check imported");

    // 2. Legacy override/kjk-* export using real c85128f65 `[[file]]` tables and `module != area`
    let fake_install = root.join("install");
    let ov = fake_install.join("override");
    std::fs::create_dir_all(&ov).expect("mkdir override");
    std::fs::write(
        ov.join("kjk-mod-my_legacy.toml"),
        r#"
name = "my_legacy"
version = "1"
levels = ["ebo_m12aa"]
quests = []

[[file]]
path = "override/kjk-area-m12aa.toml"
size = 100
hash = "abc"

[[file]]
path = "override/m12aa.git"
size = 64
hash = "def"

[[file]]
path = "override/m12aa.are"
size = 64
hash = "ghi"

[[file]]
path = "override/my_npc.utc"
size = 64
hash = "jkl"
"#,
    )
    .expect("manifest");
    std::fs::write(ov.join("m12aa.git"), git::empty().write()).expect("git");
    std::fs::write(ov.join("m12aa.are"), sample_are(&["m12aa_01a"]).write()).expect("are");
    std::fs::write(ov.join("my_npc.utc"), sample_utc("EBON_NPC").write()).expect("utc");
    std::fs::write(
        ov.join("kjk-area-m12aa.toml"),
        "module = \"ebo_m12aa\"\narea = \"m12aa\"\n\n[[light]]\nat = [0.0, 1.0, 2.0]\ncolour = [1.0, 1.0, 1.0]\nradius = 4.0\n",
    )
    .expect("area");

    let dest_ov = root.join("imported-override");
    let ov_report =
        import_override_export(&ov, &dest_ov, "k1", Some("my_legacy")).expect("import override");
    assert_eq!(ov_report.removable_old_files.len(), 5);
    assert!(
        dest_ov.join("areas").join("ebo_m12aa.toml").is_file(),
        "must write areas/<module>.toml using module header from kjk-area-*.toml"
    );
    assert!(
        !dest_ov.join("areas").join("m12aa.toml").exists(),
        "must not write areas/<area>.toml when module != area"
    );
    let opened_ov = Project::open(&dest_ov).expect("open override import");
    assert_eq!(opened_ov.module, "ebo_m12aa");
    assert_eq!(opened_ov.area, "m12aa");
    assert!(opened_ov.are.is_some());
    assert!(opened_ov.templates.contains_key("my_npc"));
    assert_eq!(opened_ov.area_file.lights.len(), 1);
    assert!(opened_ov.area_file.lights[0].name.starts_with("my_legacy."));
    let ov_manifest = ModManifest::from_toml(
        &std::fs::read_to_string(dest_ov.join("mod.toml")).expect("mod.toml"),
    )
    .expect("valid ov manifest");
    check_level_files(&ov_manifest, &ModSource::Dir(dest_ov.clone())).expect("check ov import");

    // 3. Path traversal and absolute paths in legacy manifests must be rejected
    let outside_note = root.join("outside-note.txt");
    std::fs::write(&outside_note, "do not touch").expect("write outside");
    for (case_label, bad_path) in [
        ("parent_traversal", "../../outside-note.txt".to_string()),
        ("absolute_path", outside_note.to_string_lossy().into_owned()),
    ] {
        let bad_install = root.join(format!("bad-install-{case_label}"));
        let bad_ov = bad_install.join("override");
        std::fs::create_dir_all(&bad_ov).expect("mkdir bad ov");
        std::fs::write(
            bad_ov.join("kjk-mod-evil.toml"),
            format!(
                "name = \"evil\"\nversion = \"1\"\n\n[[file]]\npath = {:?}\nsize = 12\nhash = \"0\"\n",
                bad_path
            ),
        )
        .expect("write bad manifest");
        let err = import_override_export(
            &bad_ov,
            &root.join(format!("dest-bad-{case_label}")),
            "k1",
            Some("evil"),
        )
        .expect_err("unsafe manifest path must fail");
        assert!(
            err.contains("Unsafe") || err.contains("escapes"),
            "{case_label}: unexpected error: {err}"
        );
    }

    let _ = std::fs::remove_dir_all(root);
}

/// Command-bus parity across Window, `--cmds` script, and agent-link paths,
/// plus `Arc`-backed undo sharing (finding 36), recovery `clear`/`discard`/
/// `take` restoring `kind_originals` (findings 44, 45), `clip::paste` range
/// validation (finding 70), and mixed-case template cleanup (finding 66).
/// No installs.
/// `studio_core::project::keep_bake` copies every file of a bake that the
/// game reads into the project, and no other. A bake kept later takes the
/// place of the whole one before. A bake with no lightmap is refused, and
/// the bake kept before stays as it was.
#[test]
fn studio_keeps_a_whole_bake() {
    let root = temp_dir("keep-bake");
    let bake = |name: &str, files: &[&str]| {
        let folder = root.join(name);
        std::fs::create_dir_all(&folder).expect("create the bake's folder");
        for file in files {
            std::fs::write(folder.join(file), name).expect("write a bake file");
        }
        folder
    };
    let names = |folder: &Path| -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .expect("read the kept bake")
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    let read_by_the_game = [
        "fill.txt",
        "fingerprint.txt",
        "floor.txt",
        "lm0.dir.png",
        "lm0.klm",
        "lm1.png",
        "placeables.txt",
        "probes-hybrid.bin",
        "probes-hybrid.txt",
        "props.txt",
        "stored.txt",
        "unlit.txt",
    ];
    let whole = bake(
        "whole",
        &[&read_by_the_game[..], &["detail-bake.txt", "bake.toml"]].concat(),
    );
    let later = bake("later", &["lm1.klm", "fingerprint.txt"]);
    let unlit = bake("unlit", &["fill.txt", "lm0.dir.png"]);
    let project = root.join("project");
    let keep = |shown: &Path| project::keep_bake(shown, &project, "DANM13");

    let kept = project.join("bakes").join("danm13");
    assert_eq!(keep(&whole), Ok((kept.clone(), 2)));
    assert_eq!(names(&kept), read_by_the_game);
    assert_eq!(keep(&later), Ok((kept.clone(), 1)));
    assert!(keep(&unlit).is_err(), "a bake with no lightmap");
    assert!(keep(&kept).is_err(), "the kept bake itself");
    assert_eq!(names(&kept), ["fingerprint.txt", "lm1.klm"]);
    assert_eq!(
        std::fs::read_to_string(kept.join("lm1.klm")).unwrap(),
        "later"
    );
    assert_eq!(
        names(&project.join(".kjk-studio").join("bakes")),
        [""; 0],
        "the copy leaves nothing behind"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn studio_command_bus_parity_and_batch_undo() {
    approved_tests::init_stage_plugins();
    let root = temp_dir("bus_parity");
    let mk_editor = |name: &str| {
        Editor::new(
            Project::new(
                "parity-mod",
                "Parity",
                root.join(name),
                "k1",
                "danm13",
                "m13aa",
                git::empty(),
            )
            .expect("proj"),
        )
    };

    // Path A: direct GUI Window commands
    let mut ed_win = mk_editor("win");
    let mut bus_win = CommandBus::new(false);
    bus_win
        .dispatch(
            &mut ed_win,
            CommandSource::Window,
            Command::Edit(Edit::AddBox(CollisionBox {
                name: String::new(),
                centre: [1.0, 2.0, 3.0],
                size: [2.0, 2.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Solid,
            })),
        )
        .expect("win add box");
    bus_win
        .dispatch(
            &mut ed_win,
            CommandSource::Window,
            Command::MoveSelectedBy([1.0, 0.0, 0.0]),
        )
        .expect("win move");
    bus_win
        .dispatch(
            &mut ed_win,
            CommandSource::Window,
            Command::RoleSelected(BoxRole::Walkable),
        )
        .expect("win role");

    // Path B: --cmds script lines
    let mut ed_script = mk_editor("script");
    let mut bus_script = CommandBus::new(false);
    for line in ["add box 1 2 3 2 2 1", "move by 1 0 0", "role walkable"] {
        bus_script
            .run_script_line(&mut ed_script, line)
            .expect("script line");
    }

    // Path C: agent-link lines
    let mut ed_agent = mk_editor("agent");
    let mut bus_agent = CommandBus::new(false);
    for line in [
        "edit add box 1 2 3 2 2 1",
        "edit move by 1 0 0",
        "edit role walkable",
    ] {
        bus_agent
            .run_agent_line(&mut ed_agent, line)
            .expect("agent line");
    }

    assert_eq!(ed_win.project.area_file, ed_script.project.area_file);
    assert_eq!(ed_win.project.area_file, ed_agent.project.area_file);

    // Finding 36: O(1) Arc sharing across undo snapshots for unchanged templates
    // (including a large global.jrl while editing boxes or other templates)
    let mut big_jrl = journal::empty();
    for i in 0..100 {
        let tag = format!("q_big_{i}");
        journal::add_quest(&mut big_jrl, &tag, &format!("Quest {i}")).expect("add quest");
        journal::set_entry(
            &mut big_jrl,
            &tag,
            10,
            &format!("Body for quest {i}."),
            false,
        )
        .expect("set quest entry");
    }
    ed_win
        .apply(Edit::SetTemplate {
            name: journal::NAME.into(),
            template: Box::new(Template {
                restype: ResType::JRL,
                from: journal::NAME.into(),
                gff: big_jrl,
            }),
        })
        .expect("set large journal");
    ed_win
        .apply(Edit::SetTemplate {
            name: "big_item".into(),
            template: Box::new(Template {
                restype: ResType::UTI,
                from: "big_item".into(),
                gff: sample_utp("ITEM"),
            }),
        })
        .expect("set template");
    ed_win
        .apply(Edit::Move(Target::Box(0), [5.0, 2.0, 3.0]))
        .expect("move 1");
    ed_win
        .apply(Edit::Move(Target::Box(0), [6.0, 2.0, 3.0]))
        .expect("move 2");
    assert!(
        ed_win.undo_template_arc_shared("big_item"),
        "unchanged templates must share Arc pointers across undo snapshots (finding 36)"
    );
    assert!(
        ed_win.undo_template_arc_shared(journal::NAME),
        "unchanged global.jrl must share Arc pointers across undo snapshots in O(1)"
    );
    // Editing another template updates only that key while keeping global.jrl shared
    ed_win
        .apply(Edit::SetTemplate {
            name: "big_item".into(),
            template: Box::new(Template {
                restype: ResType::UTI,
                from: "big_item".into(),
                gff: sample_utp("ITEM_V2"),
            }),
        })
        .expect("update big_item");
    assert!(
        ed_win.undo_template_arc_shared(journal::NAME),
        "updating big_item must keep global.jrl Arc shared"
    );
    assert!(ed_win.undo(), "undo big_item update");
    assert_eq!(
        ed_win.project.templates["big_item"].gff.root.bytes("Tag"),
        Some(b"ITEM".as_slice())
    );
    assert!(ed_win.redo(), "redo big_item update");
    assert_eq!(
        ed_win.project.templates["big_item"].gff.root.bytes("Tag"),
        Some(b"ITEM_V2".as_slice())
    );

    // Findings 44 & 45: recovery clear/discard + take restores kind_originals,
    // and Command::ReplaceRecovered restores kinds, levels, and drafts in one undo step
    let rec_dir = root.join("recovery").join("parity-mod");
    ed_win
        .apply(Edit::SetKind(LightKind {
            texture: "plc_bed1".into(),
            on: Fixture::Placeable,
            shine: None,
            reason: "recovered".into(),
        }))
        .expect("set kind");
    ed_win
        .apply(Edit::SetLevel("m13aa_01a".into(), Some(0.65)))
        .expect("set room level");
    let mut drafts = BTreeMap::new();
    drafts.insert("my_script".into(), "void main() {}\n".into());
    recover::write(&rec_dir, &ed_win.project, &drafts).expect("write recovery");
    let shipped_orig = LightKind {
        texture: "plc_bed1".into(),
        on: Fixture::Placeable,
        shine: Some(Shine {
            form: "point".into(),
            colour: [1.0, 1.0, 1.0],
            reach: 3.0,
            strength: 1.0,
            cone: 0.0,
            line: false,
            gather: false,
            off: None,
            bright: false,
            longest: None,
            tint: false,
            always: false,
            grow: false,
            dark: false,
            lift: None,
            door: false,
        }),
        reason: String::new(),
    };
    let taken = recover::take(&rec_dir, &ed_win.project.folder, "danm13", |tex, on| {
        (tex == "plc_bed1" && on == Fixture::Placeable).then(|| shipped_orig.clone())
    })
    .expect("take recovery");
    assert_eq!(
        taken
            .kind_originals
            .get(&("plc_bed1".into(), Fixture::Placeable)),
        Some(&Some(shipped_orig)),
        "recover::take must populate kind_originals from shipped_kind (finding 45)"
    );
    assert_eq!(
        taken.drafts.get("my_script").map(String::as_str),
        Some("void main() {}\n")
    );

    // Apply recovery through Command::ReplaceRecovered on a fresh editor and verify
    // kinds, levels, and drafts all apply and revert in one undo step.
    let mut ed_rec = mk_editor("rec");
    let mut bus_rec = CommandBus::new(false);
    bus_rec
        .dispatch(
            &mut ed_rec,
            CommandSource::Window,
            Command::ReplaceRecovered {
                project: Box::new(taken.project),
                drafts: taken.drafts,
            },
        )
        .expect("apply recovery via Command::ReplaceRecovered");
    assert_eq!(ed_rec.project.kinds.len(), 1);
    assert_eq!(ed_rec.project.levels.get("m13aa_01a"), Some(&0.65));
    assert_eq!(
        ed_rec.drafts.get("my_script").map(String::as_str),
        Some("void main() {}\n")
    );
    bus_rec
        .dispatch(&mut ed_rec, CommandSource::Window, Command::Undo)
        .expect("undo ReplaceRecovered");
    assert!(ed_rec.project.kinds.is_empty());
    assert!(ed_rec.project.levels.is_empty());
    assert!(ed_rec.drafts.is_empty());

    // Command::SetBlocks with empty script_name must fail without leaving a stray redo step
    ed_rec
        .apply(Edit::AddObject {
            kind: Kind::Placeable,
            template: "plc_crate".into(),
            position: [0.0; 3],
            facing: 0.0,
            base: None,
        })
        .expect("add placeable");
    let utp_bytes = sample_utp("CRATE").write();
    let read_utp = |name: &str, rt: ResType| {
        (name == "plc_crate" && rt == ResType::UTP).then(|| utp_bytes.clone())
    };
    let no_taken = |_: &str| false;
    assert!(
        bus_rec
            .dispatch_with_install(
                &mut ed_rec,
                CommandSource::Window,
                Command::SetBlocks {
                    target: Target::Object(Kind::Placeable, 0),
                    event: "OnUsed".into(),
                    script_name: String::new(),
                    blocks: Vec::new(),
                },
                (&read_utp, &no_taken),
            )
            .is_err(),
        "SetBlocks with empty script_name must fail"
    );
    assert_eq!(
        ed_rec.redo_depth(),
        0,
        "failed SetBlocks must not leave a stray redo step"
    );
    assert!(
        bus_rec
            .dispatch(&mut ed_rec, CommandSource::Window, Command::Redo)
            .is_err()
    );

    // Plant stale .old sibling and confirm clear() deletes both without resurrecting .old (finding 44)
    let stale_old = recover::beside(&rec_dir, "old");
    std::fs::create_dir_all(&stale_old).expect("mkdir old");
    std::fs::write(stale_old.join(recover::LEVEL_FILE), "danm13").expect("write stale old");
    let mut slot = Some(rec_dir.clone());
    recover::discard(&mut slot).expect("discard");
    assert!(slot.is_none());
    assert!(!rec_dir.exists());
    assert!(!stale_old.exists());

    // Finding 70: clip::paste validates box size before mutating project
    let bad_clip = Clip {
        game: "k1".into(),
        centre: [0.0; 3],
        entries: Vec::new(),
        templates: Vec::new(),
        area: AreaFile {
            module: "clip".into(),
            boxes: vec![CollisionBox {
                name: "x".into(),
                centre: [0.0; 3],
                size: [0.001, 1.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Solid,
            }],
            ..AreaFile::default()
        },
    };
    assert!(
        studio_core::clip::paste(&mut ed_win.project, &bad_clip, [0.0; 3], &|_| false).is_err(),
        "paste must reject out-of-range boxes (finding 70)"
    );

    // A file that another program made keeps its name and its content, also when
    // Studio has a template with that name in lowercase.
    ed_win.save().expect("save");
    let theirs = ed_win.project.folder.join("override").join("Big_Item.uti");
    let bytes = sample_utp("ITEM").write();
    std::fs::write(&theirs, &bytes).expect("mixed-case");
    assert_eq!(ed_win.save(), Ok(Vec::new()));
    assert_eq!(std::fs::read(&theirs).ok(), Some(bytes));

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn studio_override_scripts_and_explicit_own_lights() {
    approved_tests::init_stage_plugins();
    let (root, project) = sample_project("override-scripts-own-lights", "k1", "danm13", "danm13");
    let mut editor = Editor::new(project);
    let mut bus = studio_core::bus::CommandBus::default();

    // 1. Adding one light keeps own_lights unset (None, D23).
    editor
        .apply(Edit::AddLight(sample_light([1.0, 2.0, 3.0], 6.0)))
        .expect("add light");
    assert_eq!(editor.project.area_file.own_lights, None);
    editor.save().expect("save with one light");
    let reopened = Project::open(&editor.project.folder).expect("reopen");
    assert_eq!(reopened.area_file.own_lights, None);
    assert_eq!(reopened.area_file.lights.len(), 1);

    // 2. Explicit `lights own on` persists even with zero lights, and resets cleanly.
    bus.dispatch(
        &mut editor,
        studio_core::bus::CommandSource::Script,
        studio_core::bus::parse_line("lights own on")
            .expect("parse lights own on")
            .expect("command"),
    )
    .expect("apply lights own on");
    editor.project.area_file.lights.clear();
    editor.save().expect("save empty own_lights = true");
    let reopened = Project::open(&editor.project.folder).expect("reopen own_lights");
    assert_eq!(reopened.area_file.own_lights, Some(true));
    assert!(reopened.area_file.lights.is_empty());

    bus.dispatch(
        &mut editor,
        studio_core::bus::CommandSource::Script,
        studio_core::bus::parse_line("lights own reset")
            .expect("parse lights own reset")
            .expect("command"),
    )
    .expect("apply lights own reset");
    editor.save().expect("save after reset");
    let reopened = Project::open(&editor.project.folder).expect("reopen after reset");
    assert_eq!(reopened.area_file.own_lights, None);

    // 3. Script sources live in `project.override_dir()` and compile without writing `.ncs` to root.
    let override_dir = editor.project.override_dir();
    std::fs::create_dir_all(&override_dir).expect("mkdir override");
    let script_path = editor.project.script_source_path("kje_ovr_test");
    assert_eq!(script_path, override_dir.join("kje_ovr_test.nss"));
    std::fs::write(&script_path, "void main() {}\n").expect("write override script");
    let debug_dir = editor.project.folder.join(".kjk-studio").join("debug");
    let catalog = sample_catalog();
    let compiled =
        studio_core::scripts::compile_all(&override_dir, &debug_dir, None, &|_| None, &catalog);
    assert_eq!(compiled.len(), 1);
    assert!(
        compiled[0].outcome.is_ok(),
        "expected override script to compile: {:?}",
        compiled[0].outcome
    );
    assert!(!editor.project.folder.join("kje_ovr_test.nss").exists());
    assert!(!editor.project.folder.join("kje_ovr_test.ncs").exists());
    assert!(!override_dir.join("kje_ovr_test.ncs").exists());
    assert!(debug_dir.join("kje_ovr_test.ndb").is_file());

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(feature = "rig")]
#[test]
fn studio_rig_console_parse_with_edits_feeds_command_bus() {
    approved_tests::init_stage_plugins();
    let root = temp_dir("console-parse-with-edits");
    let folder = root.join("cmds-bus-mod");
    let project = Project::new(
        "cmds-bus-mod",
        "Cmds Bus Mod",
        folder.clone(),
        "k1",
        "course",
        "course",
        git::empty(),
    )
    .expect("create project");
    let mut editor = Editor::new(project);
    let mut bus = CommandBus::new(false);

    let script = "edit add box 0 4 0.5 2 2 1; edit role walkable; edit save; quit";
    let parsed = console::parse_with_edits(script).expect("parse_with_edits");
    assert!(
        parsed
            .iter()
            .any(|cmd| matches!(cmd, console::Command::Quit)),
        "expected Quit command"
    );
    let edits: Vec<&Vec<String>> = parsed
        .iter()
        .filter_map(|cmd| match cmd {
            console::Command::Edit(words) => Some(words),
            _ => None,
        })
        .collect();
    assert_eq!(edits.len(), 3, "expected 3 edit commands");

    for words in &edits {
        let line = words.join(" ");
        bus.run_script_line(&mut editor, &line)
            .unwrap_or_else(|err| panic!("script line `{line}` failed: {err}"));
    }
    assert_eq!(editor.project.area_file.boxes.len(), 1);
    assert_eq!(editor.project.area_file.boxes[0].role, BoxRole::Walkable);
    assert!(folder.join("mod.toml").is_file());
    assert!(folder.join("areas/course.toml").is_file());

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(feature = "rig")]
#[test]
fn studio_rig_test_play_save_reload_after_adding_box() {
    approved_tests::init_stage_plugins();
    use collision::CollisionWorld;
    use std::sync::Arc;

    let root = temp_dir("test-play-save-reload");
    let kjk_home = root.join("kjk-home");
    let mod_folder = root.join("box-reload-demo");
    let var = |name: &str| {
        if name == "KJK_HOME" {
            Some(kjk_home.to_string_lossy().into_owned())
        } else {
            None
        }
    };
    let saves_dir = test_saves_folder("box-reload-demo", var).expect("test saves dir");
    std::fs::create_dir_all(&saves_dir).expect("mkdir test saves");
    let backups_dir = saves_dir.join("backups");

    // 1. Build initial proving-ground world and save into `studio/test-saves/<mod-id>/`.
    let stage_before =
        kjk_game::stage::Stage::course(Arc::new(sim::motion::AnimTable::stand_in()), 1);
    let mut world_before =
        sim::SimWorld::new(sim::WorldConfig::one_seat(), stage_before.level.clone())
            .expect("create initial course world");
    let input = sim::TickInput::default();
    for tick in 1..=10u64 {
        let _ = sim::step(
            &mut world_before,
            tick,
            &input,
            8,
            sim::StepReason::Authority,
        );
    }
    let snap = world_before.snapshot();
    let save = sim::Save {
        hz: 30,
        level: stage_before.level.id(),
        snapshot: snap,
        script: world_before.script_state().clone(),
        stances: world_before.stance_ids(),
        power_labels: world_before.power_labels(),
        feat_labels: world_before.feat_labels(),
        mods: Vec::new(),
    };
    let meta = saves::Meta {
        name: "Studio box reload test".into(),
        module: "course".into(),
        area: "course".into(),
        saved: 1_700_000_000,
        seats: 1,
        character: None,
        blake3: None,
        version: None,
        build: None,
        game: Some("k1".into()),
        formats: None,
        cheats: false,
        mods: Vec::new(),
        profile_layers: Vec::new(),
        bookmarked: false,
        party: Vec::new(),
        played: None,
        imported: None,
    };
    let slot = saves::write(&saves_dir, None, &save, &meta).expect("write save");

    // 2. Edit the Studio project to add a solid collision box at (0, 4, 1) and save.
    let project = Project::new(
        "box-reload-demo",
        "Box Reload Demo",
        mod_folder.clone(),
        "k1",
        "course",
        "course",
        git::empty(),
    )
    .expect("create project");
    let mut editor = Editor::new(project);
    let mut bus = CommandBus::new(false);
    let added_box = CollisionBox {
        name: "test_wall".into(),
        centre: [0.0, 4.0, 1.0],
        size: [2.0, 2.0, 2.0],
        yaw: 0.0,
        role: BoxRole::Solid,
    };
    bus.dispatch(
        &mut editor,
        CommandSource::Window,
        Command::Edit(Edit::AddBox(added_box.clone())),
    )
    .expect("add box");
    bus.dispatch(&mut editor, CommandSource::Window, Command::Save)
        .expect("save project");

    // 3. Apply the saved AreaFile box to collision and reload under Fit policy.
    let reopened = Project::open(&mod_folder).expect("reopen project");
    let additions = session::area_additions::AreaAdditions {
        area: Some(Arc::new(reopened.effective_area())),
        ja_prop_triangles: Vec::new(),
    };
    let clip = session::area_additions::apply_clip(None, Some(&additions))
        .expect("box should produce a non-empty clip");
    assert!(
        !clip.added.hulls.is_empty(),
        "solid box must emit at least one clip hull"
    );
    let half = added_box.size.map(|v| v * 0.5);
    let min = std::array::from_fn(|i| added_box.centre[i] - half[i]);
    let max = std::array::from_fn(|i| added_box.centre[i] + half[i]);
    let after_collision = kjk_game::course::course().with(collision::Brush::cuboid(min, max));
    let trace = after_collision.trace(
        [0.0, 0.0, 1.0],
        [0.0, 6.0, 1.0],
        &collision::Extents::POINT,
        collision::Contents::PLAYER_SOLID,
    );
    assert!(
        trace.fraction < 1.0 && (trace.end[1] - 3.0).abs() < 0.05,
        "ray must hit the newly added solid box front face at y=3.0, got end={:?} frac={}",
        trace.end,
        trace.fraction
    );

    let level_after = sim::Level::new(
        "course",
        Arc::new(after_collision),
        Arc::new(sim::motion::AnimTable::stand_in()),
    );
    let (mut world_after, loaded_meta, _backup) = saves::load_for_level(
        &saves_dir,
        &backups_dir,
        &slot,
        &level_after,
        1,
        None,
        Arc::new(rules::RuleBook::default()),
        sim::SaveLoadPolicy::Fit,
    )
    .expect("reload test save under SaveLoadPolicy::Fit after adding box");
    assert_eq!(loaded_meta.module, "course");
    for tick in 11..=20u64 {
        let _ = sim::step(
            &mut world_after,
            tick,
            &input,
            8,
            sim::StepReason::Authority,
        );
    }

    let _ = std::fs::remove_dir_all(root);
}

/// The program `kjk-studio`, which this builds when nobody built it before.
#[cfg(feature = "rig")]
pub(crate) fn studio_bin() -> PathBuf {
    use std::process::Command;

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");
    let exe_name = if cfg!(windows) {
        "kjk-studio.exe"
    } else {
        "kjk-studio"
    };
    let target_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent()?.parent().map(PathBuf::from))
        .unwrap_or_else(|| workspace_root.join("target").join("debug"));
    let studio_bin = target_dir.join(exe_name);
    if !studio_bin.is_file() {
        let is_release = target_dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "release");
        let mut build = Command::new("cargo");
        build
            .current_dir(workspace_root)
            .args(["build", "-p", "studio"]);
        if is_release {
            build.arg("--release");
        }
        let status = build.status().expect("spawn cargo build -p studio");
        assert!(status.success(), "cargo build -p studio failed");
    }
    assert!(
        studio_bin.is_file(),
        "expected kjk-studio binary at {}",
        studio_bin.display()
    );
    studio_bin
}

#[cfg(feature = "rig")]
#[test]
fn studio_rig_cli_import_and_proving_ground_headless() {
    approved_tests::init_stage_plugins();
    use std::process::Command;

    let studio_bin = studio_bin();
    let root = temp_dir("cli-import-and-proving-ground");
    let kjk_home = root.join("kjk-home");

    // 1. Exercise `kjk-studio import <old-project>` headless CLI.
    let old_dir = root.join("legacy-proj");
    std::fs::create_dir_all(&old_dir).expect("mkdir old project");
    std::fs::write(
        old_dir.join("project.toml"),
        "name = \"Legacy Demo\"\ngame = \"k1\"\nmodule = \"danm13\"\narea = \"danm13\"\n",
    )
    .expect("write legacy project.toml");
    std::fs::write(old_dir.join("danm13.git"), git::empty().write())
        .expect("write legacy danm13.git");
    std::fs::write(
        old_dir.join("kjk-area.toml"),
        "[[box]]\nname = \"legacy_box\"\ncentre = [1.0, 2.0, 0.5]\nsize = [2.0, 2.0, 1.0]\nyaw = 0.0\nrole = \"solid\"\n",
    )
    .expect("write legacy kjk-area.toml");
    let imported_dest = root.join("imported-cli-demo");
    let import_out = Command::new(&studio_bin)
        .env("KJK_HOME", &kjk_home)
        .args(["import"])
        .arg(&old_dir)
        .args(["--out"])
        .arg(&imported_dest)
        .args(["--id", "imported-cli-demo"])
        .output()
        .expect("run kjk-studio import");
    assert!(
        import_out.status.success(),
        "kjk-studio import failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&import_out.stdout),
        String::from_utf8_lossy(&import_out.stderr),
    );
    assert!(imported_dest.join("mod.toml").is_file());
    assert!(imported_dest.join("areas/danm13.toml").is_file());

    // 2. Exercise `kjk-studio k1 course --project ... --headless --cmds ...`
    let demo_mod = root.join("demo-course");
    let cmds = "edit box 0 4 0.5 2 2 1; edit add light point 0 4 2; edit script new kje_test_scr; \
                edit save; dump studio_dump; quit";
    let run_out = Command::new(&studio_bin)
        .current_dir(&root)
        .env("KJK_HOME", &kjk_home)
        .args(["k1", "course", "--project"])
        .arg(&demo_mod)
        .args(["--headless", "--cmds", cmds])
        .output()
        .expect("run kjk-studio headless proving ground");
    assert!(
        run_out.status.success(),
        "kjk-studio headless run failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr),
    );
    assert!(demo_mod.join("mod.toml").is_file(), "missing mod.toml");
    let area_text = std::fs::read_to_string(demo_mod.join("areas/course.toml"))
        .expect("read areas/course.toml");
    assert!(
        area_text.contains("demo-course.box-1"),
        "expected demo-course.box-1 in areas/course.toml (D19 naming), got:\n{area_text}"
    );
    assert!(
        area_text.contains("[[light]]"),
        "expected [[light]] in areas/course.toml"
    );
    assert!(
        !area_text.contains("own_lights"),
        "adding 1 light must keep own_lights unset (D23), got:\n{area_text}"
    );
    assert!(
        demo_mod.join("override/kje_test_scr.nss").is_file(),
        "expected script draft to save under override/kje_test_scr.nss"
    );
    assert!(
        !demo_mod.join("kje_test_scr.nss").exists(),
        "script draft must not be written to mod root"
    );
    assert!(
        !demo_mod.join("kje_test_scr.ncs").exists(),
        "compiled script must not be written to mod root"
    );
    // Verify explicit own_lights = true persists across save even with zero lights,
    // and resets cleanly on `lights own reset`.
    let own_cmds = "edit select light 0; edit delete; edit lights own on; edit save; quit";
    let own_out = Command::new(&studio_bin)
        .current_dir(&root)
        .env("KJK_HOME", &kjk_home)
        .args(["k1", "course", "--project"])
        .arg(&demo_mod)
        .args(["--headless", "--cmds", own_cmds])
        .output()
        .expect("run kjk-studio own_lights on");
    assert!(own_out.status.success(), "own_lights on run failed");
    let own_area = std::fs::read_to_string(demo_mod.join("areas/course.toml"))
        .expect("read areas/course.toml after own_lights on");
    assert!(
        own_area.contains("own_lights = true"),
        "expected explicit own_lights = true to persist even with zero lights:\n{own_area}"
    );
    let reset_cmds = "edit lights own reset; edit save; quit";
    let reset_out = Command::new(&studio_bin)
        .current_dir(&root)
        .env("KJK_HOME", &kjk_home)
        .args(["k1", "course", "--project"])
        .arg(&demo_mod)
        .args(["--headless", "--cmds", reset_cmds])
        .output()
        .expect("run kjk-studio own_lights reset");
    assert!(reset_out.status.success(), "own_lights reset run failed");
    let reset_area = std::fs::read_to_string(demo_mod.join("areas/course.toml"))
        .expect("read areas/course.toml after own_lights reset");
    assert!(
        !reset_area.contains("own_lights"),
        "expected own_lights to clear on reset:\n{reset_area}"
    );
    let candidate_roots = [
        kjk_home.join("logs"),
        root.join("kjk-artifacts").join("runs"),
    ];
    let dump_path = candidate_roots
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("studio_dump.json"))
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!(
                "expected studio_dump.json under {} or {}",
                candidate_roots[0].display(),
                candidate_roots[1].display()
            )
        });
    let dump_text = std::fs::read_to_string(&dump_path).expect("read studio dump JSON");
    let dump: serde_json::Value = serde_json::from_str(&dump_text).expect("parse studio dump JSON");
    assert_eq!(
        dump["facts"]["editor"]["boxes"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        dump["facts"]["editor"]["lighting"]["placed"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );

    // 3. Exercise no-arg picker startup opening a project in-process via
    // `--cmds "edit open ..."` without panicking on missing Picker, plus
    // canonical `studio_core::bus` commands (`add box`, `resize`, `draft`, `remove`)
    // routed through `state::command_words`.
    let picker_home = root.join("picker-home");
    let picker_cmds = "edit open k1 course picker-demo; wait 2f; \
                       edit add box 1 2 0.5 2 2 1; edit resize 3 4 2; \
                       edit add box 4 5 0.5 1 1 1; \
                       edit remove box picker-demo.box-2; \
                       edit draft kje_bus_scr \"void main() {}\"; \
                       edit save; dump picker_opened; quit";
    let picker_out = Command::new(&studio_bin)
        .current_dir(&root)
        .env("KJK_HOME", &picker_home)
        .args(["--headless", "--cmds", picker_cmds])
        .output()
        .expect("run kjk-studio no-arg picker headless");
    assert!(
        picker_out.status.success(),
        "kjk-studio no-arg picker run failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&picker_out.stdout),
        String::from_utf8_lossy(&picker_out.stderr),
    );
    let picker_mod = picker_home
        .join("studio")
        .join("projects")
        .join("picker-demo");
    assert!(
        picker_mod.join("mod.toml").is_file(),
        "expected no-arg picker to create {}",
        picker_mod.join("mod.toml").display()
    );
    let picker_area = std::fs::read_to_string(picker_mod.join("areas/course.toml"))
        .expect("read picker-demo areas/course.toml");
    assert!(
        picker_area.contains("picker-demo.box-1")
            && (picker_area.contains("size = [3.0, 4.0, 2.0]")
                || picker_area.contains("size = [3, 4, 2]")),
        "expected `add box` + `resize 3 4 2` in areas/course.toml:\n{picker_area}"
    );
    assert!(
        !picker_area.contains("picker-demo.box-2"),
        "expected `remove box picker-demo.box-2` to remove the second box:\n{picker_area}"
    );
    assert!(
        picker_mod.join("override/kje_bus_scr.nss").is_file(),
        "expected `draft kje_bus_scr` to save under override/kje_bus_scr.nss"
    );
    let picker_dump_path = [
        picker_home.join("logs"),
        root.join("kjk-artifacts").join("runs"),
    ]
    .iter()
    .filter_map(|dir| std::fs::read_dir(dir).ok())
    .flatten()
    .filter_map(Result::ok)
    .map(|entry| entry.path().join("picker_opened.json"))
    .find(|path| path.is_file())
    .expect("expected picker_opened.json from no-arg picker run");
    let picker_dump: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&picker_dump_path).expect("read picker_opened.json"),
    )
    .expect("parse picker_opened.json");
    assert_eq!(
        picker_dump["facts"]["editor"]["boxes"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "expected editor systems to run and publish boxes after opening from picker"
    );

    let _ = std::fs::remove_dir_all(root);
}
