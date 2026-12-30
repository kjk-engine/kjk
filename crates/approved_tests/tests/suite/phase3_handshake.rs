//! Phase 3.0 verification suite: sim-only multiplayer join check, default-strict
//! `is_sim_restype`, `Fingerprint::sim_world`, additive-TXI detection, compact
//! `sim_mod_index` invariance under client-only mods, `PROF` v1/v2 replay
//! compatibility, and duel `allow_client_mods` policy.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fmt_odyssey::{ResType, is_sim_restype};
use net::handshake::{ClientModsSummary, Credentials, GameFingerprint, Refusal};
use net::wire::{COOKIE_LEN, Handshake, PROOF_LEN, Reader};
use record::{ModManifest, ModSimImpact, SolvedMod, classify_mod_sim_impact, sim_mod_index_map};
use sim::{Recorder, Recording, SimWorld, WorldConfig};
use vfs::fingerprint::{Fingerprint, fingerprint};
use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
use vfs::{DirIndex, Game, WorkshopFolder};

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kjk-phase3-handshake-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn restype_classification_is_exhaustive_and_default_strict() {
    approved_tests::init_stage_plugins();
    let presentation = [
        ResType::TGA,
        ResType::TPC,
        ResType::TXI,
        ResType::TXB,
        ResType::DDS,
        ResType::BMP,
        ResType::PLT,
        ResType::GUI,
        ResType::FNT,
        ResType::DFT,
        ResType::WAV,
        ResType::BMU,
        ResType::MPG,
        ResType::SSF,
        ResType::LIP,
        ResType::BIK,
        ResType::MVE,
        ResType::TXT,
        ResType::INI,
        ResType::GIC,
        ResType::LTR,
        ResType::ITP,
    ];
    let must_be_sim = [
        ResType::MDL,
        ResType::MDX,
        ResType::LYT,
        ResType::VIS,
        ResType::TWO_DA,
        ResType::NCS,
        ResType::NSS,
        ResType::WOK,
        ResType::DWK,
        ResType::PWK,
        ResType::BWM,
        ResType::KEY,
        ResType::BIF,
        ResType::ERF,
        ResType::RIM,
        ResType::MOD,
        ResType::HAK,
        ResType::SAV,
        ResType::ARE,
        ResType::IFO,
        ResType::GIT,
        ResType::PTH,
        ResType::UTC,
        ResType::UTD,
        ResType::UTE,
        ResType::UTG,
        ResType::UTI,
        ResType::UTM,
        ResType::UTP,
        ResType::UTS,
        ResType::UTT,
        ResType::UTW,
        ResType::DLG,
        ResType::FAC,
        ResType::JRL,
        ResType::BIC,
        ResType::GFF,
        ResType::RES,
        ResType::NWM,
    ];

    for &(rt, ext) in ResType::ALL_NAMED {
        let sim = is_sim_restype(rt);
        assert_eq!(
            sim,
            !rt.is_presentation_only(),
            "inconsistent classification for {ext} ({rt})"
        );
        if presentation.contains(&rt) {
            assert!(!sim, "{ext} should be presentation-only");
        } else {
            assert!(sim, "{ext} should default to sim-affecting");
        }
    }
    for rt in must_be_sim {
        assert!(is_sim_restype(rt), "{rt} must be sim-affecting");
    }
    assert!(
        is_sim_restype(ResType(65_000)),
        "unknown future ResType must default to sim-affecting"
    );
}

fn make_install(root: &Path) -> DirIndex {
    write(&root.join("chitin.key"), b"KEY V1  ");
    write(&root.join("data/models.bif"), b"BIFFV1  ");
    write(&root.join("modules/end_m01aa.rim"), b"RIM V1.0");
    write(&root.join("override/base.2da"), b"2DA V2.0\n");
    DirIndex::build(root).unwrap()
}

fn fp_for(root: &Path) -> Fingerprint {
    let index = DirIndex::build(root).unwrap();
    fingerprint(Game::Kotor1, &index, None).unwrap()
}

#[test]
fn sim_world_ignores_pixel_tga_and_catches_mdl_lyt_and_additive_txi() {
    approved_tests::init_stage_plugins();
    let tmp = TempDir::new("sim_world");
    let host_root = tmp.path().join("host");
    let guest_root = tmp.path().join("guest");
    make_install(&host_root);
    make_install(&guest_root);

    let host_fp = fp_for(&host_root);
    assert_eq!(host_fp.sim_world(), fp_for(&guest_root).sim_world());

    // 1. Pixel-only TGA override on guest: world() changes (local cache), sim_world() stays equal!
    write(&guest_root.join("override/hd_wall.tga"), b"tga-pixels-hd");
    let guest_tga_fp = fp_for(&guest_root);
    assert_ne!(host_fp.world(), guest_tga_fp.world());
    assert_eq!(host_fp.sim_world(), guest_tga_fp.sim_world());

    // 2. Non-additive TXI on guest: sim_world() still equal.
    write(
        &guest_root.join("override/hd_wall.txi"),
        b"blending default\n",
    );
    assert_eq!(host_fp.sim_world(), fp_for(&guest_root).sim_world());

    // 3. Flipping TXI to `blending additive`: both world() AND sim_world() change!
    write(
        &guest_root.join("override/hd_wall.txi"),
        b"blending additive\n",
    );
    let guest_add_fp = fp_for(&guest_root);
    assert_ne!(host_fp.world(), guest_add_fp.world());
    assert_ne!(host_fp.sim_world(), guest_add_fp.sim_world());
    assert_eq!(guest_add_fp.additive_txi_diffs.get("hd_wall"), Some(&true));

    // Remove additive TXI, verify mdl / mdx / lyt / vis all alter sim_world().
    fs::remove_file(guest_root.join("override/hd_wall.txi")).unwrap();
    assert_eq!(host_fp.sim_world(), fp_for(&guest_root).sim_world());

    for file in ["room.mdl", "room.mdx", "area.lyt", "area.vis"] {
        let p = guest_root.join("override").join(file);
        write(&p, b"sim-payload");
        assert_ne!(
            host_fp.sim_world(),
            fp_for(&guest_root).sim_world(),
            "{file} in override/ must alter sim_world"
        );
        fs::remove_file(&p).unwrap();
    }
}

#[test]
fn workshop_texture_order_does_not_alter_sim_world() {
    approved_tests::init_stage_plugins();
    let tmp = TempDir::new("workshop");
    let a = tmp.path().join("install_a");
    let b = tmp.path().join("install_b");
    make_install(&a);
    make_install(&b);

    let ws1 = tmp.path().join("ws1");
    let ws2 = tmp.path().join("ws2");
    write(&ws1.join("override/shared_tex.tga"), b"pack-1");
    write(&ws2.join("override/shared_tex.tga"), b"pack-2");

    let base_a = DirIndex::build(&a).unwrap().with_workshop(vec![
        WorkshopFolder {
            id: 1001,
            files: DirIndex::build(&ws1).unwrap(),
        },
        WorkshopFolder {
            id: 2002,
            files: DirIndex::build(&ws2).unwrap(),
        },
    ]);
    let base_b = DirIndex::build(&b).unwrap().with_workshop(vec![
        WorkshopFolder {
            id: 2002,
            files: DirIndex::build(&ws2).unwrap(),
        },
        WorkshopFolder {
            id: 1001,
            files: DirIndex::build(&ws1).unwrap(),
        },
    ]);

    let fp_a = fingerprint(Game::Kotor1, &base_a, None).unwrap();
    let fp_b = fingerprint(Game::Kotor1, &base_b, None).unwrap();
    // Both Workshop items contain only presentation textures, so sim_world() matches
    // regardless of subscription order.
    assert_eq!(fp_a.sim_world(), fp_b.sim_world());
}

#[test]
fn client_only_mod_before_sim_mod_keeps_sim_mod_index_and_digest_identical() {
    approved_tests::init_stage_plugins();
    let tmp = TempDir::new("client_before_sim");
    let game_root = tmp.path().join("game");
    make_install(&game_root);

    let client_mod_dir = tmp.path().join("mods/hud_pack");
    write(
        &client_mod_dir.join("mod.toml"),
        br#"
[mod]
id = "hud-pack"
name = "HUD Pack"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
ui = true
assets = true
"#,
    );
    write(
        &client_mod_dir.join("override/custom_icon.tga"),
        b"icon-bytes",
    );
    write(&client_mod_dir.join("ui/tokens.json"), b"{}");
    write(&client_mod_dir.join("README.md"), b"client-only docs");

    let sim_mod_dir_host = tmp.path().join("mods/sith_bleed_host");
    let sim_mod_dir_guest = tmp.path().join("mods/sith_bleed_guest");
    let sim_manifest = br#"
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
    for dir in [&sim_mod_dir_host, &sim_mod_dir_guest] {
        write(&dir.join("mod.toml"), sim_manifest);
        write(&dir.join("override/bleed_table.2da"), b"2DA V2.0\n");
    }
    // Guest edits README.md and wasm/src/lib.rs inside the sim mod folder.
    write(&sim_mod_dir_host.join("README.md"), b"host readme");
    write(&sim_mod_dir_guest.join("README.md"), b"guest edited readme");
    write(&sim_mod_dir_guest.join("wasm/src/lib.rs"), b"// edited src");

    let client_manifest = ModManifest::from_file(&client_mod_dir.join("mod.toml")).unwrap();
    let sim_manifest_parsed = ModManifest::from_file(&sim_mod_dir_host.join("mod.toml")).unwrap();

    assert_eq!(
        classify_mod_sim_impact(&client_manifest, &client_mod_dir, None),
        ModSimImpact::ClientOnly
    );
    assert_eq!(
        classify_mod_sim_impact(&sim_manifest_parsed, &sim_mod_dir_host, None),
        ModSimImpact::SimAffecting
    );

    let host_solved = vec![SolvedMod {
        manifest: sim_manifest_parsed.clone(),
        root: sim_mod_dir_host.clone(),
        profile_index: Some(0),
    }];
    let guest_solved = vec![
        SolvedMod {
            manifest: client_manifest,
            root: client_mod_dir.clone(),
            profile_index: Some(0),
        },
        SolvedMod {
            manifest: sim_manifest_parsed,
            root: sim_mod_dir_guest.clone(),
            profile_index: Some(1),
        },
    ];

    // sim_mod_index for sith-bleed is 0 on both host and guest even though hud-pack loads first!
    assert_eq!(sim_mod_index_map(&host_solved).get("sith-bleed"), Some(&0));
    assert_eq!(sim_mod_index_map(&guest_solved).get("sith-bleed"), Some(&0));
    assert_eq!(sim_mod_index_map(&guest_solved).get("hud-pack"), None);

    let host_inputs = session::mod_hooks::resolve_inputs(&host_solved).unwrap();
    let guest_inputs = session::mod_hooks::resolve_inputs(&guest_solved).unwrap();
    assert_eq!(host_inputs.entries[0].mod_index, 0);
    assert_eq!(guest_inputs.entries[0].mod_index, 0);
    assert_eq!(host_inputs.digest(), guest_inputs.digest());

    let host_comps = session::mod_hooks::resolve_components(&host_solved).unwrap();
    let guest_comps = session::mod_hooks::resolve_components(&guest_solved).unwrap();
    assert_eq!(host_comps[0].mod_index, 0);
    assert_eq!(guest_comps[0].mod_index, 0);
    assert_eq!(
        session::mod_hooks::components_digest(&host_comps),
        session::mod_hooks::components_digest(&guest_comps)
    );

    // ProfileMount::sim_content_digest_with is identical despite client-only mod first
    // and edited README/Rust source on guest!
    let make_profile = |layers: Vec<ProfileLayer>| Profile {
        schema_version: 1,
        name: "test".into(),
        game: Game::Kotor2,
        rules_override: None,
        layers,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let host_profile = make_profile(vec![ProfileLayer {
        name: "sith-bleed".into(),
        kind: LayerKind::ModFolder,
        enabled: true,
        path: Some(sim_mod_dir_host.clone()),
        namespace: None,
        hidden_files: Vec::new(),
    }]);
    let guest_profile = make_profile(vec![
        ProfileLayer {
            name: "hud-pack".into(),
            kind: LayerKind::ModFolder,
            enabled: true,
            path: Some(client_mod_dir.clone()),
            namespace: None,
            hidden_files: Vec::new(),
        },
        ProfileLayer {
            name: "sith-bleed".into(),
            kind: LayerKind::ModFolder,
            enabled: true,
            path: Some(sim_mod_dir_guest.clone()),
            namespace: None,
            hidden_files: Vec::new(),
        },
    ]);
    let host_mount = ProfileMount::stage(host_profile, None, &game_root, None).unwrap();
    let guest_mount = ProfileMount::stage(guest_profile, None, &game_root, None).unwrap();
    let (host_digest, host_txi) = host_mount
        .sim_content_digest_with(&BTreeMap::new())
        .unwrap();
    let (guest_digest, guest_txi) = guest_mount
        .sim_content_digest_with(&BTreeMap::new())
        .unwrap();
    assert_eq!(host_digest, guest_digest);
    assert_eq!(host_txi, guest_txi);
    assert!(host_txi.diffs.is_empty());

    // Pure client-only profile produces Ok((None, empty)) — matches unprofiled vanilla!
    let client_only_profile = make_profile(vec![ProfileLayer {
        name: "hud-pack".into(),
        kind: LayerKind::ModFolder,
        enabled: true,
        path: Some(client_mod_dir),
        namespace: None,
        hidden_files: Vec::new(),
    }]);
    let client_mount = ProfileMount::stage(client_only_profile, None, &game_root, None).unwrap();
    let (client_digest, client_txi) = client_mount
        .sim_content_digest_with(&BTreeMap::new())
        .unwrap();
    assert_eq!(client_digest, None);
    assert!(client_txi.diffs.is_empty());
}

#[test]
fn tsl_patch_texture_only_mod_is_client_only_while_2da_patch_is_sim_affecting() {
    approved_tests::init_stage_plugins();
    let tmp = TempDir::new("tsl_patch");
    let tex_mod = tmp.path().join("tex_patch");
    write(
        &tex_mod.join("mod.toml"),
        br#"
[mod]
id = "hd-tex-patch"
name = "HD Texture Patch"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
tsl_patch = true
"#,
    );
    write(
        &tex_mod.join("tslpatchdata/changes.ini"),
        b"[InstallList]\ninstall_folder0=Override\n[install_folder0]\nFile0=hd_skin.tga\n",
    );
    write(&tex_mod.join("tslpatchdata/hd_skin.tga"), b"pixels");
    let m = ModManifest::from_file(&tex_mod.join("mod.toml")).unwrap();
    assert_eq!(
        classify_mod_sim_impact(&m, &tex_mod, None),
        ModSimImpact::ClientOnly
    );

    // Adding a 2DAList section turns it sim-affecting.
    write(
        &tex_mod.join("tslpatchdata/changes.ini"),
        b"[2DAList]\nTable0=spells.2da\n",
    );
    assert_eq!(
        classify_mod_sim_impact(&m, &tex_mod, None),
        ModSimImpact::SimAffecting
    );
}

#[test]
fn prof_v1_recording_reports_clear_message_and_replays_under_decode_converting() {
    approved_tests::init_stage_plugins();
    let level = approved_tests::arena();
    let mut world = SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet: sim::combat::Sheet::commoner(),
            guests: sim::Guests::Avatars,
        },
        level.clone(),
    )
    .unwrap();
    let snap = world.snapshot();
    let mut rec = Recorder::new(125, snap.clone(), &level, 10, Vec::new()).finish(&snap);
    rec.profile = Some(Some([0xAA; 32]));
    rec.profile_legacy_v1 = true;

    let bytes = rec.encode();
    // Should end with legacy PROF + 32 bytes.
    assert_eq!(&bytes[bytes.len() - 36..bytes.len() - 32], b"PROF");

    let decoded_strict = Recording::decode(&bytes).unwrap();
    assert!(decoded_strict.profile_legacy_v1);
    let err = decoded_strict.check_profile(&level).unwrap_err();
    assert!(
        err.contains("older profile digest format"),
        "expected clear v1 error message, got: {err}"
    );

    // Converted replay skips the v1 profile-digest equality check.
    let decoded_conv = Recording::decode_converting(&bytes).unwrap();
    assert!(decoded_conv.profile_legacy_v1);
    assert!(decoded_conv.check_profile(&level).is_ok());

    // v2 recording uses PRF2 tag and round-trips cleanly.
    let mut rec_v2 = rec.clone();
    rec_v2.profile_legacy_v1 = false;
    let bytes_v2 = rec_v2.encode();
    assert_eq!(&bytes_v2[bytes_v2.len() - 36..bytes_v2.len() - 32], b"PRF2");
    let decoded_v2 = Recording::decode(&bytes_v2).unwrap();
    assert!(!decoded_v2.profile_legacy_v1);
    assert_eq!(decoded_v2.profile, Some(Some([0xAA; 32])));
}

#[test]
fn duel_policy_refuses_client_mods_while_coop_accepts() {
    approved_tests::init_stage_plugins();
    let guest_mod_ids = vec!["sith-bleed-hud".to_string(), "fancy-hud".to_string()];
    let host = Credentials {
        build: "sha-123".into(),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: vec![GameFingerprint {
            game: "tsl".into(),
            digest: [7; 32],
            groups: vec![("override".into(), [7; 32])],
        }],
        name: "host".into(),
        reconnect: None,
        client_mods: ClientModsSummary::default(),
        target: Default::default(),
        player: 0,
    };
    let guest = Credentials {
        name: "guest".into(),
        client_mods: ClientModsSummary::from_ids(&guest_mod_ids),
        ..host.clone()
    };

    // Co-op default allows asymmetric client-only mods.
    assert!(Credentials::check(&host, &guest).is_ok());
    assert!(Credentials::check_with_policy(&host, &guest, true).is_ok());

    // Duel policy refuses any guest with client-only mods, even if the host also has some.
    let err = Credentials::check_with_policy(&host, &guest, false).unwrap_err();
    assert_eq!(err, Refusal::ClientMods { count: 2 });
    let host_with_same = Credentials {
        client_mods: guest.client_mods,
        ..host.clone()
    };
    assert_eq!(
        Credentials::check_with_policy(&host_with_same, &guest, false).unwrap_err(),
        Refusal::ClientMods { count: 2 }
    );
    // Clean guest with zero client-only mods is accepted in a duel.
    let clean_guest = Credentials {
        name: "clean".into(),
        ..host.clone()
    };
    assert!(Credentials::check_with_policy(&host, &clean_guest, false).is_ok());

    // Wire round-trip for Credentials with ClientModsSummary and Refusal::ClientMods.
    let mut buf = Vec::new();
    guest.encode(&mut buf).unwrap();
    let mut r = Reader::new(&buf);
    let decoded_creds = Credentials::decode(&mut r).unwrap();
    assert_eq!(decoded_creds, guest);

    let mut rbuf = Vec::new();
    err.encode(&mut rbuf);
    let mut rr = Reader::new(&rbuf);
    let decoded_refusal = Refusal::decode(&mut rr).unwrap();
    assert_eq!(decoded_refusal, err);

    // Refused guest formats its own client-only mod list in the refusal text.
    let text = Refusal::client_mods_text(&guest_mod_ids);
    assert!(text.contains("sith-bleed-hud"));
    assert!(text.contains("fancy-hud"));
}

#[test]
fn connect_packet_fits_max_datagram_with_sixteen_long_client_mod_ids() {
    approved_tests::init_stage_plugins();
    let long_ids: Vec<String> = (0..16)
        .map(|i| format!("very-long-client-only-mod-identifier-{i:02}-padding-to-64-bytes-wxyz"))
        .collect();
    assert!(long_ids.iter().all(|id| id.len() >= 64));

    let creds = Credentials {
        build: "0123456789abcdef rules 0123456789abcdef".into(),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: vec![
            GameFingerprint {
                game: "ja".into(),
                digest: [1; 32],
                groups: vec![("base".into(), [1; 32])],
            },
            GameFingerprint {
                game: "tsl".into(),
                digest: [2; 32],
                groups: vec![
                    ("override".into(), [2; 32]),
                    ("modules".into(), [3; 32]),
                    ("profile".into(), [4; 32]),
                ],
            },
        ],
        name: "player-with-sixteen-client-mods".into(),
        reconnect: Some(0xDEAD_BEEF_CAFE_BABE),
        client_mods: ClientModsSummary::from_ids(&long_ids),
        target: Default::default(),
        player: 0,
    };
    assert_eq!(creds.client_mods.count, 16);

    let packet = Handshake::Connect {
        nonce: 42,
        expiry: 1_000_000,
        cookie: [0xAB; COOKIE_LEN],
        proof: Some([0xCD; PROOF_LEN]),
        credentials: creds.clone(),
    };
    let encoded = packet
        .encode()
        .expect("Connect with 16 long client mod IDs must fit MAX_DATAGRAM");
    assert_eq!(encoded.len(), net::MAX_DATAGRAM);
    match Handshake::decode(&encoded).unwrap() {
        Handshake::Connect { credentials, .. } => assert_eq!(credentials, creds),
        other => panic!("expected Connect, got {other:?}"),
    }
}

#[test]
fn server_duel_policy_refuses_guest_and_lobby_receives_client_mod_names_reliably() {
    approved_tests::init_stage_plugins();
    use net::link::Config as LinkConfig;
    use net::session::msg::LevelRequest;
    use net::session::{Client, ClientConfig, ClientEvent, Server, ServerConfig, ServerEvent};
    use net::{NetTime, Peer};
    use sim::{TickInput, TickRate};

    let level = approved_tests::arena();
    let mut world = SimWorld::new(
        WorldConfig {
            seed: 9,
            seats: 2,
            wanderers: 0,
            guests: sim::Guests::Avatars,
            ..WorldConfig::one_seat()
        },
        level.clone(),
    )
    .unwrap();
    let initial = world.snapshot();

    let host_peer = Peer::Local(0);
    let guest_peer = Peer::Local(1);
    let guest_mods = vec!["sith-bleed-hud".to_string(), "minimap-overlay".to_string()];

    let make_creds = |name: &str, mods: &[String]| Credentials {
        build: "phase3-policy-test".into(),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: Vec::new(),
        name: name.into(),
        reconnect: None,
        client_mods: ClientModsSummary::from_ids(mods),
        target: Default::default(),
        player: 0,
    };

    // Case 1: duel server (`allow_client_mods = false`) refuses guest with client-only mods.
    let mut duel_server = Server::new(
        ServerConfig {
            seats: 2,
            rate: TickRate::default(),
            every: 2,
            link: LinkConfig::loopback(),
            load_wait_us: 30_000_000,
            secret: [0x33; 32],
            join_key: None,
            credentials: make_creds("host", &[]),
            stances: Vec::new(),
            collision: 0,
            quorum_percent: 100,
        },
        LevelRequest::Stage(level.id()),
    )
    .with_allow_client_mods(false);
    duel_server.in_process(host_peer);
    duel_server.stepped(NetTime(0), &TickInput::default(), &initial);

    let mut guest = Client::connect(
        make_creds("guest", &guest_mods),
        host_peer,
        0x1001,
        NetTime(0),
        ClientConfig {
            link: LinkConfig::loopback(),
            client_mod_names: guest_mods.clone(),
            ..ClientConfig::default()
        },
    )
    .unwrap();

    let mut refused = None;
    for step_idx in 1..=20u64 {
        let now = NetTime(step_idx * 8_000);
        while let Some((_to, pkt)) = guest.poll_transmit(now) {
            duel_server.receive(now, guest_peer, &pkt);
        }
        while let Some((to, pkt)) = duel_server.poll_transmit(now) {
            if to == guest_peer {
                guest.receive(now, host_peer, &pkt);
            }
        }
        while let Some(ev) = guest.poll_event() {
            if let ClientEvent::Ended(why) = ev {
                refused = Some(why);
            }
        }
        if refused.is_some() {
            break;
        }
    }
    assert_eq!(refused, Some(Refusal::ClientMods { count: 2 }));

    // Case 2: co-op lobby (`allow_client_mods = true`) accepts the guest and receives
    // its client-only mod display names over the reliable stream after join.
    let mut lobby_server = Server::lobby(ServerConfig {
        seats: 3,
        rate: TickRate::default(),
        every: 2,
        link: LinkConfig::loopback(),
        load_wait_us: 30_000_000,
        secret: [0x44; 32],
        join_key: None,
        credentials: make_creds("host", &[]),
        stances: Vec::new(),
        collision: 0,
        quorum_percent: 100,
    });
    lobby_server.in_process(host_peer);

    let mut coop_guest = Client::connect(
        make_creds("guest", &guest_mods),
        host_peer,
        0x2002,
        NetTime(0),
        ClientConfig {
            link: LinkConfig::loopback(),
            client_mod_names: guest_mods.clone(),
            ..ClientConfig::default()
        },
    )
    .unwrap();

    let mut reported_mods = None;
    for step_idx in 1..=30u64 {
        let now = NetTime(step_idx * 8_000);
        while let Some((_to, pkt)) = coop_guest.poll_transmit(now) {
            lobby_server.receive(now, guest_peer, &pkt);
        }
        while let Some((to, pkt)) = lobby_server.poll_transmit(now) {
            if to == guest_peer {
                coop_guest.receive(now, host_peer, &pkt);
            }
        }
        while let Some(ev) = lobby_server.poll_event() {
            if let ServerEvent::LobbyClientMods { slot, mods } = ev {
                reported_mods = Some((slot, mods));
            }
        }
        while coop_guest.poll_event().is_some() {}
        if reported_mods.is_some() {
            break;
        }
    }
    let (slot, mods) = reported_mods.expect("lobby server received client mod names");
    assert_eq!(mods, guest_mods);
    assert_eq!(lobby_server.slot_client_mods(slot), guest_mods);
}

#[cfg(feature = "rig")]
#[test]
fn host_duel_policy_defaults_false_and_skips_mounting_own_view_mods() {
    approved_tests::init_stage_plugins();
    use std::sync::Arc;

    // Duel and ring stages have full friendly fire, so default_allow_client_mods is false.
    // Co-op stages (FriendlyFire::Off and FriendlyFire::Area) default to true.
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let duel = kjk_game::stage::Stage::duel(Arc::clone(&anims), 2);
    let ring = kjk_game::stage::Stage::ring(Arc::clone(&anims), 2);
    let course = kjk_game::stage::Stage::course(anims, 2);
    assert!(!kjk_game::default_allow_client_mods(&duel.level));
    assert!(!kjk_game::default_allow_client_mods(&ring.level));
    assert!(kjk_game::default_allow_client_mods(&course.level));
    assert!(kjk_game::default_allow_client_mods(&approved_tests::arena()));
    assert!(kjk_game::default_allow_client_mods(
        &approved_tests::arena().with_friendly_fire(sim::combat::FriendlyFire::Area),
    ));

    // Refusal text helper lists the guest's own client-only mods.
    let guest_mods = vec!["sith-bleed-hud".to_string()];
    let text = kjk_game::stance_sets::refusal_text_with_client_mods(
        &Refusal::ClientMods { count: 1 },
        &guest_mods,
    );
    assert!(text.contains("sith-bleed-hud"));

    // Build a profile with a client-only [view_wasm] mod (invalid wasm bytes are enough
    // to prove apply_policy(..., false) never attempts to load or mount it!).
    let tmp = TempDir::new("duel-view-policy");
    let mod_dir = tmp.path().join("mods").join("hud-mod");
    fs::create_dir_all(&mod_dir).unwrap();
    fs::write(
        mod_dir.join("mod.toml"),
        r#"
[mod]
id = "hud-mod"
name = "HUD Mod"
version = "0.1.0"
game = "k1"
tier = 1
engine_api = "0.1"

[capabilities]
view_wasm = true

[view_wasm]
module = "missing.wasm"
"#,
    )
    .unwrap();
    let profile = Profile {
        schema_version: 1,
        name: "duel-test".into(),
        game: Game::Kotor1,
        layers: vec![ProfileLayer {
            name: "hud-mod".into(),
            kind: LayerKind::ModFolder,
            enabled: true,
            path: Some(mod_dir),
            namespace: None,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let loaded = kjk_game::profile::LoadedProfile::from_profile(profile, Some(tmp.path())).unwrap();
    assert_eq!(loaded.client_only_mods(), vec!["hud-mod".to_string()]);

    let mut runtime = kjk_game::view_mods::ViewModRuntime::default();
    // With allow_client_mods = false, the host does not mount view mods (so missing.wasm
    // is never read and the runtime stays empty).
    runtime
        .apply_policy(Some(&loaded), false)
        .expect("disallowed policy unmounts cleanly without loading view mods");
    assert!(runtime.is_empty());
}

#[test]
fn lasting_ability_and_skill_amounts_saturate_without_overflow() {
    approved_tests::init_stage_plugins();
    use sim::combat::effects::{Lasting, Modifies, sheet_now_with_rules};
    use sim::combat::fighter::Fighter;
    use sim::combat::gear::Caps;
    use sim::combat::sheet::{Ability, Sheet};

    let mut base = Sheet::commoner();
    base.abilities[Ability::Strength as usize] = 14;
    base.skills[0] = 8;
    let caps = Caps::of(&base);
    let max_ability = (14 + Caps::hold(caps.ability, 255 - 14)).clamp(1, 255) as u8;
    let max_skill = (8 + Caps::hold(caps.skill, 255 - 8)).clamp(0, 255) as u8;
    let min_ability = (14 + Caps::hold(caps.ability, 1 - 14)).clamp(1, 255) as u8;
    let min_skill = (8 + Caps::hold(caps.skill, 0 - 8)).clamp(0, 255) as u8;

    let cases = [
        (i16::MAX, max_ability, max_skill),
        (i16::MAX - 5, max_ability, max_skill),
        (i16::MIN, min_ability, min_skill),
        (i16::MIN + 5, min_ability, min_skill),
    ];
    for (amount, expected_ability, expected_skill) in cases {
        let mut fighter = Fighter::fresh(100, 100);
        let lasting = |modifies, of, spell| Lasting {
            modifies,
            of,
            amount,
            until: 100,
            spell,
            at: 0,
            by: 0,
            id: 0,
            third: 0,
            subtype: Default::default(),
        };
        fighter
            .effects
            .add(lasting(Modifies::Ability, Ability::Strength as u8, 1), 0);
        // A second effect from the same spell exercises `counted`'s magnitude comparison.
        fighter
            .effects
            .add(lasting(Modifies::Ability, Ability::Strength as u8, 1), 0);
        fighter.effects.add(lasting(Modifies::Skill, 0, 2), 0);
        let result = sheet_now_with_rules(base, &fighter, 10, &rules::DEFAULTS);
        assert_eq!(
            result.abilities[Ability::Strength as usize],
            expected_ability,
            "ability mismatch for amount {amount}"
        );
        assert_eq!(
            result.skills[0], expected_skill,
            "skill mismatch for amount {amount}"
        );
    }
}

fn make_tpc_bytes(
    width: u16,
    height: u16,
    encoding: u8,
    first_size: u32,
    mips: u8,
    pixel_len: usize,
    txi: &[u8],
) -> Vec<u8> {
    let mut out = vec![0u8; 128];
    out[0..4].copy_from_slice(&first_size.to_le_bytes());
    out[8..10].copy_from_slice(&width.to_le_bytes());
    out[10..12].copy_from_slice(&height.to_le_bytes());
    out[12] = encoding;
    out[13] = mips;
    out.resize(128 + pixel_len, 0x5A);
    out.extend_from_slice(txi);
    out
}

#[test]
fn tpc_txi_only_reader_matches_full_parse_across_layouts() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::texture::{
        Texture, parse_tpc_txi, path_sets_additive_blending, read_tpc_txi, read_tpc_txi_at,
    };
    use std::io::Cursor;

    let tmp = TempDir::new("tpc_txi_reader");
    let cases = [
        // (name, width, height, encoding, first_size, mips, pixel_len, txi, expected_additive)
        (
            "rgba_additive",
            4,
            4,
            4,
            0,
            1,
            4 * 4 * 4,
            b"blending additive\ndecal 1\n".as_slice(),
            true,
        ),
        (
            "rgba_default",
            4,
            4,
            4,
            0,
            1,
            4 * 4 * 4,
            b"envmaptexture cm_baremetal\n".as_slice(),
            false,
        ),
        (
            "dxt1_2mips_additive",
            8,
            8,
            2,
            32,
            2,
            32 + 8,
            b"blending additive\n".as_slice(),
            true,
        ),
        (
            "cubemap_additive",
            4,
            24,
            4,
            0,
            1,
            4 * 4 * 4 * 6,
            b"blending additive\n".as_slice(),
            true,
        ),
        ("no_txi", 4, 4, 4, 0, 1, 4 * 4 * 4, b"".as_slice(), false),
    ];

    for (name, w, h, enc, first, mips, pix_len, txi, expected) in cases {
        let bytes = make_tpc_bytes(w, h, enc, first, mips, pix_len, txi);
        let full = Texture::parse_tpc(&bytes).expect(name);
        let fast_slice = parse_tpc_txi(&bytes).expect(name);
        assert_eq!(fast_slice.is_additive(), expected, "slice {name}");
        assert_eq!(full.txi.is_additive(), expected, "full {name}");

        let mut cursor = Cursor::new(&bytes);
        let fast_seek = read_tpc_txi(&mut cursor, bytes.len() as u64)
            .unwrap()
            .expect(name);
        assert_eq!(fast_seek.is_additive(), expected, "seek {name}");

        // Non-zero base offset inside a container (simulating an ERF or BIF archive).
        let mut container = vec![0xCCu8; 317];
        container.extend_from_slice(&bytes);
        let mut c_cursor = Cursor::new(&container);
        let fast_at = read_tpc_txi_at(&mut c_cursor, 317, bytes.len() as u64)
            .unwrap()
            .expect(name);
        assert_eq!(fast_at.is_additive(), expected, "seek_at {name}");

        let file_path = tmp.path().join(format!("{name}.tpc"));
        write(&file_path, &bytes);
        assert_eq!(
            path_sets_additive_blending(ResType::TPC, &file_path).unwrap(),
            expected,
            "path {name}"
        );
    }

    // Truncated header returns None without panicking.
    let mut short = Cursor::new(vec![0u8; 32]);
    assert!(read_tpc_txi(&mut short, 32).unwrap().is_none());
}

#[test]
fn override_additive_txi_diffs_against_stock_and_caches_in_fingerprint_file() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::erf::{ErfKind, write as write_erf};
    use vfs::fingerprint::world_fingerprint;

    let tmp = TempDir::new("stock_additive_diff");
    let stock_saber = make_tpc_bytes(4, 4, 4, 0, 1, 64, b"blending additive\ndecal 1\n");
    let stock_wall = make_tpc_bytes(4, 4, 4, 0, 1, 64, b"envmaptexture cm_baremetal\n");
    let tpa = write_erf(
        ErfKind::Erf,
        &[
            ("w_lsabreblue01".into(), ResType::TPC, stock_saber),
            ("wall_stone".into(), ResType::TPC, stock_wall),
        ],
    )
    .unwrap();

    let host_root = tmp.path().join("host");
    let guest_root = tmp.path().join("guest");
    for root in [&host_root, &guest_root] {
        make_install(root);
        write(&root.join("texturepacks/swpc_tex_tpa.erf"), &tpa);
    }

    let host_fp = fp_for(&host_root);
    assert!(host_fp.additive_txi_diffs.is_empty());

    let cases: &[(&str, &str, Vec<u8>, Option<bool>)] = &[
        (
            "saber_recolour_keeps_stock_additive",
            "w_lsabreblue01.txi",
            b"blending additive\ndecal 1\n".to_vec(),
            None,
        ),
        (
            "saber_recolour_tpc_keeps_stock_additive",
            "w_lsabreblue01.tpc",
            make_tpc_bytes(4, 4, 4, 0, 1, 64, b"blending additive\n"),
            None,
        ),
        (
            "empty_txi_removes_stock_additive",
            "w_lsabreblue01.txi",
            Vec::new(),
            Some(false),
        ),
        (
            "tpc_removes_stock_additive",
            "w_lsabreblue01.tpc",
            make_tpc_bytes(4, 4, 4, 0, 1, 64, b"blending default\n"),
            Some(false),
        ),
        (
            "wall_gains_additive",
            "wall_stone.txi",
            b"blending additive\n".to_vec(),
            Some(true),
        ),
        (
            "wall_stays_non_additive",
            "wall_stone.txi",
            b"envmaptexture cm_baremetal\n".to_vec(),
            None,
        ),
    ];

    for (label, filename, bytes, expected_diff) in cases {
        let path = guest_root.join("override").join(filename);
        write(&path, bytes);
        let guest_fp = fp_for(&guest_root);
        let stem = filename.rsplit_once('.').unwrap().0;
        assert_eq!(
            guest_fp.additive_txi_diffs.get(stem).copied(),
            *expected_diff,
            "case {label}"
        );
        if expected_diff.is_some() {
            assert_ne!(
                host_fp.sim_world(),
                guest_fp.sim_world(),
                "case {label} must change sim_world"
            );
        } else {
            assert_eq!(
                host_fp.sim_world(),
                guest_fp.sim_world(),
                "case {label} must keep sim_world equal"
            );
        }
        fs::remove_file(&path).unwrap();
    }

    // Verify the main fingerprint cache stays strictly 4 columns for older
    // binaries while the companion additive cache persists the flag warm.
    let cache_path = tmp.path().join("fp.cache");
    let additive_path = vfs::fingerprint::additive_cache_path(&cache_path);
    write(
        &guest_root.join("override/wall_stone.tpc"),
        &make_tpc_bytes(4, 4, 4, 0, 1, 64, b"blending additive\n"),
    );
    let idx = DirIndex::build(&guest_root).unwrap();
    let fp1 = world_fingerprint(Game::Kotor1, &idx, &cache_path, &mut |_, _| {}).unwrap();
    assert_eq!(fp1.additive_txi_diffs.get("wall_stone"), Some(&true));
    let cache_text = fs::read_to_string(&cache_path).unwrap();
    for line in cache_text.lines().skip(1) {
        assert_eq!(
            line.split('\t').count(),
            4,
            "main fingerprint cache row must stay 4 columns for older binaries:\n{line}"
        );
    }
    let additive_text = fs::read_to_string(&additive_path).unwrap();
    assert!(
        additive_text
            .lines()
            .any(|line| line.starts_with("override/wall_stone.tpc\t") && line.ends_with("\t1")),
        "expected cached additive flag in companion additive cache:\n{additive_text}"
    );
    let fp2 = world_fingerprint(Game::Kotor1, &idx, &cache_path, &mut |_, _| {}).unwrap();
    assert_eq!(fp2.hashed, 0);
    assert_eq!(fp2.additive_txi_diffs.get("wall_stone"), Some(&true));
}

/// T-10 and P1-2: two mods shipping the same stacked module archive (`modules/*.mod`
/// or `modules/*_dlg.erf`) with a different conversation in the lower copy must
/// refuse the join, while `.rim` / `_s.rim` stays last-wins, and `lips/*.mod` is
/// hashed only when its resource table holds a sim-affecting resource type.
#[test]
fn stacked_module_archives_refuse_join_on_lower_copy_diff_and_lips_checks_restypes() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::erf::{ErfKind, write as write_erf};
    use net::handshake::{ClientModsSummary, Credentials, GameFingerprint, Refusal};

    let tmp = TempDir::new("stacked_modules_t10");
    let game_root = tmp.path().join("game");
    make_install(&game_root);

    let make_profile_digest = |layers: &[(&str, &Path)]| -> Option<[u8; 32]> {
        let profile = Profile {
            schema_version: 1,
            name: "stacked".into(),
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
        let mount = ProfileMount::stage(profile, None, &game_root, None).unwrap();
        mount.sim_content_digest_with(&BTreeMap::new()).unwrap().0
    };

    // 1. Stacked archives (`modules/*.mod` and `modules/*_dlg.erf`): lower copy
    //    conversation differs while top copy is identical -> join must be refused.
    let dlg_host = write_erf(
        ErfKind::Mod,
        &[("conv_a".into(), ResType::DLG, b"host-conversation".to_vec())],
    )
    .unwrap();
    let dlg_guest = write_erf(
        ErfKind::Mod,
        &[(
            "conv_a".into(),
            ResType::DLG,
            b"guest-different-conversation".to_vec(),
        )],
    )
    .unwrap();
    let top_mod = write_erf(
        ErfKind::Mod,
        &[("conv_b".into(), ResType::DLG, b"shared-top-layer".to_vec())],
    )
    .unwrap();

    for (tag, archive_rel) in [
        ("mod_archive", "modules/001ebo.mod"),
        ("dlg_erf_archive", "modules/001ebo_dlg.erf"),
    ] {
        let lower_host = tmp.path().join(format!("{tag}_lower_host"));
        let lower_guest = tmp.path().join(format!("{tag}_lower_guest"));
        let top_shared = tmp.path().join(format!("{tag}_top"));
        write(&lower_host.join(archive_rel), &dlg_host);
        write(&lower_guest.join(archive_rel), &dlg_guest);
        write(&top_shared.join(archive_rel), &top_mod);

        let host_d = make_profile_digest(&[("lower", &lower_host), ("top", &top_shared)])
            .expect("stacked module must produce sim digest");
        let guest_d = make_profile_digest(&[("lower", &lower_guest), ("top", &top_shared)])
            .expect("stacked module must produce sim digest");
        assert_ne!(
            host_d, guest_d,
            "{tag}: lower stacked archive difference must alter profile sim digest"
        );

        let base_fp = fp_for(&game_root);
        let host_world = base_fp.sim_world().with_profile(Some(host_d));
        let guest_world = base_fp.sim_world().with_profile(Some(guest_d));
        let creds = |w: vfs::fingerprint::WorldData| Credentials {
            build: "sha-t10".into(),
            rules_edition: 0,
            combat_modes: Vec::new(),
            sync_capable: false,
            games: vec![GameFingerprint {
                game: "tsl".into(),
                digest: w.digest,
                groups: w.groups,
            }],
            name: "peer".into(),
            reconnect: None,
            client_mods: ClientModsSummary::default(),
            target: Default::default(),
            player: 0,
        };
        let refusal = Credentials::check(&creds(host_world), &creds(guest_world))
            .expect_err("join must be refused when stacked module conversations differ");
        assert!(
            matches!(refusal, Refusal::GameData { ref groups, .. } if groups.iter().any(|g| g == vfs::fingerprint::PROFILE_GROUP)),
            "{tag}: expected Refusal::GameData naming profile group, got {refusal:?}"
        );
    }

    // 2. Single-copy `.rim` and `_s.rim`: resolver picks only the last overlay copy,
    //    so a differing lower copy shadowed by an identical top copy keeps the digest equal.
    for (tag, archive_rel) in [
        ("rim", "modules/001ebo.rim"),
        ("s_rim", "modules/001ebo_s.rim"),
    ] {
        let lower_a = tmp.path().join(format!("{tag}_lower_a"));
        let lower_b = tmp.path().join(format!("{tag}_lower_b"));
        let top = tmp.path().join(format!("{tag}_top"));
        write(&lower_a.join(archive_rel), b"RIM V1.0 lower-a");
        write(&lower_b.join(archive_rel), b"RIM V1.0 lower-b");
        write(&top.join(archive_rel), b"RIM V1.0 top-winner");

        let d_a = make_profile_digest(&[("lower", &lower_a), ("top", &top)]);
        let d_b = make_profile_digest(&[("lower", &lower_b), ("top", &top)]);
        assert_eq!(
            d_a, d_b,
            "{tag}: shadowed lower .rim must keep digest equal"
        );
    }

    // 3. `lips/*.mod`: pure-LIP archive stays client-only (digest None), while a
    //    `lips/*.mod` archive containing a sim-affecting DLG is hashed.
    let pure_lip = write_erf(
        ErfKind::Mod,
        &[("line01".into(), ResType::LIP, b"LIP V1.0".to_vec())],
    )
    .unwrap();
    let smuggled_dlg = write_erf(
        ErfKind::Mod,
        &[
            ("line01".into(), ResType::LIP, b"LIP V1.0".to_vec()),
            ("sneaky".into(), ResType::DLG, b"GFF-DLG".to_vec()),
        ],
    )
    .unwrap();

    let lip_only_dir = tmp.path().join("lip_only");
    write(&lip_only_dir.join("lips/001ebo_loc.mod"), &pure_lip);
    assert_eq!(
        make_profile_digest(&[("lip_only", &lip_only_dir)]),
        None,
        "pure-LIP lips/*.mod must stay client-only"
    );
    assert!(
        !vfs::profile::dir_sim_file_impact(Game::Kotor2, &lip_only_dir)
            .unwrap()
            .0
    );

    let lip_sim_dir = tmp.path().join("lip_sim");
    write(&lip_sim_dir.join("lips/001ebo_loc.mod"), &smuggled_dlg);
    assert!(
        make_profile_digest(&[("lip_sim", &lip_sim_dir)]).is_some(),
        "lips/*.mod with DLG entry must be hashed in sim profile digest"
    );
    assert!(
        vfs::profile::dir_sim_file_impact(Game::Kotor2, &lip_sim_dir)
            .unwrap()
            .0
    );
}

#[test]
fn tsl_patch_namespaces_ini_walks_option_folders_and_fails_strict() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::erf::{ErfKind, write as write_erf};
    use record::{classify_mod_sim_impact_with_stock, mod_has_txi_or_tpc_files};
    use vfs::resolver::StockTxiLookup;

    let tmp = TempDir::new("tsl_namespaces");
    let game_root = tmp.path().join("game");
    make_install(&game_root);
    let stock_saber = make_tpc_bytes(4, 4, 4, 0, 1, 64, b"blending additive\n");
    let tpa = write_erf(
        ErfKind::Erf,
        &[("w_lsabreblue01".into(), ResType::TPC, stock_saber)],
    )
    .unwrap();
    write(&game_root.join("texturepacks/swpc_tex_tpa.erf"), &tpa);
    let idx = DirIndex::build(&game_root).unwrap();
    let stock = StockTxiLookup::from_index(Game::Kotor2, &idx);

    let manifest_toml = br#"
[mod]
id = "ns-patch"
name = "Namespace Patch"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
tsl_patch = true
"#;

    type NamespaceCase<'a> = (&'a str, &'a [(&'a str, &'a [u8])], ModSimImpact);
    let cases: &[NamespaceCase<'_>] = &[
        (
            "all_options_texture_only",
            &[
                (
                    "tslpatchdata/namespaces.ini",
                    b"[Namespaces]\nN0=OptA\nN1=OptB\n[OptA]\nIniName=changes.ini\nDataPath=opt_a\n[OptB]\nIniName=alt.ini\nDataPath=opt_b\n",
                ),
                (
                    "tslpatchdata/opt_a/changes.ini",
                    b"[InstallList]\ninstall_folder0=Override\n",
                ),
                ("tslpatchdata/opt_a/skin.tga", b"pixels"),
                (
                    "tslpatchdata/opt_b/alt.ini",
                    b"[InstallList]\ninstall_folder0=Override\n",
                ),
                ("tslpatchdata/opt_b/w_lsabreblue01.txi", b"blending additive\n"),
            ],
            ModSimImpact::ClientOnly,
        ),
        (
            "option_b_has_2dalist",
            &[
                (
                    "tslpatchdata/namespaces.ini",
                    b"[Namespaces]\nN0=OptA\nN1=OptB\n[OptA]\nIniName=changes.ini\nDataPath=opt_a\n[OptB]\nIniName=changes.ini\nDataPath=opt_b\n",
                ),
                (
                    "tslpatchdata/opt_a/changes.ini",
                    b"[InstallList]\ninstall_folder0=Override\n",
                ),
                ("tslpatchdata/opt_a/skin.tga", b"pixels"),
                (
                    "tslpatchdata/opt_b/changes.ini",
                    b"[2DAList]\nTable0=spells.2da\n",
                ),
            ],
            ModSimImpact::SimAffecting,
        ),
        (
            "option_b_has_sim_file",
            &[
                (
                    "tslpatchdata/namespaces.ini",
                    b"[Namespaces]\nN0=OptA\nN1=OptB\n[OptA]\nIniName=changes.ini\nDataPath=opt_a\n[OptB]\nIniName=changes.ini\nDataPath=opt_b\n",
                ),
                (
                    "tslpatchdata/opt_a/changes.ini",
                    b"[InstallList]\ninstall_folder0=Override\n",
                ),
                (
                    "tslpatchdata/opt_b/changes.ini",
                    b"[InstallList]\ninstall_folder0=Override\n",
                ),
                ("tslpatchdata/opt_b/extra.2da", b"2DA V2.0\n"),
            ],
            ModSimImpact::SimAffecting,
        ),
        (
            "option_removes_stock_additive",
            &[
                (
                    "tslpatchdata/namespaces.ini",
                    b"[Namespaces]\nN0=OptA\n[OptA]\nIniName=changes.ini\nDataPath=opt_a\n",
                ),
                (
                    "tslpatchdata/opt_a/changes.ini",
                    b"[InstallList]\ninstall_folder0=Override\n",
                ),
                ("tslpatchdata/opt_a/w_lsabreblue01.txi", b""),
            ],
            ModSimImpact::SimAffecting,
        ),
        (
            "missing_option_dir_defaults_sim",
            &[(
                "tslpatchdata/namespaces.ini",
                b"[Namespaces]\nN0=OptA\n[OptA]\nIniName=changes.ini\nDataPath=does_not_exist\n",
            )],
            ModSimImpact::SimAffecting,
        ),
        (
            "malformed_namespaces_defaults_sim",
            &[("tslpatchdata/namespaces.ini", b"[Namespaces]\nN0=Broken\n")],
            ModSimImpact::SimAffecting,
        ),
    ];

    for (name, files, expected) in cases {
        let dir = tmp.path().join(name);
        write(&dir.join("mod.toml"), manifest_toml);
        for (rel, bytes) in *files {
            write(&dir.join(rel), bytes);
        }
        let manifest = ModManifest::from_file(&dir.join("mod.toml")).unwrap();
        let actual = classify_mod_sim_impact_with_stock(&manifest, &dir, None, None, Some(&stock));
        assert_eq!(actual, *expected, "case {name}");
    }

    // Without stock (offline), a saber recolour stays conservative (SimAffecting)
    // and mod_has_txi_or_tpc_files reports true so `kjk mod check` emits a warning.
    let recolour_dir = tmp.path().join("recolour_offline");
    write(
        &recolour_dir.join("mod.toml"),
        br#"
[mod]
id = "saber-recolour"
name = "Saber Recolour"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
assets = true
"#,
    );
    write(
        &recolour_dir.join("override/w_lsabreblue01.txi"),
        b"blending additive\n",
    );
    let manifest = ModManifest::from_file(&recolour_dir.join("mod.toml")).unwrap();
    assert!(mod_has_txi_or_tpc_files(&manifest, &recolour_dir));
    assert_eq!(
        classify_mod_sim_impact_with_stock(&manifest, &recolour_dir, None, None, Some(&stock)),
        ModSimImpact::ClientOnly
    );
    assert_eq!(
        classify_mod_sim_impact_with_stock(&manifest, &recolour_dir, None, None, None),
        ModSimImpact::SimAffecting
    );
}

#[test]
fn talk_lines_number_sim_and_referenced_text_mods_before_client_only_mods() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::tlk::{Tlk, TlkEntry};
    use fmt_odyssey::twoda::TwoDa;
    use record::RecordDB;
    use vfs::resolver::{Resolver, TextureQuality};

    let tmp = TempDir::new("talk_line_order");
    let game_root = tmp.path().join("game");
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    write(&game_root.join("chitin.key"), &key);
    let spells = TwoDa {
        columns: vec![b"label".to_vec(), b"name".to_vec()],
        row_labels: vec![b"0".to_vec()],
        cells: vec![vec![b"FORCE_TEST".to_vec(), b"10".to_vec()]],
        column_separator: b'\t',
        row_separator: b'\t',
    };
    write(&game_root.join("override/spells.2da"), &spells.write());
    let stock_tlk = Tlk {
        language: 0,
        entries: vec![TlkEntry {
            flags: 1,
            sound: String::new(),
            volume_variance: 0,
            pitch_variance: 0,
            sound_length: 0,
            text: b"Stock line".to_vec(),
        }],
        lent: BTreeMap::new(),
    };
    write(&game_root.join("dialog.tlk"), &stock_tlk.write().unwrap());
    let index = DirIndex::build(&game_root).unwrap();
    let base = Resolver::base(Game::Kotor2, &index, TextureQuality::High).unwrap();

    let make_mod = |dir: &Path, id: &str, extra_caps: &str| -> SolvedMod {
        write(
            &dir.join("mod.toml"),
            format!(
                "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n[capabilities]\n{extra_caps}\n"
            )
            .as_bytes(),
        );
        SolvedMod {
            manifest: ModManifest::from_file(&dir.join("mod.toml")).unwrap(),
            root: dir.to_path_buf(),
            profile_index: None,
        }
    };

    // Client-only text mod (not referenced by any sim mod).
    let client_text_dir = tmp.path().join("client_text");
    write(
        &client_text_dir.join("text/ui.toml"),
        b"[lines]\nhud_title = \"Custom HUD\"\nhud_sub = \"Extra label\"\n",
    );
    let client_text = make_mod(&client_text_dir, "client-text", "ui = true");

    // Text-only library mod referenced by the sim mod's record patch.
    let shared_text_dir = tmp.path().join("shared_text");
    write(
        &shared_text_dir.join("text/shared.toml"),
        b"[lines]\nspell_name = \"Shared Spell Name\"\n",
    );
    let shared_text = make_mod(&shared_text_dir, "shared-text", "assets = true");

    // Sim mod with its own text AND a reference to `@shared-text.spell_name`.
    let sim_mod_dir = tmp.path().join("sim_mod");
    write(
        &sim_mod_dir.join("text/sim.toml"),
        b"[lines]\nown_line = \"Sim Own Line\"\n",
    );
    write(
        &sim_mod_dir.join("records/spells.rec.toml"),
        b"[[records]]\nrecord = \"tsl:2da/spells/FORCE_TEST\"\n[records.fields]\nname = \"@shared-text.spell_name\"\n",
    );
    let sim_mod = make_mod(&sim_mod_dir, "sim-mod", "records = true");

    let host_db = RecordDB::build(
        Game::Kotor2,
        &index,
        &base,
        &[shared_text.clone(), sim_mod.clone()],
    )
    .unwrap();
    let guest_db = RecordDB::build(
        Game::Kotor2,
        &index,
        &base,
        &[client_text.clone(), shared_text.clone(), sim_mod.clone()],
    )
    .unwrap();

    // Sim mod's lines are numbered first (strref 1), then the referenced text-only
    // mod (strref 2), then the unrelated client-only text mod (strrefs 3, 4).
    let find_strref = |db: &RecordDB, by: &str, key: &str| {
        db.talk_lines()
            .iter()
            .find(|line| line.by == by && line.key == key)
            .map(|line| line.strref)
    };
    assert_eq!(find_strref(&host_db, "sim-mod", "own_line"), Some(1));
    assert_eq!(find_strref(&host_db, "shared-text", "spell_name"), Some(2));
    assert_eq!(find_strref(&guest_db, "sim-mod", "own_line"), Some(1));
    assert_eq!(find_strref(&guest_db, "shared-text", "spell_name"), Some(2));
    assert_eq!(find_strref(&guest_db, "client-text", "hud_sub"), Some(3));
    assert_eq!(find_strref(&guest_db, "client-text", "hud_title"), Some(4));

    assert_eq!(
        host_db.sim_digest(),
        guest_db.sim_digest(),
        "inserting a client-only text mod before sim/shared-text mods must keep RecordDB::sim_digest equal"
    );

    // Changing the referenced text in `shared-text` MUST alter RecordDB::sim_digest.
    let shared_changed_dir = tmp.path().join("shared_text_changed");
    write(
        &shared_changed_dir.join("text/shared.toml"),
        b"[lines]\nspell_name = \"Different Spell Name\"\n",
    );
    let shared_changed = make_mod(&shared_changed_dir, "shared-text", "assets = true");
    let changed_db =
        RecordDB::build(Game::Kotor2, &index, &base, &[shared_changed, sim_mod]).unwrap();
    assert_ne!(
        host_db.sim_digest(),
        changed_db.sim_digest(),
        "changing a text line referenced by a sim mod must alter RecordDB::sim_digest"
    );
}

#[cfg(feature = "rig")]
#[test]
fn local_cache_digests_use_full_layer_content_while_join_uses_sim_digest() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::erf::{ErfKind, write as write_erf};
    use kjk_game::installs::{open, open_with_profile_in_store};
    use kjk_game::profile::LoadedProfile;

    let tmp = TempDir::new("local_cache_full_digest");
    let game_root = tmp.path().join("game");
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    write(&game_root.join("chitin.key"), &key);
    write(&game_root.join("data/models.bif"), b"BIFFV1  ");
    write(&game_root.join("modules/001ebo.rim"), b"RIM V1.0");
    write(&game_root.join("override/base.2da"), b"2DA V2.0\n");
    write(&game_root.join("streamvoice/placeholder.wav"), b"RIFF");
    let stock_tlk = fmt_odyssey::tlk::Tlk {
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
    };
    write(&game_root.join("dialog.tlk"), &stock_tlk.write().unwrap());

    let stock_saber = make_tpc_bytes(4, 4, 4, 0, 1, 64, b"blending additive\ndecal 1\n");
    let stock_wall = make_tpc_bytes(4, 4, 4, 0, 1, 64, b"envmaptexture cm_baremetal\n");
    let tpa = write_erf(
        ErfKind::Erf,
        &[
            ("w_lsabreblue01".into(), ResType::TPC, stock_saber),
            ("wall_stone".into(), ResType::TPC, stock_wall),
        ],
    )
    .unwrap();
    write(&game_root.join("texturepacks/swpc_tex_tpa.erf"), &tpa);

    let discovery = vfs::discover(|var| {
        (var == "KJK_KOTOR2").then(|| game_root.to_string_lossy().into_owned())
    });
    let store = store::Store::at(tmp.path().join("store"));
    let base_fp = fp_for(&game_root);
    let vanilla = open(&discovery, Game::Kotor2).unwrap();

    // 1. Saber recolour mod keeping stock `blending additive`:
    //    join digest matches vanilla, while local cache digests differ.
    let recolour_dir = tmp.path().join("mods/saber_recolour");
    write(
        &recolour_dir.join("mod.toml"),
        br#"
[mod]
id = "saber-recolour"
name = "Saber Recolour"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
assets = true
"#,
    );
    write(&recolour_dir.join("override/w_lsabreblue01.tga"), b"blue");
    write(
        &recolour_dir.join("override/w_lsabreblue01.txi"),
        b"blending additive\ndecal 1\n",
    );
    let recolour_profile = Profile {
        schema_version: 1,
        name: "recolour".into(),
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
                name: "saber-recolour".into(),
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(recolour_dir.clone()),
                namespace: None,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };
    let recolour_loaded = LoadedProfile::from_profile(recolour_profile, Some(tmp.path())).unwrap();
    let recolour_install =
        open_with_profile_in_store(&discovery, Game::Kotor2, &recolour_loaded, None, &store)
            .unwrap();
    assert_eq!(recolour_install.sim_profile_digest(), None);
    assert!(recolour_install.full_profile_digest().is_some());
    assert_eq!(
        recolour_install.sim_world(&base_fp),
        vanilla.sim_world(&base_fp),
        "saber recolour keeping stock additive must keep sim_world equal to vanilla"
    );
    assert_ne!(
        recolour_install.world(&base_fp),
        vanilla.world(&base_fp),
        "saber recolour must change Install::world for local caches"
    );
    assert_ne!(
        recolour_install.fast_world_digest(),
        vanilla.fast_world_digest(),
        "saber recolour must change Install::fast_world_digest for local caches"
    );
    assert_eq!(recolour_install.client_only_mods(), &["saber-recolour"]);

    // 2. Two TSLPatcher layers installing different non-additive `.txi` files:
    //    both stay client-only for join checks, but produce distinct local cache keys.
    let make_tslpatch_install = |tag: &str, txi_name: &str, txi_body: &[u8]| {
        let dir = tmp.path().join(format!("mods/{tag}"));
        write(
            &dir.join("tslpatchdata/changes.ini"),
            format!(
                "[InstallList]\ninstall_folder0=Override\n[install_folder0]\nFile0={txi_name}\n"
            )
            .as_bytes(),
        );
        write(&dir.join(format!("tslpatchdata/{txi_name}")), txi_body);
        let profile = Profile {
            schema_version: 1,
            name: tag.into(),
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
                    name: tag.into(),
                    kind: LayerKind::TslPatch,
                    enabled: true,
                    path: Some(dir),
                    namespace: None,
                    hidden_files: Vec::new(),
                },
            ],
            foundation: Default::default(),
            manager: Default::default(),
        };
        let loaded = LoadedProfile::from_profile(profile, Some(tmp.path())).unwrap();
        open_with_profile_in_store(&discovery, Game::Kotor2, &loaded, None, &store).unwrap()
    };

    let patch_a =
        make_tslpatch_install("patch_a", "wall_stone.txi", b"envmaptexture cm_baremetal\n");
    let patch_b = make_tslpatch_install("patch_b", "wall_stone.txi", b"envmaptexture cm_chrome\n");
    assert_eq!(patch_a.sim_profile_digest(), None);
    assert_eq!(patch_b.sim_profile_digest(), None);
    assert_eq!(patch_a.sim_world(&base_fp), vanilla.sim_world(&base_fp));
    assert_eq!(patch_b.sim_world(&base_fp), vanilla.sim_world(&base_fp));
    assert_ne!(patch_a.full_profile_digest(), patch_b.full_profile_digest());
    assert_ne!(patch_a.world(&base_fp), patch_b.world(&base_fp));
    assert_ne!(patch_a.fast_world_digest(), patch_b.fast_world_digest());

    // 3. TSLPatcher layer removing stock additive flag (`w_lsabreblue01.txi` empty):
    //    changes BOTH sim_world (join check) and local cache digests.
    let patch_rem = make_tslpatch_install("patch_rem", "w_lsabreblue01.txi", b"");
    assert!(patch_rem.sim_profile_digest().is_some());
    assert_ne!(patch_rem.sim_world(&base_fp), vanilla.sim_world(&base_fp));
    assert_ne!(patch_rem.world(&base_fp), vanilla.world(&base_fp));
    assert_ne!(patch_rem.fast_world_digest(), vanilla.fast_world_digest());

    // 4. Saber recolour before a sim mod: install refinement keeps sim_mod_index = 0
    //    consistently on LoadedProfile, inputs, components, and client_only_mods.
    let sim_dir = tmp.path().join("mods/bleed_sim");
    write(
        &sim_dir.join("mod.toml"),
        br#"
[mod]
id = "bleed-sim"
name = "Bleed Sim"
version = "1.0.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
inputs = true
components = true

[inputs.pulse]
name = "Pulse"
default_key = "F6"
kind = "action"
tag = 1

[components.bleed]
size = 4
sync = "all_peers"
"#,
    );
    let combo_profile = Profile {
        schema_version: 1,
        name: "combo".into(),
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
                name: "saber-recolour".into(),
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(recolour_dir),
                namespace: None,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                name: "bleed-sim".into(),
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(sim_dir),
                namespace: None,
                hidden_files: Vec::new(),
            },
        ],
        foundation: Default::default(),
        manager: Default::default(),
    };
    let combo_loaded = LoadedProfile::from_profile(combo_profile, Some(tmp.path())).unwrap();
    let combo_install =
        open_with_profile_in_store(&discovery, Game::Kotor2, &combo_loaded, None, &store).unwrap();
    let refined = combo_install.loaded_profile().unwrap();
    assert_eq!(refined.sim_mod_index_map.get("bleed-sim"), Some(&0));
    assert_eq!(refined.sim_mod_index_map.get("saber-recolour"), None);
    assert_eq!(refined.inputs.entries[0].mod_index, 0);
    assert_eq!(refined.components[0].mod_index, 0);
    assert_eq!(combo_install.client_only_mods(), &["saber-recolour"]);

    // 5. `kjk mod check` uses stock layers when an install is found, and stays
    //    conservative with a clear warning when no install is found.
    let empty_discovery = vfs::discover(|_| Some("/nonexistent-kjk-path".to_string()));
    let (code_with_install, json_with_install) = kjk::cli_mod::exec_check_with_discovery(
        &tmp.path().join("mods/saber_recolour"),
        kjk::cli_mod::OutputFormat::Json,
        false,
        &discovery,
    );
    assert_eq!(code_with_install, std::process::ExitCode::SUCCESS);
    let val_with: serde_json::Value = serde_json::from_str(&json_with_install).unwrap();
    assert_eq!(val_with["sim_impact"], "client_only");

    let (code_no_install, json_no_install) = kjk::cli_mod::exec_check_with_discovery(
        &tmp.path().join("mods/saber_recolour"),
        kjk::cli_mod::OutputFormat::Json,
        false,
        &empty_discovery,
    );
    assert_eq!(code_no_install, std::process::ExitCode::SUCCESS);
    let val_without: serde_json::Value = serde_json::from_str(&json_no_install).unwrap();
    assert_eq!(val_without["sim_impact"], "sim_affecting");
    let warnings = val_without["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().any(|w| w
            .as_str()
            .is_some_and(|s| s.contains("no tsl install was found"))),
        "expected conservative warning without install, got: {warnings:?}"
    );
}

#[test]
fn mod_path_check_rejects_traversal_windows_paths_and_escaping_symlinks() {
    approved_tests::init_stage_plugins();
    use std::path::Path;

    let tmp_root = TempDir::new("path-check");
    let mod_dir = tmp_root.path().join("mod-root");
    let audio_dir = mod_dir.join("audio");
    let outside_dir = tmp_root.path().join("outside");
    fs::create_dir_all(&audio_dir).expect("create mod audio dir");
    fs::create_dir_all(&outside_dir).expect("create outside dir");

    let good_file = audio_dir.join("pulse.wav");
    fs::write(&good_file, b"RIFF0123456789").expect("write good file");
    let outside_file = outside_dir.join("secret.wav");
    fs::write(&outside_file, b"SECRET").expect("write outside file");

    let unsafe_paths = [
        "",
        "/",
        "/etc/passwd",
        "/audio/pulse.wav",
        "..",
        "../outside/secret.wav",
        "audio/../../outside/secret.wav",
        "audio/..",
        ".",
        "./audio/pulse.wav",
        "audio/./pulse.wav",
        "audio/",
        "audio//pulse.wav",
        r"audio\pulse.wav",
        r"..\outside\secret.wav",
        r"\Windows\System32\drivers\etc\hosts",
        r"\\server\share\a.wav",
        r"\\?\C:\Windows\a.wav",
        "//server/share/a.wav",
        r"C:\Windows\a.wav",
        "C:/Windows/a.wav",
        "C:a.wav",
        "d:pulse.wav",
        "audio/pulse.wav\0",
        "audio/\0pulse.wav",
        "audio/pulse\n.wav",
        "audio/pulse\t.wav",
        "audio/pul sé.wav",
    ];

    for bad in unsafe_paths {
        assert!(
            !mod_abi::view::is_safe_mod_rel_path(bad),
            "is_safe_mod_rel_path must reject {bad:?}"
        );
        let err = record::read_mod_file_bounded(&mod_dir, bad, 1024)
            .expect_err("read_mod_file_bounded must reject unsafe path before filesystem I/O");
        assert!(
            matches!(err, record::ModFileReadError::UnsafePath),
            "expected UnsafePath for {bad:?}, got {err:?}"
        );
    }

    #[cfg(windows)]
    {
        for win_bad in [
            r"\\server\share\a.wav",
            r"\\?\C:\a.wav",
            r"C:\a.wav",
            "C:/a.wav",
            "C:a.wav",
            r"\Windows\a.wav",
        ] {
            let has_non_normal = Path::new(win_bad)
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)));
            assert!(
                has_non_normal,
                "Windows Path::components must flag {win_bad:?} as non-Normal"
            );
        }
    }

    for good in ["audio/pulse.wav", "pulse.wav", "sub-1/dir_2/clip.01.wav"] {
        assert!(
            mod_abi::view::is_safe_mod_rel_path(good),
            "is_safe_mod_rel_path must accept {good:?}"
        );
    }
    let bytes = record::read_mod_file_bounded(&mod_dir, "audio/pulse.wav", 64)
        .expect("read valid mod file");
    assert_eq!(bytes, b"RIFF0123456789");
    let too_big = record::read_mod_file_bounded(&mod_dir, "audio/pulse.wav", 4)
        .expect_err("oversized file must be rejected");
    assert!(matches!(
        too_big,
        record::ModFileReadError::TooLarge { limit: 4 }
    ));

    let link_path = audio_dir.join("escape.wav");
    #[cfg(unix)]
    let link_created = std::os::unix::fs::symlink(&outside_file, &link_path).is_ok();
    #[cfg(windows)]
    let link_created = std::os::windows::fs::symlink_file(&outside_file, &link_path).is_ok();
    if link_created {
        let err = record::read_mod_file_bounded(&mod_dir, "audio/escape.wav", 1024)
            .expect_err("symlink escaping mod folder must be rejected");
        assert!(
            matches!(err, record::ModFileReadError::OutsideRoot { .. }),
            "expected OutsideRoot for escaping symlink, got {err:?}"
        );
    } else {
        #[cfg(unix)]
        panic!("creating test symlink failed on Unix");
    }
    let _ = Path::new("");
}
