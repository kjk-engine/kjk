//! A texture pack's companion maps (`<texture>_n`, `_rm`, `_e` and `_h`)
//! come from a mod's override folder alone, by their whole name
//! (`Resolver::mod_only_texture`). On an install without a texture pack, no
//! texture finds one. Three faults this guards against. A 16-character
//! texture such as Admiral Saul Karath's `n_admrlsaulkar01` found itself as
//! its own glow map, because a long name is cut to 16 characters. Darth
//! Bandon's head texture `n_darthband01_h`, which both games ship, was
//! taken as the height map of his body texture `n_darthband01`. And a
//! companion map of a 16-character texture was decoded by that texture's
//! TXI (`Resolver::read_mod_only_texture`), so a glow map for TSL's
//! animated force wall `tel_force_wall_1` was cut into its frames.
//!
//! An area's look file and its surroundings picture come from the
//! profile's mods too (`Resolver::mod_file`), the latest mod in the load
//! order winning (`look_files_in_mods`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use approved_tests::discovery;
use fmt_odyssey::ResType;
use fmt_odyssey::erf::{ErfKind, write as erf_write};
use fmt_odyssey::texture::texture_txi;
use vfs::kjkm::{Compression, KjkmArchive};
use vfs::mod_layer::ModLayer;
use vfs::resolver::{Layer, Location, Rank, Resolver, TextureQuality};
use vfs::{DirIndex, Game};

/// The stock textures that look like a texture and its companion map.
const STOCK_HEAD_PAIRS: [(&str, &str); 2] = [
    ("n_darthband01", "n_darthband01_h"),
    ("n_sithappren01", "n_sithappren01_h"),
];

fn temp_root(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("kjk-companion-maps-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp root");
    dir
}

fn empty_chitin_key() -> Vec<u8> {
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    key
}

fn write_files(root: &Path, files: &[(&str, &[u8])]) {
    for (rel, bytes) in files {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(&path, bytes).expect("write");
    }
}

/// An uncompressed 32-bit TGA of `width` by `height` grey texels.
fn tga(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; 18];
    bytes[2] = 2;
    bytes[12..14].copy_from_slice(&width.to_le_bytes());
    bytes[14..16].copy_from_slice(&height.to_le_bytes());
    bytes[16] = 32;
    bytes[17] = 8;
    bytes.extend(std::iter::repeat_n(
        128u8,
        usize::from(width) * usize::from(height) * 4,
    ));
    bytes
}

/// A TXI that makes a texture a flip-book of 2 by 2 frames.
const FLIP_BOOK_TXI: &[u8] = b"proceduretype cycle\nnumx 2\nnumy 2\nfps 4\n";

/// Whether the TXI the ordinary lookup gives `name` makes it a flip-book.
/// That lookup cuts a long name to 16 characters.
fn ordinary_txi_is_flip_book(resolver: &Resolver, name: &str) -> bool {
    texture_txi(None, |restype| resolver.read(name, restype))
        .is_some_and(|txi| txi.cycle_frames().is_some())
}

/// The companion maps of `texture` that `resolver` finds.
fn found(resolver: &Resolver, texture: &str) -> Vec<String> {
    ["_n", "_rm", "_e", "_h"]
        .iter()
        .map(|suffix| format!("{texture}{suffix}"))
        .filter(|name| resolver.mod_only_texture(name))
        .collect()
}

/// A made-up install: a texture pack with a 16-character texture that is a
/// flip-book, and Darth Bandon's body and head. Its override folder has a
/// roughness and metalness map and a glow map for the long texture, a new
/// head for Darth Bandon as a TGA and as a TPC, and a hull with its height
/// map.
#[test]
fn companion_maps_on_a_made_up_install() {
    approved_tests::init_stage_plugins();
    let root = temp_root("synthetic");
    let texture = || vec![0u8; 4];
    let pack = erf_write(
        ErfKind::Erf,
        &[
            ("n_admrlsaulkar01".into(), ResType::TPC, texture()),
            ("n_darthband01".into(), ResType::TPC, texture()),
            ("n_darthband01_h".into(), ResType::TPC, texture()),
            (
                "n_admrlsaulkar01".into(),
                ResType::TXI,
                FLIP_BOOK_TXI.to_vec(),
            ),
        ],
    )
    .expect("texture pack");
    write_files(
        &root,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("texturepacks/swpc_tex_tpa.erf", &pack),
            ("override/n_admrlsaulkar01_rm.tga", &texture()),
            ("override/n_admrlsaulkar01_e.tga", &tga(4, 4)),
            ("override/n_darthband01_h.tga", &texture()),
            ("override/n_darthband01_h.tpc", &texture()),
            ("override/plc_hull.tga", &texture()),
            ("override/plc_hull_h.tga", &texture()),
        ],
    );
    let index = DirIndex::build(&root).expect("index install");
    let resolver = Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("resolver");
    let stock = Resolver::stock(Game::Kotor1, &index, TextureQuality::High).expect("stock");

    assert_eq!(found(&resolver, "plc_hull"), ["plc_hull_h"]);
    assert_eq!(
        found(&resolver, "n_admrlsaulkar01"),
        ["n_admrlsaulkar01_rm", "n_admrlsaulkar01_e"],
        "a 16-character texture finds only the maps the override folder holds"
    );
    assert!(
        found(&stock, "n_admrlsaulkar01").is_empty(),
        "without the override folder, a 16-character texture finds no companion map"
    );
    assert!(
        ordinary_txi_is_flip_book(&resolver, "n_admrlsaulkar01_e"),
        "the ordinary lookup gives the glow map the long texture's TXI"
    );
    let (glow, txi) = resolver
        .read_mod_only_texture("n_admrlsaulkar01_e")
        .expect("the glow map is found")
        .expect("the glow map reads");
    assert!(txi.is_none(), "the glow map has no TXI of its own");
    assert_eq!(
        glow.layers.len(),
        1,
        "the glow map is one image, not frames"
    );
    assert!(
        found(&resolver, "n_darthband01").is_empty(),
        "a head texture the game ships is not a height map, even when a mod replaces it"
    );
    let _ = fs::remove_dir_all(&root);
}

/// Every texture of both games, TPC and TGA, on the installs `.env` names,
/// with the game's own override folder (where Aspyr's KOTOR 2 ships files
/// of its own): none finds a companion map in the game's own files.
#[test]
fn no_companion_maps_on_stock_installs() {
    approved_tests::init_stage_plugins();
    let discovery = discovery();
    let mut checked = 0;
    for game in [Game::Kotor1, Game::Kotor2] {
        let Some(install) = discovery.get(game) else {
            println!("{}: no install, skipped", game.key());
            continue;
        };
        let index = DirIndex::of_install(install).expect("index install");
        let stock = Resolver::stock(game, &index, TextureQuality::High).expect("stock resolver");
        let names = stock.names(ResType::TPC);
        let long: Vec<&String> = names.iter().filter(|name| name.len() == 16).collect();
        // The ordinary texture lookup cuts a long name to 16 characters, so
        // it finds every 16-character texture as its own glow map. That
        // lookup found the companion maps before.
        let found_as_own_glow = long
            .iter()
            .filter(|name| {
                stock
                    .find_any(&format!("{name}_e"), &[ResType::TPC, ResType::TGA])
                    .is_some()
            })
            .count();
        assert_eq!(found_as_own_glow, long.len(), "{}", game.key());
        let long = long.len();
        let base = Resolver::base(game, &index, TextureQuality::High).expect("base resolver");
        let mut all = base.names(ResType::TPC);
        all.extend(base.names(ResType::TGA));
        all.sort();
        all.dedup();
        let with_maps: Vec<(String, Vec<String>)> = all
            .iter()
            .map(|name| (name.clone(), found(&base, name)))
            .filter(|(_, maps)| !maps.is_empty())
            .collect();
        println!(
            "{}: {} textures, {long} of 16 characters (each its own glow map by the ordinary lookup), {} with companion maps",
            game.key(),
            all.len(),
            with_maps.len()
        );
        assert!(
            long > 0,
            "{}: the pack has 16-character textures",
            game.key()
        );
        assert!(with_maps.is_empty(), "{}: {with_maps:?}", game.key());
        for (body, head) in STOCK_HEAD_PAIRS {
            assert!(
                stock.find(body, ResType::TPC).is_some()
                    && stock.find(head, ResType::TPC).is_some(),
                "{}: the game ships {body} and {head}",
                game.key()
            );
        }
        checked += 1;
    }
    println!("{checked} installs checked");
}

/// TSL's animated force wall `tel_force_wall_1` has 16 characters, and its
/// TPC's TXI makes it a flip-book. A texture pack's glow map for it, on the
/// install `.env` names, is read as the one image it is, with no TXI.
#[test]
fn companion_map_of_an_animated_tsl_texture() {
    approved_tests::init_stage_plugins();
    let discovery = discovery();
    let Some(install) = discovery.get(Game::Kotor2) else {
        println!("tsl: no install, skipped");
        return;
    };
    let index = DirIndex::of_install(install).expect("index install");
    let base = Resolver::base(Game::Kotor2, &index, TextureQuality::High).expect("base resolver");
    let wall = "tel_force_wall_1";
    let glow = format!("{wall}_e");
    assert!(
        ordinary_txi_is_flip_book(&base, wall),
        "the game ships {wall} as a flip-book"
    );
    assert!(
        ordinary_txi_is_flip_book(&base, &glow),
        "the ordinary lookup gives {glow} the force wall's TXI"
    );
    let root = temp_root("tsl");
    let file = root.join(format!("{glow}.tga"));
    let bytes = tga(4, 4);
    fs::write(&file, &bytes).expect("write the glow map");
    let pack = Layer {
        name: "override".into(),
        rank: Rank::Directory,
        resources: [(
            (glow.clone(), ResType::TGA),
            Location::on_disk(file, 0, bytes.len() as u64),
        )]
        .into(),
        hidden: Default::default(),
    };
    let resolver = base.with_layer(pack);
    assert_eq!(found(&resolver, wall), std::slice::from_ref(&glow));
    let (texture, txi) = resolver
        .read_mod_only_texture(&glow)
        .expect("the glow map is found")
        .expect("the glow map reads");
    assert!(txi.is_none(), "{glow} has no TXI of its own");
    assert_eq!(texture.layers.len(), 1, "{glow} is one image, not frames");
    let _ = fs::remove_dir_all(&root);
}

/// The manifest a packed mod needs.
const PACKED_MANIFEST: &[u8] = b"[mod]\nid = \"looks-test\"\nname = \"Looks test\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.4\"\n";

/// The text of the file at `relative` that `resolver` finds in the mods,
/// with the name of the mod it comes from.
fn mod_text(resolver: &Resolver, relative: &str) -> Option<(String, String)> {
    let (name, bytes) = resolver.mod_file(relative)?;
    let text = String::from_utf8(bytes.expect("the mod's file reads")).expect("text");
    Some((name.to_string(), text))
}

/// An area's look file, and its surroundings picture, come from the mods:
/// a mod folder or a packed mod, the latest in the load order winning, the
/// path compared without case. A file of the same path in the install
/// itself is never read.
#[test]
fn look_files_in_mods() {
    approved_tests::init_stage_plugins();
    let root = temp_root("looks");
    let install = root.join("install");
    write_files(
        &install,
        &[
            ("chitin.key", &empty_chitin_key()),
            ("looks/301nar.toml", b"from = \"install\"\n"),
            ("override/looks/301nar.toml", b"from = \"override\"\n"),
        ],
    );
    let early = root.join("early");
    write_files(
        &early,
        &[
            ("looks/301nar.toml", b"from = \"early\"\n"),
            ("looks/tar_m02ae.toml", b"from = \"early\"\n"),
            ("env/301nar.png", b"early picture"),
        ],
    );
    let packed_dir = root.join("packed");
    write_files(
        &packed_dir,
        &[
            ("mod.toml", PACKED_MANIFEST),
            ("looks/301nar.toml", b"from = \"packed\"\n"),
        ],
    );
    let packed = KjkmArchive::pack_dir(&packed_dir, Compression::Store).expect("pack the mod");
    let late = root.join("late");
    write_files(&late, &[("Looks/301NAR.toml", b"from = \"late\"\n")]);

    let index = DirIndex::build(&install).expect("index install");
    let mut resolver =
        Resolver::base(Game::Kotor2, &index, TextureQuality::High).expect("resolver");
    assert!(
        mod_text(&resolver, "looks/301nar.toml").is_none(),
        "without a mod, the install's own look files are not read"
    );
    let folder = |name: &str, path: &Path| ModLayer::Folder {
        name: name.to_string(),
        files: Arc::new(DirIndex::of_mod_folder(path).expect("index the mod")),
    };
    resolver.mod_layers.push(folder("early", &early));
    resolver.mod_layers.push(ModLayer::Archive {
        name: "packed".to_string(),
        archive: Arc::new(KjkmArchive::from_bytes(packed.into()).expect("open the packed mod")),
    });
    assert_eq!(
        mod_text(&resolver, "looks/301nar.toml"),
        Some(("packed".into(), "from = \"packed\"\n".into())),
        "a packed mod later in the load order wins over a mod folder"
    );
    assert_eq!(
        mod_text(&resolver, "looks/tar_m02ae.toml"),
        Some(("early".into(), "from = \"early\"\n".into())),
        "an area that only the earlier mod has takes that mod's look file"
    );
    assert_eq!(
        mod_text(&resolver, "env/301nar.png").map(|(name, _)| name),
        Some("early".into()),
        "the surroundings picture is found the same way"
    );
    resolver.mod_layers.push(folder("late", &late));
    assert_eq!(
        mod_text(&resolver, "looks/301nar.toml"),
        Some(("late".into(), "from = \"late\"\n".into())),
        "the latest mod wins, and its path is compared without case"
    );
    assert!(mod_text(&resolver, "looks/m12aa.toml").is_none());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn skin_needs_an_explicit_txi_flag() {
    use asset_odyssey::texture::TextureFacts;
    use fmt_odyssey::txi::Txi;

    let facts = |bytes| TextureFacts::from_txi(&Txi::parse(bytes), false);
    assert!(!facts(b"").skin);
    assert!(!facts(b"kjkskin 0").skin);
    assert!(facts(b"kjkskin 1").skin);
}

#[test]
fn moving_folds_need_skin() {
    use asset_odyssey::texture::TextureFacts;
    use fmt_odyssey::txi::Txi;

    let facts = |bytes| TextureFacts::from_txi(&Txi::parse(bytes), false);
    assert!(!facts(b"kjkskin 1").folds);
    assert!(!facts(b"kjkfolds 1").folds);
    assert!(facts(b"kjkskin 1\nkjkfolds 1").folds);
}

#[test]
fn the_eye_flag_is_independent_of_skin() {
    use asset_odyssey::texture::TextureFacts;
    use fmt_odyssey::txi::Txi;

    let eye = TextureFacts::from_txi(&Txi::parse(b"kjkeye 1"), false);
    assert!(eye.eye && !eye.skin);
    assert!(!TextureFacts::from_txi(&Txi::parse(b"kjkskin 1"), false).eye);
}
