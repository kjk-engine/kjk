// Rock walls: the rock wall's surface, and the micro-shadow of its cracks. It
// is split out of the main surface shader, `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{LUMA};
@if(GROUND_LAYERS && ROCK_WALL && BARK) import kjk::tone::{decode_22, encode_22};
@if(GROUND_LAYERS && ROCK_WALL) import kjk::odyssey_ground::{
    GroundPixel, ground_shading_normal, ground_surface_at, ground_value_noise, ground_wander
};
@if(GROUND_LAYERS && ROCK_WALL) import kjk::ground_compose::{
    GroundParams, ground, ground_surface_sampler
};
import kjk::odyssey_micro_shadow::{surface_open};

@if(GROUND_LAYERS && ROCK_WALL) {
// The colours that the rock and the bark take on by wear, water and growth
// (`kjk_game::shading_file::WallLook`, in the same order, which says what each
// one is). An area's mod sets them in `shading/<area>.toml`. No colour that
// suits one area alone belongs in this file.
struct WallLook {
    foot_soil: vec4<f32>,
    stain: vec4<f32>,
    lichen: vec4<f32>,
    root_wet: vec4<f32>,
    bark_crack: vec4<f32>,
    bark_moss: vec4<f32>,
    bark_lichen: vec4<f32>,
    bark_plain: vec4<f32>,
    bark_plain_share: vec4<f32>,
    bark_caps: vec4<f32>,
    bark_caps_light: vec4<f32>,
    bark_mid: vec4<f32>,
    bark_foot_wet: vec4<f32>,
    bark_sheen: vec4<f32>,
    bark_sky: vec4<f32>,
    bark_shade: vec4<f32>,
    bark_moss_sky: vec4<f32>,
    bark_lichen_sky: vec4<f32>,
}

// The rock wall's own params and texture arrays (`material::WallBound`),
// bound alongside the area's ground (`GroundBound` at 52..59) so the soil
// bank at the foot of the wall runs the exact same ground shader as the path.
struct WallBuffer {
    params: GroundParams,
    look: WallLook,
    @if(!BARK) roots: array<u32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(60) var<storage, read> wall: WallBuffer;
@group(constants::MATERIAL_BIND_GROUP) @binding(61) var wall_surfaces: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(62) var wall_surfaces_pbr: texture_2d_array<f32>;

@if(!BARK && !OWN_SURFACE) {
// Half-metre cells in game coordinates. Each reference points at a position,
// a packed normal and radius, and the next reference (hanging_strands.rs).


fn root_contact(world: vec3<f32>, face: vec3<f32>) -> vec2<f32> {
    let mask = wall.roots[0];
    if mask == 0u {
        return vec2<f32>(0.0);
    }
    let p = vec3<f32>(world.x, -world.z, world.y);
    let n = vec3<f32>(face.x, -face.z, face.y);
    let cell = bitcast<vec3<u32>>(vec3<i32>(floor(p * 2.0)));
    let key = (cell.x * 73856093u) ^ (cell.y * 19349663u) ^ (cell.z * 83492791u);
    var link = wall.roots[1u + (key & mask)];
    var weight = vec2<f32>(0.0);
    while link != 0u {
        let i = wall.roots[link];
        link = wall.roots[link + 1u];
        let anchor = bitcast<vec3<f32>>(vec3<u32>(wall.roots[i], wall.roots[i+1u], wall.roots[i+2u]));
        let d = p - anchor;
        let packed = unpack4x8unorm(wall.roots[i+3u]);
        let radius = packed.w * 0.255;
        if dot(d, d) < radius * radius {
            let normal = packed.xyz * 2.0 - 1.0;
            let alignment = smoothstep(0.25, 0.80, dot(n, normal));
            let gap = abs(dot(d, normal));
            let seat = alignment * (1.0 - smoothstep(0.018, 0.068, gap));
            let r = length(d) / radius;
            let core = 1.0 - smoothstep(0.20, 0.67, r);
            let damp = 1.0 - smoothstep(0.48, 1.0, r);
            weight = max(weight, seat * vec2<f32>(core, damp));
        }
    }
    return weight;
}
}

// A rock wall's shading normal in Bevy space (`wall_surface`), and how much
// of the area's ground shader (`ground_surface_at`) covers the pixel so
// `odyssey.wesl` applies `ground_shadow` to the soil bank too.
var<private> wall_hit_normal: vec3<f32>;
// A ground piece's own surface (`OWN_SURFACE`), which takes the rock's place.
var<private> wall_own: WallLayer;
var<private> wall_foot_share: f32;
// Drained share of the wet bank, zero on the floor and on bare rock.
var<private> wall_porous: f32;
// Whether `wall_layer` projects along thirteen directions (`wall_layer_many`),
// and the smooth and triangle normals it weighs them by.
var<private> wall_many: bool = false;
var<private> wall_face: vec3<f32> = vec3<f32>(0.0, 1.0, 0.0);
var<private> wall_tri: vec3<f32> = vec3<f32>(0.0, 1.0, 0.0);

// `contact` is how far the pixel stands from the floor, from 0 on it to 1 at
// twice the height of the soil bank at the wall's foot, which ends at 0.5
// (`wall_shape::tangents`), 1 on a wall that does not carry it.
fn wall_surface(world: vec3<f32>, mesh_uv: vec2<f32>, lit: f32, bias: f32, face: vec3<f32>, eye: vec3<f32>, contact: f32) -> GroundPixel {
    let sharp = exp2(bias);
    let dx = dpdx(world) * sharp;
    let dy = dpdy(world) * sharp;
    let flat_game = vec2<f32>(world.x, -world.z);
    let across = dpdx(flat_game) * sharp;
    let along = dpdy(flat_game) * sharp;
    let s = select(vec3<f32>(-1.0), vec3<f32>(1.0), face >= vec3<f32>(0.0));
    var slope = pow(abs(face), vec3<f32>(wall.params.wall.y));
@if(!BARK && !OWN_SURFACE) {
    // Smooth normals on sandstone shelves can point up on a sheer face.
    // Suppress projections that collapse along the triangle's steep axis.
    let wind = ground.hex_look.zw;
    wall_many = false;
    if dot(wind, wind) > 0.0001 {
        let area = cross(dx, dy);
        if wall.params.look.x > 0.5 {
            // A face tilted toward all three axes stretches every axis
            // projection by 1.5 to 1.7 times, and the stretches cross
            // into streaks. Sandstone with a baked atlas samples its
            // tiled pictures along thirteen directions instead
            // (`wall_layer_many`), weighted by the smooth normal so the
            // weights do not jump where two triangles meet.
            wall_many = true;
            wall_face = face;
            wall_tri = area / max(length(area), 1.0e-12);
        } else {
            let axis = abs(area) / max(length(area), 1.0e-12);
            // A small share of the smooth normal keeps adjacent projections
            // continuous when the mesh turns across a large triangle.
            let reliable = smoothstep(vec3<f32>(0.01), vec3<f32>(0.25), axis);
            let filtered = slope * mix(vec3<f32>(0.24), vec3<f32>(1.0), reliable);
            let fallback = 1.0 - smoothstep(0.0, 0.35, dot(filtered, vec3<f32>(1.0)));
            slope = mix(filtered, axis * axis, 0.28 * fallback);
        }
    }
}
@if(BARK) {
    let rock = bark_layer(world, face, eye, sharp);
}
@if(!BARK && OWN_SURFACE) {
    let rock = wall_own;
}
@if(!BARK && !OWN_SURFACE) {
    let rock = wall_layer(world, dx, dy, s, slope, 0, wall.params.tiles.x, wall.params.wall_macro.w, wall.params.wall.w, 7.0);
}
    var out = GroundPixel(rock.colour, vec2<f32>(0.0), rock.roughness, rock.occlusion);
    var bent = rock.bent;
    // The rock's hollows see less of the sky.
@if(BARK) {
    // Keep mid-height fractured bark ledges readable (3-tier depth gradation)
    // while darkening deep fissure cores; let directional `bark_shadow` carve
    // the deepest contrast instead of pre-crushing everything to ink-black.
    let plate = smoothstep(0.05, 0.44, rock.height);
    let concave = smoothstep(0.06, 0.52, bark_px_crest);
    out.occlusion *= mix(0.26, 1.0, plate) * mix(0.76, 1.0, concave);
    // Warm multi-bounce cavity approximation inside deep organic bark cracks.
    let cav_t = 1.0 - out.occlusion;
    out.colour *= mix(vec3<f32>(1.0), wall.look.bark_crack.rgb, 0.36 * cav_t);
} @else {
    out.occlusion *= mix(0.5, 1.0, rock.height);
}
    var height = rock.height;
    // A ground piece has its own detail at its own scale: no cliff joints.
@if(OWN_SURFACE) {
    let big_joints = false;
} @else {
    let big_joints = wall.params.wall_macro.x > 0.5;
}
    let uv_dx = dpdx(mesh_uv) * sharp;
    let uv_dy = dpdy(mesh_uv) * sharp;
    if big_joints {
        var big: WallLayer;
        if wall.params.look.x > 0.5 {
            big = wall_atlas(mesh_uv, uv_dx, uv_dy, dx, dy, face);
        } else {
            big = wall_layer(world, dx, dy, s, slope, 1, wall.params.tiles.y, 1.0, 0.1 * wall.params.wall.w, 2.0);
        }
        out.colour *= mix(vec3<f32>(1.0), 2.0 * big.colour, wall.params.wall_macro.y);
        out.occlusion *= mix(1.0, big.occlusion, wall.params.wall_macro.y);
        bent += big.bent * wall.params.wall_macro.z;
        height = mix(height, big.height, 0.4);
    }
@if(!BARK && !OWN_SURFACE) {
    // Dry, wind-shaped sandstone with a baked UV atlas. Resolve the fine
    // laminae in world space so the grain can cross an atlas seam.
    if wall.params.look.x > 0.5 && dot(wind, wind) > 0.0001 && big_joints {
        let footprint = max(length(dx), length(dy));
        let near_detail = 1.0 - smoothstep(0.008, 0.032, footprint);
        let bedding = world.y + dot(flat_game, vec2<f32>(0.054, -0.033));
        let dip = ground_value_noise(flat_game * 0.82 + vec2<f32>(0.0, bedding * 0.6));
        let chips = ground_value_noise(flat_game * 7.3 + vec2<f32>(bedding * 3.2, 0.0));
        let phase = (bedding + 0.086 * dip + 0.012 * chips) * 11.6;
        let split = abs(fract(phase) - 0.5);
        let exposed = (1.0 - smoothstep(0.5, 0.9, abs(face.y))) * smoothstep(0.24, 0.72, chips);
        let line = (1.0 - smoothstep(0.012, 0.145, split)) * exposed * near_detail;
        out.colour *= 1.0 - 0.12 * line;
        bent.y += 0.14 * line * sign(0.5 - fract(phase));
        if near_detail > 0.0 {
            let grit = wall_layer(world, dx, dy, s, slope, 0, wall.params.tiles.x * 6.7, 1.0, -1.0, 3.0);
            let fleck = clamp(1.0 + 0.63 * (grit.height - 0.5), 0.79, 1.21);
            out.colour *= mix(1.0, fleck, near_detail);
            bent += grit.bent * (0.75 * near_detail);
            out.roughness = mix(out.roughness, grit.roughness, 0.32 * near_detail);
        }
    }
}
    // The soil bank at the foot of the wall is soil all over; above it the
    // soil thins out on the rock along a ragged line, highest in the rock's
    // hollows.
    let ragged = ground_wander(world.xz * 2.3 + vec2<f32>(world.y * 1.7, 5.3)) - 0.5;
@if(BARK) {
    // On a tree, soil laps up the vertical skirt where the trunk meets the
    // ground, while the rounded tops of spreading roots keep their own dark
    // wet bark and moss instead of turning into floor mud 25 cm above ground.
    let root_top = smoothstep(0.18, 0.62, face.y);
    let bark_contact = contact * mix(1.0, 4.5, root_top);
    let foot = 1.0 - smoothstep(0.45, 0.78, bark_contact - 0.2 * ragged - 0.15 * (0.5 - height));
    bark_foot_share = foot;
} @else {
    // Break the line of deposited earth where it climbs into rock
    // recesses. Fade the variation out below the slope and above the bank.
    let bank_shoulder = smoothstep(0.23, 0.46, contact) * (1.0 - smoothstep(0.72, 0.96, contact));
    let fragments = ground_value_noise(flat_game * 5.3 + vec2<f32>(world.y * 3.2, 0.0));
    let bank_drift = ground_value_noise(flat_game * 1.6) - 0.5;
    // Contact spans twice the local bank height. Carry mud higher
    // into recesses without coating the cliff where contact saturates.
    // A small displacement setting still allows a full covering of mud.
    // Reserve the original blend for loose stones.
@if(OWN_SURFACE) {
    let soil_strength = wall.params.blend.x;
} @else {
    let soil_strength = smoothstep(0.0, 0.35, wall.params.blend.x);
}
    let deposit = soil_strength * bank_shoulder
        * (0.14 + 0.60 * bank_drift + 0.39 * (fragments - 0.5) + 0.32 * (0.5 - height));
    let foot = 1.0 - smoothstep(0.45, 0.78, contact - 0.2 * ragged - 0.15 * (0.5 - height) - deposit);
}
    let has_floor = ground.blend.z > 0.5;
    // Fallback soil texture for rock ledges (and for the foot when an area has
    // no ground file).
    var soil = WallLayer(wall.look.foot_soil.rgb, 0.85, 1.0, 0.5, vec3<f32>(0.0));
@if(BARK) {
    if wall.params.look.w > 0.5 && !has_floor && foot > 0.001 {
        soil = wall_layer(world, dx, dy, s, slope, i32(wall.params.look.w) - 1, wall.params.tiles.w, 1.0, 1.0, 5.0);
    }
} @else {
    if wall.params.look.w > 0.5 {
        soil = wall_layer(world, dx, dy, s, slope, i32(wall.params.look.w) - 1, wall.params.tiles.w, 1.0, 1.0, 5.0);
    }
}
    let shaded = normalize(face + select(mix(bent, soil.bent, foot), bent, has_floor));
    // Stains: where rain has run down the steep faces for years, the rock
    // is darker in long thin streaks, wet or dry, most in its hollows. The
    // water itself comes from the area's weather (`wet_surface`).
@if(BARK) {
    let streak = bark_streaks(bark_hit.xy, height) * (1.0 - smoothstep(0.55, 0.85, abs(face.y)));
}
@if(!BARK && OWN_SURFACE) {
    // No rain runs down a stone for metres.
    let streak = 0.0;
}
@if(!BARK && !OWN_SURFACE) {
    let streak = wall_streaks(world, face) * (1.0 - smoothstep(0.5, 0.85, abs(face.y)));
}
    let stain = wall.params.wall_wet.y * streak * mix(1.0, 0.6, height);
@if(BARK) {
    bark_px_height = height;
    bark_px_streak = streak;
}
    out.colour *= mix(vec3<f32>(1.0), wall.look.stain.rgb, stain);
    // Soil up the wall: it gathers on the faces that look up, in clumps,
    // more in the hollows than on the bumps, and rain leaves faint stains
    // of it in its streaks.
    let ledge = smoothstep(0.3, 0.7, shaded.y) * mix(0.5, 1.0, 1.0 - height);
    let patches = smoothstep(0.35, 0.65, ground_wander(world.xz * 1.1 + vec2<f32>(world.y * 0.6, 8.7)));
@if(BARK) {
    // Cliff-ledge mud does not sit on upright bark plates or streaks.
    let dirt = 0.0;
}
@if(!BARK && OWN_SURFACE) {
    // A stone's top is its own rock with moss, and only a little soil in
    // patches: soil over a whole top read as a lump of mud.
    let dirt = clamp(0.2 * ledge * patches, 0.0, 1.0);
}
@if(!BARK && !OWN_SURFACE) {
    let dirt = clamp(ledge * patches + 0.25 * streak * patches, 0.0, 1.0);
}
    out.colour = mix(out.colour, soil.colour, 0.85 * dirt);
    out.roughness = mix(out.roughness, soil.roughness, dirt);
@if(!BARK) {
    // Lichen: pale grey-green crusts in round patches a hand to half a
    // metre across, on the rock that stays dry. It takes the bumps that
    // stand out, and keeps off the stains, the soil, the ledges and the
    // hollows, where water and moss win.
    if wall.params.wall_wet.x > 0.0 {
        let blots = ground_wander(world.xz * 5.3 + vec2<f32>(world.y * 4.1, 6.2));
        let fine = ground_wander(world.xz * 11.3 + vec2<f32>(world.y * 7.9, 2.4));
        let dry = (1.0 - streak) * (1.0 - foot) * (1.0 - dirt)
            * smoothstep(0.4, 0.7, height) * (1.0 - smoothstep(0.55, 0.85, shaded.y));
        let want = wall.params.wall_wet.x * dry;
        let crust = smoothstep(0.66, 0.72, blots + 0.25 * (fine - 0.5) + 0.3 * (want - 0.5));
        let share = crust * min(2.0 * want, 1.0);
        let pale = vec3<f32>(dot(out.colour, LUMA)) * wall.look.lichen.rgb + vec3<f32>(0.004);
        out.colour = mix(out.colour, pale, 0.75 * share);
        out.roughness = mix(out.roughness, 0.92, share);
    }
}
    // Moss on ledges and on faces that look up, in clumps a few metres
    // across, filling the rock's hollows before it covers its bumps.
    var normal = shaded;
    var bank_moss = 0.0;
@if(!BARK && !OWN_SURFACE) {
    // Gentle shelves higher up can also have a low contact.
    let high_shelf = smoothstep(0.29, 0.36, contact) * smoothstep(0.62, 0.91, face.y);
    let damp = select(0.0, soil_strength, has_floor) * (1.0 - high_shelf)
        * smoothstep(0.03, 0.22, contact) * (1.0 - smoothstep(0.72, 0.96, contact));
}
    if wall.params.wall_wet.z > 0.0 {
@if(BARK) {
        // On a tree, moss grows thick at the foot, up to `shade[0].z` metres
        // over it, and climbs higher in ragged tongues along the grain, on
        // the faces that look up most. It is read along the tree's own
        // coordinates, and fills the furrows before it covers the plates.
        var moss = bark_moss_layer(i32(wall.params.wall_wet.w));
        // Separate the wet moss from bark in shade. Keep the colour tied to
        // reflected light and temper the exposed root tops facing the sky.
        let bark_lin = decode_22(max(out.colour, vec3<f32>(0.0)));
        let moss_lin = decode_22(max(moss.colour, vec3<f32>(0.0)));
        let bark_luma = dot(bark_lin, LUMA);
        let moss_luma = max(dot(moss_lin, LUMA), 1.0e-4);
        let olive_lin = mix(vec3<f32>(moss_luma), moss_lin, wall.look.bark_moss.w) * wall.look.bark_moss.rgb;
        let olive_luma = max(dot(olive_lin, LUMA), 1.0e-4);
        let up_damp = mix(1.0, 0.52, smoothstep(0.18, 0.72, face.y));
        let target_luma = clamp(moss_luma, 1.65 * bark_luma + 0.012, 2.45 * bark_luma + 0.019) * up_damp;
        moss.colour = encode_22(max(olive_lin * (target_luma / olive_luma), vec3<f32>(0.0)));
        moss.occlusion = mix(1.0, moss.occlusion, 0.72);
        let reach = bark_moss_reach();
        let want = wall.params.wall_wet.z * reach * (1.0 - foot);
        let share = smoothstep(0.3, 0.6, want + 0.45 * (moss.height - height) + 0.25 * (0.5 - height));
} @else {
        let up = smoothstep(0.25, 0.6, shaded.y) * smoothstep(-0.25, 0.2, face.y) * mix(1.0, 0.4, height);
        let clumps = smoothstep(0.35, 0.65, ground_wander(world.xz * 1.8 + vec2<f32>(world.y * 0.7, 3.1)));
        let moss = wall_layer(world, dx, dy, s, slope, i32(wall.params.wall_wet.w), wall.params.tiles.z, 1.0, 1.0, 5.0);
@if(OWN_SURFACE) {
        // Fallen stones are small enough to sit entirely inside a cliff
        // moss patch. Break the margin across their crowns and leave the
        // buried contact and the steeper broken faces exposed.
        let islands = ground_wander(world.xz * 6.4 + vec2<f32>(world.y * 3.2, 1.7));
        let crown = smoothstep(0.18, 0.75, shaded.y) * smoothstep(0.0, 0.52, face.y);
        let cover = crown * smoothstep(0.28, 0.69, islands + 0.18 * clumps);
        let want = wall.params.wall_wet.z * (max(up * clumps, cover) + 0.2 * dirt) * (1.0 - foot);
} @else {
        // Carry the ledge moss down through the soil transition in broken
        // patches.
        let colony = 0.43 * clumps + 0.57 * fragments + 0.35 * (moss.height - height);
        bank_moss = damp * smoothstep(0.38, 0.69, colony) * smoothstep(0.0, 0.72, wall.params.wall_wet.z);
        let want = wall.params.wall_wet.z * (up * clumps + 0.2 * dirt) * (1.0 - foot) + bank_moss;
}
        let share = smoothstep(0.35, 0.6, want + 0.35 * (moss.height - height));
}
@if(BARK) {
        bark_px_moss = share;
}
        out.colour = mix(out.colour, moss.colour, share);
        out.roughness = mix(out.roughness, moss.roughness, share);
        out.occlusion = mix(out.occlusion, moss.occlusion, share);
        let moss_normal = normalize(face + moss.bent);
        normal = normalize(mix(shaded, moss_normal, share));
    }
@if(BARK) {
    // Cool crusts spread over the exposed plates beside the moss. Sample
    // across and up the bark so the colonies follow the trunk around a bend.
    if wall.params.wall_wet.x > 0.0 {
        let tile = wall.params.tiles.x / bark_repeat_scale();
        let p = bark_hit.xy * vec2<f32>(1.0, wall.params.shade[1].x) / tile;
        let flake = ground_value_noise(p * 33.0 + vec2<f32>(1.7, 9.4));
        let colony = ground_value_noise(p * 3.2 + vec2<f32>(3.6, 8.2));
        let edge = ground_value_noise(p * 13.0) - 0.5;
        let side = smoothstep(-0.65, 0.72, dot(face.xz, BARK_DAMP_SIDE));
        let low = 1.0 - smoothstep(1.4, 5.2, bark_rise);
        let plate = mix(0.34, 1.0, smoothstep(0.12, 0.51, height)) * (1.0 - 0.59 * bark_px_moss);
        let field = colony + 0.28 * edge + 0.23 * (flake - 0.5) + 0.15 * low * side;
        let coverage = smoothstep(0.55, 0.71, field) * plate * (1.0 - dirt)
            * wall.params.wall_wet.x * mix(0.52, 1.0, low);
        bark_px_lichen = coverage;
        let grey = clamp(0.45 + 0.65 * dot(out.colour, LUMA) + 0.25 * flake, 0.0, 0.88);
        out.colour = mix(out.colour, grey * wall.look.bark_lichen.rgb, coverage);
        out.roughness = mix(out.roughness, 0.91, coverage);
    }
}
    // Over tens of metres the rock's colour and roughness wander, so its
    // repeats do not line up far away. (The ground shader already wanders its
    // own soil, so this runs on the rock before blending the floor in.)
    let flat = vec2<f32>(world.x + 0.6 * world.y, -world.z + 0.8 * world.y);
    let wander = ground_wander(flat) * 2.0 - 1.0;
    let drift = ground_wander(flat * 0.61 + vec2<f32>(17.3, 5.1)) * 2.0 - 1.0;
    out.colour *= 1.0 + wall.params.look.z * wander;
    out.colour *= vec3<f32>(1.0 + 0.5 * wall.params.look.z * drift, 1.0, 1.0 - 0.5 * wall.params.look.z * drift);
    out.roughness = clamp(out.roughness + 0.4 * wall.params.look.z * wander, 0.05, 1.0);
    // Seen edge on, the rock's bumps hide its cracks, so the cracks'
    // occlusion fades as the view grazes the wall.
    let graze = smoothstep(0.0, 0.45, abs(dot(eye, face)));
@if(BARK) {
    // Vertical bark fissures stay deeply shadowed even along a trunk's flanks.
    out.occlusion = mix(1.0, out.occlusion, mix(0.78, 1.0, graze));
    // Downward-facing undersides of bark plates face the dark forest floor.
    out.occlusion *= mix(0.72, 1.0, smoothstep(-0.65, 0.25, normal.y));
} @else {
    out.occlusion = mix(1.0, out.occlusion, mix(0.35, 1.0, graze));
    // In a canyon the sky is overhead: a bump tilted up sees more of it
    // than one tilted down.
    out.occlusion *= mix(0.4, 1.0, smoothstep(-0.7, 0.7, normal.y));
}
    // Foot of the wall: run the exact ground shader (`ground_surface_at`) so
    // the soil bank matches the path's own track mud, soil, moss and leaves
    // seamlessly, with a subtle dark crease where the rock rises out of it.
    var crease = smoothstep(0.30, 0.48, contact) * (1.0 - smoothstep(0.48, 0.68, contact));
    wall_foot_share = 0.0;
    if has_floor && foot > 0.001 {
        wall_foot_share = foot;
        var bed_face = face;
        var debris = 0.0;
@if(!BARK && !OWN_SURFACE) {
        // At the toe the displaced wall meets the floor at an angle.
        // Ease the relief and wet highlights onto the ramp together.
        // Leave vertical faces and overhangs in their original frame.
        let toe = (1.0 - smoothstep(0.05, 0.34, contact)) * smoothstep(0.10, 0.60, face.y);
        bed_face = normalize(mix(face, vec3<f32>(0.0, 1.0, 0.0), toe));
        // Debris settles in pockets on the shoulder. Keep the floor's
        // original scatter at the join and avoid stretching it up cliffs.
        let pocket = smoothstep(0.27, 0.73, ground_value_noise(flat_game * 1.85));
        let bank = soil_strength * smoothstep(0.02, 0.16, contact) * foot * (1.0 - high_shelf);
        debris = bank * mix(0.24, 1.0, pocket) * smoothstep(0.21, 0.65, face.y);
        // Keep the crease only in hollows where the cliff is exposed.
        crease *= 1.0 - 0.88 * bank;
        let grain = ground_value_noise(flat_game * 31.0 + vec2<f32>(world.y * 9.0, 0.0));
        wall_porous = bank * mix(0.42, 1.0, smoothstep(0.12, 0.81, grain + 0.23 * pocket));
}
        let floor_px = ground_surface_at(
            world,
            lit,
            flat_game,
            across,
            along,
            bed_face,
            eye,
            smoothstep(0.35, 0.75, bed_face.y),
            debris,
        );
        let relief = floor_px.normal * (1.0 + 0.48 * wall_porous);
        let floor_normal = ground_shading_normal(bed_face, relief);
        // Damp grains stay dark even where the continuous film drains.
        let mud = foot * (1.0 - 0.83 * bank_moss);
        out.colour = mix(out.colour, floor_px.colour * (1.0 - 0.24 * wall_porous), mud);
        out.roughness = mix(out.roughness, floor_px.roughness, mud);
        out.occlusion = mix(out.occlusion, floor_px.occlusion, mud);
        normal = normalize(mix(normal, floor_normal, mud));
    } else if !has_floor {
        out.colour = mix(out.colour, soil.colour, foot);
        out.roughness = mix(out.roughness, soil.roughness, foot);
        out.occlusion *= mix(1.0, 0.85, foot);
    }
    out.occlusion *= 1.0 - 0.25 * crease;
@if(!BARK && !OWN_SURFACE) {
    // Darken the damp cracks even where the soil gives way to rock.
    let damp_rock = damp * smoothstep(0.08, 0.82, fragments + 0.45 * (0.5 - height));
    out.colour *= 1.0 - 0.38 * damp_rock;
    out.roughness = mix(out.roughness, 0.89, damp_rock);
    // The nearest part of the rock is buried in draining silt. Even a
    // horizontal patch here should not mirror the sky under the overhang.
    let buried = soil_strength * (1.0 - smoothstep(0.55, 0.92, contact))
        * (1.0 - high_shelf * (1.0 - smoothstep(0.36, 0.46, contact)));
    wall_porous = max(wall_porous, max(buried, damp_rock));
    // Let the rock's relief interrupt the wet rim. Keep the shadow tight
    // under the wood and leave the soil transition alone.
    let roots = root_contact(world, face) * (1.0 - foot);
    let wet_edge = roots.y * (0.55 + 0.45 * (1.0 - height));
    out.occlusion *= 1.0 - 0.62 * roots.x;
    out.colour *= (1.0 - 0.23 * roots.x) * (vec3<f32>(1.0) - wall.look.root_wet.rgb * wet_edge);
    out.roughness = mix(out.roughness, min(out.roughness, 0.31), wet_edge);
}
    let cracks = out.occlusion;
    wall_hit_normal = normal;
    // What the rock mirrors: a crack sees little of the sky (Lagarde and
    // de Rousiers 2014), and a reflection that points into the wall sees
    // none (the horizon fade of Filament). Where the bank uses the exact
    // ground shader, keep `surface_open` at 1 so IBL and lighting match the
    // floor identically.
    let ndotv = max(dot(normal, eye), 0.0);
    let ao = clamp(out.occlusion, 0.1, 1.0);
    var spec_open = clamp(pow(ndotv + ao, exp2(-16.0 * out.roughness - 1.0)) - 1.0 + ao, 0.0, 1.0);
    let horizon = min(1.0 + dot(reflect(-eye, normal), face), 1.0);
    spec_open *= horizon * horizon;
    surface_open = mix(vec3<f32>(cracks, ao, spec_open), vec3<f32>(1.0), wall_foot_share);
    return out;
}
// How much rain runs down a steep face at `world`, from 0 to 1: thin
// streaks a metre or two apart and many metres long, projected along X and
// Z by the face's slope.
fn wall_streaks(world: vec3<f32>, face: vec3<f32>) -> f32 {
    let along_x = ground_value_noise(vec2<f32>(world.z * 1.3, world.y * 0.09 + world.z * 0.05));
    let along_z = ground_value_noise(vec2<f32>(world.x * 1.3, world.y * 0.09 + world.x * 0.05) + vec2<f32>(7.3, 1.7));
    let w = abs(face.x) / max(abs(face.x) + abs(face.z), 1.0e-4);
    let n = mix(along_z, along_x, w);
    let fade = ground_value_noise(vec2<f32>((world.x + world.z) * 0.2, world.y * 0.15) + vec2<f32>(2.1, 9.4));
    return smoothstep(0.6, 0.85, n) * smoothstep(0.3, 0.7, fade);
}
// One picture of a rock wall projected along the three axes: its colour,
// roughness, occlusion, height, and its normal map's tilt in Bevy space.
struct WallLayer {
    colour: vec3<f32>,
    roughness: f32,
    occlusion: f32,
    height: f32,
    bent: vec3<f32>,
}
// A baked macro layer uses the mesh's first UV set. Reconstruct the
// tangent frame from derivatives because wall tangents hold ground contact.
// V increases down the picture and the normal map's green points up.
fn wall_atlas(uv: vec2<f32>, ux: vec2<f32>, uy: vec2<f32>, dx: vec3<f32>, dy: vec3<f32>, face: vec3<f32>) -> WallLayer {
    // The whole part of u chooses the page (`macro_pages`). Page 0 is layer 1.
    let page = i32(floor(uv.x));
    let first = i32(wall.params.look.y);
    let last = i32(textureNumLayers(wall_surfaces)) - 1;
    let layer = select(1, min(first + page - 1, last), first > 0 && page > 0);
    let tex = wall_hex(uv, ux, uy, layer, 1.0, -1.0, 0.0);
    let direction = sign(ux.x * uy.y - ux.y * uy.x);
    let u = (dx * uy.y - dy * ux.y) * direction;
    let v = (dy * ux.x - dx * uy.x) * direction;
    let projected = u - face * dot(face, u);
    let tangent = projected * inverseSqrt(max(dot(projected, projected), 1.0e-24));
    let across = cross(face, tangent);
    let up = -across * sign(dot(across, v));
    let n = wall_tangent_normal(tex.pbr);
    return WallLayer(tex.colour.rgb, tex.pbr.b, tex.pbr.a, tex.colour.a, tangent * n.x + up * n.y);
}

// Picture `layer` at `tile` repeats a metre, projected along the world's
// three axes with weights `slope`, each projection hex tiled with hexagons
// `hex` repeats across that turn up to `turn` of a full turn. Each
// projection's UVs are turned so its normal map points the way the face
// does.
fn wall_layer(world: vec3<f32>, wdx: vec3<f32>, wdy: vec3<f32>, s: vec3<f32>, slope: vec3<f32>, layer: i32, tile: f32, hex: f32, turn: f32, contrast: f32) -> WallLayer {
    if wall_many {
        return wall_layer_many(world, wdx, wdy, layer, tile, hex, turn, contrast);
    }
    let p = world * tile;
    let dx = wdx * tile;
    let dy = wdy * tile;
    let tx = wall_hex(vec2<f32>(-s.x * p.z, -p.y), vec2<f32>(-s.x * dx.z, -dx.y), vec2<f32>(-s.x * dy.z, -dy.y), layer, hex, turn, contrast);
    let ty = wall_hex(vec2<f32>(p.x, s.y * p.z) + vec2<f32>(0.37, 0.71), vec2<f32>(dx.x, s.y * dx.z), vec2<f32>(dy.x, s.y * dy.z), layer, hex, turn, contrast);
    let tz = wall_hex(vec2<f32>(s.z * p.x, -p.y) + vec2<f32>(0.53, 0.19), vec2<f32>(s.z * dx.x, -dx.y), vec2<f32>(s.z * dy.x, -dy.y), layer, hex, turn, contrast);
    var w = slope * exp2(wall.params.wall.z * vec3<f32>(tx.colour.a, ty.colour.a, tz.colour.a));
    w /= max(w.x + w.y + w.z, 1.0e-5);
    var out: WallLayer;
    out.colour = tx.colour.rgb * w.x + ty.colour.rgb * w.y + tz.colour.rgb * w.z;
    out.roughness = tx.pbr.b * w.x + ty.pbr.b * w.y + tz.pbr.b * w.z;
    out.occlusion = tx.pbr.a * w.x + ty.pbr.a * w.y + tz.pbr.a * w.z;
    out.height = tx.colour.a * w.x + ty.colour.a * w.y + tz.colour.a * w.z;
    let nx = wall_tangent_normal(tx.pbr);
    let ny = wall_tangent_normal(ty.pbr);
    let nz = wall_tangent_normal(tz.pbr);
    let bent_x = vec3<f32>(0.0, nx.y, -s.x * nx.x);
    let bent_y = vec3<f32>(ny.x, 0.0, -s.y * ny.y);
    let bent_z = vec3<f32>(s.z * nz.x, nz.y, 0.0);
    out.bent = bent_x * w.x + bent_y * w.y + bent_z * w.z;
    return out;
}
// `wall_layer` projected along thirteen directions: the three axes, the six
// diagonals of a cube's edges and the four of its corners. Every face then
// has a direction within 28 degrees of its normal, so the nearest picture is
// stretched by at most 1.13 times where three axes stretched it up to 1.73
// times. Each direction weighs the smooth normal's alignment to the
// sixteenth power, and a direction under 4% of the weight is not sampled,
// so one to four directions are read, two or three on most faces. The
// triangle's own normal only removes a direction that meets the triangle
// almost edge on.
fn wall_layer_many(world: vec3<f32>, wdx: vec3<f32>, wdy: vec3<f32>, layer: i32, tile: f32, hex: f32, turn: f32, contrast: f32) -> WallLayer {
    let dirs = array<vec3<f32>, 13>(
        vec3<f32>(1.0, 0.0, 0.0),
        vec3<f32>(0.0, 1.0, 0.0),
        vec3<f32>(0.0, 0.0, 1.0),
        vec3<f32>(0.70710678, 0.70710678, 0.0),
        vec3<f32>(0.70710678, -0.70710678, 0.0),
        vec3<f32>(0.70710678, 0.0, 0.70710678),
        vec3<f32>(0.70710678, 0.0, -0.70710678),
        vec3<f32>(0.0, 0.70710678, 0.70710678),
        vec3<f32>(0.0, 0.70710678, -0.70710678),
        vec3<f32>(0.57735027, 0.57735027, 0.57735027),
        vec3<f32>(0.57735027, 0.57735027, -0.57735027),
        vec3<f32>(0.57735027, -0.57735027, 0.57735027),
        vec3<f32>(-0.57735027, 0.57735027, 0.57735027),
    );
    let p = world * tile;
    let dx = wdx * tile;
    let dy = wdy * tile;
    var w: array<f32, 13>;
    var sum = 0.0;
    for (var i = 0; i < 13; i++) {
        let edge_on = abs(dot(wall_tri, dirs[i]));
        w[i] = pow(abs(dot(wall_face, dirs[i])), 16.0) * smoothstep(0.15, 0.4, edge_on)
            + 1.0e-4 * pow(edge_on, 16.0);
        sum += w[i];
    }
    var out = WallLayer(vec3<f32>(0.0), 0.0, 0.0, 0.0, vec3<f32>(0.0));
    var total = 0.0;
    for (var i = 0; i < 13; i++) {
        let share = w[i] / max(sum, 1.0e-12) - 0.04;
        if share <= 0.0 {
            continue;
        }
        // The picture's frame: U level where it can be, V down the face.
        let d = dirs[i];
        let level = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(d.y) > 0.9);
        let t = normalize(cross(level, d));
        var b = cross(d, t);
        b = select(b, -b, b.y > 0.0);
        let shift = fract(vec2<f32>(f32(i) * 0.7548777, f32(i) * 0.5698403)) * 9.0;
        let tex = wall_hex(
            vec2<f32>(dot(p, t), dot(p, b)) + shift,
            vec2<f32>(dot(dx, t), dot(dx, b)),
            vec2<f32>(dot(dy, t), dot(dy, b)),
            layer, hex, turn, contrast);
        let h = share * exp2(wall.params.wall.z * tex.colour.a);
        let n = wall_tangent_normal(tex.pbr);
        out.colour += tex.colour.rgb * h;
        out.roughness += tex.pbr.b * h;
        out.occlusion += tex.pbr.a * h;
        out.height += tex.colour.a * h;
        // The normal map's Y points up the picture, against V.
        out.bent += (t * n.x - b * n.y) * h;
        total += h;
    }
    let k = 1.0 / max(total, 1.0e-6);
    out.colour *= k;
    out.roughness *= k;
    out.occlusion *= k;
    out.height *= k;
    out.bent *= k;
    return out;
}
// A rock picture's colour and pbr texels at one place.
struct WallTexel {
    colour: vec4<f32>,
    pbr: vec4<f32>,
}
// Picture `layer` at `uv` with hex tiling (Mikkelsen, "Practical Real-Time
// Hex-Tiling", JCGT 2022), so its repeats do not line up: the picture is
// cut into hexagons `hex` repeats apart, each shifted and turned by its own
// random amount (up to `turn` of a full turn), and where hexagons meet, the
// rock standing higher wins, sharply as `contrast` is high (7 for a
// rock's grain, 2 for a large picture whose features would show the
// hexagons' straight edges). The normal map's tilt is turned back with its
// hexagon. `turn` under 0 samples the picture plainly.
fn wall_hex(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, layer: i32, hex: f32, turn: f32, contrast: f32) -> WallTexel {
    if turn < 0.0 {
        return WallTexel(
            textureSampleGrad(wall_surfaces, ground_surface_sampler, uv, layer, ddx, ddy),
            textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, uv, layer, ddx, ddy));
    }
    let k = 1.0 / max(hex, 0.05);
    let g = uv * k;
    let skewed = vec2<f32>(g.x, -0.57735027 * g.x + 1.15470054 * g.y);
    let base = floor(skewed);
    var f = vec3<f32>(fract(skewed), 0.0);
    f.z = 1.0 - f.x - f.y;
    let s = step(0.0, -f.z);
    let s2 = 2.0 * s - 1.0;
    let bary = vec3<f32>(-f.z * s2, s - f.y * s2, s - f.x * s2);
    let verts = array<vec2<f32>, 3>(base + vec2<f32>(s, s), base + vec2<f32>(s, 1.0 - s), base + vec2<f32>(1.0 - s, s));
    var colours: array<vec4<f32>, 3>;
    var pbrs: array<vec4<f32>, 3>;
    for (var i = 0; i < 3; i++) {
        let v = verts[i];
        let centre = vec2<f32>(v.x, 0.5 * v.x + 0.8660254 * v.y) / k;
        var angle = abs(v.x * v.y) + abs(v.x + v.y) + 3.14159265;
        angle = angle - 6.2831853 * floor(angle / 6.2831853);
        if angle > 3.14159265 {
            angle -= 6.2831853;
        }
        angle *= turn;
        let cs = cos(angle);
        let sn = sin(angle);
        let shift = fract(sin(vec2<f32>(dot(v, vec2<f32>(127.1, 311.7)), dot(v, vec2<f32>(269.5, 183.3)))) * 43758.5453);
        let q = uv - centre;
        let st = vec2<f32>(q.x * cs + q.y * sn, -q.x * sn + q.y * cs) + centre + shift;
        let dx1 = vec2<f32>(ddx.x * cs + ddx.y * sn, -ddx.x * sn + ddx.y * cs);
        let dy1 = vec2<f32>(ddy.x * cs + ddy.y * sn, -ddy.x * sn + ddy.y * cs);
        colours[i] = textureSampleGrad(wall_surfaces, ground_surface_sampler, st, layer, dx1, dy1);
        var p = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, st, layer, dx1, dy1);
        let n = p.rg * 2.0 - 1.0;
        p = vec4<f32>(vec2<f32>(cs * n.x - sn * n.y, sn * n.x + cs * n.y) * 0.5 + 0.5, p.ba);
        pbrs[i] = p;
    }
    let heights = vec3<f32>(colours[0].a, colours[1].a, colours[2].a);
    var w = bary * mix(vec3<f32>(1.0), heights, 0.9 * contrast / 7.0);
    w = pow(max(w, vec3<f32>(0.0)), vec3<f32>(contrast));
    w /= max(w.x + w.y + w.z, 1.0e-6);
    return WallTexel(
        colours[0] * w.x + colours[1] * w.y + colours[2] * w.z,
        pbrs[0] * w.x + pbrs[1] * w.y + pbrs[2] * w.z);
}
// A normal map's texel (X and Y, OpenGL, in RG) as a normal in its
// picture's own frame: X along U, Y up the picture, Z out of it.
fn wall_tangent_normal(pbr: vec4<f32>) -> vec3<f32> {
    let xy = pbr.rg * 2.0 - 1.0;
    return vec3<f32>(xy, sqrt(max(1.0 - dot(xy, xy), 0.0)));
}
@if(BARK) {
// A tree's bark at the pixel (`surface_bark`): KOTOR's texture coordinates,
// how many repeats of the bark one unit of them covers, and how many metres
// the pixel stands over the tree's foot.
var<private> bark_uv: vec2<f32> = vec2<f32>(0.0);
var<private> bark_scale: f32 = 1.0;
var<private> bark_rise: f32 = 8.0;
// Where the parallax march stopped (`bark_layer`): its uv, how deep under
// the surface as a share of `shade[0].x`, and how much of the march counts
// (0 far away or seen edge on). Then the frame it marched in, and the uv's
// gradients, for the shadow toward the light (`bark_shadow`).
var<private> bark_hit: vec4<f32> = vec4<f32>(0.0);
var<private> bark_t: vec3<f32> = vec3<f32>(1.0, 0.0, 0.0);
var<private> bark_b: vec3<f32> = vec3<f32>(0.0, 1.0, 0.0);
var<private> bark_n: vec3<f32> = vec3<f32>(0.0, 0.0, 1.0);
var<private> bark_ddx: vec2<f32> = vec2<f32>(0.0);
var<private> bark_ddy: vec2<f32> = vec2<f32>(0.0);
// The bark at the pixel, for its wetness and its sheen after the rain has
// run (`bark_wet_roughness`, `bark_sky_sheen`): its height, local convex
// ridge crest (curvature), rain streaks, moss, wetness, open-sky exposure,
// and horizon sky visibility inside its furrows.
var<private> bark_px_height: f32 = 0.5;
var<private> bark_px_crest: f32 = 0.5;
var<private> bark_px_streak: f32 = 0.0;
var<private> bark_px_wick: f32 = 0.0;
var<private> bark_px_lichen: f32 = 0.0;
var<private> bark_px_moss: f32 = 0.0;
var<private> bark_foot_share: f32 = 0.0;
var<private> bark_wet: f32 = 0.0;
var<private> bark_sky_exp: f32 = 1.0;
var<private> bark_sky_vis: f32 = 1.0;
// Clean scanned plate normal without high-frequency micro-fibre jitter, for
// coherent liquid water-film reflections that bridge over 1-2 mm wood grain.
var<private> bark_wet_normal: vec3<f32> = vec3<f32>(0.0, 1.0, 0.0);
// How far the pixel is from the camera, in metres.
var<private> bark_cam_d: f32 = 0.0;
// The bark's coordinates at the pixel, in repeats of its picture, before
// the march, and their change across it.
var<private> bark_uv0: vec2<f32> = vec2<f32>(0.0);
// How strongly the wet meniscus and damp sky wrap mirror the overcast dome.
const BARK_SKY_RADIANCE: f32 = 4.6;
// How strongly the scan's bark normal counts up close and at mid-distance.
const BARK_FINE_RELIEF: f32 = 1.16;
const BARK_MID_RELIEF: f32 = 1.42;
// Bark repeat scale multiplier (1.25 = 1.25m around x 2.5m up, David's choice).
// `surface_bark::BARK_REPEAT_SCALE` must match it.
fn bark_repeat_scale() -> f32 {
    return 1.25;
}
// Self-shadowing weights for the baked dominant light (`dom_dir`) and overhead sky.
fn bark_shadow_weights() -> vec2<f32> {
    return vec2<f32>(0.78, 0.72);
}
// Where POM and plate self-shadowing fade out with camera distance, in metres.
const BARK_MARCH_NEAR: f32 = 6.0;
const BARK_MARCH_FAR: f32 = 16.0;
const BARK_SHADOW_NEAR: f32 = 10.0;
const BARK_SHADOW_FAR: f32 = 24.0;
// `surface_bark::BARK_RISE_M`, `RISE_FROM`, `RISE_SHARE` and `SCALE_STEPS`.
const BARK_RISE_M: f32 = 8.0;
const BARK_RISE_FROM: f32 = 0.001;
const BARK_RISE_SHARE: f32 = 0.997;
const BARK_SCALE_STEPS: f32 = 64.0;
// The parallax march's steps seen straight on and edge on.
const BARK_STEPS_FACING: f32 = 12.0;
const BARK_STEPS_GRAZING: f32 = 30.0;
const BARK_SHADOW_STEPS: f32 = 10.0;

// Reads the tree's bark frame from a corner's tangent and texture
// coordinates (`surface_bark::shaped`), and gives the pixel's `contact` for
// the soil at the foot.
fn bark_frame(tangent: vec4<f32>, uv: vec2<f32>, cam_d: f32) -> f32 {
    let w = abs(tangent.w);
    bark_uv = uv;
    bark_cam_d = cam_d;
    bark_scale = max(floor(w), 1.0) / BARK_SCALE_STEPS;
    bark_rise = clamp((fract(w) - BARK_RISE_FROM) / BARK_RISE_SHARE, 0.0, 1.0) * BARK_RISE_M;
    return clamp(bark_rise / (2.0 * max(wall.params.shade[0].w, 0.02)), 0.0, 1.0);
}

// The hexagons of the bark's picture at `uv`, `hex` repeats across. They do
// not turn, so the grain keeps its direction.
struct BarkCells {
    st0: vec2<f32>,
    st1: vec2<f32>,
    st2: vec2<f32>,
    bary: vec3<f32>,
}
fn bark_cells(uv: vec2<f32>, hex: f32) -> BarkCells {
    let g = uv / max(hex, 0.05);
    let skewed = vec2<f32>(g.x, -0.57735027 * g.x + 1.15470054 * g.y);
    let base = floor(skewed);
    var f = vec3<f32>(fract(skewed), 0.0);
    f.z = 1.0 - f.x - f.y;
    let s = step(0.0, -f.z);
    let s2 = 2.0 * s - 1.0;
    let bary = vec3<f32>(-f.z * s2, s - f.y * s2, s - f.x * s2);
    let verts = array<vec2<f32>, 3>(base + vec2<f32>(s, s), base + vec2<f32>(s, 1.0 - s), base + vec2<f32>(1.0 - s, s));
    var st: array<vec2<f32>, 3>;
    for (var i = 0; i < 3; i++) {
        let v = verts[i];
        let shift = fract(sin(vec2<f32>(dot(v, vec2<f32>(127.1, 311.7)), dot(v, vec2<f32>(269.5, 183.3)))) * 43758.5453);
        st[i] = uv + shift;
    }
    return BarkCells(st[0], st[1], st[2], bary);
}

// The hexagons' weights, the higher bark winning where they meet.
fn bark_weights(bary: vec3<f32>, heights: vec3<f32>) -> vec3<f32> {
    var w = bary * mix(vec3<f32>(1.0), heights, 0.9);
    w = pow(max(w, vec3<f32>(0.0)), vec3<f32>(7.0));
    return w / max(w.x + w.y + w.z, 1.0e-6);
}

// The bark's height at `uv`, from 0 in its deepest furrow to 1 on its ridges.
fn bark_height(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> f32 {
    if wall.params.wall.w < 0.0 {
        // Plain, with the large relief of the same picture under it.
        return textureSampleGrad(wall_surfaces, ground_surface_sampler, uv, 0, ddx, ddy).a;
    }
    let c = bark_cells(uv, wall.params.wall_macro.w);
    let h = vec3<f32>(
        textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st0, 0, ddx, ddy).a,
        textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st1, 0, ddx, ddy).a,
        textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st2, 0, ddx, ddy).a);
    return dot(bark_weights(c.bary, h), h);
}

// The bark's colour and data at `uv`.
fn bark_texel(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> WallTexel {
    if wall.params.wall.w < 0.0 {
        return WallTexel(
            textureSampleGrad(wall_surfaces, ground_surface_sampler, uv, 0, ddx, ddy),
            textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, uv, 0, ddx, ddy));
    }
    let c = bark_cells(uv, wall.params.wall_macro.w);
    let c0 = textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st0, 0, ddx, ddy);
    let c1 = textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st1, 0, ddx, ddy);
    let c2 = textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st2, 0, ddx, ddy);
    let w = bark_weights(c.bary, vec3<f32>(c0.a, c1.a, c2.a));
    let p0 = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, c.st0, 0, ddx, ddy);
    let p1 = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, c.st1, 0, ddx, ddy);
    let p2 = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, c.st2, 0, ddx, ddy);
    return WallTexel(c0 * w.x + c1 * w.y + c2 * w.z, p0 * w.x + p1 * w.y + p2 * w.z);
}

// The bark's picture read along the tree's texture coordinates, with the
// view's march through its height map (parallax occlusion mapping,
// Tatarchuk 2006) so its furrows sink into the trunk, refined with one
// secant step. `face` is the tree's smoothed normal. The tangent frame comes
// from the coordinates' change across the pixel (Schüler 2013). The normal
// of the same picture at `BARK_MACRO_SCALE` times its size lays large ribs
// under the fine bark (their normals reoriented onto each other,
// Barré-Brisebois and Hill 2012). The march fades out from
// `BARK_MARCH_NEAR` to `BARK_MARCH_FAR` metres and seen edge on.
fn bark_layer(world: vec3<f32>, face: vec3<f32>, eye: vec3<f32>, sharp: f32) -> WallLayer {
    let rep_scale = bark_repeat_scale();
    let tile = wall.params.tiles.x / rep_scale;
    let stretch = max(wall.params.shade[1].x, 0.1);
    let uv0 = bark_uv * (bark_scale / rep_scale) * vec2<f32>(1.0, 1.0 / stretch);
    bark_uv0 = uv0;
    let raw_dx = dpdx(uv0);
    let raw_dy = dpdy(uv0);
    let dp1 = dpdx(world);
    let dp2 = dpdy(world);
    let dp2_perp = cross(dp2, face);
    let dp1_perp = cross(face, dp1);
    let t_raw = dp2_perp * raw_dx.x + dp1_perp * raw_dy.x;
    let b_raw = dp2_perp * raw_dx.y + dp1_perp * raw_dy.y;
    let t = bark_dir(t_raw - face * dot(t_raw, face), vec3<f32>(1.0, 0.0, 0.0));
    let b = bark_dir(b_raw - face * dot(b_raw, face), cross(face, t));
    let ddx = raw_dx * sharp * 0.80;
    let ddy = raw_dy * sharp * 0.80;
    // The bark's repeats over a metre along `t` and along `b`.
    let per_m = vec2<f32>(tile, tile / stretch);
    let ve = vec3<f32>(dot(eye, t), dot(eye, b), dot(eye, face));
    bark_t = t;
    bark_b = b;
    bark_n = face;
    bark_ddx = ddx;
    bark_ddy = ddy;
    let has_depth = step(0.0001, wall.params.shade[0].x);
    let pom_dist = (1.0 - smoothstep(BARK_MARCH_NEAR, BARK_MARCH_FAR, bark_cam_d)) * has_depth;
    let shadow_dist = (1.0 - smoothstep(BARK_SHADOW_NEAR, BARK_SHADOW_FAR, bark_cam_d)) * has_depth;
    // Keep POM sculpted smoothly around the cylinder flanks without thin-trunk
    // edge smear, while persisting plate self-shadowing out to 10..24 m.
    let pom_fade = smoothstep(0.12, 0.34, ve.z) * pom_dist;
    let shadow_fade = smoothstep(0.03, 0.18, ve.z) * shadow_dist;
    var uv = uv0;
    var hit = 0.0;
    if pom_fade > 0.001 {
        // Offset limiting (Welsh 2004): clean grazing clamp with no slicing.
        let delta = -ve.xy / max(ve.z, 0.38) * per_m * wall.params.shade[0].x * pom_fade;
        let steps = mix(BARK_STEPS_GRAZING, BARK_STEPS_FACING, ve.z);
        let step_t = 1.0 / steps;
        var t_at = 0.0;
        var gap = -(1.0 - bark_height(uv0, ddx, ddy));
        if gap < 0.0 {
            var lo_t = 0.0;
            var hi_t = 1.0;
            var hit_found = false;
            for (var i = 0; i < 32; i++) {
                if f32(i) >= steps {
                    break;
                }
                let prev_t = t_at;
                t_at += step_t;
                gap = t_at - (1.0 - bark_height(uv0 + delta * t_at, ddx, ddy));
                if gap >= 0.0 {
                    lo_t = prev_t;
                    hi_t = t_at;
                    hit_found = true;
                    break;
                }
            }
            if hit_found {
                // Three binary refinement steps keep 4K fissure walls razor-clean.
                for (var r = 0; r < 3; r++) {
                    let mid = 0.5 * (lo_t + hi_t);
                    let mg = mid - (1.0 - bark_height(uv0 + delta * mid, ddx, ddy));
                    if mg >= 0.0 {
                        hi_t = mid;
                    } else {
                        lo_t = mid;
                    }
                }
                t_at = 0.5 * (lo_t + hi_t);
            }
            hit = clamp(t_at, 0.0, 1.0);
        }
        uv = uv0 + delta * hit;
    }
    bark_hit = vec4<f32>(uv, hit, shadow_fade);
    let texel = bark_texel(uv, ddx, ddy);
    var n = wall_tangent_normal(texel.pbr);
    let relief_gain = mix(BARK_FINE_RELIEF, BARK_MID_RELIEF, smoothstep(3.5, 11.0, bark_cam_d));
    n = normalize(vec3<f32>(n.xy * relief_gain, n.z));
    var height = texel.colour.a;
    var col = texel.colour.rgb;
    // Broad macro vertical-rib hierarchy (low-pass filtered with coarse mip
    // gradients so it carries ONLY smooth sweeping vertical trunk ribs, never
    // fine noise): gives bold structural ribs at gallery distance (6..20 m)
    // without scrambling the primary oak plates up close.
    let macro_uv = uv * vec2<f32>(0.46, 0.26) + vec2<f32>(0.29, 0.41);
    let macro_dx = ddx * vec2<f32>(2.4, 1.4);
    let macro_dy = ddy * vec2<f32>(2.4, 1.4);
    let macro_c = textureSampleGrad(wall_surfaces, ground_surface_sampler, macro_uv, 0, macro_dx, macro_dy);
    let macro_p = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, macro_uv, 0, macro_dx, macro_dy);
    let macro_n0 = wall_tangent_normal(macro_p);
    let macro_w = mix(0.28, 0.58, smoothstep(3.0, 11.0, bark_cam_d));
    let macro_n = normalize(vec3<f32>(macro_n0.x * macro_w, macro_n0.y * (0.45 * macro_w), 1.0));
    {
        // RNM: lay the primary scanned bark plates on top of the broad macro ribs.
        let tb = macro_n + vec3<f32>(0.0, 0.0, 1.0);
        let ub = n * vec3<f32>(-1.0, -1.0, 1.0);
        n = normalize(tb * dot(tb, ub) / tb.z - ub);
    }
    height = mix(height, macro_c.a, 0.14);
    // Record the coherent macro+meso plate normal before micro-fibre grain so
    // the liquid wet water film bridges over 1-2 mm fibres without sparkling.
    bark_wet_normal = normalize(t * n.x - b * n.y + face * n.z);
    // Coherent local curvature from a coarser mip at the exact same uv:
    // separates convex outer bark plate crests (> 0.5) from concave recesses
    // (< 0.5) without shifting or scrambling the real scanned plates.
    let h_coarse = textureSampleGrad(wall_surfaces, ground_surface_sampler, uv, 0, ddx * 4.2, ddy * 4.2).a;
    let crest = clamp((height - h_coarse) * 3.4 + 0.5, 0.0, 1.0);
    bark_px_crest = crest;
    // Anisotropic vertical wood-fibre micro-grain within 4.5 m: preserves
    // vertical splinter striations (n.x) while strongly attenuating horizontal
    // pits (n.y * 0.22) so raised bark plates read as fibrous sheared wood
    // instead of pitted cork.
    let micro_fade = (1.0 - smoothstep(1.5, 4.5, bark_cam_d)) * smoothstep(0.32, 0.72, height);
    if micro_fade > 0.005 {
        let m_uv = uv * vec2<f32>(3.4, 2.2) + vec2<f32>(0.19, 0.37);
        let m_p = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, m_uv, 0, ddx * 3.4, ddy * 2.2);
        let m_n0 = wall_tangent_normal(m_p);
        let m_n = normalize(vec3<f32>(m_n0.x * (0.20 * micro_fade), m_n0.y * (0.045 * micro_fade), 1.0));
        let tb = n + vec3<f32>(0.0, 0.0, 1.0);
        let ub = m_n * vec3<f32>(-1.0, -1.0, 1.0);
        n = normalize(tb * dot(tb, ub) / tb.z - ub);
    }
    // Anatomical 3-zone rainforest bark palette graded in true linear light
    // (the packed texture is gamma-2.2 encoded, so linear grading measures
    // yellow/olive chroma accurately and prevents gamma over-brightening).
    var col_lin = decode_22(max(col, vec3<f32>(0.0)));
    // 1. Take the ochre and the olive out of the picture, as far as the
    //    area's look asks (`bark_plain_share`).
    let c_luma = dot(col_lin, LUMA);
    let ochre = clamp((min(col_lin.r, col_lin.g) - col_lin.b) / max(c_luma, 0.005), 0.0, 1.0);
    let olive = clamp((col_lin.g - 0.86 * col_lin.r) / max(c_luma, 0.005), 0.0, 1.0);
    let neutral_umber = vec3<f32>(c_luma) * wall.look.bark_plain.rgb;
    col_lin = mix(col_lin, neutral_umber, clamp(wall.look.bark_plain_share.x * ochre + wall.look.bark_plain_share.y * olive, 0.0, wall.look.bark_plain_share.z));
    // 2. Stratify by anatomy: subtly weathered cool ash-taupe outer plate caps
    //    (+10% linear lift, never frosty) over rich dark umber shoulders and
    //    deep espresso-peat fissures.
    let outer_cap = smoothstep(0.48, 0.84, crest) * smoothstep(0.46, 0.78, height);
    let mid_wall = smoothstep(0.18, 0.48, height) * (1.0 - outer_cap);
    let cap_col = mix(col_lin, vec3<f32>(dot(col_lin, LUMA)) * wall.look.bark_caps.rgb, wall.look.bark_caps.w) * wall.look.bark_caps_light.x;
    col_lin = mix(col_lin, cap_col, outer_cap);
    col_lin *= mix(vec3<f32>(1.0), wall.look.bark_mid.rgb, mid_wall * wall.look.bark_mid.w);
    // 3. Basal moisture wicking near the wet forest floor (0..1.5 m via
    //    `bark_rise`), with a ragged vertical grain transition.
    let wick_noise = ground_value_noise(vec2<f32>(uv.x * 3.1, 2.7)) * 0.65
        + ground_value_noise(vec2<f32>(uv.x * 9.5, bark_rise * 0.6 + 5.1)) * 0.35;
    let wick_top = 0.95 + 1.15 * wick_noise;
    let wick = 1.0 - smoothstep(0.25, wick_top, bark_rise);
    bark_px_wick = wick;
    col_lin *= mix(vec3<f32>(1.0), wall.look.bark_foot_wet.rgb, wick);
    // 4. Multi-octave macro bark weathering (broad patches + vertical tannin
    //    bands + subtle macro rib value) to erase cylindrical tiling at distance.
    let weather_p = vec2<f32>(uv.x * 0.34, uv.y * 0.20) + world.xz * 0.07;
    let patch_a = ground_value_noise(weather_p + vec2<f32>(2.3, 6.1)) * 2.0 - 1.0;
    let patch_b = ground_value_noise(vec2<f32>(uv.x * 0.85, uv.y * 0.12) + world.xz * 0.14 + vec2<f32>(9.4, 1.7)) * 2.0 - 1.0;
    let weather_w = ground_value_noise(weather_p * 0.55 + vec2<f32>(11.7, 3.9)) * 2.0 - 1.0;
    col_lin *= clamp(1.0 + 0.26 * patch_a + 0.18 * patch_b + 0.18 * (macro_c.a - 0.5), 0.45, 1.55);
    col_lin *= vec3<f32>(1.0 + 0.04 * weather_w, 1.0, 1.0 - 0.05 * weather_w);
    col = encode_22(max(col_lin, vec3<f32>(0.0)));
    // The normal map's Y points up its picture, against the coordinates' V.
    // The tilt keeps the normal's own Z, so steep furrow walls stay steep.
    let bent = t * n.x - b * n.y + face * (n.z - 1.0);
    return WallLayer(col, texel.pbr.b, texel.pbr.a, height, bent);
}

// Stemflow streaks running down a trunk along its own coordinates: narrow
// wet runoff tracks that gather inside the bark's vertical furrows.
fn bark_streaks(uv: vec2<f32>, height: f32) -> f32 {
    let tile = wall.params.tiles.x / bark_repeat_scale();
    let per_m = vec2<f32>(tile, tile / max(wall.params.shade[1].x, 0.1));
    let metres = uv / per_m;
    let wobble = (ground_value_noise(vec2<f32>(metres.x * 2.4, metres.y * 0.35 + 3.1)) - 0.5) * 0.22;
    let lane = ground_value_noise(vec2<f32>((metres.x + wobble) * 6.5, metres.y * 0.16 + 7.4));
    let fine = ground_value_noise(vec2<f32>((metres.x + wobble) * 15.0, metres.y * 0.28 + 1.9));
    let patch_fade = ground_value_noise(vec2<f32>(metres.x * 1.1, metres.y * 0.18) + vec2<f32>(5.2, 9.8));
    let groove = mix(1.0, 0.35, smoothstep(0.32, 0.82, height));
    return smoothstep(0.52, 0.78, lane * 0.7 + fine * 0.3) * smoothstep(0.28, 0.72, patch_fade) * groove;
}

// The moss picture `layer` read along the tree's coordinates, `tiles.z`
// repeats a metre.
fn bark_moss_layer(layer: i32) -> WallLayer {
    let per_m = vec2<f32>(wall.params.tiles.x, wall.params.tiles.x / max(wall.params.shade[1].x, 0.1));
    let k = wall.params.tiles.z / per_m;
    let uv = bark_hit.xy * k + vec2<f32>(0.21, 0.43);
    let c = textureSampleGrad(wall_surfaces, ground_surface_sampler, uv, layer, bark_ddx * k, bark_ddy * k);
    let p = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, uv, layer, bark_ddx * k, bark_ddy * k);
    let n = wall_tangent_normal(p);
    return WallLayer(c.rgb, p.b, p.a, c.a, bark_t * n.x - bark_b * n.y + bark_n * (n.z - 1.0));
}

// How far moss reaches at the pixel, from 0 to about 1.2: thick from the
// foot up to `shade[0].z` metres, then in ragged tongues along the grain
// that climb up to twice as high, most on the faces that look up.
fn bark_moss_reach() -> f32 {
    let foot_m = max(wall.params.shade[0].z, 0.1);
    let per_m = vec2<f32>(wall.params.tiles.x, wall.params.tiles.x / max(wall.params.shade[1].x, 0.1));
    let metres = bark_hit.xy / per_m;
    let tongue = ground_value_noise(vec2<f32>(metres.x * 3.1, metres.y * 0.3 + 4.7));
    let ragged = ground_value_noise(vec2<f32>(metres.x * 11.0, metres.y * 1.3 + 1.9));
    let top = foot_m * (0.55 + 1.5 * tongue + 0.3 * (ragged - 0.5));
    let band = 1.0 - smoothstep(0.6 * top, top, bark_rise);
    let up = smoothstep(-0.1, 0.5, bark_n.y);
    let clumps = smoothstep(0.3, 0.7, ground_value_noise(metres * vec2<f32>(1.7, 0.6) + vec2<f32>(8.3, 2.1)));
    // Every trunk has a damp side, where the moss climbs about three times as
    // high as on the dry side facing away from it.
    let side = smoothstep(-0.5, 0.7, dot(normalize(bark_n.xz + vec2<f32>(1e-4, 0.0)), BARK_DAMP_SIDE));
    let damp_band = 1.0 - smoothstep(0.6 * top, top, bark_rise / mix(0.55, 1.6, side));
    return 1.68 * max(band * mix(0.35, 1.0, side), damp_band * mix(0.69, 1.0, side)) * mix(0.75, 1.0, up) * mix(0.45, 1.0, clumps);
}

// The way, across the ground, that the damp side of every trunk faces.
const BARK_DAMP_SIDE: vec2<f32> = vec2<f32>(0.6, -0.8);

// The velvet of moss (after Estevez and Kulla's sheen, 2017): its fibres
// catch the light the tree is lit by (`light`) along its rim, seen edge on,
// in a pale olive.
fn bark_moss_sheen(n: vec3<f32>, v: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
    let ndotv = clamp(dot(n, v), 0.0, 1.0);
    let rim = pow(1.0 - ndotv, 4.0);
    return light * wall.look.bark_sheen.rgb * (0.12 * rim * bark_px_moss);
}

fn bark_dir(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    return select(fallback, v / l, l > 1.0e-6);
}

// Soft height-field shadow march from `(uv, h0)` along tangent-space ray `dir`
// across `steps` steps: returns 1.0 in open light, dropping softly toward 0.0
// where taller bark plates overhang or flank the furrow.
fn bark_march_shadow(uv: vec2<f32>, h0: f32, depth: f32, dir: vec2<f32>, steps: f32, soft: f32) -> f32 {
    var blocked = 0.0;
    for (var i = 1.0; i <= 12.0; i += 1.0) {
        if i > steps {
            break;
        }
        let f = i / steps;
        let ray_h = h0 + f * depth;
        let sh = bark_height(uv + dir * f, bark_ddx, bark_ddy);
        let over = sh - ray_h;
        if over > 0.0 {
            blocked = max(blocked, over / (0.12 + soft * f));
        }
    }
    return 1.0 - smoothstep(0.0, 1.0, blocked * 1.45);
}

// How much light reaches the point the march found past neighbouring bark
// plates: combines (1) soft directional cast shadows from the baked lightmap's
// dominant direction `dom_dir` (and the sun `sun_dir` where sunlit), and
// (2) deep soft ambient sky horizon occlusion from a 7-ray upper-hemisphere
// fan so vertical oak plates cast real soft shadows into the furrows even
// under dim overcast shade.
fn bark_shadow(dom_dir: vec3<f32>, dir_str: f32, sun_dir: vec3<f32>, sun_vis: f32) -> f32 {
    let fade = bark_hit.w;
    let h0 = bark_px_height;
    let depth = max(1.0 - h0, bark_hit.z);
    if fade < 0.001 || depth < 0.015 {
        bark_sky_vis = 1.0;
        return 1.0;
    }
    let rep_scale = bark_repeat_scale();
    let stretch = max(wall.params.shade[1].x, 0.1);
    let per_m = vec2<f32>(wall.params.tiles.x, wall.params.tiles.x / stretch) / rep_scale;
    let strength = wall.params.shade[0].y * fade;
    let weights = bark_shadow_weights();
    let depth_m = wall.params.shade[0].x * fade;
    var vis = 1.0;
    // 1. Baked lightmap dominant direction soft cast shadows (never overwritten
    // by a blocked sun behind the cliff).
    if weights.x > 0.001 && strength > 0.001 {
        let lt = vec3<f32>(dot(dom_dir, bark_t), dot(dom_dir, bark_b), dot(dom_dir, bark_n));
        if lt.z > -0.15 {
            let rise = clamp(lt.z, 0.24, 0.82);
            let dir = lt.xy / rise * per_m * (depth_m * 1.65) * depth;
            let dom_lit = bark_march_shadow(bark_hit.xy, h0, depth, dir, 10.0, 0.55);
            let dom_w = clamp(dir_str * 1.35, 0.55, 1.0) * smoothstep(-0.15, 0.15, lt.z);
            vis *= mix(1.0, dom_lit, weights.x * dom_w * strength);
        }
        // Direct sun cast shadows where the sun actually reaches this trunk.
        if sun_vis > 0.02 {
            let ls = vec3<f32>(dot(sun_dir, bark_t), dot(sun_dir, bark_b), dot(sun_dir, bark_n));
            if ls.z > 0.02 {
                let s_rise = clamp(ls.z, 0.18, 0.85);
                let s_dir = ls.xy / s_rise * per_m * (depth_m * 1.80) * depth;
                let sun_lit = bark_march_shadow(bark_hit.xy, h0, depth, s_dir, 10.0, 0.35);
                vis *= mix(1.0, sun_lit, 0.80 * sun_vis * smoothstep(0.02, 0.20, ls.z) * strength);
            }
        }
    }
    // 2. Overhead sky hemisphere soft horizon shadows: 7 rays fanning from
    // left-across (-82 deg) through straight up (0 deg) to right-across (+82 deg)
    // so both flanking vertical plates and overhanging horizontal lips cast
    // deep, velvety-soft ambient shadows into the furrows.
    var sky_vis = 1.0;
    if weights.y > 0.001 && strength > 0.001 {
        let sky_up = vec3<f32>(0.0, 1.0, 0.0);
        var up_t = vec2<f32>(dot(sky_up, bark_t), dot(sky_up, bark_b));
        if dot(up_t, up_t) < 1.0e-4 {
            up_t = vec2<f32>(0.0, -1.0);
        }
        up_t = normalize(up_t);
        let ray_angles = array<f32, 7>(-1.43, -0.98, -0.49, 0.0, 0.49, 0.98, 1.43);
        let ray_weights = array<f32, 7>(0.85, 1.05, 1.15, 1.25, 1.15, 1.05, 0.85);
        var sky_sum = 0.0;
        var w_sum = 0.0;
        for (var k = 0; k < 7; k++) {
            let a = ray_angles[k];
            let cs = cos(a);
            let sn = sin(a);
            let d2 = vec2<f32>(up_t.x * cs - up_t.y * sn, up_t.x * sn + up_t.y * cs);
            let dir = d2 / 0.48 * per_m * (depth_m * 1.45) * depth;
            let ray_lit = bark_march_shadow(bark_hit.xy, h0, depth, dir, 6.0, 0.70);
            sky_sum += ray_lit * ray_weights[k];
            w_sum += ray_weights[k];
        }
        sky_vis = sky_sum / w_sum;
        vis *= mix(1.0, sky_vis, weights.y * strength);
    }
    bark_sky_vis = mix(1.0, sky_vis, fade);
    return vis;
}

// The bark's roughness once `wet` (0 to 1) of rain has soaked it, after
// Lagarde's wet surfaces: satin-wet oak plates (0.24..0.40), slick vertical
// stemflow runoff tracks and soaked basal bark (0.14..0.22), drier rough bark
// patches (0.56..0.74), matte deep fissures (0.84..0.92), and Kaplanyan AA.
fn bark_wet_roughness(dry: f32, wet: f32, n: vec3<f32>, normal_px: f32) -> f32 {
    let ridge = smoothstep(0.30, 0.78, bark_px_height);
    let crest_slick = smoothstep(0.45, 0.84, bark_px_crest);
    let bevel_up = smoothstep(-0.12, 0.45, n.y);
    let dry_patch = ground_value_noise(bark_uv0 * vec2<f32>(2.3, 1.2) + vec2<f32>(4.9, 2.3));
    let plate_r = mix(0.42, 0.24, max(bevel_up * 0.72, crest_slick * 0.85));
    var r = mix(0.88, plate_r, ridge);
    r = mix(r, min(r + 0.22, 0.90), smoothstep(0.50, 0.85, dry_patch) * (1.0 - bark_px_streak));
    r = mix(r, max(r - 0.10, 0.20), bark_px_wick * ridge);
    r = mix(r, 0.15, bark_px_streak * smoothstep(0.16, 0.54, bark_px_height));
    r = mix(r, 0.90, bark_px_moss);
    var out_r = mix(dry, min(dry, r), clamp(wet, 0.0, 1.0));
    let aa = min(0.42 * normal_px * normal_px, 0.09);
    out_r = clamp(sqrt(out_r * out_r + aa), 0.14, 0.98);
    return out_r;
}

// Coherent water film share for bark's clearcoat, driven strictly by bark
// height, convex crests, basal moisture, and stemflow (instead of uncoupled
// world-space wall drips), staying zero in deep fissures and moss.
fn bark_wet_film(wet: f32) -> f32 {
    let plate = smoothstep(0.34, 0.78, bark_px_height);
    let crest = smoothstep(0.44, 0.82, bark_px_crest);
    let cov = max(plate * mix(0.28, 0.72, crest), max(bark_px_streak * 0.90, bark_px_wick * plate * 0.65));
    return clamp(wet * cov * (1.0 - bark_px_moss), 0.0, 1.0);
}

// How strongly wet bark crests, soaked base, and stemflow tracks opt into the
// engine's SSR pass, crossing the 0.14 threshold on slick wet bark while
// staying zero in dry bark, moss, and deep occluded fissures.
fn bark_ssr_strength() -> f32 {
    let plate_open = smoothstep(0.40, 0.80, bark_px_height);
    let crest_open = smoothstep(0.44, 0.80, bark_px_crest);
    let slick = max(
        plate_open * mix(0.18, 0.36, max(crest_open, bark_px_wick * 0.7)),
        bark_px_streak * smoothstep(0.18, 0.52, bark_px_height) * 0.46,
    );
    return bark_wet * (1.0 - bark_px_moss) * (1.0 - bark_foot_share) * mix(0.35, 1.0, bark_sky_vis) * slick;
}

// Dual-lobe overcast sky dome specular IBL for wet bark:
// 1. Coherent liquid wet meniscus (using `bark_wet_normal` so water bridges
//    1-2 mm micro-fibres smoothly) reflecting the bright horizon-to-zenith
//    overcast sky dome across vertical bark plates and curved flanks.
// 2. Soft damp weathered-wood sky wrap across the cylinder flanks with a
//    non-zero overcast ambient floor so shaded rainforest trunks read as
//    genuinely rain-soaked wood next to wet rocks.
const BARK_SKY_LUMA_MAX: f32 = 0.15;

fn bark_sky_sheen(n: vec3<f32>, face: vec3<f32>, v: vec3<f32>, roughness: f32, light: vec3<f32>, fog_lin: vec3<f32>) -> vec3<f32> {
    let wn = bark_wet_normal;
    let ndotv_w = clamp(dot(wn, v), 0.0, 1.0);
    let oma_w = 1.0 - ndotv_w;
    let oma_w2 = oma_w * oma_w;
    let oma_w5 = oma_w2 * oma_w2 * oma_w;
    let ndotv = clamp(dot(n, v), 0.0, 1.0);
    let oma = 1.0 - ndotv;
    let oma2 = oma * oma;
    let oma5 = oma2 * oma2 * oma;
    // Roll off the extreme grazing cylinder silhouette where physical bark
    // ridges self-mask each other, peaking cool overcast Fresnel cleanly on
    // the 3/4 shoulders instead of outlining the trunk in white-silver.
    let sil = mix(0.46, 1.0, smoothstep(0.0, 0.20, max(dot(face, v), 0.0)));
    let r_w = reflect(-v, wn);
    let r = reflect(-v, n);
    let plate_open = smoothstep(0.18, 0.54, bark_px_height);
    let crest_open = smoothstep(0.42, 0.82, bark_px_crest);
    // Avoid triple-occluding specular: combine plate exposure, horizon sky
    // visibility, and a tempered surface_open factor.
    let spec_occ = mix(0.14, 1.0, plate_open) * mix(0.32, 1.0, bark_sky_vis) * mix(0.45, 1.0, surface_open.z);
    // Lobe 1: coherent liquid wet film catching bright overcast horizon + zenith
    // sky selectively on wet crests, 3/4 shoulders, basal wicking, and stemflow.
    let film_r = clamp(roughness * 0.78, 0.14, 0.48);
    let film_r2 = film_r * film_r;
    let f0_film = mix(0.04, 0.058, max(bark_px_streak, max(crest_open * 0.45, bark_px_wick * 0.35)));
    let f_film = f0_film + (max(1.0 - film_r, f0_film) - f0_film) * oma_w5;
    let film_soft = 0.08 + 0.48 * film_r2;
    let film_up = smoothstep(-0.24 - film_soft, 0.24 + film_soft, r_w.y);
    // Low spreading roots lie under the tree's own canopy and grass rather than
    // mirroring an unobstructed zenith sky dome.
    let ground_root = smoothstep(0.25, 0.75, face.y) * (1.0 - smoothstep(0.15, 1.10, bark_rise));
    let film_zenith = smoothstep(0.0, 0.75, r_w.y) * mix(1.0, 0.25, ground_root);
    let film_dome = mix(0.03, mix(0.55, 1.75, film_zenith), film_up) * mix(1.0, 0.22, film_r2);
    let film_mask = max(crest_open * smoothstep(0.32, 0.76, bark_px_height), max(bark_px_streak, bark_px_wick * 0.45));
    // Lobe 2: restrained damp wood grazing wrap so shaded trunks keep rich dark
    // rain-soaked weight without a chalky grey veil.
    let wrap_r = clamp(max(roughness, 0.46), 0.46, 0.90);
    let wrap_r2 = wrap_r * wrap_r;
    let f_wrap = 0.030 + (max(1.0 - wrap_r, 0.030) - 0.030) * oma5;
    let wrap_up = smoothstep(-0.35, 0.55, r.y);
    let wrap_dome = mix(0.04, 0.42, wrap_up) * mix(1.0, 0.35, wrap_r2);
    // Neutral-cool overcast sky colour with a restrained ambient canopy floor
    // in shade so wet trunks separate cleanly without washing out to grey.
    let grey = dot(light, vec3<f32>(0.2126, 0.7152, 0.0722));
    // The mirrored sky is the fog's colour, at most as bright as a grey
    // overcast sky (luma 0.15). An area's look may set its fog brighter than
    // full white so that the haze glows (402dxn's is 1.05, 1.45, 1.65), and a
    // sky that bright turned every wet plate of its trunks white.
    let fog_luma_raw = dot(fog_lin, vec3<f32>(0.2126, 0.7152, 0.0722));
    let fog_sky = fog_lin * (min(fog_luma_raw, BARK_SKY_LUMA_MAX) / max(fog_luma_raw, 1.0e-4));
    let fog_luma = min(fog_luma_raw, BARK_SKY_LUMA_MAX);
    let sky_reach = mix(0.24, 1.0, bark_sky_exp);
    let outdoor_sky = mix(vec3<f32>(fog_luma), fog_sky, 0.24) * (wall.look.bark_sky.rgb * (1.55 * sky_reach));
    let local_cool = mix(light, max(grey, 0.004) * wall.look.bark_shade.rgb, 0.70);
    let sky_col = max(local_cool, outdoor_sky);
    let wet = mix(0.10, 1.0, bark_wet) * (1.0 - bark_px_moss) * (1.0 - bark_foot_share) * mix(1.0, 0.42, ground_root);
    let lobes = f_film * film_dome * mix(0.12, 1.20, film_mask) + f_wrap * wrap_dome * 0.28;
    // The smooth water film stops at moss. Moist fibres and crusts scatter
    // the same sky over a broader angle, strongest on the damp flank.
    let damp = smoothstep(-0.65, 0.72, dot(face.xz, BARK_DAMP_SIDE));
    let nap = bark_px_moss * wall.look.bark_moss_sky.rgb;
    let flakes = bark_px_lichen * wall.look.bark_lichen_sky.rgb;
    let response = mix(0.53, 1.0, damp) * mix(0.42, 1.0, wrap_up)
        * mix(0.35, 1.0, bark_sky_vis) * mix(0.52, 1.0, surface_open.y);
    // In shade the wet nap reflects diffuse sky. The exposed side dries first.
    let moisture = 1.0 - smoothstep(0.004, 0.054, grey);
    let fibre = (nap + flakes) * response * (0.052 + 0.10 * oma2)
        * mix(1.0, 3.2, moisture)
        * mix(0.28, 1.0, bark_wet) * (1.0 - bark_foot_share) * (1.0 - 0.86 * ground_root);
    return sky_col * sil * (vec3<f32>(lobes * spec_occ * BARK_SKY_RADIANCE * wet) + fibre);
}
}
}
