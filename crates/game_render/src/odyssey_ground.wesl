// Ground layers: the ground's bindings (39 to 46), its layers of surfaces,
// their cover, relief and shadow. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::odyssey_bindings::{LUMA};
import kjk::odyssey_helpers::{safe_normalize};

// The area's ground (`ground.rs`, `material::GroundBound`), bound only for
// a room's floor face whose texture the ground takes over, under Enhanced
// lighting.
@if(GROUND_LAYERS) {
// `ground::GroundParams`: bounds xy the mask's corner (game X and Y), z 1
// over its cell's side; info xy its cells across and along, z the view
// (0 off, 1 the map of the layers), w how many layers there are. Each
// layer's colour in the map (w 1 for a cover layer), and its shade: x, y
// the lightmap's brightness where it grows fully and where it stops, z 1
// when it grows only in shade.
// tiles: one over the metres each layer's picture covers. blend: x how
// much a surface's height counts where surfaces meet, y how close to the
// highest another is still mixed in, z 1 when the surfaces have pictures,
// w how deep the relief goes in metres.
// cover: x which layer the cover's pictures are (-1 for none), y how many
// levels, z how many tiles, w one over the metres a tile covers.
// cover_levels: each level's share of the pieces. cover_look: x the
// cover's roughness, y the share each tile shows, z how dark the ground
// is next to the pieces, w how high the pieces stand over the face in
// metres.
// look: x how dark the relief's own shadows are, y how much darker its
// hollows are, z how much the colour wanders over tens of metres, w how
// wet and glossy its hollows are.
// wall (`surface_walls.rs`): x 1 when the faces are rock walls, whose
// first surface is projected from the world's three axes in place of the
// mask's layers, y how sharply the three projections part, z how much
// their heights decide where one gives way to another, w how far each hex
// tile may turn (`wall_hex`; under 0 without hex tiling). wall_macro: x 1
// when a large picture (the second surface, `tiles.y` repeats a metre) lies
// over the rock, y how much its light and dark scale the colour, z how much
// its tilt adds to the normal, w how many of the rock's repeats its hex
// tiles are across. wall_wet: x how wet the whole rock is, y how much more
// the streaks where rain runs down are, z how much moss grows on its ledges,
// w which surface the moss is (its picture `tiles.z` repeats a metre).
struct GroundParams {
    bounds: vec4<f32>,
    info: vec4<f32>,
    colours: array<vec4<f32>, 4>,
    shade: array<vec4<f32>, 4>,
    tiles: vec4<f32>,
    blend: vec4<f32>,
    look: vec4<f32>,
    cover: vec4<f32>,
    cover_levels: vec4<f32>,
    cover_look: vec4<f32>,
    wall: vec4<f32>,
    wall_macro: vec4<f32>,
    wall_wet: vec4<f32>,
}
// Where the view ray met the ground's relief (`ground_parallax`): game X
// and Y, its height in metres over the face (under it for the surfaces'
// hollows, over it on the cover's pieces), and how much of the relief is
// drawn there. With the pixel's layer weights, footprint and face, for
// the relief's shadows (`ground_shadow`).
var<private> ground_hit: vec4<f32>;
var<private> ground_hit_w: vec4<f32>;
var<private> ground_hit_across: vec2<f32>;
var<private> ground_hit_along: vec2<f32>;
var<private> ground_hit_face: vec3<f32>;
// The cover's share at the pixel.
var<private> ground_hit_share: f32;
@group(constants::MATERIAL_BIND_GROUP) @binding(39) var ground_mask: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(40) var ground_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(41) var<storage, read> ground: GroundParams;
// Each surface layer's picture: its colour, and its height in alpha.
@group(constants::MATERIAL_BIND_GROUP) @binding(42) var ground_surfaces: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(43) var ground_surface_sampler: sampler;
// Each surface layer's normal X and Y (OpenGL) in RG, roughness in B and
// occlusion in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(44) var ground_surfaces_pbr: texture_2d_array<f32>;
// A cover's tiles, each level after the other: the colour with alpha, and
// the normal's X and Y (OpenGL) in RG, the height in B and each piece's
// rank, the order it fell in, in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(45) var ground_cover: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(46) var ground_cover_data: texture_2d_array<f32>;
// The cover's piece at a pixel: its colour, its data (alpha 0 when there
// is none) and how much of the cover lies around it.
struct CoverPiece {
    colour: vec3<f32>,
    data: vec4<f32>,
    there: bool,
    around: f32,
}
// The ground's surfaces at a pixel: the colour, the normal's X and Y along
// game X and Y, the roughness and the occlusion.
struct GroundPixel {
    colour: vec3<f32>,
    normal: vec2<f32>,
    roughness: f32,
    occlusion: f32,
}
// The weights of the ground's layers at `world` (Bevy space), from 0 to 2,
// each taken down where it grows only in shade and the lightmap there reads
// `lit` (Rec. 601 luma).
fn ground_weights(world: vec3<f32>, lit: f32) -> vec4<f32> {
    // Seen from above: game X is Bevy X, game Y is Bevy -Z.
    let game = vec2<f32>(world.x, -world.z);
    let uv = (game - ground.bounds.xy) * ground.bounds.z / ground.info.xy;
    var w = textureSampleLevel(ground_mask, ground_sampler, uv, 0.0) * 2.0;
    for (var i = 0u; i < 4u; i++) {
        let s = ground.shade[i];
        if s.z > 0.5 {
            w[i] *= 1.0 - smoothstep(s.x, s.y, lit);
        }
    }
    return w;
}
// The ground's surfaces at `world`. Each surface stands at its weight plus
// its height times `blend.x`; the highest one shows, mixed with those
// within `blend.y` of it, so moss creeps into the soil's hollows before it
// covers its bumps.
fn ground_surface(world: vec3<f32>, lit: f32, bias: f32, face: vec3<f32>, eye: vec3<f32>) -> GroundPixel {
    let flat_game = vec2<f32>(world.x, -world.z);
    // The footprint of the pixel, taken here where every pixel runs, and
    // widened by the view's mip bias.
    let sharp = exp2(bias);
    let across = dpdx(flat_game) * sharp;
    let along = dpdy(flat_game) * sharp;
    return ground_surface_at(world, lit, flat_game, across, along, face, eye, 1.0);
}
// The ground's surfaces at `world` with precomputed screen-space derivatives
// (`across`, `along`), so both floors (`ground_surface`) and the soil bank at
// the foot of rock walls (`odyssey_rock_wall`) run the exact same ground shader.
fn ground_surface_at(
    world: vec3<f32>,
    lit: f32,
    flat_game: vec2<f32>,
    across: vec2<f32>,
    along: vec2<f32>,
    face: vec3<f32>,
    eye: vec3<f32>,
    slope_fade: f32,
) -> GroundPixel {
    let w = ground_weights(world, lit);
    let fade = (1.0 - smoothstep(8.0, 16.0, distance(world, view.world_position))) * slope_fade;
    ground_hit_w = w;
    ground_hit_across = across;
    ground_hit_along = along;
    ground_hit_face = face;
    let cover_layer = i32(ground.cover.x);
    ground_hit_share = 0.0;
    if cover_layer >= 0 {
        ground_hit_share = clamp(w[u32(cover_layer)], 0.0, 1.0);
    }
    let game = ground_parallax(flat_game, face, eye, fade);
    let count = u32(ground.info.w);
    var colour: array<vec3<f32>, 4>;
    var pbr: array<vec4<f32>, 4>;
    var stand = vec4<f32>(-1.0e9);
    var highest = -1.0e9;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && w[i] > 0.004 {
            let t = ground.tiles[i];
            let texel = textureSampleGrad(ground_surfaces, ground_surface_sampler, game * t, i, across * t, along * t);
            pbr[i] = textureSampleGrad(ground_surfaces_pbr, ground_surface_sampler, game * t, i, across * t, along * t);
            colour[i] = texel.rgb;
            stand[i] = min(w[i], 1.0) + texel.a * ground.blend.x;
            highest = max(highest, stand[i]);
        }
    }
    var out = GroundPixel(vec3<f32>(0.0), vec2<f32>(0.0), 0.0, 0.0);
    var total = 0.0;
    for (var i = 0u; i < count; i++) {
        let share = max(stand[i] - highest + ground.blend.y, 0.0);
        out.colour += colour[i] * share;
        out.normal += (pbr[i].rg * 2.0 - 1.0) * share;
        out.roughness += pbr[i].b * share;
        out.occlusion += pbr[i].a * share;
        total += share;
    }
    let scale = 1.0 / max(total, 1.0e-5);
    out.colour *= scale;
    out.normal *= scale;
    out.roughness *= scale;
    out.occlusion *= scale;
    // The cover's pieces lie on top. The ground next to them is darker,
    // under their edges.
    var covered = false;
    if cover_layer >= 0 {
        let share = ground_hit_share;
        if share > 0.004 {
            let piece = ground_cover_piece(game, share, across, along);
            if piece.there {
                covered = true;
                out.colour = piece.colour;
                out.normal = piece.data.rg * 2.0 - 1.0;
                // Dark, wet pieces are glossier and pale, dry ones rougher,
                // around the cover's roughness.
                let pale = smoothstep(0.04, 0.2, dot(piece.colour, LUMA));
                out.roughness = clamp(ground.cover_look.x + (pale - 0.5) * 0.4, 0.05, 1.0);
                // A piece lying low, under others, sees less of the light.
                out.occlusion = mix(0.5, 1.0, sqrt(piece.data.b));
            } else {
                out.occlusion *= 1.0 - ground.cover_look.z * piece.around;
            }
        }
    }
    if !covered {
        // The height where the ray met the relief, 1 at its top.
        let top = clamp(1.0 + ground_hit.z / max(ground.blend.w * ground_hit.w, 1.0e-4), 0.0, 1.0);
        // (Off the cover's pieces the field is the surfaces' relief alone.)
        // The hollows are darker, and wet: glossier and a little darker
        // still.
        out.occlusion *= 1.0 - ground.look.y * (1.0 - top);
        let wet = ground.look.w * (1.0 - smoothstep(0.08, 0.4, top));
        out.roughness = mix(out.roughness, 0.3, wet);
        out.colour *= 1.0 - 0.25 * wet;
    }
    // Over tens of metres the colour and the roughness wander, so the
    // repeats do not line up far away.
    let wander = ground_wander(flat_game) * 2.0 - 1.0;
    let drift = ground_wander(flat_game * 0.61 + vec2<f32>(17.3, 5.1)) * 2.0 - 1.0;
    out.colour *= 1.0 + ground.look.z * wander;
    out.colour *= vec3<f32>(1.0 + 0.5 * ground.look.z * drift, 1.0, 1.0 - 0.5 * ground.look.z * drift);
    out.roughness = clamp(out.roughness + 0.4 * ground.look.z * wander, 0.05, 1.0);
    return out;
}
// The piece of the cover's tile `tile` at `game` where `share` of its
// pieces lie. Its level is the first that holds that share. A piece of it
// shows if it fell early enough (its rank is under the share); otherwise
// the level under it shows. The second tile is turned 30 degrees and
// shifted.
fn ground_cover_tile(game: vec2<f32>, share: f32, tile: u32, across: vec2<f32>, along: vec2<f32>) -> CoverPiece {
    let angle = f32(tile) * 0.5236;
    let turn = mat2x2<f32>(cos(angle), sin(angle), -sin(angle), cos(angle));
    let k = ground.cover.w;
    let at = (turn * game) * k + f32(tile) * vec2<f32>(0.37, 0.71);
    let dx = (turn * across) * k;
    let dy = (turn * along) * k;
    let levels = u32(ground.cover.y);
    var upper = levels - 1u;
    for (var i = 0u; i < levels; i++) {
        if ground.cover_levels[i] >= share {
            upper = i;
            break;
        }
    }
    let first = tile * levels;
    var piece = CoverPiece(vec3<f32>(0.0), vec4<f32>(0.5, 0.5, 0.0, 1.0), false, 0.0);
    // How much of the cover lies within a few centimetres, from the level's
    // blurred alpha.
    let fill = clamp(share / ground.cover_levels[upper], 0.0, 1.0);
    // Near (about 5 cm) and wider (about 15 cm), the wider one softer.
    let near = textureSampleLevel(ground_cover, ground_surface_sampler, at, first + upper, 5.0).a;
    let wide = textureSampleLevel(ground_cover, ground_surface_sampler, at, first + upper, 6.5).a;
    piece.around = max(near, 0.6 * wide) * fill;
    var colour = textureSampleGrad(ground_cover, ground_surface_sampler, at, first + upper, dx, dy);
    var data = textureSampleGrad(ground_cover_data, ground_surface_sampler, at, first + upper, dx, dy);
    if !(colour.a > 0.5 && data.a < share) && upper > 0u {
        colour = textureSampleGrad(ground_cover, ground_surface_sampler, at, first + upper - 1u, dx, dy);
        data = textureSampleGrad(ground_cover_data, ground_surface_sampler, at, first + upper - 1u, dx, dy);
    } else if !(colour.a > 0.5 && data.a < share) {
        return piece;
    }
    if colour.a > 0.5 {
        piece.colour = colour.rgb;
        // The normal back from the tile's turn to the ground's.
        let n = transpose(turn) * (data.rg * 2.0 - 1.0);
        piece.data = vec4<f32>(n * 0.5 + 0.5, data.b, data.a);
        piece.there = true;
    }
    return piece;
}
// The cover's piece at `game` where `share` of it lies, from its tiles: the
// highest piece of the two, each tile showing a little over half.
fn ground_cover_piece(game: vec2<f32>, share: f32, across: vec2<f32>, along: vec2<f32>) -> CoverPiece {
    let tiles = u32(ground.cover.z);
    let each = select(share, share * ground.cover_look.y, tiles > 1u);
    var best = ground_cover_tile(game, each, 0u, across, along);
    if tiles > 1u {
        let other = ground_cover_tile(game, each, 1u, across, along);
        if other.there && (!best.there || other.data.b > best.data.b) {
            let around = max(best.around, other.around);
            best = other;
            best.around = around;
        } else {
            best.around = max(best.around, other.around);
        }
    }
    return best;
}
// A smooth noise from 0 to 1 over the ground at `game`: two value noises,
// one with cells of 9 m and one of 23 m.
fn ground_wander(game: vec2<f32>) -> f32 {
    return 0.6 * ground_value_noise(game / 9.0) + 0.4 * ground_value_noise(game / 23.0 + vec2<f32>(3.7, 1.9));
}
fn ground_value_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let u = f * f * (3.0 - 2.0 * f);
    let a = ground_hash(cell);
    let b = ground_hash(cell + vec2<f32>(1.0, 0.0));
    let c = ground_hash(cell + vec2<f32>(0.0, 1.0));
    let d = ground_hash(cell + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
fn ground_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}
// The directions of game X and game Y along a face with normal `face`.
fn ground_along_x(face: vec3<f32>) -> vec3<f32> {
    return safe_normalize(vec3<f32>(1.0, 0.0, 0.0) - face * face.x, vec3<f32>(1.0, 0.0, 0.0));
}
fn ground_along_y(face: vec3<f32>) -> vec3<f32> {
    // Game Y is Bevy -Z.
    return safe_normalize(vec3<f32>(0.0, 0.0, -1.0) + face * face.z, vec3<f32>(0.0, 0.0, -1.0));
}
// The height in metres of the surfaces' relief at `game` for the pixel
// being drawn, under the face.
fn ground_relief(game: vec2<f32>) -> f32 {
    let height = ground_height(game, ground_hit_w, ground_hit_across, ground_hit_along);
    return -(1.0 - height) * ground.blend.w * ground_hit.w;
}
// The height in metres of the cover's piece at `game` over the relief
// under it, 0 where there is none.
fn ground_cover_height(game: vec2<f32>) -> f32 {
    if ground_hit_share > 0.004 {
        let piece = ground_cover_piece(game, ground_hit_share, ground_hit_across, ground_hit_along);
        if piece.there {
            return piece.data.b * ground.cover_look.w * ground_hit.w;
        }
    }
    return 0.0;
}
// The height in metres of the ground over the face at `game`: the
// surfaces' relief, under the face, and the cover's pieces lying on it.
fn ground_field(game: vec2<f32>) -> f32 {
    return ground_relief(game) + ground_cover_height(game);
}
// The highest the ground can stand over the face at the pixel.
fn ground_field_top() -> f32 {
    return select(0.0, ground.cover_look.w * ground_hit.w, ground_hit_share > 0.004);
}
// Where the view ray toward `eye` (from the pixel to the camera) meets the
// ground under the pixel at `game`. The ray steps down through the
// surfaces' relief, times `fade`. The cover's pieces lie on the relief and
// follow it. They are thin and lie in steps on each other, which parallax
// would smear, so their own height only casts their shadows
// (`ground_shadow`). From 12 steps along the ray seen from above to 32 seen low,
// then a straight line between the last two. Seen very low the relief
// eases off, where its steps would streak.
fn ground_parallax(game: vec2<f32>, face: vec3<f32>, eye: vec3<f32>, far_fade: f32) -> vec2<f32> {
    let up = dot(eye, face);
    let fade = far_fade * smoothstep(0.08, 0.35, up);
    ground_hit = vec4<f32>(game, 0.0, fade);
    let top = 0.0;
    let bottom = ground.blend.w * fade;
    if ground_field_top() + bottom < 0.001 || up < 0.05 {
        ground_hit.z = ground_field(game);
        return game;
    }
    let side = vec2<f32>(dot(eye, ground_along_x(face)), dot(eye, ground_along_y(face)));
    // How far across the ground the ray goes for each metre it sinks.
    let slant = -side / up;
    let steps = mix(32.0, 12.0, up);
    let span = max(top + bottom, 1.0e-4);
    var sunk = -top;
    var above = sunk + ground_relief(game + slant * sunk);
    var last_sunk = sunk;
    var last_above = above;
    for (var i = 0; i < 32; i++) {
        if above >= 0.0 || f32(i) >= steps {
            break;
        }
        last_sunk = sunk;
        last_above = above;
        sunk += span / steps;
        // The ray's height is -sunk; the ground stands over it by `above`.
        above = sunk + ground_relief(game + slant * sunk);
    }
    // Where the ray crossed the relief between the last two steps.
    let cross = select(clamp(-last_above / max(above - last_above, 1.0e-6), 0.0, 1.0), 0.0, bottom < 0.001);
    let on_relief = game + slant * mix(last_sunk, sunk, cross);
    ground_hit = vec4<f32>(on_relief, ground_field(on_relief), fade);
    return on_relief;
}
// How much of the light from `light` reaches the ground where the view ray
// met it, past the cover's pieces and the bumps between it and the light:
// eight steps up toward the light, darker the more the ground stands over
// the ray.
fn ground_shadow(light: vec3<f32>) -> f32 {
    let face = ground_hit_face;
    let rise = dot(light, face);
    let strength = ground.look.x * smoothstep(0.03, 0.25, rise);
    let climb = ground_field_top() - ground_hit.z;
    if strength < 0.001 || climb < 0.002 {
        return 1.0;
    }
    let side = vec2<f32>(dot(light, ground_along_x(face)), dot(light, ground_along_y(face)));
    // How far across the ground the ray to the light goes for each metre it
    // climbs, at most as far as a light 10 degrees up would.
    let reach = side / max(rise, 0.18);
    var blocked = 0.0;
    for (var i = 1; i <= 8; i++) {
        let up = climb * f32(i) / 8.0;
        let over = ground_field(ground_hit.xy + reach * up) - (ground_hit.z + up);
        blocked = max(blocked, over / up);
    }
    return 1.0 - strength * clamp(blocked * 4.0, 0.0, 1.0);
}
// The ground's blended height at `game`, from 0 (its deepest) to 1 (its
// top), with the layers' weights `w` of the pixel and its footprint.
fn ground_height(game: vec2<f32>, w: vec4<f32>, across: vec2<f32>, along: vec2<f32>) -> f32 {
    let count = u32(ground.info.w);
    var height = vec4<f32>(0.0);
    var stand = vec4<f32>(-1.0e9);
    var highest = -1.0e9;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && w[i] > 0.004 {
            let t = ground.tiles[i];
            height[i] = textureSampleGrad(ground_surfaces, ground_surface_sampler, game * t, i, across * t, along * t).a;
            stand[i] = min(w[i], 1.0) + height[i] * ground.blend.x;
            highest = max(highest, stand[i]);
        }
    }
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0u; i < count; i++) {
        let share = max(stand[i] - highest + ground.blend.y, 0.0);
        sum += height[i] * share;
        total += share;
    }
    return sum / max(total, 1.0e-5);
}
// The shading normal of a face with normal `face` under the ground's
// `normal` (X and Y along game X and Y, which are Bevy X and -Z).
fn ground_shading_normal(face: vec3<f32>, normal: vec2<f32>) -> vec3<f32> {
    let along_x = ground_along_x(face);
    let along_y = ground_along_y(face);
    let up = sqrt(max(1.0 - dot(normal, normal), 0.0));
    return normalize(along_x * normal.x + along_y * normal.y + face * up);
}
// The map view's colour at `world`: the strongest surface layer's colour,
// with each cover layer's colour laid over it by its share (its weight, up
// to 1), in stripes so the surface under it still shows.
fn ground_map_colour(world: vec3<f32>, lit: f32) -> vec3<f32> {
    let w = ground_weights(world, lit);
    let count = u32(ground.info.w);
    var best = 4u;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && (best == 4u || w[i] > w[best]) {
            best = i;
        }
    }
    var colour = vec3<f32>(0.05);
    if best < 4u && w[best] > 0.0 {
        colour = ground.colours[best].rgb;
    }
    // Stripes 60 cm apart, across the diagonal.
    let stripe = fract((world.x - world.z) / 0.6) < 0.5;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w > 0.5 && stripe {
            colour = mix(colour, ground.colours[i].rgb, clamp(w[i], 0.0, 1.0));
        }
    }
    return colour;
}
}
