// GPU 1x1 Metered Exposure & Optional Neural Reactive Mask (`exposure.rs`).
//
// Runs inside `PreNeuralSlot` (after opaque, transparent, SSR, and volumetrics;
// before `Core3dSystems::EarlyPostProcess`) using read-only loads from `scene_tex`
// so DLSS / DLSS 5 NR can consume stable `1x1 R32Float` log-average exposure and
// optional `R8Unorm` highlight reactive weights without extra full-screen copies.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct ExposureParams {
    // `(vp_origin_x, vp_origin_y, vp_width, vp_height)` in texels.
    vp_bounds: vec4<f32>,
    // `(dt, key_value, reset_flag, reactive_threshold)`.
    adapt: vec4<f32>,
}

struct ExposureState {
    // `(adapted_log_luma, exposure_scale, target_log_luma, initialized)`.
    values: vec4<f32>,
}

@group(0) @binding(0) var scene_tex: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: ExposureParams;
@group(0) @binding(2) var<storage, read_write> state: ExposureState;
@group(0) @binding(3) var exposure_out: texture_storage_2d<r32float, write>;

var<workgroup> shared_log: array<f32, 256>;
var<workgroup> shared_w: array<f32, 256>;

fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

@compute @workgroup_size(16, 16, 1)
fn meter_exposure(
    @builtin(local_invocation_id) lid_xy: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let tex_dims = max(vec2<i32>(textureDimensions(scene_tex)), vec2<i32>(1));
    let uv = (vec2<f32>(lid_xy.xy) + vec2<f32>(0.5)) / 16.0;
    let raw_px = vec2<i32>(floor(params.vp_bounds.xy + uv * max(params.vp_bounds.zw, vec2<f32>(1.0))));
    let px = clamp(raw_px, vec2<i32>(0), tex_dims - vec2<i32>(1));

    let rgb = sanitize_hdr(textureLoad(scene_tex, px, 0i).rgb);
    let peak = max(rgb.r, max(rgb.g, rgb.b));
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let idx = min(lid, 255u);
    if luma > 1e-4 && peak <= 4.0 {
        shared_log[idx] = log2(clamp(luma, 1e-4, 4.0));
        shared_w[idx] = 1.0;
    } else {
        shared_log[idx] = 0.0;
        shared_w[idx] = 0.0;
    }
    workgroupBarrier();

    for (var stride = 128u; stride > 0u; stride = stride >> 1u) {
        if lid < stride {
            let partner = min(lid + stride, 255u);
            shared_log[idx] = shared_log[idx] + shared_log[partner];
            shared_w[idx] = shared_w[idx] + shared_w[partner];
        }
        workgroupBarrier();
    }

    if lid == 0u {
        let neutral_log = log2(0.18);
        let w_sum = shared_w[0];
        let target_log = select(neutral_log, shared_log[0] / max(w_sum, 1.0), w_sum > 0.5);
        let prev_log = select(target_log, state.values.x, state.values.w > 0.5);
        let dt = clamp(params.adapt.x, 0.0, 0.25);
        let key_value = clamp(params.adapt.y, 0.05, 0.6);
        let reset = params.adapt.z > 0.5 || state.values.w < 0.5;
        let tau = select(2.6, 1.4, target_log > prev_log);
        let alpha = 1.0 - exp(-dt / tau);
        let adapted_log = select(mix(prev_log, target_log, alpha), target_log, reset);
        let ev = clamp(key_value / max(exp2(adapted_log), 1e-4), 0.125, 8.0);
        state.values = vec4<f32>(adapted_log, ev, target_log, 1.0);
        textureStore(exposure_out, vec2<i32>(0, 0), vec4<f32>(ev, 0.0, 0.0, 1.0));
    }
}

@fragment
fn reactive_mask_frag(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let tex_dims = max(vec2<i32>(textureDimensions(scene_tex)), vec2<i32>(1));
    let raw_px = vec2<i32>(floor(params.vp_bounds.xy + in.uv * max(params.vp_bounds.zw, vec2<f32>(1.0))));
    let px = clamp(raw_px, vec2<i32>(0), tex_dims - vec2<i32>(1));
    let rgb = sanitize_hdr(textureLoad(scene_tex, px, 0i).rgb);
    let peak = max(rgb.r, max(rgb.g, rgb.b));
    let thresh = max(params.adapt.w, 0.25);
    let reactive = smoothstep(thresh, thresh * 3.2, peak);
    return vec4<f32>(clamp(reactive, 0.0, 1.0), 0.0, 0.0, 1.0);
}
