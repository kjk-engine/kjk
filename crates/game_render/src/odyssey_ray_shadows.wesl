// Shadows traced with ray queries. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::odyssey_bindings::{BOX_CASTS, CHAR_SELF_SHADOW_BIT, LUMA, boxes, lights, shadows};
@if(RAY_QUERIES) import kjk::odyssey_bindings::{ray_numbers, scene_rays};
import kjk::odyssey_light_list::{NO_OWNER};
import kjk::odyssey_casters::{
    BOXES, BOX_REACH, Near, SHADOW_EASE, box_at, box_distance, caster_at, caster_reach, inside_box,
    near_box_at, near_box_count, near_box_slot
};

@if(RAY_QUERIES) {

// Bits of an instance's number (`ray_structures.rs`). The low 10 bits are
// its owner's model. The next 6 are a character's place among the casters.
// `RAY_PROP` marks a placeable or a door, `RAY_DOOR` a door, and `RAY_ROOM`
// a merged structure of room meshes. `RAY_MERGED` marks a merged structure
// of placeables' or doors' meshes. Its low 16 bits (`RAY_BASE`) are then
// where its geometries' numbers start in `ray_numbers`. `RAY_HAIR` marks a
// character's hair cards.
const RAY_MODEL: u32 = 0x3ffu;
const RAY_PROP: u32 = 0x10000u;
const RAY_DOOR: u32 = 0x20000u;
const RAY_ROOM: u32 = 0x40000u;
const RAY_MERGED: u32 = 0x80000u;
const RAY_BASE: u32 = 0xffffu;
const RAY_HAIR: u32 = 0x100000u;
// The share of a light that one hair card stops. Three cards stop all of it, so
// a ray ends at the third.
const HAIR_CARD: f32 = 0.36;

// How much of a light is stopped past one more hit, which stops `block` of it
// on the mesh numbered `number`, where the hits before it stopped `stopped`. A
// ray meets a hair card where its texture is clear too, and does not know
// which. So each card stops a part, and only thick hair stops all.
fn ray_layers(stopped: f32, block: f32, number: u32) -> f32 {
    if (number & RAY_HAIR) != 0u {
        return min(stopped + HAIR_CARD * block, 1.0);
    }
    return max(stopped, block);
}

// The number of the mesh a hit is on, from the hit's instance's number
// `custom` and the hit's geometry `geometry`. A merged structure of
// placeables or doors holds many meshes, and each geometry's number is in
// `ray_numbers`. Every other instance's number is the mesh's own. A merged
// structure of rooms keeps `RAY_ROOM`, which is all a room's hit needs.
fn ray_number(custom: u32, geometry: u32) -> u32 {
    if (custom & RAY_MERGED) != 0u {
        return ray_numbers[min((custom & RAY_BASE) + geometry, max(arrayLength(&ray_numbers), 1u) - 1u)];
    }
    return custom;
}

@if(SHADOW_DEBUG) {
// `KJK_SHADOW_DEBUG=5` and 6 under Ultra: a ray from the camera to the
// fragment, and a bit past it, against the instances of the mask `mask`.
// Where it meets a structure, the fragment takes a colour from the mesh's
// number (`ray_number`), a little lighter or darker for each triangle.
// Elsewhere it is grey. With the mask 1 the characters, placeables and
// doors show in colour where their structures stand with them. With the
// mask 2 the rooms' meshes do, each in its own colour.
fn ray_debug(position: vec3<f32>, base: vec3<f32>, mask: u32) -> vec4<f32> {
    let to_fragment = position - view.world_position;
    let distance = length(to_fragment);
    var query: ray_query;
    // A mesh cut by a texture is not opaque, and its hits come as
    // candidates. Each is taken, so such a mesh shows whole.
    rayQueryInitialize(&query, scene_rays, RayDesc(0u, mask, 0.01, distance + 0.05, view.world_position, to_fragment / max(distance, 1e-4)));
    while rayQueryProceed(&query) {
        rayQueryConfirmIntersection(&query);
    }
    let hit = rayQueryGetCommittedIntersection(&query);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return vec4<f32>(vec3<f32>(0.15 + 0.35 * dot(base, LUMA)), 1.0);
    }
    // The rooms' meshes are geometries of a few merged structures, so the
    // rooms' view takes the colour from the instance's place and the
    // geometry's, one for each mesh.
    let number = select(ray_number(hit.instance_custom_data, hit.geometry_index), (hit.instance_index << 12u) + hit.geometry_index, mask == 2u);
    let hue = fract(f32((number * 2654435761u) >> 8u) / 16777216.0);
    let colour = clamp(abs(fract(vec3<f32>(hue) + vec3<f32>(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0, vec3<f32>(0.0), vec3<f32>(1.0));
    let shade = 0.7 + 0.3 * fract(f32(hit.primitive_index) * 0.618034);
    return vec4<f32>(colour * shade, 1.0);
}
}
}

@if(RAY_QUERIES) {
// The fragment's place on the screen, in pixels, for the noise that moves
// a shadow ray across a light's source each frame (`ray_noise`). The
// fragment shader sets it first.
var<private> ray_pixel: vec2<f32>;

// A sun's ray ends this far from the fragment (metres). No caster whose
// shadow falls on a fragment stands farther from it than that.
const RAY_REACH: f32 = 40.0;
// A ray starts this far from the fragment (metres).
const RAY_START: f32 = 0.002;
// A fight's light's ray starts this far off the surface along its normal,
// and ends this far short of the light (metres). The surface's own room
// mesh then does not stop it.
const RAY_LIFT: f32 = 0.03;
// The instances' masks. Characters carry one of bits 4..=7 (`16u << (slot & 3)`)
// in addition to bit 0 (`0xf0u` spans all 4 character buckets), rooms carry
// bit 1 (`2u`), placeables carry bits 0|2 (`5u`), and doors carry bits 0|2|3
// (`13u`). Narrowing masks lets hardware BVH traversal skip irrelevant geometry
// classes and ~75% of non-eligible characters without waking candidate shaders.
const RAY_CASTERS: u32 = 1u;
const RAY_WALLS: u32 = 3u;
const RAY_PROPS: u32 = 4u;
const RAY_ROOM_DOORS: u32 = 10u;
const RAY_CHARS: u32 = 0xf0u;

struct ConeEval {
    hits: u32,
    char_mask: u32,
    eligible_chars: u32,
    full_chars: u32,
    t_min: f32,
    t_max: f32,
}

// Conservative sphere-vs-cone test against `near` characters and placeables,
// plus precomputed bitmasks for O(1) candidate evaluation in `ray_blocks` and
// exact direction-independent `[t_min, t_max]` shell bounds (by the triangle
// inequality `|C - O| - R <= |P - O| <= |C - O| + R`) so non-fight shadow rays
// never traverse past the near casters/placeables that can block them.
fn near_cone_eval(
    position: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    tan_s: f32,
    near: Near,
    light_mask: u32,
) -> ConeEval {
    var hits = 0u;
    var char_mask = 0u;
    var eligible_chars = 0u;
    var full_chars = 0u;
    var t_min = 1e30;
    var t_max = 0.0;
    let sec_s = sqrt(1.0 + tan_s * tan_s);
    let allow_self = (lights.enhanced & CHAR_SELF_SHADOW_BIT) != 0u && near.owner != NO_OWNER;
    var cm = near.caster_mask;
    while cm != 0u {
        let ci = countTrailingZeros(cm);
        cm = cm & (cm - 1u);
        let caster = caster_at(ci);
        if light_mask != 0u && (caster.lights.x & light_mask) == 0u {
            continue;
        }
        let centre = caster.sphere.xyz - position;
        if allow_self && caster.lights.w == near.owner {
            // The fragment lies on this character, so a ray may meet it at
            // once, and nothing eases its shadow.
            eligible_chars = eligible_chars | (1u << ci);
            full_chars = full_chars | (1u << ci);
            char_mask = char_mask | (16u << (ci & 3u));
            hits = hits | 1u;
            t_min = RAY_START;
            t_max = max(t_max, length(centre) + caster.sphere.w + 0.35);
            continue;
        }
        let ahead = dot(centre, direction);
        let r_sph = caster.sphere.w + 0.15;
        if ahead > -r_sph && ahead < distance + r_sph {
            let perp = centre - direction * clamp(ahead, 0.0, distance);
            let r_cone = r_sph * sec_s + max(ahead, 0.0) * tan_s;
            if dot(perp, perp) <= r_cone * r_cone {
                let bit = 1u << ci;
                eligible_chars = eligible_chars | bit;
                char_mask = char_mask | (16u << (ci & 3u));
                hits = hits | 1u;
                let dist2 = dot(centre, centre);
                let full_r = caster.sphere.w + max(caster_reach(caster) - SHADOW_EASE, 0.0);
                if dist2 <= full_r * full_r {
                    full_chars = full_chars | bit;
                }
                let dist_c = sqrt(dist2);
                // Invariant: under Ultra, `shadows.rs` expands `caster.sphere`
                // with `HeldReach` + `HEM`; the extra 0.35 m slack absorbs any
                // skinned/cloth vertex swing outside the capsule sphere so
                // `[t_min, t_max]` stays conservative for non-fight shadow rays.
                let r_bound = caster.sphere.w + 0.35;
                t_min = min(t_min, max(dist_c - r_bound, RAY_START));
                t_max = max(t_max, dist_c + r_bound);
            }
        }
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(near_box_slot(near, k));
        if light_mask != 0u && (near_box.y & light_mask) == 0u {
            continue;
        }
        let b = boxes.boxes[min(near_box.x, BOXES - 1u)].centre;
        let centre = b.xyz - position;
        let ahead = dot(centre, direction);
        let r_sph = b.w + 0.15;
        if ahead <= -r_sph || ahead >= distance + r_sph {
            continue;
        }
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = r_sph * sec_s + max(ahead, 0.0) * tan_s;
        if dot(perp, perp) <= r_cone * r_cone {
            hits = hits | 2u;
            let dist_b = length(centre);
            // Same 0.35 m bounding slack for placeable meshes overhanging their
            // simplified bounding sphere `b.w`.
            let r_bound = b.w + 0.35;
            t_min = min(t_min, max(dist_b - r_bound, RAY_START));
            t_max = max(t_max, dist_b + r_bound);
        }
    }
    return ConeEval(hits, char_mask, eligible_chars, full_chars, t_min, t_max);
}

// Interleaved gradient noise of `pixel`: a number from 0 to 1 that changes
// from one pixel to the next in a pattern the temporal resolve blends well.
fn gradient_noise(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

// A number from 0 to 1 for the pixel `pixel`, with no pattern across the
// screen.
fn pixel_hash(pixel: vec2<f32>) -> f32 {
    let p = vec2<u32>(max(pixel, vec2<f32>(0.0)));
    var h = p.x * 1664525u + p.y * 1013904223u;
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) / 16777216.0;
}

// Three numbers from 0 to 1 for this fragment and this frame. The first is
// how far from the middle of a light's source a shadow ray goes, the second
// in which direction. The third eases a far caster's shadow (`ray_blocks`).
// The first two are gradient noises, the second over the pixel's place
// with its two sides swapped, so the two do not follow each other. Each
// moves with the frame's number, so the frames a pixel blends cover the
// source, and TAA or DLSS blends the rays into a soft edge.
fn ray_noise() -> vec3<f32> {
    let frame = globals.frame_count % 1024u;
    let moved = vec2<f32>(5.588238 * f32(frame % 64u));
    return vec3<f32>(
        gradient_noise(ray_pixel + moved),
        gradient_noise(ray_pixel.yx + vec2<f32>(31.0, 7.0) + moved),
        fract(pixel_hash(ray_pixel) + 0.618034 * f32(frame)),
    );
}

// Two numbers from 0 to 1 for the shadow ray to one of a fragment's fitted
// lamps, as the first two of `ray_noise`. `lamp` counts the fragment's traced
// lamps from 0. The lamps of one strip are blocked by the same body, and with
// the same numbers their errors added up. Here each lamp has its own numbers.
// The two also move by different steps from frame to frame. With the step
// `ray_noise` gives both of them, a pixel met only a narrow part of the lamp,
// and a soft shadow on a face kept a grid of dots (21 December 2026).
fn lamp_noise(lamp: u32) -> vec2<f32> {
    let frame = f32(globals.frame_count % 1024u);
    let own = f32(lamp);
    return vec2<f32>(
        fract(gradient_noise(ray_pixel) + 0.7548777 * frame + 0.3333333 * own),
        fract(gradient_noise(ray_pixel.yx + vec2<f32>(31.0, 7.0)) + 0.5698403 * frame + 0.618034 * own),
    );
}

// Whether a candidate hit on the mesh numbered `number` (`ray_number`)
// stops a ray from `position` toward the light whose bit is `lights`. This
// keeps step 2's rules. A hit on the fragment's own model is rejected. A
// character must be among the casters `near` the fragment. That leaves out
// the fragment's own character, a character whose shadow does not fall on
// the fragment's room, one a storey above it and one behind it. The light
// must cast from the character (`GpuCaster::lights`), which leaves out the
// lights that do not see it and a light within 0.4 m of its body. A
// placeable must be among the boxes near the fragment by the same rules,
// and the light must cast from its box. A caster's shadow eases away over
// the last of its reach, as `ease` against a noise of the frame. A room's
// mesh, and a door that is not the fragment's own, stop a fight's light
// (`fight`). A door stops no other light. Only a fight's ray meets a room.
fn ray_blocks(number: u32, position: vec3<f32>, near: Near, eligible_chars: u32, full_chars: u32, light_mask: u32, fight: bool) -> f32 {
    if (number & RAY_ROOM) != 0u {
        return select(0.0, 1.0, fight);
    }
    let model = number & RAY_MODEL;
    if (number & RAY_PROP) == 0u {
        let slot = (number >> 10u) & 63u;
        let bit = 1u << slot;
        if (eligible_chars & bit) == 0u {
            return 0.0;
        }
        if (full_chars & bit) != 0u {
            return 1.0;
        }
        let caster = caster_at(slot);
        let gap = max(length(caster.sphere.xyz - position) - caster.sphere.w, 0.0);
        let reach = caster_reach(caster);
        return 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
    }
    // A model number of 1,024 or more keeps only its low 10 bits in the
    // instance's number. A placeable whose low bits are the fragment's own
    // is left out, so a body never shades itself, at the cost of a missing
    // shadow in the rare case of two such models side by side.
    if near.owner != NO_OWNER && model == (near.owner & RAY_MODEL) {
        return 0.0;
    }
    if (number & RAY_DOOR) != 0u {
        return select(0.0, 1.0, fight);
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(near_box_slot(near, k));
        if (near_box.z & RAY_MODEL) != model {
            continue;
        }
        if light_mask != 0u && (near_box.y & light_mask) == 0u {
            return 0.0;
        }
        let b = box_at(near_box.x);
        let gap = max(length(b.centre.xyz - position) - b.centre.w, 0.0);
        return 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
    }
    return 0.0;
}

// How much of a light along `direction`, `distance` away and `source`
// radians across its half, reaches `position` past the casters `near`
// it, using stratified rays and analytical distance fade.
fn ray_visibility(position: vec3<f32>, normal: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, near: Near, light_mask: u32, fight: bool, ray_samples: u32) -> f32 {
    // Declared here, not in the loop: naga's Metal output fails on a ray
    // query declared in a nested block.
    var query: ray_query;
    let tan_s = tan(source);
    let eval = near_cone_eval(position, direction, distance, tan_s, near, light_mask);
    let cone_hits = eval.hits;
    let eligible_chars = eval.eligible_chars;
    let full_chars = eval.full_chars;
    if !fight && cone_hits == 0u {
        return 1.0;
    }
    let room_doors_only = fight && cone_hits == 0u;
    let opaque_room_doors = room_doors_only && near.owner == NO_OWNER;
    let base_mask = eval.char_mask
        | select(0u, RAY_PROPS, (cone_hits & 2u) != 0u)
        | select(0u, RAY_ROOM_DOORS, fight);
    let ray_flags = select(0u, RAY_FLAG_FORCE_OPAQUE, opaque_room_doors)
        | RAY_FLAG_TERMINATE_ON_FIRST_HIT;
    let ray_mask = select(base_mask, RAY_ROOM_DOORS, opaque_room_doors);
    let noise = ray_noise();
    let side = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(direction.x) > 0.9));
    let across = normalize(cross(direction, side));
    let up = cross(across, direction);
    let char_self_on = (lights.enhanced & CHAR_SELF_SHADOW_BIT) != 0u && !fight;
    let char_self = char_self_on && near.owner != NO_OWNER;
@if(HAIR_SURFACE) {
    // The strands' own pattern hides the grain of a few rays, and cards lie
    // over one another, so each pixel of hair is traced more than once.
    let eff_samples = clamp(ray_samples, 1u, 2u);
} @else {
    let eff_samples = select(ray_samples, max(ray_samples, 8u), char_self_on);
}
    let inv_samples = 1.0 / f32(eff_samples);
    let has_n = dot(normal, normal) > 1e-8;
    // Ultra requires temporal AA (FSR/DLSS/TAA), which blends temporally jittered
    // rays (`ray_noise`) across frames. Stationary sun/room shadows and the
    // brightest combat light trace 2 opposed rays; secondary combat lights trace 1;
    // character self-shadow mode stratifies 8 samples across equal-area annuli
    // and quadrants for clean single-frame studio penumbrae.
    // Keep the trip count uniform-dependent so the shader compiler emits one
    // BVH traversal loop instead of unrolling two full copies per call site.
    let n_samples = select(eff_samples, 0u, shadows.debug == 0xffffffffu);
    var vis_sum = 0.0;
    for (var s = 0u; s < n_samples; s++) {
        var r: vec2<f32>;
        if eff_samples <= 2u {
            r = select(vec2<f32>(noise.x, noise.y), vec2<f32>(1.0 - noise.x, fract(noise.y + 0.5)), s == 1u);
        } else {
            let strata_r = (f32(s) + fract(noise.x + 0.618034 * f32(s))) * inv_samples;
            let strata_a = fract(noise.y + (f32(s) + 0.5) * inv_samples);
            r = vec2<f32>(strata_r, strata_a);
        }
        let turn = 6.2831853 * r.y;
        let offset = (across * cos(turn) + up * sin(turn)) * (sqrt(r.x) * tan_s);
        let way = direction + offset;
        let length_of_way = max(length(way), 1e-6);
        var toward = way / length_of_way;
        var reach = min(distance * length_of_way, RAY_REACH);
        var origin = position;
        var start = RAY_START;
        if fight {
            // The point of the source this sample's ray goes to, seen from the
            // lifted start.
            let lift = normal * (RAY_LIFT * select(-1.0, 1.0, dot(normal, toward) >= 0.0));
            let light_at = position + toward * reach;
            origin = position + lift;
            let path = light_at - origin;
            let path_length = length(path);
            toward = path / max(path_length, 1e-4);
            reach = path_length - RAY_LIFT;
            start = select(RAY_START, RAY_LIFT, dot(normal, normal) < 1e-8);
            if reach <= start {
                vis_sum = vis_sum + 1.0;
                continue;
            }
        } else {
            if char_self {
                if has_n {
                    let ndotl_s = dot(normal, toward);
                    if ndotl_s < 0.0 {
                        let back_t = clamp(-ndotl_s, 0.0, 0.35);
                        let t_vec = toward - normal * ndotl_s;
                        let t_len = length(t_vec);
                        let tang = select(vec3<f32>(0.0), t_vec / t_len, t_len > 1e-4);
                        origin = position + normal * (0.004 + back_t * 0.012) + tang * (back_t * 0.020);
                    } else {
                        origin = position + normal * 0.004;
                    }
                }
                start = 0.0045;
            }
            start = max(start, eval.t_min);
            reach = min(reach, eval.t_max);
            if reach <= start {
                vis_sum = vis_sum + 1.0;
                continue;
            }
        }
        var soft_block = 0.0;
        rayQueryInitialize(&query, scene_rays, RayDesc(ray_flags, ray_mask, start, reach, origin, toward));
        while rayQueryProceed(&query) {
            let hit = rayQueryGetCandidateIntersection(&query);
            let number = ray_number(hit.instance_custom_data, hit.geometry_index);
            let block = ray_blocks(number, position, near, eligible_chars, full_chars, light_mask, fight);
            soft_block = ray_layers(soft_block, block, number);
            if soft_block >= 0.99 {
                rayQueryConfirmIntersection(&query);
            }
        }
        let hit = rayQueryGetCommittedIntersection(&query);
        vis_sum = vis_sum + select(1.0 - soft_block, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
    }
    return vis_sum * inv_samples;
}
}

@if(RAY_QUERIES) {
// Whether a candidate ray hit against `scene_rays` stops a fitted light's
// ray from reaching `position`. When `block_rooms` is true (hybrid characters
// and dynamic objects), walls/rooms and other closed doors also block rays.
fn ray_blocks_fitted(number: u32, position: vec3<f32>, direction: vec3<f32>, distance: f32, near: Near, eligible_chars: u32, full_chars: u32, block_rooms: bool) -> f32 {
    if (number & RAY_ROOM) != 0u {
        return select(0.0, 1.0, block_rooms);
    }
    let model = number & RAY_MODEL;
    if (number & RAY_PROP) == 0u {
        let slot = (number >> 10u) & 63u;
        let bit = 1u << slot;
        if (eligible_chars & bit) == 0u {
            return 0.0;
        }
        if (full_chars & bit) != 0u {
            return 1.0;
        }
        let caster = caster_at(slot);
        let gap = max(length(caster.sphere.xyz - position) - caster.sphere.w, 0.0);
        let reach = caster_reach(caster);
        return 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
    }
    if near.owner != NO_OWNER && model == (near.owner & RAY_MODEL) {
        return 0.0;
    }
    if (number & RAY_DOOR) != 0u {
        return select(0.0, 1.0, block_rooms);
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(near_box_slot(near, k));
        if (near_box.z & RAY_MODEL) != model {
            continue;
        }
        let b = box_at(near_box.x);
        if (b.tiles.z & BOX_CASTS) == 0u || inside_box(position, b)
            || box_distance(position + direction * distance, b) <= 0.0 {
            continue;
        }
        let gap = max(length(b.centre.xyz - position) - b.centre.w, 0.0);
        return 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
    }
    return 0.0;
}
}
