// Rain running off the meshes (`rain_runoff.rs`). Each drip point draws
// `SLOTS` quads, numbered in their vertices' z. A point with little water
// lets drops hang under its edge, fall and splash. A point past the stream's
// water pours a ribbon along its arc, broken into dashes as it falls, and
// splashes where the arc lands. The debug view draws each drip edge instead,
// coloured by its water.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import bevy_pbr::render::view_transformations::position_world_to_clip;

struct GpuLight {
    position_radius: vec4<f32>,
    color_multiplier: vec4<f32>,
    kind: vec4<u32>,
    way: vec4<f32>,
    unseen: vec4<u32>,
    aim: vec4<f32>,
}

struct LightList {
    flash_at: vec4<f32>,
    flash_colour: vec4<f32>,
    sun_pos_valid: vec4<f32>,
    sun_color: vec4<f32>,
    count: u32,
    enhanced: u32,
    combat_count: u32,
    visual_scales: u32,
    lights: array<GpuLight, 32>,
}

struct RunoffCone {
    at_length: vec4<f32>,
    way_cos: vec4<f32>,
    colour: vec4<f32>,
}

struct Runoff {
    counts: vec4<u32>,
    fall: vec4<f32>,
    shape: vec4<f32>,
    flow: vec4<f32>,
    look: vec4<f32>,
    ambient: vec4<f32>,
    tint: vec4<f32>,
    cones: array<RunoffCone, 8>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> runoff: Runoff;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> lights: LightList;
// Three per drip point: (origin, seconds to land, negative when it does not),
// (launch velocity, water), (the edge's far end, random number).
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<storage, read> points: array<vec4<f32>>;

const SUN_RADIUS: f32 = 100.0;
const MAX_LIGHTS: u32 = 32u;
const MAX_CONES: u32 = 8u;
const MIN_PIXELS: f32 = 1.2;
const FORWARD_G: f32 = 0.6;
const EVERY_WAY: f32 = 0.35;
// A stream's ribbon pieces; its other slots are splashes.
const RIBBON: u32 = 7u;

const DROP: u32 = 0u;
const BEAD: u32 = 1u;
const SPLASH: u32 = 2u;
const EDGE: u32 = 3u;
const STREAM: u32 = 4u;

struct Vertex {
    @location(0) position: vec3<f32>,
}

struct Out {
    @builtin(position) clip: vec4<f32>,
    // x across the quad (-1 to 1), y along it (0 to 1).
    @location(0) at: vec2<f32>,
    @location(1) light: vec3<f32>,
    // x the kind, y a stream's release time or a splash's age, z how far a
    // stream has broken into drops, w the point's random number.
    @location(2) extra: vec4<f32>,
}

fn scatter(travel: vec3<f32>, to_eye: vec3<f32>) -> f32 {
    let c = dot(travel, to_eye);
    let g2 = FORWARD_G * FORWARD_G;
    let hg = (1.0 - g2) / pow(max(1.0 + g2 - 2.0 * FORWARD_G * c, 1e-4), 1.5);
    return EVERY_WAY + 0.5 * hg;
}

fn decoded(colour: vec3<f32>) -> vec3<f32> {
    return pow(max(colour, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// The light water at `at` sends toward the eye, as `rain_fall.wesl` lights
// a drop.
fn water_light(at: vec3<f32>, to_eye: vec3<f32>) -> vec3<f32> {
    var sum = runoff.ambient.rgb;
    let count = min(lights.count, MAX_LIGHTS);
    for (var i = 0u; i < count; i++) {
        let light = lights.lights[min(i, MAX_LIGHTS - 1u)];
        let radius = light.position_radius.w;
        if radius >= SUN_RADIUS || radius <= 0.0 {
            continue;
        }
        let to_light = light.position_radius.xyz - at;
        let distance = length(to_light);
        if distance >= radius {
            continue;
        }
        let falloff = (radius * radius) / ((radius + distance) * (radius + distance))
            * (1.0 - smoothstep(0.9 * radius, radius, distance));
        let colour = decoded(light.color_multiplier.rgb) * light.color_multiplier.w;
        sum += runoff.look.y * colour * falloff * scatter(-to_light / max(distance, 1e-3), to_eye);
    }
    if lights.flash_at.w > 0.0 {
        let to_flash = lights.flash_at.xyz - at;
        let distance = length(to_flash);
        let falloff = saturate(1.0 - distance / lights.flash_at.w);
        sum += decoded(lights.flash_colour.rgb) * falloff * falloff
            * scatter(-to_flash / max(distance, 1e-3), to_eye);
    }
    let cones = min(u32(runoff.look.w), MAX_CONES);
    for (var i = 0u; i < cones; i++) {
        let cone = runoff.cones[min(i, MAX_CONES - 1u)];
        let from_apex = at - cone.at_length.xyz;
        let along = dot(from_apex, cone.way_cos.xyz);
        let length_m = cone.at_length.w;
        if along <= 0.0 || along >= length_m {
            continue;
        }
        let distance = length(from_apex);
        let off_axis = along / max(distance, 1e-3);
        let half_cos = cone.way_cos.w;
        let inside = smoothstep(half_cos, mix(half_cos, 1.0, 0.55), off_axis);
        let reach = 1.0 - smoothstep(0.55 * length_m, length_m, along);
        let falloff = 1.0 / (1.0 + 0.08 * distance * distance);
        sum += runoff.look.z * cone.colour.rgb * (inside * reach * falloff)
            * scatter(from_apex / max(distance, 1e-3), to_eye);
    }
    return sum;
}

// Where water launched at `origin` with `launch` is after `t` seconds: it
// falls under gravity, and its way across takes the wind's over the drag's
// time. `rain_runoff::arc` traces the same path.
fn arc(origin: vec3<f32>, launch: vec3<f32>, t: f32) -> vec3<f32> {
    let wind = runoff.fall.xyz;
    let drag = runoff.shape.w;
    let k = drag * (1.0 - exp(-t / drag));
    let across = wind.xz * t + (launch.xz - wind.xz) * k;
    return vec3<f32>(origin.x + across.x, origin.y + launch.y * t - 0.5 * runoff.fall.w * t * t, origin.z + across.y);
}

fn arc_velocity(launch: vec3<f32>, t: f32) -> vec3<f32> {
    let wind = runoff.fall.xyz;
    let e = exp(-t / runoff.shape.w);
    let across = wind.xz + (launch.xz - wind.xz) * e;
    return vec3<f32>(across.x, launch.y - runoff.fall.w * t, across.y);
}

// Metres a pixel covers `distance` metres from the eye.
fn pixel_at(distance: f32) -> f32 {
    return 2.0 * distance / (view.clip_from_view[1][1] * view.viewport.w);
}

fn side_of(axis: vec3<f32>, to_eye: vec3<f32>) -> vec3<f32> {
    var side = cross(axis, to_eye);
    if length(side) < 1e-4 {
        side = cross(vec3<f32>(1.0, 0.0, 0.0), to_eye);
    }
    return normalize(side);
}

// Blue for the odd drop, through cyan, green and yellow, to red for a
// stream.
fn ramp(s: f32) -> vec3<f32> {
    let x = saturate(s) * 4.0;
    let a = vec3<f32>(0.05, 0.15, 1.0);
    let b = vec3<f32>(0.0, 0.9, 1.0);
    let c = vec3<f32>(0.1, 1.0, 0.1);
    let d = vec3<f32>(1.0, 0.95, 0.0);
    let e = vec3<f32>(1.0, 0.05, 0.0);
    if x < 1.0 {
        return mix(a, b, x);
    } else if x < 2.0 {
        return mix(b, c, x - 1.0);
    } else if x < 3.0 {
        return mix(c, d, x - 2.0);
    }
    return mix(d, e, x - 3.0);
}

// A quad along `axis` from `tail` to `head`, `width` wide, facing the eye.
fn streak(tail: vec3<f32>, head: vec3<f32>, width: f32, corner: vec2<f32>) -> vec3<f32> {
    let eye = view.world_position;
    let mid = 0.5 * (tail + head);
    let axis = normalize(head - tail + vec3<f32>(0.0, -1e-5, 0.0));
    let side = side_of(axis, normalize(eye - mid));
    return mix(tail, head, corner.y + 0.5) + side * (corner.x * width);
}

// An upright quad standing on `foot`, `width` wide and `height` tall,
// facing the eye.
fn standing(foot: vec3<f32>, width: f32, height: f32, corner: vec2<f32>) -> vec3<f32> {
    let side = side_of(vec3<f32>(0.0, 1.0, 0.0), normalize(view.world_position - foot));
    return foot + side * (corner.x * width) + vec3<f32>(0.0, (corner.y + 0.5) * height, 0.0);
}

@vertex
fn vertex(vertex: Vertex) -> Out {
    var out: Out;
    out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.at = vec2<f32>(0.0);
    out.light = vec3<f32>(0.0);
    out.extra = vec4<f32>(0.0);

    let slots = runoff.counts.y;
    let id = u32(vertex.position.z);
    let corner = vertex.position.xy;
    let point = id / slots;
    let slot = id % slots;
    if point >= runoff.counts.x {
        return out;
    }
    let last = arrayLength(&points) - 1u;
    let p0 = points[min(point * 3u, last)];
    let p1 = points[min(point * 3u + 1u, last)];
    let p2 = points[min(point * 3u + 2u, last)];
    let origin = p0.xyz;
    let landed = p0.w > 0.0;
    let fall_s = abs(p0.w);
    let launch = p1.xyz;
    let water = p1.w;
    let seed = p2.w;
    let eye = view.world_position;
    out.at = vec2<f32>(corner.x * 2.0, corner.y + 0.5);
    out.extra.w = seed;

    if runoff.counts.z == 1u {
        if slot != 0u {
            return out;
        }
        let far = p2.xyz;
        let near = 2.0 * origin - far;
        let distance = max(length(eye - origin), 0.05);
        let width = max(0.025, 2.0 * pixel_at(distance));
        let world = streak(near, far, width, corner);
        // Pulled toward the eye so the line is not lost in its own edge.
        out.clip = position_world_to_clip(world + normalize(eye - world) * 0.03);
        out.light = ramp((log2(max(water, 1e-4)) + 6.6) / 9.0) * 2.5;
        out.extra.x = f32(EDGE);
        return out;
    }

    let to_eye_o = eye - origin;
    let light = water_light(origin, to_eye_o / max(length(to_eye_o), 0.05)) * runoff.tint.rgb * runoff.look.x;
    let drop_w = runoff.shape.x;
    let life = runoff.flow.w;
    let splash = runoff.flow.z;

    if water >= runoff.flow.y {
        let heavy = clamp(sqrt(water / runoff.flow.y), 1.0, 3.0);
        if slot < RIBBON {
            let u = fall_s * (f32(slot) + corner.y + 0.5) / f32(RIBBON);
            let at = arc(origin, launch, u);
            let velocity = arc_velocity(launch, u);
            let speed = max(length(velocity), 0.05);
            let distance = max(length(eye - at), 0.05);
            // A stream thins as it speeds up: the same water through a
            // faster, narrower ribbon.
            let thin = clamp(sqrt(max(length(launch), 0.3) / speed), 0.35, 1.0);
            let wide = runoff.shape.y * heavy * thin;
            let width = max(wide, MIN_PIXELS * pixel_at(distance));
            let side = side_of(velocity / speed, normalize(eye - at));
            out.clip = position_world_to_clip(at + side * (corner.x * width));
            out.light = light * (wide / width) * 1.6;
            out.extra = vec4<f32>(f32(STREAM), globals.time - u, smoothstep(0.06, 0.4, u), seed);
            return out;
        }
        if !landed {
            return out;
        }
        let k = f32(slot - RIBBON);
        let period = life * 1.15;
        let age = fract(globals.time / period + seed * 7.0 + k * 0.37);
        let jitter = vec2<f32>(fract(seed * 13.7 + floor(globals.time / period + k) * 0.61) - 0.5, fract(seed * 5.3 + k * 0.29) - 0.5) * 0.06 * heavy;
        let foot = arc(origin, launch, fall_s) + vec3<f32>(jitter.x, 0.004, jitter.y);
        let size = splash * sqrt(heavy) * (0.5 + 0.7 * age);
        let drawn = max(size, 4.0 * pixel_at(max(length(eye - foot), 0.05)));
        out.clip = position_world_to_clip(standing(foot, drawn, drawn * 0.8, corner));
        out.light = light * 0.5 * (size / drawn) * (size / drawn);
        out.extra = vec4<f32>(f32(SPLASH), age, 0.0, seed);
        return out;
    }

    let rate = max(runoff.flow.x * water, 1e-3);
    let interval = 1.0 / rate;
    let period = f32(slots) * interval;
    let t = fract(globals.time / period + seed + f32(slot) / f32(slots)) * period;
    let hang = min(0.5 * interval, 0.8);
    if t < hang {
        // The drop gathers under the edge.
        let grow = t / hang;
        let size = drop_w * (0.5 + 0.9 * grow);
        let distance = max(length(eye - origin), 0.05);
        let drawn = max(size, MIN_PIXELS * pixel_at(distance));
        let foot = origin - vec3<f32>(0.0, drawn * 0.9, 0.0);
        out.clip = position_world_to_clip(standing(foot, drawn, drawn * 1.3, corner));
        out.light = light * (size / drawn) * (size / drawn) * 0.8;
        out.extra.x = f32(BEAD);
        return out;
    }
    let tf = t - hang;
    if tf < fall_s {
        let at = arc(origin, launch, tf);
        let velocity = arc_velocity(launch, tf);
        let distance = max(length(eye - at), 0.05);
        let drawn_w = max(drop_w, MIN_PIXELS * pixel_at(distance));
        // The way the drop falls while the shutter is open.
        let length_m = max(length(velocity) * runoff.shape.z, drawn_w * 1.5);
        let tail = at - velocity * runoff.shape.z;
        let head = select(at, tail + normalize(velocity) * length_m, length(velocity) * runoff.shape.z < length_m);
        out.clip = position_world_to_clip(streak(tail, head, drawn_w, corner));
        out.light = light * (drop_w / drawn_w) * clamp(drop_w * 3.0 / length_m, 0.12, 1.0);
        out.extra.x = f32(DROP);
        return out;
    }
    if landed && tf < fall_s + life {
        let age = (tf - fall_s) / life;
        let foot = arc(origin, launch, fall_s) + vec3<f32>(0.0, 0.004, 0.0);
        let size = splash * 0.6 * (0.5 + 0.7 * age);
        let drawn = max(size, 4.0 * pixel_at(max(length(eye - foot), 0.05)));
        out.clip = position_world_to_clip(standing(foot, drawn, drawn * 0.8, corner));
        out.light = light * 0.4 * (size / drawn) * (size / drawn);
        out.extra = vec4<f32>(f32(SPLASH), age, 0.0, seed);
    }
    return out;
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let kind = u32(in.extra.x + 0.5);
    let x = in.at.x;
    let y = in.at.y;
    var shape = 0.0;
    if kind == DROP {
        shape = exp(-x * x * 3.0) * smoothstep(0.0, 0.4, y) * (1.0 - smoothstep(0.85, 1.0, y));
    } else if kind == BEAD {
        let r = length(vec2<f32>(x, (y - 0.5) * 2.0));
        shape = exp(-r * r * 4.0);
    } else if kind == SPLASH {
        // A crown: a thin arc that rises and spreads, and fades as it falls.
        let age = in.extra.y;
        let d = length(vec2<f32>(x, y * 1.6));
        let rim = exp(-pow((d - 0.85) / 0.12, 2.0)) * step(0.02, y);
        let lift = 1.0 - smoothstep(0.55, 1.0, y / max(1.0 - 0.6 * age, 0.2));
        shape = rim * lift * (1.0 - age) * (1.0 - age);
    } else if kind == EDGE {
        shape = 1.0;
    } else if kind == STREAM {
        // The film leaves the edge whole and breaks into drops as it falls:
        // dashes that move with the water, timed by when it left the edge.
        let across = exp(-x * x * 3.0);
        let broken = in.extra.z;
        let beat = fract(in.extra.y * 11.0 + in.extra.w * 17.0);
        let on = mix(1.0, 0.4, broken);
        let dash = 1.0 - smoothstep(on - 0.12, on, beat) * broken;
        shape = across * mix(1.0, 0.8 + 0.4 * dash, 1.0) * dash;
    }
    return vec4<f32>(in.light * shape, 0.0);
}
