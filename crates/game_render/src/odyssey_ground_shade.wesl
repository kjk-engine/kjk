// The characters' shadows on the rooms in a crowd, taken from the plan of the
// ground (`shade_plan.rs`). It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{COMBAT_WRAP, LUMA, probe_list, shadows};
import kjk::odyssey_casters::{SHADOW_EASE, caster_at, caster_reach, plan_list, plan_over, plan_pair};
@if(FITTED_LIGHTS) import kjk::odyssey_fitted_lights::{
    FITTED_COLOUR_MOST, FITTED_SOURCE, fitted_colour, fitted_facing, fitted_linked, fitted_ray, fitted_reaches,
    fitted_way
};
import kjk::odyssey_room_shadow::{body_contact};
import kjk::odyssey_shadows::{LEAST_SOURCE, SUN_SOURCE, body_visibility, may_shade_caster};

// What the characters' shadows take from a point of a room.
struct GroundShade {
    // The light of the fitted lights that the bake holds, and of those that it
    // lacks (`fitted_lights::GridLight::live`).
    taken: vec3<f32>,
    live_taken: vec3<f32>,
    // How much of each of the area's two suns is left.
    suns: vec2<f32>,
    // How much is left of the light that is bounced about the room
    // (`contact_shade`).
    contact: f32,
}

// A point that no character shades.
fn no_shade() -> GroundShade {
    return GroundShade(vec3<f32>(0.0), vec3<f32>(0.0), vec2<f32>(1.0), 1.0);
}

// `shade_plan.rs`'s `TOUCHES` and the first of its `SUNS`, and the steps of a
// pair's strength.
const TOUCHES: u32 = 61u;
const FIRST_SUN: u32 = 62u;
const STRENGTH: f32 = 16.0;
const NO_LAMP: u32 = 64u;
// A shadow on ground this far below the character's own floor (metres) begins
// to fade, and by `LEDGE` it is gone. The plan lists no cell farther down.
const LEDGE_EASE: f32 = 0.2;
const LEDGE: f32 = 0.5;
// A pair names the capsules that shade the ground within this height of the
// ground under the character's feet (metres, `shade_plan.rs`'s `LEVEL`).
// `plan_over` names those that shade anything at any other height.
const LEVEL: f32 = 0.1;
// Where a lamp gives less light than this its shadows are gone, and they begin
// to fade where it gives twice as much. The plan lists no cell farther away
// (`shade_plan.rs`).
const FAINT: f32 = 0.03;
// How far away a sun is taken to be (metres), as `baked_sun_visibility`.
const SUN_DISTANCE: f32 = 100.0;

@if(FITTED_LIGHTS) {
// The four pixels of a square of two by two are drawn together, and each can
// ask how far its value is from its neighbour's (`dpdxFine`). So they can give
// each other what they found. `corner` is a pixel's place in its square.

// What the first pixel of the square has.
fn square_first(own: vec2<f32>, corner: vec2<f32>) -> vec2<f32> {
    let row = own - corner.x * dpdxFine(own);
    return row - corner.y * dpdyFine(row);
}

// What the four pixels of the square have together.
fn square_sum(own: vec3<f32>, corner: vec2<f32>) -> vec3<f32> {
    let row = 2.0 * own + (1.0 - 2.0 * corner.x) * dpdxFine(own);
    return 2.0 * row + (1.0 - 2.0 * corner.y) * dpdyFine(row);
}

// What the characters' shadows take from the point `position` of room `room`,
// on a surface that faces `normal` (0 when it has none), at the pixel `pixel`.
//
// The plan's cell under the point lists the characters that shade it and the
// lamps that they stand in front of, each lamp's together. Where the shadows
// of two characters from one lamp meet, the darker one counts.
//
// Next to a crowd a cell lists half a dozen lamps, and their shadows are soft.
// So each pixel of a square of four works out every fourth lamp, and all of
// them get the sum.
fn ground_shade(position: vec3<f32>, normal: vec3<f32>, room: u32, pixel: vec2<f32>) -> GroundShade {
    var shade = no_shade();
    let place = vec2<u32>(pixel) & vec2<u32>(1u);
    let corner = vec2<f32>(place);
    let mine = place.x + 2u * place.y;
    let list = vec2<u32>(square_first(vec2<f32>(plan_list(position)), corner) + 0.5);
    if list.y == 0u || dot(normal, normal) < 1e-8 {
        return shade;
    }
    let facing = normalize(normal);
    var turn = 3u;
    var last = NO_LAMP;
    let linked = fitted_linked(room);
    var lamp = NO_LAMP;
    var toward = vec3<f32>(0.0);
    var distance = 0.0;
    var source = 0.0;
    var sun = vec2<f32>(0.0);
    var shines = false;
    // The light of the lamp, once a character is found in front of it.
    var weighed = false;
    var given = vec3<f32>(0.0);
    var live = 0.0;
    var dark = 0.0;
    var at = list.x;
    let end = list.x + list.y;
    loop {
        // The next pair that is this pixel's. The pixels look for theirs side by
        // side, so that they then work them out at the same time.
        var pair = 0u;
        var limbs = 0u;
        while limbs == 0u && at < end {
            pair = plan_pair(at);
            let named = pair & 63u;
            turn = (turn + u32(named != last)) & 3u;
            last = named;
            if turn == mine {
                let slot = (pair >> 6u) & 31u;
                let level = shadows.plan_levels[slot / 4u][slot % 4u];
                limbs = select(plan_over(at, position), pair >> 16u, abs(level - position.y) < LEVEL);
            }
            at++;
        }
        if limbs == 0u {
            break;
        }
        let slot = (pair >> 6u) & 31u;
        let named = pair & 63u;
        if named == TOUCHES {
            shade.contact *= body_contact(position, facing, slot, limbs);
            continue;
        }
        if named != lamp {
            lamp = named;
            dark = 0.0;
            given = vec3<f32>(0.0);
            weighed = named >= FIRST_SUN;
            if weighed {
                sun = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), named == FIRST_SUN);
                toward = select(probe_list.sun2_way.xyz, probe_list.sun_way.xyz, named == FIRST_SUN);
                distance = SUN_DISTANCE;
                source = SUN_SOURCE;
                shines = dot(facing, toward) > 0.0;
            } else {
                let words = shadows.plan_lamps[2u * named + 1u];
                let way = fitted_way(bitcast<vec4<f32>>(shadows.plan_lamps[2u * named]), words.yz, position);
                distance = max(length(way), 1e-4);
                toward = way / distance;
                source = max(atan(FITTED_SOURCE / distance), LEAST_SOURCE);
                sun = vec2<f32>(0.0);
                shines = distance < bitcast<f32>(words.y) && fitted_reaches(words, linked);
            }
        }
        if !shines {
            continue;
        }
        if !may_shade_caster(slot, position, facing, room) {
            continue;
        }
        let lit = body_visibility(position, toward, distance, source, slot, limbs);
        if lit >= 0.999 {
            continue;
        }
        if !weighed {
            weighed = true;
            let words = shadows.plan_lamps[2u * named + 1u];
            let ray = fitted_ray(bitcast<vec4<f32>>(shadows.plan_lamps[2u * named]), words, position);
            given = fitted_colour(words.x) * (ray.arrives * fitted_facing(facing, toward, COMBAT_WRAP));
            given *= smoothstep(FAINT, 2.0 * FAINT, dot(given, LUMA) * FITTED_COLOUR_MOST / 1023.0);
            live = f32(words.z >> 31u);
        }
        let caster = caster_at(slot);
        let gap = max(length(caster.sphere.xyz - position) - caster.sphere.w, 0.0);
        let reach = caster_reach(caster);
        let below = bitcast<f32>(caster.tiles.z) - position.y;
        let ease = (1.0 - smoothstep(reach - SHADOW_EASE, reach, gap)) * (1.0 - smoothstep(LEDGE_EASE, LEDGE, below));
        let strength = f32((pair >> 11u) & 31u) / STRENGTH;
        let darker = max((1.0 - lit) * ease * strength - dark, 0.0);
        dark += darker;
        shade.taken += given * (darker * (1.0 - live));
        shade.live_taken += given * (darker * live);
        shade.suns -= sun * darker;
    }
    let scale = FITTED_COLOUR_MOST / 1023.0;
    shade.taken = square_sum(shade.taken * scale, corner);
    shade.live_taken = square_sum(shade.live_taken * scale, corner);
    let left = 1.0 - square_sum(vec3<f32>(1.0 - shade.suns, 1.0 - shade.contact), corner);
    shade.suns = left.xy;
    shade.contact = left.z;
    return shade;
}
}
