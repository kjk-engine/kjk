// Screen-Space Reflections pass (`ssr.rs`), running in linear HDR after
// `main_opaque_pass_3d` and restoring `ViewTarget.a = 1.0`.
//
// Opaque smooth/metallic/env-mapped surfaces encode `(r_bin << 4 | s_bin) + 2.0`
// into `ViewTarget.a` in `odyssey.wesl`, so matte stone, sand, and skin take zero
// SSR cost and get zero unwanted shine.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_render::view::View;
import kjk::rain_ripples;

@if(RAY_QUERIES) enable wgpu_ray_query;

struct SsrParams {
    // [vp_min_x, vp_min_y, vp_max_x, vp_max_y] in pixels.
    bounds: vec4<u32>,
    // x: frame_count, y: debug_mode (1 = isolated SSR contribution), zw: unused.
    frame_debug: vec4<u32>,
    // x: elapsed_secs for ocean SSR wave ripples, y: SSR strength, z: the
    // area surroundings' share of a missed reflection (0 without them), w: how
    // much rain falls (`rain::RainIntensity`), which rings the puddles.
    wave_time: vec4<f32>,
    // xyz: where the surroundings were shot, w: the radius of the sphere a
    // missed reflection is projected onto (0 for infinitely far).
    env_sphere: vec4<f32>,
}

fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
}

@if(SSR_HALF_COMPOSITE) {
@group(0) @binding(0) var scene_tex: texture_2d<f32>;
@group(0) @binding(1) var half_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@group(0) @binding(3) var normal_tex: texture_2d<f32>;
@group(0) @binding(4) var<uniform> view: View;
@group(0) @binding(5) var<uniform> ssr: SsrParams;

@fragment
fn composite_half(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel_u = vec2<u32>(in.position.xy);
    let tex_size_i = vec2<i32>(textureDimensions(scene_tex));
    let pixel_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), tex_size_i - vec2<i32>(1));
    let src = textureLoad(scene_tex, pixel_i, 0i);
    if any(pixel_u < ssr.bounds.xy) || any(pixel_u >= ssr.bounds.zw) {
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    if src.a < 2.5 {
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }

    let vp_origin = vec2<f32>(ssr.bounds.xy);
    let vp_size = max(vec2<f32>(ssr.bounds.zw - ssr.bounds.xy), vec2<f32>(1.0));
    let bounds_min_i = vec2<i32>(ssr.bounds.xy);
    let bounds_max_i = max(vec2<i32>(ssr.bounds.zw) - vec2<i32>(1), bounds_min_i);
    let half_dims = max(vec2<f32>(textureDimensions(half_tex)), vec2<f32>(1.0));
    let half_max = max(vec2<i32>(textureDimensions(half_tex)) - vec2<i32>(1), vec2<i32>(0));
@if(SS_OPT) {
    let h_coord = max(((in.position.xy - vp_origin) / vp_size) * half_dims - vec2<f32>(0.5), vec2<f32>(0.0));
    let h0 = vec2<i32>(floor(h_coord));
    let f = h_coord - vec2<f32>(h0);

    let c00 = clamp(h0, vec2<i32>(0), half_max);
    let c10 = clamp(h0 + vec2<i32>(1, 0), vec2<i32>(0), half_max);
    let c01 = clamp(h0 + vec2<i32>(0, 1), vec2<i32>(0), half_max);
    let c11 = clamp(h0 + vec2<i32>(1, 1), vec2<i32>(0), half_max);

    let s00 = textureLoad(half_tex, c00, 0i);
    let s10 = textureLoad(half_tex, c10, 0i);
    let s01 = textureLoad(half_tex, c01, 0i);
    let s11 = textureLoad(half_tex, c11, 0i);

    // Fast miss exit: when all 4 half-res taps missed or are invalid, skip all
    // 5 full-res depth loads, 5 normal loads, 5 normalizations, and 4 exp2 calls.
    let max_a = max(max(s00.a, s10.a), max(s01.a, s11.a));
    let sum_rgb = max(s00.rgb, vec3<f32>(0.0)) + max(s10.rgb, vec3<f32>(0.0))
        + max(s01.rgb, vec3<f32>(0.0)) + max(s11.rgb, vec3<f32>(0.0));
    if max_a <= 1e-5 && max(sum_rgb.r, max(sum_rgb.g, sum_rgb.b)) <= 1e-5 {
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }

    // Smooth-region fast path: when all 4 taps are valid and closely agree,
    // bilinear interpolation avoids full-res depth/normal bilateral fetches.
    if s00.a >= 0.0 && s10.a >= 0.0 && s01.a >= 0.0 && s11.a >= 0.0 {
        let min_rgb = min(min(s00.rgb, s10.rgb), min(s01.rgb, s11.rgb));
        let max_rgb = max(max(s00.rgb, s10.rgb), max(s01.rgb, s11.rgb));
        let diff_rgb = max_rgb - min_rgb;
        let min_a = min(min(s00.a, s10.a), min(s01.a, s11.a));
        if max(diff_rgb.r, max(diff_rgb.g, diff_rgb.b)) < 0.002 && (max_a - min_a) < 0.002 {
            let top = mix(s00, s10, f.x);
            let bot = mix(s01, s11, f.x);
            let blended = mix(top, bot, f.y);
            if ssr.frame_debug.y != 0u {
                return vec4<f32>(sanitize_hdr(blended.rgb), 1.0);
            }
            let out_col = src.rgb * (1.0 - clamp(blended.a, 0.0, 1.0)) + blended.rgb;
            return vec4<f32>(sanitize_hdr(out_col), 1.0);
        }
    }

    let depth_size_i = vec2<i32>(textureDimensions(depth_tex));
    let depth_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), depth_size_i - vec2<i32>(1));
    let d = textureLoad(depth_tex, depth_i, 0i);
    if d <= 1e-6 {
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    let pixel_dist = view_distance(d);
    let norm_size_i = vec2<i32>(textureDimensions(normal_tex));
    let norm_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), norm_size_i - vec2<i32>(1));
    let raw_n = textureLoad(normal_tex, norm_i, 0i).rgb * 2.0 - vec3<f32>(1.0);
    let has_n = dot(raw_n, raw_n) > 1e-6;
    let center_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw_n), has_n);

    let inv_depth_sigma = 1.0 / max(pixel_dist * 0.12, 0.20);
    let samples = array<vec4<f32>, 4>(s00, s10, s01, s11);
    let coords = array<vec2<i32>, 4>(c00, c10, c01, c11);
    let bweights = array<f32, 4>(
        (1.0 - f.x) * (1.0 - f.y),
        f.x * (1.0 - f.y),
        (1.0 - f.x) * f.y,
        f.x * f.y,
    );
    var acc_refl = vec3<f32>(0.0);
    var acc_atten = 0.0;
    var w_sum = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let s = samples[k];
        if s.a < -0.5 {
            continue;
        }
        let hc = coords[k];
        let full_tap = clamp(
            vec2<i32>(vp_origin + ((vec2<f32>(hc) + vec2<f32>(0.5)) / half_dims) * vp_size),
            bounds_min_i,
            bounds_max_i,
        );
        let tap_d = textureLoad(depth_tex, clamp(full_tap, vec2<i32>(0), depth_size_i - vec2<i32>(1)), 0i);
        if tap_d <= 1e-6 {
            continue;
        }
        let tap_dist = view_distance(tap_d);
        let dw = exp2(-abs(pixel_dist - tap_dist) * (inv_depth_sigma * 1.44269504));

        let tap_raw_n = textureLoad(normal_tex, clamp(full_tap, vec2<i32>(0), norm_size_i - vec2<i32>(1)), 0i).rgb * 2.0 - vec3<f32>(1.0);
        var nw = 1.0;
        if has_n && dot(tap_raw_n, tap_raw_n) > 1e-6 {
            let tap_n = normalize(tap_raw_n);
            let ndot = max(dot(center_n, tap_n), 0.0);
            let ndot2 = ndot * ndot;
            let ndot4 = ndot2 * ndot2;
            nw = ndot4 * ndot4;
        }
        let w = bweights[k] * dw * max(nw, 0.01);
        acc_refl = acc_refl + s.rgb * w;
        acc_atten = acc_atten + max(s.a, 0.0) * w;
        w_sum = w_sum + w;
    }
} @else {
    let depth_size_i = vec2<i32>(textureDimensions(depth_tex));
    let depth_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), depth_size_i - vec2<i32>(1));
    let d = textureLoad(depth_tex, depth_i, 0i);
    if d <= 1e-6 {
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    let pixel_dist = view_distance(d);
    let norm_size_i = vec2<i32>(textureDimensions(normal_tex));
    let norm_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), norm_size_i - vec2<i32>(1));
    let raw_n = textureLoad(normal_tex, norm_i, 0i).rgb * 2.0 - vec3<f32>(1.0);
    let has_n = dot(raw_n, raw_n) > 1e-6;
    let center_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw_n), has_n);

    let h_coord = max((in.position.xy - vp_origin - vec2<f32>(0.5)) * 0.5, vec2<f32>(0.0));
    let h0 = vec2<i32>(floor(h_coord));
    let f = fract(h_coord);

    let inv_depth_sigma = 1.0 / max(pixel_dist * 0.12, 0.20);
    var acc_refl = vec3<f32>(0.0);
    var acc_atten = 0.0;
    var w_sum = 0.0;
    for (var dy = 0i; dy <= 1i; dy++) {
        for (var dx = 0i; dx <= 1i; dx++) {
            let hc = clamp(h0 + vec2<i32>(dx, dy), vec2<i32>(0), half_max);
            let s = textureLoad(half_tex, hc, 0i);
            if s.a < -0.5 {
                continue;
            }
            let full_tap = clamp(bounds_min_i + hc * 2i, bounds_min_i, bounds_max_i);
            let tap_d = textureLoad(depth_tex, clamp(full_tap, vec2<i32>(0), depth_size_i - vec2<i32>(1)), 0i);
            if tap_d <= 1e-6 {
                continue;
            }
            let tap_dist = view_distance(tap_d);
            let dw = exp2(-abs(pixel_dist - tap_dist) * (inv_depth_sigma * 1.44269504));

            let tap_raw_n = textureLoad(normal_tex, clamp(full_tap, vec2<i32>(0), norm_size_i - vec2<i32>(1)), 0i).rgb * 2.0 - vec3<f32>(1.0);
            var nw = 1.0;
            if has_n && dot(tap_raw_n, tap_raw_n) > 1e-6 {
                let tap_n = normalize(tap_raw_n);
                let ndot = max(dot(center_n, tap_n), 0.0);
                let ndot2 = ndot * ndot;
                let ndot4 = ndot2 * ndot2;
                nw = ndot4 * ndot4;
            }
            let bx = select(1.0 - f.x, f.x, dx == 1i);
            let by = select(1.0 - f.y, f.y, dy == 1i);
            let w = bx * by * dw * max(nw, 0.01);
            acc_refl = acc_refl + s.rgb * w;
            acc_atten = acc_atten + max(s.a, 0.0) * w;
            w_sum = w_sum + w;
        }
    }
}

    var refl = vec3<f32>(0.0);
    var atten = 0.0;
    if w_sum > 1e-4 {
        let inv_w = 1.0 / w_sum;
        refl = acc_refl * inv_w;
        atten = clamp(acc_atten * inv_w, 0.0, 1.0);
    }
    if ssr.frame_debug.y != 0u {
        return vec4<f32>(sanitize_hdr(refl), 1.0);
    }
    let out_col = src.rgb * (1.0 - atten) + refl;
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
// The area's surroundings (`env_map.rs`): six square 90-degree views stacked
// top to bottom, Bevy's +X, -X, +Z, -Z, +Y and -Y.
@group(1) @binding(0) var env_tex: texture_2d<f32>;
// The normal each surface was shaded with, after its normal map, parallax
// and rain (`detail_normals.rs`), folded onto an octahedron around the up
// axis. Outside the -1 to 1 square where nothing wrote it.
@group(1) @binding(1) var detail_normal_tex: texture_2d<f32>;

fn detail_normal(pixel: vec2<i32>, fallback: vec3<f32>) -> vec3<f32> {
    let e = textureLoad(detail_normal_tex, pixel, 0i).rg;
    if any(abs(e) > vec2<f32>(1.0)) {
        return fallback;
    }
    var n = vec3<f32>(e.x, 1.0 - abs(e.x) - abs(e.y), e.y);
    let fold = max(-n.y, 0.0);
    n.x = n.x + select(fold, -fold, n.x >= 0.0);
    n.z = n.z + select(fold, -fold, n.z >= 0.0);
    return normalize(n);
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
                let sx = u32(cell.x) & 15u;
                let sz = u32(cell.z) & 15u;
                let slot = select(
                    sx | ((u32(cell.y) & 7u) << 4u) | (sz << 7u),
                    DDGI_FAR_BASE + (sx | ((u32(cell.y) & 15u) << 4u) | (sz << 8u)),
                    is_far,
                );
                let cs = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state;
                if cs.w <= 0 || any(cs.xyz != cell) {
                    continue;
                }
                let back_r = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[0].w;
                let valid_w = 1.0 - smoothstep(0.25, 0.45, back_r);
                if valid_w <= 1e-4 {
                    continue;
                }
                let w = tri * valid_w;
                let x = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[ax].rgb;
                let y = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[ay].rgb;
                let z = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[az].rgb;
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
    // into C0 wall gaps; fall back directly to C1 when RT GI is off (C1-only reflections mode).
    if (flags & 64) == 0 {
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
) -> vec4<f32> {
    let debug_isolated = ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u;
    if !is_water_ssr && roughness > 0.36 {
        if half_mode {
            return vec4<f32>(0.0, 0.0, 0.0, select(0.0, 1.0, debug_isolated));
        }
        if debug_isolated {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src_rgb), 1.0);
    }
    var q: ray_query;
    rayQueryInitialize(&q, scene_rays, RayDesc(RAY_FLAG_FORCE_OPAQUE, RAY_WALLS, 0.04, 36.0, origin, refl_dir));
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);

    var hit_col = vec3<f32>(0.0);
    var hit_t = 36.0;
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        if (ddgi.header.near_origin_flags.w & 2) == 0 && ddgi.header.sky_ambient.w > 0.01 {
            let hemi = 0.5 + 0.5 * clamp(refl_dir.y, 0.0, 1.0);
            hit_col = ddgi.header.sky_ambient.rgb * hemi;
        } else {
            if half_mode {
                return vec4<f32>(0.0, 0.0, 0.0, select(0.0, 1.0, debug_isolated));
            }
            if debug_isolated {
                return vec4<f32>(0.0, 0.0, 0.0, 1.0);
            }
            return vec4<f32>(sanitize_hdr(src_rgb), 1.0);
        }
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
                let lcol = pow(max(lgt.color_multiplier.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
                let lscale = select(0.30, 0.45, lgt.kind.z == LIGHT_COMBAT);
                rad = rad + lcol * (lgt.color_multiplier.w * fall * fall * lscale);
            }
        }
        hit_col = min(rad * 0.42, vec3<f32>(4.0));
    }

    let hit_luma = dot(hit_col, vec3<f32>(0.299, 0.587, 0.114));
    let lit_conf = smoothstep(0.003, 0.035, hit_luma);
    let dist_fade = 1.0 - smoothstep(18.0, 36.0, hit_t);
    let cam_fade = select(1.0, 1.0 - smoothstep(85.0, 145.0, cam_dist), is_water_ssr);
    let rough_fade = 1.0 - smoothstep(0.06, 0.36, roughness);
    let ndotv = max(dot(surf_n, view_dir), 0.0);
    let f0 = select(mix(0.04, 0.72, refl_str), 0.07, is_water_ssr);
    let fresnel = f0 + (1.0 - f0) * pow(max(1.0 - ndotv, 0.0), select(5.0, 4.0, is_water_ssr));
    let weight = clamp(
        fresnel * refl_str * rough_fade * dist_fade * cam_fade * 0.65 * select(ssr.wave_time.y, 1.0, ssr.wave_time.y <= 0.0),
        0.0,
        0.85,
    ) * lit_conf;
    let atten_base = select(0.35, 0.55, is_water_ssr);
    let refl = sanitize_hdr(hit_col * weight);
    if half_mode {
        let atten = select(clamp(weight * atten_base, 0.0, 1.0), 1.0, debug_isolated);
        return vec4<f32>(refl, atten);
    }
    if debug_isolated {
        return vec4<f32>(refl, 1.0);
    }
    let out_col = src_rgb * (1.0 - weight * atten_base) + refl;
    return vec4<f32>(sanitize_hdr(out_col), 1.0);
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

fn ign_noise(pixel_xy: vec2<f32>, phase: f32) -> f32 {
    let shifted = pixel_xy + vec2<f32>(phase * 5.588238, phase * 5.588238);
    return fract(52.9829189 * fract(dot(shifted, vec2<f32>(0.06711056, 0.00583715))));
}

fn world_from_screen(frame_uv: vec2<f32>, depth_val: f32) -> vec3<f32> {
    let ndc = vec4<f32>(frame_uv.x * 2.0 - 1.0, 1.0 - frame_uv.y * 2.0, depth_val, 1.0);
    let world_h = view.world_from_clip * ndc;
    let w_sign = select(-1.0, 1.0, world_h.w >= 0.0);
    return world_h.xyz / (max(abs(world_h.w), 1e-6) * w_sign);
}

// A view's forward, right and up, as `scene::camera_transform` turns the
// camera (`looking_to` with +Y up).
fn env_face_basis(face: u32) -> mat3x3<f32> {
    switch face {
        case 0u: { return mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 1.0, 0.0)); }
        case 1u: { return mat3x3<f32>(vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(0.0, 1.0, 0.0)); }
        case 2u: { return mat3x3<f32>(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0)); }
        case 3u: { return mat3x3<f32>(vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0)); }
        case 4u: { return mat3x3<f32>(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(-1.0, 0.0, 0.0)); }
        default: { return mat3x3<f32>(vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0)); }
    }
}

// The surroundings seen along `dir`: the lightly blurred copy for glossy
// surfaces, the broadly blurred one past `roughness` 0.1.
fn env_sample(dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    let a = abs(dir);
    var face = select(1u, 0u, dir.x >= 0.0);
    if a.y >= a.x && a.y >= a.z {
        face = select(5u, 4u, dir.y >= 0.0);
    } else if a.z >= a.x {
        face = select(3u, 2u, dir.z >= 0.0);
    }
    let basis = env_face_basis(face);
    let depth = max(dot(dir, basis[0]), 1e-4);
    let half_px = 0.5 / f32(textureDimensions(env_tex).y / 6u);
    let uv = clamp(
        vec2<f32>(0.5 + 0.5 * dot(dir, basis[1]) / depth, 0.5 - 0.5 * dot(dir, basis[2]) / depth),
        vec2<f32>(half_px),
        vec2<f32>(1.0 - half_px),
    );
    let v = (f32(face) + uv.y) / 6.0;
    let sharp = textureSampleLevel(env_tex, linear_sampler, vec2<f32>(uv.x * 0.5, v), 0.0).rgb;
    let broad = textureSampleLevel(env_tex, linear_sampler, vec2<f32>(0.5 + uv.x * 0.5, v), 0.0).rgb;
    return mix(sharp, broad, smoothstep(0.04, 0.22, roughness));
}

// How much of the surroundings a surface reflects, from its Fresnel
// reflectance `f0`, roughness and view angle (Karis's fit of the split-sum
// lookup, "Physically Based Shading on Mobile"). A rough surface seen at a
// grazing angle reflects far less than Schlick's term says.
fn env_brdf(f0: f32, roughness: f32, ndotv: f32) -> f32 {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * ndotv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

// A reflection that found nothing on screen takes the area's surroundings,
// weighted as a screen hit would be (`ssr.wave_time.z` is their share).
// The ray from `origin` is read where it leaves the sphere around the shot's
// point, so nearby lights land where they stand.
fn env_reflection(src: vec4<f32>, origin: vec3<f32>, refl_dir: vec3<f32>, max_weight: f32, max_w: f32, atten_base: f32, roughness: f32, half_mode: bool) -> vec4<f32> {
    // Below the horizon the surroundings are the ground, which is on screen
    // or seen from the wrong place in the picture: a down-facing coat would
    // mirror the floodlit floor in stripes.
    let above = smoothstep(-0.05, 0.15, refl_dir.y);
    let weight = clamp(max_weight * ssr.wave_time.z * above, 0.0, max_w);
    var dir = refl_dir;
    let radius = ssr.env_sphere.w;
    if radius > 0.0 {
        let oc = origin - ssr.env_sphere.xyz;
        let b = dot(oc, refl_dir);
        let t = -b + sqrt(max(b * b - dot(oc, oc) + radius * radius, 0.0));
        let exit = oc + refl_dir * max(t, 0.0);
        dir = select(refl_dir, normalize(exit), dot(exit, exit) > 1e-6);
    }
    let refl = sanitize_hdr(env_sample(dir, roughness) * weight);
    if half_mode {
        let debug_isolated = ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u;
        return vec4<f32>(refl, select(clamp(weight * atten_base, 0.0, 1.0), 1.0, debug_isolated));
    }
    if ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u {
        return vec4<f32>(refl, 1.0);
    }
    return vec4<f32>(sanitize_hdr(src.rgb * (1.0 - weight * atten_base) + refl), 1.0);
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

fn trace_ssr(pixel_u: vec2<u32>, pixel_f: vec2<f32>, ign_xy: vec2<f32>, half_mode: bool) -> vec4<f32> {
    let tex_size_i = vec2<i32>(textureDimensions(scene_tex));
    let pixel_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), tex_size_i - vec2<i32>(1));
    let src = textureLoad(scene_tex, pixel_i, 0i);
    if any(pixel_u < ssr.bounds.xy) || any(pixel_u >= ssr.bounds.zw) {
        if half_mode {
            return vec4<f32>(0.0, 0.0, 0.0, -1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    if src.a < 2.5 {
        if half_mode {
            return vec4<f32>(0.0, 0.0, 0.0, -1.0);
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
            return vec4<f32>(0.0, 0.0, 0.0, -1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    let packed = u32(max(round(src.a - 2.0), 0.0));
    let r_bin = min(packed >> 4u, 15u);
    let s_bin = min(packed & 15u, 15u);
    if s_bin == 0u {
        return ssr_miss(src, half_mode);
    }
    let roughness = (f32(r_bin) / 15.0) * 0.52;
    let refl_str = f32(s_bin) / 15.0;

    let vp_origin = vec2<f32>(ssr.bounds.xy);
    let vp_size = max(vec2<f32>(ssr.bounds.zw - ssr.bounds.xy), vec2<f32>(1.0));
    let frame_uv = (pixel_f - vp_origin) / vp_size;
    let world_pos = world_from_screen(frame_uv, depth_val);

    let norm_size_i = vec2<i32>(textureDimensions(normal_tex));
    let norm_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), norm_size_i - vec2<i32>(1));
    let raw_n = textureLoad(normal_tex, norm_i, 0i).rgb * 2.0 - vec3<f32>(1.0);
    if dot(raw_n, raw_n) <= 1e-6 {
        if half_mode {
            return vec4<f32>(0.0, 0.0, 0.0, -1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }
    var surf_n = normalize(raw_n);
    let is_water_ssr = (r_bin == 0u && s_bin == 15u && surf_n.y > 0.85);
    if !is_water_ssr {
        surf_n = detail_normal(pixel_i, surf_n);
    }
    let view_vec = view.world_position - world_pos;
    let cam_dist = length(view_vec);
    let view_dir = view_vec / max(cam_dist, 1e-4);
    if is_water_ssr {
        if cam_dist > 145.0 {
            if half_mode {
                return vec4<f32>(0.0, 0.0, 0.0, -1.0);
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
    // A rain puddle (tagged smooth and reflective, `odyssey.wesl`) has its
    // rings in its normal already. The rain's broad unrest also bends its
    // reflection, so it never holds a still mirror at any distance.
    let puddle = select(0.0, smoothstep(2.0, 6.0, f32(s_bin)), !is_water_ssr && r_bin >= 1u && r_bin <= 2u && surf_n.y > 0.85);
    if puddle > 0.0 && ssr.wave_time.w > 0.0 {
        let rip = (rain_ripples::unrest(world_pos.xz, ssr.wave_time.x, ssr.wave_time.w)
            + rain_ripples::scatter(world_pos.xz, ssr.frame_debug.x, ssr.wave_time.w)) * puddle;
        surf_n = normalize(surf_n + vec3<f32>(rip.x, 0.0, rip.y));
    }
    // A glossy but not mirror-smooth surface reflects a cone, not a line.
    // A new random tilt of its normal every frame, as wide as its roughness
    // makes the microfacets, averages through the anti-aliasing into a blur
    // as wide as that cone.
    if !is_water_ssr && puddle <= 0.0 {
        let alpha = roughness * roughness;
        var h = pixel_u.x * 1973u + pixel_u.y * 9277u + ssr.frame_debug.x * 26699u;
        h = (h ^ (h >> 15u)) * 2246822519u;
        h = (h ^ (h >> 13u)) * 3266489917u;
        h = h ^ (h >> 16u);
        let h2 = h * 747796405u + 2891336453u;
        let r = vec3<f32>(f32(h & 1023u), f32((h >> 10u) & 1023u), f32(h2 & 1023u)) / 511.5 - 1.0;
        surf_n = normalize(surf_n + (r - surf_n * dot(r, surf_n)) * alpha * 1.6);
    }
    var refl_dir = reflect(-view_dir, surf_n);
    if is_water_ssr {
        refl_dir.y = max(refl_dir.y, 0.012);
        refl_dir = select(vec3<f32>(0.0, 1.0, 0.0), normalize(refl_dir), dot(refl_dir, refl_dir) > 1e-8);
    }

    let cam_fade = select(1.0, 1.0 - smoothstep(85.0, 145.0, cam_dist), is_water_ssr);
    let rough_fade = 1.0 - smoothstep(0.06, 0.58, roughness);
    let ndotv = max(dot(surf_n, view_dir), 0.0);
    let f0 = select(mix(0.04, 0.72, refl_str), 0.07, is_water_ssr);
    let fresnel = f0 + (1.0 - f0) * pow(max(1.0 - ndotv, 0.0), select(5.0, 4.0, is_water_ssr));
    let str_scale = clamp(select(ssr.wave_time.y, 1.0, ssr.wave_time.y <= 0.0), 0.0, 2.0);
    let max_weight = fresnel * refl_str * rough_fade * cam_fade * str_scale;
    let weight_fade = select(smoothstep(0.010, 0.025, max_weight), 1.0, is_water_ssr);
    if !is_water_ssr && max_weight < 0.010 {
        return ssr_miss(src, half_mode);
    }

    // Reject reflections pointing predominantly back into the camera off grazing walls cleanly,
    // while keeping grazing floor/wall reflections sharp.
    let origin = select(
        world_pos + surf_n * (0.025 + cam_dist * 0.002),
        world_pos + vec3<f32>(0.0, 0.12 + cam_dist * 0.004, 0.0),
        is_water_ssr,
    );
    let jitter = ign_noise(ign_xy, f32(ssr.frame_debug.x & 63u));
    var cur_step = select(0.10, 0.24, is_water_ssr);
    var ray_t = cur_step * (0.35 + 0.65 * jitter);
    var prev_t = 0.0;
    var found = false;
    var hit_uv = vec2<f32>(0.0);
    var hit_t = 0.0;
    var best_delta = 0.0;
    var best_thick = 1.0;
    // The ray passed behind something drawn in front of it (a hull above a
    // puddle), so it cannot see the area's surroundings either.
    var blocked = false;
    let max_steps = select(select(18u, 10u, half_mode), select(22u, 14u, half_mode), is_water_ssr);
    let max_dist = select(select(18.0, 12.0, half_mode), 140.0, is_water_ssr);
    let step_mult = select(select(1.20, 1.32, half_mode), select(1.24, 1.32, half_mode), is_water_ssr);
    let min_depth_val = select(1e-6, 1e-4, is_water_ssr);
    let clip_origin = view.clip_from_world * vec4<f32>(origin, 1.0);
    let clip_dir = view.clip_from_world * vec4<f32>(refl_dir, 0.0);

    for (var i = 0u; i < max_steps; i++) {
        if ray_t > max_dist {
            break;
        }
        let clip_pos = clip_origin + clip_dir * ray_t;
        if clip_pos.w <= 1e-4 {
            break;
        }
        let inv_w = 1.0 / clip_pos.w;
        let ndc_xy = clip_pos.xy * inv_w;
        if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
            break;
        }
        let uv = vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5);
        let tap = clamp(vec2<i32>(vp_origin + uv * vp_size), vec2<i32>(ssr.bounds.xy), vec2<i32>(ssr.bounds.zw) - vec2<i32>(1));
        let tap_depth = textureLoad(depth_tex, tap, 0i);
        let ray_depth = clip_pos.z * inv_w;
        if tap_depth > min_depth_val
            && (!is_water_ssr || ray_t >= 0.8)
            && !(view.clip_from_view[3][3] < 0.5 && tap_depth <= ray_depth)
        {
            let ray_dist = view_distance(ray_depth);
            let occ_dist = view_distance(tap_depth);
            let delta = ray_dist - occ_dist;
            let thickness = select(
                clamp(0.18 + cur_step * 0.85, 0.18, 1.35),
                clamp(0.32 + cur_step * 1.15, 0.32, 4.0),
                is_water_ssr,
            );
            if delta >= thickness && occ_dist > 0.5 {
                blocked = true;
            }
            if delta > 0.015 && delta < thickness && !(is_water_ssr && abs(textureLoad(scene_tex, tap, 0i).a - 17.0) < 0.6) {
                found = true;
                hit_uv = uv;
                hit_t = ray_t;
                best_delta = delta;
                best_thick = thickness;
                break;
            }
        }
        prev_t = ray_t;
        cur_step = cur_step * step_mult;
        ray_t = ray_t + cur_step;
    }

    if !found {
@if(RAY_QUERIES) {
        if ssr.frame_debug.z != 0u {
            return rt_reflection_fallback(
                origin,
                refl_dir,
                roughness,
                refl_str,
                surf_n,
                view_dir,
                src.rgb,
                is_water_ssr,
                cam_dist,
                half_mode,
            );
        }
}
        if ssr.wave_time.z > 0.0 && !blocked {
            let env_weight = select(
                env_brdf(f0, roughness, ndotv) * refl_str * cam_fade * str_scale,
                max_weight,
                is_water_ssr,
            );
            return env_reflection(
                src,
                origin,
                refl_dir,
                env_weight * weight_fade,
                select(0.78, 0.82, is_water_ssr) * max(str_scale, 1.0),
                select(0.42, 0.65, is_water_ssr),
                roughness,
                half_mode,
            );
        }
        if half_mode {
            return vec4<f32>(0.0, 0.0, 0.0, select(0.0, 1.0, ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u));
        }
        if ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(sanitize_hdr(src.rgb), 1.0);
    }

    // Binary refinement steps for sub-step contact accuracy.
    var lo_t = prev_t;
    var hi_t = hit_t;
    let binary_thick = select(1.35, 4.0, is_water_ssr);
    let bin_steps = select(3u, 2u, half_mode);
    let is_persp_ssr = view.clip_from_view[3][3] < 0.5;
    for (var j = 0u; j < bin_steps; j++) {
        let mid_t = 0.5 * (lo_t + hi_t);
        let clip_pos = clip_origin + clip_dir * mid_t;
        if clip_pos.w <= 1e-4 {
            break;
        }
        let inv_w = 1.0 / clip_pos.w;
        let ndc_xy = clip_pos.xy * inv_w;
        if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
            break;
        }
        let uv = vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5);
        let tap = clamp(vec2<i32>(vp_origin + uv * vp_size), vec2<i32>(ssr.bounds.xy), vec2<i32>(ssr.bounds.zw) - vec2<i32>(1));
        let tap_depth = textureLoad(depth_tex, tap, 0i);
        var hit_mid = false;
        var mid_delta = 0.0;
        let ray_depth = clip_pos.z * inv_w;
        if tap_depth > min_depth_val && !(is_persp_ssr && tap_depth <= ray_depth) {
            let ray_dist = view_distance(ray_depth);
            let occ_dist = view_distance(tap_depth);
            let delta = ray_dist - occ_dist;
            if delta > 0.01 && delta < binary_thick && !(is_water_ssr && abs(textureLoad(scene_tex, tap, 0i).a - 17.0) < 0.6) {
                hit_mid = true;
                mid_delta = delta;
            }
        }
        if hit_mid {
            hi_t = mid_t;
            hit_uv = uv;
            best_delta = mid_delta;
        } else {
            lo_t = mid_t;
        }
    }

    // Read scene radiance at hit point (clamped inside main_pass_viewport).
    let whole_size = max(vec2<f32>(tex_size_i), vec2<f32>(1.0));
    let sample_texel = clamp(vp_origin + hit_uv * vp_size, vp_origin + 0.5, vp_origin + vp_size - 0.5);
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
    let max_refl = mix(4.0, 1.4, smoothstep(0.05, 0.52, roughness));
    let hit_col = sanitize_hdr(min(
        textureSampleLevel(scene_tex, linear_sampler, sample_texel / whole_size, 0.0).rgb,
        vec3<f32>(max_refl),
    ));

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
    let thick_fade = 1.0 - smoothstep(best_thick * 0.45, best_thick, best_delta);
    let max_w = select(0.78, 0.82, is_water_ssr);
    let weight = clamp(
        max_weight * edge_u * edge_v * dist_fade * back_fade * thick_fade * weight_fade,
        0.0,
        max_w * max(str_scale, 1.0),
    );

    let refl = sanitize_hdr(hit_col * weight);
    let atten_base = select(0.42, 0.65, is_water_ssr);
    if half_mode {
        return vec4<f32>(refl, clamp(weight * atten_base, 0.0, 1.0));
    }
    if ssr.frame_debug.y != 0u {
        return vec4<f32>(refl, 1.0);
    }
    let out_col = src.rgb * (1.0 - weight * atten_base) + refl;
    return vec4<f32>(sanitize_hdr(out_col), 1.0);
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
    return trace_ssr(full_px, pixel_f, in.position.xy, true);
}
} @else {
@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel_u = vec2<u32>(in.position.xy);
    return trace_ssr(pixel_u, in.position.xy, in.position.xy, false);
}
}
}
