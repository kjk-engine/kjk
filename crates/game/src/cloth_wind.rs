//! Cloth in a room's replacement mesh that moves in the area's wind, such
//! as a tarpaulin tied down over a vehicle. The vertex shader moves it
//! (`game_render`'s `cloth_wind.wesl`), so it costs the processor nothing
//! for each vertex.
//!
//! It is off unless three things are there:
//!
//! - The mesh in `rooms/<room>.glb` carries two attributes of four floats
//!   for each vertex (`ClothWind`), which a script paints from the cloth's
//!   ties and edges. They are 0 where the cloth is held.
//! - Its texture belongs to a `[[built]]` entry with a `[built.wind]` table
//!   (`surface_built`).
//! - The area has a wind (`area_wind`).
//!
//! The movement only depends on the vertex, the animation clock and the
//! wind, so the depth prepass and the main pass place each vertex alike,
//! and the clock's reading in the frame before gives the motion vectors. A
//! held clock (`anim`, `record`) moves the cloth by what it moved, and a
//! frozen one not at all.
//!
//! The rays (`ray_structures`) and the light bake see the cloth at rest. A
//! cloth must therefore only move away from what it covers, by a few
//! decimetres at most, so that it never sinks under its own resting copy
//! and into that copy's shadow.
//!
//! `KJK_CLOTH_WIND=off` holds all of it at rest for the run.

use std::sync::OnceLock;

use bevy::camera::primitives::Aabb;
use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::shader::ShaderDefVal;
use console::AnimationTime;

use crate::area_wind::AreaWind;
use crate::dangly::{SLOT_BYTES, SWAY, WIND_CLOCK_SLOT, WIND_SLOTS};
use crate::scene::{PrimaryScene, game_to_bevy};

/// The names of the two attributes in a `.glb`.
pub const REACH: &str = "_KJK_WIND";
pub const TILT: &str = "_KJK_WIND_TILT";

/// The farthest a vertex may move, in metres.
pub const MOST_M: f32 = 1.0;
/// The longest delay of a vertex, in seconds. As in `cloth_wind.wesl`.
pub const MOST_WAIT_S: f32 = 300.0;
/// The wind, in metres a second, that moves the cloth as far as its file
/// says. A weaker one moves it less.
const FULL_WIND: f32 = 4.0;

pub const REACH_ATTRIBUTE: MeshVertexAttribute =
    MeshVertexAttribute::new("ClothWindReach", 988_540_941, VertexFormat::Snorm16x4);
pub const TILT_ATTRIBUTE: MeshVertexAttribute =
    MeshVertexAttribute::new("ClothWindTilt", 988_540_942, VertexFormat::Snorm8x4);

/// After Bevy's own locations and `dangly::SLOT_LOCATION`, which no such
/// mesh has.
const REACH_LOCATION: u32 = 8;
const TILT_LOCATION: u32 = 9;

/// How each vertex of a mesh moves, in the mesh's own space.
#[derive(Clone, Debug, PartialEq)]
pub struct ClothWind {
    /// xyz: how far it moves at a full gust, in metres. w: how much later
    /// than the area's clock it moves, from 0 to `MOST_WAIT_S` seconds.
    pub reach: Vec<[f32; 4]>,
    /// xyz: what a full gust adds to its normal. w: the part of its
    /// movement that is the slow swell of a large sheet, from 0 to 1. The
    /// rest is the flapping of a free edge.
    pub tilt: Vec<[f32; 4]>,
}

impl ClothWind {
    /// The wind of the mesh `name` with `corners` vertices, from its two
    /// attributes. None when the mesh has none, or when all of it is held.
    /// `turned` takes a direction of the file into the mesh's own space.
    pub fn read(
        name: &str,
        corners: usize,
        (mut reach, mut tilt): (Vec<[f32; 4]>, Vec<[f32; 4]>),
        turned: impl Fn([f32; 3]) -> [f32; 3],
    ) -> Result<Option<ClothWind>, String> {
        if reach.is_empty() && tilt.is_empty() {
            return Ok(None);
        }
        if reach.len() != corners || tilt.len() != corners {
            return Err(format!("{name}: {REACH} and {TILT} need four numbers for every corner"));
        }
        if (reach.iter().chain(&tilt).flatten()).any(|v| !v.is_finite()) {
            return Err(format!("{name}: {REACH} or {TILT} holds something that is not a number"));
        }
        if reach.iter().all(|r| r[..3] == [0.0; 3]) {
            return Ok(None);
        }
        for value in reach.iter_mut().chain(&mut tilt) {
            let [x, y, z] = turned([value[0], value[1], value[2]]);
            *value = [x, y, z, value[3]];
        }
        Ok(Some(ClothWind { reach, tilt }))
    }

    /// The farthest any vertex moves, in metres.
    fn farthest(&self) -> f32 {
        let far = |r: &[f32; 4]| Vec3::new(r[0], r[1], r[2]).length();
        self.reach.iter().map(far).fold(0.0, f32::max).min(MOST_M)
    }

    /// Gives `mesh` its two attributes, with every movement times
    /// `strength`. False when the mesh has another number of vertices.
    pub fn insert(&self, mesh: &mut Mesh, strength: f32) -> bool {
        if mesh.count_vertices() != self.reach.len() {
            return false;
        }
        let wide = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let small = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
        let reach = (self.reach.iter())
            .map(|&[x, y, z, wait]| {
                let far = (Vec3::new(x, y, z) * strength).clamp_length_max(MOST_M) / MOST_M;
                let wait = wait.clamp(0.0, MOST_WAIT_S) / MOST_WAIT_S * 2.0 - 1.0;
                [wide(far.x), wide(far.y), wide(far.z), wide(wait)]
            })
            .collect();
        let tilt = (self.tilt.iter())
            .map(|&[x, y, z, swell]| {
                [small(x * strength), small(y * strength), small(z * strength), small(swell.max(0.0))]
            })
            .collect();
        mesh.insert_attribute(REACH_ATTRIBUTE, VertexAttributeValues::Snorm16x4(reach));
        mesh.insert_attribute(TILT_ATTRIBUTE, VertexAttributeValues::Snorm8x4(tilt));
        true
    }

    /// The box round `positions` wherever the wind takes them.
    pub fn bounds(&self, positions: &[[f32; 3]], strength: f32) -> Option<Aabb> {
        let around = Aabb::enclosing(positions.iter().map(|&p| Vec3::from_array(p)))?;
        let far = Vec3A::splat((self.farthest() * strength).min(MOST_M));
        Some(Aabb { center: around.center, half_extents: around.half_extents + far })
    }
}

/// Reads the two attributes into the pipeline of a mesh that has them, and
/// tells the shader where the clock is. False for any other mesh.
pub fn attributes(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    if !layout.0.contains(REACH_ATTRIBUTE) || !layout.0.contains(TILT_ATTRIBUTE) {
        return Ok(false);
    }
    let own = layout.0.get_layout(&[
        REACH_ATTRIBUTE.at_shader_location(REACH_LOCATION),
        TILT_ATTRIBUTE.at_shader_location(TILT_LOCATION),
    ])?;
    if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
        buffer.attributes.extend(own.attributes);
    }
    descriptor.vertex.shader_defs.extend([
        ShaderDefVal::UInt("CLOTH_WIND_REACH".into(), REACH_LOCATION),
        ShaderDefVal::UInt("CLOTH_WIND_TILT".into(), TILT_LOCATION),
        ShaderDefVal::UInt("CLOTH_WIND_CLOCK".into(), WIND_CLOCK_SLOT),
    ]);
    Ok(true)
}

/// Whether cloth moves in the wind in this run.
pub fn enabled() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("KJK_CLOTH_WIND").as_deref() != Ok("off"))
}

/// Marks a drawn mesh that moves in the wind.
#[derive(Component)]
pub struct InWind;

/// What the shader reads (`cloth_wind.wesl`), in two slots of the sway list.
/// The vertex stage has no buffer slot left on Metal for a list of its own
/// (`material::OdysseyBound`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct WindClock {
    /// The animation clock now and in the frame before, in seconds.
    now: f32,
    was: f32,
    /// How strongly the wind moves the cloth, from 0 to 1.
    force: f32,
    /// The wind over the world, in metres a second.
    wind: Vec3,
    /// How long a gust is in metres, and how much blows between two.
    gusts: Vec2,
    /// The strong gust over the sand (`SandGust::front`), or zeroes.
    strong: [f32; 3],
}

const CLOCK_BYTES: usize = WIND_SLOTS as usize * SLOT_BYTES;

impl WindClock {
    fn bytes(&self) -> [u8; CLOCK_BYTES] {
        let mut out = [0; CLOCK_BYTES];
        let (wind, gusts) = (self.wind, self.gusts);
        let numbers = [self.now, self.was, self.force, wind.x, wind.y, wind.z, gusts.x, gusts.y];
        let numbers = numbers.into_iter().chain(self.strong);
        for (to, value) in out.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
            *to = value.to_ne_bytes();
        }
        out
    }
}

/// The clock, one frame on. It stands still while no such cloth is in the
/// area.
fn tick(
    cloth: Query<(), With<InWind>>,
    primary: PrimaryScene,
    (time, held): (Res<Time>, Res<AnimationTime>),
    mut clock: ResMut<WindClock>,
) {
    let Some(scene) = primary.get().filter(|_| !cloth.is_empty()) else {
        return;
    };
    let now = crate::scene::animation_seconds(&time, &held);
    let area = AreaWind::of(scene);
    let next = WindClock {
        now,
        was: if clock.force > 0.0 { clock.now } else { now },
        force: (area.wind.length() / FULL_WIND).min(1.0),
        wind: game_to_bevy() * area.wind.extend(0.0),
        gusts: Vec2::new(area.gust_length_m, area.gust_calm),
        strong: crate::sand_gust::at(time.elapsed_secs_wrapped())
            .map_or([0.0; 3], |(gust, seconds)| gust.front(seconds)),
    };
    clock.set_if_neq(next);
}

fn extract(clock: Extract<Option<Res<WindClock>>>, mut commands: Commands, held: Option<Res<WindClock>>) {
    if let Some(clock) = clock.as_deref()
        && held.is_none_or(|held| *held != *clock)
    {
        commands.insert_resource(*clock);
    }
}

fn write(
    clock: Option<Res<WindClock>>,
    lists: Res<RenderAssets<GpuShaderBuffer>>,
    queue: Res<RenderQueue>,
    mut written: Local<WindClock>,
) {
    let Some(clock) = clock.filter(|clock| **clock != *written) else {
        return;
    };
    if let Some(list) = lists.get(SWAY.id()) {
        let at = u64::from(WIND_CLOCK_SLOT) * SLOT_BYTES as u64;
        queue.write_buffer(&list.buffer, at, &clock.bytes());
        *written = *clock;
    }
}

pub struct ClothWindPlugin;

impl Plugin for ClothWindPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindClock>().add_systems(PostUpdate, tick);
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .add_systems(ExtractSchedule, extract)
                .add_systems(Render, write.in_set(RenderSystems::PrepareResources));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(v: [f32; 3]) -> [f32; 3] {
        v
    }

    #[test]
    fn reads_only_cloth_that_moves() {
        let read = |reach: Vec<[f32; 4]>, tilt: Vec<[f32; 4]>| ClothWind::read("a", 2, (reach, tilt), same);
        assert_eq!(read(Vec::new(), Vec::new()), Ok(None), "no attributes");
        assert_eq!(read(vec![[0.0, 0.0, 0.0, 9.0]; 2], vec![[0.0; 4]; 2]), Ok(None), "all of it is held");
        assert!(read(vec![[0.1; 4]; 2], Vec::new()).is_err(), "one attribute without the other");
        assert!(read(vec![[0.1; 4]; 3], vec![[0.0; 4]; 3]).is_err(), "another number of corners");
        assert!(read(vec![[f32::NAN; 4]; 2], vec![[0.0; 4]; 2]).is_err(), "not a number");
        assert!(read(vec![[0.1; 4]; 2], vec![[0.0; 4]; 2]).unwrap().is_some());
    }

    #[test]
    fn the_box_holds_the_cloth_at_a_full_gust() {
        let wind = ClothWind { reach: vec![[0.0; 4], [0.0, 0.3, 0.4, 1.0]], tilt: vec![[0.0; 4]; 2] };
        let bounds = wind.bounds(&[[0.0; 3], [1.0, 0.0, 0.0]], 1.0).unwrap();
        assert!((bounds.max() - Vec3A::new(1.5, 0.5, 0.5)).length() < 1e-5, "{:?}", bounds.max());
    }
}
