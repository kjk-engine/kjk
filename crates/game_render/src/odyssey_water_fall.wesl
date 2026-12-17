// The falls' sheets, and the foam and rings where they land
// (`water_falls.rs`). It is split out of the main surface shader,
// `odyssey.wesl`, which imports `fall_sheet` for a fall's layer
// (`FALL_SHEET`), and `odyssey_water.wesl`, which imports `foot_foam` for
// the water the falls land in (`FALL_FEET`).
//
// A layer keeps its original texture, but it runs down at the speed of
// falling water (`fall_flow_uv`): slow at the lip and faster the lower it
// is, as gravity pulls it, so the texture stretches into streaks as it
// falls. Over it the sheet gets streaks that run at the same speed, normals
// bent by those streaks and rounded like a thick sheet, torn sides, ropes
// that tear apart in the outer layers, and for the innermost layer a clear
// core that bends the rock seen through it.
//
// The sheet's mesh is split fine under Enhanced lighting, and its vertices
// move (`fall_body.wesl`, `fall_bend`): the outer layers stand out from the
// core more the lower they are, the crest bulges over the lip, and lumps of
// water ride down with the flow. The water round a fall's foot heaves
// (`foot_bend`) with domes that boil up and with rings that run outward.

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
    // texture's light and dark are stretched about its mean.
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

@if(FALL_SHEET) {
// The fall whose sheet `p` lies on, or MAX_FALLS for none.
// The middle of fall `f`'s sheet at height `y`: on the line from the middle
// of its top to the middle of its foot, carried on below the foot. A sheet
// that leans or runs aslant then keeps its sides where they are.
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
        if a < 4.0 && below > -4.0 && below < f.top.w + 6.0 {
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

// A parcel of layer `layer`'s water that has fallen `below` metres from
// the lip: x its speed (metres a second), y the seconds it took. It leaves
// the lip at the layer's lip speed and speeds up as gravity pulls it.
fn parcel(f: FallGpu, layer: u32, below: f32) -> vec2<f32> {
    let v0 = max(f.lips[layer], 0.3);
    let g = 9.81 * falls.sheet.z;
    let speed = sqrt(v0 * v0 + 2.0 * g * max(below, 0.0));
    return vec2<f32>(speed, select(below / v0, (speed - v0) / g, g > 1e-3));
}

// How long (seconds) one copy of a sheet's texture rides the flow before it
// starts again (`fall_flow_texel`), and the share of a ride over which it
// fades in and out.
const SHEET_RIDE_S: f32 = 1.0;
const SHEET_FADE: f32 = 0.3;

// Layer `FALL_LAYER`'s texel at `p`, given its UV without the scroll
// (`fixed`) and the texel the original's scroll gives (`scrolled`, kept on
// no fall). The texture runs down at the speed a parcel of water has at
// `p` (`parcel`): slow at the lip and faster the lower it is. A texture
// moved at a speed that grows down the sheet would stretch into streaks,
// and a streak that runs along its own length looks still. So, as a flow
// map does, two copies of the texture each ride the local speed for
// `SHEET_RIDE_S` and start again further along, half a ride apart. Each
// shows alone for most of its ride and fades over `SHEET_FADE` of it, so
// the texture keeps its own clumps: two copies blended for long would
// smear them into one another.
fn fall_flow_texel(p: vec3<f32>, fixed: vec2<f32>, scrolled: vec4<f32>) -> vec4<f32> {
    let index = fall_at(p);
    if index >= MAX_FALLS {
        return scrolled;
    }
    let f = falls.falls[min(index, MAX_FALLS - 1u)];
    let layer = min(u32(constants::FALL_LAYER), 3u);
    let per_m = f.flow[layer];
    if per_m == 0.0 {
        return scrolled;
    }
    let below = clamp(f.top.y - p.y, 0.0, max(f.top.w, 0.1) + 2.0);
    let speed = parcel(f, layer, below).x;
    let t = globals.time / SHEET_RIDE_S + f32(layer) * 0.17;
    // The first copy's share: whole for most of its ride, and crossing to
    // the second around the moment it starts again.
    let ride_a = fract(t);
    let to_end = min(ride_a, 1.0 - ride_a);
    let w = smoothstep(0.0, SHEET_FADE * 0.5, to_end);
    var sum = vec4<f32>(0.0);
    for (var k = 0u; k < 2u; k++) {
        let cycle = t + f32(k) * 0.5;
        let ride = fract(cycle);
        let jump = fract(0.61 * floor(cycle) + f32(k) * 0.29);
        let uv = vec2<f32>(fixed.x, fixed.y + jump + per_m * speed * ride * SHEET_RIDE_S);
        let weight = select(1.0 - w, w, k == 0u);
        sum += textureSampleBias(base_texture, base_sampler, uv, view.mip_bias) * weight;
    }
    return sum;
}

// How far (metres) layer `layer` of fall `f` (number `index`) stands out
// from where its mesh puts it at `p`.
fn fall_push(f: FallGpu, index: u32, layer: u32, p: vec3<f32>) -> f32 {
    let layers = max(layers_of(f), 1u);
    let height = max(f.top.w, 0.1);
    let below = clamp(f.top.y - p.y, 0.0, height + 2.0);
    let share = clamp(below / height, 0.0, 1.0);
    let across_m = dot(p - sheet_middle(f, p.y), f.across.xyz);
    let side = clamp(across_m / max(f.across.w, 0.1), -1.0, 1.0);
    let round = sqrt(saturate(1.0 - side * side));
    // 1 for the outermost layer, 0 for the core.
    let outer = f32(layers - 1u - min(layer, layers - 1u)) / f32(max(layers - 1u, 1u));
    let v0 = max(f.lips[layer], 0.3);
    let label = (parcel(f, layer, below).y - globals.time) * v0;
    let seed = f32(index) * 31.1 + f32(layer) * 5.3;
    // The sheet thickens as it falls: its outer layers stand out more.
    let stand = mix(falls.bend.x, falls.bend.y, share) * outer * round;
    // The crest bulges over the lip before it drops.
    let crest = falls.crest.x * exp(-pow((below - 0.8) / 0.7, 2.0)) * round;
    // Lumps of water ride down with the flow, stretched as it speeds up,
    // and grow as the sheet breaks up lower down.
    let size = max(falls.bend.w, 0.2);
    let lumps = (fall_fbm(vec2<f32>(across_m / size + seed, label / (size * 1.8))) - 0.5) * 2.0
        * falls.bend.z * mix(0.2, 1.0, share) * mix(0.5, 1.0, outer);
    return stand + crest + lumps;
}

struct FallBend {
    at: vec3<f32>,
    normal: vec3<f32>,
}

// Where a vertex of layer `FALL_LAYER` at `p` with normal `n` (both in the
// world) is drawn, and its normal there.
fn fall_bend(p: vec3<f32>, n: vec3<f32>) -> FallBend {
    let index = fall_at(p);
    if index >= MAX_FALLS {
        return FallBend(p, n);
    }
    let f = falls.falls[min(index, MAX_FALLS - 1u)];
    let layer = min(u32(constants::FALL_LAYER), 3u);
    let h = fall_push(f, index, layer, p);
    let e = 0.25;
    let to_foot = f.foot.xyz - f.top.xyz;
    let down = select(vec3<f32>(0.0, -1.0, 0.0), normalize(to_foot), dot(to_foot, to_foot) > 0.01);
    let h_across = fall_push(f, index, layer, p + f.across.xyz * e);
    let h_down = fall_push(f, index, layer, p + down * e);
    // The fall's body is a closed tube: it swells and shrinks along its own
    // normal, outward from its middle.
    let way = select(f.out.xyz, normalize(n), dot(n, n) > 1e-6);
    let bent = normalize(way - (f.across.xyz * ((h_across - h) / e) + down * ((h_down - h) / e)));
    return FallBend(p + way * h, select(bent, -bent, dot(bent, way) < 0.0));
}

// A fall's layer: its colour (linear when `linear_output`) and alpha, from
// its texel `texel`, the colour `lit` the main shader gave it, and its
// normal. An alpha below 0 leaves the surface as the main shader drew it.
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
    // Every layer is now drawn as a closed body of its own
    // (`kjk_game::falls::body_mesh`), the core inside the outer layer. A
    // core drawn as clear water would show the dark rock it bends through
    // the outer layer's water, so it is drawn as water too.
    let is_core = false && layer + 1u >= layers;
    let v0 = max(f.lips[layer], 0.3);
    let height = max(f.top.w, 0.1);
    let below = clamp(f.top.y - p.y, 0.0, height + 2.0);
    let share = clamp(below / height, 0.0, 1.0);
    let across_m = dot(p - sheet_middle(f, p.y), f.across.xyz);
    let side = clamp(across_m / max(f.across.w, 0.1), -1.2, 1.2);

    // A parcel of water reaches `below` metres after `fallen` seconds,
    // speeding up as gravity pulls it. `label` names the parcel, so a
    // pattern drawn on it runs down the sheet and stretches as the water
    // speeds up.
    let fallen = parcel(f, layer, below).y;
    let label = (fallen - globals.time) * v0;
    let width = max(falls.sheet.y, 0.02);
    let seed = f32(layer) * 13.7 + f32(index) * 31.1;
    let q = vec2<f32>(across_m / width, label / (width * 5.0)) + vec2<f32>(seed, 0.0);
    let n = fall_fbm(q);
    // The streaks' slopes, across and down the sheet.
    let e = 0.35;
    let dn_across = (fall_fbm(q + vec2<f32>(e, 0.0)) - n) / e;
    let dn_down = (fall_fbm(q + vec2<f32>(0.0, e)) - n) / e;
    var down = normalize(cross(normal, f.across.xyz));
    if down.y > 0.0 {
        down = -down;
    }
    let streaks = falls.sheet.x;
    var n_sheet = normalize(normal - (f.across.xyz * dn_across + down * dn_down * 0.35) * streaks);
    // A thick sheet's surface is rounded: it turns outward at its sides
    // and up toward the sky, so it catches the light like a body of water
    // and not a flat card.
    n_sheet = normalize(n_sheet + f.across.xyz * side * 0.45 + f.out.xyz * 0.25 + vec3<f32>(0.0, 0.2, 0.0));
    // The crest: over its first 2.5 m the water bends over the lip as one
    // smooth, glassy body before it breaks up.
    let crest = 1.0 - smoothstep(0.0, 2.5, below);
    n_sheet = normalize(mix(n_sheet, normalize(normal + f.out.xyz * 0.6 + vec3<f32>(0.0, 0.9 * (1.0 - share), 0.0)), crest * 0.7));

    // White water: the original texture's streaks, broken by the running
    // pattern, and more aerated the lower the water is.
    let lum = dot(texel.rgb, LUMA) * f.gains[layer];
    let fine = fall_fbm(q * vec2<f32>(2.3, 0.9) + vec2<f32>(5.0, 2.0));
    // The running pattern's own streaks weigh as much as `streaks` asks, so
    // a sheet can keep the original texture's clumps.
    let streaky = min(falls.sheet.x, 1.0);
    let aerated = smoothstep(0.45, 0.85, fine) * mix(0.15, 0.6, share) * streaky;
    let foam = clamp(smoothstep(0.18, 0.8, lum) * mix(1.0 - 0.3 * streaky, 1.0 + 0.3 * streaky, n) + aerated, 0.0, 1.0) * (1.0 - crest * 0.3);

    // Torn sides and a soft lip. The torn line wanders only as the water
    // runs down, so the sheet thins from its edge inward and never has a
    // hole inside its edge. Strands about 0.18 m across and 1.6 m long break
    // up only the outer band. The clear core lies inside the white water, so
    // a torn side ends in white strands.
    let torn = max(falls.sheet.w, 0.01);
    let outline = fall_fbm(vec2<f32>(sign(side) * 7.0 + seed + 3.0, label / 1.6));
    let strand = fall_fbm(vec2<f32>(across_m / 0.18, label / 1.6) + vec2<f32>(seed + 3.0, 11.0));
    var edge = 1.0 - abs(side);
    if is_core {
        edge -= torn * 0.9;
    }
    let cut = edge - (1.0 - outline) * torn * (0.8 + share);
    var shape = smoothstep(0.0, torn * 0.6, cut);
    shape *= mix(smoothstep(0.25, 0.6, strand), 1.0, smoothstep(0.0, torn, cut));
    // Behind the lip the body reaches back over the water above it, and
    // fades out along a line that wanders, between 0.1 m and 0.9 m back.
    let upstream = dot(f.top.xyz - p, f.out.xyz);
    shape *= 1.0 - smoothstep(0.1, 0.9, upstream + (strand - 0.5) * 0.6);
    // The outer layers tear into ropes of water lower down, with gaps that
    // show the core behind them.
    if !is_core {
        let rope = fall_fbm(vec2<f32>(across_m / 0.45 + seed * 3.0, label / 7.0));
        let gaps = falls.crest.y * smoothstep(0.15, 0.9, share);
        shape *= mix(1.0, smoothstep(0.32, 0.58, rope), gaps);
    }
    // The sheet fades out over its last 0.6 m above the water it lands in,
    // where the white water and the foam on the pool take over.
    // Its line on the water wanders by about 0.5 m, so it is never straight.
    let waterline = fall_fbm(vec2<f32>(across_m / 0.7 + seed, globals.time * 0.7)) - 0.5;
    shape *= smoothstep(0.0, 0.6, p.y - f.foot.w + waterline * 0.9 - 0.15);
    // The body's silhouette: where its surface turns away from the eye it
    // thins out, along a line that wanders with the water, so no edge of it
    // is a straight cut.
    let facing = abs(dot(normal, view_dir));
    let fray = fall_fbm(vec2<f32>(across_m / 0.3 + seed * 2.0, label / 1.2)) - 0.5;
    shape *= smoothstep(0.02, 0.32, facing + fray * 0.35);
    // Where it meets rock or ground in front of or behind it, it fades out
    // over 0.2 m, so it never shows the line where it passes into them.
@if(DEPTH_PREPASS) {
    let tex_max = vec2<i32>(textureDimensions(depth_prepass_texture)) - vec2<i32>(1);
    let behind = textureLoad(depth_prepass_texture, clamp(vec2<i32>(in.position.xy), vec2<i32>(0), tex_max), 0i);
    if behind > 1e-6 {
        shape *= smoothstep(0.0, 0.2, view_distance(behind) - view_distance(in.position.z));
    }
}

    var lit_lin = lit;
    if !linear_output {
        lit_lin = decode_22(lit);
    }
    let texel_lin = decode_22(max(texel.rgb, vec3<f32>(0.02)));
    // The light that reaches the sheet, as its texture's colour lit.
    let light_level = dot(lit_lin, LUMA) / max(dot(texel_lin, LUMA), 0.02);
    // The texture's own light and dark, stretched by `crest.z` about its
    // mean, so the water's motion shows in moving clumps and gaps.
    let contrast = clamp(1.0 + (lum - 0.45) / 0.45 * falls.crest.z, 0.45, 1.6);
    let foam_col = lit_lin * falls.body.z * mix(1.0 - 0.15 * streaky, 1.0 + 0.15 * streaky, n) * contrast;

    // The sky's light on the glossy water, faint under Dxun's storm: the
    // area's fog colour stands in for the sky.
    let ndv = clamp(dot(n_sheet, view_dir), 0.0, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - ndv, 5.0);
    let sky = decode_22(params.fog_color.rgb) * 0.9 + vec3<f32>(0.02);
    let gloss = falls.body.w;
    var spec = sky * fresnel * gloss * (1.0 - foam * 0.7);
    // The glassy crest mirrors the storm sky above it.
    let up_mirror = pow(saturate(reflect(-view_dir, n_sheet).y), 1.5);
    spec += sky * crest * gloss * (0.25 + 0.75 * fresnel) * up_mirror * 1.6;
    if lights.flash_at.w > 0.0 {
        let to_flash = lights.flash_at.xyz - p;
        let d = length(to_flash);
        let falloff = saturate(1.0 - d / lights.flash_at.w);
        let flash_col = decode_22(lights.flash_colour.rgb) * falloff * falloff;
        spec += flash_col * ggx_spec(n_sheet, view_dir, to_flash / max(d, 1e-3), mix(0.45, 0.12, gloss), vec3<f32>(0.02)) * 0.6;
        spec += flash_col * foam * 0.35;
    }

    // Where the sheet has little foam it shows as clear water tinted by the
    // core's colour, as opaque as `core.w` times its texture.
    let body = falls.core.w * texel.a * (1.0 - foam);
    let foam_alpha = clamp(foam * texel.a * 1.4, 0.0, 1.0);
    var colour = mix(falls.core.rgb * light_level + spec, foam_col + spec, foam_alpha / max(foam_alpha + body, 1e-4));
    var alpha = clamp(foam_alpha + body, 0.0, 1.0) * shape;
    if is_core {
        // The clear core: what is behind, bent by the streaks and tinted by
        // the water, under the white water.
        var behind = falls.core.rgb * light_level;
@if(VIEW_TRANSMISSION_TEXTURE) {
        let size = vec2<f32>(textureDimensions(view_transmission_texture));
        let at = (in.position.xy - view.viewport.xy) / view.viewport.zw;
        let bend = (vec2<f32>(dn_across, dn_down) * streaks + vec2<f32>(side * 0.3, 0.0)) * falls.body.x;
        let uv = clamp(at + bend, vec2<f32>(0.002), vec2<f32>(0.998)) * view.viewport.zw / size;
        behind = textureSampleLevel(view_transmission_texture, view_transmission_sampler, uv, 0.0).rgb;
}
        let core = mix(behind * 0.75, falls.core.rgb * light_level, falls.body.y);
        colour = mix(core + spec, foam_col + spec * 0.4, foam);
        alpha = shape * clamp(0.75 + foam, 0.0, 1.0);
    }
    // A share of the original texture as the original draws it, lit, so
    // the sheet keeps its clumps and colour.
    colour = mix(colour, lit_lin, falls.crest.w);
    if !linear_output {
        colour = pow(max(colour, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(colour, clamp(alpha, 0.0, 1.0));
}
}

@if(FALL_FEET) {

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
    return vec2<f32>(1.0 - smoothstep(0.0, 0.22, next - near), seed);
}
// The foam where the falls land on the water at `p`: x the foam from 0 to
// 1, y how much the impact roughens the water, zw the slope the rings give
// the surface along X and Z.
// How long (seconds) one copy of the foot's foam rides the flow outward
// before it starts again (`foot_foam`).
const FLOW_S: f32 = 1.6;

// The foot's foam at `q` (metres, already carried by the flow): x the
// dense white water near the landing line, y the lace further out. It is a
// web of bubbles `cell` metres across with finer bubbles in it, warped by
// a slow noise so its cells stretch, bend and vary in size, and gathered
// in clumps a few cells wide.
fn foam_pattern(q: vec2<f32>, t: f32, cell: f32, near: f32, dense: f32) -> vec2<f32> {
    let warp = vec2<f32>(
        fall_fbm(q / (cell * 2.5) + vec2<f32>(t * 0.15, 3.1)),
        fall_fbm(q / (cell * 2.5) + vec2<f32>(7.3, -t * 0.12)),
    ) - 0.5;
    let carried = q + warp * cell * 3.0;
    let web = foam_web(carried / (cell * (0.8 + 0.5 * fall_noise(carried / (cell * 6.0)))));
    let fine = foam_web(carried / (cell * 0.3) + vec2<f32>(t * 0.3, -t * 0.2));
    let churn = fall_fbm(carried / (cell * 4.0) + vec2<f32>(t * 0.2, 0.0));
    let clump = smoothstep(0.3, 0.7, fall_fbm(carried / (cell * 5.0) + 2.0));
    // The dense white water keeps the web's bubbles and the churn's swirls
    // in it, so it never fills in to a plain sheet of white.
    let filled = saturate(dense * (0.2 + 0.45 * churn) + web.x * 0.6 + fine.x * 0.3 * near);
    let lace = (web.x * smoothstep(0.35, 0.7, churn + web.y * 0.3) * 0.85 + fine.x * 0.25) * mix(0.25, 1.0, clump);
    return vec2<f32>(filled, lace);
}

// How high (metres) the water round the falls' feet stands at `p` above
// where its mesh puts it: domes that boil up near the landing line and ride
// outward, and long rings that run out from it.
fn foot_heave(p: vec3<f32>) -> f32 {
    let count = min(falls.counts.x, MAX_FALLS);
    let t = globals.time;
    var h = 0.0;
    for (var i = 0u; i < count; i++) {
        let f = falls.falls[min(i, MAX_FALLS - 1u)];
        if abs(p.y - f.foot.w) > 1.0 {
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
        let q = (p.xz - way * (t * 1.2)) / cell + vec2<f32>(f32(i) * 7.7, 0.0);
        let boil = fall_noise(q + vec2<f32>(t * 0.9, -t * 0.6))
            - 0.6 * fall_noise(q * 1.7 + vec2<f32>(-t * 1.3, t * 0.8) + 4.0) - 0.2;
        let k = 6.2831853 / max(falls.rings.y * 3.0, 0.3);
        let phase = k * (r - falls.rings.x * t) + fall_noise(p.xz * 0.3) * 3.0;
        let rings = cos(phase) * exp(-r / max(falls.rings.z, 0.1)) * smoothstep(0.5, 2.5, r);
        h += falls.heave.x * near * boil * 1.6 + falls.heave.w * rings;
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
        if abs(p.y - f.foot.w) > 2.0 {
            continue;
        }
        // The distance to the line where the sheet lands, a little out
        // from the rock.
        let landing = f.foot.xyz + f.out.xyz * f.out.w;
        let rel = p - landing;
        let along = clamp(dot(rel, f.across.xyz), -f.across.w, f.across.w);
        let nearest = landing + f.across.xyz * along;
        let away = vec2<f32>(p.x - nearest.x, p.z - nearest.z);
        let r = length(away);
        let way = select(vec2<f32>(f.out.x, f.out.z), away / r, r > 1e-3);
        // Boiling foam, carried outward from the impact at 1.4 m/s. Two
        // copies of the pattern each ride the flow for one cycle of
        // `FLOW_S` seconds and start again, half a cycle apart, and the one
        // nearer the end of its ride fades out. Carried further, the
        // pattern would tear into rays where the way out turns, round the
        // ends of the landing line.
        let near = exp(-(r * r) / (reach * reach));
        // The dense water's edge wanders by about a metre either way, at
        // two scales, so it is no straight bar along the landing line.
        let ragged = r + (fall_fbm(p.xz * 0.45 + vec2<f32>(t * 0.08, 1.7)) - 0.5) * 3.5
            + (fall_fbm(p.xz * 1.7 + vec2<f32>(-t * 0.15, 5.3)) - 0.5) * 1.2;
        let dense = 1.0 - smoothstep(0.3, 1.0, max(ragged, 0.0) / max(reach * 0.4, 0.1));
        var filled = 0.0;
        var lace = 0.0;
        for (var k = 0u; k < 2u; k++) {
            let cycle = t / FLOW_S + f32(k) * 0.5;
            let ride = fract(cycle);
            let weight = 1.0 - abs(2.0 * ride - 1.0);
            let seed = vec2<f32>(floor(cycle) * 7.31, floor(cycle) * 3.17) + f32(k) * 11.0;
            // A river's current carries the foam downstream as well.
            let carried = (way * 1.4 + river_now()) * (ride * FLOW_S);
            let part = foam_pattern(p.xz - carried + seed, t, cell, near, dense);
            filled += part.x * weight;
            lace += part.y * weight;
        }
        foam = max(foam, falls.feet.y * near * mix(lace, filled, dense));
        rough = max(rough, near);
        // Rings running outward from the impact.
        let k = 6.2831853 / max(falls.rings.y, 0.05);
        // The rings bend and break: their phase wanders with a noise a few
        // wavelengths across, and they come in patches that drift outward.
        let bend = fall_fbm(p.xz * 0.35 + vec2<f32>(t * 0.05, 0.0)) * 9.0 + fall_noise(p.xz * 1.3) * 1.5;
        let phase = k * (r - falls.rings.x * t) + bend;
        var patches = 0.0;
        for (var j = 0u; j < 2u; j++) {
            let cycle = t / (FLOW_S * 2.0) + f32(j) * 0.5;
            let ride = fract(cycle);
            let seed = vec2<f32>(floor(cycle) * 5.3, floor(cycle) * 2.9) + f32(j) * 17.0;
            let carried = p.xz - way * ride * FLOW_S * 2.0 * falls.rings.x + seed;
            patches += smoothstep(0.2, 0.6, fall_fbm(carried * 0.25)) * (1.0 - abs(2.0 * ride - 1.0));
        }
        let fade = exp(-r / max(falls.rings.z, 0.1)) * smoothstep(1.0, 3.5, r) * patches;
        slope += way * cos(phase) * falls.rings.w * fade;
        // Broken threads of foam ride the strongest crests.
        // They stay within the foam's reach: further out, seen from low
        // over the water, each thread stretches into a long bright bar.
        let crest = pow(max(sin(phase), 0.0), 10.0) * fade * smoothstep(0.5, 2.0, r)
            * (1.0 - smoothstep(reach * 0.6, reach * 1.2, r));
        let threads = smoothstep(0.45, 0.75, fall_fbm(p.xz * 1.1 + vec2<f32>(-t * 0.1, t * 0.07)));
        foam = max(foam, crest * threads * saturate(falls.rings.w) * 0.5);
    }
    return vec4<f32>(clamp(foam, 0.0, 1.0), rough, slope.x, slope.y);
}
}
