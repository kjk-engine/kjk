//! The main material's answers to what the views ask of a material
//! (`view_material::ViewMaterial`).

use bevy::prelude::*;

use crate::material::OdysseyMaterial;
use kjk_game::lights::{AreaLight, Lighting};
use kjk_game::surface::Surface;
use kjk_game::view_material::ViewMaterial;

impl ViewMaterial for OdysseyMaterial {
    fn overlay(tint: Vec4, texture: Option<Handle<Image>>) -> Self {
        let mut material = OdysseyMaterial::new(
            tint,
            texture,
            None,
            None,
            Surface::Blend,
            &Lighting {
                self_illum: [0.0; 3],
                ambient: [1.0; 3],
                diffuse: [1.0; 3],
                alpha: 1.0,
                is_static: false,
                is_room: true,
                room_flat: false,
                fogged: false,
            },
            &AreaLight::ambient([1.0; 3]),
        );
        material.set_on_top();
        material
    }

    fn tint(&self) -> Vec4 {
        self.params.tint
    }

    fn set_tint(&mut self, tint: Vec4) {
        self.params.tint = tint;
    }

    fn fadeable(&self) -> Self {
        // A lasting copy, so it takes the material's own look, also while
        // a creature made in play is drawn with a substitute (`substitute`).
        let mut faded = self.own_look();
        if faded.surface.is_opaque() {
            faded.surface = Surface::Blend;
        }
        faded
    }
}
