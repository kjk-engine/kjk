// The height map's parallax, its shadows and its occlusion. It is split out of
// the main surface shader, `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::odyssey_bindings::{
    ENHANCED_BIT, FIGHT_CORE, LUMA, ON_TOP, VIS_ROOMS, base_sampler, base_texture, lights, params
};
@if(FITTED_LIGHTS) import kjk::odyssey_bindings::{fitted};
@if(MATERIAL_MAPS) import kjk::odyssey_bindings::{height_aux_texture, height_texture, maps};
import kjk::odyssey_shadows::{SUN_RADIUS};
import kjk::odyssey_fitted_lights::{FITTED_CELLS};
@if(FITTED_LIGHTS) import kjk::odyssey_fitted_lights::{fitted_word};
@if(HAS_HEIGHT_MAP) import kjk::odyssey_doorway::{eye_in_cell};

@if(HAS_HEIGHT_MAP) {
// A deep map crossed over many texels takes up to PARALLAX_DEEP_STEPS, so
// that no step passes over a rim's corner (one step per this many texels).
const PARALLAX_TEXELS_PER_STEP: f32 = 1.5;
const PARALLAX_DEEP_STEPS: f32 = 96.0;
// Under this cosine between the view and the surface the effect fades out,
// where the ray would cross the texture too far to stay put.
const PARALLAX_GRAZE_LOW: f32 = 0.08;
const PARALLAX_GRAZE_HIGH: f32 = 0.3;
// The same on a creature's body (`material::HIDE`). Its folds turn away from
// the eye all over, and there the slide smeared the paint into bars.
const PARALLAX_HIDE_GRAZE_LOW: f32 = 0.25;
const PARALLAX_HIDE_GRAZE_HIGH: f32 = 0.7;
const PARALLAX_SURFACE: f32 = 128.0 / 255.0;
// How far above the surface the march begins, as a share of the depth:
// the height of a raised plate up to 160 of 255.
const PARALLAX_RAISE: f32 = 0.25;
// What `parallax_steepness` counts as a wall. A wall shows the texture
// blurred by this many mips and darkened from its top to its foot.
const PARALLAX_WALL_MIP: f32 = 1.0;
const PARALLAX_WALL_AREA_MIP: f32 = 3.0;
const PARALLAX_WALL_DEEP: f32 = 0.03;
const PARALLAX_WALL_LOW: f32 = 1.0;
const PARALLAX_WALL_HIGH: f32 = 3.0;
const PARALLAX_WALL_BLUR: f32 = 4.0;
const PARALLAX_WALL_TOP: f32 = 0.55;
const PARALLAX_WALL_FLOOR: f32 = 0.2;
// How far inside a recess, from the foot of its far wall, the wall reads
// its colour when the bottom of the range lies past that wall.
const PARALLAX_WALL_FOOT_TEXELS: f32 = 3.0;
// Secant steps between the last layer above the height map and the first
// under it, so that a deep map does not show the layers as terraces.
const PARALLAX_REFINE: u32 = 3u;

// The self-shadow's march toward the light, and how steeply a raised edge
// must stand over the ray to shade it fully. An edge lower than the bias or
// nearer than the near limit (metres) casts nothing, so that the texture's
// grain does not speckle flat plates. A light this close to grazing casts
// nothing either: its march would cross the texture too far.
const PARALLAX_SHADOW_STEPS: f32 = 12.0;
const PARALLAX_SHADOW_SOFT: f32 = 6.0;
const PARALLAX_SHADOW_BIAS: f32 = 0.002;
const PARALLAX_SHADOW_NEAR: f32 = 0.015;
const PARALLAX_SHADOW_GRAZE_LOW: f32 = 0.15;
const PARALLAX_SHADOW_GRAZE_HIGH: f32 = 0.35;
// On a wall the march reads the height map this many times coarser, so
// that the rim's texel steps do not cut the shadow into teeth.
const PARALLAX_SHADOW_WALL_BLUR: f32 = 4.0;

// The depth under the surface of a height map's texel `h`, as a share of
// `maps.parallax.x`: 0 at grey 128, 1 at black, and at least -PARALLAX_RAISE.
fn height_to_depth(h: f32) -> f32 {
    return clamp((PARALLAX_SURFACE - h) / PARALLAX_SURFACE, -PARALLAX_RAISE, 1.0);
}

// Where `parallax_uv` met the height map: its UVs, its depth as a share of
// `maps.parallax.x` and the fade (in w), and the surface's UV gradients,
// normal and mip level for `parallax_shadow`. A fade of 0 marks no hit.
var<private> parallax_hit: vec4<f32>;
var<private> parallax_grad_u: vec3<f32>;
var<private> parallax_grad_v: vec3<f32>;
var<private> parallax_normal: vec3<f32>;
var<private> parallax_mip: f32;
// How much the hit lies on a steep wall of the height map (0 to 1), whose
// colour is the rim's texels stretched down it.
var<private> parallax_wall: f32;

// Where the view ray, entering the surface at `uv`, meets the height map.
// The UVs' gradients along the surface turn the ray's slant into a shift
// of UVs, so the depth is in metres whatever the texture's scale.
fn parallax_uv(
    uv: vec2<f32>,
    world: vec3<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
) -> vec2<f32> {
    if (lights.enhanced & ENHANCED_BIT) == 0u || (params.flags & ON_TOP) != 0u {
        return uv;
    }
    let to_eye = eye_in_cell() - world;
    let dist = length(to_eye);
    let face = cross(dp1, dp2);
    let face_len2 = dot(face, face);
    if face_len2 <= 1e-20 || dist <= 1e-4 {
        return uv;
    }
    let v = to_eye / dist;
    var n = face * inverseSqrt(face_len2);
    n = select(n, -n, dot(n, v) < 0.0);
    let ndotv = dot(n, v);
    var graze = smoothstep(PARALLAX_GRAZE_LOW, PARALLAX_GRAZE_HIGH, ndotv);
@if(HIDE_SURFACE) {
    if params.diffuse.w == 4.0 {
        graze = smoothstep(PARALLAX_HIDE_GRAZE_LOW, PARALLAX_HIDE_GRAZE_HIGH, ndotv);
    }
}
    let fade = (1.0 - smoothstep(maps.parallax.z, maps.parallax.w, dist)) * graze;
    if fade <= 0.001 {
        return uv;
    }
    let dp2perp = cross(n, dp2);
    let dp1perp = cross(dp1, n);
    let det = dot(dp1, dp2perp);
    if abs(det) <= 1e-20 {
        return uv;
    }
    let grad_u = (dp2perp * duv1.x + dp1perp * duv2.x) / det;
    let grad_v = (dp2perp * duv1.y + dp1perp * duv2.y) / det;
    let dims = vec2<f32>(textureDimensions(height_texture));
    // Explicit mip level from UV gradients (minor axis clamped within 2 mips of
    // major axis), avoiding 16x anisotropic fetches on every step of the height
    // and shadow marches while keeping grazing floors and walls sharp.
    let dx = duv1 * dims;
    let dy = duv2 * dims;
    let d2_max = max(dot(dx, dx), dot(dy, dy));
    let d2_min = min(dot(dx, dx), dot(dy, dy));
    let mip = max(0.5 * log2(max(max(d2_min, d2_max * 0.0625), 1e-12)), 0.0);
    let shift = -(maps.parallax.x * fade / ndotv) * vec2<f32>(dot(grad_u, v), dot(grad_v, v));
    parallax_grad_u = grad_u;
    parallax_grad_v = grad_v;
    parallax_normal = n;
    parallax_mip = mip;
@if(HAS_PACKED_HEIGHT) {
    var min_d = maps.height_bounds.x;
    var max_d = maps.height_bounds.y;
    // Conservative local [min, max] depth bracket from the 3x3 dilated extrema
    // mip pyramid (`height_aux_texture.ba`): skips empty air above recesses and
    // collapses flat plates to a single fetch without ever missing a hit.
    let half_d = 0.5 * (max_d - min_d);
    let mid_uv = uv + shift * (min_d + half_d);
    let aux_dims = vec2<f32>(textureDimensions(height_aux_texture));
    let rad_aux = abs(shift * aux_dims) * half_d;
    let mip_aux = ceil(log2(max(2.0 * max(rad_aux.x, rad_aux.y), 1.0)));
    let aux_ba = textureSampleLevel(height_aux_texture, base_sampler, mid_uv, mip_aux).ba;
    let local_min_d = height_to_depth(aux_ba.x);
    let local_max_d = height_to_depth(aux_ba.y);
    min_d = clamp(local_min_d, min_d, max_d);
    max_d = clamp(local_max_d, min_d, max_d);
} @else {
    let min_d = -PARALLAX_RAISE;
    let max_d = 1.0;
}
    let span = max(max_d - min_d, 0.0);
    let crossed = length(shift * dims) * span * exp2(-mip);
    if crossed < 0.25 {
        let hit = parallax_depth_level(uv + shift * min_d, mip);
        parallax_hit = vec4<f32>(uv + shift * hit, hit, fade);
        return parallax_hit.xy;
    }
    var ray = min_d;
    var gap = parallax_depth_level(uv + shift * ray, mip) - ray;
    if gap <= 0.0 {
        parallax_hit = vec4<f32>(uv + shift * ray, ray, fade);
        return parallax_hit.xy;
    }
    let count = u32(clamp(
        ceil(crossed / PARALLAX_TEXELS_PER_STEP),
        4.0,
        PARALLAX_DEEP_STEPS,
    ));
    let layer = span / f32(count);
    for (var i = 0u; i < count; i = i + 1u) {
        let next_ray = ray + layer;
        let next_gap = parallax_depth_level(uv + shift * next_ray, mip) - next_ray;
        if next_gap <= 0.0 {
            var above = ray;
            var above_gap = gap;
            var below = next_ray;
            var below_gap = next_gap;
            for (var k = 0u; k < PARALLAX_REFINE; k = k + 1u) {
                let mid = above + (below - above) * above_gap / max(above_gap - below_gap, 1e-5);
                let mid_gap = parallax_depth_level(uv + shift * mid, mip) - mid;
                if mid_gap > 0.0 {
                    above = mid;
                    above_gap = mid_gap;
                } else {
                    below = mid;
                    below_gap = mid_gap;
                }
            }
            let hit = above + (below - above) * above_gap / max(above_gap - below_gap, 1e-5);
            parallax_hit = vec4<f32>(uv + shift * hit, hit, fade);
            if max_d * maps.parallax.x <= PARALLAX_WALL_DEEP {
                return parallax_hit.xy;
            }
            parallax_wall = parallax_steepness(parallax_hit.xy, grad_u, grad_v, dims) * fade;
            if parallax_wall <= 0.001 {
                return parallax_hit.xy;
            }
            // A wall hit reads every texture where the ray reaches the
            // bottom of the range, which moves with each pixel, instead of
            // the rim's few texels stretched down the wall. In a recess
            // shallower than the range, that point lies past the far wall on
            // the plate beyond, so there the wall reads the recess just short
            // of its foot instead.
            let far = uv + shift;
            let toward = shift * dims;
            let back = toward * inverseSqrt(max(dot(toward, toward), 1e-8)) / dims;
            let foot = parallax_hit.xy - back * PARALLAX_WALL_FOOT_TEXELS;
            let past = smoothstep(0.0, 0.1, hit - parallax_depth_level(far, PARALLAX_WALL_MIP));
            return mix(parallax_hit.xy, mix(far, foot, past), parallax_wall);
        }
        ray = next_ray;
        gap = next_gap;
    }
    parallax_hit = vec4<f32>(uv + shift * max_d, max_d, fade);
    return parallax_hit.xy;
}

// How much `uv` lies on a wall of the height map, from 0 to 1: a slope
// steeper than PARALLAX_WALL_LOW to PARALLAX_WALL_HIGH (metres of drop per
// metre along the surface) on the map's mip PARALLAX_WALL_MIP, where the map
// averaged over PARALLAX_WALL_AREA_MIP lies deeper than PARALLAX_WALL_DEEP.
// A seam or a greeble is too narrow to sink that average, so it stays
// plate. Both read mips, which change smoothly as `uv` slides along an edge.
fn parallax_steepness(uv: vec2<f32>, grad_u: vec3<f32>, grad_v: vec3<f32>, dims: vec2<f32>) -> f32 {
    let area = parallax_depth_level(uv, PARALLAX_WALL_AREA_MIP) * maps.parallax.x;
    if area <= PARALLAX_WALL_DEEP {
        return 0.0;
    }
    let step = exp2(PARALLAX_WALL_MIP) / dims;
    let east = parallax_depth_level(uv + vec2<f32>(step.x, 0.0), PARALLAX_WALL_MIP);
    let west = parallax_depth_level(uv - vec2<f32>(step.x, 0.0), PARALLAX_WALL_MIP);
    let north = parallax_depth_level(uv + vec2<f32>(0.0, step.y), PARALLAX_WALL_MIP);
    let south = parallax_depth_level(uv - vec2<f32>(0.0, step.y), PARALLAX_WALL_MIP);
    let metres = 2.0 * step / max(vec2<f32>(length(grad_u), length(grad_v)), vec2<f32>(1e-6));
    let slope = length(vec2<f32>(east - west, north - south) * maps.parallax.x / metres);
    return smoothstep(PARALLAX_WALL_LOW, PARALLAX_WALL_HIGH, slope)
        * smoothstep(PARALLAX_WALL_DEEP, PARALLAX_WALL_DEEP + 0.02, area);
}

fn parallax_depth_level(uv: vec2<f32>, level: f32) -> f32 {
    let h = textureSampleLevel(height_texture, base_sampler, uv, level).r;
    return height_to_depth(h);
}

// The mip level of a texture of `dims` texels at the hit, blurred over
// PARALLAX_WALL_BLUR more mips. It is chosen from `parallax_uv`'s own level
// and not from the screen's derivatives, so a wall may read it in a branch
// that only some pixels of a 2x2 quad take.
fn parallax_wall_level(dims: vec2<u32>) -> f32 {
    let scale = log2(f32(max(dims.x, 1u)) / f32(max(textureDimensions(height_texture).x, 1u)));
    return max(parallax_mip + scale + view.mip_bias + PARALLAX_WALL_BLUR, 0.0);
}

// The colour of a wall hit: the texture blurred over PARALLAX_WALL_BLUR
// mips, so the rim's texels do not streak, and darker the deeper it lies.
fn parallax_wall_colour(colour: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let blurred = textureSampleLevel(base_texture, base_sampler, uv, parallax_wall_level(textureDimensions(base_texture))).rgb;
    let lit = mix(PARALLAX_WALL_TOP, PARALLAX_WALL_FLOOR, clamp(parallax_hit.z, 0.0, 1.0));
    return mix(colour, blurred * lit, parallax_wall);
}

// How much of the light from `light` reaches the point `parallax_uv` found,
// past the raised parts of the height map between it and the light: 1 in
// the open, darker where an edge stands over the ray, softer the farther
// the edge is.
fn parallax_shadow(light: vec3<f32>) -> f32 {
    return parallax_shadow_from(light, maps.parallax.y, PARALLAX_SHADOW_GRAZE_LOW, PARALLAX_SHADOW_GRAZE_HIGH, 0.0);
}

// `parallax_shadow` with its own strength, and the light's cosines to the
// surface between which the shadow fades in. A lamp just above a wall
// lights it at a slant, where its shadows are longest, so the lamps'
// shadows fade in at a lower slant than the main light's. The march's
// slant stops at PARALLAX_LAMP_RISE, so it never crosses the texture
// farther than a light at that slant would. Its darkness is figured at a
// slant of at least `soft_rise`.
// Whether any raised part of the height map can possibly shadow `parallax_hit`.
fn parallax_can_shadow() -> bool {
    if parallax_hit.w <= 0.001 || parallax_wall >= 0.999 {
        return false;
    }
@if(HAS_PACKED_HEIGHT) {
    let bias = PARALLAX_SHADOW_BIAS / maps.parallax.x;
    let layer = (parallax_hit.z + PARALLAX_RAISE) / PARALLAX_SHADOW_STEPS;
    let global_stop = parallax_hit.z - (maps.height_bounds.x + bias);
    if global_stop < layer {
        return false;
    }
    // Conservative omnidirectional local check from `height_aux_texture.b`
    // before scanning the fitted lights grid: skips flat plates on deep maps
    // (such as the Ebon Hawk hull) whose global max lies elsewhere.
    let per_metre = vec2<f32>(length(parallax_grad_u), length(parallax_grad_v));
    let aux_dims = vec2<f32>(textureDimensions(height_aux_texture));
    let max_shift_m = (maps.parallax.x * parallax_hit.w / PARALLAX_LAMP_RISE) * global_stop;
    let rad_aux = per_metre * aux_dims * max_shift_m;
    let mip_aux = ceil(log2(max(2.0 * max(rad_aux.x, rad_aux.y), 1.0)));
    let local_max_h = textureSampleLevel(height_aux_texture, base_sampler, parallax_hit.xy, mip_aux).b;
    let local_min_d = max(
        maps.height_bounds.x,
        height_to_depth(local_max_h),
    );
    if parallax_hit.z - (local_min_d + bias) < layer {
        return false;
    }
}
    return true;
}

fn parallax_shadow_from(light: vec3<f32>, power: f32, graze_low: f32, graze_high: f32, soft_rise: f32) -> f32 {
    let fade = parallax_hit.w;
    let ndotl = dot(parallax_normal, light);
    let strength = power * fade * (1.0 - parallax_wall)
        * smoothstep(graze_low, graze_high, ndotl);
    if strength <= 0.001 {
        return 1.0;
    }
    let rise = max(ndotl, PARALLAX_LAMP_RISE);
    let bias = PARALLAX_SHADOW_BIAS / maps.parallax.x;
    let near = PARALLAX_SHADOW_NEAR / maps.parallax.x;
    let reach = parallax_hit.z + PARALLAX_RAISE;
    let layer = reach / PARALLAX_SHADOW_STEPS;
    var stop_up = reach;
    let shift = (maps.parallax.x * fade / rise)
        * vec2<f32>(dot(parallax_grad_u, light), dot(parallax_grad_v, light));
@if(HAS_PACKED_HEIGHT) {
    let global_stop = parallax_hit.z - (maps.height_bounds.x + bias);
    if global_stop < layer {
        return 1.0;
    }
    stop_up = min(stop_up, global_stop);
    let aux_dims = vec2<f32>(textureDimensions(height_aux_texture));
    let half_span = shift * (0.5 * stop_up);
    let rad_aux = abs(half_span * aux_dims);
    let mip_aux = ceil(log2(max(2.0 * max(rad_aux.x, rad_aux.y), 1.0)));
    let local_max_h = textureSampleLevel(height_aux_texture, base_sampler, parallax_hit.xy + half_span, mip_aux).b;
    let local_min_d = max(
        maps.height_bounds.x,
        height_to_depth(local_max_h),
    );
    let local_stop = parallax_hit.z - (local_min_d + bias);
    if local_stop < layer {
        return 1.0;
    }
    stop_up = min(stop_up, local_stop);
}
    let shadow_mip = parallax_mip + log2(PARALLAX_SHADOW_WALL_BLUR) * parallax_wall;
    let soft = PARALLAX_SHADOW_SOFT * max(rise, soft_rise);
    let full = 1.0 / soft;
    var blocked = 0.0;
    for (var i = 1.0; i <= PARALLAX_SHADOW_STEPS; i = i + 1.0) {
        let up = layer * i;
        if up > stop_up {
            break;
        }
        let over = parallax_hit.z - up - parallax_depth_level(parallax_hit.xy + shift * up, shadow_mip);
        blocked = max(blocked, (over - bias) / max(up, near));
        if blocked >= full {
            return 1.0 - strength;
        }
    }
    let lit = 1.0 - clamp(blocked * soft, 0.0, 1.0);
    return mix(1.0, lit, strength);
}

// The lamps' shadows: the slant at which they start and are whole, and
// the least slant of their march (`parallax_shadow_from`). At most
// PARALLAX_LAMP_CAST of the lamps that give the most march; the others
// lose as much as those lose on average.
const PARALLAX_LAMP_GRAZE_LOW: f32 = 0.0;
const PARALLAX_LAMP_GRAZE_HIGH: f32 = 0.03;
const PARALLAX_LAMP_RISE: f32 = 0.12;
// A lamp's shadow darkens as a light at this slant's would, however low
// the lamp: the march's slant would make a slanting lamp's shadow faint.
const PARALLAX_LAMP_SOFT_RISE: f32 = 0.5;
const PARALLAX_LAMP_CAST: u32 = 4u;

// The share of the area's light fittings' direct light that reaches the
// point `parallax_uv` found past the height map's raised parts, from 0 to
// 1, in x; and in y 1 when any fitting reaches the point, else 0.
fn parallax_lamp_share(position: vec3<f32>, normal: vec3<f32>, room: u32) -> vec2<f32> {
@if(FITTED_LIGHTS) {
    let head = fitted[0];
    if head.x == 0u || parallax_hit.w <= 0.001 {
        return vec2<f32>(1.0, 0.0);
    }
    let frame = bitcast<vec4<f32>>(fitted[1]);
    let cell = floor((position.xz - frame.xy) * frame.z);
    if cell.x < 0.0 || cell.y < 0.0 || cell.x >= f32(head.x) || cell.y >= f32(head.y) {
        return vec2<f32>(1.0, 0.0);
    }
    let listed = fitted_word(FITTED_CELLS + u32(cell.y) * head.x + u32(cell.x));
    let count = listed & 0xfffu;
    let first = head.z + 2u * (listed >> 12u);
    var linked = vec4<u32>(0xffffffffu);
    if room < VIS_ROOMS {
        linked = fitted[2u + room];
    }
    var ways: array<vec3<f32>, 4>;
    var gives: array<f32, 4>;
    var sum = 0.0;
    for (var i = 0u; i < count; i++) {
        let place = bitcast<vec4<f32>>(fitted[first + 2u * i]);
        let away = place.xyz - position;
        if dot(away, away) >= place.w * place.w {
            continue;
        }
        let rest = fitted[first + 2u * i + 1u];
        let own = rest.w >> 24u;
        if own < VIS_ROOMS && (linked[own / 32u] & (1u << (own % 32u))) == 0u {
            continue;
        }
        let radius = bitcast<f32>(rest.y);
        if radius >= SUN_RADIUS {
            continue;
        }
        let way = unpack4x8snorm(rest.z);
        let half = place.w - radius;
        let to_light = away + way.xyz * clamp(-dot(away, way.xyz), -half, half);
        let square = dot(to_light, to_light);
        let edge = square / max(radius * radius, 1e-8);
        if edge >= 1.0 {
            continue;
        }
        let toward = to_light * inverseSqrt(max(square, 1e-8));
        let facing = max(0.0, dot(normal, toward));
        if facing <= 0.0 {
            continue;
        }
        var cone = 1.0;
        if way.w > 0.0 {
            let out = -dot(unpack4x8snorm(rest.w).xyz, toward);
            cone = 0.33 + 0.67 * smoothstep(way.w - 0.5, way.w + 0.1, out);
        }
        let window = 1.0 - edge * edge;
        let falloff = window * window / (1.0 + edge / (FIGHT_CORE * FIGHT_CORE));
        let colour = vec3<f32>(vec3<u32>(rest.x, rest.x >> 10u, rest.x >> 20u) & vec3<u32>(1023u))
            * f32(1u << (2u * (rest.x >> 30u)));
        let weight = dot(colour, LUMA) * falloff * facing * cone;
        sum = sum + weight;
        var weakest = 0u;
        for (var k = 1u; k < PARALLAX_LAMP_CAST; k++) {
            if gives[k] < gives[weakest] {
                weakest = k;
            }
        }
        if weight > gives[weakest] {
            gives[weakest] = weight;
            ways[weakest] = toward;
        }
    }
    if sum <= 1e-4 {
        return vec2<f32>(1.0, 0.0);
    }
    var traced = 0.0;
    var kept = 0.0;
    for (var k = 0u; k < PARALLAX_LAMP_CAST; k++) {
        if gives[k] <= 0.0 {
            continue;
        }
        kept = kept + gives[k] * parallax_shadow_from(ways[k], maps.height_light.y, PARALLAX_LAMP_GRAZE_LOW, PARALLAX_LAMP_GRAZE_HIGH, PARALLAX_LAMP_SOFT_RISE);
        traced = traced + gives[k];
    }
    return vec2<f32>(saturate(kept / max(traced, 1e-6)), 1.0);
} @else {
    return vec2<f32>(1.0, 0.0);
}
}

// The occlusion's march: this many ways around the point, this many
// steps along each, out to `maps.height_light.z` metres.
const PARALLAX_AO_WAYS: u32 = 8u;
const PARALLAX_AO_STEPS: u32 = 4u;
// A rise lower than this share of the map's relief (`maps.glow.y`),
// and at least PARALLAX_AO_GRAIN_LEAST metres, closes nothing, so that the
// grain of a flat plate does not darken it.
const PARALLAX_AO_GRAIN: f32 = 0.2;
const PARALLAX_AO_GRAIN_LEAST: f32 = 0.001;
// The share of the reach the highlights' occlusion looks out to.
const PARALLAX_AO_NEAR: f32 = 0.25;

// How much of the sky above the point `parallax_uv` found the height map
// leaves open, from 0 to 1: 1 on an open plate, less at the foot of a
// raised edge, in a corner and at the floor of a recess. Along each way
// the steepest rise of the map within the reach closes part of the sky,
// and a rise counts less the farther it stands. In x over the whole reach,
// which darkens a recess's whole floor; in y over its nearest
// PARALLAX_AO_NEAR, which darkens only the foot of the edges and the
// corners, for the highlights and reflections.
fn parallax_occlusion() -> vec2<f32> {
    let fade = parallax_hit.w;
    let power = maps.height_light.x * fade;
    if power <= 0.001 {
        return vec2<f32>(1.0);
    }
@if(HAS_PACKED_HEIGHT) {
    let aux_mip = max(parallax_mip - maps.height_bounds.z, 0.0);
    let baked = textureSampleLevel(height_aux_texture, base_sampler, parallax_hit.xy, aux_mip).rg;
    return mix(vec2<f32>(1.0), baked, power);
} @else {
    let reach = maps.height_light.z;
    let depth = maps.parallax.x;
    // UVs per metre along u and v.
    let per_metre = vec2<f32>(length(parallax_grad_u), length(parallax_grad_v));
    let dims = vec2<f32>(textureDimensions(height_texture));
    let here = parallax_hit.z;
    let grain = max(maps.glow.y * PARALLAX_AO_GRAIN, PARALLAX_AO_GRAIN_LEAST);
    var open = 0.0;
    var open_near = 0.0;
    for (var w = 0u; w < PARALLAX_AO_WAYS; w++) {
        let angle = (f32(w) + 0.5) * (6.2831853 / f32(PARALLAX_AO_WAYS));
        let dir = vec2<f32>(cos(angle), sin(angle)) * per_metre;
        var closed = 0.0;
        var closed_near = 0.0;
        for (var k = 1u; k <= PARALLAX_AO_STEPS; k++) {
            let t = f32(k) / f32(PARALLAX_AO_STEPS);
            let dist = reach * t * t;
            let gap = reach * 2.0 * t / f32(PARALLAX_AO_STEPS);
            let texels = max(length(dir * dims) * gap, 1.0);
            let level = max(log2(texels) - 1.0, 0.0);
            let there = parallax_depth_level(parallax_hit.xy + dir * dist, level);
            let rise = (here - there) * depth - grain;
            if rise > 0.0 {
                let slope = rise / dist;
                let sine = slope * inverseSqrt(1.0 + slope * slope);
                closed = max(closed, sine * (1.0 - t * t * 0.5));
                if t * t <= PARALLAX_AO_NEAR {
                    closed_near = max(closed_near, sine);
                }
            }
        }
        open = open + (1.0 - closed);
        open_near = open_near + (1.0 - closed_near);
    }
    let sky = open / f32(PARALLAX_AO_WAYS);
    let sky_near = open_near / f32(PARALLAX_AO_WAYS);
    return mix(vec2<f32>(1.0), vec2<f32>(sky * sky * sky, sky_near * sky_near * sky_near), power);
}
}
}
