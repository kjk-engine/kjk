//! Objects that stand only in hidden rooms are not drawn by the scene
//! camera.
//!
//! Room culling (`crate::spawn::cull_rooms`) hides a room's own model when the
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
//! always drawn too. So is whatever lives in the cell behind a doorway
//! (`doorways::Behind`), because it is not in the rooms of the shown cell.
//! `doorway_view` leaves that out where no opening shows it.
//!
//! The rooms an object stands in are kept from frame to frame. They are
//! found again only when a corner of the object's box has moved more than
//! `MOVE_M` from where it was when they were found. To make up for that
//! movement, the rooms are found with a margin of `MARGIN_M + MOVE_M`.

use std::any::TypeId;
use std::sync::OnceLock;

use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{VisibilitySystems, VisibleEntities};
use bevy::ecs::entity::Entities;
use bevy::ecs::system::SystemParam;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use console::DumpFacts;

use crate::motion_proxy::MotionProxy;
use crate::sky_box::SkyBox;
use kjk_game::doorways::Behind;
use kjk_game::play_view::OwnBody;
use kjk_game::scene::{
    Culling, FlyCamera, PrimaryScene, RenderOrigin, RoomOf, RoomPart, SceneModel, SceneRoot,
    game_to_bevy, to_game_world,
};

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
            Ok(_) if !kjk_game::render_options::env_enabled("KJK_ENTITY_CULL") => Mode::Off,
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

/// The entities whose meshes belong to the rooms: rooms' models, and the
/// meshes rendering systems draw as parts of rooms, such as the grass.
type RoomParts = Or<(With<RoomOf>, With<RoomPart>)>;

/// The entities that are drawn like a sky, without a room that they belong to: the sky itself, and
/// everything that the camera sees only through a doorway.
type SkyParts = Or<(With<SkyBox>, With<Behind>)>;

/// What finds the owner of a mesh (`Owners::of`).
#[derive(SystemParam)]
struct Owners<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    rooms: Query<'w, 's, (), RoomParts>,
    skies: Query<'w, 's, (), SkyParts>,
    roots: Query<'w, 's, (), With<SceneRoot>>,
}

impl Owners<'_, '_> {
    /// Walks up from `entity` to the scene's root. A mesh under a room's
    /// model or a room part (`RoomPart`) belongs to the rooms. A sky box, a mesh of
    /// another cell (`Behind`) or a mesh that never reaches the scene's root
    /// belongs to nothing (`Owner::Outside`).
    /// Any other mesh belongs to the topmost entity below the scene's root.
    fn of(&self, mut entity: Entity) -> Owner {
        loop {
            if self.rooms.contains(entity) {
                return Owner::Room;
            }
            if self.skies.contains(entity) {
                return Owner::Outside;
            }
            match self.parents.get(entity) {
                Ok(parent) if self.roots.contains(parent.parent()) => return Owner::Object(entity),
                Ok(parent) => entity = parent.parent(),
                Err(_) => return Owner::Outside,
            }
        }
    }
}

/// Whether `current` extended more than `move_m` past `found_for` on any axis.
/// Shrinking strictly inside `found_for` (e.g. when sibling meshes are
/// frustum-culled as the camera turns) does NOT trigger a recompute, preventing
/// partially visible multi-mesh objects from popping out.
fn expanded_beyond(found_for: (Vec3, Vec3), current: (Vec3, Vec3), move_m: f32) -> bool {
    let (was_low, was_high) = found_for;
    let (low, high) = current;
    let pad = Vec3::splat(move_m);
    low.cmplt(was_low - pad).any() || high.cmpgt(was_high + pad).any()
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
/// `to_game` turns Bevy's axes into the game's; `abs_to_game` is `abs(to_game)`.
fn game_box(
    to_game: Mat3,
    abs_to_game: Mat3,
    origin: Option<&RenderOrigin>,
    global: &GlobalTransform,
    aabb: &Aabb,
) -> (Vec3, Vec3) {
    let affine = global.affine();
    let center_bevy = affine.transform_point3(Vec3::from(aabb.center));
    let center = match origin {
        Some(origin) => to_game_world(center_bevy, Some(origin)),
        None => to_game * center_bevy,
    };
    let half = abs_to_game * abs(Mat3::from(affine.matrix3)) * Vec3::from(aabb.half_extents);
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

/// Marker additions that change whether an entity belongs to a room, a sky or
/// another cell.
type AddedMarkers = Or<(Added<RoomOf>, Added<RoomPart>, Added<SkyBox>, Added<Behind>)>;

/// Hierarchy-change signals that invalidate the per-mesh `Owner` cache.
#[derive(SystemParam)]
struct HierarchyChanges<'w, 's> {
    parents: Query<'w, 's, Entity, Changed<ChildOf>>,
    removed_parents: RemovedComponents<'w, 's, ChildOf>,
    children: Query<'w, 's, &'static Children>,
    markers: Query<'w, 's, (), AddedMarkers>,
}

impl HierarchyChanges<'_, '_> {
    /// Incrementally invalidates only reparented subtrees instead of wiping
    /// the entire scene's `owner_cache` on every combat or FX attachment.
    fn invalidate(&mut self, owner_cache: &mut HashMap<Entity, Owner>, stack: &mut Vec<Entity>) {
        if !self.markers.is_empty() {
            owner_cache.clear();
            return;
        }
        stack.clear();
        for entity in &self.parents {
            stack.push(entity);
        }
        for entity in self.removed_parents.read() {
            stack.push(entity);
        }
        while let Some(entity) = stack.pop() {
            owner_cache.remove(&entity);
            if let Ok(kids) = self.children.get(entity) {
                stack.extend(kids.iter());
            }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn cull(
    (primary, origin): (PrimaryScene, Option<Res<RenderOrigin>>),
    culling: Res<Culling>,
    entities: &Entities,
    mut cameras: Query<(&mut VisibleEntities, &GlobalTransform), With<FlyCamera>>,
    meshes: Query<(&GlobalTransform, Option<&Aabb>, Option<&MotionProxy>)>,
    owners_of: Owners,
    mut changes: HierarchyChanges,
    (models, own): (Query<&SceneModel>, Option<Res<OwnBody>>),
    (mut tally, mut facts): (ResMut<Tally>, ResMut<DumpFacts>),
    mut memberships: Local<HashMap<Entity, Membership>>,
    mut owner_cache: Local<HashMap<Entity, Owner>>,
    mut invalidation_stack: Local<Vec<Entity>>,
    mut seen: Local<HashMap<Entity, Seen>>,
    mut owners: Local<Vec<Owner>>,
    mut hidden: Local<HashSet<Entity>>,
    mut last_rev: Local<u64>,
) {
    let (Some(scene), Ok((mut visible, eye))) = (primary.get(), cameras.single_mut()) else {
        return;
    };
    let rev = primary.rev();
    if *last_rev != rev {
        *last_rev = rev;
        *tally = Tally::default();
        memberships.clear();
        owner_cache.clear();
    } else {
        changes.invalidate(&mut owner_cache, &mut invalidation_stack);
        if owner_cache.len() > 4096 {
            owner_cache.retain(|&target, _| entities.contains(target));
        }
    }
    let any_room_hidden = culling.shown().iter().any(|&shown| !shown);
    // When every room is shown, no object can be hidden; skip all per-mesh
    // work unless telemetry or count-mode auditing is requested.
    if !any_room_hidden && mode() == Mode::Prune && !facts.wanted() {
        return;
    }
    seen.clear();
    owners.clear();
    let mut room_draws = 0u32;
    let to_game = Mat3::from_quat(game_to_bevy().inverse());
    let abs_to_game = abs(to_game);
    let origin_ref = origin.as_deref();
    for &entity in visible.get(TypeId::of::<Mesh3d>()) {
        let Ok((global, aabb, proxy)) = meshes.get(entity) else {
            owners.push(Owner::Room);
            continue;
        };
        let target = proxy.map_or(entity, MotionProxy::of);
        let found = *owner_cache
            .entry(target)
            .or_insert_with(|| owners_of.of(target));
        owners.push(found);
        match found {
            Owner::Room => room_draws += 1,
            Owner::Outside => {}
            Owner::Object(root) => add_mesh(
                seen.entry(root).or_insert((None, 0)),
                aabb.map(|aabb| game_box(to_game, abs_to_game, origin_ref, global, aabb)),
            ),
        }
    }
    // Keep cached room memberships across camera turns so panning back does
    // not recompute `rooms_meeting`; only prune despawned entities lazily.
    if memberships.len() > 2048 {
        memberships.retain(|&root, _| entities.contains(root));
    }
    let own = own.and_then(|own| own.0);
    let primary_cell = primary.cell();
    let all = &scene.rooms;
    let mut hidden_draws = 0u32;
    let mut entity_draws = 0u32;
    hidden.clear();
    for (&root, &(bounds, count)) in seen.iter() {
        entity_draws += count;
        let Some((low, high)) = bounds else {
            continue;
        };
        if own.is_some()
            && models
                .get(root)
                .is_ok_and(|model| Some(model.index) == own && Some(model.cell) == primary_cell)
        {
            continue;
        }
        let membership = memberships.entry(root).or_default();
        let moved = membership
            .found_for
            .is_none_or(|was| expanded_beyond(was, (low, high), MOVE_M));
        if moved {
            culling.rooms_meeting(all, (low, high), MARGIN_M + MOVE_M, &mut membership.rooms);
            membership.found_for = Some((low, high));
        }
        if any_room_hidden && only_hidden(&membership.rooms, |room| culling.shows(room)) {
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
                "eye": match origin_ref {
                    Some(origin) => to_game_world(eye.translation(), Some(origin)).to_array(),
                    None => (game_to_bevy().inverse() * eye.translation()).to_array(),
                },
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
    let near = kjk_game::scene::boxes_meet(outside(0.3), room, MARGIN_M);
    let far = kjk_game::scene::boxes_meet(outside(0.7), room, MARGIN_M);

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
        (
            "entity_cull_partial_frustum_shrink_keeps_membership",
            check(
                !expanded_beyond(
                    (Vec3::ZERO, Vec3::splat(10.0)),
                    (Vec3::new(6.0, 0.0, 0.0), Vec3::splat(10.0)),
                    MOVE_M,
                ) && expanded_beyond(
                    (Vec3::ZERO, Vec3::splat(10.0)),
                    (Vec3::new(0.6, 0.0, 0.0), Vec3::new(10.6, 10.0, 10.0)),
                    MOVE_M,
                ),
                "shrinking inside cached box keeps room list; translating past MOVE_M refreshes it"
                    .into(),
            ),
        ),
        ("entity_cull_owner_is_topmost_object", owner_probe()),
    ]
}

/// A mesh two levels under an object belongs to that object, a mesh under
/// a room's model belongs to the rooms, and a sky box or mesh outside the
/// scene's root belongs to nothing.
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
    let sky = world.spawn((SkyBox, ChildOf(root))).id();
    let sky_mesh = world.spawn(ChildOf(sky)).id();
    let loose = world.spawn_empty().id();
    let camera = world.spawn_empty().id();
    let camera_quad = world.spawn(ChildOf(camera)).id();
    let found = world.run_system_once(move |owners: Owners| {
        [mesh, room_mesh, sky_mesh, loose, camera_quad].map(|entity| owners.of(entity))
    });
    let Ok([mesh_owner, room_owner, sky_owner, loose_owner, quad_owner]) = found else {
        return sim::probe::check(false, "the system did not run".into());
    };
    sim::probe::check(
        mesh_owner == Owner::Object(object)
            && room_owner == Owner::Room
            && sky_owner == Owner::Outside
            && loose_owner == Owner::Outside
            && quad_owner == Owner::Outside,
        format!(
            "mesh owner {mesh_owner:?} (object {object:?}), room mesh owner {room_owner:?}, \
             sky mesh owner {sky_owner:?}, loose mesh owner {loose_owner:?}, camera quad owner {quad_owner:?}"
        ),
    )
}
