//! The reticle round the target (`screens::hud::interaction_reticle`): a
//! square centred on the target's middle, as wide as the target looks,
//! kept between its smallest and largest side, and each game's own texture.

use super::{Check, check, expect, near};
use crate::draw::TextureId;
use crate::screens::hud::{
    INTERACTION_RETICLE, interaction_reticle, interaction_reticle_texture, styled_reticle,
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
    // The enemy reticle's styles: Vanilla alone, Glow as Vanilla until its
    // own look is merged, Dot as the crosshair's dot on the point with a white ring
    // round it that leaves the dot's middle bare.
    let styled = |style| {
        styled_reticle(
            frame,
            TargetReticle {
                at: [0.25, 0.75],
                tall: 0.1,
                style,
            },
            (texture, true),
            1.0,
            [0.0, 1.0, 0.0],
        )
    };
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
