//! Objects that stand only in hidden rooms are not drawn by the scene
//! camera.
//!
//! Room culling (`scene::cull_rooms`) hides a room's own model when the
//! room's VIS, the fog or the occlusion queries (`room_queries`) leave it
//! out. The placeables, doors, creatures and effects standing in that room
//! are not children of the room's model, so without this module they still
//! draw whenever they are inside the camera's view. On Peragus about 85% of
//! the objects the camera draws stand only in hidden rooms.
//!
//! Each frame, after Bevy has listed what the scene camera sees, this
//! module takes the meshes of those objects out of the scene camera's list.
//! Only that list changes, so shadows, ray-traced structures and every
//! other view still see the objects. `KJK_ENTITY_CULL=off` turns this off.
//! `KJK_ENTITY_CULL=count` keeps every object drawn but still counts the
//! objects that would be left out. Either way the counts go into the dump
//! as `entity_cull`.
//!
//! An object is the topmost entity above a mesh below the scene's root. Its
//! box is the union of the boxes of its meshes that the camera sees. The
//! object stands in every room whose model's bounds come within `MARGIN_M`
//! of that box (`Culling::rooms_meeting`). It is left out when it stands in
//! at least one room and every one of those rooms is hidden. An object that
//! stands in no room (outside every room, or only in a sky) is always
//! drawn, and so is the player's own character. A motion proxy
//! (`motion_proxy`) belongs to the object of the mesh it stands for.
//!
//! Some meshes have no box. A particle spray that never frustum-culls
//! (weather, scripted effects) keeps its particles in a buffer, so Bevy
//! never gives its mesh a box. Such a mesh does not count towards its
//! object's box, and an object with no mesh that has a box is always
//! drawn. A mesh that is not under the scene's root at all, such as the
//! empty refraction batch that keeps Force Speed's screen copy alive, is
//! always drawn too.
//!
//! The rooms an object stands in are kept from frame to frame. They are
//! found again only when a corner of the object's box has moved more than
//! `MOVE_M` from where it was when they were found. To make up for that
//! movement, the rooms are found with a margin of `MARGIN_M + MOVE_M`.

use std::any::TypeId;
use std::sync::OnceLock;

use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{VisibilitySystems, VisibleEntities};
use bevy::ecs::system::SystemParam;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use console::DumpFacts;

use crate::grass::GrassOf;
use crate::motion_proxy::MotionProxy;
use crate::play_view::OwnBody;
use crate::scene::{Culling, FlyCamera, RoomOf, SceneContent, SceneModel, SceneRoot, game_to_bevy};

/// How far (metres) from a room's bounds an object still counts as
/// standing in that room. An object against a wall or in a doorway then
/// counts as standing in both rooms.
pub(crate) const MARGIN_M: f32 = 0.5;

/// How far (metres) a corner of an object's box may move before the rooms
/// it stands in are found again.
const MOVE_M: f32 = 0.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    Count,
    Prune,
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(
        || match std::env::var("KJK_ENTITY_CULL").as_deref().map(str::trim) {
            Ok("count") => Mode::Count,
            Ok(_) if !crate::material::env_enabled("KJK_ENTITY_CULL") => Mode::Off,
            _ => Mode::Prune,
        },
    )
}

pub struct EntityCullPlugin;

impl Plugin for EntityCullPlugin {
    fn build(&self, app: &mut App) {
        if mode() == Mode::Off {
            return;
        }
        app.init_resource::<Tally>()
            .add_systems(PostUpdate, cull.after(VisibilitySystems::CheckVisibility));
    }
}

/// The draws counted since the scene began, summed over its frames.
#[derive(Resource, Default)]
struct Tally {
    frames: u64,
    /// Meshes of the rooms' own models and of their grass.
    room_draws: u64,
    /// Meshes of every other object: placeables, doors, creatures, effects.
    entity_draws: u64,
    /// Those of `entity_draws` whose object stands only in hidden rooms.
    hidden_draws: u64,
    /// The most hidden draws in one frame, and that frame's entity draws.
    peak: (u32, u32),
}

/// What a visible mesh belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Owner {
    Room,
    Object(Entity),
    /// Not under the scene's root, so never left out.
    Outside,
}

/// The entities whose meshes belong to the rooms: rooms' models and grass.
type RoomParts = Or<(With<RoomOf>, With<GrassOf>)>;

/// What finds the owner of a mesh (`Owners::of`).
#[derive(SystemParam)]
struct Owners<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    rooms: Query<'w, 's, (), RoomParts>,
    roots: Query<'w, 's, (), With<SceneRoot>>,
}

impl Owners<'_, '_> {
    /// Walks up from `entity` to the scene's root. A mesh under a room's
    /// model or a grass patch belongs to the rooms. Any other mesh belongs
    /// to the topmost entity below the scene's root. A mesh that never
    /// reaches the scene's root belongs to nothing (`Owner::Outside`).
    fn of(&self, mut entity: Entity) -> Owner {
        loop {
            if self.rooms.contains(entity) {
                return Owner::Room;
            }
            match self.parents.get(entity) {
                Ok(parent) if self.roots.contains(parent.parent()) => return Owner::Object(entity),
                Ok(parent) => entity = parent.parent(),
                Err(_) => return Owner::Outside,
            }
        }
    }
}

/// Whether an object that stands in the rooms `meeting` stands only in
/// hidden ones. An object in no room is never hidden.
fn only_hidden(meeting: &[usize], shows: impl Fn(usize) -> bool) -> bool {
    !meeting.is_empty() && meeting.iter().all(|&room| !shows(room))
}

fn abs(m: Mat3) -> Mat3 {
    Mat3::from_cols(m.x_axis.abs(), m.y_axis.abs(), m.z_axis.abs())
}

/// A mesh's box in game space: its own box placed by its transform.
/// `to_game` turns Bevy's axes into the game's.
fn game_box(to_game: Mat3, global: &GlobalTransform, aabb: &Aabb) -> (Vec3, Vec3) {
    let affine = global.affine();
    let center = to_game * affine.transform_point3(Vec3::from(aabb.center));
    let half = abs(to_game) * abs(Mat3::from(affine.matrix3)) * Vec3::from(aabb.half_extents);
    (center - half, center + half)
}

/// The rooms an object stands in, and the box they were found for.
#[derive(Default)]
struct Membership {
    found_for: Option<(Vec3, Vec3)>,
    rooms: Vec<usize>,
}

/// One frame's object: the box of its meshes that have one, and how many
/// meshes it draws.
type Seen = (Option<(Vec3, Vec3)>, u32);

/// Adds one of an object's meshes to what the frame has seen of it. A mesh
/// with no box (`mesh_box` is `None`) is counted but leaves the box alone.
fn add_mesh((bounds, count): &mut Seen, mesh_box: Option<(Vec3, Vec3)>) {
    *count += 1;
    if let Some((low, high)) = mesh_box {
        *bounds = Some(bounds.map_or((low, high), |(l, h)| (l.min(low), h.max(high))));
    }
}

#[allow(clippy::too_many_arguments)]
fn cull(
    scene: Option<Res<SceneContent>>,
    culling: Res<Culling>,
    mut cameras: Query<(&mut VisibleEntities, &GlobalTransform), With<FlyCamera>>,
    meshes: Query<(&GlobalTransform, Option<&Aabb>, Option<&MotionProxy>)>,
    owners_of: Owners,
    (models, own): (Query<&SceneModel>, Option<Res<OwnBody>>),
    mut tally: ResMut<Tally>,
    mut facts: ResMut<DumpFacts>,
    mut memberships: Local<HashMap<Entity, Membership>>,
    mut seen: Local<HashMap<Entity, Seen>>,
    mut owners: Local<Vec<Owner>>,
    mut hidden: Local<HashSet<Entity>>,
) {
    let (Some(scene), Ok((mut visible, eye))) = (scene, cameras.single_mut()) else {
        return;
    };
    if scene.is_changed() {
        *tally = Tally::default();
        memberships.clear();
    }
    seen.clear();
    owners.clear();
    let mut room_draws = 0u32;
    let to_game = Mat3::from_quat(game_to_bevy().inverse());
    for &entity in visible.get(TypeId::of::<Mesh3d>()) {
        let Ok((global, aabb, proxy)) = meshes.get(entity) else {
            owners.push(Owner::Room);
            continue;
        };
        let found = owners_of.of(proxy.map_or(entity, MotionProxy::of));
        owners.push(found);
        match found {
            Owner::Room => room_draws += 1,
            Owner::Outside => {}
            Owner::Object(root) => add_mesh(
                seen.entry(root).or_insert((None, 0)),
                aabb.map(|aabb| game_box(to_game, global, aabb)),
            ),
        }
    }
    memberships.retain(|root, _| seen.contains_key(root));
    let own = own.and_then(|own| own.0);
    let all = &scene.0.rooms;
    let mut hidden_draws = 0u32;
    let mut entity_draws = 0u32;
    hidden.clear();
    for (&root, &(bounds, count)) in seen.iter() {
        entity_draws += count;
        let Some((low, high)) = bounds else {
            continue;
        };
        if own.is_some() && models.get(root).is_ok_and(|model| Some(model.index) == own) {
            continue;
        }
        let membership = memberships.entry(root).or_default();
        let moved = membership.found_for.is_none_or(|(was_low, was_high)| {
            (low - was_low)
                .abs()
                .max((high - was_high).abs())
                .max_element()
                > MOVE_M
        });
        if moved {
            culling.rooms_meeting(all, (low, high), MARGIN_M + MOVE_M, &mut membership.rooms);
            membership.found_for = Some((low, high));
        }
        if only_hidden(&membership.rooms, |room| culling.shows(room)) {
            hidden.insert(root);
            hidden_draws += count;
        }
    }
    tally.frames += 1;
    tally.room_draws += u64::from(room_draws);
    tally.entity_draws += u64::from(entity_draws);
    tally.hidden_draws += u64::from(hidden_draws);
    if hidden_draws > tally.peak.0 {
        tally.peak = (hidden_draws, entity_draws);
    }
    if mode() == Mode::Prune && !hidden.is_empty() {
        let mut owners = owners.iter();
        visible
            .get_mut(TypeId::of::<Mesh3d>())
            .retain(|_| match owners.next() {
                Some(Owner::Object(root)) => !hidden.contains(root),
                _ => true,
            });
    }
    if !facts.wanted() {
        return;
    }
    let frames = tally.frames.max(1) as f64;
    let per_frame = |sum: u64| (sum as f64 / frames * 10.0).round() / 10.0;
    let percent =
        |part: u64, whole: u64| (part as f64 / whole.max(1) as f64 * 1000.0).round() / 10.0;
    facts.0.insert(
        "entity_cull".into(),
        serde_json::json!({
            "mode": format!("{:?}", mode()).to_lowercase(),
            "frames": tally.frames,
            "room_draws": per_frame(tally.room_draws),
            "entity_draws": per_frame(tally.entity_draws),
            "hidden_draws": per_frame(tally.hidden_draws),
            "hidden_pct_of_entity_draws": percent(tally.hidden_draws, tally.entity_draws),
            "peak_hidden_draws": tally.peak.0,
            "peak_frame_entity_draws": tally.peak.1,
            "now": {
                "eye": (game_to_bevy().inverse() * eye.translation()).to_array(),
                "room_draws": room_draws,
                "entity_draws": entity_draws,
                "hidden_draws": hidden_draws,
                "hidden_objects": hidden.len(),
                "rooms_hidden": culling.shown().iter().filter(|shown| !**shown).count(),
            },
        }),
    );
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let shown = |room: usize| room == 0;
    let one_shown = !only_hidden(&[0, 1], shown);
    let none_shown = only_hidden(&[1, 2], shown);

    let room = (Vec3::ZERO, Vec3::splat(10.0));
    let outside = |gap: f32| {
        let low = Vec3::new(10.0 + gap, 2.0, 0.0);
        (low, low + Vec3::ONE)
    };
    let near = crate::scene::boxes_meet(outside(0.3), room, MARGIN_M);
    let far = crate::scene::boxes_meet(outside(0.7), room, MARGIN_M);

    // A spray with no box, and a character with a box and a glow shell
    // without one.
    let mut spray = (None, 0);
    add_mesh(&mut spray, None);
    add_mesh(&mut spray, None);
    let mut character = (None, 0);
    add_mesh(&mut character, None);
    add_mesh(&mut character, Some(room));
    let unbounded_kept = spray == (None, 2);
    let bounded_from_box = character == (Some(room), 2);

    vec![
        (
            "entity_cull_hides_only_when_every_room_is_hidden",
            check(
                one_shown && none_shown,
                format!("one room shown keeps it {one_shown}, no room shown hides it {none_shown}"),
            ),
        ),
        (
            "entity_cull_keeps_objects_in_no_room",
            check(
                !only_hidden(&[], |_| false),
                "an object in no room is drawn".into(),
            ),
        ),
        (
            "entity_cull_margin_keeps_doorway_objects",
            check(
                near && !far,
                format!("0.3 m outside a room counts as in it {near}, 0.7 m outside {far}"),
            ),
        ),
        (
            "entity_cull_keeps_meshes_without_a_box",
            check(
                unbounded_kept && bounded_from_box,
                format!(
                    "an object of two meshes without a box has no box {unbounded_kept}, \
                     a box and a mesh without one give that box {bounded_from_box}"
                ),
            ),
        ),
        ("entity_cull_owner_is_topmost_object", owner_probe()),
    ]
}

/// A mesh two levels under an object belongs to that object, a mesh under
/// a room's model belongs to the rooms, and a mesh outside the scene's root
/// (the refraction batch Force Speed needs, a camera's own quad) belongs to
/// nothing.
#[cfg(feature = "probes")]
fn owner_probe() -> Result<String, String> {
    use bevy::ecs::system::RunSystemOnce;

    let mut world = World::new();
    let root = world.spawn(SceneRoot).id();
    let object = world.spawn(ChildOf(root)).id();
    let part = world.spawn(ChildOf(object)).id();
    let mesh = world.spawn(ChildOf(part)).id();
    let room = world.spawn((RoomOf(0), ChildOf(root))).id();
    let room_mesh = world.spawn(ChildOf(room)).id();
    let loose = world.spawn_empty().id();
    let camera = world.spawn_empty().id();
    let camera_quad = world.spawn(ChildOf(camera)).id();
    let found = world.run_system_once(move |owners: Owners| {
        [mesh, room_mesh, loose, camera_quad].map(|entity| owners.of(entity))
    });
    let Ok([mesh_owner, room_owner, loose_owner, quad_owner]) = found else {
        return sim::probe::check(false, "the system did not run".into());
    };
    sim::probe::check(
        mesh_owner == Owner::Object(object)
            && room_owner == Owner::Room
            && loose_owner == Owner::Outside
            && quad_owner == Owner::Outside,
        format!(
            "mesh owner {mesh_owner:?} (object {object:?}), room mesh owner {room_owner:?}, \
             loose mesh owner {loose_owner:?}, camera quad owner {quad_owner:?}"
        ),
    )
}
