//! What the game knows of the grass's meshes, which the grass system
//! (`kjk_game_grass`) draws: the two vertex attributes of their layout,
//! which the warm-up rebuilds from a remembered pair, and the room each
//! patch belongs to, which the room culling reads (`entity_cull`).

use bevy::mesh::{MeshVertexAttribute, VertexFormat};
use bevy::prelude::*;

/// Each vertex's share of the sway: 0 at the bottom edge, 1 at the top.
pub const SWAY: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassSway", 988_540_917, VertexFormat::Float32);
/// The cluster's point, the same on its four vertices: what its fade, sway
/// and drawing at all go by.
pub const BASE: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassBase", 988_540_918, VertexFormat::Float32x3);

/// A room's grass mesh: the room's index in `LoadedScene::rooms`.
#[derive(Component)]
pub struct GrassOf(pub usize);
