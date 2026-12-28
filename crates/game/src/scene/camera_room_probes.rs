//! Checks of the rooms the camera is in for the room culling, on rooms
//! made here (no install): over a floor, against the wall between two
//! rooms, inside a sky's bounds only, outside every room, and with the
//! controlled character in another room than the camera.
//!
//! A second set of checks runs the pass that picks the rooms again on the
//! frame a camera cuts to a new view (`cull_rooms_at_cut`), in a headless
//! app with no install.

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use bevy::transform::{TransformPlugin, TransformSystems};

use super::{Culling, FlyCamera, RoomOf, add_cut_culling, game_to_bevy, set_primary_scene_world};
use crate::probe_kit::{Checks, check};
use crate::room_queries::is_cut;
use crate::viewer::{LoadedScene, RoomView};

/// The checks, for `camera_rooms` in the approved tests.
pub fn probes() -> Checks {
    vec![
        ("over_a_floor", over_a_floor()),
        ("against_a_wall", against_a_wall()),
        ("inside_a_sky_only", inside_a_sky_only()),
        ("outside_every_room", outside_every_room()),
        ("controlled_in_another_room", controlled_in_another_room()),
        (
            "fog_reaches_what_a_mod_draws",
            fog_reaches_what_a_mod_draws(),
        ),
        ("every_room_in_a_minigame", every_room_in_a_minigame()),
    ]
}

/// The checks of the rooms picked on the frame of a camera cut, for
/// `camera_cut_rooms` in the approved tests.
pub fn cut_probes() -> Checks {
    vec![
        ("cut_thresholds", cut_thresholds()),
        ("cut_picks_on_the_same_frame", cut_picks_on_the_same_frame()),
        ("small_move_keeps_the_rooms", small_move_keeps_the_rooms()),
    ]
}

/// Room a's VIS lists b, b's lists a and c, and c's lists b. Each room has
/// a floor from 1 m to 9 m across its 10 m width in x (a 1 m strip under
/// each wall has no walkable floor) and spans 0 to 4 m in z. Room d is a
/// sky with no floor whose bounds hold the whole area.
fn rooms() -> (Vec<RoomView>, Culling) {
    let room = |name: &str, visible: &[&str], x0: f32| {
        let floor = if visible.is_empty() {
            Vec::new()
        } else {
            let [a, b, c, d] = [
                [x0 + 1.0, 1.0, 0.0],
                [x0 + 9.0, 1.0, 0.0],
                [x0 + 9.0, 9.0, 0.0],
                [x0 + 1.0, 9.0, 0.0],
            ];
            vec![[a, b, c], [a, c, d]]
        };
        RoomView {
            name: name.into(),
            model: None,
            visible: visible.iter().map(|name| name.to_string()).collect(),
            sees_all: false,
            floor,
            floor_error: None,
        }
    };
    let rooms = vec![
        room("a", &["b"], 0.0),
        room("b", &["a", "c"], 10.0),
        room("c", &["b"], 20.0),
        room("d", &[], 0.0),
    ];
    let span = |x0: f32| Some((Vec3::new(x0, 0.0, 0.0), Vec3::new(x0 + 10.0, 10.0, 4.0)));
    let bounds = vec![
        span(0.0),
        span(10.0),
        span(20.0),
        Some((Vec3::splat(-500.0), Vec3::splat(500.0))),
    ];
    let culling = Culling {
        drawn: bounds.clone(),
        bounds,
        ..default()
    };
    (rooms, culling)
}

/// The rooms that show to an eye at `eye`, without fog, from the rooms
/// `culling` remembers the controlled character in.
fn shown(rooms: &[RoomView], culling: &Culling, eye: Vec3) -> Vec<usize> {
    let here = culling.shown_from(culling.eye_rooms(rooms, eye));
    (0..rooms.len())
        .filter(|&room| culling.room_visible(rooms, here.as_deref(), eye, f32::INFINITY, room))
        .collect()
}

/// An eye 1.6 m over room a's floor is in a. Rooms a and b show, and the
/// sky d, but not c, which only b sees.
fn over_a_floor() -> Result<String, String> {
    let (rooms, culling) = rooms();
    let eye = Vec3::new(5.0, 5.0, 1.6);
    let here = culling.eye_rooms(&rooms, eye);
    let shown = shown(&rooms, &culling, eye);
    check(
        here == Some(vec![0]) && shown == [0, 1, 3],
        format!("in {here:?}, shown {shown:?}; wanted in [0], shown [0, 1, 3]"),
    )
}

/// An eye against the wall between rooms b and c, 0.2 m short of it on b's
/// side, has no floor under it. It is in b and in c, whose bounds it is
/// within 0.5 m of. Every room shows, because b sees a. An eye against
/// room a's far wall, over no floor, is in a only, and c stays hidden.
fn against_a_wall() -> Result<String, String> {
    let (rooms, culling) = rooms();
    let between = Vec3::new(19.8, 5.0, 1.6);
    let here = culling.eye_rooms(&rooms, between);
    let shown_between = shown(&rooms, &culling, between);
    let far = Vec3::new(0.3, 5.0, 1.6);
    let here_far = culling.eye_rooms(&rooms, far);
    let shown_far = shown(&rooms, &culling, far);
    check(
        here == Some(vec![1, 2])
            && shown_between == [0, 1, 2, 3]
            && here_far == Some(vec![0])
            && shown_far == [0, 1, 3],
        format!(
            "between b and c in {here:?}, shown {shown_between:?}; \
             at a's far wall in {here_far:?}, shown {shown_far:?}; \
             wanted [1, 2] showing all four and [0] showing [0, 1, 3]"
        ),
    )
}

/// An eye 50 m above the area is within only the sky's bounds. The sky
/// has no floor and does not count, so the eye is in no room and every
/// room shows.
fn inside_a_sky_only() -> Result<String, String> {
    let (rooms, culling) = rooms();
    let eye = Vec3::new(-30.0, 5.0, 50.0);
    let here = culling.eye_rooms(&rooms, eye);
    let shown = shown(&rooms, &culling, eye);
    check(
        here.is_none() && shown == [0, 1, 2, 3],
        format!("in {here:?}, shown {shown:?}; wanted no room and all four shown"),
    )
}

/// An eye outside every room's floor and bounds, sky included, is in no
/// room, and every room shows.
fn outside_every_room() -> Result<String, String> {
    let (rooms, culling) = rooms();
    let eye = Vec3::new(-900.0, 0.0, 0.0);
    let here = culling.eye_rooms(&rooms, eye);
    let shown = shown(&rooms, &culling, eye);
    check(
        here.is_none() && shown == [0, 1, 2, 3],
        format!("in {here:?}, shown {shown:?}; wanted no room and all four shown"),
    )
}

/// The controlled character stands in room c, whose VIS lists only b. The
/// camera is 4 m away over room a's floor, and a lists only b. Rooms a, b
/// and the sky d show from the camera alone, but c would be missing around
/// the controlled character. With the controlled character's room counted,
/// c shows too. After the controlled character steps off every floor, c
/// still shows, because its room is kept. A camera outside every room still
/// shows all four rooms.
fn controlled_in_another_room() -> Result<String, String> {
    let (rooms, mut culling) = rooms();
    let eye = Vec3::new(5.0, 5.0, 1.6);
    let camera_only = shown(&rooms, &culling, eye);
    culling.see_controlled(Some(2), rooms.len());
    let with_controlled = shown(&rooms, &culling, eye);
    let off_floor = culling.see_controlled(None, rooms.len());
    let stale = culling.see_controlled(Some(9), rooms.len());
    let kept = shown(&rooms, &culling, eye);
    let outside = shown(&rooms, &culling, Vec3::new(-900.0, 0.0, 0.0));
    check(
        camera_only == [0, 1, 3]
            && with_controlled == [0, 1, 2, 3]
            && !off_floor
            && !stale
            && kept == [0, 1, 2, 3]
            && outside == [0, 1, 2, 3],
        format!(
            "camera alone showed {camera_only:?}, with the controlled character in c {with_controlled:?}, \
             kept {kept:?}, outside {outside:?}; wanted [0, 1, 3], then all four three times"
        ),
    )
}

/// Fog that ends 8 m from an eye in room a hides room c, which a does not
/// list and which starts 15 m away. A mod then draws meshes of room c up to
/// 3 m from the eye, and c shows. An eye at
/// room a's far wall stays in room a alone, although what c draws holds it
/// too.
fn fog_reaches_what_a_mod_draws() -> Result<String, String> {
    let (rooms, mut culling) = rooms();
    let eye = Vec3::new(5.0, 5.0, 1.6);
    let c_shows = |culling: &Culling| culling.room_visible(&rooms, Some(&[0]), eye, 8.0, 2);
    let before = c_shows(&culling);
    culling.grow_drawn(2, (Vec3::new(8.0, 0.0, 0.0), Vec3::new(9.0, 10.0, 4.0)));
    let after = c_shows(&culling);
    culling.grow_drawn(2, (Vec3::new(-5.0, 0.0, 0.0), Vec3::new(9.0, 10.0, 4.0)));
    let wall = Vec3::new(0.3, 5.0, 1.6);
    let here = culling.eye_rooms(&rooms, wall);
    check(
        !before && after && here == Some(vec![0]),
        format!(
            "c shows {before} before and {after} after, at a's far wall in {here:?}; \
             wanted false, true and [0]"
        ),
    )
}

/// A minigame's camera is over room a's floor, and the controlled character
/// is parked in room a. Rooms a, b and the sky d show without the minigame.
/// All four show while it plays, and the first three again after it.
fn every_room_in_a_minigame() -> Result<String, String> {
    let (rooms, mut culling) = rooms();
    culling.see_controlled(Some(0), rooms.len());
    let eye = Vec3::new(5.0, 5.0, 1.6);
    let mut seen = Vec::new();
    for playing in [false, true, true, false] {
        let changed = culling.show_every_room(playing);
        seen.push((changed, shown(&rooms, &culling, eye)));
    }
    let (picked, all) = (vec![0, 1, 3], vec![0, 1, 2, 3]);
    let want = [
        (false, picked.clone()),
        (true, all.clone()),
        (false, all),
        (true, picked),
    ];
    check(
        seen == want,
        format!("whether it changed and the rooms shown: {seen:?}; wanted {want:?}"),
    )
}

/// Where the stand-in for a conversation's camera puts the camera's eye in
/// `PostUpdate`, in game space. `None` leaves the camera where it is.
#[derive(Resource, Default)]
struct PlaceEye(Option<Vec3>);

/// The rooms that show, by index, as the propagation of the rooms'
/// visibility to their meshes reads them.
#[derive(Resource, Default)]
struct SeenRooms(Vec<usize>);

/// A camera transform in Bevy space for an eye at `eye` in game space.
fn eye_at(eye: Vec3) -> Transform {
    Transform::from_translation(game_to_bevy() * eye)
}

/// Stands in for `play_view::draw`, which places a conversation's camera
/// in `PostUpdate`, before the transforms are propagated.
fn place_eye(place: Res<PlaceEye>, mut cameras: Query<&mut Transform, With<FlyCamera>>) {
    let Some(eye) = place.0 else {
        return;
    };
    for mut camera in &mut cameras {
        *camera = eye_at(eye);
    }
}

/// Reads which rooms show at the point where Bevy propagates the rooms'
/// visibility to their meshes.
fn see_rooms(rooms: Query<(&RoomOf, &Visibility)>, mut seen: ResMut<SeenRooms>) {
    let mut shown: Vec<usize> = (rooms.iter())
        .filter(|(_, visibility)| **visibility != Visibility::Hidden)
        .map(|(room, _)| room.0)
        .collect();
    shown.sort_unstable();
    seen.0 = shown;
}

/// A headless app with the rooms of `rooms()` and the cut pass in its
/// place. The rooms are already picked for an eye at `start` (game space),
/// as `cull_rooms` leaves them in `Update`. A stand-in for a
/// conversation's camera moves the eye to where `PlaceEye` says.
fn cut_app(start: Vec3) -> App {
    let (rooms, mut culling) = rooms();
    let here = culling.shown_from(culling.eye_rooms(&rooms, start));
    let picked = culling.pick(&rooms, here.as_deref(), start, f32::INFINITY);
    let camera = eye_at(start);
    culling.picked_at = Some((camera.translation, camera.rotation));
    culling.shown.clone_from(&picked);
    culling.picked.clone_from(&picked);
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin))
        .configure_sets(
            PostUpdate,
            VisibilitySystems::VisibilityPropagate.after(TransformSystems::Propagate),
        )
        .init_resource::<PlaceEye>()
        .init_resource::<SeenRooms>()
        .add_systems(
            PostUpdate,
            (
                place_eye.before(TransformSystems::Propagate),
                see_rooms.in_set(VisibilitySystems::VisibilityPropagate),
            ),
        );
    add_cut_culling(&mut app);
    for (index, &shown) in picked.iter().enumerate() {
        let visibility = if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        app.world_mut().spawn((RoomOf(index), visibility));
    }
    app.world_mut().spawn((
        FlyCamera {
            yaw: 0.0,
            pitch: 0.0,
        },
        camera,
    ));
    set_primary_scene_world(
        app.world_mut(),
        Box::new(LoadedScene { rooms, ..default() }),
    );
    app.insert_resource(culling);
    app
}

/// Runs one frame of `app` with the camera's eye moved to `eye` (game
/// space) in `PostUpdate`. Returns the rooms that showed on that frame.
fn frame_with_eye(app: &mut App, eye: Option<Vec3>) -> Vec<usize> {
    app.insert_resource(PlaceEye(eye));
    app.update();
    app.world().resource::<SeenRooms>().0.clone()
}

/// A move of 1.2 metres or a turn of 0.3 radians between two frames is a
/// cut. A move of 0.8 metres or a turn of 0.1 radians is not.
fn cut_thresholds() -> Result<String, String> {
    let at = |x: f32| Vec3::new(x, 0.0, 0.0);
    let turned = |angle: f32| Quat::from_rotation_y(angle);
    let still = (at(0.0), Quat::IDENTITY);
    let far = is_cut(still, (at(1.2), Quat::IDENTITY));
    let near = is_cut(still, (at(0.8), Quat::IDENTITY));
    let wide = is_cut(still, (at(0.0), turned(0.3)));
    let slight = is_cut(still, (at(0.0), turned(0.1)));
    check(
        far && !near && wide && !slight,
        format!(
            "1.2 m cut {far}, 0.8 m cut {near}, 0.3 rad cut {wide}, 0.1 rad cut {slight}; \
             wanted true, false, true, false"
        ),
    )
}

/// The camera's eye stands over room a's floor, where rooms a and b and the
/// sky d show. A frame with no move keeps those rooms. A conversation then
/// places the camera over room c's floor, 20 metres away, in `PostUpdate`.
/// On that same frame rooms b, c and d show, and a is hidden.
fn cut_picks_on_the_same_frame() -> Result<String, String> {
    let mut app = cut_app(Vec3::new(5.0, 5.0, 1.6));
    let before = frame_with_eye(&mut app, None);
    let after = frame_with_eye(&mut app, Some(Vec3::new(25.0, 5.0, 1.6)));
    check(
        before == [0, 1, 3] && after == [1, 2, 3],
        format!(
            "before the cut {before:?}, on the cut's frame {after:?}; \
             wanted [0, 1, 3], then [1, 2, 3]"
        ),
    )
}

/// The camera's eye stands over room a's floor, 0.1 metres short of the
/// floor's edge, where rooms a and b and the sky d show. It moves 0.8
/// metres, to 0.3 metres short of the wall between rooms a and b. No floor
/// lies under it there, and it is within 0.5 metres of room b's bounds, so
/// it is in rooms a and b. Picked anew from there, every room would show.
/// A move under 1 metre is no cut, so the cut pass leaves the rooms as they
/// were. The next frame's `cull_rooms` picks them as usual.
fn small_move_keeps_the_rooms() -> Result<String, String> {
    let mut app = cut_app(Vec3::new(8.9, 5.0, 1.6));
    let before = frame_with_eye(&mut app, None);
    let after = frame_with_eye(&mut app, Some(Vec3::new(9.7, 5.0, 1.6)));
    check(
        before == [0, 1, 3] && after == [0, 1, 3],
        format!("before the move {before:?}, after it {after:?}; wanted [0, 1, 3] both times"),
    )
}
