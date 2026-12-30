//! Bugs found in the sixth round of testing the controller, each checked
//! here so that it stays fixed.

use super::*;

/// A "Guns" binding on a chord of a button other than the chord
/// modifier (Switch leader on LT with A) acts with a gun: A goes down on
/// LT's layer, so it does not jump as well, and the leader switches.
/// Without a gun A jumps.
pub(super) fn gun_chord_other_modifier() -> Result<String, String> {
    use GamepadButton::{LeftTrigger2, South};
    let map = PadMap::default().with_gun(
        true,
        [(
            Action::Leader,
            vec![Chord {
                modifier: Some(LeftTrigger2),
                button: South,
                held: false,
            }],
        )],
    );
    let read = |gun: bool| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(map.clone());
        world.0.insert_resource(GunMode(gun));
        world.button(pad, LeftTrigger2, true);
        world.button(pad, South, true);
        let actions = world.actions();
        (
            actions.pressed(Action::Leader),
            actions.pressed(Action::Jump),
        )
    };
    let (gun, blade) = (read(true), read(false));
    check(
        gun == (true, false) && blade == (false, true),
        format!("(leader, jump) with a gun {gun:?}, without {blade:?}"),
    )
}

/// A prompt names a slot of the action bar's second set (the medical
/// token where medpacs are in slot 5) by Second set's chord and its
/// button, "LB+RB+A", never "?+A"; with Second set unbound, by none.
pub(super) fn second_set_prompt() -> Result<String, String> {
    let map = PadMap::default();
    let named = |map: &PadMap, action| {
        map.chord(action)
            .and_then(|chord| prompt_chord(PadKind::Xbox, map, chord))
    };
    let slot = named(&map, Action::Bar5);
    let first = named(&map, Action::Bar1);
    let unset = PadMap::with_modifier(DEFAULT_MODIFIER, [(Action::SecondSet, None)]);
    let none = named(&unset, Action::Bar5);
    check(
        slot.as_deref() == Some("LB+RB+A") && first.as_deref() == Some("LB+A") && none.is_none(),
        format!("slot 5 {slot:?}, slot 1 {first:?}, slot 5 with Second set unbound {none:?}"),
    )
}

/// A "Guns" binding of one of the power wheel's own steps (Previous
/// power on X) steps the open wheel with a gun, as the Bindings list's
/// "Guns" view offers it: it went down on the wheel's layer by the
/// gun's map, but stepped by the map without guns, so it did nothing.
/// Without a gun X steps nothing there.
pub(super) fn gun_wheel_step() -> Result<String, String> {
    use GamepadButton::West;
    let map = super::without_more(PadMap::default())
        .with_gun(true, [(Action::PreviousPower, vec![alone(West)])]);
    let steps = |gun: bool| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(map.clone());
        world.0.insert_resource(GunMode(gun));
        world.0.insert_resource(crate::hud_api::ActionWheelState {
            open: true,
            ..Default::default()
        });
        let tapped = super::wheel_tap(&mut world, pad, West, 16.0);
        tapped
            .iter()
            .map(|(step, ..)| i32::from(*step))
            .sum::<i32>()
    };
    let (gun, blade) = (steps(true), steps(false));
    check(
        gun == -1 && blade == 0,
        format!("X's steps in the wheel with a gun {gun}, without {blade}"),
    )
}

/// LB with the attack's button is the attack made while blocking (the
/// perfect block) wherever Block is on LB, by any of its buttons, not its
/// first alone: with Block on LT and on LB too, LB held with RT blocks,
/// attacks and asks for a blaster's feat, and holds no saber throw (the
/// kata it made before, as if Block were not on LB).
pub(super) fn block_second_button() -> Result<String, String> {
    use GamepadButton::{LeftTrigger2 as Lt, RightTrigger2 as Rt};
    let map = PadMap::with_modifier(DEFAULT_MODIFIER, [(Action::Block, Some(alone(Lt)))])
        .with_more(false, [(Action::Block, vec![alone(SHIFT)])]);
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map.clone());
    world.button(pad, SHIFT, true);
    world.button(pad, Rt, true);
    let actions = world.actions();
    let held = [Action::Attack, Action::Block, Action::DuelAltAttack].map(|a| actions.held(a));
    let got = [held[0], held[1], held[2], actions.feat_under_block];
    let blocks = map.chords(Action::Block);
    check(
        got == [true, true, false, true],
        format!("Block on {blocks:?}: (attack, block, throw, feat) for LB with RT {got:?}"),
    )
}

/// Second set on a second button (LB with the D-pad's left held, beside
/// LB with RB held) reaches slots 5 to 8 there too: LB, then the D-pad's
/// left held past the hold time, then A uses slot 5, not slot 1.
pub(super) fn second_set_more() -> Result<String, String> {
    use GamepadButton::{DPadLeft, South as A};
    let more = Chord {
        modifier: Some(SHIFT),
        button: DPadLeft,
        held: true,
    };
    let map = PadMap::default().with_more(false, [(Action::SecondSet, vec![more])]);
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map.clone());
    world.button(pad, SHIFT, true);
    world.wait(16.0);
    world.button(pad, DPadLeft, true);
    for _ in 0..20 {
        world.wait(16.0);
    }
    let set = world.actions().held(Action::SecondSet);
    world.button(pad, A, true);
    let actions = world.actions();
    let (five, one) = (actions.pressed(Action::Bar5), actions.pressed(Action::Bar1));
    check(
        set && five && !one,
        format!(
            "Second set on {:?}: held {set}, then A: slot 5 {five}, slot 1 {one}",
            map.chords(Action::SecondSet)
        ),
    )
}

/// Block on LT and on LB too, Next power on LB: LB pressed in the open
/// wheel and still held as it shuts blocks again at once, as it does where
/// LB is Block's first button, and stops as LB is let go.
pub(super) fn block_back_after_wheel() -> Result<String, String> {
    use GamepadButton::LeftTrigger2 as Lt;
    let map = super::without_more(PadMap::with(vec![
        (Action::NextPower, Chord::named("LeftTrigger")),
        (Action::Block, Some(alone(Lt))),
    ]))
    .with_more(false, [(Action::Block, vec![alone(SHIFT)])]);
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map);
    world.0.insert_resource(crate::hud_api::ActionWheelState {
        open: true,
        ..Default::default()
    });
    world.button(pad, SHIFT, true);
    let mut frames = vec![super::wheel_read(&world)];
    world.wait(50.0);
    world
        .0
        .insert_resource(crate::hud_api::ActionWheelState::default());
    world.wait(16.0);
    frames.push(super::wheel_read(&world));
    world.button(pad, SHIFT, false);
    frames.push(super::wheel_read(&world));
    let blocks: Vec<bool> = frames.iter().map(|(.., block)| *block).collect();
    check(
        blocks == [false, true, false],
        format!("(steps, swapped, block): in the wheel, shut, let go {frames:?}"),
    )
}

/// The HUD's slots name the buttons that use them now: with a gun
/// equipped, a "Guns" binding of slot 1 on LB with B takes that chord
/// from slot 2 (`gun_displaces`), so slot 2 shows no badge, as no button
/// uses it then; without a gun it shows LB with B.
pub(super) fn gun_slot_badge() -> Result<String, String> {
    let lb_b = Chord {
        modifier: Some(SHIFT),
        button: GamepadButton::East,
        held: false,
    };
    let map = PadMap::default().with_gun(true, [(BAR[0], vec![lb_b])]);
    let badge = |gun: bool| {
        let mut world = bevy::prelude::World::new();
        world.insert_resource(map.clone());
        world.insert_resource(GunMode(gun));
        world.insert_resource(Actions {
            device: Device::Pad(PadKind::Xbox),
            ..Actions::default()
        });
        let mut state = bevy::ecs::system::SystemState::<Prompts>::new(&mut world);
        state
            .get(&world)
            .ok()
            .and_then(|prompts| prompts.bound_label(BAR[1]))
            .and_then(|label| label.badge)
    };
    let (gun, blade) = (badge(true), badge(false));
    let own = ui::icons::pad_texture(PadKind::Xbox.key(), &map.button_names(lb_b));
    check(
        gun.is_none() && blade.as_deref() == Some(own.as_str()),
        format!("slot 2's badge with a gun {gun:?}, without {blade:?}"),
    )
}

/// The power wheel's step badges name the buttons that step it now: with
/// a gun equipped, a "Guns" binding of Next power on the D-pad's up
/// takes that button from Previous power (`gun_displaces`), so its badge
/// is none and Next power's is still its own first; without a gun, each
/// shows its own.
pub(super) fn gun_wheel_badges() -> Result<String, String> {
    use GamepadButton::DPadUp;
    let map = super::without_more(PadMap::with(vec![
        (Action::PreviousPower, Chord::named("DPadUp")),
        (Action::NextPower, Chord::named("DPadDown")),
    ]))
    .with_gun(true, [(Action::NextPower, vec![alone(DPadUp)])]);
    let actions = Actions {
        device: Device::Pad(PadKind::Xbox),
        ..Actions::default()
    };
    let kept = GunnedMap(Some((map.clone(), map.gunned())));
    // The map kept is the one read, never a copy made for the frame.
    let kept_read = [false, true].map(|gun| {
        matches!(
            map_now(Some(&map), gun, Some(&kept)),
            Some(std::borrow::Cow::Borrowed(_))
        )
    });
    let badges = |gun: bool| {
        let now = map_now(Some(&map), gun, Some(&kept));
        wheel_badges(Some(&actions), now.as_deref())
    };
    let (gun, blade) = (badges(true), badges(false));
    let ok = gun
        .as_ref()
        .is_some_and(|[back, on]| back.is_empty() && on.ends_with("dpaddown"))
        && blade
            .as_ref()
            .is_some_and(|[back, on]| back.ends_with("dpadup") && on.ends_with("dpaddown"))
        && kept_read == [true; 2];
    check(
        ok,
        format!(
            "(back, on) with a gun {gun:?}, without {blade:?}; the map kept read, not a copy, without a gun and with one: {kept_read:?}"
        ),
    )
}
