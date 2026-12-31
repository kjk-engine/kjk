// Filmic tonemapping + sRGB encode (`rolloff.rs`), and pre-bloom linear
// decode (`decode_linear`) for Enhanced cameras using multi-sample MSAA.
//
// With `FUSE_UI`, the tonemap pass also draws the screens over the frame
// (`fragment_ui`). It is used when no sharpening pass runs after the tonemap.
// The frame then reaches the screen in one full-screen pass instead of two.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import kjk::tone::{decode_22, encode, encode_22};
@if(FUSE_UI) import kjk::ui_over::screens_over;

@if(FUSE_UI) {
struct FusedUiParams {
    // x: tonemap mode and marks, y: bitcast exposure scale, zw: `night_eye`.
    roll: vec4<u32>,
    // The screens' settings, as `ui_over::screens_over` reads them.
    ui_params: vec4<f32>,
    // rgb: incoming campaign accent glow along wipe edge.
    ui_tint: vec4<f32>,
};

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var screens: texture_2d<f32>;
@group(0) @binding(2) var previous: texture_2d<f32>;
@group(0) @binding(3) var nearest: sampler;
@group(0) @binding(4) var<uniform> fused: FusedUiParams;
@group(0) @binding(5) var<storage, read> drawn_marks: vec4<u32>;
} @else {
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var nearest: sampler;
// The low byte of `params.x`: 0 = AgX, 1 = AgX Punchy, 2 = ACES Narkowicz, 3 = Classic Roll-Off, 4 = Off (Original).
// The next byte of `params.x`: the marks this frame's passes recorded (`all_drawn`).
// `params.y`: bitcast float exposure scale (`exp2(exposure_bias)`), 0u => 1.0.
// `params.zw`: the night eye's strength and colour (`night_eye`).
@group(0) @binding(2) var<uniform> params: vec4<u32>;
@group(0) @binding(3) var<storage, read> drawn_marks: vec4<u32>;
}

const KNEE: f32 = 0.9;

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

fn filmic_agx_channel(x: vec3<f32>) -> vec3<f32> {
    return clamp(
        (x * (2.38 * x + vec3<f32>(0.095))) / (x * (2.34 * x + vec3<f32>(0.63)) + vec3<f32>(0.155)),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
}

fn agx(value: vec3<f32>, punchy: bool) -> vec3<f32> {
    let lin = max(value, vec3<f32>(0.0));
    let peak = max(lin.r, max(lin.g, lin.b));
    // Keep rich SDR & saber-halo color saturation while smoothly engaging AgX's
    // inset rotation in high HDR (> 1.5) so blazing cores roll gracefully to white.
    let inset_w = 0.06 + 0.42 * smoothstep(2.4, 10.0, peak);
    let v = mix(lin, AGX_INSET * lin, inset_w);
    var mapped = filmic_agx_channel(v);
    let outset_w = inset_w * (1.0 - 0.55 * smoothstep(1.6, 6.5, peak));
    mapped = clamp(mix(mapped, AGX_OUTSET * mapped, outset_w), vec3<f32>(0.0), vec3<f32>(1.0));
    var out = encode_22(mapped);
    // Luminance-gated Hermite S-curve deepens mid-shadows and lifts crisp highlights
    // while leaving deep shadow detail (< 0.08 sRGB, e.g. dim ship interiors) untouched.
    let luma =dot(out, vec3<f32>(0.2126, 0.7152, 0.0722));
    let contrast_k = select(0.28, 0.46, punchy) * smoothstep(0.08, 0.26, luma);
    let hermite = out * out * (vec3<f32>(3.0) - 2.0 * out);
    out = clamp(mix(out, hermite, contrast_k), vec3<f32>(0.0), vec3<f32>(1.0));
    // Subtle midtone chroma polish; leaves near-black shadows and white HDR cores pure.
    let luma2 = dot(out, vec3<f32>(0.2126, 0.7152, 0.0722));
    let sat_boost = select(1.07, 1.18, punchy);
    let sat_mask = smoothstep(0.06, 0.24, luma2) * (1.0 - 0.60 * smoothstep(0.84, 0.99, luma2));
    let sat = 1.0 + (sat_boost - 1.0) * sat_mask;
    return clamp(mix(vec3<f32>(luma2), out, sat), vec3<f32>(0.0), vec3<f32>(1.0));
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

/// The light as an eye used to the dark sees it (the Purkinje effect,
/// `night_eye.rs`). The darker a pixel is, the more it is seen by the rods:
/// they tell no colours apart, take blue-green light best and red light hardly
/// at all. `eye.x` is the strength, and `eye.y` packs the colour they show as
/// quarters. What is blue already, such as the night sky, keeps its colour.
fn night_eye(linear: vec3<f32>, eye: vec2<u32>) -> vec3<f32> {
    let strength = bitcast<f32>(eye.x);
    if !(strength > 0.0) {
        return linear;
    }
    let cones = dot(linear, vec3<f32>(0.2126, 0.7152, 0.0722));
    let rods = dot(linear, vec3<f32>(0.08, 0.58, 0.34));
    let seen = rods * unpack4x8unorm(eye.y).rgb * 4.0;
    let dark = 1.0 - smoothstep(0.012, 0.16, cones);
    let blue = linear.b / max(linear.r + linear.g + linear.b, 1e-6);
    let warm = 1.0 - 0.8 * smoothstep(0.42, 0.56, blue);
    return mix(linear, seen, min(strength, 1.0) * dark * warm);
}

/// Whether every pass whose mark is in `recorded` left it on the card
/// (`lost_work.rs`). If one did not, the card lost its drawing.
fn all_drawn(recorded: u32) -> bool {
    let missing = vec2<bool>(
        (recorded & 1u) != 0u && drawn_marks.x == 0u,
        (recorded & 2u) != 0u && drawn_marks.y == 0u,
    );
    return !any(missing);
}

/// `mode_marks` holds the tonemap's mode and the recorded marks (`params.x`).
fn tonemap_rgb(raw_rgb: vec3<f32>, mode_marks: u32, raw_exposure_bits: u32, eye: vec2<u32>) -> vec3<f32> {
    let mode = mode_marks & 255u;
    if !all_drawn((mode_marks >> 8u) & 255u) {
        // This is still the frame before, tonemapped already.
        return min(sanitize_hdr(raw_rgb), vec3<f32>(1.0));
    }
    let raw_exposure = select(bitcast<f32>(raw_exposure_bits), 1.0, raw_exposure_bits == 0u);
    let exposure = select(1.0, raw_exposure, raw_exposure >= 0.0 && raw_exposure < 1e10);
    let linear = night_eye(sanitize_hdr(raw_rgb) * exposure, eye);
    var out: vec3<f32>;
    if mode == 0u {
        out = agx(linear, false);
    } else if mode == 1u {
        out = agx(linear, true);
    } else if mode == 2u {
        out = aces(linear);
    } else if mode == 3u {
        out = roll_off(encode_22(linear));
    } else if mode == 4u {
        out = encode_22(linear);
    } else {
        out = linear;
    }
    let valid_out = (out >= vec3<f32>(0.0)) & (out < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(out, vec3<f32>(0.0), vec3<f32>(1.0)), valid_out);
}

@if(FUSE_UI) {
@fragment
fn fragment_ui(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let drawn = textureSample(scene, nearest, in.uv);
    let below = tonemap_rgb(drawn.rgb, fused.roll.x, fused.roll.y, fused.roll.zw);
    let shown = screens_over(screens, previous, nearest, in.uv, fused.ui_params, fused.ui_tint.rgb, below);
    return vec4<f32>(shown, drawn.a);
}
} @else {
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
    let out = tonemap_rgb(drawn.rgb, params.x, params.y, params.zw);
    return vec4<f32>(out, drawn.a);
}
}
