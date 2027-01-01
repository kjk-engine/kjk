// The fine surface of garments and weapons (`kjk_game::fine_surface`): the
// threads of cloth, the grain of leather, and the fine scratches of paint and
// metal. Four small pictures repeat over the surface at their real size, and
// the alpha of the texture's `_rm` map says which of them each dot has.
//
// Cloth also has a reflection of its own here. Its loose fibres catch the
// light at a grazing look and give a soft shine in the colour of the cloth, in
// place of the highlight that paint and leather have.
//
// `odyssey.wesl` imports this under `@if(FINE_SURFACE)`.

@if(FINE_SURFACE) import kjk::odyssey_bindings::{
    PBR_SPEC_CAP, base_sampler, base_texture, fine_texture, maps, water_spectrum_sampler
};
@if(FINE_SURFACE) import kjk::odyssey_helpers::{safe_normalize};
@if(FINE_SURFACE) import kjk::odyssey_material_maps::{tangent_rejected};
@if(FINE_SURFACE) import kjk::tone::{decode_22};

@if(FINE_SURFACE) {
// The cloth of this dot: xyz the colour of its soft shine times how strong it
// is, linear, and w how much of the dot is cloth.
var<private> cloth: vec4<f32>;
// The normal without the threads, which the soft shine at an outline follows.
var<private> cloth_n: vec3<f32>;

struct Fine {
    normal: vec3<f32>,
    roughness: f32,
    // What the stored colour is multiplied by.
    light: f32,
    // How much light reaches the dot, which is less inside a gap.
    open: f32,
}

// The alpha of the `_rm` map as a place between the four materials
// (`fine_surface::Family::alpha`): 0 paint and metal, 1 leather, 2 fine cloth
// and 3 coarse cloth. Block compression moves an alpha by up to 19 of 255, or
// 0.22 here, and a texel at a border lies between two of them.
fn fine_place(alpha: f32) -> f32 {
    return (1.0 - alpha) * 3.0;
}

// How much of a dot is paint, which can have a clear coat.
fn fine_painted(alpha: f32, metal: f32) -> f32 {
    return (1.0 - smoothstep(0.30, 0.46, fine_place(alpha))) * (1.0 - smoothstep(0.2, 0.6, metal));
}

// The panel gaps, slots and screws of a garment (`MaterialLook::fine_gaps`).
struct Gap {
    // How steep the surface is along the texture.
    slope: vec2<f32>,
    // How much of the dot is the dark ground of a gap.
    dark: f32,
}

// How high the surface is at the distance `d` from the edge of a gap, in
// metres. A small bevel lies on both sides of the edge, and a steep wall goes
// down from it.
fn gap_height(d: f32) -> f32 {
    return -GAP_BEVEL * clamp(GAP_WIDE - d, 0.0, 2.0 * GAP_WIDE) - GAP_STEEP * clamp(-GAP_WIDE - d, 0.0, GAP_WALL);
}

// Draws the gaps near a dot from the distances in the texture's alpha. A
// distance changes evenly from texel to texel, so its zero line is sharp
// between them, while a drawn line is as soft as a texel is wide. The slope is
// the mean over the width of a pixel, so a far gap does not flicker.
fn fine_gap(uv: vec2<f32>, duv1: vec2<f32>, duv2: vec2<f32>) -> Gap {
    let size = vec2<f32>(textureDimensions(base_texture));
    // x lies at the left below, y at the right below, z at the right above and
    // w at the left above.
    let near = textureGather(3, base_texture, base_sampler, uv);
    // The card finds the four texels with steps of 1/256 texel. Without the small
    // addition it takes the next four a little too early, and the edge frays.
    let part = fract(uv * size - vec2<f32>(0.5 - 1.0 / 512.0));
    let above = mix(near.w, near.z, part.x);
    let below = mix(near.x, near.y, part.x);
    let d = (mix(above, below, part.y) - 0.5) * maps.kind_a.w;
    let way = vec2<f32>(mix(near.z - near.w, near.y - near.x, part.y), below - above);
    let long = length(way);
    var out = Gap(vec2<f32>(0.0), 0.0);
    // How many metres of distance a pixel covers.
    let across = way * size * maps.kind_a.w;
    let wide = max(abs(dot(across, duv1)) + abs(dot(across, duv2)), 1e-5);
    let fade = 1.0 - smoothstep(0.003, 0.007, wide);
    if fade <= 0.0 {
        return out;
    }
    if long > 0.01 {
        let steep = (gap_height(d + 0.5 * wide) - gap_height(d - 0.5 * wide)) / wide;
        out.slope = way * (steep * fade / long);
    }
    // Light reaches the middle of a wide slot, but not the ground at its walls.
    let lit = 1.0 - 0.6 * smoothstep(0.0010, 0.0028, -d);
    out.dark = clamp(0.5 - (d + GAP_DARK) / max(wide, 0.0004), 0.0, 1.0) * min(1.0, 0.0024 / wide) * fade * lit;
    return out;
}

// Lays the threads, the grain or the scratches of the dot over `macro_n` and
// sets what its cloth reflects. `colour` is the stored colour of the texture.
// What is smaller than a pixel is lost from the slopes of the pictures' smaller
// levels. Their alpha holds how much was lost, and it makes the dot rougher by
// as much, so nothing far away turns glossy or flickers.
fn fine_surface(
    alpha: f32,
    uv: vec2<f32>,
    geom_n: vec3<f32>,
    macro_n: vec3<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    roughness: f32,
    colour: vec3<f32>,
) -> Fine {
    let place = fine_place(alpha);
    let family = clamp(i32(place + 0.5), 0, 3);
    // At a border the relief fades out before the next material begins.
    let share = 1.0 - smoothstep(0.30, 0.46, abs(place - f32(family)));
    let repeats = maps.kind_b[family] * vec2<f32>(1.0, maps.kind_a.x);
    let texel = textureSampleGrad(fine_texture, water_spectrum_sampler, uv * repeats, family, duv1 * repeats, duv2 * repeats);
    let steep = maps.kind_c[family] * share;

    cloth_n = macro_n;
    let soft = smoothstep(1.35, 1.75, place);
    // Fibres are lighter than the dye they carry. The stored colour is about
    // the square root of the linear one, and the shine lies between the two.
    cloth = vec4<f32>(mix(decode_22(colour), colour, 0.5) * (maps.kind_a.y * soft), soft);

    var out: Fine;
    out.normal = macro_n;
    var gap = Gap(vec2<f32>(0.0), 0.0);
    if maps.kind_a.w > 0.0 {
        // In cloth it is the edge of a seam, which is shallow.
        gap = fine_gap(uv, duv1, duv2);
        gap.slope = gap.slope * mix(1.0, 0.5, soft);
        gap.dark = gap.dark * mix(0.42, 0.2, soft);
    }
    // The same axes along the texture as `compute_shading_normal`.
    let dp_scale2 = max(dot(dp1, dp1), dot(dp2, dp2));
    let duv_scale2 = max(dot(duv1, duv1), dot(duv2, duv2));
    if dp_scale2 > 1e-24 && duv_scale2 > 1e-24 {
        let inv_dp = inverseSqrt(dp_scale2);
        let inv_duv = inverseSqrt(duv_scale2);
        let dp2perp = cross(geom_n, dp2 * inv_dp);
        let dp1perp = cross(dp1 * inv_dp, geom_n);
        let tangent = dp2perp * (duv1.x * inv_duv) + dp1perp * (duv2.x * inv_duv);
        let bitangent = dp2perp * (duv1.y * inv_duv) + dp1perp * (duv2.y * inv_duv);
        let max_len2 = max(dot(tangent, tangent), dot(bitangent, bitangent));
        if max_len2 > 1e-12 {
            tangent_rejected = max(tangent_rejected, 1u);
            let slope = ((texel.xy * 2.0 - vec2<f32>(1.0)) * steep + gap.slope) * inverseSqrt(max_len2);
            out.normal = safe_normalize(macro_n - (tangent * slope.x + bitangent * slope.y), macro_n);
        }
    }
    let r2 = roughness * roughness;
    let lost = texel.a * steep * steep;
    let dull = select(0.0, (texel.b - 0.5) * 0.24 * maps.kind_a.z, family == 0);
    out.roughness = clamp(sqrt(sqrt(r2 * r2 + lost)) + dull * share, 0.05, 1.0);
    out.roughness = mix(out.roughness, 0.9, gap.dark);
    out.light = (1.0 + (texel.b - 0.5) * 2.0 * maps.kind_d[family] * share) * (1.0 - 0.85 * gap.dark);
    out.open = 1.0 - gap.dark;
    return out;
}

// The highlight of a light on cloth, with the cosine of the light: the
// distribution of Estevez and Kulla for loose fibres of roughness 0.5, whose
// peak is at a grazing look, with the visibility of Neubelt.
fn cloth_spec(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    let ndotl = dot(n, l);
    let h_raw = v + l;
    let h_len2 = dot(h_raw, h_raw);
    if ndotl <= 1e-4 || h_len2 <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let ndotv = max(dot(n, v), 1e-3);
    let ndoth = dot(n, h_raw);
    let sin2 = max(1.0 - ndoth * ndoth / h_len2, 0.0);
    let vis = 0.25 / max(ndotl + ndotv - ndotl * ndotv, 1e-3);
    return min(cloth.rgb * (CLOTH_LIGHTS * sin2 * sin2 * vis * ndotl), vec3<f32>(PBR_SPEC_CAP));
}

// The soft shine that cloth takes from the light around it. `lit` is the light
// that reaches it, linear.
fn cloth_around(v: vec3<f32>, lit: vec3<f32>, open: f32) -> vec3<f32> {
    let away = 1.0 - clamp(dot(cloth_n, v), 0.0, 1.0);
    return cloth.rgb * lit * (open * (CLOTH_FACING + CLOTH_EDGE * away * away * away));
}

// The bevel at the edge of a gap: how far it goes to both sides of the edge, in
// metres, and how steep it is. Then how wide the wall below it is, and how
// steep. All of it has to end 0.6 mm inside the gap, because a distance is
// cut off there when the middle of a narrow gap lies between two texels. The
// dark ground begins a little before that.
const GAP_WIDE: f32 = 0.00035;
const GAP_BEVEL: f32 = 0.9;
const GAP_WALL: f32 = 0.00025;
const GAP_STEEP: f32 = 2.5;
const GAP_DARK: f32 = 0.00045;

// How strong the shine of the lights is, and that of the light around: where
// the cloth faces the camera, and what is added at its outline.
const CLOTH_LIGHTS: f32 = 2.2;
const CLOTH_FACING: f32 = 0.03;
const CLOTH_EDGE: f32 = 1.05;
}
