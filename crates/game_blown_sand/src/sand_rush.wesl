// The low rush of torn sand that a strong gust drives over the ground around
// the camera (`crests.rs`, `kjk_game::sand_gust`). A rough trial.
//
// Each quad of the mesh is one hopping grain, one torn wisp of dust, or a
// piece of the shadow that the flying sand throws on the ground. The vertex
// shader works out where it is from its number and the clock. How much sand
// flies at a place comes from the gust and from a noise that drifts with the
// wind. The noise has about the same size both ways, so the sand comes in
// torn clouds and never in ribbons.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::{position_world_to_clip, depth_ndc_to_view_z};
@if(DEPTH_PREPASS && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::gusts::{StrongGust, strong_gust};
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
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var land: texture_2d<f32>;

const PI: f32 = 3.14159265;
// The shares of the quads that are shadow and wisps. The rest are grains.
const SHADOWS: f32 = 0.05;
const WISPS: f32 = 0.20;
const GRAIN_M: f32 = 0.0080;
const LEAST_PX: f32 = 1.5;
const NO_LAND: f32 = -500.0;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    // xy the place in the quad from -1 to 1, z 0 a shadow, 1 a wisp, 2 a
    // grain, w its depth.
    @location(0) at: vec4<f32>,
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

fn land_texel(at: vec2<i32>) -> f32 {
    return textureLoad(land, clamp(at, vec2<i32>(0), vec2<i32>(textureDimensions(land)) - 1), 0).r;
}

// The height of the drawn sand at `game`, or `NO_LAND` where something stands
// on it.
fn land_at(game: vec2<f32>) -> f32 {
    let q = (game - rush.land.xy) * rush.land.z - 0.5;
    let c = floor(q);
    let u = q - c;
    let i = vec2<i32>(c);
    let a = land_texel(i);
    let b = land_texel(i + vec2<i32>(1, 0));
    let d = land_texel(i + vec2<i32>(0, 1));
    let e = land_texel(i + vec2<i32>(1, 1));
    if min(min(a, b), min(d, e)) <= NO_LAND {
        return NO_LAND;
    }
    return mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
}

// How much sand flies over `game`, from 0 to 1. `seconds` is the area's clock.
fn flying(game: vec2<f32>, seconds: f32) -> f32 {
    let gust = strong_gust(rush.strong, game, 0.0);
    if gust <= 0.0 {
        return 0.0;
    }
    let wind = rush.strong.place.zw;
    let q = game - wind * (4.4 * seconds);
    // Some tearing across the wind, so that no streak keeps its shape.
    let torn = q + 0.7 * vec2<f32>(noise(vec3<f32>(q * 0.8, seconds * 0.7)), noise(vec3<f32>(q * 0.8 + 31.0, seconds * 0.7)));
    let cloud = 0.52 * noise(vec3<f32>(torn / 3.4, seconds * 0.22))
        + 0.31 * noise(vec3<f32>(torn / 1.15 + 9.0, seconds * 0.5))
        + 0.17 * noise(vec3<f32>(torn / 0.42 + 23.0, seconds * 0.9));
    // Holes of many sizes. Even at its height the sand covers about a third.
    let holes = smoothstep(0.30, 0.62, 0.6 * noise(vec3<f32>(torn / 0.30 + 5.0, seconds * 1.1)) + 0.4 * noise(vec3<f32>(torn / 0.12, 3.0)));
    return gust * smoothstep(0.61 - 0.16 * gust, 0.78 - 0.16 * gust, cloud) * mix(0.35, 1.0, holes);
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
        let near = exp(-4.0 * off * off) * exp(-0.9 * max(down, -2.0 * down));
        at += beside * (select(-0.34, 0.34, off > 0.0) * near);
        let pocket = smoothstep(-0.05, 0.15, down) * (1.0 - smoothstep(0.9, 1.9, down));
        left *= 1.0 - pocket * (1.0 - smoothstep(0.16, 0.36, abs(off)));
    }
    return vec3<f32>(at, left);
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
    let share = f32(id) / max(rush.colour.w, 1.0);
    let shadow = share < SHADOWS;
    let wisp = !shadow && share < SHADOWS + WISPS;
    let own = random4(id * 92821u + 17u);
    let more = random4(id * 68917u + 5u);
    let seconds = rush.strong.time.x;
    let wind = rush.strong.place.zw;
    let half_side = rush.focus.w;
    // More of the grains lie near the middle, where the eye tells them apart.
    // Each keeps its own square, and drifts through it with the wind.
    let close = !shadow && !wisp && more.w < 0.6;
    let near = select(1.0, 0.33, close);
    let middle = mix(view.world_position, rush.focus.xyz, select(1.0, 0.4, close));
    let focus = vec2<f32>(middle.x, -middle.z);
    let side = half_side * near;
    let speed = select(mix(4.2, 7.4, own.w), 4.4, shadow || wisp);
    var game = own.xy * 2.0 * side + wind * (speed * seconds);
    game = focus + (fract((game - focus) / (2.0 * side) + 0.5) - 0.5) * 2.0 * side;
    // No grain comes or goes in sight at its square's edge.
    let rim = max(abs(game.x - focus.x), abs(game.y - focus.y)) / side;
    let inside = 1.0 - smoothstep(0.72, 0.98, rim);

    // The suns stand high, so the shadow lies almost under its sand.
    let around = parted(game);
    let dense = flying(game, seconds) * inside * around.z * min(rush.land.w, 1.5);
    game = around.xy;
    let here = select(dense, dense * 0.98, shadow);
    // Single grains also fly in the thinner parts, where no dust hangs.
    let least = own.z * select(0.80, 0.92, shadow || wisp);
    let seen = smoothstep(least, least + 0.12, here);
    if seen <= 0.0 {
        return out;
    }
    let floor_z = land_at(game);
    if floor_z <= NO_LAND {
        return out;
    }

    if shadow {
        let radius = mix(0.25, 0.8, more.x * more.x);
        let turned = corner.x * wind + corner.y * vec2<f32>(-wind.y, wind.x);
        let spot = game + turned * vec2<f32>(radius);
        let z = land_at(spot);
        if z <= NO_LAND {
            return out;
        }
        let world = vec3<f32>(spot.x, z + 0.07, -spot.y);
        out.position = position_world_to_clip(world);
        out.at = vec4<f32>(corner.xy, 0.0, dot(world - view.world_position, -view.world_from_view[2].xyz));
        out.light = vec4<f32>(0.0, 0.0, 0.0, 0.20 * seen);
        out.grit = corner.xy * radius * 2.2 + more.yz * 200.0;
        out.size = radius;
        return out;
    }

    // A grain hops: it leaves the ground, flies a little and strikes again.
    let beat = mix(0.22, 0.62, more.x);
    let hop = fract(seconds / beat + more.y);
    let top = mix(0.015, 0.34, more.z * more.z * more.z);
    let lift = select(4.0 * hop * (1.0 - hop) * top, mix(0.04, 0.30, more.z * more.z), wisp);
    let climb = select(4.0 * (1.0 - 2.0 * hop) * top / beat, 0.0, wisp);
    let sway = noise(vec3<f32>(game * 1.3, seconds * 1.6)) - 0.5;
    let at_game = game + vec2<f32>(-wind.y, wind.x) * (sway * 0.35);
    let at = vec3<f32>(at_game.x, floor_z + 0.022 + lift, -at_game.y);

    let to_eye = view.world_position - at;
    let far = max(length(to_eye), 0.05);
    let eye = to_eye / far;
    let pixel = 2.0 * far / (view.clip_from_view[1][1] * view.viewport.w);
    let way = vec3<f32>(wind.x * speed, climb, -wind.y * speed);
    var along = way - eye * dot(way, eye);
    let across_eye = length(along) / max(length(way), 1e-4);
    along = select(normalize(cross(eye, vec3<f32>(0.0, 1.0, 0.0))), normalize(along), across_eye > 0.05);
    if wisp {
        // Always level: dust that comes at the eye would otherwise stand up in
        // fingers.
        along = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), eye) + vec3<f32>(1e-5, 0.0, 0.0));
    }
    let beside = cross(eye, along);
    var half_long: f32;
    var half_wide: f32;
    var opacity = seen;
    if wisp {
        half_wide = mix(0.06, 0.24, more.x);
        half_long = half_wide * mix(1.4, 2.9, more.y);
        half_wide *= mix(0.42, 1.0, abs(eye.y));
        opacity *= 0.40 * smoothstep(0.5, 2.2, far);
    } else {
        let width = GRAIN_M * mix(0.55, 1.5, own.w * own.w);
        half_wide = 0.5 * max(width, LEAST_PX * pixel);
        half_long = max(0.5 * length(way) * 0.009 * across_eye, half_wide);
        opacity *= 0.92 * clamp(0.5 * width / half_wide, 0.45, 1.0) * smoothstep(1.4, 2.8, far);
    }
    let world = at + along * (corner.x * half_long) + beside * (corner.y * half_wide);
    let onward = saturate(max(phase(dot(-eye, rush.way1.xyz), 0.55), phase(dot(-eye, rush.way2.xyz), 0.55)) / phase(0.9, 0.55));
    let ground = rush.sun1.rgb * max(rush.way1.y, 0.0) + rush.sun2.rgb * max(rush.way2.y, 0.0) + rush.soft.rgb;
    // Now and then a grain's face throws the sun at the eye.
    let twinkle = select(0.0, 2.6, !wisp && fract(more.w * 57.0 + seconds * 2.3) < 0.07);
    let bright = mix(1.02, 1.42, onward) * select(mix(0.90, 2.05, own.w), 1.40, wisp) + twinkle;
    let tint = select(vec3<f32>(1.0), vec3<f32>(1.05, 0.97, 1.06), wisp);
    out.light = vec4<f32>(rush.colour.rgb * tint * ground * bright, opacity);
    out.at = vec4<f32>(corner.xy, select(2.0, 1.0, wisp), dot(at - view.world_position, -view.world_from_view[2].xyz));
    // Each quad's grit is turned its own way, so that no grid shows.
    let spin = own.w * 6.2831853;
    let grit = corner.xy * vec2<f32>(half_long, half_wide) / max(0.011, 1.15 * pixel);
    out.grit = vec2<f32>(grit.x * cos(spin) - grit.y * sin(spin), grit.x * sin(spin) + grit.y * cos(spin)) + own.xy * 200.0;
    out.size = half_wide;
    out.position = position_world_to_clip(world);
    return out;
}

// How much of a wisp `thick` metres deep lies before the scene, and in y
// whether there is any scene behind it.
fn before_scene(clip: vec4<f32>, depth: f32, thick: f32) -> vec2<f32> {
@if(DEPTH_PREPASS && !MULTISAMPLED) {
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
    var shape = saturate(1.0 - dot(in.at.xy, in.at.xy));
    // Uneven patches, and in them grains with no pattern to them.
    let turned = vec2<f32>(0.8 * in.grit.x - 0.6 * in.grit.y, 0.6 * in.grit.x + 0.8 * in.grit.y);
    let grit = 0.42 * noise(vec3<f32>(in.grit * 0.23, 0.5)) + 0.33 * noise(vec3<f32>(in.grit, 9.5))
        + 0.25 * noise(vec3<f32>(turned * 1.9, 21.5));
    if in.at.z < 0.5 {
        // It fades where its quad runs into a slope.
        let above = saturate(2.0 * before_scene(in.position, in.at.w, 0.2).x - 1.0);
        let cover = shape * shape * smoothstep(0.05, 0.75, grit) * above * 1.3 * in.light.a;
        return vec4<f32>(0.0, 0.0, 0.0, saturate(cover));
    }
    if in.at.z < 1.5 {
        shape = shape * shape * smoothstep(0.24, 0.76, grit) * 1.9;
        let before = before_scene(in.position, in.at.w, max(1.5 * in.size, 0.05));
        shape *= before.x * before.y;
    }
    let cover = saturate(shape * in.light.a);
    var colour = in.light.rgb;
    if rush.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
    }
    return vec4<f32>(colour * cover, min(cover * 1.1, 1.0));
}
