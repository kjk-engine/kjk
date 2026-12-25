// Sand that runs over a lip of rock and falls (`falls.rs`). Each quad of the
// mesh is one puff of dust or one grain, numbered in its corners' z. The
// vertex shader works out where it is on its way from its number and the
// clock, as in `blown_sand.wesl`.
//
// At the lip the sand is one thin, clear edge. A noise over the lip and the
// moment of birth decides where it runs thick, so strands form, travel down
// with the sand, and tear into a veil. Where it lands, a little dust rises.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::{position_world_to_clip, depth_ndc_to_view_z};
@if(DEPTH_PREPASS && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::tone::encode_22;

struct Fall {
    // w the height of the ground.
    from_ground: vec4<f32>,
    // w a number that makes this stream differ from the others.
    to_seed: vec4<f32>,
    // The speed it falls at in the end, how far it spreads, how much dust it
    // raises, and the clock in seconds.
    look: vec4<f32>,
    // Linear. w its thickness.
    colour: vec4<f32>,
    way1: vec4<f32>,
    sun1: vec4<f32>,
    way2: vec4<f32>,
    sun2: vec4<f32>,
    // w 1 when the main pass is linear.
    soft: vec4<f32>,
    // How much of each sun reaches the sand at the lip, half way and at the
    // ground. In w of the first, how many seconds from now the newest of
    // `loose` is.
    lit1: vec4<f32>,
    lit2: vec4<f32>,
    // How strongly the stream ran, from now back.
    ran: array<vec4<f32>, 2>,
    // How much sand the shaking ground broke loose at the lip, from the newest
    // moment back.
    loose: array<vec4<f32>, 12>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> fall: Fall;

// The first quads are the dust where the sand lands, the next the soft veil,
// and the others grains.
const LANDS: u32 = 220u;
const VEIL: u32 = 2400u;
// Seconds between two of `ran`.
const MOMENT_S: f32 = 0.5;
// Seconds between two of `loose`.
const JOLT_S: f32 = 0.125;
// The seconds the sand needs to come to its full speed.
const TAKE_UP_S: f32 = 0.45;
// The seconds the dust hangs over the place where the sand lands.
const HANGS_S: f32 = 1.6;
const VEIL_OPACITY: f32 = 0.13;
const DUST_OPACITY: f32 = 0.060;
// How much more of the light behind it the sand takes away than it gives
// back, as in `blown_sand.wesl`.
const SWALLOWS: f32 = 1.15;
const GRAIN_SWALLOWS: f32 = 1.1;
const GRAIN_OPACITY: f32 = 0.85;
const GRAIN_M: f32 = 0.007;
const LEAST_PX: f32 = 1.1;
const FULL_PIXEL_M: f32 = 0.045;
const STREAK_S: f32 = 0.022;
const LEAST_LIGHT: f32 = 0.88;
// The share of the suns' light on the open ground that the sand there throws
// back at the stream. It is what lights a stream in the shade of its lip.
const THROWN_BACK: f32 = 0.42;
const PI: f32 = 3.14159265;
const FADE_M: vec2<f32> = vec2<f32>(130.0, 200.0);

struct Varyings {
    @builtin(position) position: vec4<f32>,
    // xy the place in the quad from -1 to 1, z 1 for a grain, w its depth.
    @location(0) at: vec4<f32>,
    // Its light, and its opacity in w.
    @location(1) light: vec4<f32>,
    @location(2) grit: vec2<f32>,
    @location(3) @interpolate(flat) size: f32,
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

fn ran_at(ago: f32) -> f32 {
    let at = clamp(ago / MOMENT_S, 0.0, 6.999);
    let n = u32(at);
    let one = fall.ran[min(n / 4u, 1u)][n % 4u];
    let two = fall.ran[min((n + 1u) / 4u, 1u)][(n + 1u) % 4u];
    return mix(one, two, at - f32(n));
}

fn loose_at(ago: f32) -> f32 {
    let at = clamp((ago + fall.lit1.w) / JOLT_S, 0.0, 46.999);
    let n = u32(at);
    let one = fall.loose[n / 4u][n % 4u];
    let two = fall.loose[(n + 1u) / 4u][(n + 1u) % 4u];
    return mix(one, two, at - f32(n));
}

// How far the sand has fallen `age` seconds after it left the lip.
fn fallen(age: f32) -> f32 {
    return fall.look.x * (age - TAKE_UP_S * (1.0 - exp(-age / TAKE_UP_S)));
}

// The seconds the sand needs to fall `height` metres.
fn seconds_to_fall(height: f32) -> f32 {
    var age = height / fall.look.x + TAKE_UP_S;
    for (var i = 0; i < 4; i++) {
        let speed = fall.look.x * max(1.0 - exp(-age / TAKE_UP_S), 0.05);
        age += (height - fallen(age)) / speed;
    }
    return max(age, 0.05);
}

// Where sand is that left the lip at `lip`, `down` metres under it.
fn place(lip: vec3<f32>, along: f32, born: f32, age: f32, stray: vec3<f32>, out_way: vec3<f32>, side_way: vec3<f32>) -> vec3<f32> {
    let down = fallen(age);
    let tears = fall.look.y * pow(saturate(down / 11.0), 1.4) * 1.6;
    // Neighbours in place and moment of birth wander together.
    let q = vec3<f32>(along * 1.3 + fall.to_seed.w * 19.0, born * 1.4, age * 0.9);
    let sway = vec2<f32>(noise(q), noise(q + 31.0)) - 0.5;
    var at = lip - vec3<f32>(0.0, down, 0.0);
    at += side_way * (sway.x * 1.6 * tears + (stray.x - 0.5) * (0.03 + 0.9 * tears));
    at += out_way * (0.10 * (1.0 - exp(-2.0 * down)) + sway.y * tears + (stray.y - 0.5) * (0.02 + 0.6 * tears));
    return at;
}

fn phase(cosine: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * cosine, 1e-4), 1.5));
}

fn sun_share(lit: vec3<f32>, share: f32) -> f32 {
    return select(mix(lit.y, lit.z, saturate(share * 2.0 - 1.0)), mix(lit.x, lit.y, share * 2.0), share < 0.5);
}

@vertex
fn vertex(@location(0) corner: vec3<f32>) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let id = u32(corner.z + 0.5);
    let lands = id < LANDS;
    let grain = id >= VEIL;
    let salt = u32(fall.to_seed.w) * 7919u + 13u;
    let own = random4(id * 92821u + salt);
    let edge = fall.to_seed.xyz - fall.from_ground.xyz;
    let wide = max(length(edge), 0.1);
    let level = normalize(vec3<f32>(edge.x, 0.0, edge.z) + vec3<f32>(1e-5, 0.0, 0.0));
    let out_way = vec3<f32>(-level.z, 0.0, level.x);
    let lip = fall.from_ground.xyz + edge * own.w;
    let falls_s = seconds_to_fall(max(lip.y - fall.from_ground.w, 0.2));
    let life = select(falls_s, HANGS_S * mix(0.6, 1.3, own.y), lands);
    let turn = fall.look.w / life + own.x;
    let round = floor(turn);
    let age = (turn - round) * life;
    let share = age / life;
    let r = random4(pcg(id + salt) ^ pcg(u32(i32(round)) * 40503u));
    let r2 = random4(pcg(id * 31u + salt) ^ pcg(u32(i32(round)) * 9973u));
    let along = own.w * wide;
    // The sand that raises the dust left the lip earlier.
    let ago = select(age, age + falls_s, lands);
    let born = fall.look.w - ago;
    let ran = ran_at(ago);
    // The strands. A trickle keeps only the thickest of them.
    let q = vec3<f32>(along * 5.5 + fall.to_seed.w * 11.0, born * 0.45, 3.0);
    let strand = 0.60 * noise(q) + 0.25 * noise(q * vec3<f32>(3.1, 4.0, 1.0) + 17.0) + 0.15 * noise(q * vec3<f32>(7.0, 9.0, 1.0) + 41.0);
    // Some strands run strong and some thin, and that changes slowly.
    let part = noise(vec3<f32>(along * 2.3 + fall.to_seed.w * 7.0, born * 0.06, 23.0));
    let share_of = mix(0.12, 1.0, smoothstep(0.28, 0.72, part));
    let ends = smoothstep(0.0, 0.30, min(own.w, 1.0 - own.w) + 0.24 * (strand - 0.3));
    let runs = smoothstep(0.70 - 0.30 * ran, 0.88 - 0.24 * ran, strand) * ends * share_of * smoothstep(0.0, 0.2, ran);
    // Shaken loose, sand breaks off here and there along the lip, each place a
    // little after the other. A stronger shake opens more places.
    let ragged = noise(vec3<f32>(along * 3.7 + fall.to_seed.w * 5.0, 61.0, 7.0));
    let loose = loose_at(ago + 0.22 * ragged);
    let opened = min(loose, 1.0);
    let breaks = noise(vec3<f32>(along * 1.9 + fall.to_seed.w * 3.0, born * 0.35, 83.0));
    let burst = smoothstep(0.62 - 0.55 * opened, 0.86 - 0.50 * opened, breaks) * mix(0.35, 1.0, smoothstep(0.30, 0.62, strand)) * smoothstep(0.0, 0.30, min(own.w, 1.0 - own.w) + 0.24 * (strand - 0.3)) * smoothstep(0.0, 0.5, loose);
    let gives = max(runs, burst);
    if r.y >= gives {
        return out;
    }
    var at: vec3<f32>;
    var step: vec3<f32>;
    // Clods and dust fall closer together than a quiet stream.
    var opacity = fall.colour.w * (1.0 + 0.8 * burst * min(loose, 2.0));
    if lands {
        let grown = 1.0 - exp(-2.2 * age);
        let foot = place(lip, along, born, falls_s, r2.xyz, out_way, level);
        let away = (r2.xy - 0.5) * 2.0;
        at = vec3<f32>(foot.x, fall.from_ground.w, foot.z) + (level * away.x + out_way * away.y) * 0.7 * grown + vec3<f32>(0.0, 0.10 + 0.55 * r.z * grown, 0.0);
        step = vec3<f32>(0.0, 0.01, 0.0);
        opacity *= fall.look.z * DUST_OPACITY * smoothstep(0.0, 0.12, share) * pow(1.0 - share, 1.6);
    } else {
        at = place(lip, along, born, age, r2.xyz, out_way, level);
        step = place(lip, along, born, age + 0.03, r2.xyz, out_way, level) - at;
        // It loosens before it lands, so no stream ends in a hard edge.
        opacity *= smoothstep(0.0, 0.02, share) * (1.0 - 0.9 * smoothstep(0.86, 1.0, share));
    }
    let to_eye = view.world_position - at;
    let far = max(length(to_eye), 0.05);
    let eye = to_eye / far;
    opacity *= 1.0 - smoothstep(FADE_M.x, FADE_M.y, far);
    let pixel = 2.0 * far / (view.clip_from_view[1][1] * view.viewport.w);
    // From afar fewer grains are drawn, or they would pile up into a wall.
    if grain && own.z > pow(min(FULL_PIXEL_M / pixel, 1.0), 0.65) * mix(0.9, 0.45, share) {
        return out;
    }
    let speed = length(step) / 0.03;
    var line = step - eye * dot(step, eye);
    let seen = length(line) / max(length(step), 1e-4);
    line = select(normalize(cross(eye, vec3<f32>(0.0, 0.0, 1.0)) + vec3<f32>(1e-5, 0.0, 0.0)), normalize(line), seen > 0.05);
    let side = cross(eye, line);
    let torn = smoothstep(0.0, 1.0, share);
    var half_long: f32;
    var half_wide: f32;
    if grain {
        let width = GRAIN_M * mix(0.5, 1.4, r2.w);
        half_wide = 0.5 * max(width, LEAST_PX * pixel);
        half_long = max(0.5 * speed * STREAK_S * seen, half_wide);
        opacity *= GRAIN_OPACITY * max(min(0.5 * width / half_wide, 1.0), 0.9) * mix(0.7, 1.0, r.w);
    } else if lands {
        half_wide = mix(0.12, 0.30, r2.w) * (1.0 + 1.6 * share);
        half_long = half_wide;
        opacity *= mix(0.4, 1.0, r.w) * smoothstep(0.4, 2.0, far);
    } else {
        // Narrow and long at the lip, wider and thinner on the way down.
        half_wide = mix(0.025, 0.060, r2.w) * (1.0 + 5.0 * torn);
        half_long = half_wide * mix(1.0, mix(7.0, 3.0, torn), seen);
        opacity *= VEIL_OPACITY * mix(1.0, 0.20, torn) * mix(0.4, 1.0, r.w) * smoothstep(0.4, 2.0, far);
    }
    let world = at + line * (corner.x * half_long) + side * (corner.y * half_wide);
    let cos1 = dot(-eye, fall.way1.xyz);
    let cos2 = dot(-eye, fall.way2.xyz);
    let height = select(share, 1.0, lands);
    let sun1 = fall.sun1.rgb * sun_share(fall.lit1.xyz, height);
    let sun2 = fall.sun2.rgb * sun_share(fall.lit2.xyz, height);
    // At most as bright as the same sand on open, sunlit ground.
    let ground = sun1 * max(fall.way1.y, 0.0) + sun2 * max(fall.way2.y, 0.0) + fall.soft.rgb;
    let onward = saturate(max(phase(cos1, 0.55), phase(cos2, 0.55)) / phase(0.9, 0.55));
    let open = fall.sun1.rgb * max(fall.way1.y, 0.0) + fall.sun2.rgb * max(fall.way2.y, 0.0);
    let light = ground * mix(LEAST_LIGHT, 1.0, onward) + open * mix(vec3<f32>(1.0), fall.colour.rgb, 0.4) * THROWN_BACK;
    out.light = vec4<f32>(fall.colour.rgb * light * mix(0.85, 1.0, r2.x), opacity);
    out.at = vec4<f32>(corner.xy, select(0.0, 1.0, grain), dot(at - view.world_position, -view.world_from_view[2].xyz));
    out.grit = corner.xy * vec2<f32>(half_long, half_wide) / max(0.018, 2.0 * pixel) + r2.yz * 200.0;
    out.size = half_wide;
    out.position = position_world_to_clip(world);
    return out;
}

// How much of a puff `thick` metres deep lies before the scene.
fn before_scene(clip: vec4<f32>, depth: f32, thick: f32) -> f32 {
@if(DEPTH_PREPASS && !MULTISAMPLED) {
    let ndc = textureLoad(depth_prepass_texture, vec2<i32>(clip.xy), 0);
    if ndc <= 0.0 {
        return 1.0;
    }
    return saturate((-depth_ndc_to_view_z(ndc) - depth) / thick + 0.5);
} @else {
    return 1.0;
}
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    let r2 = dot(in.at.xy, in.at.xy);
    var shape = saturate(1.0 - r2);
    if in.at.z < 0.5 {
        let grit = 0.6 * noise(vec3<f32>(in.grit, 0.5)) + 0.4 * noise(vec3<f32>(in.grit * 2.3, 9.5));
        shape = shape * shape * smoothstep(0.22, 0.80, grit) * 1.7;
        shape *= before_scene(in.position, in.at.w, max(2.0 * in.size, 0.05));
    }
    let cover = saturate(shape * in.light.a);
    var colour = in.light.rgb;
    if fall.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
    }
    let taken = min(cover * select(SWALLOWS, GRAIN_SWALLOWS, in.at.z > 0.5), 1.0);
    return vec4<f32>(colour * cover, taken);
}
