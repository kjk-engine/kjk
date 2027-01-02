//! The rocks of a belt as one mesh. Each rock is a small square. The shader puts it where the rock
//! is seen and turns it to the camera (`sky_bodies.wesl`).

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use kjk_game::space_sky::Belt;

/// The corners of a square.
const CORNERS: [[f32; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];

/// The mesh of `belt`. The place of a vertex is that of its rock in radii of the belt, along the
/// belt's own axes. The normal holds the size, the brightness and the warmth of the rock.
pub fn mesh(belt: &Belt) -> Mesh {
    let rocks = belt.rocks();
    let corners = || rocks.iter().flat_map(|rock| CORNERS.map(|at| (rock, at)));
    let places: Vec<[f32; 3]> = corners().map(|(rock, _)| rock.at.to_array()).collect();
    let looks: Vec<[f32; 3]> = corners()
        .map(|(rock, _)| [rock.size, rock.bright, rock.warm])
        .collect();
    let sides: Vec<[f32; 2]> = corners().map(|(_, at)| at).collect();
    let squares = 0..rocks.len() as u32;
    let faces = squares.flat_map(|nth| [0, 1, 2, 0, 2, 3].map(|corner| nth * 4 + corner));
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, places)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, looks)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, sides)
    .with_inserted_indices(Indices::U32(faces.collect()))
}
