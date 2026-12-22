// The particles that the graphics card moves (`gpu_particles.rs`). Each
// quad of the mesh is one particle, numbered in its vertices' z. The vertex
// shader works out where the particle is in its life from its number and
// the clock, places and lights it. The fragment shader draws a soft puff of
// mist, a stretched drop of spray or a billow of white water, faded where
// it meets the scene behind it, and blends it over the scene with
// premultiplied alpha.
//
// A billow of white water (`CHURN`) is no soft puff. It is nearly opaque,
// with a crisp edge broken into lumps, shaded like a heap of foam lit from
// above, and its edge eats into it as it ages, so it breaks apart rather
// than fading like steam.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(DEPTH_PREPASS && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import bevy_pbr::render::view_transformations::depth_ndc_to_view_z;
import kjk::air_light;
import kjk::lighting::fog_share;

struct Emitter {
    // xyz one end of the line particles are born along, w the radius round it.
    from_radius: vec4<f32>,
    // xyz its other end, w the kind (0 mist, 1 spray).
    to_kind: vec4<f32>,
    // xyz the way they are thrown, w their life in seconds.
    velocity_life: vec4<f32>,
    // xyz the random part of that way, w gravity.
    spread_gravity: vec4<f32>,
    // x drag, y how much the wind carries them, z and w the size at birth and death.
    motion: vec4<f32>,
    // rgb the colour under white light, w the opacity.
    colour: vec4<f32>,
    // x the share of life to fade in over, y the share where the fade out
    // starts, z the forward scattering, w a number that makes this emitter's
    // particles differ from another's.
    look: vec4<f32>,
    // x the share of its colour a particle shows whatever the light, y a
    // drop's streak time in seconds (0 for `STREAK_S`).
    extra: vec4<f32>,
}

struct Frame {
    // x the seconds of the animation clock.
    clock: vec4<f32>,
    // rgb the light every particle has, w 1 when the fog grid's light is read.
    ambient: vec4<f32>,
    // xyz the way toward the sun, w 1 when there is one.
    sun_way: vec4<f32>,
    // rgb the sun's light, w the gain of the fog grid's light.
    sun: vec4<f32>,
    // xyz the wind in metres a second.
    wind: vec4<f32>,
    // rgb the distance fog's colour, w 1 when there is one.
    fog_colour: vec4<f32>,
    // x where the fog starts, y where it is whole (metres).
    fog_range: vec4<f32>,
    // The haze that the area shares with the land beyond it: low_most, low_m
    // and thin_m (`kjk::lighting::fog_share`).
    haze: vec4<f32>,
    // xyz where the lightning's flash is, w its reach (none when 0).
    flash_at: vec4<f32>,
    flash_colour: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> emitter: Emitter;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> frame: Frame;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var air_texture: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var air_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<storage, read> air_params: air_light::AirLightParams;

const SPRAY: f32 = 1.0;
const CHURN: f32 = 2.0;
// How long a drop's streak lasts on the screen, in seconds.
const STREAK_S: f32 = 0.025;
// The narrowest a drop is drawn, in pixels.
const MIN_PIXELS: f32 = 1.5;

struct Vertex {
    @location(0) position: vec3<f32>,
}

struct Out {
    @builtin(position) clip: vec4<f32>,
    // xy the place on the quad (-1 to 1), z the share of its life it has
    // lived, w a seed.
    @location(0) at: vec4<f32>,
    // rgb the particle's light, a its opacity now.
    @location(1) light: vec4<f32>,
    // x its distance from the eye, y its width, z the fog's share.
    @location(2) @interpolate(flat) depth: vec3<f32>,
    // A puff's place in the cloud: its world position carried back by the
    // emitter's drift (metres), so that puffs side by side share one noise.
    @location(3) cloud: vec3<f32>,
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

// Henyey-Greenstein's phase for light going along `travel` seen along `to_eye`.
fn phase(travel: vec3<f32>, to_eye: vec3<f32>, g: f32) -> f32 {
    let c = dot(travel, to_eye);
    let g2 = g * g;
    return (1.0 - g2) / pow(max(1.0 + g2 - 2.0 * g * c, 1e-4), 1.5);
}

fn decoded(colour: vec3<f32>) -> vec3<f32> {
    return pow(max(colour, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// How far a particle thrown at `v0` has gone after `age` seconds, with
// `drag` slowing it, `gravity` pulling it down and the wind carrying it.
fn travelled(v0: vec3<f32>, age: f32, drag: f32, gravity: f32, wind: vec3<f32>) -> vec3<f32> {
    let k = max(drag, 1e-3);
    let slowed = (1.0 - exp(-k * age)) / k;
    // With drag, gravity pulls toward a terminal speed of gravity / k.
    let fall = gravity * (age - slowed) / k;
    // The air's motion reaches the particle as the drag lets it.
    let carried = wind * (age - slowed);
    return v0 * slowed - vec3<f32>(0.0, fall, 0.0) + carried;
}

fn velocity_at(v0: vec3<f32>, age: f32, drag: f32, gravity: f32, wind: vec3<f32>) -> vec3<f32> {
    let k = max(drag, 1e-3);
    let left = exp(-k * age);
    return v0 * left - vec3<f32>(0.0, gravity * (1.0 - left) / k, 0.0) + wind * (1.0 - left);
}

fn particle_light(at: vec3<f32>, to_eye: vec3<f32>) -> vec3<f32> {
    var sum = frame.ambient.rgb + vec3<f32>(emitter.extra.x);
    let forward = emitter.look.z;
    if frame.ambient.w > 0.5 && air_light::ready(air_params) {
        sum += frame.sun.w * air_light::at(air_texture, air_sampler, air_params, at);
    } else if frame.sun_way.w > 0.5 {
        let p = mix(1.0, phase(-frame.sun_way.xyz, to_eye, 0.6), forward);
        sum += frame.sun.rgb * p * 0.5;
    }
    if frame.flash_at.w > 0.0 {
        let to_flash = frame.flash_at.xyz - at;
        let distance = length(to_flash);
        let falloff = saturate(1.0 - distance / frame.flash_at.w);
        let p = mix(1.0, phase(-to_flash / max(distance, 1e-3), to_eye, 0.6), forward);
        sum += decoded(frame.flash_colour.rgb) * falloff * falloff * p;
    }
    return sum * emitter.colour.rgb;
}

@vertex
fn vertex(vertex: Vertex) -> Out {
    var out: Out;
    out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.at = vec4<f32>(0.0);
    out.light = vec4<f32>(0.0);
    out.depth = vec3<f32>(0.0);
    out.cloud = vec3<f32>(0.0);

    let id = u32(vertex.position.z);
    let corner = vertex.position.xy * 2.0;
    let salt = u32(emitter.look.w);
    let life = max(emitter.velocity_life.w, 0.05);
    let first = random4(id * 92821u + salt);
    let local = frame.clock.x + first.x * life;
    let cycle = floor(local / life);
    let age = local - cycle * life;
    let share = age / life;
    let r = random4(pcg(id * 7919u + salt) ^ pcg(u32(cycle) * 2654435761u));
    let r2 = random4(pcg(id + 0x9e3779b9u + u32(cycle) * 40503u) ^ salt);

    let angle = r.z * 6.2831853;
    let reach = sqrt(r.y) * emitter.from_radius.w;
    let born = mix(emitter.from_radius.xyz, emitter.to_kind.xyz, r.x)
        + vec3<f32>(cos(angle) * reach, (r2.w - 0.5) * emitter.from_radius.w * 0.3, sin(angle) * reach);
    let v0 = emitter.velocity_life.xyz + (r2.xyz * 2.0 - 1.0) * emitter.spread_gravity.xyz;
    let drag = emitter.motion.x;
    let gravity = emitter.spread_gravity.w;
    let wind = frame.wind.xyz * emitter.motion.y;
    let at = born + travelled(v0, age, drag, gravity, wind);

    let fade = smoothstep(0.0, max(emitter.look.x, 1e-3), share)
        * (1.0 - smoothstep(emitter.look.y, 1.0, share));
    if fade <= 0.001 {
        return out;
    }
    let eye = view.world_position;
    let to_eye_v = eye - at;
    let distance = max(length(to_eye_v), 0.05);
    let to_eye = to_eye_v / distance;
    let centre = position_world_to_clip(at);
    if centre.w <= 0.05 || abs(centre.x) > centre.w * 1.5 || abs(centre.y) > centre.w * 1.5 {
        return out;
    }
    let pixel = 2.0 * distance / (view.clip_from_view[1][1] * view.viewport.w);
    let size = mix(emitter.motion.z, emitter.motion.w, sqrt(share)) * (0.7 + 0.6 * r.w);
    var opacity = emitter.colour.w * fade;
    var world = at;
    var shade = 1.0;
    let kind = emitter.to_kind.w;
    if kind > 1.5 {
        // A bursting water splash plume: aligned along its ballistic flight
        // arc and stretched gently by speed so it reads as erupting liquid
        // spray rather than a round cotton puff.
        let v = velocity_at(v0, age, drag, gravity, wind);
        let speed = length(v);
        var axis = select(vec3<f32>(0.0, 1.0, 0.0), v / speed, speed > 0.25);
        // Project velocity onto the camera plane so plumes flying toward the
        // lens stay well-formed.
        var along = axis - to_eye * dot(axis, to_eye);
        let proj = length(along);
        if proj < 0.15 {
            along = normalize(cross(to_eye, normalize(cross(vec3<f32>(0.0, 1.0, 0.0), to_eye) + vec3<f32>(1e-4, 0.0, 0.0))));
        } else {
            along = along / proj;
        }
        let side = normalize(cross(along, to_eye));
        let stretch = mix(1.05, 1.75, saturate(speed * 0.22) * saturate(proj * 1.4));
        let w = size * mix(0.85, 1.15, share);
        let h = size * stretch;
        world = at + side * (corner.x * 0.5 * w) + along * (corner.y * 0.5 * h);
        // Bright translucent spray: clean sky-lit top with gentle cool underside.
        let lit_top = saturate(0.5 + (world.y - at.y) / max(h, 1e-3));
        shade = mix(0.84, 1.14, lit_top);
        opacity *= smoothstep(0.35 * size, 1.2 * size, distance);
        out.depth = vec3<f32>(centre.w, size * 0.75, 0.0);
    } else if kind > 0.5 * SPRAY {
        // A drop: stretched along the way it flies in the streak's time.
        let v = velocity_at(v0, age, drag, gravity, wind);
        let speed = length(v);
        var axis = select(vec3<f32>(0.0, 1.0, 0.0), v / speed, speed > 1e-3);
        var side = cross(axis, to_eye);
        if length(side) < 1e-3 {
            side = cross(vec3<f32>(1.0, 0.0, 0.0), to_eye);
        }
        side = normalize(side);
        let width = max(size, MIN_PIXELS * pixel);
        let streak_s = select(STREAK_S, emitter.extra.y, emitter.extra.y > 0.0);
        let streak = max(speed * streak_s, width * 2.0);
        // A drop drawn wider or longer than it is spreads its light thinner.
        opacity *= min(size / width, 1.0) * sqrt(min(size * 2.0 / streak, 1.0));
        // Drops differ: some catch the light, some are barely there.
        opacity *= mix(0.45, 1.0, r2.w);
        world = at + axis * (corner.y * 0.5 * streak) + side * (corner.x * 0.5 * width);
        out.depth = vec3<f32>(centre.w, width, 0.0);
    } else {
        // A puff: a quad that faces the eye, turned at random and turning slowly.
        let right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), to_eye) + vec3<f32>(1e-4, 0.0, 0.0));
        let up = cross(to_eye, right);
        let turn = r2.x * 6.2831853 + (r2.y - 0.5) * 0.4 * age;
        let c = cos(turn);
        let s = sin(turn);
        let q = vec2<f32>(c * corner.x - s * corner.y, s * corner.x + c * corner.y) * 0.5 * size;
        world = at + right * q.x + up * q.y;
        let lit_top = saturate(0.5 + (world.y - at.y) / max(size, 1e-3));
        shade = mix(0.76, 1.12, lit_top);
        // A puff by the lens fades, so the camera never stands inside a wall of it.
        opacity *= smoothstep(0.3 * size, 1.2 * size, distance);
        out.depth = vec3<f32>(centre.w, size, 0.0);
    }
    if opacity <= 0.0005 {
        return out;
    }
    var fog = 0.0;
    if frame.fog_colour.w > 0.5 && frame.fog_range.y > frame.fog_range.x {
        fog = saturate((distance - frame.fog_range.x) / (frame.fog_range.y - frame.fog_range.x));
    }
    if frame.haze.y > 0.0 {
        fog = fog_share(vec4<f32>(0.0, 0.0, frame.haze.yz), frame.haze.x, distance);
    }
    out.depth.z = fog;
    out.clip = position_world_to_clip(world);
    out.cloud = world - (emitter.velocity_life.xyz * 0.6 + frame.wind.xyz * emitter.motion.y) * frame.clock.x;
    out.at = vec4<f32>(corner, share, r.w * 37.0 + f32(id % 97u));
    out.light = vec4<f32>(particle_light(at, to_eye) * shade, opacity);
    return out;
}

fn hash2(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let d = q + dot(q, q.yx + 33.33);
    return fract((d.x + d.y) * d.x);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn value_noise3(p: vec3<f32>) -> f32 {
    let i = floor(p.z);
    let f = fract(p.z);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(value_noise(p.xy + i * 17.0), value_noise(p.xy + (i + 1.0) * 17.0), u);
}

// The cloud's density at `p` (metres, scaled), with a little of the puff's
// own noise at `own` so a lone puff is not plain.
fn cloud_noise(p: vec3<f32>, own: vec2<f32>) -> f32 {
    let n = 0.5 * value_noise3(p) + 0.3 * value_noise3(p * 2.1 + 5.0) + 0.2 * value_noise3(p * 4.3 + 9.0);
    return mix(n, value_noise(own * 1.7), 0.25);
}

// How much the scene in front lets of a particle whose near side stands
// `front` metres away and which is `thick` metres deep at this pixel: the
// share of its depth in front of the nearest surface.
fn soft(clip: vec4<f32>, front: f32, thick: f32) -> f32 {
@if(DEPTH_PREPASS && !MULTISAMPLED) {
    let texel = vec2<i32>(clip.xy);
    let ndc = textureLoad(depth_prepass_texture, texel, 0);
    if ndc <= 0.0 {
        return 1.0;
    }
    let scene = -depth_ndc_to_view_z(ndc);
    return saturate((scene - front) / max(thick, 0.05));
} @else {
    return 1.0;
}
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    var shape = 0.0;
    var shade = 1.0;
    let kind = emitter.to_kind.w;
    if kind > 1.5 {
        // A feathery, velocity-aligned bursting water splash plume: wispy
        // liquid filaments fanned outward from the impact core, breaking into
        // delicate spray mist and fine bright droplet speckles as it arcs.
        let p = in.at.xy;
        let r2 = dot(p, p);
        let r = sqrt(r2);
        let age = in.at.z;
        let seed = vec2<f32>(in.at.w, in.at.w * 0.41);
        // Stretch noise along the flight direction (p.y) and fan slightly outward.
        let spray_uv = vec2<f32>(p.x * 2.8, p.y * 1.45 - age * 0.9);
        let wisps = value_noise(spray_uv * 1.9 + seed) * 0.52
            + value_noise(spray_uv * 4.3 + seed * 1.7) * 0.30
            + value_noise(spray_uv * 9.1 + seed * 2.6) * 0.18;
        // Fine mist-droplet scatter around the bursting plume's outer fringe.
        let droplets = smoothstep(0.60, 0.88, value_noise(p * 11.5 + seed * 3.1 - vec2<f32>(0.0, age * 1.4)));
        let envelope = saturate(1.0 - r2);
        let soft_env = envelope * envelope;
        let burst = smoothstep(0.28 + age * 0.24, 0.78, wisps * (0.55 + 0.75 * envelope));
        shape = saturate(soft_env * burst * 0.92 + envelope * droplets * (0.45 - 0.25 * age));
        // Clean luminous froth shading without heavy dark undersides.
        shade = mix(0.88, 1.12, saturate(0.5 + p.y * 0.45)) * mix(0.92, 1.10, wisps);
    } else if kind > 0.5 * SPRAY {
        let across = exp(-in.at.x * in.at.x * 2.5);
        let along = 1.0 - smoothstep(0.4, 1.0, abs(in.at.y));
        shape = across * along;
    } else {
        let r2 = dot(in.at.xy, in.at.xy);
        let round = saturate(1.0 - r2);
        let n = cloud_noise(in.cloud * 0.5, in.at.xy * 0.6 + vec2<f32>(in.at.w, in.at.w * 0.37));
        shape = round * smoothstep(0.38, 0.76, n * (0.65 + 0.55 * round));
    }
    var front = in.depth.x;
    var thick = 0.35 * in.depth.y;
    if kind <= 0.5 * SPRAY || kind > 1.5 {
        // A puff is a ball of mist: its near side and its depth at this pixel.
        let ball = sqrt(saturate(1.0 - dot(in.at.xy, in.at.xy)));
        front = in.depth.x - 0.5 * in.depth.y * ball;
        thick = max(in.depth.y * ball, 0.35 * in.depth.y * 0.3);
    }
    let alpha = saturate(in.light.a * shape * soft(in.clip, front, thick));
    let colour = mix(in.light.rgb * shade, frame.fog_colour.rgb, in.depth.z);
    return vec4<f32>(colour * alpha, alpha);
}
