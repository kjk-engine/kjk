//! Tests for the kjk Studio port's resolver provider and `map_build` core
//! (`docs/pr767-port/MASTER-PLAN.md`, milestone M2c part 1):
//!
//! - `vfs::provider::ResourceProvider` attached to `Resolver`: `all_modules`,
//!   `has_module`, `with_module` at `.mod` rank (`Rank::Erf2`), below
//!   `override/` and above `chitin.key`.
//! - Lazy room building (finding 25): constructing a `MapProvider`, listing
//!   modules, opening a module and reading `module.ifo`/`.lyt`/`.vis` build
//!   zero rooms, and requesting room 0 leaves room 1 unbuilt.
//! - Content-addressed `store` caching and finding 79: second build hits the
//!   store; raising `builder_version` or changing the Jedi Academy level
//!   digest rebuilds; K1 and TSL do not collide in the store; a mismatched
//!   Jedi Academy level digest is refused with a message naming the level.
//! - Stock-install isolation (decision D1): source KOTOR rooms are read from
//!   the stock install even when `override/`, Steam Workshop or a mod folder
//!   overrides that room or its lightmap.
//! - Finding 13: opaque Jedi Academy walls (`facts.alpha == false`) write
//!   alpha `255` in their generated TGA so KOTOR keeps them opaque.
//! - Combined KOTOR and Jedi Academy new maps (offline synthetic fixture, plus
//!   real installs under `--features rig`, always headless).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use fmt_odyssey::ResType;
use fmt_odyssey::bwm::{WalkFace, Walkmesh};
use fmt_odyssey::erf::{ErfKind, write as write_erf};
use fmt_odyssey::gff::Gff;
use fmt_odyssey::lyt::Layout;
use fmt_odyssey::mdl::{Model, WrittenMesh};
use fmt_odyssey::texture::Texture;
use fmt_odyssey::vis::Visibility;
use level_data::cut::{Cut, CutFile};
use level_data::map::{MapFile, MapRoom, RoomSource};
use map_build::{
    BUILDER_VERSION, JaInstall, MapProvider, check_ja_cut_digest, collect_ja_level_digests,
    encode_tga, ja, ja_files, kotor, maps_sim_digest,
};
use store::Store;
use vfs::kjkm::{Compression, KjkmArchive};
use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
use vfs::resolver::{Rank, Resolver, TextureQuality};
use vfs::{DirIndex, Game, WorkshopFolder};

/// A scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kjk-studio-new-maps-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn folder(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let root = self.0.join(name);
        fs::create_dir_all(&root).unwrap();
        for (rel, bytes) in files {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        root
    }

    fn store(&self, name: &str) -> Store {
        Store::at(self.0.join(name))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Builds a valid uncompressed 32-bit TGA of `width x height` filled with one
/// RGBA colour.
fn solid_tga(width: u16, height: u16, rgba: [u8; 4]) -> Vec<u8> {
    let count = width as usize * height as usize;
    let mut out = Vec::with_capacity(18 + count * 4);
    out.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&[32, 8]);
    let [r, g, b, a] = rgba;
    for _ in 0..count {
        out.extend_from_slice(&[b, g, r, a]);
    }
    out
}

/// Builds a minimal valid Odyssey room model (`mdl`, `mdx`) with one triangle
/// at `z`, referencing `texture` and `lightmap`.
fn synthetic_room_model(name: &str, z: f32, texture: &str, lightmap: &str) -> (Vec<u8>, Vec<u8>) {
    let mesh = WrittenMesh {
        name: format!("{name}_0"),
        texture: texture.to_string(),
        lightmap: lightmap.to_string(),
        positions: vec![[0.0, 0.0, z], [4.0, 0.0, z], [0.0, 4.0, z]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        uv2: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        triangles: vec![[0, 1, 2]],
        material: 4,
        transparency_hint: 0,
    };
    fmt_odyssey::mdl::written(name, &[mesh]).expect("synthetic room model writes")
}

/// Builds a minimal valid Odyssey area walkmesh (`wok`) of one walkable
/// triangle at `z`.
fn synthetic_walkmesh(z: f32) -> Vec<u8> {
    Walkmesh {
        area: true,
        use_positions: [[0.0; 3]; 4],
        position: [0.0; 3],
        vertices: vec![[0.0, 0.0, z], [4.0, 0.0, z], [0.0, 4.0, z]],
        faces: vec![WalkFace {
            vertices: [0, 1, 2],
            material: 4,
            normal: [0.0, 0.0, 1.0],
            distance: -z,
        }],
        aabb: Vec::new(),
        adjacency: vec![[-1, -1, -1]],
        edges: vec![(0, -1), (1, -1), (2, -1)],
        perimeters: vec![3],
        aabb_word: 0,
    }
    .write()
}

/// Writes an empty valid `chitin.key`.
fn empty_chitin_key() -> Vec<u8> {
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    key
}

/// Writes a minimal valid `dialog.tlk`.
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
    .expect("minimal tlk writes")
}

/// Writes a minimal valid empty `global.jrl`.
fn minimal_jrl() -> Vec<u8> {
    use fmt_odyssey::gff::{GffField, GffStruct, GffValue};
    Gff {
        file_type: *b"JRL ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![GffField {
                label: b"Categories".to_vec(),
                value: GffValue::List(Vec::new()),
            }],
        },
    }
    .write()
}

/// Builds a synthetic KOTOR install on disk whose stock `patch.erf` holds two
/// rooms (`m13aa_01a` at z = 1.0 and `m13aa_02a` at z = 2.0) and their
/// lightmaps (`m13aa_01a_lm0`, `m13aa_02a_lm0`), plus a stock module
/// `modules/danm13.mod`.
fn synthetic_kotor_install(scratch: &Scratch, name: &str, game: Game) -> PathBuf {
    let (mdl1, mdx1) = synthetic_room_model("m13aa_01a", 1.0, "dan_wall", "m13aa_01a_lm0");
    let wok1 = synthetic_walkmesh(1.0);
    let lm1 = solid_tga(4, 4, [20, 40, 60, 255]);

    let (mdl2, mdx2) = synthetic_room_model("m13aa_02a", 2.0, "dan_wall", "m13aa_02a_lm0");
    let wok2 = synthetic_walkmesh(2.0);
    let lm2 = solid_tga(4, 4, [80, 90, 100, 255]);

    let patch_erf = write_erf(
        ErfKind::Erf,
        &[
            ("m13aa_01a".to_string(), ResType::MDL, mdl1),
            ("m13aa_01a".to_string(), ResType::MDX, mdx1),
            ("m13aa_01a".to_string(), ResType::WOK, wok1),
            ("m13aa_01a_lm0".to_string(), ResType::TGA, lm1),
            ("m13aa_02a".to_string(), ResType::MDL, mdl2),
            ("m13aa_02a".to_string(), ResType::MDX, mdx2),
            ("m13aa_02a".to_string(), ResType::WOK, wok2),
            ("m13aa_02a_lm0".to_string(), ResType::TGA, lm2),
            ("global".to_string(), ResType::JRL, minimal_jrl()),
        ],
    )
    .expect("patch.erf writes");

    let stock_mod = write_erf(
        ErfKind::Mod,
        &[(
            "danm13".to_string(),
            ResType::LYT,
            b"roomcount 0\ndone\n".to_vec(),
        )],
    )
    .expect("danm13.mod writes");

    let key = empty_chitin_key();
    let tlk = minimal_tlk();
    let stream_rel = match game {
        Game::Kotor2 => "streamvoice/placeholder.wav",
        _ => "streamwaves/placeholder.wav",
    };

    scratch.folder(
        name,
        &[
            ("chitin.key", &key),
            ("dialog.tlk", &tlk),
            ("data/models.bif", b"BIFFV1  "),
            ("patch.erf", &patch_erf),
            ("modules/danm13.mod", &stock_mod),
            (stream_rel, b"RIFF"),
        ],
    )
}

/// Builds a minimal valid Jedi Academy RBSP v1 level with one solid floor
/// brush and one planar square surface at `z_units` (in JA units, 1 unit =
/// 0.0254 m) using `shader_name`.
fn synthetic_ja_bsp(shader_name: &str, z_units: f32) -> Vec<u8> {
    let mut lumps: [Vec<u8>; 18] = std::array::from_fn(|_| Vec::new());

    // Lump 0: entities
    lumps[0] = b"{\n\"classname\" \"worldspawn\"\n}\n\0".to_vec();

    // Lump 1: shaders (72 bytes each: 64-byte name, surface_flags u32, content_flags u32)
    let mut shader = vec![0u8; 72];
    let name_bytes = shader_name.as_bytes();
    let copy_len = name_bytes.len().min(63);
    shader[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
    // surface_flags = 0 (stone), content_flags = 1 (CONTENTS_SOLID)
    shader[64..68].copy_from_slice(&0u32.to_le_bytes());
    shader[68..72].copy_from_slice(&1u32.to_le_bytes());
    lumps[1] = shader;

    // Lump 2: planes (6 box planes for a floor slab from (-128,-128,z-16) to (128,128,z))
    let box_planes: [([f32; 3], f32); 6] = [
        ([1.0, 0.0, 0.0], 128.0),
        ([-1.0, 0.0, 0.0], 128.0),
        ([0.0, 1.0, 0.0], 128.0),
        ([0.0, -1.0, 0.0], 128.0),
        ([0.0, 0.0, 1.0], z_units),
        ([0.0, 0.0, -1.0], -(z_units - 16.0)),
    ];
    for (normal, dist) in box_planes {
        for axis in normal {
            lumps[2].extend_from_slice(&axis.to_le_bytes());
        }
        lumps[2].extend_from_slice(&dist.to_le_bytes());
    }

    // Lump 7: models (world model *0: 40 bytes)
    let min = [-128.0f32, -128.0, z_units - 16.0];
    let max = [128.0f32, 128.0, z_units + 64.0];
    for v in min.into_iter().chain(max) {
        lumps[7].extend_from_slice(&v.to_le_bytes());
    }
    // surfaces (first=0, count=1), brushes (first=0, count=1)
    lumps[7].extend_from_slice(&0i32.to_le_bytes());
    lumps[7].extend_from_slice(&1i32.to_le_bytes());
    lumps[7].extend_from_slice(&0i32.to_le_bytes());
    lumps[7].extend_from_slice(&1i32.to_le_bytes());

    // Lump 8: brushes (12 bytes: first_side=0, count=6, shader=0)
    lumps[8].extend_from_slice(&0i32.to_le_bytes());
    lumps[8].extend_from_slice(&6i32.to_le_bytes());
    lumps[8].extend_from_slice(&0u32.to_le_bytes());

    // Lump 9: brush_sides (12 bytes each: plane u32, shader u32, draw_surf u32)
    for plane_idx in 0u32..6 {
        lumps[9].extend_from_slice(&plane_idx.to_le_bytes());
        lumps[9].extend_from_slice(&0u32.to_le_bytes());
        lumps[9].extend_from_slice(&0u32.to_le_bytes());
    }

    // Lump 10: vertices (80 bytes each: 4 corners of a horizontal quad at z_units)
    // Quake 3 / JA planar indices are wound CW from above so asset_ja flips them to CCW.
    let corners = [
        ([-128.0f32, -128.0, z_units], [0.0f32, 0.0]),
        ([-128.0f32, 128.0, z_units], [0.0f32, 1.0]),
        ([128.0f32, 128.0, z_units], [1.0f32, 1.0]),
        ([128.0f32, -128.0, z_units], [1.0f32, 0.0]),
    ];
    for (pos, st) in corners {
        for v in pos {
            lumps[10].extend_from_slice(&v.to_le_bytes());
        }
        for v in st {
            lumps[10].extend_from_slice(&v.to_le_bytes());
        }
        // 4 lightmap_st pairs (32 bytes)
        for _ in 0..4 {
            lumps[10].extend_from_slice(&0.5f32.to_le_bytes());
            lumps[10].extend_from_slice(&0.5f32.to_le_bytes());
        }
        // normal (12 bytes)
        for v in [0.0f32, 0.0, 1.0] {
            lumps[10].extend_from_slice(&v.to_le_bytes());
        }
        // 4 RGBA vertex colours (16 bytes)
        for _ in 0..4 {
            lumps[10].extend_from_slice(&[200, 200, 200, 255]);
        }
    }

    // Lump 11: indices (6 u32s = 2 triangles, CW from above)
    for idx in [0u32, 1, 2, 0, 2, 3] {
        lumps[11].extend_from_slice(&idx.to_le_bytes());
    }

    // Lump 13: surfaces (148 bytes)
    let mut surf = vec![0u8; 148];
    surf[0..4].copy_from_slice(&0u32.to_le_bytes()); // shader 0
    surf[4..8].copy_from_slice(&(-1i32).to_le_bytes()); // fog
    surf[8..12].copy_from_slice(&1i32.to_le_bytes()); // SurfaceKind::Planar
    surf[12..16].copy_from_slice(&0i32.to_le_bytes()); // first_vertex
    surf[16..20].copy_from_slice(&4i32.to_le_bytes()); // vertex_count
    surf[20..24].copy_from_slice(&0i32.to_le_bytes()); // first_index
    surf[24..28].copy_from_slice(&6i32.to_le_bytes()); // index_count
    // lightmap styles/bytes: 2 * 4 = 8 bytes at 28..36 (all 0)
    // lightmap numbers: 4 i32s at 36..52 -> [0, -1, -1, -1]
    surf[36..40].copy_from_slice(&0i32.to_le_bytes());
    for slot in 1..4 {
        surf[36 + slot * 4..40 + slot * 4].copy_from_slice(&(-1i32).to_le_bytes());
    }
    lumps[13] = surf;

    // Lump 14: 1 lightmap (128 * 128 * 3 bytes)
    lumps[14] = vec![160u8; 128 * 128 * 3];

    // Assemble RBSP v1 header (8 + 18 * 8 = 152 bytes) + lump payloads.
    let header_len = 8 + 18 * 8;
    let mut out = vec![0u8; header_len];
    out[..4].copy_from_slice(b"RBSP");
    out[4..8].copy_from_slice(&1i32.to_le_bytes());
    for (index, data) in lumps.iter().enumerate() {
        let offset = out.len() as i32;
        let len = data.len() as i32;
        let at = 8 + index * 8;
        out[at..at + 4].copy_from_slice(&offset.to_le_bytes());
        out[at + 4..at + 8].copy_from_slice(&len.to_le_bytes());
        out.extend_from_slice(data);
    }
    out
}

/// Builds a synthetic Jedi Academy root folder holding `maps/test_wall.bsp`,
/// a shader file, and its TGA texture.
fn synthetic_ja_root(
    scratch: &Scratch,
    name: &str,
    shader_text: &str,
    tex_rgba: [u8; 4],
    bsp_bytes: &[u8],
) -> PathBuf {
    let tga = solid_tga(4, 4, tex_rgba);
    scratch.folder(
        name,
        &[
            ("base/maps/test_wall.bsp", bsp_bytes),
            ("base/shaders/test.shader", shader_text.as_bytes()),
            ("base/textures/test/wall.tga", &tga),
        ],
    )
}

/// A `CutFile` cutting the whole synthetic room (`hall`) out of
/// `maps/test_wall.bsp`.
fn synthetic_ja_cut(bsp_bytes: &[u8]) -> CutFile {
    let cut = CutFile {
        level: "maps/test_wall.bsp".to_string(),
        digest: ja::level_digest(bsp_bytes),
        rest: "rest".to_string(),
        rooms: vec!["hall".to_string()],
        cuts: vec![Cut {
            room: "hall".to_string(),
            points: vec![
                [-5.0, -5.0, -1.0],
                [5.0, -5.0, -1.0],
                [5.0, 5.0, -1.0],
                [-5.0, 5.0, -1.0],
            ],
            up: 10.0,
            down: 5.0,
            margin: 0.2,
        }],
    };
    cut.check().expect("synthetic cut valid");
    cut
}

/// A `MapFile` with the given rooms.
fn map_recipe(module: &str, rooms: Vec<MapRoom>) -> MapFile {
    let map = MapFile {
        module: module.to_string(),
        title: "Test Map".to_string(),
        base: "danm13".to_string(),
        entry: [1.0, 2.0, 0.0],
        entry_facing: 90.0,
        module_scripts: BTreeMap::from([("Mod_OnModLoad".to_string(), "my_onload".to_string())]),
        ja_sky: None,
        rooms,
    };
    map.check().expect("map recipe valid");
    map
}

fn kotor_room(model: &str, position: [f32; 3], yaw: f32) -> MapRoom {
    MapRoom {
        source: RoomSource::Kotor {
            model: model.to_string(),
        },
        from: [0.0, 0.0, 0.0],
        position,
        yaw,
        dry: false,
    }
}

fn ja_room(level: &str, room: &str, position: [f32; 3], yaw: f32) -> MapRoom {
    MapRoom {
        source: RoomSource::Ja {
            level: level.to_string(),
            room: room.to_string(),
        },
        from: [0.0, 0.0, 0.0],
        position,
        yaw,
        dry: true,
    }
}

#[test]
fn provider_lists_modules_and_mounts_at_mod_rank() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("provider-rank");
    let install_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
    let mod_folder = scratch.folder(
        "folder-mod",
        &[
            (
                "modules/folder_mod.mod",
                &write_erf(ErfKind::Mod, &[]).unwrap(),
            ),
            ("override/new_map.git", b"GIT_OVERRIDE_BYTES"),
            ("override/new_map_01.wok", b"WOK_OVERRIDE_BYTES"),
        ],
    );
    let archive_src = scratch.folder(
        "archive-mod-src",
        &[
            (
                "mod.toml",
                br#"
[mod]
id = "packed-mod"
name = "Packed Mod"
version = "1.0.0"
game = "k1"
engine_api = "0.4"

[capabilities]
assets = true
"#,
            ),
            (
                "modules/packed_mod.mod",
                &write_erf(ErfKind::Mod, &[]).unwrap(),
            ),
        ],
    );
    let archive_path = scratch.path().join("packed-mod.kjkmod");
    fs::write(
        &archive_path,
        KjkmArchive::pack_dir(&archive_src, Compression::Store).unwrap(),
    )
    .unwrap();

    let index = DirIndex::build(&install_root).unwrap();
    let profile = Profile {
        schema_version: 1,
        name: "provider-test".into(),
        game: Game::Kotor1,
        rules_override: None,
        layers: vec![
            ProfileLayer {
                name: "base".into(),
                kind: LayerKind::Install,
                enabled: true,
                path: None,
                namespace: None,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "folder-mod".into(),
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(mod_folder),
                namespace: None,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "packed-mod".into(),
                kind: LayerKind::KjkMod,
                enabled: true,
                path: Some(archive_path),
                namespace: None,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };
    let mount = ProfileMount::stage(profile, None, &install_root, None).unwrap();
    let base = Resolver::base_with_profile(Game::Kotor1, &index, TextureQuality::High, &mount)
        .expect("base resolver");

    let recipe = map_recipe(
        "new_map",
        vec![
            kotor_room("m13aa_01a", [10.0, 0.0, 0.0], 0.0),
            kotor_room("m13aa_02a", [20.0, 0.0, 0.0], 90.0),
        ],
    );
    let provider = Arc::new(MapProvider::new(
        Game::Kotor1,
        &index,
        TextureQuality::High,
        BTreeMap::from([("new_map".to_string(), recipe)]),
        BTreeMap::new(),
        None,
        Some(scratch.store("store")),
    ));
    let base = base.with_provider(Arc::clone(&provider) as Arc<dyn vfs::ResourceProvider>);

    // `all_modules` lists install, folder, archive and recipe modules together.
    let modules = base.all_modules();
    assert_eq!(
        modules,
        vec!["danm13", "folder_mod", "new_map", "packed_mod"]
    );
    assert!(base.has_module(&index, "new_map"));

    // Mounting `new_map` serves IFO, LYT, VIS and room files at Rank::Erf2.
    let mod_res = base
        .with_module(&index, "new_map")
        .expect("with_module opens recipe map");

    let ifo_found = mod_res.find("module", ResType::IFO).expect("module.ifo");
    assert_eq!(ifo_found.layer.rank, Rank::Erf2);
    let ifo = Gff::parse(&ifo_found.location.read().unwrap()).expect("IFO parses");
    assert_eq!(
        ifo.root.resref("Mod_Entry_Area").as_deref(),
        Some("new_map")
    );
    assert_eq!(
        ifo.root.resref("Mod_OnModLoad").as_deref(),
        Some("my_onload")
    );

    let lyt_found = mod_res.find("new_map", ResType::LYT).expect("new_map.lyt");
    assert_eq!(lyt_found.layer.rank, Rank::Erf2);
    let lyt = Layout::parse(&lyt_found.location.read().unwrap()).expect("LYT parses");
    assert_eq!(lyt.rooms.len(), 2);
    assert_eq!(lyt.rooms[0].model, "new_map_01");
    assert_eq!(lyt.rooms[0].position, [10.0, 0.0, 0.0]);
    assert_eq!(lyt.rooms[1].model, "new_map_02");
    assert_eq!(lyt.rooms[1].position, [20.0, 0.0, 0.0]);

    let vis_found = mod_res.find("new_map", ResType::VIS).expect("new_map.vis");
    assert_eq!(vis_found.layer.rank, Rank::Erf2);
    let vis = Visibility::parse(&vis_found.location.read().unwrap());
    assert_eq!(vis.rooms.len(), 2);

    // Room 1 MDL is served from provider at Rank::Erf2.
    let mdl_found = mod_res
        .find("new_map_01", ResType::MDL)
        .expect("new_map_01.mdl");
    assert_eq!(mdl_found.layer.rank, Rank::Erf2);
    let mdx_bytes = mod_res
        .read("new_map_01", ResType::MDX)
        .expect("new_map_01.mdx");
    let parsed_mdl =
        Model::parse(&mdl_found.location.read().unwrap(), &mdx_bytes).expect("MDL parses");
    assert_eq!(parsed_mdl.name, "new_map_01");

    // Mod `override/` (Rank::Directory) beats the provider (Rank::Erf2) just
    // as it beats a `.mod` archive, and the provider sits in `shadowed`.
    let wok_found = mod_res
        .find("new_map_01", ResType::WOK)
        .expect("new_map_01.wok");
    assert_eq!(wok_found.layer.rank, Rank::Directory);
    assert_eq!(wok_found.location.read().unwrap(), b"WOK_OVERRIDE_BYTES");
    assert_eq!(wok_found.shadowed.len(), 1);
    assert_eq!(wok_found.shadowed[0].0.rank, Rank::Erf2);

    // Authored `.git` in mod `override/` resolves cleanly alongside the recipe.
    assert_eq!(
        mod_res.read("new_map", ResType::GIT).as_deref(),
        Some(&b"GIT_OVERRIDE_BYTES"[..])
    );
}

#[test]
fn provider_builds_rooms_lazily() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("lazy");
    let kotor_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
    let bsp = synthetic_ja_bsp("textures/test/wall", 0.0);
    let ja_root = synthetic_ja_root(
        &scratch,
        "ja",
        "textures/test/wall\n{\n  {\n    map textures/test/wall.tga\n  }\n}\n",
        [180, 120, 90, 255],
        &bsp,
    );
    let cut = synthetic_ja_cut(&bsp);

    let recipe = map_recipe(
        "lazy_map",
        vec![
            ja_room("maps/test_wall.bsp", "hall", [0.0, 0.0, 0.0], 0.0),
            ja_room("maps/test_wall.bsp", "hall", [15.0, 0.0, 0.0], 90.0),
            kotor_room("m13aa_01a", [30.0, 0.0, 0.0], 0.0),
        ],
    );
    let index = DirIndex::build(&kotor_root).unwrap();
    let provider = Arc::new(MapProvider::new(
        Game::Kotor1,
        &index,
        TextureQuality::High,
        BTreeMap::from([("lazy_map".to_string(), recipe)]),
        BTreeMap::from([("test_wall".to_string(), cut)]),
        Some(JaInstall::Root(ja_root)),
        Some(scratch.store("store")),
    ));
    let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High)
        .unwrap()
        .with_provider(Arc::clone(&provider) as Arc<dyn vfs::ResourceProvider>);

    // Construction, module listing, `module_owners`, mounting, and calling
    // `all()` materialize metadata only and must build ZERO rooms.
    assert_eq!(provider.stats().rooms_loaded(), 0);
    assert!(base.all_modules().contains(&"lazy_map".to_string()));
    assert!(base.has_module(&index, "lazy_map"));
    let _ = base.module_owners(&index, ResType::UTI);
    assert_eq!(provider.stats().rooms_loaded(), 0);

    let mod_res = base.with_module(&index, "lazy_map").unwrap();
    assert_eq!(provider.stats().rooms_loaded(), 0);
    assert_eq!(provider.stats().meta_built, 0);

    // `Resolver::all()` materializes provider metadata so `kjk resources list
    // --module lazy_map` sees IFO/LYT/VIS without building any rooms.
    {
        let all = mod_res.all();
        assert!(all.contains_key(&("module".to_string(), ResType::IFO)));
        assert!(all.contains_key(&("lazy_map".to_string(), ResType::LYT)));
        assert!(all.contains_key(&("lazy_map".to_string(), ResType::VIS)));
    }
    assert_eq!(provider.stats().meta_built, 1);
    assert_eq!(provider.stats().rooms_loaded(), 0);

    assert!(mod_res.read("module", ResType::IFO).is_some());
    assert!(mod_res.read("lazy_map", ResType::LYT).is_some());
    assert!(mod_res.read("lazy_map", ResType::VIS).is_some());
    assert_eq!(provider.stats().meta_built, 1);
    assert_eq!(provider.stats().rooms_loaded(), 0);

    // Asking for room 0 (JA) builds ONLY room 0; room 1 (second JA room) and
    // room 2 (KOTOR) stay unbuilt.
    let mdl0 = mod_res
        .read("lazy_map_01", ResType::MDL)
        .expect("room 0 MDL");
    let mdx0 = mod_res
        .read("lazy_map_01", ResType::MDX)
        .expect("room 0 MDX");
    assert_eq!(provider.stats().rooms_loaded(), 1);
    assert_eq!(provider.stats().cache_misses, 1);

    // Reading room 0's walkmesh, diffuse texture and lightmap (including the
    // TXI probes inside `read_texture`, plus missing dynamic-prefix probes)
    // must keep `rooms_loaded()` at 1 so the second JA room stays unbuilt.
    assert!(mod_res.read("lazy_map_01", ResType::WOK).is_some());
    let parsed0 = Model::parse(&mdl0, &mdx0).expect("room 0 parses");
    let mesh0 = parsed0
        .nodes()
        .into_iter()
        .filter_map(|node| node.mesh.as_ref())
        .next()
        .expect("room 0 has a mesh");
    assert!(
        mod_res
            .read_texture(&mesh0.textures[0])
            .expect("room 0 diffuse resolves")
            .is_ok()
    );
    assert!(
        mod_res
            .read_texture(&mesh0.textures[1])
            .expect("room 0 lightmap resolves")
            .is_ok()
    );
    assert!(mod_res.read_texture("lm_unloaded_probe").is_none());
    assert!(mod_res.read_texture("jt_unloaded_probe").is_none());
    assert_eq!(provider.stats().rooms_loaded(), 1);

    // Asking for room 1 now builds the second JA room, leaving room 2 unbuilt.
    assert!(mod_res.read("lazy_map_02", ResType::MDL).is_some());
    assert_eq!(provider.stats().rooms_loaded(), 2);
    assert_eq!(provider.stats().cache_misses, 2);

    // Asking for room 2 now builds the KOTOR room.
    assert!(mod_res.read("lazy_map_03", ResType::MDL).is_some());
    assert_eq!(provider.stats().rooms_loaded(), 3);
    assert_eq!(provider.stats().cache_misses, 3);
}

#[test]
fn store_caches_rooms_by_version_digest_and_game() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("cache");
    let k1_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
    let tsl_root = synthetic_kotor_install(&scratch, "tsl", Game::Kotor2);
    let k1_index = DirIndex::build(&k1_root).unwrap();
    let tsl_index = DirIndex::build(&tsl_root).unwrap();
    let store = scratch.store("shared-store");

    let shader = "textures/test/wall\n{\n  {\n    map textures/test/wall.tga\n  }\n}\n";
    let bsp_v1 = synthetic_ja_bsp("textures/test/wall", 0.0);
    let ja_root_v1 = synthetic_ja_root(&scratch, "ja-v1", shader, [100, 150, 200, 255], &bsp_v1);
    let cut_v1 = synthetic_ja_cut(&bsp_v1);

    let recipe = map_recipe(
        "cache_map",
        vec![
            kotor_room("m13aa_01a", [0.0, 0.0, 0.0], 0.0),
            ja_room("maps/test_wall.bsp", "hall", [12.0, 0.0, 0.0], 0.0),
        ],
    );

    let open = |game: Game,
                index: &DirIndex,
                ja_root: &Path,
                cut: &CutFile,
                version: u32|
     -> (Arc<MapProvider>, Resolver) {
        let provider = Arc::new(
            MapProvider::new(
                game,
                index,
                TextureQuality::High,
                BTreeMap::from([("cache_map".to_string(), recipe.clone())]),
                BTreeMap::from([("test_wall".to_string(), cut.clone())]),
                Some(JaInstall::Root(ja_root.to_path_buf())),
                Some(store.clone()),
            )
            .with_builder_version(version),
        );
        let res = Resolver::base(game, index, TextureQuality::High)
            .unwrap()
            .with_provider(Arc::clone(&provider) as Arc<dyn vfs::ResourceProvider>)
            .with_module(index, "cache_map")
            .unwrap();
        (provider, res)
    };

    // 1. First load on K1 misses the store for both rooms.
    let (p1, r1) = open(
        Game::Kotor1,
        &k1_index,
        &ja_root_v1,
        &cut_v1,
        BUILDER_VERSION,
    );
    let first_kotor = r1.read("cache_map_01", ResType::MDL).unwrap();
    let first_ja = r1.read("cache_map_02", ResType::MDL).unwrap();
    assert_eq!(p1.stats().cache_misses, 2);
    assert_eq!(p1.stats().cache_hits, 0);

    // 2. Second load on K1 with a fresh MapProvider hits the store for both
    //    rooms and serves identical bytes.
    let (p2, r2) = open(
        Game::Kotor1,
        &k1_index,
        &ja_root_v1,
        &cut_v1,
        BUILDER_VERSION,
    );
    assert_eq!(r2.read("cache_map_01", ResType::MDL).unwrap(), first_kotor);
    assert_eq!(r2.read("cache_map_02", ResType::MDL).unwrap(), first_ja);
    assert_eq!(p2.stats().cache_hits, 2);
    assert_eq!(p2.stats().cache_misses, 0);

    // 3. Raising BUILDER_VERSION invalidates the cache and rebuilds.
    let (p3, r3) = open(
        Game::Kotor1,
        &k1_index,
        &ja_root_v1,
        &cut_v1,
        BUILDER_VERSION + 1,
    );
    assert!(r3.read("cache_map_01", ResType::MDL).is_some());
    assert!(r3.read("cache_map_02", ResType::MDL).is_some());
    assert_eq!(p3.stats().cache_misses, 2);
    assert_eq!(p3.stats().cache_hits, 0);

    // 4. K1 and TSL never collide in the store (finding 79): TSL misses first,
    //    then hits its own entry.
    let (p_tsl_1, r_tsl_1) = open(
        Game::Kotor2,
        &tsl_index,
        &ja_root_v1,
        &cut_v1,
        BUILDER_VERSION,
    );
    assert!(r_tsl_1.read("cache_map_01", ResType::MDL).is_some());
    assert!(r_tsl_1.read("cache_map_02", ResType::MDL).is_some());
    assert_eq!(p_tsl_1.stats().cache_misses, 2);
    assert_eq!(p_tsl_1.stats().cache_hits, 0);

    let (p_tsl_2, r_tsl_2) = open(
        Game::Kotor2,
        &tsl_index,
        &ja_root_v1,
        &cut_v1,
        BUILDER_VERSION,
    );
    assert!(r_tsl_2.read("cache_map_01", ResType::MDL).is_some());
    assert!(r_tsl_2.read("cache_map_02", ResType::MDL).is_some());
    assert_eq!(p_tsl_2.stats().cache_hits, 2);
    assert_eq!(p_tsl_2.stats().cache_misses, 0);

    // 5. Changing the JA level bytes with an updated cut digest misses and
    //    rebuilds the JA room while the KOTOR room still hits.
    let bsp_v2 = synthetic_ja_bsp("textures/test/wall", 32.0);
    let ja_root_v2 = synthetic_ja_root(&scratch, "ja-v2", shader, [100, 150, 200, 255], &bsp_v2);
    let cut_v2 = synthetic_ja_cut(&bsp_v2);
    assert_ne!(cut_v1.digest, cut_v2.digest);

    let (p_v2, r_v2) = open(
        Game::Kotor1,
        &k1_index,
        &ja_root_v2,
        &cut_v2,
        BUILDER_VERSION,
    );
    assert!(r_v2.read("cache_map_01", ResType::MDL).is_some());
    assert!(r_v2.read("cache_map_02", ResType::MDL).is_some());
    assert_eq!(p_v2.stats().cache_hits, 1);
    assert_eq!(p_v2.stats().cache_misses, 1);

    // 6. Installing a different JA level WITHOUT updating the cut is refused
    //    with a message naming the level, even though `store` has a cached
    //    entry for `cut_v1`!
    let (p_bad, r_bad) = open(
        Game::Kotor1,
        &k1_index,
        &ja_root_v2,
        &cut_v1,
        BUILDER_VERSION,
    );
    assert!(r_bad.read("cache_map_02", ResType::MDL).is_none());
    let problems = r_bad.provider_problems();
    assert_eq!(problems.len(), 1);
    assert!(
        problems[0].problem.contains("maps/test_wall.bsp"),
        "expected error naming level, got: {}",
        problems[0].problem
    );
    let digest_errors = p_bad.check_ja_digests();
    assert_eq!(digest_errors.len(), 1);
    assert!(digest_errors[0].contains("maps/test_wall.bsp"));
}

#[test]
fn stock_kotor_rooms_ignore_override_workshop_and_mods() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("stock-only");
    let install_root = synthetic_kotor_install(&scratch, "tsl", Game::Kotor2);

    // Poison `override/` with modified room geometry (z = 99.0) and lightmap.
    let (bad_mdl, bad_mdx) = synthetic_room_model("m13aa_01a", 99.0, "dan_wall", "m13aa_01a_lm0");
    let bad_wok = synthetic_walkmesh(99.0);
    let bad_lm = solid_tga(4, 4, [255, 0, 0, 255]);
    fs::create_dir_all(install_root.join("override")).unwrap();
    fs::write(install_root.join("override/m13aa_01a.mdl"), &bad_mdl).unwrap();
    fs::write(install_root.join("override/m13aa_01a.mdx"), &bad_mdx).unwrap();
    fs::write(install_root.join("override/m13aa_01a.wok"), &bad_wok).unwrap();
    fs::write(install_root.join("override/m13aa_01a_lm0.tga"), &bad_lm).unwrap();

    // Poison a Steam Workshop item with another modified copy.
    let ws_root = scratch.folder(
        "ws-12345",
        &[
            ("override/m13aa_01a.mdl", &bad_mdl),
            ("override/m13aa_01a.wok", &bad_wok),
            ("override/m13aa_01a_lm0.tga", &bad_lm),
        ],
    );
    let ws_index = DirIndex::build(&ws_root).unwrap();

    // Poison an active profile mod folder with another modified copy.
    let mod_root = scratch.folder(
        "room-override-mod",
        &[
            ("override/m13aa_01a.mdl", &bad_mdl),
            ("override/m13aa_01a.wok", &bad_wok),
            ("override/m13aa_01a_lm0.tga", &bad_lm),
        ],
    );

    let index = DirIndex::build(&install_root)
        .unwrap()
        .with_workshop(vec![WorkshopFolder {
            id: 12345,
            files: ws_index,
        }]);

    let profile = Profile {
        schema_version: 1,
        name: "modded".into(),
        game: Game::Kotor2,
        rules_override: None,
        layers: vec![
            ProfileLayer {
                name: "base".into(),
                kind: LayerKind::Install,
                enabled: true,
                path: None,
                namespace: None,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "override".into(),
                kind: LayerKind::Override,
                enabled: true,
                path: None,
                namespace: None,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "workshop".into(),
                kind: LayerKind::Workshop,
                enabled: true,
                path: None,
                namespace: None,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "room-override-mod".into(),
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(mod_root),
                namespace: None,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };
    let mount = ProfileMount::stage(profile, None, &install_root, None).unwrap();

    // Sanity check: the player's modded resolver DOES see the overridden room.
    let modded_base =
        Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount).unwrap();
    let modded_wok =
        Walkmesh::parse(&modded_base.read("m13aa_01a", ResType::WOK).unwrap()).unwrap();
    assert_eq!(modded_wok.vertices[0][2], 99.0);

    // Place `m13aa_01a` twice so room 2 has `own_light = true` and copies its
    // lightmap under `lm<14hex>`.
    let recipe = map_recipe(
        "stock_map",
        vec![
            kotor_room("m13aa_01a", [0.0, 0.0, 0.0], 0.0),
            kotor_room("m13aa_01a", [10.0, 0.0, 0.0], 0.0),
        ],
    );
    let provider = Arc::new(MapProvider::new(
        Game::Kotor2,
        &index,
        TextureQuality::High,
        BTreeMap::from([("stock_map".to_string(), recipe)]),
        BTreeMap::new(),
        None,
        Some(scratch.store("store")),
    ));
    let mod_res = modded_base
        .with_provider(provider)
        .with_module(&index, "stock_map")
        .unwrap();

    // Both built rooms' walkmeshes come from stock z = 1.0 (NOT z = 99.0).
    let built_wok_1 =
        Walkmesh::parse(&mod_res.read("stock_map_01", ResType::WOK).unwrap()).unwrap();
    let built_wok_2 =
        Walkmesh::parse(&mod_res.read("stock_map_02", ResType::WOK).unwrap()).unwrap();
    assert_eq!(built_wok_1.vertices[0][2], 1.0);
    assert_eq!(built_wok_2.vertices[0][2], 1.0);
    assert_eq!(built_wok_2.vertices[0][0], 10.0);

    // Room 2's relit lightmap copy comes from the stock TGA ([20, 40, 60, 255]),
    // NOT the red override TGA ([255, 0, 0, 255]).
    let own_lm_name = kotor::own_lightmap("stock_map_02", "m13aa_01a_lm0");
    let lm_bytes = mod_res
        .read(&own_lm_name, ResType::TGA)
        .expect("copied lightmap resolves");
    let expected_stock_lm = solid_tga(4, 4, [20, 40, 60, 255]);
    assert_eq!(lm_bytes, expected_stock_lm);
}

#[test]
fn opaque_ja_walls_stay_opaque_finding_13() {
    approved_tests::init_stage_plugins();
    // Table check on `encode_tga` + `Texture::parse_tga`.
    let cases = [
        ("opaque reflection-masked wall", false, 64u8, 255u8, false),
        ("genuinely transparent wall", true, 64u8, 64u8, true),
        (
            "transparent flag with full alpha",
            true,
            255u8,
            255u8,
            false,
        ),
    ];
    for (label, facts_alpha, input_alpha, expected_alpha, expected_has_alpha) in cases {
        let tex = TextureIr {
            width: 2,
            height: 2,
            encoding: Encoding::Rgba8,
            mips: vec![vec![
                10,
                20,
                30,
                input_alpha,
                40,
                50,
                60,
                input_alpha,
                70,
                80,
                90,
                input_alpha,
                100,
                110,
                120,
                input_alpha,
            ]],
            cube: false,
            frames: 1,
            facts: TextureFacts {
                alpha: facts_alpha,
                ..TextureFacts::default()
            },
            faces: Vec::new(),
            frame_mips: Vec::new(),
        };
        let tga = encode_tga(&tex).expect("encode_tga succeeds");
        let parsed = Texture::parse_tga(&tga).expect("TGA parses back");
        assert_eq!(
            parsed.has_alpha(),
            expected_has_alpha,
            "{label}: has_alpha mismatch"
        );
        // Verify every encoded pixel's alpha byte in the 32-bit BGRA payload.
        for pixel in tga[18..].as_chunks::<4>().0 {
            assert_eq!(pixel[3], expected_alpha, "{label}: pixel alpha mismatch");
        }
    }

    // End-to-end check through a synthetic JA level with a two-stage
    // reflection shader (`tcGen environment` followed by `blendFunc blend`),
    // where `ja_files::textures` marks `facts.alpha = false` even though the
    // wall TGA has alpha = 80.
    let scratch = Scratch::new("finding-13");
    let kotor_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
    let reflection_shader = "\
textures/test/wall
{
    {
        map textures/test/wall.tga
        tcGen environment
    }
    {
        map textures/test/wall.tga
        blendFunc GL_SRC_ALPHA GL_ONE_MINUS_SRC_ALPHA
    }
}
";
    let bsp = synthetic_ja_bsp("textures/test/wall", 0.0);
    let ja_root = synthetic_ja_root(&scratch, "ja", reflection_shader, [140, 150, 160, 80], &bsp);
    let cut = synthetic_ja_cut(&bsp);

    let recipe = map_recipe(
        "opaque_map",
        vec![ja_room("maps/test_wall.bsp", "hall", [0.0, 0.0, 0.0], 0.0)],
    );
    let index = DirIndex::build(&kotor_root).unwrap();
    let provider = Arc::new(MapProvider::new(
        Game::Kotor1,
        &index,
        TextureQuality::High,
        BTreeMap::from([("opaque_map".to_string(), recipe)]),
        BTreeMap::from([("test_wall".to_string(), cut)]),
        Some(JaInstall::Root(ja_root)),
        Some(scratch.store("store")),
    ));
    let mod_res = Resolver::base(Game::Kotor1, &index, TextureQuality::High)
        .unwrap()
        .with_provider(provider)
        .with_module(&index, "opaque_map")
        .unwrap();

    // Load the built JA room MDL, find its wall texture name, and verify the
    // served TGA is opaque (`has_alpha() == false`).
    let mdl_bytes = mod_res.read("opaque_map_01", ResType::MDL).unwrap();
    let mdx_bytes = mod_res.read("opaque_map_01", ResType::MDX).unwrap();
    let model = Model::parse(&mdl_bytes, &mdx_bytes).unwrap();
    let tex_name = model
        .nodes()
        .into_iter()
        .filter_map(|node| node.mesh.as_ref())
        .find_map(|mesh| (!mesh.textures[0].is_empty()).then(|| mesh.textures[0].clone()))
        .expect("JA room mesh names its texture");
    let parsed_tex = mod_res
        .read_texture(&tex_name)
        .expect("JA wall texture resolves")
        .expect("JA wall texture parses");
    assert!(
        !parsed_tex.has_alpha(),
        "reflection-masked opaque JA wall {tex_name} must not become transparent"
    );
}

#[test]
fn combined_kotor_and_ja_map_and_maps_sim_digest() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("combined");
    let kotor_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
    let shader = "textures/test/wall\n{\n  {\n    map textures/test/wall.tga\n  }\n}\n";
    let bsp = synthetic_ja_bsp("textures/test/wall", 0.0);
    let ja_root = synthetic_ja_root(&scratch, "ja", shader, [120, 140, 160, 255], &bsp);
    let cut = synthetic_ja_cut(&bsp);

    // Recipe combining 2 KOTOR rooms (same source twice -> second gets own
    // lightmaps) and 1 Jedi Academy room (rotated 90 degrees).
    let recipe = map_recipe(
        "combo_map",
        vec![
            kotor_room("m13aa_01a", [0.0, 0.0, 0.0], 0.0),
            kotor_room("m13aa_01a", [10.0, 0.0, 0.0], 90.0),
            ja_room("maps/test_wall.bsp", "hall", [25.0, 0.0, 0.0], 90.0),
        ],
    );
    let maps = BTreeMap::from([("combo_map".to_string(), recipe.clone())]);
    let cuts = BTreeMap::from([("test_wall".to_string(), cut.clone())]);

    // Check `maps_sim_digest` helpers for M2c part 2.
    assert_eq!(
        maps_sim_digest(&BTreeMap::new(), &BTreeMap::new(), &BTreeMap::new()),
        None
    );
    let ja_stack = ja_files::stack_from_root(&ja_root).unwrap();
    let files = ja_files::Files::with_store(&ja_stack, None);
    let verified = check_ja_cut_digest(&files, &cut).expect("cut digest verifies");
    let collected = collect_ja_level_digests(&files, &maps, &cuts).expect("digests collect");
    assert_eq!(
        collected.get("maps/test_wall.bsp").map(String::as_str),
        Some(verified.as_str())
    );

    let base_digest = maps_sim_digest(&maps, &cuts, &collected).expect("non-empty digest");

    // Changing `ja_sky` leaves `maps_sim_digest` unchanged.
    let mut sky_recipe = recipe.clone();
    sky_recipe.ja_sky = Some("textures/skies/hoth".to_string());
    let sky_maps = BTreeMap::from([("combo_map".to_string(), sky_recipe)]);
    assert_eq!(
        maps_sim_digest(&sky_maps, &cuts, &collected),
        Some(base_digest)
    );

    // Moving a room changes `maps_sim_digest`.
    let mut moved_recipe = recipe;
    moved_recipe.rooms[0].position[0] += 1.0;
    let moved_maps = BTreeMap::from([("combo_map".to_string(), moved_recipe)]);
    assert_ne!(
        maps_sim_digest(&moved_maps, &cuts, &collected),
        Some(base_digest)
    );

    // Changing the JA level digest changes `maps_sim_digest`.
    let other_digests = BTreeMap::from([("maps/test_wall.bsp".to_string(), "f".repeat(64))]);
    assert_ne!(
        maps_sim_digest(&maps, &cuts, &other_digests),
        Some(base_digest)
    );

    // Build and verify all 3 rooms through Resolver.
    let index = DirIndex::build(&kotor_root).unwrap();
    let provider = Arc::new(MapProvider::new(
        Game::Kotor1,
        &index,
        TextureQuality::High,
        maps,
        cuts,
        Some(JaInstall::Root(ja_root)),
        Some(scratch.store("store")),
    ));
    assert!(provider.has_ja_rooms("combo_map"));
    assert!(!provider.is_ja_room("combo_map", "combo_map_01"));
    assert!(!provider.is_ja_room("combo_map", "combo_map_02"));
    assert!(provider.is_ja_room("combo_map", "combo_map_03"));

    let mod_res = Resolver::base(Game::Kotor1, &index, TextureQuality::High)
        .unwrap()
        .with_provider(provider)
        .with_module(&index, "combo_map")
        .unwrap();

    for room_name in ["combo_map_01", "combo_map_02", "combo_map_03"] {
        let mdl = mod_res.read(room_name, ResType::MDL).expect("room MDL");
        let mdx = mod_res.read(room_name, ResType::MDX).expect("room MDX");
        let parsed = Model::parse(&mdl, &mdx).expect("room MDL parses");
        assert_eq!(parsed.name, room_name);
        let wok = mod_res.read(room_name, ResType::WOK).expect("room WOK");
        let parsed_wok = Walkmesh::parse(&wok).expect("room WOK parses");
        assert!(!parsed_wok.faces.is_empty(), "{room_name} has floor faces");
    }

    // Room 3's JA texture and lightmap atlas resolve cleanly.
    let ja_mdl = Model::parse(
        &mod_res.read("combo_map_03", ResType::MDL).unwrap(),
        &mod_res.read("combo_map_03", ResType::MDX).unwrap(),
    )
    .unwrap();
    let ja_mesh = ja_mdl
        .nodes()
        .into_iter()
        .filter_map(|node| node.mesh.as_ref())
        .next()
        .expect("JA room has a mesh");
    assert!(mod_res.read_texture(&ja_mesh.textures[0]).is_some());
    assert!(mod_res.read_texture(&ja_mesh.textures[1]).is_some());
    assert!(map_build::whole_lightmap(&ja_mesh.textures[1]));
}

#[test]
fn map_provider_sky_of_caches_and_isolates_games() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("sky-of");
    let k1_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
    let tsl_root = synthetic_kotor_install(&scratch, "tsl", Game::Kotor2);
    let k1_index = DirIndex::build(&k1_root).unwrap();
    let tsl_index = DirIndex::build(&tsl_root).unwrap();

    // Six synthetic sky box faces for `textures/skies/testsky`.
    let side_files: Vec<(String, Vec<u8>)> = asset_ja::sky::SIDES
        .iter()
        .enumerate()
        .map(|(idx, side)| {
            let color = [30 + idx as u8 * 25, 80, 160, 255];
            (
                format!("base/textures/skies/testsky_{side}.tga"),
                solid_tga(4, 4, color),
            )
        })
        .collect();
    let refs: Vec<(&str, &[u8])> = side_files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    let ja_root = scratch.folder("ja-sky", &refs);

    let mut sky_map = map_recipe(
        "sky_map",
        vec![kotor_room("m13aa_01a", [0.0, 0.0, 0.0], 0.0)],
    );
    sky_map.ja_sky = Some("textures/skies/testsky".to_string());
    let plain_map = map_recipe(
        "plain_map",
        vec![kotor_room("m13aa_01a", [0.0, 0.0, 0.0], 0.0)],
    );
    let maps = BTreeMap::from([
        ("sky_map".to_string(), sky_map),
        ("plain_map".to_string(), plain_map),
    ]);

    let k1_provider = MapProvider::new(
        Game::Kotor1,
        &k1_index,
        TextureQuality::High,
        maps.clone(),
        BTreeMap::new(),
        Some(JaInstall::Root(ja_root.clone())),
        None,
    );
    let tsl_provider = MapProvider::new(
        Game::Kotor2,
        &tsl_index,
        TextureQuality::High,
        maps,
        BTreeMap::new(),
        Some(JaInstall::Root(ja_root)),
        None,
    );

    // Map with `ja_sky = None` returns `Ok(None)`.
    assert!(k1_provider.sky_of("plain_map").unwrap().is_none());
    assert!(k1_provider.sky_of("unknown_map").unwrap().is_none());

    // Map with `ja_sky` returns a 6-texture clamped sky box, cached per instance.
    let k1_first = k1_provider
        .sky_of("sky_map")
        .expect("k1 sky builds")
        .expect("k1 sky present");
    assert_eq!(k1_first.textures.len(), 6);
    for (name, texture) in &k1_first.textures {
        assert!(texture.facts.clamp, "sky texture {name} must clamp");
    }
    let k1_second = k1_provider
        .sky_of("sky_map")
        .expect("k1 cached sky")
        .expect("k1 sky present");
    assert!(Arc::ptr_eq(&k1_first, &k1_second));

    // Separate TSL provider holds its own isolated sky cache (no globals).
    let tsl_sky = tsl_provider
        .sky_of("sky_map")
        .expect("tsl sky builds")
        .expect("tsl sky present");
    assert_eq!(tsl_sky.textures.len(), 6);
    assert!(!Arc::ptr_eq(&k1_first, &tsl_sky));
}

#[cfg(feature = "rig")]
#[test]
fn combined_kotor_and_ja_map_on_real_installs() {
    approved_tests::init_stage_plugins();
    let discovery = kjk_game::discover();
    let Some((game, kotor_install)) = [Game::Kotor1, Game::Kotor2]
        .into_iter()
        .find_map(|game| Some((game, discovery.get(game)?)))
    else {
        eprintln!("combined_kotor_and_ja_map_on_real_installs: skipped (no KOTOR install)");
        return;
    };
    let Some(ja_install) = discovery.get(Game::JediAcademy) else {
        eprintln!("combined_kotor_and_ja_map_on_real_installs: skipped (no Jedi Academy install)");
        return;
    };

    let kotor_index = DirIndex::of_install(kotor_install).expect("kotor index");
    let stock_base = Resolver::stock(game, &kotor_index, TextureQuality::High).expect("stock");
    let stock_index = kotor_index.without_workshop();

    // Pick a real stock KOTOR room model + position from the first module that
    // has a layout with at least one room in the stock install.
    let (base_module, room_model, room_from) = Resolver::modules_of_install(&stock_index)
        .into_iter()
        .find_map(|module| {
            let res = stock_base.with_module(&stock_index, &module).ok()?;
            let ifo = Gff::parse(&res.read("module", ResType::IFO)?).ok()?;
            let area = ifo.root.resref("Mod_Entry_Area")?;
            let lyt = Layout::parse(&res.read(&area, ResType::LYT)?).ok()?;
            let placed = lyt
                .rooms
                .into_iter()
                .find(|placed| res.find(&placed.model, ResType::MDL).is_some())?;
            Some((module, placed.model, placed.position))
        })
        .expect("stock KOTOR install has at least one room");

    // Pick a real Jedi Academy BSP level and cut a room around its player start.
    let ja_stack = ja_files::stack_from_install(ja_install).expect("ja stack");
    let files = ja_files::Files::new(&ja_stack);
    let ja_level = ["maps/t1_sour.bsp", "maps/yavin1b.bsp"]
        .into_iter()
        .find(|path| files.contains(path))
        .map(str::to_string)
        .or_else(|| {
            files
                .names()
                .find(|name| name.starts_with("maps/") && name.ends_with(".bsp"))
                .map(str::to_string)
        })
        .expect("JA install has at least one BSP");
    let bsp_bytes = files.read(&ja_level).expect("read JA BSP");
    let bsp = fmt_ja::bsp::parse(&bsp_bytes).expect("parse JA BSP");
    let center = bsp
        .models
        .first()
        .map(|world| {
            std::array::from_fn(|axis| 0.5 * (world.min[axis] + world.max[axis]) * collision::UNIT)
        })
        .unwrap_or([0.0; 3]);
    let cut = CutFile {
        level: ja_level.clone(),
        digest: ja::level_digest(&bsp_bytes),
        rest: "rest".to_string(),
        rooms: vec!["slice".to_string()],
        cuts: vec![Cut {
            room: "slice".to_string(),
            points: vec![
                [center[0] - 8.0, center[1] - 8.0, center[2] - 4.0],
                [center[0] + 8.0, center[1] - 8.0, center[2] - 4.0],
                [center[0] + 8.0, center[1] + 8.0, center[2] - 4.0],
                [center[0] - 8.0, center[1] + 8.0, center[2] - 4.0],
            ],
            up: 16.0,
            down: 8.0,
            margin: 0.2,
        }],
    };
    cut.check().expect("real JA cut valid");

    let recipe = MapFile {
        module: "real_combo".to_string(),
        title: "Real Combo".to_string(),
        base: base_module,
        entry: [0.0, 0.0, 0.0],
        entry_facing: 0.0,
        module_scripts: BTreeMap::new(),
        ja_sky: None,
        rooms: vec![
            MapRoom {
                source: RoomSource::Kotor { model: room_model },
                from: room_from,
                position: [0.0, 0.0, 0.0],
                yaw: 0.0,
                dry: false,
            },
            MapRoom {
                source: RoomSource::Ja {
                    level: ja_level.clone(),
                    room: "slice".to_string(),
                },
                from: center,
                position: [50.0, 0.0, 0.0],
                yaw: 0.0,
                dry: true,
            },
        ],
    };
    recipe.check().expect("real recipe valid");

    let scratch = Scratch::new("real-combo");
    let store = scratch.store("store");

    let build_provider = || {
        Arc::new(MapProvider::new(
            game,
            &kotor_index,
            TextureQuality::High,
            BTreeMap::from([("real_combo".to_string(), recipe.clone())]),
            BTreeMap::from([(level_data::cut::file_stem(&ja_level), cut.clone())]),
            Some(JaInstall::Install(ja_install.clone())),
            Some(store.clone()),
        ))
    };

    let p1 = build_provider();
    let mod_res = Resolver::base(game, &kotor_index, TextureQuality::High)
        .unwrap()
        .with_provider(Arc::clone(&p1) as Arc<dyn vfs::ResourceProvider>)
        .with_module(&kotor_index, "real_combo")
        .unwrap();

    // Lazy before any room file is requested.
    assert!(mod_res.read("module", ResType::IFO).is_some());
    assert_eq!(p1.stats().rooms_loaded(), 0);

    // Room 1 (KOTOR) builds cleanly without touching JA.
    let k_mdl = Model::parse(
        &mod_res.read("real_combo_01", ResType::MDL).unwrap(),
        &mod_res
            .read("real_combo_01", ResType::MDX)
            .unwrap_or_else(Vec::new),
    )
    .unwrap();
    assert_eq!(k_mdl.name, "real_combo_01");
    assert_eq!(p1.stats().rooms_loaded(), 1);

    // Room 2 (real JA cut) builds cleanly and its light grid samples.
    let j_mdl = Model::parse(
        &mod_res.read("real_combo_02", ResType::MDL).unwrap(),
        &mod_res.read("real_combo_02", ResType::MDX).unwrap(),
    )
    .unwrap();
    assert_eq!(j_mdl.name, "real_combo_02");
    assert_eq!(p1.stats().rooms_loaded(), 2);
    assert!(
        p1.grid_light("real_combo", "real_combo_02", [50.0, 0.0, 0.0])
            .is_some()
    );

    // Second load with a fresh MapProvider hits the store for both rooms.
    let p2 = build_provider();
    let mod_res_2 = Resolver::base(game, &kotor_index, TextureQuality::High)
        .unwrap()
        .with_provider(Arc::clone(&p2) as Arc<dyn vfs::ResourceProvider>)
        .with_module(&kotor_index, "real_combo")
        .unwrap();
    assert!(mod_res_2.read("real_combo_01", ResType::MDL).is_some());
    assert!(mod_res_2.read("real_combo_02", ResType::MDL).is_some());
    assert_eq!(p2.stats().cache_hits, 2);
    assert_eq!(p2.stats().cache_misses, 0);
}

/// Builds a 1-BIF `chitin.key` and `data/models.bif` pair holding `entries`.
fn build_key_and_bif(entries: &[(&str, ResType, &[u8])]) -> (Vec<u8>, Vec<u8>) {
    let mut bif = Vec::new();
    bif.extend_from_slice(b"BIFFV1  ");
    bif.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    bif.extend_from_slice(&0u32.to_le_bytes());
    bif.extend_from_slice(&20u32.to_le_bytes());
    let mut data_offset = 20u32 + (entries.len() as u32) * 16;
    for (idx, (_, restype, payload)) in entries.iter().enumerate() {
        bif.extend_from_slice(&(idx as u32).to_le_bytes());
        bif.extend_from_slice(&data_offset.to_le_bytes());
        bif.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bif.extend_from_slice(&restype.0.to_le_bytes());
        data_offset += payload.len() as u32;
    }
    for (_, _, payload) in entries {
        bif.extend_from_slice(payload);
    }

    let bif_name = b"data\\models.bif\0";
    let bif_table_offset = 64u32;
    let name_offset = bif_table_offset + 12;
    let entry_table_offset = name_offset + bif_name.len() as u32;

    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[8..12].copy_from_slice(&1u32.to_le_bytes());
    key[12..16].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    key[16..20].copy_from_slice(&bif_table_offset.to_le_bytes());
    key[20..24].copy_from_slice(&entry_table_offset.to_le_bytes());

    key.extend_from_slice(&(bif.len() as u32).to_le_bytes());
    key.extend_from_slice(&name_offset.to_le_bytes());
    key.extend_from_slice(&(bif_name.len() as u16).to_le_bytes());
    key.extend_from_slice(&1u16.to_le_bytes());
    key.extend_from_slice(bif_name);

    for (idx, (resref, restype, _)) in entries.iter().enumerate() {
        let mut name = [0u8; 16];
        let raw = resref.as_bytes();
        let len = raw.len().min(16);
        name[..len].copy_from_slice(&raw[..len]);
        key.extend_from_slice(&name);
        key.extend_from_slice(&(restype.0 as u16).to_le_bytes());
        key.extend_from_slice(&(idx as u32).to_le_bytes());
    }
    (key, bif)
}

/// Stock KOTOR room lookups prefer the stock module archive (`Rank::Rim`)
/// over `chitin.key` (`Rank::Key`) when both hold the same room model.
#[test]
fn stock_kotor_source_prefers_module_archive_over_chitin_key() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("stock-rim-over-key");
    let (key_mdl, key_mdx) = synthetic_room_model("m13aa_01a", 1.0, "dan_wall", "m13aa_01a_lm0");
    let (rim_mdl, rim_mdx) = synthetic_room_model("m13aa_01a", 9.0, "dan_wall", "m13aa_01a_lm0");
    let rim_wok = synthetic_walkmesh(9.0);
    let lm = solid_tga(4, 4, [20, 40, 60, 255]);

    let (key, bif) = build_key_and_bif(&[
        ("m13aa_01a", ResType::MDL, &key_mdl),
        ("m13aa_01a", ResType::MDX, &key_mdx),
        ("m13aa_01a_lm0", ResType::TGA, &lm),
    ]);
    let rim = write_erf(
        ErfKind::Mod,
        &[
            ("m13aa_01a".to_string(), ResType::MDL, rim_mdl.clone()),
            ("m13aa_01a".to_string(), ResType::MDX, rim_mdx),
            ("m13aa_01a".to_string(), ResType::WOK, rim_wok),
        ],
    )
    .expect("danm13.mod writes");
    let tlk = minimal_tlk();
    let root = scratch.folder(
        "k1",
        &[
            ("chitin.key", &key),
            ("dialog.tlk", &tlk),
            ("data/models.bif", &bif),
            ("modules/danm13.mod", &rim),
        ],
    );

    let index = DirIndex::build(&root).expect("index builds");
    let stock = map_build::StockKotorSource::new(Game::Kotor1, &index, TextureQuality::High);

    let read_from_mod = stock
        .read_resource(Some("danm13"), "m13aa_01a", ResType::MDL)
        .expect("module archive lookup succeeds")
        .expect("module archive contains model");
    assert_eq!(
        read_from_mod, rim_mdl,
        "module archive must beat chitin.key"
    );
    assert_ne!(read_from_mod, key_mdl);

    let map = MapFile::parse(
        r#"
schema_version = 1
module = "rim_win"
title = "Rim Win"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 0.0

[[room]]
model = "m13aa_01a"
from = [0.0, 0.0, 0.0]
position = [0.0, 0.0, 0.0]
yaw = 0.0
"#,
    )
    .unwrap();
    let mut maps = BTreeMap::new();
    maps.insert("rim_win".to_string(), map);
    let provider = Arc::new(MapProvider::new(
        Game::Kotor1,
        &index,
        TextureQuality::High,
        maps,
        BTreeMap::new(),
        None,
        None,
    ));
    let mounted = Resolver::base(Game::Kotor1, &index, TextureQuality::High)
        .unwrap()
        .with_provider(provider)
        .with_module(&index, "rim_win")
        .unwrap();
    let wok_bytes = mounted
        .read("rim_win_01", ResType::WOK)
        .expect("room walkmesh built from module archive");
    let wok = Walkmesh::parse(&wok_bytes).expect("walkmesh parses");
    assert!(
        (wok.vertices[0][2] - 9.0).abs() < 1e-3,
        "expected z = 9.0 from module archive, got {}",
        wok.vertices[0][2]
    );
}

#[cfg(feature = "rig")]
mod rig_wiring {
    use super::*;
    use std::process::ExitCode;

    use approved_tests::studio_fixture::{DemoModSpec, write_demo_mod_folder};
    use kjk::cli_mod::{OutputFormat, exec_check_with_discovery};
    use kjk::cli_mod_pkg::{PackCompression, exec_pack_with_discovery, exec_verify};
    use kjk_game::installs::open_with_profile_in_store_with_ja;
    use kjk_game::profile::LoadedProfile;
    use vfs::Discovery;

    fn fake_install(game: Game, root: PathBuf) -> vfs::Install {
        vfs::Install {
            game,
            root: root.clone(),
            data_root: root,
            source: vfs::Source::Env(game.env_var()),
            store: vfs::Store::Unknown,
            markers: Vec::new(),
            workshop: false,
            ja_mod: None,
        }
    }

    fn discovery_with(installs: Vec<vfs::Install>) -> Discovery {
        Discovery {
            installs,
            refusals: Vec::new(),
        }
    }

    fn profile_for(game: Game, name: &str, layers: &[(&str, LayerKind, PathBuf)]) -> Profile {
        let mut all = vec![ProfileLayer {
            name: "base".into(),
            kind: LayerKind::Install,
            enabled: true,
            path: None,
            namespace: None,
            hidden_files: Vec::new(),
        }];
        for (layer_name, kind, path) in layers {
            all.push(ProfileLayer {
                name: (*layer_name).to_string(),
                kind: *kind,
                enabled: true,
                path: Some(path.clone()),
                namespace: None,
                hidden_files: Vec::new(),
            });
        }
        Profile {
            schema_version: 1,
            name: name.to_string(),
            game,
            rules_override: None,
            layers: all,
            foundation: Default::default(),
            manager: Default::default(),
        }
    }

    fn synthetic_ja_root_with_sky(scratch: &Scratch, name: &str, bsp: &[u8]) -> PathBuf {
        let shader = "textures/test/wall\n{\n  {\n    map textures/test/wall.tga\n  }\n}\n";
        let wall = solid_tga(4, 4, [150, 130, 110, 255]);
        let mut owned: Vec<(String, Vec<u8>)> = vec![
            ("base/maps/test_wall.bsp".to_string(), bsp.to_vec()),
            (
                "base/shaders/test.shader".to_string(),
                shader.as_bytes().to_vec(),
            ),
            ("base/textures/test/wall.tga".to_string(), wall),
        ];
        for (idx, side) in asset_ja::sky::SIDES.iter().enumerate() {
            owned.push((
                format!("base/textures/skies/testsky_{side}.tga"),
                solid_tga(4, 4, [40 + idx as u8 * 20, 90, 170, 255]),
            ));
        }
        let refs: Vec<(&str, &[u8])> = owned
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
            .collect();
        scratch.folder(name, &refs)
    }

    /// A new map with KOTOR and Jedi Academy rooms loaded from a mod folder and
    /// from the same mod packed into a `.kjkmod` archive produces identical
    /// files, `sim_profile_digest`, sky boxes, bakes and quests, and records
    /// map/cut clashes across two mods in `LevelData::changes`.
    #[test]
    fn new_map_folder_and_packed_archive_match_in_install() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("folder-vs-packed");
        let k1_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
        let bsp = synthetic_ja_bsp("textures/test/wall", 0.0);
        let ja_root = synthetic_ja_root_with_sky(&scratch, "ja", &bsp);
        let ja_inst = fake_install(Game::JediAcademy, ja_root);
        let discovery = discovery_with(vec![fake_install(Game::Kotor1, k1_root), ja_inst.clone()]);

        let mod_dir = scratch.path().join("studio-demo");
        write_demo_mod_folder(
            &mod_dir,
            &DemoModSpec {
                mod_id: "studio-demo",
                game: Game::Kotor1,
                module: "studio_demo",
                base_module: "danm13",
                kotor_room_model: "m13aa_01a",
                kotor_room_from: [0.0, 0.0, 0.0],
                ja_level: "maps/test_wall.bsp",
                ja_bsp_bytes: &bsp,
                ja_room_name: "hall",
                ja_cut_center: [0.0, 0.0, 0.0],
                ja_sky: Some("textures/skies/testsky"),
                quest_tag: "DEMO_QUEST",
                quest_title: "Demo Quest",
                are_bytes: None,
                git_bytes: None,
            },
        );

        let archive_path = scratch.path().join("studio-demo.kjkmod");
        let (pack_code, pack_out) = exec_pack_with_discovery(
            &mod_dir,
            Some(&archive_path),
            PackCompression::Store,
            None,
            OutputFormat::Json,
            &discovery,
        );
        assert_eq!(pack_code, ExitCode::SUCCESS, "pack failed: {pack_out}");

        let (verify_code, verify_out) =
            exec_verify(&archive_path, None, None, false, OutputFormat::Json);
        assert_eq!(
            verify_code,
            ExitCode::SUCCESS,
            "verify failed: {verify_out}"
        );

        let folder_loaded = LoadedProfile::from_profile(
            profile_for(
                Game::Kotor1,
                "folder",
                &[("studio-demo", LayerKind::ModFolder, mod_dir.clone())],
            ),
            None,
        )
        .expect("folder profile loads");
        let packed_loaded = LoadedProfile::from_profile(
            profile_for(
                Game::Kotor1,
                "packed",
                &[("studio-demo", LayerKind::KjkMod, archive_path.clone())],
            ),
            None,
        )
        .expect("packed profile loads");

        let folder_install = open_with_profile_in_store_with_ja(
            &discovery,
            Game::Kotor1,
            &folder_loaded,
            None,
            &scratch.store("store-folder"),
            Some(&ja_inst),
        )
        .expect("folder install opens");
        let packed_install = open_with_profile_in_store_with_ja(
            &discovery,
            Game::Kotor1,
            &packed_loaded,
            None,
            &scratch.store("store-packed"),
            Some(&ja_inst),
        )
        .expect("packed install opens");

        // Identical simulation digests across folder and packed archive.
        assert!(folder_install.sim_profile_digest().is_some());
        assert_eq!(
            folder_install.sim_profile_digest(),
            packed_install.sim_profile_digest()
        );

        // Both list the recipe map in `all_modules()` and produce byte-identical
        // IFO, LYT, VIS and room MDL/MDX/WOK resources.
        let folder_base = folder_install.base().expect("folder base");
        let packed_base = packed_install.base().expect("packed base");
        assert!(
            folder_base
                .all_modules()
                .contains(&"studio_demo".to_string())
        );
        assert!(
            packed_base
                .all_modules()
                .contains(&"studio_demo".to_string())
        );

        let folder_mod = folder_install
            .resolver(Some("studio_demo"))
            .expect("folder resolver");
        let packed_mod = packed_install
            .resolver(Some("studio_demo"))
            .expect("packed resolver");

        for (resref, restype) in [
            ("module", ResType::IFO),
            ("studio_demo", ResType::LYT),
            ("studio_demo", ResType::VIS),
            ("studio_demo_01", ResType::MDL),
            ("studio_demo_01", ResType::MDX),
            ("studio_demo_01", ResType::WOK),
            ("studio_demo_02", ResType::MDL),
            ("studio_demo_02", ResType::MDX),
            ("studio_demo_02", ResType::WOK),
            ("global", ResType::JRL),
        ] {
            let a = folder_mod
                .read(resref, restype)
                .unwrap_or_else(|| panic!("folder missing {resref}.{restype:?}"));
            let b = packed_mod
                .read(resref, restype)
                .unwrap_or_else(|| panic!("packed missing {resref}.{restype:?}"));
            assert_eq!(
                a, b,
                "resource {resref}.{restype:?} differs between folder and archive"
            );
        }

        // Sky box, kept bake and quest all load identically.
        let folder_sky = folder_install
            .map_provider()
            .expect("folder provider")
            .sky_of("studio_demo")
            .expect("folder sky")
            .expect("folder sky present");
        let packed_sky = packed_install
            .map_provider()
            .expect("packed provider")
            .sky_of("studio_demo")
            .expect("packed sky")
            .expect("packed sky present");
        assert_eq!(folder_sky.textures.len(), 6);
        assert_eq!(packed_sky.textures.len(), 6);
        assert!(
            folder_install
                .level_data()
                .bake("studio_demo")
                .is_some_and(|bake| bake.has_lightmaps())
        );
        assert!(
            packed_install
                .level_data()
                .bake("studio_demo")
                .is_some_and(|bake| bake.has_lightmaps())
        );

        // Two mods providing the same map and cut: later replaces earlier and
        // both clashes are recorded in `LevelData::changes`.
        let mod_b_dir = scratch.path().join("studio-demo-b");
        write_demo_mod_folder(
            &mod_b_dir,
            &DemoModSpec {
                mod_id: "studio-demo-b",
                game: Game::Kotor1,
                module: "studio_demo",
                base_module: "danm13",
                kotor_room_model: "m13aa_02a",
                kotor_room_from: [0.0, 0.0, 0.0],
                ja_level: "maps/test_wall.bsp",
                ja_bsp_bytes: &bsp,
                ja_room_name: "hall",
                ja_cut_center: [0.0, 0.0, 0.0],
                ja_sky: None,
                quest_tag: "DEMO_QUEST_B",
                quest_title: "Demo Quest B",
                are_bytes: None,
                git_bytes: None,
            },
        );
        let clash_loaded = LoadedProfile::from_profile(
            profile_for(
                Game::Kotor1,
                "clash",
                &[
                    ("studio-demo", LayerKind::ModFolder, mod_dir),
                    ("studio-demo-b", LayerKind::ModFolder, mod_b_dir),
                ],
            ),
            None,
        )
        .expect("clash profile loads");
        let clash_install = open_with_profile_in_store_with_ja(
            &discovery,
            Game::Kotor1,
            &clash_loaded,
            None,
            &scratch.store("store-clash"),
            Some(&ja_inst),
        )
        .expect("clash install opens");
        let changes = &clash_install.level_data().changes;
        assert!(
            changes.iter().any(|c| c.file == "maps/studio_demo.toml"
                && c.from == "studio-demo"
                && c.by == "studio-demo-b"),
            "expected maps/studio_demo.toml replacement in changes: {changes:?}"
        );
        assert!(
            changes.iter().any(|c| c.file == "ja/cuts/test_wall.toml"
                && c.from == "studio-demo"
                && c.by == "studio-demo-b"),
            "expected ja/cuts/test_wall.toml replacement in changes: {changes:?}"
        );
        assert_eq!(
            clash_install
                .level_data()
                .map("studio_demo")
                .expect("merged map")
                .rooms[0]
                .source,
            RoomSource::Kotor {
                model: "m13aa_02a".to_string()
            }
        );
    }

    /// Mismatched JA `.bsp` digest and missing JA install are refused at
    /// install open time (naming the level / mod), and `kjk mod check` checks
    /// digests, missing cuts, missing KOTOR rooms, and lists skipped checks
    /// cleanly for `--strict` when installs are absent (D25).
    #[test]
    fn install_and_mod_check_refuse_bad_ja_digest_and_missing_ja() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("ja-digest-refusal");
        let k1_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
        let bsp_cut = synthetic_ja_bsp("textures/test/wall", 0.0);
        let bsp_other = synthetic_ja_bsp("textures/test/wall", 48.0);
        let ja_good_root = synthetic_ja_root_with_sky(&scratch, "ja-good", &bsp_cut);
        let ja_bad_root = synthetic_ja_root_with_sky(&scratch, "ja-bad", &bsp_other);

        let k1_inst = fake_install(Game::Kotor1, k1_root);
        let ja_good = fake_install(Game::JediAcademy, ja_good_root);
        let ja_bad = fake_install(Game::JediAcademy, ja_bad_root);

        let mod_dir = scratch.path().join("bad-digest-mod");
        write_demo_mod_folder(
            &mod_dir,
            &DemoModSpec {
                mod_id: "bad-digest-mod",
                game: Game::Kotor1,
                module: "studio_demo",
                base_module: "danm13",
                kotor_room_model: "m13aa_01a",
                kotor_room_from: [0.0, 0.0, 0.0],
                ja_level: "maps/test_wall.bsp",
                ja_bsp_bytes: &bsp_cut,
                ja_room_name: "hall",
                ja_cut_center: [0.0, 0.0, 0.0],
                ja_sky: Some("textures/skies/testsky"),
                quest_tag: "Q1",
                quest_title: "Quest 1",
                are_bytes: None,
                git_bytes: None,
            },
        );
        let loaded = LoadedProfile::from_profile(
            profile_for(
                Game::Kotor1,
                "p",
                &[("bad-digest-mod", LayerKind::ModFolder, mod_dir.clone())],
            ),
            None,
        )
        .expect("profile loads");
        let discovery_bad_ja = discovery_with(vec![k1_inst.clone(), ja_bad.clone()]);
        let discovery_no_ja = discovery_with(vec![k1_inst.clone()]);
        let discovery_empty = Discovery::default();
        let discovery_good = discovery_with(vec![k1_inst, ja_good]);

        // 1. Opening install with mismatched JA BSP is refused naming the level.
        let err = match open_with_profile_in_store_with_ja(
            &discovery_bad_ja,
            Game::Kotor1,
            &loaded,
            None,
            &scratch.store("s1"),
            Some(&ja_bad),
        ) {
            Ok(_) => panic!("mismatched JA BSP digest must be refused"),
            Err(err) => err,
        };
        assert!(
            err.contains("maps/test_wall.bsp"),
            "expected error naming level, got: {err}"
        );

        // 2. Opening install without JA is refused naming the mod.
        let err = match open_with_profile_in_store_with_ja(
            &discovery_no_ja,
            Game::Kotor1,
            &loaded,
            None,
            &scratch.store("s2"),
            None,
        ) {
            Ok(_) => panic!("missing JA install must be refused"),
            Err(err) => err,
        };
        assert!(
            err.contains("bad-digest-mod"),
            "expected error naming mod, got: {err}"
        );

        // 3. `kjk mod check` with matching installs passes `--strict`.
        let (code, out) =
            exec_check_with_discovery(&mod_dir, OutputFormat::Json, true, &discovery_good);
        assert_eq!(code, ExitCode::SUCCESS, "good check failed: {out}");

        // 4. `kjk mod check` with mismatched JA BSP refuses naming the level.
        let (code, out) =
            exec_check_with_discovery(&mod_dir, OutputFormat::Json, true, &discovery_bad_ja);
        assert_ne!(code, ExitCode::SUCCESS, "bad JA digest must fail check");
        assert!(
            out.contains("maps/test_wall.bsp"),
            "expected check error naming level, got: {out}"
        );

        // 5. `kjk mod check --strict` without JA or K1 installs passes and lists
        //    skipped checks (D25, CI compatibility).
        let (code, out) =
            exec_check_with_discovery(&mod_dir, OutputFormat::Json, true, &discovery_empty);
        assert_eq!(
            code,
            ExitCode::SUCCESS,
            "check --strict without installs must pass: {out}"
        );
        let parsed: serde_json::Value = serde_json::from_str(&out).expect("valid json");
        assert!(parsed["ja_assets_checked"].is_null());
        assert!(parsed["kotor_map_rooms_checked"].is_null());
        let skipped = parsed["skipped_checks"].as_array().expect("skipped array");
        assert!(
            skipped
                .iter()
                .any(|s| s.as_str().is_some_and(|t| t.contains("Jedi Academy"))),
            "expected skipped JA check in {skipped:?}"
        );
        assert!(
            skipped
                .iter()
                .any(|s| s.as_str().is_some_and(|t| t.contains("KOTOR map room"))),
            "expected skipped KOTOR room check in {skipped:?}"
        );

        // 6. Missing cut file in `ja/cuts/` is refused offline by `kjk mod check`.
        let missing_cut_dir = scratch.path().join("missing-cut-mod");
        write_demo_mod_folder(
            &missing_cut_dir,
            &DemoModSpec {
                mod_id: "missing-cut-mod",
                game: Game::Kotor1,
                module: "studio_demo",
                base_module: "danm13",
                kotor_room_model: "m13aa_01a",
                kotor_room_from: [0.0, 0.0, 0.0],
                ja_level: "maps/test_wall.bsp",
                ja_bsp_bytes: &bsp_cut,
                ja_room_name: "hall",
                ja_cut_center: [0.0, 0.0, 0.0],
                ja_sky: None,
                quest_tag: "Q2",
                quest_title: "Quest 2",
                are_bytes: None,
                git_bytes: None,
            },
        );
        fs::remove_file(missing_cut_dir.join("ja/cuts/test_wall.toml")).unwrap();
        let (code, out) =
            exec_check_with_discovery(&missing_cut_dir, OutputFormat::Json, true, &discovery_empty);
        assert_ne!(code, ExitCode::SUCCESS, "missing cut must fail check");
        assert!(
            out.contains("maps/test_wall.bsp"),
            "expected missing cut error naming level, got: {out}"
        );

        // 7. Nonexistent KOTOR room model is refused when K1 is installed.
        let bad_room_dir = scratch.path().join("bad-kotor-room");
        write_demo_mod_folder(
            &bad_room_dir,
            &DemoModSpec {
                mod_id: "bad-kotor-room",
                game: Game::Kotor1,
                module: "studio_demo",
                base_module: "danm13",
                kotor_room_model: "no_such_room",
                kotor_room_from: [0.0, 0.0, 0.0],
                ja_level: "maps/test_wall.bsp",
                ja_bsp_bytes: &bsp_cut,
                ja_room_name: "hall",
                ja_cut_center: [0.0, 0.0, 0.0],
                ja_sky: None,
                quest_tag: "Q3",
                quest_title: "Quest 3",
                are_bytes: None,
                git_bytes: None,
            },
        );
        let (code, out) =
            exec_check_with_discovery(&bad_room_dir, OutputFormat::Json, true, &discovery_good);
        assert_ne!(
            code,
            ExitCode::SUCCESS,
            "missing KOTOR room must fail check"
        );
        assert!(
            out.contains("no_such_room"),
            "expected error naming room model, got: {out}"
        );
    }

    /// Moving a room changes `maps_sim` (`sim_profile_digest`), while changing
    /// `ja_sky` leaves `sim_profile_digest` unchanged and updates
    /// `full_profile_digest`.
    #[test]
    fn maps_sim_tracks_room_moves_and_ignores_sky() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("maps-sim-sky");
        let k1_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
        let bsp = synthetic_ja_bsp("textures/test/wall", 0.0);
        let ja_root = synthetic_ja_root_with_sky(&scratch, "ja", &bsp);
        let ja_inst = fake_install(Game::JediAcademy, ja_root);
        let discovery = discovery_with(vec![fake_install(Game::Kotor1, k1_root), ja_inst.clone()]);

        let open_variant = |tag: &str, room0_x: f32, ja_sky: Option<&str>| {
            let mod_dir = scratch.path().join(tag);
            write_demo_mod_folder(
                &mod_dir,
                &DemoModSpec {
                    mod_id: "sim-sky-mod",
                    game: Game::Kotor1,
                    module: "sky_test",
                    base_module: "danm13",
                    kotor_room_model: "m13aa_01a",
                    kotor_room_from: [0.0, 0.0, 0.0],
                    ja_level: "maps/test_wall.bsp",
                    ja_bsp_bytes: &bsp,
                    ja_room_name: "hall",
                    ja_cut_center: [0.0, 0.0, 0.0],
                    ja_sky,
                    quest_tag: "SKY_Q",
                    quest_title: "Sky Quest",
                    are_bytes: None,
                    git_bytes: None,
                },
            );
            if room0_x != 0.0 {
                let map_path = mod_dir.join("maps/sky_test.toml");
                let mut map = MapFile::parse(&fs::read_to_string(&map_path).unwrap()).unwrap();
                map.rooms[0].position[0] = room0_x;
                fs::write(&map_path, map.write()).unwrap();
            }
            let loaded = LoadedProfile::from_profile(
                profile_for(
                    Game::Kotor1,
                    "p",
                    &[("sim-sky-mod", LayerKind::ModFolder, mod_dir)],
                ),
                None,
            )
            .expect("profile loads");
            open_with_profile_in_store_with_ja(
                &discovery,
                Game::Kotor1,
                &loaded,
                None,
                &scratch.store(&format!("store-{tag}")),
                Some(&ja_inst),
            )
            .expect("install opens")
        };

        let base = open_variant("base", 0.0, None);
        let with_sky = open_variant("with-sky", 0.0, Some("textures/skies/testsky"));
        let moved = open_variant("moved", 3.5, None);

        assert_eq!(
            base.sim_profile_digest(),
            with_sky.sim_profile_digest(),
            "changing ja_sky must leave sim_profile_digest unchanged"
        );
        assert_ne!(
            base.full_profile_digest(),
            with_sky.full_profile_digest(),
            "changing ja_sky must change full_profile_digest"
        );
        assert_ne!(
            base.sim_profile_digest(),
            moved.sim_profile_digest(),
            "moving a room must change sim_profile_digest"
        );
        assert_ne!(
            base.full_profile_digest(),
            moved.full_profile_digest(),
            "moving a room must change full_profile_digest"
        );
    }

    /// Table test for `kjk mod pack` copied-room hash check and D26
    /// missing-install refusal on `redistributable = true` mods with
    /// `modules/*.mod`. `kjk mod check` finds the same copied rooms. Without
    /// the install it says that it did not look for them.
    #[test]
    fn pack_refuses_copied_stock_room_and_missing_install_d26() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("pack-copied-room");
        let k1_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
        let k1_discovery = discovery_with(vec![fake_install(Game::Kotor1, k1_root)]);
        let empty_discovery = Discovery::default();

        // Stock bytes that live in `synthetic_kotor_install`'s `patch.erf`.
        let stock_wok = synthetic_walkmesh(1.0);
        let stock_lm = solid_tga(4, 4, [20, 40, 60, 255]);
        let custom_wok = synthetic_walkmesh(7.25);

        let copied_wok_mod = write_erf(
            ErfKind::Mod,
            &[("renamed_01".to_string(), ResType::WOK, stock_wok)],
        )
        .unwrap();
        let copied_lm_mod = write_erf(
            ErfKind::Mod,
            &[("lm_copy".to_string(), ResType::TGA, stock_lm)],
        )
        .unwrap();
        let original_mod = write_erf(
            ErfKind::Mod,
            &[("orig_01".to_string(), ResType::WOK, custom_wok)],
        )
        .unwrap();

        let recipe_toml = map_recipe(
            "recipe_only",
            vec![kotor_room("m13aa_01a", [0.0, 0.0, 0.0], 0.0)],
        )
        .write();

        struct PackCase<'a> {
            label: &'a str,
            redistributable: bool,
            mod_bytes: Option<&'a [u8]>,
            recipe: Option<&'a str>,
            with_install: bool,
            expect_ok: bool,
            expect_text: &'a str,
        }
        let cases = [
            PackCase {
                label: "copied-wok-redist",
                redistributable: true,
                mod_bytes: Some(&copied_wok_mod),
                recipe: None,
                with_install: true,
                expect_ok: false,
                expect_text: "renamed_01",
            },
            PackCase {
                label: "copied-lm-redist",
                redistributable: true,
                mod_bytes: Some(&copied_lm_mod),
                recipe: None,
                with_install: true,
                expect_ok: false,
                expect_text: "lm_copy",
            },
            PackCase {
                label: "no-install-d26",
                redistributable: true,
                mod_bytes: Some(&original_mod),
                recipe: None,
                with_install: false,
                expect_ok: false,
                expect_text: "no k1 install",
            },
            PackCase {
                label: "original-mod-redist",
                redistributable: true,
                mod_bytes: Some(&original_mod),
                recipe: None,
                with_install: true,
                expect_ok: true,
                expect_text: "",
            },
            PackCase {
                label: "copied-non-redist",
                redistributable: false,
                mod_bytes: Some(&copied_wok_mod),
                recipe: None,
                with_install: false,
                expect_ok: true,
                expect_text: "",
            },
            PackCase {
                label: "recipe-no-install-redist",
                redistributable: true,
                mod_bytes: None,
                recipe: Some(&recipe_toml),
                with_install: false,
                expect_ok: true,
                expect_text: "",
            },
        ];

        for case in &cases {
            let PackCase {
                label,
                redistributable,
                mod_bytes,
                recipe,
                with_install,
                expect_ok,
                expect_text,
            } = *case;
            let caps = if recipe.is_some() {
                "assets = true\nmaps = true"
            } else {
                "assets = true"
            };
            let manifest = format!(
                "[mod]\nid = \"{label}\"\nname = \"{label}\"\nversion = \"1.0.0\"\ngame = \"k1\"\nengine_api = \"0.4\"\nredistributable = {redistributable}\n\n[capabilities]\n{caps}\n"
            );
            let mut files: Vec<(&str, &[u8])> = vec![("mod.toml", manifest.as_bytes())];
            if let Some(bytes) = mod_bytes {
                files.push(("modules/test_mod.mod", bytes));
            }
            if let Some(text) = recipe {
                files.push(("maps/recipe_only.toml", text.as_bytes()));
            }
            let dir = scratch.folder(label, &files);
            let out_archive = scratch.path().join(format!("{label}.kjkmod"));
            let disc = if with_install {
                &k1_discovery
            } else {
                &empty_discovery
            };
            let (code, output) = exec_pack_with_discovery(
                &dir,
                Some(&out_archive),
                PackCompression::Store,
                None,
                OutputFormat::Json,
                disc,
            );
            assert_eq!(
                code == ExitCode::SUCCESS,
                expect_ok,
                "{label}: unexpected pack result: {output}"
            );
            assert!(
                output.contains(expect_text),
                "{label}: expected {expect_text:?} in output: {output}"
            );
            let (code, report) = exec_check_with_discovery(&dir, OutputFormat::Json, false, disc);
            let checked = code == ExitCode::SUCCESS;
            assert_eq!(checked, expect_ok || !with_install, "{label}: {report}");
            let report: serde_json::Value = serde_json::from_str(&report).expect("a report");
            let place = if with_install {
                "error"
            } else {
                "skipped_checks"
            };
            assert!(
                report[place].to_string().contains(expect_text),
                "{label}: expected {expect_text:?} in {place}: {report}"
            );
        }
    }

    /// Replaces PR #767's `level_edit_mod_export`: a hand-made Studio mod
    /// folder with `areas/`, `maps/`, `ja/cuts/`, `bakes/` and quests checks
    /// cleanly, plays headless through `Stage` + `viewer::load_module_with` +
    /// `SimWorld`, packs to `.kjkmod`, verifies without editor-only files, and
    /// plays identically from the packed archive.
    #[test]
    fn studio_mod_folder_packs_and_plays() {
        approved_tests::init_stage_plugins();
        let discovery = kjk_game::discover();
        let Some((game, kotor_install)) = [Game::Kotor1, Game::Kotor2]
            .into_iter()
            .find_map(|game| Some((game, discovery.get(game)?)))
        else {
            eprintln!("studio_mod_folder_packs_and_plays: skipped (no KOTOR install)");
            return;
        };
        let Some(ja_install) = discovery.get(Game::JediAcademy) else {
            eprintln!("studio_mod_folder_packs_and_plays: skipped (no Jedi Academy install)");
            return;
        };

        let kotor_index = DirIndex::of_install(kotor_install).expect("kotor index");
        let stock_index = kotor_index.without_workshop();
        let stock_base = Resolver::stock(game, &stock_index, TextureQuality::High).expect("stock");
        let (base_module, room_model, room_from, base_are) =
            Resolver::modules_of_install(&stock_index)
                .into_iter()
                .find_map(|module| {
                    let res = stock_base.with_module(&stock_index, &module).ok()?;
                    let ifo = Gff::parse(&res.read("module", ResType::IFO)?).ok()?;
                    let area = ifo.root.resref("Mod_Entry_Area")?;
                    let lyt = Layout::parse(&res.read(&area, ResType::LYT)?).ok()?;
                    let are = res.read(&area, ResType::ARE)?;
                    let placed = lyt
                        .rooms
                        .into_iter()
                        .find(|placed| res.find(&placed.model, ResType::MDL).is_some())?;
                    Some((module, placed.model, placed.position, are))
                })
                .expect("stock KOTOR install has at least one room");

        let ja_stack = ja_files::stack_from_install(ja_install).expect("ja stack");
        let files = ja_files::Files::new(&ja_stack);
        let ja_level = ["maps/t1_sour.bsp", "maps/yavin1b.bsp"]
            .into_iter()
            .find(|path| files.contains(path))
            .map(str::to_string)
            .or_else(|| {
                files
                    .names()
                    .find(|name| name.starts_with("maps/") && name.ends_with(".bsp"))
                    .map(str::to_string)
            })
            .expect("JA install has at least one BSP");
        let bsp_bytes = files.read(&ja_level).expect("read JA BSP");
        let bsp = fmt_ja::bsp::parse(&bsp_bytes).expect("parse JA BSP");
        let center = bsp
            .models
            .first()
            .map(|world| {
                std::array::from_fn(|axis| {
                    0.5 * (world.min[axis] + world.max[axis]) * collision::UNIT
                })
            })
            .unwrap_or([0.0; 3]);
        let ja_sky = map_build::ja::sky_boxes(&files).into_iter().next();

        let scratch = Scratch::new("packs-and-plays");
        let mod_dir = scratch.path().join("studio-demo");
        write_demo_mod_folder(
            &mod_dir,
            &DemoModSpec {
                mod_id: "studio-demo",
                game,
                module: "studio_demo",
                base_module: &base_module,
                kotor_room_model: &room_model,
                kotor_room_from: room_from,
                ja_level: &ja_level,
                ja_bsp_bytes: &bsp_bytes,
                ja_room_name: "slice",
                ja_cut_center: center,
                ja_sky: ja_sky.as_deref(),
                quest_tag: "STUDIO_DEMO_Q",
                quest_title: "Studio Demo Quest",
                are_bytes: Some(&base_are),
                git_bytes: None,
            },
        );

        // 1. Check and pack the hand-made Studio mod folder.
        let (check_code, check_out) =
            exec_check_with_discovery(&mod_dir, OutputFormat::Json, true, &discovery);
        assert_eq!(
            check_code,
            ExitCode::SUCCESS,
            "mod check failed: {check_out}"
        );

        let archive_path = scratch.path().join("studio-demo.kjkmod");
        let (pack_code, pack_out) = exec_pack_with_discovery(
            &mod_dir,
            Some(&archive_path),
            PackCompression::Store,
            None,
            OutputFormat::Json,
            &discovery,
        );
        assert_eq!(pack_code, ExitCode::SUCCESS, "mod pack failed: {pack_out}");

        let (verify_code, verify_out) =
            exec_verify(&archive_path, None, None, false, OutputFormat::Json);
        assert_eq!(
            verify_code,
            ExitCode::SUCCESS,
            "mod verify failed: {verify_out}"
        );
        let archive = KjkmArchive::open(&archive_path).expect("open archive");
        assert!(
            !archive
                .entries()
                .iter()
                .any(|entry| entry.path.contains(".kjk-studio")),
            "packed archive must strip .kjk-studio/"
        );

        // 2. Play the new map headless from the folder profile and from the
        //    packed archive profile, comparing digests, scene and 30 sim ticks.
        let play_profile = |name: &str, kind: LayerKind, path: PathBuf| {
            let loaded = LoadedProfile::from_profile(
                profile_for(game, name, &[("studio-demo", kind, path)]),
                None,
            )
            .expect("profile loads");
            let install = open_with_profile_in_store_with_ja(
                &discovery,
                game,
                &loaded,
                None,
                &scratch.store(&format!("store-{name}")),
                Some(ja_install),
            )
            .expect("install opens");
            let scene = kjk_game::viewer::load_module_with(
                &discovery,
                game.key(),
                "studio_demo",
                Some(&loaded),
                None,
            )
            .expect("scene loads headless");
            let stage = kjk_game::stage::Stage::named_with_profile_and_bake(
                &discovery,
                "studio_demo",
                None,
                Arc::new(sim::motion::AnimTable::stand_in()),
                false,
                1,
                1,
                Some(&loaded),
                None,
            )
            .expect("stage loads headless");
            let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), stage.level)
                .expect("SimWorld creates");
            let input = sim::TickInput::default();
            for tick in 1..=30u64 {
                let _ = sim::step(&mut world, tick, &input, 8, sim::StepReason::Authority);
            }
            let snap = world.snapshot();
            (
                install.sim_profile_digest(),
                scene.rooms.len(),
                scene
                    .models
                    .iter()
                    .any(|placed| placed.ir.name.ends_with(asset_ja::sky::SUFFIX)),
                snap.hash(),
                snap.authority_hash(),
            )
        };

        let folder_run = play_profile("folder", LayerKind::ModFolder, mod_dir);
        let packed_run = play_profile("packed", LayerKind::KjkMod, archive_path);

        assert_eq!(folder_run.0, packed_run.0, "sim_profile_digest mismatch");
        assert_eq!(folder_run.1, 2, "expected 2 rooms (1 KOTOR + 1 JA)");
        assert_eq!(folder_run.1, packed_run.1, "room count mismatch");
        assert_eq!(folder_run.2, ja_sky.is_some(), "sky box presence mismatch");
        assert_eq!(
            folder_run.2, packed_run.2,
            "sky box mismatch between folder and archive"
        );
        assert_eq!(
            folder_run.3, packed_run.3,
            "snapshot hash mismatch after 30 ticks"
        );
        assert_eq!(
            folder_run.4, packed_run.4,
            "authority hash mismatch after 30 ticks"
        );
    }

    /// Multi-mod profile check validates only winning merged maps/cuts/skies,
    /// single-mod check finds versioned `{req_id}-{version}.kjkmod` cut
    /// archives, `kjk mod pack` runs JA digest/sky checks, and malformed
    /// `modules/*.mod` archives with out-of-bounds entries are refused.
    #[test]
    fn profile_map_and_cut_overrides_and_pack_validation() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("m2c-review-checks");
        let k1_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
        let bsp = synthetic_ja_bsp("textures/test/wall", 0.0);
        let bsp_digest = map_build::ja::level_digest(&bsp);
        let ja_root = synthetic_ja_root_with_sky(&scratch, "ja", &bsp);
        let discovery = discovery_with(vec![
            fake_install(Game::Kotor1, k1_root),
            fake_install(Game::JediAcademy, ja_root),
        ]);

        // 1. Multi-mod profile: Mod A has an outdated cut digest, old room name,
        //    and broken ja_sky; Mod B replaces both maps/arena.toml and
        //    ja/cuts/test_wall.toml with valid ones. Profile check must pass.
        let mod_a = scratch.folder(
            "mod-a",
            &[
                (
                    "mod.toml",
                    br#"[mod]
id = "mod-a"
name = "Mod A"
version = "1.0.0"
game = "k1"
engine_api = "0.4"
[capabilities]
maps = true
ja_assets = true
"#,
                ),
                (
                    "ja/cuts/test_wall.toml",
                    b"schema_version = 1\nlevel = \"maps/test_wall.bsp\"\ndigest = \"0000000000000000000000000000000000000000000000000000000000000000\"\nrest = \"old_hall\"\n",
                ),
                (
                    "maps/arena.toml",
                    br#"schema_version = 1
module = "arena"
title = "Arena"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 0.0
ja_sky = "textures/skies/does_not_exist"
[[room]]
ja_level = "maps/test_wall.bsp"
ja_room = "old_hall"
from = [0.0, 0.0, 0.0]
position = [0.0, 0.0, 0.0]
yaw = 0.0
"#,
                ),
            ],
        );
        let mod_b_cut = format!(
            "schema_version = 1\nlevel = \"maps/test_wall.bsp\"\ndigest = \"{bsp_digest}\"\nrest = \"new_hall\"\n"
        );
        let mod_b = scratch.folder(
            "mod-b",
            &[
                (
                    "mod.toml",
                    br#"[mod]
id = "mod-b"
name = "Mod B"
version = "1.0.0"
game = "k1"
engine_api = "0.4"
[capabilities]
maps = true
ja_assets = true
"#,
                ),
                ("ja/cuts/test_wall.toml", mod_b_cut.as_bytes()),
                (
                    "maps/arena.toml",
                    br#"schema_version = 1
module = "arena"
title = "Arena"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 0.0
[[room]]
ja_level = "maps/test_wall.bsp"
ja_room = "new_hall"
from = [0.0, 0.0, 0.0]
position = [0.0, 0.0, 0.0]
yaw = 0.0
"#,
                ),
            ],
        );
        let profile_path = scratch.path().join("override-profile.toml");
        let prof = profile_for(
            Game::Kotor1,
            "override-profile",
            &[
                ("mod-a", LayerKind::ModFolder, mod_a.clone()),
                ("mod-b", LayerKind::ModFolder, mod_b),
            ],
        );
        std::fs::write(&profile_path, prof.to_toml()).unwrap();
        let (code, out) =
            exec_check_with_discovery(&profile_path, OutputFormat::Json, false, &discovery);
        assert_eq!(
            code,
            ExitCode::SUCCESS,
            "profile check must validate only winning map/cut/sky layers: {out}"
        );

        // 2. kjk mod pack refuses Mod A when JA is installed (bad cut digest / sky).
        let bad_pack_out = scratch.path().join("mod-a.kjkmod");
        let (bad_pack_code, bad_pack_msg) = exec_pack_with_discovery(
            &mod_a,
            Some(&bad_pack_out),
            PackCompression::Store,
            None,
            OutputFormat::Json,
            &discovery,
        );
        assert_ne!(
            bad_pack_code,
            ExitCode::SUCCESS,
            "pack must fail JA digest/sky check when JA is installed: {bad_pack_msg}"
        );

        // 3. Single-mod check --strict finds a sibling versioned `{req_id}-{ver}.kjkmod`.
        let shared_dir = scratch.path().join("sibling-mods");
        std::fs::create_dir_all(&shared_dir).unwrap();
        let cuts_src = scratch.folder(
            "ja-cuts-src",
            &[
                (
                    "mod.toml",
                    br#"[mod]
id = "ja-cuts"
name = "JA Cuts"
version = "1.0.0"
game = "k1"
engine_api = "0.4"
[capabilities]
ja_assets = true
"#,
                ),
                ("ja/cuts/test_wall.toml", mod_b_cut.as_bytes()),
            ],
        );
        let versioned_cuts = shared_dir.join("ja-cuts-1.0.0.kjkmod");
        let (cuts_pack_code, cuts_pack_msg) = exec_pack_with_discovery(
            &cuts_src,
            Some(&versioned_cuts),
            PackCompression::Store,
            None,
            OutputFormat::Json,
            &discovery,
        );
        assert_eq!(
            cuts_pack_code,
            ExitCode::SUCCESS,
            "pack cuts mod failed: {cuts_pack_msg}"
        );
        let map_mod = shared_dir.join("uses-cuts");
        std::fs::create_dir_all(map_mod.join("maps")).unwrap();
        std::fs::write(
            map_mod.join("mod.toml"),
            br#"[mod]
id = "uses-cuts"
name = "Uses Cuts"
version = "1.0.0"
game = "k1"
engine_api = "0.4"
[requires]
mods = ["ja-cuts"]
[capabilities]
maps = true
ja_assets = true
"#,
        )
        .unwrap();
        std::fs::write(
            map_mod.join("maps/arena.toml"),
            br#"schema_version = 1
module = "arena"
title = "Arena"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 0.0
[[room]]
ja_level = "maps/test_wall.bsp"
ja_room = "new_hall"
from = [0.0, 0.0, 0.0]
position = [0.0, 0.0, 0.0]
yaw = 0.0
"#,
        )
        .unwrap();
        let (strict_code, strict_out) =
            exec_check_with_discovery(&map_mod, OutputFormat::Json, true, &discovery);
        assert_eq!(
            strict_code,
            ExitCode::SUCCESS,
            "strict check must find sibling ja-cuts-1.0.0.kjkmod: {strict_out}"
        );

        // 4. Truncated modules/custom.mod with out-of-bounds entry offset/size
        //    is refused with KJK-M002 instead of silently skipping the entry.
        let (mdl, _) = synthetic_room_model("custom_01", 1.0, "dan_wall", "custom_01_lm0");
        let mut bad_mod_erf = write_erf(
            ErfKind::Mod,
            &[("custom_01".to_string(), ResType::MDL, mdl)],
        )
        .unwrap();
        bad_mod_erf.truncate(bad_mod_erf.len() - 16);
        let trunc_mod = scratch.folder(
            "trunc-mod",
            &[
                (
                    "mod.toml",
                    br#"[mod]
id = "trunc-mod"
name = "Trunc Mod"
version = "1.0.0"
game = "k1"
engine_api = "0.4"
redistributable = true
"#,
                ),
                ("modules/custom.mod", &bad_mod_erf),
            ],
        );
        let (trunc_code, trunc_out) = exec_pack_with_discovery(
            &trunc_mod,
            Some(&scratch.path().join("trunc-mod.kjkmod")),
            PackCompression::Store,
            None,
            OutputFormat::Json,
            &discovery,
        );
        assert_ne!(trunc_code, ExitCode::SUCCESS);
        assert!(
            trunc_out.contains("KJK-M002") && trunc_out.contains("out-of-bounds"),
            "expected KJK-M002 out-of-bounds error, got: {trunc_out}"
        );
    }

    /// Builds a synthetic JA BSP like `synthetic_ja_bsp` with a populated 5x5x1
    /// light grid so `MapProvider::grid_light` returns non-empty lighting.
    fn synthetic_ja_bsp_with_light_grid(shader_name: &str, z_units: f32) -> Vec<u8> {
        let base = synthetic_ja_bsp(shader_name, z_units);
        let mut lumps: [Vec<u8>; 18] = std::array::from_fn(|i| {
            let at = 8 + i * 8;
            let off = i32::from_le_bytes(base[at..at + 4].try_into().unwrap()) as usize;
            let len = i32::from_le_bytes(base[at + 4..at + 8].try_into().unwrap()) as usize;
            base[off..off + len].to_vec()
        });
        // Lump 15: 1 GridPoint (30 bytes: ambient[4][3], direct[4][3], styles[4], from[2])
        let mut pt = [0u8; 30];
        pt[0..3].copy_from_slice(&[120, 140, 160]);
        pt[12..15].copy_from_slice(&[200, 180, 160]);
        pt[24..28].copy_from_slice(&[0, 255, 255, 255]);
        pt[28..30].copy_from_slice(&[64, 32]);
        lumps[15] = pt.to_vec();
        // Lump 17: 5 * 5 * 1 = 25 cells pointing at point 0
        lumps[17] = vec![0u8; 25 * 2];

        let header_len = 8 + 18 * 8;
        let mut out = vec![0u8; header_len];
        out[..4].copy_from_slice(b"RBSP");
        out[4..8].copy_from_slice(&1i32.to_le_bytes());
        for (index, data) in lumps.iter().enumerate() {
            let offset = out.len() as i32;
            let len = data.len() as i32;
            let at = 8 + index * 8;
            out[at..at + 4].copy_from_slice(&offset.to_le_bytes());
            out[at + 4..at + 8].copy_from_slice(&len.to_le_bytes());
            out.extend_from_slice(data);
        }
        out
    }

    /// A prop and a panel sharing the same name in a Jedi Academy room get
    /// distinct `prop:<name>#grid` and `panel:<name>#grid` lightmap textures.
    #[test]
    fn project_props_grid_light_separates_prop_and_panel_keys() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("props-grid-keys");
        let k1_root = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
        let bsp = synthetic_ja_bsp_with_light_grid("textures/test/wall", 0.0);
        let bsp_digest = map_build::ja::level_digest(&bsp);
        let ja_root = synthetic_ja_root_with_sky(&scratch, "ja", &bsp);
        let ja_inst = fake_install(Game::JediAcademy, ja_root);
        let discovery = discovery_with(vec![fake_install(Game::Kotor1, k1_root), ja_inst.clone()]);

        let are_bytes = approved_tests::studio_fixture::minimal_are("grid_map", "Grid Map");
        let git_bytes = approved_tests::studio_fixture::minimal_git();
        let dan_wall = solid_tga(4, 4, [180, 170, 160, 255]);
        let mod_dir = scratch.folder(
            "grid-mod",
            &[
                ("override/grid_map.are", &are_bytes),
                ("override/grid_map.git", &git_bytes),
                ("override/dan_wall.tga", &dan_wall),
                (
                    "mod.toml",
                    br#"[mod]
id = "grid-mod"
name = "Grid Mod"
version = "1.0.0"
game = "k1"
engine_api = "0.4"
[capabilities]
areas = true
maps = true
ja_assets = true
"#,
                ),
                (
                    "ja/cuts/test_wall.toml",
                    format!(
                        "schema_version = 1\nlevel = \"maps/test_wall.bsp\"\ndigest = \"{bsp_digest}\"\nrest = \"hall\"\n"
                    )
                    .as_bytes(),
                ),
                (
                    "maps/grid_map.toml",
                    br#"schema_version = 1
module = "grid_map"
title = "Grid Map"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 0.0
[[room]]
ja_level = "maps/test_wall.bsp"
ja_room = "hall"
from = [0.0, 0.0, 0.0]
position = [0.0, 0.0, 0.0]
yaw = 0.0
"#,
                ),
                (
                    "areas/grid_map.toml",
                    br#"schema_version = 1
module = "grid_map"

[[prop]]
name = "pillar"
source = "kotor"
model = "m13aa_01a"
position = [0.0, 0.0, 0.0]
yaw = 0.0
scale = 1.0
solid = false

[[panel]]
name = "pillar"
texture = "dan_wall"
position = [1.0, 0.0, 0.0]
yaw = 0.0
scale = 1.0
size = [1.0, 1.0, 0.2]
tile = 1.0
offset = [0.0, 0.0]
solid = false
"#,
                ),
            ],
        );

        let loaded = LoadedProfile::from_profile(
            profile_for(
                Game::Kotor1,
                "grid-profile",
                &[("grid-mod", LayerKind::ModFolder, mod_dir)],
            ),
            None,
        )
        .expect("profile loads");
        let install = open_with_profile_in_store_with_ja(
            &discovery,
            Game::Kotor1,
            &loaded,
            None,
            &scratch.store("store"),
            Some(&ja_inst),
        )
        .expect("install opens");
        let resolver = install.resolver(Some("grid_map")).expect("resolver opens");
        let mut scene = kjk_game::viewer::load_module_with(
            &discovery,
            Game::Kotor1.key(),
            "grid_map",
            Some(&loaded),
            None,
        )
        .expect("scene loads");
        // Verify both distinct `#grid` lightmap textures exist on the loaded scene.
        // Give the synthetic JA room a walkable floor triangle at z = 0 so
        // `FloorIndex` places both the prop and panel in `grid_map_01` and
        // `project_props::add_from_level_data` lights both via `lit_by_grid`.
        assert!(!scene.rooms.is_empty());
        if scene.rooms[0].floor.is_empty() {
            scene.rooms[0]
                .floor
                .push([[-3.0, -3.0, 0.0], [3.0, -3.0, 0.0], [3.0, 3.0, 0.0]]);
            scene.rooms[0]
                .floor
                .push([[-3.0, -3.0, 0.0], [3.0, 3.0, 0.0], [-3.0, 3.0, 0.0]]);
            kjk_game::project_props::add_from_level_data(
                &mut scene,
                &resolver,
                install.level_data(),
                "grid_map",
                &[],
            );
        }
        assert!(
            install
                .level_data()
                .map_provider()
                .and_then(|p| p.grid_light("grid_map", &scene.rooms[0].name, [0.0, 0.0, 0.0]))
                .is_some(),
            "grid_light returned None for room {:?}",
            scene.rooms[0].name
        );
        assert!(
            scene.textures.contains_key("prop:pillar#grid"),
            "missing prop:pillar#grid in {:?} (models={:?}, baked={})",
            scene.textures.keys().collect::<Vec<_>>(),
            scene.models.iter().map(|m| &m.ir.name).collect::<Vec<_>>(),
            scene.baked,
        );
        assert!(
            scene.textures.contains_key("panel:pillar#grid"),
            "missing panel:pillar#grid in {:?}",
            scene.textures.keys().collect::<Vec<_>>()
        );
        scene.textures.clear();
    }
}
