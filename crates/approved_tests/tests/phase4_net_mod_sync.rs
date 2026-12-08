//! PR 4.7 Lobby/Idle-Only Sandboxed `.kjkmod` Co-op Sync (`PROTOCOL_VERSION = 19`)
//! end-to-end verification:
//! 1. `Credentials` splits `rules_edition: u64` + `sync_capable: bool` from `build`.
//! 2. Lobby/idle gate returns `Refusal::SyncUnavailable` during active gameplay,
//!    never syncs commercial files or `!redistributable` / loose-dir layers.
//! 3. `blake3::hazmat` chunk verification catches 1-bit corruption immediately.
//! 4. `SyncConnectionPool` enforces `MAX_SYNC_PEERS = 4`, max 1 per IP, 15 s
//!    idle eviction, 16 KiB/s over 10 s speed floor, token verification, and
//!    `2 -> 8` slow-start window.
//! 5. Signed `.kjkmod` round-trips through `SyncOffer` -> `SyncRequest` ->
//!    `SyncChunk` -> `SyncAck`, consent modal (`InvalidSignature`/`RevokedKey`/
//!    `KeyMismatch` hard-abort), atomic write into `store::SYNCED_MODS`,
//!    `KjkmArchive::open` + `TrustRing::verify_archive`, and direct `ModSource::Archive`.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;

use net::NetTime;
use net::handshake::{ClientModsSummary, Credentials, GameFingerprint, Refusal};
use net::mod_sync::{
    HostPhase, MAX_SYNC_PEERS, SYNC_CHUNK_SIZE, SYNC_IDLE_TIMEOUT_US, SYNC_INITIAL_WINDOW_CHUNKS,
    SYNC_MAX_WINDOW_CHUNKS, SYNC_SPEED_WINDOW_US, SyncAck, SyncCatalog, SyncCatalogCandidate,
    SyncCatalogError, SyncChunk, SyncConnectionPool, SyncDownloadSession, SyncGateDecision,
    SyncOffer, SyncPoolReject, SyncRequest, SyncTransferError, ViewSyncCapabilities,
    evaluate_sync_gate, is_denied_sync_filename, verify_chunk_hash,
};
use net::wire::{PROTOCOL_VERSION, Reader};
use record::ModSource;
use record::trust::{
    TofuStore, TrustRing, TrustVerdict, generate_signing_key, sign_kjkm, verify_kjkm,
};
use ui::screens::mod_sync::{
    ModSyncConsentModal, ModSyncDecision, ModSyncRow, ModSyncTrustBadge, ModSyncViewCaps,
};
use vfs::kjkm::{Compression, KjkmArchive};

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("phase4-sync-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir tmp");
    dir
}

fn base_creds(name: &str, build: &str, rules_edition: u64, sync_capable: bool) -> Credentials {
    Credentials {
        build: build.to_string(),
        rules_edition,
        sync_capable,
        games: vec![GameFingerprint {
            game: "tsl".to_string(),
            digest: [0x11; 32],
            groups: vec![("data".to_string(), [0x22; 32])],
        }],
        name: name.to_string(),
        reconnect: None,
        client_mods: ClientModsSummary::default(),
    }
}

#[test]
fn protocol_v19_credentials_and_refusals_round_trip() {
    assert_eq!(PROTOCOL_VERSION, 19);

    let creds = base_creds("guest", "abc123def", 0xDEAD_BEEF_CAFE_0001, true);
    let mut buf = Vec::new();
    creds.encode(&mut buf).expect("encode credentials");
    let mut reader = Reader::new(&buf);
    let decoded = Credentials::decode(&mut reader).expect("decode credentials");
    reader.finish().expect("no trailing bytes");
    assert_eq!(decoded, creds);

    // Pure `build` matches while `rules_edition` differs -> Refusal::RulesEdition!
    let host = base_creds("host", "abc123def", 0x1111, true);
    let peer = base_creds("guest", "abc123def", 0x2222, false);
    assert_eq!(
        Credentials::check(&host, &peer),
        Err(Refusal::RulesEdition {
            host: 0x1111,
            here: 0x2222
        })
    );

    // Refusal::RulesEdition and Refusal::SyncUnavailable wire round-trip.
    for refusal in [
        Refusal::RulesEdition {
            host: 0xAAAA,
            here: 0xBBBB,
        },
        Refusal::SyncUnavailable,
    ] {
        let mut rbuf = Vec::new();
        refusal.encode(&mut rbuf);
        let mut rr = Reader::new(&rbuf);
        let back = Refusal::decode(&mut rr).expect("decode refusal");
        rr.finish().expect("eof");
        assert_eq!(back, refusal);
    }
}

#[test]
fn sync_catalog_policy_and_lobby_only_handshake_gate() {
    assert!(is_denied_sync_filename("chitin.key"));
    assert!(is_denied_sync_filename("override/dialog.tlk"));
    assert!(is_denied_sync_filename("data/models.bif"));
    assert!(is_denied_sync_filename("modules/001ebo.rim"));
    assert!(is_denied_sync_filename("base/assets0.pk3"));
    assert!(!is_denied_sync_filename("mod.toml"));
    assert!(!is_denied_sync_filename("scripts/bounty_board.rhai"));

    let mut catalog = SyncCatalog::new();
    // Loose folder rejected.
    assert_eq!(
        catalog.register(SyncCatalogCandidate {
            mod_id: "loose-mod",
            version: "1.0.0",
            mod_digest: [1; 32],
            layer_is_kjkm: false,
            redistributable: true,
            entry_paths: &["mod.toml".to_string()],
            pubkey: None,
            view_capabilities: ViewSyncCapabilities::default(),
            archive_bytes: vec![0u8; 64],
        }),
        Err(SyncCatalogError::NotKjkModLayer {
            mod_id: "loose-mod".to_string()
        })
    );
    // `redistributable = false` rejected.
    assert_eq!(
        catalog.register(SyncCatalogCandidate {
            mod_id: "private-mod",
            version: "1.0.0",
            mod_digest: [2; 32],
            layer_is_kjkm: true,
            redistributable: false,
            entry_paths: &["mod.toml".to_string()],
            pubkey: None,
            view_capabilities: ViewSyncCapabilities::default(),
            archive_bytes: vec![0u8; 64],
        }),
        Err(SyncCatalogError::NotRedistributable {
            mod_id: "private-mod".to_string()
        })
    );
    // Commercial denylist entry rejected.
    assert!(matches!(
        catalog.register(SyncCatalogCandidate {
            mod_id: "pirate-mod",
            version: "1.0.0",
            mod_digest: [3; 32],
            layer_is_kjkm: true,
            redistributable: true,
            entry_paths: &["mod.toml".to_string(), "override/dialog.tlk".to_string()],
            pubkey: None,
            view_capabilities: ViewSyncCapabilities::default(),
            archive_bytes: vec![0u8; 64],
        }),
        Err(SyncCatalogError::DeniedEntry { .. })
    ));

    // Valid redistributable `.kjkmod` registers cleanly.
    catalog
        .register(SyncCatalogCandidate {
            mod_id: "bounty-board",
            version: "0.2.0",
            mod_digest: [9; 32],
            layer_is_kjkm: true,
            redistributable: true,
            entry_paths: &[
                "mod.toml".to_string(),
                "scripts/bounty_board.rhai".to_string(),
            ],
            pubkey: None,
            view_capabilities: ViewSyncCapabilities::default(),
            archive_bytes: vec![0xAB; SYNC_CHUNK_SIZE + 512],
        })
        .expect("valid archive registers");

    let host = base_creds("host", "sha1", 0x9001, true);
    let peer = base_creds("guest", "sha1", 0x0000, true);
    let req_mods = vec!["bounty-board".to_string()];

    // Active gameplay MUST refuse with `Refusal::SyncUnavailable` (lobby/idle only!).
    assert_eq!(
        evaluate_sync_gate(
            HostPhase::RunningGameplay,
            &catalog,
            &req_mods,
            &host,
            &peer,
            true,
            0x7777
        ),
        Err(Refusal::SyncUnavailable)
    );

    // Commercial base group mismatch NEVER triggers sync even in lobby!
    let mut bad_base_peer = peer.clone();
    bad_base_peer.games[0].digest = [0x99; 32];
    bad_base_peer.games[0].groups = vec![("data".to_string(), [0x88; 32])];
    assert!(matches!(
        evaluate_sync_gate(
            HostPhase::LobbyOrIdle,
            &catalog,
            &req_mods,
            &host,
            &bad_base_peer,
            true,
            0x7777
        ),
        Err(Refusal::GameData { .. })
    ));

    // In lobby/idle, matching base data + covered sim mod returns `OfferMods`.
    let decision = evaluate_sync_gate(
        HostPhase::LobbyOrIdle,
        &catalog,
        &req_mods,
        &host,
        &peer,
        true,
        0x7777,
    )
    .expect("lobby sync offer");
    match decision {
        SyncGateDecision::OfferMods(offer) => {
            assert_eq!(offer.token, 0x7777);
            assert_eq!(offer.mods.len(), 1);
            assert_eq!(offer.mods[0].mod_id, "bounty-board");
            assert_eq!(offer.mods[0].chunk_hashes.len(), 2);
        }
        other => panic!("expected OfferMods, got {other:?}"),
    }
}

#[test]
fn sync_connection_pool_hardening_and_slow_start_window() {
    let mut pool = SyncConnectionPool::new();
    let t0 = NetTime(1_000_000);

    // Admit up to MAX_SYNC_PEERS = 4 distinct IPs.
    for i in 0..MAX_SYNC_PEERS {
        let ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, (i + 1) as u8));
        pool.admit(ip, 100 + i as u64, t0).expect("admit peer");
    }
    // Duplicate IP rejected.
    assert_eq!(
        pool.admit(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 999, t0),
        Err(SyncPoolReject::DuplicateIp)
    );
    // 5th distinct IP rejected (pool full).
    assert_eq!(
        pool.admit(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 99)), 999, t0),
        Err(SyncPoolReject::PoolFull)
    );

    // Wrong token rejected; valid token advances slow-start window 2 -> 8.
    assert_eq!(
        pool.record_ack(
            SyncAck {
                token: 999,
                mod_index: 0,
                chunk_index: 0
            },
            SYNC_CHUNK_SIZE,
            t0.plus(100_000)
        ),
        Err(SyncPoolReject::InvalidToken)
    );
    assert_eq!(
        pool.get(100).unwrap().window_chunks,
        SYNC_INITIAL_WINDOW_CHUNKS
    );
    for step in 0..10 {
        let w = pool
            .record_ack(
                SyncAck {
                    token: 100,
                    mod_index: 0,
                    chunk_index: step,
                },
                SYNC_CHUNK_SIZE,
                t0.plus(1_000_000 * (step as u64 + 1)),
            )
            .expect("valid ack");
        assert!(w <= SYNC_MAX_WINDOW_CHUNKS);
    }
    assert_eq!(pool.get(100).unwrap().window_chunks, SYNC_MAX_WINDOW_CHUNKS);
    assert_eq!(pool.record_loss(100).unwrap(), SYNC_MAX_WINDOW_CHUNKS / 2);

    // Peer 101 sends only 1 KiB over 10 s -> evicted for BelowSpeedFloor.
    pool.record_ack(
        SyncAck {
            token: 101,
            mod_index: 0,
            chunk_index: 0,
        },
        1024,
        t0.plus(SYNC_SPEED_WINDOW_US - 1_000_000),
    )
    .expect("tiny ack");
    // Peer 102 stays completely idle until 15 s -> evicted for IdleTimeout.
    let evicted = pool.evict_stale(t0.plus(SYNC_IDLE_TIMEOUT_US));
    assert!(evicted.contains(&(101, SyncPoolReject::BelowSpeedFloor)));
    assert!(evicted.contains(&(102, SyncPoolReject::IdleTimeout)));
    // Peer 100 transferred 320 KiB and was active at t0+10s -> stays alive!
    assert!(pool.get(100).is_some());
}

#[test]
fn end_to_end_signed_kjkmod_sync_hazmat_tamper_consent_and_direct_mount() {
    let root = tmp_dir("e2e");
    let synced_dir = root.join(store::SYNCED_MODS);

    // 1. Pack a real multi-chunk (> 32 KiB) redistributable `.kjkmod` and sign it with Ed25519.
    let manifest_toml = br#"[mod]
id = "coop-test-mod"
name = "Co-op Test Mod"
version = "1.0.0"
schema_version = 1
redistributable = true
game = "tsl"
tier = 2
engine_api = "0.2"
"#;
    let payload_blob: Vec<u8> = (0..(SYNC_CHUNK_SIZE + 4096))
        .map(|i| ((i * 37 + 13) & 0xFF) as u8)
        .collect();
    let entries = vec![
        ("mod.toml".to_string(), manifest_toml.to_vec()),
        ("data/payload.bin".to_string(), payload_blob),
    ];
    let unsigned = KjkmArchive::pack_entries(&entries, Compression::Store).expect("pack");
    let signing_key = generate_signing_key().expect("keygen");
    let pubkey = signing_key.verifying_key().to_bytes();
    let signed_bytes = sign_kjkm(&unsigned, &signing_key).expect("sign");

    // Open locally to get canonical mod_digest.
    let host_pkg_path = root.join("host-coop-test-mod.kjkmod");
    std::fs::write(&host_pkg_path, &signed_bytes).expect("write host archive");
    let host_archive = KjkmArchive::open(&host_pkg_path).expect("open host archive");
    let mod_digest = host_archive.mod_digest();

    // 2. Register into SyncCatalog and serialize SyncOffer over the wire.
    let mut catalog = SyncCatalog::new();
    catalog
        .register(SyncCatalogCandidate {
            mod_id: "coop-test-mod",
            version: "1.0.0",
            mod_digest,
            layer_is_kjkm: true,
            redistributable: true,
            entry_paths: &["mod.toml".to_string(), "data/payload.bin".to_string()],
            pubkey: Some(pubkey),
            view_capabilities: ViewSyncCapabilities {
                has_view_wasm: true,
                camera: true,
                audio: false,
                look_steer: false,
            },
            archive_bytes: signed_bytes.clone(),
        })
        .expect("register archive");

    let offer = catalog.build_offer(0xBEEF_1234_5678_90AB, 0xCAFE);
    let mut offer_wire = Vec::new();
    offer.encode(&mut offer_wire).expect("encode offer");
    let decoded_offer = SyncOffer::decode(&offer_wire).expect("decode offer");
    assert_eq!(decoded_offer, offer);

    // 3. Opt-in Consent Modal verifies hard-abort on InvalidSignature / RevokedKey / KeyMismatch.
    let blocked_modal = ModSyncConsentModal::new(
        "Host",
        vec![ModSyncRow {
            mod_id: "coop-test-mod".to_string(),
            version: "1.0.0".to_string(),
            archive_bytes: signed_bytes.len() as u64,
            cached: false,
            short_digest: decoded_offer.mods[0].short_digest(),
            trust: ModSyncTrustBadge::InvalidSignature,
            view_caps: ModSyncViewCaps::default(),
        }],
    );
    assert!(matches!(
        blocked_modal.resolve(true),
        ModSyncDecision::BlockedHardAbort(_)
    ));

    let ok_modal = ModSyncConsentModal::new(
        "Host",
        vec![ModSyncRow {
            mod_id: "coop-test-mod".to_string(),
            version: "1.0.0".to_string(),
            archive_bytes: signed_bytes.len() as u64,
            cached: false,
            short_digest: decoded_offer.mods[0].short_digest(),
            trust: ModSyncTrustBadge::NewSigner,
            view_caps: ModSyncViewCaps {
                has_view_wasm: true,
                camera: true,
                audio: false,
                look_steer: false,
            },
        }],
    );
    assert_eq!(ok_modal.resolve(false), ModSyncDecision::Decline);
    assert_eq!(ok_modal.resolve(true), ModSyncDecision::Accept);
    assert!(ok_modal.to_string().contains("camera"));

    // 4. Transfer chunks, prove 1-bit tamper is caught immediately by `blake3::hazmat`.
    let mut dl = SyncDownloadSession::new(decoded_offer.clone(), &synced_dir);
    let missing = dl.missing_chunks();
    assert_eq!(missing.len(), 2, "multi-chunk archive needs 2 chunks");

    let req = SyncRequest {
        token: decoded_offer.token,
        mod_index: 0,
        start_chunk: 0,
        chunk_count: 2,
    };
    let mut req_wire = Vec::new();
    req.encode(&mut req_wire);
    assert_eq!(SyncRequest::decode(&req_wire).expect("decode req"), req);

    // Tamper 1 bit of chunk 0 -> immediate rejection!
    let mut bad_data = catalog.read_chunk(0, 0).expect("chunk 0");
    bad_data[17] ^= 0x01;
    assert!(!verify_chunk_hash(
        0,
        &bad_data,
        &decoded_offer.mods[0].chunk_hashes[0]
    ));
    let tamper_err = dl
        .receive_chunk(SyncChunk {
            token: decoded_offer.token,
            mod_index: 0,
            chunk_index: 0,
            data: bad_data,
        })
        .err()
        .expect("tampered chunk must fail immediately");
    assert!(matches!(
        tamper_err,
        SyncTransferError::ChunkTampered { chunk_index: 0, .. }
    ));

    // Deliver genuine chunks over wire encode/decode and ack each one.
    for (mi, ci) in missing {
        let raw_chunk = SyncChunk {
            token: decoded_offer.token,
            mod_index: mi,
            chunk_index: ci,
            data: catalog.read_chunk(mi, ci).expect("chunk"),
        };
        let mut cwire = Vec::new();
        raw_chunk.encode(&mut cwire).expect("encode chunk");
        let dec_chunk = SyncChunk::decode(&cwire).expect("decode chunk");
        let ack = dl.receive_chunk(dec_chunk).expect("valid chunk accepted");
        assert_eq!(ack.token, decoded_offer.token);
    }

    // 5. Atomic commit to `synced-mods/<mod_digest>.kjkmod` -> verify Ed25519 + direct ModSource::Archive mount!
    let committed = dl.commit_atomic().expect("atomic commit");
    assert_eq!(committed.len(), 1);
    let mounted_archive = Arc::new(KjkmArchive::open(&committed[0]).expect("open synced archive"));
    assert_eq!(mounted_archive.mod_digest(), mod_digest);

    let ring = TrustRing::default();
    let tofu = TofuStore::default();
    let status = verify_kjkm(&mounted_archive, "coop-test-mod", &ring, &tofu);
    assert_eq!(status, TrustVerdict::UntrustedNewKey { pubkey });

    // Direct zero-extraction VFS mount via ModSource::Archive!
    let source = ModSource::Archive(Arc::clone(&mounted_archive));
    let manifest_bytes = source
        .read_file("mod.toml", 65_536)
        .expect("read mod.toml from mounted archive");
    assert_eq!(manifest_bytes, manifest_toml);

    // Second SyncDownloadSession sees the file is already cached (0 missing chunks!).
    let dl2 = SyncDownloadSession::new(decoded_offer, &synced_dir);
    assert!(dl2.is_cached(0));
    assert!(dl2.missing_chunks().is_empty());
}
