// The glare of what is brighter than white (`glare.rs`), as the eye itself
// scatters it. `gather` takes the bright light out of the picture at half its
// size, `shrink` halves it again and again, and `spread` adds the small
// pictures back up. A sunlit wall gets a soft edge, metal a flash, and a sun
// that no building hides washes out the view, because its disc is far
// brighter than anything else.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct Eyes {
    eye: vec4<f32>,
    more: vec4<f32>,
    // x the glare's strength, y the bleaching's.
    parts: vec4<f32>,
}

struct Used {
    slow: f32,
    quick: f32,
    shown: f32,
    seen: f32,
    between: f32,
    spare: vec3<f32>,
}

@group(0) @binding(0) var<uniform> eyes: Eyes;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> used: Used;
@group(0) @binding(3) var smooth_sampler: sampler;

const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// Light below the first glares not at all, and light above the second fully.
const STARTS: f32 = 0.35;
const WHOLE: f32 = 1.5;
// The brightest sunlit walls are about this bright. People and their clothes
// are often brighter, and what is as bright as the second number does not glare
// at all, so that a face keeps its shading. Only a sun glares fully.
const WALL: f32 = 0.85;
const PEOPLE: f32 = 1.8;
const SUN_STARTS: f32 = 6.0;
const SUN_WHOLE: f32 = 20.0;
// Nothing glares more than this, so that a single bright point cannot flash
// over the whole picture.
const MOST: f32 = 60.0;
// The share of the moment's blindness that the glare follows. With all of it,
// both together would hide what stands in the sun.
const FOLLOWS: f32 = 0.33;
// How much of each larger, softer picture is kept. Below 1 the glare stays
// closer to what causes it.
const WIDE: f32 = 0.85;

fn clean(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), min(c, vec3<f32>(60000.0)), valid);
}

fn bright(uv: vec2<f32>) -> vec3<f32> {
    let c = clean(textureSampleLevel(picture, smooth_sampler, uv, 0.0).rgb) * exp2(used.shown * FOLLOWS);
    let light = max(dot(c, LUMA), 1e-4);
    let wall = min(light, WALL);
    let of_wall = wall * smoothstep(STARTS, WHOLE, wall) * (1.0 - smoothstep(WALL, PEOPLE, light));
    let most = mix(of_wall, min(light, MOST), smoothstep(SUN_STARTS, SUN_WHOLE, light));
    return c * (most / light);
}

@fragment
fn gather(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(picture));
    // Four pairs of pixels. A bright one among dark ones counts less, so that
    // a glint of one pixel does not flicker.
    var sum = vec3<f32>(0.0);
    var share = 0.0;
    for (var i = 0; i < 4; i++) {
        let way = vec2<f32>(f32(i & 1) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0);
        let c = bright(in.uv + way * texel);
        let weight = 1.0 / (1.0 + 0.25 * dot(c, LUMA));
        sum += c * weight;
        share += weight;
    }
    return vec4<f32>(sum / share, 1.0);
}

fn at(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(picture, smooth_sampler, uv, 0.0).rgb;
}

// Thirteen places, weighted so that a small sun stays round.
@fragment
fn shrink(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(picture));
    var near = at(in.uv + vec2(-t.x, -t.y)) + at(in.uv + vec2(t.x, -t.y));
    near += at(in.uv + vec2(-t.x, t.y)) + at(in.uv + vec2(t.x, t.y));
    let f = 2.0 * t;
    var sides = at(in.uv + vec2(-f.x, 0.0)) + at(in.uv + vec2(f.x, 0.0));
    sides += at(in.uv + vec2(0.0, -f.y)) + at(in.uv + vec2(0.0, f.y));
    var corners = at(in.uv + vec2(-f.x, -f.y)) + at(in.uv + vec2(f.x, -f.y));
    corners += at(in.uv + vec2(-f.x, f.y)) + at(in.uv + vec2(f.x, f.y));
    let c = at(in.uv) * 0.125 + near * 0.125 + sides * 0.0625 + corners * 0.03125;
    return vec4<f32>(c, 1.0);
}

// Drawn over the next larger picture, which it is added to.
@fragment
fn spread(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(picture));
    var c = at(in.uv) * 4.0;
    c += (at(in.uv + vec2(-t.x, 0.0)) + at(in.uv + vec2(t.x, 0.0))) * 2.0;
    c += (at(in.uv + vec2(0.0, -t.y)) + at(in.uv + vec2(0.0, t.y))) * 2.0;
    c += at(in.uv + vec2(-t.x, -t.y)) + at(in.uv + vec2(t.x, -t.y));
    c += at(in.uv + vec2(-t.x, t.y)) + at(in.uv + vec2(t.x, t.y));
    return vec4<f32>(c / 16.0 * WIDE, 1.0);
}
