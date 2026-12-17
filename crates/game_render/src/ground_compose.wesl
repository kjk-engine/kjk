// The ground's composition: its params, its bindings (52 to 59) and the
// functions that blend its surfaces and find its cover's pieces. The main
// surface shader reads them through `odyssey_ground.wesl`, and the ground
// canvas's update pass (`ground_canvas.wesl`) runs the same functions, so the
// canvas cannot drift from what the floor draws.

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
@group(constants::MATERIAL_BIND_GROUP) @binding(52) var ground_mask: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(53) var ground_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(54) var<storage, read> ground: GroundParams;
// Each surface layer's picture: its colour, and its height in alpha.
@group(constants::MATERIAL_BIND_GROUP) @binding(55) var ground_surfaces: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(56) var ground_surface_sampler: sampler;
// Each surface layer's normal X and Y (OpenGL) in RG, roughness in B and
// occlusion in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(57) var ground_surfaces_pbr: texture_2d_array<f32>;
// A cover's tiles, each level after the other: the colour with alpha, and
// the normal's X and Y (OpenGL) in RG, the height in B and each piece's
// rank, the order it fell in, in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(58) var ground_cover: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(59) var ground_cover_data: texture_2d_array<f32>;
// The cover's piece at a pixel: its colour, its data (alpha 0 when there
// is none) and how much of the cover lies around it.
struct CoverPiece {
    colour: vec3<f32>,
    data: vec4<f32>,
    there: bool,
    around: f32,
}
// The weights of the ground's layers at `world` (Bevy space), from 0 to 2,
// each taken down where it grows only in shade and the lightmap there reads
// `lit` (Rec. 601 luma).
fn ground_weights(world: vec3<f32>, lit: f32) -> vec4<f32> {
    // Seen from above: game X is Bevy X, game Y is Bevy -Z.
    return ground_weights_at(vec2<f32>(world.x, -world.z), lit);
}
// The same at `game` (game X and Y).
fn ground_weights_at(game: vec2<f32>, lit: f32) -> vec4<f32> {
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
}
