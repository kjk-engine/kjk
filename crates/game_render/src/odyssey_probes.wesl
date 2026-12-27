// The light probes. It is split out of the main surface shader, `odyssey.wesl`,
// which imports it.

import kjk::odyssey_bindings::{PROBE_SLOTS, probe_list};
import kjk::tone::{decode_22};

// Whether the light probes hold their light without the live sun, which the
// shader adds (`light_probes::ProbeSun`). Only a bake of Enhanced
// Lightmaps stores them so.
fn probe_sun() -> bool {
@if(FITTED_LIGHTS) {
    return probe_list.sun_way.w > 0.5 && probe_list.sun_curve.x > 0.01;
} @else {
    return false;
}
}

// Whether the light probes light model `owner`: the model has an entry,
// and the entry has light. `probe_light` answers the same in its w part, but
// it also works out the light, which this check does not need.
fn probe_has_light(owner: u32) -> bool {
    return owner < PROBE_SLOTS && probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light[0].w >= 0.5;
}

// The light probes' light of model `owner` on a surface facing `normal`:
// the six colours weighed by the normal's squared parts. A zero normal
// takes the mean of the six. The w part is 0 when the model has no entry
// with light, and the area's flat ambient then lights it.
fn probe_light(owner: u32, normal: vec3<f32>) -> vec4<f32> {
    if owner >= PROBE_SLOTS {
        return vec4<f32>(0.0);
    }
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    if light[0].w < 0.5 {
        return vec4<f32>(0.0);
    }
    let use_sun_curve = probe_sun() && !(probe_list.sun_colour.w > 0.5 && light[5].w < 0.5);
    if dot(normal, normal) < 1e-8 {
        let mean = (light[0].rgb + light[1].rgb + light[2].rgb + light[3].rgb + light[4].rgb + light[5].rgb) / 6.0;
        if use_sun_curve {
            // The mean of how squarely the six sides face the sun.
            let facing = dot(abs(probe_list.sun_way.xyz), vec3<f32>(1.0)) / 6.0;
            return vec4<f32>(probe_sun_curve(mean + probe_list.sun_colour.rgb * facing * light[1].w), 1.0);
        }
        return vec4<f32>(mean, 1.0);
    }
    let n = normalize(normal);
    let w = n * n;
    let x = select(light[1].rgb, light[0].rgb, n.x > 0.0);
    let y = select(light[3].rgb, light[2].rgb, n.y > 0.0);
    let z = select(light[5].rgb, light[4].rgb, n.z > 0.0);
    let blended = x * w.x + y * w.y + z * w.z;
    if use_sun_curve {
        let facing = max(0.0, dot(n, probe_list.sun_way.xyz));
        return vec4<f32>(probe_sun_curve(blended + probe_list.sun_colour.rgb * facing * light[1].w), 1.0);
    }
    return vec4<f32>(blended, 1.0);
}

// The bake's curve (`eased_level` in `crates/kjk/src/detail_bake/gpu.rs`)
// on linear light with the live sun added, at the level the lightmaps store
// (half, `GAIN` there). The bake puts each probe's side through it, and the
// shader puts the blend of the sides through it, which is the same for a
// surface that faces one of the six ways and close to it for the rest.
fn probe_sun_curve(light: vec3<f32>) -> vec3<f32> {
    let curve = probe_list.sun_curve.xyz;
    let level = pow(max(light, vec3<f32>(0.0)), vec3<f32>(1.0 / max(curve.x, 1e-4)));
    let brightness = dot(level, vec3<f32>(0.2126, 0.7152, 0.0722));
    var eased = level;
    if brightness > curve.y && brightness > 1e-5 {
        let over = brightness - curve.y;
        eased = level * ((curve.y + over * curve.z / max(curve.z + over, 1e-5)) / brightness);
    }
    return eased * 0.5;
}

// Whether model `owner` uses Phase 3 hybrid lighting (indirect-only 3D probe
// irradiance + live direct fitted lights & twin suns).
fn probe_is_hybrid(owner: u32) -> bool {
    if owner >= PROBE_SLOTS || probe_list.sun_colour.w < 0.5 {
        return false;
    }
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    return light[0].w > 0.5 && light[5].w > 0.5;
}

// Whether model `owner` is a creature's body, and not a door or a placeable
// (`light_probes::model_kind`).
fn probe_is_character(owner: u32) -> bool {
    if owner >= PROBE_SLOTS {
        return false;
    }
    let kind = probe_list.entries[owner].light[5].w;
    return kind > 1.5 || kind < -0.5;
}

// Phase 3 linear HDR indirect probe irradiance of model `owner` along `normal`
// (without tone-curve compression; no live direct sun baked in).
fn probe_indirect_linear(owner: u32, normal: vec3<f32>) -> vec3<f32> {
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    if dot(normal, normal) < 1e-8 {
        let mean = (light[0].rgb + light[1].rgb + light[2].rgb + light[3].rgb + light[4].rgb + light[5].rgb) / 6.0;
        return max(mean, vec3<f32>(0.0));
    }
    let n = normalize(normal);
    let w = n * n;
    let x = select(light[1].rgb, light[0].rgb, n.x > 0.0);
    let y = select(light[3].rgb, light[2].rgb, n.y > 0.0);
    let z = select(light[5].rgb, light[4].rgb, n.z > 0.0);
    return max(x * w.x + y * w.y + z * w.z, vec3<f32>(0.0));
}

// Per-model hybrid metadata: x = direct_scale, y = sun1_vis, z = sun2_vis, w = room.
fn probe_hybrid_meta(owner: u32) -> vec4<f32> {
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    return vec4<f32>(light[2].w, light[1].w, light[3].w, light[4].w);
}

// The part of `probe_light` that comes from the probe's light from above:
// the up colour weighed by how much the normal faces up. The rest of
// `probe_light` is the probe's sides.
fn probe_light_above(owner: u32, normal: vec3<f32>) -> vec3<f32> {
    if owner >= PROBE_SLOTS {
        return vec3<f32>(0.0);
    }
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    if light[0].w < 0.5 {
        return vec3<f32>(0.0);
    }
    var up = light[2].rgb;
    if probe_sun() && !(probe_list.sun_colour.w > 0.5 && light[5].w < 0.5) {
        // Under the live sun the up colour is linear and without the sun.
        up = probe_sun_curve(up + probe_list.sun_colour.rgb * max(0.0, probe_list.sun_way.y) * light[1].w);
    }
    if dot(normal, normal) < 1e-8 {
        return up / 6.0;
    }
    let n = normalize(normal);
    return select(vec3<f32>(0.0), up * n.y * n.y, n.y > 0.0);
}

// The light probes' light around the way `way`, linear, for what model `owner`
// mirrors. The live sun is left out, because it makes a highlight of its own.
// `hybrid` says that the entry holds linear light (`probe_is_hybrid`).
fn probe_mirrored(owner: u32, way: vec3<f32>, hybrid: bool) -> vec3<f32> {
    if owner >= PROBE_SLOTS {
        return vec3<f32>(0.0);
    }
    if hybrid {
        return probe_indirect_linear(owner, way);
    }
    let light = probe_list.entries[min(owner, PROBE_SLOTS - 1u)].light;
    if light[0].w < 0.5 {
        return vec3<f32>(0.0);
    }
    let w = way * way;
    let blended = select(light[1].rgb, light[0].rgb, way.x > 0.0) * w.x
        + select(light[3].rgb, light[2].rgb, way.y > 0.0) * w.y
        + select(light[5].rgb, light[4].rgb, way.z > 0.0) * w.z;
    if probe_sun() && !(probe_list.sun_colour.w > 0.5 && light[5].w < 0.5) {
        return decode_22(probe_sun_curve(blended));
    }
    return decode_22(blended);
}
