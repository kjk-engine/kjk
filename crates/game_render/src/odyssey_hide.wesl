// A creature's hide (`HIDE_SURFACE`). It has a skin, whose sheen follows the
// skin map's roughness, and a film of water or slime over it, whose thickness
// is the normal map's alpha. The lower half of that alpha is a thin moisture
// on the skin, and the upper half is the film. The skinned meshes are the body. The rigid parts
// are the lids and the eyes, which have a light of their own.
// It is split out of the main surface shader, `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(DEPTH_PREPASS) import kjk::odyssey_doorway::{eye_in_cell, place_in_world, way_in_world};
import kjk::odyssey_helpers::{ign_noise, view_distance};
import kjk::odyssey_bindings::{ENVMAP, LUMA, PI, base_sampler, envmap_sampler, envmap_texture, params};
@if(HAS_HEIGHT_MAP) import kjk::odyssey_bindings::{height_texture};
import kjk::odyssey_brdf::{ggx_spec};
import kjk::odyssey_probes::{probe_light};
import kjk::odyssey_room_shadow::{room_light_of};
import kjk::tone::{decode_22};

const FILM_F0: f32 = 0.03;

// The numbers that make one creature's hide differ from another's
// (`kjk_game::shading_file::HideLook`, in the same order, which says what
// each one is). A mod sets them in the TXI of the creature's skin texture.
// No number that suits one creature alone belongs in this file.
struct HideLook {
    glow: vec4<f32>,
    glow_dark: vec4<f32>,
    glow_thin: vec4<f32>,
    oil: vec4<f32>,
    oil_dark: vec4<f32>,
    dark: vec4<f32>,
    mouth: vec4<f32>,
    spit: vec4<f32>,
    pores: vec4<f32>,
    pore_depth: vec4<f32>,
    pore_place: vec4<f32>,
    soft: vec4<f32>,
    sharp: vec4<f32>,
    mirror: vec4<f32>,
    rough: vec4<f32>,
    crease: vec4<f32>,
    crease_paint: vec4<f32>,
    lid_crease: vec4<f32>,
    squeeze: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(94) var<uniform> hide_look: HideLook;

// The thickness of the film at this fragment, from 0 (dry) to 1.
var<private> hide_film: f32;
// The thin moisture on the skin, from 0 to 1.
var<private> hide_damp: f32;
// How much of the lamp and the room the folds let in, on the skin and on the
// film, and the film's roughness here.
// How dark the skin is painted here, from 0 to 1 (`HideLook::dark`).
var<private> hide_dark: f32;
// The colour of the skin here, as bright as grey.
var<private> hide_hue: vec3<f32>;
var<private> hide_open: f32;
var<private> hide_film_open: f32;
var<private> hide_film_rough: f32;
// The spread of the normals inside this pixel, of the wrinkles and the pores.
var<private> hide_spread: f32;
// How much of a drop of spit is at this place in the mouth.
var<private> hide_drops: f32;
// The place on the resting body, in metres.
var<private> hide_rest: vec3<f32>;
var<private> hide_pore_spread: f32;

// Whether this mesh is the body (`material::HIDE`) and not a rigid part
// (`material::HIDE_PART`).
fn on_body() -> bool {
    return params.diffuse.w == 4.0;
}

fn lobe(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32) -> f32 {
    return PI * ggx_spec(n, v, l, roughness, vec3<f32>(FILM_F0)).g;
}

fn mirror(owner: u32, way: vec3<f32>, level: f32) -> vec3<f32> {
    let there = probe_light(owner, way);
    if there.w < 0.5 {
        return vec3<f32>(level);
    }
    return decode_22(there.rgb);
}

fn fresnel(c: f32, roughness: f32) -> f32 {
    return FILM_F0 + (max(1.0 - roughness, FILM_F0) - FILM_F0) * pow(1.0 - saturate(c), 5.0);
}

// --- The body

fn hide_film_of(wet: f32) -> f32 {
    return saturate(2.0 * wet - 1.0);
}

fn hide_damp_of(wet: f32) -> f32 {
    return saturate(2.0 * wet);
}

// Water darkens what it covers and deepens its colour.
fn hide_soaked(colour: vec3<f32>) -> vec3<f32> {
    return pow(max(colour, vec3<f32>(0.0)), vec3<f32>(1.0 + 0.30 * hide_film)) * (1.0 - 0.08 * hide_film);
}

// A squeezed fold presses its water out.
fn hide_squeezed(film: f32, squeeze: f32) -> f32 {
    return saturate(film + 1.2 * film * max(squeeze, 0.0));
}

// The surface of the film, which lies flatter than the skin where it is thick.
fn film_normal(n: vec3<f32>, geom: vec3<f32>) -> vec3<f32> {
    // Water fills the pores and lies over the wrinkles in one piece.
    return normalize(mix(hide_bare, hide_soft, 0.35 + 0.55 * hide_film));
}

// The roughness that a surface shows when its normals vary by `spread` within
// a pixel (Tokuyoshi and Kaplanyan, 2019). A glint smaller than a pixel turns
// into a wider and weaker one, and does not blink when the camera moves.
fn hide_widened(roughness: f32, spread: f32) -> f32 {
    let a = roughness * roughness;
    return sqrt(sqrt(saturate(a * a + min(5.0 * spread, 0.40))));
}

fn hide_roughness(roughness: f32, n1: vec3<f32>, n2: vec3<f32>) -> f32 {
    return clamp(hide_widened(roughness, 0.25 * (dot(n1, n1) + dot(n2, n2))), 0.16, 1.0);
}

// How much the wrinkles vary that the smaller mips have averaged away: the
// average of unit normals grows shorter as they spread.
fn hide_lost_spread(texel: vec3<f32>) -> f32 {
    let long = clamp(length(texel * 2.0 - vec3<f32>(1.0)), 0.4, 1.0);
    return max((1.0 - long) / long - 0.006, 0.0);
}

// Readies what the hide mirrors. `cavity` is how open the place is, without
// its pores. The folds round a crease block the lamp and the room, so its
// floor stays quiet. Slime stands on top of what it covers and is not blocked.
fn hide_ready_shine(n: vec3<f32>, geom: vec3<f32>, cavity: f32, roughness: f32) -> f32 {
    let quiet = mix(0.12, 1.0, smoothstep(0.55, 0.92, cavity));
    hide_open = quiet;
    hide_film_open = mix(quiet, 1.0, hide_film * hide_film);
    let film_n = film_normal(n, geom);
    hide_film_rough = hide_roughness(sqrt(sqrt(pow(mix(hide_look.rough.z, hide_look.rough.w, hide_film), 4.0) + hide_spread)), dpdx(film_n), dpdy(film_n));
    // A pore is dull inside, and the skin between the pores is smooth.
    let pored = saturate(roughness + hide_look.pores.z * (1.0 - hide_pore));
    return hide_roughness(hide_widened(pored, hide_spread + hide_pore_spread), dpdx(n), dpdy(n));
}

// How much light reaches the floor of a crease that is deeper than it is wide.
// `cavity` is how open the place is. The skin on both sides lends the floor its
// own colour, so red fades last. Slime fills a crease, and wet flesh stays bright.
fn hide_shut(cavity: f32) -> vec3<f32> {
    let shut = (1.0 - smoothstep(0.10, 0.62, cavity)) * (1.0 - hide_film);
    return pow(vec3<f32>(mix(1.0, hide_look.crease.w, shut)), hide_look.crease.xyz);
}

// Light from the room that comes out through thin skin.
fn hide_glow(owner: u32, geom: vec3<f32>, v: vec3<f32>, thin: f32) -> vec3<f32> {
    let behind = mirror(owner, -geom, 0.0) + mirror(owner, vec3<f32>(0.0, 1.0, 0.0), 0.0) * 0.6;
    if !on_body() {
        return thin * thin * behind * hide_look.glow.rgb * (0.55 + 0.9 * pow(1.0 - saturate(dot(geom, v)), 2.0));
    }
    let blood = mix(hide_look.glow.rgb, hide_look.glow_thin.rgb, smoothstep(0.32, 0.62, thin));
    return hide_dark * behind * hide_look.glow_dark.rgb + thin * thin * behind * blood * (0.55 + 0.9 * pow(1.0 - saturate(dot(geom, v)), 2.0));
}

// --- The lids and the eyes, wet all over

const LID_FILM_ROUGH: f32 = 0.17;

fn lid_wet(roughness: f32) -> f32 {
    return 1.0 - smoothstep(0.24, 0.52, roughness);
}

fn lid_top(x: f32) -> f32 {
    return x / (1.0 + 0.8 * x);
}

// What a lid or an eye mirrors from one light.
fn lid_shine(n: vec3<f32>, geom: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32) -> f32 {
    let wet = lid_wet(roughness);
    let film_n = normalize(mix(n, geom, 0.2 * wet));
    return lid_top(lobe(n, v, l, max(roughness, 0.3)) + wet * lobe(film_n, v, l, LID_FILM_ROUGH + 0.08));
}

// What they mirror of their room.
fn lid_room_shine(owner: u32, n: vec3<f32>, geom: vec3<f32>, v: vec3<f32>, level: vec3<f32>, roughness: f32, open: f32) -> vec3<f32> {
    let source = room_light_of(owner);
    let wet = lid_wet(roughness);
    let film_n = normalize(mix(n, geom, 0.2 * wet));
    let way = reflect(-v, film_n);
    let shown = open * open * smoothstep(-0.1, 0.35, dot(way, geom));
    let lit = smoothstep(0.0, 0.3, dot(geom, source.xyz));
    let bulb = mirror(owner, source.xyz, dot(level, LUMA));
    let wide = clamp(sqrt(roughness * roughness + 0.12 * source.w * source.w), 0.2, 1.0);
    let glint = lobe(n, v, source.xyz, wide) + wet * 1.3 * lobe(film_n, v, source.xyz, LID_FILM_ROUGH + 0.05);
    let around = mirror(owner, way, dot(level, LUMA)) * fresnel(dot(film_n, v), mix(max(roughness, 0.55), LID_FILM_ROUGH, wet));
    return shown * (1.15 * lit * bulb * lid_top(glint) + 1.1 * (0.35 + 0.65 * wet) * around);
}

// --- Light as skin takes it


// The normal that light leaves the hide by, without the small wrinkles.
var<private> hide_soft: vec3<f32>;
// The normal of the large shape, without the wrinkles narrower than
// `hide_look.soft.y` metres.
var<private> hide_broad: vec3<f32>;

// The mip level at which a texel of the normal map is as wide as the light's
// reach. `metres` is the width of a texel at level 0, and `level` is the level
// that the screen asks for.
fn hide_soft_level(metres: f32, level: f32) -> f32 {
    return max(level, log2(max(hide_look.soft.x * 2.5 / max(metres, 1e-6), 1.0)));
}

// --- The pores: a scanned hide that repeats in the body's own space

// What the light in the skin leaves of the paint's fine contrast here, as a
// factor on the paint.
var<private> hide_paint: vec3<f32> = vec3<f32>(1.0);

// The normal of the skin before the pores.
var<private> hide_bare: vec3<f32>;

// How open the pores are here, from 0 (the floor of a crease) to 1.
var<private> hide_pore: f32;

fn hide_hash(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.1031);
    q += dot(q, q.zyx + 31.32);
    return fract((q.x + q.y) * q.z);
}

// Soft noise from 0 to 1, one lump for each unit of `p`.
fn hide_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let e = vec2<f32>(0.0, 1.0);
    let a = mix(vec4<f32>(hide_hash(i), hide_hash(i + e.xyx), hide_hash(i + e.xxy), hide_hash(i + e.xyy)),
        vec4<f32>(hide_hash(i + e.yxx), hide_hash(i + e.yyx), hide_hash(i + e.yxy), hide_hash(i + e.yyy)), u.x);
    let b = mix(a.xz, a.yw, u.y);
    return mix(b.x, b.y, u.z);
}

@if(HAS_HEIGHT_MAP) {
// The normal with the pores in it. `rest` is the place on the body at rest, in
// metres. A creature's height map holds the pores: G and B are the slopes, and
// A is how open the place is. Its smaller mips are level, so the pores fade
// out from afar.
fn hide_pores(n: vec3<f32>, at_rest: vec3<f32>, dp1: vec3<f32>, dp2: vec3<f32>, dr1: vec3<f32>, dr2: vec3<f32>, sharp: f32, wet: f32) -> vec3<f32> {
    hide_rest = at_rest;
    // The sharpest mip blinks where a pore is about as wide as a pixel.
    let bias = sharp * 4.1;
    let face = abs(normalize(cross(dr1, dr2) + vec3<f32>(1e-12)));
    var w = face * face * face * face;
    w /= w.x + w.y + w.z;
    let s = 1.0 / max(hide_look.pores.x, 0.01);
    // Hide is never even. The pores crowd in one place and spread in the next,
    // and they are deep here and nearly gone there.
    let bend = vec3<f32>(hide_noise(at_rest * 11.0), hide_noise(at_rest * 11.0 + 17.3), hide_noise(at_rest * 11.0 + 41.9)) - 0.5;
    let rest = at_rest + bend * hide_look.pore_place.y;
    // The fine noise breaks the lines, or they close into cells.
    let depth = mix(hide_look.pore_depth.x, hide_look.pore_depth.y, smoothstep(0.25, 0.75, 0.6 * hide_noise(at_rest * 9.0 + 5.0) + 0.4 * hide_noise(at_rest * 31.0)))
        * mix(hide_look.pore_depth.z, hide_look.pore_depth.w, smoothstep(0.30, 0.62, hide_noise(at_rest * 95.0 + 3.0)));
    // Each side has its own offset, so that no side repeats another.
    let x = textureSampleGrad(height_texture, base_sampler, rest.yz * s, dr1.yz * s * bias, dr2.yz * s * bias);
    let y = textureSampleGrad(height_texture, base_sampler, rest.xz * s + 0.37, dr1.xz * s * bias, dr2.xz * s * bias);
    let z = textureSampleGrad(height_texture, base_sampler, rest.xy * s + 0.71, dr1.xy * s * bias, dr2.xy * s * bias);
    let gx = (x.gb * 255.0 - 128.0) / 127.5 * w.x;
    let gy = (y.gb * 255.0 - 128.0) / 127.5 * w.y;
    let gz = (z.gb * 255.0 - 128.0) / 127.5 * w.z;
    hide_pore = mix(1.0, dot(vec3<f32>(x.a, y.a, z.a), w), min(depth, 1.0));
    // Seen at a slant, round pores look like short hairs, so they fade there.
    let slant = length(cross(dr1, dr2)) / max(max(dot(dr1, dr1), dot(dr2, dr2)), 1e-20);
    let faced = mix(0.05, 1.0, smoothstep(0.25, 0.75, slant));
    hide_pore = mix(1.0, hide_pore, faced);
    // The pores are 2 to 14 texels wide, so the first four mips lose them.
    let texels = s * bias * f32(textureDimensions(height_texture, 0).x);
    let lost = saturate(0.125 * log2(max(max(dot(dr1, dr1), dot(dr2, dr2)) * texels * texels, 1.0)));
    hide_pore_spread = 0.045 * hide_look.pores.y * hide_look.pores.y * lost;
    let slope = vec3<f32>(gy.x + gz.x, gx.x + gz.y, gx.y + gy.y) * (hide_look.pores.y * depth * faced);
    // From the slope at rest to the slope on the posed body, over the screen.
    let c1 = cross(dp2, n);
    let c2 = cross(n, dp1);
    let det = dot(dp1, c1);
    if abs(det) <= 1e-20 {
        return n;
    }
    let grad = (c1 * dot(slope, dr1) + c2 * dot(slope, dr2)) / det;
    let steep = length(grad);
    return normalize(n - grad * ((1.0 - 0.8 * wet) * min(steep, 1.2) / max(steep, 1e-6)));
}
}

fn hide_cosines(n: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    return mix(vec3<f32>(dot(hide_soft, l)), vec3<f32>(dot(hide_bare, l)), hide_look.sharp.xyz) + hide_look.pore_place.x * dot(n - hide_bare, l);
}

// How much of the light from `l` gets past the creature's own brows, jowls and rolls,
// from the depths on the screen. Light leaks through the edge of a shadow on
// skin, red the furthest.
fn hide_own_shadow(position: vec3<f32>, geom: vec3<f32>, l: vec3<f32>, pixel: vec2<f32>) -> vec3<f32> {
@if(DEPTH_PREPASS) {
    let away = distance(eye_in_cell(), position);
    let facing = dot(geom, l);
    // Skin that has just turned away from the lamp still takes a little light.
    if facing < -0.5 || away > 25.0 {
        return vec3<f32>(1.0);
    }
    // Another pattern each frame, which the anti-aliasing averages.
    let frame = f32(globals.frame_count % 64u);
    let noise = fract(ign_noise(pixel, 0.0) + 0.618034 * frame);
    // A ray that skims the skin starts further off it, or it meets the skin by
    // chance and leaves dots.
    let skim = 1.0 - saturate(facing);
    let start = position + geom * (0.006 + 0.0015 * away + 0.022 * skim * skim);
    // The lamp has a width, so the edge of its shadow is soft.
    let side = normalize(cross(l, vec3<f32>(0.31, 0.89, 0.33)));
    let across = cross(l, side);
    let turn = 6.2832 * fract(ign_noise(pixel, 1.0) + 0.754878 * frame);
    let from_clip = view.clip_from_world * vec4<f32>(place_in_world(start), 1.0);
    let corner = view.main_pass_viewport.xy;
    let size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
    let last = vec2<i32>(corner + size) - vec2<i32>(1);
    // Eight rays, spread evenly over the lamp and over the length of a step. One
    // ray for each pixel leaves a pattern of dots in the soft edge.
    var sum = 0.0;
    for (var ray = 0u; ray < 8u; ray++) {
        let part = f32(ray) * 0.125;
        let angle = turn + 6.2832 * part;
        let lamp = l + (side * cos(angle) + across * sin(angle)) * (0.035 * sqrt(part + 0.0625));
        let way_clip = view.clip_from_world * vec4<f32>(way_in_world(lamp), 0.0);
        let offset = fract(noise + part);
        var clear = 1.0;
        for (var i = 0u; i < 16u; i++) {
            // The steps grow, so that a wrinkle and a jowl both find their shadow.
            let s = (f32(i) + 0.5 + 0.5 * offset) / 16.0;
            let clip = from_clip + way_clip * (0.75 * s * s);
            if clip.w <= 1e-4 {
                break;
            }
            let ndc = clip.xyz / clip.w;
            if abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 {
                break;
            }
            let at = clamp(vec2<i32>(corner + vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * size), vec2<i32>(corner), last);
            let there = textureLoad(depth_prepass_texture, at, 0i);
            if there <= ndc.z {
                continue;
            }
            let under = view_distance(ndc.z) - view_distance(there);
            let bias = 0.005 + 0.025 * s;
            if under > bias && under < 0.55 {
                clear = min(clear, 1.0 - smoothstep(bias, bias * 4.0, under) * (1.0 - smoothstep(0.35, 0.55, under)));
            }
        }
        sum += clear;
    }
    // Spit on the lip and the tongue catches a little of the lamp past the lips.
    var kept = mix(sum * 0.125, 1.0, 0.75 * hide_mouth());
    kept = mix(kept, 1.0, smoothstep(18.0, 25.0, away));
    return pow(vec3<f32>(kept), vec3<f32>(0.75, 0.9, 1.1));
} @else {
    return vec3<f32>(1.0);
}
}

// Where the wet red flesh inside the mouth is: the lower lip and the tongue.
fn hide_mouth() -> f32 {
    return smoothstep(hide_look.mouth.x, hide_look.mouth.y, hide_hue.r) * smoothstep(0.80, 1.0, hide_film);
}

fn hide_lobe(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32, f0: f32) -> f32 {
    return PI * ggx_spec(n, v, l, roughness, vec3<f32>(f0)).g;
}

// The oil on raised skin: broad, soft and low. It follows the large shape, and
// the pores break it up.
// (`hide_look.mirror.y`). The moisture (`.z`) has a smooth surface of its own
// that lies over the creases.
fn damp_rough() -> f32 {
    return mix(hide_look.rough.x, hide_look.rough.y, hide_damp);
}

fn damp_amount() -> f32 {
    return hide_damp * (1.0 - hide_film) * mix(hide_open, 1.0, 0.75) * (1.0 - 0.35 * hide_dark);
}

fn sheen_normal(n: vec3<f32>, geom: vec3<f32>) -> vec3<f32> {
    return normalize(mix(hide_broad, n, 0.28));
}

fn sheen_rough(roughness: f32) -> f32 {
    return clamp(roughness - 0.02, 0.54, 1.0);
}

// What the oil in the hide leaves of a mirrored light, on the pale skin and on
// the dark. Slime mirrors the light as it is.
fn hide_shine_tint() -> vec3<f32> {
    let oil = mix(hide_look.oil.rgb, hide_look.oil_dark.rgb, hide_dark);
    // The oil takes on the colour of the skin under it, or it looks like chalk.
    return mix(oil * mix(vec3<f32>(1.0), hide_hue, 1.0 - 0.80 * hide_dark), vec3<f32>(1.0), hide_film);
}

fn sheen_amount() -> f32 {
    return mix(hide_open, 1.0, 0.20) * mix(0.50, 1.0, hide_pore) * (1.0 - hide_film) * (1.0 - 0.35 * hide_dark);
}

// What the hide mirrors from one light: its own oil, and water over it.
fn hide_mirror_lamp(n: vec3<f32>, geom: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32) -> f32 {
    let mouth = hide_mouth();
    // Spit pools on the tongue and the lip, and its rounded edge turns some of
    // its surface to the light from any side.
    let spit = normalize(film_normal(n, geom) + normalize(v + l) * (hide_look.spit.z * mouth));
    let water = hide_film * mix(hide_film_open, 6.0, mouth) * hide_lobe(spit, v, l, max(hide_film_rough, 0.27 * mouth), hide_look.mirror.w);
    // The brightest glints on the slime give way a little, or they flash as he moves.
    let calm = water / (1.0 + 0.45 * water);
    let moist = damp_amount() * hide_lobe(hide_broad, v, l, damp_rough(), hide_look.mirror.z);
    let sheen = sheen_amount() * hide_lobe(sheen_normal(n, geom), v, l, sheen_rough(roughness), hide_look.mirror.y);
    return 0.85 * hide_open * hide_lobe(n, v, l, roughness, hide_look.mirror.x) * (1.0 - 0.5 * hide_film) + sheen / (1.0 + 0.5 * sheen) + calm + moist / (1.0 + 1.1 * moist);
}

// What the spit in the mouth mirrors. The lips keep the lamps off the tongue, and
// it faces away from them. So the spit takes its light from the strongest side
// of the room, as the eyes do. Its beads turn some of the surface that way.
fn hide_spit(owner: u32, n: vec3<f32>, v: vec3<f32>, flat: vec3<f32>, wet: f32, spit_n: vec3<f32>, rough: f32) -> vec3<f32> {
    let source = room_light_of(owner);
    let level = dot(flat, LUMA);
    let bulb = mirror(owner, source.xyz, level);
    let glint = lobe(spit_n, v, source.xyz, rough);
    let around = mirror(owner, reflect(-v, spit_n), level) * fresnel(dot(spit_n, v), rough);
    // The film between the drops is dull, so the drops stand out.
    let pool = mix(0.12, 2.5, hide_drops);
    return wet * (hide_look.spit.x * pool * bulb * glint / (1.0 + 0.3 * glint) + hide_look.spit.y * around);
}

// One round drop in each cell of `p`: how far its surface tilts to each side,
// and how much of a drop is here, from 0 to 1.
fn hide_drop(p: vec3<f32>) -> vec4<f32> {
    let cell = floor(p);
    let at = 0.35 + 0.30 * vec3<f32>(hide_hash(cell + 3.1), hide_hash(cell + 11.7), hide_hash(cell + 29.3));
    let size = 0.20 + 0.15 * hide_hash(cell + 47.9);
    let away = (fract(p) - at) / size;
    let there = step(0.30, hide_hash(cell + 71.3)) * (1.0 - smoothstep(0.55, 1.0, length(away)));
    return vec4<f32>(away, there);
}

// The surface of the spit: a soft film with round drops of two sizes on it.
fn hide_spit_normal(owner: u32, n: vec3<f32>, v: vec3<f32>) -> vec3<f32> {
    let toward = normalize(v + room_light_of(owner).xyz);
    let bend = vec3<f32>(hide_noise(hide_rest * 35.0), hide_noise(hide_rest * 35.0 + 31.7), hide_noise(hide_rest * 35.0 + 67.1)) - 0.5;
    let p = hide_rest + bend * 0.010;
    let big = hide_drop(p * 30.0);
    let small = hide_drop(p * 66.0 + 0.5);
    hide_drops = saturate(big.w + 0.8 * small.w);
    return seen_normal(normalize(0.7 * n + 0.8 * toward + 0.35 * bend + 0.6 * big.w * big.xyz + 0.5 * small.w * small.xyz), v);
}

// How much of an even light a rough surface mirrors (Karis, 2014).
fn even_mirror(f0: f32, roughness: f32, nv: f32) -> f32 {
    let r = roughness * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a + r.zw;
    return f0 * ab.x + ab.y;
}

// The room in `way`, as bright from each side as the light probes say.
fn hide_room(owner: u32, way: vec3<f32>, flat: vec3<f32>, roughness: f32) -> vec3<f32> {
    let probe = probe_light(owner, way);
    let level = select(flat, decode_22(probe.rgb), probe.w > 0.5);
    if (params.flags & ENVMAP) == 0u {
        return level;
    }
    let lookup = vec3<f32>(way.x, -way.z, way.y);
    let most = f32(textureNumLevels(envmap_texture)) - 1.0;
    let sharp = decode_22(textureSampleLevel(envmap_texture, envmap_sampler, lookup, min(roughness * most, most - 1.0)).rgb);
    let wide = decode_22(textureSampleLevel(envmap_texture, envmap_sampler, lookup, most - 1.0).rgb);
    return level * clamp(sharp / max(wide, vec3<f32>(0.01)), vec3<f32>(0.4), vec3<f32>(2.0));
}

// A wrinkle that tilts away from the eye is not really seen. Its normal turns
// back, or it would mirror the whole room as a flat bright shard.
fn seen_normal(n: vec3<f32>, v: vec3<f32>) -> vec3<f32> {
    return normalize(n + v * max(0.22 - dot(n, v), 0.0));
}

fn hide_mirror_room(owner: u32, n: vec3<f32>, geom: vec3<f32>, v: vec3<f32>, flat: vec3<f32>, roughness: f32, open: f32) -> vec3<f32> {
    let skin_n = seen_normal(n, v);
    let way = reflect(-v, skin_n);
    let over = smoothstep(-0.3, 0.3, dot(way, geom));
    let skin = hide_room(owner, way, flat, roughness) * even_mirror(hide_look.mirror.x, roughness, saturate(dot(skin_n, v))) * (over * open * hide_open);
    let sheen = hide_room(owner, reflect(-v, sheen_normal(n, geom)), flat, 0.6) * even_mirror(hide_look.mirror.y, 0.6, saturate(dot(sheen_normal(n, geom), v))) * (0.35 * open * sheen_amount());
    let damp_n = seen_normal(hide_broad, v);
    let damp_way = reflect(-v, damp_n);
    let damp = hide_room(owner, damp_way, flat, damp_rough()) * even_mirror(hide_look.mirror.z, damp_rough(), saturate(dot(damp_n, v))) * (0.6 * open * damp_amount() * smoothstep(-0.3, 0.3, dot(damp_way, geom)));
    let film_n = seen_normal(film_normal(n, geom), v);
    let film_way = reflect(-v, film_n);
    let wet = hide_room(owner, film_way, flat, hide_film_rough) * even_mirror(hide_look.mirror.w, hide_film_rough, saturate(dot(film_n, v)));
    let spit_n = hide_spit_normal(owner, geom, v);
    let spit_rough = hide_roughness(0.13, dpdx(spit_n), dpdy(spit_n));
    let spit = hide_spit(owner, geom, v, flat, hide_mouth(), spit_n, spit_rough);
    return spit + (skin * (1.0 - 0.5 * hide_film) + sheen + damp) * hide_shine_tint() + wet * (smoothstep(0.2, 0.7, open) * hide_film * hide_film_open * smoothstep(-0.3, 0.3, dot(film_way, geom)));
}
