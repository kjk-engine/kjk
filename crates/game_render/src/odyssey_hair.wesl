// Hair on cards, brows and lashes (`material_maps::SurfaceKind::Hair`).
//
// A strand mirrors light in a cone around itself, so its highlight depends on
// the strand's direction and not on the card's normal. Three parts of the
// light reach the eye. Some is mirrored off the strand's outside and keeps the
// lamp's colour. Some goes in, is mirrored at the back and comes out in the
// hair's colour, shifted toward the tip. Some passes through and lights the
// hair's edge from behind. The card's normal still says which side of the head
// the hair is on.
//
// The mesh's tangent holds the strands' direction from root to tip in xyz (the
// way the texture's v runs), and in w the side its u runs to
// (`surface_frames::strand_tangents`).
//
// `odyssey.wesl` imports this under `@if(HAIR_SURFACE)`.

@if(HAIR_SURFACE) import kjk::odyssey_bindings::{LUMA, PI, maps};
@if(HAIR_SURFACE) import kjk::odyssey_helpers::{safe_normalize};

@if(HAIR_SURFACE) {
// `maps.kind_a`: x how far the highlight is shifted along the strand, y how
// strong the highlights are, z how strong the light passing through is, w how
// much the strands differ from one another.
// `maps.kind_b`: xyz the colour the hair is multiplied by, w 0, or the hair's
// mean brightness in the texture, which `xyz` then takes the place of.
// `maps.kind_c`: x how dark the roots are, y how rough the strands are (the
// `_rm` map's red multiplies it, and a red of a half leaves it as it is), z 1
// when the normal map holds the strands' direction, w how dark the hair's
// inside is.

// The strand's direction from root to tip, and the way the hair faces.
var<private> hair_along: vec3<f32>;
var<private> hair_n: vec3<f32>;
// The hair's own colour as linear light, at its strongest channel 1.
var<private> hair_tint: vec3<f32>;
// How much of the light that goes into a strand comes out again, where mid
// brown hair gives 1. Black hair keeps most of it, and fair hair very little.
var<private> hair_clear: f32;
// The strand's own number, from -1 to 1, and its roughness.
var<private> hair_strand: f32;
var<private> hair_rough: f32;
// How open the hair is here to light, from 0 (deep inside) to 1.
var<private> hair_open: f32;

// A bell curve of width `width` whose area is 1.
fn bell(x: f32, width: f32) -> f32 {
    let t = x / width;
    return exp(-0.5 * t * t) / (width * 2.5066);
}

// How much of the light around it hair mirrors off its outside, and how much
// comes back out of it in its own colour.
const HAIR_SKY: f32 = 0.022;
const HAIR_SKY_TINTED: f32 = 0.15;

// How much weaker the dark inside, the dark roots and the differences between
// the strands are in fair hair.
const FAIR_INSIDE: f32 = 0.55;
const FAIR_ROOT: f32 = 0.5;
const FAIR_VARY: f32 = 0.4;

// The stored colour of the hair at a texel: `stored` in the hair's own colour,
// darker at the root and inside, and a little different on each strand. `rm`
// is the `_rm` map: roughness, the strand's number, how open the hair is, and
// how far along the strand from its root (0) to its tip (1).
fn hair_look(stored: vec3<f32>, rm: vec4<f32>) -> vec3<f32> {
    let bright = dot(stored, LUMA);
    let recoloured = min(maps.kind_b.xyz * (bright / max(maps.kind_b.w, 1e-3)), vec3<f32>(1.0));
    var colour = select(stored * maps.kind_b.xyz, recoloured, maps.kind_b.w > 0.0);
    // Fair strands let light through, so the gaps between them, their roots and
    // the differences between them are less dark than in dark hair.
    let own = select(colour, maps.kind_b.xyz, maps.kind_b.w > 0.0);
    let fair = smoothstep(0.18, 0.55, dot(own, LUMA));
    hair_strand = (rm.g * 2.0 - 1.0) * maps.kind_a.w * (1.0 - FAIR_VARY * fair);
    hair_rough = clamp(rm.r * 2.0 * maps.kind_c.y, 0.1, 1.0);
    hair_open = mix(1.0, rm.b, maps.kind_c.w * (1.0 - FAIR_INSIDE * fair));
    // The strands differ in brightness, and the lighter ones are warmer.
    colour = colour * (vec3<f32>(1.0) + hair_strand * vec3<f32>(0.17, 0.15, 0.12));
    let root = 1.0 - smoothstep(0.0, 0.55, rm.a);
    colour = colour * (1.0 - maps.kind_c.x * (1.0 - FAIR_ROOT * fair) * root);
    let linear = pow(max(colour, vec3<f32>(0.0)), vec3<f32>(2.2));
    let most = max(max(linear.r, linear.g), max(linear.b, 1e-3));
    hair_tint = linear / most;
    hair_clear = clamp(sqrt(most * 22.0), 0.12, 1.5);
    // Light that reaches the inside has passed through other strands, so the
    // inside is deeper in colour and never plain black.
    let inside = (1.0 - hair_open) * (vec3<f32>(1.25) - 0.75 * hair_tint);
    return colour * exp(-1.1 * inside);
}

// Sets the strand's direction. `along` is the mesh's tangent, and `flow` the
// normal map's texel, whose red and green hold the direction in the texture
// where `hair_flow` is set.
fn hair_direct(n: vec3<f32>, along: vec4<f32>, flow: vec2<f32>) {
    let down = safe_normalize(along.xyz, vec3<f32>(0.0, -1.0, 0.0));
    hair_n = n;
    hair_along = down;
    if maps.kind_c.z > 0.5 {
        let right = safe_normalize(cross(down, n), vec3<f32>(1.0, 0.0, 0.0)) * along.w;
        let way = flow * 2.0 - vec2<f32>(1.0);
        if dot(way, way) > 0.02 {
            hair_along = safe_normalize(right * way.x + down * way.y, down);
        }
    }
}

// How much of a light toward `l` the hair takes, as linear light. Hair is lit
// across its strands, and light that is thrown on inside it carries around the
// head. Where less light arrives, it has passed through more hair, so it is
// deeper in colour.
fn kind_diffuse_weight(l: vec3<f32>) -> vec3<f32> {
    let facing = dot(hair_n, l);
    let wrapped = clamp((facing + 0.42) / 1.42, 0.0, 1.0);
    let along = dot(hair_along, l);
    let across = sqrt(max(1.0 - along * along, 0.0));
    let taken = wrapped * wrapped * mix(1.0, across, 0.55) * 1.12;
    return pow(vec3<f32>(taken), vec3<f32>(1.35) - 0.35 * hair_tint);
}

// The share of a shadowed light that still reaches the hair. Most of what shades
// hair is more hair, which is no wall: the light goes around the strands and
// through them. A shadow with none of it is flat black.
const HAIR_PASSED: f32 = 0.22;

// What a shadow that keeps `kept` of a light leaves of it, as linear light. The
// light that gets past the strands takes their colour. Lashes and brows are a
// single thin row, and what shades them is the head, so their `hair_through`
// is near 0.
fn hair_shaded(kept: f32) -> vec3<f32> {
    let passed = HAIR_PASSED * min(maps.kind_a.z, 1.0) * (vec3<f32>(0.35) + 0.65 * hair_tint);
    return mix(passed, vec3<f32>(1.0), kept);
}

// What the hair mirrors and lets through of a lamp toward `l`, for each unit
// of its light.
fn hair_spec(v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    let along_l = dot(hair_along, l);
    let along_v = dot(hair_along, v);
    let sum = along_l + along_v;
    let across_l = l - hair_along * along_l;
    let across_v = v - hair_along * along_v;
    let turn = dot(across_l, across_v)
        / max(sqrt(dot(across_l, across_l) * dot(across_v, across_v)), 1e-4);
    // cos(phi / 2): 1 with the lamp behind the camera, 0 with it behind the hair.
    let near_side = sqrt(clamp(0.5 + 0.5 * turn, 0.0, 1.0));
    let facing = dot(hair_n, l);
    // The head itself stands between a lamp behind it and the hair in front.
    let lit = smoothstep(-0.18, 0.35, facing);
    let not_blocked = smoothstep(-0.62, -0.02, facing);

    let width = 0.10 + 0.30 * hair_rough;
    let shift = maps.kind_a.x + hair_strand * 0.10;
    let vdl = clamp(0.5 + 0.5 * dot(v, l), 0.0, 1.0);
    let half_away = 1.0 - sqrt(vdl);
    let half_away2 = half_away * half_away;
    let fresnel = 0.046 + 0.954 * (half_away2 * half_away2 * half_away);
    let outside = bell(sum + shift, width) * near_side * fresnel * 0.80;
    let inside = bell(sum - 1.6 * shift, width * 1.9) * (0.35 + 0.65 * near_side * near_side) * (0.105 * hair_clear);
    // Some strands mirror the lamp better than those beside them, which draws the
    // highlight as single streaks, as in `hair_sky`.
    let streak = clamp(1.0 + 0.8 * hair_strand, 0.1, 2.4);
    // Hair in the sun shines a little in its own colour, also where the strands
    // mirror the light on their outside.
    let front = (mix(vec3<f32>(1.0), hair_tint, 0.35) * outside + hair_tint * inside) * (lit * maps.kind_a.y * streak);

    let away = clamp(0.5 - 0.5 * turn, 0.0, 1.0);
    let away2 = away * away;
    let through = bell(sum - 0.5 * shift, width * 1.5) * away2 * away2 * 0.42;
    let behind = pow(hair_tint, vec3<f32>(0.7)) * (through * not_blocked * maps.kind_a.z * hair_clear);
    return (front + behind) * hair_open;
}

// What the hair mirrors of an env map's light `around`, where the lamps give
// it `lit`. Strands scatter it so widely that no picture is left of it.
fn hair_ambient_mirror(around: vec3<f32>, lit: f32) -> vec3<f32> {
    let share = mix(0.35, 1.0, clamp(lit, 0.0, 1.0)) * maps.kind_a.y * hair_open;
    return around * (vec3<f32>(0.012) + hair_tint * (0.014 * hair_clear)) * share;
}

// The middle of the directions whose light a strand mirrors toward the eye. A
// strand mirrors light in a cone around itself, and of that cone the hair's
// outside sees the side that the card's normal points to.
fn hair_sky_way(v: vec3<f32>) -> vec3<f32> {
    let along = clamp(-dot(hair_along, v) - maps.kind_a.x - hair_strand * 0.16, -0.96, 0.96);
    let out = safe_normalize(hair_n - hair_along * dot(hair_n, hair_along), hair_n);
    return out * sqrt(1.0 - along * along) + hair_along * along;
}

// What the hair mirrors of the light of the place it is in, where `around` is
// that light from `way` (`hair_sky_way`). The sky and the lamps of a room are
// above, and the ground is darker. So a bright band lies around the head where
// the strands turn away from the sky, as on real hair on a cloudy day.
fn hair_sky(around: vec3<f32>, way: vec3<f32>) -> vec3<f32> {
    let up = clamp(0.5 + 0.5 * way.y, 0.0, 1.0);
    let up3 = up * up * up;
    let sky = up3 * up3 * 2.6;
    // Some strands lie at a better angle than those beside them, which draws
    // the bright band as single streaks.
    let streak = clamp(1.0 + 1.1 * hair_strand, 0.05, 2.4);
    let share = sky * streak * maps.kind_a.y * hair_open * mix(1.25, 0.8, hair_rough);
    return around * (vec3<f32>(HAIR_SKY) + mix(hair_tint, vec3<f32>(0.62), 0.12) * (HAIR_SKY_TINTED * hair_clear)) * share;
}
}
