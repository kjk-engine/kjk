// The shore strip of the water system (`kjk_game::water_field`): the swash
// that runs up the beach after each broken wave and back, the wet sand it
// leaves, which dries over the shore's drying time, and the foam at its
// edge. It draws the strip that the original lays along the waterline (such
// as Lehon's `LUN_sand02` and Telos's `TEL_sand02`) in an area with water
// files.
//
// The strip's texture is painted water whose alpha fades toward the beach,
// and where it fades is the waterline the original shows. Its colour is not
// drawn, but its alpha is the measure of the strip: above 0.45 it is still
// water, and its fade below that is the band the swash runs up, so no wave
// runs past the original's waterline. The strip is blended over what lies
// under it, and it only darkens that, covers it with water, or lays foam on
// it, so its straight edges never show. With a blend of
// `src * a + dst * (1 - a)`, the beach's colour `dst` comes out as
// `dst * k + s` when `a = 1 - k` and `src = s / a`.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view};
import kjk::tone::{decode_22, encode_22};
import kjk::odyssey_bindings::{LUMA};
import kjk::odyssey_helpers::{safe_normalize};
import kjk::odyssey_brdf::{ggx_spec};
import kjk::odyssey_water::{sample_cellular_foam};
import kjk::odyssey_water_field::{
    water_body, water_clock, water_liquid_of, water_params, water_point, water_waves
};
import kjk::odyssey_water_body::{sea_colour, sea_surface, surf_clouds, water_bed, water_body_at, water_light, water_sky, water_swell};
import kjk::odyssey_bindings::{base_sampler, base_texture};

fn shore_hash(n: f32) -> f32 {
    return fract(sin(n * 12.9898 + 4.1414) * 43758.5453);
}

// Smooth noise from 0 to 1 over cells of 1, different for each `seed`.
fn shore_noise(q: vec2<f32>, seed: f32) -> f32 {
    let i = floor(q);
    let f = q - i;
    let u = f * f * (3.0 - 2.0 * f);
    let base = i.x * 0.61 + i.y * 1.37 + seed * 3.1;
    let a = shore_hash(base);
    let b = shore_hash(base + 0.61);
    let c = shore_hash(base + 1.37);
    let e = shore_hash(base + 1.98);
    return mix(mix(a, b, u.x), mix(c, e, u.x), u.y);
}

// The strip's colour and alpha at the pixel, in the output's encoding.
// `lighting` is the strip's own light (its lightmap), in the same encoding,
// and `painted` its texture's alpha.
fn water_shore(
    in: VertexOutput,
    uv: vec2<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    lighting: vec3<f32>,
    painted_raw: f32,
    linear_output: bool,
) -> vec4<f32> {
    // The strip's alpha is compressed in blocks of 4 texels, whose steps
    // would draw contour lines, so it is read blurred, 3.5 levels down,
    // and the raw alpha is not used.
    let painted = textureSampleBias(base_texture, base_sampler, uv, 3.5).a;
    let xz = in.world_position.xz;
    let t = water_clock();
    let p = water_point(xz);
    let body = water_body(p.body);
    let liquid = water_liquid_of(body);
    // How deep the painted still water is, about 0.25 m where the paint is
    // opaque, and negative up the fade.
    let line = 0.45;
    let d = (painted - line) * 0.5;
    let swell = water_swell(xz, p, max(d, 0.0));
    let period = swell.period;
    // How far up the fade, from 0 at the painted waterline to 1 where the
    // paint is gone, which is the longest reach of the swash.
    let up_fade = clamp(1.0 - painted / line, 0.0, 1.0);

    // How far this wave's swash runs up the fade: from half of it to all
    // of it, a little more or less from one wave to the next, and wandering
    // along the shore over about 8 m and 20 m, so its edge is a ragged
    // curve and never a line. The fade counts as the shore's longest reach
    // in metres, for the times below.
    let crest = floor((t - p.arrival) / period);
    let along = 0.6 * shore_noise(xz / 8.0, crest) + 0.4 * shore_noise(xz / 20.0, crest + 0.5);
    let this_wave = mix(0.5, 1.0, 0.4 * shore_hash(crest) + 0.6 * along);
    let reach_max = water_params.shore_a.z;
    // The compressed alpha steps in blocks of 4 texels, so the fade is
    // shifted by smooth noise to hide the steps.
    let ragged = (shore_noise(xz / 1.3, 7.0) - 0.5) * 0.25 + (shore_noise(xz / 0.4, 9.0) - 0.5) * 0.08;
    let inland = clamp(up_fade + ragged, 0.0, 1.0) * reach_max;
    let reach = reach_max * this_wave;
    // The bore runs up the fade over a quarter of the wave's period,
    // slowing as it climbs, so it arrives at a point `arrives` seconds
    // after the wave meets the waterline. The sheet then stays there, the
    // longest at the waterline and the least at its reach, and runs back.
    let r = clamp(inland / max(reach, 0.05), 0.0, 1.0);
    let arrives = 0.25 * period * sqrt(r);
    let stay = arrives + 0.5 * period * pow(1.0 - r, 1.2) + 0.3;
    let age = swell.age;
    let under = smoothstep(-0.02, 0.03, d);
    // The sheet's edge thins out over its last 15 %.
    let in_reach = 1.0 - smoothstep(reach * 0.85, reach, inland);
    let sheet_cover = max(
        under,
        smoothstep(arrives - 0.12, arrives, age) * (1.0 - smoothstep(stay - 0.25, stay + 0.05, age)) * in_reach,
    );
    // Where the paint is opaque the strip meets the sea, so its water takes
    // the field's real depth there, as the sea's does, with no seam.
    let field_m = min(max(p.depth, 0.0), 3.0);
    let near_surface = 1.0 - smoothstep(0.0, 0.25, in.world_position.y - body.info.x);
    // The field's depth counts only where the strip meets the sea's own
    // surface. A strip that lies above its lake, as Telos's does, is drawn
    // by its paint alone, as the field's grid there is coarse.
    let real = field_m * smoothstep(line, 0.95, painted) * near_surface;
    // The paint's own depth is drawn 2.5 times deeper, so opaque paint
    // reads as the lake's colour, as the original's painted water does.
    // Within 0.25 m of the sea's own surface the strip takes the field's
    // depth alone, as the sea beside it does, so the line where the sea
    // cuts the strip does not show.
    let near_sea = 1.0 - smoothstep(0.0, 0.25, in.world_position.y - body.info.x);
    let sheet_m = mix(max(max(d, 0.0) * 2.5, real), field_m, near_sea)
        + 0.05 * clamp(1.0 - (age - arrives) / max(stay - arrives, 0.05), 0.0, 1.0) * (1.0 - r);

    // Wet sand: just uncovered it is soaked, and it dries over the shore's
    // drying time. A band near the waterline never dries.
    let dry_s = max(water_params.shore_b.y, 0.2);
    let since = max(age - stay, 0.0);
    let after_swash = exp(-since / dry_s) * in_reach;
    let band = water_params.shore_b.w;
    let lasting = (1.0 - smoothstep(reach_max * 0.6, reach_max + band, inland)) * 0.55;
    let wet = clamp(max(max(after_swash, lasting), sheet_cover), 0.0, 1.0)
        * water_params.shore_b.z
        + p.wet;

    let light = water_light(in.world_position.xyz);
    // The strip's light arrives encoded, as the surface's light is.
    let lit = decode_22(max(lighting, vec3<f32>(0.0)));
    let shade = clamp(dot(lit, LUMA) / 0.6, 0.15, 1.4);
    let view_vec = view.world_position - in.world_position.xyz;
    let cam_dist = length(view_vec);
    let v = view_vec / max(cam_dist, 1e-4);

    // The sheet's surface: the finest waves, calmed by its thinness.
    let waves = water_waves(xz, dp1.xz, dp2.xz, max(sheet_m * 8.0, 0.25));
    let n = safe_normalize(vec3<f32>(-waves.slope.x * 0.5, 1.0, -waves.slope.y * 0.5), vec3<f32>(0.0, 1.0, 0.0));
    let ndotv = max(dot(n, v), 0.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - ndotv, 5.0);
    let sky = water_sky(normalize(max(reflect(-v, n), vec3<f32>(-1.0, 0.03, -1.0))), 1.0, liquid) * max(light.level, 0.05) * shade;
    let through = exp(-2.0 * sheet_m * liquid.absorption.rgb);
    let glitter = ggx_spec(n, v, light.sun_dir, max(liquid.absorption.a * 1.5, 0.06), vec3<f32>(0.02)) * light.sun * shade * liquid.look.y;

    // The foam: the bore's front as it arrives, the line at the edge of the
    // sheet as it runs back, and bubbles in the sheet that fade.
    var foam = 0.0;
    if sheet_cover > 0.002 {
        let cf = sample_cellular_foam(xz, p.travel, 0.6, t, cam_dist);
        let lace = smoothstep(0.2, 0.68, cf.x * 0.65 + cf.z * 0.45);
        // Only the moving front is white, and only on its lace.
        let front = exp(-pow((age - arrives) / 0.35, 2.0)) * (1.0 - under) * 0.85;
        let edge_line = (1.0 - smoothstep(0.0, 0.3, stay - age)) * (1.0 - under) * 0.5;
        let bubbles = exp(-max(age - arrives, 0.0) / 1.6) * 0.4;
        foam = clamp(max(max(front, edge_line) * (0.3 + 0.7 * lace), bubbles * lace), 0.0, 1.0)
            * sheet_cover * water_params.shore_b.x;
        // The surf's wash: in the water just before the waterline, about a
        // quarter of the paint's fade wide, a band of lace that swells as
        // each wave arrives and thins after it.
        let before = painted - line;
        let band_in = smoothstep(-0.04, 0.04, before) * (1.0 - smoothstep(0.12, 0.4, before + ragged * 0.6));
        let swell_up = 0.35 + 0.65 * exp(-max(age, 0.0) / (0.45 * period));
        let wash = band_in * swell_up * smoothstep(0.15, 0.6, cf.x * 0.7 + cf.z * 0.5) * 0.8;
        foam = max(foam, wash * water_params.shore_b.x);
        // The surf's own foam clouds ride up the swash with the sheet.
        // They thin out toward the swash's reach, so none is left lying
        // alone on the sand.
        let clouds = surf_clouds(xz, p, swell, 1.0 - 0.8 * r) * sheet_cover;
        let wisps = smoothstep(0.2, 0.85, cf.x * 0.45 + cf.y * 0.45 + cf.z * 0.35);
        foam = max(foam, clouds * (0.2 + 0.75 * wisps));
    }

    // What the strip does to the beach under it: k, how much of the sand
    // shows, and s, what is added.
    let wet_dark = 1.0 - 0.42 * clamp(wet, 0.0, 1.0);
    // One alpha passes one share of the sand for all three colours. The
    // water takes more of its red than its blue, so the share is the mean,
    // and the rest of the difference is added as the floor's colour.
    let water_k3 = through * (1.0 - fresnel);
    let water_k = dot(water_k3, vec3<f32>(1.0 / 3.0));
    let k_water = mix(1.0, water_k, sheet_cover);
    let sand = water_bed(p, liquid) * light.level * shade * wet_dark * 0.55;
    let tint = sand * (water_k3 - vec3<f32>(water_k));
    let rising = water_body_at(p, sheet_m, liquid) * (vec3<f32>(1.0) - through) * light.level * shade;
    let s_water = (rising * (1.0 - fresnel) + sky * fresnel + glitter + tint) * sheet_cover;
    let wet_gloss = ggx_spec(vec3<f32>(0.0, 1.0, 0.0), v, light.sun_dir, mix(0.35, 0.12, wet), vec3<f32>(0.03))
        * light.sun * shade * wet * (1.0 - sheet_cover) * 0.6;
    let foam_col = liquid.foam.rgb * (light.level * 0.5 + light.sun * 0.4 * max(light.sun_dir.y, 0.0)) * shade;
    var k = wet_dark * k_water * (1.0 - foam);
    var s = (s_water + wet_gloss) * (1.0 - foam) + foam_col * foam;
    // The opaque half of the paint is drawn as the sea itself, by the sea's
    // own shading at the strip's depth, so the strip and the sea beside it
    // are one water.
    //
    // A strip that lies above its lake, as Telos's does, fades on both of
    // its sides. Toward the beach the fade is the swash's band, but toward
    // the open lake it lies over real water, and there it is only the
    // strip's outer edge. Over real water the strip is therefore drawn as
    // the lake itself, at the field's depth, and its paint only sets how
    // much of it covers the lake below, so no wet sand or foam is laid on
    // open water and the strip melts into the lake.
    let above_lake = smoothstep(0.1, 0.3, in.world_position.y - body.info.x);
    let over_lake = smoothstep(0.3, 1.2, p.depth) * above_lake;
    let sea_w = smoothstep(0.55, 0.85, painted);
    let lake_w = smoothstep(0.02, 0.5, painted);
    if sea_w > 0.0 || over_lake > 0.0 {
        var at = p;
        // Never shallower than the paint, so the bed does not show where
        // the field's depth rises under the strip. The depth turns to the
        // field's over 0.3 m to 4 m of it, wider than the strip turns to the
        // lake, so the strip's shallow colour fades into the lake's slowly.
        let to_field = smoothstep(0.3, 4.0, p.depth) * above_lake + over_lake * (1.0 - above_lake);
        let at_m = max(sheet_m, mix(sheet_m, field_m, to_field));
        at.depth = at_m;
        // The swell shoals and steepens where the lake's bed rises under
        // the paint, and the water laps against that bed as against a
        // rock, which would draw a bright line of tilted water there. So a
        // strip above its lake carries no swell and no lapping. Its wind
        // waves stay.
        at.edge = mix(at.edge, -1.0, above_lake);
        at.contact = mix(at.contact, 500.0, above_lake);
        var surface = sea_surface(in, uv, dp1, dp2, duv1, duv2, at, at_m, liquid);
        // Under a strip above its lake, the field's waterline is the lake's
        // bed rising under the paint, which nobody sees. Its surf is left
        // out, and the strip's own foam marks the painted waterline.
        surface.foam = surface.foam * (1.0 - above_lake);
        let sea = sea_colour(in, at, surface, liquid, 1.0);
        k = mix(mix(k, 0.0, sea_w), 1.0 - lake_w, over_lake);
        s = mix(mix(s, sea.rgb, sea_w), sea.rgb * lake_w, over_lake);
    }
    let alpha = clamp(1.0 - k, 0.0, 1.0);
    var src = s / max(alpha, 1e-3);
    if !linear_output {
        src = encode_22(clamp(src, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    return vec4<f32>(src, alpha);
}
