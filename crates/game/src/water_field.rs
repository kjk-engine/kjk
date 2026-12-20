//! The water field: an area's bodies of water and the measures the water
//! system writes, as plain data that the rendering hub binds.
//!
//! The water crate (`game_water`) makes it while an area loads, from the
//! area's water files (`water_files`), and keeps it in the scene's builds
//! (`LoadedScene::builds`). It also fills the images and the buffer below,
//! which every material of the main shader binds. Without water files the
//! images stay one texel each and `WaterParams::info.x` stays 0, and the
//! main shader draws water as before.
//!
//! The field has two levels of detail over the area, seen from above: a
//! fine grid over the ground the characters walk on and a margin around
//! it, and a coarse grid over every body. Each is an array image of four
//! layers, in Bevy's world (y up), in metres:
//!
//! - Layer 0. `r` the depth of the water: the body's surface height less
//!   the floor's height under it, negative on land. `g` the signed distance
//!   to the water's edge, positive in the water. `b` the distance to the
//!   nearest cliff, rock, pylon or wall that stands in the water at its
//!   surface. `a` the body's number, or -1 where there is none.
//! - Layer 1. `r` the time a swell crest takes to arrive from deep water,
//!   in seconds. `g` and `b` the direction the swell travels, along x and
//!   z. `a` how many seconds the crest takes to cross one metre there, which
//!   is one over the speed of the waves.
//! - Layer 2. `r` the wetness that lasts, such as the spray round a fall,
//!   from 0 to 1. `gba` the linear colour of the floor under the cell,
//!   from its texture, or below 0 where no textured floor lies there.
//! - Layer 3. `r` the height of the base the wetness there rises from,
//!   such as the water at a fall's foot, or the local river surface height
//!   along a sloping river where no fall wet zone covers the cell. `g` how
//!   far the cell lies inside the meshes of its own body, in metres, 0
//!   outside them (50 for a sea), so a pool fades where its own mesh ends.
//!   `ba` the baked world-space river flow velocity along x and z, in metres
//!   a second (0 for non-river bodies).
//!
//! The waves (`WATER_WAVES`) are an array image of one layer per band of
//! the live wave field: `r` and `g` the slopes along x and z, `b` the
//! height, `a` how much the surface is squeezed (from 0, not at all, to 1,
//! folding), where foam forms.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, ShaderType, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;

use crate::water_files::Role;

/// The fine level of the field.
pub const WATER_FIELD: Handle<Image> = uuid_handle!("5a1c7e90-2b3d-4f6e-8a71-c9d0e2f3a401");
/// The coarse level of the field.
pub const WATER_FIELD_COARSE: Handle<Image> = uuid_handle!("5a1c7e90-2b3d-4f6e-8a71-c9d0e2f3a402");
/// The live wave field's bands.
pub const WATER_WAVES: Handle<Image> = uuid_handle!("5a1c7e90-2b3d-4f6e-8a71-c9d0e2f3a403");
/// The numbers of the field, its bodies and its liquids (`WaterParams`).
pub const WATER_PARAMS: Handle<ShaderBuffer> = uuid_handle!("5a1c7e90-2b3d-4f6e-8a71-c9d0e2f3a404");

/// How many layers each level of the field has.
pub const FIELD_LAYERS: u32 = 4;
/// How many bodies and liquids the shader holds.
pub const MAX_BODIES: usize = 16;
pub const MAX_LIQUIDS: usize = 16;
/// How many bands the live wave field has.
pub const WAVE_BANDS: usize = 3;
/// The side of each band, in texels.
pub const WAVE_SIZE: u32 = 256;

/// Whether the water system draws the drawn area's sea this frame, so the
/// sea writes the normal of its live waves where the reflections read the
/// shaded normals (`ssr.wesl`). The water crate sets it.
#[derive(
    Resource, Clone, Copy, Debug, Default, bevy::render::extract_resource::ExtractResource,
)]
#[extract_app(bevy::render::RenderApp)]
pub struct WaterLive(pub bool);

/// A body as the shader reads it.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct GpuBody {
    /// `x` the surface's height, `y` the liquid's number, `z` the role (0
    /// sea, 1 shore, 2 river, 3 pool, 4 liquid), `w` 1 when the body's deep
    /// water stays opaque.
    pub info: Vec4,
    /// `xy` the world-space flow direction (unit xz), `z` the mesh's baked
    /// UV scroll speed in m/s (0 when the mesh does not scroll), `w` unused.
    pub flow: Vec4,
}

/// A liquid as the shader reads it, its colours linear.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct GpuLiquid {
    /// `rgb` the absorption per metre, `a` the roughness.
    pub absorption: Vec4,
    /// `rgb` the colour of deep water, `a` how strongly it reflects.
    pub deep: Vec4,
    /// `rgb` the colour of the floor under shallow water, `a` how strongly
    /// the original ripples stay.
    pub bed: Vec4,
    /// `rgb` the foam's colour, `a` how bright the light under the crests
    /// is.
    pub foam: Vec4,
    /// `rgb` the colour of the light under the crests, `a` how bright the
    /// caustics are.
    pub crest: Vec4,
    /// `x` the share of the cube map the surface reflects even seen from
    /// straight above, `y` how bright the sun's glints are, `z` 1 when the
    /// liquid is a painted sea, whose field holds the paint as its colour,
    /// `w` 1 when the liquid names its sky's colour, which it reflects in
    /// place of its cube map.
    pub look: Vec4,
    /// `rgb` the mean colour of the liquid's cube map in the directions a
    /// surface reflects, for its meshes that have no cube map, and `a` 1
    /// when it has one. For a liquid that names its sky's colour, `rgb` is
    /// that colour and `a` the cube map's mean brightness, by which the
    /// cube map's own light and dark vary it.
    pub sky: Vec4,
    /// `rgb` the colour of thin water, `a` the depth over which it turns to
    /// the deep colour, 0 when the liquid has no shallow colour.
    pub shallow: Vec4,
    /// `x` how much lighter the water is where a ripple faces the eye, `y`
    /// river foam ribbons strength (`Liquid::river_foam`), `z` obstacle wake
    /// strength (`Liquid::wake_strength`), `w` river bank foam lace strength
    /// (`Liquid::bank_foam`).
    pub surface: Vec4,
    /// `x` the river's current (metres a second), `y` and `z` the shares
    /// of it along the texture's U and V (`Liquid::current_way`), `w` how
    /// strongly the original's ripples show (`Liquid::current_ripples`).
    pub current: Vec4,
    /// `x` murkiness (0 clear to 1 opaque), `y` refraction strength,
    /// `z` edge feathering depth (m), `w` diffuse variation kept (0 to 1).
    pub optics: Vec4,
    /// `rgb` internal scattering colour (linear), `a` viscosity (0 to 1).
    pub scatter: Vec4,
    /// `x` wave scale, `y` wave length (m), `z` flow speed override (m/s),
    /// `w` flow swirl jitter (0 to 1).
    pub waves_cfg: Vec4,
    /// `rgb` self-emission colour (linear), `a` HDR glow strength.
    pub glow: Vec4,
    /// `x` convective glow pulse, `y` surrounding light strength,
    /// `z` surrounding light reach (m), `w` rain ripples strength.
    pub glow_light: Vec4,
    /// `x` bubble density, `y` bubble size (m), `z` bubble speed,
    /// `w` contact froth strength.
    pub bubbles_cfg: Vec4,
    /// `rgb` floating film/scum/crust colour (linear), `a` film coverage.
    pub film_col: Vec4,
    /// `x` film roughness, `y` film scale (m), `z` film edge bias,
    /// `w` how strongly film masks internal glow.
    pub film_cfg: Vec4,
    /// `x` contact froth reach (m), `y` thin-film iridescence strength,
    /// `z` thin-film thickness (nm), `w` solid corrosion fizz strength.
    pub contact_iri: Vec4,
    /// `rgb` frozen/crystalline solid frost colour (linear), `a` frost strength.
    pub solid_col: Vec4,
    /// `x` crystal facet scale (m), `y` solid translucency (0 to 1), `z` 1
    /// when a river's raindrop rings stay in place in the world
    /// (`rain_in_world`), `w` unused.
    pub solid_cfg: Vec4,
}

/// The numbers of the field, as the shader reads them.
#[derive(Clone, Copy, Debug, ShaderType)]
pub struct WaterParams {
    /// `x` 1 when the area has water files, `y` how many bodies, `z` how
    /// many liquids, `w` the wave field's clock, in seconds, wrapped.
    pub info: Vec4,
    /// The fine level: `(min_x, min_z, 1 / span_x, 1 / span_z)`.
    pub fine: Vec4,
    /// The coarse level, in the same form.
    pub coarse: Vec4,
    /// The wind: `x` its speed in m/s, `yz` the direction it blows toward,
    /// `w` the share of whitecaps.
    pub wind: Vec4,
    /// The swell: `x` its height in deep water, `y` its period, `zw` the
    /// direction it travels toward when the field gives none.
    pub swell: Vec4,
    /// The bands' tiles in metres (`xyz`), `w` how large the waves are.
    pub tiles: Vec4,
    /// The shore: `x` the break ratio, `y` the run-up's height, `z` the
    /// run-up's longest reach, `w` how long the foam lingers.
    pub shore_a: Vec4,
    /// `x` how much foam, `y` how long wet sand takes to dry, `z` how wet
    /// it gets, `w` the wet band's width.
    pub shore_b: Vec4,
    /// `x` the collars' strength, `y` their reach, `z` the spray, `w` the
    /// depth at which the waves stop feeling the shore.
    pub shore_c: Vec4,
    /// `x` and `y` the times the fine and the coarse grid's arrival times
    /// count from, in seconds, `z` 1 when the field holds the ground the
    /// falls keep wet, and `w` unused.
    pub origins: Vec4,
    /// How wet ground looks (`water_files::Wet`): `x` the share of its
    /// colour it keeps, `y` the share of its roughness, `z` the height in
    /// metres over which its wetness tapers above its base (layer 3's `x`),
    /// 0 for none, and `w` unused.
    pub wet: Vec4,
    /// The surf's own foam clouds (`water_files::Shore`): `x` their
    /// strength, 0 for none, `y` their width in metres, `z` how plainly
    /// the swell's crests show (`swell_show`), `w` unused.
    pub surf: Vec4,
    pub bodies: [GpuBody; MAX_BODIES],
    pub liquids: [GpuLiquid; MAX_LIQUIDS],
}

impl Default for WaterParams {
    fn default() -> WaterParams {
        WaterParams {
            info: Vec4::ZERO,
            fine: Vec4::ZERO,
            coarse: Vec4::ZERO,
            wind: Vec4::ZERO,
            swell: Vec4::ZERO,
            tiles: Vec4::ONE,
            shore_a: Vec4::ZERO,
            shore_b: Vec4::ZERO,
            shore_c: Vec4::ZERO,
            origins: Vec4::ZERO,
            wet: Vec4::new(1.0, 1.0, 0.0, 0.0),
            surf: Vec4::ZERO,
            bodies: [GpuBody::default(); MAX_BODIES],
            liquids: [GpuLiquid::default(); MAX_LIQUIDS],
        }
    }
}

/// One body of water: connected meshes with one role, one liquid and one
/// surface height.
#[derive(Clone, Debug)]
pub struct Body {
    pub role: Role,
    /// The liquid's name in the water map.
    pub liquid: Option<String>,
    /// The surface's height, in Bevy's world (y up).
    pub height: f32,
    /// The body's extent seen from above: `(min_x, min_z, max_x, max_z)`.
    pub bounds: Vec4,
    /// The textures of its meshes, in lower case.
    pub textures: Vec<String>,
    /// World-space flow direction (`xy`, unit xz) and baked UV scroll speed
    /// (`z`, in m/s; 0 when meshes do not scroll).
    pub flow: Vec3,
}

/// A rising fume, steam, or mist emitter placed over a liquid body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FumeSource {
    pub from: Vec3,
    pub to: Vec3,
    pub radius: f32,
    pub density: f32,
    pub rise: f32,
    pub size_m: f32,
    pub glow: f32,
    pub colour: Vec3,
}

/// An area's water field, as the water crate made it while the area loaded.
#[derive(Clone)]
pub struct WaterField {
    pub bodies: Vec<Body>,
    pub fine: Image,
    pub coarse: Image,
    pub params: WaterParams,
    /// Where the swell breaks: short stretches of the break line, in Bevy
    /// space at the water's surface, which throw spray.
    pub spray: Vec<SprayLine>,
    /// Rising fumes, vapour, or mist emitters placed over coloured liquids.
    pub fumes: Vec<FumeSource>,
}

/// A stretch of the line where the swell breaks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SprayLine {
    pub from: Vec3,
    pub to: Vec3,
    /// The way the swell travels there, in xz.
    pub travel: Vec2,
    /// The body's liquid's number, whose foam colours the spray.
    pub liquid: usize,
}

/// A field image of `side` by `side` texels, `FIELD_LAYERS` layers of
/// RGBA16Float, from `data` (four halves per texel, layer by layer).
pub fn field_image(side: u32, data: Vec<u8>) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: FIELD_LAYERS,
        },
        TextureDimension::D2,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::default(),
    );
    image.data = Some(data);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// The field of an area without water files: one texel, no body.
pub fn empty_field_image() -> Image {
    let texel = |values: [f32; 4]| -> Vec<u8> {
        values
            .iter()
            .flat_map(|v| asset_odyssey::lightmap::f32_to_f16(*v).to_le_bytes())
            .collect()
    };
    let mut data = texel([-50.0, -100.0, 100.0, -1.0]);
    data.extend(texel([0.0, 0.0, 1.0, 0.0]));
    data.extend(texel([0.0, 0.4, 0.4, 0.4]));
    data.extend(texel([0.0, 0.0, 0.0, 0.0]));
    field_image(1, data)
}

/// The waves of an area without water files: one texel per band, flat.
pub fn empty_waves_image() -> Image {
    let flat = asset_odyssey::lightmap::f32_to_f16(0.0).to_le_bytes();
    let mut image = Image::new_uninit(
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: WAVE_BANDS as u32,
        },
        TextureDimension::D2,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::default(),
    );
    image.data = Some(flat.repeat(4 * WAVE_BANDS));
    image.sampler = waves_sampler();
    image
}

/// The waves' sampler: they tile, and their mips keep far water smooth.
pub fn waves_sampler() -> ImageSampler {
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    })
}

/// Puts the empty field, waves and numbers in place, for an app that has no
/// water crate or an area without water files.
pub fn insert_empty(images: &mut Assets<Image>, buffers: &mut Assets<ShaderBuffer>) {
    let _ = images.insert(&WATER_FIELD, empty_field_image());
    let _ = images.insert(&WATER_FIELD_COARSE, empty_field_image());
    let _ = buffers.insert(
        &WATER_PARAMS,
        crate::shader_data::buffer_of(&WaterParams::default()),
    );
}
