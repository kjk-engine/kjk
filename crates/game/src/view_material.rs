//! What the views ask of the material their meshes are drawn with. The
//! renderer's main material answers it (`kjk_game_render`'s
//! `view_materials`). A view's system that makes or changes a material is
//! generic over the material, and the renderer adds it with its own. The
//! view then changes the material in the same system and the same frame as
//! it would by naming the material itself.

use bevy::prelude::*;

/// A material a view can make and change.
pub trait ViewMaterial: Material {
    /// A flat material drawn over the world: `texture` (or white)
    /// multiplied by `tint`, blended by its alpha, lit by nothing.
    fn overlay(tint: Vec4, texture: Option<Handle<Image>>) -> Self;

    /// The colour the material's texture is multiplied by.
    fn tint(&self) -> Vec4;

    /// Multiplies the material's texture by `tint` from now on.
    fn set_tint(&mut self, tint: Vec4);

    /// A copy of the material that its tint's alpha can fade: drawn
    /// blended if the material is opaque.
    fn fadeable(&self) -> Self;
}
