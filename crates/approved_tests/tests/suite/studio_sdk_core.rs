//! The kjk Studio port's SDK core (`docs/pr767-port/MASTER-PLAN.md`,
//! milestone M2a): packed mods that behave like mod folders, the profile
//! digests that co-op joins and local caches depend on, and the level files
//! that kjk Studio adds to a mod (`level_data`).
//!
//! The golden digests were recorded on the base of the port (`8867bbd46`).
//! Every later change must keep them, except where a case says which task
//! changes it and why.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fmt_odyssey::ResType;
use fmt_odyssey::erf::{ErfKind, write as write_erf};
use vfs::kjkm::{Compression, KjkmArchive};
use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

/// A scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kjk-studio-sdk-core-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// A folder `name` holding `files` (relative path and bytes).
    fn folder(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let root = self.0.join(name);
        fs::create_dir_all(&root).unwrap();
        for (path, bytes) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        root
    }

    /// The folder `name` holding `files`, packed into `<name>.kjkmod`.
    fn archive(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let folder = self.folder(&format!("{name}-src"), files);
        let path = self.0.join(format!("{name}.kjkmod"));
        fs::write(
            &path,
            KjkmArchive::pack_dir(&folder, Compression::Store).unwrap(),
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

/// The smallest TSL install that opens (`phase3_handshake`'s fixture).
fn install(scratch: &Scratch) -> PathBuf {
    install_of(scratch, Game::Kotor2)
}

/// The smallest install of `game` that opens, in the scratch folder `game`.
/// A KOTOR 2 install has a `streamvoice` folder, and a KOTOR 1 install has
/// none.
fn install_of(scratch: &Scratch, game: Game) -> PathBuf {
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    let talk = fmt_odyssey::tlk::Tlk {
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
    .unwrap();
    let mut files: Vec<(&str, &[u8])> = vec![
        ("chitin.key", &key),
        ("dialog.tlk", &talk),
        ("data/models.bif", b"BIFFV1  "),
        ("override/base.2da", b"2DA V2.0\n"),
    ];
    files.extend(match game {
        Game::Kotor2 => [
            ("modules/001ebo.rim", &b"RIM V1.0"[..]),
            ("streamvoice/placeholder.wav", b"RIFF"),
        ],
        _ => [
            ("modules/end_m01aa.rim", &b"RIM V1.0"[..]),
            ("streamwaves/placeholder.wav", b"RIFF"),
        ],
    });
    scratch.folder("game", &files)
}

/// A discovery that finds only the install at `root`, as `game`.
#[cfg(feature = "rig")]
fn discovery_of(game: Game, root: &Path) -> vfs::Discovery {
    let var = match game {
        Game::Kotor2 => "KJK_KOTOR2",
        _ => "KJK_KOTOR1",
    };
    let root = root.to_string_lossy().into_owned();
    vfs::discover(|name| (name == var).then(|| root.clone()))
}

/// A mod that changes the simulation: a table in `override/`.
const SIM_MOD: &[u8] = br#"
[mod]
id = "sith-bleed"
name = "Sith Bleed"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
assets = true
"#;

/// A mod that changes only what the player sees.
const CLIENT_MOD: &[u8] = br#"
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

fn sim_mod_files() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("mod.toml", SIM_MOD),
        ("override/bleed_table.2da", b"2DA V2.0\n"),
    ]
}

fn client_mod_files() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("mod.toml", CLIENT_MOD),
        ("override/custom_icon.tga", b"icon-bytes"),
        ("ui/tokens.json", b"{}"),
    ]
}

/// A TSL profile of the install's three layers and `mods` (a name, a kind
/// and a path each), lowest first.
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
        |digest| digest.iter().map(|byte| format!("{byte:02x}")).collect(),
    )
}

/// A mod layer of a golden profile: its name, its kind and its path.
type GoldenLayer = (&'static str, LayerKind, PathBuf);

/// The fixed profiles of the golden test, each a name and its mod layers.
/// A layer's path is relative to the scratch folder, because the profile's
/// text is part of `full_profile_digest`.
fn golden_profiles(scratch: &Scratch) -> Vec<(&'static str, Vec<GoldenLayer>)> {
    let relative = |path: PathBuf| path.strip_prefix(scratch.path()).unwrap().to_path_buf();
    let sim_folder = relative(scratch.folder("sith-bleed", &sim_mod_files()));
    let client_folder = relative(scratch.folder("hud-pack", &client_mod_files()));
    let sim_archive = relative(scratch.archive("sith-bleed-packed", &sim_mod_files()));
    let client_archive = relative(scratch.archive("hud-pack-packed", &client_mod_files()));
    vec![
        ("no_mods", vec![]),
        (
            "sim_folder",
            vec![("sith-bleed", LayerKind::ModFolder, sim_folder)],
        ),
        (
            "client_folder",
            vec![("hud-pack", LayerKind::ModFolder, client_folder)],
        ),
        (
            "client_archive",
            vec![("hud-pack", LayerKind::KjkMod, client_archive)],
        ),
        (
            "sim_archive",
            vec![("sith-bleed", LayerKind::KjkMod, sim_archive)],
        ),
    ]
}

fn layers(mods: &[GoldenLayer]) -> Vec<(&str, LayerKind, &Path)> {
    mods.iter()
        .map(|(name, kind, path)| (*name, *kind, path.as_path()))
        .collect()
}

/// Compares `actual` (a case's name and its digest) with `expected`, and
/// lists every case that differs, with its new value, in one message.
fn assert_golden(expected: &[(&str, &str)], actual: &[(String, String)]) {
    let expected: BTreeMap<&str, &str> = expected.iter().copied().collect();
    let wrong: Vec<String> = actual
        .iter()
        .filter(|(name, digest)| expected.get(name.as_str()) != Some(&digest.as_str()))
        .map(|(name, digest)| format!("    (\"{name}\", \"{digest}\"),"))
        .collect();
    assert!(
        wrong.is_empty() && expected.len() == actual.len(),
        "golden digests changed; the values now are\n{}",
        wrong.join("\n")
    );
}

/// The digests of the profile's mount alone (`vfs::profile`), which every
/// install's `sim_profile_digest` and `full_profile_digest` start from.
const GOLDEN_MOUNT: &[(&str, &str)] = &[
    ("no_mods/sim", "none"),
    ("no_mods/full", "none"),
    (
        "sim_folder/sim",
        "46d22c2b64c56428bbeb6084e99e93cb67be11ecd7d843643790ce5b9359b772",
    ),
    (
        "sim_folder/full",
        "e71ddbdf450c166cca3e85cc7bb52d39ba8fb0ca109eb3461850c2ada315428e",
    ),
    ("client_folder/sim", "none"),
    (
        "client_folder/full",
        "0ebc62a0a881c6467b46f4f382fe7d0caa6fe8ba53361e8c71fdaed9ed894179",
    ),
    ("client_archive/sim", "none"),
    (
        "client_archive/full",
        "84f55a108b63e5355930344ce4b7311b0db99c64fcc8b60b390a6f9be07a49e1",
    ),
    (
        "sim_archive/sim",
        "46d22c2b64c56428bbeb6084e99e93cb67be11ecd7d843643790ce5b9359b772",
    ),
    (
        "sim_archive/full",
        "7be65ca9894da54e3ffdff091d757841deab8abdf43860c8399a5bc9411d4b4d",
    ),
];

/// `ProfileMount::sim_content_digest_with` and `content_digest_with` for each
/// golden profile. An archive's simulation files are hashed one by one, like
/// a folder's, so `sim_archive/sim` equals `sim_folder/sim`.
#[test]
fn golden_mount_digests() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("golden-mount");
    let game_root = install(&scratch);
    let mut actual = Vec::new();
    for (name, mods) in golden_profiles(&scratch) {
        let mount = ProfileMount::stage(
            profile(&layers(&mods)),
            Some(scratch.path()),
            &game_root,
            None,
        )
        .unwrap();
        let (sim, _) = mount.sim_content_digest_with(&BTreeMap::new()).unwrap();
        let full = mount.content_digest().unwrap();
        actual.push((format!("{name}/sim"), hex(sim)));
        actual.push((format!("{name}/full"), hex(full)));
    }
    assert_golden(GOLDEN_MOUNT, &actual);
}

/// `ProfileMount::content_digest` hashes mod folders and packed mods
/// together, in the profile's load order. Swapping a folder and a packed
/// mod changes the digest. Before, it hashed every folder first and every
/// packed mod after them, so both orders gave one digest.
#[test]
fn full_digest_follows_folder_and_archive_order() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("full-order");
    let game_root = install(&scratch);
    let folder = scratch.folder("hud-pack", &client_mod_files());
    let archive = scratch.archive("sith-bleed", &sim_mod_files());
    let digest = |mods: &[(&str, LayerKind, &Path)]| {
        let mount =
            ProfileMount::stage(profile(mods), Some(scratch.path()), &game_root, None).unwrap();
        hex(mount.content_digest().unwrap())
    };
    let folder = ("hud-pack", LayerKind::ModFolder, folder.as_path());
    let archive = ("sith-bleed", LayerKind::KjkMod, archive.as_path());
    assert_ne!(digest(&[folder, archive]), digest(&[archive, folder]));
}

/// The digests of an opened install (`Install::sim_profile_digest` and
/// `Install::full_profile_digest`) for each golden profile. On the base, an
/// install with a packed mod among its layers did not open. The archive
/// cases were first recorded right after that fix. Since an archive's
/// simulation files are hashed one by one, `sim_archive/sim` equals
/// `sim_folder/sim`, as in `GOLDEN_MOUNT`. The full digests were recorded
/// again when `Profile::digest` changed for the mod manager.
#[cfg(feature = "rig")]
const GOLDEN_INSTALL: &[(&str, &str)] = &[
    ("no_mods/sim", "none"),
    ("no_mods/full", "none"),
    (
        "sim_folder/sim",
        "5f18992c046072fa7d3ec30696988de5c4c2d2269f0e137435bbbe4e3768cc60",
    ),
    (
        "sim_folder/full",
        "d110301ca42736aa92253bfe573ef5a729d31a51f1b2b8b1495dc30ecf39c0b7",
    ),
    ("client_folder/sim", "none"),
    (
        "client_folder/full",
        "7273bf7bf46d56f525f0fbd99be8bda46ee9a43c8670c4fe441e37fd91b74dbc",
    ),
    ("client_archive/sim", "none"),
    (
        "client_archive/full",
        "eca9e17018f46943eacb930588da463b0486add8ea018ae8ec45f4360fb7325e",
    ),
    (
        "sim_archive/sim",
        "5f18992c046072fa7d3ec30696988de5c4c2d2269f0e137435bbbe4e3768cc60",
    ),
    (
        "sim_archive/full",
        "873b34e55122899059cd7aae449385a56f08428d046ac432785d159b199dd23b",
    ),
];

/// The rule book's edition when `GOLDEN_INSTALL` was recorded. The full
/// digests hash the edition, and every rule edit changes it, so they are
/// compared at this edition rather than today's.
#[cfg(feature = "rig")]
const GOLDEN_RULES_EDITION: u64 = 13_842_860_200_789_461_486;

/// The golden profiles opened as an install of the smallest TSL game.
#[cfg(feature = "rig")]
#[test]
fn golden_install_digests() {
    approved_tests::init_stage_plugins();
    use kjk_game::installs::open_with_profile_in_store;
    use kjk_game::profile::LoadedProfile;

    let scratch = Scratch::new("golden-install");
    let discovery = discovery_of(Game::Kotor2, &install(&scratch));
    let store = store::Store::at(scratch.path().join("store"));
    let mut actual = Vec::new();
    for (name, mods) in golden_profiles(&scratch) {
        let loaded =
            LoadedProfile::from_profile(profile(&layers(&mods)), Some(scratch.path())).unwrap();
        let install =
            open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store).unwrap();
        actual.push((format!("{name}/sim"), hex(install.sim_profile_digest())));
        actual.push((
            format!("{name}/full"),
            hex(install.full_profile_digest_at_edition(GOLDEN_RULES_EDITION)),
        ));
        assert_eq!(
            install.full_profile_digest(),
            install.full_profile_digest_at_edition(loaded.rules.edition()),
            "{name}/full at the rule book's own edition"
        );
    }
    assert_golden(GOLDEN_INSTALL, &actual);
}

/// A KOTOR 1 install opens through `installs::open_with_profile` with a
/// packed mod (`.kjkmod`) among its layers. Before M2a, listing the mod's
/// scripts read the archive's path as a folder, and the open failed.
#[cfg(feature = "rig")]
#[test]
fn install_opens_with_a_packed_mod() {
    approved_tests::init_stage_plugins();
    use kjk_game::installs::open_with_profile;
    use kjk_game::profile::LoadedProfile;

    let scratch = Scratch::new("packed-open");
    let discovery = discovery_of(Game::Kotor1, &install_of(&scratch, Game::Kotor1));
    let manifest = String::from_utf8(SIM_MOD.to_vec())
        .unwrap()
        .replace("\"tsl\"", "\"k1\"");
    scratch.archive(
        "k1-pack",
        &[
            ("mod.toml", manifest.as_bytes()),
            ("override/k1_table.2da", b"2DA V2.0\n"),
        ],
    );
    let mut layers = profile(&[("k1-pack", LayerKind::KjkMod, Path::new("k1-pack.kjkmod"))]);
    layers.game = Game::Kotor1;
    let loaded = LoadedProfile::from_profile(layers, Some(scratch.path())).unwrap();
    let install = open_with_profile(&discovery, Game::Kotor1, &loaded, None).unwrap();
    assert!(
        install.sim_profile_digest().is_some(),
        "the packed mod's table changes the simulation"
    );
}

/// The simulation mod's files and `extra`.
#[cfg(feature = "rig")]
fn sim_mod_with<'a>(extra: &[(&'a str, &'a [u8])]) -> Vec<(&'a str, &'a [u8])> {
    let mut files = sim_mod_files();
    files.extend_from_slice(extra);
    files
}

/// A mod folder and the same mod packed both read the rule files at the
/// top of `rules/`. Neither reads a rule file in a folder below `rules/`.
#[cfg(feature = "rig")]
#[test]
fn rule_files_come_from_the_top_of_rules() {
    approved_tests::init_stage_plugins();
    use kjk_game::profile::LoadedProfile;

    let scratch = Scratch::new("nested-rules");
    let files = sim_mod_with(&[
        ("rules/top.toml", b"[mods.sith-bleed]\ntop = 1\n"),
        (
            "rules/extra/nested.toml",
            b"[mods.sith-bleed]\nnested = 2\n",
        ),
    ]);
    scratch.folder("ruled", &files);
    scratch.archive("ruled", &files);
    for (path, kind) in [
        ("ruled", LayerKind::ModFolder),
        ("ruled.kjkmod", LayerKind::KjkMod),
    ] {
        let mods = [("ruled", kind, Path::new(path))];
        let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();
        assert_eq!(
            loaded.rules.mod_number("sith-bleed", "top"),
            Some(1.0),
            "{path}"
        );
        assert_eq!(
            loaded.rules.mod_number("sith-bleed", "nested"),
            None,
            "{path}"
        );
        assert_eq!(loaded.applied_rule_files.len(), 1, "{path}");
    }
}

/// Pairs of rule files that differ in one value. The first pair changes a
/// rule of the engine, and the second a number that the mod defines for
/// itself.
#[cfg(feature = "rig")]
const RULE_PAIRS: &[[&[u8]; 2]] = &[
    [
        b"[movement.ground]\nbase_speed = 300.0\n",
        b"[movement.ground]\nbase_speed = 310.0\n",
    ],
    [
        b"[mods.sith-bleed]\nsome_number = 1.0\n",
        b"[mods.sith-bleed]\nsome_number = 9.0\n",
    ],
];

/// Two profiles whose mod differs only in one rule value have different
/// `sim_profile_digest` values, so co-op peers with different rules cannot
/// join each other. This holds for a mod folder and for a packed mod. Before
/// this check, the rule values of mods reached only `full_profile_digest`.
#[cfg(feature = "rig")]
#[test]
fn mod_rules_reach_the_sim_digest() {
    approved_tests::init_stage_plugins();
    use kjk_game::installs::open_with_profile_in_store;
    use kjk_game::profile::LoadedProfile;

    let scratch = Scratch::new("mod-rules");
    let discovery = discovery_of(Game::Kotor2, &install(&scratch));
    let mut opens = 0;
    let mut sim_digest = |rules: &[u8], kind: LayerKind| {
        opens += 1;
        let name = format!("rules-{opens}");
        let files = sim_mod_with(&[("rules/balance.toml", rules)]);
        let path = match kind {
            LayerKind::KjkMod => scratch.archive(&name, &files),
            _ => scratch.folder(&name, &files),
        };
        let mods = [("rules-mod", kind, path.as_path())];
        let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();
        assert_eq!(loaded.mod_rule_count, 1);
        let store = store::Store::at(scratch.path().join(format!("store-{opens}")));
        let install =
            open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store).unwrap();
        hex(install.sim_profile_digest())
    };
    for kind in [LayerKind::ModFolder, LayerKind::KjkMod] {
        for [one, other] in RULE_PAIRS {
            assert_ne!(
                sim_digest(one, kind),
                sim_digest(other, kind),
                "{kind:?}, {}",
                String::from_utf8_lossy(one)
            );
        }
    }
}

/// A profile with a TSL patch layer that fails, followed by a packed mod,
/// opens with the packed mod's file in its base resolver. Before, the check
/// whether the patch's resolver fits the whole profile counted only mod
/// folders, so the install kept that resolver without the packed mod.
#[cfg(feature = "rig")]
#[test]
fn failed_patch_keeps_a_later_packed_mod() {
    approved_tests::init_stage_plugins();
    use kjk_game::installs::open_with_profile_in_store;
    use kjk_game::profile::LoadedProfile;

    let scratch = Scratch::new("patch-then-packed");
    let discovery = discovery_of(Game::Kotor2, &install(&scratch));
    // The patch asks for an option its `namespaces.ini` does not have.
    scratch.folder(
        "bad-patch",
        &[
            (
                "tslpatchdata/namespaces.ini",
                b"[Namespaces]\nN0=opt1\n\n[opt1]\nName=Option 1\nIniName=changes.ini\n",
            ),
            ("tslpatchdata/changes.ini", b"[Settings]\n"),
        ],
    );
    scratch.archive("sith-bleed", &sim_mod_files());
    let mut layers = profile(&[
        ("bad-patch", LayerKind::TslPatch, Path::new("bad-patch")),
        (
            "sith-bleed",
            LayerKind::KjkMod,
            Path::new("sith-bleed.kjkmod"),
        ),
    ]);
    layers.layers[3].namespace = Some("DoesNotExist".into());
    let loaded = LoadedProfile::from_profile(layers, Some(scratch.path())).unwrap();
    let store = store::Store::at(scratch.path().join("store"));
    let install =
        open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store).unwrap();
    assert_eq!(install.patch_errors().len(), 1, "the patch fails");
    let table = install.base().unwrap().read("bleed_table", ResType::TWO_DA);
    assert!(
        table.is_some_and(|table| table.starts_with(b"2DA V2.0")),
        "the packed mod's table is mounted"
    );
}

/// An ERF of `kind` holding `entries` (a name, a type and bytes each).
fn erf(kind: ErfKind, entries: &[(&str, ResType, &[u8])]) -> Vec<u8> {
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, restype, bytes)| ((*name).into(), *restype, bytes.to_vec()))
        .collect();
    write_erf(kind, &entries).unwrap()
}

/// A talk table whose one line is `text`.
fn talk_table(text: &[u8]) -> Vec<u8> {
    fmt_odyssey::tlk::Tlk {
        language: 0,
        entries: vec![fmt_odyssey::tlk::TlkEntry {
            flags: 1,
            sound: String::new(),
            volume_variance: 0,
            pitch_variance: 0,
            sound_length: 0,
            text: text.to_vec(),
        }],
        lent: BTreeMap::new(),
    }
    .write()
    .unwrap()
}

/// The resolver of the smallest TSL install under the profile of `mods`
/// (a name, a kind and a path relative to the scratch folder each), with
/// the install's index.
fn resolver_for(
    scratch: &Scratch,
    game_root: &Path,
    mods: &[(&str, LayerKind, &Path)],
) -> (DirIndex, Resolver) {
    let mount = ProfileMount::stage(profile(mods), Some(scratch.path()), game_root, None).unwrap();
    let index = DirIndex::build(game_root).unwrap();
    let resolver =
        Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount).unwrap();
    (index, resolver)
}

/// What a test reads through a resolver: a resource of module `001ebo`, a
/// resource of a module's lips file, the talk table's first line, or a
/// music file.
#[derive(Clone, Copy, Debug)]
enum Read {
    Module(&'static str, ResType),
    Talk,
    Music(&'static str),
}

impl Read {
    fn from(self, index: &DirIndex, resolver: &Resolver) -> Option<Vec<u8>> {
        match self {
            Read::Module(resref, restype) => resolver
                .with_module(index, "001ebo")
                .ok()?
                .read(resref, restype),
            Read::Talk => Some(resolver.talk.get()?.entries.first()?.text.clone()),
            Read::Music(resref) => resolver
                .stream("streammusic", resref, ResType::WAV)?
                .read()
                .ok(),
        }
    }
}

const STUDIO_MOD: &[u8] = br#"
[mod]
id = "studio-files"
name = "Studio Files"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
assets = true
"#;

/// A module, a lips file, `dialog.tlk` and a music file of a mod read the
/// same from its folder and from its packed archive.
#[test]
fn archive_files_read_as_from_a_folder() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("archive-files");
    let game_root = install(&scratch);
    let module = erf(
        ErfKind::Mod,
        &[("conv_a", ResType::DLG, b"mod-conversation")],
    );
    let lips = erf(
        ErfKind::Mod,
        &[("line01", ResType::LIP, b"LIP V1.0 modded")],
    );
    let talk = talk_table(b"Modded line");
    let cases: [(&str, &[u8], Read, &[u8]); 4] = [
        (
            "modules/001ebo.mod",
            &module,
            Read::Module("conv_a", ResType::DLG),
            b"mod-conversation",
        ),
        (
            "lips/001ebo_loc.mod",
            &lips,
            Read::Module("line01", ResType::LIP),
            b"LIP V1.0 modded",
        ),
        ("dialog.tlk", &talk, Read::Talk, b"Modded line"),
        (
            "streammusic/mus_mod.wav",
            b"RIFF-modded-music",
            Read::Music("mus_mod"),
            b"RIFF-modded-music",
        ),
    ];
    for (n, (path, bytes, read, expected)) in cases.into_iter().enumerate() {
        let files = [("mod.toml", STUDIO_MOD), (path, bytes)];
        let folder = format!("folder-{n}");
        scratch.folder(&folder, &files);
        let packed = scratch.archive(&format!("packed-{n}"), &files);
        for (kind, layer) in [
            (LayerKind::ModFolder, PathBuf::from(&folder)),
            (LayerKind::KjkMod, packed),
        ] {
            let (index, resolver) =
                resolver_for(&scratch, &game_root, &[("studio-files", kind, &layer)]);
            assert_eq!(
                read.from(&index, &resolver).as_deref(),
                Some(expected),
                "{path} read from a {kind:?} layer"
            );
        }
    }
}

/// Of a mod folder and a packed mod that hold the same file, the layer
/// later in the profile's load order wins, whichever kind it is. This holds
/// for a file of `override/` and for a resource of a module.
#[test]
fn folder_and_archive_follow_load_order() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("load-order");
    let game_root = install(&scratch);
    let module = |text: &[u8]| erf(ErfKind::Mod, &[("conv_a", ResType::DLG, text)]);
    fn layer_files<'a>(table: &'a [u8], conv: &'a [u8]) -> [(&'a str, &'a [u8]); 3] {
        [
            ("mod.toml", STUDIO_MOD),
            ("override/shared.2da", table),
            ("modules/001ebo.mod", conv),
        ]
    }
    let (folder_conv, packed_conv) = (module(b"folder-conv"), module(b"packed-conv"));
    scratch.folder("loose", &layer_files(b"2DA V2.0\nfolder", &folder_conv));
    let packed = scratch.archive("packed", &layer_files(b"2DA V2.0\npacked", &packed_conv));
    let folder = (LayerKind::ModFolder, PathBuf::from("loose"), "folder");
    let archive = (LayerKind::KjkMod, packed, "packed");
    for (lower, upper) in [(&folder, &archive), (&archive, &folder)] {
        let (index, resolver) = resolver_for(
            &scratch,
            &game_root,
            &[("lower", lower.0, &lower.1), ("upper", upper.0, &upper.1)],
        );
        let winner = upper.2.as_bytes();
        let table = resolver.read("shared", ResType::TWO_DA).unwrap();
        assert!(table.ends_with(winner), "override file: {} wins", upper.2);
        let conv = Read::Module("conv_a", ResType::DLG)
            .from(&index, &resolver)
            .unwrap();
        assert!(
            conv.starts_with(winner),
            "module resource: {} wins",
            upper.2
        );
    }
}

/// `Resolver::all_modules` lists the install's modules together with the
/// modules a mod folder and a packed mod add under `modules/`. A `_s.rim`
/// half and an archive in a folder below `modules/` are not modules.
#[test]
fn all_modules_lists_mod_modules() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("all-modules");
    let game_root = install(&scratch);
    let module = erf(ErfKind::Mod, &[("conv_a", ResType::DLG, b"conv")]);
    let mod_files = |name: &'static str| {
        [
            ("mod.toml", STUDIO_MOD),
            (name, module.as_slice()),
            ("modules/extra_s.rim", module.as_slice()),
            ("modules/old/stale.mod", module.as_slice()),
        ]
    };
    scratch.folder("loose", &mod_files("modules/new_folder.mod"));
    let packed = scratch.archive("packed", &mod_files("modules/new_packed.mod"));
    let (_, resolver) = resolver_for(
        &scratch,
        &game_root,
        &[
            ("loose", LayerKind::ModFolder, Path::new("loose")),
            ("packed", LayerKind::KjkMod, &packed),
        ],
    );
    assert_eq!(
        resolver.all_modules(),
        ["001ebo", "new_folder", "new_packed"]
    );
}

/// The sample mods of `samples/mods/`.
fn sample_mod(id: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/mods")
        .join(id)
}

/// Everything the record readers read from the mod at `root`: its record
/// files, its text lines, its power shapes, its saber styles and its
/// scripts with their bytes.
fn mod_readout(root: &Path) -> String {
    let scripts = record::mod_scripts(root, Game::Kotor2).map(|scripts| {
        scripts
            .iter()
            .map(|script| (script.resref.clone(), script.rel.clone(), script.read()))
            .collect::<Vec<_>>()
    });
    format!(
        "records {:?}\ntext {:?}\npowers {:?}\nstyles {:?}\nscripts {scripts:?}",
        record::mod_record_files(root),
        record::mod_text_lines(root, "sample"),
        record::mod_power_shapes(root, "sample"),
        record::mod_saber_styles(root, "sample"),
    )
}

/// `kjk mod check --strict` on a profile of two packed sample mods, with
/// power shapes, a lightsaber style and text lines, reports the same as on
/// the same mods as folders. Before, the check listed these files only in
/// folders. A packed mod with `capabilities.powers = true` then got a
/// warning that it has no power files, and a packed Jedi Academy mod with
/// style or text files was not refused.
#[cfg(feature = "rig")]
#[test]
fn mod_check_reads_packed_powers_styles_and_text() {
    approved_tests::init_stage_plugins();
    use kjk::cli_mod::{OutputFormat, exec_check_with_discovery};

    let scratch = Scratch::new("check-packed");
    let no_install = vfs::discover(|_| Some("/nonexistent-kjk-path".to_string()));
    let ids = ["storm-bolt", "desann-tavion-styles"];
    let check = |kind: LayerKind| {
        let mods: Vec<GoldenLayer> = ids
            .iter()
            .map(|id| {
                let path = match kind {
                    LayerKind::KjkMod => {
                        let packed = scratch.path().join(format!("{id}.kjkmod"));
                        let bytes = KjkmArchive::pack_dir(&sample_mod(id), Compression::Store);
                        fs::write(&packed, bytes.unwrap()).unwrap();
                        packed
                    }
                    _ => sample_mod(id),
                };
                (*id, kind, path)
            })
            .collect();
        let path = scratch.path().join(format!("{kind:?}.toml"));
        fs::write(&path, profile(&layers(&mods)).to_toml()).unwrap();
        let (_, report) = exec_check_with_discovery(&path, OutputFormat::Json, true, &no_install);
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        [
            "status",
            "power_shapes",
            "saber_styles",
            "text_lines",
            "warnings",
        ]
        .map(|key| report[key].clone())
    };
    let folders = check(LayerKind::ModFolder);
    assert_eq!(check(LayerKind::KjkMod), folders, "packed and as folders");
    let [status, powers, styles, lines, warnings] = &folders;
    for count in [powers, styles, lines] {
        assert!(count.as_u64() > Some(0), "{folders:?}");
    }
    let warned = warnings.as_array().unwrap();
    assert!(
        (warned.iter()).all(|warning| !warning.as_str().unwrap().contains("files found")),
        "{folders:?}"
    );
    assert_eq!(*status == "ok", warned.is_empty(), "{folders:?}");
}

/// The record files, text lines, power shapes, saber styles and scripts of
/// each sample mod read the same from its folder and from its packed
/// archive. Each sample has at least one of them.
#[test]
fn record_readers_read_packed_mods() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("record-readers");
    let samples = [
        ("desann-tavion-styles", "styles Ok([SaberStyle"),
        ("storm-bolt", "powers Ok([PowerShape"),
        ("sith-bleed", "\"override/sith_bleed.nss\""),
        ("mandalorian-jetpack", "feats.rec.toml"),
    ];
    for (id, expected) in samples {
        let folder = sample_mod(id);
        let packed = scratch.path().join(format!("{id}.kjkmod"));
        fs::write(
            &packed,
            KjkmArchive::pack_dir(&folder, Compression::Store).unwrap(),
        )
        .unwrap();
        let from_folder = mod_readout(&folder);
        assert!(from_folder.contains(expected), "{id}: {from_folder}");
        assert!(!from_folder.contains("Err("), "{id}: {from_folder}");
        assert_eq!(mod_readout(&packed), from_folder, "{id}");
    }
}

/// A journal (`global.jrl`) with one quest for each of `tags`.
fn journal(tags: &[&str]) -> Vec<u8> {
    use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};
    let quest = |tag: &str| GffStruct {
        id: 0,
        fields: vec![GffField {
            label: b"Tag".to_vec(),
            value: GffValue::String(tag.as_bytes().to_vec()),
        }],
    };
    Gff {
        file_type: *b"JRL ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![GffField {
                label: b"Categories".to_vec(),
                value: GffValue::List(tags.iter().map(|tag| quest(tag)).collect()),
            }],
        },
    }
    .write()
}

/// A mod that adds a quest to the journal in `records/quests.rec.toml`.
const QUEST_MOD: &[(&str, &[u8])] = &[
    ("mod.toml", STUDIO_MOD),
    (
        "records/quests.rec.toml",
        br#"
[[records]]
record = "tsl:override/jrl/global"
[records.fields]
Categories = { add = [{ Tag = "kjk_hidden_hangar" }] }
"#,
    ),
];

/// A mod's quests in `records/quests.rec.toml` are read the same from its
/// folder and from its packed archive. The merged journal holds the game's
/// quest and the mod's quest, in that order.
#[test]
fn quests_read_from_a_packed_mod() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("quests");
    let game_root = install(&scratch);
    fs::write(
        game_root.join("override/global.jrl"),
        journal(&["stock_quest"]),
    )
    .unwrap();
    let index = DirIndex::build(&game_root).unwrap();
    let base = Resolver::base(Game::Kotor2, &index, TextureQuality::High).unwrap();
    let manifest =
        record::ModManifest::from_toml(std::str::from_utf8(STUDIO_MOD).unwrap()).unwrap();
    let folder = scratch.folder("quest-folder", QUEST_MOD);
    let packed = scratch.archive("quest-packed", QUEST_MOD);
    for root in [folder, packed] {
        let solved = [record::SolvedMod {
            manifest: manifest.clone(),
            root: root.clone(),
            profile_index: Some(0),
        }];
        let db = record::RecordDB::build(Game::Kotor2, &index, &base, &solved).unwrap();
        let merged = base.with_layer(db.global_layer().expect("the journal is merged"));
        let bytes = merged.read("global", ResType::JRL).unwrap();
        let journal = fmt_odyssey::gff::Gff::parse(&bytes).unwrap();
        let tags: Vec<&[u8]> = journal
            .root
            .list("Categories")
            .iter()
            .filter_map(|quest| quest.bytes("Tag"))
            .collect();
        assert_eq!(
            tags,
            [&b"stock_quest"[..], b"kjk_hidden_hangar"],
            "{}",
            root.display()
        );
    }
}

/// Listing a mod folder's files ends with an error when a link leads back
/// to a folder that holds it, and when the folders nest more than 64 deep.
#[cfg(unix)]
#[test]
fn mod_folder_walk_stops_on_loops_and_depth() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("walk-limits");
    let [looped, deep] = walk_traps(&scratch);
    for (root, expected) in [
        (&looped, "form a loop"),
        (&deep, "more than 64 folders deep"),
    ] {
        let listed = record::ModSource::open(root)
            .unwrap()
            .list_subdir("records", "");
        let error = listed.expect_err("the walk stops");
        assert!(error.contains(expected), "{}: {error}", root.display());
    }
}

/// Two mod folders that a walk must stop in. The first has a link inside
/// `records/` back to `records/`. The second has a file 70 folders deep in
/// `records/`.
#[cfg(unix)]
fn walk_traps(scratch: &Scratch) -> [PathBuf; 2] {
    let looped = scratch.folder(
        "looped",
        &[("mod.toml", STUDIO_MOD), ("records/a.rec.toml", b"")],
    );
    std::os::unix::fs::symlink(looped.join("records"), looped.join("records/again")).unwrap();
    let deep = scratch.folder("deep", &[("mod.toml", STUDIO_MOD)]);
    let deepest = (0..70).fold(deep.join("records"), |dir, n| dir.join(format!("d{n}")));
    fs::create_dir_all(&deepest).unwrap();
    fs::write(deepest.join("z.rec.toml"), b"").unwrap();
    [looped, deep]
}

/// A mod folder whose `records/` folder holds two links, `a` and `b`, to
/// one folder `shared/` of the mod.
#[cfg(unix)]
fn shared_links(scratch: &Scratch) -> PathBuf {
    let root = scratch.folder(
        "shared-links",
        &[
            ("mod.toml", STUDIO_MOD),
            ("records/top.rec.toml", b""),
            ("shared/x.rec.toml", b""),
        ],
    );
    for name in ["a", "b"] {
        std::os::unix::fs::symlink(root.join("shared"), root.join("records").join(name)).unwrap();
    }
    root
}

/// Two links to one folder are not a loop. The walk of a mod folder reads
/// the folder through the first link and skips the second. `kjk mod pack`
/// packs the folder's files once, under their own path.
#[cfg(unix)]
#[test]
fn shared_folder_links_are_read_once() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("shared-links");
    let root = shared_links(&scratch);
    let listed = record::ModSource::open(&root)
        .unwrap()
        .list_subdir("records", "")
        .unwrap();
    assert_eq!(listed, ["records/a/x.rec.toml", "records/top.rec.toml"]);
    let packed = scratch.path().join("shared-links.kjkmod");
    fs::write(
        &packed,
        KjkmArchive::pack_dir(&root, Compression::Store).unwrap(),
    )
    .unwrap();
    let archive = KjkmArchive::open(&packed).unwrap();
    let mut entries: Vec<&str> = archive.entries().iter().map(|e| e.path.as_str()).collect();
    entries.sort();
    assert_eq!(
        entries,
        ["mod.toml", "records/top.rec.toml", "shared/x.rec.toml"]
    );
}

/// Packing a mod folder ends with an error when a link leads back to a
/// folder that holds it, and when the folders nest more than 64 deep.
#[cfg(unix)]
#[test]
fn pack_stops_on_link_loops_and_depth() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("pack-limits");
    let [looped, deep] = walk_traps(&scratch);
    for (root, expected) in [
        (&looped, "form a loop"),
        (&deep, "more than 64 folders deep"),
    ] {
        let packed = KjkmArchive::pack_dir(root, Compression::Store);
        let error = format!("{:?}", packed.expect_err("the walk stops"));
        assert!(error.contains(expected), "{}: {error}", root.display());
    }
}

/// A mod with nothing but controller presets stays out of saves and co-op with
/// what its package leaves out beside it (git's files, earlier packages), and
/// a file that the game would mount counts.
#[test]
fn a_controls_preset_folder_counts_what_it_packs() {
    use record::ModSimImpact::{ClientOnly, SimAffecting};
    let toml = br#"
[mod]
id = "me.pre"
name = "Pre"
version = "1.0.0"
game = "both"
engine_api = "0.5"

[[controls.presets]]
name = "Pre"
about = "Jump on LS."
mode = "jedi_academy"
gamepad = { jump = "LS" }
"#;
    let scratch = Scratch::new("preset-impact");
    let manifest = record::ModManifest::from_toml(std::str::from_utf8(toml).unwrap()).unwrap();
    for (name, path, expected) in [
        ("words", "README.md", ClientOnly),
        ("git", ".gitignore", ClientOnly),
        ("repository", ".git/HEAD", ClientOnly),
        ("packed", "dist/me.pre-1.0.0.kjkmod", ClientOnly),
        ("asset", "override/appearance.2da", SimAffecting),
    ] {
        let files: [(&str, &[u8]); 2] = [("mod.toml", toml), (path, b"x")];
        let folder = scratch.folder(name, &files);
        let impact = record::classify_mod_sim_impact(&manifest, &folder, None);
        assert_eq!(impact, expected, "{path}");
    }
}

/// `game = "both"` is for a mod with nothing but controller presets for other
/// modes. Any section that does something else is refused. The sections that
/// say what the mod needs and where it loads are not.
#[test]
fn a_mod_for_both_games_has_presets_alone() {
    let manifest = |game: &str, in_mod: &str, more: &str| {
        record::ModManifest::from_toml(&format!(
            "[mod]\nid = \"me.pre\"\nname = \"Pre\"\nversion = \"1.0.0\"\ngame = \"{game}\"\nengine_api = \"0.5\"\n{in_mod}\n[[controls.presets]]\nname = \"Pre\"\nabout = \"Jump on LS.\"\nmode = \"jedi_academy\"\ngamepad = {{ jump = \"LS\" }}\n{more}"
        ))
    };
    for (in_mod, more) in [
        ("", "[presentation]\nanim_driver = \"odyssey_native\"\n"),
        ("", "[[provides]]\ninterface = \"a.b@1\"\n"),
        ("", "[streaming]\nmulti_cell = true\n"),
        ("overrides = [\"a.b@1\"]\n", ""),
    ] {
        manifest("k1", in_mod, more).expect("a mod for one game may have it");
        let error = manifest("both", in_mod, more).expect_err("more than presets");
        assert!(error.contains("nothing but"), "{in_mod}{more}: {error}");
    }
    for more in [
        "",
        "[requires]\nmods = [\"me.mode\"]\n",
        "[order]\nafter = [\"me.mode\"]\n",
    ] {
        let both = manifest("both", "", more).expect("presets alone");
        assert_eq!((both.any_game, both.game_key()), (true, "both"), "{more}");
    }
}

/// A combat mode's input has buttons for guns only where the mode has
/// `guns = true`.
#[test]
fn an_inputs_gun_buttons_need_guns() {
    let manifest = |guns: &str| {
        record::ModManifest::from_toml(&format!(
            "[mod]\nid = \"me.mode\"\nname = \"Mode\"\nversion = \"1.0.0\"\ngame = \"k1\"\nengine_api = \"0.5\"\n\n[capabilities]\ninputs = true\nsim_replace = true\n\n[sim]\nreplaces = [\"combat.action\"]\nswitchable = true\n\n[controls]\nset = \"Mode\"\nleaves_out = []\n{guns}\n[inputs.fire]\nname = \"Fire\"\nkind = \"action\"\ntag = 1\ndefault_gamepad = \"RT\"\ndefault_gamepad_guns = \"LB+RB\"\n"
        ))
    };
    for without in ["", "guns = false\n"] {
        let error = manifest(without).expect_err("no guns");
        assert!(error.contains("guns = true"), "{error}");
    }
    manifest("guns = true\n").expect("with guns");
}

/// A mod folder and its packed archive count the same files as simulation
/// files (`vfs::sim_entry`). Both get the same simulation impact from
/// `record::classify_mod_sim_impact` and the same simulation digest of the
/// profile. A file of a simulation type outside `override/`, `modules/`,
/// `lips/` and the mod's top folder does not count, and a `scripts/*.rhai`
/// file does.
#[test]
fn folder_and_archive_count_the_same_sim_files() {
    approved_tests::init_stage_plugins();
    use record::ModSimImpact::{ClientOnly, SimAffecting};
    let scratch = Scratch::new("sim-files");
    let game_root = install(&scratch);
    let manifest =
        record::ModManifest::from_toml(std::str::from_utf8(STUDIO_MOD).unwrap()).unwrap();
    let module = erf(ErfKind::Mod, &[("conv_a", ResType::DLG, b"conv")]);
    let cases: [(&str, &str, &[u8], record::ModSimImpact, bool); 5] = [
        (
            "outside",
            "extra/bleed_table.2da",
            b"2DA V2.0\n",
            ClientOnly,
            false,
        ),
        (
            "texture",
            "override/custom_icon.tga",
            b"icon-bytes",
            ClientOnly,
            false,
        ),
        (
            "override",
            "override/bleed_table.2da",
            b"2DA V2.0\n",
            SimAffecting,
            true,
        ),
        ("module", "modules/001ebo.mod", &module, SimAffecting, true),
        (
            "rhai",
            "scripts/ai.rhai",
            b"fn tick() {}",
            SimAffecting,
            false,
        ),
    ];
    for (name, path, bytes, expected, in_overlay_digest) in cases {
        let files = [("mod.toml", STUDIO_MOD), (path, bytes)];
        let folder = scratch.folder(&format!("{name}-folder"), &files);
        let packed = scratch.archive(&format!("{name}-packed"), &files);
        let mut digests = Vec::new();
        for (kind, root) in [
            (LayerKind::ModFolder, &folder),
            (LayerKind::KjkMod, &packed),
        ] {
            let impact = record::classify_mod_sim_impact(&manifest, root, None);
            assert_eq!(impact, expected, "{name} from a {kind:?} layer");
            let layer = root.strip_prefix(scratch.path()).unwrap();
            let mount = ProfileMount::stage(
                profile(&[("studio-files", kind, layer)]),
                Some(scratch.path()),
                &game_root,
                None,
            )
            .unwrap();
            digests.push(hex(mount
                .sim_content_digest_with(&BTreeMap::new())
                .unwrap()
                .0));
        }
        assert_eq!(digests[0], digests[1], "{name}: the folder and the archive");
        assert_eq!(
            digests[0] != "none",
            in_overlay_digest,
            "{name}: simulation overlay digest"
        );
    }
}

/// A small seeded number generator (xorshift) for the fuzz tests, so every
/// run tries the same damaged files.
struct Noise(u64);

impl Noise {
    /// A number from 0 up to but not including `n`, or 0 when `n` is 0.
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        if n == 0 {
            0
        } else {
            (self.0 % n as u64) as usize
        }
    }
}

/// One seeded change to `bytes`. It flips one to four bits, cuts the file
/// short, splices in up to 16 random bytes, or sets one of the header's
/// counts or offsets to a number far past the end of the file.
fn damage(noise: &mut Noise, bytes: &mut Vec<u8>) {
    match noise.below(4) {
        0 => {
            for _ in 0..1 + noise.below(4) {
                let at = noise.below(bytes.len());
                if let Some(byte) = bytes.get_mut(at) {
                    *byte ^= 1 << noise.below(8);
                }
            }
        }
        1 => bytes.truncate(noise.below(bytes.len() + 1)),
        2 => {
            let at = noise.below(bytes.len() + 1);
            let junk: Vec<u8> = (0..1 + noise.below(16))
                .map(|_| noise.below(256) as u8)
                .collect();
            bytes.splice(at..at, junk);
        }
        _ => {
            let field = 8 + 4 * noise.below(8);
            let huge = [0xF0, 0xFF, 0xFF, 0x7F];
            if let Some(slot) = bytes.get_mut(field..field + 4) {
                slot.copy_from_slice(&huge);
            }
        }
    }
}

/// The module `001ebo` as an ERF and as a RIM, each with three resources.
fn sample_modules() -> [(&'static str, Vec<u8>); 2] {
    let resources: Vec<(String, ResType, Vec<u8>)> = [
        ("conv_a", ResType::DLG, b"conversation".to_vec()),
        ("table", ResType::TWO_DA, b"2DA V2.0\n".to_vec()),
        ("line01", ResType::LIP, b"LIP V1.0".to_vec()),
    ]
    .into_iter()
    .map(|(resref, restype, bytes)| (resref.to_string(), restype, bytes))
    .collect();
    [
        (
            "modules/001ebo.mod",
            write_erf(ErfKind::Mod, &resources).unwrap(),
        ),
        (
            "modules/001ebo.rim",
            fmt_odyssey::rim::write(&resources).unwrap(),
        ),
    ]
}

/// A module read out of a packed mod that is damaged in any of 4,000 seeded
/// ways is either refused or read with every resource inside its bytes. It
/// never makes the reader panic or read past the end.
#[test]
fn damaged_modules_from_archives_are_refused() {
    approved_tests::init_stage_plugins();
    let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
    for (path, module) in sample_modules() {
        let (mut refused, mut read) = (0, 0);
        for seed in 0..2_000 {
            let mut bytes = module.clone();
            for _ in 0..1 + noise.below(3) {
                damage(&mut noise, &mut bytes);
            }
            match vfs::archive::Archive::from_bytes(Path::new(path), &bytes) {
                Ok(archive) => {
                    read += 1;
                    assert_eq!(
                        archive.out_of_bounds().count(),
                        0,
                        "{path}, seed {seed}: an entry runs past the end"
                    );
                }
                Err(_) => refused += 1,
            }
        }
        // The damage reaches both outcomes, so the test checks something.
        assert!(
            refused > 0 && read > 0,
            "{path}: {refused} refused, {read} read"
        );
    }
}

/// A packed mod whose module and lips file are damaged still mounts. The
/// resolver either refuses the damaged file or reads each of its resources
/// without a panic. 64 seeded damaged copies of each are tried.
#[test]
fn damaged_modules_in_a_packed_mod_mount() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("damaged-modules");
    let game_root = install(&scratch);
    let mut noise = Noise(0xD1B5_4A32_D192_ED03);
    let reads = [
        Read::Module("conv_a", ResType::DLG),
        Read::Module("table", ResType::TWO_DA),
        Read::Module("line01", ResType::LIP),
    ];
    for (path, module) in sample_modules() {
        for seed in 0..64 {
            let mut bytes = module.clone();
            damage(&mut noise, &mut bytes);
            let files = [
                ("mod.toml", STUDIO_MOD),
                (path, bytes.as_slice()),
                ("lips/001ebo_loc.mod", bytes.as_slice()),
            ];
            let name = format!("{}-{seed}", path.replace('/', "-"));
            let packed = scratch.archive(&name, &files);
            let (index, resolver) = resolver_for(
                &scratch,
                &game_root,
                &[("studio-files", LayerKind::KjkMod, &packed)],
            );
            for read in reads {
                let _ = read.from(&index, &resolver);
            }
        }
    }
}

/// `kjk mod pack` names the hard limits of a packed mod in its report. For
/// a mod marked `redistributable = true`, it warns about each `.rim` file,
/// `.erf` file and `dialog.tlk`, because the sync of mods between players
/// refuses them. A mod that is not redistributable gets no warning.
#[cfg(feature = "rig")]
#[test]
fn pack_names_limits_and_unsynced_files() {
    approved_tests::init_stage_plugins();
    use kjk::cli_mod::OutputFormat;
    use kjk::cli_mod_pkg::{PackCompression, exec_pack};
    let scratch = Scratch::new("pack-report");
    let manifest = |redistributable: bool| {
        String::from_utf8_lossy(STUDIO_MOD).replace(
            "engine_api = \"0.1\"",
            &format!("engine_api = \"0.1\"\nredistributable = {redistributable}"),
        )
    };
    let cases = [(true, 3), (false, 0)];
    for (redistributable, warnings) in cases {
        let text = manifest(redistributable);
        let dir = scratch.folder(
            &format!("pack-{redistributable}"),
            &[
                ("mod.toml", text.as_bytes()),
                ("modules/new_area.rim", b"RIM V1.0"),
                ("modules/new_area_dlg.erf", b"ERF V1.0"),
                ("dialog.tlk", b"TLK V3.0"),
                ("override/table.2da", b"2DA V2.0\n"),
            ],
        );
        let out = scratch
            .path()
            .join(format!("pack-{redistributable}.kjkmod"));
        let (_, report) = exec_pack(
            &dir,
            Some(&out),
            PackCompression::Store,
            None,
            OutputFormat::Json,
        );
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        assert_eq!(report["status"], "ok", "{report}");
        assert_eq!(report["limits"]["entries"], 8192, "{report}");
        assert_eq!(report["limits"]["path_bytes"], 240, "{report}");
        assert_eq!(
            report["warnings"].as_array().map(Vec::len),
            Some(warnings),
            "redistributable = {redistributable}: {report}"
        );
    }
}

/// An area file that has every kind of entry.
const AREA_FILE: &str = r#"
schema_version = 1
module = "danm13"
own_lights = true
remove = ["box:base.door_block"]

[[prop]]
name = "studio.crate-1"
source = "kotor"
model = "plc_crate01"
position = [8.0, 2.0, 0.0]
yaw = 0.0
scale = 1.0
solid = true
box_low = [-0.5, -0.5, 0.0]
box_high = [0.5, 0.5, 1.0]

[[prop]]
name = "studio.statue"
source = "ja"
model = "models/map_objects/yavin/statue.md3"
position = [2.0, 2.0, 0.0]
yaw = 90.0
scale = 1.5
solid = false

[[panel]]
name = "studio.wall"
texture = "nar_wall03"
position = [12.4, -3.1, 0.0]
size = [1.5, 0.2, 4.0]
yaw = 90.0
tile = 2.0
offset = [0.0, 0.5]
solid = true

[[box]]
name = "studio.ledge-1"
centre = [12.0, 4.0, 2.5]
size = [2.0, 1.0, 0.25]
yaw = 0.0
role = "walkable"

[[link]]
name = "studio.drop-1"
kind = "drop"
from = [10.0, 4.0, 3.0]
to = [12.0, 4.0, 0.0]

[[effect]]
name = "studio.fire"
source = "ja"
effect = "env/fire"
at = [1.0, 1.0, 0.0]

[[light]]
name = "studio.lamp-light"
at = [3.0, 3.0, 2.0]
colour = [1.0, 0.9, 0.8]
radius = 5.0

[[lamp]]
name = "studio.lamp"
model = "m13aa_01a"
mesh = "m13aa_01a_lamp2"
on = "room"
at = [102.5, 64.0, 4.2]
pitch = 45.0

[sun]
at = [0.0, 0.0, 500.0]
colour = [1.0, 1.0, 0.9]
multiplier = 1.0
radius = 1000.0
"#;

/// A new map with a KOTOR room and a Jedi Academy room.
const MAP_FILE: &str = r#"
schema_version = 1
module = "studio_map"
title = "The Hidden Hangar"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 90.0
ja_sky = "textures/skies/hoth"

[module_scripts]
Mod_OnModLoad = "studio_onload"

[[room]]
model = "m13aa_01a"
from = [100.0, 50.0, 0.0]
position = [0.0, 0.0, 0.0]
yaw = 90.0

[[room]]
ja_level = "maps/t1_sour.bsp"
ja_room = "hangar"
from = [0.0, 0.0, 0.0]
position = [20.0, 0.0, 0.0]
dry = true
"#;

/// Two light kinds, one of them no lamp.
const KINDS_FILE: &str = r#"
schema_version = 1

[[kind]]
texture = "plc_comppnl2"
on = "placeable"
form = "faint"
colour = [1.0, 1.0, 1.0]
reach = 3.0
strength = 0.5
cone = 0.2
tint = true
reason = "the panel glows white"

[[kind]]
texture = "plc_bed1"
on = "placeable"
lamp = false
"#;

/// A Jedi Academy level cut into one room and the rest.
const CUT_FILE: &str = r#"
schema_version = 1
level = "maps/t1_sour.bsp"
digest = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881"
rest = "the rest of the level"

[[room]]
name = "hangar"

[[cut]]
room = "hangar"
up = 12.0
down = 1.0
margin = 0.1
points = [[150.0, -110.0, 2.4], [162.0, -110.0, 2.4], [156.0, -95.0, 2.4]]
"#;

/// A replacement in a level file's text: the text to find and what to put
/// in its place.
type Edit = (&'static str, &'static str);

/// A level file kind for the round trip test. `sim_edit` changes the
/// file's simulation part, and `client_edit` changes only what the player
/// sees. Each of `bad` is an edit and a part of the error it must give.
struct LevelCase {
    path: &'static str,
    text: &'static str,
    sim_edit: Option<Edit>,
    client_edit: Option<Edit>,
    bad: &'static [(&'static str, &'static str, &'static str)],
}

const LEVEL_CASES: &[LevelCase] = &[
    LevelCase {
        path: "areas/danm13.toml",
        text: AREA_FILE,
        sim_edit: Some(("size = [2.0, 1.0, 0.25]", "size = [2.0, 1.0, 0.5]")),
        client_edit: Some(("colour = [1.0, 0.9, 0.8]", "colour = [0.2, 0.9, 0.8]")),
        bad: &[
            (
                "position = [8.0, 2.0, 0.0]",
                "position = [nan, 2.0, 0.0]",
                "finite",
            ),
            (
                "size = [2.0, 1.0, 0.25]",
                "size = [2.0, 1.0, 0.01]",
                "under 0.02",
            ),
            ("scale = 1.5", "scale = 30.0", "from 0.05 to 20"),
            (
                "name = \"studio.statue\"",
                "name = \"studio.crate-1\"",
                "two prop entries",
            ),
            ("module = \"danm13\"", "module = \"danm14\"", "file name"),
            ("box:base.door_block", "box:studio.ledge-1", "sets itself"),
            ("radius = 5.0", "radius = inf", "radius must be a finite"),
            (
                "radius = 5.0",
                "radius = 5.0\ncone = -1.0",
                "cone and half at least 0",
            ),
            (
                "radius = 5.0",
                "radius = 5.0\nhalf = -2.0",
                "cone and half at least 0",
            ),
            (
                "colour = [1.0, 0.9, 0.8]",
                "colour = [-1.0, 0.9, 0.8]",
                "cone and half at least 0",
            ),
            (
                "colour = [1.0, 1.0, 0.9]",
                "colour = [-1.0, 1.0, 0.9]",
                "colour and multiplier must be at least 0",
            ),
            (
                "multiplier = 1.0",
                "multiplier = -1.0",
                "colour and multiplier must be at least 0",
            ),
            ("radius = 1000.0", "radius = 1.0", "at least 100 metres"),
            (
                "solid = false",
                "solid = false\nshiny = true",
                "unknown field",
            ),
        ],
    },
    LevelCase {
        path: "maps/studio_map.toml",
        text: MAP_FILE,
        sim_edit: Some(("position = [20.0, 0.0, 0.0]", "position = [21.0, 0.0, 0.0]")),
        client_edit: Some(("skies/hoth", "skies/yavin")),
        bad: &[
            (
                "model = \"m13aa_01a\"",
                "model = \"a_model_name_far_too_long\"",
                "1 to 16",
            ),
            (
                "module = \"studio_map\"",
                "module = \"studio_map_too_long\"",
                "1 to 12",
            ),
            ("entry_facing = 90.0", "entry_facing = inf", "finite"),
            ("ja_room = \"hangar\"", "", "either a model"),
            (
                "ja_level = \"maps/t1_sour.bsp\"",
                "ja_level = \"not-a-bsp\"",
                "is not a level's path",
            ),
        ],
    },
    LevelCase {
        path: "lighting/kinds.toml",
        text: KINDS_FILE,
        sim_edit: None,
        client_edit: Some(("strength = 0.5", "strength = 0.7")),
        bad: &[
            (
                "texture = \"plc_bed1\"",
                "texture = \"PLC_COMPPNL2\"",
                "listed twice",
            ),
            ("form = \"faint\"", "form = \"glow\"", "is not one of"),
            ("reach = 3.0", "reach = 0.0", "reach must be above 0"),
            ("reach = 3.0", "reach = inf", "reach must be a finite"),
            (
                "colour = [1.0, 1.0, 1.0]",
                "colour = [-1.0, 1.0, 1.0]",
                "colour, strength and cone at least 0",
            ),
        ],
    },
    LevelCase {
        path: "ja/cuts/t1_sour.toml",
        text: CUT_FILE,
        sim_edit: Some(("up = 12.0", "up = 13.0")),
        client_edit: None,
        bad: &[
            ("room = \"hangar\"", "room = \"bridge\"", "not listed"),
            (", [156.0, -95.0, 2.4]]", "]", "fewer than three points"),
            ("digest = \"2d71", "digest = \"zz71", "64 hexadecimal"),
            ("maps/t1_sour.bsp", "maps/t2_sour.bsp", "file name"),
            ("maps/t1_sour.bsp", "maps/.bsp", "is not a level's path"),
        ],
    },
];

/// The level file at `path` read from `text`.
fn read_level(path: &str, text: &str) -> Result<level_data::LevelFile, String> {
    let path = level_data::LevelPath::of(path).expect("a level file's path")?;
    level_data::LevelFile::read(&path, text.as_bytes())
}

/// `text` with the first `from` made `to`.
fn edited(text: &str, (from, to): Edit) -> String {
    assert!(text.contains(from), "the sample has {from:?}");
    text.replacen(from, to, 1)
}

/// Each kind of level file reads, writes and reads back the same. Its
/// simulation digest changes with its simulation part and with nothing
/// else. Bad values, a wrong file name and a newer schema are refused with
/// a message that says what is wrong.
#[test]
fn level_files_round_trip_hash_and_refuse() {
    approved_tests::init_stage_plugins();
    for case in LEVEL_CASES {
        let read = |text: &str| read_level(case.path, text);
        let file = read(case.text).unwrap_or_else(|error| panic!("{}: {error}", case.path));
        let written = file.write().expect("the file is written");
        let again = read(&written).unwrap_or_else(|error| panic!("{}: {error}", case.path));
        assert_eq!(again, file, "{}: read back", case.path);
        assert_eq!(
            again.write().unwrap(),
            written,
            "{}: written again",
            case.path
        );
        let digest = file.sim_digest();
        assert_eq!(digest.is_some(), case.sim_edit.is_some(), "{}", case.path);
        if let Some(edit) = case.sim_edit {
            let changed = read(&edited(case.text, edit)).unwrap();
            assert_ne!(changed.sim_digest(), digest, "{}: {edit:?}", case.path);
        }
        if let Some(edit) = case.client_edit {
            let changed = read(&edited(case.text, edit)).unwrap();
            assert_ne!(changed, file, "{}: {edit:?}", case.path);
            assert_eq!(changed.sim_digest(), digest, "{}: {edit:?}", case.path);
        }
        let newer = ("schema_version = 1", "schema_version = 2", "schema_version");
        for &(from, to, expected) in case.bad.iter().chain([&newer]) {
            let error = read(&edited(case.text, (from, to)))
                .expect_err(&format!("{}: {from:?} made {to:?}", case.path));
            assert!(error.contains(expected), "{}: {error}", case.path);
        }
    }
}

/// Paths in `bakes/`, each with whether it is a file a bake folder may
/// hold.
const BAKE_PATHS: &[(&str, bool)] = &[
    ("bakes/danm13/m13aa_01a.klm", true),
    ("bakes/danm13/m13aa_01a.dir.png", true),
    ("bakes/danm13/m13aa_01a.png", true),
    ("bakes/danm13/fill.txt", true),
    ("bakes/danm13/probes-hybrid.txt", true),
    ("bakes/danm13/probes-hybrid.bin", true),
    ("bakes/danm13/stored.txt", true),
    ("bakes/danm13/placeables.txt", true),
    ("bakes/danm13/fingerprint.txt", true),
    ("bakes/danm13/detail-bake.txt", false),
    ("bakes/danm13/bake.toml", false),
    ("bakes/danm13/evil_fill.txt", false),
    ("bakes/danm13/not_props.txt", false),
    ("bakes/danm13/.klm", false),
    ("bakes/danm13/.dir.png", false),
    ("bakes/danm13/.png", false),
    ("bakes//fill.txt", false),
    ("bakes/danm13/deeper/fill.txt", false),
];

/// A bake folder holds the nine files with a fixed name, and files whose
/// name ends in `.klm`, `.png` or `.dir.png` after a name of their own.
#[test]
fn bake_files_are_named_exactly() {
    approved_tests::init_stage_plugins();
    for (path, known) in BAKE_PATHS {
        let read = level_data::LevelPath::of(path).expect("a path in bakes/");
        assert_eq!(read.is_ok(), *known, "{path}: {read:?}");
    }
}

/// A light kind keeps its `reason`, as the PR's `KindEdit` did. The
/// reason does not change the digest of the kinds, which only how the
/// kinds shine changes.
#[test]
fn kind_reason_is_kept_and_not_hashed() {
    approved_tests::init_stage_plugins();
    let digest = |text: &str| {
        let file = level_data::KindsFile::parse(text).unwrap();
        (
            file.kinds[0].reason.clone(),
            level_data::kinds::kinds_digest(&file.kinds),
        )
    };
    let (reason, first) = digest(KINDS_FILE);
    assert_eq!(reason, "the panel glows white");
    let (reason, other) = digest(&KINDS_FILE.replace("glows white", "glows blue"));
    assert_eq!((reason.as_str(), other), ("the panel glows blue", first));
    let (_, brighter) = digest(&KINDS_FILE.replace("strength = 0.5", "strength = 0.7"));
    assert_ne!(brighter, first);
}

/// Jump links of the area file, each the height its end lies above its
/// start, in metres, and whether the check accepts it. A jump may rise at
/// most 1.27 metres, and it may fall any distance.
const JUMPS: &[(f32, bool)] = &[(2.0, false), (1.0, true), (-0.5, true), (-6.0, true)];

/// The check of a jump link refuses only a jump that rises too high.
#[test]
fn jumps_are_limited_only_upward() {
    approved_tests::init_stage_plugins();
    for &(rise, passes) in JUMPS {
        let jump = AREA_FILE.replace("kind = \"drop\"", "kind = \"jump\"");
        let text = jump.replace(
            "to = [12.0, 4.0, 0.0]",
            &format!("to = [12.0, 4.0, {}]", 3.0 + rise),
        );
        assert_ne!(text, jump, "the link's end moves");
        match read_level("areas/danm13.toml", &text) {
            Ok(_) => assert!(passes, "a jump that rises {rise} metres is refused"),
            Err(error) => {
                assert!(!passes, "rise {rise}: {error}");
                assert!(error.contains(&format!("rises {rise} metres")), "{error}");
            }
        }
    }
}

/// kjk's own light kinds (`data/lights/k1.toml` and `tsl.toml`) read as a
/// mod's `lighting/kinds.toml`, so a mod can use the same layout. Each kind
/// is listed once.
#[test]
fn kinds_read_kjks_own_light_data() {
    approved_tests::init_stage_plugins();
    for game in ["k1", "tsl"] {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../data/lights/{game}.toml"));
        let text = format!("schema_version = 1\n{}", fs::read_to_string(path).unwrap());
        let kinds =
            level_data::KindsFile::parse(&text).unwrap_or_else(|error| panic!("{game}: {error}"));
        assert!(
            kinds.kinds.len() > 100,
            "{game}: {} kinds",
            kinds.kinds.len()
        );
    }
}

/// The area file of `danm13` whose entries and fields are `text`.
fn area(text: &str) -> level_data::AreaFile {
    level_data::AreaFile::parse(&format!("schema_version = 1\nmodule = \"danm13\"\n{text}"))
        .unwrap()
}

/// A box of 1 metre each way, named `name`, with `height` as its height.
fn box_entry(name: &str, height: f32) -> String {
    format!(
        "\n[[box]]\nname = \"{name}\"\ncentre = [0.0, 0.0, 0.0]\nsize = [1.0, 1.0, {height:?}]\nyaw = 0.0\n"
    )
}

/// Two mods' area files merge entry by entry. The later mod replaces one
/// box by name, removes another and the sun, keeps the earlier mod's prop
/// and light, and inherits `own_lights`. The merge lists each entry it
/// replaced or removed. Light kinds and maps merge in the same order.
#[test]
fn two_mods_area_files_merge() {
    approved_tests::init_stage_plugins();
    let light = "\n[[light]]\nname = \"base.light\"\nat = [0.0, 0.0, 2.0]\ncolour = [1.0, 1.0, 1.0]\nradius = 4.0\n";
    let prop = "\n[[prop]]\nname = \"base.crate\"\nsource = \"kotor\"\nmodel = \"plc_crate01\"\nposition = [0.0, 0.0, 0.0]\nyaw = 0.0\nscale = 1.0\nsolid = false\n";
    let sun = "\n[sun]\nat = [0.0, 0.0, 500.0]\ncolour = [1.0, 1.0, 1.0]\nmultiplier = 1.0\nradius = 1000.0\n";
    let base = area(&format!(
        "own_lights = true\n{}{}{prop}{light}{sun}",
        box_entry("base.door_block", 2.0),
        box_entry("base.ledge", 1.0),
    ));
    let studio = area(&format!(
        "remove = [\"box:base.door_block\", \"sun\"]\n{}",
        box_entry("base.ledge", 3.0)
    ));
    let merged = level_data::merge_areas([("base", &base), ("studio", &studio)]).unwrap();
    let area = &merged.value;
    let boxes: Vec<(&str, f32)> = area
        .boxes
        .iter()
        .map(|b| (b.name.as_str(), b.size[2]))
        .collect();
    assert_eq!(boxes, [("base.ledge", 3.0)]);
    assert_eq!(area.props, base.props);
    assert_eq!(area.lights, base.lights);
    assert_eq!(area.own_lights, Some(true));
    assert_eq!(area.sun, None);
    let changes: Vec<String> = merged.changes.iter().map(ToString::to_string).collect();
    assert_eq!(
        changes,
        [
            "The mod studio removes box:base.door_block of the mod base in areas/danm13.toml.",
            "The mod studio replaces box:base.ledge of the mod base in areas/danm13.toml.",
            "The mod studio removes sun of the mod base in areas/danm13.toml.",
        ]
    );

    let kinds = |strength: &str| {
        level_data::KindsFile::parse(&KINDS_FILE.replace("strength = 0.5", strength)).unwrap()
    };
    let (first, second) = (kinds("strength = 0.5"), kinds("strength = 0.9"));
    let merged_kinds = level_data::merge_kinds([("base", &first), ("studio", &second)]);
    assert_eq!(merged_kinds.value, second.kinds);
    assert_eq!(merged_kinds.changes.len(), 2, "both kinds are replaced");

    let map = level_data::MapFile::parse(MAP_FILE).unwrap();
    let moved = level_data::MapFile {
        title: "Moved".into(),
        ..map.clone()
    };
    let merged_map =
        level_data::merge_unit("maps/studio_map.toml", [("base", &map), ("studio", &moved)])
            .unwrap();
    assert_eq!(merged_map.value, moved);
    assert_eq!(
        merged_map.changes[0].to_string(),
        "The mod studio replaces maps/studio_map.toml of the mod base."
    );
}

/// The area file of `001ebo` with one light and nothing else.
#[cfg(feature = "rig")]
const LIGHT_AREA: &[u8] = br#"
schema_version = 1
module = "001ebo"

[[light]]
name = "studio.lamp-light"
at = [3.0, 3.0, 2.0]
colour = [1.0, 0.9, 0.8]
radius = 5.0
"#;

/// The `mod.toml` of a TSL mod named `level-mod` that asks for `api` and
/// declares `capabilities` besides `assets`.
#[cfg(feature = "rig")]
fn level_manifest(api: &str, capabilities: &str) -> Vec<u8> {
    format!(
        "[mod]\nid = \"level-mod\"\nname = \"Level Mod\"\nversion = \"1.0.0\"\ngame = \"tsl\"\nengine_api = \"{api}\"\n\n[capabilities]\nassets = true\n{capabilities}\n"
    )
    .into_bytes()
}

/// The area file of `001ebo` with one light and one solid box.
#[cfg(feature = "rig")]
const BOX_AREA: &[u8] = br#"
schema_version = 1
module = "001ebo"

[[light]]
name = "studio.lamp-light"
at = [3.0, 3.0, 2.0]
colour = [1.0, 0.9, 0.8]
radius = 5.0

[[box]]
name = "studio.crate-wall"
centre = [4.0, 0.0, 1.0]
size = [2.0, 0.5, 2.0]
yaw = 0.0
"#;

/// A new map with only a KOTOR room and no Jedi Academy sky.
#[cfg(feature = "rig")]
const KOTOR_MAP: &[u8] = br#"
schema_version = 1
module = "studio_map"
title = "The Hidden Hangar"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 90.0

[[room]]
model = "m13aa_01a"
from = [100.0, 50.0, 0.0]
position = [0.0, 0.0, 0.0]
"#;

/// A new map with only a KOTOR room and a Jedi Academy sky.
#[cfg(feature = "rig")]
const JA_SKY_MAP: &[u8] = br#"
schema_version = 1
module = "studio_map"
title = "The Hidden Hangar"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 90.0
ja_sky = "textures/skies/hoth"

[[room]]
model = "m13aa_01a"
from = [100.0, 50.0, 0.0]
position = [0.0, 0.0, 0.0]
"#;

/// A new map with a Jedi Academy room and no sky.
#[cfg(feature = "rig")]
const JA_ROOM_MAP: &[u8] = br#"
schema_version = 1
module = "studio_map"
title = "The Hidden Hangar"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 90.0

[[room]]
ja_level = "maps/t1_sour.bsp"
ja_room = "hangar"
from = [0.0, 0.0, 0.0]
position = [20.0, 0.0, 0.0]
"#;

/// How `kjk mod check` ends for a mod: it passes and reports the mod as
/// `sim_affecting` or `client_only` with the expected `level_capabilities`,
/// or it refuses the mod with an error that contains the text.
#[cfg(feature = "rig")]
enum Outcome {
    Passes(&'static str, &'static [&'static str]),
    Refused(&'static str),
}

/// A mod for [`level_files_need_api_and_capabilities`]: its engine API,
/// its extra capability lines, its files besides `mod.toml`, and how the
/// check of the mod ends.
#[cfg(feature = "rig")]
struct CapabilityCase {
    api: &'static str,
    capabilities: &'static str,
    files: &'static [(&'static str, &'static [u8])],
    outcome: Outcome,
}

#[cfg(feature = "rig")]
const CAPABILITY_CASES: &[CapabilityCase] = &[
    CapabilityCase {
        api: "0.4",
        capabilities: "areas = true",
        files: &[("areas/001ebo.toml", LIGHT_AREA)],
        outcome: Outcome::Passes("client_only", &["areas"]),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "areas = true",
        files: &[("areas/001ebo.toml", BOX_AREA)],
        outcome: Outcome::Passes("sim_affecting", &["areas"]),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "",
        files: &[("areas/001ebo.toml", LIGHT_AREA)],
        outcome: Outcome::Refused("need the capabilities areas"),
    },
    CapabilityCase {
        api: "0.3",
        capabilities: "",
        files: &[("areas/001ebo.toml", LIGHT_AREA)],
        outcome: Outcome::Refused("need `[mod].engine_api = \"0.4\"` or newer"),
    },
    CapabilityCase {
        api: "0.3",
        capabilities: "areas = true",
        files: &[],
        outcome: Outcome::Refused("`capabilities.areas`, which needs `[mod].engine_api = \"0.4\"`"),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "areas = true",
        files: &[("areas/danm13.toml", AREA_FILE.as_bytes())],
        outcome: Outcome::Refused("need the capabilities ja_assets"),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "areas = true",
        files: &[("areas/notes.txt", b"notes")],
        outcome: Outcome::Refused("the areas/ folder holds only <module>.toml files"),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "lighting = true",
        files: &[("lighting/kinds.toml", KINDS_FILE.as_bytes())],
        outcome: Outcome::Passes("client_only", &["lighting"]),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "",
        files: &[("lighting/kinds.toml", KINDS_FILE.as_bytes())],
        outcome: Outcome::Refused("need the capabilities lighting"),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "lighting = true",
        files: &[("bakes/001ebo/fill.txt", b"1\n")],
        outcome: Outcome::Passes("client_only", &["lighting"]),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "",
        files: &[("bakes/001ebo/fill.txt", b"1\n")],
        outcome: Outcome::Refused("need the capabilities lighting"),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "maps = true",
        files: &[("maps/studio_map.toml", KOTOR_MAP)],
        outcome: Outcome::Passes("sim_affecting", &["maps"]),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "",
        files: &[("maps/studio_map.toml", KOTOR_MAP)],
        outcome: Outcome::Refused("need the capabilities maps"),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "maps = true\nja_assets = true",
        files: &[("maps/studio_map.toml", JA_SKY_MAP)],
        outcome: Outcome::Passes("sim_affecting", &["maps", "ja_assets"]),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "maps = true",
        files: &[("maps/studio_map.toml", JA_SKY_MAP)],
        outcome: Outcome::Refused("need the capabilities ja_assets"),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "maps = true\nja_assets = true",
        files: &[
            ("maps/studio_map.toml", JA_ROOM_MAP),
            ("ja/cuts/t1_sour.toml", CUT_FILE.as_bytes()),
        ],
        outcome: Outcome::Passes("sim_affecting", &["maps", "ja_assets"]),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "maps = true",
        files: &[("maps/studio_map.toml", JA_ROOM_MAP)],
        outcome: Outcome::Refused("need the capabilities ja_assets"),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "ja_assets = true",
        files: &[("ja/cuts/t1_sour.toml", CUT_FILE.as_bytes())],
        outcome: Outcome::Passes("sim_affecting", &["ja_assets"]),
    },
    CapabilityCase {
        api: "0.4",
        capabilities: "",
        files: &[("ja/cuts/t1_sour.toml", CUT_FILE.as_bytes())],
        outcome: Outcome::Refused("need the capabilities ja_assets"),
    },
];

/// `kjk mod check` and the game refuse a mod whose level files need an
/// engine API or a capability the mod does not ask for, and a mod below
/// engine API 0.4 that declares a level capability. An area file with only
/// a light, a `lighting/kinds.toml` file, or a bake leaves the mod
/// client-only. An area file with a box, a map, or a Jedi Academy cut makes
/// it change the simulation. The check of a folder and of the same mod
/// packed come out the same.
#[cfg(feature = "rig")]
#[test]
fn level_files_need_api_and_capabilities() {
    approved_tests::init_stage_plugins();
    use kjk::cli_mod::{OutputFormat, exec_check_with_discovery};
    let scratch = Scratch::new("level-capabilities");
    let no_install = vfs::discover(|_| Some("/nonexistent-kjk-path".to_string()));
    for (n, case) in CAPABILITY_CASES.iter().enumerate() {
        let manifest = level_manifest(case.api, case.capabilities);
        let mut files: Vec<(&str, &[u8])> = vec![("mod.toml", &manifest)];
        files.extend(case.files.iter().copied());
        let folder = scratch.folder(&format!("case-{n}"), &files);
        let (_, report) =
            exec_check_with_discovery(&folder, OutputFormat::Json, false, &no_install);
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        let archive = scratch.archive(&format!("case-{n}"), &files);
        let source = record::ModSource::open(&archive).unwrap();
        let packed = source.manifest().and_then(|manifest| {
            record::check_level_files(&manifest, &source)?;
            Ok(record::classify_mod_sim_impact(&manifest, &archive, None))
        });
        match case.outcome {
            Outcome::Passes(impact, capabilities) => {
                assert_eq!(report["status"], "ok", "case {n}: {report}");
                assert_eq!(report["sim_impact"], impact, "case {n}: {report}");
                assert_eq!(report["level_files"], case.files.len(), "case {n}");
                assert_eq!(
                    report["level_capabilities"],
                    serde_json::json!(capabilities),
                    "case {n}: {report}"
                );
                let packed = packed.expect("the packed mod passes too");
                assert_eq!(serde_json::json!(packed), impact, "case {n}");
            }
            Outcome::Refused(refused) => {
                let error = report["error"].as_str();
                assert!(
                    error.is_some_and(|error| error.contains(refused)),
                    "case {n}: {report}"
                );
                let packed = packed.expect_err("the packed mod is refused too");
                assert!(packed.contains(refused), "case {n}: {packed}");
            }
        }
    }
}

/// Engine API versions compare as numbers, so 0.10 is newer than 0.4.
#[test]
fn engine_api_versions_compare_as_numbers() {
    approved_tests::init_stage_plugins();
    let api = |text| record::EngineApi::parse(text).unwrap();
    assert!(api("0.10") > api("0.4"));
    assert!(api("1.0") > api("0.99"));
    assert_eq!(api("0.4").to_string(), "0.4");
    for bad in ["0", "0.", ".4", "0.4.1", "0.x", "-1.0", "0.+4"] {
        assert_eq!(record::EngineApi::parse(bad), None, "{bad}");
    }
}

/// Paths inside a mod folder, each with whether it is not part of the mod.
const MOD_PATHS: &[(&str, bool)] = &[
    ("override/bleed_table.2da", false),
    ("mod.toml", false),
    ("README.md", false),
    ("CHANGELOG.md", false),
    ("LICENSE", false),
    ("mod.wasm", false),
    ("docs/TEMPLATE.md", false),
    ("ui/dist/reticle.tga", false),
    ("ui/target/reticle.tga", false),
    ("wasm/target/release/mod.wasm", false),
    ("target/release/mod.wasm", true),
    ("Target/", true),
    ("dist/ours-1.0.0.kjkmod", true),
    ("Dist/notes.txt", true),
    ("TEMPLATE.md", true),
    (".gitignore", true),
    (".gitattributes", true),
    ("override/.gitignore", true),
    (".github/workflows/check.yml", true),
    ("__MACOSX/._mod.toml", true),
    ("override/._bleed_table.2da", true),
    (".git/HEAD", true),
    ("wasm/.git", true),
    (".claude/settings.json", true),
    (".kjk-studio/project.toml", true),
    ("areas/.DS_Store", true),
    ("override/Thumbs.db", true),
    ("nav/danm13.ndb", true),
];

/// `vfs::not_part_of_mod` leaves out what `vfs::LEFT_OUT_OF_MODS` lists, and
/// keeps every other path.
#[test]
fn mod_path_filter_names_what_is_not_part_of_a_mod() {
    approved_tests::init_stage_plugins();
    for (path, out) in MOD_PATHS {
        assert_eq!(vfs::not_part_of_mod(path), *out, "{path}");
    }
}

/// The files of a mod folder that are not part of the mod: a kjk Studio
/// project, a git repository, a build folder and a navigation file.
#[cfg(feature = "rig")]
const OUTSIDE_FILES: &[(&str, &[u8])] = &[
    (".kjk-studio/project.toml", b"name = \"first\""),
    (".git/HEAD", b"ref: refs/heads/main"),
    (".git/refs/heads/main", b"1111"),
    ("target/release/mod.wasm", b"build one"),
    ("areas/.DS_Store", b"finder"),
    ("studio.ndb", b"nav one"),
];

/// A change to a mod's `.kjk-studio/project.toml`, a new commit in its
/// `.git/` folder, and a new build leave the profile's digests and the
/// stamp of its mod folders the same. A change to a file of the mod
/// changes them.
#[cfg(feature = "rig")]
#[test]
fn files_outside_the_mod_leave_digests_alone() {
    approved_tests::init_stage_plugins();
    use kjk_game::installs::open_with_profile_in_store;
    use kjk_game::profile::LoadedProfile;

    let scratch = Scratch::new("outside-files");
    let game_root = install(&scratch);
    let discovery = discovery_of(Game::Kotor2, &game_root);
    let mut files = sim_mod_files();
    files.extend(OUTSIDE_FILES.iter().copied());
    let folder = scratch.folder("sith-bleed", &files);
    let mods = [("sith-bleed", LayerKind::ModFolder, Path::new("sith-bleed"))];
    let mut opens = 0;
    let mut digests = || {
        let mount =
            ProfileMount::stage(profile(&mods), Some(scratch.path()), &game_root, None).unwrap();
        let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();
        // A new store each time, so no open reuses an earlier one.
        opens += 1;
        let store = store::Store::at(scratch.path().join(format!("store-{opens}")));
        let install =
            open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store).unwrap();
        [
            hex(mount.content_digest().unwrap()),
            hex(mount.sim_content_digest_with(&BTreeMap::new()).unwrap().0),
            hex(install.full_profile_digest()),
            hex(install.sim_profile_digest()),
            hex(Some(vfs::profile::mod_folders_stamp([folder.as_path()]))),
        ]
    };
    let before = digests();
    let changed: &[(&str, &[u8])] = &[
        (".kjk-studio/project.toml", b"name = \"second\""),
        (".git/refs/heads/main", b"2222"),
        (".git/objects/22/22", b"a commit"),
        ("target/release/mod.wasm", b"build two"),
        ("studio.ndb", b"nav two"),
    ];
    for (path, bytes) in changed {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    assert_eq!(digests(), before);
    fs::write(
        folder.join("override/bleed_table.2da"),
        b"2DA V2.0\nchanged",
    )
    .unwrap();
    let after = digests();
    for (n, (old, new)) in before.iter().zip(&after).enumerate() {
        assert_ne!(old, new, "digest {n} follows the mod's own files");
    }
}

/// `kjk mod pack` leaves out a file that a link inside the mod leads to
/// when the file is not part of the mod. The link
/// `override/link.2da` leads to `.kjk-studio/project.toml`, which the pack
/// would store under its resolved path. The packed mod passes
/// `kjk mod verify`.
#[cfg(all(unix, feature = "rig"))]
#[test]
fn pack_leaves_out_links_to_what_is_not_part_of_a_mod() {
    approved_tests::init_stage_plugins();
    use kjk::cli_mod::OutputFormat;
    use kjk::cli_mod_pkg::{PackCompression, exec_pack, exec_verify};

    let scratch = Scratch::new("pack-linked-outside");
    let mut files = sim_mod_files();
    files.push((".kjk-studio/project.toml", b"name = \"x\""));
    let folder = scratch.folder("linked", &files);
    std::os::unix::fs::symlink(
        folder.join(".kjk-studio/project.toml"),
        folder.join("override/link.2da"),
    )
    .unwrap();
    let out = scratch.path().join("linked.kjkmod");
    let format = OutputFormat::Json;
    let (_, report) = exec_pack(&folder, Some(&out), PackCompression::Store, None, format);
    assert!(report.contains("\"status\":\"ok\""), "{report}");
    let archive = KjkmArchive::open(&out).unwrap();
    let entries: Vec<&str> = archive.entries().iter().map(|e| e.path.as_str()).collect();
    assert_eq!(entries, ["mod.toml", "override/bleed_table.2da"]);
    let verified = exec_verify(&out, None, None, false, format).1;
    assert!(!verified.contains("not part of a mod"), "{verified}");
}

/// `kjk mod pack` leaves out the files that are not part of the mod, and
/// the build folder of a Rust crate kept inside the mod. `kjk mod verify`
/// refuses an archive with a `.kjk-studio/` entry.
#[cfg(feature = "rig")]
#[test]
fn pack_and_verify_leave_out_what_is_not_part_of_a_mod() {
    approved_tests::init_stage_plugins();
    use kjk::cli_mod::OutputFormat;
    use kjk::cli_mod_pkg::{PackCompression, exec_pack, exec_verify};
    let scratch = Scratch::new("pack-outside");
    let mut files = sim_mod_files();
    files.extend(OUTSIDE_FILES.iter().copied());
    files.extend([
        ("ui/target/reticle.tga", &b"reticle"[..]),
        ("wasm/Cargo.toml", b"[package]"),
        ("wasm/target/release/mod.wasm", b"build"),
    ]);
    let folder = scratch.folder("packed", &files);
    let out = scratch.path().join("packed.kjkmod");
    let (_, report) = exec_pack(
        &folder,
        Some(&out),
        PackCompression::Store,
        None,
        OutputFormat::Json,
    );
    assert!(report.contains("\"status\":\"ok\""), "{report}");
    let archive = KjkmArchive::open(&out).unwrap();
    let entries: Vec<&str> = archive.entries().iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        entries,
        [
            "mod.toml",
            "override/bleed_table.2da",
            "ui/target/reticle.tga",
            "wasm/cargo.toml"
        ]
    );

    let verify = |name: &str, entries: &[(&str, &[u8])]| {
        let files: Vec<(String, Vec<u8>)> = entries
            .iter()
            .map(|(path, bytes)| (path.to_string(), bytes.to_vec()))
            .collect();
        let path = scratch.path().join(name);
        fs::write(
            &path,
            KjkmArchive::pack_entries(&files, Compression::Store).unwrap(),
        )
        .unwrap();
        exec_verify(&path, None, None, false, OutputFormat::Json).1
    };
    let clean = verify("clean.kjkmod", &sim_mod_files());
    assert!(!clean.contains("not part of a mod"), "{clean}");
    let mut studio = sim_mod_files();
    studio.push((".kjk-studio/project.toml", b"name = \"x\""));
    let refused = verify("studio.kjkmod", &studio);
    assert!(
        refused.contains("not part of a mod, such as .kjk-studio/project.toml"),
        "{refused}"
    );
}

/// A mod with an area file and a table in `override/` has the same
/// `sim_profile_digest` as a folder and packed. When the packed mod's light
/// changes, `sim_profile_digest` stays the same and `full_profile_digest`
/// changes. When the packed mod's collision box changes, `sim_profile_digest`
/// changes too (`areas_sim`).
#[cfg(feature = "rig")]
#[test]
fn level_mod_folder_and_archive_share_sim_digest() {
    approved_tests::init_stage_plugins();
    use kjk_game::installs::open_with_profile_in_store;
    use kjk_game::profile::LoadedProfile;

    let scratch = Scratch::new("level-sim-digest");
    let discovery = discovery_of(Game::Kotor2, &install(&scratch));
    let manifest = level_manifest("0.4", "areas = true");
    let brighter = String::from_utf8_lossy(BOX_AREA).replace("radius = 5.0", "radius = 9.0");
    let moved_box = String::from_utf8_lossy(BOX_AREA)
        .replace("centre = [4.0, 0.0, 1.0]", "centre = [7.0, 0.0, 1.0]");
    assert_ne!(moved_box.as_bytes(), BOX_AREA);
    let files = |area: &'static [u8]| -> Vec<(&str, &[u8])> {
        vec![
            ("mod.toml", &manifest),
            ("override/bleed_table.2da", b"2DA V2.0\n"),
            ("areas/001ebo.toml", area),
        ]
    };
    let brighter: &'static [u8] = Box::leak(brighter.into_bytes().into_boxed_slice());
    let moved_box: &'static [u8] = Box::leak(moved_box.into_bytes().into_boxed_slice());
    scratch.folder("level-folder", &files(BOX_AREA));
    scratch.archive("level-packed", &files(BOX_AREA));
    scratch.archive("level-brighter", &files(brighter));
    scratch.archive("level-moved-box", &files(moved_box));
    let layers = [
        ("level-folder", LayerKind::ModFolder),
        ("level-packed.kjkmod", LayerKind::KjkMod),
        ("level-brighter.kjkmod", LayerKind::KjkMod),
        ("level-moved-box.kjkmod", LayerKind::KjkMod),
    ];
    let digests: Vec<(String, String)> = layers
        .iter()
        .enumerate()
        .map(|(n, (path, kind))| {
            let mods = [("level-mod", *kind, Path::new(path))];
            let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();
            let store = store::Store::at(scratch.path().join(format!("store-{n}")));
            let install =
                open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store)
                    .unwrap();
            (
                hex(install.sim_profile_digest()),
                hex(install.full_profile_digest()),
            )
        })
        .collect();
    let [folder, packed, brighter, moved_box] = &digests[..] else {
        unreachable!("four layers")
    };
    assert_ne!(folder.0, "none", "the mod changes the simulation");
    assert_eq!(folder.0, packed.0, "a folder and its archive");
    assert_eq!(
        packed.0, brighter.0,
        "a light is not part of the simulation"
    );
    assert_ne!(packed.1, brighter.1, "a light is part of the full digest");
    assert_ne!(
        packed.0, moved_box.0,
        "a changed box changes the simulation digest"
    );
}

/// A mod's compiled scripts and its script sources are part of the
/// profile's simulation digest, because the game compiles a mod's sources
/// itself. A script's debug notes (`*.ndb`) and a `.git/` folder are not.
/// This replaces the PR's `level_edit_compared_scripts`.
#[test]
fn sim_digest_covers_mod_scripts() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("sim-scripts");
    let game_root = install(&scratch);
    let folder = scratch.folder("scripted", &[("mod.toml", SIM_MOD)]);
    let mods = [("scripted", LayerKind::ModFolder, Path::new("scripted"))];
    let digest = || {
        let mount =
            ProfileMount::stage(profile(&mods), Some(scratch.path()), &game_root, None).unwrap();
        hex(mount.sim_content_digest_with(&BTreeMap::new()).unwrap().0)
    };
    // Each step writes one file, and says whether the digest changes.
    let steps: &[(&str, &[u8], bool)] = &[
        ("kje_a.ncs", b"one", true),
        ("kje_a.nss", b"void main() {}", true),
        ("kje_a.ndb", b"notes", false),
        (".git/objects/12/34", b"a commit", false),
        ("kje_a.ncs", b"two", true),
        ("override/kje_b.ncs", b"two", true),
    ];
    let mut last = digest();
    for (path, bytes, changes) in steps {
        let path_on_disk = folder.join(path);
        fs::create_dir_all(path_on_disk.parent().unwrap()).unwrap();
        fs::write(path_on_disk, bytes).unwrap();
        let now = digest();
        assert_eq!(now != last, *changes, "{path}");
        last = now;
    }
}

/// One install open reads each packed mod from disk once
/// (`vfs::kjkm::opens_of`), however many readers read its files. The
/// sample mod has records, a lightsaber style, text lines and UI files.
/// Loading the profile reads it, and the install open reads it from the
/// profile. Before, loading the profile read it 3 times, and the whole
/// open read it 11 times.
#[cfg(feature = "rig")]
#[test]
fn install_open_reads_a_packed_mod_once() {
    approved_tests::init_stage_plugins();
    use kjk_game::installs::open_with_profile_in_store;
    use kjk_game::profile::LoadedProfile;

    let scratch = Scratch::new("archive-opens");
    let discovery = discovery_of(Game::Kotor2, &install(&scratch));
    let packed = scratch.path().join("styles.kjkmod");
    let folder = sample_mod("desann-tavion-styles");
    let bytes = KjkmArchive::pack_dir(&folder, Compression::Store).unwrap();
    fs::write(&packed, bytes).unwrap();
    let mods = [("styles", LayerKind::KjkMod, Path::new("styles.kjkmod"))];
    let loaded = LoadedProfile::from_profile(profile(&mods), Some(scratch.path())).unwrap();
    assert_eq!(vfs::kjkm::opens_of(&packed), 1, "loading the profile");
    let store = store::Store::at(scratch.path().join("store"));
    let install =
        open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store).unwrap();
    assert!(install.sim_profile_digest().is_some());
    assert!(install.full_profile_digest().is_some());
    assert_eq!(vfs::kjkm::opens_of(&packed), 1, "the whole install open");
}
