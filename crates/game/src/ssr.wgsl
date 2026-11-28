// Screen-Space Reflections pass (`ssr.rs`), running in linear HDR after
// `main_opaque_pass_3d` and restoring `ViewTarget.a = 1.0`.
//
// Opaque smooth/metallic/env-mapped surfaces encode `(r_bin << 4 | s_bin) + 2.0`
// into `ViewTarget.a` in `odyssey.wgsl`, so matte stone, sand, and skin take zero
// SSR cost and get zero unwanted shine.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput
#import bevy_render::view::View

struct SsrParams {
    // [vp_min_x, vp_min_y, vp_max_x, vp_max_y] in pixels.
    bounds: vec4<u32>,
    // x: frame_count, y: debug_mode (1 = isolated SSR contribution), zw: unused.
    frame_debug: vec4<u32>,
    // x: elapsed_secs for ocean SSR wave ripples, yzw: unused.
    wave_time: vec4<f32>,
}

@group(0) @binding(0) var scene_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var normal_tex: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;
@group(0) @binding(4) var<uniform> view: View;
@group(0) @binding(5) var<uniform> ssr: SsrParams;
@group(0) @binding(6) var water_spectrum_tex: texture_2d<f32>;
@group(0) @binding(7) var water_spectrum_sampler: sampler;

fn sample_ssr_water_cascade(
    world_xz: vec2<f32>,
    tile_m: f32,
    angle: f32,
    drift: vec2<f32>,
    t: f32,
    lod: f32,
) -> vec2<f32> {
    let ca = cos(angle);
    let sa = sin(angle);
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
    let w1 = textureSampleLevel(
        water_spectrum_tex,
        water_spectrum_sampler,
        world_xz / 88.0 + vec2<f32>(0.004, 0.002) * t,
        3.0,
    ).b;
    let w2 = textureSampleLevel(
        water_spectrum_tex,
        water_spectrum_sampler,
        world_xz / 173.0 + vec2<f32>(-0.002, 0.003) * t,
        3.5,
    ).b;
    let wind_raw = clamp(0.5 * (w1 + w2), 0.0, 1.0);
    let wind_patch = mix(0.38, 1.38, smoothstep(0.18, 0.82, wind_raw));

    let lod1 = clamp(log2(max(cam_dist / 38.0, 1.0)), 0.0, 5.5);
    let c1 = sample_ssr_water_cascade(world_xz, 32.0, 0.244, vec2<f32>(0.022, 0.011), t, lod1);

    let lod2 = clamp(log2(max(cam_dist / 16.0, 1.0)), 0.0, 6.0);
    let c2 = sample_ssr_water_cascade(world_xz, 12.7, 1.868, vec2<f32>(0.032, -0.015), t, lod2);

    let lod3 = clamp(log2(max(cam_dist / 5.5, 1.0)), 0.0, 6.5);
    let c3 = sample_ssr_water_cascade(world_xz, 4.1, 3.857, vec2<f32>(-0.044, 0.019), t, lod3);

    let fine_fade = smoothstep(140.0, 18.0, cam_dist);
    let slope = c1 * (0.24 * mix(0.65, 1.15, wind_raw))
        + c2 * (0.26 * wind_patch)
        + c3 * (0.19 * wind_patch * fine_fade);
    return slope * 0.62;
}

fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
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

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel_u = vec2<u32>(in.position.xy);
    let tex_size_i = vec2<i32>(textureDimensions(scene_tex));
    let pixel_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), tex_size_i - vec2<i32>(1));
    let src = textureLoad(scene_tex, pixel_i, 0i);
    if any(pixel_u < ssr.bounds.xy) || any(pixel_u >= ssr.bounds.zw) {
        return vec4<f32>(src.rgb, 1.0);
    }
    if src.a < 2.5 {
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(src.rgb, 1.0);
    }
    let depth_size_i = vec2<i32>(textureDimensions(depth_tex));
    let depth_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), depth_size_i - vec2<i32>(1));
    let depth_val = textureLoad(depth_tex, depth_i, 0i);
    if depth_val <= 1e-6 {
        return vec4<f32>(src.rgb, 1.0);
    }
    let packed = u32(max(round(src.a - 2.0), 0.0));
    let r_bin = min(packed >> 4u, 15u);
    let s_bin = min(packed & 15u, 15u);
    let roughness = (f32(r_bin) / 15.0) * 0.52;
    let refl_str = f32(s_bin) / 15.0;

    let vp_origin = vec2<f32>(ssr.bounds.xy);
    let vp_size = max(vec2<f32>(ssr.bounds.zw - ssr.bounds.xy), vec2<f32>(1.0));
    let pixel_f = in.position.xy;
    let frame_uv = (pixel_f - vp_origin) / vp_size;
    let world_pos = world_from_screen(frame_uv, depth_val);

    let norm_size_i = vec2<i32>(textureDimensions(normal_tex));
    let norm_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), norm_size_i - vec2<i32>(1));
    let raw_n = textureLoad(normal_tex, norm_i, 0i).rgb * 2.0 - vec3<f32>(1.0);
    if dot(raw_n, raw_n) <= 1e-6 {
        return vec4<f32>(src.rgb, 1.0);
    }
    var surf_n = normalize(raw_n);
    let is_water_ssr = (r_bin == 0u && s_bin == 15u && surf_n.y > 0.85);
    let view_vec = view.world_position - world_pos;
    let cam_dist = length(view_vec);
    let view_dir = view_vec / max(cam_dist, 1e-4);
    if is_water_ssr {
        if cam_dist > 145.0 {
            if ssr.frame_debug.y != 0u {
                return vec4<f32>(0.0, 0.0, 0.0, 1.0);
            }
            return vec4<f32>(src.rgb, 1.0);
        }
        let dw = sample_ssr_water_slope(world_pos.xz, ssr.wave_time.x, cam_dist);
        surf_n = normalize(vec3<f32>(surf_n.x - dw.x, surf_n.y, surf_n.z - dw.y));
    }
    var refl_dir = reflect(-view_dir, surf_n);
    if is_water_ssr {
        refl_dir.y = max(refl_dir.y, 0.012);
        refl_dir = normalize(refl_dir);
    }

    // Reject reflections pointing predominantly back into the camera off grazing walls cleanly,
    // while keeping grazing floor/wall reflections sharp.
    let origin = select(
        world_pos + surf_n * (0.025 + cam_dist * 0.002),
        world_pos + vec3<f32>(0.0, 0.12 + cam_dist * 0.004, 0.0),
        is_water_ssr,
    );
    let jitter = ign_noise(pixel_f, f32(ssr.frame_debug.x & 63u));
    var cur_step = select(0.10, 0.24, is_water_ssr);
    var ray_t = cur_step * (0.35 + 0.65 * jitter);
    var prev_t = 0.0;
    var found = false;
    var hit_uv = vec2<f32>(0.0);
    var hit_t = 0.0;
    let max_steps = select(20u, 32u, is_water_ssr);
    let max_dist = select(18.0, 140.0, is_water_ssr);
    let step_mult = select(1.18, 1.16, is_water_ssr);
    let min_depth_val = select(1e-6, 1e-4, is_water_ssr);

    for (var i = 0u; i < max_steps; i++) {
        if ray_t > max_dist {
            break;
        }
        let march_pos = origin + refl_dir * ray_t;
        let clip_pos = view.clip_from_world * vec4<f32>(march_pos, 1.0);
        if clip_pos.w <= 1e-4 {
            break;
        }
        let ndc_xy = clip_pos.xy / clip_pos.w;
        if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
            break;
        }
        let uv = vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5);
        let tap = clamp(vec2<i32>(vp_origin + uv * vp_size), vec2<i32>(ssr.bounds.xy), vec2<i32>(ssr.bounds.zw) - vec2<i32>(1));
        let tap_depth = textureLoad(depth_tex, tap, 0i);
        if tap_depth > min_depth_val && !(is_water_ssr && (ray_t < 0.8 || abs(textureLoad(scene_tex, tap, 0i).a - 17.0) < 0.6)) {
            let ray_dist = view_distance(clip_pos.z / clip_pos.w);
            let occ_dist = view_distance(tap_depth);
            let delta = ray_dist - occ_dist;
            let thickness = select(
                clamp(0.18 + cur_step * 0.85, 0.18, 1.35),
                clamp(0.32 + cur_step * 1.15, 0.32, 4.0),
                is_water_ssr,
            );
            if delta > 0.015 && delta < thickness {
                found = true;
                hit_uv = uv;
                hit_t = ray_t;
                break;
            }
        }
        prev_t = ray_t;
        cur_step = cur_step * step_mult;
        ray_t = ray_t + cur_step;
    }

    if !found {
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(src.rgb, 1.0);
    }

    // 4 binary refinement steps for sub-step contact accuracy.
    var lo_t = prev_t;
    var hi_t = hit_t;
    let binary_thick = select(1.35, 4.0, is_water_ssr);
    for (var j = 0u; j < 4u; j++) {
        let mid_t = 0.5 * (lo_t + hi_t);
        let mid_pos = origin + refl_dir * mid_t;
        let clip_pos = view.clip_from_world * vec4<f32>(mid_pos, 1.0);
        if clip_pos.w <= 1e-4 {
            break;
        }
        let ndc_xy = clip_pos.xy / clip_pos.w;
        if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
            break;
        }
        let uv = vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5);
        let tap = clamp(vec2<i32>(vp_origin + uv * vp_size), vec2<i32>(ssr.bounds.xy), vec2<i32>(ssr.bounds.zw) - vec2<i32>(1));
        let tap_depth = textureLoad(depth_tex, tap, 0i);
        let ray_dist = view_distance(clip_pos.z / clip_pos.w);
        let occ_dist = view_distance(tap_depth);
        let delta = ray_dist - occ_dist;
        if tap_depth > min_depth_val && !(is_water_ssr && abs(textureLoad(scene_tex, tap, 0i).a - 17.0) < 0.6) && delta > 0.01 && delta < binary_thick {
            hi_t = mid_t;
            hit_uv = uv;
        } else {
            lo_t = mid_t;
        }
    }

    // Read scene radiance at hit point (clamped inside main_pass_viewport).
    let whole_size = max(vec2<f32>(tex_size_i), vec2<f32>(1.0));
    let sample_texel = clamp(vp_origin + hit_uv * vp_size, vp_origin + 0.5, vp_origin + vp_size - 0.5);
    let hit_i = clamp(vec2<i32>(sample_texel), vec2<i32>(0), norm_size_i - vec2<i32>(1));
    if is_water_ssr && abs(textureLoad(scene_tex, hit_i, 0i).a - 17.0) < 0.6 {
        if ssr.frame_debug.y != 0u {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return vec4<f32>(src.rgb, 1.0);
    }
    let hit_col = min(
        textureSampleLevel(scene_tex, linear_sampler, sample_texel / whole_size, 0.0).rgb,
        vec3<f32>(6.0),
    );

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
    let cam_fade = select(1.0, 1.0 - smoothstep(85.0, 145.0, cam_dist), is_water_ssr);
    let rough_fade = 1.0 - smoothstep(0.06, 0.58, roughness);
    let ndotv = max(dot(surf_n, view_dir), 0.0);
    let f0 = select(mix(0.04, 0.72, refl_str), 0.07, is_water_ssr);
    let fresnel = f0 + (1.0 - f0) * pow(1.0 - ndotv, select(5.0, 4.0, is_water_ssr));
    let max_w = select(0.78, 0.82, is_water_ssr);
    let weight = clamp(fresnel * refl_str * rough_fade * edge_u * edge_v * dist_fade * cam_fade * back_fade, 0.0, max_w);

    if ssr.frame_debug.y != 0u {
        return vec4<f32>(hit_col * weight, 1.0);
    }
    let atten_base = select(0.42, 0.65, is_water_ssr);
    let out_col = src.rgb * (1.0 - weight * atten_base) + hit_col * weight;
    return vec4<f32>(out_col, 1.0);
}
