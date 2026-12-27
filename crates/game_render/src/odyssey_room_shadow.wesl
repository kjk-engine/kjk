// The room's shadow: a room's baked light kept off by characters and
// placeables. It is split out of the main surface shader, `odyssey.wesl`, which
// imports it.

import kjk::odyssey_bindings::{
    BOX_CASTS, GpuLight, LIGHT_COMBAT, LIGHT_SOURCE_ROOM_ANIMATED, MAX_LIGHTS, PROBE_SLOTS, boxes,
    probe_list, shadows
};
import kjk::odyssey_helpers::{max3};
import kjk::odyssey_light_list::{light_at, light_count, light_trial, reaches_room};
import kjk::odyssey_casters::{
    ALL_LIMBS, BOXES, BOX_REACH, CASTERS, Near, SHADOW_EASE, box_at, box_distance, capsule_at, capsules_end,
    caster_at, caster_reach, inside_box, limb_from, near_box_at, near_box_count, near_count
};
import kjk::odyssey_shadows::{
    BOX_CONTACT, CONTACT_DARKNESS, CONTACT_REACH, FILL_WEIGHT, OVERHEAD_SOURCE, OVERHEAD_WEIGHT,
    ROOM_KEPT, ROOM_LIGHT_DISTANCE, SKY_FILL, SUN_RADIUS, baked_sun_visibility, box_occlusion,
    capsule_occlusion, characters_only, light_visibility, near_lights_mask
};
import kjk::odyssey_ambient::{CONTACT_KEPT};
import kjk::odyssey_ground_shade::{GroundShade};
import kjk::odyssey_fitted_lights::{FITTED_BOX_SOURCE};

// The source of the room's light that model `model` keeps off the floor
// (`ProbeList::room_lights`): xyz the direction toward it, w how many
// radians it spans across its half. A model with no entry takes a source
// straight above, `OVERHEAD_SOURCE` wide. So does every model in Classic
// lighting, in an area without probes, and under `KJK_ROOM_SHADOW=up`.
fn room_light_of(model: u32) -> vec4<f32> {
    if model < PROBE_SLOTS {
        let room = probe_list.room_lights[min(model, PROBE_SLOTS - 1u)];
        if room.w > 0.0 {
            return room;
        }
    }
    return vec4<f32>(0.0, 1.0, 0.0, OVERHEAD_SOURCE);
}

// How much of the room's light reaches `position` past the characters and
// placeables `near` it. Each one blocks the source of its own room light
// (`room_light_of`), so each throws its shadow its own way. It is traced as
// `cone_visibility` traces a lamp, from every caster's capsules and every
// placeable's box. No tile is read.
fn room_light_visibility(position: vec3<f32>, near: Near) -> f32 {
    var casters = near.at;
    var kept = 1.0;
    for (var k = 0u; k < near_count(near); k++) {
        let caster = caster_at(casters[k]);
        let room = room_light_of(caster.lights.w);
        let direction = room.xyz;
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, ROOM_LIGHT_DISTANCE);
        let r_cone = caster.sphere.w + max(ahead, 0.0) * room.w;
        if ahead <= -caster.sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        let cos_s = cos(room.w);
        let sin_s = sin(room.w);
        var lit = 1.0;
        let first = caster.lights.y;
        let end = capsules_end(first, caster.lights.z);
        for (var j = first; j < end; j++) {
            lit *= 1.0 - capsule_occlusion(position, direction, ROOM_LIGHT_DISTANCE, room.w, cos_s, sin_s, capsule_at(j));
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
        let near_box = near_box_at(placeables[k]);
        let box_idx = near_box.x;
        let box_sphere = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
        let room = room_light_of(near_box.z);
        let direction = room.xyz;
        // Under the fitted lights' trials a placeable's source is at least
        // `FITTED_BOX_SOURCE` wide, so its shadow is soft away from its foot.
        var source = room.w;
        if light_trial() != 0u {
            source = max(source, FITTED_BOX_SOURCE);
        }
        let centre = box_sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, ROOM_LIGHT_DISTANCE);
        let r_cone = box_sphere.w + max(ahead, 0.0) * source;
        if ahead <= -box_sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        let b = box_at(box_idx);
        if (b.tiles.z & BOX_CASTS) == 0u || inside_box(position, b) {
            continue;
        }
        let gap = max(length(centre) - b.centre.w, 0.0);
        let ease = 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
        kept *= 1.0 - box_occlusion(position, direction, ROOM_LIGHT_DISTANCE, source, b) * ease;
        if kept <= 0.002 {
            return 0.0;
        }
    }
    return kept;
}

// What a surface keeps of the light bounced about the room where a
// character's body nearly meets it. That is under the feet, beside a body
// lying on the floor, and behind a back against a wall.
fn contact_shade(position: vec3<f32>, normal: vec3<f32>, near: Near) -> f32 {
    var casters = near.at;
    var kept = 1.0;
    for (var k = 0u; k < near_count(near); k++) {
        kept *= body_contact(position, normal, casters[k], ALL_LIMBS);
    }
    var placeables = near.box_at;
    for (var k = 0u; k < near_box_count(near); k++) {
        let box_idx = near_box_at(placeables[k]).x;
        let centre = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
        let reach = centre.w + CONTACT_REACH;
        let to_box = centre.xyz - position;
        if dot(to_box, to_box) >= reach * reach {
            continue;
        }
        let facing_raw = dot(normal, to_box);
        if facing_raw <= 0.0 {
            continue;
        }
        let b = box_at(box_idx);
        if (b.tiles.z & BOX_CASTS) == 0u {
            continue;
        }
        let clearance = box_distance(position, b);
        // The floor under a placeable, inside the box's sunken base, is as
        // dark as the floor at the box's side (`inside_box`).
        if clearance >= CONTACT_REACH || inside_box(position, b) {
            continue;
        }
        let facing = min(facing_raw * inverseSqrt(max(dot(to_box, to_box), 1e-8)), 1.0);
        let near_box = 1.0 - smoothstep(0.0, CONTACT_REACH, clearance);
        kept *= 1.0 - CONTACT_DARKNESS * BOX_CONTACT * facing * near_box;
    }
    return kept;
}

// What a surface keeps of that light beside the capsules `limbs`
// (`limb_from`) of the character `slot` alone.
fn body_contact(position: vec3<f32>, normal: vec3<f32>, slot: u32, limbs: u32) -> f32 {
    let caster = min(slot, CASTERS - 1u);
    let sphere = shadows.casters[caster].sphere;
    let reach = sphere.w + CONTACT_REACH;
    let off = position - sphere.xyz;
    if dot(off, off) >= reach * reach {
        return 1.0;
    }
    var kept = 1.0;
    let first = shadows.casters[caster].lights.y;
    let end = capsules_end(first, shadows.casters[caster].lights.z);
    for (var j = limb_from(limbs, first, first); j < end; j = limb_from(limbs, first, j + 1u)) {
        let capsule = capsule_at(j);
        let a = capsule.a.xyz;
        let ba = capsule.b.xyz - a;
        let s = saturate(dot(position - a, ba) / max(dot(ba, ba), 1e-8));
        let to_body = a + ba * s - position;
        let facing_raw = dot(normal, to_body);
        if facing_raw <= 0.0 {
            continue;
        }
        let radius = capsule.a.w;
        let max_d = radius + CONTACT_REACH;
        let gap2 = dot(to_body, to_body);
        if gap2 >= max_d * max_d {
            continue;
        }
        let inv_gap = inverseSqrt(max(gap2, 1e-8));
        let gap = gap2 * inv_gap;
        let clearance = gap - radius;
        let facing = min(facing_raw * inv_gap, 1.0);
        let near_body = 1.0 - smoothstep(0.0, CONTACT_REACH, clearance);
        let seen = min(1.0, (radius * radius) / max(gap2, 1e-8));
        kept *= 1.0 - CONTACT_DARKNESS * facing * near_body * seen;
    }
    return kept;
}

// What `light` weighs in `room_shadow` at `position` of `room` facing
// `normal`, or zero when it does not light the point.
fn room_light_weight(light: GpuLight, position: vec3<f32>, normal: vec3<f32>, room: u32) -> vec3<f32> {
    if light.kind.x != 0u
        || light.kind.z == LIGHT_COMBAT
        || light.kind.w == LIGHT_SOURCE_ROOM_ANIMATED
        || !reaches_room(light, room)
    {
        return vec3<f32>(0.0);
    }
    let radius = light.position_radius.w;
    let to_light = light.position_radius.xyz - position;
    let dist2 = dot(to_light, to_light);
    if dist2 >= radius * radius {
        return vec3<f32>(0.0);
    }
    let inv_dist = inverseSqrt(max(dist2, 1e-8));
    let facing = max(0.0, dot(normal, to_light * inv_dist));
    if facing <= 0.0 {
        return vec3<f32>(0.0);
    }
    let distance = dist2 * inv_dist;
    let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
    let reach = 1.0 - smoothstep(0.9 * radius, radius, distance);
    let weight = light.color_multiplier.rgb * (light.color_multiplier.w * falloff * reach * facing);
    if max3(weight) < 1e-3 {
        return vec3<f32>(0.0);
    }
    return weight;
}

// A room's baked light `lighting` at `position` of room `room`, with the
// characters' shadows on it. The lightmap is taken to hold the light of
// each light of the list that lights the point, and light bounced about
// the room. Each light's share of the lightmap is its weight over all the
// weights. A light's weight is how much it would light the point by
// fixed-function lighting, from its colour, falloff and facing. A shadow
// takes the share of each light it blocks, so it never takes more than the
// lightmap holds. It always leaves `ROOM_KEPT` of the baked light. A
// fight's light is not in the lightmap, so its shadow is taken where its
// light is added (`combat_lights`).
//
// `sunlit` is the share of the suns that reaches the point, where the
// lightmap knows it, and 1 elsewhere. A sun's shadow takes that share of the
// sun's light alone: in the shade of a house the sun gives nothing, so a
// character there blocks nothing of it.
//
// A `planned` surface takes `shade` in place of the shadows of the characters
// `near` (`odyssey_ground_shade.wesl`). Without a lightmap it has no light of
// the list in `lighting`, and only the bodies that touch it darken that.
fn room_shadow(position: vec3<f32>, normal: vec3<f32>, room: u32, lighting: vec3<f32>, near: Near, sunlit: f32, baked_room: bool, planned: bool, shade: GroundShade) -> vec3<f32> {
    if planned && !baked_room {
        return lighting * mix(1.0, shade.contact, CONTACT_KEPT);
    }
    var cast_near = near;
    if baked_room {
        cast_near = characters_only(near);
    }
    if !planned && cast_near.count == 0u && cast_near.boxes == 0u {
        return lighting;
    }
    var weights = vec3<f32>(FILL_WEIGHT);
    var blocked = vec3<f32>(0.0);
@if(FITTED_LIGHTS) {
    // Baked outdoor areas store their exact directional suns in `probe_list.sun_way`
    // (`sun_curve.w < 0.5`); trace character shadows directly along those directions
    // rather than relying on legacy AreaLights that may sit at a different angle or be evicted.
    let use_probe_suns = baked_room && probe_list.sun_way.w > 0.5 && probe_list.sun_curve.w < 0.5;
    if use_probe_suns {
        let facing1 = max(0.0, dot(normal, probe_list.sun_way.xyz));
        let weight1 = probe_list.sun_colour.rgb * facing1;
        if max3(weight1) >= 1e-3 {
            weights = weights + weight1 * (1.0 + SKY_FILL);
            if sunlit > 1e-3 {
                var vis1 = shade.suns.x;
                if !planned {
                    vis1 = baked_sun_visibility(position, normal, probe_list.sun_way.xyz, cast_near);
                }
                blocked = blocked + weight1 * sunlit * (1.0 - vis1);
            }
        }
        if probe_list.sun2_way.w > 0.5 {
            let facing2 = max(0.0, dot(normal, probe_list.sun2_way.xyz));
            let weight2 = probe_list.sun2_colour.rgb * facing2;
            if max3(weight2) >= 1e-3 {
                weights = weights + weight2 * (1.0 + SKY_FILL);
                if sunlit > 1e-3 {
                    var vis2 = shade.suns.y;
                    if !planned {
                        vis2 = baked_sun_visibility(position, normal, probe_list.sun2_way.xyz, cast_near);
                    }
                    blocked = blocked + weight2 * sunlit * (1.0 - vis2);
                }
            }
        }
    }
}
    var cast_mask = 0u;
    if !baked_room {
        cast_mask = near_lights_mask(cast_near);
        let n_lights = light_count();
        var mask = cast_mask;
        for (var step = 0u; step < MAX_LIGHTS; step++) {
            if mask == 0u {
                break;
            }
            let i = firstTrailingBit(mask);
            mask = mask & (mask - 1u);
            if i >= n_lights {
                break;
            }
            let light = light_at(i);
            let weight = room_light_weight(light, position, normal, room);
            if max3(weight) == 0.0 {
                continue;
            }
            let radius = light.position_radius.w;
            weights = weights + weight;
            if radius >= SUN_RADIUS {
                weights = weights + weight * SKY_FILL;
            }
            // Only the baked trial knows a share below 1 (`FITTED_LIGHTS`).
@if(FITTED_LIGHTS) {
            let reaches = select(1.0, sunlit, radius >= SUN_RADIUS);
} @else {
            let reaches = 1.0;
}
            blocked = blocked + weight * reaches * (1.0 - light_visibility(i, light, position, normal, cast_near));
        }
    }
    // The room's light, kept off a surface that faces up. Its weight is
    // the same whichever way each caster's source lies. It traces every
    // capsule and box near, so Shadows at Low leaves it out.
    let up = OVERHEAD_WEIGHT * saturate(normal.y);
@if(FITTED_LIGHTS) {
    let do_overhead = !baked_room && up > 0.0 && shadows.low == 0u;
} @else {
    let do_overhead = up > 0.0 && shadows.low == 0u;
}
    if do_overhead {
        let overhead = room_light_visibility(position, cast_near);
        weights = weights + vec3<f32>(up);
        blocked = blocked + vec3<f32>(up * (1.0 - overhead));
    }
    // Non-casting lights only normalize `taken` when something is actually
    // blocked (or debug mode 2 asks for total weights).
    if !baked_room && (max3(blocked) > 0.0 || shadows.debug == 2u) {
        let n_lights = light_count();
        for (var i = 0u; i < n_lights; i++) {
            if (cast_mask & (1u << i)) != 0u {
                continue;
            }
            let light = light_at(i);
            let weight = room_light_weight(light, position, normal, room);
            if max3(weight) == 0.0 {
                continue;
            }
            weights = weights + weight;
            if light.position_radius.w >= SUN_RADIUS {
                weights = weights + weight * SKY_FILL;
            }
        }
    }
    let taken = lighting * blocked / weights;
    // `KJK_SHADOW_DEBUG=2`: red is the share of the light blocked, green
    // the weight of all the lights, blue how many characters are near.
    if shadows.debug == 2u {
        return vec3<f32>(max3(blocked / weights), max3(weights), f32(cast_near.count) / 6.0);
    }
    var contact = shade.contact;
    if !planned {
        contact = contact_shade(position, normal, cast_near);
    }
    return max(lighting - taken, lighting * ROOM_KEPT) * mix(1.0, contact, CONTACT_KEPT);
}
