//! The rock walls' real relief (`game::wall_shape`) and its bake
//! (`game::wall_bake`).
//!
//! Two wall meshes that share an edge move it alike, so no crack opens
//! between them. The rock is only pushed in, except for the pile of soil
//! at the foot of a wall, which never comes up through a floor that slopes
//! away and leaves the floor's edge where it was. The fast shaping gives
//! every corner the very bits the first, slow version gave, on walls that
//! meet a floor of several faces at their corners, under a sky far larger
//! than the area, placed off the origin and turned. A bake reads back as it
//! was written, and its keys change with every input of the shaping.
//!
//! Proposed 2026-12-15, awaiting approval. Built only with `--features rig`,
//! as it reads the game's library.

use asset_odyssey::model::MeshIr;
use glam::{Mat4, Quat, Vec3};
use kjk_game::wall_bake::{AreaKey, Bake, Entry, mesh_key};
use kjk_game::wall_shape::{AreaShape, RoomMesh, SOIL_HEIGHT_M, SOIL_OUT_M, SOIL_SINK, Shape};

use crate::wall_shape_reference as reference;

const ROCK: &str = "dxn_clif3";
const GROUND: &str = "dxn_grnd";

fn mesh(positions: Vec<[f32; 3]>, indices: Vec<u32>, texture: &str) -> MeshIr {
    MeshIr {
        node: 0,
        normals: vec![[1.0, 0.0, 0.0]; positions.len()],
        uv1: (0..positions.len())
            .map(|i| [i as f32 * 0.25, 0.5])
            .collect(),
        uv2: vec![[0.0; 2]; positions.len()],
        positions,
        indices,
        texture: Some(texture.to_string()),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    }
}

fn shape(depth: f32) -> Shape {
    Shape {
        depth,
        size: 3.0,
        layer: 0.9,
        step: 0.2,
    }
}

/// The area of `parts` placed by `to_game`, its rock walls ready to shape.
fn area(shape: Shape, parts: &[&MeshIr], to_game: Mat4) -> AreaShape {
    let meshes: Vec<RoomMesh> = parts
        .iter()
        .map(|part| RoomMesh { part, to_game })
        .collect();
    let targets: Vec<RoomMesh> = parts
        .iter()
        .filter(|part| part.texture.as_deref() == Some(ROCK))
        .map(|part| RoomMesh { part, to_game })
        .collect();
    AreaShape::build(
        shape,
        &[ROCK.into()],
        &[GROUND.into()],
        meshes.into_iter(),
        &targets,
    )
}

/// Where a corner lies, to 5 mm.
fn weld(p: [f32; 3]) -> [i32; 3] {
    p.map(|v| (v / 0.005).round() as i32)
}

#[test]
fn two_meshes_sharing_an_edge_move_it_alike() {
    // A wall 4 m long and 3 m high, facing +X, in two meshes that share
    // the edge at y = 2, and a floor under it.
    let left = mesh(
        vec![
            [0.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 2.0, 3.0],
            [0.0, 0.0, 3.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
        ROCK,
    );
    let right = mesh(
        vec![
            [0.0, 2.0, 0.0],
            [0.0, 4.0, 0.0],
            [0.0, 4.0, 3.0],
            [0.0, 2.0, 3.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
        ROCK,
    );
    let floor = mesh(
        vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 4.0, 0.0],
            [0.0, 4.0, 0.0],
        ],
        vec![0, 2, 1, 0, 3, 2],
        GROUND,
    );
    let area = area(shape(0.5), &[&left, &right, &floor], Mat4::IDENTITY);
    assert!(area.shapes(&left) && !area.shapes(&floor));
    let a = area.shaped(&left, Mat4::IDENTITY).mesh;
    let b = area.shaped(&right, Mat4::IDENTITY).mesh;
    // The corners cut from the shared edge (y = 2), where they ended up.
    // The wall faces +X, so only X moves.
    let edge = |shaped: &MeshIr| -> Vec<[i32; 3]> {
        let mut v: Vec<[i32; 3]> = shaped
            .positions
            .iter()
            .filter(|p| (p[1] - 2.0).abs() < 1e-4)
            .map(|p| weld(*p))
            .collect();
        v.sort();
        v.dedup();
        v
    };
    assert!(!edge(&a).is_empty());
    assert_eq!(edge(&a), edge(&b));
    // Only the pile of soil stands out, no farther than SOIL_OUT_M and no
    // higher than its tallest; the foot stays at the floor's height.
    for p in a.positions.iter().chain(&b.positions) {
        assert!(p[0] <= SOIL_OUT_M + 1e-4, "{p:?} stands out too far");
        if p[2] > 1.6 * SOIL_HEIGHT_M {
            assert!(p[0] <= 1e-5, "{p:?} moved out above the soil");
        }
    }
    assert!(
        a.positions.iter().any(|p| p[2] < 0.3 && p[0] > 0.05),
        "no soil at the foot"
    );
    assert!(
        a.positions.iter().any(|p| p[0] < -0.05),
        "the wall did not move"
    );
}

#[test]
fn the_soil_does_not_come_up_through_a_sloping_floor() {
    // The wall goes 1 m below a floor that falls away from it, 20 cm over
    // its first metre.
    let w = mesh(
        vec![
            [0.0, 0.0, -1.0],
            [0.0, 4.0, -1.0],
            [0.0, 4.0, 3.0],
            [0.0, 0.0, 3.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
        ROCK,
    );
    let floor = mesh(
        vec![
            [0.0, -1.0, 0.0],
            [3.0, -1.0, -0.6],
            [3.0, 5.0, -0.6],
            [0.0, 5.0, 0.0],
        ],
        vec![0, 2, 1, 0, 3, 2],
        GROUND,
    );
    let shaped = area(shape(1.0), &[&w, &floor], Mat4::IDENTITY)
        .shaped(&w, Mat4::IDENTITY)
        .mesh;
    // Only corners that stood above the floor (z >= 0 at the wall) are
    // pushed out. A corner pushed out x metres sank SOIL_SINK * x, so it
    // stood at z + SOIL_SINK * x.
    for p in &shaped.positions {
        if p[0] > 1e-4 {
            assert!(
                p[2] + SOIL_SINK * p[0] >= -1e-4,
                "{p:?} came out from under the floor"
            );
        }
    }
}

#[test]
fn a_wall_through_the_floor_stays_on_it() {
    // The wall goes from 1 m below the floor to 3 m above it, and shares
    // no corner with the floor.
    let w = mesh(
        vec![
            [0.0, 0.0, -1.0],
            [0.0, 4.0, -1.0],
            [0.0, 4.0, 3.0],
            [0.0, 0.0, 3.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
        ROCK,
    );
    let floor = mesh(
        vec![
            [-2.0, -1.0, 0.0],
            [3.0, -1.0, 0.0],
            [3.0, 5.0, 0.0],
            [-2.0, 5.0, 0.0],
        ],
        vec![0, 2, 1, 0, 3, 2],
        GROUND,
    );
    let shaped = area(shape(1.0), &[&w, &floor], Mat4::IDENTITY).shaped(&w, Mat4::IDENTITY);
    // Near the floor line the rock has not moved in: the soil stands there.
    for p in &shaped.mesh.positions {
        if p[2].abs() < 0.05 {
            assert!(p[0] > -0.02, "{p:?} left the floor's edge");
        }
    }
    assert!(
        shaped.mesh.positions.iter().any(|p| p[0] < -0.1),
        "the wall did not move"
    );
    // The foot is in the soil, and 2 m up is clear of it.
    for (p, c) in shaped.mesh.positions.iter().zip(&shaped.contact) {
        if p[2].abs() < 1e-3 {
            assert!(*c < 0.05, "{p:?} {c}");
        }
        if p[2] > 2.0 {
            assert!((c - 1.0).abs() < 1e-6, "{p:?} {c}");
        }
    }
}

/// Walls that meet a floor of several faces at their corners, a ledge of
/// another texture, and a sky far larger than the area.
fn test_area() -> Vec<MeshIr> {
    let wall = mesh(
        vec![
            [0.0, 0.0, -0.5],
            [0.0, 3.0, 0.0],
            [0.0, 6.0, 0.0],
            [0.0, 6.0, 4.0],
            [0.0, 3.0, 4.5],
            [0.0, 0.0, 4.0],
        ],
        vec![0, 1, 4, 0, 4, 5, 1, 2, 3, 1, 3, 4],
        ROCK,
    );
    let side = mesh(
        vec![
            [0.0, 6.0, 0.0],
            [3.0, 8.0, 0.2],
            [3.0, 8.0, 4.0],
            [0.0, 6.0, 4.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
        ROCK,
    );
    let floor = mesh(
        vec![
            [0.0, 0.0, -0.5],
            [0.0, 3.0, 0.0],
            [0.0, 6.0, 0.0],
            [3.0, 8.0, 0.2],
            [4.0, 0.0, -0.3],
            [4.0, 3.0, 0.1],
            [5.0, 7.0, 0.0],
        ],
        vec![0, 4, 1, 1, 4, 5, 1, 5, 2, 2, 5, 6, 2, 6, 3],
        GROUND,
    );
    let ledge = mesh(
        vec![
            [0.0, 1.0, 2.0],
            [0.6, 1.0, 2.0],
            [0.6, 2.0, 2.0],
            [0.0, 2.0, 2.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
        "dxn_metal",
    );
    let sky = mesh(
        vec![
            [-500.0, -500.0, 60.0],
            [500.0, -500.0, 60.0],
            [0.0, 500.0, 60.0],
            [0.0, 0.0, -400.0],
        ],
        vec![0, 1, 2, 0, 3, 1, 1, 3, 2],
        "dxn_sky",
    );
    vec![wall, side, floor, ledge, sky]
}

#[test]
fn the_fast_shaping_matches_the_first_bit_for_bit() {
    let parts = test_area();
    let placements = [
        Mat4::IDENTITY,
        Mat4::from_rotation_translation(
            Quat::from_rotation_z(0.7),
            Vec3::new(113.25, -96.5, -11.0),
        ),
    ];
    for to_game in placements {
        for depth in [0.5, 1.0] {
            let fast = area(shape(depth), &parts.iter().collect::<Vec<_>>(), to_game);
            let old_shape = reference::Shape {
                depth,
                size: 3.0,
                layer: 0.9,
                step: 0.2,
            };
            let old = reference::AreaShape::build(
                old_shape,
                &[ROCK.into()],
                &[GROUND.into()],
                parts
                    .iter()
                    .map(|part| reference::RoomMesh { part, to_game }),
            );
            for part in parts
                .iter()
                .filter(|part| part.texture.as_deref() == Some(ROCK))
            {
                let new = fast.shaped(part, to_game);
                let was = old.shaped(part, to_game);
                let was_contact: Vec<u32> = old
                    .contact_tangents(&was, to_game)
                    .iter()
                    .map(|t| t[3].to_bits())
                    .collect();
                let bits3 =
                    |v: &[[f32; 3]]| v.iter().map(|p| p.map(f32::to_bits)).collect::<Vec<_>>();
                let bits2 =
                    |v: &[[f32; 2]]| v.iter().map(|p| p.map(f32::to_bits)).collect::<Vec<_>>();
                assert_eq!(
                    bits3(&new.mesh.positions),
                    bits3(&was.positions),
                    "positions, depth {depth}"
                );
                assert_eq!(
                    bits3(&new.mesh.normals),
                    bits3(&was.normals),
                    "normals, depth {depth}"
                );
                assert_eq!(bits2(&new.mesh.uv1), bits2(&was.uv1));
                assert_eq!(new.mesh.indices, was.indices);
                assert_eq!(
                    new.contact.iter().map(|c| c.to_bits()).collect::<Vec<_>>(),
                    was_contact,
                    "contact"
                );
                let kept: Vec<u32> = fast
                    .contacts(part, to_game)
                    .iter()
                    .map(|c| c.to_bits())
                    .collect();
                let was_kept: Vec<u32> = old
                    .contact_tangents(part, to_game)
                    .iter()
                    .map(|t| t[3].to_bits())
                    .collect();
                assert_eq!(kept, was_kept, "contact of the unshaped mesh");
                assert!(
                    new.mesh
                        .positions
                        .iter()
                        .zip(&part.positions)
                        .any(|(a, b)| a != b)
                );
            }
            assert_eq!(fast.searches_outside(), 0);
        }
    }
}

fn key_of(depth: f32, parts: &[MeshIr]) -> AreaKey {
    AreaKey::of(
        shape(depth),
        &[ROCK.into()],
        &[GROUND.into()],
        parts.iter().map(|part| RoomMesh {
            part,
            to_game: Mat4::IDENTITY,
        }),
    )
}

#[test]
fn a_bake_reads_back_as_it_was_written() {
    let parts = test_area();
    let key = key_of(1.0, &parts);
    let shaped = area(
        shape(1.0),
        &parts.iter().collect::<Vec<_>>(),
        Mat4::IDENTITY,
    )
    .shaped(&parts[0], Mat4::IDENTITY);
    let mesh = RoomMesh {
        part: &parts[0],
        to_game: Mat4::IDENTITY,
    };
    let entry = Entry {
        room: "402dxna".into(),
        mesh: 3,
        positions: shaped.mesh.positions.clone(),
        normals: shaped.mesh.normals.clone(),
        uv1: shaped.mesh.uv1.clone(),
        uv2: shaped.mesh.uv2.clone(),
        indices: shaped.mesh.indices.clone(),
        contact: shaped.contact.clone(),
        kept_contact: vec![0.25; parts[0].positions.len()],
    };
    let bake = Bake {
        key,
        took_ms: 1234,
        corners: entry.positions.len() as u64,
        entries: [(mesh_key(&key, &mesh), entry)].into_iter().collect(),
        code: None,
    };
    let read = Bake::decode(&bake.encode()).expect("the bake reads back");
    assert!(read.key == key);
    assert_eq!(
        (read.took_ms, read.corners),
        (1234, shaped.mesh.positions.len() as u64)
    );
    let back = &read.entries[&mesh_key(&key, &mesh)];
    assert_eq!(back.room, "402dxna");
    assert_eq!(back.mesh, 3);
    assert_eq!(back.positions, shaped.mesh.positions);
    assert_eq!(back.normals, shaped.mesh.normals);
    assert_eq!(back.indices, shaped.mesh.indices);
    assert_eq!(back.contact, shaped.contact);
    assert!(Bake::decode(b"KJKWALL1 cut short").is_err());
    assert!(Bake::decode(b"not a bake").is_err());
}

#[test]
fn a_bake_knows_what_it_was_made_from() {
    let parts = test_area();
    let key = key_of(1.0, &parts);
    assert!(
        key == key_of(1.0, &parts),
        "the key holds from one run to the next"
    );
    assert!(
        key.numbers != key_of(0.9, &parts).numbers,
        "a shape number changes the key"
    );
    let mut moved = parts.clone();
    moved[2].positions[0][2] += 0.01;
    let other = key_of(1.0, &moved);
    assert!(
        other.rooms != key.rooms && other.numbers == key.numbers,
        "a moved floor corner changes the rooms' key"
    );
    let renamed = AreaKey::of(
        shape(1.0),
        &[ROCK.into()],
        &["dxn_mud".into()],
        parts.iter().map(|part| RoomMesh {
            part,
            to_game: Mat4::IDENTITY,
        }),
    );
    assert!(
        renamed.textures != key.textures,
        "another floor texture changes the key"
    );
    let at = |to_game| {
        mesh_key(
            &key,
            &RoomMesh {
                part: &parts[0],
                to_game,
            },
        )
    };
    assert_ne!(
        at(Mat4::IDENTITY),
        at(Mat4::from_translation(Vec3::X * 0.001)),
        "a mesh placed elsewhere is another mesh"
    );
    assert_ne!(
        mesh_key(
            &key,
            &RoomMesh {
                part: &parts[0],
                to_game: Mat4::IDENTITY
            }
        ),
        mesh_key(
            &other,
            &RoomMesh {
                part: &parts[0],
                to_game: Mat4::IDENTITY
            }
        )
    );
}
