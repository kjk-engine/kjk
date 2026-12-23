// The hot air over sunlit ground (`pass.rs`). It bends the finished picture.
//
// The view of each pixel is followed through shells at fixed distances from
// the eye. In each shell the air is as hot as the ground under it, and less
// so higher up. Waves of warmer and cooler air rise there and turn the view a
// little. A turn far from what is seen moves it more than a turn close to it,
// as a lens does, so nothing near ever bends.

import bevy_render::view::View;
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import kjk::gusts::gust_at;

struct Heat {
    // xy the map's low corner in game space, zw its size in metres.
    map: vec4<f32>,
    // x the strength, y the hot air's height, z a wave's width, w its rise.
    waves: vec4<f32>,
    // xy the wind in game space, z a gust's length, w what a calm leaves.
    wind: vec4<f32>,
    // x the clock, y where the bending starts, z 1 for the debug view.
    more: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<uniform> heat: Heat;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@group(0) @binding(3) var picture: texture_2d<f32>;
@group(0) @binding(4) var map_tex: texture_2d<f32>;
@group(0) @binding(5) var smooth_sampler: sampler;

const SHELLS: i32 = 11;
const SHELL_RATIO: f32 = 1.5;
// The sky counts as this far away, in metres.
const FARTHEST: f32 = 700.0;
// How far a wave of full heat turns the view, in radians.
const TURN: f32 = 0.036;
// It never turns the view farther than about this.
const MOST: f32 = 0.006;
// How much higher than wide a wave's turn is, and how much wider than high
// the wave is itself.
const SIDEWAYS: f32 = 0.45;
const WIDER: f32 = 2.6;
// How much of the wind carries the waves.
const CARRIED: f32 = 0.05;

fn hash3(cell: vec3<i32>) -> vec2<f32> {
    var h = bitcast<vec3<u32>>(cell) * vec3<u32>(1664525u, 747796405u, 2654435769u);
    var x = h.x ^ h.y ^ h.z;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    x = (x >> 22u) ^ x;
    return vec2<f32>(f32(x & 0xffffu), f32(x >> 16u)) / 32767.5 - 1.0;
}

// Two smooth random numbers from -1 to 1.
fn noise3(at: vec3<f32>) -> vec2<f32> {
    let cell = floor(at);
    let f = at - cell;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let c = vec3<i32>(cell);
    let a = mix(mix(hash3(c), hash3(c + vec3(1, 0, 0)), u.x),
        mix(hash3(c + vec3(0, 1, 0)), hash3(c + vec3(1, 1, 0)), u.x), u.y);
    let b = mix(mix(hash3(c + vec3(0, 0, 1)), hash3(c + vec3(1, 0, 1)), u.x),
        mix(hash3(c + vec3(0, 1, 1)), hash3(c + vec3(1, 1, 1)), u.x), u.y);
    return mix(a, b, u.z);
}

// How far the scene is along the view's axis, at a share of the picture. The
// nearest of the four pixels round it counts.
fn scene_z(at: vec2<f32>) -> f32 {
    let corner = view.main_pass_viewport.xy;
    let size = view.main_pass_viewport.zw;
    let low = vec2<i32>(corner);
    let high = vec2<i32>(corner + size) - 1;
    let p = vec2<i32>(floor(corner + at * size - 0.5));
    var depth = 0.0;
    for (var n = 0; n < 4; n++) {
        let q = clamp(p + vec2<i32>(n & 1, n >> 1u), low, high);
        depth = max(depth, textureLoad(depth_tex, q, 0));
    }
    return view.clip_from_view[3][2] / max(depth, 1e-7);
}

// The way of the view through a share of the picture, in game space. It is
// one metre long along the view's axis.
fn way_at(at: vec2<f32>) -> vec3<f32> {
    let ndc = vec2<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
    let eye_way = vec3<f32>(ndc.x / view.clip_from_view[0][0], ndc.y / view.clip_from_view[1][1], -1.0);
    let way = (view.world_from_view * vec4<f32>(eye_way, 0.0)).xyz;
    return vec3<f32>(way.x, -way.z, way.y);
}

fn reach_at(at: vec2<f32>) -> f32 {
    return min(scene_z(at) * length(way_at(at)), FARTHEST);
}

// How far the hot air moves what is seen along `way` at `reach` metres: to
// the right and up, in radians. z is the heat it is seen through.
fn bend(way: vec3<f32>, reach: f32) -> vec3<f32> {
    let eye = vec3<f32>(view.world_position.x, -view.world_position.z, view.world_position.y);
    let seconds = heat.more.x;
    let start = heat.more.y;
    let blows = heat.wind.xy / max(length(heat.wind.xy), 0.001);
    var moved = vec2<f32>(0.0);
    var through = 0.0;
    var far = start * 0.75;
    for (var n = 0; n < SHELLS; n++) {
        far *= SHELL_RATIO;
        if far >= reach {
            break;
        }
        let at = eye + way * far;
        let ground = textureSampleLevel(map_tex, smooth_sampler, (at.xy - heat.map.xy) / heat.map.zw, 0.0).xy;
        let over = max(at.z - ground.x, 0.0);
        let lever = 1.0 - far / reach;
        var hot = ground.y * exp(-over / heat.waves.y) * lever * smoothstep(start, start * 3.0, far);
        if hot < 0.004 {
            continue;
        }
        let along = dot(at.xy, blows);
        let gust = gust_at(along, dot(at.xy, vec2<f32>(blows.y, -blows.x)), seconds, heat.wind.z);
        hot *= mix(heat.wind.w, 1.0, gust);
        // Far waves are larger, or they would be lost between two pixels.
        let grows = sqrt(far / 20.0);
        let wide = heat.waves.z * grows;
        let q = (at.xy - heat.wind.xy * CARRIED * seconds) / wide;
        let up = (at.z - heat.waves.w * grows * seconds) * WIDER / wide;
        let shift = f32(n) * 17.3;
        // The waves lean over each other as they rise, so no row of them
        // climbs the picture as one.
        let lean = noise3(vec3<f32>(q * 0.43 + shift, up * 0.31)).x * 1.4;
        let large = noise3(vec3<f32>(q.x + shift, q.y, up + lean));
        let small = noise3(vec3<f32>(q * 2.1 + lean, up * 1.9 + shift - 0.5 * seconds));
        let turn = large + 0.18 * small;
        let thick = sqrt(far * (SHELL_RATIO - 1.0) / 10.0);
        moved += turn * vec2<f32>(SIDEWAYS, 1.0) * hot * thick;
        through += hot * thick;
    }
    let turned = moved * TURN * heat.waves.x;
    return vec3<f32>(turned / (1.0 + length(turned) / (MOST * max(heat.waves.x, 1.0))), through);
}

// The picture at a share of it, as sharp as the picture itself (Catmull-Rom).
fn picture_at(at: vec2<f32>) -> vec4<f32> {
    let whole = vec2<f32>(textureDimensions(picture));
    let low = view.viewport.xy + 0.5;
    let high = view.viewport.xy + view.viewport.zw - 0.5;
    let p = clamp(view.viewport.xy + at * view.viewport.zw, low, high);
    let middle = floor(p - 0.5) + 0.5;
    let f = p - middle;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let t0 = clamp(middle - 1.0, low, high) / whole;
    let t12 = clamp(middle + w2 / w12, low, high) / whole;
    let t3 = clamp(middle + 2.0, low, high) / whole;
    let centre = textureSampleLevel(picture, smooth_sampler, t12, 0.0);
    let left = textureSampleLevel(picture, smooth_sampler, vec2<f32>(t0.x, t12.y), 0.0);
    let right = textureSampleLevel(picture, smooth_sampler, vec2<f32>(t3.x, t12.y), 0.0);
    let above = textureSampleLevel(picture, smooth_sampler, vec2<f32>(t12.x, t0.y), 0.0);
    let below = textureSampleLevel(picture, smooth_sampler, vec2<f32>(t12.x, t3.y), 0.0);
    let weights = vec4<f32>(w0.x * w12.y, w3.x * w12.y, w12.x * w0.y, w12.x * w3.y);
    let middle_weight = w12.x * w12.y;
    let sum = centre * middle_weight + left * weights.x + right * weights.y + above * weights.z + below * weights.w;
    let sharp = sum / (middle_weight + dot(weights, vec4<f32>(1.0)));
    let least = min(centre, min(min(left, right), min(above, below)));
    let most = max(centre, max(max(left, right), max(above, below)));
    return clamp(sharp, least, most);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let own = textureLoad(picture, vec2<i32>(in.position.xy), 0);
    let at = (in.position.xy - view.viewport.xy) / view.viewport.zw;
    if any(at < vec2<f32>(0.0)) || any(at > vec2<f32>(1.0)) {
        return own;
    }
    let way = way_at(at);
    let long = length(way);
    let dir = way / long;
    var reach = min(scene_z(at) * long, FARTHEST);
    var moved = bend(dir, reach);
    if heat.more.z > 0.5 {
        return vec4<f32>(own.rgb * 0.3 + vec3<f32>(moved.z, 0.2 * moved.z * moved.z, 0.0), own.a);
    }
    let to_share = 0.5 * vec2<f32>(view.clip_from_view[0][0], -view.clip_from_view[1][1]);
    // What comes into view may stand nearer, and then moves less. So a thing's
    // outline wavers as much as the thing does, and one close by stays still.
    for (var n = 0; n < 2; n++) {
        if dot(moved.xy, moved.xy) < 1e-10 {
            return own;
        }
        let there = reach_at(at + moved.xy * to_share);
        if there > reach * 0.93 {
            break;
        }
        reach = there;
        moved = bend(dir, reach);
    }
    let source = at + moved.xy * to_share;
    if reach_at(source) < reach * 0.9 {
        return own;
    }
    return picture_at(source);
}
