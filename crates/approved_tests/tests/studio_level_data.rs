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
    let expected_cp1252 = fmt_odyssey::code_page_bytes("Café — résumé");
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

#[cfg(feature = "rig")]
mod rig_tests {
    use super::*;
    use std::path::Path;

    use asset_odyssey::lightmap::encode_klm_mip0_bytes;
    use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
    use kjk_game::fitted_lights::{self, LightInputs, Mode};
    use kjk_game::installs::{
        ja_required_for_profile, open_with_profile_in_store, open_with_profile_in_store_with_ja,
    };
    use kjk_game::lamps;
    use kjk_game::level_data::{BakeSource, LevelData};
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
                }))
                .collect(),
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
        let scratch = Scratch::new("box-vs-light");
        let discovery = discovery_of(Game::Kotor2, &tsl_install(&scratch));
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

    /// A profile without Studio data keeps the exact M2a golden digests.
    #[test]
    fn profile_without_studio_data_keeps_m2a_golden_digests() {
        let scratch = Scratch::new("golden-m2a");
        let discovery = discovery_of(Game::Kotor2, &tsl_install(&scratch));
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
                "8ab9d49cfc7d9e2d573a52bf83286d6aa423fc5a6e959735ed58859e7f4d349f",
            ),
            (
                "client_folder",
                vec![("hud-pack", LayerKind::ModFolder, client_folder.as_path())],
                "none",
                "f08333d5789d46fc25ae5749c2323f4e506dbb134a8410cd7d02de1aeaec9e54",
            ),
            (
                "client_archive",
                vec![("hud-pack", LayerKind::KjkMod, client_archive.as_path())],
                "none",
                "ccacca8c492802ba614e6c6d5006e477758f27007e2f22ae3d79639df2454615",
            ),
            (
                "sim_archive",
                vec![("sith-bleed", LayerKind::KjkMod, sim_archive.as_path())],
                "5f18992c046072fa7d3ec30696988de5c4c2d2269f0e137435bbbe4e3768cc60",
                "3722c59a9f7417cf6bdd1155ada739e12e4f87faf20c3f85cb4dbfb413e8eef1",
            ),
        ];

        let store = store::Store::at(scratch.path().join("store"));
        for (name, mods, expected_sim, expected_full) in cases {
            let loaded = LoadedProfile::from_profile(profile(mods), Some(scratch.path())).unwrap();
            let install =
                open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store)
                    .unwrap();
            assert_eq!(
                hex(install.sim_profile_digest()),
                *expected_sim,
                "{name}/sim"
            );
            assert_eq!(
                hex(install.full_profile_digest()),
                *expected_full,
                "{name}/full"
            );
        }
    }

    /// Two co-op players with different lighting mods pass `Credentials::check`,
    /// and two players with different collision boxes are refused.
    #[test]
    fn coop_handshake_accepts_lighting_diff_and_refuses_box_diff() {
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
                games: vec![GameFingerprint {
                    game: "tsl".into(),
                    digest: w.digest,
                    groups: w.groups,
                }],
                name: tag.into(),
                reconnect: None,
                client_mods: ClientModsSummary::default(),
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
                    games: vec![GameFingerprint {
                        game: "tsl".into(),
                        digest: w.digest,
                        groups: w.groups,
                    }],
                    name: peer.into(),
                    reconnect: None,
                    client_mods: ClientModsSummary::default(),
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
    /// data, including the main menu, `--load`, and menu restarts.
    #[test]
    fn profile_flag_reaches_every_command() {
        let profile_path = Path::new("profiles/dev.toml");
        let cases: &[(&str, &[&str])] = &[
            ("main_menu", &["--profile", "profiles/dev.toml"]),
            (
                "load_save",
                &["--load", "0001", "--profile", "profiles/dev.toml"],
            ),
            ("play_after", &["play", "--profile", "profiles/dev.toml"]),
            ("play_before", &["--profile", "profiles/dev.toml", "play"]),
            ("host", &["host", "--profile", "profiles/dev.toml"]),
            (
                "join",
                &["join", "127.0.0.1:7777", "--profile", "profiles/dev.toml"],
            ),
            (
                "module",
                &["module", "k1", "danm13", "--profile", "profiles/dev.toml"],
            ),
            (
                "detail_bake",
                &[
                    "detail-bake",
                    "danm13",
                    "--lights",
                    "out",
                    "--profile",
                    "profiles/dev.toml",
                ],
            ),
            (
                "collision_audit",
                &[
                    "collision",
                    "audit",
                    "k1",
                    "danm13",
                    "--profile",
                    "profiles/dev.toml",
                ],
            ),
            (
                "try_script",
                &[
                    "try-script",
                    "k1",
                    "danm13",
                    "k_test",
                    "--profile",
                    "profiles/dev.toml",
                ],
            ),
            (
                "try_conversation",
                &[
                    "try-conversation",
                    "k1",
                    "danm13",
                    "dan13_vandar",
                    "--on",
                    "vandar",
                    "--profile",
                    "profiles/dev.toml",
                ],
            ),
            (
                "sim_replay",
                &[
                    "sim",
                    "replay",
                    "demo.kjkr",
                    "--profile",
                    "profiles/dev.toml",
                ],
            ),
            (
                "sim_view",
                &["sim", "view", "--profile", "profiles/dev.toml"],
            ),
        ];

        for (label, argv) in cases {
            let parsed = kjk::parse_global_profile(argv)
                .unwrap_or_else(|err| panic!("{label}: parse failed: {err}"));
            assert_eq!(
                parsed.as_deref(),
                Some(profile_path),
                "{label}: --profile did not reach command"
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

        // Menu restart forwards `--profile`.
        let args: Vec<String> = restart_into_menu_args(Some("bye"), Some(profile_path))
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec![
                "--back-to-menu".to_string(),
                "--profile".to_string(),
                "profiles/dev.toml".to_string(),
                "--notice".to_string(),
                "bye".to_string(),
            ]
        );
    }

    /// A file in a mod folder saved twice in quick succession (within the 2s
    /// racy mtime window) and a `.kjkmod` archive repacked at the same path
    /// both produce fresh opens through the install cache.
    #[test]
    fn install_cache_sees_quick_folder_edits_and_archive_repacks() {
        let scratch = Scratch::new("cache-freshness");
        let discovery = discovery_of(Game::Kotor2, &tsl_install(&scratch));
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
        let scratch = Scratch::new("area-cache-keys");
        let discovery = discovery_of(Game::Kotor2, &tsl_install(&scratch));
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
            let got = fitted_lights::resolve_mode(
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
        let mut world = IDENTITY;
        world[3] = [10.0, 20.0, 30.0, 1.0];

        let make_model = |self_illum: [f32; 3]| ModelIr {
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
        let scratch = Scratch::new("ja-assets-d25");
        let discovery = discovery_of(Game::Kotor2, &tsl_install(&scratch));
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
}
