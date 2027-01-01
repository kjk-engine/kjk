//! PR 4.7 Lobby/Idle-Only Sandboxed `.kjkmod` Co-op Sync (`PROTOCOL_VERSION = 19`)
//! end-to-end verification & Track B security audit regression suite (F-01..F-13):
//! 1. `Credentials` splits `rules_edition: u64` + `sync_capable: bool` from `build`.
//! 2. Lobby/idle gate returns `Refusal::SyncUnavailable` during active gameplay,
//!    never syncs commercial files or `!redistributable` / loose-dir layers.
//! 3. `blake3::hazmat` chunk verification catches 1-bit corruption immediately and
//!    never panics on empty/oversized chunks.
//! 4. `SyncConnectionPool` enforces `MAX_SYNC_PEERS = 4`, max 1 per IPv4 / IPv6 `/64`,
//!    15 s idle eviction, rolling 10 s 16 KiB/s speed floor, server-tracked in-flight
//!    ACKs + sender IP check, gameplay-start eviction, and `2 -> 8` slow-start window.
//! 5. Signed `.kjkmod` round-trips through `SyncOffer` (with pre-download `SIG1`) ->
//!    `SyncRequest` -> `SyncChunk` -> `SyncAck`, consent modal, atomic durable commit
//!    with full archive/entry/manifest/trust re-verification, cache re-verification,
//!    LRU disk capping, and direct `ModSource::Archive`.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;

use net::NetTime;
use net::handshake::{ClientModsSummary, Credentials, GameFingerprint, Refusal};
use net::mod_sync::{
    HostPhase, MAX_SYNC_PEERS, SYNC_CHUNK_SIZE, SYNC_IDLE_TIMEOUT_US, SYNC_INITIAL_WINDOW_CHUNKS,
    SYNC_MAX_WINDOW_CHUNKS, SYNC_SPEED_WINDOW_US, SyncAck, SyncCatalog, SyncCatalogCandidate,
    SyncCatalogError, SyncChunk, SyncConnectionPool, SyncDownloadSession, SyncGateDecision,
    SyncModOffer, SyncOffer, SyncPolicy, SyncPoolReject, SyncRequest, SyncTransferError,
    ViewSyncCapabilities, compute_chunk_hashes, derive_sync_token, enforce_synced_mods_cap,
    evaluate_sync_gate, is_denied_sync_filename, synced_archive_path, verify_chunk_hash,
};
use net::wire::{PROTOCOL_VERSION, Reader};
use record::ModSource;
use record::trust::{
    TofuStore, TrustRing, TrustVerdict, generate_signing_key, sign_kjkm, verify_kjkm,
};
use ui::mod_sync::{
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
        combat_modes: Vec::new(),
        sync_capable,
        games: vec![GameFingerprint {
            game: "tsl".to_string(),
            digest: [0x11; 32],
            groups: vec![("data".to_string(), [0x22; 32])],
        }],
        name: name.to_string(),
        reconnect: None,
        client_mods: ClientModsSummary::default(),
        target: Default::default(),
        player: 0,
    }
}

fn pack_test_mod(
    mod_id: &str,
    version: &str,
    redistributable: bool,
    payload: &[u8],
) -> (Vec<u8>, [u8; 32]) {
    let manifest = format!(
        "[mod]\nid = \"{mod_id}\"\nname = \"{mod_id}\"\nversion = \"{version}\"\n\
         schema_version = 1\nredistributable = {redistributable}\ngame = \"tsl\"\n\
         tier = 2\nengine_api = \"0.2\"\n"
    );
    let entries = vec![
        ("mod.toml".to_string(), manifest.into_bytes()),
        ("data/payload.bin".to_string(), payload.to_vec()),
    ];
    let bytes = KjkmArchive::pack_entries(&entries, Compression::Store).expect("pack");
    let archive = KjkmArchive::from_bytes(Arc::from(bytes.as_slice())).expect("parse");
    (bytes, archive.mod_digest())
}

#[test]
fn protocol_v19_credentials_and_refusals_round_trip() {
    approved_tests::init_stage_plugins();
    assert_eq!(PROTOCOL_VERSION, 26);

    let mut creds = base_creds("guest", "abc123def", 0xDEAD_BEEF_CAFE_0001, true);
    creds.combat_modes = vec![("kjk.kotor.classic_rtwp".to_string(), "0.2.0".to_string())];
    let mut buf = Vec::new();
    creds.encode(&mut buf).expect("encode credentials");
    let mut reader = Reader::new(&buf);
    let decoded = Credentials::decode(&mut reader).expect("decode credentials");
    reader.finish().expect("no trailing bytes");
    assert_eq!(decoded, creds);

    // Different built-in combat modes -> Refusal::CombatModes (always refused).
    let host_with_classic =
        base_creds("host", "abc123def", 0x1111, true).with_combat_modes(vec![(
            "kjk.kotor.classic_rtwp".to_string(),
            "0.2.0".to_string(),
        )]);
    let peer_without_classic = base_creds("guest", "abc123def", 0x1111, true);
    assert_eq!(
        Credentials::check(&host_with_classic, &peer_without_classic),
        Err(Refusal::CombatModes {
            host: vec![("kjk.kotor.classic_rtwp".to_string(), "0.2.0".to_string())],
            here: Vec::new(),
        })
    );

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

    // Refusal::RulesEdition, Refusal::SyncUnavailable, and Refusal::CombatModes wire round-trip.
    for refusal in [
        Refusal::RulesEdition {
            host: 0xAAAA,
            here: 0xBBBB,
        },
        Refusal::SyncUnavailable,
        Refusal::CombatModes {
            host: vec![("kjk.kotor.classic_rtwp".to_string(), "0.2.0".to_string())],
            here: Vec::new(),
        },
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
    approved_tests::init_stage_plugins();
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

    // Valid redistributable multi-chunk `.kjkmod` registers cleanly.
    let big_payload = vec![0xAB; SYNC_CHUNK_SIZE + 512];
    let (bounty_bytes, bounty_digest) = pack_test_mod("bounty-board", "0.2.0", true, &big_payload);
    catalog
        .register(SyncCatalogCandidate {
            mod_id: "bounty-board",
            version: "0.2.0",
            mod_digest: bounty_digest,
            layer_is_kjkm: true,
            redistributable: true,
            entry_paths: &["mod.toml".to_string(), "data/payload.bin".to_string()],
            pubkey: None,
            view_capabilities: ViewSyncCapabilities::default(),
            archive_bytes: bounty_bytes,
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
    approved_tests::init_stage_plugins();
    let mut pool = SyncConnectionPool::new();
    let t0 = NetTime(1_000_000);

    // Admit up to MAX_SYNC_PEERS = 4 distinct IPs.
    for i in 0..MAX_SYNC_PEERS {
        let ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, (i + 1) as u8));
        pool.admit(ip, 100 + i as u64, t0).expect("admit peer");
    }
    let ip0 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    let ip1 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
    // Duplicate IP rejected.
    assert_eq!(pool.admit(ip0, 999, t0), Err(SyncPoolReject::DuplicateIp));
    // 5th distinct IP rejected (pool full).
    assert_eq!(
        pool.admit(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 99)), 999, t0),
        Err(SyncPoolReject::PoolFull)
    );

    // Wrong token rejected; valid tracked in-flight chunks advance slow-start 2 -> 8.
    assert_eq!(
        pool.record_ack(
            ip0,
            SyncAck {
                token: 999,
                mod_index: 0,
                chunk_index: 0
            },
            t0.plus(100_000)
        ),
        Err(SyncPoolReject::InvalidToken)
    );
    assert_eq!(
        pool.get(100).unwrap().window_chunks,
        SYNC_INITIAL_WINDOW_CHUNKS
    );
    for step in 0..10 {
        pool.record_sent(100, 0, step, SYNC_CHUNK_SIZE)
            .expect("send chunk");
        let w = pool
            .record_ack(
                ip0,
                SyncAck {
                    token: 100,
                    mod_index: 0,
                    chunk_index: step,
                },
                t0.plus(1_000_000 * (step as u64 + 1)),
            )
            .expect("valid ack");
        assert!(w <= SYNC_MAX_WINDOW_CHUNKS);
    }
    assert_eq!(pool.get(100).unwrap().window_chunks, SYNC_MAX_WINDOW_CHUNKS);
    assert_eq!(pool.record_loss(100).unwrap(), SYNC_MAX_WINDOW_CHUNKS / 2);

    // Peer 101 sends only 1 KiB over 10 s -> evicted for BelowSpeedFloor.
    pool.record_sent(101, 0, 0, 1024).expect("send tiny");
    pool.record_ack(
        ip1,
        SyncAck {
            token: 101,
            mod_index: 0,
            chunk_index: 0,
        },
        t0.plus(SYNC_SPEED_WINDOW_US - 1_000_000),
    )
    .expect("tiny ack");
    // Peer 102 stays completely idle until 15 s -> evicted for IdleTimeout.
    let evicted = pool.evict_stale(t0.plus(SYNC_IDLE_TIMEOUT_US));
    assert!(evicted.contains(&(101, SyncPoolReject::BelowSpeedFloor)));
    assert!(evicted.contains(&(102, SyncPoolReject::IdleTimeout)));
    // Peer 100 transferred 192 KiB in the last 10 s and was active at t0+10s -> stays alive!
    assert!(pool.get(100).is_some());
}

#[test]
fn end_to_end_signed_kjkmod_sync_hazmat_tamper_consent_and_direct_mount() {
    approved_tests::init_stage_plugins();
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

    let host_pkg_path = root.join("host-coop-test-mod.kjkmod");
    std::fs::write(&host_pkg_path, &signed_bytes).expect("write host archive");
    let host_archive = KjkmArchive::open(&host_pkg_path).expect("open host archive");
    let mod_digest = host_archive.mod_digest();

    // 2. Register into SyncCatalog and serialize SyncOffer (with SIG1 signature!) over the wire.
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
    assert!(offer.mods[0].signature.is_some());
    let mut offer_wire = Vec::new();
    offer.encode(&mut offer_wire).expect("encode offer");
    let decoded_offer = SyncOffer::decode(&offer_wire).expect("decode offer");
    assert_eq!(decoded_offer, offer);

    // 3. Opt-in Consent Modal verifies hard-abort on InvalidSignature / RevokedKey / KeyMismatch / PinnedButUnsigned.
    let blocked_modal = ModSyncConsentModal::new(
        "Host",
        vec![ModSyncRow {
            mod_id: "coop-test-mod".to_string(),
            version: "1.0.0".to_string(),
            archive_bytes: signed_bytes.len() as u64,
            cached: false,
            mod_digest,
            short_digest: decoded_offer.mods[0].short_digest(),
            trust: ModSyncTrustBadge::InvalidSignature,
            view_caps: ModSyncViewCaps::default(),
            sim_caps: Vec::new(),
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
            mod_digest,
            short_digest: decoded_offer.mods[0].short_digest(),
            trust: ModSyncTrustBadge::NewSigner,
            view_caps: ModSyncViewCaps {
                has_view_wasm: true,
                camera: true,
                audio: false,
                look_steer: false,
            },
            sim_caps: vec!["scripts".to_string()],
        }],
    );
    assert_eq!(ok_modal.resolve(false), ModSyncDecision::Decline);
    assert_eq!(ok_modal.resolve(true), ModSyncDecision::Accept);
    let consent = ok_modal
        .consent_for_offer(decoded_offer.token, true, false)
        .expect("bound consent");
    assert_eq!(consent.approved_digests, vec![mod_digest]);
    assert!(ok_modal.to_string().contains("camera"));
    assert!(ok_modal.to_string().contains("scripts"));

    // 4. Transfer chunks, prove 1-bit tamper is caught immediately by `blake3::hazmat`.
    let mut dl = SyncDownloadSession::new(decoded_offer.clone(), &synced_dir).expect("new dl");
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
        .expect_err("tampered chunk must fail immediately");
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

    // Second SyncDownloadSession re-verifies the cached file on disk (0 missing chunks!).
    let dl2 = SyncDownloadSession::new(decoded_offer, &synced_dir).expect("cached dl");
    assert!(dl2.is_cached(0));
    assert!(dl2.missing_chunks().is_empty());
}

// ============================================================================
// Track B Security Audit Regression Tests (F-01 through F-13)
// ============================================================================

#[test]
fn audit_f01_rejects_cache_poisoning_digest_mismatch_and_revalidates_cache() {
    approved_tests::init_stage_plugins();
    let root = tmp_dir("audit-f01");
    let synced_dir = root.join(store::SYNCED_MODS);
    let (good_bytes, good_digest) = pack_test_mod("good-mod", "1.0.0", true, b"good payload");
    let (evil_bytes, evil_digest) = pack_test_mod("evil-mod", "1.0.0", true, b"evil payload");
    assert_ne!(good_digest, evil_digest);

    let ring = TrustRing::default();
    let tofu = TofuStore::default();
    let policy = SyncPolicy {
        trust_ring: &ring,
        tofu: &tofu,
        allow_unsigned: true,
    };

    // Malicious host claims `good_digest` but serves chunks of `evil_bytes`.
    let offer = SyncOffer {
        token: 0xF01,
        rules_edition: 1,
        mods: vec![SyncModOffer {
            mod_id: "good-mod".to_string(),
            version: "1.0.0".to_string(),
            mod_digest: good_digest,
            archive_len: evil_bytes.len() as u64,
            pubkey: None,
            signature: None,
            view_capabilities: ViewSyncCapabilities::default(),
            chunk_hashes: compute_chunk_hashes(&evil_bytes),
        }],
    };
    let mut dl =
        SyncDownloadSession::new_with_policy(offer, &synced_dir, &policy).expect("session");
    dl.receive_chunk(SyncChunk {
        token: 0xF01,
        mod_index: 0,
        chunk_index: 0,
        data: evil_bytes.clone(),
    })
    .expect("chunk matches host's forged chunk_hashes");
    assert!(
        matches!(
            dl.commit_atomic_with_policy(&policy),
            Err(SyncTransferError::DigestMismatch { .. })
        ),
        "F-01: commit_atomic must reject archive whose digest != offered mod_digest"
    );
    let target_path = synced_archive_path(&synced_dir, &good_digest);
    assert!(
        !target_path.exists(),
        "F-01: poisoned file must never be written under good_digest"
    );

    // Plant a poisoned file directly under `<good_digest>.kjkmod` and verify
    // `new_with_policy` detects, deletes, and refuses to trust it as cached.
    std::fs::create_dir_all(&synced_dir).expect("mkdir");
    std::fs::write(&target_path, &evil_bytes).expect("plant poisoned cache file");
    let good_offer = SyncOffer {
        token: 0xF01B,
        rules_edition: 1,
        mods: vec![SyncModOffer {
            mod_id: "good-mod".to_string(),
            version: "1.0.0".to_string(),
            mod_digest: good_digest,
            archive_len: good_bytes.len() as u64,
            pubkey: None,
            signature: None,
            view_capabilities: ViewSyncCapabilities::default(),
            chunk_hashes: compute_chunk_hashes(&good_bytes),
        }],
    };
    let dl_clean =
        SyncDownloadSession::new_with_policy(good_offer, &synced_dir, &policy).expect("session");
    assert!(
        !dl_clean.is_cached(0),
        "F-01: corrupted/poisoned cache entry must be invalidated and re-downloaded"
    );
    assert!(
        !target_path.exists(),
        "F-01: poisoned cache entry must be removed from disk"
    );
}

#[test]
fn audit_f02_signature_stripping_on_tofu_pinned_mod_is_hard_error() {
    approved_tests::init_stage_plugins();
    let (unsigned_bytes, _) = pack_test_mod("pinned-mod", "1.0.0", true, b"hello");
    let key = generate_signing_key().expect("keygen");
    let expected_pubkey = key.verifying_key().to_bytes();
    let mut tofu = TofuStore::default();
    tofu.pin("pinned-mod", expected_pubkey).expect("pin");
    let unsigned = KjkmArchive::from_bytes(Arc::from(unsigned_bytes.as_slice())).expect("parse");
    let verdict = verify_kjkm(&unsigned, "pinned-mod", &TrustRing::default(), &tofu);
    assert!(
        verdict.is_hard_error(),
        "F-02: stripping SIG1 from a TOFU-pinned mod must be a hard error, got {verdict:?}"
    );
    assert_eq!(
        verdict,
        TrustVerdict::PinnedButUnsigned {
            mod_id: "pinned-mod".to_string(),
            expected_pubkey,
        }
    );
    assert!(ModSyncTrustBadge::PinnedButUnsigned.is_hard_abort());
}

#[test]
fn audit_f03_f05_pre_download_sig1_and_unsigned_default_refusal() {
    approved_tests::init_stage_plugins();
    let root = tmp_dir("audit-f03");
    let synced_dir = root.join(store::SYNCED_MODS);
    let (unsigned_bytes, digest) = pack_test_mod("unsigned-mod", "1.0.0", true, b"unsigned");
    let key = generate_signing_key().expect("keygen");
    let fake_pubkey = key.verifying_key().to_bytes();

    // 1. Unsigned offer refused under default signed-only policy (`SyncDownloadSession::new`).
    let unsigned_offer = SyncOffer {
        token: 0xF03,
        rules_edition: 1,
        mods: vec![SyncModOffer {
            mod_id: "unsigned-mod".to_string(),
            version: "1.0.0".to_string(),
            mod_digest: digest,
            archive_len: unsigned_bytes.len() as u64,
            pubkey: None,
            signature: None,
            view_capabilities: ViewSyncCapabilities::default(),
            chunk_hashes: compute_chunk_hashes(&unsigned_bytes),
        }],
    };
    assert!(
        matches!(
            SyncDownloadSession::new(unsigned_offer, &synced_dir),
            Err(SyncTransferError::TrustRejected { .. })
        ),
        "F-03: unsigned offer must be refused by default over unencrypted UDP"
    );

    // 2. Host spoofing a pubkey with an invalid signature fails BEFORE any chunk is downloaded.
    let spoofed_offer = SyncOffer {
        token: 0xF03B,
        rules_edition: 1,
        mods: vec![SyncModOffer {
            mod_id: "unsigned-mod".to_string(),
            version: "1.0.0".to_string(),
            mod_digest: digest,
            archive_len: unsigned_bytes.len() as u64,
            pubkey: Some(fake_pubkey),
            signature: Some([0x55; 64]),
            view_capabilities: ViewSyncCapabilities::default(),
            chunk_hashes: compute_chunk_hashes(&unsigned_bytes),
        }],
    };
    assert!(
        matches!(
            SyncDownloadSession::new(spoofed_offer, &synced_dir),
            Err(SyncTransferError::TrustRejected { .. })
        ),
        "F-03/F-05: spoofed pubkey with forged SIG1 must fail pre-download"
    );

    // 3. Consent modal blocks Unsigned under default `resolve(true)` unless explicit opt-in.
    let modal = ModSyncConsentModal::new(
        "Host",
        vec![ModSyncRow {
            mod_id: "unsigned-mod".to_string(),
            version: "1.0.0".to_string(),
            archive_bytes: unsigned_bytes.len() as u64,
            cached: false,
            mod_digest: digest,
            short_digest: "0123456789ab".to_string(),
            trust: ModSyncTrustBadge::Unsigned,
            view_caps: ModSyncViewCaps::default(),
            sim_caps: Vec::new(),
        }],
    );
    assert!(matches!(
        modal.resolve(true),
        ModSyncDecision::BlockedHardAbort(_)
    ));
    assert_eq!(
        modal.resolve_with_policy(true, true),
        ModSyncDecision::Accept
    );
}

#[test]
fn audit_f04_empty_sync_chunk_rejected_without_panicking() {
    approved_tests::init_stage_plugins();
    let empty_chunk = SyncChunk {
        token: 0xF04,
        mod_index: 0,
        chunk_index: 0,
        data: Vec::new(),
    };
    let mut wire = Vec::new();
    assert!(
        empty_chunk.encode(&mut wire).is_err(),
        "F-04: SyncChunk::encode must reject 0-byte chunk"
    );
    // Manually craft a wire buffer with len == 0 and verify decode rejects it.
    let mut raw_zero = Vec::new();
    raw_zero.extend_from_slice(&0xF04u64.to_le_bytes());
    raw_zero.extend_from_slice(&0u16.to_le_bytes());
    raw_zero.extend_from_slice(&0u32.to_le_bytes());
    raw_zero.push(0u8); // varint len = 0
    assert!(
        SyncChunk::decode(&raw_zero).is_err(),
        "F-04: SyncChunk::decode must reject 0-byte chunk"
    );
    assert!(
        !verify_chunk_hash(0, &[], &[0u8; 32]),
        "F-04: verify_chunk_hash on empty slice must return false, never panic"
    );
    assert!(
        !verify_chunk_hash(1, &vec![0u8; SYNC_CHUNK_SIZE + 1], &[0u8; 32]),
        "F-04: verify_chunk_hash on oversized slice must return false, never panic"
    );
}

#[test]
fn audit_f06_pool_anti_dos_in_flight_rolling_window_ipv6_64_and_tokens() {
    approved_tests::init_stage_plugins();
    let mut pool = SyncConnectionPool::new();
    let t0 = NetTime(1_000_000);

    // 1. IPv6 /64 prefix grouping + IPv4-mapped IPv6 canonicalization.
    let v6_a: IpAddr = "2001:db8:1234:5678::1".parse().unwrap();
    let v6_b: IpAddr = "2001:db8:1234:5678::2".parse().unwrap();
    pool.admit(v6_a, 10, t0).expect("first v6 peer");
    assert_eq!(
        pool.admit(v6_b, 11, t0),
        Err(SyncPoolReject::DuplicateIp),
        "F-06: second IPv6 address in the same /64 must share one per-IP slot"
    );

    // 2. Colliding token rejected without overwriting ip1.
    let ip1 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    let ip2 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
    pool.admit(ip1, 200, t0).expect("admit ip1");
    assert_eq!(
        pool.admit(ip2, 200, t0),
        Err(SyncPoolReject::DuplicateToken),
        "F-06: colliding token must be rejected instead of overwriting ip1"
    );

    // 3. Unsolicited, wrong-IP, and duplicate ACKs rejected.
    assert_eq!(
        pool.record_ack(
            ip1,
            SyncAck {
                token: 200,
                mod_index: 0,
                chunk_index: 0,
            },
            t0.plus(100_000),
        ),
        Err(SyncPoolReject::UnsolicitedAck)
    );
    pool.record_sent(200, 0, 0, SYNC_CHUNK_SIZE).expect("send");
    assert_eq!(
        pool.record_ack(
            ip2,
            SyncAck {
                token: 200,
                mod_index: 0,
                chunk_index: 0,
            },
            t0.plus(200_000),
        ),
        Err(SyncPoolReject::IpMismatch)
    );
    pool.record_ack(
        ip1,
        SyncAck {
            token: 200,
            mod_index: 0,
            chunk_index: 0,
        },
        t0.plus(300_000),
    )
    .expect("first valid ack");
    assert_eq!(
        pool.record_ack(
            ip1,
            SyncAck {
                token: 200,
                mod_index: 0,
                chunk_index: 0,
            },
            t0.plus(400_000),
        ),
        Err(SyncPoolReject::UnsolicitedAck),
        "F-06: duplicate ACK must be rejected"
    );

    // 4. Rolling 10 s speed window: early burst cannot bank stalling credit forever.
    for ci in 1..=10 {
        pool.record_sent(200, 0, ci, SYNC_CHUNK_SIZE)
            .expect("burst send");
        pool.record_ack(
            ip1,
            SyncAck {
                token: 200,
                mod_index: 0,
                chunk_index: ci,
            },
            t0.plus(1_000_000),
        )
        .expect("burst ack");
    }
    // Stall for 11 s (still < 15 s idle timeout, but rolling 10 s window is now 0 B).
    let evicted = pool.evict_stale(t0.plus(12_000_000));
    assert!(
        evicted.contains(&(200, SyncPoolReject::BelowSpeedFloor)),
        "F-06: early burst must not exempt peer from rolling 10 s speed floor"
    );

    // 5. Gameplay start immediately evicts active sync peers and refuses new ones (F-11).
    let ip3 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
    pool.admit(ip3, 301, t0.plus(12_500_000))
        .expect("admit fresh peer");
    let evicted_on_play = pool.set_phase(HostPhase::RunningGameplay);
    assert_eq!(evicted_on_play, vec![301]);
    assert!(pool.is_empty());
    assert_eq!(
        pool.admit(ip2, 300, t0.plus(13_000_000)),
        Err(SyncPoolReject::GameplayActive)
    );
}

#[test]
fn audit_f07_f12_offer_bounds_request_bounds_and_truncated_no_prealloc() {
    approved_tests::init_stage_plugins();
    // 1. Offer claiming archive_len = 1 with 10 chunk hashes must fail decode.
    let bad_offer = SyncOffer {
        token: 1,
        rules_edition: 1,
        mods: vec![SyncModOffer {
            mod_id: "bad-len".to_string(),
            version: "1.0.0".to_string(),
            mod_digest: [7; 32],
            archive_len: 1,
            pubkey: None,
            signature: None,
            view_capabilities: ViewSyncCapabilities::default(),
            chunk_hashes: vec![[0u8; 32]; 10],
        }],
    };
    let mut wire = Vec::new();
    bad_offer.encode(&mut wire).expect("encode");
    assert!(
        SyncOffer::decode(&wire).is_err(),
        "F-07: SyncOffer::decode must reject archive_len / chunk_hashes mismatch"
    );

    // 2. SyncRequest with chunk_count = 0 or 65535 must fail decode.
    for bad_count in [0u16, (SYNC_MAX_WINDOW_CHUNKS as u16) + 1, u16::MAX] {
        let bad_req = SyncRequest {
            token: 1,
            mod_index: 0,
            start_chunk: 0,
            chunk_count: bad_count,
        };
        let mut rwire = Vec::new();
        bad_req.encode(&mut rwire);
        assert!(
            SyncRequest::decode(&rwire).is_err(),
            "F-07: SyncRequest::decode must reject chunk_count={bad_count}"
        );
    }

    // 3. Truncated SyncOffer declaring 2048 chunk_hashes fails cleanly before allocating.
    let mut trunc = Vec::new();
    trunc.extend_from_slice(&1u64.to_le_bytes()); // token
    trunc.extend_from_slice(&1u64.to_le_bytes()); // rules_edition
    trunc.push(1); // 1 mod
    trunc.push(5); // mod_id len
    trunc.extend_from_slice(b"mod-a");
    trunc.push(5); // version len
    trunc.extend_from_slice(b"1.0.0");
    trunc.extend_from_slice(&[9u8; 32]); // digest
    trunc.extend_from_slice(&(64u64 * 1024 * 1024).to_le_bytes()); // 64 MiB
    trunc.push(0); // unsigned
    trunc.push(0); // view_caps
    // varint 2048 (0x80, 0x10) followed by 0 bytes of chunk hashes
    trunc.push(0x80);
    trunc.push(0x10);
    assert!(
        SyncOffer::decode(&trunc).is_err(),
        "F-12: truncated chunk_hashes must fail cleanly"
    );
}

#[test]
fn audit_f09_synced_mods_cap_and_orphan_tmp_cleanup() {
    approved_tests::init_stage_plugins();
    let root = tmp_dir("audit-f09");
    let synced_dir = root.join(store::SYNCED_MODS);
    std::fs::create_dir_all(&synced_dir).expect("mkdir");

    // Plant an orphan temp file and two archives totaling 20 KiB.
    let tmp_orphan = synced_dir.join("aaaa.kjkmod.tmp.1.1");
    let old_pkg = synced_dir.join("0001.kjkmod");
    let new_pkg = synced_dir.join("0002.kjkmod");
    std::fs::write(&tmp_orphan, vec![0u8; 4096]).expect("write orphan");
    std::fs::write(&old_pkg, vec![1u8; 10_240]).expect("write old");
    std::thread::sleep(std::time::Duration::from_millis(25));
    std::fs::write(&new_pkg, vec![2u8; 10_240]).expect("write new");

    let removed = enforce_synced_mods_cap(&synced_dir, 12_000).expect("cap");
    assert!(removed >= 14_336);
    assert!(
        !tmp_orphan.exists(),
        "F-09: orphaned tmp file must be removed"
    );
    assert!(
        !old_pkg.exists(),
        "F-09: oldest synced archive evicted over cap"
    );
    assert!(new_pkg.exists(), "F-09: newest synced archive kept");
}

#[test]
fn audit_f10_denylist_blocks_trailing_dot_ads_nul_non_ascii_tlk_mod() {
    approved_tests::init_stage_plugins();
    for hostile in [
        "chitin.key.",
        "dialog.tlk::$DATA",
        "evil.dll:stream",
        "chitin.key/",
        "chitin.key/.",
        "di\u{0430}log.tlk",
        "dialog.tlk\0",
        "custom.tlk",
        "modules/001ebo.mod",
        "saves/game.sav",
    ] {
        assert!(
            is_denied_sync_filename(hostile),
            "F-10: is_denied_sync_filename must reject {hostile:?}"
        );
    }
}

#[test]
fn audit_f11_token_derivation_and_empty_diff_digest_mismatch() {
    approved_tests::init_stage_plugins();
    let secret = [0x42u8; 32];
    let ip_a = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    let ip_b = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
    let t1 = derive_sync_token(&secret, ip_a, 1, NetTime(100));
    let t2 = derive_sync_token(&secret, ip_a, 2, NetTime(100));
    let t3 = derive_sync_token(&secret, ip_b, 1, NetTime(100));
    assert_ne!(t1, 0);
    assert_ne!(t1, t2);
    assert_ne!(t1, t3);

    let (bytes, digest) = pack_test_mod("bounty-board", "0.2.0", true, b"payload");
    let mut catalog = SyncCatalog::new();
    catalog
        .register(SyncCatalogCandidate {
            mod_id: "bounty-board",
            version: "0.2.0",
            mod_digest: digest,
            layer_is_kjkm: true,
            redistributable: true,
            entry_paths: &["mod.toml".to_string(), "data/payload.bin".to_string()],
            pubkey: None,
            view_capabilities: ViewSyncCapabilities::default(),
            archive_bytes: bytes,
        })
        .expect("register");
    let host = base_creds("host", "sha1", 0x9001, true);
    let mut peer = base_creds("guest", "sha1", 0x9001, true);
    // Different game digest with identical groups -> differing is empty!
    peer.games[0].digest = [0x99; 32];
    assert!(
        matches!(
            evaluate_sync_gate(
                HostPhase::LobbyOrIdle,
                &catalog,
                &["bounty-board".to_string()],
                &host,
                &peer,
                true,
                t1,
            ),
            Err(Refusal::GameData { .. })
        ),
        "F-11: mismatched game digest with empty differing groups must refuse as GameData"
    );
}

#[test]
fn audit_f13_consent_format_line_and_kjkm_reserved_path_hardening() {
    approved_tests::init_stage_plugins();
    let row = ModSyncRow {
        mod_id: "spoof\r\nmod".to_string(),
        version: "1.0\x1b[31m\rFAKE\u{202E}".to_string(),
        archive_bytes: 128,
        cached: false,
        mod_digest: [0u8; 32],
        short_digest: "0123456789ab".to_string(),
        trust: ModSyncTrustBadge::Unsigned,
        view_caps: ModSyncViewCaps::default(),
        sim_caps: Vec::new(),
    };
    let line = row.format_line();
    assert!(
        !line.contains('\x1b')
            && !line.contains('\r')
            && !line.contains('\n')
            && !line.contains('\u{202E}'),
        "F-13: format_line must strip ESC/CR/LF/BiDi characters, got {line:?}"
    );
    assert!(
        vfs::kjkm::validate_kjkm_path("con .txt").is_err(),
        "F-13: Windows reserved stem with trailing space before dot must be rejected"
    );
    assert!(
        !mod_abi::view::is_safe_mod_rel_path("C:evil.rhai"),
        "F-13: drive-relative script path must be rejected"
    );
}

#[cfg(feature = "rig")]
#[test]
fn audit_f08_kjkmod_mount_rejects_corrupted_signature_and_revoked_key() {
    approved_tests::init_stage_plugins();
    use kjk_game::profile::LoadedProfile;
    use vfs::Game;
    use vfs::profile::{LayerKind, Profile, ProfileLayer};

    let dir = tmp_dir("audit-f08-mount");
    let manifest = br#"[mod]
id = "trust-mount-mod"
name = "Trust Mount Mod"
version = "1.0.0"
schema_version = 1
redistributable = true
game = "tsl"
tier = 2
engine_api = "0.2"
"#;
    let unsigned = KjkmArchive::pack_entries(
        &[("mod.toml".to_string(), manifest.to_vec())],
        Compression::Store,
    )
    .expect("pack");
    let key = generate_signing_key().expect("keygen");
    let mut signed = sign_kjkm(&unsigned, &key).expect("sign");

    // 1. Corrupt 1 bit inside the 64-byte SIG1 signature -> mount MUST fail!
    let bad_path = dir.join("bad_sig.kjkmod");
    let sig_byte = signed.len() - 10;
    signed[sig_byte] ^= 0x01;
    std::fs::write(&bad_path, &signed).expect("write bad sig");
    let profile = Profile {
        schema_version: 1,
        name: "test".to_string(),
        game: Game::Kotor2,
        layers: vec![ProfileLayer {
            name: "bad".to_string(),
            kind: LayerKind::KjkMod,
            path: Some(bad_path),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let err = match LoadedProfile::from_profile_with_trust(
        profile,
        Some(&dir),
        &TrustRing::default(),
        &TofuStore::default(),
    ) {
        Err(err) => err,
        Ok(_) => panic!("corrupted SIG1 must fail profile mount"),
    };
    assert!(err.contains("Ed25519 trust verification"), "got: {err}");

    // 2. Valid signature from a revoked key -> mount MUST fail!
    signed[sig_byte] ^= 0x01;
    let revoked_path = dir.join("revoked.kjkmod");
    std::fs::write(&revoked_path, &signed).expect("write revoked");
    let mut ring = TrustRing::default();
    ring.revoked
        .insert(key.verifying_key().to_bytes(), "compromised".to_string());
    let profile = Profile {
        schema_version: 1,
        name: "test".to_string(),
        game: Game::Kotor2,
        layers: vec![ProfileLayer {
            name: "revoked".to_string(),
            kind: LayerKind::KjkMod,
            path: Some(revoked_path),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let err = match LoadedProfile::from_profile_with_trust(
        profile,
        Some(&dir),
        &ring,
        &TofuStore::default(),
    ) {
        Err(err) => err,
        Ok(_) => panic!("revoked key must fail profile mount"),
    };
    assert!(err.contains("REVOKED"), "got: {err}");
}
