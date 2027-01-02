//! Light probes: characters, placeables and doors lit by the room around
//! them under the options' Enhanced lighting (`docs/LIGHTING-PLAN.md`,
//! step 5). Classic lighting does not change.
//!
//! A probe is a point about 1 m above a room's walkable floor. Probes sit on
//! a grid `SPACING` apart, room by room. A probe holds six colours, the
//! light arriving on a surface that faces east, west, up, down, south or
//! north. The shader weighs the six by a surface's normal.
//!
//! The probes are made when an area loads (`bake`), from the rooms as they
//! are drawn. The light from above is read off the floor under the probe:
//! a few short rays cast down meet the floor, and its lightmap is the
//! light arriving there from above. Each of the other five sides looks the
//! way it faces: its rays take the colour of the room surfaces they meet,
//! as the screen shows them (the texture times its lightmap). So a side
//! facing a dark corridor stays dark while a side facing a lit doorway
//! takes the doorway's light. A side whose rays meet nothing takes the
//! mean of the sides that did. An area with no lightmapped room mesh gets
//! no probes.
//!
//! Each frame `light_objects` gives every placed model that is not a room
//! the blend of the probes nearest it in the room it stands in, never
//! across rooms. The floor's lightmap holds the lamps' light, so each lamp
//! of the shader's list is then taken out of the light from above by half
//! of what the shader adds for it (`LAMP_SHARE`). A lamp is a point, which
//! no side sees, so the sides keep their light. The result eases over `EASE_SECONDS` and goes to
//! the shader in `AREA_PROBES`, one entry per model, which a mesh finds by
//! the model in its `MeshTag` (`shadows::OWNER_TAG`). In the shader the
//! probe light replaces the area's flat ambient (`odyssey.wesl`).
//!
//! Each model's entry also gives the strongest direction of its light
//! (`room_light`), eased the same way. A character or a placeable keeps the
//! room's light off the floor from that direction, not from straight above
//! (`odyssey_room_shadow.wesl`'s `room_light_visibility`, `docs/LIGHTING-PLAN.md` step
//! 7b).
//!
//! `KJK_PROBES=off` leaves Enhanced lighting without probe light.
//! `KJK_PROBES=only` shows each probed model in its probe light alone, with
//! no lamps and no texture. `KJK_ROOM_SHADOW=up` puts the room's light back
//! straight above every model.
//!
//! `KJK_MODEL_LIGHT` shows one part of each probed model's light alone,
//! with no texture, while every room surface shows its whole light with no
//! texture (`term_mode`). The parts are those of the baked trial:
//! `probes` (the probes' light, `above` and `sides` of it), `lamps` (the
//! game's own lamps), `fitted` (the fitted lights), `glow` (the model's own
//! glow) and `floor` (the least probe light, `PROBE_FLOOR` in the shader).
//! `whole` shows the whole light, and `mask` every probed model in magenta,
//! so that a script can find a model's pixels in a picture.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use asset_odyssey::texture::{Blending, Encoding, TextureIr};
use bevy::asset::uuid_handle;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;
use bevy::render::storage::ShaderBuffer;
use console::DumpFacts;
use fmt_odyssey::dxt;
use serde::{Deserialize, Serialize};

use crate::lights::{AreaLights, GpuLight, LIGHT_COMBAT, LIGHT_DYNAMIC_ALL, VIS_ROOMS};
use crate::scene::{
    ActiveScenes, DormantCell, PrimaryScene, RenderOrigin, SceneModel, to_game_world,
};
use crate::sky_now::{Reader, SkyNow, Sun, Suns};
use crate::viewer::{LoadedScene, Placed, RoomView};

/// The file in a bake's set that holds indirect-only 3D probes and live sun
/// metadata for Phase 3 hybrid character lighting.
/// Legacy text file holding indirect-only 3D probes for hybrid character lighting.
pub const HYBRID_FILE: &str = "probes-hybrid.txt";

/// Compact binary file holding indirect-only 3D probes for hybrid character lighting.
pub const HYBRID_BIN_FILE: &str = "probes-hybrid.bin";

/// Whether Phase 3 hybrid character lighting (`probes-hybrid.txt` + live
/// direct fitted lights & suns) is used when a bake provides it.
/// `KJK_HYBRID_PROBES=off` falls back to Phase 2 probe lighting.
pub fn hybrid_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KJK_HYBRID_PROBES").map_or(true, |value| value != "off"))
}

/// The probes' light, one entry per placed model (`ProbeList`), which
/// every material reads.
pub const AREA_PROBES: Handle<ShaderBuffer> = uuid_handle!("2f6c9e41-7a3d-4b58-9e07-c4d1a8b3f526");

/// How many models the shader's list has an entry for. A model numbered
/// this or higher keeps the area's flat ambient. Our chosen cap.
pub const PROBE_SLOTS: usize = 1024;

/// How far apart the probes stand on a room's floor (metres).
const SPACING: f32 = 1.0;
/// How high above the floor a probe stands (metres).
const PROBE_HEIGHT: f32 = 1.0;
/// How far below a probe its rays look for the floor (metres).
const FLOOR_REACH: f32 = 3.0;
/// How far a probe's side looks (metres).
const SIGHT_REACH: f32 = 20.0;
/// The slot of `AXES` read off the floor: the light from above.
pub(crate) const FROM_ABOVE: usize = 2;
/// A side that sees nothing, in a probe whose other sides see nothing
/// either, takes this share of the light from above.
const UNSEEN_SHARE: f32 = 0.5;
/// How far a probe's four side rays lean from its middle ray (radians).
const RAY_LEAN: f32 = 0.6;
/// A ray takes a surface only when the surface faces the probe at least
/// this much (the cosine between them).
const FACING_LEAST: f32 = 0.3;
/// The side of a cell of the level's triangle grid (metres).
const CELL: f32 = 2.0;
/// A lightmap is read at its first mip level no wider or taller than this
/// (texels). The light is soft, and a small level reads fast.
const MIP_SIDE: usize = 128;
/// How far from a model a probe still lights it (metres, across the
/// floor), how wide the vertical 3D interpolation window is (`BLEND_Z`,
/// spanning the dual `0.6 m` / `1.8 m` probe layers), and how far above or
/// below another storey lies.
const BLEND_REACH: f32 = 1.6;
const BLEND_Z: f32 = 1.35;
const BLEND_STOREY: f32 = 1.5;
/// Where a model's light is read: this high above its origin (metres).
/// A character's origin is at its feet.
const SAMPLE_HEIGHT: f32 = 1.0;
/// How long a model's light takes to settle on a new value (seconds). So
/// walking through a doorway does not pop.
const EASE_SECONDS: f32 = 0.25;
/// A model that moved less than this (metres) keeps its light.
pub(crate) const MOVED: f32 = 0.05;

/// The six directions a probe holds light for, in Bevy's space, in the
/// shader's order: east, west, up, down, south, north.
const AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

/// A point of Bevy's space in the game's (z up). The inverse of
/// `scene::game_to_bevy`.
pub(crate) fn to_game(v: Vec3) -> Vec3 {
    Vec3::new(v.x, -v.z, v.y)
}

/// What `KJK_PROBES` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    On,
    /// Enhanced lighting without probe light.
    Off,
    /// The probed models in their probe light alone.
    Only,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::On => "on",
            Mode::Off => "off",
            Mode::Only => "only",
        }
    }
}

/// `KJK_PROBES`, read once.
pub fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("KJK_PROBES").as_deref() {
        Ok("off") => Mode::Off,
        Ok("only") => Mode::Only,
        _ => Mode::On,
    })
}

/// What `KJK_MODEL_LIGHT` asks for: every surface shows one part of its
/// light alone, with no texture, as `probe_list.mode` (`TERM_*` in
/// `odyssey.wesl`). A room's surface shows its whole light, so a model's
/// part can be measured against the floor beside it. The parts are those of
/// the baked trial (`KJK_FITTED_LIGHTS=baked`). Unset, the game is drawn as
/// normal.
pub(crate) fn term_mode() -> u32 {
    static TERM: OnceLock<u32> = OnceLock::new();
    *TERM.get_or_init(|| match std::env::var("KJK_MODEL_LIGHT").as_deref() {
        Ok("whole") => 2,
        Ok("probes") => 3,
        Ok("above") => 4,
        Ok("sides") => 5,
        Ok("lamps") => 6,
        Ok("fitted") => 7,
        Ok("glow") => 8,
        Ok("floor") => 9,
        Ok("mask") => 10,
        _ => 0,
    })
}

/// Whether the shaders hold the views of `KJK_MODEL_LIGHT` (`LIGHT_TERMS`).
/// They keep each part of the light to the shader's end. With them, Apple's
/// shader compiler can crash on the largest variants (docs/MAIN-SHADER.md).
pub fn terms_in_shaders() -> bool {
    term_mode() != 0
}

/// Whether, under the baked trial, a model that the bake lights takes none
/// of the game's own lamps (`KJK_MODEL_LAMPS=off`). Such a model is one the
/// probes light, a character among them, or a placeable's mesh with baked
/// light of its own (`placeable_light`). By default it takes the lamps that
/// light from a direction, at half.
///
/// Those lamps count twice under the bake. Each room's lamp that is not
/// ambient only is also a fitted light, a hidden lamp at the same place and
/// with the same radius (`fitted_lights::fill`), and so it is in the bake's
/// light already. In unk_m44ac, 411dxn, danm13 and 203tel that is every
/// such lamp of a room but the sky's two far-reaching ones, which stand for
/// the sun the bake has of its own (22 November 2026). The bake holds a
/// hidden lamp at a tenth or so of the lamp's colour, after its room's
/// level, while the game adds the lamp at half. A trial's switch, to compare
/// pictures.
pub fn lamps_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    *OFF.get_or_init(|| std::env::var("KJK_MODEL_LAMPS").is_ok_and(|value| value == "off"))
}

/// How much of each lamp's share is taken out of the probe light, from 0
/// (none: the lamps count twice) to 1 (all of what the shader adds for the
/// lamp). The shader's lamp adds at least a quarter of its strength
/// anywhere inside its radius, more than the lightmaps hold, so taking all
/// of it out left a model near lamps with almost no probe light. Half was
/// the owner's choice from pictures on 2026-11-13. `KJK_LAMP_SHARE` sets
/// another, read once, to compare pictures.
const LAMP_SHARE: f32 = 0.5;

/// What `KJK_ROOM_SHADOW` asks for: where the room's light that a model
/// keeps off the floor comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomShadow {
    /// From the strongest direction of the model's probe light, with the
    /// lamps left in (the default).
    Probes,
    /// The same, with the lamps of the shader's list taken out first
    /// (`without_lamps`), to compare pictures.
    LampsOut,
    /// From straight above, as before step 7b.
    Up,
}

impl RoomShadow {
    fn name(self) -> &'static str {
        match self {
            RoomShadow::Probes => "probes",
            RoomShadow::LampsOut => "lamps_out",
            RoomShadow::Up => "up",
        }
    }
}

/// `KJK_ROOM_SHADOW`, read once.
pub fn room_shadow() -> RoomShadow {
    static MODE: OnceLock<RoomShadow> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("KJK_ROOM_SHADOW").as_deref() {
        Ok("up") => RoomShadow::Up,
        Ok("lamps_out") => RoomShadow::LampsOut,
        _ => RoomShadow::Probes,
    })
}

/// The room's light never comes from lower than this above the floor
/// (radians). A character's shadow then stays on the floor near its feet.
/// At 0.6 radians (34 degrees) a body 1.8 m tall throws a shadow 2.7 m long.
const LEAST_ELEVATION: f32 = 0.6;
/// The room's light's source spans this many radians across its half where
/// the light comes from all sides alike. It is `odyssey_shadows.wesl`'s
/// `OVERHEAD_SOURCE`, so an evenly lit room looks as it did with the source
/// straight above.
const WIDE_SOURCE: f32 = 0.45;
/// The source spans this many radians across its half where the light
/// comes from one side alone.
const NARROW_SOURCE: f32 = 0.2;
/// How one-sided the light is, from 0 to 1 (`room_light`). Below
/// `EVEN_SIDES` the source stays wide, and from `ONE_SIDE` on it is narrow.
/// A cantina guest with three times as much light on one side as on each
/// of the other three reads 0.35.
const EVEN_SIDES: f32 = 0.1;
const ONE_SIDE: f32 = 0.5;

/// How bright a colour reads (Rec. 601 luma).
fn luma(colour: Vec3) -> f32 {
    colour.dot(Vec3::new(0.299, 0.587, 0.114))
}

/// The source of the room's light that a model's shadow takes, from the
/// model's probe light `light` (in `AXES`'s order). The xyz part is the
/// direction toward the source (Bevy space, of length 1). The w part is
/// how many radians the source spans across its half.
///
/// The direction is the sum of the axes, each weighed by how bright its
/// side is. The side facing down is left out. Its light comes up off the
/// floor, and that light casts no shadow on the floor. With it in, the
/// floor's own colour cancelled most of the light from above. A small
/// difference between two sides then tipped the source down to the least
/// elevation, for 16 of the cantina's 65 models. The direction is lifted
/// to `LEAST_ELEVATION` above the floor when it lies lower.
///
/// How one-sided the light is comes from the four sides alone. It is how
/// far the light from one side outweighs the light from the opposite side,
/// over all the light of the four sides. It is 0 when the four are
/// alike and 1 when one side alone has light. The source narrows from
/// `WIDE_SOURCE` to `NARROW_SOURCE` as that grows from `EVEN_SIDES` to
/// `ONE_SIDE`. Light with no direction comes from straight above.
pub fn room_light(light: &[Vec3; 6]) -> Vec4 {
    let mut bright = light.map(luma);
    bright[3] = 0.0;
    let sum: Vec3 = AXES.iter().zip(bright).map(|(axis, b)| *axis * b).sum();
    let across = Vec2::new(sum.x, sum.z);
    let sides = bright[0] + bright[1] + bright[4] + bright[5];
    let one_sided = if sides > 1e-4 {
        (across.length() / sides).min(1.0)
    } else {
        0.0
    };
    let source =
        WIDE_SOURCE + (NARROW_SOURCE - WIDE_SOURCE) * smoothstep(EVEN_SIDES, ONE_SIDE, one_sided);
    if across.length() < 1e-4 {
        return Vec3::Y.extend(source);
    }
    let lowest = LEAST_ELEVATION.sin();
    let mut direction = sum.normalize();
    if direction.y < lowest {
        let flat = across.normalize() * LEAST_ELEVATION.cos();
        direction = Vec3::new(flat.x, lowest, flat.y);
    }
    direction.extend(source)
}

/// `LAMP_SHARE`, or `KJK_LAMP_SHARE` when it is set.
pub fn lamp_share() -> f32 {
    static SHARE: OnceLock<f32> = OnceLock::new();
    *SHARE.get_or_init(|| {
        std::env::var("KJK_LAMP_SHARE")
            .ok()
            .and_then(|share| share.parse::<f32>().ok())
            .map_or(LAMP_SHARE, |share| share.clamp(0.0, 1.0))
    })
}

/// One probe: where it stands (game space), the light arriving from each
/// of `AXES`, whether any of its rays met a lightmap, and hybrid live
/// direct metadata (`direct_scale`, `sun`, `sun2`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    pub at: Vec3,
    pub light: [Vec3; 6],
    pub lit: bool,
    /// Room direct-lamp scale multiplier (for live `fitted_lights` under hybrid mode).
    pub direct_scale: f32,
    /// The share of sun 1 that reaches it. 0 for a probe the game makes.
    pub sun: f32,
    /// The share of sun 2 (twin sun, e.g. Tatooine) that reaches it. 0 otherwise.
    pub sun2: f32,
}

/// Interpolated probe sample at a model's sampling point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProbeSample {
    pub light: [Vec3; 6],
    pub direct_scale: f32,
    pub sun: f32,
    pub sun2: f32,
    pub hybrid: bool,
    /// True when this room's probes were rebuilt from a fallback/stored
    /// lightmap (which already contains the area's vanilla lamps), so
    /// `without_lamps` must still strip live lamps even in a baked area.
    pub rescued: bool,
}

/// A probe the bake wrote (`probes.txt`, `probes-sun.txt`, or `probes-hybrid.txt`
/// in a bake's set): its room's name in lower case, its place (game space),
/// the light on its six sides in the order of `AXES`, and live sun/direct metadata.
pub struct BakedProbe {
    pub room: String,
    pub at: Vec3,
    pub light: [Vec3; 6],
    pub direct_scale: f32,
    /// The share of sun 1 that reaches it. 0 otherwise.
    pub sun: f32,
    /// The share of sun 2 that reaches it. 0 otherwise.
    pub sun2: f32,
}

impl BakedProbe {
    /// The probe as its room holds it.
    fn placed(&self) -> Probe {
        Probe {
            at: self.at,
            light: self.light,
            lit: true,
            direct_scale: self.direct_scale,
            sun: self.sun,
            sun2: self.sun2,
        }
    }
}

/// One room's probes, and a grid of them across the floor to find the
/// ones near a point.
#[derive(Default)]
pub struct RoomProbes {
    pub probes: Vec<Probe>,
    pub hybrid: bool,
    pub rescued: bool,
    grid: HashMap<(i32, i32), Vec<u32>>,
}

fn grid_key(at: Vec3) -> (i32, i32) {
    (
        (at.x / SPACING).floor() as i32,
        (at.y / SPACING).floor() as i32,
    )
}

impl RoomProbes {
    pub(crate) fn new(probes: Vec<Probe>) -> RoomProbes {
        let mut grid: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (index, probe) in probes.iter().enumerate() {
            grid.entry(grid_key(probe.at))
                .or_default()
                .push(index as u32);
        }
        RoomProbes {
            probes,
            hybrid: false,
            rescued: false,
            grid,
        }
    }

    fn with_hybrid(mut self, hybrid: bool) -> Self {
        self.hybrid = hybrid;
        self
    }

    fn with_rescued(mut self, rescued: bool) -> Self {
        self.rescued = rescued;
        self
    }

    /// The light at `at` (game space, at the model's sampling height):
    /// separable 3D interpolation across `BLEND_REACH` (XY) and `BLEND_Z` (Z)
    /// over lit probes within `BLEND_STOREY`. `None` when no such probe is near.
    pub fn blend(&self, at: Vec3) -> Option<ProbeSample> {
        let mut sum = [Vec3::ZERO; 6];
        let mut direct_scale = 0.0;
        let mut sun = 0.0;
        let mut sun2 = 0.0;
        let mut weight = 0.0;
        for (probe, across) in self.across(at) {
            let dz = (probe.at.z - at.z).abs();
            if dz >= BLEND_STOREY {
                continue;
            }
            let w_xy = (1.0 - across / BLEND_REACH).powi(2).max(1e-4);
            let w_z = (1.0 - dz / BLEND_Z).clamp(0.0, 1.0);
            let w = w_xy * w_z.max(1e-3);
            for (sum, light) in sum.iter_mut().zip(probe.light) {
                *sum += light * w;
            }
            direct_scale += probe.direct_scale * w;
            sun += probe.sun * w;
            sun2 += probe.sun2 * w;
            weight += w;
        }
        (weight > 0.0).then(|| ProbeSample {
            light: sum.map(|light| light / weight),
            direct_scale: direct_scale / weight,
            sun: sun / weight,
            sun2: sun2 / weight,
            hybrid: self.hybrid,
            rescued: self.rescued,
        })
    }

    /// The lit probes less than `BLEND_REACH` across the floor from `at`
    /// (game space), at any height, each with that distance.
    fn across(&self, at: Vec3) -> impl Iterator<Item = (&Probe, f32)> {
        let (x, y) = grid_key(at);
        let span = (BLEND_REACH / SPACING).ceil() as i32;
        (-span..=span)
            .flat_map(move |dx| (-span..=span).map(move |dy| (x + dx, y + dy)))
            .filter_map(|cell| self.grid.get(&cell))
            .flatten()
            .map(|&index| &self.probes[index as usize])
            .filter(|probe| probe.lit)
            .map(move |probe| (probe, probe.at.truncate().distance(at.truncate())))
            .filter(|&(_, across)| across < BLEND_REACH)
    }

    /// The light at `at` (game space) as `blend` reads it, with `at`'s
    /// height first held between the lowest and the highest of the lit
    /// probes within reach across the floor. Smoke 4 m up in a hall then
    /// takes the hall's light from the probes under it. `None` when no lit
    /// probe is within reach across the floor.
    pub fn blend_in_layer(&self, at: Vec3) -> Option<ProbeSample> {
        let (low, high) = self.across(at).map(|(probe, _)| probe.at.z).fold(
            None,
            |range: Option<(f32, f32)>, z| {
                Some(range.map_or((z, z), |(low, high)| (low.min(z), high.max(z))))
            },
        )?;
        self.blend(at.with_z(at.z.clamp(low, high)))
    }
}

/// Why a model keeps the area's flat ambient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// The area has no probes (no lightmapped room mesh).
    NoProbes,
    /// The model stands in no room.
    Outside,
    /// No probe with light is near it, in its room or a room linked with it.
    NoneNear,
}

/// An area's probes, made when it loads (`bake`).
#[derive(Default)]
pub struct AreaProbes {
    /// One entry per room, as `LoadedScene::rooms`. Empty for an area with
    /// no probes.
    pub rooms: Vec<RoomProbes>,
    /// How long the bake took (ms).
    pub bake_ms: f64,
    /// The room triangles the rays can meet: lightmapped ones, and the
    /// other opaque ones, which are drawn at full light.
    pub lightmapped: usize,
    pub unlit: usize,
    /// The baked light of each placeable that the bake lit, by its model's
    /// number in the scene (`placeable_light`). Empty but under the baked
    /// trial with a bake that holds it.
    pub placeables: BTreeMap<usize, std::sync::Arc<crate::placeable_light::BakedPlaceable>>,
    /// True when loaded from `probes-hybrid.txt` (indirect-only 3D probes +
    /// live direct fitted lights & suns).
    pub hybrid: bool,
}

impl AreaProbes {
    /// These probes with the light of `baked`, the same bake's for another
    /// light. A room without any there keeps its own.
    pub fn relit(
        &self,
        rooms: &[RoomView],
        baked: Vec<BakedProbe>,
        placeables: BTreeMap<usize, std::sync::Arc<crate::placeable_light::BakedPlaceable>>,
    ) -> AreaProbes {
        let mut found: Vec<Vec<Probe>> = vec![Vec::new(); rooms.len()];
        for probe in baked {
            if let Some(room) =
                (rooms.iter()).position(|room| room.name.eq_ignore_ascii_case(&probe.room))
            {
                found[room].push(probe.placed());
            }
        }
        let rooms = (found.into_iter().zip(&self.rooms))
            .map(|(probes, before)| match probes.is_empty() {
                true => RoomProbes::new(before.probes.clone())
                    .with_hybrid(before.hybrid)
                    .with_rescued(before.rescued),
                false => RoomProbes::new(probes).with_hybrid(self.hybrid),
            })
            .collect();
        AreaProbes {
            rooms,
            placeables,
            ..*self
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rooms.iter().all(|room| room.probes.is_empty())
    }

    /// The mean light from above and from below in each room, from the bake's
    /// probes. A room without probes of its own takes the mean of the area's.
    /// Only a hybrid bake has them: its probes hold linear light without the
    /// suns, so the light from above is the sky's outdoors and the ceiling's
    /// and the windows' in a closed room.
    pub fn sides(&self) -> [GpuSides; VIS_ROOMS] {
        if !self.hybrid {
            return [GpuSides::default(); VIS_ROOMS];
        }
        let sum = |room: &RoomProbes| {
            room.probes
                .iter()
                .fold([Vec3::ZERO; 2], |[above, below], probe| {
                    [above + probe.light[2], below + probe.light[3]]
                })
        };
        let sides = |[above, below]: [Vec3; 2], count: usize| {
            if count == 0 {
                return GpuSides::default();
            }
            GpuSides {
                above: (above / count as f32).extend(1.0),
                below: (below / count as f32).extend(0.0),
            }
        };
        let own: Vec<([Vec3; 2], usize)> = self
            .rooms
            .iter()
            .map(|room| match room.hybrid {
                true => (sum(room), room.probes.len()),
                false => ([Vec3::ZERO; 2], 0),
            })
            .collect();
        let (all, count) = own.iter().fold(
            ([Vec3::ZERO; 2], 0),
            |(all, count), ([above, below], more)| {
                ([all[0] + *above, all[1] + *below], count + more)
            },
        );
        let area = sides(all, count);
        std::array::from_fn(|room| match own.get(room) {
            Some(&(light, count)) if count > 0 => sides(light, count),
            _ => area,
        })
    }

    /// The light at `at` (game space) in room `room`. When the room has no
    /// probe near, the rooms linked with it are tried in turn
    /// (`fight_rooms::linked`). The light of one room never blends with
    /// another's, so it does not leak through a wall.
    pub fn light_at(
        &self,
        rooms: &[RoomView],
        room: Option<usize>,
        at: Vec3,
    ) -> Result<ProbeSample, Fallback> {
        self.read(rooms, room, |probes| probes.blend(at))
    }

    /// The light at `at` (game space) in room `room`, as `light_at` finds
    /// it, with each room's probes read by `RoomProbes::blend_in_layer`.
    pub fn layer_light_at(
        &self,
        rooms: &[RoomView],
        room: Option<usize>,
        at: Vec3,
    ) -> Result<ProbeSample, Fallback> {
        self.read(rooms, room, |probes| probes.blend_in_layer(at))
    }

    /// What `read` reads in room `room`, else in the first room linked with
    /// it that has an answer (`light_at`).
    fn read(
        &self,
        rooms: &[RoomView],
        room: Option<usize>,
        read: impl Fn(&RoomProbes) -> Option<ProbeSample>,
    ) -> Result<ProbeSample, Fallback> {
        if self.is_empty() {
            return Err(Fallback::NoProbes);
        }
        let room = room.ok_or(Fallback::Outside)?;
        if let Some(light) = self.rooms.get(room).and_then(&read) {
            return Ok(light);
        }
        (0..rooms.len().min(self.rooms.len()))
            .filter(|&other| other != room && crate::fight_rooms::linked(rooms, room, other))
            .find_map(|other| read(&self.rooms[other]))
            .ok_or(Fallback::NoneNear)
    }
}

/// How much of a sun's light reaches a particle: the mean of how squarely
/// the six sides of `AXES` face the sun's way. The shader takes the same
/// mean for a surface with no normal (`probe_light`).
fn sun_on_particle(way: Vec3, colour: Vec3, share: f32) -> Vec3 {
    colour * (way.abs().element_sum() / 6.0) * share
}

/// The room's light on a particle at `at` (game space) in room `room`, as
/// one colour that multiplies the particle's vertex colour. It is `None`
/// when no probe with light is within reach across the floor, and the
/// particle then keeps the area's flat ambient (`particle_light`). A
/// particle above or below the probes takes the light of the probes under
/// or over it (`RoomProbes::blend_in_layer`).
///
/// The colour is a light level, on the scale the shader's `lighting` and
/// the rooms' lightmaps use, the same scale as a particle's vertex colour.
/// The shader decodes a vertex colour with a power of 2.2, which turns a
/// product of levels into the product of their linear lights. So the
/// level is multiplied into the vertex colour as it is.
///
/// The six sides of the probes' light are averaged, since a particle faces
/// no side. The lamps stay in that light. A character has half of each
/// lamp taken out (`without_lamps`) because the shader adds the lamps to
/// it, and the shader adds no lamp to a particle. Probes the game makes
/// itself hold their level as the lightmaps store it, sun included. Under
/// the baked trial the shader doubles a probe's stored level
/// (`stored_fill::GAIN`). Probes that hold linear light without the sun
/// (a legacy bake's `probes-sun.txt`, and Phase 3 hybrid probes) take the sun's light added as
/// `odyssey.wesl` adds it to a surface with no normal. Their sum is turned
/// into a level by the bake's curve (`stored_fill::level_of`), or for a
/// hybrid probe by the power 1 / 2.2, as the shader does. A hybrid probe's
/// light has none of the fitted lights' direct light, which the shader
/// adds to a character and which a particle does not get. The level is
/// held between `rules::lighting::particles::LEAST` and `MOST`.
pub fn particle_light(
    probes: &AreaProbes,
    (rooms, room): (&[RoomView], Option<usize>),
    at: Vec3,
    (sky, lamps): (&SkyNow, &[GpuLight]),
    baked: bool,
) -> Option<Vec3> {
    let sample = probes.layer_light_at(rooms, room, at).ok()?;
    let mean = sample.light.iter().copied().sum::<Vec3>() / AXES.len() as f32;
    let baked_suns = sky.suns(Reader::Particles);
    let level = if probes.hybrid && sample.hybrid {
        let suns = sky.suns_or(Reader::Particles, lamps);
        let share = |sun: Option<Sun>, share: f32| {
            sun.map_or(Vec3::ZERO, |sun| {
                sun_on_particle(sun.way, sun.colour, share)
            })
        };
        let linear =
            mean.max(Vec3::ZERO) + share(suns.first, sample.sun) + share(suns.second, sample.sun2);
        linear.min(Vec3::ONE).powf(1.0 / crate::stored_fill::GAMMA)
    } else if let Some(sun) = baked_suns.first.filter(|_| {
        baked_suns.curve.is_some_and(|curve| curve.x > 0.01) && !(probes.hybrid && !sample.hybrid)
    }) {
        crate::stored_fill::level_of(mean + sun_on_particle(sun.way, sun.colour, sample.sun))
    } else if baked {
        mean * crate::stored_fill::GAIN
    } else {
        mean
    };
    Some(level.clamp(
        Vec3::splat(rules::lighting::particles::LEAST),
        Vec3::splat(rules::lighting::particles::MOST),
    ))
}

/// A lightmap's texels at a small mip level, as stored (gamma-encoded),
/// for the bake. A `.klm` lightmap's linear texels are turned into the
/// levels a PNG bake would store (`Pixels::of`).
pub struct Pixels {
    width: usize,
    height: usize,
    rgb: Vec<Vec3>,
    clamp: bool,
}

impl Pixels {
    /// One texel of `colour`.
    pub fn flat(colour: Vec3) -> Pixels {
        Pixels {
            width: 1,
            height: 1,
            rgb: vec![colour],
            clamp: false,
        }
    }

    /// `texture`'s first level no larger than `MIP_SIDE`, decoded. `None`
    /// when that level does not decode.
    fn of(texture: &TextureIr, most: usize) -> Option<Pixels> {
        let size = |level: usize| {
            (
                (texture.width as usize >> level).max(1),
                (texture.height as usize >> level).max(1),
            )
        };
        let level = (0..texture.mips.len())
            .find(|&level| {
                let (w, h) = size(level);
                w.max(h) <= most
            })
            .or(texture.mips.len().checked_sub(1))?;
        let (width, height) = size(level);
        let data = &texture.mips[level];
        let bytes = |rgba: Vec<u8>| -> Vec<Vec3> {
            (rgba.as_chunks::<4>().0.iter())
                .take(width * height)
                .map(|&[r, g, b, _]| Vec3::new(r.into(), g.into(), b.into()) / 255.0)
                .collect()
        };
        let rgb = match texture.encoding {
            Encoding::Rgba8 => bytes((data.len() >= width * height * 4).then(|| data.clone())?),
            // A `.klm` lightmap holds linear light at its whole level. A PNG
            // bake stores the eased level at 1 / `GAIN`, and the shader
            // multiplies the probes made from either by `BAKED_GAIN_PROBES`.
            // So a `.klm` texel is stored here as a PNG bake would store it.
            // The eased level never passes `KNEE + OVER`, so after the
            // division by `GAIN` it stays below 1 and no light is clipped.
            Encoding::Rgba16Float => {
                use crate::stored_fill::{GAIN, level_of};
                (asset_odyssey::lightmap::decode_rgba16f_f32(data, width, height)?.into_iter())
                    .map(|[r, g, b, _]| level_of(Vec3::new(r, g, b)) / GAIN)
                    .collect()
            }
            Encoding::Bc1 | Encoding::Bc1Holes => bytes(dxt::decode(data, width, height, false)?),
            Encoding::Bc3 => bytes(dxt::decode(data, width, height, true)?),
        };
        (rgb.len() == width * height).then_some(Pixels {
            width,
            height,
            rgb,
            clamp: texture.facts.clamp,
        })
    }

    /// The colour at `uv`, read between the four nearest texels, as the
    /// GPU's sampler reads it (rows in stored order, repeating unless the
    /// texture clamps).
    fn sample(&self, uv: Vec2) -> Vec3 {
        let x = uv.x * self.width as f32 - 0.5;
        let y = uv.y * self.height as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let texel = |tx: i64, ty: i64| {
            let (w, h) = (self.width as i64, self.height as i64);
            let (tx, ty) = if self.clamp {
                (tx.clamp(0, w - 1), ty.clamp(0, h - 1))
            } else {
                (tx.rem_euclid(w), ty.rem_euclid(h))
            };
            self.rgb[(ty * w + tx) as usize]
        };
        let (x0, y0) = (x0 as i64, y0 as i64);
        let top = texel(x0, y0).lerp(texel(x0 + 1, y0), fx);
        let bottom = texel(x0, y0 + 1).lerp(texel(x0 + 1, y0 + 1), fx);
        top.lerp(bottom, fy)
    }
}

/// A room triangle the probes' rays may meet (game space): its corners,
/// its lightmap and its texture (indices into the bake's `Pixels`) with
/// their texture coordinates, and its self-illumination. A room mesh
/// without a lightmap is drawn in the light of its self-illumination
/// (`crate::lights::Lighting::room_flat`). The few lamps of dynamic type 1 that
/// would add to it are left out here.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub corners: [Vec3; 3],
    pub uv: [Vec2; 3],
    pub lightmap: Option<usize>,
    pub texture: Option<usize>,
    pub texture_uv: [Vec2; 3],
    pub glow: Vec3,
}

impl Surface {
    /// The colour the screen shows at the point `(u, v)` of the triangle:
    /// its texture times its light (the lightmap plus its own glow, at most
    /// full), on the stored values as the shader multiplies them.
    fn drawn(&self, maps: &[Pixels], (u, v): (f32, f32)) -> Vec3 {
        let at = |[a, b, c]: [Vec2; 3]| a * (1.0 - u - v) + b * u + c * v;
        let baked = self
            .lightmap
            .map_or(Vec3::ZERO, |map| maps[map].sample(at(self.uv)));
        let light = (self.glow + baked).min(Vec3::ONE);
        let texture = self
            .texture
            .map_or(Vec3::ONE, |map| maps[map].sample(at(self.texture_uv)));
        texture * light
    }
}

/// Where a ray met a surface: which one, how far along the ray, and the
/// point's place in the triangle.
struct Hit {
    surface: u32,
    t: f32,
    u: f32,
    v: f32,
}

/// The level's surfaces, each with the way its front faces, in a grid of
/// cells to find the ones along a ray. `kjk room-light-fit` casts its rays
/// with it too.
pub struct Level<'s, T = Surface> {
    surfaces: &'s [T],
    /// Each triangle's front (`(b − a) × (c − a)`, as the games wind a
    /// face drawn from its front), taken from its corners: some models
    /// store no normals.
    facing: Vec<Vec3>,
    cells: HashMap<IVec3, Vec<u32>>,
}

fn cell_of(at: Vec3) -> IVec3 {
    (at / CELL).floor().as_ivec3()
}

/// A triangle that `Level` can cast rays at.
pub trait Triangle {
    fn corners(&self) -> [Vec3; 3];
}

impl Triangle for Surface {
    fn corners(&self) -> [Vec3; 3] {
        self.corners
    }
}

impl Triangle for [Vec3; 3] {
    fn corners(&self) -> [Vec3; 3] {
        *self
    }
}

impl<'s, T: Triangle> Level<'s, T> {
    /// The grid of `surfaces`, over the box from `least` to `most` alone:
    /// no ray reaches past it. A backdrop's triangles span hundreds of
    /// metres (the space outside the Ebon Hawk's cockpit), and the cells
    /// they would fill outside the box cost seconds.
    pub fn new(surfaces: &'s [T], (least, most): (Vec3, Vec3)) -> Level<'s, T> {
        let mut cells: HashMap<IVec3, Vec<u32>> = HashMap::new();
        let mut facing = Vec::with_capacity(surfaces.len());
        for (index, surface) in surfaces.iter().enumerate() {
            let [a, b, c] = surface.corners();
            facing.push((b - a).cross(c - a).normalize_or_zero());
            let (low, high) = (a.min(b).min(c), a.max(b).max(c));
            if low.cmpgt(most).any() || high.cmplt(least).any() {
                continue;
            }
            let (low, high) = (cell_of(low.max(least)), cell_of(high.min(most)));
            for x in low.x..=high.x {
                for y in low.y..=high.y {
                    for z in low.z..=high.z {
                        cells
                            .entry(IVec3::new(x, y, z))
                            .or_default()
                            .push(index as u32);
                    }
                }
            }
        }
        Level {
            surfaces,
            facing,
            cells,
        }
    }

    /// The nearest surface the ray from `from` along `direction` (a unit
    /// vector) meets within `reach`, as its index among the surfaces and its
    /// distance.
    pub fn first_hit(&self, from: Vec3, direction: Vec3, reach: f32) -> Option<(usize, f32)> {
        self.cast(from, direction, reach)
            .map(|hit| (hit.surface as usize, hit.t))
    }

    /// As `first_hit`, with the point's weights for the surface's second and
    /// third corners. `kjk detail-bake` reads the surface's lightmap there.
    pub fn first_hit_at(
        &self,
        from: Vec3,
        direction: Vec3,
        reach: f32,
    ) -> Option<(usize, f32, f32, f32)> {
        self.cast(from, direction, reach)
            .map(|hit| (hit.surface as usize, hit.t, hit.u, hit.v))
    }

    /// The nearest surface the ray from `from` along `direction` (a unit
    /// vector) meets within `reach`. It walks the grid cell by cell along
    /// the ray and stops once a hit lies inside the cell it has reached.
    fn cast(&self, from: Vec3, direction: Vec3, reach: f32) -> Option<Hit> {
        let mut cell = cell_of(from);
        let step = IVec3::new(
            direction.x.partial_cmp(&0.0).map_or(0, |o| o as i32),
            direction.y.partial_cmp(&0.0).map_or(0, |o| o as i32),
            direction.z.partial_cmp(&0.0).map_or(0, |o| o as i32),
        );
        let boundary = |axis: usize| {
            let edge = (cell[axis] + i32::from(step[axis] > 0)) as f32 * CELL;
            if step[axis] == 0 {
                f32::INFINITY
            } else {
                (edge - from[axis]) / direction[axis]
            }
        };
        let mut next = Vec3::new(boundary(0), boundary(1), boundary(2));
        let delta = Vec3::new(
            CELL / direction.x.abs(),
            CELL / direction.y.abs(),
            CELL / direction.z.abs(),
        );
        let mut best: Option<Hit> = None;
        loop {
            for &index in self.cells.get(&cell).into_iter().flatten() {
                if let Some((t, u, v)) =
                    ray_hit_uv(from, direction, &self.surfaces[index as usize].corners())
                    && t <= reach
                    && best.as_ref().is_none_or(|hit| t < hit.t)
                {
                    best = Some(Hit {
                        surface: index,
                        t,
                        u,
                        v,
                    });
                }
            }
            let exit = next.min_element();
            if best.as_ref().is_some_and(|hit| hit.t <= exit) || exit > reach {
                return best;
            }
            let axis = if next.x == exit {
                0
            } else if next.y == exit {
                1
            } else {
                2
            };
            cell[axis] += step[axis];
            next[axis] += delta[axis];
        }
    }
}

/// Where along `direction` from `origin` the ray meets `triangle`, and the
/// point's weights for its second and third corners (Möller–Trumbore), on
/// either face. As `shadows::ray_hit`, with the weights.
fn ray_hit_uv(origin: Vec3, direction: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<(f32, f32, f32)> {
    let (ab, ac) = (*b - *a, *c - *a);
    let p = direction.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-8 {
        return None;
    }
    let to_origin = origin - *a;
    let u = to_origin.dot(p) / det;
    let q = to_origin.cross(ab);
    let v = direction.dot(q) / det;
    let t = ac.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-4).then_some((t, u, v))
}

/// The light arriving at `at` (game space) on a surface facing each of
/// `AXES`. The light from above is the lightmap of the floor under it. Each
/// other side takes what it sees: the drawn colour of the room surfaces
/// whose fronts face it.
fn light_probe(level: &Level, maps: &[Pixels], at: Vec3) -> Probe {
    let mut light = [Vec3::ZERO; 6];
    let mut found = [false; 6];
    for (slot, axis) in AXES.iter().enumerate() {
        let facing = to_game(*axis);
        let from_floor = slot == FROM_ABOVE;
        let (cast, reach) = if from_floor {
            (-facing, FLOOR_REACH)
        } else {
            (facing, SIGHT_REACH)
        };
        let (side, across) = cast.any_orthonormal_pair();
        let (lean_cos, lean_sin) = (RAY_LEAN.cos(), RAY_LEAN.sin());
        let rays = [
            (cast, 1.0),
            (cast * lean_cos + side * lean_sin, lean_cos),
            (cast * lean_cos - side * lean_sin, lean_cos),
            (cast * lean_cos + across * lean_sin, lean_cos),
            (cast * lean_cos - across * lean_sin, lean_cos),
        ];
        let mut sum = Vec3::ZERO;
        let mut weight = 0.0;
        for (direction, lean) in rays {
            let Some(hit) = level.cast(at, direction, reach) else {
                continue;
            };
            let surface = &level.surfaces[hit.surface as usize];
            let front = level.facing[hit.surface as usize];
            let (colour, w) = if from_floor {
                // The floor's front faces up, and its lightmap is the
                // light arriving on it from above.
                let Some(map) = surface.lightmap else {
                    continue;
                };
                if front.dot(facing) < FACING_LEAST {
                    continue;
                }
                let [a, b, c] = surface.uv;
                let uv = a * (1.0 - hit.u - hit.v) + b * hit.u + c * hit.v;
                (maps[map].sample(uv), lean / (1.0 + hit.t * 0.5))
            } else {
                // The side sees what turns its front to the probe.
                if front.dot(direction) > -FACING_LEAST {
                    continue;
                }
                (surface.drawn(maps, (hit.u, hit.v)), lean)
            };
            sum += colour * w;
            weight += w;
        }
        if weight > 0.0 {
            light[slot] = sum / weight;
            found[slot] = true;
        }
    }
    // A side that saw nothing takes the mean of the sides that did. When
    // no side saw anything, they take a share of the light from above, and
    // the light from above, when the floor gave none, the sides' mean.
    let seen: Vec<Vec3> = (0..6)
        .filter(|&slot| slot != FROM_ABOVE && found[slot])
        .map(|slot| light[slot])
        .collect();
    let seen_mean = (!seen.is_empty()).then(|| seen.iter().sum::<Vec3>() / seen.len() as f32);
    let above = found[FROM_ABOVE].then_some(light[FROM_ABOVE]);
    for slot in 0..6 {
        if found[slot] {
            continue;
        }
        light[slot] = if slot == FROM_ABOVE {
            seen_mean.unwrap_or(Vec3::ZERO)
        } else {
            seen_mean
                .or(above.map(|above| above * UNSEEN_SHARE))
                .unwrap_or(Vec3::ZERO)
        };
    }
    Probe {
        at,
        light,
        lit: found.iter().any(|found| *found),
        direct_scale: 0.0,
        sun: 0.0,
        sun2: 0.0,
    }
}

/// Where a room's probes stand (game space): on a grid `SPACING` apart,
/// `PROBE_HEIGHT` above each walkable floor under a grid point. A floor
/// small enough to hold no grid point gets one probe over the middle of
/// its largest triangle.
fn probe_places(floor: &[[[f32; 3]; 3]]) -> Vec<Vec3> {
    let corners = floor
        .iter()
        .flatten()
        .map(|corner| Vec3::from_array(*corner));
    let Some((low, high)) = corners.fold(None, |span: Option<(Vec3, Vec3)>, corner| {
        Some(span.map_or((corner, corner), |(low, high)| {
            (low.min(corner), high.max(corner))
        }))
    }) else {
        return Vec::new();
    };
    let mut places = Vec::new();
    let (x0, x1) = (
        (low.x / SPACING).ceil() as i32,
        (high.x / SPACING).floor() as i32,
    );
    let (y0, y1) = (
        (low.y / SPACING).ceil() as i32,
        (high.y / SPACING).floor() as i32,
    );
    for gx in x0..=x1 {
        for gy in y0..=y1 {
            let (x, y) = (gx as f32 * SPACING, gy as f32 * SPACING);
            let mut heights: Vec<f32> = floor
                .iter()
                .filter_map(|[a, b, c]| crate::scene::height_at(*a, *b, *c, x, y))
                .collect();
            heights.sort_by(f32::total_cmp);
            heights.dedup_by(|a, b| (*a - *b).abs() < BLEND_STOREY);
            places.extend(
                heights
                    .into_iter()
                    .map(|z| Vec3::new(x, y, z + PROBE_HEIGHT)),
            );
        }
    }
    if places.is_empty() {
        let area = |[a, b, c]: &[[f32; 3]; 3]| {
            let [a, b, c] = [a, b, c].map(|p| Vec3::from_array(*p));
            (b - a).cross(c - a).length()
        };
        if let Some(largest) = floor.iter().max_by(|a, b| area(a).total_cmp(&area(b))) {
            let middle = largest.iter().map(|p| Vec3::from_array(*p)).sum::<Vec3>() / 3.0;
            places.push(middle + Vec3::Z * PROBE_HEIGHT);
        }
    }
    places
}

/// The probes of rooms whose walkable floors are `floors`, from the level's
/// `surfaces` and their lightmaps `maps`. The probes are shared among the
/// machine's threads.
pub fn bake_rooms(
    floors: &[&[[[f32; 3]; 3]]],
    surfaces: &[Surface],
    maps: &[Pixels],
) -> Vec<RoomProbes> {
    let places: Vec<(usize, Vec3)> = floors
        .iter()
        .enumerate()
        .flat_map(|(room, floor)| probe_places(floor).into_iter().map(move |at| (room, at)))
        .collect();
    let Some(reached) = places
        .iter()
        .fold(None, |span: Option<(Vec3, Vec3)>, (_, at)| {
            Some(span.map_or((*at, *at), |(low, high)| (low.min(*at), high.max(*at))))
        })
    else {
        return floors.iter().map(|_| RoomProbes::default()).collect();
    };
    let margin = Vec3::splat(SIGHT_REACH.max(FLOOR_REACH) + CELL);
    let level = Level::new(surfaces, (reached.0 - margin, reached.1 + margin));
    const CHUNK: usize = 64;
    let default_threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(places.len().div_ceil(CHUNK))
        .max(1);
    let (threads, _permits) = rules::task_budget::acquire_workers(default_threads);
    let taken = AtomicUsize::new(0);
    let inherited = rules::task_budget::current();
    let mut lit: Vec<(usize, Probe)> = if threads <= 1 {
        let mut out = Vec::with_capacity(places.len());
        for &(room, at) in &places {
            if rules::task_budget::is_cancelled() {
                break;
            }
            out.push((room, light_probe(&level, maps, at)));
        }
        out
    } else {
        let taken_ref = &taken;
        let places_ref = &places;
        let level_ref = &level;
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    let inherited = inherited.clone();
                    scope.spawn(move || {
                        let _guard = inherited
                            .as_ref()
                            .map(rules::task_budget::TaskBudget::enter);
                        let mut out = Vec::new();
                        loop {
                            if rules::task_budget::is_cancelled() {
                                return out;
                            }
                            let first = taken_ref.fetch_add(CHUNK, Ordering::Relaxed);
                            if first >= places_ref.len() {
                                return out;
                            }
                            for &(room, at) in
                                &places_ref[first..(first + CHUNK).min(places_ref.len())]
                            {
                                if rules::task_budget::is_cancelled() {
                                    return out;
                                }
                                out.push((room, light_probe(level_ref, maps, at)));
                            }
                        }
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().expect("a probe's thread does not panic"))
                .collect()
        })
    };
    lit.sort_by_key(|a| a.0);
    let mut rooms: Vec<Vec<Probe>> = vec![Vec::new(); floors.len()];
    for (room, probe) in lit {
        rooms[room].push(probe);
    }
    rooms.into_iter().map(RoomProbes::new).collect()
}

/// An area's probes, from its rooms' models among `models`, their floors,
/// and their textures and lightmaps among `textures`. A room mesh counts as
/// lightmapped by the spawner's rule (`scene`): its lightmap loaded and one
/// lightmap coordinate per vertex. Other opaque room meshes are seen at
/// full light, as they are drawn; a see-through one, or one the spawner
/// does not draw, is left out. An area with no lightmapped room mesh (the
/// Dune Sea) gets no probes.
pub fn bake(
    models: &[Placed],
    rooms: &[RoomView],
    textures: &BTreeMap<String, TextureIr>,
    baked: Option<Vec<BakedProbe>>,
    hybrid: bool,
) -> AreaProbes {
    let started = Instant::now();
    let mut maps: Vec<Pixels> = Vec::new();
    let mut map_of: HashMap<&str, Option<usize>> = HashMap::new();
    let mut surfaces = Vec::new();
    for room in rooms {
        let Some(placed) = room.model.and_then(|model| models.get(model)) else {
            continue;
        };
        let frame = crate::scene::placement(placed);
        for mesh in placed.ir.meshes.iter().filter(|mesh| mesh.skin.is_none()) {
            let loaded = |name: &Option<String>| {
                name.as_deref()
                    .and_then(|name| textures.get_key_value(name))
            };
            let diffuse = loaded(&mesh.texture);
            let lightmap = loaded(&mesh.lightmap);
            if diffuse.is_none() && lightmap.is_none() {
                continue;
            }
            let facts: Vec<_> = [diffuse, lightmap]
                .into_iter()
                .flatten()
                .map(|(_, texture)| &texture.facts)
                .collect();
            let drawn = crate::surface::surface(
                (mesh.transparency_hint, false),
                mesh.alpha,
                (diffuse.map(|(_, texture)| &texture.facts), &facts),
            );
            if !drawn.is_opaque() {
                continue;
            }
            let vertices = mesh.positions.len();
            let map = (mesh.uv2.len() == vertices)
                .then_some(lightmap)
                .flatten()
                .and_then(|found| pixels_of(found, (&mut map_of, &mut maps)));
            let texture = (mesh.uv1.len() == vertices)
                .then_some(diffuse)
                .flatten()
                .and_then(|found| pixels_of(found, (&mut map_of, &mut maps)));
            let node = frame * crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let corner = |index: u32| {
                let index = index as usize;
                let at = node.transform_point3(Vec3::from_array(*mesh.positions.get(index)?));
                let uv = map.map_or(Vec2::ZERO, |_| Vec2::from_array(mesh.uv2[index]));
                let texture_uv = texture.map_or(Vec2::ZERO, |_| Vec2::from_array(mesh.uv1[index]));
                Some((at, uv, texture_uv))
            };
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let (Some(a), Some(b), Some(c)) = (corner(a), corner(b), corner(c)) else {
                    continue;
                };
                surfaces.push(Surface {
                    corners: [a.0, b.0, c.0],
                    uv: [a.1, b.1, c.1],
                    lightmap: map,
                    texture,
                    texture_uv: [a.2, b.2, c.2],
                    glow: Vec3::from_array(mesh.self_illum),
                });
            }
        }
    }
    let lightmapped = surfaces.iter().filter(|s| s.lightmap.is_some()).count();
    let unlit = surfaces.len() - lightmapped;
    let rooms = if let Some(baked) = baked {
        // The bake's probes hold the light arriving at them from its lamps,
        // its sun and its sky, the light on each side as a surface facing
        // that way takes it. The lightmaps hold what leaves the walls, so a
        // model in the open missed the sun on its sides: the Rakatan chair
        // of unk_m44ac was 0.50 of its floor under the bake and 0.69 today.
        let mut probes: Vec<Vec<Probe>> = vec![Vec::new(); rooms.len()];
        for probe in baked {
            if let Some(room) = rooms
                .iter()
                .position(|room| room.name.eq_ignore_ascii_case(&probe.room))
            {
                probes[room].push(probe.placed());
            }
        }
        let mut result: Vec<RoomProbes> = probes
            .into_iter()
            .map(|list| RoomProbes::new(list).with_hybrid(hybrid))
            .collect();
        if lightmapped > 0 {
            let fallback_indices: Vec<usize> = result
                .iter()
                .enumerate()
                .filter_map(|(i, rp)| {
                    (rp.probes.is_empty() && !rooms[i].floor.is_empty()).then_some(i)
                })
                .collect();
            if !fallback_indices.is_empty() {
                let fallback_floors: Vec<&[[[f32; 3]; 3]]> = fallback_indices
                    .iter()
                    .map(|&i| &rooms[i].floor[..])
                    .collect();
                let mut rebuilt = bake_rooms(&fallback_floors, &surfaces, &maps);
                for (&room_idx, rp) in fallback_indices.iter().zip(rebuilt.drain(..)) {
                    result[room_idx] = rp.with_hybrid(false).with_rescued(true);
                }
            }
        }
        result
    } else if lightmapped == 0 {
        Vec::new()
    } else {
        let floors: Vec<&[[[f32; 3]; 3]]> = rooms.iter().map(|room| &room.floor[..]).collect();
        bake_rooms(&floors, &surfaces, &maps)
    };
    AreaProbes {
        rooms,
        bake_ms: started.elapsed().as_secs_f64() * 1000.0,
        lightmapped,
        unlit,
        placeables: BTreeMap::new(),
        hybrid: false,
    }
}

#[derive(Serialize, Deserialize)]
struct CachedProbe {
    at: [f32; 3],
    light: [[f32; 3]; 6],
    lit: bool,
    direct_scale: f32,
    sun: f32,
    sun2: f32,
}

#[derive(Serialize, Deserialize)]
struct CachedAreaProbes {
    rooms: Vec<Vec<CachedProbe>>,
    lightmapped: usize,
    unlit: usize,
}

fn cache_key(
    area: &str,
    models: &[Placed],
    rooms: &[RoomView],
    textures: &BTreeMap<String, TextureIr>,
) -> store::Key {
    let mut hasher = blake3::Hasher::new();
    let feed_str = |h: &mut blake3::Hasher, s: &str| {
        h.update(&(s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    };
    let feed_f32s = |h: &mut blake3::Hasher, nums: &[f32]| {
        for n in nums {
            h.update(&n.to_bits().to_le_bytes());
        }
    };
    feed_str(&mut hasher, &area.to_ascii_lowercase());
    feed_f32s(
        &mut hasher,
        &[
            SPACING,
            PROBE_HEIGHT,
            FLOOR_REACH,
            SIGHT_REACH,
            RAY_LEAN,
            FACING_LEAST,
            UNSEEN_SHARE,
        ],
    );

    let mut used_textures = BTreeSet::new();

    hasher.update(&(rooms.len() as u64).to_le_bytes());
    for room in rooms {
        hasher.update(&(room.floor.len() as u64).to_le_bytes());
        for tri in &room.floor {
            for corner in tri {
                feed_f32s(&mut hasher, corner);
            }
        }
        let Some(placed) = room.model.and_then(|model| models.get(model)) else {
            hasher.update(&[0]);
            continue;
        };
        hasher.update(&[1]);
        let frame = crate::scene::placement(placed);
        feed_f32s(&mut hasher, &frame.to_cols_array());
        hasher.update(&(placed.ir.meshes.len() as u64).to_le_bytes());
        for mesh in placed.ir.meshes.iter().filter(|m| m.skin.is_none()) {
            feed_str(&mut hasher, mesh.texture.as_deref().unwrap_or(""));
            feed_str(&mut hasher, mesh.lightmap.as_deref().unwrap_or(""));
            if let Some(t) = mesh.texture.as_deref() {
                used_textures.insert(t);
            }
            if let Some(l) = mesh.lightmap.as_deref() {
                used_textures.insert(l);
            }
            hasher.update(&mesh.transparency_hint.to_le_bytes());
            hasher.update(&mesh.alpha.to_bits().to_le_bytes());
            feed_f32s(&mut hasher, &mesh.self_illum);
            let node = &placed.ir.nodes[mesh.node].world;
            for row in node {
                feed_f32s(&mut hasher, row);
            }
            hasher.update(&(mesh.positions.len() as u64).to_le_bytes());
            for pos in &mesh.positions {
                feed_f32s(&mut hasher, pos);
            }
            hasher.update(&(mesh.uv1.len() as u64).to_le_bytes());
            for uv in &mesh.uv1 {
                feed_f32s(&mut hasher, uv);
            }
            hasher.update(&(mesh.uv2.len() as u64).to_le_bytes());
            for uv in &mesh.uv2 {
                feed_f32s(&mut hasher, uv);
            }
            hasher.update(&(mesh.indices.len() as u64).to_le_bytes());
            for idx in &mesh.indices {
                hasher.update(&idx.to_le_bytes());
            }
        }
    }

    hasher.update(&(used_textures.len() as u64).to_le_bytes());
    for name in used_textures {
        feed_str(&mut hasher, name);
        let Some(tex) = textures.get(name) else {
            hasher.update(&[0]);
            continue;
        };
        hasher.update(&[1]);
        hasher.update(&tex.width.to_le_bytes());
        hasher.update(&tex.height.to_le_bytes());
        hasher.update(&[match tex.encoding {
            Encoding::Rgba8 => 0,
            Encoding::Bc1 => 1,
            Encoding::Bc1Holes => 2,
            Encoding::Bc3 => 3,
            Encoding::Rgba16Float => 4,
        }]);
        hasher.update(&[
            u8::from(tex.facts.alpha),
            match tex.facts.blending {
                Blending::Default => 0,
                Blending::Additive => 1,
                Blending::PunchThrough => 2,
            },
            u8::from(tex.facts.decal),
            u8::from(tex.facts.two_sided),
            u8::from(tex.facts.clamp),
        ]);
        if let Some(am) = tex.facts.alpha_mean {
            hasher.update(&[1]);
            hasher.update(&am.to_bits().to_le_bytes());
        } else {
            hasher.update(&[0]);
        }
        if let Some(wa) = tex.facts.water_alpha {
            hasher.update(&[1]);
            hasher.update(&wa.to_bits().to_le_bytes());
        } else {
            hasher.update(&[0]);
        }
        feed_str(&mut hasher, tex.facts.envmap.as_deref().unwrap_or(""));
        feed_str(&mut hasher, tex.facts.bumpmap.as_deref().unwrap_or(""));

        let level = (0..tex.mips.len())
            .find(|&level| {
                let w = (tex.width as usize >> level).max(1);
                let h = (tex.height as usize >> level).max(1);
                w.max(h) <= MIP_SIDE
            })
            .or(tex.mips.len().checked_sub(1));
        if let Some(level) = level {
            hasher.update(&(level as u32).to_le_bytes());
            let data = &tex.mips[level];
            hasher.update(&(data.len() as u64).to_le_bytes());
            hasher.update(data);
        } else {
            hasher.update(&u32::MAX.to_le_bytes());
        }
    }

    store::Key::of("light-probes-v2", &[hasher.finalize().as_bytes()])
}

/// Like `bake`, but caches raytraced room probes (`baked == None`) in the
/// machine store under `bake/<game>/light-probes-v2`.
pub fn bake_cached(
    game_key: &str,
    area: &str,
    models: &[Placed],
    rooms: &[RoomView],
    textures: &BTreeMap<String, TextureIr>,
    baked: Option<Vec<BakedProbe>>,
    hybrid: bool,
) -> AreaProbes {
    if baked.is_some() {
        return bake(models, rooms, textures, baked, hybrid);
    }
    let started = Instant::now();
    let kind = format!("bake/{game_key}/light-probes-v2");
    let store = store::Store::open();
    let key = store
        .as_ref()
        .map(|_| cache_key(area, models, rooms, textures));
    if let (Some(store), Some(key)) = (&store, &key)
        && let Some(compressed) = store.get(&kind, key)
        && let Ok(raw) = lz4_flex::decompress_size_prepended(&compressed)
        && let Ok(cached) = serde_json::from_slice::<CachedAreaProbes>(&raw)
        && (cached.rooms.is_empty() || cached.rooms.len() == rooms.len())
    {
        let rooms = cached
            .rooms
            .into_iter()
            .map(|room| {
                RoomProbes::new(
                    room.into_iter()
                        .map(|p| Probe {
                            at: Vec3::from_array(p.at),
                            light: p.light.map(Vec3::from_array),
                            lit: p.lit,
                            direct_scale: p.direct_scale,
                            sun: p.sun,
                            sun2: p.sun2,
                        })
                        .collect(),
                )
            })
            .collect();
        return AreaProbes {
            rooms,
            bake_ms: started.elapsed().as_secs_f64() * 1000.0,
            lightmapped: cached.lightmapped,
            unlit: cached.unlit,
            placeables: BTreeMap::new(),
            hybrid: false,
        };
    }

    let probes = bake(models, rooms, textures, None, hybrid);
    if let (Some(store), Some(key)) = (&store, &key) {
        let cached = CachedAreaProbes {
            rooms: probes
                .rooms
                .iter()
                .map(|r| {
                    r.probes
                        .iter()
                        .map(|p| CachedProbe {
                            at: p.at.to_array(),
                            light: p.light.map(|v| v.to_array()),
                            lit: p.lit,
                            direct_scale: p.direct_scale,
                            sun: p.sun,
                            sun2: p.sun2,
                        })
                        .collect()
                })
                .collect(),
            lightmapped: probes.lightmapped,
            unlit: probes.unlit,
        };
        if !rules::task_budget::is_tainted_or_cancelled()
            && let Ok(raw) = serde_json::to_vec(&cached)
        {
            let compressed = lz4_flex::compress_prepend_size(&raw);
            let _ = store.put(&kind, key, &compressed);
        }
    }
    probes
}

/// `texture`'s place among the bake's `maps`, decoded the first time it is
/// asked for (`Pixels::of`), at most `MIP_SIDE` texels on a side. A room cut
/// from a Jedi Academy level is read whole (`map_build::whole_lightmap`) so
/// its 2x2 triangle blocks do not blur into their neighbours. `None` when it
/// does not decode.
fn pixels_of<'t>(
    (name, texture): (&'t String, &'t TextureIr),
    (map_of, maps): (&mut HashMap<&'t str, Option<usize>>, &mut Vec<Pixels>),
) -> Option<usize> {
    *map_of.entry(name.as_str()).or_insert_with(|| {
        let most = if map_build::whole_lightmap(name) {
            usize::MAX
        } else {
            MIP_SIDE
        };
        Pixels::of(texture, most).map(|pixels| {
            maps.push(pixels);
            maps.len() - 1
        })
    })
}

/// The most one area lamp lights a model with, as `odyssey_bindings.wesl`'s
/// `LAMP_MOST` caps it.
const LAMP_MOST: f32 = 2.0;

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `light` with each lamp's share taken out of the light from above, never
/// below black. That light is read off the floor's lightmap, which holds
/// the lamps. The sides are what the probe sees, and a lamp is a point no
/// side sees, so they keep their light. A lamp that darkens (a negative
/// colour) takes nothing out. A lamp's share is what `odyssey.wesl` adds
/// for it to a surface facing up, read at `at` for a mesh whose origin is
/// `origin` (both Bevy space). A static mesh takes only the lamps meant for
/// everything, as in the shader. A fight's light is in no lightmap and is
/// not taken out.
pub fn without_lamps(
    mut light: [Vec3; 6],
    lamps: &[GpuLight],
    (origin, at): (Vec3, Vec3),
    is_static: bool,
) -> [Vec3; 6] {
    for lamp in lamps {
        if lamp.kind.z == LIGHT_COMBAT || (is_static && lamp.kind.y != LIGHT_DYNAMIC_ALL) {
            continue;
        }
        let place = lamp.position_radius.truncate();
        let radius = lamp.position_radius.w;
        let reach = 1.0 - smoothstep(0.9 * radius, radius, place.distance(origin));
        if reach <= 0.0 {
            continue;
        }
        let to_lamp = place - at;
        let distance = to_lamp.length();
        let direction = to_lamp / distance.max(1e-4);
        let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
        // A lamp with a negative colour or multiplier darkens what it
        // lights. Its share is not added back: the probes' light never
        // grows past what the lightmaps hold.
        let strength = (lamp.color_multiplier.truncate()
            * (reach * lamp.color_multiplier.w * falloff).min(LAMP_MOST))
        .max(Vec3::ZERO);
        let facing = if lamp.kind.x != 0 {
            1.0
        } else {
            AXES[FROM_ABOVE].dot(direction).max(0.0)
        };
        let above = &mut light[FROM_ABOVE];
        *above = (*above - strength * facing).max(Vec3::ZERO);
    }
    light
}

/// One placed model's light as the shader reads it: the six colours of
/// `AXES`, and in the first's w 1 when it holds light, else 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GpuProbe {
    pub light: [Vec4; 6],
}

/// What `AREA_PROBES` holds: an entry for each model by its number, and
/// `mode` 1 under `KJK_PROBES=only`. Each model's `room_lights` entry is the
/// source of the room's light its shadow takes (`room_light`). Its w part
/// is 0 for a model with none, whose shadow takes the light from straight
/// above.
#[derive(Clone, Debug, PartialEq, ShaderType)]
pub struct ProbeList {
    pub mode: u32,
    /// 1 under `KJK_MODEL_LAMPS=off` (`lamps_off`).
    pub lamps_off: u32,
    /// The live sun (`sky_now`): its way with w 1 when there is one, its
    /// linear colour (with w 1 when probes are Phase 3 hybrid), and the bake's curve.
    pub sun_way: Vec4,
    pub sun_colour: Vec4,
    pub sun_curve: Vec4,
    /// Secondary live sun (way with w 1 when present, and linear colour).
    pub sun2_way: Vec4,
    pub sun2_colour: Vec4,
    pub entries: [GpuProbe; PROBE_SLOTS],
    pub room_lights: [Vec4; PROBE_SLOTS],
    /// The light from above and from below in each room (`AreaProbes::sides`).
    pub room_sides: [GpuSides; VIS_ROOMS],
}

/// A room's light from above and from below, linear and without the suns. The
/// w part of `above` is 1 when the bake says it, else 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GpuSides {
    pub above: Vec4,
    pub below: Vec4,
}

impl Default for ProbeList {
    fn default() -> ProbeList {
        ProbeList {
            mode: 0,
            lamps_off: 0,
            sun_way: Vec4::ZERO,
            sun_colour: Vec4::ZERO,
            sun_curve: Vec4::ZERO,
            sun2_way: Vec4::ZERO,
            sun2_colour: Vec4::ZERO,
            entries: [GpuProbe::default(); PROBE_SLOTS],
            room_lights: [Vec4::ZERO; PROBE_SLOTS],
            room_sides: [GpuSides::default(); VIS_ROOMS],
        }
    }
}

/// A placed model's light as `light_objects` keeps it.
#[derive(Clone, Copy, Default)]
struct Entry {
    /// Where its origin stood when its light was last worked out (Bevy).
    at: Vec3,
    /// The probes' light before the lamps are taken out, for the dump.
    raw: [Vec3; 6],
    target: [Vec3; 6],
    now: [Vec3; 6],
    /// Direct fitted-light scale factor for hybrid shading.
    direct_scale_target: f32,
    direct_scale_now: f32,
    /// The share of sun 1, to settle on and shown.
    sun_target: f32,
    sun_now: f32,
    /// The share of sun 2, to settle on and shown.
    sun2_target: f32,
    sun2_now: f32,
    /// Model's room index (or `VIS_ROOMS` when in no room).
    room: u32,
    /// The source of the room's light its shadow takes (`room_light`): the
    /// one to settle on, and the one shown, which eases toward it.
    room_target: Vec4,
    room_now: Vec4,
    valid: bool,
    hybrid: bool,
    /// Whether the model is a creature's body. The light of a room's lamps
    /// levels off on it (`character_lamp_limit` in
    /// `odyssey_fitted_lights.wesl`). A door or a placeable is a part of its
    /// room, so it keeps all of that light, as the walls beside it do.
    character: bool,
    worked: bool,
    seen: bool,
    why: Option<Fallback>,
}

/// What a model is, as the shader reads it from its entry: above 0.5 when its
/// probes are hybrid (`probe_is_hybrid`), and 2 or -1 when it is a character
/// (`probe_is_character`).
fn model_kind(hybrid: bool, character: bool) -> f32 {
    match (hybrid, character) {
        (true, true) => 2.0,
        (true, false) => 1.0,
        (false, true) => -1.0,
        (false, false) => 0.0,
    }
}

/// Midpoint height above a model's origin for 3D probe sampling, clamped to `[0.4, 1.8]` m.
fn model_sample_height(placed: &Placed) -> f32 {
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for mesh in &placed.ir.meshes {
        let Some(node) = placed.ir.nodes.get(mesh.node) else {
            continue;
        };
        let rest = crate::scene::to_mat4(&node.world);
        for &pos in &mesh.positions {
            let z = rest.transform_point3(Vec3::from_array(pos)).z;
            low = low.min(z);
            high = high.max(z);
        }
    }
    if low <= high {
        (0.5 * (low + high)).clamp(0.4, 1.8)
    } else {
        SAMPLE_HEIGHT
    }
}

/// The `model_sample_height` of each model of a scene. A cell's scene comes
/// with them (`cell_loader`), because finding them reads every vertex.
pub(crate) struct SampleHeights(Vec<f32>);

impl SampleHeights {
    pub(crate) fn of(models: &[Placed]) -> SampleHeights {
        SampleHeights(models.iter().map(model_sample_height).collect())
    }
}

/// What `light_objects` keeps between frames.
#[derive(Default)]
struct ProbeState {
    entries: Vec<Entry>,
    lamps: Vec<GpuLight>,
    /// Whether the shader's list holds any light now.
    shown: bool,
    /// Whether each of the scene's models is a room's.
    is_room: Vec<bool>,
    /// Cached per-model vertical sampling offset above origin (metres).
    sample_heights: Vec<f32>,
    /// The meshes' own ambient colours, for the dump.
    mesh_ambient: serde_json::Value,
    /// Models numbered past `PROBE_SLOTS` this frame.
    past_slots: usize,
    /// The entry of each room's mesh lit as an object (`RoomObject`).
    room_slots: HashMap<Entity, usize>,
    /// How many of the last entries those meshes hold.
    room_slots_used: usize,
    /// Each room's light from above and from below (`AreaProbes::sides`).
    sides: Vec<GpuSides>,
}

impl ProbeState {
    fn new(loaded: &LoadedScene) -> ProbeState {
        let models = &loaded.models;
        let mut is_room = vec![false; models.len()];
        for model in loaded.rooms.iter().filter_map(|room| room.model) {
            if let Some(room) = is_room.get_mut(model) {
                *room = true;
            }
        }
        // The models that play added to the scene come after those.
        let ready = loaded.builds.get::<SampleHeights>();
        let mut sample_heights = ready.map_or_else(Vec::new, |heights| heights.0.clone());
        let added = models.iter().skip(sample_heights.len());
        sample_heights.extend(added.map(model_sample_height));
        let luma = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        let ambient: Vec<f32> = models
            .iter()
            .zip(&is_room)
            .filter(|(_, room)| !**room)
            .flat_map(|(placed, _)| placed.ir.meshes.iter().map(|mesh| luma(mesh.ambient)))
            .collect();
        let round = |x: f32| (x * 1000.0).round() / 1000.0;
        let mesh_ambient = serde_json::json!({
            "meshes": ambient.len(),
            "least": round(ambient.iter().copied().fold(f32::INFINITY, f32::min)),
            "mean": round(ambient.iter().sum::<f32>() / ambient.len().max(1) as f32),
            "most": round(ambient.iter().copied().fold(0.0, f32::max)),
            "black": ambient.iter().filter(|a| **a < 1e-3).count(),
        });
        ProbeState {
            is_room,
            sample_heights,
            mesh_ambient,
            ..default()
        }
    }
}

pub struct LightProbesPlugin;

/// Changed when the scene's probes were put in place of others without
/// spawning the scene again (a new bake in kjk Studio). The objects then take
/// their light from the new probes, as after a new scene.
#[derive(Resource, Default)]
pub struct ProbesSwapped(pub u64);

impl Plugin for LightProbesPlugin {
    fn build(&self, app: &mut App) {
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &AREA_PROBES,
                crate::shader_data::buffer_of(&ProbeList::default()),
            );
        app.init_resource::<ProbesSwapped>().add_plugins((
            crate::sky_now::SkyNowPlugin,
            crate::night_eye::NightEyePlugin,
        ));
        app.add_systems(
            PostUpdate,
            (own_armed_meshes, light_objects)
                .after(bevy::transform::TransformSystems::Propagate)
                .after(crate::shadows::Uploaded),
        );
    }
}

/// A room's mesh that the games light as an object, under a bake: a mesh
/// hung under the room's animated node or a referenced model, or one the
/// bake found no lightmap's plane for (`game_render::spawn`). It has no
/// model of its own, so without an entry it takes the area's flat ambient
/// light and the live lamps, and none of the bake's light. Dxun's bamboo at
/// 402dxn's fern bank (room 402dxnn's `dxn_flora1`) stood so, and no placed
/// light lit it (Neon judges, rounds 4 and 5 of 2026-12-18).
/// `light_objects` gives each such mesh a probe entry of its own, read at
/// the middle of its vertices, and the mesh carries that entry's number in
/// its tag. The entries are numbered down from the last of `PROBE_SLOTS`,
/// so they never meet a model's.
#[derive(Component)]
pub struct RoomObject {
    /// The room it belongs to.
    pub room: usize,
    /// The middle of its vertices' box, in the mesh's own space.
    pub centre: Vec3,
}

impl RoomObject {
    /// The mesh of room `room` whose vertices are `positions`.
    pub fn of(room: usize, positions: &[[f32; 3]]) -> RoomObject {
        let (low, high) = positions.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(low, high), at| {
                (
                    low.min(Vec3::from_array(*at)),
                    high.max(Vec3::from_array(*at)),
                )
            },
        );
        let centre = if low.cmple(high).all() {
            0.5 * (low + high)
        } else {
            Vec3::ZERO
        };
        RoomObject { room, centre }
    }
}

/// A mesh spawned outside the scene's models whose model is found from
/// where it hangs: a weapon armed during play (`armory`). `own_armed_meshes`
/// gives it the number of the body it hangs on.
#[derive(Component)]
pub struct Unowned;

/// Each `Unowned` mesh carries the number of the body it hangs on in its
/// tag (`game_render::spawn::owner_tag`), so it takes the body's probe light and casts
/// no shadow of the body on itself. A weapon not yet hung keeps none.
fn own_armed_meshes(
    meshes: Query<(Entity, Option<&MeshTag>), With<Unowned>>,
    parents: Query<&ChildOf>,
    models: Query<&SceneModel>,
    scenes: Option<Res<ActiveScenes>>,
    mut commands: Commands,
) {
    let Some(scenes) = scenes else { return };
    for (mesh, tag) in &meshes {
        let mut at = mesh;
        let mut owner = None;
        for _ in 0..64 {
            let Ok(parent) = parents.get(at) else { break };
            at = parent.parent();
            if let Ok(model) = models.get(at)
                && let Some(scene) = scenes.scene_of(model.cell)
                && let Some(placed) = scene.models.get(model.index)
            {
                owner = Some(placed.hook.map_or(model.index, |(body, _)| body));
                break;
            }
        }
        let want = owner.map(|owner| MeshTag::new(crate::shadows::OWNER_TAG | owner as u32));
        if want.as_ref().map(|tag| tag.value) != tag.map(|tag| tag.value) {
            match want {
                Some(want) => commands.entity(mesh).insert(want),
                None => commands.entity(mesh).remove::<MeshTag>(),
            };
        }
    }
}

/// Gives each placed model that is not a room the light of the probes
/// where it stands, with the lamps of the shader's list taken out, and
/// puts the list up (`AREA_PROBES`). A head or a weapon hung on a body is
/// lit by the body's entry. A model is worked out again only when it moves
/// or the lamps change. Only under Enhanced lighting, unless
/// `KJK_PROBES=off`.
/// Pair of optional primary and secondary directional sun rays + linear colours.
pub(crate) type FallbackSuns = (Option<(Vec3, Vec3)>, Option<(Vec3, Vec3)>);

/// Extracts up to two primary directional suns from `scene_lights` when an area
/// has no baked suns (e.g. unbaked Dune Sea / custom mods).
pub fn fallback_suns(lights: &[GpuLight]) -> FallbackSuns {
    let mut suns = lights.iter().filter_map(|light| {
        if light.position_radius.w < crate::shadows::SUN_RADIUS
            || light.kind.x != 0
            || light.color_multiplier.w <= 0.01
        {
            return None;
        }
        let way = light.position_radius.truncate().normalize_or_zero();
        if way.length_squared() < 1e-6 {
            return None;
        }
        let mult = light.color_multiplier.w.min(3.0);
        let col = Vec3::new(
            light.color_multiplier.x.max(0.0).powf(2.2),
            light.color_multiplier.y.max(0.0).powf(2.2),
            light.color_multiplier.z.max(0.0).powf(2.2),
        ) * mult;
        Some((way, col))
    });
    (suns.next(), suns.next())
}

/// Works `entry` out again for a model or a room's mesh at `origin`, read
/// from the probes at `sample` in room `room`. `game_origin` and
/// `game_sample` are the same places in the module's own space, which a
/// moved render origin does not change. Whether the shader's list
/// changed.
fn work_entry(
    entry: &mut Entry,
    loaded: &crate::viewer::LoadedScene,
    lamps: &[GpuLight],
    (origin, sample): (Vec3, Vec3),
    (game_origin, game_sample): (Vec3, Vec3),
    room: Option<usize>,
    is_static: bool,
) -> bool {
    let mut changed = false;
    entry.worked = true;
    entry.at = game_origin;
    entry.room = room.map_or(crate::lights::VIS_ROOMS as u32, |r| r as u32);
    match loaded.probes.light_at(&loaded.rooms, room, game_sample) {
        Ok(probed) => {
            if entry.hybrid != probed.hybrid {
                entry.hybrid = probed.hybrid;
                entry.valid = false;
            }
            entry.raw = probed.light;
            entry.direct_scale_target = probed.direct_scale;
            entry.sun_target = probed.sun;
            entry.sun2_target = probed.sun2;
            // Under the baked trial the lightmaps hold the fitted
            // lights, the sun and the sky, and none of the game's
            // lamps, so no lamp is taken out — except for rooms whose
            // probes were rebuilt from a fallback/stored lightmap
            // (`probed.rescued`), which already contains the vanilla
            // lamps. The game's lamp with a reach of 5000 metres in
            // unk_m44ac emptied the light from above of every model,
            // so a model in the floor's shade stayed bright. The owner
            // said on 21 November 2026: "plasteel cylinder in the shade
            // is too bright".
            entry.target = if loaded.baked && !probed.rescued {
                probed.light
            } else {
                without_lamps(probed.light, lamps, (origin, sample), is_static)
            };
            entry.room_target = match room_shadow() {
                RoomShadow::Probes => room_light(&entry.raw),
                RoomShadow::LampsOut => room_light(&entry.target),
                RoomShadow::Up => Vec4::ZERO,
            };
            if !entry.valid {
                entry.now = entry.target;
                entry.direct_scale_now = entry.direct_scale_target;
                entry.sun_now = entry.sun_target;
                entry.sun2_now = entry.sun2_target;
                entry.room_now = entry.room_target;
                entry.valid = true;
                changed = true;
            }
            entry.why = None;
        }
        Err(why) => {
            changed |= entry.valid;
            entry.valid = false;
            entry.why = Some(why);
        }
    }
    changed
}

/// A room's meshes that are lit as objects, with the tag their probe
/// entry gives them.
type RoomObjects<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static RoomObject,
        &'static GlobalTransform,
        Option<&'static MeshTag>,
    ),
>;

/// `suns` as the shader's list has them: the way, the colour and the curve of the first one, and
/// the way and the colour of the second one. `is_hybrid` is that of the probes.
fn packed_suns(suns: &Suns, is_hybrid: bool) -> [Vec4; 5] {
    let [(sun_way, sun_colour), (sun2_way, sun2_colour)] = suns.packed();
    let sun_colour = (sun_colour.truncate()).extend(if is_hybrid { 1.0 } else { 0.0 });
    // A sun that no bake holds has w 1, so that `probe_sun()` in
    // `odyssey_probes.wesl` does not put the probes through a bake's curve.
    let sun_curve = match (suns.first, suns.curve) {
        (None, _) => Vec4::ZERO,
        (Some(_), Some(curve)) => curve.extend(0.0),
        (Some(_), None) => Vec4::new(0.0, 0.0, 0.0, 1.0),
    };
    [sun_way, sun_colour, sun_curve, sun2_way, sun2_colour]
}

/// The shader's list with the light of `entries`. `suns` are those of `packed_suns`, and
/// `sides` is the light from above and from below in each room (`AreaProbes::sides`).
fn list_of(mode: Mode, suns: [Vec4; 5], entries: &[Entry], sides: &[GpuSides]) -> Box<ProbeList> {
    let [sun_way, sun_colour, sun_curve, sun2_way, sun2_colour] = suns;
    let mut list = Box::new(ProbeList {
        mode: if mode == Mode::Only { 1 } else { term_mode() },
        lamps_off: u32::from(lamps_off()),
        sun_way,
        sun_colour,
        sun_curve,
        sun2_way,
        sun2_colour,
        room_sides: std::array::from_fn(|room| sides.get(room).copied().unwrap_or_default()),
        ..default()
    });
    for ((slot, room), entry) in list
        .entries
        .iter_mut()
        .zip(list.room_lights.iter_mut())
        .zip(entries)
    {
        if entry.valid {
            // Slot metadata in `.w`:
            // 0: 1.0 (valid), 1: sun1 vis, 2: direct_scale, 3: sun2 vis, 4: room index, 5: the kind
            // (`model_kind`).
            let kind = model_kind(entry.hybrid, entry.character);
            slot.light = std::array::from_fn(|axis| {
                entry.now[axis].extend(match axis {
                    0 => 1.0,
                    1 => entry.sun_now,
                    2 => entry.direct_scale_now,
                    3 => entry.sun2_now,
                    4 => entry.room as f32,
                    5 => kind,
                    _ => 0.0,
                })
            });
            if entry.room_now.w > 0.0 {
                *room = entry
                    .room_now
                    .truncate()
                    .normalize_or(Vec3::Y)
                    .extend(entry.room_now.w);
            }
        }
    }
    list
}

/// The light of the probes for the doors and placeables of `loaded` where the scene placed them.
/// A cell that is seen through a doorway is lit with it. `all` are the lights of the scene, and
/// `lamps` are those of them that the shader has. All places count from the middle of the cell,
/// along the axes of Bevy. There is none when the scene is lit without probes.
pub fn at_rest(
    loaded: &LoadedScene,
    culling: &crate::scene::Culling,
    (all, lamps): (&[GpuLight], &[GpuLight]),
) -> Option<Box<ProbeList>> {
    let mode = mode();
    if mode == Mode::Off || loaded.probes.is_empty() {
        return None;
    }
    let lamps: Vec<GpuLight> = (lamps.iter())
        .map(|light| GpuLight {
            color_multiplier: light.color_multiplier * Vec4::new(1.0, 1.0, 1.0, lamp_share()),
            ..*light
        })
        .collect();
    let state = ProbeState::new(loaded);
    let entry = |(index, placed): (usize, &Placed)| {
        let mut entry = Entry::default();
        if state.is_room[index] || placed.hook.is_some() {
            return entry;
        }
        let at = Vec3::from_array(placed.offset);
        let above = Vec3::Z * state.sample_heights[index];
        let room = culling.fight.room_of(&loaded.rooms, at);
        let Ok(probed) = loaded.probes.light_at(&loaded.rooms, room, at + above) else {
            return entry;
        };
        entry.valid = true;
        entry.hybrid = probed.hybrid;
        entry.character = placed.envmap.is_some();
        entry.room = room.map_or(crate::lights::VIS_ROOMS as u32, |room| room as u32);
        entry.direct_scale_now = probed.direct_scale;
        (entry.sun_now, entry.sun2_now) = (probed.sun, probed.sun2);
        entry.now = if loaded.baked && !probed.rescued {
            probed.light
        } else {
            let [origin, sample] = [at, at + above].map(|at| crate::scene::game_to_bevy() * at);
            without_lamps(probed.light, &lamps, (origin, sample), placed.is_static)
        };
        entry.room_now = match room_shadow() {
            RoomShadow::Probes => room_light(&probed.light),
            RoomShadow::LampsOut => room_light(&entry.now),
            RoomShadow::Up => Vec4::ZERO,
        };
        entry
    };
    let models = loaded.models.iter().enumerate().take(PROBE_SLOTS);
    let entries: Vec<Entry> = models.map(entry).collect();
    let suns = SkyNow::at_rest(&loaded.sky).suns_or(Reader::Surfaces, all);
    let suns = packed_suns(&suns, loaded.probes.hybrid);
    Some(list_of(mode, suns, &entries, &loaded.probes.sides()))
}

#[allow(clippy::too_many_arguments)]
fn light_objects(
    placed: Query<(&SceneModel, &GlobalTransform), Without<DormantCell>>,
    primary: PrimaryScene,
    render_origin: Option<Res<RenderOrigin>>,
    (culling, scene_lights, area): (
        Res<crate::scene::Culling>,
        Res<crate::scene::SceneLights>,
        Res<AreaLights>,
    ),
    time: Res<Time>,
    cameras: Query<&GlobalTransform, With<crate::scene::FlyCamera>>,
    mut state: Local<ProbeState>,
    mut last_rev: Local<u64>,
    mut last_sun: Local<Option<[Vec4; 5]>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut facts: ResMut<DumpFacts>,
    (room_objects, mut commands, swapped, sky): (
        RoomObjects,
        Commands,
        Res<ProbesSwapped>,
        Res<SkyNow>,
    ),
) {
    let Some(loaded) = primary.get() else { return };
    let primary_cell = primary.cell();
    let rev = primary.rev();
    // A new scene's models take their numbers afresh: the old list goes.
    let mut changed = false;
    if *last_rev != rev || swapped.is_changed() {
        *last_rev = rev;
        let sides = loaded.probes.sides().to_vec();
        changed = state.shown || state.sides != sides;
        *state = ProbeState::new(loaded);
        state.sides = sides;
    }
    let mode = mode();
    let on = area.0.enhanced != 0 && mode != Mode::Off && !loaded.probes.is_empty();
    if !on {
        if state.shown {
            state.entries.clear();
            state.shown = false;
            changed = true;
        }
    } else {
        // The lamps of the shader's list that are the scene's own, which
        // the lightmaps hold. A carried or a fight's light is not baked.
        let count = (area.0.count as usize).min(area.0.lights.len());
        let lamps: Vec<GpuLight> = scene_lights
            .active
            .iter()
            .flatten()
            .zip(&area.0.lights[..count])
            .filter(|(index, light)| {
                **index < scene_lights.all.len() && light.kind.z != LIGHT_COMBAT
            })
            .map(|(_, light)| GpuLight {
                color_multiplier: light.color_multiplier * Vec4::new(1.0, 1.0, 1.0, lamp_share()),
                ..*light
            })
            .collect();
        let lamps_changed = lamps != state.lamps;
        state.lamps = lamps;
        let state = &mut *state;
        state.past_slots = 0;
        for entry in &mut state.entries {
            entry.seen = false;
        }
        let origin_ref = render_origin.as_deref();
        let to_game_pt = |p: Vec3| match origin_ref {
            Some(o) => to_game_world(p, Some(o)),
            None => to_game(p),
        };
        for (model, at) in &placed {
            if Some(model.cell) != primary_cell {
                continue;
            }
            let index = model.index;
            let Some(model_placed) = loaded.models.get(index) else {
                continue;
            };
            if state.is_room.get(index).copied().unwrap_or(false) || model_placed.hook.is_some() {
                continue;
            }
            if index >= PROBE_SLOTS {
                state.past_slots += 1;
                continue;
            }
            if state.entries.len() <= index {
                state.entries.resize(index + 1, Entry::default());
            }
            let entry = &mut state.entries[index];
            entry.seen = true;
            let origin = at.translation();
            let game_origin = to_game_pt(origin);
            if entry.worked && !lamps_changed && game_origin.distance(entry.at) <= MOVED {
                continue;
            }
            entry.character = model_placed.envmap.is_some();
            let height = state
                .sample_heights
                .get(index)
                .copied()
                .unwrap_or(SAMPLE_HEIGHT);
            let room = culling.fight.room_of(&loaded.rooms, game_origin);
            let sample = origin + Vec3::Y * height;
            changed |= work_entry(
                entry,
                loaded,
                &state.lamps,
                (origin, sample),
                (game_origin, to_game_pt(sample)),
                room,
                model_placed.is_static,
            );
        }
        // Under a bake, the rooms' meshes lit as objects, each read at its
        // own middle. A mesh past the models' numbers keeps the flat light.
        if loaded.baked {
            for (mesh, object, at, tag) in &room_objects {
                let index = match state.room_slots.get(&mesh) {
                    Some(&index) => index,
                    None => {
                        let index = PROBE_SLOTS.saturating_sub(state.room_slots_used + 1);
                        if index < loaded.models.len() {
                            state.past_slots += 1;
                            continue;
                        }
                        state.room_slots_used += 1;
                        state.room_slots.insert(mesh, index);
                        index
                    }
                };
                let want = crate::shadows::OWNER_TAG | index as u32;
                if tag.map(|tag| tag.value) != Some(want) {
                    commands.entity(mesh).insert(MeshTag::new(want));
                }
                if state.entries.len() <= index {
                    state.entries.resize(index + 1, Entry::default());
                }
                let entry = &mut state.entries[index];
                entry.seen = true;
                let origin = at.transform_point(object.centre);
                let game_at = to_game_pt(origin);
                if entry.worked && !lamps_changed && game_at.distance(entry.at) <= MOVED {
                    continue;
                }
                let room = Some(object.room).filter(|room| *room < loaded.rooms.len());
                changed |= work_entry(
                    entry,
                    loaded,
                    &state.lamps,
                    (origin, origin),
                    (game_at, game_at),
                    room,
                    true,
                );
            }
        }
        let ease = 1.0 - (-time.delta_secs() * 4.0 / EASE_SECONDS).exp();
        let ease_scalar = |now: &mut f32, target: f32| {
            *now = if (*now - target).abs() < 1e-3 {
                target
            } else {
                *now + (target - *now) * ease
            };
        };
        for entry in &mut state.entries {
            if !entry.seen {
                changed |= entry.valid;
                *entry = Entry::default();
                continue;
            }
            if !entry.valid
                || (entry.now == entry.target
                    && entry.room_now == entry.room_target
                    && entry.direct_scale_now == entry.direct_scale_target
                    && entry.sun_now == entry.sun_target
                    && entry.sun2_now == entry.sun2_target)
            {
                continue;
            }
            ease_scalar(&mut entry.direct_scale_now, entry.direct_scale_target);
            ease_scalar(&mut entry.sun_now, entry.sun_target);
            ease_scalar(&mut entry.sun2_now, entry.sun2_target);
            for (now, target) in entry.now.iter_mut().zip(entry.target) {
                *now = if now.distance(target) < 1e-3 {
                    target
                } else {
                    now.lerp(target, ease)
                };
            }
            // The direction never points below `LEAST_ELEVATION`, so the
            // eased one never passes through zero.
            entry.room_now = if entry.room_now.distance(entry.room_target) < 1e-3 {
                entry.room_target
            } else {
                entry.room_now.lerp(entry.room_target, ease)
            };
            changed = true;
        }
        state.shown |= state.entries.iter().any(|entry| entry.valid);
    }
    let suns = sky.suns_or(Reader::Surfaces, &scene_lights.all);
    let sun_pack = packed_suns(&suns, loaded.probes.hybrid);
    if *last_sun != Some(sun_pack) {
        *last_sun = Some(sun_pack);
        changed = true;
    }
    if changed {
        let list = list_of(mode, sun_pack, &state.entries, &state.sides);
        if let Some(mut buffer) = buffers.get_mut(&AREA_PROBES) {
            crate::shader_data::set(&mut buffer, &*list);
        }
    }
    if facts.wanted() {
        let eye = cameras
            .single()
            .map_or(Vec3::ZERO, GlobalTransform::translation);
        let probes = &loaded.probes;
        let all: usize = probes.rooms.iter().map(|room| room.probes.len()).sum();
        let lit: usize = probes
            .rooms
            .iter()
            .flat_map(|room| &room.probes)
            .filter(|probe| probe.lit)
            .count();
        let why = |want: Fallback| {
            state
                .entries
                .iter()
                .filter(|entry| entry.seen && entry.why == Some(want))
                .count()
        };
        facts.0.insert(
            "light_probes".into(),
            serde_json::json!({
                "mode": mode.name(),
                "on": on,
                "probes": all,
                "with_light": lit,
                "rooms_with_probes": probes.rooms.iter().filter(|room| !room.probes.is_empty()).count(),
                "bake_ms": (probes.bake_ms * 10.0).round() / 10.0,
                "triangles": { "lightmapped": probes.lightmapped, "unlit": probes.unlit },
                "objects_probed": state.entries.iter().filter(|entry| entry.seen && entry.valid).count(),
                "kept_flat_ambient": {
                    "no_probes": why(Fallback::NoProbes),
                    "outside_rooms": why(Fallback::Outside),
                    "no_probe_near": why(Fallback::NoneNear),
                    "past_slots": state.past_slots,
                },
                "lamps_taken_out": state.lamps.len(),
                "lamp_share": lamp_share(),
                "room_shadow": room_shadow().name(),
                // The six sides of the probed models that the lamps took to
                // black, of all their sides.
                "sides_taken_to_black": [
                    state.entries.iter().filter(|entry| entry.seen && entry.valid)
                        .flat_map(|entry| entry.raw.iter().zip(&entry.target))
                        .filter(|(raw, lit)| raw.max_element() > 0.0 && lit.max_element() <= 0.0)
                        .count(),
                    6 * state.entries.iter().filter(|entry| entry.seen && entry.valid).count(),
                ],
                "flat_ambient": (Vec3::from_array(loaded.ambient) * 255.0).round().to_array(),
                "mesh_ambient": state.mesh_ambient,
                "models": model_facts(&state.entries, &loaded.models),
                "nearest": nearest_facts(&state.entries, eye, (&loaded.models, &state.lamps)),
            }),
        );
    }
}

/// Each probed model, for the dump: its name, where it stands (game space,
/// metres), and how bright its light is from above and on its four sides
/// (Rec. 601 luma, in steps of 255), with the lamps taken out.
fn model_facts(entries: &[Entry], models: &[Placed]) -> serde_json::Value {
    let luma = |c: Vec3| (c.dot(Vec3::new(0.299, 0.587, 0.114)) * 255.0).round();
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.seen && entry.valid)
        .map(|(model, entry)| {
            let at = to_game(entry.at);
            let sides = [0, 1, 4, 5].map(|side| luma(entry.target[side]));
            serde_json::json!({
                "model": model,
                "name": models.get(model).map(|placed| placed.ir.name.clone()),
                "at": (at * 10.0).round().to_array().map(|x| x / 10.0),
                "up": luma(entry.target[2]),
                "sides": sides,
                "room_light": room_light_facts(entry.room_now),
            })
        })
        .collect()
}

/// The three probed models nearest the camera, for the dump: each one's
/// number, the probes' light, and that light with the lamps taken out, in
/// steps of 255, in `AXES`'s order.
fn nearest_facts(
    entries: &[Entry],
    eye: Vec3,
    (models, lamps): (&[Placed], &[GpuLight]),
) -> serde_json::Value {
    let mut near: Vec<(usize, &Entry)> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.seen && entry.valid)
        .collect();
    near.sort_by(|a, b| a.1.at.distance(eye).total_cmp(&b.1.at.distance(eye)));
    let steps = |light: &[Vec3; 6]| {
        light
            .iter()
            .map(|c| (*c * 255.0).round().to_array())
            .collect::<Vec<_>>()
    };
    near.iter()
        .take(3)
        .map(|(model, entry)| {
            let round = |v: Vec3| (v * 100.0).round().to_array().map(|x| x / 100.0);
            // The lamps nearest the model, where they stand from its origin
            // (Bevy space, metres), with their radius.
            let mut near_lamps: Vec<&GpuLight> = lamps.iter().collect();
            near_lamps.sort_by(|a, b| {
                let apart = |l: &GpuLight| l.position_radius.truncate().distance(entry.at);
                apart(a).total_cmp(&apart(b))
            });
            serde_json::json!({
                "model": model,
                "name": models.get(*model).map(|placed| placed.ir.name.clone()),
                "at": round(entry.at),
                "lamps": near_lamps.iter().take(3).map(|lamp| {
                    let off = lamp.position_radius.truncate() - entry.at;
                    serde_json::json!({ "off": round(off), "radius": lamp.position_radius.w, "kind": lamp.kind.to_array() })
                }).collect::<Vec<_>>(),
                "probes": steps(&entry.raw),
                "without_lamps": steps(&entry.target),
                "room_light": room_light_facts(entry.room_now),
            })
        })
        .collect()
}

/// The source of the room's light a model's shadow takes, for the dump:
/// how high it stands above the floor and its bearing (degrees, game space,
/// 0 along +x and 90 along +y), and how wide it is across its half
/// (radians). Null when the model takes the light from straight above.
fn room_light_facts(room: Vec4) -> serde_json::Value {
    if room.w <= 0.0 {
        return serde_json::Value::Null;
    }
    let way = to_game(room.truncate().normalize_or(Vec3::Y));
    let round = |x: f32| (x * 100.0).round() / 100.0;
    serde_json::json!({
        "elevation": round(way.z.clamp(-1.0, 1.0).asin().to_degrees()),
        "bearing": round(way.y.atan2(way.x).to_degrees()),
        "source": round(room.w),
    })
}

#[cfg(feature = "probes")]
pub mod probes;
