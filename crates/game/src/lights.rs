//! The light records the scene's shaders read: one light as the GPU sees
//! it, the list of an area's lights, the area's ambient and fog, and the
//! animated values and particles the materials index. Rendering fills the
//! buffers. The views add their own lights (a blade's, a carried lamp's,
//! a shot's) through these records.

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;
use bevy::render::storage::ShaderBuffer;

/// The area's lights, which every material reads unless given others.
pub const AREA_LIGHTS: Handle<ShaderBuffer> = uuid_handle!("b6e2a9d4-71c3-4f08-8e5a-3d9c0f6b2a17");

/// The animated materials' slots (`Animated`), which every material reads.
pub const ANIMATED: Handle<ShaderBuffer> = uuid_handle!("8f4b2c61-d93e-4a75-b018-6e2f9c3d7a54");

/// No particles' list: a material's own vertices place it.
pub const NO_PARTICLES: Handle<ShaderBuffer> = uuid_handle!("3e9b7d52-0a1c-4f86-b4e7-6d2c8f1a5b39");

/// A particles' list of one, for the pipeline warm-up's stand-ins
/// (`warmup`): a material reading any list but `NO_PARTICLES` takes the
/// particles' pipeline.
pub const STAND_IN_PARTICLES: Handle<ShaderBuffer> =
    uuid_handle!("7c15e8a3-94d2-4b60-a1f7-2e8d3b6c9f04");

/// How many materials can be animated through `ANIMATED` at once (slot 0
/// is none); past that, a material is written itself. Our chosen cap (the
/// shader's list is this long).
pub const ANIMATED_SLOTS: usize = 1024;

/// Most lights a surface is lit by at once: the nearest to the camera win.
/// Our chosen cap (the shader's light list is this long).
pub const MAX_LIGHTS: usize = 32;

/// Main-camera screen-space tiled local light culling grid (`32x18 = 576` tiles,
/// packed 4 tiles per `UVec4` into `TILE_MASK_WORDS = 144` words).
pub const TILE_COLS: usize = 32;

pub const TILE_ROWS: usize = 18;

pub const TILE_COUNT: usize = TILE_COLS * TILE_ROWS;

pub const TILE_MASK_WORDS: usize = TILE_COUNT / 4;

/// A light as the shader reads it, in Bevy world space.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GpuLight {
    pub position_radius: Vec4,
    pub color_multiplier: Vec4,
    /// x: ambient only (0/1), y: dynamic type, z: `LIGHT_COMBAT` for a
    /// fight's short light (a bolt, a flash, a blade), which rooms take too.
    pub kind: UVec4,
    /// The line a fight's light lights from, such as a flying bolt's. The
    /// xyz part is the line's direction and w is half its length (metres).
    /// A light at a point has all four at 0.
    pub way: Vec4,
    /// The rooms a fight's light does not reach. Bit `r` (counting through
    /// x, then y, z and w) stands for room `r`, which a room's meshes carry
    /// as their `MeshTag` (`r + 1`). `game_render::spawn::pick_lights` sets the bit of
    /// each room not linked with the light's own (`fight_rooms::linked`).
    /// Rooms past `VIS_ROOMS` are always reached.
    pub unseen: UVec4,
    /// The way a light fitting's trial light shines (the light kinds'
    /// trial, `KJK_FOUND_LIGHTS`). The xyz part is the way, and w is how
    /// narrow the cone is: 0 for a light that shines all ways, 0.2 for the
    /// half of space in front of a panel, 0.7 for a spotlight.
    pub aim: Vec4,
}

/// How many rooms `GpuLight::unseen` can keep a light from.
pub const VIS_ROOMS: usize = 128;

/// `GpuLight::kind.z` of a fight's light: it lights the rooms' baked
/// surfaces as well as what moves.
pub const LIGHT_COMBAT: u32 = 1;

/// `GpuLight::kind.y` of a light that reaches everything, static meshes too
/// (`odyssey.wesl`).
pub const LIGHT_DYNAMIC_ALL: u32 = 1;

/// `GpuLight::kind.w` of an animated room or placeable lamp (`own_fx`): when
/// its model's `dynamic_type == LIGHT_DYNAMIC_ALL`, it also takes
/// `LIGHT_COMBAT` so it illuminates baked room surfaces (e.g. `153har`
/// flickering corridor lights), while sorting with ordinary lamps in
/// `pick_lights` so it never crowds out real fight lights or suns.
pub const LIGHT_SOURCE_ROOM_ANIMATED: u32 = 1;

/// The `GpuLight::kind` of a fight's light. It reaches everything, the
/// rooms' baked surfaces too. An ambient-only light lights from every side.
pub fn fight_kind(ambient_only: bool) -> UVec4 {
    UVec4::new(u32::from(ambient_only), LIGHT_DYNAMIC_ALL, LIGHT_COMBAT, 0)
}

/// The `GpuLight::kind` of a lamp with its model's dynamic type. The rooms'
/// baked surfaces never take it.
pub fn lamp_kind(ambient_only: bool, dynamic_type: u32) -> UVec4 {
    UVec4::new(u32::from(ambient_only), dynamic_type, 0, 0)
}

/// The `GpuLight::kind` of an animated room or placeable lamp: preserves its
/// model's `dynamic_type` and ranks as an ordinary lamp in `pick_lights`.
/// Only lamps that light everything (`dynamic_type == LIGHT_DYNAMIC_ALL`)
/// take `LIGHT_COMBAT` to illuminate baked room surfaces; people-only lamps
/// (`dynamic_type == 2`, e.g. Taris cantinas `m02ae_09a` / `m03ae_09a`) stay
/// non-combat so they animate on characters without strobing baked rooms or
/// RT GI.
pub fn animated_lamp_kind(ambient_only: bool, dynamic_type: u32) -> UVec4 {
    let combat = if dynamic_type == LIGHT_DYNAMIC_ALL {
        LIGHT_COMBAT
    } else {
        0
    };
    UVec4::new(
        u32::from(ambient_only),
        dynamic_type,
        combat,
        LIGHT_SOURCE_ROOM_ANIMATED,
    )
}

/// The lights a material is lit by, as the shader reads them: the
/// lightning's flash, and the first `count` of `lights`.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct LightList {
    /// The lightning's light (`weather::Flash`): xyz where (Bevy world
    /// space), w its radius (0: none).
    pub flash_at: Vec4,
    /// Its colour: its keyed colour × its multiplier, added to the stored
    /// (gamma-encoded) values the shader works on.
    pub flash_colour: Vec4,
    /// Dominant non-combat outdoor lamp: xyz world position, w = 1.0 if valid.
    pub sun_pos_valid: Vec4,
    /// Dominant outdoor lamp linear color (`decode_22(rgb) * mult * 1.15`).
    /// `w` carries `VisualSettings::dark_room_light` (`0.0` = off) under
    /// Enhanced lighting so dark and unlit rooms can be lifted live without
    /// changing the uniform layout.
    pub sun_color: Vec4,
    pub count: u32,
    /// 1 under the options' Enhanced lighting (`rolloff`), else 0. The
    /// shader then adds a fight's lights as linear light and lets the
    /// effects that glow pass white.
    pub enhanced: u32,
    /// Upper bound index of leading `LIGHT_COMBAT` slots (`0` when no combat lights exist).
    pub combat_count: u32,
    /// Packed `(ao_strength << 16) | pbr_specular` (`pack_visual_scales`).
    pub visual_scales: u32,
    pub lights: [GpuLight; MAX_LIGHTS],
    /// Precomputed bitmasks over `0..count` (appended after `lights` so shaders
    /// reading only the prefix stay layout-compatible):
    /// `x`: combat lights (`kind.z == LIGHT_COMBAT`),
    /// `y`: non-combat lights (`kind.z != LIGHT_COMBAT`),
    /// `z`: non-combat `LIGHT_DYNAMIC_ALL` lights,
    /// `w`: non-combat non-ambient-only lights (`kind.x == 0`).
    pub light_masks: UVec4,
    /// Main-camera physical viewport `[min_x, min_y, width, height]` that
    /// `tile_masks` was built for; `z <= 0 || w <= 0` disables tile lookup.
    pub tile_viewport: Vec4,
    /// Per-tile `u32` bitmasks of overlapping `LIGHT_COMBAT` lights (`32x18` grid,
    /// 4 tiles packed per `UVec4`).
    pub tile_masks: [UVec4; TILE_MASK_WORDS],
    /// Current `RenderOrigin` in Bevy Y-up metres (`xyz`), `w = 0`.
    pub world_origin: Vec4,
    /// Precision-safe `f64`-wrapped Bevy XYZ phase offset in `[-2048, +2048)`
    /// for periodic world-space shader noise (water, foam, puddles, ripples,
    /// streaks) so shaders remain invariant even at `±10,000 km` (`H3`).
    pub world_phase_xz: Vec4,
    /// Precomputed sRGB-decoded linear color (`tone::decode(color_multiplier.rgb)`)
    /// for each light in `lights`, with `w = max3(rgb) * multiplier` so fragment
    /// loops over 32 combat lights execute zero `pow()` calls per pixel.
    pub linear_colors: [Vec4; MAX_LIGHTS],
    /// The stencil of the first sun (`sky_file::Stencil`), as the shader's
    /// `LightList` describes it. All 0 without one.
    pub stencil: [Vec4; 3],
}

impl Default for LightList {
    fn default() -> Self {
        Self {
            flash_at: Vec4::ZERO,
            flash_colour: Vec4::ZERO,
            sun_pos_valid: Vec4::ZERO,
            sun_color: Vec4::ZERO,
            count: 0,
            enhanced: 0,
            combat_count: 0,
            visual_scales: 0,
            lights: [GpuLight::default(); MAX_LIGHTS],
            light_masks: UVec4::ZERO,
            tile_viewport: Vec4::ZERO,
            tile_masks: [UVec4::ZERO; TILE_MASK_WORDS],
            world_origin: Vec4::ZERO,
            world_phase_xz: Vec4::ZERO,
            linear_colors: [Vec4::ZERO; MAX_LIGHTS],
            stencil: [Vec4::ZERO; 3],
        }
    }
}

/// What `AREA_LIGHTS` holds: the lights `game_render::spawn::pick_lights` chose and the
/// lightning's flash (`weather`). Each changes its own part here and puts
/// the whole list up (`upload`), one small write either way.
#[derive(Resource, Default)]
pub struct AreaLights(pub LightList);

impl AreaLights {
    pub fn upload(&self, buffers: &mut Assets<ShaderBuffer>) {
        if let Some(mut buffer) = buffers.get_mut(&AREA_LIGHTS) {
            crate::shader_data::set(&mut buffer, &self.0);
        }
    }
}

/// Exact 2D projected tangent bounds for a sphere `(a, d, r)` onto NDC via
/// focal length `f` (positive), clipped to the near plane `z = -near` when
/// the sphere straddles the near plane.
fn project_sphere_axis(a: f32, d: f32, r: f32, f: f32, near: f32) -> (f32, f32) {
    let dist2 = a * a + d * d;
    let t2 = dist2 - r * r;
    if t2 <= 0.0 {
        return (-1.0, 1.0);
    }
    let t = t2.sqrt();
    let min_den = d * t + a * r;
    let max_den = d * t - a * r;
    let crosses_near = d - r <= near;
    let cap_r = if crosses_near {
        (r * r - (d - near) * (d - near)).max(0.0).sqrt()
    } else {
        0.0
    };
    let z_lo = min_den * (t / dist2);
    let z_hi = max_den * (t / dist2);
    let lo = if min_den > 1e-4 && (!crosses_near || z_lo >= near) {
        ((a * t - d * r) / min_den) * f
    } else if crosses_near {
        ((a - cap_r) / near) * f
    } else {
        -1.0
    };
    let hi = if max_den > 1e-4 && (!crosses_near || z_hi >= near) {
        ((a * t + d * r) / max_den) * f
    } else if crosses_near {
        ((a + cap_r) / near) * f
    } else {
        1.0
    };
    (lo.min(hi), lo.max(hi))
}

impl LightList {
    /// The first `MAX_LIGHTS` of `lights`, tracking leading combat lights,
    /// category bitmasks, and the dominant non-combat outdoor sun lamp in O(1).
    pub fn of(lights: impl IntoIterator<Item = GpuLight>) -> LightList {
        let mut list = LightList::default();
        let mut best_score = 0.0_f32;
        let srgb_decode = |v: f32| -> f32 {
            let v = v.max(0.0);
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        for (idx, (slot, light)) in list.lights.iter_mut().zip(lights).enumerate() {
            *slot = light;
            let c = light.color_multiplier;
            list.linear_colors[idx] = Vec4::new(
                srgb_decode(c.x),
                srgb_decode(c.y),
                srgb_decode(c.z),
                c.x.max(c.y).max(c.z) * c.w,
            );
            list.count += 1;
            let bit = 1u32 << idx;
            if light.kind.z == LIGHT_COMBAT {
                list.combat_count = list.count;
                list.light_masks.x |= bit;
            } else {
                list.light_masks.y |= bit;
                if light.kind.y == LIGHT_DYNAMIC_ALL {
                    list.light_masks.z |= bit;
                }
                if light.kind.x == 0 {
                    list.light_masks.w |= bit;
                }
                if light.position_radius.w > 12.0 && light.position_radius.y > 0.0 {
                    let mult = light.color_multiplier.w.max(0.0);
                    let r = light.color_multiplier.x.max(0.0).powf(2.2) * mult;
                    let g = light.color_multiplier.y.max(0.0).powf(2.2) * mult;
                    let b = light.color_multiplier.z.max(0.0).powf(2.2) * mult;
                    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                    let elev = light.position_radius.y.clamp(0.0, 100.0) * 0.01;
                    let score = luma * (0.25 + elev);
                    if score > best_score {
                        best_score = score;
                        list.sun_pos_valid = light.position_radius.truncate().extend(1.0);
                        list.sun_color = Vec4::new(r * 1.15, g * 1.15, b * 1.15, 0.0);
                    }
                }
            }
        }
        list
    }
}

/// Projects a world-space sphere `(center, radius)` into conservative inclusive
/// tile coordinates `(x0, x1, y0, y1)` on the `32x18` screen-space tile grid.
/// Returns `None` when the sphere lies entirely outside the camera view.
pub(crate) fn project_sphere_tiles(
    center: Vec3,
    radius: f32,
    view_from_world: Mat4,
    proj: Mat4,
) -> Option<(usize, usize, usize, usize)> {
    if radius <= 0.0 {
        return None;
    }
    let is_perspective = proj.w_axis.w.abs() < 0.5;
    let fx = proj.x_axis.x.abs();
    let fy = proj.y_axis.y.abs();
    if !is_perspective || fx <= 1e-4 || fy <= 1e-4 {
        return Some((0, TILE_COLS - 1, 0, TILE_ROWS - 1));
    }
    let near = proj.w_axis.z.abs().max(0.05);
    let c = view_from_world.transform_point3(center);
    // Right-handed view space looks down -Z; forward distance is -c.z.
    let d = -c.z;
    if d + radius <= near {
        // Entire bounding sphere is behind the near plane.
        return None;
    }
    if c.length_squared() <= radius * radius {
        // Camera eye sits inside the bounding sphere.
        return Some((0, TILE_COLS - 1, 0, TILE_ROWS - 1));
    }
    let (mut min_nx, mut max_nx) = project_sphere_axis(c.x, d, radius, fx, near);
    let (mut min_ny, mut max_ny) = project_sphere_axis(c.y, d, radius, fy, near);
    // Account for asymmetric / jittered projection offset if any.
    min_nx -= proj.z_axis.x.abs();
    max_nx += proj.z_axis.x.abs();
    min_ny -= proj.z_axis.y.abs();
    max_ny += proj.z_axis.y.abs();
    if max_nx < -1.0 || min_nx > 1.0 || max_ny < -1.0 || min_ny > 1.0 {
        return None;
    }
    let tx_lo = ((min_nx * 0.5 + 0.5) * TILE_COLS as f32).floor() as isize - 1;
    let tx_hi = ((max_nx * 0.5 + 0.5) * TILE_COLS as f32).floor() as isize + 1;
    // NDC +1 is top of screen (frag y = 0 => tile row 0).
    let ty_lo = ((0.5 - max_ny * 0.5) * TILE_ROWS as f32).floor() as isize - 1;
    let ty_hi = ((0.5 - min_ny * 0.5) * TILE_ROWS as f32).floor() as isize + 1;
    let x0 = tx_lo.clamp(0, (TILE_COLS - 1) as isize) as usize;
    let x1 = tx_hi.clamp(0, (TILE_COLS - 1) as isize) as usize;
    let y0 = ty_lo.clamp(0, (TILE_ROWS - 1) as isize) as usize;
    let y1 = ty_hi.clamp(0, (TILE_ROWS - 1) as isize) as usize;
    Some((x0, x1, y0, y1))
}

/// Projects a world-space sphere `(center, radius)` into conservative inclusive
/// screen-space tiles and sets `bit` in `masks` for every overlapped tile.
pub(crate) fn stamp_sphere_tiles(
    masks: &mut [UVec4; TILE_MASK_WORDS],
    bit: u32,
    center: Vec3,
    radius: f32,
    view_from_world: Mat4,
    proj: Mat4,
) {
    let Some((x0, x1, y0, y1)) = project_sphere_tiles(center, radius, view_from_world, proj) else {
        return;
    };
    for ty in y0..=y1 {
        let row = ty * TILE_COLS;
        for tx in x0..=x1 {
            let tile_idx = row + tx;
            let word = &mut masks[tile_idx >> 2];
            match tile_idx & 3 {
                0 => word.x |= bit,
                1 => word.y |= bit,
                2 => word.z |= bit,
                _ => word.w |= bit,
            }
        }
    }
}

impl LightList {
    /// Projects all active `LIGHT_COMBAT` bounding spheres into the main camera's
    /// `32x18` screen-space tile grid (`tile_masks`).
    pub fn update_tiles(&mut self, view_from_world: Mat4, proj: Mat4, viewport: Vec4) {
        self.tile_masks = [UVec4::ZERO; TILE_MASK_WORDS];
        if self.light_masks.x == 0 || viewport.z <= 0.0 || viewport.w <= 0.0 {
            self.tile_viewport = Vec4::ZERO;
            return;
        }
        self.tile_viewport = viewport;

        let mut remaining = self.light_masks.x;
        while remaining != 0 {
            let idx = remaining.trailing_zeros() as usize;
            remaining &= remaining - 1;
            let light = self.lights[idx];
            let radius = (light.position_radius.w + light.way.w.max(0.0)).max(0.0);
            stamp_sphere_tiles(
                &mut self.tile_masks,
                1u32 << idx,
                light.position_radius.truncate(),
                radius,
                view_from_world,
                proj,
            );
        }
    }
}

/// A particle quad's vertex as `particles.wesl` reads it: place (its
/// emitter's parent's space), texture coordinate and colour.
#[derive(ShaderType, Clone, Copy, Default)]
pub struct GpuParticle {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub colour: [f32; 4],
}

/// `GpuParticle`'s size in the list.
pub const PARTICLE_BYTES: usize = 36;

/// A mesh's own lighting inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    pub self_illum: [f32; 3],
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    /// The alpha controller; multiplies the output alpha (xoreos
    /// `fraggle.a *= _alpha`), and below 1 makes the mesh transparent
    /// (as reone treats a mesh).
    pub alpha: f32,
    pub is_static: bool,
    /// Room geometry: drawn unlit as diffuse × lightmap, with fights' lights
    /// added to it (`ROOM`), and never lit by the light probes.
    pub is_room: bool,
    /// A room mesh of an area that has no lightmap. It is lit, not drawn
    /// at full light.
    ///
    /// KOTOR's executable draws the rooms in a pass of their own. For that
    /// pass it sets the scene's ambient light to black and turns on only
    /// the lamps of dynamic type 1 (`STATIC`). Each mesh gives its
    /// self-illumination as the colour it emits. So a room mesh without a
    /// lightmap shows as bright as its self-illumination, plus what the few
    /// lamps of type 1 add. (This was read in KOTOR 2's Mac program, which
    /// keeps its function names. KOTOR 1's program sets the ambient light
    /// to black around its room pass in the same way.)
    ///
    /// The models are made for this rule. KOTOR 1's light panels, its signs
    /// and Kashyyyk's grass have a self-illumination of 1, and still show at
    /// full light. Kashyyyk's bark without a lightmap has 0.29, and
    /// the bench seats of the Manaan hotel have 0.13 (issue 557). Kashyyyk's
    /// root trunk and its vines have none, and show dark (issues 545 and
    /// 546).
    ///
    /// A mesh under the room's animated node (the child named after the
    /// room's model with an "a" added) is an object of its own in the
    /// games, lit by the area's ambient light. It is not `room_flat`. The
    /// Unknown World's palm trunks hang there (issue 850).
    pub room_flat: bool,
    /// The model's header lets the area's fog draw over it.
    pub fogged: bool,
}

impl Lighting {
    /// How one mesh of a blade a mod ships is lit (`BladeSpec::meshes`), its
    /// texture's facts `facts`. A mesh whose texture is a decal glows at full
    /// light (`crate::surface::decal_glow`), as it does on any other model. The
    /// Schematic Lightsaber Mod's blade cores are blended decal meshes with no
    /// self-illumination. Lit by the area's lamps alone, they showed grey and
    /// dark on the side away from the light.
    pub fn shipped_blade(
        part: &asset_odyssey::model::MeshIr,
        facts: &asset_odyssey::texture::TextureFacts,
    ) -> Lighting {
        Lighting {
            self_illum: crate::surface::decal_glow(part.self_illum, Some(facts)),
            ambient: part.ambient,
            diffuse: part.diffuse,
            alpha: part.alpha,
            is_static: false,
            is_room: false,
            room_flat: false,
            fogged: false,
        }
    }
}

/// The area's distance fog (ARE `SunFog*`): its colour, and the distances
/// from the eye where it begins and where it is whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: [f32; 3],
    pub near: f32,
    pub far: f32,
    /// The haze that the area shares with the land beyond it, which takes
    /// the place of `near` and `far` under Enhanced lighting.
    pub haze: Option<crate::distance_file::Haze>,
}

/// What the area lights every mesh with: its ambient colour for objects
/// without lightmaps, and its fog; and whether its lights' shadows fall on
/// its opaque surfaces (a module's world, not a 3D view's stage).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaLight {
    pub ambient: [f32; 3],
    pub fog: Option<Fog>,
    pub shadowed: bool,
    /// Its models take the light probes' light in place of `ambient` under
    /// Enhanced lighting (`PROBED`). Rooms never do.
    pub probed: bool,
    /// Its bake asks for its rooms' surfaces with no lightmap to be dark
    /// (`DARK_UNLIT`, `unlit.txt` in the bake's folder).
    pub dark_unlit: bool,
    /// It is drawn with its bake (`LoadedScene::baked`), so its rooms'
    /// meshes without a lightmap take the bake's light (`room_flat_light`).
    pub baked: bool,
    /// The area's fitted lights shine (`crate::light_mode::wanted_in`), so a
    /// room's lamp that the files do not set to glow may glow
    /// (`fitted_lights::switched_on`).
    pub fitted: bool,
    /// Its models are in the rooms of a ship, so its sun reaches them
    /// through the windows alone (`exterior_sun`).
    pub windowed: bool,
}

impl AreaLight {
    /// No fog, no shadows.
    pub fn ambient(ambient: [f32; 3]) -> AreaLight {
        AreaLight {
            ambient,
            fog: None,
            shadowed: false,
            probed: false,
            dark_unlit: false,
            baked: false,
            fitted: false,
            windowed: false,
        }
    }
}

impl Lighting {
    /// For the material cache.
    pub fn bits(&self) -> [u32; 11] {
        let norm = |v: f32| {
            if v == 0.0 {
                0.0f32.to_bits()
            } else {
                v.to_bits()
            }
        };
        let [a, b, c] = self.self_illum.map(norm);
        let [d, e, f] = self.ambient.map(norm);
        let [g, h, i] = self.diffuse.map(norm);
        [
            a,
            b,
            c,
            d,
            e,
            f,
            g,
            h,
            i,
            norm(self.alpha),
            u32::from(self.is_static)
                | (u32::from(self.is_room) << 1)
                | (u32::from(self.fogged) << 2)
                | (u32::from(self.room_flat) << 3),
        ]
    }
}
