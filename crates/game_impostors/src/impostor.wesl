// An impostor's card (`lib.rs`, `kjk_game::impostor`). Every tree of a
// band is a grid at its pivot (game space, under the scene's root),
// each vertex with its card coordinates, the tree's turn and its scale. The
// vertex shader turns the card to the camera, around the middle of the
// sphere the views were baked of, and picks the three baked views nearest
// the camera's direction with their weights. The fragment shader finds,
// for each of the three, where the ray from the eye through the pixel
// meets that view's picture, moves along the ray by the depth baked there
// (one step of parallax), and blends the three views' colour, coverage and
// surface direction.
//
// Its light is the baked colour, times the band's light, shaded a little
// by the surface's way toward the sky, then the area's fog, as the grass's
// (`grass.wesl`). Like the scene's material, it multiplies stored values,
// and turns them linear when the main pass is.
//
// In the prepass it writes its depth and its motion where its coverage
// passes the alpha test.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(!PREPASS_PIPELINE) import kjk::tone::{decode_22, encode_22};
@if(!PREPASS_PIPELINE) import kjk::rain_map;

struct ImpostorParams {
    grid: vec4<f32>,
    centre: vec4<f32>,
    light: vec4<f32>,
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
    wind: vec4<f32>,
    sun: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: ImpostorParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var color_atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var atlas_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var normal_atlas: texture_2d<f32>;
// x the sway's clock (seconds), y its reading the frame before, z 1 when
// the main pass is linear.
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<storage, read> clock: vec4<f32>;
@if(!PREPASS_PIPELINE) @group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> rain_map_params: rain_map::RainMapParams;

const ALPHA_TEST: f32 = 0.5;
// The sky's way, that a surface facing it is lit more by (game space).
const SKY_WAY: vec3<f32> = vec3<f32>(0.3, 0.2, 0.93);

struct Attributes {
    @builtin(instance_index) instance_index: u32,
    @location(0) pivot: vec3<f32>,
    @location(1) corner: vec4<f32>,
    @location(2) dice: vec2<f32>,
}

struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    // The pixel's point on the card, in the kind's own space (metres from
    // the pivot, Z up, before the tree's turn and scale).
    @location(0) at: vec3<f32>,
    @location(1) @interpolate(flat) eye: vec3<f32>,
    // The three views (their grid points) and their weights.
    @location(2) @interpolate(flat) view_a: vec2<f32>,
    @location(3) @interpolate(flat) view_b: vec2<f32>,
    @location(4) @interpolate(flat) view_c: vec2<f32>,
    @location(5) @interpolate(flat) weights: vec3<f32>,
    // Turn (radians), scale and root position in the game plane.
    @location(6) @interpolate(flat) tree: vec4<f32>,
    @location(9) @interpolate(flat) root_z: f32,
    @location(7) world_position: vec3<f32>,
    @if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) @location(8) previous_world_position: vec3<f32>,
}

/// The direction of the view at the hemi-octahedral point `uv` (each from
/// -1 to 1), as `impostor::hemi_dir` gives it.
fn hemi_dir(uv: vec2<f32>) -> vec3<f32> {
    let x = (uv.x + uv.y) * 0.5;
    let y = (uv.x - uv.y) * 0.5;
    let z = max(1.0 - abs(x) - abs(y), 0.0);
    return normalize(vec3<f32>(x, y, z));
}

/// The hemi-octahedral point of `dir`, lifted to the horizon when it points
/// below it, as `impostor::hemi_uv` gives it.
fn hemi_uv(way: vec3<f32>) -> vec2<f32> {
    let d = normalize(vec3<f32>(way.x, way.y, max(way.z, 0.0)) + vec3<f32>(0.0, 0.0, 1e-6));
    let sum = abs(d.x) + abs(d.y) + d.z;
    let x = d.x / sum;
    let y = d.y / sum;
    return vec2<f32>(x + y, x - y);
}

/// The right and up of a view along `dir`, as `impostor::frame_axes`.
fn frame_right(dir: vec3<f32>) -> vec3<f32> {
    let right = cross(vec3<f32>(0.0, 0.0, 1.0), dir);
    if dot(right, right) < 1e-8 {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    return normalize(right);
}

fn view_dir(grid: vec2<f32>) -> vec3<f32> {
    let frames = params.grid.x;
    return hemi_dir(grid / (frames - 1.0) * 2.0 - 1.0);
}

/// A point of the kind's space in the game's, for a tree at `pivot` turned
/// by `turn` and scaled by `scale`.
fn to_game(k: vec3<f32>, pivot: vec3<f32>, turn: f32, scale: f32) -> vec3<f32> {
    let c = cos(turn);
    let s = sin(turn);
    return pivot + vec3<f32>(c * k.x - s * k.y, s * k.x + c * k.y, k.z) * scale;
}

fn to_kind(g: vec3<f32>, pivot: vec3<f32>, turn: f32, scale: f32) -> vec3<f32> {
    let c = cos(turn);
    let s = sin(turn);
    let d = (g - pivot) / scale;
    return vec3<f32>(c * d.x + s * d.y, -s * d.x + c * d.y, d.z);
}

/// The eye in the mesh's own space (game space under the scene's root,
/// whose transform turns and moves but does not scale).
fn eye_local(world_from_local: mat4x4<f32>, eye: vec3<f32>) -> vec3<f32> {
    let turn = mat3x3<f32>(world_from_local[0].xyz, world_from_local[1].xyz, world_from_local[2].xyz);
    return transpose(turn) * (eye - world_from_local[3].xyz);
}

/// How strong the wind's gust is at `base` (game space), `seconds` into the
/// sway's clock, as the flora's `gust_at` (`grass.wesl`) gives it.
fn gust_at(base: vec3<f32>, seconds: f32) -> f32 {
    let a = sin(0.83 * seconds + 0.21 * base.x + 0.17 * base.y);
    let b = sin(0.31 * seconds + 0.13 * base.y - 0.11 * base.x + 1.7);
    return saturate(0.45 + 0.35 * a + 0.3 * b);
}

/// Sample the same gust as the flora. The upper branches trail the trunk
/// and flex independently, with a small vertical recoil at their tips.
fn lean(pivot: vec3<f32>, at: vec3<f32>, game: vec3<f32>, dice: f32, seconds: f32) -> vec3<f32> {
    let wind = params.wind.xy;
    let strength = length(wind);
    if params.wind.z <= 0.0 || strength <= 0.0 {
        return vec3<f32>(0.0);
    }
    // Hand-placed trees share a dice value. Include their roots in the phase.
    let seed = fract(dot(pivot.xy, vec2<f32>(0.317, 0.573)) + dice);
    let share = clamp(at.z / 20.0, 0.0, 1.5);
    // The roots of the band sit well below the visible ridge. Keep
    // the woody core stiff up to the forks, even in a strong gust.
    let crown = smoothstep(0.44, 0.76, at.z / max(params.centre.w, 0.01));
    let time = seconds - share * (0.18 + 1.62 * seed);
    let gust = gust_at(pivot, time);
    let phase = seed * 6.2831853;
    let own = sin(time * (0.85 + 0.55 * seed) + phase);
    let stiffness = 0.86 + 0.28 * seed;
    // Shorter neighbours have less leverage. Give their flexible
    // crowns more travel without amplifying the pinned lower stem.
    let flex = mix(1.95, 1.25, smoothstep(13.0, 25.0, params.centre.w));
    let bend = (0.22 + 0.95 * gust + 0.27 * own) * share * share * flex / stiffness;
    let reach = smoothstep(0.85, 4.8, length(at.xy));
    // Branches sample the gust a few metres away from the stem.
    let branch = gust_at(game, time);
    let tip = reach * (0.13 + 0.24 * gust + 0.14 * branch);
    let wave = time * (2.1 + seed) + phase + dot(at, vec3<f32>(0.41, -0.32, 0.27));
    // Let the light tips trail a broad push. Avoid driving the whole
    // branch at the much faster frequency of individual leaves.
    let flutter = 0.12 * sin(1.9 * wave + phase);
    let offset = vec3<f32>(wind / strength * (bend + tip * (sin(wave) + flutter)),
        tip * (0.55 * cos(wave) + flutter));
    return params.wind.z * min(strength, 1.5) * crown * offset;
}

struct Card {
    out: Varyings,
    world: vec3<f32>,
}

fn card(a: Attributes, eye_world: vec3<f32>, seconds: f32) -> Card {
    let world_from_local = mesh_functions::get_world_from_local(a.instance_index);
    let turn = a.corner.z;
    let scale = a.corner.w;
    let radius = params.grid.y;
    let centre = params.centre.xyz;
    // A light's shadow pass sees from a way, not a point: its card turns to
    // a point far along that way from the tree.
    var seen_from = eye_world;
    if view.clip_from_view[3][3] > 0.5 {
        let middle = (world_from_local * vec4<f32>(to_game(centre, a.pivot, turn, scale), 1.0)).xyz;
        seen_from = middle + normalize(view.world_from_view[2].xyz) * 10000.0;
    }
    let eye = to_kind(eye_local(world_from_local, seen_from), a.pivot, turn, scale);
    let to_eye = eye - centre;
    let way = normalize(to_eye);
    let right = frame_right(way);
    let up = cross(way, right);
    let at = centre + (right * a.corner.x + up * a.corner.y) * radius;
    var game = to_game(at, a.pivot, turn, scale);
    game += lean(a.pivot, at, game, a.dice.x, seconds);
    let world = (world_from_local * vec4<f32>(game, 1.0)).xyz;

    // The three views nearest the camera's way, and their weights.
    let frames = params.grid.x;
    let grid = (hemi_uv(way) * 0.5 + 0.5) * (frames - 1.0);
    let base = clamp(floor(grid), vec2<f32>(0.0), vec2<f32>(frames - 2.0));
    let f = clamp(grid - base, vec2<f32>(0.0), vec2<f32>(1.0));
    var out: Varyings;
    if f.x + f.y < 1.0 {
        out.view_a = base;
        out.view_b = base + vec2<f32>(1.0, 0.0);
        out.view_c = base + vec2<f32>(0.0, 1.0);
        out.weights = vec3<f32>(1.0 - f.x - f.y, f.x, f.y);
    } else {
        out.view_a = base + vec2<f32>(1.0, 1.0);
        out.view_b = base + vec2<f32>(0.0, 1.0);
        out.view_c = base + vec2<f32>(1.0, 0.0);
        out.weights = vec3<f32>(f.x + f.y - 1.0, 1.0 - f.x, 1.0 - f.y);
    }
    out.position = position_world_to_clip(world);
    out.at = at;
    out.root_z = a.pivot.z;
    out.eye = eye;
    out.tree = vec4<f32>(turn, scale, a.pivot.xy);
    out.world_position = world;
    return Card(out, world);
}

/// One view's colour (rgb, coverage a) and surface direction (kind space)
/// where the ray from `eye` through `at` meets it, after one step along the
/// ray by the depth baked there.
struct Seen {
    color: vec4<f32>,
    normal: vec3<f32>,
    depth: f32,
}

fn atlas_uv(grid: vec2<f32>, hit: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let radius = params.grid.y;
    let right = frame_right(dir);
    let up = cross(dir, right);
    let uv = vec2<f32>(dot(hit, right) / radius * 0.5 + 0.5, 0.5 - dot(hit, up) / radius * 0.5);
    let inside = select(0.0, 1.0, all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)));
    let edge = 0.5 / params.grid.z;
    let kept = clamp(uv, vec2<f32>(edge), vec2<f32>(1.0 - edge));
    return vec3<f32>((grid + kept) / params.grid.x, inside);
}

fn seen(grid: vec2<f32>, at: vec3<f32>, eye: vec3<f32>) -> Seen {
    let dir = view_dir(grid);
    let radius = params.grid.y;
    let centre = params.centre.xyz;
    let o = eye - centre;
    let w = at - eye;
    let denom = min(dot(w, dir), -1e-4);
    let hit = o + w * (-dot(o, dir) / denom);
    let first = atlas_uv(grid, hit, dir);
    let height = (textureSampleLevel(normal_atlas, atlas_sampler, first.xy, 0.0).a * 2.0 - 1.0) * radius;
    let moved = hit + w * (height / denom);
    let uv = atlas_uv(grid, moved, dir);
    // A ray may jump from a leaf to a distant branch in one pixel. Use
    // the footprint before parallax so this depth step does not blur
    // either surface. Use the same footprint for coverage in the prepass.
    let dx = dpdx(first.xy);
    let dy = dpdy(first.xy);
    let colour = textureSampleGrad(color_atlas, atlas_sampler, uv.xy, dx, dy);
    let surface = textureSampleGrad(normal_atlas, atlas_sampler, uv.xy, dx, dy);
    // Express the sampled surface in the current camera's frame. The
    // depths of two oblique atlas views are otherwise not comparable.
    let point = moved + dir * ((surface.a * 2.0 - 1.0) * radius - height);
    let depth = dot(point, normalize(o)) / radius;
    return Seen(vec4<f32>(colour.rgb, colour.a * uv.z), surface.xyz * 2.0 - 1.0, depth);
}

struct Blend {
    color: vec4<f32>,
    normal: vec3<f32>,
    // How far the surface seen stands towards the eye from the tree's middle,
    // in the bake's radius: about 1 on the crown's near side, below 0 deep
    // in it.
    depth: f32,
}

// Fine motion below the spacing of the branch grid. Sample the same
// displaced point in all three views and in the coverage prepass. The
// lower trunk is rigid. Only small groups of outer leaves can twist.
fn leaf_sway(in: Varyings, seconds: f32) -> vec3<f32> {
    let wind = min(1.5, length(params.wind.xy));
    let height = in.at.z / max(params.centre.w, 0.01);
    let outer = smoothstep(0.55, 0.86, height) * smoothstep(0.6, 3.2, length(in.at.xy));
    let root = in.tree.zw;
    let gust = gust_at(vec3<f32>(root, 0.0), seconds);
    let phase = dot(root, vec2<f32>(1.73, 2.26)) + seconds * 7.3
        + 0.47 * sin(3.1 * seconds + dot(in.at.xy, vec2<f32>(1.3, -1.7)));
    let ripple = sin(dot(in.at, vec3<f32>(12.2, 8.7, -9.5)) + phase * 1.65);
    let edge = smoothstep(1.6, 4.0, length(in.at.xy));
    let flick = ripple * edge * (0.35 + 0.65 * gust);
    let a = sin(phase + dot(in.at, vec3<f32>(4.5, -2.7, 3.2)));
    let b = cos(phase * 1.37 + dot(in.at, vec3<f32>(2.2, 4.1, -5.7)));
    let power = wind * params.wind.z * outer * (0.014 + 0.042 * gust + edge * (0.011 + 0.026 * gust));
    return power * vec3<f32>(a + 0.58 * flick, b - 0.37 * flick, 0.6 * (a - b) + 0.72 * flick);
}

fn blended(in: Varyings) -> Blend {
    let at = in.at - leaf_sway(in, clock.x);
    let a = seen(in.view_a, at, in.eye);
    let b = seen(in.view_b, at, in.eye);
    let c = seen(in.view_c, at, in.eye);
    // Keep silhouettes continuous across frame boundaries. For shading,
    // a nearer leaf obscures a deeper branch, even where a neighbouring
    // view sees past the leaf. Blend similar depths normally.
    let coverage = vec3<f32>(a.color.a, b.color.a, c.color.a) * in.weights;
    let cover = coverage.x + coverage.y + coverage.z;
    let depths = vec3<f32>(a.depth, b.depth, c.depth);
    let weights = coverage * exp2(5.0 * clamp(depths, vec3<f32>(-1.0), vec3<f32>(1.0)));
    let w = weights / max(weights.x + weights.y + weights.z, 1e-5);
    let rgb = a.color.rgb * w.x + b.color.rgb * w.y + c.color.rgb * w.z;
    let n = a.normal * w.x + b.normal * w.y + c.normal * w.z;
    let depth = dot(depths, w);
    return Blend(vec4<f32>(rgb, cover), normalize(n + vec3<f32>(0.0, 0.0, 1e-5)), depth);
}

/// The band's fog over `colour` at the leaf, as the area's surfaces take it
/// (`room_fog` in `grass.wesl`): moved by the weather now, mixed with the
/// fog's colour in stored values, and turned linear again when the frame
/// is, so a dark tree does not turn pale under an HDR fog colour. A tree
/// takes at most `fog_range.z` of it.
@if(!PREPASS_PIPELINE)
fn band_fog(colour: vec3<f32>, distance: f32, low: f32, point: vec3<f32>, linear: bool) -> vec3<f32> {
    let range = rain_map::fog_range_now(rain_map_params, params.fog_range.xy);
    let ambient_fog = params.fog_color.rgb
        + select(vec3<f32>(0.0), rain_map_params.fog_shift.rgb, rain_map_params.weather.w > 0.5);
    // Separate the clear near leaves from the mistier rear silhouettes.
    // Extra haze low in the trees fades out at both ends of the fog range.
    let t = smoothstep(range.x, max(range.x + 1e-4, range.y), distance);
    // Broad ribbons of mist drift with the wind. Keep the slope
    // positive and both ends fixed, even under the lowest branches.
    let drift = point.xy - params.wind.xy * (1.12 * clock.x);
    // Fold a low wisp through the wider veil at the leaf's actual
    // height so the same bank of mist crosses neighbouring trees.
    let fold = sin(dot(drift, vec2<f32>(-0.18, 0.36)) + 0.31 * point.z);
    let veil = sin(dot(drift, vec2<f32>(0.31, 0.19)) + 0.65 * fold);
    let wisp = smoothstep(0.15, 0.95, sin(1.32 * point.z + 1.9 * fold + 1.3 * veil));
    let haze = mix(0.65, 0.26, low) * veil + low * 0.46 + 0.25 * wisp;
    let amount = (t + haze * t * (1.0 - t)) * params.fog_range.z;
    if amount <= 0.0 {
        return colour;
    }
    // A denser pocket catches a little more of the existing sky light.
    // Fade back to the area colour at the far limit.
    let pocket = wisp * (0.65 + 0.35 * veil);
    let fog_colour = ambient_fog * (1.0 + 0.48 * (1.0 - t) * pocket);
    if !linear {
        return mix(colour, fog_colour, amount);
    }
    let base = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
    let over = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
    return decode_22(mix(encode_22(base), fog_colour, amount)) + over * (1.0 - amount);
}

@vertex
fn vertex(a: Attributes) -> Varyings {
    var made = card(a, view.world_position, clock.x);
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
    let world_from_local = mesh_functions::get_world_from_local(a.instance_index);
    let last_view = previous_view_uniforms.view_from_world;
    let turn = mat3x3<f32>(last_view[0].xyz, last_view[1].xyz, last_view[2].xyz);
    let last_eye = -(transpose(turn) * last_view[3].xyz);
    made.out.previous_world_position = card(a, last_eye, clock.y).world;
}
    return made.out;
}

@if(PREPASS_PIPELINE) {
@if(MOTION_VECTOR_PREPASS) {
struct Motion {
    @location(1) motion_vector: vec2<f32>,
}

@fragment
fn fragment(in: Varyings) -> Motion {
    // Convert motion on the card to pixels with the local pixel footprint.
    // Evaluate derivatives before the coverage discard.
    let x = dpdx(in.at);
    let y = dpdy(in.at);
    let normal = cross(x, y);
    let delta = leaf_sway(in, clock.x) - leaf_sway(in, clock.y);
    let pixels = vec2<f32>(dot(cross(delta, y), normal), dot(cross(x, delta), normal))
        / max(dot(normal, normal), 1e-16);
    if blended(in).color.a < ALPHA_TEST {
        discard;
    }
    let now = view.unjittered_clip_from_world * vec4<f32>(in.world_position, 1.0);
    let then = previous_view_uniforms.unjittered_clip_from_world * vec4<f32>(in.previous_world_position, 1.0);
    var out: Motion;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5)
        + pixels / view.viewport.zw;
    return out;
}
} @else {
@fragment
fn fragment(in: Varyings) {
    if blended(in).color.a < ALPHA_TEST {
        discard;
    }
}
}
} @else {
@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    let look = blended(in);
    if look.color.a < ALPHA_TEST {
        discard;
    }
    let turn = in.tree.x;
    let c = cos(turn);
    let s = sin(turn);
    let n = vec3<f32>(c * look.normal.x - s * look.normal.y, s * look.normal.x + c * look.normal.y, look.normal.z);
    let sky = 0.24 + 1.14 * smoothstep(-0.1, 0.97, dot(n, select(normalize(SKY_WAY), params.sun.xyz, params.sun.w > 0.5)));
    // The band's light multiplies the colour where the frame is linear, as
    // the area's light does, and the stored colour where it is not.
    let linear_main = clock.z > 0.5;
    // Leaves deep in the crown are shaded by the leaves around them.
    let inside = mix(0.14, 1.0, smoothstep(-0.20, 0.43, look.depth));
    // Upper clusters see the open sky. The lower forks are in the
    // shadow of their own crown.
    let height = in.at.z / params.centre.w;
    let top = smoothstep(0.43, 0.94, height);
    let canopy = mix(0.35, 1.26, top);
    let lit = params.light.rgb * mix(1.0, sky * inside * canopy, params.light.w);
    var colour = look.color.rgb * lit;
    if linear_main {
        colour = decode_22(look.color.rgb) * lit;
    }
    // A wet leaf reflects the bright sky above the canopy. Evaluate the
    // reflection in the tree's frame, where Z points up. Tucked leaves
    // see less sky than those on the outside of the crown.
    let to_eye = normalize(in.eye - in.at);
    // Turning leaves briefly catch the overcast sky as their tips lift.
    let tilt = leaf_sway(in, clock.x);
    let wet_normal = normalize(look.normal + 1.6 * cross(tilt, look.normal));
    let reflected = reflect(-to_eye, wet_normal);
    // Low understorey sees less open sky than an emergent crown.
    let open_sky = smoothstep(3.0, 13.0, in.at.z * in.tree.y);
    let exposed = top * inside * params.light.w * mix(0.48, 1.0, open_sky);
    // A thin film on a leaf reflects more of the sky at grazing angles.
    // Keep a narrow lobe for the brightest patch of overcast sky.
    let grazing = 1.0 - clamp(dot(to_eye, wet_normal), 0.0, 1.0);
    let fresnel = 0.02 + 0.98 * pow(grazing, 5.0);
    let sheen = (0.19 * smoothstep(0.63, 0.99, reflected.z)
        + fresnel * smoothstep(0.36, 0.90, reflected.z)) * exposed;
    let rain = select(0.0, clamp(rain_map_params.weather.z, 0.0, 1.0),
        rain_map_params.weather.w > 0.5);
    // Catch the cool horizon on the outermost, upward tilted leaves.
    let rim = smoothstep(0.72, 0.97, height) * open_sky * exposed
        * smoothstep(0.28, 0.82, grazing) * smoothstep(0.18, 0.68, reflected.z);
    let wet = params.light.rgb * vec3<f32>(0.53, 0.81, 1.0) * (0.21 * rain * rim)
        + params.light.rgb * vec3<f32>(0.67, 0.87, 1.0)
            * (0.003 * exposed + 0.86 * rain * sheen);
    if linear_main {
        colour += wet;
    } else {
        colour = encode_22(decode_22(colour) + wet);
    }
    if params.grid.w > 0.5 {
        // The atlas stores signed depth along the view axis in units of
        // the bake radius. Project it onto the pixel ray so the tips of
        // a spreading crown get less mist than the branches behind them.
        let axis = normalize(in.eye - params.centre.xyz);
        let offset = look.depth * params.grid.y * in.tree.y / max(dot(axis, to_eye), 0.25);
        let range_m = length(in.world_position - view.world_position);
        let low = 1.0 - smoothstep(0.05, 0.47, height);
        let point = to_game(in.at + to_eye * offset / in.tree.y,
            vec3<f32>(in.tree.zw, in.root_z), turn, in.tree.y);
        colour = band_fog(colour, max(range_m - offset, 0.0), low, point, linear_main);
    }
    return vec4<f32>(colour, 1.0);
}
}
