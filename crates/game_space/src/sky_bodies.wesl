// The suns, planets, moons, rings and belts of a star system, and the ships
// that are too far away for their models (`game_space`). Nothing of them has a
// mesh of its own shape. Each one is a flat square, or a cube around the
// camera when it is very large, and this shader works out for each pixel where
// the line of sight meets the body.
//
// All lengths are in radii of the body, so a planet and a rock are the same
// here. `bodies.rs` writes the list of the bodies in each frame. The surface of
// a planet is a cube texture: its colour is the ground, and its alpha says how
// thick the clouds are.
//
// The air is worked out as light that is scattered once. Along the line of
// sight there are `AIR_STEPS` points. Each one gets the light that the air
// between it and the star lets through.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(DOORWAY) import kjk::odyssey_doorway::hidden_by_doorway;
import kjk::tone::{decode_22, encode_22};

struct SkyBody {
    // xyz the way from the camera to its middle, w how far that is.
    way: vec4<f32>,
    // xyz the way from it to its star, w what it is (`SUN` to `HULL`).
    sun: vec4<f32>,
    // Its own axes in the world. w of the first is how high its air is, w of
    // the second how far its clouds have turned, w of the third a number of
    // its own from 0 to 1.
    axis_x: vec4<f32>,
    axis_y: vec4<f32>,
    axis_z: vec4<f32>,
    // rgb the light of a star or a point, or half of the size of a hull. w how
    // strong it is.
    light: vec4<f32>,
    // rgb the light of the star that shines on it.
    sunlight: vec4<f32>,
    // rgb how much of the light one radius of its thickest air scatters.
    air: vec4<f32>,
    // The ring: xyz the way out of its plane, w its inner edge.
    ring_axis: vec4<f32>,
    // rgb its colour, w its outer edge. Without a ring that is 0.
    ring_color: vec4<f32>,
}

struct Skies {
    // x is 1 when the scene is drawn as linear light.
    options: vec4<f32>,
    bodies: array<SkyBody, 96>,
}

const MOST_BODIES: u32 = 96u;

// What a body is, as `bodies.rs` numbers it.
const SUN: u32 = 0u;
const BALL: u32 = 1u;
const POINT: u32 = 2u;
const HULL: u32 = 3u;

const PI: f32 = 3.14159265;
const AIR_STEPS: u32 = 10u;
// The air is thinner by a factor of e at this share of its height.
const THINNER: f32 = 0.22;
// Dust in the air scatters all colours alike, as this share of the strongest
// one.
const DUST: f32 = 0.10;
// How bright the air is, next to a white surface in the light of the star.
const AIR_LIGHT: f32 = 17.0;
// The clouds are so high in the air, as a share of its height.
const CLOUDS_AT: f32 = 0.25;
// The light on the night side, next to that on the day side.
const NIGHT: f32 = 0.0009;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<storage, read> skies: Skies;
// x the place of the body in the list.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> slot: vec4<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var surface_texture: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var surface_sampler: sampler;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @if(BELT) @location(2) normal: vec3<f32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @if(BELT) @location(2) @interpolate(flat) rock: vec3<f32>,
}

fn own_body() -> SkyBody {
    return skies.bodies[min(slot.x, MOST_BODIES - 1u)];
}

@if(!BELT) {
@vertex
fn vertex(vertex: Vertex) -> Varyings {
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0)).xyz;
    return Varyings(position_world_to_clip(world), world, vertex.uv);
}
}

// The rocks of a belt. The square of each rock faces the camera. Its place in
// the belt is `position`, in radii of the belt, and `normal` holds how large
// it is, how bright, and how warm its colour.
@if(BELT) {
// No rock is seen smaller than this. The number is the sine of half the angle.
const LEAST_ROCK: f32 = 0.0013;
// How bright the rocks are. Without this, nobody would see them beside the stars.
const ROCK_LIGHT: f32 = 5.0;
// A rock that is nearer than this fades away, in radii of the belt. The rocks
// near a ship are objects of their own.
const NEAR_ROCK: f32 = 0.004;
// How far from the camera the rocks are drawn, in metres.
const ROCKS_AT: f32 = 46000.0;

@vertex
fn vertex(vertex: Vertex) -> Varyings {
    let belt = own_body();
    let at = vertex.position;
    let from_middle = belt.axis_x.xyz * at.x + belt.axis_y.xyz * at.y + belt.axis_z.xyz * at.z;
    let from_eye = belt.way.xyz * belt.way.w + from_middle;
    let far = max(length(from_eye), 1e-6);
    let way = from_eye / far;
    let sine = vertex.normal.x / far;
    let half = max(sine, LEAST_ROCK);
    // The star is in the middle of the belt. The camera sees the lit side of a
    // rock that is behind the star.
    let lit = 0.35 + 0.65 * (0.5 + 0.5 * dot(way, normalize(from_middle)));
    let small = min(1.0, pow(sine / LEAST_ROCK, 0.35)) * ROCK_LIGHT;
    let shown = small * lit * smoothstep(0.3, 1.0, far / NEAR_ROCK) * vertex.normal.y;
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(way.y) > 0.9);
    let right = normalize(cross(way, helper));
    let top = cross(right, way);
    let world = view.world_position + (way + (right * vertex.uv.x + top * vertex.uv.y) * half) * ROCKS_AT;
    let color = mix(belt.light.rgb, belt.sunlight.rgb * belt.light.rgb, 0.5) * mix(0.8, 1.2, vertex.normal.z);
    return Varyings(position_world_to_clip(world), world, vertex.uv, color * shown * belt.light.w);
}
}

// A number from 0 to 1 for a corner of a grid.
fn corner(at: vec3<f32>) -> f32 {
    let p = fract(at * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = p + dot(p, p.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Smooth hills between the corners of a grid, from 0 to 1.
fn hills(at: vec3<f32>) -> f32 {
    let low = floor(at);
    let part = fract(at);
    let s = part * part * (3.0 - 2.0 * part);
    let a = mix(corner(low), corner(low + vec3<f32>(1.0, 0.0, 0.0)), s.x);
    let b = mix(corner(low + vec3<f32>(0.0, 1.0, 0.0)), corner(low + vec3<f32>(1.0, 1.0, 0.0)), s.x);
    let c = mix(corner(low + vec3<f32>(0.0, 0.0, 1.0)), corner(low + vec3<f32>(1.0, 0.0, 1.0)), s.x);
    let d = mix(corner(low + vec3<f32>(0.0, 1.0, 1.0)), corner(low + vec3<f32>(1.0, 1.0, 1.0)), s.x);
    return mix(mix(a, b, s.y), mix(c, d, s.y), s.z);
}

// How much air is between a point and the edge of the air in a direction, as
// radii of the thickest air. `up` is how high the point is, and `rise` the
// cosine of the angle between the direction and up. The formula is an
// approximation of Chapman's function (C. Schueler, 2012).
fn air_over(up: f32, rise: f32, thins: f32) -> f32 {
    let x = (1.0 + up) / thins;
    let c = sqrt(x * PI * 0.5);
    if rise >= 0.0 {
        return thins * exp(-up / thins) * c / ((c - 1.0) * rise + 1.0);
    }
    let sine = sqrt(max(1.0 - rise * rise, 0.0));
    let lowest = max(sine * x, 1.0);
    let through = 2.0 * sqrt(lowest * PI * 0.5) * exp(min(1.0 / thins - lowest, 0.0));
    let rest = exp(-up / thins) * c / ((c - 1.0) * -rise + 1.0);
    return thins * max(through - rest, 0.0);
}

// How much of the star a point at `at` sees past the planet, from 0 to 1.
fn star_seen(at: vec3<f32>, sun: vec3<f32>) -> f32 {
    let along = dot(at, sun);
    if along >= 0.0 {
        return 1.0;
    }
    return smoothstep(0.996, 1.004, length(at - sun * along));
}

// How much of the light the ring keeps out at `far` from its middle, from 0 to
// 1. `pixel` is how wide a pixel is there.
fn ring_at(b: SkyBody, far: f32, pixel: f32) -> f32 {
    let inner = b.ring_axis.w;
    let outer = b.ring_color.w;
    if far <= inner || far >= outer {
        return 0.0;
    }
    let share = (far - inner) / (outer - inner);
    let sharp = pixel / (outer - inner);
    var thick = 0.0;
    var weight = 0.5;
    var bands = 9.0;
    for (var i = 0u; i < 5u; i++) {
        // Bands that are thinner than a pixel are seen as their mean.
        let kept = 1.0 - smoothstep(0.25, 1.0, bands * sharp);
        thick += (hills(vec3<f32>(share * bands, b.axis_z.w * 91.0 + f32(i), 0.5)) - 0.5) * weight * kept;
        weight *= 0.72;
        bands *= 2.6;
    }
    let edges = smoothstep(0.0, 0.06, share) * (1.0 - smoothstep(0.92, 1.0, share));
    return saturate(0.55 + thick * 1.5) * edges;
}

struct Seen {
    // The light that the body adds.
    light: vec3<f32>,
    // How much of what is behind it is seen.
    through: vec3<f32>,
}

fn over(front: Seen, back: Seen) -> Seen {
    return Seen(front.light + front.through * back.light, front.through * back.through);
}

fn ring_seen(b: SkyBody, at: vec3<f32>, pixel: f32) -> Seen {
    let thick = ring_at(b, length(at), pixel) * 0.93;
    let sun = b.sun.xyz;
    let slant = abs(dot(b.ring_axis.xyz, sun));
    let along = dot(at, sun);
    let shade = select(1.0, smoothstep(0.985, 1.015, length(at - sun * along)), along < 0.0);
    let light = b.ring_color.rgb * b.sunlight.rgb * (0.25 + 0.75 * sqrt(slant)) * shade;
    return Seen(light * thick, vec3<f32>(1.0 - thick));
}

// The clouds over the ground in the direction `at` from the middle.
fn clouds_at(b: SkyBody, at: vec3<f32>, level: f32) -> f32 {
    let own = vec3<f32>(dot(b.axis_x.xyz, at), dot(b.axis_y.xyz, at), dot(b.axis_z.xyz, at));
    let turn = b.axis_y.w;
    let c = cos(turn);
    let s = sin(turn);
    let turned = vec3<f32>(own.x * c - own.y * s, own.x * s + own.y * c, own.z);
    return textureSampleLevel(surface_texture, surface_sampler, turned, level).a;
}

// The ground and its clouds where the line of sight meets the planet. `pixel`
// is how wide a pixel is there.
fn ground_seen(b: SkyBody, way: vec3<f32>, normal: vec3<f32>, nearest: vec3<f32>, near2: f32, pixel: f32) -> vec3<f32> {
    let sun = b.sun.xyz;
    let own = vec3<f32>(dot(b.axis_x.xyz, normal), dot(b.axis_y.xyz, normal), dot(b.axis_z.xyz, normal));
    let slant = max(-dot(normal, way), 0.15);
    let side = f32(textureDimensions(surface_texture).x);
    let level = max(log2(pixel / slant * side / (PI * 0.5)) - 0.3, 0.0);
    let texel = textureSampleLevel(surface_texture, surface_sampler, own, level);
    var color = decode_22(texel.rgb);
    // Near the planet the texels are larger than pixels, and small hills fill
    // them.
    let close = 1.0 - smoothstep(0.0006, 0.0030, pixel);
    if close > 0.0 {
        let rough = hills(own * 260.0) * 0.5 + hills(own * 610.0) * 0.3 + hills(own * 1430.0) * 0.2;
        color *= 1.0 + (rough - 0.5) * 1.1 * close;
    }
    let height = dot(normal, sun);
    let has_air = b.axis_x.w > 0.0;
    let thins = max(b.axis_x.w * THINNER, 1e-4);
    var sunlight = b.sunlight.rgb;
    var sky = vec3<f32>(0.0);
    if has_air {
        let haze = b.air.rgb + vec3<f32>(b.air.w);
        sunlight *= exp(-haze * air_over(0.0, height, thins)) * smoothstep(-0.02, 0.02, height);
        // The bright air lights the ground too.
        sky = b.sunlight.rgb * b.air.rgb / max(max(b.air.r, max(b.air.g, b.air.b)), 1e-4)
            * 0.10 * smoothstep(-0.15, 0.35, height);
    }
    if b.ring_color.w > 0.0 {
        let slope = dot(b.ring_axis.xyz, sun);
        let far = -dot(b.ring_axis.xyz, normal) / select(slope, 1e-4, abs(slope) < 1e-4);
        if far > 0.0 {
            sunlight *= 1.0 - 0.8 * ring_at(b, length(normal + sun * far), max(pixel, 0.004));
        }
    }
    var shade = 1.0;
    if has_air {
        // The shadows of the clouds fall away from the star.
        let above = normalize(normal + sun * b.axis_x.w * CLOUDS_AT / max(height, 0.25));
        shade = 1.0 - 0.55 * clouds_at(b, above, level + 1.0);
    }
    var light = color * (sunlight * max(height, 0.0) * shade + sky + vec3<f32>(NIGHT));
    if has_air {
        let high = 1.0 + b.axis_x.w * CLOUDS_AT;
        let cloud = normalize(nearest - way * sqrt(max(high * high - near2, 0.0)));
        let thick = clouds_at(b, cloud, level);
        if thick > 0.0 {
            // A cloud has a bright side and a dark one.
            let beside = clouds_at(b, normalize(cloud + sun * 0.012), level);
            let relief = clamp(1.0 + (thick - beside) * 1.6, 0.55, 1.35);
            let cloud_height = dot(cloud, sun);
            let lit = sunlight * smoothstep(-0.03, 1.0, cloud_height) * relief * 0.92;
            light = mix(light, lit + sky * 1.4 + vec3<f32>(NIGHT), thick);
        }
    }
    return light;
}

// The air along the line of sight from `first` to `last`. Both count from the
// point of the line that is nearest to the middle.
fn air_seen(b: SkyBody, way: vec3<f32>, nearest: vec3<f32>, first: f32, last: f32) -> Seen {
    let sun = b.sun.xyz;
    let thins = b.axis_x.w * THINNER;
    let haze = b.air.rgb + vec3<f32>(b.air.w);
    let toward = dot(way, sun);
    // Air scatters a little more light forwards and backwards, and dust only
    // forwards.
    let of_air = 0.0596831 * (1.0 + toward * toward);
    let of_dust = 0.0795775 * 0.51 / pow(max(1.49 - 1.4 * toward, 0.05), 1.5);
    let step = (last - first) / f32(AIR_STEPS);
    var passed = 0.0;
    var light = vec3<f32>(0.0);
    for (var i = 0u; i < AIR_STEPS; i++) {
        let at = nearest + way * (first + (f32(i) + 0.5) * step);
        let from_middle = length(at);
        let up = max(from_middle - 1.0, 0.0);
        let thick = exp(-up / thins) * step;
        let seen = star_seen(at, sun);
        if seen > 0.0 {
            let over_it = air_over(up, dot(at, sun) / from_middle, thins);
            light += exp(-haze * (over_it + passed + thick * 0.5)) * thick * seen;
        }
        passed += thick;
    }
    let scattered = b.air.rgb * of_air + vec3<f32>(b.air.w * of_dust);
    return Seen(light * scattered * b.sunlight.rgb * AIR_LIGHT, exp(-haze * passed));
}

fn ball_seen(b: SkyBody, way: vec3<f32>, pixel: f32) -> Seen {
    let along = dot(way, b.way.xyz) * b.way.w;
    let nearest = cross(way, cross(way, b.way.xyz)) * b.way.w;
    let near2 = dot(nearest, nearest);
    let near = sqrt(near2);
    var seen = Seen(vec3<f32>(0.0), vec3<f32>(1.0));

    // The ring is behind the planet or in front of it.
    var ring = seen;
    var ring_along = 1e9;
    if b.ring_color.w > 0.0 {
        let slope = dot(b.ring_axis.xyz, way);
        ring_along = -dot(b.ring_axis.xyz, nearest) / select(slope, 1e-5, abs(slope) < 1e-5);
        if ring_along > -along {
            ring = ring_seen(b, nearest + way * ring_along, pixel / max(abs(slope), 0.05));
        }
    }
    if ring_along > 0.0 {
        seen = ring;
    }
    let air_top = 1.0 + b.axis_x.w;
    if along > 0.0 || b.way.w < air_top {
        // The edge of the ground is as soft as a pixel is wide.
        let covered = saturate((1.0 - near) / pixel + 0.5);
        let deep = sqrt(max(1.0 - near2, 0.0));
        if covered > 0.0 {
            let normal = normalize(nearest - way * deep);
            let ground = Seen(ground_seen(b, way, normal, nearest, near2, pixel) * covered, vec3<f32>(1.0 - covered));
            seen = over(ground, seen);
        }
        if near < air_top && b.axis_x.w > 0.0 {
            let half = sqrt(air_top * air_top - near2);
            let first = max(-half, -along);
            let last = select(half, -deep, near < 1.0);
            seen = over(air_seen(b, way, nearest, first, last), seen);
        }
    }
    if ring_along <= 0.0 {
        seen = over(ring, seen);
    }
    return seen;
}

// The star with its glow. The glow is what a camera sees around a bright
// light, so its colours are stored ones, as in a picture.
fn sun_seen(b: SkyBody, way: vec3<f32>, uv: vec2<f32>, pixel: f32) -> Seen {
    let along = dot(way, b.way.xyz);
    if along <= 0.0 {
        return Seen(vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let far = length(cross(way, b.way.xyz)) * b.way.w;
    let sine = 1.0 / b.way.w;
    // A star that is seen small glows as far as a larger one.
    let widths = far * sine / max(sine, 0.009);
    let kept = 1.0 - smoothstep(0.55, 1.0, length(uv));
    let glow = (1.0 / (1.0 + widths * widths * 0.35) + exp(-widths * 0.10) * 0.12) * kept;
    var light = decode_22(b.light.rgb * glow * b.light.w);
    let disc = max(sine, 0.006) * b.way.w;
    let covered = saturate((disc - far) / pixel + 0.5);
    if covered > 0.0 {
        let deep = sqrt(max(1.0 - (far / disc) * (far / disc), 0.0));
        var face = decode_22(b.light.rgb) * (0.45 + 0.55 * deep) * 6.0;
        if pixel < 0.03 {
            let normal = normalize(cross(way, cross(way, b.way.xyz)) * b.way.w - way * deep);
            let own = vec3<f32>(dot(b.axis_x.xyz, normal), dot(b.axis_y.xyz, normal), dot(b.axis_z.xyz, normal));
            let grain = hills(own * 38.0) * 0.6 + hills(own * 95.0) * 0.4;
            let spots = smoothstep(0.70, 0.80, hills(own * 6.0 + 7.0));
            face *= mix(1.0, (0.75 + 0.5 * grain) * (1.0 - 0.55 * spots), 1.0 - smoothstep(0.01, 0.03, pixel));
        }
        light = mix(light, face, covered);
    }
    return Seen(light, vec3<f32>(1.0 - covered));
}

// A box with the size of a ship. From far away nobody sees that it is one.
fn hull_seen(b: SkyBody, way: vec3<f32>) -> vec4<f32> {
    let eye = -b.way.xyz * b.way.w;
    let start = vec3<f32>(dot(b.axis_x.xyz, eye), dot(b.axis_y.xyz, eye), dot(b.axis_z.xyz, eye));
    let along = vec3<f32>(dot(b.axis_x.xyz, way), dot(b.axis_y.xyz, way), dot(b.axis_z.xyz, way));
    let inverse = 1.0 / select(along, vec3<f32>(1e-5), abs(along) < vec3<f32>(1e-5));
    let near_side = (-sign(inverse) * b.light.xyz - start) * inverse;
    let far_side = (sign(inverse) * b.light.xyz - start) * inverse;
    let enter = max(near_side.x, max(near_side.y, near_side.z));
    let leave = min(far_side.x, min(far_side.y, far_side.z));
    if enter > leave || leave < 0.0 {
        return vec4<f32>(0.0);
    }
    let own = -sign(along) * step(vec3<f32>(enter), near_side);
    let normal = b.axis_x.xyz * own.x + b.axis_y.xyz * own.y + b.axis_z.xyz * own.z;
    let lit = 0.05 + 0.60 * max(dot(normal, b.sun.xyz), 0.0);
    return vec4<f32>(b.sunlight.rgb * lit * b.light.w, 1.0);
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
@if(DOORWAY) {
    // It is in the sky on the other side of a doorway.
    if hidden_by_doorway(in.world) {
        discard;
    }
}
    let linear = skies.options.x > 0.5;
    var seen: Seen;
@if(BELT) {
    let far = length(in.uv);
    let round = saturate(1.0 - far);
    seen = Seen(decode_22(in.rock) * round * round, vec3<f32>(1.0));
} @else {
    let b = own_body();
    let kind = u32(b.sun.w);
    let from_eye = in.world - view.world_position;
    let right = dpdx(from_eye);
    let down = dpdy(from_eye);
    let way = normalize(from_eye);
    // How wide a pixel is at the distance of the body.
    let pixel = max(length(right), length(down)) / length(from_eye) * b.way.w;
    if kind == SUN {
        seen = sun_seen(b, way, in.uv, pixel);
    } else if kind == BALL {
        seen = ball_seen(b, way, pixel);
    } else if kind == POINT {
        let far = saturate(1.0 - length(in.uv));
        seen = Seen(decode_22(b.light.rgb * b.light.w * far * far), vec3<f32>(1.0));
    } else {
        var hull = vec4<f32>(0.0);
        for (var i = 0u; i < 9u; i++) {
            let x = f32(i % 3u) / 3.0 - 1.0 / 3.0;
            let y = f32(i / 3u) / 3.0 - 1.0 / 3.0;
            hull += hull_seen(b, normalize(from_eye + right * x + down * y)) / 9.0;
        }
        seen = Seen(hull.rgb, vec3<f32>(1.0 - hull.a));
    }
}
    let through = dot(seen.through, vec3<f32>(0.3333333));
    if linear {
        return vec4<f32>(seen.light, 1.0 - through);
    }
    // The blending of stored values lets more light through than that of
    // linear light.
    let stored = encode_22(seen.light);
    return vec4<f32>(min(stored, vec3<f32>(1.0)), 1.0 - pow(through, 1.0 / 2.2));
}
