//! Roots and stones placed by the floor shape bake (`game::floor_pieces`).
//!
//! On a straight corridor 4 m wide, roots start at the foot of the walls
//! and grow out across the floor, and the floor rises along them without
//! leaving its limits over the walkmesh. Stones sink into the floor by the
//! share their rule asks, and never two in one place. What the bake placed
//! reads back as it was written.
//!
//! Proposed 2026-12-18, awaiting approval. Built only with `--features rig`,
//! as it reads the game's library.

use glam::{Vec2, Vec3};
use kjk_game::floor_pieces::{PieceRules, Pieces, Placed, Rock, place};
use kjk_game::floor_shape::{ABOVE_EDGE_M, BELOW_M, FloorField, FloorShape, ShapeGrid};

/// A flat corridor along X, 4 m wide (Y from -2 to 2) and 10 m long, in
/// cells of 0.1 m: its track's middle line runs along Y = 0.
fn corridor() -> (ShapeGrid, Vec<[Vec3; 3]>) {
    let cell = 0.1;
    let (width, height) = (100, 40);
    let mut z = Vec::new();
    let mut track = Vec::new();
    let mut obstacle = Vec::new();
    for y in 0..height {
        for _ in 0..width {
            let py = -2.0 + (y as f32 + 0.5) * cell;
            z.push(0.0);
            track.push(py.abs());
            obstacle.push(2.0 - py.abs());
        }
    }
    let floor = vec![
        [
            Vec3::new(0.0, -2.0, 0.0),
            Vec3::new(10.0, -2.0, 0.0),
            Vec3::new(10.0, 2.0, 0.0),
        ],
        [
            Vec3::new(0.0, -2.0, 0.0),
            Vec3::new(10.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ],
    ];
    (
        ShapeGrid {
            min: Vec2::new(0.0, -2.0),
            cell,
            width,
            height,
            z,
            track,
            obstacle,
            walk: vec![0.0; width * height],
        },
        floor,
    )
}

fn rules(dir: &std::path::Path) -> PieceRules {
    let obj = "v -0.1 -0.1 0\nv 0.1 -0.1 0\nv 0 0.1 0\nv 0 0 0.12\nvt 0 0\nvt 1 0\nvt 0 1\nvt 1 1\nvn 0 0 1\nf 1/1/1 2/2/1 4/4/1\nf 2/2/1 3/3/1 4/4/1\nf 3/3/1 1/1/1 4/4/1\n";
    std::fs::create_dir_all(dir.join("stones")).unwrap();
    std::fs::write(dir.join("stones/rock.obj"), obj).unwrap();
    let text = r#"
vars = ["across = track / (track + obstacle + 0.05)"]

[[roots]]
name = "wall-roots"
starts_per_m2 = "2 * (1 - smooth(0.05, 0.3, obstacle))"
ends = "1 - smooth(0.3, 0.4, across)"
length_m = [0.8, 1.5]
width_m = [0.06, 0.02]
ridge_m = [0.03, 0.03]
seed = 1

[[meshes]]
name = "rock"
obj = "stones/rock.obj"
picture = "stones/rock.png"

[[stones]]
name = "edge"
meshes = ["rock"]
per_m2 = "3 * smooth(0.4, 0.5, across)"
size_m = [0.2, 0.3]
sink = [0.6, 0.6]
bed_m = 0.01
seed = 2
"#;
    let file = dir.join("402dxn.pieces.toml");
    std::fs::write(&file, text).unwrap();
    PieceRules::read(&file).unwrap()
}

fn shape() -> FloorShape {
    FloorShape {
        reach: 5.0,
        lumps: 0.0,
        basin_share: 0.0,
        ..FloorShape::default()
    }
}

#[test]
fn roots_start_at_the_walls_and_grow_out() {
    let dir = std::env::temp_dir().join(format!("kjk-floor-pieces-a-{}", std::process::id()));
    let rules = rules(&dir);
    let (grid, floor) = corridor();
    let field = FloorField::new(shape(), grid, &floor);
    let placed = place(&rules, &field, &Rock::default(), &[]).unwrap();
    assert!(!placed.root.is_empty(), "no root was placed");
    for root in &placed.root {
        let first = root.points.first().unwrap();
        let last = root.points.last().unwrap();
        // A main root starts within 0.35 m of a wall; a side root starts on
        // its main root, nearer the middle.
        assert!(
            first[1].abs() > 1.2,
            "a root starts {} m from the middle line",
            first[1].abs()
        );
        assert!(
            last[1].abs() < first[1].abs() + 0.05,
            "a root grows back toward the wall"
        );
        assert!(
            last[4] < 1.0e-3,
            "a root's ridge does not dive into the mud at its end"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_ridges_keep_the_floor_within_its_limits() {
    let dir = std::env::temp_dir().join(format!("kjk-floor-pieces-b-{}", std::process::id()));
    let rules = rules(&dir);
    let (grid, floor) = corridor();
    let mut field = FloorField::new(shape(), grid, &floor);
    let placed = place(&rules, &field, &Rock::default(), &[]).unwrap();
    // Along a root's line the floor stands higher than it did.
    let root = &placed.root[0];
    let mid = root.points[root.points.len() / 3];
    let on_root = Vec2::new(mid[0], mid[1]);
    let without = field.height(on_root);
    field.pieces = Some(Pieces::new(placed.clone()));
    assert!(
        field.height(on_root) > without + 0.004,
        "the floor does not rise along a root"
    );
    // Every place keeps within the limits, the ridges' tops included.
    for i in 0..4000 {
        let p = Vec2::new(1.0 + (i % 80) as f32 * 0.1, -1.95 + (i / 80) as f32 * 0.078);
        let h = field.height(p);
        assert!(
            (-BELOW_M - 1.0e-4..=ABOVE_EDGE_M + 1.0e-4).contains(&h),
            "the floor stands {h} m over the walkmesh"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn stones_sink_and_keep_apart() {
    let dir = std::env::temp_dir().join(format!("kjk-floor-pieces-c-{}", std::process::id()));
    let rules = rules(&dir);
    let (grid, floor) = corridor();
    let field = FloorField::new(shape(), grid, &floor);
    let placed = place(&rules, &field, &Rock::default(), &[]).unwrap();
    assert!(!placed.piece.is_empty(), "no stone was placed");
    for (i, s) in placed.piece.iter().enumerate() {
        // The mesh is 0.12 m high at a scale of 1 and sinks by 60%.
        let sunk = s.floor[2] - s.at[2];
        let expected = 0.6 * 0.12 * s.scale;
        assert!(
            (sunk - expected).abs() < 0.01,
            "a stone sinks {sunk} m, not {expected} m"
        );
        for t in &placed.piece[i + 1..] {
            let d = Vec2::new(s.floor[0] - t.floor[0], s.floor[1] - t.floor[1]).length();
            assert!(
                d >= 0.9 * (s.radius_m + t.radius_m) - 1.0e-4,
                "two stones overlap"
            );
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn what_was_placed_reads_back() {
    let dir = std::env::temp_dir().join(format!("kjk-floor-pieces-d-{}", std::process::id()));
    let rules = rules(&dir);
    let (grid, floor) = corridor();
    let field = FloorField::new(shape(), grid, &floor);
    let placed = place(&rules, &field, &Rock::default(), &[]).unwrap();
    let file = dir.join("402dxn.pieces.placed.toml");
    placed.write(&file).unwrap();
    assert_eq!(Placed::read(&file).unwrap(), placed);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn trunk_roots_start_at_the_root_tips_of_generated_trunks() {
    let dir = std::env::temp_dir().join(format!("kjk-floor-pieces-trunks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = r#"
vars = ["across = track / (track + obstacle + 0.05)"]

[[roots]]
name = "trunk-roots"
from = "trunks"
length_m = [1.0, 1.0]
width_m = [0.12, 0.03]
ridge_m = [0.03, 0.03]
spread_deg = 0
wander = 0
seed = 3
"#;
    let file = dir.join("402dxn.pieces.toml");
    std::fs::write(&file, text).unwrap();
    let rules = PieceRules::read(&file).unwrap();
    let (grid, floor) = corridor();
    let field = FloorField::new(shape(), grid, &floor);
    let tips = [
        kjk_game::floor_pieces::TrunkTip { at: Vec2::new(5.0, 1.5), dir: Vec2::new(0.0, -1.0), width_m: 0.2 },
        kjk_game::floor_pieces::TrunkTip { at: Vec2::new(5.0, 5.0), dir: Vec2::new(0.0, -1.0), width_m: 0.2 },
    ];
    let placed = place(&rules, &field, &Rock::default(), &tips).unwrap();
    assert_eq!(placed.root.len(), 1, "one root for the tip on the floor, none for the tip off it");
    let root = &placed.root[0];
    let (first, last) = (root.points.first().unwrap(), root.points.last().unwrap());
    assert!((first[0] - 5.0).abs() < 1e-4 && (first[1] - 1.5).abs() < 1e-4, "it starts at the tip");
    assert!(last[1] < first[1] - 0.5, "it runs the tip's way, toward the middle line");
    assert!((first[3] - 0.1).abs() < 1e-4, "it is as wide as the tip at its start");
    assert!(placed.notes[0].contains("2 root tips") && placed.notes[0].contains("1 off"), "{:?}", placed.notes);
    let none = PieceRules::read(&file).map(|rules| place(&rules, &field, &Rock::default(), &[]).unwrap());
    assert!(none.unwrap().root.is_empty(), "no tips, no trunk roots");
    let bad = dir.join("bad.pieces.toml");
    std::fs::write(&bad, text.replace("from = \"trunks\"", "from = \"walls\"")).unwrap();
    assert!(PieceRules::read(&bad).is_err(), "an unknown from is refused");
    std::fs::remove_dir_all(&dir).ok();
}
