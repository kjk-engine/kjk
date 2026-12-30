// Real-time human skin shading: light that spreads in the skin with a reach of
// its own for red, green and blue, light that shines through thin parts,
// tileable organic pore/micro-relief with LEADR/Toksvig roughness-fourth variance,
// energy-conserving F0 = 0.028 dual-lobe specular (primary epidermis + sebum oil)
// that recesses keep out, warm probe shadow fill, and directional-light-gated
// grazing peach-fuzz sheen.
//
// Split out of `odyssey.wesl` and imported under `@if(HAS_PAINT_COAT)`.

@if(HAS_PAINT_COAT) import kjk::odyssey_bindings::{
    LUMA, PBR_SPEC_CAP, PI, face_wrinkles, maps, water_spectrum_sampler, wrinkle_texture
};
@if(HAS_PAINT_COAT) import kjk::odyssey_eye::{film_mirror};
@if(HAS_PAINT_COAT) import kjk::odyssey_helpers::{safe_normalize};
@if(HAS_PAINT_COAT) import kjk::odyssey_material_maps::{tangent_rejected};
@if(HAS_PAINT_COAT) import kjk::tone::{decode_22, encode_22};

@if(HAS_PAINT_COAT) {
// Per-fragment skin mask (`0` on eyes/teeth/brows/hair/non-skin, `0..1` on skin).
// Tracked independently of `skin_sss` so `skin_sss = 0, skin_sheen > 0` still behaves as skin.
var<private> skin_mask: f32;
// Per-fragment skin subsurface scattering (x) and grazing peach-fuzz sheen (y).
var<private> skin_params: vec2<f32>;
// Screen-space surface curvature scale clamped to `0.80..1.25` (computed in uniform control flow).
var<private> skin_curv: f32;
// Softened normal for subsurface diffuse light: light scatters beneath pores
// while dual-lobe GGX specular keeps crisp micro-perturbed `shade_normal`.
var<private> skin_diffuse_n: vec3<f32>;
// Macro `_n` normal saved BEFORE micro-pore perturbation, used for grazing peach-fuzz
// sheen so silhouette rims follow sculpted anatomy instead of sparkling at pore frequency.
var<private> skin_macro_n: vec3<f32>;
// Dual-lobe sebum oil specular parameters: x = oil roughness, y = mix weight (`0..=0.5`).
var<private> skin_oil: vec2<f32>;
// How thin the body is here (`skin_thin`), from 0 to 1: ears, nostrils, fingers.
var<private> skin_thin: f32;
// The mesh's own normal, which says where a highlight is behind the surface.
var<private> skin_geom_n: vec3<f32>;
// The light at this place, as stored values, whatever stands in its way.
var<private> skin_lamps: vec3<f32>;
// How open a recess is to a mirrored light, from 0 to 1 (`skin_mirror_open`).
var<private> skin_open: f32;

// A film of water on the skin, as on teeth and gums (`skin_film`): x how much of
// it there is, y how large a lamp's mirror image in it is, z how soft that
// image's edge is, both in radians.
var<private> skin_film: vec3<f32>;
// The film's own surface. Water fills the small dents of what it lies on.
var<private> skin_film_n: vec3<f32>;

// How much light a wet tooth mirrors straight back: its water and the enamel
// under it.
const SKIN_FILM_F0: f32 = 0.055;

// Human epidermis / sebum dielectric base reflectance (IOR ~ 1.40).
const SKIN_F0: vec3<f32> = vec3<f32>(0.028);

// Some light turns back in the outermost dead cells and never takes the colour
// of the skin. In polarised photographs of a face it is nearly half of all the
// light that keeps the lamp's colour. It spreads wider than a mirror image, so
// only a part of it counts here.
const SKIN_SHALLOW: f32 = 1.4;

struct SkinMicroOut {
    normal: vec3<f32>,
    roughness: f32,
    cavity: f32,
}

// Perturbs `macro_n` with tileable organic pore/micro-relief slopes using the same cotangent
// tangent frame as `odyssey_material_maps.wesl`, widens roughness in roughness-fourth
// space by the LEADR mip variance stored in `micro_texel.a`, and applies gentle pore AO.
fn skin_apply_micro(
    geom_n: vec3<f32>,
    macro_n: vec3<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    micro_texel: vec4<f32>,
    strength: f32,
    roughness: f32,
    cavity: f32,
) -> SkinMicroOut {
    var out_n = macro_n;
    if strength > 0.001 {
        // Scale-invariant cotangent frame matching `compute_shading_normal`:
        // normalize derivative scale before cross products so close-up portrait
        // zoom never drops `tangent`/`bitangent` below the degeneracy cutoff.
        let dp_scale2 = max(dot(dp1, dp1), dot(dp2, dp2));
        let duv_scale2 = max(dot(duv1, duv1), dot(duv2, duv2));
        if dp_scale2 <= 1e-24 || duv_scale2 <= 1e-24 {
            tangent_rejected = 2u;
        } else {
            let inv_dp = inverseSqrt(dp_scale2);
            let inv_duv = inverseSqrt(duv_scale2);
            let dp1_n = dp1 * inv_dp;
            let dp2_n = dp2 * inv_dp;
            let duv1_n = duv1 * inv_duv;
            let duv2_n = duv2 * inv_duv;
            // Exact cotangent frame convention from `compute_shading_normal`:
            // WGSL `dpdy` increases downward, so reverse both cross products.
            let dp2perp = cross(geom_n, dp2_n);
            let dp1perp = cross(dp1_n, geom_n);
            let tangent = dp2perp * duv1_n.x + dp1perp * duv2_n.x;
            let bitangent = dp2perp * duv1_n.y + dp1perp * duv2_n.y;
            let max_len2 = max(dot(tangent, tangent), dot(bitangent, bitangent));
            if max_len2 > 1e-12 {
                tangent_rejected = max(tangent_rejected, 1u);
                let inv_max = inverseSqrt(max_len2);
                let slope = (micro_texel.xy * 2.0 - vec2<f32>(1.0)) * strength;
                out_n = safe_normalize(
                    macro_n - (tangent * slope.x + bitangent * slope.y) * inv_max,
                    macro_n,
                );
            } else {
                tangent_rejected = 2u;
            }
        }
    }
    // LEADR / Toksvig roughness widening in roughness-fourth space:
    // r' = (r^4 + 2 * sigma^2)^(1/4). Decodes 1.5x encoding from `skin_micro.rs`.
    let variance = (micro_texel.a / 1.5) * (strength * strength);
    let r2 = roughness * roughness;
    let r4 = r2 * r2;
    let out_rough = clamp(pow(max(r4 + 2.0 * variance, 1e-4), 0.25), 0.08, 1.0);
    let out_cavity = cavity * mix(1.0, micro_texel.b, clamp(strength * 0.25, 0.0, 0.30));
    return SkinMicroOut(out_n, out_rough, out_cavity);
}

// The slopes, the relief's occlusion and the variance of two samples of the
// micro-relief (`skin_micro_twice`). `near` is the ordinary sample. `far` is one
// at another scale, turned by `MICRO_TURN`. Their sum repeats nowhere that the
// eye would find. `share` is how much of `far` is used, and at 0 the result is
// `near` alone.
const MICRO_TURN: vec2<f32> = vec2<f32>(0.7986, 0.6018);
const MICRO_SCALE: f32 = 0.37;

fn skin_micro_place(at: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        MICRO_TURN.x * at.x - MICRO_TURN.y * at.y,
        MICRO_TURN.y * at.x + MICRO_TURN.x * at.y,
    ) * MICRO_SCALE;
}

fn skin_micro_twice(near: vec4<f32>, far: vec4<f32>, share: f32) -> vec4<f32> {
    let a = near.xy * 2.0 - vec2<f32>(1.0);
    let b = far.xy * 2.0 - vec2<f32>(1.0);
    let turned = vec2<f32>(
        MICRO_TURN.x * b.x + MICRO_TURN.y * b.y,
        MICRO_TURN.x * b.y - MICRO_TURN.y * b.x,
    );
    // The two together are as rough as the first alone.
    let both = vec4<f32>((a * 0.76 + turned * 0.65) * 0.5 + vec2<f32>(0.5), 0.58 * near.zw + 0.42 * far.zw);
    return mix(near, both, share);
}

// How deep each channel of the wrinkles' picture is at `u` across the face of
// body `owner`. The character's left side has the larger `u`.
fn skin_wrinkled(owner: u32, u: f32) -> vec4<f32> {
    if owner >= 1024u {
        return vec4<f32>(0.0);
    }
    let brows = unpack4x8unorm(face_wrinkles[owner].x);
    let below = unpack4x8unorm(face_wrinkles[owner].y);
    let left = smoothstep(0.46, 0.54, u);
    return mix(vec4<f32>(brows.yw, below.yw), vec4<f32>(brows.xz, below.xz), left);
}

// The colour of the light that gets in between lips that nearly touch. Most of
// it has come back from the lips, so it is warm.
const MOUTH_WARM: vec3<f32> = vec3<f32>(1.08, 0.94, 0.86);

// The share of the light that reaches a wet tooth or gum in the mouth of the
// face `owner`. Lips that are nearly closed keep most of it out
// (`face_rig::wrinkles`).
fn skin_mouth_light(owner: u32) -> f32 {
    if owner >= 1024u {
        return 1.0;
    }
    return 1.0 - unpack2x16unorm(face_wrinkles[owner].z).x;
}

// Above this height of a head's texture, the red of the wrinkles' picture
// holds the lines on the forehead. Below it, red above the middle says how much
// blood shows in the skin.
const WRINKLE_BROWS: f32 = 0.62;

// How many metres high each channel of the wrinkles' picture stands at `uv`,
// from black to white, on a face whose movements are `deep`. The folds of a
// smile have a depth of their own.
fn skin_wrinkles_high(deep: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {
    let brows = step(WRINKLE_BROWS, uv.y);
    return deep * vec4<f32>(maps.kind_a.x * brows, maps.kind_a.x, maps.kind_a.w, maps.kind_a.w);
}

// How much blood shows at `uv`: x its share, and y how much of that a smile
// has brought. A smile presses the cheeks up, and they turn red and tight.
fn skin_blood(deep: vec4<f32>, uv: vec2<f32>, duv1: vec2<f32>, duv2: vec2<f32>) -> vec2<f32> {
    if maps.kind_b.x <= 0.0 || uv.y >= WRINKLE_BROWS {
        return vec2<f32>(0.0);
    }
    let here = clamp(2.0 * textureSampleGrad(wrinkle_texture, water_spectrum_sampler, uv, duv1, duv2).r - 1.0, 0.0, 1.0);
    let smile = max(deep.z, deep.w);
    return vec2<f32>(here * maps.kind_b.x * (0.33 + 0.67 * smile), here * smile);
}

// The wrinkles at `uv`, `high` as `skin_wrinkles_high` gives it: xyz what they
// take from the normal, and w how far down in a furrow the skin lies, from 0 to
// 1. The slope comes from the picture's heights a texel, or half a pixel, to
// each side.
fn skin_wrinkle_slope(
    high: vec4<f32>,
    n: vec3<f32>,
    uv: vec2<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
) -> vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(wrinkle_texture));
    let reach = max(texel, 0.5 * max(abs(duv1), abs(duv2)));
    let x0 = dot(high, textureSampleGrad(wrinkle_texture, water_spectrum_sampler, uv - vec2<f32>(reach.x, 0.0), duv1, duv2));
    let x1 = dot(high, textureSampleGrad(wrinkle_texture, water_spectrum_sampler, uv + vec2<f32>(reach.x, 0.0), duv1, duv2));
    let y0 = dot(high, textureSampleGrad(wrinkle_texture, water_spectrum_sampler, uv - vec2<f32>(0.0, reach.y), duv1, duv2));
    let y1 = dot(high, textureSampleGrad(wrinkle_texture, water_spectrum_sampler, uv + vec2<f32>(0.0, reach.y), duv1, duv2));
    let rise = vec2<f32>(x1 - x0, y1 - y0) / (2.0 * reach);
    // The slope along the surface, from the slope along the picture.
    let side1 = cross(dp2, n);
    let side2 = cross(n, dp1);
    let area = dot(dp1, side1);
    if abs(area) < 1e-18 {
        return vec4<f32>(0.0);
    }
    let slope = (dot(rise, duv1) * side1 + dot(rise, duv2) * side2) / area;
    let steep = length(slope);
    // Black lies 0.6 mm below the skin at rest where the wrinkles have their
    // usual depth (`WRINKLE_RELIEF` is 1.2 mm).
    let down = clamp((dot(high, vec4<f32>(0.5)) - 0.25 * (x0 + x1 + y0 + y1)) / 0.0006, 0.0, 1.0);
    return vec4<f32>(slope * min(1.0, 1.2 / max(steep, 1e-4)), down);
}

// How much of a mirrored light the pores and the furrows between the cells of
// the skin leave, by the cavity of the skin there. Light that has spread in the
// skin comes out of a furrow too, but a mirror image does not. In scans of
// faces, the shine differs about 5 times as much as the colour does.
fn skin_fine_open(cavity: f32) -> f32 {
    let c = min(cavity * 1.05, 1.0);
    let c2 = c * c;
    return c2 * c2 * c;
}

// How open a recess of cavity `cavity` is to a light mirrored toward the eye.
// A smooth surface mirrors one way only, so a recess hides its highlight sooner.
fn skin_mirror_open(ndotv: f32, cavity: f32, roughness: f32) -> f32 {
    return clamp(pow(ndotv + cavity, exp2(-16.0 * roughness - 1.0)) - 1.0 + cavity, 0.0, 1.0);
}

// `x` as skin takes light from an angle whose cosine it is. Away from the edge
// of the light it is the cosine itself. Within `reach` of the edge the light
// spreads past it, and none is won or lost much.
fn skin_soft(x: vec3<f32>, reach: vec3<f32>) -> vec3<f32> {
    let w = max(reach, vec3<f32>(1e-3));
    let spread = (x + w) * (x + w) / (4.0 * w);
    return select(select(spread, x, x >= w), vec3<f32>(0.0), x <= -w);
}

// How far past the light's edge red, green and blue light reach in skin with
// `skin_sss` at 1.
const SKIN_REACH: vec3<f32> = vec3<f32>(0.66, 0.29, 0.135);

// How many texels wide the normal map is where red light reads it. On a head one
// of these texels is about 1 mm.
const SKIN_BROAD: f32 = 512.0;

// Whether the skin takes any of a light toward `l` that it faces away from.
fn skin_reached(l: vec3<f32>) -> bool {
    return dot(skin_diffuse_n, l) > -SKIN_REACH.r * skin_params.x * skin_curv || skin_thin > 0.02;
}

// Where the shadow of a light toward `l` is looked for, on skin that faces away
// from it. The light that shines through an ear has reached the ear's far side,
// so the ear itself does not keep it out, and the head behind the ear does.
fn skin_shadow_from(position: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    return position + l * (0.022 * skin_thin * smoothstep(0.0, 0.3, -dot(skin_geom_n, l)));
}

// How much further red and green light spread into a shadow than blue light.
const SHADOW_SPREADS: vec3<f32> = vec3<f32>(1.3, 0.35, 0.0);
// How much light gets around a shadow's edge in a wet tooth or gum.
const FILM_PASSED: vec3<f32> = vec3<f32>(0.68, 0.62, 0.56);

// What a shadow that keeps `kept` of a light leaves of it. Light spreads in
// skin, so the soft edge of a shadow is red. Teeth and gums take light from the
// lit places beside them, so the shadow of a lip on them is weak and warm.
fn skin_shaded(kept: f32) -> vec3<f32> {
    let edge = pow(vec3<f32>(max(kept, 1e-4)), vec3<f32>(1.0) / (vec3<f32>(1.0) + SHADOW_SPREADS * skin_params.x));
    return mix(edge, vec3<f32>(1.0), FILM_PASSED * skin_film.x);
}

// How much of a light toward `l` the skin takes, as red, green and blue. Red
// light travels the furthest in skin, about 3 times as far as green and 6 times
// as far as blue. So it reaches the furthest past the light's edge, and it
// blurs the small relief that green and blue still show.
fn skin_diffuse_weight(
    n: vec3<f32>,
    l: vec3<f32>,
    v: vec3<f32>,
    wrap_base: f32,
    sss: f32,
    curv: f32,
) -> vec3<f32> {
    let smooth_facing = dot(n, l);
    let fine_facing = dot(skin_macro_n, l);
    let facing = mix(vec3<f32>(smooth_facing), vec3<f32>(fine_facing), vec3<f32>(0.0, 0.40, 0.62) * min(sss * 1.8, 1.0));
    let reach = SKIN_REACH * (sss * curv * (1.0 + 0.6 * skin_thin));
    var taken = skin_soft(facing, reach);
    if wrap_base > 0.0 {
        taken = vec3<f32>(wrap_base) + (1.0 - wrap_base) * taken;
    }
    // A thin part glows when the light is behind it. Skin takes most of the
    // green and the blue out of what passes through it.
    if skin_thin > 0.004 {
        let behind = max(-dot(skin_geom_n, l), 0.0);
        let into_eye = max(dot(v, -normalize(l + skin_geom_n * 0.35)), 0.0);
        let into_eye2 = into_eye * into_eye;
        let glow = skin_thin * skin_thin * (0.24 * behind + 0.48 * into_eye2 * into_eye2) * min(sss * 1.8, 1.0);
        taken = taken + glow * vec3<f32>(1.0, 0.42, 0.24);
    }
    return taken;
}

// The share `taken` of a lamp's light as red, green and blue, for a sum of
// stored values. The games multiply their lights as stored values, and the step
// to real light then raises the sum to the power of 2.2. This keeps the
// brightness that this gives, and takes the power away from the differences
// between the colours. Without it, all shade on skin is red.
fn skin_stored(taken: vec3<f32>) -> vec3<f32> {
    let grey = max(dot(taken, LUMA), 1e-4);
    return grey * encode_22(max(taken, vec3<f32>(0.0)) / grey);
}

// Single dielectric GGX microfacet lobe at `SKIN_F0 = 0.028` (including NdotL).
fn skin_ggx_lobe(ndotv: f32, ndotl: f32, ndoth: f32, omv5: f32, roughness: f32) -> vec3<f32> {
    let a = roughness * roughness;
    let a2 = max(a * a, 1e-4);
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * denom * denom);
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let omk = 1.0 - k;
    let vis = 0.25 / max((ndotv * omk + k) * (ndotl * omk + k), 1e-4);
    let fresnel = SKIN_F0 + (vec3<f32>(1.0) - SKIN_F0) * omv5;
    return min((d * vis * ndotl) * fresnel, vec3<f32>(PBR_SPEC_CAP));
}

// Energy-conserving dual-lobe skin specular (`F0 = 0.028`):
// convex combination of the broader epidermal lobe and tighter sebum oil lobe.
fn skin_dual_lobe_spec(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    primary_rough: f32,
    oil_rough: f32,
    oil_mix: f32,
) -> vec3<f32> {
    let ndotl = max(dot(n, l), 0.0);
    if ndotl <= 1e-4 {
        return vec3<f32>(0.0);
    }
    let ndotv = max(dot(n, v), 1e-4);
    let h_raw = v + l;
    let h_len2 = dot(h_raw, h_raw);
    if h_len2 <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let h = h_raw * inverseSqrt(h_len2);
    let ndoth = max(dot(n, h), 0.0);
    let vdoth = max(dot(v, h), 0.0);
    let omv = max(1.0 - vdoth, 0.0);
    let omv2 = omv * omv;
    let omv5 = omv2 * omv2 * omv;

    // A pore's wall may face a light that the skin around it faces away from.
    // The skin then hides that light, as it does inside a nostril or a mouth.
    let over_horizon = clamp(1.0 + 4.0 * dot(skin_geom_n, l), 0.0, 1.0);
    let open = skin_open * over_horizon * over_horizon;
    // Moist skin, such as the lips, is smoother and has less loose surface.
    let shallow = mix(1.0, SKIN_SHALLOW, smoothstep(0.36, 0.44, primary_rough));
    let primary = skin_ggx_lobe(ndotv, ndotl, ndoth, omv5, primary_rough) * shallow;
    if oil_mix <= 0.001 {
        return primary * open;
    }
    let oil = skin_ggx_lobe(ndotv, ndotl, ndoth, omv5, oil_rough);
    return mix(primary, oil, oil_mix) * open;
}

// How much of this is skin and not a wet tooth or gum, from 0 to 1.
fn skin_dry() -> f32 {
    return skin_mask * (1.0 - min(skin_film.x, 1.0));
}

// The light of a lamp of stored strength `strength`, as a mirror of it in skin
// needs it. Skin that faces the lamp gives back `decode_22(strength)` times its
// own colour. A surface that spreads its light evenly does that when the light
// on it is pi times as strong.
fn skin_lamp(strength: vec3<f32>) -> vec3<f32> {
    return PI * decode_22(strength);
}

// How much of the light comes through the wings of the nose and the walls
// of the ear into a recess that no lamp reaches. In photographs, the inside of a
// nostril is a dark red brown with 3 to 50 percent of the light of the skin
// around it, and never black.
const THROUGH_WALLS: vec3<f32> = vec3<f32>(0.095, 0.050, 0.037);

fn skin_through_walls(own: vec3<f32>, cavity: f32) -> vec3<f32> {
    let deep = skin_dry() * (1.0 - smoothstep(0.05, 0.30, cavity));
    return decode_22(own) * decode_22(min(skin_lamps, vec3<f32>(1.2))) * THROUGH_WALLS * deep;
}

// The light that the teeth and the lower lip throw on the underside of the upper
// lip, as a stored value. Without it a black band lies above the teeth in a smile.
// Lips are told from other skin by their colour, which has little green, and by
// how thin they are. The colour alone also finds red skin below a jaw, and all
// of a dark skin. `thin` is the green of the skin's `_rm` map. Lips have about
// 0.16 there and a jaw has 0. A skin without such a map has only its colour.
const FROM_TEETH: f32 = 0.30;

fn skin_from_teeth(own: vec3<f32>, open: f32, thin: f32) -> f32 {
    let lip = skin_dry() * (1.0 - smoothstep(0.64, 0.73, own.g / max(own.r, 1e-3))) * smoothstep(0.02, 0.10, thin);
    return FROM_TEETH * lip * open * smoothstep(0.25, 0.95, -skin_geom_n.y);
}

// The colour `lit` that the skin gives back, as a stored value. The tone curve of
// the picture makes dark colours stronger, so shaded skin would turn orange. In
// photographs, a face has about as strong a colour in the shade as in the light.
fn skin_calm(lit: vec3<f32>) -> vec3<f32> {
    let grey = dot(lit, LUMA);
    let calm = mix(lit, vec3<f32>(grey), 0.20 * (1.0 - smoothstep(0.22, 0.62, grey)) * skin_dry());
    // The tone curve also turns bright skin yellow, because it holds back red before green.
    return calm * mix(vec3<f32>(1.0), vec3<f32>(1.0, 0.982, 1.0), smoothstep(0.35, 0.75, grey) * skin_dry());
}

// The lamps' mirror images in the skin's film of water, over the light `under`
// that the skin itself mirrors.
fn skin_film_spec(under: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    let over_horizon = clamp(1.0 + 4.0 * dot(skin_geom_n, l), 0.0, 1.0);
    let lamp = film_mirror(skin_film_n, v, l, SKIN_FILM_F0, skin_film.y, skin_film.z);
    return under * (1.0 - 0.5 * skin_film.x) + vec3<f32>(lamp * skin_film.x * skin_open * over_horizon * over_horizon);
}

// Warm hemoglobin shadow-side tint for probe-lit interiors so shadow faces stay alive
// instead of collapsing to cool grey clay.
fn skin_warm_probe_fill(probe_col: vec3<f32>, sss: f32) -> vec3<f32> {
    let shadow_factor = clamp(1.0 - dot(probe_col, LUMA), 0.0, 1.0);
    let warm = vec3<f32>(1.12, 0.94, 0.86);
    return probe_col * mix(vec3<f32>(1.0), warm, shadow_factor * sss * 0.22);
}

// How much of its surroundings a rough surface mirrors, by how directly it is
// seen. This is Karis' fit of the usual table for rough reflections.
fn rough_edge_mirror(f0: vec3<f32>, roughness: f32, ndotv: f32) -> vec3<f32> {
    let r = roughness * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * ndotv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a + r.zw;
    return f0 * ab.x + max(ab.y, 0.0);
}

// Grazing velvet peach-fuzz sheen evaluated on macro `_n` (never tiled micro-normal)
// and gated by directional lighting so unlit shadow rooms never glow.
fn skin_grazing_sheen(
    macro_n: vec3<f32>,
    view_dir: vec3<f32>,
    base_rgb: vec3<f32>,
    lit_est: vec3<f32>,
    direct_lit: vec3<f32>,
    cavity: f32,
    sheen: f32,
) -> vec3<f32> {
    let direct_luma = dot(max(direct_lit, vec3<f32>(0.0)), LUMA);
    let dir_gate = smoothstep(0.04, 0.30, direct_luma);
    if dir_gate <= 0.001 {
        return vec3<f32>(0.0);
    }
    let ndotv = max(dot(macro_n, view_dir), 0.0);
    let rim_f = pow(1.0 - ndotv, 4.0) * sheen * cavity * dir_gate;
    let fuzz_col = mix(vec3<f32>(1.0), decode_22(base_rgb), 0.35);
    return lit_est * fuzz_col * (rim_f * 0.12);
}
}
