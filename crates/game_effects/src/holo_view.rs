//! KOTOR 2's holograms: a creature whose template sets `Hologram`
//! (`CreatureView::hologram`; the recorded logs' officers on Peragus) is
//! drawn as TSL's executable draws one. Its meshes are hidden and each is
//! drawn in its place by the hologram pass, through the executable's
//! filter texture `holotex` (`glow_shell::Glow::hologram`). KOTOR 1's
//! templates have no such field.

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::module::ObjectKind;
use sim::{Kind, SimId};

use crate::glow_shell::{Glow, GlowMaterial, SceneMeshes};
use game_render::material::OdysseyMaterial;
use kjk_game::cast::BodyRoots;
use kjk_game::made::Made;
use kjk_game::scene::SceneContent;
use kjk_game::sim_host::PresentedSnapshot;

/// Draws the holograms in play.
pub struct HoloViewPlugin;

impl Plugin for HoloViewPlugin {
    fn build(&self, app: &mut App) {
        kjk_game::teardown::add(app, kjk_game::teardown::Step::PlayEffects, |world| {
            if let Some(mut holograms) = world.get_resource_mut::<Holograms>() {
                *holograms = Default::default();
            }
        });
        // A hologram's look once its meshes stand, as a mine's dome is tinted
        // and a stealthed character's look is drawn (`play_view`).
        app.init_resource::<Holograms>().add_systems(
            PostUpdate,
            draw.run_if(resource_exists::<kjk_game::play_view::View>)
                .after(kjk_game::play_view::Drawn)
                .after(kjk_game::dismemberment::Severed),
        );
    }
}

/// The look on each hologram drawn, by character.
#[derive(Resource, Default)]
pub struct Holograms {
    by: BTreeMap<SimId, Glow>,
}

impl Holograms {
    /// How many characters it draws as holograms, and how many of their
    /// meshes it covers.
    pub fn counts(&self) -> (usize, usize) {
        (self.by.len(), self.by.values().map(Glow::shells).sum())
    }
}

/// The characters of `snapshot` drawn as holograms: those of the module's
/// creatures whose view (`views`) is a hologram's.
pub fn holograms(snapshot: &sim::Snapshot, views: &[kjk_game::viewer::CreatureView]) -> Vec<SimId> {
    snapshot
        .entities
        .iter()
        .filter(|entity| match entity.kind {
            Kind::Object(ObjectKind::Creature, index) => views
                .iter()
                .any(|view| view.object == index && view.hologram),
            _ => false,
        })
        .map(|entity| entity.id)
        .collect()
}

/// Each frame: the hologram look on the holograms drawn, and on what they
/// put on since (a head hung later); none on those gone.
#[allow(clippy::too_many_arguments)]
fn draw(
    presented: Res<PresentedSnapshot>,
    scene: Option<Res<SceneContent>>,
    roots: Res<BodyRoots>,
    made: Res<Made>,
    (children, meshes): (Query<&Children>, SceneMeshes),
    (mesh_assets, shapes): (
        Res<Assets<Mesh>>,
        Option<Res<game_render::mesh_shapes::Shapes>>,
    ),
    (odyssey, mut materials): (Res<Assets<OdysseyMaterial>>, ResMut<Assets<GlowMaterial>>),
    mut drawn: ResMut<Holograms>,
    mut commands: Commands,
) {
    let views = scene
        .as_ref()
        .map_or(&[][..], |scene| &scene.0.creature_views[..]);
    let wanted = holograms(presented.0.current(), views);
    drawn.by.retain(|id, glow| {
        let kept = wanted.contains(id) && roots.0.contains_key(id);
        if !kept {
            glow.remove(&mut commands);
        }
        kept
    });
    let Some(filter) = &made.hologram_filter else {
        return;
    };
    for id in wanted {
        let Some(&root) = roots.0.get(&id) else {
            continue;
        };
        let glow = drawn
            .by
            .entry(id)
            .or_insert_with(|| Glow::hologram(filter.clone()));
        glow.cover(
            root,
            (&children, &meshes, &mesh_assets, shapes.as_deref()),
            (&odyssey, &mut materials),
            &mut commands,
        );
    }
}
