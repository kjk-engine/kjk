// The calculated sky as it is seen (`lib.rs`): one read of the view's table
// for each pixel that nothing else covers, the suns' own discs, and the
// moons and planets that are only seen.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
import kjk::tone::encode_22;
import kjk::sky_air::view_uv;
@if(SKY_CLOUDS) import kjk::sky_clouds::{clouds_now, thick_clouds, thick_light, thin_clouds, z_up};

struct Dome {
    // The way toward each sun (Bevy space), w the cosine of half its width.
    way1: vec4<f32>,
    way2: vec4<f32>,
    disc1: vec4<f32>,
    disc2: vec4<f32>,
    // The glare around a disc, against the disc: x the tight halo and y how
    // far from the edge it falls to a third, z the wide glow and w how far
    // from the middle it falls to half (radians).
    glare1: vec4<f32>,
    glare2: vec4<f32>,
    // x and y half the width of each sun (radians), z 1 when the main pass is
    // linear, w 1 when the first is a moon plus 2 when the second is.
    more: vec4<f32>,
    // x the brightest star, y the share of the cells that hold one, z the
    // galaxy's band, w the sine of the height where the air hides them.
    stars: vec4<f32>,
}

struct Body {
    // The way toward it (Bevy space), w half its width (radians), 0 for none.
    way: vec4<f32>,
    // rgb its light where it is lit squarely, w the share its dark side shows.
    light: vec4<f32>,
    // The way toward what lights it, w how evenly its lit side shines
    // (`moonshine`).
    lit: vec4<f32>,
    // The way to the right on its face, w the layer of its face in `faces`.
    right: vec4<f32>,
    // rgb the light of its dark plains, against `light`.
    plain: vec4<f32>,
}

// What a full slope and a full brightness of a face stand for (`surface.rs`).
const SLOPE: f32 = 1.0;
const BRIGHTEST: f32 = 2.0;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> dome: Dome;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var sky_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var sky_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> bodies: array<Body>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var faces: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var face_sampler: sampler;
@if(SKY_CLOUDS) {
// The clouds (`clouds.rs`).
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var cloud_lights: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var cloud_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var cloud_mores: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var cloud_near: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var thin_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(11) var thin_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(12) var cloud_now: texture_2d<f32>;
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) way: vec3<f32>,
}

@vertex
fn vertex(@location(0) position: vec3<f32>) -> Varyings {
    var out: Varyings;
    // The box stands around the eye, whatever its own transform says.
    out.way = position;
    out.position = position_world_to_clip(view.world_position + position);
    return out;
}

fn hash3(p: vec3<f32>) -> vec3<f32> {
    var v = vec3<u32>(vec3<i32>(floor(p))) * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return vec3<f32>(v >> vec3<u32>(8u)) / 16777216.0;
}

fn noise(p: vec3<f32>) -> f32 {
    let c = floor(p);
    let f = fract(p);
    let t = f * f * (3.0 - 2.0 * f);
    let o = vec2<f32>(0.0, 1.0);
    let low = mix(mix(hash3(c).x, hash3(c + o.yxx).x, t.x), mix(hash3(c + o.xyx).x, hash3(c + o.yyx).x, t.x), t.y);
    let high = mix(mix(hash3(c + o.xxy).x, hash3(c + o.yxy).x, t.x), mix(hash3(c + o.xyy).x, hash3(c + o.yyy).x, t.x), t.y);
    return mix(low, high, t.z);
}

fn clouds(p: vec3<f32>) -> f32 {
    return (noise(p) + 0.5 * noise(p * 2.03 + 5.1) + 0.25 * noise(p * 4.1 + 9.7) + 0.125 * noise(p * 8.3 + 2.3)) / 1.875;
}

/// The cells along one side of the cube that the stars stand on.
const STAR_CELLS: f32 = 110.0;

/// The stars and the galaxy's band. A cell of a cube around the eye holds one
/// star at most, well inside it, so no pixel looks at a neighbouring cell.
fn star_light(way: vec3<f32>) -> vec3<f32> {
    let clear = smoothstep(0.0, dome.stars.w, way.y);
    let pixel = max(length(fwidth(way)) * 0.7, 1e-5);
    if clear <= 0.0 || (dome.stars.x <= 0.0 && dome.stars.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let long = max(max(abs(way.x), abs(way.y)), abs(way.z));
    let on_cube = way / long;
    let flat_side = vec3<f32>(vec3<f32>(long) == abs(way));
    // The middle of the cell, which stays on the cube's side.
    let cell = floor(on_cube * STAR_CELLS * 0.5) * (1.0 - flat_side) + flat_side * sign(way) * STAR_CELLS;
    let chance = hash3(cell + 512.0);
    let more = hash3(cell + 1536.0);
    // The galaxy crosses the sky as a wide band with dark lanes.
    let across = dot(way, normalize(vec3<f32>(0.62, 0.35, -0.70)));
    let river = exp(-across * across / 0.035);
    let lanes = smoothstep(0.30, 0.68, clouds(way * 5.0 + 3.0));
    var light = vec3<f32>(0.80, 0.86, 1.0) * dome.stars.z * river * lanes * (0.4 + 0.6 * clouds(way * 23.0));
    if chance.x < dome.stars.y * (0.7 + 1.1 * river) {
        let place = (cell + 0.2 + 0.6 * vec3<f32>(chance.yz, more.x)) * 2.0 / STAR_CELLS;
        let star = normalize(place * (1.0 - flat_side) + flat_side * sign(way));
        // Few are bright: each step of brightness has some three times as many.
        let bright = min(0.012 / max(more.y, 0.004), 1.0);
        let width = pixel * (0.75 + 0.6 * bright);
        let off = length(way - star) / width;
        let hue = mix(vec3<f32>(1.0, 0.80, 0.62), vec3<f32>(0.72, 0.84, 1.0), smoothstep(0.1, 0.7, more.z));
        light += hue * dome.stars.x * bright * exp(-off * off);
    }
    return light * clear;
}

fn sun_light(way: vec3<f32>, sun: vec4<f32>, disc: vec4<f32>, glare: vec4<f32>, half_width: f32, moon: bool) -> vec3<f32> {
    if half_width <= 0.0 {
        return vec3<f32>(0.0);
    }
    // The angle from the chord, which keeps its digits where a cosine does not.
    let angle = 2.0 * asin(min(0.5 * length(way - sun.xyz), 1.0));
    let across = angle / half_width;
    let edge = max(fwidth(across), 1e-4);
    let inside = 1.0 - smoothstep(1.0 - edge, 1.0 + edge, across);
    // A sun's disc is darker toward its rim. A moon's is even, with dark seas.
    var limb = 1.0 - 0.6 * (1.0 - sqrt(max(1.0 - across * across, 0.0)));
    if moon {
        let ball = (way - sun.xyz * dot(way, sun.xyz)) / sin(half_width) - sun.xyz * sqrt(max(1.0 - across * across, 0.0));
        let seas = smoothstep(0.42, 0.62, clouds(ball * 1.7 + 11.0));
        limb = mix(1.0, 0.45, seas) * (0.85 + 0.3 * clouds(ball * 7.0));
    }
    let halo = glare.x * exp(-max(angle - half_width, 0.0) / glare.y);
    let wide = angle / glare.w;
    let glow = glare.z / (1.0 + wide * wide) * smoothstep(0.8, 0.0, angle);
    return disc.rgb * (inside * limb + halo + glow);
}

/// The light of ground covered in dust, 1 where it is lit and seen squarely.
/// `even` is 1 for the flat look of a full moon and 0 for a plain matt ball
/// (McEwen's lunar-Lambert law).
fn moonshine(to_light: f32, to_eye: f32, even: f32) -> f32 {
    return mix(to_light, 2.0 * to_light / max(to_light + to_eye, 1e-3), even);
}

/// The bodies' light over `behind`, which they hide. The air in front of them
/// is the sky's own light, so a dark side has the sky's colour.
fn over_bodies(way: vec3<f32>, behind: vec3<f32>) -> vec3<f32> {
    let pixel = length(fwidth(way));
    let risen = smoothstep(-pixel, pixel, way.y);
    var light = behind;
    for (var i = 0u; i < arrayLength(&bodies); i++) {
        let body = bodies[min(i, arrayLength(&bodies) - 1u)];
        let toward = body.way.xyz;
        let half_width = body.way.w;
        let across = 2.0 * asin(min(0.5 * length(way - toward), 1.0)) / max(half_width, 1e-5);
        let edge = max(pixel / max(half_width, 1e-5), 1e-4);
        if half_width <= 0.0 || across >= 1.0 + edge {
            continue;
        }
        let inside = (1.0 - smoothstep(1.0 - edge, 1.0 + edge, across)) * risen;
        let flat_way = (way - toward * dot(way, toward)) / sin(half_width);
        let ball = normalize(flat_way - toward * sqrt(max(1.0 - across * across, 0.0)));
        let right = body.right.xyz;
        let up = cross(right, toward);
        let at = vec2<f32>(dot(flat_way, right), -dot(flat_way, up)) * 0.5 + 0.5;
        // `pixel` is about 1.4 times as wide as a pixel.
        let texels = 0.35 * f32(textureDimensions(faces).x) * pixel / sin(half_width);
        let face = textureSampleLevel(faces, face_sampler, at, i32(body.right.w), log2(max(texels, 1.0)));
        let slope = (face.x * 2.0 - 1.0) * SLOPE * right + (face.y * 2.0 - 1.0) * SLOPE * up;
        let ground = normalize(ball - slope + ball * dot(ball, slope));
        // High ground catches the light a little way into the night.
        let day = smoothstep(-0.10, 0.04, dot(ball, body.lit.xyz));
        let shine = moonshine(max(dot(ground, body.lit.xyz), 0.0) * day, max(dot(ground, -toward), 0.05), body.lit.w);
        let bright = face.z * BRIGHTEST * mix(vec3<f32>(1.0), body.plain.rgb, face.w);
        let lit = mix(body.light.w, 1.0, shine);
        light = mix(light, body.light.rgb * bright * lit, inside);
    }
    return light;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    let way = normalize(in.way);
    // Level 0, as the turn jumps from 1 to 0 at one side of the sky.
    let air = textureSampleLevel(sky_tex, sky_sampler, view_uv(way), 0.0).rgb;
    var light = air;
    light += sun_light(way, dome.way1, dome.disc1, dome.glare1, dome.more.x, dome.more.w == 1.0 || dome.more.w == 3.0);
    light += sun_light(way, dome.way2, dome.disc2, dome.glare2, dome.more.y, dome.more.w >= 2.0);
    light += over_bodies(way, star_light(way));
@if(SKY_CLOUDS) {
    // The clouds stand in front of the suns, the moons and the stars.
    let up = z_up(way);
    if up.z > 0.0 {
        let now = clouds_now(cloud_now);
        let veil = thin_clouds(now, thin_tex, thin_sampler, up, air);
        let thick = thick_clouds(now, cloud_lights, cloud_mores, cloud_near, cloud_sampler, up);
        light = (light * veil.a + veil.rgb) * thick.light.w + thick_light(now, thick, air);
    }
}
    if dome.more.z < 0.5 {
        light = encode_22(min(light, vec3<f32>(1.0)));
    }
    return vec4<f32>(light, 1.0);
}
