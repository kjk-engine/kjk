// Volumetric Fog, Sun Light Shafts & Local Fitted/Saber Light Cones (`volumetrics.rs`).
//
// Two-pass half-resolution bilateral pipeline:
// 1. `VOL_MARCH` (`march_half`): Marches sun shafts and ray-sphere-culled local lights at half resolution
//    into `Rgba16Float` (rgb = linear in-scattered light, a = linear pixel distance).
// 2. `VOL_COMPOSITE` (`composite_upsample`): Depth-aware bilateral upsample with hardware additive blend
//    directly onto the HDR view target (zero full-screen copy overhead).

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput
#import bevy_render::view::View

const VOL_LIGHTS: u32 = 32u;
const PI: f32 = 3.14159265;

struct VolumetricLight {
    // xyz: world position, w: radius
    pos_radius: vec4<f32>,
    // rgb: linear color * intensity
    color_strength: vec4<f32>,
    // xyz: normalized aim direction, w: cone threshold (0 = omnidirectional)
    aim_cone: vec4<f32>,
}

struct VolumetricUniform {
    // [vp_min_x, vp_min_y, vp_max_x, vp_max_y] in pixels.
    bounds: vec4<u32>,
    // xyz: dir toward sun 1, w: 1.0 if active else 0.0.
    sun_dir: vec4<f32>,
    // rgb: linear sun 1 color.
    sun_color: vec4<f32>,
    // xyz: dir toward sun 2, w: 1.0 if active else 0.0.
    sun2_dir: vec4<f32>,
    // rgb: linear sun 2 color.
    sun2_color: vec4<f32>,
    // x: user strength scale, y: local cone density, z: sun shaft density, w: max march dist.
    settings: vec4<f32>,
    // x: frame_count, y: light_count (<= 32), z: debug_mode, w: quality (1 = low, 2/0 = high).
    counts: vec4<u32>,
    lights: array<VolumetricLight, 32>,
}

#ifdef VOL_MARCH
@group(0) @binding(0) var depth_tex: texture_depth_2d;
@group(0) @binding(1) var<uniform> view: View;
@group(0) @binding(2) var<uniform> vol: VolumetricUniform;
#ifdef VOL_RT_OCCLUSION
@group(0) @binding(3) var scene_rays: acceleration_structure;
#endif
#else
@group(0) @binding(0) var half_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var<uniform> view: View;
@group(0) @binding(3) var<uniform> vol: VolumetricUniform;
#endif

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

#ifdef VOL_MARCH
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

fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 1e-4);
    return (1.0 - g2) / (4.0 * PI * denom * sqrt(denom));
}

#ifdef VOL_RT_OCCLUSION
const VOL_RAY_WALLS: u32 = 3u;
const VOL_RAY_REACH: f32 = 160.0;

fn rt_sun_vis(sample_pos: vec3<f32>, sun_dir: vec3<f32>) -> f32 {
    var q: ray_query;
    rayQueryInitialize(
        &q,
        scene_rays,
        RayDesc(
            RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT,
            VOL_RAY_WALLS,
            0.05,
            VOL_RAY_REACH,
            sample_pos,
            sun_dir,
        ),
    );
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}
#else
const SKY_MESH_CUTOFF: f32 = 150.0;

fn screen_sun_tap_vis(
    clip_probe: vec4<f32>,
    vp_origin: vec2<f32>,
    vp_size: vec2<f32>,
) -> f32 {
    if clip_probe.w <= 1e-4 {
        return 1.0;
    }
    let ndc_xy = clip_probe.xy / clip_probe.w;
    if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
        return 1.0;
    }
    let uv = clamp(vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5), vec2<f32>(0.0), vec2<f32>(1.0));
    let tap = clamp(vec2<i32>(vp_origin + uv * vp_size), vec2<i32>(vol.bounds.xy), vec2<i32>(vol.bounds.zw) - vec2<i32>(1));
    let occ_depth = textureLoad(depth_tex, tap, 0i);
    if occ_depth <= 1e-6 {
        return 1.0;
    }
    let occ_dist = view_distance(occ_depth);
    if occ_dist > SKY_MESH_CUTOFF {
        return 1.0;
    }
    let ray_dist = view_distance(clip_probe.z / clip_probe.w);
    if ray_dist > occ_dist + 0.25 && ray_dist - occ_dist < 35.0 {
        return 1.0 - smoothstep(-0.15, 0.65, ray_dist - occ_dist);
    }
    return 1.0;
}

// Check once per ray whether a foreground wall stands immediately behind `scene_dist`
// in the sun direction so the sun loop never repeats this check per march step.
fn screen_sun_wall_blocked(
    scene_dist: f32,
    ray_dir: vec3<f32>,
    sun_dir: vec3<f32>,
    clip_sun: vec4<f32>,
    vp_origin: vec2<f32>,
    vp_size: vec2<f32>,
) -> bool {
    if dot(ray_dir, sun_dir) <= 0.35 {
        return false;
    }
    let clip_behind = (view.clip_from_world * vec4<f32>(view.world_position + ray_dir * (scene_dist + 2.0), 1.0)) + clip_sun * 1.5;
    if clip_behind.w <= 1e-4 {
        return false;
    }
    let ndc_xy = clip_behind.xy / clip_behind.w;
    if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
        return false;
    }
    let uv = clamp(vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5), vec2<f32>(0.0), vec2<f32>(1.0));
    let tap = clamp(vec2<i32>(vp_origin + uv * vp_size), vec2<i32>(vol.bounds.xy), vec2<i32>(vol.bounds.zw) - vec2<i32>(1));
    let occ_depth = textureLoad(depth_tex, tap, 0i);
    return occ_depth > 1e-6 && view_distance(occ_depth) < SKY_MESH_CUTOFF;
}

// Multi-step screen-space ray toward the sun with thickness cap and early-out.
fn screen_sun_vis_clip(
    clip_p: vec4<f32>,
    clip_sun: vec4<f32>,
    march_t: f32,
    vp_origin: vec2<f32>,
    vp_size: vec2<f32>,
) -> f32 {
    var vis = 1.0;
    let probe_count = select(3u, 2u, vol.counts.w == 1u);
    let probe_steps = array<f32, 3>(2.5, 8.0, 22.0);
    for (var i = 0u; i < probe_count; i++) {
        let step_d = probe_steps[i] * (0.65 + 0.02 * march_t);
        vis = min(vis, screen_sun_tap_vis(clip_p + clip_sun * step_d, vp_origin, vp_size));
        if vis <= 0.02 {
            return 0.0;
        }
    }
    return vis;
}
#endif

@fragment
fn march_half(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let half_u = vec2<u32>(in.position.xy);
    let full_px = clamp(
        vol.bounds.xy + half_u * 2u,
        vol.bounds.xy,
        max(vol.bounds.zw, vol.bounds.xy + vec2<u32>(1u)) - vec2<u32>(1u),
    );
    let depth_size_i = vec2<i32>(textureDimensions(depth_tex));
    let depth_i = clamp(vec2<i32>(full_px), vec2<i32>(0), depth_size_i - vec2<i32>(1));
    let d = textureLoad(depth_tex, depth_i, 0i);

    let vp_origin = vec2<f32>(vol.bounds.xy);
    let vp_size = max(vec2<f32>(vol.bounds.zw - vol.bounds.xy), vec2<f32>(1.0));
    let frame_uv = (vec2<f32>(full_px) + vec2<f32>(0.5) - vp_origin) / vp_size;

    let raw_dist = select(min(view_distance(d), 256.0), 256.0, d <= 1e-6);
#ifdef VOL_RT_OCCLUSION
    let is_sky = d <= 1e-6;
#else
    let is_sky = d <= 1e-6 || raw_dist > SKY_MESH_CUTOFF;
#endif
    let far_world = world_from_screen(frame_uv, select(d, 0.02, d <= 1e-6));
    let ray_vec = far_world - view.world_position;
    let ray_dir = select(vec3<f32>(0.0, 0.0, 1.0), normalize(ray_vec), dot(ray_vec, ray_vec) > 1e-8);
    let scene_dist = select(min(raw_dist, vol.settings.w), vol.settings.w, is_sky);

    let has_sun1 = vol.sun_dir.w > 0.5;
    let has_sun2 = vol.sun2_dir.w > 0.5;
    let sun1_cos = dot(ray_dir, vol.sun_dir.xyz);
    let sun2_cos = dot(ray_dir, vol.sun2_dir.xyz);
    let sun1_align = smoothstep(0.05, 0.72, sun1_cos);
    let sun2_align = smoothstep(0.05, 0.72, sun2_cos);
    let sun1_phase = select(0.0, min(hg_phase(sun1_cos, 0.76), 1.35) * sun1_align, has_sun1);
    let sun2_phase = select(0.0, min(hg_phase(sun2_cos, 0.76), 1.35) * sun2_align, has_sun2);

    var scatter = vec3<f32>(0.0);
    if is_sky {
        if has_sun1 {
            scatter = scatter + vol.sun_color.rgb * (pow(max(sun1_cos, 0.0), 10.0) * 0.08);
        }
        if has_sun2 {
            scatter = scatter + vol.sun2_color.rgb * (pow(max(sun2_cos, 0.0), 10.0) * 0.08);
        }
    } else {
        let jitter = ign_noise(in.position.xy, f32(vol.counts.x & 63u));

        // 1. Directional sun shafts (only along rays oriented within the forward phase lobe).
        if (has_sun1 && sun1_phase > 0.002) || (has_sun2 && sun2_phase > 0.002) {
            let sun_steps: u32 = select(8u, 5u, vol.counts.w == 1u);
            let sun_step_len = scene_dist / f32(sun_steps);
#ifndef VOL_RT_OCCLUSION
            let clip_cam = view.clip_from_world * vec4<f32>(view.world_position, 1.0);
            let clip_ray = view.clip_from_world * vec4<f32>(ray_dir, 0.0);
            let clip_sun1 = select(vec4<f32>(0.0), view.clip_from_world * vec4<f32>(vol.sun_dir.xyz, 0.0), has_sun1 && sun1_phase > 0.002);
            let clip_sun2 = select(vec4<f32>(0.0), view.clip_from_world * vec4<f32>(vol.sun2_dir.xyz, 0.0), has_sun2 && sun2_phase > 0.002);
            let sun1_active = has_sun1 && sun1_phase > 0.002
                && !screen_sun_wall_blocked(scene_dist, ray_dir, vol.sun_dir.xyz, clip_sun1, vp_origin, vp_size);
            let sun2_active = has_sun2 && sun2_phase > 0.002
                && !screen_sun_wall_blocked(scene_dist, ray_dir, vol.sun2_dir.xyz, clip_sun2, vp_origin, vp_size);
#else
            let sun1_active = has_sun1 && sun1_phase > 0.002;
            let sun2_active = has_sun2 && sun2_phase > 0.002;
#endif

            if sun1_active || sun2_active {
                for (var s = 0u; s < sun_steps; s++) {
                    let march_t = (f32(s) + 0.2 + 0.8 * jitter) * sun_step_len;
                    let dist_fade = 1.0 - smoothstep(vol.settings.w * 0.6, vol.settings.w, march_t);
#ifdef VOL_RT_OCCLUSION
                    let sample_pos = view.world_position + ray_dir * march_t;
                    if sun1_active {
                        let vis = rt_sun_vis(sample_pos, vol.sun_dir.xyz);
                        scatter = scatter + vol.sun_color.rgb * (vis * sun1_phase * sun_step_len * vol.settings.z * dist_fade);
                    }
                    if sun2_active {
                        let vis2 = rt_sun_vis(sample_pos, vol.sun2_dir.xyz);
                        scatter = scatter + vol.sun2_color.rgb * (vis2 * sun2_phase * sun_step_len * vol.settings.z * dist_fade);
                    }
#else
                    let clip_p = clip_cam + clip_ray * march_t;
                    if sun1_active {
                        let vis = screen_sun_vis_clip(clip_p, clip_sun1, march_t, vp_origin, vp_size);
                        scatter = scatter + vol.sun_color.rgb * (vis * sun1_phase * sun_step_len * vol.settings.z * dist_fade);
                    }
                    if sun2_active {
                        let vis2 = screen_sun_vis_clip(clip_p, clip_sun2, march_t, vp_origin, vp_size);
                        scatter = scatter + vol.sun2_color.rgb * (vis2 * sun2_phase * sun_step_len * vol.settings.z * dist_fade);
                    }
#endif
                }
            }
        }

        // 2. Local light cones with analytical ray-sphere chord bounds.
        let light_count = min(vol.counts.y, VOL_LIGHTS);
        for (var l = 0u; l < min(light_count, VOL_LIGHTS); l++) {
            let light = vol.lights[min(l, VOL_LIGHTS - 1u)];
            let to_c = light.pos_radius.xyz - view.world_position;
            let proj = dot(to_c, ray_dir);
            let radius = max(light.pos_radius.w, 0.1);
            let r2 = radius * radius;
            let perp_sq = dot(to_c, to_c) - proj * proj;
            if perp_sq >= r2 {
                continue;
            }
            let half_chord = sqrt(max(r2 - perp_sq, 0.0));
            let t_start = max(0.0, proj - half_chord);
            let t_end = min(scene_dist, proj + half_chord);
            if t_end <= t_start {
                continue;
            }
            let chord_len = t_end - t_start;
            let local_steps: u32 = select(4u, 3u, vol.counts.w == 1u);
            let step_len = chord_len / f32(local_steps);
            let inv_r2 = 1.0 / r2;
            let core_scale = 1.0 / max(radius * radius * 0.1764, 0.0225);

            for (var s = 0u; s < local_steps; s++) {
                let march_t = t_start + (f32(s) + 0.2 + 0.8 * jitter) * step_len;
                let p = view.world_position + ray_dir * march_t;
                let to_light = light.pos_radius.xyz - p;
                let dist_sq = dot(to_light, to_light);
                if dist_sq >= r2 {
                    continue;
                }
                let inv_d = inverseSqrt(max(dist_sq, 1e-8));
                let l_dir = to_light * inv_d;
                let edge2 = dist_sq * inv_r2;
                let win = saturate(1.0 - edge2 * edge2);
                let atten = (win * win) / (1.0 + dist_sq * core_scale);
                var cone = 1.0;
                if light.aim_cone.w > 0.0 {
                    let out_cos = dot(light.aim_cone.xyz, -l_dir);
                    cone = smoothstep(light.aim_cone.w - 0.35, light.aim_cone.w + 0.12, out_cos);
                }
                let near_fade = smoothstep(0.5, 2.2, march_t);
                let dist_fade = 1.0 - smoothstep(vol.settings.w * 0.6, vol.settings.w, march_t);
                let phase = min(hg_phase(dot(ray_dir, l_dir), 0.62), 0.85);
                scatter = scatter + light.color_strength.rgb * (atten * cone * phase * step_len * vol.settings.y * near_fade * dist_fade);
            }
        }
    }

    scatter = sanitize_hdr(min(scatter * vol.settings.x, vec3<f32>(0.15)));
    return vec4<f32>(scatter, raw_dist);
}
#endif

#ifdef VOL_COMPOSITE
@fragment
fn composite_upsample(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel_u = vec2<u32>(in.position.xy);
    if any(pixel_u < vol.bounds.xy) || any(pixel_u >= vol.bounds.zw) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let depth_size_i = vec2<i32>(textureDimensions(depth_tex));
    let depth_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), depth_size_i - vec2<i32>(1));
    let d = textureLoad(depth_tex, depth_i, 0i);
    let pixel_dist = select(min(view_distance(d), 256.0), 256.0, d <= 1e-6);

    let vp_origin = vec2<f32>(vol.bounds.xy);
    let half_max = max(vec2<i32>(textureDimensions(half_tex)) - vec2<i32>(1), vec2<i32>(0));
    let h_coord = max((in.position.xy - vp_origin - vec2<f32>(0.5)) * 0.5, vec2<f32>(0.0));
    let center = vec2<i32>(round(h_coord));
    let inv_sigma = 1.0 / max(pixel_dist * 0.035, 0.25);

    var acc = vec3<f32>(0.0);
    var w_sum = 0.0;
    var best_w = -1.0;
    var best_rgb = vec3<f32>(0.0);
    let offsets = array<vec2<i32>, 5>(
        vec2<i32>(0, 0),
        vec2<i32>(-1, 0),
        vec2<i32>(1, 0),
        vec2<i32>(0, -1),
        vec2<i32>(0, 1),
    );
    for (var k = 0u; k < 5u; k++) {
        let tap = center + offsets[k];
        let hc = clamp(tap, vec2<i32>(0), half_max);
        let s = textureLoad(half_tex, hc, 0i);
        let delta = vec2<f32>(tap) - h_coord;
        let spatial_w = exp(-dot(delta, delta) * 0.75);
        let depth_w = exp(-abs(pixel_dist - s.a) * inv_sigma);
        let w = spatial_w * depth_w;
        acc = acc + s.rgb * w;
        w_sum = w_sum + w;
        if depth_w > best_w {
            best_w = depth_w;
            best_rgb = s.rgb;
        }
    }

    let scatter = select(best_rgb, acc / max(w_sum, 1e-4), w_sum > 1e-4);
    return vec4<f32>(sanitize_hdr(scatter), 1.0);
}
#endif
