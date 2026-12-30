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
import kjk::lighting::{flash, fog};
import kjk::tone::{decode, encode, decode_22, encode_22};
@if(AO_DEBUG_NORMALS) import bevy_pbr::render::mesh_view_bindings::normal_prepass_texture;
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(MATERIAL_WEATHER) import kjk::rain_map;
@if(MATERIAL_WEATHER) import kjk::rain_ripples;
import kjk::odyssey_bindings::{
    ADD_FADE, ANIMATED_SLOTS, BAKED_GAIN, BAKED_GAIN_PROBES, BAKED_UNLIT_LIGHT, CHAR_DEBUG_MASK,
    CHAR_DEBUG_SHIFT, CHAR_SELF_SHADOW_BIT, COMBAT_WRAP, CONTACT_SHADOWS_BIT, DARK_UNLIT,
    DISCARD_ZERO_ALPHA, ENHANCED_BIT, ENVMAP, EVEN_LIGHT, FIGHT_GAIN, FIGHT_GAIN_ENHANCED, FOG,
    GLOW_BY_ROOM, HAS_BUMPMAP, HAS_DIR_LIGHTMAP, HAS_LIGHTMAP, HAS_NORMAL_MAP, HAS_PBR_RM,
    LAMP_TEXELS, LIGHT_COMBAT, LIGHT_DYNAMIC_TYPE_ALL, LINEAR_LIGHTMAP, LINEAR_MAIN_BIT, LUMA,
    MODERN_WATER_BIT, ON_TOP, OPAQUE_ALPHA, OPAQUE_SURFACE, OPAQUE_TEXTURE, OPAQUE_WATER, PBR_BIT,
    PROBED, PROBE_FLOOR, PROBE_SLOTS, PUNCH_THROUGH, PUNCH_THROUGH_CUT, RECOLOUR, ROOM, ROOM_GLOW,
    ROOM_LIGHTMAP, RT_DIRECT_BIT, RT_GI_BIT, SHADOWED, SHORE_WATER, SOFT_PARTICLES_BIT,
    SPHERE_ENVMAP, SSR_BIT, STATIC, STUDIO_IBL_BIT, TERM_ABOVE, TERM_FITTED, TERM_FLOOR,
    TERM_GLOW, TERM_LAMPS, TERM_MASK, TERM_PROBES, TERM_SIDES, TERM_WHOLE, UNLIT, VERTEX_ALPHA,
    VERTEX_LIGHT, VERTEX_LIGHT_ALONE, VIS_ROOMS, WATER, animated, base_sampler, base_texture,
    bump_normal_texture, dir_lightmap_texture, envmap_sampler, envmap_texture, lightmap_sampler,
    lightmap_texture, lights, params, pbr_rm_texture, probe_list, shadows, sphere_sampler,
    sphere_texture, water_spectrum_sampler
};
@if(SHADOW_DEBUG) import kjk::odyssey_bindings::{tile_atlas, tile_sampler};
@if(MATERIAL_MAPS) import kjk::odyssey_bindings::{maps, skin_detail_texture};
@if(MATERIAL_WEATHER) import kjk::odyssey_bindings::{rain_map_params, weather};
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) import kjk::odyssey_bindings::{ddgi, rt_direct};
@if(COMPUTE_SHADOW_RAYS) import kjk::odyssey_bindings::{shadow_rays_out};
import kjk::odyssey_helpers::{
    lamp_strength, max3, safe_normalize, sanitize_hdr, stored_normal, view_distance
};
@if(!PARTICLE_SURFACE && WET_SURFACE) import kjk::odyssey_weather::{
    PUDDLE_TAG, WET_DECK_SSR_ROUGH, WET_SSR, plain_reflection, puddle_at, wet_surface
};
@if(MATERIAL_WEATHER) import kjk::odyssey_weather::{fog_colour_now, fog_range_now, rain_exposure};
import kjk::odyssey_material_maps::{PbrProps, compute_shading_normal, derive_pbr, tangent_rejected};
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
    probe_light, probe_light_above
};
import kjk::odyssey_ambient::{
    LIGHTMAP_OCCLUDED, ambient_open, apply_dark_room_lift, dark_room_light, room_light_kept
};
@if(!NON_ROOM_SURFACE && !COMPUTE_SHADOW_RAYS) import kjk::odyssey_room_shadow::{room_shadow};
import kjk::odyssey_fight_lights::{
    add_fight_light, combat_lights_fused, fight_highlights, fight_highlights_pbr
};
import kjk::odyssey_fitted_lights::{FITTED_BOUNCE};
@if(FITTED_LIGHTS || RT_DIRECT_SHADING) import kjk::odyssey_fitted_lights::{
    character_lamp_limit, fitted_lights, fitted_room_scale, fitted_visibility
};
import kjk::odyssey_brdf::{ggx_spec, pbr_specular_scale};
@if(HAS_PBR_RM_TEX) import kjk::odyssey_brdf::{metal_matt_share, metal_mirror, metal_probe_turn, metal_way};
@if(HAS_PAINT_COAT || WET_SURFACE) import kjk::odyssey_brdf::{COAT_SSR, coat};
@if(HAS_PAINT_COAT) import kjk::odyssey_skin::{
    MICRO_SCALE, SKIN_BROAD, skin_apply_micro, skin_blood, skin_calm, skin_wrinkle_slope, skin_wrinkled, skin_wrinkles_high, skin_curv, skin_diffuse_n, skin_diffuse_weight, skin_geom_n,
    SKIN_FILM_F0, rough_edge_mirror, skin_film, skin_film_n, skin_dry, skin_fine_open, skin_from_teeth, skin_grazing_sheen, skin_lamp, skin_macro_n, skin_mask, skin_micro_place, skin_micro_twice,
    skin_mirror_open, MOUTH_WARM, skin_lamps, skin_mouth_light, skin_oil, skin_open, skin_params, skin_reached, skin_shaded, skin_shadow_from, skin_stored, skin_thin, skin_through_walls,
    skin_warm_probe_fill
};
@if(HAS_PAINT_COAT && !EYE_SURFACE && !WET_LINE) import kjk::odyssey_eye::{FILM_EDGE, film_around};
@if(EYE_SURFACE) import kjk::odyssey_eye::{
    EYE_F0, FILM_EDGE, film_around, eye_iris, eye_look, eye_mirror_open, eye_set, eye_shade, kind_diffuse_weight
};
@if(WET_LINE) import kjk::odyssey_eye::{WET_F0, FILM_EDGE, film_around, wet_normal, wet_set, wet_water};
@if(HAIR_SURFACE) import kjk::odyssey_hair::{
    hair_ambient_mirror, hair_direct, hair_look, hair_shaded, hair_sky, hair_sky_way, kind_diffuse_weight
};
@if(HAIR_SURFACE) import kjk::odyssey_hair_cut::{hair_alpha, hair_kept, hair_samples};
@if(FINE_SURFACE) import kjk::odyssey_fine::{cloth, cloth_around, fine_painted, fine_surface};
@if(HAS_HEIGHT_MAP) import kjk::odyssey_parallax::{
    parallax_can_shadow, parallax_hit, parallax_lamp_share, parallax_occlusion, parallax_shadow,
    parallax_uv, parallax_wall, parallax_wall_colour, parallax_wall_level
};
import kjk::odyssey_contact_shadow::{screen_contact_shadow};
import kjk::odyssey_water::{water_shine};
@if(WATER_SURFACE) import kjk::odyssey_water::{
    sample_cellular_foam, sample_water_sdf, shore_coast_warp_m, water_caustics, water_modern,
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

@if(WET_SURFACE) {
// Rain's film of water between the puddles (`wet_surface`): x its share,
// y its roughness, z the paint's own coat under it. Zero where it is dry.
var<private> wet_film: vec3<f32>;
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
    colour = colour * in.color.rgb;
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
        let fog_dist = length(in.world_position.xyz - view.world_position);
        let fog_range = fog_range_now();
        let fog_amount = 1.0 - clamp((fog_range.y - fog_dist) / max(fog_range.y - fog_range.x, 1e-4), 0.0, 1.0);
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
        let fog_dist = length(in.world_position.xyz - view.world_position);
        let fog_amount = 1.0 - clamp((params.fog_range.y - fog_dist) / max(params.fog_range.y - params.fog_range.x, 1e-4), 0.0, 1.0);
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
const PLAIN_UNLIT_MASK: u32 = UNLIT | ROOM | ENVMAP | HAS_LIGHTMAP | WATER | OPAQUE_WATER
    | SHORE_WATER | SHADOWED | HAS_PBR_RM | OPAQUE_SURFACE;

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
    if (params.flags & VERTEX_LIGHT) != 0u {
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
        let fog_dist = length(in.world_position.xyz - view.world_position);
        let fog_range = fog_range_now();
        var fog_amount = 1.0 - clamp((fog_range.y - fog_dist) / max(fog_range.y - fog_range.x, 1e-4), 0.0, 1.0);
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
        let fog_dist = length(in.world_position.xyz - view.world_position);
        let fog_amount = 1.0 - clamp((params.fog_range.y - fog_dist) / max(params.fog_range.y - params.fog_range.x, 1e-4), 0.0, 1.0);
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
    // hides nothing behind it. Hair is cut before it is lit (`hair_kept`).
@if(ALPHA_TEST) {
@if(!ALPHA_TO_COVERAGE && !HAIR_SURFACE) {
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
    // and bloom spreads what is above white (`rolloff.rs`).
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

fn shade(in: VertexOutput, is_front: bool) -> vec4<f32> {
@if(OVERDRAW_PRE_DISCARD) {
    return overdraw_colour();
}
@if(RAY_QUERIES) {
    ray_pixel = floor(in.position.xy);
}
    tangent_rejected = 0u;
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
@if(HAS_HEIGHT_MAP) {
    if parallax_wall > 0.001 {
        texel = vec4<f32>(parallax_wall_colour(texel.rgb, uv), texel.a);
    }
}
    // A texture without alpha (DXT1 kept in blocks): its transparent texel
    // is opaque black, as the games drew DXT1.
    if (params.flags & OPAQUE_TEXTURE) != 0u {
        texel.a = 1.0;
    }
@if(EYE_SURFACE) {
    // The iris lies behind the cornea, so its colour is read where the view
    // ray meets it (`odyssey_eye.wesl`).
@if(VERTEX_TANGENTS) {
    let eye_axis_in = in.world_tangent;
} @else {
    let eye_axis_in = vec4<f32>(0.0);
}
    let eye_n = safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let eye_seen = eye_look(
        eye_n,
        safe_normalize(view.world_position - in.world_position.xyz, eye_n),
        uv,
        eye_axis_in,
        texel.rgb,
        dpdx(uv),
        dpdy(uv),
    );
    texel = vec4<f32>(eye_seen.colour, 1.0);
}
@if(WET_LINE) {
    // The film has no colour of its own. Its texture says how much water is
    // here, how it leans, and how dark the lid's shadow is.
    let wet_texel = texel;
    texel = vec4<f32>(vec3<f32>(0.0), texel.a * maps.kind_a.z);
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
@if(HAIR_SURFACE) {
    let hair_a = hair_alpha(a2c_alpha, params.glow.w, vec2<f32>(textureDimensions(base_texture)), dpdx(uv), dpdy(uv));
    let a2c_sharpened = hair_samples(hair_a, fwidth(hair_a));
} @else {
    let a2c_sharpened = clamp(
        (a2c_alpha - PUNCH_THROUGH_CUT) / max(fwidth(a2c_alpha), 1e-4) + 0.5,
        0.0,
        1.0,
    );
}
} @else {
@if(HAIR_SURFACE) {
    let hair_stays = hair_kept(hair_alpha(base.a, params.glow.w, vec2<f32>(textureDimensions(base_texture)), dpdx(uv), dpdy(uv)));
}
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
    let studio_ibl = enhanced && (lights.enhanced & STUDIO_IBL_BIT) != 0u;
    let char_debug = select(0u, (lights.enhanced >> CHAR_DEBUG_SHIFT) & CHAR_DEBUG_MASK, enhanced);
} @else {
    let enhanced = false;
    let linear_output = false;
    let pbr_on = false;
    let studio_ibl = false;
    let char_debug = 0u;
}
@if(HAS_PAINT_COAT) {
    // Under Classic lighting its tone is all that the maps give the skin.
    if !pbr_on && maps.tone.x > 0.0 && (params.flags & HAS_PBR_RM) != 0u {
        let skin_a = textureSampleBias(pbr_rm_texture, base_sampler, uv, view.mip_bias).a;
        base = vec4<f32>(base.rgb * mix(vec3<f32>(1.0), maps.tone.xyz, smoothstep(0.04, 0.28, 1.0 - skin_a)), base.a);
    }
}
    // Neutral 18%-linear (`0.46`-sRGB) clay albedo override for look-dev:
    // preserves alpha cutout and keeps all normals, micro-pores, roughness,
    // cavity, dual-lobe specular, IBL, and self-shadows active.
    if char_debug == 8u && (params.flags & (ROOM | UNLIT | ON_TOP | WATER | OPAQUE_WATER)) == 0u {
        base = vec4<f32>(0.46, 0.46, 0.46, base.a);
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
            bump_texel = stored_normal(textureSampleBias(bump_normal_texture, base_sampler, uv, view.mip_bias));
@if(HAS_HEIGHT_MAP) {
            // A wall's normals are the rim's stretched like its colour.
            bump_texel = mix(bump_texel, vec4<f32>(0.5, 0.5, 1.0, 1.0), parallax_wall);
}
        }
@if(HAS_PBR_RM_TEX && !HAIR_SURFACE) {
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
@if(HAIR_SURFACE) {
    // Hair reads its `_rm` map under Classic lighting too. The map says where
    // the roots are and tells the strands apart.
    var hair_rm = vec4<f32>(0.5, 0.5, 1.0, 1.0);
    if (params.flags & HAS_PBR_RM) != 0u {
        hair_rm = textureSampleBias(pbr_rm_texture, base_sampler, uv, view.mip_bias);
    }
}
@if(ENHANCED_LIGHTING || WATER_SURFACE) {
    var dp1 = vec3<f32>(0.0);
    var dp2 = vec3<f32>(0.0);
    var duv1 = vec2<f32>(0.0);
    var duv2 = vec2<f32>(0.0);
    var need_surface_derivs = (params.flags & (HAS_BUMPMAP | HAS_NORMAL_MAP | WATER | OPAQUE_WATER | SHORE_WATER)) != 0u;
@if(HAS_PAINT_COAT) {
    need_surface_derivs = need_surface_derivs || maps.skin.y > 0.0;
}
@if(FINE_SURFACE) {
    need_surface_derivs = true;
}
    if need_surface_derivs {
        dp1 = dpdx(in.world_position.xyz);
        dp2 = dpdy(in.world_position.xyz);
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
@if(WET_LINE) {
        // The film shows its highlights where it casts no shadow at all.
        early_a = max(early_a, wet_texel.r);
}
        if early_a <= 0.001 {
            discard;
        }
    }
}
}
@if(ALPHA_TEST) {
@if(HAIR_SURFACE && !ALPHA_TO_COVERAGE) {
    if !hair_stays {
        discard;
    }
}
@if(!ALPHA_TO_COVERAGE && !HAIR_SURFACE) {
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
    }
}
}
    let lightmap = lightmap_texel.rgb;
    let raw_has_normal = dot(in.world_normal, in.world_normal) > 1e-8;
    let geom_normal = select(vec3<f32>(0.0, 1.0, 0.0), normalize(in.world_normal), raw_has_normal);
    var shade_normal = geom_normal;
    var bump_eff = bump_texel;
    var rm_eff = rm_texel;
@if(ENHANCED_LIGHTING) {
@if(HAS_PAINT_COAT) {
    if pbr_on
        && (params.flags & HAS_PBR_RM) != 0u
        && (maps.glow.z > 0.0 || maps.glow.w > 0.0)
        && maps.paint.w > 0.5
        && rm_texel.a < 0.95
    {
        let mask_d = rm_texel.g;
        let mask_f = bump_texel.a;
        let k_d = max(maps.paint.y, 0.0);
        let k_f = max(maps.paint.z, 0.0);
        let n_scale = mix(1.0, k_d, mask_d) * mix(1.0, k_f, mask_f);
        let tn_xy = (bump_texel.xy * 2.0 - vec2<f32>(1.0)) * n_scale;
        let tn_z = max(bump_texel.z * 2.0 - 1.0, 0.05);
        let tn_n = safe_normalize(vec3<f32>(tn_xy, tn_z), vec3<f32>(0.0, 0.0, 1.0));
        bump_eff = vec4<f32>(tn_n * 0.5 + vec3<f32>(0.5), bump_texel.a);
        let c_scale = mix(1.0, clamp(k_d, 0.0, 1.0), mask_d)
            * mix(1.0, clamp(k_f, 0.0, 1.0), mask_f);
        rm_eff = vec4<f32>(rm_texel.r, 0.0, mix(1.0, rm_texel.b, c_scale), rm_texel.a);
    }
}
@if(HAS_PAINT_COAT) {
    // The green of a skin with `skin_thin` is how thin the body is, and with
    // `skin_film` how wet it is. It is not metal.
    if maps.tone.w > 0.0 || (maps.kind_a.y > 0.0 && maps.glow.z > 0.0) {
        rm_eff.g = rm_eff.g * smoothstep(0.72, 0.96, rm_texel.a);
    }
}
    if pbr_on && raw_has_normal && (params.flags & (HAS_BUMPMAP | HAS_NORMAL_MAP)) != 0u {
        shade_normal = compute_shading_normal(geom_normal, uv, bump_eff, dp1, dp2, duv1, duv2);
    }
    let view_dir = safe_normalize(view.world_position - in.world_position.xyz, vec3<f32>(0.0, 0.0, 1.0));
} @else {
@if(EYE_SURFACE || WET_LINE || HAIR_SURFACE) {
    let view_dir = safe_normalize(view.world_position - in.world_position.xyz, vec3<f32>(0.0, 0.0, 1.0));
} @else {
    let view_dir = vec3<f32>(0.0, 0.0, 1.0);
}
}
    var pbr = PbrProps(0.82, 0.0, vec3<f32>(0.04), 1.0, 0.0);
@if(WET_SURFACE) {
    // How much of a floor a puddle covers here, and whether the floor lies
    // where puddles may form (`wet_surface`).
    var puddle_mask = 0.0;
    var puddle_deck = 0.0;
}
@if(ENHANCED_LIGHTING) {
    if pbr_on {
        pbr = derive_pbr(base.rgb, texel.a, rm_eff);
@if(WOUND_CAP) {
        // Charcoal slag is physically matte (roughness ~0.92, dielectric F0) so dark
        // carbon voids and exterior carbonized halos suppress armor specular cleanly.
        pbr = PbrProps(0.92, 0.0, vec3<f32>(0.03), 1.0, 0.0);
}
@if(HAS_PAINT_COAT) {
        // Where the `_rm` map's alpha is under 1 the surface is painted (or
        // living skin when `maps.glow.z/w > 0`): the paint under the coat turns
        // rougher, and a clear coat / dual-lobe sebum specular lobe lies over it.
        // All screen-space derivatives and micro-texture sampling happen in
        // uniform control flow so naga's strict uniformity analysis always passes.
        let normal_px = length(fwidth(shade_normal));
        let geom_n_fw = length(fwidth(geom_normal));
        let pos_fw = max(length(fwidth(in.world_position.xyz)), 1e-4);
        // How strongly the surface curves, as a share of the skin's reach.
        // Light spreads about 2 mm in skin. On a nostril or a lip that is a
        // large part of the curve. On a cheek or a jaw it is a small part, so
        // the shaded side there is not red. The share changes slowly, so that
        // no triangle shows.
        let raw_curv = mix(0.28, 1.10, smoothstep(6.0, 110.0, geom_n_fw / pos_fw));
        var skin_micro_sample = vec4<f32>(0.5, 0.5, 1.0, 0.0);
        if (maps.glow.z > 0.0 || maps.glow.w > 0.0) && maps.skin.y > 0.0 {
            let m_scale = maps.skin.x;
            skin_micro_sample = textureSampleGrad(
                skin_detail_texture,
                water_spectrum_sampler,
                uv * m_scale,
                duv1 * m_scale,
                duv2 * m_scale,
            );
            // Close up, a second sample hides that the first one repeats. From
            // further away neither shows, so it is not read.
            let m_px = max(length(duv1), length(duv2)) * m_scale;
            let m_share = 1.0 - smoothstep(0.02, 0.06, m_px);
            if m_share > 0.0 {
                let m_far = textureSampleGrad(
                    skin_detail_texture,
                    water_spectrum_sampler,
                    skin_micro_place(uv * m_scale),
                    duv1 * (m_scale * MICRO_SCALE),
                    duv2 * (m_scale * MICRO_SCALE),
                );
                skin_micro_sample = skin_micro_twice(skin_micro_sample, m_far, m_share);
            }
        }
@if(FINE_SURFACE) {
        // The alpha names the material here, and paint has the coat.
        let coat_share = fine_painted(rm_texel.a, pbr.metalness);
} @else {
        let coat_share = 1.0 - rm_texel.a;
}
        skin_mask = 0.0;
        skin_params = vec2<f32>(0.0);
        skin_curv = raw_curv;
        skin_diffuse_n = shade_normal;
        skin_macro_n = shade_normal;
        skin_geom_n = geom_normal;
        skin_thin = 0.0;
        skin_open = 1.0;
        skin_lamps = vec3<f32>(0.0);
        var mouth_light = 1.0;
        skin_oil = vec2<f32>(0.28, 0.0);
        skin_film = vec3<f32>(0.0);
        skin_film_n = shade_normal;
        if (params.flags & HAS_PBR_RM) != 0u && coat_share > 0.004 {
            if maps.paint.x > 0.0 {
                pbr.roughness = min(pbr.roughness + maps.paint.z * coat_share, 1.0);
                // A bumpy patch smaller than a pixel widens the coat's mirror.
                let coat_rough = min(sqrt(maps.paint.y * maps.paint.y + 0.5 * normal_px * normal_px), 0.6);
                coat = vec3<f32>(maps.paint.x * coat_share, coat_rough, maps.paint.w);
            }
            if maps.glow.z > 0.0 || maps.glow.w > 0.0 {
                let s_mask = smoothstep(0.04, 0.28, coat_share);
                skin_mask = s_mask;
                skin_params = vec2<f32>(maps.glow.z, maps.glow.w) * s_mask;
                pbr.f0 = mix(pbr.f0, vec3<f32>(0.028), s_mask);
                var folds = vec4<f32>(0.0);
                if maps.kind_a.x + maps.kind_a.w + maps.kind_b.x > 0.0 {
                    // A moving face wrinkles the skin (`face_rig::wrinkles`).
                    let deep = skin_wrinkled(mesh_owner(in.instance_index), uv.x);
                    let blood = skin_blood(deep, uv, duv1, duv2) * s_mask;
                    base = vec4<f32>(base.rgb * mix(vec3<f32>(1.0), vec3<f32>(1.0, 0.77, 0.80), min(blood.x, 1.0)), base.a);
                    pbr.roughness = pbr.roughness * (1.0 - 0.14 * blood.y);
                    let high = skin_wrinkles_high(deep, uv);
                    if max(max(high.x, high.y), max(high.z, high.w)) > 4e-6 {
                        folds = skin_wrinkle_slope(high, geom_normal, uv, dp1, dp2, duv1, duv2) * s_mask;
                        shade_normal = safe_normalize(shade_normal - folds.xyz, geom_normal);
                        // A furrow keeps some light out. Its slopes make the rest
                        // of its shade. A darker colour here looks like paint.
                        pbr.cavity = pbr.cavity * (1.0 - 0.1 * folds.w);
                        base = vec4<f32>(base.rgb * mix(vec3<f32>(1.0), vec3<f32>(0.99, 0.96, 0.95), folds.w), base.a);
                    }
                }
                skin_macro_n = shade_normal;
                // Red light spreads the furthest in skin. It blurs the pores, and it
                // still shows a furrow or a fold that is wider than about 1 mm.
                // Without that, only green and blue show the furrow, and it
                // looks like brown paint.
                var broad_normal = geom_normal;
                if raw_has_normal && (params.flags & HAS_NORMAL_MAP) != 0u {
                    let skin_size = f32(max(textureDimensions(bump_normal_texture, 0).x, 1u));
                    let skin_level = log2(max(max(length(duv1), length(duv2)) * skin_size, skin_size / SKIN_BROAD));
                    let broad_texel = stored_normal(textureSampleLevel(bump_normal_texture, base_sampler, uv, skin_level));
                    broad_normal = compute_shading_normal(geom_normal, uv, broad_texel, dp1, dp2, duv1, duv2);
                }
                skin_diffuse_n = safe_normalize(mix(mix(geom_normal, broad_normal, 0.7), shade_normal, 0.35) - 0.45 * folds.xyz, geom_normal);
                skin_oil = vec2<f32>(maps.skin.z, clamp(0.15 * maps.skin.w * s_mask, 0.0, 0.5));
                skin_film = vec3<f32>(maps.kind_a.y * rm_texel.g * s_mask, maps.kind_a.z, 0.03 + normal_px);
                skin_film_n = safe_normalize(mix(geom_normal, shade_normal, 0.6), geom_normal);
                if skin_film.x > 0.0 {
                    // Little light gets in between lips that are nearly closed.
                    mouth_light = mix(1.0, skin_mouth_light(mesh_owner(in.instance_index)), min(skin_film.x, 1.0));
                    base = vec4<f32>(base.rgb * pow(mouth_light, 0.8) * mix(MOUTH_WARM, vec3<f32>(1.0), mouth_light), base.a);
                }
                if raw_has_normal && maps.skin.y > 0.0 {
                    let micro_res = skin_apply_micro(
                        geom_normal,
                        skin_macro_n,
                        dp1,
                        dp2,
                        duv1,
                        duv2,
                        skin_micro_sample,
                        maps.skin.y * s_mask,
                        pbr.roughness,
                        pbr.cavity,
                    );
                    shade_normal = micro_res.normal;
                    pbr.roughness = micro_res.roughness;
                    pbr.cavity = micro_res.cavity;
                    let micro_ao = mix(1.0, skin_micro_sample.b, clamp(maps.skin.y * s_mask * 0.25, 0.0, 0.22));
                    base = vec4<f32>(base.rgb * micro_ao, base.a);
                }
                base = vec4<f32>(base.rgb * mix(vec3<f32>(1.0), maps.tone.xyz, s_mask), base.a);
                skin_thin = maps.tone.w * rm_texel.g * s_mask;
                skin_open = mouth_light * mix(1.0, skin_mirror_open(max(dot(shade_normal, view_dir), 0.0), skin_fine_open(pbr.cavity), pbr.roughness), s_mask);
            }
        }
}
@if(FINE_SURFACE) {
        if raw_has_normal {
            let fine = fine_surface(rm_texel.a, uv, geom_normal, shade_normal, dp1, dp2, duv1, duv2, pbr.roughness, base.rgb);
            shade_normal = fine.normal;
            pbr.roughness = fine.roughness;
            pbr.cavity = pbr.cavity * fine.open;
            base = vec4<f32>(base.rgb * fine.light, base.a);
        }
}
@if(WET_SURFACE) {
        var cached_rain_exp = -1.0;
        let cam_d_rain = length(view.world_position - in.world_position.xyz);
        if weather.area.x > 0.001 && (params.flags & ROOM) != 0u && geom_normal.y > 0.85 {
            // A look file can keep puddles near the walkable floor's
            // height (`look_file::AreaLook::puddle_band`), so none forms
            // down in a pit of low-ground fog.
            let band = weather.sky.w;
            let deck_band = select(1.0, 1.0 - smoothstep(0.45 * band, band, abs(in.world_position.y - weather.area.w)), band > 0.0);
            puddle_deck = deck_band;
            if deck_band > 0.001 {
                let exp_rain = rain_exposure(in.world_position.xyz);
                cached_rain_exp = exp_rain;
                if exp_rain > 0.001 {
                    // The cavity and the bright raised ribs break the
                    // puddles' edges, so the water does not lie over them.
                    let surf_luma = dot(base.rgb, LUMA);
                    let relief = clamp(pbr.cavity * 0.60 + smoothstep(0.28, 0.72, surf_luma) * 0.40, 0.0, 1.0);
                    let pd = puddle_at(in.world_position.xz, relief, rain_map::puddles_now(rain_map_params, weather.area.x)) * deck_band * exp_rain;
                    // Rain fills the joints, slots and pits (low cavity)
                    // first, even between the pools.
                    let groove = (1.0 - smoothstep(0.38, 0.55, pbr.cavity)) * deck_band;
                    puddle_mask = max(pd.x, groove * mix(0.7, 1.0, pd.y)) * exp_rain;
                    let damp = pd.y;
                    // Water darkens what lies under it a little. Its look
                    // comes from what it reflects.
                    let wet_darken = mix(1.0, 0.66, puddle_mask) * mix(1.0, 0.88, damp * (1.0 - puddle_mask));
                    base = vec4<f32>(base.rgb * wet_darken, base.a);
                    // A pool is flat but for 12% of the texture's bumps and
                    // the rings of the drops landing in it.
                    var pool_n = normalize(mix(shade_normal, geom_normal, puddle_mask * 0.88));
                    let ripple_fade = (1.0 - smoothstep(9.0, 22.0, cam_d_rain)) * puddle_mask * smoothstep(0.15, 0.55, puddle_mask);
                    if ripple_fade > 0.005 {
                        let drops = rain_map::drops_now(rain_map_params, weather.rain.xy);
                        let rip = rain_ripples::rings_lod(in.world_position.xz, globals.time, drops, cam_d_rain) * ripple_fade;
                        pool_n = normalize(pool_n + vec3<f32>(rip.x, 0.0, rip.y));
                    }
                    shade_normal = pool_n;
                    // The floor between the puddles can stay rough enough
                    // that its tiles never ask for reflections
                    // (`look_file::AreaLook::dry_floor_roughness`), and a
                    // puddle is smooth (0.045) but never as smooth as water.
                    let dry_rough = max(pbr.roughness * mix(1.0, 0.76, damp), weather.area.y);
                    pbr.roughness = mix(dry_rough, 0.045, puddle_mask);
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
        // Rain wets everything under it. The puddles keep their own look.
        if weather.wet.x > 0.0 && (params.flags & LAMP_TEXELS) == 0u {
            let normal_px = length(fwidth(shade_normal));
            let wet_base = rain_map::wet_now(rain_map_params, weather.wet.x);
            if wet_base >= 0.002 && puddle_mask < 0.999 {
                var exp_rain = cached_rain_exp;
                if exp_rain < 0.0 {
                    exp_rain = rain_exposure(in.world_position.xyz);
                }
                let wet = wet_base * exp_rain;
                if wet >= 0.002 {
                    var paint_share = 0.0;
@if(HAS_PAINT_COAT) {
                    paint_share = select(0.0, coat.x / maps.paint.x, maps.paint.x > 0.0);
}
                    let ws = wet_surface(in.world_position.xyz, base.rgb, geom_normal, shade_normal, pbr, paint_share, cam_d_rain, normal_px, wet);
                    let dry = 1.0 - puddle_mask;
                    base = vec4<f32>(base.rgb * mix(vec3<f32>(1.0), ws.colour, dry), base.a);
                    pbr.roughness = mix(ws.roughness, pbr.roughness, puddle_mask);
                    shade_normal = normalize(mix(ws.normal, shade_normal, puddle_mask));
                    let film = ws.film * dry;
                    wet_film = vec3<f32>(film, ws.film_rough, coat.x);
                    // Paint already has its clear coat: the water on it
                    // keeps that coat rather than adding a second mirror.
                    if film > coat.x {
                        let painted = coat.x > 0.0;
                        coat = vec3<f32>(
                            film,
                            select(ws.film_rough, min(coat.y, ws.film_rough), painted),
                            select(weather.wet.z, max(coat.z, weather.wet.z), painted),
                        );
                    }
                }
            }
        }
}
    }
}
@if(EYE_SURFACE) {
    // The cornea and the tears on it are smooth. The normal map's bumps
    // outside the iris are the white's, and inside it the iris's own.
    var eye_rm = vec4<f32>(0.42, 0.0, 1.0, 1.0);
    var iris_relief = vec4<f32>(0.5, 0.5, 1.0, 1.0);
    if pbr_on {
        if (params.flags & HAS_PBR_RM) != 0u {
            eye_rm = rm_texel;
        }
        if (params.flags & HAS_NORMAL_MAP) != 0u {
            iris_relief = textureSampleGrad(bump_normal_texture, base_sampler, eye_seen.iris_uv, eye_seen.dx, eye_seen.dy);
        }
    }
    let eye_rough = eye_set(geom_normal, shade_normal, eye_rm.r, iris_relief.xy, length(fwidth(geom_normal)));
    shade_normal = geom_normal;
    pbr = PbrProps(eye_rough, 0.0, vec3<f32>(EYE_F0), mix(eye_rm.b, 1.0, eye_iris), 0.0);
    if char_debug != 8u {
        base = vec4<f32>(eye_shade(base.rgb), base.a);
    }
}
@if(WET_LINE) {
@if(VERTEX_TANGENTS) {
    let wet_across = in.world_tangent.xyz;
} @else {
    let wet_across = vec3<f32>(0.0);
}
    shade_normal = wet_normal(geom_normal, wet_across, wet_texel.g);
    wet_set(wet_texel.r, length(fwidth(shade_normal)));
    pbr = PbrProps(maps.kind_a.x, 0.0, vec3<f32>(WET_F0), 1.0, 0.0);
}
@if(HAIR_SURFACE) {
@if(VERTEX_TANGENTS) {
    let hair_along_in = in.world_tangent;
} @else {
    let hair_along_in = vec4<f32>(0.0, -1.0, 0.0, 1.0);
}
    shade_normal = geom_normal;
    hair_direct(geom_normal, hair_along_in, bump_texel.xy);
    let hair_colour = hair_look(texel.rgb, hair_rm);
    if char_debug != 8u {
        base = vec4<f32>(hair_colour * shade.rgb, base.a);
    }
    pbr = PbrProps(clamp(hair_rm.r * 2.0 * maps.kind_c.y, 0.1, 1.0), 0.0, vec3<f32>(0.046), 1.0, 0.0);
}
    // Whether the lamps' highlights are worked out. An eye and a wet line are
    // nothing without theirs, so they have them under Classic lighting too.
@if(EYE_SURFACE || WET_LINE) {
    let mirror_on = true;
} @else {
    let mirror_on = pbr_on;
}
@if(DETAIL_NORMAL) {
    detail_normal = select(vec3<f32>(0.0), shade_normal, raw_has_normal);
}
    var pbr_spec = vec3<f32>(0.0);
@if(HAS_DIR_LIGHTMAP_TEX) {
    var dir_mod = 1.0;
    var dom_dir = geom_normal;
    var dir_str = 0.0;
@if(ENHANCED_LIGHTING) {
    if pbr_on && (params.flags & HAS_DIR_LIGHTMAP) != 0u && raw_has_normal {
        let diff_dir = dir_lm_texel.rgb - vec3<f32>(0.5);
        dir_str = dir_lm_texel.a;
        if dir_str > 0.01 && dot(diff_dir, diff_dir) > 1e-4 {
            dom_dir = normalize(dir_lm_texel.rgb * 2.0 - vec3<f32>(1.0));
            let ndotl_geom = max(dot(geom_normal, dom_dir), 0.15);
            let ndotl_shade = max(dot(shade_normal, dom_dir), 0.0);
            dir_mod = mix(1.0, clamp(ndotl_shade / ndotl_geom, 0.35, 1.85), dir_str * 0.85);
        }
    }
}
} @else {
    let dir_mod = 1.0;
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
        if enhanced && (params.flags & (OPAQUE_WATER | WATER | SHORE_WATER | ON_TOP)) == 0u {
            lin = apply_dark_room_lift(lin, geom_normal, raw_has_normal, ao_lin);
        }
        baked_linear_hdr = max(lin - vec3<f32>(1.0), vec3<f32>(0.0));
        baked = encode_22(min(lin, vec3<f32>(1.0)));
    } else {
        var lm_rgb = lightmap;
@if(ENHANCED_LIGHTING) {
@if(HAS_DIR_LIGHTMAP_TEX) {
        if pbr_on && dir_mod != 1.0 {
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
    // A lightmapped surface starts from its baked light plus its own glow;
    // anything else from full light. An unlit surface keeps this as it is.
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
    var ordinary_over = vec3<f32>(0.0);
    var skin_direct_lit = vec3<f32>(0.0);
    // How much of a room's baked light the characters' and placeables'
    // shadows leave at this surface.
    var unshadowed = 1.0;
    var fitted_kept = 1.0;
    var key_shadow_sum = 0.0;
    var key_shadow_weight = 0.0;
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
    var term_glow = vec3<f32>(0.0);
    var term_above = vec3<f32>(0.0);
    var term_sides = vec3<f32>(0.0);
    var term_lamps = vec3<f32>(0.0);
    var term_floor = vec3<f32>(0.0);
    var term_fitted = vec3<f32>(0.0);
    var has_term_fitted = false;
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
@if(HAS_PAINT_COAT) {
            if skin_params.x > 0.001 && (lights.enhanced & STUDIO_IBL_BIT) == 0u {
                indirect_raw = skin_warm_probe_fill(indirect_raw, skin_params.x);
            }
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
@if(HAS_PAINT_COAT) {
                    if skin_params.x > 0.001 && (lights.enhanced & STUDIO_IBL_BIT) == 0u {
                        area_ambient = skin_warm_probe_fill(area_ambient, skin_params.x);
                    }
}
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
        let origin = get_world_from_local(in.instance_index)[3].xyz;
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
        let lamp_spec_scale = select(dimmed, 1.0, !trial || (baked_trial && (params.flags & PROBED) != 0u && !from_probes));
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
                let lamp_scalar = lamp_strength(reach * light.color_multiplier.w * falloff, room);
                let strength = lamp_scalar * light.color_multiplier.rgb;
                if light.kind.x != 0u {
                    ambient_sum = ambient_sum + strength * ambient_colour;
                } else {
                    var kept = 1.0;
@if(EYE_SURFACE || HAIR_SURFACE) {
                    // Light reaches past the edge of the lit side.
                    let kind_weight = kind_diffuse_weight(direction);
                    var trace_shadow = facing > 0.0 || kind_weight.r > 0.0;
} @else {
                    var trace_shadow = facing > 0.0;
}
                    var shadow_from = position;
@if(HAS_PAINT_COAT) {
                    if !trace_shadow && skin_params.x > 0.001 && !even && has_normal && skin_reached(direction) {
                        trace_shadow = true;
                        shadow_from = skin_shadow_from(position, direction);
                    }
}
@if(!TRANSPARENT_SURFACE) {
                    if trace_shadow {
@if(COMPUTE_SHADOW_RAYS) {
                        kept = shadow_rays_char_vis(sr, i);
} @else {
                        kept = light_visibility(i, light, shadow_from, surface_normal, near);
}
                    }
}
                    if trace_shadow && max3(strength) > 0.01 {
                        let sw_face = max(facing, select(0.0, max(0.0, dot(geom_normal, direction)), has_normal));
                        let sw = dot(strength, LUMA) * sw_face;
                        key_shadow_sum = key_shadow_sum + kept * sw;
                        key_shadow_weight = key_shadow_weight + sw;
                    }
                    var lamp_contrib = ((strength * facing) * kept) * params.diffuse.rgb;
@if(HAS_PAINT_COAT) {
                    if skin_params.x > 0.001 && !even {
                        let s_w = skin_diffuse_weight(skin_diffuse_n, direction, view_dir, 0.0, skin_params.x, skin_curv);
                        lamp_contrib = (strength * skin_stored(s_w * skin_shaded(kept))) * params.diffuse.rgb;
                        skin_lamps = skin_lamps + strength * params.diffuse.rgb;
                    }
}
@if(EYE_SURFACE || HAIR_SURFACE) {
                    if has_normal && !even {
@if(HAIR_SURFACE) {
                        lamp_contrib = strength * encode_22(kind_weight * hair_shaded(kept)) * params.diffuse.rgb;
} @else {
                        lamp_contrib = (strength * encode_22(kind_weight) * kept) * params.diffuse.rgb;
}
                    }
}
                    diffuse_sum = diffuse_sum + lamp_contrib;
                    if mirror_on && has_normal && !even {
                        var lamp_lin = decode_22(max(light.color_multiplier.rgb, vec3<f32>(0.0))) * (lamp_scalar * lamp_spec_scale);
@if(HAS_PAINT_COAT) {
                        lamp_lin = mix(lamp_lin, skin_lamp(strength) * lamp_spec_scale, skin_dry());
}
                        pbr_spec = pbr_spec + lamp_lin * ggx_spec(shade_normal, view_dir, direction, pbr.roughness, pbr.f0) * kept;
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
            let lamp_scalar = lamp_strength(reach * light.color_multiplier.w * falloff, room);
            let strength = lamp_scalar * light.color_multiplier.rgb;
            if light.kind.x != 0u {
                // A light that only brightens the ambient: no direction.
                ambient_sum = ambient_sum + strength * ambient_colour;
            } else {
                // Another character's shadow keeps this light off the side
                // that faces it.
                var kept = 1.0;
@if(EYE_SURFACE || HAIR_SURFACE) {
                // Light reaches past the edge of the lit side.
                let kind_weight = kind_diffuse_weight(direction);
                var trace_shadow = facing > 0.0 || kind_weight.r > 0.0;
} @else {
                var trace_shadow = facing > 0.0;
}
                var shadow_from = position;
@if(HAS_PAINT_COAT) {
                if !trace_shadow && skin_params.x > 0.001 && !even && has_normal && skin_reached(direction) {
                    trace_shadow = true;
                    shadow_from = skin_shadow_from(position, direction);
                }
}
@if(!TRANSPARENT_SURFACE) {
                if trace_shadow {
@if(COMPUTE_SHADOW_RAYS) {
                    kept = shadow_rays_char_vis(sr, i);
} @else {
                    kept = light_visibility(i, light, shadow_from, surface_normal, near);
}
                }
}
                if trace_shadow && max3(strength) > 0.01 {
                    let sw_face = max(facing, select(0.0, max(0.0, dot(geom_normal, direction)), has_normal));
                    let sw = dot(strength, LUMA) * sw_face;
                    key_shadow_sum = key_shadow_sum + kept * sw;
                    key_shadow_weight = key_shadow_weight + sw;
                }
                var lamp_contrib = ((strength * facing) * kept) * params.diffuse.rgb;
@if(HAS_PAINT_COAT) {
                if skin_params.x > 0.001 && !even {
                    let s_w = skin_diffuse_weight(skin_diffuse_n, direction, view_dir, 0.0, skin_params.x, skin_curv);
                    lamp_contrib = (strength * skin_stored(s_w * skin_shaded(kept))) * params.diffuse.rgb;
                    skin_lamps = skin_lamps + strength * params.diffuse.rgb;
                }
}
@if(EYE_SURFACE || HAIR_SURFACE) {
                if has_normal && !even {
@if(HAIR_SURFACE) {
                    lamp_contrib = strength * encode_22(kind_weight * hair_shaded(kept)) * params.diffuse.rgb;
} @else {
                    lamp_contrib = (strength * encode_22(kind_weight) * kept) * params.diffuse.rgb;
}
                }
}
                diffuse_sum = diffuse_sum + lamp_contrib;
                if mirror_on && has_normal && !even {
                    var lamp_lin = decode_22(max(light.color_multiplier.rgb, vec3<f32>(0.0))) * (lamp_scalar * lamp_spec_scale);
@if(HAS_PAINT_COAT) {
                    lamp_lin = mix(lamp_lin, skin_lamp(strength) * lamp_spec_scale, skin_dry());
}
                    pbr_spec = pbr_spec + lamp_lin * ggx_spec(shade_normal, view_dir, direction, pbr.roughness, pbr.f0) * kept;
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
            let sun1_vis = hybrid_meta.y;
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
@if(HAIR_SURFACE) {
                // The sun behind hair shines through it.
                let s1_seen = true;
} @else {
                let s1_seen = s1_face > 0.0;
}
                if near.caster_mask != 0u && s1_seen {
                    s1_shadow = fitted_visibility(position, surface_normal, probe_list.sun_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), false, 0u);
                }
                if s1_face > 0.0 {
                    let sw1 = dot(probe_list.sun_colour.rgb, LUMA) * s1_face * sun1_vis;
                    key_shadow_sum = key_shadow_sum + s1_shadow * sw1;
                    key_shadow_weight = key_shadow_weight + sw1;
                }
                var s1_w = vec3<f32>(s1_face);
@if(HAS_PAINT_COAT) {
                if skin_params.x > 0.001 && has_normal {
                    s1_w = skin_diffuse_weight(skin_diffuse_n, probe_list.sun_way.xyz, view_dir, 0.0, skin_params.x, skin_curv);
                }
}
@if(EYE_SURFACE || HAIR_SURFACE) {
                if has_normal {
                    s1_w = kind_diffuse_weight(probe_list.sun_way.xyz);
                }
}
@if(HAIR_SURFACE) {
                sun_direct = sun_direct + probe_list.sun_colour.rgb * s1_w * hair_shaded(s1_shadow) * sun1_vis;
} @else {
@if(HAS_PAINT_COAT) {
                sun_direct = sun_direct + probe_list.sun_colour.rgb * skin_stored(s1_w * skin_shaded(s1_shadow)) * sun1_vis;
} @else {
                sun_direct = sun_direct + probe_list.sun_colour.rgb * s1_w * (sun1_vis * s1_shadow);
}
}
                if pbr_on && has_normal {
                    pbr_spec = pbr_spec + probe_list.sun_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * (sun1_vis * s1_shadow);
                }
            }
            if probe_list.sun2_way.w > 0.5 && sun2_vis > 0.0 {
                let s2_face = select(1.0, max(0.0, dot(normal, probe_list.sun2_way.xyz)), has_normal);
                var s2_shadow = 1.0;
@if(HAIR_SURFACE) {
                let s2_seen = true;
} @else {
                let s2_seen = s2_face > 0.0;
}
                if near.caster_mask != 0u && s2_seen {
                    s2_shadow = fitted_visibility(position, surface_normal, probe_list.sun2_way.xyz, 20.0, SUN_RAY_SOURCE, characters_only(near), false, 1u);
                }
                if s2_face > 0.0 {
                    let sw2 = dot(probe_list.sun2_colour.rgb, LUMA) * s2_face * sun2_vis;
                    key_shadow_sum = key_shadow_sum + s2_shadow * sw2;
                    key_shadow_weight = key_shadow_weight + sw2;
                }
                var s2_w = vec3<f32>(s2_face);
@if(HAS_PAINT_COAT) {
                if skin_params.x > 0.001 && has_normal {
                    s2_w = skin_diffuse_weight(skin_diffuse_n, probe_list.sun2_way.xyz, view_dir, 0.0, skin_params.x, skin_curv);
                }
}
@if(EYE_SURFACE || HAIR_SURFACE) {
                if has_normal {
                    s2_w = kind_diffuse_weight(probe_list.sun2_way.xyz);
                }
}
@if(HAIR_SURFACE) {
                sun_direct = sun_direct + probe_list.sun2_colour.rgb * s2_w * hair_shaded(s2_shadow) * sun2_vis;
} @else {
@if(HAS_PAINT_COAT) {
                sun_direct = sun_direct + probe_list.sun2_colour.rgb * skin_stored(s2_w * skin_shaded(s2_shadow)) * sun2_vis;
} @else {
                sun_direct = sun_direct + probe_list.sun2_colour.rgb * s2_w * (sun2_vis * s2_shadow);
}
}
                if pbr_on && has_normal {
                    pbr_spec = pbr_spec + probe_list.sun2_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * (sun2_vis * s2_shadow);
                }
            }
            incident_direct = fitted_direct + sun_direct;
            direct_lin = incident_direct * params.diffuse.rgb;
}
            skin_direct_lit = incident_direct + fight;
            let local_luma = dot(indirect_raw * hybrid_ao + incident_direct, LUMA);
            let hybrid_dull = min(1.0, pow(max(local_luma, 0.0), 1.0 / 2.2) * 1.25);
            let hybrid_self = self_lit * mix(hybrid_dull, 1.0, smoothstep(0.6, 0.9, max3(texel.rgb)));
            let hybrid_lin = decode_22(hybrid_self) + indirect_lin + direct_lin;
            lighting = encode_22(min(hybrid_lin, vec3<f32>(1.0)));
            hybrid_over = max(hybrid_lin - vec3<f32>(1.0), vec3<f32>(0.0));
            if probe_list.mode >= TERM_WHOLE {
                has_term_fitted = true;
                term_glow = hybrid_self;
                term_above = encode_22(min(indirect_lin, vec3<f32>(1.0)));
                term_fitted = encode_22(min(direct_lin, vec3<f32>(1.0)));
            }
        } else {
            // The diffuse sum never goes below black; the total stops at full.
            skin_direct_lit = max(vec3<f32>(0.0), diffuse_sum) + fight;
            let raw_lit = ambient_sum + max(vec3<f32>(0.0), diffuse_sum);
@if(HAS_PAINT_COAT) {
            skin_lamps = skin_lamps + ambient_sum;
}
            lighting = min(vec3<f32>(1.0), raw_lit);
            if linear_output && pbr_on && !trial {
                ordinary_over = max(decode_22(max(raw_lit, vec3<f32>(0.0))) - vec3<f32>(1.0), vec3<f32>(0.0));
            }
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
                } else if baked_trial && (params.flags & PROBED) != 0u {
                    // A model that no probe is near keeps all of the area's
                    // ambient and lamps, as it does today. The rooms show
                    // their bake whole, so nothing is left to match by halving
                    // it. A race track has no walkable floor and so no probe
                    // near its swoop bike. The owner said on 20 November 2026:
                    // "the swoop vehicle in the racing minigames is very dark".
                    lighting = min(vec3<f32>(1.0), kept + lamps);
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
    let ddgi_want_full = !ddgi_want_dyn && (rt_direct_on || (ddgi_lit_surf && linear_output && (ddgi_flags & 8) != 0));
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
        if baked_room && pbr_on && has_normal {
            let sun_vis = lightmap_texel.a * unshadowed * fitted_kept;
            if sun_vis > 0.01 && probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5 {
                pbr_spec = pbr_spec + probe_list.sun_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * sun_vis;
            }
            if sun_vis > 0.01 && probe_list.sun2_way.w > 0.5 && probe_list.sun_curve.w < 0.5 {
                pbr_spec = pbr_spec + probe_list.sun2_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * sun_vis;
            }
            if !is_room_emissive && (params.flags & HAS_DIR_LIGHTMAP) != 0u && dir_str > 0.01 {
                let dir_baked = (decode_22(baked) + baked_linear_hdr) * (dir_str * 0.35 * unshadowed * fitted_kept);
                pbr_spec = pbr_spec + ggx_spec(shade_normal, view_dir, dom_dir, max(pbr.roughness, 0.28), pbr.f0) * dir_baked;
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
    var diffuse_scale = select(1.0, (1.0 - pbr.metalness * 0.72) * pbr.cavity, pbr_on);
    // How much of its light a metal with a map of its own mirrors from around
    // it (`metal_mirror`). Only the rest of it is lit as other surfaces are.
    // Studio lights a metal that has an env map with its own studio picture.
    var mirror_share = 0.0;
@if(HAS_PBR_RM_TEX) {
    // Compressed maps of cloth hold a trace of green, which is no metal.
    var bare = clamp((pbr.metalness - 0.02) / 0.98, 0.0, 1.0);
@if(HAS_PAINT_COAT) {
    // Living skin is no metal either, whatever its map says.
    bare = bare * (1.0 - clamp(skin_mask, 0.0, 1.0));
}
    if pbr_on && (params.flags & HAS_PBR_RM) != 0u && bare > 0.0
        && !(studio_ibl && (params.flags & ENVMAP) != 0u) {
        mirror_share = (1.0 - metal_matt_share(pbr.roughness)) * bare * pbr.cavity;
        diffuse_scale = (1.0 - (pbr.metalness - bare) * 0.72) * pbr.cavity - mirror_share;
    }
}
    var colour = lighting * base.rgb;
    var env_shine = vec3<f32>(0.0);
    var has_env_shine = false;
    if (params.flags & ENVMAP) != 0u {
        // Reflection mapping as KOTOR sets it up, done per fragment: the
        // direction from the eye to the point, mirrored about the surface
        // normal, picks the cube map's texel in the game's world (z up), not
        // the eye's: its executable turns the eye-space reflection by the
        // camera's orientation (a texture matrix). So a floor mirrors the
        // part of its cube map above the horizon, as high as the eye looks
        // down. The base texture's alpha masks the shine (one minus it
        // weighs the cube's colour, added to the lit texel): an opaque
        // texel has none.
        let incident = safe_normalize(in.world_position.xyz - view.world_position, vec3<f32>(0.0, 0.0, -1.0));
        let reflect_n = select(geom_normal, shade_normal, pbr_on && raw_has_normal);
        let mirrored = reflect(incident, reflect_n);
        // Bevy's world (y up) back to the game's (z up).
        let lookup = vec3<f32>(mirrored.x, -mirrored.z, mirrored.y);
        var shine = vec3<f32>(0.0);
        if (params.flags & SPHERE_ENVMAP) != 0u {
            // A flat env map, sphere-mapped as fixed function does it: the
            // eye-space reflection r picks (r.x, r.y) / m + 1/2, m being
            // 2 |r + (0, 0, 1)|.
            let eye = mat3x3<f32>(
                view.view_from_world[0].xyz,
                view.view_from_world[1].xyz,
                view.view_from_world[2].xyz
            );
            let r = eye * mirrored;
            let m = 2.0 * length(r + vec3<f32>(0.0, 0.0, 1.0));
            let at = r.xy / max(m, 1e-4) + vec2<f32>(0.5);
            shine = textureSample(sphere_texture, sphere_sampler, at).rgb;
        } else if pbr_on && studio_ibl {
            let max_mip = max(f32(textureNumLevels(envmap_texture)) - 1.0, 0.0);
            let primary_mip = clamp(pbr.roughness * max_mip, 0.0, max_mip);
            shine = textureSampleLevel(envmap_texture, envmap_sampler, lookup, primary_mip).rgb;
@if(HAS_PAINT_COAT) {
            if skin_mask > 0.001 && skin_oil.y > 0.001 {
                let oil_mip = clamp(skin_oil.x * max_mip, 0.0, max_mip);
                shine = mix(shine, textureSampleLevel(envmap_texture, envmap_sampler, lookup, oil_mip).rgb, skin_oil.y);
            }
}
        } else {
            shine = textureSample(envmap_texture, envmap_sampler, lookup).rgb;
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
            let w_res = water_modern(in, uv, dp1, dp2, duv1, duv2, linear_output, lit_base, opaque_water);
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
        let cs_cam_vec = view.world_position - in.world_position.xyz;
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
            var has_probe_rl = false;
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
                    has_probe_rl = true;
                } else {
                    cs_weight = 0.45;
                }
            }
@if(!ROOM_SURFACE) {
            if (lights.enhanced & CHAR_SELF_SHADOW_BIT) != 0u && !is_room && !has_baked_sun && room_cs_weight <= 0.0 && !has_probe_rl {
                let n_lights = light_count();
                var best_cs_str = 0.0;
                for (var li = 0u; li < n_lights; li++) {
                    let l = light_at(li);
                    if l.kind.x == 0u && l.kind.z != LIGHT_COMBAT {
                        let to_l = l.position_radius.xyz - in.world_position.xyz;
                        let d2 = dot(to_l, to_l);
                        let rad = l.position_radius.w;
                        if d2 > 1e-6 && d2 < rad * rad {
                            let dist = sqrt(d2);
                            let fall = (rad * rad) / ((rad + dist) * (rad + dist));
                            let str = dot(l.color_multiplier.rgb, LUMA) * l.color_multiplier.w * fall;
                            if str > best_cs_str {
                                best_cs_str = str;
                                cs_dir = to_l / dist;
                                cs_weight = 0.60;
                            }
                        }
                    }
                }
            }
}
            let eff_weight = cs_weight * tex_glow_keep;
            if eff_weight > 0.01 && dot(geom_normal, cs_dir) > 0.05 {
                let raw_cs = screen_contact_shadow(in.world_position.xyz, geom_normal, cs_dir, in.position.xy);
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
        var has_probe_rl = false;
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
                    has_probe_rl = true;
                } else {
                    cs_weight = 0.45;
                }
            }
}
        }
@if(!ROOM_SURFACE) {
        if (lights.enhanced & CHAR_SELF_SHADOW_BIT) != 0u && !is_room && !has_baked_sun && room_cs_weight <= 0.0 && !has_probe_rl {
            let n_lights = light_count();
            var best_cs_str = 0.0;
            for (var li = 0u; li < n_lights; li++) {
                let l = light_at(li);
                if l.kind.x == 0u && l.kind.z != LIGHT_COMBAT {
                    let to_l = l.position_radius.xyz - in.world_position.xyz;
                    let d2 = dot(to_l, to_l);
                    let rad = l.position_radius.w;
                    if d2 > 1e-6 && d2 < rad * rad {
                        let dist = sqrt(d2);
                        let fall = (rad * rad) / ((rad + dist) * (rad + dist));
                        let str = dot(l.color_multiplier.rgb, LUMA) * l.color_multiplier.w * fall;
                        if str > best_cs_str {
                            best_cs_str = str;
                            cs_dir = to_l / dist;
                            cs_weight = 0.60;
                        }
                    }
                }
            }
        }
}
        if cs_weight > 0.01 {
            let raw_cs = screen_contact_shadow(in.world_position.xyz, geom_normal, cs_dir, in.position.xy);
            let tex_glow_keep = 1.0 - smoothstep(0.05, 0.5, max3(self_lit));
            contact_vis = mix(1.0, raw_cs, cs_weight * tex_glow_keep);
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
@if(HAIR_SURFACE) {
    // The screen's depth holds the outermost strands alone. Light gets past
    // them, so a contact shadow takes no more than half of it.
    contact_vis = mix(0.5, 1.0, contact_vis);
}
@if(HAS_PAINT_COAT) {
    colour = skin_calm(colour + base.rgb * skin_from_teeth(base.rgb, pbr.cavity, select(1.0, skin_thin / max(maps.tone.w, 1e-3), maps.tone.w > 0.0)));
}
    var debug_diff_lin = decode_22(colour) * diffuse_scale;
    var debug_spec_lin = vec3<f32>(0.0);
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
        let hdr_over = (baked_over + hybrid_over + ordinary_over) * surface_vis;
        pbr_spec = pbr_spec * (contact_vis * parallax_vis * height_spec_occ);
} @else {
        let surface_vis = contact_vis;
        let hdr_over = (baked_over + hybrid_over + ordinary_over) * contact_vis;
        pbr_spec = pbr_spec * contact_vis;
}
        if surface_vis < 0.999 {
            let keep_glow = min(self_lit, colour);
            let cs_gamma = pow(max(surface_vis, 1e-4), 1.0 / 2.2);
            colour = keep_glow + (colour - keep_glow) * mix(1.0, cs_gamma, 0.78);
        }
        let combat_diffuse = select(1.0, (1.0 - pbr.metalness * 0.35) * pbr.cavity, pbr_on);
        if linear_output {
            if max3(fight_added) > 0.0 || max3(hdr_over) > 0.0 {
                extra = decode_22(base.rgb) * (combat_diffuse * decode_22(fight_added) + diffuse_scale * hdr_over);
            }
        } else if max3(fight_added) > 0.0 || max3(hybrid_over) > 0.0 {
            extra = decode(base.rgb) * (combat_diffuse * decode(fight_added) + diffuse_scale * hybrid_over);
        }
        var diffuse_extra = extra;
        var ibl_contrib = vec3<f32>(0.0);
        if pbr_on && has_env_shine {
            let ndotv = max(dot(shade_normal, view_dir), 0.0);
            let oma = max(1.0 - ndotv, 0.0);
            let oma2 = oma * oma;
            var f_ibl = pbr.f0 + (max(vec3<f32>(1.0 - pbr.roughness), pbr.f0) - pbr.f0) * (oma2 * oma2 * oma);
@if(HAS_PAINT_COAT) {
            // Skin is rough, so at its very edge it mirrors far less than a smooth surface does.
            if skin_params.x > 0.001 || skin_params.y > 0.001 {
                f_ibl = rough_edge_mirror(pbr.f0, pbr.roughness, ndotv);
            }
}
@if(FINE_SURFACE) {
            // Cloth mirrors no surroundings. It has its soft shine (`cloth_around`).
            f_ibl = f_ibl * (1.0 - cloth.w);
}
@if(EYE_SURFACE || WET_LINE) {
            // The lids, the lashes and the nose hide what a glancing look would mirror.
            f_ibl = pbr.f0 + (f_ibl - pbr.f0) * FILM_EDGE;
}
            var ext_luma = 0.0;
            if baked_room {
                ext_luma = dot(decode_22(min(baked, vec3<f32>(1.0)) * (unshadowed * fitted_kept)) + baked_over, LUMA);
            } else {
                ext_luma = dot(decode_22(lighting) + hdr_over, LUMA);
            }
            let local_luma = ext_luma;
            if studio_ibl {
                let env_lin = env_shine;
                let ibl_mask = select(pbr.shiny, 1.0, (params.flags & HAS_PBR_RM) != 0u);
                let spec_ao = pbr.cavity * mix(0.45, 1.0, decode_22(room_kept).x);
                var env_vis = mix(0.55, 1.0, clamp(local_luma * 0.9, 0.0, 1.0));
@if(HAS_PAINT_COAT) {
                // Skin mirrors the panels at their full strength, because its
                // sheen is what makes a face look round and alive.
                env_vis = mix(env_vis, skin_fine_open(pbr.cavity) / (0.85 * max(pbr.cavity, 0.05)), skin_dry());
}
@if(HAS_HEIGHT_MAP) {
                ibl_contrib = env_lin * f_ibl * (env_vis * ibl_mask * spec_ao * 0.85 * height_spec_occ);
} @else {
                ibl_contrib = env_lin * f_ibl * (env_vis * ibl_mask * spec_ao * 0.85);
}
            } else {
                let env_vis = clamp(local_luma * 1.15 + 0.015, 0.015, 1.15);
@if(EYE_SURFACE) {
                let ibl_mask = 1.0;
} @else {
                let ibl_mask = select(pbr.shiny, max(pbr.shiny, pbr.metalness), (params.flags & HAS_PBR_RM) != 0u);
}
@if(HAS_HEIGHT_MAP) {
                ibl_contrib = decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65 * height_spec_occ);
} @else {
                ibl_contrib = decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65);
}
            }
@if(EYE_SURFACE) {
            ibl_contrib = ibl_contrib * eye_mirror_open(reflect(-view_dir, shade_normal));
}
@if(WET_LINE) {
            ibl_contrib = ibl_contrib * (wet_water * maps.kind_a.y);
}
@if(HAIR_SURFACE) {
            ibl_contrib = hair_ambient_mirror(env_shine, local_luma);
}
            extra = extra + ibl_contrib;
        }
@if(HAS_PBR_RM_TEX) {
        // Metal mirrors the light of the place it is in, with an env map or
        // without one. An env map's own picture covers what lies behind it.
        if mirror_share > 0.0 {
            var here = decode_22(lighting) + hdr_over;
            if baked_room {
                here = decode_22(min(baked, vec3<f32>(1.0)) * (unshadowed * fitted_kept)) + baked_over;
            }
            let way = metal_way(view_dir, shade_normal, pbr.roughness);
            let owner = select(PROBE_SLOTS, mesh_owner(in.instance_index), (params.flags & PROBED) != 0u && raw_has_normal);
            let turned = metal_probe_turn(owner, way, shade_normal, room_kept, select(1.0, BAKED_GAIN_PROBES, baked_trial));
            let around = metal_mirror(here, turned, owner, way, max(dot(shade_normal, view_dir), 0.0), pbr.roughness, pbr.f0) * mirror_share;
            let covered = clamp(max3(ibl_contrib) * 2.0, 0.0, 1.0);
            ibl_contrib = ibl_contrib + around * (1.0 - covered);
            extra = extra + around * (1.0 - covered);
        }
}
@if(HAS_PAINT_COAT && !EYE_SURFACE && !WET_LINE && !HAIR_SURFACE) {
        // The film of water on teeth and gums mirrors the room too.
        if pbr_on && skin_film.x > 0.0 {
            let way = reflect(-view_dir, skin_film_n);
            // What lies in a mouth sees the room only through the lips. A
            // mirror image from further in is dark.
            let through_lips = smoothstep(-0.7, 0.2, dot(way, view_dir));
            extra = extra - ibl_contrib * (1.0 - through_lips);
            ibl_contrib = ibl_contrib * through_lips;
            var around = vec3<f32>(0.0);
            if has_env_shine && studio_ibl {
                let blurred = 0.12 * max(f32(textureNumLevels(envmap_texture)) - 1.0, 0.0);
                around = textureSampleLevel(envmap_texture, envmap_sampler, vec3<f32>(way.x, -way.z, way.y), blurred).rgb;
            } else {
                around = params.world_ambient.rgb;
                if (params.flags & PROBED) != 0u {
                    let probed = probe_light(mesh_owner(in.instance_index), way);
                    around = select(around, probed.rgb, probed.w > 0.5);
                }
                around = decode_22(film_around(around, way));
            }
            let glance = 1.0 - max(dot(skin_film_n, view_dir), 0.0);
            let glance2 = glance * glance;
            let share = SKIN_FILM_F0 + (1.0 - SKIN_FILM_F0) * (glance2 * glance2 * glance * FILM_EDGE);
            let mirrored = around * (share * skin_film.x * skin_open * through_lips);
            ibl_contrib = ibl_contrib + mirrored;
            extra = extra + mirrored;
        }
}
@if(EYE_SURFACE || WET_LINE) {
        // Without an env map, the film mirrors the room's light as the light
        // probes hold it, or the area's own ambient light.
        if pbr_on && !has_env_shine {
            let way = reflect(-view_dir, shade_normal);
            var around = params.world_ambient.rgb;
            if (params.flags & PROBED) != 0u {
                let probed = probe_light(mesh_owner(in.instance_index), way);
                around = select(around, probed.rgb, probed.w > 0.5);
            }
            around = film_around(around, way);
            let glance = 1.0 - max(dot(shade_normal, view_dir), 0.0);
            let glance2 = glance * glance;
            let share = pbr.f0 + (vec3<f32>(1.0) - pbr.f0) * (glance2 * glance2 * glance * FILM_EDGE);
@if(EYE_SURFACE) {
            ibl_contrib = decode_22(around) * share * eye_mirror_open(way);
} @else {
            ibl_contrib = decode_22(around) * share * (wet_water * maps.kind_a.y);
}
            extra = extra + ibl_contrib;
        }
}
@if(HAIR_SURFACE) {
        // The strands mirror the light of the place, as the light probes or
        // the area's own ambient light hold it.
        if pbr_on && raw_has_normal {
            let way = hair_sky_way(view_dir);
            var around = params.world_ambient.rgb;
            if (params.flags & PROBED) != 0u {
                let probed = probe_light(mesh_owner(in.instance_index), way);
                around = select(around, probed.rgb, probed.w > 0.5);
            }
            ibl_contrib = ibl_contrib + hair_sky(decode_22(around * room_kept), way);
            extra = extra + hair_sky(decode_22(around * room_kept), way);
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
            if rt_di.weight < 0.05 {
                rt_fitted = vec3<f32>(0.0);
                rt_dom = vec3<f32>(0.0);
                let fb_res = fitted_lights(in.world_position.xyz, geom_normal, geom_normal, geom_normal, raw_has_normal, room, near, 1.0, 1.0, 0.0, true, false, true, view_dir, pbr.roughness, pbr.f0);
                rt_fitted = fb_res.lit * room_gain;
                rt_sun1_vis = 1.0;
                rt_sun2_vis = 1.0;
            }
            var rt_sun_irrad = vec3<f32>(0.0);
            let sun_iters = select(2u, 0u, shadows.debug == 0xffffffffu);
            for (var si = 0u; si < sun_iters; si++) {
                let s_way = select(probe_list.sun_way, probe_list.sun2_way, si == 1u);
                let s_col_raw = select(probe_list.sun_colour.rgb, probe_list.sun2_colour.rgb, si == 1u);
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
            let base_indirect = decode_22(lighting) * 0.48;
            var gi_lin: vec3<f32>;
            if rt_gi_on {
                let gi_strength = ddgi.header.bounce_params.z;
                let fallback_indirect = base_indirect * gi_strength;
                let ddgi_lit = ddgi_res.rgb * ao_full;
                gi_lin = mix(fallback_indirect, ddgi_lit, gi_cov);
            } else {
                gi_lin = base_indirect;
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
                    rt_spec = rt_spec + probe_list.sun_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun_way.xyz, pbr.roughness, pbr.f0) * (rt_sun1_vis * rt_vis);
                }
                if probe_list.sun2_way.w > 0.5 && rt_sun2_vis > 0.01 {
                    rt_spec = rt_spec + probe_list.sun2_colour.rgb * ggx_spec(shade_normal, view_dir, probe_list.sun2_way.xyz, pbr.roughness, pbr.f0) * (rt_sun2_vis * rt_vis);
                }
            }
            var rt_ibl = vec3<f32>(0.0);
            if pbr_on && has_env_shine {
                let ndotv = max(dot(shade_normal, view_dir), 0.0);
                let f_ibl = pbr.f0 + (max(vec3<f32>(1.0 - pbr.roughness), pbr.f0) - pbr.f0) * pow(max(1.0 - ndotv, 0.0), 5.0);
                let local_luma = dot(rt_irrad + gi_lin, LUMA);
                let env_vis = clamp(local_luma * 1.15 + 0.015, 0.015, 1.15);
                let ibl_mask = select(pbr.shiny, max(pbr.shiny, pbr.metalness), (params.flags & HAS_PBR_RM) != 0u);
@if(HAS_HEIGHT_MAP) {
                rt_ibl = decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65 * height_spec_occ);
} @else {
                rt_ibl = decode_22(env_shine) * f_ibl * (env_vis * ibl_mask * 0.65);
}
            }
@if(HAS_PBR_RM_TEX) {
            if mirror_share > 0.0 {
                let way = metal_way(view_dir, shade_normal, pbr.roughness);
                rt_ibl = rt_ibl + metal_mirror(rt_irrad * rt_vis + gi_lin, vec3<f32>(0.0), PROBE_SLOTS, way, max(dot(shade_normal, view_dir), 0.0), pbr.roughness, pbr.f0) * mirror_share;
            }
}
@if(HAS_HEIGHT_MAP) {
            rt_spec = rt_spec * height_spec_occ;
            var rt_lit = (rt_irrad * rt_dir_mod * rt_vis + gi_lin) * height_occ;
} @else {
            var rt_lit = rt_irrad * rt_dir_mod * rt_vis + gi_lin;
}
            if dark_room_light() > 0.001 {
                let ao_lin = mix(vec3<f32>(1.0), decode_22(room_kept), LIGHTMAP_OCCLUDED);
                rt_lit = apply_dark_room_lift(rt_lit, geom_normal, raw_has_normal, ao_lin);
            }
            let rt_total_light = decode_22(self_lit) + rt_lit + decode_22(fight_added);
            let rt_spec_lin = rt_spec * pbr_specular_scale() + rt_ibl;
            debug_diff_lin = base_lin * rt_total_light;
            debug_spec_lin = rt_spec_lin;
            colour = debug_diff_lin + rt_spec_lin;
        } else if lit && linear_output && rt_gi_on && ddgi_want_dyn {
            if max3(ddgi_res.rgb) > 1e-4 && ddgi_res.w > 1e-4 {
                let dyn_gi_add = decode_22(base.rgb) * diffuse_scale * ddgi_res.rgb * ddgi_res.w * decode_22(room_kept);
                extra = extra + dyn_gi_add;
                diffuse_extra = diffuse_extra + dyn_gi_add;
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
                    let dyn_gi_add = decode_22(base.rgb) * diffuse_scale * s_gi.rgb * s_gi.w * decode_22(room_kept);
                    extra = extra + dyn_gi_add;
                    diffuse_extra = diffuse_extra + dyn_gi_add;
                }
            }
        }
}
}
        if !rt_handled {
            var direct_spec_lin = vec3<f32>(0.0);
            var sheen_lin = vec3<f32>(0.0);
            if lit {
@if(TRANSPARENT_SURFACE) {
                let fight_spec = pre_fight_spec;
} @else {
                let fight_spec = fused_fight_spec;
}
                if pbr_on {
                    direct_spec_lin = (fight_spec + pbr_spec) * pbr_specular_scale();
                    extra = extra + direct_spec_lin;
@if(HAS_PAINT_COAT) {
                    if skin_params.y > 0.001 && raw_has_normal {
                        let lit_est = decode_22(lighting) + hdr_over;
                        sheen_lin = skin_grazing_sheen(
                            skin_macro_n,
                            view_dir,
                            base.rgb,
                            lit_est,
                            skin_direct_lit,
                            pbr.cavity,
                            skin_params.y,
                        );
                        extra = extra + sheen_lin;
                    }
                    let inside = skin_through_walls(base.rgb, pbr.cavity);
                    extra = extra + inside;
                    diffuse_extra = diffuse_extra + inside;
}
@if(FINE_SURFACE) {
                    if cloth.w > 0.005 {
                        sheen_lin = cloth_around(view_dir, decode_22(lighting) + hdr_over, pbr.cavity);
                        extra = extra + sheen_lin;
                    }
}
                } else {
                    direct_spec_lin = fight_spec;
                    extra = extra + direct_spec_lin;
                }
            }
            debug_diff_lin = decode_22(colour) * diffuse_scale + diffuse_extra;
            debug_spec_lin = direct_spec_lin + ibl_contrib + sheen_lin;
            if linear_output {
                colour = decode_22(colour) * diffuse_scale + extra;
            } else if max3(extra) > 0.0 || diffuse_scale < 0.999 {
                colour = encode(decode(colour) * diffuse_scale + extra);
            }
        }
    } else if linear_output && !modern_water {
        colour = decode_22(colour);
    }
@if(HAS_EMISSIVE_MAP) {
    colour = add_glow(colour, uv, linear_output, enhanced);
}
}
@if(EYE_SURFACE || WET_LINE) {
    // Under Classic lighting the lamps' highlights are all that is added.
    if !enhanced {
        colour = min(encode_22(decode_22(colour) + pbr_spec), vec3<f32>(1.0));
    }
}
    var shore_foam = 0.0;
    var shore_edge_fade = 1.0;
@if(WATER_SURFACE) {
    let shore_water = (params.flags & SHORE_WATER) != 0u && enhanced && (lights.enhanced & MODERN_WATER_BIT) != 0u;
    if shore_water {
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
                        sand_sun_col = probe_list.sun_colour.rgb;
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
                        let cam_dist_s = length(view.world_position - in.world_position.xyz);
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
@if(FITTED_LIGHTS) {
    let term = probe_list.mode;
} @else {
    let term = 0u;
}
    if term >= TERM_WHOLE && ((params.flags & UNLIT) == 0u || (params.flags & ROOM) != 0u) {
        let whole = encode(decode(lighting) + decode(fight_added) + baked_over + hybrid_over + ordinary_over);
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
    // An env-mapped texture's alpha is the shine's mask, not coverage: a
    // see-through mesh takes only its own alpha (reone's OIT model does the
    // same), so Dantooine's crystals (alpha 0.9, DXT5 masks) stay solid.
    let coverage = select(
        select(base.a, tint.a, (params.flags & ENVMAP) != 0u) * water_alpha,
        water_alpha,
        modern_water,
    );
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
    let finished = finish_surface(
        in,
        colour,
        select(coverage, 1.0, (params.flags & OPAQUE_ALPHA) != 0u) * shore_edge_fade,
        tint,
        linear_output,
        enhanced,
        water,
    );
    colour = finished.rgb;
    var alpha = finished.a;
@if(WET_LINE) {
    // So far the alpha is the lid's shadow, and the colour is the light the
    // film mirrors. The shadow darkens what is behind, and the light is added.
    let glint = clamp(max3(colour), 0.0, 1.0);
    let covered = 1.0 - (1.0 - alpha) * (1.0 - glint);
    colour = colour / max(covered, 1e-3);
    alpha = covered;
}
@if(ALPHA_TO_COVERAGE) {
    if (params.flags & PUNCH_THROUGH) != 0u {
        alpha = a2c_sharpened;
    }
}
@if(ENHANCED_LIGHTING) {
    if char_debug != 0u && char_debug != 8u && (params.flags & ON_TOP) == 0u && !water && !opaque_water {
        var dbg_lin = vec3<f32>(0.0);
        if char_debug == 1u {
            dbg_lin = debug_diff_lin;
        } else if char_debug == 2u {
            dbg_lin = debug_spec_lin;
        } else if char_debug == 3u {
@if(HAS_PAINT_COAT) {
            dbg_lin = decode_22(vec3<f32>(clamp(skin_mask, 0.0, 1.0)));
}
        } else if char_debug == 4u {
            dbg_lin = decode_22(vec3<f32>(clamp(pbr.roughness, 0.0, 1.0)));
        } else if char_debug == 5u {
            dbg_lin = decode_22(vec3<f32>(clamp(pbr.cavity, 0.0, 1.0)));
        } else if char_debug == 6u {
            dbg_lin = select(
                select(vec3<f32>(0.03), vec3<f32>(0.0, 0.16, 0.0), tangent_rejected == 1u),
                vec3<f32>(1.5, 0.0, 0.0),
                tangent_rejected == 2u,
            );
        } else if char_debug == 7u {
            dbg_lin = decode_22(clamp(shade_normal * 0.5 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0)));
        } else if char_debug == 9u {
            let key_shadow = select(unshadowed * fitted_kept, key_shadow_sum / key_shadow_weight, key_shadow_weight > 1e-4);
            let debug_shadow_vis = clamp(key_shadow * contact_vis * dot(decode_22(room_kept), LUMA), 0.0, 1.0);
            dbg_lin = decode_22(vec3<f32>(debug_shadow_vis));
        }
        colour = select(encode_22(clamp(dbg_lin, vec3<f32>(0.0), vec3<f32>(1.0))), dbg_lin, linear_output);
    }
@if(!TRANSPARENT_SURFACE) {
    if linear_output && (lights.enhanced & SSR_BIT) != 0u && !water
        && (params.flags & OPAQUE_SURFACE) != 0u && (params.flags & ON_TOP) == 0u
        && (char_debug == 0u || char_debug == 8u)
    {
        if opaque_water {
            alpha = select(17.0, 1.0, water_foam > 0.48 || shore_foam > 0.48);
        } else if pbr_on && !is_room_emissive {
            var ssr_refl = 0.0;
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
                    ssr_refl = clamp(puddle_mask * pd_fresnel * 0.86 * unrest, 0.0, 0.84);
                    puddle_refl = ssr_refl;
                }
                // The film between the puddles gives a dimmer, blurred
                // reflection, strongest at a grazing view.
                if wet_film.x > 0.0 {
                    let film_ndotv = max(dot(geom_normal, view_dir), 0.0);
                    let film_refl = wet_film.x * (0.16 + 0.45 * pow(1.0 - film_ndotv, 3.0));
                    if film_refl > ssr_refl {
                        ssr_refl = film_refl;
                        ssr_rough = WET_DECK_SSR_ROUGH;
                    }
                }
            } else {
                ssr_refl = plain_reflection(pbr);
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
                let film_refl = wet_film.x * WET_SSR;
                if ssr_rough >= 0.34 {
                    ssr_refl = film_refl;
                } else {
                    ssr_refl = max(ssr_refl, film_refl);
                }
                ssr_rough = min(ssr_rough, wet_film.y + 0.06);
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
                alpha = 2.0 + f32(r_bin * 16u + s_bin);
            } else {
                alpha = 1.0;
            }
} @else {
            if (params.flags & HAS_PBR_RM) != 0u || pbr.shiny > 0.22 || pbr.metalness > 0.25 {
                ssr_refl = clamp(max(pbr.shiny, pbr.metalness * 0.85), 0.0, 1.0);
            } else if pbr.roughness < 0.34 {
                ssr_refl = clamp((0.34 - pbr.roughness) * 1.45, 0.0, 0.36);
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
                alpha = 2.0 + f32(r_bin * 16u + s_bin);
            } else {
                alpha = 1.0;
            }
}
        }
    }
}
@if(EYE_SURFACE) {
    // An eye asks for no screen-space reflections.
    alpha = 1.0;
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
@if(HALF_SIZE_PARTICLES) {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    return shade(in, is_front);
}
} @else {
struct FragmentOut {
    @location(0) accum: vec4<f32>,
    @location(1) trans: vec4<f32>,
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOut {
    let value = shade(in, is_front);
@if(LEGACY_MODULATE) {
    let modulated = vec4<f32>(value.rgb * 2.0, 1.0);
    return FragmentOut(modulated, modulated);
} @else {
    return FragmentOut(value, value);
}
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
    let n = detail_normal;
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

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOut {
    let value = shade(in, is_front);
    return FragmentOut(value, encode_detail_normal());
}
} @else {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    return shade(in, is_front);
}
}
}
