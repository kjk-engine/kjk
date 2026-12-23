//! The glows that script effects put on characters and objects
//! (`script_fx::LiveGlow`), drawn over their meshes as the executable draws
//! them (`glow_shell::Glow`).

use std::collections::BTreeMap;

use bevy::prelude::*;

use crate::glow_shell::{Glow, GlowMaterial, SceneMeshes};
use game_render::material::OdysseyMaterial;
use kjk_game::script_fx::{GlowLook, GlowsPlaced, ScriptFx};
use kjk_game::sim_host::PresentedSnapshot;

/// Draws the script effects' glows in play.
pub struct ScriptGlowViewPlugin;

impl Plugin for ScriptGlowViewPlugin {
    fn build(&self, app: &mut App) {
        // Once the script effects have placed their glows, before the
        // glows' shells are placed with the meshes they cover.
        app.add_systems(
            PostUpdate,
            draw.run_if(resource_exists::<ScriptFx>)
                .run_if(resource_exists::<PresentedSnapshot>)
                .after(GlowsPlaced)
                .before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

/// Makes each new glow, covers its object's meshes with its shells and plays
/// its texture; takes off the shells of a glow the script effects dropped.
#[allow(clippy::too_many_arguments)]
fn draw(
    mut view: ResMut<ScriptFx>,
    mut drawn: Local<BTreeMap<u64, Glow>>,
    (children, meshes): (Query<&Children>, SceneMeshes),
    (mesh_assets, shapes): (
        Res<Assets<Mesh>>,
        Option<Res<game_render::mesh_shapes::Shapes>>,
    ),
    (odyssey, mut materials): (Res<Assets<OdysseyMaterial>>, ResMut<Assets<GlowMaterial>>),
    mut commands: Commands,
) {
    // A new session's glows count their ids from the start again.
    if view.is_added() {
        drawn.clear();
    }
    let glows = view.glows_mut();
    drawn.retain(|id, glow| {
        let kept = glows.iter().any(|live| live.id == *id);
        if !kept {
            glow.remove(&mut commands);
        }
        kept
    });
    for live in glows {
        let glow = drawn.entry(live.id).or_insert_with(|| match &live.look {
            GlowLook::Distortion => Glow::distortion(&mut materials),
            GlowLook::Texture(blending, frames) => {
                Glow::blended(*blending, frames.clone(), &mut materials)
            }
        });
        if let Some(root) = live.root {
            glow.cover(
                root,
                (&children, &meshes, &mesh_assets, shapes.as_deref()),
                (&odyssey, &mut materials),
                &mut commands,
            );
            glow.play(live.seconds, &mut materials);
        }
        live.shells = glow.shells();
    }
}
