//! Milestone M2b (Level data at play time) tests (`docs/pr767-port/briefs/M2b.md`):
//! per-install `LevelData`, `BakeSource` without disk extraction, `areas_sim`
//! digests and co-op handshake checks (including solid Jedi Academy prop MD3
//! meshes), D23 lighting rules, D24 `global.jrl` quest keying and code-page
//! encoding, D25 `ja_assets` checks, global `--profile` and `--bake` flags,
//! install cache freshness, fitted-lights cache keys, `lamps::light_mesh`,
//! missing-mod save messages, and `kjk mod` level-file commands.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use record::{ModManifest, RecordDB, SolvedMod};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

/// Scratch directory removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kjk-studio-level-data-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    #[cfg(feature = "rig")]
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn folder(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let root = self.0.join(name);
        fs::create_dir_all(&root).unwrap();
        for (rel, bytes) in files {
            let dst = root.join(rel);
            fs::create_dir_all(dst.parent().unwrap()).unwrap();
            fs::write(dst, bytes).unwrap();
        }
        root
    }

    #[cfg(feature = "rig")]
    fn archive(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let folder = self.folder(&format!("{name}-src"), files);
        let path = self.0.join(format!("{name}.kjkmod"));
        fs::write(
            &path,
            vfs::kjkm::KjkmArchive::pack_dir(&folder, vfs::kjkm::Compression::Store).unwrap(),
        )
        .unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn empty_chitin_key() -> Vec<u8> {
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    key
}

fn minimal_tlk() -> Vec<u8> {
    fmt_odyssey::tlk::Tlk {
        language: 0,
        entries: vec![fmt_odyssey::tlk::TlkEntry {
            flags: 1,
            sound: String::new(),
            volume_variance: 0,
            pitch_variance: 0,
            sound_length: 0,
            text: b"Stock".to_vec(),
        }],
        lent: BTreeMap::new(),
    }
    .write()
    .unwrap()
}

fn make_jrl(categories: &[(&str, &str)]) -> Vec<u8> {
    let list = categories
        .iter()
        .map(|(tag, title)| GffStruct {
            id: 0,
            fields: vec![
                GffField {
                    label: b"Tag".to_vec(),
                    value: GffValue::String(tag.as_bytes().to_vec()),
                },
                GffField {
                    label: b"Name".to_vec(),
                    value: GffValue::LocString(LocString {
                        strref: u32::MAX,
                        strings: vec![(0, fmt_odyssey::code_page_bytes(title))],
                    }),
                },
            ],
        })
        .collect();
    Gff {
        file_type: *b"JRL ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![GffField {
                label: b"Categories".to_vec(),
                value: GffValue::List(list),
            }],
        },
    }
    .write()
}

/// D24: `RecordDB` keys `global.jrl`'s `Categories` list by `Tag` without
/// case, replaces existing base-game and earlier-mod quests in place, records
/// mod-to-mod replacements in `conflicts`, and encodes inline quest text in the
/// game's Windows-1252 code page.
#[test]
fn quests_keyed_by_tag_and_encoded_in_code_page() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("quests-d24");
    let stock_jrl = make_jrl(&[("BASE_QUEST", "Original Title")]);
    let key = empty_chitin_key();
    let tlk = minimal_tlk();
    let game_dir = scratch.folder(
        "k1",
        &[
            ("chitin.key", &key),
            ("dialog.tlk", &tlk),
            ("data/models.bif", b"BIFFV1  "),
            ("override/global.jrl", &stock_jrl),
            ("modules/end_m01aa.rim", b"RIM V1.0"),
            ("streamwaves/placeholder.wav", b"RIFF"),
        ],
    );

    let index = DirIndex::build(&game_dir).unwrap();
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High).unwrap();

    let mod_a_dir = scratch.folder(
        "mod-a",
        &[
            (
                "mod.toml",
                br#"[mod]
id = "quest-a"
name = "Quest A"
version = "1.0.0"
game = "k1"
engine_api = "0.1"

[capabilities]
records = true
"#,
            ),
            (
                "records/quests.rec.toml",
                br#"record = "k1:override/jrl/global"

[fields.Categories]
add = [
  { Tag = "BASE_QUEST", Name = { text = "Updated Base Quest" } },
  { Tag = "SIDE_HUNT", Name = { text = "Hunt First" } },
]
"#,
            ),
        ],
    );
    let mod_b_dir = scratch.folder(
        "mod-b",
        &[
            (
                "mod.toml",
                br#"[mod]
id = "quest-b"
name = "Quest B"
version = "1.0.0"
game = "k1"
engine_api = "0.1"

[capabilities]
records = true
"#,
            ),
            (
                "records/quests.rec.toml",
                // Different letter case for `side_hunt`, plus non-ASCII Windows-1252 text (`é` = 0xE9, `—` = 0x97).
                "record = \"k1:override/jrl/global\"\n\n[fields.Categories]\nadd = [\n  { Tag = \"side_hunt\", Name = { text = \"Caf\u{00E9} \u{2014} r\u{00E9}sum\u{00E9}\" } },\n]\n"
                    .as_bytes(),
            ),
        ],
    );

    let solved = vec![
        SolvedMod {
            manifest: ModManifest::from_file(&mod_a_dir.join("mod.toml")).unwrap(),
            root: mod_a_dir,
            profile_index: Some(0),
        },
        SolvedMod {
            manifest: ModManifest::from_file(&mod_b_dir.join("mod.toml")).unwrap(),
            root: mod_b_dir,
            profile_index: Some(1),
        },
    ];

    let db = RecordDB::build(Game::Kotor1, &index, &base, &solved).unwrap();
    let layer = db.global_layer().expect("global.jrl layer");
    let merged = base.with_layer(layer);
    let raw = merged
        .read("global", ResType::JRL)
        .expect("merged global.jrl bytes");
    let parsed = Gff::parse(&raw).unwrap();
    let Some(GffValue::List(categories)) = parsed.root.get("Categories") else {
        panic!("expected Categories list in global.jrl");
    };

    // Exactly two quests: replaced BASE_QUEST and replaced SIDE_HUNT (not duplicated).
    assert_eq!(categories.len(), 2, "expected 2 quests, not duplicates");

    let by_tag = |wanted: &str| -> &GffStruct {
        categories
            .iter()
            .find(|entry| match entry.get("Tag") {
                Some(GffValue::String(bytes)) => {
                    String::from_utf8_lossy(bytes).eq_ignore_ascii_case(wanted)
                }
                _ => false,
            })
            .unwrap_or_else(|| panic!("missing quest tag {wanted}"))
    };

    let base_entry = by_tag("base_quest");
    let Some(GffValue::LocString(base_name)) = base_entry.get("Name") else {
        panic!("expected LocString Name on BASE_QUEST");
    };
    assert_eq!(base_name.strings, vec![(0, b"Updated Base Quest".to_vec())]);

    let side_entry = by_tag("side_hunt");
    let Some(GffValue::LocString(side_name)) = side_entry.get("Name") else {
        panic!("expected LocString Name on side_hunt");
    };
    let expected_cp1252 = b"Caf\xe9 \x97 r\xe9sum\xe9".to_vec();
    let utf8_bytes = "Café — résumé".as_bytes();
    assert_ne!(
        expected_cp1252.as_slice(),
        utf8_bytes,
        "test string must differ between Windows-1252 and UTF-8"
    );
    assert_eq!(
        side_name.strings,
        vec![(0, expected_cp1252)],
        "inline quest text must be written in Windows-1252 code page"
    );

    // Mod-to-mod replacement of `side_hunt` is recorded in conflicts; editing stock `BASE_QUEST` is not.
    assert!(
        db.conflicts().iter().any(|c| c.winner_mod == "quest-b"
            && c.previous_mod == "quest-a"
            && c.field.to_ascii_lowercase().contains("side_hunt")),
        "expected conflict for quest-b replacing quest-a's side_hunt, got: {:?}",
        db.conflicts()
    );
    assert!(
        !db.conflicts()
            .iter()
            .any(|c| c.field.to_ascii_lowercase().contains("base_quest")),
        "replacing stock BASE_QUEST must not be a mod-to-mod conflict"
    );
}

/// `area_additions::apply_clip` preserves built-in `.clip` files when additions
/// are absent or empty, appends solid boxes, solid props/panels, and Jedi
/// Academy prop triangles when present, and `edit_nav_faces` handles
/// `Walkable`, `Floor`, and `Block` boxes.
#[test]
fn area_additions_clip_and_nav_faces() {
    approved_tests::init_stage_plugins();
    use std::sync::Arc;

    use collision::clip_file::ClipFile;
    use level_data::area::{AreaFile, BoxRole, CollisionBox, Panel, Prop, Source};
    use session::area_additions::{AreaAdditions, apply_clip, edit_nav_faces};

    let built_in = ClipFile::parse(
        "box wall_a 0 0 0 1 1 2\naccept crate 2 2 1 0.5\nleave cutout 3 3 0 4 4 2\nwalls whole\n",
    )
    .expect("built-in clip parses");

    // `None` and empty additions must keep the incoming built-in clip intact.
    assert_eq!(
        apply_clip(Some(built_in.clone()), None),
        Some(built_in.clone()),
        "None additions must preserve built-in ClipFile"
    );
    assert_eq!(apply_clip(None, None), None);
    assert_eq!(
        apply_clip(Some(built_in.clone()), Some(&AreaAdditions::default())),
        Some(built_in.clone()),
        "empty additions must preserve built-in ClipFile"
    );

    // Non-solid boxes alone (`Floor` / `Block`) add no hulls and preserve the clip.
    let non_solid_area = Arc::new(AreaFile {
        module: "001ebo".into(),
        boxes: vec![
            CollisionBox {
                name: "m.floor".into(),
                centre: [0.0, 0.0, 0.0],
                size: [2.0, 2.0, 0.2],
                yaw: 0.0,
                role: BoxRole::Floor,
            },
            CollisionBox {
                name: "m.block".into(),
                centre: [5.0, 0.0, 0.0],
                size: [1.0, 1.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Block,
            },
        ],
        ..AreaFile::default()
    });
    let non_solid_additions = AreaAdditions {
        area: Some(Arc::clone(&non_solid_area)),
        ja_prop_triangles: Vec::new(),
    };
    assert_eq!(
        apply_clip(Some(built_in.clone()), Some(&non_solid_additions)),
        Some(built_in.clone()),
        "non-solid boxes must preserve built-in ClipFile without adding hulls"
    );
    assert_eq!(apply_clip(None, Some(&non_solid_additions)), None);

    // Solid box, walkable box, solid KOTOR prop, solid panel, and JA triangles all append.
    let solid_area = Arc::new(AreaFile {
        module: "001ebo".into(),
        boxes: vec![
            CollisionBox {
                name: "m.solid".into(),
                centre: [1.0, 2.0, 0.5],
                size: [2.0, 2.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Solid,
            },
            CollisionBox {
                name: "m.walkable".into(),
                centre: [4.0, 0.0, 0.5],
                size: [2.0, 2.0, 1.0],
                yaw: 0.0,
                role: BoxRole::Walkable,
            },
            CollisionBox {
                name: "m.floor".into(),
                centre: [8.0, 0.0, 0.0],
                size: [2.0, 2.0, 0.2],
                yaw: 0.0,
                role: BoxRole::Floor,
            },
        ],
        props: vec![Prop {
            name: "m.prop".into(),
            source: Source::Kotor,
            model: "plc_crate".into(),
            position: [0.0, 4.0, 0.0],
            yaw: 0.0,
            scale: 1.0,
            solid: true,
            bounds: Some(([-0.5, -0.5, 0.0], [0.5, 0.5, 1.0])),
        }],
        panels: vec![Panel {
            name: "m.panel".into(),
            texture: "tex".into(),
            position: [0.0, -4.0, 1.0],
            size: [2.0, 0.2, 2.0],
            yaw: 0.0,
            scale: 1.0,
            tile: 1.0,
            offset: [0.0, 0.0],
            solid: true,
        }],
        ..AreaFile::default()
    });
    let ja_tri = [[10.0, 0.0, 0.0], [11.0, 0.0, 0.0], [10.0, 1.0, 0.0]];
    let full_additions = AreaAdditions {
        area: Some(solid_area),
        ja_prop_triangles: vec![ja_tri],
    };
    let merged = apply_clip(Some(built_in.clone()), Some(&full_additions))
        .expect("merged clip must be Some");
    assert_eq!(merged.brushes, built_in.brushes);
    assert_eq!(merged.accepts, built_in.accepts);
    assert_eq!(merged.leaves, built_in.leaves);
    assert_eq!(merged.whole_walls, built_in.whole_walls);
    // Solid box + Walkable box + solid prop + solid panel = 4 hulls; Floor adds none.
    assert_eq!(merged.added.hulls.len(), 4);
    assert_eq!(merged.added.triangles, vec![ja_tri]);

    // When built-in clip is None, additions still create a ClipFile with hulls and triangles.
    let created = apply_clip(None, Some(&full_additions)).expect("clip created from additions");
    assert!(created.brushes.is_empty());
    assert_eq!(created.added.hulls.len(), 4);
    assert_eq!(created.added.triangles, vec![ja_tri]);

    // `edit_nav_faces`: Walkable and Floor add top faces; Block cuts and removes covered floor.
    let base_floor = vec![
        [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0]],
        [[0.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0]],
    ];
    assert_eq!(edit_nav_faces(base_floor.clone(), None), base_floor);

    let nav_additions = AreaAdditions {
        area: Some(Arc::new(AreaFile {
            module: "001ebo".into(),
            boxes: vec![
                CollisionBox {
                    name: "m.walk".into(),
                    centre: [20.0, 0.0, 1.0],
                    size: [2.0, 2.0, 2.0],
                    yaw: 0.0,
                    role: BoxRole::Walkable,
                },
                CollisionBox {
                    name: "m.floor".into(),
                    centre: [30.0, 0.0, 0.5],
                    size: [2.0, 2.0, 1.0],
                    yaw: 0.0,
                    role: BoxRole::Floor,
                },
                CollisionBox {
                    name: "m.block".into(),
                    centre: [5.0, 5.0, 0.0],
                    size: [4.0, 4.0, 2.0],
                    yaw: 0.0,
                    role: BoxRole::Block,
                },
            ],
            ..AreaFile::default()
        })),
        ja_prop_triangles: Vec::new(),
    };
    let edited = edit_nav_faces(base_floor, Some(&nav_additions));
    // Walkable box top (z = 2.0) and Floor box top (z = 1.0) each contribute 2 triangles.
    let walk_tops = edited
        .iter()
        .filter(|tri| tri.iter().all(|p| (p[2] - 2.0).abs() < 1e-4))
        .count();
    let floor_tops = edited
        .iter()
        .filter(|tri| tri.iter().all(|p| (p[2] - 1.0).abs() < 1e-4))
        .count();
    assert_eq!(walk_tops, 2, "Walkable box must add 2 top triangles");
    assert_eq!(floor_tops, 2, "Floor box must add 2 top triangles");
    // No surviving face may have its centroid inside the Block box [3..7, 3..7, -1..1].
    let inside_block = edited.iter().any(|tri| {
        let cx = (tri[0][0] + tri[1][0] + tri[2][0]) / 3.0;
        let cy = (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0;
        let cz = (tri[0][2] + tri[1][2] + tri[2][2]) / 3.0;
        (3.0..=7.0).contains(&cx) && (3.0..=7.0).contains(&cy) && (-1.0..=1.0).contains(&cz)
    });
    assert!(
        !inside_block,
        "Block box must remove every nav face inside its footprint"
    );
    // Floor outside the Block box must still exist at z = 0.0.
    let outside_base = edited
        .iter()
        .filter(|tri| tri.iter().all(|p| p[2].abs() < 1e-4))
        .count();
    assert!(
        outside_base > 0,
        "base floor outside the Block box must remain"
    );
}

/// `xtask::publish_lights::publish_lights_to` writes all five outputs, skips
/// new maps, preserves existing built-in entries in D23 additive mode
/// (idempotently), and replaces or clears entries only when `own_lights = true`.
#[test]
fn publish_lights_outputs_and_additive_mode() {
    approved_tests::init_stage_plugins();
    use xtask::publish_lights::{count_area_tables, publish_lights_to};

    // 1. All five outputs with `own_lights = true` and skipping new maps.
    let scratch = Scratch::new("publish-lights-all-five");
    let mod_dir = scratch.folder(
        "mod",
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"lit-mod\"\nname = \"Lit Mod\"\nversion = \"0.1.0\"\ngame = \"k1\"\nengine_api = \"0.4\"\n",
            ),
            (
                "lighting/kinds.toml",
                br#"schema_version = 1

[[kind]]
texture = "dan_lamp01"
on = "room"
form = "point"
colour = [1.0, 0.8, 0.5]
reach = 6.0
strength = 1.5
reason = "warm courtyard lamp"

[[kind]]
texture = "dan_dead01"
on = "placeable"
lamp = false
reason = "not a lamp"
"#,
            ),
            (
                "areas/danm13.toml",
                br#"schema_version = 1
module = "danm13"
own_lights = true

[[light]]
name = "lit-mod.win1"
texture = "dan_win01"
at = [1.0, 2.0, 3.0]
colour = [0.9, 0.8, 0.7]
radius = 8.0
reason = "courtyard window"

[[lamp]]
name = "lit-mod.lamp1"
model = "plc_lamp"
mesh = "bulb"
on = "room"
at = [4.0, 5.0, 2.5]
yaw = 90.0
reason = "courtyard sconce"
"#,
            ),
            (
                "maps/newmap.toml",
                b"schema_version = 1\nmodule = \"newmap\"\n",
            ),
            (
                "areas/newmap.toml",
                br#"schema_version = 1
module = "newmap"
own_lights = true

[[light]]
name = "lit-mod.new1"
at = [0.0, 0.0, 2.0]
colour = [1.0, 1.0, 1.0]
radius = 4.0
"#,
            ),
            (".kjk-studio/levels/danm13.txt", b"m13aa_01a 0.25\n"),
            (".kjk-studio/levels/newmap.txt", b"nm_01a 0.3\n"),
            (
                ".kjk-studio/bake-levels.toml",
                b"[modules.danm13]\nof = \"lit\"\nnote = \"Published from test\"\n[modules.danm13.rooms]\nm13aa_01b = 0.4\n",
            ),
        ],
    );
    let out_dir = scratch.folder(
        "lights",
        &[
            (
                "k1.toml",
                b"[[kind]]\ntexture = \"dan_lamp01\"\non = \"room\"\nform = \"point\"\ncolour = [0.2, 0.2, 0.2]\nreach = 2.0\nstrength = 0.5\n",
            ),
            (
                "fittings.toml",
                br#"[[placed]]
game = "k1"
area = "danm13"
at = [9.0, 9.0, 9.0]
colour = [0.1, 0.1, 0.1]
radius = 2.0

[[placed]]
game = "k1"
area = "tar_m02aa"
at = [1.0, 1.0, 1.0]
colour = [0.5, 0.5, 0.5]
radius = 5.0

[[lamp]]
game = "k1"
area = "danm13"
model = "old_lamp"
on = "room"
at = [0.0, 0.0, 1.0]

[[lamp]]
game = "k1"
area = "tar_m02aa"
model = "keep_lamp"
on = "room"
at = [2.0, 2.0, 2.0]
"#,
            ),
            (
                "bake.toml",
                b"[modules.danm13]\nshare = 0.5\nceiling = 1.0\n",
            ),
        ],
    );

    let summary = publish_lights_to(&mod_dir, &out_dir).expect("publish succeeds");
    assert_eq!(summary.game, "k1");
    assert_eq!(summary.kinds, 2);
    assert_eq!(summary.placed_areas, 1);
    assert_eq!(summary.placed_lights, 1);
    assert_eq!(summary.lamp_areas, 1);
    assert_eq!(summary.lamps, 1);
    assert_eq!(summary.level_files, 1);

    let k1_toml = fs::read_to_string(out_dir.join("k1.toml")).unwrap();
    assert!(k1_toml.contains("dan_lamp01"));
    assert!(k1_toml.contains("reach = 6.0"));
    assert!(k1_toml.contains("dan_dead01"));
    assert!(k1_toml.contains("lamp = false"));

    let fittings = fs::read_to_string(out_dir.join("fittings.toml")).unwrap();
    assert!(fittings.contains("[[fitting]]"));
    assert_eq!(count_area_tables(&fittings, "placed", "k1", "danm13"), 1);
    assert!(fittings.contains("dan_win01"));
    assert!(!fittings.contains("[9.0, 9.0, 9.0]"));
    assert_eq!(count_area_tables(&fittings, "placed", "k1", "tar_m02aa"), 1);
    assert_eq!(count_area_tables(&fittings, "placed", "k1", "newmap"), 0);
    assert_eq!(count_area_tables(&fittings, "lamp", "k1", "danm13"), 1);
    assert!(fittings.contains("plc_lamp"));
    assert!(!fittings.contains("old_lamp"));
    assert_eq!(count_area_tables(&fittings, "lamp", "k1", "tar_m02aa"), 1);

    let level_txt = fs::read_to_string(out_dir.join("levels/danm13.txt")).unwrap();
    assert!(level_txt.contains("# Published from test"));
    assert!(level_txt.contains("m13aa_01a 0.2500"));
    assert!(level_txt.contains("m13aa_01b 0.4000"));
    assert!(!out_dir.join("levels/newmap.txt").exists());

    let bake_toml = fs::read_to_string(out_dir.join("bake.toml")).unwrap();
    assert!(bake_toml.contains("levels = \"levels/danm13.txt\""));
    assert!(!bake_toml.contains("share"));
    assert!(!bake_toml.contains("ceiling"));
    assert!(!bake_toml.contains("newmap"));

    // 2. D23 additive mode (`own_lights` unset) preserves existing built-in entries and is idempotent.
    let add_scratch = Scratch::new("publish-lights-additive");
    let add_mod = add_scratch.folder(
        "mod",
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"add-mod\"\nname = \"Add Mod\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.4\"\n",
            ),
            (
                "areas/602dan.toml",
                br#"schema_version = 1
module = "602dan"

[[light]]
name = "add-mod.extra"
at = [10.0, 20.0, 3.0]
colour = [1.0, 0.9, 0.8]
radius = 6.0

[[lamp]]
name = "add-mod.extra-lamp"
model = "plc_extra"
on = "room"
at = [10.0, 20.0, 3.5]
"#,
            ),
        ],
    );
    let add_out = add_scratch.folder(
        "lights",
        &[(
            "fittings.toml",
            br#"[[placed]]
game = "tsl"
area = "602dan"
at = [1.0, 2.0, 3.0]
colour = [0.8, 0.8, 0.8]
radius = 5.0

[[placed]]
game = "tsl"
area = "602dan"
at = [4.0, 5.0, 3.0]
colour = [0.7, 0.7, 0.7]
radius = 5.0

[[placed]]
game = "tsl"
area = "001ebo"
at = [0.0, 0.0, 2.0]
colour = [0.6, 0.6, 0.6]
radius = 4.0

[[lamp]]
game = "tsl"
area = "602dan"
model = "plc_builtin"
on = "room"
at = [1.0, 2.0, 3.5]
"#,
        )],
    );
    let first = publish_lights_to(&add_mod, &add_out).expect("first additive publish");
    assert_eq!(first.placed_lights, 1);
    assert_eq!(first.lamps, 1);
    let add_fittings = fs::read_to_string(add_out.join("fittings.toml")).unwrap();
    assert_eq!(
        count_area_tables(&add_fittings, "placed", "tsl", "602dan"),
        3
    );
    assert_eq!(
        count_area_tables(&add_fittings, "placed", "tsl", "001ebo"),
        1
    );
    assert_eq!(count_area_tables(&add_fittings, "lamp", "tsl", "602dan"), 2);

    let second = publish_lights_to(&add_mod, &add_out).expect("second additive publish");
    assert_eq!(second.placed_lights, 0);
    assert_eq!(second.lamps, 0);
    let after_fittings = fs::read_to_string(add_out.join("fittings.toml")).unwrap();
    assert_eq!(
        count_area_tables(&after_fittings, "placed", "tsl", "602dan"),
        3
    );
    assert_eq!(
        count_area_tables(&after_fittings, "lamp", "tsl", "602dan"),
        2
    );

    // 3. `own_lights = true` with empty lists clears existing entries for that area only.
    let clr_scratch = Scratch::new("publish-lights-clear");
    let clr_mod = clr_scratch.folder(
        "mod",
        &[
            (
                "mod.toml",
                b"[mod]\nid = \"clear-mod\"\nname = \"Clear Mod\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.4\"\n",
            ),
            (
                "areas/602dan.toml",
                b"schema_version = 1\nmodule = \"602dan\"\nown_lights = true\n",
            ),
        ],
    );
    let clr_out = clr_scratch.folder(
        "lights",
        &[(
            "fittings.toml",
            br#"[[placed]]
game = "tsl"
area = "602dan"
at = [1.0, 2.0, 3.0]
colour = [0.8, 0.8, 0.8]
radius = 5.0

[[placed]]
game = "tsl"
area = "001ebo"
at = [0.0, 0.0, 2.0]
colour = [0.6, 0.6, 0.6]
radius = 4.0
"#,
        )],
    );
    let clr_summary = publish_lights_to(&clr_mod, &clr_out).expect("clear own_lights");
    assert_eq!(clr_summary.placed_areas, 1);
    assert_eq!(clr_summary.placed_lights, 0);
    let clr_fittings = fs::read_to_string(clr_out.join("fittings.toml")).unwrap();
    assert_eq!(
        count_area_tables(&clr_fittings, "placed", "tsl", "602dan"),
        0
    );
    assert_eq!(
        count_area_tables(&clr_fittings, "placed", "tsl", "001ebo"),
        1
    );
}

#[cfg(feature = "rig")]
mod rig_tests {
    use super::*;
    use std::path::Path;

    use asset_odyssey::lightmap::encode_klm_mip0_bytes;
    use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
    use game_render::fitted_lights::{self, LightInputs};
    use kjk_game::installs::{
        ja_required_for_profile, open_with_profile_in_store, open_with_profile_in_store_with_ja,
    };
    use kjk_game::lamps;
    use kjk_game::level_data::{BakeSource, LevelData};
    use kjk_game::light_mode::Mode;
    use kjk_game::profile::LoadedProfile;
    use kjk_game::project_props;
    use kjk_game::session_flow::{mod_gone_for, restart_into_menu_args};
    use kjk_game::viewer::LoadedScene;
    use net::wire::{ClientModsSummary, Credentials, GameFingerprint};
    use record::ModSource;
    use vfs::kjkm::{Compression, KjkmArchive};
    use vfs::profile::{LayerKind, Profile, ProfileLayer};

    fn tsl_install(scratch: &Scratch) -> PathBuf {
        let key = empty_chitin_key();
        let tlk = minimal_tlk();
        scratch.folder(
            "game",
            &[
                ("chitin.key", &key),
                ("dialog.tlk", &tlk),
                ("data/models.bif", b"BIFFV1  "),
                ("override/base.2da", b"2DA V2.0\n"),
                ("modules/001ebo.rim", b"RIM V1.0"),
                ("streamvoice/placeholder.wav", b"RIFF"),
            ],
        )
    }

    fn discovery_of(game: Game, root: &Path) -> vfs::Discovery {
        let var = game.env_var();
        let root = root.to_string_lossy().into_owned();
        vfs::discover(|name| (name == var).then(|| root.clone()))
    }

    fn discovery_only(game: Game, root: &Path) -> vfs::Discovery {
        let mut discovery = discovery_of(game, root);
        discovery.installs.retain(|install| install.game == game);
        discovery
    }

    fn profile(mods: &[(&str, LayerKind, &Path)]) -> Profile {
        let stock = [
            ("base", LayerKind::Install),
            ("override", LayerKind::Override),
            ("workshop", LayerKind::Workshop),
        ]
        .map(|(name, kind)| ProfileLayer {
            name: name.into(),
            kind,
            enabled: true,
            path: None,
            namespace: None,
            hidden_files: Vec::new(),
        });
        Profile {
            schema_version: 1,
            name: "golden".into(),
            game: Game::Kotor2,
            rules_override: None,
            layers: stock
                .into_iter()
                .chain(mods.iter().map(|(name, kind, path)| ProfileLayer {
                    name: (*name).into(),
                    kind: *kind,
                    enabled: true,
                    path: Some(path.to_path_buf()),
                    namespace: None,
                    hidden_files: Vec::new(),
                }))
                .collect(),
            foundation: Default::default(),
            manager: Default::default(),
        }
    }

    fn hex(digest: Option<[u8; 32]>) -> String {
        digest.map_or_else(
            || "none".to_string(),
            |digest| digest.iter().map(|b| format!("{b:02x}")).collect(),
        )
    }

    fn level_manifest(id: &str, game: &str, caps: &str) -> Vec<u8> {
        format!(
            "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\ngame = \"{game}\"\nengine_api = \"0.4\"\n\n[capabilities]\n{caps}\n"
        )
        .into_bytes()
    }

    /// Synthesizes a valid minimal binary MD3 (`IDP3`, v15) with one surface
    /// and one triangle whose vertex coordinates (in 1/64 model units) are
    /// `verts`.
    fn synthetic_md3(verts: [[i16; 3]; 3]) -> Vec<u8> {
        let mut buf = vec![0u8; 108];
        buf[0..4].copy_from_slice(b"IDP3");
        buf[4..8].copy_from_slice(&15i32.to_le_bytes());
        buf[8..12].copy_from_slice(b"prop");
        buf[76..80].copy_from_slice(&1i32.to_le_bytes()); // num_frames
        buf[84..88].copy_from_slice(&1i32.to_le_bytes()); // num_surfaces
        buf[92..96].copy_from_slice(&108i32.to_le_bytes()); // ofs_frames
        buf[96..100].copy_from_slice(&108i32.to_le_bytes()); // ofs_tags
        buf[100..104].copy_from_slice(&108i32.to_le_bytes()); // ofs_surfaces

        let surf_start = buf.len();
        buf.extend_from_slice(&[0u8; 108]);
        let ofs_triangles = 108usize;
        let ofs_shaders = ofs_triangles + 12;
        let ofs_st = ofs_shaders;
        let ofs_xyz = ofs_st + 3 * 8;
        let ofs_end = ofs_xyz + 3 * 8;

        buf[surf_start..surf_start + 4].copy_from_slice(b"IDP3");
        buf[surf_start + 4..surf_start + 8].copy_from_slice(b"mesh");
        buf[surf_start + 72..surf_start + 76].copy_from_slice(&1i32.to_le_bytes()); // num_frames
        buf[surf_start + 76..surf_start + 80].copy_from_slice(&0i32.to_le_bytes()); // num_shaders
        buf[surf_start + 80..surf_start + 84].copy_from_slice(&3i32.to_le_bytes()); // num_verts
        buf[surf_start + 84..surf_start + 88].copy_from_slice(&1i32.to_le_bytes()); // num_tris
        buf[surf_start + 88..surf_start + 92]
            .copy_from_slice(&(ofs_triangles as i32).to_le_bytes());
        buf[surf_start + 92..surf_start + 96].copy_from_slice(&(ofs_shaders as i32).to_le_bytes());
        buf[surf_start + 96..surf_start + 100].copy_from_slice(&(ofs_st as i32).to_le_bytes());
        buf[surf_start + 100..surf_start + 104].copy_from_slice(&(ofs_xyz as i32).to_le_bytes());
        buf[surf_start + 104..surf_start + 108].copy_from_slice(&(ofs_end as i32).to_le_bytes());

        // Triangles (3 u32s)
        for idx in [0i32, 1, 2] {
            buf.extend_from_slice(&idx.to_le_bytes());
        }
        // ST coords (3 * 2 f32s)
        for _ in 0..6 {
            buf.extend_from_slice(&0.0f32.to_le_bytes());
        }
        // XYZ vertices (3 * (3 i16 + 2 u8 normal))
        for [x, y, z] in verts {
            buf.extend_from_slice(&x.to_le_bytes());
            buf.extend_from_slice(&y.to_le_bytes());
            buf.extend_from_slice(&z.to_le_bytes());
            buf.extend_from_slice(&[0u8, 0u8]);
        }
        let end = buf.len() as i32;
        buf[104..108].copy_from_slice(&end.to_le_bytes());
        assert!(fmt_ja::md3::parse(&buf).is_ok(), "synthetic md3 must parse");
        buf
    }

    fn ja_install_with_md3(scratch: &Scratch, name: &str, md3: &[u8]) -> vfs::Install {
        let root = scratch.folder(
            name,
            &[
                ("GameData/base/assets0.pk3", b""),
                ("GameData/base/ext_data/sabers/saber.sab", b""),
                ("GameData/base/models/map_objects/test/crate.md3", md3),
            ],
        );
        discovery_of(Game::JediAcademy, &root)
            .get(Game::JediAcademy)
            .expect("synthetic Jedi Academy install discovered")
            .clone()
    }

    /// Table test: changing a box changes `sim_profile_digest` and
    /// `full_profile_digest`; changing a light, lamp, sun, or light kind
    /// changes only `full_profile_digest`.
    #[test]
    fn box_changes_sim_digest_and_light_changes_full_digest() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("box-vs-light");
        let discovery = discovery_only(Game::Kotor2, &tsl_install(&scratch));
        let manifest = level_manifest("studio-case", "tsl", "areas = true\nlighting = true");

        let base_area = r#"schema_version = 1
module = "001ebo"

[[box]]
name = "studio.b1"
centre = [1.0, 2.0, 0.5]
size = [2.0, 2.0, 1.0]
yaw = 0.0
role = "solid"

[[light]]
name = "studio.l1"
at = [0.0, 0.0, 3.0]
colour = [1.0, 0.9, 0.8]
radius = 5.0
"#;
        let base_kinds = r#"schema_version = 1

[[kind]]
texture = "plc_bed1"
on = "placeable"
lamp = false
"#;

        let open_case = |tag: &str, area: &str, kinds: &str| {
            let folder = scratch.folder(
                tag,
                &[
                    ("mod.toml", &manifest),
                    ("areas/001ebo.toml", area.as_bytes()),
                    ("lighting/kinds.toml", kinds.as_bytes()),
                ],
            );
            let rel = folder.strip_prefix(scratch.path()).unwrap();
            let mods = [("studio-case", LayerKind::ModFolder, rel)];
            let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();
            let store = store::Store::at(scratch.path().join(format!("store-{tag}")));
            let install =
                open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store)
                    .unwrap();
            (install.sim_profile_digest(), install.full_profile_digest())
        };

        let (base_sim, base_full) = open_case("base", base_area, base_kinds);
        assert!(base_sim.is_some());

        let cases: &[(&str, String, String, bool)] = &[
            (
                "moved_box",
                base_area.replace("centre = [1.0, 2.0, 0.5]", "centre = [4.0, 2.0, 0.5]"),
                base_kinds.to_string(),
                true,
            ),
            (
                "changed_light_radius",
                base_area.replace("radius = 5.0", "radius = 9.0"),
                base_kinds.to_string(),
                false,
            ),
            (
                "added_lamp",
                format!(
                    "{base_area}\n[[lamp]]\nname = \"studio.lp1\"\nmodel = \"m01aa_01a\"\non = \"room\"\nat = [1.0, 1.0, 2.0]\n"
                ),
                base_kinds.to_string(),
                false,
            ),
            (
                "added_sun",
                format!(
                    "{base_area}\n[sun]\nat = [100.0, 100.0, 200.0]\ncolour = [1.0, 0.95, 0.9]\nmultiplier = 1.0\nradius = 500.0\n"
                ),
                base_kinds.to_string(),
                false,
            ),
            (
                "changed_kind",
                base_area.to_string(),
                r#"schema_version = 1

[[kind]]
texture = "plc_bed1"
on = "placeable"
form = "faint"
colour = [1.0, 0.8, 0.6]
reach = 3.0
strength = 0.5
"#
                .to_string(),
                false,
            ),
        ];

        for (tag, area, kinds, expects_sim_change) in cases {
            let (sim, full) = open_case(tag, area, kinds);
            assert_eq!(
                sim != base_sim,
                *expects_sim_change,
                "sim_profile_digest mismatch for case {tag}"
            );
            assert_ne!(
                full, base_full,
                "full_profile_digest must change for case {tag}"
            );
        }
    }

    /// The rule book's edition when the M2a golden digests were recorded.
    /// The full digests hash the edition, and every rule edit changes it, so
    /// they are compared at this edition rather than today's.
    const GOLDEN_RULES_EDITION: u64 = 13_842_860_200_789_461_486;

    /// A profile without Studio data keeps the exact M2a golden digests. The
    /// full digests are newer than M2a, because the mod manager's profile
    /// digest leaves out the profile's name and its disabled mods.
    #[test]
    fn profile_without_studio_data_keeps_m2a_golden_digests() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("golden-m2a");
        let discovery = discovery_only(Game::Kotor2, &tsl_install(&scratch));
        let sim_mod = br#"
[mod]
id = "sith-bleed"
name = "Sith Bleed"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
assets = true
"#;
        let client_mod = br#"
[mod]
id = "hud-pack"
name = "HUD Pack"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
ui = true
assets = true
"#;
        let sim_files: &[(&str, &[u8])] = &[
            ("mod.toml", sim_mod),
            ("override/bleed_table.2da", b"2DA V2.0\n"),
        ];
        let client_files: &[(&str, &[u8])] = &[
            ("mod.toml", client_mod),
            ("override/custom_icon.tga", b"icon-bytes"),
            ("ui/tokens.json", b"{}"),
        ];
        let rel = |p: PathBuf| p.strip_prefix(scratch.path()).unwrap().to_path_buf();
        let sim_folder = rel(scratch.folder("sith-bleed", sim_files));
        let client_folder = rel(scratch.folder("hud-pack", client_files));
        let sim_archive = rel(scratch.archive("sith-bleed-packed", sim_files));
        let client_archive = rel(scratch.archive("hud-pack-packed", client_files));

        type GoldenCase<'a> = (
            &'a str,
            Vec<(&'a str, LayerKind, &'a Path)>,
            &'a str,
            &'a str,
        );
        let cases: &[GoldenCase<'_>] = &[
            ("no_mods", vec![], "none", "none"),
            (
                "sim_folder",
                vec![("sith-bleed", LayerKind::ModFolder, sim_folder.as_path())],
                "5f18992c046072fa7d3ec30696988de5c4c2d2269f0e137435bbbe4e3768cc60",
                "d110301ca42736aa92253bfe573ef5a729d31a51f1b2b8b1495dc30ecf39c0b7",
            ),
            (
                "client_folder",
                vec![("hud-pack", LayerKind::ModFolder, client_folder.as_path())],
                "none",
                "7273bf7bf46d56f525f0fbd99be8bda46ee9a43c8670c4fe441e37fd91b74dbc",
            ),
            (
                "client_archive",
                vec![("hud-pack", LayerKind::KjkMod, client_archive.as_path())],
                "none",
                "eca9e17018f46943eacb930588da463b0486add8ea018ae8ec45f4360fb7325e",
            ),
            (
                "sim_archive",
                vec![("sith-bleed", LayerKind::KjkMod, sim_archive.as_path())],
                "5f18992c046072fa7d3ec30696988de5c4c2d2269f0e137435bbbe4e3768cc60",
                "873b34e55122899059cd7aae449385a56f08428d046ac432785d159b199dd23b",
            ),
        ];

        let store = store::Store::at(scratch.path().join("store"));
        let mut digests = Vec::new();
        for (name, mods, ..) in cases {
            let loaded = LoadedProfile::from_profile(profile(mods), Some(scratch.path())).unwrap();
            let install =
                open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store)
                    .unwrap();
            digests.push((
                *name,
                hex(install.sim_profile_digest()),
                hex(install.full_profile_digest_at_edition(GOLDEN_RULES_EDITION)),
            ));
            assert_eq!(
                install.full_profile_digest(),
                install.full_profile_digest_at_edition(loaded.rules.edition()),
                "{name}/full at the rule book's own edition"
            );
        }
        let golden: Vec<_> = (cases.iter())
            .map(|(name, _, sim, full)| (*name, sim.to_string(), full.to_string()))
            .collect();
        assert_eq!(digests, golden);
    }

    /// Two co-op players with different lighting mods pass `Credentials::check`,
    /// and two players with different collision boxes are refused.
    #[test]
    fn coop_handshake_accepts_lighting_diff_and_refuses_box_diff() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("handshake-lighting-vs-box");
        let game_root = tsl_install(&scratch);
        let discovery = discovery_of(Game::Kotor2, &game_root);
        let base_fp = vfs::fingerprint::fingerprint(
            Game::Kotor2,
            &DirIndex::build(&game_root).unwrap(),
            None,
        )
        .unwrap();

        let creds_for = |tag: &str, area_toml: &str| {
            let manifest = level_manifest(tag, "tsl", "areas = true");
            let folder = scratch.folder(
                tag,
                &[
                    ("mod.toml", &manifest),
                    ("areas/001ebo.toml", area_toml.as_bytes()),
                ],
            );
            let rel = folder.strip_prefix(scratch.path()).unwrap();
            let mods = [(tag, LayerKind::ModFolder, rel)];
            let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();
            let store = store::Store::at(scratch.path().join(format!("store-{tag}")));
            let install =
                open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store)
                    .unwrap();
            let w = install.sim_world(&base_fp);
            Credentials {
                build: "sha-m2b".into(),
                rules_edition: rules::EDITION,
                combat_modes: Vec::new(),
                sync_capable: false,
                games: vec![GameFingerprint {
                    game: "tsl".into(),
                    digest: w.digest,
                    groups: w.groups,
                }],
                name: tag.into(),
                reconnect: None,
                client_mods: ClientModsSummary::default(),
                target: Default::default(),
            }
        };

        let light_a = creds_for(
            "light-a",
            "schema_version = 1\nmodule = \"001ebo\"\n[[light]]\nname = \"a.l1\"\nat = [0.0, 0.0, 2.0]\ncolour = [1.0, 0.8, 0.6]\nradius = 5.0\n",
        );
        let light_b = creds_for(
            "light-b",
            "schema_version = 1\nmodule = \"001ebo\"\n[[light]]\nname = \"b.l1\"\nat = [3.0, 1.0, 2.0]\ncolour = [0.5, 0.8, 1.0]\nradius = 9.0\n",
        );
        assert!(
            Credentials::check(&light_a, &light_b).is_ok(),
            "players with different lighting mods must pass co-op handshake"
        );

        let box_a = creds_for(
            "box-a",
            "schema_version = 1\nmodule = \"001ebo\"\n[[box]]\nname = \"a.b1\"\ncentre = [1.0, 0.0, 1.0]\nsize = [2.0, 2.0, 2.0]\nyaw = 0.0\nrole = \"solid\"\n",
        );
        let box_b = creds_for(
            "box-b",
            "schema_version = 1\nmodule = \"001ebo\"\n[[box]]\nname = \"a.b1\"\ncentre = [4.0, 0.0, 1.0]\nsize = [2.0, 2.0, 2.0]\nyaw = 0.0\nrole = \"solid\"\n",
        );
        assert!(
            Credentials::check(&box_a, &box_b).is_err(),
            "players with different collision boxes must be refused"
        );
    }

    /// A solid Jedi Academy prop whose MD3 collision mesh differs between two
    /// players makes them fail `Credentials::check`; a non-solid prop passes.
    #[test]
    fn solid_ja_prop_mesh_mismatch_refuses_handshake() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("ja-prop-handshake");
        let game_root = tsl_install(&scratch);
        let discovery = discovery_of(Game::Kotor2, &game_root);
        let ja_a = ja_install_with_md3(
            &scratch,
            "ja-a",
            &synthetic_md3([[0, 0, 0], [64, 0, 0], [0, 64, 0]]),
        );
        let ja_b = ja_install_with_md3(
            &scratch,
            "ja-b",
            &synthetic_md3([[0, 0, 0], [192, 0, 0], [0, 64, 0]]),
        );
        let base_fp = vfs::fingerprint::fingerprint(
            Game::Kotor2,
            &DirIndex::build(&game_root).unwrap(),
            None,
        )
        .unwrap();

        let manifest = level_manifest("ja-props", "tsl", "areas = true\nja_assets = true");
        for (solid, expect_ok) in [(true, false), (false, true)] {
            let tag = if solid { "solid" } else { "nonsolid" };
            let area = format!(
                "schema_version = 1\nmodule = \"001ebo\"\n[[prop]]\nname = \"ja.crate\"\nsource = \"ja\"\nmodel = \"models/map_objects/test/crate.md3\"\nposition = [1.0, 2.0, 0.0]\nyaw = 0.0\nscale = 1.0\nsolid = {solid}\n"
            );
            let folder = scratch.folder(
                tag,
                &[
                    ("mod.toml", &manifest),
                    ("areas/001ebo.toml", area.as_bytes()),
                ],
            );
            let rel = folder.strip_prefix(scratch.path()).unwrap();
            let mods = [("ja-props", LayerKind::ModFolder, rel)];
            let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();

            let open_peer = |peer: &str, ja: &vfs::Install| {
                let store = store::Store::at(scratch.path().join(format!("store-{tag}-{peer}")));
                let install = open_with_profile_in_store_with_ja(
                    &discovery,
                    Game::Kotor2,
                    &loaded,
                    None,
                    &store,
                    Some(ja),
                )
                .unwrap();
                let w = install.sim_world(&base_fp);
                Credentials {
                    build: "sha-m2b".into(),
                    rules_edition: rules::EDITION,
                    combat_modes: Vec::new(),
                    sync_capable: false,
                    games: vec![GameFingerprint {
                        game: "tsl".into(),
                        digest: w.digest,
                        groups: w.groups,
                    }],
                    name: peer.into(),
                    reconnect: None,
                    client_mods: ClientModsSummary::default(),
                    target: Default::default(),
                }
            };
            let peer_a = open_peer("a", &ja_a);
            let peer_b = open_peer("b", &ja_b);
            assert_eq!(
                Credentials::check(&peer_a, &peer_b).is_ok(),
                expect_ok,
                "solid={solid} handshake mismatch"
            );
        }
    }

    /// A packed mod's bake (`bakes/<module>/*.klm` and `props.txt`) loads
    /// directly through `BakeSource` without writing any file to disk.
    #[test]
    fn packed_bake_loads_through_bake_source_without_disk_writes() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("packed-bake");
        let manifest = level_manifest("packed-bake", "k1", "lighting = true");

        // Build a valid 2x2 HDR `.klm` lightmap with bright warm texels.
        let texel = asset_odyssey::lightmap::pack_texel([0.75, 0.5, 0.25, 1.0]);
        let mut raw_mip0 = Vec::with_capacity(4 * 8);
        for _ in 0..4 {
            raw_mip0.extend_from_slice(&texel);
        }
        let klm_bytes = encode_klm_mip0_bytes(2, 2, &raw_mip0).unwrap();

        let src_dir = scratch.folder(
            "mod-src",
            &[
                ("mod.toml", &manifest),
                ("bakes/danm13/m13aa_01a.klm", &klm_bytes),
                ("bakes/danm13/props.txt", b"prop_a\n"),
            ],
        );
        let packed_dir = scratch.path().join("packed-only");
        fs::create_dir_all(&packed_dir).unwrap();
        let archive_path = packed_dir.join("packed-bake.kjkmod");
        fs::write(
            &archive_path,
            KjkmArchive::pack_dir(&src_dir, Compression::Store).unwrap(),
        )
        .unwrap();

        let before: Vec<String> = fs::read_dir(&packed_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();

        let source = ModSource::open(&archive_path).unwrap();
        let bake = BakeSource::from_mod_source(&source, "danm13");
        assert!(
            bake.dir_path().is_none(),
            "archive bake must not have a dir path"
        );
        assert!(bake.has_lightmaps());
        assert_eq!(bake.read_text("props.txt").as_deref(), Some("prop_a\n"));

        let stored = TextureIr {
            width: 2,
            height: 2,
            encoding: Encoding::Rgba8,
            mips: vec![vec![128u8; 2 * 2 * 4]],
            cube: false,
            faces: Vec::new(),
            frames: 1,
            frame_mips: Vec::new(),
            facts: TextureFacts::default(),
        };
        let decoded = kjk_game::viewer::detail_baked_from_source(&bake, "m13aa_01a", &stored)
            .expect("packed .klm lightmap must decode via BakeSource");
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(decoded.encoding, Encoding::Rgba16Float);

        let after: Vec<String> = fs::read_dir(&packed_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            before, after,
            "loading a packed bake must write no files to disk"
        );
        assert_eq!(
            vfs::kjkm::opens_of(&archive_path),
            1,
            "packed bake archive opened once"
        );
    }

    /// Global `--profile` and `--bake` flags reach every command that reads mod
    /// data, including the main menu, `--load`, menu restarts, CLI dispatch in
    /// `lib.rs` / `verbs.rs`, and the underlying command handlers.
    #[test]
    fn profile_flag_reaches_every_command() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("profile-wiring");
        let missing_profile = scratch.path().join("missing-profile.toml");
        let missing_str = missing_profile.to_string_lossy().into_owned();
        let profile_path = Path::new("profiles/dev.toml");

        let cases: &[(&str, Vec<&str>)] = &[
            (
                "main_menu",
                vec!["--profile", missing_str.as_str(), "--headless"],
            ),
            (
                "load_save",
                vec![
                    "--load",
                    "0001",
                    "--profile",
                    missing_str.as_str(),
                    "--headless",
                ],
            ),
            (
                "play_after",
                vec!["play", "--profile", missing_str.as_str(), "--headless"],
            ),
            (
                "play_before",
                vec!["--profile", missing_str.as_str(), "play", "--headless"],
            ),
            (
                "host",
                vec!["host", "--profile", missing_str.as_str(), "--headless"],
            ),
            (
                "join",
                vec![
                    "join",
                    "127.0.0.1:7777",
                    "--profile",
                    missing_str.as_str(),
                    "--headless",
                ],
            ),
            (
                "module",
                vec![
                    "module",
                    "k1",
                    "danm13",
                    "--profile",
                    missing_str.as_str(),
                    "--headless",
                ],
            ),
            (
                "detail_bake",
                vec![
                    "detail-bake",
                    "danm13",
                    "--lights",
                    "out",
                    "--profile",
                    missing_str.as_str(),
                ],
            ),
            (
                "collision_audit",
                vec![
                    "collision",
                    "audit",
                    "k1",
                    "danm13",
                    "--profile",
                    missing_str.as_str(),
                ],
            ),
            (
                "try_script",
                vec![
                    "try-script",
                    "k1",
                    "danm13",
                    "k_test",
                    "--profile",
                    missing_str.as_str(),
                ],
            ),
            (
                "try_conversation",
                vec![
                    "try-conversation",
                    "k1",
                    "danm13",
                    "dan13_vandar",
                    "--on",
                    "vandar",
                    "--profile",
                    missing_str.as_str(),
                ],
            ),
            (
                "sim_replay",
                vec![
                    "sim",
                    "replay",
                    "demo.kjkr",
                    "--profile",
                    missing_str.as_str(),
                ],
            ),
            (
                "sim_view",
                vec![
                    "sim",
                    "view",
                    "--profile",
                    missing_str.as_str(),
                    "--headless",
                ],
            ),
        ];

        for (label, argv) in cases {
            let parsed = kjk::parse_global_profile(argv)
                .unwrap_or_else(|err| panic!("{label}: parse failed: {err}"));
            assert_eq!(
                parsed.as_deref(),
                Some(missing_profile.as_path()),
                "{label}: --profile did not parse into Cli::profile"
            );
            // Dispatching with a missing `--profile` must fail immediately at
            // `cli_profile::load_flag` (exit code 2), catching any command arm
            // in `lib.rs` or `verbs.rs` that forgets to forward `cli.profile`.
            let exit = kjk::dispatch_cli_for_test(argv)
                .unwrap_or_else(|err| panic!("{label}: dispatch parse failed: {err}"));
            assert_eq!(
                exit,
                std::process::ExitCode::from(2),
                "{label}: command handler ignored --profile"
            );
        }

        // Exercise real profile wiring into every underlying handler with a
        // loaded profile whose mod declares `ja_assets = true` and a discovery
        // without Jedi Academy. Every handler must open/validate the profile
        // and return the mod-specific error rather than ignoring `profile`.
        let discovery = discovery_only(Game::Kotor2, &tsl_install(&scratch));
        let manifest = level_manifest("ja-wiring-probe", "tsl", "areas = true\nja_assets = true");
        let mod_dir = scratch.folder("ja-wiring-probe", &[("mod.toml", &manifest)]);
        let rel = mod_dir.strip_prefix(scratch.path()).unwrap();
        let mods = [("ja-wiring-probe", LayerKind::ModFolder, rel)];
        let loaded = std::sync::Arc::new(
            LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap(),
        );
        for (handler, result) in kjk::verify_profile_handlers(&discovery, &loaded) {
            let err = result.expect_err(&format!(
                "{handler} must reject ja_assets profile when Jedi Academy is missing"
            ));
            assert!(
                err.contains("ja-wiring-probe"),
                "{handler} did not forward LoadedProfile to level/JA validation, got: {err}"
            );
        }

        // Global `--bake <folder>` reaches commands both before and after subcommand.
        let bake_dir = Path::new("custom/bake");
        assert_eq!(
            kjk::parse_global_bake(&["--bake", "custom/bake", "play"])
                .unwrap()
                .as_deref(),
            Some(bake_dir)
        );
        assert_eq!(
            kjk::parse_global_bake(&["module", "k1", "danm13", "--bake", "custom/bake"])
                .unwrap()
                .as_deref(),
            Some(bake_dir)
        );

        // Menu restart forwards both `--profile` and `--bake`, and omits them when absent.
        let args: Vec<String> =
            restart_into_menu_args(Some("bye"), Some(profile_path), Some(bake_dir))
                .into_iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect();
        assert_eq!(
            args,
            vec![
                "--back-to-menu".to_string(),
                "--profile".to_string(),
                "profiles/dev.toml".to_string(),
                "--bake".to_string(),
                "custom/bake".to_string(),
                "--notice".to_string(),
                "bye".to_string(),
            ]
        );
        let bare_args: Vec<String> = restart_into_menu_args(None, None, None)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(bare_args, vec!["--back-to-menu".to_string()]);
    }

    /// A file in a mod folder saved twice in quick succession (within the 2s
    /// racy mtime window) and a `.kjkmod` archive repacked at the same path
    /// both produce fresh opens through the install cache.
    #[test]
    fn install_cache_sees_quick_folder_edits_and_archive_repacks() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("cache-freshness");
        let discovery = discovery_only(Game::Kotor2, &tsl_install(&scratch));
        let manifest = level_manifest("cache-mod", "tsl", "areas = true");
        let store = store::Store::at(scratch.path().join("store"));

        let area_v1 = "schema_version = 1\nmodule = \"001ebo\"\n[[box]]\nname = \"c.b1\"\ncentre = [1.0, 0.0, 0.5]\nsize = [1.0, 1.0, 1.0]\nyaw = 0.0\nrole = \"solid\"\n";
        let area_v2 = "schema_version = 1\nmodule = \"001ebo\"\n[[box]]\nname = \"c.b1\"\ncentre = [9.0, 0.0, 0.5]\nsize = [1.0, 1.0, 1.0]\nyaw = 0.0\nrole = \"solid\"\n";
        assert_eq!(
            area_v1.len(),
            area_v2.len(),
            "same-size quick overwrite exercises content hashing even when size and mtime match"
        );

        // 1. Mod folder quick edit
        let folder = scratch.folder(
            "quick-folder",
            &[
                ("mod.toml", &manifest),
                ("areas/001ebo.toml", area_v1.as_bytes()),
            ],
        );
        let rel_folder = folder.strip_prefix(scratch.path()).unwrap();
        let mods_folder = [("cache-mod", LayerKind::ModFolder, rel_folder)];

        let loaded_1 =
            LoadedProfile::from_profile(profile(&mods_folder), Some(scratch.path())).unwrap();
        let open_1 =
            open_with_profile_in_store(&discovery, Game::Kotor2, &loaded_1, None, &store).unwrap();
        let digest_1 = open_1.sim_profile_digest();
        assert_eq!(
            open_1.level_data().area("001ebo").unwrap().boxes[0].centre[0],
            1.0
        );

        fs::write(folder.join("areas/001ebo.toml"), area_v2).unwrap();
        let loaded_2 =
            LoadedProfile::from_profile(profile(&mods_folder), Some(scratch.path())).unwrap();
        let open_2 =
            open_with_profile_in_store(&discovery, Game::Kotor2, &loaded_2, None, &store).unwrap();
        assert_ne!(open_2.sim_profile_digest(), digest_1);
        assert_eq!(
            open_2.level_data().area("001ebo").unwrap().boxes[0].centre[0],
            9.0
        );

        // 2. Archive repacked at the same path
        let archive_path = scratch.path().join("same-path.kjkmod");
        let rel_archive = archive_path.strip_prefix(scratch.path()).unwrap();
        let mods_archive = [("cache-mod", LayerKind::KjkMod, rel_archive)];

        let src_1 = scratch.folder(
            "arc-v1",
            &[
                ("mod.toml", &manifest),
                ("areas/001ebo.toml", area_v1.as_bytes()),
            ],
        );
        fs::write(
            &archive_path,
            KjkmArchive::pack_dir(&src_1, Compression::Store).unwrap(),
        )
        .unwrap();
        let arc_loaded_1 =
            LoadedProfile::from_profile(profile(&mods_archive), Some(scratch.path())).unwrap();
        let arc_open_1 =
            open_with_profile_in_store(&discovery, Game::Kotor2, &arc_loaded_1, None, &store)
                .unwrap();
        let arc_digest_1 = arc_open_1.sim_profile_digest();

        let src_2 = scratch.folder(
            "arc-v2",
            &[
                ("mod.toml", &manifest),
                ("areas/001ebo.toml", area_v2.as_bytes()),
            ],
        );
        fs::write(
            &archive_path,
            KjkmArchive::pack_dir(&src_2, Compression::Store).unwrap(),
        )
        .unwrap();
        let arc_loaded_2 =
            LoadedProfile::from_profile(profile(&mods_archive), Some(scratch.path())).unwrap();
        let arc_open_2 =
            open_with_profile_in_store(&discovery, Game::Kotor2, &arc_loaded_2, None, &store)
                .unwrap();
        assert_ne!(arc_open_2.sim_profile_digest(), arc_digest_1);
        assert_eq!(
            arc_open_2.level_data().area("001ebo").unwrap().boxes[0].centre[0],
            9.0
        );
    }

    /// Finding 1: `import_verbs::area_cache_keys` includes `full_profile_digest`,
    /// so both the template cache key and the stock cache key miss when a mod changes.
    #[test]
    fn area_cache_keys_change_with_mod() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("area-cache-keys");
        let discovery = discovery_only(Game::Kotor2, &tsl_install(&scratch));
        let manifest = level_manifest("cache-key-mod", "tsl", "areas = true");
        let store = store::Store::at(scratch.path().join("store"));

        let open_with_radius = |tag: &str, radius: f32| {
            let area = format!(
                "schema_version = 1\nmodule = \"001ebo\"\n[[light]]\nname = \"k.l1\"\nat = [0.0, 0.0, 2.0]\ncolour = [1.0, 1.0, 1.0]\nradius = {radius}\n"
            );
            let folder = scratch.folder(
                tag,
                &[
                    ("mod.toml", &manifest),
                    ("areas/001ebo.toml", area.as_bytes()),
                ],
            );
            let rel = folder.strip_prefix(scratch.path()).unwrap();
            let mods = [("cache-key-mod", LayerKind::ModFolder, rel)];
            let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();
            open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store).unwrap()
        };

        let vanilla_loaded =
            LoadedProfile::from_profile(profile(&[]), Some(scratch.path())).unwrap();
        let vanilla =
            open_with_profile_in_store(&discovery, Game::Kotor2, &vanilla_loaded, None, &store)
                .unwrap();
        let mod_a = open_with_radius("r5", 5.0);
        let mod_b = open_with_radius("r9", 9.0);

        let k_vanilla = kjk_game::import_verbs::area_cache_keys(&vanilla).expect("vanilla keys");
        let k_a = kjk_game::import_verbs::area_cache_keys(&mod_a).expect("mod_a keys");
        let k_b = kjk_game::import_verbs::area_cache_keys(&mod_b).expect("mod_b keys");

        assert_ne!(
            k_vanilla.0, k_a.0,
            "template cache key must miss when mod added"
        );
        assert_ne!(
            k_vanilla.1, k_a.1,
            "stock cache key must miss when mod added"
        );
        assert_ne!(k_a.0, k_b.0, "template cache key must miss when mod edited");
        assert_ne!(k_a.1, k_b.1, "stock cache key must miss when mod edited");
    }

    /// When a save's level cannot be found, `session_flow::mod_gone_for` names
    /// the missing mod(s) from the save's `meta.mods`.
    #[test]
    fn missing_mod_save_message_names_missing_mod() {
        approved_tests::init_stage_plugins();
        let missing = vec![
            saves::SavedModMeta {
                id: "my-custom-level".into(),
                version: "1.0.0".into(),
                schema_version: 0,
                digest: String::new(),
            },
            saves::SavedModMeta {
                id: "companion-pack".into(),
                version: "0.2.0".into(),
                schema_version: 0,
                digest: String::new(),
            },
        ];

        type ModGoneCase<'a> = (
            &'a str,
            &'a str,
            bool,
            &'a [saves::SavedModMeta],
            &'a [&'a str],
        );
        let missing_err = vfs::resolver::ResolveError::NoSuchModule("my_map".into()).to_string();
        let cases: &[ModGoneCase<'_>] = &[
            (
                "missing_level_with_two_mods",
                missing_err.as_str(),
                true,
                &missing,
                &["my-custom-level", "companion-pack"],
            ),
            (
                "missing_level_single_mod",
                missing_err.as_str(),
                true,
                &missing[..1],
                &["my-custom-level"],
            ),
            (
                "unrelated_error_unchanged",
                "permission denied",
                true,
                &missing,
                &["permission denied"],
            ),
        ];

        for (label, why, saved, mods, must_contain) in cases {
            let msg = mod_gone_for((*why).to_string(), *saved, mods, None);
            for needle in *must_contain {
                assert!(
                    msg.contains(needle),
                    "{label}: expected {msg:?} to contain {needle:?}"
                );
            }
        }
    }

    /// `fitted_lights::grid_key` changes when a light kind or an area's
    /// lighting fields change, and stays identical when only non-lighting data
    /// (boxes, props, panels, quests, scripts) changes.
    #[test]
    fn fitted_grid_key_follows_light_inputs() {
        approved_tests::init_stage_plugins();
        let scene = LoadedScene {
            name: "danm13".into(),
            lit: true,
            ..Default::default()
        };

        let empty = LevelData::default();
        let base_key = fitted_lights::grid_key(&scene, "k1", &LightInputs::of("danm13", &empty));

        let parse_area = |toml: &str| {
            let mut ld = LevelData::default();
            let area = level_data::AreaFile::parse(toml).unwrap();
            ld.areas.insert(area.module.clone(), area);
            ld
        };

        let cases: &[(&str, LevelData, bool)] = &[
            (
                "box_only",
                parse_area(
                    "schema_version = 1\nmodule = \"danm13\"\n[[box]]\nname = \"t.b1\"\ncentre = [1.0, 2.0, 3.0]\nsize = [2.0, 2.0, 2.0]\nyaw = 0.0\nrole = \"solid\"\n",
                ),
                false,
            ),
            (
                "prop_and_panel_only",
                parse_area(
                    "schema_version = 1\nmodule = \"danm13\"\n[[prop]]\nname = \"t.p1\"\nsource = \"kotor\"\nmodel = \"plc_chair\"\nposition = [0.0, 0.0, 0.0]\nyaw = 0.0\nscale = 1.0\nsolid = false\n[[panel]]\nname = \"t.pan1\"\ntexture = \"lda_wall01\"\nposition = [0.0, 0.0, 1.0]\nsize = [2.0, 0.1, 2.0]\nyaw = 0.0\nscale = 1.0\ntile = 1.0\noffset = [0.0, 0.0]\nsolid = true\n",
                ),
                false,
            ),
            (
                "other_module_light",
                parse_area(
                    "schema_version = 1\nmodule = \"tar_m02aa\"\n[[light]]\nname = \"t.l1\"\nat = [0.0, 0.0, 2.0]\ncolour = [1.0, 1.0, 1.0]\nradius = 5.0\n",
                ),
                false,
            ),
            (
                "area_light",
                parse_area(
                    "schema_version = 1\nmodule = \"danm13\"\n[[light]]\nname = \"t.l1\"\nat = [0.0, 0.0, 2.0]\ncolour = [1.0, 1.0, 1.0]\nradius = 5.0\n",
                ),
                true,
            ),
            (
                "area_lamp",
                parse_area(
                    "schema_version = 1\nmodule = \"danm13\"\n[[lamp]]\nname = \"t.lp1\"\nmodel = \"m13aa_01a\"\non = \"room\"\nat = [1.0, 2.0, 3.0]\n",
                ),
                true,
            ),
            (
                "own_lights_true",
                parse_area("schema_version = 1\nmodule = \"danm13\"\nown_lights = true\n"),
                true,
            ),
            (
                "area_sun",
                parse_area(
                    "schema_version = 1\nmodule = \"danm13\"\n[sun]\nat = [50.0, 50.0, 100.0]\ncolour = [1.0, 0.9, 0.8]\nmultiplier = 1.0\nradius = 500.0\n",
                ),
                true,
            ),
            (
                "lighting_kinds",
                {
                    let mut ld = LevelData::default();
                    ld.kinds = level_data::KindsFile::parse(
                        "schema_version = 1\n[[kind]]\ntexture = \"plc_bed1\"\non = \"placeable\"\nlamp = false\n",
                    )
                    .unwrap()
                    .kinds;
                    ld
                },
                true,
            ),
        ];

        for (label, ld, expects_change) in cases {
            let key = fitted_lights::grid_key(&scene, "k1", &LightInputs::of("danm13", ld));
            assert_eq!(
                key != base_key,
                *expects_change,
                "grid_key change expectation failed for {label}"
            );
        }
    }

    /// Decision D23 lighting rules under Enhanced and Classic lighting.
    #[test]
    fn lighting_rules_d23_enhanced_and_classic() {
        approved_tests::init_stage_plugins();
        // 1. Mode resolution table:
        // (label, classic, lightmaps, bake_override, mod_bake, mod_lights, accepted_bake, expected)
        type ModeCase = (
            &'static str,
            bool,
            bool,
            bool,
            bool,
            bool,
            bool,
            (Mode, bool),
        );
        let mode_cases: &[ModeCase] = &[
            (
                "enhanced_official_bake_no_mod",
                false,
                true,
                false,
                false,
                false,
                true,
                (Mode::Baked, true),
            ),
            (
                "enhanced_mod_lights_no_mod_bake_renders_live",
                false,
                true,
                false,
                false,
                true,
                true,
                (Mode::Live, false),
            ),
            (
                "enhanced_mod_lights_with_mod_bake_renders_baked",
                false,
                true,
                false,
                true,
                true,
                true,
                (Mode::Baked, true),
            ),
            (
                "classic_keeps_mod_lights_and_bakes_off",
                true,
                true,
                false,
                true,
                true,
                true,
                (Mode::Off, false),
            ),
            (
                "explicit_bake_flag_overrides_live",
                false,
                false,
                true,
                false,
                true,
                true,
                (Mode::Baked, true),
            ),
        ];

        for &(label, classic, lightmaps, bake_override, mod_bake, mod_lights, accepted, expected) in
            mode_cases
        {
            let got = kjk_game::light_mode::resolve_mode(
                None,
                classic,
                lightmaps,
                bake_override,
                mod_bake,
                mod_lights,
                accepted,
            );
            assert_eq!(got, expected, "resolve_mode failed for {label}");
        }

        // 2. Additive vs `own_lights = true` vs Classic for `placed_for_area` and `lamps::of_area`.
        // `602dan` has built-in placed lights in `data/lights/fittings.toml`.
        let empty = LevelData::default();
        let builtin_602dan = fitted_lights::placed_for_area("602dan", &empty, false);
        assert!(
            !builtin_602dan.is_empty(),
            "602dan must have built-in placed lights in fittings.toml"
        );

        let mut additive = LevelData::default();
        additive.areas.insert(
            "602dan".into(),
            level_data::AreaFile::parse(
                "schema_version = 1\nmodule = \"602dan\"\n[[light]]\nname = \"m.l1\"\nat = [1.0, 2.0, 3.0]\ncolour = [1.0, 1.0, 1.0]\nradius = 5.0\n[[lamp]]\nname = \"m.lp1\"\nmodel = \"m01aa_01a\"\non = \"room\"\nat = [1.0, 2.0, 3.0]\n",
            )
            .unwrap(),
        );
        let mut own = additive.clone();
        own.areas.get_mut("602dan").unwrap().own_lights = Some(true);

        // Enhanced additive: built-in + 1 mod light.
        assert_eq!(
            fitted_lights::placed_for_area("602dan", &additive, false).len(),
            builtin_602dan.len() + 1
        );
        // Enhanced own_lights = true: built-in turned off, only the 1 mod light remains.
        assert_eq!(
            fitted_lights::placed_for_area("602dan", &own, false).len(),
            1
        );
        // Classic: both built-in and mod lights stay off.
        assert!(fitted_lights::placed_for_area("602dan", &additive, true).is_empty());
        assert!(fitted_lights::placed_for_area("602dan", &own, true).is_empty());

        // Lamps under Enhanced vs Classic.
        let builtin_lamps = lamps::of_area(Game::Kotor2, "602dan", &empty, false).len();
        assert_eq!(
            lamps::of_area(Game::Kotor2, "602dan", &additive, false).len(),
            builtin_lamps + 1
        );
        assert_eq!(lamps::of_area(Game::Kotor2, "602dan", &own, false).len(), 1);
        assert!(lamps::of_area(Game::Kotor2, "602dan", &additive, true).is_empty());
        assert!(lamps::of_area(Game::Kotor2, "602dan", &own, true).is_empty());
    }

    /// M1 deferral: `kjk_game::lamps::light_mesh` extracts a single node's mesh,
    /// centers its bounds at the origin, drops lightmap/uv2, disables shadow,
    /// glows when unlit, and refuses missing or meshless nodes.
    #[test]
    fn lamp_light_mesh() {
        approved_tests::init_stage_plugins();
        let mut world = IDENTITY;
        world[3] = [10.0, 20.0, 30.0, 1.0];

        let make_model = |self_illum: [f32; 3]| ModelIr {
            id: 0,
            name: "room_a".into(),
            supermodel: None,
            nodes: vec![
                NodeIr {
                    name: "root".into(),
                    parent: None,
                    translation: [0.0; 3],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    world: IDENTITY,
                    animated: false,
                },
                NodeIr {
                    name: "lamp_panel".into(),
                    parent: Some(0),
                    translation: [10.0, 20.0, 30.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    world,
                    animated: false,
                },
            ],
            meshes: vec![MeshIr {
                node: 1,
                texture: Some("lts_pnl01".into()),
                lightmap: Some("m13aa_01a_lm".into()),
                positions: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 4.0, 0.0]],
                normals: vec![[0.0, 0.0, -1.0]; 3],
                uv1: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
                uv2: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
                indices: vec![0, 1, 2],
                diffuse: [1.0; 3],
                ambient: [1.0; 3],
                alpha: 1.0,
                self_illum,
                shadow: true,
                transparency_hint: 0,
                skinned: false,
                uv_scroll: None,
                dangly: None,
                skin: None,
                referenced: false,
            }],
            lights: Vec::new(),
            emitters: Vec::new(),
            animations: Vec::new(),
            animation_scale: 1.0,
            affected_by_fog: true,
            refusals: Vec::new(),
            folded: Vec::new(),
        };

        let unlit = lamps::light_mesh(make_model([0.0; 3]), "LAMP_PANEL").unwrap();
        assert_eq!(unlit.nodes.len(), 1);
        assert_eq!(unlit.meshes.len(), 1);
        let mesh = &unlit.meshes[0];
        assert_eq!(mesh.node, 0);
        assert!(mesh.lightmap.is_none());
        assert!(mesh.uv2.is_empty());
        assert!(!mesh.shadow);
        assert_eq!(mesh.self_illum, [1.0; 3]);
        // Bounds of [10..12, 20..24, 30..30] centered at origin -> [-1..1, -2..2, 0..0].
        assert_eq!(mesh.positions[0], [-1.0, -2.0, 0.0]);
        assert_eq!(mesh.positions[2], [1.0, 2.0, 0.0]);

        // Existing self_illum is preserved.
        let lit = lamps::light_mesh(make_model([0.4, 0.5, 0.6]), "lamp_panel").unwrap();
        assert_eq!(lit.meshes[0].self_illum, [0.4, 0.5, 0.6]);

        // Missing node and meshless node return errors.
        assert!(lamps::light_mesh(make_model([0.0; 3]), "no_such_node").is_err());
        assert!(lamps::light_mesh(make_model([0.0; 3]), "root").is_err());
    }

    /// Decision D25: a mod declaring `ja_assets` requires Jedi Academy in every
    /// walking mode, is refused with a message naming the mod when Jedi Academy
    /// is missing, and passes `kjk mod check --strict` with skipped JA checks
    /// listed in the summary when Jedi Academy is absent.
    #[test]
    fn ja_assets_refused_without_ja_and_skipped_in_mod_check() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("ja-assets-d25");
        let discovery = discovery_only(Game::Kotor2, &tsl_install(&scratch));
        let manifest = level_manifest("ja-decor-mod", "tsl", "areas = true\nja_assets = true");
        let area = "schema_version = 1\nmodule = \"001ebo\"\n[[prop]]\nname = \"ja.p1\"\nsource = \"ja\"\nmodel = \"models/map_objects/test/crate.md3\"\nposition = [0.0, 0.0, 0.0]\nyaw = 0.0\nscale = 1.0\nsolid = false\n";
        let mod_dir = scratch.folder(
            "ja-decor-mod",
            &[
                ("mod.toml", &manifest),
                ("areas/001ebo.toml", area.as_bytes()),
            ],
        );
        let rel = mod_dir.strip_prefix(scratch.path()).unwrap();
        let mods = [("ja-decor-mod", LayerKind::ModFolder, rel)];
        let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();

        assert!(
            ja_required_for_profile(Some(&loaded)),
            "ja_required_for_profile must be true for any active mod declaring ja_assets"
        );

        let store = store::Store::at(scratch.path().join("store"));
        let err = match open_with_profile_in_store_with_ja(
            &discovery,
            Game::Kotor2,
            &loaded,
            None,
            &store,
            None,
        ) {
            Ok(_) => panic!("opening a profile with ja_assets without JA must fail"),
            Err(err) => err,
        };
        assert!(
            err.contains("ja-decor-mod"),
            "refusal must name the mod, got: {err}"
        );

        // `kjk mod check --strict` with no JA install passes and lists skipped checks.
        let empty_discovery = vfs::Discovery::default();
        let (code, json_out) = kjk::cli_mod::exec_check_with_discovery(
            &mod_dir,
            kjk::cli_mod::OutputFormat::Json,
            true,
            &empty_discovery,
        );
        assert_eq!(
            code,
            std::process::ExitCode::SUCCESS,
            "mod check --strict must pass without JA: {json_out}"
        );
        let val: serde_json::Value = serde_json::from_str(&json_out).unwrap();
        assert_eq!(val["status"], "ok");
        assert!(val["ja_assets_checked"].is_null());
        let skipped = val["skipped_checks"].as_array().unwrap();
        assert!(
            skipped
                .iter()
                .any(|s| s.as_str().is_some_and(|t| t.contains("Jedi Academy"))),
            "expected skipped Jedi Academy check in {json_out}"
        );
    }

    /// `kjk mod new --template studio`, profile `level_changes` reporting, and
    /// `project_props` collision-free baked names (finding 79) + bounds check
    /// (finding 87).
    #[test]
    fn studio_template_profile_changes_and_prop_safety() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("mod-cmds-and-props");
        let empty_discovery = vfs::Discovery::default();

        // 1. `kjk mod new --template studio` passes `kjk mod check --strict`, `pack`, and `verify`.
        let scaffold = scratch.path().join("my-studio-mod");
        let (code, msg) = kjk::cli_mod::exec_new(
            &scaffold,
            kjk::cli_mod::ModTemplate::Studio,
            "k1",
            None,
            None,
        );
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{msg}");
        let (code, check_out) = kjk::cli_mod::exec_check_with_discovery(
            &scaffold,
            kjk::cli_mod::OutputFormat::Json,
            true,
            &empty_discovery,
        );
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{check_out}");
        let packed = scratch.path().join("my-studio-mod.kjkmod");
        let (code, pack_out) = kjk::cli_mod_pkg::exec_pack(
            &scaffold,
            Some(&packed),
            kjk::cli_mod_pkg::PackCompression::Store,
            None,
            kjk::cli_mod::OutputFormat::Json,
        );
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{pack_out}");
        let (code, verify_out) = kjk::cli_mod_pkg::exec_verify(
            &packed,
            None,
            None,
            false,
            kjk::cli_mod::OutputFormat::Json,
        );
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{verify_out}");

        // 2. Profile `kjk mod check` reports cross-mod area entry replacements.
        let m1 = level_manifest("base-area", "tsl", "areas = true");
        let m2 = level_manifest("patch-area", "tsl", "areas = true");
        let d1 = scratch.folder(
            "base-area",
            &[
                ("mod.toml", &m1),
                (
                    "areas/001ebo.toml",
                    b"schema_version = 1\nmodule = \"001ebo\"\n[[box]]\nname = \"shared.b1\"\ncentre = [1.0, 0.0, 0.5]\nsize = [1.0, 1.0, 1.0]\nyaw = 0.0\nrole = \"solid\"\n",
                ),
            ],
        );
        let d2 = scratch.folder(
            "patch-area",
            &[
                ("mod.toml", &m2),
                (
                    "areas/001ebo.toml",
                    b"schema_version = 1\nmodule = \"001ebo\"\n[[box]]\nname = \"shared.b1\"\ncentre = [2.0, 0.0, 0.5]\nsize = [1.0, 1.0, 1.0]\nyaw = 0.0\nrole = \"solid\"\n",
                ),
            ],
        );
        let prof_path = scratch.path().join("check.toml");
        fs::write(
            &prof_path,
            format!(
                "schema_version = 1\nname = \"check\"\ngame = \"tsl\"\n\n[[layers]]\nname = \"base\"\nkind = \"install\"\nenabled = true\n\n[[layers]]\nname = \"base-area\"\nkind = \"mod_folder\"\npath = \"{}\"\nenabled = true\n\n[[layers]]\nname = \"patch-area\"\nkind = \"mod_folder\"\npath = \"{}\"\nenabled = true\n",
                d1.display(),
                d2.display()
            ),
        )
        .unwrap();
        let (code, prof_out) = kjk::cli_mod::exec_check_with_discovery(
            &prof_path,
            kjk::cli_mod::OutputFormat::Json,
            true,
            &empty_discovery,
        );
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{prof_out}");
        let val: serde_json::Value = serde_json::from_str(&prof_out).unwrap();
        let changes = val["level_changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1, "expected 1 level replacement: {prof_out}");
        assert_eq!(changes[0]["from"], "base-area");
        assert_eq!(changes[0]["by"], "patch-area");
        assert_eq!(changes[0]["entry"], "box:shared.b1");

        // 3. Finding 79: two props sharing first 24 characters get distinct baked names.
        let prop_a = level_data::area::Prop {
            name: "very_long_shared_prefix_name_alpha".into(),
            source: level_data::area::Source::Kotor,
            model: "plc_chair".into(),
            position: [0.0; 3],
            yaw: 0.0,
            scale: 1.0,
            solid: false,
            bounds: None,
        };
        let prop_b = level_data::area::Prop {
            name: "very_long_shared_prefix_name_beta".into(),
            ..prop_a.clone()
        };
        assert_ne!(
            project_props::baked_name(project_props::SceneProp::Prop(&prop_a)),
            project_props::baked_name(project_props::SceneProp::Prop(&prop_b)),
            "baked_name must not collide on names sharing their first 24 characters"
        );

        // 4. Finding 87: `lay_out` skips out-of-range triangle indices safely without panicking.
        let mut placed = kjk_game::viewer::Placed {
            ir: ModelIr {
                id: 0,
                name: "bad".into(),
                supermodel: None,
                nodes: vec![NodeIr {
                    name: "root".into(),
                    parent: None,
                    translation: [0.0; 3],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    world: IDENTITY,
                    animated: false,
                }],
                meshes: vec![MeshIr {
                    node: 0,
                    texture: Some("tex".into()),
                    lightmap: None,
                    positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                    normals: vec![[0.0, 0.0, 1.0]; 3],
                    uv1: vec![[0.0, 0.0]; 3],
                    uv2: Vec::new(),
                    // Second triangle references index 99 (out of bounds).
                    indices: vec![0, 1, 2, 0, 99, 2],
                    diffuse: [1.0; 3],
                    ambient: [1.0; 3],
                    alpha: 1.0,
                    self_illum: [0.0; 3],
                    shadow: true,
                    transparency_hint: 0,
                    skinned: false,
                    uv_scroll: None,
                    dangly: None,
                    skin: None,
                    referenced: false,
                }],
                lights: Vec::new(),
                emitters: Vec::new(),
                animations: Vec::new(),
                animation_scale: 1.0,
                affected_by_fog: false,
                refusals: Vec::new(),
                folded: Vec::new(),
            },
            offset: [0.0; 3],
            facing: 0.0,
            is_static: true,
            attach: None,
            hook: None,
            hook_local: None,
            clip: None,
            envmap: None,
            room_glow: false,
        };
        let side = project_props::lay_out(&mut placed, "lm_test");
        assert!(side > 0);
    }

    /// `BakeSource::from_mod_source` matches mixed-case module folders under
    /// `bakes/` (such as `bakes/DanM13/`) case-insensitively and preserves the
    /// on-disk directory name so folder mods work on case-sensitive filesystems.
    #[test]
    fn bake_source_matches_mixed_case_module_dir() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("mixed-case-bake");
        let texel = asset_odyssey::lightmap::pack_texel([0.75, 0.5, 0.25, 1.0]);
        let raw_mip0: Vec<u8> = std::iter::repeat_n(texel, 4).flatten().collect();
        let klm = encode_klm_mip0_bytes(2, 2, &raw_mip0).unwrap();
        let manifest = level_manifest("mixed-bake", "k1", "lighting = true");
        let mod_dir = scratch.folder(
            "mixed-bake",
            &[
                ("mod.toml", &manifest),
                ("bakes/DanM13/m13aa_01a.klm", &klm),
            ],
        );

        let source = ModSource::open(&mod_dir).unwrap();
        let bake = BakeSource::from_mod_source(&source, "danm13");
        assert!(bake.has_lightmaps(), "mixed-case bakes/DanM13 must load");
        assert_eq!(
            bake.dir_path()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some("DanM13"),
            "BakeSource::from_mod_source must resolve actual mixed-case directory name"
        );
        assert_eq!(bake.read("m13aa_01a.klm").as_deref(), Some(klm.as_slice()));

        let solved = SolvedMod {
            manifest: record::ModManifest::from_toml(std::str::from_utf8(&manifest).unwrap())
                .unwrap(),
            root: mod_dir.clone(),
            profile_index: Some(0),
        };
        let mut sources = record::ModSources::default();
        sources.insert(mod_dir, source);
        let ld = LevelData::from_profile(&[solved], &sources, None).unwrap();
        let found = ld
            .bake("danm13")
            .expect("LevelData must index mixed-case bake");
        assert!(found.has_lightmaps());
    }

    /// On the main `play`/`host`/`join` path (`play::load`), a mod that needs
    /// Jedi Academy pauses when Jedi Academy is absent. The game then opens
    /// the install, and the error is about the module that the install does
    /// not have. A replay of a recording that was made with Jedi Academy
    /// needs that mod, so it is refused with a message naming the mod. A mod
    /// can say in three ways that it needs Jedi Academy (D25, changed by the
    /// mod manager's milestone M4).
    #[test]
    fn play_load_pauses_a_mod_that_needs_jedi_academy_and_refuses_its_replay() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("play-ja-missing");
        let discovery = discovery_only(Game::Kotor2, &tsl_install(&scratch));
        let needs = [
            "[capabilities]\nareas = true\nja_assets = true\n",
            "[requires]\ngames = [\"ja\"]\n",
            "[requires]\ninterfaces = [\"combat.realtime@1\"]\n",
        ];
        for (at, needs) in needs.into_iter().enumerate() {
            let id = format!("odyssey-ja-mod-{at}");
            let manifest = format!(
                "[mod]\nid = {id:?}\nname = \"Odyssey JA Mod\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.4\"\n{needs}"
            );
            let mod_dir = scratch.folder(&id, &[("mod.toml", manifest.as_bytes())]);
            let rel = mod_dir.strip_prefix(scratch.path()).unwrap();
            let mods = [(id.as_str(), LayerKind::ModFolder, rel)];
            let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path()));
            let loaded = std::sync::Arc::new(loaded.expect(needs));
            let recording = crate::optional_ja::empty_recording(false);
            for (replay, expected) in [
                (None, "001ebo"),
                (Some(recording), "The recording was made with the mod"),
            ] {
                let replays = replay.is_some();
                let options = options_of_module(&loaded, replay);
                let Err(err) = kjk_game::play::load(&discovery, &options) else {
                    panic!("play::load must refuse an install without modules");
                };
                assert!(err.contains(expected), "{needs}: {err}");
                assert!(!err.contains("is required"), "{needs}: {err}");
                assert_eq!(err.contains(&id), replays, "{needs}: {err}");
            }
        }
    }

    /// What starts the module `001ebo` with the profile `loaded`.
    fn options_of_module(
        loaded: &std::sync::Arc<LoadedProfile>,
        replay: Option<sim::Recording>,
    ) -> kjk_game::play::Options<'static> {
        kjk_game::play::Options {
            aim: None,
            stage: "001ebo",
            arrive: None,
            bodies: kjk_game::play::bodies("", "").unwrap(),
            moves: None,
            camera: None,
            quirks: false,
            trace: None,
            hostile: &[],
            allies: &[],
            seats: 1,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            sim_blades: false,
            replay,
            seat: 0,
            globals: &[],
            quests: &[],
            scripts: &[],
            followers: &[],
            gold: None,
            xp: None,
            items: &[],
            equip: &[],
            talk: None,
            at: None,
            party: &[],
            save: None,
            inexact: None,
            story: None,
            made: None,
            profile: Some(std::sync::Arc::clone(loaded)),
            bake: None,
            combat_modes: approved_tests::combat_modes(),
            force_stand_in: false,
        }
    }

    /// `detail_bake::probes` verifies opacity-only alpha colour weighting, and
    /// `viewer::candidate_bake_paths_for` orders mod bakes before `--bake` so
    /// non-matching overrides fall back across areas while Classic skips mod bakes.
    #[test]
    fn detail_bake_texture_mean_and_candidate_bakes_order() {
        approved_tests::init_stage_plugins();
        for (name, outcome) in kjk::probes::detail_bake() {
            if let Err(err) = outcome {
                panic!("detail_bake probe {name} failed: {err}");
            }
        }

        let scratch = Scratch::new("candidate-bakes");
        let texel = asset_odyssey::lightmap::pack_texel([0.75, 0.5, 0.25, 1.0]);
        let raw_mip0: Vec<u8> = std::iter::repeat_n(texel, 4).flatten().collect();
        let klm = encode_klm_mip0_bytes(2, 2, &raw_mip0).unwrap();
        let mod_bake_dir = scratch.folder("mod_bake", &[("m13aa_01a.klm", &klm)]);
        let cli_bake_dir = scratch.folder("cli_bake", &[("m02aa_01a.klm", &klm)]);

        let mut ld = LevelData::default();
        ld.bakes
            .insert("danm13".into(), BakeSource::Dir(mod_bake_dir.clone()));

        let enhanced = kjk_game::viewer::candidate_bake_paths_for(
            "danm13",
            "m13aa",
            &ld,
            Some(&cli_bake_dir),
            false,
            false,
        );
        assert_eq!(
            enhanced,
            vec![Some(mod_bake_dir), Some(cli_bake_dir.clone())],
            "mod bake must precede --bake override so fallback works across areas"
        );

        let classic = kjk_game::viewer::candidate_bake_paths_for(
            "danm13",
            "m13aa",
            &ld,
            Some(&cli_bake_dir),
            false,
            true,
        );
        assert_eq!(classic, vec![Some(cli_bake_dir)]);
    }

    /// Fitted-lights RT gating (`rt_fitted_wanted_for`), bounded work on giant
    /// triangles and unmipped HD lightmaps, degenerate-UV `parts`, finite
    /// guards in `grid`, and cooperative cancellation.
    #[test]
    fn fitted_lights_resilience_rt_gating_and_cancellation() {
        use asset_odyssey::model::LightIr;
        use glam::{Vec2, Vec3, Vec4};
        use kjk_game::light_mode::rt_fitted_wanted_for;
        use kjk_game::render_options::RtDirectMode;
        use kjk_game::viewer::{Placed, RoomView};
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        use std::time::Instant;

        approved_tests::init_stage_plugins();

        // 1. Classic and Enhanced+RT-off presets must never request RT fitted lights.
        assert!(!rt_fitted_wanted_for(
            true,
            true,
            true,
            false,
            false,
            false,
            RtDirectMode::Off,
            false,
            false,
        ));
        assert!(!rt_fitted_wanted_for(
            true,
            true,
            true,
            false,
            true,
            true,
            RtDirectMode::All,
            true,
            true,
        ));
        assert!(!rt_fitted_wanted_for(
            true,
            true,
            false,
            false,
            false,
            false,
            RtDirectMode::Off,
            false,
            false,
        ));
        assert!(!rt_fitted_wanted_for(
            false,
            true,
            false,
            false,
            true,
            true,
            RtDirectMode::All,
            true,
            true,
        ));
        assert!(!rt_fitted_wanted_for(
            true,
            false,
            false,
            false,
            true,
            true,
            RtDirectMode::All,
            true,
            true,
        ));
        // Ultra Shadows or any active RT pass under Enhanced does want the grid.
        assert!(rt_fitted_wanted_for(
            true,
            true,
            false,
            false,
            false,
            true,
            RtDirectMode::Off,
            false,
            false,
        ));
        assert!(rt_fitted_wanted_for(
            true,
            true,
            false,
            false,
            true,
            false,
            RtDirectMode::Auto,
            false,
            false,
        ));
        assert!(rt_fitted_wanted_for(
            true,
            true,
            false,
            false,
            false,
            false,
            RtDirectMode::Off,
            true,
            false,
        ));

        // 2. Non-finite lights in `grid()` must terminate cleanly without hanging.
        let nan_lights = vec![
            fitted_lights::GridLight {
                position_radius: Vec4::new(f32::NAN, 0.0, 0.0, 10.0),
                colour: Vec3::ONE,
                way: Vec4::ZERO,
                aim: Vec4::ZERO,
                room: None,
                air: 1.0,
                bright: false,
            },
            fitted_lights::GridLight {
                position_radius: Vec4::new(f32::INFINITY, 0.0, 0.0, f32::INFINITY),
                colour: Vec3::ONE,
                way: Vec4::new(1.0, 0.0, 0.0, f32::INFINITY),
                aim: Vec4::ZERO,
                room: None,
                air: 1.0,
                bright: false,
            },
        ];
        let g = fitted_lights::grid(&nan_lights, &[], &[]);
        assert!(!g.is_empty());

        // 3. Degenerate-UV glowing mesh (`across == ZERO`) and extreme-coordinate
        // bent mesh must not stall `parts()` or OOM `lengths()`.
        let mut tex_px = vec![[0.2f32; 3]; 64 * 64];
        for px in tex_px.iter_mut().take(64 * 24) {
            *px = [1.0, 1.0, 1.0];
        }
        let lamp_tex = fitted_lights::LampTexture::new(64, 64, tex_px);
        let mut corners = Vec::new();
        let mut uv = Vec::new();
        for i in 0..32 {
            let x = i as f32 * 0.5;
            corners.extend([
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(x + 0.5, 0.0, 0.0),
                Vec3::new(x, 4.0, 0.0),
            ]);
            // Degenerate collinear UVs (turn == 0 => across == ZERO).
            uv.extend([
                Vec2::new(0.1, 0.1),
                Vec2::new(0.2, 0.1),
                Vec2::new(0.3, 0.1),
            ]);
        }
        let t_parts = Instant::now();
        let _ = fitted_lights::parts(&corners, &uv, Some(&lamp_tex), true);
        assert!(
            t_parts.elapsed().as_secs_f64() < 1.0,
            "degenerate-UV parts() stalled: {:?}",
            t_parts.elapsed()
        );
        // Extreme coordinates must not OOM `lengths()`.
        let extreme = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1e9, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
        ];
        let _ = fitted_lights::parts(&extreme, &[], None, true);

        // 4. Giant triangles + unmipped 2048x2048 varied lightmap + non-finite
        // vertices must finish quickly and respect cooperative cancellation.
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uv2 = Vec::new();
        let mut indices = Vec::new();
        for i in 0..300u32 {
            let x = (i % 20) as f32 * 100.0;
            let y = (i / 20) as f32 * 100.0;
            let b = positions.len() as u32;
            positions.extend([[x, y, 0.0], [x + 100.0, y, 0.0], [x, y + 100.0, 0.0]]);
            normals.extend([[0.0, 0.0, 1.0]; 3]);
            uv2.extend([[0.1, 0.1], [0.9, 0.1], [0.1, 0.9]]);
            indices.extend([b, b + 1, b + 2]);
        }
        // Inject one NaN and one Inf triangle.
        let b = positions.len() as u32;
        positions.extend([[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        normals.extend([[0.0, 0.0, 1.0]; 3]);
        uv2.extend([[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
        indices.extend([b, b + 1, b + 2]);

        let model = ModelIr {
            id: 0,
            name: "adv_room".into(),
            supermodel: None,
            nodes: vec![NodeIr {
                name: "root".into(),
                parent: None,
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                world: IDENTITY,
                animated: false,
            }],
            meshes: vec![MeshIr {
                node: 0,
                positions,
                normals,
                uv1: Vec::new(),
                uv2,
                indices,
                texture: Some("wall".into()),
                lightmap: Some("lm_hd".into()),
                transparency_hint: 0,
                skinned: false,
                shadow: true,
                self_illum: [0.0; 3],
                alpha: 1.0,
                ambient: [1.0; 3],
                diffuse: [1.0; 3],
                uv_scroll: None,
                skin: None,
                dangly: None,
                referenced: false,
            }],
            lights: vec![
                LightIr {
                    node: 0,
                    color: [1.0, 0.95, 0.9],
                    radius: 80.0,
                    multiplier: 5.0,
                    ambient_only: false,
                    dynamic_type: 1,
                    shadow: false,
                },
                LightIr {
                    node: 0,
                    color: [f32::NAN, 1.0, 1.0],
                    radius: f32::INFINITY,
                    multiplier: 1.0,
                    ambient_only: false,
                    dynamic_type: 1,
                    shadow: false,
                },
            ],
            emitters: Vec::new(),
            animations: Vec::new(),
            animation_scale: 1.0,
            affected_by_fog: true,
            refusals: Vec::new(),
            folded: Vec::new(),
        };
        let big_mip: Vec<u8> = (0usize..(2048 * 2048 * 4))
            .map(|i| ((i.wrapping_mul(2654435761) >> 24) & 0xff) as u8)
            .collect();
        let mut scene = LoadedScene {
            name: "adv_giant".into(),
            lit: true,
            lighting_mode: Mode::Live,
            ..Default::default()
        };
        scene.models.push(Placed::at(model, [0.0; 3]));
        scene.rooms.push(RoomView {
            name: "adv_01a".into(),
            model: Some(0),
            visible: vec!["adv_01a".into()],
            sees_all: false,
            floor: vec![[[0.0, 0.0, 0.0], [2000.0, 0.0, 0.0], [0.0, 2000.0, 0.0]]],
            floor_error: None,
        });
        scene.textures.insert(
            "lm_hd".into(),
            TextureIr {
                width: 2048,
                height: 2048,
                encoding: Encoding::Rgba8,
                mips: vec![big_mip],
                faces: Vec::new(),
                frame_mips: Vec::new(),
                cube: false,
                frames: 0,
                facts: TextureFacts::default(),
            },
        );

        let t_lights = Instant::now();
        let found = fitted_lights::lights(&scene);
        assert!(!found.is_empty());
        assert!(
            t_lights.elapsed().as_secs_f64() < 1.0,
            "adversarial giant-tri + 2K lightmap lights() took too long: {:?}",
            t_lights.elapsed()
        );

        // Pre-cancelled TaskBudget must abort immediately and return empty.
        let cancel = Arc::new(AtomicBool::new(true));
        let sem = rules::task_budget::WorkerSemaphore::new(1);
        let budget = rules::task_budget::TaskBudget::background(cancel, sem);
        let t_cancel = Instant::now();
        let cancelled = {
            let _guard = budget.enter();
            fitted_lights::lights(&scene)
        };
        assert!(cancelled.is_empty());
        assert!(
            t_cancel.elapsed().as_secs_f64() < 0.05,
            "pre-cancelled fitted_lights::lights() did not abort immediately: {:?}",
            t_cancel.elapsed()
        );
    }
}
