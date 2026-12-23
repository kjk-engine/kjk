// Weather on surfaces: the rain's exposure, the fog of the weather, puddles and
// wet surfaces. It is split out of the main surface shader, `odyssey.wesl`,
// which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::lighting::{flash, fog};
import kjk::tone::{decode, encode, decode_22, encode_22};
@if(MATERIAL_WEATHER) import kjk::rain_map;
@if(MATERIAL_WEATHER) import kjk::rain_ripples;
import kjk::odyssey_bindings::{HAS_PBR_RM, LUMA, lights, params};
@if(MATERIAL_WEATHER) import kjk::odyssey_bindings::{
    puddle_map, puddle_sampler, rain_map_params, rain_map_sampler, rain_map_texture, weather
};
import kjk::odyssey_helpers::{max3};
import kjk::odyssey_material_maps::{PbrProps};

@if(MATERIAL_WEATHER) {
// The share of the sky's rain that reaches `world_pos` (`rain.rs`): 0 under
// a roof or a parked ship, 1 under open sky.
fn rain_exposure(world_pos: vec3<f32>) -> f32 {
    return rain_map::exposure_gathered(rain_map_texture, rain_map_sampler, rain_map_params, world_pos);
}
// The fog's near and far distances now: the material's, as the weather
// (`weather_air.rs`) moves them.
fn fog_range_now() -> vec2<f32> {
    return rain_map::fog_range_now(rain_map_params, params.fog_range.xy);
}
// The fog's colour now, as the weather shifts it.
fn fog_colour_now() -> vec3<f32> {
    return params.fog_color.rgb + select(vec3<f32>(0.0), rain_map_params.fog_shift.rgb, rain_map_params.weather.w > 0.5);
}
}
@if(!PARTICLE_SURFACE) {

// Rain on the surfaces of an area whose look file has rain: puddles on the
// floors and a film of water on everything under open sky.
@if(WET_SURFACE) {
// Smooth rotated, domain-warped noise for the shapes of rain puddles. The
// corners' gradients come from an integer hash (`wet_hash22`): a hash of
// `sin` loses its precision on many cards at the corners' size, some
// hundred thousand a few hundred metres from the origin.
fn puddle_hash22(p: vec2<f32>) -> vec2<f32> {
    return wet_hash22(vec2<i32>(p));
}

// 2D gradient noise (Perlin-style with quintic C2 curve -> zero grid/square artifacts).
fn puddle_gnoise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = dot(puddle_hash22(i + vec2<f32>(0.0, 0.0)), f - vec2<f32>(0.0, 0.0));
    let b = dot(puddle_hash22(i + vec2<f32>(1.0, 0.0)), f - vec2<f32>(1.0, 0.0));
    let c = dot(puddle_hash22(i + vec2<f32>(0.0, 1.0)), f - vec2<f32>(0.0, 1.0));
    let d = dot(puddle_hash22(i + vec2<f32>(1.0, 1.0)), f - vec2<f32>(1.0, 1.0));
    return 0.5 + 0.5 * mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn puddle_fbm(p_in: vec2<f32>) -> f32 {
    // Non-orthogonal octave rotations eliminate all axis-aligned square shapes.
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var p = p_in;
    var sum = 0.0;
    var amp = 0.52;
    sum = sum + puddle_gnoise2(p) * amp;
    p = rot * p * 2.07 + vec2<f32>(11.3, 5.7);
    amp = 0.28;
    sum = sum + puddle_gnoise2(p) * amp;
    p = rot * p * 2.13 + vec2<f32>(4.1, 17.9);
    amp = 0.14;
    sum = sum + puddle_gnoise2(p) * amp;
    p = rot * p * 2.05 + vec2<f32>(19.2, 2.4);
    amp = 0.06;
    sum = sum + puddle_gnoise2(p) * amp;
    return sum;
}

// The pools' field at `world_xz` and the noise that breaks their edges,
// worked out here (`rain::PuddleField` makes the same on the CPU).
fn puddle_field(world_xz: vec2<f32>) -> vec2<f32> {
    // Rotate base world coordinates by 37 deg so nothing aligns with architectural X/Z axes.
    let base_rot = mat2x2<f32>(0.7986, -0.6018, 0.6018, 0.7986);
    let q = base_rot * world_xz * 0.30;
    // Domain warp curves puddle contours into flowing irregular pools, bays, and islands.
    let warp = vec2<f32>(
        puddle_fbm(q * 0.95 + vec2<f32>(5.2, 1.3)) - 0.5,
        puddle_fbm(q * 0.95 + vec2<f32>(1.7, 9.2)) - 0.5,
    ) * 1.45;
    let pool = puddle_fbm(q + warp);
    let rim = (puddle_gnoise2(q * 2.9 + warp * 1.6 + vec2<f32>(8.4, 3.1)) - 0.5) * 0.11;
    return vec2<f32>(pool, rim);
}

// Returns vec2(puddle_mask, damp_rim) with organic curving rainwater pools that naturally
// break around raised ribs, grate bars, and plate ridges instead of floating over them.
// Over the rain map the field comes from the field the loader made
// (`puddle_map`); elsewhere it is worked out here.
fn puddle_at(world_xz: vec2<f32>, relief: f32, water_amount: f32) -> vec2<f32> {
    var pool_rim = vec2<f32>(0.0);
    let uv = (world_xz - rain_map_params.bounds.xy) * rain_map_params.bounds.z / rain_map_params.info.xy;
    if rain_map_params.info.w > 0.5 && all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)) {
        let texel = textureSampleLevel(puddle_map, puddle_sampler, uv, 0.0).rg;
        pool_rim = vec2<f32>(texel.r, (texel.g - 0.5) * 0.11);
    } else {
        pool_rim = puddle_field(world_xz + lights.world_phase_xz.xz);
    }
    // Relief (0 = recessed depression/grate hollow, 1 = raised rib/strip) lets raised metal
    // ribs and texture transitions poke naturally out of the water instead of being plastered over.
    let base_field = pool_rim.x + (0.5 - relief) * 0.14;
    let thresh = mix(0.68, 0.36, clamp(water_amount, 0.0, 1.0));
    // The rim's noise, at most 0.055 either way, changes nothing far
    // outside or deep inside a pool.
    let field = base_field + pool_rim.y;
    let puddle = smoothstep(thresh - 0.032, thresh + 0.032, field);
    let damp = smoothstep(thresh - 0.15, thresh - 0.01, field);
    return vec2<f32>(puddle, damp);
}

// Rain on a surface (`weather.wet`), after Lagarde's "Water drop" articles.
// A porous surface (rough, not metal, not painted) soaks the water up and
// turns darker and a little more saturated. Every wet surface also carries a
// thin smooth film of water, lit like a clear coat. On walls and hulls the
// film is thin except in streaks where water runs down, and drops slide down
// those streaks. On the ground, drops land on the film in small rings.
struct WetSurface {
    // What the colour (as stored, gamma 2.2) is multiplied by.
    colour: vec3<f32>,
    roughness: f32,
    // The film's share and its roughness.
    film: f32,
    film_rough: f32,
    normal: vec3<f32>,
    // The film's share before it thins with distance and in the hollows,
    // for the broad sheen of `look_file::AreaLook::wet_sheen`.
    film_whole: f32,
}

// Inside this distance, in metres, the drops sliding down and landing show.
const WET_DROPS_FAR: f32 = 14.0;
// How strongly a film asks the SSR pass to reflect off a wall or hull.
const WET_SSR: f32 = 0.30;
// How blurred the reflection in the film between the puddles is. The SSR
// pass blurs a reflection by its roughness, so this stays low enough for
// the deck to mirror the ship and the lights.
const WET_DECK_SSR_ROUGH: f32 = 0.10;
// How blurred the broad sheen of wet ground is (`AreaLook::wet_sheen`):
// rough enough that it never breaks into glints, smooth enough that the
// reflection pass still draws it (under 0.34).
const WET_SHEEN_ROUGH: f32 = 0.30;
// How much of the ground the film's mirror covers under `wet_sheen`, as the
// strength the reflection pass reads with water's Fresnel term. The film
// only fills the pores, so its mirror covers part of the surface.
const WET_FILM_COVER: f32 = 0.6;
// What a puddle adds to its roughness bin in the SSR tag. Every other
// surface asks for a bin of 10 or less (roughness under 0.34), so bins 11
// to 15 mean a puddle with bin 1 to 5 (`ssr.wesl`, `rain_splashes.wesl`).
const PUDDLE_TAG: u32 = 10u;

fn wet_u32_hash(v: u32) -> u32 {
    var x = v;
    x = (x ^ (x >> 15u)) * 2246822519u;
    x = (x ^ (x >> 13u)) * 3266489917u;
    return x ^ (x >> 16u);
}

fn wet_hash22(i: vec2<i32>) -> vec2<f32> {
    let iu = vec2<u32>(i + vec2<i32>(65536));
    let h = wet_u32_hash(iu.x * 1973u + iu.y * 9277u);
    return vec2<f32>(f32(h & 65535u), f32(h >> 16u)) * (2.0 / 65535.0) - vec2<f32>(1.0);
}

fn wet_gnoise2(p: vec2<f32>) -> f32 {
    let i_f = floor(p);
    let i = vec2<i32>(i_f);
    let f = p - i_f;
    let u = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let a = dot(wet_hash22(i), f);
    let b = dot(wet_hash22(i + vec2<i32>(1, 0)), f - vec2<f32>(1.0, 0.0));
    let c = dot(wet_hash22(i + vec2<i32>(0, 1)), f - vec2<f32>(0.0, 1.0));
    let d = dot(wet_hash22(i + vec2<i32>(1, 1)), f - vec2<f32>(1.0, 1.0));
    return 0.5 + 0.5 * mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn wet_fbm(p_in: vec2<f32>) -> f32 {
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var p = p_in;
    var sum = wet_gnoise2(p) * 0.52;
    p = rot * p * 2.07 + vec2<f32>(11.3, 5.7);
    sum += wet_gnoise2(p) * 0.28;
    p = rot * p * 2.13 + vec2<f32>(4.1, 17.9);
    sum += wet_gnoise2(p) * 0.14;
    p = rot * p * 2.05 + vec2<f32>(19.2, 2.4);
    sum += wet_gnoise2(p) * 0.06;
    return sum;
}

fn wet_hash(p: vec2<f32>) -> f32 {
    let iu = vec2<u32>(vec2<i32>(floor(p)) + vec2<i32>(65536));
    let h = wet_u32_hash(iu.x * 1973u + iu.y * 9277u);
    return f32(h & 65535u) * (1.0 / 65535.0);
}

// Drops sliding down a wall along `h` (across, metres) and `y` (up, metres):
// x how much of a drop or its trail covers the point, y how the drop's
// surface bends along y, z how much of the drop's bead covers it.
fn wet_drips(h: f32, y: f32, t: f32) -> vec3<f32> {
    let lane_w = 0.11;
    let lane = floor(h / lane_w);
    let across = fract(h / lane_w) - 0.5;
    let r1 = wet_hash(vec2<f32>(lane, 3.7));
    let r2 = wet_hash(vec2<f32>(lane, 9.1));
    // A third of the lanes carry a drop; it falls 0.6 to 1.4 m/s and comes
    // back every 1.5 to 3.5 m.
    if r1 > 0.34 {
        return vec3<f32>(0.0);
    }
    let period = 1.5 + 2.0 * r2;
    let speed = 0.6 + 0.8 * r1 / 0.34;
    let along = fract((y + t * speed) / period + r2 * 7.3) * period;
    let width = 0.012 + 0.008 * r2;
    let off = across * lane_w + (r2 - 0.5) * 0.05;
    // The head is a round bead, its trail a thin line above it.
    let head = along - 0.02;
    let bead = 1.0 - smoothstep(0.6, 1.0, length(vec2<f32>(off / width, head / (width * 1.6))));
    let trail = (1.0 - smoothstep(0.25, 0.55, abs(off) / width)) * smoothstep(0.02, 0.06, along) * (1.0 - smoothstep(0.06, 0.45, along));
    let cover = max(bead, trail * 0.6);
    return vec3<f32>(cover, bead * clamp(head / width, -1.0, 1.0), bead);
}

fn wet_surface(
    world_pos: vec3<f32>,
    base_rgb: vec3<f32>,
    geom_normal: vec3<f32>,
    shade_normal: vec3<f32>,
    pbr: PbrProps,
    coat_share: f32,
    cam_d: f32,
    normal_px: f32,
    wet: f32,
) -> WetSurface {
    var out = WetSurface(vec3<f32>(1.0), pbr.roughness, 0.0, 0.3, shade_normal, 0.0);
    if wet < 0.002 {
        return out;
    }
    let up = geom_normal.y;
    let top = smoothstep(0.55, 0.85, up);
    let side = 1.0 - top;
    // An underside only gets the water that creeps round its edges.
    let reach = mix(0.22, 1.0, smoothstep(-0.65, -0.15, up));

    // Streaks where water runs down a wall: thin wavy lines, long down the
    // wall and narrow across it. Fade out once 11 cm streaks shrink below a
    // pixel on distant skyline walls (avoids subpixel shimmer and distant SSR).
    var streak = 0.0;
    var drip = vec3<f32>(0.0);
    if side > 0.01 && weather.wet.w > 0.0 && cam_d < 55.0 {
        let streak_near = 1.0 - smoothstep(35.0, 55.0, cam_d);
        let across_raw = vec2<f32>(-geom_normal.z, geom_normal.x);
        let across_dir = select(vec2<f32>(1.0, 0.0), normalize(across_raw), dot(across_raw, across_raw) > 1e-6);
        let phased_pos = world_pos + lights.world_phase_xz.xyz;
        let h = dot(phased_pos.xz, across_dir);
        let wobble = (wet_gnoise2(vec2<f32>(h * 1.3, phased_pos.y * 0.9)) - 0.5) * 0.35;
        let s = wet_fbm(vec2<f32>((h + wobble) * 9.0, phased_pos.y * 0.45));
        streak = smoothstep(0.52, 0.62, s) * side * min(weather.wet.w, 1.0) * streak_near;
        let drops_near = 1.0 - smoothstep(WET_DROPS_FAR * 0.6, WET_DROPS_FAR, cam_d);
        if drops_near > 0.01 {
            drip = wet_drips(h + wobble, phased_pos.y, globals.time) * (drops_near * side);
        }
    }

    // Porosity from the `_rm` map: rough, not metal and not under paint.
    // A strongly coloured texel is most likely paint too.
    let porous_base = (1.0 - smoothstep(0.25, 0.75, pbr.metalness))
        * smoothstep(0.15, 0.50, pbr.roughness)
        * (1.0 - coat_share);
    let soak = wet * reach * mix(mix(0.35, 1.0, streak), 1.0, top);
    var porous = 0.0;
    if porous_base <= 0.001 {
        let keep = mix(1.0, 0.88, soak) * mix(1.0, 0.78, streak * wet * 0.3);
        out.colour = vec3<f32>(pow(keep, 1.0 / 2.2));
    } else {
        let col = decode_22(base_rgb);
        let luma = dot(col, LUMA);
        let cmax = max3(col);
        let sat = (cmax - min(min(col.r, col.g), col.b)) / max(cmax, 1e-3);
        porous = porous_base * (1.0 - 0.5 * smoothstep(0.25, 0.6, sat));
        // A streak stands out from the damp wall around it, most on a porous one.
        let keep = mix(1.0, mix(0.88, weather.wet.y, porous), soak)
            * mix(1.0, 0.78, streak * wet * (0.3 + 0.7 * porous));
        // Water fills the pores, so the colour also saturates a little.
        let saturate = 1.0 + 0.3 * porous * soak;
        let wet_col = max(mix(vec3<f32>(luma), col, saturate), vec3<f32>(0.0)) * keep;
        let col_pos = col > vec3<f32>(1e-4);
        let safe_num = select(vec3<f32>(keep), wet_col, col_pos);
        let safe_den = select(vec3<f32>(1.0), col, col_pos);
        out.colour = pow(safe_num / safe_den, vec3<f32>(1.0 / 2.2));
    }
    // A drop's trail is wetter than the wall; its bead gathers the light
    // around it and shows as a small bright point.
    out.colour = out.colour * mix(1.0, 0.8, drip.x - drip.z) * (1.0 + 0.7 * drip.z);

    // The surface under the film turns a little smoother as it soaks.
    out.roughness = pbr.roughness * mix(1.0, 0.82, soak * porous);

    // The film: whole on top, thin on a wall, whole in a streak or a drop.
    let film_cov = mix(mix(0.25, 0.95, streak), 1.0, top);
    out.film = clamp(wet * reach * max(film_cov, drip.x), 0.0, 1.0);
    out.film_whole = out.film;
    // A film that takes the surface's roughness keeps, from 6 to 15 m away,
    // only to the slick zones (rougher than 0.3 it fades out), so far away
    // the dull and the slick ground do not merge under one glaze.
    let follows = weather.rain.w * top;
    out.film *= 1.0 - follows * smoothstep(6.0, 15.0, cam_d) * smoothstep(0.3, 0.4, pbr.roughness);
    // Away from the camera (from 3 m to 8 m on) such a film also lies thinner in the
    // occluded hollows' walls, so they do not glaze at a grazing view. Near
    // the camera the troughs keep their whole film.
    out.film *= mix(1.0, pbr.cavity * pbr.cavity, follows * smoothstep(3.0, 8.0, cam_d));
    // On the ground the film only fills the pores, so it reflects a soft
    // sheen; only standing water (the puddles) mirrors.
    // On top, the film may take the roughness of the surface under it
    // (`look_file::AreaLook::wet_film_follows`).
    out.film_rough = mix(mix(0.16, 0.09, streak), mix(0.24, pbr.roughness, weather.rain.w), top);
    out.film_rough = mix(out.film_rough, 0.05, drip.x);
    // Bumps smaller than a pixel widen the film's mirror, or its highlights
    // break into single bright pixels.
    // A film that takes the surface's roughness was widened with it already.
    out.film_rough = min(sqrt(out.film_rough * out.film_rough + 0.5 * (1.0 - follows) * normal_px * normal_px), 0.6);

    // Water levels the small bumps under it, more on top than on a wall. A
    // film that follows the surface levels them more from 3 m to 5 m away,
    // where its fine relief would break into foil-like glints, and keeps
    // the clods' own glints near the camera.
    let level = mix(0.6, 0.8, follows * smoothstep(3.0, 5.0, cam_d));
    var n = normalize(mix(shade_normal, geom_normal, wet * mix(0.45 + 0.3 * streak, level, top)));
    // A drop bulges out of the wall.
    if drip.x > 0.01 {
        n = normalize(n + vec3<f32>(0.0, drip.y * 0.6, 0.0));
    }
    // Drops landing on the ground's film make small rings.
    let ring_near = (1.0 - smoothstep(WET_DROPS_FAR * 0.5, WET_DROPS_FAR, cam_d)) * top * wet;
    if ring_near > 0.01 {
        let drops = rain_map::drops_now(rain_map_params, weather.rain.xy);
        let ring_xz = world_pos.xz + lights.world_phase_xz.xz;
        let r1 = rain_ripples::ring_layer(ring_xz * 5.5, globals.time * 1.7, 2.3, drops);
        let r2 = rain_ripples::ring_layer(ring_xz * 7.9 + vec2<f32>(3.1, 7.7), globals.time * 1.9, 8.1, drops);
        let rip = (r1 + r2 * 0.8) * ring_near;
        n = normalize(n + vec3<f32>(rip.x, 0.0, rip.y) * 0.09);
        // The ring's crest catches less of the room's light than the flat
        // film, so it also shows where no light shines in it.
        out.colour = out.colour * (1.0 - 0.22 * min(length(rip), 1.0));
    }
    out.normal = n;
    return out;
}
}

@if(WET_SURFACE) {
// How strongly a surface asks the reflections pass to reflect, from its
// `_rm` map or its roughness alone.
fn plain_reflection(pbr: PbrProps) -> f32 {
    if (params.flags & HAS_PBR_RM) != 0u || pbr.shiny > 0.22 || pbr.metalness > 0.25 {
        return clamp(max(pbr.shiny, pbr.metalness * 0.85), 0.0, 1.0);
    } else if pbr.roughness < 0.34 {
        return clamp((0.34 - pbr.roughness) * 1.45, 0.0, 0.36);
    }
    return 0.0;
}
}
}
