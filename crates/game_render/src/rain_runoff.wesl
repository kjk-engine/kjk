// Rain running off the meshes (`rain_runoff.rs`). Each drip point draws
// `SLOTS` quads, numbered in their vertices' z. A point with little water
// lets drops hang under its edge and fall. A point past the stream's water
// pours a ribbon along its arc, broken into dashes as it falls. A point
// past the sheet's water hangs a sheet of water off its stretch of edge
// (`sheet_vertex`, `sheet_fragment`). The splash
// system (`rain_splashes`) splashes where they land. The debug view draws
// each drip edge instead, coloured by its water.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
import kjk::screen_copy::{on_frame, frame_at};
import kjk::air_light;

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
    // x 1 when the water takes the fog grid's light, y its gain.
    grid: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> runoff: Runoff;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> lights: LightList;
// Three per drip point: (origin, seconds to land, negative when it does not),
// (launch velocity, water), (the edge's far end, random number).
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<storage, read> points: array<vec4<f32>>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var air_texture: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var air_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> air_params: air_light::AirLightParams;
// x the animation clock's seconds, the clock the splashes are timed by, so
// the drops land with their splashes; y how much of the water runs now,
// against the look file's rain (`rain_runoff::CLOCK`).
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<storage, read> clock: vec4<f32>;

const SUN_RADIUS: f32 = 100.0;
const MAX_LIGHTS: u32 = 32u;
const MAX_CONES: u32 = 8u;
const MIN_PIXELS: f32 = 1.2;
const FORWARD_G: f32 = 0.6;
const EVERY_WAY: f32 = 0.35;

const DROP: u32 = 0u;
const BEAD: u32 = 1u;
const EDGE: u32 = 3u;
const STREAM: u32 = 4u;
// A sheet's rows down its fall (`rain_runoff::SHEET_ROWS`).
const SHEET_ROWS: u32 = 16u;
// The longest a sheet is drawn down its fall (seconds).
const SHEET_FALL_S: f32 = 1.0;

struct Vertex {
    @location(0) position: vec3<f32>,
}

struct Out {
    @builtin(position) clip: vec4<f32>,
    // x across the quad (-1 to 1), y along it (0 to 1).
    @location(0) at: vec2<f32>,
    @location(1) light: vec3<f32>,
    // x the kind, y a stream's release time, z how far a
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
    var count = min(lights.count, MAX_LIGHTS);
    if runoff.grid.x > 0.5 && air_light::ready(air_params) {
        sum += runoff.grid.y * air_light::at(air_texture, air_sampler, air_params, at);
        count = 0u;
    }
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

fn hash1(n: f32) -> f32 {
    return fract(sin(n * 127.1) * 43758.5453);
}

// Smooth noise along a line, from 0 to 1.
fn noise1(x: f32) -> f32 {
    let i = floor(x);
    let f = x - i;
    return mix(hash1(i), hash1(i + 1.0), f * f * (3.0 - 2.0 * f));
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

    if clock.y <= 0.001 {
        return out;
    }
    let to_eye_o = eye - origin;
    let drop_w = runoff.shape.x;

    if water >= runoff.flow.y {
        let u_mid = fall_s * (f32(slot) + 0.5) / f32(slots);
        let c = position_world_to_clip(arc(origin, launch, u_mid));
        if c.w <= 0.05 || abs(c.x) > c.w * 1.6 || abs(c.y) > c.w * 1.6 {
            return out;
        }
        let u = fall_s * (f32(slot) + corner.y + 0.5) / f32(slots);
        let at = arc(origin, launch, u);
        let heavy = clamp(sqrt(water / runoff.flow.y), 1.0, 3.0);
        let velocity = arc_velocity(launch, u);
        let speed = max(length(velocity), 0.05);
        let distance = max(length(eye - at), 0.05);
        // A stream thins as it speeds up: the same water through a
        // faster, narrower ribbon.
        let thin = clamp(sqrt(max(length(launch), 0.3) / speed), 0.35, 1.0);
        let wide = runoff.shape.y * heavy * thin;
        let width = max(wide, MIN_PIXELS * pixel_at(distance));
        let side = side_of(velocity / speed, normalize(eye - at));
        let light = water_light(origin, to_eye_o / max(length(to_eye_o), 0.05)) * runoff.tint.rgb * runoff.look.x * clock.y;
        out.clip = position_world_to_clip(at + side * (corner.x * width));
        out.light = light * (wide / width) * 1.6;
        out.extra = vec4<f32>(f32(STREAM), clock.x - u, smoothstep(0.06, 0.4, u), seed);
        return out;
    }

    let rate = max(runoff.flow.x * water, 1e-3);
    let interval = 1.0 / rate;
    let hang = min(0.5 * interval, 0.8);
    // Each slot lets one drop go a period, and the drop must land within it.
    let period = max(f32(slots) * interval, hang + fall_s + 0.05);
    let t = fract(clock.x / period + seed + f32(slot) / f32(slots)) * period;
    if t < hang {
        let c = position_world_to_clip(origin);
        if c.w <= 0.05 || abs(c.x) > c.w * 1.35 || abs(c.y) > c.w * 1.35 {
            return out;
        }
        // The drop gathers under the edge.
        let grow = t / hang;
        let size = drop_w * (0.5 + 0.9 * grow);
        let dist_o = max(length(to_eye_o), 0.05);
        let near = mix(runoff.flow.z, 1.0, smoothstep(4.0, 16.0, dist_o));
        let drawn = max(size, MIN_PIXELS * pixel_at(dist_o));
        let foot = origin - vec3<f32>(0.0, drawn * 0.9, 0.0);
        let light = water_light(origin, to_eye_o / dist_o) * runoff.tint.rgb * runoff.look.x * clock.y;
        out.clip = position_world_to_clip(standing(foot, drawn, drawn * 1.3, corner));
        out.light = light * near * (size / drawn) * (size / drawn) * 0.8;
        out.extra.x = f32(BEAD);
        return out;
    }
    let tf = t - hang;
    if tf < fall_s {
        let at = arc(origin, launch, tf);
        let c = position_world_to_clip(at);
        if c.w <= 0.05 || abs(c.x) > c.w * 1.4 || abs(c.y) > c.w * 1.4 {
            return out;
        }
        let velocity = arc_velocity(launch, tf);
        let distance = max(length(eye - at), 0.05);
        let dist_o = max(length(to_eye_o), 0.05);
        let near = mix(runoff.flow.z, 1.0, smoothstep(4.0, 16.0, dist_o));
        let drawn_w = max(drop_w, MIN_PIXELS * pixel_at(distance));
        // The way the drop falls while the shutter is open.
        let length_m = max(length(velocity) * runoff.shape.z, drawn_w * 1.5);
        let tail = at - velocity * runoff.shape.z;
        let head = select(at, tail + normalize(velocity) * length_m, length(velocity) * runoff.shape.z < length_m);
        let light = water_light(origin, to_eye_o / dist_o) * runoff.tint.rgb * runoff.look.x * clock.y;
        out.clip = position_world_to_clip(streak(tail, head, drawn_w, corner));
        out.light = light * near * (drop_w / drawn_w) * clamp(drop_w * 3.0 / length_m, 0.12, 1.0);
        out.extra.x = f32(DROP);
        return out;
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
    } else if kind == EDGE {
        shape = 1.0;
    } else if kind == STREAM {
        // The film leaves the edge whole and breaks into drops as it falls:
        // dashes that move with the water, timed by when it left the edge.
        let across = exp(-x * x * 3.0);
        let broken = in.extra.z;
        let beat = fract(in.extra.y * (9.0 + 5.0 * in.extra.w) + in.extra.w * 17.0);
        let on = mix(1.0, 0.18, broken);
        let dash = 1.0 - smoothstep(on - 0.12, on, beat) * broken;
        shape = across * dash;
    }
    return vec4<f32>(in.light * shape, 0.0);
}

struct SheetOut {
    @builtin(position) clip: vec4<f32>,
    // x where on its edge (metres along the edge's way, the same on every
    // piece of a straight edge), y the seconds the water has fallen.
    @location(0) at: vec2<f32>,
    @location(1) light: vec3<f32>,
    // x the point's random number, y how heavy its flow is (1 to 3), z the
    // water's speed (metres a second), w where across its piece (-1.35 to
    // 1.35).
    @location(2) extra: vec4<f32>,
    // The camera's distance (metres).
    @location(3) distance: f32,
}

// A sheet of water hanging off a drip point's stretch of edge: one quad
// across the edge per row, the rows following the fall's arc down.
@vertex
fn sheet_vertex(vertex: Vertex) -> SheetOut {
    var out: SheetOut;
    out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.at = vec2<f32>(0.0);
    out.light = vec3<f32>(0.0);
    out.extra = vec4<f32>(0.0);
    let id = u32(vertex.position.z);
    let corner = vertex.position.xy;
    let point = id / SHEET_ROWS;
    let row = id % SHEET_ROWS;
    if point >= runoff.counts.x || clock.y <= 0.001 {
        return out;
    }
    let last = arrayLength(&points) - 1u;
    let p0 = points[min(point * 3u, last)];
    let p1 = points[min(point * 3u + 1u, last)];
    let p2 = points[min(point * 3u + 2u, last)];
    let origin = p0.xyz;
    let fall_s = min(abs(p0.w), SHEET_FALL_S);
    let launch = p1.xyz;
    let half_edge = p2.xyz - origin;
    let edge_way = half_edge / max(length(half_edge), 1e-3);
    // Each piece reaches a third past its ends and fades there, so the
    // pieces of one edge blend into one sheet.
    let across = corner.x * 2.0 * 1.35;
    let start = origin + half_edge * across;
    let u = fall_s * (f32(row) + corner.y + 0.5) / f32(SHEET_ROWS);
    let at = arc(start, launch, u);
    out.clip = position_world_to_clip(at);
    out.at = vec2<f32>(dot(start, edge_way), u);
    let to_eye = view.world_position - origin;
    out.light = water_light(origin, to_eye / max(length(to_eye), 0.05)) * runoff.tint.rgb;
    out.extra = vec4<f32>(p2.w, clamp(sqrt(p1.w / runoff.flow.w), 1.0, 3.0), length(arc_velocity(launch, u)), across);
    out.distance = length(view.world_position - at);
    return out;
}

fn hash2v(c: vec2<f32>, k: f32) -> f32 {
    return fract(sin(dot(c, vec2<f32>(127.1, 311.7)) + k * 74.7) * 43758.5453);
}

// The sheet breaks as a real one does. Under the edge it is whole for 20
// to 40 cm, with a bright lip where it leaves the edge. Lower down, holes
// open at seeds fixed in the water (along the edge, and when the water left
// it) and widen sideways at the speed a free edge of the sheet pulls back.
// The water gathers at a hole's edge into an uneven rope; where two holes
// meet, the rope left between them is a stream, which thins as the water
// speeds up and beads into drops. Everything is laid out in the water's own
// coordinates, so it falls with the water.
//
// The sheet is full of air: streaks running down it scatter the lights, so
// from afar it reads as a pale streaky band. Close up its body is clearer
// and bends the frame behind it.
@fragment
fn sheet_fragment(in: SheetOut) -> @location(0) vec4<f32> {
    let x = in.at.x;
    let age = in.at.y;
    let seed = in.extra.x;
    let full = in.extra.y;
    let speed = max(in.extra.z, 0.3);
    let time = clock.x;
    let left = time - age;
    let heavy = (full - 1.0) * 0.5;

    // Along the edge, a light sheet is short pieces with gaps between them,
    // which join into one curtain as the flow grows.
    let pieces = noise1(x * 1.3 + seed * 5.0 + time * 0.05);
    let along = smoothstep(mix(0.55, -0.2, heavy), mix(0.7, 0.0, heavy), pieces);

    // The free edge's speed, `sqrt(2 sigma U / (rho q))`, for flows of 1 to
    // 3 litres a second per metre of edge.
    let pull = 0.65 * sqrt(speed / 3.0) / sqrt(full);
    let cell_x = mix(0.22, 0.35, heavy);
    let cell_e = 0.12;
    // Seconds of fall the sheet stays whole: 20 cm at the least sheet, 40 at
    // the heaviest.
    let whole = mix(0.17, 0.26, heavy);

    let cx = floor(x / cell_x);
    let ce = floor(left / cell_e);
    var d1 = 1.0e3;
    var d2 = 1.0e3;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let c = vec2<f32>(cx + f32(i), ce + f32(j));
            if hash2v(c, seed) > 0.7 {
                continue;
            }
            let x0 = (c.x + 0.15 + 0.7 * hash2v(c, seed + 1.0)) * cell_x;
            let e0 = (c.y + hash2v(c, seed + 2.0)) * cell_e;
            let born = whole + 0.15 * hash2v(c, seed + 3.0);
            let grow = 0.8 + 0.4 * hash2v(c, seed + 4.0);
            let radius = pull * grow * (age - born);
            if radius <= 0.0 {
                continue;
            }
            let d = length(vec2<f32>(x - x0, 0.4 * speed * (left - e0))) - radius;
            if d < d1 {
                d2 = d1;
                d1 = d;
            } else if d < d2 {
                d2 = d;
            }
        }
    }

    let pixel = max(fwidth(x), 1e-4);
    // The rope round a hole is thicker the wider the hole has grown, and
    // uneven along its length.
    let lumpy = 0.6 + 0.8 * noise1(x * 23.0 + left * 9.0 + seed * 3.0);
    let rope_w = max((0.006 + 0.03 * saturate(-d1 + 0.02)) * lumpy, 2.0 * pixel);
    var cover = 0.0;
    var rope = 0.0;
    if d1 > 0.0 {
        // The sheet, thickening toward a hole into its rope.
        rope = 1.0 - smoothstep(0.0, rope_w, d1);
        cover = 1.0;
    } else {
        // Inside a hole: the water left between two holes is a stream.
        let gap = d2 - d1;
        let lig_w = max(0.012 * lumpy / sqrt(max(speed / 3.0, 0.5)), 2.0 * pixel);
        let stream = 1.0 - smoothstep(lig_w * 0.3, lig_w * 0.5 + pixel, gap * 0.5);
        // The stream beads into drops spaced 9 radii apart once it has
        // stood a while.
        let radius_m = lig_w * 0.25;
        let beading = saturate((-d1 / pull - 0.05) / 0.3);
        let phase = speed * left / (9.02 * radius_m) + hash1(floor(x / cell_x) + seed * 7.0) * 6.28;
        let kept = mix(1.0, smoothstep(-0.6, -0.2, sin(phase)), beading);
        // The hole's own edge stays soft: the sheet thins into it.
        let soft = 1.0 - smoothstep(0.0, 0.025, -d1);
        cover = max(stream * kept, soft * 0.5);
        rope = stream * kept;
    }
    let ends = 1.0 - smoothstep(0.7, 1.35, abs(in.extra.w));
    let fade = 1.0 - smoothstep(SHEET_FALL_S * 0.8, SHEET_FALL_S, age);
    cover *= ends * fade * along;
    if cover <= 0.002 {
        discard;
    }

    // Air in the water: streaks along the flow that slide down with it.
    let fine = noise1(x / 0.012 + seed * 17.0);
    let coarse = noise1(x / 0.05 + seed * 7.0 + left * 0.6);
    let slide = 0.6 + 0.4 * noise1(speed * left / 0.25 + x * 3.0);
    let streaks = pow(fine * 0.5 + coarse * 0.5, 3.0) * 3.0 * slide;
    // The lip where the water leaves the edge.
    let lip = 1.0 - smoothstep(0.0, 0.04, age);
    // Farther away the air reads more than the clear water.
    let far = smoothstep(4.0, 18.0, in.distance);
    let air = mix(0.25, 0.6, far) * streaks + rope * 0.9 + lip * 0.8;
    let bend = (0.002 + 0.006 * rope) * vec2<f32>(coarse * 2.0 - 1.0, 0.0) * (1.0 - far);
    let behind = frame_at(on_frame(in.clip.xy) + bend).rgb;
    let glint = in.light * runoff.look.x * 0.12 * air * clock.y;
    let clear = mix(0.95, 0.8, rope);
    return vec4<f32>(behind * clear * mix(vec3<f32>(1.0), runoff.tint.rgb, 0.2) + glint, cover * clock.y);
}
