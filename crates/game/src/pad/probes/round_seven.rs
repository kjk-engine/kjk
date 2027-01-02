//! Bugs found in the seventh round of testing the controller, each checked
//! here so that it stays fixed.

use super::*;

/// The chord modifier held lights the HUD's main set (`Actions::
/// modifier_held`) only where its face buttons fire slots 1 to 4: LB alone
/// lights it; LB in the open power wheel (where every press is on the
/// first layer) does not; LB with RB down, before the Hold Time, does not
/// either, as A then fires slot 5.
pub(super) fn modifier_lit_only_where_it_fires() -> Result<String, String> {
    let lit = |wheel: bool, rb: bool| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(PadMap::default());
        if wheel {
            world.0.insert_resource(crate::hud_api::ActionWheelState {
                open: true,
                ..Default::default()
            });
        }
        world.button(pad, SHIFT, true);
        world.wait(16.0);
        if rb {
            world.button(pad, RB, true);
            world.wait(16.0);
        }
        world.actions().modifier_held
    };
    let got = [lit(false, false), lit(true, false), lit(false, true)];
    check(
        got == [true, false, false],
        format!("LB lit (alone, in the wheel, with RB) {got:?}"),
    )
}

/// With Second set's chord down (LB with RB), a face button whose slot of
/// the second set is unbound (slot 7 on X) does nothing: it is not LB's
/// X, which would use slot 3.
pub(super) fn unbound_set_slot() -> Result<String, String> {
    use GamepadButton::West as X;
    let map = PadMap::with([(Action::Bar7, None)]);
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map);
    world.button(pad, SHIFT, true);
    world.wait(16.0);
    world.button(pad, RB, true);
    world.wait(16.0);
    world.button(pad, X, true);
    let actions = world.actions();
    let (seven, three) = (actions.pressed(Action::Bar7), actions.pressed(Action::Bar3));
    check(
        !seven && !three,
        format!("LB, RB, then X with slot 7 unbound: slot 7 {seven}, slot 3 {three}"),
    )
}

/// Every kind of pad names the D-pad's buttons as the Layout's panel does
/// ("D-pad right", not "Right"), so the sentences that name them read
/// "Hold D-pad right to block", "Which one does D-pad right replace?" and
/// a prompt "LB+D-pad down".
pub(super) fn d_pad_full_names() -> Result<String, String> {
    let kinds = [
        PadKind::Xbox,
        PadKind::PlayStation,
        PadKind::PlayStation4,
        PadKind::Nintendo,
        PadKind::Deck,
        PadKind::SteamController,
    ];
    let mut wrong = Vec::new();
    for kind in kinds {
        for (button, named) in kind.names() {
            if button.starts_with("DPad") && !named.starts_with("D-pad ") {
                wrong.push(format!("{kind:?} {button}: {named}"));
            }
        }
    }
    let chord = Chord::named("LB+DPadDown").map(|chord| PadKind::Xbox.chord(chord));
    check(
        wrong.is_empty() && chord.as_deref() == Some("LB+D-pad down"),
        format!("short names {wrong:?}; LB with the D-pad's down {chord:?}"),
    )
}

/// With the chord modifier unbound, the slots whose chords are on it
/// (slots 1 to 4, and 5 to 8 through Second set's) still reach the HUD
/// and the action bar setup page, as they will once a modifier is bound:
/// they all went, leaving no slots. Second set unbound too still leaves
/// 5 to 8 out, and a slot with no chord stays out.
pub(super) fn modifier_unbound_slots_shown() -> Result<String, String> {
    let unbound = PadMap::default().without_modifier();
    let shown = |map: &PadMap| {
        [Action::Bar1, Action::Bar4, Action::Bar5, Action::Bar8].map(|bar| map.reaches(bar))
    };
    let no_set = PadMap::with([(Action::SecondSet, None)]).without_modifier();
    let no_slot = PadMap::with([(Action::Bar2, None)]).without_modifier();
    let (all, without_set, without_slot) = (
        shown(&unbound),
        shown(&no_set),
        no_slot.reaches(Action::Bar2),
    );
    check(
        all == [true; 4] && without_set == [true, true, false, false] && !without_slot,
        format!(
            "slots 1, 4, 5, 8 {all:?}; with Second set unbound {without_set:?}; slot 2 unbound {without_slot}"
        ),
    )
}
