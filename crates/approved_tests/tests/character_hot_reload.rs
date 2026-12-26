//! Automated tests for live asset hot-reload caches, VFS mod-layer remounting,
//! atomic `.mdx`-first writes, incremental texture loading, and headless
//! `kjk-studio character` verification.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use fmt_odyssey::ResType;
use kjk_game::viewer;
use vfs::profile::{Profile, ProfileMount};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kjk-hot-reload-test-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds a minimal valid uncompressed RGBA8 `.tpc` byte buffer of `w x h`
/// filled with `rgba` (128-byte header + `w * h * 4` pixels).
fn make_rgba8_tpc(w: u16, h: u16, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = vec![0u8; 128 + usize::from(w) * usize::from(h) * 4];
    // data_size = 0 (uncompressed)
    out[8..10].copy_from_slice(&w.to_le_bytes());
    out[10..12].copy_from_slice(&h.to_le_bytes());
    out[12] = 4; // RGBA8
    out[13] = 1; // 1 mip
    for px in out[128..].as_chunks_mut::<4>().0 {
        *px = rgba;
    }
    out
}

/// Builds a minimal synthetic K1 install (`chitin.key` with 0 entries) plus a
/// single loose `mod_folder` profile mount for fast, install-free VFS tests.
fn mount_synthetic_k1_mod(root: &Path, mod_dir: &Path) -> (DirIndex, ProfileMount, Resolver) {
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).expect("create synthetic install");
    // Minimal valid empty `KEY V1  ` header (64 bytes).
    let mut key = vec![0u8; 64];
    key[0..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes()); // offset to file table
    key[20..24].copy_from_slice(&64u32.to_le_bytes()); // offset to key table
    std::fs::write(install_dir.join("chitin.key"), &key).expect("write chitin.key");

    std::fs::create_dir_all(mod_dir.join("override")).expect("create mod override");
    std::fs::write(
        mod_dir.join("mod.toml"),
        "schema_version = 1\nengine_api = \"0.4\"\nid = \"hot-reload-test\"\nname = \"Hot Reload Test\"\nversion = \"0.1.0\"\ngame = \"k1\"\n",
    )
    .expect("write mod.toml");

    let profile_toml = format!(
        "schema_version = 1\nname = \"test\"\ngame = \"k1\"\n\n\
         [[layers]]\nname = \"hot-reload-test\"\nkind = \"mod_folder\"\npath = {:?}\n",
        mod_dir.to_string_lossy()
    );
    let profile = Profile::from_toml(&profile_toml).expect("parse profile");
    let mount = ProfileMount::stage(profile, None, &install_dir, None).expect("stage mount");
    let index = DirIndex::build(&install_dir).expect("index synthetic install");
    let resolver = Resolver::base_with_profile(Game::Kotor1, &index, TextureQuality::High, &mount)
        .expect("open synthetic resolver");
    (index, mount, resolver)
}

#[test]
fn same_size_tpc_overwrite_invalidates_viewer_cache() {
    let tmp = TempDir::new("same-size");
    let mod_dir = tmp.path().join("mod");
    let tpc_path = mod_dir.join("override").join("t_samesize.tpc");
    std::fs::create_dir_all(tpc_path.parent().expect("parent")).expect("mkdir");

    let red_bytes = make_rgba8_tpc(4, 4, [240, 20, 20, 255]);
    let green_bytes = make_rgba8_tpc(4, 4, [20, 240, 20, 255]);
    assert_eq!(red_bytes.len(), green_bytes.len());
    std::fs::write(&tpc_path, &red_bytes).expect("write red tpc");

    let (_index, mount, resolver) = mount_synthetic_k1_mod(tmp.path(), &mod_dir);
    let before = viewer::texture(&resolver, "t_samesize").expect("decode red tpc");
    assert_eq!(&before.mips[0][0..4], &[240, 20, 20, 255]);

    // Overwrite with exact same byte size, remount mod layers, and evict caches.
    std::fs::write(&tpc_path, &green_bytes).expect("write green tpc");
    viewer::forget(std::slice::from_ref(&tpc_path));
    let resolver = resolver
        .remount_mod_folders(&mount, false)
        .expect("remount mod folders");
    let after = viewer::texture(&resolver, "t_samesize").expect("decode green tpc");
    assert_eq!(
        &after.mips[0][0..4],
        &[20, 240, 20, 255],
        "same-size .tpc overwrite must not return stale cached pixels"
    );
}

#[test]
fn changed_size_and_new_companion_map_and_model_toml() {
    let tmp = TempDir::new("grow-shrink");
    let mod_dir = tmp.path().join("mod");
    let tpc_path = mod_dir.join("override").join("t_resize.tpc");
    std::fs::create_dir_all(tpc_path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&tpc_path, make_rgba8_tpc(4, 4, [10, 20, 30, 255])).expect("write 4x4");

    let (_index, mount, mut resolver) = mount_synthetic_k1_mod(tmp.path(), &mod_dir);
    let initial = viewer::texture(&resolver, "t_resize").expect("decode 4x4");
    assert_eq!((initial.width, initial.height), (4, 4));
    assert!(!resolver.mod_only_texture("t_resize_n"));

    // Grow to 16x16 AND add a brand-new companion `_n.tpc` + `models/p_test.toml`.
    std::fs::write(&tpc_path, make_rgba8_tpc(16, 16, [100, 110, 120, 255])).expect("write 16x16");
    let norm_path = mod_dir.join("override").join("t_resize_n.tpc");
    std::fs::write(&norm_path, make_rgba8_tpc(8, 8, [128, 128, 255, 255])).expect("write _n");
    let models_dir = mod_dir.join("models");
    std::fs::create_dir_all(&models_dir).expect("mkdir models");
    std::fs::write(
        models_dir.join("p_test.toml"),
        "[eyelids]\ngain = 1.4\nmax_turn = 12.0\n\n[speech]\ncoarticulation = true\n",
    )
    .expect("write model toml");

    viewer::forget(&[tpc_path.clone(), norm_path.clone()]);
    resolver = resolver
        .remount_mod_folders(&mount, false)
        .expect("remount after grow");

    let grown = viewer::texture(&resolver, "t_resize").expect("decode 16x16 without truncation");
    assert_eq!((grown.width, grown.height), (16, 16));
    assert_eq!(&grown.mips[0][0..4], &[100, 110, 120, 255]);

    assert!(
        resolver.mod_only_texture("t_resize_n"),
        "newly added companion normal map must be visible after remount"
    );
    let comp = viewer::companion_texture_arc(&resolver, "t_resize_n", None)
        .expect("decode new companion map");
    assert_eq!((comp.width, comp.height), (8, 8));

    let (_owner, bytes) = resolver
        .mod_file("models/p_test.toml")
        .expect("newly added models/p_test.toml must be visible after remount");
    let parsed =
        kjk_game::model_file::parse(std::str::from_utf8(&bytes.expect("read toml")).expect("utf8"))
            .expect("parse model toml");
    assert!(parsed.speech);
    assert!(parsed.eyelids.is_some());

    // Now shrink the texture to 2x2 (guards EOF on stale Location size).
    std::fs::write(&tpc_path, make_rgba8_tpc(2, 2, [200, 180, 160, 255])).expect("write 2x2");
    viewer::forget(std::slice::from_ref(&tpc_path));
    resolver = resolver
        .remount_mod_folders(&mount, false)
        .expect("remount after shrink");
    let shrunk = viewer::texture(&resolver, "t_resize").expect("decode 2x2 without EOF");
    assert_eq!((shrunk.width, shrunk.height), (2, 2));
    assert_eq!(&shrunk.mips[0][0..4], &[200, 180, 160, 255]);
}

#[test]
fn write_mdl_mdx_atomic_writes_mdx_first_and_leaves_no_tmp() {
    let tmp = TempDir::new("atomic-order");
    let mdl_path = tmp.path().join("p_order.mdl");
    let mdx_path = tmp.path().join("p_order.mdx");
    let mdl_data = b"MDL_PAYLOAD_DATA";
    let mdx_data = b"MDX_VERTEX_STREAM_DATA";

    odyssey_mdl::write_mdl_mdx_atomic(&mdl_path, &mdx_path, mdl_data, mdx_data)
        .expect("atomic write");
    assert_eq!(std::fs::read(&mdl_path).expect("read mdl"), mdl_data);
    assert_eq!(std::fs::read(&mdx_path).expect("read mdx"), mdx_data);

    let mdl_mtime = std::fs::metadata(&mdl_path)
        .expect("mdl meta")
        .modified()
        .expect("mdl mtime");
    let mdx_mtime = std::fs::metadata(&mdx_path)
        .expect("mdx meta")
        .modified()
        .expect("mdx mtime");
    assert!(
        mdx_mtime <= mdl_mtime,
        ".mdx must be committed before or at the same tick as .mdl"
    );

    let leftovers: Vec<_> = std::fs::read_dir(tmp.path())
        .expect("read dir")
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
        .collect();
    assert!(
        leftovers.is_empty(),
        "no .tmp.* files should remain after atomic write"
    );
}

#[test]
fn textures_incremental_skips_unchanged_and_reloads_dirty() {
    let tmp = TempDir::new("incremental");
    let mod_dir = tmp.path().join("mod");
    let tpc_a = mod_dir.join("override").join("t_keep.tpc");
    let tpc_b = mod_dir.join("override").join("t_dirty.tpc");
    std::fs::create_dir_all(tpc_a.parent().expect("parent")).expect("mkdir");
    std::fs::write(&tpc_a, make_rgba8_tpc(4, 4, [10, 10, 10, 255])).expect("write a");
    std::fs::write(&tpc_b, make_rgba8_tpc(4, 4, [20, 20, 20, 255])).expect("write b");

    let (_index, mount, resolver) = mount_synthetic_k1_mod(tmp.path(), &mod_dir);
    let make_mesh = |tex: &str| asset_odyssey::model::MeshIr {
        node: 0,
        positions: vec![[0.0; 3]; 3],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        texture: Some(tex.to_string()),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    };
    let placed = viewer::Placed::at(
        asset_odyssey::model::ModelIr {
            id: 0,
            name: "test_model".into(),
            supermodel: None,
            nodes: vec![asset_odyssey::model::NodeIr {
                name: "root".into(),
                parent: None,
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                world: asset_odyssey::model::IDENTITY,
                animated: false,
            }],
            meshes: vec![make_mesh("t_keep"), make_mesh("t_dirty")],
            lights: Vec::new(),
            emitters: Vec::new(),
            animations: Vec::new(),
            animation_scale: 1.0,
            affected_by_fog: false,
            refusals: Vec::new(),
            folded: Vec::new(),
            face: None,
        },
        [0.0; 3],
    );

    let mut existing = BTreeMap::new();
    // Seed sentinel for `t_keep` so we prove it is NOT overwritten when not dirty.
    existing.insert(
        "t_keep".to_string(),
        TextureIr {
            width: 1,
            height: 1,
            encoding: Encoding::Rgba8,
            mips: vec![vec![99, 99, 99, 255]],
            cube: false,
            frames: 1,
            facts: TextureFacts::default(),
            faces: Vec::new(),
            frame_mips: Vec::new(),
        },
    );
    // Initial incremental load: only `t_dirty` is missing.
    let (updated, missing) = viewer::textures_incremental(
        &resolver,
        std::iter::once(&placed),
        &mut existing,
        &BTreeSet::new(),
    );
    assert!(missing.is_empty());
    assert_eq!(updated, vec!["t_dirty".to_string()]);
    assert_eq!(
        existing["t_keep"].width, 1,
        "unchanged texture must be skipped"
    );
    assert_eq!(&existing["t_dirty"].mips[0][0..4], &[20, 20, 20, 255]);

    // Overwrite `t_dirty.tpc` and mark only `t_dirty` dirty.
    std::fs::write(&tpc_b, make_rgba8_tpc(4, 4, [250, 200, 150, 255])).expect("update b");
    viewer::forget(std::slice::from_ref(&tpc_b));
    let resolver = resolver
        .remount_mod_folders(&mount, false)
        .expect("remount");
    let mut dirty = BTreeSet::new();
    dirty.insert("t_dirty".to_string());
    let (updated2, _) =
        viewer::textures_incremental(&resolver, std::iter::once(&placed), &mut existing, &dirty);
    assert_eq!(updated2, vec!["t_dirty".to_string()]);
    assert_eq!(existing["t_keep"].width, 1);
    assert_eq!(&existing["t_dirty"].mips[0][0..4], &[250, 200, 150, 255]);
    assert!(resolver.find("t_dirty", ResType::TPC).is_some());
}

#[test]
fn mannequin_preset_rows_match_gender_in_k1_and_tsl_if_installed() {
    let discovery = approved_tests::discovery();
    for (game, label) in [(Game::Kotor1, "k1"), (Game::Kotor2, "tsl")] {
        let Some(install) = discovery.get(game) else {
            continue;
        };
        let dir = DirIndex::build(&install.root).expect("index install");
        let resolver = Resolver::base(game, &dir, TextureQuality::High).expect("resolver");
        let source = approved_tests::ResolverSource(resolver);
        let mut tables = asset_odyssey::tables::Tables::default();
        let female = asset_odyssey::creature::resolve_appearance(&source, 122, None, &mut tables)
            .unwrap_or_else(|e| panic!("{label}: appearance 122 must resolve: {e:?}"));
        let male = asset_odyssey::creature::resolve_appearance(&source, 167, None, &mut tables)
            .unwrap_or_else(|e| panic!("{label}: appearance 167 must resolve: {e:?}"));
        assert_eq!(
            female.body.to_ascii_lowercase(),
            "pfbam",
            "{label} female mannequin row 122 must be female body pfbam"
        );
        assert_eq!(
            male.body.to_ascii_lowercase(),
            "pmbam",
            "{label} male mannequin row 167 must be male body pmbam"
        );
        assert_eq!(
            female.head.as_deref().map(str::to_ascii_lowercase),
            Some("pfhc01".to_string()),
            "{label} female mannequin row 122 head must be pfhc01"
        );
        assert_eq!(
            male.head.as_deref().map(str::to_ascii_lowercase),
            Some("pmhc01".to_string()),
            "{label} male mannequin row 167 head must be pmhc01"
        );
    }
}
