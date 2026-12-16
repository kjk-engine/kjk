//! The reticle round the target (`kjk_game::screens::hud::interaction_reticle`): a
//! square centred on the target's middle, as wide as the target looks,
//! kept between its smallest and largest side, and each game's own texture.

use super::{Check, check, expect, near};
use crate::draw::TextureId;
use crate::screens::hud::{
    DOT_RADIUS, INTERACTION_RETICLE, RETICLE_GLOW_REACH, interaction_reticle,
    interaction_reticle_texture, styled_reticle,
};
use crate::vm::{ReticleStyle, TargetReticle};

pub(super) fn all() -> Vec<Check> {
    let frame = (1920, 1080);
    let texture = TextureId::WHITE;
    let at = |at: [f32; 2], tall: f32| {
        interaction_reticle(
            frame,
            TargetReticle {
                at,
                tall,
                ..TargetReticle::default()
            },
            texture,
            true,
        )
    };
    // A target a tenth of the window wide, a third across and half down:
    // a reticle half as wide.
    let middle = at([1.0 / 3.0, 0.5], 0.1);
    let [left, top, width, height] = middle.rect;
    let centred = near(left + width / 2.0, 640.0)
        && near(top + height / 2.0, 540.0)
        && near(width, 54.0)
        && near(height, 54.0)
        && middle.additive
        && middle.texture == texture;
    // Far away it keeps its smallest side, close by its largest. At half
    // the height the sides are half as many pixels.
    let (least, most) = INTERACTION_RETICLE;
    let far = at([0.5, 0.5], 0.001).rect[2];
    let close = at([0.5, 0.5], 2.0).rect[2];
    let half = interaction_reticle(
        (960, 540),
        TargetReticle {
            at: [0.5, 0.5],
            tall: 0.001,
            ..TargetReticle::default()
        },
        texture,
        false,
    );
    let kept = near(far, least) && near(close, most) && near(half.rect[2], least / 2.0);
    let textures = [
        interaction_reticle_texture(vfs::Game::Kotor1, false),
        interaction_reticle_texture(vfs::Game::Kotor1, true),
        interaction_reticle_texture(vfs::Game::Kotor2, false),
        interaction_reticle_texture(vfs::Game::Kotor2, true),
    ];
    let games = textures
        == [
            "friendlyreticle2",
            "combatreticle",
            "friendlyreticle",
            "combatreticle",
        ];
    // The enemy reticle's styles: Vanilla alone, Glow as Vanilla (the game
    // gives the Glow style no reticle), Dot without its smooth textures as
    // the crosshair's stepped dot on the point with a white ring round it
    // that leaves the dot's middle bare.
    let styled_with = |style, smooth| {
        styled_reticle(
            frame,
            TargetReticle {
                at: [0.25, 0.75],
                tall: 0.1,
                style,
                pulse: 0.0,
                faded: 0.0,
                locked: true,
                friendly: false,
            },
            (texture, true),
            smooth,
            1.0,
            [0.0, 1.0, 0.0],
        )
    };
    let styled = |style| styled_with(style, None);
    let vanilla = styled(ReticleStyle::Vanilla);
    let glow = styled(ReticleStyle::Glow);
    let dot = styled(ReticleStyle::Dot);
    let middle_dot = [480.0, 810.0];
    let covers = |quad: &crate::draw::Quad, [x, y]: [f32; 2]| {
        let [left, top, width, height] = quad.rect;
        x >= left && x <= left + width && y >= top && y <= top + height
    };
    let white = |quad: &&crate::draw::Quad| quad.color[..3] == [1.0, 1.0, 1.0];
    let ring_bare = dot
        .iter()
        .filter(white)
        .all(|quad| !covers(quad, middle_dot));
    let ring_round = dot
        .iter()
        .filter(white)
        .any(|quad| covers(quad, [middle_dot[0] + 5.0, middle_dot[1]]));
    let dot_tinted = dot
        .iter()
        .any(|quad| quad.color == [0.0, 1.0, 0.0, 1.0] && covers(quad, middle_dot));
    let styles = vanilla.len() == 1 && glow == vanilla && ring_bare && ring_round && dot_tinted;
    // With them, Dot is three smooth squares round the point: the white
    // ring reaching past the dark edge, the edge, and the tinted dot, each
    // as wide as its radius says at this layout's height.
    let smooth = styled_with(ReticleStyle::Dot, Some((texture, texture)));
    let scale = frame.1 as f32 / 1080.0;
    let radii = [
        DOT_RADIUS + 1.0 + RETICLE_GLOW_REACH,
        DOT_RADIUS + 1.0,
        DOT_RADIUS,
    ]
    .map(|radius| radius * scale);
    let centred_on = |quad: &crate::draw::Quad, radius: f32| {
        let [left, top, width, height] = quad.rect;
        (left + width / 2.0 - middle_dot[0]).abs() < 0.01
            && (top + height / 2.0 - middle_dot[1]).abs() < 0.01
            && (width - radius * 2.0).abs() < 0.01
            && (height - radius * 2.0).abs() < 0.01
    };
    // At the height of the pulse after a swap, only the ring is wider and
    // fainter: the edge and the dot keep their place and size.
    let pulsed = styled_reticle(
        frame,
        TargetReticle {
            at: [0.25, 0.75],
            tall: 0.1,
            style: ReticleStyle::Dot,
            pulse: 1.0,
            faded: 0.0,
            locked: true,
            friendly: false,
        },
        (texture, true),
        Some((texture, texture)),
        1.0,
        [0.0, 1.0, 0.0],
    );
    let pulse_ok = pulsed.len() == 3
        && pulsed[0].rect[2] > smooth.first().map_or(f32::MAX, |ring| ring.rect[2])
        && pulsed[0].color[3] < smooth.first().map_or(0.0, |ring| ring.color[3])
        && centred_on(&pulsed[0], pulsed[0].rect[2] / 2.0)
        && pulsed[1..]
            .iter()
            .zip(&smooth[1..])
            .all(|(a, b)| a.rect == b.rect);
    // The Dot on an enemy looked at without the lock is in the HUD's enemy
    // red; a reticle half faded is drawn at half its strength.
    let unlocked = styled_reticle(
        frame,
        TargetReticle {
            at: [0.25, 0.75],
            tall: 0.1,
            style: ReticleStyle::Dot,
            ..TargetReticle::default()
        },
        (texture, true),
        Some((texture, texture)),
        1.0,
        [0.0, 1.0, 0.0],
    );
    let [red, green, blue] = crate::screens::hud::HOSTILE;
    let red_ok = unlocked.get(2).map(|dot| dot.color) == Some([red, green, blue, 1.0]);
    let half_faded = styled_reticle(
        frame,
        TargetReticle {
            at: [0.25, 0.75],
            tall: 0.1,
            faded: 0.5,
            ..TargetReticle::default()
        },
        (texture, true),
        None,
        1.0,
        [0.0, 1.0, 0.0],
    );
    let fade_ok =
        half_faded.len() == 1 && (half_faded[0].color[3] - vanilla[0].color[3] * 0.5).abs() < 1e-5;
    let smooth_ok = smooth.len() == 3
        && smooth
            .iter()
            .zip(radii)
            .all(|(quad, radius)| centred_on(quad, radius))
        && smooth[0].color[..3] == [1.0, 1.0, 1.0]
        && smooth[2].color == [0.0, 1.0, 0.0, 1.0]
        && pulse_ok
        && red_ok
        && fade_ok;
    vec![
        check(
            "enemy_reticle_styles",
            expect(
                &format!(
                    "vanilla {}, glow {}, dot {} (ring bare {ring_bare}, round {ring_round}, dot {dot_tinted})",
                    vanilla.len(),
                    glow.len(),
                    dot.len()
                ),
                styles,
            )
            .map(|()| "the combat reticle, or a glowing dot on the chest".into()),
        ),
        check(
            "enemy_reticle_dot_smooth",
            expect(
                &format!(
                    "{} squares: {:?}",
                    smooth.len(),
                    smooth.iter().map(|quad| quad.rect).collect::<Vec<_>>()
                ),
                smooth_ok,
            )
            .map(|()| "the Dot style drawn from the smooth disc and ring, centred, at its sizes; the ring alone swells in a pulse; red without the lock; faded by its share".into()),
        ),
        check(
            "interaction_reticle_centred",
            expect(&format!("rect {:?}", middle.rect), centred).map(|()| {
                "a square on the target's middle, half the width the target looks".into()
            }),
        ),
        check(
            "interaction_reticle_kept",
            expect(
                &format!("far {far}, close {close}, far at 540 high {}", half.rect[2]),
                kept,
            )
            .map(|()| format!("{least} to {most} pixels at 1080 high")),
        ),
        check(
            "interaction_reticle_texture",
            expect(&format!("{textures:?}"), games).map(|()| {
                "KOTOR 1's ring, KOTOR 2's square, the red combat reticle on a foe".into()
            }),
        ),
    ]
}

/// The off-screen arrow (`kjk_game::screens::hud::offscreen_arrow`): the chevron near
/// the side of the screen the target is on, pointing toward it, never at
/// the edge, moving up and down only so far, tinted with the reticle's own
/// strongest colour (`kjk_game::screens::hud::reticle_ink`), and drawn from kjk's
/// smooth chevron texture (`icons::chevron_icon`).
pub(super) fn arrow() -> Vec<Check> {
    use crate::icons::{CHEVRON, CHEVRON_SIDE, CHEVRON_TIP, chevron_icon};
    use crate::raster::Pixels;
    use crate::screens::hud::{
        OFFSCREEN_ARROW_MARGIN, OFFSCREEN_ARROW_RISE, OFFSCREEN_ARROW_SIDE, offscreen_arrow,
        reticle_ink,
    };
    use crate::vm::TargetArrow;
    let frame = (1920, 1080);
    let texture = TextureId::WHITE;
    let ink = [0.2, 0.4, 0.9, 1.0];
    let arrow =
        |toward: [f32; 2]| offscreen_arrow(frame, TargetArrow { toward }, texture, ink, true);
    // The chevron's tip: the point of the texture where its tip is drawn,
    // turned with the quad.
    let tip = |quad: &crate::draw::Quad| {
        let [left, top, width, height] = quad.rect;
        let middle = [left + width / 2.0, top + height / 2.0];
        let ahead = (CHEVRON_TIP - 0.5) * width;
        let (sin, cos) = quad.spin.sin_cos();
        [middle[0] + ahead * cos, middle[1] + ahead * sin]
    };
    let margin = OFFSCREEN_ARROW_MARGIN;
    let (right, left) = (arrow([1.0, 0.0]), arrow([-1.0, 0.0]));
    let (right_tip, left_tip) = (tip(&right), tip(&left));
    // Pointing right, the tip is near the right edge and level with the
    // middle. Pointing left, it is near the left edge. Never on the edge.
    let sides = near(right_tip[0], 1920.0 - margin)
        && near(right_tip[1], 540.0)
        && near(left_tip[0], margin)
        && near(left_tip[1], 540.0)
        && near(right.spin, 0.0)
        && near(left.spin.abs(), std::f32::consts::PI);
    // A target a little above and to the right: the arrow at the right
    // edge, moved up a little and tilted up. One far above stays within
    // the rise. Straight up still goes to a side.
    let tilted = tip(&arrow([1.0, -0.1]));
    let steep = tip(&arrow([0.05, -1.0]));
    let up = tip(&arrow([0.0, -1.0]));
    let rise = OFFSCREEN_ARROW_RISE * 540.0;
    let out_from_middle = |toward: [f32; 2]| {
        let quad = arrow(toward);
        let [left, top, w, h] = quad.rect;
        ((top + h / 2.0 - 540.0).atan2(left + w / 2.0 - 960.0) - quad.spin).abs() < 1e-3
    };
    let radial = [[1.0, -0.1], [0.05, -1.0], [-1.0, 0.4], [0.3, 1.0]]
        .into_iter()
        .all(out_from_middle);
    let moves = tilted[1] < 540.0
        && radial
        && tilted[1] > 540.0 - rise
        && near(tilted[0], 1920.0 - margin)
        && near(steep[1], 540.0 - rise)
        && up[0] > 960.0;
    // Tinted with the ink, adding as the reticle does, its square
    // `OFFSCREEN_ARROW_SIDE` at 1080 high and half that at 540 high.
    let tinted = right.color == ink && right.additive && right.texture == texture;
    let small = offscreen_arrow(
        (960, 540),
        TargetArrow { toward: [1.0, 0.0] },
        texture,
        ink,
        false,
    );
    let sized = near(right.rect[2], OFFSCREEN_ARROW_SIDE)
        && near(small.rect[2] * 2.0, right.rect[2])
        && !small.additive;
    // The texture: smooth edges (many partly covered pixels), the same above
    // and below its middle, and solid at its tip.
    let (side, _, rgba) = chevron_icon(CHEVRON).unwrap_or((0, 0, Vec::new()));
    let alpha = |x: u32, y: u32| {
        rgba.get(((y * side + x) * 4 + 3) as usize)
            .copied()
            .unwrap_or(0)
    };
    let partial = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| (1..255).contains(&p[3]))
        .count();
    let mirrored = (0..side).all(|y| (0..side).all(|x| alpha(x, y) == alpha(x, side - 1 - y)));
    let tip_x = (CHEVRON_TIP * side as f32) as u32;
    let solid = alpha(tip_x - 6, side / 2) == 255 && alpha(tip_x + 4, side / 2) == 0;
    let smooth = side == CHEVRON_SIDE && partial > 100 && mirrored && solid;
    // The reticle's ink: the brightest, most opaque texel's colour.
    let mut rgba = vec![0u8; 4 * 4 * 2];
    rgba[(5 * 4)..(5 * 4 + 4)].copy_from_slice(&[40, 90, 200, 255]);
    rgba[(2 * 4)..(2 * 4 + 4)].copy_from_slice(&[20, 40, 90, 128]);
    let found = reticle_ink(&Pixels {
        width: 4,
        height: 2,
        rgba,
        shape: false,
    });
    let empty = reticle_ink(&Pixels {
        width: 2,
        height: 2,
        rgba: vec![0; 16],
        shape: false,
    });
    let ink_found =
        found == Some([40.0 / 255.0, 90.0 / 255.0, 200.0 / 255.0, 1.0]) && empty.is_none();
    vec![
        check(
            "offscreen_arrow_sides",
            expect(&format!("right tip {right_tip:?}, left tip {left_tip:?}"), sides)
                .map(|()| format!("tip {margin} pixels in from the edge, level with the middle")),
        ),
        check(
            "offscreen_arrow_moves",
            expect(
                &format!("tilted tip {tilted:?}, steep tip {steep:?}, straight up {up:?}, pointing out from the middle {radial}"),
                moves,
            )
            .map(|()| "up and down with the target, within the rise, at a side, pointing out from the middle".into()),
        ),
        check(
            "offscreen_arrow_drawn",
            expect(
                &format!(
                    "tinted {tinted}, sized {sized}, texture {side} wide with {partial} soft pixels, mirrored {mirrored}, solid tip {solid}"
                ),
                tinted && sized && smooth,
            )
            .map(|()| "the smooth chevron, tinted with the reticle's colour, sized to the screen".into()),
        ),
        check(
            "offscreen_arrow_ink",
            expect(&format!("found {found:?}, empty {empty:?}"), ink_found)
                .map(|()| "the brightest, most opaque colour of the reticle".into()),
        ),
    ]
}

/// The off-screen arrow keeps off the HUD (`kjk_game::screens::hud::arrow_clear_of`):
/// a piece of the HUD counts as part of the screen's edge.
pub(super) fn arrow_clear() -> Vec<Check> {
    use crate::screens::hud::{OFFSCREEN_ARROW_GAP, arrow_clear_of, hud_edges, offscreen_arrow};
    use crate::vm::TargetArrow;
    let frame = (1920, 1080);
    let ink = [1.0; 4];
    let arrow = |toward: [f32; 2]| {
        offscreen_arrow(frame, TargetArrow { toward }, TextureId::WHITE, ink, true)
    };
    let overlaps = |a: [f32; 4], b: [f32; 4], gap: f32| {
        a[0] < b[0] + b[2] + gap
            && a[0] + a[2] > b[0] - gap
            && a[1] < b[1] + b[3] + gap
            && a[1] + a[3] > b[1] - gap
    };
    // Whether a quad points straight out from the middle of the screen
    // through its own middle.
    let radial = |quad: &crate::draw::Quad| {
        let [left, top, w, h] = quad.rect;
        let out = ((top + h / 2.0 - 540.0).atan2(left + w / 2.0 - 960.0) - quad.spin).abs();
        out < 1e-3 || (out - std::f32::consts::TAU).abs() < 1e-3
    };
    // A minimap in the top left, a bar of buttons in the top right, and a
    // tint over the whole screen, which is no piece of the edge.
    // The minimap is taller than the game's, so that the arrow at its
    // highest is sure to meet it.
    let minimap = [10.0, 5.0, 260.0, 300.0];
    let buttons = [1440.0, 5.0, 475.0, 70.0];
    let mut tint = crate::draw::Quad::solid([0.0, 0.0, 1920.0, 1080.0], [1.0, 0.0, 0.0, 0.3]);
    tint.additive = false;
    let quads = [
        crate::draw::Quad::solid(minimap, [1.0; 4]),
        crate::draw::Quad::solid(buttons, [1.0; 4]),
        tint,
    ];
    let edges = hud_edges(&quads, frame);
    let found = edges == [minimap, buttons];
    // Pointing far up on the left, the arrow would sit beside the minimap:
    // it moves clear of it, keeping the gap.
    let before = arrow([-0.2, -1.0]);
    let after = arrow_clear_of(before, &edges, frame);
    let met = overlaps(before.rect, minimap, OFFSCREEN_ARROW_GAP) && after.rect != before.rect;
    let clear = edges
        .iter()
        .all(|edge| !overlaps(after.rect, *edge, OFFSCREEN_ARROW_GAP - 0.01))
        && radial(&after)
        && radial(&before)
        && after.rect[2] == before.rect[2];
    // Beside nothing, it stays where it is.
    let free = arrow([1.0, 0.1]);
    let kept = arrow_clear_of(free, &edges, frame).rect == free.rect;
    // It stays on the screen.
    let inside = after.rect[0] >= 0.0
        && after.rect[1] >= 0.0
        && after.rect[0] + after.rect[2] <= 1920.0
        && after.rect[1] + after.rect[3] <= 1080.0;
    vec![check(
        "offscreen_arrow_clear_of_hud",
        expect(
            &format!(
                "edges {edges:?}, before {:?}, after {:?}, met {met}, kept {kept}",
                before.rect, after.rect
            ),
            found && met && clear && kept && inside,
        )
        .map(|()| "the HUD's pieces count as the edge; the arrow keeps its gap from them".into()),
    )]
}
