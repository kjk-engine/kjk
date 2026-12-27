// The fitted lights: the area's lamps found in its rooms. It is split out of
// the main surface shader, `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{BOX_CASTS, FIGHT_CORE, LUMA, VIS_ROOMS, shadows};
@if(FITTED_LIGHTS) import kjk::odyssey_bindings::{fitted};
@if(RAY_QUERIES) import kjk::odyssey_bindings::{scene_rays};
@if(ROCK_WALL) import kjk::odyssey_micro_shadow::{micro_shadow};
@if(RAY_QUERIES) import kjk::odyssey_ray_shadows::{
    RAY_CHARS, RAY_PROPS, RAY_REACH, RAY_ROOM_DOORS, RAY_START, near_cone_hits, ray_blocks_fitted,
    ray_noise, ray_number
};
import kjk::odyssey_light_list::{NO_OWNER};
import kjk::odyssey_casters::{
    ALL_LIMBS, BOX_REACH, Near, SHADOW_EASE, box_at, box_distance, caster_at, caster_reach, inside_box,
    near_box_at, near_box_count, near_count
};
import kjk::odyssey_shadows::{LEAST_SOURCE, SUN_RADIUS, body_visibility, box_occlusion};
import kjk::odyssey_brdf::{ggx_spec};

// Where each room's set `b` direct-light receiving scale starts (`fitted_lights::SCALES_AT`),
// where the grid's cells start (`fitted_lights::CELLS_AT`), and the strongest colour a list holds.
const FITTED_SCALES: u32 = 520u;
const FITTED_CELLS: u32 = 648u;
const FITTED_COLOUR_MOST: f32 = 4.0;

@if(FITTED_LIGHTS) {
// The bit of a light's cone byte that says that the bake lacks its light
// (`fitted_lights::LIVE`).
const FITTED_LIVE: u32 = 0x80000000u;

// Whether the area has lamps that its bake lacks.
fn fitted_live() -> bool {
    return fitted[0].w != 0u;
}

// A word of the fitted lights' grid.
fn fitted_word(at: u32) -> u32 {
    return fitted[at / 4u][at % 4u];
}

// The receiving room's calibrated set `b` direct-light scale (`0.5..=6.0`, default 1.0).
fn fitted_room_scale(room: u32) -> f32 {
    if room >= VIS_ROOMS || arrayLength(&fitted) <= (FITTED_SCALES + VIS_ROOMS) / 4u {
        return 1.0;
    }
    let s = bitcast<f32>(fitted_word(FITTED_SCALES + room));
    return select(1.0, s, s > 1e-4 && s < 64.0);
}
}

// What the area's light fittings give a surface: with the shadows of the
// characters and placeables near it, without them, and GGX specular. `live`
// and `live_whole` are the parts of the first two that the area's bake lacks
// (`fitted_lights::GridLight::live`).
struct Fitted {
    lit: vec3<f32>,
    whole: vec3<f32>,
    spec: vec3<f32>,
    live: vec3<f32>,
    live_whole: vec3<f32>,
}

// The way from `position` to the nearest point of the light at `place`: on a
// strip, the nearest of its line. `packed` is the light's radius and the way
// its strip runs.
fn fitted_way(place: vec4<f32>, packed: vec2<u32>, position: vec3<f32>) -> vec3<f32> {
    let away = place.xyz - position;
    let run = unpack4x8snorm(packed.y & ~FITTED_LIVE).xyz;
    let half = place.w - bitcast<f32>(packed.x);
    return away + run * clamp(-dot(away, run), -half, half);
}

// A light's colour, up to 1023 times its range.
fn fitted_colour(packed: u32) -> vec3<f32> {
    return vec3<f32>(vec3<u32>(packed, packed >> 10u, packed >> 20u) & vec3<u32>(1023u)) * f32(1u << (2u * (packed >> 30u)));
}

// A fitted light as a surface sees it: the way to it, how far it is, and how
// much of its colour arrives where the surface faces it.
struct FittedRay {
    toward: vec3<f32>,
    distance: f32,
    arrives: f32,
}

// The fitted light at `place`, whose other words are `rest`, seen from
// `position`.
fn fitted_ray(place: vec4<f32>, rest: vec4<u32>, position: vec3<f32>) -> FittedRay {
    let radius = bitcast<f32>(rest.y);
    let to_light = fitted_way(place, rest.yz, position);
    let square = max(dot(to_light, to_light), 1e-8);
    let edge = square / max(radius * radius, 1e-8);
    let inverse = inverseSqrt(square);
    let toward = to_light * inverse;
    if edge >= 1.0 {
        return FittedRay(toward, square * inverse, 0.0);
    }
    // A fitting's light shines mostly out of its fitting. What is
    // beside or behind it keeps a third, so the panel a lamp sits in
    // does not go black.
    var cone = 1.0;
    let aim = unpack4x8snorm(rest.z & ~FITTED_LIVE).w;
    if aim > 0.0 {
        let out = -dot(unpack4x8snorm(rest.w).xyz, toward);
        cone = 0.33 + 0.67 * smoothstep(aim - 0.5, aim + 0.1, out);
    } else if (rest.z & FITTED_LIVE) != 0u {
        // A lamp that the bake lacks may flicker. The game works the four
        // flickers out once a frame: worked out here for every lamp of every
        // pixel, they took half a millisecond in a crowd.
        let flicker = unpack4x8snorm(shadows.planned.z)[(rest.w >> 8u) & 3u];
        cone = 1.0 + unpack4x8snorm(rest.w).x * flicker;
    }
    // `fight_falloff`, from the squares.
    let window = 1.0 - edge * edge;
    let falloff = window * window / (1.0 + edge / (FIGHT_CORE * FIGHT_CORE));
    return FittedRay(toward, square * inverse, falloff * cone);
}

// Whether the fitted light with the words `rest` shines in a room whose lights
// come from the rooms `linked`.
fn fitted_reaches(rest: vec4<u32>, linked: vec4<u32>) -> bool {
    let own = rest.w >> 24u;
    return own >= VIS_ROOMS || (linked[own / 32u] & (1u << (own % 32u))) != 0u;
}

// The rooms whose lights reach `room`. A mesh in no room takes all.
fn fitted_linked(room: u32) -> vec4<u32> {
    if room < VIS_ROOMS {
        return fitted[2u + room];
    }
    return vec4<u32>(0xffffffffu);
}

// How much of a light from `toward` a surface that faces `normal` takes. `wrap`
// is how much of it reaches a surface that faces away.
fn fitted_facing(normal: vec3<f32>, toward: vec3<f32>, wrap: f32) -> f32 {
    let lambert = max(0.0, dot(normal, toward));
@if(ROCK_WALL) {
    return wrap + (1.0 - wrap) * lambert * micro_shadow(lambert);
} @else {
    return wrap + (1.0 - wrap) * lambert;
}
}

// At most this many fitted lights cast shadows at one fragment: the ones
// that give it the most.
const FITTED_CAST: u32 = 3u;
// At `Shadows = Low`, trace at most two fitted lights per fragment while keeping
// the real capsule occlusion loops.
const FITTED_CAST_LOW: u32 = 2u;
// A fitted light's source is this wide across its half (metres).
const FITTED_SOURCE: f32 = 0.16;
// A light that gives less than this share of what they all give casts no
// shadow, because nobody would see it.
const FITTED_LEAST: f32 = 0.03;
// Nor does one that gives less than this (`fitted_lights.rs`'s `SHADED`). The
// plan of the ground leaves such lights out (`shade_plan.rs`).
const FITTED_SHADED: f32 = 0.01;
// The traced lights' shadows count for at most this many times their own
// light, in the place of the lights not traced.
const FITTED_REST: f32 = 2.0;
// Under a shadow a baked room keeps this share of its light: the light
// bounced about the room, which no character blocks.
const FITTED_BOUNCE: f32 = 0.3;
// Under a fitted light, and under the room's light in the fitted lights'
// trials, a placeable's source is at least this wide across its half
// (radians). Its shadow is then soft away from its foot. A cart's
// shadow lay on the floor as a black block with a sharp edge, and the
// owner said of it on 18 November 2026: "this has a square shadow".
const FITTED_BOX_SOURCE: f32 = 0.25;

@if(FITTED_LIGHTS) {
// How much of a fitted light along `direction`, `distance` away and `source`
// radians across its half, reaches `position` past the characters, placeables,
// and (when `block_rooms`) room walls/doors via `scene_rays`.
fn fitted_visibility(position: vec3<f32>, surface_normal: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, near: Near, block_rooms: bool) -> f32 {
@if(RAY_QUERIES) {
    // Declared here, not in the loop: naga's Metal output fails on a ray
    // query declared in a nested block.
    var query: ray_query;
    if shadows.rays != 0u {
        let tan_s = tan(source);
        let cone_hits = near_cone_hits(position, direction, distance, tan_s, near, 0u);
        if !block_rooms && cone_hits == 0u {
            return 1.0;
        }
        let noise = ray_noise();
        let side = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(direction.x) > 0.9));
        let across = normalize(cross(direction, side));
        let up = cross(across, direction);
        let origin = select(position, position + surface_normal * 0.04, block_rooms);
        let trimmed = select(distance, max(distance - 0.25, 0.0), block_rooms);
        if block_rooms && trimmed * 1.05 <= RAY_START {
            return 1.0;
        }
        let room_doors_only = block_rooms && cone_hits == 0u;
        let opaque_room_doors = room_doors_only && near.owner == NO_OWNER;
        let mask = select(0u, RAY_CHARS, (cone_hits & 1u) != 0u)
            | select(0u, RAY_PROPS, (cone_hits & 2u) != 0u)
            | select(0u, RAY_ROOM_DOORS, block_rooms);
        // Single temporally jittered ray per fitted light (resolved by FSR/DLSS/TAA).
        let turn = 6.2831853 * noise.y;
        let offset = (across * cos(turn) + up * sin(turn)) * (sqrt(noise.x) * tan_s);
        let way = direction + offset;
        let length_of_way = max(length(way), 1e-6);
        let toward = way / length_of_way;
        let reach = min(trimmed * length_of_way, RAY_REACH);
        if block_rooms && reach <= RAY_START {
            return 1.0;
        }
        if opaque_room_doors {
            rayQueryInitialize(&query, scene_rays, RayDesc(RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT, RAY_ROOM_DOORS, RAY_START, reach, origin, toward));
            _ = rayQueryProceed(&query);
            let hit = rayQueryGetCommittedIntersection(&query);
            return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
        }
        var soft_block = 0.0;
        rayQueryInitialize(&query, scene_rays, RayDesc(RAY_FLAG_FORCE_NO_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, RAY_START, reach, origin, toward));
        while rayQueryProceed(&query) {
            let hit = rayQueryGetCandidateIntersection(&query);
            let block = ray_blocks_fitted(ray_number(hit.instance_custom_data, hit.geometry_index), position, direction, distance, near, block_rooms);
            if block >= 0.99 {
                soft_block = 1.0;
                rayQueryConfirmIntersection(&query);
            } else {
                soft_block = max(soft_block, block);
            }
        }
        let hit = rayQueryGetCommittedIntersection(&query);
        return select(1.0 - soft_block, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
    }
}
    var casters = near.at;
    var kept = 1.0;
    for (var k = 0u; k < near_count(near); k++) {
        let caster = caster_at(casters[k]);
        let lit = body_visibility(position, direction, distance, source, casters[k], ALL_LIMBS);
        if lit < 0.999 {
            let gap = max(length(caster.sphere.xyz - position) - caster.sphere.w, 0.0);
            let reach = caster_reach(caster);
            let ease = 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
            kept *= 1.0 - (1.0 - lit) * ease;
            if kept <= 0.002 {
                return 0.0;
            }
        }
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let b = box_at(near_box_at(placeables[k]).x);
        if (b.tiles.z & BOX_CASTS) == 0u {
            continue;
        }
        let centre = b.centre.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = b.centre.w + max(ahead, 0.0) * source;
        if ahead <= -b.centre.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        // A box does not shadow a light inside it (`cone_visibility`).
        if inside_box(position, b) || box_distance(position + direction * distance, b) <= 0.0 {
            continue;
        }
        let gap = max(length(centre) - b.centre.w, 0.0);
        let ease = 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
        kept *= 1.0 - box_occlusion(position, direction, distance, max(source, FITTED_BOX_SOURCE), b) * ease;
        if kept <= 0.002 {
            return 0.0;
        }
    }
    return kept;
}

// The list of the grid's cell at `position`: where it starts and how many
// lights it holds.
fn fitted_list(position: vec3<f32>) -> vec2<u32> {
    let head = fitted[0];
    if head.x == 0u {
        return vec2<u32>(0u);
    }
    let frame = bitcast<vec4<f32>>(fitted[1]);
    let cell = floor((position.xz - frame.xy) * frame.z);
    if cell.x < 0.0 || cell.y < 0.0 || cell.x >= f32(head.x) || cell.y >= f32(head.y) {
        return vec2<u32>(0u);
    }
    let listed = fitted_word(FITTED_CELLS + u32(cell.y) * head.x + u32(cell.x));
    return vec2<u32>(head.z + 2u * (listed >> 12u), listed & 0xfffu);
}

// The light of the lamps that the area's bake lacks, on a surface that needs
// no other light of the grid: `fitted_lights`' `live_whole` alone. These lamps
// come first in a cell's list.
fn fitted_live_lights(position: vec3<f32>, normal: vec3<f32>, has_normal: bool, room: u32, wrap: f32) -> vec3<f32> {
    let list = fitted_list(position);
    let linked = fitted_linked(room);
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < list.y; i++) {
        let slot = list.x + 2u * i;
        let rest = fitted[slot + 1u];
        if (rest.z & FITTED_LIVE) == 0u {
            break;
        }
        if !fitted_reaches(rest, linked) {
            continue;
        }
        let ray = fitted_ray(bitcast<vec4<f32>>(fitted[slot]), rest, position);
        let facing = select(1.0, fitted_facing(normal, ray.toward, wrap), has_normal);
        sum = sum + fitted_colour(rest.x) * (ray.arrives * facing);
    }
    return sum * (FITTED_COLOUR_MOST / 1023.0);
}

// What the area's light fittings give the surface at `position` of room
// `room`. When `block_rooms` is true on HW RT, room walls & doors also shadow
// fitted lights (`RAY_WALLS`).
fn fitted_lights(
    position: vec3<f32>,
    normal: vec3<f32>,
    spec_normal: vec3<f32>,
    surface_normal: vec3<f32>,
    has_normal: bool,
    room: u32,
    near: Near,
    shadow_sunlit: f32,
    spec_sunlit: f32,
    wrap: f32,
    block_rooms: bool,
    do_spec: bool,
    scale_spec_by_vis: bool,
    view_dir: vec3<f32>,
    roughness: f32,
    f0: vec3<f32>,
) -> Fitted {
    let zero = vec3<f32>(0.0);
    let none = Fitted(zero, zero, zero, zero, zero);
    let list = fitted_list(position);
    let first = list.x;
    let count = list.y;
    if count == 0u {
        return none;
    }
    var trace_rooms = false;
@if(RAY_QUERIES) {
    trace_rooms = block_rooms && shadows.rays != 0u;
}
    let casts = near.count != 0u || near.boxes != 0u || trace_rooms;
    let cast_limit = select(FITTED_CAST, FITTED_CAST_LOW, shadows.low != 0u);
    // The lights that give the most, the strongest first: how much each
    // weighs, and its place in the grid. The rest is read again for these.
    var weights = vec3<f32>(0.0);
    var most = vec3<u32>(0u);
    let linked = fitted_linked(room);
    var sum = vec3<f32>(0.0);
    var spec_sum = vec3<f32>(0.0);
    var live_sum = vec3<f32>(0.0);
    for (var i = 0u; i < count; i++) {
        let slot = first + 2u * i;
        let place = bitcast<vec4<f32>>(fitted[slot]);
        let away = place.xyz - position;
        if dot(away, away) >= place.w * place.w {
            continue;
        }
        let rest = fitted[slot + 1u];
        if !fitted_reaches(rest, linked) {
            continue;
        }
        let ray = fitted_ray(place, rest, position);
        if ray.arrives <= 0.0 {
            continue;
        }
        let toward = ray.toward;
        var facing = 1.0;
        if has_normal {
            facing = fitted_facing(normal, toward, wrap);
        }
        let colour = fitted_colour(rest.x);
        let sun = bitcast<f32>(rest.y) >= SUN_RADIUS;
        let sun_mask = select(1.0, shadow_sunlit, sun);
        let given = colour * (ray.arrives * facing * sun_mask);
        sum = sum + given;
        live_sum = live_sum + given * f32(rest.z >> 31u);
        if do_spec && has_normal {
            let spec_sun_mask = select(1.0, spec_sunlit, sun);
            spec_sum = spec_sum + colour * (ray.arrives * spec_sun_mask) * ggx_spec(spec_normal, view_dir, toward, roughness, f0);
        }
        if casts {
            let weight = dot(given, LUMA);
            if weight > weights.x {
                weights = vec3<f32>(weight, weights.xy);
                most = vec3<u32>(slot, most.xy);
            } else if weight > weights.y {
                weights = vec3<f32>(weights.x, weight, weights.y);
                most = vec3<u32>(most.x, slot, most.y);
            } else if weight > weights.z {
                weights.z = weight;
                most.z = slot;
            }
        }
    }
    var lit = sum;
    var live_lit = live_sum;
    if casts {
        var taken = vec3<f32>(0.0);
        var live_taken = vec3<f32>(0.0);
        var traced = 0.0;
        let least = max(FITTED_LEAST * dot(sum, LUMA), FITTED_SHADED * 1023.0 / FITTED_COLOUR_MOST);
        for (var k = 0u; k < cast_limit; k++) {
            if weights.x <= least {
                break;
            }
            let rest = fitted[most.x + 1u];
            let to_light = fitted_way(bitcast<vec4<f32>>(fitted[most.x]), rest.yz, position);
            let distance = max(length(to_light), 1e-4);
            let source = max(atan(FITTED_SOURCE / distance), LEAST_SOURCE);
            let kept = fitted_visibility(position, surface_normal, to_light / distance, distance, source, near, block_rooms);
            let colour = fitted_colour(rest.x);
            let lost = colour * (weights.x * (1.0 - kept) / max(dot(colour, LUMA), 1e-6));
            taken = taken + lost;
            live_taken = live_taken + lost * f32(rest.z >> 31u);
            traced = traced + weights.x;
            weights = weights.yzz;
            most = most.yzz;
        }
        // The lights not traced lose part of what the traced ones lose, so
        // a room of many lamps still shows a shadow.
        let more = min(FITTED_REST, dot(sum, LUMA) / max(traced, 1e-4));
        lit = sum - taken * more;
        live_lit = live_sum - live_taken * more;
    }
    let scale = FITTED_COLOUR_MOST / 1023.0;
    let vis_ratio = select(1.0, saturate(dot(lit, LUMA) / max(dot(sum, LUMA), 1e-4)), casts && scale_spec_by_vis);
    return Fitted(
        max(lit, zero) * scale,
        sum * scale,
        max(spec_sum, zero) * (scale * vis_ratio),
        max(live_lit, zero) * scale,
        live_sum * scale,
    );
}
}
