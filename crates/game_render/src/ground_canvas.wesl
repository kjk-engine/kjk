// The ground canvas's update pass (`ground_canvas.rs`): it draws tiles of 32
// by 32 texels into the canvas's levels, each texel the ground's relief at
// its centre, seen from above. It runs the floor's own composition
// (`ground_compose.wesl`) with a footprint of one texel, as if a camera
// looked straight down at the level's resolution.

import kjk::ground_compose::{ground, ground_cover_piece, ground_height, ground_loose, ground_weights_at, print_look};
import kjk::ground_stamps::{stamp_piece_top, stamps_at, stamps_on};

// `info`: x the texels across a level, y the finest level's texel in
// metres, z how many tiles the list holds, w unused. Each tile: x its
// level, y and z the world texel of its corner (the texel at game X and Y
// `(i + 0.5) * texel`), w unused.
struct CanvasTiles {
    info: vec4<f32>,
    tiles: array<vec4<i32>>,
}
@group(0) @binding(0) var<storage, read> tiles: CanvasTiles;
@group(0) @binding(1) var canvas_out: texture_storage_2d_array<rgba8unorm, write>;

// Each workgroup draws an eighth of a tile's rows and an eighth of its
// columns, one texel a thread.
@compute @workgroup_size(8, 8, 1)
fn draw(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    if f32(group.z) >= tiles.info.z {
        return;
    }
    let tile = tiles.tiles[group.z];
    let level = tile.x;
    let side = i32(tiles.info.x);
    let texel = tiles.info.y * exp2(f32(level));
    let at = tile.yz + vec2<i32>(group.xy * 8u + local.xy);
    let game = (vec2<f32>(at) + 0.5) * texel;
    let across = vec2<f32>(texel, 0.0);
    let along = vec2<f32>(0.0, texel);
    // Shade from the lightmap is not known from above; a ground file with a
    // layer that grows only in shade has no canvas (`ground::canvas_allowed`).
    let w = ground_weights_at(game, 1.0);
    let height = ground_height(game, w, across, along);
    var piece_height = 0.0;
    let cover_layer = i32(ground.cover.x);
    if cover_layer >= 0 {
        let share = clamp(w[u32(cover_layer)], 0.0, 1.0);
        if share > 0.004 {
            let piece = ground_cover_piece(game, share, across, along);
            if piece.there {
                piece_height = piece.data.b;
            }
        }
    }
    var relief_height = height;
    if stamps_on() {
        // The prints press the mud down and flatten it; the pieces lie on
        // it. G then counts in the stamps' scale (`ground.stamps.y`).
        let relief = max(ground.blend.w, 1.0e-4);
        let mud = -(1.0 - height) * relief;
        let rest = -0.5 * relief;
        let st = stamps_at(game, across, along, false, 0.0, ground_loose(w));
        let pressed = mud + (rest - mud) * print_look(st.press_look, 2u).z * st.press + st.dz;
        relief_height = clamp(1.0 + pressed / relief, 0.0, 1.0);
        let scale = ground.stamps.y;
        piece_height *= ground.cover_look.w / scale;
        if st.piece_cover > 0.5 {
            let top = stamp_piece_top(st, w);
            if top > pressed {
                piece_height = max(piece_height, clamp((top - pressed) / scale, 0.0, 1.0));
            }
        }
    }
    let wrapped = ((at % side) + side) % side;
    textureStore(canvas_out, wrapped, level, vec4<f32>(relief_height, piece_height, 0.0, 0.0));
}
