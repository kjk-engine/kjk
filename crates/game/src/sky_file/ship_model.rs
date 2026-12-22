//! A mod's own ships for the lanes (`ships/<name>.glb`): the nose is +Y, up is
//! +Z, and one unit is a metre at `size = 1`. A mesh whose extras have
//! `far = true` belongs to the lighter version that is drawn when the ship is
//! small in the picture.

use crate::model_glb::{GlbMesh, read_glb};

/// The most triangles of one ship, both versions together.
const MOST_TRIANGLES: usize = 60_000;

#[derive(Clone, Debug, Default)]
pub struct ShipModel {
    pub near: Vec<GlbMesh>,
    pub far: Vec<GlbMesh>,
}

/// The texture that a mesh's material names (`texture|lightmap`).
pub fn texture(mesh: &GlbMesh) -> String {
    let name = mesh.material.split('|').next().unwrap_or("");
    name.trim().to_ascii_lowercase()
}

impl ShipModel {
    pub fn read(bytes: &[u8]) -> Result<ShipModel, String> {
        let meshes = read_glb(bytes)?;
        for mesh in &meshes {
            let corners = mesh.positions.len();
            if mesh.normals.len() != corners || mesh.uv1.len() != corners {
                return Err(format!("the mesh {} has no normals or no UVs", mesh.name));
            }
            if (mesh.indices.iter()).any(|index| *index as usize >= corners) {
                return Err(format!(
                    "the mesh {} names a corner it does not have",
                    mesh.name
                ));
            }
            if (mesh.positions.iter().flatten()).any(|part| !part.is_finite()) {
                return Err(format!(
                    "the mesh {} has a corner that is not a number",
                    mesh.name
                ));
            }
            if texture(mesh).is_empty() {
                return Err(format!("the mesh {} has no texture", mesh.name));
            }
        }
        let triangles: usize = meshes.iter().map(|mesh| mesh.indices.len() / 3).sum();
        if triangles > MOST_TRIANGLES {
            return Err(format!(
                "{triangles} triangles, and {MOST_TRIANGLES} is the most"
            ));
        }
        let (far, near): (Vec<_>, Vec<_>) =
            (meshes.into_iter()).partition(|mesh| mesh.extras["far"].as_bool() == Some(true));
        if near.is_empty() {
            return Err("there is no mesh without `far`".into());
        }
        Ok(ShipModel { near, far })
    }

    /// The textures that it names.
    pub fn textures(&self) -> impl Iterator<Item = String> {
        self.near.iter().chain(&self.far).map(texture)
    }
}
