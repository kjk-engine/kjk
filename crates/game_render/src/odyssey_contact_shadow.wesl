// The screen-space contact shadow. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::odyssey_bindings::{lights, shadows, TEMPORAL_AA_BIT};
import kjk::odyssey_helpers::{ign_noise, view_distance};

// Fast 6-step screen-space contact shadow raymarch using linear clip-space
// stepping (single matmul outside the loop). Temporal IGN phase jitter is
// gated on `TEMPORAL_AA_BIT` so TAA/DLSS/FSR integrate it smoothly without
// causing frame-to-frame stipple shimmer under non-temporal MSAA.
fn screen_contact_shadow(
    world_pos: vec3<f32>,
    surf_normal: vec3<f32>,
    light_dir: vec3<f32>,
    pixel_xy: vec2<f32>,
) -> f32 {
@if(DEPTH_PREPASS) {
    let cam_vec = view.world_position - world_pos;
    let cam_dist_sq = dot(cam_vec, cam_vec);
    let ndotl = dot(surf_normal, light_dir);
    if cam_dist_sq > 484.0 || ndotl <= 0.15 {
        return 1.0;
    }
    let cam_dist = sqrt(cam_dist_sq);
    let dist_fade = 1.0 - smoothstep(12.0, 22.0, cam_dist);
    let grazing_fade = smoothstep(0.15, 0.25, ndotl);
    // Ramp up the normal offset and minimum thickness near grazing light angles
    // (ndotl < 0.5) so faceted low-poly surfaces (such as character cheeks) do
    // not self-intersect into periodic IGN halftone dots, while keeping 1.0x
    // precision for non-grazing surfaces (feet on floors, props on tables).
    let grazing_t = 1.0 - smoothstep(0.25, 0.5, ndotl);
    let slope_scale = mix(1.0, 1.0 / max(ndotl, 0.2), grazing_t);
    let origin = world_pos + surf_normal * ((0.015 + cam_dist * 0.0012) * slope_scale);
    let max_len = clamp(0.32 + cam_dist * 0.012, 0.32, 0.65);
    let temporal_phase = select(
        0.0,
        f32(globals.frame_count & 63u),
        (lights.enhanced & TEMPORAL_AA_BIT) != 0u,
    );
@if(SS_OPT) {
    // The march takes 6 steps up to about 12 metres, 4 up to about 16 and 3
    // beyond. The shadow fades out from 12 metres, so the fewer steps fall
    // where it is already fading. Each switch is spread over 4 metres by a
    // second noise, so no band shows where the count changes.
    let step_lod = cam_dist + (ign_noise(pixel_xy, temporal_phase + 3.0) - 0.5) * 4.0;
    let base_steps: u32 = select(select(6u, 4u, step_lod > 12.0), 3u, step_lod > 16.0);
    let cs_steps: u32 = select(base_steps, 3u, shadows.low != 0u);
} @else {
    let cs_steps: u32 = select(6u, 3u, shadows.low != 0u);
}
    let step_len = max_len / f32(cs_steps);
    let jitter = ign_noise(pixel_xy, temporal_phase);
    let min_thick = (0.012 + cam_dist * 0.0015) * slope_scale;
    let max_thick = max(0.14 + cam_dist * 0.012, min_thick + 0.04);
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
    return 1.0 - occluded * 0.36 * dist_fade * grazing_fade;
} @else {
    return 1.0;
}
}
