//! Change the stamps before the canvas and the floor read them.
use bevy::prelude::*;
use bevy::render::{render_resource::Buffer, renderer::RenderQueue};
use kjk_game::footprints::{Changes, WORDS};
use kjk_game::ground::{CANVAS_TILE, GroundCanvasFrame};

pub fn write(changes: &Changes, queue: &RenderQueue, buffer: &Buffer) {
    let Some(base) = buffer.size().checked_sub(WORDS as u64 * 4) else {
        return;
    };
    if changes.clear {
        queue.write_buffer(buffer, base, &vec![0; WORDS * 4]);
    }
    for &(offset, words) in &changes.writes {
        let bytes: [u8; 32] = std::array::from_fn(|i| words[i / 4].to_le_bytes()[i % 4]);
        queue.write_buffer(buffer, base + offset as u64 * 4, &bytes);
    }
    for &(offset, word) in &changes.settled {
        queue.write_buffer(buffer, base + offset as u64 * 4, &word.to_le_bytes());
    }
}

pub fn tiles(frame: &GroundCanvasFrame, out: &mut Vec<[i32; 4]>) {
    let tile = CANVAS_TILE as i32;
    for level in 0..frame.levels {
        let corner = frame.corner(level);
        let side = CANVAS_TILE as f32 * GroundCanvasFrame::texel(level);
        for &s in &frame.prints.dirty {
            let at = s.at / side - corner.as_vec2() / tile as f32;
            let extent = s.extent() / side;
            let lo = (at - extent).floor().as_ivec2().max(IVec2::ZERO);
            let hi = (at + extent)
                .floor()
                .as_ivec2()
                .min(IVec2::splat((frame.side / CANVAS_TILE) as i32 - 1));
            let pad = 0.5 * s.forward.abs().element_sum();
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let delta = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - at;
                    if delta.dot(s.forward).abs() <= 0.167 * s.scale / side + pad
                        && delta.dot(s.forward.perp()).abs() <= 0.075 * s.scale / side + pad
                    {
                        out.push([level as i32, corner.x + x * tile, corner.y + y * tile, 0]);
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}
