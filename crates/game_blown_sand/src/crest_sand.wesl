// The veil of sand off the crest of a swell or a dune (`crests.rs`), made
// from a copy of `blown_sand.wesl`. Each quad of the mesh is one puff
// of dust or one grain, numbered in its corners' z. The vertex shader works
// out where it is on its way from its number and the clock.
//
// The edge gives off sand in shreds: a noise over the edge and the moment
// of birth decides where any leaves it. Sand that left side by side flies on
// together, so the shreds keep their shape, tear and thin out. There is no
// surface that could look like cloth or a ribbon.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::{position_world_to_clip, depth_ndc_to_view_z};
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::tone::encode_22;

// The colours of flying sand (`kjk_game::shading_file::FlyingSandLook`, in the
// same order, which says what each one is). A mod sets them in
// `shading/<area>.toml`. No colour that suits one area alone belongs in this
// file.
struct FlyingSandLook {
    colour: vec4<f32>,
    crest: vec4<f32>,
    crest_sky: vec4<f32>,
    rush: vec4<f32>,
    grain_low: vec4<f32>,
    grain_high: vec4<f32>,
    grain_dark: vec4<f32>,
    shade: vec4<f32>,
    veil: vec4<f32>,
    veil_dense: vec4<f32>,
    veil_sky: vec4<f32>,
    foot_low: vec4<f32>,
    foot_high: vec4<f32>,
}

struct Sand {
    // w how far the sand flies, in metres.
    from_reach: vec4<f32>,
    // w a number that makes this place differ from the others.
    to_seed: vec4<f32>,
    // xyz the way the wind blows, w the clock in seconds.
    wind_clock: vec4<f32>,
    // Linear. w its thickness.
    colour: vec4<f32>,
    way1: vec4<f32>,
    sun1: vec4<f32>,
    way2: vec4<f32>,
    sun2: vec4<f32>,
    // w 1 when the main pass is linear.
    soft: vec4<f32>,
    // How much of each sun reaches the sand near the edge, half way and at
    // its end.
    lit1: vec4<f32>,
    lit2: vec4<f32>,
    // How strongly the place blew, from now back.
    blew: array<vec4<f32>, 2>,
    look: FlyingSandLook,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> sand: Sand;

// This share of the quads is dust, the others are grains.
const DUST_SHARE: f32 = 0.55;
// The same strength lies on an edge of a rock or a roof, which is far shorter
// than a stretch of a crest (`edge`).
const EDGE_OPACITY: f32 = 0.17;
// Seconds between two of `blew`.
const MOMENT_S: f32 = 0.5;
// How fast the sand flies once the wind has it, in metres a second.
const SPEED: f32 = 5.2;
// The seconds the wind needs to take it up.
const TAKE_UP_S: f32 = 0.22;
// The opacity of the thickest dust quad and of a grain.
const DUST_OPACITY: f32 = 0.092;
// How much more of the light behind it the dust takes away than it gives
// back. Without it, thin dust in front of a blue sky looks pink.
const SWALLOWS: f32 = 1.32;
// The same for a grain. Without it, far grains turn pink before a blue sky.
const GRAIN_SWALLOWS: f32 = 1.3;
const GRAIN_OPACITY: f32 = 0.85;
// A grain's width in metres, and the least it is drawn at in pixels.
const GRAIN_M: f32 = 0.0085;
const LEAST_PX: f32 = 1.1;
// The size of a pixel at the sand, in metres, up to which all grains are drawn.
const FULL_PIXEL_M: f32 = 0.028;
// How long a grain's streak stays on the screen, in seconds.
const STREAK_S: f32 = 0.010;
// The share of the ground's brightness that the sand has when no sun is
// behind it.
const LEAST_LIGHT: f32 = 1.28;
// The same with a sun behind it. A thin veil scatters more light to the eye
// than the ground that it hides, and that is what makes it seen.
const MOST_LIGHT: f32 = 1.85;
// How much farther than its edge's reach the sand flies.
const FARTHER: f32 = 1.45;
const PI: f32 = 3.14159265;
// From the first distance to the second a place fades out.
const FADE_M: vec2<f32> = vec2<f32>(300.0, 420.0);

struct Varyings {
    @builtin(position) position: vec4<f32>,
    // xy the place in the quad from -1 to 1, z 1 for a grain, w its depth.
    @location(0) at: vec4<f32>,
    // Its light, and its opacity in w.
    @location(1) light: vec4<f32>,
    // Where the noise of the dust is read.
    @location(2) grit: vec2<f32>,
    @location(3) @interpolate(flat) size: f32,
    // The metres that it has flown.
    @location(4) @interpolate(flat) flew: f32,
    // Its colour before the sky.
    @location(5) @interpolate(flat) gold: vec3<f32>,
}

// Whether this is a high edge of the `[blown_sand]` table and no dune's crest.
// Its sand is one thin stream that widens on its way.
fn edge() -> bool {
    return sand.sun2.w > 0.5;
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

fn blew_at(ago: f32) -> f32 {
    let at = clamp(ago / MOMENT_S, 0.0, 6.999);
    let n = u32(at);
    let one = sand.blew[min(n / 4u, 1u)][n % 4u];
    let two = sand.blew[min((n + 1u) / 4u, 1u)][(n + 1u) % 4u];
    return mix(one, two, at - f32(n));
}

// The metres along the crests at `along` of this stretch, which its
// neighbours continue.
fn crest_at(along: f32) -> f32 {
    let edge = sand.to_seed.xyz - sand.from_reach.xyz;
    let p = sand.from_reach.xyz + edge * (along / max(length(edge), 0.1));
    return dot(p.xz, vec2<f32>(-sand.wind_clock.z, sand.wind_clock.x));
}

struct Flight {
    // Where along the edge it left, in metres, and when.
    along: f32,
    born: f32,
    // How soon it sinks, and its own stray, from 0 to 1.
    sinks: f32,
    stray: vec3<f32>,
}

fn flown(age: f32) -> f32 {
    return SPEED * (age - TAKE_UP_S * (1.0 - exp(-age / TAKE_UP_S)));
}

// Where a piece of sand is, `age` seconds after it left the edge.
fn place(f: Flight, age: f32) -> vec3<f32> {
    let line = sand.to_seed.xyz - sand.from_reach.xyz;
    let wide = max(length(line), 0.1);
    let way = sand.wind_clock.xyz;
    let side = vec3<f32>(-way.z, 0.0, way.x);
    let s = flown(age);
    var at = sand.from_reach.xyz + line * (f.along / wide) + way * (s - 0.25);
    // Neighbours in place and moment of birth wander together.
    let q = vec3<f32>(crest_at(f.along) * 0.75, f.born * 1.9, age * 1.15);
    let broad = vec2<f32>(noise(q), noise(q + 31.0)) - 0.5;
    let fine = vec2<f32>(noise(q * 2.7 + 7.0), noise(q * 2.7 + 53.0)) - 0.5;
    let sway = (broad * (0.05 + 0.16 * s) + fine * (0.04 + 0.12 * s)) * select(1.0, 1.4, edge());
    // It skips up off the edge, and its weight takes it down behind it.
    let size = sand.from_reach.w / 3.6;
    // The sand of a high dune stands in the sky over its edge.
    let skip = 0.015 + size * (0.05 + 0.33 * f.stray.x * f.stray.x) * (1.0 - exp(-1.5 * s / size)) * (1.0 - 0.8 * f.sinks);
    let fall = mix(0.05, 0.62, f.sinks) * age * age + select(0.05, 0.35, edge()) * age;
    at += vec3<f32>(0.0, skip - fall + sway.x * 0.75, 0.0) + side * sway.y;
    if edge() {
        at += (f.stray - 0.5) * vec3<f32>(0.3 + 0.38 * s, 0.25 + 0.26 * s, 0.3 + 0.38 * s);
    } else {
        at += (f.stray - 0.5) * vec3<f32>(0.10 + 0.08 * s, 0.02 + 0.03 * s, 0.10 + 0.08 * s);
    }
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
    let grain = f32(id) >= DUST_SHARE * sand.sun1.w;
    let salt = u32(sand.to_seed.w) * 7919u + 13u;
    let own = random4(id * 92821u + salt);
    // Most grains fall out near the edge. The dust goes farther.
    let reach = FARTHER * sand.from_reach.w * select(mix(0.35, 1.15, own.y), mix(0.15, 1.6, pow(own.y, 1.3)), grain);
    // Each veil along the edge flies its own distance.
    let wide = length(sand.to_seed.xyz - sand.from_reach.xyz);
    let strand = noise(vec3<f32>(crest_at(own.w * wide) * 1.6, 3.0, 7.0));
    let life = reach * mix(0.7, 1.9, smoothstep(0.2, 0.8, strand)) / SPEED + TAKE_UP_S;
    let turn = sand.wind_clock.w / life + own.x;
    let round = floor(turn);
    let age = (turn - round) * life;
    let r = random4(pcg(id + salt) ^ pcg(u32(i32(round)) * 40503u));
    let r2 = random4(pcg(id * 31u + salt) ^ pcg(u32(i32(round)) * 9973u));

    var f: Flight;
    f.along = own.w * wide;
    f.born = sand.wind_clock.w - age;
    f.sinks = select(0.5 * r.z, r.z * r.z, grain);
    f.stray = r2.xyz;
    // The shreds. Little sand leaves the two ends of the edge.
    let q = vec3<f32>(crest_at(f.along) * 1.7, f.born * 1.5, 3.0);
    let shred = 0.46 * noise(q * 0.45 + 40.0) + 0.34 * noise(q * 1.3) + 0.20 * noise(q * 4.1 + 17.0);
    let blew = blew_at(age);
    let near_end = min(own.w + 1.0 - sand.lit1.w, 2.0 - own.w - sand.lit2.w);
    let ends = smoothstep(0.0, 0.5, near_end + 0.2 * shred);
    var gives = 0.9 * smoothstep(0.70 - 0.19 * blew, 0.84 - 0.19 * blew, shred) * ends * smoothstep(0.0, 0.35, blew);
    if edge() {
        // Sand that starts side by side stays in one thread.
        let thread = noise(vec3<f32>(f.stray.y * 5.5, f.born * 1.7 + sand.to_seed.w, (f.stray.x + f.stray.z) * 2.6));
        gives = 0.9 * smoothstep(0.46, 0.66, 0.8 * thread + 0.2 * shred) * smoothstep(0.02, 0.75, blew);
    }
    if r.y >= gives {
        return out;
    }
    let share = age / life;
    // Dust fades on its way. A grain stays as solid as it is, and the veil
    // thins because the grains fall out one after another. Half-clear grains
    // would mix with a blue sky to pink.
    let left = select(pow(1.0 - share, 1.8), 1.0 - 0.9 * smoothstep(0.25, 1.0, share), grain);
    var opacity = sand.colour.w * smoothstep(0.0, 0.05, share) * left * select(1.0, EDGE_OPACITY, edge() && !grain);
    // All of the sand is still together at the edge, and would glow there.
    opacity *= mix(0.75, 1.0, smoothstep(0.1, 1.0, flown(age))) * smoothstep(9.0, 24.0, distance(view.world_position, sand.from_reach.xyz));
    let at = place(f, age);
    let to_eye = view.world_position - at;
    let far = max(length(to_eye), 0.05);
    let eye = to_eye / far;
    // What passes over the lens would hang in the sky as specks.
    opacity *= mix(smoothstep(6.0, 15.0, far), smoothstep(30.0, 60.0, far), smoothstep(13.5, 18.0, sand.from_reach.w)) * (1.0 - smoothstep(FADE_M.x, FADE_M.y, far));
    let pixel = 2.0 * far / (view.clip_from_view[1][1] * view.viewport.w);
    // A grain is never drawn smaller than about a pixel. So from afar fewer
    // of them are drawn, or they would pile up into white smoke.
    // Far off none are, or they would hang in the sky as specks.
    if grain && (far > 60.0 || own.z > pow(min(FULL_PIXEL_M / pixel, 1.0), 0.65)) {
        return out;
    }
    let step = place(f, age + 0.03) - at;
    let speed = length(step) / 0.03;
    var along = step - eye * dot(step, eye);
    let seen = length(along) / max(length(step), 1e-4);
    along = select(normalize(cross(eye, vec3<f32>(0.0, 1.0, 0.0))), normalize(along), seen > 0.05);
    if !grain {
        // Always level, or dust that comes at the eye stands up in smears.
        along = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), eye) + vec3<f32>(1e-5, 0.0, 0.0));
    }
    let side = cross(eye, along);
    var half_long: f32;
    var half_wide: f32;
    if grain {
        let width = GRAIN_M * mix(0.5, 1.4, r2.w);
        half_wide = 0.5 * max(width, LEAST_PX * pixel);
        half_long = max(0.5 * speed * STREAK_S * seen, half_wide);
        // Beside the lens a grain would be a white dash across the sky.
        opacity *= smoothstep(1.2, 2.6, far);
        // A grain drawn larger than it is hides less.
        opacity *= GRAIN_OPACITY * max(min(0.5 * width / half_wide, 1.0), 0.95) * mix(0.7, 1.0, r.w);
    } else {
        half_wide = mix(0.05, 0.15, r2.w) * (1.0 + 2.6 * share) * mix(1.0, sand.from_reach.w / 3.6, 0.8);
        half_long = half_wide * mix(1.3, 2.6, r.w);
        // A far stretch has fewer puffs, and each of them is thicker and larger.
        let fewer = 9000.0 / max(sand.sun1.w, 1.0);
        opacity *= min(DUST_OPACITY * pow(fewer, 0.55), 0.5) * mix(0.4, 1.0, r.w);
        half_wide *= pow(fewer, 0.22);
        half_long *= pow(fewer, 0.22);
        // Dust beside the lens would be a wall of fog.
        opacity *= smoothstep(0.4, 2.0, far);
    }
    if !grain && edge() {
        half_wide *= 0.75;
    }
    // Whoever looks along a crest has all of its puffs one behind the other, and
    // they would pile up into a ball.
    let line = sand.to_seed.xyz - sand.from_reach.xyz;
    let end_on = abs(dot(normalize(line + vec3<f32>(1e-4, 0.0, 0.0)), eye));
    opacity *= mix(1.0, 0.16, smoothstep(0.80, 0.97, end_on));
    if !grain && sand.from_reach.w > 14.0 {
        // Off a high dune the sand is thickest at the edge that it leaves.
        opacity *= 0.85 + 2.3 * exp(-flown(age) / 4.0);
    }
    let world = at + along * (corner.x * half_long) + side * (corner.y * half_wide);
    // Sand scatters mostly onward, so it is brightest against a sun.
    let cos1 = dot(-eye, sand.way1.xyz);
    let cos2 = dot(-eye, sand.way2.xyz);
    let sun1 = sand.sun1.rgb * sun_share(sand.lit1.xyz, share);
    let sun2 = sand.sun2.rgb * sun_share(sand.lit2.xyz, share);
    // At most as bright as the same sand on open, sunlit ground.
    let ground = sun1 * max(sand.way1.y, 0.0) + sun2 * max(sand.way2.y, 0.0) + sand.soft.rgb;
    let onward = saturate(max(phase(cos1, 0.55), phase(cos2, 0.55)) / phase(0.9, 0.55));
    let light = ground * mix(LEAST_LIGHT, MOST_LIGHT, onward);
    out.light = vec4<f32>(sand.colour.rgb * sand.look.crest.rgb * light * mix(0.85, 1.0, r2.x), opacity);
    out.at = vec4<f32>(corner.xy, select(0.0, 1.0, grain), dot(at - view.world_position, -view.world_from_view[2].xyz));
    // The grit in the dust is a few centimetres coarse, and never finer than
    // about two pixels.
    out.grit = corner.xy * vec2<f32>(half_long, half_wide) / max(0.018, mix(2.0, 3.6, smoothstep(50.0, 110.0, far)) * pixel) + r2.yz * 200.0;
    out.size = half_wide;
    // When its crest no longer blows, what still hangs in the sky goes too.
    out.flew = flown(age) + 9.0 * (1.0 - smoothstep(0.08, 0.35, blew_at(0.0)));
    // The same colour from every side, or it turns white before a sun.
    out.gold = dot(sand.colour.rgb * sand.look.crest.rgb * ground * LEAST_LIGHT, vec3<f32>(0.25, 0.65, 0.10)) * sand.look.crest_sky.rgb;
    out.position = position_world_to_clip(world);
    return out;
}

// How much of a puff `thick` metres deep lies before the scene.
fn before_scene(clip: vec4<f32>, depth: f32, thick: f32) -> vec2<f32> {
@if(DEPTH_PREPASS) {
    let ndc = textureLoad(depth_prepass_texture, vec2<i32>(clip.xy), 0);
    if ndc <= 0.0 {
        return vec2<f32>(1.0, 0.0);
    }
    return vec2<f32>(saturate((-depth_ndc_to_view_z(ndc) - depth) / thick + 0.5), 1.0);
} @else {
    return vec2<f32>(1.0);
}
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    let r2 = dot(in.at.xy, in.at.xy);
    var shape = saturate(1.0 - r2);
    let before = before_scene(in.position, in.at.w, max(2.0 * in.size, 0.05));
    if in.at.z < 0.5 {
        let grit = 0.6 * noise(vec3<f32>(in.grit, 0.5)) + 0.4 * noise(vec3<f32>(in.grit * 2.3, 9.5));
        // From afar the grit is finer than the eye sees, and would be specks.
        let afar = smoothstep(50.0, 110.0, in.at.w);
        shape = shape * shape * mix(smoothstep(0.42, 0.70, grit) * 2.6, mix(smoothstep(0.30, 0.72, grit) * 1.8, 0.25 + 1.2 * smoothstep(0.25, 0.75, grit), before.y), afar);
        shape *= before.x;
    }
    var cover = saturate(shape * in.light.a);
    let colour_there = in.light.rgb;
    // Before the sky it is as golden as the sand, thickest where it leaves the
    // crest and gone a few metres on. Nothing hangs there on its own.
    // It is torn there, or its top would be round like a cloud's.
    let torn = smoothstep(0.22, 0.68, noise(vec3<f32>(in.grit * 0.37 + 40.0, 2.5)));
    if edge() {
        // Seen from down the wind the whole stream lies over its rock, and would
        // be a ball there.
        cover *= mix(2.4 * (0.35 + 0.65 * torn) * exp(-in.flew / 8.0) * (1.0 - smoothstep(9.0, 16.0, in.flew)), smoothstep(0.2, 6.0, in.flew), before.y);
    } else {
        cover *= mix(1.9 * torn * exp(-in.flew / 4.5) * (1.0 - smoothstep(7.0, 12.0, in.flew)), 1.0, before.y);
    }
    // One puff alone is never solid, or it would be a pale ball.
    cover = min(cover, mix(1.0, 0.5, smoothstep(50.0, 110.0, in.at.w)));
    var colour = mix(in.gold, colour_there, before.y);
    if sand.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
    }
    let taken = min(cover * select(mix(select(SWALLOWS, 1.38, sand.soft.w >= 0.5), SWALLOWS, before.y), GRAIN_SWALLOWS, in.at.z > 0.5), 1.0);
    return vec4<f32>(colour * cover, taken);
}
