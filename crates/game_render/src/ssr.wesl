// Screen-Space Reflections pass (`ssr.rs`), running in linear HDR after
// `main_opaque_pass_3d` and restoring `ViewTarget.a = 1.0`.
//
// Opaque smooth/metallic/env-mapped surfaces encode `(r_bin << 4 | s_bin) + 2.0`
// into `ViewTarget.a` in `odyssey.wesl`, so matte stone, sand, and skin take zero
// SSR cost and get zero unwanted shine.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_render::view::View;
@if(RAIN_RINGS) import kjk::rain_ripples;
import kjk::ssr_march::{MARCH_HIT, MARCH_MISS, MarchThickness, MarchView, march};

@if(RAY_QUERIES) enable wgpu_ray_query;

struct SsrParams {
    // [vp_min_x, vp_min_y, vp_max_x, vp_max_y] in pixels.
    bounds: vec4<u32>,
    // x: frame_count, y: debug_mode (1 = isolated SSR contribution), zw: unused.
    frame_debug: vec4<u32>,
    // x: elapsed_secs for ocean SSR wave ripples, y: the reflections'
    // strength, z: 1 when the view blends its frames (TAA or DLSS), so a
    // glossy reflection may change from frame to frame. w: how much rain
    // falls now (`rain::RainIntensity`), which bends the puddles'
    // reflections under `RAIN_RINGS`.
    wave_time: vec4<f32>,
    // x: the share of the area's surroundings a missed reflection takes
    // (`surroundings.rs`). y: 1 when the water system draws the area's sea,
    // which then writes its own normal from the live waves where the
    // shaded normals are (`kjk_game::water_field::WaterLive`). z: how
    // bright a traced hit on a room's triangle shows its colour and baked
    // light, or 0 for the light probes' guess (`surroundings::lit_hits`).
    // w: how strongly the sky a surface's bake says it cannot see is kept
    // out of the surroundings it mirrors, 0 for not at all
    // (`surroundings::occlusion`).
    surroundings: vec4<f32>,
    // xyz: where the surroundings were shot, w: the radius of the sphere a
    // missed reflection is read on (0 for infinitely far).
    surroundings_sphere: vec4<f32>,
    // x: how much the area's reflections are water's (`surroundings.rs`'s
    // `water_fresnel`). y: how many times their light the probes' pictures
    // hold (`exposure`). z: 1 when the frame before left a history for
    // `ssr_soft.wesl`. w: unused.
    area: vec4<f32>,
    // xyz: the sky the area's bake lit it with, the light a level surface
    // under the whole sky takes; w: its brightness at the horizon over
    // straight up (the look file's `sky_light` and `sky_horizon`). Zero
    // without one.
    sky: vec4<f32>,
    // How the rain's puddles mirror (`surroundings.rs`'s `Pools`): x how far
    // one open to the sky turns its ray up toward straight above, y how many
    // times brighter one under a roof mirrors, z the share of the bake's sky
    // one under a roof adds as a sheen of the misty daylight. w: unused.
    pools: vec4<f32>,
}

// The light of the bake's sky the way `toward` looks, as the bake has it:
// `h + (1 - h) z` over its mean on a level surface, `h + (1 - h) 2/3`.
fn bake_sky(toward: vec3<f32>) -> vec3<f32> {
    let h = ssr.sky.w;
    let shine = (h + (1.0 - h) * clamp(toward.y, 0.0, 1.0)) / (h + (1.0 - h) * 2.0 / 3.0);
    return ssr.sky.rgb * shine;
}

// What a puddle under a roof mirrors, from what its ray met, `hit`: by
// `ssr.pools`, brighter by `y`, with a share `z` of the bake's sky added as a
// sheen of the misty daylight. `roofed` is 1 for a puddle wholly under a
// roof, 0 for one open to the sky and for any other surface.
fn pool_light(hit: vec3<f32>, roofed: f32) -> vec3<f32> {
    if roofed <= 0.0 {
        return hit;
    }
    return hit * mix(1.0, ssr.pools.y, roofed) + ssr.sky.rgb * (ssr.pools.z * roofed);
}

// How much a surface reflects seen from straight above. By default a
// strength near 1 makes it shine like metal. In an area whose reflection
// file asks for water's (`ssr.area.x`), a surface that is not live water
// reflects 2% from straight above, as water does, and its strength says how
// much of it the water covers.
fn surface_f0(refl_str: f32, is_water_ssr: bool) -> f32 {
    let own = select(mix(0.04, 0.72, refl_str), 0.07, is_water_ssr);
    return select(mix(own, 0.02, clamp(ssr.area.x, 0.0, 1.0)), own, is_water_ssr);
}

fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

@if(SSR_HALF_COMPOSITE) {
@group(0) @binding(0) var scene_tex: texture_2d<f32>;
@group(0) @binding(1) var half_tex: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<uniform> ssr: SsrParams;

// The half-size reflections, read through the hardware's bilinear filter. A
// half-size pixel that traced nothing holds zero, so it adds no reflection
// and takes no light away.
@fragment
fn composite_half(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel_u = vec2<u32>(in.position.xy);
    let tex_size_i = vec2<i32>(textureDimensions(scene_tex));
    let pixel_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), tex_size_i - vec2<i32>(1));
    let src = textureLoad(scene_tex, pixel_i, 0i);
    if any(pixel_u < ssr.bounds.xy) || any(pixel_u >= ssr.bounds.zw) {
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    let debug_isolated = ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u;
    if src.a < 2.5 {
        if debug_isolated {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }

    let vp_origin = vec2<f32>(ssr.bounds.xy);
    let vp_size = max(vec2<f32>(ssr.bounds.zw - ssr.bounds.xy), vec2<f32>(1.0));
    let half_uv = clamp((in.position.xy - vp_origin) / vp_size, vec2<f32>(0.0), vec2<f32>(1.0));
    let s = textureSampleLevel(half_tex, linear_sampler, half_uv, 0.0);
    if debug_isolated {
        return vec4<f32>(sanitize_hdr(s.rgb), 1.0);
    }
    let out_col = src.rgb * (1.0 - clamp(s.a, 0.0, 1.0)) + s.rgb;
    return vec4<f32>(sanitize_hdr(out_col), 1.0);
}
} @else {
@group(0) @binding(0) var scene_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var normal_tex: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;
@group(0) @binding(4) var<uniform> view: View;
@group(0) @binding(5) var<uniform> ssr: SsrParams;
@group(0) @binding(6) var water_spectrum_tex: texture_2d<f32>;
@group(0) @binding(7) var water_spectrum_sampler: sampler;
fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
}

// The normal each surface was shaded with, after its normal map
// (`detail_normals.rs`), folded onto an octahedron around the up axis.
// Outside the -1 to 1 square where nothing wrote it.
@group(1) @binding(0) var detail_normal_tex: texture_2d<f32>;
// The depth pyramid (`hiz.rs`), which the march skips through.
@group(1) @binding(2) var hiz_tex: texture_2d<f32>;
@if(SSR_SURROUNDINGS) {
// The area's surroundings (`surroundings.rs`): six square 90-degree views
// stacked top to bottom, Bevy's +X, -X, +Z, -Z, +Y and -Y, each lightly
// blurred on the left half and broadly on the right half.
@group(1) @binding(1) var surroundings_tex: texture_2d<f32>;
}
@if(SSR_PROBES) {
// The pictures of the surroundings shot along the area
// (`surroundings::Probes`), one layer each, laid out as `surroundings_tex`.
@group(1) @binding(3) var probes_tex: texture_2d_array<f32>;

const MOST_PROBES: u32 = 16u;

struct ProbeList {
    // x: how many probes there are. yzw: unused.
    head: vec4<u32>,
    // Two vectors for each probe: its centre and the radius of the sphere
    // its rays are read on, then the distance up to which it has its whole
    // weight, the distance over which its weight falls to nothing, its
    // strength and one unused.
    probes: array<vec4<f32>, 32>,
}

@group(1) @binding(4) var<uniform> probe_list: ProbeList;
}

@if(SSR_SOFT) {
// What `ssr_soft.wesl` needs to know of a satin surface's reflection.
// `soft_bin` is 0 for every other surface, which is drawn as it was traced.
var<private> soft_bin: u32 = 0u;
var<private> soft_weight: f32 = 0.0;
// How far the ray went, or 0 when it found nothing.
var<private> soft_reach: f32 = 0.0;

// Below this roughness bin the cone is narrower than two degrees.
const SATIN_BIN: u32 = 3u;
}

fn decode_detail_normal(e: vec2<f32>) -> vec3<f32> {
    var n = vec3<f32>(e.x, 1.0 - abs(e.x) - abs(e.y), e.y);
    let fold = max(-n.y, 0.0);
    n.x = n.x + select(fold, -fold, n.x >= 0.0);
    n.z = n.z + select(fold, -fold, n.z >= 0.0);
    return normalize(n);
}

// Whether a surface wrote `e`. A value that is not a number counts as
// unwritten.
fn detail_normal_written(e: vec2<f32>) -> bool {
    return all(abs(e) <= vec2<f32>(1.0));
}

fn detail_normal(pixel: vec2<i32>, fallback: vec3<f32>) -> vec3<f32> {
    let e = textureLoad(detail_normal_tex, pixel, 0i).rg;
    if !detail_normal_written(e) {
        return fallback;
    }
    return decode_detail_normal(e);
}
@if(RAY_QUERIES) {
const DDGI_NEAR_DIM_X: u32 = 16u;
const DDGI_NEAR_DIM_Y: u32 = 8u;
const DDGI_NEAR_DIM_Z: u32 = 16u;
const DDGI_FAR_DIM_X: u32 = 16u;
const DDGI_FAR_DIM_Y: u32 = 16u;
const DDGI_FAR_DIM_Z: u32 = 16u;
const DDGI_FAR_BASE: u32 = 2048u;
const DDGI_TOTAL_COUNT: u32 = 6144u;
const MAX_LIGHTS: u32 = 32u;
const LIGHT_COMBAT: u32 = 1u;
const RAY_WALLS: u32 = 3u;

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

fn ddgi_unpack_rgb(p: vec2<u32>) -> vec3<f32> {
    let rg = unpack2x16float(p.x);
    let ba = unpack2x16float(p.y);
    return vec3<f32>(rg.x, rg.y, ba.x);
}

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

@group(0) @binding(8) var scene_rays: acceleration_structure;
@group(0) @binding(9) var<storage, read> ddgi: DdgiVolume;
@group(0) @binding(10) var<storage, read> lights: LightList;

// The rooms' triangles (`ray_structures.rs`): each merged geometry's first
// triangle and count, each triangle's colour, glow and normal, and the
// light its lightmap gives its three corners.
const RAY_ROOM: u32 = 0x40000u;

struct RayTri {
    w0: u32,
    w1: u32,
    w2: u32,
}

struct RayTriLight {
    a: u32,
    b: u32,
    c: u32,
}

@group(0) @binding(11) var<storage, read> ray_geoms: array<vec2<u32>>;
@group(0) @binding(12) var<storage, read> ray_tris: array<RayTri>;
@group(0) @binding(13) var<storage, read> ray_tri_light: array<RayTriLight>;

fn unpack_rgb9e5(v: u32) -> vec3<f32> {
    if v == 0u {
        return vec3<f32>(0.0);
    }
    let scale = exp2(f32(i32((v >> 27u) & 31u) - 24));
    return vec3<f32>(f32(v & 511u), f32((v >> 9u) & 511u), f32((v >> 18u) & 511u)) * scale;
}

// What a ray that hit a room's triangle sees of it: its colour times the
// light its lightmap gives the point hit, plus its glow, in linear light.
// `w` is 0 where the hit is not on a room's triangle with a lightmap.
fn lit_room_hit(custom_data: u32, geom_idx: u32, prim_idx: u32, bary: vec2<f32>) -> vec4<f32> {
    if (custom_data & RAY_ROOM) == 0u {
        return vec4<f32>(0.0);
    }
    let n_geoms = arrayLength(&ray_geoms);
    let n_tris = min(arrayLength(&ray_tris), arrayLength(&ray_tri_light));
    let geom_slot = (custom_data & 0xffffu) + geom_idx;
    if n_geoms == 0u || n_tris == 0u || geom_slot >= n_geoms {
        return vec4<f32>(0.0);
    }
    let gm = ray_geoms[min(geom_slot, n_geoms - 1u)];
    let tri_count = gm.y >> 8u;
    if tri_count == 0u {
        return vec4<f32>(0.0);
    }
    let tri_idx = min(gm.x + min(prim_idx, tri_count - 1u), n_tris - 1u);
    let corners = ray_tri_light[tri_idx];
    if corners.a == 0u && corners.b == 0u && corners.c == 0u {
        return vec4<f32>(0.0);
    }
    let light = unpack_rgb9e5(corners.a) * (1.0 - bary.x - bary.y)
        + unpack_rgb9e5(corners.b) * bary.x
        + unpack_rgb9e5(corners.c) * bary.y;
    let tri = ray_tris[tri_idx];
    let srgb = vec3<f32>(f32(tri.w0 & 0xffu), f32((tri.w0 >> 8u) & 0xffu), f32((tri.w0 >> 16u) & 0xffu)) / 255.0;
    let albedo = pow(srgb, vec3<f32>(2.2));
    let glow = select(vec3<f32>(0.0), unpack_rgb9e5(tri.w1), ((tri.w0 >> 24u) & 1u) != 0u);
    return vec4<f32>(albedo * light + glow, 1.0);
}

fn rt_ddgi_sample_cascade(is_far: bool, world_pos: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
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
    let p_bias = world_pos + n * select(0.14, 0.24, is_far);
    var edge_fade = 1.0;
    if is_far {
        let fade_end_cells = vec3<f32>(5.75, 5.75, 5.75);
        let d_rel = abs(p_bias - ddgi.header.cam_center.xyz) / (fade_end_cells * spacing);
        let r = max(length(d_rel.xz), d_rel.y);
        if r >= 1.0 {
            return vec4<f32>(0.0);
        }
        edge_fade = 1.0 - smoothstep(0.65, 1.0, r);
    }
    let nw = n * n;
    let cell_bias = ddgi.header.origin_blocks.xyz * select(
        vec3<i32>(32, 12, 32),
        vec3<i32>(9, 6, 9),
        is_far,
    );
    let ax = select(1u, 0u, n.x > 0.0);
    let ay = select(3u, 2u, n.y > 0.0);
    let az = select(5u, 4u, n.z > 0.0);
    let grid_f = p_bias / spacing - vec3<f32>(0.5);
    let base_cell = vec3<i32>(floor(grid_f));
    let frac = grid_f - vec3<f32>(base_cell);
    var acc = vec3<f32>(0.0);
    var w_sum = 0.0;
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
                let abs_cell = cell + cell_bias;
                let sx = u32(abs_cell.x) & 15u;
                let sz = u32(abs_cell.z) & 15u;
                let slot = select(
                    sx | ((u32(abs_cell.y) & 7u) << 4u) | (sz << 7u),
                    DDGI_FAR_BASE + (sx | ((u32(abs_cell.y) & 15u) << 4u) | (sz << 8u)),
                    is_far,
                );
                let cs = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state;
                if cs.w <= 0 || any(cs.xyz != abs_cell) {
                    continue;
                }
                let back_r = unpack2x16float(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[0].y).y;
                let valid_w = 1.0 - smoothstep(0.25, 0.45, back_r);
                if valid_w <= 1e-4 {
                    continue;
                }
                let w = tri * valid_w;
                let x = ddgi_unpack_rgb(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[ax]);
                let y = ddgi_unpack_rgb(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[ay]);
                let z = ddgi_unpack_rgb(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[az]);
                acc = acc + (x * nw.x + y * nw.y + z * nw.z) * w;
                w_sum = w_sum + w;
            }
        }
    }
    let irr = select(vec3<f32>(0.0), (acc / max(w_sum, 1e-4)) * ddgi.header.bounce_params.z, w_sum > 1e-4);
    let cov = edge_fade * smoothstep(0.0, 0.25, w_sum);
    return vec4<f32>(irr, cov);
}

fn rt_ddgi_sample(world_pos: vec3<f32>, surf_n: vec3<f32>) -> vec3<f32> {
    let flags = ddgi.header.near_origin_flags.w;
    if (flags & 1) == 0 {
        return vec3<f32>(0.0);
    }
    let n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(surf_n), dot(surf_n, surf_n) > 1e-8);
    // Pick a single cascade per reflection hit so SSR never double-samples and C1 never leaks
    // into C0 wall gaps; fall back directly to C1 when RT GI is off (bit 64) or when baked
    // areas only update C0 for dynamic combat bounce (bit 128).
    if (flags & (64 | 128)) == 0 {
        let spacing0 = max(ddgi.header.near_spacing_frame.xyz, vec3<f32>(0.1));
        let p_bias0 = world_pos + n * 0.14;
        let d_rel0 = abs(p_bias0 - ddgi.header.cam_center.xyz) / (vec3<f32>(5.75, 2.15, 5.75) * spacing0);
        if max(length(d_rel0.xz), d_rel0.y) < 0.80 {
            let c0 = rt_ddgi_sample_cascade(false, world_pos, n);
            return c0.rgb * c0.w;
        }
    }
    let c1 = rt_ddgi_sample_cascade(true, world_pos, n);
    return c1.rgb * c1.w;
}

// What a ray-traced reflection gives: `found` is false when the surface is
// too rough to trace or the ray hit nothing, and the reflection then falls
// back to the next source (`trace_ssr`).
struct RtReflection {
    found: bool,
    colour: vec4<f32>,
    // The ray met nothing up to 600 m and shows the bake's sky.
    sky: bool,
}

fn rt_reflection_fallback(
    origin: vec3<f32>,
    refl_dir: vec3<f32>,
    roughness: f32,
    refl_str: f32,
    surf_n: vec3<f32>,
    view_dir: vec3<f32>,
    src_rgb: vec3<f32>,
    is_water_ssr: bool,
    cam_dist: f32,
    half_mode: bool,
    roofed: f32,
) -> RtReflection {
    let debug_isolated = ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u;
    if !is_water_ssr && roughness > 0.36 {
        return RtReflection(false, vec4<f32>(0.0), false);
    }
    var q: ray_query;
    rayQueryInitialize(&q, scene_rays, RayDesc(RAY_FLAG_FORCE_OPAQUE, RAY_WALLS, 0.04, 36.0, origin, refl_dir));
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);

    // A ray that hits nothing within 36 m fades out entirely by its
    // distance, so it counts as a miss. Where the look file gives the sky
    // the bake lit the area with, the ray goes on to 600 m, past the room
    // that draws the sky, and one that meets nothing there sees that sky.
    var sky_seen = false;
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        if ssr.sky.w <= 0.0 {
            return RtReflection(false, vec4<f32>(0.0), false);
        }
        var far: ray_query;
        rayQueryInitialize(&far, scene_rays, RayDesc(RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT, RAY_WALLS, 36.0, 600.0, origin, refl_dir));
        _ = rayQueryProceed(&far);
        if rayQueryGetCommittedIntersection(&far).kind != RAY_QUERY_INTERSECTION_NONE {
            return RtReflection(false, vec4<f32>(0.0), false);
        }
        sky_seen = true;
    }
    var hit_col = vec3<f32>(0.0);
    var hit_t = 36.0;
    // In an area whose reflection file asks for it (`surroundings.rs`), a
    // hit on a room's triangle with a lightmap shows its colour and its
    // baked light, as the main pass draws it, and no longer the light
    // probes' guess with no colour.
    var lit = vec4<f32>(0.0);
    if sky_seen {
        lit = vec4<f32>(min(bake_sky(refl_dir), vec3<f32>(4.0)), 1.0);
    } else if ssr.surroundings.z > 0.0 {
        lit = lit_room_hit(hit.instance_custom_data, hit.geometry_index, hit.primitive_index, hit.barycentrics);
    }
    if sky_seen {
        hit_t = 0.0;
        hit_col = lit.rgb;
    } else if lit.w > 0.5 {
        hit_t = hit.t;
        hit_col = min(lit.rgb * ssr.surroundings.z, vec3<f32>(4.0));
    } else {
        hit_t = hit.t;
        let hit_pos = origin + refl_dir * hit.t;
        let hit_n_raw = -refl_dir + vec3<f32>(0.0, 0.15, 0.0);
        let hit_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(hit_n_raw), dot(hit_n_raw, hit_n_raw) > 1e-8);
        var rad = rt_ddgi_sample(hit_pos, hit_n);
        if (ddgi.header.near_origin_flags.w & 2) == 0 && ddgi.header.sky_ambient.w > 0.01 {
            rad = rad + ddgi.header.sky_ambient.rgb * 0.20;
        }
        let n_lights = min(lights.count, MAX_LIGHTS);
        for (var i = 0u; i < n_lights; i++) {
            let lgt = lights.lights[min(i, MAX_LIGHTS - 1u)];
            let r = lgt.position_radius.w;
            if r <= 1e-4 {
                continue;
            }
            let at = lgt.position_radius.xyz;
            let half = lgt.way.w;
            var l_pos = at;
            if half > 0.0 {
                l_pos = at + lgt.way.xyz * clamp(dot(hit_pos - at, lgt.way.xyz), -half, half);
            }
            let to_l = l_pos - hit_pos;
            let d2 = dot(to_l, to_l);
            if d2 < r * r {
                let d = sqrt(d2);
                let fall = clamp(1.0 - d / r, 0.0, 1.0);
                let c = max(lgt.color_multiplier.rgb, vec3<f32>(0.0));
                let lcol = c * (c * (c * 0.305306011 + 0.682171111) + 0.012522878);
                let lscale = select(0.30, 0.45, lgt.kind.z == LIGHT_COMBAT);
                rad = rad + lcol * (lgt.color_multiplier.w * fall * fall * lscale);
            }
        }
        hit_col = min(rad * 0.42, vec3<f32>(4.0));
        // The light at the hit knows nothing of the surface's own colour,
        // so the foot of a dark rock in the sun would reflect as pale grey.
        // Where the screen holds the face the ray hit, at the depth the ray
        // hit it, live water takes that face's colour from the screen, up to
        // 1.5 m above the water and fading out by 3 m. Higher hits, such as
        // the slabs over Manaan's sea, keep the light's estimate, whose soft
        // shade the waves do not break into patches.
        let near_water = 1.0 - smoothstep(1.5, 3.0, hit_pos.y - origin.y);
        if is_water_ssr && near_water > 0.0 {
            let clip = view.clip_from_world * vec4<f32>(hit_pos, 1.0);
            if clip.w > 1e-4 {
                let ndc = clip.xyz / clip.w;
                if abs(ndc.x) < 1.0 && abs(ndc.y) < 1.0 {
                    let vp_origin = vec2<f32>(ssr.bounds.xy);
                    let vp_size = max(vec2<f32>(ssr.bounds.zw - ssr.bounds.xy), vec2<f32>(1.0));
                    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
                    let tap = clamp(
                        vec2<i32>(vp_origin + uv * vp_size),
                        vec2<i32>(ssr.bounds.xy),
                        vec2<i32>(ssr.bounds.zw) - vec2<i32>(1),
                    );
                    let tap_depth = textureLoad(depth_tex, tap, 0i);
                    let at = view_distance(ndc.z);
                    let seen = textureLoad(scene_tex, tap, 0i);
                    if tap_depth > 1e-6 && abs(view_distance(tap_depth) - at) < 0.06 + at * 0.003
                        && abs(seen.a - 17.0) >= 0.6
                    {
                        hit_col = mix(hit_col, min(sanitize_hdr(seen.rgb), vec3<f32>(4.0)), near_water);
                    }
                }
            }
        }
    }

@if(SSR_SOFT) {
    soft_reach = select(hit_t, 600.0, sky_seen);
}
    hit_col = pool_light(hit_col, roofed);
    let hit_luma = dot(hit_col, vec3<f32>(0.299, 0.587, 0.114));
    // A dark hit is not a guess: it is the dark wall the ray met, and it
    // takes its whole weight.
    let lit_conf = select(smoothstep(0.003, 0.035, hit_luma), 1.0, lit.w > 0.5);
    let dist_fade = 1.0 - smoothstep(18.0, 36.0, hit_t);
    let cam_fade = select(1.0, 1.0 - smoothstep(85.0, 145.0, cam_dist), is_water_ssr);
    let rough_fade = 1.0 - smoothstep(0.06, 0.36, roughness);
    let ndotv = max(dot(surf_n, view_dir), 0.0);
    let f0 = surface_f0(refl_str, is_water_ssr);
    let fresnel = f0 + (1.0 - f0) * pow(max(1.0 - ndotv, 0.0), select(5.0, 4.0, is_water_ssr));
    let weight = clamp(
        fresnel * refl_str * rough_fade * dist_fade * cam_fade * 0.65 * select(ssr.wave_time.y, 1.0, ssr.wave_time.y <= 0.0)
            * 1.0,
        0.0,
        0.85,
    ) * lit_conf;
    let atten_base = select(0.35, 0.55, is_water_ssr);
    let refl = sanitize_hdr(hit_col * weight);
    if half_mode {
        let atten = select(clamp(weight * atten_base, 0.0, 1.0), 1.0, debug_isolated);
        return RtReflection(true, vec4<f32>(refl, atten), sky_seen);
    }
    if debug_isolated {
        return RtReflection(true, vec4<f32>(refl, 1.0), sky_seen);
    }
    let out_col = src_rgb * (1.0 - weight * atten_base) + refl;
    return RtReflection(true, vec4<f32>(sanitize_hdr(out_col), 1.0), sky_seen);
}
}

const SSR_C1_CS: vec2<f32> = vec2<f32>(0.9703779, 0.2415921);
const SSR_C2_CS: vec2<f32> = vec2<f32>(-0.2927307, 0.9561950);

fn sample_ssr_water_cascade(
    world_xz: vec2<f32>,
    tile_m: f32,
    cs: vec2<f32>,
    drift: vec2<f32>,
    t: f32,
    lod: f32,
) -> vec2<f32> {
    let ca = cs.x;
    let sa = cs.y;
    let rot_pos = vec2<f32>(
        world_xz.x * ca - world_xz.y * sa,
        world_xz.x * sa + world_xz.y * ca,
    );
    let uv = rot_pos / tile_m + drift * t;
    let s = textureSampleLevel(water_spectrum_tex, water_spectrum_sampler, uv, lod);
    let local_slope = s.rg * 2.0 - vec2<f32>(1.0);
    return vec2<f32>(
        local_slope.x * ca + local_slope.y * sa,
        -local_slope.x * sa + local_slope.y * ca,
    );
}

fn sample_ssr_water_slope(world_xz: vec2<f32>, t: f32, cam_dist: f32) -> vec2<f32> {
    let lod1 = clamp(log2(max(cam_dist / 38.0, 1.0)), 0.0, 5.5);
    let c1 = sample_ssr_water_cascade(world_xz, 32.0, SSR_C1_CS, vec2<f32>(0.022, 0.011), t, lod1);

    let lod2 = clamp(log2(max(cam_dist / 16.0, 1.0)), 0.0, 6.0);
    let c2 = sample_ssr_water_cascade(world_xz, 12.7, SSR_C2_CS, vec2<f32>(0.032, -0.015), t, lod2);

    return (c1 * 0.24 + c2 * 0.26) * 0.62;
}

fn world_from_screen(frame_uv: vec2<f32>, depth_val: f32) -> vec3<f32> {
    let ndc = vec4<f32>(frame_uv.x * 2.0 - 1.0, 1.0 - frame_uv.y * 2.0, depth_val, 1.0);
    let world_h = view.world_from_clip * ndc;
    let w_sign = select(-1.0, 1.0, world_h.w >= 0.0);
    return world_h.xyz / (max(abs(world_h.w), 1e-6) * w_sign);
}

@if(SSR_SURROUNDINGS || SSR_PROBES) {
// Where `dir` meets a picture of the surroundings: x and y within its
// view, z its view's number.
fn surroundings_texel(dir: vec3<f32>, side: u32) -> vec3<f32> {
    let a = abs(dir);
    var face: u32;
    var depth: f32;
    var u_num: f32;
    var v_num: f32;
    if a.y >= a.x && a.y >= a.z {
        let pos = dir.y >= 0.0;
        face = select(5u, 4u, pos);
        depth = a.y;
        u_num = dir.z;
        v_num = select(dir.x, -dir.x, pos);
    } else if a.z >= a.x {
        let pos = dir.z >= 0.0;
        face = select(3u, 2u, pos);
        depth = a.z;
        u_num = select(dir.x, -dir.x, pos);
        v_num = dir.y;
    } else {
        let pos = dir.x >= 0.0;
        face = select(1u, 0u, pos);
        depth = a.x;
        u_num = select(-dir.z, dir.z, pos);
        v_num = dir.y;
    }
    let inv_depth = 0.5 / max(depth, 1e-4);
    let half_px = 0.5 / f32(side);
    let uv = clamp(
        vec2<f32>(0.5 + u_num * inv_depth, 0.5 - v_num * inv_depth),
        vec2<f32>(half_px),
        vec2<f32>(1.0 - half_px),
    );
    return vec3<f32>(uv, f32(face));
}

// The direction from the centre of a picture's sphere `sphere` (its centre
// and radius) to where the ray from `origin` along `refl_dir` leaves it, so
// nearby lights land where they stand. A ray that never leaves the sphere
// ahead of it, from a surface outside the sphere, reads the picture as
// infinitely far.
fn sphere_exit(origin: vec3<f32>, refl_dir: vec3<f32>, sphere: vec4<f32>) -> vec3<f32> {
    var dir = refl_dir;
    let radius = sphere.w;
    if radius > 0.0 {
        // Ease parallax out before the ray can miss the sphere. At the
        // tangent, switching directly to the distant sample cuts a line
        // across a continuous sheet of water.
        let offset = origin - sphere.xyz;
        let oc = offset * (1.0 - smoothstep(0.55, 1.0, length(offset) / radius));
        let b = dot(oc, refl_dir);
        let disc = b * b - dot(oc, oc) + radius * radius;
        if disc > 0.0 {
            let t = -b + sqrt(disc);
            let exit = oc + refl_dir * t;
            if t > 0.0 && dot(exit, exit) > 1e-6 {
                dir = normalize(exit);
            }
        }
    }
    return dir;
}
}

@if(SSR_SURROUNDINGS) {
// The surroundings seen along `dir`: the lightly blurred copy for glossy
// surfaces, the broadly blurred one past `roughness` 0.22, and a mix of
// the two between 0.04 and 0.22.
fn surroundings_sample(dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    let at = surroundings_texel(dir, textureDimensions(surroundings_tex).y / 6u);
    let uv = at.xy;
    let v = (at.z + uv.y) / 6.0;
    if roughness <= 0.04 {
        return textureSampleLevel(surroundings_tex, linear_sampler, vec2<f32>(uv.x * 0.5, v), 0.0).rgb;
    }
    if roughness >= 0.22 {
        return textureSampleLevel(surroundings_tex, linear_sampler, vec2<f32>(0.5 + uv.x * 0.5, v), 0.0).rgb;
    }
    let sharp = textureSampleLevel(surroundings_tex, linear_sampler, vec2<f32>(uv.x * 0.5, v), 0.0).rgb;
    let broad = textureSampleLevel(surroundings_tex, linear_sampler, vec2<f32>(0.5 + uv.x * 0.5, v), 0.0).rgb;
    return mix(sharp, broad, smoothstep(0.04, 0.22, roughness));
}
}

@if(SSR_PROBES) {
// The probe `layer` seen along `dir`, as `surroundings_sample` reads the
// one picture.
fn probe_sample(layer: u32, dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    let at = surroundings_texel(dir, textureDimensions(probes_tex).y / 6u);
    let uv = at.xy;
    let v = (at.z + uv.y) / 6.0;
    let layer_i = i32(layer);
    if roughness <= 0.04 {
        return textureSampleLevel(probes_tex, linear_sampler, vec2<f32>(uv.x * 0.5, v), layer_i, 0.0).rgb;
    }
    if roughness >= 0.22 {
        return textureSampleLevel(probes_tex, linear_sampler, vec2<f32>(0.5 + uv.x * 0.5, v), layer_i, 0.0).rgb;
    }
    let sharp = textureSampleLevel(probes_tex, linear_sampler, vec2<f32>(uv.x * 0.5, v), layer_i, 0.0).rgb;
    let broad = textureSampleLevel(probes_tex, linear_sampler, vec2<f32>(0.5 + uv.x * 0.5, v), layer_i, 0.0).rgb;
    return mix(sharp, broad, smoothstep(0.04, 0.22, roughness));
}

// What the surroundings give a reflection from `origin` along `refl_dir`:
// rgb their colour, a their strength. A point takes the two probes whose
// spheres of influence reach it most, by their weights. Where they reach
// with less than a whole weight, the area's one picture fills the rest, or
// without one the two are made whole. Where no sphere reaches, the probe
// whose sphere is nearest gives it all.
fn probes_reflection(origin: vec3<f32>, refl_dir: vec3<f32>, roughness: f32) -> vec4<f32> {
    let count = min(probe_list.head.x, MOST_PROBES);
    var best = vec2<f32>(0.0);
    var best_i = vec2<u32>(0u);
    var nearest = 1e30;
    var nearest_i = 0u;
    for (var i = 0u; i < count; i++) {
        let place = probe_list.probes[min(i * 2u, 31u)];
        let reach = probe_list.probes[min(i * 2u + 1u, 31u)];
        let d = distance(origin, place.xyz);
        let past = d - reach.x - reach.y;
        if past < nearest {
            nearest = past;
            nearest_i = i;
        }
        let w = clamp((reach.x + reach.y - d) / max(reach.y, 0.01), 0.0, 1.0);
        if w > best.x {
            best = vec2<f32>(w, best.x);
            best_i = vec2<u32>(i, best_i.x);
        } else if w > best.y {
            best.y = w;
            best_i.y = i;
        }
    }
    var colour = vec3<f32>(0.0);
    var strength = 0.0;
    var total = best.x + best.y;
    if total <= 1e-4 {
@if(SSR_SURROUNDINGS) {
        let dir = sphere_exit(origin, refl_dir, ssr.surroundings_sphere);
        return vec4<f32>(surroundings_sample(dir, roughness), ssr.surroundings.x);
} @else {
        best = vec2<f32>(1.0, 0.0);
        best_i = vec2<u32>(nearest_i, 0u);
        total = 1.0;
}
    }
    for (var k = 0u; k < 2u; k++) {
        let w = best[k];
        if w <= 1e-4 {
            continue;
        }
        let i = best_i[k];
        let place = probe_list.probes[min(i * 2u, 31u)];
        let reach = probe_list.probes[min(i * 2u + 1u, 31u)];
        let dir = sphere_exit(origin, refl_dir, place);
        colour += probe_sample(i, dir, roughness) * (w * reach.z * ssr.area.y);
        strength += w * reach.z;
    }
@if(SSR_SURROUNDINGS) {
    if total < 1.0 {
        let rest = 1.0 - total;
        let dir = sphere_exit(origin, refl_dir, ssr.surroundings_sphere);
        colour += surroundings_sample(dir, roughness) * (rest * ssr.surroundings.x);
        strength += rest * ssr.surroundings.x;
    } else {
        colour /= total;
        strength /= total;
    }
} @else {
    colour /= total;
    strength /= total;
}
    // The colour is given at a strength of 1, and the strength apart.
    return vec4<f32>(colour / max(strength, 1e-4), strength);
}
}

@if(SSR_SURROUNDINGS || SSR_PROBES) {
// How much of the surroundings a surface reflects, from its Fresnel
// reflectance `f0`, roughness and view angle (Karis's fit of the split-sum
// lookup, "Physically Based Shading on Mobile"). A rough surface seen at a
// grazing angle reflects far less than Schlick's term says.
fn surroundings_brdf(f0: f32, roughness: f32, ndotv: f32) -> f32 {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * ndotv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

// A reflection that found nothing on screen takes the area's surroundings,
// weighted as a screen hit would be, times their share. The ray from
// `origin` is read where it leaves the sphere around the point the picture
// was shot from, so nearby lights land where they stand. With probes, the
// probes near `origin` give the picture and its share (`probes_reflection`).
fn surroundings_reflection(src: vec4<f32>, origin: vec3<f32>, refl_dir: vec3<f32>, base_weight: f32, weight_cap: f32, atten_base: f32, roughness: f32, half_mode: bool, roofed: f32) -> vec4<f32> {
    // Below the horizon the surroundings are the ground, which is on screen
    // or seen from the wrong place in the picture: a surface facing down
    // would mirror the lit floor in stripes.
    let above = smoothstep(-0.05, 0.15, refl_dir.y);
@if(SSR_PROBES) {
    let seen = probes_reflection(origin, refl_dir, roughness);
    let weight = clamp(base_weight * seen.a * above, 0.0, weight_cap);
    if weight <= 1e-4 {
        return ssr_miss(src, half_mode);
    }
    let refl = sanitize_hdr(pool_light(seen.rgb, roofed) * weight);
} @else {
    let weight = clamp(base_weight * ssr.surroundings.x * above, 0.0, weight_cap);
    if weight <= 1e-4 {
        return ssr_miss(src, half_mode);
    }
    let dir = sphere_exit(origin, refl_dir, ssr.surroundings_sphere);
    let refl = sanitize_hdr(pool_light(surroundings_sample(dir, roughness), roofed) * weight);
}
    if half_mode {
        let debug_isolated = ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u;
        return vec4<f32>(refl, select(clamp(weight * atten_base, 0.0, 1.0), 1.0, debug_isolated));
    }
    if ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u {
        return vec4<f32>(refl, 1.0);
    }
    return vec4<f32>(sanitize_hdr(src.rgb * (1.0 - weight * atten_base) + refl), 1.0);
}
}

fn ssr_miss(src: vec4<f32>, half_mode: bool) -> vec4<f32> {
    if half_mode {
        return vec4<f32>(0.0, 0.0, 0.0, select(0.0, 1.0, ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u));
    }
    if ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
}

// With `half_mode` the reflection is given apart from the frame: its colour,
// and in alpha how much of the frame's own light it takes away. `coarse`
// marches fewer steps and less far.
fn trace_ssr(pixel_u: vec2<u32>, pixel_f: vec2<f32>, half_mode: bool, coarse: bool) -> vec4<f32> {
    let tex_size_i = vec2<i32>(textureDimensions(scene_tex));
    let pixel_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), tex_size_i - vec2<i32>(1));
    let src = textureLoad(scene_tex, pixel_i, 0i);
    if any(pixel_u < ssr.bounds.xy) || any(pixel_u >= ssr.bounds.zw) {
        if half_mode {
            return vec4<f32>(0.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    if src.a < 2.5 {
        if half_mode {
            return vec4<f32>(0.0);
        }
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    let depth_size_i = vec2<i32>(textureDimensions(depth_tex));
    let depth_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), depth_size_i - vec2<i32>(1));
    let depth_val = textureLoad(depth_tex, depth_i, 0i);
    if depth_val <= 1e-6 {
        if half_mode {
            return vec4<f32>(0.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    let packed = u32(max(round(src.a - 2.0), 0.0));
    // In an area with rain, a puddle's roughness bin comes tagged
    // (`odyssey.wesl`'s `PUDDLE_TAG`): bins 11 to 15 are a puddle's 1 to 5.
    @if(RAIN_RINGS) let tagged_r = (packed >> 4u) & 15u;
    @if(RAIN_RINGS) let puddle_tag = tagged_r >= 11u;
    @if(RAIN_RINGS) let r_bin = select(tagged_r, tagged_r - 10u, puddle_tag);
    @else let r_bin = (packed >> 4u) & 15u;
    let s_bin = min(packed & 15u, 15u);
    // How much sky the baked light says the surface sees (`odyssey.wesl`'s
    // `sky_bin`): 0 where it is not known.
    let sky_level = min(packed >> 8u, 6u);
    // `KJK_SSR_DEBUG=2` paints the code each surface wrote: its roughness
    // bin in red, its strength bin in green and its sky level in blue.
    if ssr.frame_debug.y == 2u {
        return vec4<f32>(f32(r_bin) / 15.0, f32(s_bin) / 15.0, f32(sky_level) / 6.0, 1.0);
    }
    if s_bin == 0u {
        return ssr_miss(src, half_mode);
    }
    let roughness = (f32(r_bin) / 15.0) * 0.52;
    let refl_str = f32(s_bin) / 15.0;

    let vp_origin = vec2<f32>(ssr.bounds.xy);
    let vp_size = max(vec2<f32>(ssr.bounds.zw - ssr.bounds.xy), vec2<f32>(1.0));
    let frame_uv = (pixel_f - vp_origin) / vp_size;
    let world_pos = world_from_screen(frame_uv, depth_val);

    // A surface that is not water reads the normal the main pass shaded
    // it with, and the prepass only where none was written. Water is told
    // apart by its tag and its prepass normal.
    let maybe_water = r_bin == 0u && s_bin == 15u;
    let live_water = maybe_water && ssr.surroundings.y > 0.5;
    var shaded = vec2<f32>(4.0);
    if !maybe_water || live_water {
        shaded = textureLoad(detail_normal_tex, pixel_i, 0i).rg;
    }
    var surf_n = vec3<f32>(0.0, 1.0, 0.0);
    var is_water_ssr = false;
    if detail_normal_written(shaded) {
        surf_n = decode_detail_normal(shaded);
        // The water system's sea wrote the normal of its live waves.
        is_water_ssr = live_water && surf_n.y > 0.5;
    } else {
        let norm_size_i = vec2<i32>(textureDimensions(normal_tex));
        let norm_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), norm_size_i - vec2<i32>(1));
        let raw_n = textureLoad(normal_tex, norm_i, 0i).rgb * 2.0 - vec3<f32>(1.0);
        if dot(raw_n, raw_n) <= 1e-6 {
            if half_mode {
                return vec4<f32>(0.0);
            }
            return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
        }
        surf_n = normalize(raw_n);
        is_water_ssr = maybe_water && surf_n.y > 0.85;
        if maybe_water && !is_water_ssr {
            surf_n = detail_normal(pixel_i, surf_n);
        }
    }
    let view_vec = view.world_position - world_pos;
    let cam_dist = length(view_vec);
    let view_dir = view_vec / max(cam_dist, 1e-4);
    if is_water_ssr && !live_water {
        if cam_dist > 145.0 {
            if half_mode {
                return vec4<f32>(0.0);
            }
            if ssr.frame_debug.y != 0u {
                return vec4<f32>(0.0, 0.0, 0.0, 1.0);
            }
            return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
        }
        let dw = sample_ssr_water_slope(world_pos.xz, ssr.wave_time.x, cam_dist);
        let rip_n = vec3<f32>(surf_n.x - dw.x, surf_n.y, surf_n.z - dw.y);
        surf_n = select(surf_n, normalize(rip_n), dot(rip_n, rip_n) > 1e-8);
    }
@if(RAIN_RINGS) {
    // A rain puddle (tagged by `odyssey.wesl`) has its rings in its normal
    // already. The rain's broad unrest also bends its
    // reflection, so it never holds a still mirror at any distance. In a
    // view that blends its frames, a fine scatter of many small drops, new
    // every frame, also blurs it.
    let puddle = select(0.0, smoothstep(2.0, 6.0, f32(s_bin)), puddle_tag && !is_water_ssr && surf_n.y > 0.85);
    if puddle > 0.0 && ssr.wave_time.w > 0.0 {
        var rip = rain_ripples::unrest(world_pos.xz, ssr.wave_time.x, ssr.wave_time.w);
        if ssr.wave_time.z > 0.5 {
            rip += rain_ripples::scatter(world_pos.xz, ssr.frame_debug.x, ssr.wave_time.w);
        }
        rip *= puddle;
        surf_n = normalize(surf_n + vec3<f32>(rip.x, 0.0, rip.y));
    }
}
    // A puddle (`ssr.pools`) is a level floor that asks for a mirror
    // sharper than a roughness of about 0.09, or a full sheet on a slope.
    // One that the
    // main pass finds open to the sky (`sky_level`: the rain map's
    // openness straight above, or else the bake's share of the sun) turns
    // its ray up toward the zenith, so it mirrors the sky over it rather than
    // a bank or a cliff in front of it, as a puddle seen from higher up
    // would. One under a roof keeps its ray, and mirrors what is around it,
    // brighter or with a sheen as `pool_light` makes it.
    var pool_open = -1.0;
    if ssr.pools.x > 0.0 || ssr.pools.y != 1.0 || ssr.pools.z > 0.0 {
        // Carry the local reflection through the rougher wet film at
        // the waterline in areas using water's Fresnel response.
        let film = ssr.area.x > 0.0 && r_bin <= 6u && s_bin >= 6u;
        let pooled = r_bin <= 2u || (r_bin <= 4u && s_bin > 9u) || film;
        if !is_water_ssr && pooled && s_bin < 15u && surf_n.y > 0.85 && sky_level > 0u {
            pool_open = f32(sky_level - 1u) / 5.0;
        }
    }
@if(SSR_SOFT) {
    var satin = !is_water_ssr && pool_open < 0.0 && r_bin >= SATIN_BIN && ssr.frame_debug.y <= 1u;
    @if(RAIN_RINGS) { satin = satin && !puddle_tag; }
}
    // A glossy but not mirror-smooth surface reflects a cone, not a line.
    // In a view that blends its frames, a new random tilt of its normal
    // every frame, as wide as its roughness makes the microfacets, averages
    // into a blur as wide as that cone. A view that does not blend its
    // frames would show the tilts as noise, so it keeps a sharp reflection.
    // The tilt is a point of a disk in the surface's tangent plane, so the
    // blur is round whichever way the surface faces. A tilt that would
    // send the ray into the surface is turned the other way. The Fresnel
    // term and the ray's start keep the untilted normal `base_n`.
    let base_n = surf_n;
    var refl_dir = reflect(-view_dir, surf_n);
    if !is_water_ssr && ssr.wave_time.z > 0.5 && roughness > 0.001 {
        let alpha = roughness * roughness;
        var h = pixel_u.x * 1973u + pixel_u.y * 9277u + ssr.frame_debug.x * 26699u;
        h = (h ^ (h >> 15u)) * 2246822519u;
        h = (h ^ (h >> 13u)) * 3266489917u;
        h = h ^ (h >> 16u);
        var radius = sqrt(f32(h & 65535u) / 65535.0);
        var angle = f32(h >> 16u) / 65536.0 * 6.2831853;
@if(SSR_SOFT) {
        // Each satin pixel walks through its own shifted copy of the R2
        // sequence, whose points cover the disk evenly after a few frames.
        if satin {
            var g = pixel_u.x * 1973u + pixel_u.y * 9277u;
            g = (g ^ (g >> 15u)) * 2246822519u;
            g = (g ^ (g >> 13u)) * 3266489917u;
            g = g ^ (g >> 16u);
            let u = (g & 0xffff0000u) + ssr.frame_debug.x * 3242174889u;
            let v = (g << 16u) + ssr.frame_debug.x * 2447445414u;
            radius = sqrt(f32(u >> 8u) / 16777216.0);
            angle = f32(v >> 8u) / 16777216.0 * 6.2831853;
        }
}
        let up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(base_n.y) < 0.99);
        let tangent = normalize(cross(up, base_n));
        let bitangent = cross(base_n, tangent);
        let tilt = (tangent * cos(angle) + bitangent * sin(angle)) * (radius * alpha * 1.6);
        var tilted = reflect(-view_dir, normalize(base_n + tilt));
        if dot(tilted, base_n) <= 0.02 {
            tilted = reflect(-view_dir, normalize(base_n - tilt));
        }
        if dot(tilted, base_n) > 0.02 {
            refl_dir = tilted;
        }
    }
    if pool_open >= 0.0 && ssr.pools.x > 0.0 {
        let lift = ssr.pools.x * smoothstep(0.55, 0.95, pool_open);
        refl_dir = normalize(mix(refl_dir, vec3<f32>(0.0, 1.0, 0.0), lift));
    }
    let roofed = select(0.0, 1.0 - smoothstep(0.45, 0.8, pool_open), pool_open >= 0.0);
    // A local capture already includes the canopy. Retain its reflected
    // light under cover even when the bake sees no direct sky.
    var local_cover = 0.0;
@if(SSR_PROBES) {
    local_cover = 0.60 * roofed * clamp(ssr.area.x, 0.0, 1.0);
}
    if is_water_ssr {
        refl_dir.y = max(refl_dir.y, 0.012);
        refl_dir = select(vec3<f32>(0.0, 1.0, 0.0), normalize(refl_dir), dot(refl_dir, refl_dir) > 1e-8);
    }

    let cam_fade = select(1.0, 1.0 - smoothstep(85.0, 145.0, cam_dist), is_water_ssr);
    let rough_fade = 1.0 - smoothstep(0.06, 0.58, roughness);
    let ndotv = max(dot(base_n, view_dir), 0.0);
    let f0 = surface_f0(refl_str, is_water_ssr);
    let fresnel = f0 + (1.0 - f0) * pow(max(1.0 - ndotv, 0.0), select(5.0, 4.0, is_water_ssr));
    let str_scale = clamp(select(ssr.wave_time.y, 1.0, ssr.wave_time.y <= 0.0), 0.0, 2.0);
    let max_weight = fresnel * refl_str * rough_fade * cam_fade * str_scale;
    // Water reflects 2% from straight above, so under `water_fresnel` a
    // faint reflection is still drawn: a puddle's must not be dropped.
    let least_weight = mix(0.010, 0.002, clamp(ssr.area.x, 0.0, 1.0));
    let weight_fade = select(smoothstep(least_weight, least_weight * 2.5, max_weight), 1.0, is_water_ssr);
    if !is_water_ssr && max_weight < least_weight {
        return ssr_miss(src, half_mode);
    }
@if(SSR_SOFT) {
    if satin {
        soft_bin = r_bin;
        soft_weight = max_weight;
    }
}

    // Reject reflections pointing predominantly back into the camera off grazing walls cleanly,
    // while keeping grazing floor/wall reflections sharp.
    let origin = select(
        world_pos + base_n * (0.025 + cam_dist * 0.002),
        world_pos + vec3<f32>(0.0, 0.12 + cam_dist * 0.004, 0.0),
        is_water_ssr,
    );
    // Live water takes no hit from the screen where rays can be traced:
    // its waves send rays under slabs and walkways, which the screen only
    // holds from above. The traced ray below finds the faces the water sees.
    var rays_for_water = false;
@if(RAY_QUERIES) {
    rays_for_water = is_water_ssr && ssr.surroundings.y > 0.5 && ssr.frame_debug.z != 0u;
}
    let max_steps = select(select(64u, 40u, coarse), select(72u, 48u, coarse), is_water_ssr);
    let max_dist = select(select(18.0, 12.0, coarse), 140.0, is_water_ssr);
    let space = MarchView(
        view.clip_from_world,
        vec4<f32>(
            view.clip_from_view[3][2],
            view.clip_from_view[2][2],
            select(0.0, 1.0, view.clip_from_view[3][3] < 0.5),
            select(1e-6, 1e-4, is_water_ssr),
        ),
        vec4<f32>(vp_origin, vp_size),
    );
    // A surface is taken to be this thick behind its front: a ray that
    // passes behind something by more comes out on its far side.
    let thickness = MarchThickness(
        select(0.18, 0.32, is_water_ssr),
        select(0.02, 0.03, is_water_ssr),
        select(1.35, 4.0, is_water_ssr),
    );
    let marched = march(
        depth_tex,
        hiz_tex,
        space,
        origin,
        refl_dir,
        max_dist,
        select(0.0, 0.8, is_water_ssr),
        thickness,
        max_steps,
    );
    let found = marched.kind == MARCH_HIT && !rays_for_water;
    // `KJK_SSR_DEBUG=3` paints where each reflection comes from: red from
    // the screen, green from a traced ray that met a surface, cyan from one
    // that met nothing and shows the bake's sky, blue from the pictures of the
    // surroundings (brighter by their weight), black where none is drawn.
    if ssr.frame_debug.y == 3u && found {
        return vec4<f32>(1.0, 0.0, 0.0, 1.0);
    }
    let hit_uv = marched.uv;
    let hi_t = marched.t;
@if(SSR_SOFT) {
    if found {
        soft_reach = hi_t;
    }
}
@if(SSR_SURROUNDINGS || SSR_PROBES) {
    // The ray passed behind something drawn in front of it, so it cannot
    // see the area's one picture of its surroundings, which shows the sky
    // past the walls. Probes are shot close by and already show what the
    // ray passed behind. With them, such a ray reflects the probes as a miss
    // does. Dropping it instead cut a dark patch into a puddle wherever its
    // rays passed behind a wall or a plant, whose outline moved with the
    // rain's ripples.
    var blocked = marched.passed || marched.kind != MARCH_MISS;
@if(SSR_PROBES) {
    blocked = false;
}
}

    if !found {
@if(RAY_QUERIES) {
        if ssr.frame_debug.z != 0u {
            let traced = rt_reflection_fallback(
                origin,
                refl_dir,
                roughness,
                refl_str,
                base_n,
                view_dir,
                src.rgb,
                is_water_ssr,
                cam_dist,
                half_mode,
                roofed,
            );
            if traced.found {
                if ssr.frame_debug.y == 3u {
                    return select(vec4<f32>(0.0, 1.0, 0.0, 1.0), vec4<f32>(0.0, 1.0, 1.0, 1.0), traced.sky);
                }
                return traced.colour;
            }
        }
}
@if(SSR_SURROUNDINGS || SSR_PROBES) {
        if !blocked {
            // Specular occlusion: a surface the bake found under a roof does
            // not mirror the sky of the pictures in its steep reflections,
            // which meet the roof. Where rays were traced, a ray that found
            // nothing has seen the sky, so it keeps it.
            var sky_vis = 1.0;
            var traced = false;
@if(RAY_QUERIES) {
            traced = ssr.frame_debug.z != 0u && (is_water_ssr || roughness <= 0.36);
}
            if ssr.surroundings.w > 0.0 && sky_level > 0u && !traced {
                let seen = f32(sky_level - 1u) / 5.0;
                let steep = smoothstep(0.1, 0.55, refl_dir.y);
                sky_vis = mix(1.0, max(seen, local_cover), clamp(ssr.surroundings.w, 0.0, 1.0) * steep);
            }
            let surroundings_weight = select(
                surroundings_brdf(f0, roughness, ndotv) * refl_str * cam_fade * str_scale,
                max_weight,
                is_water_ssr,
            ) * sky_vis;
@if(SSR_SOFT) {
            soft_reach = 600.0;
}
            if ssr.frame_debug.y == 3u {
                return vec4<f32>(0.0, 0.0, clamp(0.25 + surroundings_weight * 3.0, 0.0, 1.0), 1.0);
            }
            return surroundings_reflection(
                src,
                origin,
                refl_dir,
                surroundings_weight * weight_fade,
                select(0.78, 0.82, is_water_ssr) * max(str_scale, 1.0),
                select(0.42, 0.65, is_water_ssr),
                roughness,
                half_mode,
                roofed,
            );
        }
}
        return ssr_miss(src, half_mode);
    }

    // Read scene radiance at hit point (clamped inside main_pass_viewport).
    let whole_size = max(vec2<f32>(tex_size_i), vec2<f32>(1.0));
    let sample_texel = clamp(vp_origin + hit_uv * vp_size, vp_origin + 0.5, vp_origin + vp_size - 0.5);
    let norm_size_i = vec2<i32>(textureDimensions(normal_tex));
    let hit_i = clamp(vec2<i32>(sample_texel), vec2<i32>(0), norm_size_i - vec2<i32>(1));
    if is_water_ssr && abs(textureLoad(scene_tex, hit_i, 0i).a - 17.0) < 0.6 {
        if half_mode {
            return vec4<f32>(0.0, 0.0, 0.0, select(0.0, 1.0, ssr.frame_debug.y != 0u));
        }
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    // Under `water_fresnel`, wet ground that is not live water mirrors
    // nothing brighter than white: a glossy film's blurred rays that now
    // and then meet a glare orb or a lamp's flare would leave white specks.
    let any_max = mix(4.0, 1.4, smoothstep(0.05, 0.52, roughness));
    let max_refl = select(any_max, min(any_max, 1.0), !is_water_ssr && ssr.area.x > 0.0);
    let hit_col = pool_light(sanitize_hdr(min(
        textureSampleLevel(scene_tex, linear_sampler, sample_texel / whole_size, 0.0).rgb,
        vec3<f32>(max_refl),
    )), roofed);

    // Reject hits whose surface faces away from our incoming reflection vector slightly.
    let hit_raw_n = textureLoad(normal_tex, hit_i, 0i).rgb * 2.0 - vec3<f32>(1.0);
    var back_fade = 1.0;
    if dot(hit_raw_n, hit_raw_n) > 1e-6 {
        let hit_n = normalize(hit_raw_n);
        back_fade = smoothstep(-0.25, 0.25, -dot(hit_n, refl_dir));
    }

    let edge_u = smoothstep(0.0, 0.10, min(hit_uv.x, 1.0 - hit_uv.x));
    let edge_v = smoothstep(0.0, 0.12, min(hit_uv.y, 1.0 - hit_uv.y));
    let dist_fade = 1.0 - smoothstep(max_dist * 0.55, max_dist, hi_t);
    let max_w = select(0.78, 0.82, is_water_ssr);
    let confidence = edge_u * edge_v * dist_fade * back_fade;
    let cap = max_w * max(str_scale, 1.0);
    var screen_share = confidence;
@if(SSR_PROBES) {
    // For pools we blend two complete reflections below.
    let use_probe = pool_open >= 0.0 && confidence < 0.999;
    screen_share = select(confidence, 1.0, use_probe);
}
    let weight = clamp(max_weight * screen_share * weight_fade, 0.0, cap);
    let refl = sanitize_hdr(hit_col * weight);
    let atten_base = select(0.42, 0.65, is_water_ssr);
    var result = vec4<f32>(sanitize_hdr(src.rgb * (1.0 - weight * atten_base) + refl), 1.0);
    if half_mode {
        result = vec4<f32>(refl, clamp(weight * atten_base, 0.0, 1.0));
    } else if ssr.frame_debug.y != 0u {
        result = vec4<f32>(refl, 1.0);
    }
@if(SSR_PROBES) {
    // When the hit fades near the screen edge, a pool still reflects
    // the surroundings. Use the same probe and sky occlusion as a miss.
    if use_probe {
        let steep = smoothstep(0.1, 0.55, refl_dir.y);
        let visible = mix(1.0, max(pool_open, local_cover), clamp(ssr.surroundings.w, 0.0, 1.0) * steep);
        let probe_weight = surroundings_brdf(f0, roughness, ndotv) * refl_str * str_scale * visible * weight_fade;
        let probe = surroundings_reflection(
            src, origin, refl_dir, probe_weight, cap, atten_base, roughness, half_mode, roofed,
        );
        result = mix(probe, result, confidence);
    }
}
    return result;
}

@if(SSR_HALF_TRACE) {
@fragment
fn trace_half(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let max_px = max(ssr.bounds.zw, ssr.bounds.xy + vec2<u32>(1u)) - vec2<u32>(1u);
@if(SS_OPT) {
    let vp_origin = vec2<f32>(ssr.bounds.xy);
    let vp_size = max(vec2<f32>(ssr.bounds.zw - ssr.bounds.xy), vec2<f32>(1.0));
    let frame_uv = clamp(in.uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let full_px = clamp(vec2<u32>(vp_origin + frame_uv * vp_size), ssr.bounds.xy, max_px);
} @else {
    let half_u = vec2<u32>(in.position.xy);
    let full_px = clamp(ssr.bounds.xy + half_u * 2u, ssr.bounds.xy, max_px);
}
    let pixel_f = vec2<f32>(full_px) + vec2<f32>(0.5);
    return trace_ssr(full_px, pixel_f, true, true);
}
} @elif(SSR_SOFT) {
struct SoftTrace {
    // As `trace_ssr` gives it apart from the frame. A satin surface's is
    // divided by its weight, so that its neighbours can share it.
    @location(0) light: vec4<f32>,
    // x: the ray's length `t` as t / (t + 4), 0 when it found nothing.
    // y: the root of half the weight. z: the roughness bin over 15, 0 for
    // a surface that is drawn as traced.
    @location(1) facts: vec4<f32>,
}

@fragment
fn trace_soft(in: FullscreenVertexOutput) -> SoftTrace {
    let pixel_u = ssr.bounds.xy + vec2<u32>(in.position.xy);
    let light = trace_ssr(pixel_u, vec2<f32>(pixel_u) + 0.5, true, false);
    if soft_bin == 0u {
        return SoftTrace(light, vec4<f32>(0.0));
    }
    // Rounded as the target stores it, so that `ssr_soft.wesl` multiplies
    // by exactly what is divided here.
    let root = max(round(sqrt(clamp(soft_weight * 0.5, 0.0, 1.0)) * 1023.0), 1.0) / 1023.0;
    let weight = 2.0 * root * root;
    let reach = soft_reach / (soft_reach + 4.0);
    return SoftTrace(light / weight, vec4<f32>(reach, root, f32(soft_bin) / 15.0, 0.0));
}
} @else {
@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel_u = vec2<u32>(in.position.xy);
    return trace_ssr(pixel_u, in.position.xy, false, false);
}
}
}
