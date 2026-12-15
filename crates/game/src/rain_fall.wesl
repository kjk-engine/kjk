// The remaster's falling rain (`rain_fall.rs`). Each quad of the mesh is
// one drop, numbered in its vertices' z. The vertex shader places the drop
// in its layer's box round the camera from its number and the time, folds
// it back into the box as the camera moves, stretches it along the way it
// falls by the way it falls in the streak's time, and lights it. The
// fragment shader draws a soft streak, added to the linear scene, with the
// light of the frame round the drop (`surround`).

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(VIEW_TRANSMISSION_TEXTURE) import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};
@if(DEPTH_PREPASS && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(NORMAL_PREPASS && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::normal_prepass_texture;
import bevy_pbr::render::view_transformations::depth_ndc_to_view_z;
import kjk::air_light;
import kjk::rain_map;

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

struct RainCone {
    at_length: vec4<f32>,
    way_cos: vec4<f32>,
    colour: vec4<f32>,
}

struct Rain {
    counts: vec4<u32>,
    extra: vec4<u32>,
    live: vec4<u32>,
    per_amount: vec4<f32>,
    fall: vec4<f32>,
    look: vec4<f32>,
    ambient: vec4<f32>,
    tint: vec4<f32>,
    layers: array<vec4<f32>, 9>,
    cover_min: vec4<f32>,
    cover_size: vec4<f32>,
    zone_min: array<vec4<f32>, 8>,
    zone_max: array<vec4<f32>, 8>,
    cones: array<RainCone, 8>,
    lit: vec4<f32>,
    near_light: vec4<f32>,
    floors: vec4<f32>,
    // x 1 when the drops take the fog grid's light, y its gain, z and w
    // the distance fog's near and far.
    grid: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> rain: Rain;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> lights: LightList;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var cover_texture: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var cover_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var air_texture: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var air_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<storage, read> air_params: air_light::AirLightParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<storage, read> rain_map_params: rain_map::RainMapParams;
// x the seconds of the animation clock (`rain_runoff::CLOCK`), which `anim`
// holds still.
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var<storage, read> clock: vec4<f32>;

const SUN_RADIUS: f32 = 100.0;
const MAX_LIGHTS: u32 = 32u;
const MAX_ZONES: u32 = 8u;
const MAX_CONES: u32 = 8u;
// The narrowest a streak is drawn, in pixels. A thinner drop is drawn this
// wide and dimmer, so it does not flicker between pixels.
const MIN_PIXELS: f32 = 1.2;
// How much a drop scatters forward (Henyey-Greenstein's g), and the share
// of its light that goes every way (the drop's surface reflecting).
const FORWARD_G: f32 = 0.6;
const EVERY_WAY: f32 = 0.35;
const LONGEST: f32 = 0.18;
// How much a middle-layer drop's light is spread at about 5 metres (a 4 mm
// drop drawn 6 mm wide and 0.5 m long), so that the look file's alpha of 1
// is a drop seen there at full strength.
const SPREAD: f32 = 0.005;

struct Vertex {
    @location(0) position: vec3<f32>,
}

struct Out {
    @builtin(position) clip: vec4<f32>,
    // x across the streak (-1 to 1), y along it (0 its tail, 1 its head).
    @location(0) at: vec2<f32>,
    @location(1) light: vec3<f32>,
    // The light the drop takes from the frame round it, before the frame's
    // colour, and where the drop's middle is on the frame (0 to 1 across)
    // with a turn for its taps.
    @location(2) surround: vec3<f32>,
    @location(3) @interpolate(flat) frame: vec3<f32>,
    @location(4) @interpolate(flat) depth: f32,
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

// How much of a light going along `travel` a drop sends along `to_eye`.
fn scatter(travel: vec3<f32>, to_eye: vec3<f32>) -> f32 {
    let c = dot(travel, to_eye);
    let g2 = FORWARD_G * FORWARD_G;
    let hg = (1.0 - g2) / pow(max(1.0 + g2 - 2.0 * FORWARD_G * c, 1e-4), 1.5);
    return EVERY_WAY + 0.5 * hg;
}

fn decoded(colour: vec3<f32>) -> vec3<f32> {
    return pow(max(colour, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// Whether the drops take the fog grid's light in the air this frame.
fn grid_lit() -> bool {
    return rain.grid.x > 0.5 && air_light::ready(air_params);
}

// How much of a drop `distance` metres away the distance fog leaves.
fn unfogged(distance: f32) -> f32 {
    let range = rain_map::fog_range_now(rain_map_params, rain.grid.zw);
    if range.y <= range.x {
        return 1.0;
    }
    return clamp((range.y - distance) / (range.y - range.x), 0.0, 1.0);
}

// The light a drop at `at` sends toward the eye along `to_eye`.
fn drop_light(at: vec3<f32>, to_eye: vec3<f32>, grid: bool) -> vec3<f32> {
    let debug = u32(rain.lit.w);
    var sum = rain.ambient.rgb * f32(debug == 0u || debug == 1u);
    let lights_on = f32(debug == 0u || debug == 2u);
    let cones_on = f32(debug == 0u || debug == 3u);
    var count = min(lights.count, MAX_LIGHTS);
    if grid {
        // The grid holds the light of every lamp, the 32 below among them.
        sum += lights_on * rain.grid.y * air_light::at(air_texture, air_sampler, air_params, at);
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
            * (1.0 - smoothstep(0.9 * radius, radius, distance))
            * pow(1.0 - distance / radius, rain.lit.z);
        let colour = decoded(light.color_multiplier.rgb) * light.color_multiplier.w;
        sum += lights_on * rain.look.z * colour * falloff * scatter(-to_light / max(distance, 1e-3), to_eye);
    }
    if lights.flash_at.w > 0.0 {
        let to_flash = lights.flash_at.xyz - at;
        let distance = length(to_flash);
        let radius = lights.flash_at.w;
        let falloff = saturate(1.0 - distance / radius);
        sum += lights_on * decoded(lights.flash_colour.rgb) * falloff * falloff
            * scatter(-to_flash / max(distance, 1e-3), to_eye);
    }
    let cones = min(u32(rain.ambient.w), MAX_CONES);
    for (var i = 0u; i < cones; i++) {
        let cone = rain.cones[min(i, MAX_CONES - 1u)];
        let from_apex = at - cone.at_length.xyz;
        let along = dot(from_apex, cone.way_cos.xyz);
        let length_m = cone.at_length.w;
        if along <= 0.0 || along >= length_m {
            continue;
        }
        let distance = length(from_apex);
        let off_axis = along / max(distance, 1e-3);
        let half_cos = cone.way_cos.w;
        // Full inside the cone's inner half, none past its edge.
        let inside = smoothstep(half_cos, mix(half_cos, 1.0, 0.55), off_axis);
        let reach = 1.0 - smoothstep(0.55 * length_m, length_m, along);
        let falloff = 1.0 / (1.0 + 0.08 * distance * distance);
        sum += cones_on * rain.look.w * cone.colour.rgb * (inside * reach * falloff)
            * scatter(from_apex / max(distance, 1e-3), to_eye);
    }
    return sum;
}

// Whether `at` is inside one of the look file's rain zones (all places
// when there are none).
fn in_zone(at: vec3<f32>) -> bool {
    let zones = min(rain.counts.w, MAX_ZONES);
    if zones == 0u {
        return true;
    }
    for (var i = 0u; i < zones; i++) {
        let lo = rain.zone_min[min(i, MAX_ZONES - 1u)].xyz;
        let hi = rain.zone_max[min(i, MAX_ZONES - 1u)].xyz;
        if all(at >= lo) && all(at <= hi) {
            return true;
        }
    }
    return false;
}

// How much of the sky's rain reaches `at`, read from the cover grid that
// `rain_fall::fill_cover` fills from `rain::RainExposure::at`.
fn exposure(at: vec3<f32>) -> f32 {
    if rain.cover_min.w < 0.5 {
        return 1.0;
    }
    let uvw = (at - rain.cover_min.xyz) / rain.cover_size.xyz;
    if any(uvw < vec3<f32>(0.0)) || any(uvw > vec3<f32>(1.0)) {
        return 1.0;
    }
    return textureSampleLevel(cover_texture, cover_sampler, uvw, 0.0).r;
}

@vertex
fn vertex(vertex: Vertex) -> Out {
    var out: Out;
    out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.at = vec2<f32>(0.0);
    out.light = vec3<f32>(0.0);
    out.surround = vec3<f32>(0.0);
    out.frame = vec3<f32>(0.0);
    out.depth = 0.0;

    let id = u32(vertex.position.z);
    let corner = vertex.position.xy;
    let near = rain.counts.x;
    let middle = near + rain.counts.y;
    let all = middle + rain.counts.z;
    var layer = 2u;
    // The drop's place in its layer: the look file's drops first, then
    // the extra ones the heavier rain lets fall.
    var place = 0u;
    if id < near {
        layer = 0u;
        place = id;
    } else if id < middle {
        layer = 1u;
        place = id - near;
    } else if id < all {
        place = id - middle;
    } else {
        let e = id - all;
        if e < rain.extra.x {
            layer = 0u;
            place = rain.counts.x + e;
        } else if e < rain.extra.x + rain.extra.y {
            layer = 1u;
            place = rain.counts.y + e - rain.extra.x;
        } else {
            place = rain.counts.z + e - rain.extra.x - rain.extra.y;
        }
    }
    if place >= rain.live[layer] {
        return out;
    }
    let shape = rain.layers[min(layer * 3u, 6u)];
    let fade = rain.layers[min(layer * 3u + 1u, 7u)];
    let fade_out = rain.layers[min(layer * 3u + 2u, 8u)].xy;
    let size = vec3<f32>(shape.x, shape.y, shape.x);

    let r = random4(id);
    var speed = rain.fall.w * (0.8 + 0.4 * r.w);
    if layer == 0u {
        speed *= 1.15;
    } else if layer == 2u {
        speed *= 1.4;
    }
    let velocity = vec3<f32>(rain.fall.x, -speed, rain.fall.z);
    let eye = view.world_position;
    // The drop's place in the box, from -0.5 to 0.5 of it along each axis.
    // The drops stand still in the world as the camera moves; the box
    // folds the ones it leaves back in on its far side.
    let t = clock.x;
    let folded = fract(r.xyz + fract(velocity * t / size) - eye / size + 0.5) - 0.5;
    let at = eye + folded * size;

    let edge = max(abs(folded.x), abs(folded.z)) * 2.0;
    var strength = (1.0 - smoothstep(0.8, 1.0, edge)) * (1.0 - smoothstep(0.85, 1.0, abs(folded.y) * 2.0));
    let to_eye_v = eye - at;
    let distance = max(length(to_eye_v), 0.05);
    let to_eye = to_eye_v / distance;
    strength *= smoothstep(fade.y, fade.z, distance) * (1.0 - smoothstep(fade_out.x, fade_out.y, distance));
    if strength <= 0.001 {
        return out;
    }
    let centre = position_world_to_clip(at);
    if centre.w <= 0.05 || abs(centre.x) > centre.w * 1.35 || abs(centre.y) > centre.w * 1.35 {
        return out;
    }
    if !in_zone(at) {
        return out;
    }
    strength *= smoothstep(0.35, 0.65, exposure(at));
    if strength <= 0.001 {
        return out;
    }

    let axis = velocity / length(velocity);
    var side = cross(axis, to_eye);
    if length(side) < 1e-3 {
        side = cross(vec3<f32>(1.0, 0.0, 0.0), to_eye);
    }
    side = normalize(side);
    // Metres a pixel covers at the drop's distance.
    let pixel = 2.0 * distance / (view.clip_from_view[1][1] * view.viewport.w);
    // A drop's light is the same however it is drawn: a streak drawn
    // wider than the drop (a far drop blurred into haze, or one narrower
    // than `MIN_PIXELS`) or longer is dimmer by as much.
    var drop = rain.layers[3u].z;
    if layer == 0u {
        drop = shape.z;
    }
    let width = max(shape.z * (0.75 + 0.5 * r.x), MIN_PIXELS * pixel);
    // A streak is the way the drop falls while the shutter is open, at most
    // `LONGEST` of its distance, so a drop by the lens does not cross the
    // screen. The drop's light is spread along it.
    let streak = max(min(speed * rain.look.x * fade.x, LONGEST * distance), max(2.0 * pixel, width));
    strength *= (drop / width) * (drop / streak) / SPREAD;
    // The head leads, in the way the drop falls.
    let world = at + axis * (corner.y * streak) + side * (corner.x * width);
    out.clip = position_world_to_clip(world);
    out.at = vec2<f32>(corner.x * 2.0, corner.y + 0.5);
    let grid = grid_lit();
    var gain = rain.look.y * shape.w * strength;
    if grid {
        gain *= unfogged(distance);
    }
    out.light = drop_light(at, to_eye, grid) * rain.tint.rgb * gain;
    let debug = u32(rain.lit.w);
    var share = 1.0;
    if layer == 0u {
        share = rain.near_light.z;
    } else if layer == 2u {
        share = rain.near_light.w;
    }
    out.surround = rain.tint.rgb * (gain * rain.lit.x * share * f32(debug == 0u || debug == 4u) * select(1.0, rain.floors.y, grid));
    let ndc = centre.xy / max(centre.w, 1e-4);
    out.frame = vec3<f32>(0.5 + 0.5 * ndc.x, 0.5 - 0.5 * ndc.y, r.y * 6.2831853);
    out.depth = centre.w;
    return out;
}

// The light of the surfaces near a drop as the camera sees them: the frame
// drawn so far round `at` (0 to 1 across the frame), over a disc
// `rain.lit.y` of the frame's height wide. A tap counts as much as the
// surface it shows is close behind the drop, the drop `depth` metres from
// the camera: as the square of its distance past `rain.near_light.x` metres, so a far tower's
// windows behind a drop by the lens do not light it, and the sky does not.
// Each tap is held to `rain.near_light.y`. A tap showing a surface that
// faces up counts `rain.floors.x` as much. Black without a frame copy.
const SURROUND_TAPS: array<vec2<f32>, 9> = array<vec2<f32>, 9>(
    vec2<f32>(0.0, 0.0),
    vec2<f32>(0.70710678, 0.70710678),
    vec2<f32>(0.0, 0.5),
    vec2<f32>(-0.70710678, 0.70710678),
    vec2<f32>(-0.5, 0.0),
    vec2<f32>(-0.70710678, -0.70710678),
    vec2<f32>(0.0, -0.5),
    vec2<f32>(0.70710678, -0.70710678),
    vec2<f32>(0.5, 0.0),
);

fn surround(at: vec2<f32>, turn: f32, depth: f32) -> vec3<f32> {
@if(VIEW_TRANSMISSION_TEXTURE && DEPTH_PREPASS && !MULTISAMPLED) {
    let corner = view.main_pass_viewport.xy;
    let size = view.main_pass_viewport.zw;
    let inv_whole = vec2<f32>(1.0) / vec2<f32>(textureDimensions(view_transmission_texture));
    let depth_max = vec2<i32>(textureDimensions(depth_prepass_texture)) - vec2<i32>(1);
    let reach = vec2<f32>(rain.lit.y * size.y / size.x, rain.lit.y);
    let inv_behind2 = 1.0 / (rain.near_light.x * rain.near_light.x);
    let cap = vec3<f32>(rain.near_light.y);
    let ct = cos(turn);
    let st = sin(turn);
    let lo_tex = corner + 0.5;
    let hi_tex = corner + size - 0.5;
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < 9u; i++) {
        let t = SURROUND_TAPS[i];
        let offset = vec2<f32>(ct * t.x - st * t.y, st * t.x + ct * t.y) * reach;
        let texel = clamp(corner + (at + offset) * size, lo_tex, hi_tex);
        let itex = clamp(vec2<i32>(texel), vec2<i32>(0), depth_max);
        let ndc_depth = textureLoad(depth_prepass_texture, itex, 0);
        if ndc_depth <= 0.0 {
            continue;
        }
        let behind = max(-depth_ndc_to_view_z(ndc_depth) - depth, 0.0);
        var weight = 1.0 / (1.0 + behind * behind * inv_behind2);
@if(NORMAL_PREPASS && !MULTISAMPLED) {
        // A floor the drop falls toward lights only its splash, not the drop.
        let up = textureLoad(normal_prepass_texture, itex, 0).y * 2.0 - 1.0;
        weight *= mix(1.0, rain.floors.x, smoothstep(0.4, 0.8, up));
        if weight <= 1e-4 {
            continue;
        }
}
        let colour = textureSampleLevel(view_transmission_texture, view_transmission_sampler, texel * inv_whole, 0.0).rgb;
        sum += weight * min(colour, cap);
    }
    return sum * (1.0 / 9.0);
} @else {
    return vec3<f32>(0.0);
}
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let across = exp(-in.at.x * in.at.x * 3.0);
    let along = smoothstep(0.0, 0.35, in.at.y) * (1.0 - smoothstep(0.85, 1.0, in.at.y));
    var light = in.light;
    if max(in.surround.x, max(in.surround.y, in.surround.z)) > 0.0 {
        light += in.surround * surround(in.frame.xy, in.frame.z, in.depth);
    }
    return vec4<f32>(light * across * along, 0.0);
}
