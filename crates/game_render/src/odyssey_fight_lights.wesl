// The fight's lights: blasters, lightsabers and other lights of a fight. It is
// split out of the main surface shader, `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::lighting::{flash, fog};
import kjk::tone::{decode, encode, decode_22, encode_22};
import kjk::odyssey_bindings::{
    COMBAT_WRAP, FAINT, FIGHT_CORE, GpuLight, HIGHLIGHT_GAIN, HIGHLIGHT_POWER, LIGHT_COMBAT,
    LIGHT_DYNAMIC_TYPE_ALL, MAX_LIGHTS, PBR_SPEC_CAP, TILE_MASK_WORDS, lights, params, shadows
};
import kjk::odyssey_helpers::{max3, safe_normalize};
import kjk::odyssey_light_list::{combat_light_count, fight_point, light_at, reaches_room};
import kjk::odyssey_casters::{Near};
import kjk::odyssey_shadows::{light_visibility, light_visibility_samples};
import kjk::odyssey_brdf::{ggx_spec, ggx_spec_fast, ggx_surface_prep};

// The fight's lights that may reach the pixel at `frag_xy`, as a bitmask.
// The main camera's picture is cut into 32 by 18 tiles, and each tile lists
// the fight's lights whose reach covers it. A view of another size is not
// the main camera, so it takes every fight's light.
fn tile_combat_mask(frag_xy: vec2<f32>) -> u32 {
    let full = lights.light_masks.x;
    if full == 0u || lights.tile_viewport.z <= 0.0 || lights.tile_viewport.w <= 0.0 {
        return full;
    }
    if abs(view.viewport.z - lights.tile_viewport.z) > 1.5
        || abs(view.viewport.w - lights.tile_viewport.w) > 1.5
    {
        return full;
    }
    // Under DLSS, or TAA with a render scale below 100%, the main pass draws a
    // smaller picture into the top left corner of the window
    // (`view.main_pass_viewport`). The tiles cut up the whole picture, so the
    // pixel is placed within the picture as drawn.
    let drawn = view.main_pass_viewport;
    let rel = (frag_xy - drawn.xy) / max(drawn.zw, vec2<f32>(1.0));
    let tx = u32(clamp(floor(rel.x * 32.0), 0.0, 31.0));
    let ty = u32(clamp(floor(rel.y * 18.0), 0.0, 17.0));
    let idx = ty * 32u + tx;
    let word = lights.tile_masks[min(idx >> 2u, TILE_MASK_WORDS - 1u)];
    let lane = idx & 3u;
    var mask = word.x;
    if lane == 1u {
        mask = word.y;
    } else if lane == 2u {
        mask = word.z;
    } else if lane == 3u {
        mask = word.w;
    }
    return mask & full;
}

// How strong a fight's light is at `distance` from it. It falls off as an
// inverse square around a core whose size is `FIGHT_CORE` of its `radius`.
// It is at full strength at the light and at half strength at the core's
// edge. Its long tail eases to nothing at the radius. The light is strong
// close by and never makes a flat disc.
// Inverse square of `FIGHT_CORE`, so `fight_falloff_d2` needs zero `sqrt`.
const INV_FIGHT_CORE_SQ: f32 = 1.0 / (FIGHT_CORE * FIGHT_CORE);

fn fight_falloff_d2(dist2: f32, radius: f32) -> f32 {
    let inv_r2 = 1.0 / max(radius * radius, 1e-8);
    let edge2 = dist2 * inv_r2;
    let window = saturate(1.0 - edge2 * edge2);
    return (window * window) / (1.0 + edge2 * INV_FIGHT_CORE_SQ);
}

fn fight_falloff(distance: f32, radius: f32) -> f32 {
    return fight_falloff_d2(distance * distance, radius);
}

// What one fight's light gives a surface at `position`, measured from the
// fragment itself. A surface turned away from the light keeps
// `COMBAT_WRAP` of it. A light that only brightens the ambient lights from
// all sides. So does any light on a mesh without normals.
fn fight_light(light: GpuLight, position: vec3<f32>, normal: vec3<f32>, has_normal: bool) -> vec3<f32> {
    let radius = light.position_radius.w;
    let to_light = fight_point(light, position) - position;
    let distance = length(to_light);
    if distance >= radius {
        return vec3<f32>(0.0);
    }
    var facing = 1.0;
    if has_normal && light.kind.x == 0u {
        let lambert = max(0.0, dot(normal, to_light / max(1e-4, distance)));
        facing = COMBAT_WRAP + (1.0 - COMBAT_WRAP) * lambert;
    }
    // A light fitting's trial light shines mostly out of its fitting. Only
    // `KJK_FOUND_LIGHTS` gives a light a cone (`FITTED_LIGHTS`).
    var cone = 1.0;
@if(FITTED_LIGHTS) {
    if light.aim.w > 0.0 {
        let out = dot(light.aim.xyz, -to_light / max(1e-4, distance));
        // What is beside or behind it keeps a third, so the panel a lamp
        // sits in does not go black.
        cone = 0.33 + 0.67 * smoothstep(light.aim.w - 0.5, light.aim.w + 0.1, out);
    }
}
    return light.color_multiplier.rgb * (light.color_multiplier.w * fight_falloff(distance, radius) * facing * cone);
}

// Whether a fight's light reaches a room's surfaces in room `room`. Under
// Ultra each surface traces a ray toward the light, and the walls stop it
// there (`ray_visibility`). Step 1's rooms linked by VIS are then not used.
// Every other setting keeps them (`reaches_room`).
fn fight_reaches(light: GpuLight, room: u32) -> bool {
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) {
    if shadows.rays != 0u {
        return true;
    }
}
    return reaches_room(light, room);
}

// At most this many combat lights trace shadows at a single pixel. Any weaker
// combat lights beyond the brightest three still contribute unshadowed so
// heavy lightsaber firefights keep a bounded shadow-ray and capsule budget.
const MAX_COMBAT_SHADOW_LIGHTS: u32 = 3u;
// Combat shadows fade smoothly to unshadowed between `COMBAT_SHADOW_SKIP` and
// `COMBAT_SHADOW_FULL` so dark rooms never show a hard shadow cutoff ring while
// skipping shadow rays/capsules on imperceptible outer falloff halos.
const COMBAT_SHADOW_SKIP: f32 = 0.004;
const COMBAT_SHADOW_FULL: f32 = 0.02;

// Fused diffuse and specular combat lighting evaluated with one visibility
// query per light.
struct CombatResult {
    lit: vec3<f32>,
    spec: vec3<f32>,
}

// Selects up to `MAX_COMBAT_SHADOW_LIGHTS` highest-contribution combat lights
// from `mask` at `position` (`x`: shadow bitmask, `y`: single brightest light
// bit so it keeps 2 opposed RT shadow rays even when moving fast).
fn combat_shadow_select(
    mask: u32,
    position: vec3<f32>,
    room: u32,
    is_room: bool,
    static_only: bool,
) -> vec2<u32> {
    if countOneBits(mask) <= 1u {
        return vec2<u32>(mask, mask);
    }
    var i0 = 0u;
    var i1 = 0u;
    var i2 = 0u;
    var s0 = 0.0;
    var s1 = 0.0;
    var s2 = 0.0;
    var rem = mask;
    while rem != 0u {
        let i = countTrailingZeros(rem);
        rem = rem & (rem - 1u);
        let light = light_at(i);
        if is_room && !fight_reaches(light, room) {
            continue;
        }
        if static_only && light.kind.y != LIGHT_DYNAMIC_TYPE_ALL {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = fight_point(light, position) - position;
        let dist2 = dot(to_light, to_light);
        if dist2 >= radius * radius {
            continue;
        }
        let score = max3(light.color_multiplier.rgb) * light.color_multiplier.w * fight_falloff_d2(dist2, radius);
        if score <= FAINT {
            continue;
        }
        var min_k = 0u;
        var min_s = s0;
        if s1 < min_s {
            min_s = s1;
            min_k = 1u;
        }
        if s2 < min_s {
            min_s = s2;
            min_k = 2u;
        }
        if score > min_s {
            if min_k == 0u {
                i0 = i;
                s0 = score;
            } else if min_k == 1u {
                i1 = i;
                s1 = score;
            } else {
                i2 = i;
                s2 = score;
            }
        }
    }
    var chosen = 0u;
    var best_bit = 0u;
    var best_s = 0.0;
    if s0 > 0.0 {
        let b = 1u << i0;
        chosen = chosen | b;
        best_s = s0;
        best_bit = b;
    }
    if s1 > 0.0 {
        let b = 1u << i1;
        chosen = chosen | b;
        if s1 > best_s {
            best_s = s1;
            best_bit = b;
        }
    }
    if s2 > 0.0 {
        let b = 1u << i2;
        chosen = chosen | b;
        if s2 > best_s {
            best_bit = b;
        }
    }
    return vec2<u32>(chosen, best_bit);
}

@if(COMPUTE_SHADOW_RAYS) {
fn shadow_rays_combat_vis(sr: vec4<u32>, light_idx: u32) -> f32 {
    if (sr.x & 0x80000000u) == 0u {
        return 1.0;
    }
    if (sr.w & 0xffu) == light_idx {
        return f32(sr.x & 0xffu) * (1.0 / 255.0);
    }
    if ((sr.w >> 8u) & 0xffu) == light_idx {
        return f32((sr.x >> 8u) & 0xffu) * (1.0 / 255.0);
    }
    if ((sr.w >> 16u) & 0xffu) == light_idx {
        return f32((sr.x >> 16u) & 0xffu) * (1.0 / 255.0);
    }
    return 1.0;
}
}

// Evaluates combat diffuse and specular highlights together in one pass over
// the active combat lights, sharing one shadow visibility query per light and
// lifting shadow rays along `geom_normal`.
fn combat_lights_fused(
    position: vec3<f32>,
    diff_normal: vec3<f32>,
    geom_normal: vec3<f32>,
    shade_normal: vec3<f32>,
    has_normal: bool,
    view_dir: vec3<f32>,
    pbr_on: bool,
    roughness: f32,
    f0: vec3<f32>,
    legacy_shiny: f32,
    want_spec: bool,
    room: u32,
    is_room: bool,
    static_only: bool,
    near: Near,
    frag_xy: vec2<f32>,
    sr: vec4<u32>,
) -> CombatResult {
    var mask = 0u;
@if(TILED_LIGHTS) {
    mask = tile_combat_mask(frag_xy);
} @else {
    let cc = combat_light_count();
    for (var i = 0u; i < cc; i++) {
        if light_at(i).kind.z == LIGHT_COMBAT {
            mask = mask | (1u << i);
        }
    }
}
    if mask == 0u {
        return CombatResult(vec3<f32>(0.0), vec3<f32>(0.0));
    }
    let surface_normal = select(vec3<f32>(0.0), geom_normal, has_normal);
    let spec_n = select(geom_normal, shade_normal, pbr_on);
    let mirrored = select(vec3<f32>(0.0, 1.0, 0.0), reflect(-view_dir, spec_n), want_spec);
    let ggx_surf = ggx_surface_prep(shade_normal, view_dir, roughness, f0);
@if(COMPUTE_SHADOW_RAYS) {
    var sr_mask = 0u;
    if (sr.x & 0x80000000u) != 0u && (sr.x & 0x00ffffffu) != 0x00ffffffu {
        let s0 = sr.w & 0xffu;
        let s1 = (sr.w >> 8u) & 0xffu;
        let s2 = (sr.w >> 16u) & 0xffu;
        if s0 < 32u { sr_mask |= 1u << s0; }
        if s1 < 32u { sr_mask |= 1u << s1; }
        if s2 < 32u { sr_mask |= 1u << s2; }
    }
} @else {
    let shadow_sel = combat_shadow_select(mask, position, room, is_room, static_only);
    let shadow_mask = shadow_sel.x;
    let primary_bit = shadow_sel.y;
}
    var lit_sum = vec3<f32>(0.0);
    var spec_sum = vec3<f32>(0.0);
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        if is_room && !fight_reaches(light, room) {
            continue;
        }
        if static_only && light.kind.y != LIGHT_DYNAMIC_TYPE_ALL {
            continue;
        }
        let radius = light.position_radius.w;
        let half_len = light.way.w;
        let center_off = light.position_radius.xyz - position;
        let max_r = radius + max(half_len, 0.0);
        let center_d2 = dot(center_off, center_off);
        if center_d2 >= max_r * max_r {
            continue;
        }
        let r2 = radius * radius;
        var to_light = center_off;
        var diff_d2 = center_d2;
        if half_len > 0.0 {
            let along = clamp(dot(-center_off, light.way.xyz), -half_len, half_len);
            to_light = center_off + light.way.xyz * along;
            diff_d2 = dot(to_light, to_light);
        }
        var lit_raw = vec3<f32>(0.0);
        var has_diff = false;
        var point_falloff = 0.0;
        var point_has_falloff = false;
        if diff_d2 < r2 {
            let falloff = fight_falloff_d2(diff_d2, radius);
            point_falloff = falloff;
            point_has_falloff = true;
            var facing = 1.0;
            var cone = 1.0;
            let inv_d = inverseSqrt(max(diff_d2, 1e-8));
            if has_normal && light.kind.x == 0u {
                let lambert = max(0.0, dot(diff_normal, to_light * inv_d));
                facing = COMBAT_WRAP + (1.0 - COMBAT_WRAP) * lambert;
            }
@if(FITTED_LIGHTS) {
            if light.aim.w > 0.0 {
                let out = dot(light.aim.xyz, -to_light * inv_d);
                cone = 0.33 + 0.67 * smoothstep(light.aim.w - 0.5, light.aim.w + 0.1, out);
            }
}
            lit_raw = light.color_multiplier.rgb * (light.color_multiplier.w * falloff * facing * cone);
            has_diff = max3(lit_raw) > FAINT;
        }
        var spec_add = vec3<f32>(0.0);
        var has_spec = false;
        if want_spec {
            var to_hl = to_light;
            var dist2 = diff_d2;
            var hl_falloff = point_falloff;
            var have_falloff = point_has_falloff;
            if half_len > 0.0 {
                to_hl = highlight_point(light, position, mirrored) - position;
                dist2 = dot(to_hl, to_hl);
                have_falloff = false;
            }
            if dist2 < r2 {
                if pbr_on {
@if(HAIR_SURFACE) {
                    // A blade behind hair shines through it.
                    let faces = true;
} @else {
                    let faces = dot(shade_normal, to_hl) > 0.0;
}
                    if faces {
                        if !have_falloff {
                            hl_falloff = fight_falloff_d2(dist2, radius);
                        }
                        let strength = light.color_multiplier.w * hl_falloff;
                        if strength * (PBR_SPEC_CAP * 3.0) > FAINT {
                            let inv_d = inverseSqrt(max(dist2, 1e-8));
                            // Skin, eyes, hair and fine cloth have highlights of
                            // their own, which only `ggx_spec` knows.
                            var spec = vec3<f32>(0.0);
@if(EYE_SURFACE || WET_LINE || HAIR_SURFACE || FINE_SURFACE || HAS_PAINT_COAT) {
                            spec = ggx_spec(shade_normal, view_dir, to_hl * inv_d, roughness, f0);
} @else {
                            spec = ggx_spec_fast(ggx_surf, shade_normal, view_dir, to_hl * inv_d);
}
                            if max3(spec) * strength > FAINT {
                                let lin_col = lights.linear_colors[min(i, MAX_LIGHTS - 1u)].rgb;
                                spec_add = lin_col * spec * (strength * 2.2);
                                has_spec = true;
                            }
                        }
                    }
                } else {
                    if !have_falloff {
                        hl_falloff = fight_falloff_d2(dist2, radius);
                    }
                    let base_strength = light.color_multiplier.w * hl_falloff;
                    if base_strength > FAINT {
                        let inv_d = inverseSqrt(max(dist2, 1e-8));
                        let halfway = safe_normalize(to_hl * inv_d + view_dir, geom_normal);
                        let shine = pow(max(dot(geom_normal, halfway), 0.0), HIGHLIGHT_POWER);
                        let strength = base_strength * shine;
                        if strength > FAINT {
                            let lin_col = lights.linear_colors[min(i, MAX_LIGHTS - 1u)].rgb;
                            spec_add = lin_col * (strength * HIGHLIGHT_GAIN * legacy_shiny);
                            has_spec = true;
                        }
                    }
                }
            }
        }
        if !has_diff && !has_spec {
            continue;
        }
        var vis = 1.0;
@if(!TRANSPARENT_SURFACE) {
@if(COMPUTE_SHADOW_RAYS) {
        if (sr_mask & (1u << i)) != 0u {
            let contrib = max(max3(lit_raw), max3(spec_add));
            if contrib > COMBAT_SHADOW_SKIP {
                let raw_vis = shadow_rays_combat_vis(sr, i);
                vis = mix(1.0, raw_vis, smoothstep(COMBAT_SHADOW_SKIP, COMBAT_SHADOW_FULL, contrib));
            }
        }
} @else {
        let contrib = max(max3(lit_raw), max3(spec_add));
        if (shadow_mask & (1u << i)) != 0u && contrib > COMBAT_SHADOW_SKIP {
            let samples = select(1u, 2u, (primary_bit & (1u << i)) != 0u);
            let raw_vis = light_visibility_samples(i, light, position, surface_normal, near, samples);
            vis = mix(1.0, raw_vis, smoothstep(COMBAT_SHADOW_SKIP, COMBAT_SHADOW_FULL, contrib));
        }
}
}
        if has_diff {
            let colour = select(
                select(params.diffuse.rgb, params.ambient.rgb, light.kind.x != 0u),
                vec3<f32>(1.0),
                is_room,
            );
            lit_sum = lit_sum + lit_raw * colour * vis;
        }
        if has_spec {
            spec_sum = spec_sum + spec_add * vis;
        }
    }
    return CombatResult(lit_sum, spec_sum);
}

// What a fight's lights add to the surface at `position` of room `room`,
// past the shadows of the characters `near` it. Under Ultra the walls,
// pillars and closed doors stop them too.
fn combat_lights(position: vec3<f32>, raw_normal: vec3<f32>, room: u32, near: Near, frag_xy: vec2<f32>) -> vec3<f32> {
@if(TILED_LIGHTS) {
    var mask = tile_combat_mask(frag_xy);
    if mask == 0u {
        return vec3<f32>(0.0);
    }
    let has_normal = dot(raw_normal, raw_normal) > 1e-8;
    let normal = normalize(select(vec3<f32>(0.0, 0.0, 1.0), raw_normal, has_normal));
    let surface_normal = select(vec3<f32>(0.0), normal, has_normal);
    var sum = vec3<f32>(0.0);
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        if !fight_reaches(light, room) {
            continue;
        }
        let lit = fight_light(light, position, normal, has_normal);
        if max3(lit) > FAINT {
            sum = sum + lit * light_visibility(i, light, position, surface_normal, near);
        }
    }
    return sum;
} @else {
    let cc = combat_light_count();
    if cc == 0u {
        return vec3<f32>(0.0);
    }
    let has_normal = dot(raw_normal, raw_normal) > 1e-8;
    let normal = normalize(select(vec3<f32>(0.0, 0.0, 1.0), raw_normal, has_normal));
    let surface_normal = select(vec3<f32>(0.0), normal, has_normal);
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < cc; i++) {
        let light = light_at(i);
        if light.kind.z != LIGHT_COMBAT || !fight_reaches(light, room) {
            continue;
        }
        // A light too faint here to show is not traced.
        let lit = fight_light(light, position, normal, has_normal);
        if max3(lit) > FAINT {
            sum = sum + lit * light_visibility(i, light, position, surface_normal, near);
        }
    }
    return sum;
}
}

// The point of a fight's light that a shiny surface at `position` mirrors
// toward the eye. `mirrored` is the eye's line of sight mirrored about the
// surface. A bolt lights from a line, and the point is where that line
// passes nearest the mirrored line of sight. So a bolt's highlight is a
// streak along the way it flies. Any other light is a point.
fn highlight_point(light: GpuLight, position: vec3<f32>, mirrored: vec3<f32>) -> vec3<f32> {
    let at = light.position_radius.xyz;
    let half = light.way.w;
    if half <= 0.0 {
        return at;
    }
    let way = light.way.xyz;
    let to_middle = at - position;
    let together = dot(mirrored, way);
    let apart = 1.0 - together * together;
    var along = 0.0;
    if apart > 1e-4 {
        along = (together * dot(mirrored, to_middle) - dot(way, to_middle)) / apart;
    }
    return at + way * clamp(along, -half, half);
}

// GGX microfacet highlights a fight's lights leave on a surface at `position`
// using `shade_normal` and `geom_normal` for shadow ray lifting.
fn fight_highlights_pbr(
    position: vec3<f32>,
    shade_normal: vec3<f32>,
    geom_normal: vec3<f32>,
    view_dir: vec3<f32>,
    roughness: f32,
    f0: vec3<f32>,
    room: u32,
    near: Near,
    frag_xy: vec2<f32>,
) -> vec3<f32> {
@if(TILED_LIGHTS) {
    var mask = tile_combat_mask(frag_xy);
    if mask == 0u {
        return vec3<f32>(0.0);
    }
    let mirrored = reflect(-view_dir, shade_normal);
    var sum = vec3<f32>(0.0);
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        if !fight_reaches(light, room) {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = highlight_point(light, position, mirrored) - position;
        let dist2 = dot(to_light, to_light);
        if dist2 >= radius * radius || dot(shade_normal, to_light) <= 0.0 {
            continue;
        }
        let inv_d = inverseSqrt(max(dist2, 1e-8));
        let distance = dist2 * inv_d;
        let spec = ggx_spec(shade_normal, view_dir, to_light * inv_d, roughness, f0);
        let strength = light.color_multiplier.w * fight_falloff(distance, radius);
        if max3(spec) * strength > FAINT {
            sum = sum + decode(light.color_multiplier.rgb) * spec * (strength * light_visibility(i, light, position, geom_normal, near));
        }
    }
    return sum * 2.2;
} @else {
    let cc = combat_light_count();
    if cc == 0u {
        return vec3<f32>(0.0);
    }
    let mirrored = reflect(-view_dir, shade_normal);
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < cc; i++) {
        let light = light_at(i);
        if light.kind.z != LIGHT_COMBAT || !fight_reaches(light, room) {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = highlight_point(light, position, mirrored) - position;
        let dist2 = dot(to_light, to_light);
        if dist2 >= radius * radius || dot(shade_normal, to_light) <= 0.0 {
            continue;
        }
        let inv_d = inverseSqrt(max(dist2, 1e-8));
        let distance = dist2 * inv_d;
        let spec = ggx_spec(shade_normal, view_dir, to_light * inv_d, roughness, f0);
        let strength = light.color_multiplier.w * fight_falloff(distance, radius);
        if max3(spec) * strength > FAINT {
            sum = sum + decode(light.color_multiplier.rgb) * spec * (strength * light_visibility(i, light, position, geom_normal, near));
        }
    }
    return sum * 2.2;
}
}

// The highlights a fight's lights leave on a shiny surface at `position`
// of room `room`, as linear light. A surface without normals has none.
fn fight_highlights(position: vec3<f32>, raw_normal: vec3<f32>, room: u32, near: Near, frag_xy: vec2<f32>) -> vec3<f32> {
@if(TILED_LIGHTS) {
    var mask = tile_combat_mask(frag_xy);
    if mask == 0u || dot(raw_normal, raw_normal) <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let normal = normalize(raw_normal);
    let to_eye = safe_normalize(view.world_position - position, vec3<f32>(0.0, 0.0, 1.0));
    let mirrored = reflect(-to_eye, normal);
    var sum = vec3<f32>(0.0);
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        if !fight_reaches(light, room) {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = highlight_point(light, position, mirrored) - position;
        let distance = length(to_light);
        if distance >= radius {
            continue;
        }
        let halfway = safe_normalize(to_light / max(distance, 1e-4) + to_eye, normal);
        let shine = pow(max(dot(normal, halfway), 0.0), HIGHLIGHT_POWER);
        let strength = light.color_multiplier.w * fight_falloff(distance, radius) * shine;
        if strength > FAINT {
            sum = sum + decode(light.color_multiplier.rgb) * (strength * light_visibility(i, light, position, normal, near));
        }
    }
    return sum * HIGHLIGHT_GAIN;
} @else {
    let cc = combat_light_count();
    if cc == 0u || dot(raw_normal, raw_normal) <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let normal = normalize(raw_normal);
    let to_eye = safe_normalize(view.world_position - position, vec3<f32>(0.0, 0.0, 1.0));
    let mirrored = reflect(-to_eye, normal);
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < cc; i++) {
        let light = light_at(i);
        if light.kind.z != LIGHT_COMBAT || !fight_reaches(light, room) {
            continue;
        }
        let radius = light.position_radius.w;
        let to_light = highlight_point(light, position, mirrored) - position;
        let distance = length(to_light);
        if distance >= radius {
            continue;
        }
        let halfway = safe_normalize(to_light / max(distance, 1e-4) + to_eye, normal);
        let shine = pow(max(dot(normal, halfway), 0.0), HIGHLIGHT_POWER);
        let strength = light.color_multiplier.w * fight_falloff(distance, radius) * shine;
        if strength > FAINT {
            sum = sum + decode(light.color_multiplier.rgb) * (strength * light_visibility(i, light, position, normal, near));
        }
    }
    return sum * HIGHLIGHT_GAIN;
}
}

// The light `lighting` with a fight's light `added` on it. The fight's
// light fills what is left below full through a soft shoulder. Each
// channel becomes 1 − (1 − l)·e^(−a/(1 − l)). The middle of a pool keeps
// rising toward full and never goes flat, as it did under a clamp.
fn add_fight_light(lighting: vec3<f32>, added: vec3<f32>) -> vec3<f32> {
    let room = max(vec3<f32>(1.0) - lighting, vec3<f32>(1e-4));
    return vec3<f32>(1.0) - room * exp(-max(added, vec3<f32>(0.0)) / room);
}
