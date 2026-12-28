//! Shows a split bake's light for the light the area has now
//! (`kjk_game::split_light`). When a sun, the sky's light, the lamps or the
//! clouds have changed by more than nobody sees, the sets are added up again
//! beside the game. The new lightmaps then go to the graphics card over
//! several frames. The light of the vertices and the light probes follow in
//! the frame of the last one.

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::light_probes::ProbesSwapped;
use kjk_game::scene::{ActiveScenes, CellSceneEntry};
use kjk_game::sky_now::{SkyNow, SkySet};
use kjk_game::split_light::{Share, still_shows};
use kjk_game::viewer::NewLight;

/// The most bytes of lightmaps that go to the graphics card in one frame,
/// but for a single larger one.
const BYTES_A_FRAME: usize = 32 << 20;

/// What of the shown area's split light is shown and what is on its way.
#[derive(Resource, Default)]
struct Shown {
    /// The scene it is about (`PrimaryScene::rev`).
    scene: Option<u64>,
    shares: Vec<Share>,
    coming: Option<(Vec<Share>, Coming)>,
}

enum Coming {
    Made(Task<NewLight>),
    /// The new light, and its lightmaps that are not shown yet.
    Uploading(Box<NewLight>, Vec<String>),
}

pub struct SplitLightPlugin;

impl Plugin for SplitLightPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shown>().add_systems(
            Update,
            (follow, show)
                .chain()
                .after(SkySet)
                .after(kjk_game::scene::SceneSpawn),
        );
    }
}

/// Starts to add the light up again when it no longer stands for the light the
/// area has now.
fn follow(
    primary: kjk_game::scene::PrimaryScene,
    sky: Option<Res<SkyNow>>,
    mut shown: ResMut<Shown>,
) {
    let scene = primary.get().and_then(|scene| {
        Some((
            scene.sky.parts.as_ref()?,
            scene.relight.as_ref()?,
            &scene.sky,
        ))
    });
    let (Some((parts, relight, loaded)), Some(sky)) = (scene, sky) else {
        if shown.scene.is_some() {
            *shown = Shown::default();
        }
        return;
    };
    if shown.scene != Some(primary.rev()) {
        // The light was added up for the area's own sky as it loaded.
        let first = SkyNow::of(loaded).baked_light();
        *shown = Shown {
            scene: Some(primary.rev()),
            shares: first.map(|light| parts.shares(&light)).unwrap_or(Vec::new()),
            coming: None,
        };
    }
    let Some(light) = sky.baked_light().filter(|_| shown.coming.is_none()) else {
        return;
    };
    let shares = parts.shares(&light);
    if still_shows(&shown.shares, &shares) {
        return;
    }
    let relight = std::sync::Arc::clone(relight);
    let task = AsyncComputeTaskPool::get().spawn(async move { relight.made(&light) });
    shown.coming = Some((shares, Coming::Made(task)));
}

/// Puts new light in place of the shown one.
fn show(world: &mut World) {
    let Some((shares, coming)) = world.resource_mut::<Shown>().coming.take() else {
        return;
    };
    let (new, mut left) = match coming {
        Coming::Made(mut task) => match block_on(poll_once(&mut task)) {
            Some(new) => {
                let names = new.lightmaps.keys().cloned().collect();
                (Box::new(new), names)
            }
            None => {
                world.resource_mut::<Shown>().coming = Some((shares, Coming::Made(task)));
                return;
            }
        },
        Coming::Uploading(new, left) => (new, left),
    };
    world.resource_scope(|world, mut images: Mut<Assets<Image>>| {
        let Some(shown) = world.resource::<ActiveScenes>().primary() else {
            return;
        };
        let mut bytes = 0;
        while let Some(texture) = left.last().and_then(|name| new.lightmaps.get(name)) {
            bytes += texture.mips.iter().map(Vec::len).sum::<usize>();
            if bytes > BYTES_A_FRAME && bytes > texture.mips.iter().map(Vec::len).sum() {
                break;
            }
            if let Some(name) = left.pop() {
                shown.images.replace(&name, texture, &mut images);
            }
        }
    });
    if !left.is_empty() {
        world.resource_mut::<Shown>().coming = Some((shares, Coming::Uploading(new, left)));
        return;
    }
    crate::bake_swap::put_new_light(world, &new);
    let NewLight {
        probes, placeables, ..
    } = *new;
    let mut scenes = world.resource_mut::<ActiveScenes>();
    // No system spawns the scene again for its new probes.
    let entry = scenes.bypass_change_detection().primary_entry_mut();
    if let Some(shown) = entry.and_then(CellSceneEntry::scene_mut) {
        let relit = shown.probes.relit(&shown.rooms, probes, placeables);
        shown.probes = std::sync::Arc::new(relit);
        world.resource_mut::<ProbesSwapped>().0 += 1;
    }
    world.resource_mut::<Shown>().shares = shares;
}
