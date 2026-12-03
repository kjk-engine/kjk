// Debug visualization of `ViewDepthTexture` (`KJK_RESHADE_DEPTH_DEBUG=1`):
// renders linearized reverse-Z depth to `ViewTarget` so upscaled vs rescaled
// ReShade depth alignment can be inspected directly in screenshots.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

@group(0) @binding(0) var view_depth: texture_depth_2d;

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(view_depth));
    let pixel = clamp(
        vec2<i32>(floor(in.uv * vec2<f32>(dims))),
        vec2<i32>(0),
        max(dims - vec2<i32>(1), vec2<i32>(0)),
    );
    let d = textureLoad(view_depth, pixel, 0);
    // Reverse-Z depth (`near / z`): `0.0` is far/unwritten (black), near is bright.
    // Non-linear tone curve so interior room geometry (1 m .. 30 m) shows clear contrast.
    let v = select(clamp(pow(d * 8.0, 0.45), 0.05, 1.0), 0.0, d <= 1e-7);
    return vec4<f32>(v, v, v, 1.0);
}
