//! Reusable hand-made kjk Studio mod-folder fixture shared by M2c's
//! `studio_mod_folder_packs_and_plays` and M4's Studio demo tests.
//!
//! Writes a complete `engine_api = "0.4"`, `redistributable = true` mod folder
//! with `areas/`, `maps/`, `ja/cuts/`, `bakes/`, `records/quests.rec.toml`,
//! authored `override/<module>.are` and `.git`, and editor-only
//! `.kjk-studio/project.toml`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use asset_odyssey::lightmap::{encode_klm_mip0_bytes, pack_texel};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use level_data::area::{AreaFile, BoxRole, CollisionBox, Light, Sun};
use level_data::cut::{Cut, CutFile};
use level_data::map::{MapFile, MapRoom, RoomSource};
use vfs::Game;

/// Parameters describing one Studio demo mod folder to materialize on disk.
#[derive(Clone, Debug)]
pub struct DemoModSpec<'a> {
    pub mod_id: &'a str,
    pub game: Game,
    pub module: &'a str,
    pub base_module: &'a str,
    pub kotor_room_model: &'a str,
    pub kotor_room_from: [f32; 3],
    pub ja_level: &'a str,
    pub ja_bsp_bytes: &'a [u8],
    pub ja_room_name: &'a str,
    pub ja_cut_center: [f32; 3],
    pub ja_sky: Option<&'a str>,
    pub quest_tag: &'a str,
    pub quest_title: &'a str,
    /// Optional custom `.are` bytes; if `None`, a minimal valid `.are` is generated.
    pub are_bytes: Option<&'a [u8]>,
    /// Optional custom `.git` bytes; if `None`, a minimal valid `.git` is generated.
    pub git_bytes: Option<&'a [u8]>,
}

/// Builds a minimal valid Odyssey `.are` GFF for `module`.
pub fn minimal_are(module: &str, title: &str) -> Vec<u8> {
    Gff {
        file_type: *b"ARE ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(module.as_bytes().to_vec()),
                },
                GffField {
                    label: b"Name".to_vec(),
                    value: GffValue::LocString(LocString {
                        strref: u32::MAX,
                        strings: vec![(0, fmt_odyssey::code_page_bytes(title))],
                    }),
                },
                GffField {
                    label: b"Rooms".to_vec(),
                    value: GffValue::List(Vec::new()),
                },
            ],
        },
    }
    .write()
}

/// Builds a minimal valid empty Odyssey `.git` GFF.
pub fn minimal_git() -> Vec<u8> {
    Gff {
        file_type: *b"GIT ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"Creature List".to_vec(),
                    value: GffValue::List(Vec::new()),
                },
                GffField {
                    label: b"Door List".to_vec(),
                    value: GffValue::List(Vec::new()),
                },
                GffField {
                    label: b"Placeable List".to_vec(),
                    value: GffValue::List(Vec::new()),
                },
                GffField {
                    label: b"TriggerList".to_vec(),
                    value: GffValue::List(Vec::new()),
                },
                GffField {
                    label: b"WaypointList".to_vec(),
                    value: GffValue::List(Vec::new()),
                },
            ],
        },
    }
    .write()
}

/// Builds a minimal valid 2x2 `.klm` lightmap with warm light texels.
pub fn synthetic_klm() -> Vec<u8> {
    let texel = pack_texel([0.65, 0.55, 0.45, 1.0]);
    let mut raw = Vec::with_capacity(4 * 8);
    for _ in 0..4 {
        raw.extend_from_slice(&texel);
    }
    encode_klm_mip0_bytes(2, 2, &raw).expect("synthetic klm encodes")
}

fn write_rel(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture subdir");
    }
    fs::write(&path, bytes).expect("write fixture file");
}

/// Materializes the complete hand-made Studio mod folder at `root`, containing
/// `mod.toml`, `areas/`, `maps/`, `ja/cuts/`, `bakes/`, `records/quests.rec.toml`,
/// `override/<module>.are` & `.git`, and `.kjk-studio/project.toml`.
pub fn write_demo_mod_folder(root: &Path, spec: &DemoModSpec<'_>) {
    fs::create_dir_all(root).expect("create demo mod root");

    let game_key = spec.game.key();
    let manifest = format!(
        r#"[mod]
id = "{id}"
name = "Studio Demo Adventure"
version = "1.0.0"
game = "{game_key}"
engine_api = "0.4"
redistributable = true

[capabilities]
assets = true
records = true
areas = true
lighting = true
maps = true
ja_assets = true
"#,
        id = spec.mod_id,
    );
    write_rel(root, "mod.toml", manifest.as_bytes());

    let cut = CutFile {
        level: spec.ja_level.to_string(),
        digest: map_build::ja::level_digest(spec.ja_bsp_bytes),
        rest: "rest".to_string(),
        rooms: vec![spec.ja_room_name.to_string()],
        cuts: vec![Cut {
            room: spec.ja_room_name.to_string(),
            points: vec![
                [
                    spec.ja_cut_center[0] - 8.0,
                    spec.ja_cut_center[1] - 8.0,
                    spec.ja_cut_center[2] - 4.0,
                ],
                [
                    spec.ja_cut_center[0] + 8.0,
                    spec.ja_cut_center[1] - 8.0,
                    spec.ja_cut_center[2] - 4.0,
                ],
                [
                    spec.ja_cut_center[0] + 8.0,
                    spec.ja_cut_center[1] + 8.0,
                    spec.ja_cut_center[2] - 4.0,
                ],
                [
                    spec.ja_cut_center[0] - 8.0,
                    spec.ja_cut_center[1] + 8.0,
                    spec.ja_cut_center[2] - 4.0,
                ],
            ],
            up: 16.0,
            down: 8.0,
            margin: 0.2,
        }],
    };
    cut.check().expect("demo cut valid");
    let cut_stem = level_data::cut::file_stem(spec.ja_level);
    write_rel(
        root,
        &format!("ja/cuts/{cut_stem}.toml"),
        cut.write().as_bytes(),
    );

    let map = MapFile {
        module: spec.module.to_string(),
        title: "Studio Demo Map".to_string(),
        base: spec.base_module.to_string(),
        entry: [0.0, 0.0, 0.5],
        entry_facing: 0.0,
        module_scripts: BTreeMap::new(),
        ja_sky: spec.ja_sky.map(str::to_string),
        rooms: vec![
            MapRoom {
                source: RoomSource::Kotor {
                    model: spec.kotor_room_model.to_string(),
                },
                from: spec.kotor_room_from,
                position: [0.0, 0.0, 0.0],
                yaw: 0.0,
                dry: false,
            },
            MapRoom {
                source: RoomSource::Ja {
                    level: spec.ja_level.to_string(),
                    room: spec.ja_room_name.to_string(),
                },
                from: spec.ja_cut_center,
                position: [40.0, 0.0, 0.0],
                yaw: 0.0,
                dry: true,
            },
        ],
    };
    map.check().expect("demo map valid");
    write_rel(
        root,
        &format!("maps/{}.toml", spec.module),
        map.write().as_bytes(),
    );

    let area = AreaFile {
        module: spec.module.to_string(),
        own_lights: Some(false),
        boxes: vec![CollisionBox {
            name: format!("{}.step-box", spec.mod_id),
            centre: [1.5, 0.0, 0.25],
            size: [1.0, 1.0, 0.5],
            yaw: 0.0,
            role: BoxRole::Walkable,
        }],
        lights: vec![Light {
            name: format!("{}.entry-lamp", spec.mod_id),
            at: [0.0, 0.0, 2.5],
            colour: [1.0, 0.9, 0.75],
            radius: 6.0,
            aim: [0.0; 3],
            cone: 0.0,
            way: [0.0; 3],
            half: 0.0,
            texture: String::new(),
            reason: String::new(),
        }],
        sun: Some(Sun {
            at: [30.0, 40.0, 85.0],
            colour: [1.0, 0.95, 0.88],
            multiplier: 1.0,
            radius: 150.0,
        }),
        ..AreaFile::default()
    };
    area.check().expect("demo area valid");
    write_rel(
        root,
        &format!("areas/{}.toml", spec.module),
        area.write().as_bytes(),
    );

    let klm = synthetic_klm();
    write_rel(
        root,
        &format!("bakes/{}/{}_01.klm", spec.module, spec.module),
        &klm,
    );
    write_rel(root, &format!("bakes/{}/fill.txt", spec.module), b"0.25\n");

    let quests = format!(
        r#"record = "{game_key}:override/jrl/global"

[fields.Categories]
add = [
  {{ Tag = "{tag}", Name = {{ text = "{title}" }} }},
]
"#,
        tag = spec.quest_tag,
        title = spec.quest_title,
    );
    write_rel(root, "records/quests.rec.toml", quests.as_bytes());

    let owned_are;
    let are = match spec.are_bytes {
        Some(bytes) => bytes,
        None => {
            owned_are = minimal_are(spec.module, "Studio Demo Map");
            &owned_are
        }
    };
    let owned_git;
    let git = match spec.git_bytes {
        Some(bytes) => bytes,
        None => {
            owned_git = minimal_git();
            &owned_git
        }
    };
    write_rel(root, &format!("override/{}.are", spec.module), are);
    write_rel(root, &format!("override/{}.git", spec.module), git);

    // Editor-only metadata: must be ignored by digests and stripped by `pack`.
    write_rel(
        root,
        ".kjk-studio/project.toml",
        format!("open_level = \"{}\"\n", spec.module).as_bytes(),
    );
}
