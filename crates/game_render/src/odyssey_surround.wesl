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

import kjk::odyssey_bindings::{LUMA, VIS_ROOMS, probe_list};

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

// The light from above and from below a surface, over their mean, so 1 in
// every colour where both are alike.
struct Sides {
    above: vec3<f32>,
    below: vec3<f32>,
    // 1 where the bake says them.
    known: f32,
}

// The mean of the way along a wall that the light of a half sphere's upper half
// comes from, weighted by its share on the wall: 4 / (3 pi).
const HALF_LEAN: f32 = 0.4244;

// The two sides of a surface of room `room` that faces `normal`. The room's
// probes give their colours. `lean` is the directional lightmap's way times its
// strength, and says how much of a wall's own light comes from above, so a wall
// under a roof takes little of the sky. A floor or a ceiling cannot tell, and
// takes the room's share.
fn room_sides(room: u32, normal: vec3<f32>, lean: vec3<f32>) -> Sides {
    let found = probe_list.room_sides[min(room, VIS_ROOMS - 1u)];
    let above = dot(found.above.rgb, LUMA);
    let below = dot(found.below.rgb, LUMA);
    if found.above.w < 0.5 || above + below <= 1e-5 {
        return Sides(vec3<f32>(1.0), vec3<f32>(1.0), 0.0);
    }
    var share = above / (above + below);
    let steep = clamp(1.0 - normal.y * normal.y, 0.0, 1.0);
    if dot(lean, lean) > 1e-4 && steep > 0.01 {
        let up = (vec3<f32>(0.0, 1.0, 0.0) - normal * normal.y) / sqrt(steep);
        let own = 0.5 + 0.5 * clamp(dot(lean, up) / (HALF_LEAN * sqrt(steep)), -1.0, 1.0);
        share = mix(share, own, steep);
    }
    return Sides(
        found.above.rgb * (2.0 * share / max(above, 1e-5)),
        found.below.rgb * (2.0 * (1.0 - share) / max(below, 1e-5)),
        1.0,
    );
}

// The light of both sides on a surface whose normal has the height `y`
// (hemisphere lighting).
fn sides_on(sides: Sides, y: f32) -> vec3<f32> {
    return mix(sides.below, sides.above, clamp(0.5 + 0.5 * y, 0.0, 1.0));
}

// `lean` without its part up or down along a surface facing `normal`, which
// `room_sides` has taken.
fn sideways(lean: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let up = vec3<f32>(0.0, 1.0, 0.0) - normal * normal.y;
    return lean - up * (dot(lean, up) / max(dot(up, up), 1e-3));
}

// How many times the baked light of the flat surface `flat` a bump facing `bump`
// takes. In the shade it takes the colour of the light above or below it, as
// much as it leans that way, and the rest of the baked light shapes it sideways.
// `sunlit` is the share of the suns that reaches it, and there it keeps `in_sun`.
fn light_on_bump(room: u32, lean: vec3<f32>, flat: vec3<f32>, bump: vec3<f32>, in_sun: vec3<f32>, sunlit: f32) -> vec3<f32> {
    let sides = room_sides(room, flat, lean);
    if sides.known < 0.5 {
        return in_sun;
    }
    let side = sideways(lean, flat);
    let strength = length(side);
    let way = side / max(strength, 1e-3);
    let turned = clamp(max(dot(bump, way), 0.0) / max(dot(flat, way), 0.15), 0.35, 1.85);
    let sidelong = mix(1.0, turned, min(strength, 1.0) * 0.85);
    let upright = sides_on(sides, bump.y) / max(sides_on(sides, flat.y), vec3<f32>(0.02));
    return mix(upright * sidelong, in_sun, sunlit);
}

// How bright the surroundings are along `way`, over their mean on the surface.
// `lean` is the mean way the light comes from, weighted by its share on a
// surface facing `normal`.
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
    // Light is never below nothing, which bounds both changes.
    let a = along * (min(4.0 * size, 1.0) / max(size, 1e-4));
    let b = clamp(18.0 * (up - 2.0 / 3.0), 0.0, 1.5);
    let shape = max(1.0 + dot(a, way) + b * (clamp(dot(way, normal), 0.0, 1.0) - 2.0 / 3.0), 0.0);
    // A rough surface gathers a wide cone around the way, which evens it out.
    return mix(shape, 1.0, 0.5 * roughness * roughness);
}

// The light of the two sides along `way`, over what lights the flat surface
// `normal`. A way up mirrors the light from above and a way down that from
// below, and a rough surface mixes them near the horizon. A floor never
// mirrors what is below it, nor a ceiling what is above.
fn sides_along(sides: Sides, normal: vec3<f32>, way: vec3<f32>, roughness: f32) -> vec3<f32> {
    if sides.known < 0.5 {
        return vec3<f32>(1.0);
    }
    let spread = 0.05 + 0.95 * roughness * roughness;
    let seen = mix(smoothstep(-spread, spread, way.y), step(0.0, normal.y), normal.y * normal.y);
    let light = mix(sides.below, sides.above, seen);
    return min(light / max(sides_on(sides, normal.y), vec3<f32>(0.02)), vec3<f32>(4.0));
}

// The share of the mean light that the walls of a closed room send back. The
// rest comes from its windows and lamps, which cover little of what surrounds a
// surface.
const WALLS_SEND: f32 = 0.3;

// The light a surface mirrors of its surroundings, linear. `mean` is the mean
// light around it, `sides` its light from above and below, `lean` the way of
// the rest, `open` its ambient occlusion and `face` its mesh's normal.
// `open_air` is 1 under an open sky and 0 in a closed room. A rough surface
// gathers the mean light in both. A smooth one mirrors one spot, and in a room
// that spot is mostly a wall.
fn surround_mirror(
    mean: vec3<f32>,
    lean: vec3<f32>,
    sides: Sides,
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
    let shape = surround_shape(lean, face, way, roughness) * sides_along(sides, face, way, roughness);
    let spot = mix(WALLS_SEND, 1.0, max(open_air, smoothstep(0.1, 0.7, roughness)));
    return mean * surround_brdf(f0, roughness, ndotv)
        * (spot * shape * above * above * surround_open(ndotv, open, roughness));
}
