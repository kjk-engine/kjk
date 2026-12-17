// The body of the water for the water system (`kjk_game::water_field`):
// the swell that feels the depth, the surf and its foam, and the colour of
// the water from its liquid, its depth and the floor under it. It draws an
// opaque sea in an area with water files. The shore strip's swash is in
// odyssey_water_shore.wesl, which uses the same parts.
//
// The colour that rises out of the water is the liquid's deep colour where
// the water is deep, and the floor seen through it where it is shallow: the
// floor's light comes back through twice the depth, absorbed by the
// liquid's absorption per metre. The surface adds the original cube map's
// reflection by water's Fresnel (F0 0.02), the sun's glitter on the live
// waves, the light under the crests and the foam.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view};
import kjk::tone::{decode_22, encode_22};
import kjk::odyssey_bindings::{
    ENVMAP, HAS_BUMPMAP, LUMA, WATER_BUMP, base_sampler, bump_normal_texture, envmap_sampler,
    envmap_texture, lights, params, probe_list, water_spectrum_sampler, water_spectrum_texture
};
import kjk::odyssey_helpers::{safe_normalize};
import kjk::odyssey_brdf::{ggx_spec};
import kjk::odyssey_water::{WaterShade, sample_cellular_foam, water_caustics};
import kjk::odyssey_water_field::{
    WaterLiquid, WaterPoint, WaveSample, water_body, water_clock, water_contact_away, water_liquid_of,
    water_params, water_point, water_waves
};

const TAU_W: f32 = 6.2831853;

// The normal of the sea's surface that `water_sea` drew last, which the
// main shader writes where the reflections read the shaded normals.
var<private> water_sea_normal: vec3<f32>;

struct WaterLight {
    sun_dir: vec3<f32>,
    sun: vec3<f32>,
    // How lit the water is overall: about 1 in daylight, low in a dark
    // room. It has no floor, so dark water stays dark.
    level: f32,
}

fn water_light(world: vec3<f32>) -> WaterLight {
    let level = clamp(
        dot(decode_22(params.world_ambient.rgb), LUMA) * 1.8 + select(0.0, 0.65, probe_list.sun_way.w > 0.5),
        0.0,
        1.15,
    );
    var dir = normalize(vec3<f32>(-0.32, 0.52, 0.79));
    var col = vec3<f32>(1.0, 0.97, 0.9) * level;
    if probe_list.sun_way.w > 0.5 {
        dir = probe_list.sun_way.xyz;
        col = probe_list.sun_colour.rgb;
    } else if lights.sun_pos_valid.w > 0.5 {
        let to_l = lights.sun_pos_valid.xyz - world;
        let dist = length(to_l);
        if dist > 1.0 && to_l.y > 0.0 {
            dir = to_l / dist;
            col = lights.sun_color.rgb;
        }
    }
    return WaterLight(dir, col, level);
}

struct Swell {
    slope: vec2<f32>,
    // The height above the still water, in metres.
    height: f32,
    // From 0 where the waves run whole to 1 where every crest has broken.
    broken: f32,
    // The seconds since the last crest passed this point.
    age: f32,
    // The swell's period, rounded so a whole number of periods fills the
    // clock's hour.
    period: f32,
    // How high the wave is here, crest to trough.
    wave_m: f32,
    // The number of the crest that last passed this point, which counts up
    // by one each period.
    crest: f32,
    // How near the wave is to breaking, from 0 in deep water to 1 where it
    // breaks.
    steep: f32,
}

// The swell at `p`: crests that arrive from deep water by the field's
// arrival times, grow as the water gets shallow (Green's law), and break
// when their height reaches the shore's break ratio of the depth.
fn water_swell(xz: vec2<f32>, p: WaterPoint, depth: f32) -> Swell {
    let t = water_clock();
    let period = 3600.0 / max(round(3600.0 / max(water_params.swell.y, 1.0)), 1.0);
    let deep_m = max(water_params.shore_c.w, 1.0);
    let d = max(depth, 0.03);
    // Slow groups of higher and lower waves, and crests that wander a
    // little along their length.
    let groups = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, xz / 151.0 + vec2<f32>(0.0011, -0.0007) * t, 4.0).b;
    // Two scales of wander, 67 m and 17 m, so the crests arrive as staggered
    // arcs and never as rails that trace the depth's contour lines.
    let wander = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, xz / 67.0, 3.0).a
        + 0.6 * (textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, xz / 17.0 + vec2<f32>(0.31, 0.77), 2.0).b - 0.5);
    let group_gain = mix(0.55, 1.35, smoothstep(0.2, 0.8, groups));
    let deep_wave = water_params.swell.x * group_gain;
    let shoaled = deep_wave * pow(clamp(deep_m / d, 1.0, 6.0), 0.25);
    let ratio = max(water_params.shore_a.x, 0.1);
    let limit = ratio * d;
    let broken = smoothstep(0.85, 1.1, shoaled / max(limit, 1e-3));
    // A broken wave runs on as a bore about as high as the depth allows.
    let wave_m = min(shoaled, limit * mix(1.0, 0.75, broken));
    let phase = (t - p.arrival - (wander - 0.5) * 1.6) / period;
    let s = fract(phase);
    // A crest sharper than a sine, more so as the wave nears breaking.
    let steep = clamp(shoaled / max(limit, 1e-3), 0.0, 1.0);
    let k = mix(1.0, 3.5, steep);
    let c = 0.5 + 0.5 * cos(TAU_W * s);
    let height = wave_m * (pow(c, k) - 0.5);
    let dh_ds = wave_m * k * pow(max(c, 1e-4), k - 1.0) * (-0.5 * TAU_W * sin(TAU_W * s));
    // The phase falls by the field's slowness over the period per metre
    // along the swell's travel. The swell is gone over dry cells of the
    // field, whose arrival times the search never reached, as under a strip
    // that lies above its lake; and its slope is at most 0.4.
    let wet = smoothstep(-1.0, 1.0, p.edge);
    let raw_slope = -dh_ds * (p.slowness / period) * p.travel * wet;
    let slope = raw_slope * min(1.0, 0.4 / max(length(raw_slope), 1e-4));
    return Swell(slope, height * wet, broken * smoothstep(0.0, 0.05, depth) * wet, s * period, period, wave_m * wet, floor(phase), steep * wet);
}

// How much foam the surf holds at a point the swell's crests last passed
// `age` seconds ago: each broken crest leaves foam that fades with the
// shore's linger time, so a little stays between the waves.
fn surf_foam(swell: Swell) -> vec2<f32> {
    let linger = max(water_params.shore_a.w, 0.2);
    let keep = exp(-swell.period / linger);
    let fresh = exp(-swell.age / linger) / (1.0 - keep);
    // The white roller on the crest's front, just as it passes.
    let to_crest = min(swell.age, swell.period - swell.age);
    let roller = exp(-pow(to_crest / 0.3, 2.0));
    return vec2<f32>(clamp(fresh * 0.75, 0.0, 1.2), roller) * swell.broken;
}

// The surf's own foam clouds at `xz`, from 0 to 1: the white masses each
// broken wave lays over the shallows and carries up the swash, which the
// original drew with wave sprites. Each crest lays clouds of its own where
// it breaks. They swell, drift shoreward with the bore, slowing, and fade
// over the shore's foam linger time. The clouds of the last crest and of
// the one before it are both drawn, and a cloud is born at nothing and has
// faded to nothing two periods later, so none pops in or out where a
// crest's front passes. `zone` is how much of the surf the point holds.
fn surf_clouds(xz: vec2<f32>, p: WaterPoint, swell: Swell, zone: f32) -> f32 {
    let strength = water_params.surf.x;
    if strength <= 0.0 || zone <= 0.001 {
        return 0.0;
    }
    let size = max(water_params.surf.y, 0.5);
    let life = max(water_params.shore_a.w, 0.5);
    var most = 0.0;
    for (var k = 0u; k < 2u; k = k + 1u) {
        let age = swell.age + f32(k) * swell.period;
        let crest = swell.crest - f32(k);
        let alive = smoothstep(0.0, 0.7, age) * exp(-age / life);
        if alive < 0.01 {
            continue;
        }
        let seed = fract(vec2<f32>(crest * 0.6180339, crest * 0.3771)) * 97.0;
        let drift = p.travel * (2.0 * life * (1.0 - exp(-age / life)));
        let q = (xz - drift) / size + seed;
        let big = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, q * 0.37, 2.0).a;
        let small = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, q * 1.3 + vec2<f32>(0.41, 0.17), 1.0).b;
        let n = big * 0.72 + small * 0.28;
        // A cloud spreads as it ages, then thins as it fades.
        let cover = clamp(alive * 1.25 * strength * zone * (0.8 + 0.35 * smoothstep(0.0, 1.5, age)), 0.0, 1.0);
        let level = 1.0 - 0.8 * cover;
        // Soft edges: a cloud thins out over a wide band, as the sprites'
        // billows do.
        most = max(most, smoothstep(level - 0.3, level + 0.22, n) * smoothstep(0.0, 0.25, cover));
    }
    return most;
}

// The floor's colour under the water at `p`, linear: the field's, from the
// floor's own texture, or the liquid's.
fn water_bed(p: WaterPoint, liquid: WaterLiquid) -> vec3<f32> {
    // Under a painted sea the field holds the paint, not the floor, so the
    // floor is the liquid's own bed colour.
    return select(liquid.bed.rgb, p.bed, p.bed.r >= 0.0 && liquid.look.z < 0.5);
}

// The colour the water itself sends back at `p`, `depth` metres deep. A
// painted sea's water is its paint, as the original draws it.
fn water_body_at(p: WaterPoint, depth: f32, liquid: WaterLiquid) -> vec3<f32> {
    if liquid.look.z > 0.5 && p.bed.r >= 0.0 {
        return p.bed;
    }
    return water_body_colour(depth, liquid);
}

// How much darker sand or rock is under water than dry, as wet sand is.
const UNDER_WATER_DARK: f32 = 0.55;

// The colour that rises out of water `depth` metres deep of `liquid`, over
// a floor of colour `bed` lit by `light`.
fn water_rising(depth: f32, liquid: WaterLiquid, bed: vec3<f32>, body: vec3<f32>, light: f32, caustic: f32) -> vec3<f32> {
    let through = exp(-2.0 * max(depth, 0.0) * liquid.absorption.rgb);
    let floor_light = bed * UNDER_WATER_DARK * light * (1.0 + caustic);
    return mix(body * light, floor_light, through);
}

// The colour the water itself sends back `depth` metres deep: the liquid's
// shallow colour in thin water, turning to its deep colour over the
// liquid's shallow depth.
fn water_body_colour(depth: f32, liquid: WaterLiquid) -> vec3<f32> {
    if liquid.shallow.a <= 0.0 {
        return liquid.deep.rgb;
    }
    return mix(liquid.deep.rgb, liquid.shallow.rgb, exp(-max(depth, 0.0) / liquid.shallow.a));
}

// The original's flip-book ripples, as a push on the normal, so the water
// keeps the fine life of its bump map under the new waves.
fn original_ripples(uv: vec2<f32>, normal: vec3<f32>, dp1: vec3<f32>, dp2: vec3<f32>, duv1: vec2<f32>, duv2: vec2<f32>) -> vec3<f32> {
    if (params.flags & HAS_BUMPMAP) == 0u {
        return vec3<f32>(0.0);
    }
    let step = 1.0 / max(vec2<f32>(textureDimensions(bump_normal_texture, 0)), vec2<f32>(1.0));
    let h = textureSampleLevel(bump_normal_texture, base_sampler, uv, 0.0).r;
    let hu = textureSampleLevel(bump_normal_texture, base_sampler, uv + vec2<f32>(step.x, 0.0), 0.0).r - h;
    let hv = textureSampleLevel(bump_normal_texture, base_sampler, uv + vec2<f32>(0.0, step.y), 0.0).r - h;
    let dp2perp = cross(normal, dp2);
    let dp1perp = cross(dp1, normal);
    let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
    let bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
    let scale = inverseSqrt(max(max(dot(tangent, tangent), dot(bitangent, bitangent)), 1e-20));
    return WATER_BUMP * (hu * tangent + hv * bitangent) * scale;
}

// The reflection of the area's sky in direction `dir`: the original cube
// map; where the mesh has none (Lehon's painted sea, the shore strips), the
// liquid's cube map's mean colour; else a sky from the fog's colour.
fn water_sky(dir: vec3<f32>, lod: f32, liquid: WaterLiquid) -> vec3<f32> {
    // A liquid that names its sky's colour reflects that, brightening toward
    // the horizon as a hazy sky does, in place of its cube map.
    // The cube map's own light and dark vary it, so the waves catch its
    // brighter parts, such as Telos's glowing pylons.
    if liquid.look.w > 0.5 {
        let up = pow(clamp(dir.y, 0.0, 1.0), 0.6);
        var shade = 1.0;
        if (params.flags & ENVMAP) != 0u && liquid.sky.a > 1e-4 {
            let lookup = vec3<f32>(dir.x, -dir.z, dir.y);
            let cube = decode_22(textureSampleLevel(envmap_texture, envmap_sampler, lookup, lod).rgb);
            shade = clamp(dot(cube, vec3<f32>(0.2126, 0.7152, 0.0722)) / liquid.sky.a, 0.45, 2.2);
        }
        return liquid.sky.rgb * mix(1.15, 0.8, up) * shade;
    }
    if (params.flags & ENVMAP) != 0u {
        let lookup = vec3<f32>(dir.x, -dir.z, dir.y);
        return decode_22(textureSampleLevel(envmap_texture, envmap_sampler, lookup, lod).rgb);
    }
    if liquid.sky.a > 0.5 {
        return liquid.sky.rgb;
    }
    let fog_lin = decode_22(params.fog_color.rgb);
    let up = pow(clamp(max(dir.y, 0.0), 0.0, 1.0), 0.55);
    return mix(fog_lin, fog_lin * vec3<f32>(0.55, 0.7, 1.0), up);
}

// The water against something that stands in it, such as a hull, a pylon,
// a post or a rock, from the field's distance to the nearest contact. Each
// crest of the swell surges against the object and leaves a rim of foam at
// its foot, and a ring of foam and a ripple run out from it and fade. Some
// churned lace stays round the object between the crests, and the water
// there is milky with bubbles.
struct ContactWash {
    // The push on the surface's slope.
    slope: vec2<f32>,
    // The solid foam at the object's foot, from 0 to 1.
    rim: f32,
    // The ring of foam that runs out after each crest.
    ring: f32,
    // The lace that stays round the object.
    churn: f32,
    // How milky the water is with bubbles.
    milk: f32,
}

fn contact_wash(xz: vec2<f32>, p: WaterPoint, swell: Swell, t: f32) -> ContactWash {
    let strength = water_params.shore_c.x;
    let reach = max(water_params.shore_c.y, 0.2);
    var out = ContactWash(vec2<f32>(0.0), 0.0, 0.0, 0.0, 0.0);
    if strength <= 0.0 || p.contact > reach * 3.0 {
        return out;
    }
    // The distance wanders along the object over about 2 m and 6 m, so the
    // foam's edge is ragged and never follows the object's outline.
    let wobble = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, xz / 6.0 + vec2<f32>(0.013, 0.007) * t, 2.0).a
        + 0.5 * (textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, xz / 2.0 + vec2<f32>(0.53, 0.21), 1.0).b - 0.5);
    let c = max(p.contact + (wobble - 0.5) * 0.45 * reach, 0.0);
    // Higher waves surge harder. A still lake still laps a little.
    let wave = clamp(swell.wave_m / 0.6, 0.35, 1.6);
    let age = swell.age;
    let linger = max(water_params.shore_a.w, 0.2);
    // The surge, just after a crest meets the object.
    let surge = exp(-age / (0.2 * swell.period));
    let rim_m = 0.3 + 0.5 * reach * (0.35 + 0.65 * surge) * min(wave, 1.0);
    out.rim = exp(-c / rim_m) * (0.6 + 0.4 * surge);
    // The ring runs out at about 1.3 m/s, widening as it goes.
    let r = 0.15 + 1.3 * age;
    let width = 0.3 + 0.22 * age;
    let off = (c - r) / width;
    let fade = exp(-age / linger) * (1.0 - smoothstep(reach * 2.0, reach * 3.0, c));
    out.ring = exp(-off * off) * fade * min(wave, 1.2);
    out.churn = (1.0 - smoothstep(0.0, reach, c)) * (0.45 + 0.25 * surge);
    out.milk = (1.0 - smoothstep(0.0, reach * 1.4, c)) * (0.55 + 0.45 * surge);
    // The ring is a low crest, and short ripples run out from the object
    // between the crests.
    let away = water_contact_away(xz);
    let ring_h = 0.07 * wave * fade;
    let d_ring = ring_h * (-2.0 * off / width) * exp(-off * off);
    let k = 6.2831853 / 1.7;
    let ripple_a = 0.025 * wave * exp(-c / reach);
    let d_ripple = -ripple_a * k * sin(k * c - 4.2 * t);
    out.slope = away * ((d_ring + d_ripple) * strength);
    return out;
}

struct SeaSurface {
    normal: vec3<f32>,
    rough: f32,
    swell: Swell,
    waves: WaveSample,
    foam: f32,
    depth: f32,
    // How milky the water is with bubbles round an object that stands in it.
    milk: f32,
    // How much of the band of light along a swell's crest lies here.
    crest: f32,
}

// The sea's surface at the pixel: its normal from the live waves, the
// swell, the wash against hulls, pylons and rocks and the original ripples, and its
// foam.
fn sea_surface(
    in: VertexOutput,
    uv: vec2<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    p: WaterPoint,
    depth: f32,
    liquid: WaterLiquid,
) -> SeaSurface {
    let xz = in.world_position.xz;
    let t = water_clock();
    let cam_dist = length(view.world_position - in.world_position.xyz);
    let swell = water_swell(xz, p, depth);
    // The wind waves calm down where the surf has broken them up.
    let waves = water_waves(xz, dp1.xz, dp2.xz, depth * mix(1.0, 0.5, swell.broken));
    let up = vec3<f32>(0.0, 1.0, 0.0);
    // The crest the eye follows: its front is drawn steeper, and a band
    // about a fifth of the period wide lies along it.
    let show = water_params.surf.z;
    let to_crest = min(swell.age, swell.period - swell.age);
    let crest_band = exp(-pow(to_crest / (0.09 * swell.period), 2.0)) * show * smoothstep(0.05, 0.4, swell.wave_m);
    var slope = waves.slope + swell.slope * (1.0 + 2.5 * show);
    // Against a hull, a pylon or a rock the water surges and laps.
    let wash = contact_wash(xz, p, swell, t);
    slope = slope + wash.slope;
    let ripples = original_ripples(uv, up, dp1, dp2, duv1, duv2) * liquid.bed.a;
    let n = safe_normalize(vec3<f32>(-slope.x, 1.0, -slope.y) - ripples, up);

    // The foam: the surf's, the whitecaps', and the contacts'.
    let surf = surf_foam(swell);
    var foam = 0.0;
    if max(surf.x, surf.y) > 0.002 || wash.rim + wash.ring + wash.churn > 0.002 || waves.squeeze > 0.3
        || (swell.broken > 0.002 && water_params.surf.x > 0.0) || crest_band > 0.02 {
        let cf = sample_cellular_foam(xz, p.travel, 1.0 / max(p.slowness, 0.15) * 0.25, t, cam_dist);
        let lace = smoothstep(0.22, 0.7, cf.x * 0.6 + cf.y * 0.5);
        let clumps = smoothstep(0.25, 0.75, cf.z + 0.15);
        let amount = water_params.shore_b.x;
        // The roller is white only on its lace, and what it leaves behind
        // is thin lace that fades.
        // The crests break in patches along the shore, about 13 m apart,
        // with clear water between them, never as one unbroken line.
        let patches = smoothstep(
            0.35,
            0.7,
            textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, xz / 13.0 + vec2<f32>(t * 0.011, 0.37), 3.0).a,
        );
        foam = max(foam, surf.y * (0.25 + 0.65 * lace * clumps) * amount * patches);
        foam = max(foam, surf.x * lace * (0.3 + 0.4 * clumps) * amount * 0.6 * (0.35 + 0.65 * patches));
        // Whitecaps where the waves are squeezed, by the wind's share.
        let wind = water_params.wind.x;
        let coverage = 3.84e-6 * pow(max(wind, 0.0), 3.41) * water_params.wind.w;
        let cap = smoothstep(0.62 - 18.0 * coverage, 0.95 - 18.0 * coverage, waves.squeeze);
        foam = max(foam, cap * lace * min(coverage * 220.0, 1.0));
        // The crest's top whitens as it nears an object, where it heaps up
        // against it, and as it steepens toward breaking on the beach.
        let near_object = 1.0 - smoothstep(2.0, 14.0, p.contact);
        let heaping = max(near_object * 0.75, smoothstep(0.6, 0.95, swell.steep) * (1.0 - swell.broken));
        let cap_amount = clamp(crest_band * heaping, 0.0, 1.0);
        let cap_level = mix(0.7, 0.15, cap_amount);
        foam = max(foam, smoothstep(cap_level - 0.06, cap_level + 0.06, cf.x * 0.6 + cf.y * 0.5) * cap_amount);
        // The surf's own foam clouds over the broken water, white with lace
        // inside them.
        // They lie where the crests have broken, and over the last 8 m of
        // water before the waterline, which the swash churns.
        let near_line = 1.0 - smoothstep(1.0, 8.0, p.edge);
        let clouds = surf_clouds(xz, p, swell, max(swell.broken, near_line * smoothstep(-1.0, 0.5, p.edge)));
        let wisps = smoothstep(0.2, 0.85, cf.x * 0.45 + cf.y * 0.45 + cf.z * 0.35);
        foam = max(foam, clouds * (0.2 + 0.75 * wisps));
        // At an object's foot the foam's amount sets how much of the lace
        // is covered, and what is covered is white: a little foam is a few
        // white threads, never a grey veil over the water.
        let strength = water_params.shore_c.x;
        let amount_here = clamp(max(wash.rim, max(wash.ring, wash.churn * (0.5 + 0.5 * clumps))) * strength, 0.0, 1.0);
        // The lace's values lie mostly between 0.1 and 0.6, so the amount
        // is spread over that range.
        let threads = clamp(cf.x * 0.6 + cf.y * 0.5, 0.0, 1.0);
        let level = mix(0.68, 0.02, amount_here);
        let covered = smoothstep(level - 0.06, level + 0.06, threads);
        foam = max(foam, covered * (0.7 + 0.3 * amount_here));
    }
    let rough = clamp(liquid.absorption.a + waves.rough + swell.broken * 0.05, 0.01, 0.6);
    return SeaSurface(n, rough, swell, waves, clamp(foam, 0.0, 1.0), depth, wash.milk * water_params.shore_c.x, crest_band);
}

// The colour of the sea's surface `surface` at the pixel, linear, and its
// foam colour. `shade` is how lit the mesh is at the pixel against the
// area's daylight: from its lightmap, so the shallows darken in a cliff's
// shadow as the sand beside them does.
fn sea_colour(in: VertexOutput, p: WaterPoint, surface: SeaSurface, liquid: WaterLiquid, shade: f32) -> WaterShade {
    var light = water_light(in.world_position.xyz);
    light.level = light.level * shade;
    light.sun = light.sun * shade;
    let view_vec = view.world_position - in.world_position.xyz;
    let cam_dist = length(view_vec);
    let v = view_vec / max(cam_dist, 1e-4);
    let n = surface.normal;
    let ndotv = max(dot(n, v), 0.0);
    // Water's Fresnel, softened as the surface roughens.
    let f0 = 0.02;
    let physical = (f0 + (1.0 - f0) * pow(1.0 - ndotv, 5.0) / (1.0 + 2.5 * surface.rough)) * liquid.deep.a;
    let fresnel = mix(physical, 1.0, liquid.look.x);
    // A ray that a tilted wave reflects downward would meet the next wave,
    // which shows the sky near the horizon, never the cube map's dark floor.
    let bounced = reflect(-v, n);
    let mirrored = normalize(vec3<f32>(bounced.x, max(bounced.y, 0.03), bounced.z));
    // The cube map read nearly as sharp as the original reads it, so the
    // waves catch its light and dark.
    let sky = water_sky(mirrored, surface.rough * 1.5, liquid) * max(light.level, 0.05);

    var caustic = 0.0;
    if surface.depth < 3.0 && cam_dist < 60.0 {
        // Soft and faint, fading out in the thinnest water and past 3 m.
        caustic = water_caustics(in.world_position.xz + surface.waves.slope * 0.4, water_clock())
            * liquid.crest.a * smoothstep(0.05, 0.4, surface.depth) * (1.0 - smoothstep(1.0, 3.0, surface.depth))
            * (1.0 - surface.foam);
    }
    let bed = water_bed(p, liquid);
    var rising = water_rising(surface.depth, liquid, bed, water_body_at(p, surface.depth, liquid), light.level, caustic);
    // A ripple that faces the eye shows more of the water's own light, and
    // one that faces away less, so a dull lake's ripples show even where it
    // reflects little.
    if liquid.surface.x > 0.0 {
        rising = rising * clamp(1.0 + liquid.surface.x * (dot(n, v) - v.y), 0.6, 1.5);
    }
    // Round an object that stands in the water, the bubbles the surge mixes
    // in scatter light back, so the water there is lighter, in its crests'
    // colour.
    rising = rising + liquid.crest.rgb * (light.level * 0.45 * clamp(surface.milk, 0.0, 1.0));
    // The band of light along a crest the eye follows: the crest is thinner
    // water lifted toward the light, so it is lighter, in its crests' colour.
    rising = rising + liquid.crest.rgb * (light.level * 0.55 * surface.crest);
    // Light through the crests when the sun is behind them.
    let behind = pow(clamp(dot(v, safe_normalize(-light.sun_dir + n * 0.4, n)), 0.0, 1.0), 3.0);
    let crest_up = smoothstep(0.1, 0.6, surface.swell.height / max(surface.swell.wave_m, 0.05) + 0.5)
        * smoothstep(0.05, 0.6, surface.swell.wave_m);
    rising = rising + liquid.crest.rgb * (liquid.foam.a * crest_up * (0.25 + 0.75 * behind) * light.level);

    let glitter = ggx_spec(n, v, light.sun_dir, max(surface.rough, 0.02), vec3<f32>(f0)) * light.sun * 3.0 * liquid.look.y;
    let foam_lit = liquid.foam.rgb * (light.level * 0.55 + light.sun * (0.45 * max(dot(n, light.sun_dir), 0.0)) + sky * 0.25);
    let surf = mix(rising * (1.0 - fresnel) + sky * fresnel, foam_lit, surface.foam)
        + min(glitter, vec3<f32>(8.0)) * (1.0 - surface.foam);
    return WaterShade(surf, 1.0, surface.foam, foam_lit);
}

// The opaque sea of an area with water files.
fn water_sea(
    in: VertexOutput,
    uv: vec2<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    linear_output: bool,
    lighting: vec3<f32>,
    lightmapped: bool,
) -> WaterShade {
    // The mesh's own light, encoded, against daylight.
    let shade = select(1.0, clamp(dot(decode_22(max(lighting, vec3<f32>(0.0))), LUMA) / 0.6, 0.15, 1.4), lightmapped);
    let p = water_point(in.world_position.xz);
    let body = water_body(p.body);
    let liquid = water_liquid_of(body);
    let depth = max(p.depth, 0.0);
    let surface = sea_surface(in, uv, dp1, dp2, duv1, duv2, p, depth, liquid);
    water_sea_normal = surface.normal;
    var drawn = sea_colour(in, p, surface, liquid, shade);
    if !linear_output {
        drawn.rgb = encode_22(clamp(drawn.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    return drawn;
}
