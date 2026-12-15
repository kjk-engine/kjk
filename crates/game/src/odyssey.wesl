// Odyssey static geometry as the games' fixed-function path draws it: the
// diffuse texture modulated by the lightmap on the second UV set (the
// games multiply the two).
//
// Textures are bound as plain UNORM, so the multiply happens on the stored
// (gamma-encoded) values as on the original hardware, and the result is
// output as it is: the target keeps encoded values and blends them as the
// games' framebuffers did (`scene::encoded_view`).

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view, globals};
import bevy_pbr::render::mesh_functions::{get_world_from_local, get_tag};
import kjk::lighting::{flash, fog, decode, encode, decode_22, encode_22};
@if(AO_DEBUG_NORMALS) import bevy_pbr::render::mesh_view_bindings::normal_prepass_texture;
@if(OCCLUDED) import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;
@if(OCCLUDED) import bevy_pbr::ssao::utils::ssao_multibounce;
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(ENHANCED_LIGHTING) import bevy_pbr::render::shadows::fetch_directional_shadow;
@if(ENHANCED_LIGHTING) import bevy_pbr::render::mesh_view_bindings::lights as plant_lights;
@if(MODERN_WATER && VIEW_TRANSMISSION_TEXTURE) import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};
@if(MATERIAL_WEATHER) import kjk::rain_map;
@if(MATERIAL_WEATHER) import kjk::rain_ripples;

@if(RAY_QUERIES) enable wgpu_ray_query;

struct GpuLight {
    position_radius: vec4<f32>,
    color_multiplier: vec4<f32>,
    kind: vec4<u32>,
    // A fight's light that lights from a line. The xyz part is the line's
    // direction, and w is half its length. A point light has 0 here.
    way: vec4<f32>,
    // Bit r: room r takes none of this fight's light (`material.rs`).
    unseen: vec4<u32>,
    // The way a light fitting's trial light shines, and in w how narrow its
    // cone is (0: all ways).
    aim: vec4<f32>,
}

struct OdysseyParams {
    tint: vec4<f32>,
    // w: `ROOM_GLOW` on a prop whose glow stands in for the room's light.
    self_illum: vec4<f32>,
    ambient: vec4<f32>,
    diffuse: vec4<f32>,
    world_ambient: vec4<f32>,
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
    uv_offset: vec2<f32>,
    flags: u32,
    // Its slot of `animated` (`material::Animated`); 0 for none.
    slot: u32,
    // x: what its colour is multiplied by under Enhanced lighting. It is 1
    // on everything but the effects that glow (`material::OdysseyParams`).
    // y: how strongly a bump map bends the light. z: 1 when the particles'
    // vertex colours hold the room's light (`particle_light.rs`), else 0.
    glow: vec4<f32>,
}

// What changes every frame, over a material's own values
// (`material::GpuAnimated`): rgb the self-illumination keyed (where uv.z
// is 1), or the colour that multiplies the tint (`SLOT_TINT`), a times the
// tint's alpha; uv.xy added to the UVs. sides.x multiplies the front faces'
// alpha, and sides.y the back faces' alpha.
struct Animated {
    illum_alpha: vec4<f32>,
    uv: vec4<f32>,
    sides: vec4<f32>,
}

struct LightList {
    // The lightning's light (`weather::Flash`): xyz where, w its radius
    // (0: none); its colour.
    flash_at: vec4<f32>,
    flash_colour: vec4<f32>,
    // Dominant non-combat outdoor lamp: xyz world pos, w = 1.0 if valid.
    sun_pos_valid: vec4<f32>,
    // Dominant outdoor lamp linear color (`decode_22(rgb) * mult * 1.15`).
    sun_color: vec4<f32>,
    count: u32,
    // 1 under the options' Enhanced lighting (`rolloff.rs`), else 0.
    enhanced: u32,
    // Upper bound index of leading LIGHT_COMBAT slots (0 out of combat).
    combat_count: u32,
    visual_scales: u32,
    lights: array<GpuLight, 32>,
    // Precomputed bitmasks: x=combat, y=non-combat, z=dynamic_all, w=non_ambient.
    light_masks: vec4<u32>,
    // Main-camera physical viewport [min_x, min_y, width, height] for tile lookup.
    tile_viewport: vec4<f32>,
    // 32x18 screen-space tile bitmasks of overlapping combat lights (4 tiles/vec4).
    tile_masks: array<vec4<u32>, 144>,
}

// A character casting shadows (`shadows.rs`'s `GpuCaster`).
struct GpuCaster {
    // The sphere holding its capsules. The xyz part is its centre, and w
    // its radius.
    sphere: vec4<f32>,
    // Bit i of x is set when light i of the list casts its shadow. The y
    // part is its first capsule, and z how many capsules it has. The w part
    // is the model of its body (`OWNER_TAG`).
    lights: vec4<u32>,
    // Bit r is set when its shadow does not fall on room r.
    unseen: vec4<u32>,
    // Its shadow tiles. The x part is its first tile in `tiles`. Bit i of y
    // is set when light i of the list has a tile of it. Its tiles follow
    // one another in the order of their lights.
    tiles: vec4<u32>,
}

// A shadow tile (`shadows.rs`'s `GpuTile`): a depth picture of one caster
// seen from one light, in the tile atlas.
struct GpuTile {
    // The light's view and projection, fitted to the caster's sphere.
    view_proj: mat4x4<f32>,
    // The tile's place in the atlas: xy its corner and zw its size.
    rect: vec4<f32>,
    // The x part is how wide the tile is at the caster's centre (metres).
    // The y part is how wide a texel is in the atlas. The z part is the
    // atlas's layer: 0 for the characters', 1 for the placeables' kept
    // tiles.
    span: vec4<f32>,
    // The depth range's near and far ends (metres from the light), 1 for
    // the sun's flat projection or 0 for a lamp's, and the light's maximum
    // reach along the tile view axis (1e9 for suns).
    depth: vec4<f32>,
}

// One of a character's capsules. It is the segment from `a` to `b`, and
// `a.w` is its radius.
struct GpuCapsule {
    a: vec4<f32>,
    b: vec4<f32>,
}

struct ShadowList {
    // 1: the rooms' shadows alone are drawn (`KJK_SHADOW_DEBUG`).
    debug: u32,
    // How many of `casters` cast.
    count: u32,
    // How many of `near_boxes` are traced.
    box_count: u32,
    // How many of `tiles` are drawn.
    tile_count: u32,
    // 1 with Shadows at Low. A tile lookup then reads one depth comparison
    // (`tile_visibility`), and the room's light from overhead is not shaded
    // (`room_shadow`).
    low: u32,
    // 1 under Shadows at Ultra: each light's shadow is one ray toward it
    // (`ray_visibility`).
    rays: u32,
    // A sphere holding every caster's reach, and one holding every near
    // box's reach. A point outside both traces nothing.
    reach: vec4<f32>,
    box_reach: vec4<f32>,
    casters: array<GpuCaster, 32>,
    capsules: array<GpuCapsule, 512>,
    // The placeables' boxes nearest the camera. The x part is a box's place
    // in `boxes`. Bit i of y is set when light i of the list casts its
    // shadow. The z part is its placeable's model (`OWNER_TAG`). The w part
    // holds, 6 bits each, the light of each of its kept tiles: its place in
    // the list plus 1, or 0 when that light is not in the list now.
    near_boxes: array<vec4<u32>, 64>,
    tiles: array<GpuTile, 64>,
}

// A placeable's box (`shadows.rs`'s `GpuBox`). The centre's w is the
// radius of the sphere holding it. Each axis's xyz is one of the box's
// axes, and its w is half the box's size along it.
struct GpuBox {
    centre: vec4<f32>,
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    // Bit r is set when its shadow does not fall on room r.
    unseen: vec4<u32>,
    // Its kept tiles: x the first in `BoxList::tiles`, y how many. The z
    // part is `BOX_CASTS` when the box itself casts. A placeable too sparse
    // for its box casts from its tiles alone.
    tiles: vec4<u32>,
}

struct BoxList {
    count: u32,
    tile_count: u32,
    boxes: array<GpuBox, 256>,
    // The placeables' kept tiles, in the atlas's layer 1.
    tiles: array<GpuTile, 256>,
}

// A placed model's light from the light probes (`light_probes.rs`'s
// `GpuProbe`): the light arriving on a surface facing east, west, up, down,
// south and north (Bevy's +x, -x, +y, -y, +z, -z). The w part of the first
// is 1 when the entry holds light.
struct GpuProbe {
    light: array<vec4<f32>, 6>,
}

struct ProbeList {
    // 1 under `KJK_PROBES=only`: a probed model shows its probe light alone.
    mode: u32,
    // 1 under `KJK_MODEL_LAMPS=off`: under the baked trial a model that the
    // bake lights takes none of the game's own lamps
    // (`light_probes::lamps_off`).
    lamps_off: u32,
    // The live sun (`light_probes::ProbeSun`): the way toward it with w 1
    // when there is one, its linear colour, and the bake's curve (its gamma,
    // its knee and the most it lets over the knee). The probes then hold
    // linear light without the sun, and the second colour's w holds a
    // model's share of the sun.
    sun_way: vec4<f32>,
    sun_colour: vec4<f32>,
    sun_curve: vec4<f32>,
    // Secondary live sun (way with w 1 when present, and linear colour).
    sun2_way: vec4<f32>,
    sun2_colour: vec4<f32>,
    entries: array<GpuProbe, 1024>,
    // The source of the room's light each model's shadow takes
    // (`light_probes.rs`'s `room_light`). The xyz part is the direction
    // toward it, and w how many radians it spans across its half. The w
    // part is 0 for a model with none (`room_light_of`).
    room_lights: array<vec4<f32>, 1024>,
}

// `probe_list.mode` under `KJK_MODEL_LIGHT` (`light_probes::Term`): every
// surface shows one part of its light alone, with no texture. A room shows
// its whole light in each of them, so a model's part can be measured
// against the floor beside it.
const TERM_WHOLE: u32 = 2u;
const TERM_PROBES: u32 = 3u;
const TERM_ABOVE: u32 = 4u;
const TERM_SIDES: u32 = 5u;
const TERM_LAMPS: u32 = 6u;
const TERM_FITTED: u32 = 7u;
const TERM_GLOW: u32 = 8u;
const TERM_FLOOR: u32 = 9u;
// Every probed model in magenta, to find its pixels in a picture.
const TERM_MASK: u32 = 10u;
// How many models `probe_list` has an entry for (`light_probes::PROBE_SLOTS`).
const PROBE_SLOTS: u32 = 1024u;
// The probe light never goes below this share of the area's flat ambient,
// so a model in a dark spot is never black. Tuned with captures.
const PROBE_FLOOR: f32 = 0.35;

// `GpuBox::tiles.z` when the box itself casts.
const BOX_CASTS: u32 = 1u;
// Set in `GpuBox::tiles.z` when the box casts as the rounded shape that
// fits in it: a standing droid, whose box's corners stand well beyond it
// (`shadows.rs`'s `BOXY_FILL`).
const BOX_ROUND: u32 = 2u;
// No kept tile.
const NO_TILE: u32 = 0xffffffffu;

// Flags: see `material.rs`.
const DISCARD_ZERO_ALPHA: u32 = 1u;
const OPAQUE_ALPHA: u32 = 2u;
const ENVMAP: u32 = 4u;
const HAS_LIGHTMAP: u32 = 8u;
const STATIC: u32 = 16u;
const UNLIT: u32 = 32u;
const VERTEX_ALPHA: u32 = 64u;
const FOG: u32 = 128u;
const OPAQUE_TEXTURE: u32 = 256u;
const ADD_FADE: u32 = 512u;
const SHADOWED: u32 = 1024u;
const ROOM: u32 = 2048u;
const RECOLOUR: u32 = 4096u;
const SPHERE_ENVMAP: u32 = 8192u;
// Lit evenly (a mine's dome): the area's ambient whatever the mesh's
// ambient colour, and every lamp's light whichever way the surface faces.
const EVEN_LIGHT: u32 = 16384u;
// A model of an area, lit by the light probes under Enhanced lighting.
const PROBED: u32 = 32768u;
// A room's lamp that the files do not set to glow: its glow shows only on
// its texture's bright texels.
const LAMP_TEXELS: u32 = 65536u;
// A room's surface with no lightmap in an area whose bake asks for it to be
// dark (`material.rs`'s `DARK_UNLIT`).
const DARK_UNLIT: u32 = 131072u;
// A room's surface with a lightmap, opaque or not (`material.rs`).
const ROOM_LIGHTMAP: u32 = 262144u;
// A placeable's mesh whose vertex colours hold its baked light
// (`material.rs`, `placeable_light.rs`).
const VERTEX_LIGHT: u32 = 524288u;
// Such a mesh takes none of the game's own lamps (`material.rs`).
const VERTEX_LIGHT_ALONE: u32 = 1048576u;
// What such a surface keeps under the baked trial, in place of half of full
// light. The fitted lights add to it.
const BAKED_UNLIT_LIGHT: f32 = 0.12;
// What `params.self_illum.w` holds on a prop whose glow stands in for the
// room's light (`material::ROOM_GLOW`). Every other material holds 1.
const ROOM_GLOW: f32 = 2.0;
// Under the baked trial a door's or a placeable's dull glow is at most this
// many times the light the probes hold where it stands.
const GLOW_BY_ROOM: f32 = 2.0;
// A punch-through surface: alpha not above `PUNCH_THROUGH_CUT` is left out
// (`material::PUNCH_THROUGH_CUT`, the same number).
const PUNCH_THROUGH: u32 = 2097152u;
const PUNCH_THROUGH_CUT: f32 = 0.35;
// Water (`material::OdysseyMaterial::water`): the base texture is its bump
// map's frame of heights, and the env map alone is drawn.
const WATER: u32 = 4194304u;
// Drawn on an overlay/fade layer (`material::ON_TOP`), keeping stored
// gamma-encoded values.
const ON_TOP: u32 = 8388608u;
// The lightmap holds true linear HDR radiance (`.klm`), skipping gamma decode and `BAKED_GAIN`.
const LINEAR_LIGHTMAP: u32 = 16777216u;
// Phase 4 PBR flags (`material.rs`).
const HAS_BUMPMAP: u32 = 33554432u;
const HAS_NORMAL_MAP: u32 = 67108864u;
const HAS_PBR_RM: u32 = 134217728u;
const HAS_DIR_LIGHTMAP: u32 = 268435456u;
const OPAQUE_SURFACE: u32 = 536870912u;
const OPAQUE_WATER: u32 = 1073741824u;
const SHORE_WATER: u32 = 2147483648u;
// Bits of `LightList::enhanced` (`material.rs`).
const ENHANCED_BIT: u32 = 1u;
const LINEAR_MAIN_BIT: u32 = 2u;
const PBR_BIT: u32 = 4u;
const CONTACT_SHADOWS_BIT: u32 = 8u;
const MODERN_WATER_BIT: u32 = 16u;
const SSR_BIT: u32 = 32u;
const SOFT_PARTICLES_BIT: u32 = 64u;
const RT_DIRECT_BIT: u32 = 128u;
const RT_GI_BIT: u32 = 256u;
const RT_REFLECTIONS_BIT: u32 = 512u;
const DDGI_NEAR_DIM_X: u32 = 16u;
const DDGI_NEAR_DIM_Y: u32 = 8u;
const DDGI_NEAR_DIM_Z: u32 = 16u;
const DDGI_NEAR_COUNT: u32 = 2048u;
const DDGI_FAR_DIM_X: u32 = 16u;
const DDGI_FAR_DIM_Y: u32 = 16u;
const DDGI_FAR_DIM_Z: u32 = 16u;
const DDGI_FAR_BASE: u32 = 2048u;
const DDGI_TOTAL_COUNT: u32 = 6144u;
const RT_DI_W: u32 = 960u;
const RT_DI_H: u32 = 540u;
const RT_DI_PIXELS: u32 = 518400u;
const PI: f32 = 3.14159265;
const BUMP_STRENGTH: f32 = 1.25;
const PBR_SPEC_CAP: f32 = 12.0;
// How far a bump of one texel's height step turns water's reflection. The
// games turn a bump map's heights into normals when they load it, and that
// step was not read. This number was chosen by eye on Dantooine's river:
// at 2 the ripples showed as dark blotches.
const WATER_BUMP: f32 = 1.0;
const LIGHT_DYNAMIC_TYPE_ALL: u32 = 1u;
// `GpuLight::kind.z` of a fight's light (`material::LIGHT_COMBAT`).
const LIGHT_COMBAT: u32 = 1u;
// `GpuLight::kind.w` of an animated room or placeable lamp (`material::LIGHT_SOURCE_ROOM_ANIMATED`).
const LIGHT_SOURCE_ROOM_ANIMATED: u32 = 1u;
// How much of a fight's light a surface turned away from it still takes.
// That is light thrown about a corridor.
// The share of a fight's light's radius within which it is at least half
// as strong as at the light.
// How strong a fight's light is on what it lights. Rooms and characters
// take the same strength.
const COMBAT_WRAP: f32 = 0.3;
const FIGHT_CORE: f32 = 0.45;
const FIGHT_GAIN: f32 = 1.5;
// The same under Enhanced lighting. It is lower, because the bolt, the
// blade or the flash is itself bright there.
const FIGHT_GAIN_ENHANCED: f32 = 1.0;
// A lightmap baked from the fitted lights is stored at 1 / `BAKED_GAIN`
// of its level (`kjk detail-bake --lights`, `GAIN` in `detail_bake.rs`).
const BAKED_GAIN: f32 = 2.0;
// What a character takes of the probes' light under the baked trial. The
// probes read the baked lightmaps, which are stored at 1 / `BAKED_GAIN`.
const BAKED_GAIN_PROBES: f32 = 2.0;
// How tight the highlight is that a fight's light leaves on a shiny
// surface, and how strong.
const HIGHLIGHT_POWER: f32 = 60.0;
const HIGHLIGHT_GAIN: f32 = 6.0;
// A fight's light lighting a point less than this is not traced for
// shadows there, nor added. It would not show.
const FAINT: f32 = 0.002;
// One area lamp lights a model with at most twice its colour. A room's
// mesh keeps its lamps uncapped. `light_probes::LAMP_MOST` must match.
const LAMP_MOST: f32 = 2.0;

fn lamp_strength(strength: f32, room: bool) -> f32 {
    return select(min(strength, LAMP_MOST), strength, room);
}
// How many rooms a fight's light can be kept from (`material::VIS_ROOMS`).
const VIS_ROOMS: u32 = 128u;
// Rec. 601 luma: how bright a baked light reads.
const LUMA: vec3<f32> = vec3<f32>(0.299, 0.587, 0.114);

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: OdysseyParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var base_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var base_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var lightmap_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var lightmap_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var envmap_texture: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var envmap_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<storage, read> lights: LightList;
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var<storage, read> shadows: ShadowList;
@group(constants::MATERIAL_BIND_GROUP) @binding(13) var<storage, read> boxes: BoxList;
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var<storage, read> animated: array<Animated, 1024>;
@group(constants::MATERIAL_BIND_GROUP) @binding(11) var sphere_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(12) var sphere_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(14) var tile_atlas: texture_depth_2d_array;
@group(constants::MATERIAL_BIND_GROUP) @binding(15) var tile_sampler: sampler_comparison;
@group(constants::MATERIAL_BIND_GROUP) @binding(16) var<storage, read> probe_list: ProbeList;
@group(constants::MATERIAL_BIND_GROUP) @binding(21) var bump_normal_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(22) var pbr_rm_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(23) var dir_lightmap_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(24) var water_spectrum_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(25) var water_spectrum_sampler: sampler;
struct WaterSdfParams {
    bounds: vec4<f32>,
    info: vec4<f32>,
    extra: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(26) var water_foam_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(27) var water_sdf_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(28) var water_sdf_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(29) var<storage, read> water_sdf_params: WaterSdfParams;
// A material's glow map, height map and paint coat (`material_maps.rs`),
// bound only for a material that has one of them (`material::MapsBound`).
@if(MATERIAL_MAPS) {
// `material_maps::MapParams`: glow x how bright the glow map is, y the
// height map's relief in metres. parallax x how deep the height map's black
// lies in metres, y how dark its self-shadowing is, z and w where it starts
// to fade and where it is gone. height_light x how much its recesses darken,
// y how dark its lamp shadows are, z how far the darkening reaches in
// metres, w how much of it dims highlights and reflections. paint x the
// clear coat's strength, y its roughness, z what is added to the roughness
// under it, w how bright the lights' highlights on it are. height_bounds x
// and y the least and the most depth of the height map, z the prepared
// map's mip shift, w unused (`HAS_PACKED_HEIGHT` says it is bound).
struct MapParams {
    glow: vec4<f32>,
    parallax: vec4<f32>,
    height_light: vec4<f32>,
    paint: vec4<f32>,
    height_bounds: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(32) var<uniform> maps: MapParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(33) var emissive_texture: texture_2d<f32>;
// The height map (`<diffuse>_h`): 128 is the surface, darker lies under it,
// down to `maps.parallax.x` metres at 0, and lighter above it.
@group(constants::MATERIAL_BIND_GROUP) @binding(34) var height_texture: texture_2d<f32>;
// The height map's prepared companion (`material_maps::prepare_height_aux`):
// R the occlusion of the whole reach, G the near occlusion, B the 3x3
// dilated highest height of each mip, A the 3x3 dilated lowest.
@group(constants::MATERIAL_BIND_GROUP) @binding(35) var height_aux_texture: texture_2d<f32>;
}
// The area's weather (`material::WeatherBound`), bound only for a material
// of an area whose look file sets its fog or its rain.
@if(MATERIAL_WEATHER) {
// `material::WeatherParams`: area x how much of the floor the puddles
// cover, y the least roughness of a dry floor, z how dense the fog of low
// ground is, w the height where it starts. wet x how wet the surface is, y the share of its colour a porous
// surface keeps, z how bright the highlights on the water film are, w how
// strongly water runs down in streaks. rain x the rain amount, 1 in heavy
// rain and 2.5 in a downpour, y 1 where the look file has rain. sky xyz
// where the low fog thins over the far sky and the most fog it keeps there,
// w how far from the floor's height puddles form.
struct WeatherParams {
    area: vec4<f32>,
    wet: vec4<f32>,
    rain: vec4<f32>,
    sky: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(36) var<uniform> weather: WeatherParams;
// The area's rain occlusion map (`kjk::rain_map`).
@group(constants::MATERIAL_BIND_GROUP) @binding(37) var rain_map_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(38) var<storage, read> rain_map_params: rain_map::RainMapParams;
// The rain map's sampler, which does not filter, for its gathers.
@group(constants::MATERIAL_BIND_GROUP) @binding(39) var rain_map_sampler: sampler;
// The puddles' field over the rain map's cells (`rain::PuddleField`).
@group(constants::MATERIAL_BIND_GROUP) @binding(40) var puddle_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(41) var puddle_sampler: sampler;
// The share of the sky's rain that reaches `world_pos` (`rain.rs`): 0 under
// a roof or a parked ship, 1 under open sky.
fn rain_exposure(world_pos: vec3<f32>) -> f32 {
    return rain_map::exposure_gathered(rain_map_texture, rain_map_sampler, rain_map_params, world_pos);
}
// The fog's near and far distances now: the material's, as the weather
// (`weather_air.rs`) moves them.
fn fog_range_now() -> vec2<f32> {
    return rain_map::fog_range_now(rain_map_params, params.fog_range.xy);
}
// The fog's colour now, as the weather shifts it.
fn fog_colour_now() -> vec3<f32> {
    return params.fog_color.rgb + select(vec3<f32>(0.0), rain_map_params.fog_shift.rgb, rain_map_params.weather.w > 0.5);
}
}
// The area's ground (`ground.rs`, `material::GroundBound`), bound only for
// a room's floor face whose texture the ground takes over, under Enhanced
// lighting.
@if(GROUND_LAYERS) {
// `ground::GroundParams`: bounds xy the mask's corner (game X and Y), z 1
// over its cell's side; info xy its cells across and along, z the view
// (0 off, 1 the map of the layers), w how many layers there are. Each
// layer's colour in the map (w 1 for a cover layer), and its shade: x, y
// the lightmap's brightness where it grows fully and where it stops, z 1
// when it grows only in shade.
// tiles: one over the metres each layer's picture covers. blend: x how
// much a surface's height counts where surfaces meet, y how close to the
// highest another is still mixed in, z 1 when the surfaces have pictures,
// w how deep the relief goes in metres.
// cover: x which layer the cover's pictures are (-1 for none), y how many
// levels, z how many tiles, w one over the metres a tile covers.
// cover_levels: each level's share of the pieces. cover_look: x the
// cover's roughness, y the share each tile shows, z how dark the ground
// is next to the pieces, w how high the pieces stand over the face in
// metres.
// look: x how dark the relief's own shadows are, y how much darker its
// hollows are, z how much the colour wanders over tens of metres, w how
// wet and glossy its hollows are.
// wall (`surface_walls.rs`): x 1 when the faces are rock walls, whose
// first surface is projected from the world's three axes in place of the
// mask's layers, y how sharply the three projections part, z how much
// their heights decide where one gives way to another, w how far each hex
// tile may turn (`wall_hex`; under 0 without hex tiling). wall_macro: x 1
// when a large picture (the second surface, `tiles.y` repeats a metre) lies
// over the rock, y how much its light and dark scale the colour, z how much
// its tilt adds to the normal, w how many of the rock's repeats its hex
// tiles are across. wall_wet: x how wet the whole rock is, y how much more
// the streaks where rain runs down are, z how much moss grows on its ledges,
// w which surface the moss is (its picture `tiles.z` repeats a metre).
struct GroundParams {
    bounds: vec4<f32>,
    info: vec4<f32>,
    colours: array<vec4<f32>, 4>,
    shade: array<vec4<f32>, 4>,
    tiles: vec4<f32>,
    blend: vec4<f32>,
    look: vec4<f32>,
    cover: vec4<f32>,
    cover_levels: vec4<f32>,
    cover_look: vec4<f32>,
    wall: vec4<f32>,
    wall_macro: vec4<f32>,
    wall_wet: vec4<f32>,
}
// Where the view ray met the ground's relief (`ground_parallax`): game X
// and Y, its height in metres over the face (under it for the surfaces'
// hollows, over it on the cover's pieces), and how much of the relief is
// drawn there. With the pixel's layer weights, footprint and face, for
// the relief's shadows (`ground_shadow`).
var<private> ground_hit: vec4<f32>;
var<private> ground_hit_w: vec4<f32>;
var<private> ground_hit_across: vec2<f32>;
var<private> ground_hit_along: vec2<f32>;
var<private> ground_hit_face: vec3<f32>;
// The cover's share at the pixel.
var<private> ground_hit_share: f32;
// A rock wall's shading normal in Bevy space (`wall_surface`).
var<private> wall_hit_normal: vec3<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(39) var ground_mask: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(40) var ground_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(41) var<storage, read> ground: GroundParams;
// Each surface layer's picture: its colour, and its height in alpha.
@group(constants::MATERIAL_BIND_GROUP) @binding(42) var ground_surfaces: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(43) var ground_surface_sampler: sampler;
// Each surface layer's normal X and Y (OpenGL) in RG, roughness in B and
// occlusion in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(44) var ground_surfaces_pbr: texture_2d_array<f32>;
// A cover's tiles, each level after the other: the colour with alpha, and
// the normal's X and Y (OpenGL) in RG, the height in B and each piece's
// rank, the order it fell in, in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(45) var ground_cover: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(46) var ground_cover_data: texture_2d_array<f32>;
// The cover's piece at a pixel: its colour, its data (alpha 0 when there
// is none) and how much of the cover lies around it.
struct CoverPiece {
    colour: vec3<f32>,
    data: vec4<f32>,
    there: bool,
    around: f32,
}
// The ground's surfaces at a pixel: the colour, the normal's X and Y along
// game X and Y, the roughness and the occlusion.
struct GroundPixel {
    colour: vec3<f32>,
    normal: vec2<f32>,
    roughness: f32,
    occlusion: f32,
}
// The weights of the ground's layers at `world` (Bevy space), from 0 to 2,
// each taken down where it grows only in shade and the lightmap there reads
// `lit` (Rec. 601 luma).
fn ground_weights(world: vec3<f32>, lit: f32) -> vec4<f32> {
    // Seen from above: game X is Bevy X, game Y is Bevy -Z.
    let game = vec2<f32>(world.x, -world.z);
    let uv = (game - ground.bounds.xy) * ground.bounds.z / ground.info.xy;
    var w = textureSampleLevel(ground_mask, ground_sampler, uv, 0.0) * 2.0;
    for (var i = 0u; i < 4u; i++) {
        let s = ground.shade[i];
        if s.z > 0.5 {
            w[i] *= 1.0 - smoothstep(s.x, s.y, lit);
        }
    }
    return w;
}
// The ground's surfaces at `world`. Each surface stands at its weight plus
// its height times `blend.x`; the highest one shows, mixed with those
// within `blend.y` of it, so moss creeps into the soil's hollows before it
// covers its bumps.
fn ground_surface(world: vec3<f32>, lit: f32, bias: f32, face: vec3<f32>, eye: vec3<f32>) -> GroundPixel {
    let w = ground_weights(world, lit);
    let flat_game = vec2<f32>(world.x, -world.z);
    // The footprint of the pixel, taken here where every pixel runs, and
    // widened by the view's mip bias.
    let sharp = exp2(bias);
    let across = dpdx(flat_game) * sharp;
    let along = dpdy(flat_game) * sharp;
    let fade = 1.0 - smoothstep(8.0, 16.0, distance(world, view.world_position));
    ground_hit_w = w;
    ground_hit_across = across;
    ground_hit_along = along;
    ground_hit_face = face;
    let cover_layer = i32(ground.cover.x);
    ground_hit_share = 0.0;
    if cover_layer >= 0 {
        ground_hit_share = clamp(w[u32(cover_layer)], 0.0, 1.0);
    }
    let game = ground_parallax(flat_game, face, eye, fade);
    let count = u32(ground.info.w);
    var colour: array<vec3<f32>, 4>;
    var pbr: array<vec4<f32>, 4>;
    var stand = vec4<f32>(-1.0e9);
    var highest = -1.0e9;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && w[i] > 0.004 {
            let t = ground.tiles[i];
            let texel = textureSampleGrad(ground_surfaces, ground_surface_sampler, game * t, i, across * t, along * t);
            pbr[i] = textureSampleGrad(ground_surfaces_pbr, ground_surface_sampler, game * t, i, across * t, along * t);
            colour[i] = texel.rgb;
            stand[i] = min(w[i], 1.0) + texel.a * ground.blend.x;
            highest = max(highest, stand[i]);
        }
    }
    var out = GroundPixel(vec3<f32>(0.0), vec2<f32>(0.0), 0.0, 0.0);
    var total = 0.0;
    for (var i = 0u; i < count; i++) {
        let share = max(stand[i] - highest + ground.blend.y, 0.0);
        out.colour += colour[i] * share;
        out.normal += (pbr[i].rg * 2.0 - 1.0) * share;
        out.roughness += pbr[i].b * share;
        out.occlusion += pbr[i].a * share;
        total += share;
    }
    let scale = 1.0 / max(total, 1.0e-5);
    out.colour *= scale;
    out.normal *= scale;
    out.roughness *= scale;
    out.occlusion *= scale;
    // The cover's pieces lie on top. The ground next to them is darker,
    // under their edges.
    var covered = false;
    if cover_layer >= 0 {
        let share = ground_hit_share;
        if share > 0.004 {
            let piece = ground_cover_piece(game, share, across, along);
            if piece.there {
                covered = true;
                out.colour = piece.colour;
                out.normal = piece.data.rg * 2.0 - 1.0;
                // Dark, wet pieces are glossier and pale, dry ones rougher,
                // around the cover's roughness.
                let pale = smoothstep(0.04, 0.2, dot(piece.colour, LUMA));
                out.roughness = clamp(ground.cover_look.x + (pale - 0.5) * 0.4, 0.05, 1.0);
                // A piece lying low, under others, sees less of the light.
                out.occlusion = mix(0.5, 1.0, sqrt(piece.data.b));
            } else {
                out.occlusion *= 1.0 - ground.cover_look.z * piece.around;
            }
        }
    }
    if !covered {
        // The height where the ray met the relief, 1 at its top.
        let top = clamp(1.0 + ground_hit.z / max(ground.blend.w * ground_hit.w, 1.0e-4), 0.0, 1.0);
        // (Off the cover's pieces the field is the surfaces' relief alone.)
        // The hollows are darker, and wet: glossier and a little darker
        // still.
        out.occlusion *= 1.0 - ground.look.y * (1.0 - top);
        let wet = ground.look.w * (1.0 - smoothstep(0.08, 0.4, top));
        out.roughness = mix(out.roughness, 0.3, wet);
        out.colour *= 1.0 - 0.25 * wet;
    }
    // Over tens of metres the colour and the roughness wander, so the
    // repeats do not line up far away.
    let wander = ground_wander(flat_game) * 2.0 - 1.0;
    let drift = ground_wander(flat_game * 0.61 + vec2<f32>(17.3, 5.1)) * 2.0 - 1.0;
    out.colour *= 1.0 + ground.look.z * wander;
    out.colour *= vec3<f32>(1.0 + 0.5 * ground.look.z * drift, 1.0, 1.0 - 0.5 * ground.look.z * drift);
    out.roughness = clamp(out.roughness + 0.4 * ground.look.z * wander, 0.05, 1.0);
    return out;
}
// A rock wall's surface at `world` (`surface_walls.rs`): the rock's
// picture (the first surface) projected along the world's three axes, each
// seen straight on, so the face's own UVs never stretch it. The projections
// part by the face's slope, sharpened by `wall.y`, and where two meet the
// one whose rock stands higher wins (`wall.z`). A second, large picture
// (`wall_macro`), many metres to a repeat, lays the cliff's big joints,
// ledges and stains over the rock: its light and dark scale the colour and
// its tilt adds to the normal.
// The floor's soil, linear: the mean of the 402dxn ground's soil picture.
// The foot of a rock wall blends into it (`wall_surface`).
const WALL_FOOT_SOIL: vec3<f32> = vec3<f32>(0.0185, 0.0131, 0.0055);

// `contact` is how far the pixel stands from the floor, from 0 on it to 1 at
// twice the height of the pile of soil at the wall's foot, which ends at 0.5
// (`wall_shape::AreaShape::contact_tangents`), 1 on a wall that does not
// carry it.
fn wall_surface(world: vec3<f32>, bias: f32, face: vec3<f32>, eye: vec3<f32>, contact: f32) -> GroundPixel {
    let sharp = exp2(bias);
    let dx = dpdx(world) * sharp;
    let dy = dpdy(world) * sharp;
    let s = select(vec3<f32>(-1.0), vec3<f32>(1.0), face >= vec3<f32>(0.0));
    let slope = pow(abs(face), vec3<f32>(ground.wall.y));
    let rock = wall_layer(world, dx, dy, s, slope, 0, ground.tiles.x, ground.wall_macro.w, ground.wall.w, 7.0);
    var out = GroundPixel(rock.colour, vec2<f32>(0.0), rock.roughness, rock.occlusion);
    var bent = rock.bent;
    // The rock's hollows see less of the sky.
    out.occlusion *= mix(0.5, 1.0, rock.height);
    var height = rock.height;
    if ground.wall_macro.x > 0.5 {
        let big = wall_layer(world, dx, dy, s, slope, 1, ground.tiles.y, 1.0, 0.1 * ground.wall.w, 2.0);
        out.colour *= mix(vec3<f32>(1.0), 2.0 * big.colour, ground.wall_macro.y);
        out.occlusion *= mix(1.0, big.occlusion, ground.wall_macro.y);
        bent += big.bent * ground.wall_macro.z;
        height = mix(height, big.height, 0.4);
    }
    // The pile of soil at the foot of the wall is soil all over; above it
    // the soil thins out on the rock along a ragged line, highest in the
    // rock's hollows. The soil does not show the rock's cracks and layers.
    let ragged = ground_wander(world.xz * 2.3 + vec2<f32>(world.y * 1.7, 5.3)) - 0.5;
    let foot = 1.0 - smoothstep(0.45, 0.75, contact - 0.2 * ragged - 0.15 * (0.5 - height));
    // The floor's own soil picture when the rock has it (its surface plus
    // one in `look.w`, its repeat in `tiles.w`), else its mean colour.
    var soil = WallLayer(WALL_FOOT_SOIL, 0.85, 1.0, 0.5, vec3<f32>(0.0));
    if ground.look.w > 0.5 {
        soil = wall_layer(world, dx, dy, s, slope, i32(ground.look.w) - 1, ground.tiles.w, 1.0, 1.0, 5.0);
    }
    let shaded = normalize(face + mix(bent, soil.bent, foot));
    // Water: the whole rock is a little wet, and much wetter in streaks
    // where rain runs down the steep faces. Wet rock is darker and
    // glossier, and its hollows are the wettest.
    let streak = wall_streaks(world, face) * (1.0 - smoothstep(0.5, 0.85, abs(face.y)));
    let wet = clamp(ground.wall_wet.x + ground.wall_wet.y * streak, 0.0, 1.0) * mix(1.0, 0.7, height);
    out.colour *= 1.0 - 0.4 * wet;
    out.colour = mix(vec3<f32>(dot(out.colour, LUMA)), out.colour, 1.0 + 0.2 * wet);
    // Not a mirror: a film of water on rough stone still scatters the sky.
    out.roughness = mix(out.roughness, mix(0.3, 0.16, streak), wet);
    // The foot of the wall: soil, mud and moss creep up the rock from the
    // floor, highest in its hollows, along a ragged line, so the floor runs
    // into the rock instead of stopping at a straight seam.
    out.colour = mix(out.colour, soil.colour, foot);
    out.roughness = mix(out.roughness, soil.roughness, foot);
    out.occlusion *= mix(1.0, 0.8, foot);
    // Soil up the wall: it gathers on the faces that look up, in clumps,
    // more in the hollows than on the bumps, and rain leaves faint stains
    // of it in its streaks. Moss grows on it.
    let ledge = smoothstep(0.3, 0.7, shaded.y) * mix(0.5, 1.0, 1.0 - height);
    let patches = smoothstep(0.35, 0.65, ground_wander(world.xz * 1.1 + vec2<f32>(world.y * 0.6, 8.7)));
    let dirt = clamp(ledge * patches + 0.25 * streak * patches, 0.0, 1.0);
    out.colour = mix(out.colour, soil.colour, 0.85 * dirt);
    out.roughness = mix(out.roughness, soil.roughness, dirt);
    // Moss on ledges and on faces that look up, in clumps a few metres
    // across, filling the rock's hollows before it covers its bumps.
    var normal = shaded;
    if ground.wall_wet.z > 0.0 {
        // Moss holds where the rock looks up, down to its small ledges on
        // steep faces, never under an overhang, and best in its hollows.
        let up = smoothstep(0.25, 0.6, shaded.y) * smoothstep(-0.25, 0.2, face.y) * mix(1.0, 0.4, height);
        let clumps = smoothstep(0.35, 0.65, ground_wander(world.xz * 1.8 + vec2<f32>(world.y * 0.7, 3.1)));
        let moss = wall_layer(world, dx, dy, s, slope, i32(ground.wall_wet.w), ground.tiles.z, 1.0, 1.0, 5.0);
        let want = ground.wall_wet.z * (up * clumps + 0.3 * foot * clumps + 0.2 * dirt);
        let share = smoothstep(0.35, 0.6, want + 0.35 * (moss.height - height));
        out.colour = mix(out.colour, moss.colour, share);
        out.roughness = mix(out.roughness, moss.roughness, share);
        out.occlusion = mix(out.occlusion, moss.occlusion, share);
        let moss_normal = normalize(face + moss.bent);
        normal = normalize(mix(shaded, moss_normal, share));
    }
    // Seen edge on, the rock's bumps hide its cracks, so the cracks'
    // occlusion fades as the view grazes the wall (Naughty Dog, SIGGRAPH
    // 2016). A third of it stays, because KOTOR's camera sees corridor walls
    // at grazing angles most of the time.
    let graze = smoothstep(0.0, 0.45, abs(dot(eye, face)));
    out.occlusion = mix(1.0, out.occlusion, mix(0.35, 1.0, graze));
    let cracks = out.occlusion;
    // In a canyon the sky is overhead: a bump tilted up sees more of it
    // than one tilted down, so the relief reads under soft light from every
    // side, where the normal map alone shows little.
    out.occlusion *= mix(0.4, 1.0, smoothstep(-0.7, 0.7, normal.y));
    wall_hit_normal = normal;
    // What the rock mirrors: a crack sees little of the sky (Lagarde and
    // de Rousiers 2014), and a reflection that points into the wall sees
    // none (the horizon fade of Filament).
    let ndotv = max(dot(normal, eye), 0.0);
    let ao = clamp(out.occlusion, 0.1, 1.0);
    var spec_open = clamp(pow(ndotv + ao, exp2(-16.0 * out.roughness - 1.0)) - 1.0 + ao, 0.0, 1.0);
    let horizon = min(1.0 + dot(reflect(-eye, normal), face), 1.0);
    spec_open *= horizon * horizon;
    surface_open = vec3<f32>(cracks, ao, spec_open);
    // Over tens of metres the colour and the roughness wander, so the
    // repeats do not line up far away.
    let flat = vec2<f32>(world.x + 0.6 * world.y, -world.z + 0.8 * world.y);
    let wander = ground_wander(flat) * 2.0 - 1.0;
    let drift = ground_wander(flat * 0.61 + vec2<f32>(17.3, 5.1)) * 2.0 - 1.0;
    out.colour *= 1.0 + ground.look.z * wander;
    out.colour *= vec3<f32>(1.0 + 0.5 * ground.look.z * drift, 1.0, 1.0 - 0.5 * ground.look.z * drift);
    out.roughness = clamp(out.roughness + 0.4 * ground.look.z * wander, 0.05, 1.0);
    return out;
}
// How much rain runs down a steep face at `world`, from 0 to 1: thin
// streaks a metre or two apart and many metres long, projected along X and
// Z by the face's slope.
fn wall_streaks(world: vec3<f32>, face: vec3<f32>) -> f32 {
    let along_x = ground_value_noise(vec2<f32>(world.z * 1.3, world.y * 0.09 + world.z * 0.05));
    let along_z = ground_value_noise(vec2<f32>(world.x * 1.3, world.y * 0.09 + world.x * 0.05) + vec2<f32>(7.3, 1.7));
    let w = abs(face.x) / max(abs(face.x) + abs(face.z), 1.0e-4);
    let n = mix(along_z, along_x, w);
    let fade = ground_value_noise(vec2<f32>((world.x + world.z) * 0.2, world.y * 0.15) + vec2<f32>(2.1, 9.4));
    return smoothstep(0.6, 0.85, n) * smoothstep(0.3, 0.7, fade);
}
// One picture of a rock wall projected along the three axes: its colour,
// roughness, occlusion, height, and its normal map's tilt in Bevy space.
struct WallLayer {
    colour: vec3<f32>,
    roughness: f32,
    occlusion: f32,
    height: f32,
    bent: vec3<f32>,
}
// Picture `layer` at `tile` repeats a metre, projected along the world's
// three axes with weights `slope`, each projection hex tiled with hexagons
// `hex` repeats across that turn up to `turn` of a full turn. Each
// projection's UVs are turned so its normal map points the way the face
// does.
fn wall_layer(world: vec3<f32>, wdx: vec3<f32>, wdy: vec3<f32>, s: vec3<f32>, slope: vec3<f32>, layer: i32, tile: f32, hex: f32, turn: f32, contrast: f32) -> WallLayer {
    let p = world * tile;
    let dx = wdx * tile;
    let dy = wdy * tile;
    let tx = wall_hex(vec2<f32>(-s.x * p.z, -p.y), vec2<f32>(-s.x * dx.z, -dx.y), vec2<f32>(-s.x * dy.z, -dy.y), layer, hex, turn, contrast);
    let ty = wall_hex(vec2<f32>(p.x, s.y * p.z) + vec2<f32>(0.37, 0.71), vec2<f32>(dx.x, s.y * dx.z), vec2<f32>(dy.x, s.y * dy.z), layer, hex, turn, contrast);
    let tz = wall_hex(vec2<f32>(s.z * p.x, -p.y) + vec2<f32>(0.53, 0.19), vec2<f32>(s.z * dx.x, -dx.y), vec2<f32>(s.z * dy.x, -dy.y), layer, hex, turn, contrast);
    var w = slope * exp2(ground.wall.z * vec3<f32>(tx.colour.a, ty.colour.a, tz.colour.a));
    w /= max(w.x + w.y + w.z, 1.0e-5);
    var out: WallLayer;
    out.colour = tx.colour.rgb * w.x + ty.colour.rgb * w.y + tz.colour.rgb * w.z;
    out.roughness = tx.pbr.b * w.x + ty.pbr.b * w.y + tz.pbr.b * w.z;
    out.occlusion = tx.pbr.a * w.x + ty.pbr.a * w.y + tz.pbr.a * w.z;
    out.height = tx.colour.a * w.x + ty.colour.a * w.y + tz.colour.a * w.z;
    let nx = wall_tangent_normal(tx.pbr);
    let ny = wall_tangent_normal(ty.pbr);
    let nz = wall_tangent_normal(tz.pbr);
    let bent_x = vec3<f32>(0.0, nx.y, -s.x * nx.x);
    let bent_y = vec3<f32>(ny.x, 0.0, -s.y * ny.y);
    let bent_z = vec3<f32>(s.z * nz.x, nz.y, 0.0);
    out.bent = bent_x * w.x + bent_y * w.y + bent_z * w.z;
    return out;
}
// A rock picture's colour and pbr texels at one place.
struct WallTexel {
    colour: vec4<f32>,
    pbr: vec4<f32>,
}
// Picture `layer` at `uv` with hex tiling (Mikkelsen, "Practical Real-Time
// Hex-Tiling", JCGT 2022), so its repeats do not line up: the picture is
// cut into hexagons `hex` repeats apart, each shifted and turned by its own
// random amount (up to `turn` of a full turn), and where hexagons meet, the
// rock standing higher wins, sharply as `contrast` is high (7 for a
// rock's grain, 2 for a large picture whose features would show the
// hexagons' straight edges). The normal map's tilt is turned back with its
// hexagon. `turn` under 0 samples the picture plainly.
fn wall_hex(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, layer: i32, hex: f32, turn: f32, contrast: f32) -> WallTexel {
    if turn < 0.0 {
        return WallTexel(
            textureSampleGrad(ground_surfaces, ground_surface_sampler, uv, layer, ddx, ddy),
            textureSampleGrad(ground_surfaces_pbr, ground_surface_sampler, uv, layer, ddx, ddy));
    }
    let k = 1.0 / max(hex, 0.05);
    let g = uv * k;
    let skewed = vec2<f32>(g.x, -0.57735027 * g.x + 1.15470054 * g.y);
    let base = floor(skewed);
    var f = vec3<f32>(fract(skewed), 0.0);
    f.z = 1.0 - f.x - f.y;
    let s = step(0.0, -f.z);
    let s2 = 2.0 * s - 1.0;
    let bary = vec3<f32>(-f.z * s2, s - f.y * s2, s - f.x * s2);
    let verts = array<vec2<f32>, 3>(base + vec2<f32>(s, s), base + vec2<f32>(s, 1.0 - s), base + vec2<f32>(1.0 - s, s));
    var colours: array<vec4<f32>, 3>;
    var pbrs: array<vec4<f32>, 3>;
    var heights = vec3<f32>(0.0);
    for (var i = 0; i < 3; i++) {
        let v = verts[i];
        let centre = vec2<f32>(v.x, 0.5 * v.x + 0.8660254 * v.y) / k;
        var angle = abs(v.x * v.y) + abs(v.x + v.y) + 3.14159265;
        angle = angle - 6.2831853 * floor(angle / 6.2831853);
        if angle > 3.14159265 {
            angle -= 6.2831853;
        }
        angle *= turn;
        let cs = cos(angle);
        let sn = sin(angle);
        let shift = fract(sin(vec2<f32>(dot(v, vec2<f32>(127.1, 311.7)), dot(v, vec2<f32>(269.5, 183.3)))) * 43758.5453);
        let q = uv - centre;
        let st = vec2<f32>(q.x * cs + q.y * sn, -q.x * sn + q.y * cs) + centre + shift;
        let dx1 = vec2<f32>(ddx.x * cs + ddx.y * sn, -ddx.x * sn + ddx.y * cs);
        let dy1 = vec2<f32>(ddy.x * cs + ddy.y * sn, -ddy.x * sn + ddy.y * cs);
        colours[i] = textureSampleGrad(ground_surfaces, ground_surface_sampler, st, layer, dx1, dy1);
        var p = textureSampleGrad(ground_surfaces_pbr, ground_surface_sampler, st, layer, dx1, dy1);
        let n = p.rg * 2.0 - 1.0;
        p = vec4<f32>(vec2<f32>(cs * n.x - sn * n.y, sn * n.x + cs * n.y) * 0.5 + 0.5, p.ba);
        pbrs[i] = p;
        heights[i] = colours[i].a;
    }
    var w = bary * mix(vec3<f32>(1.0), heights, 0.9 * contrast / 7.0);
    w = pow(max(w, vec3<f32>(0.0)), vec3<f32>(contrast));
    w /= max(w.x + w.y + w.z, 1.0e-6);
    return WallTexel(
        colours[0] * w.x + colours[1] * w.y + colours[2] * w.z,
        pbrs[0] * w.x + pbrs[1] * w.y + pbrs[2] * w.z);
}
// A normal map's texel (X and Y, OpenGL, in RG) as a normal in its
// picture's own frame: X along U, Y up the picture, Z out of it.
fn wall_tangent_normal(pbr: vec4<f32>) -> vec3<f32> {
    let xy = pbr.rg * 2.0 - 1.0;
    return vec3<f32>(xy, sqrt(max(1.0 - dot(xy, xy), 0.0)));
}
// The piece of the cover's tile `tile` at `game` where `share` of its
// pieces lie. Its level is the first that holds that share. A piece of it
// shows if it fell early enough (its rank is under the share); otherwise
// the level under it shows. The second tile is turned 30 degrees and
// shifted.
fn ground_cover_tile(game: vec2<f32>, share: f32, tile: u32, across: vec2<f32>, along: vec2<f32>) -> CoverPiece {
    let angle = f32(tile) * 0.5236;
    let turn = mat2x2<f32>(cos(angle), sin(angle), -sin(angle), cos(angle));
    let k = ground.cover.w;
    let at = (turn * game) * k + f32(tile) * vec2<f32>(0.37, 0.71);
    let dx = (turn * across) * k;
    let dy = (turn * along) * k;
    let levels = u32(ground.cover.y);
    var upper = levels - 1u;
    for (var i = 0u; i < levels; i++) {
        if ground.cover_levels[i] >= share {
            upper = i;
            break;
        }
    }
    let first = tile * levels;
    var piece = CoverPiece(vec3<f32>(0.0), vec4<f32>(0.5, 0.5, 0.0, 1.0), false, 0.0);
    // How much of the cover lies within a few centimetres, from the level's
    // blurred alpha.
    let fill = clamp(share / ground.cover_levels[upper], 0.0, 1.0);
    // Near (about 5 cm) and wider (about 15 cm), the wider one softer.
    let near = textureSampleLevel(ground_cover, ground_surface_sampler, at, first + upper, 5.0).a;
    let wide = textureSampleLevel(ground_cover, ground_surface_sampler, at, first + upper, 6.5).a;
    piece.around = max(near, 0.6 * wide) * fill;
    var colour = textureSampleGrad(ground_cover, ground_surface_sampler, at, first + upper, dx, dy);
    var data = textureSampleGrad(ground_cover_data, ground_surface_sampler, at, first + upper, dx, dy);
    if !(colour.a > 0.5 && data.a < share) && upper > 0u {
        colour = textureSampleGrad(ground_cover, ground_surface_sampler, at, first + upper - 1u, dx, dy);
        data = textureSampleGrad(ground_cover_data, ground_surface_sampler, at, first + upper - 1u, dx, dy);
    } else if !(colour.a > 0.5 && data.a < share) {
        return piece;
    }
    if colour.a > 0.5 {
        piece.colour = colour.rgb;
        // The normal back from the tile's turn to the ground's.
        let n = transpose(turn) * (data.rg * 2.0 - 1.0);
        piece.data = vec4<f32>(n * 0.5 + 0.5, data.b, data.a);
        piece.there = true;
    }
    return piece;
}
// The cover's piece at `game` where `share` of it lies, from its tiles: the
// highest piece of the two, each tile showing a little over half.
fn ground_cover_piece(game: vec2<f32>, share: f32, across: vec2<f32>, along: vec2<f32>) -> CoverPiece {
    let tiles = u32(ground.cover.z);
    let each = select(share, share * ground.cover_look.y, tiles > 1u);
    var best = ground_cover_tile(game, each, 0u, across, along);
    if tiles > 1u {
        let other = ground_cover_tile(game, each, 1u, across, along);
        if other.there && (!best.there || other.data.b > best.data.b) {
            let around = max(best.around, other.around);
            best = other;
            best.around = around;
        } else {
            best.around = max(best.around, other.around);
        }
    }
    return best;
}
// A smooth noise from 0 to 1 over the ground at `game`: two value noises,
// one with cells of 9 m and one of 23 m.
fn ground_wander(game: vec2<f32>) -> f32 {
    return 0.6 * ground_value_noise(game / 9.0) + 0.4 * ground_value_noise(game / 23.0 + vec2<f32>(3.7, 1.9));
}
fn ground_value_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let u = f * f * (3.0 - 2.0 * f);
    let a = ground_hash(cell);
    let b = ground_hash(cell + vec2<f32>(1.0, 0.0));
    let c = ground_hash(cell + vec2<f32>(0.0, 1.0));
    let d = ground_hash(cell + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
fn ground_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}
// The directions of game X and game Y along a face with normal `face`.
fn ground_along_x(face: vec3<f32>) -> vec3<f32> {
    return safe_normalize(vec3<f32>(1.0, 0.0, 0.0) - face * face.x, vec3<f32>(1.0, 0.0, 0.0));
}
fn ground_along_y(face: vec3<f32>) -> vec3<f32> {
    // Game Y is Bevy -Z.
    return safe_normalize(vec3<f32>(0.0, 0.0, -1.0) + face * face.z, vec3<f32>(0.0, 0.0, -1.0));
}
// The height in metres of the surfaces' relief at `game` for the pixel
// being drawn, under the face.
fn ground_relief(game: vec2<f32>) -> f32 {
    let height = ground_height(game, ground_hit_w, ground_hit_across, ground_hit_along);
    return -(1.0 - height) * ground.blend.w * ground_hit.w;
}
// The height in metres of the cover's piece at `game` over the relief
// under it, 0 where there is none.
fn ground_cover_height(game: vec2<f32>) -> f32 {
    if ground_hit_share > 0.004 {
        let piece = ground_cover_piece(game, ground_hit_share, ground_hit_across, ground_hit_along);
        if piece.there {
            return piece.data.b * ground.cover_look.w * ground_hit.w;
        }
    }
    return 0.0;
}
// The height in metres of the ground over the face at `game`: the
// surfaces' relief, under the face, and the cover's pieces lying on it.
fn ground_field(game: vec2<f32>) -> f32 {
    return ground_relief(game) + ground_cover_height(game);
}
// The highest the ground can stand over the face at the pixel.
fn ground_field_top() -> f32 {
    return select(0.0, ground.cover_look.w * ground_hit.w, ground_hit_share > 0.004);
}
// Where the view ray toward `eye` (from the pixel to the camera) meets the
// ground under the pixel at `game`. The ray steps down through the
// surfaces' relief, times `fade`. The cover's pieces lie on the relief and
// follow it. They are thin and lie in steps on each other, which parallax
// would smear, so their own height only casts their shadows
// (`ground_shadow`). From 12 steps along the ray seen from above to 32 seen low,
// then a straight line between the last two. Seen very low the relief
// eases off, where its steps would streak.
fn ground_parallax(game: vec2<f32>, face: vec3<f32>, eye: vec3<f32>, far_fade: f32) -> vec2<f32> {
    let up = dot(eye, face);
    let fade = far_fade * smoothstep(0.08, 0.35, up);
    ground_hit = vec4<f32>(game, 0.0, fade);
    let top = 0.0;
    let bottom = ground.blend.w * fade;
    if ground_field_top() + bottom < 0.001 || up < 0.05 {
        ground_hit.z = ground_field(game);
        return game;
    }
    let side = vec2<f32>(dot(eye, ground_along_x(face)), dot(eye, ground_along_y(face)));
    // How far across the ground the ray goes for each metre it sinks.
    let slant = -side / up;
    let steps = mix(32.0, 12.0, up);
    let span = max(top + bottom, 1.0e-4);
    var sunk = -top;
    var above = sunk + ground_relief(game + slant * sunk);
    var last_sunk = sunk;
    var last_above = above;
    for (var i = 0; i < 32; i++) {
        if above >= 0.0 || f32(i) >= steps {
            break;
        }
        last_sunk = sunk;
        last_above = above;
        sunk += span / steps;
        // The ray's height is -sunk; the ground stands over it by `above`.
        above = sunk + ground_relief(game + slant * sunk);
    }
    // Where the ray crossed the relief between the last two steps.
    let cross = select(clamp(-last_above / max(above - last_above, 1.0e-6), 0.0, 1.0), 0.0, bottom < 0.001);
    let on_relief = game + slant * mix(last_sunk, sunk, cross);
    ground_hit = vec4<f32>(on_relief, ground_field(on_relief), fade);
    return on_relief;
}
// How much of the light from `light` reaches the ground where the view ray
// met it, past the cover's pieces and the bumps between it and the light:
// eight steps up toward the light, darker the more the ground stands over
// the ray.
fn ground_shadow(light: vec3<f32>) -> f32 {
    let face = ground_hit_face;
    let rise = dot(light, face);
    let strength = ground.look.x * smoothstep(0.03, 0.25, rise);
    let climb = ground_field_top() - ground_hit.z;
    if strength < 0.001 || climb < 0.002 {
        return 1.0;
    }
    let side = vec2<f32>(dot(light, ground_along_x(face)), dot(light, ground_along_y(face)));
    // How far across the ground the ray to the light goes for each metre it
    // climbs, at most as far as a light 10 degrees up would.
    let reach = side / max(rise, 0.18);
    var blocked = 0.0;
    for (var i = 1; i <= 8; i++) {
        let up = climb * f32(i) / 8.0;
        let over = ground_field(ground_hit.xy + reach * up) - (ground_hit.z + up);
        blocked = max(blocked, over / up);
    }
    return 1.0 - strength * clamp(blocked * 4.0, 0.0, 1.0);
}
// The ground's blended height at `game`, from 0 (its deepest) to 1 (its
// top), with the layers' weights `w` of the pixel and its footprint.
fn ground_height(game: vec2<f32>, w: vec4<f32>, across: vec2<f32>, along: vec2<f32>) -> f32 {
    let count = u32(ground.info.w);
    var height = vec4<f32>(0.0);
    var stand = vec4<f32>(-1.0e9);
    var highest = -1.0e9;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && w[i] > 0.004 {
            let t = ground.tiles[i];
            height[i] = textureSampleGrad(ground_surfaces, ground_surface_sampler, game * t, i, across * t, along * t).a;
            stand[i] = min(w[i], 1.0) + height[i] * ground.blend.x;
            highest = max(highest, stand[i]);
        }
    }
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0u; i < count; i++) {
        let share = max(stand[i] - highest + ground.blend.y, 0.0);
        sum += height[i] * share;
        total += share;
    }
    return sum / max(total, 1.0e-5);
}
// The shading normal of a face with normal `face` under the ground's
// `normal` (X and Y along game X and Y, which are Bevy X and -Z).
fn ground_shading_normal(face: vec3<f32>, normal: vec2<f32>) -> vec3<f32> {
    let along_x = ground_along_x(face);
    let along_y = ground_along_y(face);
    let up = sqrt(max(1.0 - dot(normal, normal), 0.0));
    return normalize(along_x * normal.x + along_y * normal.y + face * up);
}
// The map view's colour at `world`: the strongest surface layer's colour,
// with each cover layer's colour laid over it by its share (its weight, up
// to 1), in stripes so the surface under it still shows.
fn ground_map_colour(world: vec3<f32>, lit: f32) -> vec3<f32> {
    let w = ground_weights(world, lit);
    let count = u32(ground.info.w);
    var best = 4u;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && (best == 4u || w[i] > w[best]) {
            best = i;
        }
    }
    var colour = vec3<f32>(0.05);
    if best < 4u && w[best] > 0.0 {
        colour = ground.colours[best].rgb;
    }
    // Stripes 60 cm apart, across the diagonal.
    let stripe = fract((world.x - world.z) / 0.6) < 0.5;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w > 0.5 && stripe {
            colour = mix(colour, ground.colours[i].rgb, clamp(w[i], 0.0, 1.0));
        }
    }
    return colour;
}
}
// The map of the ground's layers (`ground::GroundView::Masks`): a floor the
// ground takes over shows the colour of its strongest layer, unlit, in
// place of `value`.
fn with_ground_map(in: VertexOutput, value: vec4<f32>) -> vec4<f32> {
@if(GROUND_LAYERS) {
    if u32(ground.info.z) == 1u {
        var lit = 1.0;
@if(HAS_LIGHTMAP_TEX && VERTEX_UVS_B) {
        if (params.flags & HAS_LIGHTMAP) != 0u {
            lit = dot(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0).rgb, LUMA);
        }
}
        return vec4<f32>(ground_map_colour(in.world_position.xyz, lit), 1.0);
    }
    // The lightmap's brightness under the ground (`GroundView::Shade`), to
    // set the layers' shade by: blue under 0.1, cyan 0.2, green 0.3,
    // yellow 0.4, red 0.5 and over.
    if u32(ground.info.z) == 2u {
        var lit = 1.0;
@if(HAS_LIGHTMAP_TEX && VERTEX_UVS_B) {
        if (params.flags & HAS_LIGHTMAP) != 0u {
            lit = dot(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0).rgb, LUMA);
        }
}
        let t = clamp(lit / 0.5, 0.0, 1.0) * 4.0;
        let ramp = array<vec3<f32>, 5>(
            vec3<f32>(0.1, 0.2, 1.0), vec3<f32>(0.0, 0.9, 0.9), vec3<f32>(0.1, 0.9, 0.2),
            vec3<f32>(1.0, 0.9, 0.1), vec3<f32>(1.0, 0.15, 0.1));
        let i = min(u32(t), 3u);
        return vec4<f32>(mix(ramp[i], ramp[i + 1u], t - f32(i)), 1.0);
    }
}
    return value;
}
@if(HAS_EMISSIVE_MAP) {
// The light the glow map (`<diffuse>_e`) adds at `uv`, linear.
fn glow_map(uv: vec2<f32>) -> vec3<f32> {
    let glow = textureSampleBias(emissive_texture, base_sampler, uv, view.mip_bias).rgb;
    return decode_22(glow) * maps.glow.x;
}

// `colour` with the glow map's light at `uv` added, under Enhanced lighting
// alone. `colour` is linear where `linear_output` says so, and else gamma
// encoded, as it is with MSAA and on blended surfaces.
fn add_glow(colour: vec3<f32>, uv: vec2<f32>, linear_output: bool, enhanced: bool) -> vec3<f32> {
    if linear_output {
        return colour + glow_map(uv);
    }
    if enhanced && (params.flags & ON_TOP) == 0u {
        return encode(decode(colour) + glow_map(uv));
    }
    return colour;
}
}
// The fitted lights' grid (`fitted_lights::grid`, `GRID_WORDS` / 4 long),
// or one `vec4` of zeros where no area has had fitted lights yet
// (`fitted_lights::NO_GRID`). A grid whose first word is 0 holds no light,
// and nothing past it is read. Only a run that may show the fitted lights
// reads it (`FITTED_LIGHTS`, `fitted_lights::in_shaders`).
@if(FITTED_LIGHTS) {
@group(constants::MATERIAL_BIND_GROUP) @binding(20) var<storage, read> fitted: array<vec4<u32>>;
}
@if(RAY_QUERIES) {
// The scene's acceleration structure: the casting characters, placeables
// and doors with the mask 1, and the rooms with the mask 2
// (`ray_structures.rs`). Bound only when the structures are available, and
// read only by a view that blends its frames, when the material loads this
// file with `enable wgpu_ray_query;` in front.
@group(constants::MATERIAL_BIND_GROUP) @binding(17) var scene_rays: acceleration_structure;
// The number of each geometry of the placeables' and the doors' merged
// structures, as the mesh's own instance would carry it
// (`ray_structures.rs`'s `numbers`).
@group(constants::MATERIAL_BIND_GROUP) @binding(18) var<storage, read> ray_numbers: array<u32>;

struct DdgiHeader {
    near_origin_flags: vec4<i32>,
    near_spacing_frame: vec4<f32>,
    far_origin_unused: vec4<i32>,
    far_spacing_maxd: vec4<f32>,
    cam_center: vec4<f32>,
    sky_ambient: vec4<f32>,
    bounce_params: vec4<f32>,
    far_params: vec4<f32>,
}

struct DdgiProbe {
    irrad: array<vec4<f32>, 6>,
    dyn_irrad: array<vec4<f32>, 6>,
    vis: array<vec4<f32>, 6>,
    cell_state: vec4<i32>,
    reloc: vec4<f32>,
}

struct DdgiVolume {
    header: DdgiHeader,
    probes: array<DdgiProbe, 6144>,
}

struct RtDirectHeader {
    dims_flags: vec4<u32>,
    vp_bounds: vec4<f32>,
    sun1_dir_on: vec4<f32>,
    sun1_col_sun2: vec4<f32>,
}

struct RtDirectTexel {
    irrad_depth: vec4<f32>,
    dom_sun: vec4<f32>,
    normal_sun2: vec4<f32>,
}

struct RtDirectGrid {
    header: RtDirectHeader,
    texels: array<RtDirectTexel, 518400>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(30) var<storage, read> ddgi: DdgiVolume;
@group(constants::MATERIAL_BIND_GROUP) @binding(31) var<storage, read> rt_direct: RtDirectGrid;

fn ddgi_near_slot_of(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 7u;
    let sz = u32(cell.z) & 15u;
    return sx | (sy << 4u) | (sz << 7u);
}

fn ddgi_far_slot_of(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 15u;
    let sz = u32(cell.z) & 15u;
    return DDGI_FAR_BASE + (sx | (sy << 4u) | (sz << 8u));
}

fn ddgi_chebyshev(dist: f32, mean: f32, mean_sq: f32, var_floor: f32) -> f32 {
    if dist <= mean {
        return 1.0;
    }
    let variance = max(mean_sq - mean * mean, var_floor);
    let diff = dist - mean;
    let cheb = variance / (variance + diff * diff);
    return clamp(cheb * cheb, 0.0, 1.0);
}

struct DdgiCascadeSample {
    irr: vec3<f32>,
    fade: f32,
    valid: f32,
}

fn ddgi_sample_cascade(
    is_far: bool,
    world_pos: vec3<f32>,
    n: vec3<f32>,
    view_dir: vec3<f32>,
    dynamic_only: bool,
) -> DdgiCascadeSample {
    let origin = select(ddgi.header.near_origin_flags.xyz, ddgi.header.far_origin_unused.xyz, is_far);
    let spacing = max(
        select(ddgi.header.near_spacing_frame.xyz, ddgi.header.far_spacing_maxd.xyz, is_far),
        vec3<f32>(0.1),
    );
    let dims = select(
        vec3<i32>(i32(DDGI_NEAR_DIM_X), i32(DDGI_NEAR_DIM_Y), i32(DDGI_NEAR_DIM_Z)),
        vec3<i32>(i32(DDGI_FAR_DIM_X), i32(DDGI_FAR_DIM_Y), i32(DDGI_FAR_DIM_Z)),
        is_far,
    );
    let cam_center = ddgi.header.cam_center.xyz;
    let n_bias = select(0.12, 0.24, is_far);
    let v_bias = select(0.06, 0.10, is_far);
    let p_bias = world_pos + n * n_bias + view_dir * v_bias;

    // Continuous cylindrical fade strictly inside the guaranteed scrolled margin
    // (dim/2 - 1.25 cells with 0.25-cell origin hysteresis), keeping an outer warm-up ring
    // so newly scrolled probes trace, relocate, and converge before contributing to pixels.
    let fade_end_cells = select(vec3<f32>(5.75, 2.15, 5.75), vec3<f32>(5.75, 5.75, 5.75), is_far);
    let d_rel = abs(p_bias - cam_center) / (fade_end_cells * spacing);
    let r = max(length(d_rel.xz), d_rel.y);
    if r >= 1.0 {
        return DdgiCascadeSample(vec3<f32>(0.0), 0.0, 0.0);
    }
    let fade_start = select(0.68, 0.65, is_far);
    let edge_fade = 1.0 - smoothstep(fade_start, 1.0, r);

    let strength = ddgi.header.bounce_params.z;
    let var_floor = select(0.05, 0.50, is_far);
    let nw = n * n;
    let ax = select(1u, 0u, n.x > 0.0);
    let ay = select(3u, 2u, n.y > 0.0);
    let az = select(5u, 4u, n.z > 0.0);
    let grid_f = p_bias / spacing - vec3<f32>(0.5);
    let base_cell = vec3<i32>(floor(grid_f));
    let frac = grid_f - vec3<f32>(base_cell);

    var sum_irr = vec3<f32>(0.0);
    var sum_w = 0.0;
    var cov_w = 0.0;

    for (var dz = 0; dz <= 1; dz++) {
        for (var dy = 0; dy <= 1; dy++) {
            for (var dx = 0; dx <= 1; dx++) {
                let cell = base_cell + vec3<i32>(dx, dy, dz);
                if cell.x < origin.x || cell.x >= origin.x + dims.x
                    || cell.y < origin.y || cell.y >= origin.y + dims.y
                    || cell.z < origin.z || cell.z >= origin.z + dims.z
                {
                    continue;
                }
                let tri = select(1.0 - frac.x, frac.x, dx == 1)
                    * select(1.0 - frac.y, frac.y, dy == 1)
                    * select(1.0 - frac.z, frac.z, dz == 1);
                if tri <= 1e-4 {
                    continue;
                }
                let slot = select(ddgi_near_slot_of(cell), ddgi_far_slot_of(cell), is_far);
                let cs = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state;
                if cs.w <= 0 || any(cs.xyz != cell) {
                    continue;
                }
                let back_r = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[0].w;
                let valid_w = 1.0 - smoothstep(0.25, 0.45, back_r);
                if valid_w <= 1e-4 {
                    continue;
                }
                cov_w = cov_w + tri * valid_w;
                let reloc = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].reloc.xyz;
                let probe_pos = (vec3<f32>(cell) + vec3<f32>(0.5)) * spacing + reloc;
                let to_p = probe_pos - p_bias;
                let dist = length(to_p);
                let dir_p = to_p / max(dist, 1e-4);
                let wrap_w = smoothstep(-0.15, 0.35, dot(dir_p, n));

                let dir_out = -dir_p;
                let dw = dir_out * dir_out;
                let vx_i = select(1u, 0u, dir_out.x > 0.0);
                let vy_i = select(3u, 2u, dir_out.y > 0.0);
                let vz_i = select(5u, 4u, dir_out.z > 0.0);
                let vx = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[vx_i].xy;
                let vy = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[vy_i].xy;
                let vz = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[vz_i].xy;
                let vm = vx * dw.x + vy * dw.y + vz * dw.z;
                let cheb_w = max(ddgi_chebyshev(dist, vm.x, vm.y, var_floor), 0.05);

                let w = tri * valid_w * max(wrap_w, 0.04) * cheb_w;
                var irr: vec3<f32>;
                if dynamic_only {
                    let x = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].dyn_irrad[ax].rgb;
                    let y = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].dyn_irrad[ay].rgb;
                    let z = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].dyn_irrad[az].rgb;
                    irr = x * nw.x + y * nw.y + z * nw.z;
                } else {
                    let x = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[ax].rgb;
                    let y = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[ay].rgb;
                    let z = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[az].rgb;
                    irr = x * nw.x + y * nw.y + z * nw.z;
                }
                sum_irr = sum_irr + irr * w;
                sum_w = sum_w + w;
            }
        }
    }
    let out_irr = select(vec3<f32>(0.0), (sum_irr / max(sum_w, 1e-4)) * strength, sum_w > 1e-4);
    let valid_cov = smoothstep(0.0, 0.25, cov_w);
    return DdgiCascadeSample(out_irr, edge_fade, valid_cov);
}

fn ddgi_sample(world_pos: vec3<f32>, surf_n: vec3<f32>, view_dir: vec3<f32>, dynamic_only: bool) -> vec4<f32> {
    let flags = ddgi.header.near_origin_flags.w;
    if (flags & 1) == 0 {
        return vec4<f32>(0.0);
    }
    let n = safe_normalize(surf_n, vec3<f32>(0.0, 1.0, 0.0));
    if (flags & 64) != 0 {
        if dynamic_only {
            return vec4<f32>(0.0);
        }
        let c1 = ddgi_sample_cascade(true, world_pos, n, view_dir, false);
        return vec4<f32>(c1.irr, clamp(c1.fade * c1.valid, 0.0, 1.0));
    }
    let c0 = ddgi_sample_cascade(false, world_pos, n, view_dir, dynamic_only);
    // Dynamic combat bounce is near-cascade only, and pixels strictly inside C0's core
    // skip C1 completely so near-field cost is unchanged and C1 never leaks into C0 wall gaps.
    if dynamic_only || c0.fade >= 0.999 {
        return vec4<f32>(c0.irr, clamp(c0.fade * c0.valid, 0.0, 1.0));
    }
    let c1 = ddgi_sample_cascade(true, world_pos, n, view_dir, false);
    let w0 = c0.fade * c0.valid;
    let w1 = (1.0 - c0.fade) * c1.fade * c1.valid;
    let w_tot = w0 + w1;
    let out_irr = select(vec3<f32>(0.0), (c0.irr * w0 + c1.irr * w1) / max(w_tot, 1e-4), w_tot > 1e-4);
    return vec4<f32>(out_irr, clamp(w_tot, 0.0, 1.0));
}

struct RtDirectSample {
    irrad: vec3<f32>,
    dom_packed: vec3<f32>,
    sun1_vis: f32,
    sun2_vis: f32,
    weight: f32,
}

fn rt_direct_sample(pixel_xy: vec2<f32>, view_dist: f32, geom_n: vec3<f32>, has_n: bool) -> RtDirectSample {
    let dims = max(min(rt_direct.header.dims_flags.xy, vec2<u32>(RT_DI_W, RT_DI_H)), vec2<u32>(1u));
    let vp_origin = rt_direct.header.vp_bounds.xy;
    let vp_size = max(rt_direct.header.vp_bounds.zw, vec2<f32>(1.0));
    let uv = clamp((pixel_xy - vp_origin) / vp_size, vec2<f32>(0.0), vec2<f32>(0.9999));
    let coord = uv * vec2<f32>(dims) - vec2<f32>(0.5);
    let base = vec2<i32>(round(coord));

    var acc_irr = vec3<f32>(0.0);
    var acc_dom = vec3<f32>(0.0);
    var acc_sun1 = 0.0;
    var acc_sun2 = 0.0;
    var acc_w = 0.0;
    let d_scale = max(view_dist * 0.07, 0.10);

    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let p = clamp(base + vec2<i32>(dx, dy), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
            let idx = u32(p.y) * dims.x + u32(p.x);
            let texel = rt_direct.texels[min(idx, RT_DI_PIXELS - 1u)];
            if texel.irrad_depth.w <= 1e-4 {
                continue;
            }
            let off = vec2<f32>(base + vec2<i32>(dx, dy)) - coord;
            let spatial = exp(-dot(off, off) * 1.15);
            let dw = exp(-abs(texel.irrad_depth.w - view_dist) / d_scale);
            let tap_n = texel.normal_sun2.xyz;
            let nw = select(
                1.0,
                pow(max(dot(tap_n, geom_n), 0.0), 4.0) + 0.02,
                has_n && dot(tap_n, tap_n) > 0.25,
            );
            let w = spatial * dw * nw;
            acc_irr = acc_irr + texel.irrad_depth.rgb * w;
            acc_dom = acc_dom + texel.dom_sun.xyz * w;
            acc_sun1 = acc_sun1 + texel.dom_sun.w * w;
            acc_sun2 = acc_sun2 + texel.normal_sun2.w * w;
            acc_w = acc_w + w;
        }
    }
    if acc_w <= 1e-4 {
        return RtDirectSample(vec3<f32>(0.0), vec3<f32>(0.0), 1.0, 1.0, 0.0);
    }
    let inv = 1.0 / acc_w;
    return RtDirectSample(acc_irr * inv, acc_dom * inv, acc_sun1 * inv, acc_sun2 * inv, acc_w);
}

// Bits of an instance's number (`ray_structures.rs`). The low 10 bits are
// its owner's model. The next 6 are a character's place among the casters.
// `RAY_PROP` marks a placeable or a door, `RAY_DOOR` a door, and `RAY_ROOM`
// a merged structure of room meshes. `RAY_MERGED` marks a merged structure
// of placeables' or doors' meshes. Its low 16 bits (`RAY_BASE`) are then
// where its geometries' numbers start in `ray_numbers`.
const RAY_MODEL: u32 = 0x3ffu;
const RAY_PROP: u32 = 0x10000u;
const RAY_DOOR: u32 = 0x20000u;
const RAY_ROOM: u32 = 0x40000u;
const RAY_MERGED: u32 = 0x80000u;
const RAY_BASE: u32 = 0xffffu;

// The number of the mesh a hit is on, from the hit's instance's number
// `custom` and the hit's geometry `geometry`. A merged structure of
// placeables or doors holds many meshes, and each geometry's number is in
// `ray_numbers`. Every other instance's number is the mesh's own. A merged
// structure of rooms keeps `RAY_ROOM`, which is all a room's hit needs.
fn ray_number(custom: u32, geometry: u32) -> u32 {
    if (custom & RAY_MERGED) != 0u {
        return ray_numbers[min((custom & RAY_BASE) + geometry, max(arrayLength(&ray_numbers), 1u) - 1u)];
    }
    return custom;
}

// `KJK_SHADOW_DEBUG=5` and 6 under Ultra: a ray from the camera to the
// fragment, and a bit past it, against the instances of the mask `mask`.
// Where it meets a structure, the fragment takes a colour from the mesh's
// number (`ray_number`), a little lighter or darker for each triangle.
// Elsewhere it is grey. With the mask 1 the characters, placeables and
// doors show in colour where their structures stand with them. With the
// mask 2 the rooms' meshes do, each in its own colour.
fn ray_debug(position: vec3<f32>, base: vec3<f32>, mask: u32) -> vec4<f32> {
    let to_fragment = position - view.world_position;
    let distance = length(to_fragment);
    var query: ray_query;
    // A mesh cut by a texture is not opaque, and its hits come as
    // candidates. Each is taken, so such a mesh shows whole.
    rayQueryInitialize(&query, scene_rays, RayDesc(0u, mask, 0.01, distance + 0.05, view.world_position, to_fragment / max(distance, 1e-4)));
    while rayQueryProceed(&query) {
        rayQueryConfirmIntersection(&query);
    }
    let hit = rayQueryGetCommittedIntersection(&query);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return vec4<f32>(vec3<f32>(0.15 + 0.35 * dot(base, LUMA)), 1.0);
    }
    // The rooms' meshes are geometries of a few merged structures, so the
    // rooms' view takes the colour from the instance's place and the
    // geometry's, one for each mesh.
    let number = select(ray_number(hit.instance_custom_data, hit.geometry_index), (hit.instance_index << 12u) + hit.geometry_index, mask == 2u);
    let hue = fract(f32((number * 2654435761u) >> 8u) / 16777216.0);
    let colour = clamp(abs(fract(vec3<f32>(hue) + vec3<f32>(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0, vec3<f32>(0.0), vec3<f32>(1.0));
    let shade = 0.7 + 0.3 * fract(f32(hit.primitive_index) * 0.618034);
    return vec4<f32>(colour * shade, 1.0);
}
}

fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    return select(fallback, normalize(v), dot(v, v) > 1e-8);
}

fn max3(v: vec3<f32>) -> f32 {
    return max(v.x, max(v.y, v.z));
}

// `shadows.rs`'s limits. At most `CASTERS` characters cast at once. At
// most `NEAR_CASTERS` of them are traced at one fragment, the ones whose
// reach holds it.
const CASTERS: u32 = 32u;
const NEAR_CASTERS: u32 = 6u;
const NEAR_BOXES: u32 = 64u;
// The lengths of the other lists, as `shadows.rs` and `material.rs` have
// them. Every index into a list read from a buffer is clamped to its
// length here. Every loop whose count is read from a buffer is clamped
// too. A wrong index or count then draws a wrong shadow for a frame, and
// never reads past a list or runs away. On a GPU that does not check
// (NVIDIA under Vulkan with the shaders unchecked) that would lose the
// render device.
const CAPSULES: u32 = 512u;
const TILES: u32 = 64u;
const BOXES: u32 = 256u;
const KEPT_TILES: u32 = 256u;
const MAX_LIGHTS: u32 = 32u;
const TILE_MASK_WORDS: u32 = 144u;
const ANIMATED_SLOTS: u32 = 1024u;

fn caster_at(slot: u32) -> GpuCaster {
    return shadows.casters[min(slot, CASTERS - 1u)];
}

fn capsule_at(slot: u32) -> GpuCapsule {
    return shadows.capsules[min(slot, CAPSULES - 1u)];
}

fn tile_at(slot: u32) -> GpuTile {
    return shadows.tiles[min(slot, TILES - 1u)];
}

fn near_box_at(slot: u32) -> vec4<u32> {
    return shadows.near_boxes[min(slot, NEAR_BOXES - 1u)];
}

fn box_at(slot: u32) -> GpuBox {
    return boxes.boxes[min(slot, BOXES - 1u)];
}

fn kept_tile_at(slot: u32) -> GpuTile {
    return boxes.tiles[min(slot, KEPT_TILES - 1u)];
}

fn light_at(slot: u32) -> GpuLight {
    return lights.lights[min(slot, MAX_LIGHTS - 1u)];
}

// How many lights the list holds, at most its length.
fn light_count() -> u32 {
    return min(lights.count, MAX_LIGHTS);
}

// How many leading combat lights the list holds, at most its length.
fn combat_light_count() -> u32 {
    return min(lights.combat_count, MAX_LIGHTS);
}

// The fight's lights that may reach the pixel at `frag_xy`, as a bitmask.
// The main camera's picture is cut into 32 by 18 tiles, and each tile lists
// the fight's lights whose reach covers it. A view of another size is not
// the main camera, so it takes every fight's light.
fn tile_combat_mask(frag_xy: vec2<f32>) -> u32 {
    let full = lights.light_masks.x;
    if full == 0u || lights.tile_viewport.z <= 0.0 || lights.tile_viewport.w <= 0.0 {
        return full;
    }
    if abs(view.viewport.z - lights.tile_viewport.z) > 1.5
        || abs(view.viewport.w - lights.tile_viewport.w) > 1.5
    {
        return full;
    }
    // Under DLSS, or TAA with a render scale below 100%, the main pass draws a
    // smaller picture into the top left corner of the window
    // (`view.main_pass_viewport`). The tiles cut up the whole picture, so the
    // pixel is placed within the picture as drawn.
    let drawn = view.main_pass_viewport;
    let rel = (frag_xy - drawn.xy) / max(drawn.zw, vec2<f32>(1.0));
    let tx = u32(clamp(floor(rel.x * 32.0), 0.0, 31.0));
    let ty = u32(clamp(floor(rel.y * 18.0), 0.0, 17.0));
    let idx = ty * 32u + tx;
    let word = lights.tile_masks[min(idx >> 2u, TILE_MASK_WORDS - 1u)];
    let lane = idx & 3u;
    var mask = word.x;
    if lane == 1u {
        mask = word.y;
    } else if lane == 2u {
        mask = word.z;
    } else if lane == 3u {
        mask = word.w;
    }
    return mask & full;
}

// Where a caster's capsules end in `shadows.capsules`: its first capsule
// plus its count, at most the list's length. The sum is clamped after it
// is added, so even a sum that wraps around ends the loop.
fn capsules_end(first: u32, count: u32) -> u32 {
    return min(first + min(count, CAPSULES), CAPSULES);
}
// How far a character's shadow is traced past its bounding sphere
// (metres). Over the last `SHADOW_EASE` of that it eases away, so no edge
// shows where the trace stops. A shadow that far is faint already.
const SHADOW_REACH: f32 = 6.0;
const SHADOW_EASE: f32 = 2.0;
// How wide a light's source is, which sets how soft its shadows are. A
// lamp stands for a lamp or a light panel, not a point. Its source is
// `LAMP_SOURCE` metres across its half. The sun's source is an angle,
// `SUN_SOURCE` radians across its half. That is wider than the sun's own,
// for a shadow as soft as the games' lightmapped light. A fight's light is
// at least `FIGHT_SOURCE` metres across its half, and a bolt in flight is
// wider by half its line. No source is narrower than `LEAST_SOURCE`
// radians across its half. A lamp hung far above a ceiling lights the room
// through panels near it, and its shadow is as soft as theirs.
const LAMP_SOURCE: f32 = 0.35;
const LEAST_SOURCE: f32 = 0.08;
const SUN_SOURCE: f32 = 0.03;
// The sun's source for a shadow ray, in radians across its half. It is the
// sun's own width. A ray then keeps the shadow of a thin thing, such as a
// hilt or a hand, which `SUN_SOURCE` spreads until it cannot be seen.
const SUN_RAY_SOURCE: f32 = 0.005;
const FIGHT_SOURCE: f32 = 0.15;
// A light this wide (metres) is the area's sun (`shadows.rs`'s
// `SUN_RADIUS`).
const SUN_RADIUS: f32 = 100.0;
// Where a character's body nearly meets a surface, the body keeps the light
// bounced about the room off it. The darkening reaches `CONTACT_REACH`
// metres past a capsule's surface. It takes at most `CONTACT_DARKNESS` of
// the light.
const CONTACT_REACH: f32 = 0.35;
const CONTACT_DARKNESS: f32 = 0.7;
// A room keeps at least this share of its baked light under a shadow.
const ROOM_KEPT: f32 = 0.2;
fn baked_sun_visibility(position: vec3<f32>, normal: vec3<f32>, direction: vec3<f32>, near: Near) -> f32 {
    if near.count == 0u {
        return 1.0;
    }
@if(RAY_QUERIES) {
    if shadows.rays != 0u {
        return ray_visibility(position, normal, direction, RAY_REACH, SUN_RAY_SOURCE, near, 0u, false);
    }
}
    return cone_visibility(position, direction, 100.0, SUN_SOURCE, near, 0u, false);
}

// A room's baked light is shared out among the lights that put it there
// (`room_shadow`). Each light weighs as much as it would light the point by
// fixed-function lighting. Light bounced about the room weighs
// `FILL_WEIGHT`, and no character blocks it.
const FILL_WEIGHT: f32 = 0.05;
// Outdoors, the sky lights a spot the sun does not reach. The sky weighs
// `SKY_FILL` times the sun. Tatooine's lightmaps have their shaded sand at
// some 56% of their sunlit sand, which this matches.
const SKY_FILL: f32 = 1.25;
// A room's baked light comes from its lamps and light panels, and many of
// those are not in the light list. So a character or a placeable also
// keeps part of the room's light off the floor under it. That light weighs
// `OVERHEAD_WEIGHT` on a floor. It comes from the strongest direction of
// the caster's probe light (`room_light_of`). A caster with no probe light
// keeps a source straight above, which spans `OVERHEAD_SOURCE` radians
// across its half.
const OVERHEAD_WEIGHT: f32 = 0.05;
const OVERHEAD_SOURCE: f32 = 0.45;
// How far away the room's light is traced (metres): far past any caster.
const ROOM_LIGHT_DISTANCE: f32 = 1e4;

// A mesh's `MeshTag` with this bit set carries the model it is part of
// (`shadows.rs`'s `OWNER_TAG`). `NO_OWNER` stands for none.
const OWNER_TAG: u32 = 0x80000000u;
const NO_OWNER: u32 = 0xffffffffu;
// A mesh's `MeshTag` with this bit set is part of the own body that the
// first-person view looks from (`first_person::NEAR_CUT_TAG`). It is no part
// of the model's number. What of the mesh stands near the eye is cut away
// (`near_cut`).
const NEAR_CUT_TAG: u32 = 0x40000000u;
// Everything of the own body within this many metres of the eye is cut
// away. Within `NEAR_CUT_SIDE` metres, everything that stands more than 55°
// off the way the eye looks is cut away as well (`NEAR_CUT_CONE` is the
// cosine of 55°). That reaches the edges of a wide view.
const NEAR_CUT_ALL: f32 = 0.13;
const NEAR_CUT_SIDE: f32 = 0.22;
const NEAR_CUT_CONE: f32 = 0.5736;
const NEAR_CUT_ALL_SQ: f32 = NEAR_CUT_ALL * NEAR_CUT_ALL;
const NEAR_CUT_SIDE_SQ: f32 = NEAR_CUT_SIDE * NEAR_CUT_SIDE;
const NEAR_CUT_CONE_SQ: f32 = NEAR_CUT_CONE * NEAR_CUT_CONE;
// A caster whose lowest point stands more than this above a surface
// (metres) is on another floor, and its shadow does not fall there.
const STOREY: f32 = 2.0;
// A mesh without an owner in its tag (a weapon re-armed, a cut limb) is
// part of the character whose sphere holds its origin, within this many
// metres of the sphere's edge.
const UNTAGGED_REACH: f32 = 0.3;

// The characters near a fragment whose shadows are traced there, by their
// place in `shadows.casters`. The placeables' boxes near it, by their place
// in `shadows.near_boxes`. The model the fragment is part of (`NO_OWNER`
// for a room), which a ray never stops at (`ray_blocks`).
struct Near {
    count: u32,
    at: array<u32, 6>,
    boxes: u32,
    box_at: array<u32, 4>,
    owner: u32,
}

// At most this many placeables' boxes are traced at one fragment.
const NEAR_BOX_SLOTS: u32 = 4u;
// At most this many kept tiles of one placeable (`shadows.rs`'s
// `KEPT_LIGHTS`). Each has 6 bits of `near_boxes`' w.
const KEPT_LIGHTS: u32 = 3u;
// A placeable's shadow is traced no farther than this past its sphere
// (metres). Placeables stand on the floor, and their shadows are short.
const BOX_REACH: f32 = 3.0;
// A box is traced at the points where the ray toward the light enters it,
// passes its middle and leaves it.
const BOX_STEPS: u32 = 3u;
// Contact darkening beside a box is this much of a capsule's.
const BOX_CONTACT: f32 = 0.6;
// A placeable's base often sinks a little into the floor, so its box
// reaches below the floor. A point inside the box no higher than this above
// the box's lowest point (metres) is that floor, under the placeable.
const BOX_SINK: f32 = 0.15;

// How many of `near.at` and of `near.box_at` are held, at most their
// lengths.
fn near_count(near: Near) -> u32 {
    return min(near.count, NEAR_CASTERS);
}

fn near_box_count(near: Near) -> u32 {
    return min(near.boxes, NEAR_BOX_SLOTS);
}

fn no_casters() -> Near {
    return Near(0u, array<u32, 6>(0u, 0u, 0u, 0u, 0u, 0u), 0u, array<u32, 4>(0u, 0u, 0u, 0u), NO_OWNER);
}

// Keep only character casters, dropping static placeable boxes when a baked
// room's lightmap already holds those placeables' static shadows.
fn characters_only(near: Near) -> Near {
    return Near(near.count, near.at, 0u, near.box_at, near.owner);
}

// How far `position` lies outside a box (metres). It is less than 0 inside.
fn box_distance(position: vec3<f32>, b: GpuBox) -> f32 {
    let d = position - b.centre.xyz;
    let local = vec3<f32>(dot(d, b.x.xyz), dot(d, b.y.xyz), dot(d, b.z.xyz));
    let half = vec3<f32>(b.x.w, b.y.w, b.z.w);
    if (b.tiles.z & BOX_ROUND) != 0u {
        // The rounded shape that fits in the box, to the first order.
        let k0 = length(local / half);
        let k1 = length(local / (half * half));
        if k1 < 1e-6 {
            return -min(half.x, min(half.y, half.z));
        }
        return k0 * (k0 - 1.0) / k1;
    }
    let out = abs(local) - half;
    return length(max(out, vec3<f32>(0.0))) + min(max3(out), 0.0);
}

// Whether box `b` leaves `position` unshaded because the point is inside
// it. Such a point is part of something set in the box, such as a
// character standing at a table. A point in the box's lowest `BOX_SINK`
// metres is the floor under the placeable, and the box shades it as it
// shades the floor beside it. Leaving that floor unshaded showed a light
// square at the foot of the placeable, where its box's corners stand
// beyond its model (issue 460).
fn inside_box(position: vec3<f32>, b: GpuBox) -> bool {
    if box_distance(position, b) > 0.0 {
        return false;
    }
    let lowest = b.centre.y - abs(b.x.y) * b.x.w - abs(b.y.y) * b.y.w - abs(b.z.y) * b.z.w;
    return position.y - lowest > BOX_SINK;
}

// Where the ray from `position` along `direction` enters and leaves box
// `b`, along it (metres). When it misses the box, the two are where it
// passes nearest, and the first is past the second.
fn box_span(position: vec3<f32>, direction: vec3<f32>, b: GpuBox) -> vec2<f32> {
    let d = position - b.centre.xyz;
    let start = vec3<f32>(dot(d, b.x.xyz), dot(d, b.y.xyz), dot(d, b.z.xyz));
    let way = vec3<f32>(dot(direction, b.x.xyz), dot(direction, b.y.xyz), dot(direction, b.z.xyz));
    let half = vec3<f32>(b.x.w, b.y.w, b.z.w);
    let inverse = vec3<f32>(1.0) / select(vec3<f32>(1e-6), way, abs(way) > vec3<f32>(1e-6));
    let a = (-half - start) * inverse;
    let c = (half - start) * inverse;
    let enter = max3(min(a, c));
    let leave = min(max(a.x, c.x), min(max(a.y, c.y), max(a.z, c.z)));
    return vec2<f32>(enter, leave);
}

// How much of a light's source a box hides from `position`. The light lies
// along `direction`, `distance` away, and its source spans `source`
// radians across its half. The ray is clipped against the box's three
// slabs. It is tested where it enters the box, at the middle and where it
// leaves, or around where it passes nearest when it misses. At each point,
// the box's distance from the ray, over the width of the light's cone
// there, says how much of the source shows. A thin box cannot fall between
// two tests.
fn box_occlusion(position: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, b: GpuBox) -> f32 {
    let span = box_span(position, direction, b);
    let first = clamp(min(span.x, span.y), 0.02, distance);
    let last = clamp(max(span.x, span.y), 0.02, distance);
    if max(span.x, span.y) <= 0.02 || min(span.x, span.y) >= distance {
        return 0.0;
    }
    var lit = 1.0;
    for (var k = 0u; k < BOX_STEPS; k++) {
        let t = mix(first, last, f32(k) / f32(BOX_STEPS - 1u));
        let clear = box_distance(position + direction * t, b);
        lit = min(lit, saturate(0.5 + clear / (2.0 * t * source)));
    }
    return smoothstep(0.0, 1.0, 1.0 - lit);
}

// The model a mesh is part of, from its tag (`scene::owner_tag`).
// `NO_OWNER` for a room's mesh or a mesh with no tag.
fn mesh_owner(instance_index: u32) -> u32 {
    let tag = get_tag(instance_index);
    return select(NO_OWNER, tag & ~(OWNER_TAG | NEAR_CUT_TAG), (tag & OWNER_TAG) != 0u);
}

// Whether the fragment at `position` of the mesh drawn as `instance_index`
// is cut away: it is part of the own body that the first-person view looks
// from (`NEAR_CUT_TAG`), and it stands near the eye. The eye is the view's
// own place, and only a view with a perspective cuts. The shadow maps are
// drawn from the lights, so the shadow keeps the whole body
// (`first_person::NEAR_CUT_TAG`). `odyssey_prepass.wesl` cuts the same.
fn near_cut(instance_index: u32, position: vec3<f32>) -> bool {
    if (get_tag(instance_index) & NEAR_CUT_TAG) == 0u || view.clip_from_view[3][3] != 0.0 {
        return false;
    }
    let offset = position - view.world_position;
    let dist_sq = dot(offset, offset);
    if dist_sq >= NEAR_CUT_SIDE_SQ {
        return false;
    }
    if dist_sq < NEAR_CUT_ALL_SQ {
        return true;
    }
    let ahead = dot(offset, -view.world_from_view[2].xyz);
    return ahead < 0.0 || ahead * ahead < NEAR_CUT_CONE_SQ * dist_sq;
}

// The trial of the fitted lights that this fragment is drawn under: 7 for
// the light kinds' trial, 8 for the baked one (Enhanced Lightmaps), 9 for
// the fitted lights alone (the level editor's Lamps only), and 0 for none. A run that can show neither compiles the trials out of its
// shaders (`FITTED_LIGHTS`, `fitted_lights::in_shaders`). Their code cost
// GPU time under Classic and Enhanced lighting too, where none of it runs.
fn light_trial() -> u32 {
@if(FITTED_LIGHTS) {
    return select(0u, shadows.debug, shadows.debug >= 7u && shadows.debug <= 9u);
} @else {
    return 0u;
}
}

// Whether the light probes hold their light without the live sun, which the
// shader adds (`light_probes::ProbeSun`). Only a bake of Enhanced
// Lightmaps stores them so.
fn probe_sun() -> bool {
@if(FITTED_LIGHTS) {
    return probe_list.sun_way.w > 0.5 && probe_list.sun_curve.x > 0.01;
} @else {
    return false;
}
}

// Whether the light probes light model `owner`: the model has an entry,
// and the entry has light. `probe_light` answers the same in its w part, but
// it also works out the light, which this check does not need.
fn probe_has_light(owner: u32) -> bool {
    return owner < PROBE_SLOTS && probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light[0].w >= 0.5;
}

// The light probes' light of model `owner` on a surface facing `normal`:
// the six colours weighed by the normal's squared parts. A zero normal
// takes the mean of the six. The w part is 0 when the model has no entry
// with light, and the area's flat ambient then lights it.
fn probe_light(owner: u32, normal: vec3<f32>) -> vec4<f32> {
    if owner >= PROBE_SLOTS {
        return vec4<f32>(0.0);
    }
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    if light[0].w < 0.5 {
        return vec4<f32>(0.0);
    }
    let use_sun_curve = probe_sun() && !(probe_list.sun_colour.w > 0.5 && light[5].w < 0.5);
    if dot(normal, normal) < 1e-8 {
        let mean = (light[0].rgb + light[1].rgb + light[2].rgb + light[3].rgb + light[4].rgb + light[5].rgb) / 6.0;
        if use_sun_curve {
            // The mean of how squarely the six sides face the sun.
            let facing = dot(abs(probe_list.sun_way.xyz), vec3<f32>(1.0)) / 6.0;
            return vec4<f32>(probe_sun_curve(mean + probe_list.sun_colour.rgb * facing * light[1].w), 1.0);
        }
        return vec4<f32>(mean, 1.0);
    }
    let n = normalize(normal);
    let w = n * n;
    let x = select(light[1].rgb, light[0].rgb, n.x > 0.0);
    let y = select(light[3].rgb, light[2].rgb, n.y > 0.0);
    let z = select(light[5].rgb, light[4].rgb, n.z > 0.0);
    let blended = x * w.x + y * w.y + z * w.z;
    if use_sun_curve {
        let facing = max(0.0, dot(n, probe_list.sun_way.xyz));
        return vec4<f32>(probe_sun_curve(blended + probe_list.sun_colour.rgb * facing * light[1].w), 1.0);
    }
    return vec4<f32>(blended, 1.0);
}

// The bake's curve (`eased_level` in `crates/launcher/src/detail_bake/gpu.rs`)
// on linear light with the live sun added, at the level the lightmaps store
// (half, `GAIN` there). The bake puts each probe's side through it, and the
// shader puts the blend of the sides through it, which is the same for a
// surface that faces one of the six ways and close to it for the rest.
fn probe_sun_curve(light: vec3<f32>) -> vec3<f32> {
    let curve = probe_list.sun_curve.xyz;
    let level = pow(max(light, vec3<f32>(0.0)), vec3<f32>(1.0 / max(curve.x, 1e-4)));
    let brightness = dot(level, vec3<f32>(0.2126, 0.7152, 0.0722));
    var eased = level;
    if brightness > curve.y && brightness > 1e-5 {
        let over = brightness - curve.y;
        eased = level * ((curve.y + over * curve.z / max(curve.z + over, 1e-5)) / brightness);
    }
    return eased * 0.5;
}

// Whether model `owner` uses Phase 3 hybrid lighting (indirect-only 3D probe
// irradiance + live direct fitted lights & twin suns).
fn probe_is_hybrid(owner: u32) -> bool {
    if owner >= PROBE_SLOTS || probe_list.sun_colour.w < 0.5 {
        return false;
    }
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    return light[0].w > 0.5 && light[5].w > 0.5;
}

// Phase 3 linear HDR indirect probe irradiance of model `owner` along `normal`
// (without tone-curve compression; no live direct sun baked in).
fn probe_indirect_linear(owner: u32, normal: vec3<f32>) -> vec3<f32> {
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    if dot(normal, normal) < 1e-8 {
        let mean = (light[0].rgb + light[1].rgb + light[2].rgb + light[3].rgb + light[4].rgb + light[5].rgb) / 6.0;
        return max(mean, vec3<f32>(0.0));
    }
    let n = normalize(normal);
    let w = n * n;
    let x = select(light[1].rgb, light[0].rgb, n.x > 0.0);
    let y = select(light[3].rgb, light[2].rgb, n.y > 0.0);
    let z = select(light[5].rgb, light[4].rgb, n.z > 0.0);
    return max(x * w.x + y * w.y + z * w.z, vec3<f32>(0.0));
}

// Per-model hybrid metadata: x = direct_scale, y = sun1_vis, z = sun2_vis, w = room.
fn probe_hybrid_meta(owner: u32) -> vec4<f32> {
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    return vec4<f32>(light[2].w, light[1].w, light[3].w, light[4].w);
}

// The part of `probe_light` that comes from the probe's light from above:
// the up colour weighed by how much the normal faces up. The rest of
// `probe_light` is the probe's sides.
fn probe_light_above(owner: u32, normal: vec3<f32>) -> vec3<f32> {
    if owner >= PROBE_SLOTS {
        return vec3<f32>(0.0);
    }
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    if light[0].w < 0.5 {
        return vec3<f32>(0.0);
    }
    var up = light[2].rgb;
    if probe_sun() && !(probe_list.sun_colour.w > 0.5 && light[5].w < 0.5) {
        // Under the live sun the up colour is linear and without the sun.
        up = probe_sun_curve(up + probe_list.sun_colour.rgb * max(0.0, probe_list.sun_way.y) * light[1].w);
    }
    if dot(normal, normal) < 1e-8 {
        return up / 6.0;
    }
    let n = normalize(normal);
    return select(vec3<f32>(0.0), up * n.y * n.y, n.y > 0.0);
}

// The model of the character whose sphere holds `origin`, nearest its
// centre in metres. `NO_OWNER` when there is none. Only a mesh with no tag
// asks this.
fn untagged_owner(origin: vec3<f32>) -> u32 {
    var owner = NO_OWNER;
    var best = 1e9;
    for (var c = 0u; c < min(shadows.count, CASTERS); c++) {
        let caster = caster_at(c);
        let apart = length(origin - caster.sphere.xyz);
        if apart < caster.sphere.w + UNTAGGED_REACH && apart < best {
            best = apart;
            owner = caster.lights.w;
        }
    }
    return owner;
}

// A caster's reach beyond its sphere: `SHADOW_REACH` on the ground, extended
// proportionally when airborne above its supporting `floor_y` (`tiles.z`).
fn caster_reach(caster: GpuCaster) -> f32 {
    let floor_y = bitcast<f32>(caster.tiles.z);
    let aloft = max((caster.sphere.y - caster.sphere.w) - floor_y, 0.0);
    return SHADOW_REACH + min(aloft * 2.5, 14.0);
}

// Whether a caster in sphere `sphere`, kept from the rooms in `unseen`, may
// shade a surface at `position` of room `room` facing `normal`. Its room
// must be linked with the surface's. It must not stand a storey above the
// surface. It must not stand behind the surface. A zero normal faces every
// way.
fn may_shade(sphere: vec4<f32>, unseen: vec4<u32>, position: vec3<f32>, normal: vec3<f32>, room: u32) -> bool {
    if room < VIS_ROOMS && (unseen[room / 32u] & (1u << (room % 32u))) != 0u {
        return false;
    }
    if sphere.y - sphere.w - position.y > STOREY {
        return false;
    }
    return dot(normal, sphere.xyz - position) >= -sphere.w;
}

// Character-caster variant of `may_shade`: tests `STOREY` against the caster's
// supporting floor height (`tiles.z`) rather than its airborne feet, so jumping
// over outdoor dunes keeps its shadow while upper-storey balconies stay blocked.
fn may_shade_caster(caster: GpuCaster, position: vec3<f32>, normal: vec3<f32>, room: u32) -> bool {
    if room < VIS_ROOMS && (caster.unseen[room / 32u] & (1u << (room % 32u))) != 0u {
        return false;
    }
    let floor_y = bitcast<f32>(caster.tiles.z);
    if floor_y - position.y > STOREY + 0.5 {
        return false;
    }
    return dot(normal, caster.sphere.xyz - position) >= -caster.sphere.w;
}

// Puts caster `c`, `apart2` from the point (squared), among the nearest
// held in `at` and `far`, of which `count` are held and `slots` fit. When
// all are taken, it replaces the farthest if it is nearer.
fn hold_nearest(count: ptr<function, u32>, at: ptr<function, array<u32, 6>>, far: ptr<function, array<f32, 6>>, slots: u32, c: u32, apart2: f32) {
    let fit = min(slots, NEAR_CASTERS);
    if *count < fit {
        (*at)[min(*count, NEAR_CASTERS - 1u)] = c;
        (*far)[min(*count, NEAR_CASTERS - 1u)] = apart2;
        *count += 1u;
        return;
    }
    var worst = 0u;
    for (var k = 1u; k < fit; k++) {
        if (*far)[k] > (*far)[worst] {
            worst = k;
        }
    }
    if apart2 < (*far)[worst] {
        (*at)[worst] = c;
        (*far)[worst] = apart2;
    }
}

// Whether `position` falls inside one of `caster`'s tiles, seen from its
// light, and within the light's reach (`tile.depth.w`) in front of its
// near plane (`clip.z > 0.0`). A point past the tile's far end still
// counts while inside the light's reach (`tile_visibility`).
fn in_tiles(position: vec3<f32>, caster: GpuCaster) -> bool {
    let count = min(countOneBits(caster.tiles.y), TILES);
    for (var t = 0u; t < count; t++) {
        let tile = tile_at(caster.tiles.x + t);
        let clip = tile.view_proj * vec4<f32>(position, 1.0);
        if clip.w > 1e-4 && clip.w < tile.depth.w && clip.z > 0.0
            && abs(clip.x) < clip.w && abs(clip.y) < clip.w {
            return true;
        }
    }
    return false;
}

// The characters whose shadows may fall on `position`, the nearest
// `NEAR_CASTERS` of those within `SHADOW_REACH` of it. Also the placeables'
// boxes, the nearest `NEAR_BOX_SLOTS` of those within `BOX_REACH`. The
// mesh's own model `owner`, and any caster `may_shade` turns away, are left
// out.
fn near_casters(position: vec3<f32>, normal: vec3<f32>, room: u32, owner: u32) -> Near {
    var near = no_casters();
    near.owner = owner;
    var far = array<f32, 6>(0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let all = position - shadows.reach.xyz;
    if dot(all, all) < shadows.reach.w * shadows.reach.w {
        var at = array<u32, 6>(0u, 0u, 0u, 0u, 0u, 0u);
        var count = 0u;
        for (var c = 0u; c < min(shadows.count, CASTERS); c++) {
            let sphere = shadows.casters[min(c, CASTERS - 1u)].sphere;
            let off = position - sphere.xyz;
            let apart2 = dot(off, off);
            let tiles_z = shadows.casters[min(c, CASTERS - 1u)].tiles.z;
            let floor_y = bitcast<f32>(tiles_z);
            let aloft = max((sphere.y - sphere.w) - floor_y, 0.0);
            let reach = sphere.w + SHADOW_REACH + min(aloft * 2.5, 14.0);
            if apart2 >= reach * reach
                || floor_y - position.y > STOREY + 0.5
                || dot(normal, sphere.xyz - position) < -sphere.w
            {
                continue;
            }
            if shadows.casters[min(c, CASTERS - 1u)].lights.w == owner {
                continue;
            }
            if room < VIS_ROOMS
                && (shadows.casters[min(c, CASTERS - 1u)].unseen[room / 32u] & (1u << (room % 32u))) != 0u
            {
                continue;
            }
            // With Shadows at Low a caster casts only inside its tiles,
            // and darkens surfaces within `CONTACT_REACH` of its sphere.
            // A point outside both leaves the caster out.
            let contact_reach = sphere.w + CONTACT_REACH;
            if shadows.low != 0u && apart2 >= contact_reach * contact_reach && !in_tiles(position, caster_at(c)) {
                continue;
            }
            hold_nearest(&count, &at, &far, NEAR_CASTERS, c, apart2);
        }
        near.count = count;
        near.at = at;
    }
    let all_boxes = position - shadows.box_reach.xyz;
    if dot(all_boxes, all_boxes) < shadows.box_reach.w * shadows.box_reach.w {
        var at = array<u32, 6>(0u, 0u, 0u, 0u, 0u, 0u);
        var count = 0u;
        for (var k = 0u; k < min(shadows.box_count, NEAR_BOXES); k++) {
            let near_box = near_box_at(k);
            if near_box.z == owner {
                continue;
            }
            let box_idx = near_box.x;
            let centre = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
            let reach = centre.w + BOX_REACH;
            let off = position - centre.xyz;
            let apart2 = dot(off, off);
            if apart2 >= reach * reach
                || centre.y - centre.w - position.y > STOREY
                || dot(normal, centre.xyz - position) < -centre.w
            {
                continue;
            }
            if room < VIS_ROOMS
                && (boxes.boxes[min(box_idx, BOXES - 1u)].unseen[room / 32u] & (1u << (room % 32u))) != 0u
            {
                continue;
            }
            hold_nearest(&count, &at, &far, NEAR_BOX_SLOTS, k, apart2);
        }
        near.boxes = count;
        for (var k = 0u; k < NEAR_BOX_SLOTS; k++) {
            near.box_at[k] = at[k];
        }
    }
    return near;
}

// How much of a light's source a capsule hides from `position`. The light
// lies along `direction`, `distance` away. Its source spans `source`
// radians across its half (`cos_s = cos(source)`, `sin_s = sin(source)`).
// The capsule's point nearest the ray to the light stands for the capsule,
// as a sphere. The share hidden is how much of the source's disc that
// sphere's disc covers, as seen from the point.
fn capsule_occlusion(position: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, cos_s: f32, sin_s: f32, capsule: GpuCapsule) -> f32 {
    let a = capsule.a.xyz - position;
    let ba = capsule.b.xyz - capsule.a.xyz;
    let radius = capsule.a.w;
    let along = dot(ba, direction);
    let span = dot(ba, ba);
    let across = span - along * along;
    var s = 0.0;
    if across > 1e-6 {
        s = clamp((along * dot(a, direction) - dot(a, ba)) / across, 0.0, 1.0);
    } else if span > 1e-8 {
        s = clamp(-dot(a, ba) / span, 0.0, 1.0);
    }
    let centre = a + ba * s;
    let ahead = dot(centre, direction);
    if ahead <= 0.0 || ahead >= distance {
        return 0.0;
    }
    let gap2 = dot(centre, centre);
    let inv_gap = inverseSqrt(max(gap2, 1e-8));
    let sin_b = min(radius * inv_gap, 1.0);
    let cos_a = clamp(ahead * inv_gap, -1.0, 1.0);
    let cos_b = sqrt(max(1.0 - sin_b * sin_b, 0.0));
    // Exact angular cull: `apart >= blocker + source` iff `cos(apart) <= cos(blocker + source)`.
    if cos_a <= cos_b * cos_s - sin_b * sin_s {
        return 0.0;
    }
    let blocker = asin(sin_b);
    let apart = acos(cos_a);
    let overlap = saturate((blocker + source - apart) / max(2.0 * min(blocker, source), 1e-6));
    let covered = min(1.0, (blocker * blocker) / max(source * source, 1e-6));
    // A capsule only just in front of the surface, toward the light, hides
    // little, so it does not end at a hard line where it passes behind.
    let in_front = smoothstep(0.0, radius, ahead);
    return smoothstep(0.0, 1.0, overlap) * covered * in_front;
}

// A surface this much nearer the light than a tile's depth (in the tile's
// depth range) is not shaded by it.
const TILE_BIAS: f32 = 0.002;

// 1: a tile lookup first searches for what casts there (`tile_visibility`).
// 0 spreads the edge by the caster's centre, for measuring the search.
const TILE_SEARCH: u32 = 1u;

// Where a tile lookup reads around its point, as shares of how far the
// edge spreads. No two of the eight share a column or a row, so the widest
// gap between them across either axis is a quarter of the spread. A limb
// thinner than the spread (a leg under a low lamp) then always meets some
// of them. Four reads at the corners stepped over such a limb, and its
// shadow was dark along its edges and lit down its middle.
const TILE_TAPS: u32 = 8u;
const TILE_SPREAD: array<vec2<f32>, 8> = array<vec2<f32>, 8>(
    vec2<f32>(0.125, -0.375),
    vec2<f32>(-0.125, 0.375),
    vec2<f32>(0.625, 0.125),
    vec2<f32>(-0.375, -0.625),
    vec2<f32>(-0.625, 0.625),
    vec2<f32>(-0.875, -0.125),
    vec2<f32>(0.375, 0.875),
    vec2<f32>(0.875, -0.875),
);

// A depth of `tile` as a distance from its light (metres).
fn tile_metres(tile: GpuTile, depth: f32) -> f32 {
    let near = tile.depth.x;
    let far = tile.depth.y;
    if tile.depth.z > 0.5 {
        return near + depth * (far - near);
    }
    return far * near / max(far - depth * (far - near), 1e-4);
}

// How much of a light reaches `position` past the caster in `tile`. The
// caster's centre lies `ahead` metres from `position` toward the light,
// whose source spans `source` radians across its half. First the depths
// around the point's place in the tile are read, as far apart as the
// light's source would spread the edge from the caster's centre. Those
// nearer the light than the point are what casts there, and their mean
// distance in front of the point sets how far the edge spreads. So a
// shadow is sharp where it meets what casts it (a foot, a plank on the
// sand) and softer farther away. Then depth comparisons are read that far
// apart, each filtered over 2 by 2 texels. Both readings are spread as
// `TILE_SPREAD` says.
fn tile_visibility(position: vec3<f32>, ahead: f32, tan_s: f32, tile: GpuTile) -> f32 {
    let clip = tile.view_proj * vec4<f32>(position, 1.0);
    if clip.w <= 1e-4 || clip.z <= 0.0 {
        return 1.0;
    }
    let inv_w = 1.0 / clip.w;
    let ndc = clip.xyz * inv_w;
    if abs(ndc.x) >= 1.0 || abs(ndc.y) >= 1.0 {
        return 1.0;
    }
    let uv = tile.rect.xy + vec2<f32>(ndc.x + 1.0, 1.0 - ndc.y) * 0.5 * tile.rect.zw;
    let depth = min(ndc.z, 1.0) - TILE_BIAS;
    let texel = tile.span.y;
    let low = tile.rect.xy + vec2<f32>(texel);
    let high = tile.rect.xy + tile.rect.zw - vec2<f32>(texel);
    let layer = i32(tile.span.z);
    // With Shadows at Low, one depth comparison at the point, filtered over
    // 2 by 2 texels, gives a hard edge.
    if shadows.low != 0u {
        return textureSampleCompareLevel(tile_atlas, tile_sampler, clamp(uv, low, high), layer, depth);
    }
    // How far the edge spreads behind a gap of `metres`, as a share of the
    // atlas.
    let widest = tile.rect.z * 0.125;
    let tan_over_span = tan_s / tile.span.x * tile.rect.z;
    let search = clamp(tan_over_span * max(ahead, 0.0), texel, widest);
    let point = tile_metres(tile, depth);
    var reach = search;
    let last = vec2<i32>(textureDimensions(tile_atlas)) - 1;
    let clamped_layer = clamp(layer, 0, i32(textureNumLayers(tile_atlas)) - 1);
    let inv_texel = 1.0 / texel;
    var blockers = 0.0;
    var gap = 0.0;
    for (var k = 0u; k < TILE_TAPS * TILE_SEARCH; k++) {
        let at = clamp(uv + TILE_SPREAD[k] * search, low, high);
        let found = textureLoad(tile_atlas, clamp(vec2<i32>(at * inv_texel), vec2<i32>(0), last), clamped_layer, 0);
        if found < depth {
            blockers += 1.0;
            gap += point - tile_metres(tile, found);
        }
    }
    if TILE_SEARCH == 1u {
        if blockers == 0.0 {
            return 1.0;
        }
        reach = clamp(tan_over_span * (gap / blockers), texel, widest);
    }
    var lit = 0.0;
    for (var k = 0u; k < TILE_TAPS; k++) {
        lit += textureSampleCompareLevel(tile_atlas, tile_sampler, clamp(uv + TILE_SPREAD[k] * reach, low, high), layer, depth);
    }
    return smoothstep(0.0, 1.0, lit * (1.0 / f32(TILE_TAPS)));
}

// The kept tile of `near_box`'s placeable under the light whose bit is
// `lights`, or `NO_TILE`.
fn kept_tile(near_box: vec4<u32>, b: GpuBox, lights: u32) -> u32 {
    let wanted = firstTrailingBit(lights) + 1u;
    let slots = b.tiles.y;
    for (var slot = 0u; slot < min(slots, KEPT_LIGHTS); slot++) {
        if ((near_box.w >> (6u * slot)) & 63u) == wanted {
            return b.tiles.x + slot;
        }
    }
    return NO_TILE;
}

fn near_lights_mask(near: Near) -> u32 {
    var mask = 0u;
    var casters = near.at;
    for (var k = 0u; k < near_count(near); k++) {
        mask |= shadows.casters[min(casters[k], CASTERS - 1u)].lights.x;
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        mask |= near_box_at(placeables[k]).y;
    }
    return mask;
}

// How much of light `index` of the list reaches `position` past the
// characters near it. It is 1 when all of it does and 0 when none does.
// Only the characters the light casts from are traced
// (`GpuCaster::lights`). Under Shadows at Ultra it is one ray toward the
// light (`ray_visibility`) in the place of the capsules, boxes and tiles.
// A fight's light's ray is then traced against the rooms too, so it runs
// with no caster near. The surface faces `normal`, which is 0 for a mesh
// without normals. Only a fight's ray reads it.
fn light_visibility(index: u32, light: GpuLight, position: vec3<f32>, normal: vec3<f32>, near: Near) -> f32 {
    let fight = light.kind.z == LIGHT_COMBAT;
    var walls = false;
@if(RAY_QUERIES) {
    walls = fight && shadows.rays != 0u;
}
    if !walls && near.count == 0u && near.boxes == 0u {
        return 1.0;
    }
    let to_light = fight_point(light, position) - position;
    let distance = length(to_light);
    if distance < 1e-3 {
        return 1.0;
    }
    var source = max(atan(LAMP_SOURCE / distance), LEAST_SOURCE);
    let sun = light.position_radius.w >= SUN_RADIUS;
    if sun {
        source = SUN_SOURCE;
    } else if fight {
        source = max(atan((FIGHT_SOURCE + 0.5 * light.way.w) / distance), LEAST_SOURCE);
    }
@if(RAY_QUERIES) {
    if shadows.rays != 0u {
        return ray_visibility(position, normal, to_light / distance, select(distance, RAY_REACH, sun), select(source, SUN_RAY_SOURCE, sun), near, 1u << index, fight);
    }
}
    return cone_visibility(position, to_light / distance, distance, source, near, 1u << index, fight);
}

@if(RAY_QUERIES) {
// The fragment's place on the screen, in pixels, for the noise that moves
// a shadow ray across a light's source each frame (`ray_noise`). The
// fragment shader sets it first.
var<private> ray_pixel: vec2<f32>;

// A sun's ray ends this far from the fragment (metres). No caster whose
// shadow falls on a fragment stands farther from it than that.
const RAY_REACH: f32 = 40.0;
// A ray starts this far from the fragment (metres).
const RAY_START: f32 = 0.002;
// A fight's light's ray starts this far off the surface along its normal,
// and ends this far short of the light (metres). The surface's own room
// mesh then does not stop it.
const RAY_LIFT: f32 = 0.03;
// The instances' masks. Characters carry bit 4 (`16u`) in addition to bit 0,
// rooms carry bit 1 (`2u`), placeables carry bits 0|2 (`5u`), and doors carry
// bits 0|2|3 (`13u`). Narrowing masks lets hardware BVH traversal skip
// irrelevant geometry classes without waking candidate intersection shaders.
const RAY_CASTERS: u32 = 1u;
const RAY_WALLS: u32 = 3u;
const RAY_PROPS: u32 = 4u;
const RAY_ROOM_DOORS: u32 = 10u;
const RAY_CHARS: u32 = 16u;
const RAY_WALLS_CHARS: u32 = 26u;

// Conservative sphere-vs-cone test against `near` characters and placeables.
// Returns bit 0 when any eligible character's padded sphere intersects the
// shadow cone from `position` along `direction` up to `distance`, and bit 1
// when any eligible placeable's padded sphere does. `tan_s` is `tan(source)`.
fn near_cone_hits(
    position: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    tan_s: f32,
    near: Near,
    lights: u32,
) -> u32 {
    var hits = 0u;
    let sec_s = sqrt(1.0 + tan_s * tan_s);
    var casters = near.at;
    for (var k = 0u; k < near_count(near); k++) {
        let caster = caster_at(casters[k]);
        if lights != 0u && (caster.lights.x & lights) == 0u {
            continue;
        }
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let r_sph = caster.sphere.w + 0.15;
        if ahead <= -r_sph || ahead >= distance + r_sph {
            continue;
        }
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = r_sph * sec_s + max(ahead, 0.0) * tan_s;
        if dot(perp, perp) <= r_cone * r_cone {
            hits = hits | 1u;
            break;
        }
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(placeables[k]);
        if lights != 0u && (near_box.y & lights) == 0u {
            continue;
        }
        let b = boxes.boxes[min(near_box.x, BOXES - 1u)].centre;
        let centre = b.xyz - position;
        let ahead = dot(centre, direction);
        let r_sph = b.w + 0.15;
        if ahead <= -r_sph || ahead >= distance + r_sph {
            continue;
        }
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = r_sph * sec_s + max(ahead, 0.0) * tan_s;
        if dot(perp, perp) <= r_cone * r_cone {
            hits = hits | 2u;
            break;
        }
    }
    return hits;
}

// Interleaved gradient noise of `pixel`: a number from 0 to 1 that changes
// from one pixel to the next in a pattern the temporal resolve blends well.
fn gradient_noise(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

// A number from 0 to 1 for the pixel `pixel`, with no pattern across the
// screen.
fn pixel_hash(pixel: vec2<f32>) -> f32 {
    let p = vec2<u32>(max(pixel, vec2<f32>(0.0)));
    var h = p.x * 1664525u + p.y * 1013904223u;
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) / 16777216.0;
}

// Three numbers from 0 to 1 for this fragment and this frame. The first is
// how far from the middle of a light's source a shadow ray goes, the second
// in which direction. The third eases a far caster's shadow (`ray_blocks`).
// The first two are gradient noises, the second over the pixel's place
// with its two sides swapped, so the two do not follow each other. Each
// moves with the frame's number, so the frames a pixel blends cover the
// source, and TAA or DLSS blends the rays into a soft edge.
fn ray_noise() -> vec3<f32> {
    let frame = globals.frame_count % 1024u;
    let moved = vec2<f32>(5.588238 * f32(frame % 64u));
    return vec3<f32>(
        gradient_noise(ray_pixel + moved),
        gradient_noise(ray_pixel.yx + vec2<f32>(31.0, 7.0) + moved),
        fract(pixel_hash(ray_pixel) + 0.618034 * f32(frame)),
    );
}

// Whether a candidate hit on the mesh numbered `number` (`ray_number`)
// stops a ray from `position` toward the light whose bit is `lights`. This
// keeps step 2's rules. A hit on the fragment's own model is rejected. A
// character must be among the casters `near` the fragment. That leaves out
// the fragment's own character, a character whose shadow does not fall on
// the fragment's room, one a storey above it and one behind it. The light
// must cast from the character (`GpuCaster::lights`), which leaves out the
// lights that do not see it and a light within 0.4 m of its body. A
// placeable must be among the boxes near the fragment by the same rules,
// and the light must cast from its box. A caster's shadow eases away over
// the last of its reach, as `ease` against a noise of the frame. A room's
// mesh, and a door that is not the fragment's own, stop a fight's light
// (`fight`). A door stops no other light. Only a fight's ray meets a room.
fn ray_blocks(number: u32, position: vec3<f32>, near: Near, lights: u32, fight: bool) -> f32 {
    if (number & RAY_ROOM) != 0u {
        return select(0.0, 1.0, fight);
    }
    let model = number & RAY_MODEL;
    if (number & RAY_PROP) == 0u {
        let slot = (number >> 10u) & 63u;
        var casters = near.at;
        for (var k = 0u; k < near_count(near); k++) {
            if casters[k] != slot {
                continue;
            }
            let caster = caster_at(slot);
            if lights != 0u && (caster.lights.x & lights) == 0u {
                return 0.0;
            }
            let gap = max(length(caster.sphere.xyz - position) - caster.sphere.w, 0.0);
            let reach = caster_reach(caster);
            return 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
        }
        return 0.0;
    }
    // A model number of 1,024 or more keeps only its low 10 bits in the
    // instance's number. A placeable whose low bits are the fragment's own
    // is left out, so a body never shades itself, at the cost of a missing
    // shadow in the rare case of two such models side by side.
    if near.owner != NO_OWNER && model == (near.owner & RAY_MODEL) {
        return 0.0;
    }
    if (number & RAY_DOOR) != 0u {
        return select(0.0, 1.0, fight);
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(placeables[k]);
        if (near_box.z & RAY_MODEL) != model {
            continue;
        }
        if lights != 0u && (near_box.y & lights) == 0u {
            return 0.0;
        }
        let b = box_at(near_box.x);
        let gap = max(length(b.centre.xyz - position) - b.centre.w, 0.0);
        return 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
    }
    return 0.0;
}

// How much of a light along `direction`, `distance` away and `source`
// radians across its half, reaches `position` past the casters `near`
// it, using 2 opposed stratified rays and analytical distance fade.
fn ray_visibility(position: vec3<f32>, normal: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, near: Near, lights: u32, fight: bool) -> f32 {
    // Declared here, not in the loop: naga's Metal output fails on a ray
    // query declared in a nested block.
    var query: ray_query;
    let tan_s = tan(source);
    let cone_hits = near_cone_hits(position, direction, distance, tan_s, near, lights);
    if !fight && cone_hits == 0u {
        return 1.0;
    }
    let room_doors_only = fight && cone_hits == 0u;
    let opaque_room_doors = room_doors_only && near.owner == NO_OWNER;
    let base_mask = select(0u, RAY_CHARS, (cone_hits & 1u) != 0u)
        | select(0u, RAY_PROPS, (cone_hits & 2u) != 0u)
        | select(0u, RAY_ROOM_DOORS, fight);
    let noise = ray_noise();
    let side = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(direction.x) > 0.9));
    let across = normalize(cross(direction, side));
    let up = cross(across, direction);
    var vis_sum = 0.0;
    for (var s = 0u; s < 2u; s++) {
        let r = select(vec2<f32>(noise.x, noise.y), vec2<f32>(1.0 - noise.x, fract(noise.y + 0.5)), s == 1u);
        let turn = 6.2831853 * r.y;
        let offset = (across * cos(turn) + up * sin(turn)) * (sqrt(r.x) * tan_s);
        let way = direction + offset;
        let length_of_way = max(length(way), 1e-6);
        var toward = way / length_of_way;
        var reach = min(distance * length_of_way, RAY_REACH);
        var origin = position;
        var start = RAY_START;
        let mask = base_mask;
        if fight {
            // The point of the source this sample's ray goes to, seen from the
            // lifted start.
            let lift = normal * (RAY_LIFT * select(-1.0, 1.0, dot(normal, toward) >= 0.0));
            let light_at = position + toward * reach;
            origin = position + lift;
            let path = light_at - origin;
            let path_length = length(path);
            toward = path / max(path_length, 1e-4);
            reach = path_length - RAY_LIFT;
            start = select(RAY_START, RAY_LIFT, dot(normal, normal) < 1e-8);
            if reach <= start {
                vis_sum = vis_sum + 1.0;
                continue;
            }
        }
        if opaque_room_doors {
            rayQueryInitialize(&query, scene_rays, RayDesc(RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT, RAY_ROOM_DOORS, start, reach, origin, toward));
            _ = rayQueryProceed(&query);
            let hit = rayQueryGetCommittedIntersection(&query);
            vis_sum = vis_sum + select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
            continue;
        }
        var soft_block = 0.0;
        rayQueryInitialize(&query, scene_rays, RayDesc(RAY_FLAG_FORCE_NO_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, start, reach, origin, toward));
        while rayQueryProceed(&query) {
            let hit = rayQueryGetCandidateIntersection(&query);
            let block = ray_blocks(ray_number(hit.instance_custom_data, hit.geometry_index), position, near, lights, fight);
            if block >= 0.99 {
                soft_block = 1.0;
                rayQueryConfirmIntersection(&query);
            } else {
                soft_block = max(soft_block, block);
            }
        }
        let hit = rayQueryGetCommittedIntersection(&query);
        vis_sum = vis_sum + select(1.0 - soft_block, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
    }
    return vis_sum * 0.5;
}
}

// How much of a source along `direction`, `distance` away and `source`
// radians across its half, reaches `position` past the characters `near`
// it. Only the characters with a bit of `lights` set in their
// `GpuCaster::lights` are traced. A fight's light (`fight`) reads no
// placeable's kept tile.
fn cone_visibility(position: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, near: Near, lights: u32, fight: bool) -> f32 {
    let cos_s = cos(source);
    let sin_s = sin(source);
    let tan_s = sin_s / max(cos_s, 1e-6);
    var kept = 1.0;
    var casters = near.at;
    for (var k = 0u; k < near_count(near); k++) {
        let caster = caster_at(casters[k]);
        if lights != 0u && (caster.lights.x & lights) == 0u {
            continue;
        }
        // The cone toward the light must pass through the caster's sphere.
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = caster.sphere.w + max(ahead, 0.0) * source;
        if ahead <= -caster.sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        var lit = 1.0;
        if lights != 0u && (caster.tiles.y & lights) != 0u {
            // The light has a tile of this caster. The tiles of the lights
            // before it in the list come first. A fight's light has one only
            // with Shadows at Low.
            let tile = caster.tiles.x + countOneBits(caster.tiles.y & (lights - 1u));
            lit = tile_visibility(position, ahead, tan_s, tile_at(tile));
        } else {
            let first = caster.lights.y;
            let end = capsules_end(first, caster.lights.z);
            for (var j = first; j < end; j++) {
                lit *= 1.0 - capsule_occlusion(position, direction, distance, source, cos_s, sin_s, capsule_at(j));
                if lit <= 0.002 {
                    break;
                }
            }
        }
        if lit < 0.999 {
            let gap = max(length(centre) - caster.sphere.w, 0.0);
            let reach = caster_reach(caster);
            let ease = 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
            kept *= 1.0 - (1.0 - lit) * ease;
            if kept <= 0.002 {
                return 0.0;
            }
        }
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(placeables[k]);
        if lights != 0u && (near_box.y & lights) == 0u {
            continue;
        }
        let box_idx = near_box.x;
        let box_sphere = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
        let centre = box_sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = box_sphere.w + max(ahead, 0.0) * source;
        if ahead <= -box_sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        let b = box_at(box_idx);
        // A box does not shadow a light inside it: a kolto tank's or a Star
        // Map's own light. Its box shaded a wide ring of floor round it from
        // that light, which the owner saw on Manaan (21 November 2026).
        if box_distance(position + direction * distance, b) <= 0.0 {
            continue;
        }
        // A light with a kept tile of the placeable reads the tile. The
        // rest trace its box, unless it casts from its tiles alone.
        var tile = NO_TILE;
        if !fight {
            tile = kept_tile(near_box, b, lights);
        }
        // A point inside a box above its sunken base is not shaded by it
        // (`inside_box`).
        if tile == NO_TILE && ((b.tiles.z & BOX_CASTS) == 0u || inside_box(position, b)) {
            continue;
        }
        let gap = max(length(centre) - b.centre.w, 0.0);
        let ease = 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
        if tile != NO_TILE {
            let lit = tile_visibility(position, ahead, tan_s, kept_tile_at(tile));
            kept *= 1.0 - (1.0 - lit) * ease;
        } else {
            kept *= 1.0 - box_occlusion(position, direction, distance, source, b) * ease;
        }
        if kept <= 0.002 {
            return 0.0;
        }
    }
    return kept;
}

// How open the fragment at `pixel` is to the room's light: 1 in the open,
// less where something stands close to it (`ambient_occlusion`). It is 1
// on a surface the occlusion is not worked out for: under Classic lighting,
// under multisampling, and on what is truly see-through.
//
// The occlusion at a pixel is worked out for the surface whose depth the
// prepass holds there. A blended opaque surface (a bush, a bantha's hair)
// is in the prepass only where it is solid (`material.rs`'s
// `PROXY_SOLID`). Where it is less solid, the prepass holds what lies
// behind it, and the occlusion there is that surface's. Where a wall stands
// behind a bush, that occlusion is dark, and it drew a dark outline along
// the bush's edges and dark patches through its leaves. So a fragment that
// stands more than `OWN_GAP` metres in front of the surface in the prepass
// takes no occlusion, as a see-through surface takes none. A fragment the
// prepass drew stands where the prepass's surface is, and keeps its
// occlusion. So does a blended patch laid on the ground, such as a pile of
// sand, which takes the occlusion of the ground under it.
const OWN_GAP: f32 = 0.1;

// How far in front of the camera (metres) a point of depth `depth` stands.
// A perspective view's depths are reversed, with no far plane, so the
// distance is the near plane's over the depth. An orthographic view's
// depth falls evenly with the distance.
fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
}

fn ambient_open(pixel: vec4<f32>) -> f32 {
@if(OCCLUDED) {
@if(!ROOM_SURFACE) {
@if(DEPTH_PREPASS) {
@if(!MULTISAMPLED) {
    let at = clamp(vec2<i32>(pixel.xy), vec2<i32>(0), vec2<i32>(textureDimensions(depth_prepass_texture)) - 1);
    let drawn = textureLoad(depth_prepass_texture, at, 0i);
    if drawn != pixel.z && view_distance(drawn) - view_distance(pixel.z) > OWN_GAP {
        return 1.0;
    }
}
}
}
    let ssao_at = clamp(vec2<i32>(pixel.xy), vec2<i32>(0), vec2<i32>(textureDimensions(screen_space_ambient_occlusion_texture)) - 1);
    return textureLoad(screen_space_ambient_occlusion_texture, ssao_at, 0i).r;
} @else {
    return 1.0;
}
}

// What the room's light is multiplied by on a surface of colour `base`
// that is `open` to it. The occlusion is a share of light, so it is taken
// on linear light and brought back to the stored values the lighting is
// worked out on. Light bounces between bright surfaces, so a bright surface
// darkens less than a dark one (Bevy's `ssao_multibounce`).
fn pbr_specular_scale() -> f32 {
    let raw = lights.visual_scales & 0xffffu;
    return select(f32(raw - 1u) * 0.001, 1.0, raw == 0u);
}

fn ao_strength_scale() -> f32 {
    let raw = (lights.visual_scales >> 16u) & 0xffffu;
    return select(f32(raw - 1u) * 0.001, 1.0, raw == 0u);
}

fn dark_room_light() -> f32 {
    return max(lights.sun_color.w, 0.0);
}

// Smoothly lifts very dark and unlit indirect lighting in linear space when the
// player raises `display.dark_room_light` (`0.0` = off, `1.0` = 100%). Bright
// lit areas are untouched, and subtle hemisphere + AO modulation preserves 3D
// form inside otherwise pitch-black rooms.
fn apply_dark_room_lift(
    lin: vec3<f32>,
    normal: vec3<f32>,
    has_normal: bool,
    ao_lin: vec3<f32>,
) -> vec3<f32> {
    let lift = dark_room_light();
    if lift <= 0.001 {
        return lin;
    }
    let hemi = select(0.84, 0.72 + 0.28 * clamp(normal.y * 0.5 + 0.5, 0.0, 1.0), has_normal);
    let ao_mod = mix(vec3<f32>(1.0), clamp(ao_lin, vec3<f32>(0.25), vec3<f32>(1.0)), 0.65);
    let amb_lin = decode_22(params.world_ambient.rgb);
    let amb_luma = dot(amb_lin, LUMA);
    let tint = select(
        vec3<f32>(1.0),
        mix(vec3<f32>(1.0), clamp(amb_lin / max(amb_luma, 0.02), vec3<f32>(0.75), vec3<f32>(1.25)), 0.30),
        amb_luma > 0.008,
    );
    let fill = vec3<f32>(0.10 * lift) * tint * hemi * ao_mod;
    let cur_luma = dot(lin, LUMA);
    let target_luma = dot(fill, LUMA);
    let dark_w = 1.0 - smoothstep(0.0, max(target_luma * 3.0, 0.08), cur_luma);
    return lin + fill * dark_w;
}

fn room_light_kept(open: f32, base: vec3<f32>) -> vec3<f32> {
@if(OCCLUDED) {
    let eff_open = clamp(1.0 - (1.0 - open) * ao_strength_scale(), 0.0, 1.0);
    if eff_open >= 0.999 {
        return vec3<f32>(1.0);
    }
    return pow(max(ssao_multibounce(eff_open, decode(base)), vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
} @else {
    return vec3<f32>(1.0);
}
}

// The share of the occlusion a lightmapped surface takes, and the share of
// the contact darkening (`contact_shade`) kept beside the occlusion.
// Without the occlusion all of the contact darkening is kept.
@if(OCCLUDED) {
const LIGHTMAP_OCCLUDED: f32 = f32(constants::AO_LIGHTMAP_PERMILLE) / 1000.0;
const CONTACT_KEPT: f32 = f32(constants::AO_CONTACT_PERMILLE) / 1000.0;
} @else {
const LIGHTMAP_OCCLUDED: f32 = 0.0;
const CONTACT_KEPT: f32 = 1.0;
}

// The source of the room's light that model `model` keeps off the floor
// (`ProbeList::room_lights`): xyz the direction toward it, w how many
// radians it spans across its half. A model with no entry takes a source
// straight above, `OVERHEAD_SOURCE` wide. So does every model in Classic
// lighting, in an area without probes, and under `KJK_ROOM_SHADOW=up`.
fn room_light_of(model: u32) -> vec4<f32> {
    if model < PROBE_SLOTS {
        let room = probe_list.room_lights[min(model, PROBE_SLOTS - 1u)];
        if room.w > 0.0 {
            return room;
        }
    }
    return vec4<f32>(0.0, 1.0, 0.0, OVERHEAD_SOURCE);
}

// How much of the room's light reaches `position` past the characters and
// placeables `near` it. Each one blocks the source of its own room light
// (`room_light_of`), so each throws its shadow its own way. It is traced as
// `cone_visibility` traces a lamp, from every caster's capsules and every
// placeable's box. No tile is read.
fn room_light_visibility(position: vec3<f32>, near: Near) -> f32 {
    var casters = near.at;
    var kept = 1.0;
    for (var k = 0u; k < near_count(near); k++) {
        let caster = caster_at(casters[k]);
        let room = room_light_of(caster.lights.w);
        let direction = room.xyz;
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, ROOM_LIGHT_DISTANCE);
        let r_cone = caster.sphere.w + max(ahead, 0.0) * room.w;
        if ahead <= -caster.sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        let cos_s = cos(room.w);
        let sin_s = sin(room.w);
        var lit = 1.0;
        let first = caster.lights.y;
        let end = capsules_end(first, caster.lights.z);
        for (var j = first; j < end; j++) {
            lit *= 1.0 - capsule_occlusion(position, direction, ROOM_LIGHT_DISTANCE, room.w, cos_s, sin_s, capsule_at(j));
            if lit <= 0.002 {
                break;
            }
        }
        if lit < 0.999 {
            let gap = max(length(centre) - caster.sphere.w, 0.0);
            let reach = caster_reach(caster);
            let ease = 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
            kept *= 1.0 - (1.0 - lit) * ease;
            if kept <= 0.002 {
                return 0.0;
            }
        }
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(placeables[k]);
        let box_idx = near_box.x;
        let box_sphere = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
        let room = room_light_of(near_box.z);
        let direction = room.xyz;
        // Under the fitted lights' trials a placeable's source is at least
        // `FITTED_BOX_SOURCE` wide, so its shadow is soft away from its foot.
        var source = room.w;
        if light_trial() != 0u {
            source = max(source, FITTED_BOX_SOURCE);
        }
        let centre = box_sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, ROOM_LIGHT_DISTANCE);
        let r_cone = box_sphere.w + max(ahead, 0.0) * source;
        if ahead <= -box_sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        let b = box_at(box_idx);
        if (b.tiles.z & BOX_CASTS) == 0u || inside_box(position, b) {
            continue;
        }
        let gap = max(length(centre) - b.centre.w, 0.0);
        let ease = 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
        kept *= 1.0 - box_occlusion(position, direction, ROOM_LIGHT_DISTANCE, source, b) * ease;
        if kept <= 0.002 {
            return 0.0;
        }
    }
    return kept;
}

// What a surface keeps of the light bounced about the room where a
// character's body nearly meets it. That is under the feet, beside a body
// lying on the floor, and behind a back against a wall.
fn contact_shade(position: vec3<f32>, normal: vec3<f32>, near: Near) -> f32 {
    var casters = near.at;
    var kept = 1.0;
    for (var k = 0u; k < near_count(near); k++) {
        let ci = casters[k];
        let sphere = shadows.casters[min(ci, CASTERS - 1u)].sphere;
        let reach = sphere.w + CONTACT_REACH;
        let off = position - sphere.xyz;
        if dot(off, off) >= reach * reach {
            continue;
        }
        let c_lights = shadows.casters[min(ci, CASTERS - 1u)].lights;
        let first = c_lights.y;
        let end = capsules_end(first, c_lights.z);
        for (var j = first; j < end; j++) {
            let capsule = capsule_at(j);
            let a = capsule.a.xyz;
            let ba = capsule.b.xyz - a;
            let s = saturate(dot(position - a, ba) / max(dot(ba, ba), 1e-8));
            let to_body = a + ba * s - position;
            let facing_raw = dot(normal, to_body);
            if facing_raw <= 0.0 {
                continue;
            }
            let radius = capsule.a.w;
            let max_d = radius + CONTACT_REACH;
            let gap2 = dot(to_body, to_body);
            if gap2 >= max_d * max_d {
                continue;
            }
            let inv_gap = inverseSqrt(max(gap2, 1e-8));
            let gap = gap2 * inv_gap;
            let clearance = gap - radius;
            let facing = min(facing_raw * inv_gap, 1.0);
            let near_body = 1.0 - smoothstep(0.0, CONTACT_REACH, clearance);
            let seen = min(1.0, (radius * radius) / max(gap2, 1e-8));
            kept *= 1.0 - CONTACT_DARKNESS * facing * near_body * seen;
        }
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let box_idx = near_box_at(placeables[k]).x;
        let centre = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
        let reach = centre.w + CONTACT_REACH;
        let to_box = centre.xyz - position;
        if dot(to_box, to_box) >= reach * reach {
            continue;
        }
        let facing_raw = dot(normal, to_box);
        if facing_raw <= 0.0 {
            continue;
        }
        let b = box_at(box_idx);
        if (b.tiles.z & BOX_CASTS) == 0u {
            continue;
        }
        let clearance = box_distance(position, b);
        // The floor under a placeable, inside the box's sunken base, is as
        // dark as the floor at the box's side (`inside_box`).
        if clearance >= CONTACT_REACH || inside_box(position, b) {
            continue;
        }
        let facing = min(facing_raw * inverseSqrt(max(dot(to_box, to_box), 1e-8)), 1.0);
        let near_box = 1.0 - smoothstep(0.0, CONTACT_REACH, clearance);
        kept *= 1.0 - CONTACT_DARKNESS * BOX_CONTACT * facing * near_box;
    }
    return kept;
}

// What `light` weighs in `room_shadow` at `position` of `room` facing
// `normal`, or zero when it does not light the point.
fn room_light_weight(light: GpuLight, position: vec3<f32>, normal: vec3<f32>, room: u32) -> vec3<f32> {
    if light.kind.x != 0u
        || light.kind.z == LIGHT_COMBAT
        || light.kind.w == LIGHT_SOURCE_ROOM_ANIMATED
        || !reaches_room(light, room)
    {
        return vec3<f32>(0.0);
    }
    let radius = light.position_radius.w;
    let to_light = light.position_radius.xyz - position;
    let dist2 = dot(to_light, to_light);
    if dist2 >= radius * radius {
        return vec3<f32>(0.0);
    }
    let inv_dist = inverseSqrt(max(dist2, 1e-8));
    let facing = max(0.0, dot(normal, to_light * inv_dist));
    if facing <= 0.0 {
        return vec3<f32>(0.0);
    }
    let distance = dist2 * inv_dist;
    let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
    let reach = 1.0 - smoothstep(0.9 * radius, radius, distance);
    let weight = light.color_multiplier.rgb * (light.color_multiplier.w * falloff * reach * facing);
    if max3(weight) < 1e-3 {
        return vec3<f32>(0.0);
    }
    return weight;
}

// A room's baked light `lighting` at `position` of room `room`, with the
// characters' shadows on it. The lightmap is taken to hold the light of
// each light of the list that lights the point, and light bounced about
// the room. Each light's share of the lightmap is its weight over all the
// weights. A light's weight is how much it would light the point by
// fixed-function lighting, from its colour, falloff and facing. A shadow
// takes the share of each light it blocks, so it never takes more than the
// lightmap holds. It always leaves `ROOM_KEPT` of the baked light. A
// fight's light is not in the lightmap, so its shadow is taken where its
// light is added (`combat_lights`).
//
// `sunlit` is the share of the suns that reaches the point, where the
// lightmap knows it, and 1 elsewhere. A sun's shadow takes that share of the
// sun's light alone: in the shade of a house the sun gives nothing, so a
// character there blocks nothing of it.
fn room_shadow(position: vec3<f32>, normal: vec3<f32>, room: u32, lighting: vec3<f32>, near: Near, sunlit: f32, baked_room: bool) -> vec3<f32> {
    var cast_near = near;
    if baked_room {
        cast_near = characters_only(near);
    }
    if cast_near.count == 0u && cast_near.boxes == 0u {
        return lighting;
    }
    var weights = vec3<f32>(FILL_WEIGHT);
    var blocked = vec3<f32>(0.0);
@if(FITTED_LIGHTS) {
    // Baked outdoor areas store their exact directional suns in `probe_list.sun_way`
    // (`sun_curve.w < 0.5`); trace character shadows directly along those directions
    // rather than relying on legacy AreaLights that may sit at a different angle or be evicted.
    let use_probe_suns = baked_room && probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5;
    if use_probe_suns {
        let facing1 = max(0.0, dot(normal, probe_list.sun_way.xyz));
        let weight1 = probe_list.sun_colour.rgb * facing1;
        if max3(weight1) >= 1e-3 {
            weights = weights + weight1 * (1.0 + SKY_FILL);
            if sunlit > 1e-3 {
                let vis1 = baked_sun_visibility(position, normal, probe_list.sun_way.xyz, cast_near);
                blocked = blocked + weight1 * sunlit * (1.0 - vis1);
            }
        }
        if probe_list.sun2_way.w > 0.5 {
            let facing2 = max(0.0, dot(normal, probe_list.sun2_way.xyz));
            let weight2 = probe_list.sun2_colour.rgb * facing2;
            if max3(weight2) >= 1e-3 {
                weights = weights + weight2 * (1.0 + SKY_FILL);
                if sunlit > 1e-3 {
                    let vis2 = baked_sun_visibility(position, normal, probe_list.sun2_way.xyz, cast_near);
                    blocked = blocked + weight2 * sunlit * (1.0 - vis2);
                }
            }
        }
    }
}
    var cast_mask = 0u;
    if !baked_room {
        cast_mask = near_lights_mask(cast_near);
        let n_lights = light_count();
        var mask = cast_mask;
        for (var step = 0u; step < MAX_LIGHTS; step++) {
            if mask == 0u {
                break;
            }
            let i = firstTrailingBit(mask);
            mask = mask & (mask - 1u);
            if i >= n_lights {
                break;
            }
            let light = light_at(i);
            let weight = room_light_weight(light, position, normal, room);
            if max3(weight) == 0.0 {
                continue;
            }
            let radius = light.position_radius.w;
            weights = weights + weight;
            if radius >= SUN_RADIUS {
                weights = weights + weight * SKY_FILL;
            }
            // Only the baked trial knows a share below 1 (`FITTED_LIGHTS`).
@if(FITTED_LIGHTS) {
            let reaches = select(1.0, sunlit, radius >= SUN_RADIUS);
} @else {
            let reaches = 1.0;
}
            blocked = blocked + weight * reaches * (1.0 - light_visibility(i, light, position, normal, cast_near));
        }
    }
    // The room's light, kept off a surface that faces up. Its weight is
    // the same whichever way each caster's source lies. It traces every
    // capsule and box near, so Shadows at Low leaves it out.
    let up = OVERHEAD_WEIGHT * saturate(normal.y);
@if(FITTED_LIGHTS) {
    let do_overhead = !baked_room && up > 0.0 && shadows.low == 0u;
} @else {
    let do_overhead = up > 0.0 && shadows.low == 0u;
}
    if do_overhead {
        let overhead = room_light_visibility(position, cast_near);
        weights = weights + vec3<f32>(up);
        blocked = blocked + vec3<f32>(up * (1.0 - overhead));
    }
    // Non-casting lights only normalize `taken` when something is actually
    // blocked (or debug mode 2 asks for total weights).
    if !baked_room && (max3(blocked) > 0.0 || shadows.debug == 2u) {
        let n_lights = light_count();
        for (var i = 0u; i < n_lights; i++) {
            if (cast_mask & (1u << i)) != 0u {
                continue;
            }
            let light = light_at(i);
            let weight = room_light_weight(light, position, normal, room);
            if max3(weight) == 0.0 {
                continue;
            }
            weights = weights + weight;
            if light.position_radius.w >= SUN_RADIUS {
                weights = weights + weight * SKY_FILL;
            }
        }
    }
    let taken = lighting * blocked / weights;
    // `KJK_SHADOW_DEBUG=2`: red is the share of the light blocked, green
    // the weight of all the lights, blue how many characters are near.
    if shadows.debug == 2u {
        return vec3<f32>(max3(blocked / weights), max3(weights), f32(cast_near.count) / 6.0);
    }
    let contact = mix(1.0, contact_shade(position, normal, cast_near), CONTACT_KEPT);
    return max(lighting - taken, lighting * ROOM_KEPT) * contact;
}

// The point of a fight's light nearest `position`. For a light on a line
// (a flying bolt), it is the nearest point of the line. For any other light
// it is the light itself.
fn fight_point(light: GpuLight, position: vec3<f32>) -> vec3<f32> {
    let at = light.position_radius.xyz;
    let half = light.way.w;
    if half <= 0.0 {
        return at;
    }
    let along = clamp(dot(position - at, light.way.xyz), -half, half);
    return at + light.way.xyz * along;
}

// How strong a fight's light is at `distance` from it. It falls off as an
// inverse square around a core whose size is `FIGHT_CORE` of its `radius`.
// It is at full strength at the light and at half strength at the core's
// edge. Its long tail eases to nothing at the radius. The light is strong
// close by and never makes a flat disc.
fn fight_falloff(distance: f32, radius: f32) -> f32 {
    let x = distance / max(FIGHT_CORE * radius, 1e-4);
    let edge = distance / max(radius, 1e-4);
    let window = saturate(1.0 - edge * edge * edge * edge);
    return window * window / (1.0 + x * x);
}

// What one fight's light gives a surface at `position`, measured from the
// fragment itself. A surface turned away from the light keeps
// `COMBAT_WRAP` of it. A light that only brightens the ambient lights from
// all sides. So does any light on a mesh without normals.
// The open sky a rock wall's pixel sees (`wall_surface`): x the share of
// the sky over its small cracks and hollows, y the occlusion its diffuse
// light is multiplied by (`PbrProps::cavity`), z how much of what it
// mirrors it can see. All 1 on every other surface.
var<private> surface_open = vec3<f32>(1.0);
// How much of a direct light at `ndotl` reaches into the pixel's cracks
// (micro-shadowing, Chan 2018, "Material Advances in Call of Duty: WWII"):
// the occlusion is read as a cone of open sky, and light from outside the
// cone is shadowed. Returned over the pixel's diffuse occlusion, which
// multiplies all its light later, so a crack facing a light is lit by it
// as the cone allows rather than darkened as if the light were sky. 1 on
// every surface but a rock wall.
fn micro_shadow(ndotl: f32) -> f32 {
    if surface_open.x >= 0.999 && surface_open.y >= 0.999 {
        return 1.0;
    }
    let aperture = inverseSqrt(1.0 - min(surface_open.x, 0.9999));
    let lit = clamp(ndotl * aperture, 0.0, 1.0);
    return lit * lit / max(surface_open.y, 0.1);
}
fn fight_light(light: GpuLight, position: vec3<f32>, normal: vec3<f32>, has_normal: bool) -> vec3<f32> {
    let radius = light.position_radius.w;
    let to_light = fight_point(light, position) - position;
    let distance = length(to_light);
    if distance >= radius {
        return vec3<f32>(0.0);
    }
    var facing = 1.0;
    if has_normal && light.kind.x == 0u {
        let lambert = max(0.0, dot(normal, to_light / max(1e-4, distance)));
        facing = COMBAT_WRAP + (1.0 - COMBAT_WRAP) * lambert * micro_shadow(lambert);
    }
    // A light fitting's trial light shines mostly out of its fitting. Only
    // `KJK_FOUND_LIGHTS` gives a light a cone (`FITTED_LIGHTS`).
    var cone = 1.0;
@if(FITTED_LIGHTS) {
    if light.aim.w > 0.0 {
        let out = dot(light.aim.xyz, -to_light / max(1e-4, distance));
        // What is beside or behind it keeps a third, so the panel a lamp
        // sits in does not go black.
        cone = 0.33 + 0.67 * smoothstep(light.aim.w - 0.5, light.aim.w + 0.1, out);
    }
}
    return light.color_multiplier.rgb * (light.color_multiplier.w * fight_falloff(distance, radius) * facing * cone);
}

// Where each room's set `b` direct-light receiving scale starts (`fitted_lights::SCALES_AT`),
// where the grid's cells start (`fitted_lights::CELLS_AT`), and the strongest colour a list holds.
const FITTED_SCALES: u32 = 520u;
const FITTED_CELLS: u32 = 648u;
const FITTED_COLOUR_MOST: f32 = 4.0;

@if(FITTED_LIGHTS) {
// A word of the fitted lights' grid.
fn fitted_word(at: u32) -> u32 {
    return fitted[at / 4u][at % 4u];
}

// The receiving room's calibrated set `b` direct-light scale (`0.5..=6.0`, default 1.0).
fn fitted_room_scale(room: u32) -> f32 {
    if room >= VIS_ROOMS || arrayLength(&fitted) <= (FITTED_SCALES + VIS_ROOMS) / 4u {
        return 1.0;
    }
    let s = bitcast<f32>(fitted_word(FITTED_SCALES + room));
    return select(1.0, s, s > 1e-4 && s < 64.0);
}
}

// What the area's light fittings give a surface: with the shadows of the
// characters and placeables near it, without them, and GGX specular.
struct Fitted {
    lit: vec3<f32>,
    whole: vec3<f32>,
    spec: vec3<f32>,
}

struct PbrProps {
    roughness: f32,
    metalness: f32,
    f0: vec3<f32>,
    cavity: f32,
    shiny: f32,
}

fn derive_pbr(base_rgb: vec3<f32>, texel_a: f32, rm_texel: vec4<f32>) -> PbrProps {
    let has_env = (params.flags & ENVMAP) != 0u;
    let shiny = select(0.0, clamp(1.0 - texel_a, 0.0, 1.0), has_env);
    var roughness = 0.82;
    var metalness = 0.0;
    var cavity = 1.0;
    if (params.flags & HAS_PBR_RM) != 0u {
        roughness = clamp(rm_texel.r, 0.05, 1.0);
        metalness = clamp(rm_texel.g, 0.0, 1.0);
        // A blue of 0 is a fully closed recess. A map with no cavity at all
        // has its blue set to 255 at load (`material_maps::settle_rm_maps`).
        cavity = clamp(rm_texel.b, 0.1, 1.0);
    } else if has_env && shiny > 0.04 {
        let gloss = smoothstep(0.08, 0.92, shiny);
        roughness = mix(0.76, 0.18, gloss * gloss);
        metalness = smoothstep(0.25, 0.90, shiny) * 0.80;
    }
    var f0 = vec3<f32>(0.04);
    if metalness > 0.001 {
        f0 = mix(vec3<f32>(0.04), decode_22(base_rgb), metalness);
    }
    return PbrProps(roughness, metalness, f0, cavity, shiny);
}

// Cook-Torrance GGX microfacet specular term including NdotL cosine factor.
fn ggx_spec(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32, f0: vec3<f32>) -> vec3<f32> {
    let ndotl = max(dot(n, l), 0.0);
    if ndotl <= 1e-4 {
        return vec3<f32>(0.0);
    }
    let ndotv = max(dot(n, v), 1e-4);
    let h_raw = v + l;
    let h_len2 = dot(h_raw, h_raw);
    if h_len2 <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let h = h_raw * inverseSqrt(h_len2);
    let ndoth = max(dot(n, h), 0.0);
    let vdoth = max(dot(v, h), 0.0);
    let a = roughness * roughness;
    let a2 = max(a * a, 1e-4);
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * denom * denom);
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let omk = 1.0 - k;
    // Algebraically cancel `ndotv * ndotl` between Smith G and `4 * ndotv * ndotl`.
    let vis = 0.25 / max((ndotv * omk + k) * (ndotl * omk + k), 1e-4);
    let omv = max(1.0 - vdoth, 0.0);
    let omv2 = omv * omv;
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * (omv2 * omv2 * omv);
    let spec = min((d * vis * ndotl) * fresnel, vec3<f32>(PBR_SPEC_CAP));
@if(HAS_PAINT_COAT || WET_SURFACE) {
    if coat.x > 0.0 {
        return coat_spec(spec, ndotv, ndotl, ndoth, omv2 * omv2 * omv);
    }
}
    return spec;
}

@if(DETAIL_NORMAL) {
// The normal the surface is shaded with, for the reflections
// (`detail_normals.rs`). Zero where the surface has none.
var<private> detail_normal: vec3<f32>;
}

@if(HAS_PAINT_COAT || WET_SURFACE) {
// A painted texel's clear coat (`maps.paint`), or rain's film of water
// (`wet_surface`): x its share, y its roughness, z how bright the lights'
// highlights on it are. Zero off the paint and where it is dry.
var<private> coat: vec3<f32>;

const COAT_F0: f32 = 0.04;
// The light fittings are lamps, not points: on a coat smoother than this
// their highlight would shrink under a pixel.
const COAT_LIGHT_ROUGH: f32 = 0.16;
// How strongly a full coat asks the reflections to reflect (`ssr.wesl`).
const COAT_SSR: f32 = 0.55;

// The paint's specular `spec` under its clear coat, from `ggx_spec`'s dot
// products and its Fresnel term `omh5` ((1 - v.h)^5). The coat lets through
// what its own reflection leaves, and adds its own highlight.
fn coat_spec(spec: vec3<f32>, ndotv: f32, ndotl: f32, ndoth: f32, omh5: f32) -> vec3<f32> {
    let omv = 1.0 - ndotv;
    let omv2 = omv * omv;
    let coat_f = COAT_F0 + (1.0 - COAT_F0) * (omv2 * omv2 * omv);
    let cr = max(coat.y, COAT_LIGHT_ROUGH);
    let ca = cr * cr;
    let ca2 = max(ca * ca, 1e-4);
    let cdenom = ndoth * ndoth * (ca2 - 1.0) + 1.0;
    let cd = ca2 / (PI * cdenom * cdenom);
    let ck = (cr + 1.0) * (cr + 1.0) * 0.125;
    let comk = 1.0 - ck;
    let cvis = 0.25 / max((ndotv * comk + ck) * (ndotl * comk + ck), 1e-4);
    let cfres = COAT_F0 + (1.0 - COAT_F0) * omh5;
    let lobe = min(vec3<f32>((cd * cvis * ndotl) * cfres), vec3<f32>(PBR_SPEC_CAP));
    return spec * (1.0 - coat.x * coat_f) + lobe * (coat.x * coat.z);
}
}

@if(WET_SURFACE) {
// Rain's film of water between the puddles (`wet_surface`): x its share,
// y its roughness, z the paint's own coat under it. Zero where it is dry.
var<private> wet_film: vec3<f32>;
}

@if(HAS_HEIGHT_MAP) {
// A deep map crossed over many texels takes up to PARALLAX_DEEP_STEPS, so
// that no step passes over a rim's corner (one step per this many texels).
const PARALLAX_TEXELS_PER_STEP: f32 = 1.5;
const PARALLAX_DEEP_STEPS: f32 = 96.0;
// Under this cosine between the view and the surface the effect fades out,
// where the ray would cross the texture too far to stay put.
const PARALLAX_GRAZE_LOW: f32 = 0.08;
const PARALLAX_GRAZE_HIGH: f32 = 0.3;
const PARALLAX_SURFACE: f32 = 128.0 / 255.0;
// How far above the surface the march begins, as a share of the depth:
// the height of a raised plate up to 160 of 255.
const PARALLAX_RAISE: f32 = 0.25;
// What `parallax_steepness` counts as a wall. A wall shows the texture
// blurred by this many mips and darkened from its top to its foot.
const PARALLAX_WALL_MIP: f32 = 1.0;
const PARALLAX_WALL_AREA_MIP: f32 = 3.0;
const PARALLAX_WALL_DEEP: f32 = 0.03;
const PARALLAX_WALL_LOW: f32 = 1.0;
const PARALLAX_WALL_HIGH: f32 = 3.0;
const PARALLAX_WALL_BLUR: f32 = 4.0;
const PARALLAX_WALL_TOP: f32 = 0.55;
const PARALLAX_WALL_FLOOR: f32 = 0.2;
// How far inside a recess, from the foot of its far wall, the wall reads
// its colour when the bottom of the range lies past that wall.
const PARALLAX_WALL_FOOT_TEXELS: f32 = 3.0;
// Secant steps between the last layer above the height map and the first
// under it, so that a deep map does not show the layers as terraces.
const PARALLAX_REFINE: u32 = 3u;

// The self-shadow's march toward the light, and how steeply a raised edge
// must stand over the ray to shade it fully. An edge lower than the bias or
// nearer than the near limit (metres) casts nothing, so that the texture's
// grain does not speckle flat plates. A light this close to grazing casts
// nothing either: its march would cross the texture too far.
const PARALLAX_SHADOW_STEPS: f32 = 12.0;
const PARALLAX_SHADOW_SOFT: f32 = 6.0;
const PARALLAX_SHADOW_BIAS: f32 = 0.002;
const PARALLAX_SHADOW_NEAR: f32 = 0.015;
const PARALLAX_SHADOW_GRAZE_LOW: f32 = 0.15;
const PARALLAX_SHADOW_GRAZE_HIGH: f32 = 0.35;
// On a wall the march reads the height map this many times coarser, so
// that the rim's texel steps do not cut the shadow into teeth.
const PARALLAX_SHADOW_WALL_BLUR: f32 = 4.0;

// The depth under the surface of a height map's texel `h`, as a share of
// `maps.parallax.x`: 0 at grey 128, 1 at black, and at least -PARALLAX_RAISE.
fn height_to_depth(h: f32) -> f32 {
    return clamp((PARALLAX_SURFACE - h) / PARALLAX_SURFACE, -PARALLAX_RAISE, 1.0);
}

// Where `parallax_uv` met the height map: its UVs, its depth as a share of
// `maps.parallax.x` and the fade (in w), and the surface's UV gradients,
// normal and mip level for `parallax_shadow`. A fade of 0 marks no hit.
var<private> parallax_hit: vec4<f32>;
var<private> parallax_grad_u: vec3<f32>;
var<private> parallax_grad_v: vec3<f32>;
var<private> parallax_normal: vec3<f32>;
var<private> parallax_mip: f32;
// How much the hit lies on a steep wall of the height map (0 to 1), whose
// colour is the rim's texels stretched down it.
var<private> parallax_wall: f32;

// Where the view ray, entering the surface at `uv`, meets the height map.
// The UVs' gradients along the surface turn the ray's slant into a shift
// of UVs, so the depth is in metres whatever the texture's scale.
fn parallax_uv(
    uv: vec2<f32>,
    world: vec3<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
) -> vec2<f32> {
    if (lights.enhanced & ENHANCED_BIT) == 0u || (params.flags & ON_TOP) != 0u {
        return uv;
    }
    let to_eye = view.world_position - world;
    let dist = length(to_eye);
    let face = cross(dp1, dp2);
    let face_len2 = dot(face, face);
    if face_len2 <= 1e-20 || dist <= 1e-4 {
        return uv;
    }
    let v = to_eye / dist;
    var n = face * inverseSqrt(face_len2);
    n = select(n, -n, dot(n, v) < 0.0);
    let ndotv = dot(n, v);
    let fade = (1.0 - smoothstep(maps.parallax.z, maps.parallax.w, dist))
        * smoothstep(PARALLAX_GRAZE_LOW, PARALLAX_GRAZE_HIGH, ndotv);
    if fade <= 0.001 {
        return uv;
    }
    let dp2perp = cross(n, dp2);
    let dp1perp = cross(dp1, n);
    let det = dot(dp1, dp2perp);
    if abs(det) <= 1e-20 {
        return uv;
    }
    let grad_u = (dp2perp * duv1.x + dp1perp * duv2.x) / det;
    let grad_v = (dp2perp * duv1.y + dp1perp * duv2.y) / det;
    let dims = vec2<f32>(textureDimensions(height_texture));
    // Explicit mip level from UV gradients (minor axis clamped within 2 mips of
    // major axis), avoiding 16x anisotropic fetches on every step of the height
    // and shadow marches while keeping grazing floors and walls sharp.
    let dx = duv1 * dims;
    let dy = duv2 * dims;
    let d2_max = max(dot(dx, dx), dot(dy, dy));
    let d2_min = min(dot(dx, dx), dot(dy, dy));
    let mip = max(0.5 * log2(max(max(d2_min, d2_max * 0.0625), 1e-12)), 0.0);
    let shift = -(maps.parallax.x * fade / ndotv) * vec2<f32>(dot(grad_u, v), dot(grad_v, v));
    parallax_grad_u = grad_u;
    parallax_grad_v = grad_v;
    parallax_normal = n;
    parallax_mip = mip;
@if(HAS_PACKED_HEIGHT) {
    var min_d = maps.height_bounds.x;
    var max_d = maps.height_bounds.y;
    // Conservative local [min, max] depth bracket from the 3x3 dilated extrema
    // mip pyramid (`height_aux_texture.ba`): skips empty air above recesses and
    // collapses flat plates to a single fetch without ever missing a hit.
    let half_d = 0.5 * (max_d - min_d);
    let mid_uv = uv + shift * (min_d + half_d);
    let aux_dims = vec2<f32>(textureDimensions(height_aux_texture));
    let rad_aux = abs(shift * aux_dims) * half_d;
    let mip_aux = ceil(log2(max(2.0 * max(rad_aux.x, rad_aux.y), 1.0)));
    let aux_ba = textureSampleLevel(height_aux_texture, base_sampler, mid_uv, mip_aux).ba;
    let local_min_d = height_to_depth(aux_ba.x);
    let local_max_d = height_to_depth(aux_ba.y);
    min_d = clamp(local_min_d, min_d, max_d);
    max_d = clamp(local_max_d, min_d, max_d);
} @else {
    let min_d = -PARALLAX_RAISE;
    let max_d = 1.0;
}
    let span = max(max_d - min_d, 0.0);
    let crossed = length(shift * dims) * span * exp2(-mip);
    if crossed < 0.25 {
        let hit = parallax_depth_level(uv + shift * min_d, mip);
        parallax_hit = vec4<f32>(uv + shift * hit, hit, fade);
        return parallax_hit.xy;
    }
    var ray = min_d;
    var gap = parallax_depth_level(uv + shift * ray, mip) - ray;
    if gap <= 0.0 {
        parallax_hit = vec4<f32>(uv + shift * ray, ray, fade);
        return parallax_hit.xy;
    }
    let count = u32(clamp(
        ceil(crossed / PARALLAX_TEXELS_PER_STEP),
        4.0,
        PARALLAX_DEEP_STEPS,
    ));
    let layer = span / f32(count);
    for (var i = 0u; i < count; i = i + 1u) {
        let next_ray = ray + layer;
        let next_gap = parallax_depth_level(uv + shift * next_ray, mip) - next_ray;
        if next_gap <= 0.0 {
            var above = ray;
            var above_gap = gap;
            var below = next_ray;
            var below_gap = next_gap;
            for (var k = 0u; k < PARALLAX_REFINE; k = k + 1u) {
                let mid = above + (below - above) * above_gap / max(above_gap - below_gap, 1e-5);
                let mid_gap = parallax_depth_level(uv + shift * mid, mip) - mid;
                if mid_gap > 0.0 {
                    above = mid;
                    above_gap = mid_gap;
                } else {
                    below = mid;
                    below_gap = mid_gap;
                }
            }
            let hit = above + (below - above) * above_gap / max(above_gap - below_gap, 1e-5);
            parallax_hit = vec4<f32>(uv + shift * hit, hit, fade);
            if max_d * maps.parallax.x <= PARALLAX_WALL_DEEP {
                return parallax_hit.xy;
            }
            parallax_wall = parallax_steepness(parallax_hit.xy, grad_u, grad_v, dims) * fade;
            if parallax_wall <= 0.001 {
                return parallax_hit.xy;
            }
            // A wall hit reads every texture where the ray reaches the
            // bottom of the range, which moves with each pixel, instead of
            // the rim's few texels stretched down the wall. In a recess
            // shallower than the range, that point lies past the far wall on
            // the plate beyond, so there the wall reads the recess just short
            // of its foot instead.
            let far = uv + shift;
            let toward = shift * dims;
            let back = toward * inverseSqrt(max(dot(toward, toward), 1e-8)) / dims;
            let foot = parallax_hit.xy - back * PARALLAX_WALL_FOOT_TEXELS;
            let past = smoothstep(0.0, 0.1, hit - parallax_depth_level(far, PARALLAX_WALL_MIP));
            return mix(parallax_hit.xy, mix(far, foot, past), parallax_wall);
        }
        ray = next_ray;
        gap = next_gap;
    }
    parallax_hit = vec4<f32>(uv + shift * max_d, max_d, fade);
    return parallax_hit.xy;
}

// How much `uv` lies on a wall of the height map, from 0 to 1: a slope
// steeper than PARALLAX_WALL_LOW to PARALLAX_WALL_HIGH (metres of drop per
// metre along the surface) on the map's mip PARALLAX_WALL_MIP, where the map
// averaged over PARALLAX_WALL_AREA_MIP lies deeper than PARALLAX_WALL_DEEP.
// A seam or a greeble is too narrow to sink that average, so it stays
// plate. Both read mips, which change smoothly as `uv` slides along an edge.
fn parallax_steepness(uv: vec2<f32>, grad_u: vec3<f32>, grad_v: vec3<f32>, dims: vec2<f32>) -> f32 {
    let area = parallax_depth_level(uv, PARALLAX_WALL_AREA_MIP) * maps.parallax.x;
    if area <= PARALLAX_WALL_DEEP {
        return 0.0;
    }
    let step = exp2(PARALLAX_WALL_MIP) / dims;
    let east = parallax_depth_level(uv + vec2<f32>(step.x, 0.0), PARALLAX_WALL_MIP);
    let west = parallax_depth_level(uv - vec2<f32>(step.x, 0.0), PARALLAX_WALL_MIP);
    let north = parallax_depth_level(uv + vec2<f32>(0.0, step.y), PARALLAX_WALL_MIP);
    let south = parallax_depth_level(uv - vec2<f32>(0.0, step.y), PARALLAX_WALL_MIP);
    let metres = 2.0 * step / max(vec2<f32>(length(grad_u), length(grad_v)), vec2<f32>(1e-6));
    let slope = length(vec2<f32>(east - west, north - south) * maps.parallax.x / metres);
    return smoothstep(PARALLAX_WALL_LOW, PARALLAX_WALL_HIGH, slope)
        * smoothstep(PARALLAX_WALL_DEEP, PARALLAX_WALL_DEEP + 0.02, area);
}

fn parallax_depth_level(uv: vec2<f32>, level: f32) -> f32 {
    let h = textureSampleLevel(height_texture, base_sampler, uv, level).r;
    return height_to_depth(h);
}

// The mip level of a texture of `dims` texels at the hit, blurred over
// PARALLAX_WALL_BLUR more mips. It is chosen from `parallax_uv`'s own level
// and not from the screen's derivatives, so a wall may read it in a branch
// that only some pixels of a 2x2 quad take.
fn parallax_wall_level(dims: vec2<u32>) -> f32 {
    let scale = log2(f32(max(dims.x, 1u)) / f32(max(textureDimensions(height_texture).x, 1u)));
    return max(parallax_mip + scale + view.mip_bias + PARALLAX_WALL_BLUR, 0.0);
}

// The colour of a wall hit: the texture blurred over PARALLAX_WALL_BLUR
// mips, so the rim's texels do not streak, and darker the deeper it lies.
fn parallax_wall_colour(colour: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let blurred = textureSampleLevel(base_texture, base_sampler, uv, parallax_wall_level(textureDimensions(base_texture))).rgb;
    let lit = mix(PARALLAX_WALL_TOP, PARALLAX_WALL_FLOOR, clamp(parallax_hit.z, 0.0, 1.0));
    return mix(colour, blurred * lit, parallax_wall);
}

// How much of the light from `light` reaches the point `parallax_uv` found,
// past the raised parts of the height map between it and the light: 1 in
// the open, darker where an edge stands over the ray, softer the farther
// the edge is.
fn parallax_shadow(light: vec3<f32>) -> f32 {
    return parallax_shadow_from(light, maps.parallax.y, PARALLAX_SHADOW_GRAZE_LOW, PARALLAX_SHADOW_GRAZE_HIGH, 0.0);
}

// `parallax_shadow` with its own strength, and the light's cosines to the
// surface between which the shadow fades in. A lamp just above a wall
// lights it at a slant, where its shadows are longest, so the lamps'
// shadows fade in at a lower slant than the main light's. The march's
// slant stops at PARALLAX_LAMP_RISE, so it never crosses the texture
// farther than a light at that slant would. Its darkness is figured at a
// slant of at least `soft_rise`.
// Whether any raised part of the height map can possibly shadow `parallax_hit`.
fn parallax_can_shadow() -> bool {
    if parallax_hit.w <= 0.001 || parallax_wall >= 0.999 {
        return false;
    }
@if(HAS_PACKED_HEIGHT) {
    let bias = PARALLAX_SHADOW_BIAS / maps.parallax.x;
    let layer = (parallax_hit.z + PARALLAX_RAISE) / PARALLAX_SHADOW_STEPS;
    let global_stop = parallax_hit.z - (maps.height_bounds.x + bias);
    if global_stop < layer {
        return false;
    }
    // Conservative omnidirectional local check from `height_aux_texture.b`
    // before scanning the fitted lights grid: skips flat plates on deep maps
    // (such as the Ebon Hawk hull) whose global max lies elsewhere.
    let per_metre = vec2<f32>(length(parallax_grad_u), length(parallax_grad_v));
    let aux_dims = vec2<f32>(textureDimensions(height_aux_texture));
    let max_shift_m = (maps.parallax.x * parallax_hit.w / PARALLAX_LAMP_RISE) * global_stop;
    let rad_aux = per_metre * aux_dims * max_shift_m;
    let mip_aux = ceil(log2(max(2.0 * max(rad_aux.x, rad_aux.y), 1.0)));
    let local_max_h = textureSampleLevel(height_aux_texture, base_sampler, parallax_hit.xy, mip_aux).b;
    let local_min_d = max(
        maps.height_bounds.x,
        height_to_depth(local_max_h),
    );
    if parallax_hit.z - (local_min_d + bias) < layer {
        return false;
    }
}
    return true;
}

fn parallax_shadow_from(light: vec3<f32>, power: f32, graze_low: f32, graze_high: f32, soft_rise: f32) -> f32 {
    let fade = parallax_hit.w;
    let ndotl = dot(parallax_normal, light);
    let strength = power * fade * (1.0 - parallax_wall)
        * smoothstep(graze_low, graze_high, ndotl);
    if strength <= 0.001 {
        return 1.0;
    }
    let rise = max(ndotl, PARALLAX_LAMP_RISE);
    let bias = PARALLAX_SHADOW_BIAS / maps.parallax.x;
    let near = PARALLAX_SHADOW_NEAR / maps.parallax.x;
    let reach = parallax_hit.z + PARALLAX_RAISE;
    let layer = reach / PARALLAX_SHADOW_STEPS;
    var stop_up = reach;
    let shift = (maps.parallax.x * fade / rise)
        * vec2<f32>(dot(parallax_grad_u, light), dot(parallax_grad_v, light));
@if(HAS_PACKED_HEIGHT) {
    let global_stop = parallax_hit.z - (maps.height_bounds.x + bias);
    if global_stop < layer {
        return 1.0;
    }
    stop_up = min(stop_up, global_stop);
    let aux_dims = vec2<f32>(textureDimensions(height_aux_texture));
    let half_span = shift * (0.5 * stop_up);
    let rad_aux = abs(half_span * aux_dims);
    let mip_aux = ceil(log2(max(2.0 * max(rad_aux.x, rad_aux.y), 1.0)));
    let local_max_h = textureSampleLevel(height_aux_texture, base_sampler, parallax_hit.xy + half_span, mip_aux).b;
    let local_min_d = max(
        maps.height_bounds.x,
        height_to_depth(local_max_h),
    );
    let local_stop = parallax_hit.z - (local_min_d + bias);
    if local_stop < layer {
        return 1.0;
    }
    stop_up = min(stop_up, local_stop);
}
    let shadow_mip = parallax_mip + log2(PARALLAX_SHADOW_WALL_BLUR) * parallax_wall;
    let soft = PARALLAX_SHADOW_SOFT * max(rise, soft_rise);
    let full = 1.0 / soft;
    var blocked = 0.0;
    for (var i = 1.0; i <= PARALLAX_SHADOW_STEPS; i = i + 1.0) {
        let up = layer * i;
        if up > stop_up {
            break;
        }
        let over = parallax_hit.z - up - parallax_depth_level(parallax_hit.xy + shift * up, shadow_mip);
        blocked = max(blocked, (over - bias) / max(up, near));
        if blocked >= full {
            return 1.0 - strength;
        }
    }
    let lit = 1.0 - clamp(blocked * soft, 0.0, 1.0);
    return mix(1.0, lit, strength);
}

// The lamps' shadows: the slant at which they start and are whole, and
// the least slant of their march (`parallax_shadow_from`). At most
// PARALLAX_LAMP_CAST of the lamps that give the most march; the others
// lose as much as those lose on average.
const PARALLAX_LAMP_GRAZE_LOW: f32 = 0.0;
const PARALLAX_LAMP_GRAZE_HIGH: f32 = 0.03;
const PARALLAX_LAMP_RISE: f32 = 0.12;
// A lamp's shadow darkens as a light at this slant's would, however low
// the lamp: the march's slant would make a slanting lamp's shadow faint.
const PARALLAX_LAMP_SOFT_RISE: f32 = 0.5;
const PARALLAX_LAMP_CAST: u32 = 4u;

// The share of the area's light fittings' direct light that reaches the
// point `parallax_uv` found past the height map's raised parts, from 0 to
// 1, in x; and in y 1 when any fitting reaches the point, else 0.
fn parallax_lamp_share(position: vec3<f32>, normal: vec3<f32>, room: u32) -> vec2<f32> {
@if(FITTED_LIGHTS) {
    let head = fitted[0];
    if head.x == 0u || parallax_hit.w <= 0.001 {
        return vec2<f32>(1.0, 0.0);
    }
    let frame = bitcast<vec4<f32>>(fitted[1]);
    let cell = floor((position.xz - frame.xy) * frame.z);
    if cell.x < 0.0 || cell.y < 0.0 || cell.x >= f32(head.x) || cell.y >= f32(head.y) {
        return vec2<f32>(1.0, 0.0);
    }
    let listed = fitted_word(FITTED_CELLS + u32(cell.y) * head.x + u32(cell.x));
    let count = listed & 0xfffu;
    let first = head.z + 2u * (listed >> 12u);
    var linked = vec4<u32>(0xffffffffu);
    if room < VIS_ROOMS {
        linked = fitted[2u + room];
    }
    var ways: array<vec3<f32>, 4>;
    var gives: array<f32, 4>;
    var sum = 0.0;
    for (var i = 0u; i < count; i++) {
        let place = bitcast<vec4<f32>>(fitted[first + 2u * i]);
        let away = place.xyz - position;
        if dot(away, away) >= place.w * place.w {
            continue;
        }
        let rest = fitted[first + 2u * i + 1u];
        let own = rest.w >> 24u;
        if own < VIS_ROOMS && (linked[own / 32u] & (1u << (own % 32u))) == 0u {
            continue;
        }
        let radius = bitcast<f32>(rest.y);
        if radius >= SUN_RADIUS {
            continue;
        }
        let way = unpack4x8snorm(rest.z);
        let half = place.w - radius;
        let to_light = away + way.xyz * clamp(-dot(away, way.xyz), -half, half);
        let square = dot(to_light, to_light);
        let edge = square / max(radius * radius, 1e-8);
        if edge >= 1.0 {
            continue;
        }
        let toward = to_light * inverseSqrt(max(square, 1e-8));
        let facing = max(0.0, dot(normal, toward));
        if facing <= 0.0 {
            continue;
        }
        var cone = 1.0;
        if way.w > 0.0 {
            let out = -dot(unpack4x8snorm(rest.w).xyz, toward);
            cone = 0.33 + 0.67 * smoothstep(way.w - 0.5, way.w + 0.1, out);
        }
        let window = 1.0 - edge * edge;
        let falloff = window * window / (1.0 + edge / (FIGHT_CORE * FIGHT_CORE));
        let colour = vec3<f32>(vec3<u32>(rest.x, rest.x >> 10u, rest.x >> 20u) & vec3<u32>(1023u));
        let weight = dot(colour, LUMA) * falloff * facing * cone;
        sum = sum + weight;
        var weakest = 0u;
        for (var k = 1u; k < PARALLAX_LAMP_CAST; k++) {
            if gives[k] < gives[weakest] {
                weakest = k;
            }
        }
        if weight > gives[weakest] {
            gives[weakest] = weight;
            ways[weakest] = toward;
        }
    }
    if sum <= 1e-4 {
        return vec2<f32>(1.0, 0.0);
    }
    var traced = 0.0;
    var kept = 0.0;
    for (var k = 0u; k < PARALLAX_LAMP_CAST; k++) {
        if gives[k] <= 0.0 {
            continue;
        }
        kept = kept + gives[k] * parallax_shadow_from(ways[k], maps.height_light.y, PARALLAX_LAMP_GRAZE_LOW, PARALLAX_LAMP_GRAZE_HIGH, PARALLAX_LAMP_SOFT_RISE);
        traced = traced + gives[k];
    }
    return vec2<f32>(saturate(kept / max(traced, 1e-6)), 1.0);
} @else {
    return vec2<f32>(1.0, 0.0);
}
}

// The occlusion's march: this many ways around the point, this many
// steps along each, out to `maps.height_light.z` metres.
const PARALLAX_AO_WAYS: u32 = 8u;
const PARALLAX_AO_STEPS: u32 = 4u;
// A rise lower than this share of the map's relief (`maps.glow.y`),
// and at least PARALLAX_AO_GRAIN_LEAST metres, closes nothing, so that the
// grain of a flat plate does not darken it.
const PARALLAX_AO_GRAIN: f32 = 0.2;
const PARALLAX_AO_GRAIN_LEAST: f32 = 0.001;
// The share of the reach the highlights' occlusion looks out to.
const PARALLAX_AO_NEAR: f32 = 0.25;

// How much of the sky above the point `parallax_uv` found the height map
// leaves open, from 0 to 1: 1 on an open plate, less at the foot of a
// raised edge, in a corner and at the floor of a recess. Along each way
// the steepest rise of the map within the reach closes part of the sky,
// and a rise counts less the farther it stands. In x over the whole reach,
// which darkens a recess's whole floor; in y over its nearest
// PARALLAX_AO_NEAR, which darkens only the foot of the edges and the
// corners, for the highlights and reflections.
fn parallax_occlusion() -> vec2<f32> {
    let fade = parallax_hit.w;
    let power = maps.height_light.x * fade;
    if power <= 0.001 {
        return vec2<f32>(1.0);
    }
@if(HAS_PACKED_HEIGHT) {
    let aux_mip = max(parallax_mip - maps.height_bounds.z, 0.0);
    let baked = textureSampleLevel(height_aux_texture, base_sampler, parallax_hit.xy, aux_mip).rg;
    return mix(vec2<f32>(1.0), baked, power);
} @else {
    let reach = maps.height_light.z;
    let depth = maps.parallax.x;
    // UVs per metre along u and v.
    let per_metre = vec2<f32>(length(parallax_grad_u), length(parallax_grad_v));
    let dims = vec2<f32>(textureDimensions(height_texture));
    let here = parallax_hit.z;
    let grain = max(maps.glow.y * PARALLAX_AO_GRAIN, PARALLAX_AO_GRAIN_LEAST);
    var open = 0.0;
    var open_near = 0.0;
    for (var w = 0u; w < PARALLAX_AO_WAYS; w++) {
        let angle = (f32(w) + 0.5) * (6.2831853 / f32(PARALLAX_AO_WAYS));
        let dir = vec2<f32>(cos(angle), sin(angle)) * per_metre;
        var closed = 0.0;
        var closed_near = 0.0;
        for (var k = 1u; k <= PARALLAX_AO_STEPS; k++) {
            let t = f32(k) / f32(PARALLAX_AO_STEPS);
            let dist = reach * t * t;
            let gap = reach * 2.0 * t / f32(PARALLAX_AO_STEPS);
            let texels = max(length(dir * dims) * gap, 1.0);
            let level = max(log2(texels) - 1.0, 0.0);
            let there = parallax_depth_level(parallax_hit.xy + dir * dist, level);
            let rise = (here - there) * depth - grain;
            if rise > 0.0 {
                let slope = rise / dist;
                let sine = slope * inverseSqrt(1.0 + slope * slope);
                closed = max(closed, sine * (1.0 - t * t * 0.5));
                if t * t <= PARALLAX_AO_NEAR {
                    closed_near = max(closed_near, sine);
                }
            }
        }
        open = open + (1.0 - closed);
        open_near = open_near + (1.0 - closed_near);
    }
    let sky = open / f32(PARALLAX_AO_WAYS);
    let sky_near = open_near / f32(PARALLAX_AO_WAYS);
    return mix(vec2<f32>(1.0), vec2<f32>(sky * sky * sky, sky_near * sky_near * sky_near), power);
}
}
}

fn compute_shading_normal(
    geom_n: vec3<f32>,
    uv: vec2<f32>,
    bump_texel: vec4<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
) -> vec3<f32> {
    if (params.flags & (HAS_BUMPMAP | HAS_NORMAL_MAP)) == 0u {
        return geom_n;
    }
    // WGSL `dpdy` increases downward, so `(dp1 x dp2) . geom_n < 0` on front faces;
    // reverse both cross products so `tangent` and `bitangent` follow `+u` and `+v`.
    let dp2perp = cross(geom_n, dp2);
    let dp1perp = cross(dp1, geom_n);
    let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
    let bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
    let max_len2 = max(dot(tangent, tangent), dot(bitangent, bitangent));
    if max_len2 <= 1e-12 {
        return geom_n;
    }
    let inv_max = inverseSqrt(max_len2);
    var perturbed = geom_n;
    if (params.flags & HAS_NORMAL_MAP) != 0u {
        let tn = bump_texel.xyz * 2.0 - vec3<f32>(1.0);
        let xy = tn.xy * params.glow.y;
        let nz = max(tn.z, 0.05);
        perturbed = safe_normalize((tangent * xy.x + bitangent * xy.y) * inv_max + geom_n * nz, geom_n);
    } else {
        let dims = max(textureDimensions(bump_normal_texture, 0), vec2<u32>(1u));
        let tex_size = vec2<f32>(dims);
        let dx = duv1 * tex_size;
        let dy = duv2 * tex_size;
        let fp2 = max(dot(dx, dx), dot(dy, dy));
        if fp2 >= 12.25 {
            return geom_n;
        }
        let footprint = sqrt(fp2);
        let mip_fade = 1.0 - smoothstep(1.2, 3.5, footprint);
        if mip_fade <= 0.001 {
            return geom_n;
        }
        let step_uv = 1.0 / tex_size;
        let lod = max(0.0, 0.5 * log2(max(fp2, 1e-6)));
        let hx_p = textureSampleLevel(bump_normal_texture, base_sampler, uv + vec2<f32>(step_uv.x, 0.0), lod).r;
        let hx_n = textureSampleLevel(bump_normal_texture, base_sampler, uv - vec2<f32>(step_uv.x, 0.0), lod).r;
        let hy_p = textureSampleLevel(bump_normal_texture, base_sampler, uv + vec2<f32>(0.0, step_uv.y), lod).r;
        let hy_n = textureSampleLevel(bump_normal_texture, base_sampler, uv - vec2<f32>(0.0, step_uv.y), lod).r;
        let hu = clamp((hx_p - hx_n) * 0.5, -0.35, 0.35);
        let hv = clamp((hy_p - hy_n) * 0.5, -0.35, 0.35);
        let strength = params.glow.y * BUMP_STRENGTH * mip_fade;
        perturbed = safe_normalize(geom_n - strength * (hu * tangent + hv * bitangent) * inv_max, geom_n);
    }
    if dot(perturbed, geom_n) < 0.15 {
        return safe_normalize(mix(geom_n, perturbed, 0.5), geom_n);
    }
    return perturbed;
}

// At most this many fitted lights cast shadows at one fragment: the ones
// that give it the most.
const FITTED_CAST: u32 = 4u;
// At `Shadows = Low`, trace at most two fitted lights per fragment while keeping
// the real capsule occlusion loops.
const FITTED_CAST_LOW: u32 = 2u;
// A fitted light's source is this wide across its half (metres).
const FITTED_SOURCE: f32 = 0.16;
// The traced lights' shadows count for at most this many times their own
// light, in the place of the lights not traced.
const FITTED_REST: f32 = 2.0;
// Under a shadow a baked room keeps this share of its light: the light
// bounced about the room, which no character blocks.
const FITTED_BOUNCE: f32 = 0.3;
// Under a fitted light, and under the room's light in the fitted lights'
// trials, a placeable's source is at least this wide across its half
// (radians). Its shadow is then soft away from its foot. A cart's
// shadow lay on the floor as a black block with a sharp edge, and the
// owner said of it on 18 November 2026: "this has a square shadow".
const FITTED_BOX_SOURCE: f32 = 0.25;

@if(RAY_QUERIES) {
// Whether a candidate ray hit against `scene_rays` stops a fitted light's
// ray from reaching `position`. When `block_rooms` is true (hybrid characters
// and dynamic objects), walls/rooms and other closed doors also block rays.
fn ray_blocks_fitted(number: u32, position: vec3<f32>, direction: vec3<f32>, distance: f32, near: Near, block_rooms: bool) -> f32 {
    if (number & RAY_ROOM) != 0u {
        return select(0.0, 1.0, block_rooms);
    }
    let model = number & RAY_MODEL;
    if (number & RAY_PROP) == 0u {
        let slot = (number >> 10u) & 63u;
        var casters = near.at;
        for (var k = 0u; k < near_count(near); k++) {
            if casters[k] != slot {
                continue;
            }
            let caster = caster_at(slot);
            let gap = max(length(caster.sphere.xyz - position) - caster.sphere.w, 0.0);
            let reach = caster_reach(caster);
            return 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
        }
        return 0.0;
    }
    if near.owner != NO_OWNER && model == (near.owner & RAY_MODEL) {
        return 0.0;
    }
    if (number & RAY_DOOR) != 0u {
        return select(0.0, 1.0, block_rooms);
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(placeables[k]);
        if (near_box.z & RAY_MODEL) != model {
            continue;
        }
        let b = box_at(near_box.x);
        if (b.tiles.z & BOX_CASTS) == 0u || inside_box(position, b)
            || box_distance(position + direction * distance, b) <= 0.0 {
            continue;
        }
        let gap = max(length(b.centre.xyz - position) - b.centre.w, 0.0);
        return 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
    }
    return 0.0;
}
}

@if(FITTED_LIGHTS) {
// How much of a fitted light along `direction`, `distance` away and `source`
// radians across its half, reaches `position` past the characters, placeables,
// and (when `block_rooms`) room walls/doors via `scene_rays`.
fn fitted_visibility(position: vec3<f32>, surface_normal: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, near: Near, block_rooms: bool) -> f32 {
@if(RAY_QUERIES) {
    // Declared here, not in the loop: naga's Metal output fails on a ray
    // query declared in a nested block.
    var query: ray_query;
    if shadows.rays != 0u {
        let tan_s = tan(source);
        let cone_hits = near_cone_hits(position, direction, distance, tan_s, near, 0u);
        if !block_rooms && cone_hits == 0u {
            return 1.0;
        }
        let noise = ray_noise();
        let side = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(direction.x) > 0.9));
        let across = normalize(cross(direction, side));
        let up = cross(across, direction);
        let origin = select(position, position + surface_normal * 0.04, block_rooms);
        let trimmed = select(distance, max(distance - 0.25, 0.0), block_rooms);
        if block_rooms && trimmed * 1.05 <= RAY_START {
            return 1.0;
        }
        let room_doors_only = block_rooms && cone_hits == 0u;
        let opaque_room_doors = room_doors_only && near.owner == NO_OWNER;
        let mask = select(0u, RAY_CHARS, (cone_hits & 1u) != 0u)
            | select(0u, RAY_PROPS, (cone_hits & 2u) != 0u)
            | select(0u, RAY_ROOM_DOORS, block_rooms);
        var vis_sum = 0.0;
        for (var s = 0u; s < 2u; s++) {
            let r = select(vec2<f32>(noise.x, noise.y), vec2<f32>(1.0 - noise.x, fract(noise.y + 0.5)), s == 1u);
            let turn = 6.2831853 * r.y;
            let offset = (across * cos(turn) + up * sin(turn)) * (sqrt(r.x) * tan_s);
            let way = direction + offset;
            let length_of_way = max(length(way), 1e-6);
            let toward = way / length_of_way;
            let reach = min(trimmed * length_of_way, RAY_REACH);
            if block_rooms && reach <= RAY_START {
                vis_sum = vis_sum + 1.0;
                continue;
            }
            if opaque_room_doors {
                rayQueryInitialize(&query, scene_rays, RayDesc(RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT, RAY_ROOM_DOORS, RAY_START, reach, origin, toward));
                _ = rayQueryProceed(&query);
                let hit = rayQueryGetCommittedIntersection(&query);
                vis_sum = vis_sum + select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
                continue;
            }
            var soft_block = 0.0;
            rayQueryInitialize(&query, scene_rays, RayDesc(RAY_FLAG_FORCE_NO_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, RAY_START, reach, origin, toward));
            while rayQueryProceed(&query) {
                let hit = rayQueryGetCandidateIntersection(&query);
                let block = ray_blocks_fitted(ray_number(hit.instance_custom_data, hit.geometry_index), position, direction, distance, near, block_rooms);
                if block >= 0.99 {
                    soft_block = 1.0;
                    rayQueryConfirmIntersection(&query);
                } else {
                    soft_block = max(soft_block, block);
                }
            }
            let hit = rayQueryGetCommittedIntersection(&query);
            vis_sum = vis_sum + select(1.0 - soft_block, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
        }
        return vis_sum * 0.5;
    }
}
    let cos_s = cos(source);
    let sin_s = sin(source);
    var casters = near.at;
    var kept = 1.0;
    for (var k = 0u; k < near_count(near); k++) {
        let caster = caster_at(casters[k]);
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = caster.sphere.w + max(ahead, 0.0) * source;
        if ahead <= -caster.sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        var lit = 1.0;
        let first = caster.lights.y;
        let end = capsules_end(first, caster.lights.z);
        for (var j = first; j < end; j++) {
            lit *= 1.0 - capsule_occlusion(position, direction, distance, source, cos_s, sin_s, capsule_at(j));
            if lit <= 0.002 {
                break;
            }
        }
        if lit < 0.999 {
            let gap = max(length(centre) - caster.sphere.w, 0.0);
            let reach = caster_reach(caster);
            let ease = 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
            kept *= 1.0 - (1.0 - lit) * ease;
            if kept <= 0.002 {
                return 0.0;
            }
        }
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let b = box_at(near_box_at(placeables[k]).x);
        if (b.tiles.z & BOX_CASTS) == 0u {
            continue;
        }
        let centre = b.centre.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = b.centre.w + max(ahead, 0.0) * source;
        if ahead <= -b.centre.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        // A box does not shadow a light inside it (`cone_visibility`).
        if inside_box(position, b) || box_distance(position + direction * distance, b) <= 0.0 {
            continue;
        }
        let gap = max(length(centre) - b.centre.w, 0.0);
        let ease = 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
        kept *= 1.0 - box_occlusion(position, direction, distance, max(source, FITTED_BOX_SOURCE), b) * ease;
        if kept <= 0.002 {
            return 0.0;
        }
    }
    return kept;
}

// What the area's light fittings give the surface at `position` of room
// `room`. When `block_rooms` is true on HW RT, room walls & doors also shadow
// fitted lights (`RAY_WALLS`).
fn fitted_lights(
    position: vec3<f32>,
    normal: vec3<f32>,
    spec_normal: vec3<f32>,
    surface_normal: vec3<f32>,
    has_normal: bool,
    room: u32,
    near: Near,
    shadow_sunlit: f32,
    spec_sunlit: f32,
    wrap: f32,
    block_rooms: bool,
    do_spec: bool,
    scale_spec_by_vis: bool,
    view_dir: vec3<f32>,
    roughness: f32,
    f0: vec3<f32>,
) -> Fitted {
    let none = Fitted(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    let head = fitted[0];
    if head.x == 0u {
        return none;
    }
    let frame = bitcast<vec4<f32>>(fitted[1]);
    let cell = floor((position.xz - frame.xy) * frame.z);
    if cell.x < 0.0 || cell.y < 0.0 || cell.x >= f32(head.x) || cell.y >= f32(head.y) {
        return none;
    }
    let listed = fitted_word(FITTED_CELLS + u32(cell.y) * head.x + u32(cell.x));
    let count = listed & 0xfffu;
    if count == 0u {
        return none;
    }
    var trace_rooms = false;
@if(RAY_QUERIES) {
    trace_rooms = block_rooms && shadows.rays != 0u;
}
    let casts = near.count != 0u || near.boxes != 0u || trace_rooms;
    let cast_limit = select(FITTED_CAST, FITTED_CAST_LOW, shadows.low != 0u);
    // The lights that give the most: the way to each with how far it is,
    // and what it gives with how much that weighs.
    var ways: array<vec4<f32>, 4>;
    var gives: array<vec4<f32>, 4>;
    let first = head.z + 2u * (listed >> 12u);
    // The rooms whose lights reach this one. A mesh in no room takes all.
    var linked = vec4<u32>(0xffffffffu);
    if room < VIS_ROOMS {
        linked = fitted[2u + room];
    }
    var sum = vec3<f32>(0.0);
    var spec_sum = vec3<f32>(0.0);
    for (var i = 0u; i < count; i++) {
        let place = bitcast<vec4<f32>>(fitted[first + 2u * i]);
        let away = place.xyz - position;
        if dot(away, away) >= place.w * place.w {
            continue;
        }
        let rest = fitted[first + 2u * i + 1u];
        let own = rest.w >> 24u;
        if own < VIS_ROOMS && (linked[own / 32u] & (1u << (own % 32u))) == 0u {
            continue;
        }
        let radius = bitcast<f32>(rest.y);
        // The light's nearest point: on a strip, the nearest of its line.
        let way = unpack4x8snorm(rest.z);
        let half = place.w - radius;
        let to_light = away + way.xyz * clamp(-dot(away, way.xyz), -half, half);
        let square = dot(to_light, to_light);
        let edge = square / max(radius * radius, 1e-8);
        if edge >= 1.0 {
            continue;
        }
        let toward = to_light * inverseSqrt(max(square, 1e-8));
        var facing = 1.0;
        if has_normal {
            let lambert = max(0.0, dot(normal, toward));
            facing = wrap + (1.0 - wrap) * lambert * micro_shadow(lambert);
        }
        // A fitting's light shines mostly out of its fitting. What is
        // beside or behind it keeps a third, so the panel a lamp sits in
        // does not go black.
        var cone = 1.0;
        if way.w > 0.0 {
            let out = -dot(unpack4x8snorm(rest.w).xyz, toward);
            cone = 0.33 + 0.67 * smoothstep(way.w - 0.5, way.w + 0.1, out);
        }
        // `fight_falloff`, from the squares.
        let window = 1.0 - edge * edge;
        let falloff = window * window / (1.0 + edge / (FIGHT_CORE * FIGHT_CORE));
        let colour = vec3<f32>(vec3<u32>(rest.x, rest.x >> 10u, rest.x >> 20u) & vec3<u32>(1023u));
        let sun_mask = select(1.0, shadow_sunlit, radius >= SUN_RADIUS);
        let given = colour * (falloff * facing * cone * sun_mask);
        sum = sum + given;
        if do_spec && has_normal {
            let spec_sun_mask = select(1.0, spec_sunlit, radius >= SUN_RADIUS);
            spec_sum = spec_sum + colour * (falloff * cone * spec_sun_mask) * ggx_spec(spec_normal, view_dir, toward, roughness, f0);
        }
        if casts {
            // It takes the place of the weakest of the lights kept.
            var weakest = 0u;
            for (var k = 1u; k < cast_limit; k++) {
                if gives[k].w < gives[weakest].w {
                    weakest = k;
                }
            }
            let weight = dot(given, LUMA);
            if weight > gives[weakest].w {
                gives[weakest] = vec4<f32>(given, weight);
                ways[weakest] = vec4<f32>(toward, sqrt(square));
            }
        }
    }
    var lit = sum;
    if casts {
        var taken = vec3<f32>(0.0);
        var traced = 0.0;
        for (var k = 0u; k < cast_limit; k++) {
            if gives[k].w <= 0.0 {
                continue;
            }
            let source = max(atan(FITTED_SOURCE / max(ways[k].w, 1e-3)), LEAST_SOURCE);
            let kept = fitted_visibility(position, surface_normal, ways[k].xyz, ways[k].w, source, near, block_rooms);
            taken = taken + gives[k].xyz * (1.0 - kept);
            traced = traced + gives[k].w;
        }
        // The lights not traced lose part of what the traced ones lose, so
        // a room of many lamps still shows a shadow.
        let more = min(FITTED_REST, dot(sum, LUMA) / max(traced, 1e-4));
        lit = sum - taken * more;
    }
    let scale = FITTED_COLOUR_MOST / 1023.0;
    let vis_ratio = select(1.0, saturate(dot(lit, LUMA) / max(dot(sum, LUMA), 1e-4)), casts && scale_spec_by_vis);
    return Fitted(max(lit, vec3<f32>(0.0)) * scale, sum * scale, max(spec_sum, vec3<f32>(0.0)) * (scale * vis_ratio));
}
}

// The room a mesh instance is part of. The mesh's `MeshTag` is the room's
// index plus 1 (`scene::room_tag`). A mesh with no tag is in no room, and
// every fight's light reaches it.
fn mesh_room(instance_index: u32) -> u32 {
    let tag = get_tag(instance_index) & ~NEAR_CUT_TAG;
    return select(VIS_ROOMS, tag - 1u, tag != 0u && (tag & OWNER_TAG) == 0u);
}

// Whether a fight's light reaches the surfaces of room `room`. It reaches
// only the rooms linked with its own (`GpuLight::unseen`), so it stops at
// a wall.
fn reaches_room(light: GpuLight, room: u32) -> bool {
    if room >= VIS_ROOMS {
        return true;
    }
    return (light.unseen[room / 32u] & (1u << (room % 32u))) == 0u;
}

// Whether a fight's light reaches a room's surfaces in room `room`. Under
// Ultra each surface traces a ray toward the light, and the walls stop it
// there (`ray_visibility`). Step 1's rooms linked by VIS are then not used.
// Every other setting keeps them (`reaches_room`).
fn fight_reaches(light: GpuLight, room: u32) -> bool {
@if(RAY_QUERIES) {
    if shadows.rays != 0u {
        return true;
    }
}
    return reaches_room(light, room);
}

// At most this many combat lights trace shadows at a single pixel. Any weaker
// combat lights beyond the brightest six still contribute unshadowed so
// heavy firefights keep a bounded shadow-ray budget.
const MAX_COMBAT_SHADOW_LIGHTS: u32 = 6u;

// Fused diffuse and specular combat lighting evaluated with one visibility
// query per light.
struct CombatResult {
    lit: vec3<f32>,
    spec: vec3<f32>,
}

// Selects up to `MAX_COMBAT_SHADOW_LIGHTS` highest-contribution combat lights
// from `mask` at `position`. When `mask` already has at most six bits set, it
// returns `mask` directly with no extra pass.
fn combat_shadow_mask(
    mask: u32,
    position: vec3<f32>,
    room: u32,
    is_room: bool,
    static_only: bool,
) -> u32 {
    if countOneBits(mask) <= MAX_COMBAT_SHADOW_LIGHTS {
        return mask;
    }
    var top_idx = array<u32, 6>(0u, 0u, 0u, 0u, 0u, 0u);
    var top_score = array<f32, 6>(0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    var count = 0u;
    var rem = mask;
    while rem != 0u {
        let i = countTrailingZeros(rem);
        rem = rem & (rem - 1u);
        let light = light_at(i);
        if is_room && !fight_reaches(light, room) {
            continue;
        }
        if static_only && light.kind.y != LIGHT_DYNAMIC_TYPE_ALL {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = fight_point(light, position) - position;
        let dist2 = dot(to_light, to_light);
        if dist2 >= radius * radius {
            continue;
        }
        let score = max3(light.color_multiplier.rgb) * light.color_multiplier.w * fight_falloff(sqrt(dist2), radius);
        if score <= FAINT {
            continue;
        }
        if count < MAX_COMBAT_SHADOW_LIGHTS {
            top_idx[count] = i;
            top_score[count] = score;
            count = count + 1u;
        } else {
            var min_k = 0u;
            var min_s = top_score[0];
            for (var k = 1u; k < MAX_COMBAT_SHADOW_LIGHTS; k++) {
                if top_score[k] < min_s {
                    min_s = top_score[k];
                    min_k = k;
                }
            }
            if score > min_s {
                top_idx[min_k] = i;
                top_score[min_k] = score;
            }
        }
    }
    var chosen = 0u;
    for (var k = 0u; k < count; k++) {
        chosen = chosen | (1u << top_idx[k]);
    }
    return chosen;
}

// Evaluates combat diffuse and specular highlights together in one pass over
// the active combat lights, sharing one shadow visibility query per light and
// lifting shadow rays along `geom_normal`.
fn combat_lights_fused(
    position: vec3<f32>,
    diff_normal: vec3<f32>,
    geom_normal: vec3<f32>,
    shade_normal: vec3<f32>,
    has_normal: bool,
    view_dir: vec3<f32>,
    pbr_on: bool,
    roughness: f32,
    f0: vec3<f32>,
    legacy_shiny: f32,
    want_spec: bool,
    room: u32,
    is_room: bool,
    static_only: bool,
    near: Near,
    frag_xy: vec2<f32>,
) -> CombatResult {
    var mask = 0u;
@if(TILED_LIGHTS) {
    mask = tile_combat_mask(frag_xy);
} @else {
    let cc = combat_light_count();
    for (var i = 0u; i < cc; i++) {
        if light_at(i).kind.z == LIGHT_COMBAT {
            mask = mask | (1u << i);
        }
    }
}
    if mask == 0u {
        return CombatResult(vec3<f32>(0.0), vec3<f32>(0.0));
    }
    let surface_normal = select(vec3<f32>(0.0), geom_normal, has_normal);
    let spec_n = select(geom_normal, shade_normal, pbr_on);
    let mirrored = select(vec3<f32>(0.0, 1.0, 0.0), reflect(-view_dir, spec_n), want_spec);
    let shadow_mask = combat_shadow_mask(mask, position, room, is_room, static_only);
    var lit_sum = vec3<f32>(0.0);
    var spec_sum = vec3<f32>(0.0);
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        if is_room && !fight_reaches(light, room) {
            continue;
        }
        if static_only && light.kind.y != LIGHT_DYNAMIC_TYPE_ALL {
            continue;
        }
        let lit_raw = fight_light(light, position, diff_normal, has_normal);
        let has_diff = max3(lit_raw) > FAINT;
        var spec_add = vec3<f32>(0.0);
        var has_spec = false;
        if want_spec {
            let radius = light.position_radius.w;
            let to_hl = highlight_point(light, position, mirrored) - position;
            let dist2 = dot(to_hl, to_hl);
            if dist2 < radius * radius {
                if pbr_on {
                    if dot(shade_normal, to_hl) > 0.0 {
                        let inv_d = inverseSqrt(max(dist2, 1e-8));
                        let dist = dist2 * inv_d;
                        let spec = ggx_spec(shade_normal, view_dir, to_hl * inv_d, roughness, f0);
                        let strength = light.color_multiplier.w * fight_falloff(dist, radius);
                        if max3(spec) * strength > FAINT {
                            spec_add = decode(light.color_multiplier.rgb) * spec * (strength * 2.2);
                            has_spec = true;
                        }
                    }
                } else {
                    let dist = sqrt(dist2);
                    let halfway = safe_normalize(to_hl / max(dist, 1e-4) + view_dir, geom_normal);
                    let shine = pow(max(dot(geom_normal, halfway), 0.0), HIGHLIGHT_POWER);
                    let strength = light.color_multiplier.w * fight_falloff(dist, radius) * shine;
                    if strength > FAINT {
                        spec_add = decode(light.color_multiplier.rgb) * (strength * HIGHLIGHT_GAIN * legacy_shiny);
                        has_spec = true;
                    }
                }
            }
        }
        if !has_diff && !has_spec {
            continue;
        }
        var vis = 1.0;
@if(!TRANSPARENT_SURFACE) {
        if (shadow_mask & (1u << i)) != 0u {
            vis = light_visibility(i, light, position, surface_normal, near);
        }
}
        if has_diff {
            let colour = select(
                select(params.diffuse.rgb, params.ambient.rgb, light.kind.x != 0u),
                vec3<f32>(1.0),
                is_room,
            );
            lit_sum = lit_sum + lit_raw * colour * vis;
        }
        if has_spec {
            spec_sum = spec_sum + spec_add * vis;
        }
    }
    return CombatResult(lit_sum, spec_sum);
}

// What a fight's lights add to the surface at `position` of room `room`,
// past the shadows of the characters `near` it. Under Ultra the walls,
// pillars and closed doors stop them too.
fn combat_lights(position: vec3<f32>, raw_normal: vec3<f32>, room: u32, near: Near, frag_xy: vec2<f32>) -> vec3<f32> {
@if(TILED_LIGHTS) {
    var mask = tile_combat_mask(frag_xy);
    if mask == 0u {
        return vec3<f32>(0.0);
    }
    let has_normal = dot(raw_normal, raw_normal) > 1e-8;
    let normal = normalize(select(vec3<f32>(0.0, 0.0, 1.0), raw_normal, has_normal));
    let surface_normal = select(vec3<f32>(0.0), normal, has_normal);
    var sum = vec3<f32>(0.0);
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        if !fight_reaches(light, room) {
            continue;
        }
        let lit = fight_light(light, position, normal, has_normal);
        if max3(lit) > FAINT {
            sum = sum + lit * light_visibility(i, light, position, surface_normal, near);
        }
    }
    return sum;
} @else {
    let cc = combat_light_count();
    if cc == 0u {
        return vec3<f32>(0.0);
    }
    let has_normal = dot(raw_normal, raw_normal) > 1e-8;
    let normal = normalize(select(vec3<f32>(0.0, 0.0, 1.0), raw_normal, has_normal));
    let surface_normal = select(vec3<f32>(0.0), normal, has_normal);
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < cc; i++) {
        let light = light_at(i);
        if light.kind.z != LIGHT_COMBAT || !fight_reaches(light, room) {
            continue;
        }
        // A light too faint here to show is not traced.
        let lit = fight_light(light, position, normal, has_normal);
        if max3(lit) > FAINT {
            sum = sum + lit * light_visibility(i, light, position, surface_normal, near);
        }
    }
    return sum;
}
}

// The point of a fight's light that a shiny surface at `position` mirrors
// toward the eye. `mirrored` is the eye's line of sight mirrored about the
// surface. A bolt lights from a line, and the point is where that line
// passes nearest the mirrored line of sight. So a bolt's highlight is a
// streak along the way it flies. Any other light is a point.
fn highlight_point(light: GpuLight, position: vec3<f32>, mirrored: vec3<f32>) -> vec3<f32> {
    let at = light.position_radius.xyz;
    let half = light.way.w;
    if half <= 0.0 {
        return at;
    }
    let way = light.way.xyz;
    let to_middle = at - position;
    let together = dot(mirrored, way);
    let apart = 1.0 - together * together;
    var along = 0.0;
    if apart > 1e-4 {
        along = (together * dot(mirrored, to_middle) - dot(way, to_middle)) / apart;
    }
    return at + way * clamp(along, -half, half);
}

// GGX microfacet highlights a fight's lights leave on a surface at `position`
// using `shade_normal` and `geom_normal` for shadow ray lifting.
fn fight_highlights_pbr(
    position: vec3<f32>,
    shade_normal: vec3<f32>,
    geom_normal: vec3<f32>,
    view_dir: vec3<f32>,
    roughness: f32,
    f0: vec3<f32>,
    room: u32,
    near: Near,
    frag_xy: vec2<f32>,
) -> vec3<f32> {
@if(TILED_LIGHTS) {
    var mask = tile_combat_mask(frag_xy);
    if mask == 0u {
        return vec3<f32>(0.0);
    }
    let mirrored = reflect(-view_dir, shade_normal);
    var sum = vec3<f32>(0.0);
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        if !fight_reaches(light, room) {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = highlight_point(light, position, mirrored) - position;
        let dist2 = dot(to_light, to_light);
        if dist2 >= radius * radius || dot(shade_normal, to_light) <= 0.0 {
            continue;
        }
        let inv_d = inverseSqrt(max(dist2, 1e-8));
        let distance = dist2 * inv_d;
        let spec = ggx_spec(shade_normal, view_dir, to_light * inv_d, roughness, f0);
        let strength = light.color_multiplier.w * fight_falloff(distance, radius);
        if max3(spec) * strength > FAINT {
            sum = sum + decode(light.color_multiplier.rgb) * spec * (strength * light_visibility(i, light, position, geom_normal, near));
        }
    }
    return sum * 2.2;
} @else {
    let cc = combat_light_count();
    if cc == 0u {
        return vec3<f32>(0.0);
    }
    let mirrored = reflect(-view_dir, shade_normal);
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < cc; i++) {
        let light = light_at(i);
        if light.kind.z != LIGHT_COMBAT || !fight_reaches(light, room) {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = highlight_point(light, position, mirrored) - position;
        let dist2 = dot(to_light, to_light);
        if dist2 >= radius * radius || dot(shade_normal, to_light) <= 0.0 {
            continue;
        }
        let inv_d = inverseSqrt(max(dist2, 1e-8));
        let distance = dist2 * inv_d;
        let spec = ggx_spec(shade_normal, view_dir, to_light * inv_d, roughness, f0);
        let strength = light.color_multiplier.w * fight_falloff(distance, radius);
        if max3(spec) * strength > FAINT {
            sum = sum + decode(light.color_multiplier.rgb) * spec * (strength * light_visibility(i, light, position, geom_normal, near));
        }
    }
    return sum * 2.2;
}
}

// The highlights a fight's lights leave on a shiny surface at `position`
// of room `room`, as linear light. A surface without normals has none.
fn fight_highlights(position: vec3<f32>, raw_normal: vec3<f32>, room: u32, near: Near, frag_xy: vec2<f32>) -> vec3<f32> {
@if(TILED_LIGHTS) {
    var mask = tile_combat_mask(frag_xy);
    if mask == 0u || dot(raw_normal, raw_normal) <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let normal = normalize(raw_normal);
    let to_eye = safe_normalize(view.world_position - position, vec3<f32>(0.0, 0.0, 1.0));
    let mirrored = reflect(-to_eye, normal);
    var sum = vec3<f32>(0.0);
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        if !fight_reaches(light, room) {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = highlight_point(light, position, mirrored) - position;
        let distance = length(to_light);
        if distance >= radius {
            continue;
        }
        let halfway = safe_normalize(to_light / max(distance, 1e-4) + to_eye, normal);
        let shine = pow(max(dot(normal, halfway), 0.0), HIGHLIGHT_POWER);
        let strength = light.color_multiplier.w * fight_falloff(distance, radius) * shine;
        if strength > FAINT {
            sum = sum + decode(light.color_multiplier.rgb) * (strength * light_visibility(i, light, position, normal, near));
        }
    }
    return sum * HIGHLIGHT_GAIN;
} @else {
    let cc = combat_light_count();
    if cc == 0u || dot(raw_normal, raw_normal) <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let normal = normalize(raw_normal);
    let to_eye = safe_normalize(view.world_position - position, vec3<f32>(0.0, 0.0, 1.0));
    let mirrored = reflect(-to_eye, normal);
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < cc; i++) {
        let light = light_at(i);
        if light.kind.z != LIGHT_COMBAT || !fight_reaches(light, room) {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = highlight_point(light, position, mirrored) - position;
        let distance = length(to_light);
        if distance >= radius {
            continue;
        }
        let halfway = safe_normalize(to_light / max(distance, 1e-4) + to_eye, normal);
        let shine = pow(max(dot(normal, halfway), 0.0), HIGHLIGHT_POWER);
        let strength = light.color_multiplier.w * fight_falloff(distance, radius) * shine;
        if strength > FAINT {
            sum = sum + decode(light.color_multiplier.rgb) * (strength * light_visibility(i, light, position, normal, near));
        }
    }
    return sum * HIGHLIGHT_GAIN;
}
}

// The light `lighting` with a fight's light `added` on it. The fight's
// light fills what is left below full through a soft shoulder. Each
// channel becomes 1 − (1 − l)·e^(−a/(1 − l)). The middle of a pool keeps
// rising toward full and never goes flat, as it did under a clamp.
fn add_fight_light(lighting: vec3<f32>, added: vec3<f32>) -> vec3<f32> {
    let room = max(vec3<f32>(1.0) - lighting, vec3<f32>(1e-4));
    return vec3<f32>(1.0) - room * exp(-max(added, vec3<f32>(0.0)) / room);
}

// Water's colour and alpha (`WATER`): the env map reflected about the
// surface as the bump map's heights turn it, at full light. The bump's
// slopes are taken along the directions in which the texture's U and V grow
// on the surface.
fn water_shine(in: VertexOutput, uv: vec2<f32>) -> vec4<f32> {
    let step = 1.0 / vec2<f32>(textureDimensions(base_texture, 0));
    let height = textureSampleLevel(base_texture, base_sampler, uv, 0.0).r;
    let along_u = textureSampleLevel(base_texture, base_sampler, uv + vec2<f32>(step.x, 0.0), 0.0).r - height;
    let along_v = textureSampleLevel(base_texture, base_sampler, uv + vec2<f32>(0.0, step.y), 0.0).r - height;
    let normal = normalize(in.world_normal);
    let dp1 = dpdx(in.world_position.xyz);
    let dp2 = dpdy(in.world_position.xyz);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let dp2perp = cross(dp2, normal);
    let dp1perp = cross(normal, dp1);
    let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
    let bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
    let scale = inverseSqrt(max(max(dot(tangent, tangent), dot(bitangent, bitangent)), 1e-20));
    let bumped = normalize(normal - WATER_BUMP * (along_u * tangent + along_v * bitangent) * scale);
    let incident = normalize(in.world_position.xyz - view.world_position);
    let mirrored = reflect(incident, bumped);
    // Bevy's world (y up) back to the game's (z up), as the env map below.
    let lookup = vec3<f32>(mirrored.x, -mirrored.z, mirrored.y);
    return textureSampleLevel(envmap_texture, envmap_sampler, lookup, 0.0);
}

// Interleaved gradient noise for temporally jittered screen-space raymarching.
fn ign_noise(pixel_xy: vec2<f32>, phase: f32) -> f32 {
    let shifted = pixel_xy + vec2<f32>(phase * 5.588238, phase * 5.588238);
    return fract(52.9829189 * fract(dot(shifted, vec2<f32>(0.06711056, 0.00583715))));
}

// Fast 6-step temporally jittered screen-space contact shadow raymarch using
// linear clip-space stepping (single matmul outside the loop).
/// The share of a plant's shadow a surface takes: none where its texture
/// glows.
fn tex_glow_share(self_lit: vec3<f32>) -> f32 {
    return 1.0 - smoothstep(0.05, 0.5, max3(self_lit));
}

fn screen_contact_shadow(
    world_pos: vec3<f32>,
    surf_normal: vec3<f32>,
    light_dir: vec3<f32>,
    pixel_xy: vec2<f32>,
) -> f32 {
@if(DEPTH_PREPASS) {
    let cam_vec = view.world_position - world_pos;
    let cam_dist_sq = dot(cam_vec, cam_vec);
    if cam_dist_sq > 484.0 || dot(surf_normal, light_dir) <= 0.05 {
        return 1.0;
    }
    let cam_dist = sqrt(cam_dist_sq);
    let dist_fade = 1.0 - smoothstep(12.0, 22.0, cam_dist);
    let origin = world_pos + surf_normal * (0.015 + cam_dist * 0.0012);
    let max_len = clamp(0.32 + cam_dist * 0.012, 0.32, 0.65);
@if(SS_OPT) {
    // The march takes 6 steps up to about 12 metres, 4 up to about 16 and 3
    // beyond. The shadow fades out from 12 metres, so the fewer steps fall
    // where it is already fading. Each switch is spread over 4 metres by a
    // second noise, so no band shows where the count changes.
    let step_lod = cam_dist + (ign_noise(pixel_xy, 3.0) - 0.5) * 4.0;
    let base_steps: u32 = select(select(6u, 4u, step_lod > 12.0), 3u, step_lod > 16.0);
    let cs_steps: u32 = select(base_steps, 3u, shadows.low != 0u);
} @else {
    let cs_steps: u32 = select(6u, 3u, shadows.low != 0u);
}
    let step_len = max_len / f32(cs_steps);
    let jitter = ign_noise(pixel_xy, 0.0);
    let min_thick = 0.012 + cam_dist * 0.0015;
    let max_thick = 0.14 + cam_dist * 0.012;
    let vp_origin = view.main_pass_viewport.xy;
    let vp_size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
    let tex_max = vec2<i32>(textureDimensions(depth_prepass_texture)) - vec2<i32>(1);
    let vp_min_i = clamp(vec2<i32>(vp_origin), vec2<i32>(0), tex_max);
    let vp_max_i = clamp(vec2<i32>(vp_origin + vp_size) - vec2<i32>(1), vp_min_i, tex_max);
    let clip_origin = view.clip_from_world * vec4<f32>(origin, 1.0);
    let clip_dir = view.clip_from_world * vec4<f32>(light_dir, 0.0);
    var occluded = 0.0;
@if(SS_OPT) {
    let is_persp = view.clip_from_view[3][3] < 0.5;
    let inv_max_len = 1.0 / max_len;
    let clip_step = clip_dir * step_len;
    var march_t = (0.35 + 0.65 * jitter) * step_len;
    var clip_pos = clip_origin + clip_dir * march_t;
    for (var i = 0u; i < cs_steps; i++) {
        if clip_pos.w <= 1e-4 {
            break;
        }
        let inv_w = 1.0 / clip_pos.w;
        let ndc_xy = clip_pos.xy * inv_w;
        if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
            break;
        }
        let frame_uv = vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5);
        let tap = clamp(vec2<i32>(vp_origin + frame_uv * vp_size), vp_min_i, vp_max_i);
        let occ_depth = textureLoad(depth_prepass_texture, tap, 0i);
        let ray_depth = clip_pos.z * inv_w;
        if occ_depth > 1e-6 && !(is_persp && occ_depth <= ray_depth) {
            let delta = view_distance(ray_depth) - view_distance(occ_depth);
            if delta > min_thick && delta < max_thick {
                let edge_fade = smoothstep(0.0, 0.08, min(frame_uv.x, 1.0 - frame_uv.x))
                    * smoothstep(0.0, 0.08, min(frame_uv.y, 1.0 - frame_uv.y));
                let weight = (1.0 - march_t * inv_max_len) * (1.0 - smoothstep(min_thick, max_thick, delta)) * edge_fade;
                occluded = max(occluded, weight);
                if occluded > 0.85 || occluded >= 1.0 - (march_t + step_len) * inv_max_len {
                    break;
                }
            }
        }
        march_t += step_len;
        clip_pos += clip_step;
    }
} @else {
    for (var i = 0u; i < cs_steps; i++) {
        let march_t = (f32(i) + 0.35 + 0.65 * jitter) * step_len;
        let clip_pos = clip_origin + clip_dir * march_t;
        if clip_pos.w <= 1e-4 {
            break;
        }
        let ndc_xy = clip_pos.xy / clip_pos.w;
        if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
            break;
        }
        let frame_uv = vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5);
        let tap = clamp(vec2<i32>(vp_origin + frame_uv * vp_size), vp_min_i, vp_max_i);
        let occ_depth = textureLoad(depth_prepass_texture, tap, 0i);
        if occ_depth <= 1e-6 {
            continue;
        }
        let ray_dist = view_distance(clip_pos.z / clip_pos.w);
        let occ_dist = view_distance(occ_depth);
        let delta = ray_dist - occ_dist;
        if delta > min_thick && delta < max_thick {
            let edge_fade = smoothstep(0.0, 0.08, min(frame_uv.x, 1.0 - frame_uv.x))
                * smoothstep(0.0, 0.08, min(frame_uv.y, 1.0 - frame_uv.y));
            let weight = (1.0 - march_t / max_len) * (1.0 - smoothstep(min_thick, max_thick, delta)) * edge_fade;
            occluded = max(occluded, weight);
            if occluded > 0.85 {
                break;
            }
        }
    }
}
    return 1.0 - occluded * 0.36 * dist_fade;
} @else {
    return 1.0;
}
}

@if(WATER_SURFACE) {
struct WaterSample {
    slope: vec2<f32>,
    height: f32,
    crest: f32,
    wind: f32,
}

const CASCADE1_CS: vec2<f32> = vec2<f32>(0.9703779, 0.2415921);
const CASCADE2_CS: vec2<f32> = vec2<f32>(-0.2927307, 0.9561950);
const CASCADE3_CS: vec2<f32> = vec2<f32>(-0.7549257, -0.6558103);

fn sample_water_cascade(
    world_xz: vec2<f32>,
    tile_m: f32,
    cs: vec2<f32>,
    drift: vec2<f32>,
    t: f32,
    lod: f32,
) -> vec4<f32> {
    let ca = cs.x;
    let sa = cs.y;
    let rot_pos = vec2<f32>(
        world_xz.x * ca - world_xz.y * sa,
        world_xz.x * sa + world_xz.y * ca,
    );
    let uv = rot_pos / tile_m + drift * t;
    let s = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, uv, lod);
    let local_slope = s.rg * 2.0 - vec2<f32>(1.0);
    // Rotate slope gradient back into world XZ.
    let world_slope = vec2<f32>(
        local_slope.x * ca + local_slope.y * sa,
        -local_slope.x * sa + local_slope.y * ca,
    );
    return vec4<f32>(world_slope, s.b, s.a);
}

// Non-repeating 3-cascade Phillips ocean spectrum + macro wind-gust variation patches.
fn sample_water_spectrum(
    world_xz: vec2<f32>,
    t: f32,
    cam_dist: f32,
    is_opaque_water: bool,
) -> WaterSample {
    let coord = select(world_xz * 1.85, world_xz, is_opaque_water);

    // Macro wind-gust / calm-slick patches (~88 m & ~173 m non-harmonic scales).
    let w1 = textureSampleLevel(
        water_spectrum_texture,
        water_spectrum_sampler,
        coord / 88.0 + vec2<f32>(0.004, 0.002) * t,
        3.0,
    );
    let w2 = textureSampleLevel(
        water_spectrum_texture,
        water_spectrum_sampler,
        coord / 173.0 + vec2<f32>(-0.002, 0.003) * t,
        3.5,
    );
    let wind_raw = clamp(0.5 * (w1.b + w2.b), 0.0, 1.0);
    let wind_patch = mix(0.38, 1.38, smoothstep(0.18, 0.82, wind_raw));

    // Cascade 1: Macro swells (~32 m tile, 14 deg, calm speed)
    let lod1 = clamp(log2(max(cam_dist / 38.0, 1.0)), 0.0, 5.5);
    let c1 = sample_water_cascade(coord, 32.0, CASCADE1_CS, vec2<f32>(0.022, 0.011), t, lod1);

    // Cascade 2: Mid-scale wind chop (~12.7 m tile, 107 deg)
    let lod2 = clamp(log2(max(cam_dist / 16.0, 1.0)), 0.0, 6.0);
    let c2 = sample_water_cascade(coord, 12.7, CASCADE2_CS, vec2<f32>(0.032, -0.015), t, lod2);

    // Cascade 3: Fine sparkle ripples (~4.1 m tile, 221 deg, skipped at distance)
    let fine_fade = 1.0 - smoothstep(18.0, 140.0, cam_dist);
    var c3 = vec4<f32>(0.0, 0.0, 0.5, 0.25);
    if fine_fade > 0.002 {
        let lod3 = clamp(log2(max(cam_dist / 5.5, 1.0)), 0.0, 6.5);
        c3 = sample_water_cascade(coord, 4.1, CASCADE3_CS, vec2<f32>(-0.044, 0.019), t, lod3);
    }

    let slope = c1.xy * (0.24 * mix(0.65, 1.15, wind_raw))
        + c2.xy * (0.26 * wind_patch)
        + c3.xy * (0.19 * wind_patch * fine_fade);
    let height = clamp(c1.z * 0.50 + c2.z * 0.34 + c3.z * 0.16, 0.0, 1.0);
    let crest = clamp(c1.w * 0.45 + c2.w * 0.40 + c3.w * 0.15, 0.0, 1.0);
    return WaterSample(slope, height, crest, wind_patch);
}

// Bevy binds the transmission texture only for a camera with
// `ScreenSpaceTransmission` (`VIEW_TRANSMISSION_TEXTURE`). On a camera without
// it, modern water is drawn without refraction, as where there is no depth
// prepass.
@if(MODERN_WATER && VIEW_TRANSMISSION_TEXTURE) {
fn water_frame_uv(pixel_xy: vec2<f32>) -> vec2<f32> {
    return (pixel_xy - view.main_pass_viewport.xy) / max(view.main_pass_viewport.zw, vec2<f32>(1.0));
}

fn water_screen_at(at: vec2<f32>) -> vec4<f32> {
    let corner = view.main_pass_viewport.xy;
    let size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
    let texel = clamp(corner + at * size, corner + 0.5, corner + size - 0.5);
    let whole = max(vec2<f32>(textureDimensions(view_transmission_texture)), vec2<f32>(1.0));
    return textureSampleLevel(view_transmission_texture, view_transmission_sampler, texel / whole, 0.0);
}
}

// Multi-scale cellular Voronoi seafoam (`WATER_FOAM`), physically advected along `advect_dir`.
fn sample_cellular_foam(
    world_xz: vec2<f32>,
    advect_dir: vec2<f32>,
    flow_speed: f32,
    t: f32,
    cam_dist: f32,
) -> vec3<f32> {
    let lod1 = clamp(log2(max(cam_dist / 8.0, 1.0)), 0.0, 4.5);
    let lod2 = clamp(log2(max(cam_dist / 4.5, 1.0)), 0.0, 5.0);
    let adv1 = advect_dir * (t * flow_speed);
    let uv1 = (world_xz - adv1) / 3.1;
    let rot_xz = vec2<f32>(
        world_xz.x * 0.78 - world_xz.y * 0.62,
        world_xz.x * 0.62 + world_xz.y * 0.78,
    );
    let rot_adv = vec2<f32>(
        adv1.x * 0.78 - adv1.y * 0.62,
        adv1.x * 0.62 + adv1.y * 0.78,
    );
    let uv2 = (rot_xz - rot_adv * 0.72) / 1.35;
    let s1 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, uv1, lod1);
    let s2 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, uv2, lod2);
    let fine = clamp(s1.r * 0.55 + s2.r * 0.45, 0.0, 1.0);
    let med = clamp(s1.g * 0.60 + s2.g * 0.40, 0.0, 1.0);
    let clump = clamp(s1.b * 0.65 + s2.a * 0.35, 0.0, 1.0);
    return vec3<f32>(fine, med, clump);
}

// Dual-scrolled shallow underwater caustic filaments.
fn water_caustics(world_xz: vec2<f32>, t: f32) -> f32 {
    let c1 = textureSampleLevel(
        water_spectrum_texture,
        water_spectrum_sampler,
        world_xz / 2.9 + vec2<f32>(0.028, 0.017) * t,
        0.5,
    );
    let rot_xz = vec2<f32>(
        world_xz.x * 0.83 + world_xz.y * 0.55,
        -world_xz.x * 0.55 + world_xz.y * 0.83,
    );
    let c2 = textureSampleLevel(
        water_spectrum_texture,
        water_spectrum_sampler,
        rot_xz / 1.85 + vec2<f32>(-0.022, 0.026) * t,
        0.5,
    );
    let ridge1 = clamp(1.0 - abs(c1.b * 2.0 - 1.0), 0.0, 1.0);
    let ridge1_sq = ridge1 * ridge1;
    let ridge2 = clamp(1.0 - abs(c2.a * 2.0 - 1.0), 0.0, 1.0);
    let ridge2_sq = ridge2 * ridge2;
    return clamp(ridge1_sq * ridge1_sq * 0.72 + ridge2_sq * ridge2_sq * sqrt(ridge2) * 0.68, 0.0, 1.35);
}

struct WaterSdfSample {
    shore_dist: f32,
    cliff_dist: f32,
    shore_dir: vec2<f32>,
    cliff_away: vec2<f32>,
    water_y: f32,
    valid: bool,
}

// Samples the area's baked 2D world-space shoreline & cliff SDF (`WATER_SDF`).
fn sample_water_sdf(world_xz: vec2<f32>) -> WaterSdfSample {
    let max_shore = water_sdf_params.info.z;
    let land_range = water_sdf_params.info.w;
    let max_cliff = water_sdf_params.extra.x;
    if water_sdf_params.info.y < 0.5 {
        return WaterSdfSample(max_shore, max_cliff, vec2<f32>(0.0, 1.0), vec2<f32>(0.0, 1.0), 0.0, false);
    }
    let uv = (world_xz - water_sdf_params.bounds.xy) * water_sdf_params.bounds.zw;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return WaterSdfSample(max_shore, max_cliff, vec2<f32>(0.0, 1.0), vec2<f32>(0.0, 1.0), water_sdf_params.info.x, true);
    }
    let texel = textureSampleLevel(water_sdf_texture, water_sdf_sampler, uv, 0.0);
    let shore_dist = texel.r * (max_shore + land_range) - land_range;
    let cliff_dist = texel.g * max_cliff;
    let raw_dir = texel.ba * 2.0 - vec2<f32>(1.0);
    let dlen2 = dot(raw_dir, raw_dir);
    let shore_dir = select(vec2<f32>(0.0, 1.0), raw_dir * inverseSqrt(dlen2), dlen2 > 1e-5);

    var cliff_away = -shore_dir;
    if cliff_dist < 5.2 {
        let step_uv = 1.0 / max(vec2<f32>(textureDimensions(water_sdf_texture, 0)), vec2<f32>(1.0));
        let gx = textureSampleLevel(water_sdf_texture, water_sdf_sampler, uv + vec2<f32>(step_uv.x, 0.0), 0.0).g - texel.g;
        let gz = textureSampleLevel(water_sdf_texture, water_sdf_sampler, uv + vec2<f32>(0.0, step_uv.y), 0.0).g - texel.g;
        let g = vec2<f32>(gx, gz);
        let gl2 = dot(g, g);
        if gl2 > 1e-8 {
            cliff_away = g * inverseSqrt(gl2);
        }
    }
    return WaterSdfSample(shore_dist, cliff_dist, shore_dir, cliff_away, water_sdf_params.info.x, true);
}

fn shore_coast_warp_m(world_xz: vec2<f32>, t: f32) -> f32 {
    let w1 = textureSampleLevel(
        water_spectrum_texture,
        water_spectrum_sampler,
        world_xz / 32.0 + vec2<f32>(0.0025, -0.0015) * t,
        2.5,
    ).b;
    let w2 = textureSampleLevel(
        water_spectrum_texture,
        water_spectrum_sampler,
        world_xz / 14.0 + vec2<f32>(-0.0035, 0.0025) * t,
        1.5,
    ).a;
    return (w1 * 0.65 + w2 * 0.35 - 0.5) * 2.8;
}

struct WaterShade {
    rgb: vec3<f32>,
    alpha: f32,
    foam: f32,
    foam_col: vec3<f32>,
}

// Phase 5 Modern Water shader: supports translucent refractive pools/rivers (`WATER`),
// opaque ocean water with SDF rolling shoaling waves & cliff/hull impact foam (`OPAQUE_WATER`),
// and seamless shoreline swash (`SHORE_WATER`).
fn water_modern_core(
    in: VertexOutput,
    uv: vec2<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    linear_output: bool,
    base_rgb: vec3<f32>,
    is_opaque_water: bool,
    has_pre_sdf: bool,
    pre_sdf: WaterSdfSample,
    has_pre_warp: bool,
    pre_warp_m: f32,
) -> WaterShade {
    let raw_has_n = dot(in.world_normal, in.world_normal) > 1e-8;
    let geom_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(in.world_normal), raw_has_n);
    let is_shore_mat = (params.flags & SHORE_WATER) != 0u;
    let normal = select(geom_n, vec3<f32>(0.0, 1.0, 0.0), is_shore_mat);
    // Vertical falling-water sheets (e.g. Manaan fountain waterfall) need
    // downward aerated cascades instead of horizontal XZ wave stripes or sharp
    // cubemap mirror reflections.
    let waterfall_t = select(0.0, 1.0 - smoothstep(0.35, 0.65, abs(normal.y)), !is_opaque_water);

    var bump_offset = vec3<f32>(0.0);
    if !is_opaque_water || (params.flags & HAS_BUMPMAP) != 0u {
        let uv2 = vec2<f32>(uv.x * 0.8 - uv.y * 0.6, uv.x * 0.6 + uv.y * 0.8) * 1.65
            + vec2<f32>(-globals.time * 0.006, globals.time * 0.005);
        var h1_u = 0.0;
        var h1_v = 0.0;
        var h2_u = 0.0;
        var h2_v = 0.0;
        if !is_opaque_water {
            let tex_step = 1.0 / max(vec2<f32>(textureDimensions(base_texture, 0)), vec2<f32>(1.0));
            let h1 = textureSampleLevel(base_texture, base_sampler, uv, 0.0).r;
            h1_u = textureSampleLevel(base_texture, base_sampler, uv + vec2<f32>(tex_step.x, 0.0), 0.0).r - h1;
            h1_v = textureSampleLevel(base_texture, base_sampler, uv + vec2<f32>(0.0, tex_step.y), 0.0).r - h1;
            let h2 = textureSampleLevel(base_texture, base_sampler, uv2, 0.0).r;
            h2_u = textureSampleLevel(base_texture, base_sampler, uv2 + vec2<f32>(tex_step.x, 0.0), 0.0).r - h2;
            h2_v = textureSampleLevel(base_texture, base_sampler, uv2 + vec2<f32>(0.0, tex_step.y), 0.0).r - h2;
        } else {
            let tex_step = 1.0 / max(vec2<f32>(textureDimensions(bump_normal_texture, 0)), vec2<f32>(1.0));
            let uv_b = uv + vec2<f32>(globals.time * 0.005, -globals.time * 0.003);
            let h1 = textureSampleLevel(bump_normal_texture, base_sampler, uv_b, 0.0).r;
            h1_u = textureSampleLevel(bump_normal_texture, base_sampler, uv_b + vec2<f32>(tex_step.x, 0.0), 0.0).r - h1;
            h1_v = textureSampleLevel(bump_normal_texture, base_sampler, uv_b + vec2<f32>(0.0, tex_step.y), 0.0).r - h1;
            let h2 = textureSampleLevel(bump_normal_texture, base_sampler, uv2, 0.0).r;
            h2_u = textureSampleLevel(bump_normal_texture, base_sampler, uv2 + vec2<f32>(tex_step.x, 0.0), 0.0).r - h2;
            h2_v = textureSampleLevel(bump_normal_texture, base_sampler, uv2 + vec2<f32>(0.0, tex_step.y), 0.0).r - h2;
        }
        let dp2perp = cross(normal, dp2);
        let dp1perp = cross(dp1, normal);
        let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
        let bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
        let scale = inverseSqrt(max(max(dot(tangent, tangent), dot(bitangent, bitangent)), 1e-20));
        let along_u = h1_u * 0.65 + (h2_u * 0.8 + h2_v * 0.6) * 0.45;
        let along_v = h1_v * 0.65 + (-h2_u * 0.6 + h2_v * 0.8) * 0.45;
        bump_offset = WATER_BUMP * 0.85 * (along_u * tangent + along_v * bitangent) * scale;
    }

    let view_vec = view.world_position - in.world_position.xyz;
    let cam_dist = length(view_vec);
    let v_dir = view_vec / max(cam_dist, 1e-4);
    let ws = sample_water_spectrum(in.world_position.xz, globals.time, cam_dist, is_opaque_water);

    var shore_slope = vec2<f32>(0.0);
    var cliff_slope = vec2<f32>(0.0);
    var shallow_t = 0.0;
    var foam = 0.0;
    var foam_crest_lift = 0.0;
    var water_depth = 2.5;
    var shore_alpha = 1.0;

    if is_opaque_water {
        var sdf = pre_sdf;
        if !has_pre_sdf {
            sdf = sample_water_sdf(in.world_position.xz);
        }
        if sdf.valid && abs(in.world_position.y - sdf.water_y) < 2.2 {
            let near_shore = sdf.shore_dist < 17.5 && sdf.shore_dist > -2.5;
            let near_cliff = sdf.cliff_dist < 5.2;
            if near_shore || near_cliff {
                var warp_m = pre_warp_m;
                if !has_pre_warp {
                    warp_m = shore_coast_warp_m(in.world_position.xz, globals.time);
                }

                // 1. Shoaling 3D shore waves rolling steadily from the bay onto the beach (`~9.0 s` period).
                if near_shore {
                    let d_shoal = sdf.shore_dist + warp_m + 1.55 * sqrt(max(sdf.shore_dist + 0.5, 0.0));
                    let wave_u = fract(d_shoal * 0.135 + globals.time * 0.111);
                    let front_tilt = smoothstep(0.0, 0.16, wave_u) * (1.0 - smoothstep(0.16, 0.34, wave_u));
                    let back_tilt = smoothstep(0.28, 0.55, wave_u) * (1.0 - smoothstep(0.55, 0.96, wave_u));
                    let shoal_amp = (1.0 - smoothstep(2.4, 17.5, sdf.shore_dist)) * smoothstep(-1.8, 0.4, sdf.shore_dist);
                    shore_slope = sdf.shore_dir * ((front_tilt * 0.48 - back_tilt * 0.20) * shoal_amp);
                    foam_crest_lift = front_tilt * shoal_amp;

                    // Coherent breaking whitewater bore with physically advected cellular foam webbing.
                    if sdf.shore_dist < 6.5 {
                        let bore_env = smoothstep(0.07, 0.18, wave_u)
                            * (1.0 - smoothstep(0.20, 0.68, wave_u))
                            * (1.0 - smoothstep(1.5, 6.5, sdf.shore_dist))
                            * smoothstep(-1.8, -0.1, sdf.shore_dist);
                        if bore_env > 0.005 {
                            let cf = sample_cellular_foam(in.world_position.xz, sdf.shore_dir, 0.95, globals.time, cam_dist);
                            let bore_core = smoothstep(0.35, 0.82, bore_env)
                                * smoothstep(0.12, 0.52, cf.z + bore_env * 0.52);
                            let bore_lace = smoothstep(0.05, 0.50, bore_env)
                                * smoothstep(0.24, 0.68, cf.x * 0.64 + cf.y * 0.52) * 0.85;
                            foam = max(foam, max(bore_core, bore_lace));
                        }
                    }
                }

                // 2. Cliff, boulder, seawall, and crashed starship hull impact waves & waterline collar.
                if near_cliff {
                    let cliff_near = 1.0 - smoothstep(0.15, 4.8, sdf.cliff_dist);
                    let lap_phase = sdf.cliff_dist * 2.1 - globals.time * 0.92 + warp_m * 0.65;
                    cliff_slope = sdf.cliff_away * (cos(lap_phase) * 0.24 * cliff_near);

                    let cf_c = sample_cellular_foam(in.world_position.xz, sdf.cliff_away, 0.52, globals.time, cam_dist);
                    let collar = (1.0 - smoothstep(0.08, 1.15, sdf.cliff_dist))
                        * smoothstep(0.15, 0.54, cf_c.z + 0.36 * (1.0 - smoothstep(0.0, 0.55, sdf.cliff_dist)));
                    let c_u = fract(globals.time * 0.133 - sdf.cliff_dist * 0.24 + warp_m * 0.18);
                    let c_wave = smoothstep(0.0, 0.15, c_u) * (1.0 - smoothstep(0.18, 0.62, c_u));
                    let c_ring = c_wave * (1.0 - smoothstep(0.25, 4.2, sdf.cliff_dist))
                        * smoothstep(0.24, 0.66, cf_c.x * 0.62 + cf_c.y * 0.52) * 0.88;
                    foam = clamp(max(foam, max(collar * 0.96, c_ring)), 0.0, 0.96);
                }

                shallow_t = clamp(
                    max(1.0 - smoothstep(0.2, 7.8, sdf.shore_dist), 1.0 - smoothstep(0.25, 4.4, sdf.cliff_dist)),
                    0.0,
                    1.0,
                );
            }
        }
    }

    if !is_opaque_water && waterfall_t > 0.001 {
        let wf_coord = vec2<f32>(in.world_position.x + in.world_position.z, in.world_position.y) * 1.65;
        let cf_wf = sample_cellular_foam(wf_coord, vec2<f32>(0.0, -1.0), 1.85, globals.time, cam_dist);
        let streaks = clamp(cf_wf.x * 0.52 + cf_wf.y * 0.48 + cf_wf.z * 0.35, 0.0, 1.0);
        let wf_foam = waterfall_t * clamp(0.16 + smoothstep(0.28, 0.80, streaks) * 0.58, 0.0, 0.78);
        foam = max(foam, wf_foam);
    }

    let total_slope_xz = ws.slope * (1.0 - waterfall_t) + shore_slope + cliff_slope;
    let wave_slope = vec3<f32>(-total_slope_xz.x, 0.0, -total_slope_xz.y);
    let raw_water_n = normal - bump_offset + wave_slope;
    let w_normal = safe_normalize(mix(normal, safe_normalize(raw_water_n, normal), 0.96), normal);

    let ndotv = max(dot(w_normal, v_dir), 0.0);
    let oma = 1.0 - ndotv;
    let oma2 = oma * oma;
    let fresnel = 0.02 + 0.98 * (oma2 * oma2 * oma);

    let water_amb = clamp(
        dot(decode_22(params.world_ambient.rgb), LUMA) * 1.8 + select(0.24, 0.65, probe_list.sun_way.w > 0.5),
        0.22,
        1.15,
    );

    let mirrored = reflect(-v_dir, w_normal);
    var env_lin = vec3<f32>(0.0);
    var env_a = 1.0;
    if (params.flags & ENVMAP) != 0u {
        let lookup = vec3<f32>(mirrored.x, -mirrored.z, mirrored.y);
        let slope_mag = length(total_slope_xz);
        // Soften pre-baked room cubemap sampling on translucent pools/waterfalls
        // so static cubemap walls blend naturally with ripples rather than projecting
        // sharp mismatched architectural features; opaque ocean stays crisp.
        let env_lod = select(
            mix(1.4, 2.8, clamp(slope_mag * 2.0 + waterfall_t, 0.0, 1.0)),
            mix(0.0, 0.8, clamp(slope_mag * 1.2, 0.0, 1.0)),
            is_opaque_water,
        );
        let env_sample = textureSampleLevel(envmap_texture, envmap_sampler, lookup, env_lod);
        env_lin = decode_22(env_sample.rgb) * water_amb;
        env_a = clamp(env_sample.a, 0.35, 1.0);
    } else {
        // Synthesize a rich cerulean sky reflection gradient when an opaque sea mesh
        // (such as Lehon's lightmapped `LUN_sea01`) ships without an envmap texture.
        let fog_lin = decode_22(params.fog_color.rgb);
        let sky_lum = clamp(
            dot(fog_lin, LUMA) * 0.85 + dot(decode_22(params.world_ambient.rgb), LUMA) * 0.45,
            0.16,
            0.72,
        );
        let sky_horizon = mix(fog_lin * 0.88, vec3<f32>(0.48, 0.64, 0.82) * max(sky_lum, 0.32), 0.40);
        let sky_zenith = vec3<f32>(0.04, 0.14, 0.38) * (sky_lum * 1.45);
        let sky_t = pow(clamp(max(mirrored.y, 0.0), 0.0, 1.0), 0.55);
        env_lin = mix(sky_horizon, sky_zenith, sky_t);
    }

    var refr_body = vec3<f32>(0.0);
    var has_refraction = false;
    if !is_opaque_water {
@if(DEPTH_PREPASS) {
        let tex_max = vec2<i32>(textureDimensions(depth_prepass_texture)) - vec2<i32>(1);
        let tap = clamp(vec2<i32>(in.position.xy), vec2<i32>(0), tex_max);
        let bg_depth = textureLoad(depth_prepass_texture, tap, 0i);
        if bg_depth > 1e-6 {
            let surf_dist = view_distance(in.position.z);
            water_depth = max(view_distance(bg_depth) - surf_dist, 0.0);
            shore_alpha = mix(smoothstep(0.0, 0.16, water_depth), 1.0, waterfall_t);
            let edge_band = (1.0 - smoothstep(0.04, 0.58, water_depth))
                * smoothstep(0.0, 0.04, water_depth)
                * (1.0 - waterfall_t);
            if edge_band > 0.005 {
                let cf_pool = sample_cellular_foam(in.world_position.xz, vec2<f32>(0.6, 0.8), 0.35, globals.time, cam_dist);
                foam = clamp(max(foam, edge_band * smoothstep(0.24, 0.68, cf_pool.x * 0.65 + cf_pool.y * 0.55) * 0.82), 0.0, 0.90);
            }

@if(MODERN_WATER && VIEW_TRANSMISSION_TEXTURE) {
            let base_frame_uv = water_frame_uv(in.position.xy);
            let refr_strength = 0.022
                * mix(1.0, 0.25, waterfall_t)
                * smoothstep(0.0, 0.35, water_depth)
                / max(cam_dist * 0.16, 1.0);
            let slope_for_refr = mix(ws.slope, bump_offset.xz * 2.5, waterfall_t);
            let refr_uv = clamp(base_frame_uv + vec2<f32>(slope_for_refr.x, -slope_for_refr.y) * refr_strength, vec2<f32>(0.001), vec2<f32>(0.999));
            let vp_origin = view.main_pass_viewport.xy;
            let vp_size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
            let vp_min_i = clamp(vec2<i32>(vp_origin), vec2<i32>(0), tex_max);
            let vp_max_i = clamp(vec2<i32>(vp_origin + vp_size) - vec2<i32>(1), vp_min_i, tex_max);
            let refr_tap = clamp(vec2<i32>(vp_origin + refr_uv * vp_size), vp_min_i, vp_max_i);
            let refr_depth = textureLoad(depth_prepass_texture, refr_tap, 0i);
            var use_uv = base_frame_uv;
            var use_depth = water_depth;
            if refr_depth > 1e-6 {
                let refr_dist = view_distance(refr_depth);
                if refr_dist > surf_dist + 0.015 {
                    use_uv = refr_uv;
                    use_depth = max(refr_dist - surf_dist, 0.0);
                }
            }
            let raw_under = water_screen_at(use_uv).rgb;
            var under_lin = select(decode_22(max(raw_under, vec3<f32>(0.0))), raw_under, linear_output);
            let caus_mask = smoothstep(0.02, 0.16, use_depth) * exp(-use_depth * 0.50) * (1.0 - waterfall_t);
            if caus_mask > 0.005 && cam_dist < 48.0 {
                let caus = water_caustics(in.world_position.xz + ws.slope * 0.32, globals.time);
                under_lin = under_lin + vec3<f32>(0.72, 0.94, 1.00) * (caus * caus_mask * 0.24 * max(water_amb, 0.45));
            }
            // A vertical waterfall is a thin curtain rather than a deep basin, so
            // horizontal distance to the room wall behind it must not trigger deep
            // Beer-Lambert darkening.
            let absorb_depth = mix(use_depth, min(use_depth, 0.10), waterfall_t);
            let transmittance = exp(-absorb_depth * vec3<f32>(0.55, 0.17, 0.075));
            let deep_scatter = mix(
                vec3<f32>(0.014, 0.062, 0.088) * max(water_amb, 0.45),
                env_lin * 0.22 + vec3<f32>(0.012, 0.045, 0.062),
                0.35,
            );
            refr_body = under_lin * transmittance + deep_scatter * (vec3<f32>(1.0) - transmittance);
            has_refraction = true;
}
        }
}
    }

    let wind_t = clamp(ws.wind - 0.35, 0.0, 1.0);
    let rough1 = mix(0.018, 0.042, wind_t);
    let rough2 = mix(0.10, 0.19, wind_t);
    var spec = vec3<f32>(0.0);
    let f0 = vec3<f32>(0.04);
    var best_dir = normalize(vec3<f32>(-0.32, 0.52, 0.79));
    var best_col = vec3<f32>(1.15, 1.12, 1.02) * max(water_amb, 0.55);
    if probe_list.sun_way.w > 0.5 {
        best_dir = probe_list.sun_way.xyz;
        best_col = probe_list.sun_colour.rgb;
        let glint = ggx_spec(w_normal, v_dir, best_dir, rough1, f0) * 4.5
            + ggx_spec(w_normal, v_dir, best_dir, rough2, f0) * 0.85;
        spec = spec + best_col * glint;
        if probe_list.sun2_way.w > 0.5 {
            let s2_dir = probe_list.sun2_way.xyz;
            let glint2 = ggx_spec(w_normal, v_dir, s2_dir, rough1, f0) * 4.5
                + ggx_spec(w_normal, v_dir, s2_dir, rough2, f0) * 0.85;
            spec = spec + probe_list.sun2_colour.rgb * glint2;
        }
    } else {
        if lights.sun_pos_valid.w > 0.5 {
            let to_l = lights.sun_pos_valid.xyz - in.world_position.xyz;
            let dist = length(to_l);
            if dist > 1.0 && to_l.y > 0.0 {
                best_dir = to_l / dist;
                best_col = lights.sun_color.rgb;
            }
        }
        let glint = ggx_spec(w_normal, v_dir, best_dir, rough1, f0) * 4.5
            + ggx_spec(w_normal, v_dir, best_dir, rough2, f0) * 0.85;
        spec = spec + best_col * glint;
    }
    let room = mesh_room(in.instance_index);
    spec = spec + fight_highlights_pbr(in.world_position.xyz, w_normal, normal, v_dir, 0.10, f0, room, no_casters(), in.position.xy);
@if(FITTED_LIGHTS) {
    if !is_opaque_water || cam_dist < 55.0 {
        let water_fitted = fitted_lights(in.world_position.xyz, w_normal, w_normal, normal, true, room, no_casters(), 0.0, 0.0, 0.0, false, true, true, v_dir, 0.12, f0);
        spec = spec + water_fitted.spec * 0.75;
    }
}
    spec = min(spec, vec3<f32>(5.5));

    let deep = 1.0 - exp(-water_depth * 0.55);
    let trough_tint = vec3<f32>(0.54, 0.70, 0.89);
    let crest_tint = vec3<f32>(1.16, 1.28, 1.22);
    let wave_shade = 0.80 + 0.40 * clamp(dot(w_normal, best_dir), 0.0, 1.0);
    let sss_view = pow(clamp(dot(v_dir, safe_normalize(-best_dir + w_normal * 0.5, w_normal)), 0.0, 1.0), 3.0);
    let sss_crest = max(
        smoothstep(0.45, 0.90, ws.crest) * smoothstep(0.40, 0.85, ws.height),
        foam_crest_lift * 0.85,
    );
    let sss_col = vec3<f32>(0.035, 0.27, 0.28) * (sss_crest * (0.28 + 0.72 * sss_view) * max(water_amb, 0.45));
    var ocean_body = decode_22(base_rgb) * mix(trough_tint, crest_tint, ws.height) * wave_shade + sss_col;
    if shallow_t > 0.001 {
        let shelf_turq = vec3<f32>(0.055, 0.30, 0.32) * max(water_amb, 0.48);
        var obs_caus = 0.0;
        let caus_fade = 1.0 - smoothstep(24.0, 48.0, cam_dist);
        if caus_fade > 0.005 {
            obs_caus = water_caustics(in.world_position.xz, globals.time) * shallow_t * 0.14 * max(water_amb, 0.45) * caus_fade;
        }
        ocean_body = mix(ocean_body, shelf_turq, shallow_t * 0.45) + vec3<f32>(0.72, 0.96, 1.00) * obs_caus;
    }
    let legacy_body = mix(vec3<f32>(0.015, 0.045, 0.055), env_lin * 0.22 + vec3<f32>(0.01, 0.035, 0.045), 0.55);
    let non_opaque_body = select(legacy_body, refr_body + sss_col * (0.5 * (1.0 - waterfall_t)), has_refraction);
    let body_tint = select(non_opaque_body, ocean_body, is_opaque_water);

    let pool_env_mix = clamp(fresnel * 0.78 + 0.04, 0.04, 0.72);
    let wf_env_mix = clamp(fresnel * 0.18 + 0.02, 0.02, 0.20);
    let env_mix = select(
        mix(pool_env_mix, wf_env_mix, waterfall_t),
        clamp(fresnel * 0.85 + 0.04, 0.04, 0.78),
        is_opaque_water,
    ) * (1.0 - foam * 0.82);

    // Sunlit foam shading: white crests catch the sun & sky fill, thin edges tint tropical aqua.
    let foam_sun = min(best_col * (0.48 + 0.52 * max(dot(w_normal, best_dir), 0.0)), vec3<f32>(1.45)) * 0.72;
    let foam_fill = env_lin * 0.32 + vec3<f32>(0.24, 0.30, 0.33) * max(water_amb, 0.45);
    let foam_albedo = mix(vec3<f32>(0.62, 0.89, 0.93), vec3<f32>(1.00, 0.99, 0.96), smoothstep(0.18, 0.65, foam));
    let foam_lit = clamp(foam_albedo * (foam_sun + foam_fill), vec3<f32>(0.0), vec3<f32>(1.75));

    let surf_lin = mix(body_tint, env_lin, env_mix) + spec * (1.0 - foam * 0.78);
    var out_lin = mix(surf_lin, foam_lit, foam);
    if !linear_output {
        out_lin = encode_22(clamp(out_lin, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    if is_opaque_water {
        return WaterShade(out_lin, 1.0, foam, foam_lit);
    }
    if has_refraction {
        let pool_alpha = clamp(max(shore_alpha, foam * 0.88), 0.0, 1.0);
        let wf_alpha = clamp(mix(params.tint.a * 0.85, 0.88, foam), 0.28, 0.90);
        let final_alpha = mix(pool_alpha, wf_alpha, waterfall_t);
        return WaterShade(out_lin, final_alpha, foam, foam_lit);
    }
    let base_alpha = clamp(max(params.tint.a * 0.75, mix(0.28, 0.90, deep)), 0.0, 0.96);
    let pool_legacy_alpha = clamp(max(base_alpha * env_a, fresnel * 0.92) + foam * 0.6, 0.0, 0.98) * shore_alpha;
    let wf_legacy_alpha = clamp(mix(params.tint.a * 0.82, 0.86, foam), 0.25, 0.88);
    let final_alpha = mix(pool_legacy_alpha, wf_legacy_alpha, waterfall_t);
    return WaterShade(out_lin, final_alpha, foam, foam_lit);
}

fn water_modern(
    in: VertexOutput,
    uv: vec2<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    linear_output: bool,
    base_rgb: vec3<f32>,
    is_opaque_water: bool,
) -> WaterShade {
    let empty_sdf = WaterSdfSample(0.0, 0.0, vec2<f32>(0.0, 1.0), vec2<f32>(0.0, 1.0), 0.0, false);
    return water_modern_core(
        in, uv, dp1, dp2, duv1, duv2, linear_output, base_rgb, is_opaque_water,
        false, empty_sdf, false, 0.0,
    );
}
}

fn bicubic_tap_weight(
    c: vec3<f32>,
    center: vec3<f32>,
    c_lum: f32,
    inv_edge: f32,
    lit_center: bool,
    center_is_green: bool,
    green_thresh: f32,
) -> f32 {
    let c_rb = max(c.r, c.b);
    let green_gutter = !center_is_green
        && (c.g - c_rb > green_thresh || c.g > c_rb * 1.25 + 0.02);
    let bad_gutter = (lit_center && max3(c) < 0.001) || green_gutter;
    let diff = max(abs(dot(c, LUMA) - c_lum), max3(abs(c - center)) * 1.35);
    return exp2(diff * inv_edge) * select(1.0, 0.0, bad_gutter);
}

fn sample_lightmap_bicubic(
    uv: vec2<f32>,
    dux: vec2<f32>,
    duy: vec2<f32>,
    center: vec4<f32>,
) -> vec4<f32> {
    let tex_size = vec2<f32>(textureDimensions(lightmap_texture));
    if tex_size.x < 16.0 || tex_size.y < 16.0 {
        return center;
    }
    let dx = dux * tex_size;
    let dy = duy * tex_size;
    let fp2 = max(dot(dx, dx), dot(dy, dy));
    if fp2 > 1.5625 {
        return center;
    }
    let footprint = sqrt(fp2);
    let inv_size = vec2<f32>(1.0) / tex_size;
    let tc = uv * tex_size - vec2<f32>(0.5);
    let i = floor(tc);
    let f = tc - i;
    let f2 = f * f;
    let f3 = f2 * f;
    let w1 = (1.0 / 6.0) * (3.0 * f3 - 6.0 * f2 + vec2<f32>(4.0));
    let w3 = (1.0 / 6.0) * f3;
    let s0 = (1.0 / 6.0) * (2.0 * f3 - 3.0 * f2 - 3.0 * f + vec2<f32>(5.0));
    let s1 = vec2<f32>(1.0) - s0;
    let f0 = w1 / max(s0, vec2<f32>(1e-6));
    let f1 = w3 / max(s1, vec2<f32>(1e-6));
    let t0 = (i - vec2<f32>(0.5) + f0) * inv_size;
    let t1 = (i + vec2<f32>(1.5) + f1) * inv_size;
    // Edge-stopping bilateral corner weights suppress unused black or chroma-key
    // green UV gutters and sharp seam ringing across tile boundaries. Accumulate
    // one tap at a time with isotropic LOD to avoid holding four vec4 samples live.
    let lod = select(0.0, 0.5 * log2(fp2), fp2 > 1.0);
    let c_lum = dot(center.rgb, LUMA);
    let inv_edge = -1.44269504 / max(c_lum * 0.45, 0.08);
    let lit_center = max3(center.rgb) > 0.02;
    let center_rb = max(center.r, center.b);
    let center_g_dom = center.g - center_rb;
    let center_g_keep = max(center_g_dom, 0.0);
    let green_thresh = center_g_keep + 0.025;
    let center_is_green = center_g_dom > 0.06 && center.g > center_rb * 1.35;
    var acc = vec4<f32>(0.0);
    var w_sum = 0.0;
    {
        let c = textureSampleLevel(lightmap_texture, lightmap_sampler, vec2<f32>(t0.x, t0.y), lod);
        let w = s0.x * s0.y * bicubic_tap_weight(c.rgb, center.rgb, c_lum, inv_edge, lit_center, center_is_green, green_thresh);
        acc = acc + c * w;
        w_sum = w_sum + w;
    }
    {
        let c = textureSampleLevel(lightmap_texture, lightmap_sampler, vec2<f32>(t1.x, t0.y), lod);
        let w = s1.x * s0.y * bicubic_tap_weight(c.rgb, center.rgb, c_lum, inv_edge, lit_center, center_is_green, green_thresh);
        acc = acc + c * w;
        w_sum = w_sum + w;
    }
    {
        let c = textureSampleLevel(lightmap_texture, lightmap_sampler, vec2<f32>(t0.x, t1.y), lod);
        let w = s0.x * s1.y * bicubic_tap_weight(c.rgb, center.rgb, c_lum, inv_edge, lit_center, center_is_green, green_thresh);
        acc = acc + c * w;
        w_sum = w_sum + w;
    }
    {
        let c = textureSampleLevel(lightmap_texture, lightmap_sampler, vec2<f32>(t1.x, t1.y), lod);
        let w = s1.x * s1.y * bicubic_tap_weight(c.rgb, center.rgb, c_lum, inv_edge, lit_center, center_is_green, green_thresh);
        acc = acc + c * w;
        w_sum = w_sum + w;
    }
    var cubic = select(center, acc / max(w_sum, 1e-5), w_sum > 1e-4);
    if !center_is_green {
        cubic.g = min(cubic.g, max(cubic.r, cubic.b) + center_g_keep);
    }
    let blend = 1.0 - smoothstep(0.85, 1.25, footprint);
    return mix(center, cubic, blend);
}

@if(OVERDRAW_DEBUG) {
fn overdraw_colour() -> vec4<f32> {
@if(OVERDRAW_TRANSPARENT_ONLY) {
@if(OVERDRAW_CH_OPAQUE) {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
}
@if(OVERDRAW_CH_OPAQUE) {
    return vec4<f32>(1.0 / f32(constants::OVERDRAW_SCALE), 0.0, 0.0, 1.0);
} @else {
@if(OVERDRAW_CH_CUTOUT) {
    return vec4<f32>(0.0, 1.0 / f32(constants::OVERDRAW_SCALE), 0.0, 1.0);
} @else {
    return vec4<f32>(0.0, 0.0, 1.0 / f32(constants::OVERDRAW_SCALE), 1.0);
}
}
}
}

@if(PARTICLE_SURFACE) {
fn shade(in: VertexOutput, is_front: bool) -> vec4<f32> {
@if(OVERDRAW_PRE_DISCARD) {
    return overdraw_colour();
}
    let moving = animated[min(params.slot, ANIMATED_SLOTS - 1u)];
@if(SLOT_TINT) {
    // A material tinted through its slot (`material::Animated::tint`).
    let tint = vec4<f32>(params.tint.rgb * moving.illum_alpha.rgb, params.tint.a * moving.illum_alpha.a);
} @else {
    let tint = vec4<f32>(params.tint.rgb, params.tint.a * moving.illum_alpha.a);
}
@if(VERTEX_UVS_A) {
    let uv = in.uv + params.uv_offset + moving.uv.xy;
} @else {
    let uv = vec2<f32>(0.0);
}
    var texel = textureSampleBias(base_texture, base_sampler, uv, view.mip_bias);
    if (params.flags & OPAQUE_TEXTURE) != 0u {
        texel.a = 1.0;
    }
    var shade_tint = tint;
    if (params.flags & RECOLOUR) != 0u {
        let high = max(texel.r, max(texel.g, texel.b));
        let low = min(texel.r, min(texel.g, texel.b));
        texel = vec4<f32>(vec3<f32>(low) + (high - low) * tint.rgb, texel.a);
        shade_tint = vec4<f32>(1.0, 1.0, 1.0, tint.a);
    }
    let base = texel * shade_tint;
    var alpha = select(base.a, 1.0, (params.flags & OPAQUE_ALPHA) != 0u);
@if(VERTEX_COLORS) {
    if (params.flags & VERTEX_ALPHA) != 0u {
        alpha = alpha * in.color.a;
    }
}
@if(NEAR_CUT) {
    if near_cut(in.instance_index, in.world_position.xyz) {
        discard;
    }
}
@if(ALPHA_TEST) {
    if (params.flags & DISCARD_ZERO_ALPHA) != 0u && alpha == 0.0 {
        discard;
    }
    if (params.flags & PUNCH_THROUGH) != 0u && alpha <= PUNCH_THROUGH_CUT {
        discard;
    }
}
@if(SRC_ALPHA_BLEND) {
    if alpha <= 0.001 {
        discard;
    }
}
    var colour = base.rgb;
@if(VERTEX_COLORS) {
    colour = colour * in.color.rgb;
}
@if(ADDITIVE_BLEND) {
    if (params.flags & FOG) == 0u && max3(colour) <= 0.001 {
        discard;
    }
}
@if(OVERDRAW_DEBUG) {
    return overdraw_colour();
}
@if(ENHANCED_LIGHTING) {
    let enhanced = (lights.enhanced & ENHANCED_BIT) != 0u;
@if(LEGACY_BLEND) {
    let linear_output = false;
} @else {
@if(MULTISAMPLED) {
    let linear_output = false;
} @else {
    let linear_output = (lights.enhanced & LINEAR_MAIN_BIT) != 0u && (params.flags & ON_TOP) == 0u;
}
}
    if linear_output {
        colour = decode_22(colour);
    }
} @else {
    let enhanced = false;
    let linear_output = false;
}
@if(VERTEX_COLORS) {
    if (params.flags & VERTEX_ALPHA) == 0u {
        colour = colour * in.color.a;
    }
}
    if (params.flags & FOG) != 0u
        && (enhanced || (params.flags & (OPAQUE_SURFACE | DISCARD_ZERO_ALPHA)) != 0u)
    {
@if(MATERIAL_WEATHER) {
        let fog_dist = length(in.world_position.xyz - view.world_position);
        let fog_range = fog_range_now();
        let fog_amount = 1.0 - clamp((fog_range.y - fog_dist) / max(fog_range.y - fog_range.x, 1e-4), 0.0, 1.0);
        if fog_amount > 0.0 {
            if linear_output {
                let base_lin = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
                let over_lin = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
                let fogged_gamma = mix(encode_22(base_lin), fog_colour_now(), fog_amount);
                colour = decode_22(fogged_gamma) + over_lin * (1.0 - fog_amount);
            } else {
                colour = mix(colour, fog_colour_now(), fog_amount);
            }
        }
} @else {
        let fog_dist = length(in.world_position.xyz - view.world_position);
        let fog_amount = 1.0 - clamp((params.fog_range.y - fog_dist) / max(params.fog_range.y - params.fog_range.x, 1e-4), 0.0, 1.0);
        if fog_amount > 0.0 {
            if linear_output {
                let base_lin = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
                let over_lin = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
                let fogged_gamma = mix(encode_22(base_lin), params.fog_color.rgb, fog_amount);
                colour = decode_22(fogged_gamma) + over_lin * (1.0 - fog_amount);
            } else {
                colour = mix(colour, params.fog_color.rgb, fog_amount);
            }
        }
}
    }
    if (params.flags & ADD_FADE) != 0u {
        colour = colour * clamp(tint.a, 0.0, 1.0);
    }
@if(ENHANCED_LIGHTING) {
    if enhanced && (lights.enhanced & SOFT_PARTICLES_BIT) != 0u
        && (params.flags & (OPAQUE_SURFACE | DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA)) == 0u
        && (params.flags & ON_TOP) == 0u
    {
@if(DEPTH_PREPASS) {
        if params.glow.w <= 0.5 {
            let sp_min = vec2<i32>(view.viewport.xy);
            let sp_max = max(
                min(
                    vec2<i32>(view.viewport.xy + view.viewport.zw),
                    vec2<i32>(textureDimensions(depth_prepass_texture)),
                ) - vec2<i32>(1),
                sp_min,
            );
@if(HALF_SIZE_PARTICLES) {
            // A particle drawn into the half-size texture (`effects_quality`)
            // covers two by two pixels of the full-size depth prepass. Take
            // the nearest (max in reversed-Z) of all four pixels so soft fade
            // matches `effects_quality.wesl`'s `downsample` depth test.
            let sp_base = vec2<i32>(floor(in.position.xy) * 2.0);
            let bg_depth = max(
                max(
                    textureLoad(depth_prepass_texture, clamp(sp_base, sp_min, sp_max), 0i),
                    textureLoad(depth_prepass_texture, clamp(sp_base + vec2<i32>(1, 0), sp_min, sp_max), 0i),
                ),
                max(
                    textureLoad(depth_prepass_texture, clamp(sp_base + vec2<i32>(0, 1), sp_min, sp_max), 0i),
                    textureLoad(depth_prepass_texture, clamp(sp_base + vec2<i32>(1, 1), sp_min, sp_max), 0i),
                ),
            );
} @else {
            let sp_tap = clamp(vec2<i32>(in.position.xy), sp_min, sp_max);
            let bg_depth = textureLoad(depth_prepass_texture, sp_tap, 0i);
}
            if bg_depth > 1e-6 {
                let depth_diff = view_distance(bg_depth) - view_distance(in.position.z);
                let soft = smoothstep(0.0, 0.42, max(depth_diff, 0.0));
                alpha = alpha * soft;
            }
        }
}
        // Particles whose vertex colours hold the room's light already
        // (`particle_light.rs`) skip the area's flat ambient. The numbers
        // of this tint are copied in `particle_light::old_tint`.
        if (params.flags & VERTEX_ALPHA) != 0u && (params.flags & UNLIT) != 0u && params.glow.x <= 1.0
            && params.glow.z < 0.5 && params.glow.w <= 0.5
        {
            var amb_src = params.world_ambient.rgb;
            if linear_output {
                amb_src = decode_22(amb_src);
            }
            let amb_tint = clamp(amb_src * 1.45 + vec3<f32>(0.22), vec3<f32>(0.24), vec3<f32>(1.0));
            colour = colour * mix(vec3<f32>(1.0), amb_tint, 0.45);
        }
    }
    if enhanced && params.glow.x != 1.0 {
        var glow_scale = params.glow.x;
        if linear_output {
            glow_scale = pow(max(params.glow.x, 0.0), 2.2);
        }
        colour = colour * glow_scale;
    }
    if linear_output {
        colour = sanitize_hdr(colour);
    }
}
    return vec4<f32>(colour, alpha);
}
} @else {
// The flags of a surface that `shade` draws from its texture, tint and
// vertex colour alone: it is unlit and blended, and none of the other
// flags here is set.
const PLAIN_UNLIT_MASK: u32 = UNLIT | ROOM | ENVMAP | HAS_LIGHTMAP | WATER | OPAQUE_WATER
    | SHORE_WATER | SHADOWED | HAS_PBR_RM | OPAQUE_SURFACE;

// Rain on the surfaces of an area whose look file has rain: puddles on the
// floors and a film of water on everything under open sky.
@if(WET_SURFACE) {
// Smooth rotated, domain-warped noise for the shapes of rain puddles. The
// corners' gradients come from an integer hash (`wet_hash22`): a hash of
// `sin` loses its precision on many cards at the corners' size, some
// hundred thousand a few hundred metres from the origin.
fn puddle_hash22(p: vec2<f32>) -> vec2<f32> {
    return wet_hash22(vec2<i32>(p));
}

// 2D gradient noise (Perlin-style with quintic C2 curve -> zero grid/square artifacts).
fn puddle_gnoise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = dot(puddle_hash22(i + vec2<f32>(0.0, 0.0)), f - vec2<f32>(0.0, 0.0));
    let b = dot(puddle_hash22(i + vec2<f32>(1.0, 0.0)), f - vec2<f32>(1.0, 0.0));
    let c = dot(puddle_hash22(i + vec2<f32>(0.0, 1.0)), f - vec2<f32>(0.0, 1.0));
    let d = dot(puddle_hash22(i + vec2<f32>(1.0, 1.0)), f - vec2<f32>(1.0, 1.0));
    return 0.5 + 0.5 * mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn puddle_fbm(p_in: vec2<f32>) -> f32 {
    // Non-orthogonal octave rotations eliminate all axis-aligned square shapes.
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var p = p_in;
    var sum = 0.0;
    var amp = 0.52;
    sum = sum + puddle_gnoise2(p) * amp;
    p = rot * p * 2.07 + vec2<f32>(11.3, 5.7);
    amp = 0.28;
    sum = sum + puddle_gnoise2(p) * amp;
    p = rot * p * 2.13 + vec2<f32>(4.1, 17.9);
    amp = 0.14;
    sum = sum + puddle_gnoise2(p) * amp;
    p = rot * p * 2.05 + vec2<f32>(19.2, 2.4);
    amp = 0.06;
    sum = sum + puddle_gnoise2(p) * amp;
    return sum;
}

// The pools' field at `world_xz` and the noise that breaks their edges,
// worked out here (`rain::PuddleField` makes the same on the CPU).
fn puddle_field(world_xz: vec2<f32>) -> vec2<f32> {
    // Rotate base world coordinates by 37 deg so nothing aligns with architectural X/Z axes.
    let base_rot = mat2x2<f32>(0.7986, -0.6018, 0.6018, 0.7986);
    let q = base_rot * world_xz * 0.30;
    // Domain warp curves puddle contours into flowing irregular pools, bays, and islands.
    let warp = vec2<f32>(
        puddle_fbm(q * 0.95 + vec2<f32>(5.2, 1.3)) - 0.5,
        puddle_fbm(q * 0.95 + vec2<f32>(1.7, 9.2)) - 0.5,
    ) * 1.45;
    let pool = puddle_fbm(q + warp);
    let rim = (puddle_gnoise2(q * 2.9 + warp * 1.6 + vec2<f32>(8.4, 3.1)) - 0.5) * 0.11;
    return vec2<f32>(pool, rim);
}

// Returns vec2(puddle_mask, damp_rim) with organic curving rainwater pools that naturally
// break around raised ribs, grate bars, and plate ridges instead of floating over them.
// Over the rain map the field comes from the field the loader made
// (`puddle_map`); elsewhere it is worked out here.
fn puddle_at(world_xz: vec2<f32>, relief: f32, water_amount: f32) -> vec2<f32> {
    var pool_rim = vec2<f32>(0.0);
    let uv = (world_xz - rain_map_params.bounds.xy) * rain_map_params.bounds.z / rain_map_params.info.xy;
    if rain_map_params.info.w > 0.5 && all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)) {
        let texel = textureSampleLevel(puddle_map, puddle_sampler, uv, 0.0).rg;
        pool_rim = vec2<f32>(texel.r, (texel.g - 0.5) * 0.11);
    } else {
        pool_rim = puddle_field(world_xz);
    }
    // Relief (0 = recessed depression/grate hollow, 1 = raised rib/strip) lets raised metal
    // ribs and texture transitions poke naturally out of the water instead of being plastered over.
    let base_field = pool_rim.x + (0.5 - relief) * 0.14;
    let thresh = mix(0.68, 0.36, clamp(water_amount, 0.0, 1.0));
    // The rim's noise, at most 0.055 either way, changes nothing far
    // outside or deep inside a pool.
    let field = base_field + pool_rim.y;
    let puddle = smoothstep(thresh - 0.032, thresh + 0.032, field);
    let damp = smoothstep(thresh - 0.15, thresh - 0.01, field);
    return vec2<f32>(puddle, damp);
}

// Rain on a surface (`weather.wet`), after Lagarde's "Water drop" articles.
// A porous surface (rough, not metal, not painted) soaks the water up and
// turns darker and a little more saturated. Every wet surface also carries a
// thin smooth film of water, lit like a clear coat. On walls and hulls the
// film is thin except in streaks where water runs down, and drops slide down
// those streaks. On the ground, drops land on the film in small rings.
struct WetSurface {
    // What the colour (as stored, gamma 2.2) is multiplied by.
    colour: vec3<f32>,
    roughness: f32,
    // The film's share and its roughness.
    film: f32,
    film_rough: f32,
    normal: vec3<f32>,
}

// Inside this distance, in metres, the drops sliding down and landing show.
const WET_DROPS_FAR: f32 = 14.0;
// How strongly a film asks the SSR pass to reflect off a wall or hull.
const WET_SSR: f32 = 0.30;
// How blurred the reflection in the film between the puddles is. The SSR
// pass blurs a reflection by its roughness, so this stays low enough for
// the deck to mirror the ship and the lights.
const WET_DECK_SSR_ROUGH: f32 = 0.10;
// What a puddle adds to its roughness bin in the SSR tag. Every other
// surface asks for a bin of 10 or less (roughness under 0.34), so bins 11
// to 15 mean a puddle with bin 1 to 5 (`ssr.wesl`, `rain_splashes.wesl`).
const PUDDLE_TAG: u32 = 10u;

fn wet_u32_hash(v: u32) -> u32 {
    var x = v;
    x = (x ^ (x >> 15u)) * 2246822519u;
    x = (x ^ (x >> 13u)) * 3266489917u;
    return x ^ (x >> 16u);
}

fn wet_hash22(i: vec2<i32>) -> vec2<f32> {
    let iu = vec2<u32>(i + vec2<i32>(65536));
    let h = wet_u32_hash(iu.x * 1973u + iu.y * 9277u);
    return vec2<f32>(f32(h & 65535u), f32(h >> 16u)) * (2.0 / 65535.0) - vec2<f32>(1.0);
}

fn wet_gnoise2(p: vec2<f32>) -> f32 {
    let i_f = floor(p);
    let i = vec2<i32>(i_f);
    let f = p - i_f;
    let u = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let a = dot(wet_hash22(i), f);
    let b = dot(wet_hash22(i + vec2<i32>(1, 0)), f - vec2<f32>(1.0, 0.0));
    let c = dot(wet_hash22(i + vec2<i32>(0, 1)), f - vec2<f32>(0.0, 1.0));
    let d = dot(wet_hash22(i + vec2<i32>(1, 1)), f - vec2<f32>(1.0, 1.0));
    return 0.5 + 0.5 * mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn wet_fbm(p_in: vec2<f32>) -> f32 {
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var p = p_in;
    var sum = wet_gnoise2(p) * 0.52;
    p = rot * p * 2.07 + vec2<f32>(11.3, 5.7);
    sum += wet_gnoise2(p) * 0.28;
    p = rot * p * 2.13 + vec2<f32>(4.1, 17.9);
    sum += wet_gnoise2(p) * 0.14;
    p = rot * p * 2.05 + vec2<f32>(19.2, 2.4);
    sum += wet_gnoise2(p) * 0.06;
    return sum;
}

fn wet_hash(p: vec2<f32>) -> f32 {
    let iu = vec2<u32>(vec2<i32>(floor(p)) + vec2<i32>(65536));
    let h = wet_u32_hash(iu.x * 1973u + iu.y * 9277u);
    return f32(h & 65535u) * (1.0 / 65535.0);
}

// Drops sliding down a wall along `h` (across, metres) and `y` (up, metres):
// x how much of a drop or its trail covers the point, y how the drop's
// surface bends along y, z how much of the drop's bead covers it.
fn wet_drips(h: f32, y: f32, t: f32) -> vec3<f32> {
    let lane_w = 0.11;
    let lane = floor(h / lane_w);
    let across = fract(h / lane_w) - 0.5;
    let r1 = wet_hash(vec2<f32>(lane, 3.7));
    let r2 = wet_hash(vec2<f32>(lane, 9.1));
    // A third of the lanes carry a drop; it falls 0.6 to 1.4 m/s and comes
    // back every 1.5 to 3.5 m.
    if r1 > 0.34 {
        return vec3<f32>(0.0);
    }
    let period = 1.5 + 2.0 * r2;
    let speed = 0.6 + 0.8 * r1 / 0.34;
    let along = fract((y + t * speed) / period + r2 * 7.3) * period;
    let width = 0.012 + 0.008 * r2;
    let off = across * lane_w + (r2 - 0.5) * 0.05;
    // The head is a round bead, its trail a thin line above it.
    let head = along - 0.02;
    let bead = 1.0 - smoothstep(0.6, 1.0, length(vec2<f32>(off / width, head / (width * 1.6))));
    let trail = (1.0 - smoothstep(0.25, 0.55, abs(off) / width)) * smoothstep(0.02, 0.06, along) * (1.0 - smoothstep(0.06, 0.45, along));
    let cover = max(bead, trail * 0.6);
    return vec3<f32>(cover, bead * clamp(head / width, -1.0, 1.0), bead);
}

fn wet_surface(
    world_pos: vec3<f32>,
    base_rgb: vec3<f32>,
    geom_normal: vec3<f32>,
    shade_normal: vec3<f32>,
    pbr: PbrProps,
    coat_share: f32,
    cam_d: f32,
    normal_px: f32,
    wet: f32,
) -> WetSurface {
    var out = WetSurface(vec3<f32>(1.0), pbr.roughness, 0.0, 0.3, shade_normal);
    if wet < 0.002 {
        return out;
    }
    let up = geom_normal.y;
    let top = smoothstep(0.55, 0.85, up);
    let side = 1.0 - top;
    // An underside only gets the water that creeps round its edges.
    let reach = mix(0.22, 1.0, smoothstep(-0.65, -0.15, up));

    // Streaks where water runs down a wall: thin wavy lines, long down the
    // wall and narrow across it. Fade out once 11 cm streaks shrink below a
    // pixel on distant skyline walls (avoids subpixel shimmer and distant SSR).
    var streak = 0.0;
    var drip = vec3<f32>(0.0);
    if side > 0.01 && weather.wet.w > 0.0 && cam_d < 55.0 {
        let streak_near = 1.0 - smoothstep(35.0, 55.0, cam_d);
        let across_raw = vec2<f32>(-geom_normal.z, geom_normal.x);
        let across_dir = select(vec2<f32>(1.0, 0.0), normalize(across_raw), dot(across_raw, across_raw) > 1e-6);
        let h = dot(world_pos.xz, across_dir);
        let wobble = (wet_gnoise2(vec2<f32>(h * 1.3, world_pos.y * 0.9)) - 0.5) * 0.35;
        let s = wet_fbm(vec2<f32>((h + wobble) * 9.0, world_pos.y * 0.45));
        streak = smoothstep(0.52, 0.62, s) * side * min(weather.wet.w, 1.0) * streak_near;
        let drops_near = 1.0 - smoothstep(WET_DROPS_FAR * 0.6, WET_DROPS_FAR, cam_d);
        if drops_near > 0.01 {
            drip = wet_drips(h + wobble, world_pos.y, globals.time) * (drops_near * side);
        }
    }

    // Porosity from the `_rm` map: rough, not metal and not under paint.
    // A strongly coloured texel is most likely paint too.
    let porous_base = (1.0 - smoothstep(0.25, 0.75, pbr.metalness))
        * smoothstep(0.15, 0.50, pbr.roughness)
        * (1.0 - coat_share);
    let soak = wet * reach * mix(mix(0.35, 1.0, streak), 1.0, top);
    var porous = 0.0;
    if porous_base <= 0.001 {
        let keep = mix(1.0, 0.88, soak) * mix(1.0, 0.78, streak * wet * 0.3);
        out.colour = vec3<f32>(pow(keep, 1.0 / 2.2));
    } else {
        let col = decode_22(base_rgb);
        let luma = dot(col, LUMA);
        let cmax = max3(col);
        let sat = (cmax - min(min(col.r, col.g), col.b)) / max(cmax, 1e-3);
        porous = porous_base * (1.0 - 0.5 * smoothstep(0.25, 0.6, sat));
        // A streak stands out from the damp wall around it, most on a porous one.
        let keep = mix(1.0, mix(0.88, weather.wet.y, porous), soak)
            * mix(1.0, 0.78, streak * wet * (0.3 + 0.7 * porous));
        // Water fills the pores, so the colour also saturates a little.
        let saturate = 1.0 + 0.3 * porous * soak;
        let wet_col = max(mix(vec3<f32>(luma), col, saturate), vec3<f32>(0.0)) * keep;
        let col_pos = col > vec3<f32>(1e-4);
        let safe_num = select(vec3<f32>(keep), wet_col, col_pos);
        let safe_den = select(vec3<f32>(1.0), col, col_pos);
        out.colour = pow(safe_num / safe_den, vec3<f32>(1.0 / 2.2));
    }
    // A drop's trail is wetter than the wall; its bead gathers the light
    // around it and shows as a small bright point.
    out.colour = out.colour * mix(1.0, 0.8, drip.x - drip.z) * (1.0 + 0.7 * drip.z);

    // The surface under the film turns a little smoother as it soaks.
    out.roughness = pbr.roughness * mix(1.0, 0.82, soak * porous);

    // The film: whole on top, thin on a wall, whole in a streak or a drop.
    let film_cov = mix(mix(0.25, 0.95, streak), 1.0, top);
    out.film = clamp(wet * reach * max(film_cov, drip.x), 0.0, 1.0);
    // On the ground the film only fills the pores, so it reflects a soft
    // sheen; only standing water (the puddles) mirrors.
    out.film_rough = mix(mix(0.16, 0.09, streak), 0.24, top);
    out.film_rough = mix(out.film_rough, 0.05, drip.x);
    // Bumps smaller than a pixel widen the film's mirror, or its highlights
    // break into single bright pixels.
    out.film_rough = min(sqrt(out.film_rough * out.film_rough + 0.5 * normal_px * normal_px), 0.6);

    // Water levels the small bumps under it, more on top than on a wall.
    var n = normalize(mix(shade_normal, geom_normal, wet * mix(0.45 + 0.3 * streak, 0.6, top)));
    // A drop bulges out of the wall.
    if drip.x > 0.01 {
        n = normalize(n + vec3<f32>(0.0, drip.y * 0.6, 0.0));
    }
    // Drops landing on the ground's film make small rings.
    let ring_near = (1.0 - smoothstep(WET_DROPS_FAR * 0.5, WET_DROPS_FAR, cam_d)) * top * wet;
    if ring_near > 0.01 {
        let drops = rain_map::drops_now(rain_map_params, weather.rain.xy);
        let r1 = rain_ripples::ring_layer(world_pos.xz * 5.5, globals.time * 1.7, 2.3, drops);
        let r2 = rain_ripples::ring_layer(world_pos.xz * 7.9 + vec2<f32>(3.1, 7.7), globals.time * 1.9, 8.1, drops);
        let rip = (r1 + r2 * 0.8) * ring_near;
        n = normalize(n + vec3<f32>(rip.x, 0.0, rip.y) * 0.09);
        // The ring's crest catches less of the room's light than the flat
        // film, so it also shows where no light shines in it.
        out.colour = out.colour * (1.0 - 0.22 * min(length(rip), 1.0));
    }
    out.normal = n;
    return out;
}
}

@if(WET_SURFACE) {
// How strongly a surface asks the reflections pass to reflect, from its
// `_rm` map or its roughness alone.
fn plain_reflection(pbr: PbrProps) -> f32 {
    if (params.flags & HAS_PBR_RM) != 0u || pbr.shiny > 0.22 || pbr.metalness > 0.25 {
        return clamp(max(pbr.shiny, pbr.metalness * 0.85), 0.0, 1.0);
    } else if pbr.roughness < 0.34 {
        return clamp((0.34 - pbr.roughness) * 1.45, 0.0, 0.36);
    }
    return 0.0;
}
}

// The last steps of a surface's colour and alpha, after its light: the
// vertex colour, fog, the cut-outs, a clip's fade, the soft particles and
// an effect's glow. `lit` is the lit colour and `coverage` the alpha so
// far.
@if(WOUND_CAP) {
fn wound_hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec2<f32>(
        dot(p, vec2<f32>(127.1, 311.7)),
        dot(p, vec2<f32>(269.5, 183.3)),
    );
    return fract(sin(q) * 43758.5453);
}

fn wound_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = wound_hash2(i).x;
    let b = wound_hash2(i + vec2<f32>(1.0, 0.0)).x;
    let c = wound_hash2(i + vec2<f32>(0.0, 1.0)).x;
    let d = wound_hash2(i + vec2<f32>(1.0, 1.0)).x;
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn wound_fbm(p: vec2<f32>) -> f32 {
    return wound_noise(p) * 0.65 + wound_noise(p * 2.13 + vec2<f32>(11.7, 5.3)) * 0.35;
}

// Distance to nearest Voronoi cell border (0 right on a magma fissure, ~0.5 inside a crust island).
fn wound_voronoi_edge(p: vec2<f32>) -> f32 {
    let n = floor(p);
    let f = fract(p);
    var md1 = 8.0;
    var md2 = 8.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let g = vec2<f32>(f32(x), f32(y));
            let o = wound_hash2(n + g);
            let r = g + o - f;
            let d = dot(r, r);
            if d < md1 {
                md2 = md1;
                md1 = d;
            } else if d < md2 {
                md2 = d;
            }
        }
    }
    return sqrt(md2) - sqrt(md1);
}

// Physically styled incandescent plasma-lava blackbody ramp in linear light:
// matte black -> dark ember red -> cherry red -> fiery lava orange -> molten solar gold -> blazing white-gold.
fn wound_blackbody(t_in: f32) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    let dark_red    = vec3<f32>(0.42, 0.012, 0.001);
    let cherry_red  = vec3<f32>(0.92, 0.055, 0.003);
    let lava_orange = vec3<f32>(1.00, 0.34,  0.018);
    let solar_gold  = vec3<f32>(1.00, 0.76,  0.16);
    let white_gold  = vec3<f32>(1.00, 0.98,  0.86);
    if t < 0.28 {
        return mix(vec3<f32>(0.0), dark_red, t / 0.28);
    } else if t < 0.54 {
        return mix(dark_red, cherry_red, (t - 0.28) / 0.26);
    } else if t < 0.74 {
        return mix(cherry_red, lava_orange, (t - 0.54) / 0.20);
    } else if t < 0.89 {
        return mix(lava_orange, solar_gold, (t - 0.74) / 0.15);
    }
    return mix(solar_gold, white_gold, (t - 0.89) / 0.11);
}

struct WoundSample {
    albedo: vec3<f32>,
    emissive: vec3<f32>,
}

fn eval_wound_cap(raw_uv: vec2<f32>, rim_dist: f32, cut_seed: f32, heat: f32, kind: f32) -> WoundSample {
    let seed_off = vec2<f32>(cut_seed * 17.3, cut_seed * 29.1);
    let h = clamp(heat, 0.0, 1.0);
    // Fast cooled / raw path: skip Voronoi loops, fBM warp, sparkle, and blackbody
    // once a wound has finished cooling (~12x fewer fragment ALU ops on resting corpses!).
    if h <= 0.001 || kind >= 1.5 {
        let grain = wound_noise(raw_uv * 52.0 + seed_off);
        if kind < 0.5 {
            let crust = vec3<f32>(0.036, 0.030, 0.028) + vec3<f32>(0.044, 0.034, 0.030) * grain;
            return WoundSample(crust, vec3<f32>(0.0));
        } else if kind < 1.5 {
            let metal = vec3<f32>(0.14, 0.15, 0.17) + vec3<f32>(0.10, 0.11, 0.13) * grain;
            return WoundSample(metal, vec3<f32>(0.0));
        } else if kind < 2.5 {
            let flesh = vec3<f32>(0.36, 0.09, 0.085) + vec3<f32>(0.18, 0.055, 0.05) * grain;
            return WoundSample(mix(flesh * 1.25, flesh, rim_dist), vec3<f32>(0.0));
        }
        let steel = vec3<f32>(0.46, 0.48, 0.52) + vec3<f32>(0.18, 0.19, 0.20) * grain;
        return WoundSample(steel, vec3<f32>(0.0));
    }
    let grain = wound_fbm(raw_uv * 52.0 + seed_off);
    let warp = vec2<f32>(
        wound_fbm(raw_uv * 16.0 + seed_off),
        wound_fbm(raw_uv * 16.0 + seed_off + vec2<f32>(7.3, 13.1)),
    ) - vec2<f32>(0.5);
    let flicker = 0.93 + 0.07 * sin(globals.time * 18.0 + grain * 12.0 + cut_seed * 6.283185);
    let hot_mask = smoothstep(0.0, 0.04, h);
    // 0 = SaberFlesh, 1 = SaberMetal
    if kind < 0.5 {
        // Next-gen cauterized volcanic molten lava: blazing white-gold/orange on impact,
        // cooling rapidly through deep cherry-red embers into solid matte charred black.
        let vor1 = wound_voronoi_edge(raw_uv * 22.0 + warp * 0.45 + seed_off);
        let vor2 = wound_voronoi_edge(raw_uv * 48.0 - warp * 0.30 + seed_off * 1.7);
        let crack_d = min(vor1, vor2 * 1.35 + 0.05);
        let lava_open = pow(h, 1.25);
        let fissure_w = mix(0.04, 0.32, lava_open);
        let fissure = 1.0 - smoothstep(0.015, fissure_w, crack_d);
        let rim = 1.0 - smoothstep(0.0, 0.42 + 0.16 * grain, rim_dist);
        let crust_island = smoothstep(0.10, 0.34, crack_d) * smoothstep(0.08, 0.36, rim_dist);
        let core_lava = (1.0 - crust_island * 0.88) * (0.28 + 0.62 * grain) * pow(h, 1.75);
        let spark_n = wound_noise(raw_uv * 115.0 + vec2<f32>(globals.time * 2.4, -globals.time * 1.9) + seed_off);
        let sparkle = smoothstep(0.80, 0.97, spark_n) * pow(h, 1.8) * max(fissure, rim);
        let rim_t = rim * pow(h, 1.28);
        let vein_t = fissure * pow(h, 1.48);
        let temp = clamp(max(max(rim_t, vein_t), core_lava * 0.72) + sparkle * 0.32, 0.0, 1.0);
        let hot = temp * flicker * hot_mask;
        let char_shade = 0.55 + 0.45 * smoothstep(0.0, 0.22, crack_d);
        let crust = (vec3<f32>(0.036, 0.030, 0.028) + vec3<f32>(0.046, 0.036, 0.032) * grain) * char_shade;
        let albedo = mix(crust, vec3<f32>(0.15, 0.055, 0.025), rim * 0.35 * hot);
        let emissive = wound_blackbody(hot) * (pow(hot, 1.25) * (0.85 + 0.95 * rim + 0.95 * sparkle));
        return WoundSample(albedo, emissive);
    }
    // Droid / metal cut: blazing white-gold molten edge + hot slag veins over
    // dark sheared durasteel core, cooling rapidly through red coals to charred steel.
    let vor_m = wound_voronoi_edge(raw_uv * 24.0 + warp * 0.32 + seed_off);
    let lava_open = pow(h, 1.25);
    let molten_rim = 1.0 - smoothstep(0.0, 0.44 + 0.14 * grain, rim_dist);
    let slag_veins = (1.0 - smoothstep(0.015, mix(0.04, 0.28, lava_open), vor_m)) * pow(h, 1.50);
    let spark_n = wound_noise(raw_uv * 105.0 - vec2<f32>(globals.time * 2.1, globals.time * 1.7) + seed_off);
    let sparkle = smoothstep(0.82, 0.98, spark_n) * pow(h, 1.8) * max(molten_rim, slag_veins);
    let core_glow = (0.22 + 0.48 * grain) * pow(h, 1.75) * (1.0 - 0.55 * rim_dist);
    let temp = clamp(max(max(molten_rim * pow(h, 1.25), slag_veins * 0.92), core_glow) + sparkle * 0.30, 0.0, 1.0);
    let hot = temp * flicker * hot_mask;
    let metal = vec3<f32>(0.14, 0.15, 0.17) + vec3<f32>(0.10, 0.11, 0.13) * grain;
    let emissive = wound_blackbody(hot) * (pow(hot, 1.20) * (0.90 + 1.05 * molten_rim + 0.85 * sparkle));
    return WoundSample(metal, emissive);
}
}

fn finish_surface(
    in: VertexOutput,
    lit: vec3<f32>,
    coverage: f32,
    tint: vec4<f32>,
    linear_output: bool,
    enhanced: bool,
    water: bool,
) -> vec4<f32> {
    var colour = lit;
    var alpha = coverage;
@if(!WOUND_CAP) {
@if(VERTEX_COLORS) {
    // Effect primitives carry a colour and fading alpha per vertex (the
    // saber trail); on additive surfaces the alpha scales what is added,
    // on vertex-alpha ones it fades the blend. A placeable's baked light is
    // no colour of its surface (`VERTEX_LIGHT`).
    if (params.flags & VERTEX_LIGHT) != 0u {
    } else if (params.flags & VERTEX_ALPHA) != 0u {
        var vcol = in.color.rgb;
        if linear_output {
            vcol = decode_22(vcol);
        }
        colour = colour * vcol;
        alpha = alpha * in.color.a;
    } else {
        var vcol = in.color.rgb;
        if linear_output {
            vcol = decode_22(vcol);
        }
        colour = colour * vcol * in.color.a;
    }
}
}
    let fog_active = (params.flags & FOG) != 0u
        && (enhanced || (params.flags & (OPAQUE_SURFACE | DISCARD_ZERO_ALPHA)) != 0u);
    if fog_active {
@if(MATERIAL_WEATHER) {
        let fog_dist = length(in.world_position.xyz - view.world_position);
        let fog_range = fog_range_now();
        var fog_amount = 1.0 - clamp((fog_range.y - fog_dist) / max(fog_range.y - fog_range.x, 1e-4), 0.0, 1.0);
        // How much of the light over 1 the fog keeps: a look file's fog of
        // low ground leaves the far sky's lamps brighter.
        var hdr_keep = 1.0 - fog_amount;
        // The fog that fills low ground, such as a pit, under the look
        // file's `height_fog_density`.
        if linear_output && weather.area.z > 0.001 {
            // A look file can thin the fog over the far sky
            // (`look_file::AreaLook::sky_fog`).
            let sky_t = select(0.0, smoothstep(weather.sky.x, weather.sky.y, fog_dist), weather.sky.y > 0.0);
            let pit_depth = max(weather.area.w - in.world_position.y, 0.0);
            let pit_t = clamp(pit_depth / 14.0, 0.0, 1.0);
            let dist_t = smoothstep(24.0, 160.0, fog_dist);
            let density = weather.area.z * select(1.0, rain_map_params.fog.z, rain_map_params.weather.w > 0.5);
            let hf = 1.0 - exp(-density * (pit_t * pit_t * 2.6 + dist_t * 0.52));
            let near_fog = max(fog_amount, clamp(hf, 0.0, 0.82));
            let sky_fog = min(fog_amount, weather.sky.z);
            fog_amount = mix(near_fog, sky_fog, sky_t);
            hdr_keep = mix(1.0 - fog_amount * 0.35, 1.0, sky_t);
        }
        if fog_amount > 0.0 {
            if linear_output {
                // Blend [0, 1] perceptually so distant fog matches Classic contrast
                // instead of washing out shadow detail in linear light.
                let base_lin = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
                let over_lin = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
                let fogged_gamma = mix(encode_22(base_lin), fog_colour_now(), fog_amount);
                colour = decode_22(fogged_gamma) + over_lin * hdr_keep;
            } else {
                colour = mix(colour, fog_colour_now(), fog_amount);
            }
        }
} @else {
        let fog_dist = length(in.world_position.xyz - view.world_position);
        let fog_amount = 1.0 - clamp((params.fog_range.y - fog_dist) / max(params.fog_range.y - params.fog_range.x, 1e-4), 0.0, 1.0);
        if fog_amount > 0.0 {
            if linear_output {
                // Blend [0, 1] perceptually so distant fog matches Classic contrast
                // instead of washing out shadow detail in linear light.
                let base_lin = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
                let over_lin = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
                let fogged_gamma = mix(encode_22(base_lin), params.fog_color.rgb, fog_amount);
                colour = decode_22(fogged_gamma) + over_lin * (1.0 - fog_amount);
            } else {
                colour = mix(colour, params.fog_color.rgb, fog_amount);
            }
        }
}
    }
    // The own body near the first-person eye is cut away (`near_cut`), gated
    // behind `NEAR_CUT` so every other opaque mesh compiles without `discard`
    // and keeps hardware Early-Z.
@if(NEAR_CUT) {
    if near_cut(in.instance_index, in.world_position.xyz) {
        discard;
    }
}
    // Alpha 0 (the vertex's included: a punch-through particle faded out)
    // hides nothing behind it.
@if(ALPHA_TEST) {
@if(!ALPHA_TO_COVERAGE) {
    if (params.flags & DISCARD_ZERO_ALPHA) != 0u && alpha == 0.0 {
        discard;
    }
    if (params.flags & PUNCH_THROUGH) != 0u && alpha <= PUNCH_THROUGH_CUT {
        discard;
    }
}
}
    // An added surface a clip fades (the swoop's thruster cards, its start
    // lights' flares) adds by the alpha it keys (`faded_additive`).
    if (params.flags & ADD_FADE) != 0u {
        colour = colour * clamp(tint.a, 0.0, 1.0);
    }
@if(ENHANCED_LIGHTING) {
    if enhanced && (lights.enhanced & SOFT_PARTICLES_BIT) != 0u && !water
        && (params.flags & (OPAQUE_SURFACE | DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA)) == 0u
        && (params.flags & ON_TOP) == 0u
    {
        // Particles whose vertex colours hold the room's light already
        // (`particle_light.rs`) skip the area's flat ambient. The numbers
        // of this tint are copied in `particle_light::old_tint`.
        if (params.flags & VERTEX_ALPHA) != 0u && (params.flags & UNLIT) != 0u && params.glow.x <= 1.0
            && params.glow.z < 0.5 && params.glow.w <= 0.5
        {
            var amb_src = params.world_ambient.rgb;
            if linear_output {
                amb_src = decode_22(amb_src);
            }
            let amb_tint = clamp(amb_src * 1.45 + vec3<f32>(0.22), vec3<f32>(0.24), vec3<f32>(1.0));
            colour = colour * mix(vec3<f32>(1.0), amb_tint, 0.45);
        }
    }
    // An effect that glows is brighter than white under Enhanced lighting,
    // and bloom spreads what is above white (`rolloff.rs`).
    if enhanced && params.glow.x != 1.0 {
        var glow_scale = params.glow.x;
        if linear_output {
            glow_scale = pow(max(params.glow.x, 0.0), 2.2);
        }
        colour = colour * glow_scale;
    }
}
    return vec4<f32>(colour, alpha);
}

fn shade(in: VertexOutput, is_front: bool) -> vec4<f32> {
@if(OVERDRAW_PRE_DISCARD) {
    return overdraw_colour();
}
@if(RAY_QUERIES) {
    ray_pixel = floor(in.position.xy);
}
    // Its slot's values over its own (slot 0, none, leaves them).
    let moving = animated[min(params.slot, ANIMATED_SLOTS - 1u)];
@if(TWO_SIDED) {
    let side = select(moving.sides.y, moving.sides.x, is_front);
    if side <= 0.0 {
        discard;
    }
} @else {
    let side = 1.0;
}
@if(SLOT_TINT) {
    // A material tinted through its slot (`material::Animated::tint`).
    let tint = vec4<f32>(params.tint.rgb * moving.illum_alpha.rgb, params.tint.a * moving.illum_alpha.a * side);
} @else {
    let tint = vec4<f32>(params.tint.rgb, params.tint.a * moving.illum_alpha.a * side);
}
    // `uv_surface` is where the fragment lies on the surface, and `uv` where
    // the view ray meets the height map under it (`parallax_uv`).
@if(VERTEX_UVS_A) {
@if(HAS_HEIGHT_MAP) {
    let uv_surface = in.uv + params.uv_offset + moving.uv.xy;
    let uv = parallax_uv(
        uv_surface,
        in.world_position.xyz,
        dpdx(in.world_position.xyz),
        dpdy(in.world_position.xyz),
        dpdx(uv_surface),
        dpdy(uv_surface),
    );
} @else {
    let uv = in.uv + params.uv_offset + moving.uv.xy;
    let uv_surface = uv;
}
} @else {
    let uv = vec2<f32>(0.0);
    let uv_surface = uv;
}
@if(VERTEX_UVS_B) {
    let uv2 = in.uv_b;
} @else {
    let uv2 = vec2<f32>(0.0);
}
    // The view's mip bias (none but under TAA or DLSS, which draw fewer
    // pixels a frame than they show) keeps the texture as sharp as the
    // frame shown. The lightmap and the env map take none: they are soft
    // light, not the surface's detail.
    var texel = textureSampleBias(base_texture, base_sampler, uv, view.mip_bias);
@if(GROUND_LAYERS) {
    // The ground's surfaces in place of KOTOR's texture, unless a view
    // asks for KOTOR's (`ground::GroundView::Kotor`).
    let ground_on = ground.blend.z > 0.5 && u32(ground.info.z) != 3u;
    var ground_px = GroundPixel(vec3<f32>(0.0), vec2<f32>(0.0), 0.88, 1.0);
    if ground_on {
        var lit = 1.0;
@if(HAS_LIGHTMAP_TEX && VERTEX_UVS_B) {
        if (params.flags & HAS_LIGHTMAP) != 0u {
            lit = dot(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0).rgb, LUMA);
        }
}
        let face = safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
        let eye = safe_normalize(view.world_position - in.world_position.xyz, face);
        if ground.wall.x > 0.5 {
            var contact = 1.0;
@if(VERTEX_TANGENTS) {
            contact = in.world_tangent.w;
}
            ground_px = wall_surface(in.world_position.xyz, view.mip_bias, face, eye, contact);
        } else {
            ground_px = ground_surface(in.world_position.xyz, lit, view.mip_bias, face, eye);
        }
        texel = vec4<f32>(ground_px.colour, 1.0);
    }
}
@if(HAS_HEIGHT_MAP) {
    if parallax_wall > 0.001 {
        texel = vec4<f32>(parallax_wall_colour(texel.rgb, uv), texel.a);
    }
}
    // A texture without alpha (DXT1 kept in blocks): its transparent texel
    // is opaque black, as the games drew DXT1.
    if (params.flags & OPAQUE_TEXTURE) != 0u {
        texel.a = 1.0;
    }
    var shade = tint;
    // A recoloured texture: its whitest part stays white, the rest of its
    // brightness takes the tint's colour.
    if (params.flags & RECOLOUR) != 0u {
        let high = max(texel.r, max(texel.g, texel.b));
        let low = min(texel.r, min(texel.g, texel.b));
        texel = vec4<f32>(vec3<f32>(low) + (high - low) * tint.rgb, texel.a);
        shade = vec4<f32>(1.0, 1.0, 1.0, tint.a);
    }
    var base = texel * shade;
@if(!WOUND_CAP) {
    // Sliced two-sided body pieces (`OdysseyMaterial::sliced_body`): darken
    // interior backfaces into a solid charred carbon lining so hollow armor
    // plates and open robes are never see-through.
    if !is_front && (params.flags & OPAQUE_SURFACE) != 0u && params.glow.w > 0.5 {
        base = vec4<f32>(base.rgb * 0.14 + vec3<f32>(0.025), base.a);
    }
}
@if(WOUND_CAP) {
@if(VERTEX_UVS_A) {
    let wound_uv = in.uv;
} @else {
    let wound_uv = vec2<f32>(0.0);
}
@if(VERTEX_COLORS) {
    let wound_rim = in.color.r;
    let wound_seed = in.color.g;
} @else {
    let wound_rim = 0.0;
    let wound_seed = 0.0;
}
    let wound = eval_wound_cap(wound_uv, wound_rim, wound_seed, params.uv_offset.x, params.uv_offset.y);
    base = vec4<f32>(wound.albedo * shade.rgb, shade.a);
    let wound_emissive = wound.emissive;
}
@if(ALPHA_TO_COVERAGE) {
    var a2c_alpha = select(base.a, tint.a, (params.flags & ENVMAP) != 0u);
    a2c_alpha = select(a2c_alpha, 1.0, (params.flags & OPAQUE_ALPHA) != 0u);
@if(VERTEX_COLORS) {
    if (params.flags & VERTEX_LIGHT) == 0u && (params.flags & VERTEX_ALPHA) != 0u {
        a2c_alpha = a2c_alpha * in.color.a;
    }
}
    let a2c_sharpened = clamp(
        (a2c_alpha - PUNCH_THROUGH_CUT) / max(fwidth(a2c_alpha), 1e-4) + 0.5,
        0.0,
        1.0,
    );
}
@if(ENHANCED_LIGHTING) {
    let enhanced = (lights.enhanced & ENHANCED_BIT) != 0u;
@if(LEGACY_BLEND) {
    let linear_output = false;
} @else {
@if(MULTISAMPLED) {
    let linear_output = false;
} @else {
    let linear_output = (lights.enhanced & LINEAR_MAIN_BIT) != 0u && (params.flags & ON_TOP) == 0u;
}
}
    let pbr_on = enhanced && (lights.enhanced & PBR_BIT) != 0u && (params.flags & WATER) == 0u && (params.flags & ON_TOP) == 0u;
} @else {
    let enhanced = false;
    let linear_output = false;
    let pbr_on = false;
}
    // An unlit, blended surface without a room's light, an env map, a
    // lightmap, water or a shadow takes its colour from here alone.
@if(PLAIN_UNLIT_SURFACE) {
@if(!AO_DEBUG) {
@if(!AO_DEBUG_NORMALS) {
@if(!RAY_QUERIES) {
    var plain_col = base.rgb;
    if linear_output {
        plain_col = decode_22(plain_col);
    }
@if(HAS_EMISSIVE_MAP) {
    plain_col = add_glow(plain_col, uv, linear_output, enhanced);
}
    let plain = finish_surface(
        in,
        plain_col,
        select(base.a, 1.0, (params.flags & OPAQUE_ALPHA) != 0u),
        tint,
        linear_output,
        enhanced,
        false,
    );
    var plain_rgb = plain.rgb;
    if linear_output {
        plain_rgb = sanitize_hdr(plain_rgb);
    }
@if(OVERDRAW_DEBUG) {
    return overdraw_colour();
}
    return vec4<f32>(plain_rgb, plain.a);
}
}
}
}
@if(!PLAIN_UNLIT_SURFACE || AO_DEBUG || AO_DEBUG_NORMALS || RAY_QUERIES) {
@if(!AO_DEBUG) {
@if(!AO_DEBUG_NORMALS) {
    var plain_unlit = (params.flags & PLAIN_UNLIT_MASK) == UNLIT;
@if(RAY_QUERIES) {
    plain_unlit = plain_unlit && shadows.debug != 5u && shadows.debug != 6u;
}
    if plain_unlit {
        var plain_col = base.rgb;
        if linear_output {
            plain_col = decode_22(plain_col);
        }
@if(HAS_EMISSIVE_MAP) {
        plain_col = add_glow(plain_col, uv, linear_output, enhanced);
}
        let plain = finish_surface(
            in,
            plain_col,
            select(base.a, 1.0, (params.flags & OPAQUE_ALPHA) != 0u),
            tint,
            linear_output,
            enhanced,
            false,
        );
        var plain_rgb = plain.rgb;
        if linear_output {
            plain_rgb = sanitize_hdr(plain_rgb);
        }
        var plain_a = plain.a;
@if(ALPHA_TO_COVERAGE) {
        if (params.flags & PUNCH_THROUGH) != 0u {
            plain_a = a2c_sharpened;
        }
}
@if(OVERDRAW_DEBUG) {
        return overdraw_colour();
}
        return vec4<f32>(plain_rgb, plain_a);
    }
}
}
@if(HAS_LIGHTMAP_TEX) {
    var lightmap_texel = vec4<f32>(1.0);
    if (params.flags & HAS_LIGHTMAP) != 0u {
        lightmap_texel = textureSample(lightmap_texture, lightmap_sampler, uv2);
    }
} @else {
    let lightmap_texel = vec4<f32>(1.0);
}
@if(HAS_DIR_LIGHTMAP_TEX) {
    var dir_lm_texel = vec4<f32>(0.5, 0.5, 1.0, 0.0);
}
    var bump_texel = vec4<f32>(0.5, 0.5, 1.0, 1.0);
@if(HAS_PBR_RM_TEX) {
    var rm_texel = vec4<f32>(0.82, 0.0, 1.0, 1.0);
} @else {
    let rm_texel = vec4<f32>(0.82, 0.0, 1.0, 1.0);
}
@if(ENHANCED_LIGHTING) {
    if pbr_on {
@if(HAS_DIR_LIGHTMAP_TEX) {
        if (params.flags & HAS_DIR_LIGHTMAP) != 0u {
            dir_lm_texel = textureSample(dir_lightmap_texture, lightmap_sampler, uv2);
        }
}
        if (params.flags & HAS_NORMAL_MAP) != 0u {
            bump_texel = textureSampleBias(bump_normal_texture, base_sampler, uv, view.mip_bias);
@if(HAS_HEIGHT_MAP) {
            // A wall's normals are the rim's stretched like its colour.
            bump_texel = mix(bump_texel, vec4<f32>(0.5, 0.5, 1.0, 1.0), parallax_wall);
}
        }
@if(HAS_PBR_RM_TEX) {
        if (params.flags & HAS_PBR_RM) != 0u {
            rm_texel = textureSampleBias(pbr_rm_texture, base_sampler, uv, view.mip_bias);
@if(HAS_HEIGHT_MAP) {
            if parallax_wall > 0.001 {
                let wall_rm = textureSampleLevel(pbr_rm_texture, base_sampler, uv, parallax_wall_level(textureDimensions(pbr_rm_texture)));
                rm_texel = mix(rm_texel, wall_rm, parallax_wall);
            }
}
        }
}
    }
@if(HAS_LIGHTMAP_TEX) {
    var dlm_x = vec2<f32>(0.0);
    var dlm_y = vec2<f32>(0.0);
    if enhanced && (params.flags & HAS_LIGHTMAP) != 0u {
        dlm_x = dpdx(uv2);
        dlm_y = dpdy(uv2);
    }
}
}
@if(ENHANCED_LIGHTING || WATER_SURFACE) {
    var dp1 = vec3<f32>(0.0);
    var dp2 = vec3<f32>(0.0);
    var duv1 = vec2<f32>(0.0);
    var duv2 = vec2<f32>(0.0);
    if (params.flags & (HAS_BUMPMAP | HAS_NORMAL_MAP | WATER | OPAQUE_WATER | SHORE_WATER)) != 0u {
        dp1 = dpdx(in.world_position.xyz);
        dp2 = dpdy(in.world_position.xyz);
        duv1 = dpdx(uv_surface);
        duv2 = dpdy(uv_surface);
    }
}
@if(TRANSPARENT_SURFACE) {
@if(SRC_ALPHA_BLEND) {
    if (params.flags & (OPAQUE_ALPHA | ENVMAP | WATER | OPAQUE_WATER | SHORE_WATER)) == 0u {
        var early_a = base.a;
@if(VERTEX_COLORS) {
        if (params.flags & VERTEX_LIGHT) == 0u && (params.flags & VERTEX_ALPHA) != 0u {
            early_a = early_a * in.color.a;
        }
}
        if early_a <= 0.001 {
            discard;
        }
    }
}
}
@if(ALPHA_TEST) {
@if(!ALPHA_TO_COVERAGE) {
    if (params.flags & (DISCARD_ZERO_ALPHA | PUNCH_THROUGH)) != 0u
        && (params.flags & (OPAQUE_ALPHA | ENVMAP | WATER | OPAQUE_WATER | SHORE_WATER)) == 0u
    {
        var early_a = base.a;
@if(VERTEX_COLORS) {
        if (params.flags & VERTEX_LIGHT) == 0u && (params.flags & VERTEX_ALPHA) != 0u {
            early_a = early_a * in.color.a;
        }
}
        if ((params.flags & DISCARD_ZERO_ALPHA) != 0u && early_a == 0.0)
            || ((params.flags & PUNCH_THROUGH) != 0u && early_a <= PUNCH_THROUGH_CUT)
        {
            discard;
        }
    }
}
}
@if(OVERDRAW_DEBUG) {
    return overdraw_colour();
}
@if(ENHANCED_LIGHTING) {
@if(HAS_LIGHTMAP_TEX) {
    if enhanced && (params.flags & HAS_LIGHTMAP) != 0u {
        lightmap_texel = sample_lightmap_bicubic(uv2, dlm_x, dlm_y, lightmap_texel);
    }
}
}
    let lightmap = lightmap_texel.rgb;
    let raw_has_normal = dot(in.world_normal, in.world_normal) > 1e-8;
    let geom_normal = select(vec3<f32>(0.0, 1.0, 0.0), normalize(in.world_normal), raw_has_normal);
    var shade_normal = geom_normal;
@if(ENHANCED_LIGHTING) {
    if pbr_on && raw_has_normal && (params.flags & (HAS_BUMPMAP | HAS_NORMAL_MAP)) != 0u {
        shade_normal = compute_shading_normal(geom_normal, uv, bump_texel, dp1, dp2, duv1, duv2);
    }
@if(GROUND_LAYERS) {
    if ground_on && pbr_on && raw_has_normal {
        if ground.wall.x > 0.5 {
            shade_normal = wall_hit_normal;
        } else {
            shade_normal = ground_shading_normal(geom_normal, ground_px.normal);
        }
    }
}
    let view_dir = safe_normalize(view.world_position - in.world_position.xyz, vec3<f32>(0.0, 0.0, 1.0));
} @else {
    let view_dir = vec3<f32>(0.0, 0.0, 1.0);
}
    var pbr = PbrProps(0.82, 0.0, vec3<f32>(0.04), 1.0, 0.0);
@if(WET_SURFACE) {
    // How much of a floor a puddle covers here, and whether the floor lies
    // where puddles may form (`wet_surface`).
    var puddle_mask = 0.0;
    var puddle_deck = 0.0;
}
@if(ENHANCED_LIGHTING) {
    if pbr_on {
        pbr = derive_pbr(base.rgb, texel.a, rm_texel);
@if(GROUND_LAYERS) {
        if ground_on {
            pbr.roughness = clamp(ground_px.roughness, 0.05, 1.0);
            pbr.metalness = 0.0;
            pbr.f0 = vec3<f32>(0.04);
            pbr.cavity = clamp(ground_px.occlusion, 0.1, 1.0);
        }
}
@if(HAS_PAINT_COAT) {
        // Where the `_rm` map's alpha is under 1 the surface is painted: the
        // paint under the coat turns rougher, and a clear coat lies over it.
        // Taken outside the branch on the texel's own alpha, so every pixel of
        // a 2x2 quad takes part in the derivative.
        let normal_px = length(fwidth(shade_normal));
        let coat_share = 1.0 - rm_texel.a;
        if maps.paint.x > 0.0 && (params.flags & HAS_PBR_RM) != 0u && coat_share > 0.004 {
            pbr.roughness = min(pbr.roughness + maps.paint.z * coat_share, 1.0);
            // A bumpy patch smaller than a pixel widens the coat's mirror.
            let coat_rough = min(sqrt(maps.paint.y * maps.paint.y + 0.5 * normal_px * normal_px), 0.6);
            coat = vec3<f32>(maps.paint.x * coat_share, coat_rough, maps.paint.w);
        }
}
@if(WET_SURFACE) {
        var cached_rain_exp = -1.0;
        let cam_d_rain = length(view.world_position - in.world_position.xyz);
        if weather.area.x > 0.001 && (params.flags & ROOM) != 0u && geom_normal.y > 0.85 {
            // A look file can keep puddles near the walkable floor's
            // height (`look_file::AreaLook::puddle_band`), so none forms
            // down in a pit of low-ground fog.
            let band = weather.sky.w;
            let deck_band = select(1.0, 1.0 - smoothstep(0.45 * band, band, abs(in.world_position.y - weather.area.w)), band > 0.0);
            puddle_deck = deck_band;
            if deck_band > 0.001 {
                let exp_rain = rain_exposure(in.world_position.xyz);
                cached_rain_exp = exp_rain;
                if exp_rain > 0.001 {
                    // The cavity and the bright raised ribs break the
                    // puddles' edges, so the water does not lie over them.
                    let surf_luma = dot(base.rgb, LUMA);
                    let relief = clamp(pbr.cavity * 0.60 + smoothstep(0.28, 0.72, surf_luma) * 0.40, 0.0, 1.0);
                    let pd = puddle_at(in.world_position.xz, relief, rain_map::puddles_now(rain_map_params, weather.area.x)) * deck_band * exp_rain;
                    // Rain fills the joints, slots and pits (low cavity)
                    // first, even between the pools.
                    let groove = (1.0 - smoothstep(0.38, 0.55, pbr.cavity)) * deck_band;
                    puddle_mask = max(pd.x, groove * mix(0.7, 1.0, pd.y)) * exp_rain;
                    let damp = pd.y;
                    // Water darkens what lies under it a little. Its look
                    // comes from what it reflects.
                    let wet_darken = mix(1.0, 0.66, puddle_mask) * mix(1.0, 0.88, damp * (1.0 - puddle_mask));
                    base = vec4<f32>(base.rgb * wet_darken, base.a);
                    // A pool is flat but for 12% of the texture's bumps and
                    // the rings of the drops landing in it.
                    var pool_n = normalize(mix(shade_normal, geom_normal, puddle_mask * 0.88));
                    let ripple_fade = (1.0 - smoothstep(9.0, 22.0, cam_d_rain)) * puddle_mask * smoothstep(0.15, 0.55, puddle_mask);
                    if ripple_fade > 0.005 {
                        let drops = rain_map::drops_now(rain_map_params, weather.rain.xy);
                        let rip = rain_ripples::rings_lod(in.world_position.xz, globals.time, drops, cam_d_rain) * ripple_fade;
                        pool_n = normalize(pool_n + vec3<f32>(rip.x, 0.0, rip.y));
                    }
                    shade_normal = pool_n;
                    // The floor between the puddles can stay rough enough
                    // that its tiles never ask for reflections
                    // (`look_file::AreaLook::dry_floor_roughness`), and a
                    // puddle is smooth (0.045) but never as smooth as water.
                    let dry_rough = max(pbr.roughness * mix(1.0, 0.76, damp), weather.area.y);
                    pbr.roughness = mix(dry_rough, 0.045, puddle_mask);
                    pbr.f0 = mix(pbr.f0, vec3<f32>(0.04), puddle_mask * 0.75);
                    pbr.shiny = select(pbr.shiny, puddle_mask * 0.78, deck_band > 0.1);
                } else if weather.area.y > 0.0 {
                    pbr.roughness = max(pbr.roughness, weather.area.y);
                    pbr.shiny = select(pbr.shiny, 0.0, deck_band > 0.1);
                }
            } else {
                pbr.roughness = max(pbr.roughness, weather.area.y);
            }
        }
        // Rain wets everything under it. The puddles keep their own look.
        if weather.wet.x > 0.0 && (params.flags & LAMP_TEXELS) == 0u {
            let normal_px = length(fwidth(shade_normal));
            let wet_base = rain_map::wet_now(rain_map_params, weather.wet.x);
            if wet_base >= 0.002 && puddle_mask < 0.999 {
                var exp_rain = cached_rain_exp;
                if exp_rain < 0.0 {
                    exp_rain = rain_exposure(in.world_position.xyz);
                }
                let wet = wet_base * exp_rain;
                if wet >= 0.002 {
                    var paint_share = 0.0;
@if(HAS_PAINT_COAT) {
                    paint_share = select(0.0, coat.x / maps.paint.x, maps.paint.x > 0.0);
}
                    let ws = wet_surface(in.world_position.xyz, base.rgb, geom_normal, shade_normal, pbr, paint_share, cam_d_rain, normal_px, wet);
                    let dry = 1.0 - puddle_mask;
                    base = vec4<f32>(base.rgb * mix(vec3<f32>(1.0), ws.colour, dry), base.a);
                    pbr.roughness = mix(ws.roughness, pbr.roughness, puddle_mask);
                    shade_normal = normalize(mix(ws.normal, shade_normal, puddle_mask));
                    let film = ws.film * dry;
                    wet_film = vec3<f32>(film, ws.film_rough, coat.x);
                    // Paint already has its clear coat: the water on it
                    // keeps that coat rather than adding a second mirror.
                    if film > coat.x {
                        let painted = coat.x > 0.0;
                        coat = vec3<f32>(
                            film,
                            select(ws.film_rough, min(coat.y, ws.film_rough), painted),
                            select(weather.wet.z, max(coat.z, weather.wet.z), painted),
                        );
                    }
                }
            }
        }
}
    }
}
@if(DETAIL_NORMAL) {
    detail_normal = select(vec3<f32>(0.0), shade_normal, raw_has_normal);
}
    var pbr_spec = vec3<f32>(0.0);
@if(HAS_DIR_LIGHTMAP_TEX) {
    var dir_mod = 1.0;
    var dom_dir = geom_normal;
    var dir_str = 0.0;
@if(ENHANCED_LIGHTING) {
    if pbr_on && (params.flags & HAS_DIR_LIGHTMAP) != 0u && raw_has_normal {
        let diff_dir = dir_lm_texel.rgb - vec3<f32>(0.5);
        dir_str = dir_lm_texel.a;
        if dir_str > 0.01 && dot(diff_dir, diff_dir) > 1e-4 {
            dom_dir = normalize(dir_lm_texel.rgb * 2.0 - vec3<f32>(1.0));
            let ndotl_geom = max(dot(geom_normal, dom_dir), 0.15);
            let ndotl_shade = max(dot(shade_normal, dom_dir), 0.0);
            dir_mod = mix(1.0, clamp(ndotl_shade / ndotl_geom, 0.35, 1.85), dir_str * 0.85);
        }
    }
}
} @else {
    let dir_mod = 1.0;
    let dom_dir = geom_normal;
    let dir_str = 0.0;
}
@if(RAY_QUERIES) {
    if (shadows.debug == 5u || shadows.debug == 6u) && shadows.rays != 0u {
        return ray_debug(in.world_position.xyz, base.rgb, select(1u, 2u, shadows.debug == 6u));
    }
}
    let raw_self_lit = select(params.self_illum.rgb, moving.illum_alpha.rgb, moving.uv.z > 0.5);
    // A room's light fitting or display screen carries `LAMP_TEXELS` or `self_illum`
    // and often has its own fitted-light proxy placed inches in front of its face.
    let is_room_emissive = (params.flags & ROOM) != 0u
        && ((params.flags & LAMP_TEXELS) != 0u || max3(raw_self_lit) > 0.05);
    var self_lit = raw_self_lit;
    if light_trial() != 0u && (params.flags & LAMP_TEXELS) != 0u {
        self_lit = self_lit * smoothstep(0.8, 1.0, max3(texel.rgb));
    }
    // A Jedi Academy prop's glow is the room's light where it stands
    // (`ROOM_GLOW`). Where the light probes light it, under Enhanced
    // lighting, it glows not at all, so the room's light is not counted
    // twice.
    // A prop whose lightmap stands in for the room's light (under a bake)
    // keeps that lightmap: the probes do not light a lightmapped surface,
    // so it is the prop's only light under Enhanced lighting too. Left
    // out, such a prop was black.
    // A room is never such a prop, and without Enhanced lighting no probe
    // lights it, so both shaders leave the check out.
@if(ENHANCED_LIGHTING && !ROOM_SURFACE) {
    if params.self_illum.w >= ROOM_GLOW && lights.enhanced != 0u && (params.flags & PROBED) != 0u
        && probe_has_light(mesh_owner(in.instance_index)) {
        self_lit = vec3<f32>(0.0);
    }
}
    // Ambient occlusion (`ambient_occlusion`) darkens the room's light: the
    // area's flat ambient, the light probes' light and, at a lower share,
    // the lightmap. Under Classic lighting there is none.
    let open = ambient_open(in.position);
@if(AO_DEBUG) {
    // `KJK_AO_DEBUG=1`: the occlusion alone, white in the open.
    return vec4<f32>(vec3<f32>(open), 1.0);
}
@if(AO_DEBUG_NORMALS) {
    // `KJK_AO_DEBUG=2`: the normal the prepass wrote, as Bevy stores it
    // (each axis from -1 to 1 as 0 to 1).
    return vec4<f32>(textureLoad(normal_prepass_texture, vec2<i32>(in.position.xy), 0i).rgb, 1.0);
}
    let room_kept = room_light_kept(open, base.rgb);
    // `KJK_SHADOW_DEBUG=7`: the rooms keep half of their baked light (the
    // light kinds' trial). 8 is the same trial with the fitted lights baked
    // into the rooms' lightmaps (`fitted_lights::baked`). 9 keeps none of
    // it, so only the fitted lights show (`fitted_lights::Mode::LampsOnly`).
    let trial = light_trial() != 0u;
    let baked_trial = light_trial() == 8u;
    let dimmed = select(select(1.0, 0.5, trial), 0.0, light_trial() == 9u);
    // Under 8 a room's lightmap is the bake. It is shown whole, and it is
    // stored at 1 / `BAKED_GAIN` of its level so a level above 1 fits.
@if(HAS_LIGHTMAP_TEX) {
    let baked_room = baked_trial && (params.flags & ROOM_LIGHTMAP) != 0u
        && (params.flags & HAS_LIGHTMAP) != 0u;
    let is_linear_lm = (params.flags & HAS_LIGHTMAP) != 0u && (params.flags & LINEAR_LIGHTMAP) != 0u;
    var baked = vec3<f32>(0.0);
    var baked_linear_hdr = vec3<f32>(0.0);
    if is_linear_lm {
        // `.klm` stores true linear HDR radiance; apply AO linearly and keep HDR > 1.0 in `baked_linear_hdr`.
        let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
        var lin = max(lightmap, vec3<f32>(0.0)) * ao_lin * select(dimmed, 1.0, baked_room) * dir_mod;
        if enhanced && (params.flags & (OPAQUE_WATER | WATER | SHORE_WATER | ON_TOP)) == 0u {
            lin = apply_dark_room_lift(lin, geom_normal, raw_has_normal, ao_lin);
        }
        baked_linear_hdr = max(lin - vec3<f32>(1.0), vec3<f32>(0.0));
        baked = encode_22(min(lin, vec3<f32>(1.0)));
    } else {
        var lm_rgb = lightmap;
@if(ENHANCED_LIGHTING) {
@if(HAS_DIR_LIGHTMAP_TEX) {
        if pbr_on && dir_mod != 1.0 {
            lm_rgb = encode_22(decode_22(lightmap) * dir_mod);
        }
}
        if enhanced && !baked_room && (params.flags & ROOM) != 0u
            && (params.flags & HAS_LIGHTMAP) != 0u
            && (params.flags & OPAQUE_WATER) == 0u
        {
            let sky_lum = dot(params.fog_color.rgb, LUMA);
            let outdoor = select(0.0, smoothstep(0.24, 0.54, sky_lum), (params.flags & FOG) != 0u);
            if outdoor > 0.001 {
                let lm_luma = dot(lm_rgb, LUMA);
                let shadow_t = 1.0 - smoothstep(0.02, 0.22, lm_luma);
                let hemi = select(0.75, 0.55 + 0.45 * clamp(geom_normal.y * 0.5 + 0.5, 0.0, 1.0), raw_has_normal);
                let sky_fill = mix(params.world_ambient.rgb, params.fog_color.rgb, 0.50) * (0.18 * outdoor * hemi);
                lm_rgb = min(lm_rgb + sky_fill * shadow_t, vec3<f32>(1.0));
            }
        }
}
        baked = lm_rgb * mix(vec3<f32>(1.0), room_kept, LIGHTMAP_OCCLUDED)
            * select(dimmed, BAKED_GAIN, baked_room);
        if enhanced && (params.flags & (OPAQUE_WATER | WATER | SHORE_WATER | ON_TOP)) == 0u && dark_room_light() > 0.001 {
            let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
            let lifted = apply_dark_room_lift(decode_22(baked), geom_normal, raw_has_normal, ao_lin);
            baked = encode_22(min(lifted, vec3<f32>(1.0)));
        }
    }
} @else {
    let baked_room = false;
    let is_linear_lm = false;
    let baked = vec3<f32>(0.0);
    let baked_linear_hdr = vec3<f32>(0.0);
}
    // Under the trial a surface without a lightmap keeps half of its own
    // glow where its texture is dull. Many doors glow at full white in place
    // of baked light, and they darken with the room. A bright texel, such as
    // a lamp's tube or a screen, keeps all of its glow.
    // Under the baked trial a door glows no more than the room around it
    // is lit: the probes hold the baked lightmaps' light where it stands. A
    // door kept half of its glow in a room that the bake left dark, and the
    // owner said of it on 18 November 2026: "the doors are too bright
    // compared to the surrounding door frame and wall".
    var dull = dimmed;
@if(!ROOM_SURFACE) {
    if baked_trial && (params.flags & PROBED) != 0u && (params.flags & ROOM) == 0u {
        let around = probe_light(mesh_owner(in.instance_index), vec3<f32>(0.0));
        if around.w > 0.5 {
            dull = min(dimmed, max(GLOW_BY_ROOM * BAKED_GAIN * dot(around.rgb, LUMA), 0.22));
        }
    }
}
    let dull_glow = self_lit * mix(dull, 1.0, smoothstep(0.6, 0.9, max3(texel.rgb)));
    // A lightmapped surface starts from its baked light plus its own glow;
    // anything else from full light. An unlit surface keeps this as it is.
    var lighting = vec3<f32>(1.0);
    if (params.flags & HAS_LIGHTMAP) != 0u {
        lighting = min(vec3<f32>(1.0), self_lit + baked);
    } else if (params.flags & ROOM) != 0u && trial {
        // Under the trial a room's surface with no lightmap keeps half of
        // its light too, as a lightmapped one does. Under the baked trial
        // one that `DARK_UNLIT` marks keeps `BAKED_UNLIT_LIGHT`.
        // Its bright texels, a strip's tubes, keep full light.
        let dark_kept = mix(BAKED_UNLIT_LIGHT, 1.0, smoothstep(0.6, 0.9, max3(texel.rgb)));
        var unlit_kept = vec3<f32>(select(dimmed, dark_kept,
            baked_trial && (params.flags & DARK_UNLIT) != 0u));
        if enhanced && (params.flags & (OPAQUE_WATER | WATER | SHORE_WATER | ON_TOP)) == 0u && dark_room_light() > 0.001 {
            let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
            let lifted = apply_dark_room_lift(decode_22(unlit_kept), geom_normal, raw_has_normal, ao_lin);
            unlit_kept = encode_22(min(lifted, vec3<f32>(1.0)));
        }
        lighting = min(vec3<f32>(1.0), dull_glow + unlit_kept);
    }
    // The characters whose shadows may fall on this fragment.
@if(SHADOWED_SURFACE) {
    var near = no_casters();
} @else {
    let near = no_casters();
}
    // Under Enhanced lighting, what a fight's lights give this fragment.
    // It is added to the finished colour as linear light (below). Under
    // Classic lighting it stays at nothing.
    var fight_added = vec3<f32>(0.0);
    var fused_fight_spec = vec3<f32>(0.0);
    let legacy_fight_shiny = select(0.0, 1.0 - texel.a, !pbr_on && (params.flags & ENVMAP) != 0u);
    let want_fight_spec = enhanced
        && (params.flags & (WATER | OPAQUE_WATER)) == 0u
        && raw_has_normal
        && (pbr_on || legacy_fight_shiny > 0.0);
    var baked_over = vec3<f32>(0.0);
    var hybrid_over = vec3<f32>(0.0);
    // How much of a room's baked light the characters' and placeables'
    // shadows leave at this surface.
    var unshadowed = 1.0;
    var fitted_kept = 1.0;
@if(SHADOWED_SURFACE) {
    var run_room_shadow = (params.flags & SHADOWED) != 0u;
} @else {
    var run_room_shadow = false;
}
@if(!ROOM_SURFACE) {
    // Under `KJK_PROBES=only`, a probed model's probe light, shown alone in
    // place of the colour (its w then 1).
    var probe_only = vec4<f32>(0.0);
    // Under `KJK_MODEL_LIGHT` the parts of a model's light, as the baked
    // trial adds them (below): its own glow, the probes' light (from above
    // and from the sides) and the lamps'. `term_floor` is the least probe
    // light (`PROBE_FLOOR`).
    var term_glow = vec3<f32>(0.0);
    var term_above = vec3<f32>(0.0);
    var term_sides = vec3<f32>(0.0);
    var term_lamps = vec3<f32>(0.0);
    var term_floor = vec3<f32>(0.0);
    var term_fitted = vec3<f32>(0.0);
    var has_term_fitted = false;
    if (params.flags & UNLIT) == 0u {
        run_room_shadow = false;
        // Fixed-function lighting, per fragment: an ambient sum, which the
        // material's ambient colour scales, and a diffuse sum, which its
        // diffuse colour scales, starting from the surface's own glow.
        let is_static = (params.flags & STATIC) != 0u;
        let enhanced_room_foliage = enhanced
            && (params.flags & ROOM) != 0u
            && (params.flags & PUNCH_THROUGH) != 0u
            && (params.flags & HAS_LIGHTMAP) == 0u
            && (params.flags & DARK_UNLIT) == 0u;
        let even = (params.flags & EVEN_LIGHT) != 0u;
        // What scales the ambient sum: the material's ambient colour, or
        // nothing on a surface lit evenly.
        let ambient_colour = select(params.ambient.rgb, vec3<f32>(1.0), even);
        var ambient_sum = vec3<f32>(0.0);
        var diffuse_sum = self_lit;
        // Whether the light probes gave this mesh the room's light.
        var from_probes = false;
        let normal = shade_normal;
        let has_normal = raw_has_normal;
        // Under the baked trial a placeable's mesh that the bake lit takes the light
        // the bake gave each of its vertices, in place of the probes' light
        // (`placeable_light.rs`). It is stored as the lightmaps are, and it
        // takes the same share of the occlusion. The material's ambient
        // colour does not scale it, as it does not scale a lightmap.
        var vertex_lit = false;
@if(VERTEX_COLORS) {
        vertex_lit = enhanced && baked_trial && (params.flags & VERTEX_LIGHT) != 0u;
}
        let owner = mesh_owner(in.instance_index);
        let hybrid_probe = enhanced && baked_trial && !vertex_lit
            && (params.flags & HAS_LIGHTMAP) == 0u
            && (params.flags & PROBED) != 0u
            && probe_is_hybrid(owner);
        var indirect_lin = vec3<f32>(0.0);
        var indirect_raw = vec3<f32>(0.0);
        var hybrid_ao = vec3<f32>(1.0);
        if (params.flags & HAS_LIGHTMAP) != 0u {
            diffuse_sum = self_lit + baked;
        } else if vertex_lit {
@if(VERTEX_COLORS) {
            ambient_sum = in.color.rgb * mix(vec3<f32>(1.0), room_kept, LIGHTMAP_OCCLUDED);
            if enhanced && dark_room_light() > 0.001 {
                let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
                let lifted = apply_dark_room_lift(decode_22(ambient_sum), normal, has_normal, ao_lin);
                ambient_sum = encode_22(min(lifted, vec3<f32>(1.0)));
            }
}
            from_probes = true;
        } else if hybrid_probe {
            let probe_n = select(vec3<f32>(0.0), normal, has_normal);
            indirect_raw = probe_indirect_linear(owner, probe_n);
@if(RAY_QUERIES) {
            if linear_output
                && (lights.enhanced & RT_DIRECT_BIT) != 0u
                && (lights.enhanced & RT_GI_BIT) != 0u
                && (ddgi.header.near_origin_flags.w & 1) != 0
            {
                let char_ddgi = ddgi_sample(in.world_position.xyz, select(vec3<f32>(0.0, 1.0, 0.0), normal, has_normal), view_dir, false);
                let gi_strength = ddgi.header.bounce_params.z;
                indirect_raw = mix(indirect_raw * gi_strength, char_ddgi.rgb, char_ddgi.w);
            }
}
            if probe_list.sun_way.w > 0.5 {
                let hemi = select(0.75, 0.55 + 0.45 * clamp(normal.y * 0.5 + 0.5, 0.0, 1.0), has_normal);
                let sky_floor = max(decode_22(params.world_ambient.rgb), decode_22(params.fog_color.rgb) * 0.35);
                indirect_raw = max(indirect_raw, sky_floor * (0.45 * hemi));
            }
            hybrid_ao = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
            if dark_room_light() > 0.001 {
                indirect_raw = apply_dark_room_lift(indirect_raw, normal, has_normal, hybrid_ao);
            }
            indirect_lin = indirect_raw * ambient_colour * hybrid_ao;
            from_probes = true;
            if probe_list.mode == 1u {
                probe_only = vec4<f32>(encode_22(min(indirect_raw, vec3<f32>(1.0))), 1.0);
            }
        } else if !is_static || enhanced_room_foliage {
            // The area's ambient lights a moving mesh (a creature, a
            // placeable) that has no baked light of its own. Under Enhanced
            // lighting a model of an area takes the light probes' light of
            // where it stands instead, which the lightmaps hold without its
            // lamps (`light_probes.rs`), never below `PROBE_FLOOR` of the
            // flat ambient.
            var area_ambient = params.world_ambient.rgb;
            if enhanced && (params.flags & PROBED) != 0u {
                let probed = probe_light(owner, select(vec3<f32>(0.0), normal, has_normal));
                if probed.w > 0.5 {
                    // Under the baked trial the probes' light is doubled
                    // (below), and the least light is meant after it.
                    let least = select(PROBE_FLOOR, PROBE_FLOOR / BAKED_GAIN_PROBES, baked_trial);
                    area_ambient = max(probed.rgb, params.world_ambient.rgb * least);
                    from_probes = true;
                    if probe_list.mode == 1u {
                        probe_only = vec4<f32>(probed.rgb, 1.0);
                    }
                }
            }
@if(RAY_QUERIES) {
            if linear_output
                && (lights.enhanced & RT_DIRECT_BIT) != 0u
                && (lights.enhanced & RT_GI_BIT) != 0u
                && (ddgi.header.near_origin_flags.w & 1) != 0
            {
                let char_ddgi = ddgi_sample(in.world_position.xyz, select(vec3<f32>(0.0, 1.0, 0.0), normal, has_normal), view_dir, false);
                let gi_strength = ddgi.header.bounce_params.z;
                let amb_lin = mix(decode_22(area_ambient) * gi_strength, char_ddgi.rgb, char_ddgi.w);
                area_ambient = encode_22(min(amb_lin, vec3<f32>(1.0)));
            }
}
            if enhanced && dark_room_light() > 0.001 {
                let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
                let lifted = apply_dark_room_lift(decode_22(area_ambient), normal, has_normal, ao_lin);
                area_ambient = encode_22(min(lifted, vec3<f32>(1.0)));
            }
            ambient_sum = ambient_sum + ambient_colour * area_ambient * room_kept;
        }
        let fight_normal = select(vec3<f32>(0.0, 1.0, 0.0), shade_normal, has_normal);
        // The normal a shadow ray starts off along: geometric normal on a mesh with
        // normals, none on a mesh without normals.
        let surface_normal = select(vec3<f32>(0.0), geom_normal, has_normal);
        let position = in.world_position.xyz;
        // The fight's lights are summed apart and added the way a room adds
        // them (below).
        var fight = vec3<f32>(0.0);
        // Under the baked trial a model that the probes light takes the
        // bake's light from them: the fitted lights, the sun and the sky.
        // The game's ambient-only lamps stand for that light, so they are
        // left out, and so are the fitted lights. In unk_m44ac a lamp with a
        // reach of 5000 metres lit every model alike, in sun and in shade,
        // and the fitted lights lit the corner's cylinders a second time.
        // The owner said on 21 November 2026: "plasteel cylinders a bit too
        // evenly illuminated by corner light".
        let probed_bake = baked_trial && from_probes;
        // A prop whose lightmap stands in for the room's light, as a room's
        // lightmap does (`project_props`: a Jedi Academy prop lit by its
        // level's light grid, or by the bake). It takes the light a room's
        // surface takes, and no more. The lamps of the list and the area's
        // sun are in that lightmap already, or are not in the room's, so
        // they are left out. Under a bake the fitted lights are in it too.
        // A fight's lights (a blade, a bolt) still light it. The owner saw
        // the rocks' faces toward a lamp lit twice under a bake (24 November
        // 2026).
        let stands_in = (params.flags & HAS_LIGHTMAP) != 0u && (params.flags & ROOM_LIGHTMAP) != 0u
            && (params.flags & ROOM) == 0u;
        // Whether a light reaches a mesh is judged once for the whole mesh,
        // from its origin, so a creature is lit or not as one piece. The
        // light then fades out over the last tenth of its radius. (The
        // Endar Spire's storage box: the owner's screenshot reads (61, 71,
        // 98), this rule (56, 65, 89), a cut-off at the radius from each
        // fragment (143, 148, 171).)
        let origin = get_world_from_local(in.instance_index)[3].xyz;
        // The characters whose shadows fall here, leaving out the mesh's
        // own character.
@if(!TRANSPARENT_SURFACE) {
@if(SHADOWED_SURFACE) {
        if (params.flags & SHADOWED) != 0u {
            var near_owner = owner;
            if near_owner == NO_OWNER {
                near_owner = untagged_owner(origin);
            }
            near = near_casters(position, select(vec3<f32>(0.0), normal, has_normal), VIS_ROOMS, near_owner);
        }
}
}
        // A room's mesh without a lightmap is lit here too, and takes a
        // fight's lights the way the rest of its room does (below).
        let room = (params.flags & ROOM) != 0u;
        if !room {
            let res = combat_lights_fused(
                position,
                fight_normal,
                geom_normal,
                shade_normal,
                has_normal,
                view_dir,
                pbr_on,
                pbr.roughness,
                pbr.f0,
                legacy_fight_shiny,
                want_fight_spec,
                VIS_ROOMS,
                false,
                is_static && !enhanced_room_foliage,
                near,
                in.position.xy,
            );
            fight = res.lit;
            fused_fight_spec = res.spec;
        }
@if(TILED_LIGHTS) {
        let skip_non_combat = hybrid_probe
            || (vertex_lit && (params.flags & VERTEX_LIGHT_ALONE) != 0u)
            || (probed_bake && probe_list.lamps_off != 0u);
        if !skip_non_combat {
            var nmask = lights.light_masks.y;
            if is_static && !enhanced_room_foliage {
                nmask = nmask & lights.light_masks.z;
            }
            if probed_bake {
                nmask = nmask & lights.light_masks.w;
            }
            while nmask != 0u {
                let i = countTrailingZeros(nmask);
                nmask = nmask & (nmask - 1u);
                let light = light_at(i);
                let at = light.position_radius.xyz;
                let radius = light.position_radius.w;
                let to_origin = at - origin;
                let origin_d2 = dot(to_origin, to_origin);
                if origin_d2 >= radius * radius {
                    continue;
                }
                let reach = 1.0 - smoothstep(0.9 * radius, radius, sqrt(origin_d2));
                if reach <= 0.0 {
                    continue;
                }
                let to_light = at - position;
                let distance = length(to_light);
                let direction = to_light / max(1e-4, distance);
                let facing = select(max(0.0, dot(normal, direction)), 1.0, even);
                let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
                let strength = lamp_strength(reach * light.color_multiplier.w * falloff, room) * light.color_multiplier.rgb;
                if light.kind.x != 0u {
                    ambient_sum = ambient_sum + strength * ambient_colour;
                } else {
                    var kept = 1.0;
@if(!TRANSPARENT_SURFACE) {
                    if facing > 0.0 {
                        kept = light_visibility(i, light, position, surface_normal, near);
                    }
}
                    diffuse_sum = diffuse_sum + ((strength * facing) * kept) * params.diffuse.rgb;
                }
            }
        }
} @else {
        for (var i = 0u; i < light_count(); i++) {
            let light = light_at(i);
            if light.kind.z == LIGHT_COMBAT {
                continue;
            }
            // A static mesh takes only the lights meant for everything,
            // except un-lightmapped outdoor room foliage under Enhanced lighting.
            if is_static && !enhanced_room_foliage && light.kind.y != LIGHT_DYNAMIC_TYPE_ALL {
                continue;
            }
            if hybrid_probe {
                continue;
            }
            if (probed_bake && light.kind.x != 0u) || stands_in {
                continue;
            }
            if vertex_lit && (params.flags & VERTEX_LIGHT_ALONE) != 0u {
                continue;
            }
            if probed_bake && probe_list.lamps_off != 0u {
                continue;
            }
            let at = light.position_radius.xyz;
            let radius = light.position_radius.w;
            let to_light = at - position;
            let distance = length(to_light);
            let reach = 1.0 - smoothstep(0.9 * radius, radius, length(at - origin));
            if reach <= 0.0 {
                continue;
            }
            // The fragment's own distance sets only the falloff and the
            // direction: there is no cut-off but the reach above.
            let direction = to_light / max(1e-4, distance);
            let facing = select(max(0.0, dot(normal, direction)), 1.0, even);
            let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
            let strength = lamp_strength(reach * light.color_multiplier.w * falloff, room) * light.color_multiplier.rgb;
            if light.kind.x != 0u {
                // A light that only brightens the ambient: no direction.
                ambient_sum = ambient_sum + strength * ambient_colour;
            } else {
                // Another character's shadow keeps this light off the side
                // that faces it.
                var kept = 1.0;
@if(!TRANSPARENT_SURFACE) {
                if facing > 0.0 {
                    kept = light_visibility(i, light, position, surface_normal, near);
                }
}
                diffuse_sum = diffuse_sum + ((strength * facing) * kept) * params.diffuse.rgb;
            }
        }
}
@if(FITTED_LIGHTS) {
        // The area's light fittings light it as they light the rooms (only under fitted-light trials).
        if trial && !probed_bake && !(stands_in && baked_trial) {
            var char_gain = 1.0;
            if (lights.enhanced & RT_DIRECT_BIT) != 0u {
                let char_room = select(
                    mesh_room(in.instance_index),
                    min(u32(probe_hybrid_meta(owner).w + 0.5), VIS_ROOMS),
                    (params.flags & PROBED) != 0u,
                );
                char_gain = fitted_room_scale(char_room);
            }
            let fitted_res = fitted_lights(position, fight_normal, fight_normal, surface_normal, has_normal, VIS_ROOMS, no_casters(), 1.0, 1.0, COMBAT_WRAP, false, pbr_on && has_normal, true, view_dir, pbr.roughness, pbr.f0);
            fight = fight + fitted_res.lit * (params.diffuse.rgb * char_gain);
            if pbr_on {
                pbr_spec = pbr_spec + fitted_res.spec * char_gain;
            }
        }
}
        if hybrid_probe {
            // Phase 3 Hybrid Character Lighting: linear indirect 3D probes +
            // live direct fitted lights & twin suns with zero wraparound.
            let hybrid_meta = probe_hybrid_meta(owner);
            let direct_scale = hybrid_meta.x;
            let sun1_vis = hybrid_meta.y;
            let sun2_vis = hybrid_meta.z;
            let model_room = min(u32(hybrid_meta.w + 0.5), VIS_ROOMS);
            var direct_lin = vec3<f32>(0.0);
            var incident_direct = vec3<f32>(0.0);
@if(FITTED_LIGHTS) {
            let s_lit = select(1.0, 0.0, probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5);
            let fitted_res = fitted_lights(
                position,
                fight_normal,
                fight_normal,
                surface_normal,
                has_normal,
                model_room,
                near,
                s_lit,
                s_lit,
                0.0,
                true,
                pbr_on && has_normal,
                true,
                view_dir,
                pbr.roughness,
                pbr.f0,
            );
            let fitted_direct = fitted_res.lit * direct_scale;
            if pbr_on {
                pbr_spec = pbr_spec + fitted_res.spec * direct_scale;
            }
            var sun_direct = vec3<f32>(0.0);
            if probe_list.sun_way.w > 0.5 && sun1_vis > 0.0 {
                let s1_face = select(1.0, max(0.0, dot(normal, probe_list.sun_way.xyz)), has_normal);
                var s1_shadow = 1.0;
                if near.count != 0u && s1_face > 0.0 {
                    s1_shadow = fitted_visibility(position, surface_normal, probe_list.sun_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), false);
                }
                sun_direct = sun_direct + probe_list.sun_colour.rgb * (s1_face * sun1_vis * s1_shadow);
                if pbr_on && has_normal {
                    pbr_spec = pbr_spec + probe_list.sun_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * (sun1_vis * s1_shadow);
                }
            }
            if probe_list.sun2_way.w > 0.5 && sun2_vis > 0.0 {
                let s2_face = select(1.0, max(0.0, dot(normal, probe_list.sun2_way.xyz)), has_normal);
                var s2_shadow = 1.0;
                if near.count != 0u && s2_face > 0.0 {
                    s2_shadow = fitted_visibility(position, surface_normal, probe_list.sun2_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), false);
                }
                sun_direct = sun_direct + probe_list.sun2_colour.rgb * (s2_face * sun2_vis * s2_shadow);
                if pbr_on && has_normal {
                    pbr_spec = pbr_spec + probe_list.sun2_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * (sun2_vis * s2_shadow);
                }
            }
            incident_direct = fitted_direct + sun_direct;
            direct_lin = incident_direct * params.diffuse.rgb;
}
            let local_luma = dot(indirect_raw * hybrid_ao + incident_direct, LUMA);
            let hybrid_dull = min(1.0, pow(max(local_luma, 0.0), 1.0 / 2.2) * 1.25);
            let hybrid_self = self_lit * mix(hybrid_dull, 1.0, smoothstep(0.6, 0.9, max3(texel.rgb)));
            let hybrid_lin = decode_22(hybrid_self) + indirect_lin + direct_lin;
            lighting = encode_22(min(hybrid_lin, vec3<f32>(1.0)));
            hybrid_over = max(hybrid_lin - vec3<f32>(1.0), vec3<f32>(0.0));
            if probe_list.mode >= TERM_WHOLE {
                has_term_fitted = true;
                term_glow = hybrid_self;
                term_above = encode_22(min(indirect_lin, vec3<f32>(1.0)));
                term_fitted = encode_22(min(direct_lin, vec3<f32>(1.0)));
            }
        } else {
            // The diffuse sum never goes below black; the total stops at full.
            lighting = min(vec3<f32>(1.0), ambient_sum + max(vec3<f32>(0.0), diffuse_sum));
            if trial {
                // Under the trial a placeable, a door or a creature keeps half of
                // the light that the area's ambient and lamps give it, as a
                // room keeps half of its baked light. A lightmapped surface keeps
                // its own glow, and its baked light is halved already. Any other
                // surface keeps half of its own glow where its texture is dull
                // (`dull_glow`).
                var own = self_lit;
                var kept = dull_glow;
                if (params.flags & HAS_LIGHTMAP) != 0u {
                    own = self_lit + baked;
                    kept = own;
                }
                let lamps = min(vec3<f32>(1.0), ambient_sum + max(vec3<f32>(0.0), diffuse_sum - own));
                lighting = min(vec3<f32>(1.0), kept + lamps * dimmed);
                if baked_trial && from_probes {
                    // Under the baked trial the probes hold the baked lightmaps'
                    // light, the sun's and the sky's with it, so a character
                    // keeps all of it. Only the lamps' light is halved. The
                    // owner walked the Dantooine enclave's bake on 18 November
                    // 2026 and said: "all npcs are very dark".
                    lighting = min(vec3<f32>(1.0), kept + ambient_sum * BAKED_GAIN_PROBES
                        + max(vec3<f32>(0.0), diffuse_sum - own) * dimmed);
                    if probe_list.mode >= TERM_WHOLE {
                        let towards = select(vec3<f32>(0.0), normal, has_normal);
                        let scale = ambient_colour * room_kept * BAKED_GAIN_PROBES;
                        let probed = probe_light(owner, towards).rgb;
                        let above = probe_light_above(owner, towards);
                        term_glow = kept;
                        term_above = above * scale;
                        term_sides = (probed - above) * scale;
                        if vertex_lit {
                            // The baked light counts as the probes' light, all
                            // of it on the sides.
                            term_above = vec3<f32>(0.0);
                            term_sides = ambient_sum * BAKED_GAIN_PROBES;
                        }
                        term_lamps = max(vec3<f32>(0.0), diffuse_sum - own) * dimmed;
                        term_floor = params.world_ambient.rgb * (PROBE_FLOOR / BAKED_GAIN_PROBES) * scale;
                    }
                } else if baked_trial && (params.flags & PROBED) != 0u {
                    // A model that no probe is near keeps all of the area's
                    // ambient and lamps, as it does today. The rooms show
                    // their bake whole, so nothing is left to match by halving
                    // it. A race track has no walkable floor and so no probe
                    // near its swoop bike. The owner said on 20 November 2026:
                    // "the swoop vehicle in the racing minigames is very dark".
                    lighting = min(vec3<f32>(1.0), kept + lamps);
                }
            }
        }
        if enhanced {
            fight_added = fight * FIGHT_GAIN_ENHANCED;
        } else {
            let headroom = 1.0 - dot(lighting, LUMA);
            lighting = add_fight_light(lighting, fight * FIGHT_GAIN * headroom);
        }
    }
}
@if(!TRANSPARENT_SURFACE) {
@if(SHADOWED_SURFACE) {
    if run_room_shadow {
        // A room's light is baked, so a shadow takes the blocked lights'
        // share of it. A mesh without normals (some rooms' walls) takes no
        // shadow. A fight's light is shadowed where it is added (below).
        let normal = select(vec3<f32>(0.0), geom_normal, raw_has_normal);
        near = near_casters(in.world_position.xyz, normal, mesh_room(in.instance_index), NO_OWNER);
        var shaded = lighting;
        if raw_has_normal {
            let room = mesh_room(in.instance_index);
            // Under the baked trial a room's lightmap holds, as its alpha,
            // the share of the area's suns that reaches the texel
            // (`detail_bake`'s `write_sets`).
            let sunlit = select(1.0, lightmap_texel.a, baked_room);
            shaded = room_shadow(in.world_position.xyz, geom_normal, room, lighting, near, sunlit, baked_room);
        }
        if shadows.debug == 2u {
            return vec4<f32>(shaded, 1.0);
        }
        // `KJK_SHADOW_DEBUG=3` and 4: the rooms show the tile atlas's
        // characters' layer or its placeables' over the screen, black where
        // a tile holds a caster.
        if shadows.debug == 3u || shadows.debug == 4u {
            let uv = in.position.xy / view.viewport.zw;
            let layer = i32(shadows.debug - 3u);
            return vec4<f32>(vec3<f32>(textureSampleCompareLevel(tile_atlas, tile_sampler, uv, layer, 0.9999)), 1.0);
        }
        if shadows.debug != 0u && !trial {
            return vec4<f32>(vec3<f32>(dot(shaded, LUMA) / max(dot(lighting, LUMA), 1e-4)), 1.0);
        }
        // The area's light fittings lose as much to these shadows as the
        // baked light does (below). With none of the baked light kept
        // (`KJK_SHADOW_DEBUG=9`, the level editor's Lamps only) there is no
        // share to take, and the fittings keep all of theirs.
        unshadowed = select(
            saturate(dot(shaded, LUMA) / max(dot(lighting, LUMA), 1e-4)),
            1.0,
            shadows.debug == 9u,
        );
        lighting = shaded;
    }
}
}
    // A fight's lights on a room's baked light: a bolt's pool on the floor,
    // a blade's glow on the walls, a deflection's flash.
    // They add as much as the baked light leaves room for: a pool shows in
    // a dark corridor, a lit hall only warms, never washes out to white.
@if(!TRANSPARENT_SURFACE) {
    if (params.flags & ROOM) != 0u {
        let room = mesh_room(in.instance_index);
        let has_normal = raw_has_normal;
        let combat_n = select(vec3<f32>(0.0, 0.0, 1.0), select(geom_normal, shade_normal, pbr_on), has_normal);
        let combat_res = combat_lights_fused(
            in.world_position.xyz,
            combat_n,
            geom_normal,
            shade_normal,
            has_normal,
            view_dir,
            pbr_on,
            pbr.roughness,
            pbr.f0,
            legacy_fight_shiny,
            want_fight_spec,
            room,
            true,
            false,
            near,
            in.position.xy,
        );
        var fight = combat_res.lit;
        fused_fight_spec = combat_res.spec;
        let fitted_normal = select(vec3<f32>(0.0, 0.0, 1.0), geom_normal, has_normal);
        let spec_normal = select(fitted_normal, shade_normal, pbr_on && has_normal);
        // A room's surface with a baked lightmap holds the fitted lights'
        // light already.
        // The fittings' own shadows of the characters and placeables near.
@if(FITTED_LIGHTS) {
        let surf_normal = select(vec3<f32>(0.0), fitted_normal, has_normal);
        if trial && !baked_room {
            let fitted_res = fitted_lights(in.world_position.xyz, spec_normal, spec_normal, surf_normal, has_normal, room, near, 1.0, 1.0, COMBAT_WRAP, false, pbr_on && has_normal, true, view_dir, pbr.roughness, pbr.f0);
            fight = fight + fitted_res.lit * unshadowed;
            if pbr_on && !is_room_emissive {
                pbr_spec = pbr_spec + fitted_res.spec * unshadowed;
            }
        } else if baked_room {
            let do_shadow = near.count != 0u;
            let base_baked_lin = decode_22(min(baked, vec3<f32>(1.0)) * unshadowed)
                + baked_linear_hdr * unshadowed;
            let want_spec = pbr_on && has_normal && !is_room_emissive
                && dot(base_baked_lin, LUMA) * 1.6 > 0.01;
            if do_shadow || want_spec {
                // The bake holds the fittings' light and static placeables' shadows,
                // so only dynamic character casters shadow the fitted lights here.
                let room_sunlit = select(0.0, lightmap_texel.a, do_shadow && probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5);
                var room_near = no_casters();
                if do_shadow {
                    room_near = characters_only(near);
                }
                let given = fitted_lights(in.world_position.xyz, fitted_normal, spec_normal, surf_normal, has_normal, room, room_near, room_sunlit, 0.0, COMBAT_WRAP, false, want_spec, false, view_dir, pbr.roughness, pbr.f0);
                if do_shadow {
                    // Where no fitting reaches, nothing is blocked.
                    let whole = dot(given.whole, LUMA);
                    if whole > 1e-4 {
                        let share = saturate(dot(given.lit, LUMA) / whole);
                        fitted_kept = mix(FITTED_BOUNCE, 1.0, share);
                    }
                    lighting = lighting * fitted_kept;
                }
                if want_spec {
                    let baked_ext_lin = decode_22(min(baked, vec3<f32>(1.0)) * (unshadowed * fitted_kept))
                        + baked_linear_hdr * (unshadowed * fitted_kept);
                    let room_spec_vis = clamp(dot(baked_ext_lin, LUMA) * 1.6, 0.0, 1.35);
                    if room_spec_vis > 0.01 {
                        pbr_spec = pbr_spec + given.spec * room_spec_vis;
                    }
                }
            }
        }
}
        if baked_room && pbr_on && has_normal {
            let sun_vis = lightmap_texel.a * unshadowed * fitted_kept;
            if sun_vis > 0.01 && probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5 {
                pbr_spec = pbr_spec + probe_list.sun_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * sun_vis;
            }
            if sun_vis > 0.01 && probe_list.sun2_way.w > 0.5 && probe_list.sun_curve.w < 0.5 {
                pbr_spec = pbr_spec + probe_list.sun2_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * sun_vis;
            }
            if !is_room_emissive && (params.flags & HAS_DIR_LIGHTMAP) != 0u && dir_str > 0.01 {
                let dir_baked = (decode_22(baked) + baked_linear_hdr) * (dir_str * 0.35 * unshadowed * fitted_kept);
                pbr_spec = pbr_spec + ggx_spec(shade_normal, view_dir, dom_dir, max(pbr.roughness, 0.28), pbr.f0) * dir_baked;
            }
        }
        if enhanced {
            fight_added = fight * FIGHT_GAIN_ENHANCED;
            // The baked level above 1 is added as linear light, as the
            // live fitted lights add theirs. The level up to 1 is in
            // `lighting`, which stops at 1.
            if baked_room {
                // A glowing surface's own glow is not part of it: a lamp's
                // tube shows as bright as it does under the live lights.
                if linear_output {
                    if is_linear_lm {
                        if max3(baked_linear_hdr) > 0.0 {
                            let over_unshadowed = select(pow(max(unshadowed, 0.0), 2.2), 1.0, unshadowed >= 0.9999);
                            baked_over = baked_linear_hdr * (over_unshadowed * fitted_kept);
                        }
                    } else if max3(baked) > 1.0 {
                        let over_lin = decode_22(max(baked, vec3<f32>(1.0))) - vec3<f32>(1.0);
                        baked_over = over_lin * (unshadowed * fitted_kept);
                    }
                } else {
                    var over = vec3<f32>(0.0);
                    if is_linear_lm {
                        over = baked_linear_hdr * (unshadowed * fitted_kept);
                    } else if max3(baked) > 1.0 {
                        over = (decode(max(baked, vec3<f32>(1.0))) - vec3<f32>(1.0)) * (unshadowed * fitted_kept);
                    }
                    if max3(over) > 0.0 {
                        fight_added = encode(decode(fight_added) + over);
                    }
                }
            }
        } else {
            let headroom = 1.0 - dot(lighting, LUMA);
            lighting = add_fight_light(lighting, fight * FIGHT_GAIN * headroom);
        }
    }
}
@if(ENHANCED_LIGHTING) {
@if(TRANSPARENT_SURFACE) {
    // Transparent room surfaces skip the opaque combat loop above, so compute
    // their combat specular here before `near` goes out of scope.
    var pre_fight_spec = fused_fight_spec;
    if (params.flags & ROOM) != 0u && want_fight_spec && lights.combat_count != 0u {
        let room = mesh_room(in.instance_index);
        if pbr_on {
            pre_fight_spec = fight_highlights_pbr(in.world_position.xyz, shade_normal, geom_normal, view_dir, pbr.roughness, pbr.f0, room, near, in.position.xy);
        } else {
            pre_fight_spec = fight_highlights(in.world_position.xyz, in.world_normal, room, near, in.position.xy) * legacy_fight_shiny;
        }
    }
}
}
    // A lightning flash lights everything near it, rooms too, which the
    // light list leaves to their lightmaps (EXE-NOTES `LIGHTNING_LIGHT`).
    // Fixed function's light sum stops at full: the flash's light (colour
    // keys up to 1 × multiplier 100) shows a surface's own texture, not
    // white.
    // Without a flash nothing here runs: the look is as it was.
    if lights.flash_at.w > 0.0 {
        lighting = min(
            vec3<f32>(1.0),
            lighting + flash(in.world_position.xyz, lights.flash_at, lights.flash_colour.rgb)
        );
    }
    let diffuse_scale = select(1.0, (1.0 - pbr.metalness * 0.72) * pbr.cavity, pbr_on);
    var colour = lighting * base.rgb;
    var env_shine = vec3<f32>(0.0);
    var has_env_shine = false;
    if (params.flags & ENVMAP) != 0u {
        // Reflection mapping as KOTOR sets it up, done per fragment: the
        // direction from the eye to the point, mirrored about the surface
        // normal, picks the cube map's texel in the game's world (z up), not
        // the eye's: its executable turns the eye-space reflection by the
        // camera's orientation (a texture matrix). So a floor mirrors the
        // part of its cube map above the horizon, as high as the eye looks
        // down. The base texture's alpha masks the shine (one minus it
        // weighs the cube's colour, added to the lit texel): an opaque
        // texel has none.
        let incident = safe_normalize(in.world_position.xyz - view.world_position, vec3<f32>(0.0, 0.0, -1.0));
        let reflect_n = select(geom_normal, shade_normal, pbr_on && raw_has_normal);
        let mirrored = reflect(incident, reflect_n);
        // Bevy's world (y up) back to the game's (z up).
        let lookup = vec3<f32>(mirrored.x, -mirrored.z, mirrored.y);
        var shine = textureSample(envmap_texture, envmap_sampler, lookup).rgb;
        if (params.flags & SPHERE_ENVMAP) != 0u {
            // A flat env map, sphere-mapped as fixed function does it: the
            // eye-space reflection r picks (r.x, r.y) / m + 1/2, m being
            // 2 |r + (0, 0, 1)|.
            let eye = mat3x3<f32>(
                view.view_from_world[0].xyz,
                view.view_from_world[1].xyz,
                view.view_from_world[2].xyz
            );
            let r = eye * mirrored;
            let m = 2.0 * length(r + vec3<f32>(0.0, 0.0, 1.0));
            let at = r.xy / max(m, 1e-4) + vec2<f32>(0.5);
            shine = textureSample(sphere_texture, sphere_sampler, at).rgb;
        }
        env_shine = shine;
        has_env_shine = true;
        if !pbr_on {
            colour = min(colour + shine * (1.0 - texel.a), vec3<f32>(1.0));
        }
    }
@if(WATER_SURFACE) {
    let water = (params.flags & WATER) != 0u;
    let opaque_water = (params.flags & OPAQUE_WATER) != 0u && enhanced && (lights.enhanced & MODERN_WATER_BIT) != 0u;
    let modern_water = (water && enhanced && (lights.enhanced & MODERN_WATER_BIT) != 0u) || opaque_water;
    var water_alpha = 1.0;
    var water_foam = 0.0;
    if water || opaque_water {
        if modern_water {
            let lit_base = select(base.rgb, lighting * base.rgb, opaque_water && (params.flags & HAS_LIGHTMAP) != 0u);
            let w_res = water_modern(in, uv, dp1, dp2, duv1, duv2, linear_output, lit_base, opaque_water);
            colour = w_res.rgb;
            water_alpha = w_res.alpha;
            water_foam = w_res.foam;
        } else {
            let shine = water_shine(in, uv);
            colour = shine.rgb;
            water_alpha = shine.a;
        }
    }
} @else {
    let water = false;
    let opaque_water = false;
    let modern_water = false;
    let water_alpha = 1.0;
    let water_foam = 0.0;
}
    var contact_vis = 1.0;
@if(ENHANCED_LIGHTING) {
@if(SHADOWED_SURFACE) {
    if enhanced && (lights.enhanced & CONTACT_SHADOWS_BIT) != 0u && !water && !opaque_water
        && probe_list.mode == 0u
        && (params.flags & SHADOWED) != 0u && (params.flags & ON_TOP) == 0u
        && raw_has_normal && !is_room_emissive
    {
@if(SS_OPT) {
        let cs_cam_vec = view.world_position - in.world_position.xyz;
        let tex_glow_keep = 1.0 - smoothstep(0.05, 0.5, max3(self_lit));
        if dot(cs_cam_vec, cs_cam_vec) < 484.0 && tex_glow_keep > 0.01 {
            var cs_dir = vec3<f32>(0.0, 1.0, 0.0);
            var cs_weight = 0.0;
            let is_room = (params.flags & ROOM) != 0u;
            var room_cs_dir = vec3<f32>(0.0, 1.0, 0.0);
            var room_cs_weight = 0.0;
            if baked_room && (params.flags & HAS_DIR_LIGHTMAP) != 0u && dir_str > 0.12 {
                room_cs_dir = dom_dir;
                room_cs_weight = clamp(dir_str * 0.85, 0.32, 0.80);
            } else if is_room {
                room_cs_weight = 0.38;
            }
            let has_baked_sun = probe_list.sun_way.w > 0.5 && (!baked_room || probe_list.sun_curve.w < 0.5);
            if has_baked_sun {
                let sun_t = select(1.0, smoothstep(0.02, 0.28, lightmap_texel.a), baked_room);
                cs_dir = safe_normalize(mix(room_cs_dir, probe_list.sun_way.xyz, sun_t), probe_list.sun_way.xyz);
                cs_weight = mix(room_cs_weight, 0.85, sun_t);
            } else if room_cs_weight > 0.0 {
                cs_dir = room_cs_dir;
                cs_weight = room_cs_weight;
            } else if (params.flags & PROBED) != 0u && !is_room {
                let rl = probe_list.room_lights[min(mesh_owner(in.instance_index), PROBE_SLOTS - 1u)];
                if rl.w > 0.0 && dot(rl.xyz, rl.xyz) > 1e-4 {
                    cs_dir = normalize(rl.xyz);
                    cs_weight = 0.65;
                } else {
                    cs_weight = 0.45;
                }
            }
            let eff_weight = cs_weight * tex_glow_keep;
            if eff_weight > 0.01 && dot(geom_normal, cs_dir) > 0.05 {
                let raw_cs = screen_contact_shadow(in.world_position.xyz, geom_normal, cs_dir, in.position.xy);
                contact_vis = mix(1.0, raw_cs, eff_weight);
            }
        }
} @else {
        var cs_dir = vec3<f32>(0.0, 1.0, 0.0);
        var cs_weight = 0.0;
        let is_room = (params.flags & ROOM) != 0u;
        var room_cs_dir = vec3<f32>(0.0, 1.0, 0.0);
        var room_cs_weight = 0.0;
        if baked_room && (params.flags & HAS_DIR_LIGHTMAP) != 0u && dir_str > 0.12 {
            room_cs_dir = dom_dir;
            room_cs_weight = clamp(dir_str * 0.85, 0.32, 0.80);
        } else if is_room {
            room_cs_weight = 0.38;
        }
        let has_baked_sun = probe_list.sun_way.w > 0.5 && (!baked_room || probe_list.sun_curve.w < 0.5);
        if has_baked_sun {
            let sun_t = select(1.0, smoothstep(0.02, 0.28, lightmap_texel.a), baked_room);
            cs_dir = safe_normalize(mix(room_cs_dir, probe_list.sun_way.xyz, sun_t), probe_list.sun_way.xyz);
            cs_weight = mix(room_cs_weight, 0.85, sun_t);
        } else if room_cs_weight > 0.0 {
            cs_dir = room_cs_dir;
            cs_weight = room_cs_weight;
        } else {
@if(!ROOM_SURFACE) {
            if (params.flags & PROBED) != 0u && !is_room {
                let rl = probe_list.room_lights[min(mesh_owner(in.instance_index), PROBE_SLOTS - 1u)];
                if rl.w > 0.0 && dot(rl.xyz, rl.xyz) > 1e-4 {
                    cs_dir = normalize(rl.xyz);
                    cs_weight = 0.65;
                } else {
                    cs_weight = 0.45;
                }
            }
}
        }
        if cs_weight > 0.01 {
            let raw_cs = screen_contact_shadow(in.world_position.xyz, geom_normal, cs_dir, in.position.xy);
            let tex_glow_keep = 1.0 - smoothstep(0.05, 0.5, max3(self_lit));
            contact_vis = mix(1.0, raw_cs, cs_weight * tex_glow_keep);
        }
}
    }
}
@if(ENHANCED_LIGHTING) {
    // The shadows of the tall plants (`flora_shadow`): the only casters in
    // the sun's shadow map. Its light is there only while an area's flora
    // has layers that cast, on the Ultra path.
    if enhanced && plant_lights.n_directional_lights > 0u && !water && !opaque_water && raw_has_normal {
        let plant_z = (view.view_from_world * vec4<f32>(in.world_position.xyz, 1.0)).z;
        let plant_lit = fetch_directional_shadow(0u, in.world_position, geom_normal, plant_z, in.position.xy);
        // The light's illuminance holds how dark the shadow is at most
        // (`flora_shadow::DARK_SUN`, `DARK_SKY`).
        let plant_dark = clamp(plant_lights.directional_lights[0].color.r, 0.0, 1.0);
        contact_vis = contact_vis * mix(1.0, plant_lit, plant_dark * tex_glow_share(self_lit));
    }
@if(GROUND_LAYERS) {
    // The ground's relief shades its main light: the sun where it
    // reaches, else the baked light's main direction, else the sky
    // straight above, a little to the side.
    // (A rock wall has no floor relief to march: `wall_surface`.)
    if ground_on && pbr_on && raw_has_normal && ground.wall.x < 0.5 {
        var ground_light = vec3<f32>(0.25, 0.94, 0.22);
        if dir_str > 0.12 {
            ground_light = dom_dir;
        }
        if probe_list.sun_way.w > 0.5 {
            ground_light = probe_list.sun_way.xyz;
        }
        contact_vis = contact_vis * ground_shadow(normalize(ground_light));
    }
}
}
@if(HAS_HEIGHT_MAP) {
    // Ultra's ray-traced direct light draws this surface (`rt_direct_sample`).
    var rt_direct_on = false;
@if(RAY_QUERIES) {
    rt_direct_on = enhanced && !water && !opaque_water && linear_output
        && (lights.enhanced & RT_DIRECT_BIT) != 0u
        && (rt_direct.header.dims_flags.z & 1u) != 0u
        && !is_room_emissive
        && (params.flags & ON_TOP) == 0u
        && (params.flags & ROOM) != 0u
        && (params.flags & PROBED) == 0u;
}
    // The height map's raised parts shade the baked light from its main
    // direction: the sun where it reaches, else the directional lightmap's.
    // Under ray-traced direct light, they shade that light's own main
    // direction instead, further down.
    var parallax_vis = 1.0;
    // The height map's own occlusion: its recesses and corners see less of
    // the light around them (`parallax_occlusion`), and less of what they
    // mirror.
    var height_occ = 1.0;
    var height_spec_occ = 1.0;
@if(HAS_HEIGHT_MAP) {
    if enhanced && raw_has_normal && !water && parallax_hit.w > 0.001 {
        let occlusion = parallax_occlusion();
        height_occ = occlusion.x;
        height_spec_occ = mix(1.0, occlusion.y, maps.height_light.w);
        if parallax_can_shadow() && !rt_direct_on {
            var light_dir = dom_dir;
            var light_weight = select(0.0, clamp(dir_str * 1.2, 0.0, 1.0), dir_str > 0.12);
            // The lamps near cast the height map's shadows each from where it
            // hangs. Where they reach, they stand for the baked light's main
            // direction. What they light comes back from the walls around in
            // part (FITTED_BOUNCE), and that part is not shadowed.
            if maps.height_light.y > 0.001 {
                let lamps = parallax_lamp_share(in.world_position.xyz, geom_normal, mesh_room(in.instance_index));
                if lamps.y > 0.5 {
                    light_weight = 0.0;
                    parallax_vis = mix(FITTED_BOUNCE, 1.0, lamps.x);
                }
            }
            if probe_list.sun_way.w > 0.5 {
                let sun_t = select(1.0, smoothstep(0.02, 0.28, lightmap_texel.a), (params.flags & HAS_LIGHTMAP) != 0u);
                light_dir = safe_normalize(mix(light_dir, probe_list.sun_way.xyz, sun_t), probe_list.sun_way.xyz);
                light_weight = mix(light_weight, 1.0, sun_t);
            }
            if light_weight > 0.01 {
                parallax_vis = parallax_vis * mix(1.0, parallax_shadow(light_dir), light_weight);
            }
        }
    }
}
}
    if enhanced && !water && !opaque_water {
        // The colour so far is the games' own, worked out on stored values
        // and stopped at 1. A fight's lights are added to it as linear
        // light, and the sum may pass 1. Their sum is read as a stored
        // level of light. So on a dark surface a pool looks as it does
        // under Classic lighting, and on a lit one it adds as one more
        // light would. A fragment that no fight's light reaches keeps its
        // stored colour bit for bit.
        var extra = vec3<f32>(0.0);
@if(HAS_HEIGHT_MAP) {
        let surface_vis = contact_vis * parallax_vis * height_occ;
        let hdr_over = (baked_over + hybrid_over) * surface_vis;
        pbr_spec = pbr_spec * (contact_vis * parallax_vis * height_spec_occ);
} @else {
        let surface_vis = contact_vis;
        let hdr_over = (baked_over + hybrid_over) * contact_vis;
        pbr_spec = pbr_spec * contact_vis;
}
        if surface_vis < 0.999 {
            let keep_glow = min(self_lit, colour);
            let cs_gamma = pow(max(surface_vis, 1e-4), 1.0 / 2.2);
            colour = keep_glow + (colour - keep_glow) * mix(1.0, cs_gamma, 0.78);
        }
        let combat_diffuse = select(1.0, (1.0 - pbr.metalness * 0.35) * pbr.cavity, pbr_on);
        if linear_output {
            if max3(fight_added) > 0.0 || max3(hdr_over) > 0.0 {
                extra = decode_22(base.rgb) * (combat_diffuse * decode_22(fight_added) + diffuse_scale * hdr_over);
            }
        } else if max3(fight_added) > 0.0 || max3(hybrid_over) > 0.0 {
            extra = decode(base.rgb) * (combat_diffuse * decode(fight_added) + diffuse_scale * hybrid_over);
        }
        if pbr_on && has_env_shine {
            let ndotv = max(dot(shade_normal, view_dir), 0.0);
            let oma = max(1.0 - ndotv, 0.0);
            let oma2 = oma * oma;
            let f_ibl = pbr.f0 + (max(vec3<f32>(1.0 - pbr.roughness), pbr.f0) - pbr.f0) * (oma2 * oma2 * oma);
            var ext_luma = 0.0;
            if baked_room {
                ext_luma = dot(decode_22(min(baked, vec3<f32>(1.0)) * (unshadowed * fitted_kept)) + baked_over, LUMA);
            } else {
                ext_luma = dot(decode_22(lighting) + hdr_over, LUMA);
            }
            let local_luma = ext_luma;
            let env_vis = clamp(local_luma * 1.15 + 0.015, 0.015, 1.15);
            let ibl_mask = select(pbr.shiny, max(pbr.shiny, pbr.metalness), (params.flags & HAS_PBR_RM) != 0u) * surface_open.z;
@if(HAS_HEIGHT_MAP) {
            extra = extra + decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65 * height_spec_occ);
} @else {
            extra = extra + decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65);
}
        }
        // A shiny surface also mirrors the light itself. The texture's
        // alpha masks that as it masks the env map.
        let lit = (params.flags & ROOM) != 0u || (params.flags & UNLIT) == 0u;
        var rt_handled = false;
@if(RAY_QUERIES) {
        if lit && linear_output && (lights.enhanced & RT_GI_BIT) != 0u && (ddgi.header.near_origin_flags.w & 8) != 0 {
            let dbg_gi = ddgi_sample(in.world_position.xyz, shade_normal, view_dir, false);
            return vec4<f32>(sanitize_hdr(dbg_gi.rgb * dbg_gi.w), 1.0);
        }
        if lit && linear_output && (lights.enhanced & RT_GI_BIT) != 0u && (ddgi.header.near_origin_flags.w & 16) != 0 {
            let dbg_dyn = ddgi_sample(in.world_position.xyz, shade_normal, view_dir, true);
            return vec4<f32>(sanitize_hdr(dbg_dyn.rgb * dbg_dyn.w), 1.0);
        }
@if(!HAS_HEIGHT_MAP) {
        let rt_direct_on = lit && linear_output
            && (lights.enhanced & RT_DIRECT_BIT) != 0u
            && (rt_direct.header.dims_flags.z & 1u) != 0u
            && !is_room_emissive
            && (params.flags & ON_TOP) == 0u
            && (params.flags & ROOM) != 0u
            && (params.flags & PROBED) == 0u;
}
        if rt_direct_on {
            rt_handled = true;
            let room = mesh_room(in.instance_index);
            var room_gain = 1.0;
@if(FITTED_LIGHTS) {
            room_gain = fitted_room_scale(room);
}
            let rt_di = rt_direct_sample(in.position.xy, view_distance(in.position.z), geom_normal, raw_has_normal);
            var rt_fitted = rt_di.irrad * room_gain;
            var rt_dom = rt_di.dom_packed * room_gain;
            var rt_sun1_vis = rt_di.sun1_vis;
            var rt_sun2_vis = rt_di.sun2_vis;
            var c1_vis = 1.0;
            var c2_vis = 1.0;
            if rt_di.weight < 0.05 {
                rt_fitted = vec3<f32>(0.0);
                rt_dom = vec3<f32>(0.0);
@if(FITTED_LIGHTS) {
                let fb_res = fitted_lights(in.world_position.xyz, geom_normal, geom_normal, geom_normal, raw_has_normal, room, near, 1.0, 1.0, 0.0, true, false, true, view_dir, pbr.roughness, pbr.f0);
                rt_fitted = fb_res.lit * room_gain;
}
                rt_sun1_vis = 1.0;
                rt_sun2_vis = 1.0;
            }
            var rt_sun_irrad = vec3<f32>(0.0);
            if probe_list.sun_way.w > 0.5 && raw_has_normal {
                let s1_face = max(0.0, dot(geom_normal, probe_list.sun_way.xyz));
                if s1_face > 0.0 && rt_sun1_vis > 0.01 {
@if(FITTED_LIGHTS) {
                    if near.count != 0u {
                        c1_vis = fitted_visibility(in.world_position.xyz, geom_normal, probe_list.sun_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), false);
                    }
}
                    rt_sun1_vis = rt_sun1_vis * c1_vis;
                    let s1_col = probe_list.sun_colour.rgb * (s1_face * rt_sun1_vis);
                    rt_sun_irrad = rt_sun_irrad + s1_col;
                    rt_dom = rt_dom + probe_list.sun_way.xyz * dot(s1_col, LUMA);
                } else {
                    rt_sun1_vis = 0.0;
                }
            }
            if probe_list.sun2_way.w > 0.5 && raw_has_normal {
                let s2_face = max(0.0, dot(geom_normal, probe_list.sun2_way.xyz));
                if s2_face > 0.0 && rt_sun2_vis > 0.01 {
@if(FITTED_LIGHTS) {
                    if near.count != 0u {
                        c2_vis = fitted_visibility(in.world_position.xyz, geom_normal, probe_list.sun2_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), false);
                    }
}
                    rt_sun2_vis = rt_sun2_vis * c2_vis;
                    let s2_col = probe_list.sun2_colour.rgb * (s2_face * rt_sun2_vis);
                    rt_sun_irrad = rt_sun_irrad + s2_col;
                    rt_dom = rt_dom + probe_list.sun2_way.xyz * dot(s2_col, LUMA);
                } else {
                    rt_sun2_vis = 0.0;
                }
            }
            let rt_irrad = rt_fitted + rt_sun_irrad;
            let rt_dbg = (rt_direct.header.dims_flags.z >> 2u) & 7u;
            if rt_dbg == 1u {
                return vec4<f32>(sanitize_hdr(rt_irrad), 1.0);
            }
            var rt_dir_mod = 1.0;
@if(HAS_HEIGHT_MAP) {
            var rt_vis = contact_vis;
} @else {
            let rt_vis = contact_vis;
}
            let rt_dom_len = length(rt_dom);
            if pbr_on && raw_has_normal && rt_dom_len > 0.01 {
                let d_dir = rt_dom / rt_dom_len;
                let g_ndotl = max(dot(geom_normal, d_dir), 0.15);
                let s_ndotl = max(dot(shade_normal, d_dir), 0.0);
                rt_dir_mod = clamp(s_ndotl / g_ndotl, 0.35, 1.85);
@if(HAS_HEIGHT_MAP) {
                rt_vis = rt_vis * parallax_shadow(d_dir);
}
            }
            let rt_gi_on = (lights.enhanced & RT_GI_BIT) != 0u && (ddgi.header.near_origin_flags.w & 1) != 0;
            var ddgi_res = vec4<f32>(0.0);
            if rt_gi_on {
                ddgi_res = ddgi_sample(in.world_position.xyz, shade_normal, view_dir, false);
            }
            let gi_cov = ddgi_res.w;
            let ao_full = decode_22(room_kept);
            let base_indirect = decode_22(lighting) * 0.48;
            var gi_lin: vec3<f32>;
            if rt_gi_on {
                let gi_strength = ddgi.header.bounce_params.z;
                let fallback_indirect = base_indirect * gi_strength;
                let ddgi_lit = ddgi_res.rgb * ao_full;
                gi_lin = mix(fallback_indirect, ddgi_lit, gi_cov);
            } else {
                gi_lin = base_indirect;
            }
            let base_lin = decode_22(base.rgb) * diffuse_scale;
            if rt_dbg == 2u {
                return vec4<f32>(sanitize_hdr(base_lin * (rt_irrad * rt_dir_mod * contact_vis)), 1.0);
            }
            if rt_dbg == 3u {
                return vec4<f32>(sanitize_hdr(base_lin * gi_lin), 1.0);
            }
            if rt_dbg == 4u {
                return vec4<f32>(sanitize_hdr(base_lin * decode_22(self_lit)), 1.0);
            }

            var rt_spec = vec3<f32>(0.0);
            if pbr_on && raw_has_normal {
                rt_spec = fused_fight_spec;
                if rt_dom_len > 0.01 {
                    let d_dir = rt_dom / rt_dom_len;
                    rt_spec = rt_spec + ggx_spec(shade_normal, view_dir, d_dir, pbr.roughness, pbr.f0) * (min(rt_dom_len, 4.0) * 0.45 * rt_vis);
                }
                if probe_list.sun_way.w > 0.5 && rt_sun1_vis > 0.01 {
                    rt_spec = rt_spec + probe_list.sun_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * (rt_sun1_vis * rt_vis);
                }
                if probe_list.sun2_way.w > 0.5 && rt_sun2_vis > 0.01 {
                    rt_spec = rt_spec + probe_list.sun2_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * (rt_sun2_vis * rt_vis);
                }
            }
            var rt_ibl = vec3<f32>(0.0);
            if pbr_on && has_env_shine {
                let ndotv = max(dot(shade_normal, view_dir), 0.0);
                let f_ibl = pbr.f0 + (max(vec3<f32>(1.0 - pbr.roughness), pbr.f0) - pbr.f0) * pow(max(1.0 - ndotv, 0.0), 5.0);
                let local_luma = dot(rt_irrad + gi_lin, LUMA);
                let env_vis = clamp(local_luma * 1.15 + 0.015, 0.015, 1.15);
                let ibl_mask = select(pbr.shiny, max(pbr.shiny, pbr.metalness), (params.flags & HAS_PBR_RM) != 0u) * surface_open.z;
@if(HAS_HEIGHT_MAP) {
                rt_ibl = decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65 * height_spec_occ);
} @else {
                rt_ibl = decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65);
}
            }
@if(HAS_HEIGHT_MAP) {
            rt_spec = rt_spec * height_spec_occ;
            var rt_lit = (rt_irrad * rt_dir_mod * rt_vis + gi_lin) * height_occ;
} @else {
            var rt_lit = rt_irrad * rt_dir_mod * rt_vis + gi_lin;
}
            if dark_room_light() > 0.001 {
                let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
                rt_lit = apply_dark_room_lift(rt_lit, geom_normal, raw_has_normal, ao_lin);
            }
            let rt_total_light = decode_22(self_lit) + rt_lit + decode_22(fight_added);
            colour = base_lin * rt_total_light + rt_spec * pbr_specular_scale() + rt_ibl;
        } else if lit && linear_output && (lights.enhanced & RT_GI_BIT) != 0u && (ddgi.header.near_origin_flags.w & 33) == 33 {
            let dyn_gi = ddgi_sample(in.world_position.xyz, shade_normal, view_dir, true);
            if max3(dyn_gi.rgb) > 1e-4 && dyn_gi.w > 1e-4 {
                extra = extra + decode_22(base.rgb) * diffuse_scale * dyn_gi.rgb * dyn_gi.w * decode_22(room_kept);
            }
        }
}
        if !rt_handled {
            if lit {
@if(TRANSPARENT_SURFACE) {
                let fight_spec = pre_fight_spec;
} @else {
                let fight_spec = fused_fight_spec;
}
                if pbr_on {
                    extra = extra + (fight_spec + pbr_spec) * pbr_specular_scale();
                } else {
                    extra = extra + fight_spec;
                }
            }
            if linear_output {
                colour = decode_22(colour) * diffuse_scale + extra;
            } else if max3(extra) > 0.0 || diffuse_scale < 0.999 {
                colour = encode(decode(colour) * diffuse_scale + extra);
            }
        }
    } else if linear_output && !modern_water {
        colour = decode_22(colour);
    }
@if(HAS_EMISSIVE_MAP) {
    colour = add_glow(colour, uv, linear_output, enhanced);
}
}
    var shore_foam = 0.0;
    var shore_edge_fade = 1.0;
@if(WATER_SURFACE) {
    let shore_water = (params.flags & SHORE_WATER) != 0u && enhanced && (lights.enhanced & MODERN_WATER_BIT) != 0u;
    if shore_water {
        let shore_active = smoothstep(0.01, 0.14, base.a);
        if shore_active > 0.001 {
            let sdf = sample_water_sdf(in.world_position.xz);
            let water_chroma = (base.b + base.g) * 0.5 - base.r;
            let sea_tex_blend = smoothstep(0.02, 0.16, water_chroma);
            let sea_col_enc = vec3<f32>(0.18, 0.41, 0.45) * clamp(dot(lighting, LUMA) * 1.15, 0.65, 1.05);
            let lit_shore = mix(sea_col_enc, lighting * base.rgb, sea_tex_blend);

            if !sdf.valid || abs(in.world_position.y - sdf.water_y) > 2.2 {
                let fallback_mask = sea_tex_blend * smoothstep(0.15, 0.65, base.a);
                if fallback_mask > 0.001 {
                    let shore_w = water_modern_core(in, uv, dp1, dp2, duv1, duv2, true, lit_shore, true, true, sdf, false, 0.0);
                    let out_f = select(encode_22(clamp(shore_w.rgb, vec3<f32>(0.0), vec3<f32>(1.0))), shore_w.rgb, linear_output);
                    colour = mix(colour, out_f, fallback_mask);
                }
            } else {
                // Feather smoothly into LUN_sea01 right at sea elevation so LUN_sand02's
                // submerged mesh boundary never shows a hard polygonal seam line.
                shore_edge_fade = smoothstep(0.01, 0.16, in.world_position.y - sdf.water_y);
                // Dry-sand early-out: above wet sand rim (`high_water_m - 0.35 = -2.35`), skip all wave/foam/caustics work.
                if sdf.shore_dist >= -2.45 {
                    let warp_m = shore_coast_warp_m(in.world_position.xz, globals.time);
                    let phase_0 = fract(warp_m * 0.135 + globals.time * 0.111);
                    let swash_up = smoothstep(0.04, 0.36, phase_0);
                    let swash_back = 1.0 - smoothstep(0.38, 0.94, phase_0);
                    let swash_prog = pow(max(swash_up * swash_back, 0.0), 0.80);
                    let high_water_m = -2.0;
                    let swash_reach_m = mix(0.65, high_water_m, swash_prog);

                    // Glossy wet sand rim left behind the receding swash wave.
                    let wet_zone = smoothstep(high_water_m - 0.35, high_water_m + 0.25, sdf.shore_dist);
                    let dry_progress = smoothstep(0.38, 0.96, phase_0);
                    let submerged_wet = smoothstep(swash_reach_m - 0.25, swash_reach_m + 0.10, sdf.shore_dist);
                    let wetness = max(wet_zone * mix(1.0, 0.30, dry_progress), submerged_wet) * shore_active;

                    let sand_lin = select(decode_22(colour), colour, linear_output);
                    let shore_amb = clamp(
                        dot(decode_22(params.world_ambient.rgb), LUMA) * 1.8 + select(0.24, 0.65, probe_list.sun_way.w > 0.5),
                        0.26,
                        1.15,
                    );
                    var wet_sand_lin = sand_lin * mix(1.0, 0.54, wetness);
                    let sand_n = normalize(mix(geom_normal, vec3<f32>(0.0, 1.0, 0.0), 0.55));
                    let ndotv_s = max(dot(sand_n, view_dir), 0.0);
                    let oma_s = 1.0 - ndotv_s;
                    let oma_s2 = oma_s * oma_s;
                    let wet_fresnel = (0.02 + 0.98 * (oma_s2 * oma_s2 * oma_s)) * wetness * 0.65;
                    let sand_mirr = reflect(-view_dir, sand_n);
                    let sky_t_s = pow(clamp(max(sand_mirr.y, 0.0), 0.0, 1.0), 0.55);
                    let wet_sky = mix(vec3<f32>(0.36, 0.52, 0.70), vec3<f32>(0.06, 0.18, 0.42), sky_t_s) * shore_amb;
                    wet_sand_lin = mix(wet_sand_lin, wet_sky, clamp(wet_fresnel, 0.0, 0.55));

                    var sand_sun_dir = normalize(vec3<f32>(-0.32, 0.52, 0.79));
                    var sand_sun_col = vec3<f32>(1.15, 1.12, 1.02) * shore_amb;
                    if probe_list.sun_way.w > 0.5 {
                        sand_sun_dir = probe_list.sun_way.xyz;
                        sand_sun_col = probe_list.sun_colour.rgb;
                    } else if lights.sun_pos_valid.w > 0.5 {
                        let to_l = lights.sun_pos_valid.xyz - in.world_position.xyz;
                        let ld = length(to_l);
                        if ld > 1.0 && to_l.y > 0.0 {
                            sand_sun_dir = to_l / ld;
                            sand_sun_col = lights.sun_color.rgb / 1.15;
                        }
                    }
                    let wet_glint = ggx_spec(sand_n, view_dir, sand_sun_dir, mix(0.32, 0.11, wetness), vec3<f32>(0.04));
                    wet_sand_lin = wet_sand_lin + sand_sun_col * (wet_glint * wetness * 0.85);

                    let swash_depth = max(sdf.shore_dist - swash_reach_m, 0.0);
                    let water_cover = smoothstep(swash_reach_m - 0.18, swash_reach_m + 0.24, sdf.shore_dist) * shore_active;
                    let lip_band = (1.0 - smoothstep(0.02, 0.34, swash_depth)) * smoothstep(-0.14, 0.02, sdf.shore_dist - swash_reach_m);

                    var shore_out_lin = wet_sand_lin;
                    var swash_lip_foam = 0.0;
                    if water_cover > 0.002 || lip_band > 0.002 {
                        let shore_w = water_modern_core(in, uv, dp1, dp2, duv1, duv2, true, lit_shore, true, true, sdf, true, warp_m);
                        let cam_dist_s = length(view.world_position - in.world_position.xyz);
                        if water_cover > 0.002 {
                            let beach_trans = exp(-swash_depth * vec3<f32>(1.15, 0.42, 0.20));
                            let caus_vis = smoothstep(0.02, 0.18, swash_depth) * exp(-swash_depth * 0.95);
                            var lit_wet_sand = wet_sand_lin;
                            if caus_vis > 0.005 && cam_dist_s < 48.0 {
                                let caus_s = water_caustics(in.world_position.xz, globals.time);
                                lit_wet_sand = lit_wet_sand + vec3<f32>(0.72, 0.96, 1.00) * (caus_s * caus_vis * 0.18 * shore_amb);
                            }
                            let shallow_water_col = mix(
                                lit_wet_sand * beach_trans + shore_w.rgb * (vec3<f32>(1.0) - beach_trans),
                                shore_w.rgb,
                                smoothstep(0.45, 0.95, swash_depth),
                            );
                            let water_col = mix(shallow_water_col, shore_w.rgb, sea_tex_blend);
                            shore_out_lin = mix(wet_sand_lin, water_col, water_cover);
                            shore_out_lin = mix(shore_out_lin, shore_w.rgb, sea_tex_blend * smoothstep(0.0, 0.15, water_cover));
                        }
                        if lip_band > 0.002 {
                            let cf_swash = sample_cellular_foam(in.world_position.xz, sdf.shore_dir, 0.80, globals.time, cam_dist_s);
                            swash_lip_foam = lip_band * smoothstep(0.18, 0.62, cf_swash.x * 0.68 + cf_swash.z * 0.45) * (0.55 + 0.45 * swash_up) * shore_active;
                            shore_out_lin = mix(shore_out_lin, shore_w.foam_col, swash_lip_foam);
                        }
                        shore_foam = max(shore_w.foam * water_cover, swash_lip_foam);
                    }
                    shore_edge_fade = shore_edge_fade * mix(1.0, max(water_cover, swash_lip_foam), sea_tex_blend);
                    colour = select(encode_22(clamp(shore_out_lin, vec3<f32>(0.0), vec3<f32>(1.0))), shore_out_lin, linear_output);
                } else {
                    // Pure-water shore overlays (e.g. Telos `TEL_sand02`) fade out inland over dry sand,
                    // while Lehon's `LUN_sand02` sand pixels (`sea_tex_blend == 0`) remain untouched.
                    shore_edge_fade = shore_edge_fade * (1.0 - sea_tex_blend);
                }
            }
        }
    }
}
@if(!ROOM_SURFACE) {
    // `KJK_PROBES=only`: the probe light alone, no lamps and no texture.
    if probe_only.w > 0.0 {
        return probe_only;
    }
}
    // `KJK_MODEL_LIGHT`: one part of the light alone, with no texture. A
    // room's surface and any mesh that is not a probed model show their
    // whole light.
@if(FITTED_LIGHTS) {
    let term = probe_list.mode;
} @else {
    let term = 0u;
}
    if term >= TERM_WHOLE && ((params.flags & UNLIT) == 0u || (params.flags & ROOM) != 0u) {
        let whole = encode(decode(lighting) + decode(fight_added) + baked_over + hybrid_over);
        var shown = whole;
@if(!ROOM_SURFACE) {
        let model = (params.flags & PROBED) != 0u && (params.flags & ROOM) == 0u;
        if model && term != TERM_WHOLE {
            shown = select(shown, term_above + term_sides, term == TERM_PROBES);
            shown = select(shown, term_above, term == TERM_ABOVE);
            shown = select(shown, term_sides, term == TERM_SIDES);
            shown = select(shown, term_lamps, term == TERM_LAMPS);
            shown = select(shown, select(fight_added, term_fitted, has_term_fitted), term == TERM_FITTED);
            shown = select(shown, term_glow, term == TERM_GLOW);
            shown = select(shown, term_floor, term == TERM_FLOOR);
            shown = select(shown, vec3<f32>(1.0, 0.0, 1.0), term == TERM_MASK);
        }
}
        return vec4<f32>(shown, 1.0);
    }
    // An env-mapped texture's alpha is the shine's mask, not coverage: a
    // see-through mesh takes only its own alpha (reone's OIT model does the
    // same), so Dantooine's crystals (alpha 0.9, DXT5 masks) stay solid.
    let coverage = select(
        select(base.a, tint.a, (params.flags & ENVMAP) != 0u) * water_alpha,
        water_alpha,
        modern_water,
    );
@if(WOUND_CAP) {
    if max3(wound_emissive) > 0.0 {
        if linear_output {
            colour = colour + wound_emissive * 6.5;
        } else if enhanced {
            colour = encode_22(decode_22(colour) + wound_emissive * 6.5);
        } else {
            colour = min(colour + encode_22(wound_emissive * 2.0), vec3<f32>(1.0));
        }
    }
}
    let finished = finish_surface(
        in,
        colour,
        select(coverage, 1.0, (params.flags & OPAQUE_ALPHA) != 0u) * shore_edge_fade,
        tint,
        linear_output,
        enhanced,
        water,
    );
    colour = finished.rgb;
    var alpha = finished.a;
@if(ALPHA_TO_COVERAGE) {
    if (params.flags & PUNCH_THROUGH) != 0u {
        alpha = a2c_sharpened;
    }
}
@if(ENHANCED_LIGHTING) {
@if(!TRANSPARENT_SURFACE) {
    if linear_output && (lights.enhanced & SSR_BIT) != 0u && !water
        && (params.flags & OPAQUE_SURFACE) != 0u && (params.flags & ON_TOP) == 0u
    {
        if opaque_water {
            alpha = select(17.0, 1.0, water_foam > 0.48 || shore_foam > 0.48);
        } else if pbr_on && !is_room_emissive {
            var ssr_refl = 0.0;
@if(WET_SURFACE) {
            var ssr_rough = pbr.roughness;
            // The least roughness bin and the most strength bin a reflection
            // asks for. A puddle keeps out of bin 0 and bin 15, which the
            // sea's reflections use.
            var r_min = 0.0;
            var s_max = 15.0;
            // What a puddle asks the reflections for, while it is what this
            // pixel reflects through.
            var puddle_refl = 0.0;
            if puddle_deck > 0.1 {
                r_min = 1.0;
                s_max = 14.0;
                // A floor where puddles form reflects through its puddles
                // and their Fresnel term alone, so the reflections follow
                // the puddles' curves and never a tile's square edge.
                if puddle_mask > 0.15 {
                    let pd_ndotv = max(dot(geom_normal, view_dir), 0.0);
                    // Above water's true 0.02, so a puddle seen from above
                    // still mirrors the lights.
                    let pd_fresnel = 0.20 + 0.80 * pow(1.0 - pd_ndotv, 3.4);
                    // Rain roughens the water, which scatters part of what
                    // it mirrors.
                    let unrest = 1.0 - 0.3 * min(select(0.0, rain_map::drops_now(rain_map_params, weather.rain.xy), weather.rain.y > 0.5), 1.0);
                    ssr_refl = clamp(puddle_mask * pd_fresnel * 0.86 * unrest, 0.0, 0.84);
                    puddle_refl = ssr_refl;
                }
                // The film between the puddles gives a dimmer, blurred
                // reflection, strongest at a grazing view.
                if wet_film.x > 0.0 {
                    let film_ndotv = max(dot(geom_normal, view_dir), 0.0);
                    let film_refl = wet_film.x * (0.16 + 0.45 * pow(1.0 - film_ndotv, 3.0));
                    if film_refl > ssr_refl {
                        ssr_refl = film_refl;
                        ssr_rough = WET_DECK_SSR_ROUGH;
                    }
                }
            } else {
                ssr_refl = plain_reflection(pbr);
            }
            // A coat mirrors what is around it, however rough the paint under
            // it is. Its reflection grows with its share, with no edge where
            // a soft paint mask crosses a threshold. On rain's film, the
            // paint's own coat counts.
            let paint_coat = select(coat.x, wet_film.z, wet_film.x > 0.0);
            ssr_refl = max(ssr_refl, paint_coat * COAT_SSR);
            ssr_rough = mix(ssr_rough, min(ssr_rough, coat.y), smoothstep(0.05, 0.4, paint_coat));
            if paint_coat <= 0.4 && wet_film.x > 0.0 && puddle_deck <= 0.1 {
                // A rough surface reflects only through its film, however
                // metal its `_rm` map says it is.
                let film_refl = wet_film.x * WET_SSR;
                if ssr_rough >= 0.34 {
                    ssr_refl = film_refl;
                } else {
                    ssr_refl = max(ssr_refl, film_refl);
                }
                ssr_rough = min(ssr_rough, wet_film.y + 0.06);
            }
            if ssr_rough < 0.34 && ssr_refl > 0.14 {
                var r_bin = u32(clamp(round((ssr_rough / 0.52) * 15.0), r_min, 15.0));
                // A puddle is tagged with its bin plus `PUDDLE_TAG`, which
                // no other surface reaches, so the rain's rings in the
                // reflections (`ssr.wesl`) and the splashes
                // (`rain_splashes.wesl`) find puddles alone. Only an area
                // with a rain map (`info.z`) tags them: without one, the
                // reflections are drawn without `RAIN_RINGS` and would read
                // a tagged puddle as a rough surface.
                if puddle_refl > 0.0 && ssr_refl == puddle_refl && r_bin <= 5u
                    && rain_map_params.info.z > 0.5 {
                    r_bin += PUDDLE_TAG;
                }
                let s_bin = u32(clamp(round(ssr_refl * 15.0), 1.0, s_max));
                alpha = 2.0 + f32(r_bin * 16u + s_bin);
            } else {
                alpha = 1.0;
            }
} @else {
            if (params.flags & HAS_PBR_RM) != 0u || pbr.shiny > 0.22 || pbr.metalness > 0.25 {
                ssr_refl = clamp(max(pbr.shiny, pbr.metalness * 0.85), 0.0, 1.0);
            } else if pbr.roughness < 0.34 {
                ssr_refl = clamp((0.34 - pbr.roughness) * 1.45, 0.0, 0.36);
            }
@if(HAS_PAINT_COAT) {
            var ssr_rough = pbr.roughness;
            // A coat mirrors what is around it, however rough the paint under
            // it is. Its reflection grows with its share, with no edge where
            // a soft paint mask crosses a threshold.
            ssr_refl = max(ssr_refl, coat.x * COAT_SSR);
            ssr_rough = mix(ssr_rough, min(ssr_rough, coat.y), smoothstep(0.05, 0.4, coat.x));
} @else {
            let ssr_rough = pbr.roughness;
}
            if ssr_rough < 0.34 && ssr_refl > 0.14 {
                let r_bin = u32(clamp(round((ssr_rough / 0.52) * 15.0), 0.0, 15.0));
                let s_bin = u32(clamp(round(ssr_refl * 15.0), 1.0, 15.0));
                alpha = 2.0 + f32(r_bin * 16u + s_bin);
            } else {
                alpha = 1.0;
            }
}
        }
    }
}
    if linear_output {
        colour = sanitize_hdr(colour);
    }
}
    return vec4<f32>(colour, alpha);
}
}
}

@if(LEGACY_BLEND) {
@if(HALF_SIZE_PARTICLES) {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    return shade(in, is_front);
}
} @else {
struct FragmentOut {
    @location(0) accum: vec4<f32>,
    @location(1) trans: vec4<f32>,
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOut {
    let value = shade(in, is_front);
@if(LEGACY_MODULATE) {
    let modulated = vec4<f32>(value.rgb * 2.0, 1.0);
    return FragmentOut(modulated, modulated);
} @else {
    return FragmentOut(value, value);
}
}
}
} @else {
@if(DETAIL_NORMAL) {
struct FragmentOut {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec2<f32>,
}

// `detail_normal` folded onto an octahedron around the up axis, or
// `UNWRITTEN` (`detail_normals.rs`) without one.
fn encode_detail_normal() -> vec2<f32> {
    let n = detail_normal;
    let sum = abs(n.x) + abs(n.y) + abs(n.z);
    // A normal that is zero or not a number is not written.
    if !(sum >= 1e-4 && sum < 1e10) {
        return vec2<f32>(4.0);
    }
    let p = n.xz / sum;
    if n.y >= 0.0 {
        return p;
    }
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    return (vec2<f32>(1.0) - abs(p.yx)) * side;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOut {
    let value = with_ground_map(in, shade(in, is_front));
    return FragmentOut(value, encode_detail_normal());
}
} @else {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    return with_ground_map(in, shade(in, is_front));
}
}
}
