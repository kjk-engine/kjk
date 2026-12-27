//! What the crew of a ship sees while it jumps.
//!
//! Streaks of light fly past the ship from its bow to its stern. They become longer in the
//! first seconds of the jump and shorter in the last seconds. They are drawn around the ship,
//! or around the room inside of it when the character stands there.

use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use kjk_game::fx_model::Spawning;
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::hud_api::{DrawnCrafts, OwnView, SceneSwap};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::model_spawn::{Batch, ModelsParam, RenderHub};
use kjk_game::scene::{PrimaryScene, RenderOrigin, SceneEntity, game_to_bevy, to_bevy_exact};
use kjk_game::space_view::{self, Jumping};

use crate::shots::Look;

/// How many streaks there are.
const STREAKS: u32 = 140;

/// The colour of the streaks. Their middle is white.
const LIGHT: [f32; 3] = [0.45, 0.62, 1.0];

/// How far in front of the ship a streak begins and how far behind it one ends, in metres.
const REACH_M: f32 = 700.0;

/// How fast the streaks fly past the ship, in metres per second.
const SPEED: f32 = 1_100.0;

/// The length of a streak in the middle of the jump, in metres.
const LENGTH_M: f32 = 160.0;

/// The distance of the streaks from the hull of the ship, in metres.
const AWAY_M: [f32; 2] = [12.0, 170.0];

/// A streak is this wide for each metre between it and the camera.
const WIDE: f32 = 0.0012;

/// How long the streaks need to grow at the start of the jump, in seconds.
const GROW_S: f32 = 3.0;

/// How long before the end of the jump they begin to shrink, in seconds.
const SHRINK_S: f32 = 1.5;

/// The angle between two streaks that follow each other, as a share of the circle. Streaks
/// with this angle never form a pattern.
const NEXT_ANGLE: f32 = 0.618_034;

/// The same for how far along its way a streak is.
const NEXT_PLACE: f32 = 0.754_878;

/// The same for its distance from the ship.
const NEXT_AWAY: f32 = 0.569_84;

/// The streaks that are drawn.
#[derive(Resource, Default)]
pub struct Streaks {
    /// The scene that the models belong to.
    generation: u32,
    /// What the models hang from. It has the axes of the game.
    space: Option<Entity>,
    look: Option<Look>,
    /// How far the streaks have flown, in metres.
    flown: f32,
    seed: u32,
}

/// How long the streaks are now, from 0 to 1.
fn grown(jumping: &Jumping) -> f32 {
    let seconds = |from: u64, to: u64| to.saturating_sub(from) as f32 / 1_000.0;
    let begun = seconds(jumping.jump.since_ms, jumping.now_ms) / GROW_S;
    let left = seconds(jumping.now_ms, jumping.jump.until_ms) / SHRINK_S;
    begun.min(left).clamp(0.0, 1.0)
}

/// Where the streak `nth` is from the middle of the ship, whose bow points along x. `hull` is
/// the distance of the hull from the middle.
fn place(nth: u32, flown: f32, hull: f32) -> Vec3 {
    let share = |step: f32| (nth as f32 * step).fract();
    let (sin, cos) = (share(NEXT_ANGLE) * std::f32::consts::TAU).sin_cos();
    // The square root spreads them evenly over the circle.
    let away = hull + AWAY_M[0] + (AWAY_M[1] - AWAY_M[0]) * share(NEXT_AWAY).sqrt();
    let along = (share(NEXT_PLACE) * 2.0 * REACH_M - flown).rem_euclid(2.0 * REACH_M);
    Vec3::new(along - REACH_M, cos * away, sin * away)
}

/// Draws the streaks while the ship of the player's character jumps.
#[allow(clippy::too_many_arguments)]
pub fn draw<H: RenderHub>(
    mut streaks: ResMut<Streaks>,
    (own, crafts): (Res<OwnView>, Res<DrawnCrafts>),
    (swap, time): (Res<SceneSwap>, Res<Time>),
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
    let streaks = &mut *streaks;
    if swap.generation != streaks.generation
        || (streaks.space).is_some_and(|space| !transforms.contains(space))
    {
        let last = std::mem::take(streaks);
        streaks.generation = swap.generation;
        for entity in (last.look.iter().flat_map(Look::roots)).chain(last.space) {
            // A scene that went took its models with it.
            commands.entity(entity).try_despawn();
        }
    }
    let jumping = space_view::jumping(&own, &swap.level);
    let ship = jumping.as_ref().and_then(|jumping| {
        if jumping.is_inside {
            return Some((Vec3::ZERO, Quat::IDENTITY));
        }
        let craft = crafts.0.get(&jumping.ship)?;
        let at = to_bevy_exact(craft.exact, origin.as_deref());
        Some((game_to_bevy().inverse() * at, craft.rot))
    });
    let mut places = Vec::new();
    if let Some((jumping, (middle, rot))) = jumping.as_ref().zip(ship) {
        streaks.flown = (streaks.flown + SPEED * time.delta_secs()) % (2.0 * REACH_M);
        let eye = cameras.iter().next().map(GlobalTransform::translation);
        let eye = eye.map_or(middle, |eye| game_to_bevy().inverse() * eye);
        let vehicle = swap.level.vehicles().vehicle(jumping.class);
        let hull = vehicle.map_or(0.0, |vehicle| {
            let (low, high) = vehicle.bounds;
            (low[1].abs().max(high[1])).hypot(low[2].abs().max(high[2]))
        });
        let length = LENGTH_M * grown(jumping);
        if length > 1.0 {
            places.extend((0..STREAKS).map(|nth| {
                let at = middle + rot * place(nth, streaks.flown, hull);
                let wide = at.distance(eye) * WIDE;
                Transform::from_translation(at)
                    .with_rotation(rot)
                    .with_scale(Vec3::new(length, wide, wide))
            }));
        }
    }
    if places.is_empty() && streaks.look.is_none() {
        return;
    }
    let Some(scene) = primary.get() else {
        return;
    };
    let root = *streaks.space.get_or_insert_with(|| {
        let axes = Transform::from_rotation(game_to_bevy());
        commands
            .spawn((axes, Visibility::default(), SceneEntity))
            .id()
    });
    let look = (streaks.look).get_or_insert_with(|| Look::new(LIGHT, [1.0, 1.0]));
    let missing = look.streak.show(&places, &mut transforms);
    let textures = &look.textures;
    for _ in 0..missing {
        streaks.seed = streaks.seed.wrapping_add(1);
        let models = <H::Models as ModelsParam>::models(&mut models);
        let mut spawning = Spawning {
            spawner: models.spawner((textures, None), scene.area_light(), Batch::default()),
            hazes: &mut hazes,
            textures,
            lit: scene.lit,
            root,
            seed: streaks.seed,
            commands: &mut commands,
        };
        let copy = spawning.spawn(look.streak.model.copy(), true);
        look.streak.made.push(copy);
    }
}
