//! Tests for kjk Studio mods with Phase 4.7 co-op lobby sync (`MASTER-PLAN.md`,
//! section 5.10 and milestone M6):
//!
//! - `studio_mod_syncs_in_lobby`: signed redistributable `engine_api = "0.4"`
//!   Studio `.kjkmod` (with `areas/`, `maps/`, `lighting/`, and `bakes/`)
//!   passes the copied-room check, registers in `SyncCatalog`, is offered by
//!   `evaluate_sync_gate` in `HostPhase::LobbyOrIdle` (and refused with
//!   `Refusal::SyncUnavailable` in `HostPhase::RunningGameplay`), transfers
//!   chunk-by-chunk through `SyncDownloadSession` with `blake3::hazmat`
//!   verification and `ModSyncConsentModal`, commits atomically to
//!   `synced-mods/<digest>.kjkmod`, and mounts directly via `ModSource::Archive`.
//! - `copied_room_never_synced`: a redistributable `.kjkmod` containing a
//!   copied stock room file (whether inside `modules/*.mod` or loose in
//!   `override/`, even renamed) is refused by `check_archive_copied_stock_rooms`
//!   before `SyncCatalog` registration and is never offered to joining players;
//!   missing stock installs fail closed (D26); recipe-based Studio map mods pass.
//! - With `--features rig`: full end-to-end host/guest test through
//!   `kjk_game::mod_sync::build_host_sync_plan`, `open_with_profile_in_store`,
//!   `Install::sim_world`, `Credentials::check`, client-only `bakes/` mod
//!   isolation, and `kjk mod pack`'s 64 MiB co-op sync warning.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fmt_odyssey::ResType;
use fmt_odyssey::bwm::{WalkFace, Walkmesh};
use fmt_odyssey::erf::{ErfKind, write as write_erf};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};
use fmt_odyssey::mdl::WrittenMesh;
use level_data::map::{MapFile, MapRoom, RoomSource};
use map_build::copied::{CopiedRoomError, check_archive_copied_stock_rooms};
use net::handshake::{ClientModsSummary, Credentials, GameFingerprint, Refusal};
use net::mod_sync::{
    HostPhase, SYNC_CHUNK_SIZE, SyncCatalog, SyncCatalogCandidate, SyncChunk, SyncDownloadSession,
    SyncGateDecision, SyncOffer, SyncPolicy, ViewSyncCapabilities, evaluate_sync_gate,
    synced_archive_path,
};
use record::ModSource;
use record::trust::{TofuStore, TrustRing, generate_signing_key, sign_kjkm};
use ui::mod_sync::{ModSyncConsentModal, ModSyncDecision, ModSyncRow, ModSyncTrustBadge};
use vfs::kjkm::{Compression, KjkmArchive};
use vfs::{Discovery, Game, Install};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kjk-studio-lobby-sync-{tag}-{}-{id}",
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
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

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
    .expect("minimal tlk writes")
}

fn minimal_jrl() -> Vec<u8> {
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

fn synthetic_kotor_install(scratch: &Scratch, name: &str, game: Game) -> (PathBuf, Discovery) {
    let (mdl1, mdx1) = synthetic_room_model("m13aa_01a", 1.0, "dan_wall", "m13aa_01a_lm0");
    let wok1 = synthetic_walkmesh(1.0);
    let lm1 = solid_tga(4, 4, [20, 40, 60, 255]);
    let med_tex = solid_tga(4, 4, [11, 22, 33, 255]);
    let low_tex = solid_tga(4, 4, [44, 55, 66, 255]);
    let shadowed_rim_wok = synthetic_walkmesh(3.25);

    let patch_erf = write_erf(
        ErfKind::Erf,
        &[
            ("m13aa_01a".to_string(), ResType::MDL, mdl1),
            ("m13aa_01a".to_string(), ResType::MDX, mdx1),
            ("m13aa_01a".to_string(), ResType::WOK, wok1),
            ("m13aa_01a_lm0".to_string(), ResType::TGA, lm1),
            ("global".to_string(), ResType::JRL, minimal_jrl()),
        ],
    )
    .expect("patch.erf writes");

    let tpb_erf = write_erf(
        ErfKind::Erf,
        &[("med_wall".to_string(), ResType::TGA, med_tex)],
    )
    .expect("swpc_tex_tpb.erf writes");
    let tpc_erf = write_erf(
        ErfKind::Erf,
        &[("low_wall".to_string(), ResType::TGA, low_tex)],
    )
    .expect("swpc_tex_tpc.erf writes");

    let stock_mod = write_erf(
        ErfKind::Mod,
        &[(
            "danm13".to_string(),
            ResType::LYT,
            b"roomcount 0\ndone\n".to_vec(),
        )],
    )
    .expect("danm13.mod writes");
    let stock_rim = synthetic_rim(&[("rim_room", ResType::WOK, &shadowed_rim_wok)]);

    let key = empty_chitin_key();
    let tlk = minimal_tlk();
    let root = scratch.folder(
        name,
        &[
            ("chitin.key", &key),
            ("dialog.tlk", &tlk),
            ("data/models.bif", b"BIFFV1  "),
            ("patch.erf", &patch_erf),
            ("texturepacks/swpc_tex_tpb.erf", &tpb_erf),
            ("texturepacks/swpc_tex_tpc.erf", &tpc_erf),
            ("modules/danm13.mod", &stock_mod),
            ("modules/danm13.rim", &stock_rim),
            ("streamwaves/placeholder.wav", b"RIFF"),
        ],
    );
    let install = Install {
        game,
        root: root.clone(),
        data_root: root.clone(),
        source: vfs::Source::Env(game.env_var()),
        store: vfs::Store::Unknown,
        markers: Vec::new(),
        workshop: false,
        ja_mod: None,
    };
    let discovery = Discovery {
        installs: vec![install],
        refusals: Vec::new(),
    };
    (root, discovery)
}

/// Builds a minimal valid `RIM V1.0` archive holding `entries`.
fn synthetic_rim(entries: &[(&str, ResType, &[u8])]) -> Vec<u8> {
    const HEADER_LEN: usize = 120;
    const RECORD_LEN: usize = 32;
    let table_offset = HEADER_LEN;
    let data_start = table_offset + entries.len() * RECORD_LEN;
    let mut out = vec![0u8; data_start];
    out[..8].copy_from_slice(b"RIM V1.0");
    out[12..16].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    out[16..20].copy_from_slice(&(table_offset as u32).to_le_bytes());
    for (idx, (resref, restype, payload)) in entries.iter().enumerate() {
        let offset = out.len() as u32;
        let size = payload.len() as u32;
        out.extend_from_slice(payload);
        let rec = table_offset + idx * RECORD_LEN;
        let name = resref.as_bytes();
        let copy = name.len().min(16);
        out[rec..rec + copy].copy_from_slice(&name[..copy]);
        out[rec + 16..rec + 18].copy_from_slice(&(restype.0 as u16).to_le_bytes());
        out[rec + 20..rec + 24].copy_from_slice(&(idx as u32).to_le_bytes());
        out[rec + 24..rec + 28].copy_from_slice(&offset.to_le_bytes());
        out[rec + 28..rec + 32].copy_from_slice(&size.to_le_bytes());
    }
    out
}

fn sample_studio_manifest(mod_id: &str, redistributable: bool, caps: &str) -> String {
    format!(
        "[mod]\n\
         id = \"{mod_id}\"\n\
         name = \"Studio Sync Test\"\n\
         version = \"1.0.0\"\n\
         schema_version = 1\n\
         game = \"k1\"\n\
         engine_api = \"0.4\"\n\
         redistributable = {redistributable}\n\
         \n\
         [capabilities]\n\
         {caps}\n"
    )
}

fn sample_studio_area_toml() -> &'static str {
    r#"schema_version = 1
module = "danm13"

[[box]]
name = "studio.bridge"
centre = [10.0, 4.0, 1.0]
size = [2.0, 2.0, 0.25]
yaw = 0.0
role = "walkable"

[[link]]
name = "studio.jump_gap"
kind = "jump"
from = [9.0, 4.0, 1.125]
to = [11.5, 4.0, 1.125]
"#
}

fn sample_studio_map_recipe(module: &str) -> String {
    let map = MapFile {
        module: module.to_string(),
        title: "Studio Sync Arena".to_string(),
        base: "danm13".to_string(),
        entry: [0.0, 0.0, 1.0],
        entry_facing: 0.0,
        module_scripts: BTreeMap::new(),
        ja_sky: None,
        rooms: vec![MapRoom {
            source: RoomSource::Kotor {
                model: "m13aa_01a".to_string(),
            },
            from: [0.0, 0.0, 0.0],
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            dry: false,
        }],
    };
    map.check().expect("sample studio map valid");
    map.write()
}

/// A signed, redistributable `engine_api = "0.4"` Studio `.kjkmod` archive
/// (with area boxes + nav links, a recipe-based new map, lighting kinds, and a
/// multi-chunk custom bake) registers cleanly in `SyncCatalog`, is offered by
/// `evaluate_sync_gate` in `HostPhase::LobbyOrIdle` (refused with
/// `Refusal::SyncUnavailable` in `HostPhase::RunningGameplay`), transfers
/// chunk-by-chunk with `blake3::hazmat` verification and consent, commits
/// atomically to `synced-mods/<digest>.kjkmod`, and mounts directly through
/// `ModSource::Archive` with all Studio level files intact.
#[test]
fn studio_mod_syncs_in_lobby() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("studio-sync");
    let (_k1_root, discovery) = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
    let synced_dir = scratch.path().join(store::SYNCED_MODS);

    let manifest_toml = sample_studio_manifest(
        "studio-coop-arena",
        true,
        "areas = true\nmaps = true\nlighting = true",
    );
    let map_toml = sample_studio_map_recipe("sync_arena");
    let kinds_toml = "schema_version = 1\n\n[[kind]]\ntexture = \"dan_lamp\"\non = \"room\"\nform = \"faint\"\ncolour = [1.0, 0.9, 0.7]\nreach = 4.0\nstrength = 2.0\n";
    // Multi-chunk (> 32 KiB) custom bake file so chunked transfer exercises > 1 chunk.
    let custom_bake_klm: Vec<u8> = (0..(SYNC_CHUNK_SIZE + 4096))
        .map(|i| ((i * 29 + 7) & 0xFF) as u8)
        .collect();

    let entries = vec![
        ("mod.toml".to_string(), manifest_toml.into_bytes()),
        (
            "areas/danm13.toml".to_string(),
            sample_studio_area_toml().as_bytes().to_vec(),
        ),
        ("maps/sync_arena.toml".to_string(), map_toml.into_bytes()),
        (
            "lighting/kinds.toml".to_string(),
            kinds_toml.as_bytes().to_vec(),
        ),
        ("bakes/danm13/m13aa_01a.klm".to_string(), custom_bake_klm),
    ];
    let unsigned = KjkmArchive::pack_entries(&entries, Compression::Store).expect("pack studio");
    let signing_key = generate_signing_key().expect("keygen");
    let pubkey = signing_key.verifying_key().to_bytes();
    let signed_bytes = sign_kjkm(&unsigned, &signing_key).expect("sign studio");
    let parsed = Arc::new(
        KjkmArchive::from_bytes(Arc::from(signed_bytes.as_slice())).expect("parse studio"),
    );

    // 1. Level-file capability check and section 5.10 copied-room check pass.
    let manifest = record::ModManifest::from_toml(
        std::str::from_utf8(&parsed.read_entry("mod.toml").unwrap()).unwrap(),
    )
    .expect("manifest");
    record::check_level_files(&manifest, &ModSource::Archive(Arc::clone(&parsed)))
        .expect("studio level files valid");
    check_archive_copied_stock_rooms(
        &manifest.id,
        manifest.game,
        manifest.redistributable,
        &parsed,
        &discovery,
    )
    .expect("recipe Studio mod passes copied-room check");
    assert!(
        record::classify_mod_sim_impact_in(
            &manifest,
            &ModSource::Archive(Arc::clone(&parsed)),
            None,
            None,
            None,
        )
        .is_sim_affecting(),
        "Studio mod with boxes/links/maps must be classified as sim-affecting"
    );

    // 2. Register into SyncCatalog and evaluate the lobby-only sync gate.
    let entry_paths: Vec<String> = parsed.entries().iter().map(|e| e.path.clone()).collect();
    let mut catalog = SyncCatalog::new();
    catalog
        .register(SyncCatalogCandidate {
            mod_id: &manifest.id,
            version: &manifest.version,
            mod_digest: parsed.mod_digest(),
            layer_is_kjkm: true,
            redistributable: manifest.redistributable,
            entry_paths: &entry_paths,
            pubkey: Some(pubkey),
            view_capabilities: ViewSyncCapabilities::default(),
            archive_bytes: signed_bytes.clone(),
        })
        .expect("register Studio mod in SyncCatalog");

    let host_creds = Credentials {
        build: "studio-sha".to_string(),
        rules_edition: rules::EDITION,
        combat_modes: Vec::new(),
        sync_capable: true,
        games: vec![GameFingerprint {
            game: "k1".to_string(),
            digest: [0xA1; 32],
            groups: vec![
                ("data".to_string(), [0x11; 32]),
                ("profile".to_string(), [0x22; 32]),
            ],
        }],
        name: "host".to_string(),
        reconnect: None,
        player: 1,
        client_mods: ClientModsSummary::default(),
        target: Default::default(),
    };
    let guest_creds = Credentials {
        build: "studio-sha".to_string(),
        rules_edition: rules::EDITION,
        combat_modes: Vec::new(),
        sync_capable: true,
        games: vec![GameFingerprint {
            game: "k1".to_string(),
            digest: [0xB2; 32],
            groups: vec![("data".to_string(), [0x11; 32])],
        }],
        name: "guest".to_string(),
        reconnect: None,
        player: 2,
        client_mods: ClientModsSummary::default(),
        target: Default::default(),
    };
    let req_mods = vec!["studio-coop-arena".to_string()];

    // Active gameplay must refuse sync.
    assert_eq!(
        evaluate_sync_gate(
            HostPhase::RunningGameplay,
            &catalog,
            &req_mods,
            &host_creds,
            &guest_creds,
            true,
            0x5150_7777,
        ),
        Err(Refusal::SyncUnavailable)
    );

    // Lobby phase offers the Studio mod over the wire.
    let offer = match evaluate_sync_gate(
        HostPhase::LobbyOrIdle,
        &catalog,
        &req_mods,
        &host_creds,
        &guest_creds,
        true,
        0x5150_7777,
    )
    .expect("lobby gate offers Studio mod")
    {
        SyncGateDecision::OfferMods(offer) => offer,
        other => panic!("expected OfferMods, got {other:?}"),
    };
    let mut offer_wire = Vec::new();
    offer.encode(&mut offer_wire).expect("encode SyncOffer");
    let decoded_offer = SyncOffer::decode(&offer_wire).expect("decode SyncOffer");
    assert_eq!(decoded_offer.mods.len(), 1);
    assert_eq!(decoded_offer.mods[0].mod_id, "studio-coop-arena");
    assert!(decoded_offer.mods[0].chunk_hashes.len() >= 2);

    // 3. Consent modal + chunked download + atomic cache commit.
    let modal = ModSyncConsentModal::new(
        "Host",
        vec![ModSyncRow {
            mod_id: decoded_offer.mods[0].mod_id.clone(),
            version: decoded_offer.mods[0].version.clone(),
            archive_bytes: decoded_offer.mods[0].archive_len,
            cached: false,
            mod_digest: decoded_offer.mods[0].mod_digest,
            short_digest: decoded_offer.mods[0].short_digest(),
            trust: ModSyncTrustBadge::NewSigner,
            view_caps: Default::default(),
            sim_caps: vec![
                "areas".to_string(),
                "maps".to_string(),
                "lighting".to_string(),
            ],
        }],
    );
    assert!(matches!(modal.resolve(true), ModSyncDecision::Accept));

    let trust_ring = TrustRing::bundled();
    let tofu = TofuStore::default();
    let policy = SyncPolicy {
        trust_ring: &trust_ring,
        tofu: &tofu,
        allow_unsigned: false,
    };
    let mut dl = SyncDownloadSession::new_with_policy(decoded_offer.clone(), &synced_dir, &policy)
        .expect("init download session");
    for (mod_index, chunk_index) in dl.missing_chunks() {
        let data = catalog
            .read_chunk(mod_index, chunk_index)
            .expect("host chunk");
        dl.receive_chunk(SyncChunk {
            token: decoded_offer.token,
            mod_index,
            chunk_index,
            data,
        })
        .expect("chunk verified");
    }
    let committed = dl.commit_atomic_with_policy(&policy).expect("commit");
    assert_eq!(committed.len(), 1);
    assert_eq!(
        committed[0],
        synced_archive_path(&synced_dir, &parsed.mod_digest())
    );

    // 4. Mount synced `.kjkmod` directly (never unpacked) and verify Studio files.
    let mounted = ModSource::open(&committed[0]).expect("mount synced archive");
    assert!(matches!(mounted, ModSource::Archive(_)));
    let mounted_manifest = mounted.manifest().expect("mounted manifest");
    record::check_level_files(&mounted_manifest, &mounted).expect("mounted level files valid");
    let level_summary = record::mod_level_files(&mounted).expect("level summary");
    assert!(level_summary.changes_sim);
    assert!(level_summary.needs.contains(&level_data::Capability::Areas));
    assert!(level_summary.needs.contains(&level_data::Capability::Maps));
    assert!(
        level_summary
            .needs
            .contains(&level_data::Capability::Lighting)
    );
    assert!(level_summary.files >= 4);
}

/// A redistributable `.kjkmod` containing a copied stock room file (whether in
/// `modules/*.mod` or loose in `override/`, even renamed) is refused by the
/// shared copied-room check before `SyncCatalog` registration and is never
/// offered to joining players; missing stock installs fail closed (D26); an
/// authentic recipe-based Studio map mod passes cleanly.
#[test]
fn copied_room_never_synced() {
    approved_tests::init_stage_plugins();
    let scratch = Scratch::new("copied-room-sync");
    let (_k1_root, discovery) = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
    let empty_discovery = Discovery::default();

    let stock_wok = synthetic_walkmesh(1.0);
    let stock_lm = solid_tga(4, 4, [20, 40, 60, 255]);
    let custom_wok = synthetic_walkmesh(9.5);

    // Case 1: Loose copied stock walkmesh in `override/` (renamed to disguise it).
    let loose_wok_manifest = sample_studio_manifest("copied-loose-wok", true, "assets = true");
    let loose_wok_bytes = KjkmArchive::pack_entries(
        &[
            ("mod.toml".to_string(), loose_wok_manifest.into_bytes()),
            ("override/disguised_room.wok".to_string(), stock_wok.clone()),
        ],
        Compression::Store,
    )
    .expect("pack loose wok");
    let loose_wok_archive =
        KjkmArchive::from_bytes(Arc::from(loose_wok_bytes.as_slice())).expect("parse");
    let err = check_archive_copied_stock_rooms(
        "copied-loose-wok",
        Game::Kotor1,
        true,
        &loose_wok_archive,
        &discovery,
    )
    .expect_err("loose copied stock walkmesh must be refused");
    assert!(
        matches!(err, CopiedRoomError::Copied(ref hit) if hit.mod_path == "override/disguised_room.wok" && hit.stock_resref == "m13aa_01a"),
        "unexpected error: {err:?}"
    );
    assert!(
        err.to_string().contains(".wok") && !err.to_string().contains("0x07e7"),
        "error text should show extension rather than raw hex: {err}"
    );

    // Case 2: Loose copied stock lightmap TGA in `override/`.
    let loose_lm_manifest = sample_studio_manifest("copied-loose-lm", true, "assets = true");
    let loose_lm_bytes = KjkmArchive::pack_entries(
        &[
            ("mod.toml".to_string(), loose_lm_manifest.into_bytes()),
            ("override/stolen_lm.tga".to_string(), stock_lm),
        ],
        Compression::Store,
    )
    .expect("pack loose lm");
    let loose_lm_archive =
        KjkmArchive::from_bytes(Arc::from(loose_lm_bytes.as_slice())).expect("parse");
    let err = check_archive_copied_stock_rooms(
        "copied-loose-lm",
        Game::Kotor1,
        true,
        &loose_lm_archive,
        &discovery,
    )
    .expect_err("loose copied stock lightmap must be refused");
    assert!(
        matches!(err, CopiedRoomError::Copied(ref hit) if hit.stock_resref == "m13aa_01a_lm0"),
        "unexpected error: {err:?}"
    );

    // Case 2b: Copied textures from Medium (`swpc_tex_tpb.erf`) and Low (`swpc_tex_tpc.erf`) packs
    // and walkmesh from a stock `modules/*.rim` shadowed by `modules/*.mod` are all refused.
    for (label, rel, payload, expected_stock) in [
        (
            "copied-tpb",
            "override/med_copy.tga",
            solid_tga(4, 4, [11, 22, 33, 255]),
            "med_wall",
        ),
        (
            "copied-tpc",
            "override/low_copy.tga",
            solid_tga(4, 4, [44, 55, 66, 255]),
            "low_wall",
        ),
        (
            "copied-shadowed-rim",
            "override/rim_copy.wok",
            synthetic_walkmesh(3.25),
            "rim_room",
        ),
    ] {
        let m = sample_studio_manifest(label, true, "assets = true");
        let b = KjkmArchive::pack_entries(
            &[
                ("mod.toml".to_string(), m.into_bytes()),
                (rel.to_string(), payload),
            ],
            Compression::Store,
        )
        .expect("pack");
        let a = KjkmArchive::from_bytes(Arc::from(b.as_slice())).expect("parse");
        let err = check_archive_copied_stock_rooms(label, Game::Kotor1, true, &a, &discovery)
            .expect_err("copied stock resource must be refused");
        assert!(
            matches!(err, CopiedRoomError::Copied(ref hit) if hit.stock_resref == expected_stock),
            "{label}: unexpected error: {err:?}"
        );
    }

    // Case 3: Copied stock walkmesh inside `modules/stolen.mod`, `lips/danm13_loc.mod`,
    // and `modules/stolen.rim` are all caught.
    let stolen_mod_erf = write_erf(
        ErfKind::Mod,
        &[("renamed_room".to_string(), ResType::WOK, stock_wok.clone())],
    )
    .expect("erf");
    let stolen_rim = synthetic_rim(&[("rim_copy", ResType::WOK, &stock_wok)]);
    for (label, rel, container_bytes, expected_resref) in [
        (
            "copied-erf-mod",
            "modules/stolen.mod",
            &stolen_mod_erf,
            "renamed_room",
        ),
        (
            "copied-lips-mod",
            "lips/danm13_loc.mod",
            &stolen_mod_erf,
            "renamed_room",
        ),
        (
            "copied-mod-rim",
            "modules/stolen.rim",
            &stolen_rim,
            "rim_copy",
        ),
    ] {
        let mod_manifest = sample_studio_manifest(label, true, "assets = true");
        let mod_bytes = KjkmArchive::pack_entries(
            &[
                ("mod.toml".to_string(), mod_manifest.into_bytes()),
                (rel.to_string(), container_bytes.clone()),
            ],
            Compression::Store,
        )
        .expect("pack container");
        let mod_archive = KjkmArchive::from_bytes(Arc::from(mod_bytes.as_slice())).expect("parse");
        let err =
            check_archive_copied_stock_rooms(label, Game::Kotor1, true, &mod_archive, &discovery)
                .expect_err("copied stock room inside container must be refused");
        assert!(
            matches!(err, CopiedRoomError::Copied(ref hit) if hit.mod_resref == expected_resref),
            "{label}: unexpected error: {err:?}"
        );
    }

    // Case 4: Missing stock install fails closed when room-file candidates exist (D26).
    let custom_manifest = sample_studio_manifest("custom-room-asset", true, "assets = true");
    let custom_bytes = KjkmArchive::pack_entries(
        &[
            ("mod.toml".to_string(), custom_manifest.into_bytes()),
            ("override/custom_floor.wok".to_string(), custom_wok),
        ],
        Compression::Store,
    )
    .expect("pack custom");
    let custom_archive =
        KjkmArchive::from_bytes(Arc::from(custom_bytes.as_slice())).expect("parse");
    assert!(
        matches!(
            check_archive_copied_stock_rooms(
                "custom-room-asset",
                Game::Kotor1,
                true,
                &custom_archive,
                &empty_discovery,
            ),
            Err(CopiedRoomError::MissingInstall { .. })
        ),
        "missing stock install must fail closed when room-file candidates are present"
    );
    // With stock install present, authentic non-stock custom walkmesh passes!
    check_archive_copied_stock_rooms(
        "custom-room-asset",
        Game::Kotor1,
        true,
        &custom_archive,
        &discovery,
    )
    .expect("original custom walkmesh passes when stock install is present");

    // Case 5: Recipe-based Studio map mod contains no room files and passes even without stock install.
    let recipe_manifest = sample_studio_manifest("recipe-arena", true, "maps = true");
    let recipe_bytes = KjkmArchive::pack_entries(
        &[
            ("mod.toml".to_string(), recipe_manifest.into_bytes()),
            (
                "maps/recipe_arena.toml".to_string(),
                sample_studio_map_recipe("recipe_arena").into_bytes(),
            ),
        ],
        Compression::Store,
    )
    .expect("pack recipe");
    let recipe_archive =
        KjkmArchive::from_bytes(Arc::from(recipe_bytes.as_slice())).expect("parse");
    check_archive_copied_stock_rooms(
        "recipe-arena",
        Game::Kotor1,
        true,
        &recipe_archive,
        &empty_discovery,
    )
    .expect("recipe-only Studio mod passes without stock install");

    // Confirm the catalog never receives a refused mod, so evaluate_sync_gate never offers it.
    let catalog = SyncCatalog::new();
    let host_creds = Credentials {
        build: "sha".to_string(),
        rules_edition: rules::EDITION,
        combat_modes: Vec::new(),
        sync_capable: true,
        games: vec![GameFingerprint {
            game: "k1".to_string(),
            digest: [0x10; 32],
            groups: vec![
                ("data".to_string(), [0x11; 32]),
                ("profile".to_string(), [0x22; 32]),
            ],
        }],
        name: "host".to_string(),
        reconnect: None,
        player: 1,
        client_mods: ClientModsSummary::default(),
        target: Default::default(),
    };
    let peer_creds = Credentials {
        build: "sha".to_string(),
        rules_edition: rules::EDITION,
        combat_modes: Vec::new(),
        sync_capable: true,
        games: vec![GameFingerprint {
            game: "k1".to_string(),
            digest: [0x12; 32],
            groups: vec![("data".to_string(), [0x11; 32])],
        }],
        name: "guest".to_string(),
        reconnect: None,
        player: 2,
        client_mods: ClientModsSummary::default(),
        target: Default::default(),
    };
    assert!(matches!(
        evaluate_sync_gate(
            HostPhase::LobbyOrIdle,
            &catalog,
            &["copied-loose-wok".to_string()],
            &host_creds,
            &peer_creds,
            true,
            0x9999,
        ),
        Err(Refusal::GameData { .. })
    ));
}

#[cfg(feature = "rig")]
mod rig {
    use std::process::ExitCode;

    use super::*;
    use kjk::cli_mod::OutputFormat;
    use kjk::cli_mod_pkg::{PackCompression, exec_pack_with_discovery, pack_sync_warnings};
    use kjk_game::installs::open_with_profile_in_store;
    use kjk_game::mod_sync::{
        HostSyncSkipReason, build_host_sync_plan, profile_with_synced_archives,
    };
    use kjk_game::profile::LoadedProfile;
    use net::mod_sync::MAX_SYNC_ARCHIVE_BYTES;
    use store::Store;
    use vfs::profile::{LayerKind, Profile, ProfileLayer};

    fn credentials_for_install(
        install: &kjk_game::installs::Install,
        profile: Option<&LoadedProfile>,
        name: &str,
        cache_path: &Path,
    ) -> Credentials {
        let mut progress = |_done: u64, _total: u64| {};
        let print = vfs::fingerprint::world_fingerprint(
            install.game,
            &install.index,
            cache_path,
            &mut progress,
        )
        .expect("fingerprint");
        let world = install.sim_world(&print);
        let rules_edition = profile
            .map(|p| p.rules.handshake_edition())
            .unwrap_or(rules::EDITION);
        Credentials {
            build: "studio-rig-sha".to_string(),
            rules_edition,
            combat_modes: Vec::new(),
            sync_capable: true,
            games: vec![GameFingerprint {
                game: install.game.key().to_string(),
                digest: world.digest,
                groups: world.groups,
            }],
            name: name.to_string(),
            reconnect: None,
            player: 0,
            client_mods: ClientModsSummary::from_ids(install.client_only_mods()),
            target: Default::default(),
        }
    }

    /// Full host-to-guest end-to-end lobby sync of a signed `engine_api = "0.4"`
    /// Studio `.kjkmod` alongside a separate client-only `bakes/` mod:
    /// - Host builds `HostSyncPlan` from its `LoadedProfile`: the sim-affecting
    ///   Studio mod is registered; the client-only `bakes/` mod stays local and
    ///   is omitted from `required_sim_mods`.
    /// - Guest without the Studio mod hits `SyncGateDecision::OfferMods`,
    ///   downloads all chunks, commits to `synced-mods/<digest>.kjkmod`, and
    ///   mounts the archive directly via `profile_with_synced_archives`.
    /// - After mounting, guest's `sim_profile_digest` and `LevelData` (area
    ///   box, nav link, map recipe) match the host, `evaluate_gate` returns
    ///   `ReadyToJoin`, and `Credentials::check` succeeds.
    #[test]
    fn studio_mod_syncs_in_lobby_rig_mount_and_handshake() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("rig-studio-sync");
        let (_k1_root, discovery) = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
        let host_store = Store::at(scratch.path().join("host-store"));
        let guest_store = Store::at(scratch.path().join("guest-store"));
        let synced_dir = scratch.path().join(store::SYNCED_MODS);
        let fp_cache = scratch.path().join("fp-cache.bin");

        let signing_key = generate_signing_key().expect("keygen");

        // 1. Signed sim-affecting Studio mod (areas box + link + map recipe).
        let sim_manifest =
            sample_studio_manifest("studio-sim-mod", true, "areas = true\nmaps = true");
        let sim_unsigned = KjkmArchive::pack_entries(
            &[
                ("mod.toml".to_string(), sim_manifest.into_bytes()),
                (
                    "areas/danm13.toml".to_string(),
                    sample_studio_area_toml().as_bytes().to_vec(),
                ),
                (
                    "maps/coop_arena.toml".to_string(),
                    sample_studio_map_recipe("coop_arena").into_bytes(),
                ),
            ],
            Compression::Store,
        )
        .expect("pack sim");
        let sim_signed = sign_kjkm(&sim_unsigned, &signing_key).expect("sign sim");
        let sim_path = scratch.path().join("studio-sim-mod.kjkmod");
        fs::write(&sim_path, &sim_signed).expect("write sim archive");

        // 2. Separate client-only lighting/bakes mod on the host (should NOT be
        //    required or forced over sync).
        let bake_manifest = sample_studio_manifest("studio-client-bakes", true, "lighting = true");
        let bake_unsigned = KjkmArchive::pack_entries(
            &[
                ("mod.toml".to_string(), bake_manifest.into_bytes()),
                ("bakes/danm13/m13aa_01a.klm".to_string(), vec![0x5A; 1024]),
            ],
            Compression::Store,
        )
        .expect("pack bakes");
        let bake_signed = sign_kjkm(&bake_unsigned, &signing_key).expect("sign bakes");
        let bake_path = scratch.path().join("studio-client-bakes.kjkmod");
        fs::write(&bake_path, &bake_signed).expect("write bakes archive");

        // 3. Host opens its profile and builds `HostSyncPlan`.
        let host_profile_spec = Profile {
            schema_version: Profile::SCHEMA_VERSION,
            name: "host-studio".to_string(),
            game: Game::Kotor1,
            layers: vec![
                ProfileLayer {
                    name: "base".to_string(),
                    kind: LayerKind::Install,
                    path: None,
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
                ProfileLayer {
                    kind: LayerKind::KjkMod,
                    name: "studio-sim-mod".to_string(),
                    path: Some(sim_path.clone()),
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
                ProfileLayer {
                    kind: LayerKind::KjkMod,
                    name: "studio-client-bakes".to_string(),
                    path: Some(bake_path.clone()),
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
            ],
            rules_override: None,
            foundation: Default::default(),
            manager: Default::default(),
        };
        let trust_ring = TrustRing::bundled();
        let tofu = TofuStore::default();
        let host_loaded =
            LoadedProfile::from_profile_with_trust(host_profile_spec, None, &trust_ring, &tofu)
                .expect("host LoadedProfile");
        let host_install =
            open_with_profile_in_store(&discovery, Game::Kotor1, &host_loaded, None, &host_store)
                .expect("host install");
        let host_plan = build_host_sync_plan(&host_loaded, &discovery);
        assert!(
            host_plan.skipped.is_empty(),
            "skipped: {:?}",
            host_plan.skipped
        );
        assert_eq!(host_plan.required_sim_mods, vec!["studio-sim-mod"]);
        assert!(host_plan.covers_all_required());

        // 4. Guest starts with stock profile (no Studio mod).
        let guest_empty_spec = Profile {
            schema_version: Profile::SCHEMA_VERSION,
            name: "guest-stock".to_string(),
            game: Game::Kotor1,
            layers: vec![ProfileLayer {
                name: "base".to_string(),
                kind: LayerKind::Install,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            }],
            rules_override: None,
            foundation: Default::default(),
            manager: Default::default(),
        };
        let guest_empty_loaded =
            LoadedProfile::from_profile_with_trust(guest_empty_spec, None, &trust_ring, &tofu)
                .expect("guest empty LoadedProfile");
        let guest_empty_install = open_with_profile_in_store(
            &discovery,
            Game::Kotor1,
            &guest_empty_loaded,
            None,
            &guest_store,
        )
        .expect("guest empty install");

        let host_creds =
            credentials_for_install(&host_install, Some(&host_loaded), "host", &fp_cache);
        let guest_creds_before = credentials_for_install(
            &guest_empty_install,
            Some(&guest_empty_loaded),
            "guest",
            &fp_cache,
        );
        assert!(
            Credentials::check(&host_creds, &guest_creds_before).is_err(),
            "guest without Studio mod must not pass direct handshake"
        );

        // RunningGameplay refuses sync; LobbyOrIdle offers ONLY `studio-sim-mod`.
        assert_eq!(
            host_plan.evaluate_gate(
                HostPhase::RunningGameplay,
                &host_creds,
                &guest_creds_before,
                true,
                0xC001,
            ),
            Err(Refusal::SyncUnavailable)
        );
        let offer = match host_plan
            .evaluate_gate(
                HostPhase::LobbyOrIdle,
                &host_creds,
                &guest_creds_before,
                true,
                0xC001,
            )
            .expect("lobby gate offers Studio mod")
        {
            SyncGateDecision::OfferMods(offer) => offer,
            other => panic!("expected OfferMods, got {other:?}"),
        };
        assert_eq!(offer.mods.len(), 1);
        assert_eq!(offer.mods[0].mod_id, "studio-sim-mod");

        // 5. Guest downloads and commits `studio-sim-mod` into `synced-mods/`.
        let policy = SyncPolicy {
            trust_ring: &trust_ring,
            tofu: &tofu,
            allow_unsigned: false,
        };
        let mut dl = SyncDownloadSession::new_with_policy(offer.clone(), &synced_dir, &policy)
            .expect("download session");
        for (mod_index, chunk_index) in dl.missing_chunks() {
            let data = host_plan
                .catalog
                .read_chunk(mod_index, chunk_index)
                .expect("chunk");
            dl.receive_chunk(SyncChunk {
                token: offer.token,
                mod_index,
                chunk_index,
                data,
            })
            .expect("verified chunk");
        }
        let synced_paths = dl.commit_atomic_with_policy(&policy).expect("commit");
        assert_eq!(synced_paths.len(), 1);

        // 6. Guest mounts synced archive directly via `profile_with_synced_archives`
        //    and re-runs handshake!
        let guest_synced_spec = profile_with_synced_archives(None, Game::Kotor1, &synced_paths);
        let guest_synced_loaded =
            LoadedProfile::from_profile_with_trust(guest_synced_spec, None, &trust_ring, &tofu)
                .expect("guest synced LoadedProfile");
        let guest_synced_install = open_with_profile_in_store(
            &discovery,
            Game::Kotor1,
            &guest_synced_loaded,
            None,
            &guest_store,
        )
        .expect("guest synced install");

        assert_eq!(
            guest_synced_install.sim_profile_digest(),
            host_install.sim_profile_digest(),
            "synced guest must match host sim_profile_digest even though host also has client-only bakes"
        );
        let guest_area = guest_synced_install
            .level_data()
            .areas
            .get("danm13")
            .expect("synced danm13 area");
        assert_eq!(guest_area.boxes.len(), 1);
        assert_eq!(guest_area.links.len(), 1);
        assert!(
            guest_synced_install
                .level_data()
                .maps
                .contains_key("coop_arena"),
            "synced guest must have map recipe"
        );

        let guest_creds_after = credentials_for_install(
            &guest_synced_install,
            Some(&guest_synced_loaded),
            "guest",
            &fp_cache,
        );
        assert_eq!(
            host_plan.evaluate_gate(
                HostPhase::LobbyOrIdle,
                &host_creds,
                &guest_creds_after,
                true,
                0xC002,
            ),
            Ok(SyncGateDecision::ReadyToJoin)
        );
        Credentials::check(&host_creds, &guest_creds_after)
            .expect("synced guest passes Credentials::check");

        // 7. Verify `build_host_sync_plan` serves the mounted in-memory archive bytes
        //    even if the `.kjkmod` file on disk is stripped/corrupted after load.
        fs::write(&sim_path, &sim_unsigned).expect("strip signature on disk after mount");
        let after_tamper_plan = build_host_sync_plan(&host_loaded, &discovery);
        assert!(after_tamper_plan.skipped.is_empty());
        let after_offer = after_tamper_plan
            .catalog
            .build_offer(0xC003, rules::EDITION);
        assert!(
            after_offer.mods[0].signature.is_some(),
            "host must serve the mounted signed in-memory bytes, not tampered disk bytes"
        );

        // 8. Verify `profile_with_synced_archives(Some(&base), ...)` handles:
        //    (a) re-enabling a matching disabled KjkMod layer,
        //    (b) superseding an existing ModFolder with the same mod_id, and
        //    (c) falling back to a clean game profile when base.game != game.
        let old_folder = scratch.folder(
            "old-studio-sim-folder",
            &[
                (
                    "mod.toml",
                    sample_studio_manifest("studio-sim-mod", true, "areas = true").as_bytes(),
                ),
                ("areas/danm13.toml", sample_studio_area_toml().as_bytes()),
            ],
        );
        let base_with_disabled_and_dup = Profile {
            schema_version: Profile::SCHEMA_VERSION,
            name: "guest-base".to_string(),
            game: Game::Kotor1,
            layers: vec![
                ProfileLayer {
                    name: "base".to_string(),
                    kind: LayerKind::Install,
                    path: None,
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
                ProfileLayer {
                    name: "disabled-synced".to_string(),
                    kind: LayerKind::KjkMod,
                    path: Some(synced_paths[0].clone()),
                    namespace: None,
                    enabled: false,
                    hidden_files: Vec::new(),
                },
                ProfileLayer {
                    name: "old-loose".to_string(),
                    kind: LayerKind::ModFolder,
                    path: Some(old_folder),
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
            ],
            rules_override: None,
            foundation: Default::default(),
            manager: Default::default(),
        };
        let merged = profile_with_synced_archives(
            Some(&base_with_disabled_and_dup),
            Game::Kotor1,
            &synced_paths,
        );
        assert_eq!(merged.game, Game::Kotor1);
        let kjkmod_layers: Vec<_> = merged
            .layers
            .iter()
            .filter(|l| l.kind == LayerKind::KjkMod)
            .collect();
        assert_eq!(kjkmod_layers.len(), 1);
        assert!(
            kjkmod_layers[0].enabled,
            "disabled matching layer must be enabled"
        );
        assert!(
            merged.layers.iter().all(|l| l.kind != LayerKind::ModFolder),
            "existing loose ModFolder with same mod_id must be superseded"
        );
        LoadedProfile::from_profile_with_trust(merged, None, &trust_ring, &tofu)
            .expect("merged synced profile solves cleanly without duplicate mod_id");

        let wrong_game_base = Profile {
            schema_version: Profile::SCHEMA_VERSION,
            name: "tsl-base".to_string(),
            game: Game::Kotor2,
            layers: Vec::new(),
            rules_override: None,
            foundation: Default::default(),
            manager: Default::default(),
        };
        let fallback =
            profile_with_synced_archives(Some(&wrong_game_base), Game::Kotor1, &synced_paths);
        assert_eq!(fallback.game, Game::Kotor1);
        assert!(fallback.layers.iter().any(|l| l.kind == LayerKind::Install));
    }

    /// Verifies that:
    /// 1. `build_host_sync_plan` refuses a redistributable `.kjkmod` containing
    ///    a copied stock room file (both loose in `override/` and inside
    ///    `modules/*.mod`) with `HostSyncSkipReason::CopiedStockRoom`, so it is
    ///    never registered in `SyncCatalog` or offered to joining players.
    /// 2. `kjk mod pack` reports `limits.sync_limit_bytes == 64 MiB` and warns
    ///    when a sim-affecting redistributable archive exceeds 64 MiB,
    ///    suggesting moving `bakes/` into a separate client-only mod (while not
    ///    warning for client-only or non-redistributable archives).
    #[test]
    fn copied_room_never_synced_rig_host_plan_and_64mib_pack_warning() {
        approved_tests::init_stage_plugins();
        let scratch = Scratch::new("rig-copied-and-64mib");
        let (_k1_root, discovery) = synthetic_kotor_install(&scratch, "k1", Game::Kotor1);
        let trust_ring = TrustRing::bundled();
        let tofu = TofuStore::default();

        let stock_wok = synthetic_walkmesh(1.0);
        let manifest_toml =
            sample_studio_manifest("host-copied-room", true, "areas = true\nassets = true");
        let copied_bytes = KjkmArchive::pack_entries(
            &[
                ("mod.toml".to_string(), manifest_toml.into_bytes()),
                (
                    "areas/danm13.toml".to_string(),
                    sample_studio_area_toml().as_bytes().to_vec(),
                ),
                ("override/copied_room.wok".to_string(), stock_wok.clone()),
            ],
            Compression::Store,
        )
        .expect("pack copied");
        let copied_path = scratch.path().join("host-copied-room.kjkmod");
        fs::write(&copied_path, &copied_bytes).expect("write copied archive");

        // Also test a `modules/stolen.mod` containing a copied stock walkmesh through `build_host_sync_plan`.
        let stolen_mod_erf = write_erf(
            ErfKind::Mod,
            &[("renamed_room".to_string(), ResType::WOK, stock_wok)],
        )
        .expect("stolen erf");
        let mod_manifest_toml =
            sample_studio_manifest("host-copied-mod", true, "areas = true\nassets = true");
        let copied_mod_bytes = KjkmArchive::pack_entries(
            &[
                ("mod.toml".to_string(), mod_manifest_toml.into_bytes()),
                (
                    "areas/danm13.toml".to_string(),
                    sample_studio_area_toml().as_bytes().to_vec(),
                ),
                ("modules/stolen.mod".to_string(), stolen_mod_erf),
            ],
            Compression::Store,
        )
        .expect("pack copied mod");
        let copied_mod_path = scratch.path().join("host-copied-mod.kjkmod");
        fs::write(&copied_mod_path, &copied_mod_bytes).expect("write copied mod archive");

        // Also test LooseFolder, NotRedistributable, and rules_override UnsyncableLayer skips.
        let loose_folder = scratch.folder(
            "loose-sim-mod",
            &[
                (
                    "mod.toml",
                    sample_studio_manifest("loose-sim-mod", true, "areas = true").as_bytes(),
                ),
                ("areas/danm13.toml", sample_studio_area_toml().as_bytes()),
            ],
        );
        let non_redist_bytes = KjkmArchive::pack_entries(
            &[
                (
                    "mod.toml".to_string(),
                    sample_studio_manifest("private-sim-mod", false, "areas = true").into_bytes(),
                ),
                (
                    "areas/danm13.toml".to_string(),
                    sample_studio_area_toml().as_bytes().to_vec(),
                ),
            ],
            Compression::Store,
        )
        .expect("pack private");
        let non_redist_path = scratch.path().join("private-sim-mod.kjkmod");
        fs::write(&non_redist_path, &non_redist_bytes).expect("write private");
        let rules_override_path = scratch.path().join("custom-rules.toml");
        fs::write(&rules_override_path, "").expect("write rules override");

        let profile_spec = Profile {
            schema_version: Profile::SCHEMA_VERSION,
            name: "host-copied".to_string(),
            game: Game::Kotor1,
            layers: vec![
                ProfileLayer {
                    name: "base".to_string(),
                    kind: LayerKind::Install,
                    path: None,
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
                ProfileLayer {
                    kind: LayerKind::KjkMod,
                    name: "host-copied-room".to_string(),
                    path: Some(copied_path),
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
                ProfileLayer {
                    kind: LayerKind::KjkMod,
                    name: "host-copied-mod".to_string(),
                    path: Some(copied_mod_path),
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
                ProfileLayer {
                    kind: LayerKind::ModFolder,
                    name: "loose-sim-mod".to_string(),
                    path: Some(loose_folder),
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
                ProfileLayer {
                    kind: LayerKind::KjkMod,
                    name: "private-sim-mod".to_string(),
                    path: Some(non_redist_path),
                    namespace: None,
                    enabled: true,
                    hidden_files: Vec::new(),
                },
            ],
            rules_override: Some(rules_override_path),
            foundation: Default::default(),
            manager: Default::default(),
        };
        let loaded = LoadedProfile::from_profile_with_trust(profile_spec, None, &trust_ring, &tofu)
            .expect("load profile");
        let plan = build_host_sync_plan(&loaded, &discovery);
        assert!(
            plan.catalog.is_empty(),
            "refused/unsyncable mods must never enter SyncCatalog"
        );
        assert!(!plan.covers_all_required());
        let skip_for = |id: &str| {
            plan.skipped
                .iter()
                .find(|s| s.mod_id == id)
                .map(|s| &s.reason)
                .unwrap_or_else(|| {
                    panic!("expected skipped entry for {id}, got {:?}", plan.skipped)
                })
        };
        assert!(matches!(
            skip_for("host-copied-room"),
            HostSyncSkipReason::CopiedStockRoom(CopiedRoomError::Copied(_))
        ));
        assert!(matches!(
            skip_for("host-copied-mod"),
            HostSyncSkipReason::CopiedStockRoom(CopiedRoomError::Copied(_))
        ));
        assert_eq!(skip_for("loose-sim-mod"), &HostSyncSkipReason::LooseFolder);
        assert_eq!(
            skip_for("private-sim-mod"),
            &HostSyncSkipReason::NotRedistributable
        );
        assert_eq!(
            skip_for("rules_override"),
            &HostSyncSkipReason::UnsyncableLayer {
                kind: "rules_override"
            }
        );

        // `view_capabilities_of` reflects `[view_wasm]` + `view_look_steer`.
        let view_manifest = record::ModManifest::from_toml(
            "[mod]\nid = \"view-cap\"\nname = \"View Cap\"\nversion = \"1.0.0\"\ngame = \"k1\"\nengine_api = \"0.4\"\n\n\
             [capabilities]\nview_wasm = true\nview_look_steer = true\n\n\
             [view_wasm]\nmodule = \"view.wasm\"\npriority = 0\n",
        )
        .expect("view manifest");
        let view_caps = kjk_game::mod_sync::view_capabilities_of(&view_manifest);
        assert!(
            view_caps.has_view_wasm && view_caps.camera && view_caps.audio && view_caps.look_steer
        );

        // `kjk mod pack` JSON output includes `limits.sync_limit_bytes == 64 MiB`
        // and refuses loose copied stock rooms when stock install is present.
        let loose_copied_dir = scratch.folder(
            "pack-loose-copied",
            &[
                (
                    "mod.toml",
                    sample_studio_manifest("pack-loose-copied", true, "assets = true").as_bytes(),
                ),
                (
                    "override/copied_lm.tga",
                    &solid_tga(4, 4, [20, 40, 60, 255]),
                ),
            ],
        );
        let (code, err_json) = exec_pack_with_discovery(
            &loose_copied_dir,
            Some(&scratch.path().join("pack-loose-copied.kjkmod")),
            PackCompression::Store,
            None,
            OutputFormat::Json,
            &discovery,
        );
        assert_ne!(
            code,
            ExitCode::SUCCESS,
            "kjk mod pack must refuse loose copied stock lightmap: {err_json}"
        );
        assert!(
            err_json.contains("m13aa_01a_lm0"),
            "error should name stock file: {err_json}"
        );

        // Clean Studio mod packs with `sync_limit_bytes == 64 MiB`.
        let clean_dir = scratch.folder(
            "pack-clean-studio",
            &[
                (
                    "mod.toml",
                    sample_studio_manifest(
                        "pack-clean-studio",
                        true,
                        "areas = true\nlighting = true",
                    )
                    .as_bytes(),
                ),
                ("areas/danm13.toml", sample_studio_area_toml().as_bytes()),
                ("bakes/danm13/m13aa_01a.klm", &[0x77; 1024]),
            ],
        );
        let clean_out = scratch.path().join("pack-clean-studio.kjkmod");
        let (code, ok_json) = exec_pack_with_discovery(
            &clean_dir,
            Some(&clean_out),
            PackCompression::Store,
            None,
            OutputFormat::Json,
            &discovery,
        );
        assert_eq!(code, ExitCode::SUCCESS, "{ok_json}");
        let report: serde_json::Value = serde_json::from_str(&ok_json).unwrap();
        assert_eq!(
            report["limits"]["sync_limit_bytes"].as_u64(),
            Some(MAX_SYNC_ARCHIVE_BYTES)
        );
        assert_eq!(report["warnings"].as_array().map(Vec::len), Some(0));

        // 64 MiB co-op sync warning fires for sim-affecting redistributable
        // archives over 64 MiB and suggests moving `bakes/` into a separate
        // client-only mod, while staying silent for client-only or
        // non-redistributable mods.
        let clean_archive = KjkmArchive::open(&clean_out).expect("open clean archive");
        let sim_redist_manifest = record::ModManifest::from_toml(&sample_studio_manifest(
            "pack-clean-studio",
            true,
            "areas = true\nlighting = true",
        ))
        .unwrap();
        let over_limit = MAX_SYNC_ARCHIVE_BYTES + 2 * 1024 * 1024;
        // Exact boundary `== 64 MiB` emits no size warning; `64 MiB + 1 B` warns as `64.1 MiB` (never `64.0 MiB`).
        assert!(
            pack_sync_warnings(
                &sim_redist_manifest,
                &clean_archive,
                MAX_SYNC_ARCHIVE_BYTES,
                true,
            )
            .is_empty(),
            "archive at exact 64 MiB boundary must not emit sync size warning"
        );
        let one_byte_over = pack_sync_warnings(
            &sim_redist_manifest,
            &clean_archive,
            MAX_SYNC_ARCHIVE_BYTES + 1,
            true,
        );
        assert_eq!(one_byte_over.len(), 1);
        assert!(
            one_byte_over[0].contains("64.1 MiB") && !one_byte_over[0].contains("64.0 MiB"),
            "64 MiB + 1 B must round up to 64.1 MiB: {}",
            one_byte_over[0]
        );

        let warns = pack_sync_warnings(&sim_redist_manifest, &clean_archive, over_limit, true);
        assert_eq!(warns.len(), 1, "expected 64 MiB warning: {warns:?}");
        assert!(
            warns[0].contains("64 MiB")
                && warns[0].contains("bakes")
                && warns[0].contains("client-only"),
            "warning must name 64 MiB and suggest moving bakes to a client-only mod: {}",
            warns[0]
        );

        // Deflate-compressed bakes report compressed bake size (never larger than archive_mib).
        let deflate_dir = scratch.folder(
            "pack-deflate-bakes",
            &[
                (
                    "mod.toml",
                    sample_studio_manifest(
                        "pack-deflate-bakes",
                        true,
                        "areas = true\nlighting = true",
                    )
                    .as_bytes(),
                ),
                ("areas/danm13.toml", sample_studio_area_toml().as_bytes()),
                // 2 MiB of zeros compresses to a few kilobytes under Deflate.
                ("bakes/danm13/m13aa_01a.klm", &vec![0u8; 2 * 1024 * 1024]),
            ],
        );
        let deflate_out = scratch.path().join("pack-deflate-bakes.kjkmod");
        let (code, def_json) = exec_pack_with_discovery(
            &deflate_dir,
            Some(&deflate_out),
            PackCompression::Deflate,
            None,
            OutputFormat::Json,
            &discovery,
        );
        assert_eq!(code, ExitCode::SUCCESS, "{def_json}");
        let deflate_archive = KjkmArchive::open(&deflate_out).expect("open deflate archive");
        let def_warns = pack_sync_warnings(
            &sim_redist_manifest,
            &deflate_archive,
            MAX_SYNC_ARCHIVE_BYTES + 1024 * 1024,
            true,
        );
        assert_eq!(def_warns.len(), 1);
        assert!(
            def_warns[0].contains("including 0.0 MiB of lightmap bakes"),
            "compressed bakes must use compressed_len, not 2.0 MiB uncompressed: {}",
            def_warns[0]
        );

        // Archive without `bakes/` still warns above 64 MiB using the general wording.
        let no_bakes_bytes = KjkmArchive::pack_entries(
            &[
                (
                    "mod.toml".to_string(),
                    sample_studio_manifest("no-bakes-mod", true, "areas = true").into_bytes(),
                ),
                (
                    "areas/danm13.toml".to_string(),
                    sample_studio_area_toml().as_bytes().to_vec(),
                ),
            ],
            Compression::Store,
        )
        .expect("pack no bakes");
        let no_bakes_archive =
            KjkmArchive::from_bytes(Arc::from(no_bakes_bytes.as_slice())).expect("parse");
        let no_bakes_warns =
            pack_sync_warnings(&sim_redist_manifest, &no_bakes_archive, over_limit, true);
        assert_eq!(no_bakes_warns.len(), 1);
        assert!(
            no_bakes_warns[0].contains("64 MiB")
                && no_bakes_warns[0].contains("client-only")
                && !no_bakes_warns[0].contains("including"),
            "no-bakes warning should omit `(including ...)`: {}",
            no_bakes_warns[0]
        );

        assert!(
            pack_sync_warnings(&sim_redist_manifest, &clean_archive, over_limit, false).is_empty(),
            "client-only mod should not trigger sim sync size warning"
        );
        let non_redist_manifest = record::ModManifest::from_toml(&sample_studio_manifest(
            "pack-clean-studio",
            false,
            "areas = true\nlighting = true",
        ))
        .unwrap();
        assert!(
            pack_sync_warnings(&non_redist_manifest, &clean_archive, over_limit, true).is_empty(),
            "non-redistributable mod should not trigger sync warnings"
        );
    }
}
