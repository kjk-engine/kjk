// Ambient occlusion over the frame the scene camera draws
// (`ambient_occlusion`). Three compute passes, one after another, each built
// from this file with its own shader def.
//
// These are Bevy 0.20.1's own passes (`bevy_pbr/src/ssao/`, MIT or Apache
// 2.0): `preprocess_depth.wesl` as DEPTH_PASS, `ssao.wesl` as
// OCCLUSION_PASS and `spatial_denoise.wesl` as DENOISE_PASS. The occlusion
// is Bevy's visibility bitmask method, which is based on Intel's XeGTAO.
//
// Two things are changed. The first is the size of the frame. Bevy measures
// a place on the frame by the view's size (`view.viewport`), which is the
// window's. Under an upscaler the camera draws a smaller frame
// (`view.main_pass_viewport`), in the top left corner of the window-sized
// depth and normal textures. So Bevy's passes worked out each pixel's place
// in the room as if the frame filled the window, and the occlusion came out
// wrong. They also ran over the whole window. Here a place on the frame is
// measured on the drawn frame's size, and a texture is read by its own size
// (`textureDimensions`). At the window's size the three sizes are the same.
// The passes also run over the drawn frame only. The second change is how a
// span of the horizon is counted (`updateSectors`).
//
// The occlusion pass also leaves the sky unoccluded, fades the occlusion out
// between 48 and 65 metres from the camera, and works out a point's place
// in the room exactly under a perspective projection
// (`reconstruct_view_space_position`).

import bevy_render::view::View;
import bevy_render::globals::Globals;
import bevy_render::maths::{PI, HALF_PI, fast_acos};

@group(1) @binding(0) var point_clamp_sampler: sampler;
@group(1) @binding(1) var linear_clamp_sampler: sampler;
@group(1) @binding(2) var<uniform> view: View;

// The size of the frame drawn this frame, smaller than the window's under
// an upscaler.
fn drawn() -> vec2<f32> {
    return view.main_pass_viewport.zw;
}

// Whether a pixel lies outside the frame drawn this frame.
fn outside(pixel: vec2<i32>) -> bool {
    return any(vec2<f32>(pixel) >= drawn());
}

@if(DEPTH_PASS) {
// The depth as 5 levels of detail. Each level holds a weighted average of
// 4 depths of the level before.

@group(0) @binding(0) var input_depth: texture_depth_2d;
@if(USE_R16FLOAT) {
@group(0) @binding(1) var preprocessed_depth_mip0: texture_storage_2d<r16float, write>;
@group(0) @binding(2) var preprocessed_depth_mip1: texture_storage_2d<r16float, write>;
@group(0) @binding(3) var preprocessed_depth_mip2: texture_storage_2d<r16float, write>;
@group(0) @binding(4) var preprocessed_depth_mip3: texture_storage_2d<r16float, write>;
@group(0) @binding(5) var preprocessed_depth_mip4: texture_storage_2d<r16float, write>;
} @else {
@group(0) @binding(1) var preprocessed_depth_mip0: texture_storage_2d<r32float, write>;
@group(0) @binding(2) var preprocessed_depth_mip1: texture_storage_2d<r32float, write>;
@group(0) @binding(3) var preprocessed_depth_mip2: texture_storage_2d<r32float, write>;
@group(0) @binding(4) var preprocessed_depth_mip3: texture_storage_2d<r32float, write>;
@group(0) @binding(5) var preprocessed_depth_mip4: texture_storage_2d<r32float, write>;
}

fn weighted_average(depth0: f32, depth1: f32, depth2: f32, depth3: f32) -> f32 {
@if(SS_OPT) {
    if depth0 == depth1 && depth0 == depth2 && depth0 == depth3 {
        return depth0;
    }
}
    let depth_range_scale_factor = 0.75;
    let effect_radius = depth_range_scale_factor * 0.5 * 1.457;
    let falloff_range = 0.615 * effect_radius;
    let falloff_from = effect_radius * (1.0 - 0.615);
    let falloff_mul = -1.0 / falloff_range;
    let falloff_add = falloff_from / falloff_range + 1.0;

    let min_depth = min(min(depth0, depth1), min(depth2, depth3));
    let weight0 = saturate((depth0 - min_depth) * falloff_mul + falloff_add);
    let weight1 = saturate((depth1 - min_depth) * falloff_mul + falloff_add);
    let weight2 = saturate((depth2 - min_depth) * falloff_mul + falloff_add);
    let weight3 = saturate((depth3 - min_depth) * falloff_mul + falloff_add);
    let weight_total = weight0 + weight1 + weight2 + weight3;

    return ((weight0 * depth0) + (weight1 * depth1) + (weight2 * depth2) + (weight3 * depth3)) / weight_total;
}

var<workgroup> previous_mip_depth: array<array<f32, 8>, 8>;

@compute
@workgroup_size(8, 8, 1)
fn preprocess_depth(@builtin(global_invocation_id) global_id: vec3<u32>, @builtin(local_invocation_id) local_id: vec3<u32>) {
    let base_coordinates = vec2<i32>(global_id.xy);

    let pixel_coordinates0 = base_coordinates * 2i;
    let pixel_coordinates1 = pixel_coordinates0 + vec2<i32>(1i, 0i);
    let pixel_coordinates2 = pixel_coordinates0 + vec2<i32>(0i, 1i);
    let pixel_coordinates3 = pixel_coordinates0 + vec2<i32>(1i, 1i);
    // Changed from Bevy: the depth texture's own size.
    let depths_uv = (vec2<f32>(pixel_coordinates0) + view.viewport.xy) / vec2<f32>(textureDimensions(input_depth));
    let depths = textureGather(input_depth, point_clamp_sampler, depths_uv, vec2<i32>(1i, 1i));
    textureStore(preprocessed_depth_mip0, pixel_coordinates0, vec4<f32>(depths.w, 0.0, 0.0, 0.0));
    textureStore(preprocessed_depth_mip0, pixel_coordinates1, vec4<f32>(depths.z, 0.0, 0.0, 0.0));
    textureStore(preprocessed_depth_mip0, pixel_coordinates2, vec4<f32>(depths.x, 0.0, 0.0, 0.0));
    textureStore(preprocessed_depth_mip0, pixel_coordinates3, vec4<f32>(depths.y, 0.0, 0.0, 0.0));

    let depth_mip1 = weighted_average(depths.w, depths.z, depths.x, depths.y);
    textureStore(preprocessed_depth_mip1, base_coordinates, vec4<f32>(depth_mip1, 0.0, 0.0, 0.0));
    previous_mip_depth[local_id.x][local_id.y] = depth_mip1;

    workgroupBarrier();

    if all(local_id.xy % vec2<u32>(2u) == vec2<u32>(0u)) {
        let depth0 = previous_mip_depth[local_id.x + 0u][local_id.y + 0u];
        let depth1 = previous_mip_depth[local_id.x + 1u][local_id.y + 0u];
        let depth2 = previous_mip_depth[local_id.x + 0u][local_id.y + 1u];
        let depth3 = previous_mip_depth[local_id.x + 1u][local_id.y + 1u];
        let depth_mip2 = weighted_average(depth0, depth1, depth2, depth3);
        textureStore(preprocessed_depth_mip2, base_coordinates / 2i, vec4<f32>(depth_mip2, 0.0, 0.0, 0.0));
        previous_mip_depth[local_id.x][local_id.y] = depth_mip2;
    }

    workgroupBarrier();

    if all(local_id.xy % vec2<u32>(4u) == vec2<u32>(0u)) {
        let depth0 = previous_mip_depth[local_id.x + 0u][local_id.y + 0u];
        let depth1 = previous_mip_depth[local_id.x + 2u][local_id.y + 0u];
        let depth2 = previous_mip_depth[local_id.x + 0u][local_id.y + 2u];
        let depth3 = previous_mip_depth[local_id.x + 2u][local_id.y + 2u];
        let depth_mip3 = weighted_average(depth0, depth1, depth2, depth3);
        textureStore(preprocessed_depth_mip3, base_coordinates / 4i, vec4<f32>(depth_mip3, 0.0, 0.0, 0.0));
        previous_mip_depth[local_id.x][local_id.y] = depth_mip3;
    }

    workgroupBarrier();

    if all(local_id.xy % vec2<u32>(8u) == vec2<u32>(0u)) {
        let depth0 = previous_mip_depth[local_id.x + 0u][local_id.y + 0u];
        let depth1 = previous_mip_depth[local_id.x + 4u][local_id.y + 0u];
        let depth2 = previous_mip_depth[local_id.x + 0u][local_id.y + 4u];
        let depth3 = previous_mip_depth[local_id.x + 4u][local_id.y + 4u];
        let depth_mip4 = weighted_average(depth0, depth1, depth2, depth3);
        textureStore(preprocessed_depth_mip4, base_coordinates / 8i, vec4<f32>(depth_mip4, 0.0, 0.0, 0.0));
    }
}
}

@if(OCCLUSION_PASS) {
// The occlusion of each pixel, from the depth's levels and the normals.

@group(0) @binding(0) var preprocessed_depth: texture_2d<f32>;
@group(0) @binding(1) var normals: texture_2d<f32>;
@group(0) @binding(2) var hilbert_index_lut: texture_2d<u32>;
@if(USE_R16FLOAT) {
@group(0) @binding(3) var ambient_occlusion: texture_storage_2d<r16float, write>;
} @else {
@group(0) @binding(3) var ambient_occlusion: texture_storage_2d<r32float, write>;
}
@group(0) @binding(4) var depth_differences: texture_storage_2d<r32uint, write>;
@group(0) @binding(5) var<uniform> globals: Globals;
struct SsaoSettings {
    radius: f32,
    thickness: f32,
}
@group(0) @binding(6) var<uniform> settings: SsaoSettings;

fn load_noise(pixel_coordinates: vec2<i32>) -> vec2<f32> {
    var index = textureLoad(hilbert_index_lut, pixel_coordinates % 64, 0).r;

@if(TEMPORAL_JITTER) {
    index += 288u * (globals.frame_count % 64u);
}

    return fract(0.5 + f32(index) * vec2<f32>(0.75487766624669276005, 0.5698402909980532659114));
}

// Changed from Bevy: a place on the drawn frame (0 to 1 over its size) as
// a place in a texture of the window's size. It stays half a
// texel inside the drawn frame, so a filtered read takes nothing from
// outside it.
fn in_texture(uv: vec2<f32>, texels: vec2<f32>) -> vec2<f32> {
    let size = drawn();
    let kept = clamp(uv, 0.5 / size, 1.0 - 0.5 / size);
    return kept * size / texels;
}

fn store_depth_edges(
    pixel_coordinates: vec2<i32>,
    depth_center: f32,
    depth_left: f32,
    depth_right: f32,
    depth_top: f32,
    depth_bottom: f32,
) {
@if(SS_OPT) {
    if depth_center <= 1e-6 {
        textureStore(depth_differences, pixel_coordinates, vec4<u32>(0u));
        return;
    }
}
    var edge_info = vec4<f32>(depth_left, depth_right, depth_top, depth_bottom) - depth_center;
    let slope_left_right = (edge_info.y - edge_info.x) * 0.5;
    let slope_top_bottom = (edge_info.w - edge_info.z) * 0.5;
    let edge_info_slope_adjusted = edge_info + vec4<f32>(slope_left_right, -slope_left_right, slope_top_bottom, -slope_top_bottom);
    edge_info = min(abs(edge_info), abs(edge_info_slope_adjusted));
    let bias = 0.25;
    let scale = depth_center * 0.011;
    edge_info = saturate((1.0 + bias) - edge_info / scale);

    let edge_info_packed = vec4<u32>(pack4x8unorm(edge_info), 0u, 0u, 0u);
    textureStore(depth_differences, pixel_coordinates, edge_info_packed);
}

fn calculate_neighboring_depth_differences(pixel_coordinates: vec2<i32>) -> f32 {
    // Changed from Bevy: the texture's own size.
    let uv = vec2<f32>(pixel_coordinates) / vec2<f32>(textureDimensions(preprocessed_depth, 0));
    let depths_upper_left = textureGather(0, preprocessed_depth, point_clamp_sampler, uv);
    let depths_bottom_right = textureGather(0, preprocessed_depth, point_clamp_sampler, uv, vec2<i32>(1i, 1i));
    let depth_center = depths_upper_left.y;
    store_depth_edges(
        pixel_coordinates,
        depth_center,
        depths_upper_left.x,
        depths_bottom_right.z,
        depths_upper_left.z,
        depths_bottom_right.x,
    );
    return depth_center;
}

fn calculate_pair_depth_differences(left_px: vec2<i32>, right_px: vec2<i32>, has_right: bool) -> vec2<f32> {
    let inv_dims = vec2<f32>(1.0) / vec2<f32>(textureDimensions(preprocessed_depth, 0));
    let uv = vec2<f32>(left_px) * inv_dims;
    let ul0 = textureGather(0, preprocessed_depth, point_clamp_sampler, uv);
    let br0 = textureGather(0, preprocessed_depth, point_clamp_sampler, uv, vec2<i32>(1i, 1i));
    let left_depth = ul0.y;
    let right_depth = br0.z;
    store_depth_edges(left_px, left_depth, ul0.x, right_depth, ul0.z, br0.x);
    if has_right {
        let ur1 = textureGather(0, preprocessed_depth, point_clamp_sampler, uv, vec2<i32>(2i, 0i));
        store_depth_edges(right_px, right_depth, left_depth, ur1.y, ur1.w, br0.y);
    }
    return vec2<f32>(left_depth, right_depth);
}

@if(QUARTER_RES_CHECKER) {
fn calculate_quad_depth_differences(tl_px: vec2<i32>, has_r: bool, has_b: bool) -> vec4<f32> {
    let inv_dims = vec2<f32>(1.0) / vec2<f32>(textureDimensions(preprocessed_depth, 0));
    let uv = vec2<f32>(tl_px) * inv_dims;
    let ul0 = textureGather(0, preprocessed_depth, point_clamp_sampler, uv);
    let ur1 = textureGather(0, preprocessed_depth, point_clamp_sampler, uv, vec2<i32>(2i, 0i));
    let bl0 = textureGather(0, preprocessed_depth, point_clamp_sampler, uv, vec2<i32>(0i, 2i));
    let br1 = textureGather(0, preprocessed_depth, point_clamp_sampler, uv, vec2<i32>(2i, 2i));
    let d_tl = ul0.y;
    let d_tr = ur1.x;
    let d_bl = bl0.z;
    let d_br = br1.w;
    store_depth_edges(tl_px, d_tl, ul0.x, d_tr, ul0.z, d_bl);
    if has_r {
        store_depth_edges(tl_px + vec2<i32>(1i, 0i), d_tr, d_tl, ur1.y, ur1.w, d_br);
    }
    if has_b {
        store_depth_edges(tl_px + vec2<i32>(0i, 1i), d_bl, bl0.w, d_br, d_tl, bl0.y);
    }
    if has_r && has_b {
        store_depth_edges(tl_px + vec2<i32>(1i, 1i), d_br, d_bl, br1.z, d_tr, br1.x);
    }
    return vec4<f32>(d_tl, d_tr, d_bl, d_br);
}
}

fn load_normal_view_space_px(pixel_coordinates: vec2<i32>) -> vec3<f32> {
    // As in Bevy 0.20, the normals are read at the view's offset in the texture.
    let max_px = vec2<i32>(textureDimensions(normals, 0)) - vec2<i32>(1);
    let at_px = clamp(pixel_coordinates + vec2<i32>(view.viewport.xy), vec2<i32>(0), max_px);
    var world_normal = textureLoad(normals, at_px, 0).xyz;
    world_normal = (world_normal * 2.0) - 1.0;
    let view_from_world = mat3x3<f32>(
        view.view_from_world[0].xyz,
        view.view_from_world[1].xyz,
        view.view_from_world[2].xyz,
    );
    return view_from_world * world_normal;
}

fn reconstruct_view_space_position(depth: f32, uv: vec2<f32>) -> vec3<f32> {
    let clip_xy = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - 2.0 * uv.y);
    let proj = view.clip_from_view;
    if proj[3][3] < 0.5 {
        let neg_z = proj[3][2] / max(depth + proj[2][2], 1e-7);
        let x = (clip_xy.x + proj[2][0]) * neg_z / proj[0][0];
        let y = (clip_xy.y + proj[2][1]) * neg_z / proj[1][1];
        return vec3<f32>(x, y, -neg_z);
    }
    let t = view.view_from_clip * vec4<f32>(clip_xy, depth, 1.0);
    return t.xyz / t.w;
}

fn load_and_reconstruct_view_space_position(uv: vec2<f32>, sample_mip_level: f32) -> vec3<f32> {
    let at = in_texture(uv, vec2<f32>(textureDimensions(preprocessed_depth, 0)));
    let depth = textureSampleLevel(preprocessed_depth, linear_clamp_sampler, at, sample_mip_level).r;
    return reconstruct_view_space_position(depth, uv);
}

// The share of a sector a span may take and still hide none of it.
const SLIVER: f32 = 0.3;

fn updateSectors(
    min_horizon: f32,
    max_horizon: f32,
    samples_per_slice: f32,
    bitmask: u32,
) -> u32 {
    let start_horizon = u32(min_horizon * samples_per_slice);
    // Changed from Bevy, which rounds the span up to whole sectors. A point
    // in the surface's own plane spans a sliver of a sector. Rounding that
    // up hid a whole sector of each slice, so a flat floor in the open kept
    // only 0.83 of its light. Here a span hides a sector only past
    // `SLIVER` of one. Such a floor then keeps about 0.93. Rounding to the
    // nearest sector kept about 0.95, but also lost much of the darkening
    // in corners.
    let angle_horizon = u32(max(0.0, ceil((max_horizon - min_horizon) * samples_per_slice - SLIVER)));

    return insertBits(bitmask, 0xFFFFFFFFu, start_horizon, angle_horizon);
}

fn processSample(
    delta_position: vec3<f32>,
    view_vec: vec3<f32>,
    sampling_direction: f32,
    n: vec2<f32>,
    samples_per_slice: f32,
    bitmask: ptr<function, u32>,
) {
    // Since `view_vec` is unit length:
    //   dot(delta - t*V, V) = dot(delta, V) - t
    //   |delta - t*V|^2     = |delta|^2 + t * (t - 2 * dot(delta, V))
    let dv = dot(delta_position, view_vec);
    let d2 = dot(delta_position, delta_position);
    let cos_front = dv * inverseSqrt(max(d2, 1e-12));
    let t = settings.thickness;
    let d2_back = d2 + t * (t - 2.0 * dv);
    let cos_back = (dv - t) * inverseSqrt(max(d2_back, 1e-12));

    var front_back_horizon = vec2(
        fast_acos(clamp(cos_front, -1.0, 1.0)),
        fast_acos(clamp(cos_back, -1.0, 1.0)),
    );

    front_back_horizon = saturate(fma(vec2(sampling_direction), -front_back_horizon * (1.0 / PI), n));
    front_back_horizon = select(front_back_horizon.xy, front_back_horizon.yx, sampling_direction >= 0.0);

    *bitmask = updateSectors(front_back_horizon.x, front_back_horizon.y, samples_per_slice, *bitmask);
}

@compute
@workgroup_size(8, 8, 1)
fn ssao(@builtin(global_invocation_id) global_id: vec3<u32>) {
    let drawn_size = drawn();
    let drawn_i = vec2<i32>(drawn_size);
    var pixel_coordinates = vec2<i32>(global_id.xy);
    var pixel_depth = 0.0;
@if(QUARTER_RES_CHECKER) {
    // 2x2 quarter-resolution checkerboard XeGTAO for frames of about 4K
    // (`QUARTER_CHECKER_MIN_PIXELS`): each thread writes exact full-res depth
    // edge weights for all 4 pixels of its 2x2 quad and traces 1 active pixel
    // rotating in 4-frame Bayer order, leaving inactive pixels as `-1.0` for
    // the quarter-mode `spatial_denoise` + 4-frame TAA accumulation.
    let tl_px = vec2<i32>(i32(global_id.x) * 2i, i32(global_id.y) * 2i);
    if tl_px.x >= drawn_i.x || tl_px.y >= drawn_i.y {
        return;
    }
    let has_r = tl_px.x + 1i < drawn_i.x;
    let has_b = tl_px.y + 1i < drawn_i.y;
    let qd = calculate_quad_depth_differences(tl_px, has_r, has_b);
    let phase = globals.frame_count & 3u;
    let want_x = select(0i, 1i, (phase == 1u || phase == 2u) && has_r);
    let want_y = select(0i, 1i, (phase == 1u || phase == 3u) && has_b);
    let active_idx = want_x + want_y * 2i;
    pixel_coordinates = tl_px + vec2<i32>(want_x, want_y);
    if active_idx == 0i {
        pixel_depth = qd.x;
    } else if active_idx == 1i {
        pixel_depth = qd.y;
    } else if active_idx == 2i {
        pixel_depth = qd.z;
    } else {
        pixel_depth = qd.w;
    }
    if active_idx != 0i {
        textureStore(ambient_occlusion, tl_px, vec4<f32>(-1.0, 0.0, 0.0, 0.0));
    }
    if has_r && active_idx != 1i {
        textureStore(ambient_occlusion, tl_px + vec2<i32>(1i, 0i), vec4<f32>(-1.0, 0.0, 0.0, 0.0));
    }
    if has_b && active_idx != 2i {
        textureStore(ambient_occlusion, tl_px + vec2<i32>(0i, 1i), vec4<f32>(-1.0, 0.0, 0.0, 0.0));
    }
    if has_r && has_b && active_idx != 3i {
        textureStore(ambient_occlusion, tl_px + vec2<i32>(1i, 1i), vec4<f32>(-1.0, 0.0, 0.0, 0.0));
    }
} @else {
@if(TEMPORAL_JITTER) {
    // Checkerboard XeGTAO: each thread computes full-res depth edge weights for
    // both pixels of its horizontal pair and runs horizon integration on the
    // alternating active pixel, storing `-1.0` on the inactive pixel for
    // edge-aware reconstruction in `spatial_denoise` + temporal TAA accumulation.
    let left_px = vec2<i32>(i32(global_id.x) * 2i, i32(global_id.y));
    if left_px.x >= drawn_i.x || left_px.y >= drawn_i.y {
        return;
    }
    let right_px = vec2<i32>(left_px.x + 1i, left_px.y);
    let has_right = right_px.x < drawn_i.x;
    let pair_depths = calculate_pair_depth_differences(left_px, right_px, has_right);
    let parity = i32((u32(left_px.y) + globals.frame_count) & 1u);
    pixel_coordinates = left_px;
    pixel_depth = pair_depths.x;
    if parity != 0i && has_right {
        pixel_coordinates = right_px;
        pixel_depth = pair_depths.y;
        textureStore(ambient_occlusion, left_px, vec4<f32>(-1.0, 0.0, 0.0, 0.0));
    } else if has_right {
        textureStore(ambient_occlusion, right_px, vec4<f32>(-1.0, 0.0, 0.0, 0.0));
    }
} @else {
    if pixel_coordinates.x >= drawn_i.x || pixel_coordinates.y >= drawn_i.y {
        return;
    }
    pixel_depth = calculate_neighboring_depth_differences(pixel_coordinates);
}
}
    let slice_count = f32(constants::SLICE_COUNT);
    let base_samples_per_slice_side = f32(constants::SAMPLES_PER_SLICE_SIDE);

    if pixel_depth <= 1e-6 {
        textureStore(ambient_occlusion, pixel_coordinates, vec4<f32>(1.0, 0.0, 0.0, 0.0));
        return;
    }
    pixel_depth += 0.00001;

    let proj = view.clip_from_view;
    let is_persp = proj[3][3] < 0.5;
    let proj22 = proj[2][2];
    let proj32 = proj[3][2];
@if(SS_OPT) {
    if is_persp && (pixel_depth + proj22) < proj32 * (1.0 / 65.0) {
        textureStore(ambient_occlusion, pixel_coordinates, vec4<f32>(1.0, 0.0, 0.0, 0.0));
        return;
    }
}
    let inv_drawn_size = vec2<f32>(1.0) / drawn_size;
    let uv = (vec2<f32>(pixel_coordinates) + 0.5) * inv_drawn_size;

    let inv_proj00 = 1.0 / proj[0][0];
    let inv_proj11 = 1.0 / proj[1][1];
    let proj20 = proj[2][0];
    let proj21 = proj[2][1];

    let pixel_position = reconstruct_view_space_position(pixel_depth, uv);
    let cam_z = -pixel_position.z;
    if cam_z > 65.0 {
        textureStore(ambient_occlusion, pixel_coordinates, vec4<f32>(1.0, 0.0, 0.0, 0.0));
        return;
    }
    let pixel_normal = load_normal_view_space_px(pixel_coordinates);
    let view_vec = normalize(-pixel_position);

    let noise = load_noise(pixel_coordinates);
    let safe_radius = max(settings.radius, 0.0001);
    let sample_scale = (-0.5 * safe_radius * proj[0][0]) / pixel_position.z;

    let min_uv = 0.5 * inv_drawn_size;
    let max_uv = vec2<f32>(1.0) - min_uv;
    let uv_to_depth = drawn_size / vec2<f32>(textureDimensions(preprocessed_depth, 0));
@if(SS_OPT) {
    // From 48 metres on, where the occlusion starts to fade out, a slice
    // takes 2 steps each way in place of 3. The switch is spread over 48 to
    // 58 metres by the pixel's noise, so no ring shows where it happens.
    let samples_per_slice_side = select(
        base_samples_per_slice_side,
        2.0,
        base_samples_per_slice_side > 2.0 && cam_z > 48.0 + 10.0 * noise.x,
    );
} @else {
    let samples_per_slice_side = base_samples_per_slice_side;
}
    let inv_samples_per_slice_side = 1.0 / samples_per_slice_side;
    // The horizon's sectors are counted from the quality's own steps, so a
    // pixel that takes fewer steps keeps the same scale of occlusion.
    let two_samples = base_samples_per_slice_side * 2.0;
@if(SS_OPT) {
    // Once every sector of a slice is occluded, its last steps change nothing.
    let full_mask = select((1u << min(u32(two_samples), 31u)) - 1u, 0xFFFFFFFFu, two_samples >= 32.0);
}
    let c0 = vec2<f32>(
        (uv.x * 2.0 - 1.0 + proj20) * inv_proj00,
        (1.0 - 2.0 * uv.y + proj21) * inv_proj11,
    );

    var visibility = 0.0;
    var occluded_sample_count = 0u;
    for (var slice_t = 0.0; slice_t < slice_count; slice_t += 1.0) {
        let slice = slice_t + noise.x;
        let phi = (PI / slice_count) * slice;
        let omega = vec2<f32>(cos(phi), sin(phi));

        let direction = vec3<f32>(omega.xy, 0.0);
        let orthographic_direction = direction - (dot(direction, view_vec) * view_vec);
        let axis = cross(direction, view_vec);
        let projected_normal = pixel_normal - axis * dot(pixel_normal, axis);
        let projected_normal_length = length(projected_normal);

        let sign_norm = sign(dot(orthographic_direction, projected_normal));
        let cos_norm = saturate(dot(projected_normal, view_vec) / projected_normal_length);
        let n = vec2((HALF_PI - sign_norm * fast_acos(cos_norm)) * (1.0 / PI));

        var bitmask = 0u;

        let sample_mul = vec2<f32>(omega.x, -omega.y) * sample_scale;
        let sp_mul = sample_mul * drawn_size;
        let base_mip_log = 0.5 * log2(max(dot(sp_mul, sp_mul), 1e-12)) - 3.3;
        let cs_step = vec2<f32>(
            sample_mul.x * 2.0 * inv_proj00,
            -sample_mul.y * 2.0 * inv_proj11,
        );
        for (var sample_t = 0.0; sample_t < samples_per_slice_side; sample_t += 1.0) {
            var sample_noise = (slice_t + sample_t * samples_per_slice_side) * 0.6180339887498948482;
            sample_noise = fract(noise.y + sample_noise);

            var s = (sample_t + sample_noise) * inv_samples_per_slice_side;
            s *= s;
            let sample = s * sample_mul;
            let sample_mip_level = clamp(round(log2(max(s, 1e-6)) + base_mip_log), 0.0, 5.0);

            let uv1 = uv + sample;
            let d1 = textureSampleLevel(preprocessed_depth, point_clamp_sampler, clamp(uv1, min_uv, max_uv) * uv_to_depth, sample_mip_level).r;
@if(SS_OPT) {
            if d1 > 1e-6 {
                var sample_position_1: vec3<f32>;
                if is_persp {
                    let c1 = c0 + s * cs_step;
                    let nz1 = proj32 / max(d1 + proj22, 1e-7);
                    sample_position_1 = vec3<f32>(c1.x * nz1, c1.y * nz1, -nz1);
                } else {
                    sample_position_1 = reconstruct_view_space_position(d1, uv1);
                }
                processSample(sample_position_1 - pixel_position, view_vec, -1.0, n, two_samples, &bitmask);
            }
} @else {
            var sample_position_1: vec3<f32>;
            if is_persp {
                let c1 = c0 + s * cs_step;
                let nz1 = proj32 / max(d1 + proj22, 1e-7);
                sample_position_1 = vec3<f32>(c1.x * nz1, c1.y * nz1, -nz1);
            } else {
                sample_position_1 = reconstruct_view_space_position(d1, uv1);
            }
            processSample(sample_position_1 - pixel_position, view_vec, -1.0, n, two_samples, &bitmask);
}

            let uv2 = uv - sample;
            let d2 = textureSampleLevel(preprocessed_depth, point_clamp_sampler, clamp(uv2, min_uv, max_uv) * uv_to_depth, sample_mip_level).r;
@if(SS_OPT) {
            if d2 > 1e-6 {
                var sample_position_2: vec3<f32>;
                if is_persp {
                    let c2 = c0 - s * cs_step;
                    let nz2 = proj32 / max(d2 + proj22, 1e-7);
                    sample_position_2 = vec3<f32>(c2.x * nz2, c2.y * nz2, -nz2);
                } else {
                    sample_position_2 = reconstruct_view_space_position(d2, uv2);
                }
                processSample(sample_position_2 - pixel_position, view_vec, 1.0, n, two_samples, &bitmask);
            }
            if bitmask == full_mask {
                break;
            }
} @else {
            var sample_position_2: vec3<f32>;
            if is_persp {
                let c2 = c0 - s * cs_step;
                let nz2 = proj32 / max(d2 + proj22, 1e-7);
                sample_position_2 = vec3<f32>(c2.x * nz2, c2.y * nz2, -nz2);
            } else {
                sample_position_2 = reconstruct_view_space_position(d2, uv2);
            }
            processSample(sample_position_2 - pixel_position, view_vec, 1.0, n, two_samples, &bitmask);
}
        }

        occluded_sample_count += countOneBits(bitmask);
    }

    visibility = 1.0 - f32(occluded_sample_count) / (slice_count * two_samples);

    visibility = clamp(visibility, 0.03, 1.0);
    visibility = mix(visibility, 1.0, smoothstep(48.0, 65.0, cam_z));

    textureStore(ambient_occlusion, pixel_coordinates, vec4<f32>(visibility, 0.0, 0.0, 0.0));
}
}

@if(DENOISE_PASS) {
// A 3 by 3 blur of the occlusion that keeps to edges in the depth.

@group(0) @binding(0) var ambient_occlusion_noisy: texture_2d<f32>;
@group(0) @binding(1) var depth_differences: texture_2d<u32>;
@if(USE_R16FLOAT) {
@group(0) @binding(2) var ambient_occlusion: texture_storage_2d<r16float, write>;
} @else {
@group(0) @binding(2) var ambient_occlusion: texture_storage_2d<r32float, write>;
}

fn denoise_pixel(
    center_edges_raw: vec4<f32>,
    left_edges: vec4<f32>,
    right_edges: vec4<f32>,
    top_edges: vec4<f32>,
    bottom_edges: vec4<f32>,
    center_visibility: f32,
    left_visibility: f32,
    right_visibility: f32,
    top_visibility: f32,
    bottom_visibility: f32,
    top_left_visibility: f32,
    top_right_visibility: f32,
    bottom_left_visibility: f32,
    bottom_right_visibility: f32,
) -> f32 {
    let center_edges = center_edges_raw * vec4<f32>(left_edges.y, right_edges.x, top_edges.w, bottom_edges.z);

    // Gate each tap on `>= 0.0` so inactive checkerboard pixels (`-1.0`) take
    // zero weight: active pixels blend center + 4 diagonals, while inactive
    // pixels reconstruct from all 4 freshly computed cardinal neighbors using
    // full-resolution depth edge weights.
    let center_weight = select(0.0, 1.2, center_visibility >= 0.0);
    let left_weight = select(0.0, center_edges.x, left_visibility >= 0.0);
    let right_weight = select(0.0, center_edges.y, right_visibility >= 0.0);
    let top_weight = select(0.0, center_edges.z, top_visibility >= 0.0);
    let bottom_weight = select(0.0, center_edges.w, bottom_visibility >= 0.0);
    let top_left_weight = select(0.0, 0.425 * (center_edges.z * top_edges.x + center_edges.x * left_edges.z), top_left_visibility >= 0.0);
    let top_right_weight = select(0.0, 0.425 * (center_edges.z * top_edges.y + center_edges.y * right_edges.z), top_right_visibility >= 0.0);
    let bottom_left_weight = select(0.0, 0.425 * (center_edges.w * bottom_edges.x + center_edges.x * left_edges.w), bottom_left_visibility >= 0.0);
    let bottom_right_weight = select(0.0, 0.425 * (center_edges.w * bottom_edges.y + center_edges.y * right_edges.w), bottom_right_visibility >= 0.0);

    var sum = center_visibility * center_weight;
    sum += left_visibility * left_weight;
    sum += right_visibility * right_weight;
    sum += top_visibility * top_weight;
    sum += bottom_visibility * bottom_weight;
    sum += top_left_visibility * top_left_weight;
    sum += top_right_visibility * top_right_weight;
    sum += bottom_left_visibility * bottom_left_weight;
    sum += bottom_right_visibility * bottom_right_weight;

    var sum_weight = center_weight;
    sum_weight += left_weight;
    sum_weight += right_weight;
    sum_weight += top_weight;
    sum_weight += bottom_weight;
    sum_weight += top_left_weight;
    sum_weight += top_right_weight;
    sum_weight += bottom_left_weight;
    sum_weight += bottom_right_weight;

    if sum_weight > 1e-5 {
        return sum / sum_weight;
    }
    var fb_sum = 0.0;
    var fb_cnt = 0.0;
    if left_visibility >= 0.0 {
        fb_sum += left_visibility;
        fb_cnt += 1.0;
    }
    if right_visibility >= 0.0 {
        fb_sum += right_visibility;
        fb_cnt += 1.0;
    }
    if top_visibility >= 0.0 {
        fb_sum += top_visibility;
        fb_cnt += 1.0;
    }
    if bottom_visibility >= 0.0 {
        fb_sum += bottom_visibility;
        fb_cnt += 1.0;
    }
    if fb_cnt > 0.0 {
        return fb_sum / fb_cnt;
    }
    if top_left_visibility >= 0.0 {
        fb_sum += top_left_visibility;
        fb_cnt += 1.0;
    }
    if top_right_visibility >= 0.0 {
        fb_sum += top_right_visibility;
        fb_cnt += 1.0;
    }
    if bottom_left_visibility >= 0.0 {
        fb_sum += bottom_left_visibility;
        fb_cnt += 1.0;
    }
    if bottom_right_visibility >= 0.0 {
        fb_sum += bottom_right_visibility;
        fb_cnt += 1.0;
    }
    if fb_cnt > 0.0 {
        return fb_sum / fb_cnt;
    }
    return 1.0;
}

@if(QUARTER_RES_CHECKER) {
// The blur when the occlusion pass traced one pixel of each 2 by 2 quad
// (`QUARTER_RES_CHECKER`). That pixel sits at the same place in every quad,
// so the traced pixels form a grid with 2 pixels between neighbours. A 3 by
// 3 blur would find no other traced pixel next to a traced one, and would
// leave its noise as it was. So each pixel here takes the traced pixels up
// to 2 pixels away, weighted by a tent of 3 pixels' radius on each axis:
// 1 at 0 pixels, 2/3 at 1 and 1/3 at 2. Each weight is also multiplied by
// the depth edges that the pixel crosses on its way out of its quad toward
// the traced pixel, along its row and along its column. So the blur stops
// at an edge in the depth.
//
// Each thread writes one quad. It reads the traced pixels of its quad and
// of the 8 quads around it with one gather each, and its own quad's edges
// with one more gather. It keeps no tile in workgroup memory, because a
// tile and its barriers cost more than the blur saves.

// The depth edges of the quad's pixels that a pixel of the quad crosses:
// the two on its row, left one first, and the two on its column, top one
// first. An edge's components are its left, right, top and bottom edges.
struct QuadEdges {
    row_left: vec4<f32>,
    row_right: vec4<f32>,
    column_top: vec4<f32>,
    column_bottom: vec4<f32>,
}

// The traced pixel of the quad `n` quads away from the quad at `q`: its
// place from `q`, and its value, or -1 when the quad has none. A pixel
// outside the drawn frame counts as not traced. A gather's components are
// the texels at (0, 1), (1, 1), (1, 0) and (0, 0).
fn traced_near(q: vec2<i32>, n: vec2<i32>, size: vec2<i32>, inv_dims: vec2<f32>) -> vec3<f32> {
    let corner = q + n * 2i;
    let v = textureGather(0, ambient_occlusion_noisy, point_clamp_sampler, (vec2<f32>(corner) + vec2<f32>(1.0)) * inv_dims);
    let xs = vec4<i32>(corner.x, corner.x + 1i, corner.x + 1i, corner.x);
    let ys = vec4<i32>(corner.y + 1i, corner.y + 1i, corner.y, corner.y);
    let inside = (xs >= vec4<i32>(0i)) & (xs < vec4<i32>(size.x)) & (ys >= vec4<i32>(0i)) & (ys < vec4<i32>(size.y));
    let values = select(vec4<f32>(-1.0), v, inside);
    var traced = vec3<f32>(0.0, 0.0, -1.0);
    if values.w >= 0.0 {
        traced = vec3<f32>(0.0, 0.0, values.w);
    }
    if values.z >= 0.0 {
        traced = vec3<f32>(1.0, 0.0, values.z);
    }
    if values.x >= 0.0 {
        traced = vec3<f32>(0.0, 1.0, values.x);
    }
    if values.y >= 0.0 {
        traced = vec3<f32>(1.0, 1.0, values.y);
    }
    return vec3<f32>(traced.xy + vec2<f32>(n * 2i), traced.z);
}

// Adds the traced pixel `s` (its place from the quad's top-left pixel, and
// its value) to the blur of the quad's pixel `o`. The sums are the weighted
// values, the weights, and the same two without the edges.
fn tap(sums: vec4<f32>, o: vec2<f32>, s: vec3<f32>, edges: QuadEdges) -> vec4<f32> {
    let d = s.xy - o;
    if s.z < 0.0 || any(abs(d) > vec2<f32>(2.5)) {
        return sums;
    }
    let tent = (1.0 - abs(d.x) / 3.0) * (1.0 - abs(d.y) / 3.0);
    // The edges crossed along the row, from column 0 to 1 and from 1 to 2,
    // or the other way. The quad's pixels are columns 0 and 1.
    var across = 1.0;
    if d.x > 0.0 {
        across = select(1.0, edges.row_left.y, o.x < 0.5) * select(1.0, edges.row_right.y, s.x > 1.5);
    } else if d.x < 0.0 {
        across = select(1.0, edges.row_right.x, o.x > 0.5) * select(1.0, edges.row_left.x, s.x < -0.5);
    }
    var down = 1.0;
    if d.y > 0.0 {
        down = select(1.0, edges.column_top.w, o.y < 0.5) * select(1.0, edges.column_bottom.w, s.y > 1.5);
    } else if d.y < 0.0 {
        down = select(1.0, edges.column_bottom.z, o.y > 0.5) * select(1.0, edges.column_top.z, s.y < -0.5);
    }
    let w = tent * across * down;
    return sums + vec4<f32>(s.z * w, w, s.z * tent, tent);
}

// The blurred value of the quad's pixel `o` from the 9 traced pixels.
fn blur_pixel(
    o: vec2<f32>,
    edges: QuadEdges,
    s0: vec3<f32>,
    s1: vec3<f32>,
    s2: vec3<f32>,
    s3: vec3<f32>,
    s4: vec3<f32>,
    s5: vec3<f32>,
    s6: vec3<f32>,
    s7: vec3<f32>,
    s8: vec3<f32>,
) -> f32 {
    var sums = vec4<f32>(0.0);
    sums = tap(sums, o, s0, edges);
    sums = tap(sums, o, s1, edges);
    sums = tap(sums, o, s2, edges);
    sums = tap(sums, o, s3, edges);
    sums = tap(sums, o, s4, edges);
    sums = tap(sums, o, s5, edges);
    sums = tap(sums, o, s6, edges);
    sums = tap(sums, o, s7, edges);
    sums = tap(sums, o, s8, edges);
    // Where every path crosses an edge, the pixel takes the plain tent of
    // the traced pixels around it.
    if sums.y > 1e-5 {
        return sums.x / sums.y;
    }
    if sums.w > 0.0 {
        return sums.z / sums.w;
    }
    return 1.0;
}

fn store_quad_pixel(q: vec2<i32>, offset: vec2<i32>, value: f32) {
    if !outside(q + offset) {
        textureStore(ambient_occlusion, q + offset, vec4<f32>(value, 0.0, 0.0, 0.0));
    }
}

@compute
@workgroup_size(8, 8, 1)
fn spatial_denoise(@builtin(global_invocation_id) global_id: vec3<u32>) {
    let q = vec2<i32>(global_id.xy) * 2i;
    if outside(q) {
        return;
    }
    let size = vec2<i32>(drawn());
    let inv_dims = vec2<f32>(1.0) / vec2<f32>(textureDimensions(ambient_occlusion_noisy, 0));

    let s0 = traced_near(q, vec2<i32>(-1i, -1i), size, inv_dims);
    let s1 = traced_near(q, vec2<i32>(0i, -1i), size, inv_dims);
    let s2 = traced_near(q, vec2<i32>(1i, -1i), size, inv_dims);
    let s3 = traced_near(q, vec2<i32>(-1i, 0i), size, inv_dims);
    let s4 = traced_near(q, vec2<i32>(0i, 0i), size, inv_dims);
    let s5 = traced_near(q, vec2<i32>(1i, 0i), size, inv_dims);
    let s6 = traced_near(q, vec2<i32>(-1i, 1i), size, inv_dims);
    let s7 = traced_near(q, vec2<i32>(0i, 1i), size, inv_dims);
    let s8 = traced_near(q, vec2<i32>(1i, 1i), size, inv_dims);

    // Where the traced pixels all agree within 0.002, any blend of them does
    // too, so the quad takes their middle value without reading the edges.
    let lowest = min(
        min(min(select(2.0, s0.z, s0.z >= 0.0), select(2.0, s1.z, s1.z >= 0.0)), min(select(2.0, s2.z, s2.z >= 0.0), select(2.0, s3.z, s3.z >= 0.0))),
        min(min(select(2.0, s4.z, s4.z >= 0.0), select(2.0, s5.z, s5.z >= 0.0)), min(min(select(2.0, s6.z, s6.z >= 0.0), select(2.0, s7.z, s7.z >= 0.0)), select(2.0, s8.z, s8.z >= 0.0))),
    );
    let highest = max(
        max(max(s0.z, s1.z), max(s2.z, s3.z)),
        max(max(s4.z, s5.z), max(max(s6.z, s7.z), s8.z)),
    );
    if lowest <= highest && highest - lowest <= 0.002 {
        let middle = 0.5 * (lowest + highest);
        store_quad_pixel(q, vec2<i32>(0i, 0i), middle);
        store_quad_pixel(q, vec2<i32>(1i, 0i), middle);
        store_quad_pixel(q, vec2<i32>(0i, 1i), middle);
        store_quad_pixel(q, vec2<i32>(1i, 1i), middle);
        return;
    }

    let e = textureGather(0, depth_differences, point_clamp_sampler, (vec2<f32>(q) + vec2<f32>(1.0)) * inv_dims);
    let e00 = unpack4x8unorm(e.w);
    let e10 = unpack4x8unorm(e.z);
    let e01 = unpack4x8unorm(e.x);
    let e11 = unpack4x8unorm(e.y);
    store_quad_pixel(q, vec2<i32>(0i, 0i), blur_pixel(vec2<f32>(0.0, 0.0), QuadEdges(e00, e10, e00, e01), s0, s1, s2, s3, s4, s5, s6, s7, s8));
    store_quad_pixel(q, vec2<i32>(1i, 0i), blur_pixel(vec2<f32>(1.0, 0.0), QuadEdges(e00, e10, e10, e11), s0, s1, s2, s3, s4, s5, s6, s7, s8));
    store_quad_pixel(q, vec2<i32>(0i, 1i), blur_pixel(vec2<f32>(0.0, 1.0), QuadEdges(e01, e11, e00, e01), s0, s1, s2, s3, s4, s5, s6, s7, s8));
    store_quad_pixel(q, vec2<i32>(1i, 1i), blur_pixel(vec2<f32>(1.0, 1.0), QuadEdges(e01, e11, e10, e11), s0, s1, s2, s3, s4, s5, s6, s7, s8));
}
} @else {
@compute
@workgroup_size(8, 8, 1)
fn spatial_denoise(@builtin(global_invocation_id) global_id: vec3<u32>) {
    // Process a horizontal pair of pixels per thread so all 7 textureGather
    // calls cover both `(2x, y)` and `(2x+1, y)` with zero extra fetches.
    let left_px = vec2<i32>(i32(global_id.x) * 2i, i32(global_id.y));
    if outside(left_px) {
        return;
    }
    let right_px = vec2<i32>(left_px.x + 1i, left_px.y);
    let has_right = !outside(right_px);

    let uv = vec2<f32>(left_px) / vec2<f32>(textureDimensions(ambient_occlusion_noisy, 0));

    let visibility0 = textureGather(0, ambient_occlusion_noisy, point_clamp_sampler, uv);
    let visibility1 = textureGather(0, ambient_occlusion_noisy, point_clamp_sampler, uv, vec2<i32>(2i, 0i));
    let visibility2 = textureGather(0, ambient_occlusion_noisy, point_clamp_sampler, uv, vec2<i32>(0i, 2i));
    let visibility3 = textureGather(0, ambient_occlusion_noisy, point_clamp_sampler, uv, vec2<i32>(2i, 2i));

@if(SS_OPT) {
    // Uniform-region fast path: when every active tap in the 4x4 neighborhood
    // agrees within 0.002 (sky, far >65m surfaces, and open flat floors/walls),
    // any normalized bilateral combination lies within that interval, so skip
    // all 3 depth_differences gathers, 8 unpack4x8unorm calls, and both 9-tap
    // bilateral filters.
    let min_v0 = min(
        select(vec4<f32>(2.0), visibility0, visibility0 >= vec4<f32>(0.0)),
        select(vec4<f32>(2.0), visibility1, visibility1 >= vec4<f32>(0.0)),
    );
    let min_v1 = min(
        select(vec4<f32>(2.0), visibility2, visibility2 >= vec4<f32>(0.0)),
        select(vec4<f32>(2.0), visibility3, visibility3 >= vec4<f32>(0.0)),
    );
    let min_v4 = min(min_v0, min_v1);
    let min_vis = min(min(min_v4.x, min_v4.y), min(min_v4.z, min_v4.w));

    let max_v4 = max(max(visibility0, visibility1), max(visibility2, visibility3));
    let max_vis = max(max(max_v4.x, max_v4.y), max(max_v4.z, max_v4.w));

    if min_vis <= max_vis && (max_vis - min_vis) <= 0.002 {
        let uniform_vis = vec4<f32>(0.5 * (min_vis + max_vis), 0.0, 0.0, 0.0);
        textureStore(ambient_occlusion, left_px, uniform_vis);
        if has_right {
            textureStore(ambient_occlusion, right_px, uniform_vis);
        }
        return;
    }
}

    let edges0 = textureGather(0, depth_differences, point_clamp_sampler, uv);
    let edges1 = textureGather(0, depth_differences, point_clamp_sampler, uv, vec2<i32>(2i, 0i));
    let edges2 = textureGather(0, depth_differences, point_clamp_sampler, uv, vec2<i32>(1i, 2i));

    let e_l = unpack4x8unorm(edges0.x);
    let e_c0 = unpack4x8unorm(edges0.y);
    let e_c1 = unpack4x8unorm(edges1.x);
    let e_t0 = unpack4x8unorm(edges0.z);
    let e_b0 = unpack4x8unorm(edges2.w);

    let left_vis = denoise_pixel(
        e_c0,
        e_l,
        e_c1,
        e_t0,
        e_b0,
        visibility0.y,
        visibility0.x,
        visibility1.x,
        visibility0.z,
        visibility2.z,
        visibility0.w,
        visibility1.w,
        visibility2.w,
        visibility3.w,
    );
    textureStore(ambient_occlusion, left_px, vec4<f32>(left_vis, 0.0, 0.0, 0.0));

    if has_right {
        let e_r = unpack4x8unorm(edges1.y);
        let e_t1 = unpack4x8unorm(edges1.w);
        let e_b1 = unpack4x8unorm(edges2.z);
        let right_vis = denoise_pixel(
            e_c1,
            e_c0,
            e_r,
            e_t1,
            e_b1,
            visibility1.x,
            visibility0.y,
            visibility1.y,
            visibility1.w,
            visibility3.w,
            visibility0.z,
            visibility1.z,
            visibility2.z,
            visibility3.z,
        );
        textureStore(ambient_occlusion, right_px, vec4<f32>(right_vis, 0.0, 0.0, 0.0));
    }
}
}
}
