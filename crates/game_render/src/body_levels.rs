//! The detail levels of a dressed body, chosen by the distance.
//!
//! A body that `kjk_game::remade` dressed has up to three models: the full
//! one and two smaller ones. All of them hang on the same nodes, so one
//! skeleton moves them. The spawner spawns the meshes of all the models that
//! the setting for the character detail allows, and shows one model at a
//! time. `choose` picks the model by how large a pixel of the picture is at
//! the place of the body. A smaller model is shown only where its faults are
//! smaller than about half a pixel, so the change is not seen.
//!
//! A body that a blade cuts goes back to its full model and keeps it
//! (`BodyLevels::keep_largest`).

use std::sync::{Arc, OnceLock};

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::remade::{Layer, Remade};
use kjk_game::viewer::Placed;

/// How large a pixel is at the body, in metres, where each smaller model
/// takes over from the one before it. At a height of 1080 pixels and a field
/// of view of 55 degrees, the first change is at about 6 metres and the
/// second one at about 25 metres.
const TAKES_OVER: [f32; 2] = [0.0055, 0.024];

/// The larger model comes back when the pixel is this much smaller than where
/// the smaller model took over. A body that stands at the limit then does not
/// change with every frame.
const COMES_BACK: f32 = 0.87;

/// The middle of a body over its feet, in metres.
const MIDDLE: f32 = 1.0;

/// The height of the picture while the camera has none yet, in pixels.
const USUAL_HEIGHT: f32 = 1080.0;

pub struct BodyLevelsPlugin;

impl Plugin for BodyLevelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            choose
                .before(VisibilitySystems::VisibilityPropagate)
                .before(kjk_game::loose_parts::Draped),
        )
        .add_systems(PostUpdate, tell.after(VisibilitySystems::CheckVisibility));
    }
}

/// On the root of a dressed body: the meshes of its models.
#[derive(Component)]
pub struct BodyLevels {
    /// The mesh entities of each model, the largest one first, with the
    /// number of each mesh in its model.
    models: Vec<Vec<(usize, Entity)>>,
    shown: usize,
    /// The body, and which of its models is the largest one here.
    body: Arc<Remade>,
    first: usize,
}

impl BodyLevels {
    pub(crate) fn new(
        (body, first): (Arc<Remade>, usize),
        models: Vec<Vec<(usize, Entity)>>,
    ) -> Self {
        Self {
            models,
            shown: 0,
            body,
            first,
        }
    }

    pub fn body(&self) -> &Arc<Remade> {
        &self.body
    }

    /// Whether the full model of the body is shown.
    pub fn is_full(&self) -> bool {
        self.first + self.shown == 0
    }

    /// What the mesh `entity` of the largest model is.
    pub fn layer(&self, entity: Entity) -> Option<Layer<'_>> {
        let (mesh, _) = (self.models.first()?.iter()).find(|(_, own)| *own == entity)?;
        Some(self.body.layer(self.first, *mesh))
    }

    /// Shows the largest model from now on. Returns the meshes of the
    /// smaller ones, which the caller has to remove.
    pub fn keep_largest(&mut self, commands: &mut Commands) -> Vec<Entity> {
        if self.shown != 0 {
            self.shown = 0;
            for (_, mesh) in &self.models[0] {
                commands.entity(*mesh).insert(Visibility::Inherited);
            }
        }
        let smaller = self.models.split_off(1);
        smaller
            .into_iter()
            .flatten()
            .map(|(_, mesh)| mesh)
            .collect()
    }
}

/// The dressed body of `placed` and the number of its model there. The models
/// after that one are smaller. None for any other model.
pub(crate) fn smaller(placed: &Placed) -> Option<(Arc<Remade>, usize)> {
    let body = kjk_game::remade::of(&placed.ir.name)?;
    let own = (body.levels.iter()).position(|level| level.ir.name == placed.ir.name)?;
    Some((body, own))
}

/// The model `ir` at the place of `placed`.
pub(crate) fn beside(placed: &Placed, ir: asset_odyssey::model::ModelIr) -> Placed {
    Placed {
        ir,
        offset: placed.offset,
        facing: placed.facing,
        is_static: placed.is_static,
        attach: placed.attach,
        hook: placed.hook,
        hook_local: placed.hook_local,
        clip: None,
        envmap: placed.envmap.clone(),
        room_glow: placed.room_glow,
    }
}

/// The model that `KJK_BODY_LEVEL` asks for: 0 for the full one, 1 or 2 for
/// a smaller one. Pictures of the same moment then show what a change of the
/// model changes.
fn forced() -> Option<usize> {
    static FORCED: OnceLock<Option<usize>> = OnceLock::new();
    *FORCED.get_or_init(|| std::env::var("KJK_BODY_LEVEL").ok()?.parse().ok())
}

/// The number of the model to show where a pixel is `pixel` metres large,
/// while the model `shown` of `count` models is shown.
pub fn level_for(pixel: f32, shown: usize, count: usize) -> usize {
    level_past(&TAKES_OVER, pixel, shown, count)
}

/// `level_for` with the pixel sizes `limits`, at which each smaller model
/// takes over.
pub(crate) fn level_past(limits: &[f32], pixel: f32, shown: usize, count: usize) -> usize {
    let level = (limits.iter().enumerate())
        .take_while(|&(number, &limit)| {
            let limit = match number < shown {
                true => limit * COMES_BACK,
                false => limit,
            };
            pixel > limit
        })
        .count();
    level.min(count.saturating_sub(1))
}

/// Where each camera of the scene is, and how large a pixel of its picture is
/// at a distance of 1 metre.
pub(crate) fn views(
    cameras: &Query<(&GlobalTransform, &Projection, &Camera), SceneCamera>,
) -> Vec<(Vec3, f32)> {
    (cameras.iter())
        .filter(|(_, _, camera)| camera.is_active)
        .filter_map(|(at, projection, camera)| {
            let Projection::Perspective(lens) = projection else {
                return None;
            };
            let height = camera
                .physical_target_size()
                .map_or(USUAL_HEIGHT, |size| size.y.max(1) as f32);
            Some((at.translation(), 2.0 * (lens.fov / 2.0).tan() / height))
        })
        .collect()
}

/// Shows each dressed body with the model that fits its distance.
fn choose(
    cameras: Query<(&GlobalTransform, &Projection, &Camera), SceneCamera>,
    mut bodies: Query<(&GlobalTransform, &mut BodyLevels)>,
    mut meshes: Query<&mut Visibility>,
) {
    let views = views(&cameras);
    if views.is_empty() {
        return;
    }
    for (at, mut body) in &mut bodies {
        let middle = at.translation() + Vec3::Y * MIDDLE;
        let pixel = (views.iter())
            .map(|(eye, pixel)| eye.distance(middle) * pixel)
            .fold(f32::INFINITY, f32::min);
        let count = body.models.len();
        let level = match forced() {
            Some(level) => level.min(count - 1),
            None => level_for(pixel, body.shown, count),
        };
        if level == body.shown {
            continue;
        }
        for (number, model) in body.models.iter().enumerate() {
            let wanted = match number == level {
                true => Visibility::Inherited,
                false => Visibility::Hidden,
            };
            for &(_, mesh) in model {
                if let Ok(mut visibility) = meshes.get_mut(mesh) {
                    visibility.set_if_neq(wanted);
                }
            }
        }
        body.shown = level;
    }
}

/// The fact `dressed` of a dump: the distance and the detail level of each
/// dressed body, the nearest one first, and whether a camera sees it.
fn tell(
    cameras: Query<(&GlobalTransform, &Projection, &Camera), SceneCamera>,
    bodies: Query<(&GlobalTransform, &BodyLevels)>,
    seen: Query<&ViewVisibility>,
    mut facts: ResMut<console::DumpFacts>,
) {
    if !facts.wanted() {
        return;
    }
    let views = views(&cameras);
    let mut told: Vec<(f32, serde_json::Value)> = (bodies.iter())
        .map(|(at, body)| {
            let middle = at.translation() + Vec3::Y * MIDDLE;
            let metres = (views.iter())
                .map(|(eye, _)| eye.distance(middle))
                .fold(f32::INFINITY, f32::min);
            let is_seen = (body.models.get(body.shown).into_iter().flatten())
                .any(|&(_, mesh)| seen.get(mesh).is_ok_and(|seen| seen.get()));
            let fact = serde_json::json!({
                "body": body.body.levels[body.first].ir.name,
                "metres": metres,
                "level": body.first + body.shown,
                "seen": is_seen,
            });
            (metres, fact)
        })
        .collect();
    told.sort_by(|a, b| a.0.total_cmp(&b.0));
    let told = told.into_iter().map(|(_, fact)| fact).collect();
    facts.0.insert("dressed".into(), told);
}

/// Checks of the choice between the detail levels.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    /// The size of a pixel at a distance of 1 metre, for a picture with a
    /// height of 1080 pixels and a field of view of 55 degrees.
    const PIXEL: f32 = 2.0 * 0.520_567 / 1080.0;
    let walk = |metres: &[f32]| -> Vec<usize> {
        let mut shown = 0;
        (metres.iter())
            .map(|metres| {
                shown = level_for(metres * PIXEL, shown, 3);
                shown
            })
            .collect()
    };
    let away = walk(&[1.0, 5.0, 6.0, 20.0, 24.0, 26.0, 200.0]);
    let back = walk(&[200.0, 23.0, 21.0, 5.4, 4.8, 1.0]);
    let jump = walk(&[2.0, 100.0, 2.0]);
    let two = [level_for(1.0, 0, 2), level_for(1.0, 0, 1)];
    vec![
        (
            "body_levels_follow_the_size_of_a_pixel",
            check(
                away == [0, 0, 1, 1, 1, 2, 2] && jump == [0, 2, 0],
                format!("away {away:?}, a jump and back {jump:?}"),
            ),
        ),
        (
            "body_levels_come_back_later_than_they_went",
            check(back == [2, 2, 1, 1, 0, 0], format!("back {back:?}")),
        ),
        (
            "body_levels_stop_at_the_smallest_model",
            check(
                two == [1, 0],
                format!("with two models and with one {two:?}"),
            ),
        ),
    ]
}
