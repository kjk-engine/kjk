// Ground that the water system's field holds wet (`kjk_game::water_field`),
// such as the rock and earth round a fall's foot and beside its sheet, which
// the falls' spray keeps soaked (`game_water::fall::Falls::wet_zones`). Wet
// rock and earth are darker and smoother than dry, as the rain's wet ground
// is, by the water map's `[wet]` numbers and an area's over them. In an area
// without water files the field holds no wetness.

import kjk::tone::{decode_22};
import kjk::odyssey_bindings::{water_foam_texture, water_spectrum_sampler};
import kjk::odyssey_water_field::{water_foam_amount, water_body, water_clock, water_liquid_of, water_params, water_point};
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
    // Pools (3) and coloured liquids (4) are left untouched.
    if body.info.z > 2.5 {
        return vec2<f32>(0.0);
    }
    let t = water_clock();
    let side = normalize(vec2<f32>(-normal.z, normal.x) + vec2<f32>(1e-4, 0.0));
    let along = dot(world.xz, side);
    let ragged = textureSampleLevel(water_foam_texture, water_spectrum_sampler, vec2<f32>(along / 1.7, 0.31), 1.0).b;

    // Flowing river waterline on rocks, bridge piers, islands, banks, and roots:
    // reuses the shore system's ragged foam collar adapted to the local current.
    if abs(body.info.z - 2.0) < 0.5 {
        if p.wet > 0.001 || (p.contact > 1.2 && p.edge < -0.5) {
            return vec2<f32>(0.0);
        }
        let above = world.y - p.wet_base;
        if above < -0.35 || above > 0.80 {
            return vec2<f32>(0.0);
        }
        let liq = water_liquid_of(body);
        var flow = p.flow;
        if dot(flow, flow) < 1e-6 && dot(body.flow.xy, body.flow.xy) > 1e-4 {
            let base = select(0.45, body.flow.z, body.flow.z > 0.001);
            flow = normalize(body.flow.xy) * base;
        }
        if liq.waves_cfg.z > 0.001 && dot(flow, flow) > 1e-6 {
            let ref_mps = select(0.55, body.flow.z, body.flow.z > 0.05);
            flow = flow * (liq.waves_cfg.z / ref_mps);
        }
        let speed = min(length(flow), 4.8);
        let energy = smoothstep(0.22, 1.45, speed) * liq.surface.z;
        if energy <= 0.01 {
            return vec2<f32>(0.0);
        }
        let fwd = flow / max(speed, 1e-4);
        let n_xz = normalize(normal.xz + vec2<f32>(1e-4, 0.0));
        let up_face = clamp(dot(-fwd, n_xz), 0.0, 1.0);
        // One pace for the whole river: with the speed of each place, the
        // pattern would shear more with every minute.
        let pace = select(select(0.55, body.flow.z, body.flow.z > 0.05), liq.waves_cfg.z, liq.waves_cfg.z > 0.001);
        let pulse = 0.72 + 0.28 * sin(t * (2.6 + pace * 1.4) + along * 1.5);
        let line = (0.04 + (0.07 + 0.16 * up_face) * energy * pulse) * strength * (0.7 + 0.6 * ragged);
        let reach = (0.14 + 0.20 * energy) * strength;
        let soaked = 1.0 - smoothstep(line - 0.03, line + 0.06, above);
        let drains = 1.0 - smoothstep(0.0, reach + 0.16, above - line);
        let wet = max(soaked, drains * 0.75) * (1.0 - smoothstep(0.2, 0.35, -above));
        let lace = textureSampleLevel(
            water_foam_texture,
            water_spectrum_sampler,
            vec2<f32>((along - pace * 0.55 * t) / 1.15, (above - 0.25 * t) / 0.95),
            0.0,
        );
        let threads = clamp(lace.r * 0.6 + lace.g * 0.5, 0.0, 1.0);
        let band_m = 0.05 + 0.10 * energy * (0.25 + 0.75 * up_face);
        let at_top = 1.0 - smoothstep(0.0, band_m, abs(above - line));
        let sheet = soaked * (1.0 - smoothstep(-0.22, 0.0, above - line)) * 0.45;
        let face_w = 0.12 + 0.88 * up_face;
        let amount = water_foam_amount(max(at_top, sheet) * face_w * energy * strength);
        let level = mix(0.68, 0.02, amount);
        let foam = smoothstep(level - 0.06, level + 0.06, threads) * smoothstep(0.0, 0.15, amount) * (1.0 - smoothstep(0.0, 0.18, -above));
        return vec2<f32>(wet, foam);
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
    let wave = clamp(swell.wave_m / 0.6, 0.35, 1.0);
    let surge = exp(-swell.age / (0.2 * swell.period));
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

// Wetness on banks, rocks, and pillars right beside a coloured liquid
// (`Role::Liquid`, role number 4). Leaves seas, shores, rivers, and pools
// completely unchanged.
fn water_liquid_bank_wet(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    if water_params.info.x < 0.5 {
        return 0.0;
    }
    let p = water_point(world.xz);
    let body = water_body(p.body);
    if body.info.z < 3.5 {
        return 0.0;
    }
    let above = world.y - body.info.x;
    if above < -0.5 || above > 1.25 || p.edge < -2.2 {
        return 0.0;
    }
    let t = water_clock();
    let horiz = 1.0 - smoothstep(0.0, 1.75, max(-p.edge, 0.0));
    // Slow organic shoreline lap + irregular wet-mud creep up the bank.
    let ragged = textureSampleLevel(water_foam_texture, water_spectrum_sampler, world.xz * 0.38, 0.5).r;
    let fine = textureSampleLevel(water_foam_texture, water_spectrum_sampler, world.xz * 1.25 + vec2<f32>(0.21, 0.67), 0.5).g;
    let slow_lap = 0.08 * sin(t * 0.85 + world.x * 0.65 - world.z * 0.55);
    let reach_h = 0.36 + 0.50 * ragged + 0.18 * fine + slow_lap;
    let vert = (1.0 - smoothstep(-0.04, reach_h, above)) * smoothstep(-0.5, -0.06, above);
    let slope_w = 0.72 + 0.28 * (1.0 - abs(normal.y));
    return clamp(horiz * vert * slope_w, 0.0, 0.95);
}

// Wetness on banks, mossy boulders, islands, and bridge piers right beside a
// flowing river (`Role::River`, role number 2). Uses the local sloping river
// height stored in `p.wet_base` so steep streams and winding rivers wet their
// banks accurately at every elevation. Leaves seas, shores, pools, falls, and
// coloured liquids untouched.
fn water_river_bank_wet(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    if water_params.info.x < 0.5 {
        return 0.0;
    }
    let p = water_point(world.xz);
    let body = water_body(p.body);
    if abs(body.info.z - 2.0) > 0.5 {
        return 0.0;
    }
    // Where a fall's spray zone already owns `p.wet_base`, `water_wetness`
    // handles the soaking.
    if p.wet > 0.001 || p.edge < -1.8 {
        return 0.0;
    }
    let above = world.y - p.wet_base;
    if above < -0.55 || above > 0.78 {
        return 0.0;
    }
    let t = water_clock();
    let horiz = 1.0 - smoothstep(0.0, 1.45, max(-p.edge, 0.0));
    let ragged = textureSampleLevel(water_foam_texture, water_spectrum_sampler, world.xz * 0.42, 0.5).r;
    let fine = textureSampleLevel(water_foam_texture, water_spectrum_sampler, world.xz * 1.45 + vec2<f32>(0.19, 0.61), 0.5).g;
    let speed = length(p.flow);
    let splash_boost = clamp(speed * 0.07, 0.0, 0.16);
    let lap = 0.025 * sin(t * 1.35 + world.x * 0.9 - world.z * 0.75);
    let reach_h = 0.20 + splash_boost + 0.28 * ragged + 0.10 * fine + lap;
    let vert = (1.0 - smoothstep(-0.04, reach_h, above)) * smoothstep(-0.55, -0.05, above);
    let slope_w = 0.65 + 0.35 * (1.0 - abs(normal.y));
    return clamp(horiz * vert * slope_w, 0.0, 0.88);
}

// Radiated bounce light cast onto surrounding walls, rocks, statues, and banks
// by a glowing coloured liquid (`Role::Liquid` with `light_strength > 0`).
// Returns linear HDR colour to add to the surface. Leaves seas, shores, rivers,
// and pools unchanged.
fn water_liquid_glow(world: vec3<f32>, normal: vec3<f32>, base_srgb: vec3<f32>) -> vec3<f32> {
    if water_params.info.x < 0.5 {
        return vec3<f32>(0.0);
    }
    let p = water_point(world.xz);
    let body = water_body(p.body);
    if body.info.z < 3.5 {
        return vec3<f32>(0.0);
    }
    let liquid = water_liquid_of(body);
    let strength = liquid.glow_light.y;
    if strength <= 0.001 {
        return vec3<f32>(0.0);
    }
    let reach = max(liquid.glow_light.z, 0.5);
    let above = world.y - body.info.x;
    if above < -1.0 || above > reach {
        return vec3<f32>(0.0);
    }
    let horiz = max(-p.edge, 0.0);
    let dist = length(vec2<f32>(horiz, max(above, 0.0)));
    if dist >= reach {
        return vec3<f32>(0.0);
    }
    let smooth_cut = smoothstep(reach, 0.0, dist);
    let falloff = smooth_cut * smooth_cut / (1.0 + 0.22 * dist * dist);
    // Surfaces facing down or sideways toward the liquid catch the strongest
    // underglow; upward-facing ledges still catch soft grazing spill.
    let facing = 0.28 + 0.72 * clamp(0.55 - 0.55 * normal.y, 0.0, 1.0);
    let t = water_clock();
    let drift = body.flow.xy * (0.28 * t);
    let c1 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, world.xz * 0.28 - drift, 1.0).g;
    let c2 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, world.xz * 0.45 + vec2<f32>(0.11, -0.09) * t, 1.0).r;
    let shimmer = mix(1.0, 0.76 + 0.48 * clamp(c1 * 0.6 + c2 * 0.4, 0.0, 1.0), 0.35 + 0.55 * liquid.glow_light.x);
    let albedo = max(decode_22(base_srgb), vec3<f32>(0.08));
    let below_fade = smoothstep(-0.8, 0.0, above);
    return liquid.glow.rgb * albedo * (strength * falloff * facing * shimmer * below_fade);
}
