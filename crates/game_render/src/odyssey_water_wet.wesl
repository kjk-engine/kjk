// Ground that the water system's field holds wet (`kjk_game::water_field`),
// such as the rock and earth round a fall's foot and beside its sheet, which
// the falls' spray keeps soaked (`game_water::fall::Falls::wet_zones`). Wet
// rock and earth are darker and smoother than dry, as the rain's wet ground
// is, by the water map's `[wet]` numbers and an area's over them. In an area
// without water files the field holds no wetness.

import kjk::odyssey_bindings::{water_foam_texture, water_spectrum_sampler};
import kjk::odyssey_water_field::{water_body, water_clock, water_params, water_point};
import kjk::odyssey_water_body::{water_swell};

// How wet the field holds the ground at `world`, from 0 to 1. The field
// holds the falls' wetness when `water_params.origins.z` is 1, even in an
// area whose field draws no water. Above the height its wetness rises
// from, it tapers to none over the wet ground's `rise_m`, when that is set.
fn water_wetness(world: vec3<f32>) -> f32 {
    if water_params.origins.z < 0.5 {
        return 0.0;
    }
    let p = water_point(world.xz);
    var wet = clamp(p.wet, 0.0, 1.0);
    let rise = water_params.wet.z;
    if rise > 0.0 {
        wet = wet * (1.0 - smoothstep(0.0, rise, world.y - p.wet_base));
    }
    return wet;
}

// The waterline on something that stands in the water, such as a hull, a
// pylon or a rock: how wet its side is (x) and how much foam lies on it
// (y), at `world` on a face of normal `normal`. Each crest of the swell
// surges up the side, leaves a ragged line of foam at the top of its climb
// and soaks the side, which then drains as the water falls back. A face
// counts when it stands in a sea or a shore strip, is steep, and lies
// over the water, as a hull that leans out over it does, or within 3 m of a
// contact the field marks.
fn water_waterline(world: vec3<f32>, normal: vec3<f32>) -> vec2<f32> {
    let strength = water_params.shore_c.x;
    if water_params.info.x < 0.5 || strength <= 0.0 || abs(normal.y) > 0.75 {
        return vec2<f32>(0.0);
    }
    let p = water_point(world.xz);
    if p.contact > 3.0 && p.edge < -0.5 {
        return vec2<f32>(0.0);
    }
    let body = water_body(p.body);
    // Only a sea's or a shore's swell surges. A pool or a river is left as
    // it was.
    if body.info.z > 1.5 {
        return vec2<f32>(0.0);
    }
    let above = world.y - body.info.x;
    if above < -0.6 || above > 3.0 {
        return vec2<f32>(0.0);
    }
    // The object's foot often stands on floor that the field takes for
    // land, where the swell is gone, so the swell is read as if the point
    // lay in at least 1 m of open water.
    var open = p;
    open.edge = max(p.edge, 2.0);
    let swell = water_swell(world.xz, open, max(p.depth, 1.0));
    let t = water_clock();
    let wave = clamp(swell.wave_m / 0.6, 0.35, 1.0);
    let surge = exp(-swell.age / (0.2 * swell.period));
    // The side's own way along, so the foam's lace lies on the face.
    let side = normalize(vec2<f32>(-normal.z, normal.x) + vec2<f32>(1e-4, 0.0));
    let along = dot(world.xz, side);
    let ragged = textureSampleLevel(water_foam_texture, water_spectrum_sampler, vec2<f32>(along / 1.7, 0.31), 1.0).b;
    // How high the water climbs now, and the most it climbed lately.
    let climb = (0.1 + (0.25 + 0.7 * surge) * wave) * strength * (0.7 + 0.6 * ragged);
    let reach = (0.24 + 0.68 * wave) * strength;
    let line = max(swell.height * 0.6, -0.3) + climb;
    // Below the climb the side is soaked. Above it, it drains over the
    // last few crests' reach.
    let soaked = 1.0 - smoothstep(line - 0.05, line + 0.08, above);
    let drains = 1.0 - smoothstep(0.0, reach + 0.25, above - line);
    let wet = max(soaked, drains * 0.75) * (1.0 - smoothstep(0.3, 0.6, -above));
    // The foam: a ragged band at the top of the climb, thicker as the
    // crest surges, and a few threads in the water's sheet below it.
    let lace = textureSampleLevel(water_foam_texture, water_spectrum_sampler, vec2<f32>(along / 2.6, (above - 0.4 * t) / 1.9), 0.0);
    let threads = clamp(lace.r * 0.6 + lace.g * 0.5, 0.0, 1.0);
    let band_m = 0.1 + 0.3 * surge * wave;
    let at_top = 1.0 - smoothstep(0.0, band_m, abs(above - line));
    let sheet = soaked * (1.0 - smoothstep(-0.5, 0.0, above - line)) * 0.55;
    let amount = clamp(max(at_top * (0.55 + 0.45 * surge), sheet) * strength, 0.0, 1.0);
    let level = mix(0.68, 0.02, amount);
    let foam = smoothstep(level - 0.06, level + 0.06, threads) * (1.0 - smoothstep(0.0, 0.25, -above));
    return vec2<f32>(wet, foam);
}

// How much of its dry colour and of its dry roughness wet ground keeps at
// wetness `wet`, from the area's wet ground numbers (`water_files::Wet`).
fn water_wet_colour(wet: f32) -> f32 {
    return mix(1.0, water_params.wet.x, wet);
}

fn water_wet_roughness(wet: f32) -> f32 {
    return mix(1.0, water_params.wet.y, wet);
}
