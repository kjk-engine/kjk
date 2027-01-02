//! The tow lines of ships.
//!
//! A line is a thin streak of light from the part on the ship to the middle of what the ship tows.
//! The hull of the other one hides the end of it.

use bevy::ecs::system::StaticSystemParam;
use bevy::math::DVec3;
use bevy::prelude::*;
use kjk_game::fx_model::Spawning;
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::hud_api::{DrawnCrafts, PresentedSnapshot, SceneSwap};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::model_spawn::{Batch, ModelsParam, RenderHub};
use kjk_game::scene::{PrimaryScene, RenderOrigin, SceneEntity, game_to_bevy, to_bevy_exact};
use sim::craft::CraftState;
use vehicle_api::VehicleCatalog;

use crate::shots::Look;

/// The colour of a line. Its middle is white.
const LIGHT: [f32; 3] = [0.35, 0.85, 0.75];

/// How wide a line is, in metres, and at least for each metre between it and the camera.
const WIDE_M: f32 = 0.05;
const LEAST_WIDE: f32 = 0.0009;

/// What is drawn of the lines.
#[derive(Resource, Default)]
pub struct Lines {
    /// The scene that the models belong to.
    generation: u32,
    /// What the models hang from. It has the axes of the game, and its middle is the render
    /// origin.
    space: Option<Entity>,
    look: Option<Look>,
    seed: u32,
}

/// Where the tow line of a craft begins, in metres from its middle.
fn begins(craft: &CraftState, catalog: &VehicleCatalog) -> Option<Vec3> {
    let vehicle = catalog.vehicle(craft.body?.class)?;
    let has_line = |id| {
        let active = catalog.part(id).and_then(|part| part.active);
        active.is_some_and(|active| active.line.is_some())
    };
    let mut parts = craft.systems.as_ref()?.parts.iter();
    let own = parts.find(|fitted| has_line(fitted.part))?;
    let mut places = vehicle.hardpoints.iter();
    let place = places.find(|place| place.id == own.hardpoint)?;
    Some(Vec3::from_array(place.record.at))
}

/// The streak from `from` to `to`, as thick as somebody at `eye` sees it well.
fn streak(from: Vec3, to: Vec3, eye: Vec3) -> Transform {
    let way = to - from;
    let middle = from + way / 2.0;
    let near = eye.clamp(from.min(to), from.max(to));
    let wide = (near.distance(eye) * LEAST_WIDE).max(WIDE_M);
    Transform::from_translation(middle)
        .with_rotation(Quat::from_rotation_arc(Vec3::X, way.normalize_or(Vec3::X)))
        .with_scale(Vec3::new(way.length(), wide, wide))
}

/// Draws the lines of this frame.
#[allow(clippy::too_many_arguments)]
pub fn draw<H: RenderHub>(
    mut lines: ResMut<Lines>,
    (presented, crafts, swap): (Res<PresentedSnapshot>, Res<DrawnCrafts>, Res<SceneSwap>),
    primary: PrimaryScene,
    (cameras, origin): (
        Query<&GlobalTransform, SceneCamera>,
        Option<Res<RenderOrigin>>,
    ),
    mut transforms: Query<(&mut Transform, &mut Visibility)>,
    mut models: StaticSystemParam<H::Models>,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
) {
    let lines = &mut *lines;
    if swap.generation != lines.generation
        || (lines.space).is_some_and(|space| !transforms.contains(space))
    {
        let last = std::mem::take(lines);
        lines.generation = swap.generation;
        for entity in (last.look.iter().flat_map(Look::roots)).chain(last.space) {
            // A scene that went took its models with it.
            commands.entity(entity).try_despawn();
        }
    }
    let catalog = swap.level.vehicles();
    let local = |at: DVec3| game_to_bevy().inverse() * to_bevy_exact(at, origin.as_deref());
    let eye = cameras.iter().next().map(GlobalTransform::translation);
    let eye = eye.map_or(Vec3::ZERO, |eye| game_to_bevy().inverse() * eye);
    let places: Vec<Transform> = (presented.0.current().crafts.iter())
        .filter_map(|(id, craft)| {
            let tow = craft.tow?;
            let (ship, other) = (crafts.0.get(id)?, crafts.0.get(&tow.craft)?);
            let from = begins(craft, catalog).unwrap_or(Vec3::ZERO);
            let from = ship.exact + (ship.rot * from).as_dvec3();
            Some(streak(local(from), local(other.exact), eye))
        })
        .collect();
    if places.is_empty() && lines.look.is_none() {
        return;
    }
    let Some(scene) = primary.get() else {
        return;
    };
    let root = *lines.space.get_or_insert_with(|| {
        let axes = Transform::from_rotation(game_to_bevy());
        commands
            .spawn((axes, Visibility::default(), SceneEntity))
            .id()
    });
    let look = (lines.look).get_or_insert_with(|| Look::new(LIGHT, [1.0, 1.0]));
    let missing = look.streak.show(&places, &mut transforms);
    let textures = &look.textures;
    for _ in 0..missing {
        lines.seed = lines.seed.wrapping_add(1);
        let models = <H::Models as ModelsParam>::models(&mut models);
        let mut spawning = Spawning {
            spawner: models.spawner((textures, None), scene.area_light(), Batch::default()),
            hazes: &mut hazes,
            textures,
            lit: scene.lit,
            root,
            seed: lines.seed,
            commands: &mut commands,
        };
        let copy = spawning.spawn(look.streak.model.copy(), true);
        look.streak.made.push(copy);
    }
}
