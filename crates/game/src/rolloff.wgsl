// Filmic tonemapping + sRGB encode (`rolloff.rs`), and pre-bloom linear
// decode (`decode_linear`) for Enhanced cameras using multi-sample MSAA.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput
#import kjk::lighting::{decode_22, encode, encode_22}

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var nearest: sampler;
// `params.x`: 0 = AgX, 1 = AgX Punchy, 2 = ACES Narkowicz, 3 = legacy KNEE roll-off.
// `params.y`: bitcast float exposure scale (`exp2(exposure_bias)`), 0u => 1.0.
@group(0) @binding(2) var<uniform> params: vec4<u32>;

const KNEE: f32 = 0.9;
const MIN_EV: f32 = -12.47393;
const MAX_EV: f32 = 4.026069;

const AGX_INSET: mat3x3<f32> = mat3x3<f32>(
    vec3<f32>(0.842479062253094, 0.0423282422610123, 0.0423756549057051),
    vec3<f32>(0.0784335999999992, 0.878468636469772, 0.0784336),
    vec3<f32>(0.0792237451477643, 0.0791661274605434, 0.879142973793104),
);

const AGX_OUTSET: mat3x3<f32> = mat3x3<f32>(
    vec3<f32>(1.19687900512017, -0.0528968517574562, -0.0529716355144438),
    vec3<f32>(-0.0980208811401368, 1.15190312990417, -0.0980434501171241),
    vec3<f32>(-0.0990297440797205, -0.0989611768448433, 1.15107367264116),
);

fn agx_default_contrast_approx(x: vec3<f32>) -> vec3<f32> {
    let x2 = x * x;
    let x4 = x2 * x2;
    return 15.5 * x4 * x2
        - 40.14 * x4 * x
        + 31.96 * x4
        - 6.868 * x2 * x
        + 0.4298 * x2
        + 0.1191 * x
        - 0.00232;
}

fn agx(value: vec3<f32>, punchy: bool) -> vec3<f32> {
    var v = AGX_INSET * value;
    v = max(v, vec3<f32>(1e-10));
    v = log2(v);
    v = clamp((v - vec3<f32>(MIN_EV)) / (MAX_EV - MIN_EV), vec3<f32>(0.0), vec3<f32>(1.0));
    v = agx_default_contrast_approx(v);
    if punchy {
        let luma = dot(v, vec3<f32>(0.2126, 0.7152, 0.0722));
        let punch_t = smoothstep(0.08, 0.34, luma);
        let boosted = mix(vec3<f32>(luma), pow(max(v, vec3<f32>(0.0)), vec3<f32>(1.35)), 1.4);
        v = mix(v, boosted, punch_t);
    }
    v = clamp(AGX_OUTSET * v, vec3<f32>(0.0), vec3<f32>(1.0));
    // Preserve deep shadow-toe legibility (such as dimly lit ship interiors)
    // smoothly into the standard AgX S-curve while maintaining monotonicity.
    let lin = max(value, vec3<f32>(0.0));
    let luma_in = dot(lin, vec3<f32>(0.2126, 0.7152, 0.0722));
    let toe = encode_22(lin) * 0.92;
    return clamp(mix(toe, v, smoothstep(0.002, 0.09, luma_in)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    let lin = max(x, vec3<f32>(0.0));
    let mapped = saturate((lin * (2.51 * lin + vec3<f32>(0.03))) / (lin * (2.43 * lin + vec3<f32>(0.59)) + vec3<f32>(0.14)));
    let luma_in = dot(lin, vec3<f32>(0.2126, 0.7152, 0.0722));
    let toe = encode_22(lin) * 0.90;
    return clamp(mix(toe, encode(mapped), smoothstep(0.001, 0.055, luma_in)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn roll_off(value: vec3<f32>) -> vec3<f32> {
    let room = 1.0 - KNEE;
    let over = max(value - vec3<f32>(KNEE), vec3<f32>(0.0));
    return min(value, vec3<f32>(KNEE)) + room * (vec3<f32>(1.0) - exp(-over / room));
}

fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

@fragment
fn decode_linear(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let drawn = textureSample(scene, nearest, in.uv);
    return vec4<f32>(decode_22(sanitize_hdr(drawn.rgb)), drawn.a);
}

@fragment
fn encode_classic_srgb(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let drawn = textureSample(scene, nearest, in.uv);
    let encoded = encode_22(sanitize_hdr(drawn.rgb));
    return vec4<f32>(clamp(encoded, vec3<f32>(0.0), vec3<f32>(1.0)), drawn.a);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let drawn = textureSample(scene, nearest, in.uv);
    let raw_exposure = select(bitcast<f32>(params.y), 1.0, params.y == 0u);
    let exposure = select(1.0, raw_exposure, raw_exposure >= 0.0 && raw_exposure < 1e10);
    let linear = sanitize_hdr(drawn.rgb) * exposure;
    var out: vec3<f32>;
    if params.x == 0u {
        out = agx(linear, false);
    } else if params.x == 1u {
        out = agx(linear, true);
    } else if params.x == 2u {
        out = aces(linear);
    } else {
        out = roll_off(encode_22(linear));
    }
    let valid_out = (out >= vec3<f32>(0.0)) & (out < vec3<f32>(1e20));
    return vec4<f32>(select(vec3<f32>(0.0), clamp(out, vec3<f32>(0.0), vec3<f32>(1.0)), valid_out), drawn.a);
}
