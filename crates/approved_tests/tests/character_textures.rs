//! Textures that share pixels (`kjk_share`), and the options' sizes for the
//! textures of heads, bodies and hair (`--features rig`). It needs no game
//! install.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::{Encoding, TextureIr};
use bevy::asset::Assets;
use bevy::image::Image;
use fmt_odyssey::texture::PixelFormat;
use fmt_odyssey::tpc_write::{TpcExtras, TpcWriteOptions, write_tpc_with};
use kjk_game::scene::{self, CharacterPart, SharedImages};
use kjk_game::settings::Settings;
use kjk_game::viewer::{self, Placed, WornEnvMap};
use odyssey_mdl::tex::{encode_bc7, write_shared_tpc};
use vfs::profile::{Profile, ProfileMount};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

/// The sizes are one setting for the whole program, so the tests that read
/// textures run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Mod {
    root: PathBuf,
    mount: ProfileMount,
    resolver: Resolver,
}

impl Drop for Mod {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Mod {
    /// A synthetic install with one mod folder, whose override folder `fill`
    /// writes.
    fn new(tag: &str, fill: impl Fn(&Path)) -> Mod {
        let root = std::env::temp_dir().join(format!("kjk_chartex_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (install, folder) = (root.join("install"), root.join("mod"));
        std::fs::create_dir_all(&install).expect("mkdir");
        std::fs::create_dir_all(folder.join("override")).expect("mkdir");
        let mut key = vec![0u8; 64];
        key[0..8].copy_from_slice(b"KEY V1  ");
        key[16..20].copy_from_slice(&64u32.to_le_bytes());
        key[20..24].copy_from_slice(&64u32.to_le_bytes());
        std::fs::write(install.join("chitin.key"), &key).expect("write chitin.key");
        std::fs::write(
            folder.join("mod.toml"),
            "schema_version = 1\nengine_api = \"0.4\"\nid = \"chartex\"\nname = \"Character \
             Textures\"\nversion = \"0.1.0\"\ngame = \"k1\"\n",
        )
        .expect("write mod.toml");
        fill(&folder.join("override"));
        let profile = format!(
            "schema_version = 1\nname = \"test\"\ngame = \"k1\"\n\n[[layers]]\nname = \
             \"chartex\"\nkind = \"mod_folder\"\npath = {:?}\n",
            folder.to_string_lossy()
        );
        let profile = Profile::from_toml(&profile).expect("profile");
        let mount = ProfileMount::stage(profile, None, &install, None).expect("mount");
        let index = DirIndex::build(&install).expect("index");
        let resolver =
            Resolver::base_with_profile(Game::Kotor1, &index, TextureQuality::High, &mount)
                .expect("resolver");
        Mod {
            root,
            mount,
            resolver,
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.join("mod/override").join(format!("{name}.tpc"))
    }

    /// Tells the caches that `name`'s file changed.
    fn changed(&mut self, name: &str) {
        viewer::forget(&[self.file(name)]);
        self.resolver = (self.resolver)
            .remount_mod_folders(&self.mount, false)
            .expect("remount");
    }
}

fn plain(folder: &Path, name: &str, side: usize, rgba: [u8; 4], txi: &str) {
    let options = TpcWriteOptions {
        txi: Some(txi.into()),
        ..TpcWriteOptions::new(PixelFormat::Bc7)
    };
    let extras = TpcExtras {
        bc7: Some(&encode_bc7),
        ..TpcExtras::default()
    };
    let bytes = write_tpc_with(side, side, &rgba.repeat(side * side), &options, &extras);
    std::fs::write(folder.join(format!("{name}.tpc")), bytes.expect("encode")).expect("write");
}

fn share(folder: &Path, name: &str, source: &str, txi: &str) {
    write_shared_tpc(&folder.join(format!("{name}.tpc")), source, Some(txi)).expect("share");
}

/// A model of one triangle for each of `textures`.
fn model(textures: &[&str], worn: bool, hook: Option<(usize, usize)>) -> Placed {
    let mesh = |texture: &str| MeshIr {
        node: 0,
        positions: vec![[0.0; 3]; 3],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        texture: Some(texture.to_string()),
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
    let ir = ModelIr {
        id: 0,
        name: "test_model".into(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: "root".into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes: textures.iter().map(|texture| mesh(texture)).collect(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    };
    let mut placed = Placed::at(ir, [0.0; 3]);
    placed.envmap = worn.then_some(WornEnvMap(None));
    placed.hook = hook;
    placed
}

fn first_texel(ir: &TextureIr) -> [u8; 4] {
    let (rgba, ..) = ir.small_rgba(1).expect("a level");
    rgba[..4].try_into().expect("a texel")
}

#[test]
fn a_shared_texture_has_the_pixels_and_its_own_keys() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut files = Mod::new("share", |folder| {
        plain(
            folder,
            "eye",
            16,
            [200, 100, 50, 255],
            "eye_shader 1\neye_pupil 0.3\n",
        );
        plain(folder, "eye_rm", 8, [90, 0, 255, 255], "eye_ring 0.1\n");
        share(folder, "carth_eye", "eye", "eye_shader 1\neye_pupil 0.6\n");
        share(folder, "carth_eye_rm", "eye_rm", "eye_ring 0.9\n");
        share(folder, "far_eye", "carth_eye", "");
        share(folder, "loop_a", "loop_b", "");
        share(folder, "loop_b", "loop_a", "");
        share(folder, "lost", "no_such_file", "");
    });
    let textures = ["eye", "carth_eye", "far_eye", "loop_a", "lost"];
    let placed = model(&textures, true, None);
    let (loaded, missing) = viewer::textures(&files.resolver, [&placed]);
    assert_eq!(missing, ["loop_a", "lost"]);

    let (eye, carth) = (&loaded["eye"], &loaded["carth_eye"]);
    assert_eq!((carth.width, carth.encoding), (16, Encoding::Bc7));
    assert_eq!(carth.mips, eye.mips);
    assert_eq!(eye.facts.shares, None);
    assert_eq!(carth.facts.shares.as_deref(), Some("eye"));
    // The last of a chain holds the image.
    assert_eq!(loaded["far_eye"].facts.shares.as_deref(), Some("eye"));
    let tuned = |key: &str| loaded[key].facts.tuning.clone();
    assert!(tuned("eye").contains(&("eye_pupil".into(), 0.3)));
    assert!(tuned("carth_eye").contains(&("eye_pupil".into(), 0.6)));
    assert_eq!(tuned("carth_eye.kjk_rm"), [("eye_ring".to_string(), 0.9)]);
    let map = &loaded["carth_eye.kjk_rm"];
    assert_eq!(map.facts.shares.as_deref(), Some("eye.kjk_rm"));

    // The graphics card holds one image for each picture.
    let (shared, mut images) = (SharedImages::default(), Assets::<Image>::default());
    let mut handles = BTreeMap::new();
    for key in [
        "carth_eye",
        "eye",
        "far_eye",
        "carth_eye.kjk_rm",
        "eye.kjk_rm",
    ] {
        handles.insert(key, shared.image(key, &loaded[key], &mut images));
    }
    assert_eq!(images.len(), 2);
    assert_eq!(handles["eye"], handles["carth_eye"]);
    assert_eq!(handles["eye"], handles["far_eye"]);
    assert_eq!(handles["eye.kjk_rm"], handles["carth_eye.kjk_rm"]);
    assert_ne!(handles["eye"], handles["eye.kjk_rm"]);

    // A new picture in the source's file changes all of them, without a
    // cached old copy.
    plain(
        &files.root.join("mod/override"),
        "eye",
        16,
        [20, 40, 220, 255],
        "",
    );
    files.changed("eye");
    let mut kept = loaded.clone();
    let dirty = BTreeSet::from(["eye".to_string()]);
    let (mut updated, _) =
        viewer::textures_incremental(&files.resolver, [&placed], &mut kept, &dirty);
    updated.sort();
    assert_eq!(updated, ["carth_eye", "eye", "far_eye"]);
    let [r, _, b, _] = first_texel(&kept["carth_eye"]);
    assert!(r < 40 && b > 200, "{r} {b}");
    assert!(shared.replace_variants("eye", &kept["eye"], &mut images));
    assert_eq!(images.len(), 2);

    // A file that no longer shares gets an image of its own, and leaves the
    // other's alone.
    plain(
        &files.root.join("mod/override"),
        "carth_eye",
        16,
        [9, 200, 9, 255],
        "",
    );
    files.changed("carth_eye");
    let own = viewer::texture(&files.resolver, "carth_eye").expect("its own picture");
    assert!(!shared.replace_variants("carth_eye", &own, &mut images));
    assert_ne!(shared.image("carth_eye", &own, &mut images), handles["eye"]);
}

#[test]
fn heads_bodies_and_hair_have_sizes_of_their_own() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let files = Mod::new("sizes", |folder| {
        for name in ["face", "face_n", "body", "body_rm", "wall", "hair"] {
            plain(folder, name, 256, [120, 120, 250, 255], "");
        }
        // Hair is known by its keys, also when they stand in its `_rm` map.
        plain(
            folder,
            "hair_rm",
            256,
            [120, 0, 255, 255],
            "hair_shader 1\n",
        );
    });
    let models = [
        model(&["wall"], false, None),
        model(&["body"], true, None),
        model(&["face", "hair"], true, Some((1, 0))),
    ];
    let widths = || {
        let (loaded, _) = viewer::textures(&files.resolver, &models);
        [
            "wall",
            "body",
            "body.kjk_rm",
            "face",
            "face.kjk_n",
            "hair",
            "hair.kjk_rm",
        ]
        .map(|key| loaded[key].width)
    };
    assert_eq!(widths(), [256; 7]);
    scene::set_character_texture_side(CharacterPart::Body, Some(64));
    scene::set_character_texture_side(CharacterPart::Hair, Some(128));
    let picked = widths();
    scene::set_character_texture_side(CharacterPart::Head, Some(32));
    let head_too = widths();
    for part in [
        CharacterPart::Head,
        CharacterPart::Body,
        CharacterPart::Hair,
    ] {
        scene::set_character_texture_side(part, None);
    }
    assert_eq!(picked, [256, 64, 64, 256, 256, 128, 128]);
    assert_eq!(head_too, [256, 64, 64, 32, 32, 128, 128]);
}

#[test]
fn the_options_hold_the_three_sizes() {
    let parts = [
        CharacterPart::Head,
        CharacterPart::Body,
        CharacterPart::Hair,
    ];
    let mut settings = Settings::defaults();
    let sides = |settings: &Settings| parts.map(|part| settings.character_texture_side(part));
    assert_eq!(sides(&settings), [None; 3]);
    settings.apply("display.texture_heads", "4096");
    settings.apply("display.texture_bodies", "2048");
    settings.apply("display.texture_hair", "1024");
    assert_eq!(sides(&settings), [Some(4096), Some(2048), Some(1024)]);
    assert_eq!(settings.value("display.preset"), Some("custom"));
    // A preset puts them back to Auto, which follows Texture Detail.
    settings.apply("display.preset", "medium");
    assert_eq!(sides(&settings), [None; 3]);
}
