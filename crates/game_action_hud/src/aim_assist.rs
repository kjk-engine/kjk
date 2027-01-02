//! Aim assist for a controller with a gun in hand, a held Force power under
//! way, or a melee weapon drawn for a fight.
//!
//! Aim assist helps a player who aims with a controller's right stick. It
//! never helps the mouse. It works at two tiers. A blaster is helped at the
//! hip's tier and, raised to its sights, at the ADS tier. A held Force power
//! (a channel: lightning, drain) is helped at the hip's tier, or at the ADS
//! tier, as a gun raised to its sights, if "Force Aim Assist Level" says so
//! (`FORCE_LEVEL`). The powers reach 15 metres, nearer the hip's range than
//! the sights', and the sights' snap would pull the camera as each starts. A melee weapon (a blade, a stun baton or the fists) drawn
//! for a fight is helped at the hip's tier. The page's "Aim assist applies
//! to" chooses any mix of the three (`APPLIES`): all three by
//! default. It has three parts, each tuned on the controller options' Aim
//! Assist Tuning page (`AimAssistTune`). Each tier has its own range, outer
//! cone, friction and rotational assist, on the page's Hip Fire and Aim Down Sights
//! pages (`Tier`).
//!
//! * Friction. While the reticle is near an enemy, the right stick turns the
//!   view slower, so the reticle stays on the enemy and does not overshoot
//!   it. The nearer the reticle is to the enemy, the slower it turns.
//! * Rotational assist. While the player pushes either stick, the view follows an
//!   enemy that moves across it (or that the player strafes past), and is
//!   drawn gently toward it. The following, like friction, is
//!   stronger the nearer the reticle is to the enemy.
//! * The sights' snap. As the player raises the gun to aim down its sights,
//!   the view is drawn toward an enemy close to the reticle for a moment.
//!
//! The view is never turned while both sticks rest. A player who pushes the
//! right stick hard away from the enemy turns away with no assist at all.
//!
//! Each frame, after the camera has moved, `scan` picks the enemy to help
//! with (`AimLock`). On the next frame `assist` changes the stick's turn as
//! play reads it (`sim_host::PlayerInput::read`). Every turn it adds is
//! worked out from the frame's time, so the assist is as strong at 30
//! frames a second as at 144.

use bevy::prelude::*;
use kjk_game::doorway_walls::Sights;
#[cfg(feature = "probes")]
use kjk_game::hud_api::{
    ADS_KEYS, APPLIES, DEFAULTS, FORCE_LEVEL, FRICTION, HEAD_BIAS, HIP_KEYS, HIP_RANGE, INNER_CONE,
    ON, OUTER_CONE, ROTATIONAL, SNAP_RANGE, SNAP_STRENGTH, TUNING_KEYS, Tier, in_preset,
    preset_named, preset_values,
};
use kjk_game::hud_api::{
    Actions, AimAssistApply, AimAssistTune, AimLock, AimLockTarget as Lock, Device, InHand,
    OwnSeat, PlayView as View, PresentedDoors, PresentedSnapshot, RenderOrigin, SceneCamera,
    SceneSwap, camera_turn, game_to_bevy, to_bevy_world, to_game_world, weapon_armed,
};

/// How long the hip's help takes to come in fully on an enemy once found
/// (seconds). It starts at nothing and eases in, so the moment the enemy
/// is found is not felt.
const ENGAGE_SECONDS: f32 = 0.4;

/// How far the right stick must be pushed (0 to 1) for a push away from the
/// enemy to switch rotational assist and friction off.
const OVERRIDE_PUSH: f32 = 0.5;

/// A push counts as away from the enemy when the cosine of the angle
/// between it and the way to the enemy is below this (about 100 degrees
/// apart or more).
const OVERRIDE_DOT: f32 = -0.17;

/// How fast rotational assist at full strength closes the gap to the point aimed at
/// (a share of the gap each second, as the rate of an exponential decay).
const PULL_RATE: f32 = 4.0;

/// The most a target may seem to move across the view in one frame and
/// still be followed (degrees). A larger jump is a new target or a camera
/// cut, not motion.
const MOST_DRIFT: f32 = 6.0;

/// The weights of the score that picks among enemies in the outer cone:
/// how close to the reticle first, how close to the player second.
const ANGLE_WEIGHT: f32 = 0.7;
const DISTANCE_WEIGHT: f32 = 0.3;

/// How far up its body an enemy's chest and head are, as a share of its
/// height.
const CHEST_SHARE: f32 = 0.62;
const HEAD_SHARE: f32 = 0.9;

/// How far round the middle of an enemy's head the reticle counts as on
/// the head (metres). With the reticle there, aim assist aims at the head
/// whatever the aim point setting says.
const HEAD_RADIUS: f32 = 0.15;

/// The stick's turn this frame with aim assist applied.
///
/// `stick` is the right stick's turn (degrees, to the right and down).
/// `push` is how far the right stick is pushed (0 to 1), and `walk` how
/// far the left stick is (0 to 1), both past the dead zone. `dt` is the
/// frame's time (seconds).
pub(crate) fn assist(
    stick: Vec2,
    push: f32,
    walk: f32,
    aim: &AimLock,
    tune: &AimAssistTune,
    dt: f32,
) -> Vec2 {
    let Some(lock) = aim.lock else {
        return stick;
    };
    let angle = lock.to.length();
    // A hard push away from the enemy: no assist at all.
    let away = push >= OVERRIDE_PUSH
        && stick != Vec2::ZERO
        && lock.to != Vec2::ZERO
        && stick.normalize().dot(lock.to.normalize()) < OVERRIDE_DOT;
    if away {
        return stick;
    }
    let mut turn = stick;
    // The tier in use: the sights' or the hip's. From the hip, friction and
    // rotational assist come in gradually on an enemy just found (`AimLock::engaged`).
    let tier = tune.tier(aim.raised);
    let strength = if aim.raised {
        1.0
    } else {
        aim.engaged.clamp(0.0, 1.0)
    };
    // Friction and rotational assist's following are graded by how close the reticle
    // is to the point: whole on it, less the further off it is, and none at
    // the edge of the outer cone, with no step on the way.
    let near = closeness(angle, tier.outer_cone);
    let friction = 1.0 - (1.0 - tier.friction) * strength * near;
    let rotation = tier.rotation * strength;
    turn *= friction;
    // Rotational assist and the snap only move the view while a stick is pushed,
    // and grow with how far it is pushed (`effort`): a stick resting just
    // past the dead zone barely moves them.
    let effort = effort(push.max(walk));
    if effort <= 0.0 {
        return turn;
    }
    let rotation = rotation * effort;
    if rotation > 0.0 && angle <= tier.outer_cone {
        turn += lock.drift * rotation * near;
        if angle > 0.0 {
            let left = pulled(angle, tier.outer_cone, PULL_RATE * rotation, dt);
            turn += lock.to * (1.0 - left / angle);
        }
    }
    // The snap draws the view only onto an enemy within its own range
    // (`SNAP_RANGE`), nearer than friction and rotational assist reach.
    if aim.snap_left > 0.0
        && tune.snap_seconds > 0.0
        && tune.snap_strength > 0.0
        && aim.raised
        && angle <= tune.inner_cone
        && lock.distance <= tune.snap_range
    {
        turn += lock.to * snap_share(tune, aim.snap_left, dt) * effort;
    }
    turn
}

/// How far a stick must be pushed, past the dead zone (0 to 1), for
/// rotational assist and the snap to work at full strength. Less pushed, they are
/// weaker, down to nothing with the stick at rest.
const FULL_EFFORT: f32 = 0.2;

/// How strongly rotational assist and the snap work with a stick pushed `push` of
/// the way past the dead zone: 0 at rest, rising on a smooth curve to 1 at
/// `FULL_EFFORT`. A stick that rests a little past the dead zone, as a worn
/// one can, would otherwise draw the view to an enemy with nobody aiming.
fn effort(push: f32) -> f32 {
    let share = (push / FULL_EFFORT).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// How close the reticle is to the point aimed at, `angle` degrees off it,
/// as a weight for friction and rotational assist's following: 1 on the point,
/// falling on a smooth curve, flat at both ends, to 0 at the edge of the
/// outer cone (`cone` degrees) and beyond it.
fn closeness(angle: f32, cone: f32) -> f32 {
    if cone <= 0.0 {
        return 0.0;
    }
    let out = (angle / cone).clamp(0.0, 1.0);
    1.0 - out * out * (3.0 - 2.0 * out)
}

/// The share of the way left to the enemy the sights' snap closes in a frame
/// of `dt` seconds, with `left` seconds of the snap still to go.
///
/// The snap closes the gap as an exponential decay whose rate fades in a
/// straight line to nothing over the snap's length (`snap_seconds`). Over
/// the whole snap, that decay's exponent adds up to the rate at the start
/// times half the length. The rate at the start is chosen so that an enemy
/// standing still is drawn `snap_strength` of the way, so the exponent is
/// `-ln(1 - snap_strength)`. A strength of 1 closes the whole gap in the
/// first frame.
fn snap_share(tune: &AimAssistTune, left: f32, dt: f32) -> f32 {
    if tune.snap_strength >= 1.0 {
        return 1.0;
    }
    let exponent = -(1.0 - tune.snap_strength).ln();
    let envelope = (left / tune.snap_seconds).clamp(0.0, 1.0);
    let rate = 2.0 * exponent / tune.snap_seconds * envelope;
    1.0 - (-rate * dt).exp()
}

/// The angle left to the point aimed at after `dt` seconds of rotational assist,
/// from `angle` degrees. Rotational assist closes the gap at `rate` times itself
/// each second, fading to nothing at the edge of the cone (`cone`
/// degrees): the angle `a` falls as `-rate * a * (1 - a / cone)`. This is
/// that fall's exact solution, so a second of it in many short frames ends
/// where it does in a few long ones.
fn pulled(angle: f32, cone: f32, rate: f32, dt: f32) -> f32 {
    if angle >= cone {
        return angle;
    }
    1.0 / ((1.0 / angle - 1.0 / cone) * (rate * dt).exp() + 1.0 / cone)
}

/// How far from its place in the newest tick `entity` is drawn this frame
/// (metres, the game's space), as play draws it (`View::drawn_origin`).
/// Nothing without the view, for a body not drawn, or for one drawn further
/// than `MOST_BLEND` metres away (put somewhere new, not walking).
fn lag(view: Option<&View>, entity: &sim::EntityState) -> Vec3 {
    let drawn = view.and_then(|view| view.drawn_origin(entity.id));
    match (drawn, entity.player.as_ref()) {
        (Some(drawn), Some(player)) => {
            let lag = (Vec3::from_array(drawn) - Vec3::from_array(player.origin)) * collision::UNIT;
            if lag.length() <= MOST_BLEND {
                lag
            } else {
                Vec3::ZERO
            }
        }
        _ => Vec3::ZERO,
    }
}

/// The furthest a body may be drawn from its newest place and still be
/// followed there (metres).
const MOST_BLEND: f32 = 2.0;

/// The pitch (down) and the yaw (to the left) of `d` (the game's space), in
/// degrees, as the view's angles are.
fn angles(d: Vec3) -> (f32, f32) {
    use collision::trig::atan2_deg;
    let flat = d.truncate().length();
    (atan2_deg(-d.z, flat), atan2_deg(d.y, d.x))
}

/// The things `scan` reads of play.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct Scene<'w, 's> {
    presented: Option<Res<'w, PresentedSnapshot>>,
    own: Option<Res<'w, OwnSeat>>,
    swap: Option<Res<'w, SceneSwap>>,
    doors: Option<Res<'w, PresentedDoors>>,
    actions: Option<Res<'w, Actions>>,
    tune: Option<Res<'w, AimAssistTune>>,
    view: Option<Res<'w, View>>,
    origin: Option<Res<'w, RenderOrigin>>,
    sights: Sights<'w>,
    cameras: Query<'w, 's, (&'static GlobalTransform, &'static Camera), SceneCamera>,
    time: Res<'w, Time>,
}

/// What `scan` keeps from frame to frame: the enemy found the frame before
/// and the angles of its point from the player, and whether the gun was
/// raised.
#[derive(Default)]
pub(crate) struct Kept {
    last: Option<(u32, (f32, f32))>,
    raised: bool,
    /// The enemy the hip's help is coming in on and how far, 0 to 1, before
    /// easing (`AimLock::engaged`).
    engaging: Option<(u32, f32)>,
}

/// Finds the enemy aim assist helps with (`AimLock`). It needs aim assist
/// on, a controller being played with, and a living character holding a
/// blaster. Each hostile creature within range and inside the outer cone
/// that the player can see is scored: how close to the reticle first, how
/// close to the player second. The lowest score wins.
pub(crate) fn scan(
    scene: Scene,
    mut aim: ResMut<AimLock>,
    session_gen: Option<Res<kjk_game::hud_api::SessionGen>>,
    (mut kept, mut seen_session): (Local<Kept>, Local<u64>),
) {
    let current_session = session_gen.as_deref().map_or(0, |g| g.0);
    if *seen_session != current_session {
        *seen_session = current_session;
        *kept = Kept::default();
    }
    let dt = scene.time.delta_secs();
    let tune = scene
        .tune
        .as_deref()
        .copied()
        .unwrap_or_else(AimAssistTune::default);
    let found = find(&scene, &tune, &mut kept, dt);
    match found {
        Some((lock, range, camera, raised)) => {
            // The gun raised just now: the sights' snap starts.
            if raised && !kept.raised {
                aim.snap_left = tune.snap_seconds;
            } else {
                aim.snap_left = (aim.snap_left - dt).max(0.0);
            }
            if !raised {
                aim.snap_left = 0.0;
            }
            // The hip's help comes in over `ENGAGE_SECONDS` on an enemy found,
            // and drains away as fast while none is, so an enemy lost for a
            // moment and found again does not start from nothing. A new enemy
            // starts from nothing.
            let step = dt / ENGAGE_SECONDS;
            kept.engaging = match (lock, kept.engaging) {
                (Some(lock), Some((index, share))) if index == lock.index => {
                    Some((index, (share + step).min(1.0)))
                }
                (Some(lock), _) => Some((lock.index, step.min(1.0))),
                (None, Some((index, share))) => {
                    Some((index, share - step)).filter(|(_, share)| *share > 0.0)
                }
                (None, None) => None,
            };
            let share = kept.engaging.map_or(0.0, |(_, share)| share);
            aim.engaged = share * share * (3.0 - 2.0 * share);
            kept.raised = raised;
            aim.lock = lock;
            aim.raised = raised;
            aim.range = range;
            aim.camera = Some(camera);
        }
        None => {
            *aim = AimLock::default();
            kept.last = None;
            kept.engaging = None;
            kept.raised = false;
        }
    }
}

/// What `scan` finds: the enemy (if any), the range used, the camera's
/// place and forward, and whether the gun is raised. `None` while aim
/// assist does not apply at all.
type Found = (Option<Lock>, f32, (Vec3, Vec3), bool);

fn find(scene: &Scene, tune: &AimAssistTune, kept: &mut Kept, dt: f32) -> Option<Found> {
    let actions = scene.actions.as_deref()?;
    if !tune.on || !matches!(actions.device, Device::Pad(_)) || dt <= 0.0 {
        return None;
    }
    let presented = scene.presented.as_deref()?;
    let seat = scene.own.as_deref()?.0;
    let swap = scene.swap.as_ref()?;
    let snapshot = presented.0.current();
    let level = &swap.level;
    let me = snapshot.standing(seat)?;
    // A held Force power under way (a channel: lightning, drain) is helped
    // whatever is in hand, at the tier "Force Aim Assist Level" names.
    let channelling = me
        .fighter
        .as_ref()
        .is_some_and(|fighter| fighter.force.channel.is_some());
    // Otherwise a blaster is helped at the hip and down its sights, and a
    // melee weapon (a blade, a stun baton or the fists) drawn for a fight
    // at the hip's tier: it is never raised. The Aim Assist Tuning page's
    // "Aim assist applies to" chooses which of the three are helped
    // (`AimAssistTune::helps`).
    let instances = sim::Instances::in_snapshot(level, snapshot);
    let blaster = InHand::of(snapshot, level, seat).blaster;
    let melee = !blaster
        && me.fighter.as_ref().is_some_and(|fighter| {
            fighter.alive() && weapon_armed(fighter, snapshot.time_ms as f64, false, true)
        });
    if !tune.helps(channelling, (blaster, melee)) {
        return None;
    }
    let player = me.player.as_ref()?;
    // The look that made the camera. The camera is built from the view as
    // drawn, blended between ticks, not the newest tick's: the newest
    // tick's command is moved by how far the drawn view is from that
    // tick's view. Taken from the newest tick alone, the aim was off by a
    // share of a tick's turn that changed every frame while the view
    // turned, and the help stuttered once a tick.
    let command = Vec2::new(
        sim::math::short_to_degrees(player.command_angles[0]),
        sim::math::short_to_degrees(player.command_angles[1]),
    );
    let shown = scene
        .view
        .as_deref()
        .and_then(View::drawn_view)
        .map_or(command, |drawn| {
            use sim::combat::mind::turn;
            command
                + Vec2::new(
                    turn(drawn[0], player.view[0]),
                    turn(drawn[1], player.view[1]),
                )
        });
    // The point the enemy's motion across the view is measured from: the
    // player's eyes, which stay put as the view turns (the crosshair swings
    // round with it).
    // Bodies are drawn between ticks, and the camera follows the drawn body.
    // Every place below is taken where it is drawn, so the aim and the
    // motion measured from it move as smoothly as the picture does, not in
    // steps once a tick.
    let my_lag = lag(scene.view.as_deref(), me);
    let head_of_player =
        Vec3::from_array(sim::combat::mind::eye(player)) * collision::UNIT + my_lag;
    let fighter = me.fighter.as_ref()?;
    // The ADS tier: a held Force power when "Force Aim Assist Level" is ADS
    // (by default it takes the hip's), or a blaster raised to its sights. A melee weapon always takes the hip's.
    let raised = (channelling && tune.force_ads) || (blaster && fighter.shooting.aim_share() > 0.0);
    let tier = tune.tier(raised);
    let range = tier.range;
    let (place, _) = scene.cameras.single().ok()?;
    let to_game = game_to_bevy().inverse();
    let origin_ref = scene.origin.as_deref();
    let camera = (
        to_game_world(place.translation(), origin_ref),
        to_game * *place.forward(),
    );
    let eye = Vec3::from_array(sim::combat::mind::crosshair(player)) * collision::UNIT + my_lag;
    let states = scene
        .doors
        .as_deref()
        .and_then(|doors| doors.of(&presented.0, swap));
    let head = head_of_player.to_array();
    let seeing = (scene.sights).of(snapshot, (level, states.as_deref()), head);
    let mut best: Option<(f32, Lock)> = None;
    for candidate in sim::target::candidates(level, snapshot, Some(me.id)) {
        if candidate.kind != sim::module::ObjectKind::Creature || candidate.ahead {
            continue;
        }
        let Some(entity) = sim::target::entity(snapshot, candidate.index) else {
            continue;
        };
        // The enemies lock-on takes (`lock_on::enemy`): never a companion.
        if !crate::lock_on::enemy(level, snapshot, &instances, entity, Some(me.id)) {
            continue;
        }
        let lag = lag(scene.view.as_deref(), entity);
        let chest = Vec3::from_array(candidate.up(CHEST_SHARE)) + lag;
        let head = Vec3::from_array(candidate.up(HEAD_SHARE)) + lag;
        let distance = eye.distance(chest);
        if distance > range {
            continue;
        }
        let Some(to_chest) = camera_turn(chest.to_array(), Some(eye), &scene.cameras, origin_ref)
        else {
            continue;
        };
        if to_chest.length() > tier.outer_cone {
            continue;
        }
        // The point aimed at: toward the head by the bias, or the head
        // itself when the reticle is already on it (the pull toward the
        // critical zone).
        let to_head =
            camera_turn(head.to_array(), Some(eye), &scene.cameras, origin_ref).unwrap_or(to_chest);
        let on_head = HEAD_RADIUS.atan2(eye.distance(head).max(0.1)).to_degrees();
        let biased = chest.lerp(head, tune.head_bias);
        let point = if raised {
            if to_head.length() <= on_head {
                head
            } else {
                biased
            }
        } else {
            // From the hip the point moves to the head gradually as the
            // reticle comes within twice the head's size of it, so it does
            // not jump there.
            let near = (2.0 - to_head.length() / on_head.max(0.01)).clamp(0.0, 1.0);
            biased.lerp(head, near * near * (3.0 - 2.0 * near))
        };
        let seen = |at: Vec3| {
            let (from, to, index) = (eye.to_array(), at.to_array(), candidate.index);
            seeing
                .elsewhere(from, to, index)
                .unwrap_or_else(|| sim::target::in_sight(level, states.as_deref(), from, to, index))
        };
        // Never through walls or solid cover.
        if !seen(point) && !seen(chest) {
            continue;
        }
        let to = if point == chest {
            to_chest
        } else if point == head {
            to_head
        } else {
            camera_turn(point.to_array(), Some(eye), &scene.cameras, origin_ref).unwrap_or(to_chest)
        };
        let score =
            ANGLE_WEIGHT * to.length() / tier.outer_cone + DISTANCE_WEIGHT * distance / range;
        let body = (candidate.height * 0.5).max(candidate.radius);
        let sticky = body
            .atan2(distance.max(0.1))
            .to_degrees()
            .max(tune.inner_cone);
        let lock = Lock {
            index: candidate.index,
            to,
            want: Vec2::new(shown.x + to.y, shown.y - to.x),
            drift: Vec2::ZERO,
            chest,
            sticky,
            point,
            eye,
            distance,
        };
        if best.as_ref().is_none_or(|(least, _)| score < *least) {
            best = Some((score, lock));
        }
    }
    let lock = best.map(|(_, mut lock)| {
        // The chest's angles from the player, the frame before's and now:
        // how far it moved across the view.
        let now = angles(lock.chest - head_of_player);
        if let Some((index, before)) = kept.last
            && index == lock.index
        {
            let drift = Vec2::new(
                -sim::combat::mind::turn(now.1, before.1),
                sim::combat::mind::turn(now.0, before.0),
            );
            if drift.length() <= MOST_DRIFT {
                lock.drift = drift;
            }
        }
        kept.last = Some((lock.index, now));
        lock
    });
    if lock.is_none() {
        kept.last = None;
    }
    Some((lock, range, camera, raised))
}

/// Draws what aim assist works with while its debug drawing is on: the
/// tier in use's outer cone (blue) out to its range, and down the sights the
/// snap's inner cone (yellow) as well,
/// the line of sight to the point aimed at (green), and the enemy's body
/// round that point (red).
pub(crate) fn draw(
    aim: Res<AimLock>,
    tune: Option<Res<AimAssistTune>>,
    origin: Option<Res<RenderOrigin>>,
    mut gizmos: Gizmos,
) {
    let Some(tune) = tune.filter(|tune| tune.debug && tune.on) else {
        return;
    };
    let Some((camera, forward)) = aim.camera else {
        return;
    };
    let to_bevy = game_to_bevy();
    let origin_ref = origin.as_deref();
    let at = |p: Vec3| to_bevy_world(p, origin_ref);
    let forward = forward.normalize_or_zero();
    if forward == Vec3::ZERO {
        return;
    }
    let facing = Quat::from_rotation_arc(Vec3::Z, to_bevy * forward);
    let (side, up) = forward.any_orthonormal_pair();
    let inner = aim
        .raised
        .then_some((tune.inner_cone, Color::srgb(1.0, 0.85, 0.2)));
    let outer = (tune.tier(aim.raised).outer_cone, Color::srgb(0.3, 0.7, 1.0));
    for (cone, color) in inner.into_iter().chain([outer]) {
        let centre = camera + forward * aim.range;
        let radius = aim.range * cone.to_radians().tan();
        gizmos.circle(Isometry3d::new(at(centre), facing), radius, color);
        // The cone's edges, from a metre ahead of the camera.
        let near = camera + forward;
        let near_radius = cone.to_radians().tan();
        for edge in [side, -side, up, -up] {
            gizmos.line(
                at(near + edge * near_radius),
                at(centre + edge * radius),
                color,
            );
        }
    }
    if let Some(lock) = aim.lock {
        gizmos.line(at(lock.eye), at(lock.point), Color::srgb(0.2, 1.0, 0.3));
        let radius = lock.distance * lock.sticky.to_radians().tan();
        gizmos.sphere(
            Isometry3d::from_translation(at(lock.point)),
            radius,
            Color::srgb(1.0, 0.3, 0.3),
        );
    }
}

/// Aim assist's systems and resources.
pub struct AimAssistPlugin;

impl Plugin for AimAssistPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AimLock>()
            .init_resource::<AimAssistTune>()
            .insert_resource(AimAssistApply(assist))
            .add_systems(
                PostUpdate,
                scan.after(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(
                PostUpdate,
                draw.after(scan)
                    .run_if(resource_exists::<bevy::gizmos::config::GizmoConfigStore>),
            );
    }
}

/// The probes of aim assist (`kjk sim probes --only "aim assist"`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    probes::checks()
}

#[cfg(feature = "probes")]
mod probes;
