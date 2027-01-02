//! The door that closes a doorway while the cell behind it cannot be drawn.
//!
//! The scene of the other cell may still be loading, or its pipelines are
//! not compiled yet. A computer with little video memory draws one scene
//! alone. The opening then has a door of two halves in front of it, in the
//! style of the rooms of ships (`ship_rooms::door_leaf`). They slide aside
//! when the cell can be drawn.
//!
//! Somebody who comes through a doorway finds it open behind them, because
//! that cell was on the screen a moment ago.

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;

use kjk_game::doorway_cut::Opening;
use kjk_game::doorways::{DrawnOpen, SeenDoorway, SeenDoorways};
use kjk_game::fx_model::Spawning;
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::model_spawn::{Batch, SpawnModels};
use kjk_game::scene::{ActiveScenes, FlyCamera, RenderCell, RenderOrigin};
use kjk_game::video_memory::{self, Pressure};
use kjk_game::viewer::LoadedScene;

use super::ready::Ready;
use crate::render_hub::ModelSpawning;
use crate::warmup::DoorwayPairs;

/// The two halves slide for so long, in seconds.
const SLIDES_S: f32 = 0.7;

/// The door opens this long after the scene behind it came, also when some
/// pipelines are still not compiled. What is missing then appears later.
const PATIENCE: Duration = Duration::from_secs(10);

/// While video memory is short, the door stays open for a camera that is
/// nearer to it than this, in metres.
const STAYS_FOR_M: f32 = 3.0;

/// A half of a door, and everything below it.
#[derive(Component)]
pub(super) struct Leaf;

/// The door in one doorway.
struct Door {
    /// How far it is open, from 0 to 1.
    open: f32,
    /// For how long the scene behind it is there.
    waited: Duration,
    /// The two halves, which are there while the door is not wholly open.
    leaves: Option<[Entity; 2]>,
}

/// The doors in the doorways of the shown cell, by the numbers of the
/// portals.
#[derive(Resource, Default)]
pub(super) struct Doors {
    doors: BTreeMap<u32, Door>,
    shown: Option<RenderCell>,
}

impl Doors {
    /// Whether anybody can look through the doorway with the number `portal`.
    pub fn is_open(&self, portal: u32) -> bool {
        self.doors.get(&portal).is_some_and(|door| door.open > 0.0)
    }
}

/// Tells the rest of the game which doors are open in the picture.
pub(super) fn tell(doors: Res<Doors>, mut drawn: ResMut<DrawnOpen>) {
    let open = doors.doors.keys().filter(|portal| doors.is_open(**portal));
    drawn.set_if_neq(DrawnOpen(open.copied().collect()));
}

/// Opens and shuts the doors.
#[allow(clippy::too_many_arguments)]
pub(super) fn slide(
    (doorways, scenes): (Res<SeenDoorways>, Option<Res<ActiveScenes>>),
    (ready, pairs): (Res<Ready>, Res<DoorwayPairs>),
    time: Res<Time<Real>>,
    mut doors: ResMut<Doors>,
    origin: Option<Res<RenderOrigin>>,
    cameras: Query<&Transform, With<FlyCamera>>,
    (mut models, mut hazes): (ModelSpawning, ResMut<Assets<HeatHazeMaterial>>),
    mut commands: Commands,
) {
    let Some(scenes) = scenes else {
        return;
    };
    let shown = scenes.primary_cell();
    let doors = &mut *doors;
    let before = std::mem::replace(&mut doors.shown, shown);
    if doorways.0.is_empty() && doors.doors.is_empty() {
        return;
    }
    let came_from = before.filter(|_| before != shown);
    for (portal, door) in &mut doors.doors {
        // A door belongs to the cell in which it was made.
        if came_from.is_some() || doorways.get(*portal).is_none() {
            take_away(door, &mut commands);
        }
    }
    (doors.doors).retain(|portal, _| doorways.get(*portal).is_some());
    let eye = cameras.single().ok().map(|camera| camera.translation);
    for doorway in &doorways.0 {
        let scene = scenes.hidden_of(doorway.cell);
        let is_ready = scene.is_some_and(|scene| ready.is_ready(scene, &pairs));
        let is_left = scene.is_some() && scene == came_from;
        let door = doors.doors.entry(doorway.portal).or_insert_with(|| Door {
            open: f32::from(u8::from(is_ready)),
            waited: Duration::ZERO,
            leaves: None,
        });
        if is_left {
            door.open = 1.0;
        }
        let opening = Opening::of(doorway, origin.as_deref());
        let is_near = eye.is_some_and(|eye| eye.distance(opening.middle()) < STAYS_FOR_M);
        let is_short = video_memory::pressure() != Pressure::Normal && !is_near;
        if scene.is_none() {
            // There is nothing behind it any more.
            (door.open, door.waited) = (0.0, Duration::ZERO);
        } else {
            door.waited += time.delta();
            let may_open = door.open > 0.0 || is_ready || door.waited >= PATIENCE;
            let step = time.delta_secs() / SLIDES_S;
            let step = if may_open && !is_short { step } else { -step };
            door.open = (door.open + step).clamp(0.0, 1.0);
        }
        if door.open >= 1.0 {
            take_away(door, &mut commands);
            continue;
        }
        if door.leaves.is_none()
            && let Some(scene) = scenes.primary()
        {
            let leaves = make(doorway, scene, (&mut models, &mut hazes), &mut commands);
            door.leaves = Some(leaves);
        }
        let to_world = Transform::from_matrix(Mat4::from(opening.from_world.inverse()));
        for (nth, leaf) in door.leaves.into_iter().flatten().enumerate() {
            // The other half is turned round. The side of a half stays at the
            // side of the opening, so that nothing of it sticks out there.
            let turn = Quat::from_rotation_z(std::f32::consts::PI * nth as f32);
            let slid = Transform::from_translation(turn * Vec3::Y * doorway.half.x * door.open)
                .with_rotation(turn)
                .with_scale(Vec3::new(1.0, (1.0 - door.open).max(0.001), 1.0));
            commands.entity(leaf).try_insert(to_world * slid);
        }
    }
}

fn take_away(door: &mut Door, commands: &mut Commands) {
    for leaf in door.leaves.take().into_iter().flatten() {
        commands.entity(leaf).try_despawn();
    }
}

/// Makes the two halves of the door in `doorway` for the shown `scene`.
fn make(
    doorway: &SeenDoorway,
    scene: &LoadedScene,
    (models, hazes): (&mut ModelSpawning, &mut Assets<HeatHazeMaterial>),
    commands: &mut Commands,
) -> [Entity; 2] {
    let (ir, textures) = kjk_game::ship_rooms::door_leaf(doorway.half);
    let model = kjk_game::fx_model::Model::still(ir);
    [0, 1].map(|seed| {
        let root = (commands.spawn((Leaf, Transform::default(), Visibility::default()))).id();
        let mut spawning = Spawning {
            spawner: models.spawner((&textures, None), scene.area_light(), Batch::default()),
            hazes: &mut *hazes,
            textures: &textures,
            lit: scene.lit,
            root,
            seed,
            commands: &mut *commands,
        };
        spawning.spawn(model.copy(), false);
        root
    })
}
