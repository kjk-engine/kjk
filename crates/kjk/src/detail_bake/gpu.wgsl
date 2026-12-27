enable wgpu_ray_query;

// The bake from the fitted lights on the graphics card (`gpu.rs`). Each
// invocation works on one new texel of a lightmap, or on the middle of one
// room triangle. The passes are told apart by `params.mode`.

// A room triangle that blocks rays. `normal.w` is its lightmap's number,
// or -1 when it has none. `uv01` holds the lightmap coordinates of its
// first two corners and `uv2` those of the third. `twin` is the number
// plus one of the triangle that lies on it facing the other way, or 0
// (`one_of_each` in `gpu.rs`). `sides` holds the sides a bake without the
// placeables meets (`MEASURED_FRONT` and `MEASURED_BACK`). `glow.w` is 1
// for a placeable's triangle and 0 for any other. `albedo.w` is 1 for a
// triangle that is solid only in the cells that `solid` marks
// (`solid_at`), and 0 for one that is solid all over.
struct Tri {
    normal: vec4<f32>,
    albedo: vec4<f32>,
    glow: vec4<f32>,
    uv01: vec4<f32>,
    uv2: vec2<f32>,
    twin: u32,
    sides: u32,
    solid: vec4<u32>,
}

// A place that gathers light. Its cell of the light grid is in
// `place_cells`, because the cells depend on the lights and the places do
// not. `normal.w` is 1 when `shading` holds the mesh's own normal
// there, which is what the lights' facing reads.
struct Point {
    at: vec4<f32>,
    normal: vec4<f32>,
    shading: vec4<f32>,
}

// A fitted light. `at.w` is its radius, `colour.w` half its length along
// `way` (zero for a light at one place) and `way.w` its cone.
struct Light {
    at: vec4<f32>,
    colour: vec4<f32>,
    way: vec4<f32>,
    aim: vec4<f32>,
}

struct Params {
    first: u32,
    count: u32,
    mode: u32,
    samples: u32,
    rays: u32,
    seed: u32,
    // How many places, from the first, the direct pass also tells whether
    // they count as a bake without the placeables sees them (`counts`).
    // These are the texels. It is 0 when the bake does not work out the
    // rooms' levels.
    first_run: u32,
    lift: f32,
    // The way to the sun, for `MODE_SKY`. `w` is half the sun's width where
    // the area gives one, and 0 for `SUN_WIDTH`.
    sun: vec4<f32>,
    // The sky's shape, for `MODE_SKY` (`Sun::sky_shape` in `gpu.rs`): x its brightness
    // at the horizon over its brightness straight up, y what a level
    // surface under the whole sky sees of that shape, which the light is
    // divided by. A sky of one brightness has 1 and 1. z is the mist's
    // reach in metres (`sky_ray`), 0 for none, and w the least share of
    // the sky a blocked ray brings, 0 for none.
    sky: vec4<f32>,
    // More of the sky's shape: x the share of `sky.w` that a wall or a
    // roof takes (`least_for`), 0 for none, y how bright the lit mist
    // is against the sky (`sky_ray`), 1 the same, and z 1 when the least
    // share adds nothing to the main light's direction (`sky_dir`).
    sky2: vec4<f32>,
}

@group(0) @binding(0) var scene: acceleration_structure;
@group(0) @binding(1) var<storage, read> tris: array<Tri>;
@group(0) @binding(2) var<storage, read> points: array<Point>;
@group(0) @binding(3) var<storage, read> lights: array<Light>;
// Each cell of the light grid: where its list starts in `cell_lights` and
// how long it is.
@group(0) @binding(4) var<storage, read> cells: array<vec2<u32>>;
@group(0) @binding(5) var<storage, read> cell_lights: array<u32>;
@group(0) @binding(6) var<uniform> params: Params;
// Each place's cell of the light grid (`cells`).
@group(0) @binding(7) var<storage, read> place_cells: array<u32>;
// The fixed directions of the wall rays, around +Z.
@group(0) @binding(8) var<storage, read> wall_dirs: array<vec4<f32>>;
// Each lightmap: where its texels start in a field, its width, its height,
// and 1 when it clamps.
@group(0) @binding(9) var<storage, read> maps: array<vec4<u32>>;
// The light on each new texel that a bounce gathers from, for `a` and for
// `b`. A texel with no value has `w` 0.
@group(0) @binding(10) var<storage, read> field_a: array<vec4<f32>>;
@group(0) @binding(11) var<storage, read> field_b: array<vec4<f32>>;
// The direct light at the middle of each triangle, for a ray that meets a
// surface whose texel has no value.
@group(0) @binding(12) var<storage, read> tri_light: array<vec4<f32>>;
@group(0) @binding(13) var<storage, read_write> results: array<vec4<f32>>;
// The places on each light's lamp that its shadow rays aim at, `params.samples`
// for each light. `w` is how far short of the place a ray stops.
@group(0) @binding(14) var<storage, read> lamp_points: array<vec4<f32>>;
// The number in `tris` of each triangle of the two instances: the triangles
// that block the lights, then the lamps' own glass. An instance's custom
// data is where its triangles start here.
@group(0) @binding(15) var<storage, read> ids: array<u32>;
// How many places of each chunk of a pass were worked on. A chunk's place
// here is in `params.sky2.w`, as its bits (`Counted` in `gpu.rs`).
@group(0) @binding(16) var<storage, read_write> counted: array<atomic<u32>>;

fn count_place() {
    atomicAdd(&counted[bitcast<u32>(params.sky2.w)], 1u);
}

// A ray query of an opaque ray calls `rayQueryProceed` once, not in a
// loop. Every triangle of the scene is opaque, so the first call walks the
// whole structure on Vulkan and returns false, and no hit is ever left for
// the shader to confirm. On Metal, wgpu 29's naga writes `rayQueryProceed`
// as a flag that stays true after the walk, so a `while rayQueryProceed`
// loop over an opaque ray never ends there. The card then stops the
// command buffer, and wgpu waits for it for ever (`ray_structures.rs` in
// the game has the same note). The one query that loops is
// `first_but_placeables`, whose ray forces every triangle to be a
// candidate the shader confirms. That loop ends on Metal and on Vulkan,
// and every bake that works out its levels runs it.

// The instance masks: the triangles that cast shadows, the lamps' glass,
// which casts none on the lights, and the props that hold a light, in six
// groups from bit 2 up (`HOLDER_GROUPS` in `gpu.rs`). A light's shadow rays
// leave out the group of the prop that holds it (`Light::aim`'s w as integer float).
const BLOCKERS: u32 = 0xfdu;

// `Tri::sides` (`MEASURED_FRONT` and `MEASURED_BACK` in `gpu.rs`).
const MEASURED_FRONT: u32 = 1u;
const MEASURED_BACK: u32 = 2u;

const MODE_DIRECT_SOFT: u32 = 1u;
const MODE_BOUNCE_NEW: u32 = 3u;
const MODE_SKY: u32 = 4u;

// The cells along each side of a triangle's mask (`MASK_SIDE` in
// `detail_bake.rs`).
const MASK_SIDE: u32 = 11u;
// The most see-through places (`solid_at`) a ray crosses. A ray that
// crosses more is stopped there.
const SPARSE_MOST: u32 = 16u;
// How far past a see-through place the next triangle is looked for
// (metres), so the same triangle and one beside it on a shared edge are
// not met again.
const SPARSE_STEP: f32 = 1e-4;
// How far a ray to the sun or the sky goes before it counts as free (metres).
const SKY_REACH: f32 = 400.0;
// Half the width of the sun as the bake sees it (radians). It is wider than
// the real sun, so a shadow's edge is soft over a few texels.
const SUN_WIDTH: f32 = 0.04;

const REACH: f32 = 20.0;
const FAINTEST: f32 = 1e-4;
const BACK_SHARE: f32 = 0.4;
// How far the back of a surface counts for `counts` (metres).
const WALL_NEAR: f32 = 1.0;
const TAU: f32 = 6.2831853;
// Lambert cosine falloff with zero back-face wrap (`WRAP = 0.0`) for crisp
// fixture directionality and relief in linear HDR lightmaps.
const WRAP: f32 = 0.0;
// Within `NEAR_LAMP_FROM` of a light nothing shadows it, and beyond
// `NEAR_LAMP_TO` everything does (metres).
const NEAR_LAMP_FROM: f32 = 0.5;
const NEAR_LAMP_TO: f32 = 1.0;
// A light in a cell's list with this mark is the own light of the
// placeable whose vertex the cell holds (`OWN_LIGHT` in `gpu.rs`). The
// vertex takes it as if it stood no nearer than `OWN_LIGHT_LEAST` (metres),
// so the vertices a few centimetres from the lamp are not blown out. The
// placeable's own triangles block no ray here. A vertex that they hide from
// its own light has that light left out of its cell's list (`own_seen` in
// `gpu.rs`). Half a metre keeps the top of danm13's glowing table close to
// its look on the probes, and its terminal dark. A third of a metre looked
// the same, and a whole metre dimmed the table.
const OWN_LIGHT: u32 = 0x80000000u;
const OWN_LIGHT_LEAST: f32 = 0.5;

fn falloff(span: f32, radius: f32) -> f32 {
    if span >= radius {
        return 0.0;
    }
    let edge = max(1.0 - pow(span / radius, 4.0), 0.0);
    let core = span / (0.45 * radius);
    return edge * edge / (1.0 + core * core);
}

// The nearest place of a light to `at`: on a strip, the nearest of its line.
fn nearest(light: Light, at: vec3<f32>) -> vec3<f32> {
    let away = light.at.xyz - at;
    let half = light.colour.w;
    return light.at.xyz + light.way.xyz * clamp(-dot(away, light.way.xyz), -half, half);
}

// What a light gives a surface at `at` (`Fitted::gives` in `detail_bake.rs`),
// as if it stood no nearer than `least`.
fn gives(light: Light, at: vec3<f32>, normal: vec3<f32>, has_normal: bool, least: f32) -> vec3<f32> {
    let to = nearest(light, at) - at;
    let span = max(length(to), least);
    let radius = light.at.w;
    if span >= radius {
        return vec3<f32>(0.0);
    }
    let toward = to / max(length(to), 1e-4);
    var facing = 1.0;
    if has_normal {
        facing = WRAP + (1.0 - WRAP) * max(dot(normal, toward), 0.0);
    }
    var cone = 1.0;
    let narrow = light.way.w;
    if narrow > 0.0 {
        cone = 0.33 + 0.67 * smoothstep(narrow - 0.5, narrow + 0.1, -dot(light.aim.xyz, toward));
    }
    return light.colour.xyz * (falloff(span, radius) * facing * cone);
}

fn hit_any(origin: vec3<f32>, toward: vec3<f32>, reach: f32, mask: u32) -> bool {
    if reach <= 0.0 {
        return false;
    }
    var query: ray_query;
    rayQueryInitialize(&query, scene, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, 0.0, reach, origin, toward));
    _ = rayQueryProceed(&query);
    let hit = rayQueryGetCommittedIntersection(&query);
    return hit.kind != RAY_QUERY_INTERSECTION_NONE;
}

// Whether `tri` is solid where a ray met it, at `bary`: everywhere on a
// triangle that is solid all over, and in the cells its mask marks on one
// that is mostly see-through, such as a shrub's leaves.
fn solid_at(tri: Tri, bary: vec2<f32>) -> bool {
    if tri.albedo.w <= 0.0 {
        return true;
    }
    let i = min(u32(bary.x * f32(MASK_SIDE)), MASK_SIDE - 1u);
    let j = min(u32(bary.y * f32(MASK_SIDE)), MASK_SIDE - 1u);
    let cell = i * MASK_SIDE + j;
    return ((tri.solid[cell / 32u] >> (cell % 32u)) & 1u) != 0u;
}

// The nearest triangle a ray meets between `past` and `reach`.
fn nearest_hit(origin: vec3<f32>, toward: vec3<f32>, past: f32, reach: f32, mask: u32) -> RayIntersection {
    var query: ray_query;
    rayQueryInitialize(&query, scene, RayDesc(RAY_FLAG_NONE, mask, past, reach, origin, toward));
    _ = rayQueryProceed(&query);
    return rayQueryGetCommittedIntersection(&query);
}

// How far along a ray the nearest solid place within `reach` lies
// (`solid_at`), or -1 where there is none. The triangles are met in order,
// nearest first, past the see-through places of at most `SPARSE_MOST`.
fn solid_hit(origin: vec3<f32>, toward: vec3<f32>, reach: f32, mask: u32) -> f32 {
    var past = 0.0;
    for (var k = 0u; k < SPARSE_MOST; k++) {
        let next = nearest_hit(origin, toward, past, reach, mask);
        if next.kind == RAY_QUERY_INTERSECTION_NONE {
            return -1.0;
        }
        if solid_at(tris[tri_of(next)], next.barycentrics) {
            return next.t;
        }
        past = next.t + SPARSE_STEP;
    }
    return past;
}

// Whether a ray meets a solid place within `reach` (`solid_at`). As a
// solid sheet, the shrub at the corner of a wall in Anchorhead (tat_m17aa,
// room m17aa_07) cast a black block on the sunlit wall, where its texture
// is about 82% see-through. Only a ray whose first hit found is on a
// triangle that is mostly see-through looks for the nearest solid place.
fn blocked(origin: vec3<f32>, toward: vec3<f32>, reach: f32, mask: u32) -> bool {
    if reach <= 0.0 {
        return false;
    }
    var query: ray_query;
    rayQueryInitialize(&query, scene, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, 0.0, reach, origin, toward));
    _ = rayQueryProceed(&query);
    let hit = rayQueryGetCommittedIntersection(&query);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return false;
    }
    return tris[tri_of(hit)].albedo.w <= 0.0 || solid_hit(origin, toward, reach, mask) >= 0.0;
}

// The light a sky ray toward `toward` brings, against the sky's mean.
// A ray that meets nothing within `SKY_REACH` brings the sky's light that
// way, `shine` (brighter toward the horizon, `params.sky.x`). Without mist
// (`params.sky.z` 0), a ray that meets anything brings none. With mist, a
// ray that meets a surface `t` metres away brings the light of the lit
// mist on its way, `shine * gain * (1 - exp(-t / mist))`, with the mist's
// gain `params.sky2.y`: a cave's mouth or a
// canyon's opening, which looks out a long way, glows, and the light falls
// off inside, where every ray meets rock within a few metres.
//
// A ray that meets a surface brings at least `least` (`--sky-least`,
// `least_for`), whatever its way, so the share does not take the
// horizon's gain. It may be over 1: a covered floor then takes more than
// an open one, as the references' corridor floor shows, while open ground
// keeps the sky's own light.
//
// It gives two values: `x` is the light the ray brings itself, and `y` is
// that light with the least share.
fn sky_ray(origin: vec3<f32>, toward: vec3<f32>, least: f32) -> vec2<f32> {
    let shine = mix(params.sky.x, 1.0, toward.z) / params.sky.y;
    if params.sky.z <= 0.0 {
        if blocked(origin, toward, SKY_REACH, BLOCKERS) {
            return vec2<f32>(0.0, least);
        }
        return vec2<f32>(shine);
    }
    let met = solid_hit(origin, toward, SKY_REACH, BLOCKERS);
    if met < 0.0 {
        return vec2<f32>(shine);
    }
    let mist = shine * params.sky2.y * (1.0 - exp(-met / params.sky.z));
    return vec2<f32>(mist, max(mist, least));
}

// How much of the light a sky ray toward `toward` brings is the high part of
// the sky's. The sky's brightness changes with the sine of the height, from
// `params.sky.x` at the horizon to 1 straight up, so it is the sum of a part
// that is brightest at the horizon and gone straight up, and a part that is
// the other way round. The second is the high part. A day bake keeps the two
// apart (`Layer::Sky` in `day.rs`), and they add up to the whole sky.
fn high_share(toward: vec3<f32>) -> f32 {
    return toward.z / max(mix(params.sky.x, 1.0, toward.z), 1e-6);
}

// The least share of the sky a blocked ray brings to a surface facing
// `normal`: the whole of `params.sky.w` on a floor, the share
// `params.sky2.x` of it on a wall or a roof, and a share between on a
// slope. It is a fill in the sky's colour
// for the floors of a roofed canyon, which the references light nearly as
// brightly as the open ground. The walls and recesses keep only the light
// that comes in at the openings, so it falls off from the mouths inward.
fn least_for(normal: vec3<f32>) -> f32 {
    return params.sky.w * mix(params.sky2.x, 1.0, smoothstep(-0.3, 0.9, normal.z));
}

// The first triangle a ray meets within `reach`. The query lives in its own
// function: Naga zeroes a query declared in a loop body on each pass, and
// Metal refuses to assign to a query.
fn first_hit(origin: vec3<f32>, toward: vec3<f32>, reach: f32) -> RayIntersection {
    var query: ray_query;
    rayQueryInitialize(&query, scene, RayDesc(RAY_FLAG_NONE, 0xffu, 0.0, reach, origin, toward));
    _ = rayQueryProceed(&query);
    return rayQueryGetCommittedIntersection(&query);
}

// Whether a ray from `at` reaches `goal`. It stops `short` metres short, so
// the light's own fitting casts no shadow on it.
fn reaches(at: vec3<f32>, goal: vec3<f32>, short: f32, mask: u32) -> bool {
    let way = goal - at;
    let far = length(way);
    if far <= short + params.lift {
        return true;
    }
    return !blocked(at, way / far, far - short, mask);
}

// The number plus one of the nearest triangle a ray meets within `reach`
// that a bake without the placeables would meet, or 0 where it meets none.
// A triangle is left out when no triangle of its own or lying on it is
// anything but a placeable's (`Tri::sides` is 0). Of two at the same
// distance, the first one the query gives stays.
fn first_but_placeables(origin: vec3<f32>, toward: vec3<f32>, reach: f32) -> u32 {
    var query: ray_query;
    rayQueryInitialize(&query, scene, RayDesc(RAY_FLAG_FORCE_NO_OPAQUE, 0xffu, 0.0, reach, origin, toward));
    var nearest = reach;
    var met = 0u;
    while rayQueryProceed(&query) {
        let candidate = rayQueryGetCandidateIntersection(&query);
        let number = tri_of(candidate);
        if tris[number].sides != 0u && candidate.t < nearest {
            nearest = candidate.t;
            met = number + 1u;
        }
    }
    return met;
}

// The number in `tris` of the triangle a ray met.
fn tri_of(hit: RayIntersection) -> u32 {
    return ids[hit.instance_custom_data + hit.primitive_index];
}

// Whether a ray toward `toward` meets the back of `tri`. A triangle with a
// twin has no back: a ray from behind meets the twin's front.
fn facing_away(tri: Tri, toward: vec3<f32>) -> bool {
    return dot(tri.normal.xyz, toward) >= 0.0 && tri.twin == 0u;
}

// Whether a ray toward `toward` meets the back of `tri` in a bake without
// the placeables: no triangle that is not a placeable's, among `tri` and
// those lying on it, faces the ray. A placeable's twin gives no front here.
fn measured_back(tri: Tri, toward: vec3<f32>) -> bool {
    let away = dot(tri.normal.xyz, toward) >= 0.0;
    return (tri.sides & select(MEASURED_FRONT, MEASURED_BACK, away)) == 0u;
}

// Two directions across `normal` (`across` in `detail_bake.rs`).
fn side_of(normal: vec3<f32>) -> vec3<f32> {
    var axis = vec3<f32>(0.0, 0.0, 1.0);
    if abs(normal.z) >= 0.9 {
        axis = vec3<f32>(1.0, 0.0, 0.0);
    }
    return normalize(cross(normal, axis));
}

// The share of light `light`'s lamp that `at` sees: the share of the
// places on its lamp (`lamp_points`) that rays from `at` reach.
fn soft(light: u32, at: vec3<f32>) -> f32 {
    let count = params.samples;
    var seen = 0u;
    for (var k = 0u; k < count; k++) {
        let goal = lamp_points[light * count + k];
        if reaches(at, goal.xyz, goal.w, BLOCKERS & ~u32(lights[light].aim.w)) {
            seen += 1u;
        }
    }
    return f32(seen) / f32(count);
}

// How much of a light reaches `at` whatever stands between, by how near its
// nearest place is. A lamp's fitting is not modelled by its light, which
// stands a quarter metre off the lamp, so the panel around a lamp keeps its
// pool of light as the live look shows it.
fn near_lamp(light: Light, at: vec3<f32>) -> f32 {
    return 1.0 - smoothstep(NEAR_LAMP_FROM, NEAR_LAMP_TO, length(nearest(light, at) - at));
}

fn hash(value: u32) -> u32 {
    var x = value * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return (x >> 22u) ^ x;
}

fn random(seed: ptr<function, u32>) -> f32 {
    *seed = hash(*seed);
    return f32(*seed >> 8u) / 16777216.0;
}

// Whether a texel is inside a wall: too many of its rays meet the back of a
// surface within `WALL_NEAR`. A surface farther off is no wall the texel is
// in. The rays from the sand of tat_m20aa met the backs of the tents' cloth
// metres above it, and whole triangles of sand were left out and filled
// from their neighbours, in hard triangles of light and shade (22 November
// 2026).
//
// With `measured`, the placeables are left out. This is how the measuring
// run of `tools/light-kinds/rebake.sh`, which bakes without the
// placeables, sees it. A bake that works out the rooms' levels itself
// measures them over these places, so it gives the levels of that run.
fn counts(at: vec3<f32>, normal: vec3<f32>, measured: bool) -> bool {
    let side = side_of(normal);
    let up = cross(normal, side);
    let total = arrayLength(&wall_dirs);
    var backs = 0u;
    for (var k = 0u; k < total; k++) {
        let d = wall_dirs[k].xyz;
        let direction = side * d.x + up * d.y + normal * d.z;
        if measured {
            let met = first_but_placeables(at, direction, WALL_NEAR);
            if met != 0u && measured_back(tris[met - 1u], direction) {
                backs += 1u;
            }
        } else {
            let hit = first_hit(at, direction, WALL_NEAR);
            if hit.kind != RAY_QUERY_INTERSECTION_NONE && facing_away(tris[tri_of(hit)], direction) {
                backs += 1u;
            }
        }
    }
    return f32(backs) < BACK_SHARE * f32(total);
}

// The value of a field where a ray met triangle `tri` at `bary`, from the
// nearest texel (`field_at` in `detail_bake.rs`). `w` is 0 where there is
// none.
fn field_index(tri: Tri, bary: vec2<f32>) -> i32 {
    let map = i32(tri.normal.w);
    if map < 0 {
        return -1;
    }
    let uv = tri.uv01.xy * (1.0 - bary.x - bary.y) + tri.uv01.zw * bary.x + tri.uv2.xy * bary.y;
    let facts = maps[map];
    let w = i32(facts.y);
    let h = i32(facts.z);
    var x = i32(floor(uv.x * f32(w)));
    var y = i32(floor(uv.y * f32(h)));
    if facts.w == 1u {
        x = clamp(x, 0, w - 1);
        y = clamp(y, 0, h - 1);
    } else {
        x = ((x % w) + w) % w;
        y = ((y % h) + h) % h;
    }
    return i32(facts.x) + y * w + x;
}

fn tent_warp(x: f32) -> f32 {
    let t = 2.0 * x;
    return select(1.0 - sqrt(max(2.0 - t, 0.0)), sqrt(max(t, 0.0)) - 1.0, t < 1.0);
}

// How much of the sun `params.sun` a place takes.
fn sun_share(point: Point, seed: ptr<function, u32>) -> f32 {
    // The sun: the share of `params.samples` rays toward it that meet
    // nothing, times how squarely the surface faces it.
    let at = point.at.xyz;
    let normal = point.normal.xyz;
    let toward = params.sun.xyz;
    var face = normal;
    if point.normal.w > 0.5 {
        face = point.shading.xyz;
    }
    let facing = dot(face, toward);
    var sun = 0.0;
    if facing > 0.0 && params.samples > 0u {
        let sun_side = side_of(toward);
        let sun_up = cross(toward, sun_side);
        var seen = 0u;
        // A sun with a width of its own is sharp. Its rays start from
        // a grid of places over the texel's square, so a shadow's edge
        // that crosses the texel shades it by the share it covers. A
        // place that a surface cuts off from the texel's middle lies
        // behind a wall, and its ray starts at the middle.
        let sharp = params.sun.w > 0.0;
        let width = select(SUN_WIDTH, params.sun.w, sharp);
        let across = u32(round(sqrt(f32(params.samples))));
        let texel_side = side_of(normal);
        let texel_up = cross(normal, texel_side);
        let perm_off = u32(random(seed) * f32(params.samples));
        for (var k = 0u; k < params.samples; k++) {
            var start = at;
            if sharp && point.shading.w > 0.0 {
                let u = tent_warp((f32(k % across) + random(seed)) / f32(across)) * 1.35;
                let v = tent_warp((f32(k / across) + random(seed)) / f32(across)) * 1.35;
                let shift = (texel_side * u + texel_up * v) * point.shading.w;
                let gap = length(shift);
                if gap > 1e-5 && !hit_any(at, shift / gap, gap, BLOCKERS) {
                    start = at + shift;
                }
            }
            let p = (k * 41u + perm_off) % params.samples;
            let su = (f32(p % across) + random(seed)) / f32(across);
            let sv = (f32(p / across) + random(seed)) / f32(across);
            let r = width * sqrt(su);
            let phi = TAU * sv;
            let direction = normalize(toward + (sun_side * cos(phi) + sun_up * sin(phi)) * r);
            if !blocked(start, direction, SKY_REACH, BLOCKERS) {
                seen += 1u;
            }
        }
        sun = facing * f32(seen) / f32(params.samples);
    }
    return sun;
}

const NOTHING: u32 = 0xffffffffu;

// What a bounce ray takes its light from: the triangle's number, or
// `NOTHING`, and its place in the fields (`field_index`).
struct Met {
    number: u32,
    at_field: i32,
}

// What a bounce ray from `at` meets. A ray that meets a triangle from behind
// takes its twin's facts, where it has one.
fn bounced_off(at: vec3<f32>, direction: vec3<f32>) -> Met {
    let hit = first_hit(at, direction, REACH);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return Met(NOTHING, -1);
    }
    var number = tri_of(hit);
    if dot(tris[number].normal.xyz, direction) >= 0.0 {
        let twin = tris[number].twin;
        if twin == 0u {
            return Met(NOTHING, -1);
        }
        number = twin - 1u;
    }
    return Met(number, field_index(tris[number], hit.barycentrics));
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= params.count {
        return;
    }
    count_place();
    let index = params.first + id.x;
    let point = points[index];
    let at = point.at.xyz;
    let normal = point.normal.xyz;
    var seed = hash(index * 9781u + params.seed * 6271u + 1u);

    if params.mode == MODE_DIRECT_SOFT {
        let cell = cells[place_cells[index]];
        let has_shading = point.normal.w > 0.5;
        var lit = vec3<f32>(0.0);
        var open = vec3<f32>(0.0);
        var dir_sum = vec3<f32>(0.0);
        for (var k = 0u; k < cell.y; k++) {
            let listed = cell_lights[cell.x + k];
            let number = listed & ~OWN_LIGHT;
            let light = lights[number];
            let least = select(0.0, OWN_LIGHT_LEAST, (listed & OWN_LIGHT) != 0u);
            let given = gives(light, at, point.shading.xyz, has_shading, least);
            if max(given.x, max(given.y, given.z)) < FAINTEST {
                continue;
            }
            let vis = max(soft(number, at), near_lamp(light, at));
            let contrib = given * vis;
            let to = nearest(light, at) - at;
            let dist = length(to);
            if dist > 1e-4 {
                let w = 0.2126 * contrib.x + 0.7152 * contrib.y + 0.0722 * contrib.z;
                dir_sum += (to / dist) * w;
            }
            open += given;
            lit += contrib;
        }
        results[4u * index] = vec4<f32>(lit, select(0.0, 1.0, counts(at, normal, false)));
        results[4u * index + 1u] = vec4<f32>(open, 0.0);
        results[4u * index + 2u] = vec4<f32>(dir_sum, 0.0);
        if index < params.first_run {
            results[4u * index + 3u] = vec4<f32>(select(0.0, 1.0, counts(at, normal, true)), 0.0, 0.0, 0.0);
        }
        return;
    }

    if params.mode == MODE_SKY {
        let sun = sun_share(point, &seed);
        var face = normal;
        if point.normal.w > 0.5 {
            face = point.shading.xyz;
        }
        // The sky: the share of `params.rays` rays over the surface that go
        // upward and meet nothing.
        var sky = 0.0;
        var sky_dir = vec3<f32>(0.0);
        // The same for the high part of the sky alone (`high_share`).
        var high = 0.0;
        var high_dir = vec3<f32>(0.0);
        if params.rays > 0u {
            let sky_side = side_of(normal);
            let sky_up = cross(normal, sky_side);
            let sky_across = u32(round(sqrt(f32(params.rays))));
            let sky_shift = vec2<f32>(random(&seed), random(&seed));
            var free = 0.0;
            for (var k = 0u; k < params.rays; k++) {
                let u1 = fract((f32(k / sky_across) + 0.5) / f32(sky_across) + sky_shift.x);
                let u2 = fract((f32(k % sky_across) + 0.5) / f32(sky_across) + sky_shift.y);
                let r = sqrt(u1);
                let phi = TAU * u2;
                let d = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(1.0 - u1));
                let direction = sky_side * d.x + sky_up * d.y + normal * d.z;
                if direction.z > 0.0 {
                    let shine = sky_ray(at, direction, least_for(face));
                    free += shine.y;
                    // Under `--sky-least-undirected` the way takes only the
                    // light the ray brings itself, not the least share.
                    let toward = select(shine.y, shine.x, params.sky2.z > 0.5);
                    sky_dir += direction * toward;
                    let share = high_share(direction);
                    high += shine.y * share;
                    high_dir += direction * (toward * share);
                }
            }
            sky = free / f32(params.rays);
            sky_dir = sky_dir / f32(params.rays);
            high = high / f32(params.rays);
            high_dir = high_dir / f32(params.rays);
        }
        results[4u * index] = vec4<f32>(sun, sky, high, 0.0);
        results[4u * index + 1u] = vec4<f32>(sky_dir, 0.0);
        results[4u * index + 2u] = vec4<f32>(high_dir, 0.0);
        return;
    }

    // A bounce: the light the surfaces the rays meet send back.
    let side = side_of(normal);
    let up = cross(normal, side);
    let total = params.rays;
    // One random shift of the whole grid of directions for each texel, so
    // neighbouring texels do not share the same pattern.
    let shift = vec2<f32>(random(&seed), random(&seed));
    let across = u32(round(sqrt(f32(total))));
    var a = vec3<f32>(0.0);
    var b = vec3<f32>(0.0);
    var glow = vec3<f32>(0.0);
    var dir_b = vec3<f32>(0.0);
    for (var k = 0u; k < total; k++) {
        let u1 = fract((f32(k / across) + 0.5) / f32(across) + shift.x);
        let u2 = fract((f32(k % across) + 0.5) / f32(across) + shift.y);
        let r = sqrt(u1);
        let phi = TAU * u2;
        let d = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(1.0 - u1));
        let direction = side * d.x + up * d.y + normal * d.z;
        let met = bounced_off(at, direction);
        if met.number == NOTHING {
            continue;
        }
        let number = met.number;
        let tri = tris[number];
        var from_a = tri_light[number].xyz;
        var from_b = from_a;
        let at_field = met.at_field;
        // A skylight (`w` is 2) gives its own light, whatever its texels hold.
        if at_field >= 0 && tri_light[number].w < 1.5 {
            let value_a = field_a[at_field];
            if value_a.w > 0.0 {
                from_a = value_a.xyz;
            }
            let value_b = field_b[at_field];
            if value_b.w > 0.0 {
                from_b = value_b.xyz;
            }
        }
        a += from_a * tri.albedo.xyz;
        let contrib_b = from_b * tri.albedo.xyz;
        b += contrib_b;
        glow += tri.glow.xyz;
        let lum_b = 0.2126 * (contrib_b.x + tri.glow.x) + 0.7152 * (contrib_b.y + tri.glow.y) + 0.0722 * (contrib_b.z + tri.glow.z);
        dir_b += direction * lum_b;
    }
    let n = f32(max(total, 1u));
    results[4u * index] = vec4<f32>(a / n, 0.0);
    results[4u * index + 1u] = vec4<f32>(b / n, 0.0);
    results[4u * index + 2u] = vec4<f32>(glow / n, 0.0);
    results[4u * index + 3u] = vec4<f32>(dir_b / n, 0.0);
}

// The bounce of many lights at once (`layers.rs`). A texel's rays are those
// of `MODE_BOUNCE_NEW` with the same seed. They are traced once, and each
// layer's light is read where they hit, so a layer comes out as it would
// alone. `layer_field`, `layer_light` and `layer_ways` hold a place's
// layers side by side, three numbers to a layer.

// `LAYERS_MOST` in `layers.rs`.
const LAYERS_MOST: u32 = 16u;

@group(1) @binding(0) var<storage, read> layer_field: array<f32>;
// Each slot's place in `layer_field`, `NOTHING` for one that holds no light
// (`held` in `layers.wgsl`).
@group(1) @binding(1) var<storage, read> layer_held: array<u32>;
// What falls on a skylight from above in each layer. The array's length is
// the number of layers.
@group(1) @binding(2) var<storage, read> layer_skylight: array<vec4<f32>>;
@group(1) @binding(3) var<storage, read_write> layer_light: array<f32>;
// The way each layer's light came from.
@group(1) @binding(4) var<storage, read_write> layer_ways: array<f32>;
// Each texel's facts (`texel_info` in `layers.wgsl`). A texel whose slot is
// `NOTHING` does not count, so no light of it is ever read and it casts no
// ray.
@group(1) @binding(5) var<storage, read> layer_texels: array<vec4<f32>>;

struct LayerSun {
    // Its linear colour, and what its share counts for in the layer's
    // sunlit share.
    colour: vec4<f32>,
    // Where the layer's texels start in `layer_base` and `layer_sunlit`.
    first: u32,
    unused_a: u32,
    unused_b: u32,
    unused_c: u32,
}

@group(1) @binding(6) var<uniform> layer_sun: LayerSun;
@group(1) @binding(7) var<storage, read_write> layer_base: array<f32>;
@group(1) @binding(8) var<storage, read_write> layer_sunlit: array<f32>;

fn never_read(texel: u32) -> bool {
    return texel < arrayLength(&layer_texels) && bitcast<u32>(layer_texels[texel].w) == NOTHING;
}

// Adds the direct light of the sun `params.sun` to what a layer starts from.
@compute @workgroup_size(64)
fn sun_of_layer(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= params.count {
        return;
    }
    count_place();
    let index = params.first + id.x;
    if never_read(index) {
        return;
    }
    var seed = hash(index * 9781u + params.seed * 6271u + 1u);
    let point = points[index];
    let seen = sun_share(point, &seed);
    let at = layer_sun.first + index;
    // A texel on a skylight takes no sun of its own.
    if layer_texels[index].z > 0.0 {
        layer_base[3u * at] += layer_sun.colour.x * seen;
        layer_base[3u * at + 1u] += layer_sun.colour.y * seen;
        layer_base[3u * at + 2u] += layer_sun.colour.z * seen;
    }
    let face = select(point.normal.xyz, point.shading.xyz, point.normal.w > 0.5);
    let facing = dot(face, params.sun.xyz);
    if facing > 1e-3 {
        layer_sunlit[at] += clamp(seen / facing, 0.0, 1.0) * layer_sun.colour.w;
    }
}

@compute @workgroup_size(64)
fn gather_layers(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= params.count {
        return;
    }
    count_place();
    let index = params.first + id.x;
    if never_read(index) {
        return;
    }
    let at = points[index].at.xyz;
    let normal = points[index].normal.xyz;
    var seed = hash(index * 9781u + params.seed * 6271u + 1u);
    let layers = arrayLength(&layer_skylight);
    let side = side_of(normal);
    let up = cross(normal, side);
    let total = params.rays;
    let shift = vec2<f32>(random(&seed), random(&seed));
    let across = u32(round(sqrt(f32(total))));
    var light: array<vec3<f32>, LAYERS_MOST>;
    var ways: array<vec3<f32>, LAYERS_MOST>;
    for (var k = 0u; k < total; k++) {
        let u1 = fract((f32(k / across) + 0.5) / f32(across) + shift.x);
        let u2 = fract((f32(k % across) + 0.5) / f32(across) + shift.y);
        let r = sqrt(u1);
        let phi = TAU * u2;
        let d = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(1.0 - u1));
        let direction = side * d.x + up * d.y + normal * d.z;
        let met = bounced_off(at, direction);
        if met.number == NOTHING {
            continue;
        }
        let albedo = tris[met.number].albedo.xyz;
        let skylight = tri_light[met.number].w > 1.5;
        var place = NOTHING;
        if met.at_field >= 0 {
            place = layer_held[met.at_field];
        }
        if !skylight && place == NOTHING {
            continue;
        }
        let first = 3u * place * layers;
        for (var l = 0u; l < layers; l++) {
            var sent: vec3<f32>;
            if skylight {
                sent = layer_skylight[l].xyz / max(albedo, vec3<f32>(0.05));
            } else {
                let source = first + 3u * l;
                sent = vec3<f32>(layer_field[source], layer_field[source + 1u], layer_field[source + 2u]);
            }
            let given = sent * albedo;
            light[l] += given;
            ways[l] += direction * (0.2126 * given.x + 0.7152 * given.y + 0.0722 * given.z);
        }
    }
    let n = f32(max(total, 1u));
    for (var l = 0u; l < layers; l++) {
        // The pass's first place lies first, and `params.samples` says
        // which one that is.
        let to = 3u * ((index - params.samples) * layers + l);
        let given = light[l] / n;
        layer_light[to] = given.x;
        layer_light[to + 1u] = given.y;
        layer_light[to + 2u] = given.z;
        let way = ways[l] / n;
        layer_ways[to] = way.x;
        layer_ways[to + 1u] = way.y;
        layer_ways[to + 2u] = way.z;
    }
}
