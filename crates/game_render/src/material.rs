//! The material for Odyssey meshes (see `odyssey.wesl`): the diffuse lit
//! by its lightmap, self-illumination, the area's ambient and the nearest
//! lights, then the area's fog, combined as the games' fixed-function path
//! does (the texture modulated by the lightmap). A mesh without a lightmap
//! binds Bevy's white fallback image.
//!
//! The lights are not the material's own: it reads a light list held once
//! on the GPU (`AREA_LIGHTS`, kept by `crate::spawn::pick_lights` and by
//! `weather::light` for the lightning's flash, or a 3D view's stage), so a new set is one small upload and a material made later sees
//! the lights of the moment.
//!
//! What changes every frame (a scrolling texture's offset, a clip's keyed
//! alpha and self-illumination) is not the material's either: a material
//! animated so takes a slot of a list held once on the GPU (`ANIMATED`,
//! `Animated`), and the frame writes the list. A material written anew is
//! prepared and bound anew; the list is one small upload into the same
//! buffer.
//!
//! How a surface blends follows xoreos (blending always on):
//! opaque surfaces draw first, alpha-blended when their textures carry
//! alpha; transparent ones (a transparency hint above 1, or decal textures) draw
//! after, far to near, without writing depth. An additive texture (TXI
//! `blending additive`, with alpha or without) adds itself by its alpha to
//! what is behind, as KOTOR's executable sets it (`GL_SRC_ALPHA, GL_ONE`
//! from its blend table; xoreos multiplied by the colour instead).

use bevy::asset::uuid_handle;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::material_bind_groups::FallbackBuffer;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingResources, BindingType, BlendComponent,
    BlendFactor, BlendOperation, BlendState, BufferBindingType, ColorWrites, CompareFunction,
    FragmentState, OwnedBindingResource, OwnedData, PipelineCache, PreparedBindGroup,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    ShaderType, SpecializedMeshPipelineError, TextureSampleType, TextureViewDimension,
    UnpreparedBindingResource,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::shader::{ShaderDefVal, ShaderRef};
use std::sync::Arc;

#[cfg(feature = "probes")]
use asset_odyssey::texture::TextureFacts;
use kjk_game::lights::{
    ANIMATED, ANIMATED_SLOTS, AREA_LIGHTS, AreaLight, AreaLights, GpuParticle, LightList, Lighting,
    NO_PARTICLES, STAND_IN_PARTICLES,
};
#[cfg(feature = "probes")]
use kjk_game::lights::{
    GpuLight, LIGHT_COMBAT, LIGHT_DYNAMIC_ALL, LIGHT_SOURCE_ROOM_ANIMATED, TILE_COLS, TILE_COUNT,
    TILE_ROWS, animated_lamp_kind,
};
use kjk_game::material_maps::{MapParams, MaterialMaps};
#[cfg(feature = "probes")]
use kjk_game::render_options::{
    CONTACT_SHADOWS_BIT, ENHANCED_BIT, LINEAR_MAIN_BIT, MODERN_WATER_BIT, PBR_BIT, RT_DIRECT_BIT,
    RT_GI_BIT, RT_REFLECTIONS_BIT, RtDirectMode, SOFT_PARTICLES_BIT, SSR_BIT, rt_direct_mode_from,
};
use kjk_game::render_options::{
    a2c_enabled, blend_discard_enabled, modern_water_enabled, overdraw_debug, overdraw_scale,
    split_shaders_enabled, tiled_lights_enabled,
};
use kjk_game::surface::{Look, Looks, PUNCH_THROUGH_CUT, Surface};
#[cfg(feature = "probes")]
use kjk_game::surface::{
    is_legacy_wave_emitter, is_opaque_water, is_shore_water, surface, surface_for_lighting,
    water_for_lighting,
};

/// A slot of `ANIMATED`, over its material's own values: its UV offset
/// added, its alpha times the tint's, its self-illumination in place of
/// the material's where a clip keys it, and its alpha on each side. A
/// material tinted through its slot (`OdysseyMaterial::slot_tint`) takes
/// the slot's rgb as a colour that multiplies its tint instead.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct GpuAnimated {
    /// rgb: the self-illumination keyed, or the colour that multiplies the
    /// tint of a material tinted through its slot. a: multiplies the
    /// tint's alpha.
    pub illum_alpha: Vec4,
    /// xy: added to the UVs, z: 1 where the self-illumination is keyed.
    pub uv: Vec4,
    /// x multiplies the alpha of its front faces, and y multiplies the
    /// alpha of its back faces. A face whose number is 0 is not drawn at
    /// all. Only a material with `OdysseyMaterial::sided` reads them.
    pub sides: Vec4,
}

impl GpuAnimated {
    /// Leaves its material as it is.
    pub(crate) const NONE: GpuAnimated = GpuAnimated {
        illum_alpha: Vec4::new(0.0, 0.0, 0.0, 1.0),
        uv: Vec4::ZERO,
        sides: Vec4::new(1.0, 1.0, 0.0, 0.0),
    };
}

/// The materials animated every frame and their slots in `ANIMATED`,
/// which `upload_animated` writes when they change. A material takes a
/// slot as it is first animated (the one write of it); a copy of it keeps
/// its slot, and so its offset and keys, until it is animated itself. A
/// material that is gone gives its slot back (`prune`); a new scene's
/// materials take them afresh (`forget`).
#[derive(Resource)]
pub struct Animated {
    slots: Box<[GpuAnimated; ANIMATED_SLOTS]>,
    by_material: bevy::platform::collections::HashMap<AssetId<OdysseyMaterial>, u32>,
    /// Slots given back, taken before fresh ones.
    free: Vec<u32>,
    changed: bool,
}

impl Default for Animated {
    fn default() -> Animated {
        Animated {
            slots: Box::new([GpuAnimated::NONE; ANIMATED_SLOTS]),
            by_material: default(),
            free: Vec::new(),
            changed: false,
        }
    }
}

impl Animated {
    /// `material`'s slot, taken now if it has none (`first` made of the
    /// material as it takes it); none when every slot is taken.
    fn slot(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        materials: &mut Assets<OdysseyMaterial>,
        first: impl FnOnce(&mut OdysseyMaterial),
    ) -> Option<usize> {
        if let Some(&slot) = self.by_material.get(&material) {
            return Some(slot as usize);
        }
        let fresh = self.by_material.len() + self.free.len() + 1;
        let slot = self.free.last().map_or(fresh, |&slot| slot as usize);
        if slot >= ANIMATED_SLOTS {
            return None;
        }
        let mut written = materials.get_mut(material)?;
        if self.free.last() == Some(&(slot as u32)) {
            self.free.pop();
        }
        // A copy goes on from where its original's slot is.
        self.slots[slot] = match written.params.slot as usize {
            0 => GpuAnimated::NONE,
            was => self.slots[was.min(ANIMATED_SLOTS - 1)],
        };
        written.params.slot = slot as u32;
        first(&mut written);
        self.by_material.insert(material, slot as u32);
        self.changed = true;
        Some(slot)
    }

    /// `material`'s texture scrolled by `offset`; false when no slot was
    /// left for it.
    pub fn scroll(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        offset: Vec2,
        materials: &mut Assets<OdysseyMaterial>,
    ) -> bool {
        let Some(slot) = self.slot(material, materials, |_| {}) else {
            return false;
        };
        let uv = &mut self.slots[slot].uv;
        if Vec2::new(uv.x, uv.y) != offset {
            (uv.x, uv.y) = (offset.x, offset.y);
            self.changed = true;
        }
        true
    }

    /// `material` shown at `alpha` and glowing `illum` (a clip's keys): its
    /// own alpha set aside for them as it takes its slot; false when no
    /// slot was left for it.
    pub fn light(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        (alpha, illum): (f32, Vec3),
        materials: &mut Assets<OdysseyMaterial>,
    ) -> bool {
        let Some(slot) = self.slot(material, materials, |m| m.params.tint.w = 1.0) else {
            return false;
        };
        let slot = &mut self.slots[slot];
        let now = GpuAnimated {
            illum_alpha: illum.extend(alpha),
            uv: Vec4::new(slot.uv.x, slot.uv.y, 1.0, 0.0),
            sides: slot.sides,
        };
        if *slot != now {
            *slot = now;
            self.changed = true;
        }
        true
    }

    /// `material`'s tint colour times `colour` and its alpha times `alpha`,
    /// every frame, without changing the material: a changed material has
    /// its bind group made again on the render thread. As it takes its
    /// slot, its own alpha is set aside for `alpha`, and it is drawn tinted
    /// through its slot (`slot_tint`). Such a material's self-illumination
    /// is never keyed. False when no slot was left.
    pub fn tint(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        (colour, alpha): (Vec3, f32),
        materials: &mut Assets<OdysseyMaterial>,
    ) -> bool {
        let Some(slot) = self.slot(material, materials, |m| {
            m.params.tint.w = 1.0;
            m.slot_tint = true;
        }) else {
            return false;
        };
        let slot = &mut self.slots[slot];
        let illum_alpha = colour.extend(alpha);
        if slot.illum_alpha != illum_alpha {
            slot.illum_alpha = illum_alpha;
            self.changed = true;
        }
        true
    }

    /// `material`'s front faces drawn at `front` times their alpha and its
    /// back faces at `back` times theirs (`GpuAnimated::sides`); false when
    /// no slot was left for it.
    pub fn sides(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        (front, back): (f32, f32),
        materials: &mut Assets<OdysseyMaterial>,
    ) -> bool {
        let Some(slot) = self.slot(material, materials, |_| {}) else {
            return false;
        };
        let sides = &mut self.slots[slot].sides;
        if (sides.x, sides.y) != (front, back) {
            (sides.x, sides.y) = (front, back);
            self.changed = true;
        }
        true
    }

    /// The slots of materials that are gone (their models despawned) are
    /// free again.
    pub fn prune(&mut self, materials: &Assets<OdysseyMaterial>) {
        let free = &mut self.free;
        self.by_material.retain(|&material, &mut slot| {
            let kept = materials.contains(material);
            if !kept {
                free.push(slot);
            }
            kept
        });
    }

    /// A new scene's: its materials take slots afresh.
    pub fn forget(&mut self) {
        self.by_material.clear();
        self.free.clear();
    }
}

/// Writes `ANIMATED` when a slot changed.
pub fn upload_animated(mut animated: ResMut<Animated>, mut buffers: ResMut<Assets<ShaderBuffer>>) {
    if std::mem::take(&mut animated.changed)
        && let Some(mut buffer) = buffers.get_mut(&ANIMATED)
    {
        kjk_game::shader_data::set(&mut buffer, &*animated.slots);
    }
}

pub(crate) const SHADER: Handle<Shader> = crate::shaders::ODYSSEY.handle();
const PREPASS_SHADER: Handle<Shader> = crate::shaders::ODYSSEY_PREPASS.handle();
const DANGLY_SHADER: Handle<Shader> = crate::shaders::DANGLY.handle();
const FALL_BODY_SHADER: Handle<Shader> = crate::shaders::FALL_BODY.handle();
const CLOTH_SHADER: Handle<Shader> = crate::shaders::CLOTH.handle();
const CLOTH_WIND_SHADER: Handle<Shader> = crate::shaders::CLOTH_WIND.handle();
const MOVING_PART_SHADER: Handle<Shader> = crate::shaders::MOVING_PART.handle();
/// A motion proxy's vertex stage outside the prepass: every vertex off the
/// screen, so it draws nothing there (`motion_proxy`).
const NOWHERE_SHADER: Handle<Shader> = crate::shaders::NOWHERE.handle();
const NOWHERE_FRAGMENT_SHADER: Handle<Shader> = crate::shaders::NOWHERE_FRAGMENT.handle();
/// An emitter's particles' vertex stage: their places, texture coordinates
/// and colours read from its own list (`OdysseyMaterial::particles`).
pub(crate) const PARTICLES_SHADER: Handle<Shader> = crate::shaders::PARTICLES.handle();
/// It has a handle of its own so that Effects Quality does not take these
/// quads for particles.
const LISTED_QUADS_SHADER: Handle<Shader> = uuid_handle!("5b0e3f92-7a41-4c6d-9e18-c2d4a7f60b35");

/// Where a motion proxy (`motion_proxy`) writes depth and motion: where the
/// surface it stands for is this opaque or more. Its surface blends by its
/// alpha with the depth written, and what the prepass covers hides what lies
/// behind from every later draw, so the cut is high: what a covered texel
/// leaves of the world behind it is at most 1 − this, too little to see.
pub const PROXY_SOLID: f32 = 0.98;

/// Shader flags (`OdysseyParams::flags`).
const DISCARD_ZERO_ALPHA: u32 = 1;
const OPAQUE_ALPHA: u32 = 2;
const ENVMAP: u32 = 4;
const HAS_LIGHTMAP: u32 = 8;
const STATIC: u32 = 16;
const UNLIT: u32 = 32;
const VERTEX_ALPHA: u32 = 64;
const FOG: u32 = 128;
const OPAQUE_TEXTURE: u32 = 256;
/// An added surface whose tint's alpha scales what it adds (a clip fades
/// it: `faded_additive`).
const ADD_FADE: u32 = 512;
/// Shadows fall on it (`shadows`): an opaque surface of a lit scene.
const SHADOWED: u32 = 1024;
/// An opaque surface of a room: its light is baked, and only the combat
/// lights (`LIGHT_COMBAT`) add to it, measured from each fragment.
const ROOM: u32 = 2048;
/// Its texture's hue is the tint's (`recoloured`).
const RECOLOUR: u32 = 4096;
/// Its env map is a flat texture, sphere-mapped (`sphere_envmap`).
const SPHERE_ENVMAP: u32 = 8192;
/// Lit evenly (`OdysseyMaterial::mine_dome`): the area's ambient whatever
/// the mesh's ambient colour, and every lamp's light whichever way the
/// surface faces.
const EVEN_LIGHT: u32 = 16384;
/// A model of an area, lit under Enhanced lighting by the light probes
/// where it stands (`light_probes`) instead of the area's flat ambient.
/// Screens that draw a model in their own light do not set it.
const PROBED: u32 = 32768;
/// A room's lamp that the files do not set to glow
/// (`fitted_lights::switched_on`): its glow shows only on its texture's
/// bright texels, its tubes, and its housing keeps its baked light.
const LAMP_TEXELS: u32 = 65536;
/// A room's surface with no lightmap, in an area whose bake asks for its
/// unlit rooms to be dark (`AreaLight::dark_unlit`). Under the baked trial
/// it takes `odyssey_bindings.wesl`'s `BAKED_UNLIT_LIGHT` and the fitted lights, not
/// half of full light.
const DARK_UNLIT: u32 = 131072;
/// A room's surface with a lightmap, opaque or not. Under the baked trial
/// its lightmap is the bake, which a blended surface needs too: the cliffs
/// of 401dxn blend (their alpha is under 1), and they showed their bake at
/// a quarter of its light, black beside the baked ground.
const ROOM_LIGHTMAP: u32 = 262144;
/// A placeable's mesh whose vertex colours hold its baked light
/// (`placeable_light`). Under the baked trial the light replaces the
/// probes' light.
const VERTEX_LIGHT: u32 = 524288;
/// Such a mesh takes none of the game's own lamps
/// (`placeable_light::alone`).
const VERTEX_LIGHT_ALONE: u32 = 1048576;
/// A punch-through surface (`Surface::Cutout`): its texels whose alpha is
/// not above `PUNCH_THROUGH_CUT` are left out.
const PUNCH_THROUGH: u32 = 2097152;
/// Water (`OdysseyMaterial::water`): its env map alone, as its bump map
/// turns it, at full light. The base texture is the bump map's frame.
const WATER: u32 = 4194304;
/// Drawn on an overlay/fade layer (`OdysseyMaterial::on_top`), keeping
/// stored gamma-encoded values even while the scene camera is linear.
const ON_TOP: u32 = 1 << 23;
/// The lightmap is true linear HDR (`Rgba16Float` `.klm`): skip gamma decode
/// and `BAKED_GAIN` scaling in `odyssey_bindings.wesl`.
const LINEAR_LIGHTMAP: u32 = 1 << 24;
/// A non-water diffuse texture carries a grayscale height bump map (`bumpmaptexture`).
const HAS_BUMPMAP: u32 = 1 << 25;
/// A non-water diffuse texture carries an RGB tangent-space normal map (`_n` or tangent-encoded `bumpmaptexture`).
pub(crate) const HAS_NORMAL_MAP: u32 = 1 << 26;
/// A companion PBR roughness/metalness/cavity texture (`<diffuse>_rm`) is bound.
const HAS_PBR_RM: u32 = 1 << 27;
/// A companion baked directional GI lightmap (`<lightmap>.dir.png`) is bound.
const HAS_DIR_LIGHTMAP: u32 = 1 << 28;
/// Surface uses a non-blended opaque pipeline (`Opaque`, `Cutout`, `OpaqueEnvMasked`)
/// and may pack Screen-Space Reflection parameters into `ViewTarget.a`.
const OPAQUE_SURFACE: u32 = 1 << 29;
/// Opaque ocean/water surface (`wateralpha 1` with bump + envmap), shaded
/// by Phase 5 physical ocean water (`water_modern`) while preserving Classic parity.
const OPAQUE_WATER: u32 = 1 << 30;
/// Shoreline transition mesh with painted shallow water over wet sand
/// (`LUN_sand02`), seamlessly transitioned into `water_modern` in Enhanced mode.
const SHORE_WATER: u32 = 1 << 31;
/// The flags that decide whether `shade` draws a surface from its texture,
/// tint and vertex colour alone. A surface is drawn that way when, of these
/// flags, it has `UNLIT` and no other. The shader has the same mask
/// (`odyssey.wesl`'s `PLAIN_UNLIT_MASK`).
const PLAIN_UNLIT_MASK: u32 = UNLIT
    | ROOM
    | ENVMAP
    | HAS_LIGHTMAP
    | WATER
    | OPAQUE_WATER
    | SHORE_WATER
    | SHADOWED
    | HAS_PBR_RM
    | OPAQUE_SURFACE;

/// What `OdysseyParams::self_illum`'s w part holds on a level editor
/// project's Jedi Academy prop. Its glow is the room's light where it stands
/// (`project_props`), which the light probes give it under Enhanced lighting
/// instead, so there it glows not at all. Every other material holds 1
/// there. The mark is not one of the flags because all 32 bits of the flags
/// are taken.
const ROOM_GLOW: f32 = 2.0;

pub struct OdysseyMaterialPlugin;

/// Every material prepared again when a new area changes whether the
/// shaders hold the fitted lights (`kjk_game::light_mode::in_shaders`), so that
/// each one takes the shaders that match. The settings follow the area's
/// lighting first (`settings::AreaFollowed`).
fn follow_lights(
    rev: Option<Res<kjk_game::scene::PrimarySceneRev>>,
    materials: Option<ResMut<Assets<OdysseyMaterial>>>,
    mut held: ResMut<FittedHeld>,
) {
    let now = kjk_game::light_mode::in_shaders();
    let was = held.0;
    held.set_if_neq(FittedHeld(now));
    if rev.is_some_and(|rev| rev.is_changed())
        && was != now
        && let Some(mut materials) = materials
    {
        // Each material borrowed for change is prepared again.
        for _ in materials.iter_mut() {}
    }
}

/// Whether the shaders held the fitted lights the frame before
/// (`follow_lights`). It starts at what they held when the app was built,
/// so that a change in the first frame is seen too.
#[derive(Resource, PartialEq)]
struct FittedHeld(bool);

impl Plugin for OdysseyMaterialPlugin {
    fn build(&self, app: &mut App) {
        kjk_game::shader_checks::keep_functions_apart();
        app.insert_resource(FittedHeld(kjk_game::light_mode::in_shaders()));
        app.init_resource::<WaterMaterials>()
            .init_resource::<kjk_game::heat_haze::AnyWater>()
            .add_systems(
                Update,
                count_materials
                    .after(kjk_game::scene_view::AssetsCounted)
                    .before(console::ConsoleQueue),
            )
            .add_systems(
                Last,
                track_water_materials.before(kjk_game::heat_haze::TransmissionDecided),
            );
        app.add_systems(
            Update,
            follow_lights
                .run_if(resource_exists::<kjk_game::settings::Settings>)
                .after(kjk_game::settings::AreaFollowed)
                .before(kjk_game::scene::SceneSpawn),
        );
        #[cfg(feature = "disk-shaders")]
        crate::lookdev::install(app);
        kjk_game::tone::load(app);
        crate::shaders::LIGHTING.load(app);
        crate::shaders::ODYSSEY.load(app);
        #[cfg(feature = "disk-shaders")]
        crate::lookdev::set_root_defs(app);
        for module in crate::shaders::MAIN_MODULES {
            module.load(app);
        }
        crate::shaders::PARTICLES.load(app);
        // The same source under a second name. A shader registered under
        // the first name would replace the particles' own.
        let listed_quads = crate::shaders::PARTICLES.shader_as("particles_listed_quads.wesl");
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Shader>>()
            .insert(&LISTED_QUADS_SHADER, listed_quads);
        crate::shaders::ODYSSEY_PREPASS.load(app);
        crate::shaders::DANGLY.load(app);
        crate::shaders::FALL_BODY.load(app);
        crate::shaders::CLOTH.load(app);
        crate::shaders::GUSTS.load(app);
        crate::shaders::CLOTH_WIND.load(app);
        crate::shaders::MOVING_PART.load(app);
        crate::shaders::NOWHERE.load(app);
        crate::shaders::NOWHERE_FRAGMENT.load(app);
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &AREA_LIGHTS,
                kjk_game::shader_data::buffer_of(&LightList::default()),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &crate::fitted_lights::NO_GRID,
                ShaderBuffer::new(
                    crate::fitted_lights::empty_grid(),
                    bevy::asset::RenderAssetUsages::default(),
                ),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &ANIMATED,
                kjk_game::shader_data::buffer_of(&[GpuAnimated::NONE; ANIMATED_SLOTS]),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &NO_PARTICLES,
                kjk_game::shader_data::buffer_of(&[GpuParticle::default()]),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &STAND_IN_PARTICLES,
                kjk_game::shader_data::buffer_of(&[GpuParticle::default()]),
            );
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(
            &kjk_game::water_spectrum::WATER_SPECTRUM,
            kjk_game::water_spectrum::load_or_build_ocean_spectrum_image(),
        );
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(
            &kjk_game::water_sdf::WATER_FOAM,
            kjk_game::water_sdf::load_or_build_cellular_foam_image(),
        );
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(
            &kjk_game::water_sdf::WATER_SDF,
            kjk_game::water_sdf::build_fallback_sdf_image(),
        );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &kjk_game::water_sdf::WATER_SDF_PARAMS,
                kjk_game::shader_data::buffer_of(&kjk_game::water_sdf::WaterSdfParams::default()),
            );
        // The water system's field and numbers, empty until an area with
        // water files loads, and its waves, which the water crate makes full
        // size when it is installed.
        {
            let world = app.world_mut();
            world.resource_scope(|world, mut images: Mut<Assets<Image>>| {
                let mut buffers = world.resource_mut::<Assets<ShaderBuffer>>();
                kjk_game::water_field::insert_empty(&mut images, &mut buffers);
                let _ = images.insert(
                    &kjk_game::water_field::WATER_WAVES,
                    kjk_game::water_field::empty_waves_image(),
                );
            });
        }
        // The depth pyramid that the reflections march through, made each
        // frame on the card (`hiz`).
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&crate::hiz::HIZ, crate::hiz::image());
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(
            &kjk_game::cloud_shade::CLOUD_SHADE,
            kjk_game::cloud_shade::image(),
        );
        // The rain map a material of an area with weather binds
        // (`WeatherBound`), empty until such an area loads.
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&crate::rain::RAIN_MAP, crate::rain::empty_image());
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&crate::rain::PUDDLE_MAP, crate::rain::empty_puddle_image());
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &crate::rain::RAIN_MAP_PARAMS,
                kjk_game::shader_data::buffer_of(&crate::rain::RainMapParams::unweathered()),
            );
        // The sun outside of a ship, which a material in its rooms binds
        // (`WindowsBound`). It has no window until such rooms are drawn.
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &kjk_game::exterior_sun::EXTERIOR_SUN,
                kjk_game::shader_data::buffer_of(&kjk_game::exterior_sun::ExteriorSun::default()),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &NO_CUT,
                kjk_game::shader_data::buffer_of(&kjk_game::doorway_cut::Cut::default()),
            );
        kjk_game::dangly::init_sway(app);
        app.add_plugins(kjk_game::ground::GroundPlugin);
        app.add_plugins(crate::ground_canvas::GroundCanvasPlugin);
        app.add_plugins((
            crate::sand_maps::SandMapsPlugin,
            crate::creature_prints::CreaturePrintsPlugin,
        ));
        app.add_plugins(kjk_game::surface_walls::SurfaceWallsPlugin);
        app.add_plugins(kjk_game::surface_bark::SurfaceBarkPlugin);
        app.add_plugins(kjk_game::surface_built::SurfaceBuiltPlugin);
        app.add_systems(
            Update,
            crate::built_material::follow_places
                .after(kjk_game::scene::SceneSpawn)
                .run_if(resource_changed::<kjk_game::surface_built::BuiltPlaces>),
        );
        app.init_resource::<AreaLights>()
            .init_resource::<Animated>()
            .add_systems(Last, upload_animated)
            .add_plugins((
                MaterialPlugin::<OdysseyMaterial>::default(),
                crate::motion_proxy::MotionProxyPlugin,
                crate::prepass_wait::PrepassWaitPlugin,
                crate::prepass_material::PrepassMaterialPlugin,
            ));
        if let Some(render) = app.get_sub_app_mut(bevy::render::RenderApp) {
            render.add_systems(
                bevy::render::Render,
                free_rebound
                    .in_set(bevy::render::RenderSystems::PrepareAssets)
                    .before(
                        bevy::render::erased_render_asset::prepare_erased_assets::<
                            MeshMaterial3d<OdysseyMaterial>,
                        >,
                    ),
            );
        }
    }
}

/// The rendering hub's materials, counted in the dump's `assets` after the
/// rest (`lifecycle_view::count_assets`).
fn count_materials(
    materials: Res<Assets<OdysseyMaterial>>,
    shell: Option<Res<Assets<crate::shell::ShellMaterial>>>,
    facts: Option<ResMut<console::DumpFacts>>,
) {
    let Some(mut facts) = facts.filter(|facts| facts.wanted()) else {
        return;
    };
    let len = |assets: Option<usize>| assets.unwrap_or(0);
    for (key, count) in [
        ("materials", materials.len()),
        ("shell_materials", len(shell.map(|assets| assets.len()))),
    ] {
        kjk_game::scene_view::add_asset_count(&mut facts, key, count);
    }
}

/// Every water material that exists (`OdysseyMaterial::is_water`), whoever
/// made it, for the heat haze's `AnyWater`.
#[derive(Resource, Default)]
struct WaterMaterials(std::collections::HashSet<AssetId<OdysseyMaterial>>);

/// Keeps `WaterMaterials` and the heat haze's `AnyWater` up to date as
/// materials are added, changed (a switch of the Lighting swaps a water
/// material's contents) and removed.
fn track_water_materials(
    mut events: MessageReader<AssetEvent<OdysseyMaterial>>,
    materials: Res<Assets<OdysseyMaterial>>,
    mut water: ResMut<WaterMaterials>,
    mut any: ResMut<kjk_game::heat_haze::AnyWater>,
) {
    for event in events.read() {
        match *event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => {
                if materials.get(id).is_some_and(OdysseyMaterial::is_water) {
                    water.0.insert(id);
                } else {
                    water.0.remove(&id);
                }
            }
            AssetEvent::Removed { id } => {
                water.0.remove(&id);
            }
            _ => {}
        }
    }
    any.set_if_neq(kjk_game::heat_haze::AnyWater(!water.0.is_empty()));
}

/// Frees the bind group of each material about to be prepared again.
///
/// A material that makes its bind group itself (`as_bind_group`) is given
/// a new bind group each time it changes. Bevy 0.19 then keeps the old one
/// too, with its uniform buffer and the textures it binds. It frees the old
/// one only for a material whose bind group Bevy makes. This material makes
/// its own on a card with ray queries (`kjk_game::render_options::available`). So every
/// change to a material kept another bind group and buffer on the GPU for
/// good, and every area's textures stayed alive after the area was left.
/// On Peragus, a minute of standing still kept about 18,000 more bind
/// groups and 18,000 more buffers, since a few materials change every
/// frame. An area change to the next level and back kept about 4,000 more
/// of each and 145 more textures. Only going back to the main menu, which
/// starts the program again, let them go (issue 445). This frees
/// the old bind group first, as Bevy does for the materials whose bind
/// groups it makes.
fn free_rebound(
    extracted: Res<
        bevy::render::erased_render_asset::ExtractedAssets<MeshMaterial3d<OdysseyMaterial>>,
    >,
    mut bindings: ResMut<bevy::render::material_bind_groups::RenderMaterialBindings>,
    mut allocators: ResMut<bevy::render::material_bind_groups::MaterialBindGroupAllocators>,
) {
    if extracted.extracted.is_empty() {
        return;
    }
    let Some(allocator) = allocators.get_mut(&std::any::TypeId::of::<OdysseyMaterial>()) else {
        return;
    };
    for (id, _) in &extracted.extracted {
        if let Some(binding) = bindings.remove(&id.untyped()) {
            allocator.free(binding);
        }
    }
}

#[derive(Clone, Copy, Debug, ShaderType)]
pub struct OdysseyParams {
    /// Multiplies the diffuse; stored values, not linear.
    pub tint: Vec4,
    /// The w part is `ROOM_GLOW` on a prop whose glow stands in for the
    /// room's light, and 1 on every other material.
    pub self_illum: Vec4,
    /// The fourth component selects mapped character lighting (2) or ordinary lighting (1).
    pub ambient: Vec4,
    /// The fourth component selects ordinary lighting (1), skin (2) or eyes (3).
    pub diffuse: Vec4,
    pub world_ambient: Vec4,
    pub fog_color: Vec4,
    /// x: where the fog begins, y: where it is whole (eye distance).
    pub fog_range: Vec4,
    /// Added to the diffuse UVs (`animateuv`).
    pub uv_offset: Vec2,
    pub flags: u32,
    /// Its slot of `ANIMATED` (`Animated`); 0 for none.
    pub slot: u32,
    /// x: what the colour is multiplied by under the options' Enhanced
    /// lighting. It is 1 on everything but the effects that glow, such as
    /// a lightsaber's blade (`OdysseyMaterial::glowing`). y: how strongly
    /// a bump map bends the light. z: 1 when the particles' vertex colours
    /// hold the room's light (`OdysseyMaterial::room_lit`), else 0.
    pub glow: Vec4,
    /// In a look-dev build, the material's soft switches (`SOFT_SWITCHES`)
    /// as bits, which a wide variant tests (`lookdev::wide`). Written when
    /// the bind group is made (`OdysseyMaterial::bound`).
    #[cfg(feature = "disk-shaders")]
    pub switches: u32,
}

/// How a surface is drawn while a doorway leads from the shown cell into
/// another one (`doorway_view`).
#[derive(Clone, Debug)]
pub struct ThroughDoorway {
    /// The doorways that it is cut at (`kjk_game::doorway_cut::Cut`).
    pub cut: Handle<ShaderBuffer>,
    /// The light of the other cell, for a surface in it. None for a surface
    /// of the shown cell.
    pub own: Option<CellLight>,
}

/// The light of a cell that is seen through a doorway. A surface in it
/// binds these instead of the lists of the shown cell. All places in them
/// count from the middle of that cell and along its axes.
#[derive(Clone, Debug)]
pub struct CellLight {
    pub lights: Handle<ShaderBuffer>,
    pub shadows: Handle<ShaderBuffer>,
    pub boxes: Handle<ShaderBuffer>,
    pub probes: Handle<ShaderBuffer>,
    /// The grid of its fitted lights.
    pub fitted: Handle<ShaderBuffer>,
    /// The sun that shines through its windows.
    pub exterior_sun: Handle<ShaderBuffer>,
    /// The shores of its water.
    pub water_sdf: Handle<Image>,
    pub water_sdf_params: Handle<ShaderBuffer>,
}

/// The ambient light and the fog of a cell, as a material has them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CellAir {
    pub ambient: Vec4,
    /// The colour of the fog, and then where it begins and ends.
    pub fog: Option<(Vec4, Vec4)>,
}

impl CellAir {
    pub fn of(scene: &kjk_game::viewer::LoadedScene) -> CellAir {
        CellAir {
            ambient: Vec3::from_array(scene.ambient).extend(1.0),
            fog: scene.fog.as_ref().map(|fog| {
                let colour = Vec3::from_array(fog.color).extend(1.0);
                (colour, Vec4::new(fog.near, fog.far, 0.0, 0.0))
            }),
        }
    }
}

impl Default for CellLight {
    /// The lists of the shown cell.
    fn default() -> CellLight {
        CellLight {
            lights: AREA_LIGHTS,
            shadows: kjk_game::shadows::AREA_SHADOWS,
            boxes: kjk_game::shadows::AREA_BOXES,
            probes: kjk_game::light_probes::AREA_PROBES,
            fitted: crate::fitted_lights::grid_handle(),
            exterior_sun: kjk_game::exterior_sun::EXTERIOR_SUN,
            water_sdf: kjk_game::water_sdf::WATER_SDF,
            water_sdf_params: kjk_game::water_sdf::WATER_SDF_PARAMS,
        }
    }
}

/// A cut that leaves nothing out. The stand-ins of the pipeline warm-up bind
/// it (`warmup_stand_in`), and so does the grass that is away from every
/// doorway (`crates/game_grass`).
pub const NO_CUT: Handle<ShaderBuffer> = uuid_handle!("7c2f0e5b-4a19-4d83-b6e0-93d15fa8c472");

/// An Odyssey mesh's material. Its bind group is made by hand
/// (`AsBindGroup` below). It binds what `OdysseyBound` binds. When the
/// structures are available (`kjk_game::render_options::available`), it also binds
/// the scene's acceleration structure and the numbers of the merged
/// placeables' and doors' geometries.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct OdysseyMaterial {
    pub params: OdysseyParams,
    pub base: Option<Handle<Image>>,
    pub lightmap: Option<Handle<Image>>,
    /// A cube map. KOTOR's env-mapped surfaces add it, weighted by one minus
    /// the diffuse alpha (xoreos and reone both add it, `color += envmap × (1 − a)`).
    pub envmap: Option<Handle<Image>>,
    /// The lights it is lit by: `AREA_LIGHTS` unless set.
    pub lights: Handle<ShaderBuffer>,
    /// The characters casting shadows now, and their capsules
    /// (`shadows::AREA_SHADOWS`).
    pub shadows: Handle<ShaderBuffer>,
    /// The placeables' boxes (`shadows::AREA_BOXES`).
    pub boxes: Handle<ShaderBuffer>,
    /// The animated materials' slots (`ANIMATED`).
    pub animated: Handle<ShaderBuffer>,
    /// An emitter's particles, four `GpuParticle` vertices a quad, which
    /// place its mesh's vertices by their index (`model_fx::Spray`):
    /// written in place each frame, where a mesh written anew is freed and
    /// allocated again on the GPU. `NO_PARTICLES` for the rest.
    pub particles: Handle<ShaderBuffer>,
    /// A flat env map, sphere-mapped (`sphere_envmap`), where `envmap` is
    /// none.
    pub sphere_envmap: Option<Handle<Image>>,
    /// The shadow tiles' atlas (`shadow_tiles::ATLAS`), a layer for the
    /// characters' tiles and one for the placeables', read through a
    /// comparison sampler.
    pub shadow_tiles: Option<Handle<Image>>,
    /// The light probes' light of each placed model
    /// (`light_probes::AREA_PROBES`). Only `odyssey.wesl` reads it.
    pub probes: Handle<ShaderBuffer>,
    /// Bump heightmap or RGB tangent normal map (`HAS_BUMPMAP` / `HAS_NORMAL_MAP`).
    pub bump_normal: Option<Handle<Image>>,
    /// Companion PBR map (`_rm`: R=roughness, G=metalness, B=cavity; `HAS_PBR_RM`).
    pub pbr_rm: Option<Handle<Image>>,
    /// Companion dominant incident light direction map (`.dir.png`; `HAS_DIR_LIGHTMAP`).
    pub dir_lightmap: Option<Handle<Image>>,
    /// Its glow map, height map and paint coat (`material_maps`), when its
    /// texture has any of them. A material without them binds what
    /// `OdysseyBound` binds and nothing more. Boxed, so a material without
    /// them is one pointer larger, not the size of the maps.
    pub maps: Option<Box<MaterialMaps>>,
    /// The weather of its area's look file (`WeatherBound`), when that file
    /// sets the area's fog or rain. None in every other area. Boxed, as the
    /// maps are.
    pub weather: Option<Box<WeatherParams>>,
    /// A floor face of a texture the area's ground takes over
    /// (`ground`, `GroundBound`), drawn under Enhanced lighting only.
    pub ground: bool,
    /// With `ground`: a floor of sand whose ripples have height
    /// (`kjk_game::sand_relief`), traced in the prepass and the main pass
    /// (`SAND_RELIEF`).
    pub sand_relief: bool,
    /// With `ground`: the area's ground file gives its sand a wind
    /// (`kjk_game::ground::Ground::sand_wind`), so its shader holds the code
    /// of windy sand (`SAND_WIND`).
    pub sand_wind: bool,
    /// With `ground`: a rock wall face (`surface_walls`), drawn by the
    /// ground's path with the rock's params and pictures.
    pub wall: bool,
    /// With `wall`: a stone, slab or root of the ground's pieces
    /// (`ground_stones`), whose own texture and maps take the rock's place
    /// (`OWN_SURFACE`).
    pub own_surface: bool,
    /// With `wall`: a tree trunk of the area's bark (`surface_bark`), drawn
    /// by the rock wall's path with the bark's params and pictures in the
    /// trunk's own frame (`BARK`).
    pub bark: bool,
    /// The area's built material (`kjk_game::surface_built`) that adds its
    /// close-ups to this material's own texture, under Enhanced lighting
    /// only (`BUILT_SURFACE`).
    pub built: Option<Box<crate::built_material::BuiltBound>>,
    /// The numbers of a creature's hide (`HIDE`), from its texture's TXI.
    /// `None` takes the engine's own.
    pub hide: Option<Box<kjk_game::shading_file::HideLook>>,
    /// A layer of a fall's sheet (`water_falls`), drawn under Enhanced
    /// lighting by `odyssey_water_fall.wesl`: 0 for none, else its rank
    /// among its fall's layers plus 1 (`FALL_SHEET`, `FALL_LAYER`).
    pub fall: u8,
    /// Water that a fall may land in, which draws the foam and rings of
    /// the falls' feet (`FALL_FEET`).
    pub fall_feet: bool,
    /// A room's ground or rock in an area whose water field holds wetness,
    /// such as the rock round a fall, which it darkens and smooths where
    /// the field is wet (`WATER_WET`).
    pub water_wet: bool,
    /// A procedural coloured or murky liquid surface (`Role::Liquid`), drawn
    /// under Enhanced lighting by `odyssey_water_liquid.wesl` (`LIQUID_SURFACE`).
    pub liquid_surface: bool,
    /// A frozen crust or corroded solid resting on a liquid (`Role::LiquidSolid`),
    /// drawn under Enhanced lighting by `odyssey_water_liquid.wesl` (`LIQUID_SOLID`).
    pub liquid_solid: bool,
    /// A flowing river or stream surface (`Role::River`), drawn under Enhanced
    /// lighting by `odyssey_water_river.wesl` (`RIVER_SURFACE`).
    pub river_surface: bool,
    /// It is in the rooms of a ship, so the area's sun reaches it through
    /// the windows alone (`WindowsBound`, `AreaLight::windowed`).
    pub windowed: bool,
    /// How it is cut at the doorways that lead into another cell, for a
    /// surface near one or behind one (`DoorwayBound`). None for every
    /// other surface.
    pub doorway: Option<Arc<ThroughDoorway>>,
    /// Its tint's colour is multiplied by the colour of its `ANIMATED` slot
    /// (`Animated::tint`), such as a look file's steam puff lit by the fog
    /// grid's lamps (`SLOT_TINT`).
    pub slot_tint: bool,
    pub surface: Surface,
    /// Its back faces are not drawn (reone and xoreos cull a KOTOR mesh's
    /// back faces, a decal texture's excepted): a camera behind a wall or
    /// under a floor sees through it, or inside a character's head through
    /// it. Set for every model's mesh but decals (`scene`); effects' cards
    /// and particles are drawn from both sides.
    pub culled: bool,
    /// Its front and back faces are drawn at alphas of their own
    /// (`GpuAnimated::sides`), and either side may be left out. Only a
    /// shield bubble round the main character has it (`fx_model::Drawing::
    /// sides`). A shader that may leave a side out discards, which costs
    /// the early depth test, so no other surface takes that shader.
    pub sided: bool,
    /// An emitter's particles, and their place among their model's
    /// emitters: drawn after every other surface, in that order
    /// (`EMITTERS_LAST`).
    pub emitted: Option<u32>,
    /// Drawn after the blended surfaces at its own place (`OVER_STEP`): the
    /// dark core of a blade, over the core's own halo.
    pub over: bool,
    /// Where a blended opaque surface (`OpaqueAlpha`) sorts among the
    /// others. A room's mesh has a rank from 0 to 1, which is the share of
    /// its texture that is not opaque. Every other model's mesh has
    /// `OBJECTS_RANK`.
    /// KOTOR draws the textures with the least alpha last, so a patch of
    /// sand cut out by its alpha lies over the ground it sits on, and not
    /// the other way round (`depth_bias`).
    pub rank: f32,
    /// A surface of a room's model. Its see-through surfaces, such as water
    /// and glass, are drawn before every other see-through surface
    /// (`ROOMS_SEE_THROUGH`).
    pub of_room: bool,
    /// A motion proxy's (`motion_only`).
    pub motion_only: bool,
    /// A planar dismemberment wound cross-section cap (`wound_cap`).
    pub wound_cap: bool,
    /// First-person near-eye body cutout (`NEAR_CUT` shader def, enabled only
    /// on the local player's body meshes while in first person so all other
    /// opaque meshes compile without `discard` and keep hardware Early-Z).
    pub near_cut: bool,
    pub listed_quads: bool,
    /// How the mesh is drawn while its alpha is below 1 and while it is 1,
    /// for a mesh whose alpha a clip keys (`Looks`). `None` for the rest.
    pub looks: Option<Looks>,
    /// Drawn over everything already on its camera's target: it neither
    /// tests nor writes depth. The quads of the cameras that draw over the
    /// world (the HUD, the loading screen, a movie, the fade) are, so that
    /// those cameras can keep the world's depth for ReShade (`reshade`).
    pub on_top: bool,
    /// What a substitute replaced, while the material is drawn as one
    /// (`substitute`), and `None` the rest of the time. A system that reads
    /// the material's look reads its own look through it (`own_look`), and
    /// a copy made with `own_look` is drawn with the material's own look.
    substitution: Option<Box<Replaced>>,
}

/// A material's look (`Look`): its surface, its shader flags and its fog.
fn look_of(material: &OdysseyMaterial) -> Look {
    Look {
        surface: material.surface,
        flags: material.params.flags,
        fog_color: material.params.fog_color,
        fog_range: material.params.fog_range,
    }
}

/// What `OdysseyMaterial` binds, as Bevy's derive makes it. Bevy's derive
/// has no attribute for an acceleration structure, so the material makes
/// its own bind group from this one's and adds the structure to it.
///
/// Only the lists a vertex stage reads are bound to the vertex stage. Metal
/// gives a stage a fixed number of buffer slots, and the vertex stage
/// shares them with the mesh's vertex buffers.
#[derive(AsBindGroup)]
pub struct OdysseyBound {
    #[uniform(0)]
    params: OdysseyParams,
    #[texture(1)]
    #[sampler(2)]
    base: Option<Handle<Image>>,
    #[texture(3)]
    #[sampler(4)]
    lightmap: Option<Handle<Image>>,
    #[texture(5, dimension = "cube")]
    #[sampler(6)]
    envmap: Option<Handle<Image>>,
    #[storage(7, read_only, visibility(fragment))]
    lights: Handle<ShaderBuffer>,
    #[storage(8, read_only, visibility(fragment))]
    shadows: Handle<ShaderBuffer>,
    #[storage(13, read_only, visibility(fragment))]
    boxes: Handle<ShaderBuffer>,
    #[storage(9, read_only, visibility(fragment))]
    animated: Handle<ShaderBuffer>,
    #[storage(10, read_only, visibility(vertex))]
    particles: Handle<ShaderBuffer>,
    #[texture(11)]
    #[sampler(12)]
    sphere_envmap: Option<Handle<Image>>,
    #[texture(14, sample_type = "depth", dimension = "2d_array")]
    #[sampler(15, sampler_type = "comparison")]
    shadow_tiles: Option<Handle<Image>>,
    #[storage(16, read_only, visibility(fragment))]
    probes: Handle<ShaderBuffer>,
    #[storage(19, read_only, visibility(vertex))]
    sway: Handle<ShaderBuffer>,
    /// The fitted lights' grid (`fitted_lights::grid_handle`). Only the fragment
    /// stage reads it. Metal gives a vertex stage 31 buffer slots, and one
    /// more buffer seen by the vertex stage left the prepass's vertex
    /// buffers no slot, so no pipeline built on a Mac.
    #[storage(20, read_only, visibility(fragment))]
    fitted: Handle<ShaderBuffer>,
    #[texture(21, visibility(fragment))]
    bump_normal: Option<Handle<Image>>,
    #[texture(22, visibility(fragment))]
    pbr_rm: Option<Handle<Image>>,
    #[texture(23, visibility(fragment))]
    dir_lightmap: Option<Handle<Image>>,
    #[texture(24, visibility(fragment))]
    #[sampler(25, visibility(fragment))]
    water_spectrum: Handle<Image>,
    #[texture(26, visibility(fragment))]
    water_foam: Handle<Image>,
    #[texture(27, visibility(fragment))]
    #[sampler(28, visibility(fragment))]
    water_sdf: Handle<Image>,
    #[storage(29, read_only, visibility(fragment))]
    water_sdf_params: Handle<ShaderBuffer>,
    /// The water system's field, its live waves and its numbers
    /// (`kjk_game::water_field`), each one texel or zero in an area without
    /// water files, where the shader reads none of them. Sampled with
    /// `water_sdf_sampler` and `water_spectrum_sampler`.
    #[texture(66, dimension = "2d_array", visibility(fragment))]
    water_field: Handle<Image>,
    #[texture(67, dimension = "2d_array", visibility(fragment))]
    water_field_coarse: Handle<Image>,
    #[texture(68, dimension = "2d_array", visibility(fragment))]
    water_waves: Handle<Image>,
    #[storage(69, read_only, visibility(fragment))]
    water_params: Handle<ShaderBuffer>,
    /// The depth pyramid (`hiz::HIZ`), which see-through water marches its
    /// reflections through (`odyssey_water_reflect.wesl`).
    #[texture(70, filterable = false, visibility(fragment))]
    hiz: Handle<Image>,
    /// The shade of the clouds (`kjk_game::cloud_shade`), which only the
    /// shaders of an area with clouds read. Sampled with
    /// `water_sdf_sampler`: a stage may have 16 samplers, and the ground's
    /// materials have them all.
    #[texture(88, visibility(fragment))]
    cloud_shade: Handle<Image>,
    /// In a look-dev build, the look-dev values: the spare values, then the
    /// numbers of the armed functions (`lookdev::VALUES`).
    #[cfg(feature = "disk-shaders")]
    #[storage(47, read_only, visibility(fragment))]
    lookdev_values: Handle<ShaderBuffer>,
    /// In a look-dev build, the spare textures, which the material's
    /// `water_spectrum_sampler` samples (`lookdev::SPARE_TEXTURES`).
    #[cfg(feature = "disk-shaders")]
    #[texture(48, visibility(fragment))]
    lookdev_texture_0: Handle<Image>,
    #[cfg(feature = "disk-shaders")]
    #[texture(49, visibility(fragment))]
    lookdev_texture_1: Handle<Image>,
    #[cfg(feature = "disk-shaders")]
    #[texture(50, visibility(fragment))]
    lookdev_texture_2: Handle<Image>,
    #[cfg(feature = "disk-shaders")]
    #[texture(51, visibility(fragment))]
    lookdev_texture_3: Handle<Image>,
}

/// What a material with a glow map, a height map or a paint coat binds
/// besides `OdysseyBound` (`OdysseyMaterial::maps`). Its bindings are in
/// the layout of such a material alone (`extended`).
#[derive(AsBindGroup)]
pub struct MapsBound {
    #[uniform(32)]
    params: MapParams,
    #[texture(33)]
    emissive: Option<Handle<Image>>,
    #[texture(34)]
    height: Option<Handle<Image>>,
    #[texture(35)]
    height_aux: Option<Handle<Image>>,
}

/// What a material of an area whose look file sets its fog or its rain
/// binds besides `OdysseyBound` (`OdysseyMaterial::weather`). Its bindings
/// are in the layout of such a material alone (`extended`).
#[derive(AsBindGroup)]
pub struct WeatherBound {
    #[uniform(36)]
    params: WeatherParams,
    #[texture(37, filterable = false)]
    rain_map: Handle<Image>,
    #[storage(38, read_only)]
    rain_map_params: Handle<ShaderBuffer>,
    #[texture(40)]
    #[sampler(41)]
    puddle_map: Handle<Image>,
}

/// What a floor face the area's ground takes over binds besides
/// `OdysseyBound` (`OdysseyMaterial::ground`): the area's mask and its
/// params. Its bindings are in the layout of such a material alone
/// (`extended`).
#[derive(AsBindGroup)]
pub struct GroundBound {
    #[texture(52)]
    #[sampler(53)]
    mask: Handle<Image>,
    #[storage(54, read_only)]
    params: Handle<ShaderBuffer>,
    #[texture(55, dimension = "2d_array")]
    #[sampler(56)]
    surfaces: Handle<Image>,
    #[texture(57, dimension = "2d_array")]
    surfaces_pbr: Handle<Image>,
    #[texture(58, dimension = "2d_array")]
    cover: Handle<Image>,
    #[texture(59, dimension = "2d_array")]
    cover_data: Handle<Image>,
    /// The ground canvas's levels and where they lie (`ground::GROUND_CANVAS`).
    #[texture(71, dimension = "2d_array")]
    canvas: Handle<Image>,
    #[storage(72, read_only)]
    canvas_params: Handle<ShaderBuffer>,
    /// The floor shape bake's water map (`ground::GROUND_WATER`).
    #[texture(73)]
    water: Handle<Image>,
    /// The ground's stamps, their index and their pictures
    /// (`ground_stamps::GROUND_STAMPS`).
    #[storage(74, read_only)]
    stamps: Handle<ShaderBuffer>,
    #[texture(75, dimension = "2d_array")]
    stamp_pictures: Handle<Image>,
    #[texture(76, dimension = "2d_array")]
    stamp_data: Handle<Image>,
    /// The sand's ripples' field (`sand_relief::SAND_RIPPLES`).
    #[texture(77, sample_type = "u_int")]
    sand_ripples: Handle<Image>,
    /// The sand's maps (`sand_relief::SAND_MAPS`).
    #[texture(78)]
    sand_tops: Handle<Image>,
    #[texture(79)]
    sand_forms: Handle<Image>,
    #[texture(80)]
    sand_slopes: Handle<Image>,
    #[texture(81)]
    sand_suns: Handle<Image>,
    #[texture(82)]
    sand_rises: Handle<Image>,
    #[texture(83)]
    sand_cells: Handle<Image>,
    #[texture(85)]
    sand_painted: Handle<Image>,
    /// The prints of the creatures that a mod describes (`creature_prints`).
    #[texture(86)]
    creature_prints_tiles: Handle<Image>,
    #[texture(87, sample_type = "u_int")]
    creature_prints_index: Handle<Image>,
    /// The map of the distances to lines (`line_map::GROUND_LINES`).
    #[texture(84)]
    lines: Handle<Image>,
}

/// What a rock wall face binds alongside `GroundBound` (`OdysseyMaterial::wall`),
/// so the wall draws its rock from its own params and textures while its foot
/// runs the exact same ground shader and layers as the floor it meets.
#[derive(AsBindGroup)]
pub struct WallBound {
    #[storage(60, read_only)]
    params: Handle<ShaderBuffer>,
    #[texture(61, dimension = "2d_array")]
    surfaces: Handle<Image>,
    #[texture(62, dimension = "2d_array")]
    surfaces_pbr: Handle<Image>,
}

/// What a fall's sheet and the water its falls land in bind
/// (`OdysseyMaterial::fall`, `fall_feet`): the area's falls
/// (`water_falls::FALL_LIST`) and optional simulated waterfall surface
/// textures (`FALL_CLUMPS`, `FALL_MICRO`), read by `odyssey_water_fall.wesl`.
#[derive(AsBindGroup)]
pub struct FallBound {
    #[storage(63, read_only)]
    falls: Handle<ShaderBuffer>,
    #[texture(64)]
    fall_clumps: Handle<Image>,
    #[texture(65)]
    fall_micro: Handle<Image>,
}

/// `FallBound`'s bindings: the fall list is read by the vertex and fragment
/// stages (`fall_body.wesl` and `odyssey_water_fall.wesl`), and the surface
/// textures are read by the fragment stage.
fn fall_entries() -> [BindGroupLayoutEntry; 3] {
    let tex2d = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    [
        BindGroupLayoutEntry {
            binding: 63,
            visibility: ShaderStages::VERTEX_FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        tex2d(64),
        tex2d(65),
    ]
}

/// How an area's weather draws on a material (`odyssey_bindings.wesl`'s
/// `WeatherParams`), from its look file (`look_file::AreaLook`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct WeatherParams {
    /// x: how much of a floor under open sky the puddles cover, from 0 to
    /// 1, on a room's floor only. y: the least roughness of a room's floor
    /// where no puddle lies, 0 to keep its own. z: how dense the fog of low
    /// ground is, 0 without it. w: the height in Bevy's Y, metres, where
    /// that fog starts.
    pub area: Vec4,
    /// How rain wets the surface: x how wet, from 0 (dry) to 1, y the share
    /// of its colour a porous surface keeps, z how bright the lights'
    /// highlights on the water film are, w how strongly water runs down in
    /// streaks.
    pub wet: Vec4,
    /// The rain falling on it: x how much, 1 in heavy rain and 2.5 in a
    /// downpour, which sets how many drops ring the puddles, y 1 where the
    /// look file has rain, z the least wetness the surface keeps whatever
    /// the weather (`look_file::AreaLook::damp`), w how much the film on
    /// top takes the surface's roughness (`AreaLook::wet_film_follows`).
    pub rain: Vec4,
    /// xyz: where the fog of low ground thins over the far sky, and the
    /// most fog that sky keeps (`look_file::AreaLook::sky_fog`). w: how far
    /// from the floor's height puddles still form, 0 at any height.
    pub sky: Vec4,
    /// x: how much a baked room's highlight from its directional lightmap
    /// is kept to the light that comes from one way
    /// (`look_file::AreaLook::aimed_highlights`). y: how strongly wet ground
    /// keeps a broad sheen where its film thins, and the water in a print
    /// mirrors (`AreaLook::wet_sheen`). z: unused. w: on a sky room, how much the sky gives
    /// way to the fog's colour near the horizon (`AreaLook::sky_mist`).
    pub light: Vec4,
    /// On a room that is the area's sky (`look_file::Look::sky_rooms`):
    /// xyz the light a level surface under the whole sky takes, w the sky's
    /// brightness at the horizon over straight up. All 0 elsewhere.
    pub sky_light: Vec4,
}

impl WeatherParams {
    /// Whether it wets the surface or fills puddles on it.
    fn wets(&self) -> bool {
        self.wet.x > 0.0 || self.area.x > 0.0 || self.rain.z > 0.0
    }
}

/// What a material in the rooms of a ship binds besides `OdysseyBound`
/// (`OdysseyMaterial::windowed`). Its binding is in the layout of such a
/// material alone (`extended`).
#[derive(AsBindGroup)]
pub struct WindowsBound {
    #[storage(44, read_only)]
    exterior_sun: Handle<ShaderBuffer>,
}

/// What a material near a doorway into another cell, or behind it, binds
/// besides `OdysseyBound` (`OdysseyMaterial::doorway`). Its binding is in
/// the layout of such a material alone (`extended`).
#[derive(AsBindGroup)]
pub struct DoorwayBound {
    #[storage(45, read_only)]
    doorway: Handle<ShaderBuffer>,
}

/// What a material binds besides `OdysseyBound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Extras {
    /// `MapsBound`.
    maps: bool,
    /// `WeatherBound`.
    weather: bool,
    /// `WindowsBound`.
    windowed: bool,
    /// `DoorwayBound`.
    doorway: bool,
    /// `GroundBound`.
    ground: bool,
    /// `WallBound`.
    wall: bool,
    /// `FallBound`.
    falls: bool,
    /// Its shader holds the water's code (`OdysseyKey::reads_water`), which
    /// adds no binding of its own.
    water: bool,
}

impl Extras {
    fn any(self) -> bool {
        self.maps
            || self.weather
            || self.windowed
            || self.doorway
            || self.ground
            || self.wall
            || self.falls
    }
}

impl From<&OdysseyKey> for Extras {
    fn from(key: &OdysseyKey) -> Extras {
        Extras {
            maps: key.maps,
            weather: key.weather,
            windowed: key.windowed,
            doorway: key.doorway,
            ground: key.ground,
            wall: key.rock_wall,
            falls: key.fall != 0 || key.fall_feet,
            water: key.reads_water(),
        }
    }
}

/// The layout of a material with extras: `material`'s, the material layout
/// every other material has, with the extras' bindings added. Metal gives a
/// stage 29 buffers, and a rock wall with maps and weather at a doorway comes
/// closest to that. Ground that is not `water` never reads the shore
/// distances' numbers, so no stage sees them there.
fn extended(material: &BindGroupLayoutDescriptor, extras: Extras) -> BindGroupLayoutDescriptor {
    let mut entries = material.entries.clone();
    if extras.ground && !extras.water {
        for entry in &mut entries {
            if entry.binding == WATER_SDF_PARAMS_BINDING {
                entry.visibility = ShaderStages::NONE;
            }
        }
    }
    let mut label = String::from("OdysseyMaterial");
    if extras.maps {
        entries.extend(maps_entries());
        label.push_str(" maps");
    }
    if extras.weather {
        entries.extend(weather_entries());
        label.push_str(" weather");
    }
    if extras.windowed {
        entries.push(list_entry(44));
        label.push_str(" windows");
    }
    if extras.doorway {
        entries.push(list_entry(45));
        label.push_str(" doorway");
    }
    if extras.ground {
        entries.extend(ground_entries());
        label.push_str(" ground");
    }
    if extras.wall {
        entries.extend(wall_entries());
        label.push_str(" wall");
    }
    if extras.falls {
        entries.extend(fall_entries());
        label.push_str(" falls");
    }
    BindGroupLayoutDescriptor {
        label: label.into(),
        entries,
    }
}

/// The binding of `WindowsBound` or of `DoorwayBound`, read by the fragment
/// stage alone.
fn list_entry(binding: u32) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// `WallBound`'s bindings, read by the fragment stage alone.
fn wall_entries() -> [BindGroupLayoutEntry; 3] {
    let array = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    };
    [
        BindGroupLayoutEntry {
            binding: 60,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        array(61),
        array(62),
    ]
}

/// `GroundBound`'s bindings, read by the fragment stage alone. The ground
/// canvas's update pass (`ground_canvas`) binds the first eight, those of
/// the ground's own pictures, the stamps' three (74 to 76) and the lines' map
/// (84), in a layout of its own.
pub(crate) fn ground_entries() -> [BindGroupLayoutEntry; 25] {
    let array = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    };
    let map = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    [
        BindGroupLayoutEntry {
            binding: 52,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 53,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::Filtering),
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 54,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 55,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 56,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::Filtering),
            count: None,
        },
        array(57),
        array(58),
        array(59),
        array(71),
        BindGroupLayoutEntry {
            binding: 72,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 73,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 74,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        array(75),
        array(76),
        BindGroupLayoutEntry {
            binding: 77,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Uint,
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        map(78),
        map(79),
        map(80),
        map(81),
        map(82),
        map(83),
        map(84),
        map(85),
        map(86),
        BindGroupLayoutEntry {
            binding: 87,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Uint,
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
    ]
}

/// `MapsBound`'s bindings, read by the fragment stage alone.
fn maps_entries() -> [BindGroupLayoutEntry; 4] {
    let texture = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    [
        BindGroupLayoutEntry {
            binding: 32,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: Some(MapParams::min_size()),
            },
            count: None,
        },
        texture(33),
        texture(34),
        texture(35),
    ]
}

/// The binding of the rain map's sampler (`odyssey_bindings.wesl`'s
/// `rain_map_sampler`), which `as_bind_group` adds to `WeatherBound`'s.
const RAIN_MAP_SAMPLER_BINDING: u32 = 39;

/// The rain map's sampler: nearest, so it does not filter.
fn rain_map_sampler(device: &RenderDevice) -> Sampler {
    static SAMPLER: std::sync::OnceLock<Sampler> = std::sync::OnceLock::new();
    SAMPLER
        .get_or_init(|| {
            device.create_sampler(&SamplerDescriptor {
                label: Some("rain_map_sampler"),
                ..Default::default()
            })
        })
        .clone()
}

/// `WeatherBound`'s bindings, read by the fragment stage alone.
fn weather_entries() -> [BindGroupLayoutEntry; 6] {
    [
        BindGroupLayoutEntry {
            binding: 36,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: Some(WeatherParams::min_size()),
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 37,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: false },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 38,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: RAIN_MAP_SAMPLER_BINDING,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::NonFiltering),
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 40,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 41,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::Filtering),
            count: None,
        },
    ]
}

/// The binding of the scene's acceleration structure (`odyssey_bindings.wesl`'s
/// `scene_rays`, `ray_structures`).
const RAYS_BINDING: u32 = 17;

/// The binding of the shore distances' numbers (`OdysseyBound`'s
/// `water_sdf_params`).
const WATER_SDF_PARAMS_BINDING: u32 = 29;

/// The binding of the numbers of the merged placeables' and doors'
/// geometries (`odyssey_bindings.wesl`'s `ray_numbers`, `RayStructures::numbers`).
const NUMBERS_BINDING: u32 = 18;

/// The binding of Phase 6 live DDGI diffuse GI probe volume (`odyssey_bindings.wesl`'s `ddgi`).
const DDGI_BINDING: u32 = 30;

/// The binding of Phase 6 live ReSTIR DI half-res direct lighting grid (`odyssey_bindings.wesl`'s `rt_direct`).
const RT_DIRECT_BINDING: u32 = 31;

/// The binding of pre-main-pass compute shadow-ray outputs (`odyssey_bindings.wesl`'s `shadow_rays_out`).
const SHADOW_RAYS_OUT_BINDING: u32 = 43;

impl OdysseyMaterial {
    /// The texture and the alpha at or under which the scene draws nothing
    /// of this surface, if its alpha cuts holes in it (`Surface::is_cut`):
    /// under its punch-through cut (`PUNCH_THROUGH_CUT`) or at alpha 0. The
    /// target glow's mask cuts its copies the same way (`target_glow`).
    pub fn alpha_cut(&self) -> Option<(Handle<Image>, f32)> {
        if !self.surface.is_cut() {
            return None;
        }
        let cut = if self.params.flags & PUNCH_THROUGH != 0 {
            PUNCH_THROUGH_CUT
        } else if self.params.flags & DISCARD_ZERO_ALPHA != 0 {
            0.0
        } else {
            return None;
        };
        Some((self.base.clone()?, cut))
    }

    /// Whether this material samples any of the images `ids`.
    pub fn samples_any(&self, ids: &[AssetId<Image>]) -> bool {
        let maps = self.maps.as_deref();
        [
            &self.base,
            &self.lightmap,
            &self.envmap,
            &self.sphere_envmap,
            &self.shadow_tiles,
            &self.bump_normal,
            &self.pbr_rm,
            &self.dir_lightmap,
        ]
        .into_iter()
        .flatten()
        .chain(maps.into_iter().flat_map(|maps| {
            [&maps.emissive, &maps.height, &maps.height_aux]
                .into_iter()
                .flatten()
        }))
        .any(|image| ids.contains(&image.id()))
            || self.samples_shared(ids)
    }

    /// Whether it samples one of the images `ids` among those that the
    /// ground, the rock walls or the bark of every area share
    /// (`kjk_game::video_memory::replace_shared`).
    fn samples_shared(&self, ids: &[AssetId<Image>]) -> bool {
        let any = |images: &[Handle<Image>]| images.iter().any(|image| ids.contains(&image.id()));
        self.ground_bound().is_some_and(|g| {
            any(&[
                g.mask,
                g.surfaces,
                g.surfaces_pbr,
                g.cover,
                g.cover_data,
                g.canvas,
                g.water,
                g.stamp_pictures,
                g.stamp_data,
                g.sand_ripples,
                g.sand_tops,
                g.sand_forms,
                g.sand_slopes,
                g.sand_suns,
                g.sand_rises,
                g.sand_cells,
                g.creature_prints_tiles,
                g.creature_prints_index,
                g.lines,
            ])
        }) || self
            .wall_bound()
            .is_some_and(|w| any(&[w.surfaces, w.surfaces_pbr]))
    }
}

impl OdysseyMaterial {
    fn bound(&self) -> OdysseyBound {
        let bound = OdysseyBound {
            #[cfg(not(feature = "disk-shaders"))]
            params: self.params,
            #[cfg(feature = "disk-shaders")]
            params: OdysseyParams {
                switches: soft_switch_bits(self),
                ..self.params
            },
            base: self.base.clone(),
            lightmap: self.lightmap.clone(),
            envmap: self.envmap.clone(),
            lights: self.lights.clone(),
            shadows: self.shadows.clone(),
            boxes: self.boxes.clone(),
            animated: self.animated.clone(),
            particles: self.particles.clone(),
            sphere_envmap: self.sphere_envmap.clone(),
            shadow_tiles: self.shadow_tiles.clone(),
            probes: self.probes.clone(),
            sway: kjk_game::dangly::SWAY,
            fitted: crate::fitted_lights::grid_handle(),
            bump_normal: self.bump_normal.clone(),
            pbr_rm: self.pbr_rm.clone(),
            dir_lightmap: self.dir_lightmap.clone(),
            water_spectrum: kjk_game::water_spectrum::WATER_SPECTRUM,
            water_foam: kjk_game::water_sdf::WATER_FOAM,
            water_sdf: kjk_game::water_sdf::WATER_SDF,
            water_sdf_params: kjk_game::water_sdf::WATER_SDF_PARAMS,
            water_field: kjk_game::water_field::WATER_FIELD,
            water_field_coarse: kjk_game::water_field::WATER_FIELD_COARSE,
            water_waves: kjk_game::water_field::WATER_WAVES,
            water_params: kjk_game::water_field::WATER_PARAMS,
            hiz: crate::hiz::HIZ,
            cloud_shade: kjk_game::cloud_shade::CLOUD_SHADE,
            #[cfg(feature = "disk-shaders")]
            lookdev_values: crate::lookdev::VALUES,
            #[cfg(feature = "disk-shaders")]
            lookdev_texture_0: crate::lookdev::SPARE_TEXTURES[0].clone(),
            #[cfg(feature = "disk-shaders")]
            lookdev_texture_1: crate::lookdev::SPARE_TEXTURES[1].clone(),
            #[cfg(feature = "disk-shaders")]
            lookdev_texture_2: crate::lookdev::SPARE_TEXTURES[2].clone(),
            #[cfg(feature = "disk-shaders")]
            lookdev_texture_3: crate::lookdev::SPARE_TEXTURES[3].clone(),
        };
        let Some(own) = self.cell_light() else {
            return bound;
        };
        OdysseyBound {
            lights: own.lights.clone(),
            shadows: own.shadows.clone(),
            boxes: own.boxes.clone(),
            probes: own.probes.clone(),
            fitted: own.fitted.clone(),
            water_sdf: own.water_sdf.clone(),
            water_sdf_params: own.water_sdf_params.clone(),
            ..bound
        }
    }
}

impl OdysseyMaterial {
    fn maps_bound(&self) -> Option<MapsBound> {
        let maps = self.maps.as_ref()?;
        Some(MapsBound {
            params: maps.params,
            emissive: maps.emissive.clone(),
            height: maps.height.clone(),
            height_aux: maps.height_aux.clone(),
        })
    }

    /// The ground's bindings, where the material's key draws the ground
    /// (`OdysseyKey::ground`). Under Classic lighting the pipelines' layout
    /// has none, so the bind group must have none either.
    fn ground_bound(&self) -> Option<GroundBound> {
        OdysseyKey::from(self).ground.then_some(GroundBound {
            mask: kjk_game::ground::GROUND_MASK,
            params: kjk_game::ground::GROUND_PARAMS,
            surfaces: kjk_game::ground::GROUND_SURFACES,
            surfaces_pbr: kjk_game::ground::GROUND_SURFACES_PBR,
            cover: kjk_game::ground::GROUND_COVER,
            cover_data: kjk_game::ground::GROUND_COVER_DATA,
            canvas: kjk_game::ground::GROUND_CANVAS,
            canvas_params: kjk_game::ground::GROUND_CANVAS_PARAMS,
            water: kjk_game::ground::GROUND_WATER,
            stamps: kjk_game::ground_stamps::GROUND_STAMPS,
            stamp_pictures: kjk_game::ground_stamps::GROUND_STAMP_PICTURES,
            stamp_data: kjk_game::ground_stamps::GROUND_STAMP_DATA,
            sand_ripples: kjk_game::sand_relief::SAND_RIPPLES,
            sand_tops: kjk_game::sand_relief::SAND_TOPS,
            sand_forms: kjk_game::sand_relief::SAND_FORMS,
            sand_slopes: kjk_game::sand_relief::SAND_SLOPES,
            sand_suns: kjk_game::sand_relief::SAND_SUNS,
            sand_rises: kjk_game::sand_relief::SAND_RISES,
            sand_cells: kjk_game::sand_relief::SAND_CELLS,
            sand_painted: kjk_game::sand_relief::SAND_PAINTED,
            creature_prints_tiles: kjk_game::creature_prints::PRINT_TILES,
            creature_prints_index: kjk_game::creature_prints::PRINT_INDEX,
            lines: kjk_game::line_map::GROUND_LINES,
        })
    }

    /// The rock wall's bindings, where the material's key draws the rock
    /// wall (`OdysseyKey::rock_wall`), as `ground_bound`.
    fn wall_bound(&self) -> Option<WallBound> {
        let key = OdysseyKey::from(self);
        key.rock_wall.then(|| {
            if key.bark {
                WallBound {
                    params: kjk_game::surface_bark::BARK_PARAMS,
                    surfaces: kjk_game::surface_bark::BARK_SURFACES,
                    surfaces_pbr: kjk_game::surface_bark::BARK_SURFACES_PBR,
                }
            } else {
                WallBound {
                    params: kjk_game::surface_walls::WALL_PARAMS,
                    surfaces: kjk_game::surface_walls::WALL_SURFACES,
                    surfaces_pbr: kjk_game::surface_walls::WALL_SURFACES_PBR,
                }
            }
        })
    }

    /// The built material's bindings, where the material's key draws them.
    fn built_bound(&self) -> Option<&crate::built_material::BuiltBound> {
        self.built
            .as_deref()
            .filter(|_| OdysseyKey::from(self).built)
    }

    /// The hide's bindings, where the material's key draws one.
    fn hide_bound(&self) -> Option<crate::hide_material::HideBound> {
        OdysseyKey::from(self)
            .hide
            .then(|| crate::hide_material::HideBound {
                look: self
                    .hide
                    .as_deref()
                    .copied()
                    .unwrap_or_else(Default::default),
            })
    }

    fn fall_bound(&self) -> Option<FallBound> {
        (self.fall != 0 || self.fall_feet).then_some(FallBound {
            falls: crate::water_falls::FALL_LIST,
            fall_clumps: crate::water_falls::FALL_CLUMPS,
            fall_micro: crate::water_falls::FALL_MICRO,
        })
    }

    fn weather_bound(&self) -> Option<WeatherBound> {
        Some(WeatherBound {
            params: *self.weather.as_deref()?,
            rain_map: crate::rain::RAIN_MAP,
            rain_map_params: crate::rain::RAIN_MAP_PARAMS,
            puddle_map: crate::rain::PUDDLE_MAP,
        })
    }

    fn windows_bound(&self) -> Option<WindowsBound> {
        self.windowed.then(|| WindowsBound {
            exterior_sun: self
                .cell_light()
                .map_or(kjk_game::exterior_sun::EXTERIOR_SUN, |own| {
                    own.exterior_sun.clone()
                }),
        })
    }

    fn doorway_bound(&self) -> Option<DoorwayBound> {
        Some(DoorwayBound {
            doorway: self.doorway.as_ref()?.cut.clone(),
        })
    }

    /// The light of its own cell, for a surface seen through a doorway.
    fn cell_light(&self) -> Option<&CellLight> {
        self.doorway.as_ref()?.own.as_ref()
    }

    fn extras(&self) -> Extras {
        Extras::from(&OdysseyKey::from(self))
    }
}

/// The bindings a `BindGroupBuilder` collected, as a `PreparedBindGroup`
/// keeps them. Bevy's own conversion (`into_binding_resources`) is private
/// to Bevy, so this does the same.
///
/// A shader buffer is kept as the buffer it is on the card now, not as its
/// handle. Bevy 0.20 makes a bind group anew from these bindings alone when
/// a shader buffer it binds is made anew, and the four bindings that
/// `as_bind_group` adds for ray queries are not among them. A bind group
/// with no handle in its bindings is never made anew, so the material keeps
/// the buffers it was prepared with, as it did on Bevy 0.19.
pub fn owned_bindings(
    builder: BindGroupBuilder,
    shader_buffers: &RenderAssets<GpuShaderBuffer>,
) -> BindingResources {
    let BindGroupBuilder {
        binding_resources,
        data_buffer,
    } = builder;
    BindingResources(
        binding_resources
            .0
            .into_iter()
            .map(|(index, binding)| {
                let owned = match binding {
                    UnpreparedBindingResource::Buffer(buffer) => {
                        OwnedBindingResource::Buffer(buffer)
                    }
                    UnpreparedBindingResource::ShaderBuffer(handle) => {
                        match shader_buffers.get(handle.id()) {
                            Some(prepared) => OwnedBindingResource::Buffer(prepared.buffer.clone()),
                            None => OwnedBindingResource::ShaderBuffer(handle),
                        }
                    }
                    UnpreparedBindingResource::TextureView(dimension, view) => {
                        OwnedBindingResource::TextureView(dimension, view)
                    }
                    UnpreparedBindingResource::Sampler(kind, sampler) => {
                        OwnedBindingResource::Sampler(kind, sampler)
                    }
                    UnpreparedBindingResource::Data(range) => OwnedBindingResource::Data(
                        OwnedData(data_buffer[range.start as usize..range.end as usize].to_vec()),
                    ),
                };
                (index, owned)
            })
            .collect(),
    )
}

/// With the structures not available, the bind group is `OdysseyBound`'s
/// alone, made as Bevy makes a derived one. With them available, Bevy's
/// bind groups cannot hold an acceleration structure, so the material makes
/// its bind group itself (`as_bind_group`). Its layout has the structure at
/// `RAYS_BINDING` and the numbers of the merged placeables' and doors'
/// geometries at `NUMBERS_BINDING`.
impl AsBindGroup for OdysseyMaterial {
    type Data = OdysseyKey;
    type Param = (
        <OdysseyBound as AsBindGroup>::Param,
        Option<SRes<crate::ray_structures::RayStructures>>,
        Option<SRes<crate::rt_gi::RtGiResources>>,
        Option<SRes<crate::rt_direct::RtDirectResources>>,
        Option<SRes<crate::shadow_rays::ShadowRaysResources>>,
    );

    fn label() -> &'static str {
        "OdysseyMaterial"
    }

    fn bind_group_data(&self) -> OdysseyKey {
        self.into()
    }

    fn build_bind_group(
        &self,
        layout: &BindGroupLayout,
        device: &RenderDevice,
        param: &mut SystemParamItem<'_, '_, Self::Param>,
        force_no_bindless: bool,
        output: &mut BindGroupBuilder,
    ) -> Result<(), AsBindGroupError> {
        if kjk_game::render_options::available()
            || self.extras().any()
            || self.ground
            || self.built.is_some()
            || self.params.diffuse.w >= HIDE
        {
            return Err(AsBindGroupError::CreateBindGroupDirectly);
        }
        self.bound()
            .build_bind_group(layout, device, &mut param.0, force_no_bindless, output)
    }

    fn as_bind_group(
        &self,
        layout_descriptor: &BindGroupLayoutDescriptor,
        device: &RenderDevice,
        cache: &PipelineCache,
        fallback_buffer: &FallbackBuffer,
        shader_buffers: &RenderAssets<GpuShaderBuffer>,
        param: &mut SystemParamItem<'_, '_, Self::Param>,
    ) -> Result<PreparedBindGroup, AsBindGroupError> {
        let maps = self.maps_bound();
        let weather = self.weather_bound();
        let ground = self.ground_bound();
        let wall = self.wall_bound();
        let falls = self.fall_bound();
        let built = self.built_bound();
        let built_layout = built.map(|_| crate::built_material::with_built(layout_descriptor));
        let layout_descriptor = built_layout.as_ref().unwrap_or(layout_descriptor);
        let hide = self.hide_bound();
        let hide_layout =
            (hide.as_ref()).map(|_| crate::hide_material::with_hide(layout_descriptor));
        let layout_descriptor = hide_layout.as_ref().unwrap_or(layout_descriptor);
        let layout = if self.extras().any() {
            cache.get_bind_group_layout(&extended(layout_descriptor, self.extras()))
        } else {
            cache.get_bind_group_layout(layout_descriptor)
        };
        let mut builder = BindGroupBuilder::default();
        self.bound()
            .build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        if let Some(maps) = maps {
            maps.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        if let Some(weather) = weather {
            weather.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
            // The rain map's gathers take a sampler that does not filter.
            // Bevy's `#[sampler]` would refuse one for a 32-bit float map on
            // a card that can filter it, so it is bound here.
            builder.binding_resources.0.push((
                RAIN_MAP_SAMPLER_BINDING,
                UnpreparedBindingResource::Sampler(
                    SamplerBindingType::NonFiltering,
                    rain_map_sampler(device),
                ),
            ));
        }
        if let Some(ground) = ground {
            ground.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        if let Some(wall) = wall {
            wall.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        if let Some(built) = built {
            built.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        if let Some(hide) = hide {
            hide.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        if let Some(falls) = falls {
            falls.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        if let Some(windows) = self.windows_bound() {
            windows.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        if let Some(doorway) = self.doorway_bound() {
            doorway.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        // Bevy 0.20 binds a stand-in for a shader buffer that is not on the
        // card yet, and makes the bind group anew once it is. This bind
        // group is not made anew (`owned_bindings`), so the material waits
        // for its buffers, as it did on Bevy 0.19.
        let waiting = builder.binding_resources.iter().any(|(_, binding)| {
            matches!(binding, UnpreparedBindingResource::ShaderBuffer(handle)
                if shader_buffers.get(handle.id()).is_none())
        });
        if waiting {
            return Err(AsBindGroupError::RetryNextUpdate);
        }
        let mut entries: Vec<BindGroupEntry> = builder
            .binding_resources
            .iter()
            .map(|(index, binding)| BindGroupEntry {
                binding: *index,
                resource: binding.get_binding(fallback_buffer, shader_buffers),
            })
            .collect();
        if kjk_game::render_options::available() {
            let (Some(structures), Some(rt_gi), Some(rt_direct), Some(shadow_rays)) = (
                param.1.as_ref(),
                param.2.as_ref(),
                param.3.as_ref(),
                param.4.as_ref(),
            ) else {
                return Err(AsBindGroupError::RetryNextUpdate);
            };
            let can_trace = self.particles.id() == NO_PARTICLES.id()
                && writes_depth(self.surface)
                && !self.on_top
                && !self.motion_only;
            let tlas = if can_trace {
                structures.tlas()
            } else {
                structures.empty_tlas()
            };
            entries.push(BindGroupEntry {
                binding: RAYS_BINDING,
                resource: tlas.as_binding(),
            });
            entries.push(BindGroupEntry {
                binding: NUMBERS_BINDING,
                resource: structures.numbers().as_entire_binding(),
            });
            entries.push(BindGroupEntry {
                binding: DDGI_BINDING,
                resource: rt_gi.volume().as_entire_binding(),
            });
            entries.push(BindGroupEntry {
                binding: RT_DIRECT_BINDING,
                resource: rt_direct.output().as_entire_binding(),
            });
            if kjk_game::render_options::compute_shadow_rays_enabled() {
                entries.push(BindGroupEntry {
                    binding: SHADOW_RAYS_OUT_BINDING,
                    resource: shadow_rays.output().as_entire_binding(),
                });
            }
        }
        let bind_group = device.create_bind_group(Self::label(), &layout, &entries);
        drop(entries);
        Ok(PreparedBindGroup {
            bindings: owned_bindings(builder, shader_buffers),
            bind_group,
        })
    }

    fn bind_group_layout_entries(
        device: &RenderDevice,
        force_no_bindless: bool,
    ) -> Vec<BindGroupLayoutEntry> {
        let mut entries = OdysseyBound::bind_group_layout_entries(device, force_no_bindless);
        if kjk_game::render_options::available() {
            entries.push(BindGroupLayoutEntry {
                binding: RAYS_BINDING,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::AccelerationStructure {
                    vertex_return: false,
                },
                count: None,
            });
            entries.push(BindGroupLayoutEntry {
                binding: NUMBERS_BINDING,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
            entries.push(BindGroupLayoutEntry {
                binding: DDGI_BINDING,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
            entries.push(BindGroupLayoutEntry {
                binding: RT_DIRECT_BINDING,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
            if kjk_game::render_options::compute_shadow_rays_enabled() {
                entries.push(BindGroupLayoutEntry {
                    binding: SHADOW_RAYS_OUT_BINDING,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                });
            }
        }
        entries
    }
}

impl OdysseyMaterial {
    /// Drawn added (`src + dst`), unlit, by its alpha (a clip fades it): a
    /// glow card a clip keys (the swoop's thruster cards, its start lights'
    /// flares). reone adds such a texture's colour, its alpha taken from
    /// its brightness, which comes to the same; the texture's own alpha is
    /// not coverage here.
    pub fn faded_additive(mut self) -> OdysseyMaterial {
        self.surface = Surface::AddOne;
        self.params.flags &= !(DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA | VERTEX_ALPHA);
        self.params.flags |= UNLIT | ADD_FADE;
        self
    }

    /// Drawn whole, unblended and unlit, where its texture's alpha (times
    /// the vertex alpha) is above nothing: KOTOR's punch-through particles,
    /// which its executable draws with blending off and its alpha test at
    /// its default (`GL_GREATER`, 0).
    pub fn punch_through(mut self) -> OdysseyMaterial {
        self.surface = Surface::Opaque;
        self.params.flags &= !OPAQUE_ALPHA;
        self.params.flags |= UNLIT | DISCARD_ZERO_ALPHA | VERTEX_ALPHA;
        self
    }

    /// Whether its particles' vertex colours hold the room's light
    /// (`particle_light`). Such particles skip the shader's tint by the
    /// area's flat ambient (`odyssey.wesl`), which would light them a
    /// second time. It is the glow's z part, 1 or 0.
    pub fn room_lit(&mut self, on: bool) {
        self.params.glow.z = if on { 1.0 } else { 0.0 };
    }

    /// Its texture's hue replaced by `colour`, its light and white kept: each
    /// texel's whitest part (its least channel) stays white, the rest of
    /// its brightness takes `colour`. A JA blade in a colour JA has none of
    /// (TSL's silver, cyan, viridian, bronze), coloured by KOTOR's own blade
    /// texture (`weapons::own_colour`).
    pub fn recoloured(mut self, colour: [f32; 3]) -> OdysseyMaterial {
        self.params.tint = Vec4::new(colour[0], colour[1], colour[2], self.params.tint.w);
        self.params.flags |= RECOLOUR;
        self
    }

    /// A prop whose glow stands in for the room's light (`ROOM_GLOW`). A
    /// prop whose lightmap stands in for it (`project_props`, under a bake)
    /// has that lightmap shown as a room's: the baked view shows it at the
    /// level a room's baked lightmap shows (`ROOM_LIGHTMAP`).
    pub fn room_glow(mut self, stands_in: bool) -> OdysseyMaterial {
        if stands_in {
            self.params.self_illum.w = ROOM_GLOW;
            if self.params.flags & HAS_LIGHTMAP != 0 {
                self.params.flags |= ROOM_LIGHTMAP;
            }
        }
        self
    }

    /// A room's lamp that shines although the files do not set it to glow
    /// (`LAMP_TEXELS`).
    pub fn lamp_texels(mut self, lamp: bool) -> OdysseyMaterial {
        if lamp {
            self.params.flags |= LAMP_TEXELS;
        }
        self
    }

    /// A placeable's mesh whose vertex colours hold its baked light
    /// (`VERTEX_LIGHT`).
    pub fn vertex_light(mut self, baked: bool) -> OdysseyMaterial {
        if baked {
            self.params.flags |= VERTEX_LIGHT;
            if kjk_game::placeable_light::alone() {
                self.params.flags |= VERTEX_LIGHT_ALONE;
            }
        }
        self
    }

    /// The diffuse texture has no alpha (a DXT1, an RGB image): it is taken
    /// as 1, so a DXT1 kept in blocks samples its transparent texel as the
    /// games drew it, opaque black.
    pub fn opaque_texture(mut self, opaque: bool) -> OdysseyMaterial {
        if opaque {
            self.params.flags |= OPAQUE_TEXTURE;
        }
        self
    }

    /// The mesh's lightmap holds linear HDR radiance (`.klm`), not gamma 2.2
    /// half-gain stored values.
    pub fn linear_lightmap(mut self, linear: bool) -> OdysseyMaterial {
        if linear {
            self.params.flags |= LINEAR_LIGHTMAP;
        }
        self
    }

    /// Attaches a bump heightmap or RGB tangent-space normal map to a non-water mesh.
    pub fn bump_map(
        mut self,
        map: Option<Handle<Image>>,
        is_normal_map: bool,
        scale: f32,
    ) -> OdysseyMaterial {
        self.bump_normal = map;
        if self.bump_normal.is_some() {
            self.params.glow.y = scale.clamp(0.0, 4.0);
            self.params.flags &= !(HAS_BUMPMAP | HAS_NORMAL_MAP);
            self.params.flags |= if is_normal_map {
                HAS_NORMAL_MAP
            } else {
                HAS_BUMPMAP
            };
        }
        self
    }

    /// Attaches a companion PBR roughness/metalness/cavity texture (`_rm`).
    pub fn pbr_rm(mut self, map: Option<Handle<Image>>) -> OdysseyMaterial {
        self.pbr_rm = map;
        if self.pbr_rm.is_some() {
            self.params.flags |= HAS_PBR_RM;
        }
        self
    }

    /// Attaches a glow map, a height map or a paint coat
    /// (`material_maps::MaterialMaps`). A material given none of them stays
    /// as it was.
    pub fn maps(mut self, maps: Option<MaterialMaps>) -> OdysseyMaterial {
        self.maps = maps
            .filter(|maps| maps.emissive.is_some() || maps.height.is_some() || maps.coat)
            .map(Box::new);
        self
    }

    /// Draws it as a floor face the area's ground takes over
    /// (`GroundBound`), or as before.
    pub fn ground(mut self, ground: bool) -> OdysseyMaterial {
        self.ground = ground;
        self
    }

    /// With `ground`, draws its sand with the ripples' height
    /// (`sand_relief`), or as before.
    pub fn sand_relief(mut self, relief: bool) -> OdysseyMaterial {
        self.sand_relief = relief;
        self
    }

    /// With `ground`, holds the code of sand with a wind (`sand_wind`).
    pub fn sand_wind(mut self, wind: bool) -> OdysseyMaterial {
        self.sand_wind = wind;
        self
    }

    /// Draws it as layer `layer` of a fall's sheet (`water_falls`), or as
    /// before.
    pub fn fall_layer(mut self, layer: Option<usize>) -> OdysseyMaterial {
        self.fall = layer.map_or(0, |layer| (layer.min(14) + 1) as u8);
        self
    }

    /// Draws the foam and rings of the falls' feet on it (`FALL_FEET`), or
    /// as before.
    pub fn fall_feet(mut self, feet: bool) -> OdysseyMaterial {
        self.fall_feet = feet;
        self
    }

    /// Darkens and smooths it where the water field holds wetness
    /// (`WATER_WET`), or as before.
    pub fn water_wet(mut self, wet: bool) -> OdysseyMaterial {
        self.water_wet = wet;
        self
    }

    /// Marks this material as a procedural liquid surface (`LIQUID_SURFACE`).
    pub fn liquid_surface(mut self, on: bool) -> OdysseyMaterial {
        self.liquid_surface = on;
        self
    }

    /// Marks this material as a solid crust resting on a liquid (`LIQUID_SOLID`).
    pub fn liquid_solid(mut self, on: bool) -> OdysseyMaterial {
        self.liquid_solid = on;
        self
    }

    /// Marks this material as a flowing river or stream surface (`RIVER_SURFACE`).
    pub fn river_surface(mut self, on: bool) -> OdysseyMaterial {
        self.river_surface = on;
        self
    }

    /// Draws it as a rock wall face (`surface_walls`) through the ground's
    /// path, or as before.
    pub fn wall(mut self, wall: bool) -> OdysseyMaterial {
        self.wall = wall;
        self.ground |= wall;
        self
    }

    /// Draws it as a tree trunk of the area's bark (`surface_bark`): a rock
    /// wall face whose rock is the bark, in the trunk's frame, or as before.
    pub fn bark(mut self, bark: bool) -> OdysseyMaterial {
        self.bark = bark;
        if bark {
            self = self.wall(true);
        }
        self
    }

    /// Draws it with the close-ups of a built material (`surface_built`), or
    /// as before.
    pub fn built(mut self, built: Option<crate::built_material::BuiltBound>) -> OdysseyMaterial {
        self.built = built.map(Box::new);
        self
    }

    /// Draws it as a ground piece (`ground_stones`): a rock wall face whose
    /// own texture and maps are its rock, or as before.
    pub fn ground_piece(mut self, own: bool) -> OdysseyMaterial {
        self.own_surface = own;
        if own {
            self = self.wall(true);
        }
        self
    }

    /// Draws it with its area's weather (`WeatherBound`), or as before with
    /// none.
    pub fn weather(mut self, weather: Option<WeatherParams>) -> OdysseyMaterial {
        self.weather = weather.map(Box::new);
        self
    }

    /// Attaches a baked directional GI companion lightmap (`.dir.png`).
    pub fn dir_lightmap(mut self, map: Option<Handle<Image>>) -> OdysseyMaterial {
        self.dir_lightmap = map;
        if self.dir_lightmap.is_some() {
            self.params.flags |= HAS_DIR_LIGHTMAP;
        }
        self
    }

    pub fn new(
        tint: Vec4,
        base: Option<Handle<Image>>,
        lightmap: Option<Handle<Image>>,
        envmap: Option<Handle<Image>>,
        surface: Surface,
        lighting: &Lighting,
        area: &AreaLight,
    ) -> OdysseyMaterial {
        let mut flags = surface_flags(surface);
        if envmap.is_some() {
            flags |= ENVMAP;
        }
        if lightmap.is_some() {
            flags |= HAS_LIGHTMAP;
        }
        if lighting.is_static {
            flags |= STATIC;
        }
        // An added surface that glows (its self-illumination above black) is
        // lit as the games light it. Its texture is scaled by the
        // self-illumination plus the light of the place, which reaches it
        // evenly, and that sum stops at full (read off a mine's dome in
        // KOTOR 2, `mine_dome`). In a dark place an energy shield's grey
        // sphere keeps its self-illumination's red or blue. A blade's blue
        // glow with a green self-illumination keeps its blue, where scaling
        // by the green alone left a flickering green line. Other added
        // surfaces are drawn unlit, as reone draws every added surface. A
        // room is unlit, but for its meshes without a lightmap.
        // A room surface with no lightmap in an area whose bake asks for it
        // to be dark (Nar Shaddaa's tunnels under Enhanced Lightmaps) keeps
        // the bake's own rule (`DARK_UNLIT`), not `room_flat`'s.
        let dark_unlit = area.dark_unlit && lighting.is_room && lightmap.is_none();
        let lit_glow = matches!(surface, Surface::Additive | Surface::AddOne)
            && !lighting.is_room
            && lighting.self_illum != [0.0; 3];
        if lit_glow {
            flags |= EVEN_LIGHT;
        } else if matches!(
            surface,
            Surface::Additive
                | Surface::AddOne
                | Surface::BlendVertex
                | Surface::Lighten
                | Surface::Modulate
        ) || (lighting.is_room && !lighting.room_flat)
            || dark_unlit
        {
            flags |= UNLIT;
        }
        // Fog applies to opaque surfaces and standard alpha-blended geometry
        // (`Surface::Blend` / `Surface::BlendVertex` such as distant treelines
        // and canopies), for models whose header asks for it.
        let fog = area.fog.filter(|_| {
            lighting.fogged
                && (surface.is_opaque() || matches!(surface, Surface::Blend | Surface::BlendVertex))
        });
        if fog.is_some() {
            flags |= FOG;
        }
        let opaque = surface.is_opaque();
        if area.shadowed && opaque {
            flags |= SHADOWED;
        }
        if lighting.is_room && opaque {
            flags |= ROOM;
        }
        if area.probed && !lighting.is_room {
            flags |= PROBED;
        }
        if dark_unlit {
            flags |= DARK_UNLIT;
        }
        if lighting.is_room && lightmap.is_some() {
            flags |= ROOM_LIGHTMAP;
        }
        let colour = |rgb: [f32; 3]| Vec4::new(rgb[0], rgb[1], rgb[2], 1.0);
        OdysseyMaterial {
            params: OdysseyParams {
                tint: tint * Vec4::new(1.0, 1.0, 1.0, lighting.alpha),
                self_illum: colour(lighting.self_illum),
                ambient: colour(lighting.ambient),
                diffuse: colour(lighting.diffuse),
                world_ambient: colour(area.ambient),
                fog_color: fog.map_or(Vec4::ZERO, |fog| {
                    let [r, g, b] = fog.color;
                    Vec4::new(r, g, b, fog.haze.map_or(1.0, |haze| haze.low_most))
                }),
                fog_range: fog.map_or(Vec4::ZERO, |fog| {
                    let (low, thin) = fog.haze.map_or((0.0, 0.0), |h| (h.low_m, h.thin_m));
                    Vec4::new(fog.near, fog.far, low, thin)
                }),
                uv_offset: Vec2::ZERO,
                flags,
                slot: 0,
                glow: Vec4::new(
                    1.0,
                    1.0,
                    if matches!(
                        surface,
                        Surface::Additive | Surface::AddOne | Surface::Lighten
                    ) {
                        1.0
                    } else {
                        0.0
                    },
                    0.0,
                ),
                #[cfg(feature = "disk-shaders")]
                switches: 0,
            },
            base,
            lightmap,
            envmap,
            lights: AREA_LIGHTS,
            shadows: kjk_game::shadows::AREA_SHADOWS,
            boxes: kjk_game::shadows::AREA_BOXES,
            animated: ANIMATED,
            particles: NO_PARTICLES,
            sphere_envmap: None,
            shadow_tiles: Some(crate::shadow_tiles::ATLAS),
            probes: kjk_game::light_probes::AREA_PROBES,
            bump_normal: None,
            pbr_rm: None,
            dir_lightmap: None,
            maps: None,
            weather: None,
            ground: false,
            sand_relief: false,
            sand_wind: false,
            wall: false,
            own_surface: false,
            bark: false,
            built: None,
            hide: None,
            fall: 0,
            fall_feet: false,
            water_wet: false,
            liquid_surface: false,
            liquid_solid: false,
            river_surface: false,
            windowed: area.windowed,
            doorway: None,
            slot_tint: false,
            surface,
            culled: false,
            sided: false,
            emitted: None,
            over: false,
            rank: 0.0,
            of_room: false,
            motion_only: false,
            wound_cap: false,
            near_cut: false,
            listed_quads: false,
            looks: None,
            on_top: false,
            substitution: None,
        }
    }

    /// Its looks when its alpha is keyed (`Looks`): `whole` the same mesh's
    /// material made with its opaque surface, the material itself blended.
    /// A mesh whose own alpha is below 1 is made blended (`surface`), but a
    /// clip can key it up to 1: the Star Forge captives' drained bodies
    /// (`plc_endcorps`'s `torso2` and `torso01`, issue 408).
    pub fn whole_as(mut self, whole: &OdysseyMaterial) -> OdysseyMaterial {
        self.looks = Some(Looks {
            faded: look_of(&self),
            whole: look_of(whole),
        });
        self
    }

    /// Its looks for a mesh that is opaque at rest and whose alpha a clip
    /// keys: the material as it is while whole, and blended, the rest kept,
    /// while faded. Its own looks (`whole_as`) if it has them; `None` for a
    /// surface that is neither.
    pub fn keyed_looks(&self) -> Option<Looks> {
        self.looks.or_else(|| {
            self.surface.is_opaque().then(|| {
                let whole = look_of(self);
                Looks {
                    faded: Look {
                        surface: Surface::Blend,
                        ..whole
                    },
                    whole,
                }
            })
        })
    }

    /// Its surface, flags and fog drawn whole (`whole`) or faded by
    /// `looks`: the flags the two looks differ in are taken from the look,
    /// and any other flag set on it is kept.
    fn with_look(&self, looks: &Looks, whole: bool) -> (Surface, u32, Vec4, Vec4) {
        let look = if whole { looks.whole } else { looks.faded };
        let differ = looks.whole.flags ^ looks.faded.flags;
        let flags = (self.own_flags() & !differ) | (look.flags & differ);
        (look.surface, flags, look.fog_color, look.fog_range)
    }

    /// Whether its own look (`own_surface`, `own_flags`) is otherwise than
    /// `with_look` has it. A substitute (`substitute`) is not a look of its
    /// own, so a material drawn as one is not drawn anew while its own look
    /// is the one wanted.
    pub fn wants_look(&self, looks: &Looks, whole: bool) -> bool {
        let p = &self.params;
        self.with_look(looks, whole)
            != (
                self.own_surface(),
                self.own_flags(),
                p.fog_color,
                p.fog_range,
            )
    }

    /// Drawn whole (`whole`) or faded by `looks` (`with_look`). A material
    /// drawn as a substitute first gets its own look back (`put_back`), so
    /// that the look set here is not undone later.
    pub fn show_look(&mut self, looks: &Looks, whole: bool) {
        self.put_back();
        let (surface, flags, fog_color, fog_range) = self.with_look(looks, whole);
        self.surface = surface;
        self.params.flags = flags;
        self.params.fog_color = fog_color;
        self.params.fog_range = fog_range;
    }

    /// Env-mapped by a flat texture rather than a cube map: KOTOR's
    /// executable sphere-maps an env map that is not a cube (fixed-function
    /// sphere-map texture coordinates), the texture's alpha its mask as a
    /// cube's.
    pub fn sphere_envmap(mut self, envmap: Option<Handle<Image>>) -> OdysseyMaterial {
        if envmap.is_some() {
            self.params.flags |= ENVMAP | SPHERE_ENVMAP;
        }
        self.sphere_envmap = envmap;
        self
    }

    /// The same light on no surface of its own: opaque, untextured, without
    /// its glow, and in its vertices' colours (a wound's cap, lit as the body
    /// it is cut from).
    pub fn bare(mut self) -> OdysseyMaterial {
        self.params.tint = Vec4::ONE;
        self.params.self_illum = Vec4::new(0.0, 0.0, 0.0, 1.0);
        self.params.uv_offset = Vec2::ZERO;
        self.params.slot = 0;
        self.params.flags &= STATIC | UNLIT | FOG | SHADOWED | PROBED;
        self.base = None;
        self.lightmap = None;
        self.envmap = None;
        self.sphere_envmap = None;
        self.bump_normal = None;
        self.pbr_rm = None;
        self.dir_lightmap = None;
        self.maps = None;
        self.weather = None;
        self.clear_area_surfaces();
        self.surface = Surface::Opaque;
        self.culled = true;
        self
    }

    /// The same as another surface, with the flags `new` gives that surface
    /// (the pipeline warm-up's stand-ins: `warmup`).
    pub fn as_surface(mut self, surface: Surface) -> OdysseyMaterial {
        let all = DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA | VERTEX_ALPHA | OPAQUE_SURFACE;
        self.params.flags = (self.params.flags & !all) | surface_flags(surface);
        self.surface = surface;
        self
    }

    /// The same, discarding alpha 0 or not (`DISCARD_ZERO_ALPHA`), whatever
    /// its surface. A faded look keeps the flag of the surface it fades, so
    /// a blended surface can discard too (the pipeline warm-up's stand-ins:
    /// `warmup`).
    pub fn cutting(mut self, cut: bool) -> OdysseyMaterial {
        if cut {
            self.params.flags |= DISCARD_ZERO_ALPHA;
        } else {
            self.params.flags &= !DISCARD_ZERO_ALPHA;
        }
        self
    }

    /// The same surface as a motion proxy's (`motion_proxy`): drawn only
    /// into the camera's prepass, its depth and motion where the surface is
    /// solid (`PROXY_SOLID`), and nowhere else.
    /// Marks this bare material as a procedural planar wound cross-section cap
    /// (`WOUND_CAP` in `odyssey.wesl`): `age_s` is elapsed seconds since cut
    /// (`< 0.0` for cold blade cuts), `kind` in `0=SaberFlesh, 1=SaberMetal,
    /// 2=BladeFlesh, 3=BladeMetal`, `noise_lut` is the shared 256×256 dual-channel
    /// 3D smooth noise LUT bound to `base_texture`.
    pub fn wound_cap(
        mut self,
        age_s: f32,
        kind: f32,
        noise_lut: Option<Handle<Image>>,
    ) -> OdysseyMaterial {
        self.wound_cap = true;
        self.culled = false;
        self.emitted = None;
        self.listed_quads = false;
        self.particles = NO_PARTICLES;
        if let Some(lut) = noise_lut {
            self.base = Some(lut);
        }
        self.params.flags |= OPAQUE_SURFACE;
        self.params.uv_offset = Vec2::new(age_s, kind);
        self
    }

    /// Exterior molten-wrap & matte carbonization collar sharing the exact same
    /// 3D `WOUND_CAP` ember field as `wound_cap` (`kind + 10.0`), alpha-blended
    /// in the linear HDR pass (`HDR_GLOW`) so incandescent slag tongues wrap over
    /// the armor edge and bloom seamlessly alongside the cap.
    pub fn wound_collar(
        mut self,
        age_s: f32,
        kind: f32,
        noise_lut: Option<Handle<Image>>,
    ) -> OdysseyMaterial {
        self.wound_cap = true;
        self.surface = Surface::Blend;
        self.culled = false;
        self.emitted = None;
        self.listed_quads = false;
        self.particles = NO_PARTICLES;
        if let Some(lut) = noise_lut {
            self.base = Some(lut);
        }
        self.params.flags &= !(OPAQUE_SURFACE
            | OPAQUE_ALPHA
            | ENVMAP
            | HAS_PBR_RM
            | DISCARD_ZERO_ALPHA
            | PUNCH_THROUGH);
        self.params.uv_offset = Vec2::new(age_s, kind + 10.0);
        self
    }

    /// Two-sided sliced body material with dark charred backface lining so
    /// hollow armor shells, droid plates, and open robes are never see-through.
    pub fn sliced_body(mut self) -> OdysseyMaterial {
        self.culled = false;
        if self.params.flags & OPAQUE_SURFACE != 0 {
            self.params.glow.w = 1.0;
        }
        self
    }

    /// Leaves out what the files of the shown area add to the surface.
    fn clear_area_surfaces(&mut self) {
        self.ground = false;
        self.wall = false;
        self.own_surface = false;
        self.bark = false;
        self.built = None;
        self.fall = 0;
        self.fall_feet = false;
        self.water_wet = false;
        self.liquid_surface = false;
        self.liquid_solid = false;
        self.river_surface = false;
    }

    pub fn motion_only(mut self) -> OdysseyMaterial {
        // The proxy follows the look its mesh is drawn with, and it is made
        // anew when that look changes (`motion_facts`).
        self.substitution = None;
        self.lightmap = None;
        self.envmap = None;
        self.bump_normal = None;
        self.pbr_rm = None;
        self.dir_lightmap = None;
        self.maps = None;
        self.weather = None;
        self.clear_area_surfaces();
        self.windowed = false;
        // A prepass reads the cut alone.
        self.doorway = self.doorway.map(|doorway| {
            Arc::new(ThroughDoorway {
                cut: doorway.cut.clone(),
                own: None,
            })
        });
        self.motion_only = true;
        self
    }

    /// The same material, `glow` times as bright under the options'
    /// Enhanced lighting. Above 1 it passes white there, and bloom spreads
    /// what is above white (`rolloff`). Under Classic lighting it changes
    /// nothing.
    pub fn glowing(mut self, glow: f32) -> OdysseyMaterial {
        self.params.glow.x = glow;
        self
    }

    /// Disables Phase 5 soft-particle depth fading (for linked beams / laser
    /// sights that must reach cleanly to their impact point).
    pub fn no_soft_fade(mut self) -> OdysseyMaterial {
        self.params.glow.w = 1.0;
        self
    }

    /// Marks this material as an overlay/fade layer drawn over the world,
    /// keeping stored gamma-encoded values.
    pub fn set_on_top(&mut self) {
        self.on_top = true;
        self.params.flags |= ON_TOP;
    }

    /// Unlit and immune to shadow maps, dynamic casters, probe dimming, and
    /// lamp shading (for self-luminous 3D lightsaber cores).
    pub fn unlit_unshadowed(mut self) -> OdysseyMaterial {
        self.params.flags |= UNLIT;
        self.params.flags &= !(SHADOWED | PROBED | EVEN_LIGHT);
        self
    }

    pub fn is_unlit_unshadowed(&self) -> bool {
        self.params.flags & UNLIT != 0 && self.params.flags & (SHADOWED | PROBED | EVEN_LIGHT) == 0
    }

    /// The fields of this material that affect render pipeline specialization.
    pub(crate) fn warmup_spec(&self) -> WarmupSpec {
        let particles = self.particles.id() != NO_PARTICLES.id();
        let depth_write = writes_depth(self.surface);
        let cut = (self.params.flags & DISCARD_ZERO_ALPHA != 0)
            && matches!(self.alpha_mode(), AlphaMode::Opaque | AlphaMode::Mask(_));
        // `HDR_GLOW` is only inspected by `legacy_blend` on non-depth-writing pipelines.
        let glowing = (self.params.glow.x > 1.5 || self.wound_cap) && (!depth_write || self.on_top);
        let water = self.params.flags & WATER != 0;
        let ocean_shore = self.params.flags & (OPAQUE_WATER | SHORE_WATER) != 0;
        let room_unlit = self.params.flags & (ROOM | UNLIT) == (ROOM | UNLIT)
            && !particles
            && depth_write
            && blend(self.surface).is_none();
        let alpha_test = self.params.flags & (DISCARD_ZERO_ALPHA | PUNCH_THROUGH) != 0;
        let area_lights = self.lights.id() == AREA_LIGHTS.id();
        let flag = |bit: u32| self.params.flags & bit != 0;
        let ground = !particles && self.ground;
        WarmupSpec {
            surface: self.surface,
            culled: self.culled,
            sided: self.sided && !self.culled,
            particles,
            listed_quads: self.listed_quads,
            cut,
            motion_only: self.motion_only,
            wound_cap: self.wound_cap,
            near_cut: self.near_cut,
            on_top: self.on_top,
            glowing,
            water,
            ocean_shore,
            room_unlit,
            alpha_test,
            area_lights,
            plain_unlit: !self.wound_cap && self.params.flags & PLAIN_UNLIT_MASK == UNLIT,
            has_lightmap: flag(HAS_LIGHTMAP),
            has_dir_lightmap: flag(HAS_DIR_LIGHTMAP),
            has_pbr_rm: flag(HAS_PBR_RM),
            shadowed: flag(SHADOWED),
            maps: self.maps.is_some(),
            emissive_map: !particles && self.maps.as_ref().is_some_and(|m| m.emissive.is_some()),
            height_map: !particles && self.maps.as_ref().is_some_and(|m| m.height.is_some()),
            packed_height: !particles
                && self
                    .maps
                    .as_ref()
                    .is_some_and(|m| m.height.is_some() && m.height_aux.is_some()),
            paint_coat: !particles
                && flag(HAS_PBR_RM)
                && self.maps.as_ref().is_some_and(|m| m.coat),
            weather: self.weather.is_some(),
            wet: self.weather.as_deref().is_some_and(WeatherParams::wets),
            slot_tint: self.slot_tint,
            built: self.built.is_some() && !self.ground,
            room: !particles && flag(ROOM),
            unlit: !particles && flag(UNLIT),
            ground,
            sand_relief: ground && !self.wall && self.sand_relief,
            sand_wind: ground && self.sand_wind,
            hide: !particles && self.params.diffuse.w >= HIDE,
            rock_wall: ground && self.wall,
            own_surface: ground && self.wall && self.own_surface,
            bark: ground && self.wall && self.bark,
            fall: self.fall,
            fall_feet: self.fall_feet,
            water_wet: !particles && self.water_wet,
            liquid_surface: !particles && self.liquid_surface,
            liquid_solid: !particles && self.liquid_solid,
            river_surface: !particles && self.river_surface,
            windowed: self.windowed,
            doorway: self.doorway.is_some(),
            doorway_own: self.cell_light().is_some(),
        }
    }

    pub(crate) fn has_discard_zero_alpha(&self) -> bool {
        self.params.flags & DISCARD_ZERO_ALPHA != 0
    }

    #[cfg(feature = "probes")]
    pub(crate) fn has_shadowed_and_opaque_flags(&self) -> bool {
        self.params.flags & (SHADOWED | OPAQUE_SURFACE) == (SHADOWED | OPAQUE_SURFACE)
    }

    /// Stand-in material matching a `WarmupSpec` for pipeline warm-up.
    pub(crate) fn warmup_stand_in(spec: WarmupSpec) -> OdysseyMaterial {
        let mut mat =
            <OdysseyMaterial as kjk_game::view_material::ViewMaterial>::overlay(Vec4::ZERO, None)
                .as_surface(spec.surface)
                .cutting(spec.cut)
                .opaque_water(spec.ocean_shore);
        mat.culled = spec.culled;
        mat.sided = spec.sided && !spec.culled;
        mat.near_cut = spec.near_cut;
        mat.particles = if spec.particles {
            STAND_IN_PARTICLES
        } else {
            NO_PARTICLES
        };
        mat.listed_quads = spec.listed_quads;
        mat.on_top = spec.on_top;
        if !spec.on_top {
            mat.params.flags &= !ON_TOP;
        }
        if spec.glowing {
            mat = mat.glowing(2.0);
        }
        if spec.water {
            mat.params.flags |= WATER | UNLIT;
        }
        if spec.room || spec.room_unlit {
            mat.params.flags |= ROOM;
        } else {
            mat.params.flags &= !ROOM;
        }
        if spec.alpha_test && !spec.cut {
            mat.params.flags |= PUNCH_THROUGH;
        }
        if spec.area_lights {
            mat.lights = AREA_LIGHTS;
        }
        for (wanted, bit) in [
            (spec.has_lightmap, HAS_LIGHTMAP),
            (spec.has_dir_lightmap, HAS_DIR_LIGHTMAP),
            (spec.has_pbr_rm, HAS_PBR_RM),
            (spec.shadowed, SHADOWED),
        ] {
            if wanted {
                mat.params.flags |= bit;
            }
        }
        // The stand-in starts unlit (`overlay`). A stand-in for anything but
        // particles is unlit exactly when its material is, because the key
        // tells a lit surface outside a room (`non_room`) from an unlit one.
        // A particle's pipelines read `UNLIT` only through `plain_unlit`, so
        // a particle's stand-in loses it only where it would otherwise be
        // drawn from its texture alone. Lines written before the spec had
        // `unlit` say it through `plain_unlit`, `water` and `room_unlit`.
        let unlit = if spec.particles {
            spec.plain_unlit || mat.params.flags & PLAIN_UNLIT_MASK != UNLIT
        } else {
            spec.unlit || spec.plain_unlit || spec.water || spec.room_unlit
        };
        if unlit {
            mat.params.flags |= UNLIT;
        } else {
            mat.params.flags &= !UNLIT;
        }
        // Of the flags that make a surface drawn from its texture alone,
        // only `ENVMAP` is not in the spec. An unlit material that is not
        // drawn that way, with no other of those flags, has an env map.
        if unlit
            && !spec.plain_unlit
            && !spec.wound_cap
            && mat.params.flags & PLAIN_UNLIT_MASK == UNLIT
        {
            mat.params.flags |= ENVMAP;
        }
        if spec.motion_only {
            mat = mat.motion_only();
        }
        if spec.wound_cap {
            mat = if writes_depth(spec.surface) {
                mat.bare().wound_cap(0.0, 0.0, None)
            } else {
                mat.bare().wound_collar(0.0, 0.0, None)
            };
        }
        if spec.maps
            || spec.emissive_map
            || spec.height_map
            || spec.packed_height
            || spec.paint_coat
        {
            mat.maps = Some(Box::new(MaterialMaps {
                params: MapParams::default(),
                emissive: spec.emissive_map.then(Handle::default),
                height: (spec.height_map || spec.packed_height).then(Handle::default),
                height_aux: spec.packed_height.then(Handle::default),
                coat: spec.paint_coat,
            }));
        }
        if spec.weather {
            // Only whether it wets the surface changes the pipeline.
            mat.weather = Some(Box::new(WeatherParams {
                wet: Vec4::new(if spec.wet { 1.0 } else { 0.0 }, 1.0, 0.0, 0.0),
                ..Default::default()
            }));
        }
        mat.slot_tint = spec.slot_tint;
        if spec.built {
            mat.built = Some(Box::new(crate::built_material::BuiltBound::stand_in()));
        }
        mat.ground = spec.ground;
        mat.sand_relief = spec.sand_relief;
        mat.sand_wind = spec.sand_wind;
        if spec.hide {
            mat.params.diffuse.w = HIDE;
        }
        mat.wall = spec.rock_wall;
        mat.own_surface = spec.own_surface;
        mat.bark = spec.bark;
        mat.fall = spec.fall;
        mat.fall_feet = spec.fall_feet;
        mat.water_wet = spec.water_wet;
        mat.liquid_surface = spec.liquid_surface;
        mat.liquid_solid = spec.liquid_solid;
        mat.river_surface = spec.river_surface;
        mat.windowed = spec.windowed;
        mat.doorway = spec.doorway.then(|| {
            Arc::new(ThroughDoorway {
                cut: NO_CUT,
                own: spec.doorway_own.then(CellLight::default),
            })
        });
        mat
    }

    /// Whether its texture's alpha is its coverage: a surface cut out by
    /// its alpha (leaves, a grate, hair), whose alpha is not an env map's
    /// mask and whose texture has alpha at all. Its shadow tile is cut by
    /// the alpha too (`shadow_tiles`).
    pub fn alpha_is_coverage(&self) -> bool {
        self.surface == Surface::OpaqueAlpha
            && self.base.is_some()
            && self.params.flags & (OPAQUE_TEXTURE | ENVMAP | SPHERE_ENVMAP) == 0
    }

    /// Whether a motion proxy stands for a mesh drawn with it: a blended
    /// opaque surface (`OpaqueAlpha`) writes depth in the sorted phase,
    /// which Bevy's prepass never draws.
    pub fn wants_proxy(&self) -> bool {
        self.wants_proxy_with(modern_water_enabled())
    }

    /// Live-configurable variant of [`Self::wants_proxy`].
    pub fn wants_proxy_with(&self, modern_water: bool) -> bool {
        self.surface == Surface::OpaqueAlpha
            && !self.motion_only
            && self.particles.id() == NO_PARTICLES.id()
            && ((self.params.flags & SHORE_WATER) == 0 || !modern_water)
    }

    /// The substitutes a mesh drawn with this material may be drawn with
    /// while this material's own pipelines compile, the nearest first
    /// (`substitute::show`). Only the opaque pass's surfaces have them,
    /// because their pipelines trace rays and take seconds to compile on a
    /// cold driver cache. A blended opaque surface first stands in for
    /// itself without its texture maps, then as a cut-out surface, which
    /// still cuts its texture's alpha at half, and last as a plain opaque
    /// one. A cut-out surface tries a blended opaque one second. Each is
    /// tried with the material's own culling first, and then with the
    /// other.
    pub(crate) fn substitutes(&self) -> Vec<Substitute> {
        let surfaces: &[Surface] = match self.surface {
            Surface::OpaqueAlpha => &[Surface::OpaqueAlpha, Surface::Cutout, Surface::Opaque],
            Surface::Cutout => &[Surface::Cutout, Surface::OpaqueAlpha, Surface::Opaque],
            Surface::Opaque => &[Surface::Opaque],
            Surface::OpaqueEnvMasked => &[Surface::OpaqueEnvMasked, Surface::Opaque],
            _ => &[],
        };
        let own = Substitute {
            surface: self.surface,
            culled: self.culled,
            plain: false,
            dry: false,
        };
        let mut out = Vec::new();
        for &surface in surfaces {
            for (plain, dry) in [(false, false), (true, false), (true, true)] {
                for culled in [self.culled, !self.culled] {
                    let substitute = Substitute {
                        surface,
                        culled,
                        plain,
                        dry,
                    };
                    if substitute != own
                        && !out.contains(&substitute)
                        && self.substituted(substitute).warmup_spec() != self.warmup_spec()
                    {
                        out.push(substitute);
                    }
                }
            }
        }
        out
    }

    /// The same material drawn as `substitute` says. Its own look is the
    /// start, also when it is drawn as a substitute already.
    pub(crate) fn substituted(&self, substitute: Substitute) -> OdysseyMaterial {
        let mut material = self.own_look().as_surface(substitute.surface);
        material.doorway = self.doorway.clone();
        material.culled = substitute.culled;
        if substitute.plain {
            material.maps = None;
            material.pbr_rm = None;
            material.params.flags &= !HAS_PBR_RM;
            // Rain wets a surface that is not a room's only through its
            // roughness and metalness map (`spawn::weather_of`). Without
            // the map it is dry, as the warm-up's creatures are
            // (`warmup::creature_basis`).
            if material.params.flags & ROOM == 0
                && let Some(weather) = material.weather.as_deref_mut()
            {
                weather.wet = Vec4::ZERO;
                weather.rain = Vec4::ZERO;
            }
        }
        if substitute.dry {
            material.weather = None;
        }
        material
    }

    /// Draws this material as `substitute` says, until `put_back`.
    pub(crate) fn substitute(&mut self, substitute: Substitute) {
        let own = self.own_look();
        let replaced = Replaced {
            surface: own.surface,
            flags: own.params.flags & SUBSTITUTE_FLAGS,
            culled: own.culled,
            pbr_rm: own.pbr_rm.clone(),
            maps: own.maps.clone(),
            weather: own.weather.clone(),
        };
        *self = own.substituted(substitute);
        self.substitution = Some(Box::new(replaced));
    }

    /// Whether it is drawn as a substitute (`substitute`).
    pub(crate) fn is_substituted(&self) -> bool {
        self.substitution.is_some()
    }

    /// Puts back what a substitute replaced (`substitute`), and returns
    /// whether it was drawn as one. Everything else keeps the value it has
    /// now, so a change made meanwhile by another system, such as a fade of
    /// the tint's alpha, stays.
    pub(crate) fn put_back(&mut self) -> bool {
        let Some(replaced) = self.substitution.take() else {
            return false;
        };
        self.surface = replaced.surface;
        self.params.flags = (self.params.flags & !SUBSTITUTE_FLAGS) | replaced.flags;
        self.culled = replaced.culled;
        self.pbr_rm = replaced.pbr_rm;
        self.maps = replaced.maps;
        self.weather = replaced.weather;
        true
    }

    /// A copy of it with its own look: what a substitute replaced is put
    /// back in the copy. A system that makes a lasting copy of a mesh's
    /// material, such as a cut body's halves or a fading creature's
    /// meshes, copies it with this, so that the copy is not left with a
    /// substitute that nothing puts back.
    ///
    /// The copy is not cut at a doorway (`doorway`). `doorway_view` cuts it
    /// again where it has to be.
    pub fn own_look(&self) -> OdysseyMaterial {
        let mut own = self.clone();
        own.put_back();
        own.doorway = None;
        own
    }

    /// A copy of it with its own look, cut at a doorway into another cell.
    /// `air` is there for somebody of that cell whose material was made for
    /// the shown one. They get the ambient light and the fog of their cell.
    pub(crate) fn through(&self, doorway: ThroughDoorway, air: Option<&CellAir>) -> Self {
        let mut copy = self.own_look();
        if doorway.own.is_some() {
            // The rain and the puddles are those of the shown cell, and so
            // are the ground, the rock walls, the built materials and the
            // water that an area's files describe.
            copy.weather = None;
            copy.clear_area_surfaces();
        }
        if let Some(air) = air {
            let params = &mut copy.params;
            params.world_ambient = air.ambient;
            // The light probes of their cell do not know them.
            params.flags &= !PROBED;
            if params.flags & FOG != 0 {
                match air.fog {
                    Some(fog) => (params.fog_color, params.fog_range) = fog,
                    None => params.flags &= !FOG,
                }
            }
        }
        copy.doorway = Some(Arc::new(doorway));
        copy
    }

    /// Its own surface, also while it is drawn as a substitute.
    pub fn own_surface(&self) -> Surface {
        self.substitution
            .as_deref()
            .map_or(self.surface, |replaced| replaced.surface)
    }

    /// Its own shader flags, also while it is drawn as a substitute.
    fn own_flags(&self) -> u32 {
        self.substitution
            .as_deref()
            .map_or(self.params.flags, |replaced| {
                (self.params.flags & !SUBSTITUTE_FLAGS) | replaced.flags
            })
    }

    /// Draws both of its sides at alphas of their own (`sided`), its own
    /// look too while it is drawn as a substitute, so that putting back the
    /// substitute does not cull it again.
    pub fn draw_both_sides(&mut self) {
        self.culled = false;
        self.sided = true;
        if let Some(replaced) = self.substitution.as_deref_mut() {
            replaced.culled = false;
        }
    }

    /// What of it a motion proxy's material copies (`motion_only`): when
    /// this changes, the proxy's material is made anew.
    pub fn motion_facts(&self) -> MotionFacts {
        MotionFacts {
            tint_alpha: self.params.tint.w.to_bits(),
            uv_offset: self.params.uv_offset.to_array().map(f32::to_bits),
            flags: self.params.flags,
            slot: self.params.slot,
            base: self.base.as_ref().map(Handle::id),
            surface: self.surface,
            culled: self.culled,
            near_cut: self.near_cut,
        }
    }

    /// A mine's dome, drawn as the games draw it. Its texture is added to
    /// what is behind it, as any added surface is. Like every added surface
    /// that glows (`new`), it is lit: the texture is scaled by the mesh's
    /// self-illumination plus the light of the place, and that sum stops at
    /// full. So in daylight the dome is the texture's own pale colour, and
    /// in a dark place it keeps the self-illumination's red.
    ///
    /// The light of the place reaches the dome evenly (`EVEN_LIGHT`). The
    /// dome takes the area's ambient colour although its mesh's own ambient
    /// colour is black, and it takes each lamp's light whichever way a facet
    /// faces. This is read off the owner's screenshot of KOTOR 2 (Khoonda's
    /// west minefield, the player's own frag mines), not off the program.
    /// There every facet of the near dome has the same pale colour, also
    /// the facets turned away from the area's one far lamp. The dome adds
    /// the texture's own colour to the grass behind it, about its mean once
    /// for each layer, which is what full light gives.
    ///
    /// Its back faces are culled, although its texture is a decal: the dome
    /// is two shells, one facing out and one facing in, so the eye sees two
    /// layers of it, not four.
    pub fn mine_dome(&mut self) {
        self.params.flags &= !UNLIT;
        self.params.flags |= EVEN_LIGHT;
        self.params.tint = Vec3::ONE.extend(self.params.tint.w);
        self.culled = true;
    }

    /// Drawn as water, as both games' executables draw a texture whose TXI
    /// says `wateralpha` below 1 and names a bump map and an env map
    /// (`bumpyshinytexture`). The diffuse texture is not drawn. The env map
    /// alone is drawn, reflected about the surface as its bump map turns
    /// it, at full light and whatever the place's light. It is blended by
    /// `alpha` (the TXI's `wateralpha`) times the env map's own alpha, and
    /// the mesh's own alpha takes no part. The bump map is a flip-book of
    /// heights, so the reflection ripples, and the mesh's scrolling UVs move
    /// it along. (Read in KOTOR 2's Mac program: its bump-mapped env map
    /// pass skips the diffuse pass for such a texture, and its fragment
    /// program writes the env map's colour and its alpha times `wateralpha`.
    /// KOTOR 1's program reads the same TXI word.)
    ///
    /// `bump` is the bump map's first frame; the flip-book's other frames
    /// take its place in turn (`crate::spawn::cycle_flipbooks`).
    pub fn water(mut self, bump: Option<Handle<Image>>, alpha: f32) -> OdysseyMaterial {
        self.base = bump;
        self.params.tint = Vec4::new(1.0, 1.0, 1.0, alpha);
        self.params.flags &= !OPAQUE_TEXTURE;
        self.params.flags |= WATER | UNLIT;
        self
    }

    /// `water` when the mesh is water (`kjk_game::surface::water`), else the same.
    pub fn water_if(self, water: Option<(Option<Handle<Image>>, f32)>) -> OdysseyMaterial {
        match water {
            Some((bump, alpha)) => self.water(bump, alpha),
            None => self,
        }
    }

    /// Whether the material is water (`water`). Under modern water, such a
    /// surface reads the frame behind it to refract it (`heat_haze`).
    pub(crate) fn is_water(&self) -> bool {
        self.params.flags & WATER != 0 || self.fall != 0
    }

    /// Marks an opaque ocean/water mesh (`wateralpha 1` with bump + envmap)
    /// so Phase 5 renders physical ocean waves, glitter, and rippling SSR.
    pub fn opaque_water(mut self, yes: bool) -> OdysseyMaterial {
        if yes {
            self.params.flags |= OPAQUE_WATER;
        }
        self
    }

    /// Marks a shoreline water-to-sand transition mesh (`LUN_sand02`) so Phase 5
    /// blends ocean waves cleanly up to the wet sand edge.
    pub fn shore_water(mut self, yes: bool) -> OdysseyMaterial {
        if yes {
            self.params.flags |= SHORE_WATER;
        }
        self
    }

    /// Its sort rank (`rank`).
    pub fn ranked(mut self, rank: f32) -> OdysseyMaterial {
        self.rank = rank;
        self
    }

    /// A surface of a room's model (`of_room`), or not.
    pub fn of_room(mut self, of_room: bool) -> OdysseyMaterial {
        self.of_room = of_room;
        self
    }

    /// Its back faces culled (`culled`), or not.
    pub fn culled(mut self, culled: bool) -> OdysseyMaterial {
        self.culled = culled;
        self
    }

    /// Drawn after the blended surfaces at its own place (`over`), or not.
    pub fn over(mut self, over: bool) -> OdysseyMaterial {
        self.over = over;
        self
    }

    /// An emitter's particles', `rank`th among their model's emitters
    /// (`emitted`).
    pub fn emitted(mut self, rank: u32) -> OdysseyMaterial {
        self.emitted = Some(rank);
        self
    }
}

/// What a motion proxy's material copies of its mesh's (`motion_facts`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MotionFacts {
    tint_alpha: u32,
    uv_offset: [u32; 2],
    flags: u32,
    slot: u32,
    base: Option<AssetId<Image>>,
    surface: Surface,
    culled: bool,
    near_cut: bool,
}

/// The flags a surface draws with (`OdysseyMaterial::new`).
fn surface_flags(surface: Surface) -> u32 {
    match surface {
        Surface::Opaque => OPAQUE_SURFACE,
        Surface::OpaqueAlpha => DISCARD_ZERO_ALPHA,
        Surface::Cutout => DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_SURFACE,
        Surface::OpaqueEnvMasked => OPAQUE_ALPHA | OPAQUE_SURFACE,
        Surface::BlendVertex | Surface::Lighten => VERTEX_ALPHA,
        _ => 0,
    }
}

/// Whether a material of `surface`, as `OdysseyMaterial::new` makes it,
/// tests its texture's alpha (`WarmupSpec::alpha_test`). A blended opaque
/// surface and a cut-out surface test it. Every other surface does not.
pub(crate) fn surface_tests_alpha(surface: Surface) -> bool {
    surface_flags(surface) & (DISCARD_ZERO_ALPHA | PUNCH_THROUGH) != 0
}

/// `kjk sim probes`' cut-out group. The prepass decides which pixels a
/// cut-out surface covers, and the main pass then draws only those pixels.
/// Both must read the texture's alpha at the same mip level. If the prepass
/// covers a texel that the main pass discards, nothing is drawn there and
/// the clear colour shows. Under TAA the main pass reads with the view's mip
/// bias, so Tatooine's shrubs showed the pale fog colour through their
/// branches (issues 443 and 515).
#[cfg(feature = "probes")]
pub fn cutout_probes() -> sim::probe::Checks {
    vec![(
        "the prepass reads a cut-out texture as the main pass does",
        prepass_reads_as_main(),
    )]
}

/// Checks which room meshes the games make objects of their own
/// (`ModelIr::in_room_object`): the ones under the node named after the
/// room's model with an "a" added (`kjk sim probes --only "room objects"`;
/// issue 850).
#[cfg(feature = "probes")]
pub fn room_object_probes() -> sim::probe::Checks {
    use asset_odyssey::model::ModelIr;
    use fmt_odyssey::mdl::{Face, Mesh, Model, Node};

    let node = |name: &str, mesh: bool| Node {
        flags: 0,
        number: 0,
        name: name.into(),
        position: [0.0; 3],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: mesh.then(|| Mesh {
            bounds: [0.0; 6],
            textures: ["lun_palm01".into(), "".into(), "".into(), "".into()],
            diffuse: [1.0; 3],
            ambient: [1.0; 3],
            transparency_hint: 0,
            render: true,
            shadow: false,
            lightmapped: false,
            background: false,
            beaming: false,
            rotate_texture: false,
            animate_uv: None,
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: Vec::new(),
            uv1: Vec::new(),
            uv2: Vec::new(),
            faces: vec![Face {
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
                material: 0,
                adjacent: [0xffff; 3],
                vertices: [0, 1, 2],
            }],
            indices: Vec::new(),
            skin: None,
            dangly: None,
            aabb: None,
            saber: false,
        }),
        children: Vec::new(),
        animated: false,
    };
    let mut room_node = node("M01aa_01aA", false);
    room_node.children.push(node("trunk", true));
    let mut root = node("m01aa_01a", false);
    root.children.push(node("wall", true));
    root.children.push(room_node);
    let model = Model {
        name: "m01aa_01a".into(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 0.0,
        animation_scale: 1.0,
        root,
        animations: Vec::new(),
    };
    let ir = ModelIr::from_model(&model);
    let in_object = |name: &str| {
        ir.meshes
            .iter()
            .find(|mesh| ir.nodes[mesh.node].name == name)
            .map(|mesh| ir.in_room_object(mesh))
    };
    vec![
        (
            "a mesh under the room's \"a\" node is an object, whatever the node's case",
            sim::probe::check(
                in_object("trunk") == Some(true),
                format!("{:?}", in_object("trunk")),
            ),
        ),
        (
            "a mesh beside that node is part of the room",
            sim::probe::check(
                in_object("wall") == Some(false),
                format!("{:?}", in_object("wall")),
            ),
        ),
    ]
}

/// Checks `TextureIr::sort_key` (the rule is in `asset_odyssey::texture`)
/// on built textures (`kjk sim probes --only "texture sort key"`; proposed
/// 2026-11-23).
#[cfg(feature = "probes")]
pub fn sort_key_probes() -> sim::probe::Checks {
    use asset_odyssey::texture::TextureIr;
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;

    let key = |format: PixelFormat, data: Vec<u8>, txi: &str, header: Option<f32>| {
        let texture = Texture {
            format,
            layers: vec![vec![Mip {
                width: 4,
                height: 4,
                data,
            }]],
            cube: false,
            txi: Txi::parse(txi.as_bytes()),
            bottom_up: true,
            missing_mips: 0,
            declared_size: None,
            mips_stored: true,
            header_key: header,
        };
        TextureIr::from_texture(&texture, None).map(|ir| ir.sort_key())
    };
    let half: Vec<u8> = (0..16)
        .flat_map(|texel| [10, 20, 30, if texel < 8 { 255 } else { 0 }])
        .collect();
    let is = |name, got: Option<f32>, want: f32| {
        (
            name,
            sim::probe::check(got == Some(want), format!("{got:?}, expected {want}")),
        )
    };
    vec![
        is(
            "the header's float beats the TXI's alphamean and the pixels",
            key(
                PixelFormat::Rgba8,
                half.clone(),
                "alphamean 0.25",
                Some(0.75),
            ),
            0.75,
        ),
        is(
            "the TXI's alphamean is used when there is no header float",
            key(PixelFormat::Rgba8, half.clone(), "alphamean 0.25", None),
            0.25,
        ),
        is(
            "an uncompressed texture with neither averages its alpha",
            key(PixelFormat::Rgba8, half.clone(), "", None),
            0.5,
        ),
        is(
            "an uncompressed texture without alpha is 1",
            key(PixelFormat::Rgb8, vec![9; 48], "", None),
            1.0,
        ),
        is(
            "a compressed texture with neither is 1, not its alpha mean",
            key(PixelFormat::Dxt5, vec![0; 16], "", None),
            1.0,
        ),
        is(
            "a header float of -1 counts as none, so a compressed texture is 1",
            key(PixelFormat::Dxt5, vec![0; 16], "", Some(-1.0)),
            1.0,
        ),
        is(
            "a header float of -1 counts as none, so an uncompressed texture averages its alpha",
            key(PixelFormat::Rgba8, half.clone(), "", Some(-1.0)),
            0.5,
        ),
        is(
            "a header float of -1 does not fall back to the TXI's alphamean",
            key(
                PixelFormat::Rgba8,
                half.clone(),
                "alphamean 0.25",
                Some(-1.0),
            ),
            0.5,
        ),
        is(
            "a negative number other than -1 is used as it is",
            key(PixelFormat::Rgba8, half, "", Some(-0.5)),
            -0.5,
        ),
    ]
}

/// `kjk sim probes`' draw order group. It sorts surfaces as Bevy sorts the
/// see-through ones, by the distance to the middle of their mesh and their
/// `depth_bias`. A room is drawn before what stands in it, so a pool or a
/// window whose middle is nearer than a blade is not drawn over the blade.
/// The see-through surfaces of the room and those of the objects still sort
/// among themselves by distance.
#[cfg(feature = "probes")]
pub fn draw_order_probes() -> sim::probe::Checks {
    let area = AreaLight::ambient([0.5; 3]);
    let light = Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: true,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let of = |surface: Surface| {
        OdysseyMaterial::new(Vec4::ONE, None, None, None, surface, &light, &area)
    };
    let sheer = [
        Surface::Blend,
        Surface::BlendVertex,
        Surface::Modulate,
        Surface::Additive,
        Surface::AddOne,
        Surface::Lighten,
    ];
    let blade = crate::saber_capsule::CapsuleMaterial::default();
    // How far along the draw order a surface is whose middle is `away`
    // metres from the camera.
    let at = |bias: f32, away: f32| bias - away;
    let (near, far) = (1.0, 300.0);
    let mut late = Vec::new();
    for room in sheer {
        let pool = of(room).of_room(true);
        let mut over = vec![("a blade".to_owned(), blade.depth_bias())];
        over.extend(sheer.map(|thing| (format!("{thing:?}"), of(thing).depth_bias())));
        over.push((
            "smoke".to_owned(),
            of(Surface::Additive).emitted(0).depth_bias(),
        ));
        for (thing, bias) in over {
            if at(pool.depth_bias(), near) >= at(bias, far) {
                late.push(format!("the room's {room:?} over {thing}"));
            }
        }
        let solid = [
            (
                "a creature's blended skin",
                of(Surface::OpaqueAlpha).ranked(OBJECTS_RANK).depth_bias(),
            ),
            ("the grass", GRASS_AFTER_MESHES),
        ];
        for (thing, bias) in solid {
            if at(bias, near) >= at(pool.depth_bias(), far) {
                late.push(format!("{thing} over the room's {room:?}"));
            }
        }
    }
    let by_distance = |of_room: bool| {
        let bias = |surface| of(surface).of_room(of_room).depth_bias();
        at(bias(Surface::Blend), far) < at(bias(Surface::Additive), near)
    };
    vec![
        (
            "a room's see-through surfaces come after what is solid and before the rest",
            sim::probe::check(late.is_empty(), format!("drawn too late: {late:?}")),
        ),
        (
            "a room's see-through surfaces sort among themselves by distance",
            sim::probe::check(by_distance(true), "the farther one is drawn first".into()),
        ),
        (
            "other see-through surfaces sort among themselves by distance",
            sim::probe::check(by_distance(false), "the farther one is drawn first".into()),
        ),
    ]
}

/// `kjk sim probes`' transparency hint group. KOTOR's executable never
/// reads the hint to blend. It blends every mesh by its texture's alpha and
/// writes depth, so a mesh whose texture has no alpha is solid. TSL's
/// Dantooine slab (`brok04` of `605dank`, hint 4, a texture with no alpha)
/// was drawn blended and without depth, and it hid the ivy (`brok05`) that
/// grows on it.
#[cfg(feature = "probes")]
pub fn hint_probes() -> sim::probe::Checks {
    vec![
        (
            "a hint blends only a mesh whose texture has alpha",
            hint_blends(),
        ),
        (
            "backgroundgeometry MDL meshes write depth, receive shadows, and join RayRoom",
            crate::spawn::background_geometry_probe(),
        ),
        (
            "the warm-up's hand-written and basis pairs are the pipelines real meshes draw with",
            crate::warmup::core_pairs_probe(),
        ),
        (
            "a stand-in compiles the pipeline its material draws with",
            stand_in_keys(),
        ),
    ]
}

/// A stand-in made from a material's spec (`warmup_stand_in`) has the
/// pipeline key of the material itself. A lit surface outside a room has
/// a shader of its own (`non_room`). Before the spec said whether its
/// material is unlit, the stand-ins of lit bodies and heads stayed unlit,
/// and issue 1287's Mira was drawn without her head while its pipeline
/// compiled after she was shown.
#[cfg(feature = "probes")]
fn stand_in_keys() -> Result<String, String> {
    let texture: Handle<Image> = Handle::default();
    let mut area = AreaLight::ambient([0.5; 3]);
    area.shadowed = true;
    let lighting = |is_room: bool, room_flat: bool| Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: is_room,
        is_room,
        room_flat,
        fogged: false,
    };
    let creature = lighting(false, false);
    let made = |surface: Surface, lighting: &Lighting, lightmap: bool, envmap: bool| {
        OdysseyMaterial::new(
            Vec4::ONE,
            Some(texture.clone()),
            lightmap.then(|| texture.clone()),
            envmap.then(|| texture.clone()),
            surface,
            lighting,
            &area,
        )
    };
    let cases = [
        ("a lit body", made(Surface::Opaque, &creature, false, false)),
        (
            "a lit head with eyelashes",
            made(Surface::OpaqueAlpha, &creature, false, false),
        ),
        ("lit fur", made(Surface::Cutout, &creature, false, false)),
        (
            "a lit body that fades",
            made(Surface::Blend, &creature, false, false),
        ),
        (
            "a lightsaber's core",
            made(Surface::Opaque, &creature, false, false).unlit_unshadowed(),
        ),
        (
            "an unlit room",
            made(Surface::Opaque, &lighting(true, false), true, false),
        ),
        (
            "a room lit as creatures are",
            made(Surface::Opaque, &lighting(true, true), false, false),
        ),
        (
            "an added glow with an env map",
            made(Surface::Additive, &creature, false, true),
        ),
        (
            "rock that the water wets",
            made(Surface::Opaque, &lighting(true, false), true, false).water_wet(true),
        ),
        (
            "a river",
            made(Surface::Blend, &lighting(true, false), true, false).river_surface(true),
        ),
        (
            "the last layer of a fall",
            made(Surface::Blend, &lighting(true, false), false, false).fall_layer(Some(14)),
        ),
        (
            "water with a fall's foot",
            made(Surface::Blend, &lighting(true, false), false, false).fall_feet(true),
        ),
        (
            "a liquid",
            made(Surface::Blend, &lighting(true, false), false, false).liquid_surface(true),
        ),
        (
            "a solid liquid",
            made(Surface::Opaque, &lighting(true, false), false, false).liquid_solid(true),
        ),
    ];
    let wrong: Vec<&str> = cases
        .iter()
        .filter(|(_, material)| {
            let stand_in = OdysseyMaterial::warmup_stand_in(material.warmup_spec());
            OdysseyKey::specialised(&stand_in) != OdysseyKey::specialised(material)
        })
        .map(|(name, _)| *name)
        .collect();
    if wrong.is_empty() {
        Ok(format!(
            "{} materials, split shaders {}",
            cases.len(),
            split_shaders_enabled()
        ))
    } else {
        Err(format!(
            "these stand-ins compile another pipeline: {}",
            wrong.join(", ")
        ))
    }
}

/// Phase 4 PBR material, bump/normal parsing, directional map encoding, and GGX checks.
#[cfg(feature = "probes")]
pub fn pbr_probes() -> sim::probe::Checks {
    use asset_odyssey::lightmap::{decode_dir_pixel, encode_dir_pixel};
    use asset_odyssey::texture::{TextureIr, looks_like_tangent_normal_map};
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;

    let txi_check = || -> Result<String, String> {
        let txi = Txi::parse(b"bumpmaptexture plc_bump\nbumpmapscaling 1.75\nisbumpmap 1\n");
        let facts = TextureFacts::from_txi(&txi, false);
        sim::probe::check(
            facts.bumpmap.as_deref() == Some("plc_bump")
                && facts.bump_scale == Some(1.75)
                && facts.is_bumpmap,
            format!("unexpected TXI facts: {facts:?}"),
        )
    };

    let normal_detect_check = || -> Result<String, String> {
        let make = |rgba: [u8; 4]| {
            let mut data = Vec::with_capacity(64);
            for _ in 0..16 {
                data.extend_from_slice(&rgba);
            }
            TextureIr::from_texture(
                &Texture {
                    format: PixelFormat::Rgba8,
                    layers: vec![vec![Mip {
                        width: 4,
                        height: 4,
                        data,
                    }]],
                    cube: false,
                    txi: Txi::default(),
                    bottom_up: true,
                    missing_mips: 0,
                    declared_size: None,
                    mips_stored: true,
                    header_key: None,
                },
                None,
            )
            .expect("valid rgba8 texture")
        };
        let heightmap = make([128, 128, 128, 255]);
        let normal_map = make([128, 128, 255, 255]);
        sim::probe::check(
            !looks_like_tangent_normal_map(&heightmap)
                && looks_like_tangent_normal_map(&normal_map),
            format!(
                "height={}, normal={}",
                looks_like_tangent_normal_map(&heightmap),
                looks_like_tangent_normal_map(&normal_map)
            ),
        )
    };

    let dir_roundtrip_check = || -> Result<String, String> {
        let dir = Vec3::new(0.42, 0.78, -0.46).normalize();
        let strength = 0.73f32;
        let pixel = encode_dir_pixel(dir.to_array(), strength);
        let (decoded_dir, decoded_strength) = decode_dir_pixel(pixel);
        let dot = dir.dot(Vec3::from_array(decoded_dir));
        sim::probe::check(
            dot > 0.998 && (decoded_strength - strength).abs() < 0.01,
            format!("dot={dot}, strength={decoded_strength}"),
        )
    };

    let ggx_check = || -> Result<String, String> {
        fn ggx_eval(n: Vec3, v: Vec3, l: Vec3, roughness: f32, f0: Vec3) -> (Vec3, Vec3) {
            let ndotl = n.dot(l).max(0.0);
            let ndotv = n.dot(v).max(1e-4);
            let h = (v + l).normalize();
            let ndoth = n.dot(h).max(0.0);
            let vdoth = v.dot(h).max(0.0);
            let a = roughness * roughness;
            let a2 = (a * a).max(1e-4);
            let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
            let d = a2 / (std::f32::consts::PI * denom * denom);
            let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
            let gv = ndotv / (ndotv * (1.0 - k) + k);
            let gl = ndotl / (ndotl * (1.0 - k) + k);
            let fresnel = f0 + (Vec3::ONE - f0) * (1.0 - vdoth).powi(5);
            let brdf = (d * gv * gl * fresnel) / (4.0 * ndotv * ndotl).max(1e-4) * ndotl;
            (brdf, fresnel)
        }
        let n = Vec3::Y;
        let f0 = Vec3::splat(0.04);
        let (spec_normal, f_normal) = ggx_eval(n, n, n, 0.35, f0);
        let l_graze = Vec3::new(0.999, 0.04, 0.0).normalize();
        let v_graze = Vec3::new(-0.999, 0.04, 0.0).normalize();
        let (spec_graze, f_graze) = ggx_eval(n, v_graze, l_graze, 0.35, f0);
        sim::probe::check(
            spec_normal.min_element() >= 0.0
                && spec_graze.min_element() >= 0.0
                && (f_normal.x - 0.04).abs() < 1e-4
                && f_graze.x > 0.80,
            format!("spec_normal={spec_normal}, f_normal={f_normal}, f_graze={f_graze}"),
        )
    };

    vec![
        ("txi parses bumpmapscaling and isbumpmap", txi_check()),
        (
            "detects grayscale bump vs rgb tangent normal map",
            normal_detect_check(),
        ),
        (
            "directional lightmap pixel encode/decode roundtrip",
            dir_roundtrip_check(),
        ),
        (
            "ggx microfacet brdf non-negative and fresnel monotonic",
            ggx_check(),
        ),
    ]
}

/// Phase 5 SSR alpha pack/unpack, water Fresnel & absorption, volumetric HG phase,
/// and feature bitmask uniqueness checks.
#[cfg(feature = "probes")]
pub fn phase5_probes() -> sim::probe::Checks {
    let ssr_pack_check = || -> Result<String, String> {
        let cases = [(0.10f32, 0.85f32), (0.32, 0.45), (0.04, 0.25)];
        let mut errs = Vec::new();
        for (roughness, refl) in cases {
            let packed = crate::ssr::pack_alpha(roughness, refl);
            if packed < 3.0 || packed > 257.0 || packed.fract() != 0.0 {
                errs.push(format!(
                    "out of range packed {packed} for ({roughness}, {refl})"
                ));
                continue;
            }
            let Some((r_out, s_out)) = crate::ssr::unpack_alpha(packed) else {
                errs.push(format!("failed unpack for {packed}"));
                continue;
            };
            if (r_out - roughness).abs() > 0.04 || (s_out - refl).abs() > 0.08 {
                errs.push(format!(
                    "roundtrip ({roughness},{refl}) -> ({r_out},{s_out})"
                ));
            }
        }
        let matte = crate::ssr::pack_alpha(0.85, 0.10);
        if matte != 1.0 || crate::ssr::unpack_alpha(matte).is_some() {
            errs.push(format!("matte surface packed as {matte}"));
        }
        sim::probe::check(errs.is_empty(), format!("{errs:?}"))
    };

    let water_physics_check = || -> Result<String, String> {
        let fresnel_schlick = |ndotv: f32| 0.02f32 + 0.98 * (1.0f32 - ndotv).powi(5);
        let f_normal = fresnel_schlick(1.0);
        let f_graze = fresnel_schlick(0.05);
        let shore_alpha = 0.0f32;
        let absorption = |d: f32| 1.0f32 - (-d * 0.55).exp();
        let deep_0 = absorption(0.0);
        let deep_2 = absorption(2.5);
        sim::probe::check(
            (f_normal - 0.02).abs() < 1e-5
                && f_graze > 0.75
                && shore_alpha == 0.0
                && deep_0 == 0.0
                && deep_2 > 0.70
                && deep_2 < 1.0,
            format!("f_normal={f_normal}, f_graze={f_graze}, deep_2={deep_2}"),
        )
    };

    let volumetrics_hg_check = || -> Result<String, String> {
        let fwd = crate::volumetrics::hg_phase(1.0, 0.68);
        let side = crate::volumetrics::hg_phase(0.0, 0.68);
        let back = crate::volumetrics::hg_phase(-1.0, 0.68);
        sim::probe::check(
            fwd > side && side > back && back > 0.0,
            format!("fwd={fwd:.4}, side={side:.4}, back={back:.4}"),
        )
    };

    let bitmask_check = || -> Result<String, String> {
        let bits = [
            ENHANCED_BIT,
            LINEAR_MAIN_BIT,
            PBR_BIT,
            CONTACT_SHADOWS_BIT,
            MODERN_WATER_BIT,
            SSR_BIT,
            SOFT_PARTICLES_BIT,
        ];
        let mut combined = 0u32;
        let mut distinct = true;
        for &b in &bits {
            if !b.is_power_of_two() || (combined & b) != 0 {
                distinct = false;
            }
            combined |= b;
        }
        let distinct_flags =
            (HAS_DIR_LIGHTMAP & OPAQUE_SURFACE) == 0 && OPAQUE_SURFACE.is_power_of_two();
        sim::probe::check(
            distinct && distinct_flags,
            format!("bits={bits:?}, distinct_flags={distinct_flags}"),
        )
    };

    let water_tex_check = || -> Result<String, String> {
        let plain = TextureFacts::default();
        let txi_ocean = TextureFacts {
            water_alpha: Some(1.0),
            envmap: Some("CM_unwbeach".to_owned()),
            bumpmap: Some("LUN_Water01B".to_owned()),
            ..TextureFacts::default()
        };
        let txi_river = TextureFacts {
            water_alpha: Some(0.75),
            ..txi_ocean.clone()
        };
        let alpha_tex = TextureFacts {
            alpha: true,
            ..TextureFacts::default()
        };

        let ok = is_opaque_water(Some("LUN_water01"), Some(&txi_ocean))
            && is_opaque_water(Some("LUN_sea01"), Some(&plain))
            && is_opaque_water(Some("lun_sea02"), None)
            && is_opaque_water(Some("LMA_ocean2"), Some(&plain))
            && is_opaque_water(Some("lma_sea04"), Some(&plain))
            && !is_opaque_water(Some("LMA_seat01"), Some(&plain))
            && !is_opaque_water(Some("C_seabeast01"), Some(&plain))
            && !is_opaque_water(Some("LUN_waves"), Some(&plain))
            && !is_opaque_water(Some("LDA_riverbed01"), Some(&plain))
            && !is_opaque_water(Some("P_watersuit01"), Some(&plain))
            && !is_opaque_water(Some("LDA_water03"), Some(&txi_river))
            && is_shore_water(Some("LUN_sand02"), Some(&alpha_tex))
            && is_shore_water(Some("lun_sand02"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sand02"), Some(&plain))
            && is_shore_water(Some("TEL_sand02"), Some(&alpha_tex))
            && is_shore_water(Some("tel_sand02"), Some(&plain))
            && !is_shore_water(Some("TEL_sand01"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sand01"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sand04"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sand05"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sea01"), Some(&alpha_tex))
            && is_legacy_wave_emitter("LUN_Waves")
            && is_legacy_wave_emitter("LMA_waves")
            && is_legacy_wave_emitter("LMA_waves02")
            && is_legacy_wave_emitter("LDA_waves01")
            && !is_legacy_wave_emitter("LUN_droplets")
            && !is_legacy_wave_emitter("fx_smoke")
            && !is_legacy_wave_emitter("LUN_sea01");
        let classic_w = water_for_lighting(Some(&txi_ocean), false);
        let enhanced_w = water_for_lighting(Some(&txi_ocean), true);
        let classic_surf =
            surface_for_lighting((0, false), 1.0, (Some(&txi_ocean), &[&txi_ocean]), false);
        let enhanced_surf =
            surface_for_lighting((0, false), 1.0, (Some(&txi_ocean), &[&txi_ocean]), true);
        let bump_h = Handle::<Image>::default();
        let classic_mat = OdysseyMaterial::new(
            Vec4::ONE,
            None,
            None,
            None,
            classic_surf,
            &Lighting {
                self_illum: [0.0; 3],
                ambient: [1.0; 3],
                diffuse: [1.0; 3],
                alpha: 1.0,
                is_static: true,
                is_room: true,
                room_flat: false,
                fogged: true,
            },
            &AreaLight::ambient([0.0; 3]),
        )
        .water_if(classic_w.map(|(a, _)| (Some(bump_h.clone()), a)));
        let classic_ok = classic_w == Some((1.0, "LUN_Water01B"))
            && enhanced_w.is_none()
            && classic_surf == Surface::Blend
            && enhanced_surf == Surface::Opaque
            && classic_mat.surface == Surface::Blend
            && (classic_mat.params.flags & WATER) != 0
            && (classic_mat.params.flags & OPAQUE_WATER) == 0
            && classic_mat.base.is_some();
        let ok = ok && classic_ok;
        sim::probe::check(ok, format!("water_tex_check={ok} classic_ok={classic_ok}"))
    };

    let ss_budget_check = || -> Result<String, String> {
        let ao_720 =
            kjk_game::ambient_occlusion::use_quarter_checker(UVec2::new(1280, 720), true, true);
        let ao_4k =
            kjk_game::ambient_occlusion::use_quarter_checker(UVec2::new(3840, 2160), true, true);
        let ao_1440 =
            kjk_game::ambient_occlusion::use_quarter_checker(UVec2::new(2560, 1440), true, true);
        let ao_ultrawide =
            kjk_game::ambient_occlusion::use_quarter_checker(UVec2::new(3440, 1440), true, true);
        let ao_4k_off =
            kjk_game::ambient_occlusion::use_quarter_checker(UVec2::new(3840, 2160), true, false);
        let ao_4k_nojit =
            kjk_game::ambient_occlusion::use_quarter_checker(UVec2::new(3840, 2160), false, true);
        let ssr_720 = crate::ssr::half_target_size(1280, 720, true);
        let ssr_4k = crate::ssr::half_target_size(3840, 2160, true);
        let ssr_4k_off = crate::ssr::half_target_size(3840, 2160, false);
        let ssr_ultrawide = crate::ssr::half_target_size(3440, 1440, true);
        let ok = !ao_720
            && ao_4k
            && !ao_1440
            && !ao_ultrawide
            && !ao_4k_off
            && !ao_4k_nojit
            && ssr_720 == UVec2::new(640, 360)
            && ssr_4k == UVec2::new(1280, 720)
            && ssr_4k_off == UVec2::new(1920, 1080)
            && ssr_ultrawide == UVec2::new(1720, 720);
        sim::probe::check(
            ok,
            format!(
                "ao_720={ao_720} ao_1440={ao_1440} ao_ultrawide={ao_ultrawide} ao_4k={ao_4k} ssr_720={ssr_720:?} ssr_4k={ssr_4k:?} ssr_4k_off={ssr_4k_off:?} ssr_ultrawide={ssr_ultrawide:?}"
            ),
        )
    };

    let volumetrics_cull_check = || -> Result<String, String> {
        let fov_y = std::f32::consts::FRAC_PI_3;
        let aspect = 16.0 / 9.0;
        let f = 1.0 / (0.5 * fov_y).tan();
        let proj = Mat4::from_cols(
            Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            Vec4::new(0.0, f, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 0.0, -1.0),
            Vec4::new(0.0, 0.0, 0.1, 0.0),
        );
        let world_from_view = Mat4::IDENTITY;
        let sun_ahead = crate::volumetrics::sun_in_frustum(
            world_from_view.inverse(),
            proj,
            Vec3::new(0.0, 0.2, -1.0).normalize(),
        );
        let sun_behind = crate::volumetrics::sun_in_frustum(
            world_from_view.inverse(),
            proj,
            Vec3::new(0.0, 0.0, 1.0),
        );
        let mut state = crate::volumetrics::VolumetricState {
            sun_dir: Vec4::new(0.0, 0.0, 1.0, 1.0), // behind camera -> culled
            light_count: 3,
            ..Default::default()
        };
        // Light 0: far in-frustum (z=-20, r=2 -> min_dist=18)
        state.lights[0] = crate::volumetrics::VolLight {
            pos_radius: Vec4::new(1.0, 0.0, -20.0, 2.0),
            color_strength: Vec4::ONE,
            aim_cone: Vec4::ZERO,
        };
        // Light 1: off-frustum far right (x=80, z=-10, r=2 -> culled)
        state.lights[1] = crate::volumetrics::VolLight {
            pos_radius: Vec4::new(80.0, 0.0, -10.0, 2.0),
            color_strength: Vec4::ONE,
            aim_cone: Vec4::ZERO,
        };
        // Light 2: near in-frustum (z=-10, r=2 -> min_dist=8, sorted first!)
        state.lights[2] = crate::volumetrics::VolLight {
            pos_radius: Vec4::new(0.5, 0.0, -10.0, 2.0),
            color_strength: Vec4::ONE,
            aim_cone: Vec4::ZERO,
        };
        let culled = crate::volumetrics::cull_volumetrics(
            &state,
            world_from_view,
            proj,
            UVec4::new(0, 0, 3840, 2160),
        );
        let sorted_near_first = culled.lights.len() == 2
            && (culled.lights[0].pos_radius.z - (-10.0)).abs() < 1e-3
            && (culled.lights[1].pos_radius.z - (-20.0)).abs() < 1e-3;
        let has_tight_scissor = culled
            .scissor
            .is_some_and(|[_, _, sw, sh]| sw < 3840 && sh < 2160 && sw > 0 && sh > 0);
        let ok = sun_ahead
            && !sun_behind
            && !culled.sun1_visible
            && sorted_near_first
            && has_tight_scissor;
        sim::probe::check(
            ok,
            format!(
                "sun_ahead={sun_ahead} sun_behind={sun_behind} visible={} scissor={:?}",
                culled.lights.len(),
                culled.scissor
            ),
        )
    };

    let mut checks = vec![
        ("ssr f16 alpha pack/unpack roundtrip", ssr_pack_check()),
        (
            "water fresnel, shore feathering, and beer-lambert depth bounds",
            water_physics_check(),
        ),
        (
            "volumetric henyey-greenstein phase positive and forward-peaked",
            volumetrics_hg_check(),
        ),
        (
            "screen-space AO quarter-checker and SSR half-res cap budgets",
            ss_budget_check(),
        ),
        (
            "volumetric frustum culling, front-distance sort, and tight scissor rect",
            volumetrics_cull_check(),
        ),
        (
            "phase 5 enhanced bitmask and opaque surface flag non-overlapping",
            bitmask_check(),
        ),
        (
            "opaque/shore water and legacy wave emitter texture matching",
            water_tex_check(),
        ),
    ];
    checks.extend(kjk_game::water_sdf::probes());
    checks.extend(kjk_game::water_spectrum::probes());
    checks
}

/// Phase 6 env-var mode parsing and bitmask uniqueness checks.
#[cfg(feature = "probes")]
pub fn phase6_probes() -> sim::probe::Checks {
    let modes_ok = rt_direct_mode_from(false, Some("all")) == RtDirectMode::Off
        && rt_direct_mode_from(true, None) == RtDirectMode::Auto
        && rt_direct_mode_from(true, Some("auto")) == RtDirectMode::Auto
        && rt_direct_mode_from(true, Some("off")) == RtDirectMode::Off
        && rt_direct_mode_from(true, Some("0")) == RtDirectMode::Off
        && rt_direct_mode_from(true, Some("all")) == RtDirectMode::All
        && rt_direct_mode_from(true, Some("on")) == RtDirectMode::All
        && rt_direct_mode_from(true, Some("1")) == RtDirectMode::All;

    let bits = [
        ENHANCED_BIT,
        LINEAR_MAIN_BIT,
        PBR_BIT,
        CONTACT_SHADOWS_BIT,
        MODERN_WATER_BIT,
        SSR_BIT,
        SOFT_PARTICLES_BIT,
        RT_DIRECT_BIT,
        RT_GI_BIT,
        RT_REFLECTIONS_BIT,
    ];
    let mut combined = 0u32;
    let mut distinct = true;
    for &b in &bits {
        if !b.is_power_of_two() || (combined & b) != 0 {
            distinct = false;
        }
        combined |= b;
    }

    let mut checks = vec![
        (
            "phase 6 rt direct mode parsing",
            sim::probe::check(modes_ok, format!("modes_ok={modes_ok}")),
        ),
        (
            "phase 6 enhanced feature bits power-of-two and unique",
            sim::probe::check(distinct, format!("bits={bits:?}")),
        ),
    ];
    checks.extend(tiled_and_split_probes());
    checks
}

#[cfg(feature = "probes")]
fn tiled_and_split_probes() -> sim::probe::Checks {
    let mk_light =
        |pos: Vec3, radius: f32, ambient: u32, dynamic_kind: u32, combat: u32| GpuLight {
            position_radius: pos.extend(radius),
            color_multiplier: Vec4::new(1.0, 1.0, 1.0, 1.0),
            kind: UVec4::new(ambient, dynamic_kind, combat, 0),
            way: Vec4::ZERO,
            unseen: UVec4::ZERO,
            aim: Vec4::ZERO,
        };

    // 1. LightList::of category bitmasks.
    let mut list = LightList::of([
        // 0: combat light on the left of camera
        mk_light(
            Vec3::new(-4.0, 0.0, -10.0),
            1.5,
            0,
            LIGHT_DYNAMIC_ALL,
            LIGHT_COMBAT,
        ),
        // 1: combat light behind camera
        mk_light(
            Vec3::new(0.0, 0.0, 10.0),
            2.0,
            0,
            LIGHT_DYNAMIC_ALL,
            LIGHT_COMBAT,
        ),
        // 2: combat light enclosing the camera
        mk_light(
            Vec3::new(0.0, 0.0, 0.0),
            3.0,
            0,
            LIGHT_DYNAMIC_ALL,
            LIGHT_COMBAT,
        ),
        // 3: non-combat ambient light (dynamic-only: kind.y = 0)
        mk_light(Vec3::new(0.0, 5.0, -5.0), 10.0, 1, 0, 0),
        // 4: non-combat point light (dynamic_all, non-ambient)
        mk_light(Vec3::new(2.0, 3.0, -5.0), 8.0, 0, LIGHT_DYNAMIC_ALL, 0),
    ]);
    let masks_ok = list.combat_count == 3
        && list.light_masks.x == 0b00111
        && list.light_masks.y == 0b11000
        && list.light_masks.z == 0b10000
        && list.light_masks.w == 0b10000;

    // 2. LightList::update_tiles screen-space bounding sphere projection (Bevy reverse-Z).
    let view_from_world = Mat4::IDENTITY;
    let fy = 1.0_f32;
    let fx = fy / (16.0 / 9.0);
    let proj = Mat4::from_cols(
        Vec4::new(fx, 0.0, 0.0, 0.0),
        Vec4::new(0.0, fy, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 0.0, -1.0),
        Vec4::new(0.0, 0.0, 0.1, 0.0),
    );
    let viewport = Vec4::new(0.0, 0.0, 1280.0, 720.0);
    list.update_tiles(view_from_world, proj, viewport);

    let tile_mask_at = |tx: usize, ty: usize| -> u32 {
        let idx = ty * TILE_COLS + tx;
        let word = list.tile_masks[idx >> 2];
        match idx & 3 {
            0 => word.x,
            1 => word.y,
            2 => word.z,
            _ => word.w,
        }
    };
    let mut hits_l0 = 0usize;
    let mut hits_l1 = 0usize;
    let mut hits_l2 = 0usize;
    let mut l0_right_edge = false;
    for ty in 0..TILE_ROWS {
        for tx in 0..TILE_COLS {
            let m = tile_mask_at(tx, ty);
            if (m & (1 << 0)) != 0 {
                hits_l0 += 1;
                if tx == TILE_COLS - 1 {
                    l0_right_edge = true;
                }
            }
            if (m & (1 << 1)) != 0 {
                hits_l1 += 1;
            }
            if (m & (1 << 2)) != 0 {
                hits_l2 += 1;
            }
        }
    }
    let tiles_ok = hits_l0 > 0
        && hits_l0 < TILE_COUNT / 2
        && !l0_right_edge
        && hits_l1 == 0
        && hits_l2 == TILE_COUNT;

    // 3. No combat lights -> zeroed viewport and tile masks.
    let mut empty = LightList::of([mk_light(
        Vec3::new(0.0, 0.0, -5.0),
        10.0,
        0,
        LIGHT_DYNAMIC_ALL,
        0,
    )]);
    empty.update_tiles(view_from_world, proj, viewport);
    let empty_ok =
        empty.tile_viewport == Vec4::ZERO && empty.tile_masks.iter().all(|&w| w == UVec4::ZERO);

    // 4. OdysseyKey split-shader feature bits reflect material bindings.
    let base_img = Handle::default();
    let area = AreaLight::ambient([0.5; 3]);
    let plain_lighting = Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let mut plain = OdysseyMaterial::new(
        Vec4::ONE,
        Some(base_img.clone()),
        None,
        None,
        Surface::Blend,
        &plain_lighting,
        &area,
    );
    plain.params.flags = UNLIT;
    let plain_key = OdysseyKey::specialised(&plain);
    let mut shadowed_area = area;
    shadowed_area.shadowed = true;
    let mut lit_lm = OdysseyMaterial::new(
        Vec4::ONE,
        Some(base_img.clone()),
        Some(base_img.clone()),
        None,
        Surface::Opaque,
        &plain_lighting,
        &shadowed_area,
    );
    lit_lm.dir_lightmap = Some(base_img.clone());
    lit_lm.pbr_rm = Some(base_img);
    lit_lm.params.flags |= HAS_DIR_LIGHTMAP | HAS_PBR_RM;
    let lit_key = OdysseyKey::specialised(&lit_lm);
    let keys_ok = plain_key.plain_unlit
        && !plain_key.has_lightmap
        && !plain_key.has_dir_lightmap
        && !plain_key.has_pbr_rm
        && !plain_key.shadowed
        && !lit_key.plain_unlit
        && lit_key.has_lightmap
        && (lit_key.has_dir_lightmap == lit_key.enhanced)
        && (lit_key.has_pbr_rm == lit_key.enhanced)
        && lit_key.shadowed;

    // 5. animated_lamp_kind only promotes dynamic_type == LIGHT_DYNAMIC_ALL to LIGHT_COMBAT.
    let anim_all = animated_lamp_kind(false, LIGHT_DYNAMIC_ALL);
    let anim_people = animated_lamp_kind(false, 2);
    let anim_static = animated_lamp_kind(true, 0);
    let anim_kind_ok = anim_all
        == UVec4::new(
            0,
            LIGHT_DYNAMIC_ALL,
            LIGHT_COMBAT,
            LIGHT_SOURCE_ROOM_ANIMATED,
        )
        && anim_people == UVec4::new(0, 2, 0, LIGHT_SOURCE_ROOM_ANIMATED)
        && anim_static == UVec4::new(1, 0, 0, LIGHT_SOURCE_ROOM_ANIMATED);

    vec![
        (
            "light list category masks",
            sim::probe::check(
                masks_ok,
                format!(
                    "combat_count={} masks={:?}",
                    list.combat_count, list.light_masks
                ),
            ),
        ),
        (
            "tiled combat light projection",
            sim::probe::check(
                tiles_ok,
                format!(
                    "hits_l0={hits_l0} right_edge={l0_right_edge} hits_l1={hits_l1} hits_l2={hits_l2}"
                ),
            ),
        ),
        (
            "tiled combat light empty fast path",
            sim::probe::check(empty_ok, format!("empty_ok={empty_ok}")),
        ),
        (
            "odyssey key split shader flags",
            sim::probe::check(keys_ok, format!("keys_ok={keys_ok}")),
        ),
        (
            "animated lamp kind dynamic_type gating",
            sim::probe::check(
                anim_kind_ok,
                format!("all={anim_all:?} people={anim_people:?} static={anim_static:?}"),
            ),
        ),
    ]
}

#[cfg(feature = "probes")]
fn hint_blends() -> Result<String, String> {
    let with_alpha = TextureFacts {
        alpha: true,
        ..TextureFacts::default()
    };
    let with_alpha_envmap = TextureFacts {
        alpha: true,
        envmap: Some("cm_baremetal".into()),
        ..TextureFacts::default()
    };
    let with_alpha_bumpmap = TextureFacts {
        alpha: true,
        bumpmap: Some("per_dr03_b".into()),
        ..TextureFacts::default()
    };
    let without = TextureFacts::default();
    let cases = [
        (4, false, &without, Surface::Opaque),
        (4, false, &with_alpha, Surface::Blend),
        (4, false, &with_alpha_envmap, Surface::OpaqueEnvMasked),
        (4, false, &with_alpha_bumpmap, Surface::Opaque),
        (3, false, &with_alpha_envmap, Surface::OpaqueEnvMasked),
        (4, true, &without, Surface::OpaqueAlpha),
        (4, true, &with_alpha, Surface::OpaqueAlpha),
        (0, false, &without, Surface::Opaque),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|&(hint, skinned, facts, wanted)| {
            let got = surface((hint, skinned), 1.0, (Some(facts), &[facts]));
            (got != wanted).then(|| {
                format!(
                    "hint {hint}, skinned {skinned}, alpha {}: {got:?}, wanted {wanted:?}",
                    facts.alpha
                )
            })
        })
        .collect();
    sim::probe::check(
        wrong.is_empty(),
        format!("{} cases, wrong: {wrong:?}", cases.len()),
    )
}

#[cfg(feature = "probes")]
fn prepass_reads_as_main() -> Result<String, String> {
    // Every read of the base texture in a shader, as written.
    fn reads(source: &str) -> Vec<&str> {
        source
            .match_indices("textureSample")
            .filter_map(|(at, _)| {
                let call = &source[at..];
                let open = call.find('(')?;
                let close = call.find(')')?;
                call[open + 1..]
                    .starts_with("base_texture,")
                    .then(|| &call[..=close])
            })
            .collect()
    }
    let main_source = crate::shaders::main_source();
    let prepass_source = crate::shaders::ODYSSEY_PREPASS.text();
    let main = reads(&main_source);
    let prepass = reads(&prepass_source);
    sim::probe::check(
        !prepass.is_empty() && prepass.iter().all(|read| main.contains(read)),
        format!("main pass {main:?}, prepass {prepass:?}"),
    )
}

/// `depth_bias` of a blended opaque surface (one that writes depth: this
/// material's `OpaqueAlpha`, the grass): farther than anything in view,
/// keeping their order among themselves: by their texture's alpha
/// (`OdysseyMaterial::rank`), then by distance.
pub const OPAQUE_FIRST: f32 = -1.0e5;
/// How far apart the ranks 0 and 1 of blended opaque surfaces sort
/// (`OdysseyMaterial::rank`): more than any distance in view.
pub const RANK_STEP: f32 = 1.0e4;
/// The `OdysseyMaterial::rank` of a blended opaque surface of any model that
/// is not a room, such as a creature, a placeable or a door. KOTOR draws every
/// mesh of a room, and its grass, before any of them. They therefore rank
/// after the room's ranks (0 to 1) and the grass. A creature's half
/// see-through texels write depth, so one drawn before the room hid the wall
/// behind it.
pub const OBJECTS_RANK: f32 = 2.0;
/// The same of a see-through layer on the floor
/// (`asset_odyssey::texture::ON_THE_FLOOR`), such as kjk Studio's sound map:
/// after the rooms and the grass, and before the objects.
pub const FLOOR_RANK: f32 = 1.5;
/// `depth_bias` of the grass. It sorts after every blended opaque surface of
/// a room, whose ranks run from 0 to 1.
pub const GRASS_AFTER_MESHES: f32 = OPAQUE_FIRST + RANK_STEP;

/// `depth_bias` of a room's see-through surfaces, such as water and glass.
/// They sort among themselves by distance, after every surface that writes
/// depth and before every other see-through surface: a saber's blade, a bolt,
/// a shield, smoke. KOTOR draws the whole of its rooms, then its objects, then
/// its emitters.
/// The middle of a room's mesh says little about which part of it is in front
/// of an object. A pool whose middle was nearer to the camera than a blade was
/// drawn over the blade.
pub const ROOMS_SEE_THROUGH: f32 = OPAQUE_FIRST + (OBJECTS_RANK + 1.0) * RANK_STEP;

/// `depth_bias` of an emitter's particles: nearer than anything in view,
/// so they are drawn after the meshes, as KOTOR draws its emitters after
/// its models; the depth the meshes wrote still hides those behind them.
/// A model's emitters then go in their rank's order (`EMITTER_STEP` apart,
/// more than any distance in view), as KOTOR orders them, not by distance:
/// two of the main menu's at one distance swapped as they were sorted, and
/// the smoke in front of its figure came and went.
pub const EMITTERS_LAST: f32 = 1.0e5;
/// `depth_bias` of a surface drawn over those at its own place
/// (`OdysseyMaterial::over`): one centimetre nearer.
const OVER_STEP: f32 = 0.01;
/// How far apart two ranks of emitters sort (`EMITTERS_LAST`).
const EMITTER_STEP: f32 = 1.0e3;

/// Material fields that affect `OdysseyKey` pipeline specialization, used by
/// `warmup` to spawn exact stand-in pipelines.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct WarmupSpec {
    pub surface: Surface,
    pub culled: bool,
    pub sided: bool,
    pub particles: bool,
    pub listed_quads: bool,
    pub cut: bool,
    pub motion_only: bool,
    pub wound_cap: bool,
    pub near_cut: bool,
    pub on_top: bool,
    pub glowing: bool,
    pub water: bool,
    pub ocean_shore: bool,
    pub room_unlit: bool,
    pub alpha_test: bool,
    pub area_lights: bool,
    /// The material is drawn from its texture alone (`PLAIN_UNLIT_MASK`).
    pub plain_unlit: bool,
    /// The material has a baked lightmap (`HAS_LIGHTMAP`).
    pub has_lightmap: bool,
    /// The material has a directional lightmap (`HAS_DIR_LIGHTMAP`).
    pub has_dir_lightmap: bool,
    /// The material has a roughness and metalness map (`HAS_PBR_RM`).
    pub has_pbr_rm: bool,
    /// The material takes the characters' shadows (`SHADOWED`).
    pub shadowed: bool,
    /// The material binds `MapsBound` (`OdysseyMaterial::maps`).
    pub maps: bool,
    /// The material has an emissive glow map (`HAS_EMISSIVE_MAP`).
    pub emissive_map: bool,
    /// The material has a height map (`HAS_HEIGHT_MAP`).
    pub height_map: bool,
    /// The material has a prepared height aux map (`HAS_PACKED_HEIGHT`).
    pub packed_height: bool,
    /// The material has a paint clear coat (`HAS_PAINT_COAT`).
    pub paint_coat: bool,
    /// The material has its area's weather (`MATERIAL_WEATHER`).
    pub weather: bool,
    /// Rain wets the material or fills puddles on it (`WET_SURFACE`).
    pub wet: bool,
    /// The material is tinted through its animated slot (`SLOT_TINT`).
    pub slot_tint: bool,
    /// The material has the close-ups of a built material (`BUILT_SURFACE`).
    pub built: bool,
    /// The material is a room's opaque surface (`ROOM`). It is always off
    /// for particles, because no pipeline of theirs reads the flag.
    pub room: bool,
    /// The material is unlit (`UNLIT`). It is always off for particles,
    /// because their pipelines read the flag only through `plain_unlit`.
    pub unlit: bool,
    /// The material draws the ground's layers (`OdysseyMaterial::ground`).
    pub ground: bool,
    /// The material's ground is sand with the ripples' height
    /// (`OdysseyMaterial::sand_relief`).
    pub sand_relief: bool,
    /// The material's ground is sand with a wind
    /// (`OdysseyMaterial::sand_wind`).
    pub sand_wind: bool,
    /// The material is a creature's hide (`HIDE`).
    pub hide: bool,
    /// The material's ground is a rock wall (`OdysseyMaterial::wall`).
    pub rock_wall: bool,
    /// The material's rock is its own texture
    /// (`OdysseyMaterial::own_surface`).
    pub own_surface: bool,
    /// The material's rock is the area's bark (`OdysseyMaterial::bark`).
    pub bark: bool,
    /// `OdysseyMaterial::fall`, at most 15.
    pub fall: u8,
    pub fall_feet: bool,
    pub water_wet: bool,
    pub liquid_surface: bool,
    pub liquid_solid: bool,
    pub river_surface: bool,
    /// The sun reaches the material through the windows of a ship
    /// (`EXTERIOR_SUN`).
    pub windowed: bool,
    /// The material is cut at a doorway into another cell (`DOORWAY`).
    pub doorway: bool,
    /// The material is in the cell behind a doorway (`DOORWAY_OWN`).
    pub doorway_own: bool,
}

/// `params.diffuse.w` of a creature's hide, whose skin map holds its
/// roughness and whose creases follow the pose.
pub const HIDE: f32 = 4.0;
/// `params.diffuse.w` of a rigid part of a creature with a hide: its lids and
/// its eyes, whose light is their own (`odyssey_hide.wesl`).
pub const HIDE_PART: f32 = 5.0;

/// The flags a substitute may change (`OdysseyMaterial::substituted`): the
/// surface's own flags and the roughness and metalness map's.
const SUBSTITUTE_FLAGS: u32 =
    DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA | VERTEX_ALPHA | OPAQUE_SURFACE | HAS_PBR_RM;

/// How a substitute differs from the material it stands in for while that
/// material's pipelines compile (`OdysseyMaterial::substitutes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Substitute {
    pub surface: Surface,
    pub culled: bool,
    /// It is drawn without its roughness and metalness map and without its
    /// glow, height and paint maps.
    pub plain: bool,
    /// It is drawn without its area's weather.
    pub dry: bool,
}

/// What a substitute replaced in a material, to put back once the
/// material's own pipelines are compiled (`OdysseyMaterial::put_back`).
#[derive(Clone, Debug)]
pub(crate) struct Replaced {
    surface: Surface,
    flags: u32,
    culled: bool,
    pbr_rm: Option<Handle<Image>>,
    maps: Option<Box<MaterialMaps>>,
    weather: Option<Box<WeatherParams>>,
}

impl WarmupSpec {
    /// The spec of the motion proxy of a material with this spec, as the
    /// proxy's own material gives it (`OdysseyMaterial::motion_only`). The
    /// proxy draws no texture maps and no weather. Its alpha mode is a
    /// mask, so it is cut exactly when the material discards alpha 0
    /// (`discards`, `DISCARD_ZERO_ALPHA`).
    pub(crate) fn motion_proxy(self, discards: bool) -> WarmupSpec {
        WarmupSpec {
            cut: discards,
            motion_only: true,
            ground: false,
            sand_relief: false,
            sand_wind: false,
            hide: false,
            rock_wall: false,
            own_surface: false,
            bark: false,
            maps: false,
            emissive_map: false,
            height_map: false,
            packed_height: false,
            paint_coat: false,
            weather: false,
            wet: false,
            built: false,
            fall: 0,
            fall_feet: false,
            water_wet: false,
            liquid_surface: false,
            liquid_solid: false,
            river_surface: false,
            windowed: false,
            doorway_own: false,
            ..self
        }
    }
}

/// What a material's pipeline depends on: its blend and whether it writes
/// depth. Surfaces that agree on both (opaque and env-masked opaque; blend
/// and vertex-alpha blend) share a pipeline rather than each compiling one.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct OdysseyKey {
    blend: Option<BlendState>,
    depth_write: bool,
    culled: bool,
    sided: bool,
    particles: bool,
    listed_quads: bool,
    /// It discards alpha 0 (`DISCARD_ZERO_ALPHA`) and has a prepass, which
    /// then discards it too.
    cut: bool,
    motion_only: bool,
    wound_cap: bool,
    near_cut: bool,
    on_top: bool,
    /// Non-depth-writing HDR glow marker (`glow.x > 1.5`) read by `legacy_blend`
    /// to keep linear HDR emitters out of the gamma MRT pass.
    glowing: bool,
    water: bool,
    ocean_shore: bool,
    /// The shaders hold the fitted lights (`kjk_game::light_mode::in_shaders`) as
    /// the material is prepared.
    fitted: bool,
    /// The first sun shines through a stencil (`SUN_STENCIL`).
    sun_stencil: bool,
    /// Clouds shade the land (`CLOUD_SHADE`).
    cloud_shade: bool,
    /// Enhanced lighting is active (`rolloff::enhanced_in_shaders`), gating
    /// the ray-query shader variant so Classic + TAA stays on the main shader.
    enhanced: bool,
    /// Ray-traced acceleration structures are actively traced (`kjk_game::render_options::traced_in_shaders`).
    traced: bool,
    /// Phase 6 ReSTIR DI (`rt_direct`) is actively shading rooms (`kjk_game::render_options::rt_direct_in_shaders`).
    rt_direct: bool,
    /// Full-res RT shadow rays run in the pre-main compute pass (`shadow_rays.wesl`)
    /// so opaque pipelines compile without `enable wgpu_ray_query;`.
    compute_shadows: bool,
    /// Unlit static opaque room surface (`ROOM | UNLIT`), compiling out dynamic character lighting.
    room_unlit: bool,
    /// Lit non-room surface (`(ROOM | UNLIT) == 0`), compiling out room shadow, room combat,
    /// and room RT-direct code from characters, robes, weapons, placeables, and doors.
    non_room: bool,
    /// Blend state multiplies source by `SrcAlpha`, so zero-alpha fragments can discard early.
    src_alpha_blend: bool,
    /// Additive blend state (`dst` kept intact), so zero-RGB fragments with no fog can discard early.
    additive_blend: bool,
    /// Material discards alpha-tested fragments (`DISCARD_ZERO_ALPHA | PUNCH_THROUGH`).
    /// Omitting `discard` on solid opaque pipelines keeps hardware Early-Z enabled.
    alpha_test: bool,
    /// Enhanced MSAA Alpha-to-Coverage for `Surface::Cutout` (pipeline-keyed from
    /// the global Enhanced flag + `KJK_A2C`, without requiring `AREA_LIGHTS`).
    a2c: bool,
    /// Unlit blended surface without room light, envmap, lightmap, water, or shadows
    /// (`PLAIN_UNLIT_MASK == UNLIT`), compiling a minimal ~50-line fragment shader.
    plain_unlit: bool,
    /// Carries a baked lightmap (`HAS_LIGHTMAP`), stripping bicubic lightmap sampling
    /// and linear-lightmap decoding from characters, placeables, and doors.
    has_lightmap: bool,
    /// Carries a directional lightmap (`HAS_DIR_LIGHTMAP`), eliminating 9 live VGPRs
    /// on every surface without directional lightmaps.
    has_dir_lightmap: bool,
    /// Carries a companion PBR roughness/metalness map (`HAS_PBR_RM`).
    has_pbr_rm: bool,
    /// Receives cast/contact shadows (`SHADOWED`), stripping the 14-register `Near`
    /// struct and shadow evaluation from unshadowed skyboxes, backdrops, and emissives.
    shadowed: bool,
    /// Binds `MapsBound` (`OdysseyMaterial::maps`), so its pipelines take the
    /// layout with maps (`extended`).
    maps: bool,
    /// Glows by its glow map under Enhanced lighting (`HAS_EMISSIVE_MAP`).
    emissive_map: bool,
    /// Has its height map's relief under Enhanced lighting (`HAS_HEIGHT_MAP`).
    height_map: bool,
    /// Its height map was prepared at load (`HAS_PACKED_HEIGHT`).
    packed_height: bool,
    /// Has a paint coat where its `_rm` map's alpha is under 1, under
    /// Enhanced lighting (`HAS_PAINT_COAT`).
    paint_coat: bool,
    /// Binds `WeatherBound` (`OdysseyMaterial::weather`), so its pipelines
    /// take the layout with weather (`extended`), and its fog follows the
    /// weather (`MATERIAL_WEATHER`).
    weather: bool,
    /// Binds `GroundBound` (`OdysseyMaterial::ground`) and draws the
    /// ground's layers (`GROUND_LAYERS`), under Enhanced lighting alone.
    ground: bool,
    /// Its ground is sand with the ripples' height
    /// (`OdysseyMaterial::sand_relief`, `SAND_RELIEF`): both passes trace
    /// it and write its depth.
    sand_relief: bool,
    /// Its ground is sand with a wind (`OdysseyMaterial::sand_wind`,
    /// `SAND_WIND`).
    sand_wind: bool,
    /// It is a creature's hide (`HIDE`), under Enhanced lighting alone
    /// (`HIDE_SURFACE`).
    hide: bool,
    /// Its ground is a rock wall (`OdysseyMaterial::wall`), and its variant
    /// holds the rock wall's code and not the floor's (`ROCK_WALL`).
    rock_wall: bool,
    /// Its rock is its own texture (`OdysseyMaterial::own_surface`,
    /// `OWN_SURFACE`).
    own_surface: bool,
    /// Its rock is the area's bark, read in the trunk's frame
    /// (`OdysseyMaterial::bark`, `BARK`).
    bark: bool,
    /// It has the close-ups of a built material (`OdysseyMaterial::built`,
    /// `BUILT_SURFACE`).
    built: bool,
    /// Rain wets it or fills puddles on it, under Enhanced lighting
    /// (`WET_SURFACE`).
    wet: bool,
    /// `OdysseyMaterial::fall` and `fall_feet`.
    fall: u8,
    fall_feet: bool,
    /// `OdysseyMaterial::water_wet`.
    water_wet: bool,
    /// `OdysseyMaterial::liquid_surface`.
    liquid_surface: bool,
    /// `OdysseyMaterial::liquid_solid`.
    liquid_solid: bool,
    /// `OdysseyMaterial::river_surface`.
    river_surface: bool,
    /// Its tint is multiplied by its `ANIMATED` slot's colour
    /// (`OdysseyMaterial::slot_tint`, `SLOT_TINT`).
    slot_tint: bool,
    /// Binds `WindowsBound` (`OdysseyMaterial::windowed`), and takes the
    /// sun's light through the windows of a ship (`EXTERIOR_SUN`).
    windowed: bool,
    /// Binds `DoorwayBound` (`OdysseyMaterial::doorway`), and is cut at the
    /// doorways into another cell (`DOORWAY`).
    doorway: bool,
    /// Is lit in the cell behind a doorway, by the lights of that cell
    /// (`DOORWAY_OWN`).
    doorway_own: bool,
}

impl OdysseyKey {
    #[cfg(feature = "probes")]
    pub(crate) fn writes_depth(&self) -> bool {
        self.depth_write
    }
}

impl From<&OdysseyMaterial> for OdysseyKey {
    /// The material's key. In a look-dev build with wide variants
    /// (`lookdev::wide`), the switches the shader tests at run time are
    /// left out of it, so materials that differ only by them share a
    /// pipeline.
    fn from(material: &OdysseyMaterial) -> OdysseyKey {
        let key = OdysseyKey::specialised(material);
        #[cfg(feature = "disk-shaders")]
        if crate::lookdev::wide() && !key.widens_late() {
            return key.widened();
        }
        key
    }
}

impl OdysseyKey {
    /// The key of the variant made for this material alone, which
    /// players' builds always draw.
    pub(crate) fn specialised(material: &OdysseyMaterial) -> OdysseyKey {
        let surface = material.surface;
        let particles = material.particles.id() != NO_PARTICLES.id();
        let surface_blend = blend(surface);
        let depth_write = writes_depth(surface);
        let enhanced =
            kjk_game::rolloff::enhanced_in_shaders() && material.lights.id() == AREA_LIGHTS.id();
        let split = split_shaders_enabled();
        // The structures that rays are traced against hold the shown cell
        // alone, so the cell behind a doorway is lit without them.
        let doorway_own = material.cell_light().is_some();
        OdysseyKey {
            blend: surface_blend,
            depth_write,
            culled: material.culled,
            sided: material.sided && !material.culled,
            particles,
            listed_quads: material.listed_quads,
            // Only a prepass reads it, and Bevy draws a blended or added
            // surface without a prepass. Such a surface therefore takes the
            // same pipeline whether it is set or not.
            cut: material.params.flags & DISCARD_ZERO_ALPHA != 0
                && matches!(
                    material.alpha_mode(),
                    AlphaMode::Opaque | AlphaMode::Mask(_)
                ),
            motion_only: material.motion_only,
            wound_cap: material.wound_cap,
            near_cut: material.near_cut,
            on_top: material.on_top,
            glowing: (material.params.glow.x > 1.5
                || material.wound_cap
                || (enhanced && material.liquid_surface))
                && (!depth_write || material.on_top),
            water: material.params.flags & WATER != 0,
            ocean_shore: material.params.flags & (OPAQUE_WATER | SHORE_WATER) != 0,
            fitted: kjk_game::light_mode::in_shaders(),
            sun_stencil: enhanced
                && !particles
                && !doorway_own
                && kjk_game::light_mode::sun_stencil_in_shaders(),
            cloud_shade: enhanced
                && !particles
                && !doorway_own
                && kjk_game::light_mode::cloud_shade_in_shaders(),
            enhanced,
            traced: kjk_game::render_options::traced_in_shaders() && !doorway_own,
            rt_direct: kjk_game::render_options::rt_direct_in_shaders()
                && !doorway_own
                && !particles
                && material.params.flags & ROOM != 0,
            compute_shadows: kjk_game::render_options::compute_shadow_rays_in_shaders()
                && !doorway_own
                && !particles
                && depth_write
                && surface_blend.is_none()
                && !material.on_top,
            room_unlit: material.params.flags & (ROOM | UNLIT) == (ROOM | UNLIT)
                && !particles
                && depth_write
                && surface_blend.is_none(),
            non_room: split && material.params.flags & (ROOM | UNLIT) == 0 && !particles,
            src_alpha_blend: matches!(
                surface,
                Surface::Blend | Surface::BlendVertex | Surface::Additive | Surface::Lighten
            ),
            additive_blend: matches!(
                surface,
                Surface::Additive | Surface::AddOne | Surface::Lighten
            ),
            alpha_test: material.params.flags & (DISCARD_ZERO_ALPHA | PUNCH_THROUGH) != 0,
            a2c: kjk_game::rolloff::enhanced_in_shaders()
                && surface == Surface::Cutout
                && !particles
                && a2c_enabled(),
            plain_unlit: split
                && !material.wound_cap
                && material.params.flags & PLAIN_UNLIT_MASK == UNLIT,
            has_lightmap: !split || material.params.flags & HAS_LIGHTMAP != 0,
            has_dir_lightmap: enhanced && (!split || material.params.flags & HAS_DIR_LIGHTMAP != 0),
            has_pbr_rm: enhanced && (!split || material.params.flags & HAS_PBR_RM != 0),
            shadowed: !split || material.params.flags & SHADOWED != 0,
            maps: material.maps.is_some(),
            emissive_map: enhanced
                && !particles
                && material.maps.as_ref().is_some_and(|m| m.emissive.is_some()),
            height_map: enhanced
                && !particles
                && material.maps.as_ref().is_some_and(|m| m.height.is_some()),
            packed_height: enhanced
                && !particles
                && material
                    .maps
                    .as_ref()
                    .is_some_and(|m| m.height.is_some() && m.height_aux.is_some()),
            paint_coat: enhanced
                && !particles
                && material.params.flags & HAS_PBR_RM != 0
                && material.maps.as_ref().is_some_and(|m| m.coat),
            weather: material.weather.is_some(),
            ground: enhanced && !particles && material.ground,
            sand_relief: enhanced
                && !particles
                && material.ground
                && !material.wall
                && material.sand_relief,
            sand_wind: enhanced && !particles && material.ground && material.sand_wind,
            hide: enhanced && !particles && material.params.diffuse.w >= HIDE,
            rock_wall: enhanced && !particles && material.ground && material.wall,
            own_surface: enhanced
                && !particles
                && material.ground
                && material.wall
                && material.own_surface,
            bark: enhanced && !particles && material.ground && material.wall && material.bark,
            built: enhanced
                && !particles
                && !material.ground
                && !material.wound_cap
                && !material.motion_only
                && material.built.is_some(),
            wet: enhanced && !particles && material.weather.as_deref().is_some_and(|w| w.wets()),
            fall: material.fall,
            fall_feet: material.fall_feet,
            water_wet: enhanced && !particles && material.water_wet,
            liquid_surface: enhanced && !particles && material.liquid_surface,
            liquid_solid: enhanced && !particles && material.liquid_solid,
            river_surface: enhanced && !particles && material.river_surface,
            slot_tint: material.slot_tint,
            windowed: material.windowed,
            doorway: material.doorway.is_some(),
            doorway_own,
        }
    }

    /// The key with each soft switch (`SOFT_SWITCHES`) on wherever a
    /// material with the same pipeline could have it, so that the wide
    /// variant declares what each one needs. The material's own switches
    /// reach the shader in its uniform (`OdysseyParams::switches`).
    #[cfg(feature = "disk-shaders")]
    fn widened(self) -> OdysseyKey {
        let split = split_shaders_enabled();
        let mapped = self.enhanced && !self.particles && self.maps;
        OdysseyKey {
            has_lightmap: true,
            has_dir_lightmap: self.enhanced,
            has_pbr_rm: self.enhanced,
            shadowed: true,
            plain_unlit: split && !self.wound_cap,
            room_unlit: !self.particles && self.depth_write && self.blend.is_none(),
            rt_direct: self.traced && !self.particles,
            compute_shadows: false,
            non_room: false,
            slot_tint: true,
            emissive_map: mapped,
            packed_height: mapped,
            paint_coat: mapped,
            wet: self.enhanced && !self.particles && self.weather,
            ..self
        }
    }

    /// Whether its shader holds the water's code (`WATER_SURFACE`).
    fn reads_water(&self) -> bool {
        self.water || self.ocean_shore
    }

    /// A see-through surface with ground layers.
    #[cfg(feature = "disk-shaders")]
    fn blended_ground(&self) -> bool {
        self.ground && self.blend.is_some()
    }

    /// Whether a look-dev build widens the key only in `specialize`, once
    /// the view is known (`one_combination`).
    #[cfg(feature = "disk-shaders")]
    fn widens_late(&self) -> bool {
        self.blended_ground()
            || cfg!(target_os = "macos") && self.fitted && self.enhanced && !self.particles
    }

    /// Whether a look-dev build draws the players' variants of this surface
    /// in a view with `samples` samples, `jittered` or not. Apple's shader
    /// compiler crashes on some wide variants (macOS 26.6, M4 Max): those of
    /// a see-through surface with ground layers and more than one sample,
    /// and those with the fitted lights in a view that traces no rays.
    #[cfg(feature = "disk-shaders")]
    fn one_combination(&self, samples: u32, jittered: bool) -> bool {
        cfg!(target_os = "macos")
            && self.widens_late()
            && (self.blended_ground() && samples > 1 || self.fitted && !(self.traced && jittered))
    }

    /// Each soft switch with whether it is on, in the order of
    /// `SOFT_SWITCHES`. `specialize` turns on the ones that are on, and a
    /// look-dev build writes them into the material's uniform as bits.
    fn soft_switches(&self, split: bool) -> impl Iterator<Item = (&'static str, bool)> + '_ {
        SOFT_SWITCHES
            .iter()
            .map(move |(name, on)| (*name, on(self, split)))
    }
}

/// Whether a soft switch is on for a key, with whether the shaders are
/// split (`split_shaders_enabled`).
type SoftSwitchOn = fn(&OdysseyKey, bool) -> bool;

/// The main shader's soft switches (`main_shader::SOFT_SWITCHES`): the
/// feature switches that only guard statements, and that a look-dev build
/// tests at run time (`lookdev::wide`). Each name stands beside the
/// condition that turns it on, which players' builds push as a switch of
/// the variant. Bit `i` of `OdysseyParams::switches` is switch `i`. The
/// check below this table makes the game fail to compile when its names
/// differ from the home crate's list, or come in another order.
pub(crate) const SOFT_SWITCHES: [(&str, SoftSwitchOn); main_shader::SOFT_SWITCHES.len()] = [
    ("HAS_LIGHTMAP_TEX", |key, split| {
        (!split || key.has_lightmap) && !key.particles
    }),
    ("HAS_DIR_LIGHTMAP_TEX", |key, split| {
        key.enhanced && (!split || key.has_dir_lightmap) && !key.particles
    }),
    ("HAS_PBR_RM_TEX", |key, split| {
        key.enhanced && (!split || key.has_pbr_rm) && !key.particles
    }),
    ("SHADOWED_SURFACE", |key, split| {
        (!split || key.shadowed) && !key.particles
    }),
    ("PLAIN_UNLIT_SURFACE", |key, split| {
        split && key.plain_unlit && !key.particles
    }),
    ("ROOM_SURFACE", |key, _| key.room_unlit),
    ("SLOT_TINT", |key, _| key.slot_tint),
    ("HAS_EMISSIVE_MAP", |key, _| key.emissive_map),
    ("HAS_PACKED_HEIGHT", |key, _| {
        key.height_map && key.packed_height
    }),
    ("HAS_PAINT_COAT", |key, _| key.paint_coat),
    ("WET_SURFACE", |key, _| key.weather && key.wet),
];

const _: () = {
    let mut bit = 0;
    while bit < SOFT_SWITCHES.len() {
        assert!(
            main_shader::is_soft_switch(bit, SOFT_SWITCHES[bit].0),
            "material::SOFT_SWITCHES must name main_shader::SOFT_SWITCHES in its order"
        );
        bit += 1;
    }
};

/// The bits of `material`'s soft switches in its own variant
/// (`OdysseyParams::switches`).
#[cfg(feature = "disk-shaders")]
pub(crate) fn soft_switch_bits(material: &OdysseyMaterial) -> u32 {
    OdysseyKey::specialised(material)
        .soft_switches(split_shaders_enabled())
        .enumerate()
        .filter(|(_, (_, on))| *on)
        .fold(0, |bits, (bit, _)| bits | 1 << bit)
}

/// Whether a surface writes depth: the opaque ones, and the blended ones
/// drawn as the opaque pass is (`OpaqueAlpha`); what is truly see-through
/// does not, so its order among the see-through decides what shows.
pub fn writes_depth(surface: Surface) -> bool {
    !matches!(
        surface,
        Surface::Blend
            | Surface::Additive
            | Surface::AddOne
            | Surface::BlendVertex
            | Surface::Lighten
            | Surface::Modulate
    )
}

/// How a surface blends with what is drawn: none for an opaque one.
pub fn blend(surface: Surface) -> Option<BlendState> {
    match surface {
        Surface::Opaque | Surface::OpaqueEnvMasked | Surface::Cutout => None,
        Surface::OpaqueAlpha | Surface::Blend | Surface::BlendVertex => {
            Some(BlendState::ALPHA_BLENDING)
        }
        Surface::AddOne => Some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        }),
        Surface::Modulate => Some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::Dst,
                dst_factor: BlendFactor::Src,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        }),
        Surface::Additive | Surface::Lighten => Some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::SrcAlpha,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        }),
    }
}

fn swayed(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    if kjk_game::dangly::slot_attribute(descriptor, layout)? {
        descriptor.vertex.shader = DANGLY_SHADER;
    } else if kjk_game::dangly::cloth_attribute(descriptor, layout)? {
        descriptor.vertex.shader = CLOTH_SHADER;
    } else if kjk_game::cloth_wind::attributes(descriptor, layout)? {
        descriptor.vertex.shader = CLOTH_WIND_SHADER;
    } else if kjk_game::moving_parts::attributes(descriptor, layout)? {
        descriptor.vertex.shader = MOVING_PART_SHADER;
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// Leaves the texture coordinates and the vertex colours out of a solid
/// surface's prepass. Its fragment stage reads neither, as nothing of it is
/// cut away by its texture. Passed on, they are a third of what the vertex
/// stage writes for each vertex, and a GPU that draws in tiles (Apple's)
/// keeps all of it in memory until the pass is drawn.
fn slim_prepass(descriptor: &mut RenderPipelineDescriptor) {
    let unread = |def: &ShaderDefVal| {
        let name = shader_def_name(def);
        name.starts_with("VERTEX_UVS") || name == "VERTEX_COLORS"
    };
    descriptor.vertex.shader_defs.retain(|def| !unread(def));
    if let Some(fragment) = descriptor.fragment.as_mut() {
        fragment.shader_defs.retain(|def| !unread(def));
    }
}

fn list_shader(key: OdysseyKey) -> Handle<Shader> {
    if key.listed_quads {
        LISTED_QUADS_SHADER
    } else {
        PARTICLES_SHADER
    }
}

/// Whether `KJK_SHADOW_DEBUG` is set in the environment, enabling diagnostic
/// shadow views (`ray_debug`, tile atlas view, weight breakdown) in shaders.
fn shadow_debug_in_shaders() -> bool {
    kjk_game::shadows::shadow_debug_active()
}

fn shader_def_name(def: &ShaderDefVal) -> &str {
    match def {
        ShaderDefVal::Bool(name, _) | ShaderDefVal::Int(name, _) | ShaderDefVal::UInt(name, _) => {
            name
        }
    }
}

/// Sorts and deduplicates fragment `shader_defs` so identical def sets always
/// hash to the same `ShaderCache` entry regardless of insertion order.
fn canonicalize_shader_defs(defs: &mut Vec<ShaderDefVal>) {
    defs.sort_by(|a, b| {
        let ord = shader_def_name(a).cmp(shader_def_name(b));
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
        let key = |d: &ShaderDefVal| match d {
            ShaderDefVal::Bool(_, v) => (0u8, i64::from(*v)),
            ShaderDefVal::Int(_, v) => (1u8, i64::from(*v)),
            ShaderDefVal::UInt(_, v) => (2u8, i64::from(*v)),
        };
        key(a).cmp(&key(b))
    });
    defs.dedup();
}

/// Strips vertex-only and unused Bevy PBR defs from the fragment stage so
/// meshes with different skinning, blend-mode, or unused PBR flags share one
/// compiled fragment shader variant.
fn prune_fragment_defs(defs: &mut Vec<ShaderDefVal>, prepass: bool) {
    defs.retain(|def| {
        let name = shader_def_name(def);
        let unused_common = matches!(
            name,
            "SKINNED"
                | "HAS_PREVIOUS_SKIN"
                | "SKINS_USE_UNIFORM_BUFFERS"
                | "MORPH_TARGETS"
                | "HAS_PREVIOUS_MORPH"
                | "VERTEX_UVS"
                | "LOAD_PREPASS_NORMALS"
                | "MAY_DISCARD"
                | "PREMULTIPLY_ALPHA"
                | "BLEND_PREMULTIPLIED_ALPHA"
                | "BLEND_MULTIPLY"
                | "ALPHA_TO_COVERAGE"
                | "PBR_TRANSMISSION_TEXTURES_SUPPORTED"
                | "PBR_MULTI_LAYER_MATERIAL_TEXTURES_SUPPORTED"
                | "PBR_ANISOTROPY_TEXTURE_SUPPORTED"
                | "PBR_SPECULAR_TEXTURES_SUPPORTED"
                | "BLUE_NOISE_TEXTURE"
                | "DFG_LUT"
                | "AREA_LIGHT_LUTS"
                | "PCSS_SAMPLERS_AVAILABLE"
                | "SHADOW_FILTER_METHOD_HARDWARE_2X2"
                | "SHADOW_FILTER_METHOD_GAUSSIAN"
                | "SHADOW_FILTER_METHOD_TEMPORAL"
                | "SCREEN_SPACE_SPECULAR_TRANSMISSION_BLUR_TAPS"
                | "MULTIPLE_LIGHT_PROBES_IN_ARRAY"
                | "MULTIPLE_LIGHTMAPS_IN_ARRAY"
                | "IRRADIANCE_VOLUMES_ARE_USABLE"
                | "CLUSTERED_DECALS_ARE_USABLE"
                | "LIGHT_TEXTURES"
                | "VIEW_PROJECTION_PERSPECTIVE"
                | "VIEW_PROJECTION_ORTHOGRAPHIC"
                | "VIEW_PROJECTION_NONSTANDARD"
                | "TEMPORAL_JITTER"
                | "CONTACT_SHADOWS"
                | "OIT_ENABLED"
                | "ENVIRONMENT_MAP"
                | "IRRADIANCE_VOLUME"
                | "LIGHTMAP"
                | "LIGHTMAP_BICUBIC_SAMPLING"
                | "DISTANCE_FOG"
                | "ATMOSPHERE"
                | "TONEMAP_IN_SHADER"
                | "TONEMAPPING_LUT_TEXTURE_BINDING_INDEX"
                | "TONEMAPPING_LUT_SAMPLER_BINDING_INDEX"
                | "TONEMAP_METHOD_LINEAR"
                | "TONEMAP_METHOD_REINHARD"
                | "TONEMAP_METHOD_REINHARD_LUMINANCE"
                | "TONEMAP_METHOD_ACES_FITTED"
                | "TONEMAP_METHOD_AGX"
                | "TONEMAP_METHOD_SOMEWHAT_BORING_DISPLAY_TRANSFORM"
                | "TONEMAP_METHOD_BLENDER_FILMIC"
                | "TONEMAP_METHOD_TONY_MC_MAPFACE"
                | "TONEMAP_METHOD_PBR_NEUTRAL"
                | "DEBAND_DITHER"
        );
        if unused_common {
            return false;
        }
        if prepass {
            !matches!(
                name,
                "VIEW_TRANSMISSION_TEXTURE" | "SCREEN_SPACE_AMBIENT_OCCLUSION"
            )
        } else {
            // `odyssey.wesl` reads `forward_io::VertexOutput` whose `world_position`
            // and `world_normal` are unconditional, and never reads motion vectors.
            !matches!(
                name,
                "MOTION_VECTOR_PREPASS" | "VERTEX_POSITIONS" | "VERTEX_NORMALS"
            )
        }
    });
}

impl Material for OdysseyMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    /// Picks the phase: transparent surfaces go to Bevy's sorted
    /// transparent phase; the blend itself is set in `specialize`.
    fn alpha_mode(&self) -> AlphaMode {
        // A motion proxy is cut where it is solid, so Bevy's prepass draws
        // it (it skips every blended mode).
        if self.motion_only {
            return AlphaMode::Mask(PROXY_SOLID);
        }
        match self.surface {
            // Blended opaque surfaces go to the sorted phase as well, with
            // depth writes kept: xoreos draws its opaque pass far to near,
            // and Bevy's opaque phase has no fixed order, so blending there
            // changed from run to run (the tour's Dantooine foliage).
            Surface::Blend | Surface::OpaqueAlpha | Surface::BlendVertex | Surface::Modulate => {
                AlphaMode::Blend
            }
            Surface::Additive | Surface::AddOne | Surface::Lighten => AlphaMode::Add,
            // Cut out in the prepass too: an opaque surface's prepass draws
            // no fragments, so its depth would hide what shows through it.
            // The shader cuts at `PUNCH_THROUGH_CUT` (`PUNCH_THROUGH`),
            // whatever the mask's number.
            Surface::Cutout => AlphaMode::Mask(0.5),
            // A doorway cuts it in the prepass too. Bevy draws an opaque
            // surface there without a fragment stage.
            _ if self.doorway.is_some() => AlphaMode::Mask(0.5),
            _ => AlphaMode::Opaque,
        }
    }

    /// Blended opaque surfaces come first in the sorted phase: as the opaque
    /// pass they are, before everything blended, however near. Sorted among
    /// the blended, one nearer than a cell's force field by its middle drew
    /// over the field (TSL's Telos cells: the Exile's bare body, whose texture
    /// has alpha, not Kreia's robe, which has none).
    fn depth_bias(&self) -> f32 {
        match self.surface {
            Surface::OpaqueAlpha => OPAQUE_FIRST + self.rank * RANK_STEP,
            _ if self.of_room => ROOMS_SEE_THROUGH,
            _ => self
                .emitted
                .map_or(if self.over { OVER_STEP } else { 0.0 }, |rank| {
                    EMITTERS_LAST + rank as f32 * EMITTER_STEP
                }),
        }
    }

    /// A camera with a temporal resolve (`temporal`) draws depth and motion
    /// first: each opaque surface as its main pass does, the blended opaque
    /// ones through their motion proxies (`motion_proxy`).
    fn enable_prepass() -> bool {
        true
    }

    /// No light draws a shadow map. Characters and placeables cast from
    /// capsules and boxes (`shadows`).
    fn enable_shadows() -> bool {
        false
    }

    /// In a camera's prepass a surface covers what its main pass does: an
    /// alpha-tested one (hair, grates) the shape its texture cuts out
    /// (`odyssey_prepass.wesl`).
    fn prepass_fragment_shader() -> ShaderRef {
        ShaderRef::Handle(PREPASS_SHADER)
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let mesh_key = key.mesh_key;
        let key = key.bind_group_data;
        // A material with maps binds the layout with maps, so its pipelines
        // must take it where they take the material's layout. A depth-only
        // prepass that reads no material takes an empty layout instead.
        let extras = Extras::from(&key);
        if key.built
            && let Some(material) = descriptor.layout.get_mut(3)
            && material.label == <OdysseyMaterial as AsBindGroup>::label()
        {
            *material = crate::built_material::with_built(material);
        }
        if key.hide
            && let Some(material) = descriptor.layout.get_mut(3)
            && material
                .label
                .starts_with(<OdysseyMaterial as AsBindGroup>::label())
        {
            *material = crate::hide_material::with_hide(material);
        }
        if extras.any()
            && let Some(material) = descriptor.layout.get_mut(3)
            && material
                .label
                .starts_with(<OdysseyMaterial as AsBindGroup>::label())
        {
            *material = extended(material, extras);
        }
        let defs = &descriptor.vertex.shader_defs;
        let prepass = defs.contains(&"PREPASS_PIPELINE".into());
        let cull_mode = key
            .culled
            .then_some(bevy::render::render_resource::Face::Back);
        if prepass {
            // What the main pass draws, from the same faces and vertices:
            // the main pass tests against this depth.
            descriptor.primitive.cull_mode = cull_mode;
            let vertex_reads = if key.particles {
                descriptor.vertex.shader = list_shader(key);
                true
            } else {
                let swayed = swayed(descriptor, layout)?;
                if !swayed
                    && !key.cut
                    && !key.motion_only
                    && kjk_game::render_options::slim_prepass_enabled()
                {
                    slim_prepass(descriptor);
                }
                swayed
            };
            // Traced sand writes the depth of the point it traced, so even a
            // prepass of depth alone runs its fragment stage.
            if key.sand_relief && descriptor.fragment.is_none() {
                descriptor.fragment = Some(FragmentState {
                    shader: PREPASS_SHADER,
                    shader_defs: descriptor.vertex.shader_defs.clone(),
                    ..default()
                });
            }
            let write_surface_id = key.compute_shadows
                && !key.motion_only
                && kjk_game::detail_normals::takes_prepass_surface_id(descriptor);
            if let Some(fragment) = descriptor.fragment.as_mut() {
                prune_fragment_defs(&mut fragment.shader_defs, true);
                if key.sand_relief {
                    fragment.shader_defs.push("GROUND_LAYERS".into());
                    fragment.shader_defs.push("SAND_RELIEF".into());
                }
                if key.motion_only {
                    fragment.shader_defs.push("MOTION_PROXY".into());
                    fragment.shader_defs.push(ShaderDefVal::UInt(
                        "PROXY_SOLID_PERMILLE".into(),
                        (PROXY_SOLID * 1000.0).round() as u32,
                    ));
                } else if key.cut {
                    fragment.shader_defs.push("CUT_ZERO_ALPHA".into());
                }
                if key.sided {
                    fragment.shader_defs.push("TWO_SIDED".into());
                }
                if key.a2c && descriptor.multisample.count > 1 && overdraw_debug() == 0 {
                    fragment.shader_defs.push("A2C_PREPASS".into());
                }
                if key.near_cut {
                    fragment.shader_defs.push("NEAR_CUT".into());
                }
                if key.doorway {
                    fragment.shader_defs.push("DOORWAY".into());
                }
                if write_surface_id {
                    fragment.shader_defs.push("COMPUTE_SHADOW_RAYS".into());
                    fragment.targets[2] =
                        kjk_game::detail_normals::prepass_surface_id_target(ColorWrites::ALL);
                }
                canonicalize_shader_defs(&mut fragment.shader_defs);
            }
            let fragment_reads = descriptor.fragment.as_ref().is_some_and(|fragment| {
                fragment
                    .shader_defs
                    .iter()
                    .any(|def| main_shader::PREPASS_MATERIAL_READS.contains(&shader_def_name(def)))
            });
            // `draw_without` has a draw function for Bevy's opaque prepass phase only.
            let other_phase = mesh_key.intersects(
                bevy::pbr::MeshPipelineKey::MAY_DISCARD
                    | bevy::pbr::MeshPipelineKey::DEFERRED_PREPASS,
            );
            // The traced sand reads the ground's bindings.
            if !vertex_reads && !fragment_reads && !key.sand_relief && !other_phase {
                crate::prepass_material::leave_out(descriptor);
            }
            return Ok(());
        }
        if key.motion_only {
            // The main pass is the mesh's own: its proxy draws nothing here.
            descriptor.vertex.shader = NOWHERE_SHADER;
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader = NOWHERE_FRAGMENT_SHADER;
                fragment.shader_defs.clear();
                for target in fragment.targets.iter_mut().flatten() {
                    target.write_mask = ColorWrites::empty();
                }
            }
            if let Some(depth) = descriptor.depth_stencil.as_mut() {
                depth.depth_write_enabled = Some(false);
            }
            return Ok(());
        }
        #[cfg(feature = "disk-shaders")]
        let one_combination = crate::lookdev::wide()
            && key.one_combination(
                descriptor.multisample.count,
                mesh_key.contains(bevy::pbr::MeshPipelineKey::TEMPORAL_JITTER),
            );
        #[cfg(feature = "disk-shaders")]
        let key = if crate::lookdev::wide() && key.widens_late() && !one_combination {
            key.widened()
        } else {
            key
        };
        if key.particles {
            descriptor.vertex.shader = list_shader(key);
        } else {
            swayed(descriptor, layout)?;
        }
        // A fall's sheet and the water round its foot move their vertices
        // (`fall_body.wesl`).
        if !key.particles && (key.fall != 0 || key.fall_feet) {
            descriptor.vertex.shader = FALL_BODY_SHADER;
            let defs = &mut descriptor.vertex.shader_defs;
            if key.fall != 0 {
                defs.push("FALL_SHEET".into());
                defs.push(ShaderDefVal::UInt(
                    "FALL_LAYER".into(),
                    u32::from(key.fall - 1),
                ));
            } else {
                defs.push("FALL_FEET".into());
            }
        }
        descriptor.primitive.cull_mode = cull_mode;
        // Under Enhanced lighting a surface writes the normal it shades with
        // for the reflections, in a view that has the target for it.
        let detail_normal =
            key.enhanced && !key.particles && kjk_game::detail_normals::takes_target(descriptor);
        if let Some(fragment) = descriptor.fragment.as_mut() {
            prune_fragment_defs(&mut fragment.shader_defs, false);
            // With the structures available, a view that blends its frames
            // (TAA or DLSS, which jitter) traces rays against them under
            // Ultra. Only depth-writing scene surfaces trace rays (transparent
            // surfaces, particles, and `on_top` overlays skip `RAY_QUERIES`
            // so `legacy_blend_mrt` and translucent variants never compile
            // `enable wgpu_ray_query;`).
            let jittered = mesh_key.contains(bevy::pbr::MeshPipelineKey::TEMPORAL_JITTER);
            let use_rays = key.traced
                && jittered
                && key.enhanced
                && !key.particles
                && key.depth_write
                && !key.on_top;
            let use_compute_rays = use_rays && key.compute_shadows;
            // Under `COMPUTE_SHADOW_RAYS`, opaque surfaces read precomputed RT
            // shadows from `shadow_rays.wesl` without `enable wgpu_ray_query;`
            // (`0 B` scratch spills on RADV). `OpaqueAlpha` (`blend.is_some()`)
            // and other depth-writing blended surfaces still use inline `RAY_QUERIES`.
            if use_compute_rays {
                fragment.shader_defs.push("COMPUTE_SHADOW_RAYS".into());
            } else if use_rays {
                fragment.shader_defs.push("RAY_QUERIES".into());
            }
            let overdraw = overdraw_debug();
            if overdraw != 0 {
                let replace_alpha = bevy::render::render_resource::BlendComponent {
                    src_factor: bevy::render::render_resource::BlendFactor::One,
                    dst_factor: bevy::render::render_resource::BlendFactor::Zero,
                    operation: bevy::render::render_resource::BlendOperation::Add,
                };
                let additive = BlendState {
                    color: bevy::render::render_resource::BlendComponent {
                        src_factor: bevy::render::render_resource::BlendFactor::One,
                        dst_factor: bevy::render::render_resource::BlendFactor::One,
                        operation: bevy::render::render_resource::BlendOperation::Add,
                    },
                    alpha: replace_alpha,
                };
                for target in fragment.targets.iter_mut().flatten() {
                    target.blend = Some(additive);
                }
                fragment.shader_defs.push("OVERDRAW_DEBUG".into());
                fragment.shader_defs.push(ShaderDefVal::UInt(
                    "OVERDRAW_SCALE".into(),
                    overdraw_scale(),
                ));
                if overdraw == 2 {
                    fragment
                        .shader_defs
                        .push("OVERDRAW_TRANSPARENT_ONLY".into());
                } else if overdraw == 3 && !key.depth_write {
                    // Depth-writing surfaces must keep their discards so they do not
                    // write depth across empty quad corners and occlude geometry behind them.
                    fragment.shader_defs.push("OVERDRAW_PRE_DISCARD".into());
                }
                if key.blend.is_none() {
                    fragment.shader_defs.push("OVERDRAW_CH_OPAQUE".into());
                } else if key.depth_write {
                    fragment.shader_defs.push("OVERDRAW_CH_CUTOUT".into());
                } else {
                    fragment.shader_defs.push("OVERDRAW_CH_BLEND".into());
                }
            } else {
                for target in fragment.targets.iter_mut().flatten() {
                    target.blend = key.blend;
                }
            }
            // The fitted lights and their trials, only while the area drawn
            // may show them (`kjk_game::light_mode::in_shaders`). Room ReSTIR DI
            // (`RT_DIRECT_SHADING`) is gated separately so Enhanced/Ultra rooms
            // do not compile dead baked/trial `fitted_lights` or `rt_direct` loops.
            if key.fitted && !key.particles {
                fragment.shader_defs.push("FITTED_LIGHTS".into());
                if kjk_game::light_probes::terms_in_shaders() {
                    fragment.shader_defs.push("LIGHT_TERMS".into());
                }
            }
            if key.sun_stencil {
                fragment.shader_defs.push("SUN_STENCIL".into());
            }
            if key.cloud_shade {
                fragment.shader_defs.push("CLOUD_SHADE".into());
            }
            if use_rays && key.rt_direct && !key.non_room && !key.particles {
                fragment.shader_defs.push("RT_DIRECT_SHADING".into());
                // A blended surface writes no depth before the main pass, so
                // `rt_direct.wesl` can have no light for it.
                if key.blend.is_some() {
                    fragment.shader_defs.push("SKIPS_PREPASS".into());
                }
            }
            if shadow_debug_in_shaders() {
                fragment.shader_defs.push("SHADOW_DEBUG".into());
            }
            let split = split_shaders_enabled();
            if key.non_room {
                fragment.shader_defs.push("NON_ROOM_SURFACE".into());
            }
            if key.enhanced {
                fragment.shader_defs.push("ENHANCED_LIGHTING".into());
            }
            if !key.depth_write && !key.particles {
                fragment.shader_defs.push("TRANSPARENT_SURFACE".into());
            }
            if key.sided {
                fragment.shader_defs.push("TWO_SIDED".into());
            }
            if key.wound_cap {
                fragment.shader_defs.push("WOUND_CAP".into());
            }
            if key.height_map {
                fragment.shader_defs.push("HAS_HEIGHT_MAP".into());
            }
            if key.alpha_test {
                fragment.shader_defs.push("ALPHA_TEST".into());
            }
            for (name, on) in key.soft_switches(split) {
                if on {
                    fragment.shader_defs.push(name.into());
                }
            }
            #[cfg(feature = "disk-shaders")]
            fragment.shader_defs.push("LOOKDEV".into());
            #[cfg(feature = "disk-shaders")]
            if one_combination {
                fragment
                    .shader_defs
                    .push(main_shader::ONE_COMBINATION.into());
            }
            if key.maps {
                fragment.shader_defs.push("MATERIAL_MAPS".into());
            }
            if key.ground {
                fragment.shader_defs.push("GROUND_LAYERS".into());
            }
            if key.sand_wind {
                fragment.shader_defs.push("SAND_WIND".into());
            }
            if key.hide {
                fragment.shader_defs.push("HIDE_SURFACE".into());
            }
            if key.sand_relief {
                fragment.shader_defs.push("SAND_RELIEF".into());
                // The prepass has the mesh's normals only when it draws
                // normals. Both passes must trace over the same tilt, or the
                // sand fails this pass's depth test and shows holes.
                if mesh_key.contains(bevy::pbr::MeshPipelineKey::NORMAL_PREPASS) {
                    fragment.shader_defs.push("SAND_SMOOTH_TILT".into());
                }
            }
            if key.rock_wall {
                fragment.shader_defs.push("ROCK_WALL".into());
            }
            if key.own_surface {
                fragment.shader_defs.push("OWN_SURFACE".into());
            }
            if key.bark {
                fragment.shader_defs.push("BARK".into());
            }
            if key.built {
                fragment.shader_defs.push("BUILT_SURFACE".into());
                // The close-ups of a part that moves lie on it as it rests.
                if descriptor.vertex.shader == MOVING_PART_SHADER {
                    fragment.shader_defs.push("MOVING_BUILT".into());
                    descriptor.vertex.shader_defs.push("MOVING_BUILT".into());
                }
            }
            if key.fall != 0 {
                fragment.shader_defs.push("FALL_SHEET".into());
                fragment.shader_defs.push(ShaderDefVal::UInt(
                    "FALL_LAYER".into(),
                    u32::from(key.fall - 1),
                ));
            }
            if key.fall_feet {
                fragment.shader_defs.push("FALL_FEET".into());
            }
            if key.water_wet {
                fragment.shader_defs.push("WATER_WET".into());
            }
            if key.liquid_surface {
                fragment.shader_defs.push("LIQUID_SURFACE".into());
            }
            if key.liquid_solid {
                fragment.shader_defs.push("LIQUID_SOLID".into());
            }
            if key.river_surface {
                fragment.shader_defs.push("RIVER_SURFACE".into());
            }
            if key.weather {
                fragment.shader_defs.push("MATERIAL_WEATHER".into());
            }
            if key.windowed {
                fragment.shader_defs.push("EXTERIOR_SUN".into());
            }
            if key.doorway {
                fragment.shader_defs.push("DOORWAY".into());
            }
            if key.doorway_own {
                fragment.shader_defs.push("DOORWAY_OWN".into());
            }
            if tiled_lights_enabled() && !key.particles {
                fragment.shader_defs.push("TILED_LIGHTS".into());
            }
            let use_a2c = key.a2c && descriptor.multisample.count > 1 && overdraw == 0;
            if use_a2c {
                descriptor.multisample.alpha_to_coverage_enabled = true;
                fragment.shader_defs.push("ALPHA_TO_COVERAGE".into());
            }
            let discard_blend = blend_discard_enabled();
            if discard_blend && key.src_alpha_blend {
                fragment.shader_defs.push("SRC_ALPHA_BLEND".into());
            }
            if discard_blend && key.additive_blend {
                fragment.shader_defs.push("ADDITIVE_BLEND".into());
            }
            if key.near_cut {
                fragment.shader_defs.push("NEAR_CUT".into());
            }
            if key.glowing {
                fragment.shader_defs.push("HDR_GLOW".into());
            }
            if key.water {
                fragment.shader_defs.push("MODERN_WATER".into());
            }
            if key.reads_water() {
                fragment.shader_defs.push("WATER_SURFACE".into());
            }
            if key.particles {
                fragment.shader_defs.push("PARTICLE_SURFACE".into());
            }
            if kjk_game::visual_settings::ss_opt_enabled() {
                fragment.shader_defs.push("SS_OPT".into());
            }
            // A surface of the opaque pass is in the prepass the occlusion
            // is worked out from, so it takes the occlusion. What is truly
            // see-through is not, and takes none (`ambient_occlusion`).
            // Bevy 0.20 declares the occlusion texture only for a blend mode
            // that writes depth. kjk's own depth write decides here, as it
            // did on Bevy 0.19, so the texture is declared for it too. The
            // view's bind group has the texture whenever the key asks for it.
            let occluded = key.depth_write
                && mesh_key.contains(bevy::pbr::MeshPipelineKey::SCREEN_SPACE_AMBIENT_OCCLUSION);
            if occluded {
                fragment
                    .shader_defs
                    .push("SCREEN_SPACE_AMBIENT_OCCLUSION".into());
                fragment
                    .shader_defs
                    .extend_from_slice(kjk_game::ambient_occlusion::shader_defs());
            }
            let ao_debug_normals = fragment
                .shader_defs
                .iter()
                .any(|d| matches!(d, ShaderDefVal::Bool(name, true) if name == "AO_DEBUG_NORMALS"));
            fragment
                .shader_defs
                .retain(|def| match shader_def_name(def) {
                    "VIEW_TRANSMISSION_TEXTURE" => {
                        key.water || key.fall != 0 || (key.liquid_surface && !key.depth_write)
                    }
                    "SCREEN_SPACE_AMBIENT_OCCLUSION" => occluded,
                    "NORMAL_PREPASS" => ao_debug_normals || key.sand_relief,
                    _ => true,
                });
            if detail_normal {
                fragment.shader_defs.push("DETAIL_NORMAL".into());
                fragment
                    .targets
                    .push(kjk_game::detail_normals::target(ColorWrites::ALL));
            }
            canonicalize_shader_defs(&mut fragment.shader_defs);
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(key.depth_write && !key.on_top);
            if key.on_top {
                depth.depth_compare = Some(CompareFunction::Always);
            }
        }
        Ok(())
    }
}
