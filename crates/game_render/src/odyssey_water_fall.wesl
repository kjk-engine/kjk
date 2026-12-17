// The falls' sheets, and the foam and rings where they land
// (`water_falls.rs`). It is split out of the main surface shader,
// `odyssey.wesl`, which imports `fall_sheet` for a fall's layer
// (`FALL_SHEET`), and `odyssey_water.wesl`, which imports `foot_foam` for
// the water the falls land in (`FALL_FEET`).
//
// Each layer flows smoothly down its closed 3D body along a continuous
// time-of-flight coordinate with no phase resets or jumps, blurred lightly
// along its velocity so fast water stays silky at 30 fps. True 3D noise
// evolving along each parcel's flight age, combined with turbulent lateral
// domain warping and multiple disagreeing layer speeds, makes features form
// at the lip, stretch, split, merge, thin out, and break into ropes and
// droplets before plunging into the churning foot collar.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view, globals};
@if(FALL_SHEET && DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(FALL_SHEET) import kjk::odyssey_helpers::{view_distance};
@if(FALL_SHEET && VIEW_TRANSMISSION_TEXTURE) import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};
import kjk::tone::{decode_22};
import kjk::odyssey_bindings::{LUMA, base_sampler, base_texture, lights, params, water_spectrum_sampler};
import kjk::odyssey_brdf::{ggx_spec};
@if(FALL_FEET) import kjk::odyssey_water_river::{river_now};

const MAX_FALLS: u32 = 8u;

struct FallGpu {
    // xyz the middle of the top edge, w the fall's height.
    top: vec4<f32>,
    // xyz the middle of the foot, w the height it lands at.
    foot: vec4<f32>,
    // xyz the way across, w half the width.
    across: vec4<f32>,
    // xyz the way the sheet faces, out from the rock, w how far out from
    // the foot (metres) its water lands.
    out: vec4<f32>,
    // Each layer's speed down the sheet (metres a second).
    speeds: vec4<f32>,
    // What each layer's texture brightness is multiplied by for its foam.
    gains: vec4<f32>,
    // Each layer's texture lengths (V) per metre down the sheet, signed by
    // the way its scroll runs: V falls by this for each metre down.
    flow: vec4<f32>,
    // Each layer's speed at the lip (metres a second).
    lips: vec4<f32>,
}

struct FallList {
    counts: vec4<u32>,
    // x streaks, y streak width (m), z gravity's share, w torn edges.
    sheet: vec4<f32>,
    // x refraction, y core opacity, z foam gain, w gloss.
    body: vec4<f32>,
    // rgb the core's colour (linear), w the share of the texture's opacity
    // that shows as tinted water where the sheet has no foam.
    core: vec4<f32>,
    // x the foam's reach (m), y its strength, z the boil's cells (m).
    feet: vec4<f32>,
    // x the rings' speed (m/s), y wavelength (m), z reach (m), w strength.
    rings: vec4<f32>,
    // How the sheet's outer layers stand out from the core (metres): x at
    // the lip, y at the foot. z how far its lumps move it (m), w their size.
    bend: vec4<f32>,
    // x how far the crest bulges over the lip (m), y the share of the outer
    // layers' width that tears into ropes at the foot, z how much the
    // texture's light and dark are stretched about its mean, w original share.
    crest: vec4<f32>,
    // The water round the foot: x how high its domes heave (m), y their
    // reach from the landing line (m), z their size (m), w how high the
    // rings lift it (m).
    heave: vec4<f32>,
    falls: array<FallGpu, 8>,
}

@if(FALL_SHEET || FALL_FEET) @group(constants::MATERIAL_BIND_GROUP) @binding(63) var<storage, read> falls: FallList;
@if(FALL_SHEET) @group(constants::MATERIAL_BIND_GROUP) @binding(64) var fall_clumps_texture: texture_2d<f32>;
@if(FALL_SHEET) @group(constants::MATERIAL_BIND_GROUP) @binding(65) var fall_micro_texture: texture_2d<f32>;

fn fall_hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let d = q + dot(q, q.yx + 33.33);
    return fract((d.x + d.y) * d.x);
}

fn fall_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = fall_hash(i);
    let b = fall_hash(i + vec2<f32>(1.0, 0.0));
    let c = fall_hash(i + vec2<f32>(0.0, 1.0));
    let d = fall_hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fall_fbm(p: vec2<f32>) -> f32 {
    return 0.5 * fall_noise(p) + 0.3 * fall_noise(p * 2.07 + vec2<f32>(7.1, 3.3))
        + 0.2 * fall_noise(p * 4.13 + vec2<f32>(1.7, 9.2));
}

// Infinite C1-smooth 3D value noise: x runs across the fall, y rides the
// Lagrangian water parcel, and z evolves continuously with parcel age so
// features morph, split and merge with zero resets or phase swaps.
fn fall_hash3(p: vec3<f32>) -> f32 {
    let q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    let d = q + dot(q, q.yxz + 33.33);
    return fract((d.x + d.y) * d.z);
}

fn fall_noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let n000 = fall_hash3(i + vec3<f32>(0.0, 0.0, 0.0));
    let n100 = fall_hash3(i + vec3<f32>(1.0, 0.0, 0.0));
    let n010 = fall_hash3(i + vec3<f32>(0.0, 1.0, 0.0));
    let n110 = fall_hash3(i + vec3<f32>(1.0, 1.0, 0.0));
    let n001 = fall_hash3(i + vec3<f32>(0.0, 0.0, 1.0));
    let n101 = fall_hash3(i + vec3<f32>(1.0, 0.0, 1.0));
    let n011 = fall_hash3(i + vec3<f32>(0.0, 1.0, 1.0));
    let n111 = fall_hash3(i + vec3<f32>(1.0, 1.0, 1.0));
    let nx00 = mix(n000, n100, u.x);
    let nx10 = mix(n010, n110, u.x);
    let nx01 = mix(n001, n101, u.x);
    let nx11 = mix(n011, n111, u.x);
    return mix(mix(nx00, nx10, u.y), mix(nx01, nx11, u.y), u.z);
}

fn fall_fbm3(p: vec3<f32>) -> f32 {
    return 0.52 * fall_noise3(p)
        + 0.30 * fall_noise3(p * vec3<f32>(2.05, 2.03, 1.80) + vec3<f32>(7.1, 3.3, 5.7))
        + 0.18 * fall_noise3(p * vec3<f32>(4.15, 3.95, 3.30) + vec3<f32>(1.7, 9.2, 2.9));
}

// Foam as a web of bubbles: how near `p` (in cells) lies to the edge
// between two cells, 1 on an edge and 0 in a cell's middle, and a second
// value at random per cell.
fn foam_web(p: vec2<f32>) -> vec2<f32> {
    let i = floor(p);
    let f = fract(p);
    var near = 8.0;
    var next = 8.0;
    var seed = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = vec2<f32>(f32(x), f32(y));
            let o = vec2<f32>(fall_hash(i + c), fall_hash(i + c + 19.19));
            let d = length(c + o - f);
            if d < near {
                next = near;
                near = d;
                seed = fall_hash(i + c + 7.7);
            } else if d < next {
                next = d;
            }
        }
    }
    return vec2<f32>(1.0 - smoothstep(0.0, 0.24, next - near), seed);
}

@if(FALL_SHEET) {
// The middle of fall `f`'s sheet at height `y`: on the line from the middle
// of its top to the middle of its foot, carried on below the foot.
fn sheet_middle(f: FallGpu, y: f32) -> vec3<f32> {
    let share = clamp((f.top.y - y) / max(f.top.y - f.foot.y, 0.1), 0.0, 1.5);
    return mix(f.top.xyz, f.foot.xyz, share);
}

fn fall_at(p: vec3<f32>) -> u32 {
    let count = min(falls.counts.x, MAX_FALLS);
    var best = MAX_FALLS;
    var best_d = 1e9;
    for (var i = 0u; i < count; i++) {
        let f = falls.falls[min(i, MAX_FALLS - 1u)];
        let d = p - sheet_middle(f, p.y);
        let a = abs(dot(d, f.across.xyz)) - f.across.w;
        let below = f.top.y - p.y;
        if a < 5.0 && below > -4.0 && below < f.top.w + 6.0 {
            let o = abs(dot(d, f.out.xyz));
            let score = max(a, 0.0) + o;
            if score < best_d {
                best_d = score;
                best = i;
            }
        }
    }
    return best;
}

// How many layers fall `f` has.
fn layers_of(f: FallGpu) -> u32 {
    return u32(f.speeds.x > 0.0) + u32(f.speeds.y > 0.0) + u32(f.speeds.z > 0.0) + u32(f.speeds.w > 0.0);
}

// Signed arc-length distance (metres) along the body from the lip, recovered
// directly from the body mesh's arc-length V coordinate so flow stays smooth
// over the upstream tongue, the rounded crest and the flared foot collar.
fn fall_arc_s(f: FallGpu, layer: u32, p: vec3<f32>, uv_y: f32) -> f32 {
    let per_m = f.flow[layer];
    if abs(per_m) > 1e-4 {
        return -uv_y / per_m;
    }
    return f.top.y - p.y;
}

// A parcel of layer `layer`'s water at signed arc length `s` from the lip:
// x its speed (metres a second), y the seconds since it crossed the lip.
// Each layer's effective gravity scales by (v0 / v_fast)^2 so the outer
// curtain continuously overtakes the deeper inner core at every height.
fn parcel(f: FallGpu, layer: u32, s: f32) -> vec2<f32> {
    let v_fast = max(f.lips[0], 0.3);
    let v0 = max(f.lips[layer], 0.3);
    let ratio = v0 / v_fast;
    let g = 9.81 * falls.sheet.z * ratio * ratio;
    if s <= 0.0 {
        // Approaching water accelerates smoothly along the upstream tongue
        // toward the lip: v(s) = v0 / (1 + k * |s|), integral = (s - 0.5*k*s^2)/v0.
        let k = 0.28;
        let speed = v0 / (1.0 - k * s);
        let t_up = (s - 0.5 * k * s * s) / v0;
        return vec2<f32>(speed, t_up);
    }
    // Continuous C1 acceleration down the full arc (including the flared foot
    // collar) with no piecewise kink at s == height, since curved arc length
    // exceeds vertical drop height well above the pool.
    let v_drop = sqrt(v0 * v0 + 2.0 * g * s);
    let t_drop = select(s / v0, (v_drop - v0) / g, g > 1e-3);
    return vec2<f32>(v_drop, t_drop);
}

// Geometric mean speed of layer `layer` from lip to foot, used to keep the
// texture's native tiling density balanced while accelerating naturally.
fn parcel_v_ref(f: FallGpu, layer: u32) -> f32 {
    let v_fast = max(f.lips[0], 0.3);
    let v0 = max(f.lips[layer], 0.3);
    let ratio = v0 / v_fast;
    let g = 9.81 * falls.sheet.z * ratio * ratio;
    let v_foot = sqrt(v0 * v0 + 2.0 * g * max(f.top.w, 0.1));
    return sqrt(v0 * v_foot);
}

// Layer `FALL_LAYER`'s texel at `p`: one unified 3D-warped flow stream with
// 5-tap Gaussian shutter blur along velocity so texture detail always moves
// with the water body rather than sliding across it as a separate layer.
fn fall_flow_texel(p: vec3<f32>, fixed: vec2<f32>, scrolled: vec4<f32>) -> vec4<f32> {
    let index = fall_at(p);
    if index >= MAX_FALLS {
        return scrolled;
    }
    let f = falls.falls[min(index, MAX_FALLS - 1u)];
    let layer = min(u32(constants::FALL_LAYER), 3u);
    let layers = max(layers_of(f), 1u);
    if layers > 1u && layer + 1u >= layers {
        return vec4<f32>(0.0);
    }
    let per_m = f.flow[layer];
    if abs(per_m) <= 1e-4 {
        return scrolled;
    }
    let s = fall_arc_s(f, layer, p, fixed.y);
    let height = max(f.top.w, 0.1);
    let share = clamp(s / height, 0.0, 1.0);
    let flight_t = parcel(f, 0u, s).y;
    let v_ref = parcel_v_ref(f, 0u);
    let across_m = dot(p - sheet_middle(f, p.y), f.across.xyz);
    let col_shift = (fall_noise(vec2<f32>(across_m * 0.42, 0.5)) - 0.5) * 0.28;

    let age_t = max(flight_t, 0.0);
    let evolve_amp = smoothstep(0.0, 0.65, share);
    let warp_p = vec3<f32>(
        across_m * 0.50 + f32(index) * 4.3,
        (flight_t - globals.time) * v_ref * 0.18,
        age_t * 1.15,
    );
    let wx = (fall_noise3(warp_p) - 0.5) * 0.24 * evolve_amp;
    let wy = (fall_noise3(warp_p + vec3<f32>(13.7, 5.1, 2.9)) - 0.5) * 0.26 * evolve_amp;

    let v_a = per_m * v_ref * (globals.time - flight_t + col_shift) + wy;
    let dv = per_m * v_ref * 0.0060;
    let u_a = fixed.x + wx;
    return textureSampleBias(base_texture, base_sampler, vec2<f32>(u_a, v_a - dv * 2.0), view.mip_bias) * 0.12
        + textureSampleBias(base_texture, base_sampler, vec2<f32>(u_a, v_a - dv), view.mip_bias) * 0.22
        + textureSampleBias(base_texture, base_sampler, vec2<f32>(u_a, v_a), view.mip_bias) * 0.32
        + textureSampleBias(base_texture, base_sampler, vec2<f32>(u_a, v_a + dv), view.mip_bias) * 0.22
        + textureSampleBias(base_texture, base_sampler, vec2<f32>(u_a, v_a + dv * 2.0), view.mip_bias) * 0.12;
}

// How far (metres) layer `layer` of fall `f` (number `index`) stands out
// from its base mesh at `p` and arc length `s`. Uses the same primary 3D
// evolving flow coordinates as `fall_sheet`, damped smoothly to zero at the
// side edges so billows never bulge sideways onto surrounding rock.
fn fall_push_at(f: FallGpu, index: u32, layer: u32, p: vec3<f32>, s: f32) -> f32 {
    let layers = max(layers_of(f), 1u);
    if layers > 1u && layer + 1u >= layers {
        return 0.0;
    }
    let height = max(f.top.w, 0.1);
    let share = clamp(s / height, 0.0, 1.0);
    let across_m = dot(p - sheet_middle(f, p.y), f.across.xyz);
    let side = clamp(across_m / max(f.across.w, 0.1), -1.0, 1.0);
    let round = sqrt(saturate(1.0 - side * side));
    let side_in = clamp(abs(side) / 0.80, 0.0, 1.0);
    let edge_damp = pow(saturate(1.0 - side_in * side_in), 1.5);
    let v_ref = parcel_v_ref(f, 0u);
    let col_shift = (fall_noise(vec2<f32>(across_m * 0.42, 0.5)) - 0.5) * 0.28;
    let flight_t = parcel(f, 0u, s).y;
    let age_t = max(flight_t, 0.0);
    let label_a = (flight_t - globals.time - col_shift) * v_ref;
    let seed = f32(index) * 31.1;
    let stand = mix(falls.bend.x, falls.bend.y, share) * round;
    let crest = falls.crest.x * exp(-pow((max(s, 0.0) - 0.8) / 0.7, 2.0)) * round;
    let size = max(falls.bend.w, 0.2);

    // Unified 3D surging water fronts tied directly to the falling packet field.
    let u_flow = globals.time - flight_t;
    let surge = fall_fbm3(vec3<f32>(across_m / (size * 1.15) + seed, u_flow / 0.55, age_t * 0.85));
    let sub = fall_noise3(vec3<f32>(across_m / (size * 0.58) + seed + 7.1, label_a / (size * 2.0), age_t * 1.25 + 4.2));
    let collar = smoothstep(height - 0.8, height + 0.6, s);
    let amp = falls.bend.z * mix(0.28, 1.0, share) * edge_damp * mix(1.0, 1.30, collar);
    let lumps = ((surge * 0.70 + sub * 0.30) - 0.5) * 2.0 * amp;
    // Keep upstream tongue calm behind the weir crest while allowing gentle motion over the lip.
    let upstream = smoothstep(-0.35, 0.25, s);
    return (stand + crest + lumps) * upstream;
}

struct FallBend {
    at: vec3<f32>,
    normal: vec3<f32>,
}

// Where a vertex of layer `FALL_LAYER` at `p` with normal `n` and `uv_y`
// is drawn, and its geometrically accurate displaced normal.
fn fall_bend(p: vec3<f32>, n: vec3<f32>, uv_y: f32) -> FallBend {
    let index = fall_at(p);
    if index >= MAX_FALLS {
        return FallBend(p, n);
    }
    let f = falls.falls[min(index, MAX_FALLS - 1u)];
    let layer = min(u32(constants::FALL_LAYER), 3u);
    let s = fall_arc_s(f, layer, p, uv_y);
    let h = fall_push_at(f, index, layer, p, s);
    let way = select(f.out.xyz, normalize(n), dot(n, n) > 1e-6);
    var t_across = f.across.xyz - way * dot(f.across.xyz, way);
    if dot(t_across, t_across) < 1e-4 {
        t_across = cross(vec3<f32>(0.0, 1.0, 0.0), way);
    }
    t_across = normalize(t_across);
    var t_down = normalize(cross(t_across, way));
    let flow_hint = normalize(vec3<f32>(0.0, -1.0, 0.0) + f.out.xyz * 0.5);
    if dot(t_down, flow_hint) < 0.0 {
        t_down = -t_down;
    }
    let e = 0.22;
    let h_across = fall_push_at(f, index, layer, p + t_across * e, s);
    let h_down = fall_push_at(f, index, layer, p + t_down * e, s + e);
    let bent = normalize(way - (t_across * ((h_across - h) / e) + t_down * ((h_down - h) / e)));
    return FallBend(p + way * h, select(bent, -bent, dot(bent, way) < 0.0));
}

@if(VIEW_TRANSMISSION_TEXTURE) {
fn fall_frame_uv(pixel_xy: vec2<f32>) -> vec2<f32> {
    return (pixel_xy - view.main_pass_viewport.xy) / max(view.main_pass_viewport.zw, vec2<f32>(1.0));
}

fn fall_screen_at(at: vec2<f32>) -> vec3<f32> {
    let corner = view.main_pass_viewport.xy;
    let size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
    let texel = clamp(corner + at * size, corner + 0.5, corner + size - 0.5);
    let whole = max(vec2<f32>(textureDimensions(view_transmission_texture)), vec2<f32>(1.0));
    return textureSampleLevel(view_transmission_texture, view_transmission_sampler, texel / whole, 0.0).rgb;
}
}

// Sample the simulated waterfall clump texture with a light 3-tap shutter blur
// along downward flow (+V) so fast water stays silky at 30 fps while keeping
// crisp granular froth and droplet texture in still frames.
fn sample_clumps_blur(uv: vec2<f32>, dv: f32) -> vec4<f32> {
    return textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv - vec2<f32>(0.0, dv), view.mip_bias) * 0.22
        + textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv, view.mip_bias) * 0.56
        + textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv + vec2<f32>(0.0, dv), view.mip_bias) * 0.22;
}

// A fall's unified 3D water body: optical thickness, Beer-Lambert transparency
// with depth-safe screen-space refraction, backlit translucency, simulated
// multi-scale falling water clumps with inter-clump shadowing and crisp fine
// droplet grain, and breaking edge ropes with wet rock showing between them.
fn fall_sheet(
    in: VertexOutput,
    texel: vec4<f32>,
    lit: vec3<f32>,
    linear_output: bool,
    view_dir: vec3<f32>,
    normal: vec3<f32>,
) -> vec4<f32> {
    let p = in.world_position.xyz;
    let index = fall_at(p);
    if index >= MAX_FALLS {
        return vec4<f32>(lit, -1.0);
    }
    let f = falls.falls[min(index, MAX_FALLS - 1u)];
    let layer = min(u32(constants::FALL_LAYER), 3u);
    let layers = max(layers_of(f), 1u);
    let is_core = layers > 1u && layer + 1u >= layers;
    // Draw the fall as one unified 3D water body (layer 0) under Enhanced so
    // no slower second mesh sits behind it as a still slab.
    if is_core {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let height = max(f.top.w, 0.1);
@if(VERTEX_UVS_A) {
    let s = fall_arc_s(f, layer, p, in.uv.y);
} @else {
    let s = f.top.y - p.y;
}
    let share = clamp(s / height, 0.0, 1.0);
    let across_m = dot(p - sheet_middle(f, p.y), f.across.xyz);
    let side = clamp(across_m / max(f.across.w, 0.1), -1.35, 1.35);
    let abs_side = abs(side);

    // Continuous time-of-flight coordinates, local speed and parcel age.
    let v_ref = parcel_v_ref(f, 0u);
    let col_shift = (fall_noise(vec2<f32>(across_m * 0.42, 0.5)) - 0.5) * 0.28;
    let p_state = parcel(f, 0u, s);
    let local_speed = p_state.x;
    let flight_t = p_state.y;
    let age_t = max(flight_t, 0.0);
    let speed_ratio = local_speed / max(f.lips[0], 0.3);
    // One primary accelerating flow carrying simulated clumps, fine spray,
    // optical thickness, refraction, edge ropes and whitewater together.
    // v_time increases downward along the fall (+V in fall_clumps / fall_micro)
    // and decreases with globals.time so features accelerate smoothly downward.
    let v_time = flight_t - globals.time;
    let label_a = (v_time - col_shift) * v_ref;
    let v_stretch = 1.0 + 0.35 * max(speed_ratio - 1.0, 0.0);

    // Detect the flared horizontal white-water surge collar at the foot.
    let landing = f.foot.xyz + f.out.xyz * f.out.w;
    let out_from_foot = dot(p - landing, f.out.xyz);
    let collar_reach = max(2.2 * clamp(f.across.w / 4.5, 0.75, 1.25), 1.4);
    let near_water = 1.0 - smoothstep(-0.15, 0.65, p.y - f.foot.w);
    let collar_out = clamp((out_from_foot + 0.15) / collar_reach, 0.0, 1.0);
    let collar_t = near_water * smoothstep(0.0, 0.38, collar_out + near_water * 0.35);
    let collar_edge = near_water * smoothstep(0.18, 1.0, collar_out);

    let width = max(falls.sheet.y, 0.02);
    let seed = f32(index) * 31.1;

    // --- Flow-Coherent Gentle Evolution Warp (Morphs Clumps Without Swirling) ---
    let evolve_amp = smoothstep(0.02, 0.78, share);
    let warp_coord = vec3<f32>(
        across_m / 2.3 + seed * 0.31,
        v_time / 0.90,
        age_t * 0.68,
    );
    let swirl_x = (fall_noise3(warp_coord) - 0.5) * 0.44 * (0.20 + 0.80 * evolve_amp);
    let swirl_t = (fall_noise3(warp_coord + vec3<f32>(9.3, 4.1, 7.7)) - 0.5) * 0.09 * (0.20 + 0.80 * evolve_amp);

    // --- Simulated Multi-Scale Falling Water Textures (Locked to Gravity Flow) ---
    // Scale A: broad cascading plumes & plunging knuckles (5.4 m wide x 0.78 s).
    // Scale B: mid-scale breaking clumps (2.85 m wide x 0.46 s), irrational scale
    // ratio so tiling never repeats and subtle +-4% age drift so clumps continuously
    // break apart and reform from lip to foot without sliding as separate layers.
    let uv_a = vec2<f32>(
        (across_m + swirl_x * 0.90) / 5.40 + seed * 0.17,
        (v_time + swirl_t * 0.90) / 0.78 + age_t * 0.055,
    );
    let uv_b = vec2<f32>(
        (across_m - swirl_x * 0.85) / 2.85 + 0.37 + seed * 0.29,
        (v_time - swirl_t * 0.80) / 0.46 - age_t * 0.075,
    );
    // Fine lacy splash curtains, crisp droplet grain & micro-normals (1.65 m x 0.29 s).
    let uv_m = vec2<f32>(
        (across_m + swirl_x * 0.55) / 1.65 + 0.61 + seed * 0.41,
        (v_time + swirl_t * 0.60) / 0.29,
    );
    // Secondary ultra-fine spray grain tap for close-up photographic crispness.
    let uv_m2 = vec2<f32>(
        (across_m - swirl_x * 0.40) / 0.92 + 0.23 + seed * 0.13,
        (v_time + swirl_t * 0.35) / 0.18,
    );

    let blur_a = 0.0036 * mix(0.55, 1.05, share);
    let blur_b = 0.0046 * mix(0.55, 1.05, share);
    let tex_a = sample_clumps_blur(uv_a, blur_a);
    let tex_b = sample_clumps_blur(uv_b, blur_b);
    // Unblurred center taps preserve razor-crisp granular spray & froth detail up close.
    let sharp_a = textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv_a, view.mip_bias - 0.35);
    let sharp_b = textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv_b, view.mip_bias - 0.35);
    let tex_m = textureSampleBias(fall_micro_texture, water_spectrum_sampler, uv_m, view.mip_bias - 0.45);
    let tex_m2 = textureSampleBias(fall_micro_texture, water_spectrum_sampler, uv_m2, view.mip_bias - 0.45);

    // Progressive breakup down the drop: broad heavy cascades near top -> torn mid
    // clumps and lacy spray curtains through mid and lower drop.
    let mid_break = smoothstep(0.14, 0.76, share);
    let w_b = mix(0.32, 0.60, mid_break);
    let w_a = 1.0 - w_b;

    // Combined sculptural aerated density (rich midtones, zero camouflage holes),
    // protruding leading-knuckle crests, 3D layered relief height, and crisp fine grain.
    let clump_density = saturate(
        tex_a.r * w_a + tex_b.r * w_b
            + (tex_a.r * tex_b.r - 0.25) * 0.24
            + (tex_m.r - 0.45) * mix(0.16, 0.28, mid_break),
    );
    let head_a = mix(tex_a.g, sharp_a.g, 0.45);
    let head_b = mix(tex_b.g, sharp_b.g, 0.45);
    let clump_head = saturate(
        max(head_a * mix(0.96, 0.72, mid_break), head_b * mix(0.56, 1.08, mid_break))
            * (0.76 + 0.38 * tex_m.r)
            + head_a * head_b * 0.30,
    );
    let clump_height = saturate(tex_a.b * (1.0 - w_b * 0.72) + tex_b.b * (w_b * 0.72));
    let spray_grain = saturate(
        sharp_a.a * 0.34 + sharp_b.a * 0.24 + tex_m.g * 0.26 + tex_m2.g * 0.16,
    );
    let fine_lace = saturate(tex_m.r * 0.62 + tex_m2.r * 0.38);

    // Smooth glassy longitudinal flow ripples on the accelerating upstream tongue & lip.
    let q_lip = vec3<f32>(
        across_m / max(width * 1.15, 0.22) + seed * 0.9,
        label_a / max(width * 9.5, 1.5),
        age_t * 0.45 + 2.3,
    );
    let lip_flow_lines = fall_noise3(q_lip);

    // --- Continuous Edge Ropes, Thinning Strands & Wet-Rock Gaps ---
    // Preserves round 15/16's breaking edge ropes and wet-rock gaps inside
    // abs_side <= edge_end with clean lip entry and zero interior pinholes.
    let edge_drop = smoothstep(-0.15, clamp(height * 0.25, 1.6, 3.6), s);
    let out_peel = sign(side) * share * share * 0.30;
    let q_rope = vec3<f32>(
        (across_m - out_peel + swirl_x * 0.35) / max(width * 0.78, 0.17) + seed * 1.3 + 19.3,
        (label_a + swirl_t * v_ref * 0.65) / max(width * (22.0 * v_stretch), 3.2),
        age_t * 0.55 + 2.1,
    );
    let rope_main = fall_fbm3(q_rope);
    let q_tendril = vec3<f32>(
        (across_m - out_peel * 1.30 + swirl_x * 0.20) / max(width * 0.34, 0.08) + seed * 2.3 + 41.7,
        label_a / max(width * (16.0 * v_stretch), 2.5),
        age_t * 0.75 + 8.4,
    );
    let rope_tendril = fall_fbm3(q_tendril);

    let strand_energy = saturate(rope_main * 0.68 + rope_tendril * 0.32);
    let strand_n = smoothstep(0.24, 0.78, strand_energy);
    let torn = clamp(falls.sheet.w, 0.04, 0.35);
    let edge_end = mix(0.85, 0.72, smoothstep(4.0, 6.5, f.across.w));
    let rope_band = min(0.37 + torn * 0.25, 1.35 / max(f.across.w, 1.0));
    let edge_start = mix(edge_end - rope_band * 0.30, edge_end - rope_band, edge_drop);
    let edge_zone = smoothstep(edge_start, edge_end, abs_side);
    let edge_strand = mix(1.0, strand_n, smoothstep(0.0, 0.38, edge_zone));
    let rope_cut = edge_strand - edge_zone * mix(0.42, 1.04, edge_drop);
    let meniscus = mix(0.14, 0.09, edge_drop);
    var sil_cov = smoothstep(0.0, meniscus, rope_cut);
    sil_cov *= smoothstep(edge_end + 0.01, edge_end - 0.06, abs_side);
    let edge_thick = mix(1.0, smoothstep(0.0, 0.36, rope_cut), smoothstep(edge_start - 0.04, edge_end - 0.07, abs_side));

    // Churning frothy white water on the foot surge collar.
    let collar_cell = max(falls.feet.z * 1.05, 0.26);
    let collar_uv = vec2<f32>(across_m, label_a * 0.65) / collar_cell;
    let collar_warp = vec2<f32>(
        fall_fbm(collar_uv * 0.35 + vec2<f32>(1.3, 4.1)),
        fall_fbm(collar_uv * 0.35 + vec2<f32>(6.7, 2.9)),
    ) - 0.5;
    let warped = collar_uv + collar_warp * 1.6;
    let cchurn = fall_fbm(warped * 0.65);
    let cfroth = fall_fbm(warped * 1.9 + vec2<f32>(3.7, -2.1));
    let csoft_web = smoothstep(0.35, 0.95, foam_web(warped * 0.85).x);
    let collar_density = saturate(0.32 + 0.44 * cchurn + 0.30 * cfroth + 0.14 * csoft_web);

    // Keep foot surge collar cohesive across the impact line before frothy tongue breakup.
    let collar_side_cov = smoothstep(0.88, 0.74, abs_side);
    sil_cov = mix(sil_cov, max(sil_cov, collar_side_cov), collar_t * 0.85);

    // Upstream river tongue fades organically along signed arc length (-s).
    let up_max = mix(0.55, 2.05, smoothstep(10.5, 16.0, height));
    sil_cov *= 1.0 - smoothstep(up_max * 0.06, up_max, -s + (lip_flow_lines - 0.5) * up_max * 0.62);

    // Foot surge collar breaks into frothy turbulent tongues into the pool.
    if collar_edge > 0.001 {
        let froth_mask = saturate(cchurn * 0.58 + cfroth * 0.34 + csoft_web * 0.18);
        let threshold = smoothstep(0.0, 1.0, collar_edge) * 0.86;
        sil_cov *= smoothstep(threshold - 0.18, threshold + 0.18, froth_mask) * (1.0 - smoothstep(0.80, 1.0, collar_edge));
    }

    // Soft intersection fade and physical distance to opaque cliff rock behind water.
    var scene_gap = 4.0;
    var rock_fade = 1.0;
    let surf_dist = view_distance(in.position.z);
@if(DEPTH_PREPASS) {
    let tex_max = vec2<i32>(textureDimensions(depth_prepass_texture)) - vec2<i32>(1);
    let tap = clamp(vec2<i32>(in.position.xy), vec2<i32>(0), tex_max);
    let behind_d = textureLoad(depth_prepass_texture, tap, 0i);
    if behind_d > 1e-6 {
        scene_gap = max(view_distance(behind_d) - surf_dist, 0.0);
        let fade_m = mix(0.16, 0.30, collar_t);
        rock_fade = smoothstep(0.0, fade_m, scene_gap);
    }
}

    // --- 3D Volumetric Normals from Simulated Clump Relief + Micro-Normals ---
    // Finite differences on fall_clumps height (B) sculpt bright sunlit crowns
    // and cool shadowed brows under every plunging water clump.
    let e_a = 0.012;
    let ha_x = textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv_a + vec2<f32>(e_a, 0.0), view.mip_bias).b;
    let ha_y = textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv_a + vec2<f32>(0.0, e_a), view.mip_bias).b;
    let e_b = 0.016;
    let hb_x = textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv_b + vec2<f32>(e_b, 0.0), view.mip_bias).b;
    let hb_y = textureSampleBias(fall_clumps_texture, water_spectrum_sampler, uv_b + vec2<f32>(0.0, e_b), view.mip_bias).b;
    let dh_x = ((ha_x - tex_a.b) / e_a * w_a + (hb_x - tex_b.b) / e_b * w_b) * 0.30;
    let dh_y = ((ha_y - tex_a.b) / e_a * w_a + (hb_y - tex_b.b) / e_b * w_b) * 0.36;

    let micro_n = (tex_m.ba * 2.0 - 1.0) * 0.62 + (tex_m2.ba * 2.0 - 1.0) * 0.38;
    // Smooth cylindrical curvature on each side rope so strands catch sky & sun light.
    let dn_rope = ((fall_fbm3(q_rope + vec3<f32>(0.18, 0.0, 0.0)) - rope_main) * 0.68
        + (fall_fbm3(q_tendril + vec3<f32>(0.18, 0.0, 0.0)) - rope_tendril) * 0.32)
        / 0.18 * edge_zone * 0.85;

    let dn_across = clamp(dh_x + micro_n.x * 0.52, -2.0, 2.0) + dn_rope;
    let dn_down = clamp(dh_y + micro_n.y * 0.52, -2.0, 2.0) * mix(0.28, 1.0, smoothstep(0.02, 0.26, share));
    let d_lip = (fall_noise3(q_lip + vec3<f32>(0.16, 0.0, 0.0)) - lip_flow_lines) / 0.16;

    var t_across = f.across.xyz - normal * dot(f.across.xyz, normal);
    if dot(t_across, t_across) < 1e-4 {
        t_across = vec3<f32>(1.0, 0.0, 0.0);
    }
    t_across = normalize(t_across);
    var t_down = normalize(cross(t_across, normal));
    if t_down.y > 0.0 && collar_t < 0.5 {
        t_down = -t_down;
    }
    let streaks = falls.sheet.x;
    let crest = 1.0 - smoothstep(-0.20, 2.1, s);
    let fall_n = normalize(normal - (t_across * dn_across + t_down * dn_down * 0.66) * streaks * 0.76);
    // Keep the upstream tongue calm and glossy (no high-contrast zebra sky blotches).
    let lip_n = normalize(normal - t_across * d_lip * 0.14 + vec3<f32>(0.0, 0.10, 0.0));
    let n_sheet = normalize(mix(fall_n, lip_n, crest * 0.84));

    // --- Physical Glassy-to-Aerated Progression (Zero Camouflage Cutouts) ---
    // - Upstream tongue & lip arch (s <= 0.4 m): dark, glassy, transparent water
    //   refracting wet rock behind it with sleek sky specular sheen
    // - Upper curve (0.4..2.8 m): organic tumbling plumes erupt and thicken
    // - Mid & lower drop: continuous aerated veil under sculpted bright whitewater
    //   clumps with crisp protruding heads, feathery tails, and sparkling droplet grain.
    let aerate_m = clamp(height * 0.28, 2.5, 4.1);
    let chute_trigger = (tex_a.r - 0.50) * 0.36 + (tex_b.r - 0.50) * 0.22 + (fine_lace - 0.50) * 0.12;
    let lip_aeration = smoothstep(
        0.65,
        aerate_m,
        s + chute_trigger * aerate_m,
    ) * smoothstep(0.32, 1.35, s);

    let flow_density = mix(clump_density, collar_density, collar_t * 0.90);
    // Continuous aerated misty water veil filling the body between bright crests
    // so mid/lower water reads as thick turbulent aerated water, never dark camo holes,
    // while keeping clear dark glassy water over the curving lip.
    let body_veil = smoothstep(0.10, 0.62, share) * lip_aeration * mix(0.36, 0.78, clump_density) * (1.0 - edge_zone * 0.55);

    // Rich sculptural whitewater coverage: bright protruding heads hit crisp white,
    // feathery tails and lacy rims transition gracefully over the aerated veil.
    let fall_entrain = smoothstep(0.22, 0.90, share) * 0.16;
    let foam_drive = clump_density * 0.74
        + clump_head * 0.48
        + fine_lace * 0.22 * (0.28 + 0.72 * clump_density)
        + spray_grain * 0.12 * smoothstep(0.28, 0.85, share)
        + fall_entrain;
    let sheet_foam = smoothstep(0.22, 0.96, foam_drive) * lip_aeration;
    let tongue_glint_foam = smoothstep(0.90, 0.99, lip_flow_lines) * smoothstep(-0.8, 0.3, s) * (1.0 - lip_aeration) * 0.02;
    let collar_foam = smoothstep(0.32, 0.74, collar_density);
    let raw_foam = mix(saturate(sheet_foam + tongue_glint_foam), collar_foam, collar_t);

    let rope_foam_bound = smoothstep(0.16, 0.62, sil_cov) * mix(1.0, smoothstep(0.06, 0.44, edge_thick), edge_zone);
    let collar_bound = smoothstep(0.10, 0.52, sil_cov);
    let foam = clamp(raw_foam, 0.0, 1.0) * mix(rope_foam_bound, collar_bound, collar_t);

    // --- Depth-Safe Screen-Space Refraction of Wet Rock Behind the Fall ---
    var has_behind = false;
    var behind_lin = vec3<f32>(0.0);
@if(VIEW_TRANSMISSION_TEXTURE) {
    let base_uv = fall_frame_uv(in.position.xy);
    let cam_dist = length(view.world_position - p);
    let refr_scale = falls.body.x * smoothstep(0.0, 0.35, scene_gap) / max(cam_dist * 0.10, 1.0);
    let bend = vec2<f32>(dn_across, dn_down * 0.55) * streaks * refr_scale;
    let refr_uv = clamp(base_uv + bend, vec2<f32>(0.002), vec2<f32>(0.998));
    var use_uv = refr_uv;
@if(DEPTH_PREPASS) {
    let refr_tex_max = vec2<i32>(textureDimensions(depth_prepass_texture)) - vec2<i32>(1);
    let vp_origin = view.main_pass_viewport.xy;
    let vp_size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
    let vp_min_i = clamp(vec2<i32>(vp_origin), vec2<i32>(0), refr_tex_max);
    let vp_max_i = clamp(vec2<i32>(vp_origin + vp_size) - vec2<i32>(1), vp_min_i, refr_tex_max);
    let refr_tap = clamp(vec2<i32>(vp_origin + refr_uv * vp_size), vp_min_i, vp_max_i);
    let refr_d = textureLoad(depth_prepass_texture, refr_tap, 0i);
    if refr_d > 1e-6 && view_distance(refr_d) <= surf_dist + 0.03 {
        use_uv = base_uv;
    }
}
    let raw_behind = fall_screen_at(use_uv);
    behind_lin = select(decode_22(max(raw_behind, vec3<f32>(0.0))), raw_behind, linear_output);
    has_behind = true;
}

    // --- Optical Thickness & Beer-Lambert Transparency ---
    let round_body = sqrt(saturate(1.0 - min(abs_side, 1.0) * min(abs_side, 1.0)));
    let lip_thin = mix(0.32, 1.0, smoothstep(-0.4, 2.7, s));
    let trough_thick = mix(0.24, 1.25, smoothstep(0.10, 0.85, flow_density + body_veil * 0.45));
    var optical_thick = mix(0.28, 1.0, round_body) * trough_thick * lip_thin * edge_thick;
    let min_weir_thick = mix(0.12, 0.04, edge_zone);
    optical_thick = min(optical_thick, max(scene_gap * 1.15, min_weir_thick));
    optical_thick = mix(optical_thick, max(optical_thick, 0.88), collar_t);

    let core_max = max(max(falls.core.r, max(falls.core.g, falls.core.b)), 0.01);
    let norm_core = falls.core.rgb / core_max;
    let absorb = (vec3<f32>(1.85, 1.45, 1.38) - norm_core * 0.72) * 2.15;
    let transmittance = exp(-absorb * optical_thick);
    let wet_behind = behind_lin * vec3<f32>(0.54, 0.68, 0.72);

    // --- Volumetric 3D Lighting, Clump Self-Shadowing & Subsurface Scattering ---
    var lit_lin = lit;
    if !linear_output {
        lit_lin = decode_22(lit);
    }
    let texel_lin = decode_22(max(texel.rgb, vec3<f32>(0.02)));
    let tex_luma = max(dot(texel_lin, LUMA), 0.04);
    let raw_light = clamp(dot(lit_lin, LUMA) / tex_luma, 0.08, 3.0);
    // Softly compress coarse room-lightmap quad seams while keeping true area illumination.
    let light_level = mix(raw_light, pow(raw_light, 0.48) * 0.94, 0.68);
    let light_rgb = mix(vec3<f32>(light_level), lit_lin / tex_luma * (light_level / max(raw_light, 0.05)), 0.32);

    let has_sun = lights.sun_pos_valid.w > 0.5;
    let overcast_key = normalize(f.out.xyz * 0.45 + vec3<f32>(0.0, 0.88, 0.0) + f.across.xyz * 0.08);
    let key_dir = select(
        overcast_key,
        normalize(lights.sun_pos_valid.xyz - p),
        has_sun,
    );
    let sky_wrap = 0.5 + 0.5 * n_sheet.y;
    let key_wrap = saturate((dot(n_sheet, key_dir) + 0.42) / 1.42);
    // Painter's-order inter-clump ambient occlusion from fall_clumps height (B).
    let clump_ao = mix(0.48, 1.18, smoothstep(0.08, 0.88, mix(clump_height, collar_density, collar_t * 0.85)));
    let relief = clamp((sky_wrap * 0.48 + key_wrap * 0.52) * clump_ao, 0.0, 1.0);

    let fog_lin = decode_22(params.fog_color.rgb);
    let fog_luma = max(dot(fog_lin, LUMA), 0.03);
    let cool_zenith = vec3<f32>(0.62, 0.80, 0.96) * fog_luma * 1.10;
    let sky = mix(fog_lin, cool_zenith, 0.68) + vec3<f32>(0.018, 0.024, 0.028);

    // Soft cool shadow colour tinted gently by the fall's water palette (stormy
    // grey-green at Dxun, cool river-slate at Grove) so shadowed whitewater
    // crevices stay organic while bright crowns pop crisply in 3D relief.
    let cool_shadow = mix(norm_core * 0.52, vec3<f32>(0.36, 0.42, 0.44), 0.52);
    let volume_light = mix(cool_shadow, vec3<f32>(1.24, 1.25, 1.23), smoothstep(0.05, 0.88, relief));

    // Deep glassy water + continuous aerated translucent milky veil in mid/lower drop.
    let deep_inscatter = falls.core.rgb * mix(0.55, 1.08, flow_density) * light_level * volume_light;
    let veil_tint = mix(norm_core, vec3<f32>(0.84, 0.88, 0.88), 0.62);
    let aerated_veil_col = mix(
        deep_inscatter * 1.30,
        light_rgb * veil_tint * 0.24 * falls.body.z * volume_light * mix(0.84, 1.16, fine_lace),
        0.68,
    );
    let inscatter = mix(deep_inscatter, aerated_veil_col, body_veil);

    var water_colour = inscatter;
    if has_behind {
        let eff_trans = transmittance * (1.0 - body_veil * 0.66);
        water_colour = wet_behind * eff_trans + inscatter * (vec3<f32>(1.0) - eff_trans);
    }

    // Backlit subsurface translucency: glows over the free-falling lip arch,
    // along breaking edge ropes, and around thin frothy clump rims / wispy tails,
    // without washing out the dark glassy transparent weir crest.
    let crest_glow = smoothstep(0.20, 1.15, s) * (1.0 - smoothstep(1.40, 3.8, s));
    let thin_glow = exp(-optical_thick * 1.65) * smoothstep(0.03, 0.24, optical_thick) * (1.0 - foam * 0.72);
    let foam_rim = smoothstep(0.08, 0.44, foam) * (1.0 - smoothstep(0.54, 0.92, foam)) * (0.42 + 0.58 * fine_lace);
    let back_dot = pow(saturate(dot(-view_dir, normalize(key_dir + n_sheet * 0.35)) * 0.5 + 0.5), 2.6);
    let trans_tint = mix(norm_core, vec3<f32>(0.86, 0.93, 0.95), 0.48 + 0.28 * lip_aeration);
    let sky_trans = sky * trans_tint * (
        thin_glow * (0.12 + 0.32 * crest_glow + 0.46 * edge_zone)
        + foam_rim * 0.42
    ) * (0.44 + 0.56 * sky_wrap);
    var sun_trans = vec3<f32>(0.0);
    if has_sun {
        let cool_sun = mix(lights.sun_color.rgb, vec3<f32>(0.84, 0.94, 0.98) * max(dot(lights.sun_color.rgb, LUMA), 0.1), 0.45);
        sun_trans = cool_sun * trans_tint * (
            thin_glow * (0.12 + 0.28 * crest_glow + 0.30 * edge_zone)
            + foam_rim * 0.30
        ) * back_dot;
    }
    let translucency = (sky_trans + sun_trans) * smoothstep(0.08, 0.55, sil_cov);

    // --- Two-Lobe Glossy Reflections & Sparkling Strand Catch-Lights ---
    let ndv = clamp(dot(n_sheet, view_dir), 0.0, 1.0);
    let tube_guard = smoothstep(0.87, 0.74, abs_side) * smoothstep(0.08, 0.40, sil_cov);
    let ndv_soft = max(ndv, 0.28);
    let fresnel = (0.020 + 0.980 * pow(1.0 - ndv_soft, 4.8)) * tube_guard;
    let gloss = falls.body.w;
    let glassy = 1.0 - foam * 0.80;
    // Keep upstream tongue & top weir arch dark glossy clear water with sleek Fresnel highlights.
    let tongue_calm = mix(0.24, 1.0, smoothstep(-0.5, 0.85, s));
    var spec = sky * fresnel * gloss * glassy * 0.85 * mix(0.45, 1.0, smoothstep(-0.6, 0.6, s));
    let refl = reflect(-view_dir, n_sheet);
    let up_mirror = pow(saturate(refl.y), 2.4);
    let sharp_mirror = pow(saturate(refl.y), 8.0);
    spec += sky * (crest * 0.22 * tongue_calm + 0.08 + edge_zone * 0.28) * gloss * glassy
        * ((0.18 + 0.82 * fresnel) * up_mirror * 0.24 + sharp_mirror * 0.24) * tube_guard;
    // Catch-lights on curved edge strands catching overhead sky & key light.
    let strand_glint = pow(saturate(dot(n_sheet, key_dir)), 5.0) * edge_zone * (1.0 - foam * 0.5) * smoothstep(0.12, 0.55, sil_cov);
    spec += (sky * 0.75 + vec3<f32>(0.14, 0.17, 0.18)) * strand_glint * gloss * 0.45;
    if has_sun {
        let sun_col = mix(lights.sun_color.rgb, vec3<f32>(0.90, 0.95, 1.0) * max(dot(lights.sun_color.rgb, LUMA), 0.1), 0.35);
        let rough_sharp = mix(0.14, 0.055, gloss * glassy);
        let rough_broad = mix(0.36, 0.18, gloss * glassy);
        let sun_spec = ggx_spec(n_sheet, view_dir, key_dir, rough_sharp, vec3<f32>(0.03)) * (0.40 + 0.55 * crest * tongue_calm + 0.45 * edge_zone) * 0.30
            + ggx_spec(n_sheet, view_dir, key_dir, rough_broad, vec3<f32>(0.03)) * 0.22;
        spec += sun_col * sun_spec * tube_guard;
    }
    if lights.flash_at.w > 0.0 {
        let to_flash = lights.flash_at.xyz - p;
        let d = length(to_flash);
        let falloff = saturate(1.0 - d / lights.flash_at.w);
        let flash_col = decode_22(lights.flash_colour.rgb) * falloff * falloff;
        spec += flash_col * ggx_spec(n_sheet, view_dir, to_flash / max(d, 1e-3), mix(0.38, 0.10, gloss), vec3<f32>(0.02)) * 0.6 * tube_guard;
        spec += flash_col * foam * 0.35;
    }

    // --- Volumetric Aerated Whitewater With Fine Bright Grain & Rim Scatter ---
    // Whitewater is never flat: sculpted by 3D clump normals & inter-clump AO,
    // packed with razor-crisp sparkling droplet grain, and brightened on plunging crowns.
    let foam_base = light_rgb * vec3<f32>(0.97, 0.99, 0.99) * 0.47;
    let fine_sparkle = smoothstep(0.56, 0.96, tex_m2.g) * 0.26 * clump_density;
    let grain_mod = mix(0.74, 1.34, spray_grain) + clump_head * (0.22 + 0.32 * tex_m.g) + fine_sparkle;
    let foam_detail = mix(grain_mod, 0.88 + 0.28 * cfroth, collar_t * 0.85);
    let foam_col = foam_base * falls.body.z * volume_light * clamp(foam_detail, 0.56, 1.66)
        + translucency * 0.52;

    var colour = mix(water_colour + translucency + spec, foam_col + spec * 0.26, foam);
    // Under transmission texture, refracted background lives in `colour` so alpha
    // is the pure silhouette coverage (1 inside ropes/body, 0 in gaps between ropes).
    let fallback_opacity = mix(1.0 - dot(transmittance, LUMA) * 0.85, 1.0, foam);
    let alpha = clamp(sil_cov * rock_fade * select(fallback_opacity, 1.0, has_behind), 0.0, 1.0);
    if !linear_output {
        colour = pow(max(colour, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(colour, alpha);
}
}

@if(FALL_FEET) {
// How long (seconds) one copy of the foot's foam rides the outward flow
// before smoothly crossing to the next phase.
const FLOW_S: f32 = 2.6;

// The foot's foam at `q` (metres, already carried by the flow): x the
// dense churning white water near the impact, y the veined foam lace
// breaking up outward.
fn foam_pattern(q: vec2<f32>, t: f32, cell: f32, near: f32, dense: f32) -> vec2<f32> {
    let warp = vec2<f32>(
        fall_fbm(q / (cell * 2.8) + vec2<f32>(t * 0.14, 3.1)),
        fall_fbm(q / (cell * 2.8) + vec2<f32>(7.3, -t * 0.11)),
    ) - 0.5;
    let carried = q + warp * cell * 3.4;
    let web = foam_web(carried / (cell * (0.75 + 0.55 * fall_noise(carried / (cell * 5.5)))));
    let fine = foam_web(carried / (cell * 0.34) + vec2<f32>(t * 0.25, -t * 0.18));
    let churn = fall_fbm(carried / (cell * 3.6) + vec2<f32>(t * 0.18, 0.0));
    let clump = smoothstep(0.28, 0.72, fall_fbm(carried / (cell * 5.2) + 2.0));
    let filled = saturate(dense * (0.32 + 0.46 * churn) + web.x * 0.58 + fine.x * 0.28 * near);
    let lace = (web.x * smoothstep(0.30, 0.68, churn + web.y * 0.32) * 0.92 + fine.x * 0.26) * mix(0.28, 1.0, clump);
    return vec2<f32>(filled, lace);
}

// How high (metres) the water round the falls' feet heaves at `p`: a boiling
// mound right at the landing line and outward-running surge rings.
fn foot_heave(p: vec3<f32>) -> f32 {
    let count = min(falls.counts.x, MAX_FALLS);
    let t = globals.time;
    var h = 0.0;
    for (var i = 0u; i < count; i++) {
        let f = falls.falls[min(i, MAX_FALLS - 1u)];
        if abs(p.y - f.foot.w) > 1.2 {
            continue;
        }
        let landing = f.foot.xyz + f.out.xyz * f.out.w;
        let rel = p - landing;
        let along = clamp(dot(rel, f.across.xyz), -f.across.w, f.across.w);
        let nearest = landing + f.across.xyz * along;
        let away = vec2<f32>(p.x - nearest.x, p.z - nearest.z);
        let r = length(away);
        let way = select(vec2<f32>(f.out.x, f.out.z), away / r, r > 1e-3);
        let reach = max(falls.heave.y, 0.1);
        let near = exp(-(r * r) / (reach * reach));
        if near < 0.002 {
            continue;
        }
        let cell = max(falls.heave.z, 0.1);
        let q = (p.xz - way * (t * 1.45)) / cell + vec2<f32>(f32(i) * 7.7, 0.0);
        let boil = fall_noise(q + vec2<f32>(t * 0.95, -t * 0.65))
            - 0.55 * fall_noise(q * 1.7 + vec2<f32>(-t * 1.2, t * 0.75) + 4.0) - 0.15;
        let k = 6.2831853 / max(falls.rings.y * 2.8, 0.3);
        let phase = k * (r - falls.rings.x * t) + fall_noise(p.xz * 0.32) * 3.0;
        let rings = cos(phase) * exp(-r / max(falls.rings.z, 0.1)) * smoothstep(0.4, 2.2, r);
        let mound = exp(-(r * r) / max(reach * reach * 0.16, 0.4)) * 0.45;
        h += falls.heave.x * (near * boil * 1.55 + mound) + falls.heave.w * rings;
    }
    // Keep foot heave inside the pool height band so boiling waves never drop
    // below odyssey.wesl's 0.3 m pool-surface check.
    return clamp(h, -0.18, 0.24);
}

struct FootBend {
    at: vec3<f32>,
    normal: vec3<f32>,
}

// Where a vertex of the water round the falls' feet at `p` with normal `n`
// is drawn, and its normal there.
fn foot_bend(p: vec3<f32>, n: vec3<f32>) -> FootBend {
    let h = foot_heave(p);
    if h == 0.0 {
        return FootBend(p, n);
    }
    let e = 0.2;
    let hx = foot_heave(p + vec3<f32>(e, 0.0, 0.0));
    let hz = foot_heave(p + vec3<f32>(0.0, 0.0, e));
    let bent = normalize(n - vec3<f32>((hx - h) / e, 0.0, (hz - h) / e));
    return FootBend(p + vec3<f32>(0.0, h, 0.0), bent);
}

fn foot_foam(p: vec3<f32>) -> vec4<f32> {
    let count = min(falls.counts.x, MAX_FALLS);
    var foam = 0.0;
    var rough = 0.0;
    var slope = vec2<f32>(0.0);
    let reach = max(falls.feet.x, 0.1);
    let cell = max(falls.feet.z, 0.05);
    let t = globals.time;
    for (var i = 0u; i < count; i++) {
        let f = falls.falls[min(i, MAX_FALLS - 1u)];
        if abs(p.y - f.foot.w) > 2.2 {
            continue;
        }
        let landing = f.foot.xyz + f.out.xyz * f.out.w;
        let rel = p - landing;
        let along = clamp(dot(rel, f.across.xyz), -f.across.w, f.across.w);
        let nearest = landing + f.across.xyz * along;
        let away = vec2<f32>(p.x - nearest.x, p.z - nearest.z);
        let r = length(away);
        let way = select(vec2<f32>(f.out.x, f.out.z), away / r, r > 1e-3);
        let near = exp(-(r * r) / (reach * reach));
        let ragged = r
            + (fall_fbm(p.xz * 0.42 + vec2<f32>(t * 0.09, 1.7)) - 0.5) * 3.8
            + (fall_fbm(p.xz * 1.45 + vec2<f32>(-t * 0.18, 5.3)) - 0.5) * 1.5;
        let dense = 1.0 - smoothstep(0.22, 1.0, max(ragged, 0.0) / max(reach * 0.52, 0.1));
        var filled = 0.0;
        var lace = 0.0;
        for (var k = 0u; k < 2u; k++) {
            let cycle = t / FLOW_S + f32(k) * 0.5;
            let ride = fract(cycle);
            let weight = 1.0 - abs(2.0 * ride - 1.0);
            let seed = vec2<f32>(floor(cycle) * 7.31, floor(cycle) * 3.17) + f32(k) * 11.0;
            let carried = (way * 1.55 + river_now()) * (ride * FLOW_S);
            let part = foam_pattern(p.xz - carried + seed, t, cell, near, dense);
            filled += part.x * weight;
            lace += part.y * weight;
        }
        foam = max(foam, falls.feet.y * near * mix(lace, filled, dense));
        rough = max(rough, near);
        let k = 6.2831853 / max(falls.rings.y, 0.05);
        let bend = fall_fbm(p.xz * 0.35 + vec2<f32>(t * 0.06, 0.0)) * 8.5 + fall_noise(p.xz * 1.3) * 1.5;
        let phase = k * (r - falls.rings.x * t) + bend;
        var patches = 0.0;
        for (var j = 0u; j < 2u; j++) {
            let cycle = t / (FLOW_S * 1.8) + f32(j) * 0.5;
            let ride = fract(cycle);
            let seed = vec2<f32>(floor(cycle) * 5.3, floor(cycle) * 2.9) + f32(j) * 17.0;
            let carried = p.xz - way * ride * FLOW_S * 1.8 * falls.rings.x + seed;
            patches += smoothstep(0.2, 0.62, fall_fbm(carried * 0.25)) * (1.0 - abs(2.0 * ride - 1.0));
        }
        let fade = exp(-r / max(falls.rings.z, 0.1)) * smoothstep(0.8, 3.0, r) * patches;
        slope += way * cos(phase) * falls.rings.w * fade;
        let crest = pow(max(sin(phase), 0.0), 9.0) * fade * smoothstep(0.5, 2.0, r)
            * (1.0 - smoothstep(reach * 0.65, reach * 1.25, r));
        let threads = smoothstep(0.42, 0.72, fall_fbm(p.xz * 1.1 + vec2<f32>(-t * 0.12, t * 0.08)));
        foam = max(foam, crest * threads * saturate(falls.rings.w) * 0.55);
    }
    return vec4<f32>(clamp(foam, 0.0, 1.0), rough, slope.x, slope.y);
}
}
