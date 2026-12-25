// The low rush of sand that a strong gust drives over the ground around the
// camera (`rush.rs`, `kjk_game::sand_gust`). A rough trial.
//
// The first quad covers the picture. For each pixel it walks along the line of
// sight through the thin layer of sand that streams over the ground, and adds
// up what flies there. So the sand can be as fine as a pixel. It is torn and
// frayed along the wind at many lengths, in three sheets that fly at speeds of
// their own, so that no pattern slides over the ground like a picture. It
// leaves each crest and comes down behind it (`stream`), and it leaps off the
// ripples. The other quads are single larger grains that flash in the suns.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::{position_world_to_clip, depth_ndc_to_view_z};
@if(DEPTH_PREPASS && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::gusts::{StrongGust, strong_gust, strong_surge};
import kjk::tone::encode_22;

struct Rush {
    strong: StrongGust,
    // xy the land map's low corner in game space, z its texels a metre, w how
    // dense the sand is.
    land: vec4<f32>,
    // Linear. w the number of quads.
    colour: vec4<f32>,
    way1: vec4<f32>,
    sun1: vec4<f32>,
    way2: vec4<f32>,
    sun2: vec4<f32>,
    // rgb the soft light, w 1 when the main pass is linear.
    soft: vec4<f32>,
    // xyz the middle of the ground that is covered (Bevy space), w half its
    // side in metres.
    focus: vec4<f32>,
    // xy where a character stands in game space, w 1 when there is one.
    stands: array<vec4<f32>, 4>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> rush: Rush;
// x the height of the drawn sand, y that of the sand that streams over it, z
// how much the place stands out into the wind.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var land: texture_2d<f32>;
// The ripples' field as the gusts have left it (`kjk_game::sand_relief`).
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var ripples: texture_2d<u32>;

const PI: f32 = 3.14159265;
const GRAIN_M: f32 = 0.0042;
const LEAST_PX: f32 = 1.0;
// How high the streaming sand reaches, and how far from the camera it is
// drawn, in metres. Farther off the crests smoke (`crest_sand.wesl`).
const TOP_M: f32 = 0.80;
const FAR_M: f32 = 75.0;
const MOST_STEPS: i32 = 44;
// The ripples' samples a metre, as in the area's ground file.
const RIPPLES_PER_M: f32 = 128.0;
const NO_LAND: f32 = -500.0;
// How dark the shadow of the thickest sand is on the ground.
const SHADE: f32 = 0.60;
// How far before the sand its shadow runs, in metres.
const SHADOW_AHEAD_M: f32 = 2.6;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    // xy the place in the quad from -1 to 1, z 2 a grain, 3 the stream.
    @location(0) at: vec4<f32>,
    @location(1) light: vec4<f32>,
}

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn random4(n: u32) -> vec4<f32> {
    let a = pcg(n);
    let b = pcg(a);
    let c = pcg(b);
    let d = pcg(c);
    return vec4<f32>(f32(a), f32(b), f32(c), f32(d)) * (1.0 / 4294967295.0);
}

fn hash3(p: vec3<f32>) -> f32 {
    let q = vec3<i32>(p);
    let n = (bitcast<u32>(q.x) * 1597334677u) ^ (bitcast<u32>(q.y) * 3812015801u) ^ (bitcast<u32>(q.z) * 2798796415u);
    return f32(pcg(n) >> 8u) / 16777216.0;
}

fn noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let x = vec2<f32>(0.0, 1.0);
    let low = mix(
        mix(hash3(i), hash3(i + x.yxx), u.x),
        mix(hash3(i + x.xyx), hash3(i + x.yyx), u.x), u.y);
    let high = mix(
        mix(hash3(i + x.xxy), hash3(i + x.yxy), u.x),
        mix(hash3(i + x.xyy), hash3(i + x.yyy), u.x), u.y);
    return mix(low, high, u.z);
}

fn land_texel(at: vec2<i32>) -> vec4<f32> {
    return textureLoad(land, clamp(at, vec2<i32>(0), vec2<i32>(textureDimensions(land)) - 1), 0);
}

// The height of the drawn sand at `game` and that of the stream over it, or
// `NO_LAND` where something stands on the sand.
fn land_at(game: vec2<f32>) -> vec4<f32> {
    let q = (game - rush.land.xy) * rush.land.z - 0.5;
    let c = floor(q);
    let u = q - c;
    let i = vec2<i32>(c);
    let a = land_texel(i);
    let b = land_texel(i + vec2<i32>(1, 0));
    let d = land_texel(i + vec2<i32>(0, 1));
    let e = land_texel(i + vec2<i32>(1, 1));
    if min(min(a.x, b.x), min(d.x, e.x)) <= NO_LAND {
        return vec4<f32>(NO_LAND);
    }
    return mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
}

// Metres along and across the wind from the ripples' centre.
fn lanes(game: vec2<f32>) -> vec2<f32> {
    let rel = game - rush.strong.place.xy;
    let wind = rush.strong.place.zw;
    return vec2<f32>(dot(rel, wind), dot(rel, vec2<f32>(-wind.y, wind.x)));
}

// How high the ripple under `at` (from `lanes`) stands, from 0 to 1.
fn ripple(at: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(ripples));
    let i = vec2<i32>(floor(at * RIPPLES_PER_M)) + size / 2;
    if any(i < vec2<i32>(0)) || any(i >= size) {
        return 0.5;
    }
    return smoothstep(0.26, 0.50, f32(textureLoad(ripples, i, 0).r) / 65535.0);
}

fn speed_of(sheet: f32) -> f32 {
    return 4.3 + 1.25 * sheet;
}

// Where the sand of one of the three sheets comes from: it wanders on its way.
fn flown(at: vec2<f32>, sheet: f32, seconds: f32) -> vec2<f32> {
    let own = sheet * 17.0;
    var q = vec2<f32>(at.x - speed_of(sheet) * seconds, at.y + own);
    q.y += 0.75 * noise(vec3<f32>(q.x * 0.45, q.y * 0.6, seconds * 0.5 + own)) + 0.20 * noise(vec3<f32>(q.x * 1.9, q.y * 2.3, seconds * 0.8 + own));
    return q;
}

// How torn the sand is at `at` in one of the three sheets: shreds of many
// lengths that change while they fly. A surge closes most of the gaps.
fn torn(at: vec2<f32>, sheet: f32, seconds: f32, surge: f32) -> f32 {
    let own = sheet * 17.0;
    let q = flown(at, sheet, seconds);
    let shreds = 0.42 * noise(vec3<f32>(q.x / 1.6, q.y / 1.05, seconds * 0.45 + own))
        + 0.33 * noise(vec3<f32>(q.x / 0.55, q.y / 0.27, seconds * 0.9 + own))
        + 0.25 * noise(vec3<f32>(q.x / 0.19, q.y / 0.085, seconds * 1.7 + own));
    return smoothstep(0.55 - 0.17 * surge, 0.75 - 0.09 * surge, shreds);
}

// Where the broad thick parts of the sand and its holes are, from 0 to 1.
fn broad(game: vec2<f32>) -> f32 {
    let seconds = rush.strong.time.x;
    let q = flown(lanes(game), 0.0, seconds);
    let v = 0.62 * noise(vec3<f32>(q.x / 2.4, q.y / 1.7, seconds * 0.45)) + 0.38 * noise(vec3<f32>(q.x / 0.9, q.y / 0.55, seconds * 0.8));
    return smoothstep(0.38, 0.60, v);
}

// How much sand hangs over the ground at `game`, without its fine shreds.
fn thick(game: vec2<f32>, surge: f32) -> f32 {
    return surge * broad(game);
}

// The shadow that the sand lays on the ground at `game`. The suns stand high,
// so the true one lies under the bright sand that hides it. This one falls
// farther to the side away from them, which is down the wind: a dark edge runs
// over the ripples before each surge, and shows in the holes behind it.
fn shadow(game: vec2<f32>, out: f32) -> f32 {
    let wind = rush.strong.place.zw;
    let before = game - wind * SHADOW_AHEAD_M;
    let blows = strong_gust(rush.strong, before, 0.0) * left_down_wind(before);
    if blows <= 0.0 {
        return 0.0;
    }
    let falls = max(strong_surge(rush.strong, before), 0.5 * out);
    return SHADE * blows * smoothstep(0.05, 0.60, falls) * mix(0.55, 1.0, broad(game - wind * 1.3));
}

// How far a swell's side at `game` turns away from the wind, from 0 to 1. The
// ground's own shade lies there.
fn lee(game: vec2<f32>) -> f32 {
    let step = rush.strong.place.zw * 0.7;
    let slope = (land_at(game - step).x - land_at(game + step).x) / 1.4;
    return smoothstep(0.02, 0.10, slope);
}

// Grains that race over the ground, in rows `wide` metres wide. A streak is as
// long as a grain flies while the eye holds it, so from one frame to the next
// it overlaps itself and is seen to travel. It fades at both ends, and lives
// for about a third of a second.
fn racing(at: vec2<f32>, wide: f32, speed: f32, salt: f32) -> f32 {
    let long = max(0.09, 4.0 * wide);
    let row = floor(at.y / wide);
    let of_row = hash3(vec3<f32>(row, salt, 3.0));
    let x = (at.x - speed * (0.85 + 0.30 * of_row) * rush.strong.time.x) / long + 31.7 * of_row;
    let cell = floor(x);
    let first = hash3(vec3<f32>(cell, row, salt));
    let turn = rush.strong.time.x * (2.4 + 1.6 * first) + 7.0 * first;
    let own = hash3(vec3<f32>(cell, row, salt + 17.0 * (1.0 + floor(turn) % 64.0)));
    if own > 0.34 {
        return 0.0;
    }
    // Each has a length and a brightness of its own.
    let u = (x - cell) / mix(0.35, 1.0, fract(own * 91.7));
    if u >= 1.0 {
        return 0.0;
    }
    let v = at.y / wide - row - 0.5;
    let life = sin(PI * fract(turn));
    let ends = 4.0 * u * (1.0 - u);
    return (0.25 + 1.5 * fract(own * 37.3)) * life * life * ends * ends * saturate(1.3 - 2.6 * abs(v));
}

// The racing grains at `at` (from `lanes`), where a pixel covers `covers`
// metres along and across the wind. They blend into the sheet far off.
fn grains_at(at: vec2<f32>, covers: vec2<f32>) -> f32 {
    let clear = 1.0 - smoothstep(0.10, 0.30, covers.x);
    if clear <= 0.0 {
        return 0.0;
    }
    let level = log2(max(1.25 * covers.y / 0.006, 1.0));
    let low = floor(level);
    let wide = 0.006 * exp2(low);
    // The rows bend, so that they form no straight lines.
    let bent = at + vec2<f32>(0.0, 0.16 * noise(vec3<f32>(at.x * 0.9, at.y * 0.7, rush.strong.time.x * 0.6)));
    let sum = mix(racing(bent, wide, 4.9, low) + racing(bent + 3.3, wide, 6.4, low + 40.0),
        racing(bent, 2.0 * wide, 4.9, low + 1.0) + racing(bent + 3.3, 2.0 * wide, 6.4, low + 41.0), level - low);
    return clear * min(sum, 1.3) * (1.0 - smoothstep(1.3, 2.8, level));
}

// The gust keeps to the open sand: it ends beside and behind it, before the
// large things that stand there.
fn left_down_wind(game: vec2<f32>) -> f32 {
    let at = lanes(game);
    let far = smoothstep(42.0, 58.0, length(at)) * smoothstep(-35.0, -12.0, at.x);
    // The rise before the crawler would keep a strip of dust along it.
    let rise = smoothstep(11.0, 20.0, -at.y) * smoothstep(-6.0, 5.0, at.x);
    return (1.0 - far) * (1.0 - rise);
}

// The sand parts around whoever stands in it, and leaves a calm pocket behind.
// xy where the sand at `game` goes, z how much of it is left there.
fn parted(game: vec2<f32>) -> vec3<f32> {
    let wind = rush.strong.place.zw;
    let beside = vec2<f32>(-wind.y, wind.x);
    var at = game;
    var left = 1.0;
    for (var n = 0u; n < 4u; n++) {
        let who = rush.stands[n];
        let rel = game - who.xy;
        if who.w < 0.5 || dot(rel, rel) > 9.0 {
            continue;
        }
        let down = dot(rel, wind);
        let off = dot(rel, beside);
        let near = exp(-3.0 * off * off) * exp(-0.7 * max(down, -2.0 * down));
        at += beside * (select(-0.40, 0.40, off > 0.0) * near);
        // It closes again farther behind.
        let pocket = smoothstep(-0.05, 0.15, down) * (1.0 - smoothstep(0.8, 2.6, down));
        left *= 1.0 - 0.92 * pocket * (1.0 - smoothstep(0.18, 0.46 - 0.10 * down, abs(off)));
    }
    return vec3<f32>(at, left);
}

// How much sand flies at `game`, `high` metres over the ground, on a metre of
// way. `lift` is how far the stream has left the ground there.
fn sand_at(game: vec2<f32>, high: f32, lift: f32, out: f32, gust: f32, surge: f32, pixel: f32) -> f32 {
    let seconds = rush.strong.time.x;
    let around = parted(game);
    if around.z <= 0.0 {
        return 0.0;
    }
    let at = lanes(around.xy);
    // Off a crest more sand flies, and higher.
    let over = (high - lift) / (1.0 + 1.6 * out);
    // A crest gives sand for as long as the gust blows.
    let full = max(surge, 0.75 * out * (0.60 + 0.40 * surge));
    var sum = 0.0;
    for (var n = 0; n < 3; n++) {
        let sheet = f32(n);
        let middle = 0.022 + 0.055 * sheet + 0.032 * sheet * sheet;
        let deep = 0.030 + 0.030 * sheet + 0.014 * sheet * sheet;
        let off = (over - middle) / deep;
        // Behind a crest the sand comes down and thins.
        let there = select(exp(-off * off), max(exp(-off * off), 0.12 * exp(2.6 * (over - middle))), over < middle && lift > 0.03);
        if there < 0.02 {
            continue;
        }
        let leant = at - vec2<f32>(3.2 * over, 0.9 * over);
        var much = there * torn(leant, sheet, seconds, full);
        much *= select(select(0.26, 0.55, n == 1), 1.0, n == 0);
        // It leaps off a ripple's top and leaves the hollow behind it clear.
        if n == 0 && lift < 0.05 && pixel < 0.03 {
            // A surge fills the hollows, and the tops still show.
            let top = ripple(at - vec2<f32>(0.035, 0.0));
            much *= mix(mix(0.25, 1.6, top), mix(1.5, 0.8, top), surge);
        }
        sum += much;
    }
    // Some grains burst up where the stream strikes a body.
    for (var n = 0u; n < 4u; n++) {
        let who = rush.stands[n];
        let rel = game - who.xy;
        if who.w < 0.5 || dot(rel, rel) > 0.5 {
            continue;
        }
        let down = dot(rel, rush.strong.place.zw);
        let ring = (length(rel) - 0.26) / 0.09;
        let burst = noise(vec3<f32>(rel * 26.0 + vec2<f32>(0.0, 3.0), high * 22.0 - seconds * 9.0));
        sum += 3.5 * exp(-ring * ring) * smoothstep(0.12, -0.12, down) * exp(-high / 0.17) * smoothstep(0.45, 0.8, burst);
    }
    // It is thick in broad parts, and has holes between them.
    sum *= mix(0.30, 1.35, broad(game));
    return sum * mix(mix(0.08, 2.5, surge), mix(2.4, 5.5, surge), out) * around.z * gust
        // Behind a crest it falls through the shade as a curtain.
        * (1.0 + 1.3 * smoothstep(0.03, 0.22, lift)) / (1.0 + 0.6 * lift);
}

fn phase(cosine: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * cosine, 1e-4), 1.5));
}

@vertex
fn vertex(@location(0) corner: vec3<f32>) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let id = u32(corner.z + 0.5);
    if id == 0u {
        // Before everything else, over the whole picture.
        out.position = vec4<f32>(corner.xy, 0.9999, 1.0);
        out.at = vec4<f32>(corner.xy, 3.0, 0.0);
        return out;
    }
    let own = random4(id * 92821u + 17u);
    let more = random4(id * 68917u + 5u);
    let seconds = rush.strong.time.x;
    let wind = rush.strong.place.zw;
    let middle = mix(view.world_position, rush.focus.xyz, 0.45);
    let focus = vec2<f32>(middle.x, -middle.z);
    let side = rush.focus.w * 0.42;
    let speed = mix(4.2, 7.4, own.w);
    var game = own.xy * 2.0 * side + wind * (speed * seconds);
    game = focus + (fract((game - focus) / (2.0 * side) + 0.5) - 0.5) * 2.0 * side;
    // No grain comes or goes in sight at its square's edge.
    let rim = max(abs(game.x - focus.x), abs(game.y - focus.y)) / side;
    let inside = 1.0 - smoothstep(0.72, 0.98, rim);
    let around = parted(game);
    game = around.xy;
    let surge = strong_surge(rush.strong, game);
    let dense = strong_gust(rush.strong, game, 0.0) * mix(0.25, 1.3, surge) * torn(lanes(game), 1.0, seconds, surge) * inside * around.z * min(rush.land.w, 1.5);
    let seen = smoothstep(own.z * 0.9, own.z * 0.9 + 0.12, dense);
    if seen <= 0.0 {
        return out;
    }
    let ground_z = land_at(game).x;
    if ground_z <= NO_LAND {
        return out;
    }
    // A grain hops: it leaves the ground, flies a little and strikes again.
    let beat = mix(0.22, 0.62, more.x);
    let hop = fract(seconds / beat + more.y);
    let top = mix(0.015, 0.30, more.z * more.z * more.z);
    let climb = 4.0 * (1.0 - 2.0 * hop) * top / beat;
    let at = vec3<f32>(game.x, ground_z + 0.02 + 4.0 * hop * (1.0 - hop) * top, -game.y);
    let to_eye = view.world_position - at;
    let far = max(length(to_eye), 0.05);
    let eye = to_eye / far;
    let pixel = 2.0 * far / (view.clip_from_view[1][1] * view.viewport.w);
    let way = vec3<f32>(wind.x * speed, climb, -wind.y * speed);
    var along = way - eye * dot(way, eye);
    let across_eye = length(along) / max(length(way), 1e-4);
    along = select(normalize(cross(eye, vec3<f32>(0.0, 1.0, 0.0))), normalize(along), across_eye > 0.05);
    let beside = cross(eye, along);
    let half_wide = 0.5 * max(GRAIN_M, LEAST_PX * pixel);
    let half_long = max(0.5 * length(way) * 0.004 * across_eye, half_wide);
    // Most grains only add to the stream. One turns a face to the suns now and
    // then, for a moment.
    let turn = fract(more.w * 57.0 + seconds * 1.9);
    let flash = smoothstep(0.90, 0.95, turn) * smoothstep(1.0, 0.95, turn);
    let world = at + along * (corner.x * half_long) + beside * (corner.y * half_wide);
    let ground = rush.sun1.rgb * max(rush.way1.y, 0.0) + rush.sun2.rgb * max(rush.way2.y, 0.0) + rush.soft.rgb;
    out.light = vec4<f32>(rush.colour.rgb * ground * (1.4 + 5.0 * flash), seen * (0.30 + 0.70 * flash) * smoothstep(1.6, 3.0, far));
    out.at = vec4<f32>(corner.xy, 2.0, 0.0);
    out.position = position_world_to_clip(world);
    return out;
}

fn interleaved(at: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(at, vec2<f32>(0.06711056, 0.00583715))));
}

// The stream of sand before the scene at this pixel.
fn stream(clip: vec4<f32>) -> vec4<f32> {
    let uv = (clip.xy - view.viewport.xy) / view.viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let there = view.world_from_clip * vec4<f32>(ndc, 0.01, 1.0);
    let ray = normalize(there.xyz / there.w - view.world_position);
    var end = FAR_M;
    var sky = false;
@if(DEPTH_PREPASS && !MULTISAMPLED) {
    let depth = textureLoad(depth_prepass_texture, vec2<i32>(clip.xy), 0);
    sky = depth <= 0.0;
    if depth > 0.0 {
        let straight = max(dot(ray, -view.world_from_view[2].xyz), 1e-3);
        end = min(end, -depth_ndc_to_view_z(depth) / straight);
    }
}
    let wide = 2.0 / (view.clip_from_view[1][1] * view.viewport.w);
    let shake = interleaved(clip.xy + 5.588 * floor(fract(rush.strong.time.x) * 64.0));
    var t = 0.7;
    var tau = 0.0;
    var meets = 0.0;
    var light = 0.0;
    var gust = -1.0;
    var surge = 0.0;
    let sun = select(rush.way2.xyz, rush.way1.xyz, dot(rush.sun1.rgb, vec3<f32>(1.0)) >= dot(rush.sun2.rgb, vec3<f32>(1.0)));
    var gust_t = -10.0;
    for (var n = 0; n < MOST_STEPS; n++) {
        if t >= end {
            break;
        }
        let at = view.world_position + ray * t;
        let game = vec2<f32>(at.x, -at.z);
        let ground = land_at(game);
        if ground.x <= NO_LAND {
            t += 0.5;
            continue;
        }
        let high = at.y - ground.x;
        let lift = max(ground.y - ground.x, 0.0);
        let above = high - lift - TOP_M;
        if above > 0.0 {
            t += max(above / (max(-ray.y, 0.0) + 0.32), 0.04 + 0.008 * t);
            continue;
        }
        let step = clamp(0.055 / (abs(ray.y) + 0.05), 0.05, 0.8) * (1.0 + 0.03 * t);
        let on = t + shake * step;
        if on < end && high > -0.15 {
            if abs(t - gust_t) > 0.4 + 0.02 * t {
                gust = strong_gust(rush.strong, game, 0.0) * left_down_wind(game);
                surge = strong_surge(rush.strong, game);
                gust_t = t;
            }
            if gust > 0.0 {
                let p = view.world_position + ray * on;
                // Before the sky no sand beside the lens is drawn, or it would
                // hang there as specks. It thins out toward its top.
                let fades = select(smoothstep(0.8, 2.4, on), smoothstep(5.0, 12.0, on), sky)
                    * smoothstep(TOP_M, 0.45 * TOP_M, high - lift) * (1.0 - smoothstep(0.65 * FAR_M, FAR_M, on));
                let more = sand_at(vec2<f32>(p.x, -p.z), high + ray.y * shake * step, lift, ground.z, gust, surge, wide * on) * min(step, end - t) * fades * ground.w;
                if more > 0.0 {
                    // The suns reach the top of the sand. What lies under it
                    // is shaded by what flies between.
                    let up = clamp(high - lift, 0.0, TOP_M);
                    let gap = 0.12 / max(sun.y, 0.3);
                    let cap = thick(vec2<f32>(p.x + sun.x * gap, -(p.z + sun.z * gap)), max(surge, 0.8 * ground.z));
                    light += more * exp(-3.2 * cap * exp(-up / 0.13));
                }
                tau += more;
                meets += more * on;
            }
        }
        t += step;
    }
    // The soft shadow of the sand on the ground under it.
    var shade = 0.0;
    var racing_there = 0.0;
    var speck = 1.0;
    var shaded = 0.0;
    var holes = 1.0;
    var on_ground = false;
    let level_way = normalize(vec2<f32>(ray.x, -ray.z));
    let wind = rush.strong.place.zw;
    let turned = abs(vec2<f32>(dot(level_way, wind), dot(level_way, vec2<f32>(-wind.y, wind.x))));
    if !sky && end < FAR_M {
        let foot = view.world_position + ray * end;
        let game = vec2<f32>(foot.x, -foot.z);
        let ground = land_at(game);
        on_ground = ground.x > NO_LAND && abs(foot.y - ground.x) < 0.16;
        if !on_ground {
            // A boot or a robe is speckled with fine grains that fly past it.
            let size = max(0.007, 1.4 * wide * end);
            let q = vec2<f32>(lanes(game).x - 2.6 * rush.strong.time.x, foot.y + 0.4 * rush.strong.time.x) / size;
            speck = 0.35 + 1.5 * noise(vec3<f32>(q, 3.0)) * noise(vec3<f32>(q * 1.7, 8.0)) * 2.0;
        }
        if on_ground {
            let down = max(-ray.y, 0.02);
            let covers = wide * end * (turned / down + turned.yx);
            // On a smooth sheet just over the ripples, or they would bend the streaks.
            let back = clamp((ground.x + 0.05 - foot.y) / down, -1.5, 0.5 * end);
            racing_there = grains_at(lanes(game - vec2<f32>(ray.x, -ray.z) * back), covers);
            shade = shadow(game, ground.z) * parted(game).z * (1.0 - smoothstep(0.6 * FAR_M, FAR_M, end));
            // Over ground that lies in shade the sand is darker, and its holes
            // are clearer.
            shaded = lee(game);
            let q = flown(lanes(game), 0.0, rush.strong.time.x);
            let fine = 0.6 * noise(vec3<f32>(q.x / 0.62, q.y / 0.50, 4.0)) + 0.4 * noise(vec3<f32>(q.x / 0.21, q.y / 0.17, 6.0));
            holes = mix(1.0, (0.15 + 0.90 * broad(game)) * mix(0.40 + 1.15 * smoothstep(0.25, 0.75, fine), 1.0, smoothstep(18.0, 34.0, end)), shaded);
        }
    }
    let ground = rush.sun1.rgb * max(rush.way1.y, 0.0) + rush.sun2.rgb * max(rush.way2.y, 0.0) + rush.soft.rgb;
    // Shaded sand keeps its warmth.
    var warm = rush.colour.rgb * ground * vec3<f32>(0.17, 0.07, 0.0) * shade;
    if rush.soft.w < 0.5 {
        warm = vec3<f32>(0.0);
    }
    if tau <= 0.0 {
        return vec4<f32>(warm, shade);
    }
    // Along the ground the eye looks through more of it. It stays a veil.
    let mean = meets / tau;
    let tau_seen = tau;
    tau *= 3.6 * min(rush.land.w, 1.5) * mix(0.30, 1.0, saturate(3.2 * abs(ray.y)));
    // The soft layer stays thin. Its grains, its bright top and its shadow
    // show a surge. A body in it can always be made out.
    let most = select(select(0.32, 0.46, on_ground), 0.62, end >= 30.0 || sky);
    let cover = saturate(most * (1.0 - exp(-tau / most)) * speck * holes);
    let race = saturate(0.55 * racing_there * smoothstep(0.10, 0.55, tau));
    let onward = saturate(max(phase(dot(ray, rush.way1.xyz), 0.55), phase(dot(ray, rush.way2.xyz), 0.55)) / phase(0.9, 0.55));
    var colour = rush.colour.rgb * vec3<f32>(1.05, 0.98, 1.02) * ground * mix(0.66, mix(1.34, 1.75, onward), light / tau_seen) * mix(1.0, 0.56, shaded);
    // Over the blue sky it takes a little more than it gives, or it turns pale.
    var taken = min(cover + 0.10 * (1.0 - exp(-1.5 * tau)), 1.0);
    var shown = cover;
    if sky {
        colour = dot(colour, vec3<f32>(0.25, 0.65, 0.10)) * vec3<f32>(1.04, 0.82, 0.33);
        shown = 0.7 * cover;
        taken = min(1.3 * shown, 1.0);
    }
    var bright = rush.colour.rgb * ground * mix(1.75, 1.15, shaded);
    if rush.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
        bright = encode_22(min(bright, vec3<f32>(1.0)));
    }
    // It also takes a little of the suns from the ground under it.
    return vec4<f32>(((warm * (1.0 - taken)) + colour * shown) * (1.0 - race) + bright * race,
        1.0 - (1.0 - taken) * (1.0 - shade) * (1.0 - race));
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    if in.at.z > 2.5 {
        return stream(in.position);
    }
    let shape = saturate(1.0 - dot(in.at.xy, in.at.xy));
    let cover = saturate(shape * in.light.a);
    var colour = in.light.rgb;
    if rush.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
    }
    return vec4<f32>(colour * cover, cover);
}
