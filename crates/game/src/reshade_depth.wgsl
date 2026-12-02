// Rescales the sub-viewport prepass depth (`0..drawn`) into the full-window
// `ViewDepthTexture` for ReShade's depth effects under TAA / DLSS upscaling,
// using unjittered nearest-texel lookup to avoid silhouette halos and jitter.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

struct ReshadeDepthParams {
    drawn: vec2<f32>,
    jitter: vec2<f32>,
}

@group(0) @binding(0) var prepass_depth: texture_depth_2d;
@group(0) @binding(1) var<uniform> params: ReshadeDepthParams;

@fragment
fn fragment(in: FullscreenVertexOutput) -> @builtin(frag_depth) f32 {
    let at = in.uv * params.drawn - params.jitter;
    let dims = vec2<i32>(textureDimensions(prepass_depth));
    let last = min(vec2<i32>(params.drawn), dims) - vec2<i32>(1);
    let pixel = clamp(vec2<i32>(floor(at)), vec2<i32>(0), max(last, vec2<i32>(0)));
    return textureLoad(prepass_depth, pixel, 0);
}
