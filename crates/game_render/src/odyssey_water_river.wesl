// Flowing rivers and streams (`RIVER_SURFACE`), plus the shared current state
// (`river_set_at`, `river_taps`, `river_now`, `river_ripples`) used by falls
// and legacy water paths.
//
// Everything `water_river` draws is driven by the area's baked water field
// (`WaterPoint::flow`, `depth`, `edge`, `contact`, `wet_base`) and each body's
// `WaterLiquid` recipe (`water/materials.toml`). It never names an area or a
// texture: fast rocky mountain streams, gentle meadow rivers, dark jungle
// streams, and slow urban channels all run through the exact same code path.

import bevy_pbr::render::forward_io::VertexOutput;
import kjk::odyssey_water_field::{WaterBody, WaterLiquid, WaterPoint, water_body, water_liquid_of, water_point};

@if(RIVER_SURFACE) import bevy_pbr::render::mesh_view_bindings::view;
@if(RIVER_SURFACE && DEPTH_PREPASS && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(RIVER_SURFACE && VIEW_TRANSMISSION_TEXTURE) import bevy_pbr::render::mesh_view_bindings::{
    view_transmission_texture, view_transmission_sampler
};
@if(RIVER_SURFACE) import kjk::tone::{decode_22, encode_22};
@if(RIVER_SURFACE) import kjk::odyssey_bindings::{
    ENVMAP, HAS_LIGHTMAP, LUMA, envmap_sampler, envmap_texture, lights, params, probe_list,
    water_foam_texture, water_spectrum_sampler, water_spectrum_texture
};
@if(RIVER_SURFACE) import kjk::odyssey_brdf::ggx_spec;
@if(RIVER_SURFACE) import kjk::odyssey_fight_lights::fight_highlights_pbr;
@if(RIVER_SURFACE && FITTED_LIGHTS) import kjk::odyssey_fitted_lights::fitted_lights;
@if(RIVER_SURFACE) import kjk::odyssey_helpers::{safe_normalize, view_distance};
@if(RIVER_SURFACE) import kjk::odyssey_light_list::mesh_room;
@if(RIVER_SURFACE) import kjk::odyssey_shadows::no_casters;
@if(RIVER_SURFACE) import kjk::odyssey_water_field::{
    carried_spectrum, contact_foam_cover, contact_wash_current, water_clock, water_field_on, water_params
};
@if(RIVER_SURFACE && DEPTH_PREPASS && VIEW_TRANSMISSION_TEXTURE && !MULTISAMPLED) import kjk::odyssey_water_reflect::{
    water_mirror, water_mirror_on
};

const RIVER_CYCLE_S: f32 = 2.4;
const RIVER_TAU: f32 = 6.2831853;
// The depth in metres above which foam begins, and where it is complete.
const RIVER_FOAM_DEPTH: vec2<f32> = vec2<f32>(0.05, 0.14);

// The current at the pixel drawn now, in metres a second along X and Z.
var<private> river_current: vec2<f32>;

// How strongly the original texture's ripples show on the river drawn now
// (`Liquid::current_ripples`).
var<private> river_ripples_share: f32;

// Resolves the local baked river velocity in m/s, applying any liquid
// `flow_mps` speed override while preserving the baked flow's bends, narrows
// acceleration, and bank drag.
fn river_resolved_flow(at: WaterPoint, body: WaterBody, liquid: WaterLiquid) -> vec2<f32> {
    var flow = at.flow;
    if dot(flow, flow) < 1e-6 {
        let dir = body.flow.xy;
        if dot(dir, dir) > 1e-4 {
            let base = select(0.45, body.flow.z, body.flow.z > 0.001);
            flow = normalize(dir) * base;
        }
    }
    let override_mps = liquid.waves_cfg.z;
    if override_mps > 0.001 && dot(flow, flow) > 1e-6 {
        let ref_mps = select(0.55, body.flow.z, body.flow.z > 0.05);
        flow = flow * (override_mps / ref_mps);
    }
    let spd = length(flow);
    if spd > 4.8 {
        flow = flow * (4.8 / spd);
    }
    return flow;
}

// Sets the current at `in`'s pixel from the body of water under it, with the
// screen's rates of change of its place (`dp1`, `dp2`) and of its texture's
// UV (`duv1`, `duv2`).
fn river_set_at(in: VertexOutput, dp1: vec3<f32>, dp2: vec3<f32>, duv1: vec2<f32>, duv2: vec2<f32>) {
    river_current = vec2<f32>(0.0);
    river_ripples_share = 0.0;
    let at = water_point(in.world_position.xz);
    let body = water_body(at.body);
    let liquid = water_liquid_of(body);
    if abs(body.info.z - 2.0) < 0.5 {
        let flow = river_resolved_flow(at, body, liquid);
        if dot(flow, flow) > 1e-6 {
            river_current = flow;
            river_ripples_share = liquid.current.w;
            return;
        }
    }
    if abs(body.info.x - in.world_position.y) > 0.5 {
        return;
    }
    let current = liquid.current;
    if current.x <= 0.0 {
        return;
    }
    let raw = in.world_normal;
    let normal = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw), dot(raw, raw) > 1e-8);
    // The ways in which U and V grow on the surface.
    let dp2perp = cross(normal, dp2);
    let dp1perp = cross(dp1, normal);
    let grow_u = (dp2perp * duv1.x + dp1perp * duv2.x).xz;
    let grow_v = (dp2perp * duv1.y + dp1perp * duv2.y).xz;
    let way = grow_u / max(length(grow_u), 1e-6) * current.y + grow_v / max(length(grow_v), 1e-6) * current.z;
    if dot(way, way) < 1e-6 {
        return;
    }
    river_current = normalize(way) * current.x;
    river_ripples_share = current.w;
}

// Where the current has carried the two copies of a pattern from, at the
// clock's `t` seconds (`a` and `b`, metres to take from the place read),
// and how much each counts (`weights`).
struct RiverTaps {
    a: vec2<f32>,
    b: vec2<f32>,
    weights: vec2<f32>,
}

fn river_taps(t: f32) -> RiverTaps {
    if dot(river_current, river_current) < 1e-8 {
        return RiverTaps(vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(1.0, 0.0));
    }
    let cycle_a = t / RIVER_CYCLE_S;
    let cycle_b = cycle_a + 0.5;
    let ride_a = fract(cycle_a);
    let ride_b = fract(cycle_b);
    // Each new ride starts the pattern somewhere else, so it does not pulse.
    let jump_a = vec2<f32>(17.31, 7.13) * fract(floor(cycle_a) * 0.618);
    let jump_b = vec2<f32>(11.71, 23.9) * fract(floor(cycle_b) * 0.618);
    let w = 1.0 - abs(2.0 * ride_a - 1.0);
    return RiverTaps(
        river_current * (ride_a * RIVER_CYCLE_S) + jump_a,
        river_current * (ride_b * RIVER_CYCLE_S) + jump_b,
        vec2<f32>(w, 1.0 - w),
    );
}

// The current at the pixel drawn now (metres a second along X and Z).
fn river_now() -> vec2<f32> {
    return river_current;
}

// `colour` (linear) with the original's ripples over it, as dark and light
// flecks that scroll with the original's own scroll.
fn river_ripples(colour: vec3<f32>, texel: vec3<f32>, mean: vec3<f32>) -> vec3<f32> {
    if river_ripples_share <= 0.0 || dot(river_current, river_current) < 1e-8 {
        return colour;
    }
    let rise = (texel.r - mean.r) / max(mean.r, 0.05);
    let fleck = smoothstep(0.03, 0.16, -rise);
    let crest = smoothstep(0.04, 0.2, rise);
    return colour * (1.0 - river_ripples_share * 0.7 * fleck) * (1.0 + river_ripples_share * 0.3 * crest);
}

@if(RIVER_SURFACE) {

struct RiverShade {
    rgb: vec3<f32>,
    alpha: f32,
    foam: f32,
    foam_col: vec3<f32>,
}

struct RiverLight {
    sun_dir: vec3<f32>,
    sun: vec3<f32>,
    level: f32,
}

fn river_light(world: vec3<f32>) -> RiverLight {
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
    return RiverLight(dir, col, level);
}

fn river_sky(dir: vec3<f32>, lod: f32, liquid: WaterLiquid) -> vec3<f32> {
    if liquid.look.w > 0.5 {
        let up = pow(clamp(dir.y, 0.0, 1.0), 0.6);
        var shade = 1.0;
        if (params.flags & ENVMAP) != 0u && liquid.sky.a > 1e-4 {
            let lookup = vec3<f32>(dir.x, -dir.z, dir.y);
            let cube = decode_22(textureSampleLevel(envmap_texture, envmap_sampler, lookup, lod).rgb);
            shade = clamp(dot(cube, LUMA) / liquid.sky.a, 0.45, 2.2);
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

fn riv_hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn riv_hash22(p: vec2<f32>) -> vec2<f32> {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}

fn riv_vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = riv_hash21(i);
    let b = riv_hash21(i + vec2<f32>(1.0, 0.0));
    let c = riv_hash21(i + vec2<f32>(0.0, 1.0));
    let d = riv_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Wrap world XZ into a large repeating domain so high-coordinate modules
// retain full f32 precision.
fn riv_wrap_xz(xz: vec2<f32>) -> vec2<f32> {
    return xz - floor(xz / 512.0) * 512.0;
}

// Two-phase flow-advected coordinate pair with spatial phase jitter, centered
// displacement (minimising curve shear around boulders), and C1 cosine weights.
struct RiverAdvect {
    q0: vec2<f32>,
    q1: vec2<f32>,
    w0: f32,
    w1: f32,
    keep: f32,
    p0: f32,
    p1: f32,
}

fn river_advect(wxz: vec2<f32>, flow: vec2<f32>, cycle_s: f32, t: f32) -> RiverAdvect {
    // Low-frequency smooth spatial jitter so phase swaps never pulse in unison.
    let jit = riv_vnoise(wxz * 0.14) * 0.42;
    let c0 = t / cycle_s + jit;
    let c1 = c0 + 0.5;
    let p0 = fract(c0);
    let p1 = fract(c1);
    let g0 = floor(c0);
    let g1 = floor(c1);
    let seed0 = vec2<f32>(19.37, 11.73) * fract(g0 * 0.6180339);
    let seed1 = vec2<f32>(13.91, 27.43) * fract(g1 * 0.6180339) + vec2<f32>(5.7, 9.3);
    // Centered displacement (-0.5..+0.5) halves curl/bend distortion around rocks.
    let q0 = wxz - flow * ((p0 - 0.5) * cycle_s) + seed0;
    let q1 = wxz - flow * ((p1 - 0.5) * cycle_s) + seed1;
    // C1-smooth raised-cosine blend: weight is strictly 0 at wrap endpoints (0 and 1).
    let w0 = 0.5 - 0.5 * cos(RIVER_TAU * p0);
    let w1 = 1.0 - w0;
    let keep = 1.0 / max(sqrt(w0 * w0 + w1 * w1), 0.7071);
    return RiverAdvect(q0, q1, w0, w1, keep, p0, p1);
}

// Samples one rotated Phillips spectrum cascade with flow-aligned streamline
// elongation (two-tap offset along `fwd`, safe at arbitrary world coordinates).
fn riv_spec_tap(
    q: vec2<f32>,
    tile_m: f32,
    cs: vec2<f32>,
    fwd: vec2<f32>,
    stretch_m: f32,
    lod: f32,
) -> vec4<f32> {
    let ca = cs.x;
    let sa = cs.y;
    let qa = q - fwd * stretch_m;
    let qb = q + fwd * stretch_m;
    let uva = vec2<f32>(qa.x * ca - qa.y * sa, qa.x * sa + qa.y * ca) / tile_m;
    let uvb = vec2<f32>(qb.x * ca - qb.y * sa, qb.x * sa + qb.y * ca) / tile_m;
    let sa_t = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, uva, lod);
    let sb_t = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, uvb, lod);
    let s = mix(sa_t, sb_t, 0.5);
    let loc = s.rg * 2.0 - vec2<f32>(1.0);
    let ws = vec2<f32>(loc.x * ca + loc.y * sa, -loc.x * sa + loc.y * ca);
    return vec4<f32>(ws, s.b, s.a);
}

struct RiverWave {
    slope: vec2<f32>,
    height: f32,
    crest: f32,
}

fn river_waves_phase(
    q: vec2<f32>,
    fwd: vec2<f32>,
    side: vec2<f32>,
    speed: f32,
    wl: f32,
    cam_dist: f32,
    close_detail: f32,
    t: f32,
) -> RiverWave {
    let speed_t = smoothstep(0.10, 1.50, speed);
    let stretch_s = mix(0.0, 0.16, speed_t) * wl;

    // Gentle internal dispersion drift so ripples organically evolve and
    // overtake one another while 100% of the visible flow rides downstream.
    let disp_s = (0.08 + 0.14 * speed) * t;
    let q1 = q + (fwd * 0.10 + side * 0.08) * disp_s;
    let q2 = q + (-fwd * 0.12 + side * 0.15) * disp_s;
    let q3 = q + (fwd * 0.16 - side * 0.14) * disp_s;

    let t1 = 4.9 * wl;
    let t2 = 2.05 * wl;
    let t3 = 0.78 * wl;

    let lod1 = clamp(log2(max(cam_dist / (t1 * 1.5), 1.0)), 0.0, 5.0);
    let lod2 = clamp(log2(max(cam_dist / (t2 * 1.4), 1.0)), 0.0, 5.5);
    let c1 = riv_spec_tap(q1, t1, vec2<f32>(0.9659, 0.2588), fwd, stretch_s * 1.25, lod1);
    let c2 = riv_spec_tap(q2, t2, vec2<f32>(-0.3420, 0.9397), fwd, stretch_s * 0.75, lod2);

    var c3 = vec4<f32>(0.0, 0.0, 0.5, 0.25);
    let fine_fade = 1.0 - smoothstep(14.0, 85.0, cam_dist);
    if fine_fade > 0.002 {
        let lod3 = clamp(log2(max(cam_dist / (t3 * 1.4), 1.0)), 0.0, 6.0);
        c3 = riv_spec_tap(q3, t3, vec2<f32>(-0.7880, -0.6157), fwd, stretch_s * 0.30, lod3);
    }

    // Extra crisp close-up capillary wavelets (< 16 m) so pier and boulder
    // close-ups look tactile without sparkling into single-pixel noise.
    var cap_slope = vec2<f32>(0.0);
    if close_detail > 0.005 {
        let lod4 = clamp(log2(max(cam_dist / 1.1, 1.0)), 0.0, 4.5);
        let c4 = riv_spec_tap(q * 1.03 + vec2<f32>(3.7, 8.1), 0.34 * wl, vec2<f32>(0.5446, -0.8387), fwd, stretch_s * 0.10, lod4);
        cap_slope = c4.xy * (0.14 * close_detail);
    }

    var slope = c1.xy * 0.32 + c2.xy * 0.38 + c3.xy * (0.30 * fine_fade) + cap_slope;

    // Anisotropic shaping: flowing channels show elongated along-stream
    // threads and crisp cross-stream ripple ridges.
    let s_along = dot(slope, fwd);
    let s_across = dot(slope, side);
    slope = fwd * (s_along * mix(1.0, 0.84, speed_t)) + side * (s_across * mix(1.0, 1.22, speed_t));

    let h = clamp(c1.z * 0.45 + c2.z * 0.37 + c3.z * 0.18, 0.0, 1.0);
    let cr = clamp(c1.w * 0.40 + c2.w * 0.42 + c3.w * 0.18, 0.0, 1.0);
    return RiverWave(slope, h, cr);
}

// Samples crisp multi-scale cellular foam advected along the two-phase flow
// field, elongated lightly along local streamlines.
fn river_foam_sample(
    adv: RiverAdvect,
    fwd: vec2<f32>,
    speed: f32,
    cam_dist: f32,
) -> vec3<f32> {
    let lod1 = clamp(log2(max(cam_dist / 9.0, 1.0)), 0.0, 4.0);
    let lod2 = clamp(log2(max(cam_dist / 4.5, 1.0)), 0.0, 4.5);
    let stretch = mix(0.0, 0.12, smoothstep(0.25, 1.8, speed));
    let rot = mat2x2<f32>(0.78, -0.62, 0.62, 0.78);

    let a1 = 0.5 * (
        textureSampleLevel(water_foam_texture, water_spectrum_sampler, (adv.q0 - fwd * stretch) / 1.45, lod1)
        + textureSampleLevel(water_foam_texture, water_spectrum_sampler, (adv.q0 + fwd * stretch) / 1.45, lod1)
    );
    let a2 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, (rot * adv.q0) / 0.62, lod2);
    let fa = vec3<f32>(
        clamp(a1.r * 0.48 + a2.r * 0.52, 0.0, 1.0),
        clamp(a1.g * 0.50 + a2.g * 0.50, 0.0, 1.0),
        clamp(a1.b * 0.55 + a2.a * 0.45, 0.0, 1.0),
    );

    let b1 = 0.5 * (
        textureSampleLevel(water_foam_texture, water_spectrum_sampler, (adv.q1 - fwd * stretch) / 1.45, lod1)
        + textureSampleLevel(water_foam_texture, water_spectrum_sampler, (adv.q1 + fwd * stretch) / 1.45, lod1)
    );
    let b2 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, (rot * adv.q1) / 0.62, lod2);
    let fb = vec3<f32>(
        clamp(b1.r * 0.48 + b2.r * 0.52, 0.0, 1.0),
        clamp(b1.g * 0.50 + b2.g * 0.50, 0.0, 1.0),
        clamp(b1.b * 0.55 + b2.a * 0.45, 0.0, 1.0),
    );

    return fa * adv.w0 + fb * adv.w1;
}

/// `riv_vnoise` in x, and its slope along both axes in y and z.
fn riv_vnoise_slope(p: vec2<f32>) -> vec3<f32> {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let a = riv_hash21(i);
    let b = riv_hash21(i + vec2<f32>(1.0, 0.0));
    let c = riv_hash21(i + vec2<f32>(0.0, 1.0));
    let d = riv_hash21(i + vec2<f32>(1.0, 1.0));
    let k = a - b - c + d;
    return vec3<f32>(
        a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y,
        du.x * (b - a + k * u.y),
        du.y * (c - a + k * u.x),
    );
}

/// How much of the pixel a thread covers. It lies where the noise `n`, with
/// `per_m` cells a metre, crosses its middle, and reaches `half_m` metres to
/// both sides. The slope turns the noise into metres, so that no knot forms
/// where the noise is flat. A thread thinner than a pixel is drawn a pixel
/// wide and fainter.
fn river_thread(n: vec3<f32>, per_m: f32, half_m: f32, pixel_m: f32) -> f32 {
    let off_m = abs(n.x - 0.5) / (per_m * max(length(n.yz), 0.12));
    let drawn_m = max(half_m, pixel_m * 0.7);
    return (1.0 - smoothstep(0.6 * drawn_m, drawn_m, off_m)) * sqrt(half_m / drawn_m);
}

/// One ride of a stream's foam at `q`: thin threads along the current with
/// water between them, for an `amount` of 0 to 1. More foam gives more
/// threads of at most 4 cm, but never a closed sheet.
fn river_lace_at(q: vec2<f32>, fwd: vec2<f32>, amount: f32, pixel_m: f32) -> f32 {
    // The means along the current draw the pattern out along it.
    let wide = 0.25 * (
        riv_vnoise_slope((q - fwd * 0.18) * 5.0) + riv_vnoise_slope((q - fwd * 0.06) * 5.0)
        + riv_vnoise_slope((q + fwd * 0.06) * 5.0) + riv_vnoise_slope((q + fwd * 0.18) * 5.0)
    );
    let shift = vec2<f32>(3.7, 9.1);
    let fine = 0.3333 * (
        riv_vnoise_slope((q - fwd * 0.09) * 11.0 + shift) + riv_vnoise_slope(q * 11.0 + shift)
        + riv_vnoise_slope((q + fwd * 0.09) * 11.0 + shift)
    );
    let threads = river_thread(wide, 5.0, mix(0.015, 0.020, amount), pixel_m);
    let small = river_thread(fine, 11.0, mix(0.007, 0.011, amount), pixel_m);
    // The threads are broken, and smaller ones hang on them.
    let whole = smoothstep(0.62 - 0.42 * amount, 0.86 - 0.36 * amount, riv_vnoise(q * 2.6 + vec2<f32>(17.3, 5.9)));
    return max(threads, small * 0.7) * whole;
}


// Flow-advected shallow riverbed caustic filaments.
fn river_caustics(adv: RiverAdvect, t: f32) -> f32 {
    let drift = vec2<f32>(0.022, 0.015) * t;
    let rot = mat2x2<f32>(0.83, 0.55, -0.55, 0.83);

    let a1 = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, adv.q0 / 2.4 + drift, 0.5).b;
    let a2 = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, (rot * adv.q0) / 1.55 - drift * 0.8, 0.5).a;
    let ra1 = clamp(1.0 - abs(a1 * 2.0 - 1.0), 0.0, 1.0);
    let ra2 = clamp(1.0 - abs(a2 * 2.0 - 1.0), 0.0, 1.0);
    let ca = clamp(ra1 * ra1 * ra1 * ra1 * 0.72 + ra2 * ra2 * ra2 * ra2 * 0.65, 0.0, 1.25);

    let b1 = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, adv.q1 / 2.4 + drift, 0.5).b;
    let b2 = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, (rot * adv.q1) / 1.55 - drift * 0.8, 0.5).a;
    let rb1 = clamp(1.0 - abs(b1 * 2.0 - 1.0), 0.0, 1.0);
    let rb2 = clamp(1.0 - abs(b2 * 2.0 - 1.0), 0.0, 1.0);
    let cb = clamp(rb1 * rb1 * rb1 * rb1 * 0.72 + rb2 * rb2 * rb2 * rb2 * 0.65, 0.0, 1.25);

    return ca * adv.w0 + cb * adv.w1;
}

// Expanding concentric normal-only raindrop rings co-advected gently with the stream.
fn river_rain_rings(wxz: vec2<f32>, flow: vec2<f32>, strength: f32, t: f32, cam_dist: f32) -> vec2<f32> {
    if strength <= 0.002 {
        return vec2<f32>(0.0);
    }
    let fade = (1.0 - smoothstep(10.0, 32.0, cam_dist)) * strength;
    if fade <= 0.001 {
        return vec2<f32>(0.0);
    }
    var slope = vec2<f32>(0.0);
    let cell_m = 1.15;
    let p = (wxz - flow * (t * 0.45)) / cell_m;
    let cell = floor(p);
    let f = fract(p);
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let c = cell + g;
            let h = riv_hash22(c + vec2<f32>(101.7, 53.3));
            let rate = 0.68 + 0.55 * h.x;
            let cyc = t * rate + h.y * 23.0;
            let gen = floor(cyc);
            let ph = fract(cyc);
            let pos = riv_hash22(c * 2.1 + vec2<f32>(gen * 5.3, gen * 11.1)) * 0.74 + vec2<f32>(0.13);
            let dvec = f - (g + pos);
            let dist = length(dvec);
            let ring_r = 0.04 + ph * 0.46;
            let dr = dist - ring_r;
            if abs(dr) < 0.14 {
                let env = exp(-dr * dr / 0.0024) * (1.0 - ph) * smoothstep(0.0, 0.08, ph);
                let wave = sin(dr * 54.0) * env;
                slope = slope + (dvec / max(dist, 1e-4)) * wave;
            }
        }
    }
    return slope * (0.72 * fade);
}

// The sparks of the sun on water from afar, from 0 to 1, as the far land's
// rivers have them (`far_land.wesl`, `glitter`), so that a river looks the
// same on both sides of the line where the level ends. `at` is a place that the
// current has carried (`RiverAdvect`).
fn river_sparks(at: vec2<f32>, to_eye: vec3<f32>, cam_dist: f32, t: f32) -> f32 {
    let level = normalize(to_eye.xz + vec2<f32>(1e-5));
    let across = dot(at, vec2<f32>(-level.y, level.x));
    let along = dot(at, level);
    let wide = max(cam_dist * 0.0011, 0.05);
    let stretch = max(exp2(floor(log2(1.0 / clamp(to_eye.y, 0.02, 1.0)) + 0.5)), 1.0);
    let steps = log2(wide);
    let first = floor(steps);
    var light = 0.0;
    for (var n = 0; n < 2; n++) {
        let size = exp2(first + f32(n));
        let q = vec2<f32>(across / (size * 2.3), along / (size * stretch * 1.15));
        let turns = vec2<f32>(0.37, 0.61) * t;
        let one = riv_vnoise(q + turns + f32(n) * 7.0);
        let two = riv_vnoise(q * vec2<f32>(0.23, 0.31) + 5.0 - turns * 0.35);
        let share = select(steps - first, 1.0 - (steps - first), n == 0);
        light += share * smoothstep(0.56, 0.92, one * 0.62 + two * 0.46);
    }
    return light;
}

@if(VIEW_TRANSMISSION_TEXTURE) {
fn riv_frame_uv(pos: vec2<f32>) -> vec2<f32> {
    return (pos - view.main_pass_viewport.xy) / max(view.main_pass_viewport.zw, vec2<f32>(1.0));
}

fn riv_screen_at(at: vec2<f32>) -> vec4<f32> {
    let corner = view.main_pass_viewport.xy;
    let size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
    let texel = clamp(corner + at * size, corner + 0.5, corner + size - 0.5);
    let whole = max(vec2<f32>(textureDimensions(view_transmission_texture)), vec2<f32>(1.0));
    return textureSampleLevel(view_transmission_texture, view_transmission_sampler, texel / whole, 0.0);
}
}

// Dedicated river and stream shader (`RIVER_SURFACE`).
// `feet` carries waterfall foot foam (x), foot roughness (y), and expanding
// heave ring slopes (zw) computed by `odyssey_water_fall::foot_foam`.
fn water_river(
    in: VertexOutput,
    uv: vec2<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    linear_output: bool,
    lm_lighting: vec3<f32>,
    feet: vec4<f32>,
) -> RiverShade {
    let world = in.world_position.xyz;
    let xz = world.xz;
    let wxz = riv_wrap_xz(xz);
    let t = water_clock();

    let raw_has_n = dot(in.world_normal, in.world_normal) > 1e-8;
    let geom_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(in.world_normal), raw_has_n);
    let up = vec3<f32>(0.0, 1.0, 0.0);

    let p = water_point(xz);
    let body = water_body(p.body);
    let liq = water_liquid_of(body);

    let view_vec = view.world_position - world;
    let cam_dist = length(view_vec);
    let v_dir = view_vec / max(cam_dist, 1e-4);
    let close_detail = 1.0 - smoothstep(4.0, 18.0, cam_dist);

    // Local baked current vector (bends around banks, boulders, islands, piers).
    let flow = river_resolved_flow(p, body, liq);
    let speed = length(flow);
    let fwd = select(vec2<f32>(0.0, -1.0), flow / speed, speed > 1e-4);
    let side = vec2<f32>(-fwd.y, fwd.x);
    let speed_t = smoothstep(0.12, 1.60, speed);

    // Body-constant cycle period (never spatially varying!) so `t / cycle_s`
    // has zero spatial gradient and parcels never swim or shear.
    let body_ref_mps = select(
        select(0.65, body.flow.z, body.flow.z > 0.05),
        liq.waves_cfg.z,
        liq.waves_cfg.z > 0.001,
    );
    let cycle_s = clamp(2.25 / max(body_ref_mps, 0.45), 1.15, 3.8);
    let adv = river_advect(wxz, flow, cycle_s, t);

    // Real scene depth behind the river surface (with baked field depth fallback).
    let frag_dist = view_distance(in.position.z);
    var v_depth = max(p.depth, 0.25);
    var has_depth = false;
@if(DEPTH_PREPASS && !MULTISAMPLED) {
    let bg_ndc = textureLoad(depth_prepass_texture, vec2<i32>(in.position.xy), 0);
    if bg_ndc > 0.0 {
        let bg_dist = view_distance(bg_ndc);
        if bg_dist > frag_dist {
            let ray_depth = bg_dist - frag_dist;
            v_depth = ray_depth * max(v_dir.y, 0.28);
            has_depth = true;
        } else {
            v_depth = 0.0;
            has_depth = true;
        }
    }
}

    // Two-phase flow-advected river waves.
    let wl = max(liq.waves_cfg.y, 0.30);
    let w0_s = river_waves_phase(adv.q0, fwd, side, speed, wl, cam_dist, close_detail, t);
    let w1_s = river_waves_phase(adv.q1, fwd, side, speed, wl, cam_dist, close_detail, t);
    let wave_slope_raw = (w0_s.slope * adv.w0 + w1_s.slope * adv.w1) * adv.keep;
    let wave_h = clamp(w0_s.height * adv.w0 + w1_s.height * adv.w1, 0.0, 1.0);
    let wave_crest = clamp(w0_s.crest * adv.w0 + w1_s.crest * adv.w1, 0.0, 1.0);

    // Subtle steep-slope turbulence boost on genuine rapids (sloping bends).
    let mesh_slope = clamp(1.0 - abs(geom_n.y), 0.0, 0.85);
    let rapid_boost = 1.0 + mesh_slope * 1.15 + smoothstep(1.8, 3.6, speed) * 0.28;
    let dist_damp = 1.0 - 0.50 * smoothstep(26.0, 125.0, cam_dist);
    let shallow_calm = smoothstep(0.02, 0.24, max(v_depth, 0.02));
    var slope = wave_slope_raw * (liq.waves_cfg.x * rapid_boost * dist_damp * (0.48 + 0.52 * shallow_calm));

    // --- Shore-system contact wash adapted to a flowing current ---
    let wake_str = liq.surface.z * max(water_params.shore_c.x, 0.0);
    let river_foam_str = liq.surface.y;
    let bank_foam_str = liq.surface.w;
    let contact_reach = max(liq.contact_iri.x, 0.55);

    let edge_wobble = ((riv_vnoise(adv.q0 * 1.25) - 0.5) * 0.34 + (riv_vnoise(adv.q0 * 3.1) - 0.5) * 0.14) * adv.w0
        + ((riv_vnoise(adv.q1 * 1.25) - 0.5) * 0.34 + (riv_vnoise(adv.q1 * 3.1) - 0.5) * 0.14) * adv.w1;
    // The foam drifts with the mean current round it. Beside a stone the
    // current changes within a metre, and would draw the foam into rings.
    let around = 0.25 * (
        river_resolved_flow(water_point(xz + fwd * 1.3), body, liq)
        + river_resolved_flow(water_point(xz - fwd * 1.3), body, liq)
        + river_resolved_flow(water_point(xz + side * 1.3), body, liq)
        + river_resolved_flow(water_point(xz - side * 1.3), body, liq)
    );

    let wash = contact_wash_current(xz, p, flow, speed, around, body_ref_mps, contact_reach, bank_foam_str, t);
    slope = slope + wash.slope * wake_str;

    // Turbulent wake chop in the lee eddies and trailing wake behind obstacles.
    if wake_str > 0.002 && max(wash.ring, wash.churn) > 0.02 {
        let wake_ch0 = riv_vnoise(adv.q0 * 2.65 + vec2<f32>(4.1, 7.3)) - 0.5;
        let wake_ch1 = riv_vnoise(adv.q1 * 2.65 + vec2<f32>(4.1, 7.3)) - 0.5;
        let wake_chop = (wake_ch0 * adv.w0 + wake_ch1 * adv.w1) * adv.keep;
        let v_osc = sin(riv_vnoise(adv.q0 * 1.25) * 4.5 + wake_chop * 6.0);
        let wake_env = clamp(max(wash.ring, wash.churn * 0.7), 0.0, 1.0);
        slope = slope + (side * v_osc * 0.18 + fwd * wake_chop * 0.15) * (wake_env * wake_str);
    }

    // Steep rapids & shallow rocky riffle whitewater (only on genuinely
    // sloping chutes or fast shallow riffles, never flat calm stretches).
    var rapid_foam = 0.0;
    if river_foam_str > 0.002 {
        let slope_rapid = smoothstep(0.045, 0.22, mesh_slope) * smoothstep(0.45, 1.40, speed);
        let fast_chute = smoothstep(2.15, 3.60, speed);
        let shallow_riffle = (1.0 - smoothstep(0.08, 0.42, v_depth)) * smoothstep(0.03, 0.12, v_depth) * smoothstep(0.95, 2.0, speed) * 0.48;
        let crest_trigger = smoothstep(0.56, 0.88, wave_crest);
        rapid_foam = clamp(max(slope_rapid * 0.92, max(fast_chute * 0.58, shallow_riffle)) * crest_trigger * river_foam_str, 0.0, 1.0);
    }

    // Optional raindrop rings for outdoor rain-swept streams.
    // A liquid with `rain_in_world` keeps its rain field in world space.
    // Advecting its coordinates by the varying bank velocity times elapsed
    // time would shear circular impacts into ever thinner stripes.
    let fixed_rain = liq.solid_cfg.z > 0.5;
    let rain_flow = select(flow, vec2<f32>(0.0), fixed_rain);
    var drops = river_rain_rings(wxz, rain_flow, liq.glow_light.w, t, cam_dist);
    if fixed_rain && cam_dist < 18.0 && liq.glow_light.w > 0.0 {
        // Small impacts interleave the broader, older rings in the channel.
        let fine = river_rain_rings(wxz * 1.85, rain_flow, liq.glow_light.w, t * 1.28, cam_dist);
        drops += fine * (0.58 * (1.0 - smoothstep(10.0, 18.0, cam_dist)));
    }
    slope += drops;

    // Waterfall foot heave rings & boiling foam integration (`odyssey_water_fall.wesl`).
    slope = slope + vec2<f32>(feet.z, feet.w);

    // Contact foam using the shore system's crisp cellular lace coverage
    // (`contact_foam_cover`), carried and stretched downstream by the flow.
    var foam = feet.x;
    if (wash.rim + wash.ring + wash.churn) * max(wake_str, bank_foam_str) > 0.004 || rapid_foam > 0.004 {
        let cf = river_foam_sample(river_advect(wxz, around, cycle_s, t), fwd, speed, cam_dist);
        // The current carries the foam in two rides that fade in and out in
        // turns, so a patch comes and goes within one to two seconds.
        let ride = river_advect(wxz, around, cycle_s, t);
        let pixel_m = cam_dist * 0.0011 / max(v_dir.y, 0.2);
        let torn = smoothstep(0.30, 0.70, carried_spectrum(xz, around, 1.3, vec2<f32>(0.11, 0.47), 0.0, t).b);
        let trail_m = clamp(max(wash.ring * wake_str, wash.churn * max(wake_str, bank_foam_str)), 0.0, 1.0);
        let trail_a = smoothstep(0.06, 0.95, trail_m) * mix(0.30, 1.0, torn);
        let rim_a = smoothstep(0.12, 1.0, wash.rim * wake_str);
        // The water piles up on a stone's upstream side in a thin rim that is
        // always there.
        let rim_line = smoothstep(0.42, 0.95, wash.rim * wake_str) * 0.62;
        // Threads do not lie on each other, so each ride is at full strength
        // for the most of its time.
        let on0 = min(ride.w0 * 1.7, 1.0);
        let on1 = min(ride.w1 * 1.7, 1.0);
        let trail_f = max(
            river_lace_at(ride.q0, fwd, trail_a, pixel_m) * on0,
            river_lace_at(ride.q1, fwd, trail_a, pixel_m) * on1,
        );
        let rim_f = max(
            river_lace_at(ride.q0, fwd, rim_a, pixel_m) * on0,
            river_lace_at(ride.q1, fwd, rim_a, pixel_m) * on1,
        );
        // No foam lies on a bed that the water only wets. A stone's face
        // stands close behind the surface too, so there the level's own bed
        // decides for the rim.
        let seen_m = select(p.depth, v_depth * min(v_dir.y / 0.28, 1.0), has_depth);
        let deep = smoothstep(RIVER_FOAM_DEPTH.x, RIVER_FOAM_DEPTH.y, seen_m);
        let deep_rim = max(deep, smoothstep(0.18, 0.40, p.depth));
        // Foam is bubbles. A thread is a row of them with gaps, and the rim
        // is a looser heap that lets more water through.
        let grain = cf.x * 0.6 + cf.y * 0.5;
        let row = mix(0.10, 1.0, smoothstep(0.19, 0.33, grain));
        let heap = smoothstep(0.30, 0.42, grain);
        let contact_f = 0.70 * max(
            row * trail_f * smoothstep(0.0, 0.25, trail_a) * deep,
            max(row * rim_f * smoothstep(0.0, 0.25, rim_a), heap * rim_line) * deep_rim,
        );
        let rapid_f = contact_foam_cover(rapid_foam, cf.x, cf.y);
        foam = clamp(max(foam, max(contact_f, rapid_f)), 0.0, 0.96);
    }

    // Final tilted surface normal aligned to the river's own slope (`geom_n`).
    let w_normal = safe_normalize(geom_n + vec3<f32>(-slope.x, 0.0, -slope.y), geom_n);
    let ndotv = max(dot(w_normal, v_dir), 0.001);

    // Lighting and gentle shadow preservation (keeps water under bridges moody).
    let light = river_light(world);
    let env_level = max(light.level, 0.18);
    var sun_vis = 1.0;
    if (params.flags & HAS_LIGHTMAP) != 0u {
        let lm_luma = dot(decode_22(lm_lighting), LUMA);
        sun_vis = clamp(smoothstep(0.06, 0.42, lm_luma), 0.22, 1.0);
    }

    // --- Optics: riverbed refraction, shallow-to-deep absorption, caustics ---
    // Deep water carries `liq.deep`; shallow clear water reveals the riverbed
    // and a subtle hint of `liq.shallow`.
    var body_col = liq.deep.rgb;
    if liq.shallow.a > 0.0 {
        let shal_t = exp(-max(v_depth, 0.0) / liq.shallow.a);
        body_col = mix(liq.deep.rgb, liq.shallow.rgb, shal_t);
    }
    // Subtle dark-hollow tonal depth tied strictly to our 3D wave height so
    // deeper ripples show Classic's dark slate troughs without sliding layers.
    let hollow_dark = mix(0.60, 1.14, wave_h);
    body_col = body_col * hollow_dark;

    // Gentle crest subsurface scatter where sunlight backlights shallow chop.
    let sss_dir = pow(clamp(dot(v_dir, safe_normalize(-light.sun_dir + w_normal * 0.45, w_normal)), 0.0, 1.0), 3.0);
    let sss = liq.crest.rgb * (liq.foam.a * smoothstep(0.45, 0.85, wave_h) * (0.25 + 0.75 * sss_dir) * env_level * sun_vis);

    let murk = liq.optics.x;
    let trans = exp(-max(v_depth, 0.0) * liq.absorption.rgb) * (1.0 - murk);
    var water_col = body_col * env_level + sss;

@if(VIEW_TRANSMISSION_TEXTURE && DEPTH_PREPASS && !MULTISAMPLED) {
    if murk < 0.995 && has_depth {
        let base_uv = riv_frame_uv(in.position.xy);
        let refr_scale = liq.optics.y * clamp(v_depth / 0.65, 0.0, 1.0) * (1.0 - foam * 0.85);
        var refr_uv = clamp(base_uv + w_normal.xz * refr_scale, vec2<f32>(0.002), vec2<f32>(0.998));
        let vp = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
        let refr_px = vec2<i32>(view.main_pass_viewport.xy + refr_uv * vp);
        let refr_ndc = textureLoad(depth_prepass_texture, refr_px, 0);
        if refr_ndc > 0.0 && view_distance(refr_ndc) <= frag_dist + 0.01 {
            refr_uv = base_uv;
        }
        var under_lin = riv_screen_at(refr_uv).rgb;

        // Flow-advected sunlit caustics dancing on shallow stony riverbeds.
        if liq.crest.a > 0.002 && cam_dist < 48.0 {
            let caus_vis = smoothstep(0.03, 0.18, v_depth)
                * exp(-max(v_depth, 0.0) * 1.15)
                * (1.0 - smoothstep(28.0, 48.0, cam_dist))
                * sun_vis;
            if caus_vis > 0.005 {
                let caus = river_caustics(adv, t);
                let caus_tint = mix(vec3<f32>(0.88, 0.95, 0.96), light.sun, 0.45);
                under_lin = under_lin * (vec3<f32>(1.0) + caus_tint * (caus * liq.crest.a * caus_vis * 0.95));
            }
        }
        water_col = under_lin * trans + (body_col * env_level + sss) * (vec3<f32>(1.0) - trans);
    }
}

    // Ripple-facing shading contrast (`liq.surface.x`).
    if liq.surface.x > 0.0 {
        water_col = water_col * clamp(1.0 + liq.surface.x * (ndotv - v_dir.y), 0.70, 1.38);
    }
    // Aerated micro-bubbles round rocks, piers, and eddies lighten the water
    // in its crests' colour, matching the shore system's contact wash.
    water_col = water_col + liq.crest.rgb * (env_level * 0.42 * clamp(wash.milk * wake_str, 0.0, 1.0));

    // --- Reflections & dual-lobe specular ---
    let eff_rough = clamp(max(liq.absorption.a, feet.y * 0.35), 0.02, 0.85);
    let oma = 1.0 - ndotv;
    let oma2 = oma * oma;
    // Added mirror (`reflect` over 1) is for the eye close to the water. From
    // afar the water keeps the mirror that water has.
    let afar = smoothstep(30.0, 110.0, cam_dist);
    let added = mix(liq.deep.a, min(liq.deep.a, 1.0), afar);
    let fresnel_phys = (0.02 + 0.98 * (oma2 * oma2 * oma)) * added;
    let fresnel = clamp(mix(fresnel_phys, 1.0, liq.look.x), 0.0, 0.92);

    let bounced = reflect(-v_dir, w_normal);
    let mirrored = normalize(vec3<f32>(bounced.x, max(bounced.y, 0.03), bounced.z));
    // Keep reflections crisp on smooth water so dark ripples read cleanly.
    let env_lod = clamp(eff_rough * 2.6 + smoothstep(35.0, 120.0, cam_dist) * 1.1, 0.0, 4.0);
    var refl = river_sky(mirrored, env_lod, liq) * mix(0.62, 1.0, sun_vis);
    // From afar, waves hide a part of the bright sky toward the sun, as on the
    // far land's rivers (`far_land.wesl`, `water_light`).
    let sun_level = normalize(light.sun_dir.xz + vec2<f32>(1e-5));
    let beside = 1.0 - max(dot(-normalize(v_dir.xz + vec2<f32>(1e-5)), sun_level), 0.0);
    refl *= mix(1.0, mix(0.55, 0.85, smoothstep(0.15, 1.0, beside)), afar);
@if(DEPTH_PREPASS && VIEW_TRANSMISSION_TEXTURE && !MULTISAMPLED) {
    // Mirror what the screen holds along the reflected ray through the depth
    // pyramid (`odyssey_water_reflect.wesl`), keeping the cube map where the
    // ray misses or hits sky. Soften extreme wave tilt lightly so bridges and
    // banks ripple organically instead of breaking into hard confetti.
    if linear_output && water_mirror_on() {
        let refl_n = safe_normalize(mix(geom_n, w_normal, 0.68), geom_n);
        let mirror = water_mirror(world, refl_n, v_dir, cam_dist);
        refl = mix(refl, mirror.colour, mirror.weight * (1.0 - smoothstep(0.12, 0.45, eff_rough)));
    }
}

    // Dual-lobe GGX sun highlights + combat lights + room fitted lights.
    let f0 = vec3<f32>(0.02);
    let tight_spec = ggx_spec(w_normal, v_dir, light.sun_dir, max(eff_rough, 0.042), f0) * 1.12;
    let broad_spec = ggx_spec(w_normal, v_dir, light.sun_dir, clamp(eff_rough * 3.6, 0.16, 0.44), f0) * 0.38;
    var spec = (tight_spec + broad_spec) * light.sun * (liq.look.y * sun_vis * (1.0 - 0.8 * afar));
    if afar > 0.002 {
        // The whole river's sparks go one way: the uneven current beside the
        // banks would smear them.
        let gone = normalize(body.flow.xy + vec2<f32>(1e-5, 0.0)) * (0.5 * body_ref_mps * t);
        let sparks = river_sparks(wxz - gone, v_dir, cam_dist, t);
        let path = exp(-beside * 70.0) * 2.6 + exp(-beside * 11.0) * 0.38 + 0.02;
        spec += light.sun * vec3<f32>(1.0, 0.72, 0.36) * (sparks * path * mix(0.3, 1.0, fresnel) * liq.look.y * sun_vis * afar);
    }
    let room = mesh_room(in.instance_index);
    spec = spec + fight_highlights_pbr(world, w_normal, up, v_dir, max(eff_rough, 0.055), f0, room, no_casters(), in.position.xy);
@if(FITTED_LIGHTS) {
    if cam_dist < 65.0 {
        let fl = fitted_lights(world, w_normal, w_normal, up, true, room, no_casters(), 0.0, 0.0, 0.0, false, true, true, v_dir, max(eff_rough, 0.065), f0);
        spec = spec + fl.spec * 0.85;
    }
}
    spec = min(spec, vec3<f32>(4.5)) * (1.0 - foam * 0.85);

    // Lit whitewater foam tinted naturally by the area's light and sky,
    // matching the shore system's bright crisp contact foam.
    let foam_lit = liq.foam.rgb * (
        env_level * mix(0.55, 0.75, sun_vis)
        + light.sun * (0.42 * max(dot(w_normal, light.sun_dir), 0.25) * sun_vis)
        + refl * 0.20
    );

    var out_rgb = mix(water_col, refl, fresnel) + spec;
    if fixed_rain {
        let crest = max(0.0, dot(drops, v_dir.xz));
        let rim = min(0.32, 1.18 * crest + 0.48 * length(drops));
        out_rgb += liq.crest.rgb * env_level * rim;
    }
    out_rgb = mix(out_rgb, foam_lit, foam);

    // Soft organic shoreline & obstacle edge feathering (no hard polygon cuts,
    // while keeping tight contact against vertical stone walls and bridge piers).
    let fade_m = max(liq.optics.z, 0.12);
    var alpha = 1.0;
    if has_depth {
        let soft_depth = max(v_depth + edge_wobble * 0.10, 0.0);
        let depth_a = smoothstep(0.0, fade_m, soft_depth);
        let rim_a = smoothstep(0.0, fade_m * 0.35, v_depth);
        alpha = clamp(max(depth_a, foam * 0.85 * rim_a), 0.0, 1.0);
    }
    let shallow_edge = 1.0 - smoothstep(0.25, 0.65, v_depth);
    let bank_a = mix(1.0, smoothstep(-0.12, 0.24, p.edge + edge_wobble * 0.45), shallow_edge);
    alpha = alpha * max(bank_a, foam * 0.65);

    if !linear_output {
        out_rgb = encode_22(clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    return RiverShade(out_rgb, alpha, foam, foam_lit);
}
}
