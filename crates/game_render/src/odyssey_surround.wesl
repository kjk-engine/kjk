// What an ordinary surface mirrors of the light around it. It is split out of
// the main surface shader, `odyssey.wesl`, which imports it.
//
// Only textures that KOTOR gave an env map mirror a picture, and only smooth or
// metal ones are drawn by the reflection pass. Everything else, such as stone,
// takes its reflection from the light that already lights it: the bake's or the
// light probes'. No picture of the area is needed, and a dark room stays dark.
//
// The split sum of Karis ("Real Shading in Unreal Engine 4", 2013) takes the
// light around the mirrored way times how much the surface reflects. The way
// the baked light comes from gives a rough picture of that light, as the "fake
// radiance probe" of https://c0de517e.com/006_cubemap_occlusion.htm does.

import kjk::odyssey_bindings::{LUMA};

// How much light a surface sends back from an even surrounding (Karis's fit of
// the split sum's table, "Physically Based Shading on Mobile", 2014).
fn surround_brdf(f0: vec3<f32>, roughness: f32, ndotv: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * ndotv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return max(f0 * ab.x + vec3<f32>(ab.y), vec3<f32>(0.0));
}

// The specular share of an ambient occlusion `open` (Lagarde and de Rousiers,
// "Moving Frostbite to Physically Based Rendering", 2014). A rough surface
// takes the occlusion as it is, a smooth one less of it seen from the front.
fn surround_open(ndotv: f32, open: f32, roughness: f32) -> f32 {
    return clamp(pow(ndotv + open, exp2(-16.0 * roughness * roughness - 1.0)) - 1.0 + open, 0.0, 1.0);
}

// How bright the surroundings are along `way`, over their mean on the surface.
// `lean` is the directional lightmap's way times its strength: the mean way the
// light comes from, weighted by its share on a surface facing `normal`.
//
// The light is taken to change evenly across the half sphere over the surface,
// `1 + a . t + b (c - 2/3)`, with t the part of a way along the surface and c
// the part along its normal. Its mean way is then a / 4 along the surface and
// 2/3 + b / 18 along the normal, so the lean gives back both a and b.
fn surround_shape(lean: vec3<f32>, normal: vec3<f32>, way: vec3<f32>, roughness: f32) -> f32 {
    if dot(lean, lean) < 1e-4 {
        return 1.0;
    }
    let up = dot(lean, normal);
    let along = lean - normal * up;
    let size = length(along);
    // Light is never below nothing, which bounds both changes. A sky is only
    // somewhat brighter at its horizon, so `b` stays above -0.3.
    let a = along * (min(4.0 * size, 1.0) / max(size, 1e-4));
    let b = clamp(18.0 * (up - 2.0 / 3.0), -0.3, 1.5);
    let shape = max(1.0 + dot(a, way) + b * (clamp(dot(way, normal), 0.0, 1.0) - 2.0 / 3.0), 0.0);
    // A rough surface gathers a wide cone around the way, which evens it out.
    return mix(shape, 1.0, 0.5 * roughness * roughness);
}

// The share of the mean light that the walls of a closed room send back. The
// rest comes from its windows and lamps, which cover little of what surrounds a
// surface.
const WALLS_SEND: f32 = 0.3;

// The light a surface mirrors of its surroundings, linear. `mean` is the mean
// light around it, `open` its ambient occlusion and `face` its mesh's normal.
// `open_air` is 1 under an open sky and 0 in a closed room. A rough surface
// gathers the mean light in both. A smooth one mirrors one spot, and in a room
// that spot is mostly a wall.
fn surround_mirror(
    mean: vec3<f32>,
    lean: vec3<f32>,
    normal: vec3<f32>,
    face: vec3<f32>,
    view_dir: vec3<f32>,
    roughness: f32,
    f0: vec3<f32>,
    open: f32,
    open_air: f32,
) -> vec3<f32> {
    if dot(mean, LUMA) <= 1e-5 {
        return vec3<f32>(0.0);
    }
    let ndotv = clamp(dot(normal, view_dir), 0.0, 1.0);
    let way = reflect(-view_dir, normal);
    // A bump may mirror a way that goes into its own surface (Russell,
    // "Horizon Occlusion for Normal Mapped Reflections").
    let above = clamp(1.0 + dot(way, face), 0.0, 1.0);
    let shape = surround_shape(lean, face, way, roughness);
    let spot = mix(WALLS_SEND, 1.0, max(open_air, smoothstep(0.1, 0.7, roughness)));
    return mean * surround_brdf(f0, roughness, ndotv)
        * (spot * shape * above * above * surround_open(ndotv, open, roughness));
}
