//! The light of a star that shines through the windows of a ship into its rooms.
//!
//! The star is one light of the scene, as the sun of every area is, and no wall of a room is in
//! its way. The main shader has a module for the rooms of ships (`odyssey_exterior_sun.wesl`). It
//! works out how much of that light gets through a window to each point, and it needs to know the
//! windows, the walls and the furniture for that. This module gives them to it in a buffer
//! ([`ExteriorSun`]). Only materials in the rooms of a ship have that module and that buffer
//! (`AreaLight::windowed`), so nothing else costs more than before.
//!
//! Whoever draws the rooms of a ship says so in each frame ([`SunlitRooms`]). These are the room
//! that a character walks through (`ship_inside`) and the rooms around the camera of somebody in
//! a seat (`game_vehicles`). The buffer is made anew when the ship turned against the star. The
//! patches of sunlight then move over the floor and the walls.
//!
//! A window lets in light in a beam. For each window that faces the star, the buffer lists the
//! boxes that this beam meets, on both sides of the window. A point is lit when the ray from it
//! to the star goes through a window and meets none of the boxes in the list of that window.

use std::sync::Arc;

use bevy::asset::uuid_handle;
use bevy::math::Affine3A;
use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;
use bevy::render::storage::ShaderBuffer;
use sim::InternId;
use vehicle_api::Inside;

use crate::lights::GpuLight;
use crate::scene::{SceneLights, game_to_bevy};
use crate::shadows::SUN_RADIUS;
use crate::teardown::SessionResources;

/// The buffer that the materials in the rooms of a ship bind.
pub const EXTERIOR_SUN: Handle<ShaderBuffer> = uuid_handle!("5d0b7c1e-83f2-4a6d-9c47-e1f8b2a3706c");

/// The most windows that the star shines through at once. When more windows face it, those that
/// let in the most light are taken.
const WINDOWS: usize = 16;

/// The most boxes in the lists of all windows together.
const BOXES: usize = 256;

/// Half of the angle that the disc of the star spans, in radians. It sets how soft the edges of
/// the sunlight are. The sun of the Earth spans half of this.
const DISC: f32 = 0.009;

/// A window lets in no light when the light comes nearly along its glass. This is the least sine
/// of the angle between them.
const LEAST_SLANT: f32 = 0.02;

/// A beam has this much room around it for the soft edges of shadows, in metres.
const AROUND_M: f32 = 0.5;

/// The cosine of the angle by which the ship turns before the boxes are picked again.
const SAME_WAY: f32 = 0.999_999;

/// Where a window has a room behind it, that room is no further from the glass than these
/// distances, in metres.
const BEHIND_M: [f32; 3] = [0.6, 1.0, 2.2];

/// How far the shader follows a ray, in metres. No ship is so long.
const FAR_M: f32 = 2_000.0;

/// A window that the star shines through, along the axes of the ship.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct SunWindow {
    /// The middle of the glass. The last part is how far from the glass the boxes in the list are
    /// known, in metres. A point that is further away is dark.
    middle: Vec4,
    /// Half of its size. It is endless across the glass.
    half_size: Vec4,
    /// The distance from a point to the glass along the way to the star is the last part less
    /// the product of the point with the others.
    plane: Vec4,
    /// The first box in its list, and how many there are.
    list: UVec4,
}

/// A wall or a piece of furniture, along the axes of the ship.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct SunBox {
    middle: Vec4,
    half_size: Vec4,
}

/// The star outside of a ship and what stands between it and the rooms, as the shader reads it.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct ExteriorSun {
    /// How a point of the drawn world becomes one along the axes of the ship. Each has the parts
    /// for one axis, and then what is added.
    to_x: Vec4,
    to_y: Vec4,
    to_z: Vec4,
    /// The way to the star, and half of the angle that its disc spans.
    way: Vec4,
    /// One over each part of the way.
    inverse: Vec4,
    /// How many windows there are.
    counts: UVec4,
    windows: [SunWindow; WINDOWS],
    boxes: [SunBox; BOXES],
}

impl Default for ExteriorSun {
    /// No window, so no light.
    fn default() -> Self {
        Self {
            to_x: Vec4::X,
            to_y: Vec4::Y,
            to_z: Vec4::Z,
            way: Vec3::Z.extend(DISC),
            inverse: Vec4::ONE,
            counts: UVec4::ZERO,
            windows: [SunWindow::default(); WINDOWS],
            boxes: [SunBox::default(); BOXES],
        }
    }
}

/// The rooms of the ship that are drawn in this frame. Whoever draws them writes this in each
/// frame. Nobody writes it while the shutters are closed.
#[derive(Resource, Default)]
pub struct SunlitRooms(pub Option<Rooms>);

pub struct Rooms {
    /// The record of the ship.
    pub ship: InternId,
    pub inside: Arc<Inside>,
    /// From the drawn world to the axes of the ship.
    pub from_world: Affine3A,
}

/// The window `window` for a star along `way`, without its list. There is none when no light gets
/// through it into a room.
fn window_to(
    inside: &Inside,
    window: &vehicle_api::records::RoomBox,
    way: Vec3,
) -> Option<SunWindow> {
    let (from, to) = (Vec3::from_array(window.from), Vec3::from_array(window.to));
    let (middle, half) = ((from + to) * 0.5, (to - from) * 0.5);
    let across = match half {
        half if half.x <= half.y && half.x <= half.z => Vec3::X,
        half if half.y <= half.z => Vec3::Y,
        _ => Vec3::Z,
    };
    let slant = across.dot(way);
    if slant.abs() < LEAST_SLANT {
        return None;
    }
    // A window at the side of the ship that is turned away from the star has a room between
    // itself and the star, and nothing behind it.
    let is_room = |side: f32| {
        let thick = across.dot(half);
        BEHIND_M.iter().any(|far| {
            let at = middle + across * side * (thick + far);
            inside.air.iter().any(|air| {
                let (from, to) = (Vec3::from_array(air.from), Vec3::from_array(air.to));
                at.cmpge(from).all() && at.cmple(to).all()
            })
        })
    };
    let to_star = slant.signum();
    if !inside.air.is_empty() && !is_room(-to_star) {
        return None;
    }
    Some(SunWindow {
        middle: middle.extend(FAR_M),
        half_size: (half + across * FAR_M).extend(0.0),
        plane: (across / slant).extend(across.dot(middle) / slant),
        list: UVec4::ZERO,
    })
}

/// How much light a window lets in, to compare it with other windows.
fn lets_in(window: &SunWindow) -> f32 {
    let half = window.half_size.truncate();
    let long = |at: f32| if at >= FAR_M { 1.0 } else { at };
    // The plane is one over the slant.
    long(half.x) * long(half.y) * long(half.z) / window.plane.truncate().length()
}

/// How far from the glass of `window` its beam meets `one`, along the way `way`. It is less than
/// 0 on the side of the star. There is none when the beam does not meet it.
fn meets(window: &SunWindow, one: &SunBox, inverse: Vec3) -> Option<f32> {
    let glass = window.half_size.truncate();
    // Across the glass the beam starts in the glass.
    let half = one.half_size.truncate()
        + AROUND_M
        + Vec3::select(glass.cmpge(Vec3::splat(FAR_M)), Vec3::ZERO, glass);
    let start = window.middle.truncate() - one.middle.truncate();
    let (a, c) = ((-half - start) * inverse, (half - start) * inverse);
    let (enter, leave) = (a.min(c).max_element(), a.max(c).min_element());
    // The way goes to the star, so what the beam meets in the ship is at places before 0.
    (enter <= leave).then_some(-leave)
}

/// The star in the direction `way` from the rooms `inside`, along the axes of the ship.
pub fn shining(inside: &Inside, way: Vec3) -> ExteriorSun {
    // A part of the way that is nearly 0 would make numbers that are too large.
    let kept = |part: f32| {
        if part.abs() < 1.0e-4 {
            1.0e-4_f32.copysign(part)
        } else {
            part
        }
    };
    let way = Vec3::new(kept(way.x), kept(way.y), kept(way.z)).normalize();
    let inverse = way.recip();
    let mut sun = ExteriorSun {
        way: way.extend(DISC),
        inverse: inverse.extend(0.0),
        ..ExteriorSun::default()
    };
    let mut windows: Vec<SunWindow> = (inside.windows.iter())
        .filter_map(|window| window_to(inside, window, way))
        .collect();
    windows.sort_by(|a, b| lets_in(b).total_cmp(&lets_in(a)));
    windows.truncate(WINDOWS);

    let pieces = (inside.furniture.iter()).flat_map(|piece| &piece.solids);
    let solids: Vec<SunBox> = (inside.walls.iter().map(|wall| (wall.from, wall.to)))
        .chain(pieces.map(|solid| (solid.from, solid.to)))
        .map(|(from, to)| {
            let (from, to) = (Vec3::from_array(from), Vec3::from_array(to));
            SunBox {
                middle: ((from + to) * 0.5).extend(0.0),
                half_size: ((to - from) * 0.5).extend(0.0),
            }
        })
        .collect();
    let mut count = 0;
    let lit = windows.len();
    for (nth, mut window) in windows.into_iter().enumerate() {
        let mut met: Vec<(f32, &SunBox)> = (solids.iter())
            .filter_map(|one| Some((meets(&window, one, inverse)?, one)))
            .collect();
        met.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Every window has an equal share of the boxes that are left.
        let most = (BOXES - count) / (lit - nth);
        if let Some((far, _)) = met.get(most) {
            window.middle.w = far.max(0.0);
        }
        met.truncate(most);
        window.list = UVec4::new(count as u32, met.len() as u32, 0, 0);
        for (_, one) in met {
            sun.boxes[count] = *one;
            count += 1;
        }
        sun.windows[nth] = window;
    }
    sun.counts.x = lit as u32;
    sun
}

impl ExteriorSun {
    fn place(&mut self, from_world: &Affine3A) {
        let rows = from_world.matrix3.transpose();
        let add = from_world.translation;
        self.to_x = Vec3::from(rows.x_axis).extend(add.x);
        self.to_y = Vec3::from(rows.y_axis).extend(add.y);
        self.to_z = Vec3::from(rows.z_axis).extend(add.z);
    }
}

/// The rooms of the ship that a scene shows, which `ship_inside::scene` keeps among the builds of
/// the scene.
pub struct RoomsOfScene(pub Arc<Inside>);

/// The windows and the boxes of the rooms `inside` for a cell that is seen through a doorway. All
/// places count from the middle of the ship, along the axes of Bevy. The star is along `way`.
pub fn shining_at_rest(inside: &Inside, way: Vec3) -> ExteriorSun {
    let from_world = Affine3A::from_quat(game_to_bevy()).inverse();
    let mut sun = shining(inside, from_world.transform_vector3(way));
    sun.place(&from_world);
    sun
}

/// Whether `light` is a sun that shines.
pub fn is_sun(light: &GpuLight) -> bool {
    light.kind.x == 0 && light.position_radius.w >= SUN_RADIUS && light.color_multiplier.w > 0.0
}

/// The star and the windows as they were worked out last. The next ones are only worked out for
/// another ship or when the star has moved.
#[derive(Resource, Default)]
struct Lit(Option<Made>);

/// What the buffer was made for.
struct Made {
    ship: InternId,
    way: Vec3,
    sun: ExteriorSun,
}

/// Puts the star, the windows and the boxes of this frame in the buffer.
fn fill(
    mut rooms: ResMut<SunlitRooms>,
    lights: Option<Res<SceneLights>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    // `shown` is what is in the buffer. Every session has the same buffer.
    (mut made, mut shown): (ResMut<Lit>, Local<Option<ExteriorSun>>),
) {
    let made = &mut made.0;
    let mut new = None;
    let sun = lights.and_then(|lights| lights.all.iter().copied().find(is_sun));
    if let Some((rooms, sun)) = rooms.bypass_change_detection().0.take().zip(sun) {
        let way = rooms
            .from_world
            .transform_vector3(sun.position_radius.truncate());
        let way = way.normalize_or_zero();
        let is_same = |made: &Made| made.ship == rooms.ship && made.way.dot(way) >= SAME_WAY;
        if way != Vec3::ZERO {
            if !made.as_ref().is_some_and(is_same) {
                *made = Some(Made {
                    ship: rooms.ship,
                    way,
                    sun: shining(&rooms.inside, way),
                });
            }
            new = made.as_ref().map(|made| made.sun);
            if let Some(sun) = &mut new {
                sun.place(&rooms.from_world);
            }
        }
    }
    let new = new.unwrap_or_else(ExteriorSun::default);
    if shown.as_ref().unwrap_or(&ExteriorSun::default()) == &new {
        return;
    }
    if let Some(mut buffer) = buffers.get_mut(&EXTERIOR_SUN) {
        crate::shader_data::set(&mut buffer, &new);
        *shown = Some(new);
    }
}

/// Where the buffer is filled. Whoever draws the rooms of a ship writes [`SunlitRooms`] before it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SunShines;

pub struct ExteriorSunPlugin;

impl Plugin for ExteriorSunPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SunlitRooms>()
            .init_session_resource::<Lit>()
            .add_systems(
                PostUpdate,
                fill.in_set(SunShines)
                    .in_set(crate::crafts_around::CraftViews)
                    .before(bevy::asset::AssetEventSystems),
            );
    }
}

#[cfg(feature = "probes")]
pub mod probes;
