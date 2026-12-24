//! The detail levels of a weapon, chosen by its size on the screen.
//!
//! A remade weapon has up to three models (`kjk_game::weapon_levels`). The
//! spawner spawns the meshes of all of them on the nodes of the full model,
//! and `choose` shows one model at a time, in the same way as `body_levels`
//! does for dressed bodies. The blades, the muzzle, the place in the hand and
//! the place on the belt belong to the full model and to its nodes, so a
//! change of the level cannot move them.
//!
//! A weapon without smaller models gets no `WeaponLevels`, and nothing here
//! touches it.

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::live_env::{self, Cached};
use kjk_game::viewer::Placed;

/// How large a pixel is at the weapon, in metres, where each smaller model
/// takes over from the one before it. At a height of 1080 pixels and a field
/// of view of 55 degrees, the first change is at about 2.8 metres and the
/// second one at about 8 metres.
const TAKES_OVER: [f32; 2] = [0.0027, 0.0078];

pub struct WeaponLevelsPlugin;

impl Plugin for WeaponLevelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            choose.before(VisibilitySystems::VisibilityPropagate),
        );
    }
}

/// On the root of a weapon with smaller models: the meshes of its models.
#[derive(Component)]
pub struct WeaponLevels {
    /// The mesh entities of each model, the largest one first.
    models: Vec<Vec<Entity>>,
    shown: usize,
    /// The ball around the full model in the space of its root.
    middle: Vec3,
    reach: f32,
}

impl WeaponLevels {
    pub(crate) fn new(placed: &Placed, models: Vec<Vec<Entity>>) -> Self {
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for mesh in &placed.ir.meshes {
            let world = kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            for point in &mesh.positions {
                let at = world.transform_point3(Vec3::from_array(*point));
                (low, high) = (low.min(at), high.max(at));
            }
        }
        let empty = low.x > high.x;
        Self {
            models,
            shown: 0,
            middle: if empty {
                Vec3::ZERO
            } else {
                (low + high) / 2.0
            },
            reach: if empty { 0.0 } else { low.distance(high) / 2.0 },
        }
    }

    /// The number of the model that is shown, 0 for the full one.
    pub fn shown(&self) -> usize {
        self.shown
    }
}

/// The smaller models of the weapon `placed`, on its nodes. Empty for any
/// other model.
pub(crate) fn smaller(placed: &Placed) -> Vec<Placed> {
    let Some(smaller) = kjk_game::weapon_levels::of(&placed.ir) else {
        return Vec::new();
    };
    (smaller.iter())
        .map(|ir| crate::body_levels::beside(placed, ir.clone()))
        .collect()
}

/// The model that `KJK_WEAPON_LEVEL` asks for: 0 for the full one, 1 or 2 for
/// a smaller one. Pictures of the same moment then show what a change of the
/// model changes. The perf server can change it while the game runs.
fn forced() -> Option<usize> {
    static FORCED: Cached<Option<usize>> = Cached::new();
    FORCED.get(|| live_env::var("KJK_WEAPON_LEVEL")?.parse().ok())
}

/// The number of the model to show for a weapon that is `distance` metres
/// from the camera at its nearest point, where a pixel is `pixel` metres large
/// at a distance of 1 metre.
fn level_for((distance, pixel): (f32, f32), shown: usize, count: usize) -> usize {
    crate::body_levels::level_past(&TAKES_OVER, distance.max(0.0) * pixel, shown, count)
}

/// Shows each weapon with the model that fits its size on the screen.
fn choose(
    cameras: Query<(&GlobalTransform, &Projection, &Camera), SceneCamera>,
    mut weapons: Query<(&GlobalTransform, &mut WeaponLevels)>,
    mut meshes: Query<&mut Visibility>,
) {
    if weapons.is_empty() {
        return;
    }
    let views = crate::body_levels::views(&cameras);
    if views.is_empty() {
        return;
    }
    for (at, mut weapon) in &mut weapons {
        let count = weapon.models.len();
        let middle = at.transform_point(weapon.middle);
        let reach = weapon.reach * at.scale().max_element();
        // The camera that needs the largest model decides.
        let level = forced().map_or_else(
            || {
                (views.iter())
                    .map(|&(eye, pixel)| {
                        level_for((eye.distance(middle) - reach, pixel), weapon.shown, count)
                    })
                    .min()
                    .unwrap_or(0)
            },
            |level| level.min(count - 1),
        );
        if level == weapon.shown {
            continue;
        }
        for (number, model) in weapon.models.iter().enumerate() {
            let wanted = match number == level {
                true => Visibility::Inherited,
                false => Visibility::Hidden,
            };
            for &mesh in model {
                if let Ok(mut visibility) = meshes.get_mut(mesh) {
                    visibility.set_if_neq(wanted);
                }
            }
        }
        weapon.shown = level;
    }
}

/// Checks of the choice between the detail levels of a weapon.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    /// The size of a pixel at a distance of 1 metre, for a picture with a
    /// height of 1080 pixels and a field of view of 55 degrees, and for the
    /// same picture through a scope with a field of view of 15 degrees.
    const PIXEL: f32 = 2.0 * 0.520_567 / 1080.0;
    const SCOPE: f32 = 2.0 * 0.131_652 / 1080.0;
    let walk = |pixel: f32, metres: &[f32]| -> Vec<usize> {
        let mut shown = 0;
        (metres.iter())
            .map(|&metres| {
                shown = level_for((metres, pixel), shown, 3);
                shown
            })
            .collect()
    };
    let away = walk(PIXEL, &[-0.4, 0.5, 2.5, 3.0, 7.5, 8.5, 60.0]);
    let back = walk(PIXEL, &[60.0, 7.5, 6.5, 2.6, 2.3, 0.0]);
    let scope = walk(SCOPE, &[2.5, 10.0, 12.0, 30.0, 34.0]);
    let alone = level_for((100.0, PIXEL), 0, 1);
    let mut checks = vec![
        (
            "weapon_levels_follow_the_size_on_the_screen",
            check(
                away == [0, 0, 0, 1, 1, 2, 2] && scope == [0, 0, 1, 1, 2],
                format!("away {away:?}, through a scope {scope:?}"),
            ),
        ),
        (
            "weapon_levels_come_back_later_than_they_went",
            check(back == [2, 2, 1, 1, 0, 0], format!("back {back:?}")),
        ),
        (
            "a_weapon_with_one_model_keeps_it",
            check(alone == 0, format!("level {alone}")),
        ),
    ];
    checks.extend(kjk_game::weapon_levels::probes());
    checks
}
