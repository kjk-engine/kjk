//! A replacement model's `.glb` file (`game::model_glb`) reads back as it
//! was written, and a damaged file is refused.
//!
//! `round_trip` moved 2026-12-15 from the unit tests inside the game,
//! approved 2026-12-21. `a_damaged_file_is_refused` proposed 2026-12-22,
//! awaiting approval. Built only with `--features rig`, as they read the
//! game's library.

use kjk_game::model_glb::{GlbMesh, read_glb, write_glb};
use serde_json::{Value, json};

/// A mesh of one triangle.
fn triangle() -> GlbMesh {
    GlbMesh {
        name: "a".into(),
        material: "t|l".into(),
        extras: json!({"kjk_index": 3}),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.5]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.1, 0.2]; 3],
        uv2: vec![[0.3, 0.4]; 3],
        indices: vec![0, 1, 2],
        rise_m: Vec::new(),
    }
}

#[test]
fn round_trip() {
    let mesh = triangle();
    let bytes = write_glb(std::slice::from_ref(&mesh), json!({}));
    assert_eq!(bytes.len() % 4, 0);
    let back = read_glb(&bytes).unwrap();
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].positions, mesh.positions);
    assert_eq!(back[0].uv2, mesh.uv2);
    assert_eq!(back[0].indices, mesh.indices);
    assert_eq!(back[0].material, "t|l");
    assert_eq!(back[0].extras["kjk_index"], 3);
}

/// The file of one triangle, whose JSON description has `value` as the
/// number `key` of the first entry of `list`. Accessor 0 and buffer view 0
/// are the three corner positions, 12 bytes each.
fn damaged(list: &str, key: &str, value: u64) -> Vec<u8> {
    let bytes = write_glb(&[triangle()], json!({}));
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let (header, rest) = bytes.split_at(20);
    let (text, bin) = rest.split_at(word(12));
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    doc[list][0][key] = value.into();
    let mut text = serde_json::to_vec(&doc).unwrap();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = header.to_vec();
    out[8..12].copy_from_slice(&((20 + text.len() + bin.len()) as u32).to_le_bytes());
    out[12..16].copy_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&text);
    out.extend_from_slice(bin);
    out
}

/// A file whose corner positions do not lie in its buffer is refused with a
/// reason. A very large count once made the game reserve that much memory
/// and crash. The same change with the number the file already had is read.
#[test]
fn a_damaged_file_is_refused() {
    assert!(read_glb(&damaged("accessors", "count", 3)).is_ok());
    assert!(read_glb(&damaged("bufferViews", "byteStride", 12)).is_ok());
    for (list, key, value) in [
        ("accessors", "count", 1_000),
        ("accessors", "count", 1 << 60),
        ("accessors", "count", u64::MAX),
        ("accessors", "byteOffset", 1 << 40),
        ("accessors", "byteOffset", u64::MAX),
        ("bufferViews", "byteOffset", u64::MAX),
        ("bufferViews", "byteStride", 0),
        ("bufferViews", "byteStride", 4),
        ("bufferViews", "byteStride", u64::MAX),
    ] {
        let read = read_glb(&damaged(list, key, value));
        let why = read.expect_err(&format!("{list} with {key} {value}"));
        assert!(why.contains("accessor"), "{list} with {key} {value}: {why}");
    }
}
