// Standalone Screen-Space Contact Shadows pass (`contact_shadows.rs`).
//
// Runs directly after `main_opaque_pass_3d` (before SSR and transparents) using
// hardware multiplicative blending (`dst.rgb *= factor`, `dst.a` untouched) so
// zero full-screen texture copies are needed and `odyssey.wgsl` stays free of
// contact-shadow raymarching registers. Unoccluded / distant / sky fragments
// `discard` immediately to avoid ROP blend traffic.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput
#import bevy_render::view::View

struct ContactShadowParams {
    // [vp_min_x, vp_min_y, vp_max_x, vp_max_y] in pixels.
    bounds: vec4<u32>,
    // xyz: normalized sun direction, w: 1.0 when active else 0.0.
    sun_dir: vec4<f32>,
    // x: indoor room weight (0.38), y: outdoor sun weight (0.85), z: linear darkening share (0.78), w: unused.
    weights: vec4<f32>,
}

@group(0) @binding(0) var depth_tex: texture_depth_2d;
@group(0) @binding(1) var normal_tex: texture_2d<f32>;
@group(0) @binding(2) var<uniform> view: View;
@group(0) @binding(3) var<uniform> cs: ContactShadowParams;

fn ign_noise(pixel_xy: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel_xy, vec2<f32>(0.06711056, 0.00583715))));
}

fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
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
    if any(pixel_u < cs.bounds.xy) || any(pixel_u >= cs.bounds.zw) {
        discard;
    }
    let depth_max = max(vec2<i32>(textureDimensions(depth_tex)) - vec2<i32>(1), vec2<i32>(0));
    let pixel_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), depth_max);
    let d = textureLoad(depth_tex, pixel_i, 0i);
    let is_persp = view.clip_from_view[3][3] < 0.5;
    let near_z = view.clip_from_view[3][2];
    // Reversed-Z perspective early reject: view_z = near_z / d > 22.0 guarantees
    // Euclidean cam_dist > 22.0, avoiding normal fetch and world reconstruction.
    if d <= 1e-6 || (is_persp && d < near_z * (1.0 / 22.0)) {
        discard;
    }

    let norm_max = max(vec2<i32>(textureDimensions(normal_tex)) - vec2<i32>(1), vec2<i32>(0));
    let norm_i = clamp(vec2<i32>(pixel_u), vec2<i32>(0), norm_max);
    let raw_n = textureLoad(normal_tex, norm_i, 0i).rgb * 2.0 - vec3<f32>(1.0);
    let has_sun = cs.sun_dir.w > 0.5;
    let light_dir = select(vec3<f32>(0.0, 1.0, 0.0), cs.sun_dir.xyz, has_sun);
    let raw_n_len2 = dot(raw_n, raw_n);
    if raw_n_len2 <= 1e-6 {
        discard;
    }
    let surf_normal = raw_n * inverseSqrt(raw_n_len2);
    if dot(surf_normal, light_dir) <= 0.05 {
        discard;
    }

    let vp_origin = vec2<f32>(cs.bounds.xy);
    let vp_size = max(vec2<f32>(cs.bounds.zw - cs.bounds.xy), vec2<f32>(1.0));
    let frame_uv = (in.position.xy - vp_origin) / vp_size;
    let world_pos = world_from_screen(frame_uv, d);

    let to_cam = view.world_position - world_pos;
    let cam_dist2 = dot(to_cam, to_cam);
    if cam_dist2 > 484.0 {
        discard;
    }

    let cam_dist = sqrt(cam_dist2);
    let dist_fade = 1.0 - smoothstep(12.0, 22.0, cam_dist);
    let origin = world_pos + surf_normal * (0.015 + cam_dist * 0.0012);
    let max_len = clamp(0.32 + cam_dist * 0.012, 0.32, 0.65);
    let temporal = cs.weights.w > 0.5;
    let steps = select(6u, 4u, temporal);
    let step_len = max_len / f32(steps);
    let inv_max_len = 1.0 / max_len;
    let jitter_xy = select(
        in.position.xy,
        in.position.xy + vec2<f32>(cs.weights.w * 5.588238),
        temporal,
    );
    let jitter = ign_noise(jitter_xy);
    let min_thick = 0.012 + cam_dist * 0.0015;
    let max_thick = 0.14 + cam_dist * 0.012;

    let vp_min_i = clamp(vec2<i32>(cs.bounds.xy), vec2<i32>(0), depth_max);
    let vp_max_i = clamp(vec2<i32>(cs.bounds.zw) - vec2<i32>(1), vp_min_i, depth_max);
    let clip_origin = view.clip_from_world * vec4<f32>(origin, 1.0);
    let clip_dir = view.clip_from_world * vec4<f32>(light_dir, 0.0);
    let clip_step = clip_dir * step_len;
    var march_t = (0.35 + 0.65 * jitter) * step_len;
    var clip_pos = clip_origin + clip_dir * march_t;

    var occluded = 0.0;
    for (var i = 0u; i < min(steps, 6u); i++) {
        if clip_pos.w <= 1e-4 {
            break;
        }
        let inv_w = 1.0 / clip_pos.w;
        let ndc_xy = clip_pos.xy * inv_w;
        if abs(ndc_xy.x) > 1.0 || abs(ndc_xy.y) > 1.0 {
            break;
        }
        let uv = vec2<f32>(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5);
        let tap = clamp(vec2<i32>(vp_origin + uv * vp_size), vp_min_i, vp_max_i);
        let occ_depth = textureLoad(depth_tex, tap, 0i);
        if occ_depth > 1e-6 {
            let ray_depth = clip_pos.z * inv_w;
            if !(is_persp && occ_depth <= ray_depth) {
                var ray_dist: f32;
                var occ_dist: f32;
                if is_persp {
                    ray_dist = near_z / max(ray_depth, 1e-9);
                    occ_dist = near_z / occ_depth;
                } else {
                    ray_dist = view_distance(ray_depth);
                    occ_dist = view_distance(occ_depth);
                }
                let delta = ray_dist - occ_dist;
                if delta > min_thick && delta < max_thick {
                    let edge_fade = smoothstep(0.0, 0.08, min(uv.x, 1.0 - uv.x))
                        * smoothstep(0.0, 0.08, min(uv.y, 1.0 - uv.y));
                    let weight = (1.0 - march_t * inv_max_len) * (1.0 - smoothstep(min_thick, max_thick, delta)) * edge_fade;
                    occluded = max(occluded, weight);
                    if occluded > 0.85 {
                        break;
                    }
                }
            }
        }
        march_t += step_len;
        clip_pos += clip_step;
    }

    if occluded <= 0.001 {
        discard;
    }

    let cs_weight = select(cs.weights.x, cs.weights.y, has_sun);
    let raw_cs = 1.0 - occluded * 0.36 * dist_fade;
    let contact_vis = mix(1.0, raw_cs, cs_weight);
    let factor = mix(1.0, contact_vis, cs.weights.z);
    return vec4<f32>(factor, factor, factor, 1.0);
}
