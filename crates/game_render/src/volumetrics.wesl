// Volumetric Fog, Sun Light Shafts & Local Fitted/Saber Light Cones (`volumetrics.rs`).
//
// Two-pass half-resolution bilateral pipeline:
// 1. `VOL_MARCH` (`march_half`): Marches sun shafts and ray-sphere-culled local lights at half resolution
//    into `Rgba16Float` (rgb = linear in-scattered light, a = linear pixel distance).
// 2. `VOL_COMPOSITE` (`composite_upsample`): Depth-aware bilateral upsample with hardware additive blend
//    directly onto the HDR view target (zero full-screen copy overhead).

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_render::view::View;

@if(VOL_RT_OCCLUSION) enable wgpu_ray_query;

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

// One flat sheet of sunlight (`[[light_sheet]]`).
struct LightSheet {
    // Two broad sides, then two narrow ones. xyz: inward normal, w: offset.
    planes: array<vec4<f32>, 4>,
    // xyz: the way of the light, w: where the sheet starts along it.
    way: vec4<f32>,
    // rgb: light for each metre of a ray inside, w: length.
    light: vec4<f32>,
    // x: how fast the long edges soften, for each metre, y: the share of the
    // length where the fading starts, z: how much brighter toward the source.
    shape: vec4<f32>,
}

const VOL_SHEETS: u32 = 64u;

struct VolumetricUniform {
    // [vp_min_x, vp_min_y, vp_max_x, vp_max_y] in pixels.
    bounds: vec4<u32>,
    // xyz: dir toward sun 1, w: 1.0 if active else 0.0.
    sun_dir: vec4<f32>,
    // rgb: linear sun 1 color, w: 1.0 when the sky draws the suns' glow itself.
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
    // x: sheet count.
    sheet_counts: vec4<u32>,
    sheets: array<LightSheet, 64>,
}

@if(VOL_MARCH) {
@group(0) @binding(0) var depth_tex: texture_depth_2d;
@group(0) @binding(1) var<uniform> view: View;
@group(0) @binding(2) var<uniform> vol: VolumetricUniform;
@if(VOL_RT_OCCLUSION) {
@group(0) @binding(3) var scene_rays: acceleration_structure;
}
} @else {
@group(0) @binding(0) var half_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var<uniform> view: View;
@group(0) @binding(3) var<uniform> vol: VolumetricUniform;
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

@if(VOL_MARCH) {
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
    let inv_d = inverseSqrt(denom);
    return ((1.0 - g2) * (1.0 / (4.0 * PI))) * inv_d * inv_d * inv_d;
}

@if(VOL_RT_OCCLUSION) {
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
} @else {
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
}

// The part of the ray inside each sheet, found from its planes. The edges
// soften on the way, as the sun is a disc and not a point.
fn sheet_light(ray_dir: vec3<f32>, scene_dist: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let eye = view.world_position;
    for (var i = 0u; i < min(vol.sheet_counts.x, VOL_SHEETS); i++) {
        var near = 0.0;
        var far = scene_dist;
        for (var j = 0u; j < 4u; j++) {
            let plane = vol.sheets[i].planes[j];
            let slope = dot(plane.xyz, ray_dir);
            let height = dot(plane.xyz, eye) + plane.w;
            let safe = select(-1.0, 1.0, slope >= 0.0) * max(abs(slope), 1e-6);
            let cross_at = -height / safe;
            near = select(near, max(near, cross_at), slope >= 0.0);
            far = select(min(far, cross_at), far, slope >= 0.0);
        }
        if far <= near {
            continue;
        }
        let way = vol.sheets[i].way;
        let light = vol.sheets[i].light;
        let shape = vol.sheets[i].shape;
        let slope = dot(way.xyz, ray_dir);
        let from_start = dot(way.xyz, eye) - way.w;
        let safe = select(-1.0, 1.0, slope >= 0.0) * max(abs(slope), 1e-6);
        let at_start = -from_start / safe;
        let at_end = (light.w - from_start) / safe;
        near = max(near, min(at_start, at_end));
        far = min(far, max(at_start, at_end));
        if far <= near {
            continue;
        }
        let middle = 0.5 * (near + far);
        let along = from_start + slope * middle;
        let p = eye + ray_dir * middle;
        let below = dot(vol.sheets[i].planes[0], vec4<f32>(p, 1.0));
        let above = dot(vol.sheets[i].planes[1], vec4<f32>(p, 1.0));
        let edge = min(below, above) / (0.5 * max(below + above, 1e-4));
        let soft = mix(edge, 1.0, exp2(-shape.x * along)) * smoothstep(0.0, 0.25, edge + 0.05);
        let fade = 1.0 - smoothstep(shape.y, 1.0, along / light.w);
        let toward = max(-slope, 0.0);
        sum += light.rgb * ((far - near) * soft * fade * (1.0 + shape.z * toward * toward * toward));
    }
    return sum;
}

@fragment
fn march_half(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let vp_origin = vec2<f32>(vol.bounds.xy);
    let vp_size = max(vec2<f32>(vol.bounds.zw - vol.bounds.xy), vec2<f32>(1.0));
    let frame_uv = clamp(in.uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let full_px = clamp(
        vec2<u32>(vp_origin + frame_uv * vp_size),
        vol.bounds.xy,
        max(vol.bounds.zw, vol.bounds.xy + vec2<u32>(1u)) - vec2<u32>(1u),
    );
    let depth_size_i = vec2<i32>(textureDimensions(depth_tex));
    let depth_i = clamp(vec2<i32>(full_px), vec2<i32>(0), depth_size_i - vec2<i32>(1));
    let d = textureLoad(depth_tex, depth_i, 0i);

    let raw_dist = select(min(view_distance(d), 256.0), 256.0, d <= 1e-6);
@if(VOL_RT_OCCLUSION) {
    let is_sky = d <= 1e-6;
} @else {
    let is_sky = d <= 1e-6 || raw_dist > SKY_MESH_CUTOFF;
}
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
            scatter = scatter + vol.sun_color.rgb * (pow(max(sun1_cos, 0.0), 10.0) * 0.08 * (1.0 - vol.sun_color.w));
        }
        if has_sun2 {
            scatter = scatter + vol.sun2_color.rgb * (pow(max(sun2_cos, 0.0), 10.0) * 0.08 * (1.0 - vol.sun_color.w));
        }
    } else {
        let jitter = ign_noise(in.position.xy, f32(vol.counts.x & 63u));

        // 1. Directional sun shafts (only along rays oriented within the forward phase lobe).
        if (has_sun1 && sun1_phase > 0.002) || (has_sun2 && sun2_phase > 0.002) {
            let sun_steps: u32 = select(8u, 5u, vol.counts.w == 1u);
            let sun_step_len = scene_dist / f32(sun_steps);
@if(!VOL_RT_OCCLUSION) {
            let clip_cam = view.clip_from_world * vec4<f32>(view.world_position, 1.0);
            let clip_ray = view.clip_from_world * vec4<f32>(ray_dir, 0.0);
            let clip_sun1 = select(vec4<f32>(0.0), view.clip_from_world * vec4<f32>(vol.sun_dir.xyz, 0.0), has_sun1 && sun1_phase > 0.002);
            let clip_sun2 = select(vec4<f32>(0.0), view.clip_from_world * vec4<f32>(vol.sun2_dir.xyz, 0.0), has_sun2 && sun2_phase > 0.002);
            let sun1_active = has_sun1 && sun1_phase > 0.002
                && !screen_sun_wall_blocked(scene_dist, ray_dir, vol.sun_dir.xyz, clip_sun1, vp_origin, vp_size);
            let sun2_active = has_sun2 && sun2_phase > 0.002
                && !screen_sun_wall_blocked(scene_dist, ray_dir, vol.sun2_dir.xyz, clip_sun2, vp_origin, vp_size);
} @else {
            let sun1_active = has_sun1 && sun1_phase > 0.002;
            let sun2_active = has_sun2 && sun2_phase > 0.002;
}

            if sun1_active || sun2_active {
                for (var s = 0u; s < sun_steps; s++) {
                    let march_t = (f32(s) + 0.2 + 0.8 * jitter) * sun_step_len;
                    let dist_fade = 1.0 - smoothstep(vol.settings.w * 0.6, vol.settings.w, march_t);
@if(VOL_RT_OCCLUSION) {
                    let sample_pos = view.world_position + ray_dir * march_t;
                    if sun1_active {
                        let vis = rt_sun_vis(sample_pos, vol.sun_dir.xyz);
                        scatter = scatter + vol.sun_color.rgb * (vis * sun1_phase * sun_step_len * vol.settings.z * dist_fade);
                    }
                    if sun2_active {
                        let vis2 = rt_sun_vis(sample_pos, vol.sun2_dir.xyz);
                        scatter = scatter + vol.sun2_color.rgb * (vis2 * sun2_phase * sun_step_len * vol.settings.z * dist_fade);
                    }
} @else {
                    let clip_p = clip_cam + clip_ray * march_t;
                    if sun1_active {
                        let vis = screen_sun_vis_clip(clip_p, clip_sun1, march_t, vp_origin, vp_size);
                        scatter = scatter + vol.sun_color.rgb * (vis * sun1_phase * sun_step_len * vol.settings.z * dist_fade);
                    }
                    if sun2_active {
                        let vis2 = screen_sun_vis_clip(clip_p, clip_sun2, march_t, vp_origin, vp_size);
                        scatter = scatter + vol.sun2_color.rgb * (vis2 * sun2_phase * sun_step_len * vol.settings.z * dist_fade);
                    }
}
                }
            }
        }

        // 2. Local light cones with analytical ray-sphere chord bounds.
        // CPU precomputes `pos_radius.xyz = light_pos - cam_pos` and
        // `color_strength.w = dot(to_c, to_c) - r^2` so missed lights reject
        // with one dot product and one FMA before reading color/cone fields.
        let light_count = min(vol.counts.y, VOL_LIGHTS);
        for (var l = 0u; l < min(light_count, VOL_LIGHTS); l++) {
            let pr = vol.lights[min(l, VOL_LIGHTS - 1u)].pos_radius;
            let to_c = pr.xyz;
            let radius = pr.w;
            let c2_minus_r2 = vol.lights[min(l, VOL_LIGHTS - 1u)].color_strength.w;
@if(SS_OPT) {
            // CPU sorts lights by front-of-sphere distance `|to_c| - radius` ascending.
            // `c2_minus_r2 >= scene_dist * (scene_dist + 2 * radius)` is algebraically
            // equivalent to `|to_c| - radius >= scene_dist`, so no remaining light can
            // intersect `[0, scene_dist]` along any ray.
            if c2_minus_r2 >= scene_dist * (scene_dist + 2.0 * radius) {
                break;
            }
}
            let proj = dot(to_c, ray_dir);
            if proj + radius <= 0.5 || proj - radius >= scene_dist {
                continue;
            }
            let disc = proj * proj - c2_minus_r2;
            if disc <= 0.0 {
                continue;
            }
            let half_chord = sqrt(disc);
            let t_start = max(0.0, proj - half_chord);
            let t_end = min(scene_dist, proj + half_chord);
            if t_end <= max(t_start, 0.5) {
                continue;
            }
            let chord_len = t_end - t_start;
            let local_steps: u32 = select(4u, 3u, vol.counts.w == 1u);
            let step_len = chord_len / f32(local_steps);
            let local_step_scale = step_len * vol.settings.y;
            let r2 = radius * radius;
            let perp_sq = max(r2 - disc, 0.0);
            let inv_r2 = 1.0 / r2;
            let core_scale = 1.0 / max(r2 * 0.1764, 0.0225);
            let color = vol.lights[min(l, VOL_LIGHTS - 1u)].color_strength.rgb;
            let aim_cone = vol.lights[min(l, VOL_LIGHTS - 1u)].aim_cone;
            let has_cone = aim_cone.w > 0.0;
            let aim_dot_c = select(0.0, dot(aim_cone.xyz, -to_c), has_cone);
            let aim_dot_ray = select(0.0, dot(aim_cone.xyz, ray_dir), has_cone);
            let cone_lo = aim_cone.w - 0.35;
            let cone_hi = aim_cone.w + 0.12;
            let fade_lo = vol.settings.w * 0.6;
            let fade_hi = vol.settings.w;

            var acc_w = 0.0;
            for (var s = 0u; s < local_steps; s++) {
                let march_t = t_start + (f32(s) + 0.2 + 0.8 * jitter) * step_len;
                let dt = proj - march_t;
                let dist_sq = perp_sq + dt * dt;
                let inv_d = inverseSqrt(max(dist_sq, 1e-8));
                let edge2 = dist_sq * inv_r2;
                let win = saturate(1.0 - edge2 * edge2);
                let atten = (win * win) / (1.0 + dist_sq * core_scale);
                var cone = 1.0;
                if has_cone {
                    let out_cos = (aim_dot_c + aim_dot_ray * march_t) * inv_d;
                    cone = smoothstep(cone_lo, cone_hi, out_cos);
                }
                let near_fade = smoothstep(0.5, 2.2, march_t);
                let dist_fade = 1.0 - smoothstep(fade_lo, fade_hi, march_t);
                let phase = min(hg_phase(dt * inv_d, 0.62), 0.85);
                acc_w += atten * cone * phase * near_fade * dist_fade;
            }
            scatter = scatter + color * (acc_w * local_step_scale);
        }
    }

    scatter += sheet_light(ray_dir, scene_dist);
    scatter = sanitize_hdr(min(scatter * vol.settings.x, vec3<f32>(0.15)));
    return vec4<f32>(scatter, raw_dist);
}
}

@if(VOL_COMPOSITE) {
@fragment
fn composite_upsample(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel_u = vec2<u32>(in.position.xy);
    if any(pixel_u < vol.bounds.xy) || any(pixel_u >= vol.bounds.zw) {
        if vol.counts.z == 0u {
            discard;
        }
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    let vp_origin = vec2<f32>(vol.bounds.xy);
    let vp_size = max(vec2<f32>(vol.bounds.zw - vol.bounds.xy), vec2<f32>(1.0));
    let half_dims = vec2<f32>(textureDimensions(half_tex));
    let half_max = max(vec2<i32>(textureDimensions(half_tex)) - vec2<i32>(1), vec2<i32>(0));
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

    // Fast skip when all 4 neighbors have negligible in-scattered light:
    // avoids full-res depth fetch, bilateral math, and additive HDR blend RMW.
    let sum_rgb = s00.rgb + s10.rgb + s01.rgb + s11.rgb;
    if max(sum_rgb.r, max(sum_rgb.g, sum_rgb.b)) <= 1e-5 {
        if vol.counts.z == 0u {
            discard;
        }
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    // Smooth-region fast path: when all 4 half-res neighbors agree within 0.0015
    // linear (~0.4/255), every convex bilateral combination yields the same color,
    // so skip the full-res depth fetch and 4x exp2 bilateral weights.
    let min_c = min(min(s00.rgb, s10.rgb), min(s01.rgb, s11.rgb));
    let max_c = max(max(s00.rgb, s10.rgb), max(s01.rgb, s11.rgb));
    let diff_c = max_c - min_c;
    if max(diff_c.r, max(diff_c.g, diff_c.b)) < 0.0015 {
        let top_c = mix(s00.rgb, s10.rgb, f.x);
        let bot_c = mix(s01.rgb, s11.rgb, f.x);
        return vec4<f32>(sanitize_hdr(mix(top_c, bot_c, f.y)), 1.0);
    }

    let depth_size_i = vec2<i32>(textureDimensions(depth_tex));
    let depth_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), depth_size_i - vec2<i32>(1));
    let d = textureLoad(depth_tex, depth_i, 0i);
    let pixel_dist = select(min(view_distance(d), 256.0), 256.0, d <= 1e-6);
    let neg_inv_sigma_log2 = -1.44269504 / max(pixel_dist * 0.035, 0.25);

    let dw00 = exp2(abs(pixel_dist - s00.a) * neg_inv_sigma_log2);
    let dw10 = exp2(abs(pixel_dist - s10.a) * neg_inv_sigma_log2);
    let dw01 = exp2(abs(pixel_dist - s01.a) * neg_inv_sigma_log2);
    let dw11 = exp2(abs(pixel_dist - s11.a) * neg_inv_sigma_log2);

    let fx1 = 1.0 - f.x;
    let fy1 = 1.0 - f.y;
    let w00 = (fx1 * fy1) * dw00;
    let w10 = (f.x * fy1) * dw10;
    let w01 = (fx1 * f.y) * dw01;
    let w11 = (f.x * f.y) * dw11;

    let w_sum = w00 + w10 + w01 + w11;
    var best_rgb = s00.rgb;
    var best_w = dw00;
    if dw10 > best_w {
        best_w = dw10;
        best_rgb = s10.rgb;
    }
    if dw01 > best_w {
        best_w = dw01;
        best_rgb = s01.rgb;
    }
    if dw11 > best_w {
        best_rgb = s11.rgb;
    }
    let acc = s00.rgb * w00 + s10.rgb * w10 + s01.rgb * w01 + s11.rgb * w11;
    let scatter = select(best_rgb, acc / max(w_sum, 1e-4), w_sum > 1e-4);
    return vec4<f32>(sanitize_hdr(scatter), 1.0);
}
}
