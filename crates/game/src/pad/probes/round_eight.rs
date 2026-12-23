//! Bugs found in the eighth round of testing the controller, each checked
//! here so that it stays fixed, and the rebind matrix: every action the
//! controller binds, moved to every button each way it may be pressed.

use super::*;

/// The buttons the matrix moves an action to: every one a chord may name
/// but the chord modifier (LB), which it moves to only alone.
const MATRIX_BUTTONS: [GamepadButton; 16] = {
    use GamepadButton::*;
    [
        South,
        East,
        West,
        North,
        RightTrigger,
        LeftTrigger2,
        RightTrigger2,
        Select,
        Start,
        LeftThumb,
        RightThumb,
        DPadUp,
        DPadDown,
        DPadLeft,
        DPadRight,
        Mode,
    ]
};

/// The actions that act in plain play from their chord alone: every one
/// the controller binds, but the power wheel's own (they act only in the
/// open wheel), following (only while watching) and the stick's.
fn matrix_actions() -> Vec<Action> {
    let unshown = [
        Action::CrouchToggle,
        Action::AcceptCall,
        Action::EndCall,
        Action::FreeLook,
        Action::Forward,
        Action::Backward,
        Action::Left,
        Action::Right,
        Action::Walk,
        Action::Follow,
        Action::FollowPrevious,
    ];
    crate::settings::ACTIONS
        .iter()
        .map(|(action, ..)| *action)
        .filter(|action| !unshown.contains(action) && !WHEEL_ONLY.contains(action))
        .collect()
}

/// Every chord the matrix tries: each button alone and with the chord
/// modifier, clicked and held, and the modifier alone.
fn matrix_chords() -> Vec<Chord> {
    let mut chords = vec![alone(SHIFT)];
    for button in MATRIX_BUTTONS {
        chords.extend([
            alone(button),
            held(button),
            shifted(button),
            shifted_held(button),
        ]);
    }
    chords
}

/// The default map with `action` on `chord` alone, in place of every other
/// action that had that very chord (as the binding question's Replace
/// leaves it), the power wheel's own beside it as they share any chord.
fn moved_to(action: Action, chord: Chord) -> PadMap {
    let defaults = PadMap::default();
    // As the action takes it: a long hold's any press is its hold.
    let chord = long_held(action, chord, Some(SHIFT));
    let mut bound: Vec<(Action, Option<Chord>)> = vec![(action, Some(chord))];
    for (other, own) in &defaults.bindings {
        if *other != action
            && !WHEEL_ONLY.contains(other)
            && !ANSWERS.contains(other)
            && own.clicked() == chord.clicked()
            && own.held == chord.held
        {
            bound.push((*other, None));
        }
    }
    PadMap::with(bound)
}

/// The actions pressed on any frame while `chord` is pressed and let go
/// on `map`: its modifier first, its button held as long as the chord
/// needs (`LONG_HOLD_MS` for a long hold), then let go in the other
/// order.
pub(super) fn pressed_by(map: PadMap, chord: Chord, long: bool) -> Vec<Action> {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map);
    world.wait(16.0);
    let all: Vec<Action> = crate::settings::ACTIONS
        .iter()
        .map(|(action, ..)| *action)
        .collect();
    let mut seen: Vec<Action> = Vec::new();
    let note = |world: &PadWorld, seen: &mut Vec<Action>| {
        let actions = world.actions();
        for action in &all {
            if actions.pressed(*action) && !seen.contains(action) {
                seen.push(*action);
            }
        }
    };
    if let Some(modifier) = chord.modifier {
        world.button(pad, modifier, true);
        note(&world, &mut seen);
        world.wait(16.0);
        note(&world, &mut seen);
    }
    world.button(pad, chord.button, true);
    note(&world, &mut seen);
    let hold = if long {
        LONG_HOLD_MS + 150.0
    } else if chord.held {
        HOLD_MS + 150.0
    } else {
        48.0
    };
    let mut gone = 0.0;
    while gone < hold {
        world.wait(16.0);
        note(&world, &mut seen);
        gone += 16.0;
    }
    world.button(pad, chord.button, false);
    note(&world, &mut seen);
    world.wait(16.0);
    note(&world, &mut seen);
    if let Some(modifier) = chord.modifier {
        world.button(pad, modifier, false);
        note(&world, &mut seen);
        world.wait(16.0);
        note(&world, &mut seen);
    }
    seen
}

/// The rebind matrix: every action the controller binds, moved to every
/// chord (`matrix_chords`) in place of what was there, fires from there,
/// and its old chord no longer fires it. Lists each case that does not.
pub(super) fn rebind_matrix() -> Result<String, String> {
    let mut wrong: Vec<String> = Vec::new();
    let mut cases = 0;
    for action in matrix_actions() {
        let old = PadMap::default().chords(action);
        for chord in matrix_chords() {
            // Second set takes no face button (its slots', `settings`).
            if action == Action::SecondSet && SET_FACES.contains(&chord.button) {
                continue;
            }
            let map = moved_to(action, chord);
            let Some(now) = map.chord(action) else {
                wrong.push(format!("{action:?} on {}: unbound", chord.name()));
                continue;
            };
            let long = LONG_HOLD.contains(&action);
            cases += 1;
            let fired = pressed_by(map.clone(), now, long);
            // The chord under the block makes the perfect block (`under_block_too`),
            // and Second set does nothing of its own on a face button, which
            // its own slots take (`settings::second_set_kept`).
            let own_fire = !(action == HELD_UNDER_BLOCK && map.under_block_too(action, now))
                && !(action == Action::SecondSet && SET_FACES.contains(&now.button));
            if own_fire && !fired.contains(&action) {
                wrong.push(format!("{action:?} on {}: did not fire", now.name()));
            }
            // What else fires there: the block, where the chord holds its
            // button, the attack under it with the perfect block, what comes
            // through the block past an action only for a moment (Leave a
            // conversation, `MOMENT_ONLY`), and nothing more.
            let blocks = now.modifier == Some(SHIFT) || now.button == SHIFT;
            let extra: Vec<&Action> = (fired.iter())
                .filter(|other| **other != action && !(blocks && **other == Action::Block))
                .filter(|other| !(!own_fire && **other == UNDER_BLOCK))
                .collect();
            if !extra.is_empty() && !MOMENT_ONLY.contains(&action) {
                wrong.push(format!(
                    "{action:?} on {}: also fires {extra:?}",
                    now.name()
                ));
            }
            for was in &old {
                // Pressing the old chord presses the new one too where they
                // share their buttons (a hold moved to the tap of its button)
                // or the new one is the old's modifier alone.
                let shares = (was.button == now.button && was.modifier == now.modifier)
                    || (now.modifier.is_none() && was.modifier == Some(now.button));
                if was.modifier == Some(SECOND_SET) || map.chords(action).contains(was) || shares {
                    continue;
                }
                let fired = pressed_by(map.clone(), *was, long);
                if fired.contains(&action) {
                    wrong.push(format!(
                        "{action:?} on {}: its old {} still fires it",
                        now.name(),
                        was.name()
                    ));
                }
            }
        }
    }
    if wrong.is_empty() {
        Ok(format!("{cases} moves"))
    } else {
        Err(format!("{} of {cases}: {}", wrong.len(), wrong.join("; ")))
    }
}

/// A settings file with a keyboard "With guns" binding (`key_gun.attack`,
/// left by an earlier build or made by hand) changes nothing: the keyboard
/// and mouse have no "With guns" layer, so the key map with a gun is the
/// key map, and no key mapping row has a gun binding to show.
pub(super) fn keys_no_gun_layer() -> Result<String, String> {
    let mut settings = crate::settings::Settings::defaults();
    settings.apply("key_gun.attack", "KeyQ");
    settings.apply("key_gun.jump", "Mouse4");
    let keys = settings.keys();
    let same = keys.gunned() == keys;
    let attack = keys
        .gun_binding(Action::Attack)
        .map(|binding| binding.name());
    let rows = settings.rows();
    let shown: Vec<&str> = (rows.iter())
        .filter(|row| row.gun.is_some() || row.gun_key.is_some())
        .map(|row| row.action.as_str())
        .collect();
    check(
        same && attack.is_none() && shown.is_empty(),
        format!("with a gun the same {same}; Attack's gun key {attack:?}; rows with one {shown:?}"),
    )
}

/// The player's texts on the controller (the rulebook's controls, the
/// README) say what the default bindings do: the power wheel's steps the
/// right way round (Previous power on the D-pad's up and LB, Next power on
/// its down and LT), LB stepping in the open wheel rather than blocking,
/// eight slots on a controller, and LB's chords keeping the block. They
/// said the old, four-slot, LB-steps-on controller.
pub(super) fn texts_match_defaults() -> Result<String, String> {
    let rules = include_str!("../../../../../data/rules/controls.toml");
    let readme = include_str!("../../../../../README.md");
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (rules, readme) = (flat(rules), flat(readme));
    let map = PadMap::default();
    let defaults = map.chord(Action::PreviousPower) == Some(alone(GamepadButton::DPadUp))
        && map.chord(Action::NextPower) == Some(alone(GamepadButton::DPadDown))
        && map.more(Action::PreviousPower) == [alone(SHIFT)]
        && map.more(Action::NextPower) == [alone(GamepadButton::LeftTrigger2)];
    let stale = [
        "Next power (the D-pad's up)",
        "LB blocks while the wheel is open",
        "the bar has four slots",
        "only the first four slots",
        "LB turns the ring on",
        "LB also steps on",
        "does not block until LB is let go",
    ];
    let found: Vec<&str> = (stale.iter())
        .filter(|words| rules.contains(**words) || readme.contains(**words))
        .copied()
        .collect();
    check(
        defaults && found.is_empty(),
        format!("defaults as the texts say {defaults}; stale words {found:?}"),
    )
}

/// The mouse's stray counts while the pad is in use start again at each
/// pad press: a free pointer knocked a little now and then over a long
/// while (4 counts, a press, 4 more) leaves the pad the device, where
/// before they summed past `POINTER_TAKES` and the mouse took it; 8
/// counts in a row still take it.
pub(super) fn stray_counts_start_again() -> Result<String, String> {
    use bevy::input::mouse::MouseMotion;
    let (mut world, pad) = PadWorld::sampling();
    // The input plugin sums the frame's motion (`AccumulatedMouseMotion`).
    let moved = |world: &mut PadWorld, by: f32| {
        world.0.world_mut().write_message(MouseMotion {
            delta: Vec2::new(by, 0.0),
        });
        world.wait(16.0);
    };
    let on_pad = |world: &PadWorld| matches!(world.actions().device, Device::Pad(_));
    world.button(pad, GamepadButton::South, true);
    world.button(pad, GamepadButton::South, false);
    let first = on_pad(&world);
    moved(&mut world, 4.0);
    world.button(pad, GamepadButton::South, true);
    world.button(pad, GamepadButton::South, false);
    moved(&mut world, 4.0);
    let knocked = on_pad(&world);
    moved(&mut world, 4.0);
    let pushed = on_pad(&world);
    check(
        first && knocked && !pushed,
        format!("pad first {first}; after 4, a press, 4: pad {knocked}; 4 more: pad {pushed}"),
    )
}

/// With the chord modifier moved to each other button (the settings
/// trading the two buttons' bindings, `settings::migrate_pad_modifier`),
/// every action keeps firing from each of its chords, and nothing fires
/// with it but the block where the chord holds the block's button and
/// what the matrix allows. Lists each case that does not.
pub(super) fn moved_modifier_fires() -> Result<String, String> {
    let mut wrong: Vec<String> = Vec::new();
    let mut cases = 0;
    for modifier in [
        GamepadButton::LeftTrigger2,
        GamepadButton::RightTrigger,
        GamepadButton::RightTrigger2,
        GamepadButton::West,
        GamepadButton::DPadUp,
        GamepadButton::Select,
    ] {
        let mut settings = crate::settings::Settings::defaults();
        settings.apply("pad.modifier", &button_name(modifier));
        let map = settings.pads();
        if map.modifier() != Some(modifier) {
            wrong.push(format!("{modifier:?}: modifier {:?}", map.modifier()));
            continue;
        }
        let block = map.chord(Action::Block);
        for action in matrix_actions() {
            for chord in map.chords(action) {
                if chord.modifier == Some(SECOND_SET) {
                    continue;
                }
                cases += 1;
                let long = LONG_HOLD.contains(&action);
                let fired = pressed_by(map.clone(), chord, long);
                let own_fire = !(action == HELD_UNDER_BLOCK && map.under_block_too(action, chord));
                if own_fire && !fired.contains(&action) {
                    wrong.push(format!(
                        "{modifier:?}: {action:?} on {} did not fire ({fired:?})",
                        chord.name()
                    ));
                }
                let blocks = block.is_some_and(|block| {
                    chord.modifier == Some(block.button) || chord.button == block.button
                });
                let extra: Vec<&Action> = (fired.iter())
                    .filter(|other| **other != action && !(blocks && **other == Action::Block))
                    .filter(|other| !(!own_fire && **other == UNDER_BLOCK))
                    // An answer shares its button (Leave a conversation on B).
                    .filter(|other| !MOMENT_ONLY.contains(other))
                    .collect();
                if !extra.is_empty() && !MOMENT_ONLY.contains(&action) {
                    wrong.push(format!(
                        "{modifier:?}: {action:?} on {} also fires {extra:?}",
                        chord.name()
                    ));
                }
            }
        }
    }
    if wrong.is_empty() {
        Ok(format!("{cases} chords"))
    } else {
        Err(format!("{} of {cases}: {}", wrong.len(), wrong.join("; ")))
    }
}

/// The follow line while spectating names a held chord as a hold: Follow
/// rebound to D-pad right held showed D-pad right's picture alone, as if
/// a press followed the next, while every other prompt and the Bindings
/// list say "(hold)". A press stays unmarked.
pub(super) fn follow_hold_named() -> Result<String, String> {
    use crate::play_view::follow_prompt;
    let keys = crate::settings::KeyMap::default();
    let held = PadMap::with([(Action::Follow, Chord::named("DPadRight:Hold"))]);
    let view = follow_prompt(
        true,
        b"Carth".to_vec(),
        (
            crate::pad::Device::Pad(PadKind::Xbox),
            Some(&held),
            Some(&keys),
        ),
        [0.0; 2],
    );
    let sides = view.map(|view| view.sides.map(|side| (side.buttons, side.held)));
    check(
        sides
            == Some([
                (vec!["DPadLeft".to_string()], false),
                (vec!["DPadRight".to_string()], true),
            ]),
        format!("sides {sides:?}"),
    )
}

/// A button that has a tap and a hold (View: Equipment, and Map held),
/// let go on the very frame its hold time is reached, did neither: the
/// tap wanted it not yet held long, the hold wanted it still down. In play
/// a press of about the hold time (190 ms held, the release read at 200)
/// opened nothing, one frame in twelve at 60 fps around the hold time. Now
/// it is a tap, as the menus take it. Shorter is a tap and longer a hold,
/// as before.
pub(super) fn release_at_hold_time() -> Result<String, String> {
    use bevy::input::gamepad::{RawGamepadButtonChangedEvent, RawGamepadEvent};
    let pressed_for = |ms: f32| {
        let (mut world, pad) = PadWorld::sampling();
        world.wait(16.0);
        world.button(pad, GamepadButton::Select, true);
        let mut seen = Vec::new();
        let mut gone = 0.0;
        while gone + 10.0 < ms {
            world.wait(10.0);
            gone += 10.0;
            let actions = world.actions();
            seen.extend(
                [Action::Equipment, Action::Map]
                    .into_iter()
                    .filter(|action| actions.pressed(*action)),
            );
        }
        // Let go in the frame the last of `ms` passes.
        world.0.world_mut().write_message(RawGamepadEvent::Button(
            RawGamepadButtonChangedEvent::new(pad, GamepadButton::Select, 0.0),
        ));
        world.wait(ms - gone);
        let actions = world.actions();
        seen.extend(
            [Action::Equipment, Action::Map]
                .into_iter()
                .filter(|action| actions.pressed(*action)),
        );
        seen
    };
    let short = pressed_for(150.0);
    let at = pressed_for(HOLD_MS);
    let long = pressed_for(HOLD_MS + 50.0);
    check(
        short == [Action::Equipment] && at == [Action::Equipment] && long == [Action::Map],
        format!("150 ms {short:?}; at the hold time {at:?}; 250 ms {long:?}"),
    )
}

/// A quick load with no quick save (a pad's long hold of LB with Start, or
/// the key) said so in the feedback log alone: the ring filled and went
/// and nothing showed. It is now told on screen too, where "Game saved"
/// and a refused quick save are (`progress::Told`).
pub(super) fn no_quick_save_on_screen() -> Result<String, String> {
    use crate::save_view::{NO_QUICK_SAVE, no_quick_save};
    let mut feedback = Vec::new();
    let mut told = crate::progress::Told::default();
    no_quick_save(&mut feedback, Some(&mut told));
    check(
        feedback == [NO_QUICK_SAVE] && told.notices == [NO_QUICK_SAVE],
        format!("log {feedback:?}; on screen {:?}", told.notices),
    )
}

/// Jump bound onto B asked Swap or Replace about Leave a conversation too,
/// and Swap moved Leave to A. Leave acts only in a conversation, so on a
/// controller it now shares a button with any play action: the rows say
/// so both ways, which the Swap or Replace question reads
/// (`Asking::others`). A join request's Accept and End keep their own
/// pairs, and Mouse and Keyboard is as before.
pub(super) fn leave_shares_any() -> Result<String, String> {
    let settings = crate::settings::Settings::defaults();
    let pad = settings.pad_rows();
    let keys = settings.rows();
    let row = |rows: &[ui::vm::KeyRow], action: &str| {
        rows.iter()
            .find(|row| row.action == action)
            .map_or_else(Vec::new, |row| row.shares.clone())
    };
    let has = |shares: &[String], name: &str| shares.iter().any(|shared| shared == name);
    let leave = row(&pad, "leave_talk");
    let jump = row(&pad, "jump");
    let attack = row(&pad, "attack");
    let accept = row(&pad, "accept_call");
    let key_jump = row(&keys, "jump");
    let ok = has(&leave, "jump")
        && has(&leave, "attack")
        && has(&jump, "leave_talk")
        && has(&attack, "leave_talk")
        && !has(&leave, "accept_call")
        && !has(&accept, "leave_talk")
        && !has(&key_jump, "leave_talk");
    check(
        ok,
        format!(
            "pad: Leave shares Jump {}, Attack {}, Accept {}; Jump shares Leave {}; \
             Accept shares Leave {}; keys: Jump shares Leave {}",
            has(&leave, "jump"),
            has(&leave, "attack"),
            has(&leave, "accept_call"),
            has(&jump, "leave_talk"),
            has(&accept, "leave_talk"),
            has(&key_jump, "leave_talk"),
        ),
    )
}

/// A layout 16 file with Jump set on the D-pad's up kept Next feat there
/// too, its old default written out as the file moved to layout 20: both
/// on one button. Where an old default lands on a chord the player set
/// for another action, the action the player did not set takes its new
/// default (Next feat: LB with RB). Both set by the player stay as set. Where
/// its new default is another action's already (Kick kept on LB with RB
/// from before layout 19), it goes unbound rather than share that button.
pub(super) fn layout_16_collision() -> Result<String, String> {
    use crate::settings::probes::loaded;
    let up = Chord::named("DPadUp");
    let (set_one, _) = loaded("q1a", &[("keys.layout", "16"), ("pad.jump", "DPadUp")]);
    let (set_both, _) = loaded(
        "q1b",
        &[
            ("keys.layout", "16"),
            ("pad.jump", "DPadUp"),
            ("pad.next_feat", "DPadUp"),
        ],
    );
    let (at_18, _) = loaded("q1c", &[("keys.layout", "18"), ("pad.jump", "DPadUp")]);
    let of = |settings: &crate::settings::Settings, action| settings.pads().chords(action);
    let jump = of(&set_one, Action::Jump);
    let feat = of(&set_one, Action::NextFeat);
    let kept = of(&set_both, Action::NextFeat);
    let fresh = PadMap::default().chords(Action::NextFeat);
    let kick = of(&set_one, Action::Kick);
    let kick_18 = of(&at_18, Action::Kick);
    let feat_18 = of(&at_18, Action::NextFeat);
    // Next feat takes its new default, or goes unbound where Kick kept
    // that chord: on no button another action holds.
    let moved = |feat: &[Chord], kick: &[Chord]| {
        !feat.iter().any(|chord| Some(*chord) == up)
            && (feat == fresh.as_slice() || (feat.is_empty() && kick.first() == fresh.first()))
    };
    check(
        up.is_some()
            && jump.first().copied() == up
            && moved(&feat, &kick)
            && kept.first().copied() == up
            && moved(&feat_18, &kick_18)
            && feat_18.is_empty(),
        format!(
            "layout 16, Jump set: Jump {jump:?}, Next feat {feat:?} (default {fresh:?}), Kick {kick:?}; both set: Next feat {kept:?}; layout 18: Next feat {feat_18:?}, Kick {kick_18:?}"
        ),
    )
}

/// A file whose `pad.modifier` was edited by hand (the A button) kept its
/// "LB+..." chords on the left bumper in play while the menus and the HUD
/// named them on A. The modifier goes back to LB as the file is read,
/// with a warning. One the menu moved (its chords traded with it) stays.
pub(super) fn stray_modifier_reset() -> Result<String, String> {
    use crate::settings::probes::loaded;
    let (hand, saved) = loaded("q3a", &[("keys.layout", "20"), ("pad.modifier", "South")]);
    let mut menu = crate::settings::Settings::defaults();
    menu.apply("pad.modifier", "DPadRight");
    let file: Vec<(String, String)> = (menu.values().iter())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let file: Vec<(&str, &str)> = file
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let (moved, _) = loaded("q3b", &file);
    check(
        hand.modifier_button() == GamepadButton::LeftTrigger
            && !saved.contains_key("pad.modifier")
            && moved.modifier_button() == GamepadButton::DPadRight,
        format!(
            "hand-edited: {:?}, file keeps {:?}; menu-moved: {:?}",
            hand.modifier_button(),
            saved.get("pad.modifier"),
            moved.modifier_button()
        ),
    )
}

/// Y in the open power wheel switched to the next party member as Switch
/// leader, and the wheel closed with the change. It is now the wheel's own
/// Next character (`WHEEL_ONLY`, Y by default): a press of Y in the open
/// wheel presses it (which `leader_view` leads with, and `wheel_view`
/// keeps the wheel open for) and not Switch leader, and steps nothing.
/// With the wheel shut Y is Switch leader as before.
pub(super) fn wheel_next_character() -> Result<String, String> {
    use GamepadButton::North;
    let read = |world: &PadWorld| {
        let actions = world.actions();
        (
            actions.pressed(Action::WheelNextCharacter),
            actions.pressed(Action::Leader),
            actions.wheel_step,
        )
    };
    let (mut world, pad) = PadWorld::sampling();
    world.button(pad, RB, true);
    world.wait(HOLD_MS);
    world.0.insert_resource(crate::hud_api::ActionWheelState {
        open: true,
        ..Default::default()
    });
    world.button(pad, North, true);
    let in_wheel = read(&world);
    world.wait(16.0);
    world.button(pad, North, false);
    let let_go = read(&world);
    world
        .0
        .insert_resource(crate::hud_api::ActionWheelState::default());
    world.button(pad, RB, false);
    world.wait(16.0);
    world.button(pad, North, true);
    let down = read(&world);
    world.button(pad, North, false);
    let shut = read(&world);
    let outside = (down.0 || shut.0, down.1 || shut.1);
    check(
        in_wheel == (true, false, 0) && !let_go.0 && !let_go.1 && outside == (false, true),
        format!(
            "(next character, switch leader, steps) in the wheel as Y goes down {in_wheel:?}, let go {let_go:?}; the wheel shut, (next character, switch leader) {outside:?}"
        ),
    )
}
