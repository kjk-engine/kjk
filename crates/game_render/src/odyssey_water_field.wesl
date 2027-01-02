// The water system's field and waves (`kjk_game::water_field`), and how a
// point reads them. Its bindings (66 to 69) are declared here, as the
// ground's are in odyssey_ground.wesl, so odyssey_bindings.wesl stays as
// main's. In an area without water files the field is one texel and
// `water_params.info.x` is 0, and no caller reads further.

import bevy_pbr::render::mesh_view_bindings::{globals};
import kjk::odyssey_bindings::{water_sdf_sampler, water_spectrum_sampler, water_spectrum_texture};

struct WaterBody {
    // x the surface's height, y the liquid's number, z the role, w 1 when
    // the deep water stays opaque.
    info: vec4<f32>,
    // xy the world-space flow direction (unit xz), z the baked UV scroll speed
    // in m/s (0 when non-scrolling), w unused.
    flow: vec4<f32>,
}

struct WaterLiquid {
    absorption: vec4<f32>,
    deep: vec4<f32>,
    bed: vec4<f32>,
    foam: vec4<f32>,
    crest: vec4<f32>,
    look: vec4<f32>,
    sky: vec4<f32>,
    shallow: vec4<f32>,
    // x how much lighter the water is where a ripple faces the eye,
    // y river foam strength, z obstacle wake strength, w bank foam strength.
    surface: vec4<f32>,
    // x the river's current (metres a second), y and z the shares of it
    // along the texture's U and V, w how strongly the original's ripples
    // show (`odyssey_water_river.wesl`).
    current: vec4<f32>,
    // x murkiness (0..1), y refraction strength, z edge fade (m), w diffuse keep.
    optics: vec4<f32>,
    // rgb internal scatter colour (linear), a viscosity (0..1).
    scatter: vec4<f32>,
    // x wave scale, y wave length (m), z flow override (m/s), w flow swirl jitter.
    waves_cfg: vec4<f32>,
    // rgb self-emission colour (linear), a HDR glow strength.
    glow: vec4<f32>,
    // x convective pulse, y surrounding light strength, z light reach (m), w rain ripples.
    glow_light: vec4<f32>,
    // x bubbles, y bubble size (m), z bubble speed, w contact froth strength.
    bubbles_cfg: vec4<f32>,
    // rgb floating film/scum/crust colour (linear), a film coverage.
    film_col: vec4<f32>,
    // x film roughness, y film scale (m), z film edge bias, w film blocks glow.
    film_cfg: vec4<f32>,
    // x contact froth reach (m), y iridescence, z iridescence thickness (nm), w solid fizz.
    contact_iri: vec4<f32>,
    // rgb solid frost colour (linear), a solid frost strength.
    solid_col: vec4<f32>,
    // x solid crystal scale (m), y solid translucency, zw unused.
    solid_cfg: vec4<f32>,
}

struct WaterParams {
    info: vec4<f32>,
    fine: vec4<f32>,
    coarse: vec4<f32>,
    wind: vec4<f32>,
    swell: vec4<f32>,
    tiles: vec4<f32>,
    shore_a: vec4<f32>,
    shore_b: vec4<f32>,
    shore_c: vec4<f32>,
    origins: vec4<f32>,
    // x the share of its colour wet ground keeps, y of its roughness, z the
    // height its wetness tapers over above its base, 0 for none.
    wet: vec4<f32>,
    // x the strength of the surf's own foam clouds, 0 for none, y their
    // width in metres, z how plainly the swell's crests show.
    surf: vec4<f32>,
    bodies: array<WaterBody, 16>,
    liquids: array<WaterLiquid, 16>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(66) var water_field_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(67) var water_field_coarse_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(68) var water_waves_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(69) var<storage, read> water_params: WaterParams;

// Whether the area has water files, so the field holds its water.
fn water_field_on() -> bool {
@if(DOORWAY_OWN) {
    // The field is that of the shown cell.
    return false;
} @else {
    return water_params.info.x > 0.5;
}
}

struct WaterPoint {
    // The depth of the still water, negative on land.
    depth: f32,
    // The signed distance to the water's edge, positive in the water.
    edge: f32,
    // The distance to the nearest cliff, rock or pylon in the water.
    contact: f32,
    body: u32,
    // The time a swell crest takes to arrive here from deep water.
    arrival: f32,
    // The direction the swell travels, in xz.
    travel: vec2<f32>,
    // Seconds per metre the crests take here.
    slowness: f32,
    // The wetness that lasts here.
    wet: f32,
    // The height the wetness here rises from.
    wet_base: f32,
    // The linear colour of the floor here, or below 0.
    bed: vec3<f32>,
    // How far the point lies inside the water meshes that cover it, 0
    // outside them.
    inside: f32,
    // Baked river current velocity in metres a second along X and Z,
    // zero for non-river water.
    flow: vec2<f32>,
    // Whether the fine level held the point.
    fine: bool,
}

// The field at `xz`, from the fine level where it reaches, else the coarse.
// Over the fine level's last 6 % the two are blended, so its edge never
// shows. The body's index is never blended: it comes from the level that
// weighs more.
fn water_point(xz: vec2<f32>) -> WaterPoint {
    let fine_uv = (xz - water_params.fine.xy) * water_params.fine.zw;
    let coarse_uv = (xz - water_params.coarse.xy) * water_params.coarse.zw;
    let to_edge = min(min(fine_uv.x, fine_uv.y), min(1.0 - fine_uv.x, 1.0 - fine_uv.y));
    let w_fine = smoothstep(0.002, 0.06, to_edge);
    let in_coarse = all(coarse_uv > vec2<f32>(0.0)) && all(coarse_uv < vec2<f32>(1.0));
    var a = vec4<f32>(water_params.shore_c.w * 3.0, 500.0, 500.0, 0.0);
    var b = vec4<f32>(0.0, water_params.swell.zw, 0.0);
    var c = vec4<f32>(0.0, -1.0, -1.0, -1.0);
    var d = vec4<f32>(0.0);
    var body_raw = 0.0;
    if in_coarse {
        a = textureSampleLevel(water_field_coarse_texture, water_sdf_sampler, coarse_uv, 0, 0.0);
        b = textureSampleLevel(water_field_coarse_texture, water_sdf_sampler, coarse_uv, 1, 0.0);
        b.x = b.x + water_params.origins.y;
        c = textureSampleLevel(water_field_coarse_texture, water_sdf_sampler, coarse_uv, 2, 0.0);
        d = textureSampleLevel(water_field_coarse_texture, water_sdf_sampler, coarse_uv, 3, 0.0);
        // Body index is an integer enum: read the nearest texel rather than
        // bilinearly interpolating, which can fabricate an unrelated body ID
        // between two neighbouring bodies (e.g. bodies 2 and 4 averaging to 3).
        let dims_c = vec2<i32>(textureDimensions(water_field_coarse_texture));
        let tc = clamp(vec2<i32>(floor(coarse_uv * vec2<f32>(dims_c))), vec2<i32>(0), dims_c - vec2<i32>(1));
        body_raw = textureLoad(water_field_coarse_texture, tc, 0, 0).w;
    }
    if w_fine > 0.0 {
        let fa = textureSampleLevel(water_field_texture, water_sdf_sampler, fine_uv, 0, 0.0);
        var fb = textureSampleLevel(water_field_texture, water_sdf_sampler, fine_uv, 1, 0.0);
        fb.x = fb.x + water_params.origins.x;
        let fc = textureSampleLevel(water_field_texture, water_sdf_sampler, fine_uv, 2, 0.0);
        d = mix(d, textureSampleLevel(water_field_texture, water_sdf_sampler, fine_uv, 3, 0.0), w_fine);
        a = mix(a, fa, w_fine);
        if w_fine > 0.5 {
            let dims_f = vec2<i32>(textureDimensions(water_field_texture));
            let tf = clamp(vec2<i32>(floor(fine_uv * vec2<f32>(dims_f))), vec2<i32>(0), dims_f - vec2<i32>(1));
            body_raw = textureLoad(water_field_texture, tf, 0, 0).w;
        }
        b = mix(b, fb, w_fine);
        // A floor colour is blended only where both levels have one.
        c = select(mix(c, fc, w_fine), select(c, fc, w_fine > 0.5), min(c.y, fc.y) < 0.0);
    }
    let in_fine = w_fine > 0.5;
    let travel_len = length(b.yz);
    let travel = select(water_params.swell.zw, b.yz / max(travel_len, 1e-4), travel_len > 1e-3);
    let body = u32(clamp(round(body_raw), 0.0, 15.0));
    return WaterPoint(a.x, a.y, a.z, body, b.x, travel, b.w, c.x, d.x, c.yzw, d.y, d.zw, in_fine);
}

// The way from the nearest contact toward `xz`, in xz, from the fine
// level's distances two cells either side, or zero outside the fine level
// and where the distance is flat.
fn water_contact_away(xz: vec2<f32>) -> vec2<f32> {
    let uv = (xz - water_params.fine.xy) * water_params.fine.zw;
    if any(uv < vec2<f32>(0.01)) || any(uv > vec2<f32>(0.99)) {
        return vec2<f32>(0.0);
    }
    let step = 2.0 / f32(textureDimensions(water_field_texture, 0).x);
    let dx = vec2<f32>(step, 0.0);
    let dz = vec2<f32>(0.0, step);
    let gx = textureSampleLevel(water_field_texture, water_sdf_sampler, uv + dx, 0, 0.0).z
        - textureSampleLevel(water_field_texture, water_sdf_sampler, uv - dx, 0, 0.0).z;
    let gz = textureSampleLevel(water_field_texture, water_sdf_sampler, uv + dz, 0, 0.0).z
        - textureSampleLevel(water_field_texture, water_sdf_sampler, uv - dz, 0, 0.0).z;
    let g = vec2<f32>(gx, gz);
    let len = length(g);
    return select(vec2<f32>(0.0), g / len, len > 1e-4);
}

// The way from the nearest shoreline edge into the water at `xz`, in xz,
// from the fine level's signed edge distance, or zero outside the fine level
// and where the distance is flat.
fn water_edge_away(xz: vec2<f32>) -> vec2<f32> {
    let uv = (xz - water_params.fine.xy) * water_params.fine.zw;
    if any(uv < vec2<f32>(0.01)) || any(uv > vec2<f32>(0.99)) {
        return vec2<f32>(0.0);
    }
    let step = 2.0 / f32(textureDimensions(water_field_texture, 0).x);
    let dx = vec2<f32>(step, 0.0);
    let dz = vec2<f32>(0.0, step);
    let gx = textureSampleLevel(water_field_texture, water_sdf_sampler, uv + dx, 0, 0.0).y
        - textureSampleLevel(water_field_texture, water_sdf_sampler, uv - dx, 0, 0.0).y;
    let gz = textureSampleLevel(water_field_texture, water_sdf_sampler, uv + dz, 0, 0.0).y
        - textureSampleLevel(water_field_texture, water_sdf_sampler, uv - dz, 0, 0.0).y;
    let g = vec2<f32>(gx, gz);
    let len = length(g);
    return select(vec2<f32>(0.0), g / len, len > 1e-4);
}

fn water_body(index: u32) -> WaterBody {
    return water_params.bodies[min(index, 15u)];
}

fn water_liquid_of(body: WaterBody) -> WaterLiquid {
    return water_params.liquids[u32(clamp(body.info.y, 0.0, 15.0))];
}

struct WaveSample {
    // The slopes of the surface along x and z.
    slope: vec2<f32>,
    // The height above the still surface, in metres.
    height: f32,
    // How much the surface is squeezed, where foam forms (0 to 1).
    squeeze: f32,
    // How rough the surface is between the waves the samples hold, from the
    // bands left out and the detail their mips average away.
    rough: f32,
}

// One band of the live waves at `xz`, `d_xz` the change of `xz` across a
// pixel (x and y), so the band is filtered as the screen sees it. The
// waves are made with their wind along +x and are turned here to the sea's
// one direction (`water_params.wind.yz`, the swell's), so `xz` and the
// changes come in already turned (`wave_frame`).
fn wave_band(xz: vec2<f32>, d_x: vec2<f32>, d_y: vec2<f32>, band: u32) -> vec4<f32> {
    let tile = water_params.tiles[band];
    let uv = xz / tile;
    return textureSampleGrad(water_waves_texture, water_spectrum_sampler, uv, i32(band), d_x / tile, d_y / tile);
}

// The sea's one direction in xz, the way its swell and its wind waves run,
// and the way across it.
fn wave_frame() -> mat2x2<f32> {
    let w = water_params.wind.yz;
    let along = select(vec2<f32>(1.0, 0.0), normalize(w), dot(w, w) > 1e-6);
    let across = vec2<f32>(-along.y, along.x);
    // Its rows turn a world xz into the waves' own frame.
    return transpose(mat2x2<f32>(along, across));
}

// The live wave field at `xz`, damped where the water is `depth` metres deep
// so a band of waves dies down where it feels the floor.
fn water_waves(xz: vec2<f32>, d_x: vec2<f32>, d_y: vec2<f32>, depth: f32) -> WaveSample {
    let scale = water_params.tiles.w;
    var slope = vec2<f32>(0.0);
    var height = 0.0;
    var squeeze = 0.0;
    var lost = 0.0;
    let footprint = max(length(d_x), length(d_y));
    let frame = wave_frame();
    let q = frame * xz;
    let q_x = frame * d_x;
    let q_y = frame * d_y;
    for (var band = 0u; band < 3u; band = band + 1u) {
        let tile = water_params.tiles[band];
        // A band's waves are about a sixth of its tile long, and feel the
        // floor from half their length.
        let wave_m = tile / 6.0;
        let felt = smoothstep(0.02 * wave_m, 0.5 * wave_m, max(depth, 0.0));
        let s = wave_band(q, q_x, q_y, band);
        slope = slope + s.xy * (scale * felt);
        height = height + s.z * (scale * felt);
        squeeze = max(squeeze, s.w * felt);
        // How much of the band's slope the mips average away at this
        // footprint, which turns into roughness.
        let texels = footprint / tile * 256.0;
        lost = lost + clamp(log2(max(texels, 1.0)) / 8.0, 0.0, 1.0) * (0.12 / f32(band + 1u)) * felt;
    }
    // The slopes back from the waves' frame to the world's.
    return WaveSample(transpose(frame) * slope, height, squeeze, lost);
}

// The water system's clock, which the wave passes share.
fn water_clock() -> f32 {
    return globals.time;
}

// The water against something that stands in it, such as a hull, a pylon,
// a pier, a boulder, a bank, an island, or a root, from the field's baked
// distance to the nearest solid (`p.contact`). Shared by seas (driven by
// swell surges) and rivers (adapted to a flowing current).
struct ContactWash {
    // The push on the surface's slope.
    slope: vec2<f32>,
    // The solid foam cushion at the object's foot or upstream bow, from 0 to 1.
    rim: f32,
    // Outgoing surge ring (seas) or stretched trailing foam lines (rivers).
    ring: f32,
    // The churned lace round the object, in lee eddies, and along fast banks.
    churn: f32,
    // How milky the water is with entrained bubbles.
    milk: f32,
}

// Ragged distance wander along an object over about 6 m and 2 m so contact
// foam never traces a rigid outline.
fn contact_wobble(xz: vec2<f32>, t: f32, reach: f32) -> f32 {
    let wobble = textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, xz / 6.0 + vec2<f32>(0.013, 0.007) * t, 2.0).a
        + 0.5 * (textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, xz / 2.0 + vec2<f32>(0.53, 0.21), 1.0).b - 0.5);
    return (wobble - 0.5) * 0.45 * reach;
}

// How much foam a river has where its rules ask for `amount` of it. Below a
// quarter there is none: only the brightest points of the foam's pattern
// would show, and they look like dirt.
fn water_foam_amount(amount: f32) -> f32 {
    return clamp((amount - 0.25) / 0.75, 0.0, 1.0);
}

// The shore system's contact foam thresholding (shore round 11): the amount
// sets how much of the cellular lace is covered, and what is covered is crisp
// white, never a grey veil over the water.
fn contact_foam_cover(amount: f32, cf_x: f32, cf_y: f32) -> f32 {
    let a = clamp(amount, 0.0, 1.0);
    if a <= 0.002 {
        return 0.0;
    }
    let threads = clamp(cf_x * 0.6 + cf_y * 0.5, 0.0, 1.0);
    let level = mix(0.68, 0.02, a);
    let covered = smoothstep(level - 0.06, level + 0.06, threads);
    return covered * (0.7 + 0.3 * a);
}

// Swell-driven contact wash for seas and shore strips (shore round 11).
fn contact_wash_swell(
    xz: vec2<f32>,
    p: WaterPoint,
    wave_m: f32,
    age: f32,
    period: f32,
    t: f32,
) -> ContactWash {
    let strength = water_params.shore_c.x;
    let reach = max(water_params.shore_c.y, 0.2);
    var out = ContactWash(vec2<f32>(0.0), 0.0, 0.0, 0.0, 0.0);
    if strength <= 0.0 || p.contact > reach * 3.0 {
        return out;
    }
    let c = max(p.contact + contact_wobble(xz, t, reach), 0.0);
    // Higher waves surge harder. A still lake still laps a little.
    let wave = clamp(wave_m / 0.6, 0.35, 1.6);
    let linger = max(water_params.shore_a.w, 0.2);
    // The surge, just after a crest meets the object.
    let surge = exp(-age / (0.2 * period));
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

// Current-driven contact wash for flowing rivers and streams: reuses the baked
// contact distance (`p.contact`), ragged wobble, and `ContactWash` model,
// building a bright cushion on upstream faces, trailing stretched lines and
// patches downstream, gathering in eddies behind rocks and piers, and running
// along fast banks in proportion to flow speed.
// The spectrum's picture, `across` metres wide, as the current `drift`
// carries it. The place it is read from moves for a few seconds and starts
// again, in two rides that take turns. A current that differs from place to
// place would otherwise pull the picture into rings, more with every minute.
fn carried_spectrum(xz: vec2<f32>, drift: vec2<f32>, across: f32, shift: vec2<f32>, lod: f32, t: f32) -> vec4<f32> {
    const RIDE_S: f32 = 5.0;
    let first = t / RIDE_S;
    let second = first + 0.5;
    let w = 1.0 - abs(2.0 * fract(first) - 1.0);
    let a = (xz - drift * ((fract(first) - 0.5) * RIDE_S)) / across + shift + vec2<f32>(0.37, 0.71) * fract(floor(first) * 0.618);
    let b = (xz - drift * ((fract(second) - 0.5) * RIDE_S)) / across + shift + vec2<f32>(0.83, 0.29) * fract(floor(second) * 0.618);
    return textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, a, lod) * w
        + textureSampleLevel(water_spectrum_texture, water_spectrum_sampler, b, lod) * (1.0 - w);
}

// `drift` is the mean current round the place, which carries the foam's
// patches, and `pace` the speed of the whole river, which sets how fast its
// waves beat.
fn contact_wash_current(
    xz: vec2<f32>,
    p: WaterPoint,
    flow: vec2<f32>,
    speed: f32,
    drift: vec2<f32>,
    pace: f32,
    reach_in: f32,
    bank_gain: f32,
    t: f32,
) -> ContactWash {
    var out = ContactWash(vec2<f32>(0.0), 0.0, 0.0, 0.0, 0.0);
    let reach = max(reach_in, 0.35);
    let fwd = select(vec2<f32>(0.0, -1.0), flow / speed, speed > 1e-4);
    // Right in front of a stone the current stands almost still and turns
    // aside. How hard the water runs against it is the current round it.
    let push = max(speed, length(drift));
    let push_way = select(fwd, normalize(drift), length(drift) > 1e-3);

    // Amount follows flow speed: a slow pool stays quiet while a narrow fast
    // run builds richer contact foam.
    let base_energy = smoothstep(0.16, 1.35, push);
    let energy = base_energy * (1.0 + 0.35 * smoothstep(1.35, 2.75, speed));
    let fast_run = smoothstep(0.55, 1.75, speed);

    let wobble = contact_wobble(xz, t, reach);
    let c_obj = max(p.contact + wobble, 0.0);
    let c_bank = max(max(p.edge, 0.0) + wobble * 0.75, 0.0);
    let away_c = water_contact_away(xz);
    let away_e = water_edge_away(xz);

    // 1. Upstream bow cushion and flank wash on rocks, piers, islands, and roots.
    let up_face = clamp(dot(-push_way, away_c), 0.0, 1.0);
    let side_face = clamp(1.0 - abs(dot(push_way, away_c)), 0.0, 1.0);
    let bow_pulse = 0.82 + 0.18 * sin(t * (2.6 + pace * 1.5) + wobble * 5.0);
    var bow_rim = 0.0;
    var obj_churn = 0.0;
    var bow_milk = 0.0;
    if p.contact < reach * 3.0 && energy > 0.005 {
        let bow_m = (0.28 + 0.50 * up_face) * reach * (0.55 + 0.45 * min(energy, 1.25));
        bow_rim = exp(-c_obj / max(bow_m, 0.14)) * (0.28 + 0.92 * up_face + 0.25 * side_face) * energy * bow_pulse;
        obj_churn = (1.0 - smoothstep(0.0, reach * 1.15, c_obj)) * (0.42 + 0.58 * up_face) * energy;
        bow_milk = (1.0 - smoothstep(0.0, reach * 1.35, c_obj)) * (0.38 + 0.62 * up_face) * energy;

        // Upstream standing bow wave ridge and short ripples pushing off the obstacle.
        let bow_near = (1.0 - smoothstep(0.04, reach * 1.4, c_obj)) * min(energy, 1.2);
        let bow_phase = c_obj * 6.8 - t * (2.2 + pace * 1.6) + wobble * 4.5;
        let bow_ridge = (0.36 * pow(up_face, 1.35) + 0.11 * side_face) * (0.65 + 0.35 * cos(bow_phase)) * bow_near;
        out.slope = out.slope + away_c * bow_ridge;
    }

    // 2. Fast-water bank foam broken organically along the shoreline.
    var bank_rim = 0.0;
    var bank_churn = 0.0;
    if p.edge < reach * 2.2 {
        let bank_near = 1.0 - smoothstep(0.0, reach * 1.35, c_bank);
        let lap_dir = select(away_c, away_e, dot(away_e, away_e) > 0.01);
        let lap_phase = c_bank * 6.0 - t * (1.2 + pace * 0.85) + wobble * 4.5;
        out.slope = out.slope + lap_dir * (cos(lap_phase) * 0.09 * bank_near);
        if fast_run > 0.005 && bank_gain > 0.002 {
            let bank_patch = smoothstep(
                0.24,
                0.72,
                carried_spectrum(xz, drift * 0.6, 5.2, vec2<f32>(0.0), 1.5, t).a,
            );
            bank_rim = exp(-c_bank / max(0.34 * reach, 0.14)) * fast_run * bank_gain * (0.32 + 0.68 * bank_patch);
            bank_churn = (1.0 - smoothstep(0.0, reach * 0.85, c_bank)) * fast_run * bank_gain * (0.28 + 0.72 * bank_patch);
        }
    }

    // 3. Downstream trailing lines, broken patches, and lee eddy gathering behind
    // rocks, piers, and island tips.
    var eddy_gather = 0.0;
    var trail_lines = 0.0;
    if energy > 0.02 && p.edge > 0.02 {
        let in_stream = smoothstep(0.02, 0.32, p.edge);
        let up0 = water_point(xz - fwd * 0.70);
        let up1 = water_point(xz - fwd * 1.55);
        let up2 = water_point(xz - fwd * 2.75);
        let up3 = water_point(xz - fwd * 4.20);
        let up4 = water_point(xz - fwd * 5.90);

        // Recirculation eddy right behind an obstacle where foam gathers in pockets.
        let e0 = 1.0 - smoothstep(0.06, 0.78 * reach, up0.contact);
        let e1 = 1.0 - smoothstep(0.10, 0.98 * reach, up1.contact);
        let eddy_swirl = carried_spectrum(xz, drift * 0.6, 2.2, vec2<f32>(0.37, 0.19), 1.0, t).a;
        eddy_gather = max(e0, e1 * 0.78) * in_stream * (0.35 + 0.65 * smoothstep(0.24, 0.78, eddy_swirl)) * energy;

        // Trailing shear lines and patches carried, stretched, and broken downstream.
        let t1 = (1.0 - smoothstep(0.08, 0.86 * reach, up1.contact)) * 0.92;
        let t2 = (1.0 - smoothstep(0.10, 1.04 * reach, up2.contact)) * 0.74;
        let t3 = (1.0 - smoothstep(0.12, 1.24 * reach, up3.contact)) * 0.52;
        let t4 = (1.0 - smoothstep(0.14, 1.44 * reach, up4.contact)) * 0.34;
        let trail_raw = max(max(t1, t2), max(t3, t4)) * in_stream;
        if trail_raw > 0.01 {
            let patch_n = carried_spectrum(xz, drift, 3.0, vec2<f32>(0.0), 1.0, t).b;
            let breakup = smoothstep(0.26, 0.78, patch_n + 0.18 * max(t1, t2));
            trail_lines = trail_raw * (0.28 + 0.72 * breakup) * energy;
        }
    }

    out.rim = clamp(max(bow_rim, bank_rim), 0.0, 1.15);
    out.ring = clamp(trail_lines, 0.0, 1.0);
    out.churn = clamp(max(obj_churn, max(eddy_gather * 0.92, bank_churn)), 0.0, 1.0);
    out.milk = clamp(max(bow_milk, max(eddy_gather * 0.78, trail_lines * 0.55)), 0.0, 1.0);
    return out;
}
