//! Quads gathered on the CPU into one mesh: an effect shader's sprites and
//! lines (`scene_fx`, `combat_fx`, `saber_marks`) and a GUI scene's emitter's
//! particles (`emitter_view`).

use asset_ja::fx;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

/// Quads being gathered for one shader's mesh.
#[derive(Default)]
pub(crate) struct Batch {
    pub(crate) positions: Vec<[f32; 3]>,
    pub(crate) uvs: Vec<[f32; 2]>,
    pub(crate) colours: Vec<[f32; 4]>,
}

impl Batch {
    pub(crate) fn quad(
        &mut self,
        corners: [(Vec3, [f32; 2]); 4],
        colour: [f32; 4],
        to_bevy: impl Fn(Vec3) -> Vec3,
    ) {
        for (p, uv) in corners {
            self.positions.push(to_bevy(p).to_array());
            self.uvs.push(uv);
            self.colours.push(colour);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// The texture coordinates from vertex `from` on moved to frame
    /// `frame` of a strip of `frames` (`FrameStrip`).
    pub(crate) fn show_frame(&mut self, from: usize, frame: u32, frames: u32) {
        let (frame, frames) = (frame as f32, frames.max(1) as f32);
        for uv in &mut self.uvs[from..] {
            uv[1] = (frame + uv[1].clamp(0.0, 1.0)) / frames;
        }
    }

    /// The quads as one mesh (a degenerate quad when there are none).
    pub(crate) fn into_mesh(self) -> Mesh {
        quads(self.positions, self.uvs, self.colours)
    }

    /// The vertices as triangles by `indices` (a degenerate quad when there
    /// are none).
    pub(crate) fn into_triangles(self, indices: Vec<u32>) -> Mesh {
        if indices.is_empty() {
            return quads(Vec::new(), Vec::new(), Vec::new());
        }
        triangles(self.positions, self.uvs, self.colours, indices)
    }

    /// A line's quad (`fx::Strip`): its two triangles share its start's far
    /// corner and its end's near one.
    pub(crate) fn strip(
        &mut self,
        [a, b, c, d]: fx::Strip,
        colour: [f32; 4],
        to_bevy: impl Fn(Vec3) -> Vec3,
    ) {
        self.quad([b, d, c, a], colour, to_bevy);
    }
}

/// Quads (fan order) with texture coordinates and colours; never empty,
/// since Bevy's mesh allocator logs errors for meshes that go empty.
fn quads(mut positions: Vec<[f32; 3]>, mut uvs: Vec<[f32; 2]>, mut colours: Vec<[f32; 4]>) -> Mesh {
    if positions.is_empty() {
        positions = vec![[0.0; 3]; 4];
        uvs = vec![[0.0; 2]; 4];
        colours = vec![[0.0; 4]; 4];
    }
    let indices: Vec<u32> = (0..(positions.len() / 4) as u32)
        .flat_map(|q| [0, 1, 2, 0, 2, 3].map(|i| q * 4 + i))
        .collect();
    triangles(positions, uvs, colours, indices)
}

fn triangles(
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
) -> Mesh {
    let normals = vec![[0.0, 0.0, 1.0]; positions.len()];
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}
