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
import kjk::odyssey_bindings::{LUMA, base_sampler, base_texture, lights, params};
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

// Staggered falling aerated water packets at one scale (`cell_w` across in
// metres, `cell_t` launch cadence in seconds). Works in parcel birth-time
// `u_flow = globals.time - flight_t`, so each packet automatically accelerates
// and stretches physically down the fall with a bright, rounded, convex-bowed
// leading front and a fading motion-stretched tail behind it.
// Returns: x total packet density, y leading-head peak, z horizontal dome
// slope, w vertical front slope (negative under lip, positive on head crown).
fn packet_layer(
    across_m: f32,
    u_flow: f32,
    cell_w: f32,
    cell_t: f32,
    tail_s: f32,
    head_soft: f32,
    seed: f32,
    tear_n: f32,
    tail_wisp: f32,
    tear_strength: f32,
) -> vec4<f32> {
    let gx = across_m / cell_w;
    let gy = u_flow / cell_t;
    let ix = floor(gx);
    let iy = floor(gy);

    var best_d = 0.0;
    var best_head = 0.0;
    var sum_dx = 0.0;
    var sum_dy = 0.0;
    var w_sum = 0.0;

    // Search dy in [-2, 1] so tails up to 1.9 * cell_t fade smoothly to zero
    // strictly inside the window with zero cell-boundary seams.
    for (var dy = -2; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let cid = vec2<f32>(ix + f32(dx), iy + f32(dy));
            let h1 = fall_hash(cid + vec2<f32>(seed, seed * 0.37));
            let h2 = fall_hash(cid + vec2<f32>(seed + 17.3, seed * 0.71 + 9.1));
            let h3 = fall_hash(cid + vec2<f32>(seed + 41.7, seed * 1.13 + 3.7));
            let h4 = fall_hash(cid + vec2<f32>(seed + 63.1, seed * 0.53 + 11.9));

            // Staggered horizontal centre and launch time so fronts never fall in step.
            let cx = (cid.x + 0.14 + 0.72 * h1) * cell_w;
            let ct = (cid.y + 0.08 + 0.84 * h2) * cell_t;
            let half_w = cell_w * (0.56 + 0.34 * h3);
            let strength = 0.68 + 0.32 * h4;

            let rx = (across_m - cx) / half_w;
            let rx2 = rx * rx;
            if rx2 >= 1.0 {
                continue;
            }
            // Soft broad lateral wave envelope that tears organically at flanks.
            let lat_tear = (tear_n - 0.5) * (0.38 + 0.65 * tear_strength);
            let lat = smoothstep(1.0, 0.0, rx2 + lat_tear);
            if lat <= 0.001 {
                continue;
            }

            // Irregularly warped convex downward-bowed leading edge so fronts
            // read as wide tumbling water crests, never smooth ovals or hearts.
            let arch_t = cell_t * (0.11 + 0.10 * h3) * rx2 + (tear_n - 0.5) * head_soft * 2.6;
            // Signed time behind the leading front: < 0 ahead/below, > 0 behind/above in tail.
            let behind = u_flow - (ct + arch_t);
            let max_tail = cell_t * 1.88;
            if behind < -head_soft * 1.8 || behind > max_tail {
                continue;
            }

            let front_rise = smoothstep(-head_soft * 1.35, head_soft * 1.05, behind);
            let tail_decay = exp(-max(behind, 0.0) / max(tail_s * (0.76 + 0.48 * h4), 0.025))
                * smoothstep(max_tail, max_tail * 0.65, behind);
            // Bright rounded leading head dome right behind the tumbling front brow.
            let head_cap = front_rise
                * exp(-pow(max(behind - head_soft * 0.48, 0.0) / max(head_soft * 2.1, 0.028), 2.0));

            // Stretch and feather ONLY the trailing tail behind each rounded head.
            let tail_pos = smoothstep(head_soft * 0.65, tail_s * 1.20, behind);
            let tail_feathers = smoothstep(0.14, 0.88, tail_wisp * 0.70 + tear_n * 0.30 + 0.10);
            let tail_mod = mix(1.0, tail_feathers, tail_pos * (0.64 + 0.36 * tear_strength));

            let pkt = lat * front_rise * tail_decay * tail_mod * strength;
            let hd = lat * head_cap * strength;

            best_d = max(best_d, pkt) + min(best_d, pkt) * 0.24;
            best_head = max(best_head, hd);

            // Analytic 3D dome normal for each rounded leading front:
            // negative right under the leading edge (cool underside shadow),
            // positive across the rounded head crown (bright overhead catch-light).
            let under_lip = smoothstep(-head_soft * 1.2, 0.0, behind) * (1.0 - smoothstep(0.0, head_soft * 1.1, behind));
            let top_crown = smoothstep(0.0, head_soft * 1.0, behind) * (1.0 - smoothstep(head_soft * 1.0, head_soft * 3.4, behind));
            let nose_slope = (top_crown * 1.05 - under_lip * 1.15) * lat * strength;
            sum_dx += rx * pkt;
            sum_dy += nose_slope;
            w_sum += pkt + 0.001;
        }
    }
    return vec4<f32>(saturate(best_d), saturate(best_head), sum_dx / max(w_sum, 0.35), clamp(sum_dy, -1.6, 1.6));
}

// A fall's unified 3D water body: optical thickness, Beer-Lambert transparency
// with depth-safe screen-space refraction, backlit translucency, braided
// high-frequency filaments, and crisp light-catching edge ropes with wet rock
// showing between them — all driven by one shared evolving 3D flow field so no
// layer slides apart and no detail ever draws where water is absent.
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
    // One primary accelerating flow carrying falling water fronts, tails,
    // optical thickness, refraction, edge ropes and whitewater together.
    let u_flow = globals.time - flight_t;
    let label_a = (flight_t - globals.time - col_shift) * v_ref;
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

    // --- Shared 3D Evolving Turbulence, Turbulent Froth & Tail Stretch ---
    let split_amp = smoothstep(0.03, 0.72, share);
    let warp_coord = vec3<f32>(
        across_m / max(width * 4.5, 0.75) + seed * 0.3,
        u_flow / 0.85,
        age_t * 0.80,
    );
    let swirl_x = (fall_noise3(warp_coord) - 0.5) * width * 3.0 * (0.28 + 0.72 * split_amp);
    let swirl_t = (fall_noise3(warp_coord + vec3<f32>(9.3, 4.1, 7.7)) - 0.5) * 0.15 * (0.25 + 0.75 * split_amp);

    // Multi-scale evolving 3D turbulent froth that carves ragged, lacy,
    // billowing whitewater structure onto every falling front, head and tail
    // (preventing smooth geometric ovals while keeping clear falling fronts).
    let tear_p = vec3<f32>(
        (across_m + swirl_x * 0.65) / max(width * mix(2.6, 1.35, share), 0.28) + seed * 1.4 + 5.1,
        (u_flow + swirl_t) / mix(0.38, 0.22, share),
        age_t * 1.15 + 1.9,
    );
    let tear_n = fall_fbm3(tear_p);

    let froth_mid_p = vec3<f32>(
        (across_m + swirl_x * 0.55) / max(width * 1.25, 0.22) + seed * 2.3 + 17.4,
        (u_flow + swirl_t * 1.2) / 0.22,
        age_t * 1.35 + 4.3,
    );
    let froth_mid = fall_fbm3(froth_mid_p);

    let froth_fine = fall_fbm3(vec3<f32>(
        (across_m + swirl_x * 0.35) / max(width * 0.42, 0.08) + seed * 3.7 + 29.1,
        (u_flow + swirl_t * 1.4) / 0.11,
        age_t * 1.85 + 8.7,
    ));

    // Fine photographic micro-froth and misty spray grain breaking up flat
    // white interiors and softening front rims into realistic aerated water.
    let froth_micro = fall_noise3(vec3<f32>(
        (across_m + swirl_x * 0.25) / max(width * 0.19, 0.042) + seed * 4.3 + 53.7,
        (label_a * 0.85) / max(width * (2.6 * v_stretch), 0.45),
        age_t * 2.15 + 11.2,
    ));

    // Gently stretched wisp noise applied ONLY inside trailing tails behind
    // each falling head so motion stretches tails without turning heads into lines.
    let tail_wisp = fall_fbm3(vec3<f32>(
        (across_m + swirl_x * 0.45) / max(width * 0.58, 0.12) + seed * 2.1 + 11.3,
        label_a / max(width * (5.6 * v_stretch), 0.85),
        age_t * 1.15 + 3.7,
    ));

    // --- 4-Stage Progressive Falling Water Fronts (Broad -> Clumps -> Fragments -> Spray) ---
    // Stage 1: Broad staggered aerated sheets/fronts rolling off the weir lip.
    let x_flow = across_m + swirl_x * 0.75;
    let t_flow = u_flow + swirl_t;
    let p_broad = packet_layer(
        x_flow,
        t_flow,
        2.35,
        0.50,
        0.28,
        0.062,
        seed + 3.1,
        tear_n,
        tail_wisp,
        smoothstep(0.05, 0.48, share),
    );
    // Stage 2: Torn mid-sized clumps & plunging lumps splitting inside the middle drop.
    let p_clump = packet_layer(
        across_m + swirl_x * 0.95,
        u_flow + swirl_t * 1.35,
        0.82,
        0.30,
        0.15,
        0.038,
        seed + 19.7,
        froth_mid,
        tail_wisp,
        smoothstep(0.14, 0.72, share),
    );
    // Stage 3: Shattered smaller fragments & breaking chunks in lower half.
    let p_frag = packet_layer(
        across_m + swirl_x * 1.15,
        u_flow + swirl_t * 1.65,
        0.34,
        0.18,
        0.085,
        0.024,
        seed + 47.3,
        froth_fine,
        tail_wisp,
        smoothstep(0.32, 0.88, share),
    );
    // Stage 4: Fine spray bursts & droplet clusters shattering near the foot.
    let p_spray = packet_layer(
        across_m + swirl_x * 1.25,
        u_flow + swirl_t * 1.85,
        0.16,
        0.11,
        0.048,
        0.015,
        seed + 83.9,
        froth_micro,
        tail_wisp,
        smoothstep(0.48, 0.95, share),
    );

    // Clear progression down the fall:
    // broad sheets at top -> torn clumps in middle -> shattered fragments & spray at bottom.
    let w_broad = smoothstep(-0.02, 0.10, share) * (1.0 - smoothstep(0.24, 0.64, share) * 0.86);
    let w_clump = smoothstep(0.12, 0.36, share) * (1.0 - smoothstep(0.58, 0.94, share) * 0.56);
    let w_frag = smoothstep(0.30, 0.66, share);
    let w_spray = smoothstep(0.48, 0.84, share);

    let broad_d = p_broad.x * w_broad;
    let clump_d = p_clump.x * w_clump;
    let frag_d = p_frag.x * w_frag;
    let spray_d = p_spray.x * w_spray;
    let pkt_union = saturate(
        max(max(broad_d, clump_d), max(frag_d, spray_d))
            + (broad_d * clump_d + clump_d * frag_d + frag_d * spray_d) * 0.34,
    );
    let head_peak = saturate(max(
        max(p_broad.y * w_broad, p_clump.y * w_clump),
        max(p_frag.y * w_frag, p_spray.y * w_spray * 0.9),
    ));

    // Fine sparkly droplet-cluster flecks in the shattered lower third.
    let spray_fleck = smoothstep(0.54, 0.86, froth_fine * 0.55 + froth_micro * 0.45)
        * smoothstep(0.46, 0.90, share)
        * (1.0 - collar_t);

    // Smooth glassy longitudinal flow ripples on the accelerating upstream tongue & lip.
    let q_lip = vec3<f32>(
        across_m / max(width * 0.82, 0.16) + seed * 0.9,
        label_a / max(width * 7.5, 1.1),
        age_t * 0.55 + 2.3,
    );
    let lip_flow_lines = fall_noise3(q_lip);

    // --- Continuous Edge Ropes, Thinning Strands & Wet-Rock Gaps ---
    // Keeps round 15's breaking edge ropes and clear wet-rock gaps inside
    // abs_side <= 0.85 with clean lip entry and zero interior pinholes.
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
    // Keep edge rope breakup in a physical ~1.3 m band at the banks so narrow
    // falls (Dxun) keep rich breaking ropes while wide canyon falls (Grove)
    // stay strictly inside their rock framing without cliff poke-through.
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

    // --- 3D Volumetric Normals for Tumbling Front Domes, Froth & Edge Strands ---
    let pkt_dx = p_broad.z * w_broad * 0.62 + p_clump.z * w_clump * 0.55 + p_frag.z * w_frag * 0.40 + p_spray.z * w_spray * 0.28;
    let pkt_dy = p_broad.w * w_broad * 0.68 + p_clump.w * w_clump * 0.62 + p_frag.w * w_frag * 0.44 + p_spray.w * w_spray * 0.32;
    let e_f = 0.11;
    let dn_froth_x = (fall_fbm3(froth_mid_p + vec3<f32>(e_f, 0.0, 0.0)) - froth_mid) / e_f;
    let dn_froth_y = (fall_fbm3(froth_mid_p + vec3<f32>(0.0, e_f, 0.0)) - froth_mid) / e_f;
    // Smooth cylindrical curvature on each side rope so strands catch sky & sun light.
    let dn_rope = ((fall_fbm3(q_rope + vec3<f32>(0.18, 0.0, 0.0)) - rope_main) * 0.68
        + (fall_fbm3(q_tendril + vec3<f32>(0.18, 0.0, 0.0)) - rope_tendril) * 0.32)
        / 0.18 * edge_zone * 0.85;

    let dn_across = pkt_dx * 0.48 + dn_froth_x * 0.42 + dn_rope;
    let dn_down = (pkt_dy * 0.64 + dn_froth_y * 0.28) * mix(0.35, 1.0, smoothstep(0.02, 0.30, share));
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
    let crest = 1.0 - smoothstep(-0.3, 2.2, s);
    let fall_n = normalize(normal - (t_across * dn_across + t_down * dn_down * 0.50) * streaks * 0.85);
    let lip_n = normalize(normal - t_across * d_lip * 0.30 + vec3<f32>(0.0, 0.18, 0.0));
    let n_sheet = normalize(mix(fall_n, lip_n, crest * 0.72));

    // --- Single Shared Turbulent Front Density Driving Thickness, Colour & Foam ---
    let raw_lum = dot(texel.rgb, LUMA) * f.gains[layer];
    let tex_detail = clamp((raw_lum - 0.50) * (1.0 + falls.crest.z * 0.75), -0.40, 0.40);
    let froth_tex = saturate(froth_mid * 0.42 + froth_fine * 0.34 + froth_micro * 0.14 + (0.5 + tex_detail * 0.85) * 0.10);

    // High-frequency turbulent froth carves ragged, lacy, organic foam crests
    // onto every falling front while a living turbulent water surface connects
    // the body between surges (no flat white cow-spots).
    let turbulent_front = pkt_union * (0.34 + 0.96 * froth_tex) + head_peak * (0.14 + 0.38 * froth_tex);
    let base_water_turb = (froth_mid * 0.45 + tail_wisp * 0.35 + froth_micro * 0.20) * 0.28;
    let body_density = saturate(
        0.08
            + base_water_turb
            + turbulent_front * 0.68
            + spray_fleck * 0.22,
    );

    // Physical glassy-to-aerated progression:
    // - Upstream tongue (s <= 0): clear dark glassy accelerating water, zero foam blobs
    // - Lip curve (0.1..1.8 m): broad turbulent fronts erupt organically into frothy crests
    // - Mid & lower drop: fronts tear into clumps, then shatter into spray & fragments.
    let aerate_m = clamp(height * 0.18, 1.45, 2.5);
    let lip_aeration = smoothstep(
        0.22,
        aerate_m,
        s + (turbulent_front - 0.35) * aerate_m * 0.50 + (froth_tex - 0.5) * aerate_m * 0.22,
    ) * smoothstep(0.06, 0.65, s);
    let fall_entrain = smoothstep(0.26, 0.94, share) * 0.14;
    let flow_density = mix(body_density, collar_density, collar_t * 0.90);
    let ridge = smoothstep(0.18, 0.86, flow_density + head_peak * 0.16 * froth_tex);

    // Rich lacy foam gradient (broad smoothstep 0.26..1.02) so fronts never clip
    // into flat solid white patches: tumbling head crests hit bright opaque white
    // while flanks, crevices, and stretched tails show lacy translucent mist.
    let aerate_drive = flow_density * 0.88 + head_peak * (0.14 + 0.28 * froth_tex) + fall_entrain;
    let lacy_foam = smoothstep(0.26, 1.02, aerate_drive) * (0.64 + 0.36 * smoothstep(0.18, 0.82, froth_fine * 0.6 + froth_micro * 0.4 + head_peak * 0.28));
    let sheet_foam = lacy_foam * lip_aeration
        + spray_fleck * 0.44 * smoothstep(0.45, 0.90, share);
    let tongue_glint_foam = smoothstep(0.88, 0.99, lip_flow_lines) * smoothstep(-1.0, 0.4, s) * (1.0 - lip_aeration) * 0.03;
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
    let lip_thin = mix(0.46, 1.0, smoothstep(-0.8, 2.2, s));
    let trough_thick = mix(0.24, 1.15, smoothstep(0.14, 0.84, flow_density));
    var optical_thick = mix(0.32, 1.0, round_body) * trough_thick * lip_thin * edge_thick;
    // Keep a gentle physical floor on the weir sheet so clear water over warm rock
    // still tints and darkens it naturally, while thinning cleanly at edge rims & rock seams.
    let min_weir_thick = mix(0.16, 0.04, edge_zone);
    optical_thick = min(optical_thick, max(scene_gap * 1.15, min_weir_thick));
    optical_thick = mix(optical_thick, max(optical_thick, 0.85), collar_t);

    let core_max = max(max(falls.core.r, max(falls.core.g, falls.core.b)), 0.01);
    let norm_core = falls.core.rgb / core_max;
    // Stronger red absorption relative to green/blue gives genuine cool river-water clarity.
    let absorb = (vec3<f32>(1.85, 1.45, 1.38) - norm_core * 0.72) * 2.15;
    let transmittance = exp(-absorb * optical_thick);
    // Wet rock behind flowing water is darkened and subtly cooled.
    let wet_behind = behind_lin * vec3<f32>(0.54, 0.68, 0.72);

    // --- Volumetric 3D Lighting, In-Scatter & Backlit Translucency ---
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
    let overcast_key = normalize(f.out.xyz * 0.42 + vec3<f32>(0.0, 0.90, 0.0) + f.across.xyz * 0.08);
    let key_dir = select(
        overcast_key,
        normalize(lights.sun_pos_valid.xyz - p),
        has_sun,
    );
    let sky_wrap = 0.5 + 0.5 * n_sheet.y;
    let key_wrap = saturate((dot(n_sheet, key_dir) + 0.42) / 1.42);
    let trough_ao = mix(0.64, 1.18, ridge);
    let relief = clamp((sky_wrap * 0.48 + key_wrap * 0.52) * trough_ao, 0.0, 1.0);
    // Overhead sky reflection is cool zenith sky rather than warm sunset horizon fog.
    let fog_lin = decode_22(params.fog_color.rgb);
    let fog_luma = max(dot(fog_lin, LUMA), 0.03);
    let cool_zenith = vec3<f32>(0.62, 0.80, 0.96) * fog_luma * 1.10;
    let sky = mix(fog_lin, cool_zenith, 0.68) + vec3<f32>(0.018, 0.024, 0.028);

    let cool_shadow = mix(norm_core * 0.48, vec3<f32>(0.42, 0.48, 0.50), 0.55);
    let volume_light = mix(cool_shadow, vec3<f32>(1.18, 1.19, 1.17), smoothstep(0.05, 0.90, relief));

    // Deep water volume colour without artificial cyan offset so thick water
    // stays moody and natural while thin water reveals darkened wet rock behind.
    let deep_inscatter = falls.core.rgb * mix(0.58, 1.20, smoothstep(0.18, 0.78, flow_density)) * light_level * volume_light;
    let milky_scatter = mix(deep_inscatter * 1.25, light_rgb * 0.22 * falls.body.z * volume_light, 0.30);
    let inscatter = mix(deep_inscatter, milky_scatter, smoothstep(0.40, 0.74, flow_density) * lip_aeration);

    var water_colour = inscatter;
    if has_behind {
        water_colour = wet_behind * transmittance + inscatter * (vec3<f32>(1.0) - transmittance);
    }

    // Backlit subsurface translucency: peaks right where water arches free over
    // the lip (`crest_glow`) and along thinning edge ropes/curtains, while the
    // flat riverbed upstream tongue (`s < 0`) stays dark mirror-like clear water.
    let crest_glow = smoothstep(-0.20, 0.55, s) * (1.0 - smoothstep(0.85, 3.2, s));
    let thin_glow = exp(-optical_thick * 1.75) * smoothstep(0.03, 0.22, optical_thick) * (1.0 - foam * 0.78);
    let back_dot = pow(saturate(dot(-view_dir, normalize(key_dir + n_sheet * 0.35)) * 0.5 + 0.5), 3.0);
    let trans_tint = mix(norm_core, vec3<f32>(0.76, 0.90, 0.94), 0.42 + 0.28 * lip_aeration);
    let sky_trans = sky * trans_tint * thin_glow * (0.20 + 0.52 * crest_glow + 0.48 * edge_zone) * (0.40 + 0.60 * sky_wrap);
    var sun_trans = vec3<f32>(0.0);
    if has_sun {
        let cool_sun = mix(lights.sun_color.rgb, vec3<f32>(0.78, 0.92, 0.98) * max(dot(lights.sun_color.rgb, LUMA), 0.1), 0.50);
        sun_trans = cool_sun * trans_tint * thin_glow * back_dot * (0.18 + 0.38 * crest_glow + 0.30 * edge_zone);
    }
    let translucency = (sky_trans + sun_trans) * smoothstep(0.08, 0.55, sil_cov);

    // --- Two-Lobe Glossy Reflections & Sparkling Strand Catch-Lights ---
    let ndv = clamp(dot(n_sheet, view_dir), 0.0, 1.0);
    let tube_guard = smoothstep(0.87, 0.74, abs_side) * smoothstep(0.08, 0.40, sil_cov);
    let ndv_soft = max(ndv, 0.26);
    let fresnel = (0.025 + 0.975 * pow(1.0 - ndv_soft, 4.5)) * tube_guard;
    let gloss = falls.body.w;
    let glassy = 1.0 - foam * 0.78;
    var spec = sky * fresnel * gloss * glassy * 1.10;
    let refl = reflect(-view_dir, n_sheet);
    let up_mirror = pow(saturate(refl.y), 1.8);
    let sharp_mirror = pow(saturate(refl.y), 6.0);
    spec += sky * (crest * 0.68 + 0.14 + edge_zone * 0.32) * gloss * glassy
        * ((0.22 + 0.78 * fresnel) * up_mirror * 0.34 + sharp_mirror * 0.26) * tube_guard;
    // Catch-lights on curved edge strands catching overhead sky & key light.
    let strand_glint = pow(saturate(dot(n_sheet, key_dir)), 5.0) * edge_zone * (1.0 - foam * 0.5) * smoothstep(0.12, 0.55, sil_cov);
    spec += (sky * 0.75 + vec3<f32>(0.14, 0.17, 0.18)) * strand_glint * gloss * 0.45;
    if has_sun {
        let sun_col = mix(lights.sun_color.rgb, vec3<f32>(0.90, 0.95, 1.0) * max(dot(lights.sun_color.rgb, LUMA), 0.1), 0.35);
        let rough_sharp = mix(0.14, 0.055, gloss * glassy);
        let rough_broad = mix(0.36, 0.18, gloss * glassy);
        let sun_spec = ggx_spec(n_sheet, view_dir, key_dir, rough_sharp, vec3<f32>(0.03)) * (0.45 + 0.65 * crest + 0.45 * edge_zone) * 0.32
            + ggx_spec(n_sheet, view_dir, key_dir, rough_broad, vec3<f32>(0.03)) * 0.24;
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

    // Crisp aerated whitewater foam with internal frothy micro-texture and
    // luminous brightness right on the tumbling leading heads of falling fronts.
    let foam_base = light_rgb * (0.28 + 0.14 * clamp(raw_lum, 0.0, 1.2));
    let foam_contrast = clamp(0.72 + 0.34 * ridge + 0.28 * (froth_fine * 0.6 + froth_micro * 0.4 - 0.46) + 0.18 * head_peak, 0.58, 1.38);
    let foam_col = foam_base * falls.body.z * volume_light * foam_contrast;

    var colour = mix(water_colour + translucency + spec, foam_col + spec * 0.30, foam);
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
