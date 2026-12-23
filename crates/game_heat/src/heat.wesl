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
    // x the strength, y the hot air's height, z a wave's width, w how fast it rises.
    waves: vec4<f32>,
    // xy the wind in game space, z a gust's length.
    wind: vec4<f32>,
    // x the clock, y where the bending starts, z 1 for the debug view.
    more: vec4<f32>,
    // x the steepest view that hot ground mirrors, in radians.
    mirage: vec4<f32>,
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
// How far a wave of full heat turns the view, in radians. This is taste: real
// hot air turns it far less.
const TURN: f32 = 0.04;
// It never turns the view farther than about this.
const MOST: f32 = 0.003;
// How much higher than wide a wave's turn is, and how much wider than high
// the wave is itself.
const SIDEWAYS: f32 = 0.45;
const WIDER: f32 = 2.6;
// How much of the wind carries the waves.
const CARRIED: f32 = 0.05;
// How much more steeply than a mirror hot air bends a flat view up again.
const LIFTS: f32 = 1.2;
// How much of a mirage's ground is mirrored light.
const MIRRORS: f32 = 0.5;
// How much heat stands between two plumes.
const BETWEEN: f32 = 0.35;
const MIRROR_STEPS: i32 = 14;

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

// How far a pixel's own thing is, or a nearer one beside it. The bending goes
// by this, so both sides of an outline move as one and nothing tears. A
// nearer thing counts less the farther off it is, up to `wide` (a share of
// the picture's height), which is as far as the bending moves anything.
fn reach_round(at: vec2<f32>, own: f32, wide: f32) -> f32 {
    let across = vec2<f32>(view.viewport.w / view.viewport.z, 1.0) * wide;
    var reach = own;
    for (var ring = 1; ring <= 3; ring++) {
        let off = f32(ring) / 3.0;
        for (var n = 0; n < 8; n++) {
            let turn = (f32(n) + 0.5 * f32(ring)) * 0.785398;
            let there = reach_at(at + vec2<f32>(cos(turn), sin(turn)) * across * off);
            reach = min(reach, mix(there, own, smoothstep(0.45, 1.0, off)));
        }
    }
    return reach;
}

// How far the hot air moves what is seen along `way` at `reach` metres: to
// the right and up, in radians. z is the heat it is seen through.
fn bend(way: vec3<f32>, reach: f32) -> vec3<f32> {
    let eye = eye_at();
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
        let ground = ground_at(at.xy);
        let over = max(at.z - ground.x, 0.0);
        let lever = 1.0 - far / reach;
        var hot = ground.y * exp(-over / heat.waves.y) * lever * smoothstep(start, start * 3.0, far);
        if hot < 0.004 {
            continue;
        }
        let along = dot(at.xy, blows);
        // Hot air rises in plumes, which cross the area with the wind as its
        // gusts do, but not at the same places. A gust itself does not change
        // the bending much.
        let plume = gust_at(along + 977.0 * heat.wind.z, dot(at.xy, vec2<f32>(blows.y, -blows.x)), seconds, heat.wind.z);
        hot *= mix(BETWEEN, 1.0, plume);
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
        // Bends that have nothing to do with each other add up as the root of
        // the way. With the logarithm, more shells give the same sum.
        let thick = sqrt(far * log(SHELL_RATIO) / 10.0);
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

fn eye_at() -> vec3<f32> {
    return vec3<f32>(view.world_position.x, -view.world_position.z, view.world_position.y);
}

fn ground_at(at: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(map_tex, smooth_sampler, (at - heat.map.xy) / heat.map.zw, 0.0).xy;
}

// Where a place in game space stands on the picture. z is below 0 behind the
// eye.
fn share_of(at: vec3<f32>) -> vec3<f32> {
    let clip = view.clip_from_world * vec4<f32>(at.x, at.z, -at.y, 1.0);
    let ndc = clip.xy / max(clip.w, 0.001);
    return vec3<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, clip.w);
}

// The mirage at a share of the picture: far, flat and hot ground mirrors what
// stands behind it. w is how much of it covers the ground.
fn mirage_at(place: vec2<f32>) -> vec4<f32> {
    let none = vec4<f32>(0.0);
    // The ground a little below decides, so that a mirage reaches the foot of
    // what stands behind it. A bright line of bare ground would flicker there.
    let share = place + vec2<f32>(0.0, 1.5 / 1080.0);
    let way = way_at(share);
    let long = length(way);
    let dir = way / long;
    let deep = scene_z(share) * long;
    let steepest = heat.mirage.x;
    if dir.z >= 0.0 || -dir.z >= steepest || deep > 6000.0 {
        return none;
    }
    let eye = eye_at();
    let at = eye + dir * deep;
    // How the ground rises along the view, from the picture's next points
    // toward the eye.
    let near_share = share + vec2<f32>(0.0, 2.0 / view.main_pass_viewport.w);
    let near = eye + way_at(near_share) * scene_z(near_share);
    let run = max(length(at.xy - near.xy), 0.001);
    let slope = abs(at.z - near.z) / run;
    // A crest has nothing close behind it, and no mirage lies on it. The
    // ground just before a mirage lies as high as the mirage. A sliver
    // of ground behind a dune's crest would only sparkle.
    let below = share + vec2<f32>(0.0, 5.0 / 1080.0);
    let before = eye + way_at(below) * scene_z(below);
    let strip = (1.0 - smoothstep(0.25, 0.7, abs(before.z - at.z)))
        * smoothstep(0.45, 0.7, scene_z(below) * long / deep)
        * (1.0 - smoothstep(1.2, 1.4, scene_z(share - vec2<f32>(0.0, 3.0 / 1080.0)) * long / deep));
    let ground = ground_at(at.xy);
    let past = max(heat.map.xy - at.xy, at.xy - heat.map.xy - heat.map.zw);
    let outside = smoothstep(0.0, 40.0, max(past.x, past.y));
    let on_ground = max(1.0 - smoothstep(0.3, 0.7, abs(at.z - ground.x)), outside);
    // On the map the ground's slope is that over some metres, or every bump
    // would cut a hole into the mirage.
    let flat = dir.xy / max(length(dir.xy), 0.001) * 5.0;
    let rises = abs(ground_at(at.xy + flat).x - ground_at(at.xy - flat).x) / 10.0;
    let level = mix((1.0 - smoothstep(0.02, 0.05, rises)) * (1.0 - smoothstep(0.3, 0.7, slope)), 1.0 - smoothstep(0.012, 0.03, slope), outside);
    // Only a view that grazes the ground at less than the critical angle is
    // turned up again. Cooler ground has a smaller one.
    let critical = steepest * sqrt(mix(ground.y, 1.0, outside));
    var much = strip * on_ground * level * (1.0 - smoothstep(0.7, 1.0, -dir.z / max(critical, 1e-5)));
    if much < 0.01 {
        return none;
    }
    // It lies in long, low patches that come, join and go. A gust stirs the
    // air and breaks them up.
    let seconds = heat.more.x;
    let side = atan2(dir.y, dir.x) * 13.0;
    let depth = log2(deep) * 4.0;
    let patches = noise3(vec3<f32>(side, depth, seconds * 0.07)).x
        + 0.3 * noise3(vec3<f32>(side * 2.3 + depth, depth * 1.9, seconds * 0.18 + 40.0)).x;
    let blows = heat.wind.xy / max(length(heat.wind.xy), 0.001);
    let gust = gust_at(dot(at.xy, blows), dot(at.xy, vec2<f32>(blows.y, -blows.x)), seconds, heat.wind.z);
    much *= smoothstep(-0.35, 0.35, patches - 0.3 * gust);
    if much < 0.01 {
        return none;
    }
    // Follows the view up from the ground to what it meets.
    let up = normalize(vec3<f32>(dir.xy, max(-dir.z, 0.004) * LIFTS));
    var reached = 0.0;
    var goes = max(0.8, deep * 0.01);
    var seen = share;
    for (var n = 0; n < MIRROR_STEPS; n++) {
        let there = share_of(at + up * goes);
        if there.z <= 0.0 || there.y <= 0.0 || there.x <= 0.0 || there.x >= 1.0 {
            break;
        }
        // Low bumps of the ground itself do not count.
        if scene_z(there.xy) < there.z - 0.2 - 0.03 * goes {
            // It met something between the last two places.
            for (var m = 0; m < 5; m++) {
                let middle = 0.5 * (reached + goes);
                let between = share_of(at + up * middle);
                if scene_z(between.xy) < between.z - 0.2 - 0.03 * middle {
                    goes = middle;
                } else {
                    reached = middle;
                }
            }
            seen = share_of(at + up * goes).xy;
            break;
        }
        seen = there.xy;
        reached = goes;
        goes *= 1.6;
    }
    // What stands before the mirage is not in it.
    much *= smoothstep(0.9, 0.97, scene_z(seen) * long / deep);
    // Uneven air smears the mirrored picture upright. It begins a little
    // higher, or the foot of a wall would mirror the bright sand before it.
    let smear = vec2<f32>(0.0, 1.7 / 1080.0);
    let mirrored = 0.4 * picture_at(seen - smear).rgb + 0.3 * picture_at(seen - 2.0 * smear).rgb + 0.3 * picture_at(seen - 3.0 * smear).rgb;
    return vec4<f32>(min(mirrored, vec3<f32>(1.0)), much * MIRRORS);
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
    let wide = max(1.5 * MOST * 0.5 * view.clip_from_view[1][1] * max(heat.waves.x, 1.0), 2.5 / view.viewport.w);
    let own_reach = min(scene_z(at) * long, FARTHEST);
    var moved = bend(dir, own_reach);
    if heat.more.z > 0.5 {
        return vec4<f32>(own.rgb * 0.3 + vec3<f32>(0.3 * moved.z, 0.0, 0.0) + vec3<f32>(0.0, mirage_at(at).w, 0.0), own.a);
    }
    var source = at;
    var colour = own;
    // Where the view meets no hot air, nothing beside it moves either.
    if moved.z > 0.0 {
        let reach = reach_round(at, own_reach, wide);
        if reach < own_reach * 0.98 {
            moved = bend(dir, reach);
        }
        source += moved.xy * 0.5 * vec2<f32>(view.clip_from_view[0][0], -view.clip_from_view[1][1]);
        colour = picture_at(source);
    }
    let mirage = mirage_at(source);
    return vec4<f32>(mix(colour.rgb, mirage.rgb, mirage.w), colour.a);
}
