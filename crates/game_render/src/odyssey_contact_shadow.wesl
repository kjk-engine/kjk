// The screen-space contact shadow. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::odyssey_bindings::{CHAR_SELF_SHADOW_BIT, lights, shadows};
import kjk::odyssey_helpers::{ign_noise, view_distance};

// Fast 6-step temporally jittered screen-space contact shadow raymarch using
// linear clip-space stepping (single matmul outside the loop).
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
    let portrait_cs = (lights.enhanced & CHAR_SELF_SHADOW_BIT) != 0u && cam_dist < 3.0;
    let origin_off = select(0.015 + cam_dist * 0.0012, 0.003 + cam_dist * 0.0015, portrait_cs);
    let origin = world_pos + surf_normal * origin_off;
    let max_len = select(
        clamp(0.32 + cam_dist * 0.012, 0.32, 0.65),
        clamp(0.08 + cam_dist * 0.06, 0.08, 0.35),
        portrait_cs,
    );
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
    let min_thick = select(0.012 + cam_dist * 0.0015, 0.003 + cam_dist * 0.0015, portrait_cs);
    let max_thick = select(0.14 + cam_dist * 0.012, 0.06 + cam_dist * 0.025, portrait_cs);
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
    // The shadow fades out where the light only grazes the surface. Without the
    // fade, a line shows across a neck where the surface turns from the light.
    let graze_fade = select(1.0, smoothstep(0.05, 0.45, dot(surf_normal, light_dir)), portrait_cs);
    return 1.0 - occluded * 0.36 * dist_fade * graze_fade;
} @else {
    return 1.0;
}
}
