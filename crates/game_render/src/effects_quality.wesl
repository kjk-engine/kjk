// The options' Effects Quality at Low (`effects_quality.rs`). KOTOR's
// emitter particles are drawn into a texture half the frame's width and half
// its height. Its colour holds the particles' light, already multiplied by
// how much each covers. Its alpha holds how much of the scene still shows
// through them (1 where no particle is drawn).
//
// `downsample` makes the half-size depth that particles are tested against.
// Each of its texels keeps the nearest of the four frame pixels under it, so
// a particle behind the edge of a nearer object is hidden there.
//
// `composite` lays the half-size texture over the frame. Each frame pixel
// reads the four half-size texels around it. When their depths agree with
// the pixel's own depth, the four are blended smoothly. When one of them
// lies at another depth (the pixel is at the edge of a nearer object), the
// pixel takes only the texel whose depth is closest to its own. Smoke then
// does not spill over the edge of a character standing in front of it.
//
// `composite_legacy` does the same under Enhanced lighting with TAA, where
// the particles are blended in gamma space as KOTOR blended them
// (`legacy_blend`). The half-size texture's colour then holds their
// gamma-encoded light and its alpha how much of the frame shows through.
// The frame cannot be blended so by the GPU's fixed blend, so the pass reads
// a copy of the frame (`scene`) and writes every pixel of the drawn frame
// (`bounds`) anew.

@if(LEGACY) import kjk::lighting::{legacy_over, legacy_reactivity};

@if(MULTISAMPLED) {
@group(0) @binding(0) var scene_depth: texture_depth_multisampled_2d;
} @else {
@group(0) @binding(0) var scene_depth: texture_depth_2d;
}

@if(COMPOSITE) {
@group(0) @binding(1) var effects: texture_2d<f32>;
@group(0) @binding(2) var effects_depth: texture_depth_2d;
}

@if(LEGACY) {
@group(0) @binding(3) var scene: texture_2d<f32>;
@group(0) @binding(4) var<uniform> bounds: vec4<u32>;
}

// When the depths of the four texels differ from the pixel's by more than
// this part of the distance, the pixel takes the closest texel alone.
const EDGE: f32 = 0.1;

fn depth_at(at: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_depth));
    return textureLoad(scene_depth, clamp(at, vec2(0), size - 1), 0);
}

@fragment
fn downsample(@builtin(position) position: vec4<f32>) -> @builtin(frag_depth) f32 {
    let base = vec2<i32>(position.xy) * 2;
    // Bevy's depth is reversed: the larger value is the nearer.
    return max(
        max(depth_at(base), depth_at(base + vec2(1, 0))),
        max(depth_at(base + vec2(0, 1)), depth_at(base + vec2(1, 1))),
    );
}

@if(COMPOSITE) {
// How far apart two depths are, as a part of the farther one's distance.
// Bevy's reversed depth is the near plane over the distance, so the near
// plane cancels out.
fn gap(a: f32, b: f32) -> f32 {
    return abs(a - b) / max(max(a, b), 1e-7);
}

// A half-size texel where no particle was drawn: no light, and the whole
// frame showing through.
const EMPTY: vec4<f32> = vec4(0.0, 0.0, 0.0, 1.0);

fn half_clamp_bounds() -> vec4<i32> {
    let size = vec2<i32>(textureDimensions(effects));
@if(LEGACY) {
    let half_min = clamp(vec2<i32>(bounds.xy / 2u), vec2(0), size - 1);
    let half_max = clamp(vec2<i32>((bounds.zw + 1u) / 2u) - 1, half_min, size - 1);
    return vec4<i32>(half_min, half_max);
} @else {
    return vec4<i32>(vec2(0), size - 1);
}
}

// The half-size texture at the frame pixel `position`, as the module's
// notes above describe. Where none of the four texels has a particle, it
// is `EMPTY`, and the depths are not read at all.
fn upsampled(position: vec2<f32>) -> vec4<f32> {
    let spot = position * 0.5 - 0.5;
    let base = vec2<i32>(floor(spot));
    let f = spot - floor(spot);
    let hb = half_clamp_bounds();
    var at: array<vec2<i32>, 4>;
    var colours: array<vec4<f32>, 4>;
    var empty = true;
    for (var corner = 0; corner < 4; corner++) {
        at[corner] = clamp(base + vec2(corner & 1, corner >> 1u), hb.xy, hb.zw);
        colours[corner] = textureLoad(effects, at[corner], 0);
        empty = empty && all(colours[corner] == EMPTY);
    }
    if empty {
        return EMPTY;
    }
    let depth = depth_at(vec2<i32>(position));
    var blended = vec4(0.0);
    var closest = EMPTY;
    var closest_gap = 1e9;
    var widest_gap = 0.0;
    for (var corner = 0; corner < 4; corner++) {
        let here = gap(depth, textureLoad(effects_depth, at[corner], 0));
        let wx = select(1.0 - f.x, f.x, (corner & 1) == 1);
        let wy = select(1.0 - f.y, f.y, (corner >> 1u) == 1);
        blended += colours[corner] * (wx * wy);
        if here < closest_gap {
            closest = colours[corner];
            closest_gap = here;
        }
        widest_gap = max(widest_gap, here);
    }
    return select(closest, blended, widest_gap < EDGE);
}

@fragment
fn composite(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return upsampled(position.xy);
}
}

@if(LEGACY) {
struct CompositeReactiveOut {
    @location(0) color: vec4<f32>,
    @location(1) mask: vec4<f32>,
}

// Copies the scene pixel into `bg_copy` only where at least one of the four
// surrounding half-size texels was touched by a particle.
@fragment
fn copy_touched_legacy(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(position.xy);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        discard;
    }
    let spot = position.xy * 0.5 - 0.5;
    let base = vec2<i32>(floor(spot));
    let hb = half_clamp_bounds();
    var empty = true;
    for (var corner = 0; corner < 4; corner++) {
        let at = clamp(base + vec2(corner & 1, corner >> 1u), hb.xy, hb.zw);
        empty = empty && all(textureLoad(effects, at, 0) == EMPTY);
    }
    if empty {
        discard;
    }
    return textureLoad(scene, pixel, 0);
}

@fragment
fn composite_legacy_inplace(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(position.xy);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        discard;
    }
    let half = upsampled(position.xy);
    if all(half == EMPTY) {
        discard;
    }
    let bg = textureLoad(scene, pixel, 0);
    return vec4<f32>(legacy_over(bg.rgb, half.rgb, vec3<f32>(half.a)), bg.a);
}

@fragment
fn composite_legacy_inplace_reactive(@builtin(position) position: vec4<f32>) -> CompositeReactiveOut {
    let pixel = vec2<u32>(position.xy);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        discard;
    }
    let half = upsampled(position.xy);
    if all(half == EMPTY) {
        discard;
    }
    let bg = textureLoad(scene, pixel, 0);
    let trans = vec3<f32>(half.a);
    let reactive = legacy_reactivity(half.rgb, trans);
    return CompositeReactiveOut(
        vec4<f32>(legacy_over(bg.rgb, half.rgb, trans), bg.a),
        vec4<f32>(reactive, 0.0, 0.0, 1.0),
    );
}

@fragment
fn composite_legacy(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(position.xy);
    let bg = textureLoad(scene, pixel, 0);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        return bg;
    }
    let half = upsampled(position.xy);
    // A pixel with no particle over it keeps the frame's value exactly.
    if all(half == EMPTY) {
        return bg;
    }
    return vec4<f32>(legacy_over(bg.rgb, half.rgb, vec3<f32>(half.a)), bg.a);
}

@fragment
fn composite_legacy_reactive(@builtin(position) position: vec4<f32>) -> CompositeReactiveOut {
    let pixel = vec2<u32>(position.xy);
    let bg = textureLoad(scene, pixel, 0);
    if any(pixel < bounds.xy) || any(pixel >= bounds.zw) {
        return CompositeReactiveOut(bg, vec4<f32>(0.0, 0.0, 0.0, 1.0));
    }
    let half = upsampled(position.xy);
    if all(half == EMPTY) {
        return CompositeReactiveOut(bg, vec4<f32>(0.0, 0.0, 0.0, 1.0));
    }
    let trans = vec3<f32>(half.a);
    let reactive = legacy_reactivity(half.rgb, trans);
    return CompositeReactiveOut(
        vec4<f32>(legacy_over(bg.rgb, half.rgb, trans), bg.a),
        vec4<f32>(reactive, 0.0, 0.0, 1.0),
    );
}
}
