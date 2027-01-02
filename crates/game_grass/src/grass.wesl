// The area's grass (`grass.rs`): upright quads in game space under the
// scene's root. Each cluster goes by its own point (`base`): within the
// near radius its top edge sways in the area's wind, its alpha fades from
// the near radius to nothing at the far one, and past that it is not drawn.
// The texture is alpha tested at 0.4 (EXE-NOTES `GRASS_BLEND`) and lit by
// the room's lightmap (`GRASS_LIGHT`; the area's colours are not applied,
// see `grass.rs`); then the area's fog, as `odyssey.wesl` does
// (`lighting.wesl`).
// Like the scene's material, it multiplies and outputs stored values.
//
// In the motion prepass (`PREPASS_PIPELINE`, the motion twin of
// `grass.rs`) the same quads, swayed the same way, write how far each
// pixel they cover (the alpha test's) moved since the last frame: its sway
// then, by the clock's previous reading `clock.y`, to its sway now, as the
// camera saw both. They write no depth (see `grass.rs`).
//
// On the Ultra path (`GRASS_CONTACT`, `grass::GrassContact`) the patch is
// alpha tested and opaque. It writes its depth and motion in the prepass
// itself. A texel past the alpha test is kept with the chance its alpha
// times the fade gives (`kept`), the same in both passes, so TAA's average
// is the blended grass. The main pass darkens it by contact shadows marched
// through the prepass's depth, as the ground's are (`screen_contact_shadow`
// in `odyssey.wesl`).
//
// The Ultra path lights it as its ground is lit, with a blade's shape and
// each tuft's own colour (`grass.rs`, `list_light`, `shaped`, `varied`).
//
// Near a doorway into another cell, both leave out the points that the
// doorway hides (`odyssey_doorway.wesl`). The switch `DOORWAY` is always
// set, and `GrassParams::shape.w` says which patches do it.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::mesh_bindings;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
import kjk::gusts::gust_at as area_gust;
@if(MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(DOORWAY) import kjk::odyssey_doorway::hidden_by_doorway;
@if(!PREPASS_PIPELINE) import kjk::lighting::{flash, fog};
@if(!PREPASS_PIPELINE) import kjk::tone::{decode_22, encode_22};
@if(!PREPASS_PIPELINE && GRASS_CONTACT) import kjk::rain_map;
@if(!PREPASS_PIPELINE && GRASS_CONTACT && DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(!PREPASS_PIPELINE && GRASS_CONTACT) import bevy_pbr::render::shadows::fetch_directional_shadow;
@if(!PREPASS_PIPELINE && GRASS_CONTACT) import bevy_pbr::render::mesh_view_bindings::lights as plant_lights;

// The colours and the brightness of the hanging plants
// (`kjk_game::shading_file::HangLook`, in the same order, which says what each
// one is). An area's mod sets them in `shading/<area>.toml`. No number that
// suits one area alone belongs in this file.
struct HangLook {
    stem_fleck: vec4<f32>,
    stem_moss: vec4<f32>,
    stem_shine: vec4<f32>,
    leaf_cool: vec4<f32>,
    leaf_warm: vec4<f32>,
    leaf_young: vec4<f32>,
    leaf_old: vec4<f32>,
    leaf_under: vec4<f32>,
    leaf_through: vec4<f32>,
    leaf_bright: vec4<f32>,
    leaf_shine: vec4<f32>,
    leaf_shine_plain: vec4<f32>,
    leaf_grey: vec4<f32>,
}

struct GrassParams {
    ambient: vec4<f32>,
    diffuse: vec4<f32>,
    emissive: vec4<f32>,
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
    shape: vec4<f32>,
    wind: vec4<f32>,
    // The lightning's light (`weather::Flash`): xyz where, w its radius
    // (0: none); its colour.
    flash_at: vec4<f32>,
    flash_colour: vec4<f32>,
    // xyz: the room's origin (game space), see `grass.rs`.
    origin: vec4<f32>,
    hang: HangLook,
}

// `GrassParams::shape.w`: see `grass.rs`.
const FOGGED: u32 = 1u;
const LIGHTMAPPED: u32 = 2u;
const BAKED: u32 = 4u;
const LINEAR_LIGHTMAP: u32 = 8u;
const VERTEX_LIT: u32 = 16u;
const GROUND_LIGHTMAP: u32 = 32u;
const HANG_ART: u32 = 256u;
const HANG_NORMAL: u32 = 512u;
const HANG_ROUGH: u32 = 1024u;
const CUT: u32 = 2048u;
// A baked area's room lightmaps are stored at 1 / `BAKED_GAIN` of their
// level, as in `odyssey.wesl`.
const BAKED_GAIN: f32 = 2.0;
const ALPHA_TEST: f32 = 0.4;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> grass: GrassParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var art_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var art_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var lightmap_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var lightmap_sampler: sampler;
// The sway's clock and the views (`grass::CLOCK`). `now`: x the clock's
// reading in seconds, y its reading the frame before, z 1 when the main
// pass is linear, w the frame of the Ultra path's dither. `eye`: the scene
// camera's place (w 1 when known), which the sun's shadow pass fades and
// sways the plants by. `focus`: the main character's chest (w the radius
// about the line from the camera to it in which plants fade, 0 for none).
// The shaped grass's world from its local space, this frame's and the last
// frame's: the scene root's (`world_from_local_of`).
struct Clock {
    now: vec4<f32>,
    eye: vec4<f32>,
    focus: vec4<f32>,
    world_from_local: mat4x4<f32>,
    previous_world_from_local: mat4x4<f32>,
    // x: the sway's phase at the render origin (`scene::RenderOrigin`).
    phase: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> clock_list: Clock;

/// The patch's world from its local space. The shaped grass's draws number
/// its plants, not Bevy's meshes (`flora_cull.rs`), so it takes the scene
/// root's transform that every patch shares; the rest take their mesh's.
fn world_from_local_of(instance_index: u32) -> mat4x4<f32> {
@if(GRASS_SHAPED) {
    return clock_list.world_from_local;
} @else {
    return mesh_functions::get_world_from_local(instance_index);
}
}

/// The patch's world from its local space the frame before.
fn previous_world_from_local_of(instance_index: u32) -> mat4x4<f32> {
@if(GRASS_SHAPED) {
    return clock_list.previous_world_from_local;
} @else {
    return mesh_functions::get_previous_world_from_local(instance_index);
}
}

// The head of `light_probes::ProbeList`: the live sun, its way with w 1 when
// there is one.
struct ProbeHead {
    mode: u32,
    lamps_off: u32,
    sun_way: vec4<f32>,
    sun_colour: vec4<f32>,
    sun_curve: vec4<f32>,
    sun2_way: vec4<f32>,
    sun2_colour: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<storage, read> probes: ProbeHead;

// The head of `odyssey.wesl`'s `LightList` and its lights, as far as the
// Ultra path reads them (`material::AREA_LIGHTS`).
struct GpuLight {
    position_radius: vec4<f32>,
    color_multiplier: vec4<f32>,
    kind: vec4<u32>,
    way: vec4<f32>,
    unseen: vec4<u32>,
    aim: vec4<f32>,
}
struct LightList {
    flash_at: vec4<f32>,
    flash_colour: vec4<f32>,
    sun_pos_valid: vec4<f32>,
    sun_color: vec4<f32>,
    count: u32,
    enhanced: u32,
    combat_count: u32,
    visual_scales: u32,
    lights: array<GpuLight, 32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<storage, read> lights: LightList;

@if(GRASS_BOUNCE) {
// The suns' reach over the view (`RtDirectGrid` in `rt_direct.wesl`), as far
// as the plants read it.
struct TracedSuns {
    dims_flags: vec4<u32>,
    vp_bounds: vec4<f32>,
    unread: array<vec4<f32>, 2>,
    texels: array<vec4<u32>>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(14) var<storage, read> traced: TracedSuns;
}

// `render_options.rs`: the ray-traced direct light is on, and the area has a
// split bake, which leaves the suns' direct light out.
const RT_DIRECT_BIT: u32 = 128u;
const SPLIT_LIGHT_BIT: u32 = 2048u;

/// The share of each sun that reaches the plant at `pixel`: traced, or where
/// nothing is, `baked`, the share that the lightmap holds of both.
fn suns_reach(pixel: vec2<f32>, baked: f32) -> vec2<f32> {
    var reach = vec2<f32>(baked);
@if(GRASS_BOUNCE) {
    let flags = traced.dims_flags.z;
    let dims = max(traced.dims_flags.xy, vec2<u32>(1u));
    let place = (pixel - traced.vp_bounds.xy) / max(traced.vp_bounds.zw, vec2<f32>(1.0));
    let at = min(vec2<u32>(max(place, vec2<f32>(0.0)) * vec2<f32>(dims)), dims - vec2<u32>(1u));
    let tile = (at.y >> 3u) * ((dims.x + 7u) >> 3u) + (at.x >> 3u);
    let index = (tile << 6u) | ((at.y & 7u) << 3u) | (at.x & 7u);
    let texel = traced.texels[min(index, max(arrayLength(&traced.texels), 1u) - 1u)];
    let suns = vec2<f32>(f32((texel.w >> 16u) & 0xffu), f32(texel.w >> 24u)) * (1.0 / 255.0);
    reach = select(reach, suns, (lights.enhanced & RT_DIRECT_BIT) != 0u && (flags & 1u) != 0u);
}
    return reach;
}

@if(CLOUD_SHADE) {
@group(constants::MATERIAL_BIND_GROUP) @binding(15) var cloud_shade_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(16) var cloud_shade_sampler: sampler;

/// What the clouds let through of a sun at `position`
/// (`odyssey_cloud_shade.wesl`).
fn clouds_let(position: vec3<f32>, way: vec3<f32>) -> vec2<f32> {
    let uv = (position.xz - way.xz * (position.y / max(way.y, 0.05))) / 4096.0 + 0.5;
    return textureSampleLevel(cloud_shade_texture, cloud_shade_sampler, uv, 0.0).xy;
}
}

/// The light of the lightmap's texel under a plant, with the suns' direct
/// light on the ground there where the bake leaves it out. The ground faces
/// `up`. Everything that shades a plant works on this light, so a plant looks
/// the same whichever way the area holds its suns.
fn ground_light(mapped: vec4<f32>, up: vec3<f32>, pixel: vec2<f32>, position: vec3<f32>) -> vec3<f32> {
    var reach = suns_reach(pixel, mapped.a);
@if(CLOUD_SHADE) {
    reach *= vec2<f32>(clouds_let(position, probes.sun_way.xyz).x, clouds_let(position, probes.sun2_way.xyz).y);
}
    let first = probes.sun_colour.rgb * (max(dot(up, probes.sun_way.xyz), 0.0) * reach.x * step(0.5, probes.sun_way.w));
    let second = probes.sun2_colour.rgb * (max(dot(up, probes.sun2_way.xyz), 0.0) * reach.y * step(0.5, probes.sun2_way.w));
    let live = select(0.0, 1.0, (lights.enhanced & SPLIT_LIGHT_BIT) != 0u);
    return mapped.rgb + (first + second) * live;
}

@if(GRASS_BOUNCE) {
// The bounce light's probe volume (`rt_gi.rs`), read as `odyssey.wesl`'s
// `ddgi_sample` reads it. A fight's bounced light is in the near probes
// alone.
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
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var<storage, read> ddgi: DdgiVolume;

const RT_GI_BIT: u32 = 256u;
// `near_origin_flags.w`: the volume is live, a fight's light is in it, only
// the far probes are updated (`rt_gi.rs`).
const DDGI_LIVE: i32 = 1;
const DDGI_FIGHT: i32 = 32;
const DDGI_FAR_ONLY: i32 = 64;
const DDGI_NEAR_DIM: vec3<i32> = vec3<i32>(16, 8, 16);
// The near cells in one block of the render origin's move.
const DDGI_NEAR_BLOCK: vec3<i32> = vec3<i32>(32, 12, 32);

fn ddgi_unpack_rgb(p: vec2<u32>) -> vec3<f32> {
    return vec3<f32>(unpack2x16float(p.x), unpack2x16float(p.y).x);
}

fn ddgi_chebyshev(dist: f32, mean: f32, mean_sq: f32) -> f32 {
    if dist <= mean {
        return 1.0;
    }
    let variance = max(mean_sq - mean * mean, 0.05);
    let diff = dist - mean;
    let cheb = variance / (variance + diff * diff);
    return clamp(cheb * cheb, 0.0, 1.0);
}

/// A fight's light bounced to `world_pos` facing `n` (linear), and how
/// much of it the near probes cover (w). Black when no fight lights the
/// volume or the probes are off.
fn fight_bounce(world_pos: vec3<f32>, n: vec3<f32>, view_dir: vec3<f32>) -> vec4<f32> {
    let flags = ddgi.header.near_origin_flags.w;
    if (lights.enhanced & RT_GI_BIT) == 0u
        || (flags & (DDGI_LIVE | DDGI_FIGHT)) != (DDGI_LIVE | DDGI_FIGHT)
        || (flags & DDGI_FAR_ONLY) != 0
    {
        return vec4<f32>(0.0);
    }
    let origin = ddgi.header.near_origin_flags.xyz;
    let cell_bias = ddgi.header.origin_blocks.xyz * DDGI_NEAR_BLOCK;
    let spacing = max(ddgi.header.near_spacing_frame.xyz, vec3<f32>(0.1));
    let p_bias = world_pos + n * 0.12 + view_dir * 0.06;
    let d_rel = abs(p_bias - ddgi.header.cam_center.xyz) / (vec3<f32>(5.75, 2.15, 5.75) * spacing);
    let r = max(length(d_rel.xz), d_rel.y);
    if r >= 1.0 {
        return vec4<f32>(0.0);
    }
    let edge_fade = 1.0 - smoothstep(0.68, 1.0, r);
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
    for (var corner = 0; corner < 8; corner++) {
        let d = vec3<i32>(corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
        let cell = base_cell + d;
        if any(cell < origin) || any(cell >= origin + DDGI_NEAR_DIM) {
            continue;
        }
        let tri = select(1.0 - frac.x, frac.x, d.x == 1)
            * select(1.0 - frac.y, frac.y, d.y == 1)
            * select(1.0 - frac.z, frac.z, d.z == 1);
        if tri <= 1e-4 {
            continue;
        }
        let abs_cell = cell + cell_bias;
        let slot = (u32(abs_cell.x) & 15u) | ((u32(abs_cell.y) & 7u) << 4u) | ((u32(abs_cell.z) & 15u) << 7u);
        let cs = ddgi.probes[slot].cell_state;
        if cs.w <= 0 || any(cs.xyz != abs_cell) {
            continue;
        }
        let valid_w = 1.0 - smoothstep(0.25, 0.45, unpack2x16float(ddgi.probes[slot].irrad[0].y).y);
        if valid_w <= 1e-4 {
            continue;
        }
        cov_w = cov_w + tri * valid_w;
        let probe_pos = (vec3<f32>(cell) + vec3<f32>(0.5)) * spacing + ddgi.probes[slot].reloc.xyz;
        let to_p = probe_pos - p_bias;
        let dist = length(to_p);
        let dir_p = to_p / max(dist, 1e-4);
        let wrap_w = smoothstep(-0.15, 0.35, dot(dir_p, n));
        let dw = dir_p * dir_p;
        let vx = ddgi.probes[slot].vis[select(0u, 1u, dir_p.x > 0.0)];
        let vy = ddgi.probes[slot].vis[select(2u, 3u, dir_p.y > 0.0)];
        let vz = ddgi.probes[slot].vis[select(4u, 5u, dir_p.z > 0.0)];
        let vm = vx * dw.x + vy * dw.y + vz * dw.z;
        let cheb_w = max(ddgi_chebyshev(dist, vm.x, vm.y), 0.05);
        let w = tri * valid_w * max(wrap_w, 0.04) * cheb_w;
        let irr = ddgi_unpack_rgb(ddgi.dyn_irrad[slot].faces[ax]) * nw.x
            + ddgi_unpack_rgb(ddgi.dyn_irrad[slot].faces[ay]) * nw.y
            + ddgi_unpack_rgb(ddgi.dyn_irrad[slot].faces[az]) * nw.z;
        sum_irr = sum_irr + irr * w;
        sum_w = sum_w + w;
    }
    let irr = select(vec3<f32>(0.0), (sum_irr / max(sum_w, 1e-4)) * ddgi.header.bounce_params.z, sum_w > 1e-4);
    return vec4<f32>(irr, clamp(edge_fade * smoothstep(0.0, 0.25, cov_w), 0.0, 1.0));
}
}

// A vertex as the shaders below read it, from the mesh's attributes
// (`vertex_of`) or, for a shaped patch, from its lists.
struct Vertex {
    instance_index: u32,
    position: vec3<f32>,
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    sway: f32,
    base: vec3<f32>,
    color: vec4<f32>,
    ground: vec3<f32>,
    // The way the ground under a shaped tuft faces, in the tuft's space.
    up: vec3<f32>,
    // A shaped tuft's colour (`grass_blades`), 1 otherwise.
    tint: vec3<f32>,
    // A shaped tuft's kind of plant.
    kind: u32,
    // Whole to this distance², gone from the next (`fade_at`).
    near2: f32,
    far2: f32,
    // A shaped tuft's kind's flags (`grass_blades::KIND_*`).
    flags: u32,
    // A shaped tuft's half width and height in metres, 0 otherwise.
    size: vec2<f32>,
    // A real mesh's own normal in the world (`KIND_MESH`), 0 otherwise.
    normal: vec3<f32>,
    // The way out from the plant's middle, in the tuft's space, for a kind
    // shaded by `KIND_SHADED`; 0 otherwise.
    rounded: vec3<f32>,
    // The way the room's light around the tuft mostly comes from (the
    // world's), its length how much of the light comes that way
    // (`grass::probe_light_way`); 0 when unknown.
    light_way: vec3<f32>,
    // The floor's colour under the tuft (rgb), and the share of it this
    // vertex takes (`grass_blades::KindGpu::floor`).
    floor: vec4<f32>,
    // The share of the plant's cover taken away at this vertex: the top
    // card, while the camera does not look down on it.
    fade_out: f32,
    // The distance² from which the kind is one flat card (its kind's
    // `reach.z`), and whether this vertex is of that far card.
    flat2: f32,
    far_card: u32,
    // The share of the wind's lean it takes (`flora::Sway`'s lean), 1 for
    // grass, cards and blades.
    lean: f32,
    // Its frond's sway (`KIND_FRONDS`, `frond_turn`): x the frond's phase,
    // y the share of the frond's turn it takes, z how far (metres) it
    // flutters, w the flutter's phase here. 0 otherwise.
    frond: vec4<f32>,
    // From the point it turns about (its frond's root, or a stiff blade's
    // stalk) to it, in the tuft's space (metres).
    reach: vec3<f32>,
    // On a stiff blade, xyz from its frond's root to its stalk and w the
    // share of the frond's turn the stalk takes; 0 elsewhere.
    stalk: vec4<f32>,
    // The frond's turns at its tip (radians): x side to side, y its dip, z
    // the plant's tilt in a full gust and w its own tilt from side to side
    // (`flora::Sway::swing`).
    turns: vec4<f32>,
    // The frond's sway and the flutter, in radians a second; z how far
    // along the frond it is.
    rates: vec3<f32>,
}

// `Vertex::kind`'s bit for the card that lies on the ground.
const ON_GROUND: u32 = 256u;
// `grass_blades`'s kind flags.
const KIND_CARPET: u32 = 1u;
const KIND_FLAT_FAR: u32 = 2u;
const KIND_CAMERA_FADE: u32 = 4u;
const KIND_WIDEN: u32 = 8u;
const KIND_TOP: u32 = 16u;
const KIND_MESH: u32 = 32u;
const KIND_LIE: u32 = 64u;
const KIND_SHADED: u32 = 128u;
const KIND_FRONDS: u32 = 256u;

// A map of the shaped grass's plants, unlit and with no fade. `FLAT_KINDS`
// draws each kind in its flat colour (the flora file's `map`), and
// `FLAT_LAYERS` each layer in the colour of its height: feet pale green,
// hips yellow, head red, above blue. The cards on the ground under the
// carpet's kinds are dark green. Both off in the game; `grass::FloraView`
// turns one on through `GrassParams::shape.w`, for the shaped grass alone.
const FLAT_KINDS: u32 = 64u;
const FLAT_LAYERS: u32 = 128u;

fn flat_kinds() -> bool {
    var on = false;
@if(GRASS_SHAPED) {
    on = (u32(grass.shape.w) & FLAT_KINDS) != 0u;
}
    return on;
}

fn flat_layers() -> bool {
    var on = false;
@if(GRASS_SHAPED) {
    on = (u32(grass.shape.w) & FLAT_LAYERS) != 0u;
}
    return on;
}

fn tier_colour(tier: f32) -> vec3<f32> {
    switch u32(tier + 0.5) {
        case 0u: { return vec3<f32>(0.55, 0.8, 0.45); }
        case 1u: { return vec3<f32>(0.95, 0.85, 0.15); }
        case 2u: { return vec3<f32>(0.9, 0.15, 0.1); }
        default: { return vec3<f32>(0.2, 0.35, 0.95); }
    }
}

/// The place the plants are judged from: the scene camera's. The sun's
/// shadow pass is drawn from the sun, so it takes the camera's place from
/// `clock_list`.
fn judged_from() -> vec3<f32> {
@if(GRASS_SHADOW) {
    if clock_list.eye.w > 0.5 {
        return clock_list.eye.xyz;
    }
}
    return view.world_position;
}

@if(!PREPASS_PIPELINE && GRASS_CONTACT) {
@group(constants::MATERIAL_BIND_GROUP) @binding(11) var<storage, read> rain_map_params: rain_map::RainMapParams;
}

@if(!GRASS_SHAPED && !GRASS_STRAND && !GRASS_HANG_LEAF) {
struct Attributes {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) uv_b: vec2<f32>,
    @location(3) sway: f32,
    @location(4) base: vec3<f32>,
    @if(GRASS_VERTEX_LIT) @location(5) color: vec4<f32>,
    @if(GRASS_GROUND) @location(6) ground: vec3<f32>,
}

fn vertex_of(a: Attributes) -> Vertex {
    var v: Vertex;
    v.instance_index = a.instance_index;
    v.position = a.position;
    v.uv = a.uv;
    v.uv_b = a.uv_b;
    v.sway = a.sway;
    v.base = a.base;
    v.color = vec4<f32>(1.0);
@if(GRASS_VERTEX_LIT) {
    v.color = a.color;
}
    v.ground = vec3<f32>(1.0);
@if(GRASS_GROUND) {
    v.ground = a.ground;
}
    v.tint = vec3<f32>(1.0);
    v.kind = 0u;
    v.near2 = grass.shape.z;
    v.far2 = grass.shape.y;
    v.flags = 0u;
    v.size = vec2<f32>(0.0);
    v.lean = 1.0;
    return v;
}
}
@if(GRASS_SHAPED) {
// A shaped patch (`grass_blades`): the patch's tufts and the shapes a tuft
// takes, which every vertex is pulled from by its number in the mesh.
struct ShapeVertex {
    // xy across the ground in quads, z up as a share of the tuft's height,
    // w the share of the wind's push.
    place: vec4<f32>,
    // xy on the picture, z the blade's own brightness, w 1 on the card
    // that lies on the ground under a base layer tuft.
    uv: vec4<f32>,
    // What the shading of its plant measured (`grass_blades::PlantMeasure`):
    // x the way out from the plant's middle (folded), y its height and z
    // its reach as shares of the plant's, w how far along the plant it
    // stands, from the root to the tips.
    look: vec4<f32>,
    // Its frond (`grass_blades::find_fronds`): x a number the frond's
    // vertices share, y the share of the frond's turn it takes, z how much
    // it flutters, w how far along the frond it is.
    motion: vec4<f32>,
    // xyz its frond's root, as `place`, and w its way to its place in the
    // plant's simple form (packed, `far_way`).
    root: vec4<f32>,
    // On a stiff blade, xyz the point of its stem it hangs from, as
    // `place`, and w the share of the frond's turn that point takes; w
    // below 0 elsewhere.
    stalk: vec4<f32>,
}
// A kind of plant (`grass_blades::KindGpu`).
struct Kind {
    // rgb the colour at the root, w the height as a share of quad × size.
    low: vec4<f32>,
    // rgb the colour at the top, w the top card's cell (as u32 bits).
    high: vec4<f32>,
    // rgb its flat colour (`FLAT_KINDS`), w how high its layer stands.
    map: vec4<f32>,
    // x its cell of the sheet, y its flags, z the carpet's cell, w its
    // width against a quad (as f32 bits).
    info: vec4<u32>,
    // x whole to this distance², y gone from it, z flat from it (0: never),
    // w the share of the floor's colour it takes at its base.
    reach: vec4<f32>,
    // Its shading (`flora::Shading`), when `KIND_SHADED`: x occlusion, y
    // round, z through, w tips; and `vary` x how much one plant's colour
    // differs from the next, y how far its contact shadow's march looks
    // (metres), z how dark that shadow is at most.
    shading: vec4<f32>,
    vary: vec4<f32>,
    // Its leaves (`flora::Shading`): x relief, y sheen, z back; and its
    // back's tint (rgb) and brightness (w).
    leaf: vec4<f32>,
    back_tint: vec4<f32>,
    // Its fronds' sway (`flora::Sway`), when `KIND_FRONDS`: x lean, y bend,
    // z droop, w speed; and `flutter` x spread, y flutter, z its speed, w
    // swing.
    sway: vec4<f32>,
    flutter: vec4<f32>,
}
struct ShapeList {
    // x vertices a tuft, y shapes, z the sheet's cells across and down (0:
    // the uv is on the whole picture), w bit 1 a picture is sampled, bit 2
    // the vertices carry their own normals (`uv.w`, folded), bit 3 the
    // picture has a relief (`relief_texture`).
    counts: vec4<u32>,
    // The flora's wind (`flora::Wind`): x and y the distances (metres) over
    // which each plant's own motion fades out, z how strongly the plants
    // past them lean with the gusts against the near ones, w the longest
    // way of a corner to its place in the simple form (`far_way`).
    wind: vec4<f32>,
    kinds: array<Kind, 32>,
    vertices: array<ShapeVertex>,
}
struct ShapedTuft {
    // xyz its point (game space), w its turn.
    base_yaw: vec4<f32>,
    // xy its lightmap place, z its size, w its kind (5 bits) and shape.
    place: vec4<f32>,
    // rgb its ground light, w its ground's normal across (two snorm16).
    ground: vec4<f32>,
    colour: vec4<f32>,
    // rgb the floor's colour under it, w 1 where it is known.
    floor: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var<storage, read> tuft_list: array<ShapedTuft>;
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var<storage, read> shape_list: ShapeList;
// The relief of the picture's leaves (`grass_blades::relief`): r the height
// from the outline, g and b its slope across and up the picture.
@group(constants::MATERIAL_BIND_GROUP) @binding(12) var relief_texture: texture_2d<f32>;
// `shape_list.counts.w`'s bit for a picture with a relief.
const HAS_RELIEF: u32 = 4u;
// The maps of the leaves (`grass_blades::leaf_maps`), laid out as the
// picture: r and g a normal map's x and y (OpenGL's way, 0.5 flat), b the
// roughness, a the translucency.
@group(constants::MATERIAL_BIND_GROUP) @binding(13) var leaf_maps_texture: texture_2d<f32>;
// `shape_list.counts.w`'s bit for leaves with maps.
const HAS_LEAF_MAPS: u32 = 8u;

// A vertex of one plant of one of the cull's lists (`flora_cull.rs`): the
// vertex's number in its shape, and the plant's entry in the list, its
// number in the patch's tuft list with `FAR_CARD` set when the plant is
// drawn as its far flat card, and from bit `FORM_SHIFT` on how far it has
// changed to its simple form, of `FORM_WHOLE`.
struct Attributes {
    @builtin(instance_index) instance_index: u32,
    @builtin(vertex_index) vertex_index: u32,
    @location(0) tuft: u32,
}

const FAR_CARD: u32 = 0x80000000u;
const FORM_SHIFT: u32 = 23u;
const FORM_WHOLE: u32 = 255u;
const TUFT_NUMBER: u32 = 0x7fffffu;

// How much a shaped tuft differs from the next: its height by up to
// `TUFT_TALLER` either way, its lean by up to `TUFT_LEAN` (across, as a
// share of its height), its brightness by up to `TUFT_BRIGHTER` either way,
// and one tuft in `1 / (1 - TUFT_DRY_FROM)` turning dry by up to
// `TUFT_DRY` toward `DRY_TINT`.
const TUFT_TALLER: f32 = 0.22;
const TUFT_LEAN: f32 = 0.18;
const TUFT_BRIGHTER: f32 = 0.14;
const TUFT_DRY_FROM: f32 = 0.8;
const TUFT_DRY: f32 = 0.5;
const DRY_TINT: vec3<f32> = vec3<f32>(1.25, 1.05, 0.55);
// A shaped tuft stands this share of its height in the ground. Its cards
// are upright, so on a slope their bottom edge stood clear of the ground
// on one side, a straight line under the plants' dense base.
const TUFT_SINK: f32 = 0.12;
// The card under a base layer tuft (`grass_blades::kind::CARPET`) lies
// this many metres above the ground, on one tuft in `1 / CARPET_SHARE`,
// and is darkened by `CARPET_SHADE`, so a gap in the carpet reads as grass
// in shadow, not as soil.
const CARPET_LIFT: f32 = 0.03;
const CARPET_SHARE: f32 = 0.6;
const CARPET_SHADE: f32 = 0.7;
const CARPET_CELL: u32 = 9u;
// No card lies on ground steeper than this (the sine of 25 degrees): there
// a flat card sank into the curved bank on one side and floated on the
// other.
const CARPET_STEEPEST: f32 = 0.42;
// A real mesh (`KIND_MESH`) stands this many metres in the ground, so its
// base meets the ground on a slope.
const MESH_SINK_M: f32 = 0.02;
// A piece takes the floor's colour fully at its base and none from this
// height (metres) up. A piece that lies on the ground takes its kind's
// share all over.
const FLOOR_SPAN_M: f32 = 0.25;
// The top card (`KIND_TOP`) shows when the camera looks down on the plant
// at least this steeply (the sine of the angle below the horizon), and
// fully from the second.
const TOP_FROM: f32 = 0.2;
const TOP_FULL: f32 = 0.55;
// How fast a plant opens to the sky away from the base of its middle
// (`plant_open`): 1 opens evenly, more opens faster, and less keeps more
// of the plant's inside dark.
const OPEN_POWER: f32 = 0.6;

/// How open a point of a plant is to the sky, from 0 at the base of the
/// plant's middle to 1 at its top and its outer edge, from its height `up`
/// and its reach `reach` as shares of the plant's (`flora::Shading`'s
/// occlusion).
fn plant_open(up: f32, reach: f32) -> f32 {
    return saturate(1.0 - pow(1.0 - up, OPEN_POWER) * pow(1.0 - reach, OPEN_POWER));
}

/// A point `r` of a real mesh's template (`ShapeVertex::place`) in its
/// tuft's space, from the tuft's point: turned by the tuft's turn
/// (`turn` its cosine and sine), sized, leaned by `lean` times its height
/// share, and sheared to follow the ground's slope, as `vertex_of` places
/// the mesh's own vertices.
fn in_tuft(r: vec3<f32>, turn: vec2<f32>, wide: f32, tall: f32, lean: vec2<f32>, slope: vec2<f32>, level: f32) -> vec3<f32> {
    let across = vec2<f32>(r.x * turn.x - r.y * turn.y, r.x * turn.y + r.y * turn.x) * wide;
    return vec3<f32>(across + lean * r.z, r.z * tall - MESH_SINK_M - dot(slope, across) / level);
}

/// `v` turned by the smallest turn that takes straight up (game space, Z
/// up) to `up`, which need not be of unit length.
fn onto_ground(v: vec3<f32>, up: vec3<f32>) -> vec3<f32> {
    let n = normalize(up);
    let k = vec3<f32>(-n.y, n.x, 0.0);
    let c = n.z;
    return v * c + cross(k, v) + k * (dot(k, v) / (1.0 + c));
}

/// A unit normal folded onto an octahedron (`grass_blades::octahedron_bits`).
fn unfold(bits: u32) -> vec3<f32> {
    let f = unpack2x16snorm(bits);
    var n = vec3<f32>(f.x, f.y, 1.0 - abs(f.x) - abs(f.y));
    if n.z < 0.0 {
        n = vec3<f32>(
            (1.0 - abs(f.y)) * select(-1.0, 1.0, f.x >= 0.0),
            (1.0 - abs(f.x)) * select(-1.0, 1.0, f.y >= 0.0),
            n.z,
        );
    }
    return normalize(n);
}

/// A corner's way to its place in its plant's simple form
/// (`grass_blades`'s `far_bits`), in the units of `ShapeVertex::place`.
fn far_way(bits: u32) -> vec3<f32> {
    let steps = vec3<u32>(bits & 1023u, (bits >> 10u) & 1023u, (bits >> 20u) & 1023u);
    return (vec3<f32>(steps) / 511.0 - vec3<f32>(1.0)) * shape_list.wind.w;
}

/// Four numbers from 0 to 1 that stay with the tuft at `base`.
fn tuft_dice(base: vec3<f32>) -> vec4<f32> {
    var h = vec4<u32>(bitcast<vec3<u32>>(base), 0x9e3779b9u);
    h = h * 1664525u + 1013904223u;
    h.x += h.y * h.w; h.y += h.z * h.x; h.z += h.x * h.y; h.w += h.y * h.z;
    h = h ^ (h >> vec4<u32>(16u));
    h.x += h.y * h.w; h.y += h.z * h.x; h.z += h.x * h.y; h.w += h.y * h.z;
    return vec4<f32>(h >> vec4<u32>(8u)) / 16777216.0;
}

/// The corners of a flat card, as two triangles: across from 0 to 1 and up
/// from 0 to 1.
fn flat_corner(c: u32) -> vec2<f32> {
    switch c {
        case 0u: { return vec2<f32>(0.0, 0.0); }
        case 1u, 3u: { return vec2<f32>(1.0, 0.0); }
        case 4u: { return vec2<f32>(1.0, 1.0); }
        default: { return vec2<f32>(0.0, 1.0); }
    }
}

/// The way packed by `grass_blades::light_way_bits`: three 10-bit numbers
/// from -1 to 1.
fn light_way_of(bits: u32) -> vec3<f32> {
    let tenths = vec3<u32>(bits & 1023u, (bits >> 10u) & 1023u, (bits >> 20u) & 1023u);
    return vec3<f32>(tenths) / 1023.0 * 2.0 - vec3<f32>(1.0);
}

fn vertex_of(a: Attributes) -> Vertex {
    let per = max(shape_list.counts.x, 1u);
    let far = (a.tuft & FAR_CARD) != 0u;
    let tuft = tuft_list[min(a.tuft & TUFT_NUMBER, max(arrayLength(&tuft_list), 1u) - 1u)];
    let corner_index = min(a.vertex_index, per - 1u);
    let bits = bitcast<u32>(tuft.place.w);
    let variant = bits & 31u;
    let shape = min(bits >> 5u, max(shape_list.counts.y, 1u) - 1u);
    var corner = shape_list.vertices[shape * per + corner_index];
    let form = f32((a.tuft >> FORM_SHIFT) & FORM_WHOLE) / f32(FORM_WHOLE);
    if form > 0.0 {
        corner.place = vec4<f32>(
            corner.place.xyz + form * far_way(bitcast<u32>(corner.root.w)),
            corner.place.w,
        );
    }
    let kind = shape_list.kinds[variant];
    let flags = kind.info.y;
    let quad = grass.shape.x;
    let dice = tuft_dice(tuft.base_yaw.xyz);
    let tall = quad * tuft.place.z * kind.low.w * (1.0 + TUFT_TALLER * (2.0 * dice.x - 1.0));
    // A kind that widens with its size is as wide against its height as
    // its cell; else its cards are a quad wide, as the first ones were.
    var wide = quad * bitcast<f32>(kind.info.w);
    if (flags & KIND_WIDEN) != 0u {
        wide = wide * tuft.place.z;
    }
    let turn = tuft.base_yaw.w;
    let c = cos(turn);
    let s = sin(turn);
    let across = vec2<f32>(
        corner.place.x * c - corner.place.y * s,
        corner.place.x * s + corner.place.y * c,
    ) * wide;
    var v: Vertex;
    v.instance_index = a.instance_index;
    v.flags = flags;
    v.size = vec2<f32>(0.5 * wide, tall);
    v.near2 = kind.reach.x;
    v.far2 = kind.reach.y;
    v.flat2 = kind.reach.z;
    v.far_card = select(0u, 1u, far);
    let lean_turn = dice.y * 6.2831853;
    let lean_way = vec2<f32>(cos(lean_turn), sin(lean_turn));
    let lean = lean_way * (TUFT_LEAN * dice.z * corner.place.z * tall);
    v.position = tuft.base_yaw.xyz + vec3<f32>(across + lean, (corner.place.z - TUFT_SINK) * tall);
    v.uv = corner.uv.xy;
    v.sway = corner.place.w;
    v.lean = 1.0;
    let has_normals = (shape_list.counts.w & 2u) != 0u;
    let on_ground = !has_normals && corner.uv.w > 0.5 && corner.uv.w < 1.5;
    let on_top = !has_normals && corner.uv.w > 1.5;
    var cell_kind = kind.info.x;
    let slope = unpack2x16snorm(bitcast<u32>(tuft.ground.w));
    let level = sqrt(max(1.0 - dot(slope, slope), 0.05));
    let floor_share = kind.reach.w * tuft.floor.w;
    let shaded = (flags & KIND_SHADED) != 0u && !on_ground && !on_top;
    // The shading's darkening toward the plant's base and middle, and its
    // light tips and dark stem side (`flora::Shading`).
    var look_shade = 1.0;
    if shaded {
        let out_way = unfold(bitcast<u32>(corner.look.x));
        v.rounded = vec3<f32>(out_way.x * c - out_way.y * s, out_way.x * s + out_way.y * c, out_way.z);
        look_shade = mix(1.0 - kind.shading.x, 1.0, plant_open(corner.look.y, corner.look.z))
            * (1.0 + kind.shading.w * (2.0 * corner.look.w - 1.0));
    }
    if (flags & KIND_MESH) != 0u {
        // A real mesh: its base on the ground, sheared to follow its slope.
        // A piece that lies on the ground is turned onto it instead, with
        // no lean.
        let up_m = corner.place.z * tall;
        let own = unfold(bitcast<u32>(corner.uv.w));
        var turned = vec3<f32>(own.x * c - own.y * s, own.x * s + own.y * c, own.z);
        if (flags & KIND_LIE) != 0u {
            // A piece that lies down is turned so its up is the ground's
            // normal: a shear on a steep face stood it on its edge.
            let ground_up = vec3<f32>(slope, level);
            let offset = onto_ground(vec3<f32>(across, up_m - MESH_SINK_M), ground_up);
            v.position = tuft.base_yaw.xyz + offset;
            turned = onto_ground(turned, ground_up);
        } else {
            v.position = tuft.base_yaw.xyz
                + vec3<f32>(across + lean, up_m - MESH_SINK_M - dot(slope, across) / level);
        }
        // In the tuft's own space; `vertex` turns it into the world's.
        v.normal = turned;
        if (flags & KIND_FRONDS) != 0u {
            // The frond's root, and a stiff blade's stalk, placed as the
            // vertices are.
            let lean_by = TUFT_LEAN * dice.z * tall;
            let root = tuft.base_yaw.xyz + in_tuft(corner.root.xyz, vec2<f32>(c, s), wide, tall, lean_way * lean_by, slope, level);
            v.reach = v.position - root;
            if corner.stalk.w >= 0.0 {
                let stalk = tuft.base_yaw.xyz + in_tuft(corner.stalk.xyz, vec2<f32>(c, s), wide, tall, lean_way * lean_by, slope, level);
                v.reach = v.position - stalk;
                v.stalk = vec4<f32>(stalk - root, corner.stalk.w);
            }
            // Each frond its own phase, amount and speed, and each plant its
            // own: three numbers from the frond's and the plant's dice.
            let m = corner.motion;
            let pick = fract(m.x * vec3<f32>(1.0, 7.13, 3.71) + dice.xyz);
            let spread = kind.flutter.x;
            let amount = 1.0 + 0.5 * spread * (2.0 * pick.y - 1.0);
            v.lean = 0.0;
            v.frond = vec4<f32>(
                6.2831853 * pick.x,
                m.y,
                kind.flutter.y * tall * m.z,
                dot(corner.place.xyz, vec3<f32>(61.0, 47.0, 37.0)),
            );
            v.turns = vec4<f32>(
                kind.sway.y * amount,
                kind.sway.z * amount,
                kind.sway.x,
                kind.flutter.w * amount,
            );
            v.rates = vec3<f32>(
                6.2831853 * kind.sway.w * (1.0 + 0.3 * spread * (2.0 * pick.z - 1.0)),
                6.2831853 * kind.flutter.z * (0.85 + 0.3 * pick.y),
                m.w,
            );
        }
        var share = floor_share;
        if (flags & KIND_LIE) == 0u {
            share = share * (1.0 - smoothstep(0.0, FLOOR_SPAN_M, up_m));
        }
        v.floor = vec4<f32>(tuft.floor.rgb, share);
    } else {
        v.floor = vec4<f32>(tuft.floor.rgb, floor_share * (1.0 - smoothstep(0.0, FLOOR_SPAN_M, corner.place.z * tall)));
    }
    if on_top {
        if (flags & KIND_TOP) == 0u {
            v.position = tuft.base_yaw.xyz;
        } else {
            // The card across the plant shows when the camera looks down
            // on it.
            let world_from_local = world_from_local_of(a.instance_index);
            let base_world = (world_from_local * vec4<f32>(tuft.base_yaw.xyz, 1.0)).xyz;
            let down = normalize(base_world - judged_from()).y * -1.0;
            v.fade_out = 1.0 - smoothstep(TOP_FROM, TOP_FULL, down);
            v.position = tuft.base_yaw.xyz
                + vec3<f32>(across + lean, (corner.place.z - TUFT_SINK) * tall - dot(slope, across) / level);
            cell_kind = bitcast<u32>(kind.high.w);
        }
    }
    if on_ground {
        if (flags & KIND_CARPET) == 0u || fract(dice.w * 13.7 + dice.y) > CARPET_SHARE || length(slope) > CARPET_STEEPEST {
            v.position = tuft.base_yaw.xyz;
        } else {
            let up = sqrt(max(1.0 - dot(slope, slope), 0.05));
            v.position = tuft.base_yaw.xyz + vec3<f32>(across, CARPET_LIFT - dot(slope, across) / up);
        }
        cell_kind = kind.info.z;
    }
    // Far away, a kind that turns flat is one card turned to the camera:
    // the template's first six corners make it. The cull (`flora_cull.wesl`)
    // judges the distance, and draws such a plant from its patch's list of
    // far cards, six corners a plant.
    if (flags & KIND_FLAT_FAR) != 0u && (flags & KIND_MESH) == 0u && kind.reach.z > 0.0 {
        let world_from_local = world_from_local_of(a.instance_index);
        let to_eye = judged_from() - (world_from_local * vec4<f32>(tuft.base_yaw.xyz, 1.0)).xyz;
        if far {
            let c = corner_index;
            if c < 6u {
                // The camera's side in the tuft's own space: the mesh only
                // turns and moves, so its transpose turns back.
                let turn_back = transpose(mat3x3<f32>(
                    world_from_local[0].xyz,
                    world_from_local[1].xyz,
                    world_from_local[2].xyz,
                ));
                let way = turn_back * to_eye;
                let side = normalize(vec2<f32>(-way.y, way.x) + vec2<f32>(1e-5, 0.0));
                let f = flat_corner(c);
                v.position = tuft.base_yaw.xyz + vec3<f32>(side * (f.x - 0.5) * wide, (f.y - TUFT_SINK) * tall);
                v.uv = f;
                v.sway = f.y;
                look_shade = 1.0;
            } else {
                v.position = tuft.base_yaw.xyz;
            }
            cell_kind = kind.info.x;
        }
    }
    let columns = shape_list.counts.z;
    if columns != 0u {
        let cell = vec2<f32>(f32(cell_kind % columns), f32(cell_kind / columns));
        // A sheet's cells keep a texel clear at their edges.
        v.uv = (clamp(v.uv, vec2<f32>(0.004), vec2<f32>(0.996)) + cell) / f32(columns);
    }
    v.up = vec3<f32>(slope, level);
    v.kind = variant;
    v.uv_b = tuft.place.xy;
    v.base = tuft.base_yaw.xyz;
    v.color = tuft.colour;
    v.light_way = light_way_of(bitcast<u32>(tuft.colour.w));
    v.ground = tuft.ground.rgb;
    let vary = select(1.0, kind.vary.x, (flags & KIND_SHADED) != 0u);
    let dry = TUFT_DRY * vary * smoothstep(TUFT_DRY_FROM, 1.0, dice.w);
    let bright = 1.0 + TUFT_BRIGHTER * vary * (2.0 * fract(dice.x * 7.31 + dice.z) - 1.0);
    v.tint = mix(kind.low.rgb, kind.high.rgb, corner.place.w) * corner.uv.z * look_shade
        * mix(vec3<f32>(1.0), DRY_TINT, min(dry, 1.0)) * max(bright, 0.0);
    if on_ground {
        v.tint = kind.low.rgb * CARPET_SHADE * bright;
        v.kind = variant | ON_GROUND;
    }
    return v;
}
}

/// The picture at `uv` (the view's mip bias, as on the scene's surfaces):
/// solid white for a shape with no picture.
fn art_at(uv: vec2<f32>) -> vec4<f32> {
@if(GRASS_SHAPED) {
    if shape_list.counts.w == 0u {
        return vec4<f32>(1.0);
    }
}
    return textureSampleBias(art_texture, art_sampler, uv, view.mip_bias);
}

/// Whether a doorway hides the point `position` of the grass.
fn behind_opening(position: vec3<f32>) -> bool {
@if(DOORWAY) {
    if (u32(grass.shape.w) & CUT) != 0u {
        return hidden_by_doorway(position);
    }
}
    return false;
}

// The prepass and the main pass must place every texel at the same depth:
// the main pass draws only where its depth is at least the prepass's, and
// the main pass of the flora and of the hanging plants on the Ultra path
// only where it is equal (`GRASS_DEPTH_EQUAL`). Without `@invariant` the two pipelines may compute the position with
// different rounding, and whole tufts then went missing from the main pass,
// showing the clear colour.
@if(!GRASS_STRAND && !GRASS_HANG_LEAF) {
@if(PREPASS_PIPELINE) {
struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(1) world_position: vec3<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(2) previous_world_position: vec3<f32>,
    @if(GRASS_CONTACT) @location(3) fade: f32,
    @if(GRASS_SHAPED) @location(4) @interpolate(flat) change: f32,
}
} @else {
struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) uv_b: vec2<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) fade: f32,
    @if(GRASS_VERTEX_LIT) @location(4) color: vec3<f32>,
    @if(GRASS_CONTACT) @location(5) sway: f32,
    @if(GRASS_CONTACT) @location(6) @interpolate(flat) base: vec3<f32>,
    @if(GRASS_CONTACT) @location(7) @interpolate(flat) origin: vec3<f32>,
    @if(GRASS_CONTACT) @location(8) @interpolate(flat) ground: vec3<f32>,
    @if(GRASS_SHAPED) @location(9) tint: vec3<f32>,
    @if(GRASS_SHAPED) @location(10) @interpolate(flat) kind: u32,
    @if(GRASS_SHAPED) @location(11) normal: vec3<f32>,
    @if(GRASS_SHAPED) @location(12) floor: vec4<f32>,
    @if(GRASS_SHAPED) @location(13) rounded: vec3<f32>,
    @if(GRASS_SHAPED) @location(14) @interpolate(flat) light_way: vec3<f32>,
    // The far card's change, and the way the ground faces: its X and its Z.
    @if(GRASS_SHAPED) @location(15) @interpolate(flat) change_up: vec3<f32>,
}
}
}

// The sway eases in from this share of the near radius² (12 m of 15 m).
const SWAY_EASE: f32 = 0.64;

/// How far the wind pushes a vertex (`sway` its share) of the cluster at
/// `base`, seen from `eye`, `seconds` into the sway's clock. The wind in
/// Bevy's space: game +X is Bevy's +X, game +Y its -Z.
///
/// KOTOR's own grass sways as one wave that rolls across the ground, at one
/// speed and along the wind only, still past the near radius and easing in
/// from inside it. The flora's cards and blades (`GRASS_SHAPED`) each sway
/// on their own: each tuft at its own speed (0.7 to 1.3 times the wave's)
/// and by its own amount (0.75 to 1.25 times), in the gusts that come and go
/// over the ground (`gust_at`), and a little across the wind. Their push in
/// the gusts goes on at every distance (`wind_shares`); their own swing
/// fades out with distance.
fn pushed(base: vec3<f32>, eye: vec3<f32>, sway: f32, seconds: f32) -> vec2<f32> {
    let to_eye = base - eye;
    let distance2 = dot(to_eye, to_eye);
    let near2 = grass.shape.z;
    let wind = vec2<f32>(grass.wind.x, -grass.wind.y);
    var near = 1.0 - smoothstep(near2 * SWAY_EASE, near2, distance2);
    var push = vec2<f32>(0.0);
@if(GRASS_SHAPED) {
    let shares = wind_shares(distance2);
    near = 1.0;
    let dice = fract(sin(vec3<f32>(
        dot(base.xz, vec2<f32>(12.9898, 78.233)),
        dot(base.xz, vec2<f32>(39.3468, 11.135)),
        dot(base.xz, vec2<f32>(73.156, 52.235)),
    )) * 43758.5453);
    let wave = gust_at(vec3<f32>(base.x, -base.z, base.y), seconds);
    let amount = 0.75 + 0.5 * dice.z;
    var along = (0.35 + 0.45 * wave) * amount * shares.y;
    var across = 0.0;
    if shares.x > 0.0 {
        let rate = 1.7 * (0.7 + 0.6 * dice.y);
        let own = sin(seconds * rate + 6.2831853 * dice.x);
        along += 0.3 * own * amount * shares.x;
        across = 0.3 * sin(seconds * rate * 1.37 + 6.2831853 * dice.y) * (0.5 + 0.5 * wave) * amount * shares.x;
    }
    push = wind * along + vec2<f32>(-wind.y, wind.x) * across;
} @else {
    let gust = 0.6 + 0.4 * sin(seconds * 1.7 + base.x * 0.3 + base.z * 0.3 + clock_list.phase.x);
    push = wind * gust;
}
    return push * sway * grass.shape.x * near;
}

/// The flora's two parts of the wind at distance² `distance2` from the
/// camera (`flora::Wind`): x how much of each plant's own motion is left,
/// whole to `shape_list.wind.x` metres and gone at `.y`, and y how strongly
/// the plant leans and bends with the gusts, 1 near and `.z` from `.y` on.
fn wind_shares(distance2: f32) -> vec2<f32> {
    var shares = vec2<f32>(1.0);
@if(GRASS_SHAPED) {
    let wind = shape_list.wind;
    let own = 1.0 - smoothstep(wind.x, wind.y, sqrt(distance2));
    shares = vec2<f32>(own, mix(wind.z, 1.0, own));
}
    return shares;
}

// A frond keeps this share of its motion in a still area, takes the whole
// of it in a wind of strength 1 (`grass::GrassParams::wind`), and at most
// `FROND_STRONGEST` of it.
const FROND_STILL: f32 = 0.35;
const FROND_STRONGEST: f32 = 1.3;
// A frond's tip answers the wind this many seconds after its root.
const FROND_LAG_S: f32 = 0.35;
// A stiff blade rocks this far (radians of the sway) behind its stem.
const BLADE_LAG: f32 = 0.8;

/// How strong the wind's gust is at a plant at `base` (game space), `seconds`
/// into the sway's clock: from 0 in a lull to 1. In an area whose plants share
/// its wind, it is the gust that the trees and the cloth feel too. Elsewhere it
/// is two slow waves that never line up, so the gusts come and go unevenly, and
/// neighbours a few metres apart take them at different moments.
fn gust_at(base: vec3<f32>, seconds: f32) -> f32 {
    if grass.wind.z > 0.0 {
        let strength = length(grass.wind.xy);
        let way = select(vec2<f32>(0.70710678), grass.wind.xy / max(strength, 1e-4), strength > 1e-4);
        let gust = area_gust(dot(base.xy, way), base.x * way.y - base.y * way.x, seconds, grass.wind.z);
        return mix(grass.wind.w, 1.0, gust);
    }
    let a = sin(0.83 * seconds + 0.21 * base.x + 0.17 * base.y);
    let b = sin(0.31 * seconds + 0.13 * base.y - 0.11 * base.x + 1.7);
    return saturate(0.45 + 0.35 * a + 0.3 * b);
}

/// How far (the tuft's space, metres) the wind moves a vertex of a frond of
/// a plant at `base` (game space), seen from `eye`, `seconds` into the
/// sway's clock (`KIND_FRONDS`). The frond turns about its own root by
/// small angles that grow toward its tip, so its root and the plant's crown
/// stay still and its length is kept: from side to side about the upright,
/// with its own timing, down a little in a gust, and with the whole plant a
/// little downwind in a gust. Its tip follows its root `FROND_LAG_S` later.
/// Its leaflets' edges flutter slightly while a gust blows. Every term is a
/// smooth function of the vertex's place on its frond, so the mesh does not
/// tear.
///
/// The turns in the gusts, down and downwind, go on at every distance, by
/// the gust share of `wind_shares`. The frond's own motion, from side to
/// side, its tilt and its flutter, takes the own share, and is not worked
/// out where that share is nothing.
fn frond_turn(base: vec3<f32>, base_world: vec3<f32>, eye: vec3<f32>, vertex: Vertex, seconds: f32) -> vec3<f32> {
    let to_eye = base_world - eye;
    let shares = wind_shares(dot(to_eye, to_eye));
    let wind = grass.wind.xy;
    let strength = length(wind);
    let way = select(vec2<f32>(0.70710678), wind / max(strength, 1e-4), strength > 1e-4);
    let power = mix(FROND_STILL, 1.0, min(strength, 1.0)) * min(max(strength, 1.0), FROND_STRONGEST);
    let later = seconds - FROND_LAG_S * vertex.rates.z;
    let gust = gust_at(base, later);
    let up = vec3<f32>(0.0, 0.0, 1.0);
    let flat = vec3<f32>(vertex.reach.xy, 0.0);
    let out_way = select(vec3<f32>(way, 0.0), flat / max(length(flat), 1e-5), dot(flat, flat) > 1e-10);
    let downwind = cross(up, vec3<f32>(way, 0.0)) * (vertex.turns.z * gust);
    let stiff = vertex.stalk.w > 0.0 || dot(vertex.stalk.xyz, vertex.stalk.xyz) > 0.0;
    // The turns in the gusts.
    let lean = shares.y * power;
    var moved = cross((cross(up, out_way) * (vertex.turns.y * gust) + downwind) * (vertex.frond.y * lean), vertex.reach);
    var stalk_way = vec3<f32>(way, 0.0);
    if stiff {
        // A stiff blade follows its stalk, which moves with its stem, and
        // rocks about it as one piece, a little behind the stem.
        let stalk_flat = vec3<f32>(vertex.stalk.xy, 0.0);
        stalk_way = select(stalk_way, stalk_flat / max(length(stalk_flat), 1e-5), dot(stalk_flat, stalk_flat) > 1e-10);
        moved = cross((cross(up, stalk_way) * (vertex.turns.y * gust) + downwind) * (vertex.stalk.w * lean), vertex.stalk.xyz)
            + cross(cross(up, out_way) * (vertex.turns.y * gust * lean), vertex.reach);
    }
    if shares.x <= 0.0 {
        return moved;
    }
    // The frond's own motion.
    let own = shares.x * power;
    let phase = later * vertex.rates.x + vertex.frond.x;
    let side = 0.65 * sin(phase) + 0.35 * sin(1.83 * phase + 2.1);
    // The tilt from side to side (`swing`): about a level axis, mostly
    // along the wind and a little off it, by the frond's own dice, with its
    // own timing, so an upright blade moves where turning about the
    // upright would only spin it.
    let off = 0.6 * sin(vertex.frond.x);
    let swing_way = vec3<f32>(way.x * cos(off) - way.y * sin(off), way.x * sin(off) + way.y * cos(off), 0.0);
    let swing = 0.65 * sin(1.13 * phase + 1.3) + 0.35 * sin(1.71 * phase + 0.4);
    let tilt = cross(up, swing_way) * (vertex.turns.w * swing * (0.5 + 0.7 * gust));
    let spin = up * (vertex.turns.x * side * (0.6 + 0.6 * gust)) + tilt;
    if stiff {
        let rock = 0.65 * sin(phase - BLADE_LAG) + 0.35 * sin(1.83 * phase + 0.7);
        let blade_swing = 0.65 * sin(1.13 * phase + 1.3 - BLADE_LAG) + 0.35 * sin(1.71 * phase + 0.4 - BLADE_LAG);
        let blade_spin = up * (vertex.turns.x * rock * (0.6 + 0.6 * gust))
            + cross(up, swing_way) * (vertex.turns.w * blade_swing * (0.5 + 0.7 * gust));
        moved += cross(spin * (vertex.stalk.w * own), vertex.stalk.xyz)
            + cross(blade_spin * own, vertex.reach);
    } else {
        moved += cross(spin * (vertex.frond.y * own), vertex.reach);
    }
    let flutter = vertex.frond.z * gust * gust * sin(seconds * vertex.rates.y + vertex.frond.w + vertex.frond.x);
    moved.z += flutter * own;
    return moved;
}

/// The vertex in the world, swayed, of a cluster at `base`. KOTOR's own
/// grass is still from the near radius on, where `pushed` eases to exactly
/// nothing, so its sway is not worked out there. The flora's plants lean
/// with the gusts to where they fade out.
fn swayed(world_from_local: mat4x4<f32>, vertex: Vertex, base: vec3<f32>, eye: vec3<f32>, seconds: f32) -> vec3<f32> {
    var position = vertex.position;
    let to_eye = base - eye;
    var sways = dot(to_eye, to_eye) < grass.shape.z;
@if(GRASS_SHAPED) {
    let shares = wind_shares(dot(to_eye, to_eye));
    sways = shares.x > 0.0 || shares.y > 0.0;
}
    if sways && (vertex.flags & KIND_FRONDS) != 0u {
        position += frond_turn(vertex.base, base, eye, vertex, seconds);
    }
    var world = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(position, 1.0)
    ).xyz;
    // A plant that turns by its fronds is not pushed as well.
    if sways && vertex.lean > 0.0 {
        let push = pushed(base, eye, vertex.sway, seconds) * vertex.lean;
        world.x += push.x;
        world.z += push.y;
    }
    return world;
}

/// The cluster's own point, so its four corners agree.
fn base_of(world_from_local: mat4x4<f32>, vertex: Vertex) -> vec3<f32> {
    return mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.base, 1.0)
    ).xyz;
}

/// The cluster's alpha at `base`: whole to the near radius² `near2`,
/// nothing at the far one `far2`.
fn fade_at(base: vec3<f32>, near2: f32, far2: f32) -> f32 {
    if flat_kinds() || flat_layers() {
        return 1.0;
    }
    let to_eye = base - judged_from();
    let distance2 = dot(to_eye, to_eye);
    return clamp(1.0 - (distance2 - near2) / (far2 - near2), 0.0, 1.0);
}

/// Whether the cluster at `base` is past the far radius² `far2`: then its
/// corners go to one point and nothing is drawn.
fn beyond(base: vec3<f32>, far2: f32) -> bool {
    if flat_kinds() || flat_layers() {
        return false;
    }
    let to_eye = base - judged_from();
    return dot(to_eye, to_eye) >= far2;
}

// A plant that fades for the main character (`KIND_CAMERA_FADE`) keeps
// `CAMERA_KEPT` of its texels when any of it can stand between the camera
// and the character's chest. The whole plant fades as one, judged from its
// middle: it fades fully when its middle is within half the radius
// `clock_list.focus.w` plus `CAMERA_REACH_KEPT` of its own reach of the
// line from the camera to the chest, and not at all past the radius plus
// its whole reach. Its reach is the larger of its half width and half
// height. A plant level with the character still fades, and one more than
// `CAMERA_BEHIND` of the line's length behind the chest does not. The
// camera must be within `CAMERA_NEAR2` (metres²) of the character, as a
// third-person camera is.
const CAMERA_KEPT: f32 = 0.12;
const CAMERA_NEAR2: f32 = 64.0;
const CAMERA_REACH_KEPT: f32 = 0.6;
const CAMERA_BEHIND: f32 = 0.15;

/// How much of a plant whose middle is at `middle` and whose reach is
/// `reach` metres it keeps, when it fades for the main character.
fn camera_fade(middle: vec3<f32>, reach: f32, flags: u32) -> f32 {
    if (flags & KIND_CAMERA_FADE) == 0u || clock_list.focus.w <= 0.0 {
        return 1.0;
    }
    let eye = view.world_position;
    let line = clock_list.focus.xyz - eye;
    let length2 = dot(line, line);
    if length2 > CAMERA_NEAR2 || length2 < 0.01 {
        return 1.0;
    }
    let along = dot(middle - eye, line) / length2;
    let t = clamp(along, 0.0, 1.0);
    let off = length(middle - (eye + line * t));
    let radius = clock_list.focus.w;
    let inside = (1.0 - smoothstep(0.5 * radius + CAMERA_REACH_KEPT * reach, radius + reach, off))
        * (1.0 - smoothstep(1.0, 1.0 + CAMERA_BEHIND, along));
    return mix(1.0, CAMERA_KEPT, inside);
}

/// The middle of the plant of `vertex`, and its reach (`camera_fade`).
fn plant_middle(world_from_local: mat4x4<f32>, vertex: Vertex) -> vec4<f32> {
    let middle = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.base + vec3<f32>(0.0, 0.0, 0.5 * vertex.size.y), 1.0)
    ).xyz;
    return vec4<f32>(middle, max(vertex.size.x, 0.5 * vertex.size.y));
}

// A piece that lies on the ground (`KIND_LIE`) becomes its far card, a
// picture of it seen from above (`grass_blades::top_views`), over this many
// metres from its kind's flat distance on (`grass_blades::LIE_FLAT_BAND_M`).
const LIE_FLAT_BAND_M: f32 = 1.0;

/// How far a piece that lies on the ground at `base` has changed to its far
/// card, from 0 at its kind's flat distance to 1 `LIE_FLAT_BAND_M` further;
/// -1 for any other plant. In the band the cull draws both. The piece
/// keeps the pixels whose dither is below 1 less this share, and the card
/// the others (`kept`), so the two share the pixels and none is drawn
/// twice or left empty.
fn lie_change(vertex: Vertex, base: vec3<f32>) -> f32 {
    let lies = (vertex.flags & (KIND_LIE | KIND_FLAT_FAR)) == (KIND_LIE | KIND_FLAT_FAR);
    if !lies || vertex.flat2 <= 0.0 || flat_kinds() || flat_layers() {
        return -1.0;
    }
    let distance = length(base - judged_from());
    return clamp((distance - sqrt(vertex.flat2)) / LIE_FLAT_BAND_M, 0.0, 1.0);
}

/// The fade `fade` of a plant at `base` with its change to its far card
/// (`lie_change`): a piece keeps its share of it. A far card keeps its
/// fade, and takes its share from `card_change`.
fn with_lie_change(fade: f32, vertex: Vertex, base: vec3<f32>) -> f32 {
    let change = lie_change(vertex, base);
    if change < 0.0 || vertex.far_card != 0u {
        return fade;
    }
    return fade * (1.0 - change);
}

/// A far card's share of its change in its band (`lie_change`), or -1
/// outside the band and for everything that is not a far card (`kept`).
fn card_change(vertex: Vertex, base: vec3<f32>) -> f32 {
    let change = lie_change(vertex, base);
    if vertex.far_card == 0u || change < 0.0 || change >= 1.0 {
        return -1.0;
    }
    return change;
}

/// Whether the Ultra path keeps the texel of alpha `alpha` at `pixel`: past
/// the alpha test, and by a dither of this frame's (`clock.w`) below
/// `alpha` times the cluster's `fade`. A far card in its band (`change`
/// from 0 to 1, `card_change`) keeps only the pixels whose dither is at
/// least `fade` times 1 less its change: the ones its piece leaves, as the
/// piece keeps those below its fade times 1 less the change
/// (`with_lie_change`).
fn kept(alpha: f32, fade: f32, change: f32, pixel: vec2<f32>) -> bool {
@if(GRASS_SHADOW) {
    // The sun's shadow takes no dither, so it does not flicker.
    return alpha > ALPHA_TEST && fade > 0.5 && (change < 0.0 || change >= 0.5);
}
    let shifted = pixel + vec2<f32>(5.588238 * clock_list.now.w);
    let dither = fract(52.9829189 * fract(dot(shifted, vec2<f32>(0.06711056, 0.00583715))));
    let card = change < 0.0 || dither >= fade * (1.0 - change);
    return alpha > ALPHA_TEST && alpha * fade > dither && card;
}

@if(!GRASS_STRAND && !GRASS_HANG_LEAF) {
/// The far card's change of the texel `in` (`card_change`), -1 for every
/// other plant and for KOTOR's own grass.
fn change_in(in: Varyings) -> f32 {
    var change = -1.0;
@if(GRASS_SHAPED && PREPASS_PIPELINE) {
    change = in.change;
}
@if(GRASS_SHAPED && !PREPASS_PIPELINE) {
    change = in.change_up.x;
}
    return change;
}
}

@if(GRASS_STRAND || GRASS_HANG_LEAF) {
/// How much of a hanging plant `dist` metres from the eye is left.
fn hang_fade(dist: f32) -> f32 {
    return 1.0 - smoothstep(sqrt(grass.shape.z), sqrt(grass.shape.y), dist);
}

// How far (radians) a hanging strand turns downwind in the strongest gust, and
// how far it swings by itself, in a wind of strength 1. `hanging_strands.rs`'s
// `SWING_MOST` is the most both can reach.
const HANG_GUST: f32 = 0.11;
const HANG_OWN: f32 = 0.05;
// A gust reaches a point this many seconds later for each metre it hangs free.
const HANG_LAG_S: f32 = 0.22;
// The share of the wind that is left where a strand sees no sky.
const HANG_SHELTERED: f32 = 0.35;

/// How far (radians) a hanging plant turns off its place at rest at the point
/// `rest` (game space), x and y the way it swings. `free` is how far it hangs
/// from where it is held, 0 on the rock, which stays still. `host` is the way
/// the rock faces, into which it never swings, `seed` a number of the strand's
/// own and `sky` how much of the sky it sees.
fn hang_turn(rest: vec3<f32>, host: vec3<f32>, free: f32, seed: f32, sky: f32, seconds: f32) -> vec2<f32> {
    let strength = length(grass.wind.xy);
    if free <= 0.0 || strength <= 1e-4 {
        return vec2<f32>(0.0);
    }
    let way = grass.wind.xy / strength;
    let later = seconds - HANG_LAG_S * free;
    let gust = gust_at(rest, later);
    let phase = later * (1.3 + 0.7 * seed) + 6.2831853 * fract(seed * 7.31);
    let own = HANG_OWN * (0.4 + 0.6 * gust);
    let along = HANG_GUST * (0.25 + 0.75 * gust) + own * sin(phase);
    let across = 0.6 * own * sin(1.37 * phase + 2.1);
    var turn = (way * along + vec2<f32>(-way.y, way.x) * across)
        * (min(strength, FROND_STRONGEST) * mix(HANG_SHELTERED, 1.0, sky));
    let level = dot(host.xy, host.xy);
    if level > 0.01 {
        turn -= host.xy * (min(dot(turn, host.xy), 0.0) / level);
    }
    return turn;
}

/// How far (game space, metres) such a turn moves a point that hangs `free`
/// metres: aside, and up by what keeps its length.
fn hang_swing(turn: vec2<f32>, free: f32) -> vec3<f32> {
    return vec3<f32>(turn * free, 0.5 * dot(turn, turn) * free);
}
}

@if(GRASS_STRAND) {
@group(constants::MATERIAL_BIND_GROUP) @binding(12) var relief_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(13) var leaf_maps_texture: texture_2d<f32>;

// Hanging plant strands (`hanging_strands.rs`): camera-facing ribbons with
// rounded cylindrical tube normals and a minimum ~1.3 px screen width.
struct Attributes {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) tangent_dir: vec3<f32>,
    @location(2) rock_radius: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) uv_b: vec2<f32>,
    @location(5) color_sky: vec4<f32>,
    @location(6) info: vec4<f32>,
}

@if(PREPASS_PIPELINE) {
struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(1) world_position: vec3<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(2) previous_world_position: vec3<f32>,
    @location(3) fade: f32,
}
} @else {
struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) uv_b: vec2<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) fade: f32,
    @location(4) side: vec3<f32>,
    @location(5) front: vec3<f32>,
    @location(6) color: vec3<f32>,
    @location(7) @interpolate(flat) origin: vec3<f32>,
    @location(8) info: vec4<f32>,
    // The way the wall behind it faces.
    @location(9) host: vec3<f32>,
}
}

struct StrandRibbon {
    world: vec3<f32>,
    side: vec3<f32>,
    front: vec3<f32>,
    fade: f32,
}

fn strand_ribbon(world_from_local: mat4x4<f32>, a: Attributes, eye: vec3<f32>, seconds: f32) -> StrandRibbon {
    let free = a.info.w;
    let turn = hang_turn(a.position, a.rock_radius.xyz, free, a.info.z, a.color_sky.w, seconds);
    let center = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(a.position + hang_swing(turn, free), 1.0),
    ).xyz;
    let raw_t = (world_from_local * vec4<f32>(a.tangent_dir, 0.0)).xyz;
    let tangent = select(vec3<f32>(0.0, -1.0, 0.0), normalize(raw_t), dot(raw_t, raw_t) > 1e-8);
    let to_eye_v = eye - center;
    let dist = max(length(to_eye_v), 0.05);
    let to_eye = to_eye_v / dist;
    var raw_side = cross(tangent, to_eye);
    if dot(raw_side, raw_side) < 1e-6 {
        raw_side = cross(tangent, vec3<f32>(1.0, 0.0, 0.0));
    }
    let side = normalize(raw_side);
    let front = normalize(cross(side, tangent));

    // Taper smoothly all the way to a delicate tendril tip (zero blunt cut-offs)
    // with subtle botanical node swells along the stem, and clamp to >= 1.3 px
    // away from the very tip so thin mid-distance stems never shimmer.
    let v_m = a.uv.y * max(a.info.y, 0.5);
    let knot = 1.0 + 0.14 * sin(v_m * 15.0 + a.info.z * 37.0) + 0.08 * sin(v_m * 39.0 + a.info.z * 19.0);
    let base_taper = mix(1.0, 0.36, smoothstep(0.0, 0.92, a.uv.y));
    let tip_pinch = 1.0 - smoothstep(0.95, 1.0, a.uv.y);
    let taper = base_taper * tip_pinch * knot;
    let proj_y = max(abs(view.clip_from_view[1][1]), 0.5);
    let viewport_h = max(view.viewport.w, 480.0);
    let px_world = (2.0 * dist) / (viewport_h * proj_y);
    let min_px = 0.85 * px_world * (1.0 - smoothstep(0.96, 1.0, a.uv.y));
    let half_w = max(abs(a.rock_radius.w) * taper, min_px);
    let edge_sign = select(-1.0, 1.0, a.rock_radius.w >= 0.0);
    let world = center + side * (edge_sign * half_w);
    let fade = hang_fade(dist);
    return StrandRibbon(world, side, front, fade);
}
}

@if(GRASS_HANG_LEAF) {
// The leaf's number in a list of the cull (`flora_cull.wesl`).
const HANG_NUMBER: u32 = 0x7fffffu;
// The cluster's size beside its number (`flora_cull.wesl`'s `LEAF_SIZES`).
const HANG_SIZE_SHIFT: u32 = 23u;
const HANG_SIZES: f32 = 127.0;
// How far a culled cluster hangs free is the whole part of `pack.w`, in these
// steps of a metre.
const HANG_FREE_STEPS: f32 = 100.0;
// The same number for a plant that is hung whole: each of its corners hangs by
// its own depth.
const HANG_WHOLE_M: f32 = 10.0;
// A corner of such a plant that is this far (metres) off its host moves freely.
// One that lies on the host stays still.
const HANG_OFF_HOST_M: f32 = 0.1;

struct HangLeafVert {
    pos_sway: vec4<f32>,
    norm_shade: vec4<f32>,
    uv_pad: vec4<f32>,
}
struct HangLeafShapes {
    counts: vec4<u32>,
    verts: array<HangLeafVert>,
}
struct HangLeafInstance {
    anchor_scale: vec4<f32>,
    y_along: vec4<f32>,
    z_touch: vec4<f32>,
    rock_len: vec4<f32>,
    pack: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var<storage, read> hang_leaves: array<HangLeafInstance>;
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var<storage, read> hang_leaf_shapes: HangLeafShapes;
@group(constants::MATERIAL_BIND_GROUP) @binding(12) var relief_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(13) var leaf_maps_texture: texture_2d<f32>;

@if(HANG_CULLED) {
// `flora_cull.rs` draws the leaves that are kept: `slot` is a leaf's number
// among its entity's, and the vertex index is its corner among the shapes'.
struct Attributes {
    @builtin(vertex_index) vertex_index: u32,
    @location(0) slot: u32,
}
} @else {
struct Attributes {
    @builtin(instance_index) instance_index: u32,
    @builtin(vertex_index) vertex_index: u32,
    @location(0) slot: f32,
}
}

@if(PREPASS_PIPELINE) {
struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(1) world_position: vec3<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(2) previous_world_position: vec3<f32>,
    @location(3) fade: f32,
}
} @else {
struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) uv_b: vec2<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) fade: f32,
    @location(4) normal: vec3<f32>,
    @location(5) @interpolate(flat) origin: vec3<f32>,
    @location(6) @interpolate(flat) pack: vec4<f32>,
    @location(7) shade_along: vec2<f32>,
    // The way the wall behind it faces.
    @location(8) @interpolate(flat) host: vec3<f32>,
    // Its place at rest, so its colours do not wander as it swings.
    @location(9) rest: vec3<f32>,
}
}

struct HangLeafPos {
    // In the scene root's space.
    local: vec3<f32>,
    world: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    shade: f32,
    along: f32,
    sky: f32,
    seed: f32,
    touching: f32,
    fade: f32,
    host: vec3<f32>,
    // Its number in its chunk, which its colour is picked with.
    number: f32,
    // Its place at rest in the world, which its colour is picked with too.
    rest: vec3<f32>,
    // Its place the frame before in the scene root's space.
    before: vec3<f32>,
}

@if(!HANG_CULLED) {
/// A leaf chunk's corner: its vertex counted from the chunk mesh's first
/// vertex. Chunks of one size class share one mesh (`leaf_size_class`), so
/// the mesh's own vertices hold nothing the shader reads.
fn leaf_corner_of(a: Attributes) -> u32 {
    return a.vertex_index - mesh_bindings::mesh[a.instance_index].first_vertex_index;
}
}

/// The leaves' world from their local space, this frame's and the last
/// frame's. A culled draw has no number of a Bevy mesh to look it up with.
fn leaf_world(a: Attributes) -> mat4x4<f32> {
@if(HANG_CULLED) {
    return clock_list.world_from_local;
} @else {
    return mesh_functions::get_world_from_local(a.instance_index);
}
}

fn leaf_world_before(a: Attributes) -> mat4x4<f32> {
@if(HANG_CULLED) {
    return clock_list.previous_world_from_local;
} @else {
    return mesh_functions::get_previous_world_from_local(a.instance_index);
}
}

fn no_leaf() -> HangLeafPos {
    return HangLeafPos(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0, 1.0, 0.0), vec2<f32>(0.0), vec2<f32>(0.0), 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, vec3<f32>(0.0, 1.0, 0.0), 0.0, vec3<f32>(0.0), vec3<f32>(0.0));
}

fn hang_leaf_of(world_from_local: mat4x4<f32>, a: Attributes) -> HangLeafPos {
@if(HANG_CULLED) {
    var inst = hang_leaves[a.slot & HANG_NUMBER];
    let size = a.slot >> HANG_SIZE_SHIFT;
    if size != 0u {
        inst.anchor_scale.w *= f32(size) / HANG_SIZES;
    }
    return hang_leaf_eval(world_from_local, inst, hang_leaf_shapes.verts[a.vertex_index], inst.rock_len.w, floor(inst.pack.w) / HANG_FREE_STEPS);
} @else {
    let vertex_index = leaf_corner_of(a);
    let max_c = max(hang_leaf_shapes.counts.x, 1u);
    let inst_idx = vertex_index / max_c;
    let corner = vertex_index - inst_idx * max_c;
    // The piece's mesh is drawn for its size class, so corners past its own
    // clusters collapse to degenerate zero triangles (`leaf_size_class`).
    if inst_idx >= arrayLength(&hang_leaves) {
        return no_leaf();
    }
    let inst = hang_leaves[inst_idx];
    let variant = min(u32(floor(inst.pack.w)), max(hang_leaf_shapes.counts.y, 1u) - 1u);
    return hang_leaf_eval(world_from_local, inst, hang_leaf_shapes.verts[variant * max_c + corner], f32(inst_idx), 0.0);
}
}

fn hang_leaf_eval(world_from_local: mat4x4<f32>, inst: HangLeafInstance, v: HangLeafVert, number: f32, free: f32) -> HangLeafPos {
    // Trailing padded corners of shorter variants collapse to degenerate zero triangles.
    if dot(v.norm_shade.xyz, v.norm_shade.xyz) < 1e-6 {
        return no_leaf();
    }

    let y_dir = normalize(inst.y_along.xyz);
    let z_dir = normalize(inst.z_touch.xyz);
    let x_dir = normalize(cross(y_dir, z_dir));
    let scale = inst.anchor_scale.w;
    let local_off = (x_dir * v.pos_sway.x + y_dir * v.pos_sway.y + z_dir * v.pos_sway.z) * scale;
    let local_rest = inst.anchor_scale.xyz + local_off;
    let sky = fract(inst.pack.w);
    let local_pos = local_rest + leaf_swing(inst, local_off, free, sky, clock_list.now.x);
    var before = local_pos;
@if(MOTION_VECTOR_PREPASS) {
    before = local_rest + leaf_swing(inst, local_off, free, sky, clock_list.now.y);
}
    let local_n = normalize(x_dir * v.norm_shade.x + y_dir * v.norm_shade.y + z_dir * v.norm_shade.z);

    let world = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(local_pos, 1.0),
    ).xyz;
    let world_n = normalize((world_from_local * vec4<f32>(local_n, 0.0)).xyz);
    let dist = length(view.world_position - world);
    let fade = hang_fade(dist);
    let rest = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(local_rest, 1.0),
    ).xyz;
    return HangLeafPos(
        local_pos,
        world,
        world_n,
        v.uv_pad.xy,
        inst.pack.xy,
        v.norm_shade.w,
        inst.y_along.w,
        sky,
        inst.pack.z,
        inst.z_touch.w,
        fade,
        inst.rock_len.xyz,
        number,
        rest,
        before,
    );
}

/// How far (game space) the wind moves a corner of a cluster, `local_off` from its
/// anchor on its strand. The anchor moves with the strand, and the cluster turns
/// about it as one stiff piece, so its full and its simple form move alike.
///
/// A plant hung whole bends instead: a corner moves by how far it hangs below its
/// hold, or stands above it.
fn leaf_swing(inst: HangLeafInstance, local_off: vec3<f32>, free: f32, sky: f32, seconds: f32) -> vec3<f32> {
    if free >= HANG_WHOLE_M {
        let host = inst.rock_len.xyz;
        // On top of its host, a plant falls over the edge and clears it.
        let loose = mix(saturate(dot(local_off, host) / HANG_OFF_HOST_M), 1.0, smoothstep(0.5, 0.8, host.z));
        let depth = abs(local_off.z) * loose;
        let bend = hang_turn(inst.anchor_scale.xyz, host, depth, inst.pack.z, sky, seconds);
        return vec3<f32>(bend * depth, -0.5 * dot(bend, bend) * local_off.z * loose);
    }
    let turn = hang_turn(inst.anchor_scale.xyz, inst.rock_len.xyz, free, inst.pack.z, sky, seconds);
    let about = vec3<f32>(turn.y, -turn.x, 0.0) * smoothstep(0.0, 0.15, free);
    return hang_swing(turn, free) + cross(about, local_off);
}
}

@if(PREPASS_PIPELINE) {
@if(!GRASS_STRAND && !GRASS_HANG_LEAF) {

@vertex
fn vertex(attributes: Attributes) -> Varyings {
    let vertex = vertex_of(attributes);
    let world_from_local = world_from_local_of(vertex.instance_index);
    let base = base_of(world_from_local, vertex);
    var out: Varyings;
    if beyond(base, vertex.far2) {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let world = swayed(world_from_local, vertex, base, judged_from(), clock_list.now.x);
    out.position = position_world_to_clip(world);
    out.uv = vertex.uv;
@if(GRASS_CONTACT) {
    out.fade = fade_at(base, vertex.near2, vertex.far2) * (1.0 - vertex.fade_out);
@if(!GRASS_SHADOW) {
    let middle = plant_middle(world_from_local, vertex);
    out.fade = out.fade * camera_fade(middle.xyz, middle.w, vertex.flags);
}
    out.fade = with_lie_change(out.fade, vertex, base);
}
@if(GRASS_SHAPED) {
    out.change = card_change(vertex, base);
}
@if(MOTION_VECTOR_PREPASS) {
    out.world_position = world;
    // The last frame's: its transform, its eye (the inverse of its rigid
    // view), its clock.
    let previous_from_local = previous_world_from_local_of(vertex.instance_index);
    let last_view = previous_view_uniforms.view_from_world;
    let turn = mat3x3<f32>(last_view[0].xyz, last_view[1].xyz, last_view[2].xyz);
    let last_eye = -(transpose(turn) * last_view[3].xyz);
    out.previous_world_position = swayed(
        previous_from_local,
        vertex,
        base_of(previous_from_local, vertex),
        last_eye,
        clock_list.now.y,
    );
}
    return out;
}

/// Whether the main pass draws this texel at all (its alpha test).
fn covered(in: Varyings) -> bool {
    let alpha = art_at(in.uv).a;
@if(GRASS_CONTACT) {
    return kept(alpha, in.fade, change_in(in), in.position.xy);
} @else {
    return alpha > ALPHA_TEST;
}
}

@if(MOTION_VECTOR_PREPASS) {
struct Motion {
    @if(NORMAL_PREPASS) @location(0) normal: vec4<f32>,
    @location(1) motion_vector: vec2<f32>,
}

/// Where the grass is drawn, the screen motion from the last frame to this
/// one, as Bevy's prepass measures it: the unjittered clip positions'
/// difference, halved, y down.
@fragment
fn fragment(in: Varyings) -> Motion {
    if !covered(in) || behind_opening(in.world_position) {
        discard;
    }
    let now = view.unjittered_clip_from_world * vec4<f32>(in.world_position, 1.0);
    let then = previous_view_uniforms.unjittered_clip_from_world * vec4<f32>(in.previous_world_position, 1.0);
    var out: Motion;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
@if(NORMAL_PREPASS) {
    // Only the alpha is written. It marks the pixel as a plant's, and
    // `rt_direct.wesl` then traces the suns' rays from the plant.
    out.normal = vec4<f32>(0.0);
}
    return out;
}
} @else {
@fragment
fn fragment(in: Varyings) {
    if !covered(in) {
        discard;
    }
}
}
}
@if(GRASS_STRAND) {

@vertex
fn vertex(attributes: Attributes) -> Varyings {
    let world_from_local = mesh_functions::get_world_from_local(attributes.instance_index);
    let r = strand_ribbon(world_from_local, attributes, judged_from(), clock_list.now.x);
    var out: Varyings;
    if r.fade <= 0.0 {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    out.position = position_world_to_clip(r.world);
    out.uv = attributes.uv;
    out.fade = r.fade;
@if(MOTION_VECTOR_PREPASS) {
    out.world_position = r.world;
    let previous_from_local = mesh_functions::get_previous_world_from_local(attributes.instance_index);
    let last_view = previous_view_uniforms.view_from_world;
    let turn = mat3x3<f32>(last_view[0].xyz, last_view[1].xyz, last_view[2].xyz);
    let last_eye = -(transpose(turn) * last_view[3].xyz);
    let prev = strand_ribbon(previous_from_local, attributes, last_eye, clock_list.now.y);
    out.previous_world_position = prev.world;
}
    return out;
}

@if(MOTION_VECTOR_PREPASS) {
struct Motion {
    @if(NORMAL_PREPASS) @location(0) normal: vec4<f32>,
    @location(1) motion_vector: vec2<f32>,
}

@fragment
fn fragment(in: Varyings) -> Motion {
    if !kept(1.0, in.fade, -1.0, in.position.xy) {
        discard;
    }
    let now = view.unjittered_clip_from_world * vec4<f32>(in.world_position, 1.0);
    let then = previous_view_uniforms.unjittered_clip_from_world * vec4<f32>(in.previous_world_position, 1.0);
    var out: Motion;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
@if(NORMAL_PREPASS) {
    // Only the alpha is written. It marks the pixel as a plant's, and
    // `rt_direct.wesl` then traces the suns' rays from the plant.
    out.normal = vec4<f32>(0.0);
}
    return out;
}
} @else {
@fragment
fn fragment(in: Varyings) {
    if !kept(1.0, in.fade, -1.0, in.position.xy) {
        discard;
    }
}
}
}

@if(GRASS_HANG_LEAF) {
@vertex
fn vertex(attributes: Attributes) -> Varyings {
    let world_from_local = leaf_world(attributes);
    let h = hang_leaf_of(world_from_local, attributes);
    var out: Varyings;
    if h.fade <= 0.0 {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    out.position = position_world_to_clip(h.world);
    out.uv = h.uv;
    out.fade = h.fade;
@if(MOTION_VECTOR_PREPASS) {
    out.world_position = h.world;
    let previous_from_local = leaf_world_before(attributes);
    out.previous_world_position = mesh_functions::mesh_position_local_to_world(
        previous_from_local,
        vec4<f32>(h.before, 1.0),
    ).xyz;
}
    return out;
}

@if(MOTION_VECTOR_PREPASS) {
struct Motion {
    @if(NORMAL_PREPASS) @location(0) normal: vec4<f32>,
    @location(1) motion_vector: vec2<f32>,
}

@fragment
fn fragment(in: Varyings) -> Motion {
    let flags = u32(grass.shape.w);
    let alpha = select(1.0, textureSampleBias(art_texture, art_sampler, in.uv, view.mip_bias).a, (flags & HANG_ART) != 0u);
    if !kept(alpha, in.fade, -1.0, in.position.xy) {
        discard;
    }
    let now = view.unjittered_clip_from_world * vec4<f32>(in.world_position, 1.0);
    let then = previous_view_uniforms.unjittered_clip_from_world * vec4<f32>(in.previous_world_position, 1.0);
    var out: Motion;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
@if(NORMAL_PREPASS) {
    // Only the alpha is written. It marks the pixel as a plant's, and
    // `rt_direct.wesl` then traces the suns' rays from the plant.
    out.normal = vec4<f32>(0.0);
}
    return out;
}
} @else {
@fragment
fn fragment(in: Varyings) {
    let flags = u32(grass.shape.w);
    let alpha = select(1.0, textureSampleBias(art_texture, art_sampler, in.uv, view.mip_bias).a, (flags & HANG_ART) != 0u);
    if !kept(alpha, in.fade, -1.0, in.position.xy) {
        discard;
    }
}
}
}

} @else {
@if(!GRASS_STRAND && !GRASS_HANG_LEAF) {

@vertex
fn vertex(attributes: Attributes) -> Varyings {
    let vertex = vertex_of(attributes);
    let world_from_local = world_from_local_of(vertex.instance_index);
    let base = base_of(world_from_local, vertex);
    var out: Varyings;
    if beyond(base, vertex.far2) {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let world = swayed(world_from_local, vertex, base, view.world_position, clock_list.now.x);
    out.position = position_world_to_clip(world);
    out.uv = vertex.uv;
    out.uv_b = vertex.uv_b;
    out.world_position = world;
    let middle = plant_middle(world_from_local, vertex);
    out.fade = with_lie_change(
        fade_at(base, vertex.near2, vertex.far2) * camera_fade(middle.xyz, middle.w, vertex.flags)
            * (1.0 - vertex.fade_out),
        vertex,
        base,
    );
@if(GRASS_VERTEX_LIT) {
    out.color = vertex.color.rgb;
}
@if(GRASS_SHAPED) {
    out.tint = vertex.tint;
    out.kind = vertex.kind;
    out.normal = (world_from_local * vec4<f32>(vertex.normal, 0.0)).xyz;
    out.floor = vertex.floor;
    out.rounded = (world_from_local * vec4<f32>(vertex.rounded, 0.0)).xyz;
    out.light_way = vertex.light_way;
    let up = normalize((world_from_local * vec4<f32>(vertex.up, 0.0)).xyz);
    out.change_up = vec3<f32>(card_change(vertex, base), up.x, up.z);
}
@if(GRASS_CONTACT) {
    out.sway = vertex.sway;
    out.base = base;
    out.ground = vertex.ground;
    out.origin = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(grass.origin.xyz, 1.0)
    ).xyz;
}
    return out;
}
}

@if(GRASS_CONTACT && DEPTH_PREPASS) {
// How dark a contact shadow on the grass is at most, how far (metres, near
// the camera) the march looks toward the light, in how many steps, and how
// deep a caster in front of the ray is taken to be. The ground's are 0.36,
// 0.32, 6 and 0.14: so short a march finds almost no other blade or rock
// from a blade, which needs about 1.5 m. A shaded kind sets its own reach
// and darkness (`flora::Shading::shadow_reach` and `shadow`); its steps and
// its casters' depth grow with its reach, so a longer march is as fine.
const CONTACT_DARK: f32 = 0.7;
const CONTACT_REACH: f32 = 1.5;
const CONTACT_STEPS: u32 = 12u;
const CONTACT_THICK: f32 = 0.5;

fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
}

fn ign_noise(pixel_xy: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel_xy, vec2<f32>(0.06711056, 0.00583715))));
}

/// The light a blade at `world_pos` gets past what stands toward
/// `light_dir` in the prepass's depth, from 1 (none in the way) down: the
/// ground's march (`screen_contact_shadow`), started from the blade
/// itself. The blade's own quad, on the plane through `world_pos` square
/// to `plane_normal`, is in that depth too, and a depth on it is not taken
/// for something in the way. `reach` is how far the march looks (metres)
/// and `dark` how dark the shadow is at most.
fn grass_contact(world_pos: vec3<f32>, plane_normal: vec3<f32>, light_dir: vec3<f32>, pixel_xy: vec2<f32>, reach: f32, dark: f32) -> f32 {
    let cam_vec = view.world_position - world_pos;
    let cam_dist_sq = dot(cam_vec, cam_vec);
    if cam_dist_sq > 484.0 {
        return 1.0;
    }
    let cam_dist = sqrt(cam_dist_sq);
    let dist_fade = 1.0 - smoothstep(12.0, 22.0, cam_dist);
    let origin = world_pos + light_dir * (0.015 + cam_dist * 0.0012);
    let max_len = reach + min(cam_dist * 0.012, 0.33);
    let longer = reach / CONTACT_REACH;
    let steps = clamp(u32(round(f32(CONTACT_STEPS) * longer)), CONTACT_STEPS / 2u, CONTACT_STEPS * 3u);
    let step_len = max_len / f32(steps);
    let jitter = ign_noise(pixel_xy);
    let min_thick = 0.012 + cam_dist * 0.0015;
    let max_thick = CONTACT_THICK * max(longer, 1.0) + cam_dist * 0.012;
    let own_gap = 0.02 + cam_dist * 0.002;
    let vp_origin = view.main_pass_viewport.xy;
    let vp_size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
    let tex_max = vec2<i32>(textureDimensions(depth_prepass_texture)) - vec2<i32>(1);
    let vp_min_i = clamp(vec2<i32>(vp_origin), vec2<i32>(0), tex_max);
    let vp_max_i = clamp(vec2<i32>(vp_origin + vp_size) - vec2<i32>(1), vp_min_i, tex_max);
    let clip_origin = view.clip_from_world * vec4<f32>(origin, 1.0);
    let clip_dir = view.clip_from_world * vec4<f32>(light_dir, 0.0);
    let own_reach = dot(world_pos - view.world_position, plane_normal);
    var occluded = 0.0;
    for (var i = 0u; i < steps; i++) {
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
        if delta <= min_thick || delta >= max_thick {
            continue;
        }
        // Where the view ray through this point of the march crosses the
        // blade's own plane, as a share of the way to the point.
        let across = dot(origin + light_dir * march_t - view.world_position, plane_normal);
        if abs(across) > 1e-5 && abs(occ_dist - ray_dist * own_reach / across) < own_gap {
            continue;
        }
        let edge_fade = smoothstep(0.0, 0.08, min(frame_uv.x, 1.0 - frame_uv.x))
            * smoothstep(0.0, 0.08, min(frame_uv.y, 1.0 - frame_uv.y));
        let weight = (1.0 - march_t / max_len) * (1.0 - smoothstep(min_thick, max_thick, delta)) * edge_fade;
        occluded = max(occluded, weight);
        if occluded > 0.85 {
            break;
        }
    }
    return 1.0 - occluded * dark * dist_fade;
}

/// The light the grass's contact shadows follow, and how much of them it
/// takes: the ground's (`odyssey.wesl`), the live sun's way where there is
/// one, else straight down from above at a lower weight. 0.38 from above
/// left 402dxn's grass with almost no shadows.
fn grass_contact_light() -> vec4<f32> {
    if probes.sun_way.w > 0.5 {
        return vec4<f32>(normalize(probes.sun_way.xyz), 0.85);
    }
    return vec4<f32>(0.0, 1.0, 0.0, 0.6);
}
}

@if(GRASS_CONTACT) {
// The Ultra path's look. A blade keeps `ROOT_KEPT` of its light at the
// ground, and all of it from `ROOT_SPAN` of the way up. Its normal leans out
// from the tuft's centre by up to `BEND_OUT` and toward the camera's side of
// the card by `BEND_FACE`, against 1 straight up. A blade seen against a
// light passes on up to `THROUGH` of that light, narrowing by
// `THROUGH_POWER` away from the light. Each tuft's colour turns its hue by
// up to `HUE_TURN` radians and its brightness by up to `SHADE_SPREAD`.
const ROOT_KEPT: f32 = 0.55;
const ROOT_SPAN: f32 = 0.6;
const BEND_OUT: f32 = 0.9;
const BEND_FACE: f32 = 0.35;
const THROUGH: f32 = 0.35;
const THROUGH_POWER: f32 = 6.0;
const HUE_TURN: f32 = 0.12;
const SHADE_SPREAD: f32 = 0.10;
// Without a sun (`shaped`): the share of the ground's light a blade keeps
// facing straight up, and facing sideways.
const SKY_UP: f32 = 1.1;
const SKY_SIDE: f32 = 0.55;
// `odyssey.wesl`'s light kinds.
const LIGHT_DYNAMIC_TYPE_ALL: u32 = 1u;
const LIGHT_COMBAT: u32 = 1u;
const MAX_LIGHTS: u32 = 32u;

/// Two numbers from -1 to 1 that stay with the tuft at `base`.
fn tuft_hash(base: vec3<f32>) -> vec2<f32> {
    let p = floor(base.xz * 64.0);
    let a = fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
    let b = fract(sin(dot(p, vec2<f32>(269.5, 183.3))) * 43758.5453);
    return vec2<f32>(a, b) * 2.0 - vec2<f32>(1.0);
}

/// The texture's colour, its hue turned and its brightness moved by the
/// tuft's own numbers. The turn is about the grey axis (YIQ), so the
/// brightness stays as it was.
fn varied(rgb: vec3<f32>, base: vec3<f32>, spread: f32) -> vec3<f32> {
    let h = tuft_hash(base) * spread;
    let y = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
    let i = dot(rgb, vec3<f32>(0.596, -0.274, -0.322));
    let q = dot(rgb, vec3<f32>(0.211, -0.523, 0.312));
    let turn = h.x * HUE_TURN;
    let i2 = i * cos(turn) - q * sin(turn);
    let q2 = i * sin(turn) + q * cos(turn);
    let turned = vec3<f32>(
        y + 0.956 * i2 + 0.621 * q2,
        y - 0.272 * i2 - 0.647 * q2,
        y - 1.106 * i2 + 1.703 * q2,
    );
    return max(turned * (1.0 + h.y * SHADE_SPREAD), vec3<f32>(0.0));
}

/// The blade's normal at `world` of the tuft standing at `base`, on a card
/// square to `card`, leaning out from the tuft's centre by `bend` times
/// `BEND_OUT`.
fn bent_normal(world: vec3<f32>, base: vec3<f32>, card: vec3<f32>, bend: f32) -> vec3<f32> {
    var out = world - base;
    out.y = 0.0;
    let along = length(out);
    let out_way = select(vec3<f32>(0.0), out / max(along, 1e-5), along > 1e-4);
    let half_width = 0.5 * grass.shape.x;
    let face = select(-card, card, dot(card, view.world_position - world) > 0.0);
    return normalize(
        vec3<f32>(0.0, 1.0, 0.0)
        + out_way * (BEND_OUT * bend * saturate(along / max(half_width, 1e-3)))
        + face * BEND_FACE
    );
}

/// How much of a light coming from `way` passes through a blade seen
/// along `eye_way` (from the eye to the blade).
fn through(eye_way: vec3<f32>, way: vec3<f32>) -> f32 {
    return THROUGH * pow(saturate(dot(eye_way, way)), THROUGH_POWER);
}

/// The area's lights at `world`, as `odyssey.wesl` sums them for a room's
/// mesh with no lightmap: a static mesh takes only the lights meant for
/// everything, each judged from the room's `origin`, the ambient-only ones
/// with no direction and the others by how the blade's `normal` faces
/// them. A stored level of light, stopped at 1 by the caller.
fn list_light(world: vec3<f32>, origin: vec3<f32>, normal: vec3<f32>, eye_way: vec3<f32>) -> vec3<f32> {
    var ambient = vec3<f32>(0.0);
    var diffuse = vec3<f32>(0.0);
    let count = min(lights.count, MAX_LIGHTS);
    for (var i = 0u; i < count; i++) {
        let light = lights.lights[i];
        if light.kind.z == LIGHT_COMBAT || light.kind.y != LIGHT_DYNAMIC_TYPE_ALL {
            continue;
        }
        let at = light.position_radius.xyz;
        let radius = light.position_radius.w;
        let reach = 1.0 - smoothstep(0.9 * radius, radius, length(at - origin));
        if reach <= 0.0 {
            continue;
        }
        let to_light = at - world;
        let distance = length(to_light);
        let way = to_light / max(1e-4, distance);
        let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
        let strength = ((reach * light.color_multiplier.w) * falloff) * light.color_multiplier.rgb;
        if light.kind.x != 0u {
            ambient = ambient + strength;
        } else {
            diffuse = diffuse + strength * (max(0.0, dot(normal, way)) + through(eye_way, way));
        }
    }
    return ambient + diffuse;
}

/// What the blade's shape does to a baked light that the ground under it
/// took facing up: the sun's facing on the blade over its facing on the
/// ground, and the sun through the blade. Without a sun the ground's light
/// is taken to come from the sky above. A blade facing straight up then
/// keeps `SKY_UP` of it, and one facing sideways `SKY_SIDE`, so that a
/// tuft has a lit top and darker sides.
fn shaped(normal: vec3<f32>, eye_way: vec3<f32>) -> f32 {
    if probes.sun_way.w < 0.5 {
        let up = saturate(normal.y);
        return mix(SKY_SIDE, SKY_UP, up * up);
    }
    let sun = normalize(probes.sun_way.xyz);
    let ground = max(sun.y, 0.0) + 0.25;
    let blade = max(dot(normal, sun), 0.0) + 0.25;
    return clamp(blade / ground, 0.5, 1.5) + through(eye_way, sun);
}
}

@if(GRASS_CONTACT) {
/// The light that passes through a leaf whose seen side faces `seen`, seen
/// along `eye_way`: `share` of the light its other side takes
/// (`flora::Shading::through`), as much as that side faces away from the
/// sun, or from the sky above without one.
fn glow(seen: vec3<f32>, eye_way: vec3<f32>, share: f32) -> f32 {
    if share <= 0.0 {
        return 0.0;
    }
    let light_way = select(vec3<f32>(0.0, 1.0, 0.0), normalize(probes.sun_way.xyz), probes.sun_way.w >= 0.5);
    let away = saturate(-dot(seen, light_way));
    return share * away * shaped(-seen, eye_way);
}
}

@if(GRASS_SHAPED) {
// How far the relief tilts a leaf's normal at its steepest
// (`flora::Shading::relief` 1), against 1 for the normal itself.
const RELIEF_TILT: f32 = 1.0;
// The sheen's lobes: how narrow the highlight of a lamp, of the sun and of
// the room's light around the tuft is (the probes' strongest way). A leaf
// seen edge-on catches up to `SHEEN_GRAZE` times more.
const SHEEN_LAMP_POWER: f32 = 24.0;
const SHEEN_SUN_POWER: f32 = 48.0;
const SHEEN_ROOM_POWER: f32 = 32.0;
const SHEEN_GRAZE: f32 = 1.5;

/// The normal `seen` tilted by the relief's `slope` (across and up the
/// picture) times `amount`, in the picture's frame on the surface, made
/// from the world's and the uv's screen derivatives.
fn relief_normal(
    seen: vec3<f32>,
    world_dx: vec3<f32>,
    world_dy: vec3<f32>,
    uv_dx: vec2<f32>,
    uv_dy: vec2<f32>,
    slope: vec2<f32>,
    amount: f32,
) -> vec3<f32> {
    let dy_perp = cross(world_dy, seen);
    let dx_perp = cross(seen, world_dx);
    let along_u = dy_perp * uv_dx.x + dx_perp * uv_dy.x;
    let along_v = dy_perp * uv_dx.y + dx_perp * uv_dy.y;
    let scale = inverseSqrt(max(max(dot(along_u, along_u), dot(along_v, along_v)), 1e-24));
    let tilt = (along_u * slope.x + along_v * slope.y) * scale;
    return normalize(seen - tilt * (amount * RELIEF_TILT));
}

/// `normal` bent by a tangent-space normal map's `bend` (x across the
/// picture, y up it, OpenGL's way), in the picture's frame on the surface,
/// as `relief_normal` finds it from the screen's derivatives.
fn mapped_normal(
    normal: vec3<f32>,
    world_dx: vec3<f32>,
    world_dy: vec3<f32>,
    uv_dx: vec2<f32>,
    uv_dy: vec2<f32>,
    bend: vec2<f32>,
) -> vec3<f32> {
    let dy_perp = cross(world_dy, normal);
    let dx_perp = cross(normal, world_dx);
    let along_u = dy_perp * uv_dx.x + dx_perp * uv_dy.x;
    let along_v = dy_perp * uv_dx.y + dx_perp * uv_dy.y;
    let across = along_u - normal * dot(along_u, normal);
    let up = along_v - normal * dot(along_v, normal);
    let t = across * inverseSqrt(max(dot(across, across), 1e-24));
    let b = up * inverseSqrt(max(dot(up, up), 1e-24));
    let out = sqrt(max(1.0 - dot(bend, bend), 0.0));
    return normalize(t * bend.x + b * bend.y + normal * out);
}

/// How much sheen a leaf of `roughness` (0 glossy, 1 matte) catches
/// against its kind's own: 1 at 0.5, which a leaf without a roughness map
/// takes, twice as much when glossy and none when matte.
fn glossy(roughness: f32) -> f32 {
    return clamp(2.0 * (1.0 - roughness), 0.0, 2.0);
}

/// The sheen of a leaf facing `normal` at `world` (its room's origin
/// `origin`), seen along `eye_way`: where its mirror way looks at one of
/// the area's lamps, at the sun, or the way the room's light around it
/// mostly comes from (`light_way`). rgb is the lamps' light at the
/// highlight, a stored level as `list_light` gives. w is a share of the
/// light the leaf takes, for the sun and the room's light, whose levels
/// are already in the leaf's colour. Both grow when the leaf is seen
/// edge-on, and both move as the camera and the lights move.
fn sheen(normal: vec3<f32>, eye_way: vec3<f32>, world: vec3<f32>, origin: vec3<f32>, light_way: vec3<f32>) -> vec4<f32> {
    let bounced = reflect(eye_way, normal);
    var lamps = vec3<f32>(0.0);
    let count = min(lights.count, MAX_LIGHTS);
    for (var i = 0u; i < count; i++) {
        let light = lights.lights[i];
        if light.kind.x != 0u {
            continue;
        }
        let at = light.position_radius.xyz;
        let radius = light.position_radius.w;
        let reach = 1.0 - smoothstep(0.9 * radius, radius, length(at - origin));
        if reach <= 0.0 {
            continue;
        }
        let to_light = at - world;
        let distance = length(to_light);
        let way = to_light / max(1e-4, distance);
        let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
        let lobe = pow(saturate(dot(bounced, way)), SHEEN_LAMP_POWER);
        lamps = lamps + (reach * light.color_multiplier.w * falloff * lobe) * light.color_multiplier.rgb;
    }
    var own = 0.0;
    if probes.sun_way.w >= 0.5 {
        own = own + pow(saturate(dot(bounced, normalize(probes.sun_way.xyz))), SHEEN_SUN_POWER);
    }
    let room_share = length(light_way);
    if room_share > 1e-3 {
        own = own + room_share * pow(saturate(dot(bounced, light_way / room_share)), SHEEN_ROOM_POWER);
    }
    let edge_on = 1.0 - saturate(dot(-eye_way, normal));
    let graze = 1.0 + (SHEEN_GRAZE - 1.0) * edge_on * edge_on * edge_on;
    return vec4<f32>(lamps, own) * graze;
}
}

@if(GRASS_CONTACT) {
/// The fog over the grass at `world`, as the rooms under it take it
/// (`odyssey.wesl`): the weather's fog range and colour now
/// (`rain_map::fog_range_now`), and in linear light a blend made on the
/// stored values, so that a dark blade keeps its contrast as the ground
/// does. A blend in linear light turned 402dxn's dark grass into flat
/// sheets of the fog's colour over a mud that stayed dark.
fn room_fog(colour: vec3<f32>, world: vec3<f32>, linear: bool) -> vec3<f32> {
    let range = rain_map::fog_range_now(rain_map_params, grass.fog_range.xy);
    let fog_colour = grass.fog_color.rgb
        + select(vec3<f32>(0.0), rain_map_params.fog_shift.rgb, rain_map_params.weather.w > 0.5);
    let distance = length(world - view.world_position);
    let amount = 1.0 - clamp((range.y - distance) / max(range.y - range.x, 1e-4), 0.0, 1.0);
    if amount <= 0.0 {
        return colour;
    }
    if !linear {
        return mix(colour, fog_colour, amount);
    }
    let base = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
    let over = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
    return decode_22(mix(encode_22(base), fog_colour, amount)) + over * (1.0 - amount);
}
}

@if(!GRASS_STRAND && !GRASS_HANG_LEAF) {
/// The motion twin's main pass: every corner at one point, nothing drawn
/// (it draws only in the prepass).
@vertex
fn hidden(attributes: Attributes) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
@if(GRASS_VERTEX_LIT) {
    out.color = vec3<f32>(0.0);
}
    return out;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
@if(GRASS_CONTACT) {
    let plane_normal = normalize(cross(dpdx(in.world_position), dpdy(in.world_position)));
}
@if(GRASS_SHAPED) {
    // The relief's slope here and the picture's frame on the surface, taken
    // before any branch, as derivatives need.
    let relief_slope = textureSampleBias(relief_texture, art_sampler, in.uv, view.mip_bias).gb * 2.0
        - vec2<f32>(1.0);
    let leaf_map = textureSampleBias(leaf_maps_texture, art_sampler, in.uv, view.mip_bias);
    let world_dx = dpdx(in.world_position);
    let world_dy = dpdy(in.world_position);
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
}
    // The view's mip bias, as on the scene's surfaces (`odyssey.wesl`); the
    // lightmap takes none.
    let texel = art_at(in.uv);
    // With `GRASS_DEPTH_EQUAL` the prepass has chosen this pixel (`kept`),
    // and the depth test of `Equal` lets through only the pixels it kept
    // (`GrassMaterial::specialize`). There is no discard, so the GPU's
    // hidden-surface removal works.
@if(!GRASS_DEPTH_EQUAL && GRASS_CONTACT) {
    if !kept(texel.a, in.fade, change_in(in), in.position.xy) || behind_opening(in.world_position) {
        discard;
    }
}
@if(!GRASS_DEPTH_EQUAL && !GRASS_CONTACT) {
    if texel.a <= ALPHA_TEST || behind_opening(in.world_position) {
        discard;
    }
}
@if(OVERDRAW_DEBUG) {
    return vec4<f32>(0.0, 1.0 / f32(constants::OVERDRAW_SCALE), 0.0, 1.0);
}
    let flags = u32(grass.shape.w);
    var has_lightmap = (flags & LIGHTMAPPED) != 0u;
@if(GRASS_CONTACT) {
    // A tuft over a ground mesh with no lightmap has a place off the map
    // (`grass::GROUND_UNLIT`) and is lit as a patch with none.
    let ground_unlit = in.uv_b.x < -4.0;
    has_lightmap = has_lightmap || ((flags & GROUND_LIGHTMAP) != 0u && !ground_unlit);
}
    var mapped = vec3<f32>(1.0);
    if has_lightmap {
        var up = vec3<f32>(0.0, 1.0, 0.0);
@if(GRASS_SHAPED) {
        let across = in.change_up.yz;
        up = vec3<f32>(across.x, sqrt(max(1.0 - dot(across, across), 0.0)), across.y);
}
        mapped = ground_light(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0), up, in.position.xy, in.world_position);
    }
    let is_linear_lightmap = has_lightmap && (flags & LINEAR_LIGHTMAP) != 0u;
    let linear_main = clock_list.now.z > 0.5;
    // A lightning flash adds its light, as on the scene's surfaces.
    var lit = vec3<f32>(0.0);
    if grass.flash_at.w > 0.0 {
        lit = flash(in.world_position, grass.flash_at, grass.flash_colour.rgb);
    }
    var colour: vec3<f32>;
    var albedo = texel.rgb;
    // The share of the light the blade's shape keeps: its root and its
    // facing (the Ultra path).
    var shape = vec3<f32>(1.0);
    var blade_normal = vec3<f32>(0.0, 1.0, 0.0);
    var root_kept = 1.0;
    var eye_to_blade = vec3<f32>(0.0, 0.0, -1.0);
@if(GRASS_CONTACT) {
    var own = texel.rgb;
@if(GRASS_SHAPED) {
    own = own * in.tint;
    if flat_kinds() || flat_layers() {
        if (in.kind & ON_GROUND) != 0u {
            return vec4<f32>(0.18, 0.32, 0.14, 1.0);
        }
        let kind = shape_list.kinds[in.kind & 31u];
        if flat_layers() {
            return vec4<f32>(tier_colour(kind.map.w), 1.0);
        }
        return vec4<f32>(kind.map.rgb, 1.0);
    }
}
    let eye_way = normalize(in.world_position - view.world_position);
    // The side of the blade or leaf the camera sees.
    var seen = select(-plane_normal, plane_normal, dot(plane_normal, eye_way) < 0.0);
    var spread = 1.0;
    var bend = 1.0;
    var through_share = 0.0;
    var sheen_light = vec4<f32>(0.0);
@if(GRASS_SHAPED) {
    // A kind shaded by its `flora::Shading`: its spread of colours, how
    // far its normals bend out, and the light through its leaves. Its
    // darkening toward the base is in its tint (`look_shade`), not in
    // `root`.
    let shading_kind = shape_list.kinds[in.kind & 31u];
    let shaded = (shading_kind.info.y & KIND_SHADED) != 0u && (in.kind & ON_GROUND) == 0u;
    if shaded {
        spread = shading_kind.vary.x;
        bend = 2.0 * shading_kind.shading.y;
        through_share = shading_kind.shading.z;
    }
}
    albedo = varied(own, in.base, spread);
    var normal = bent_normal(in.world_position, in.base, plane_normal, bend);
    var root = mix(ROOT_KEPT, 1.0, smoothstep(0.0, ROOT_SPAN, in.sway));
@if(GRASS_SHAPED) {
    if shaded {
        root = 1.0;
    }
    // A real mesh shades by its own normal, turned to the camera's side
    // (its leaves are two-sided), and its template's shade darkens its
    // root instead. A shaded kind's normal then bends toward the way out
    // from the plant's middle by its `round`, so the plant shades as one
    // rounded mass. Near its base it takes the floor's colour and the
    // floor's normal, so it meets the ground with no line.
    let has_own_normal = dot(in.normal, in.normal) > 0.25;
    var own_normal = vec3<f32>(0.0, 1.0, 0.0);
    if has_own_normal {
        own_normal = normalize(in.normal);
        seen = select(-own_normal, own_normal, dot(own_normal, eye_way) < 0.0);
    }
    // The leaf's own relief (`flora::Shading::relief`): its normal tilts
    // away from the leaf's middle by the slope of its height from the
    // outline, in the picture's frame on the surface.
    var leaf_normal = seen;
    if shaded && (shape_list.counts.w & HAS_RELIEF) != 0u && shading_kind.leaf.x > 0.0 {
        leaf_normal = relief_normal(seen, world_dx, world_dy, uv_dx, uv_dy, relief_slope, shading_kind.leaf.x);
    }
    // The leaf's maps (`flora::LeafMaps`): its normal map bends the normal
    // on top of the relief, and its translucency scales the light through
    // it. Its roughness scales the sheen below.
    let with_maps = shaded && (shape_list.counts.w & HAS_LEAF_MAPS) != 0u;
    if with_maps {
        leaf_normal = mapped_normal(leaf_normal, world_dx, world_dy, uv_dx, uv_dy, leaf_map.rg * 2.0 - vec2<f32>(1.0));
        through_share = through_share * leaf_map.a;
    }
    if has_own_normal {
        normal = leaf_normal;
        if shaded && dot(in.rounded, in.rounded) > 0.25 {
            normal = normalize(mix(leaf_normal, normalize(in.rounded), shading_kind.shading.y));
        }
        root = 1.0;
        // The back of a leaf (`flora::Shading::back`) is paler and greyer.
        if shaded && dot(own_normal, eye_way) > 0.0 {
            let grey = vec3<f32>(dot(albedo, vec3<f32>(0.299, 0.587, 0.114)));
            albedo = mix(albedo, grey, shading_kind.leaf.z) * shading_kind.back_tint.w
                * shading_kind.back_tint.rgb;
        }
    } else {
        normal = normalize(normal + (leaf_normal - seen));
    }
    // The leaf's sheen (`flora::Shading::sheen`), as a share of the light
    // it takes.
    if shaded && shading_kind.leaf.y > 0.0 {
        sheen_light = shading_kind.leaf.y
            * sheen(leaf_normal, eye_way, in.world_position, in.origin, in.light_way);
        if with_maps {
            sheen_light = sheen_light * glossy(leaf_map.b);
        }
    }
    if in.floor.w > 0.0 {
        albedo = mix(albedo, in.floor.rgb, in.floor.w);
        normal = normalize(mix(normal, vec3<f32>(0.0, 1.0, 0.0), in.floor.w));
    }
}
    blade_normal = normal;
    root_kept = root;
    eye_to_blade = eye_way;
    shape = vec3<f32>(root * (shaped(normal, eye_way) + glow(seen, eye_way, through_share)));
    // Where the room has no lightmap, the ground under the grass is lit by
    // its mesh's self-illumination and the area's lights meant for static
    // meshes (`odyssey.wesl`), and so is the grass (`grass::ground_light`).
    // That light is the ground's facing up, so the blade's shape bends it.
    var vertex_lit_patch = false;
@if(GRASS_VERTEX_LIT) {
    vertex_lit_patch = (flags & VERTEX_LIT) != 0u;
}
    if !has_lightmap && !vertex_lit_patch {
        let own = in.ground * shape;
        mapped = own + list_light(in.world_position, in.origin, normal, eye_way) * root;
        shape = vec3<f32>(1.0);
    }
}
@if(GRASS_VERTEX_LIT) {
    let is_vertex_lit = (flags & VERTEX_LIT) != 0u && !has_lightmap;
    let base_lm = select(max(mapped, vec3<f32>(0.0)), max(in.color, vec3<f32>(0.0)), is_vertex_lit);
    let use_linear = is_linear_lightmap || is_vertex_lit;
} @else {
    let base_lm = max(mapped, vec3<f32>(0.0));
    let use_linear = is_linear_lightmap;
}
    if use_linear {
        // `.klm` lightmaps and `VERTEX_LIT` probe colors hold true linear HDR
        // radiance with no half-gain multiplier or gamma 2.2 encoding.
        var lightmap = base_lm * decode_22(shape);
        if grass.flash_at.w > 0.0 {
            lightmap = lightmap + decode_22(lit);
        }
        let linear_colour = decode_22(albedo) * lightmap;
        if linear_main {
            colour = linear_colour;
        } else {
            colour = pow(max(linear_colour, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
        }
    } else {
        let gain = select(1.0, BAKED_GAIN, (flags & BAKED) != 0u);
        var lightmap = select(vec3<f32>(1.0), mapped * gain, has_lightmap);
@if(GRASS_CONTACT) {
        if !has_lightmap {
            lightmap = mapped;
        }
}
        colour = albedo * min(lightmap * shape + lit, vec3<f32>(1.0));
        if linear_main {
            colour = decode_22(colour);
        }
    }
@if(GRASS_SHAPED) {
    // The sheen: the lamps' light at the highlight, and a share of the
    // light the leaf takes (its colour over its albedo, by brightness) for
    // the sun and the room's light. It is white, not the leaf's colour.
    if any(sheen_light > vec4<f32>(0.0)) {
        let base = select(albedo, decode_22(albedo), linear_main);
        let grey = vec3<f32>(0.299, 0.587, 0.114);
        let lamps = select(sheen_light.rgb, decode_22(sheen_light.rgb), linear_main);
        colour = colour + lamps
            + vec3<f32>(sheen_light.w * dot(colour, grey) / max(dot(base, grey), 0.02));
    }
}
@if(GRASS_CONTACT && DEPTH_PREPASS) {
    let light = grass_contact_light();
    var reach = CONTACT_REACH;
    var dark = CONTACT_DARK;
@if(GRASS_SHAPED) {
    let shadow_kind = shape_list.kinds[in.kind & 31u];
    if (shadow_kind.info.y & KIND_SHADED) != 0u && (in.kind & ON_GROUND) == 0u {
        reach = shadow_kind.vary.y;
        dark = shadow_kind.vary.z;
    }
}
    let shadow = grass_contact(in.world_position, plane_normal, light.xyz, in.position.xy, reach, dark);
    colour = colour * mix(1.0, shadow, light.w);
}
@if(GRASS_CONTACT) {
    // The tall plants' shadows (`flora_shadow`), which only the plants
    // cast, as the ground takes them (`odyssey.wesl`).
    if plant_lights.n_directional_lights > 0u {
        let plant_z = (view.view_from_world * vec4<f32>(in.world_position, 1.0)).z;
        let plant_lit = fetch_directional_shadow(0u, vec4<f32>(in.world_position, 1.0), blade_normal, plant_z, in.position.xy);
        // The light's illuminance holds how dark the shadow is at most
        // (`flora_shadow::DARK_SUN`, `DARK_SKY`).
        let plant_dark = clamp(plant_lights.directional_lights[0].color.r, 0.0, 1.0);
        colour = colour * mix(1.0, plant_lit, plant_dark);
    }
}
@if(GRASS_BOUNCE) {
    // A fight's light bounced off what is about the blade, as the ground
    // adds it where it takes no other ray-traced light (`odyssey.wesl`).
    if linear_main {
        let fight = fight_bounce(in.world_position, blade_normal, -eye_to_blade);
        colour = colour + decode_22(albedo) * fight.rgb * (fight.w * root_kept);
    }
}
    if (flags & FOGGED) != 0u {
@if(GRASS_CONTACT) {
        colour = room_fog(colour, in.world_position, linear_main);
} @else {
        var fog_col = grass.fog_color.rgb;
        if linear_main {
            fog_col = decode_22(fog_col);
        }
        colour = fog(colour, in.world_position, grass.fog_range, fog_col);
}
    }
@if(GRASS_CONTACT) {
    return vec4<f32>(colour, 1.0);
} @else {
    return vec4<f32>(colour, texel.a * in.fade);
}
}
}
@if(GRASS_STRAND) {

@vertex
fn vertex(attributes: Attributes) -> Varyings {
    let world_from_local = mesh_functions::get_world_from_local(attributes.instance_index);
    let r = strand_ribbon(world_from_local, attributes, view.world_position, clock_list.now.x);
    var out: Varyings;
    if r.fade <= 0.0 {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    out.position = position_world_to_clip(r.world);
    out.uv = attributes.uv;
    out.uv_b = attributes.uv_b;
    out.world_position = r.world;
    out.fade = r.fade;
    out.side = r.side;
    out.front = r.front;
    out.color = attributes.color_sky.rgb;
    out.origin = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(grass.origin.xyz, 1.0),
    ).xyz;
    out.info = attributes.info;
    out.host = (world_from_local * vec4<f32>(attributes.rock_radius.xyz, 0.0)).xyz;
    return out;
}

@vertex
fn hidden(attributes: Attributes) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    return out;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
@if(!GRASS_DEPTH_EQUAL) {
    if !kept(1.0, in.fade, -1.0, in.position.xy) {
        discard;
    }
}
    let flags = u32(grass.shape.w);
    let has_lightmap = (flags & LIGHTMAPPED) != 0u;
    let is_linear_lightmap = has_lightmap && (flags & LINEAR_LIGHTMAP) != 0u;
    let linear_main = clock_list.now.z > 0.5;

    // Rounded cylindrical tube normal across the camera-facing ribbon.
    let s = clamp(in.uv.x * 2.0 - 1.0, -1.0, 1.0);
    let z = sqrt(max(1.0 - s * s, 0.08));
    let side_n = normalize(in.side);
    let front_n = normalize(in.front);
    let bitan_n = normalize(cross(front_n, side_n));
    var tube_n = normalize(side_n * s + front_n * z);
    let eye_way = normalize(in.world_position - view.world_position);

    // Bark texture (Step 4) or procedural woody grain fallback when bare.
    let v_m = in.uv.y * max(in.info.y, 0.5);
    let stem_vary = 0.86 + 0.28 * fract(in.info.z * 7.31);
    let root_ao = mix(0.76, 1.0, smoothstep(0.0, 0.15, in.uv.y));
    var rough = 0.58;
    var albedo: vec3<f32>;
    if (flags & HANG_ART) != 0u {
        let bark_uv = vec2<f32>(in.uv.x, v_m * 2.2 + in.info.z * 3.7);
        let bark_tex = textureSampleBias(art_texture, art_sampler, bark_uv, view.mip_bias).rgb;
        // Blend bark picture with kind tone and subtle mossy crevices on damp shaded vines.
        let moss_wave = 0.5 + 0.5 * sin(v_m * 3.4 + in.info.z * 23.0) * cos(v_m * 7.9 + in.info.z * 11.0);
        let moss_mask = smoothstep(0.54, 0.84, moss_wave) * smoothstep(-0.15, 0.65, tube_n.y) * grass.hang.stem_moss.w;
        let base_bark = mix(bark_tex, bark_tex * (in.color * 3.2), 0.50) * 1.06;
        // Old liana bark runs in ridges that twist slowly round the stem, with
        // dark furrows between them, and pale lichen flecks on the ridges.
        let twist = (in.uv.x * 2.6 + v_m * 0.9 + in.info.z * 5.0) * 6.2832;
        let ridge = 0.5 + 0.5 * sin(twist);
        let furrow = mix(0.58, 1.12, smoothstep(0.10, 0.65, ridge));
        let fleck = smoothstep(0.78, 0.95, fract(sin(floor(v_m * 9.0) * 91.7 + floor(in.uv.x * 4.0) * 17.3 + in.info.z * 53.0) * 4375.85)) * ridge;
        let bark_ridged = mix(base_bark * furrow, vec3<f32>(dot(base_bark, vec3<f32>(0.333))) * grass.hang.stem_fleck.rgb, grass.hang.stem_fleck.w * fleck);
        let contact_ao = mix(1.0, 0.65 + 0.35 * z, in.info.x);
        albedo = clamp(mix(bark_ridged, grass.hang.stem_moss.rgb, moss_mask) * stem_vary * root_ao * contact_ao, vec3<f32>(0.01), vec3<f32>(1.0));
        if (flags & HANG_NORMAL) != 0u {
            let nm = textureSampleBias(relief_texture, art_sampler, bark_uv, view.mip_bias).rgb * 2.0 - 1.0;
            let tang_n = normalize(side_n * z - front_n * s);
            let ridge_tilt = cos(twist) * 0.55;
            tube_n = normalize(tang_n * (nm.x * 1.35 + ridge_tilt) - bitan_n * (nm.y * 1.35) + tube_n * max(nm.z, 0.18));
        }
        if (flags & HANG_ROUGH) != 0u {
            rough = mix(textureSampleBias(leaf_maps_texture, art_sampler, bark_uv, view.mip_bias).r, 0.82, moss_mask);
        }
    } else {
        let grain = 0.90 + 0.14 * sin(in.uv.x * 18.0 + sin(v_m * 9.0 + in.info.z * 6.283) * 1.5);
        let node_ring = 1.0 - 0.12 * smoothstep(0.92, 1.0, abs(sin(v_m * 11.0 + in.info.z * 12.0)));
        albedo = clamp(in.color * grain * node_ring * stem_vary * root_ao, vec3<f32>(0.01), vec3<f32>(1.0));
    }

    var mapped = vec3<f32>(0.35);
    if has_lightmap {
        mapped = ground_light(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0), normalize(in.host), in.position.xy, in.world_position);
    }
    var lit = vec3<f32>(0.0);
    if grass.flash_at.w > 0.0 {
        lit = flash(in.world_position, grass.flash_at, grass.flash_colour.rgb);
    }

    // Cylindrical directional shading + wet jungle rim sheen.
    let shape_val = shaped(tube_n, eye_way);
    var colour: vec3<f32>;
    if is_linear_lightmap {
        var lightmap = max(mapped, vec3<f32>(0.0)) * decode_22(vec3<f32>(shape_val));
        if grass.flash_at.w > 0.0 {
            lightmap = lightmap + decode_22(lit);
        }
        let linear_colour = decode_22(albedo) * lightmap;
        colour = select(pow(max(linear_colour, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)), linear_colour, linear_main);
    } else {
        let gain = select(1.0, BAKED_GAIN, (flags & BAKED) != 0u);
        var lightmap = select(mapped, mapped * gain, has_lightmap);
        if !has_lightmap {
            lightmap = vec3<f32>(0.25) * shape_val
                + list_light(in.world_position, in.origin, tube_n, eye_way);
            colour = albedo * min(lightmap + lit, vec3<f32>(1.0));
        } else {
            colour = albedo * min(lightmap * shape_val + lit, vec3<f32>(1.0));
        }
        if linear_main {
            colour = decode_22(colour);
        }
    }

    // Wet jungle bark directional + grazing sheen catching overhead light on gnarled ridges.
    let fresnel = pow(1.0 - max(dot(tube_n, -eye_way), 0.0), 3.0);
    let up_catch = smoothstep(-0.2, 0.8, tube_n.y);
    let stem_gloss = clamp(1.0 - rough, 0.18, 0.92);
    let stem_half = normalize(normalize(vec3<f32>(0.20, 0.94, 0.28)) - eye_way);
    let stem_spec = pow(max(dot(tube_n, stem_half), 0.0), mix(10.0, 44.0, stem_gloss));
    let stem_rad = max(mapped, vec3<f32>(0.0));
    if is_linear_lightmap {
        colour = colour + stem_rad * grass.hang.stem_shine.rgb * (stem_gloss * (0.022 * fresnel * up_catch + 0.068 * stem_spec));
    } else {
        colour = colour + colour * (0.45 * stem_gloss * (fresnel * up_catch + 0.55 * stem_spec));
    }

@if(GRASS_CONTACT && DEPTH_PREPASS) {
    let light = grass_contact_light();
    let shadow = grass_contact(in.world_position, tube_n, light.xyz, in.position.xy, CONTACT_REACH, CONTACT_DARK);
    colour = colour * mix(1.0, shadow, light.w);
}
@if(GRASS_CONTACT) {
    if plant_lights.n_directional_lights > 0u {
        let plant_z = (view.view_from_world * vec4<f32>(in.world_position, 1.0)).z;
        let plant_lit = fetch_directional_shadow(0u, vec4<f32>(in.world_position, 1.0), tube_n, plant_z, in.position.xy);
        let plant_dark = clamp(plant_lights.directional_lights[0].color.r, 0.0, 1.0);
        colour = colour * mix(1.0, plant_lit, plant_dark);
    }
}
@if(GRASS_BOUNCE) {
    if linear_main {
        let fight = fight_bounce(in.world_position, tube_n, -eye_way);
        colour = colour + decode_22(albedo) * fight.rgb * fight.w;
    }
}
    if (flags & FOGGED) != 0u {
@if(GRASS_CONTACT) {
        colour = room_fog(colour, in.world_position, linear_main);
} @else {
        var fog_col = grass.fog_color.rgb;
        if linear_main {
            fog_col = decode_22(fog_col);
        }
        colour = fog(colour, in.world_position, grass.fog_range, fog_col);
}
    }
    return vec4<f32>(colour, 1.0);
}
}

@if(GRASS_HANG_LEAF) {
@vertex
fn vertex(attributes: Attributes) -> Varyings {
    let world_from_local = leaf_world(attributes);
    let h = hang_leaf_of(world_from_local, attributes);
    var out: Varyings;
    if h.fade <= 0.0 {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    out.position = position_world_to_clip(h.world);
    out.uv = h.uv;
    out.uv_b = h.uv_b;
    out.world_position = h.world;
    out.fade = h.fade;
    out.normal = h.normal;
    out.origin = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(grass.origin.xyz, 1.0),
    ).xyz;
    out.pack = vec4<f32>(h.seed, h.sky, h.number, h.touching);
    out.shade_along = vec2<f32>(h.shade, h.along);
    out.host = (world_from_local * vec4<f32>(h.host, 0.0)).xyz;
    out.rest = h.rest;
    return out;
}

@vertex
fn hidden(attributes: Attributes) -> Varyings {
    let _slot = attributes.slot;
    var out: Varyings;
    out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    return out;
}

@fragment
fn fragment(in: Varyings, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let flags = u32(grass.shape.w);
    let has_art = (flags & HANG_ART) != 0u;
    let tex = select(
        vec4<f32>(0.22, 0.34, 0.14, 1.0),
        textureSampleBias(art_texture, art_sampler, in.uv, view.mip_bias),
        has_art,
    );
@if(!GRASS_DEPTH_EQUAL) {
    if !kept(tex.a, in.fade, -1.0, in.position.xy) {
        discard;
    }
}

    let has_lightmap = (flags & LIGHTMAPPED) != 0u;
    let is_linear_lightmap = has_lightmap && (flags & LINEAR_LIGHTMAP) != 0u;
    let linear_main = clock_list.now.z > 0.5;

    var leaf_n = normalize(in.normal);
    if !front_facing {
        leaf_n = -leaf_n;
    }
    let eye_way = normalize(in.world_position - view.world_position);

    // Perturb leaf normal by OpenGL tangent-space normal map when bound.
    if (flags & HANG_NORMAL) != 0u {
        let nm = textureSampleBias(relief_texture, art_sampler, in.uv, view.mip_bias).rgb * 2.0 - 1.0;
        let dp_dx = dpdx(in.world_position);
        let dp_dy = dpdy(in.world_position);
        let duv_dx = dpdx(in.uv);
        let duv_dy = dpdy(in.uv);
        let det = duv_dx.x * duv_dy.y - duv_dy.x * duv_dx.y;
        if abs(det) > 1e-8 {
            let inv_det = 1.0 / det;
            let raw_t = (dp_dx * duv_dy.y - dp_dy * duv_dx.y) * inv_det;
            let raw_b = (dp_dy * duv_dx.x - dp_dx * duv_dy.x) * inv_det;
            let t_ortho = raw_t - leaf_n * dot(raw_t, leaf_n);
            let b_ortho = raw_b - leaf_n * dot(raw_b, leaf_n);
            if dot(t_ortho, t_ortho) > 1e-8 && dot(b_ortho, b_ortho) > 1e-8 {
                let tn = normalize(t_ortho);
                let bn = normalize(b_ortho);
                // Top-down UV +v points downward; OpenGL normal +Y points upward (-bn).
                // Crisp vein relief (1.55) so close-up leaves show sculpted midribs and veins.
                leaf_n = normalize(tn * (nm.x * 1.55) - bn * (nm.y * 1.55) + leaf_n * max(nm.z, 0.20));
            }
        }
    }

    var rough = 0.42;
    if (flags & HANG_ROUGH) != 0u {
        rough = textureSampleBias(leaf_maps_texture, art_sampler, in.uv, view.mip_bias).r;
    }
    // Rain-wet waxy upper cuticle vs rougher, cooler matte underside.
    let raw_rough = rough;
    if front_facing {
        rough = clamp(rough * 0.72, 0.11, 0.62);
    } else {
        rough = clamp(rough * 1.25 + 0.18, 0.48, 0.92);
    }

    // Per-leaf & per-cluster botanical variation + aged/weathered leaves + vein contrast + wall cavity AO.
    let leaf_cell = floor(in.rest * 14.0);
    let cell_h = dot(leaf_cell, vec3<f32>(12.9898, 78.233, 37.719));
    let h1 = fract(sin(in.pack.z * 12.9898 + in.pack.x * 78.233 + cell_h * 0.37) * 43758.5453);
    let h2 = fract(sin(in.pack.z * 39.3468 + in.pack.x * 11.135 + cell_h * 0.73) * 24634.6345);
    let lum_var = 0.68 + h1 * 0.48;
    let tip_young = smoothstep(0.72, 1.0, in.shade_along.y) * 0.10;
    let old_weathered = smoothstep(0.70, 0.95, h2) * (1.0 - in.shade_along.y * 0.45);
    var tint_shift = mix(grass.hang.leaf_cool.rgb, grass.hang.leaf_warm.rgb, h2);
    tint_shift = mix(tint_shift, grass.hang.leaf_young.rgb, tip_young);
    tint_shift = mix(tint_shift, grass.hang.leaf_old.rgb, old_weathered * grass.hang.leaf_old.w);
    if !front_facing {
        tint_shift = tint_shift * grass.hang.leaf_under.rgb;
    }
    // Venation micro-contrast from the roughness map (veins vs glossy lamina).
    let vein_mod = mix(0.84, 1.16, smoothstep(0.20, 0.58, raw_rough));
    let root_ao = mix(0.72, 1.0, smoothstep(0.0, 0.16, in.shade_along.y));
    // Grounded rock-contact darkening in shaded crevices while keeping wall clumps readable in dark canyons.
    let wall_ao = mix(1.0, mix(0.82, 0.96, smoothstep(0.10, 0.70, in.pack.y)), in.pack.w);
    let raw_albedo = tex.rgb * grass.diffuse.rgb * tint_shift * lum_var * vein_mod * in.shade_along.x * root_ao * wall_ao;
    // Greyer by the share the area's look asks for.
    let luma = dot(raw_albedo, vec3<f32>(0.299, 0.587, 0.114));
    let albedo = clamp(mix(raw_albedo, vec3<f32>(luma), grass.hang.leaf_grey.x), vec3<f32>(0.01), vec3<f32>(1.0));

    var mapped = vec3<f32>(0.35);
    if has_lightmap {
        mapped = ground_light(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0), normalize(in.host), in.position.xy, in.world_position);
    }
    var lit = vec3<f32>(0.0);
    if grass.flash_at.w > 0.0 {
        lit = flash(in.world_position, grass.flash_at, grass.flash_colour.rgb);
    }

    // Combine upward sky shaping with tilted canyon directional wrap so normal-mapped veins
    // sculpt and shade clearly up close even inside shaded corridors.
    let canyon_dir = select(
        normalize(vec3<f32>(0.26, 0.88, 0.38)),
        normalize(probes.sun_way.xyz),
        probes.sun_way.w >= 0.5,
    );
    // Each strand carries one lightmap value, so the leaf's own facing must give
    // the light its direction: soft wrapped light from the canyon's light, and
    // more sky on leaves that face up than on leaves that face down.
    let wrap_l = max(dot(leaf_n, canyon_dir) * 0.6 + 0.4, 0.0);
    let vein_wrap = 0.45 + 0.85 * wrap_l * wrap_l;
    let sky_face = 0.62 + 0.48 * smoothstep(-0.7, 0.9, leaf_n.y);
    let shape_val = shaped(leaf_n, eye_way) * vein_wrap * sky_face;
    let back_strength = grass.diffuse.w;
    let sheen_strength = grass.emissive.x;
    let sky = in.pack.y;
    // Gently attenuate bright upper-lip lightmaps as long strands hang down into dark cave shade.
    // Only free strands darken as they hang; leaves on their host take its light.
    let depth_shade = mix(1.0, grass.hang.leaf_bright.w, in.shade_along.y * (1.0 - sky) * (1.0 - in.pack.w));

    // Subdued sky-gated translucency: open-sky leaves and backlit undersides glow soft warm-olive.
    let top_catch = smoothstep(-0.35, 0.9, abs(leaf_n.y));
    let view_up = smoothstep(-0.6, 0.6, eye_way.y);
    let sky_gate = smoothstep(0.10, 0.80, sky);
    let back_side_boost = select(1.25, 0.92, front_facing);
    // A leaf seen against the light glows through: more when the eye looks toward it.
    let against = pow(max(dot(eye_way, canyon_dir), 0.0), 3.0);
    let trans_amt = back_strength * back_side_boost * (0.28 + 0.50 * top_catch) * (0.55 + 0.45 * sky_gate) * (0.75 + 0.25 * view_up) * (0.70 + 1.60 * against);
    let back_tint = grass.hang.leaf_through.rgb;

    // Physical rain-wet jungle cuticle: tight sharp vein-modulated specular glints
    // with minimal broad Fresnel so leaves stay rich dark wet green (zero silver frost)
    // while catching crisp rain highlights matching the wet rock behind them.
    let ndv = max(dot(leaf_n, -eye_way), 0.0);
    let fresnel = pow(1.0 - ndv, 4.8);
    let up_spec = smoothstep(-0.10, 0.85, leaf_n.y);
    let gloss = clamp(1.0 - rough, 0.14, 0.94);
    let wet_patch = gloss * gloss;
    let half_vec = normalize(canyon_dir - eye_way);
    let spec_power = mix(75.0, 220.0, wet_patch);
    let lobe_spec = pow(max(dot(leaf_n, half_vec), 0.0), spec_power) * wet_patch;
    let sky_half = normalize(vec3<f32>(0.0, 1.0, 0.0) - eye_way);
    let sky_glint = pow(max(dot(leaf_n, sky_half), 0.0), mix(100.0, 280.0, wet_patch)) * wet_patch * select(0.0, 1.0, front_facing);
    let sheen_amt = sheen_strength * ((0.010 + 0.22 * fresnel) * wet_patch * up_spec + lobe_spec * 2.5 * select(0.18, 1.0, front_facing)) * (1.0 - 0.25 * in.pack.w)
        + sheen_strength * sky_glint * 2.4;

    // The leaves' light on free strands, on leaves that lie on their host, and
    // under open sky.
    let hang_bright = mix(mix(grass.hang.leaf_bright.x, grass.hang.leaf_bright.y, in.pack.w), grass.hang.leaf_bright.z, sky_gate) * depth_shade;

    var colour: vec3<f32>;
    if is_linear_lightmap {
        let base_rad = max(mapped, vec3<f32>(0.0)) * hang_bright;
        var lightmap = base_rad * decode_22(vec3<f32>(shape_val));
        if grass.flash_at.w > 0.0 {
            lightmap = lightmap + decode_22(lit);
        }
        let lin_albedo = decode_22(albedo);
        let transmitted = lin_albedo * back_tint * base_rad * (trans_amt * 0.85);
        // Tight sharp rain-wet cuticle glints scaled strictly to local radiance (olive-neutral, zero silver frost).
        let wet_spec = base_rad * grass.hang.leaf_shine.rgb * (sheen_amt * mix(0.068, 0.042, in.pack.w));
        let linear_colour = lin_albedo * lightmap + transmitted + wet_spec;
        colour = select(pow(max(linear_colour, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)), linear_colour, linear_main);
    } else {
        let gain = select(1.0, BAKED_GAIN, (flags & BAKED) != 0u);
        var lightmap = select(mapped, mapped * gain, has_lightmap);
        if !has_lightmap {
            lightmap = vec3<f32>(0.25) * shape_val
                + list_light(in.world_position, in.origin, leaf_n, eye_way);
            colour = albedo * min(lightmap + lit, vec3<f32>(1.0));
        } else {
            colour = albedo * min(lightmap * shape_val + lit, vec3<f32>(1.0));
        }
        colour = colour + albedo * back_tint * lightmap * (trans_amt * 0.30);
        colour = colour + lightmap * grass.hang.leaf_shine_plain.rgb * (sheen_amt * 0.038);
        if linear_main {
            colour = decode_22(colour);
        }
    }

@if(GRASS_CONTACT && DEPTH_PREPASS) {
    let light = grass_contact_light();
    let shadow = grass_contact(in.world_position, leaf_n, light.xyz, in.position.xy, CONTACT_REACH, CONTACT_DARK);
    colour = colour * mix(1.0, shadow, light.w);
}
@if(GRASS_CONTACT) {
    if plant_lights.n_directional_lights > 0u {
        let plant_z = (view.view_from_world * vec4<f32>(in.world_position, 1.0)).z;
        let plant_lit = fetch_directional_shadow(0u, vec4<f32>(in.world_position, 1.0), leaf_n, plant_z, in.position.xy);
        let plant_dark = clamp(plant_lights.directional_lights[0].color.r, 0.0, 1.0);
        colour = colour * mix(1.0, plant_lit, plant_dark);
    }
}
@if(GRASS_BOUNCE) {
    if linear_main {
        let fight = fight_bounce(in.world_position, leaf_n, -eye_way);
        colour = colour + decode_22(albedo) * fight.rgb * fight.w;
    }
}
    if (flags & FOGGED) != 0u {
@if(GRASS_CONTACT) {
        colour = room_fog(colour, in.world_position, linear_main);
} @else {
        var fog_col = grass.fog_color.rgb;
        if linear_main {
            fog_col = decode_22(fog_col);
        }
        colour = fog(colour, in.world_position, grass.fog_range, fog_col);
}
    }
    return vec4<f32>(colour, 1.0);
}
}

}
