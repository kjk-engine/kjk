//! The reticle round the target (`screens::hud::interaction_reticle`): a
//! square centred on the target's middle, as wide as the target looks,
//! kept between its smallest and largest side, and each game's own texture.

use super::{Check, check, expect, near};
use crate::draw::TextureId;
use crate::screens::hud::{INTERACTION_RETICLE, interaction_reticle, interaction_reticle_texture};
use crate::vm::TargetReticle;

pub(super) fn all() -> Vec<Check> {
    let frame = (1920, 1080);
    let texture = TextureId::WHITE;
    let at = |at: [f32; 2], tall: f32| {
        interaction_reticle(frame, TargetReticle { at, tall }, texture, true)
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
    vec![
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
