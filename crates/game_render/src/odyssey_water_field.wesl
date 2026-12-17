// The water system's field and waves (`kjk_game::water_field`), and how a
// point reads them. Its bindings (66 to 69) are declared here, as the
// ground's are in odyssey_ground.wesl, so odyssey_bindings.wesl stays as
// main's. In an area without water files the field is one texel and
// `water_params.info.x` is 0, and no caller reads further.

import bevy_pbr::render::mesh_view_bindings::{globals};
import kjk::odyssey_bindings::{water_sdf_sampler, water_spectrum_sampler};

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
    return water_params.info.x > 0.5;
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
