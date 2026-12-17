// The falls' sheets, and the foam and rings where they land
// (`water_falls.rs`). It is split out of the main surface shader,
// `odyssey.wesl`, which imports `fall_sheet` for a fall's layer
// (`FALL_SHEET`), and `odyssey_water.wesl`, which imports `foot_foam` for
// the water the falls land in (`FALL_FEET`).
//
// Each layer flows smoothly down its closed 3D body along a continuous
// time-of-flight coordinate with no phase resets or jumps, blurred lightly
// along its velocity so fast water stays silky at 30 fps. The inner core
// reads as deep translucent water while the outer curtain carries sculpted
// aerated plumes that flare into a churning white-water surge collar at the
// foot.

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
        return vec2<f32>(v0, s / v0);
    }
    let height = max(f.top.w, 0.1);
    let s_drop = min(s, height);
    let v_drop = sqrt(v0 * v0 + 2.0 * g * s_drop);
    let t_drop = select(s_drop / v0, (v_drop - v0) / g, g > 1e-3);
    if s <= height {
        return vec2<f32>(v_drop, t_drop);
    }
    // Past the impact line, water turns outward across the surge collar at
    // a steadier foaming speed.
    let v_collar = max(v_drop * 0.58, v0);
    return vec2<f32>(v_collar, t_drop + (s - height) / v_collar);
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

// Layer `FALL_LAYER`'s texel at `p`: continuous time-of-flight flow with no
// phase swaps, no resets, gentle per-column phase offset, and 3-tap shutter
// motion blur along the exact flow velocity so 30 fps motion reads silky.
fn fall_flow_texel(p: vec3<f32>, fixed: vec2<f32>, scrolled: vec4<f32>) -> vec4<f32> {
    let index = fall_at(p);
    if index >= MAX_FALLS {
        return scrolled;
    }
    let f = falls.falls[min(index, MAX_FALLS - 1u)];
    let layer = min(u32(constants::FALL_LAYER), 3u);
    let per_m = f.flow[layer];
    if abs(per_m) <= 1e-4 {
        return scrolled;
    }
    let s = fall_arc_s(f, layer, p, fixed.y);
    let flight_t = parcel(f, layer, s).y;
    let v_ref = parcel_v_ref(f, layer);
    let across_m = dot(p - sheet_middle(f, p.y), f.across.xyz);
    let col_shift = (fall_noise(vec2<f32>(across_m * 0.42 + f32(layer) * 5.7, 0.5)) - 0.5) * 0.32;
    let t_flow = globals.time - flight_t + col_shift;
    let v_base = per_m * v_ref * t_flow;
    let dv = per_m * v_ref * 0.013;
    let s0 = textureSampleBias(base_texture, base_sampler, vec2<f32>(fixed.x, v_base - dv), view.mip_bias);
    let s1 = textureSampleBias(base_texture, base_sampler, vec2<f32>(fixed.x, v_base), view.mip_bias);
    let s2 = textureSampleBias(base_texture, base_sampler, vec2<f32>(fixed.x, v_base + dv), view.mip_bias);
    return s0 * 0.25 + s1 * 0.5 + s2 * 0.25;
}

// How far (metres) layer `layer` of fall `f` (number `index`) stands out
// from its base mesh at `p` and arc length `s`.
fn fall_push_at(f: FallGpu, index: u32, layer: u32, p: vec3<f32>, s: f32) -> f32 {
    let layers = max(layers_of(f), 1u);
    let height = max(f.top.w, 0.1);
    let share = clamp(s / height, 0.0, 1.0);
    let across_m = dot(p - sheet_middle(f, p.y), f.across.xyz);
    let side = clamp(across_m / max(f.across.w, 0.1), -1.0, 1.0);
    let round = sqrt(saturate(1.0 - side * side));
    let outer = f32(layers - 1u - min(layer, layers - 1u)) / f32(max(layers - 1u, 1u));
    let v_ref = parcel_v_ref(f, layer);
    let flight_t = parcel(f, layer, s).y;
    let label = (flight_t - globals.time) * v_ref;
    let seed = f32(index) * 31.1 + f32(layer) * 5.3;
    let stand = mix(falls.bend.x, falls.bend.y, share) * outer * round;
    let crest = falls.crest.x * exp(-pow((max(s, 0.0) - 0.8) / 0.7, 2.0)) * round;
    let size = max(falls.bend.w, 0.2);
    // Tumbling 3D water billows ride down continuously with the flow and
    // swell into turbulent boiling heave on the foot collar.
    let billow = fall_fbm(vec2<f32>(across_m / size + seed, label / (size * 2.1)));
    let detail = fall_noise(vec2<f32>(across_m / (size * 0.45) - seed, label / (size * 1.1)));
    let collar = smoothstep(height - 0.8, height + 0.6, s);
    let amp = falls.bend.z * mix(0.28, 1.0, share) * mix(0.45, 1.0, outer) * mix(1.0, 1.35, collar);
    let lumps = ((billow * 0.72 + detail * 0.28) - 0.5) * 2.0 * amp;
    // Taper displacement to zero at the back of the upstream tongue so it
    // joins the water above cleanly.
    let upstream = smoothstep(-0.9, 0.2, s);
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
    // Tangent basis on the curved 3D body (front, sides, weir lip and foot collar).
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

// A fall's layer: its colour (linear when `linear_output`) and alpha, from
// its texel `texel`, the colour `lit` the main shader gave it, and its
// displaced 3D normal. An alpha below 0 leaves the surface as the main
// shader drew it.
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
    let height = max(f.top.w, 0.1);
@if(VERTEX_UVS_A) {
    let s = fall_arc_s(f, layer, p, in.uv.y);
} @else {
    let s = f.top.y - p.y;
}
    let share = clamp(s / height, 0.0, 1.0);
    let across_m = dot(p - sheet_middle(f, p.y), f.across.xyz);
    let side = clamp(across_m / max(f.across.w, 0.1), -1.35, 1.35);

    // Continuous time-of-flight label locked to the texture and vertex billows.
    let v_ref = parcel_v_ref(f, layer);
    let col_shift = (fall_noise(vec2<f32>(across_m * 0.42 + f32(layer) * 5.7, 0.5)) - 0.5) * 0.32;
    let flight_t = parcel(f, layer, s).y;
    let label = (flight_t - globals.time - col_shift) * v_ref;

    // Detect the flared horizontal white-water surge collar at the foot of the
    // outer curtain.
    let landing = f.foot.xyz + f.out.xyz * f.out.w;
    let out_from_foot = dot(p - landing, f.out.xyz);
    let collar_reach = max(2.2 * clamp(f.across.w / 4.5, 0.75, 1.25), 1.4);
    let near_water = 1.0 - smoothstep(-0.15, 0.65, p.y - f.foot.w);
    let collar_out = clamp((out_from_foot + 0.15) / collar_reach, 0.0, 1.0);
    let collar_t = select(near_water * smoothstep(0.0, 0.38, collar_out + near_water * 0.35), 0.0, is_core);
    let collar_edge = select(near_water * smoothstep(0.18, 1.0, collar_out), 0.0, is_core);

    let width = max(falls.sheet.y, 0.02);
    let seed = f32(layer) * 13.7 + f32(index) * 31.1;
    let q = vec2<f32>(across_m / width, label / (width * 6.5)) + vec2<f32>(seed, 0.0);
    let n = fall_fbm(q);
    let fine = fall_fbm(q * vec2<f32>(2.6, 1.25) + vec2<f32>(5.3, 2.7));
    // Crisp high-frequency vertical liquid filaments so close views stay silky
    // and streaked rather than soft or blocky.
    let micro = fall_noise(vec2<f32>(across_m / max(width * 0.30, 0.05), label / (width * 4.5)) + vec2<f32>(seed * 1.7, 3.1));

    // Detailed streak normals on top of the displaced 3D mesh normal.
    let e = 0.28;
    let dn_across = (fall_fbm(q + vec2<f32>(e, 0.0)) - n) / e;
    let dn_down = (fall_fbm(q + vec2<f32>(0.0, e)) - n) / e;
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
    var n_sheet = normalize(normal - (t_across * dn_across + t_down * dn_down * 0.42) * streaks * 0.80);
    // Smooth glassy water curving over the weir lip.
    let crest = 1.0 - smoothstep(-0.2, 2.2, s);
    n_sheet = normalize(mix(n_sheet, normalize(normal + vec3<f32>(0.0, 0.22, 0.0)), crest * 0.4));

    // Creamy, turbulent frothy white water for the foot surge collar (driven
    // by warped multi-scale froth instead of sharp Voronoi wireframe lines).
    let collar_cell = max(falls.feet.z * 1.05, 0.26);
    let collar_uv = vec2<f32>(across_m, label * 0.65) / collar_cell;
    let collar_warp = vec2<f32>(
        fall_fbm(collar_uv * 0.35 + vec2<f32>(1.3, 4.1)),
        fall_fbm(collar_uv * 0.35 + vec2<f32>(6.7, 2.9)),
    ) - 0.5;
    let warped = collar_uv + collar_warp * 1.6;
    let cchurn = fall_fbm(warped * 0.65);
    let cfroth = fall_fbm(warped * 1.9 + vec2<f32>(3.7, -2.1));
    let csoft_web = smoothstep(0.35, 0.95, foam_web(warped * 0.85).x);
    let collar_foam = saturate(0.46 + 0.36 * cchurn + 0.28 * cfroth + 0.14 * csoft_web);

    // Sculpted foam density: crisp vertical aerated filaments over translucent
    // troughs, avoiding both uniform white wash and spotty dark blotches.
    let lum = dot(texel.rgb, LUMA) * f.gains[layer];
    let streaky = min(falls.sheet.x, 1.0);
    let ridge = smoothstep(0.26, 0.78, n * 0.50 + fine * 0.32 + micro * 0.18);
    let aerated = smoothstep(0.38, 0.84, fine * 0.65 + micro * 0.35) * mix(0.12, 0.40, share) * streaky;
    var foam = clamp(
        smoothstep(0.20, 0.84, lum) * mix(0.80, 1.14, ridge) + aerated,
        0.0,
        1.0,
    ) * (1.0 - crest * 0.34);
    if is_core {
        // The inner core stays slightly darker and more glassy-translucent so
        // the outer rushing plumes read with clear depth in front of it.
        foam *= 0.52;
    } else {
        foam = mix(foam, collar_foam, collar_t * 0.88);
    }

    // Organic edges: frayed outer sides, wandering upstream tongue, and
    // frothy turbulent dissolution around the outer foot collar.
    let torn = max(falls.sheet.w, 0.01);
    let outline = fall_fbm(vec2<f32>(sign(side) * 7.0 + seed + 3.0, label / 2.2));
    let strand = fall_fbm(vec2<f32>(across_m / 0.22, label / 2.2) + vec2<f32>(seed + 3.0, 11.0));
    var edge = 1.08 - abs(side);
    if is_core {
        edge -= torn * 0.6;
    }
    let cut = edge - (1.0 - outline) * torn * (0.7 + 0.9 * share);
    var shape = smoothstep(0.0, torn * 0.65, cut);
    shape *= mix(smoothstep(0.22, 0.58, strand), 1.0, smoothstep(0.0, torn, cut));

    // Upstream tongue smoothly blends into the river/stream behind the lip.
    let upstream = dot(f.top.xyz - p, f.out.xyz);
    shape *= 1.0 - smoothstep(0.05, 0.95, upstream + (strand - 0.5) * 0.55);

    // Outer curtain opens subtly in elongated vertical channels to show the
    // slower, deeper inner core moving behind it for true layered 3D parallax.
    if !is_core {
        let rope = fall_fbm(vec2<f32>(across_m / 0.38 + seed * 3.0, label / 11.5));
        let gaps = falls.crest.y * smoothstep(0.18, 0.85, share) * (1.0 - collar_t);
        shape *= mix(1.0, smoothstep(0.14, 0.48, rope), gaps);
    }

    // Outer edge of the foot surge collar breaks apart into frothy turbulent
    // tongues and melts seamlessly into the pool's boiling foot_foam. The
    // submerged inner core fades smoothly below the waterline so its bottom
    // edge never draws a straight line through clear pool water.
    if is_core {
        shape *= smoothstep(-0.55, -0.05, p.y - f.foot.w);
    } else if collar_edge > 0.001 {
        let froth_mask = saturate(cchurn * 0.58 + cfroth * 0.34 + csoft_web * 0.18);
        let threshold = smoothstep(0.0, 1.0, collar_edge) * 0.88;
        shape *= smoothstep(threshold - 0.18, threshold + 0.18, froth_mask) * (1.0 - smoothstep(0.80, 1.0, collar_edge));
    }

    // Soft intersection fade where the body meets rock, cliffs or pillars.
@if(DEPTH_PREPASS) {
    let tex_max = vec2<i32>(textureDimensions(depth_prepass_texture)) - vec2<i32>(1);
    let behind = textureLoad(depth_prepass_texture, clamp(vec2<i32>(in.position.xy), vec2<i32>(0), tex_max), 0i);
    if behind > 1e-6 {
        let fade_m = mix(0.24, 0.36, collar_t);
        shape *= smoothstep(0.0, fade_m, view_distance(behind) - view_distance(in.position.z));
    }
}

    // --- True 3D Volumetric Lighting ---
    var lit_lin = lit;
    if !linear_output {
        lit_lin = decode_22(lit);
    }
    let texel_lin = decode_22(max(texel.rgb, vec3<f32>(0.02)));
    let light_level = dot(lit_lin, LUMA) / max(dot(texel_lin, LUMA), 0.02);

    // Directional sun/key + hemispherical sky wrap + smooth sculptural relief
    // across curved columns and tumbling 3D billows.
    let has_sun = lights.sun_pos_valid.w > 0.5;
    let key_dir = select(
        normalize(vec3<f32>(0.28, 0.85, 0.44)),
        normalize(lights.sun_pos_valid.xyz - p),
        has_sun,
    );
    let sky_wrap = 0.5 + 0.5 * n_sheet.y;
    let key_wrap = saturate((dot(n_sheet, key_dir) + 0.45) / 1.45);
    let trough_ao = mix(0.84, 1.08, ridge);
    let relief = clamp((sky_wrap * 0.52 + key_wrap * 0.48) * trough_ao, 0.0, 1.0);
    // Cool jade/aqua self-shadow in crevices and undersides, clean bright light on crests.
    let cool_shadow = mix(normalize(falls.core.rgb + vec3<f32>(0.08, 0.13, 0.14)) * 0.72, vec3<f32>(0.58, 0.66, 0.68), 0.55);
    let volume_light = mix(cool_shadow, vec3<f32>(1.13, 1.14, 1.12), smoothstep(0.08, 0.90, relief));

    let contrast = clamp(1.0 + (lum - 0.48) / 0.48 * falls.crest.z, 0.60, 1.42);
    let foam_col = lit_lin * falls.body.z * volume_light * mix(0.88, 1.12, ridge) * contrast;

    // Glossy Fresnel reflections of sky and sun + translucent aqua glow.
    let ndv = clamp(dot(n_sheet, view_dir), 0.0, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - ndv, 4.5);
    let sky = decode_22(params.fog_color.rgb) * 0.95 + vec3<f32>(0.025);
    let gloss = falls.body.w;
    var spec = sky * fresnel * gloss * (1.0 - foam * 0.62);
    let up_mirror = pow(saturate(reflect(-view_dir, n_sheet).y), 1.4);
    spec += sky * (crest * 0.80 + 0.15) * gloss * (0.2 + 0.8 * fresnel) * up_mirror * 1.25;
    if has_sun {
        let sun_col = lights.sun_color.rgb;
        let rough = mix(0.38, 0.10, gloss * (1.0 - foam * 0.6));
        spec += sun_col * ggx_spec(n_sheet, view_dir, key_dir, rough, vec3<f32>(0.03)) * (0.45 + 0.55 * crest) * 0.38;
    }
    if lights.flash_at.w > 0.0 {
        let to_flash = lights.flash_at.xyz - p;
        let d = length(to_flash);
        let falloff = saturate(1.0 - d / lights.flash_at.w);
        let flash_col = decode_22(lights.flash_colour.rgb) * falloff * falloff;
        spec += flash_col * ggx_spec(n_sheet, view_dir, to_flash / max(d, 1e-3), mix(0.42, 0.12, gloss), vec3<f32>(0.02)) * 0.6;
        spec += flash_col * foam * 0.35;
    }
    // Subtle translucent subsurface aqua scatter through thinner water & curved lip.
    let sss = falls.core.rgb * light_level * (0.50 + 0.60 * key_wrap) * (1.0 - foam * 0.68) * (0.30 + 0.60 * crest + 0.30 * (1.0 - ndv));

    var colour = vec3<f32>(0.0);
    var alpha = 0.0;
    if is_core {
        // Deep, glossy translucent water core that anchors the fall's volume
        // behind the rushing outer white plumes.
        var behind = falls.core.rgb * light_level * 0.78;
@if(VIEW_TRANSMISSION_TEXTURE) {
        let size = vec2<f32>(textureDimensions(view_transmission_texture));
        let at = (in.position.xy - view.viewport.xy) / view.viewport.zw;
        let side_damp = smoothstep(0.96, 0.62, abs(side));
        let bend = (vec2<f32>(dn_across, dn_down) * streaks + vec2<f32>(side * 0.18, 0.0)) * falls.body.x * side_damp;
        let uv = clamp(at + bend, vec2<f32>(0.002), vec2<f32>(0.998)) * view.viewport.zw / size;
        behind = textureSampleLevel(view_transmission_texture, view_transmission_sampler, uv, 0.0).rgb;
}
        let water_tint = falls.core.rgb * light_level * volume_light;
        let core_body = mix(behind * 0.68, water_tint, falls.body.y) + sss * 0.45;
        colour = mix(core_body + spec, foam_col + spec * 0.45, foam);
        alpha = shape * clamp(0.84 + foam * 0.16, 0.0, 1.0);
    } else {
        // Outer curtain: bright sculpted foam plumes over translucent rushing water.
        let water_body = falls.core.rgb * light_level * volume_light + sss;
        let body_a = max(falls.core.w, 0.24) * texel.a * (1.0 - foam) * mix(0.68, 1.0, crest);
        let foam_a = clamp(foam * mix(texel.a * 1.25, 1.0, collar_t * 0.78), 0.0, 1.0);
        colour = mix(water_body + spec, foam_col + spec * 0.5, foam_a / max(foam_a + body_a, 1e-4));
        alpha = clamp(foam_a + body_a, 0.0, 1.0) * shape;
    }
    // Keep a gentle shaded share of KOTOR's original texture so each planet
    // stays immediately recognisable without flattening the 3D shading.
    colour = mix(colour, lit_lin * volume_light, falls.crest.w * (1.0 - collar_t * 0.7));
    if !linear_output {
        colour = pow(max(colour, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(colour, clamp(alpha, 0.0, 1.0));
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
        // Subtle upward hydraulic-jump mound right at the plunging impact.
        let mound = exp(-(r * r) / max(reach * reach * 0.16, 0.4)) * 0.45;
        h += falls.heave.x * (near * boil * 1.55 + mound) + falls.heave.w * rings;
    }
    return h;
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
        // Heavily warped irregular impact apron so white water surges outward
        // in organic lobes and breaks into frothy tongues, never a straight bar.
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
        // Agitated outward-spreading rings from the impact.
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
