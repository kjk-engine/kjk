//! What the views ask of the material their meshes are drawn with. The
//! renderer's main material answers it (`game_render`'s
//! `view_materials`). A view's system that makes or changes a material is
//! generic over the material, and the renderer adds it with its own. The
//! view then changes the material in the same system and the same frame as
//! it would by naming the material itself.

use bevy::prelude::*;

/// The systems of `PostUpdate` that draw a mesh with another material than before, such as a faded
/// copy of its own one. The renderer cuts the meshes at a doorway into another cell after them.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct MaterialsSwapped;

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

/// What a view's plain function asks of the materials of its overlays
/// (`ViewMaterial::overlay`), through `&mut dyn`. `Overlays` answers it for
/// a view material.
pub trait OverlayLooks {
    /// Gives `entity` a flat material drawn over the world: `texture` (or
    /// white) multiplied by `tint` (`ViewMaterial::overlay`).
    fn overlay(&mut self, entity: &mut EntityCommands, tint: Vec4, texture: Option<Handle<Image>>);
    /// Sets the alpha of the tint of the materials of `entities`.
    fn fade(&mut self, entities: &[Entity], alpha: f32);
}

/// A view material's overlays: its assets, the materials the view's
/// entities are drawn with, and the materials added since it was made,
/// whose entities are not spawned yet.
pub struct Overlays<'a, 'w, 's, M: ViewMaterial> {
    materials: &'a mut Assets<M>,
    drawn: &'a Query<'w, 's, &'static MeshMaterial3d<M>>,
    added: Vec<(Entity, Handle<M>)>,
}

impl<'a, 'w, 's, M: ViewMaterial> Overlays<'a, 'w, 's, M> {
    pub fn new(
        materials: &'a mut Assets<M>,
        drawn: &'a Query<'w, 's, &'static MeshMaterial3d<M>>,
    ) -> Self {
        Overlays {
            materials,
            drawn,
            added: Vec::new(),
        }
    }
}

impl<M: ViewMaterial> OverlayLooks for Overlays<'_, '_, '_, M> {
    fn overlay(&mut self, entity: &mut EntityCommands, tint: Vec4, texture: Option<Handle<Image>>) {
        let material = self.materials.add(M::overlay(tint, texture));
        self.added.push((entity.id(), material.clone()));
        entity.insert(MeshMaterial3d(material));
    }

    fn fade(&mut self, entities: &[Entity], alpha: f32) {
        for entity in entities {
            let added = self.added.iter().find(|(added, _)| added == entity);
            let Some(handle) = added
                .map(|(_, handle)| handle.id())
                .or_else(|| self.drawn.get(*entity).ok().map(|drawn| drawn.0.id()))
            else {
                continue;
            };
            if let Some(mut material) = self.materials.get_mut(handle) {
                let mut tint = material.tint();
                tint.w = alpha;
                material.set_tint(tint);
            }
        }
    }
}
