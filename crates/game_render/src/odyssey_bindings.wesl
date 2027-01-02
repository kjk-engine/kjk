// The main surface shader's bindings, the structs that Rust writes, and the
// flags and lengths that Rust must match. The ground's bindings are in
// odyssey_ground.wesl. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

@if(MATERIAL_WEATHER) import kjk::rain_map;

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
    // In a look-dev build, the material's soft switches as bits
    // (`material::SOFT_SWITCHES`), which a wide variant tests.
    @if(LOOKDEV) switches: u32,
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
    // Current RenderOrigin in Bevy Y-up metres (xyz, w=0).
    world_origin: vec4<f32>,
    // Precision-safe f64-wrapped Bevy XYZ offset in [-2048, +2048) for procedural shader noise.
    world_phase_xz: vec4<f32>,
    // Precomputed sRGB-decoded linear color per light (`xyz = decode(rgb)`, `w = max3(rgb)*mult`).
    linear_colors: array<vec4<f32>, 32>,
    // The stencil of the first sun (`sky_file::Stencil`): its middle and its
    // turn; how many blades, their reach and their half width at the hub and
    // at the tip; the hub's radius, where the blades are at their widest, the
    // opening's radius and the sun's half width in radians.
    stencil_at: vec4<f32>,
    stencil_blade: vec4<f32>,
    stencil_hub: vec4<f32>,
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
    // Main-camera physical viewport [min_x, min_y, width, height] for 32x18 caster/box tile lookup.
    tile_viewport: vec4<f32>,
    // 32x18 screen-space tile bitmasks of overlapping casters and near boxes (4 tiles/vec4).
    tile_casters: array<vec4<u32>, 144>,
    tile_boxes_lo: array<vec4<u32>, 144>,
    tile_boxes_hi: array<vec4<u32>, 144>,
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

// A room's light from above and from below, linear and without the suns
// (`light_probes.rs`'s `GpuSides`). The w part of `above` is 1 when the bake
// says it.
struct GpuSides {
    above: vec4<f32>,
    below: vec4<f32>,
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
    // By the room's number (`mesh_room`).
    room_sides: array<GpuSides, 128>,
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
// The bake leaves the suns' direct light out of its lightmaps
// (`render_options::INDIRECT_BAKE_BIT`).
const INDIRECT_BAKE_BIT: u32 = 1024u;
// The area has a split bake (`render_options::SPLIT_LIGHT_BIT`).
const SPLIT_LIGHT_BIT: u32 = 2048u;
// The light of a room's lamps on a character (`character_lamp_limit`), as
// linear light: up to the first number it is kept whole, and it never passes
// the second. A texture shows its own colour at 1.
const CHAR_LAMPS_FULL: f32 = 1.0;
const CHAR_LAMPS_MOST: f32 = 1.5;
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
// 8x8 tiled capacity covering 960x544 (120 x 68 tiles x 64 texels/tile).
const RT_DI_PIXELS: u32 = 522240u;
// 8x8 tiled full-res capacity covering 2560x1440 (320 x 180 tiles x 64 texels/tile).
const RT_DI_FULL_PIXELS: u32 = 3686400u;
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
// shadows there. It is still added.
const FAINT: f32 = 0.002;
// One area lamp lights a model with at most twice its colour. A room's
// mesh keeps its lamps uncapped. `light_probes::LAMP_MOST` must match.
const LAMP_MOST: f32 = 2.0;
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
// rain and 2.5 in a downpour, y 1 where the look file has rain, z the least
// wetness the surface keeps whatever the weather (the look file's `damp`). sky xyz
// where the low fog thins over the far sky and the most fog it keeps there,
// w how far from the floor's height puddles form. light x how much a baked
// room's highlight from its directional lightmap is kept to the light that
// comes from one way (the look file's `aimed_highlights`).
struct WeatherParams {
    area: vec4<f32>,
    wet: vec4<f32>,
    rain: vec4<f32>,
    sky: vec4<f32>,
    light: vec4<f32>,
    // On a room that is the area's sky: xyz the light a level surface under
    // the whole sky takes, w its brightness at the horizon over straight up.
    // All 0 elsewhere (the look file's `sky_light`).
    sky_light: vec4<f32>,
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
}
// The sun outside of a ship (`kjk_game::exterior_sun::ExteriorSun`), bound
// only for a material in the rooms of a ship. All places in it are along the
// axes of the ship.
@if(EXTERIOR_SUN) {
// A window that the sun shines through.
struct SunWindow {
    // xyz the middle. w how far along the ray to the sun the boxes in its
    // list are known, in metres.
    middle: vec4<f32>,
    // xyz half of its size. It has no limit across the glass.
    half_size: vec4<f32>,
    // A point is `w - dot(xyz, point)` metres from the glass along the way
    // to the sun.
    plane: vec4<f32>,
    // x the first box that can shade what this window lights, y how many.
    list: vec4<u32>,
}
// A wall or a piece of furniture.
struct SunBox {
    middle: vec4<f32>,
    half_size: vec4<f32>,
}
struct ExteriorSun {
    // A point of the world is at `dot(xyz, point) + w` along each axis of
    // the ship.
    to_x: vec4<f32>,
    to_y: vec4<f32>,
    to_z: vec4<f32>,
    // xyz the way to the sun, w half the angle that its disc spans.
    way: vec4<f32>,
    // xyz one over each part of the way.
    inverse: vec4<f32>,
    // x how many windows there are.
    counts: vec4<u32>,
    windows: array<SunWindow, 16>,
    boxes: array<SunBox, 256>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(44) var<storage, read> exterior_sun: ExteriorSun;
}
// The doorways that a surface is cut at (`kjk_game::doorway_cut::Cut`).
// Only a surface near a doorway into another cell, or in that cell, has it.
@if(DOORWAY) {
// An opening. A point of the drawn world is at `dot(xyz, point) + w` along
// each of its axes. The first axis goes through it, the second one to its
// side, and the third one up.
struct DoorwayOpening {
    to_x: vec4<f32>,
    to_y: vec4<f32>,
    to_z: vec4<f32>,
    // xy half of its width and height. z how far before and behind it a
    // point is always drawn, and w how much wider than it that is.
    half: vec4<f32>,
}
struct Doorway {
    openings: array<DoorwayOpening, 4>,
    // x how many openings there are of which the line from the camera has
    // to go through one, y how many there are after them through which it
    // must not go.
    counts: vec4<u32>,
    // How a point of the drawn world becomes one of the surface's cell.
    own_x: vec4<f32>,
    own_y: vec4<f32>,
    own_z: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(45) var<storage, read> doorway: Doorway;
}
// The fitted lights' grid (`fitted_lights::grid`, `GRID_WORDS` / 4 long),
// or one `vec4` of zeros where no area has had fitted lights yet
// (`fitted_lights::NO_GRID`). A grid whose first word is 0 holds no light,
// and nothing past it is read. Only a run that may show the fitted lights
// reads it (`FITTED_LIGHTS`, `fitted_lights::in_shaders`).
@if(FITTED_LIGHTS || RT_DIRECT_SHADING) {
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
}
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) {
struct DdgiHeader {
    near_origin_flags: vec4<i32>,
    near_spacing_frame: vec4<f32>,
    far_origin_unused: vec4<i32>,
    far_spacing_maxd: vec4<f32>,
    cam_center: vec4<f32>,
    sky_ambient: vec4<f32>,
    bounce_params: vec4<f32>,
    far_params: vec4<f32>,
    origin_blocks: vec4<i32>,
}

struct DdgiProbe {
    cell_state: vec4<i32>,
    reloc: vec4<f32>,
    vis: array<vec2<f32>, 6>,
    irrad: array<vec2<u32>, 6>,
}

struct DdgiDyn {
    faces: array<vec2<u32>, 6>,
}

struct DdgiVolume {
    header: DdgiHeader,
    probes: array<DdgiProbe, 6144>,
    dyn_irrad: array<DdgiDyn, 2048>,
}

struct RtDirectHeader {
    dims_flags: vec4<u32>,
    vp_bounds: vec4<f32>,
    sun1_dir_on: vec4<f32>,
    sun1_col_sun2: vec4<f32>,
}

// Packed 16-byte ReSTIR DI texel stored in 8x8 tile order.
// When `(header.dims_flags.z & 32u) != 0u`, pre-upsampled at full resolution:
//   x = f16(irrad.x, irrad.y), y = f16(irrad.z, acc_w),
//   z = snorm8(dom_dir.xyz) | unorm8(sqrt(dom_len / 16)) << 24,
//   w = unorm8(sun1_vis) << 16 | unorm8(sun2_vis) << 24.
// Otherwise half-resolution (960x540):
//   x = f16(rad.x, rad.y), y = f16(rad.z, lin_depth),
//   z = snorm8(dom_dir.xyz) | unorm8(sqrt(dom_len / 16)) << 24,
//   w = oct8(surf_n) | unorm8(sun1_vis) << 16 | unorm8(sun2_vis) << 24.
struct RtDirectGrid {
    header: RtDirectHeader,
    texels: array<vec4<u32>, 3686400>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(30) var<storage, read> ddgi: DdgiVolume;
@group(constants::MATERIAL_BIND_GROUP) @binding(31) var<storage, read> rt_direct: RtDirectGrid;
}
@if(COMPUTE_SHADOW_RAYS) {
struct ShadowRaysOut {
    vp_bounds: vec4<f32>,
    dims_flags: vec4<u32>,
    pixels: array<vec4<u32>>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(43) var<storage, read> shadow_rays_out: ShadowRaysOut;
}
const MAX_LIGHTS: u32 = 32u;
const TILE_MASK_WORDS: u32 = 144u;
const ANIMATED_SLOTS: u32 = 1024u;

// Bindings 47 to 51 are the look-dev build's, so no system may take them.
// In a look-dev build, the look-dev values (`crates/game_render/src/lookdev`): the
// spare values, one value for each spare switch, then the numbers of the
// functions whose numbers are read from a table. Then the spare textures,
// which `water_spectrum_sampler` samples. A shader reads the spare values and
// textures through the spare module that `lookdev/spare.rs` makes, and never
// names these bindings.
@if(LOOKDEV) @group(constants::MATERIAL_BIND_GROUP) @binding(47) var<storage, read> lookdev_values: array<f32>;
@if(LOOKDEV) @group(constants::MATERIAL_BIND_GROUP) @binding(48) var lookdev_texture_0: texture_2d<f32>;
@if(LOOKDEV) @group(constants::MATERIAL_BIND_GROUP) @binding(49) var lookdev_texture_1: texture_2d<f32>;
@if(LOOKDEV) @group(constants::MATERIAL_BIND_GROUP) @binding(50) var lookdev_texture_2: texture_2d<f32>;
@if(LOOKDEV) @group(constants::MATERIAL_BIND_GROUP) @binding(51) var lookdev_texture_3: texture_2d<f32>;
