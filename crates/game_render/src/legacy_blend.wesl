// Composites a run of gamma-encoded legacy transparents (`run`) over the
// single-sample linear HDR scene (`scene`) while preserving linear HDR
// background highlights above 1.0.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import kjk::lighting::{legacy_over, legacy_reactivity};

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var run: texture_2d<f32>;
@group(0) @binding(2) var<uniform> bounds: vec4<u32>;

// A run at one pixel: the light it adds, and how much of each channel of the
// frame shows through it.
struct Layer {
    accum: vec3<f32>,
    trans: vec3<f32>,
}

// The run's texture at `pixel`. Its colour is the added light and its alpha
// how much shows through, which is the same for the three channels. Modulated
// items (`MODULATED`) add no light and dim each channel on its own, so the
// colour of their texture is how much shows through.
fn layer_at(pixel: vec2<u32>) -> Layer {
    let value = textureLoad(run, pixel, 0);
@if(MODULATED) {
    return Layer(vec3<f32>(0.0), value.rgb);
} @else {
    return Layer(value.rgb, value.aaa);
}
}

// Whether the run drew nothing at the pixel of `layer`.
fn untouched(layer: Layer) -> bool {
    return all(layer.accum == vec3<f32>(0.0)) && all(layer.trans == vec3<f32>(1.0));
}

struct CompositeReactiveOut {
    @location(0) color: vec4<f32>,
    @location(1) mask: vec4<f32>,
}

// Empties a part of a run's texture, as `legacy_blend::cleared` empties all
// of it.
@fragment
fn clear_run(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
@if(MODULATED) {
    return vec4<f32>(1.0, 1.0, 1.0, 1.0);
} @else {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
}

@fragment
fn copy_touched(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(in.position.xy);
    if untouched(layer_at(pixel)) {
        discard;
    }
    return textureLoad(scene, pixel, 0);
}

@fragment
fn composite_inplace(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(in.position.xy);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        discard;
    }
    let layer = layer_at(pixel);
    if untouched(layer) {
        discard;
    }
    let bg = textureLoad(scene, pixel, 0);
    return vec4<f32>(legacy_over(bg.rgb, layer.accum, layer.trans), bg.a);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(in.position.xy);
    let bg = textureLoad(scene, pixel, 0);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        return bg;
    }
    let layer = layer_at(pixel);
    if untouched(layer) {
        return bg;
    }
    return vec4<f32>(legacy_over(bg.rgb, layer.accum, layer.trans), bg.a);
}

@fragment
fn composite_inplace_reactive(in: FullscreenVertexOutput) -> CompositeReactiveOut {
    let pixel = vec2<u32>(in.position.xy);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        discard;
    }
    let layer = layer_at(pixel);
    if untouched(layer) {
        discard;
    }
    let bg = textureLoad(scene, pixel, 0);
    let reactive = legacy_reactivity(layer.accum, layer.trans);
    return CompositeReactiveOut(
        vec4<f32>(legacy_over(bg.rgb, layer.accum, layer.trans), bg.a),
        vec4<f32>(reactive, 0.0, 0.0, 1.0),
    );
}

@fragment
fn fragment_reactive(in: FullscreenVertexOutput) -> CompositeReactiveOut {
    let pixel = vec2<u32>(in.position.xy);
    let bg = textureLoad(scene, pixel, 0);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        return CompositeReactiveOut(bg, vec4<f32>(0.0, 0.0, 0.0, 1.0));
    }
    let layer = layer_at(pixel);
    if untouched(layer) {
        return CompositeReactiveOut(bg, vec4<f32>(0.0, 0.0, 0.0, 1.0));
    }
    let reactive = legacy_reactivity(layer.accum, layer.trans);
    return CompositeReactiveOut(
        vec4<f32>(legacy_over(bg.rgb, layer.accum, layer.trans), bg.a),
        vec4<f32>(reactive, 0.0, 0.0, 1.0),
    );
}
