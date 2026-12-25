// The eye and the wet line along its lids (`material_maps::SurfaceKind`).
//
// An eye is one closed surface with the bulge of the cornea. Its texture is
// centred on the pupil (docs/TEXTURE-MAPS.md, "Eye"). The iris is not on
// that surface: the view ray bends at the cornea and meets the iris on a flat
// plane behind it. So the iris lies at its real depth and moves as the camera
// does. All lengths here are in units of the eyeball's radius, so an eye of
// any size is drawn alike.
//
// The mesh's tangent holds the eye's optical axis in xyz, and in w 1, or -1
// where the texture is mirrored on the eye (`surface_frames::eye_axes`).
//
// `odyssey.wesl` imports this under `@if(EYE_SURFACE)` and `@if(WET_LINE)`.

@if(EYE_SURFACE || WET_LINE) import kjk::odyssey_bindings::{PI, maps};
@if(EYE_SURFACE || WET_LINE) import kjk::odyssey_helpers::{safe_normalize};
@if(EYE_SURFACE || WET_LINE) import bevy_pbr::render::mesh_view_bindings::view;
@if(EYE_SURFACE) import kjk::odyssey_bindings::{base_sampler, base_texture};

@if(EYE_SURFACE || WET_LINE || HAS_PAINT_COAT) {
// The mirror of a lamp in a film of water. A lamp is drawn as a small disc,
// not as a point: a point on a surface this smooth would shrink under a pixel
// and flicker. `size` is the disc's half-width as an angle and `blur` how soft
// its edge is, both in radians. The disc keeps the lamp's whole light, so a
// larger one is dimmer. It includes the angle the light meets the surface at.
fn film_mirror(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, f0: f32, size: f32, blur: f32) -> f32 {
    let ndotl = dot(n, l);
    if ndotl <= 0.0 {
        return 0.0;
    }
    let ndotv = max(dot(n, v), 0.0);
    let mirrored = 2.0 * ndotv * n - v;
    let apart = sqrt(max(2.0 - 2.0 * dot(mirrored, l), 0.0));
    let disc = 1.0 - smoothstep(max(size - blur, 0.0), size + blur, apart);
    // A little light spreads around the disc, as a film is never quite flat.
    let haze = exp(-apart * apart / (6.0 * (size * size + blur * blur)));
    let omv = 1.0 - ndotv;
    let omv2 = omv * omv;
    let fresnel = f0 + (1.0 - f0) * (omv2 * omv2 * omv);
    let spread = size * size + 0.6 * blur * blur;
    return min((disc + 0.05 * haze) * fresnel / spread, FILM_CAP) * smoothstep(0.0, 0.12, ndotl);
}

// The most a lamp's mirror gives, as a share of the lamp's light.
const FILM_CAP: f32 = 9.0;
// How much of its surroundings a film mirrors at a glancing look, as a share
// of what open water would mirror.
const FILM_EDGE: f32 = 0.22;

// What a film mirrors toward `way` in a place that stores its surrounding
// light as one even colour. Light comes mostly from above. At the height of
// the eyes there are people and walls, which are much darker, so the pupil
// stays black and the light lies over the upper part of the iris.
fn film_around(even: vec3<f32>, way: vec3<f32>) -> vec3<f32> {
    return even * mix(0.12, 2.4, smoothstep(0.26, 0.52, way.y));
}

// `facing` as a surface that light spreads in takes it: `width` is how far
// past the edge of the light it still glows. A width near 0 is a hard edge.
fn soft_facing(facing: f32, width: vec3<f32>) -> vec3<f32> {
    let w = max(width, vec3<f32>(1e-3));
    let x = vec3<f32>(facing);
    let blended = (x + w) * (x + w) / (4.0 * w);
    return select(select(blended, x, x >= w), vec3<f32>(0.0), x <= -w);
}
}

@if(EYE_SURFACE) {
// `maps.kind_a`: x the iris's radius in the texture, y the pupil's share of
// the iris, z the cornea's roughness, w how dark the ring around the iris is.
// `maps.kind_b`: xyz the colour the iris is multiplied by, w 0, or the iris's
// mean brightness in the texture, which `xyz` then takes the place of.
// `maps.kind_c`: xyz the colour the white is multiplied by, w what the `_rm`
// map's roughness of the white is multiplied by.
// `maps.kind_d`: x how strong the bright side of the iris is, y how dark the
// lids make the eye, z how deep the iris lies (1 as in life), w a lamp's size
// in the eye.

// The texture's layout: a point at the angle t from the optical axis lies
// 0.5 * (t / pi)^LAYOUT_POWER from the texture's centre.
const LAYOUT_POWER: f32 = 0.7;
// The pupil's share of the iris in the texture.
const TEXTURE_PUPIL: f32 = 0.33;
// The cornea's radius of curvature: 7.8 mm on an eyeball of 12 mm.
const CORNEA_RADIUS: f32 = 0.65;
// Light bends from air into the eye by this.
const INTO_EYE: f32 = 0.7485;
const EYE_F0: f32 = 0.025;
// How high a lamp may stand before the cornea shows it lower than it is, as
// the sine of its height.
const CATCH: f32 = 0.02;
// How far to each side of the iris's edge the white fades into it, as a share
// of the iris's radius: about 0.9 mm.
const LIMBUS: f32 = 0.15;

// The optical axis in the world, and the way to the brow across it.
var<private> eye_axis: vec3<f32>;
var<private> eye_up: vec3<f32>;
var<private> eye_right: vec3<f32>;
// How much of what is seen here is the iris, from 0 (the white) to 1.
var<private> eye_iris: f32;
// Where the view ray meets the iris: from the axis, in units of the iris's
// radius, in the world's directions.
var<private> eye_hit: vec3<f32>;
// How open the eye is here to light from around it, from 0 to 1.
var<private> eye_open: f32;
// The normal the white takes light with and its roughness, how the iris leans
// at this place, and how far a pixel turns the surface, in radians.
var<private> eye_white_n: vec3<f32>;
var<private> eye_soft_n: vec3<f32>;
var<private> eye_white_rough: f32;
var<private> eye_lean: vec3<f32>;
var<private> eye_turn: f32;

fn eye_angle(radius: f32) -> f32 {
    return PI * pow(clamp(2.0 * radius, 0.0, 1.0), 1.0 / LAYOUT_POWER);
}

fn eye_layout(angle: f32) -> f32 {
    return 0.5 * pow(clamp(angle / PI, 0.0, 1.0), LAYOUT_POWER);
}

// The place in the texture's iris, as a share of its radius, of the place
// `at` on an iris whose pupil is `pupil` wide. The iris stretches near the
// pupil, and its outer edge stays as it is in the texture.
fn eye_iris_place(at: f32, pupil: f32) -> f32 {
    if at <= pupil {
        return at * TEXTURE_PUPIL / pupil;
    }
    let span = 1.0 - pupil;
    let t = min((at - pupil) / span, 1.0);
    let k = (1.0 - TEXTURE_PUPIL) / span;
    // A cubic from the pupil's edge to the iris's edge, whose slope at the
    // outer edge is the texture's own.
    let from_slope = min(k * k, 2.9 * k) * span;
    let to_slope = min(span, 2.9 * (1.0 - TEXTURE_PUPIL));
    let t2 = t * t;
    let t3 = t2 * t;
    return (2.0 * t3 - 3.0 * t2 + 1.0) * TEXTURE_PUPIL + (t3 - 2.0 * t2 + t) * from_slope
        + (3.0 * t2 - 2.0 * t3) + (t3 - t2) * to_slope;
}

struct EyeLook {
    // The stored colour seen here, the white's or the iris's.
    colour: vec3<f32>,
    // Where the iris is read from the texture, and how far a pixel moves
    // there.
    iris_uv: vec2<f32>,
    dx: vec2<f32>,
    dy: vec2<f32>,
}

// What is seen at `uv` of the eye. `white` is the texture there. `axis` is the
// mesh's tangent. `duv1` and `duv2` are how far a pixel moves in the texture.
fn eye_look(
    geom_n: vec3<f32>,
    v: vec3<f32>,
    uv: vec2<f32>,
    axis: vec4<f32>,
    white: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
) -> EyeLook {
    let from_centre = uv - vec2<f32>(0.5);
    let radius = length(from_centre);
    let angle = eye_angle(radius);
    let edge = eye_angle(maps.kind_a.x);
    let edge_sin = sin(edge);
    let edge_cos = cos(edge);
    let sin_a = sin(angle);
    let cos_a = cos(angle);

    // The way from the axis to this point: in the world, and in the texture.
    eye_axis = safe_normalize(axis.xyz, geom_n);
    let mirrored = select(1.0, -1.0, axis.w < 0.0);
    let any_side = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(eye_axis.x) > 0.7);
    let out = safe_normalize(
        geom_n - eye_axis * dot(geom_n, eye_axis),
        normalize(cross(eye_axis, any_side)),
    );
    let around = cross(eye_axis, out) * mirrored;
    let tex_out = select(vec2<f32>(1.0, 0.0), from_centre / max(radius, 1e-6), radius > 1e-6);
    let tex_around = vec2<f32>(tex_out.y, -tex_out.x);
    // The texture's v runs up, to the brow.
    eye_up = out * tex_out.y + around * tex_around.y;
    eye_right = out * tex_out.x + around * tex_around.x;

    // The lids. The upper one lies lower than the lower one lies high, and
    // both come together at the corners.
    let height = tex_out.y * sin_a;
    let aside = tex_out.x * sin_a;
    let above = max(0.37 - 0.24 * aside * aside - height, 0.0);
    let below = max(height + 0.52 - 0.30 * aside * aside, 0.0);
    let upper = 0.55 * exp(-above * 9.0) + 0.24 * exp(-above * 2.6);
    let lower = 0.20 * exp(-below * 9.0);
    let corner = 0.45 * smoothstep(0.62, 1.0, abs(aside)) + 0.5 * smoothstep(0.35, -0.1, cos_a);
    eye_open = mix(1.0, (1.0 - upper) * (1.0 - lower) * (1.0 - min(corner, 0.9)), maps.kind_d.y);

    // How high the cornea stands over the iris's plane here. At the iris's
    // edge the two meet, so the iris moves nowhere there.
    let cap = edge_cos - sqrt(max(CORNEA_RADIUS * CORNEA_RADIUS - edge_sin * edge_sin, 1e-4));
    let inside = angle < edge;
    let reach = select(
        1.0,
        cap * cos_a + sqrt(max(CORNEA_RADIUS * CORNEA_RADIUS - cap * cap * sin_a * sin_a, 1e-4)),
        inside,
    );
    let over_iris = max(reach * cos_a - edge_cos, 0.0) * maps.kind_d.z;
    let bent = refract(-v, geom_n, INTO_EYE);
    let into = max(-dot(bent, eye_axis), 0.3);
    let slide = (bent + eye_axis * dot(-bent, eye_axis)) * (over_iris / into);
    let hit = (out * (reach * sin_a) + slide) / edge_sin;
    let at = length(hit);
    eye_hit = hit / max(at, 1.0);

    let pupil = maps.kind_a.y;
    let place = eye_iris_place(min(at, 1.0), pupil);
    let tex_radius = eye_layout(asin(clamp(place * edge_sin, 0.0, 1.0)));
    let tex_way = tex_out * dot(hit, out) + tex_around * dot(hit, around);
    let iris_uv = vec2<f32>(0.5) + tex_way * (tex_radius / max(at, 1e-5));
    let sharper = exp2(view.mip_bias);
    var iris = textureSampleGrad(base_texture, base_sampler, iris_uv, duv1 * sharper, duv2 * sharper).rgb;
    // Another colour keeps the texture's light and dark.
    let bright = dot(iris, vec3<f32>(0.299, 0.587, 0.114));
    let recoloured = min(maps.kind_b.xyz * (bright / max(maps.kind_b.w, 1e-3)), vec3<f32>(1.0));
    iris = select(iris * maps.kind_b.xyz, recoloured, maps.kind_b.w > 0.0);
    // The pupil is a hole. A pixel of its edge is part iris and part pupil.
    let turn = length(duv1) + length(duv2);
    let soft = 0.035 + turn / max(maps.kind_a.x, 0.02);
    let hole = 1.0 - smoothstep(pupil - soft, pupil + soft, at);
    iris = mix(iris, vec3<f32>(0.012, 0.011, 0.012), hole);
    // The dark ring, where the iris runs in under the white.
    let ring = smoothstep(0.66, 1.0, at);
    iris = iris * (1.0 - maps.kind_a.w * ring * ring);

    eye_iris = 1.0 - smoothstep(1.0 - LIMBUS - soft * 0.5, 1.0 + LIMBUS + soft * 0.5, sin_a * reach / edge_sin);
    eye_iris = select(eye_iris, 0.0, cos_a < 0.0);
    // The white is a little greyer and bluer by the iris, where it thins.
    let thin = 1.0 - smoothstep(1.0, 1.28, sin_a / edge_sin);
    let pale = white * maps.kind_c.xyz * mix(vec3<f32>(1.0), vec3<f32>(0.80, 0.84, 0.88), thin);
    return EyeLook(mix(pale, iris, eye_iris), iris_uv, duv1 * sharper, duv2 * sharper);
}

// Sets what the lights read of the surface, and gives its roughness. `smooth_n`
// is the mesh's normal and `bumpy_n` the one with the map's bumps. `rough` is
// the `_rm` map's red, `relief` the normal map's red and green where the iris
// is seen, and `turn` how far a pixel turns the surface.
fn eye_set(smooth_n: vec3<f32>, bumpy_n: vec3<f32>, rough: f32, relief: vec2<f32>, turn: f32) -> f32 {
    let lean = relief * 2.0 - vec2<f32>(1.0);
    eye_white_n = bumpy_n;
    // Light spreads under the white's small bumps, so they shade it less than
    // they break up its highlights.
    eye_soft_n = safe_normalize(smooth_n * 0.6 + bumpy_n * 0.4, smooth_n);
    eye_white_rough = clamp(rough * maps.kind_c.w, 0.03, 1.0);
    eye_lean = eye_right * lean.x - eye_up * lean.y;
    eye_turn = min(turn, 0.5);
    return mix(eye_white_rough, maps.kind_a.z, eye_iris);
}

// The stored colour `colour` in the lids' shade. Light that gets there has
// come off the lids' skin, so the shade is warm.
fn eye_shade(colour: vec3<f32>) -> vec3<f32> {
    return colour * pow(vec3<f32>(max(eye_open, 0.01)), vec3<f32>(0.44, 0.50, 0.52));
}

// How much of a light toward `l` the eye takes here, as linear light.
fn kind_diffuse_weight(l: vec3<f32>) -> vec3<f32> {
    // The white: light spreads in it, red the furthest.
    let white = soft_facing(dot(eye_soft_n, l), vec3<f32>(0.42, 0.34, 0.30));
    if eye_iris <= 0.001 {
        return white;
    }
    // The cornea gathers light from the sides and throws it on the iris. The
    // light crosses over: the side of the iris away from the lamp is the
    // bright one, with a crescent where the cornea focuses it.
    let ahead = dot(eye_axis, l);
    let aside = l - eye_axis * ahead;
    let far_side = -dot(eye_hit, aside);
    let glow = maps.kind_d.x;
    let gathered = exp2(far_side * 1.7 * glow) + glow * 1.1 * smoothstep(0.34, 0.80, far_side);
    // Light from the side picks out the iris's threads.
    let threads = clamp(1.0 + 1.6 * dot(eye_lean, aside), 0.4, 1.9);
    let iris = soft_facing(ahead, vec3<f32>(0.40)).x * gathered * threads;
    return mix(white, vec3<f32>(iris), eye_iris);
}

// What the eye mirrors of a lamp toward `l`, for each unit of its light. The
// cornea is almost a perfect mirror. The white's film is broken by its bumps.
fn eye_spec(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    // The upper lid and the lashes keep light from straight above out.
    let high = dot(l, eye_up);
    let lidded = 1.0 - 0.85 * maps.kind_d.y * smoothstep(0.62, 0.95, high);
    let size = maps.kind_d.w;
    // The mirror of a high lamp would hide behind the upper lid, and an eye
    // without it looks dead. So the cornea sees such a lamp a little lower, as
    // a photographer places one.
    let lower = min(high, CATCH + 0.18 * (high - CATCH));
    let seen_l = normalize(l + eye_up * (lower - high) * step(0.0, dot(l, eye_axis)));
    let clear = film_mirror(n, v, seen_l, EYE_F0, size, maps.kind_a.z * 0.55 + eye_turn);
    var given = clear;
    if eye_iris < 0.999 {
        let broken = film_mirror(eye_white_n, v, l, EYE_F0, size, eye_white_rough * 0.8 + eye_turn);
        given = mix(broken, clear, eye_iris);
    }
    return vec3<f32>(given * lidded * mix(0.25, 1.0, eye_open));
}

// How much of its surroundings the eye mirrors toward `r`: the lid and the
// lashes hide what is above, and the cheek what is below.
fn eye_mirror_open(r: vec3<f32>) -> f32 {
    let up = dot(r, eye_up);
    let hidden = 0.86 * smoothstep(0.42, 0.88, up) + 0.55 * smoothstep(-0.45, -0.95, up);
    // The person who looks at the eye stands in front of it. So the middle of
    // the eye mirrors something dark, and the pupil stays black.
    let ahead = smoothstep(0.62, 0.92, dot(r, eye_axis)) * (1.0 - smoothstep(0.18, 0.40, up));
    return mix(1.0, (1.0 - hidden) * (1.0 - 0.85 * ahead) * mix(0.35, 1.0, eye_open), maps.kind_d.y);
}
}

@if(WET_LINE) {
// The wet line's film. `maps.kind_a`: x the film's roughness, y how bright it
// is, z how dark the lid's shadow is, w a lamp's size in it.
const WET_F0: f32 = 0.021;

// How much of the line here is water, and how far a pixel turns it (radians).
var<private> wet_water: f32;
var<private> wet_turn: f32;

fn wet_set(water: f32, turn: f32) {
    wet_water = water;
    wet_turn = min(turn, 0.5);
}

fn wet_spec(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    let given = film_mirror(n, v, l, WET_F0, maps.kind_a.w, maps.kind_a.x * 0.8 + wet_turn);
    return vec3<f32>(given * wet_water * maps.kind_a.y);
}

// The line's normal. `lean` is the texture's green: water climbs the lid on
// one side and the eye on the other, so the film is a hollow, which mirrors
// lamps from many sides. `across` is the way the texture's v runs.
fn wet_normal(n: vec3<f32>, across: vec3<f32>, lean: f32) -> vec3<f32> {
    let side = across - n * dot(across, n);
    return safe_normalize(n + safe_normalize(side, vec3<f32>(0.0)) * ((lean * 2.0 - 1.0) * 0.9), n);
}
}
