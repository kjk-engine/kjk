//! A replacement model's `.glb` file (`game::model_glb`) reads back as it
//! was written.
//!
//! Moved 2026-12-15 from the unit tests inside the game, awaiting approval.
//! Built only with `--features rig`, as it reads the game's library.

use kjk_game::model_glb::{GlbMesh, read_glb, write_glb};
use serde_json::json;

#[test]
fn round_trip() {
    let mesh = GlbMesh {
        name: "a".into(),
        material: "t|l".into(),
        extras: json!({"kjk_index": 3}),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.5]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.1, 0.2]; 3],
        uv2: vec![[0.3, 0.4]; 3],
        indices: vec![0, 1, 2],
        rise_m: Vec::new(),
    };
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
