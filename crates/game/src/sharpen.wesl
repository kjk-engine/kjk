// The sharpening after a temporal resolve (`sharpen.rs`), run on the resolved
// frame at the window's size. It is contrast adaptive. A pixel is sharpened
// against its four neighbours by less where they already differ a lot, so an
// edge is not overshot into a halo.
//
// With `FUSE_UI`, the same pass also draws the screens over the sharpened
// frame (`fragment_ui`). The frame then reaches the screen in one full-screen
// pass instead of two.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
@if(FUSE_UI) import kjk::ui_over::screens_over;

@if(FUSE_UI) {
struct SharpenUiParams {
    // The screens' settings, as `ui_over::screens_over` reads them.
    ui_params: vec4<f32>,
    // rgb: incoming campaign accent glow along the wipe edge. w: the
    // sharpening strength, from 0 to 1.
    ui_tint_strength: vec4<f32>,
};

@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var screens: texture_2d<f32>;
@group(0) @binding(2) var previous: texture_2d<f32>;
@group(0) @binding(3) var nearest: sampler;
@group(0) @binding(4) var<uniform> fused: SharpenUiParams;
} @else {
@group(0) @binding(0) var frame: texture_2d<f32>;
// The strength, from 0 to 1, in x.
@group(0) @binding(1) var<uniform> strength: vec4<f32>;
}

fn at(pixel: vec2<i32>, last: vec2<i32>) -> vec3<f32> {
    return max(textureLoad(frame, clamp(pixel, vec2<i32>(0), last), 0).rgb, vec3<f32>(0.0));
}

// The frame at the fragment at `position`, sharpened by `amount` (0 to 1).
fn cas_sharpen(position: vec2<f32>, amount: f32) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(frame)) - 1;
    let pixel = vec2<i32>(floor(position));
    let centre = textureLoad(frame, clamp(pixel, vec2<i32>(0), last), 0);
    let up = at(pixel + vec2<i32>(0, -1), last);
    let left = at(pixel + vec2<i32>(-1, 0), last);
    let right = at(pixel + vec2<i32>(1, 0), last);
    let down = at(pixel + vec2<i32>(0, 1), last);
    let middle = max(centre.rgb, vec3<f32>(0.0));
    // The neighbourhood's range, read on values brought into 0 to 1, so a
    // value above 1 under Enhanced lighting does not turn the sharpening
    // off.
    let low = saturate(min(middle, min(min(up, left), min(right, down))));
    let high = saturate(max(middle, max(max(up, left), max(right, down))));
    // How much room there is to sharpen before a channel would leave 0 to
    // 1: none at a hard edge, most in a flat area.
    let room = sqrt(saturate(min(low, vec3<f32>(1.0) - high) / max(high, vec3<f32>(1e-4))));
    // The neighbours' weight, negative: from 0 at no strength to -1/5 at
    // full strength. At -1/4 the sum below would divide by 0.
    let weight = -room * 0.2 * saturate(amount);
    let sharpened = ((up + left + right + down) * weight + middle) / (4.0 * weight + 1.0);
    return vec4<f32>(max(sharpened, vec3<f32>(0.0)), centre.a);
}

@if(FUSE_UI) {
@fragment
fn fragment_ui(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let below = cas_sharpen(in.position.xy, fused.ui_tint_strength.w);
    let shown = screens_over(screens, previous, nearest, in.uv, fused.ui_params, fused.ui_tint_strength.rgb, below.rgb);
    return vec4<f32>(shown, below.a);
}
} @else {
@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return cas_sharpen(in.position.xy, strength.x);
}
}
