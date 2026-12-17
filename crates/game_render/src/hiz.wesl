// The depth pyramid (`hiz.rs`): each texel holds the nearest depth of the
// part of the frame it covers. Its first level covers the main pass's
// viewport in cells of the same share of the frame at any resolution, and
// each next level halves it. The reflections march their rays through it
// (`ssr_march.wesl`).

@if(HIZ_FIRST) {
// x and y: the viewport's corner in pixels of the depth, z and w: its size.
struct HizParams {
    viewport: vec4<f32>,
}

@group(0) @binding(0) var depth_tex: texture_depth_2d;
@group(0) @binding(1) var level_out: texture_storage_2d<r32float, write>;
@group(0) @binding(2) var<uniform> hiz: HizParams;

// The most depth pixels a first-level cell reads along each side. A cell is
// 1.25 pixels wide at 1280 by 720 and 3.75 at 3840 by 2160.
const MOST_SIDE: i32 = 6;

@compute @workgroup_size(8, 8)
fn first(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(level_out);
    if any(id.xy >= size) {
        return;
    }
    let cell = vec2<f32>(id.xy);
    let cells = vec2<f32>(size);
    let last = vec2<i32>(textureDimensions(depth_tex)) - vec2<i32>(1);
    let lo = clamp(vec2<i32>(floor(hiz.viewport.xy + cell / cells * hiz.viewport.zw)), vec2<i32>(0), last);
    let hi = clamp(
        vec2<i32>(ceil(hiz.viewport.xy + (cell + vec2<f32>(1.0)) / cells * hiz.viewport.zw)) - vec2<i32>(1),
        lo,
        min(last, lo + vec2<i32>(MOST_SIDE - 1)),
    );
    // Bevy's depth is reversed: the nearest surface has the largest value.
    var nearest = 0.0;
    for (var y = lo.y; y <= hi.y; y++) {
        for (var x = lo.x; x <= hi.x; x++) {
            nearest = max(nearest, textureLoad(depth_tex, vec2<i32>(x, y), 0i));
        }
    }
    textureStore(level_out, id.xy, vec4<f32>(nearest, 0.0, 0.0, 0.0));
}
} @else {
@group(0) @binding(0) var level_in: texture_2d<f32>;
@group(0) @binding(1) var level_out: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn down(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(level_out);
    if any(id.xy >= size) {
        return;
    }
    let last = vec2<i32>(textureDimensions(level_in)) - vec2<i32>(1);
    let at = vec2<i32>(id.xy) * 2;
    let a = textureLoad(level_in, min(at, last), 0i).r;
    let b = textureLoad(level_in, min(at + vec2<i32>(1, 0), last), 0i).r;
    let c = textureLoad(level_in, min(at + vec2<i32>(0, 1), last), 0i).r;
    let d = textureLoad(level_in, min(at + vec2<i32>(1, 1), last), 0i).r;
    textureStore(level_out, id.xy, vec4<f32>(max(max(a, b), max(c, d)), 0.0, 0.0, 0.0));
}
}
