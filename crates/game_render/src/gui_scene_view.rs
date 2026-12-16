//! The screens' 3D views (`gui_scene`), as the rendering hub draws them: a
//! view's materials lit by its stage's lights rather than the area's.

use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use crate::material::OdysseyMaterial;
use kjk_game::gui_scene::ViewLights;

/// Lights the screens' 3D views.
pub struct GuiSceneViewPlugin;

impl Plugin for GuiSceneViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, light_views);
    }
}

/// Each lit view's materials given its lights rather than the area's. A
/// view's lights are made into a buffer the first time.
fn light_views(
    mut roots: Query<(Entity, &mut ViewLights)>,
    children: Query<&Children>,
    surfaces: Query<&MeshMaterial3d<OdysseyMaterial>>,
    (mut materials, mut buffers): (
        ResMut<Assets<OdysseyMaterial>>,
        ResMut<Assets<ShaderBuffer>>,
    ),
) {
    for (root, mut view) in &mut roots {
        let lights = match &view.buffer {
            Some(lights) => lights.clone(),
            None => {
                let lights = buffers.add(kjk_game::shader_data::buffer_of(&view.lights));
                view.buffer = Some(lights.clone());
                lights
            }
        };
        for entity in children.iter_descendants(root) {
            let Ok(handle) = surfaces.get(entity) else {
                continue;
            };
            let stale = materials
                .get(&handle.0)
                .is_some_and(|material| material.lights != lights);
            if stale && let Some(mut material) = materials.get_mut(&handle.0) {
                material.lights = lights.clone();
            }
        }
    }
}
