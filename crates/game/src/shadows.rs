//! Dynamic shadows from capsules. Each character's body is a set of
//! capsules, the ones its ragdoll is fitted with (`ragdoll::Template`). The
//! play view places them on the character's bones every frame
//! (`play_view::cast_shadows`). This module sends them to the GPU each
//! frame, with one bounding sphere per character.
//!
//! `odyssey.wesl` traces a cone from each fragment toward each light of the
//! light list, against the capsules of the characters near the fragment.
//! The cone is as wide as the light's source, so a shadow's edge widens
//! with its distance from the character. Every light of the list can cast,
//! fight lights included. A character also darkens the floor where its
//! feet meet it.
//!
//! A shadow takes from a surface the light it blocks. On a character, that
//! is the blocked light's own share of its lighting. On a room, whose light
//! is baked into its lightmap, it is an estimate of the light's share of
//! the lightmap. The estimate comes from the light's colour, falloff and
//! facing, as fixed-function lighting would light a character there. A
//! shadow never takes more than the lightmap holds, and never takes the
//! room below its fill light (`odyssey_room_shadow.wesl`'s `room_shadow`).
//!
//! No shadow is cast through a wall. Each character casts only from the
//! lights that see it past the level's walls and floors (`Sight`). A fight's
//! light moves too fast to test every frame, so it casts from wherever it
//! is. The shader keeps any light out of the rooms not linked with the
//! light's own (`GpuLight::unseen`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::asset::uuid_handle;
use bevy::camera::primitives::{Aabb, Frustum};
use bevy::mesh::MeshVertexAttribute;
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::{ShaderType, VertexFormat};
use bevy::render::storage::ShaderBuffer;

use crate::light_mode::Mode;
use crate::lights::{AreaLights, GpuLight, LIGHT_COMBAT, LIGHT_SOURCE_ROOM_ANIMATED};
use crate::shade_limbs::Limbs;
use crate::shade_plan::{Body, COARSE, FinePlan, Lamp, Lamps, Plan, SunsOn};
use crate::sky_now::{Reader, SkyNow};

// The tiles' atlas, as the plan below and the tile pass (`shadow_tiles`)
// both lay it out.

/// How many texels a side each layer of the default atlas has.
pub const ATLAS_SIZE: u32 = 2048;

/// How many texels a side a character's tile has in the default atlas.
pub const TILE_SIZE: u32 = 256;

/// VRAM-tiered configuration for the shadow tile atlas (`shadow_tiles::ATLAS`).
#[derive(Resource, ExtractResource, Clone, Copy, Debug, PartialEq, Eq)]
#[extract_app(bevy::render::RenderApp)]
pub struct ShadowAtlasConfig {
    pub atlas_size: u32,
    pub tile_size: u32,
    pub least_kept: u32,
    pub most_kept: u32,
}

impl Default for ShadowAtlasConfig {
    fn default() -> Self {
        Self::from_env()
    }
}

impl ShadowAtlasConfig {
    pub fn high_tier() -> Self {
        Self {
            atlas_size: 2048,
            tile_size: 256,
            least_kept: 64,
            most_kept: 256,
        }
    }

    pub fn low_vram_tier() -> Self {
        Self {
            atlas_size: 1024,
            tile_size: 128,
            least_kept: 32,
            most_kept: 128,
        }
    }

    pub fn from_env() -> Self {
        let low_vram = std::env::var("KJK_LOW_VRAM").as_deref() == Ok("1")
            || std::env::var("KJK_SHADOW_ATLAS_SIZE").as_deref() == Ok("1024");
        if low_vram {
            Self::low_vram_tier()
        } else {
            Self::high_tier()
        }
    }

    pub fn atlas_bytes(self) -> u64 {
        // Depth16Unorm (2 bytes/texel) * 2 array layers.
        u64::from(self.atlas_size) * u64::from(self.atlas_size) * 4
    }
}

/// The atlas's layer of the characters' tiles, drawn every frame.
pub const CHARACTERS_LAYER: u32 = 0;
/// The atlas's layer of the placeables' kept tiles.
pub const KEPT_LAYER: u32 = 1;

/// Where character tile `slot` lies in the atlas for `cfg`: x and y its
/// corner, z and w its size, in texels. The slots fill the layer row by row.
pub fn slot_rect_for(slot: usize, cfg: ShadowAtlasConfig) -> UVec4 {
    let across = (cfg.atlas_size / cfg.tile_size).max(1) as usize;
    let (column, row) = ((slot % across) as u32, (slot / across) as u32);
    UVec4::new(
        column * cfg.tile_size,
        row * cfg.tile_size,
        cfg.tile_size,
        cfg.tile_size,
    )
}

/// Each character's meshes with no skin, by its model, as one sphere in
/// Bevy world space (xyz its centre, w its radius). Those are what it holds
/// and wears on its bones: a rifle, a hilt, a helmet. Its capsules hold its
/// body, but not these, so its tiles are fitted to both
/// (`upload`). A robe is skinned, and `HEM` holds its hem.
#[derive(Resource, Default)]
pub struct HeldReach(pub bevy::platform::collections::HashMap<usize, Vec4>);

/// How far a skinned robe's hem reaches past the capsules (metres).
pub const HEM: f32 = 0.15;

/// A shadow mesh's vertex as its second, third and fourth joints place it.
/// `Mesh::ATTRIBUTE_POSITION` holds it as its first joint places it.
pub const PLACE_1: MeshVertexAttribute =
    MeshVertexAttribute::new("ShadowPlace1", 988_540_931, VertexFormat::Float32x3);
pub const PLACE_2: MeshVertexAttribute =
    MeshVertexAttribute::new("ShadowPlace2", 988_540_932, VertexFormat::Float32x3);
pub const PLACE_3: MeshVertexAttribute =
    MeshVertexAttribute::new("ShadowPlace3", 988_540_933, VertexFormat::Float32x3);

/// The shadows' list, which every Odyssey material reads.
pub const AREA_SHADOWS: Handle<ShaderBuffer> = uuid_handle!("3c8f1d27-94b6-4e0a-b5d3-6a2e7f90c41b");

/// The most characters that cast at once (`odyssey_casters.wesl`'s `CASTERS`). The
/// ones nearest the camera cast.
pub const CASTERS: usize = 32;

/// The most capsules all the casting characters have together
/// (`odyssey_casters.wesl`'s `CAPSULES`). A humanoid has 15 and a beast at most 20.
pub const CAPSULES: usize = 512;

/// A light this wide (metres) is the area's sun. It is far off and over all
/// of the area (Taris's is 800 wide, some 290 m above the streets).
pub const SUN_RADIUS: f32 = 100.0;

/// How far a character or a light moves (metres) before the test of
/// whether the light sees the character is made again.
const SIGHT_MOVE: f32 = 0.5;

/// How far below the top of a character's bounding sphere its sight of a
/// light is tested from (metres). That is about the chest of a standing
/// humanoid.
const SIGHT_BELOW_TOP: f32 = 0.6;

/// The placeables' boxes, which every Odyssey material reads. They are
/// written when a placeable appears, moves or goes, not every frame.
pub const AREA_BOXES: Handle<ShaderBuffer> = uuid_handle!("8a41c6e2-5d73-4f19-a0b8-2e7c93d16f54");

/// The most placeables an area has boxes for (`odyssey_bindings.wesl`'s `BoxList`).
pub const BOXES: usize = 256;

/// The most boxes traced in a frame, the ones nearest the camera
/// (`odyssey_casters.wesl`'s `NEAR_BOXES`).
pub const NEAR_BOXES: usize = 64;

/// A placeable whose box is no longer than this on its longest side
/// (metres) casts no shadow. A cup, a datapad or a small canister would not
/// show one.
const LEAST_BOX: f32 = 0.3;

/// A placeable whose box is longer than this on its longest side (metres)
/// casts no shadow. One box is a poor stand-in for a whole machine or a
/// ship's hull, and its shadow would fall where the model has none.
const MOST_BOX: f32 = 8.0;

/// A placeable lower than `FLAT_HEIGHT` metres, and lower than
/// `FLAT_SHARE` of its longest side, casts no shadow. Such a placeable is
/// a body lying on the floor, a mat or debris. It fills little of its box,
/// and the box's shadow would be a dark rectangle where the floor shows.
const FLAT_HEIGHT: f32 = 0.5;
const FLAT_SHARE: f32 = 0.35;

/// A placeable casts no shadow when its model covers less than this share
/// of its box's face, seen along any one of the box's three axes (`fill`).
/// Such a placeable is a pile of junk, a swoop bike or a speeder: a few
/// planks, poles and struts with open space between them. Its box would
/// throw a solid block of shadow, and shade the floor around it, where the
/// model shows only those few thin pieces.
const LEAST_FILL: f32 = 0.5;

/// A placeable whose model covers less than this share of its box's face,
/// seen along any one axis, casts as the rounded shape that fits in its box
/// (`BOX_ROUND`). Such a placeable is a standing droid or a machine on
/// legs: its box's corners stand well beyond it. The owner saw a standing
/// droid's shadow on Peragus on 18 November 2026 and said: "this shadow is
/// square which is wrong". With no shadow at all he said: "this droid (and
/// other placeables) are missing shadows".
const BOXY_FILL: f32 = 0.7;

/// `fill` draws a model's outline on a grid of this many cells a side.
const FILL_GRID: usize = 16;

/// A mesh's `MeshTag` with this bit set carries the model it is part of
/// in the other bits (`game_render::spawn::owner_tag`). A character's capsules and a
/// placeable's box cast no shadow on the meshes of their own model. A room
/// mesh's tag is its room's index plus 1, without this bit.
pub const OWNER_TAG: u32 = 1 << 31;

/// How far past a character's sphere its shadow is traced (metres,
/// `odyssey_casters.wesl`'s `SHADOW_REACH`), and past a box's (`BOX_REACH`).
pub(crate) const SHADOW_REACH: f32 = 6.0;
const BOX_REACH: f32 = 3.0;

/// At most this many lines are traced through the level in a frame, for
/// the lights' sight of the characters and boxes. A pair not yet traced
/// casts no shadow until its turn comes. Entering an area traces every
/// pair, and this spreads that over a few frames.
const SIGHT_TESTS: usize = 48;

/// A line from a character's chest toward a light passes the test when it
/// gets this near the light (metres). It is traced that way only when the
/// line from the light starts inside something solid, such as the lamp's
/// wall fixture.
const LIGHT_NEAR: f32 = 0.5;

/// A light this near a character's body (metres from its capsules' skin,
/// or a placeable's box) does not cast that body's shadow. Such a light is
/// held by it or set on it: a welding torch's sparks, a lit blade, a
/// muzzle flash, a lamp on a placeable. Its shadow would be the body's own,
/// thrown wide over everything about it from a point at its skin. As the
/// sparks flare and die, that shadow flashed on and off (T3-M4 welding on
/// the Ebon Hawk).
const HELD_REACH: f32 = 0.4;

/// A lamp whose own line to a character is blocked is tested again from
/// this high above the character's chest (metres), under the lamp
/// (`Sight::sees`). Many rooms' lamps hang above the ceiling their light
/// panels are set in. Leviathan's hall lamps hang 20 to 33 m over its
/// floor. A line to the lamp itself meets the ceiling, so the line is
/// tested to a point under the lamp. That line still meets any wall
/// between the lamp and the character.
const SIGHT_ABOVE: f32 = 2.0;

/// A character as the shader reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GpuCaster {
    /// The sphere holding all its capsules: xyz its centre (Bevy world
    /// space), w its radius.
    pub sphere: Vec4,
    /// x has bit i set when light i of the light list casts its shadow. y
    /// is its first capsule, and z how many capsules it has. w is the model
    /// of its body (`OWNER_TAG`).
    pub lights: UVec4,
    /// Bit r is set when its shadow does not fall on room r. Those are the
    /// rooms not linked with the room it stands in (`fight_rooms::linked`).
    pub unseen: UVec4,
    /// Its shadow tiles (`shadow_tiles`). x is its first tile in
    /// `ShadowList::tiles`. Bit i of y is set when light i of the light
    /// list has a tile of it. Its tiles follow one another in the order of
    /// their lights in the list. A light with a tile reads the tile, and
    /// does not trace the capsules. z is the height of the floor under it
    /// (the bits of an `f32`), and w how far its capsules reach from the
    /// upright line through the sphere's centre (`breadth`, likewise).
    pub tiles: UVec4,
}

/// A shadow tile as the shader reads it. A tile is a depth picture of one
/// caster seen from one light, drawn into the tile atlas
/// (`shadow_tiles::ATLAS`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GpuTile {
    /// The light's view and projection, fitted to the caster's sphere.
    pub view_proj: Mat4,
    /// The tile's place in the atlas: xy its corner and zw its size, as a
    /// share of the atlas.
    pub rect: Vec4,
    /// x is how wide the tile is at the caster's centre (metres). y is how
    /// wide one of its texels is, as a share of the atlas. z is the atlas's
    /// layer (`CHARACTERS_LAYER` or `KEPT_LAYER`).
    pub span: Vec4,
    /// The depth range's near and far ends, as distances from the light
    /// (metres), 1 for the sun's flat projection or 0 for a lamp's, and the
    /// light's maximum reach along the tile view axis (`1e9` for suns). The
    /// shader turns a depth into metres with them, to soften the shadow by
    /// how far it falls behind what casts it, and skips points beyond reach.
    pub depth: Vec4,
}

/// The most tiles drawn in a frame (`odyssey.wesl`'s `ShadowList::tiles`).
pub const TILES: usize = 64;

/// The most characters with tiles, the ones nearest the camera. The rest
/// cast from capsules.
const TILE_CASTERS: usize = 12;

/// The most lights with a tile of one character, the ones that light it
/// most.
const TILE_LIGHTS: usize = 3;

/// A lamp nearer a character's centre than this many times its sphere's
/// radius cannot be fitted with a tile. That pair keeps its capsules, but
/// with Shadows at Low it gets a wide view (`tile_view`).
const TILE_FIT: f32 = 1.25;

/// How wide a wide view is to each side of the caster's centre (radians,
/// 60 degrees).
const NEAR_VIEW: f32 = std::f32::consts::FRAC_PI_3;

/// Where a wide view's depth range starts (metres from the light). A light
/// nearer the caster's centre than this gets no tile.
const NEAR_START: f32 = 0.1;

/// A tile the shadow pass draws: which model it shows, from where, and
/// where in the atlas's layer (`shadow_tiles`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlannedTile {
    pub model: usize,
    pub view_proj: Mat4,
    /// x and y its corner, z and w its size, in the atlas's texels.
    pub rect: UVec4,
}

/// The characters' tiles the shadow pass draws this frame. `upload` writes
/// it.
#[derive(Resource, Default)]
pub struct TilePlan(pub Vec<PlannedTile>);

/// The casters' models in their order in `ShadowList::casters`, which is
/// each one's place among the casters. `upload` writes it. The tile pass
/// lists their meshes for their acceleration structures
/// (`ray_structures`).
#[derive(Resource, Default)]
pub struct CasterSlots(pub Vec<usize>);

/// The placeables' kept tiles, in the atlas's layer 1. `place_boxes`
/// writes it when a placeable appears, moves or goes, and the pass draws
/// the layer again only then.
#[derive(Resource, Default, PartialEq)]
pub struct KeptPlan(pub Vec<PlannedTile>);

/// The most kept tiles (`odyssey.wesl`'s `BoxList::tiles`).
pub const KEPT_TILES: usize = 256;

/// The most lamps with a kept tile of one placeable: the ones that light
/// it most. Each sun gets one beside them (Tatooine has two), up to
/// `KEPT_LIGHTS` in all.
const KEPT_LAMPS: usize = 2;

/// The most kept tiles of one placeable (`ShadowList::near_boxes`'s w
/// holds the lights of 3).
pub const KEPT_LIGHTS: usize = 3;

/// A kept tile's texels a side for each metre of its placeable's radius,
/// before it is rounded up to a power of two between `ShadowAtlasConfig::least_kept`
/// and `ShadowAtlasConfig::most_kept`. A placeable 1 m across gets 64.
const KEPT_TEXELS: f32 = 128.0;

/// `GpuBox::tiles.z` when the box itself casts (`odyssey_bindings.wesl`'s
/// `BOX_CASTS`).
const BOX_CASTS: u32 = 1;
/// Set in `GpuBox::tiles.z` when the box casts as the rounded shape that
/// fits in it (`odyssey_bindings.wesl`'s `BOX_ROUND`, `BOXY_FILL`).
const BOX_ROUND: u32 = 2;

/// A capsule as the shader reads it. It is the segment from `a` to `b`
/// (Bevy world space), and `a.w` is its radius.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GpuCapsule {
    pub a: Vec4,
    pub b: Vec4,
}

/// A placeable's box as the shader reads it. `centre`'s w is the radius of
/// the sphere holding the box. Each of `x`, `y` and `z` is one of the box's
/// axes (Bevy world space), and its w is half the box's size along it.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GpuBox {
    pub centre: Vec4,
    pub x: Vec4,
    pub y: Vec4,
    pub z: Vec4,
    /// Bit r is set when its shadow does not fall on room r, as
    /// `GpuCaster::unseen`.
    pub unseen: UVec4,
    /// Its kept tiles: x the first in `BoxList::tiles`, y how many. z is
    /// `BOX_CASTS` when the box itself casts. A placeable too sparse for its
    /// box casts from its tiles alone (`TileOnly`).
    pub tiles: UVec4,
}

/// The placeables' boxes and their kept tiles, as the shader reads them.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct BoxList {
    pub count: u32,
    pub tile_count: u32,
    pub boxes: [GpuBox; BOXES],
    pub tiles: [GpuTile; KEPT_TILES],
}

impl Default for BoxList {
    fn default() -> BoxList {
        BoxList {
            count: 0,
            tile_count: 0,
            boxes: [GpuBox::default(); BOXES],
            tiles: [GpuTile::default(); KEPT_TILES],
        }
    }
}

/// On a placeable's root beside its `ShadowBox`: it is too sparse to cast
/// as its box (`BoxTally::of`), so it casts from its kept tiles alone. With
/// no tiles (Shadows at Low, or no lamp lights it), it casts nothing.
#[derive(Component, Clone, Copy, Debug)]
pub struct TileOnly;

/// On a placeable's root: its box in its model's own frame, the lowest and
/// the highest corner. The scene puts it on the placeables that would show
/// a shadow (`BoxTally::of`).
#[derive(Component, Clone, Copy, Debug)]
pub struct ShadowBox {
    pub low: Vec3,
    pub high: Vec3,
    /// It casts as the rounded shape that fits in the box (`BOXY_FILL`).
    pub round: bool,
}

/// How many placeables of a scene got a box, and how many were left out as
/// too small, too large, too flat or too sparse, for the dump.
#[derive(Default)]
pub struct BoxTally {
    boxed: usize,
    small: usize,
    large: usize,
    flat: usize,
    sparse: usize,
}

impl BoxTally {
    /// The box for a placeable whose model is made of `triangles` (in its
    /// own frame), unless it is too small, too large, too flat or too
    /// sparse to cast as one.
    pub fn of(&mut self, triangles: &[[Vec3; 3]]) -> Option<ShadowBox> {
        self.tiled(triangles)
            .and_then(|(shadow, boxed)| boxed.then_some(shadow))
    }

    /// The box for a placeable as `of` gives it, and whether the box
    /// itself casts. A placeable too sparse for its box still gets one,
    /// which does not cast: it casts from its tiles alone (`TileOnly`).
    pub fn tiled(&mut self, triangles: &[[Vec3; 3]]) -> Option<(ShadowBox, bool)> {
        let (low, high) = triangles.iter().flatten().fold(None, |bounds, &p| {
            Some(bounds.map_or((p, p), |(low, high): (Vec3, Vec3)| {
                (low.min(p), high.max(p))
            }))
        })?;
        let longest = (high - low).max_element();
        if longest <= LEAST_BOX {
            self.small += 1;
            return None;
        }
        if longest > MOST_BOX {
            self.large += 1;
            return None;
        }
        // The model's own frame is the game's, z up.
        let height = high.z - low.z;
        if height < FLAT_HEIGHT && height < FLAT_SHARE * longest {
            self.flat += 1;
            return None;
        }
        let least = fill(triangles, low, high).min_element();
        let round = least < BOXY_FILL;
        if least < LEAST_FILL {
            self.sparse += 1;
            return Some((ShadowBox { low, high, round }, false));
        }
        self.boxed += 1;
        Some((ShadowBox { low, high, round }, true))
    }

    /// The counts, for the dump's scene facts.
    pub fn facts(&self) -> serde_json::Value {
        serde_json::json!({
            "boxed": self.boxed,
            "too_small": self.small,
            "too_large": self.large,
            "flat": self.flat,
            "sparse": self.sparse,
        })
    }
}

/// How much of the box from `low` to `high` a model made of `triangles`
/// fills. The model is seen along each of the box's three axes in turn, and
/// its outline is drawn on a grid over the box's face there. The share of
/// the grid's cells the outline covers is how much of that face the model
/// fills, from 0 to 1. The fill's x is the share seen along x, its y along
/// y and its z from above. A crate fills nearly all of its box from every
/// side. A pile of planks fills its box from above, but little of it from
/// the side.
pub fn fill(triangles: &[[Vec3; 3]], low: Vec3, high: Vec3) -> Vec3 {
    let size = (high - low).max(Vec3::splat(1e-4));
    let cells = FILL_GRID as f32;
    Vec3::from_array(std::array::from_fn(|axis| {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut covered = [false; FILL_GRID * FILL_GRID];
        for triangle in triangles {
            let flat = triangle.map(|p| {
                let at = (p - low) / size * cells;
                Vec2::new(at[u], at[v])
            });
            cover(&mut covered, flat);
        }
        covered.iter().filter(|&&cell| cell).count() as f32 / covered.len() as f32
    }))
}

/// Marks the cells of a `FILL_GRID` grid whose middles lie in the triangle
/// `[a, b, c]` (in cells). A triangle seen edge on covers none.
fn cover(covered: &mut [bool], [a, b, c]: [Vec2; 3]) {
    let area = (b - a).perp_dot(c - a);
    if area.abs() < 1e-9 {
        return;
    }
    let last = FILL_GRID as i32 - 1;
    let first_cell = |x: f32| ((x - 0.5).ceil() as i32).clamp(0, last + 1);
    let last_cell = |x: f32| ((x - 0.5).floor() as i32).clamp(-1, last);
    let (low, high) = (a.min(b).min(c), a.max(b).max(c));
    for row in first_cell(low.y)..=last_cell(high.y) {
        for column in first_cell(low.x)..=last_cell(high.x) {
            let p = Vec2::new(column as f32 + 0.5, row as f32 + 0.5);
            let inside = [(a, b), (b, c), (c, a)]
                .iter()
                .all(|&(from, to)| (to - from).perp_dot(p - from) * area.signum() >= 0.0);
            if inside {
                covered[row as usize * FILL_GRID + column as usize] = true;
            }
        }
    }
}

/// The boxes of the shown placeables, as last written to `AREA_BOXES`, by
/// root and model, for picking the ones near the camera each frame. Each
/// also has the light of each of its kept tiles, as its place in the
/// scene's lights (`scene::SceneLights::all`). `placed` is each shown
/// placeable's root and box as last planned, to tell when one appears,
/// moves or goes.
#[derive(Resource, Default)]
struct Boxes {
    shown: Vec<(Entity, usize, GpuBox, [Option<usize>; 3])>,
    placed: Vec<(Entity, Vec4, Vec4, Vec4)>,
}

/// The casters and their capsules, as the shader reads them. In its buffer a
/// `FinePlan` follows, which is only sent in a frame that has one.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct ShadowList {
    /// 1 shows the rooms' shadows alone (`KJK_SHADOW_DEBUG`), for checking
    /// them. 2 shows how they are made (`odyssey_room_shadow.wesl`'s `room_shadow`). 3
    /// shows the shadow tiles' atlas over the rooms. 5 shows the
    /// acceleration structures of the characters, placeables and doors
    /// while they are traced, under Ultra (`ray_structures`). 6 shows the
    /// rooms' structures the same way. Both are as 1 when nothing is
    /// traced.
    pub debug: u32,
    /// How many of `casters` cast.
    pub count: u32,
    /// How many of `near_boxes` are traced.
    pub box_count: u32,
    /// How many of `tiles` are drawn.
    pub tile_count: u32,
    /// 1 with Shadows at Low. A tile lookup then reads one depth
    /// comparison, and the room's light from overhead is not shaded.
    pub low: u32,
    /// 1 under Shadows at Ultra: each light's shadow is one ray toward it,
    /// traced against the scene's acceleration structures
    /// (`odyssey_ray_shadows.wesl`'s `ray_visibility`, `ray_structures`).
    pub rays: u32,
    /// A sphere holding every caster's reach (`SHADOW_REACH`), and one
    /// holding every near box's reach (`BOX_REACH`). A point outside both
    /// traces nothing.
    pub reach: Vec4,
    pub box_reach: Vec4,
    pub casters: [GpuCaster; CASTERS],
    pub capsules: [GpuCapsule; CAPSULES],
    /// The boxes nearest the camera. Each one's x is its place in
    /// `AREA_BOXES`. Bit i of its y is set when light i of the light list
    /// casts its shadow. Its z is its placeable's model (`OWNER_TAG`). Its
    /// w holds, 6 bits each, the light of each of its kept tiles: its place
    /// in the light list plus 1, or 0 when that light is not in the list
    /// now.
    pub near_boxes: [UVec4; NEAR_BOXES],
    /// The shadow tiles drawn this frame (`GpuCaster::tiles`).
    pub tiles: [GpuTile; TILES],
    /// The plans of the ground, which say what shades a pixel
    /// (`shade_plan::Plan`). `ground` is `Plan::frame`. `plan_near` is
    /// `Plan::near`, two cells to an element.
    pub ground: Vec4,
    /// x is 1 when the characters' shadows come from the fine plan, and y is 1
    /// when a fight's light shines then. z is the `LampFlicker` of the frame.
    pub planned: UVec4,
    pub plan_near: [UVec4; COARSE * COARSE / 2],
}

impl Default for ShadowList {
    fn default() -> ShadowList {
        ShadowList {
            debug: 0,
            count: 0,
            box_count: 0,
            tile_count: 0,
            low: 0,
            rays: 0,
            reach: Vec4::ZERO,
            box_reach: Vec4::ZERO,
            casters: [GpuCaster::default(); CASTERS],
            capsules: [GpuCapsule::default(); CAPSULES],
            near_boxes: [UVec4::ZERO; NEAR_BOXES],
            tiles: [GpuTile::default(); TILES],
            ground: Vec4::ZERO,
            planned: UVec4::ZERO,
            plan_near: [UVec4::ZERO; COARSE * COARSE / 2],
        }
    }
}

/// The options' Shadows (`settings`, `display.shadows`). A fight's lights
/// are its lit blades, bolts and flashes. A character without a tile casts
/// from its capsules, which the shader traces at each pixel for every
/// light that casts. A fight with many lit blades costs the GPU most.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShadowSettings {
    /// Nothing casts.
    Off,
    /// Only the `LOW_TILE_CASTERS` characters nearest the camera cast. Each
    /// casts from a tile under each of the `LOW_TILE_LIGHTS` lamps, suns or
    /// fight's lights that light it most. A tile lookup reads one depth comparison, so the edge is hard.
    /// No capsule and no box is traced for a light, and placeables cast
    /// nothing. They are left out because their lookups would add to every
    /// pixel near them, where the Low before the tiles drew none for most
    /// of them.
    Low,
    /// The area's lamps, its sun and every one of a fight's lights cast.
    /// The characters nearest the camera cast from their own meshes under
    /// the lamps and the sun that light them most (`shadow_tiles`). The
    /// rest cast from every capsule.
    #[default]
    High,
    /// Every light casts as at High, by one ray toward the light against
    /// the characters' and placeables' own meshes (`ray_structures`). No
    /// tile is drawn. It needs a card with ray queries, and TAA or DLSS.
    /// Without them it draws as High does (`drawn`).
    Ultra,
}

impl ShadowSettings {
    /// The setting's value as the settings file holds it.
    pub fn named(value: &str) -> ShadowSettings {
        match value {
            "off" => ShadowSettings::Off,
            "low" => ShadowSettings::Low,
            "ultra" => ShadowSettings::Ultra,
            _ => ShadowSettings::High,
        }
    }

    /// What the frame draws. While the acceleration structures are traced
    /// (`traced`, `crate::render_options::RayQueries`), that is Ultra, also when
    /// `KJK_RAYS=on` asks for Ultra over another setting. Otherwise Ultra
    /// draws as High does, on a card without ray queries or under MSAA.
    pub fn drawn(self, traced: bool) -> ShadowSettings {
        match self {
            _ if traced => ShadowSettings::Ultra,
            ShadowSettings::Ultra => ShadowSettings::High,
            other => other,
        }
    }

    /// Whether anything casts.
    pub fn on(self) -> bool {
        self != ShadowSettings::Off
    }

    /// How many of a fight's lights may cast from one character.
    fn fight_lights(self) -> usize {
        match self {
            ShadowSettings::Off => 0,
            ShadowSettings::Low => LOW_FIGHT_LIGHTS,
            ShadowSettings::High => HIGH_FIGHT_LIGHTS,
            ShadowSettings::Ultra => usize::MAX,
        }
    }

    /// Whether Shadows is Low, drawn from tiles.
    fn low(self) -> bool {
        self == ShadowSettings::Low
    }

    /// How many characters nearest the camera get tiles, and under how many
    /// lights each.
    fn tiles(self) -> (usize, usize) {
        match self {
            ShadowSettings::High => (TILE_CASTERS, TILE_LIGHTS),
            ShadowSettings::Low => (LOW_TILE_CASTERS, LOW_TILE_LIGHTS),
            _ => (0, 0),
        }
    }
}

/// How many of a fight's lights may take a character's tile with Shadows
/// at Low. The one that lights the character most is weighed against the
/// lamps and the sun.
const LOW_FIGHT_LIGHTS: usize = 1;

/// How many of a fight's lights may cast from one character with Shadows
/// at High: the ones that light it most. In a fight of 16 lit blades every
/// blade cast from every character near it, and the frame rate fell (#395).
/// The lights past these still light the character.
const HIGH_FIGHT_LIGHTS: usize = 3;

/// How many characters nearest the camera get a tile with Shadows at Low.
/// Only they are listed for the shader. The rest cast no shadow, and do
/// not darken the floor under their feet.
const LOW_TILE_CASTERS: usize = 4;

/// How many lights get a tile of one character with Shadows at Low: the
/// ones that light it most. A sun is always counted as lighting a character
/// most, so under Tatooine's two suns both cast, and one sun leaves room
/// for the strongest lamp or fight's light.
const LOW_TILE_LIGHTS: usize = 2;

/// A character that may cast this frame. Its capsules are in Bevy world
/// space. Each is the segment between its two ends and its radius.
pub struct Caster {
    /// Its body's root, which tells one character from another between
    /// frames. A limb that a cut took off a body casts on its own, and its
    /// root is the node of the limb's first part (`play_view::cast_shadows`).
    pub root: Entity,
    /// Its body's model in the scene's models. Its meshes carry it in
    /// their tag (`OWNER_TAG`).
    pub model: usize,
    pub capsules: Vec<(Vec3, Vec3, f32)>,
    /// It is a limb cut off its body. What the body holds stays with the
    /// body, so the limb's tile is not fitted to it (`HeldReach`).
    pub limb: bool,
}

/// The characters that may cast this frame, and what tells whether a light
/// sees them. The play view fills it each frame.
#[derive(Resource, Default)]
pub struct Casters {
    pub bodies: Vec<Caster>,
    pub sight: Option<Sight>,
}

/// The ground under a character is looked for from this far over its lowest
/// point (metres), and as far below that.
const ANKLE: f32 = 0.3;

/// The level's walls and floors, and its doors as they stand, for the
/// lines from the lights to the characters.
pub struct Sight {
    pub level: sim::Level,
    pub doors: Option<Vec<u8>>,
}

/// What a line between a light and a character met.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Clear,
    Blocked,
    /// It started inside something solid both ways.
    Solid,
}

impl Sight {
    /// Whether a line from a light at `light` reaches within `near` of a
    /// character's chest at `chest` (Bevy world space) before it meets
    /// anything solid. The level's collision holds the characters' bodies
    /// too, so the line is traced from the light. A light inside its own
    /// fixture starts in solid, and then the line is traced from the chest
    /// and passes within `LIGHT_NEAR` of the light.
    fn line(&self, light: Vec3, chest: Vec3, near: f32) -> Line {
        let to_game = crate::scene::game_to_bevy().inverse();
        let trace = |from: Vec3, to: Vec3| {
            self.level.line(
                self.doors.as_deref(),
                (to_game * from).to_array(),
                (to_game * to).to_array(),
            )
        };
        let length = light.distance(chest);
        let down = trace(light, chest);
        if !down.start_solid {
            return match down.fraction * length >= length - near {
                true => Line::Clear,
                false => Line::Blocked,
            };
        }
        let up = trace(chest, light);
        match (up.start_solid, up.fraction * length >= length - LIGHT_NEAR) {
            (true, _) => Line::Solid,
            (false, true) => Line::Clear,
            (false, false) => Line::Blocked,
        }
    }

    /// What the line between `light` and a character's chest at `chest`
    /// meets, the character's sphere being `radius` wide. The sun is tested
    /// along its direction, not to where it hangs far over the area. A lamp
    /// is tested to where it hangs. A lamp that line does not reach, and
    /// that hangs more than `SIGHT_ABOVE` over the chest, is then tested to
    /// the point `SIGHT_ABOVE` over the chest under it. The lamp sees the
    /// character when either line is clear. The point under a lamp alone
    /// was not enough: under the Star Forge's high lamps it lies behind the
    /// hall's struts, and a character the lamp saw cast no shadow.
    fn sees(&self, light: &GpuLight, chest: Vec3, radius: f32) -> Line {
        sight_of(light, chest, |from| self.line(from, chest, radius))
    }

    /// Supporting floor height (Bevy world Y) directly beneath a caster at
    /// `centre`, traced up to `MAX_JUMP_DROP` metres down, or `fallback` when
    /// no surface lies within that drop.
    fn floor_y(&self, centre: Vec3, fallback: f32) -> f32 {
        const MAX_JUMP_DROP: f32 = 16.0;
        (self.floor_under(centre, MAX_JUMP_DROP)).map_or(fallback, |floor| floor.min(fallback))
    }

    /// How high the floor under `from` is, if there is any within `drop`
    /// metres.
    fn floor_under(&self, from: Vec3, drop: f32) -> Option<f32> {
        let to_game = crate::scene::game_to_bevy().inverse();
        let to_bevy = crate::scene::game_to_bevy();
        let end = from - Vec3::Y * drop;
        let met = self.level.line(
            self.doors.as_deref(),
            (to_game * from).to_array(),
            (to_game * end).to_array(),
        );
        (!met.start_solid && met.fraction < 1.0).then(|| (to_bevy * Vec3::from_array(met.end)).y)
    }
}

/// Extra shadow reach (metres beyond `SHADOW_REACH`) granted to an airborne
/// caster whose feet stand above its supporting `floor_y`.
fn airborne_reach(sphere: Vec4, floor_y: f32) -> f32 {
    let aloft = ((sphere.y - sphere.w) - floor_y).max(0.0);
    (aloft * 2.5).min(14.0)
}

/// Where the line to a character's chest starts from a sun that lies `way` of
/// it.
fn toward_sun(chest: Vec3, way: Vec3) -> Vec3 {
    chest + way * 60.0
}

/// The chest of a character whose sphere is `radius` wide about `centre`.
fn chest_of(centre: Vec3, radius: f32) -> Vec3 {
    centre + Vec3::Y * (radius - SIGHT_BELOW_TOP).max(0.0)
}

/// `Sight::sees`'s rule. `line` says what the line from a point to the
/// chest meets.
fn sight_of(light: &GpuLight, chest: Vec3, line: impl Fn(Vec3) -> Line) -> Line {
    let at = light.position_radius.truncate();
    if is_sun(light) {
        return line(toward_sun(chest, (at - chest).normalize_or_zero()));
    }
    let met = line(at);
    let under = chest.y + SIGHT_ABOVE;
    if met == Line::Blocked && at.y > under {
        return line(at.with_y(under));
    }
    met
}

/// A room surface, for the rays that find where blaster bolts and blades
/// meet the rooms.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub corners: [Vec3; 3],
}

/// Each room's surfaces in Bevy world space, by room (`LoadedScene::rooms`).
#[derive(Resource, Default)]
pub struct RoomSurfaces(pub Vec<Vec<Surface>>);

/// Which shadow tiles Shadows at High draws: the characters' and the
/// placeables' (`KJK_SHADOW_TILES` unset), the characters' alone
/// (`characters`), or none (`off`), so a bench can compare them in one
/// build.
fn tiles_wanted() -> (bool, bool) {
    static WANTED: std::sync::OnceLock<(bool, bool)> = std::sync::OnceLock::new();
    *WANTED.get_or_init(|| match std::env::var("KJK_SHADOW_TILES").as_deref() {
        Ok("off") => (false, false),
        Ok("characters") => (true, false),
        _ => (true, true),
    })
}

/// `KJK_SHADOW_DEBUG` set. The rooms then show their shadows alone. `7` is
/// the light kinds' trial instead: the rooms keep half of their baked
/// light, so a light added by `KJK_FOUND_LIGHTS` shows how it shines. `8`
/// is the fitted lights' trial with a bake of their light in the rooms'
/// lightmaps (`crate::light_mode::baked_area`). `None` when the variable is not
/// set: the fitted lights' mode and the area being drawn decide
/// (`crate::light_mode::trial_of_area`).
struct ShadowDebug(Option<u32>);

impl Default for ShadowDebug {
    fn default() -> ShadowDebug {
        ShadowDebug(match std::env::var("KJK_SHADOW_DEBUG").as_deref() {
            Ok("2") => Some(2),
            Ok("3") => Some(3),
            Ok("4") => Some(4),
            Ok("5") => Some(5),
            Ok("6") => Some(6),
            Ok("7") => Some(7),
            Ok(_) => Some(1),
            Err(_) => None,
        })
    }
}

/// Whether each light saw each character when last tested. The key is the
/// character's root and the light's place rounded to `SIGHT_MOVE`, so a
/// light carried about is traced again only every half metre. The value is
/// where the character's chest was, whether the light saw it, and the
/// frame it was last asked for.
#[derive(Default)]
struct Seen(HashMap<(Entity, [i32; 3]), (Vec3, bool, u32)>);

impl Seen {
    /// Whether the light at `at` sees the character `root`, whose chest is at
    /// `chest`. `line` traces the line between them. It is asked only when the
    /// answer is not known, and then no more often than `SIGHT_TESTS` in the
    /// frame `frame`.
    fn clear(
        &mut self,
        (root, at): (Entity, Vec3),
        chest: Vec3,
        frame: u32,
        traced: &mut Traced,
        line: impl FnOnce() -> Line,
    ) -> bool {
        let key = (root, (at / SIGHT_MOVE).round().as_ivec3().to_array());
        match self.0.get_mut(&key) {
            Some((was, clear, asked)) if was.distance(chest) < SIGHT_MOVE => {
                *asked = frame;
                *clear
            }
            _ if traced.tested >= SIGHT_TESTS => {
                traced.deferred += 1;
                false
            }
            _ => {
                traced.tested += 1;
                let line = line();
                traced.solid += usize::from(line == Line::Solid);
                let clear = line != Line::Blocked;
                self.0.insert(key, (chest, clear, frame));
                clear
            }
        }
    }
}

/// The lines traced this frame and what they met, for the budget and the
/// dump.
#[derive(Default)]
struct Traced {
    tested: usize,
    blocked: usize,
    /// Lines that started in solid both ways. Such a light casts, as the
    /// test cannot tell.
    solid: usize,
    /// Pairs left for a later frame (`SIGHT_TESTS`).
    deferred: usize,
    /// Lights held by the body they would shade (`HELD_REACH`).
    held: usize,
}

/// Tracks placeable look/animation mutations so Layer 1 kept shadow tiles and
/// room occlusion queries invalidate cleanly when dynamic placeables change.
#[derive(Resource, Default)]
pub struct PlaceablePoseEpoch {
    pub global: u64,
    /// Incremented only on discrete placeable state/look changes (`own_fx::look`),
    /// never on continuous looping ambient animations (`own_fx::pose`), so kept
    /// shadow plans and room occlusion queries only invalidate when geometry/state changes.
    pub discrete_global: u64,
    pub by_model: HashMap<usize, u64>,
    pub consecutive_moving: HashMap<usize, u32>,
}

impl PlaceablePoseEpoch {
    pub fn note_changed(&mut self, model: usize, continuous: bool) {
        if continuous {
            let count = self.consecutive_moving.entry(model).or_insert(0);
            *count = count.saturating_add(1);
            if *count % 4 != 1 {
                return;
            }
        } else {
            self.consecutive_moving.remove(&model);
            self.discrete_global = self.discrete_global.wrapping_add(1);
        }
        self.global = self.global.wrapping_add(1);
        let entry = self.by_model.entry(model).or_insert(0);
        *entry = entry.wrapping_add(1);
    }

    pub fn note_idle(&mut self, model: usize) {
        if let Some(count) = self.consecutive_moving.get_mut(&model) {
            if *count > 0 {
                *count = 0;
                return;
            }
            self.consecutive_moving.remove(&model);
            self.global = self.global.wrapping_add(1);
            let entry = self.by_model.entry(model).or_insert(0);
            *entry = entry.wrapping_add(1);
        }
    }
}

/// Persistent LRU allocator for Layer 0 character shadow tile atlas slots so
/// idle characters keep identical atlas coordinates even as neighbors churn.
pub(crate) struct StickyTileSlots {
    frame: u64,
    assigned: HashMap<(Entity, u64), (usize, u64)>,
    owner: [Option<(Entity, u64)>; TILES],
}

impl Default for StickyTileSlots {
    fn default() -> Self {
        Self {
            frame: 0,
            assigned: HashMap::new(),
            owner: [None; TILES],
        }
    }
}

impl StickyTileSlots {
    pub(crate) fn clear(&mut self) {
        self.assigned.clear();
        self.owner = [None; TILES];
        self.frame = 0;
    }

    pub(crate) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    pub(crate) fn take(&mut self, caster: Entity, light_key: u64) -> Option<usize> {
        let key = (caster, light_key);
        if let Some(&(slot, _)) = self.assigned.get(&key) {
            self.assigned.insert(key, (slot, self.frame));
            return Some(slot);
        }
        let chosen = if let Some(free) = self.owner.iter().position(Option::is_none) {
            free
        } else {
            let (evict_slot, old_key) = self
                .owner
                .iter()
                .enumerate()
                .filter_map(|(slot, owner)| {
                    let k = (*owner)?;
                    let &(_, last_frame) = self.assigned.get(&k)?;
                    (last_frame < self.frame).then_some((last_frame, slot, k))
                })
                .min_by_key(|&(last_frame, ..)| last_frame)
                .map(|(_, slot, k)| (slot, k))?;
            self.assigned.remove(&old_key);
            evict_slot
        };
        self.owner[chosen] = Some(key);
        self.assigned.insert(key, (chosen, self.frame));
        Some(chosen)
    }
}

fn sticky_light_key(light: &GpuLight, index: usize) -> u64 {
    if light.kind.z == LIGHT_COMBAT {
        return (1u64 << 63) | (index as u64);
    }
    let [x, y, z, w] = light.position_radius.to_array().map(f32::to_bits);
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for v in [x, y, z, w] {
        h ^= u64::from(v);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h & !(1u64 << 63)
}

fn frustum_cull_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("KJK_SHADOW_FRUSTUM_CULL").as_deref() != Ok("off"))
}

pub(crate) fn reaches_visible_room(unseen: UVec4, shown: &[bool]) -> bool {
    if shown.is_empty() {
        return true;
    }
    let words = unseen.to_array();
    shown.iter().enumerate().any(|(room, &is_shown)| {
        if !is_shown {
            return false;
        }
        if room >= 128 {
            return true;
        }
        let word = words[room / 32];
        let bit = 1u32 << (room % 32);
        (word & bit) == 0
    })
}

pub(crate) fn shadow_volume_in_frustum(
    centre: Vec3,
    radius: f32,
    reach: f32,
    lights: &[GpuLight],
    bits: u32,
    eye: Vec3,
    frustum: &Frustum,
) -> bool {
    let safe = radius + 2.5;
    if centre.distance_squared(eye) <= safe * safe {
        return true;
    }
    let pad = Vec3::splat(radius * 1.5);
    let mut low = centre - pad;
    let mut high = centre + pad;
    let mut active = bits;
    while active != 0 {
        let i = active.trailing_zeros() as usize;
        active &= active - 1;
        if let Some(light) = lights.get(i) {
            let lpos = light.position_radius.truncate();
            let dir = (centre - lpos).normalize_or_zero();
            if dir != Vec3::ZERO {
                let dist = if is_sun(light) {
                    reach
                } else {
                    let remaining =
                        (light.position_radius.w + light.way.w - lpos.distance(centre)).max(0.0);
                    reach.min(remaining)
                };
                let tip = centre + dir * dist;
                low = low.min(tip - pad);
                high = high.max(tip + pad);
            }
        }
    }
    frustum.intersects_obb_identity(&Aabb::from_min_max(low, high))
}

pub struct ShadowsPlugin;

impl Plugin for ShadowsPlugin {
    fn build(&self, app: &mut App) {
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &AREA_SHADOWS,
                ShaderBuffer::new(
                    shadow_bytes(&ShadowList::default(), Some(&FinePlan::default())),
                    default(),
                ),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &AREA_BOXES,
                crate::shader_data::buffer_of(&BoxList::default()),
            );
        app.init_resource::<RoomSurfaces>()
            .init_resource::<ShadowSettings>()
            .init_resource::<Casters>()
            .init_resource::<Lamps>()
            .init_resource::<Boxes>()
            .init_resource::<TilePlan>()
            .init_resource::<CasterSlots>()
            .init_resource::<KeptPlan>()
            .init_resource::<PlaceablePoseEpoch>()
            .add_systems(
                PostUpdate,
                (place_boxes, upload.in_set(Uploaded))
                    .chain()
                    .after(bevy::transform::TransformSystems::Propagate)
                    .after(crate::play_view::ShadowsCast),
            );
    }
}

/// The casters and the tile plan are written for this frame.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Uploaded;

fn is_sun(light: &GpuLight) -> bool {
    light.position_radius.w >= SUN_RADIUS
}

/// The sphere holding `capsules`: its centre and radius.
fn bounds(capsules: &[(Vec3, Vec3, f32)]) -> (Vec3, f32) {
    let (low, high) = capsules.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(low, high), &(a, b, r)| (low.min(a.min(b) - r), high.max(a.max(b) + r)),
    );
    let centre = (low + high) * 0.5;
    let radius = capsules
        .iter()
        .map(|&(a, b, r)| centre.distance(a).max(centre.distance(b)) + r)
        .fold(0.0, f32::max);
    (centre, radius)
}

/// How far `capsules` reach from the upright line through `centre` (metres).
/// A standing body is far slimmer than the sphere that holds it, so the shader
/// passes over most of the bodies near a pixel without reading their capsules.
fn breadth(capsules: &[(Vec3, Vec3, f32)], centre: Vec3) -> f32 {
    capsules
        .iter()
        .flat_map(|&(a, b, r)| [(a, r), (b, r)])
        .map(|(end, r)| end.xz().distance(centre.xz()) + r)
        .fold(0.0, f32::max)
}

/// What `plan_ground` found last.
static GROUND_PLANNED: AtomicBool = AtomicBool::new(false);

/// Whether the characters' shadows on the rooms come from the fine plan of the
/// ground (`shade_plan`). The rooms' shaders then hold the plan's code in the
/// place of the code that looks for the characters near each pixel
/// (`odyssey.wesl`'s `GROUND_PLAN`). Next to it that code took another
/// millisecond of the graphics card's time, although none of it ran.
pub fn ground_planned() -> bool {
    GROUND_PLANNED.load(Ordering::Relaxed)
}

/// Finds whether `scene`'s shadows come from the plan of the ground, and says
/// whether that changed. They do in a living area, where it takes too long to
/// find the crowd's shadows on the rooms' baked light at each pixel. Shadows
/// at Low and Ultra have their own way.
pub fn plan_ground(
    scene: Option<&crate::viewer::LoadedScene>,
    settings: ShadowSettings,
    traced: bool,
) -> bool {
    let planned = settings.drawn(traced) == ShadowSettings::High
        && scene.is_some_and(|scene| scene.lighting_mode == Mode::Baked && scene.is_living());
    GROUND_PLANNED.swap(planned, Ordering::Relaxed) != planned
}

/// What the fine plan needs besides the casters.
struct Ground<'a> {
    lamps: &'a [Lamp],
    /// The ways to the suns that see each caster.
    suns: &'a [SunsOn],
    /// How high the ground under each caster's feet is.
    levels: &'a [f32],
}

/// Lays the shadows of `list`'s casters out on the ground (`shade_plan`), on
/// the coarse plan and, with `ground`, on the fine one. Each caster's shadows
/// are traced as far as `reaches` says, and the camera is at `eye`.
fn lay_out(
    list: &mut ShadowList,
    eye: Vec3,
    reaches: &[Vec4],
    lights: &[GpuLight],
    ground: Option<Ground>,
) -> Option<Box<FinePlan>> {
    let capsules_of = |caster: &GpuCaster| {
        let first = caster.lights.y as usize;
        &list.capsules[first..first + caster.lights.z as usize]
    };
    let bodies: Vec<Body> = (list.casters.iter().zip(reaches))
        .enumerate()
        .map(|(slot, (caster, reach))| {
            let capsules = capsules_of(caster);
            Body {
                centre: caster.sphere.truncate(),
                reach: reach.w,
                breadth: f32::from_bits(caster.tiles.w),
                top: (capsules.iter())
                    .map(|c| c.a.y.max(c.b.y) + c.a.w)
                    .fold(f32::MIN, f32::max),
                floor: f32::from_bits(caster.tiles.z),
                level: ground.as_ref().map_or(0.0, |ground| ground.levels[slot]),
                unseen: caster.unseen,
            }
        })
        .collect();
    let mut plan = Plan::new(list.reach, eye, &bodies);
    let fine = ground.map(|ground| {
        let limbs: Vec<Limbs> = (list.casters[..bodies.len()].iter())
            .map(|caster| Limbs::new(capsules_of(caster)))
            .collect();
        let fight = lights.iter().any(|light| light.kind.z == LIGHT_COMBAT);
        list.planned.x = 1;
        list.planned.y = u32::from(fight);
        for (slot, (body, caster)) in bodies.iter().zip(&list.casters).enumerate() {
            // A fight's light may read a tile, which holds the robe's hem and
            // the caster's weapon too (`GpuCaster::tiles`).
            let whole = Body {
                breadth: caster.sphere.w,
                top: caster.sphere.y + caster.sphere.w,
                ..*body
            };
            for (index, light) in lights.iter().enumerate() {
                if light.kind.z == LIGHT_COMBAT && caster.lights.x & (1 << index) != 0 {
                    let (at, reach) = (light.position_radius.truncate(), light.position_radius.w);
                    plan.fight(slot, &whole, at, light.way.w, reach);
                }
            }
        }
        plan.shade(&bodies, &limbs, ground.lamps, ground.suns)
    });
    list.ground = plan.frame();
    for (to, two) in list.plan_near.iter_mut().zip(plan.near.as_chunks::<2>().0) {
        *to = two[0].extend(two[1].x).extend(two[1].y);
    }
    fine
}

/// The bytes that `AREA_SHADOWS` starts with. Without a `fine` plan they are a
/// small part of it.
fn shadow_bytes(list: &ShadowList, fine: Option<&FinePlan>) -> Vec<u8> {
    let mut bytes = crate::shader_data::encoded(list);
    if let Some(fine) = fine {
        bytes.extend(crate::shader_data::encoded(fine));
    }
    bytes
}

/// The smallest sphere holding spheres `one` and `other` (xyz the centre,
/// w the radius).
pub fn spheres_joined(one: Vec4, other: Vec4) -> Vec4 {
    let apart = one.truncate().distance(other.truncate());
    if apart + other.w <= one.w {
        return one;
    }
    if apart + one.w <= other.w {
        return other;
    }
    let radius = (apart + one.w + other.w) * 0.5;
    let toward = (other.truncate() - one.truncate()) / apart.max(1e-6);
    (one.truncate() + toward * (radius - one.w)).extend(radius)
}

/// The capsule a ragdoll's solid stands for, in its node's frame. A
/// capsule is itself. A droid's box is a capsule along its longest side,
/// as wide as the mean of its other two sides.
pub(crate) fn capsule_of(solid: &ragdoll::Solid) -> (Vec3, Vec3, f32) {
    match *solid {
        ragdoll::Solid::Capsule {
            ends: [a, b],
            radius,
        } => (a, b, radius),
        ragdoll::Solid::Cuboid { centre, turn, half } => {
            let mut sides = [(half.x, Vec3::X), (half.y, Vec3::Y), (half.z, Vec3::Z)];
            sides.sort_by(|a, b| b.0.total_cmp(&a.0));
            let radius = (sides[1].0 + sides[2].0) * 0.5;
            let along = turn * sides[0].1 * (sides[0].0 - radius).max(0.0);
            (centre - along, centre + along, radius)
        }
    }
}

/// How far `at` lies outside the skin of `capsules` (metres).
fn outside_capsules(capsules: &[(Vec3, Vec3, f32)], at: Vec3) -> f32 {
    capsules
        .iter()
        .map(|&(a, b, r)| {
            let ab = b - a;
            let along = ((at - a).dot(ab) / ab.length_squared().max(1e-8)).clamp(0.0, 1.0);
            at.distance(a + ab * along) - r
        })
        .fold(f32::MAX, f32::min)
}

/// How far `at` lies outside box `b` (metres).
fn outside_box(b: &GpuBox, at: Vec3) -> f32 {
    let d = at - b.centre.truncate();
    let local = Vec3::new(
        d.dot(b.x.truncate()),
        d.dot(b.y.truncate()),
        d.dot(b.z.truncate()),
    );
    let out = local.abs() - Vec3::new(b.x.w, b.y.w, b.z.w);
    out.max(Vec3::ZERO).length() + out.max_element().min(0.0)
}

/// The point of `light` nearest `to`: on its line for a bolt in flight,
/// else the light itself (`odyssey_light_list.wesl`'s `fight_point`).
fn light_point(light: &GpuLight, to: Vec3) -> Vec3 {
    let at = light.position_radius.truncate();
    let half = light.way.w;
    if half <= 0.0 {
        return at;
    }
    let way = light.way.truncate();
    at + way * (to - at).dot(way).clamp(-half, half)
}

/// Which lights of `lights` cast a character's shadow, as bits. A light
/// casts when it reaches the character's sphere and, unless it is a
/// fight's light, when it sees the character's chest (`seen`). A light
/// that only brightens the ambient casts none. Of a fight's lights, the
/// `fights` that light the character most cast. A light `outside` says is
/// within `HELD_REACH` of the body casts none.
fn casting_lights(
    lights: &[GpuLight],
    (root, centre, radius): (Entity, Vec3, f32),
    (fights, outside): (usize, &dyn Fn(Vec3) -> f32),
    (sight, seen, frame): (Option<&Sight>, &mut Seen, u32),
    traced: &mut Traced,
) -> u32 {
    let chest = chest_of(centre, radius);
    let mut bits = 0u32;
    // The fight's lights that cast, each with how much it lights the
    // character.
    let mut fight_lights: Vec<(f32, usize)> = Vec::new();
    for (index, light) in lights.iter().enumerate() {
        if light.kind.x != 0 {
            continue;
        }
        let fight = light.kind.z == LIGHT_COMBAT;
        if fight && fights == 0 {
            continue;
        }
        let at = light.position_radius.truncate();
        let reach = light.position_radius.w + light.way.w + radius;
        if at.distance_squared(centre) >= reach * reach {
            continue;
        }
        if outside(light_point(light, centre)) < HELD_REACH {
            traced.held += 1;
            continue;
        }
        let clear = fight
            || sight.is_none_or(|sight| {
                seen.clear((root, at), chest, frame, traced, || {
                    sight.sees(light, chest, radius)
                })
            });
        if !clear {
            traced.blocked += 1;
        } else if fight {
            let near = 1.0 - (at.distance(centre) / reach).min(1.0);
            let colour = light.color_multiplier;
            fight_lights.push((
                colour.truncate().max_element() * colour.w * near * near,
                index,
            ));
        } else {
            bits |= 1 << index;
        }
    }
    fight_lights.sort_by(|a, b| b.0.total_cmp(&a.0));
    for &(_, index) in fight_lights.iter().take(fights) {
        bits |= 1 << index;
    }
    bits
}

/// A tile's shape: `width` at its caster's centre (metres), its depth range's
/// `near` and `far` ends (metres from the light), `sun` for the sun's flat
/// projection, and `reach` for the light's maximum reach along the tile view
/// axis (`1e9` for suns).
#[derive(Clone, Copy, Debug)]
struct TileShape {
    width: f32,
    near: f32,
    far: f32,
    sun: bool,
    reach: f32,
}

/// A light with a tile of a caster: its place in its list, its view and
/// projection, and the tile's shape.
type TileLight = (usize, Mat4, TileShape);

/// The tile the shader reads for a tile of `shape` at `rect` (texels) of
/// `layer` in an atlas of `atlas_size` texels a side.
fn gpu_tile_for(
    view_proj: Mat4,
    rect: UVec4,
    shape: TileShape,
    layer: u32,
    atlas_size: u32,
) -> GpuTile {
    let atlas = atlas_size as f32;
    GpuTile {
        view_proj,
        rect: rect.as_vec4() / atlas,
        span: Vec4::new(shape.width, 1.0 / atlas, layer as f32, 0.0),
        depth: Vec4::new(
            shape.near,
            shape.far,
            if shape.sun { 1.0 } else { 0.0 },
            shape.reach,
        ),
    }
}

#[cfg(feature = "probes")]
fn gpu_tile(view_proj: Mat4, rect: UVec4, shape: TileShape, layer: u32) -> GpuTile {
    gpu_tile_for(view_proj, rect, shape, layer, ATLAS_SIZE)
}

/// The light's view and projection for a tile of a caster in the sphere at
/// `centre` of `radius`. A lamp looks at the sphere and its view just holds
/// it. The sun looks along its direction and its view is a square as wide
/// as the sphere. Each depth range holds the sphere. The second value is
/// the tile's shape.
///
/// A lamp too near the sphere to fit it (`TILE_FIT`) gets no view, unless
/// `near_too` is set (Shadows at Low, where no capsules stand in). Its view
/// then looks at the sphere's centre, `NEAR_VIEW` radians to each side, and
/// its depth range starts `NEAR_START` metres from the light. The parts of
/// the caster outside that view cast nothing. A fight's light is most often
/// this near: an enemy's blade a metre from a character.
fn tile_view(
    light: &GpuLight,
    centre: Vec3,
    radius: f32,
    near_too: bool,
) -> Option<(Mat4, TileShape)> {
    let at = light.position_radius.truncate();
    let to_light = (at - centre).normalize_or_zero();
    if to_light == Vec3::ZERO || radius <= 0.0 {
        return None;
    }
    let up = if to_light.y.abs() > 0.99 {
        Vec3::X
    } else {
        Vec3::Y
    };
    if is_sun(light) {
        let eye = centre + to_light * radius * 2.0;
        let view = glam::camera::rh::view::look_at_mat4(eye, centre, up);
        let projection =
            bevy::math::proj::orthographic(-radius, radius, -radius, radius, radius, radius * 3.0);
        return Some((
            projection * view,
            TileShape {
                width: radius * 2.0,
                near: radius,
                far: radius * 3.0,
                sun: true,
                reach: 1e9,
            },
        ));
    }
    let distance = at.distance(centre);
    let (half, near) = if distance >= radius * TILE_FIT {
        ((radius / distance).asin(), distance - radius)
    } else if near_too && distance > NEAR_START {
        (NEAR_VIEW, NEAR_START)
    } else {
        return None;
    };
    let far = distance + radius;
    let view = glam::camera::rh::view::look_at_mat4(at, centre, up);
    let projection = bevy::math::proj::perspective(half * 2.0, 1.0, near, far);
    Some((
        projection * view,
        TileShape {
            width: 2.0 * distance * half.tan(),
            near,
            far,
            sun: false,
            reach: light.position_radius.w + 2.0 * light.way.w,
        },
    ))
}

/// The lights of `bits` that get a tile of a caster in the sphere at
/// `centre` of `radius`, each with its view and the tile's shape: the
/// `most` lights that light it most, in the order of the light list. With
/// `low` set (Shadows at Low), a fight's light is weighed with the lamps
/// and the sun, and a light too near the caster gets a wide view
/// (`tile_view`). A fight's light's tile is seen from its point nearest the
/// caster. Without `low`, a fight's light keeps its capsules.
///
/// A sun always lights a caster most. With `low` set, the brightest of
/// several suns come first, so a weak sky light does not take a sun's
/// place (the Dune Sea has a sun 1 km wide beside its two suns).
fn tile_lights(
    lights: &[GpuLight],
    bits: u32,
    (centre, radius): (Vec3, f32),
    (most, low): (usize, bool),
) -> Vec<TileLight> {
    let mut chosen: Vec<((f32, f32), usize, Mat4, TileShape)> = lights
        .iter()
        .enumerate()
        .filter(|&(index, light)| bits & (1 << index) != 0 && (low || light.kind.z != LIGHT_COMBAT))
        .filter_map(|(index, light)| {
            let mut seen_from = *light;
            seen_from.position_radius = light_point(light, centre).extend(light.position_radius.w);
            let (view, width) = tile_view(&seen_from, centre, radius, low)?;
            let colour = light.color_multiplier;
            let bright = colour.truncate().max_element() * colour.w;
            let strength = if is_sun(light) {
                (f32::MAX, if low { bright } else { 0.0 })
            } else {
                let at = seen_from.position_radius.truncate();
                let near = 1.0 - (at.distance(centre) / light.position_radius.w).min(1.0);
                (bright * near * near, 0.0)
            };
            Some((strength, index, view, width))
        })
        .collect();
    chosen.sort_by(|a, b| b.0.0.total_cmp(&a.0.0).then(b.0.1.total_cmp(&a.0.1)));
    chosen.truncate(most);
    chosen.sort_by_key(|&(_, index, ..)| index);
    chosen
        .into_iter()
        .map(|(_, index, view, width)| (index, view, width))
        .collect()
}

/// A placeable's box in Bevy world space, placed by its root.
pub(crate) fn world_box(shadow: &ShadowBox, placed: &GlobalTransform) -> GpuBox {
    let (scale, turn, _) = placed.to_scale_rotation_translation();
    let half = (shadow.high - shadow.low) * 0.5 * scale;
    let centre = placed.transform_point((shadow.low + shadow.high) * 0.5);
    GpuBox {
        centre: centre.extend(half.length()),
        x: (turn * Vec3::X).extend(half.x),
        y: (turn * Vec3::Y).extend(half.y),
        z: (turn * Vec3::Z).extend(half.z),
        unseen: UVec4::ZERO,
        tiles: UVec4::new(
            0,
            0,
            BOX_CASTS | if shadow.round { BOX_ROUND } else { 0 },
            0,
        ),
    }
}

/// The rooms the shadow of something whose lowest point is `low` (Bevy
/// world space) does not fall on: the rooms not linked with the room it
/// stands in. None when it stands in no room.
fn unseen_from(
    low: Vec3,
    scene: Option<&crate::scene::SceneContent>,
    culling: Option<&crate::scene::Culling>,
) -> UVec4 {
    let (Some(scene), Some(culling)) = (scene, culling) else {
        return UVec4::ZERO;
    };
    let at = crate::scene::game_to_bevy().inverse() * low;
    culling
        .fight
        .room_of(&scene.0.rooms, at)
        .map_or(UVec4::ZERO, |room| culling.fight.unseen(room))
}

/// A sphere holding every sphere of `spheres` grown by `reach`.
fn reach_of(spheres: impl Iterator<Item = Vec4> + Clone, reach: f32) -> Vec4 {
    let (low, high) = spheres.clone().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(low, high), s| (low.min(s.truncate() - s.w), high.max(s.truncate() + s.w)),
    );
    if low.x > high.x {
        return Vec4::ZERO;
    }
    let centre = (low + high) * 0.5;
    let radius = spheres
        .map(|s| centre.distance(s.truncate()) + s.w)
        .fold(0.0, f32::max);
    centre.extend(radius + reach)
}

/// Writes the shown placeables' boxes and kept tiles to `AREA_BOXES` when
/// one appears, moves, or is hidden or goes, and the kept tiles' plan for
/// the pass (`KeptPlan`). Most placeables never move, so this is done once
/// when an area is shown. It is done again when the Shadows setting
/// changes, the area's lights are set, or the level's walls arrive for the
/// lamps' sight of the placeables.
#[allow(clippy::type_complexity)]
fn place_boxes(
    placed: Query<(
        Entity,
        &ShadowBox,
        Has<TileOnly>,
        &crate::scene::SceneModel,
        &GlobalTransform,
        &InheritedVisibility,
    )>,
    (scene, culling, scene_lights): (
        Option<Res<crate::scene::SceneContent>>,
        Option<Res<crate::scene::Culling>>,
        Option<Res<crate::scene::SceneLights>>,
    ),
    (settings, casters, pose_epoch, atlas_cfg): (
        Res<ShadowSettings>,
        Res<Casters>,
        Res<PlaceablePoseEpoch>,
        Res<ShadowAtlasConfig>,
    ),
    rays: Option<Res<crate::render_options::RayQueries>>,
    (mut boxes, mut kept): (ResMut<Boxes>, ResMut<KeptPlan>),
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut planned_for: Local<Option<(usize, bool, ShadowSettings, u64, u64, u32)>>,
) {
    let rooms_changed = culling.as_ref().is_some_and(|culling| culling.is_changed());
    let settings = settings.drawn(rays.is_some_and(|rays| rays.traced));
    let tiled = settings == ShadowSettings::High && tiles_wanted().1;
    // Under Ultra a placeable casts from its own meshes, one too sparse
    // for its box as well, and no kept tile is drawn.
    let ultra = settings == ShadowSettings::Ultra;
    let all_lights = scene_lights
        .as_deref()
        .map_or(&[][..], |lights| &lights.all[..]);
    let door_hash = casters
        .sight
        .as_ref()
        .and_then(|s| s.doors.as_deref())
        .map_or(0u64, |doors| {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for &d in doors {
                h ^= u64::from(d);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            h
        });
    let lights_key = (
        all_lights.len(),
        casters.sight.is_some(),
        settings,
        door_hash,
        pose_epoch.discrete_global,
        atlas_cfg.atlas_size,
    );
    let mut now: Vec<(Entity, usize, GpuBox, [Option<usize>; 3])> = placed
        .iter()
        .filter(|&(_, _, only, .., shown)| {
            settings.on() && !settings.low() && shown.get() && (tiled || ultra || !only)
        })
        .map(|(entity, shadow, only, model, at, _)| {
            let mut gpu = world_box(shadow, at);
            if only {
                gpu.tiles.z = 0;
            }
            (entity, model.index, gpu, [None; 3])
        })
        .take(BOXES)
        .collect();
    let placed_now: Vec<(Entity, Vec4, Vec4, Vec4)> = now
        .iter()
        .map(|(entity, _, gpu, _)| (*entity, gpu.centre, gpu.x, gpu.y))
        .collect();
    if placed_now == boxes.placed && *planned_for == Some(lights_key) && !rooms_changed {
        return;
    }
    let state_invalidated =
        planned_for.is_some_and(|prev| prev.3 != door_hash || prev.4 != pose_epoch.discrete_global);
    *planned_for = Some(lights_key);
    // The room each box stands in, found from the middle of its base.
    for (_, _, gpu, _) in &mut now {
        let half = Vec3::new(gpu.x.w, gpu.y.w, gpu.z.w);
        let up = Vec3::new(gpu.x.y, gpu.y.y, gpu.z.y).abs().dot(half);
        let base = gpu.centre.truncate() - Vec3::Y * up;
        gpu.unseen = unseen_from(base, scene.as_deref(), culling.as_deref());
    }
    let mut list = Box::new(BoxList::default());
    let mut plan = Vec::new();
    if tiled {
        plan_kept(
            all_lights,
            casters.sight.as_ref(),
            *atlas_cfg,
            &mut now,
            &mut list,
            &mut plan,
        );
    }
    // A placeable that casts from its tiles alone and got none casts
    // nothing, except under Ultra.
    now.retain(|(_, _, gpu, _)| ultra || gpu.tiles.z & BOX_CASTS != 0 || gpu.tiles.y > 0);
    list.count = now.len() as u32;
    crate::render_facts::note(crate::render_facts::Fact::Boxes, list.count);
    crate::render_facts::note(crate::render_facts::Fact::KeptTiles, list.tile_count);
    for (slot, (_, _, gpu, _)) in list.boxes.iter_mut().zip(&now) {
        *slot = *gpu;
    }
    if let Some(mut buffer) = buffers.get_mut(&AREA_BOXES) {
        crate::shader_data::set(&mut buffer, &*list);
    }
    boxes.shown = now;
    boxes.placed = placed_now;
    if state_invalidated || kept.0 != plan {
        kept.0 = plan;
    }
}

/// A kept tile's texels a side for a placeable of `radius` (metres).
fn kept_size_for(radius: f32, cfg: ShadowAtlasConfig) -> u32 {
    ((radius * KEPT_TEXELS).ceil().max(1.0) as u32)
        .next_power_of_two()
        .clamp(cfg.least_kept, cfg.most_kept)
}

/// The free squares of a layer of the atlas, for packing kept tiles. Each
/// is its corner and its size, in texels. A square is split in four until
/// it is the size a tile needs.
struct Packer(Vec<UVec3>);

impl Packer {
    fn new_for(atlas_size: u32) -> Packer {
        Packer(vec![UVec3::new(0, 0, atlas_size)])
    }

    /// The corner of a free square of `size` texels, or None when none is
    /// left.
    fn take(&mut self, size: u32) -> Option<UVec2> {
        let (index, _) = self
            .0
            .iter()
            .enumerate()
            .filter(|(_, free)| free.z >= size)
            .min_by_key(|(_, free)| free.z)?;
        let mut free = self.0.swap_remove(index);
        while free.z > size {
            let half = free.z / 2;
            for (x, y) in [(half, 0), (0, half), (half, half)] {
                self.0.push(UVec3::new(free.x + x, free.y + y, half));
            }
            free.z = half;
        }
        Some(free.xy())
    }
}

/// Plans the kept tiles of the placeables of `boxes`, from the area's
/// lights `all` (`kept_lights`). The largest placeables are packed first,
/// so when the layer is full the smallest go without. Writes each box's
/// tiles and their lights, the tiles to `list`, and the plan.
fn plan_kept(
    all: &[GpuLight],
    sight: Option<&Sight>,
    cfg: ShadowAtlasConfig,
    boxes: &mut [(Entity, usize, GpuBox, [Option<usize>; 3])],
    list: &mut BoxList,
    plan: &mut Vec<PlannedTile>,
) {
    let mut wanted: Vec<(usize, u32, Vec<TileLight>)> = boxes
        .iter()
        .enumerate()
        .filter_map(|(index, (_, _, gpu, _))| {
            let (centre, radius) = (gpu.centre.truncate(), gpu.centre.w);
            let lights = kept_lights(all, centre, radius, sight);
            (!lights.is_empty()).then(|| (index, kept_size_for(radius, cfg), lights))
        })
        .collect();
    wanted.sort_by_key(|a| std::cmp::Reverse(a.1));
    let mut packer = Packer::new_for(cfg.atlas_size);
    for (index, size, lights) in wanted {
        let first = list.tile_count;
        for (slot, (light, view_proj, shape)) in lights.into_iter().enumerate() {
            if list.tile_count as usize >= KEPT_TILES {
                break;
            }
            let Some(corner) = packer.take(size) else {
                break;
            };
            let rect = UVec4::new(corner.x, corner.y, size, size);
            list.tiles[list.tile_count as usize] =
                gpu_tile_for(view_proj, rect, shape, KEPT_LAYER, cfg.atlas_size);
            plan.push(PlannedTile {
                model: boxes[index].1,
                view_proj,
                rect,
            });
            boxes[index].3[slot] = Some(light);
            list.tile_count += 1;
        }
        boxes[index].2.tiles.x = first;
        boxes[index].2.tiles.y = list.tile_count - first;
    }
}

/// The area's lights that get a kept tile of a placeable in the sphere at
/// `centre` of `radius`, each with its view and the tile's shape: its suns
/// and the `KEPT_LAMPS` lamps that light it most, those that see it past
/// the level's walls, `KEPT_LIGHTS` at most, in the order of `all`. The
/// sight test is `casting_lights`'s.
fn kept_lights(
    all: &[GpuLight],
    centre: Vec3,
    radius: f32,
    sight: Option<&Sight>,
) -> Vec<TileLight> {
    let chest = centre + Vec3::Y * (radius - SIGHT_BELOW_TOP).max(0.0);
    let sees = |light: &GpuLight| {
        sight.is_none_or(|sight| sight.sees(light, chest, radius) != Line::Blocked)
    };
    let mut lamps: Vec<(f32, usize)> = all
        .iter()
        .enumerate()
        .filter(|(_, light)| {
            light.kind.x == 0
                && light.kind.z != LIGHT_COMBAT
                && light.kind.w != LIGHT_SOURCE_ROOM_ANIMATED
                && !is_sun(light)
        })
        .filter_map(|(index, light)| {
            let at = light.position_radius.truncate();
            let reach = light.position_radius.w;
            let apart = at.distance(centre);
            if apart >= reach + radius {
                return None;
            }
            let colour = light.color_multiplier;
            let near = 1.0 - (apart / reach).min(1.0);
            Some((
                colour.truncate().max_element() * colour.w * near * near,
                index,
            ))
        })
        .collect();
    lamps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut chosen: Vec<TileLight> = Vec::new();
    for (index, sun) in all.iter().enumerate() {
        if chosen.len() < KEPT_LIGHTS
            && sun.kind.x == 0
            && is_sun(sun)
            && let Some((view, width)) = tile_view(sun, centre, radius, false)
            && sees(sun)
        {
            chosen.push((index, view, width));
        }
    }
    let mut lamps_chosen = 0;
    for (_, index) in lamps {
        if lamps_chosen == KEPT_LAMPS || chosen.len() == KEPT_LIGHTS {
            break;
        }
        let light = &all[index];
        if let Some((view, width)) = tile_view(light, centre, radius, false)
            && sees(light)
        {
            chosen.push((index, view, width));
            lamps_chosen += 1;
        }
    }
    chosen.sort_by_key(|&(index, ..)| index);
    chosen
}

/// What `upload` wrote last.
#[derive(Default, PartialEq)]
struct LastSent {
    list: Box<ShadowList>,
    fine: Option<Box<FinePlan>>,
}

/// The scene, the rooms that are drawn, and the lamps' flicker.
type SceneNow<'w> = (
    Option<Res<'w, crate::scene::SceneContent>>,
    Option<Res<'w, crate::scene::Culling>>,
    Option<Res<'w, crate::scene::LampFlicker>>,
);

/// Writes the casters nearest the camera and their capsules for the
/// shader.
#[allow(clippy::too_many_arguments)]
fn upload(
    (casters, boxes, mut plan): (Res<Casters>, Res<Boxes>, ResMut<TilePlan>),
    mut slots: ResMut<CasterSlots>,
    (held, atlas_cfg): (Res<HeldReach>, Res<ShadowAtlasConfig>),
    scene_lights: Option<Res<crate::scene::SceneLights>>,
    area: Res<AreaLights>,
    (lamps, sky): (Res<Lamps>, Option<Res<SkyNow>>),
    (settings, rays): (
        Res<ShadowSettings>,
        Option<Res<crate::render_options::RayQueries>>,
    ),
    cameras: Query<(&GlobalTransform, Option<&Frustum>), With<crate::scene::FlyCamera>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut facts: ResMut<console::DumpFacts>,
    (mut last, mut seen, mut frame): (Local<LastSent>, Local<Seen>, Local<u32>),
    (debug, mut doors, mut sticky): (
        Local<ShadowDebug>,
        Local<Option<Vec<u8>>>,
        Local<StickyTileSlots>,
    ),
    (scene, culling, flicker): SceneNow,
) {
    *frame = frame.wrapping_add(1);
    if scene.as_ref().is_some_and(|s| s.is_changed()) {
        sticky.clear();
    }
    sticky.begin_frame();
    let settings = settings.drawn(rays.is_some_and(|rays| rays.traced));
    // A door opened or closed: every line is traced again.
    let now_doors = casters.sight.as_ref().and_then(|sight| sight.doors.clone());
    if *doors != now_doors {
        seen.0.clear();
        *doors = now_doors;
    }
    let (eye, cam_frustum) = cameras
        .single()
        .map_or((Vec3::ZERO, None), |(xf, f)| (xf.translation(), f));
    let shown_rooms: &[bool] = culling.as_deref().map_or(&[], crate::scene::Culling::shown);
    let frustum_cull = frustum_cull_enabled();
    let mut frustum_culled_casters = 0usize;
    let mut frustum_culled_boxes = 0usize;
    let lights = &area.0.lights[..(area.0.count as usize).min(area.0.lights.len())];
    let mut list = Box::new(ShadowList {
        // Without `KJK_SHADOW_DEBUG`, the fitted lights' trial keeps half of
        // the baked light, and the fittings' own lights make up the rest.
        // `baked` is the same trial with the rooms' light baked, and `lamps`
        // keeps none of it (`crate::light_mode::trial_of_area`).
        debug: debug.0.unwrap_or_else(|| {
            scene
                .as_ref()
                .map_or(crate::light_mode::Mode::Off, |scene| scene.0.lighting_mode)
                .trial()
        }),
        low: u32::from(settings.low()),
        rays: u32::from(settings == ShadowSettings::Ultra),
        planned: UVec4::Z * flicker.map_or(0, |flicker| flicker.0),
        ..default()
    });
    let ultra = settings == ShadowSettings::Ultra;
    let planned = ground_planned() && !ultra;
    let suns = sky.map_or_else(default, |sky| {
        let lamps = scene_lights.as_ref().map_or(&[][..], |lights| &lights.all);
        sky.suns_or(Reader::Surfaces, lamps)
    });
    // Only a sun that the bake holds has light on the rooms for a shadow to
    // take (`odyssey_room_shadow.wesl`'s `use_probe_suns`).
    let suns = [suns.first, suns.second].map(|sun| Some(sun.filter(|_| suns.curve.is_some())?.way));
    // The lights about the casters nearest the camera, for the dump.
    let mut about: Vec<serde_json::Value> = Vec::new();
    let mut merged: Vec<Caster> = Vec::new();
    let mut near: Vec<(&Caster, Vec3, f32)> = if settings.on() {
        // Merge severed limb casters back into their owner's model under Ultra
        // (for stable SkinOnce/BLAS slots), and on lower tiers only when the
        // merged capsules fit within `CAPSULES` and stay within 1.5x of the
        // body's own bounding radius so scattered limbs keep crisp tiles.
        for caster in &casters.bodies {
            if caster.capsules.is_empty() {
                continue;
            }
            if let Some(existing) = merged.iter_mut().find(|c| {
                if c.model != caster.model {
                    return false;
                }
                if ultra {
                    return true;
                }
                if c.capsules.len() + caster.capsules.len() > CAPSULES {
                    return false;
                }
                let (_, existing_r) = bounds(&c.capsules);
                let (_, limb_r) = bounds(&caster.capsules);
                let mut combined = c.capsules.clone();
                combined.extend_from_slice(&caster.capsules);
                let (_, merged_r) = bounds(&combined);
                merged_r <= 1.5 * existing_r.max(limb_r)
            }) {
                if existing.limb && !caster.limb {
                    existing.root = caster.root;
                    existing.limb = false;
                }
                existing.capsules.extend_from_slice(&caster.capsules);
            } else {
                merged.push(Caster {
                    root: caster.root,
                    model: caster.model,
                    capsules: caster.capsules.clone(),
                    limb: caster.limb,
                });
            }
        }
        merged
            .iter()
            .map(|caster| {
                let (centre, radius) = bounds(&caster.capsules);
                (caster, centre, radius)
            })
            .collect()
    } else {
        Vec::new()
    };
    near.sort_by(|a, b| {
        a.1.distance_squared(eye)
            .total_cmp(&b.1.distance_squared(eye))
    });
    let mut placed = 0usize;
    let mut traced = Traced::default();
    // The ways to the suns that see each caster of the fine plan, and how high
    // the ground under its feet is.
    let mut sunlit: Vec<SunsOn> = Vec::new();
    let mut levels: Vec<f32> = Vec::new();
    plan.0.clear();
    slots.0.clear();
    // Under Ultra, select nearest casters first and then sort by stable model
    // index so characters swapping camera distance never reorder `CasterSlots`,
    // which would churn `SkinOnce` offsets and drop/recreate character BLASes.
    let mut ultra_chosen: Vec<(&Caster, Vec4, u32, UVec4, f32)> = Vec::new();
    for (caster, centre, radius) in near {
        let count = caster.capsules.len();
        let chosen_len = if ultra {
            ultra_chosen.len()
        } else {
            list.count as usize
        };
        if chosen_len >= CASTERS {
            break;
        }
        // A character with too many capsules for what is left is skipped.
        // One with fewer may still fit.
        if placed + count > CAPSULES {
            continue;
        }
        // With Shadows at Low, only the characters with tiles are listed.
        // Once they are, the rest are not tested.
        let (tile_casters, most_tiles) = settings.tiles();
        let tiled = tiles_wanted().0 && chosen_len < tile_casters;
        if settings.low() && !tiled {
            break;
        }
        let mut bits = casting_lights(
            lights,
            (caster.root, centre, radius),
            (settings.fight_lights(), &|at| {
                outside_capsules(&caster.capsules, at)
            }),
            (casters.sight.as_ref(), &mut seen, *frame),
            &mut traced,
        );
        let low = caster
            .capsules
            .iter()
            .map(|&(a, b, r)| if a.y < b.y { a } else { b } - Vec3::Y * r)
            .fold(centre, |low, p| if p.y < low.y { p } else { low });
        let unseen = unseen_from(low, scene.as_deref(), culling.as_deref());
        if frustum_cull
            && (!reaches_visible_room(unseen, shown_rooms)
                || cam_frustum.is_some_and(|frustum| {
                    !shadow_volume_in_frustum(
                        centre,
                        radius,
                        SHADOW_REACH,
                        lights,
                        bits,
                        eye,
                        frustum,
                    )
                }))
        {
            frustum_culled_casters += 1;
            continue;
        }
        let in_dump = facts.wanted() && about.len() < 4;
        if in_dump {
            let mut row = lights_about(lights, centre, radius, bits);
            let round = |v: Vec3| v.to_array().map(|x| (x * 100.0).round() / 100.0);
            row["capsules"] = caster
                .capsules
                .iter()
                .map(|&(a, b, r)| {
                    serde_json::json!([round(a), round(b), (r * 100.0).round() / 100.0])
                })
                .collect();
            about.push(row);
        }
        // The dump gives the nearest characters' lowest points and how many
        // rooms their shadows are kept from.
        let described = about.len() <= 4;
        if let Some(row) = about.last_mut()
            && described
            && row["rooms_kept_from"].is_null()
        {
            row["low"] = serde_json::json!(low.to_array());
            row["rooms_kept_from"] =
                serde_json::json!(unseen.to_array().map(u32::count_ones).iter().sum::<u32>());
        }
        // The characters nearest the camera get tiles under the lights
        // that light them most (`ShadowSettings::tiles`). Under Ultra no
        // tile is drawn, as a ray stands for it. A tile is fitted to the
        // capsules, a robe's hem and what the character holds. Its
        // sphere grows to match, as the shader passes over a caster whose
        // sphere a light's cone misses.
        let mut tile_bits = 0u32;
        let first_tile = list.tile_count;
        let mut sphere = centre.extend(radius);
        if ultra {
            // Expand the caster's sphere under Ultra to cover held weapons,
            // helmets, and robes (`HeldReach` + `HEM`) so conservative
            // sphere-cone culling in `odyssey.wesl` never clips any shadow.
            sphere = held
                .0
                .get(&caster.model)
                .filter(|_| !caster.limb)
                .map_or(centre.extend(radius + HEM), |&held| {
                    spheres_joined(centre.extend(radius + HEM), held)
                });
        }
        if tiled {
            let fitted = held
                .0
                .get(&caster.model)
                .filter(|_| !caster.limb)
                .map_or(centre.extend(radius + HEM), |&held| {
                    spheres_joined(centre.extend(radius + HEM), held)
                });
            let (centre, radius) = (fitted.truncate(), fitted.w);
            let chosen = tile_lights(lights, bits, (centre, radius), (most_tiles, settings.low()));
            for (index, view_proj, shape) in chosen {
                let slot = list.tile_count as usize;
                if slot >= TILES {
                    break;
                }
                let light_key = sticky_light_key(&lights[index], index);
                let atlas_slot = sticky.take(caster.root, light_key).unwrap_or(slot);
                let rect = slot_rect_for(atlas_slot, *atlas_cfg);
                list.tiles[slot] = gpu_tile_for(
                    view_proj,
                    rect,
                    shape,
                    CHARACTERS_LAYER,
                    atlas_cfg.atlas_size,
                );
                plan.0.push(PlannedTile {
                    model: caster.model,
                    view_proj,
                    rect,
                });
                tile_bits |= 1 << index;
                list.tile_count += 1;
            }
            if tile_bits != 0 {
                sphere = fitted;
            }
        }
        // With Shadows at Low, only the lights with a tile cast. A
        // character with no tile is left out of the list: it would cost every
        // pixel near it a test and shade nothing but the floor under its
        // feet. The next character nearest the camera takes its place.
        if settings.low() {
            bits = tile_bits;
        }
        let left_out = settings.low() && tile_bits == 0;
        // The dump gives the lights with a tile of each of the nearest
        // characters, as bits of the light list.
        if let Some(row) = about.last_mut()
            && in_dump
        {
            row["tile_lights"] = serde_json::json!(tile_bits);
        }
        if left_out {
            continue;
        }
        let fallback_floor = sphere.y - sphere.w;
        let floor_y = casters.sight.as_ref().map_or(fallback_floor, |sight| {
            sight.floor_y(sphere.truncate(), fallback_floor)
        });
        if ultra {
            placed += count;
            ultra_chosen.push((caster, sphere, bits, unseen, floor_y));
        } else {
            list.casters[list.count as usize] = GpuCaster {
                sphere,
                lights: UVec4::new(bits, placed as u32, count as u32, caster.model as u32),
                unseen,
                tiles: UVec4::new(
                    first_tile,
                    tile_bits,
                    floor_y.to_bits(),
                    breadth(&caster.capsules, sphere.truncate()).to_bits(),
                ),
            };
            for (slot, &(a, b, r)) in list.capsules[placed..].iter_mut().zip(&caster.capsules) {
                *slot = GpuCapsule {
                    a: a.extend(r),
                    b: b.extend(0.0),
                };
            }
            if planned {
                levels.push(
                    (casters.sight.as_ref())
                        .and_then(|sight| sight.floor_under(low + Vec3::Y * ANKLE, 2.0 * ANKLE))
                        .unwrap_or(low.y),
                );
                let chest = chest_of(centre, radius);
                sunlit.push(suns.map(|way| {
                    way.filter(|&way| {
                        casters.sight.as_ref().is_none_or(|sight| {
                            // A sun is told from a lamp by how far off it is.
                            let sun = (caster.root, way * SUN_RADIUS);
                            let line = || sight.line(toward_sun(chest, way), chest, radius);
                            seen.clear(sun, chest, *frame, &mut traced, line)
                        })
                    })
                }));
            }
            placed += count;
            list.count += 1;
            if !slots.0.contains(&caster.model) {
                slots.0.push(caster.model);
            }
        }
    }
    if ultra {
        ultra_chosen.sort_unstable_by_key(|(caster, ..)| caster.model);
        let mut ultra_placed = 0usize;
        for (caster, sphere, bits, unseen, floor_y) in ultra_chosen {
            let count = caster.capsules.len();
            list.casters[list.count as usize] = GpuCaster {
                sphere,
                lights: UVec4::new(bits, ultra_placed as u32, count as u32, caster.model as u32),
                unseen,
                tiles: UVec4::new(
                    0,
                    0,
                    floor_y.to_bits(),
                    breadth(&caster.capsules, sphere.truncate()).to_bits(),
                ),
            };
            for (slot, &(a, b, r)) in list.capsules[ultra_placed..]
                .iter_mut()
                .zip(&caster.capsules)
            {
                *slot = GpuCapsule {
                    a: a.extend(r),
                    b: b.extend(0.0),
                };
            }
            ultra_placed += count;
            list.count += 1;
            if !slots.0.contains(&caster.model) {
                slots.0.push(caster.model);
            }
        }
    }
    // The boxes nearest the camera, each with the lights that cast its
    // shadow.
    let mut near_boxes: Vec<(usize, Vec3, f32, Entity, usize)> = boxes
        .shown
        .iter()
        .enumerate()
        .map(|(index, (root, model, gpu, _))| {
            (index, gpu.centre.truncate(), gpu.centre.w, *root, *model)
        })
        .collect();
    // Each scene light's place in the light list now, for the kept tiles'
    // lights.
    let active = scene_lights
        .as_deref()
        .and_then(|lights| lights.active.as_deref())
        .unwrap_or(&[]);
    let listed = |light: usize| {
        active
            .iter()
            .take(lights.len())
            .position(|&active| active == light)
    };
    near_boxes.sort_by(|a, b| {
        a.1.distance_squared(eye)
            .total_cmp(&b.1.distance_squared(eye))
    });
    for &(index, centre, radius, root, model) in &near_boxes {
        if list.box_count as usize >= NEAR_BOXES {
            break;
        }
        let (_, _, gpu, tile_lights) = &boxes.shown[index];
        if frustum_cull {
            if !reaches_visible_room(gpu.unseen, shown_rooms) {
                frustum_culled_boxes += 1;
                continue;
            }
            let dist = centre.distance(eye);
            if dist > 20.0 && (2.0 * radius / dist) < 0.008 {
                frustum_culled_boxes += 1;
                continue;
            }
        }
        // A placeable that casts from its tiles alone casts nothing under a
        // fight's light, except under Ultra, where it casts from its meshes.
        let fights = if gpu.tiles.z & BOX_CASTS != 0 || settings == ShadowSettings::Ultra {
            settings.fight_lights()
        } else {
            0
        };
        let bits = casting_lights(
            lights,
            (root, centre, radius),
            (fights, &|at| outside_box(gpu, at)),
            (casters.sight.as_ref(), &mut seen, *frame),
            &mut traced,
        );
        if frustum_cull
            && cam_frustum.is_some_and(|frustum| {
                !shadow_volume_in_frustum(centre, radius, BOX_REACH, lights, bits, eye, frustum)
            })
        {
            frustum_culled_boxes += 1;
            continue;
        }
        let mut packed = 0u32;
        for (tile, light) in tile_lights.iter().enumerate() {
            if let Some(at) = light.and_then(listed) {
                packed |= (at as u32 + 1) << (6 * tile);
            }
        }
        list.near_boxes[list.box_count as usize] =
            UVec4::new(index as u32, bits, model as u32, packed);
        list.box_count += 1;
    }
    let reaches = list.casters.map(|caster| {
        let extra = airborne_reach(caster.sphere, f32::from_bits(caster.tiles.z));
        caster.sphere + Vec4::W * (extra + SHADOW_REACH)
    });
    let reaches = &reaches[..list.count as usize];
    list.reach = reach_of(reaches.iter().copied(), 0.0);
    let ground = planned.then_some(Ground {
        lamps: &lamps.0,
        suns: &sunlit,
        levels: &levels,
    });
    let fine = lay_out(&mut list, eye, reaches, lights, ground);
    {
        use crate::render_facts::{Fact, note};
        note(Fact::Lights, lights.len() as u32);
        note(Fact::Casters, list.count);
        note(Fact::Capsules, placed as u32);
        note(Fact::Tiles, list.tile_count);
        note(Fact::NearBoxes, list.box_count);
        note(Fact::Shadows, settings as u32);
    }
    list.box_reach = reach_of(
        list.near_boxes[..list.box_count as usize]
            .iter()
            .map(|near| boxes.shown[near.x as usize].2.centre),
        BOX_REACH,
    );
    // A test not asked for again this frame is of a character or a light
    // gone.
    let now = *frame;
    seen.0.retain(|_, (_, _, asked)| *asked == now);
    let sent = LastSent { list, fine };
    if *last != sent
        && let Some(mut buffer) = buffers.get_mut(&AREA_SHADOWS)
    {
        crate::shader_data::set_start(&mut buffer, shadow_bytes(&sent.list, sent.fine.as_deref()));
        *last = sent;
    }
    if facts.wanted() {
        let shown = &last.list;
        // The boxes nearest the camera. Each gives its centre and its half
        // sizes (Bevy world space, metres).
        let round = |x: f32| (x * 100.0).round() / 100.0;
        let box_list: Vec<serde_json::Value> = near_boxes
            .iter()
            .take(8)
            .enumerate()
            .map(|(k, near)| {
                let (_, _, gpu, tile_lights) = &boxes.shown[near.0];
                let centre = gpu.centre.truncate().to_array().map(round);
                let half = [gpu.x.w, gpu.y.w, gpu.z.w].map(round);
                // Then the lights that cast its shadow (bits of the light
                // list), its kept tiles' lights in the list (6 bits each),
                // its tiles (first, count, whether its box casts) and its
                // tiles' lights in the scene's lights.
                let slot = shown.near_boxes[k];
                serde_json::json!([
                    centre,
                    half,
                    slot.y,
                    slot.w,
                    gpu.tiles.truncate().to_array(),
                    tile_lights
                ])
            })
            .collect();
        let pairs: u32 = shown.casters[..shown.count as usize]
            .iter()
            .map(|caster| caster.lights.x.count_ones())
            .sum();
        facts.0.insert(
            "shadows".into(),
            serde_json::json!({
                "candidates": casters.bodies.len(),
                "casters": shown.count,
                "capsules": placed,
                "boxes": boxes.shown.len(),
                "near_boxes": shown.box_count,
                "box_list": box_list,
                // The lights about the nearest box, as `nearest` gives them,
                // and each one's colour and strength.
                "box_lights": near_boxes.first().map(|near| {
                    let mut about = lights_about(lights, near.1, near.2, shown.near_boxes[0].y);
                    about["colours"] = lights
                        .iter()
                        .map(|light| light.color_multiplier.to_array().map(round))
                        .collect();
                    about
                }),
                "light_pairs": pairs,
                "tiles": shown.tile_count,
                "sight_tests": traced.tested,
                "blocked_pairs": traced.blocked,
                "solid_pairs": traced.solid,
                "deferred_pairs": traced.deferred,
                "held_lights": traced.held,
                "frustum_culled_casters": frustum_culled_casters,
                "frustum_culled_boxes": frustum_culled_boxes,
                "nearest": about,
            }),
        );
    }
}

/// The lights within reach of a caster, for the dump. Each gives its
/// place in the light list, its distance from the caster's centre and its
/// height over it (metres), its radius, whether it is a fight's light, and
/// whether it casts the caster's shadow.
fn lights_about(lights: &[GpuLight], centre: Vec3, radius: f32, bits: u32) -> serde_json::Value {
    let round = |x: f32| (x * 100.0).round() / 100.0;
    let rows: Vec<serde_json::Value> = lights
        .iter()
        .enumerate()
        .filter(|(_, light)| {
            let reach = light.position_radius.w + light.way.w + radius;
            light.kind.x == 0 && light.position_radius.truncate().distance(centre) < reach
        })
        .map(|(index, light)| {
            let at = light.position_radius.truncate();
            serde_json::json!([
                index,
                round(at.distance(centre)),
                round(at.y - centre.y),
                round(light.position_radius.w),
                light.kind.z == LIGHT_COMBAT,
                bits & (1 << index) != 0,
            ])
        })
        .collect();
    serde_json::json!({ "centre": centre.to_array().map(round), "radius": round(radius), "lights": rows })
}

#[cfg(feature = "probes")]
pub mod probes;

/// A room model's surfaces in Bevy world space, at rest. `frame` places it
/// in the game's space, and `to_bevy` turns that into Bevy's.
pub fn surfaces(placed: &crate::viewer::Placed, to_bevy: Quat, frame: Mat4) -> Vec<Surface> {
    let world = Mat4::from_quat(to_bevy) * frame;
    placed
        .ir
        .meshes
        .iter()
        .filter(|mesh| mesh.skin.is_none())
        .flat_map(|mesh| {
            let node = world * crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let at = move |index: u32| {
                mesh.positions
                    .get(index as usize)
                    .map(|p| node.transform_point3(Vec3::from_array(*p)))
            };
            mesh.indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(move |&[a, b, c]| Some([at(a)?, at(b)?, at(c)?]))
        })
        .map(|corners| Surface { corners })
        .collect()
}

/// Where along `direction` from `origin` the ray meets `triangle`
/// (Möller–Trumbore), on either face.
pub fn ray_hit(origin: Vec3, direction: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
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
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}
