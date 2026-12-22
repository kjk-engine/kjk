// The fitted lights: the area's lamps found in its rooms. It is split out of
// the main surface shader, `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{BOX_CASTS, FIGHT_CORE, LUMA, VIS_ROOMS, shadows};
@if(FITTED_LIGHTS) import kjk::odyssey_bindings::{fitted};
@if(RAY_QUERIES) import kjk::odyssey_bindings::{scene_rays};
@if(RAY_QUERIES) import kjk::odyssey_ray_shadows::{
    RAY_CHARS, RAY_PROPS, RAY_REACH, RAY_ROOM_DOORS, RAY_START, near_cone_hits, ray_blocks_fitted,
    ray_layers, ray_noise, ray_number
};
import kjk::odyssey_light_list::{NO_OWNER};
import kjk::odyssey_casters::{
    BOX_REACH, Near, SHADOW_EASE, box_at, box_distance, capsule_at, capsules_end, caster_at,
    caster_reach, inside_box, near_box_at, near_box_count, near_count
};
import kjk::odyssey_shadows::{LEAST_SOURCE, SUN_RADIUS, box_occlusion, capsule_occlusion};
import kjk::odyssey_brdf::{ggx_spec};
@if(HAS_PAINT_COAT) import kjk::odyssey_skin::{skin_curv, skin_diffuse_n, skin_diffuse_weight, skin_params};
@if(EYE_SURFACE) import kjk::odyssey_eye::{kind_diffuse_weight};
@if(HAIR_SURFACE) import kjk::odyssey_hair::{HAIR_PASSED, kind_diffuse_weight};

// Where each room's set `b` direct-light receiving scale starts (`fitted_lights::SCALES_AT`),
// where the grid's cells start (`fitted_lights::CELLS_AT`), and the strongest colour a list holds.
const FITTED_SCALES: u32 = 520u;
const FITTED_CELLS: u32 = 648u;
const FITTED_COLOUR_MOST: f32 = 4.0;

@if(FITTED_LIGHTS) {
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
// characters and placeables near it, without them, and GGX specular.
struct Fitted {
    lit: vec3<f32>,
    whole: vec3<f32>,
    spec: vec3<f32>,
}

// At most this many fitted lights cast shadows at one fragment: the ones
// that give it the most.
const FITTED_CAST: u32 = 3u;
// At `Shadows = Low`, trace at most two fitted lights per fragment while keeping
// the real capsule occlusion loops.
const FITTED_CAST_LOW: u32 = 2u;
// A fitted light's source is this wide across its half (metres).
const FITTED_SOURCE: f32 = 0.16;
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
            let number = ray_number(hit.instance_custom_data, hit.geometry_index);
            let block = ray_blocks_fitted(number, position, direction, distance, near, block_rooms);
            soft_block = ray_layers(soft_block, block, number);
            if soft_block >= 0.99 {
                rayQueryConfirmIntersection(&query);
            }
        }
        let hit = rayQueryGetCommittedIntersection(&query);
        return select(1.0 - soft_block, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
    }
}
    let cos_s = cos(source);
    let sin_s = sin(source);
    var casters = near.at;
    var kept = 1.0;
    for (var k = 0u; k < near_count(near); k++) {
        let caster = caster_at(casters[k]);
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = caster.sphere.w + max(ahead, 0.0) * source;
        if ahead <= -caster.sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        var lit = 1.0;
        let first = caster.lights.y;
        let end = capsules_end(first, caster.lights.z);
        for (var j = first; j < end; j++) {
            lit *= 1.0 - capsule_occlusion(position, direction, distance, source, cos_s, sin_s, capsule_at(j));
            if lit <= 0.002 {
                break;
            }
        }
        if lit < 0.999 {
            let gap = max(length(centre) - caster.sphere.w, 0.0);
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
    let none = Fitted(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    let head = fitted[0];
    if head.x == 0u {
        return none;
    }
    let frame = bitcast<vec4<f32>>(fitted[1]);
    let cell = floor((position.xz - frame.xy) * frame.z);
    if cell.x < 0.0 || cell.y < 0.0 || cell.x >= f32(head.x) || cell.y >= f32(head.y) {
        return none;
    }
    let listed = fitted_word(FITTED_CELLS + u32(cell.y) * head.x + u32(cell.x));
    let count = listed & 0xfffu;
    if count == 0u {
        return none;
    }
    var trace_rooms = false;
@if(RAY_QUERIES) {
    trace_rooms = block_rooms && shadows.rays != 0u;
}
    let casts = near.count != 0u || near.boxes != 0u || trace_rooms;
    let cast_limit = select(FITTED_CAST, FITTED_CAST_LOW, shadows.low != 0u);
    // The lights that give the most: the way to each with how far it is,
    // and what it gives with how much that weighs.
    var ways: array<vec4<f32>, 3>;
    var gives: array<vec4<f32>, 3>;
    let first = head.z + 2u * (listed >> 12u);
    // The rooms whose lights reach this one. A mesh in no room takes all.
    var linked = vec4<u32>(0xffffffffu);
    if room < VIS_ROOMS {
        linked = fitted[2u + room];
    }
    var sum = vec3<f32>(0.0);
    var spec_sum = vec3<f32>(0.0);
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
        // The light's nearest point: on a strip, the nearest of its line.
        let way = unpack4x8snorm(rest.z);
        let half = place.w - radius;
        let to_light = away + way.xyz * clamp(-dot(away, way.xyz), -half, half);
        let square = dot(to_light, to_light);
        let edge = square / max(radius * radius, 1e-8);
        if edge >= 1.0 {
            continue;
        }
        let toward = to_light * inverseSqrt(max(square, 1e-8));
        var facing = 1.0;
        if has_normal {
            facing = wrap + (1.0 - wrap) * max(0.0, dot(normal, toward));
        }
        // A fitting's light shines mostly out of its fitting. What is
        // beside or behind it keeps a third, so the panel a lamp sits in
        // does not go black.
        var cone = 1.0;
        if way.w > 0.0 {
            let out = -dot(unpack4x8snorm(rest.w).xyz, toward);
            cone = 0.33 + 0.67 * smoothstep(way.w - 0.5, way.w + 0.1, out);
        }
        // `fight_falloff`, from the squares.
        let window = 1.0 - edge * edge;
        let falloff = window * window / (1.0 + edge / (FIGHT_CORE * FIGHT_CORE));
        let colour = vec3<f32>(vec3<u32>(rest.x, rest.x >> 10u, rest.x >> 20u) & vec3<u32>(1023u));
        let sun_mask = select(1.0, shadow_sunlit, radius >= SUN_RADIUS);
        var given = colour * (falloff * facing * cone * sun_mask);
@if(HAS_PAINT_COAT) {
        if skin_params.x > 0.001 && has_normal {
            let s_w = skin_diffuse_weight(skin_diffuse_n, toward, view_dir, wrap, skin_params.x, skin_curv);
            given = colour * s_w * (falloff * cone * sun_mask);
        }
}
@if(EYE_SURFACE || HAIR_SURFACE) {
        if has_normal {
            given = colour * kind_diffuse_weight(toward) * (falloff * cone * sun_mask);
        }
}
        sum = sum + given;
        if do_spec && has_normal {
            let spec_sun_mask = select(1.0, spec_sunlit, radius >= SUN_RADIUS);
            spec_sum = spec_sum + colour * (falloff * cone * spec_sun_mask) * ggx_spec(spec_normal, view_dir, toward, roughness, f0);
        }
        if casts {
            // It takes the place of the weakest of the lights kept.
            var weakest = 0u;
            for (var k = 1u; k < cast_limit; k++) {
                if gives[k].w < gives[weakest].w {
                    weakest = k;
                }
            }
            let weight = dot(given, LUMA);
            if weight > gives[weakest].w {
                gives[weakest] = vec4<f32>(given, weight);
                ways[weakest] = vec4<f32>(toward, sqrt(square));
            }
        }
    }
    var lit = sum;
    if casts {
        var taken = vec3<f32>(0.0);
        var traced = 0.0;
        for (var k = 0u; k < cast_limit; k++) {
            if gives[k].w <= 0.0 {
                continue;
            }
            let source = max(atan(FITTED_SOURCE / max(ways[k].w, 1e-3)), LEAST_SOURCE);
            let kept = fitted_visibility(position, surface_normal, ways[k].xyz, ways[k].w, source, near, block_rooms);
@if(HAIR_SURFACE) {
            taken = taken + gives[k].xyz * ((1.0 - kept) * (1.0 - HAIR_PASSED));
} @else {
            taken = taken + gives[k].xyz * (1.0 - kept);
}
            traced = traced + gives[k].w;
        }
        // The lights not traced lose part of what the traced ones lose, so
        // a room of many lamps still shows a shadow.
        let more = min(FITTED_REST, dot(sum, LUMA) / max(traced, 1e-4));
        lit = sum - taken * more;
    }
    let scale = FITTED_COLOUR_MOST / 1023.0;
    let vis_ratio = select(1.0, saturate(dot(lit, LUMA) / max(dot(sum, LUMA), 1e-4)), casts && scale_spec_by_vis);
    return Fitted(max(lit, vec3<f32>(0.0)) * scale, sum * scale, max(spec_sum, vec3<f32>(0.0)) * (scale * vis_ratio));
}
}
