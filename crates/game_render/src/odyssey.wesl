// Odyssey static geometry as the games' fixed-function path draws it: the
// diffuse texture modulated by the lightmap on the second UV set (the
// games multiply the two).
//
// Textures are bound as plain UNORM, so the multiply happens on the stored
// (gamma-encoded) values as on the original hardware, and the result is
// output as it is: the target keeps encoded values and blends them as the
// games' framebuffers did (`scene::encoded_view`).

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view, globals};
import bevy_pbr::render::mesh_functions::{get_world_from_local, get_tag};
import kjk::lighting::{flash, fog, fog_share};
import kjk::tone::{decode, encode, decode_22, encode_22};
@if(AO_DEBUG_NORMALS || (SAND_RELIEF && NORMAL_PREPASS)) import bevy_pbr::render::mesh_view_bindings::normal_prepass_texture;
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(ENHANCED_LIGHTING) import bevy_pbr::render::shadows::fetch_directional_shadow;
@if(ENHANCED_LIGHTING) import bevy_pbr::render::mesh_view_bindings::lights as plant_lights;
@if(MATERIAL_WEATHER) import kjk::rain_map;
@if(MATERIAL_WEATHER) import kjk::rain_ripples;
import kjk::odyssey_bindings::{
    ADD_FADE, ANIMATED_SLOTS, BAKED_GAIN, BAKED_GAIN_PROBES, BAKED_UNLIT_LIGHT, COMBAT_WRAP,
    CONTACT_SHADOWS_BIT, DARK_UNLIT, DISCARD_ZERO_ALPHA, ENHANCED_BIT, ENVMAP, EVEN_LIGHT,
    FIGHT_GAIN, FIGHT_GAIN_ENHANCED, FOG, GLOW_BY_ROOM, HAS_BUMPMAP, HAS_DIR_LIGHTMAP, HAS_LIGHTMAP,
    HAS_NORMAL_MAP, HAS_PBR_RM, INDIRECT_BAKE_BIT, LAMP_TEXELS, LIGHT_COMBAT, LIGHT_DYNAMIC_TYPE_ALL, LINEAR_LIGHTMAP,
    LINEAR_MAIN_BIT, LUMA, MODERN_WATER_BIT, ON_TOP, OPAQUE_ALPHA, OPAQUE_SURFACE, OPAQUE_TEXTURE,
    OPAQUE_WATER, PBR_BIT, PI, PROBED, PROBE_FLOOR, PROBE_SLOTS, PUNCH_THROUGH, PUNCH_THROUGH_CUT,
    RECOLOUR, ROOM, ROOM_GLOW, ROOM_LIGHTMAP, RT_DIRECT_BIT, RT_GI_BIT, SHADOWED, SHORE_WATER, SPLIT_LIGHT_BIT,
    SOFT_PARTICLES_BIT, SPHERE_ENVMAP, SSR_BIT, STATIC, TERM_ABOVE, TERM_FITTED, TERM_FLOOR,
    TERM_GLOW, TERM_LAMPS, TERM_MASK, TERM_PROBES, TERM_SIDES, TERM_WHOLE, UNLIT, VERTEX_ALPHA,
    VERTEX_LIGHT, VERTEX_LIGHT_ALONE, VIS_ROOMS, WATER, animated, base_sampler, base_texture,
    bump_normal_texture, dir_lightmap_texture, envmap_sampler, envmap_texture, lightmap_sampler,
    lightmap_texture, lights, params, pbr_rm_texture, probe_list, shadows, sphere_sampler,
    sphere_texture
};
@if(SHADOW_DEBUG) import kjk::odyssey_bindings::{tile_atlas, tile_sampler};
@if(MATERIAL_MAPS) import kjk::odyssey_bindings::{maps};
@if(MATERIAL_WEATHER) import kjk::odyssey_bindings::{rain_map_params, weather};
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) import kjk::odyssey_bindings::{ddgi, rt_direct};
@if(COMPUTE_SHADOW_RAYS) import kjk::odyssey_bindings::{shadow_rays_out};
import kjk::odyssey_helpers::{lamp_strength, max3, safe_normalize, sanitize_hdr, view_distance};
@if(!PARTICLE_SURFACE && WET_SURFACE) import kjk::odyssey_weather::{
    PUDDLE_TAG, WET_DECK_SSR_ROUGH, WET_FILM_COVER, WET_SHEEN_ROUGH, WET_SSR, plain_reflection, puddle_at, wet_surface
};
@if(MATERIAL_WEATHER) import kjk::odyssey_weather::{fog_colour_now, fog_range_now, rain_exposure};
@if(GROUND_LAYERS) import kjk::odyssey_ground::{
    GroundPixel, ground_bed, ground_boot, ground_boot_look, boot_water, ground_rim, ground_pool_out, ground_shading_normal, ground_shadow, ground_sparkle, sand_air, ground_stamp_out, ground_surface, ground_water_depth
};
@if(GROUND_LAYERS) import kjk::ground_compose::{ground, print_look};
@if(GROUND_LAYERS && (SAND_WIND || SAND_RELIEF)) import kjk::ground_compose::{ground_windy};
@if(SAND_RELIEF) import kjk::odyssey_ground::{quartz_at, quartz_dx, quartz_dy, quartz_normal};
@if(SAND_RELIEF) import kjk::ground_compose::{sand_summit, sand_land, sand_risen, dune_direction};
@if(SAND_RELIEF) import kjk::sand_relief::{DEEP_MOST_M, deep_gather, near_deep, sand_base, sand_bed, sand_depth, sand_light, sand_normal, sand_sky, sand_sun, sand_floor, sand_raised, sand_found, sand_eye_floor, sand_gather, sand_printed, sand_print_shadow, sand_lit, sand_lit_swell};
@if(SAND_RELIEF) import kjk::sand_switches::{FIND_ONCE};
@if(GROUND_LAYERS && ROCK_WALL) import kjk::odyssey_rock_wall::{
    wall, wall_foot_share, wall_porous, wall_hit_normal, wall_own, wall_surface, WallLayer
};
@if(GROUND_LAYERS && ROCK_WALL && BARK) import kjk::odyssey_rock_wall::{
    bark_foot_share, bark_frame, bark_moss_sheen, bark_px_moss, bark_shadow, bark_sky_exp,
    bark_sky_sheen, bark_ssr_strength, bark_wet, bark_wet_film, bark_wet_normal, bark_wet_roughness
};
@if(BUILT_SURFACE) import kjk::odyssey_built::{built_bounce, built_mirror, built_normal, built_pbr, built_surface, built_through};
@if(MOVING_BUILT) import kjk::odyssey_built::{MovedPlace, built_place, built_surface_moved};
import kjk::odyssey_micro_shadow::{surface_open};
import kjk::odyssey_remaster_helpers::{tex_glow_share, with_ground_map};
import kjk::odyssey_material_maps::{PbrProps, compute_shading_normal, derive_pbr, fold_squeeze};
@if(HAS_EMISSIVE_MAP) import kjk::odyssey_material_maps::{add_glow};
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) import kjk::odyssey_ray_gi::{ddgi_sample, rt_direct_sample};
@if(RAY_QUERIES) import kjk::odyssey_ray_shadows::{ray_pixel};
@if(RAY_QUERIES && RT_DIRECT_SHADING) import kjk::odyssey_ray_shadows::{ray_visibility};
@if(RAY_QUERIES && SHADOW_DEBUG) import kjk::odyssey_ray_shadows::{ray_debug};
import kjk::odyssey_light_list::{
    NO_OWNER, light_at, light_count, light_trial, mesh_owner, mesh_room, near_cut
};
import kjk::odyssey_shadows::{
    SUN_RAY_SOURCE, characters_only, light_visibility, near_casters, no_casters, untagged_owner
};
import kjk::odyssey_probes::{
    probe_has_light, probe_hybrid_meta, probe_indirect_linear, probe_is_character, probe_is_hybrid,
    probe_light, probe_light_above, probe_mirrored
};
import kjk::odyssey_ambient::{
    LIGHTMAP_OCCLUDED, ambient_open, apply_dark_room_lift, dark_room_light, room_light_kept
};
@if(!NON_ROOM_SURFACE && !COMPUTE_SHADOW_RAYS) import kjk::odyssey_room_shadow::{room_shadow};
@if(HIDE_SURFACE && HAS_HEIGHT_MAP) import kjk::odyssey_hide::{hide_pores};
@if(HIDE_SURFACE) import kjk::odyssey_hide::{
    hide_look, hide_bare, hide_cosines, hide_film, hide_glow, hide_mirror_lamp, hide_mirror_room, hide_own_shadow,
    hide_dark, hide_paint, hide_lost_spread, hide_pore_spread, hide_ready_shine, hide_shine_tint, hide_hue, hide_spread,
    hide_pore, hide_roughness, hide_shut, hide_soaked, hide_broad, hide_damp, hide_film_of, hide_damp_of, hide_soft, hide_soft_level, hide_squeezed, lid_room_shine,
    lid_shine, on_body
};
import kjk::odyssey_fight_lights::{
    add_fight_light, combat_lights_fused, fight_highlights, fight_highlights_pbr
};
import kjk::odyssey_fitted_lights::{FITTED_BOUNCE};
@if(FITTED_LIGHTS || RT_DIRECT_SHADING) import kjk::odyssey_fitted_lights::{
    character_lamp_limit, fitted_lights, fitted_room_scale, fitted_visibility
};
import kjk::odyssey_brdf::{ggx_spec, pbr_specular_scale};
import kjk::odyssey_surround::{Sides, light_on_bump, room_sides, sideways, surround_mirror};
@if(SUN_STENCIL) import kjk::odyssey_sun_stencil::{sun_stencil};
import kjk::odyssey_cloud_shade::{first_sun, second_sun};
@if(CLOUD_SHADE) import kjk::odyssey_cloud_shade::{stand_under_clouds};
@if(HAS_PAINT_COAT || WET_SURFACE) import kjk::odyssey_brdf::{
    COAT_SSR, ROCK_FILM_LAMP_GLINT, coat, rock_film_glint, rock_film_glint_at, rock_film_sky_glint
};
@if(HAS_HEIGHT_MAP) import kjk::odyssey_parallax::{
    parallax_can_shadow, parallax_hit, parallax_lamp_share, parallax_occlusion, parallax_shadow,
    parallax_uv, parallax_wall, parallax_wall_colour, parallax_wall_level
};
import kjk::odyssey_contact_shadow::{screen_contact_shadow};
import kjk::odyssey_doorway::{eye_in_cell, place_in_cell, way_in_world};
@if(DOORWAY) import kjk::odyssey_doorway::{through_doorway};
@if(EXTERIOR_SUN) import kjk::odyssey_exterior_sun::{sun_through_windows};
@if(EXTERIOR_SUN) import kjk::odyssey_shadows::{SUN_RADIUS};
import kjk::odyssey_water::{water_shine};
@if(FALL_SHEET) import kjk::odyssey_water_fall::{fall_flow_texel, fall_sheet};
@if(WATER_SURFACE && RIVER_SURFACE && FALL_FEET) import kjk::odyssey_water_fall::{foot_foam};
@if(WATER_SURFACE) import kjk::odyssey_water_field::{water_body, water_field_on, water_point};
@if(WATER_SURFACE) import kjk::odyssey_water_river::{river_ripples, river_set_at};
@if(WATER_SURFACE && RIVER_SURFACE) import kjk::odyssey_water_river::{water_river};
@if(WATER_SURFACE) import kjk::odyssey_water_body::{water_sea, water_sea_normal};
@if(WATER_SURFACE) import kjk::odyssey_water_shore::{water_shore};
@if(WATER_WET) import kjk::odyssey_water_wet::{
    water_liquid_bank_wet, water_liquid_glow, water_river_bank_wet, water_waterline,
    water_wet_colour, water_wet_roughness, water_wetness
};
@if(LIQUID_SURFACE) import kjk::odyssey_water_liquid::{liquid_mirror, water_liquid};
@if(LIQUID_SOLID) import kjk::odyssey_water_liquid::{water_liquid_solid};
@if(WATER_SURFACE) import kjk::odyssey_water::{
    WaterShade, sample_cellular_foam, sample_water_sdf, shore_coast_warp_m, water_caustics, water_modern,
    water_modern_core
};
import kjk::odyssey_lightmap::{sample_lightmap_bicubic};
@if(OVERDRAW_DEBUG) import kjk::odyssey_overdraw::{overdraw_colour};
@if(!PARTICLE_SURFACE && WOUND_CAP) import kjk::odyssey_wound::{eval_wound_cap};

@if(RAY_QUERIES) enable wgpu_ray_query;

@if(DETAIL_NORMAL) {
// The normal the surface is shaded with, for the reflections
// (`detail_normals.rs`). Zero where the surface has none.
var<private> detail_normal: vec3<f32>;
}

// The reflections' code in the frame's alpha (`ssr.wesl`) holds, above its
// roughness and strength bins, how much sky this texel sees: 0 where that
// is not known, else 1 to 6 for none to all of it. In an area with a rain
// map it is how open the texel is to the sky straight above it, as the rain
// falls (`rain_exposure`): a floor in a shaded canyon sees the sky, a floor
// under a roof does not. Elsewhere it is the share of the sun the bake found
// reaching the texel (a `.klm` lightmap's alpha). The reflection pass reads
// it only where the area's reflection file asks for specular occlusion. A
// dither between two levels, new each frame, spreads the six levels into a
// smooth fade under TAA.
fn sky_bin(pixel: vec2<f32>, known: bool, sky_seen: f32) -> u32 {
    if !known {
        return 0u;
    }
    let dither = fract(dot(pixel, vec2<f32>(0.7548777, 0.5698403)) + f32(globals.frame_count % 64u) * 0.618034);
    return 1u + u32(clamp(floor(clamp(sky_seen, 0.0, 1.0) * 5.0 + dither), 0.0, 5.0));
}

@if(WET_SURFACE) {
// Rain's film of water between the puddles (`wet_surface`): x its share,
// y its roughness, z the paint's own coat under it. Zero where it is dry.
var<private> wet_film: vec3<f32>;
// The film's share before it thins with distance and in the hollows
// (`WetSurface::film_whole`), for the broad sheen of wet ground.
var<private> wet_sheen_share: f32;
var<private> print_sky: vec3<f32>;
}

@if(COMPUTE_SHADOW_RAYS) {
fn shadow_rays_read(pixel_xy: vec2<f32>) -> vec4<u32> {
    if (shadow_rays_out.dims_flags.z & 1u) == 0u {
        return vec4<u32>(0u);
    }
    let vp = shadow_rays_out.vp_bounds;
    if abs(view.main_pass_viewport.z - vp.z) > 1.5
        || abs(view.main_pass_viewport.w - vp.w) > 1.5
        || abs(view.main_pass_viewport.x - vp.x) > 1.5
        || abs(view.main_pass_viewport.y - vp.y) > 1.5
    {
        return vec4<u32>(0u);
    }
    let dims = shadow_rays_out.dims_flags.xy;
    let p = vec2<i32>(floor(pixel_xy - vp.xy));
    if p.x < 0 || p.y < 0 || u32(p.x) >= dims.x || u32(p.y) >= dims.y {
        return vec4<u32>(0u);
    }
    let tiles_x = (dims.x + 7u) >> 3u;
    let px = u32(p.x);
    let py = u32(p.y);
    let idx = (((py >> 3u) * tiles_x + (px >> 3u)) << 6u) | ((py & 7u) << 3u) | (px & 7u);
    let out_cap = max(arrayLength(&shadow_rays_out.pixels), 1u) - 1u;
    return shadow_rays_out.pixels[min(idx, out_cap)];
}

fn shadow_rays_char_vis(sr: vec4<u32>, light_idx: u32) -> f32 {
    if (sr.x & 0x80000000u) == 0u {
        return 1.0;
    }
    if (sr.z & 0xffu) == light_idx {
        return f32(sr.y & 0xffu) * (1.0 / 255.0);
    }
    if ((sr.z >> 8u) & 0xffu) == light_idx {
        return f32((sr.y >> 8u) & 0xffu) * (1.0 / 255.0);
    }
    if ((sr.z >> 16u) & 0xffu) == light_idx {
        return f32((sr.y >> 16u) & 0xffu) * (1.0 / 255.0);
    }
    if ((sr.z >> 24u) & 0xffu) == light_idx {
        return f32((sr.y >> 24u) & 0xffu) * (1.0 / 255.0);
    }
    return 1.0;
}
}

@if(PARTICLE_SURFACE) {
fn shade(in: VertexOutput, is_front: bool) -> vec4<f32> {
@if(OVERDRAW_PRE_DISCARD) {
    return overdraw_colour();
}
    let moving = animated[min(params.slot, ANIMATED_SLOTS - 1u)];
@if(SLOT_TINT) {
    // A material tinted through its slot (`material::Animated::tint`).
    let tint = vec4<f32>(params.tint.rgb * moving.illum_alpha.rgb, params.tint.a * moving.illum_alpha.a);
} @else {
    let tint = vec4<f32>(params.tint.rgb, params.tint.a * moving.illum_alpha.a);
}
@if(VERTEX_UVS_A) {
    let uv = in.uv + params.uv_offset + moving.uv.xy;
} @else {
    let uv = vec2<f32>(0.0);
}
    var texel = textureSampleBias(base_texture, base_sampler, uv, view.mip_bias);
    if (params.flags & OPAQUE_TEXTURE) != 0u {
        texel.a = 1.0;
    }
    var shade_tint = tint;
    if (params.flags & RECOLOUR) != 0u {
        let high = max(texel.r, max(texel.g, texel.b));
        let low = min(texel.r, min(texel.g, texel.b));
        texel = vec4<f32>(vec3<f32>(low) + (high - low) * tint.rgb, texel.a);
        shade_tint = vec4<f32>(1.0, 1.0, 1.0, tint.a);
    }
    let base = texel * shade_tint;
    var alpha = select(base.a, 1.0, (params.flags & OPAQUE_ALPHA) != 0u);
@if(VERTEX_COLORS) {
    if (params.flags & VERTEX_ALPHA) != 0u {
        alpha = alpha * in.color.a;
    }
}
@if(NEAR_CUT) {
    if near_cut(in.instance_index, in.world_position.xyz) {
        discard;
    }
}
@if(ALPHA_TEST) {
    if (params.flags & DISCARD_ZERO_ALPHA) != 0u && alpha == 0.0 {
        discard;
    }
    if (params.flags & PUNCH_THROUGH) != 0u && alpha <= PUNCH_THROUGH_CUT {
        discard;
    }
}
@if(SRC_ALPHA_BLEND) {
    if alpha <= 0.001 {
        discard;
    }
}
    var colour = base.rgb;
@if(VERTEX_COLORS) {
    if params.diffuse.w != 4.0 {
        colour = colour * in.color.rgb;
    }
}
@if(ADDITIVE_BLEND) {
    if (params.flags & FOG) == 0u && max3(colour) <= 0.001 {
        discard;
    }
}
@if(OVERDRAW_DEBUG) {
    return overdraw_colour();
}
@if(ENHANCED_LIGHTING) {
    let enhanced = (lights.enhanced & ENHANCED_BIT) != 0u;
@if(LEGACY_BLEND) {
    let linear_output = false;
} @else {
@if(MULTISAMPLED) {
    let linear_output = false;
} @else {
    let linear_output = (lights.enhanced & LINEAR_MAIN_BIT) != 0u && (params.flags & ON_TOP) == 0u;
}
}
    if linear_output {
        colour = decode_22(colour);
    }
} @else {
    let enhanced = false;
    let linear_output = false;
}
@if(VERTEX_COLORS) {
    if (params.flags & VERTEX_ALPHA) == 0u {
        colour = colour * in.color.a;
    }
}
    if (params.flags & FOG) != 0u
        && (enhanced || (params.flags & (OPAQUE_SURFACE | DISCARD_ZERO_ALPHA)) != 0u)
    {
@if(MATERIAL_WEATHER) {
        let fog_dist = length(in.world_position.xyz - eye_in_cell());
        let fog_range = fog_range_now();
        let fog_amount = fog_share(vec4<f32>(fog_range, select(vec2<f32>(0.0), params.fog_range.zw, enhanced)), params.fog_color.w, fog_dist);
        if fog_amount > 0.0 {
            if linear_output {
                let base_lin = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
                let over_lin = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
                let fogged_gamma = mix(encode_22(base_lin), fog_colour_now(), fog_amount);
                colour = decode_22(fogged_gamma) + over_lin * (1.0 - fog_amount);
            } else {
                colour = mix(colour, fog_colour_now(), fog_amount);
            }
        }
} @else {
        let fog_dist = length(in.world_position.xyz - eye_in_cell());
        let fog_amount = fog_share(vec4<f32>(params.fog_range.xy, select(vec2<f32>(0.0), params.fog_range.zw, enhanced)), params.fog_color.w, fog_dist);
        if fog_amount > 0.0 {
            if linear_output {
                let base_lin = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
                let over_lin = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
                let fogged_gamma = mix(encode_22(base_lin), params.fog_color.rgb, fog_amount);
                colour = decode_22(fogged_gamma) + over_lin * (1.0 - fog_amount);
            } else {
                colour = mix(colour, params.fog_color.rgb, fog_amount);
            }
        }
}
    }
    if (params.flags & ADD_FADE) != 0u {
        colour = colour * clamp(tint.a, 0.0, 1.0);
    }
@if(ENHANCED_LIGHTING) {
    if enhanced && (lights.enhanced & SOFT_PARTICLES_BIT) != 0u
        && (params.flags & (OPAQUE_SURFACE | DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA)) == 0u
        && (params.flags & ON_TOP) == 0u
    {
@if(DEPTH_PREPASS) {
        if params.glow.w <= 0.5 {
            let sp_min = vec2<i32>(view.viewport.xy);
            let sp_max = max(
                min(
                    vec2<i32>(view.viewport.xy + view.viewport.zw),
                    vec2<i32>(textureDimensions(depth_prepass_texture)),
                ) - vec2<i32>(1),
                sp_min,
            );
@if(HALF_SIZE_PARTICLES) {
            // A particle drawn into the half-size texture (`effects_quality`)
            // covers two by two pixels of the full-size depth prepass. Take
            // the nearest (max in reversed-Z) of all four pixels so soft fade
            // matches `effects_quality.wesl`'s `downsample` depth test.
            let sp_base = vec2<i32>(floor(in.position.xy) * 2.0);
            let bg_depth = max(
                max(
                    textureLoad(depth_prepass_texture, clamp(sp_base, sp_min, sp_max), 0i),
                    textureLoad(depth_prepass_texture, clamp(sp_base + vec2<i32>(1, 0), sp_min, sp_max), 0i),
                ),
                max(
                    textureLoad(depth_prepass_texture, clamp(sp_base + vec2<i32>(0, 1), sp_min, sp_max), 0i),
                    textureLoad(depth_prepass_texture, clamp(sp_base + vec2<i32>(1, 1), sp_min, sp_max), 0i),
                ),
            );
} @else {
            let sp_tap = clamp(vec2<i32>(in.position.xy), sp_min, sp_max);
            let bg_depth = textureLoad(depth_prepass_texture, sp_tap, 0i);
}
            if bg_depth > 1e-6 {
                let depth_diff = view_distance(bg_depth) - view_distance(in.position.z);
                let soft = smoothstep(0.0, 0.42, max(depth_diff, 0.0));
                alpha = alpha * soft;
            }
        }
}
        // Particles whose vertex colours hold the room's light already
        // (`particle_light.rs`) skip the area's flat ambient. The numbers
        // of this tint are copied in `particle_light::old_tint`.
        if (params.flags & VERTEX_ALPHA) != 0u && (params.flags & UNLIT) != 0u && params.glow.x <= 1.0
            && params.glow.z < 0.5 && params.glow.w <= 0.5
        {
            var amb_src = params.world_ambient.rgb;
            if linear_output {
                amb_src = decode_22(amb_src);
            }
            let amb_tint = clamp(amb_src * 1.45 + vec3<f32>(0.22), vec3<f32>(0.24), vec3<f32>(1.0));
            colour = colour * mix(vec3<f32>(1.0), amb_tint, 0.45);
        }
    }
    if enhanced && params.glow.x != 1.0 {
        var glow_scale = params.glow.x;
        if linear_output {
            glow_scale = pow(max(params.glow.x, 0.0), 2.2);
        }
        colour = colour * glow_scale;
    }
    if linear_output {
        colour = sanitize_hdr(colour);
    }
}
    return vec4<f32>(colour, alpha);
}
} @else {
// The flags of a surface that `shade` draws from its texture, tint and
// vertex colour alone: it is unlit and blended, and none of the other
// flags here is set.
// How much deeper creases get for each share of area the pose takes away.
const FOLD_DEPTH: f32 = 7.0;
const PLAIN_UNLIT_MASK: u32 = UNLIT | ROOM | ENVMAP | HAS_LIGHTMAP | WATER | OPAQUE_WATER
    | SHORE_WATER | SHADOWED | HAS_PBR_RM | OPAQUE_SURFACE;

// How strongly the suns mirror in a surface. Dry sand's lit ripples shine
// less. The grains' own glints are added apart from it.
@if(SAND_RELIEF) const SUN_SHINE: f32 = 0.70;
@if(!SAND_RELIEF) const SUN_SHINE: f32 = 1.0;

fn finish_surface(
    in: VertexOutput,
    lit: vec3<f32>,
    coverage: f32,
    tint: vec4<f32>,
    linear_output: bool,
    enhanced: bool,
    water: bool,
) -> vec4<f32> {
    var colour = lit;
    var alpha = coverage;
@if(!WOUND_CAP) {
@if(VERTEX_COLORS) {
    // Effect primitives carry a colour and fading alpha per vertex (the
    // saber trail); on additive surfaces the alpha scales what is added,
    // on vertex-alpha ones it fades the blend. A placeable's baked light is
    // no colour of its surface (`VERTEX_LIGHT`).
    // A creature's colours hold its places at rest (`fold_squeeze`).
    if (params.flags & VERTEX_LIGHT) != 0u || params.diffuse.w == 4.0 {
    } else if (params.flags & VERTEX_ALPHA) != 0u {
        var vcol = in.color.rgb;
        if linear_output {
            vcol = decode_22(vcol);
        }
        colour = colour * vcol;
        alpha = alpha * in.color.a;
    } else {
        var vcol = in.color.rgb;
        if linear_output {
            vcol = decode_22(vcol);
        }
        colour = colour * vcol * in.color.a;
    }
}
}
    let fog_active = (params.flags & FOG) != 0u
        && (enhanced || (params.flags & (OPAQUE_SURFACE | DISCARD_ZERO_ALPHA)) != 0u);
    if fog_active {
@if(MATERIAL_WEATHER) {
        let fog_dist = length(in.world_position.xyz - eye_in_cell());
        let fog_range = fog_range_now();
        var fog_amount = fog_share(vec4<f32>(fog_range, select(vec2<f32>(0.0), params.fog_range.zw, enhanced)), params.fog_color.w, fog_dist);
        // How much of the light over 1 the fog keeps: a look file's fog of
        // low ground leaves the far sky's lamps brighter.
        var hdr_keep = 1.0 - fog_amount;
        // The fog that fills low ground, such as a pit, under the look
        // file's `height_fog_density`.
        if linear_output && weather.area.z > 0.001 {
            // A look file can thin the fog over the far sky
            // (`look_file::AreaLook::sky_fog`).
            let sky_t = select(0.0, smoothstep(weather.sky.x, weather.sky.y, fog_dist), weather.sky.y > 0.0);
            let pit_depth = max(weather.area.w - in.world_position.y, 0.0);
            let pit_t = clamp(pit_depth / 14.0, 0.0, 1.0);
            let dist_t = smoothstep(24.0, 160.0, fog_dist);
            let density = weather.area.z * select(1.0, rain_map_params.fog.z, rain_map_params.weather.w > 0.5);
            let hf = 1.0 - exp(-density * (pit_t * pit_t * 2.6 + dist_t * 0.52));
            let near_fog = max(fog_amount, clamp(hf, 0.0, 0.82));
            let sky_fog = min(fog_amount, weather.sky.z);
            fog_amount = mix(near_fog, sky_fog, sky_t);
            hdr_keep = mix(1.0 - fog_amount * 0.35, 1.0, sky_t);
        }
        if fog_amount > 0.0 {
            if linear_output {
                // Blend [0, 1] perceptually so distant fog matches Classic contrast
                // instead of washing out shadow detail in linear light.
                let base_lin = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
                let over_lin = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
                let fogged_gamma = mix(encode_22(base_lin), fog_colour_now(), fog_amount);
                colour = decode_22(fogged_gamma) + over_lin * hdr_keep;
            } else {
                colour = mix(colour, fog_colour_now(), fog_amount);
            }
        }
} @else {
        let fog_dist = length(in.world_position.xyz - eye_in_cell());
        let fog_amount = fog_share(vec4<f32>(params.fog_range.xy, select(vec2<f32>(0.0), params.fog_range.zw, enhanced)), params.fog_color.w, fog_dist);
        if fog_amount > 0.0 {
            if linear_output {
                // Blend [0, 1] perceptually so distant fog matches Classic contrast
                // instead of washing out shadow detail in linear light.
                let base_lin = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
                let over_lin = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
                let fogged_gamma = mix(encode_22(base_lin), params.fog_color.rgb, fog_amount);
                colour = decode_22(fogged_gamma) + over_lin * (1.0 - fog_amount);
            } else {
                colour = mix(colour, params.fog_color.rgb, fog_amount);
            }
        }
}
    }
    // The own body near the first-person eye is cut away (`near_cut`), gated
    // behind `NEAR_CUT` so every other opaque mesh compiles without `discard`
    // and keeps hardware Early-Z.
@if(NEAR_CUT) {
    if near_cut(in.instance_index, in.world_position.xyz) {
        discard;
    }
}
    // Alpha 0 (the vertex's included: a punch-through particle faded out)
    // hides nothing behind it.
@if(ALPHA_TEST) {
@if(!ALPHA_TO_COVERAGE) {
    if (params.flags & DISCARD_ZERO_ALPHA) != 0u && alpha == 0.0 {
        discard;
    }
    if (params.flags & PUNCH_THROUGH) != 0u && alpha <= PUNCH_THROUGH_CUT {
        discard;
    }
}
}
    // An added surface a clip fades (the swoop's thruster cards, its start
    // lights' flares) adds by the alpha it keys (`faded_additive`).
    if (params.flags & ADD_FADE) != 0u {
        colour = colour * clamp(tint.a, 0.0, 1.0);
    }
@if(ENHANCED_LIGHTING) {
    if enhanced && (lights.enhanced & SOFT_PARTICLES_BIT) != 0u && !water
        && (params.flags & (OPAQUE_SURFACE | DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA)) == 0u
        && (params.flags & ON_TOP) == 0u
    {
        // Particles whose vertex colours hold the room's light already
        // (`particle_light.rs`) skip the area's flat ambient. The numbers
        // of this tint are copied in `particle_light::old_tint`.
        if (params.flags & VERTEX_ALPHA) != 0u && (params.flags & UNLIT) != 0u && params.glow.x <= 1.0
            && params.glow.z < 0.5 && params.glow.w <= 0.5
        {
            var amb_src = params.world_ambient.rgb;
            if linear_output {
                amb_src = decode_22(amb_src);
            }
            let amb_tint = clamp(amb_src * 1.45 + vec3<f32>(0.22), vec3<f32>(0.24), vec3<f32>(1.0));
            colour = colour * mix(vec3<f32>(1.0), amb_tint, 0.45);
        }
    }
    // An effect that glows is brighter than white under Enhanced lighting,
    // and bloom spreads what is in bright areas (`rolloff.rs`).
    if enhanced && params.glow.x != 1.0 {
        var glow_scale = params.glow.x;
        if linear_output {
            glow_scale = pow(max(params.glow.x, 0.0), 2.2);
        }
        colour = colour * glow_scale;
    }
}
    return vec4<f32>(colour, alpha);
}

// The table integrates diffuse light around cylinders of increasing
// curvature. Stay inside the end texels even with a repeating sampler.
fn skin_diffusion(cosine: f32, curvature: f32) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(dir_lightmap_texture));
    let coord = vec2<f32>(saturate(cosine * 0.5 + 0.5), curvature);
    return textureSampleLevel(dir_lightmap_texture, base_sampler, (coord * (size - 1.0) + 0.5) / size, 0.0).rgb;
}

struct SurfaceLight {
    diffuse: vec3<f32>,
    shine: vec3<f32>,
}

// `skin.a` is the roughness of a creature's hide. A person's skin does not read it.
fn skin_light(n: vec3<f32>, smooth_n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, skin: vec4<f32>) -> SurfaceLight {
    let nl = dot(n, l);
    // Average the cosine over a finite spread of incident directions.
    // The quadratic joins the unfiltered cosine with the same slope.
@if(HIDE_SURFACE) {
    // Steep creases lit by two normals split into red and green specks.
    let softness = 0.12;
} @else {
    let softness = 0.75;
}
    let soft_n = safe_normalize(mix(n, smooth_n, softness), n);
@if(HIDE_SURFACE) {
    var cosine = vec3<f32>(dot(soft_n, l), nl, nl);
    if on_body() {
        cosine = hide_cosines(n, l);
    }
} @else {
    let cosine = vec3<f32>(dot(soft_n, l), nl, nl);
}
    let width = vec3<f32>(0.54, 0.46, 0.45) * (1.0 + 0.3 * skin.r);
    let edge = max(width - abs(cosine), vec3<f32>(0.0));
    let spread = edge * edge / (4.0 * width);
@if(HIDE_SURFACE) {
    let profile = vec3<f32>(skin_diffusion(cosine.r, skin.r).r, skin_diffusion(cosine.g, skin.r).gb);
} @else {
    let profile = vec3<f32>(skin_diffusion(cosine.r, skin.r).r, skin_diffusion(nl, skin.r).gb);
}
    // Combine the two lifts without adding the full overlap twice.
    let direct = max(cosine, vec3<f32>(0.0));
    let scatter = max(profile - direct, vec3<f32>(0.0));
    let diffuse = direct + sqrt(scatter * scatter + spread * spread);
    let through = skin.b * skin.g * saturate(-nl) * vec3<f32>(0.32, 0.095, 0.068);
    let h = safe_normalize(v + l, n);
    let nh = saturate(dot(n, h));
    let fresnel = 0.028 + 0.972 * pow(1.0 - saturate(dot(v, h)), 5.0);
    // Each Blinn lobe carries the same energy before mixing.
    let lobes = mix(3.0 * pow(nh, 22.0), 18.0 * pow(nh, 142.0), 0.10);
    var shine = skin.b * skin.b * fresnel * lobes * saturate(nl);
@if(HIDE_SURFACE) {
    if on_body() {
        shine = hide_mirror_lamp(n, smooth_n, v, l, skin.a);
    } else {
        shine = skin.b * skin.b * lid_shine(n, smooth_n, v, l, skin.a);
    }
}
@if(HIDE_SURFACE) {
    if on_body() {
        return SurfaceLight(diffuse + through, shine * hide_shine_tint());
    }
}
    return SurfaceLight(diffuse + through, vec3<f32>(shine));
}

// Two front projections share the atlas. Each iris spans about 40% of
// its square. The lid follows the opening in the rest pose.
struct Eye {
    colour: vec3<f32>,
    iris_n: vec3<f32>,
    cornea: vec3<f32>,
    exposure: f32,
    camera_glint: f32,
}

fn eye_surface(uv: vec2<f32>, position: vec3<f32>, n: vec3<f32>, v: vec3<f32>) -> Eye {
    let dx = dpdx(position);
    let dy = dpdy(position);
    let du = dpdx(uv);
    let dv = dpdy(uv);
    // Recover metres per UV unit before normalizing. At close range
    // the unscaled derivatives fall below safe_normalize's threshold.
    let jacobian = du.x * dv.y - du.y * dv.x;
    let inverse = sign(jacobian) / max(abs(jacobian), 1e-12);
    // Project the triangle tangents onto the smooth surface so the
    // pupil and the reflection stay continuous across triangle edges.
    let u_axis = (dx * dv.y - dy * du.y) * inverse;
    let v_axis = (dy * du.x - dx * dv.x) * inverse;
    let right = safe_normalize(u_axis - n * dot(u_axis, n), view.world_from_view[0].xyz);
    let up = safe_normalize(v_axis - n * dot(v_axis, n), view.world_from_view[1].xyz);
    let centre = vec2<f32>(select(0.25, 0.75, uv.x >= 0.5), 0.422);
    let radius = vec2<f32>(0.0982, 0.2183);
    let q = (uv - centre) / radius;
    let r = length(q);
    let cap = saturate(1.0 - dot(q, q));
    // The projected iris recedes most at the pupil. Keep the rim fixed.
    // Bend the view ray into the aqueous humour. Its slope stays
    // finite even at the edge of the globe.
    let ray = refract(-v, n, 0.75);
    let slope = vec2<f32>(dot(ray, right), dot(ray, up)) / max(0.6, -dot(ray, n));
    let sample_uv = uv + radius * slope * (0.28 * cap);
    let depth_r = length((sample_uv - centre) / radius);
    let iris = textureSampleGrad(base_texture, base_sampler, sample_uv, du, dv).rgb;
    let blur = textureSampleGrad(base_texture, base_sampler, sample_uv, du * 6.0, dv * 6.0).rgb;
    let fibres = smoothstep(0.38, 0.45, depth_r) * (1.0 - smoothstep(0.89, 1.0, depth_r));
    let height = fibres * clamp(dot(iris - blur, LUMA) / max(dot(blur, LUMA), 0.05), -0.5, 0.5);
    let tx = cross(dy, n);
    let ty = cross(n, dx);
    let det = dot(dx, tx);
    let gradient = (tx * dpdx(height) + ty * dpdy(height)) * sign(det) / max(abs(det), 1e-12);
    let iris_n = safe_normalize(n - gradient * 0.000075, n);
    let crescent = smoothstep(0.1, 0.8, -q.y / max(r, 0.001)) * smoothstep(0.48, 0.76, r) * fibres;
    // Both lid arcs are measured in projected iris radii at rest.
    let x2 = q.x * q.x;
    let upper = 0.55 - 0.14 * x2 - q.y;
    let lower = q.y + 0.97 - 0.095 * x2;
    let top = mix(0.38, 1.0, smoothstep(-0.04, 0.85, upper));
    let edge = 1.0 - 0.52 * smoothstep(1.25, 2.65, r);
    let exposure = top * edge * mix(0.62, 1.0, smoothstep(-0.04, 0.32, lower));

    // Keep the normal turning outwards beyond the limbus. Fading
    // the tilt too quickly stretches a reflected lamp into a stripe.
    let bulge = 0.36 / (1.0 + 0.40 * dot(q, q));
    let cornea = safe_normalize(n + (right * q.x + up * q.y) * bulge, n);
    let camera_light = normalize(v - 0.34 * view.world_from_view[0].xyz + 0.36 * view.world_from_view[1].xyz);
    let half_way = normalize(v + camera_light);
    // Limit the camera reflection to the corneal cap at grazing angles.
    let offset = vec2<f32>(dot(half_way, right), dot(half_way, up));
    let delta = q - 1.15 * offset;
    let d2 = dot(delta, delta);
    let glint = exp(-118.0 * d2) + 0.075 * exp(-18.0 * d2);
    // The thin film above the lower lid catches a narrow strip of light.
    let film = exp(-850.0 * (lower - 0.085) * (lower - 0.085));
    let wet = film * (1.0 - smoothstep(0.45, 2.1, abs(q.x)));
    return Eye(iris * (1.0 + 0.40 * crescent) * exposure, iris_n, cornea, exposure, glint + 0.19 * wet);
}

fn eye_reflection(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> f32 {
    let h = safe_normalize(v + l, n);
    let nh = saturate(dot(n, h));
    let fresnel = 0.025 + 0.975 * pow(1.0 - saturate(dot(v, h)), 5.0);
    return fresnel * (23.0 * pow(nh, 820.0) + 1.6 * pow(nh, 68.0)) * saturate(dot(n, l));
}

// A lamp supplies one reflection. Skin and eyes have their own lobes.
// The other materials use the mapped normal, including the clear coat
// already prepared for this fragment.
fn lamp_response(
    n: vec3<f32>, geom: vec3<f32>, v: vec3<f32>, l: vec3<f32>, facing: f32,
    pbr: PbrProps, mapped: bool, skin_on: bool, skin: vec4<f32>, eye_on: bool, eye: Eye,
) -> SurfaceLight {
    if skin_on {
        return skin_light(n, geom, v, l, skin);
    }
    var shine = vec3<f32>(0.0);
    if eye_on {
        shine = vec3<f32>(eye.exposure * eye_reflection(eye.cornea, v, l));
    } else if mapped {
        // The game gives a white Lambert surface unit response head on.
        // Match that convention for GGX, which includes the divisor pi.
        shine = ggx_spec(n, v, l, pbr.roughness, pbr.f0) * (PI * pbr.cavity * pbr_specular_scale());
    }
    return SurfaceLight(vec3<f32>(facing), shine);
}

fn shade(in: VertexOutput, is_front: bool) -> vec4<f32> {
@if(OVERDRAW_PRE_DISCARD) {
    return overdraw_colour();
}
@if(RAY_QUERIES) {
    ray_pixel = floor(in.position.xy);
}
    // Its slot's values over its own (slot 0, none, leaves them).
    let moving = animated[min(params.slot, ANIMATED_SLOTS - 1u)];
@if(TWO_SIDED) {
    let side = select(moving.sides.y, moving.sides.x, is_front);
    if side <= 0.0 {
        discard;
    }
} @else {
    let side = 1.0;
}
@if(SLOT_TINT) {
    // A material tinted through its slot (`material::Animated::tint`).
    let tint = vec4<f32>(params.tint.rgb * moving.illum_alpha.rgb, params.tint.a * moving.illum_alpha.a * side);
} @else {
    let tint = vec4<f32>(params.tint.rgb, params.tint.a * moving.illum_alpha.a * side);
}
    // `uv_surface` is where the fragment lies on the surface, and `uv` where
    // the view ray meets the height map under it (`parallax_uv`).
@if(VERTEX_UVS_A) {
@if(HAS_HEIGHT_MAP) {
    let uv_surface = in.uv + params.uv_offset + moving.uv.xy;
    let uv = parallax_uv(
        uv_surface,
        in.world_position.xyz,
        dpdx(in.world_position.xyz),
        dpdy(in.world_position.xyz),
        dpdx(uv_surface),
        dpdy(uv_surface),
    );
} @else {
    let uv = in.uv + params.uv_offset + moving.uv.xy;
    let uv_surface = uv;
}
} @else {
    let uv = vec2<f32>(0.0);
    let uv_surface = uv;
}
@if(VERTEX_UVS_B) {
    let uv2 = in.uv_b;
} @else {
    let uv2 = vec2<f32>(0.0);
}
@if(!WOUND_CAP) {
    // The view's mip bias (none but under TAA or DLSS, which draw fewer
    // pixels a frame than they show) keeps the texture as sharp as the
    // frame shown. The lightmap and the env map take none: they are soft
    // light, not the surface's detail.
    var texel = textureSampleBias(base_texture, base_sampler, uv, view.mip_bias);
@if(FALL_SHEET) {
    // A fall's layer runs at the speed of falling water (`fall_flow_texel`).
    texel = fall_flow_texel(in.world_position.xyz, in.uv, texel);
}
@if(GROUND_LAYERS) {
    // The ground's surfaces in place of KOTOR's texture, unless a view
    // asks for KOTOR's (`ground::GroundView::Kotor`).
@if(ROCK_WALL) {
    let ground_on = wall.params.blend.z > 0.5 && u32(wall.params.info.z) != 3u;
} @else {
    let ground_on = ground.blend.z > 0.5 && u32(ground.info.z) != 3u;
}
    var ground_px = GroundPixel(vec3<f32>(0.0), vec2<f32>(0.0), 0.88, 1.0);
    if ground_on {
        var lit = 1.0;
@if(HAS_LIGHTMAP_TEX && VERTEX_UVS_B) {
        if (params.flags & HAS_LIGHTMAP) != 0u {
            lit = dot(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0).rgb, LUMA);
        }
}
        let face = safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
        let eye = safe_normalize(eye_in_cell() - in.world_position.xyz, face);
        // A rock wall binds its own rock params (`wall`) alongside the area's
        // ground (`ground`), so the soil bank at its foot runs the exact same
        // ground shader as the floor.
@if(ROCK_WALL) {
        var contact = 1.0;
@if(VERTEX_TANGENTS && !BARK) {
        contact = in.world_tangent.w;
}
@if(VERTEX_TANGENTS && BARK) {
        // A tree's tangent carries its bark's scale and its height over the
        // tree's foot (`surface_bark`).
        contact = bark_frame(in.world_tangent, uv, length(eye_in_cell() - in.world_position.xyz));
}
@if(OWN_SURFACE) {
        // A stone, slab or root of the ground's pieces (`ground_stones`):
        // its own texture and maps are the rock, and the wall's code gives
        // it moss on top and the floor's surface at its foot.
        let own_bump = textureSampleBias(bump_normal_texture, base_sampler, uv, view.mip_bias);
        let own_normal = compute_shading_normal(
            face,
            uv,
            own_bump,
            dpdx(in.world_position.xyz),
            dpdy(in.world_position.xyz),
            dpdx(uv),
            dpdy(uv),
        );
        var own_rm = vec4<f32>(0.82, 0.0, 1.0, 1.0);
@if(HAS_PBR_RM_TEX) {
        if (params.flags & HAS_PBR_RM) != 0u {
            own_rm = textureSampleBias(pbr_rm_texture, base_sampler, uv, view.mip_bias);
        }
}
        wall_own = WallLayer(texel.rgb, clamp(own_rm.r, 0.05, 1.0), clamp(own_rm.b, 0.1, 1.0), 0.5, own_normal - face);
}
        ground_px = wall_surface(in.world_position.xyz, uv, lit, view.mip_bias, face, eye, contact);
@if(OWN_SURFACE) {
        // Grade the moss and exposed stone together. The wall material
        // adds both soil and moss after reading the stone's own scan.
        if ground.water_look.y > 0.5 {
            let wet_rgb = ground_px.colour;
            let value = dot(wet_rgb, LUMA);
            let moss = smoothstep(0.0, 0.12, wet_rgb.g - wet_rgb.r);
            let tint = mix(vec3<f32>(0.81, 0.85, 0.88), vec3<f32>(0.66, 0.82, 0.65), moss);
            // Retain the texture of shaded rock beside sunlit grass while
            // rolling off bright, rain-polished faces.
            let shoulder = 1.0 / (1.0 + 2.45 * max(0.0, value - 0.12));
            // Mud wicks up the buried edge. Leave moss rougher than the
            // exposed wet facets so only the bare stone carries sharp glints.
@if(MATERIAL_WEATHER) {
            let rain = clamp(weather.rain.z, 0.0, 1.0);
} @else {
            let rain = 0.0;
}
            let stain = 1.0 - smoothstep(0.25, 0.96, contact);
            let soaked = mix(0.69, 0.48, stain);
            let mineral = mix(vec3<f32>(value), wet_rgb, 0.13) * tint * shoulder;
            let toe = (1.0 - smoothstep(0.025, 0.15, value)) * (1.0 - 0.68 * stain);
            let slate = vec3<f32>(0.018, 0.023, 0.020) * toe;
            ground_px.colour = mineral * mix(1.0, soaked, rain) + rain * slate;
            let film_r = 0.14 + 0.14 * ground_px.roughness + 0.18 * moss;
            ground_px.roughness = mix(ground_px.roughness, min(ground_px.roughness, film_r), rain);
            ground_px.occlusion *= 1.0 - 0.32 * rain * stain;
        }
}
@if(HAS_PAINT_COAT || WET_SURFACE) {
@if(BARK) {
        rock_film_sky_glint = 0.45;
} @else {
        rock_film_sky_glint = rock_film_glint_at(length(eye_in_cell() - in.world_position.xyz));
}
        rock_film_glint = ROCK_FILM_LAMP_GLINT * rock_film_sky_glint;
}
} @else {
        ground_px = ground_surface(in.world_position.xyz, lit, view.mip_bias, face, eye);
}
        texel = vec4<f32>(ground_px.colour, 1.0);
    }
}
@if(HAS_HEIGHT_MAP) {
    if parallax_wall > 0.001 {
        texel = vec4<f32>(parallax_wall_colour(texel.rgb, uv), texel.a);
    }
}
@if(BUILT_SURFACE) {
@if(MOVING_BUILT) {
    texel = vec4<f32>(built_surface_moved(uv, uv2, safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0)), texel.rgb), texel.a);
} @else {
    texel = vec4<f32>(built_surface(in.world_position.xyz, uv, uv2, safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0)), texel.rgb), texel.a);
}
}
    // A texture without alpha (DXT1 kept in blocks): its transparent texel
    // is opaque black, as the games drew DXT1.
    if (params.flags & OPAQUE_TEXTURE) != 0u {
        texel.a = 1.0;
    }
    var shade = tint;
    // A recoloured texture: its whitest part stays white, the rest of its
    // brightness takes the tint's colour.
    if (params.flags & RECOLOUR) != 0u {
        let high = max(texel.r, max(texel.g, texel.b));
        let low = min(texel.r, min(texel.g, texel.b));
        texel = vec4<f32>(vec3<f32>(low) + (high - low) * tint.rgb, texel.a);
        shade = vec4<f32>(1.0, 1.0, 1.0, tint.a);
    }
    var base = texel * shade;
    // Sliced two-sided body pieces (`OdysseyMaterial::sliced_body`): darken
    // interior backfaces into a solid charred carbon lining so hollow armor
    // plates and open robes are never see-through.
    if !is_front && (params.flags & OPAQUE_SURFACE) != 0u && params.glow.w > 0.5 {
        base = vec4<f32>(base.rgb * 0.14 + vec3<f32>(0.025), base.a);
    }
} @else {
    let texel = vec4<f32>(1.0);
    let shade = tint;
@if(VERTEX_UVS_A) {
    let wound_uv = in.uv;
} @else {
    let wound_uv = vec2<f32>(0.0);
}
@if(VERTEX_COLORS) {
    let wound_col = in.color;
} @else {
    let wound_col = vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
    let wound = eval_wound_cap(wound_uv, wound_col, params.uv_offset.x, params.uv_offset.y);
    var base = vec4<f32>(wound.albedo * shade.rgb, wound.alpha * shade.a);
    let wound_emissive = wound.emissive;
}
@if(ALPHA_TO_COVERAGE) {
    var a2c_alpha = select(base.a, tint.a, (params.flags & ENVMAP) != 0u);
    a2c_alpha = select(a2c_alpha, 1.0, (params.flags & OPAQUE_ALPHA) != 0u);
@if(VERTEX_COLORS) {
    if (params.flags & VERTEX_LIGHT) == 0u && (params.flags & VERTEX_ALPHA) != 0u {
        a2c_alpha = a2c_alpha * in.color.a;
    }
}
    let a2c_sharpened = clamp(
        (a2c_alpha - PUNCH_THROUGH_CUT) / max(fwidth(a2c_alpha), 1e-4) + 0.5,
        0.0,
        1.0,
    );
}
@if(ENHANCED_LIGHTING) {
    let enhanced = (lights.enhanced & ENHANCED_BIT) != 0u;
@if(LEGACY_BLEND) {
    let linear_output = false;
} @else {
@if(MULTISAMPLED) {
    let linear_output = false;
} @else {
    let linear_output = (lights.enhanced & LINEAR_MAIN_BIT) != 0u && (params.flags & ON_TOP) == 0u;
}
}
    let pbr_on = enhanced && (lights.enhanced & PBR_BIT) != 0u && (params.flags & WATER) == 0u && (params.flags & ON_TOP) == 0u;
} @else {
    let enhanced = false;
    let linear_output = false;
    let pbr_on = false;
}
    // An unlit, blended surface without a room's light, an env map, a
    // lightmap, water or a shadow takes its colour from here alone.
@if(PLAIN_UNLIT_SURFACE) {
@if(!AO_DEBUG) {
@if(!AO_DEBUG_NORMALS) {
@if(!RAY_QUERIES) {
    var plain_col = base.rgb;
    if linear_output {
        plain_col = decode_22(plain_col);
    }
@if(HAS_EMISSIVE_MAP) {
    plain_col = add_glow(plain_col, uv, linear_output, enhanced);
}
    let plain = finish_surface(
        in,
        plain_col,
        select(base.a, 1.0, (params.flags & OPAQUE_ALPHA) != 0u),
        tint,
        linear_output,
        enhanced,
        false,
    );
    var plain_rgb = plain.rgb;
    if linear_output {
        plain_rgb = sanitize_hdr(plain_rgb);
    }
@if(OVERDRAW_DEBUG) {
    return overdraw_colour();
}
    return vec4<f32>(plain_rgb, plain.a);
}
}
}
}
@if(!PLAIN_UNLIT_SURFACE || AO_DEBUG || AO_DEBUG_NORMALS || RAY_QUERIES) {
@if(!AO_DEBUG) {
@if(!AO_DEBUG_NORMALS) {
    var plain_unlit = (params.flags & PLAIN_UNLIT_MASK) == UNLIT;
@if(RAY_QUERIES) {
    plain_unlit = plain_unlit && shadows.debug != 5u && shadows.debug != 6u;
}
    if plain_unlit {
        var plain_col = base.rgb;
        if linear_output {
            plain_col = decode_22(plain_col);
        }
@if(HAS_EMISSIVE_MAP) {
        plain_col = add_glow(plain_col, uv, linear_output, enhanced);
}
        let plain = finish_surface(
            in,
            plain_col,
            select(base.a, 1.0, (params.flags & OPAQUE_ALPHA) != 0u),
            tint,
            linear_output,
            enhanced,
            false,
        );
        var plain_rgb = plain.rgb;
        if linear_output {
            plain_rgb = sanitize_hdr(plain_rgb);
        }
        var plain_a = plain.a;
@if(ALPHA_TO_COVERAGE) {
        if (params.flags & PUNCH_THROUGH) != 0u {
            plain_a = a2c_sharpened;
        }
}
@if(OVERDRAW_DEBUG) {
        return overdraw_colour();
}
        return vec4<f32>(plain_rgb, plain_a);
    }
}
}
@if(HAS_LIGHTMAP_TEX) {
    var lightmap_texel = vec4<f32>(1.0);
    if (params.flags & HAS_LIGHTMAP) != 0u {
        lightmap_texel = textureSample(lightmap_texture, lightmap_sampler, uv2);
    }
} @else {
    let lightmap_texel = vec4<f32>(1.0);
}
@if(HAS_DIR_LIGHTMAP_TEX) {
    var dir_lm_texel = vec4<f32>(0.5, 0.5, 1.0, 0.0);
}
    var bump_texel = vec4<f32>(0.5, 0.5, 1.0, 1.0);
@if(HAS_PBR_RM_TEX) {
    var rm_texel = vec4<f32>(0.82, 0.0, 1.0, 1.0);
} @else {
    let rm_texel = vec4<f32>(0.82, 0.0, 1.0, 1.0);
}
@if(ENHANCED_LIGHTING) {
    if pbr_on {
@if(HAS_DIR_LIGHTMAP_TEX) {
        if (params.flags & HAS_DIR_LIGHTMAP) != 0u {
            dir_lm_texel = textureSample(dir_lightmap_texture, lightmap_sampler, uv2);
        }
}
        if (params.flags & HAS_NORMAL_MAP) != 0u {
            bump_texel = textureSampleBias(bump_normal_texture, base_sampler, uv, view.mip_bias);
@if(HAS_HEIGHT_MAP) {
            // A wall's normals are the rim's stretched like its colour.
            bump_texel = mix(bump_texel, vec4<f32>(0.5, 0.5, 1.0, 1.0), parallax_wall);
}
        }
@if(HAS_PBR_RM_TEX) {
        if (params.flags & HAS_PBR_RM) != 0u {
            rm_texel = textureSampleBias(pbr_rm_texture, base_sampler, uv, view.mip_bias);
@if(HAS_HEIGHT_MAP) {
            if parallax_wall > 0.001 {
                let wall_rm = textureSampleLevel(pbr_rm_texture, base_sampler, uv, parallax_wall_level(textureDimensions(pbr_rm_texture)));
                rm_texel = mix(rm_texel, wall_rm, parallax_wall);
            }
}
        }
}
    }
@if(HAS_LIGHTMAP_TEX) {
    var dlm_x = vec2<f32>(0.0);
    var dlm_y = vec2<f32>(0.0);
    if enhanced && (params.flags & HAS_LIGHTMAP) != 0u {
        dlm_x = dpdx(uv2);
        dlm_y = dpdy(uv2);
    }
}
}
    var squeeze = 0.0;
@if(HIDE_SURFACE) {
    var rest_dx = vec3<f32>(0.0);
    var rest_dy = vec3<f32>(0.0);
}
@if(ENHANCED_LIGHTING || WATER_SURFACE) {
    var dp1 = vec3<f32>(0.0);
    var dp2 = vec3<f32>(0.0);
    var duv1 = vec2<f32>(0.0);
    var duv2 = vec2<f32>(0.0);
    if (params.flags & (HAS_BUMPMAP | HAS_NORMAL_MAP | WATER | OPAQUE_WATER | SHORE_WATER)) != 0u {
        dp1 = dpdx(in.world_position.xyz);
        dp2 = dpdy(in.world_position.xyz);
@if(VERTEX_COLORS) {
        if params.diffuse.w == 4.0 {
            squeeze = fold_squeeze(dp1, dp2, dpdx(in.color.rgb), dpdy(in.color.rgb));
@if(HIDE_SURFACE) {
            rest_dx = dpdx(in.color.rgb);
            rest_dy = dpdy(in.color.rgb);
}
        }
}
        duv1 = dpdx(uv_surface);
        duv2 = dpdy(uv_surface);
    }
}
@if(TRANSPARENT_SURFACE) {
@if(SRC_ALPHA_BLEND) {
    if (params.flags & (OPAQUE_ALPHA | ENVMAP | WATER | OPAQUE_WATER | SHORE_WATER)) == 0u {
        var early_a = base.a;
@if(VERTEX_COLORS) {
        if (params.flags & VERTEX_LIGHT) == 0u && (params.flags & VERTEX_ALPHA) != 0u {
            early_a = early_a * in.color.a;
        }
}
        if early_a <= 0.001 {
            discard;
        }
    }
}
}
@if(ALPHA_TEST) {
@if(!ALPHA_TO_COVERAGE) {
    if (params.flags & (DISCARD_ZERO_ALPHA | PUNCH_THROUGH)) != 0u
        && (params.flags & (OPAQUE_ALPHA | ENVMAP | WATER | OPAQUE_WATER | SHORE_WATER)) == 0u
    {
        var early_a = base.a;
@if(VERTEX_COLORS) {
        if (params.flags & VERTEX_LIGHT) == 0u && (params.flags & VERTEX_ALPHA) != 0u {
            early_a = early_a * in.color.a;
        }
}
        if ((params.flags & DISCARD_ZERO_ALPHA) != 0u && early_a == 0.0)
            || ((params.flags & PUNCH_THROUGH) != 0u && early_a <= PUNCH_THROUGH_CUT)
        {
            discard;
        }
    }
}
}
@if(OVERDRAW_DEBUG) {
    return overdraw_colour();
}
@if(ENHANCED_LIGHTING) {
@if(HAS_LIGHTMAP_TEX) {
    if enhanced && (params.flags & HAS_LIGHTMAP) != 0u {
        lightmap_texel = sample_lightmap_bicubic(uv2, dlm_x, dlm_y, lightmap_texel);
@if(SUN_STENCIL) {
        if lightmap_texel.a > 0.0 {
            lightmap_texel.a *= sun_stencil(in.world_position.xyz);
        }
}
    }
}
}
@if(CLOUD_SHADE) {
    stand_under_clouds(in.world_position.xyz);
}
    let lightmap = lightmap_texel.rgb;
    let raw_has_normal = dot(in.world_normal, in.world_normal) > 1e-8;
    let geom_normal = select(vec3<f32>(0.0, 1.0, 0.0), normalize(in.world_normal), raw_has_normal);
    var soil_drain = 0.0;
@if(GROUND_LAYERS && VERTEX_TANGENTS && !ROCK_WALL && !BARK && !OWN_SURFACE) {
    // Silt on shaped floors uses tangent W above the usual unit sign.
    // Outside the lifted patches the floor keeps its full rain film.
    if ground_on {
        soil_drain = smoothstep(0.005, 0.48, abs(in.world_tangent.w) - 1.0);
    }
}
    var shade_normal = geom_normal;
@if(ENHANCED_LIGHTING) {
    if pbr_on && raw_has_normal && (params.flags & (HAS_BUMPMAP | HAS_NORMAL_MAP)) != 0u {
        shade_normal = compute_shading_normal(geom_normal, uv, bump_texel, dp1, dp2, duv1, duv2);
        // Squeezed skin creases deeper, and stretched skin smooths out.
@if(HIDE_SURFACE) {
        // Stretched hide keeps most of its wrinkles: the fat under it moves, and the skin slides.
        let crease = clamp(1.0 + select(hide_look.squeeze.x, hide_look.squeeze.y, squeeze > 0.0) * squeeze, hide_look.squeeze.z, hide_look.squeeze.w);
} @else {
        let crease = max(1.0 + FOLD_DEPTH * squeeze, 0.15);
}
        shade_normal = safe_normalize(geom_normal + (shade_normal - geom_normal) * crease, geom_normal);
@if(HIDE_SURFACE) {
        if on_body() {
            let dims = vec2<f32>(textureDimensions(bump_normal_texture, 0));
            let tx = duv1 * dims;
            let ty = duv2 * dims;
            let level = 0.5 * log2(max(max(dot(tx, tx), dot(ty, ty)), 1e-8));
            let metres = sqrt(length(cross(dp1, dp2)) / max(abs(tx.x * ty.y - tx.y * ty.x), 1e-12));
            let soft_level = hide_soft_level(metres, level);
            let wide = textureSampleLevel(bump_normal_texture, base_sampler, uv, soft_level);
            // Light that spreads in the skin softens its paint as well as its relief.
            // Even hide seen at a slant is squeezed into short strokes, like fur. So its fine wrinkles and marks fade there.
            let slant = 1.0 - smoothstep(0.12, 0.64, dot(geom_normal, normalize(eye_in_cell() - in.world_position.xyz)));
            hide_paint = mix(vec3<f32>(1.0), (textureSampleLevel(base_texture, base_sampler, uv, soft_level).rgb + 0.02)
                / (textureSampleBias(base_texture, base_sampler, uv, view.mip_bias).rgb + 0.02), mix(hide_look.soft.z, 1.0, slant));
            // The light that spreads under a bump fills its dark side.
            hide_soft = safe_normalize(mix(geom_normal, compute_shading_normal(geom_normal, uv, wide, dp1, dp2, duv1, duv2), 0.5), geom_normal);
            // The large shape, for the oil and the moisture. A smaller mip would show the triangles.
            let form = textureSampleLevel(bump_normal_texture, base_sampler, uv, max(level, log2(max(hide_look.soft.y / max(metres, 1e-6), 1.0))));
            hide_broad = safe_normalize(mix(geom_normal, compute_shading_normal(geom_normal, uv, form, dp1, dp2, duv1, duv2), 0.13), geom_normal);
            hide_pore = 1.0;
            hide_pore_spread = 0.0;
            hide_spread = hide_lost_spread(bump_texel.rgb) * crease * crease;
            shade_normal = safe_normalize(mix(shade_normal, hide_soft, 0.85 * slant), geom_normal);
            hide_bare = shade_normal;
@if(VERTEX_COLORS && HAS_HEIGHT_MAP) {
            shade_normal = hide_pores(shade_normal, in.color.rgb, dp1, dp2, rest_dx, rest_dy, exp2(view.mip_bias), hide_film_of(bump_texel.a));
}
        }
}
    }
@if(BUILT_SURFACE) {
    if pbr_on && raw_has_normal {
        shade_normal = built_normal(shade_normal);
    }
}
@if(GROUND_LAYERS) {
    if ground_on && pbr_on && raw_has_normal {
@if(ROCK_WALL) {
        shade_normal = wall_hit_normal;
} @else {
        // Keep the grains of the floor visible on the drained mounds.
        let grain = ground_px.normal * (1.0 + 0.85 * soil_drain);
        shade_normal = ground_shading_normal(geom_normal, grain);
}
    }
}
    let view_dir = safe_normalize(eye_in_cell() - in.world_position.xyz, vec3<f32>(0.0, 0.0, 1.0));
} @else {
    let view_dir = vec3<f32>(0.0, 0.0, 1.0);
}
    var pbr = PbrProps(0.82, 0.0, vec3<f32>(0.04), 1.0, 0.0);
    // Carry the floor's rain response up the soil bank in proportion
    // to the soil covering the rock. Pieces and bark have their own coats.
    var soil_share = 1.0;
@if(GROUND_LAYERS && ROCK_WALL && !BARK && !OWN_SURFACE) {
    soil_share = wall_foot_share;
    soil_drain = wall_porous;
}
@if(WET_SURFACE) {
    // How much of a floor a puddle covers here, and whether the floor lies
    // where puddles may form (`wet_surface`).
    var puddle_mask = 0.0;
    var deep_soil = 0.0;
    var ring_slope = vec2<f32>(0.0);
    var puddle_deck = 0.0;
}
@if(ENHANCED_LIGHTING) {
    if pbr_on {
        pbr = derive_pbr(base.rgb, texel.a, rm_texel);
@if(BUILT_SURFACE) {
        pbr = built_pbr(pbr, base.rgb, shade_normal);
}
@if(GROUND_LAYERS) {
        if ground_on {
            // Where a ground file asks for it (`specular_aa`), bumps smaller
            // than a pixel widen the glints into a sheen (specular
            // anti-aliasing), or a glossy mud sparkles like foil. More where
            // the view grazes the ground, which packs more bumps into each
            // pixel.
            let ground_np = length(fwidth(shade_normal));
            let ground_r = ground_px.roughness;
            let steep = smoothstep(0.2, 0.6, abs(dot(shade_normal, view_dir)));
            let aa = min(mix(0.6, 0.25, steep) * ground_np * ground_np, mix(0.07, 0.03, steep)) * ground.wander.w;
            pbr.roughness = clamp(sqrt(ground_r * ground_r + aa), 0.05, 1.0);
            pbr.metalness = 0.0;
            pbr.f0 = vec3<f32>(0.04);
            pbr.cavity = clamp(ground_px.occlusion, 0.1, 1.0);
        }
}
@if(WOUND_CAP) {
        // Charcoal slag is physically matte (roughness ~0.92, dielectric F0) so dark
        // carbon voids and exterior carbonized halos suppress armor specular cleanly.
        pbr = PbrProps(0.92, 0.0, vec3<f32>(0.03), 1.0, 0.0);
}
@if(HAS_PAINT_COAT) {
        // Where the `_rm` map's alpha is under 1 the surface is painted: the
        // paint under the coat turns rougher, and a clear coat lies over it.
        // Taken outside the branch on the texel's own alpha, so every pixel of
        // a 2x2 quad takes part in the derivative.
        let normal_px = length(fwidth(shade_normal));
        let coat_share = 1.0 - rm_texel.a;
        if maps.paint.x > 0.0 && (params.flags & HAS_PBR_RM) != 0u && coat_share > 0.004 {
            pbr.roughness = min(pbr.roughness + maps.paint.z * coat_share, 1.0);
            // A bumpy patch smaller than a pixel widens the coat's mirror.
            let coat_rough = min(sqrt(maps.paint.y * maps.paint.y + 0.5 * normal_px * normal_px), 0.6);
            coat = vec3<f32>(maps.paint.x * coat_share, coat_rough, maps.paint.w);
        }
}
@if(WET_SURFACE) {
@if(GROUND_LAYERS && !BARK && !OWN_SURFACE) {
        // On a soaked soil bed, mute the mineral colour of exposed
        // grains. Keep the leaves and pebbles sitting on top distinct.
        if ground_on && soil_share > 0.001 && ground.water_look.y > 0.5 {
            let soak = soil_share * clamp(weather.rain.z, 0.0, 1.0) * (1.0 - ground_stamp_out);
            let soil_value = dot(base.rgb, LUMA);
            deep_soil = smoothstep(0.015, 0.025, ground.blend.w);
            // Pale exposed clay absorbs more light as it saturates.
            let clay = smoothstep(0.095, 0.24, soil_value);
            let earth = mix(vec3<f32>(soil_value), base.rgb, 0.55) * (1.0 - 0.22 * clay)
                / (1.0 + 4.2 * max(0.0, soil_value - 0.18));
            base = vec4<f32>(mix(base.rgb, earth * vec3<f32>(0.56, 0.56, 0.57), soak), base.a);
            // Wet earth in deep crevices sees less of the sky than the
            // raised grains. Retain the colour of the buried leaf litter.
            if deep_soil > 0.0 {
                let pore = 1.0 - smoothstep(0.32, 0.98, pbr.cavity);
                let stain = mix(vec3<f32>(0.72, 0.65, 0.61), vec3<f32>(0.39, 0.36, 0.34), pore);
                base = vec4<f32>(base.rgb * mix(vec3<f32>(1.0), stain, deep_soil * soak), base.a);
            }
            // Water fills the small pores. Keep the larger changes of
            // slope in the normal and the litter's own roughness.
            pbr.roughness = mix(pbr.roughness, min(0.19, pbr.roughness * 0.56), soak);
        }
}
        var cached_rain_exp = -1.0;
        let cam_d_rain = length(eye_in_cell() - in.world_position.xyz);
        if weather.area.x > 0.001 && (params.flags & ROOM) != 0u && geom_normal.y > 0.85 {
            // A look file can keep puddles near the walkable floor's
            // height (`look_file::AreaLook::puddle_band`), so none forms
            // down in a pit of low-ground fog.
            let band = weather.sky.w;
            let deck_band = select(1.0, 1.0 - smoothstep(0.45 * band, band, abs(in.world_position.y - weather.area.w)), band > 0.0);
            puddle_deck = deck_band;
            // The floor shape bake's basins (`floor_bake`) hold water by
            // their own shape, under cover too, where runoff gathers.
            var baked_water = -1.0;
            var bed = vec3<f32>(0.0);
@if(GROUND_LAYERS) {
            if ground_on {
                baked_water = ground_water_depth(in.world_position.xyz, weather.area.x);
                // Let the same basin shader shade both kinds of standing
                // water. Only the water level comes from the boot.
                let risen = boot_water * (1.0 - ground_stamp_out);
                if risen > 0.0 {
                    baked_water = max(baked_water, risen);
                }
                bed = ground_bed;
            }
}
            if deck_band > 0.001 {
                let exp_rain = rain_exposure(in.world_position.xyz);
                cached_rain_exp = exp_rain;
                let baked = baked_water > -0.95;
                if exp_rain > 0.001 || baked {
                    var pd = vec2<f32>(0.0);
                    if baked_water > -0.5 {
                        // Under water within 3.4 mm of its edge, and damp
                        // within 6 mm above it.
                        pd = vec2<f32>(smoothstep(0.0, 0.0034, baked_water), smoothstep(-0.006, 0.0, baked_water));
                        puddle_mask = pd.x * deck_band;
                    } else if baked {
                        // The wet margin within about 5 cm of the water.
                        pd = vec2<f32>(0.0, (baked_water + 0.9) / 0.3 * deck_band);
                    } else {
                        // The cavity and the bright raised ribs break the
                        // puddles' edges, so the water does not lie over them.
                        let surf_luma = dot(base.rgb, LUMA);
                        let relief = clamp(pbr.cavity * 0.60 + smoothstep(0.28, 0.72, surf_luma) * 0.40, 0.0, 1.0);
                        pd = puddle_at(in.world_position.xz, relief, rain_map::puddles_now(rain_map_params, weather.area.x)) * deck_band * exp_rain;
                        // Rain fills the joints, slots and pits (low cavity)
                        // first, even between the pools.
                        let groove = (1.0 - smoothstep(0.38, 0.55, pbr.cavity)) * deck_band;
                        puddle_mask = max(pd.x, groove * mix(0.7, 1.0, pd.y)) * exp_rain;
                    }
@if(GROUND_LAYERS && !ROCK_WALL) {
                    // The puddle map is planar and would otherwise coat
                    // the turned-up lip directly above the shore.
                    puddle_mask *= 1.0 - soil_drain;
}
                    let damp = pd.y;
                    if baked_water > 0.0 && dot(bed, vec3<f32>(1.0)) > 0.0 {
                        // Let the shallow bed show through. Suspended silt
                        // softens its grain and fills its small shadows.
                        let silt = mix(0.48, 0.16, deep_soil) * smoothstep(0.0, 0.025, baked_water) * puddle_mask;
                        base = vec4<f32>(mix(base.rgb, bed, silt), base.a);
                        pbr.cavity = mix(pbr.cavity, 1.0, silt);
                    }
                    // The bed is already wet at the shore. Keep the contrast
                    // there low as the film becomes standing water.
                    let pool_value = select(0.66, 0.82, baked_water > 0.0);
                    let edge_value = select(0.88, 0.79, baked);
                    let wet_darken = mix(1.0, pool_value, puddle_mask)
                        * mix(1.0, edge_value, damp * (1.0 - puddle_mask));
                    base = vec4<f32>(base.rgb * wet_darken, base.a);
                    // A pool is flat but for 12% of the texture's bumps (4% in
                    // a baked basin) and the rings of the drops landing in it.
                    // A baked basin's still water is level, whatever the
                    // tilt of the mud's triangles under it, under
                    // `wet_sheen` (`weather.light.y`), so it mirrors as one
                    // flat sheet. Water running down a slope steeper than
                    // about 1 in 20 keeps the slope, as the trickles do.
                    let run_ny = clamp(geom_normal.y, 0.2, 1.0);
                    let still = 1.0 - smoothstep(0.05, 0.25, sqrt(1.0 - run_ny * run_ny) / run_ny);
                    let still_up = select(geom_normal, normalize(mix(geom_normal, vec3<f32>(0.0, 1.0, 0.0), still)), baked && weather.light.y > 0.0);
                    var pool_n = normalize(mix(shade_normal, still_up, puddle_mask * select(0.88, select(0.96, 0.99, weather.light.y > 0.0), baked)));
                    var ripple_fade = (1.0 - smoothstep(9.0, 22.0, cam_d_rain)) * puddle_mask * smoothstep(0.15, 0.55, puddle_mask);
                    if baked {
                        // Drops ring only where rain falls, and only on water
                        // deep enough to carry a small wave.
                        let depth_gate = mix(vec2<f32>(0.0012, 0.0045), vec2<f32>(0.0007, 0.0028), deep_soil);
                        ripple_fade *= exp_rain * smoothstep(depth_gate.x, depth_gate.y, baked_water);
                        // Broader rings in the deeper hollows, without
                        // roughening the thin water on raised soil.
                        ripple_fade *= 1.0 + 1.55 * deep_soil * smoothstep(0.002, 0.008, baked_water);
                    }
                    if ripple_fade > 0.005 {
                        let drops = rain_map::drops_now(rain_map_params, weather.rain.xy);
                        var rip = rain_ripples::rings_lod(in.world_position.xz, globals.time, drops, cam_d_rain) * ripple_fade;
                        // Larger impacts from the canopy survive beyond the
                        // little rings. Keep both sizes fixed in world space.
                        if deep_soil > 0.0 && drops > 0.0 {
                            let p = in.world_position.xz;
                            let a = rain_ripples::ring_layer(p * 0.87, globals.time * 0.83, 6.7, drops);
                            let b = rain_ripples::ring_layer(p * 1.17 + vec2<f32>(5.7, 8.6), globals.time, 3.2, drops);
                            let mid = smoothstep(2.0, 7.0, cam_d_rain);
                            rip += (a + b * 0.83) * mix(0.055, 0.115, mid) * deep_soil * ripple_fade;
                        }
                        pool_n = normalize(pool_n + vec3<f32>(rip.x, 0.0, rip.y));
                        ring_slope = rip * deep_soil;
                    }
                    shade_normal = pool_n;
                    // The floor between the puddles can stay rough enough
                    // that its tiles never ask for reflections
                    // (`look_file::AreaLook::dry_floor_roughness`), and a
                    // puddle is smooth (0.045) but never as smooth as water.
                    let dry_rough = max(pbr.roughness * mix(1.0, 0.76, damp), weather.area.y);
                    // The bake's water runs down a slope and roughens with
                    // it: 0.045 standing still under 1 in 20, 0.15 from
                    // about 1 in 4. Under `wet_sheen`, a running sheet 1 cm
                    // deep or more roughens only to 0.07, so it mirrors as
                    // water, in streaks, and not as wet mud.
                    var water_rough = select(0.045, 0.025, baked && weather.light.y > 0.0);
                    if baked_water > 0.0 {
                        let ny = clamp(geom_normal.y, 0.2, 1.0);
                        let sheet = select(0.0, smoothstep(0.006, 0.010, baked_water), weather.light.y > 0.0);
                        water_rough = mix(water_rough, mix(0.15, 0.07, sheet), smoothstep(0.05, 0.25, sqrt(1.0 - ny * ny) / ny));
                    }
                    pbr.roughness = mix(dry_rough, water_rough, puddle_mask);
                    pbr.f0 = mix(pbr.f0, vec3<f32>(0.04), puddle_mask * 0.75);
                    pbr.shiny = select(pbr.shiny, puddle_mask * 0.78, deck_band > 0.1);
                } else if weather.area.y > 0.0 {
                    pbr.roughness = max(pbr.roughness, weather.area.y);
                    pbr.shiny = select(pbr.shiny, 0.0, deck_band > 0.1);
                }
            } else {
                pbr.roughness = max(pbr.roughness, weather.area.y);
            }
        }
        // Rain wets everything under it, and a damp area keeps every surface
        // at least `damp` wet, under cover too. The puddles keep their own look.
        let damp = weather.rain.z;
        if (weather.wet.x > 0.0 || damp > 0.0) && (params.flags & LAMP_TEXELS) == 0u {
            let normal_px = length(fwidth(shade_normal));
            let wet_base = rain_map::wet_now(rain_map_params, weather.wet.x);
            if (wet_base >= 0.002 || damp >= 0.002) && puddle_mask < 0.999 {
                var exp_rain = cached_rain_exp;
                if exp_rain < 0.0 && wet_base >= 0.002 {
                    exp_rain = rain_exposure(in.world_position.xyz);
                }
                let wet = max(wet_base * max(exp_rain, 0.0), damp);
                if wet >= 0.002 {
                    var paint_share = 0.0;
@if(HAS_PAINT_COAT) {
                    paint_share = select(0.0, coat.x / maps.paint.x, maps.paint.x > 0.0);
}
                    let ws = wet_surface(in.world_position.xyz, base.rgb, geom_normal, shade_normal, pbr, paint_share, cam_d_rain, normal_px, wet);
                    let dry = 1.0 - puddle_mask;
                    // A stamp's piece, a pebble or a leaf, stands out of the
                    // ground's film: wet and dark, but it keeps its own
                    // shape, under a thinner film.
                    var stand = 0.0;
@if(GROUND_LAYERS) {
                    stand = ground_stamp_out;
}
                    base = vec4<f32>(base.rgb * mix(vec3<f32>(1.0), ws.colour, dry), base.a);
@if(BARK) {
                    // Water coats a tree's bark without levelling its
                    // furrows, and gathers on its plates and in its streaks
                    // (`bark_wet_roughness`). Counter wet chroma inflation so
                    // weathered oak bark stays cool grey-brown / dark umber
                    // instead of turning brassy ochre when soaked.
                    bark_wet = wet;
                    bark_sky_exp = select(1.0, clamp(exp_rain, 0.0, 1.0), exp_rain >= 0.0);
                    let wet_lin = decode_22(base.rgb);
                    let wet_luma = dot(wet_lin, LUMA);
                    let wet_calm = mix(vec3<f32>(wet_luma), wet_lin, mix(1.0, 0.72, wet))
                        * mix(vec3<f32>(1.0), vec3<f32>(0.95, 0.95, 1.00), wet);
                    let bark_part = 1.0 - bark_foot_share;
                    base = vec4<f32>(encode_22(max(mix(wet_lin, wet_calm, bark_part), vec3<f32>(0.0))), base.a);
                    pbr.roughness = mix(
                        bark_wet_roughness(ws.roughness, wet, shade_normal, normal_px),
                        mix(ws.roughness, pbr.roughness, puddle_mask),
                        bark_foot_share,
                    );
                    shade_normal = normalize(mix(ws.normal, shade_normal, mix(0.90, max(puddle_mask, 0.8 * stand), bark_foot_share)));
} @else {
                    pbr.roughness = mix(ws.roughness, pbr.roughness, puddle_mask);
                    var keep_relief = max(puddle_mask, 0.8 * stand);
@if(GROUND_LAYERS && !BARK && !OWN_SURFACE) {
                    if ground_on && soil_share > 0.001 && ground.water_look.y > 0.5 {
                        // Thin films follow the grain close to the eye.
                        // A filled hollow already has its level normal.
                        keep_relief = max(keep_relief, soil_share * 0.78 * (1.0 - smoothstep(2.0, 5.0, cam_d_rain)));
                        // The wet pass narrows highlights after the dry
                        // normal filter. On deep relief, restore the slope
                        // variance lost under that thin film. A filled pool
                        // has its own level normal and roughness.
                        if ground.blend.w > 0.015 && ground.wander.w > 0.0 {
                            let churn = smoothstep(0.015, 0.025, ground.blend.w);
                            let slopes = smoothstep(0.08, 0.52, normal_px);
                            let film_aa = soil_share * ground.wander.w * churn * dry * wet;
                            let variance = mix(0.001, 0.084, slopes);
                            pbr.roughness = sqrt(pbr.roughness * pbr.roughness + variance * film_aa);
                            keep_relief *= 1.0 - 0.77 * film_aa * slopes;
                        }
                    }
}
                    shade_normal = normalize(mix(ws.normal, shade_normal, keep_relief));
}
@if(BARK) {
                    // Drive bark's wet clearcoat strictly from bark height,
                    // convex crests, basal wicking, and stemflow (bypassing
                    // uncoupled wall drip beads that caused pinpoint glitter),
                    // fading out into the ground soil bank at the foot.
                    let film = mix(bark_wet_film(wet), ws.film * (1.0 - 0.6 * stand), bark_foot_share) * dry;
                    let bark_film_r = mix(clamp(pbr.roughness * 0.72, 0.18, 0.46), ws.film_rough, bark_foot_share);
} @else {
                    let film = ws.film * dry * (1.0 - 0.6 * stand);
}
@if(BARK) {
                    wet_film = vec3<f32>(film, bark_film_r, coat.x);
} @else {
                    wet_film = vec3<f32>(film, ws.film_rough, coat.x);
}
                    wet_sheen_share = ws.film_whole * dry * (1.0 - 0.6 * stand);
                    // Paint already has its clear coat: the water on it
                    // keeps that coat rather than adding a second mirror.
                    if film > coat.x {
                        let painted = coat.x > 0.0;
@if(BARK) {
                        let fr = bark_film_r;
} @else {
                        let fr = ws.film_rough;
}
                        coat = vec3<f32>(
                            film,
                            select(fr, min(coat.y, fr), painted),
                            select(weather.wet.z, max(coat.z, weather.wet.z), painted),
                        );
                    }
                }
            }
        }
}
    }
}
@if(GROUND_LAYERS && !ROCK_WALL && ENHANCED_LIGHTING && WET_SURFACE) {
    // Disturbed mud absorbs the coat that the rain puts on the trail.
    // Water seeping back through the tread restores a smoother surface.
    if ground_on && ground_boot > 0.0 && pbr_on {
        let pressed_soil = ground_boot * (1.0 - ground_stamp_out);
        // The pool reflects the sky once. Leave the rain film on the
        // grains that still stand above the water.
        let flooded = pressed_soil * ground_pool_out;
        wet_film.x *= 1.0 - flooded;
        wet_sheen_share *= 1.0 - flooded;
        // The pressed ground's roughness comes from the print's look.
        let rough = mix(print_look(ground_boot_look, 2u).w, 0.16, ground_pool_out);
        pbr.roughness = mix(pbr.roughness, max(pbr.roughness, rough), pressed_soil);
        coat.x *= 1.0 - pressed_soil * (0.97 + 0.03 * ground_pool_out);
    }
}
@if(WATER_WET) {
    // Ground that the water field holds wet, such as the rock round a fall,
    // is darker and smoother (odyssey_water_wet.wesl).
    if enhanced {
        // The side of a hull, a pylon or a rock at the waterline is soaked
        // by the swell's surges and carries their foam.
        let waterline = water_waterline(in.world_position.xyz, geom_normal);
        var bank_wet = 0.0;
@if(!TRANSPARENT_SURFACE) {
        bank_wet = max(
            water_liquid_bank_wet(in.world_position.xyz, geom_normal),
            water_river_bank_wet(in.world_position.xyz, geom_normal),
        );
}
        let field_wet = max(max(water_wetness(in.world_position.xyz), waterline.x), bank_wet);
        if field_wet > 0.002 {
            base = vec4<f32>(base.rgb * water_wet_colour(field_wet), base.a);
            pbr.roughness = pbr.roughness * water_wet_roughness(field_wet);
        }
        if waterline.y > 0.002 {
            base = vec4<f32>(mix(base.rgb, vec3<f32>(0.8, 0.84, 0.86), waterline.y), base.a);
        }
    }
}
@if(WET_SURFACE && GROUND_LAYERS && !BARK && !OWN_SURFACE) {
    // The top of the bank drains between the grains. Keep the lower
    // edge saturated and narrow the continuous coat to the wet pockets.
    if soil_drain > 0.0 {
        pbr.roughness = mix(pbr.roughness, max(pbr.roughness, 0.59), soil_drain);
        wet_film.x *= 1.0 - 0.91 * soil_drain;
        coat.x *= 1.0 - 0.91 * soil_drain;
        coat.y = mix(coat.y, max(coat.y, 0.33), soil_drain);
    }
}
@if(DETAIL_NORMAL) {
    detail_normal = select(vec3<f32>(0.0), shade_normal, raw_has_normal);
}
    var pbr_spec = vec3<f32>(0.0);
@if(HAS_DIR_LIGHTMAP_TEX) {
    var dir_mod = vec3<f32>(1.0);
    var dom_dir = geom_normal;
    var dir_str = 0.0;
@if(ENHANCED_LIGHTING) {
    // KOTOR's own bump maps keep their look (`has_roughness` below).
    var own_maps = (params.flags & (HAS_PBR_RM | HAS_NORMAL_MAP)) != 0u;
@if(BUILT_SURFACE) {
    own_maps = true;
}
@if(GROUND_LAYERS) {
    own_maps = own_maps || ground_on;
}
    if pbr_on && (params.flags & HAS_DIR_LIGHTMAP) != 0u && raw_has_normal {
        let diff_dir = dir_lm_texel.rgb - vec3<f32>(0.5);
        dir_str = dir_lm_texel.a;
        if dir_str > 0.01 && dot(diff_dir, diff_dir) > 1e-4 {
            dom_dir = normalize(dir_lm_texel.rgb * 2.0 - vec3<f32>(1.0));
            let ndotl_geom = max(dot(geom_normal, dom_dir), 0.15);
            let ndotl_shade = max(dot(shade_normal, dom_dir), 0.0);
@if(BARK) {
            dir_mod = vec3<f32>(mix(1.0, clamp(ndotl_shade / ndotl_geom, 0.25, 1.65), clamp(dir_str * 1.15, 0.25, 0.92)));
} @else {
            dir_mod = vec3<f32>(mix(1.0, clamp(ndotl_shade / ndotl_geom, 0.35, 1.85), dir_str * 0.85));
            if light_trial() == 8u && (params.flags & ROOM_LIGHTMAP) != 0u && own_maps {
                let sunlit = select(0.0, clamp(lightmap_texel.a, 0.0, 1.0), probe_list.sun_way.w > 0.5);
                dir_mod = light_on_bump(mesh_room(in.instance_index), dom_dir * dir_str, geom_normal, shade_normal, dir_mod, sunlit);
            }
}
        }
@if(BARK) {
        // Overhead overcast sky vs dark forest floor hemisphere sculpting on
        // bark plate bevels, balanced around the trunk cylinder normal.
        let sky_delta = clamp(shade_normal.y - geom_normal.y, -0.85, 0.85);
        dir_mod *= clamp(1.0 + 0.55 * sky_delta, 0.48, 1.48);
}
    }
}
} @else {
    let dir_mod = vec3<f32>(1.0);
    let dom_dir = geom_normal;
    let dir_str = 0.0;
}
@if(RAY_QUERIES && SHADOW_DEBUG) {
    if (shadows.debug == 5u || shadows.debug == 6u) && shadows.rays != 0u {
        return ray_debug(in.world_position.xyz, base.rgb, select(1u, 2u, shadows.debug == 6u));
    }
}
    let raw_self_lit = select(params.self_illum.rgb, moving.illum_alpha.rgb, moving.uv.z > 0.5);
    // A room's light fitting or display screen carries `LAMP_TEXELS` or `self_illum`
    // and often has its own fitted-light proxy placed inches in front of its face.
    let is_room_emissive = (params.flags & ROOM) != 0u
        && ((params.flags & LAMP_TEXELS) != 0u || max3(raw_self_lit) > 0.05);
    var self_lit = raw_self_lit;
    if light_trial() != 0u && (params.flags & LAMP_TEXELS) != 0u {
        self_lit = self_lit * smoothstep(0.8, 1.0, max3(texel.rgb));
    }
    // A Jedi Academy prop's glow is the room's light where it stands
    // (`ROOM_GLOW`). Where the light probes light it, under Enhanced
    // lighting, it glows not at all, so the room's light is not counted
    // twice.
    // A prop whose lightmap stands in for the room's light (under a bake)
    // keeps that lightmap: the probes do not light a lightmapped surface,
    // so it is the prop's only light under Enhanced lighting too. Left
    // out, such a prop was black.
    // A room is never such a prop, and without Enhanced lighting no probe
    // lights it, so both shaders leave the check out.
@if(ENHANCED_LIGHTING && !ROOM_SURFACE) {
    if params.self_illum.w >= ROOM_GLOW && lights.enhanced != 0u && (params.flags & PROBED) != 0u
        && probe_has_light(mesh_owner(in.instance_index)) {
        self_lit = vec3<f32>(0.0);
    }
}
    // Ambient occlusion (`ambient_occlusion`) darkens the room's light: the
    // area's flat ambient, the light probes' light and, at a lower share,
    // the lightmap. Under Classic lighting there is none.
    let open = ambient_open(in.position);
@if(AO_DEBUG) {
    // `KJK_AO_DEBUG=1`: the occlusion alone, white in the open.
    return vec4<f32>(vec3<f32>(open), 1.0);
}
@if(AO_DEBUG_NORMALS) {
    // `KJK_AO_DEBUG=2`: the normal the prepass wrote, as Bevy stores it
    // (each axis from -1 to 1 as 0 to 1).
    return vec4<f32>(textureLoad(normal_prepass_texture, vec2<i32>(in.position.xy), 0i).rgb, 1.0);
}
    let room_kept = room_light_kept(open, base.rgb);
    // The light around the surface for what it mirrors (`surround_mirror`),
    // linear, without the occlusion. The suns and a room's lamps are left out,
    // because they make highlights of their own.
    var around = vec3<f32>(0.0);
    // `KJK_SHADOW_DEBUG=7`: the rooms keep half of their baked light (the
    // light kinds' trial). 8 is the same trial with the fitted lights baked
    // into the rooms' lightmaps (`fitted_lights::baked`). 9 keeps none of
    // it, so only the fitted lights show (`fitted_lights::Mode::LampsOnly`).
    let trial = light_trial() != 0u;
    let baked_trial = light_trial() == 8u;
    let dimmed = select(select(1.0, 0.5, trial), 0.0, light_trial() == 9u);
    // Under 8 a room's lightmap is the bake. It is shown whole, and it is
    // stored at 1 / `BAKED_GAIN` of its level so a level above 1 fits.
@if(HAS_LIGHTMAP_TEX) {
    let baked_room = baked_trial && (params.flags & ROOM_LIGHTMAP) != 0u
        && (params.flags & HAS_LIGHTMAP) != 0u;
    let is_linear_lm = (params.flags & HAS_LIGHTMAP) != 0u && (params.flags & LINEAR_LIGHTMAP) != 0u;
    var baked = vec3<f32>(0.0);
    var baked_linear_hdr = vec3<f32>(0.0);
    if is_linear_lm {
        // `.klm` stores true linear HDR radiance; apply AO linearly and keep HDR > 1.0 in `baked_linear_hdr`.
        let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
        var lin = max(lightmap, vec3<f32>(0.0)) * ao_lin * select(dimmed, 1.0, baked_room) * dir_mod;
        // A bake that leaves the suns' direct light out (`INDIRECT_BAKE_BIT`)
        // takes it back here when the ray-traced direct light does not draw
        // it: each sun's colour times how squarely the surface faces it,
        // times the texel's sunlit share, which the lightmap's alpha holds
        // for both suns together.
        if baked_room && (lights.enhanced & INDIRECT_BAKE_BIT) != 0u && (lights.enhanced & RT_DIRECT_BIT) == 0u
            && probe_list.sun_way.w > 0.5 && raw_has_normal
        {
            var suns = first_sun() * max(dot(geom_normal, probe_list.sun_way.xyz), 0.0);
            if probe_list.sun2_way.w > 0.5 {
                suns += second_sun() * max(dot(geom_normal, probe_list.sun2_way.xyz), 0.0);
            }
            lin += suns * clamp(lightmap_texel.a, 0.0, 1.0) * ao_lin;
        }
        if enhanced && (params.flags & (OPAQUE_WATER | WATER | SHORE_WATER | ON_TOP)) == 0u {
            lin = apply_dark_room_lift(lin, geom_normal, raw_has_normal, ao_lin);
        }
        baked_linear_hdr = max(lin - vec3<f32>(1.0), vec3<f32>(0.0));
        baked = encode_22(min(lin, vec3<f32>(1.0)));
        around = max(lightmap, vec3<f32>(0.0)) * select(dimmed, 1.0, baked_room);
        if baked_room && (lights.enhanced & INDIRECT_BAKE_BIT) == 0u && probe_list.sun_way.w > 0.5 && raw_has_normal {
            var suns = probe_list.sun_colour.rgb * max(dot(geom_normal, probe_list.sun_way.xyz), 0.0);
            if probe_list.sun2_way.w > 0.5 {
                suns += probe_list.sun2_colour.rgb * max(dot(geom_normal, probe_list.sun2_way.xyz), 0.0);
            }
            around = max(around - suns * clamp(lightmap_texel.a, 0.0, 1.0), around * 0.2);
        }
    } else {
        around = decode_22(lightmap * select(dimmed, BAKED_GAIN, baked_room));
        var lm_rgb = lightmap;
@if(ENHANCED_LIGHTING) {
@if(HAS_DIR_LIGHTMAP_TEX) {
        if pbr_on && any(dir_mod != vec3<f32>(1.0)) {
            lm_rgb = encode_22(decode_22(lightmap) * dir_mod);
        }
}
        if enhanced && !baked_room && (params.flags & ROOM) != 0u
            && (params.flags & HAS_LIGHTMAP) != 0u
            && (params.flags & OPAQUE_WATER) == 0u
        {
            let sky_lum = dot(params.fog_color.rgb, LUMA);
            let outdoor = select(0.0, smoothstep(0.24, 0.54, sky_lum), (params.flags & FOG) != 0u);
            if outdoor > 0.001 {
                let lm_luma = dot(lm_rgb, LUMA);
                let shadow_t = 1.0 - smoothstep(0.02, 0.22, lm_luma);
                let hemi = select(0.75, 0.55 + 0.45 * clamp(geom_normal.y * 0.5 + 0.5, 0.0, 1.0), raw_has_normal);
                let sky_fill = mix(params.world_ambient.rgb, params.fog_color.rgb, 0.50) * (0.18 * outdoor * hemi);
                lm_rgb = min(lm_rgb + sky_fill * shadow_t, vec3<f32>(1.0));
            }
        }
}
        baked = lm_rgb * mix(vec3<f32>(1.0), room_kept, LIGHTMAP_OCCLUDED)
            * select(dimmed, BAKED_GAIN, baked_room);
        if enhanced && (params.flags & (OPAQUE_WATER | WATER | SHORE_WATER | ON_TOP)) == 0u && dark_room_light() > 0.001 {
            let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
            let lifted = apply_dark_room_lift(decode_22(baked), geom_normal, raw_has_normal, ao_lin);
            baked = encode_22(min(lifted, vec3<f32>(1.0)));
        }
    }
@if(GROUND_LAYERS && ROCK_WALL) {
    // The soil bank at a rock wall's foot is lit as the floor it rises
    // from. KOTOR left some floors without baked light while the walls
    // around them have it, and lit such a floor by its own glow
    // (`AreaWalls::floor_glow`). The bank drops the wall's baked light in
    // step with how much of it is soil, and takes the floor's glow in the
    // same step (below, where the glow is dulled).
    baked *= 1.0 - wall_foot_share * wall.params.cover_look.w;
    baked_linear_hdr *= 1.0 - wall_foot_share * wall.params.cover_look.w;
}
} @else {
    let baked_room = false;
    let is_linear_lm = false;
    let baked = vec3<f32>(0.0);
    let baked_linear_hdr = vec3<f32>(0.0);
}
    // Under the trial a surface without a lightmap keeps half of its own
    // glow where its texture is dull. Many doors glow at full white in place
    // of baked light, and they darken with the room. A bright texel, such as
    // a lamp's tube or a screen, keeps all of its glow.
    // Under the baked trial a door glows no more than the room around it
    // is lit: the probes hold the baked lightmaps' light where it stands. A
    // door kept half of its glow in a room that the bake left dark, and the
    // owner said of it on 18 November 2026: "the doors are too bright
    // compared to the surrounding door frame and wall".
    var dull = dimmed;
@if(!ROOM_SURFACE) {
    if baked_trial && (params.flags & PROBED) != 0u && (params.flags & ROOM) == 0u {
        let around = probe_light(mesh_owner(in.instance_index), vec3<f32>(0.0));
        if around.w > 0.5 {
            dull = min(dimmed, max(GLOW_BY_ROOM * BAKED_GAIN * dot(around.rgb, LUMA), 0.22));
        }
    }
}
    let dull_glow = self_lit * mix(dull, 1.0, smoothstep(0.6, 0.9, max3(texel.rgb)));
@if(GROUND_LAYERS && ROCK_WALL && HAS_LIGHTMAP_TEX) {
    // The soil bank's share of the floor's glow, dulled as the floor's is.
    baked += (wall_foot_share * wall.params.cover_look.w) * wall.params.cover_look.rgb
        * mix(dull, 1.0, smoothstep(0.6, 0.9, max3(texel.rgb)));
}
    // A lightmapped surface starts from its baked light plus its own glow;
    // anything else from full light. An unlit surface keeps this as it is.
    let skin_on = enhanced && (params.diffuse.w == 2.0 || params.diffuse.w >= 4.0);
    var skin = vec4<f32>(0.0);
    var surface_shine = vec3<f32>(0.0);
    let eye_on = enhanced && params.diffuse.w == 3.0;
    var eye: Eye;
    if eye_on {
        eye = eye_surface(uv, in.world_position.xyz, geom_normal, view_dir);
        base = vec4<f32>(eye.colour * shade.rgb, base.a);
        shade_normal = eye.iris_n;
    }
    if skin_on {
        skin = textureSampleBias(pbr_rm_texture, base_sampler, uv, view.mip_bias);
@if(HIDE_SURFACE) {
        if on_body() {
            hide_film = hide_squeezed(hide_film_of(bump_texel.a), squeeze);
            hide_damp = hide_squeezed(hide_damp_of(bump_texel.a), squeeze);
        } else {
            skin.a = hide_roughness(skin.a, dpdx(shade_normal), dpdy(shade_normal));
        }
}
        // The creases close, so less light reaches their floor.
@if(HIDE_SURFACE) {
        // A fold that the pose squeezes gets a little deeper, and never black.
        let rest_open = saturate(1.0 - (1.0 - skin.b) * clamp(1.0 + 0.8 * squeeze, 0.7, 1.15));
}
        skin.b = saturate(1.0 - (1.0 - skin.b) * clamp(1.0 + FOLD_DEPTH * squeeze, 0.15, 1.7));
@if(HIDE_SURFACE) {
        if on_body() {
            hide_hue = (base.rgb + 0.02) / (dot(base.rgb, LUMA) + 0.02);
            // Dark red flesh in a mouth or a nostril is not dark hide.
            hide_dark = (1.0 - smoothstep(hide_look.dark.x, hide_look.dark.y, dot(base.rgb, LUMA))) * (1.0 - smoothstep(hide_look.dark.z, hide_look.dark.w, hide_hue.r));
            skin.a = hide_ready_shine(shade_normal, geom_normal, skin.b, skin.a);
            let shut = hide_shut(rest_open);
            skin.b *= mix(0.72, 1.0, hide_pore);
            base = vec4<f32>(hide_soaked(base.rgb * hide_paint * (1.0 - hide_look.pores.w * (1.0 - hide_pore) * (1.0 - hide_film)) * pow(vec3<f32>(skin.b), hide_look.crease_paint.xyz)) * shut, base.a);
        } else {
            base = vec4<f32>(base.rgb * pow(vec3<f32>(skin.b), hide_look.lid_crease.xyz), base.a);
        }
}
    }
    var lighting = vec3<f32>(1.0);
    if (params.flags & HAS_LIGHTMAP) != 0u {
        lighting = min(vec3<f32>(1.0), self_lit + baked);
    } else if (params.flags & ROOM) != 0u && trial {
        // Under the trial a room's surface with no lightmap keeps half of
        // its light too, as a lightmapped one does. Under the baked trial
        // one that `DARK_UNLIT` marks keeps `BAKED_UNLIT_LIGHT`.
        // Its bright texels, a strip's tubes, keep full light.
        let dark_kept = mix(BAKED_UNLIT_LIGHT, 1.0, smoothstep(0.6, 0.9, max3(texel.rgb)));
        var unlit_kept = vec3<f32>(select(dimmed, dark_kept,
            baked_trial && (params.flags & DARK_UNLIT) != 0u));
        if enhanced && (params.flags & (OPAQUE_WATER | WATER | SHORE_WATER | ON_TOP)) == 0u && dark_room_light() > 0.001 {
            let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
            let lifted = apply_dark_room_lift(decode_22(unlit_kept), geom_normal, raw_has_normal, ao_lin);
            unlit_kept = encode_22(min(lifted, vec3<f32>(1.0)));
        }
        lighting = min(vec3<f32>(1.0), dull_glow + unlit_kept);
    }
    // The characters whose shadows may fall on this fragment.
@if(COMPUTE_SHADOW_RAYS) {
    let sr = shadow_rays_read(in.position.xy);
    let near = no_casters();
} @else {
    let sr = vec4<u32>(0u);
@if(SHADOWED_SURFACE) {
    var near = no_casters();
} @else {
    let near = no_casters();
}
}
    // Under Enhanced lighting, what a fight's lights give this fragment.
    // It is added to the finished colour as linear light (below). Under
    // Classic lighting it stays at nothing.
    var fight_added = vec3<f32>(0.0);
    var fused_fight_spec = vec3<f32>(0.0);
    let legacy_fight_shiny = select(0.0, 1.0 - texel.a, !pbr_on && (params.flags & ENVMAP) != 0u);
    let want_fight_spec = enhanced
        && (params.flags & (WATER | OPAQUE_WATER)) == 0u
        && raw_has_normal
        && (pbr_on || legacy_fight_shiny > 0.0);
    var baked_over = vec3<f32>(0.0);
    var hybrid_over = vec3<f32>(0.0);
    // How much of a room's baked light the characters' and placeables'
    // shadows leave at this surface.
    var unshadowed = 1.0;
    var fitted_kept = 1.0;
@if(SHADOWED_SURFACE) {
    var run_room_shadow = (params.flags & SHADOWED) != 0u;
} @else {
    var run_room_shadow = false;
}
@if(!ROOM_SURFACE) {
    // Under `KJK_PROBES=only`, a probed model's probe light, shown alone in
    // place of the colour (its w then 1).
    var probe_only = vec4<f32>(0.0);
    // Under `KJK_MODEL_LIGHT` the parts of a model's light, as the baked
    // trial adds them (below): its own glow, the probes' light (from above
    // and from the sides) and the lamps'. `term_floor` is the least probe
    // light (`PROBE_FLOOR`).
@if(LIGHT_TERMS) {
    var term_glow = vec3<f32>(0.0);
    var term_above = vec3<f32>(0.0);
    var term_sides = vec3<f32>(0.0);
    var term_lamps = vec3<f32>(0.0);
    var term_floor = vec3<f32>(0.0);
    var term_fitted = vec3<f32>(0.0);
    var has_term_fitted = false;
}
    if (params.flags & UNLIT) == 0u {
        run_room_shadow = false;
        // Fixed-function lighting, per fragment: an ambient sum, which the
        // material's ambient colour scales, and a diffuse sum, which its
        // diffuse colour scales, starting from the surface's own glow.
        let is_static = (params.flags & STATIC) != 0u;
        let enhanced_room_foliage = enhanced
            && (params.flags & ROOM) != 0u
            && (params.flags & PUNCH_THROUGH) != 0u
            && (params.flags & HAS_LIGHTMAP) == 0u
            && (params.flags & DARK_UNLIT) == 0u;
        let even = (params.flags & EVEN_LIGHT) != 0u;
        // What scales the ambient sum: the material's ambient colour, or
        // nothing on a surface lit evenly.
        let ambient_colour = select(params.ambient.rgb, vec3<f32>(1.0), even);
        var ambient_sum = vec3<f32>(0.0);
        var diffuse_sum = self_lit;
        // Whether the light probes gave this mesh the room's light.
        var from_probes = false;
        let normal = shade_normal;
        let has_normal = raw_has_normal;
        // Under the baked trial a placeable's mesh that the bake lit takes the light
        // the bake gave each of its vertices, in place of the probes' light
        // (`placeable_light.rs`). It is stored as the lightmaps are, and it
        // takes the same share of the occlusion. The material's ambient
        // colour does not scale it, as it does not scale a lightmap.
        var vertex_lit = false;
@if(VERTEX_COLORS) {
        vertex_lit = enhanced && baked_trial && (params.flags & VERTEX_LIGHT) != 0u;
}
        let owner = mesh_owner(in.instance_index);
        let hybrid_probe = enhanced && baked_trial && !vertex_lit
            && (params.flags & HAS_LIGHTMAP) == 0u
            && (params.flags & PROBED) != 0u
            && probe_is_hybrid(owner);
        var indirect_lin = vec3<f32>(0.0);
        var indirect_raw = vec3<f32>(0.0);
        var hybrid_ao = vec3<f32>(1.0);
        var char_ddgi = vec4<f32>(0.0);
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) {
        let want_char_ddgi = (params.flags & HAS_LIGHTMAP) == 0u
            && !vertex_lit
            && (hybrid_probe || !is_static || enhanced_room_foliage)
            && linear_output
            && (lights.enhanced & RT_DIRECT_BIT) != 0u
            && (lights.enhanced & RT_GI_BIT) != 0u
            && (ddgi.header.near_origin_flags.w & 1) != 0;
        if want_char_ddgi {
            char_ddgi = ddgi_sample(in.world_position.xyz, select(vec3<f32>(0.0, 1.0, 0.0), normal, has_normal), view_dir, false);
        }
}
        if (params.flags & HAS_LIGHTMAP) != 0u {
            diffuse_sum = self_lit + baked;
        } else if vertex_lit {
@if(VERTEX_COLORS) {
            ambient_sum = in.color.rgb * mix(vec3<f32>(1.0), room_kept, LIGHTMAP_OCCLUDED);
            if enhanced && dark_room_light() > 0.001 {
                let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
                let lifted = apply_dark_room_lift(decode_22(ambient_sum), normal, has_normal, ao_lin);
                ambient_sum = encode_22(min(lifted, vec3<f32>(1.0)));
            }
}
            from_probes = true;
        } else if hybrid_probe {
            let probe_n = select(vec3<f32>(0.0), normal, has_normal);
            indirect_raw = probe_indirect_linear(owner, probe_n);
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) {
            if want_char_ddgi {
                let gi_strength = ddgi.header.bounce_params.z;
                indirect_raw = mix(indirect_raw * gi_strength, char_ddgi.rgb, char_ddgi.w);
            }
}
            if probe_list.sun_way.w > 0.5 {
                let hemi = select(0.75, 0.55 + 0.45 * clamp(normal.y * 0.5 + 0.5, 0.0, 1.0), has_normal);
                let sky_floor = max(decode_22(params.world_ambient.rgb), decode_22(params.fog_color.rgb) * 0.35);
                indirect_raw = max(indirect_raw, sky_floor * (0.45 * hemi));
            }
            hybrid_ao = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
            if dark_room_light() > 0.001 {
                indirect_raw = apply_dark_room_lift(indirect_raw, normal, has_normal, hybrid_ao);
            }
            indirect_lin = indirect_raw * ambient_colour * hybrid_ao;
            from_probes = true;
            if probe_list.mode == 1u {
                probe_only = vec4<f32>(encode_22(min(indirect_raw, vec3<f32>(1.0))), 1.0);
            }
        } else if !is_static || enhanced_room_foliage {
            // The area's ambient lights a moving mesh (a creature, a
            // placeable) that has no baked light of its own. Under Enhanced
            // lighting a model of an area takes the light probes' light of
            // where it stands instead, which the lightmaps hold without its
            // lamps (`light_probes.rs`), never below `PROBE_FLOOR` of the
            // flat ambient.
            var area_ambient = params.world_ambient.rgb;
            if enhanced && (params.flags & PROBED) != 0u {
                let probed = probe_light(owner, select(vec3<f32>(0.0), normal, has_normal));
                if probed.w > 0.5 {
                    // Under the baked trial the probes' light is doubled
                    // (below), and the least light is meant after it.
                    let least = select(PROBE_FLOOR, PROBE_FLOOR / BAKED_GAIN_PROBES, baked_trial);
                    area_ambient = max(probed.rgb, params.world_ambient.rgb * least);
                    from_probes = true;
                    if probe_list.mode == 1u {
                        probe_only = vec4<f32>(probed.rgb, 1.0);
                    }
                }
            }
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) {
            if want_char_ddgi {
                let gi_strength = ddgi.header.bounce_params.z;
                let amb_lin = mix(decode_22(area_ambient) * gi_strength, char_ddgi.rgb, char_ddgi.w);
                area_ambient = encode_22(min(amb_lin, vec3<f32>(1.0)));
            }
}
            if enhanced && dark_room_light() > 0.001 {
                let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
                let lifted = apply_dark_room_lift(decode_22(area_ambient), normal, has_normal, ao_lin);
                area_ambient = encode_22(min(lifted, vec3<f32>(1.0)));
            }
            ambient_sum = ambient_sum + ambient_colour * area_ambient * room_kept;
        }
@if(ENHANCED_LIGHTING) {
        if enhanced && from_probes && has_normal {
            if vertex_lit {
@if(VERTEX_COLORS) {
                around = decode_22(in.color.rgb * BAKED_GAIN_PROBES);
}
            } else {
                around = probe_mirrored(owner, reflect(-view_dir, normal), hybrid_probe);
                if baked_trial && !hybrid_probe {
                    around *= select(decode_22(vec3<f32>(BAKED_GAIN_PROBES)).x, BAKED_GAIN_PROBES, params.ambient.w == 2.0);
                }
            }
        }
}
        let fight_normal = select(vec3<f32>(0.0, 1.0, 0.0), shade_normal, has_normal);
        // The normal a shadow ray starts off along: geometric normal on a mesh with
        // normals, none on a mesh without normals.
        let surface_normal = select(vec3<f32>(0.0), geom_normal, has_normal);
        let position = in.world_position.xyz;
        // The fight's lights are summed apart and added the way a room adds
        // them (below).
        var fight = vec3<f32>(0.0);
        // Under the baked trial a model that the probes light takes the
        // bake's light from them: the fitted lights, the sun and the sky.
        // The game's ambient-only lamps stand for that light, so they are
        // left out, and so are the fitted lights. In unk_m44ac a lamp with a
        // reach of 5000 metres lit every model alike, in sun and in shade,
        // and the fitted lights lit the corner's cylinders a second time.
        // The owner said on 21 November 2026: "plasteel cylinders a bit too
        // evenly illuminated by corner light".
        let probed_bake = baked_trial && from_probes;
        // Only a character with authored surface data gets the linear lamp
        // sum. Hybrid probes supply their own linear direct light instead.
        let mapped = pbr_on && has_normal && (params.flags & (HAS_PBR_RM | HAS_NORMAL_MAP | HAS_BUMPMAP)) != 0u;
        let character = enhanced && params.ambient.w == 2.0 && !hybrid_probe
            && (mapped || skin_on || eye_on);
        // On mapped characters the colour texture's inverse alpha tells
        // how reflective the finish is. Keep a weak reflection on dry
        // surfaces. Metals keep their own reflectance and the Fresnel
        // term still brings up the edges at grazing angles.
        var lamp_pbr = pbr;
        if character && mapped && (params.flags & (ENVMAP | HAS_PBR_RM)) == (ENVMAP | HAS_PBR_RM) {
            let finish = smoothstep(0.0, 0.4, pbr.shiny);
            lamp_pbr.f0 *= mix(0.35, 1.0, max(finish, pbr.metalness));
        }
        var lamp_diffuse = params.diffuse.rgb;
        var lamp_ambient = ambient_colour;
        if character {
            lamp_diffuse = decode_22(lamp_diffuse);
            lamp_ambient = decode_22(lamp_ambient);
            ambient_sum = decode_22(ambient_sum);
            diffuse_sum = vec3<f32>(0.0);
        }
        // A prop whose lightmap stands in for the room's light, as a room's
        // lightmap does (`project_props`: a Jedi Academy prop lit by its
        // level's light grid, or by the bake). It takes the light a room's
        // surface takes, and no more. The lamps of the list and the area's
        // sun are in that lightmap already, or are not in the room's, so
        // they are left out. Under a bake the fitted lights are in it too.
        // A fight's lights (a blade, a bolt) still light it. The owner saw
        // the rocks' faces toward a lamp lit twice under a bake (24 November
        // 2026).
        let stands_in = (params.flags & HAS_LIGHTMAP) != 0u && (params.flags & ROOM_LIGHTMAP) != 0u
            && (params.flags & ROOM) == 0u;
        // Whether a light reaches a mesh is judged once for the whole mesh,
        // from its origin, so a creature is lit or not as one piece. The
        // light then fades out over the last tenth of its radius. (The
        // Endar Spire's storage box: the owner's screenshot reads (61, 71,
        // 98), this rule (56, 65, 89), a cut-off at the radius from each
        // fragment (143, 148, 171).)
        let origin = place_in_cell(get_world_from_local(in.instance_index)[3].xyz);
        // The characters whose shadows fall here, leaving out the mesh's
        // own character.
@if(!TRANSPARENT_SURFACE && !COMPUTE_SHADOW_RAYS) {
@if(SHADOWED_SURFACE) {
        if (params.flags & SHADOWED) != 0u {
            var near_owner = owner;
            if near_owner == NO_OWNER {
                near_owner = untagged_owner(origin);
            }
            near = near_casters(position, select(vec3<f32>(0.0), normal, has_normal), VIS_ROOMS, near_owner, in.position.xy);
        }
}
}
        // A room's mesh without a lightmap is lit here too, and takes a
        // fight's lights the way the rest of its room does (below).
        let room = (params.flags & ROOM) != 0u;
        if !room {
            let res = combat_lights_fused(
                position,
                fight_normal,
                geom_normal,
                shade_normal,
                has_normal,
                view_dir,
                pbr_on,
                pbr.roughness,
                pbr.f0,
                legacy_fight_shiny,
                want_fight_spec,
                VIS_ROOMS,
                false,
                is_static && !enhanced_room_foliage,
                near,
                in.position.xy,
                sr,
            );
            fight = res.lit;
            fused_fight_spec = res.spec;
        }
@if(TILED_LIGHTS) {
        let skip_non_combat = hybrid_probe
            || (vertex_lit && (params.flags & VERTEX_LIGHT_ALONE) != 0u)
            || (probed_bake && probe_list.lamps_off != 0u);
        if !skip_non_combat {
            var nmask = lights.light_masks.y;
            if is_static && !enhanced_room_foliage {
                nmask = nmask & lights.light_masks.z;
            }
            if probed_bake {
                nmask = nmask & lights.light_masks.w;
            }
            while nmask != 0u {
                let i = countTrailingZeros(nmask);
                nmask = nmask & (nmask - 1u);
                let light = light_at(i);
                let at = light.position_radius.xyz;
                let radius = light.position_radius.w;
                let to_origin = at - origin;
                let origin_d2 = dot(to_origin, to_origin);
                if origin_d2 >= radius * radius {
                    continue;
                }
                let reach = 1.0 - smoothstep(0.9 * radius, radius, sqrt(origin_d2));
                if reach <= 0.0 {
                    continue;
                }
                let to_light = at - position;
                let distance = length(to_light);
                let direction = to_light / max(1e-4, distance);
                let facing = select(max(0.0, dot(normal, direction)), 1.0, even);
                let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
                let power = reach * light.color_multiplier.w * falloff;
                var strength = lamp_strength(power, room) * light.color_multiplier.rgb;
                if character {
                    // Colour is stored in gamma space. Intensity and attenuation are linear.
                    strength = decode_22(light.color_multiplier.rgb) * power;
                }
                if light.kind.x != 0u {
                    ambient_sum = ambient_sum + strength * lamp_ambient;
                } else {
                    var kept = 1.0;
@if(!TRANSPARENT_SURFACE) {
                    if facing > 0.0 {
@if(COMPUTE_SHADOW_RAYS) {
                        kept = shadow_rays_char_vis(sr, i);
} @else {
                        kept = light_visibility(i, light, position, surface_normal, near);
}
                    } else if skin_on {
                        // The shadow rays leave out the lights behind a face, which skin takes.
                        kept = light_visibility(i, light, position, surface_normal, near);
                    }
}
@if(EXTERIOR_SUN) {
                    if facing > 0.0 && radius >= SUN_RADIUS {
                        kept = kept * sun_through_windows(position, direction);
                    }
}
                    if character || skin_on || eye_on {
@if(HIDE_SURFACE) {
                        strength *= hide_own_shadow(position, geom_normal, direction, in.position.xy);
}
                        let response = lamp_response(normal, geom_normal, view_dir, direction, facing,
                            lamp_pbr, character && mapped, skin_on, skin, eye_on, eye);
                        diffuse_sum += strength * response.diffuse * kept * lamp_diffuse;
                        surface_shine += strength * response.shine * kept;
                    } else {
                        diffuse_sum = diffuse_sum + ((strength * facing) * kept) * params.diffuse.rgb;
                    }
                }
            }
        }
} @else {
        for (var i = 0u; i < light_count(); i++) {
            let light = light_at(i);
            if light.kind.z == LIGHT_COMBAT {
                continue;
            }
            // A static mesh takes only the lights meant for everything,
            // except un-lightmapped outdoor room foliage under Enhanced lighting.
            if is_static && !enhanced_room_foliage && light.kind.y != LIGHT_DYNAMIC_TYPE_ALL {
                continue;
            }
            if hybrid_probe {
                continue;
            }
            if (probed_bake && light.kind.x != 0u) || stands_in {
                continue;
            }
            if vertex_lit && (params.flags & VERTEX_LIGHT_ALONE) != 0u {
                continue;
            }
            if probed_bake && probe_list.lamps_off != 0u {
                continue;
            }
            let at = light.position_radius.xyz;
            let radius = light.position_radius.w;
            let to_light = at - position;
            let distance = length(to_light);
            let reach = 1.0 - smoothstep(0.9 * radius, radius, length(at - origin));
            if reach <= 0.0 {
                continue;
            }
            // The fragment's own distance sets only the falloff and the
            // direction: there is no cut-off but the reach above.
            let direction = to_light / max(1e-4, distance);
            let facing = select(max(0.0, dot(normal, direction)), 1.0, even);
            let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
            let power = reach * light.color_multiplier.w * falloff;
            var strength = lamp_strength(power, room) * light.color_multiplier.rgb;
            if character {
                // Colour is stored in gamma space. Intensity and attenuation are linear.
                strength = decode_22(light.color_multiplier.rgb) * power;
            }
            if light.kind.x != 0u {
                // A light that only brightens the ambient: no direction.
                ambient_sum = ambient_sum + strength * lamp_ambient;
            } else {
                // Another character's shadow keeps this light off the side
                // that faces it.
                var kept = 1.0;
@if(!TRANSPARENT_SURFACE) {
                if facing > 0.0 {
@if(COMPUTE_SHADOW_RAYS) {
                    kept = shadow_rays_char_vis(sr, i);
} @else {
                    kept = light_visibility(i, light, position, surface_normal, near);
}
                } else if skin_on {
                    // The shadow rays leave out the lights behind a face, which skin takes.
                    kept = light_visibility(i, light, position, surface_normal, near);
                }
}
@if(EXTERIOR_SUN) {
                if facing > 0.0 && radius >= SUN_RADIUS {
                    kept = kept * sun_through_windows(position, direction);
                }
}
                if character || skin_on || eye_on {
@if(HIDE_SURFACE) {
                    strength *= hide_own_shadow(position, geom_normal, direction, in.position.xy);
}
                    let response = lamp_response(normal, geom_normal, view_dir, direction, facing,
                        lamp_pbr, character && mapped, skin_on, skin, eye_on, eye);
                    diffuse_sum += strength * response.diffuse * kept * lamp_diffuse;
                    surface_shine += strength * response.shine * kept;
                } else {
                    diffuse_sum = diffuse_sum + ((strength * facing) * kept) * params.diffuse.rgb;
                }
            }
        }
}
@if(FITTED_LIGHTS) {
        // The area's light fittings light it as they light the rooms (only under fitted-light trials).
        if trial && !probed_bake && !(stands_in && baked_trial) {
            var char_gain = 1.0;
            if (lights.enhanced & RT_DIRECT_BIT) != 0u {
                let char_room = select(
                    mesh_room(in.instance_index),
                    min(u32(probe_hybrid_meta(owner).w + 0.5), VIS_ROOMS),
                    (params.flags & PROBED) != 0u,
                );
                char_gain = fitted_room_scale(char_room);
            }
            let fitted_res = fitted_lights(position, fight_normal, fight_normal, surface_normal, has_normal, VIS_ROOMS, no_casters(), 1.0, 1.0, COMBAT_WRAP, false, pbr_on && has_normal, true, view_dir, pbr.roughness, pbr.f0);
            if probe_is_character(owner) {
                char_gain = char_gain * character_lamp_limit(fitted_res.brightest * char_gain);
            }
            fight = fight + fitted_res.lit * (params.diffuse.rgb * char_gain);
            if pbr_on {
                pbr_spec = pbr_spec + fitted_res.spec * char_gain;
            }
        }
}
        if hybrid_probe {
            // Phase 3 Hybrid Character Lighting: linear indirect 3D probes +
            // live direct fitted lights & twin suns with zero wraparound.
            let hybrid_meta = probe_hybrid_meta(owner);
            var direct_scale = hybrid_meta.x;
            var sun1_vis = hybrid_meta.y;
@if(SUN_STENCIL) {
            // The probes blend a sun's share between places metres apart. The
            // stencil knows the edge of the light, so it decides alone.
            sun1_vis = sun_stencil(position);
}
            let sun2_vis = hybrid_meta.z;
            let model_room = min(u32(hybrid_meta.w + 0.5), VIS_ROOMS);
            var direct_lin = vec3<f32>(0.0);
            var incident_direct = vec3<f32>(0.0);
@if(FITTED_LIGHTS) {
            let s_lit = select(1.0, 0.0, probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5);
            var hybrid_block_rooms = true;
@if(TRANSPARENT_SURFACE) {
            if (params.flags & EVEN_LIGHT) != 0u {
                hybrid_block_rooms = false;
            }
}
            let fitted_res = fitted_lights(
                position,
                fight_normal,
                fight_normal,
                surface_normal,
                has_normal,
                model_room,
                near,
                s_lit,
                s_lit,
                0.0,
                hybrid_block_rooms,
                pbr_on && has_normal,
                true,
                view_dir,
                pbr.roughness,
                pbr.f0,
            );
            if probe_is_character(owner) {
                direct_scale = direct_scale * character_lamp_limit(fitted_res.brightest * direct_scale);
            }
            let fitted_direct = fitted_res.lit * direct_scale;
            if pbr_on {
                pbr_spec = pbr_spec + fitted_res.spec * direct_scale;
            }
            var sun_direct = vec3<f32>(0.0);
            if probe_list.sun_way.w > 0.5 && sun1_vis > 0.0 {
                let s1_face = select(1.0, max(0.0, dot(normal, probe_list.sun_way.xyz)), has_normal);
                var s1_shadow = 1.0;
                if near.caster_mask != 0u && s1_face > 0.0 {
                    s1_shadow = fitted_visibility(position, surface_normal, probe_list.sun_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), false, 0u);
                }
                sun_direct = sun_direct + first_sun() * (s1_face * sun1_vis * s1_shadow);
                if pbr_on && has_normal {
                    pbr_spec = pbr_spec + first_sun() * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * (sun1_vis * s1_shadow);
                }
            }
            if probe_list.sun2_way.w > 0.5 && sun2_vis > 0.0 {
                let s2_face = select(1.0, max(0.0, dot(normal, probe_list.sun2_way.xyz)), has_normal);
                var s2_shadow = 1.0;
                if near.caster_mask != 0u && s2_face > 0.0 {
                    s2_shadow = fitted_visibility(position, surface_normal, probe_list.sun2_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), false, 1u);
                }
                sun_direct = sun_direct + second_sun() * (s2_face * sun2_vis * s2_shadow);
                if pbr_on && has_normal {
                    pbr_spec = pbr_spec + second_sun() * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * (sun2_vis * s2_shadow);
                }
            }
            incident_direct = fitted_direct + sun_direct;
            direct_lin = incident_direct * params.diffuse.rgb;
}
            let local_luma = dot(indirect_raw * hybrid_ao + incident_direct, LUMA);
            let hybrid_dull = min(1.0, pow(max(local_luma, 0.0), 1.0 / 2.2) * 1.25);
            let hybrid_self = self_lit * mix(hybrid_dull, 1.0, smoothstep(0.6, 0.9, max3(texel.rgb)));
            let hybrid_lin = decode_22(hybrid_self) + indirect_lin + direct_lin;
            lighting = encode_22(min(hybrid_lin, vec3<f32>(1.0)));
            hybrid_over = max(hybrid_lin - vec3<f32>(1.0), vec3<f32>(0.0));
@if(LIGHT_TERMS) {
            if probe_list.mode >= TERM_WHOLE {
                has_term_fitted = true;
                term_glow = hybrid_self;
                term_above = encode_22(min(indirect_lin, vec3<f32>(1.0)));
                term_fitted = encode_22(min(direct_lin, vec3<f32>(1.0)));
            }
}
        } else if character {
            // Keep the area's probe and lamp balance. Carry the part over
            // white into the existing HDR path, where it multiplies albedo
            // once and is added before tone mapping.
            let unprobed = baked_trial && (params.flags & PROBED) != 0u && !from_probes;
            let direct_gain = select(dimmed, 1.0, unprobed);
            let ambient_gain = select(direct_gain, BAKED_GAIN_PROBES, probed_bake);
            let glow = select(self_lit, dull_glow, trial);
            var total = decode_22(glow) + ambient_sum * ambient_gain
                + max(vec3<f32>(0.0), diffuse_sum) * direct_gain;
            if skin_on {
                // Soften bright casts on skin. Keep strongly coloured stage lights intact.
                let energy = dot(total, LUMA);
                let weakest = min(total.r, min(total.g, total.b));
                let neutral = smoothstep(0.05, 0.40, weakest / max(energy, 0.0001));
@if(HIDE_SURFACE) {
                // Hide keeps the colour of its light.
                let amount = 0.0;
} @else {
                let amount = 0.85 * neutral * smoothstep(0.25, 0.90, energy);
}
                total = mix(total, vec3<f32>(energy), amount);
            }
            lighting = encode_22(min(total, vec3<f32>(1.0)));
            hybrid_over = max(total - vec3<f32>(1.0), vec3<f32>(0.0));
            surface_shine *= direct_gain;
@if(LIGHT_TERMS) {
            if probe_list.mode >= TERM_WHOLE {
                term_glow = glow;
                term_lamps = encode_22(diffuse_sum * direct_gain);
                if from_probes {
                    let towards = select(vec3<f32>(0.0), normal, has_normal);
                    let above = probe_light_above(owner, towards);
                    let scale = ambient_colour * room_kept * pow(ambient_gain, 1.0 / 2.2);
                    term_above = above * scale;
                    term_sides = (probe_light(owner, towards).rgb - above) * scale;
                    let floor_gain = select(PROBE_FLOOR, PROBE_FLOOR / BAKED_GAIN_PROBES, probed_bake);
                    term_floor = params.world_ambient.rgb * floor_gain * scale;
                }
            }
}
        } else {
            // The diffuse sum never goes below black; the total stops at full.
            lighting = min(vec3<f32>(1.0), ambient_sum + max(vec3<f32>(0.0), diffuse_sum));
            if trial {
                // Under the trial a placeable, a door or a creature keeps half of
                // the light that the area's ambient and lamps give it, as a
                // room keeps half of its baked light. A lightmapped surface keeps
                // its own glow, and its baked light is halved already. Any other
                // surface keeps half of its own glow where its texture is dull
                // (`dull_glow`).
                var own = self_lit;
                var kept = dull_glow;
                if (params.flags & HAS_LIGHTMAP) != 0u {
                    own = self_lit + baked;
                    kept = own;
                }
                let lamps = min(vec3<f32>(1.0), ambient_sum + max(vec3<f32>(0.0), diffuse_sum - own));
                lighting = min(vec3<f32>(1.0), kept + lamps * dimmed);
                if baked_trial && from_probes {
                    // Under the baked trial the probes hold the baked lightmaps'
                    // light, the sun's and the sky's with it, so a character
                    // keeps all of it. Only the lamps' light is halved. The
                    // owner walked the Dantooine enclave's bake on 18 November
                    // 2026 and said: "all npcs are very dark".
                    lighting = min(vec3<f32>(1.0), kept + ambient_sum * BAKED_GAIN_PROBES
                        + max(vec3<f32>(0.0), diffuse_sum - own) * dimmed);
@if(LIGHT_TERMS) {
                    if probe_list.mode >= TERM_WHOLE {
                        let towards = select(vec3<f32>(0.0), normal, has_normal);
                        let scale = ambient_colour * room_kept * BAKED_GAIN_PROBES;
                        let probed = probe_light(owner, towards).rgb;
                        let above = probe_light_above(owner, towards);
                        term_glow = kept;
                        term_above = above * scale;
                        term_sides = (probed - above) * scale;
                        if vertex_lit {
                            // The baked light counts as the probes' light, all
                            // of it on the sides.
                            term_above = vec3<f32>(0.0);
                            term_sides = ambient_sum * BAKED_GAIN_PROBES;
                        }
                        term_lamps = max(vec3<f32>(0.0), diffuse_sum - own) * dimmed;
                        term_floor = params.world_ambient.rgb * (PROBE_FLOOR / BAKED_GAIN_PROBES) * scale;
                    }
}
                } else if baked_trial && (params.flags & PROBED) != 0u {
                    // A model that no probe is near keeps all of the area's
                    // ambient and lamps, as it does today. The rooms show
                    // their bake whole, so nothing is left to match by halving
                    // it. A race track has no walkable floor and so no probe
                    // near its swoop bike. The owner said on 20 November 2026:
                    // "the swoop vehicle in the racing minigames is very dark".
                    lighting = min(vec3<f32>(1.0), kept + lamps);
                }
@if(VERTEX_COLORS) {
                // The light stored on a placeable's corners is a bake's too.
                // A split bake leaves the suns' direct light out, so the
                // placeable takes it here, as a room does. Without ray
                // tracing the probes say how much of a sun reaches it.
                if vertex_lit && has_normal && (lights.enhanced & SPLIT_LIGHT_BIT) != 0u {
                    var reach = probe_hybrid_meta(owner).yz;
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) {
                    if (lights.enhanced & RT_DIRECT_BIT) != 0u && (rt_direct.header.dims_flags.z & 1u) != 0u {
                        let traced = rt_direct_sample(in.position.xy, view_distance(in.position.z), geom_normal, true);
                        reach = select(reach, vec2<f32>(traced.sun1_vis, traced.sun2_vis), traced.weight >= 0.05);
                    }
}
@if(SUN_STENCIL) {
                    reach.x *= sun_stencil(position);
}
                    let first = first_sun()
                        * (max(0.0, dot(normal, probe_list.sun_way.xyz)) * reach.x * step(0.5, probe_list.sun_way.w));
                    let second = second_sun()
                        * (max(0.0, dot(normal, probe_list.sun2_way.xyz)) * reach.y * step(0.5, probe_list.sun2_way.w));
                    let lit = decode_22(lighting) + first + second;
                    lighting = encode_22(min(lit, vec3<f32>(1.0)));
                    hybrid_over = max(lit - vec3<f32>(1.0), vec3<f32>(0.0));
                }
}
            }
        }
        if enhanced {
            fight_added = fight * FIGHT_GAIN_ENHANCED;
        } else {
            let headroom = 1.0 - dot(lighting, LUMA);
            lighting = add_fight_light(lighting, fight * FIGHT_GAIN * headroom);
        }
    }
}
@if((RAY_QUERIES || COMPUTE_SHADOW_RAYS) && !NON_ROOM_SURFACE && RT_DIRECT_SHADING) {
    let rt_is_water = (params.flags & WATER) != 0u
        || ((params.flags & OPAQUE_WATER) != 0u && enhanced && (lights.enhanced & MODERN_WATER_BIT) != 0u);
    let rt_direct_on = enhanced && !rt_is_water && linear_output
        && (lights.enhanced & RT_DIRECT_BIT) != 0u
        && (rt_direct.header.dims_flags.z & 1u) != 0u
        && !is_room_emissive
        && (params.flags & ON_TOP) == 0u
        && (params.flags & ROOM) != 0u
        && (params.flags & PROBED) == 0u;
    let ddgi_flags = ddgi.header.near_origin_flags.w;
    let rt_gi_on = (lights.enhanced & RT_GI_BIT) != 0u && (ddgi_flags & 1) != 0;
    let ddgi_lit_surf = (params.flags & ROOM) != 0u || (params.flags & UNLIT) == 0u;
    let ddgi_want_dyn = ddgi_lit_surf && linear_output
        && ((ddgi_flags & 16) != 0 || (!rt_direct_on && (ddgi_flags & 8) == 0 && (ddgi_flags & 33) == 33));
    // In a baked area the probes gather only the light of fights (flag 128 of
    // `rt_gi.rs`) and hold no other light. The bake has it.
    let ddgi_want_full = !ddgi_want_dyn && (ddgi_flags & 128) == 0 && (rt_direct_on || (ddgi_lit_surf && linear_output && (ddgi_flags & 8) != 0));
    var ddgi_res = vec4<f32>(0.0);
    if rt_gi_on && (ddgi_want_full || ddgi_want_dyn) {
        ddgi_res = ddgi_sample(in.world_position.xyz, shade_normal, view_dir, ddgi_want_dyn);
    }
}
@if(!TRANSPARENT_SURFACE && !NON_ROOM_SURFACE) {
@if(SHADOWED_SURFACE) {
    if run_room_shadow {
@if(COMPUTE_SHADOW_RAYS) {
@if(RT_DIRECT_SHADING && !SHADOW_DEBUG) {
        let skip_room_shadow = rt_direct_on && ddgi_res.w >= 0.999 && !trial
            && (params.flags & SHORE_WATER) == 0u;
} @else {
        let skip_room_shadow = false;
}
        if !skip_room_shadow && raw_has_normal && (sr.x & 0x80000000u) != 0u {
            let mult = vec3<f32>(
                f32(sr.y & 0xffu),
                f32((sr.y >> 8u) & 0xffu),
                f32((sr.y >> 16u) & 0xffu),
            ) * (1.0 / 255.0);
            let shaded = lighting * mult;
            unshadowed = saturate(dot(shaded, LUMA) / max(dot(lighting, LUMA), 1e-4));
            lighting = shaded;
        }
} @else {
        // A room's light is baked, so a shadow takes the blocked lights'
        // share of it. A mesh without normals (some rooms' walls) takes no
        // shadow. A fight's light is shadowed where it is added (below).
        let normal = select(vec3<f32>(0.0), geom_normal, raw_has_normal);
        near = near_casters(in.world_position.xyz, normal, mesh_room(in.instance_index), NO_OWNER, in.position.xy);
@if(RAY_QUERIES && RT_DIRECT_SHADING && !SHADOW_DEBUG) {
        // When ReSTIR DI + full-coverage DDGI replace the baked room light
        // completely (`1.0 - gi_cov == 0.0`), `room_shadow`'s output is
        // multiplied by zero and discarded; skip its rays/capsules losslessly.
        let skip_room_shadow = rt_direct_on && ddgi_res.w >= 0.999 && !trial
            && (params.flags & SHORE_WATER) == 0u;
} @else {
        let skip_room_shadow = false;
}
        if !skip_room_shadow {
        var shaded = lighting;
        if raw_has_normal {
            let room = mesh_room(in.instance_index);
            // Under the baked trial a room's lightmap holds, as its alpha,
            // the share of the area's suns that reaches the texel
            // (`detail_bake`'s `write_sets`).
            let sunlit = select(1.0, lightmap_texel.a, baked_room);
            shaded = room_shadow(in.world_position.xyz, geom_normal, room, lighting, near, sunlit, baked_room);
        }
@if(SHADOW_DEBUG) {
        if shadows.debug == 2u {
            return vec4<f32>(shaded, 1.0);
        }
        // `KJK_SHADOW_DEBUG=3` and 4: the rooms show the tile atlas's
        // characters' layer or its placeables' over the screen, black where
        // a tile holds a caster.
        if shadows.debug == 3u || shadows.debug == 4u {
            let uv = in.position.xy / view.viewport.zw;
            let layer = i32(shadows.debug - 3u);
            return vec4<f32>(vec3<f32>(textureSampleCompareLevel(tile_atlas, tile_sampler, uv, layer, 0.9999)), 1.0);
        }
        if shadows.debug != 0u && !trial {
            return vec4<f32>(vec3<f32>(dot(shaded, LUMA) / max(dot(lighting, LUMA), 1e-4)), 1.0);
        }
}
        // The area's light fittings lose as much to these shadows as the
        // baked light does (below). With none of the baked light kept
        // (`KJK_SHADOW_DEBUG=9`, the level editor's Lamps only) there is no
        // share to take, and the fittings keep all of theirs.
        unshadowed = select(
            saturate(dot(shaded, LUMA) / max(dot(lighting, LUMA), 1e-4)),
            1.0,
            shadows.debug == 9u,
        );
        lighting = shaded;
        }
}
    }
}
}
    // A fight's lights on a room's baked light: a bolt's pool on the floor,
    // a blade's glow on the walls, a deflection's flash.
    // They add as much as the baked light leaves room for: a pool shows in
    // a dark corridor, a lit hall only warms, never washes out to white.
@if(!TRANSPARENT_SURFACE && !NON_ROOM_SURFACE) {
    if (params.flags & ROOM) != 0u {
        let room = mesh_room(in.instance_index);
        let has_normal = raw_has_normal;
        let combat_n = select(vec3<f32>(0.0, 0.0, 1.0), select(geom_normal, shade_normal, pbr_on), has_normal);
        let combat_res = combat_lights_fused(
            in.world_position.xyz,
            combat_n,
            geom_normal,
            shade_normal,
            has_normal,
            view_dir,
            pbr_on,
            pbr.roughness,
            pbr.f0,
            legacy_fight_shiny,
            want_fight_spec,
            room,
            true,
            false,
            near,
            in.position.xy,
            sr,
        );
        var fight = combat_res.lit;
        fused_fight_spec = combat_res.spec;
        let fitted_normal = select(vec3<f32>(0.0, 0.0, 1.0), geom_normal, has_normal);
        let spec_normal = select(fitted_normal, shade_normal, pbr_on && has_normal);
        // A room's surface with a baked lightmap holds the fitted lights'
        // light already.
        // The fittings' own shadows of the characters and placeables near.
@if(FITTED_LIGHTS) {
        let surf_normal = select(vec3<f32>(0.0), fitted_normal, has_normal);
        if trial && !baked_room {
            let fitted_res = fitted_lights(in.world_position.xyz, spec_normal, spec_normal, surf_normal, has_normal, room, near, 1.0, 1.0, COMBAT_WRAP, false, pbr_on && has_normal, true, view_dir, pbr.roughness, pbr.f0);
            fight = fight + fitted_res.lit * unshadowed;
            if pbr_on && !is_room_emissive {
                pbr_spec = pbr_spec + fitted_res.spec * unshadowed;
            }
        } else if baked_room {
            let do_shadow = near.caster_mask != 0u;
            let base_baked_lin = decode_22(min(baked, vec3<f32>(1.0)) * unshadowed)
                + baked_linear_hdr * unshadowed;
            let want_spec = pbr_on && has_normal && !is_room_emissive
                && dot(base_baked_lin, LUMA) * 1.6 > 0.01;
            if do_shadow || want_spec {
                // The bake holds the fittings' light and static placeables' shadows,
                // so only dynamic character casters shadow the fitted lights here.
                let room_sunlit = select(0.0, lightmap_texel.a, do_shadow && probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5);
                var room_near = no_casters();
                if do_shadow {
                    room_near = characters_only(near);
                }
                let given = fitted_lights(in.world_position.xyz, fitted_normal, spec_normal, surf_normal, has_normal, room, room_near, room_sunlit, 0.0, COMBAT_WRAP, false, want_spec, false, view_dir, pbr.roughness, pbr.f0);
                // The lamps make highlights of their own (`given.spec`).
                around = max(around - given.whole * fitted_room_scale(room), around * 0.1);
                if do_shadow {
                    // Where no fitting reaches, nothing is blocked.
                    let whole = dot(given.whole, LUMA);
                    if whole > 1e-4 {
                        let share = saturate(dot(given.lit, LUMA) / whole);
                        fitted_kept = mix(FITTED_BOUNCE, 1.0, share);
                    }
                    lighting = lighting * fitted_kept;
                }
                if want_spec {
                    let baked_ext_lin = decode_22(min(baked, vec3<f32>(1.0)) * (unshadowed * fitted_kept))
                        + baked_linear_hdr * (unshadowed * fitted_kept);
                    let room_spec_vis = clamp(dot(baked_ext_lin, LUMA) * 1.6, 0.0, 1.35);
                    if room_spec_vis > 0.01 {
                        pbr_spec = pbr_spec + given.spec * room_spec_vis;
                    }
                }
            }
        }
}
@if(WET_SURFACE && OWN_SURFACE && ROCK_WALL) {
        // Wet stone ridges reflect the same overhead light as the trail.
        if ground_on && ground.water_look.y > 0.5 && baked_room && pbr_on && weather.light.y > 0.0 {
            let up = smoothstep(0.22, 0.89, reflect(-view_dir, shade_normal).y);
            let sky = (decode_22(baked) + baked_linear_hdr) * unshadowed * fitted_kept;
            let coat = clamp(weather.rain.z, 0.0, 1.0) * (1.0 - wall_foot_share) * pbr.cavity;
            let slick = 1.0 - smoothstep(0.21, 0.48, ground_px.roughness);
            pbr_spec += sky * (0.058 * coat * slick * up * up * up);
        }
}
@if(WET_SURFACE && GROUND_LAYERS && !BARK && !OWN_SURFACE) {
        if ground_on && soil_share > 0.001 && ground.water_look.y > 0.5 && baked_room && pbr_on && weather.light.y > 0.0 {
            // The broad lobe of a rough film also sees diffuse light from
            // the canopy. Use the incident light already in the bake.
            // At grazing angles and in pools the sharp reflection takes over.
            let sky_ray = reflect(-view_dir, shade_normal);
            let broad = smoothstep(0.24, 0.88, sky_ray.y);
            let share = clamp(weather.rain.z, 0.0, 1.0) * (1.0 - puddle_mask)
                * smoothstep(0.24, 0.65, dot(view_dir, geom_normal)) * pbr.cavity;
            let incident = (decode_22(baked) + baked_linear_hdr) * unshadowed * fitted_kept;
            // The broad glints dissolve when many wet grains project onto
            // a single pixel. Keep their aggregate out of the distant haze.
            let nearby = 1.0 - smoothstep(4.0, 13.0, length(eye_in_cell() - in.world_position.xyz));
            // Resolve the wet facets of the soil scan up close. Use the
            // original roughness before the continuous rain film smooths it.
            let slick = 1.0 - smoothstep(0.36, 0.77, ground_px.roughness);
            let facet = smoothstep(0.48, 0.92, sky_ray.y);
            let grain = mix(0.014, 0.092, slick * facet) * (1.0 - 0.48 * deep_soil);
            let seep = ground_boot * ground_pool_out * (1.0 - ground_stamp_out);
            let crest = ground_rim * (1.0 - ground_stamp_out);
            print_sky = incident;
            pbr_spec += incident * (crest * (0.0015 + 0.055 * broad * broad * broad));
            let film = mix(0.009, grain, nearby * (1.0 - ground_stamp_out)) * (1.0 - seep);
            pbr_spec += soil_share * incident * (film * share * broad * broad);
            // The two sides of a ring face different parts of the sky.
            // Retain that difference when a blurred reflection or the
            // packed screen normal cannot resolve the moving crest.
            if deep_soil > 0.0 {
                let crest = max(0.0, dot(ring_slope, view_dir.xz));
                let mid = smoothstep(2.0, 8.0, length(eye_in_cell() - in.world_position.xyz));
                let rim = min(0.62, (5.6 * crest + 2.7 * length(ring_slope)) * (1.0 + mid));
                // Smooth wet ridges and ring crests reflect a wider patch of
                // sky than shaded grit. Preserve the trough between crests.
                let sky = max(incident, decode_22(params.fog_color.rgb) * 0.38);
                let ridge = slick * facet * share * nearby * deep_soil;
                let bead = 0.28 * ridge * ridge * (1.0 - ground_stamp_out) * (1.0 - seep);
                let gloss = deep_soil * smoothstep(0.2, 0.8, shade_normal.y)
                    * (0.012 * share + 0.035 * puddle_mask * broad);
                pbr_spec += soil_share * sky * vec3<f32>(0.72, 0.92, 1.0) * (rim + bead + gloss);
            }
        }
}
        if baked_room && pbr_on && has_normal {
            let sun_vis = lightmap_texel.a * unshadowed * fitted_kept;
            if sun_vis > 0.01 && probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5 {
@if(BARK) {
                pbr_spec = pbr_spec + first_sun() * ggx_spec(bark_wet_normal, view_dir, probe_list.sun_way.xyz, max(pbr.roughness, 0.22), pbr.f0) * sun_vis;
} @else {
                pbr_spec = pbr_spec + first_sun() * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * sun_vis;
}
            }
            if sun_vis > 0.01 && probe_list.sun2_way.w > 0.5 && probe_list.sun_curve.w < 0.5 {
@if(BARK) {
                pbr_spec = pbr_spec + second_sun() * ggx_spec(bark_wet_normal, view_dir, probe_list.sun2_way.xyz, max(pbr.roughness, 0.22), pbr.f0) * sun_vis;
} @else {
                pbr_spec = pbr_spec + second_sun() * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * sun_vis;
}
            }
            if !is_room_emissive && (params.flags & HAS_DIR_LIGHTMAP) != 0u && dir_str > 0.01 {
                var dir_share = dir_str * 0.35;
@if(MATERIAL_WEATHER) {
                // An even sky over the surface gives a strength of 2/3: only
                // the light beyond it comes from one way and makes a
                // highlight. The rest is left to the reflections.
@if(BARK) {
                dir_share = dir_str * 0.42;
} @else {
                let aimed = clamp((dir_str - 2.0 / 3.0) * 3.0, 0.0, 1.0);
                dir_share = mix(dir_share, aimed * 0.35, weather.light.x);
}
}
                let dir_baked = (decode_22(baked) + baked_linear_hdr) * (dir_share * unshadowed * fitted_kept);
@if(ROCK_WALL && (HAS_PAINT_COAT || WET_SURFACE)) {
                rock_film_glint = rock_film_sky_glint;
}
@if(BARK) {
                let dir_luma = dot(dir_baked, LUMA);
                let bark_dir_spec = mix(dir_baked, vec3<f32>(dir_luma) * vec3<f32>(0.90, 0.95, 1.04), 0.85);
                pbr_spec = pbr_spec + ggx_spec(bark_wet_normal, view_dir, dom_dir, max(pbr.roughness, 0.22), pbr.f0) * bark_dir_spec;
} @else {
                pbr_spec = pbr_spec + ggx_spec(shade_normal, view_dir, dom_dir, max(pbr.roughness, 0.28), pbr.f0) * dir_baked;
}
@if(ROCK_WALL && (HAS_PAINT_COAT || WET_SURFACE)) {
                rock_film_glint = ROCK_FILM_LAMP_GLINT * rock_film_sky_glint;
}
            }
        }
        if enhanced {
            fight_added = fight * FIGHT_GAIN_ENHANCED;
            // The baked level above 1 is added as linear light, as the
            // live fitted lights add theirs. The level up to 1 is in
            // `lighting`, which stops at 1.
            if baked_room {
                // A glowing surface's own glow is not part of it: a lamp's
                // tube shows as bright as it does under the live lights.
                if linear_output {
                    if is_linear_lm {
                        if max3(baked_linear_hdr) > 0.0 {
                            let over_unshadowed = select(pow(max(unshadowed, 0.0), 2.2), 1.0, unshadowed >= 0.9999);
                            baked_over = baked_linear_hdr * (over_unshadowed * fitted_kept);
                        }
                    } else if max3(baked) > 1.0 {
                        let over_lin = decode_22(max(baked, vec3<f32>(1.0))) - vec3<f32>(1.0);
                        baked_over = over_lin * (unshadowed * fitted_kept);
                    }
                } else {
                    var over = vec3<f32>(0.0);
                    if is_linear_lm {
                        over = baked_linear_hdr * (unshadowed * fitted_kept);
                    } else if max3(baked) > 1.0 {
                        over = (decode(max(baked, vec3<f32>(1.0))) - vec3<f32>(1.0)) * (unshadowed * fitted_kept);
                    }
                    if max3(over) > 0.0 {
                        fight_added = encode(decode(fight_added) + over);
                    }
                }
            }
        } else {
            let headroom = 1.0 - dot(lighting, LUMA);
            lighting = add_fight_light(lighting, fight * FIGHT_GAIN * headroom);
        }
    }
}
@if(ENHANCED_LIGHTING) {
@if(TRANSPARENT_SURFACE) {
    // Transparent room surfaces skip the opaque combat loop above, so compute
    // their combat specular here before `near` goes out of scope.
    var pre_fight_spec = fused_fight_spec;
    if (params.flags & ROOM) != 0u && want_fight_spec && lights.combat_count != 0u {
        let room = mesh_room(in.instance_index);
        if pbr_on {
            pre_fight_spec = fight_highlights_pbr(in.world_position.xyz, shade_normal, geom_normal, view_dir, pbr.roughness, pbr.f0, room, near, in.position.xy);
        } else {
            pre_fight_spec = fight_highlights(in.world_position.xyz, in.world_normal, room, near, in.position.xy) * legacy_fight_shiny;
        }
    }
}
}
    // A lightning flash lights everything near it, rooms too, which the
    // light list leaves to their lightmaps (EXE-NOTES `LIGHTNING_LIGHT`).
    // Fixed function's light sum stops at full: the flash's light (colour
    // keys up to 1 × multiplier 100) shows a surface's own texture, not
    // white.
    // Without a flash nothing here runs: the look is as it was.
    if lights.flash_at.w > 0.0 {
        lighting = min(
            vec3<f32>(1.0),
            lighting + flash(in.world_position.xyz, lights.flash_at, lights.flash_colour.rgb)
        );
    }
    let diffuse_scale = select(1.0, (1.0 - pbr.metalness * 0.72) * pbr.cavity, pbr_on);
@if(GROUND_LAYERS && ROCK_WALL && !BARK && !OWN_SURFACE && ENHANCED_LIGHTING) {
    // A loose sand floor sends warm light back onto unbaked rock.
    // The lower hemisphere is more visible to downward-facing ledges.
    let sand_wind = ground.hex_look.zw;
    if ground_on && !baked_trial && (params.flags & HAS_LIGHTMAP) == 0u
        && dot(sand_wind, sand_wind) > 0.0001 {
        let ground_bounce = vec3<f32>(0.42, 0.27, 0.145);
        let exposure = clamp(0.74 - 0.26 * shade_normal.y, 0.48, 1.0);
        let reflected = ground_bounce * exposure * surface_open.y * (1.0 - wall_foot_share);
        lighting = encode_22(min(vec3<f32>(1.0), decode_22(lighting) + reflected));
    }
}
@if(BUILT_SURFACE && ENHANCED_LIGHTING) {
    let built_unbaked = !baked_trial && (params.flags & HAS_LIGHTMAP) == 0u;
    if built_unbaked {
        lighting = encode_22(min(vec3<f32>(1.0), decode_22(lighting) + built_bounce(shade_normal, pbr.metalness)));
    }
}
    var colour = lighting * base.rgb;
    var env_shine = vec3<f32>(0.0);
    var has_env_shine = false;
@if(HIDE_SURFACE) {
    // Hide mirrors its env map by itself (`hide_room_shine`), on its body alone.
    let env_mapped = false;
} @else {
    let env_mapped = (params.flags & ENVMAP) != 0u;
}
    if env_mapped {
        // Reflection mapping as KOTOR sets it up, done per fragment: the
        // direction from the eye to the point, mirrored about the surface
        // normal, picks the cube map's texel in the game's world (z up), not
        // the eye's: its executable turns the eye-space reflection by the
        // camera's orientation (a texture matrix). So a floor mirrors the
        // part of its cube map above the horizon, as high as the eye looks
        // down. The base texture's alpha masks the shine (one minus it
        // weighs the cube's colour, added to the lit texel): an opaque
        // texel has none.
        let incident = safe_normalize(in.world_position.xyz - eye_in_cell(), vec3<f32>(0.0, 0.0, -1.0));
        let reflect_n = select(geom_normal, shade_normal, pbr_on && raw_has_normal);
        let mirrored = reflect(incident, reflect_n);
        // Bevy's world (y up) back to the game's (z up).
        let lookup = vec3<f32>(mirrored.x, -mirrored.z, mirrored.y);
        var shine = textureSample(envmap_texture, envmap_sampler, lookup).rgb;
        if (params.flags & SPHERE_ENVMAP) != 0u {
            // A flat env map, sphere-mapped as fixed function does it: the
            // eye-space reflection r picks (r.x, r.y) / m + 1/2, m being
            // 2 |r + (0, 0, 1)|.
            let eye = mat3x3<f32>(
                view.view_from_world[0].xyz,
                view.view_from_world[1].xyz,
                view.view_from_world[2].xyz
            );
            let r = eye * way_in_world(mirrored);
            let m = 2.0 * length(r + vec3<f32>(0.0, 0.0, 1.0));
            let at = r.xy / max(m, 1e-4) + vec2<f32>(0.5);
            shine = textureSample(sphere_texture, sphere_sampler, at).rgb;
        }
        env_shine = shine;
        has_env_shine = true;
        if !pbr_on {
            colour = min(colour + shine * (1.0 - texel.a), vec3<f32>(1.0));
        }
    }
@if(WATER_SURFACE) {
    let water = (params.flags & WATER) != 0u;
    let opaque_water = (params.flags & OPAQUE_WATER) != 0u && enhanced && (lights.enhanced & MODERN_WATER_BIT) != 0u;
    let modern_water = (water && enhanced && (lights.enhanced & MODERN_WATER_BIT) != 0u) || opaque_water;
    var water_alpha = 1.0;
    var water_foam = 0.0;
    if water || opaque_water {
        if modern_water {
            let lit_base = select(base.rgb, lighting * base.rgb, opaque_water && (params.flags & HAS_LIGHTMAP) != 0u);
            // An area with water files draws its opaque sea with the water
            // system's body (odyssey_water_body.wesl).
            var w_res: WaterShade;
            if opaque_water && water_field_on() {
                // The open sea is not shaded by its lightmap: a sea's meshes
                // are lit apart (Lehon's painted sea is, its far plane is
                // not), and the step between them would show.
                w_res = water_sea(in, uv, dp1, dp2, duv1, duv2, linear_output, lighting, false);
@if(DETAIL_NORMAL) {
                // The reflections read the live waves' normal from here, at
                // 35 % of its tilt: rough water blurs what it reflects, and the
                // full tilt breaks the reflection of a structure across the
                // water into hard patches of its dark rim and its floor.
                detail_normal = normalize(mix(vec3<f32>(0.0, 1.0, 0.0), water_sea_normal, 0.35));
}
            } else {
                if water && !opaque_water && water_field_on() {
                    river_set_at(in, dp1, dp2, duv1, duv2);
                }
@if(RIVER_SURFACE) {
                if water && !opaque_water && water_field_on() {
                    var river_feet = vec4<f32>(0.0);
@if(FALL_FEET) {
                    river_feet = foot_foam(in.world_position.xyz);
}
                    let r_res = water_river(in, uv, dp1, dp2, duv1, duv2, linear_output, lighting, river_feet);
                    w_res = WaterShade(r_res.rgb, r_res.alpha, r_res.foam, r_res.foam_col);
                } else {
                    w_res = water_modern(in, uv, dp1, dp2, duv1, duv2, linear_output, lit_base, opaque_water);
                }
} @else {
                w_res = water_modern(in, uv, dp1, dp2, duv1, duv2, linear_output, lit_base, opaque_water);
                // A river's current shows the original's ripples running
                // downstream (`odyssey_water_river.wesl`).
                w_res.rgb = river_ripples(w_res.rgb, base.rgb, textureSampleLevel(base_texture, base_sampler, uv, 12.0).rgb);
                if water && !opaque_water && water_field_on() {
                    // A see-through river or pool of the water map fades out
                    // over its last 0.3 m of depth, within 0.6 m of the
                    // field's waterline, where deep water meets steep rock,
                    // and, for a pool, over the last 0.8 m before its own mesh
                    // ends, where the mesh stops over ground just under the
                    // water, so it meets the ground and the rock with no hard
                    // edge. A river's meshes join at many heights, so its own
                    // edges are not faded.
                    let at = water_point(in.world_position.xz);
                    let body = water_body(at.body);
                    if body.info.z > 1.5 && abs(body.info.x - in.world_position.y) < 0.3 {
                        let is_pool = abs(body.info.z - 3.0) < 0.5;
                        let own_edge = select(1.0, smoothstep(0.1, 0.9, at.inside), is_pool);
                        let fade = min(min(smoothstep(0.0, 0.3, at.depth), smoothstep(0.0, 0.6, at.edge)), own_edge);
                        w_res.alpha = w_res.alpha * fade;
                        w_res.foam = w_res.foam * fade;
                    } else if abs(body.info.z - 3.0) < 0.5 && in.world_position.y < body.info.x - 0.3 {
                        // A lower pool's mesh that carries on under a higher
                        // pool lies inside the higher pool's water, so it fades
                        // out over the higher pool's first 0.8 m and its
                        // straight edge does not show through.
                        let under = 1.0 - smoothstep(0.1, 0.9, at.inside);
                        w_res.alpha = w_res.alpha * under;
                        w_res.foam = w_res.foam * under;
                    }
                }
}
            }
            colour = w_res.rgb;
            water_alpha = w_res.alpha;
            water_foam = w_res.foam;
        } else {
            let shine = water_shine(in, uv);
            colour = shine.rgb;
            water_alpha = shine.a;
        }
    }
} @else {
    let water = false;
    let opaque_water = false;
    let modern_water = false;
    let water_alpha = 1.0;
    let water_foam = 0.0;
}
    var contact_vis = 1.0;
@if(ENHANCED_LIGHTING) {
@if(SHADOWED_SURFACE) {
    if enhanced && (lights.enhanced & CONTACT_SHADOWS_BIT) != 0u && !water && !opaque_water
        && probe_list.mode == 0u
        && (params.flags & SHADOWED) != 0u && (params.flags & ON_TOP) == 0u
        && raw_has_normal && !is_room_emissive
    {
@if(SS_OPT) {
        let cs_cam_vec = eye_in_cell() - in.world_position.xyz;
        let tex_glow_keep = 1.0 - smoothstep(0.05, 0.5, max3(self_lit));
        if dot(cs_cam_vec, cs_cam_vec) < 484.0 && tex_glow_keep > 0.01 {
            var cs_dir = vec3<f32>(0.0, 1.0, 0.0);
            var cs_weight = 0.0;
            let is_room = (params.flags & ROOM) != 0u;
            var room_cs_dir = vec3<f32>(0.0, 1.0, 0.0);
            var room_cs_weight = 0.0;
            if baked_room && (params.flags & HAS_DIR_LIGHTMAP) != 0u && dir_str > 0.12 {
                room_cs_dir = dom_dir;
                room_cs_weight = clamp(dir_str * 0.85, 0.32, 0.80);
            } else if is_room {
                room_cs_weight = 0.38;
            }
            let has_baked_sun = probe_list.sun_way.w > 0.5 && (!baked_room || probe_list.sun_curve.w < 0.5);
            if has_baked_sun {
                let sun_t = select(1.0, smoothstep(0.02, 0.28, lightmap_texel.a), baked_room);
                cs_dir = safe_normalize(mix(room_cs_dir, probe_list.sun_way.xyz, sun_t), probe_list.sun_way.xyz);
                cs_weight = mix(room_cs_weight, 0.85, sun_t);
            } else if room_cs_weight > 0.0 {
                cs_dir = room_cs_dir;
                cs_weight = room_cs_weight;
            } else if (params.flags & PROBED) != 0u && !is_room {
                let rl = probe_list.room_lights[min(mesh_owner(in.instance_index), PROBE_SLOTS - 1u)];
                if rl.w > 0.0 && dot(rl.xyz, rl.xyz) > 1e-4 {
                    cs_dir = normalize(rl.xyz);
                    cs_weight = 0.65;
                } else {
                    cs_weight = 0.45;
                }
            }
            let eff_weight = cs_weight * tex_glow_keep;
            if eff_weight > 0.01 && dot(geom_normal, cs_dir) > 0.05 {
@if(HIDE_SURFACE) {
                // Its own shadow (`hide_own_shadow`) does this work on the body. This one has
                // few steps and still noise, and left a grid of dots there.
                var raw_cs = 1.0;
                if !on_body() {
                    raw_cs = screen_contact_shadow(in.world_position.xyz, geom_normal, cs_dir, in.position.xy);
                }
} @else {
                let raw_cs = screen_contact_shadow(in.world_position.xyz, geom_normal, cs_dir, in.position.xy);
}
                contact_vis = mix(1.0, raw_cs, eff_weight);
            }
        }
} @else {
        var cs_dir = vec3<f32>(0.0, 1.0, 0.0);
        var cs_weight = 0.0;
        let is_room = (params.flags & ROOM) != 0u;
        var room_cs_dir = vec3<f32>(0.0, 1.0, 0.0);
        var room_cs_weight = 0.0;
        if baked_room && (params.flags & HAS_DIR_LIGHTMAP) != 0u && dir_str > 0.12 {
            room_cs_dir = dom_dir;
            room_cs_weight = clamp(dir_str * 0.85, 0.32, 0.80);
        } else if is_room {
            room_cs_weight = 0.38;
        }
        let has_baked_sun = probe_list.sun_way.w > 0.5 && (!baked_room || probe_list.sun_curve.w < 0.5);
        if has_baked_sun {
            let sun_t = select(1.0, smoothstep(0.02, 0.28, lightmap_texel.a), baked_room);
            cs_dir = safe_normalize(mix(room_cs_dir, probe_list.sun_way.xyz, sun_t), probe_list.sun_way.xyz);
            cs_weight = mix(room_cs_weight, 0.85, sun_t);
        } else if room_cs_weight > 0.0 {
            cs_dir = room_cs_dir;
            cs_weight = room_cs_weight;
        } else {
@if(!ROOM_SURFACE) {
            if (params.flags & PROBED) != 0u && !is_room {
                let rl = probe_list.room_lights[min(mesh_owner(in.instance_index), PROBE_SLOTS - 1u)];
                if rl.w > 0.0 && dot(rl.xyz, rl.xyz) > 1e-4 {
                    cs_dir = normalize(rl.xyz);
                    cs_weight = 0.65;
                } else {
                    cs_weight = 0.45;
                }
            }
}
        }
        if cs_weight > 0.01 {
@if(HIDE_SURFACE) {
            // Its own shadow (`hide_own_shadow`) does this work on the body. This one has
            // few steps and still noise, and left a grid of dots there.
            var raw_cs = 1.0;
            if !on_body() {
                raw_cs = screen_contact_shadow(in.world_position.xyz, geom_normal, cs_dir, in.position.xy);
            }
} @else {
            let raw_cs = screen_contact_shadow(in.world_position.xyz, geom_normal, cs_dir, in.position.xy);
}
            let tex_glow_keep = 1.0 - smoothstep(0.05, 0.5, max3(self_lit));
            contact_vis = mix(1.0, raw_cs, cs_weight * tex_glow_keep);
        }
}
    }
}
@if(ENHANCED_LIGHTING) {
    // The shadows of the tall plants (`flora_shadow`): the only casters in
    // the sun's shadow map. Its light is there only while an area's flora
    // has layers that cast, on the Ultra path.
    if enhanced && plant_lights.n_directional_lights > 0u && !water && !opaque_water && raw_has_normal {
        let plant_z = (view.view_from_world * vec4<f32>(in.world_position.xyz, 1.0)).z;
        let plant_lit = fetch_directional_shadow(0u, in.world_position, geom_normal, plant_z, in.position.xy);
        // The light's illuminance holds how dark the shadow is at most
        // (`flora_shadow::DARK_SUN`, `DARK_SKY`).
        let plant_dark = clamp(plant_lights.directional_lights[0].color.r, 0.0, 1.0);
        contact_vis = contact_vis * mix(1.0, plant_lit, plant_dark * tex_glow_share(self_lit));
    }
@if(GROUND_LAYERS) {
    // The ground's relief shades its main light: the sun where it
    // reaches, else the baked light's main direction, else the sky
    // straight above, a little to the side. On a rock wall, only the soil
    // bank at its foot (`wall_foot_share`) runs the ground shader and takes
    // this shadow.
    if ground_on && pbr_on && raw_has_normal {
        var ground_light = vec3<f32>(0.25, 0.94, 0.22);
        if dir_str > 0.12 {
            ground_light = dom_dir;
        }
        if probe_list.sun_way.w > 0.5 {
            ground_light = probe_list.sun_way.xyz;
        }
@if(ROCK_WALL) {
        if wall_foot_share > 0.001 {
            contact_vis = contact_vis * mix(1.0, ground_shadow(normalize(ground_light)), wall_foot_share);
        }
@if(BARK) {
        // A trunk's plates cast soft shadows into its furrows from both the
        // baked lightmap's dominant direction (and the sun where sunlit) and
        // the overcast sky hemisphere.
        let bark_sun_vis = select(
            0.0,
            select(1.0, smoothstep(0.02, 0.28, lightmap_texel.a), (params.flags & HAS_LIGHTMAP) != 0u),
            probe_list.sun_way.w > 0.5,
        );
        let bark_dom = select(vec3<f32>(0.25, 0.94, 0.22), dom_dir, dir_str > 0.05);
        contact_vis = contact_vis * mix(
            bark_shadow(normalize(bark_dom), dir_str, normalize(probe_list.sun_way.xyz), bark_sun_vis),
            1.0,
            max(wall_foot_share, bark_foot_share),
        );
}
} @else {
@if(SAND_WIND || SAND_RELIEF) {
        if ground_windy() {
            // A grain only glints where a sun reaches it. The bake keeps the
            // share of the suns that does, 1 in the open and about 0.5 where
            // one of two suns is hidden.
            var sun_share = 1.0;
            if baked_room && probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5 {
                sun_share = smoothstep(0.05, 0.95, lightmap_texel.a) * unshadowed;
            }
            let shine = ground_sparkle(view_dir, normalize(ground_light), shade_normal);
            pbr_spec += vec3<f32>(3.6, 3.25, 2.8) * (shine * sun_share);
        }
}
        contact_vis = contact_vis * ground_shadow(normalize(ground_light));
}
    }
}
}
@if(HAS_HEIGHT_MAP) {
@if(!((RAY_QUERIES || COMPUTE_SHADOW_RAYS) && !NON_ROOM_SURFACE && RT_DIRECT_SHADING)) {
    let rt_direct_on = false;
}
    // The height map's raised parts shade the baked light from its main
    // direction: the sun where it reaches, else the directional lightmap's.
    // Under ray-traced direct light, they shade that light's own main
    // direction instead, further down.
    var parallax_vis = 1.0;
    // The height map's own occlusion: its recesses and corners see less of
    // the light around them (`parallax_occlusion`), and less of what they
    // mirror.
    var height_occ = 1.0;
    var height_spec_occ = 1.0;
@if(HAS_HEIGHT_MAP) {
    if enhanced && raw_has_normal && !water && parallax_hit.w > 0.001 {
        let occlusion = parallax_occlusion();
        height_occ = occlusion.x;
        height_spec_occ = mix(1.0, occlusion.y, maps.height_light.w);
        if parallax_can_shadow() && !rt_direct_on {
            var light_dir = dom_dir;
            var light_weight = select(0.0, clamp(dir_str * 1.2, 0.0, 1.0), dir_str > 0.12);
            // The lamps near cast the height map's shadows each from where it
            // hangs. Where they reach, they stand for the baked light's main
            // direction. What they light comes back from the walls around in
            // part (FITTED_BOUNCE), and that part is not shadowed.
            if maps.height_light.y > 0.001 {
                let lamps = parallax_lamp_share(in.world_position.xyz, geom_normal, mesh_room(in.instance_index));
                if lamps.y > 0.5 {
                    light_weight = 0.0;
                    parallax_vis = mix(FITTED_BOUNCE, 1.0, lamps.x);
                }
            }
            if probe_list.sun_way.w > 0.5 {
                let sun_t = select(1.0, smoothstep(0.02, 0.28, lightmap_texel.a), (params.flags & HAS_LIGHTMAP) != 0u);
                light_dir = safe_normalize(mix(light_dir, probe_list.sun_way.xyz, sun_t), probe_list.sun_way.xyz);
                light_weight = mix(light_weight, 1.0, sun_t);
            }
            if light_weight > 0.01 {
                parallax_vis = parallax_vis * mix(1.0, parallax_shadow(light_dir), light_weight);
            }
        }
    }
}
}
    if enhanced && !water && !opaque_water {
        // The colour so far is the games' own, worked out on stored values
        // and stopped at 1. A fight's lights are added to it as linear
        // light, and the sum may pass 1. Their sum is read as a stored
        // level of light. So on a dark surface a pool looks as it does
        // under Classic lighting, and on a lit one it adds as one more
        // light would. A fragment that no fight's light reaches keeps its
        // stored colour bit for bit.
        var extra = vec3<f32>(0.0);
@if(HAS_HEIGHT_MAP) {
        let surface_vis = contact_vis * parallax_vis * height_occ;
        let hdr_over = (baked_over + hybrid_over) * surface_vis;
        pbr_spec = pbr_spec * (contact_vis * parallax_vis * height_spec_occ);
} @else {
        let surface_vis = contact_vis;
        let hdr_over = (baked_over + hybrid_over) * contact_vis;
        pbr_spec = pbr_spec * contact_vis;
}
@if(WET_SURFACE && GROUND_LAYERS && !BARK && !OWN_SURFACE) {
        // A thin puddle or a raised boot rim can catch a sharp glint
        // even where the surrounding soil has very little relief.
        if ground_on && soil_share > 0.001 && ground.water_look.y > 0.5 {
            let wet_grain = deep_soil * ground.wander.w * clamp(weather.rain.z, 0.0, 1.0);
            let peak = max(0.0, dot(pbr_spec, LUMA) - 0.012);
            pbr_spec /= 1.0 + 34.0 * soil_share * wet_grain * peak;
            // Keep the inner slope of the dent rough until submerged.
            // The outer clumps and the water scatter light differently.
            let edge = max(ground_rim, ground_boot * (1.0 - ground_pool_out));
            let bank = smoothstep(0.025, 0.38, edge);
            let pool = smoothstep(0.03, 0.8, puddle_mask) * (1.0 - deep_soil);
            let scatter = mix(175.0 * pool, 85.0 * bank, smoothstep(0.01, 0.3, max(ground_boot, ground_rim)));
            let glare = max(0.0, dot(pbr_spec, LUMA) - mix(0.002, 0.005, bank));
            pbr_spec /= 1.0 + scatter * (1.0 - ground_stamp_out) * glare;
        }
}
        if surface_vis < 0.999 {
            let keep_glow = min(self_lit, colour);
@if(BARK) {
            // Colored multi-bounce self-shadowing: deep furrow shadows keep
            // subtle dark espresso-umber bounce instead of turning dead black.
            let cs_rgb = pow(vec3<f32>(max(surface_vis, 1e-4)), vec3<f32>(0.42, 0.455, 0.50));
            colour = keep_glow + (colour - keep_glow) * mix(vec3<f32>(1.0), cs_rgb, 0.94);
} @else {
            let cs_gamma = pow(max(surface_vis, 1e-4), 1.0 / 2.2);
            colour = keep_glow + (colour - keep_glow) * mix(1.0, cs_gamma, 0.78);
}
        }
        let combat_diffuse = select(1.0, (1.0 - pbr.metalness * 0.35) * pbr.cavity, pbr_on);
        if linear_output {
            if max3(fight_added) > 0.0 || max3(hdr_over) > 0.0 {
                extra = decode_22(base.rgb) * (combat_diffuse * decode_22(fight_added) + diffuse_scale * hdr_over);
            }
        } else if max3(fight_added) > 0.0 || max3(hybrid_over) > 0.0 {
            extra = decode(base.rgb) * (combat_diffuse * decode(fight_added) + diffuse_scale * hybrid_over);
        }
        if eye_on {
            // The camera reflection fades with the light on the face.
            let level = smoothstep(0.06, 0.72, dot(lighting, LUMA));
            surface_shine += vec3<f32>(eye.exposure * mix(0.045, 0.77, level) * eye.camera_glint);
        }
@if(HIDE_SURFACE) {
        let hide_owner = mesh_owner(in.instance_index);
        let hide_level = decode_22(lighting);
        if on_body() {
            surface_shine += hide_mirror_room(hide_owner, shade_normal, geom_normal, view_dir, hide_level, skin.a, skin.b * decode_22(room_kept).g);
            extra += decode_22(base.rgb) * hide_glow(hide_owner, geom_normal, view_dir, skin.g) * skin.b;
        } else {
            surface_shine += lid_room_shine(hide_owner, shade_normal, geom_normal, view_dir, hide_level, skin.a, skin.b);
            extra += decode_22(base.rgb) * hide_glow(hide_owner, geom_normal, view_dir, skin.g) * skin.b;
        }
}
        extra += surface_shine * surface_vis;
        if pbr_on && has_env_shine {
            let ndotv = max(dot(shade_normal, view_dir), 0.0);
            let oma = max(1.0 - ndotv, 0.0);
            let oma2 = oma * oma;
            let f_ibl = pbr.f0 + (max(vec3<f32>(1.0 - pbr.roughness), pbr.f0) - pbr.f0) * (oma2 * oma2 * oma);
            var ext_luma = 0.0;
            if baked_room {
                ext_luma = dot(decode_22(min(baked, vec3<f32>(1.0)) * (unshadowed * fitted_kept)) + baked_over, LUMA);
            } else {
                ext_luma = dot(decode_22(lighting) + hdr_over, LUMA);
            }
            let local_luma = ext_luma;
            let env_vis = clamp(local_luma * 1.15 + 0.015, 0.015, 1.15);
            let ibl_mask = select(pbr.shiny, max(pbr.shiny, pbr.metalness), (params.flags & HAS_PBR_RM) != 0u) * surface_open.z;
@if(HAS_HEIGHT_MAP) {
            extra = extra + decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65 * height_spec_occ);
} @else {
            extra = extra + decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65);
}
        }
        // A shiny surface also mirrors the light itself. The texture's
        // alpha masks that as it masks the env map.
        let lit = (params.flags & ROOM) != 0u || (params.flags & UNLIT) == 0u;
        var rt_handled = false;
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) {
@if(!NON_ROOM_SURFACE && RT_DIRECT_SHADING) {
        if lit && linear_output && rt_gi_on && (ddgi_flags & 24) != 0 {
            return vec4<f32>(sanitize_hdr(ddgi_res.rgb * ddgi_res.w), 1.0);
        }
        if rt_direct_on {
            rt_handled = true;
            let room = mesh_room(in.instance_index);
            let room_gain = fitted_room_scale(room);
            let rt_di = rt_direct_sample(in.position.xy, view_distance(in.position.z), geom_normal, raw_has_normal);
            var rt_fitted = rt_di.irrad * room_gain;
            var rt_dom = rt_di.dom_packed * room_gain;
            var rt_sun1_vis = rt_di.sun1_vis;
            var rt_sun2_vis = rt_di.sun2_vis;
@if(SKIPS_PREPASS) {
            // Only a surface that the prepass leaves out can miss its light
            // here, and takes the lights without their shadows. This must not
            // be a branch: where some pixels of a group entered it, Apple's
            // GPUs lost the light of the others. People and walls had black
            // blocks along their edges, and blended moss had holes.
            let missed = rt_di.weight < 0.05;
            let fb_res = fitted_lights(in.world_position.xyz, geom_normal, geom_normal, geom_normal, raw_has_normal, room, near, 1.0, 1.0, 0.0, true, false, true, view_dir, pbr.roughness, pbr.f0);
            rt_fitted = select(rt_fitted, fb_res.lit * room_gain, missed);
            rt_dom = select(rt_dom, vec3<f32>(0.0), missed);
            rt_sun1_vis = select(rt_sun1_vis, 1.0, missed);
            rt_sun2_vis = select(rt_sun2_vis, 1.0, missed);
}
@if(SUN_STENCIL) {
            rt_sun1_vis *= sun_stencil(in.world_position.xyz);
}
@if(SAND_RELIEF) {
            rt_sun1_vis *= sand_sun(in.world_position.xz, probe_list.sun_way.xyz, sand_base, 0u);
            rt_sun2_vis *= sand_sun(in.world_position.xz, probe_list.sun2_way.xyz, sand_base, 1u);
}
            var rt_sun_irrad = vec3<f32>(0.0);
            var through_light = vec3<f32>(0.0);
@if(BUILT_SURFACE) {
            // The suns behind a thin skin. For a face that looks away from a
            // sun, `rt_direct.wesl` traced from the skin's other side.
            if raw_has_normal && rt_di.weight >= 0.05 {
                through_light = built_through
                    * (first_sun() * (max(0.0, -dot(geom_normal, probe_list.sun_way.xyz)) * rt_sun1_vis * step(0.5, probe_list.sun_way.w))
                        + second_sun() * (max(0.0, -dot(geom_normal, probe_list.sun2_way.xyz)) * rt_sun2_vis * step(0.5, probe_list.sun2_way.w)));
            }
}
            let sun_iters = select(2u, 0u, shadows.debug == 0xffffffffu);
            for (var si = 0u; si < sun_iters; si++) {
                let s_way = select(probe_list.sun_way, probe_list.sun2_way, si == 1u);
                let s_col_raw = select(first_sun(), second_sun(), si == 1u);
                var s_vis = select(rt_sun1_vis, rt_sun2_vis, si == 1u);
                if s_way.w > 0.5 && raw_has_normal {
                    let s_face = max(0.0, dot(geom_normal, s_way.xyz));
                    if s_face > 0.0 && s_vis > 0.01 {
@if(COMPUTE_SHADOW_RAYS) {
                        if (sr.x & 0x80000000u) != 0u {
                            let c_vis = select(
                                f32((sr.x >> 24u) & 0x7fu) * (1.0 / 127.0),
                                f32((sr.w >> 24u) & 0xffu) * (1.0 / 255.0),
                                si == 1u,
                            );
                            s_vis = s_vis * c_vis;
                        }
} @else {
                        if near.caster_mask != 0u && shadows.rays != 0u {
                            let c_vis = ray_visibility(in.world_position.xyz, geom_normal, s_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), 0u, false, 1u);
                            s_vis = s_vis * c_vis;
                        }
}
                        let s_col = s_col_raw * (s_face * s_vis);
                        rt_sun_irrad = rt_sun_irrad + s_col;
                        rt_dom = rt_dom + s_way.xyz * dot(s_col, LUMA);
                    } else {
                        s_vis = 0.0;
                    }
                }
                if si == 0u {
                    rt_sun1_vis = s_vis;
                } else {
                    rt_sun2_vis = s_vis;
                }
            }
            let rt_irrad = rt_fitted + rt_sun_irrad;
            let rt_dbg = (rt_direct.header.dims_flags.z >> 2u) & 7u;
            if rt_dbg == 1u {
                return vec4<f32>(sanitize_hdr(rt_irrad), 1.0);
            }
            var rt_dir_mod = 1.0;
@if(HAS_HEIGHT_MAP) {
            var rt_vis = contact_vis;
} @else {
            let rt_vis = contact_vis;
}
            let rt_dom_len = length(rt_dom);
            if pbr_on && raw_has_normal && rt_dom_len > 0.01 {
                let d_dir = rt_dom / rt_dom_len;
                let g_ndotl = max(dot(geom_normal, d_dir), 0.15);
                let s_ndotl = max(dot(shade_normal, d_dir), 0.0);
                rt_dir_mod = clamp(s_ndotl / g_ndotl, 0.35, 1.85);
@if(HAS_HEIGHT_MAP) {
                rt_vis = rt_vis * parallax_shadow(d_dir);
}
            }
            let gi_cov = ddgi_res.w;
            let ao_full = decode_22(room_kept);
            // A bake that leaves the suns' direct light out
            // (`INDIRECT_BAKE_BIT`) is the indirect light whole. Any other
            // bake also holds the suns' direct light, which this pass draws.
            let base_indirect = decode_22(lighting) * select(0.48, 1.0, (lights.enhanced & INDIRECT_BAKE_BIT) != 0u);
            var gi_lin: vec3<f32>;
            if rt_gi_on {
                let gi_strength = ddgi.header.bounce_params.z;
                let fallback_indirect = base_indirect * gi_strength;
                let ddgi_lit = ddgi_res.rgb * ao_full;
                gi_lin = mix(fallback_indirect, ddgi_lit, gi_cov);
            } else {
                gi_lin = base_indirect;
            }
@if(SAND_RELIEF) {
            gi_lin *= mix(1.0, sand_sky(in.world_position.xz, geom_normal, sand_base), ground.sand_light.z);
}
            let base_lin = decode_22(base.rgb) * diffuse_scale;
            if rt_dbg == 2u {
                return vec4<f32>(sanitize_hdr(base_lin * (rt_irrad * rt_dir_mod * contact_vis)), 1.0);
            }
            if rt_dbg == 3u {
                return vec4<f32>(sanitize_hdr(base_lin * gi_lin), 1.0);
            }
            if rt_dbg == 4u {
                return vec4<f32>(sanitize_hdr(base_lin * decode_22(self_lit)), 1.0);
            }

            var rt_spec = vec3<f32>(0.0);
            if pbr_on && raw_has_normal {
                rt_spec = fused_fight_spec;
                if rt_dom_len > 0.01 {
                    let d_dir = rt_dom / rt_dom_len;
                    rt_spec = rt_spec + ggx_spec(shade_normal, view_dir, d_dir, pbr.roughness, pbr.f0) * (min(rt_dom_len, 4.0) * 0.45 * rt_vis);
                }
                if probe_list.sun_way.w > 0.5 && rt_sun1_vis > 0.01 {
@if(GROUND_LAYERS && (SAND_WIND || SAND_RELIEF)) {
                    if ground_on && ground.wall.x < 0.5 && ground_windy() {
                        let sun = probe_list.sun_way.xyz;
                        let glints = ground_sparkle(view_dir, sun, shade_normal);
@if(!SAND_RELIEF) {
                        let halfway = safe_normalize(view_dir + sun, shade_normal);
                        let sheen = pow(max(dot(halfway, shade_normal), 0.0), 13.0)
                            * smoothstep(0.25, 0.92, dot(shade_normal, sun));
                        rt_spec += (vec3<f32>(1.95, 1.08, 0.34) * glints * smoothstep(0.86, 0.998, rt_vis)
                            + vec3<f32>(0.15, 0.091, 0.034) * sheen) * (rt_sun1_vis * rt_vis);
} @else {
                        rt_spec += first_sun() * glints * smoothstep(0.90,0.998,rt_sun1_vis * rt_vis);
}
                    }
}
                    rt_spec = rt_spec + first_sun() * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * (rt_sun1_vis * rt_vis) * SUN_SHINE;
                }
                if probe_list.sun2_way.w > 0.5 && rt_sun2_vis > 0.01 {
@if(SAND_RELIEF) {
                    // The second sun lights the grains' facets too.
                    rt_spec += second_sun() * (ground_sparkle(view_dir, probe_list.sun2_way.xyz, shade_normal) * smoothstep(0.90,0.998,rt_sun2_vis * rt_vis));
}
                    rt_spec = rt_spec + second_sun() * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * (rt_sun2_vis * rt_vis) * SUN_SHINE;
                }
            }
            var rt_ibl = vec3<f32>(0.0);
            if pbr_on && has_env_shine {
                let ndotv = max(dot(shade_normal, view_dir), 0.0);
                let f_ibl = pbr.f0 + (max(vec3<f32>(1.0 - pbr.roughness), pbr.f0) - pbr.f0) * pow(max(1.0 - ndotv, 0.0), 5.0);
                let local_luma = dot(rt_irrad + gi_lin, LUMA);
                let env_vis = clamp(local_luma * 1.15 + 0.015, 0.015, 1.15);
                let ibl_mask = select(pbr.shiny, max(pbr.shiny, pbr.metalness), (params.flags & HAS_PBR_RM) != 0u) * surface_open.z;
@if(HAS_HEIGHT_MAP) {
                rt_ibl = decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65 * height_spec_occ);
} @else {
                rt_ibl = decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65);
}
            }
@if(HAS_HEIGHT_MAP) {
            rt_spec = rt_spec * height_spec_occ;
            var rt_lit = (rt_irrad * rt_dir_mod * rt_vis + gi_lin) * height_occ;
} @else {
            var rt_lit = rt_irrad * rt_dir_mod * rt_vis + gi_lin;
}
@if(SAND_RELIEF) {
            let sand_lit = sand_light(in.world_position.xz, in.world_normal, view_dir);
            // The same centimetre-scale undulation that displaces the
            // ray and boots. Compare its two facing slopes to the bed,
            // and account for sky obscured by neighbouring shoulders.
            let xy = in.world_position.xz;
            let d = vec2<f32>(0.245,0.0);
            let w = sand_lit_swell(xy-d);
            let e = sand_lit_swell(xy+d);
            let s = sand_lit_swell(xy+d.yx);
            let north = sand_lit_swell(xy-d.yx);
            let z = sand_lit_swell(xy);
            let bank_n = normalize(sand_base+vec3<f32>(w-e,0.0,north-s)/0.49);
            let axis = 0.63*probe_list.sun_way.xyz*rt_sun1_vis
                + 0.37*probe_list.sun2_way.xyz*rt_sun2_vis;
            let sun_change = dot(axis,bank_n-sand_base);
            let shelter = clamp((max(w,e)+max(s,north)-2.0*z)/0.245,0.0,0.24);
            let bank_light = clamp(3.35*sun_change-0.93*shelter,-0.32,0.22);
            rt_lit *= sand_lit.x*(1.0+vec3<f32>(0.74,1.04,1.32)*bank_light);
            // The walls of a print take the same deepened light as the ripples:
            // dark where they turn from the suns, bright where they face them.
            let wall = clamp(3.0*dot(axis,in.world_normal-sand_base),-0.62,0.20);
            let low_shadow = sand_print_shadow(xy,axis);
            rt_lit *= 1.0+vec3<f32>(0.80,0.98,1.12)*max(wall,-0.30)*sand_printed*(1.0-low_shadow);
            rt_lit *= 1.0-vec3<f32>(0.56,0.65,0.72)*low_shadow;
            rt_spec *= sand_lit.y;
}
            if dark_room_light() > 0.001 {
                let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
                rt_lit = apply_dark_room_lift(rt_lit, geom_normal, raw_has_normal, ao_lin);
            }
            let rt_total_light = decode_22(self_lit) + rt_lit + decode_22(fight_added);
            colour = base_lin * rt_total_light + rt_spec * pbr_specular_scale() + rt_ibl + through_light;
@if(GROUND_LAYERS && !ROCK_WALL) {
@if(SAND_RELIEF) {
            // Low, forward-scattered light from airborne fines. Each sun
            // contributes only where visible from the grain bed.
            let distance_m = distance(in.world_position.xyz,eye_in_cell());
            let across_sky = normalize(view_dir.xz + vec2<f32>(0.00001));
            let beam1 = pow(max(0.0,-dot(across_sky,normalize(probe_list.sun_way.xz+vec2<f32>(0.00001)))),20.0);
            let beam2 = pow(max(0.0,-dot(across_sky,normalize(probe_list.sun2_way.xz+vec2<f32>(0.00001)))),24.0);
            let h1 = safe_normalize(view_dir+probe_list.sun_way.xyz,sand_land.xyz);
            let h2 = safe_normalize(view_dir+probe_list.sun2_way.xyz,sand_land.xyz);
            // A crest's own slope counts little, or its lip is drawn as a white line.
            let n = normalize(mix(sand_land.xyz,in.world_normal,0.40));
            // Broad reflection from the unresolved distribution of facets.
            let lobe1 = pow(max(0.0,dot(n,h1)),15.0);
            let lobe2 = pow(max(0.0,dot(n,h2)),15.0);
            // The colours below were chosen under the midday suns, so each
            // follows its light as a share of what those suns gave.
            let day1 = first_sun() * probe_list.sun_way.w / vec3<f32>(0.520,0.404,0.249);
            let day2 = second_sun() * probe_list.sun2_way.w / vec3<f32>(0.452,0.307,0.171);
            let day = (first_sun() * max(probe_list.sun_way.y * probe_list.sun_way.w,0.0)
                + second_sun() * max(probe_list.sun2_way.y * probe_list.sun2_way.w,0.0)
                + gi_lin) / vec3<f32>(0.856,0.613,0.364);
            let beam = beam1*lobe1*rt_sun1_vis*day1 + 0.76*beam2*lobe2*rt_sun2_vis*day2;
            let skim = 1.0-smoothstep(0.16,0.74,view_dir.y);
            let haze = (1.0-exp(-0.0011*max(distance_m-50.0,0.0))) * 0.16;
            colour = mix(colour,vec3<f32>(0.94,0.65,0.38)*min(day,vec3<f32>(1.0)),haze);
            // The broad face follows the actual terrain. Wind-sheltered
            // slip faces hold a warmer, darker lag than the exposed backs.
            let flip_z = vec2<f32>(1.0,-1.0);
            let divide_axis = dune_direction(in.world_position.xz * flip_z) * flip_z;
            let lee_face = dot(sand_land.xz,divide_axis);
            let slope_cut = smoothstep(0.028,0.32,lee_face);
            // Give the wind-facing shoulder and the lee distinct exposure
            // under the actual two suns. Weight by their local visibility.
            let light_axis = 0.66*probe_list.sun_way.xyz*rt_sun1_vis
                + 0.34*probe_list.sun2_way.xyz*rt_sun2_vis;
            let sun_grade = dot(sand_land.xyz,light_axis) - light_axis.y;
            let flank = smoothstep(0.06,0.26,length(sand_land.xz));
            colour *= 1.0 + vec3<f32>(0.83,1.04,1.18)*clamp(sun_grade,-0.41,0.35)*flank;
            // The duplicated normals at a crest select opposite whole
            // faces. No added radiance at the boundary itself.
            let stoss = smoothstep(0.05,0.25,-lee_face);
            let slip = smoothstep(0.115,0.36,lee_face);
            colour *= 1.0 + stoss*vec3<f32>(0.14,0.17,0.18)
                - slip*vec3<f32>(0.51,0.63,0.71);
            // Retain gradients on the steep side even past the slip threshold.
            let fold = dot(light_axis,shade_normal - sand_land.xyz);
            colour *= 1.0 + slip*vec3<f32>(0.49,0.68,0.81)*clamp(fold,-0.21,0.26);
            // Combine narrow facet flashes and the unresolved field of glints.
            // Keep the grazing sheen strongest in the basin between dunes.
            let sunlit = beam*(0.32+1.25*skim)*(0.42+0.55*sand_summit)
                * (1.0-0.85*slope_cut)*rt_vis*sand_lit.y;
            colour += vec3<f32>(0.55,0.36,0.16)*sunlit
                * (1.0-smoothstep(42.0,85.0,distance_m));
}
            if sand_air > 0.0 {
                // The grains' own colour in the light that reaches them.
                let scatter = vec3<f32>(1.684, 1.179, 0.648)
                    * (first_sun() * rt_sun1_vis + gi_lin);
                colour = mix(colour, scatter, sand_air);
            }
}
        } else if lit && linear_output && rt_gi_on && ddgi_want_dyn {
            if max3(ddgi_res.rgb) > 1e-4 && ddgi_res.w > 1e-4 {
                extra = extra + decode_22(base.rgb) * diffuse_scale * ddgi_res.rgb * ddgi_res.w * decode_22(room_kept);
            }
        }
} @else {
        let ddgi_flags = ddgi.header.near_origin_flags.w;
        if lit && linear_output && (lights.enhanced & RT_GI_BIT) != 0u && (ddgi_flags & 1) != 0 {
            let dbg_gi = (ddgi_flags & 8) != 0;
            let dbg_dyn = (ddgi_flags & 16) != 0;
            if dbg_gi || dbg_dyn || (ddgi_flags & 33) == 33 {
                let s_gi = ddgi_sample(in.world_position.xyz, shade_normal, view_dir, !dbg_gi);
                if dbg_gi || dbg_dyn {
                    return vec4<f32>(sanitize_hdr(s_gi.rgb * s_gi.w), 1.0);
                }
                if max3(s_gi.rgb) > 1e-4 && s_gi.w > 1e-4 {
                    extra = extra + decode_22(base.rgb) * diffuse_scale * s_gi.rgb * s_gi.w * decode_22(room_kept);
                }
            }
        }
}
}
        if !rt_handled {
            if lit {
@if(TRANSPARENT_SURFACE) {
                let fight_spec = pre_fight_spec;
} @else {
                let fight_spec = fused_fight_spec;
}
                if pbr_on {
                    extra = extra + (fight_spec + pbr_spec) * pbr_specular_scale();
                } else {
                    extra = extra + fight_spec;
                }
            }
@if(GROUND_LAYERS && ROCK_WALL && BARK) {
            // A tree's wet bark mirrors the sky, though KOTOR gave it no
            // env map.
            if pbr_on && ground_on {
                let bark_light = decode_22(min(lighting, vec3<f32>(1.0)));
                let bark_fog = decode_22(params.fog_color.rgb);
                extra = extra + bark_sky_sheen(shade_normal, geom_normal, view_dir, pbr.roughness, bark_light, bark_fog)
                    + decode_22(base.rgb) * bark_moss_sheen(shade_normal, view_dir, bark_light) * 4.0;
            }
}
            if linear_output {
                colour = decode_22(colour) * diffuse_scale + extra;
            } else if max3(extra) > 0.0 || diffuse_scale < 0.999 {
                colour = encode(decode(colour) * diffuse_scale + extra);
            }
        }
    } else if linear_output && !modern_water {
        colour = decode_22(colour);
    }
@if(BUILT_SURFACE && ENHANCED_LIGHTING) {
    if pbr_on && !has_env_shine {
        let built_sky = select(vec3<f32>(0.0), decode_22(params.fog_color.rgb), (params.flags & FOG) != 0u);
        let mirrored = built_mirror(shade_normal, view_dir, pbr, decode_22(lighting), dot(decode_22(room_kept), LUMA), built_sky, built_unbaked);
        if linear_output {
            colour = colour + mirrored;
        } else {
            colour = encode(decode(colour) + mirrored);
        }
    }
}
@if(ENHANCED_LIGHTING && !HIDE_SURFACE && !BARK) {
    // A surface whose maps or material file give it a roughness mirrors the
    // light around it. KOTOR's bare textures have none and keep their look.
    var has_roughness = (params.flags & HAS_PBR_RM) != 0u;
@if(BUILT_SURFACE) {
    has_roughness = true;
}
@if(GROUND_LAYERS) {
    has_roughness = has_roughness || ground_on;
}
    if pbr_on && has_roughness && raw_has_normal && !skin_on && !eye_on && !is_room_emissive
        && (params.flags & (OPAQUE_WATER | SHORE_WATER)) == 0u
    {
        // What the surface already mirrors is left out: its env map, metal's
        // own mirror, the reflection pass, a clear coat and water.
        var left = 1.0;
        var mirror_f0 = pbr.f0;
        if has_env_shine {
            left = 1.0 - clamp(max(pbr.shiny, pbr.metalness), 0.0, 1.0);
        }
@if(BUILT_SURFACE) {
        left *= 1.0 - pbr.metalness;
        mirror_f0 = vec3<f32>(0.04);
}
        if (lights.enhanced & SSR_BIT) != 0u {
            let asked = max(pbr.shiny, pbr.metalness * 0.85);
            left *= 1.0 - smoothstep(0.07, 0.14, asked) * (1.0 - smoothstep(0.24, 0.34, pbr.roughness));
        }
@if(HAS_PAINT_COAT || WET_SURFACE) {
        left *= 1.0 - clamp(coat.x, 0.0, 1.0);
}
@if(WET_SURFACE) {
        // The rain's own code draws what wet ground and wet stone mirror.
        let wet = max(rain_map::wet_now(rain_map_params, weather.wet.x), weather.rain.z);
        left *= 1.0 - clamp(max(wet, max(wet_film.x, puddle_mask)), 0.0, 1.0);
}
        var lean = vec3<f32>(0.0);
        if (params.flags & HAS_DIR_LIGHTMAP) != 0u {
            lean = dom_dir * dir_str;
            // Without the ray-traced direct light, this share of the baked
            // light has made a highlight already.
            if baked_room && (lights.enhanced & RT_DIRECT_BIT) == 0u {
                left *= 1.0 - 0.35 * dir_str;
            }
        }
        var sides = Sides(vec3<f32>(1.0), vec3<f32>(1.0), 0.0);
        if baked_room {
            sides = room_sides(mesh_room(in.instance_index), geom_normal, lean);
            if sides.known > 0.5 {
                lean = sideways(lean, geom_normal);
            }
        }
        var seen_open = open * pbr.cavity;
@if(HAS_HEIGHT_MAP) {
        seen_open *= height_spec_occ;
}
        let open_air = select(0.0, smoothstep(0.24, 0.54, dot(params.fog_color.rgb, LUMA)), (params.flags & FOG) != 0u);
        let mirrored = surround_mirror(around, lean, sides, shade_normal, geom_normal, view_dir, pbr.roughness, mirror_f0, seen_open, open_air)
            * (left * surface_open.z * pbr_specular_scale());
        if linear_output {
            colour = colour + mirrored;
        } else {
            colour = encode(decode(colour) + mirrored);
        }
    }
}
@if(WET_SURFACE && GROUND_LAYERS && !ROCK_WALL) {
    // At the bottom of the print silt absorbs light from the bed.
    // The thin water surface above it reflects the overcast sky.
    if ground_on && linear_output && ground_pool_out > 0.0 && ground_boot > 0.0 {
        let water_share = ground_pool_out * ground_boot * (1.0 - ground_stamp_out);
        let ndv = clamp(dot(geom_normal, view_dir), 0.0, 1.0);
        let grazing = pow(1.0 - ndv, 5.0);
        let sky = max(print_sky, decode_22(params.fog_color.rgb));
        let reflected_up = reflect(-view_dir, shade_normal).y;
        let facet = smoothstep(0.90, 0.99, reflected_up);
        let glint = sky * (0.005 + 0.014 * facet + 0.025 * grazing);
        // Shallow water near the shore reflects the open sky between ripples.
        let open_sky = sky * vec3<f32>(0.62, 0.84, 1.0) * deep_soil;
        let ripple = smoothstep(0.0, 0.035, length(ring_slope));
        // The bed's colour under the water comes from the print's look.
        let muddy_bed = colour * print_look(ground_boot_look, 3u).xyz / (1.0 + 115.0 * max(0.0, dot(colour, LUMA)));
        colour = mix(colour, muddy_bed + glint + open_sky * (0.008 + 0.016 * ripple), water_share);
    }
}
@if(HAS_EMISSIVE_MAP) {
    colour = add_glow(colour, uv, linear_output, enhanced);
}
}
    var shore_foam = 0.0;
    var shore_edge_fade = 1.0;
    // The water system's strip gives its own alpha, in place of the texture's.
    var strip_alpha = false;
@if(WATER_SURFACE) {
    let shore_water = (params.flags & SHORE_WATER) != 0u && enhanced && (lights.enhanced & MODERN_WATER_BIT) != 0u;
    if shore_water && water_field_on() {
        // An area with water files draws its shore strip with the water
        // system's swash (odyssey_water_shore.wesl), over the beach's sand.
        let strip = water_shore(in, uv, dp1, dp2, duv1, duv2, lighting, base.a, linear_output);
        colour = strip.rgb;
        shore_edge_fade = strip.a;
        strip_alpha = true;
    } else if shore_water {
        let shore_active = smoothstep(0.01, 0.14, base.a);
        if shore_active > 0.001 {
            let sdf = sample_water_sdf(in.world_position.xz);
            let water_chroma = (base.b + base.g) * 0.5 - base.r;
            let sea_tex_blend = smoothstep(0.02, 0.16, water_chroma);
            let sea_col_enc = vec3<f32>(0.18, 0.41, 0.45) * clamp(dot(lighting, LUMA) * 1.15, 0.65, 1.05);
            let lit_shore = mix(sea_col_enc, lighting * base.rgb, sea_tex_blend);

            if !sdf.valid || abs(in.world_position.y - sdf.water_y) > 2.2 {
                let fallback_mask = sea_tex_blend * smoothstep(0.15, 0.65, base.a);
                if fallback_mask > 0.001 {
                    let shore_w = water_modern_core(in, uv, dp1, dp2, duv1, duv2, true, lit_shore, true, true, sdf, false, 0.0);
                    let out_f = select(encode_22(clamp(shore_w.rgb, vec3<f32>(0.0), vec3<f32>(1.0))), shore_w.rgb, linear_output);
                    colour = mix(colour, out_f, fallback_mask);
                }
            } else {
                // Feather smoothly into LUN_sea01 right at sea elevation so LUN_sand02's
                // submerged mesh boundary never shows a hard polygonal seam line.
                shore_edge_fade = smoothstep(0.01, 0.16, in.world_position.y - sdf.water_y);
                // Dry-sand early-out: above wet sand rim (`high_water_m - 0.35 = -2.35`), skip all wave/foam/caustics work.
                if sdf.shore_dist >= -2.45 {
                    let warp_m = shore_coast_warp_m(in.world_position.xz, globals.time);
                    let phase_0 = fract(warp_m * 0.135 + globals.time * 0.111);
                    let swash_up = smoothstep(0.04, 0.36, phase_0);
                    let swash_back = 1.0 - smoothstep(0.38, 0.94, phase_0);
                    let swash_prog = pow(max(swash_up * swash_back, 0.0), 0.80);
                    let high_water_m = -2.0;
                    let swash_reach_m = mix(0.65, high_water_m, swash_prog);

                    // Glossy wet sand rim left behind the receding swash wave.
                    let wet_zone = smoothstep(high_water_m - 0.35, high_water_m + 0.25, sdf.shore_dist);
                    let dry_progress = smoothstep(0.38, 0.96, phase_0);
                    let submerged_wet = smoothstep(swash_reach_m - 0.25, swash_reach_m + 0.10, sdf.shore_dist);
                    let wetness = max(wet_zone * mix(1.0, 0.30, dry_progress), submerged_wet) * shore_active;

                    let sand_lin = select(decode_22(colour), colour, linear_output);
                    let shore_amb = clamp(
                        dot(decode_22(params.world_ambient.rgb), LUMA) * 1.8 + select(0.24, 0.65, probe_list.sun_way.w > 0.5),
                        0.26,
                        1.15,
                    );
                    var wet_sand_lin = sand_lin * mix(1.0, 0.54, wetness);
                    let sand_n = normalize(mix(geom_normal, vec3<f32>(0.0, 1.0, 0.0), 0.55));
                    let ndotv_s = max(dot(sand_n, view_dir), 0.0);
                    let oma_s = 1.0 - ndotv_s;
                    let oma_s2 = oma_s * oma_s;
                    let wet_fresnel = (0.02 + 0.98 * (oma_s2 * oma_s2 * oma_s)) * wetness * 0.65;
                    let sand_mirr = reflect(-view_dir, sand_n);
                    let sky_t_s = pow(clamp(max(sand_mirr.y, 0.0), 0.0, 1.0), 0.55);
                    let wet_sky = mix(vec3<f32>(0.36, 0.52, 0.70), vec3<f32>(0.06, 0.18, 0.42), sky_t_s) * shore_amb;
                    wet_sand_lin = mix(wet_sand_lin, wet_sky, clamp(wet_fresnel, 0.0, 0.55));

                    var sand_sun_dir = normalize(vec3<f32>(-0.32, 0.52, 0.79));
                    var sand_sun_col = vec3<f32>(1.15, 1.12, 1.02) * shore_amb;
                    if probe_list.sun_way.w > 0.5 {
                        sand_sun_dir = probe_list.sun_way.xyz;
                        sand_sun_col = first_sun();
                    } else if lights.sun_pos_valid.w > 0.5 {
                        let to_l = lights.sun_pos_valid.xyz - in.world_position.xyz;
                        let ld = length(to_l);
                        if ld > 1.0 && to_l.y > 0.0 {
                            sand_sun_dir = to_l / ld;
                            sand_sun_col = lights.sun_color.rgb / 1.15;
                        }
                    }
                    let wet_glint = ggx_spec(sand_n, view_dir, sand_sun_dir, mix(0.32, 0.11, wetness), vec3<f32>(0.04));
                    wet_sand_lin = wet_sand_lin + sand_sun_col * (wet_glint * wetness * 0.85);

                    let swash_depth = max(sdf.shore_dist - swash_reach_m, 0.0);
                    let water_cover = smoothstep(swash_reach_m - 0.18, swash_reach_m + 0.24, sdf.shore_dist) * shore_active;
                    let lip_band = (1.0 - smoothstep(0.02, 0.34, swash_depth)) * smoothstep(-0.14, 0.02, sdf.shore_dist - swash_reach_m);

                    var shore_out_lin = wet_sand_lin;
                    var swash_lip_foam = 0.0;
                    if water_cover > 0.002 || lip_band > 0.002 {
                        let shore_w = water_modern_core(in, uv, dp1, dp2, duv1, duv2, true, lit_shore, true, true, sdf, true, warp_m);
                        let cam_dist_s = length(eye_in_cell() - in.world_position.xyz);
                        if water_cover > 0.002 {
                            let beach_trans = exp(-swash_depth * vec3<f32>(1.15, 0.42, 0.20));
                            let caus_vis = smoothstep(0.02, 0.18, swash_depth) * exp(-swash_depth * 0.95);
                            var lit_wet_sand = wet_sand_lin;
                            if caus_vis > 0.005 && cam_dist_s < 48.0 {
                                let caus_s = water_caustics(in.world_position.xz, globals.time);
                                lit_wet_sand = lit_wet_sand + vec3<f32>(0.72, 0.96, 1.00) * (caus_s * caus_vis * 0.18 * shore_amb);
                            }
                            let shallow_water_col = mix(
                                lit_wet_sand * beach_trans + shore_w.rgb * (vec3<f32>(1.0) - beach_trans),
                                shore_w.rgb,
                                smoothstep(0.45, 0.95, swash_depth),
                            );
                            let water_col = mix(shallow_water_col, shore_w.rgb, sea_tex_blend);
                            shore_out_lin = mix(wet_sand_lin, water_col, water_cover);
                            shore_out_lin = mix(shore_out_lin, shore_w.rgb, sea_tex_blend * smoothstep(0.0, 0.15, water_cover));
                        }
                        if lip_band > 0.002 {
                            let cf_swash = sample_cellular_foam(in.world_position.xz, sdf.shore_dir, 0.80, globals.time, cam_dist_s);
                            swash_lip_foam = lip_band * smoothstep(0.18, 0.62, cf_swash.x * 0.68 + cf_swash.z * 0.45) * (0.55 + 0.45 * swash_up) * shore_active;
                            shore_out_lin = mix(shore_out_lin, shore_w.foam_col, swash_lip_foam);
                        }
                        shore_foam = max(shore_w.foam * water_cover, swash_lip_foam);
                    }
                    shore_edge_fade = shore_edge_fade * mix(1.0, max(water_cover, swash_lip_foam), sea_tex_blend);
                    colour = select(encode_22(clamp(shore_out_lin, vec3<f32>(0.0), vec3<f32>(1.0))), shore_out_lin, linear_output);
                } else {
                    // Pure-water shore overlays (e.g. Telos `TEL_sand02`) fade out inland over dry sand,
                    // while Lehon's `LUN_sand02` sand pixels (`sea_tex_blend == 0`) remain untouched.
                    shore_edge_fade = shore_edge_fade * (1.0 - sea_tex_blend);
                }
            }
        }
    }
}
@if(!ROOM_SURFACE) {
    // `KJK_PROBES=only`: the probe light alone, no lamps and no texture.
    if probe_only.w > 0.0 {
        return probe_only;
    }
}
    // `KJK_MODEL_LIGHT`: one part of the light alone, with no texture. A
    // room's surface and any mesh that is not a probed model show their
    // whole light.
@if(LIGHT_TERMS) {
    let term = probe_list.mode;
    if term >= TERM_WHOLE && ((params.flags & UNLIT) == 0u || (params.flags & ROOM) != 0u) {
        let whole = encode(decode(lighting) + decode(fight_added) + baked_over + hybrid_over);
        var shown = whole;
@if(!ROOM_SURFACE) {
        let model = (params.flags & PROBED) != 0u && (params.flags & ROOM) == 0u;
        if model && term != TERM_WHOLE {
            shown = select(shown, term_above + term_sides, term == TERM_PROBES);
            shown = select(shown, term_above, term == TERM_ABOVE);
            shown = select(shown, term_sides, term == TERM_SIDES);
            shown = select(shown, term_lamps, term == TERM_LAMPS);
            shown = select(shown, select(fight_added, term_fitted, has_term_fitted), term == TERM_FITTED);
            shown = select(shown, term_glow, term == TERM_GLOW);
            shown = select(shown, term_floor, term == TERM_FLOOR);
            shown = select(shown, vec3<f32>(1.0, 0.0, 1.0), term == TERM_MASK);
        }
}
        return vec4<f32>(shown, 1.0);
    }
}
    // An env-mapped texture's alpha is the shine's mask, not coverage: a
    // see-through mesh takes only its own alpha (reone's OIT model does the
    // same), so Dantooine's crystals (alpha 0.9, DXT5 masks) stay solid.
    var coverage = select(
        select(base.a, tint.a, (params.flags & ENVMAP) != 0u) * water_alpha,
        water_alpha,
        modern_water,
    );
@if(FALL_SHEET) {
    // A fall's layer (`odyssey_water_fall.wesl`).
    if enhanced {
        let sheet = fall_sheet(in, base, colour, linear_output, view_dir, geom_normal);
        if sheet.a >= 0.0 {
            colour = sheet.rgb;
            coverage = sheet.a;
        }
    }
}
    // An opaque liquid that takes the sea's screen-space reflections.
    var liquid_calm = false;
@if(LIQUID_SURFACE) {
    // A procedural coloured or murky liquid (`odyssey_water_liquid.wesl`).
    if enhanced {
        let liq = water_liquid(in, uv, dp1, dp2, duv1, duv2, base, lighting, linear_output);
        if liq.a >= 0.0 {
            colour = liq.rgb;
            coverage = liq.a;
@if(!TRANSPARENT_SURFACE) {
            liquid_calm = liquid_mirror.w > 0.5;
@if(DETAIL_NORMAL) {
            // The reflections read its normal at 35 % of its tilt, as they
            // read the sea's.
            if liquid_calm {
                detail_normal = normalize(mix(vec3<f32>(0.0, 1.0, 0.0), liquid_mirror.xyz, 0.35));
            }
}
}
        }
    }
}
@if(LIQUID_SOLID) {
    // A frozen crust or corroded solid resting on a liquid (`odyssey_water_liquid.wesl`).
    if enhanced {
        let sol = water_liquid_solid(in, uv, base, lighting, linear_output);
        if sol.a >= 0.0 {
            colour = sol.rgb;
            coverage = sol.a;
        }
    }
}
@if(WATER_WET) {
    // Bounce underglow cast by a glowing liquid onto surrounding banks, walls,
    // rocks, and pillars (`odyssey_water_wet.wesl`).
    if enhanced {
        let liq_glow = water_liquid_glow(in.world_position.xyz, geom_normal, base.rgb);
        if max3(liq_glow) > 0.0005 {
            if linear_output {
                colour = colour + liq_glow;
            } else {
                colour = encode_22(decode_22(colour) + liq_glow);
            }
        }
    }
}
@if(WOUND_CAP) {
    if max3(wound_emissive) > 0.0 {
        if linear_output {
            colour = colour + wound_emissive;
        } else if enhanced {
            colour = encode_22(decode_22(colour) + wound_emissive);
        } else {
            let mapped = wound_emissive / (wound_emissive + vec3<f32>(1.8));
            colour = min(colour + encode_22(mapped), vec3<f32>(1.0));
        }
    }
}
@if(MATERIAL_WEATHER) {
    // A room that is the area's sky shows the sky its bake lit the area
    // with: the texture's brightness against its mean, times the sky's
    // light the way the camera looks. As the bake has it, that light is
    // `h + (1 - h) z` over its mean on a level surface, `h + (1 - h) 2/3`,
    // with z the height of the way over the horizon and h `sky_light.w`.
    if weather.sky_light.w > 0.0 && linear_output {
        let toward = safe_normalize(in.world_position.xyz - eye_in_cell(), vec3<f32>(0.0, 1.0, 0.0));
        let h = weather.sky_light.w;
        let shine = (h + (1.0 - h) * clamp(toward.y, 0.0, 1.0)) / (h + (1.0 - h) * 2.0 / 3.0);
        let mean = dot(decode_22(textureSampleLevel(base_texture, base_sampler, uv, 16.0).rgb), LUMA);
        let pattern = dot(decode_22(base.rgb), LUMA) / max(mean, 1e-3);
        colour = weather.sky_light.rgb * (shine * pattern);
        // A look file's `sky_mist` (`weather.light.w`): near the horizon the
        // camera sees the sky through kilometres of rain's mist, so the
        // sky gives way to the fog's colour, whole at the horizon and
        // falling off as e^(-6 z) up toward the zenith.
        let mist = clamp(weather.light.w, 0.0, 1.0) * exp(-6.0 * clamp(toward.y, 0.0, 1.0));
        if mist > 0.0 {
            colour = mix(colour, decode_22(fog_colour_now()), mist);
        }
    }
}
    let finished = finish_surface(
        in,
        colour,
        select(select(coverage, 1.0, (params.flags & OPAQUE_ALPHA) != 0u) * shore_edge_fade, shore_edge_fade, strip_alpha),
        tint,
        linear_output,
        enhanced,
        water,
    );
    colour = finished.rgb;
    var alpha = finished.a;
@if(ALPHA_TO_COVERAGE) {
    if (params.flags & PUNCH_THROUGH) != 0u {
        alpha = a2c_sharpened;
    }
}
@if(ENHANCED_LIGHTING) {
@if(!TRANSPARENT_SURFACE) {
    if linear_output && (lights.enhanced & SSR_BIT) != 0u && !water
        && (params.flags & OPAQUE_SURFACE) != 0u && (params.flags & ON_TOP) == 0u
    {
        if opaque_water {
            alpha = select(17.0, 1.0, water_foam > 0.48 || shore_foam > 0.48);
        } else if liquid_calm {
            alpha = 17.0;
        } else if pbr_on && !is_room_emissive {
            var ssr_refl = 0.0;
            // How much of the sky above the baked light says this texel sees
            // (`sky_bin`), for the reflections' specular occlusion.
            var sky_known = baked_room && is_linear_lm;
            var sky_seen = lightmap_texel.a;
@if(MATERIAL_WEATHER) {
            if rain_map_params.info.z > 0.5 {
                sky_known = true;
                sky_seen = rain_exposure(in.world_position.xyz);
            }
}
            let sky = 256.0 * f32(sky_bin(in.position.xy, sky_known, sky_seen));
@if(WET_SURFACE) {
            var ssr_rough = pbr.roughness;
            // The least roughness bin and the most strength bin a reflection
            // asks for. A puddle keeps out of bin 0 and bin 15, which the
            // sea's reflections use.
            var r_min = 0.0;
            var s_max = 15.0;
            // What a puddle asks the reflections for, while it is what this
            // pixel reflects through.
            var puddle_refl = 0.0;
            if puddle_deck > 0.1 {
                r_min = 1.0;
                s_max = 14.0;
                // A floor where puddles form reflects through its puddles
                // and their Fresnel term alone, so the reflections follow
                // the puddles' curves and never a tile's square edge.
                if puddle_mask > 0.15 {
                    let pd_ndotv = max(dot(geom_normal, view_dir), 0.0);
                    // Above water's true 0.02, so a puddle seen from above
                    // still mirrors the lights.
                    let pd_fresnel = 0.20 + 0.80 * pow(1.0 - pd_ndotv, 3.4);
                    // Rain roughens the water, which scatters part of what
                    // it mirrors.
                    let unrest = 1.0 - 0.3 * min(select(0.0, rain_map::drops_now(rain_map_params, weather.rain.xy), weather.rain.y > 0.5), 1.0);
                    // Under `wet_sheen` (`weather.light.y`), the area's
                    // reflection file applies water's Fresnel term
                    // (`water_fresnel`), and the strength is the share of
                    // the surface the water covers. The rise toward
                    // grazing is then not counted twice.
                    let pd_rise = select(pd_fresnel, 1.0, weather.light.y > 0.0);
                    ssr_refl = clamp(puddle_mask * pd_rise * 0.86 * unrest, 0.0, 0.84);
                    // See the bed through the shallows from above. At
                    // grazing angles keep the full reflected canopy.
                    ssr_refl *= 1.0 - 0.35 * deep_soil * smoothstep(0.18, 0.72, pd_ndotv);
                    puddle_refl = ssr_refl;
                }
                // The film between the puddles gives a dimmer, blurred
                // reflection, strongest at a grazing view.
                if wet_film.x > 0.0 {
                    let film_ndotv = max(dot(geom_normal, view_dir), 0.0);
                    let film_rise = select(0.16 + 0.45 * pow(1.0 - film_ndotv, 3.0), WET_FILM_COVER, weather.light.y > 0.0);
                    let film_refl = wet_film.x * film_rise;
                    if film_refl > ssr_refl {
                        ssr_refl = film_refl;
                        ssr_rough = WET_DECK_SSR_ROUGH;
                    }
                }
                // A look file's `wet_sheen` (`weather.light.y`): the water
                // in a print's bottom mirrors as a puddle does, and where
                // the film thins far away and in the hollows, the wet ground
                // still gives a broad, blurred sheen at a grazing view, with
                // no highlights, so it never breaks into glints.
                let sheen = weather.light.y;
                if sheen > 0.0 {
                    var print_pool = 0.0;
@if(GROUND_LAYERS) {
                    print_pool = select(0.0, ground_pool_out, ground_on);
}
                    let pool_refl = clamp(print_pool * 0.86 * sheen, 0.0, 0.84);
                    // One film, with no seam where it thins: sharp where it
                    // is whole, blurring toward the sheen's roughness as it
                    // thins far away and in the hollows. On the steep walls of
                    // ruts and the lips of hollows its mirror would run across
                    // the floor in streaks and pixel teeth, so it fades out
                    // there, from a slope of about 28 degrees to 45.
                    let thin = select(0.0, clamp(1.0 - wet_film.x / max(wet_sheen_share, 1e-4), 0.0, 1.0), wet_sheen_share > 0.0);
                    let level = smoothstep(0.70, 0.88, shade_normal.y);
                    let film_all = wet_sheen_share * WET_FILM_COVER * mix(1.0, sheen, thin) * level
                        * (1.0 - 0.62 * deep_soil * smoothstep(0.18, 0.72, dot(geom_normal, view_dir)));
                    if puddle_refl < ssr_refl {
                        ssr_refl = puddle_refl;
                        ssr_rough = pbr.roughness;
                    }
                    if pool_refl > ssr_refl {
                        ssr_refl = pool_refl;
                        ssr_rough = 0.03;
                        // A print's water is a puddle to the reflections.
                        puddle_refl = pool_refl;
                    }
                    if film_all > ssr_refl {
                        ssr_refl = film_all;
                        ssr_rough = mix(WET_DECK_SSR_ROUGH, WET_SHEEN_ROUGH, thin);
                    }
                }
            } else {
                ssr_refl = plain_reflection(pbr);
            }
@if(HIDE_SURFACE) {
            // Hide's skin map is no roughness and metal map, and it mirrors
            // its room by itself.
            ssr_refl = 0.0;
}
            // A coat mirrors what is around it, however rough the paint under
            // it is. Its reflection grows with its share, with no edge where
            // a soft paint mask crosses a threshold. On rain's film, the
            // paint's own coat counts.
            let paint_coat = select(coat.x, wet_film.z, wet_film.x > 0.0);
            ssr_refl = max(ssr_refl, paint_coat * COAT_SSR);
            ssr_rough = mix(ssr_rough, min(ssr_rough, coat.y), smoothstep(0.05, 0.4, paint_coat));
            if paint_coat <= 0.4 && wet_film.x > 0.0 && puddle_deck <= 0.1 {
                // A rough surface reflects only through its film, however
                // metal its `_rm` map says it is.
                var film_refl = wet_film.x * WET_SSR;
@if(GROUND_LAYERS && ROCK_WALL && BARK) {
                if ground_on {
                    film_refl = max(film_refl, bark_ssr_strength());
                }
}
                if ssr_rough >= 0.34 {
                    ssr_refl = film_refl;
                } else {
                    ssr_refl = max(ssr_refl, film_refl);
                }
@if(GROUND_LAYERS && ROCK_WALL && BARK) {
                ssr_rough = min(ssr_rough, wet_film.y);
} @else {
                ssr_rough = min(ssr_rough, wet_film.y + 0.06);
}
            }
@if(GROUND_LAYERS && !BARK && !OWN_SURFACE) {
            if ground_on && soil_share > 0.001 && ground.water_look.y > 0.5 && weather.light.y > 0.0 {
                // The raised clumps break up the film of rainwater.
                let cover = soil_share * clamp(weather.rain.z, 0.0, 1.0) * (1.0 - ground_stamp_out) * (1.0 - ground_rim)
                    * smoothstep(0.70, 0.88, shade_normal.y);
                ssr_refl = max(ssr_refl, 0.62 * cover);
                ssr_rough = mix(ssr_rough, min(ssr_rough, 0.15), cover);
            }
}
@if(GROUND_LAYERS && !ROCK_WALL) {
            // Both the rain film and the pool see the sky. Limit their
            // combined reflection where the boot stirred up fine soil.
            // At a grazing angle the surface reflects more of the sky.
            if ground_on && (ground_boot > 0.0 || ground_rim > 0.0) {
                // Even a shallow lug is under the same water as the
                // middle of the sole. A faint press mask must not bring
                // the full rain reflection back along one end.
                let boot = smoothstep(0.01, 0.24, max(ground_boot, ground_rim)) * (1.0 - ground_stamp_out);
                let grazing = pow(1.0 - clamp(dot(geom_normal, view_dir), 0.0, 1.0), 3.0);
                let film = smoothstep(0.30, 0.93, ground_pool_out) * ground_boot;
                // Water in deep soil reflects the same patch of sky as
                // the pool beside it. Keep the rough lip out of the mirror.
                let mirror = mix(0.03, 0.10 + 0.34 * max(deep_soil, grazing), film) * print_look(ground_boot_look, 3u).w;
                ssr_refl = mix(ssr_refl, min(ssr_refl, mirror), boot);
                let muddy = mix(0.48, 0.125, film);
                ssr_rough = mix(ssr_rough, max(ssr_rough, muddy), boot);
            }
}
@if(GROUND_LAYERS && !BARK && !OWN_SURFACE) {
            // Break the sky reflection where runoff leaves porous soil.
            ssr_refl *= 1.0 - 0.88 * soil_drain;
            ssr_rough = mix(ssr_rough, max(ssr_rough, 0.36), soil_drain);
}
            if ssr_rough < 0.34 && ssr_refl > 0.14 {
                var r_bin = u32(clamp(round((ssr_rough / 0.52) * 15.0), r_min, 15.0));
                // A puddle is tagged with its bin plus `PUDDLE_TAG`, which
                // no other surface reaches, so the rain's rings in the
                // reflections (`ssr.wesl`) and the splashes
                // (`rain_splashes.wesl`) find puddles alone. Only an area
                // with a rain map (`info.z`) tags them: without one, the
                // reflections are drawn without `RAIN_RINGS` and would read
                // a tagged puddle as a rough surface.
                if puddle_refl > 0.0 && ssr_refl == puddle_refl && r_bin <= 5u
                    && rain_map_params.info.z > 0.5 {
                    r_bin += PUDDLE_TAG;
                }
                let s_bin = u32(clamp(round(ssr_refl * 15.0), 1.0, s_max));
                alpha = 2.0 + f32(r_bin * 16u + s_bin) + sky;
            } else {
                alpha = 1.0;
            }
} @else {
            if (params.flags & HAS_PBR_RM) != 0u || pbr.shiny > 0.22 || pbr.metalness > 0.25 {
                ssr_refl = clamp(max(pbr.shiny, pbr.metalness * 0.85), 0.0, 1.0);
            } else if pbr.roughness < 0.34 {
                ssr_refl = clamp((0.34 - pbr.roughness) * 1.45, 0.0, 0.36);
            }
@if(HIDE_SURFACE) {
            // Hide's skin map is no roughness and metal map, and it mirrors
            // its room by itself.
            ssr_refl = 0.0;
}
@if(HAS_PAINT_COAT) {
            var ssr_rough = pbr.roughness;
            // A coat mirrors what is around it, however rough the paint under
            // it is. Its reflection grows with its share, with no edge where
            // a soft paint mask crosses a threshold.
            ssr_refl = max(ssr_refl, coat.x * COAT_SSR);
            ssr_rough = mix(ssr_rough, min(ssr_rough, coat.y), smoothstep(0.05, 0.4, coat.x));
} @else {
            let ssr_rough = pbr.roughness;
}
            if ssr_rough < 0.34 && ssr_refl > 0.14 {
                let r_bin = u32(clamp(round((ssr_rough / 0.52) * 15.0), 0.0, 15.0));
                let s_bin = u32(clamp(round(ssr_refl * 15.0), 1.0, 15.0));
                alpha = 2.0 + f32(r_bin * 16u + s_bin) + sky;
            } else {
                alpha = 1.0;
            }
}
        }
    }
}
    if linear_output {
        colour = sanitize_hdr(colour);
    }
}
    return vec4<f32>(colour, alpha);
}
}
}

@if(LEGACY_BLEND) {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
@if(DOORWAY) {
    let value = shade(through_doorway(in), is_front);
} @else {
    let value = shade(in, is_front);
}
@if(LEGACY_MODULATE) {
    return vec4<f32>(value.rgb * 2.0, 1.0);
} @else {
    return value;
}
}
} @else {
@if(DETAIL_NORMAL) {
struct FragmentOut {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec2<f32>,
}

// `detail_normal` folded onto an octahedron around the up axis, or
// `UNWRITTEN` (`detail_normals.rs`) without one.
fn encode_detail_normal() -> vec2<f32> {
    let n = way_in_world(detail_normal);
    let sum = abs(n.x) + abs(n.y) + abs(n.z);
    // A normal that is zero or not a number is not written.
    if !(sum >= 1e-4 && sum < 1e10) {
        return vec2<f32>(4.0);
    }
    let p = n.xz / sum;
    if n.y >= 0.0 {
        return p;
    }
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    return (vec2<f32>(1.0) - abs(p.yx)) * side;
}

@if(!SAND_RELIEF) {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool, @if(MOVING_BUILT) moved: MovedPlace) -> FragmentOut {
@if(MOVING_BUILT) {
    built_place = moved;
}
@if(DOORWAY) {
    let seen = through_doorway(in);
} @else {
    let seen = in;
}
    let value = with_ground_map(seen, shade(seen, is_front));
    return FragmentOut(value, encode_detail_normal());
}
}
}
@if(SAND_RELIEF) {
// The alpha that the prepass writes beside the sand's normal. Every other
// surface writes 1.
const SAND_MARK: f32 = 1.0 / 3.0;
// The same for sand in a deep print, far under the floor's mesh.
const SAND_DEEP: f32 = 2.0 / 3.0;
// Set where the depth prepass found something else in front of this sand.
var<private> sand_hidden: bool;

@if(DEPTH_PREPASS && !MULTISAMPLED) {
// The point on the sand that the depth prepass found at this pixel, for the
// face's point in `in`. `sand_hidden` is set where the depth there belongs to
// something nearer: a boot, a rock or another dune.
fn sand_kept_point(in: VertexOutput, bed: vec3<f32>, risen: vec3<f32>, depth: f32) -> vec3<f32> {
    sand_eye_floor = in.world_position.y;
    let face = in.world_position.xyz;
    let steep = max(dot(bed, view.world_position - face) / max(0.2, bed.y), 0.001);
    let past = (face.xz - view.world_position.xz) * min(DEEP_MOST_M / steep, 0.5);
    deep_gather(face.xz + past, face.xz - 0.5 * past, 0.6);
    if distance(view.world_position.xz, face.xz) >= ground.sand_reach.w && !near_deep {
        sand_hidden = depth > in.position.z * 1.0002;
        return face;
    }
    // Both points lie on one line from the eye, and a depth is one over the
    // distance. This holds at any size the scene is drawn at.
    let along = in.position.z / depth;
    let toward = view.world_position - face;
    let found = view.world_position - toward * along;
    let far = length(toward);
    let near = far * (1.0 - along);
    let most = 0.17 * far / max(dot(bed, toward) / max(0.2, bed.y) - dot(risen.yz, toward.xz), 0.001);
    // A boot's print lies up to a third of that under the face, and a
    // creature's up to three times as far.
    if near < -select(0.5, 3.2, near_deep) * most - 0.05 || near > 1.5 * most + 0.05 {
        sand_hidden = true;
        return face;
    }
    sand_gather(found.xz, found.xz);
    let flip = vec2<f32>(1.0, -1.0);
    let floor_y = face.y - dot(found.xz - face.xz, bed.xz) / max(bed.y, 0.2)
        + sand_risen(found.xz * flip).x - risen.x;
    let off = abs(found.y - floor_y - sand_lit(found.xz));
@if(NORMAL_PREPASS && !MULTISAMPLED) {
    let mark = textureLoad(normal_prepass_texture, vec2<i32>(in.position.xy), 0i).a;
    // The pixel is known to be sand, so this only tells one dune from
    // another. The faces of a crest are flat where the swell bends.
    sand_hidden = min(abs(mark - SAND_MARK), abs(mark - SAND_DEEP)) > 0.1 || off > 0.05 + 0.1 * abs(near);
} @else {
    // Without the mark, a flat view or a bend in the swell may put the point
    // farther off than this, so the face's own trace then decides.
    if off > 0.006 + 0.0008 * far {
        let own = sand_found(face, bed);
        sand_hidden = depth > sand_depth(own) * 1.0002;
        return own;
    }
    sand_hidden = false;
}
    return select(found, face, sand_hidden);
}
}

// The sand is drawn where the trace through the face meets it
// (`sand_relief.wesl`), at that point's depth, as the prepass wrote it.
fn sand_seen(in: VertexOutput) -> VertexOutput {
    // The prepass has to find the same point, so this takes the same tilt.
    let risen = sand_risen(in.world_position.xz*vec2<f32>(1.0,-1.0));
    let slope = risen.yz;
@if(SAND_SMOOTH_TILT) {
    let bed = sand_floor(sand_bed(in.world_position.xyz), in.world_normal, slope);
} @else {
    let bed = sand_raised(sand_bed(in.world_position.xyz), -slope);
}
    sand_base = bed;
    let terrain = safe_normalize(in.world_normal,bed);
    let land = select(bed,terrain,terrain.y>0.1);
    sand_land = vec4<f32>(land,in.world_position.y-risen.x);
    var point: vec3<f32>;
    var depth: f32;
@if(DEPTH_PREPASS && !MULTISAMPLED) {
    if FIND_ONCE {
        depth = textureLoad(depth_prepass_texture, vec2<i32>(in.position.xy), 0i);
        point = sand_kept_point(in, bed, risen, depth);
        if sand_hidden {
            discard;
        }
        // A quad with a visible pixel goes on, so that its slopes over the
        // screen stay right. One difference reaches only a pixel's two
        // neighbours, and the second one the pixel across. A plain `fwidth`
        // leaves one pixel of the four out on D3D12.
        var shown: f32 = select(1.0, 0.0, sand_hidden);
        shown += fwidthFine(shown);
        shown += fwidthFine(shown);
        sand_hidden = shown == 0.0;
        if sand_hidden {
            return in;
        }
    } else {
        point = sand_found(in.world_position.xyz, bed);
        depth = sand_depth(point);
    }
} @else {
    point = sand_found(in.world_position.xyz, bed);
    depth = sand_depth(point);
}
    quartz_at = point.xz*vec2<f32>(1.0,-1.0);
    quartz_normal = sand_normal(point.xz,bed);
    quartz_dx = dpdx(quartz_at);
    quartz_dy = dpdy(quartz_at);
    var hit = in;
    hit.world_position = vec4<f32>(point, 1.0);
    // Integrate the quartz footprint at the unjittered pixel centre.
    // The geometry and all other lighting retain the TAA sample.
    let stable = view.unjittered_clip_from_world * vec4<f32>(point.xyz,1.0);
    let sample_clip = view.clip_from_world * vec4<f32>(point.xyz,1.0);
    let shift = (sample_clip.xy/sample_clip.w-stable.xy/stable.w)*view.viewport.zw*vec2<f32>(0.5,-0.5);
    quartz_at += quartz_dx*shift.x + quartz_dy*shift.y;
    hit.world_normal = quartz_normal;
    // Keep the crystal tilt and the footprint on the same centre sample.
    quartz_normal = sand_normal(quartz_at*vec2<f32>(1.0,-1.0),bed);
    quartz_dx = dpdx(quartz_at);
    quartz_dy = dpdy(quartz_at);
    hit.position.z = depth;
    return hit;
}
@if(DETAIL_NORMAL) {
struct SandOut {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec2<f32>,
    @builtin(frag_depth) depth: f32,
}
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> SandOut {
@if(DOORWAY) {
    let seen = through_doorway(in);
} @else {
    let seen = in;
}
    let hit = sand_seen(seen);
    if sand_hidden {
        return SandOut(vec4<f32>(0.0), vec2<f32>(0.0), 0.0);
    }
    return SandOut(with_ground_map(hit, shade(hit, is_front)), encode_detail_normal(), hit.position.z);
}
} @else {
struct SandOut {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> SandOut {
@if(DOORWAY) {
    let seen = through_doorway(in);
} @else {
    let seen = in;
}
    let hit = sand_seen(seen);
    if sand_hidden {
        return SandOut(vec4<f32>(0.0), 0.0);
    }
    return SandOut(with_ground_map(hit, shade(hit, is_front)), hit.position.z);
}
}
} @else {
@if(!DETAIL_NORMAL) {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool, @if(MOVING_BUILT) moved: MovedPlace) -> @location(0) vec4<f32> {
@if(MOVING_BUILT) {
    built_place = moved;
}
@if(DOORWAY) {
    let seen = through_doorway(in);
} @else {
    let seen = in;
}
    return with_ground_map(seen, shade(seen, is_front));
}
}
}
}
