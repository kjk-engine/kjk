//! Baseline probes for the kjk Studio port (`docs/pr767-port/MASTER-PLAN.md`,
//! section 8, check 9). They are not scenarios and assert nothing about the
//! values they print. `docs/pr767-port/tools/record-baselines.sh` runs them on
//! the base commit and keeps their output. `compare-baselines.sh` runs them
//! again on a later checkout and reports every line that changed.
//!
//! `profile_digests` rebuilds the fixtures of `phase3_handshake` (an install, a
//! sim mod, a client-only mod, stacked module archives and `lips/*.mod`
//! archives) and prints the digest that each one makes. The port changes how
//! `vfs::profile` and the mod layers hash data. These lines show whether a
//! milestone changed a digest that the stack already pins for co-op joins.
//!
//! Every test here is `#[ignore]`d so that a plain `--features rig` run skips
//! it. Run them with
//! `cargo test -p approved_tests --features rig --test rig studio_baselines:: -- --ignored --nocapture`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use fmt_odyssey::erf::{ErfKind, write as write_erf};
use record::{ModManifest, SolvedMod};
use vfs::fingerprint::fingerprint;
use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
use vfs::{DirIndex, Game, WorkshopFolder};

/// A scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("kjk-studio-baselines-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// A folder `name` holding `files` (relative path and bytes).
    fn folder(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let root = self.0.join(name);
        for (path, bytes) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        root
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The smallest install `phase3_handshake` builds (`make_install`).
const INSTALL: [(&str, &[u8]); 4] = [
    ("chitin.key", b"KEY V1  "),
    ("data/models.bif", b"BIFFV1  "),
    ("modules/end_m01aa.rim", b"RIM V1.0"),
    ("override/base.2da", b"2DA V2.0\n"),
];

const SIM_MOD: &[u8] = br#"
[mod]
id = "sith-bleed"
name = "Sith Bleed"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
inputs = true
components = true

[inputs.pulse]
name = "Blood Pulse"
default_key = "F6"
kind = "action"
tag = 7
during_pause = true

[components.bleed]
size = 8
sync = "all_peers"
"#;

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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn line(name: &str, digest: Option<[u8; 32]>) {
    println!(
        "profile-digest {name} {}",
        digest.map_or_else(|| "none".to_string(), |digest| hex(&digest))
    );
}

/// An install with `extra` files added, fingerprinted as K1.
fn install_digests(scratch: &Scratch, name: &str, extra: &[(&str, &[u8])]) {
    let files: Vec<(&str, &[u8])> = INSTALL.iter().chain(extra).copied().collect();
    let root = scratch.folder(name, &files);
    let print = fingerprint(Game::Kotor1, &DirIndex::build(&root).unwrap(), None).unwrap();
    line(&format!("install/{name}/world"), Some(print.world().digest));
    line(
        &format!("install/{name}/sim_world"),
        Some(print.sim_world().digest),
    );
}

/// The sim digest of a TSL profile whose layers are mod folders, lowest
/// first, over the smallest install.
fn profile_digest(game_root: &Path, layers: &[(&str, &Path)]) -> Option<[u8; 32]> {
    let profile = Profile {
        schema_version: 1,
        name: "baseline".into(),
        game: Game::Kotor2,
        rules_override: None,
        layers: layers
            .iter()
            .map(|(name, dir)| ProfileLayer {
                name: (*name).into(),
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(dir.to_path_buf()),
                namespace: None,
                hidden_files: Vec::new(),
            })
            .collect(),
        foundation: Default::default(),
        manager: Default::default(),
    };
    let mount = ProfileMount::stage(profile, None, game_root, None).unwrap();
    mount.sim_content_digest_with(&BTreeMap::new()).unwrap().0
}

fn erf(entries: &[(&str, ResType, &[u8])]) -> Vec<u8> {
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, kind, bytes)| ((*name).into(), *kind, bytes.to_vec()))
        .collect();
    write_erf(ErfKind::Mod, &entries).unwrap()
}

#[test]
#[ignore = "a baseline probe, run by docs/pr767-port/tools/record-baselines.sh"]
fn profile_digests() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new();

    // `Fingerprint::world` and `sim_world` of the install, alone and with
    // each override file `sim_world_ignores_pixel_tga_...` adds.
    install_digests(&scratch, "plain", &[]);
    for (name, path, bytes) in [
        ("tga", "override/hd_wall.tga", &b"tga-pixels-hd"[..]),
        ("txi_default", "override/hd_wall.txi", b"blending default\n"),
        (
            "txi_additive",
            "override/hd_wall.txi",
            b"blending additive\n",
        ),
        ("mdl", "override/room.mdl", b"sim-payload"),
        ("lyt", "override/area.lyt", b"sim-payload"),
    ] {
        install_digests(&scratch, name, &[(path, bytes)]);
    }

    // Two Workshop items of textures (`workshop_texture_order_...`).
    let game_root = scratch.folder("game", &INSTALL);
    let ws1 = scratch.folder("ws1", &[("override/shared_tex.tga", b"pack-1")]);
    let ws2 = scratch.folder("ws2", &[("override/shared_tex.tga", b"pack-2")]);
    let workshop = DirIndex::build(&game_root).unwrap().with_workshop(
        [(1001, &ws1), (2002, &ws2)]
            .into_iter()
            .map(|(id, dir)| WorkshopFolder {
                id,
                files: DirIndex::build(dir).unwrap(),
            })
            .collect(),
    );
    let print = fingerprint(Game::Kotor1, &workshop, None).unwrap();
    line("install/workshop/sim_world", Some(print.sim_world().digest));

    // The sim mod and the client-only mod of
    // `client_only_mod_before_sim_mod_...`, with their input and component
    // digests.
    let sim_mod = scratch.folder(
        "sith_bleed",
        &[
            ("mod.toml", SIM_MOD),
            ("override/bleed_table.2da", b"2DA V2.0\n"),
        ],
    );
    let client_mod = scratch.folder(
        "hud_pack",
        &[
            ("mod.toml", CLIENT_MOD),
            ("override/custom_icon.tga", b"icon-bytes"),
            ("ui/tokens.json", b"{}"),
        ],
    );
    let solved = [SolvedMod {
        manifest: ModManifest::from_file(&sim_mod.join("mod.toml")).unwrap(),
        root: sim_mod.clone(),
        profile_index: Some(0),
    }];
    let inputs = session::mod_hooks::resolve_inputs(&solved).unwrap();
    let components = session::mod_hooks::resolve_components(&solved).unwrap();
    line("mod_hooks/sith_bleed/inputs", Some(inputs.digest()));
    line(
        "mod_hooks/sith_bleed/components",
        Some(session::mod_hooks::components_digest(&components)),
    );

    // Stacked and single-copy module archives and `lips/*.mod`
    // (`stacked_module_archives_refuse_join_...`).
    let dlg_host = erf(&[("conv_a", ResType::DLG, b"host-conversation")]);
    let dlg_guest = erf(&[("conv_a", ResType::DLG, b"guest-different-conversation")]);
    let dlg_top = erf(&[("conv_b", ResType::DLG, b"shared-top-layer")]);
    let pure_lip = erf(&[("line01", ResType::LIP, b"LIP V1.0")]);
    let smuggled_dlg = erf(&[
        ("line01", ResType::LIP, b"LIP V1.0"),
        ("sneaky", ResType::DLG, b"GFF-DLG"),
    ]);
    let mut folders: BTreeMap<&str, PathBuf> = BTreeMap::new();
    for (name, path, bytes) in [
        ("mod_host", "modules/001ebo.mod", &dlg_host[..]),
        ("mod_guest", "modules/001ebo.mod", &dlg_guest),
        ("mod_top", "modules/001ebo.mod", &dlg_top),
        ("dlg_host", "modules/001ebo_dlg.erf", &dlg_host),
        ("dlg_guest", "modules/001ebo_dlg.erf", &dlg_guest),
        ("dlg_top", "modules/001ebo_dlg.erf", &dlg_top),
        ("rim_a", "modules/001ebo.rim", b"RIM V1.0 lower-a"),
        ("rim_top", "modules/001ebo.rim", b"RIM V1.0 top-winner"),
        ("s_rim_a", "modules/001ebo_s.rim", b"RIM V1.0 lower-a"),
        ("s_rim_top", "modules/001ebo_s.rim", b"RIM V1.0 top-winner"),
        ("lip_only", "lips/001ebo_loc.mod", &pure_lip),
        ("lip_sim", "lips/001ebo_loc.mod", &smuggled_dlg),
    ] {
        folders.insert(name, scratch.folder(name, &[(path, bytes)]));
    }
    folders.insert("sith_bleed", sim_mod);
    folders.insert("hud_pack", client_mod);
    for layers in [
        &["sith_bleed"][..],
        &["hud_pack"],
        &["hud_pack", "sith_bleed"],
        &["mod_host", "mod_top"],
        &["mod_guest", "mod_top"],
        &["dlg_host", "dlg_top"],
        &["dlg_guest", "dlg_top"],
        &["rim_a", "rim_top"],
        &["s_rim_a", "s_rim_top"],
        &["lip_only"],
        &["lip_sim"],
    ] {
        let named: Vec<(&str, &Path)> = layers
            .iter()
            .map(|name| (*name, folders[name].as_path()))
            .collect();
        line(
            &format!("profile/{}", layers.join("+")),
            profile_digest(&game_root, &named),
        );
    }
}
