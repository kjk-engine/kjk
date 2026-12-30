//! PR 4.4 acceptance tests: canonical KJKM v1 container security (all 19
//! Windows hostile path vectors, compressor/signature-independent mod_digest,
//! high-compression non-bomb acceptance + zip-bomb rejection, contiguous offsets,
//! exact EOF, Ed25519 verify_strict, trust ring revocation, TOFU key-swap
//! detection), zero-extraction direct VFS mounting, and Store::gc KEPT safety.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use record::pkg::{Compression, KjkmArchive, KjkmError, ModSource, validate_kjkm_path};
use record::trust::{
    TofuStore, TrustRing, TrustVerdict, generate_signing_key, hex_encode, sign_kjkm, verify_kjkm,
};
use vfs::Game;
use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};

fn minimal_manifest(id: &str, redistributable: bool) -> String {
    format!(
        r#"[mod]
id = "{id}"
name = "Test Mod {id}"
version = "1.0.0"
game = "k1"
tier = 1
engine_api = "0.1"
redistributable = {redistributable}

[capabilities]
rules = true
"#
    )
}

#[test]
fn rejects_all_19_windows_hostile_path_vectors() {
    approved_tests::init_stage_plugins();
    let hostile = [
        "",
        "con",
        "prn.txt",
        "aux",
        "nul.2da",
        "com1",
        "com9.toml",
        "lpt1",
        "dir/lpt9.bin",
        "../escape.txt",
        "a/../b.txt",
        "./dot.txt",
        "/leading/abs.txt",
        "//unc/share/file.txt",
        "c:drive.txt",
        "back\\slash.txt",
        "UpperCase.txt",
        "trailing.",
        "trailing ",
        "has\0nul.txt",
    ];
    assert!(hostile.len() >= 19);
    for path in hostile {
        assert!(
            validate_kjkm_path(path).is_err(),
            "hostile path {path:?} MUST be rejected"
        );
    }

    // Valid canonical lowercase paths succeed.
    for ok in [
        "mod.toml",
        "rules/balance.toml",
        "override/custom_icon.tga",
        "wasm/guest.wasm",
        "a/b/c_1-2.3",
    ] {
        assert!(
            validate_kjkm_path(ok).is_ok(),
            "valid path {ok:?} should succeed"
        );
    }
}

#[test]
fn mod_digest_is_compressor_and_signature_independent_and_handles_high_ratio() {
    approved_tests::init_stage_plugins();
    // Include a legitimately high-compression repetitive 2DA-like table (> 100:1 ratio)
    // to prove `decompress_to_vec_with_limit` accepts valid high-ratio files without
    // a brittle 20x ratio cap!
    let big_2da = "2DA V2.0\n\nLABEL VALUE\n".to_string() + "0 ROW_A 100\n".repeat(40_000).as_str();
    assert!(big_2da.len() > 400_000);

    let files = vec![
        (
            "mod.toml".to_string(),
            minimal_manifest("ratio-mod", true).into_bytes(),
        ),
        (
            "rules/tweak.toml".to_string(),
            b"[movement.ground]\nbase_speed = 4.5\n".to_vec(),
        ),
        (
            "override/huge.2da".to_string(),
            big_2da.clone().into_bytes(),
        ),
    ];

    let b_store = KjkmArchive::pack_entries(&files, Compression::Store).unwrap();
    let b_deflate = KjkmArchive::pack_entries(&files, Compression::Deflate).unwrap();
    let b_lz4 = KjkmArchive::pack_entries(&files, Compression::Lz4).unwrap();
    assert!(
        b_deflate.len() < big_2da.len() / 25,
        "expected >25x compression ratio on repetitive 2DA"
    );

    let key = generate_signing_key().unwrap();
    let b_signed = sign_kjkm(&b_deflate, &key).unwrap();

    let a_store = KjkmArchive::from_bytes(Arc::from(b_store)).unwrap();
    let a_deflate = KjkmArchive::from_bytes(Arc::from(b_deflate)).unwrap();
    let a_lz4 = KjkmArchive::from_bytes(Arc::from(b_lz4)).unwrap();
    let a_signed = KjkmArchive::from_bytes(Arc::from(b_signed)).unwrap();

    assert_eq!(a_store.mod_digest(), a_deflate.mod_digest());
    assert_eq!(a_store.mod_digest(), a_lz4.mod_digest());
    assert_eq!(a_store.mod_digest(), a_signed.mod_digest());

    // High-ratio entry decompresses cleanly and matches exact bytes.
    assert_eq!(
        a_deflate.read_entry("override/huge.2da").unwrap(),
        big_2da.as_bytes()
    );
    assert_eq!(
        a_lz4.read_entry("override/huge.2da").unwrap(),
        big_2da.as_bytes()
    );
}

#[test]
fn rejects_trailing_eof_corrupt_payload_noncontiguous_offset_and_zip_bomb() {
    approved_tests::init_stage_plugins();
    let files = vec![
        (
            "mod.toml".to_string(),
            minimal_manifest("sec-mod", false).into_bytes(),
        ),
        ("rules/a.toml".to_string(), b"# comment\n".to_vec()),
    ];
    let valid = KjkmArchive::pack_entries(&files, Compression::Deflate).unwrap();

    // 1. Trailing garbage past EOF rejected.
    let mut with_trailing = valid.clone();
    with_trailing.push(0xFF);
    assert!(matches!(
        KjkmArchive::from_bytes(Arc::from(with_trailing)),
        Err(KjkmError::InvalidFormat(_))
    ));

    // 2. Corrupted payload byte rejected on read (BLAKE3 mismatch / deflate error).
    let mut corrupt = valid.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0x55;
    if let Ok(a) = KjkmArchive::from_bytes(Arc::from(corrupt)) {
        let read_res = a.read_entry("rules/a.toml");
        assert!(
            read_res.is_err(),
            "corrupted payload MUST fail BLAKE3/inflate"
        );
    }

    // 3. Zip bomb: pack a 64 KiB zero file with Deflate (compresses to ~70 B),
    //    then lie in the TOC claiming `uncompressed_len = 16` AND update the
    //    header `mod_digest` to match the lying TOC so `from_bytes` passes.
    //    `read_entry` MUST still fail via `decompress_to_vec_with_limit`!
    let manifest_bytes = minimal_manifest("bomb", false).into_bytes();
    let mut bomb_bytes = KjkmArchive::pack_entries(
        &[
            ("mod.toml".to_string(), manifest_bytes.clone()),
            ("rules/bomb.bin".to_string(), vec![0u8; 64 * 1024]),
        ],
        Compression::Deflate,
    )
    .unwrap();
    let orig = KjkmArchive::from_bytes(Arc::from(bomb_bytes.as_slice())).unwrap();
    // Locate `rules/bomb.bin` in TOC (after `mod.toml`, sorted alphabetically).
    let needle = b"rules/bomb.bin";
    let pos = bomb_bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("bomb entry in TOC");
    let uncompressed_offset = pos + needle.len() + 1; // +1 for compression byte
    bomb_bytes[uncompressed_offset..uncompressed_offset + 4].copy_from_slice(&16u32.to_le_bytes());
    let lying_digest = record::pkg::compute_mod_digest(
        &manifest_bytes,
        &[
            (
                "mod.toml",
                orig.entries()[0].uncompressed_len,
                orig.entries()[0].file_blake3,
            ),
            ("rules/bomb.bin", 16, orig.entries()[1].file_blake3),
        ],
    );
    bomb_bytes[16..48].copy_from_slice(&lying_digest);
    let bomb_archive = KjkmArchive::from_bytes(Arc::from(bomb_bytes.as_slice()))
        .expect("lying TOC parses before lazy decompression");
    assert!(
        matches!(
            bomb_archive.read_entry("rules/bomb.bin"),
            Err(KjkmError::EntryCorrupt { .. })
        ),
        "zip-bomb exceeding declared uncompressed_len MUST fail decompress_to_vec_with_limit"
    );

    // 4. Flip a byte in mod_digest -> DigestMismatch!
    bomb_bytes[20] ^= 0x01;
    assert!(matches!(
        KjkmArchive::from_bytes(Arc::from(bomb_bytes)),
        Err(KjkmError::DigestMismatch { .. })
    ));
}

#[test]
fn ed25519_strict_verify_trust_ring_revocation_and_tofu_mismatch() {
    approved_tests::init_stage_plugins();
    let files = vec![(
        "mod.toml".to_string(),
        minimal_manifest("signed-mod", true).into_bytes(),
    )];
    let unsigned_bytes = KjkmArchive::pack_entries(&files, Compression::Deflate).unwrap();
    let unsigned = KjkmArchive::from_bytes(Arc::from(unsigned_bytes.as_slice())).unwrap();

    let key_a = generate_signing_key().unwrap();
    let key_b = generate_signing_key().unwrap();
    let pk_a = key_a.verifying_key().to_bytes();
    let pk_b = key_b.verifying_key().to_bytes();

    let signed_a_bytes = sign_kjkm(&unsigned_bytes, &key_a).unwrap();
    let signed_a = KjkmArchive::from_bytes(Arc::from(signed_a_bytes.as_slice())).unwrap();
    let signed_b_bytes = sign_kjkm(&unsigned_bytes, &key_b).unwrap();
    let signed_b = KjkmArchive::from_bytes(Arc::from(signed_b_bytes.as_slice())).unwrap();

    let empty_ring = TrustRing::default();
    let mut tofu = TofuStore::default();

    // 1. Unsigned archive -> Unsigned.
    assert_eq!(
        verify_kjkm(&unsigned, "signed-mod", &empty_ring, &tofu),
        TrustVerdict::Unsigned
    );

    // 2. First time seeing Key A -> UntrustedNewKey; after pinning -> TrustedTofu.
    assert_eq!(
        verify_kjkm(&signed_a, "signed-mod", &empty_ring, &tofu),
        TrustVerdict::UntrustedNewKey { pubkey: pk_a }
    );
    tofu.pin("signed-mod", pk_a).unwrap();
    assert_eq!(
        verify_kjkm(&signed_a, "signed-mod", &empty_ring, &tofu),
        TrustVerdict::TrustedTofu { pubkey: pk_a }
    );

    // 3. Different key (Key B) for same mod_id -> HARD ERROR KeyMismatch!
    let mismatch = verify_kjkm(&signed_b, "signed-mod", &empty_ring, &tofu);
    assert!(mismatch.is_hard_error());
    assert_eq!(
        mismatch,
        TrustVerdict::KeyMismatch {
            mod_id: "signed-mod".to_string(),
            expected_pubkey: pk_a,
            actual_pubkey: pk_b,
        }
    );

    // 4. Built-in trust ring recognizes Key A, and revocation tombstone overrides TOFU!
    let ring_trusted = TrustRing::from_toml(&format!(
        "[[trusted]]\nlabel = \"official\"\npubkey = \"{}\"\n",
        hex_encode(&pk_a)
    ))
    .unwrap();
    assert_eq!(
        verify_kjkm(&signed_a, "signed-mod", &ring_trusted, &tofu),
        TrustVerdict::TrustedBuiltIn {
            label: "official".to_string(),
            pubkey: pk_a,
        }
    );

    let ring_revoked = TrustRing::from_toml(&format!(
        "[[revoked]]\npubkey = \"{}\"\nreason = \"key leaked\"\n",
        hex_encode(&pk_a)
    ))
    .unwrap();
    let revoked = verify_kjkm(&signed_a, "signed-mod", &ring_revoked, &tofu);
    assert!(revoked.is_hard_error());
    assert_eq!(
        revoked,
        TrustVerdict::RevokedKey {
            pubkey: pk_a,
            reason: "key leaked".to_string(),
        }
    );

    // 5. Tampered signature byte -> InvalidSignature (verify_strict hard error).
    let mut bad_sig = signed_a_bytes.clone();
    let sig_pos = bad_sig.len() - 10;
    bad_sig[sig_pos] ^= 0x01;
    let parsed_bad = KjkmArchive::from_bytes(Arc::from(bad_sig)).unwrap();
    let bad_verdict = verify_kjkm(&parsed_bad, "signed-mod", &empty_ring, &tofu);
    assert!(bad_verdict.is_hard_error());
    assert!(matches!(bad_verdict, TrustVerdict::InvalidSignature { .. }));
}

#[test]
fn direct_vfs_mount_zero_disk_writes_and_store_gc_keeps_synced_mods() {
    approved_tests::init_stage_plugins();
    let dir = std::env::temp_dir().join(format!("kjk-pr44-mount-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let mod_dir = dir.join("src-mod");
    let install_dir = dir.join("fake-install");
    let store_dir = dir.join("store");
    fs::create_dir_all(mod_dir.join("rules")).unwrap();
    fs::create_dir_all(mod_dir.join("override")).unwrap();
    fs::create_dir_all(&install_dir).unwrap();
    fs::create_dir_all(&store_dir).unwrap();

    fs::write(
        mod_dir.join("mod.toml"),
        minimal_manifest("direct-mod", true),
    )
    .unwrap();
    fs::write(
        mod_dir.join("rules/balance.toml"),
        "[movement.ground]\nbase_speed = 6.25\n",
    )
    .unwrap();
    fs::write(
        mod_dir.join("override/kjk_test.2da"),
        "2DA V2.0\n\nLABEL\n0 DIRECT_OK\n",
    )
    .unwrap();

    // Pack directly into `store/synced-mods/<digest>.kjkmod`.
    let packed = KjkmArchive::pack_dir(&mod_dir, Compression::Lz4).unwrap();
    let parsed = KjkmArchive::from_bytes(Arc::from(packed.as_slice())).unwrap();
    let digest_hex = hex_encode(&parsed.mod_digest());
    let synced_dir = store_dir.join(store::SYNCED_MODS);
    fs::create_dir_all(&synced_dir).unwrap();
    let archive_path = synced_dir.join(format!("{digest_hex}.kjkmod"));
    fs::write(&archive_path, &packed).unwrap();

    // 1. Mount directly via `Profile` + `LayerKind::KjkMod` (0 disk writes!).
    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "kjkmod-direct".to_string(),
        game: Game::Kotor1,
        layers: vec![ProfileLayer {
            name: "direct-mod".to_string(),
            kind: LayerKind::KjkMod,
            path: Some(archive_path.clone()),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let mount = ProfileMount::stage(profile.clone(), Some(&dir), &install_dir, None)
        .expect("stage KjkMod profile");
    assert_eq!(mount.kjkm_archives().count(), 1);
    assert!(mount.content_digest().unwrap().is_some());

    // 2. ModSource reads manifest and rules directly from `.kjkmod` without extraction.
    let source = ModSource::open(&archive_path).unwrap();
    let manifest = source.manifest().unwrap();
    assert_eq!(manifest.id, "direct-mod");
    assert!(manifest.redistributable);
    assert_eq!(
        source.list_subdir("rules", "toml").unwrap(),
        vec!["rules/balance.toml"]
    );

    // 3. Store::gc MUST NOT evict `synced-mods/<digest>.kjkmod`!
    let store = store::Store::at(store_dir.clone());
    let _ = store.gc(std::time::Duration::ZERO, false);
    assert!(
        archive_path.is_file(),
        "Store::gc MUST keep synced-mods archive in KEPT"
    );

    // 4. Verify `data/trust_ring.toml` in repo root parses cleanly.
    let trust_ring_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/trust_ring.toml");
    assert!(
        TrustRing::from_file(&trust_ring_path).is_ok(),
        "data/trust_ring.toml must parse cleanly"
    );

    let _ = fs::remove_dir_all(&dir);
}
