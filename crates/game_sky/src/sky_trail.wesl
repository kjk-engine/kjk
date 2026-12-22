// The trails of the ships (`traffic/trails.rs`): ribbons whose width turns to
// the camera. A trail is thin air full of small grains, so it scatters the
// suns' light mostly onward and is brightest against a sun.
//
// The glints are in the same draw: soft points that only add light.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
import kjk::tone::encode_22;
import kjk::sky_air::{PI, dust_phase, view_uv};

struct Point {
    // w its width.
    at: vec4<f32>,
    // rgb the share of each colour it scatters, w its density.
    look: vec4<f32>,
}

struct Light {
    way1: vec4<f32>,
    sun1: vec4<f32>,
    way2: vec4<f32>,
    sun2: vec4<f32>,
    // w 1 when the main pass is linear.
    soft: vec4<f32>,
    ground: vec4<f32>,
    // rgb what a metre of air takes out, w 1 when the sky is calculated.
    air: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> light: Light;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> points: array<Point>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var sky_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var sky_sampler: sampler;

const STEPS: u32 = 48u;
// The narrowest a ribbon is drawn, in pixels. It is thinner in return.
const LEAST_PX: f32 = 3.0;
// The widest, as a share of the picture's height, so that a trail overhead
// does not cross the picture as a beam.
const MOST: f32 = 0.014;
// How much of a coloured trail goes when it is 8 or more pixels wide.
const NEAR_THINS: f32 = 0.94;
// How much more a dark colour's light is swallowed than scattered.
const SWALLOWS: f32 = 2.5;
// The share of the suns' light that comes out to every side, after going from
// grain to grain.
const PASSED_ON: f32 = 0.35;
// Half a glint's side, in pixels.
const GLINT_PX: f32 = 7.0;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) side: f32,
    @location(2) look: vec4<f32>,
    // Where in a glint, or 2 in a trail.
    @location(3) spot: vec2<f32>,
}

fn point_at(index: u32) -> Point {
    return points[min(index, arrayLength(&points) - 1u)];
}

@vertex
fn vertex(@location(0) corner: vec3<f32>) -> Varyings {
    let index = u32(corner.x + 0.5);
    let step = index % STEPS;
    let here = point_at(index);
    if corner.z != 0.0 {
        let pixel_m = 2.0 * length(view.world_position - here.at.xyz)
            / (view.clip_from_view[1][1] * view.viewport.w);
        let half_side = GLINT_PX * pixel_m;
        let right = view.world_from_view[0].xyz;
        let up = view.world_from_view[1].xyz;
        var glint: Varyings;
        // A little nearer than the ship, which would hide half of it.
        let nearer = normalize(view.world_position - here.at.xyz) * 5.0;
        glint.world = here.at.xyz + nearer + (right * corner.y + up * corner.z) * half_side;
        glint.spot = corner.yz;
        glint.look = here.look;
        glint.position = position_world_to_clip(glint.world);
        return glint;
    }
    let before = point_at(select(index - 1u, index, step == 0u));
    let after = point_at(select(index + 1u, index, step == STEPS - 1u));
    let along = after.at.xyz - before.at.xyz;
    let way = along / max(length(along), 1e-4);
    let to_eye = view.world_position - here.at.xyz;
    let far = max(length(to_eye), 1e-3);
    let turned = cross(way, to_eye / far);
    let open = length(turned);
    let pixel = 2.0 * far / (view.clip_from_view[1][1] * view.viewport.w);
    let width = clamp(here.at.w, LEAST_PX * pixel, MOST * view.viewport.w * pixel);
    var out: Varyings;
    out.world = here.at.xyz + turned / max(open, 1e-4) * (0.5 * width * corner.y);
    out.side = corner.y;
    out.spot = vec2<f32>(2.0);
    out.look = here.look;
    // Seen from its end a flat ribbon would show its edge.
    out.look.w *= min(here.at.w / width, 1.0) * smoothstep(0.03, 0.25, open);
    // Coloured dust that shows as a line from afar would be a solid bar from
    // nearby, so it is thinner the wider it is in the picture.
    let coloured = 1.0 - min(here.look.r, min(here.look.g, here.look.b));
    out.look.w *= 1.0 - NEAR_THINS * coloured * smoothstep(2.5, 8.0, width / pixel);
    // Soft at the ship and at the end.
    out.look.w *= smoothstep(0.0, 6.0, f32(step)) * smoothstep(0.0, 16.0, f32(STEPS - 1u - step));
    out.position = position_world_to_clip(out.world);
    return out;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    if in.spot.x < 1.5 {
        let seen = exp(-light.air.rgb * length(in.world - view.world_position));
        // A small core, and a faint glow around it.
        let r2 = dot(in.spot, in.spot);
        let round = (exp(-45.0 * r2) + 0.06 * exp(-5.0 * r2)) * smoothstep(1.0, 0.7, sqrt(r2));
        var flash = in.look.rgb * round * seen;
        if light.soft.w < 0.5 {
            flash = encode_22(min(flash, vec3<f32>(1.0)));
        }
        return vec4<f32>(flash, 0.0);
    }
    let across = 1.0 - in.side * in.side;
    let thick = in.look.w * across * across;
    let cover = 1.0 - exp(-thick);
    let from_eye = in.world - view.world_position;
    let far = length(from_eye);
    let way = from_eye / far;
    let onward1 = mix(1.0 / (4.0 * PI), dust_phase(dot(way, light.way1.xyz), 0.72), 0.7);
    let onward2 = mix(1.0 / (4.0 * PI), dust_phase(dot(way, light.way2.xyz), 0.72), 0.7);
    var colour = in.look.rgb * (PI * (light.sun1.rgb * onward1 + light.sun2.rgb * onward2)
        + PASSED_ON * (light.sun1.rgb + light.sun2.rgb)
        + 0.5 * (light.soft.rgb + light.ground.rgb));
    var swallowed = vec3<f32>(0.0);
    if light.air.w > 0.5 {
        let behind = textureSampleLevel(sky_tex, sky_sampler, view_uv(way), 0.0).rgb;
        let seen = exp(-light.air.rgb * far);
        colour = mix(behind, colour, seen);
        // Coloured dust takes more of the sky's light behind it in the
        // colours that it does not scatter.
        let through = exp(-thick * (1.0 + SWALLOWS * (1.0 - in.look.rgb)));
        swallowed = behind * (1.0 - cover - through) * seen;
    }
    if light.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
        swallowed = vec3<f32>(0.0);
    }
    return vec4<f32>(colour * cover - swallowed, cover);
}
