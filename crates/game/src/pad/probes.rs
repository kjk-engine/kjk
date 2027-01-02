//! The probes of `pad` (`kjk sim probes`, group "pad").

use super::*;
use sim::probe::check;

mod round_eight;
mod round_nine;
mod round_seven;
mod round_six;
mod second_set;

pub(super) fn checks() -> sim::probe::Checks {
    vec![
        ("the rebind matrix", round_eight::rebind_matrix()),
        (
            "the keys have no gun layer from a file",
            round_eight::keys_no_gun_layer(),
        ),
        (
            "the texts say what the controller does",
            round_eight::texts_match_defaults(),
        ),
        (
            "the mouse's stray counts start again at a pad press",
            round_eight::stray_counts_start_again(),
        ),
        (
            "a stick resting off its middle leaves the mouse the device",
            round_eight::resting_stick_leaves_mouse(),
        ),
        (
            "every chord fires with the chord modifier moved",
            round_eight::moved_modifier_fires(),
        ),
        (
            "the follow line names a hold",
            round_eight::follow_hold_named(),
        ),
        (
            "a button let go as its hold time comes is a tap",
            round_eight::release_at_hold_time(),
        ),
        (
            "a quick load with no quick save says so on screen",
            round_eight::no_quick_save_on_screen(),
        ),
        (
            "leave a conversation shares any play action",
            round_eight::leave_shares_any(),
        ),
        (
            "a test build's layout 16 file takes today's defaults",
            round_eight::layout_16_collision(),
        ),
        (
            "a hand-edited chord modifier goes back to LB",
            round_eight::stray_modifier_reset(),
        ),
        (
            "Switch leader in the open wheel",
            round_eight::leader_in_wheel(),
        ),
        (
            "Cancel in the open wheel, and nothing else",
            round_eight::cancel_in_wheel(),
        ),
        (
            "a gun chord of another modifier",
            round_six::gun_chord_other_modifier(),
        ),
        ("a second set slot prompt", round_six::second_set_prompt()),
        ("a gun binding steps the wheel", round_six::gun_wheel_step()),
        (
            "Block on a second button blocks under LB",
            round_six::block_second_button(),
        ),
        (
            "Second set on a second button",
            round_six::second_set_more(),
        ),
        (
            "Block on a second button after the wheel",
            round_six::block_back_after_wheel(),
        ),
        ("a gun slot's badge", round_six::gun_slot_badge()),
        ("a gun's wheel badges", round_six::gun_wheel_badges()),
        (
            "the chord modifier lights the main set only where it fires it",
            round_seven::modifier_lit_only_where_it_fires(),
        ),
        (
            "an unbound second-set slot fires nothing",
            round_seven::unbound_set_slot(),
        ),
        (
            "the D-pad's buttons by their whole names",
            round_seven::d_pad_full_names(),
        ),
        (
            "the chord modifier unbound leaves its slots shown",
            round_seven::modifier_unbound_slots_shown(),
        ),
        ("stick rest", stick_rest()),
        (
            "an action on two buttons is held by either",
            duplicate_held(),
        ),
        ("rumble clock", rumble_clock()),
        (
            "LB with RB: Kick on a tap, slots 5 to 8 held",
            second_set::second_set_chord(),
        ),
        ("the wheel steps on X and B", second_set::wheel_face_steps()),
        ("the wheel's step tick", second_set::wheel_step_tick()),
        (
            "the bar slots a controller reaches",
            second_set::bar_reached(),
        ),
        ("rumble menu hold", rumble_menu_hold()),
        (
            "rumble menu hold pulses at its end alone",
            rumble_menu_pulse(),
        ),
        (
            "rumble menu save pulses the pad that saved",
            rumble_menu_save(),
        ),
        ("rumble melee contact", rumble_melee_contact()),
        ("rumble strengths", rumble_strengths()),
        ("rumble saber throw", rumble_saber_throw()),
        ("rumble crowd", rumble_crowd()),
        ("rumble deflections never stack", rumble_deflections_stack()),
        ("rumble hits taken never stack", rumble_hits_stack()),
        ("rumble blocks", rumble_blocks()),
        ("rumble aimed deflections", rumble_aimed_deflections()),
        ("rumble shields", rumble_shields()),
        ("camera chords", camera_chords()),
        ("pad crouch toggle", pad_crouch_toggle()),
        ("pad crouch toggle rebound", pad_crouch_toggle_rebound()),
        ("crouch press while running", crouch_press_while_running()),
        ("dead zone none", dead_zone_none()),
        ("dead zone edges", dead_zone_edges()),
        ("look curves", look_curves()),
        ("full stick spin", full_stick_spin()),
        ("ADS look speed default", ads_default()),
        ("ADS follows the zoom", ads_follows_zoom()),
        ("aim the same in every camera", aim_same_in_every_camera()),
        ("stick turn while aiming", stick_turn_while_aiming()),
        ("triggers turn on screens", triggers_turn_on_screens()),
        ("parked axis", parked_axis()),
        ("stick step", stick_step()),
        ("stick full at any angle", stick_any_angle()),
        ("keys over stick", keys_over_stick()),
        ("stick directed", stick_directed()),
        ("stick strafes", stick_strafes()),
        ("chord names", chord_names()),
        ("chords apart", chords_apart()),
        ("gun takes as the game does", gun_takes_match()),
        ("pad names", pad_names()),
        ("pad kind detection", pad_kind_detection()),
        ("steam input answers", steam_input_answers()),
        ("steam input detection order", steam_input_order()),
        ("steam input in play", steam_input_in_play()),
        ("controller type setting", controller_type_setting()),
        ("controller type names only", controller_type_names_only()),
        ("target cycle", target_cycle()),
        ("item step", item_step()),
        ("item step, LB kept held", item_step_chorded()),
        ("item steps rebound", item_steps_rebound()),
        ("second set's release kicks not", second_set_kicks_not()),
        ("wheel steps on the D-pad", wheel_steps()),
        ("wheel steps rebound", wheel_steps_rebound()),
        ("wheel arc ends follow the bindings", wheel_end_badges()),
        (
            "interaction swaps in and out of the wheel rebound",
            wheel_interaction_rebound(),
        ),
        (
            "interaction swaps turn the target in the wheel",
            wheel_swaps_turn(),
        ),
        ("RB click and hold", rb_click_and_hold()),
        ("hold edges", hold_edges()),
        ("hold time setting", hold_time_setting()),
        ("menu hold time setting", menu_hold_time_setting()),
        ("hold-only chord", hold_only_chord()),
        (
            "long hold: Quick load on LB with Start",
            long_hold_quick_load(),
        ),
        ("long hold rumble", long_hold_rumble_probe()),
        ("long hold names", long_hold_names()),
        ("the power wheel ticks as it opens", wheel_opened_tick()),
        ("own ticks reach only the pad that pressed", own_ticks()),
        (
            "LT Block blocks, kata and perfect block",
            lt_block_commands(),
        ),
        ("RB taps at 240 frames a second all kick", rb_taps_kick()),
        (
            "taps beside a hold at 240 frames a second all act",
            taps_beside_holds_act(),
        ),
        ("X held on a lock is Security", security_hold()),
        ("Security ticks the pad as Use does", security_ticks()),
        (
            "D-pad left and right follow while spectating",
            spectator_follow(),
        ),
        ("the follow line while spectating", follow_line()),
        ("click and hold on an LB chord", lb_chord_click_and_hold()),
        ("clicks not delayed", clicks_not_delayed()),
        ("menu hold sent once", menu_hold_sent_once()),
        ("modifier only held", modifier_only_held()),
        ("the defaults before layout 16 act as then", wheel_first()),
        ("block on LB", block_on_lb()),
        ("lock-on keeps the block", lock_on_keeps_block()),
        ("power wheel through the block", wheel_through_block()),
        ("kick on LB + RB", kick_on_bumpers()),
        ("default layout", default_layout()),
        (
            "a mod's LB chord beats the block's let-through",
            mod_chord_beats_through(),
        ),
        (
            "a join request's answers on Ready's and Quick save's chords",
            moments_give_way(),
        ),
        ("a kick while blocking keeps the block", kick_keeps_block()),
        (
            "lock-on and interaction swaps through the block",
            through_block_list(),
        ),
        (
            "wheel through the block: release orders and mashing",
            wheel_through_orders(),
        ),
        (
            "every LB chord keeps the block, in every preset",
            every_chord_keeps_block(),
        ),
        ("feat attack chord", feat_chord()),
        ("remapped modifier", remapped_modifier()),
        ("stick after the wheel", stick_after_wheel()),
        ("saber style on the orbit chord", style_on_orbit_chord()),
        ("control tokens", control_tokens()),
        ("keys held through a screen", held_through_screen()),
        ("D-pad repeats in menus", dpad_repeats()),
        ("unmapped other button ignored", unmapped_other_ignored()),
        (
            "camera, triggers, and start from mapped pad",
            emulated_controller_camera_triggers_start(),
        ),
        (
            "classic mode gamepad routing",
            classic_mode_gamepad_routing(),
        ),
        (
            "classic mode shows what the pad does",
            classic_shows_what_acts(),
        ),
        (
            "Ready before the action bar's setup on LB with Select",
            ready_over_setup(),
        ),
        ("a modded mode's buttons act", modded_mode_acts()),
        (
            "a mod's action on several buttons, and with a gun",
            mod_action_buttons(),
        ),
        (
            "a mod's input with a modifier of its own",
            round_nine::mod_own_modifier(),
        ),
        (
            "a mod's input beside the second set and the wheel",
            round_nine::mod_beside_set_and_wheel(),
        ),
        (
            "an answer on LB with RT leaves the attack",
            round_nine::answers_leave_attack(),
        ),
        (
            "a join request answered on any of its buttons",
            round_nine::answers_any_button(),
        ),
        (
            "a mod's input on X or Security in Classic",
            round_nine::classic_security_or_mod(),
        ),
        (
            "Classic leaves a minigame its buttons",
            round_nine::classic_leaves_minigame(),
        ),
        ("the equipment's tokens", round_nine::page_tokens()),
        ("menu hold on two pads", round_nine::menu_hold_two_pads()),
    ]
}

/// The frames of a key pressed while a screen is up and still held as the
/// screen closes: each frame's name, whether a screen is up, whether the
/// key is down, and whether it went down this frame.
const THROUGH_SCREEN: [(&str, bool, bool, bool); 5] = [
    ("pressed on a screen", true, true, true),
    ("held on the screen", true, true, false),
    ("the screen closed, still held", false, true, false),
    ("let go", false, false, false),
    ("pressed again", false, true, true),
];

/// W (Forward) held through a screen comes through to play on the first
/// frame after the screen closes, so the character moves. Bar slot 1's key
/// held the same way does nothing until it is let go and pressed again
/// (`gate_keys`).
fn held_through_screen() -> Result<String, String> {
    let cases = [
        (Action::Forward, [false, false, true, false, true]),
        (BAR[0], [false, false, false, false, true]),
    ];
    let open = |screen| {
        let taken = if screen { Taken::Screens } else { Taken::Play };
        open_keys(taken, KeyMap::defaults())
    };
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(action, want)| {
            let key = bit(*action);
            let on = |on: bool| if on { key } else { 0 };
            let mut kept = 0;
            let seen = THROUGH_SCREEN.map(|(_, screen, down, went)| {
                gate_keys(open(screen), &mut kept, on(down), on(went)).0 == key
            });
            (seen != *want).then(|| format!("{action:?} held in play {seen:?}"))
        })
        .collect();
    check(
        wrong.is_empty(),
        format!(
            "{} keys over {} frames, wrong {wrong:?}",
            cases.len(),
            THROUGH_SCREEN.len()
        ),
    )
}

/// The games' text asks for the medical button with `PersonalMedicalAct`
/// and for the mines button with `PersonalMinesAct`. Each token names the
/// key of the bar slot that holds medpacs or mines. With no such slot, or no
/// bar known, it names the power wheel's key. The power button's token
/// always names the wheel's key, and the A button's names Use. The
/// minigames' shoot key names Attack, which shifts a swoop's gears.
fn control_tokens() -> Result<String, String> {
    let mut bar = Bar::default();
    bar.put(2, Content::Item(Shelf::Medpac));
    bar.put(4, Content::Mine);
    let empty = Bar::default();
    let cases = [
        ("PersonalMedicalAct", Some(bar), Some(Action::Bar3)),
        ("PersonalMinesAct", Some(bar), Some(Action::Bar5)),
        ("PersonalMedicalAct", Some(empty), Some(Action::Wheel)),
        ("PersonalMinesAct", None, Some(Action::Wheel)),
        ("PersonalPowerAct", Some(bar), Some(Action::Wheel)),
        ("abutton", None, Some(Action::Use)),
        ("MGshoot", None, Some(Action::Attack)),
        ("NoSuchToken", Some(bar), None),
    ];
    let wrong: Vec<_> = cases
        .iter()
        .filter_map(|(token, bar, wanted)| {
            let got = token_action(token, bar.as_ref());
            (got != *wanted).then(|| format!("{token}: {got:?}, wanted {wanted:?}"))
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} tokens, wrong {wrong:?}", cases.len()),
    )
}

/// What a frame of the wheel's steps reads: the steps taken, whether either
/// interaction swap was pressed, and whether Block is held.
fn wheel_read(world: &PadWorld) -> (i8, bool, bool) {
    let actions = world.actions();
    (
        actions.wheel_step,
        actions.pressed(Action::PreviousInteraction) || actions.pressed(Action::NextInteraction),
        actions.held(Action::Block),
    )
}

/// Presses `button` on `pad` for a frame, holds it `ms`, and lets it go:
/// each of the three frames as `wheel_read` reads it.
fn wheel_tap(
    world: &mut PadWorld,
    pad: Entity,
    button: GamepadButton,
    ms: f32,
) -> [(i8, bool, bool); 3] {
    world.button(pad, button, true);
    let down = wheel_read(world);
    world.wait(ms);
    let held = wheel_read(world);
    world.button(pad, button, false);
    [down, held, wheel_read(world)]
}

/// What a press of the D-pad does besides the wheel's steps (`wheel_read`):
/// whether Next feat and Switch weapons (the D-pad's up and down tapped
/// by default) are pressed.
fn dpad_others(world: &PadWorld) -> (bool, bool) {
    let actions = world.actions();
    (
        actions.pressed(Action::NextFeat),
        actions.pressed(Action::SwitchWeapons),
    )
}

/// Through bevy's own pad messages: with the power wheel's key (RB) held
/// and the wheel open, the D-pad's up steps it back and its down on
/// (Previous and Next power, `WHEEL_ONLY`), each once as it goes down, and
/// neither swaps the interaction, blocks, or is Next feat or Switch
/// weapons. Its left and right swap the interaction by the wheel's own
/// two (Previous and Next interaction in the wheel) and step nothing. LB
/// pressed while the wheel is open blocks and steps nothing, and the wheel's
/// key stays held. It is no layer there, so A pressed with it jumps
/// and does not use the first bar slot. X and B with it still step the wheel, and use
/// neither their bar slots nor what they do in play. The wheel's badges show X (`PAD_MORE`)
/// beside the back arrow and B beside the on arrow. With the
/// wheel shut, the D-pad's up tapped is Next feat and its down tapped
/// switches weapons, as they are let go, and its left and right swap; none
/// steps.
fn wheel_steps() -> Result<String, String> {
    use GamepadButton::{DPadDown, DPadLeft, DPadRight, DPadUp, East, South, West};
    let (mut world, pad) = PadWorld::sampling();
    world.button(pad, RB, true);
    world.wait(HOLD_MS);
    world.0.insert_resource(crate::hud_api::ActionWheelState {
        open: true,
        ..Default::default()
    });
    let on = wheel_tap(&mut world, pad, DPadUp, 16.0);
    let back = wheel_tap(&mut world, pad, DPadDown, 16.0);
    let swaps = [DPadLeft, DPadRight].map(|button| wheel_tap(&mut world, pad, button, 16.0));
    let mut fired = Vec::new();
    for button in [DPadUp, DPadDown] {
        world.button(pad, button, true);
        fired.push(dpad_others(&world));
        world.wait(16.0);
        fired.push(dpad_others(&world));
        world.button(pad, button, false);
        fired.push(dpad_others(&world));
    }
    world.button(pad, SHIFT, true);
    let lb = (wheel_read(&world), world.actions().held(Action::Wheel));
    world.button(pad, South, true);
    let actions = world.actions();
    let layered = (actions.held(Action::Jump), actions.held(BAR[0]));
    let badges = wheel_badges(Some(&actions), None);
    world.button(pad, South, false);
    // Nor do X and B: they step the wheel, and nothing else.
    let faces = [West, East].map(|button| {
        world.button(pad, button, true);
        let down = wheel_read(&world);
        let actions = world.actions();
        let others = (BAR.iter().copied())
            .chain([Action::Use, Action::Crouch])
            .any(|action| actions.held(action) || actions.pressed(action));
        world.button(pad, button, false);
        (down, others)
    });
    world.button(pad, SHIFT, false);
    world
        .0
        .insert_resource(crate::hud_api::ActionWheelState::default());
    world.button(pad, RB, false);
    world.wait(16.0);
    let shut = [DPadRight, DPadLeft].map(|button| wheel_tap(&mut world, pad, button, 16.0)[0]);
    let mut outside = Vec::new();
    for button in [DPadUp, DPadDown] {
        world.button(pad, button, true);
        let steps = wheel_read(&world).0;
        // A tap: it acts as it is let go, as the button has a hold too.
        world.button(pad, button, false);
        outside.push((steps, dpad_others(&world)));
        world.wait(16.0);
    }
    let texture = |button: &str| ui::icons::pad_texture(PadKind::Xbox.key(), button);
    let wanted = [texture("West"), texture("East")];
    let none = (0, false, false);
    let swapped = [(0, true, false), none, none];
    check(
        on == [(-1, false, false), none, none]
            && back == [(1, false, false), none, none]
            && swaps == [swapped; 2]
            && fired.iter().all(|(feat, style)| !feat && !style)
            && lb == ((0, false, true), true)
            && layered == (true, false)
            && faces == [((-1, false, true), false), ((1, false, true), false)]
            && badges.as_ref() == Some(&wanted)
            && shut == [(0, true, false); 2]
            && outside == [(0, (true, false)), (0, (false, true))],
        format!(
            "(steps, swapped, block) in the wheel for the D-pad's up {on:?}, its down {back:?}, its left and right {swaps:?}; (feat, switch) on up and down there {fired:?}; LB and the wheel's key held {lb:?}; (jump, bar slot 1) for A with LB held {layered:?}; ((steps, swapped, block), else) for X and B with LB held {faces:?}; badges {badges:?}; the wheel shut, right and left {shut:?}, (steps, (feat, switch)) up and down {outside:?}"
        ),
    )
}

/// The wheel's steps bound elsewhere (`WHEEL_ONLY`), each case a world of
/// its own, as `wheel_read` reads each frame:
/// - Next power on LB alone: in the open wheel a press of LB steps on once
///   and does not block while it is held; with the wheel shut LB blocks and
///   steps nothing. Held as the wheel shuts, LB blocks again at once.
/// - Next power on the D-pad's right held, beside the wheel's Next
///   interaction on it alone: a tap in the wheel swaps the interaction as
///   it is let go and steps nothing, and a hold steps on once, as it
///   reaches the hold time, and swaps nothing.
/// - Next power on LB with the D-pad's right: in the wheel the D-pad's
///   right alone swaps the interaction (the wheel's Next interaction) and
///   steps nothing, and with LB held
///   it steps on with the block held. With the wheel shut LB with the
///   D-pad's right still swaps through the block (Next power takes no
///   button from `THROUGH_BLOCK`), the block held.
/// - Previous power on LB with the D-pad's up beside Next power on it
///   alone: in the wheel, with LB held the chord steps back, and without it
///   the button alone steps on.
/// - The wheel's Next interaction on the D-pad's right held, or Next power
///   held beside its tap, pressed in the wheel and the wheel shut before
///   the press acts: nothing, neither as the hold time passes nor as it is
///   let go.
/// - The D-pad's right held from before the wheel opens swaps nothing.
///
/// Each without the steps on X and B (`without_more`).
fn wheel_steps_rebound() -> Result<String, String> {
    use GamepadButton::{DPadRight, DPadUp};
    let world = |bound: Vec<(Action, Option<Chord>)>, open: bool| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(without_more(PadMap::with(bound)));
        let wheel = if open {
            crate::hud_api::ActionWheelState {
                open: true,
                ..Default::default()
            }
        } else {
            crate::hud_api::ActionWheelState::default()
        };
        world.0.insert_resource(wheel);
        (world, pad)
    };
    let none = (0, false, false);
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    let mut want = |name: &str, got: Vec<(i8, bool, bool)>, wanted: &[(i8, bool, bool)]| {
        seen.push(format!("{name}: {got:?}"));
        if got != wanted {
            wrong.push(name.to_string());
        }
    };
    let on_lb = || vec![(Action::NextPower, Chord::named("LeftTrigger"))];
    let (mut lb, pad) = world(on_lb(), true);
    want(
        "Next power on LB, in the wheel",
        wheel_tap(&mut lb, pad, SHIFT, 100.0).to_vec(),
        &[(1, false, false), none, none],
    );
    let (mut lb, pad) = world(on_lb(), false);
    want(
        "Next power on LB, the wheel shut",
        wheel_tap(&mut lb, pad, SHIFT, 100.0).to_vec(),
        &[(0, false, true), (0, false, true), none],
    );
    // LB pressed in the wheel and still held as it shuts: the block comes
    // back at once, without LB let go and pressed again, and goes as LB is
    // let go.
    let (mut kept, pad) = world(on_lb(), true);
    kept.button(pad, SHIFT, true);
    let mut frames = vec![wheel_read(&kept)];
    kept.wait(50.0);
    frames.push(wheel_read(&kept));
    kept.0
        .insert_resource(crate::hud_api::ActionWheelState::default());
    kept.wait(16.0);
    frames.push(wheel_read(&kept));
    kept.button(pad, SHIFT, false);
    frames.push(wheel_read(&kept));
    want(
        "Next power on LB, LB held as the wheel shuts",
        frames,
        &[(1, false, false), none, (0, false, true), none],
    );
    let held = || vec![(Action::NextPower, Chord::named("DPadRight:Hold"))];
    let (mut tapped, pad) = world(held(), true);
    want(
        "Next power on the D-pad's right held, tapped",
        wheel_tap(&mut tapped, pad, DPadRight, 80.0).to_vec(),
        &[none, none, (0, true, false)],
    );
    let (mut long, pad) = world(held(), true);
    long.button(pad, DPadRight, true);
    let mut frames = vec![wheel_read(&long)];
    for _ in 0..4 {
        long.wait(HOLD_MS / 2.0 + 1.0);
        frames.push(wheel_read(&long));
    }
    long.button(pad, DPadRight, false);
    frames.push(wheel_read(&long));
    let total: i32 = frames.iter().map(|(steps, ..)| i32::from(*steps)).sum();
    want(
        "Next power on the D-pad's right held, held (one step in all)",
        vec![(total as i8, frames.iter().any(|frame| frame.1), false)],
        &[(1, false, false)],
    );
    // Follow and Next Form, on that chord by default, moved off it, so that
    // the next interaction comes through the block there.
    let chorded = || {
        vec![
            (Action::NextPower, Chord::named("LB+DPadRight")),
            (Action::Follow, None),
            (Action::Form, None),
        ]
    };
    let (mut alone, pad) = world(chorded(), true);
    want(
        "Next power on LB with the D-pad's right, the D-pad's right alone",
        vec![wheel_tap(&mut alone, pad, DPadRight, 16.0)[0]],
        &[(0, true, false)],
    );
    let (mut with, pad) = world(chorded(), true);
    with.button(pad, SHIFT, true);
    let mut frames = wheel_tap(&mut with, pad, DPadRight, 16.0).to_vec();
    frames.push(wheel_read(&with));
    want(
        "Next power on LB with the D-pad's right, with LB",
        frames,
        &[
            (1, false, true),
            (0, false, true),
            (0, false, true),
            (0, false, true),
        ],
    );
    let (mut through, pad) = world(chorded(), false);
    through.button(pad, SHIFT, true);
    want(
        "Next power on LB with the D-pad's right, the wheel shut",
        wheel_tap(&mut through, pad, DPadRight, 16.0).to_vec(),
        &[(0, true, true), (0, false, true), (0, false, true)],
    );
    let both = || {
        vec![
            (Action::PreviousPower, Chord::named("LB+DPadUp")),
            (Action::NextPower, Chord::named("DPadUp")),
        ]
    };
    let (mut two, pad) = world(both(), true);
    two.button(pad, SHIFT, true);
    let back = wheel_tap(&mut two, pad, DPadUp, 16.0)[0];
    two.button(pad, SHIFT, false);
    let on = wheel_tap(&mut two, pad, DPadUp, 16.0)[0];
    want(
        "Previous power on LB with the D-pad's up beside Next power on it alone",
        vec![back, on],
        &[(-1, false, true), (1, false, false)],
    );
    // Pressed in the wheel, and the wheel shut before the press acts: a
    // hold that reaches its time after, or a click let go after, does
    // nothing (the wheel's actions act only while it is open).
    let swap_held = || vec![(Action::WheelNextInteraction, Chord::named("DPadRight:Hold"))];
    for (name, bound, ms) in [
        (
            "the wheel's Next interaction held, the wheel shut",
            swap_held(),
            300.0,
        ),
        (
            "Next power held beside the wheel's Next interaction, tapped, the wheel shut",
            held(),
            80.0,
        ),
    ] {
        let (mut shut, pad) = world(bound, true);
        shut.button(pad, DPadRight, true);
        let mut frames = vec![wheel_read(&shut)];
        shut.0
            .insert_resource(crate::hud_api::ActionWheelState::default());
        for _ in 0..2 {
            shut.wait(ms / 2.0);
            frames.push(wheel_read(&shut));
        }
        shut.button(pad, DPadRight, false);
        frames.push(wheel_read(&shut));
        want(name, frames, &[none; 4]);
    }
    let (mut before, pad) = PadWorld::sampling();
    before.button(pad, DPadRight, true);
    before.0.insert_resource(crate::hud_api::ActionWheelState {
        open: true,
        ..Default::default()
    });
    before.wait(16.0);
    let mut frames = vec![wheel_read(&before)];
    before.button(pad, DPadRight, false);
    frames.push(wheel_read(&before));
    want(
        "the D-pad's right held from before the wheel opened",
        frames,
        &[none, none],
    );
    check(
        wrong.is_empty(),
        format!("(steps, swapped, block) {seen:?}; wrong {wrong:?}"),
    )
}

/// The D-pad's right and left pressed in the open power wheel (the wheel's
/// own Next and Previous interaction) turn the target's interactions
/// (`target_view::interaction_turn`) a step on and back, as they do with
/// the wheel shut, while the mouse wheel turns nothing there (it steps the
/// power wheel). Held off (the orbit, an item key, a lock) nothing turns.
fn wheel_swaps_turn() -> Result<String, String> {
    use crate::target_view::{InteractionGates, interaction_turn};
    use GamepadButton::{DPadLeft, DPadRight};
    let pressed = |button: GamepadButton| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(crate::hud_api::ActionWheelState {
            open: true,
            ..Default::default()
        });
        world.button(pad, button, true);
        cycled(&world.actions())
    };
    let open = InteractionGates {
        wheel_open: true,
        ..InteractionGates::default()
    };
    let shut = InteractionGates::default();
    let held = InteractionGates {
        held_off: true,
        wheel_open: true,
    };
    let got = [
        interaction_turn(0.0, pressed(DPadRight), open),
        interaction_turn(0.0, pressed(DPadLeft), open),
        interaction_turn(2.0, 0, open),
        interaction_turn(1.0, 0, shut),
        interaction_turn(0.0, 1, shut),
        interaction_turn(0.0, pressed(DPadRight), held),
    ];
    check(
        got == [-1.0, 1.0, 0.0, 1.0, -1.0, 0.0],
        format!(
            "turns: wheel open D-pad right, left, mouse wheel; shut mouse wheel, next; held off {got:?}"
        ),
    )
}

/// The interaction swaps in and out of the power wheel bound apart, each
/// case a world of its own, as `cycled` reads the frame a button goes down
/// (1 on, -1 back), with whether Block is then held:
/// - Swap to next interaction on Y (Switch leader and the wheel's unbound): in the open
///   wheel the D-pad's right still swaps on (the wheel's Next interaction)
///   and so does Y; with the wheel shut Y swaps on and the D-pad's
///   right nothing.
/// - The wheel's Next interaction on LB alone: in the open wheel LB swaps
///   on and does not block, and so does the D-pad's right; with the
///   wheel shut the D-pad's right swaps on and LB blocks.
/// - The wheel's Previous interaction on LB with the D-pad's left: in the
///   open wheel the chord swaps back with the block held.
///
/// Each without the steps on X and B (`without_more`).
fn wheel_interaction_rebound() -> Result<String, String> {
    use GamepadButton::{DPadLeft, DPadRight, North};
    let mut seen = Vec::new();
    let mut run =
        |name: &str, bound: Vec<(Action, Option<Chord>)>, open: bool, buttons: &[GamepadButton]| {
            let (mut world, pad) = PadWorld::sampling();
            world.0.insert_resource(without_more(PadMap::with(bound)));
            let wheel = if open {
                crate::hud_api::ActionWheelState {
                    open: true,
                    ..Default::default()
                }
            } else {
                crate::hud_api::ActionWheelState::default()
            };
            world.0.insert_resource(wheel);
            for button in buttons {
                world.button(pad, *button, true);
            }
            let actions = world.actions();
            let got = (cycled(&actions), actions.held(Action::Block));
            seen.push(format!("{name}: {got:?}"));
            got
        };
    let on_y = || {
        vec![
            (Action::NextInteraction, Chord::named("North")),
            (Action::WheelNextCharacter, None),
            (Action::Leader, None),
            (Action::Party, None),
        ]
    };
    let on_lb = || vec![(Action::WheelNextInteraction, Chord::named("LeftTrigger"))];
    let chorded = || {
        vec![(
            Action::WheelPreviousInteraction,
            Chord::named("LB+DPadLeft"),
        )]
    };
    let got = [
        run(
            "Next on Y, the wheel open, the D-pad's right",
            on_y(),
            true,
            &[DPadRight],
        ),
        run("Next on Y, the wheel open, Y", on_y(), true, &[North]),
        run("Next on Y, the wheel shut, Y", on_y(), false, &[North]),
        run(
            "Next on Y, the wheel shut, the D-pad's right",
            on_y(),
            false,
            &[DPadRight],
        ),
        run("the wheel's Next on LB, open, LB", on_lb(), true, &[SHIFT]),
        run(
            "the wheel's Next on LB, open, the D-pad's right",
            on_lb(),
            true,
            &[DPadRight],
        ),
        run(
            "the wheel's Next on LB, shut, the D-pad's right",
            on_lb(),
            false,
            &[DPadRight],
        ),
        run("the wheel's Next on LB, shut, LB", on_lb(), false, &[SHIFT]),
        run(
            "the wheel's Previous on LB+left, open",
            chorded(),
            true,
            &[SHIFT, DPadLeft],
        ),
    ];
    check(
        got == [
            (1, false),
            (1, false),
            (1, false),
            (0, false),
            (1, false),
            (1, false),
            (1, false),
            (0, true),
            (-1, true),
        ],
        format!("(swap, block) {seen:?}"),
    )
}

/// Each frame of `block_on_lb`: its name, the button pressed or let go, and
/// whether Block, Attack and the third bar slot (LB with X) are then held.
const BLOCK_FRAMES: [(&str, GamepadButton, bool, [bool; 3]); 9] = {
    use GamepadButton::{LeftTrigger as Lb, RightTrigger2 as Rt, West as X};
    [
        ("LB pressed", Lb, true, [true, false, false]),
        (
            "the right trigger pressed with LB",
            Rt,
            true,
            [true, true, false],
        ),
        ("the right trigger let go", Rt, false, [true, false, false]),
        ("X pressed with LB", X, true, [true, false, true]),
        ("X let go, LB still held", X, false, [true, false, false]),
        ("LB let go", Lb, false, [false, false, false]),
        ("LB pressed again", Lb, true, [true, false, false]),
        ("the right trigger pressed", Rt, true, [true, true, false]),
        (
            "LB let go with the trigger held",
            Lb,
            false,
            [false, true, false],
        ),
    ]
};

/// Through bevy's own pad messages and play's reading of them (`sample`):
/// LB held alone blocks, and the right trigger pressed with it attacks while
/// the block stays held. LB with X (the third bar slot) uses the slot with
/// the block still held, and the block stays held after X is let go, as
/// through every LB chord (`BLOCK_FRAMES`).
fn block_on_lb() -> Result<String, String> {
    let (mut world, pad) = PadWorld::sampling();
    let watched = [Action::Block, Action::Attack, BAR[2]];
    let wrong: Vec<String> = BLOCK_FRAMES
        .iter()
        .filter_map(|(name, button, down, wanted)| {
            world.button(pad, *button, *down);
            let actions = world.actions();
            let seen = watched.map(|action| actions.held(action));
            (seen != *wanted).then(|| format!("{name}: (block, attack, slot 3) {seen:?}"))
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} frames, wrong {wrong:?}", BLOCK_FRAMES.len()),
    )
}

/// Through bevy's own pad messages and play's reading of them (`sample`):
/// LB held with the right trigger blocks, attacks and asks for a blaster's
/// feat attack at once (`Actions::feat_under_block`). It does not hold the
/// saber throw, kata and ranged feat action itself, so a blade throws
/// nothing there. The sim then picks by the weapon in hand. LB held with A
/// uses the first bar slot, the block kept, and asks for no feat attack.
fn feat_chord() -> Result<String, String> {
    use GamepadButton::{RightTrigger2 as Rt, South as A};
    let watched = [Action::Attack, Action::Block, Action::DuelAltAttack, BAR[0]];
    let held_with = |button| {
        let (mut world, pad) = PadWorld::sampling();
        world.button(pad, SHIFT, true);
        world.button(pad, button, true);
        let actions = world.actions();
        let [attack, block, throw, slot] = watched.map(|action| actions.held(action));
        [attack, block, throw, actions.feat_under_block, slot]
    };
    let (trigger, a) = (held_with(Rt), held_with(A));
    check(
        trigger == [true, true, false, true, false] && a == [false, true, false, false, true],
        format!(
            "(attack, block, throw, feat attack, bar slot 1) held for LB with the right trigger {trigger:?}, for LB with A {a:?}"
        ),
    )
}

/// Through bevy's own pad messages and play's reading of them (`sample`): LB
/// with the D-pad's left shared by the saber style and the camera's orbit
/// (`TAP_ON_ORBIT`), as a player may bind them (the defaults of key layout
/// 19 put the saber style on the D-pad's down alone). While the chord is down,
/// the saber style is held, so that a blade's style cycles in the sim
/// (`sim_host::player_command`). When the chord is let go and the right
/// stick did not turn the camera meanwhile, the saber style is pressed on
/// that frame, so that the pistol grip key switches the grip (`grip_view`).
/// When the stick turned the camera while the chord was down, letting go
/// presses nothing. On a hold of that chord it is pressed once too, as the
/// button is let go, and a tap there presses nothing.
fn style_on_orbit_chord() -> Result<String, String> {
    use GamepadButton::DPadLeft;
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(PadMap::with([
        (Action::SaberStyle, Chord::named("LB+DPadLeft")),
        (Action::Orbit, Chord::named("LB+DPadLeft")),
        (Action::Security, None),
    ]));
    world.button(pad, SHIFT, true);
    world.button(pad, DPadLeft, true);
    let down = world.actions();
    world.button(pad, DPadLeft, false);
    let tapped = world.actions();
    world.button(pad, DPadLeft, true);
    // A stick's first change is small, so that it does not read as parked.
    world.across(pad, 0.1);
    world.across(pad, 0.9);
    world.0.update();
    world.across(pad, 0.0);
    world.0.update();
    world.button(pad, DPadLeft, false);
    let turned = world.actions();
    world.button(pad, SHIFT, false);
    let on_hold = |ms: f32| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(PadMap::with([
            (Action::SaberStyle, Chord::named("LB+DPadLeft:Hold")),
            (Action::Orbit, Chord::named("LB+DPadLeft:Hold")),
        ]));
        world.button(pad, SHIFT, true);
        world.button(pad, DPadLeft, true);
        let mut before = 0;
        for _ in 0..8 {
            world.wait(ms / 8.0);
            before += usize::from(world.actions().pressed(Action::SaberStyle));
        }
        world.button(pad, DPadLeft, false);
        (before, world.actions().pressed(Action::SaberStyle))
    };
    let holds = [60.0, HOLD_MS + 200.0].map(on_hold);
    let seen = [
        down.held(Action::SaberStyle),
        down.pressed(Action::SaberStyle),
        tapped.pressed(Action::SaberStyle),
        turned.pressed(Action::SaberStyle),
    ];
    check(
        seen == [true, false, true, false] && holds == [(0, false), (0, true)],
        format!(
            "a hold's chord tapped and held (pressed before, as it is let go) {holds:?}; held and pressed with LB and the D-pad's left down, pressed as the D-pad is let go, \
             pressed as it is let go after turning the camera: {seen:?}"
        ),
    )
}

/// Through bevy's own pad messages: the right stick pushed to the side
/// while the power wheel is open moves the wheel's pointer. When the wheel
/// closes with the stick still pushed, the stick turns nothing. The stick
/// turns the camera again once it has been back in its middle.
fn stick_after_wheel() -> Result<String, String> {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(crate::hud_api::ActionWheelState {
        open: true,
        ..Default::default()
    });
    let look = |world: &mut PadWorld, x: f32| {
        world.across(pad, x);
        // Play reads the stick on the frame after it moved.
        world.0.update();
        world.actions().aim.x
    };
    // A stick's first change is small, so that it does not read as parked.
    look(&mut world, 0.1);
    let open = look(&mut world, 0.9);
    world
        .0
        .insert_resource(crate::hud_api::ActionWheelState::default());
    let closed = [0.9, 0.5].map(|x| look(&mut world, x));
    let rested = look(&mut world, 0.0);
    let again = look(&mut world, 0.9);
    check(
        open > 0.5 && closed == [0.0, 0.0] && rested == 0.0 && again > 0.5,
        format!(
            "stick across with the wheel open {open}, after it closed {closed:?}, in the middle {rested}, across again {again}"
        ),
    )
}

/// Through bevy's own pad messages and play's reading of them (`sample`):
/// while bar slot 1's chord (LB with A) holds medpacs with kinds to choose
/// among, the D-pad's right steps on and its left steps back. Slot 1 stays
/// held after LB is let go. Neither step moves the target's action, though
/// the D-pad's left and right alone move it otherwise.
fn item_step() -> Result<String, String> {
    use GamepadButton::{DPadLeft, DPadRight, South};
    let (mut world, pad) = PadWorld::sampling();
    let slot = crate::settings::BAR[0];
    world.0.insert_resource(crate::hud_api::ActionPickState {
        holding: true,
        choosing: Some(slot),
    });
    world.button(pad, SHIFT, true);
    world.button(pad, South, true);
    world.button(pad, SHIFT, false);
    let mut step = |button| {
        world.button(pad, button, true);
        let actions = world.actions();
        world.button(pad, button, false);
        (actions.pick_step, actions.held(slot), cycled(&actions))
    };
    let seen = [step(DPadRight), step(DPadLeft)];
    check(
        seen == [(1, true, 0), (-1, true, 0)],
        format!("(step, slot 1 held, target cycle) on the right and the left: {seen:?}"),
    )
}

/// `item_step` with LB kept held: the D-pad's left and right step the item
/// and are not the Forms (LB with them), nor the target's action.
fn item_step_chorded() -> Result<String, String> {
    use GamepadButton::{DPadLeft, DPadRight, South};
    let (mut world, pad) = PadWorld::sampling();
    let slot = crate::settings::BAR[0];
    world.0.insert_resource(crate::hud_api::ActionPickState {
        holding: true,
        choosing: Some(slot),
    });
    world.button(pad, SHIFT, true);
    world.button(pad, South, true);
    let mut step = |button| {
        world.button(pad, button, true);
        let first = world.actions();
        world.wait(80.0);
        world.button(pad, button, false);
        let after = world.actions();
        let form = |actions: &Actions| {
            actions.pressed(Action::Form) || actions.pressed(Action::PreviousForm)
        };
        (
            first.pick_step,
            first.held(slot),
            cycled(&first) + cycled(&after),
            form(&first) || form(&after),
        )
    };
    let seen = [step(DPadRight), step(DPadLeft)];
    check(
        seen == [(1, true, 0, false), (-1, true, 0, false)],
        format!("(step, slot 1 held, target cycle, a Form) on the right and the left: {seen:?}"),
    )
}

/// The item steps are bindings (`PICKING`): moved onto the D-pad's up and
/// down, while slot 1's chord holds kinds to choose among the up steps on
/// and the down back, and neither does its own action there (Next feat,
/// Switch weapons); the D-pad's right steps nothing now, nor swaps the
/// interaction, the slot's chord layer being held. With no item to choose,
/// the D-pad's up is Next feat again.
fn item_steps_rebound() -> Result<String, String> {
    use GamepadButton::{DPadDown, DPadRight, DPadUp, South};
    let map = || {
        PadMap::with([
            (Action::NextItem, Chord::named("DPadUp")),
            (Action::PreviousItem, Chord::named("DPadDown")),
        ])
    };
    let run = |choosing: bool, button| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(map());
        let slot = crate::settings::BAR[0];
        world.0.insert_resource(crate::hud_api::ActionPickState {
            holding: choosing,
            choosing: choosing.then_some(slot),
        });
        if choosing {
            world.button(pad, SHIFT, true);
            world.button(pad, South, true);
            world.button(pad, SHIFT, false);
        }
        let mut step = 0;
        let mut acted = Vec::new();
        world.button(pad, button, true);
        step += world.actions().pick_step;
        world.wait(80.0);
        world.button(pad, button, false);
        for _ in 0..3 {
            let actions = world.actions();
            step += actions.pick_step;
            for action in [
                Action::NextFeat,
                Action::SwitchWeapons,
                Action::NextInteraction,
            ] {
                if actions.pressed(action) && !acted.contains(&action) {
                    acted.push(action);
                }
            }
            world.wait(16.0);
        }
        (step, acted)
    };
    let seen = [
        run(true, DPadUp),
        run(true, DPadDown),
        run(true, DPadRight),
        run(false, DPadUp),
    ];
    let wanted = [
        (1, vec![]),
        (-1, vec![]),
        (0, vec![]),
        (0, vec![Action::NextFeat]),
    ];
    check(
        seen == wanted,
        format!("(step, acted) up, down, right while choosing, up not: {seen:?}"),
    )
}

/// LB with RB held is the action bar's second set, and a slot of it used:
/// RB let go then kicks not, though a tap of RB kicks through the block
/// (`THROUGH_BLOCK`). A short tap of LB with RB still kicks.
fn second_set_kicks_not() -> Result<String, String> {
    use GamepadButton::South;
    let (mut world, pad) = PadWorld::sampling();
    let mut kicked = false;
    let mut slot = false;
    world.button(pad, SHIFT, true);
    world.button(pad, RB, true);
    world.wait(HOLD_MS + 50.0);
    world.button(pad, South, true);
    for _ in 0..3 {
        let actions = world.actions();
        slot |= actions.pressed(crate::settings::BAR[4]) || actions.held(crate::settings::BAR[4]);
        kicked |= actions.pressed(Action::Kick);
        world.wait(16.0);
    }
    world.button(pad, South, false);
    world.button(pad, RB, false);
    for _ in 0..4 {
        kicked |= world.actions().pressed(Action::Kick);
        world.wait(16.0);
    }
    world.button(pad, SHIFT, false);
    let tap = pressed_in(PadMap::default(), true, RB, 80.0);
    let tapped = tap.iter().any(|frame| frame.contains(&"kick"));
    check(
        slot && !kicked && tapped,
        format!("slot 5 used {slot}, kicked after {kicked}; a tap kicks {tapped}"),
    )
}

fn stick_turn_while_aiming() -> Result<String, String> {
    let turn = Vec2::new(-8.0, 4.0);
    let zoom = crate::camera_tune::AIM_FOV;
    let hip = aimed_turn(turn, 0.0, ADS, zoom);
    let half = aimed_turn(turn, 0.5, ADS, zoom);
    let full = aimed_turn(turn, 1.0, ADS, zoom);
    check(
        hip == turn && half == (hip + full) / 2.0 && full == turn * crate::camera_tune::AIM_FOV,
        format!("hip {hip}, raising {half}, fully aimed {full}"),
    )
}

/// The dead middle is still, the edge is full, the push between is scaled.
fn stick_rest() -> Result<String, String> {
    let still = rest(Vec2::new(0.1, 0.05), 0.15);
    let edge = rest(Vec2::new(0.0, 0.97), 0.15).y;
    let half = rest(Vec2::new(0.55, 0.0), 0.15).x;
    check(
        still == Vec2::ZERO && (edge - 1.0).abs() < 1e-6 && (half - 0.5).abs() < 1e-6,
        format!("middle {still}, edge {edge}, half-way {half}"),
    )
}

/// A pad's world as play has it: bevy's input and `SticksPlugin`, fed the
/// messages a controller sends.
pub(crate) struct PadWorld(App);

impl PadWorld {
    fn new() -> PadWorld {
        let mut app = App::new();
        app.add_plugins((bevy::input::InputPlugin, SticksPlugin));
        PadWorld(app)
    }

    fn plug(&mut self, pad: Entity, plugged: bool) {
        self.plug_as(pad, plugged, None, None);
    }

    /// `plug`, the pad saying it is `vendor`'s `product`.
    fn plug_as(
        &mut self,
        pad: Entity,
        plugged: bool,
        vendor_id: Option<u16>,
        product_id: Option<u16>,
    ) {
        use bevy::input::gamepad::{GamepadConnection, GamepadConnectionEvent};
        let connection = if plugged {
            GamepadConnection::Connected {
                name: "probe".into(),
                vendor_id,
                product_id,
            }
        } else {
            GamepadConnection::Disconnected
        };
        self.0
            .world_mut()
            .write_message(GamepadConnectionEvent::new(pad, connection));
        self.0.update();
    }

    /// A pad's world that also reads play's `Actions` each frame (`sample`),
    /// with the default chords, and one pad plugged in.
    pub(crate) fn sampling() -> (PadWorld, Entity) {
        let mut world = PadWorld::new();
        world
            .0
            .insert_resource(crate::scene::Headless(false))
            .init_resource::<Actions>()
            .init_resource::<ModActions>()
            .init_resource::<PadPresses>()
            .init_resource::<Time>()
            .add_systems(PreUpdate, sample.after(Settled));
        let pad = world.0.world_mut().spawn_empty().id();
        world.plug(pad, true);
        (world, pad)
    }

    /// Lets `ms` of `Time` pass, and runs one frame.
    pub(crate) fn wait(&mut self, ms: f32) {
        self.0
            .world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f32(ms / 1000.0));
        self.0.update();
    }

    /// Play's actions as the last frame read them.
    pub(crate) fn actions(&self) -> Actions {
        *self.0.world().resource::<Actions>()
    }

    /// Presses or lets go `button` on `pad` for a frame.
    pub(crate) fn button(&mut self, pad: Entity, button: GamepadButton, down: bool) {
        use bevy::input::gamepad::{RawGamepadButtonChangedEvent, RawGamepadEvent};
        let value = if down { 1.0 } else { 0.0 };
        self.0.world_mut().write_message(RawGamepadEvent::Button(
            RawGamepadButtonChangedEvent::new(pad, button, value),
        ));
        self.0.update();
    }

    /// Pulls `button` of `pad` (a trigger) to `value`, from 0 to 1, for a
    /// frame.
    fn pull(&mut self, pad: Entity, button: GamepadButton, value: f32) {
        use bevy::input::gamepad::{RawGamepadButtonChangedEvent, RawGamepadEvent};
        self.0.world_mut().write_message(RawGamepadEvent::Button(
            RawGamepadButtonChangedEvent::new(pad, button, value),
        ));
        self.0.update();
    }

    /// The turn the screens were sent on the last frame.
    fn screen_turn(&self) -> f32 {
        self.0.world().resource::<ScreenKeys>().2
    }

    /// Moves `axis` of `pad` to `value` for a frame.
    fn axis(&mut self, pad: Entity, axis: GamepadAxis, value: f32) {
        use bevy::input::gamepad::{RawGamepadAxisChangedEvent, RawGamepadEvent};
        self.0
            .world_mut()
            .write_message(RawGamepadEvent::Axis(RawGamepadAxisChangedEvent::new(
                pad, axis, value,
            )));
        self.0.update();
    }

    /// Moves `pad`'s right stick across to `x` for a frame; the right stick
    /// play then takes.
    fn across(&mut self, pad: Entity, x: f32) -> f32 {
        self.axis(pad, GamepadAxis::RightStickX, x);
        self.0
            .world()
            .get::<Sticks>(pad)
            .map_or(f32::NAN, |sticks| sticks.right.x)
    }

    /// A pad's world whose screens read the pads each frame
    /// (`ui_input::gather`), as if a screen were open, with one pad plugged
    /// in. Each frame lasts `SCREEN_FRAME` seconds. The moves the screens
    /// are sent pile up in `ScreenKeys`.
    fn screens() -> (PadWorld, Entity) {
        fn read(
            mut typed: MessageReader<bevy::input::keyboard::KeyboardInput>,
            mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
            pads: Pads,
            mut held: Local<crate::ui_input::Held>,
            mut seen: ResMut<ScreenKeys>,
            pad_map: Option<Res<PadMap>>,
        ) {
            let input = crate::ui_input::gather(
                None,
                None,
                &mut typed,
                &mut wheel,
                Some((&pads, true)),
                pad_map.as_deref(),
                None,
                Vec2::ZERO,
                SCREEN_FRAME,
                &mut held,
                &mut None,
                crate::input_devices::Reading::ALL,
            );
            seen.0.extend(input.keys);
            seen.1.extend(input.raw);
            seen.2 = input.turn;
        }
        let mut world = PadWorld::new();
        world
            .0
            .init_resource::<ScreenKeys>()
            .add_systems(Update, read);
        let pad = world.0.world_mut().spawn_empty().id();
        world.plug(pad, true);
        (world, pad)
    }

    /// Runs `frames` more frames and returns the moves the screens were
    /// sent since this was last asked.
    fn screen_keys(&mut self, frames: usize) -> Vec<ui::input::Key> {
        for _ in 0..frames {
            self.0.update();
        }
        std::mem::take(&mut self.0.world_mut().resource_mut::<ScreenKeys>().0)
    }

    /// Runs `frames` more frames and returns the raw input names the screens
    /// were sent since this was last asked.
    fn screen_raw(&mut self, frames: usize) -> Vec<String> {
        for _ in 0..frames {
            self.0.update();
        }
        std::mem::take(&mut self.0.world_mut().resource_mut::<ScreenKeys>().1)
    }
}

/// The moves and raw input names the screens were sent, and the turn they
/// were last sent (`PadWorld::screens`).
#[derive(Resource, Default)]
struct ScreenKeys(Vec<ui::input::Key>, Vec<String>, f32);

/// How long each frame of `PadWorld::screens` lasts (seconds).
const SCREEN_FRAME: f32 = 1.0 / 60.0;

/// How many frames a direction is held in `dpad_repeats`: two seconds.
const HELD_FRAMES: usize = 120;

/// Through bevy's own pad messages and the screens' reading of them
/// (`ui_input::gather`): the D-pad's down held for two seconds moves the
/// focus down as often as the left stick held down for two seconds, and
/// more than once. Let go, neither moves it again.
fn dpad_repeats() -> Result<String, String> {
    use GamepadButton::DPadDown;
    use ui::input::Key;
    let (mut world, pad) = PadWorld::screens();
    let downs = |keys: Vec<Key>| keys.iter().filter(|key| **key == Key::Down).count();
    // Each press or push below is a frame of its own.
    world.button(pad, DPadDown, true);
    let dpad = downs(world.screen_keys(HELD_FRAMES - 1));
    world.button(pad, DPadDown, false);
    let after_dpad = downs(world.screen_keys(HELD_FRAMES));
    // A stick's first change small counts at once (`Settle`), and this
    // one is too small to move the focus.
    world.axis(pad, GamepadAxis::LeftStickY, -0.1);
    world.axis(pad, GamepadAxis::LeftStickY, -1.0);
    let stick = downs(world.screen_keys(HELD_FRAMES - 1));
    world.axis(pad, GamepadAxis::LeftStickY, 0.0);
    let after_stick = downs(world.screen_keys(HELD_FRAMES));
    check(
        dpad > 1 && dpad == stick && after_dpad == 0 && after_stick == 0,
        format!(
            "moves down over {HELD_FRAMES} frames: D-pad {dpad}, left stick {stick}; after letting go: {after_dpad} and {after_stick}"
        ),
    )
}

/// Through bevy's own pad messages: a throttle parked hard back from the
/// frame after it connects (bevy starts every axis at 0) turns nothing,
/// jittering; brought through the middle it counts; unplugged and plugged
/// in again parked it turns nothing again. A gamepad's stick, its first
/// change small, counts at once out to its edge.
fn parked_axis() -> Result<String, String> {
    let mut world = PadWorld::new();
    let throttle = world.0.world_mut().spawn_empty().id();
    let stick = world.0.world_mut().spawn_empty().id();
    world.plug(throttle, true);
    world.plug(stick, true);
    let parked = [-1.0, -0.98].map(|x| world.across(throttle, x));
    let used = [0.0, 0.6].map(|x| world.across(throttle, x));
    world.plug(throttle, false);
    world.plug(throttle, true);
    let replugged = world.across(throttle, 0.6);
    let moved = [0.1, 0.9].map(|x| world.across(stick, x));
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    check(
        parked == [0.0, 0.0]
            && near(used[0], 0.0)
            && near(used[1], 0.6)
            && replugged == 0.0
            && near(moved[0], 0.1)
            && near(moved[1], 0.9),
        format!(
            "throttle parked {parked:?}, through the middle {used:?}, replugged {replugged}; stick {moved:?}"
        ),
    )
}

/// A light push walks slowly, the walking legs below `WALK_AXIS`; the edge
/// runs.
fn stick_step() -> Result<String, String> {
    let pushed = |y: f32| {
        step(
            &Actions {
                stick: Vec2::new(0.0, y),
                ..Actions::default()
            },
            false,
            || false,
        )
    };
    let (light, half, full, back) = (pushed(0.01).0, pushed(0.5).0, pushed(1.0).0, pushed(-1.0));
    check(
        (light, half, full, back) == (26, 76, 127, (-127, 0)) && walks(light, 0) && !walks(full, 0),
        format!("light {light}, half {half}, full {full}, back {back:?}"),
    )
}

/// A stick pushed all the way asks for a full run at any angle. Its longer
/// axis is 127, and the two axes keep the stick's angle to within 1°. A
/// stick pushed half way asks for the same speed along a diagonal as
/// straight ahead.
fn stick_any_angle() -> Result<String, String> {
    let read = |degrees: f32, push: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        step(
            &Actions {
                stick: Vec2::new(sin * push, cos * push),
                ..Actions::default()
            },
            false,
            || false,
        )
    };
    let longest = |(forward, right): (i8, i8)| forward.unsigned_abs().max(right.unsigned_abs());
    let mut wrong = Vec::new();
    for degrees in (0..=90).step_by(5).map(|d| d as f32) {
        let axes = read(degrees, 1.0);
        let angle = f32::from(axes.1).atan2(f32::from(axes.0)).to_degrees();
        if longest(axes) != 127 || (angle - degrees).abs() > 1.0 {
            wrong.push(format!("{degrees}°: {axes:?}"));
        }
    }
    let (half_ahead, half_diagonal) = (read(0.0, 0.5), read(45.0, 0.5));
    check(
        wrong.is_empty() && longest(half_ahead) == longest(half_diagonal),
        format!(
            "a full push at 45° gives {:?}; wrong angles: {wrong:?}; a half push gives \
             {half_ahead:?} ahead and {half_diagonal:?} along a diagonal",
            read(45.0, 1.0)
        ),
    )
}

/// With a roll's, a flip's or an attack's button held the stick snaps to
/// the keys' eight ways: left with a little forward rolls left, forward
/// with a little side flips forward, a diagonal stays one; with none held
/// it moves as pushed. Each attack button snaps it with a blade or empty
/// hands in hand. With a blaster in hand neither does, so a character who
/// aims and fires moves as the stick is pushed.
fn stick_directed() -> Result<String, String> {
    let read = |x: f32, y: f32, held: Option<Action>, blaster: bool| {
        let mut actions = Actions {
            stick: Vec2::new(x, y),
            ..Actions::default()
        };
        if let Some(action) = held {
            actions.held |= bit(action);
        }
        step(&actions, false, || blaster)
    };
    let rolled = read(-0.95, 0.25, Some(Action::Crouch), false);
    let flipped = read(0.2, 0.95, Some(Action::Jump), false);
    let diagonal = read(0.7, 0.7, Some(Action::Attack), false);
    let free = read(-0.95, 0.25, None, false);
    // Each attack button read without a blaster and with one.
    let attacks = [Action::Attack, Action::AltAttack].map(|action| {
        let [blade, blaster] =
            [false, true].map(|blaster| read(-0.95, 0.25, Some(action), blaster));
        (action, blade, blaster)
    });
    let attacks_right =
        (attacks.iter()).all(|&(_, blade, blaster)| blade == rolled && blaster == free);
    let attacks_seen = (attacks.iter())
        .map(|(action, blade, blaster)| {
            format!("{action:?} without a blaster {blade:?}, with a blaster {blaster:?}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    check(
        rolled.0 == 0
            && rolled.1 < -100
            && flipped.1 == 0
            && flipped.0 > 100
            && diagonal.0 == diagonal.1
            && diagonal.0 > 100
            && free.0 > 0
            && free.1 < 0
            && attacks_right,
        format!(
            "rolled {rolled:?}, flipped {flipped:?}, diagonal {diagonal:?}, free {free:?}, {attacks_seen}"
        ),
    )
}

/// Sideways and a little down strafes at the push's speed; further down
/// backpedals on a diagonal, straight down walks back, a little up keeps
/// its forward.
fn stick_strafes() -> Result<String, String> {
    let read = |x: f32, y: f32| {
        step(
            &Actions {
                stick: Vec2::new(x, y),
                ..Actions::default()
            },
            false,
            || false,
        )
    };
    let strafe = read(0.95, -0.25);
    let diagonal = read(0.7, -0.7);
    let back = read(0.0, -1.0);
    let up = read(0.95, 0.25);
    check(
        strafe.0 == 0
            && strafe.1 > 100
            && diagonal.0 < 0
            && diagonal.1 > 0
            && back.0 < -100
            && up.0 > 0,
        format!("strafe {strafe:?}, diagonal {diagonal:?}, back {back:?}, up {up:?}"),
    )
}

/// A movement key held beats the stick, at the walk's 64 with walk held.
fn keys_over_stick() -> Result<String, String> {
    let mut actions = Actions {
        stick: Vec2::new(1.0, 0.0),
        ..Actions::default()
    };
    actions.held |= bit(Action::Forward);
    let axes = step(&actions, true, || false);
    check(axes == (64, 0), format!("{axes:?}"))
}

/// Each default chord reads back by its name. Each bumper alone, and RB
/// with LB, read as chords. LB with itself, a chord with RB as the layer
/// (which older files keep), and nonsense read as none.
fn chord_names() -> Result<String, String> {
    use GamepadButton::{LeftTrigger as Lb, LeftTrigger2 as Lt, South};
    let wrong: Vec<String> = PAD
        .iter()
        .map(|(_, chord)| *chord)
        .filter(|chord| Chord::named(&chord.name()) != Some(*chord))
        .map(Chord::name)
        .collect();
    let lt_south = Chord {
        modifier: Some(Lt),
        button: South,
        held: false,
    };
    let lt_lb = Chord {
        modifier: Some(Lt),
        button: Lb,
        held: false,
    };
    let read = [
        ("LeftTrigger", Some(alone(SHIFT))),
        ("RightTrigger", Some(alone(RB))),
        ("LB+RightTrigger", Some(shifted(RB))),
        ("LeftTrigger2+South", Some(lt_south)),
        ("LeftTrigger2+LeftTrigger", Some(lt_lb)),
        ("LB+LeftTrigger", None),
        ("LeftTrigger2+LeftTrigger2", None),
        ("RB+South", None),
        ("Nonsense", None),
    ];
    let misnamed: Vec<&str> = read
        .iter()
        .filter(|(name, wanted)| Chord::named(name) != *wanted)
        .map(|(name, _)| *name)
        .collect();
    check(
        wrong.is_empty() && misnamed.is_empty(),
        format!("defaults misread {wrong:?}, names read wrongly {misnamed:?}"),
    )
}

/// `map` without the power wheel's steps on X and B (`PAD_MORE`), as
/// maps were before them, for the cases that bind those buttons apart.
fn without_more(map: PadMap) -> PadMap {
    map.with_more(
        false,
        [
            (Action::NextPower, Vec::new()),
            (Action::PreviousPower, Vec::new()),
        ],
    )
}

/// The power wheel's step badges (`wheel_badges`, `wheel_badges_held`),
/// which the wheel draws beyond its arc's ends: Previous power's, then
/// Next power's, as the pad that plays draws them, following the bindings.
/// Of an action on several buttons the badge is its first off the D-pad,
/// the D-pad's only when it has no other.
/// - The defaults on an Xbox pad: X and B, clicked, not the D-pad's up
///   and down they have too; without X and B, the D-pad's.
/// - Without X and B: Next power on Y, on LB with the D-pad's up (both
///   buttons in one badge), and on LB alone; Previous power held on RT
///   ("Hold").
/// - Previous power unbound: its badge empty; both unbound: both empty.
/// - A PlayStation pad: its own glyphs. The keys: no badges.
fn wheel_end_badges() -> Result<String, String> {
    let on = |kind: PadKind| Actions {
        device: Device::Pad(kind),
        ..Actions::default()
    };
    let tex = |kind: PadKind, chord: &str| {
        if chord.is_empty() {
            String::new()
        } else {
            ui::icons::pad_texture(kind.key(), chord)
        }
    };
    // A case's name, bindings and pad, and the badges and holds wanted.
    type Case = (&'static str, PadMap, PadKind, [&'static str; 2], [bool; 2]);
    let cases: [Case; 9] = [
        (
            "defaults",
            PadMap::default(),
            PadKind::Xbox,
            ["West", "East"],
            [false; 2],
        ),
        (
            "defaults without X and B",
            without_more(PadMap::default()),
            PadKind::Xbox,
            ["DPadUp", "DPadDown"],
            [false; 2],
        ),
        (
            "Next power on Y",
            without_more(PadMap::with([(Action::NextPower, Chord::named("North"))])),
            PadKind::Xbox,
            ["DPadUp", "North"],
            [false; 2],
        ),
        (
            "Next power on LB + D-pad up",
            without_more(PadMap::with([(
                Action::NextPower,
                Chord::named("LB+DPadUp"),
            )])),
            PadKind::Xbox,
            ["DPadUp", "LB+DPadUp"],
            [false; 2],
        ),
        (
            "Next power on LB alone, Previous power held on RT",
            without_more(PadMap::with([
                (Action::NextPower, Chord::named("LeftTrigger")),
                (Action::PreviousPower, Chord::named("RightTrigger2:Hold")),
            ])),
            PadKind::Xbox,
            ["RightTrigger2", "LeftTrigger"],
            [true, false],
        ),
        (
            "Previous power unbound",
            without_more(PadMap::with([(Action::PreviousPower, None)])),
            PadKind::Xbox,
            ["", "DPadDown"],
            [false; 2],
        ),
        (
            "both unbound",
            without_more(PadMap::with([
                (Action::PreviousPower, None),
                (Action::NextPower, None),
            ])),
            PadKind::Xbox,
            ["", ""],
            [false; 2],
        ),
        (
            "PlayStation",
            PadMap::default(),
            PadKind::PlayStation,
            ["West", "East"],
            [false; 2],
        ),
        (
            "PlayStation, Next power on L1 + D-pad up",
            without_more(PadMap::with([(
                Action::NextPower,
                Chord::named("LB+DPadUp"),
            )])),
            PadKind::PlayStation,
            ["DPadUp", "LB+DPadUp"],
            [false; 2],
        ),
    ];
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (name, map, kind, chords, held) in cases {
        let badges = wheel_badges(Some(&on(kind)), Some(&map));
        let holds = wheel_badges_held(Some(&map));
        let wanted = Some(chords.map(|chord| tex(kind, chord)));
        seen.push(format!("{name}: {badges:?} {holds:?}"));
        if badges != wanted || holds != held {
            wrong.push(name.to_string());
        }
    }
    let keys = wheel_badges(Some(&Actions::default()), None);
    seen.push(format!("keys: {keys:?}"));
    if keys.is_some() {
        wrong.push("keys".into());
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// No two actions share a chord but where their keys do (or a screen takes
/// the chord's other meaning, or one is a join request's answer, `ANSWERS`, or
/// Ready, which win on their chords while they are asked for), and none is the target's
/// cycle. No LB chord
/// is on the attack's button, so the attack still works with LB held.
fn chords_apart() -> Result<String, String> {
    let shared = crate::settings::SHARES;
    let map = PadMap::default();
    let mut clashes = Vec::new();
    for (a, x) in &map.bindings {
        // Previous and Next power act only in the power wheel, where
        // nothing else on their buttons does (`WHEEL_ONLY`).
        let apart = |b: &Action| situation(*a) != situation(*b);
        for (b, y) in (map.bindings.iter()).filter(|(b, y)| a < *b && x == *y && !apart(b)) {
            let answer = |one: &Action, by: &Action| {
                ANSWERS.contains(one) != ANSWERS.contains(by) || [one, by].contains(&&Action::Ready)
            };
            if !shared
                .iter()
                .any(|pair| pair.contains(a) && pair.contains(b))
                && !answer(a, b)
            {
                clashes.push(format!("{a:?} and {b:?} on {}", y.name()));
            }
        }
    }
    if let Some(attack) = map.chord(UNDER_BLOCK).filter(|attack| {
        map.modifier()
            .is_some_and(|modifier| map.on_modifier(Asked::default(), modifier, attack.button))
    }) {
        clashes.push(format!("an LB chord on the attack's {}", attack.name()));
    }
    check(
        clashes.is_empty(),
        format!("{} chords; clashes {clashes:?}", map.bindings.len()),
    )
}

/// Each pad is told by its maker's and model's ids: the DualSense and
/// DualSense Edge are the PlayStation 5's, the DualShock 4 (both makes and
/// the wireless adapter) the PlayStation 4's, another Sony pad the
/// PlayStation 5's, Nintendo's the Pro Controller's, the Deck's own
/// controls and any Valve pad on a Deck the Deck's, the Steam Controller
/// (2026, each of its ids, and SDL's Steam Controller V2) its own. Steam
/// Input's virtual pad and the 2015 Steam Controller off a Deck, a pad
/// with no ids and an unknown maker are Xbox's.
fn pad_kind_detection() -> Result<String, String> {
    use PadKind::*;
    let cases: [(Option<u16>, Option<u16>, bool, PadKind); 24] = [
        (Some(0x054c), Some(0x0ce6), false, PlayStation),
        (Some(0x054c), Some(0x0df2), false, PlayStation),
        (Some(0x054c), Some(0x05c4), false, PlayStation4),
        (Some(0x054c), Some(0x09cc), false, PlayStation4),
        (Some(0x054c), Some(0x0ba0), false, PlayStation4),
        (Some(0x054c), Some(0x1234), false, PlayStation),
        (Some(0x054c), None, false, PlayStation),
        (Some(0x057e), Some(0x2009), false, Nintendo),
        (Some(0x28de), Some(0x1205), false, Deck),
        (Some(0x28de), Some(0x1205), true, Deck),
        (Some(0x28de), Some(0x11ff), true, Deck),
        (Some(0x28de), Some(0x11ff), false, Xbox),
        (Some(0x28de), Some(0x1302), false, SteamController),
        (Some(0x28de), Some(0x1303), false, SteamController),
        (Some(0x28de), Some(0x1304), false, SteamController),
        (Some(0x28de), Some(0x1305), true, SteamController),
        (Some(0x28de), Some(0x1201), false, SteamController),
        (Some(0x28de), Some(0x1202), false, SteamController),
        (Some(0x28de), Some(0x1102), false, Xbox),
        (Some(0x28de), Some(0x1142), false, Xbox),
        (None, None, false, Xbox),
        (None, Some(0x0ce6), false, Xbox),
        (Some(0x045e), Some(0x0b12), false, Xbox),
        (Some(0x1234), Some(0x5678), true, Xbox),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(vendor, product, deck, kind)| {
            PadKind::detected(*vendor, *product, *deck) != *kind
        })
        .map(|(vendor, product, deck, kind)| {
            format!("{vendor:?}/{product:?} deck {deck}: not {kind:?}")
        })
        .collect();
    check(wrong.is_empty(), format!("{} ids, {wrong:?}", cases.len()))
}

/// Steam Input's names for its controllers' kinds are drawn as ours (PS5,
/// PS4, both Xbox pads, the Switch Pro, the Deck, the Steam Controller), any
/// other as none. Steam answers for its virtual pad only when the
/// controllers it lists are all drawn as one kind: one controller, or many
/// of one kind. None when it lists none, an unknown kind, mixed kinds, or
/// gives no answer at all (no Steam, Steam not running).
fn steam_input_answers() -> Result<String, String> {
    use PadKind::*;
    let names: [(&str, Option<PadKind>); 16] = [
        ("PS5Controller", Some(PlayStation)),
        ("PS4Controller", Some(PlayStation4)),
        ("XBox360Controller", Some(Xbox)),
        ("XBoxOneController", Some(Xbox)),
        ("SwitchProController", Some(Nintendo)),
        ("SteamDeckController", Some(Deck)),
        ("SteamController", Some(SteamController)),
        ("Unknown", None),
        ("GenericGamepad", None),
        ("PS3Controller", None),
        ("SwitchJoyConPair", None),
        ("SwitchJoyConSingle", None),
        ("MobileTouch", None),
        ("AppleMFiController", None),
        ("AndroidController", None),
        ("", None),
    ];
    let mut wrong: Vec<String> = names
        .iter()
        .filter(|(name, kind)| PadKind::from_steam(name) != *kind)
        .map(|(name, kind)| format!("{name}: not {kind:?}"))
        .collect();
    let lists: [(SteamHeard, Option<PadKind>); 12] = [
        (Ok(vec!["PS5Controller"]), Some(PlayStation)),
        (Ok(vec!["PS4Controller"]), Some(PlayStation4)),
        (Ok(vec!["SteamController"]), Some(SteamController)),
        (
            Ok(vec!["PS5Controller", "PS5Controller"]),
            Some(PlayStation),
        ),
        (
            Ok(vec!["XBox360Controller", "XBoxOneController"]),
            Some(Xbox),
        ),
        (Ok(vec!["PS5Controller", "PS4Controller"]), None),
        (Ok(vec!["PS5Controller", "XBoxOneController"]), None),
        (Ok(vec!["SteamDeckController", "PS5Controller"]), None),
        (Ok(vec!["PS5Controller", "Unknown"]), None),
        (Ok(vec!["Unknown"]), None),
        (Ok(vec![]), None),
        (Err("Steam is not open"), None),
    ];
    for (heard, kind) in lists {
        let pads = SteamPads { heard };
        if pads.answer() != kind {
            wrong.push(format!("{}: not {kind:?}", pads.describe()));
        }
    }
    let unasked = SteamPads::default().answer();
    if unasked.is_some() {
        wrong.push(format!("unasked: {unasked:?}"));
    }
    check(
        wrong.is_empty(),
        format!("{} names, 12 lists, {wrong:?}", names.len()),
    )
}

/// The order Automatic decides in: for Steam's virtual pad (Valve 0x11ff)
/// Steam's answer where it gives one, else its ids (the Deck's on a Deck,
/// Xbox's off one); any other pad by its own ids, whatever Steam says, so a
/// pad Steam Input does not handle is never named after one it does.
fn steam_input_order() -> Result<String, String> {
    use PadKind::*;
    let virtual_pad = (Some(0x28de), Some(0x11ff));
    type Case = ((Option<u16>, Option<u16>), bool, Option<PadKind>, PadKind);
    let cases: [Case; 16] = [
        (virtual_pad, false, Some(PlayStation), PlayStation),
        (virtual_pad, false, Some(PlayStation4), PlayStation4),
        (virtual_pad, false, Some(Nintendo), Nintendo),
        (virtual_pad, false, Some(SteamController), SteamController),
        (virtual_pad, false, Some(Xbox), Xbox),
        (virtual_pad, true, Some(PlayStation), PlayStation),
        (virtual_pad, true, Some(Deck), Deck),
        (virtual_pad, false, None, Xbox),
        (virtual_pad, true, None, Deck),
        (
            (Some(0x054c), Some(0x05c4)),
            false,
            Some(PlayStation),
            PlayStation4,
        ),
        ((Some(0x054c), Some(0x0ce6)), false, Some(Xbox), PlayStation),
        ((Some(0x045e), Some(0x0b12)), false, Some(PlayStation), Xbox),
        ((None, None), false, Some(PlayStation), Xbox),
        ((Some(0x28de), Some(0x1205)), false, Some(PlayStation), Deck),
        (
            (Some(0x28de), Some(0x1302)),
            false,
            Some(PlayStation),
            SteamController,
        ),
        ((Some(0x28de), Some(0x1102)), false, Some(PlayStation), Xbox),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|((vendor, product), deck, steam, kind)| {
            PadKind::with_steam(*vendor, *product, *deck, *steam) != *kind
        })
        .map(|((vendor, product), deck, steam, kind)| {
            format!("{vendor:?}/{product:?} deck {deck} steam {steam:?}: not {kind:?}")
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} cases, {wrong:?}", cases.len()),
    )
}

/// Through play's reading of the pad (`sample`), with Steam's answers
/// faked (`SteamPads`): Steam's virtual pad played is the kind Steam says
/// when it lists one PlayStation 5 pad, and when it lists two; with a
/// PlayStation 5 and an Xbox pad listed (mixed), or no answer, it is as its
/// ids say (Xbox's, the Deck's on a Deck), as without Steam. A DualShock 4
/// played beside it is the PlayStation 4's whatever Steam says. A manual
/// controller type wins over all of it: `device` names the chosen kind
/// while `detected` keeps Steam's answer.
fn steam_input_in_play() -> Result<String, String> {
    use GamepadButton::South;
    let unanswered = if on_deck() {
        PadKind::Deck
    } else {
        PadKind::Xbox
    };
    let play = |heard: SteamHeard, ids: (Option<u16>, Option<u16>), chosen: Option<PadKind>| {
        let (mut world, _) = PadWorld::sampling();
        world.0.insert_resource(SteamPads { heard });
        world.0.insert_resource(PadFeel {
            kind: chosen,
            ..PadFeel::default()
        });
        let pad = world.0.world_mut().spawn_empty().id();
        world.plug_as(pad, true, ids.0, ids.1);
        world.button(pad, South, true);
        world.button(pad, South, false);
        let actions = world.actions();
        (actions.detected, actions.device)
    };
    use PadKind::*;
    let virtual_pad = (Some(0x28de), Some(0x11ff));
    let ds4 = (Some(0x054c), Some(0x05c4));
    let ps5 = || Ok(vec!["PS5Controller"]);
    type Case = (
        &'static str,
        SteamHeard,
        (Option<u16>, Option<u16>),
        Option<PadKind>,
        (PadKind, Device),
    );
    let cases: Vec<Case> = vec![
        (
            "one PS5",
            ps5(),
            virtual_pad,
            None,
            (PlayStation, Device::Pad(PlayStation)),
        ),
        (
            "two PS5",
            Ok(vec!["PS5Controller", "PS5Controller"]),
            virtual_pad,
            None,
            (PlayStation, Device::Pad(PlayStation)),
        ),
        (
            "Steam Controller",
            Ok(vec!["SteamController"]),
            virtual_pad,
            None,
            (SteamController, Device::Pad(SteamController)),
        ),
        (
            "mixed",
            Ok(vec!["PS5Controller", "XBoxOneController"]),
            virtual_pad,
            None,
            (unanswered, Device::Pad(unanswered)),
        ),
        (
            "unknown",
            Ok(vec!["Unknown"]),
            virtual_pad,
            None,
            (unanswered, Device::Pad(unanswered)),
        ),
        (
            "no Steam",
            Err("Steam is not open"),
            virtual_pad,
            None,
            (unanswered, Device::Pad(unanswered)),
        ),
        (
            "DS4 beside",
            ps5(),
            ds4,
            None,
            (PlayStation4, Device::Pad(PlayStation4)),
        ),
        (
            "manual Xbox",
            ps5(),
            virtual_pad,
            Some(Xbox),
            (PlayStation, Device::Pad(Xbox)),
        ),
        (
            "manual PS4",
            ps5(),
            virtual_pad,
            Some(PlayStation4),
            (PlayStation, Device::Pad(PlayStation4)),
        ),
        (
            "manual Nintendo, mixed",
            Ok(vec!["PS5Controller", "XBoxOneController"]),
            virtual_pad,
            Some(Nintendo),
            (unanswered, Device::Pad(Nintendo)),
        ),
    ];
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (name, heard, ids, chosen, want) in cases {
        let got = play(heard, ids, chosen);
        seen.push(format!("{name}: {:?}/{:?}", got.0, got.1));
        if got != want {
            wrong.push(format!("{name}: {got:?}, not {want:?}"));
        }
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// The controller type setting (`pad.kind`): each value chooses its kind,
/// and Automatic, a missing value or one that is no type's chooses none.
/// The kind chosen names a pad's buttons in play, whatever the pad says it
/// is, at once (`sample`'s last step); the kind detected is kept beside it.
fn controller_type_setting() -> Result<String, String> {
    let key = ui::screens::options::PAD_TYPE;
    let mut settings = crate::settings::Settings::defaults();
    let unset = settings.pad().kind;
    let mut chosen = Vec::new();
    for (value, ..) in ui::screens::options::PAD_TYPES {
        settings.apply(key, value);
        chosen.push(settings.pad().kind);
    }
    settings.apply(key, "nonsense");
    let nonsense = settings.pad().kind;
    use PadKind::*;
    let want = vec![
        None,
        Some(Xbox),
        Some(PlayStation),
        Some(PlayStation4),
        Some(Deck),
        Some(SteamController),
        Some(Nintendo),
    ];
    // Every kind's key and the setting's names meet (`PAD_TYPES`).
    let keys = ui::screens::options::PAD_TYPES
        .iter()
        .skip(1)
        .all(|(value, key, _)| {
            PadKind::chosen(value).is_some_and(|kind| kind.key() == *key)
                && ui::icons::Kind::named(key).is_some()
        });
    check(
        unset.is_none() && nonsense.is_none() && chosen == want && keys,
        format!("unset {unset:?}, {chosen:?}, nonsense {nonsense:?}, keys {keys}"),
    )
}

/// The controller type changes only names: the Nintendo pad's bottom face
/// button is named B and its right one A, but the bindings are by place,
/// so the bottom button (South) jumps on every type, and Jump's prompt is
/// that type's name for the bottom button.
fn controller_type_names_only() -> Result<String, String> {
    let map = PadMap::defaults();
    let jump = map.chord(Action::Jump);
    let names: Vec<String> = PadKind::ALL
        .into_iter()
        .map(|kind| jump.map_or_else(String::new, |chord| kind.chord(chord)))
        .collect();
    check(
        jump.is_some_and(|chord| chord.button == GamepadButton::South && chord.modifier.is_none())
            && names == ["A", "Cross", "Cross", "A", "A", "B"]
            && PadKind::PlayStation.name(GamepadButton::Select) == "Create"
            && PadKind::PlayStation4.name(GamepadButton::Select) == "Share"
            && PadKind::SteamController.name(GamepadButton::Select) == "View"
            && PadKind::Nintendo.name(GamepadButton::East) == "A",
        format!("{jump:?} {names:?}"),
    )
}

/// Each kind of pad names the shifted A and LT-shifted A by its own buttons.
fn pad_names() -> Result<String, String> {
    let chord = shifted(GamepadButton::South);
    let lt_chord = Chord {
        modifier: Some(GamepadButton::LeftTrigger2),
        button: GamepadButton::South,
        held: false,
    };
    let kinds = [
        PadKind::Xbox,
        PadKind::PlayStation,
        PadKind::Nintendo,
        PadKind::Deck,
    ];
    let names = kinds.map(|kind| kind.chord(chord));
    let lt_names = kinds.map(|kind| kind.chord(lt_chord));
    check(
        names == ["LB+A", "L1+Cross", "L+B", "L1+A"]
            && lt_names == ["LT+A", "L2+Cross", "ZL+B", "L2+A"],
        format!("{names:?} / {lt_names:?}"),
    )
}

/// Through bevy's own pad messages (`sample`, `wheel_badges`, `ui_input::gather`):
/// with LT as the modifier button and LB/LT swapped (`pad.modifier = LeftTrigger2`,
/// `Block = LT`, `Aim`/`AltAttack = LB`, `Solo = LT+LS`, `Bar1 = LT+A`,
/// `Bar3 = LT+X`, `DuelAltAttack = LT+RT`, `QuickSave = LT+Start`), LT alone
/// blocks, LT+X uses slot 3 with Block kept held, LT+RT
/// attacks and sets `feat_under_block` while keeping Block held, LT+A uses
/// slot 1 without jumping even if LT is released first, LT+LS triggers Solo
/// without Aim, LB+RT both makes the alternate attack (Aim is LT's with a
/// gun alone, so moves to LB with guns) and attacks, LT+DPadRight is Next
/// form (its chord on the modifier) and swaps no interaction,
/// wheel badges show X and B (Previous and Next power's other buttons,
/// not the D-pad), and LT+Start in play triggers QuickSave without
/// opening the menu.
fn remapped_modifier() -> Result<String, String> {
    use GamepadButton::{
        DPadRight, LeftTrigger as Lb, LeftTrigger2 as Lt, RightTrigger2 as Rt, South as A, Start,
        West as X,
    };
    let mut settings = crate::settings::Settings::defaults();
    // Making LT the modifier alone moves Block to LT and Aim and the
    // alternate attack to LB (`Settings::migrate_pad_modifier`), and Aim with
    // a gun.
    settings.apply("pad.modifier", "LeftTrigger2");
    let pad_map = settings.pads();

    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(pad_map.clone());

    // 1. LT alone -> Block; LT+RT -> Block + Attack + feat_under_block.
    world.button(pad, Lt, true);
    let lt_block = world.actions().held(Action::Block);
    world.button(pad, Rt, true);
    let lt_rt = world.actions();
    let feat = (
        lt_rt.held(Action::Block),
        lt_rt.held(Action::Attack),
        lt_rt.feat_under_block,
    );
    world.button(pad, Rt, false);

    // 2. LT+X -> Bar3, Block kept held.
    world.button(pad, X, true);
    let lt_x = world.actions();
    let chord_bar3 = (lt_x.held(BAR[2]), lt_x.held(Action::Block));
    world.button(pad, X, false);
    let after_x = world.actions().held(Action::Block);
    world.button(pad, Lt, false);

    // 3. LT+A, LT released before A -> Bar1 stays held, Jump never fires.
    world.button(pad, Lt, true);
    world.button(pad, A, true);
    let bar1_down = world.actions().pressed(BAR[0]);
    world.button(pad, Lt, false);
    let after_lt_up = world.actions();
    let bar1_kept = (after_lt_up.held(BAR[0]), after_lt_up.held(Action::Jump));
    world.button(pad, A, false);

    // 4. LT+LS -> Solo without Aim/AltAttack; LB+RT -> AltAttack + Attack, no
    // Aim without a gun.
    world.button(pad, Lt, true);
    world.button(pad, GamepadButton::LeftThumb, true);
    let lt_lb = world.actions();
    let solo = (
        lt_lb.held(Action::Solo),
        lt_lb.held(Action::Aim),
        lt_lb.held(Action::AltAttack),
    );
    world.button(pad, GamepadButton::LeftThumb, false);
    world.button(pad, Lt, false);
    world.button(pad, Lb, true);
    world.button(pad, Rt, true);
    let lb_rt = world.actions();
    let aim_attack = (
        lb_rt.held(Action::Aim),
        lb_rt.held(Action::AltAttack),
        lb_rt.held(Action::Attack),
    );
    world.button(pad, Rt, false);
    world.button(pad, Lb, false);

    // 5. LT+DPadRight is Next Form, the modifier's chord moving with it
    // (layout 21), and cycles nothing; wheel badges show X and B.
    world.button(pad, Lt, true);
    world.button(pad, DPadRight, true);
    let form = world.actions().pressed(Action::Form);
    let cycled = cycled(&world.actions());
    world.button(pad, DPadRight, false);
    world.button(pad, Lt, false);
    let badges = wheel_badges(Some(&world.actions()), Some(&pad_map));
    let wanted_badges = ["kjkpad_xbox_west".to_string(), "kjkpad_xbox_east".into()];

    // 6. ui_input::gather: LT+Start in play does not open menu; Start alone does.
    let mut screen_app = PadWorld::new();
    #[derive(Resource, Default)]
    struct RawKeys(Vec<ui::input::Key>, Vec<String>);
    fn read_play(
        mut typed: MessageReader<bevy::input::keyboard::KeyboardInput>,
        mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
        pads: Pads,
        pad_map: Res<PadMap>,
        mut held: Local<crate::ui_input::Held>,
        mut seen: ResMut<RawKeys>,
    ) {
        let input = crate::ui_input::gather(
            None,
            None,
            &mut typed,
            &mut wheel,
            Some((&pads, false)),
            Some(&pad_map),
            None,
            Vec2::ZERO,
            SCREEN_FRAME,
            &mut held,
            &mut None,
            crate::input_devices::Reading::ALL,
        );
        seen.0.extend(input.keys);
        seen.1.extend(input.raw);
    }
    screen_app
        .0
        .insert_resource(pad_map)
        .init_resource::<RawKeys>()
        .add_systems(Update, read_play);
    let spad = screen_app.0.world_mut().spawn_empty().id();
    screen_app.plug(spad, true);
    screen_app.button(spad, Lt, true);
    screen_app.button(spad, Start, true);
    let lt_start_keys = std::mem::take(&mut screen_app.0.world_mut().resource_mut::<RawKeys>().0);
    let lt_start_raw = std::mem::take(&mut screen_app.0.world_mut().resource_mut::<RawKeys>().1);
    screen_app.button(spad, Start, false);
    screen_app.button(spad, Lt, false);
    let lt_released_raw = std::mem::take(&mut screen_app.0.world_mut().resource_mut::<RawKeys>().1);
    screen_app.button(spad, Start, true);
    let start_alone_keys =
        std::mem::take(&mut screen_app.0.world_mut().resource_mut::<RawKeys>().0);

    check(
        lt_block
            && feat == (true, true, true)
            && chord_bar3 == (true, true)
            && after_x
            && bar1_down
            && bar1_kept == (true, false)
            && solo == (true, false, false)
            && aim_attack == (false, true, true)
            && cycled == 0
            && form
            && badges.as_ref() == Some(&wanted_badges)
            && !lt_start_keys.contains(&ui::input::Key::Back)
            && start_alone_keys.contains(&ui::input::Key::Back)
            && lt_start_raw.contains(&"Pad:Start".to_string())
            && lt_released_raw.contains(&"Released:Pad:LeftTrigger2".to_string()),
        format!(
            "lt_block={lt_block}, feat={feat:?}, chord_bar3={chord_bar3:?}, after_x={after_x}, \
             bar1=({bar1_down}, {bar1_kept:?}), solo={solo:?}, aim_attack={aim_attack:?}, \
             cycled={cycled}, form={form}, badges={badges:?}, lt_start_keys={lt_start_keys:?}, \
             start_alone_keys={start_alone_keys:?}, lt_released_raw={lt_released_raw:?}"
        ),
    )
}

/// Through bevy's own pad messages and play's reading of them (`sample`): the
/// D-pad's right alone moves the target's chosen action on, and its left
/// alone moves it back, the same on every object. With LB held the D-pad's
/// right moves it not: LB with it is Next Form (layout 21), which takes
/// the button from what comes through the block (`THROUGH_BLOCK`), and it
/// picks the Form instead. Once that pad has played, the target block's hint
/// names those two buttons as its own. While the keys play there is no
/// hint.
fn target_cycle() -> Result<String, String> {
    use GamepadButton::{DPadLeft, DPadRight};
    let (mut world, pad) = PadWorld::sampling();
    let keys_hint = cycle_badges(world.0.world().get_resource::<Actions>(), None);
    let mut form = false;
    let mut cycle = |world: &mut PadWorld, shift: bool, button: GamepadButton| {
        if shift {
            world.button(pad, SHIFT, true);
        }
        world.button(pad, button, true);
        let actions = world.actions();
        form |= shift && actions.pressed(Action::Form);
        let moved = cycled(&actions);
        world.button(pad, button, false);
        if shift {
            world.button(pad, SHIFT, false);
        }
        moved
    };
    let moved = [
        cycle(&mut world, false, DPadRight),
        cycle(&mut world, false, DPadLeft),
        cycle(&mut world, true, DPadRight),
    ];
    let pad_hint = cycle_badges(world.0.world().get_resource::<Actions>(), None);
    let wanted = ["kjkpad_xbox_dpadleft", "kjkpad_xbox_dpadright"].map(String::from);
    check(
        moved == [1, -1, 0] && form && keys_hint.is_none() && pad_hint.as_ref() == Some(&wanted),
        format!(
            "moved {moved:?}, LB with the right a Form {form}; hint with the keys {keys_hint:?}, with the pad {pad_hint:?}"
        ),
    )
}

/// The target's interaction moved on (1) or back (-1) this frame: Swap to
/// next interaction less Swap to previous interaction.
fn cycled(actions: &Actions) -> i8 {
    i8::from(actions.pressed(Action::NextInteraction))
        - i8::from(actions.pressed(Action::PreviousInteraction))
}

/// A dead zone of None (0) takes the smallest push, and a stick's first
/// small move still reads as a stick starting to move, not a parked axis
/// (`SETTLE_MIDDLE`).
fn dead_zone_none() -> Result<String, String> {
    let small = rest(Vec2::new(0.02, 0.0), 0.0);
    let edge = rest(Vec2::new(0.97, 0.0), 0.0);
    let mut settle = Settle::default();
    settle.hear(0.05, 0.0_f32.max(SETTLE_MIDDLE));
    check(
        small.x > 0.0 && (edge.x - 1.0).abs() < 1e-6 && settle == Settle::Live,
        format!("small push {small}, edge {edge}, first small move {settle:?}"),
    )
}

/// The look curves: each turns at the full speed at the edge and not at
/// all at rest, Linear at a half push turns at half, Non-linear slower
/// (about a fifth) and Exponential slower still; each grows with the push.
fn look_curves() -> Result<String, String> {
    let speed = |curve: LookCurve, push: f32| push * curve.factor(push);
    let curves = [
        LookCurve::Linear,
        LookCurve::NonLinear,
        LookCurve::Exponential,
    ];
    let halves = curves.map(|curve| speed(curve, 0.5));
    let ends = curves.map(|curve| speed(curve, 1.0));
    let rising = curves.iter().all(|curve| {
        (1..=20)
            .all(|step| speed(*curve, step as f32 / 20.0) > speed(*curve, (step - 1) as f32 / 20.0))
    });
    check(
        ends.iter().all(|end| (end - 1.0).abs() < 1e-5)
            && (halves[0] - 0.5).abs() < 1e-5
            && (0.18..0.25).contains(&halves[1])
            && halves[2] < halves[1]
            && rising
            && LookCurve::named("bogus") == LookCurve::NonLinear,
        format!("half push {halves:?}, full {ends:?}, rising {rising}"),
    )
}

/// The stick held at its edge at the default speed turns the view a full
/// circle in about 1.73 seconds at 60 frames a second (1.8 in play, the
/// frame before the view first moves included), the boost grown in.
fn full_stick_spin() -> Result<String, String> {
    let feel = PadFeel::default();
    let mut boost = 0.0;
    let mut turned = 0.0;
    let mut frames = 0;
    while turned < 360.0 && frames < 1000 {
        turned += stick_turn(Vec2::new(1.0, 0.0), &feel, &mut boost, 1.0 / 60.0).x;
        frames += 1;
    }
    let seconds = frames as f32 / 60.0;
    check(
        (1.70..1.78).contains(&seconds) && (boost - 1.0).abs() < 1e-6,
        format!("{seconds:.3} s for a full circle, boost {boost}"),
    )
}

/// By default (100%) the stick turns down the sights at the zoom's share of
/// its speed from the hip (`AIM_FOV`), so the view crosses the screen as fast
/// as from the hip; at 50% half that.
fn ads_default() -> Result<String, String> {
    let turn = Vec2::new(10.0, -4.0);
    let ads = PadFeel::default().ads;
    let zoom = crate::camera_tune::AIM_FOV;
    let aimed = aimed_turn(turn, 1.0, ads, zoom);
    let slow = aimed_turn(turn, 1.0, 0.5, zoom);
    check(
        (ads - 1.0).abs() < 1e-6
            && (aimed - turn * zoom).length() < 1e-4
            && (slow - turn * zoom * 0.5).length() < 1e-4,
        format!("default {ads}, aimed {aimed}, at 50% {slow}"),
    )
}

/// Through play's reading of the pad and the keys (`sample`), with the
/// default bindings (key layout 21): LB with the D-pad's up held holds
/// the camera's orbit, and let go it changes no saber style, which is on
/// the D-pad's up alone, held; LB with RB tapped is no Next feat (it
/// kicks, through the block); and none of them steps the target's
/// interaction. The D-pad's left alone steps it back and orbits nothing.
/// The D-pad's up tapped is Next feat as it is let go (its hold is the
/// saber style). On the keys, the left Ctrl swaps the camera's
/// shoulder and does not crouch, and the right Shift does not walk: no key
/// does what it is not bound to.
fn camera_chords() -> Result<String, String> {
    use GamepadButton::{DPadLeft, DPadUp};
    let (mut world, pad) = PadWorld::sampling();
    let read = |actions: &Actions| {
        (
            actions.held(Action::Orbit),
            actions.pressed(Action::SaberStyle),
            actions.pressed(Action::NextFeat),
            cycled(actions),
        )
    };
    world.button(pad, SHIFT, true);
    world.button(pad, DPadUp, true);
    world.wait(HOLD_MS + 50.0);
    let orbit = read(&world.actions());
    world.button(pad, DPadUp, false);
    let style = read(&world.actions());
    world.button(pad, RB, true);
    world.button(pad, RB, false);
    let kick = read(&world.actions());
    world.button(pad, SHIFT, false);
    world.button(pad, DPadLeft, true);
    let step = read(&world.actions());
    world.button(pad, DPadLeft, false);
    world.button(pad, DPadUp, true);
    world.button(pad, DPadUp, false);
    let stick = read(&world.actions());
    // Keys as the window sends them (`KeyboardInput`), so a press is fresh
    // on its frame, as a toggle needs.
    let key = |world: &mut PadWorld, key: KeyCode, down: bool| {
        use bevy::input::ButtonState;
        use bevy::input::keyboard::{Key as Logical, KeyboardInput};
        world.0.world_mut().write_message(KeyboardInput {
            key_code: key,
            logical_key: Logical::Unidentified(bevy::input::keyboard::NativeKey::Unidentified),
            state: if down {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            },
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        world.0.update();
        let actions = world.actions();
        [Action::SwapShoulder, Action::Crouch, Action::Walk].map(|action| actions.held(action))
    };
    let tap = |world: &mut PadWorld, code: KeyCode| {
        key(world, code, true);
        key(world, code, false)
    };
    let ctrl = key(&mut world, KeyCode::ControlLeft, true);
    key(&mut world, KeyCode::ControlLeft, false);
    let caps = key(&mut world, KeyCode::CapsLock, true);
    key(&mut world, KeyCode::CapsLock, false);
    let shift = key(&mut world, KeyCode::ShiftRight, true);
    key(&mut world, KeyCode::ShiftRight, false);
    let walk = key(&mut world, KeyCode::ShiftLeft, true);
    key(&mut world, KeyCode::ShiftLeft, false);
    // C toggles: on, kept on across frames, off; on again, and a jump or a
    // tap of Crouch (hold) ends it.
    let toggled_on = tap(&mut world, KeyCode::KeyC)[1];
    world.0.update();
    let kept = world.actions().held(Action::Crouch);
    let toggled_off = tap(&mut world, KeyCode::KeyC)[1];
    tap(&mut world, KeyCode::KeyC);
    let jumped = tap(&mut world, KeyCode::Space)[1];
    tap(&mut world, KeyCode::KeyC);
    let held_tap = tap(&mut world, KeyCode::ControlLeft)[1];
    let toggle = [toggled_on, kept, toggled_off, jumped, held_tap];
    check(
        orbit == (true, false, false, 0)
            && style == (false, false, false, 0)
            && kick == (false, false, false, 0)
            && step == (false, false, false, -1)
            && stick == (false, false, true, 0)
            && ctrl == [false, true, false]
            && caps == [true, false, false]
            && shift == [false, false, false]
            && walk == [false, false, true]
            && toggle == [true, true, false, false, false],
        format!(
            "LB+up held {orbit:?}, let go {style:?}, LB+RB tapped {kick:?}, left alone {step:?}, \
             up tapped {stick:?} (orbit, style, next feat, step); \
             left Ctrl {ctrl:?}, Caps Lock {caps:?}, right Shift {shift:?}, left Shift {walk:?} \
             (shoulder, crouch, walk); C on, kept, C off, jump ends, Ctrl tap ends {toggle:?}"
        ),
    )
}

/// "Toggle crouch" on, with Crouch rebound, toggles the same way:
/// - On Y (`North`): Y crouches and stays crouched, Y again stands.
/// - On B held (`East:Hold`): a click of B does nothing, B held past the hold
///   time crouches and stays crouched once let go, and B held again stands.
/// - On B clicked with Leader on B held: a click crouches as B is let go,
///   and B held opens no crouch.
/// - On LB+Y: the chord crouches and stays crouched, and LB+Y again stands.
/// - A jump (A) stands the character up.
///
/// The settings' "Toggle crouch" (`pad.toggle_crouch`) reads into the
/// pad's feel, off by default.
fn pad_crouch_toggle_rebound() -> Result<String, String> {
    use GamepadButton::{East, North, South};
    let world_with = |bound: &[(Action, &str)]| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(PadFeel {
            crouch_toggle: true,
            ..PadFeel::default()
        });
        world.0.insert_resource(PadMap::with(
            bound
                .iter()
                .map(|(action, chord)| (*action, Chord::named(chord))),
        ));
        (world, pad)
    };
    let crouched = |world: &PadWorld| world.actions().held(Action::Crouch);
    let click = |world: &mut PadWorld, pad, button| {
        world.button(pad, button, true);
        world.wait(16.0);
        world.button(pad, button, false);
        world.wait(16.0);
    };
    let hold = |world: &mut PadWorld, pad, button| {
        world.button(pad, button, true);
        world.wait(HOLD_MS + 50.0);
        world.button(pad, button, false);
        world.wait(16.0);
    };

    // Crouch on Y.
    let (mut world, pad) = world_with(&[(Action::Crouch, "North"), (Action::Leader, "none")]);
    click(&mut world, pad, North);
    let y_on = crouched(&world);
    world.wait(500.0);
    let y_kept = crouched(&world);
    click(&mut world, pad, North);
    let y_off = crouched(&world);
    click(&mut world, pad, East);
    let b_free = crouched(&world);

    // Crouch on B held.
    let (mut world, pad) = world_with(&[(Action::Crouch, "East:Hold")]);
    click(&mut world, pad, East);
    let held_click = crouched(&world);
    hold(&mut world, pad, East);
    let held_on = crouched(&world);
    hold(&mut world, pad, East);
    let held_off = crouched(&world);

    // Crouch on B clicked, Leader on B held.
    let (mut world, pad) = world_with(&[(Action::Crouch, "East"), (Action::Leader, "East:Hold")]);
    hold(&mut world, pad, East);
    let shared_hold = crouched(&world);
    click(&mut world, pad, East);
    let shared_click = crouched(&world);

    // Crouch on LB+Y.
    let (mut world, pad) = world_with(&[(Action::Crouch, "LeftTrigger+North")]);
    world.button(pad, GamepadButton::LeftTrigger, true);
    click(&mut world, pad, North);
    let chord_on = crouched(&world);
    click(&mut world, pad, North);
    let chord_off = crouched(&world);
    world.button(pad, GamepadButton::LeftTrigger, false);

    // A jump stands up.
    let (mut world, pad) = world_with(&[]);
    click(&mut world, pad, East);
    let before_jump = crouched(&world);
    click(&mut world, pad, South);
    world.wait(16.0);
    let after_jump = crouched(&world);

    // The settings' option.
    let mut settings = crate::settings::Settings::load_from(None);
    let off = settings.pad().crouch_toggle;
    settings.apply(ui::screens::options::CROUCH_TOGGLE, "true");
    let on = settings.pad().crouch_toggle;

    let seen = [
        y_on,
        y_kept,
        y_off,
        b_free,
        held_click,
        held_on,
        held_off,
        shared_hold,
        shared_click,
        chord_on,
        chord_off,
        before_jump,
        after_jump,
        off,
        on,
    ];
    check(
        seen == [
            true, true, false, false, false, true, false, false, true, true, false, true, false,
            false, true,
        ],
        format!(
            "Y: on {y_on}, kept {y_kept}, off {y_off}, B then {b_free}; B held: click \
             {held_click}, held {held_on}, held again {held_off}; B click beside a hold: held \
             {shared_hold}, clicked {shared_click}; LB+Y: on {chord_on}, off {chord_off}; jump: \
             before {before_jump}, after {after_jump}; setting off {off}, on {on}"
        ),
    )
}

/// The controller page's "Toggle crouch" on: the pad's Crouch chord (B)
/// crouches on its first press and stays crouched once let go, and stands
/// on the next; off (the default), B crouches only while held.
fn pad_crouch_toggle() -> Result<String, String> {
    use GamepadButton::East;
    let crouching = |toggle: bool| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(PadFeel {
            crouch_toggle: toggle,
            ..PadFeel::default()
        });
        world.button(pad, East, true);
        let pressed = world.actions().held(Action::Crouch);
        world.button(pad, East, false);
        let let_go = world.actions().held(Action::Crouch);
        world.button(pad, East, true);
        world.button(pad, East, false);
        let again = world.actions().held(Action::Crouch);
        [pressed, let_go, again]
    };
    let (held, toggled) = (crouching(false), crouching(true));
    check(
        held == [true, false, false] && toggled == [true, true, false],
        format!("held {held:?}, toggled {toggled:?} (pressed, let go, pressed again)"),
    )
}

/// With "Toggle crouch" on and the left stick pushed to run, a press of B
/// rolls as a tap does in hold mode: Crouch reads as held on the press, for
/// `ROLL_TAP_MS` and no longer, and crouching is not left on. Standing
/// still, the same press leaves crouching on. With it off, B held while
/// running holds Crouch as long as it is held, as on `main`.
fn crouch_press_while_running() -> Result<String, String> {
    use GamepadButton::East;
    let run = |toggle: bool, push: f32| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(PadFeel {
            crouch_toggle: toggle,
            ..PadFeel::default()
        });
        // Moved out from the middle, so play takes it as a push, not a
        // parked stick (`Settle`).
        for share in [0.1, 0.3, 0.6, 1.0] {
            world.axis(pad, GamepadAxis::LeftStickY, push * share);
        }
        let mut frames = Vec::new();
        world.button(pad, East, true);
        frames.push(world.actions().held(Action::Crouch));
        world.button(pad, East, false);
        for _ in 0..8 {
            world
                .0
                .world_mut()
                .resource_mut::<Time>()
                .advance_by(std::time::Duration::from_millis(50));
            world.0.update();
            frames.push(world.actions().held(Action::Crouch));
        }
        frames
    };
    let rolled = run(true, 1.0);
    let still = run(true, 0.0);
    // Held mode: B kept down while running.
    let (mut world, pad) = PadWorld::sampling();
    for share in [0.1, 0.3, 0.6, 1.0] {
        world.axis(pad, GamepadAxis::LeftStickY, share);
    }
    world.button(pad, East, true);
    let held = world.actions().held(Action::Crouch);
    world.0.update();
    let still_held = world.actions().held(Action::Crouch);
    world.button(pad, East, false);
    let let_go = world.actions().held(Action::Crouch);
    let crouched_for = rolled.iter().filter(|held| **held).count();
    check(
        rolled[0]
            && (2..=5).contains(&crouched_for)
            && !rolled[rolled.len() - 1]
            && still.iter().all(|held| *held)
            && [held, still_held, let_go] == [true, true, false],
        format!(
            "toggle while running {rolled:?} ({crouched_for} frames of 50 ms held); toggle standing {still:?}; \
             hold mode held, still held, let go {:?}",
            [held, still_held, let_go]
        ),
    )
}

/// The dead zone's top end (`rest`): at 100% the stick moves nothing, even
/// pushed on a diagonal past its edge (a square gate reads past 1); at 97%,
/// past `OUTER`, a full push moves forward at full strength, never backward.
fn dead_zone_edges() -> Result<String, String> {
    let full = rest(Vec2::new(0.0, 1.0), 1.0);
    let diagonal = rest(Vec2::new(0.8, 0.8), 1.0);
    let high = rest(Vec2::new(0.0, 1.0), 0.97);
    check(
        full == Vec2::ZERO && diagonal == Vec2::ZERO && high.y > 0.99 && high.y <= 1.0,
        format!("at 100%: full {full:?}, diagonal {diagonal:?}; at 97%: full {high:?}"),
    )
}

/// At the matched ADS look speed (100%, `ZOOM_MATCHED`) the turn down the
/// sights is the hip's times the zoom, for the sights' zoom now and for a
/// deeper one (a scope narrowing the view to 40%), so the view crosses the
/// screen as fast as from the hip either way; at 150% it crosses it half as
/// fast again; half raised, it is half way to the matched turn, as the field of
/// view is.
fn ads_follows_zoom() -> Result<String, String> {
    let turn = Vec2::new(10.0, -4.0);
    let now = aimed_turn(turn, 1.0, ZOOM_MATCHED, crate::camera_tune::AIM_FOV);
    let scope = aimed_turn(turn, 1.0, ZOOM_MATCHED, 0.4);
    let fast = aimed_turn(turn, 1.0, 1.5, 0.4);
    let half = aimed_turn(turn, 0.5, ZOOM_MATCHED, 0.4);
    let near = |a: Vec2, b: Vec2| (a - b).length() < 1e-4;
    check(
        near(now, turn * crate::camera_tune::AIM_FOV)
            && near(scope, turn * 0.4)
            && near(fast, turn * 0.6)
            && near(half, turn * 0.7),
        format!("now {now}, a 40% scope {scope}, at 150% {fast}, half raised {half}"),
    )
}

/// Aiming feels the same in every camera (`camera_tune::aimed_zoom`): the
/// guns camera set to each preset by its own sliders (JA, Over the Shoulder
/// and Close at 80° across, KOTOR at 70°) aims at its zoom's share of the
/// turn, so the aimed view crosses its field of view at one rate (degrees
/// turned over degrees shown) in all four.
fn aim_same_in_every_camera() -> Result<String, String> {
    use crate::camera_tune::{AIM_FOV, CameraTune, GUNS, aimed_zoom};
    let turn = Vec2::new(10.0, 0.0);
    let presets = ["ja", "shoulder", "kotor", "close"];
    let rates: Vec<(&str, f32, f32)> = presets
        .iter()
        .filter_map(|name| {
            let values = GUNS.preset_values(name)?;
            let tune = CameraTune::from_settings(move |key| {
                values
                    .iter()
                    .find(|(set, _)| *set == key)
                    .map(|(_, value)| *value)
            });
            let zoom = aimed_zoom(Some(&tune));
            let shown = tune.gun.unwrap_or(tune.framing).fov * AIM_FOV;
            Some((*name, zoom, aimed_turn(turn, 1.0, ADS, zoom).x / shown))
        })
        .collect();
    let first = rates.first().map_or(0.0, |(_, _, rate)| *rate);
    let kotor = rates
        .iter()
        .find(|(name, ..)| *name == "kotor")
        .map(|(_, zoom, _)| *zoom);
    check(
        rates.len() == presets.len()
            && rates.iter().all(|(_, _, rate)| (rate - first).abs() < 1e-6)
            && kotor.is_some_and(|zoom| (zoom - 0.65625).abs() < 1e-5),
        format!("(preset, zoom, turn per degree shown): {rates:?}"),
    )
}
/// Bevy 0.20 surfaces unmapped controller buttons as `GamepadButton::Other(code)`
/// (including light L2/R2 trigger pulls on DualShock 4 / DualSense). They must
/// neither switch play's active device to the pad nor leak into the key
/// mapping screen's raw rebinding stream, while standard buttons still pass
/// through.
fn unmapped_other_ignored() -> Result<String, String> {
    let (mut play, pad) = PadWorld::sampling();
    play.button(pad, GamepadButton::Other(6), true);
    let device_after_other = play.actions().device;
    let presses_after_other = play.0.world().resource::<PadPresses>().pressed.clone();
    play.button(pad, GamepadButton::Other(6), false);

    let (mut ui, ui_pad) = PadWorld::screens();
    ui.button(ui_pad, GamepadButton::Other(6), true);
    ui.button(ui_pad, GamepadButton::Other(6), false);
    let raw_other = ui.screen_raw(1);

    ui.button(ui_pad, GamepadButton::LeftTrigger2, true);
    ui.button(ui_pad, GamepadButton::LeftTrigger2, false);
    let raw_trigger = ui.screen_raw(1);

    check(
        device_after_other == Device::Keys
            && presses_after_other.is_empty()
            && raw_other.is_empty()
            && raw_trigger == ["Pad:LeftTrigger2", "Released:Pad:LeftTrigger2"],
        format!(
            "device={device_after_other:?}, presses={presses_after_other:?}, raw_other={raw_other:?}, raw_trigger={raw_trigger:?}"
        ),
    )
}

/// Emulates a mapped controller (right stick X/Y, RT/LT triggers, Start, plus
/// unmapped `GamepadAxis::Other`) through Bevy's `InputPlugin`, `SticksPlugin`,
/// `sample`, and `ui_input::gather`: right stick X turns yaw alone, right stick
/// Y turns pitch alone (non-inverted), RT attacks without turning the camera,
/// unmapped axes do nothing, and Start registers in both play and screens.
fn emulated_controller_camera_triggers_start() -> Result<String, String> {
    let (mut world, pad) = PadWorld::sampling();
    // Advance Time by one 60 Hz tick on each frame so `actions.turn` scales with dt.
    let step_dt = |world: &mut PadWorld| {
        world
            .0
            .world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f32(1.0 / 60.0));
    };

    // Sweep both right-stick axes gently from center through 0.1 (<= dead 0.15)
    // as a real thumbstick does when leaving rest, so `Settle` marks them Live.
    step_dt(&mut world);
    world.axis(pad, GamepadAxis::RightStickX, 0.1);
    world.axis(pad, GamepadAxis::RightStickY, 0.1);
    world.axis(pad, GamepadAxis::RightStickX, 0.0);
    world.axis(pad, GamepadAxis::RightStickY, 0.0);

    // Push right stick X right (+0.9): yaw turns positive, pitch stays 0.
    step_dt(&mut world);
    world.axis(pad, GamepadAxis::RightStickX, 0.9);
    let turn_x = world.actions().turn;

    // Recenter X and push right stick Y up (+0.9): pitch turns negative (up), yaw stays 0.
    step_dt(&mut world);
    world.axis(pad, GamepadAxis::RightStickX, 0.0);
    step_dt(&mut world);
    world.axis(pad, GamepadAxis::RightStickY, 0.9);
    let turn_y = world.actions().turn;

    // Recenter Y, then pull RT (RightTrigger2): fires Attack and leaves turn at zero.
    step_dt(&mut world);
    world.axis(pad, GamepadAxis::RightStickY, 0.0);
    step_dt(&mut world);
    world.button(pad, GamepadButton::RightTrigger2, true);
    let rt_actions = world.actions();
    world.button(pad, GamepadButton::RightTrigger2, false);

    // Unmapped `GamepadAxis::Other` must never move sticks or turn the camera.
    step_dt(&mut world);
    world.axis(pad, GamepadAxis::Other(0x0003_0002), 1.0);
    let other_axis_turn = world.actions().turn;

    // Press Start in play: recorded in `PadPresses`.
    step_dt(&mut world);
    world.button(pad, GamepadButton::Start, true);
    let start_in_play = world
        .0
        .world()
        .resource::<PadPresses>()
        .pressed
        .contains(&GamepadButton::Start);
    world.button(pad, GamepadButton::Start, false);

    // Press Start on a screen: mapped to `Key::Accept` by `ui_input::gather`.
    let (mut screens, screen_pad) = PadWorld::screens();
    screens.button(screen_pad, GamepadButton::Start, true);
    let screen_keys = screens.screen_keys(1);
    let start_on_screen = screen_keys.contains(&ui::input::Key::Accept);

    check(
        turn_x.x > 0.0
            && turn_x.y == 0.0
            && turn_y.x == 0.0
            && turn_y.y < 0.0
            && rt_actions.held(Action::Attack)
            && rt_actions.turn == Vec2::ZERO
            && other_axis_turn == Vec2::ZERO
            && start_in_play
            && start_on_screen,
        format!(
            "turn_x={turn_x:?}, turn_y={turn_y:?}, rt_attack={}, rt_turn={:?}, other_axis_turn={other_axis_turn:?}, start_in_play={start_in_play}, start_on_screen={start_on_screen}",
            rt_actions.held(Action::Attack),
            rt_actions.turn
        ),
    )
}

/// On a screen, the triggers turn as the right stick does (the character
/// page's figure): the right trigger as a push to the right, the left as a
/// push to the left, as far as each is pulled. A light pull inside the dead
/// zone, or both pulled alike, turns nothing, and the stick pushed further
/// than the triggers are pulled wins.
fn triggers_turn_on_screens() -> Result<String, String> {
    use GamepadButton::{LeftTrigger2, RightTrigger2};
    let (mut world, pad) = PadWorld::screens();
    let mut turned = Vec::new();
    let mut turn = |world: &mut PadWorld, button: GamepadButton, value: f32| {
        world.pull(pad, button, value);
        turned.push(world.screen_turn());
    };
    turn(&mut world, RightTrigger2, 1.0);
    turn(&mut world, RightTrigger2, 0.5);
    turn(&mut world, RightTrigger2, 0.1);
    turn(&mut world, RightTrigger2, 0.0);
    turn(&mut world, LeftTrigger2, 1.0);
    turn(&mut world, RightTrigger2, 1.0);
    turn(&mut world, RightTrigger2, 0.0);
    // The stick swept from rest, so that it counts (`Settle`), then pushed
    // to the left further than the left trigger is pulled (0.5).
    world.pull(pad, LeftTrigger2, 0.5);
    world.axis(pad, GamepadAxis::RightStickX, 0.1);
    world.axis(pad, GamepadAxis::RightStickX, -0.9);
    let stick = world.screen_turn();
    let near = |found: f32, wanted: f32| (found - wanted).abs() < 1e-3;
    let wanted = [1.0, 0.5, 0.0, 0.0, -1.0, 0.0, -1.0];
    let ok = turned
        .iter()
        .zip(wanted)
        .all(|(found, wanted)| near(*found, wanted))
        && stick < -0.8;
    check(
        ok,
        format!(
            "trigger turns {turned:?} (wanted {wanted:?}), stick over the left trigger {stick}"
        ),
    )
}

/// The shake systems' clock (`moved`): the first frame, a clock gone back
/// (a save loaded from earlier) and a leap ahead (one loaded from later, a
/// new level) are fresh starts, so nothing a save holds shakes the pad. A
/// world held still moves 0, so a held power's shake waits; a frame's
/// steps and a slow frame's move on.
fn rumble_clock() -> Result<String, String> {
    let mut last = None;
    let first = moved(&mut last, 5000);
    let held = moved(&mut last, 5000);
    let frame = moved(&mut last, 5016);
    let slow = moved(&mut last, 5416);
    let back = moved(&mut last, 1200);
    let after_back = moved(&mut last, 1208);
    let ahead = moved(&mut last, 90_000);
    check(
        first.is_none()
            && held == Some(0)
            && frame == Some(16)
            && slow == Some(400)
            && back.is_none()
            && after_back == Some(8)
            && ahead.is_none(),
        format!(
            "first {first:?}, held {held:?}, frame {frame:?}, slow {slow:?}, back {back:?} then {after_back:?}, ahead {ahead:?}"
        ),
    )
}

/// A melee blow that meets its target shakes (a hit, a critical, an
/// automatic hit, a blow the target's blade turns), with fists, a baton, a
/// blade or a lightsaber, but never a thrown lightsaber's (`thrown_hit`). A blow that could not harm its target (a neutral,
/// friendly fire off), a script's effect, a bolt and a grenade
/// (no weapon) do not.
fn rumble_melee_contact() -> Result<String, String> {
    use sim::combat::sheet::{Blaster, Delivery, SaberShape};
    use sim::combat::{Event, Location, Outcome};
    let event = |result, weapon| Event {
        sequence: 0,
        tick: 0,
        by: Some(sim::SimId(1)),
        result,
        location: Location::None,
        damage: 10,
        weapon,
        at: None,
        visual: None,
        wild: false,
    };
    let weapons = [
        Delivery::Unarmed,
        Delivery::Baton,
        Delivery::Melee,
        Delivery::Saber(SaberShape::Single),
    ];
    let met = [
        Outcome::Hit,
        Outcome::Critical,
        Outcome::Automatic,
        Outcome::Parried,
    ];
    let wrong: Vec<String> = weapons
        .iter()
        .flat_map(|weapon| met.iter().map(move |result| (*weapon, *result)))
        .filter(|(weapon, result)| !melee_contact(&event(*result, Some(*weapon))))
        .map(|pair| format!("{pair:?} felt nothing"))
        .chain(
            [
                (Outcome::Refused, Some(Delivery::Melee)),
                (Outcome::Visual, Some(Delivery::Melee)),
                (Outcome::Hit, Some(Delivery::Blaster(Blaster::Pistol))),
                (Outcome::Hit, None),
            ]
            .into_iter()
            .filter(|(result, weapon)| melee_contact(&event(*result, *weapon)))
            .map(|pair| format!("{pair:?} shook")),
        )
        // A thrown saber's hits and blocks are the throw's, never a blow;
        // the same with the saber in hand, or a power while it flies, are not.
        .chain(
            [Outcome::Hit, Outcome::Critical, Outcome::Parried]
                .into_iter()
                .filter(|result| {
                    !thrown_hit(
                        &event(*result, Some(Delivery::Saber(SaberShape::Single))),
                        true,
                    )
                })
                .map(|result| format!("thrown {result:?} counted as a blow")),
        )
        .chain(
            [
                (Some(Delivery::Saber(SaberShape::Single)), false),
                (None, true),
                (Some(Delivery::Unarmed), true),
            ]
            .into_iter()
            .filter(|(weapon, away)| thrown_hit(&event(Outcome::Hit, *weapon), *away))
            .map(|pair| format!("{pair:?} taken for a thrown hit")),
        )
        .collect();
    check(wrong.is_empty(), format!("wrong: {wrong:?}"))
}

/// Play's hit and Force shakes (`felt`, `forced`) over the arena's snapshot
/// as the player throws a lightsaber at a creature beside it: the throw
/// shakes once as it leaves the hand (`SABER_THROWN`), its hit on the
/// creature on the way out, a block of it, and a hit on the step it is
/// caught shake nothing, and the catch shakes once (`SABER_CAUGHT`). While
/// it flies, the other shakes still come: a hit the player takes, a Force
/// power of the player's landing on the creature, and a Force cast. A blow
/// of the same saber in hand afterwards still shakes as a blow.
fn rumble_saber_throw() -> Result<String, String> {
    use sim::combat::saber::throw::{Flight, Thrown};
    use sim::combat::sheet::{Delivery, SaberShape};
    use sim::combat::{Event, Location, Outcome};
    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .copied()
        .ok_or("no player in the arena")?;
    let foe_id = sim::SimId(start.entities.iter().map(|e| e.id.0).max().unwrap_or(0) + 1);
    let mut foe = me;
    foe.id = foe_id;
    foe.kind = sim::Kind::Object(sim::module::ObjectKind::Creature, 0);
    let flying = |flight| {
        let mut thrown = Thrown::knocked(Default::default(), Default::default(), 0);
        thrown.flight = flight;
        thrown
    };
    let saber = Some(Delivery::Saber(SaberShape::Single));
    let event = |by, result, weapon| Event {
        sequence: 0,
        tick: 0,
        by: Some(by),
        result,
        location: Location::None,
        damage: 10,
        weapon,
        at: None,
        visual: None,
        wild: false,
    };
    // Each frame: where the player's saber is, what the creature records
    // (by the player), what the player records (by the creature), and
    // whether the player casts a Force power.
    type Frame<'a> = (
        &'a str,
        Option<Flight>,
        Option<(Outcome, Option<Delivery>)>,
        Option<(Outcome, Option<Delivery>)>,
        bool,
    );
    // The first two frames start the clock and note where the saber is.
    let frames: [Frame; 13] = [
        ("settling", None, None, None, false),
        ("in hand", None, None, None, false),
        ("thrown", Some(Flight::Leaving), None, None, false),
        ("out", Some(Flight::Out), None, None, false),
        (
            "hits",
            Some(Flight::Out),
            Some((Outcome::Hit, saber)),
            None,
            false,
        ),
        (
            "hit taken",
            Some(Flight::Out),
            None,
            Some((Outcome::Hit, saber)),
            false,
        ),
        (
            "a power lands",
            Some(Flight::Out),
            Some((Outcome::Hit, None)),
            None,
            false,
        ),
        ("a cast", Some(Flight::Out), None, None, true),
        (
            "blocked",
            Some(Flight::Back),
            Some((Outcome::Parried, saber)),
            None,
            false,
        ),
        ("back", Some(Flight::Back), None, None, false),
        (
            "caught as it hits",
            None,
            Some((Outcome::Critical, saber)),
            None,
            false,
        ),
        ("in hand again", None, None, None, false),
        (
            "a blow in hand",
            None,
            Some((Outcome::Hit, saber)),
            None,
            false,
        ),
    ];
    let mut app = App::new();
    app.add_message::<Rumble>()
        .insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)))
        .add_systems(Update, (felt, forced).chain());
    let mut player = me;
    let mut creature = foe;
    let mut log = Vec::new();
    for (step, (name, flight, dealt, taken_by, cast)) in frames.into_iter().enumerate() {
        if let Some(fighter) = player.fighter.as_mut() {
            fighter.saber.thrown = flight.map(flying);
            if let Some((result, weapon)) = taken_by {
                fighter.record(event(foe_id, result, weapon));
            }
        }
        if let (Some((result, weapon)), Some(fighter)) = (dealt, creature.fighter.as_mut()) {
            fighter.record(event(me.id, result, weapon));
        }
        app.insert_resource(crate::power_fx::ForceCasts(if cast {
            vec![me.id]
        } else {
            Vec::new()
        }));
        let mut snapshot = start.clone();
        snapshot.time_ms = 1000 + step as u64 * 50;
        if let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id) {
            *own = player;
        }
        snapshot.entities.push(creature);
        app.insert_resource(crate::sim_host::PresentedSnapshot(
            sim::Presented::new(snapshot),
            Vec::new(),
        ));
        app.update();
        let felt: Vec<String> = app
            .world_mut()
            .resource_mut::<Messages<Rumble>>()
            .drain()
            .map(|shake| {
                if shake == SABER_THROWN {
                    "throw".to_string()
                } else if shake == SABER_CAUGHT {
                    "catch".to_string()
                } else if shake == MELEE_CONTACT {
                    "blow".to_string()
                } else if shake == DEALT {
                    "dealt".to_string()
                } else if shake == CAST {
                    "cast".to_string()
                } else if shake.strong > 0.4 {
                    "taken".to_string()
                } else {
                    format!("{shake:?}")
                }
            })
            .collect();
        log.push((name, felt));
    }
    let want: [(&str, &[&str]); 13] = [
        ("settling", &[]),
        ("in hand", &[]),
        ("thrown", &["throw"]),
        ("out", &[]),
        ("hits", &[]),
        ("hit taken", &["taken"]),
        ("a power lands", &["dealt"]),
        ("a cast", &["cast"]),
        ("blocked", &[]),
        ("back", &[]),
        ("caught as it hits", &["catch"]),
        ("in hand again", &[]),
        ("a blow in hand", &["blow"]),
    ];
    let matches = log
        .iter()
        .zip(want)
        .all(|((name, felt), (want_name, want_felt))| *name == want_name && felt == want_felt);
    check(matches, format!("{log:?}"))
}

/// Play's hit shakes (`felt`) as the player's power or grenade strikes a
/// crowd: three creatures struck in one frame tick the pad once, not three
/// times (the shakes add up in the motors); a held Force Lightning's hits
/// on them tick nothing, its hum being the held shake (`forced`), also on
/// the frame after it is let go; a hit taken in the same frame still
/// shakes; and once the power is long let go, its hits tick again. A bolt
/// the player's blade turns zaps once (`DEFLECTED`), and a burst of three
/// turned in one frame zaps once too.
fn rumble_crowd() -> Result<String, String> {
    use sim::combat::force::{Channel, Power};
    use sim::combat::{Event, Location, Outcome};
    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .copied()
        .ok_or("no player in the arena")?;
    let first = start.entities.iter().map(|e| e.id.0).max().unwrap_or(0) + 1;
    let mut crowd: Vec<_> = (0..3)
        .map(|n| {
            let mut foe = me;
            foe.id = sim::SimId(first + n);
            foe.kind = sim::Kind::Object(sim::module::ObjectKind::Creature, n);
            foe
        })
        .collect();
    let hit = |by| Event {
        sequence: 0,
        tick: 0,
        by: Some(by),
        result: Outcome::Hit,
        location: Location::None,
        damage: 10,
        weapon: None,
        at: None,
        visual: None,
        wild: false,
    };
    let lightning = Channel {
        power: Power::Lightning,
        level: 3,
        row: 0,
        until: u64::MAX,
        next_tick: 0,
        from: 0,
        target: None,
    };
    let turned = |by| Event {
        result: Outcome::Deflected,
        damage: 0,
        weapon: Some(sim::combat::sheet::Delivery::Blaster(
            sim::combat::sheet::Blaster::Repeater,
        )),
        ..hit(by)
    };
    // Each frame: whether the player holds lightning, whether the crowd is
    // struck, whether the player is hit, and how many bolts the player's
    // blade turns.
    let frames = [
        ("settling", false, false, false, 0),
        ("grenade on three", false, true, false, 0),
        ("lightning on three", true, true, false, 0),
        ("lightning on three, hit taken", true, true, true, 0),
        ("let go, last hits", false, true, false, 0),
        ("power on three later", false, true, false, 0),
        ("a bolt turned", false, false, false, 1),
        ("a burst of three turned", false, false, false, 3),
        ("nothing", false, false, false, 0),
    ];
    let mut app = App::new();
    app.add_message::<Rumble>()
        .insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)))
        .add_systems(Update, felt);
    let mut player = me;
    let mut log = Vec::new();
    for (step, (name, holding, struck, taken_hit, bolts)) in frames.into_iter().enumerate() {
        if let Some(fighter) = player.fighter.as_mut() {
            fighter.force.channel = holding.then_some(lightning);
            if taken_hit {
                fighter.record(hit(crowd[0].id));
            }
            for _ in 0..bolts {
                fighter.record(turned(crowd[1].id));
            }
        }
        for foe in &mut crowd {
            if let (true, Some(fighter)) = (struck, foe.fighter.as_mut()) {
                fighter.record(hit(me.id));
            }
        }
        let mut snapshot = start.clone();
        snapshot.time_ms = 1000 + step as u64 * 50;
        if let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id) {
            *own = player;
        }
        snapshot.entities.extend(crowd.iter().copied());
        app.insert_resource(crate::sim_host::PresentedSnapshot(
            sim::Presented::new(snapshot),
            Vec::new(),
        ));
        app.update();
        let felt: Vec<&str> = app
            .world_mut()
            .resource_mut::<Messages<Rumble>>()
            .drain()
            .map(|shake| {
                if shake == DEALT {
                    "dealt"
                } else if shake == DEFLECTED {
                    "turned"
                } else {
                    "taken"
                }
            })
            .collect();
        log.push((name, felt));
    }
    let want: [&[&str]; 9] = [
        &[],
        &["dealt"],
        &[],
        &["taken"],
        &[],
        &["dealt"],
        &["turned"],
        &["turned"],
        &[],
    ];
    check(
        log.iter().zip(want).all(|((_, felt), want)| felt == want),
        format!("{log:?}"),
    )
}

/// Play's hit shakes (`felt`) as bolts are turned on every step, at
/// several step lengths and frame rates (a 16 ms step at 60 fps, a 10 ms
/// step, and a snapshot every frame at 240 fps), with a wild deflection on
/// the same step as a chosen one: at no moment do two zaps overlap (each
/// starts once the last has ended), a steady stream still zaps, and a
/// second's turning never adds up past one zap's strength.
fn rumble_deflections_stack() -> Result<String, String> {
    use sim::combat::{Event, Location, Outcome};
    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .copied()
        .ok_or("no player in the arena")?;
    let shooter = sim::SimId(start.entities.iter().map(|e| e.id.0).max().unwrap_or(0) + 1);
    let turned = |wild| Event {
        sequence: 0,
        tick: 0,
        by: Some(shooter),
        result: Outcome::Deflected,
        location: Location::None,
        damage: 0,
        weapon: None,
        at: None,
        visual: None,
        wild,
    };
    let lasts = (DEFLECTED.seconds * 1000.0).round() as u64;
    let mut report = Vec::new();
    let mut fine = true;
    for step_ms in [5u64, 10, 16, 25, 50] {
        let mut app = App::new();
        app.add_message::<Rumble>()
            .insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)))
            .add_systems(Update, felt);
        let mut player = me;
        let mut sent = Vec::new();
        for step in 0..200u64 {
            let now = 1000 + step * step_ms;
            if step > 0
                && let Some(fighter) = player.fighter.as_mut()
            {
                fighter.record(turned(false));
                fighter.record(turned(true));
            }
            let mut snapshot = start.clone();
            snapshot.time_ms = now;
            if let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id) {
                *own = player;
            }
            app.insert_resource(crate::sim_host::PresentedSnapshot(
                sim::Presented::new(snapshot),
                Vec::new(),
            ));
            app.update();
            let count = app
                .world_mut()
                .resource_mut::<Messages<Rumble>>()
                .drain()
                .filter(|shake| *shake == DEFLECTED)
                .count();
            sent.extend(std::iter::repeat_n(now, count));
        }
        let overlaps = sent
            .windows(2)
            .filter(|pair| pair[1] - pair[0] < lasts)
            .count();
        // How many zaps are under way at the busiest moment.
        let most = sent
            .iter()
            .map(|at| {
                sent.iter()
                    .filter(|other| **other <= *at && *at < **other + lasts)
                    .count()
            })
            .max()
            .unwrap_or(0);
        fine &= overlaps == 0 && most == 1 && sent.len() > 10;
        report.push(format!(
            "{step_ms} ms steps: {} zaps, {overlaps} overlapping, at most {most} at once",
            sent.len()
        ));
    }
    check(fine, report.join("; "))
}

/// Play's hit shakes (`felt`) under fire: a repeater's grazes every 100 ms
/// (and two shooters' at once) on 16 ms steps never stack (each starts once
/// the last has ended, two shooters' hits on one step are one shake), yet
/// keep coming; a heavy hit while a graze still runs cuts through at once;
/// and a graze while the heavy hit's shake runs adds nothing.
fn rumble_hits_stack() -> Result<String, String> {
    use sim::combat::{Event, Location, Outcome};
    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .copied()
        .ok_or("no player in the arena")?;
    let most = me.sheet.as_ref().map_or(1, |sheet| sheet.max_hp.max(1));
    let shooter = sim::SimId(start.entities.iter().map(|e| e.id.0).max().unwrap_or(0) + 1);
    // A hit that takes `share` of the player's most health (hundredths).
    let hit = |share: f32| Event {
        sequence: 0,
        tick: 0,
        by: Some(shooter),
        result: Outcome::Hit,
        location: Location::None,
        damage: (share * f32::from(most) * 100.0).round().max(1.0) as i32,
        weapon: None,
        at: None,
        visual: None,
        wild: false,
    };
    // Each step's hits: two shooters' grazes every 100 ms, a heavy hit at
    // 1500 ms (mid graze), and a graze at 1550 ms (under the heavy one).
    let mut app = App::new();
    app.add_message::<Rumble>()
        .insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)))
        .add_systems(Update, felt);
    let mut player = me;
    let mut sent: Vec<(u64, f32, f32)> = Vec::new();
    for step in 0..125u64 {
        let now = step * 16;
        if let Some(fighter) = player.fighter.as_mut()
            && step > 0
        {
            if now % 96 == 0 {
                fighter.record(hit(0.01));
                fighter.record(hit(0.01));
            }
            if now == 1504 {
                fighter.record(hit(0.3));
            }
            if now == 1552 {
                fighter.record(hit(0.01));
            }
        }
        let mut snapshot = start.clone();
        snapshot.time_ms = 1000 + now;
        if let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id) {
            *own = player;
        }
        app.insert_resource(crate::sim_host::PresentedSnapshot(
            sim::Presented::new(snapshot),
            Vec::new(),
        ));
        app.update();
        sent.extend(
            app.world_mut()
                .resource_mut::<Messages<Rumble>>()
                .drain()
                .map(|shake| (now, shake.strong + shake.weak, shake.seconds)),
        );
    }
    let grazes: Vec<_> = sent.iter().filter(|(at, ..)| *at < 1504).collect();
    let graze_overlaps = grazes
        .windows(2)
        .filter(|pair| (pair[1].0 - pair[0].0) as f32 / 1000.0 < pair[0].2)
        .count();
    let heavy = sent.iter().find(|(at, ..)| *at == 1504);
    let heavy_strength = heavy.map_or(0.0, |shake| shake.1);
    let under_heavy = sent
        .iter()
        .filter(|(at, ..)| *at > 1504 && heavy.is_some_and(|h| (*at - h.0) as f32 / 1000.0 < h.2))
        .count();
    check(
        grazes.len() > 3 && graze_overlaps == 0 && heavy_strength > 1.2 && under_heavy == 0,
        format!(
            "{} grazes, {graze_overlaps} overlapping, heavy {heavy:?}, {under_heavy} under the heavy one; sent {sent:?}",
            grazes.len()
        ),
    )
}

/// Play's hit and block shakes (`felt`, `perfected`) as the player's
/// guard turns blows on 16 ms steps: a block knocks once (`BLOCKED`); a
/// block on every step never overlaps the last knock (each waits for it to
/// end) yet keeps knocking; two blows blocked on one step knock once; a
/// perfect block shakes as one alone (`PERFECT_BLOCK`), not also as a
/// block; and a hit taken still shakes as a hit.
fn rumble_blocks() -> Result<String, String> {
    use sim::combat::{Event, Location, Outcome};
    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .copied()
        .ok_or("no player in the arena")?;
    let foe = sim::SimId(start.entities.iter().map(|e| e.id.0).max().unwrap_or(0) + 1);
    let blow = |result| Event {
        sequence: 0,
        tick: 0,
        by: Some(foe),
        result,
        location: Location::None,
        damage: if result == Outcome::Hit { 10 } else { 0 },
        weapon: Some(sim::combat::sheet::Delivery::Melee),
        at: None,
        visual: None,
        wild: false,
    };
    let mut app = App::new();
    app.add_message::<Rumble>()
        .insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)))
        .add_systems(Update, (felt, perfected).chain());
    let mut player = me;
    let lasts = (BLOCKED.seconds * 1000.0).round() as u64;
    let mut knocks = Vec::new();
    let mut named = Vec::new();
    for step in 0..80u64 {
        let now = 1000 + step * 16;
        if let Some(fighter) = player.fighter.as_mut() {
            match step {
                // A flurry: a block on every step, two on some.
                1..=40 => {
                    fighter.record(blow(Outcome::Parried));
                    if step % 5 == 0 {
                        fighter.record(blow(Outcome::Parried));
                    }
                }
                // A perfect block, blocked and timed.
                60 => {
                    fighter.record(blow(Outcome::Parried));
                    fighter.saber.duel.perfect_at = now;
                }
                70 => fighter.record(blow(Outcome::Hit)),
                _ => {}
            }
        }
        let mut snapshot = start.clone();
        snapshot.time_ms = now;
        if let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id) {
            *own = player;
        }
        app.insert_resource(crate::sim_host::PresentedSnapshot(
            sim::Presented::new(snapshot),
            Vec::new(),
        ));
        app.update();
        for shake in app.world_mut().resource_mut::<Messages<Rumble>>().drain() {
            if shake == BLOCKED {
                knocks.push(now);
                named.push((step, "block"));
            } else if shake == PERFECT_BLOCK {
                named.push((step, "perfect"));
            } else {
                named.push((step, "other"));
            }
        }
    }
    let flurry: Vec<_> = knocks.iter().filter(|at| **at < 1000 + 41 * 16).collect();
    let overlaps = flurry
        .windows(2)
        .filter(|pair| *pair[1] - *pair[0] < lasts)
        .count();
    let late: Vec<_> = named.iter().filter(|(step, _)| *step >= 41).collect();
    check(
        flurry.len() > 5 && overlaps == 0 && late == [&(60, "perfect"), &(70, "other")],
        format!(
            "{} knocks in the flurry, {overlaps} overlapping; after it {late:?}",
            flurry.len()
        ),
    )
}

/// Play's hit shakes (`felt`) as the player turns bolts on 16 ms steps:
/// with block alone a turned bolt flicks (`DEFLECTED`); with block and
/// attack held (an aimed deflection) it cracks (`AIMED_DEFLECTED`), also on
/// the step they are let go; a wild turn while aiming still only flicks;
/// and a stream of aimed turns never overlaps (each waits for the last).
fn rumble_aimed_deflections() -> Result<String, String> {
    use sim::combat::{Event, Location, Outcome};
    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .copied()
        .ok_or("no player in the arena")?;
    let shooter = sim::SimId(start.entities.iter().map(|e| e.id.0).max().unwrap_or(0) + 1);
    let turned = |wild| Event {
        sequence: 0,
        tick: 0,
        by: Some(shooter),
        result: Outcome::Deflected,
        location: Location::None,
        damage: 0,
        weapon: None,
        at: None,
        visual: None,
        wild,
    };
    // Each step: block held, attack held with it, and the bolt turned
    // (none, a held block's, or a wild one).
    let mut steps: Vec<(&str, bool, bool, Option<bool>)> = vec![
        ("settling", true, false, None),
        ("blocked", true, false, Some(false)),
        ("idle", true, false, None),
        ("idle", true, false, None),
        ("aimed", true, true, Some(false)),
        ("idle", true, true, None),
        ("idle", true, true, None),
        ("idle", true, true, None),
        ("wild while aiming", true, true, Some(true)),
        ("idle", true, true, None),
        ("idle", true, true, None),
        ("let go as it is met", true, false, Some(false)),
        ("idle", true, false, None),
        ("idle", true, false, None),
        ("idle", true, false, None),
        ("idle", true, false, None),
    ];
    // Then a stream: an aimed turn on every step.
    steps.extend(std::iter::repeat_n(("stream", true, true, Some(false)), 40));
    let mut app = App::new();
    app.add_message::<Rumble>()
        .insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)))
        .add_systems(Update, felt);
    let mut player = me;
    let mut log = Vec::new();
    for (step, (name, block, attack, bolt)) in steps.iter().enumerate() {
        let now = 1000 + step as u64 * 16;
        if let Some(fighter) = player.fighter.as_mut() {
            fighter.saber.duel.block_held = *block;
            fighter.saber.duel.aimed = *attack;
            if let Some(wild) = bolt {
                fighter.record(turned(*wild));
            }
        }
        let mut snapshot = start.clone();
        snapshot.time_ms = now;
        if let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id) {
            *own = player;
        }
        app.insert_resource(crate::sim_host::PresentedSnapshot(
            sim::Presented::new(snapshot),
            Vec::new(),
        ));
        app.update();
        for shake in app.world_mut().resource_mut::<Messages<Rumble>>().drain() {
            let kind = if shake == AIMED_DEFLECTED {
                "crack"
            } else if shake == DEFLECTED {
                "flick"
            } else {
                "other"
            };
            log.push((now, *name, kind));
        }
    }
    let opening: Vec<_> = log
        .iter()
        .filter(|(_, name, _)| *name != "stream")
        .map(|(_, name, kind)| (*name, *kind))
        .collect();
    let stream: Vec<_> = log
        .iter()
        .filter(|(_, name, _)| *name == "stream")
        .collect();
    let lasts = (AIMED_DEFLECTED.seconds * 1000.0).round() as u64;
    let overlaps = stream
        .windows(2)
        .filter(|pair| pair[1].0 - pair[0].0 < lasts)
        .count();
    let all_cracks = stream.iter().all(|(_, _, kind)| *kind == "crack");
    check(
        opening
            == [
                ("blocked", "flick"),
                ("aimed", "crack"),
                ("wild while aiming", "flick"),
                ("let go as it is met", "crack"),
            ]
            && stream.len() > 5
            && overlaps == 0
            && all_cracks,
        format!(
            "{opening:?}; stream {} cracks, {overlaps} overlapping",
            stream.len()
        ),
    )
}

/// Play's shield shakes (`shielded`) over the arena's snapshot on 16 ms
/// steps, the player's energy shield coming up, taking hits, failing, and
/// coming up again to run out: a swell of three rising steps as it comes
/// up; a shimmer for a hit it takes, also during the swell, without cutting
/// it; one shimmer for hits on two steps in a row; a crackle and a sputter
/// as it fails; a soft fade as it runs out; nothing while it simply stays
/// up; and nothing for a shield already up when the world's clock jumps (a
/// loaded save) or when the player first comes into view.
fn rumble_shields() -> Result<String, String> {
    use sim::combat::items::Shielded;
    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .copied()
        .ok_or("no player in the arena")?;
    let mut app = App::new();
    app.add_message::<Rumble>()
        .insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)))
        .add_systems(Update, shielded);
    let mut player = me;
    let mut log: Vec<(u64, &str)> = Vec::new();
    let mut frame = |app: &mut App, now: u64, shield: Option<Shielded>| {
        if let Some(fighter) = player.fighter.as_mut() {
            fighter.pack.shield = shield;
        }
        let mut snapshot = start.clone();
        snapshot.time_ms = now;
        if let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id) {
            *own = player;
        }
        app.insert_resource(crate::sim_host::PresentedSnapshot(
            sim::Presented::new(snapshot),
            Vec::new(),
        ));
        app.update();
        app.world_mut()
            .resource_mut::<Messages<Rumble>>()
            .drain()
            .map(|shake| {
                if SHIELD_UP.iter().any(|(_, step)| *step == shake) {
                    "swell"
                } else if shake == SHIELD_ABSORBED {
                    "shimmer"
                } else if SHIELD_FAILED.iter().any(|(_, step)| *step == shake) {
                    "sputter"
                } else if shake == SHIELD_EXPIRED {
                    "fade"
                } else {
                    "other"
                }
            })
            .collect::<Vec<_>>()
    };
    // The shield: 20 points, up from 1100 ms until 3000 ms.
    let first = Shielded::item(0, u16::MAX, 20, 3000);
    let with = |left: u16| Shielded { left, ..first };
    // Frames every 16 ms from `from` until before `to`, the shield as given.
    let span = |from: u64, to: u64, shield: Option<Shielded>| {
        (from..to).step_by(16).map(move |at| (at, shield))
    };
    let mut timeline: Vec<(u64, Option<Shielded>)> = Vec::new();
    timeline.extend(span(1004, 1100, None));
    // Up, a hit during its swell, then standing.
    timeline.extend([
        (1100, Some(with(20))),
        (1116, Some(with(20))),
        (1132, Some(with(16))),
    ]);
    timeline.extend(span(1148, 1400, Some(with(16))));
    // Hits on two steps in a row, then one later.
    timeline.extend([(1400, Some(with(12))), (1416, Some(with(9)))]);
    timeline.extend(span(1432, 1600, Some(with(9))));
    timeline.push((1600, Some(with(5))));
    timeline.extend(span(1616, 1800, Some(with(5))));
    // Spent before its end: it fails.
    timeline.extend(span(1800, 2000, None));
    // A second shield, up until 2400, runs out.
    let second = Shielded::item(0, u16::MAX, 20, 2400);
    timeline.extend(span(2000, 2400, Some(second)));
    timeline.extend(span(2400, 2600, None));
    for (at, shield) in timeline {
        for kind in frame(&mut app, at, shield) {
            log.push((at, kind));
        }
    }
    // A loaded save with a shield up: the clock goes back, nothing shakes.
    let mut after_load = Vec::new();
    for step in 0..20u64 {
        after_load.extend(frame(&mut app, 500 + step * 16, Some(with(20))));
    }
    let want: Vec<(u64, &str)> = vec![
        (1100, "swell"),
        (1132, "shimmer"),
        (1180, "swell"),
        (1260, "swell"),
        (1400, "shimmer"),
        (1600, "shimmer"),
        (1800, "sputter"),
        (1864, "sputter"),
        (2000, "swell"),
        (2080, "swell"),
        (2160, "swell"),
        (2400, "fade"),
    ];
    check(
        log == want && after_load.is_empty(),
        format!("{log:?}; after a load {after_load:?}"),
    )
}

/// The shakes' strengths stay in order: a scratch is lighter than a heavy
/// hit, which stays within the motors' range; a perfect block is the
/// strongest of all; the interact tick is the lightest; a melee critical
/// is firmer than a plain blow.
fn rumble_strengths() -> Result<String, String> {
    let total = |shake: &Rumble| shake.strong + shake.weak;
    let (scratch, heavy) = (taken(0.01), taken(1.0));
    let all = [
        taken(0.01),
        taken(1.0),
        DEALT,
        MELEE_CONTACT,
        MELEE_CRITICAL,
        USED,
        CAST,
        HELD,
        SABER_THROWN,
        SABER_CAUGHT,
        PERFECT_BLOCK,
        INJECTED,
        DEFLECTED,
        AIMED_DEFLECTED,
        BLOCKED,
        SHIELD_ABSORBED,
        SHIELD_EXPIRED,
        SHIELD_UP[0].1,
        SHIELD_UP[1].1,
        SHIELD_UP[2].1,
        SHIELD_FAILED[0].1,
        SHIELD_FAILED[1].1,
    ];
    let in_range = all.iter().all(|shake| {
        (0.0..=1.0).contains(&shake.strong)
            && (0.0..=1.0).contains(&shake.weak)
            && shake.seconds > 0.0
            && shake.seconds <= 0.5
    });
    let strongest = all
        .iter()
        .all(|shake| total(shake) <= total(&PERFECT_BLOCK));
    let lightest = all.iter().all(|shake| total(shake) >= total(&USED));
    check(
        total(&scratch) < total(&heavy)
            && in_range
            && strongest
            && lightest
            && total(&MELEE_CRITICAL) > total(&MELEE_CONTACT)
            && total(&INJECTED) < total(&MELEE_CONTACT)
            && INJECTED.strong < MELEE_CONTACT.strong
            && INJECTED.seconds < MELEE_CONTACT.seconds
            && total(&SABER_THROWN) < total(&SABER_CAUGHT)
            && SABER_THROWN.strong < SABER_CAUGHT.strong
            && total(&DEFLECTED) < total(&MELEE_CONTACT)
            && total(&DEFLECTED) < total(&BLOCKED)
            && total(&DEFLECTED) < total(&AIMED_DEFLECTED)
            && DEFLECTED.seconds < AIMED_DEFLECTED.seconds
            && AIMED_DEFLECTED.weak > AIMED_DEFLECTED.strong
            && total(&AIMED_DEFLECTED) < total(&PERFECT_BLOCK)
            && total(&AIMED_DEFLECTED) < total(&MELEE_CRITICAL)
            && total(&SHIELD_ABSORBED) < total(&scratch)
            && SHIELD_ABSORBED.strong == 0.0
            && total(&SHIELD_EXPIRED) < total(&SHIELD_FAILED[0].1)
            && SHIELD_UP
                .windows(2)
                .all(|pair| total(&pair[0].1) < total(&pair[1].1))
            && SHIELD_UP
                .windows(2)
                .all(|pair| pair[0].0 + (pair[0].1.seconds * 1000.0).round() as u64 <= pair[1].0)
            && SHIELD_FAILED
                .windows(2)
                .all(|pair| pair[0].0 + (pair[0].1.seconds * 1000.0).round() as u64 <= pair[1].0)
            && DEFLECTED.seconds < BLOCKED.seconds
            && DEFLECTED.strong < BLOCKED.strong
            && PERFECT_BLOCK.seconds < heavy.seconds
            && HELD.seconds <= HELD_EVERY
            && total(&shot_kick(sim::combat::sheet::Blaster::Repeater)) <= total(&MELEE_CONTACT)
            && total(&BLOCKED) < total(&scratch)
            && BLOCKED.seconds < scratch.seconds
            && BLOCKED.weak > BLOCKED.strong
            && scratch.strong > scratch.weak
            && BLOCKED.strong < scratch.strong
            && total(&BLOCKED) < total(&PERFECT_BLOCK)
            && DEFLECTED.seconds <= USED.seconds,
        format!(
            "scratch {scratch:?}, heavy {heavy:?}, in range {in_range}, block strongest {strongest}, tick lightest {lightest}"
        ),
    )
}

fn rtwp_mod_inputs() -> Result<(crate::settings::ModKeyMap, crate::settings::ModPadMap), String> {
    use crate::settings::{ModKeyMap, ModPadMap, mod_pad_chord};
    use session::mod_hooks::{ResolvedModInput, ResolvedModInputKind};

    const MOD_ID: &str = "kjk.kotor.classic_rtwp";
    let specs = [
        (
            "queue_clear",
            ResolvedModInputKind::Action {
                tag: 3,
                pause_policy: record::ActionPausePolicy::RunZeroDt,
            },
            "X",
        ),
        (
            "toggle_pause",
            ResolvedModInputKind::Action {
                tag: 6,
                pause_policy: record::ActionPausePolicy::RunZeroDt,
            },
            "RB",
        ),
        (
            "swap_weapons",
            ResolvedModInputKind::Action {
                tag: 7,
                pause_policy: record::ActionPausePolicy::RunZeroDt,
            },
            "Y",
        ),
        (
            "pad_target_prev",
            ResolvedModInputKind::View { tag: 0 },
            "LT",
        ),
        (
            "pad_target_next",
            ResolvedModInputKind::View { tag: 1 },
            "RT",
        ),
        (
            "pad_slot_left",
            ResolvedModInputKind::View { tag: 2 },
            "DPadLeft",
        ),
        (
            "pad_slot_down",
            ResolvedModInputKind::View { tag: 5 },
            "DPadDown",
        ),
        ("pad_queue", ResolvedModInputKind::View { tag: 6 }, "A"),
        ("pad_cancel", ResolvedModInputKind::View { tag: 7 }, "B"),
    ];
    let mut keys = Vec::new();
    let mut pads = Vec::new();
    for (id, kind, pad_name) in specs {
        let entry = ResolvedModInput {
            mod_id: MOD_ID.to_string(),
            mod_name: "Classic KOTOR".to_string(),
            mod_index: 0,
            input_id: id.to_string(),
            name: id.to_string(),
            setting_key: format!("modkey.{MOD_ID}.{id}"),
            default_key: None,
            default_gamepad: Some(pad_name.to_string()),
            default_gamepad_guns: None,
            kind,
        };
        let chord = mod_pad_chord(pad_name)
            .ok_or_else(|| format!("default_gamepad `{pad_name}` failed to parse"))?;
        keys.push((entry.clone(), None));
        pads.push((entry, Some(chord)));
    }
    Ok((
        ModKeyMap { entries: keys },
        ModPadMap {
            entries: pads,
            ..Default::default()
        },
    ))
}

fn classic_mode_gamepad_routing() -> Result<String, String> {
    use crate::combat_modes::{ActiveCombatModes, ActiveModeCapabilities, CombatModeIds};
    use crate::settings::mod_pad_chord;
    use bevy::input::gamepad::{
        GamepadConnection, GamepadConnectionEvent, RawGamepadButtonChangedEvent, RawGamepadEvent,
    };
    use sim::hooks::ModeCaps;

    if mod_pad_chord("LT") != Some(alone(GamepadButton::LeftTrigger2))
        || mod_pad_chord("RT") != Some(alone(GamepadButton::RightTrigger2))
        || mod_pad_chord("RB") != Some(alone(GamepadButton::RightTrigger))
        || mod_pad_chord("Back") != Some(alone(GamepadButton::Select))
    {
        return Err("spec §3.2 gamepad shorthands failed to parse".into());
    }

    let (mod_keys, mod_pads) = rtwp_mod_inputs()?;
    let mut mode_ids = BTreeMap::new();
    mode_ids.insert(0, "kjk.kotor.classic_rtwp".to_string());
    let mode_ids = CombatModeIds(mode_ids);
    // The Classic mode, which provides KOTOR's controls, is on.
    let classic = sim::hooks::SimModeSpec {
        mod_index: 0,
        caps: ModeCaps::COMBAT_ACTION | ModeCaps::KOTOR_HUD | ModeCaps::KOTOR_CONTROLS,
        ground_nav: true,
        switchable: true,
    };
    let caps = ActiveModeCapabilities::of(&[classic], &[0], &mode_ids);

    let mut app = App::new();
    app.add_plugins((bevy::input::InputPlugin, SticksPlugin))
        .insert_resource(crate::scene::Headless(false))
        .insert_resource(mod_keys)
        .insert_resource(mod_pads)
        // No hold beside the mode's click on Y, which would wait for it.
        .insert_resource(PadMap::with([(Action::Party, None)]))
        .insert_resource(mode_ids)
        .insert_resource(ActiveCombatModes(vec!["kjk.kotor.classic_rtwp".into()]))
        .insert_resource(caps)
        .init_resource::<Actions>()
        .init_resource::<ModActions>()
        .init_resource::<PadPresses>()
        .init_resource::<Time>()
        .add_systems(PreUpdate, sample.after(Settled));
    let pad = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(GamepadConnectionEvent::new(
        pad,
        GamepadConnection::Connected {
            name: "test-xbox".into(),
            vendor_id: None,
            product_id: None,
        },
    ));
    app.update();

    let press =
        |app: &mut App, button: GamepadButton, down: bool| {
            app.world_mut().write_message(RawGamepadEvent::Button(
                RawGamepadButtonChangedEvent::new(pad, button, if down { 1.0 } else { 0.0 }),
            ));
            app.update();
        };

    let classic_checks = [
        (GamepadButton::RightTrigger, 1usize, Action::Wheel), // RB -> toggle_pause
        (GamepadButton::West, 0usize, Action::Use),           // X -> queue_clear
        (GamepadButton::North, 2usize, Action::Leader),       // Y -> swap_weapons
        (GamepadButton::South, 7usize, Action::Jump),         // A -> pad_queue
        (GamepadButton::East, 8usize, Action::Crouch),        // B -> pad_cancel
        (GamepadButton::LeftTrigger2, 3usize, Action::AltAttack), // LT -> target prev
        (GamepadButton::RightTrigger2, 4usize, Action::Attack), // RT -> target next
        (GamepadButton::DPadDown, 6usize, Action::SwitchWeapons), // DPadDown -> slot down
    ];
    for (btn, expected_mod_idx, suppressed_ja) in classic_checks {
        press(&mut app, btn, true);
        let acts = *app.world().resource::<Actions>();
        let mod_acts = app.world().resource::<ModActions>();
        if !mod_acts.pressed.contains(&expected_mod_idx) {
            return Err(format!("{btn:?} missed mod input {expected_mod_idx}"));
        }
        if acts.pressed(suppressed_ja) || acts.held(suppressed_ja) {
            return Err(format!(
                "{btn:?} did not suppress JA {suppressed_ja:?} in Classic mode"
            ));
        }
        press(&mut app, btn, false);
    }

    press(&mut app, GamepadButton::LeftTrigger, true);
    if app.world().resource::<Actions>().held(Action::Block) {
        return Err("LB Block was not suppressed in Classic mode".into());
    }
    press(&mut app, GamepadButton::LeftTrigger, false);

    // RB held past `HOLD_MS` in Classic mode opens no power wheel, and
    // letting it go kicks nothing: the mode has RB.
    press(&mut app, GamepadButton::RightTrigger, true);
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_secs_f32(
            (HOLD_MS + 50.0) / 1000.0,
        ));
    app.update();
    let wheel_held = app.world().resource::<Actions>().held(Action::Wheel);
    press(&mut app, GamepadButton::RightTrigger, false);
    let locked_on = app.world().resource::<Actions>().pressed(Action::Kick);
    if wheel_held || locked_on {
        return Err(format!(
            "RB held in Classic mode: wheel held {wheel_held}, kick on release {locked_on}"
        ));
    }

    press(&mut app, GamepadButton::DPadLeft, true);
    if app
        .world()
        .resource::<Actions>()
        .pressed(Action::PreviousInteraction)
        || !app.world().resource::<ModActions>().pressed.contains(&5)
    {
        return Err("DPadLeft did not route to mod slot left with cycle suppressed".into());
    }
    press(&mut app, GamepadButton::DPadLeft, false);

    // Select tapped opens the equipment as it is let go (its hold is the
    // map).
    press(&mut app, GamepadButton::Select, true);
    press(&mut app, GamepadButton::Select, false);
    let select_equipment = app.world().resource::<Actions>().pressed(Action::Equipment);
    if !select_equipment {
        return Err("non-conflicting Select -> Equipment stopped working".into());
    }

    // Switch back to JA/Advanced: Classic mode inputs stop firing and JA buttons restore.
    app.world_mut()
        .resource_mut::<ActiveCombatModes>()
        .0
        .clear();
    *app.world_mut().resource_mut::<ActiveModeCapabilities>() = ActiveModeCapabilities::default();
    for (btn, _, restored_ja) in classic_checks {
        // RB's own actions are a click (Kick, as it is let go) and a hold
        // (the power wheel, after `HOLD_MS`), so a tap brings back Kick; so
        // are the D-pad's down's (Switch weapons, and the holster held).
        if btn == GamepadButton::RightTrigger || btn == GamepadButton::DPadDown {
            press(&mut app, btn, true);
            let fired = {
                let mod_acts = app.world().resource::<ModActions>();
                !mod_acts.pressed.is_empty() || !mod_acts.held.is_empty()
            };
            press(&mut app, btn, false);
            let wanted = if btn == GamepadButton::RightTrigger {
                Action::Kick
            } else {
                restored_ja
            };
            let tapped = app.world().resource::<Actions>().pressed(wanted);
            if fired || !tapped {
                return Err(format!(
                    "{btn:?} tapped did not restore JA {wanted:?} when switched back to JA \
                     (mod input {fired}, pressed {tapped})"
                ));
            }
            continue;
        }
        press(&mut app, btn, true);
        let acts = *app.world().resource::<Actions>();
        let mod_acts = app.world().resource::<ModActions>();
        if !mod_acts.pressed.is_empty() || !mod_acts.held.is_empty() {
            return Err(format!(
                "{btn:?} fired mod input while Classic mode was off"
            ));
        }
        if !acts.pressed(restored_ja) || !acts.held(restored_ja) {
            return Err(format!(
                "{btn:?} did not restore JA {restored_ja:?} when switched back to JA"
            ));
        }
        press(&mut app, btn, false);
    }

    press(&mut app, GamepadButton::LeftTrigger, true);
    let lb_restored = app.world().resource::<Actions>().held(Action::Block);
    press(&mut app, GamepadButton::LeftTrigger, false);

    press(&mut app, GamepadButton::DPadLeft, true);
    let dpad_restored = app
        .world()
        .resource::<Actions>()
        .pressed(Action::PreviousInteraction);
    press(&mut app, GamepadButton::DPadLeft, false);

    check(
        lb_restored && dpad_restored,
        format!("classic mod routing OK; lb_restored={lb_restored}, dpad_restored={dpad_restored}"),
    )
}

/// A combat mode of a mod's, with buttons of its own, a default moved
/// (`[controls.gamepad]`), a preset (`[[controls.presets]]`) and Jump left out:
/// in its Default and in its preset, with the chord modifier on LB and on LT,
/// each of its controls begins once on its button, and nothing of the game's
/// begins there with it; and the default moved acts where it was put. One on a
/// hold stays on until its button is let go, and a tap of that button is the
/// game's own click there alone.
fn modded_mode_acts() -> Result<String, String> {
    use crate::combat_modes::{ActiveCombatModes, ActiveModeCapabilities, CombatModeIds, pad_sets};
    use crate::settings::{ACTIONS, ActiveModInputs, PAD_LIVE, PAD_PRESET, Settings};
    use session::mod_hooks::{
        ModInputs, ResolvedControlSet, ResolvedModInput, ResolvedModInputKind,
    };
    use sim::hooks::{ModeCaps, SimModeSpec};
    const MODE: &str = "probe.racing";
    let entries: Vec<ResolvedModInput> = [("fire", "RT"), ("dash", "LB+A"), ("horn", "Y")]
        .into_iter()
        .zip(0..)
        .map(|((id, chord), tag)| ResolvedModInput {
            mod_id: MODE.into(),
            mod_name: MODE.into(),
            mod_index: 0,
            input_id: id.into(),
            name: id.into(),
            setting_key: format!("modkey.{MODE}.{id}"),
            default_key: None,
            default_gamepad: Some(chord.into()),
            default_gamepad_guns: None,
            kind: ResolvedModInputKind::View { tag },
        })
        .collect();
    let spec = SimModeSpec {
        mod_index: 0,
        caps: ModeCaps::COMBAT_ACTION,
        ground_nav: false,
        switchable: true,
    };
    let pair = |name: &str, bound: &str| (name.to_string(), bound.to_string());
    let inputs = ActiveModInputs(ModInputs {
        entries: entries.clone(),
        sim_modes: vec![spec],
        control_sets: vec![ResolvedControlSet {
            mod_id: MODE.into(),
            name: "Racing".into(),
            leaves_out: record::LeavesOut::These(vec!["jump".into()]),
            gamepad: vec![pair("journal", "LB+LT")],
            presets: vec![record::ControlPreset {
                mode: String::new(),
                name: "Lefty".into(),
                about: vec!["Fire with LT.".into()],
                gamepad: vec![
                    pair("fire", "LT"),
                    pair("journal", "LB+RT"),
                    pair("horn", "X:Hold"),
                ],
                gamepad_guns: Vec::new(),
            }],
            ..Default::default()
        }],
        ..Default::default()
    });
    let ids = CombatModeIds([(0, MODE.to_string())].into());
    let sets = pad_sets(Some(&inputs), &ids, &[], true);
    let mut start = Settings::defaults();
    start.note_pad_sets(&sets);
    start.apply(PAD_LIVE, MODE);
    let mut wrong = Vec::new();
    let mut tried = 0;
    for preset in ["default", "set_1"] {
        for modifier in ["LeftTrigger", "LeftTrigger2"] {
            let mut of = start.clone();
            of.apply(PAD_PRESET, preset);
            if of.pad_preset_name() != preset {
                wrong.push(format!("{preset} applied is {:?}", of.pad_preset_name()));
            }
            of.apply("pad.modifier", modifier);
            let mut on: Vec<(String, Chord)> = (of.mod_pads(&inputs.0).entries.into_iter())
                .filter_map(|(entry, chord)| Some((entry.input_id, chord?)))
                .collect();
            on.extend((of.pads().chord(Action::Journal)).map(|chord| ("journal".into(), chord)));
            for (name, chord) in &on {
                tried += 1;
                let (mut world, pad) = PadWorld::sampling();
                world
                    .0
                    .insert_resource(of.pads())
                    .insert_resource(of.mod_pads(&inputs.0))
                    .insert_resource(of.mod_keys(&inputs.0))
                    .insert_resource(CombatModeIds(ids.0.clone()))
                    .insert_resource(ActiveCombatModes(vec![MODE.into()]))
                    .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
                let mut begun: Vec<String> = Vec::new();
                let mut note = |world: &PadWorld| {
                    let pressed = world.actions().pressed;
                    begun.extend(
                        (ACTIONS.iter())
                            .filter(|(action, ..)| pressed & bit(*action) != 0)
                            .map(|(_, action, ..)| (*action).to_string()),
                    );
                    let own = world.0.world().resource::<ModActions>();
                    begun.extend(own.pressed.iter().map(|at| entries[*at].input_id.clone()));
                };
                if let Some(with) = chord.modifier {
                    world.button(pad, with, true);
                }
                world.button(pad, chord.button, true);
                note(&world);
                let ms = if chord.held { HOLD_MS + 60.0 } else { 80.0 };
                for _ in 0..4 {
                    world.wait(ms / 4.0);
                    note(&world);
                }
                world.button(pad, chord.button, false);
                note(&world);
                if begun != [name.clone()] {
                    wrong.push(format!(
                        "{preset}, the modifier on {modifier}: {name} on {} begins {begun:?}",
                        chord.name()
                    ));
                }
                if !chord.held || chord.modifier.is_some() || name == "journal" {
                    continue;
                }
                let (mut began, mut on) = (Vec::new(), Vec::new());
                world.wait(16.0);
                for ms in [60.0, HOLD_MS + 200.0] {
                    let mut seen = (0, false);
                    let mut note = |world: &PadWorld| {
                        let own = world.0.world().resource::<ModActions>();
                        seen.0 += own.pressed.len();
                        seen.1 |= world.actions().pressed(Action::Use);
                    };
                    world.button(pad, chord.button, true);
                    note(&world);
                    for _ in 0..8 {
                        world.wait(ms / 8.0);
                        note(&world);
                    }
                    on.push(!world.0.world().resource::<ModActions>().held.is_empty());
                    world.button(pad, chord.button, false);
                    note(&world);
                    world.wait(16.0);
                    began.push(seen);
                }
                if began != [(0, true), (1, false)] || on != [false, true] {
                    wrong.push(format!(
                        "{name} on {}: a tap and a hold begin {began:?}, on at their end {on:?}",
                        chord.name()
                    ));
                }
            }
        }
    }
    check(
        wrong.is_empty(),
        format!("{tried} controls, each once and alone; wrong: {wrong:?}"),
    )
}

/// The controller menu shows for Classic (`control_sets::acting`) what the pad
/// does in it, each button pressed in a pad's world as play reads it, with
/// the bindings Classic starts with:
/// - every button and chord, clicked and held, does the actions the menu has
///   on it and no other;
/// - every action a controller binds, put alone on LB with the left trigger,
///   acts there where the menu lists it, and does nothing where it does not
///   (an action of a moment apart, which waits for that moment);
/// - a gun in hand changes none of it, and the menu has no Guns switch there;
/// - a hold put on a button the mode clicks acts beside it, one of the two;
/// - Use's button held on a lock does Security, and its callout says so;
/// - every action on a key of its own likewise, as Mouse and Keyboard has it.
fn classic_shows_what_acts() -> Result<String, String> {
    use crate::combat_modes::{ActiveCombatModes, ActiveModeCapabilities, CombatModeIds, pad_sets};
    use crate::settings::{
        ACTIONS, ActiveModInputs, ModKeyMap, ModPadMap, Settings, mod_pad_chord,
    };
    use session::mod_hooks::{ModInputs, ResolvedModInput, ResolvedModInputKind};
    use sim::hooks::{ModeCaps, SimModeSpec};
    const MODE: &str = "kjk.kotor.classic_rtwp";
    // The mode's own inputs on the pad (`combat_rtwp::classic_inputs`).
    let mut entries: Vec<ResolvedModInput> = [
        ("pad_target_prev", "LT"),
        ("pad_target_next", "RT"),
        ("pad_cancel", "B"),
        ("queue_clear", "LB+B"),
        ("target_use", "A"),
        ("target_up", "DPadUp"),
        ("target_down", "DPadDown"),
        ("target_left", "DPadLeft"),
        ("target_right", "DPadRight"),
        ("bar_use", "LB+A"),
        ("bar_up", "LB+DPadUp"),
        ("bar_down", "LB+DPadDown"),
        ("bar_left", "LB+DPadLeft"),
        ("bar_right", "LB+DPadRight"),
        // KOTOR 2's, whose key says that the game is.
        ("swap_weapons", "LB+X"),
    ]
    .into_iter()
    .zip(0..)
    .map(|((id, chord), tag)| ResolvedModInput {
        mod_id: MODE.into(),
        mod_name: MODE.into(),
        mod_index: 0,
        input_id: id.into(),
        name: id.into(),
        setting_key: format!("modkey.{MODE}.{id}"),
        default_key: (id == "swap_weapons").then(|| "KeyB".to_string()),
        default_gamepad: Some(chord.into()),
        default_gamepad_guns: None,
        kind: ResolvedModInputKind::View { tag },
    })
    .collect();
    // Those of the number keys, with no button by default.
    for (id, key) in [
        ("key_target_1", "Digit1"),
        ("key_target_2", "Digit2"),
        ("key_target_3", "Digit3"),
        ("key_bar_1", "Digit4"),
        ("key_bar_2", "Digit5"),
        ("key_bar_3", "Digit6"),
        ("key_bar_4", "Digit7"),
        ("key_bar_5", "Digit8"),
        ("key_bar_6", "Digit9"),
        ("use_medpac", ""),
    ] {
        entries.push(ResolvedModInput {
            input_id: id.into(),
            name: id.into(),
            setting_key: format!("modkey.{MODE}.{id}"),
            default_key: (!key.is_empty()).then(|| key.to_string()),
            default_gamepad: None,
            default_gamepad_guns: None,
            ..entries[0].clone()
        });
    }
    // The keyboard's pause, in place of the game's.
    entries.push(ResolvedModInput {
        input_id: "key_pause".into(),
        name: "Pause".into(),
        setting_key: format!("modkey.{MODE}.key_pause"),
        default_key: Some("Space".into()),
        default_gamepad: None,
        default_gamepad_guns: None,
        kind: ResolvedModInputKind::View { tag: 90 },
        ..entries[0].clone()
    });
    let spec = SimModeSpec {
        mod_index: 0,
        caps: ModeCaps::COMBAT_ACTION
            | ModeCaps::KOTOR_HUD
            | ModeCaps::KOTOR_CONTROLS
            | ModeCaps::KOTOR_RIG,
        ground_nav: true,
        switchable: true,
    };
    let inputs = ActiveModInputs(ModInputs {
        entries: entries.clone(),
        sim_modes: vec![spec],
        ..Default::default()
    });
    let ids = CombatModeIds([(0, MODE.to_string())].into());
    let sets = pad_sets(Some(&inputs), &ids, &[], true);
    let set = (sets.iter().find(|set| set.id == MODE)).ok_or("no set of controls")?;
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&sets);
    settings.apply(crate::settings::PAD_LIVE, MODE);

    // Whether a gun is in hand (`GunMode`).
    let armed = std::cell::Cell::new(false);
    // The actions that begin on `chord` pressed for `ms`.
    let does = |settings: &Settings, (shifted, button, ms): (bool, GamepadButton, f32), lock| {
        let (mut world, pad) = PadWorld::sampling();
        let chords = (entries.iter()).map(|entry| {
            (
                entry.clone(),
                entry.default_gamepad.as_deref().and_then(mod_pad_chord),
            )
        });
        world
            .0
            .insert_resource(settings.pads())
            .insert_resource(GunMode(armed.get()))
            .insert_resource(ModPadMap {
                entries: chords.collect(),
                ..Default::default()
            })
            .insert_resource(ModKeyMap {
                entries: entries.iter().map(|entry| (entry.clone(), None)).collect(),
            })
            .insert_resource(CombatModeIds(ids.0.clone()))
            .insert_resource(ActiveCombatModes(vec![MODE.into()]))
            .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
        if lock {
            let mut targeted = crate::target_view::Targeted::default();
            targeted.object = Some(1);
            targeted.choices = vec![sim::target::Choice::Unlock { spike: None }];
            world.0.insert_resource(targeted);
        }
        let mut began: Bits = 0;
        if shifted {
            world.button(pad, SHIFT, true);
        }
        world.button(pad, button, true);
        began |= world.actions().pressed;
        for _ in 0..4 {
            world.wait(ms / 4.0);
            began |= world.actions().pressed;
        }
        world.button(pad, button, false);
        began |= world.actions().pressed;
        (ACTIONS.iter())
            .filter(|(action, ..)| began & bit(*action) != 0)
            .map(|(_, name, ..)| (*name).to_string())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let view = |settings: &Settings| {
        let mut vm = ui::vm::ViewModel {
            pad_sets: sets.clone(),
            pad_set: MODE.into(),
            ..Default::default()
        };
        vm.pad_keys = settings.pad_rows_with_mods(&inputs.0);
        vm
    };
    // Those that wait for a moment: a join request, a conversation, watching.
    let moment = |name: &str| {
        [
            "leave_talk",
            "accept_call",
            "end_call",
            "follow",
            "follow_previous",
        ]
        .contains(&name)
    };

    let vm = view(&settings);
    let acting = ui::screens::control_sets::acting(&vm, vm.pad_keys.clone());
    // A hold of the menu's on the chord's button (a long one leaves a click
    // its whole `LONG_HOLD_MS`): the click then waits to be let go in time.
    let beside = |chord: Chord| {
        (acting.iter())
            .filter(|row| !ui::screens::key_mapping::LONG_HOLD.contains(&&*row.action))
            .flat_map(ui::screens::key_mapping::row_keys)
            .filter_map(Chord::named)
            .any(|other| other.held && other.clicked() == chord.clicked())
    };
    let mut wrong = Vec::new();
    let mut tried = 0;
    if ui::screens::control_sets::guns(&vm) {
        wrong.push("the menu has the Guns switch".to_string());
    }
    let (click, hold) = (80.0, HOLD_MS + 60.0);
    for button in BUTTONS.into_iter().filter(|button| *button != SHIFT) {
        for shifted in [false, true] {
            for (held, ms) in [(false, click), (true, hold)] {
                let shown: std::collections::BTreeSet<String> = (acting.iter())
                    .filter(|row| !row.action.contains('.') && !moment(&row.action))
                    .filter(|row| {
                        ui::screens::key_mapping::row_keys(row).iter().any(|key| {
                            Chord::named(key).is_some_and(|chord| {
                                let long =
                                    ui::screens::key_mapping::LONG_HOLD.contains(&&*row.action);
                                // A click acts however long the button is held,
                                // where no hold shares it.
                                chord.button == button
                                    && chord.modifier.is_some() == shifted
                                    && !long
                                    && (chord.held == held || (!chord.held && !beside(chord)))
                            })
                        })
                    })
                    .map(|row| row.action.clone())
                    .collect();
                // With a gun in hand too, which changes nothing here: the
                // actions that have a gun's binding are turned off.
                armed.set(true);
                let gunned = does(&settings, (shifted, button, ms), false);
                armed.set(false);
                let done = does(&settings, (shifted, button, ms), false);
                tried += 2;
                if gunned != shown {
                    wrong.push(format!(
                        "{button:?} with a gun does {gunned:?}, shown {shown:?}"
                    ));
                }
                if done != shown {
                    wrong.push(format!(
                        "{}{button:?}{} does {done:?}, shown {shown:?}",
                        if shifted { "LB+" } else { "" },
                        if held { " held" } else { "" },
                    ));
                }
            }
        }
    }
    for row in settings.pad_rows() {
        if row.action.is_empty() || row.action == "modifier" || moment(&row.action) {
            continue;
        }
        let mut alone = settings.clone();
        alone.apply(&format!("pad.{}", row.action), "LB+LeftTrigger2");
        let long = ui::screens::key_mapping::LONG_HOLD.contains(&&*row.action);
        let ms = if long { LONG_HOLD_MS + 100.0 } else { click };
        let acts =
            does(&alone, (true, GamepadButton::LeftTrigger2, ms), false).contains(&row.action);
        let listed = !set.off.contains(&row.action);
        // The camera's own, which the rig takes after the pad is read
        // (`camera_tune::steer`), are listed by no page.
        let rig = ["zoom_in", "zoom_out", "swap_shoulder"].contains(&&*row.action);
        tried += 1;
        if acts != listed && !rig {
            wrong.push(format!("{}: acts {acts}, listed {listed}", row.action));
        }
    }
    // A hold put beside one of the mode's clicks: held, it acts and the click
    // does not; clicked, the click acts, as its button is let go.
    let mut beside = settings.clone();
    beside.apply("pad.map", "South:Hold");
    beside.apply(&format!("modpad.{MODE}.swap_weapons"), "RightThumb:Hold");
    let on_a = (GamepadButton::South, "target_use", Action::Map);
    let mode_does = |(button, id, stock): (GamepadButton, &str, Action), ms: f32| {
        let (mut world, pad) = PadWorld::sampling();
        world
            .0
            .insert_resource(beside.pads())
            .insert_resource(beside.mod_pads(&inputs.0))
            .insert_resource(beside.mod_keys(&inputs.0))
            .insert_resource(CombatModeIds(ids.0.clone()))
            .insert_resource(ActiveCombatModes(vec![MODE.into()]))
            .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
        let mut seen = (0, false);
        let mut note = |world: &PadWorld| {
            let own = world.0.world().resource::<ModActions>();
            let used = own
                .pressed
                .iter()
                .filter(|index| entries[**index].input_id == id);
            seen.0 += used.count();
            seen.1 |= world.actions().pressed(stock);
        };
        world.button(pad, button, true);
        note(&world);
        for _ in 0..4 {
            world.wait(ms / 4.0);
            note(&world);
        }
        world.button(pad, button, false);
        note(&world);
        world.wait(16.0);
        note(&world);
        seen
    };
    let (clicked, held) = (mode_does(on_a, click), mode_does(on_a, hold));
    tried += 2;
    if clicked != (1, false) || held != (0, true) {
        wrong.push(format!(
            "Map held on A: a click does {clicked:?}, a hold {held:?}"
        ));
    }
    // Action Style's weapon sets on LB with View: a tap, however slow, before the
    // long hold there, which is Switch combat mode's alone; and Co-op ready's
    // while a ready check waits.
    if let Some(at) = set
        .presets
        .iter()
        .position(|preset| preset.title == "Action Style")
    {
        let mut style = settings.clone();
        style.apply(
            ui::screens::key_mapping::PAD_PRESET,
            &ui::screens::key_mapping::set_preset_name(at + 1),
        );
        let does = |ms: f32, ready: bool| {
            let (mut world, pad) = PadWorld::sampling();
            world
                .0
                .insert_resource(Asked {
                    ready,
                    ..Asked::default()
                })
                .insert_resource(style.pads())
                .insert_resource(style.mod_pads(&inputs.0))
                .insert_resource(style.mod_keys(&inputs.0))
                .insert_resource(CombatModeIds(ids.0.clone()))
                .insert_resource(ActiveCombatModes(vec![MODE.into()]))
                .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
            let mut seen = [0; 3];
            let mut note = |world: &PadWorld| {
                let own = world.0.world().resource::<ModActions>();
                let swaps =
                    (own.pressed.iter()).filter(|at| entries[**at].input_id == "swap_weapons");
                seen[0] += swaps.count();
                seen[1] += usize::from(world.actions().pressed(Action::SwitchCombatMode));
                seen[2] += usize::from(world.actions().pressed(Action::Ready));
            };
            world.button(pad, GamepadButton::LeftTrigger, true);
            world.button(pad, GamepadButton::Select, true);
            note(&world);
            for _ in 0..8 {
                world.wait(ms / 8.0);
                note(&world);
            }
            world.button(pad, GamepadButton::Select, false);
            note(&world);
            world.wait(16.0);
            note(&world);
            seen
        };
        let done = [
            does(click, false),
            does(hold + 60.0, false),
            does(MODE_HOLD_MS + 100.0, false),
            does(click, true),
        ];
        tried += 4;
        if done != [[1, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]] {
            wrong.push(format!(
                "LB+View in Action Style, tapped, slowly, held and tapped in a ready check: swaps, mode, ready {done:?}"
            ));
        }
    } else {
        wrong.push("no Action Style".into());
    }
    // One of the mode's own held beside the game's click: KOTOR 2's weapon
    // sets put on the right stick's click, where First person is.
    let on_stick = (GamepadButton::RightThumb, "swap_weapons", Action::View);
    let (clicked, held) = (mode_does(on_stick, click), mode_does(on_stick, hold));
    tried += 2;
    if clicked != (0, true) || held != (1, false) {
        wrong.push(format!(
            "Swap weapons held on RS: a click does {clicked:?}, a hold {held:?}"
        ));
    }
    // Its controls stand in its sections, none left under its own name, and the
    // Layout tab's picker has the same in the same order.
    let groups = ui::screens::key_mapping::listed_groups(&vm);
    let headings: Vec<&str> = groups.iter().map(|(name, _)| name.as_str()).collect();
    let named = [
        "Chords",
        "Combat",
        "Target menu",
        "Action bar",
        "Movement",
        "Weapons",
        "Interaction",
        "Party",
        "Camera",
        "Menus",
        "Game",
        "Co-op",
    ];
    let tap = ui::screens::pad_presets::Slot {
        chorded: false,
        held: false,
        wheel: false,
    };
    let picked: Vec<String> = (ui::screens::pad_presets::shown_picks(&vm, &vm.pad_keys, tap)
        .iter())
    .filter_map(|pick| match pick {
        ui::screens::pad_presets::Pick::Action(at) => Some(vm.pad_keys[*at].action.clone()),
        _ => None,
    })
    .collect();
    let listed: Vec<String> = groups.iter().flat_map(|(_, own)| own.clone()).collect();
    if headings != named || picked != listed {
        wrong.push(format!("sections {groups:?}; the picker {picked:?}"));
    }
    let lock = does(&settings, (false, GamepadButton::West, hold), true);
    let said = (ui::screens::pad_presets::callouts(&acting, &acting, &vm).iter())
        .filter(|callout| callout.button == "West")
        .flat_map(|callout| callout.alone.clone())
        .any(|segment| segment.words.windows(8).any(|word| word == b"Security"));
    if !lock.contains("security") || lock.contains("use") || !said {
        wrong.push(format!(
            "X held on a lock does {lock:?}, its callout says so {said}"
        ));
    }
    // The keyboard: every action on a key of its own acts where Mouse and
    // Keyboard lists it, and does nothing where it does not, but for those a
    // later system turns off (the holster, the camera's own, the weapon sets
    // of `KeySet::off`), which no page lists.
    let later = [
        "holster",
        "zoom_in",
        "zoom_out",
        "swap_shoulder",
        "switch_weapons",
        "bar_setup",
        "right_hand",
        "left_hand",
    ];
    for row in settings.rows() {
        if row.action.is_empty() || moment(&row.action) {
            continue;
        }
        let mut alone = settings.clone();
        alone.apply(&format!("key.{}", row.action), "KeyG");
        let (mut world, _) = PadWorld::sampling();
        world
            .0
            .insert_resource(alone.keys())
            .insert_resource(alone.mod_keys(&inputs.0))
            .insert_resource(CombatModeIds(ids.0.clone()))
            .insert_resource(ActiveCombatModes(vec![MODE.into()]))
            .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
        let window = world.0.world_mut().spawn_empty().id();
        let mut acts = false;
        for state in [
            bevy::input::ButtonState::Pressed,
            bevy::input::ButtonState::Released,
        ] {
            world
                .0
                .world_mut()
                .write_message(bevy::input::keyboard::KeyboardInput {
                    key_code: KeyCode::KeyG,
                    logical_key: bevy::input::keyboard::Key::Unidentified(
                        bevy::input::keyboard::NativeKey::Unidentified,
                    ),
                    state,
                    text: None,
                    repeat: false,
                    window,
                });
            world.wait(16.0);
            let actions = world.actions();
            acts |= (ACTIONS.iter())
                .find(|(_, name, ..)| *name == row.action)
                .is_some_and(|(action, ..)| actions.pressed(*action) || actions.held(*action));
        }
        let listed = !set.keys.off.contains(&row.action);
        tried += 1;
        if acts != listed && !(acts && later.contains(&&*row.action)) {
            wrong.push(format!(
                "{} on a key: acts {acts}, listed {listed}",
                row.action
            ));
        }
    }
    // Every built-in preset of the mode, and Old Controls': each button and
    // chord, clicked and held, with a gun in hand and without, begins just what
    // the menu has on it, the mode's own controls among them, and each once.
    let begins = |settings: &Settings, (shifted, button, ms): (bool, GamepadButton, f32), gun| {
        let (mut world, pad) = PadWorld::sampling();
        world
            .0
            .insert_resource(settings.pads())
            .insert_resource(GunMode(gun))
            .insert_resource(settings.mod_pads(&inputs.0))
            .insert_resource(settings.mod_keys(&inputs.0))
            .insert_resource(CombatModeIds(ids.0.clone()))
            .insert_resource(ActiveCombatModes(vec![MODE.into()]))
            .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
        let mut begun: Vec<String> = Vec::new();
        let mut note = |world: &PadWorld| {
            let pressed = world.actions().pressed;
            begun.extend(
                (ACTIONS.iter())
                    .filter(|(action, ..)| pressed & bit(*action) != 0)
                    .map(|(_, name, ..)| (*name).to_string()),
            );
            let own = world.0.world().resource::<ModActions>();
            begun.extend((own.pressed.iter()).map(|index| entries[*index].input_id.clone()));
        };
        let with = settings.modifier_button();
        if shifted {
            world.button(pad, with, true);
            note(&world);
        }
        world.button(pad, button, true);
        note(&world);
        for _ in 0..6 {
            world.wait(ms / 6.0);
            note(&world);
        }
        world.button(pad, button, false);
        note(&world);
        world.wait(16.0);
        note(&world);
        if shifted {
            world.button(pad, with, false);
            note(&world);
        }
        begun.sort();
        begun
    };
    let mut preset_presses = 0;
    let mut presets: Vec<String> = vec!["default".into()];
    presets.extend((1..=set.presets.len()).map(ui::screens::key_mapping::set_preset_name));
    let mut variants: Vec<(String, Settings)> = Vec::new();
    for preset in &presets {
        let mut of = settings.clone();
        // From other bindings, which it takes the place of.
        of.apply("pad.map", "South");
        of.apply(crate::settings::PAD_PRESET, preset);
        if of.pad_preset_name() != *preset {
            wrong.push(format!("{preset} applied is {:?}", of.pad_preset_name()));
        }
        // With the chord modifier moved, too.
        for modifier in ["LeftTrigger2", "RightThumb"] {
            let mut moved = of.clone();
            moved.apply("pad.modifier", modifier);
            variants.push((format!("{preset}, the modifier on {modifier}"), moved));
        }
        variants.push((preset.clone(), of));
    }
    // What a player who updated from main and kept the old controls has.
    let mut old = crate::settings::probes::updated("old-controls-pressed");
    old.note_pad_sets(&sets);
    old.apply(crate::settings::PAD_LIVE, MODE);
    old.apply(ui::screens::pad_menu::USE_OLD, "");
    variants.push(("Old Controls".into(), old));
    for (preset, of) in &variants {
        let modifier = of.modifier_button();
        let vm = view(of);
        let acting = ui::screens::control_sets::acting(&vm, vm.pad_keys.clone());
        let on: Vec<(String, Chord)> = (acting.iter())
            .filter(|row| !row.action.is_empty() && !moment(&row.action) && !row.also)
            .filter(|row| row.action != "modifier")
            .flat_map(|row| {
                let name = row.action.rsplit('.').next().unwrap_or("").to_string();
                (ui::screens::key_mapping::row_keys(row).into_iter())
                    .filter_map(Chord::named)
                    .map(move |chord| (name.clone(), chord))
                    .collect::<Vec<_>>()
            })
            .collect();
        // No two on one button.
        for (at, (name, chord)) in on.iter().enumerate() {
            if let Some((other, _)) = on[..at].iter().find(|(_, other)| other == chord) {
                wrong.push(format!(
                    "{preset}: {name} and {other} are both on {}",
                    chord.name()
                ));
            }
        }
        let long = |name: &str| ui::screens::key_mapping::LONG_HOLD.contains(&name);
        for button in (BUTTONS.into_iter()).filter(|button| *button != modifier) {
            for shifted in [false, true] {
                let here: Vec<&(String, Chord)> = (on.iter())
                    .filter(|(_, chord)| {
                        chord.button == button && chord.modifier.is_some() == shifted
                    })
                    .collect();
                let holds = here.iter().any(|(name, chord)| chord.held && !long(name));
                for (held, ms) in [(false, click), (true, hold)] {
                    let mut want: Vec<String> = (here.iter())
                        .filter(|(name, _)| !long(name))
                        .filter(|(_, chord)| chord.held == held || (!chord.held && !holds))
                        .map(|(name, _)| name.clone())
                        .collect();
                    want.sort();
                    for gun in [false, true] {
                        preset_presses += 1;
                        let does = begins(of, (shifted, button, ms), gun);
                        if does != want {
                            wrong.push(format!(
                                "{preset}: {}{button:?}{}{} begins {does:?}, shown {want:?}",
                                if shifted { "LB+" } else { "" },
                                if held { " held" } else { "" },
                                if gun { " with a gun" } else { "" },
                            ));
                        }
                    }
                }
            }
        }
    }
    tried += preset_presses;
    // Action Style's slots: held, the D-pad steps through what one has,
    // once a press, and neither does anything else, with the modifier let go
    // first or kept; and the next press of each is its own again.
    let mut like = settings.clone();
    like.apply(
        crate::settings::PAD_PRESET,
        &ui::screens::key_mapping::set_preset_name(1),
    );
    let picks = |button: GamepadButton, shifted: bool, early: bool, ms: f32| {
        let (mut world, pad) = PadWorld::sampling();
        world
            .0
            .insert_resource(like.pads())
            .insert_resource(like.mod_pads(&inputs.0))
            .insert_resource(like.mod_keys(&inputs.0))
            .insert_resource(CombatModeIds(ids.0.clone()))
            .insert_resource(ActiveCombatModes(vec![MODE.into()]))
            .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
        let mut seen: Vec<String> = Vec::new();
        let mut note = |world: &PadWorld| {
            let pressed = world.actions().pressed;
            seen.extend(
                (ACTIONS.iter())
                    .filter(|(action, ..)| pressed & bit(*action) != 0)
                    .map(|(_, name, ..)| (*name).to_string()),
            );
            let own = world.0.world().resource::<ModActions>();
            seen.extend((own.pressed.iter()).map(|index| entries[*index].input_id.clone()));
            seen.extend(
                (own.pick).map(|(index, step)| format!("{} {step:+}", entries[index].input_id)),
            );
        };
        let mut act = |world: &mut PadWorld, button, down, ms: f32| {
            world.button(pad, button, down);
            note(world);
            for _ in 0..4 {
                world.wait(ms / 4.0);
                note(world);
            }
        };
        if shifted {
            act(&mut world, SHIFT, true, 40.0);
        }
        act(&mut world, button, true, 80.0);
        if shifted && early {
            act(&mut world, SHIFT, false, 40.0);
        }
        // Down twice, the second as long as Switch combat mode takes; then up.
        act(&mut world, GamepadButton::DPadDown, true, 60.0);
        act(&mut world, GamepadButton::DPadDown, false, 40.0);
        act(&mut world, GamepadButton::DPadDown, true, ms);
        act(&mut world, GamepadButton::DPadDown, false, 40.0);
        act(&mut world, GamepadButton::DPadUp, true, 60.0);
        act(&mut world, GamepadButton::DPadUp, false, 40.0);
        act(&mut world, button, false, 40.0);
        if shifted && !early {
            act(&mut world, SHIFT, false, 40.0);
        }
        act(&mut world, GamepadButton::DPadUp, true, 60.0);
        act(&mut world, GamepadButton::DPadUp, false, 40.0);
        seen
    };
    for (button, shifted, id) in [
        (GamepadButton::RightTrigger2, false, "key_target_1"),
        (GamepadButton::LeftTrigger2, false, "key_target_2"),
        (GamepadButton::RightTrigger, false, "key_target_3"),
        (GamepadButton::South, true, "key_bar_1"),
        (GamepadButton::East, true, "key_bar_2"),
        (GamepadButton::West, true, "key_bar_3"),
        (GamepadButton::North, true, "key_bar_4"),
        (GamepadButton::RightThumb, true, "key_bar_5"),
    ] {
        for early in [false, true] {
            tried += 1;
            let seen = picks(button, shifted, early, MODE_HOLD_MS + 200.0);
            let want = [
                format!("{id} +1"),
                format!("{id} +1"),
                format!("{id} -1"),
                "target_up".to_string(),
            ];
            if seen != want {
                wrong.push(format!(
                    "{id} held, the modifier let go early {early}: {seen:?}, not {want:?}"
                ));
            }
        }
    }
    // Ready, Accept and Decline on a button of the mode's own (Clear queue's
    // and Cancel's B): theirs while they are asked for, else the mode's.
    for (action, asked) in [
        (
            Action::Ready,
            Asked {
                request: false,
                ready: true,
            },
        ),
        (
            Action::AcceptCall,
            Asked {
                request: true,
                ready: false,
            },
        ),
        (
            Action::EndCall,
            Asked {
                request: true,
                ready: false,
            },
        ),
    ] {
        for asks in [false, true] {
            tried += 1;
            let (mut world, pad) = PadWorld::sampling();
            let mut map = like.pads();
            map.bindings.insert(action, alone(GamepadButton::East));
            world
                .0
                .insert_resource(map)
                .insert_resource(if asks { asked } else { Asked::default() })
                .insert_resource(like.mod_pads(&inputs.0))
                .insert_resource(like.mod_keys(&inputs.0))
                .insert_resource(CombatModeIds(ids.0.clone()))
                .insert_resource(ActiveCombatModes(vec![MODE.into()]))
                .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
            let (mut own, mut theirs) = (false, false);
            for down in [true, false] {
                world.button(pad, GamepadButton::East, down);
                theirs |= world.actions().pressed(action);
                own |= !world.0.world().resource::<ModActions>().pressed.is_empty();
                world.wait(60.0);
            }
            if (theirs, own) != (asks, !asks) {
                wrong.push(format!(
                    "{action:?} on Cancel's B, asked for {asks}: it acts {theirs}, the mode's {own}"
                ));
            }
        }
    }
    // The mode changed while a slot's button that chose is held: let go and
    // pressed anew in Jedi Academy's, it attacks.
    {
        tried += 1;
        let (mut world, pad) = PadWorld::sampling();
        world
            .0
            .insert_resource(like.pads())
            .insert_resource(like.mod_pads(&inputs.0))
            .insert_resource(like.mod_keys(&inputs.0))
            .insert_resource(CombatModeIds(ids.0.clone()))
            .insert_resource(ActiveCombatModes(vec![MODE.into()]))
            .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
        world.button(pad, GamepadButton::RightTrigger2, true);
        world.wait(60.0);
        world.button(pad, GamepadButton::DPadDown, true);
        world.wait(60.0);
        world.button(pad, GamepadButton::DPadDown, false);
        world
            .0
            .insert_resource(PadMap::defaults().clone())
            .insert_resource(ActiveCombatModes(Vec::new()))
            .insert_resource(ActiveModeCapabilities::default());
        world.wait(60.0);
        world.button(pad, GamepadButton::RightTrigger2, false);
        world.wait(60.0);
        world.button(pad, GamepadButton::RightTrigger2, true);
        if !world.actions().held(Action::Attack) {
            wrong.push("RT that chose in Classic does not attack in Jedi Academy".into());
        }
    }
    // The other way, a button held from Jedi Academy's into Classic does
    // nothing as it is let go, and acts pressed anew.
    {
        tried += 1;
        let (mut world, pad) = PadWorld::sampling();
        world
            .0
            .insert_resource(PadMap::defaults().clone())
            .insert_resource(like.mod_pads(&inputs.0))
            .insert_resource(like.mod_keys(&inputs.0))
            .insert_resource(CombatModeIds(ids.0.clone()))
            .insert_resource(ActiveCombatModes(Vec::new()))
            .insert_resource(ActiveModeCapabilities::default());
        world.button(pad, GamepadButton::RightTrigger2, true);
        world.wait(60.0);
        world
            .0
            .insert_resource(like.pads())
            .insert_resource(ActiveCombatModes(vec![MODE.into()]))
            .insert_resource(ActiveModeCapabilities::of(&[spec], &[0], &ids));
        world.wait(60.0);
        let mut acted = Vec::new();
        for down in [false, true, false] {
            world.button(pad, GamepadButton::RightTrigger2, down);
            acted.push(!world.0.world().resource::<ModActions>().pressed.is_empty());
            world.wait(60.0);
        }
        if acted != [false, false, true] {
            wrong.push(format!(
                "RT held into Classic, let go, pressed and let go acts {acted:?}"
            ));
        }
    }
    // The chord modifier moved to LT: every chord goes with it, the mode's own
    // too, LT's own are on LB, each acts there, and the panel names it so. Put
    // back, all is as it was.
    for of in [&settings, &like] {
        let own = |settings: &Settings| -> BTreeMap<String, Chord> {
            (settings.mod_pads(&inputs.0).entries.into_iter())
                .filter_map(|(entry, chord)| Some((entry.input_id, chord?)))
                .collect()
        };
        let swap = |button| match button {
            SHIFT => GamepadButton::LeftTrigger2,
            GamepadButton::LeftTrigger2 => SHIFT,
            other => other,
        };
        let was = own(of);
        let mut moved = of.clone();
        moved.apply("pad.modifier", "LeftTrigger2");
        let now = own(&moved);
        tried += 1;
        for (id, chord) in &was {
            let want = Chord {
                modifier: chord.modifier.map(swap),
                button: swap(chord.button),
                ..*chord
            };
            if now.get(id) != Some(&want) {
                wrong.push(format!(
                    "{id} with the modifier on LT is on {:?}, not {}",
                    now.get(id).map(|chord| chord.name()),
                    want.name()
                ));
            }
        }
        moved.apply("pad.modifier", "LeftTrigger");
        if own(&moved) != was || moved.pad_preset_name() != of.pad_preset_name() {
            wrong.push(format!(
                "the modifier put back leaves {:?}, not {:?}",
                moved.pad_preset_name(),
                of.pad_preset_name()
            ));
        }
    }
    // The D-pad does nothing held that it does not clicked.
    let vm = view(&like);
    for row in ui::screens::control_sets::acting(&vm, vm.pad_keys.clone()) {
        for key in ui::screens::key_mapping::row_keys(&row) {
            if key.contains("DPad") && key.ends_with(HOLD_SUFFIX) {
                wrong.push(format!("{} is on {key}", row.action));
            }
        }
    }
    // The Layout tab says that the D-pad steps, in it and not in Default.
    for (settings, says) in [(&like, true), (&settings, false)] {
        let vm = view(settings);
        let acting = ui::screens::control_sets::acting(&vm, vm.pad_keys.clone());
        for (button, line) in [
            ("DPadUp", "Attack/slot held: Previous choice"),
            ("DPadDown", "Attack/slot held: Next choice"),
        ] {
            let has = ui::screens::control_sets::notes(&vm, &acting, button, "LB")[0]
                .iter()
                .any(|own| own == line);
            if has != says {
                wrong.push(format!(
                    "{button}'s callout says it steps: {has}, not {says}"
                ));
            }
        }
    }
    // Switch combat mode takes its whole second, beside Switch weapons' tap.
    for (ms, want) in [
        (HOLD_MS + 60.0, "swap_weapons"),
        (MODE_HOLD_MS - 150.0, "swap_weapons"),
        (MODE_HOLD_MS + 150.0, "switch_combat_mode"),
    ] {
        tried += 1;
        let does = begins(&like, (true, GamepadButton::Select, ms), false);
        if does != [want] {
            wrong.push(format!(
                "LB with View for {ms} ms begins {does:?}, not {want}"
            ));
        }
    }
    // Default as it is stored is what the set starts with, row for row, so
    // that an edit counts as itself alone (`pad_presets`' "2 changes").
    let default = settings.preset_rows().into_iter().next();
    if default.is_none_or(|(_, rows)| rows != settings.pad_rows()) {
        wrong.push("Default's rows are not those it starts with".to_string());
    }
    check(
        wrong.is_empty(),
        format!("{tried} presses, each as the menu shows it; wrong: {wrong:?}"),
    )
}

/// Kick pressed, and the power wheel held, as play reads them.
fn kick_and_wheel(world: &PadWorld) -> (bool, bool) {
    let actions = world.actions();
    (actions.pressed(Action::Kick), actions.held(Action::Wheel))
}

/// With the default chords, RB clicked kicks and RB held opens the power
/// wheel, and neither does the other's job:
/// - Clicked (down for 100 ms): no frame holds the wheel, and Kick is
///   pressed only on the frame RB is let go, once.
/// - Held for `HOLD_MS` (200 ms): the wheel is held from then on, through
///   a long hold, and Kick is never pressed, not even as RB is let go.
///   The wheel lets go with RB.
fn rb_click_and_hold() -> Result<String, String> {
    let (mut world, pad) = PadWorld::sampling();
    let mut click = Vec::new();
    world.button(pad, RB, true);
    click.push(kick_and_wheel(&world));
    world.wait(100.0);
    click.push(kick_and_wheel(&world));
    world.button(pad, RB, false);
    click.push(kick_and_wheel(&world));
    world.wait(16.0);
    click.push(kick_and_wheel(&world));
    let mut hold = Vec::new();
    world.button(pad, RB, true);
    hold.push(kick_and_wheel(&world));
    world.wait(150.0);
    hold.push(kick_and_wheel(&world));
    world.wait(150.0);
    hold.push(kick_and_wheel(&world));
    for _ in 0..5 {
        world.wait(200.0);
        hold.push(kick_and_wheel(&world));
    }
    world.button(pad, RB, false);
    hold.push(kick_and_wheel(&world));
    world.wait(16.0);
    hold.push(kick_and_wheel(&world));
    let wanted_click = [
        (false, false),
        (false, false),
        (true, false),
        (false, false),
    ];
    let wanted_hold: Vec<(bool, bool)> = [(false, false), (false, false)]
        .into_iter()
        .chain([(false, true); 6])
        .chain([(false, false); 2])
        .collect();
    check(
        click == wanted_click && hold == wanted_hold,
        format!("(kick pressed, wheel held) clicked {click:?}; held {hold:?}"),
    )
}

/// RB let go 10 ms before `HOLD_MS` is a click (Kick, no wheel), and RB
/// held 10 ms past it is a hold (the wheel, no Kick).
fn hold_edges() -> Result<String, String> {
    edges_at(None)
}

/// RB down for a moment short of the hold time, or past it, with the hold
/// time `hold_ms` (the default's when none), as the frames of
/// `kick_and_wheel` in turn: pressed, after the wait, and let go. The
/// moment is 10 ms, or a third of the hold time when that is shorter.
fn rb_down_around(hold_ms: Option<f32>) -> [Vec<(bool, bool)>; 2] {
    let (mut world, pad) = PadWorld::sampling();
    if let Some(ms) = hold_ms {
        world.0.insert_resource(PadMap::default().with_hold_ms(ms));
    }
    let hold = hold_ms.unwrap_or(HOLD_MS);
    let margin = (hold / 3.0).min(10.0);
    let mut seen = |down_ms: f32| {
        world.button(pad, RB, true);
        let mut frames = vec![kick_and_wheel(&world)];
        world.wait(down_ms);
        frames.push(kick_and_wheel(&world));
        world.button(pad, RB, false);
        frames.push(kick_and_wheel(&world));
        world.wait(16.0);
        frames
    };
    [seen(hold - margin), seen(hold + margin)]
}

/// `hold_edges` with the hold time `hold_ms` (the default's when none).
fn edges_at(hold_ms: Option<f32>) -> Result<String, String> {
    let hold = hold_ms.unwrap_or(HOLD_MS);
    let [short, long] = rb_down_around(hold_ms);
    check(
        short == [(false, false), (false, false), (true, false)]
            && long == [(false, false), (false, true), (false, false)],
        format!(
            "hold time {hold} ms: (kick pressed, wheel held) down just short {short:?}, \
             just past {long:?}"
        ),
    )
}

/// The controller options' hold time (`PadMap::hold_ms`) moves where a
/// click ends and a hold starts, at the shortest (25 ms), a long (400 ms)
/// and the longest (500 ms) it offers. Times outside them are clamped to
/// them.
fn hold_time_setting() -> Result<String, String> {
    let mut seen = Vec::new();
    for ms in [HOLD_MS_LEAST, 400.0, HOLD_MS_MOST] {
        seen.push(edges_at(Some(ms))?);
    }
    let clamped = (
        PadMap::default().with_hold_ms(1.0).hold_ms(),
        PadMap::default().with_hold_ms(9000.0).hold_ms(),
    );
    check(
        clamped == (HOLD_MS_LEAST, HOLD_MS_MOST),
        format!("{}; 1 ms and 9000 ms clamp to {clamped:?}", seen.join("; ")),
    )
}

/// In the rebind popup, a button held for the controller options' hold time
/// (400 ms here) is sent as held then, not at the default's 200 ms.
fn menu_hold_time_setting() -> Result<String, String> {
    use ui::screens::key_mapping::HELD_RAW;
    let (mut world, pad) = PadWorld::screens();
    world
        .0
        .insert_resource(PadMap::default().with_hold_ms(400.0));
    let held = |raw: &[String]| raw.iter().filter(|key| key.starts_with(HELD_RAW)).count();
    world.button(pad, RB, true);
    let at_300 = world.screen_raw((0.3 / SCREEN_FRAME) as usize);
    let by_420 = world.screen_raw((0.12 / SCREEN_FRAME) as usize + 1);
    world.button(pad, RB, false);
    check(
        held(&at_300) == 0 && held(&by_420) == 1,
        format!("held sent by 300 ms {at_300:?}, by 420 ms {by_420:?}"),
    )
}

/// A chord a player made held with no click beside it (Jump on A held):
/// A does nothing until it has been down for `HOLD_MS`, then Jump is
/// pressed on that one frame and held until A is let go. A clicked does
/// nothing at all. B, a click with no hold beside it, crouches on the
/// frame it goes down, as before.
fn hold_only_chord() -> Result<String, String> {
    use GamepadButton::{East, South};
    let (mut world, pad) = PadWorld::sampling();
    world
        .0
        .insert_resource(PadMap::with([(Action::Jump, Chord::named("South:Hold"))]));
    let jump = |world: &PadWorld| {
        let actions = world.actions();
        (actions.pressed(Action::Jump), actions.held(Action::Jump))
    };
    let mut held = Vec::new();
    world.button(pad, South, true);
    held.push(jump(&world));
    world.wait(HOLD_MS);
    held.push(jump(&world));
    world.wait(16.0);
    held.push(jump(&world));
    world.button(pad, South, false);
    held.push(jump(&world));
    let mut clicked = Vec::new();
    world.button(pad, South, true);
    clicked.push(jump(&world));
    world.wait(100.0);
    clicked.push(jump(&world));
    world.button(pad, South, false);
    clicked.push(jump(&world));
    world.button(pad, East, true);
    let crouch = world.actions().held(Action::Crouch);
    world.button(pad, East, false);
    check(
        held == [(false, false), (true, true), (false, true), (false, false)]
            && clicked == [(false, false); 3]
            && crouch,
        format!(
            "(jump pressed, held) A held {held:?}, A clicked {clicked:?}; B crouches at once {crouch}"
        ),
    )
}

/// LB with A clicked uses the first bar slot, and LB with A held (a chord a
/// player made, on the second slot) uses the second. The click acts as A is
/// let go, the hold once A has been down for `HOLD_MS`, and neither acts
/// for the other. Block, on LB alone, stays held through both, as through
/// every LB chord.
fn lb_chord_click_and_hold() -> Result<String, String> {
    use GamepadButton::South;
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(PadMap::with([(
        Action::Bar2,
        Chord::named("LB+South:Hold"),
    )]));
    let read = |world: &PadWorld| {
        let actions = world.actions();
        (
            actions.pressed(BAR[0]),
            actions.held(BAR[1]),
            actions.held(Action::Block),
        )
    };
    let mut click = Vec::new();
    world.button(pad, SHIFT, true);
    world.button(pad, South, true);
    click.push(read(&world));
    world.wait(100.0);
    click.push(read(&world));
    world.button(pad, South, false);
    click.push(read(&world));
    world.button(pad, SHIFT, false);
    let mut hold = Vec::new();
    world.button(pad, SHIFT, true);
    world.button(pad, South, true);
    hold.push(read(&world));
    world.wait(HOLD_MS);
    hold.push(read(&world));
    world.button(pad, South, false);
    hold.push(read(&world));
    world.button(pad, SHIFT, false);
    check(
        click
            == [
                (false, false, true),
                (false, false, true),
                (true, false, true),
            ]
            && hold
                == [
                    (false, false, true),
                    (false, true, true),
                    (false, false, true),
                ],
        format!("(slot 1 pressed, slot 2 held, block held) clicked {click:?}; held {hold:?}"),
    )
}

/// The default clicks with no hold on their buttons act on the frame their
/// button goes down, with no wait: A jumps, the right stick's click locks
/// on, and the right trigger attacks. Holding RB for the wheel
/// meanwhile does not hold them back, and they do not stop the wheel.
fn clicks_not_delayed() -> Result<String, String> {
    use GamepadButton::{RightThumb, RightTrigger2, South};
    let (mut world, pad) = PadWorld::sampling();
    let mut seen = Vec::new();
    for button in [South, RightThumb, RightTrigger2] {
        world.button(pad, button, true);
        let actions = world.actions();
        seen.push([
            actions.pressed(Action::Jump),
            actions.pressed(Action::LockOn),
            actions.held(Action::Attack),
        ]);
        world.button(pad, button, false);
    }
    world.button(pad, RB, true);
    world.wait(HOLD_MS);
    world.button(pad, South, true);
    let both = (
        world.actions().pressed(Action::Jump),
        kick_and_wheel(&world),
    );
    world.button(pad, South, false);
    world.button(pad, RB, false);
    check(
        seen == [
            [true, false, false],
            [false, true, false],
            [false, false, true],
        ] && both == (true, (false, true)),
        format!(
            "(jump, lock-on, attack) on A, the stick's click, RT {seen:?}; A with RB held: \
             (jump, (kick, wheel)) {both:?}"
        ),
    )
}

/// The screens hear a pad button held for `HOLD_MS` once as held
/// (`Held:Pad:`), and not again however long it stays down. A click is
/// never heard as held, and a second hold is heard again.
fn menu_hold_sent_once() -> Result<String, String> {
    use ui::screens::key_mapping::HELD_RAW;
    let (mut world, pad) = PadWorld::screens();
    let held = |raw: &[String]| raw.iter().filter(|key| key.starts_with(HELD_RAW)).count();
    world.button(pad, RB, true);
    let frames = (HOLD_MS / 1000.0 / SCREEN_FRAME) as usize + 2;
    let first = world.screen_raw(frames);
    let later = world.screen_raw(60);
    world.button(pad, RB, false);
    world.screen_raw(1);
    world.button(pad, RB, true);
    let click = world.screen_raw(5);
    world.button(pad, RB, false);
    world.screen_raw(1);
    world.button(pad, RB, true);
    let again = world.screen_raw(frames);
    world.button(pad, RB, false);
    check(
        held(&first) == 1
            && first.contains(&format!("{HELD_RAW}Pad:RightTrigger"))
            && held(&later) == 0
            && held(&click) == 0
            && held(&again) == 1,
        format!(
            "held sent: first hold {first:?}, later {later:?}, click {click:?}, again {again:?}"
        ),
    )
}

/// The chord modifier (LB) is only ever a held button, with no click or
/// hold timing of its own. Block, on LB alone, is held from the frame LB
/// goes down, stays held through a long hold, and lets go with LB. No other
/// action acts meanwhile, and nothing acts as LB is let go. A file that
/// asks for LB held for Block (`LeftTrigger:Hold`) behaves just the same:
/// the hold is dropped from the modifier.
fn modifier_only_held() -> Result<String, String> {
    let watch = |map: Option<PadMap>| {
        let (mut world, pad) = PadWorld::sampling();
        if let Some(map) = map {
            world.0.insert_resource(map);
        }
        let read = |world: &PadWorld| {
            let actions = world.actions();
            let others = ACTIONS_WATCHED
                .iter()
                .any(|action| actions.pressed(*action) || actions.held(*action));
            (actions.held(Action::Block), others)
        };
        let mut frames = Vec::new();
        world.button(pad, SHIFT, true);
        frames.push(read(&world));
        for _ in 0..5 {
            world.wait(200.0);
            frames.push(read(&world));
        }
        world.button(pad, SHIFT, false);
        frames.push(read(&world));
        world.wait(16.0);
        frames.push(read(&world));
        frames
    };
    let plain = watch(None);
    let asked_held = watch(Some(PadMap::with([(
        Action::Block,
        Chord::named("LeftTrigger:Hold"),
    )])));
    let wanted: Vec<(bool, bool)> = [(true, false); 6]
        .into_iter()
        .chain([(false, false); 2])
        .collect();
    check(
        plain == wanted && asked_held == wanted,
        format!(
            "(block held, another acted) default {plain:?}; Block saved as LB held {asked_held:?}"
        ),
    )
}

/// The actions that a press of LB alone must not set off.
const ACTIONS_WATCHED: [Action; 6] = [
    Action::LockOn,
    Action::Wheel,
    Action::SaberStyle,
    Action::Kick,
    Action::Orbit,
    Action::Attack,
];

/// The defaults before key layout 16 (Wheel-first's chords) act as
/// they did then. RB opens the power wheel as it goes down, with no wait for
/// a hold, and keeps it open while held. The right stick's click locks on
/// as it goes down. LB with the D-pad's left is a click and a hold
/// (`Chord::held`): held for `HOLD_MS` it orbits until let go, and changes
/// no style; clicked it changes the style as it is let go, and orbits
/// nothing.
fn wheel_first() -> Result<String, String> {
    use GamepadButton::{DPadLeft, RightThumb};
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(PadMap::with([
        (Action::LockOn, Chord::named("RightThumb")),
        (Action::Wheel, Chord::named("RightTrigger")),
        (Action::SaberStyle, Chord::named("LB+DPadLeft")),
        (Action::Orbit, Chord::named("LB+DPadLeft:Hold")),
    ]));
    let read = |world: &PadWorld| {
        let actions = world.actions();
        (
            actions.held(Action::Wheel),
            actions.pressed(Action::LockOn),
            actions.held(Action::Orbit),
            actions.pressed(Action::SaberStyle),
        )
    };
    let mut wheel = Vec::new();
    world.button(pad, RB, true);
    wheel.push(read(&world));
    world.wait(HOLD_MS + 100.0);
    wheel.push(read(&world));
    world.button(pad, RB, false);
    wheel.push(read(&world));
    world.button(pad, RightThumb, true);
    let lock = read(&world);
    world.button(pad, RightThumb, false);
    world.button(pad, SHIFT, true);
    let mut held = Vec::new();
    world.button(pad, DPadLeft, true);
    held.push(read(&world));
    world.wait(HOLD_MS + 50.0);
    held.push(read(&world));
    world.wait(200.0);
    held.push(read(&world));
    world.button(pad, DPadLeft, false);
    held.push(read(&world));
    let mut clicked = Vec::new();
    world.button(pad, DPadLeft, true);
    clicked.push(read(&world));
    world.wait(100.0);
    world.button(pad, DPadLeft, false);
    clicked.push(read(&world));
    world.button(pad, SHIFT, false);
    check(
        wheel
            == [
                (true, false, false, false),
                (true, false, false, false),
                (false, false, false, false),
            ]
            && lock == (false, true, false, false)
            && held
                == [
                    (false, false, false, false),
                    (false, false, true, false),
                    (false, false, true, false),
                    (false, false, false, false),
                ]
            && clicked == [(false, false, false, false), (false, false, false, true)],
        format!(
            "(wheel held, lock-on pressed, orbit held, style pressed) RB {wheel:?}, RS \
             {lock:?}, LB with the D-pad's left held {held:?}, clicked {clicked:?}"
        ),
    )
}

/// What one frame of `lock_on_keeps_block` saw: Block held, Lock-On pressed.
fn block_and_lock(world: &PadWorld) -> (bool, bool) {
    let actions = world.actions();
    (actions.held(Action::Block), actions.pressed(Action::LockOn))
}

/// A player blocking (the action on the chord modifier alone held) locks
/// on with Lock-On's chord, flicks the right stick to switch the lock, and
/// locks off with the chord again. Every frame from the block's press to
/// the modifier let go is returned: Block held and Lock-On pressed, with
/// the frames where Lock-On was pressed counted.
fn lock_while_blocking(
    map: PadMap,
    modifier: GamepadButton,
    lock: Chord,
) -> (Vec<(bool, bool)>, usize) {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map);
    let mut frames = Vec::new();
    world.button(pad, modifier, true);
    frames.push(block_and_lock(&world));
    let press = |world: &mut PadWorld, frames: &mut Vec<(bool, bool)>| {
        world.button(pad, lock.button, true);
        frames.push(block_and_lock(world));
        world.wait(if lock.held { HOLD_MS + 50.0 } else { 80.0 });
        frames.push(block_and_lock(world));
        world.wait(16.0);
        frames.push(block_and_lock(world));
        world.button(pad, lock.button, false);
        frames.push(block_and_lock(world));
        world.wait(16.0);
        frames.push(block_and_lock(world));
    };
    press(&mut world, &mut frames);
    // The switch of the lock: a flick of the right stick.
    world.axis(pad, GamepadAxis::RightStickX, 1.0);
    frames.push(block_and_lock(&world));
    world.axis(pad, GamepadAxis::RightStickX, 0.0);
    frames.push(block_and_lock(&world));
    press(&mut world, &mut frames);
    let locks = frames.iter().filter(|(_, lock)| *lock).count();
    world.button(pad, modifier, false);
    (frames, locks)
}

/// Lock-On never lets go of the block (`KEEPS_MODIFIER`), however the
/// player has bound them: a blocking player who locks on, flicks the
/// stick to switch and locks off has Block held on every frame, and locks
/// on and off once each. The bindings, keyed on the actions and the
/// chord modifier, not on buttons:
/// - Lock-On on LB with the D-pad's left clicked, the
///   orbit on its hold.
/// - Lock-On moved to LB with Y, with the D-pad's down, with the right
///   stick's click (each first freed of its own action), and to LB with Y
///   held.
/// - Lock-On sharing its chord with another action: LB with Y left on the
///   fourth bar slot too, and LB with the right stick's click left on End
///   call (`SHARED`).
/// - The chord modifier moved to the left trigger with Block on it, and
///   Lock-On on the left trigger with Y.
/// - Lock-On on a plain button (the D-pad's down, Security taken off LB
///   with it): it comes through the block (`THROUGH_BLOCK`), LB with its
///   button being free, and locks on and off with the block kept.
/// - Block moved off the modifier (to the D-pad's up): nothing to keep;
///   Lock-On still locks on and off with LB held.
fn lock_on_keeps_block() -> Result<String, String> {
    use GamepadButton::{DPadDown, DPadUp, LeftTrigger2, North};
    let named = |name: &str| Chord::named(name).expect("a chord's name");
    let lb_y = named("LB+North");
    let cases: Vec<(&str, PadMap, GamepadButton, Chord, usize)> = vec![
        (
            "lock-on on LB + D-pad left",
            PadMap::with([
                (Action::LockOn, Chord::named("LB+DPadLeft")),
                (Action::Wheel, Chord::named("RightTrigger")),
                (Action::Orbit, Chord::named("LB+DPadLeft:Hold")),
            ]),
            SHIFT,
            named("LB+DPadLeft"),
            2,
        ),
        (
            "LB + Y",
            PadMap::with([(Action::LockOn, Some(lb_y)), (Action::Bar4, None)]),
            SHIFT,
            lb_y,
            2,
        ),
        (
            "LB + D-pad down",
            PadMap::with([
                (Action::LockOn, Chord::named("LB+DPadDown")),
                (Action::Security, None),
            ]),
            SHIFT,
            named("LB+DPadDown"),
            2,
        ),
        (
            "LB + R3",
            PadMap::with([
                (Action::LockOn, Chord::named("LB+RightThumb")),
                (Action::Follow, None),
            ]),
            SHIFT,
            named("LB+RightThumb"),
            2,
        ),
        (
            "LB + Y held",
            PadMap::with([
                (Action::LockOn, Chord::named("LB+North:Hold")),
                (Action::Bar4, None),
            ]),
            SHIFT,
            named("LB+North:Hold"),
            2,
        ),
        (
            "LB + Y shared with bar slot 4",
            PadMap::with([(Action::LockOn, Some(lb_y))]),
            SHIFT,
            lb_y,
            2,
        ),
        (
            "modifier on LT, Lock-On LT + Y",
            PadMap::with_modifier(
                LeftTrigger2,
                [
                    (Action::Block, Some(alone(LeftTrigger2))),
                    (Action::LockOn, Chord::named("LeftTrigger2+North")),
                    (Action::AltAttack, None),
                    (Action::Aim, None),
                    (Action::Solo, None),
                ],
            ),
            LeftTrigger2,
            named("LeftTrigger2+North"),
            2,
        ),
        (
            "Lock-On on the plain D-pad down",
            PadMap::with([
                (Action::LockOn, Some(alone(DPadDown))),
                (Action::Form, None),
                (Action::SwapShoulder, None),
                (Action::SwitchCombatMode, None),
            ]),
            SHIFT,
            alone(DPadDown),
            2,
        ),
    ];
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    for (name, map, modifier, lock, locks_wanted) in cases {
        let (frames, locks) = lock_while_blocking(map, modifier, lock);
        let dropped = frames.iter().filter(|(block, _)| !block).count();
        seen.push(format!(
            "{name}: {} frames, {locks} lock presses",
            frames.len()
        ));
        if dropped > 0 || locks != locks_wanted {
            wrong.push(format!(
                "{name}: block let go on {dropped} frames, {locks} lock presses \
                 (wanted {locks_wanted}): {frames:?}"
            ));
        }
    }
    // Block moved off the modifier, to the D-pad's up: LB held with Y
    // locks on and off, and the D-pad's up held blocks throughout.
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(PadMap::with([
        (Action::Block, Some(alone(DPadUp))),
        (Action::NextFeat, None),
        (Action::SaberStyle, None),
        (Action::LockOn, Some(lb_y)),
        (Action::Bar4, None),
    ]));
    let mut off = Vec::new();
    world.button(pad, DPadUp, true);
    world.button(pad, SHIFT, true);
    for _ in 0..2 {
        world.button(pad, North, true);
        off.push(block_and_lock(&world));
        world.wait(80.0);
        world.button(pad, North, false);
        off.push(block_and_lock(&world));
    }
    world.button(pad, SHIFT, false);
    off.push(block_and_lock(&world));
    if off
        != [
            (true, true),
            (true, false),
            (true, true),
            (true, false),
            (true, false),
        ]
    {
        wrong.push(format!("block off the modifier: {off:?}"));
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// Every chord of the chord modifier keeps the block, in each of the
/// built-in presets (`settings::PAD_PRESETS`) where LB blocks (LT Block's LB holds no
/// block, so none is kept there): bar slots, Switch weapons,
/// Security, Solo, Form, Follow, the saber style, looking around, Quick
/// save, Ready, the kick, the feat attack and the rest, but a join
/// request's answers, on Ready's and Quick save's chords, which act only
/// while one asks (`moments_give_way`). For each, LB is
/// held, the chord's button pressed, held (for the hold time and more, for
/// a held chord), let go, and a frame passes: the chord's action goes off
/// (the feat attack's chord on the attack's button asks for the feat
/// attack under the block, `Actions::feat_under_block`) and Block is held
/// on every frame. Then the same with LB let go while the chord's button
/// is still down: no block from then on, the button let go too.
fn every_chord_keeps_block() -> Result<String, String> {
    let mut seen = 0;
    let mut wrong = Vec::new();
    for (preset, bindings) in crate::settings::PAD_PRESETS {
        let map = PadMap::with(
            bindings
                .iter()
                .map(|(name, chord)| {
                    let action = crate::settings::ACTIONS
                        .iter()
                        .find(|(_, setting, ..)| setting == name)
                        .map(|(action, ..)| *action);
                    (action, Chord::named(chord))
                })
                .filter_map(|(action, chord)| Some((action?, chord))),
        );
        let chords: Vec<(Action, Chord)> = map
            .played()
            .filter(|(_, chord)| chord.modifier.is_some() && chord.modifier == map.modifier())
            .filter(|(action, _)| !ANSWERS.contains(action))
            .map(|(action, chord)| (*action, *chord))
            .collect();
        // LT Block's LB blocks not: its chords keep no block there.
        let on_lb = map
            .modifier()
            .is_some_and(|modifier| map.chord(Action::Block) == Some(alone(modifier)));
        for (action, chord) in chords {
            seen += 1;
            let ms = if chord.held && long_hold_ms(action).is_some() {
                LONG_HOLD_MS + 50.0
            } else if chord.held {
                HOLD_MS + 50.0
            } else {
                80.0
            };
            // Ready acts on a chord it shares while a ready check waits.
            let asked = Asked {
                request: false,
                ready: action == Action::Ready,
            };
            let acted = |world: &PadWorld| {
                let actions = world.actions();
                actions.pressed(action) || actions.held(action) || actions.feat_under_block
            };
            let (mut world, pad) = PadWorld::sampling();
            world.0.insert_resource(map.clone()).insert_resource(asked);
            world.button(pad, SHIFT, true);
            let mut blocks = vec![world.actions().held(Action::Block)];
            let mut went = false;
            world.button(pad, chord.button, true);
            went |= acted(&world);
            blocks.push(world.actions().held(Action::Block));
            world.wait(ms);
            went |= acted(&world);
            blocks.push(world.actions().held(Action::Block));
            world.button(pad, chord.button, false);
            went |= acted(&world);
            blocks.push(world.actions().held(Action::Block));
            world.wait(16.0);
            blocks.push(world.actions().held(Action::Block));
            // LB let go while the chord's button is down.
            let (mut world, pad) = PadWorld::sampling();
            world.0.insert_resource(map.clone()).insert_resource(asked);
            world.button(pad, SHIFT, true);
            world.button(pad, chord.button, true);
            world.wait(ms);
            world.button(pad, SHIFT, false);
            let mut gone = vec![world.actions().held(Action::Block)];
            world.button(pad, chord.button, false);
            gone.push(world.actions().held(Action::Block));
            world.wait(16.0);
            gone.push(world.actions().held(Action::Block));
            if !went || blocks.iter().any(|held| *held != on_lb) || gone.iter().any(|held| *held) {
                wrong.push(format!(
                    "{preset}: {action:?} on {}: acted {went}, block {blocks:?}, LB let go \
                     {gone:?}",
                    chord.name()
                ));
            }
        }
    }
    check(
        seen > crate::settings::PAD_PRESETS.len() * 10 && wrong.is_empty(),
        format!("{seen} LB chords in the presets; wrong {wrong:?}"),
    )
}

/// Block held, the power wheel held, Lock-On pressed: one frame's reading.
fn block_wheel_lock(world: &PadWorld) -> (bool, bool, bool) {
    let actions = world.actions();
    (
        actions.held(Action::Block),
        actions.held(Action::Wheel),
        actions.pressed(Action::LockOn),
    )
}

/// With LB held, `button` held for the hold time and more, then let go,
/// then LB let go: (block, wheel, lock-on) on each frame.
fn wheel_under(map: PadMap, button: GamepadButton) -> Vec<(bool, bool, bool)> {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map);
    let mut frames = Vec::new();
    world.button(pad, SHIFT, true);
    frames.push(block_wheel_lock(&world));
    world.button(pad, button, true);
    frames.push(block_wheel_lock(&world));
    world.wait(HOLD_MS + 50.0);
    frames.push(block_wheel_lock(&world));
    world.wait(300.0);
    frames.push(block_wheel_lock(&world));
    world.button(pad, button, false);
    frames.push(block_wheel_lock(&world));
    world.wait(16.0);
    frames.push(block_wheel_lock(&world));
    world.button(pad, SHIFT, false);
    frames.push(block_wheel_lock(&world));
    frames
}

/// The power wheel's hold comes through the block (`THROUGH_BLOCK`): with
/// LB held, a hold of the wheel's button opens it, the block stays held
/// all the while and after the wheel closes, and nothing locks on:
/// - Default: LB with RB held is the action bar's second set (`SECOND_SET`),
///   so no wheel opens; the block is kept.
/// - Second set unbound: RB held, and RB held with Saber style on RB's
///   click, open it.
/// - The wheel moved to Y held: LB with Y held opens it, and LB with Y
///   clicked is still bar slot 4 (now as Y is let go, since the hold
///   shares its buttons), with the block kept, as through every LB chord.
/// - LB with RB held bound to another action (Solo): that action wins, no
///   wheel.
/// - Wheel-first's clicked wheel (RB clicked): nothing comes through.
fn wheel_through_block() -> Result<String, String> {
    use GamepadButton::North;
    let opened = vec![
        (true, false, false),
        (true, false, false),
        (true, true, false),
        (true, true, false),
        (true, false, false),
        (true, false, false),
        (false, false, false),
    ];
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    let mut expect_frames =
        |name: &str, frames: Vec<(bool, bool, bool)>, wanted: &[(bool, bool, bool)]| {
            seen.push(format!("{name}: {frames:?}"));
            if frames != wanted {
                wrong.push(name.to_string());
            }
        };
    // The block held all the while, and no wheel.
    let kept = vec![(true, false, false); 6]
        .into_iter()
        .chain([(false, false, false)])
        .collect::<Vec<_>>();
    // LB with RB held is the action bar's second set by default: no wheel.
    expect_frames("default", wheel_under(PadMap::default(), RB), &kept);
    let no_set = || (Action::SecondSet, None);
    expect_frames(
        "Second set unbound",
        wheel_under(PadMap::with([no_set()]), RB),
        &opened,
    );
    expect_frames(
        "saber style on RB clicked, Second set unbound",
        wheel_under(
            PadMap::with([
                (Action::LockOn, Chord::named("RightThumb")),
                (Action::SaberStyle, Chord::named("RightTrigger")),
                no_set(),
            ]),
            RB,
        ),
        &opened,
    );
    let on_y = || {
        PadMap::with([
            (Action::Wheel, Chord::named("North:Hold")),
            (Action::Leader, None),
        ])
    };
    expect_frames("wheel on Y held", wheel_under(on_y(), North), &opened);
    // Solo on LB with RB held: Solo, not the wheel, with the block kept.
    let solo = wheel_under(
        PadMap::with([(Action::Solo, Chord::named("LB+RightTrigger:Hold"))]),
        RB,
    );
    expect_frames(
        "LB + RB held bound to Solo",
        solo,
        &[
            (true, false, false),
            (true, false, false),
            (true, false, false),
            (true, false, false),
            (true, false, false),
            (true, false, false),
            (false, false, false),
        ],
    );
    let wheel_first = PadMap::with([
        (Action::LockOn, Chord::named("RightThumb")),
        (Action::Wheel, Chord::named("RightTrigger")),
        (Action::SaberStyle, Chord::named("LB+DPadLeft")),
        (Action::Orbit, Chord::named("LB+DPadLeft:Hold")),
        (Action::Kick, Chord::named("LB+DPadRight")),
    ]);
    expect_frames("wheel-first", wheel_under(wheel_first, RB), &kept);
    // Bar slot 4 on LB with Y clicked, beside the wheel on Y held.
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(on_y());
    world.button(pad, SHIFT, true);
    world.button(pad, North, true);
    let down = (
        world.actions().held(Action::Block),
        world.actions().pressed(BAR[3]),
    );
    world.wait(80.0);
    world.button(pad, North, false);
    let up = (
        world.actions().held(Action::Block),
        world.actions().pressed(BAR[3]),
    );
    world.wait(16.0);
    let after = world.actions().held(Action::Block);
    seen.push(format!(
        "slot 4 beside the wheel on Y: down {down:?}, up {up:?}, after {after}"
    ));
    if down != (true, false) || up != (true, true) || !after {
        wrong.push("slot 4 beside the wheel on Y".into());
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// The wheel opened through the block, let go in either order, and LB and
/// RB mashed: LB let go first leaves the wheel open and drops the block;
/// RB let go first closes the wheel and keeps the block. Mashed (each
/// pressed and let go 20 times in turns, 30 ms apart), nothing is left
/// held, and the wheel never opens without a hold.
/// Second set is unbound, so that LB with RB held is the wheel's
/// (by default it is the action bar's second set, `SECOND_SET`).
fn wheel_through_orders() -> Result<String, String> {
    let (mut world, pad) = PadWorld::sampling();
    world
        .0
        .insert_resource(PadMap::with([(Action::SecondSet, None)]));
    world.button(pad, SHIFT, true);
    world.button(pad, RB, true);
    world.wait(HOLD_MS + 50.0);
    let open = block_wheel_lock(&world);
    world.button(pad, SHIFT, false);
    let lb_first = block_wheel_lock(&world);
    world.wait(100.0);
    let still = block_wheel_lock(&world);
    world.button(pad, RB, false);
    let closed = block_wheel_lock(&world);
    world.wait(16.0);
    world.button(pad, SHIFT, true);
    world.button(pad, RB, true);
    world.wait(HOLD_MS + 50.0);
    world.button(pad, RB, false);
    let rb_first = block_wheel_lock(&world);
    world.wait(100.0);
    let kept = block_wheel_lock(&world);
    world.button(pad, SHIFT, false);
    world.wait(16.0);
    let mut wheel_seen = false;
    for turn in 0..40 {
        let (button, down) = if turn % 2 == 0 {
            (SHIFT, turn % 4 == 0)
        } else {
            (RB, turn % 4 == 1)
        };
        world.button(pad, button, down);
        world.wait(30.0);
        wheel_seen |= world.actions().held(Action::Wheel);
    }
    world.button(pad, SHIFT, false);
    world.button(pad, RB, false);
    world.wait(16.0);
    let rest = block_wheel_lock(&world);
    check(
        open == (true, true, false)
            && lb_first == (false, true, false)
            && still == (false, true, false)
            && closed == (false, false, false)
            && rb_first == (true, false, false)
            && kept == (true, false, false)
            && !wheel_seen
            && rest == (false, false, false),
        format!(
            "(block, wheel, lock-on) open {open:?}, LB let go first {lb_first:?} then {still:?}, \
             RB let go {closed:?}; RB let go first {rb_first:?} then {kept:?}; mashed: wheel \
             seen {wheel_seen}, after {rest:?}"
        ),
    )
}

/// Kick on LB with RB clicked (Quick Saber Style Swap's, and the default
/// of layouts 17 and 18): with LB held, a
/// tap of RB kicks as RB is let go, for one frame, once; the wheel never
/// opens and nothing locks on. The block is kept held through the kick
/// (`KEEPS_MODIFIER`): the sim plays the kick and blocks again after it. A hold of RB is the
/// action bar's second set (`SECOND_SET`): no wheel, no kick, the block kept. RB alone locks on there
/// (tap) and opens the wheel (hold). LB with the D-pad's right is Follow
/// there and kicks nothing. Wheel-first keeps Kick on LB with the D-pad's right, and
/// LB with RB there does nothing. A player's own chord on LB with RB
/// clicked (Solo) wins over Kick moved elsewhere. Each case is a list of
/// frames: (kick pressed, kick held, block held, wheel held, lock-on
/// pressed).
fn kick_on_bumpers() -> Result<String, String> {
    use GamepadButton::DPadRight;
    let read = |world: &PadWorld| {
        let actions = world.actions();
        (
            actions.pressed(Action::Kick),
            actions.held(Action::Kick),
            actions.held(Action::Block),
            actions.held(Action::Wheel),
            actions.pressed(Action::LockOn),
        )
    };
    let tap = |map: PadMap, button: GamepadButton, lb: bool, ms: f32| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(map);
        let mut frames = Vec::new();
        if lb {
            world.button(pad, SHIFT, true);
        }
        world.button(pad, button, true);
        frames.push(read(&world));
        world.wait(ms);
        frames.push(read(&world));
        world.button(pad, button, false);
        frames.push(read(&world));
        world.wait(16.0);
        frames.push(read(&world));
        frames
    };
    let n = (false, false, false, false, false);
    let b = (false, false, true, false, false);
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    let mut want = |name: &str,
                    frames: Vec<(bool, bool, bool, bool, bool)>,
                    wanted: &[(bool, bool, bool, bool, bool)]| {
        seen.push(format!("{name}: {frames:?}"));
        if frames != wanted {
            wrong.push(name.to_string());
        }
    };
    want(
        "LB + RB tapped",
        tap(quick_map(), RB, true, 80.0),
        &[b, b, (true, true, true, false, false), b],
    );
    want(
        "LB + RB held",
        tap(quick_map(), RB, true, HOLD_MS + 50.0),
        &[b, b, b, b],
    );
    want(
        "RB tapped alone",
        tap(quick_map(), RB, false, 80.0),
        &[n, n, (false, false, false, false, true), n],
    );
    want(
        "LB + D-pad right",
        tap(PadMap::default(), DPadRight, true, 80.0),
        &[b, b, b, b],
    );
    let wheel_first = || {
        PadMap::with([
            (Action::LockOn, Chord::named("RightThumb")),
            (Action::Wheel, Chord::named("RightTrigger")),
            (Action::SaberStyle, Chord::named("LB+DPadLeft")),
            (Action::Orbit, Chord::named("LB+DPadLeft:Hold")),
            (Action::Kick, Chord::named("LB+DPadRight")),
        ])
    };
    want(
        "wheel-first LB + RB",
        tap(wheel_first(), RB, true, 80.0),
        &[b, b, b, b],
    );
    want(
        "wheel-first LB + D-pad right",
        tap(wheel_first(), DPadRight, true, 80.0),
        &[
            (true, true, true, false, false),
            (false, true, true, false, false),
            b,
            b,
        ],
    );
    let solo = PadMap::with([
        (Action::Kick, Chord::named("North")),
        (Action::Leader, None),
        (Action::Solo, Chord::named("LB+RightTrigger")),
    ]);
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(solo);
    world.button(pad, SHIFT, true);
    world.button(pad, RB, true);
    world.wait(80.0);
    world.button(pad, RB, false);
    let solo_seen = (
        world.actions().pressed(Action::Solo),
        world.actions().pressed(Action::Kick),
    );
    seen.push(format!("LB + RB on Solo: (solo, kick) {solo_seen:?}"));
    if solo_seen != (true, false) {
        wrong.push("LB + RB on Solo".into());
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// What one press does in `map`: `button` pressed (with LB held first when
/// `lb`), held `ms`, let go, and a frame after; each frame's actions of
/// `BRAWLER_SEEN` held or pressed, and Block held.
fn pressed_in(map: PadMap, lb: bool, button: GamepadButton, ms: f32) -> Frames {
    pressed_seen(map, false, (lb, button, ms))
}

/// `pressed_in`, with the seat watching (spectating) where `watching`.
fn pressed_seen(
    map: PadMap,
    watching: bool,
    (lb, button, ms): (bool, GamepadButton, f32),
) -> Frames {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map);
    if watching {
        world
            .0
            .insert_resource(crate::dialogue_view::Watching(Some(sim::SimId(9))));
    }
    let seen = |world: &PadWorld| {
        let actions = world.actions();
        let mut seen: Vec<&'static str> = BRAWLER_SEEN
            .iter()
            .filter(|(action, held, _)| {
                if *held {
                    actions.held(*action)
                } else {
                    actions.pressed(*action)
                }
            })
            .map(|(_, _, name)| *name)
            .collect();
        if actions.held(Action::Block) {
            seen.push("block");
        }
        seen
    };
    let mut frames = Vec::new();
    if lb {
        world.button(pad, SHIFT, true);
    }
    world.button(pad, button, true);
    frames.push(seen(&world));
    world.wait(ms);
    frames.push(seen(&world));
    world.button(pad, button, false);
    frames.push(seen(&world));
    world.wait(16.0);
    frames.push(seen(&world));
    frames
}

/// Each frame's names, as `pressed_in` gives them.
type Frames = Vec<Vec<&'static str>>;

/// The actions `default_layout` watches: each, whether it is read held
/// (else pressed), and its name in the probe's words.
const BRAWLER_SEEN: [(Action, bool, &str); 23] = [
    (Action::Kick, false, "kick"),
    (Action::Wheel, true, "wheel"),
    (Action::SecondSet, true, "set"),
    (Action::LockOn, false, "lock"),
    (Action::SaberStyle, false, "style"),
    (Action::Orbit, true, "orbit"),
    (Action::Solo, false, "solo"),
    (Action::Follow, false, "follow"),
    (Action::PreviousInteraction, false, "previous"),
    (Action::NextInteraction, false, "next"),
    (Action::Holster, false, "holster"),
    (Action::NextFeat, false, "feat"),
    (Action::SwitchWeapons, false, "switch"),
    (Action::Form, false, "form"),
    (Action::PreviousForm, false, "previous form"),
    (Action::View, false, "view"),
    (Action::SwapShoulder, false, "shoulder"),
    (Action::SwitchCombatMode, false, "mode"),
    (Action::Equipment, false, "equipment"),
    (Action::Map, false, "map"),
    (Action::Ready, false, "ready"),
    (Action::BarSetup, false, "bar setup"),
    (Action::Inventory, false, "inventory"),
];

/// The defaults (layout 21), through play's reading of the pad. A tap of
/// a button that also has a hold acts as it is let go; a button with no
/// hold acts as it goes down.
/// - RB tapped kicks (as it is let go); RB held opens the power wheel and
///   does not kick.
/// - With LB held (blocking): RB tapped kicks too, through the block; RB
///   held is the action bar's second set (`SECOND_SET`), no wheel, the
///   block kept held as through every LB chord.
/// - The right stick's click locks on, with LB held too (Lock-On comes
///   through, LB with it being free with any weapon), the block kept.
/// - The D-pad's up tapped is Next feat and held changes the saber style;
///   its down tapped switches weapons and held puts the weapon away.
///   LB with the up tapped is View and held Free look; the down does
///   Swap shoulder; LB with the left is
///   the previous Form and with the right the next; all keep the block.
/// - LB with the left stick's click is Solo. Select tapped is Equipment
///   and held the map (no Inventory); LB with Select tapped is the action
///   bar's setup (Ready while a check waits) and long held Switch combat mode.
/// - A player's own chord on LB with RB clicked (Solo) wins: Solo, the
///   block kept.
fn default_layout() -> Result<String, String> {
    use GamepadButton::{DPadDown, DPadLeft, DPadRight, DPadUp, LeftThumb, RightThumb, Select};
    let tap = 80.0;
    let hold = HOLD_MS + 50.0;
    let alone = |button, ms| pressed_in(PadMap::default(), false, button, ms);
    let with_lb = |button, ms| pressed_in(PadMap::default(), true, button, ms);
    let tapped = |name: &'static str| vec![vec![], vec![], vec![name], vec![]];
    let held = |name: &'static str| vec![vec![], vec![name], vec![], vec![]];
    let lb_tapped = |name: &'static str| {
        vec![
            vec!["block"],
            vec!["block"],
            vec![name, "block"],
            vec!["block"],
        ]
    };
    let lb_held = |name: &'static str| {
        vec![
            vec!["block"],
            vec![name, "block"],
            vec!["block"],
            vec!["block"],
        ]
    };
    let cases: Vec<(&str, Frames, Frames)> = vec![
        ("RB tapped", alone(RB, tap), tapped("kick")),
        (
            "RB held",
            alone(RB, hold),
            vec![vec![], vec!["wheel"], vec![], vec![]],
        ),
        ("LB + RB tapped", with_lb(RB, tap), lb_tapped("kick")),
        ("LB + RB held", with_lb(RB, hold), lb_held("set")),
        (
            "R3",
            alone(RightThumb, tap),
            vec![vec!["lock"], vec![], vec![], vec![]],
        ),
        (
            "LB + R3",
            with_lb(RightThumb, tap),
            vec![
                vec!["lock", "block"],
                vec!["block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        ("D-pad up tapped", alone(DPadUp, tap), tapped("feat")),
        ("D-pad up held", alone(DPadUp, hold), held("style")),
        ("D-pad down tapped", alone(DPadDown, tap), tapped("switch")),
        ("D-pad down held", alone(DPadDown, hold), held("holster")),
        (
            "LB + D-pad up tapped",
            with_lb(DPadUp, tap),
            lb_tapped("view"),
        ),
        (
            "LB + D-pad up held",
            with_lb(DPadUp, hold),
            lb_held("orbit"),
        ),
        (
            "LB + D-pad down",
            with_lb(DPadDown, tap),
            vec![
                vec!["shoulder", "block"],
                vec!["block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "LB + L3",
            with_lb(LeftThumb, tap),
            vec![
                vec!["solo", "block"],
                vec!["block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        ("Select tapped", alone(Select, tap), tapped("equipment")),
        ("Select held", alone(Select, hold), held("map")),
        (
            "LB + Select tapped",
            with_lb(Select, tap),
            lb_tapped("bar setup"),
        ),
        // Its long hold's whole second; let go before then, the click's.
        (
            "LB + Select held",
            with_lb(Select, MODE_HOLD_MS + 50.0),
            lb_held("mode"),
        ),
        (
            "LB + Select held a little",
            with_lb(Select, hold),
            lb_tapped("bar setup"),
        ),
        (
            "LB + D-pad left",
            with_lb(DPadLeft, tap),
            vec![
                vec!["previous form", "block"],
                vec!["block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "LB + D-pad right",
            with_lb(DPadRight, tap),
            vec![
                vec!["form", "block"],
                vec!["block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "LB + RB tapped on Solo",
            pressed_in(
                {
                    let mut map = PadMap::default();
                    map.bindings.insert(Action::Solo, shifted(RB));
                    map.bindings.remove(&Action::NextFeat);
                    map
                },
                true,
                RB,
                tap,
            ),
            lb_tapped("solo"),
        ),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(_, seen, wanted)| seen != wanted)
        .map(|(name, seen, wanted)| format!("{name}: {seen:?}, wanted {wanted:?}"))
        .collect();
    check(
        wrong.is_empty(),
        format!("{} presses; wrong {wrong:?}", cases.len()),
    )
}
/// LB with Select by default: the action bar's setup on a tap, let go at any
/// time before the mode's hold; while a ready check waits, Ready in its place,
/// and while a join request asks, Accept; the mode's hold as ever, but for a
/// join request. Each apart from the other, both act.
fn ready_over_setup() -> Result<String, String> {
    // Moved onto Crouch's button.
    let moved = |action: Action, asked: Asked| {
        let (mut world, pad) = PadWorld::sampling();
        let mut map = PadMap::defaults().clone();
        map.bindings.insert(action, alone(GamepadButton::East));
        world.0.insert_resource(map).insert_resource(asked);
        world.button(pad, GamepadButton::East, true);
        let mut began = world.actions().pressed;
        world.wait(60.0);
        world.button(pad, GamepadButton::East, false);
        began |= world.actions().pressed;
        [(action, "it"), (Action::Crouch, "crouch")]
            .into_iter()
            .filter(|(action, _)| began & bit(*action) != 0)
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
    };
    let seen = |asked: Asked, ms: f32, apart: bool| {
        let (mut world, pad) = PadWorld::sampling();
        let mut map = PadMap::defaults().clone();
        if apart {
            map.bindings
                .insert(Action::Ready, alone(GamepadButton::Select));
        }
        world.0.insert_resource(map).insert_resource(asked);
        let mut began = 0;
        if !apart {
            world.button(pad, SHIFT, true);
        }
        world.button(pad, GamepadButton::Select, true);
        began |= world.actions().pressed;
        for _ in 0..4 {
            world.wait(ms / 4.0);
            began |= world.actions().pressed;
        }
        world.button(pad, GamepadButton::Select, false);
        began |= world.actions().pressed;
        [
            (Action::BarSetup, "setup"),
            (Action::Ready, "ready"),
            (Action::AcceptCall, "accept"),
            (Action::SwitchCombatMode, "mode"),
        ]
        .into_iter()
        .filter(|(action, _)| began & bit(*action) != 0)
        .map(|(_, name)| name)
        .collect::<Vec<_>>()
    };
    let of = |request: bool, ready: bool| Asked { request, ready };
    let (tap, late, long) = (80.0, MODE_HOLD_MS - 150.0, MODE_HOLD_MS + 60.0);
    let cases = [
        ("a tap", seen(of(false, false), tap, false), vec!["setup"]),
        (
            "let go late",
            seen(of(false, false), late, false),
            vec!["setup"],
        ),
        ("held", seen(of(false, false), long, false), vec!["mode"]),
        (
            "a check, a tap",
            seen(of(false, true), tap, false),
            vec!["ready"],
        ),
        (
            "a check, late",
            seen(of(false, true), late, false),
            vec!["ready"],
        ),
        (
            "a check, held",
            seen(of(false, true), long, false),
            vec!["mode"],
        ),
        (
            "a request",
            seen(of(true, false), tap, false),
            vec!["accept"],
        ),
        ("both", seen(of(true, true), tap, false), vec!["accept"]),
        // Select has the map on its hold, so a tap acts let go.
        (
            "Ready on Select, a check",
            seen(of(false, true), tap, true),
            vec!["ready"],
        ),
        (
            "Ready on Crouch's",
            moved(Action::Ready, of(false, false)),
            vec!["crouch"],
        ),
        (
            "it, a check",
            moved(Action::Ready, of(false, true)),
            vec!["it"],
        ),
        (
            "Accept on Crouch's",
            moved(Action::AcceptCall, of(false, false)),
            vec!["crouch"],
        ),
        (
            "it, a request",
            moved(Action::AcceptCall, of(true, false)),
            vec!["it"],
        ),
        (
            "Decline on Crouch's",
            moved(Action::EndCall, of(false, false)),
            vec!["crouch"],
        ),
        (
            "it, a request",
            moved(Action::EndCall, of(true, false)),
            vec!["it"],
        ),
        (
            "it, a check alone",
            moved(Action::EndCall, of(false, true)),
            vec!["crouch"],
        ),
    ];
    let wrong: Vec<String> = (cases.iter())
        .filter(|(_, seen, want)| seen != want)
        .map(|(name, seen, want)| format!("{name}: {seen:?}, not {want:?}"))
        .collect();
    check(
        wrong.is_empty(),
        format!("{} cases; wrong: {wrong:?}", cases.len()),
    )
}

/// The defaults of layout 18, before layout 19 moved seven chords and
/// layout 20 more
/// (`settings::MOVED_19`), with `changed` over them.
fn layout_18(changed: Vec<(Action, Option<Chord>)>) -> PadMap {
    // Layout 19's defaults first (`settings::MOVED_20`), then layout 18's.
    let old = [
        (Action::Inventory, "Select"),
        (Action::Equipment, "none"),
        (Action::Map, "none"),
        (Action::SwitchWeapons, "LB+DPadUp"),
        (Action::Form, "LB+LeftThumb"),
        // Layout 21 added Previous form, on LB with the D-pad's left.
        (Action::PreviousForm, "none"),
        (Action::NextFeat, "DPadUp"),
        (Action::Solo, "LB+LeftTrigger2"),
        (Action::View, "none"),
        (Action::SwapShoulder, "none"),
        (Action::SwitchCombatMode, "none"),
        (Action::BarSetup, "none"),
        (Action::LockOn, "RightTrigger"),
        (Action::Kick, "LB+RightTrigger"),
        (Action::SaberStyle, "RightThumb"),
        (Action::Orbit, "LB+DPadLeft"),
        (Action::Follow, "LB+RightThumb"),
        (Action::Holster, "DPadDown"),
        (Action::Security, "LB+DPadDown"),
    ];
    PadMap::with(
        old.into_iter()
            .map(|(action, chord)| (action, Chord::named(chord)))
            .chain(changed),
    )
}

/// Lock-On on RB clicked, Kick on LB with RB clicked, Saber style on the
/// right stick's click and Draw or holster on the D-pad's down over the
/// defaults: the Quick Saber Style Swap preset before layout 20 removed it.
fn quick_map() -> PadMap {
    PadMap::with([
        (Action::LockOn, Chord::named("RightTrigger")),
        (Action::Kick, Chord::named("LB+RightTrigger")),
        (Action::SaberStyle, Chord::named("RightThumb")),
        (Action::NextFeat, None),
        (Action::Holster, Chord::named("DPadDown")),
    ])
}

/// Lock-On and Swap to previous and next interaction come through the
/// block (`THROUGH_BLOCK`): with LB held, their buttons alone act and the
/// block stays held, unless LB with that button is bound to another action,
/// which then wins. Each case as `pressed_in` reads it:
/// Each over layout 18's defaults (`layout_18`), where the D-pad's left and
/// right and RB are free of the defaults' own LB chords but Kick's and the
/// orbit's (layout 19's defaults are `default_layout`'s):
/// - Layout 18: LB with RB tapped kicks (Kick's chord wins over Lock-On); LB
///   with the D-pad's left looks around (the orbit wins over the previous
///   interaction); LB with the D-pad's right, free, swaps to the next
///   interaction with the block kept, tapped or held.
/// - Kick moved to LB with the D-pad's right (LB with RB free): LB with RB
///   tapped locks on (as it is let go, the wheel's hold sharing RB) with the
///   block kept, held is the action bar's second set (no wheel); the D-pad's
///   right kicks.
/// - Follow on LB with the D-pad's right, while spectating: it wins.
/// - Next interaction bound to LB with the D-pad's right itself (its own
///   chord): it swaps with the block kept.
/// - The orbit on LB with the D-pad's left held only: the previous
///   interaction comes through on its click, as it is let go (the orbit's
///   hold sharing the buttons), the block kept; held, it looks around.
/// - Lock-On on the D-pad's down held: with Security on LB with its click,
///   that click wins (a hold coming through gives way to a click there),
///   the block kept; with Security unbound, LB with it held locks on with
///   the block kept.
///
/// And through `lock_while_blocking`: with LB with RB free, a blocking
/// player locks on with RB, flicks to switch and locks off with RB, the
/// block held every frame.
fn through_block_list() -> Result<String, String> {
    use GamepadButton::{DPadDown, DPadLeft, DPadRight};
    let tap = 80.0;
    let hold = HOLD_MS + 50.0;
    let kick_off_rb = || layout_18(Vec::from([(Action::Kick, Chord::named("LB+DPadRight"))]));
    let follow_moved = || {
        layout_18(Vec::from([
            (Action::Kick, Chord::named("RightTrigger")),
            (Action::LockOn, Chord::named("LB+RightThumb")),
            (Action::Follow, Chord::named("LB+DPadRight")),
        ]))
    };
    let lock_held = |security: Option<Chord>| {
        layout_18(Vec::from([
            (Action::LockOn, Chord::named("DPadDown:Hold")),
            (Action::Holster, None),
            (Action::Security, security),
        ]))
    };
    let kept = |first: Vec<&'static str>| {
        let mut frames = vec![first];
        frames.extend([vec!["block"], vec!["block"], vec!["block"]]);
        frames
    };
    let cases: Vec<(&str, Frames, Frames)> = vec![
        (
            "layout 18: LB + RB tapped",
            pressed_in(layout_18(Vec::new()), true, RB, tap),
            vec![
                vec!["block"],
                vec!["block"],
                vec!["kick", "block"],
                vec!["block"],
            ],
        ),
        (
            "layout 18: LB + D-pad left tapped",
            pressed_in(layout_18(Vec::new()), true, DPadLeft, tap),
            vec![
                vec!["orbit", "block"],
                vec!["orbit", "block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "layout 18: LB + D-pad right tapped",
            pressed_in(layout_18(Vec::new()), true, DPadRight, tap),
            kept(vec!["next", "block"]),
        ),
        (
            "layout 18: LB + D-pad right held",
            pressed_in(layout_18(Vec::new()), true, DPadRight, hold),
            kept(vec!["next", "block"]),
        ),
        (
            "layout 18: D-pad right alone",
            pressed_in(layout_18(Vec::new()), false, DPadRight, tap),
            vec![vec!["next"], vec![], vec![], vec![]],
        ),
        (
            "LB + RB free: LB + RB tapped",
            pressed_in(kick_off_rb(), true, RB, tap),
            vec![
                vec!["block"],
                vec!["block"],
                vec!["lock", "block"],
                vec!["block"],
            ],
        ),
        (
            "LB + RB free: LB + RB held",
            pressed_in(kick_off_rb(), true, RB, hold),
            vec![
                vec!["block"],
                vec!["set", "block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "LB + RB free: LB + D-pad right",
            pressed_in(kick_off_rb(), true, DPadRight, tap),
            vec![
                vec!["kick", "block"],
                vec!["block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "Follow on LB + D-pad right: LB + D-pad right",
            pressed_seen(follow_moved(), true, (true, DPadRight, tap)),
            vec![
                vec!["follow", "block"],
                vec!["block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "Follow on LB + D-pad right: LB + D-pad left",
            pressed_in(follow_moved(), true, DPadLeft, tap),
            vec![
                vec!["orbit", "block"],
                vec!["orbit", "block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "next on LB + D-pad right itself",
            pressed_in(
                layout_18(Vec::from([(
                    Action::NextInteraction,
                    Chord::named("LB+DPadRight"),
                )])),
                true,
                DPadRight,
                tap,
            ),
            kept(vec!["next", "block"]),
        ),
        (
            "next on LB + D-pad right itself, D-pad right alone",
            pressed_in(
                layout_18(Vec::from([(
                    Action::NextInteraction,
                    Chord::named("LB+DPadRight"),
                )])),
                false,
                DPadRight,
                tap,
            ),
            vec![vec![]; 4],
        ),
        (
            "orbit on the hold only: LB + D-pad left tapped",
            pressed_in(
                layout_18(Vec::from([(
                    Action::Orbit,
                    Chord::named("LB+DPadLeft:Hold"),
                )])),
                true,
                DPadLeft,
                tap,
            ),
            vec![
                vec!["block"],
                vec!["block"],
                vec!["previous", "block"],
                vec!["block"],
            ],
        ),
        (
            "orbit on the hold only: LB + D-pad left held",
            pressed_in(
                layout_18(Vec::from([(
                    Action::Orbit,
                    Chord::named("LB+DPadLeft:Hold"),
                )])),
                true,
                DPadLeft,
                hold,
            ),
            vec![
                vec!["block"],
                vec!["orbit", "block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
        (
            "lock-on held, Security on LB + D-pad down",
            pressed_in(lock_held(Chord::named("LB+DPadDown")), true, DPadDown, hold),
            vec![vec!["block"]; 4],
        ),
        (
            "lock-on held, LB + D-pad down free",
            pressed_in(lock_held(None), true, DPadDown, hold),
            vec![
                vec!["block"],
                vec!["lock", "block"],
                vec!["block"],
                vec!["block"],
            ],
        ),
    ];
    let mut wrong: Vec<String> = cases
        .iter()
        .filter(|(_, seen, wanted)| seen != wanted)
        .map(|(name, seen, wanted)| format!("{name}: {seen:?}, wanted {wanted:?}"))
        .collect();
    let (frames, locks) = lock_while_blocking(kick_off_rb(), SHIFT, alone(RB));
    if locks != 2 || frames.iter().any(|(block, _)| !block) {
        wrong.push(format!(
            "lock on, switch, lock off while blocking: {frames:?}"
        ));
    }
    check(
        wrong.is_empty(),
        format!(
            "{} presses and a lock while blocking; wrong {wrong:?}",
            cases.len()
        ),
    )
}

/// With LB held, `button` tapped (or held past the hold time, `held`) and
/// let go, in `map` with one mod's action on the chord `modded` (none
/// without a mod): whether Next interaction, Kick, the power wheel and
/// the mod's action went off on any frame.
fn through_beside_mod(
    map: PadMap,
    modded: Option<&str>,
    button: GamepadButton,
    held: bool,
) -> Result<(bool, bool, bool, bool), String> {
    through_beside_mod_kept(map, modded, button, held).map(|(seen, _)| seen)
}

/// A mod's action acts on each of its buttons, and with a gun on those it has
/// besides (`default_gamepad_guns`), which then do nothing else: not another of
/// the mod's actions there, nor the game's. A button held as the weapon in hand
/// changes keeps doing what it did.
fn mod_action_buttons() -> Result<String, String> {
    use GamepadButton::{North, RightThumb, RightTrigger2, South, West};
    use session::mod_hooks::{ModInputs, ResolvedModInput, ResolvedModInputKind};
    let input = |(bit, id, on, guns): (u8, &str, &str, Option<&str>)| ResolvedModInput {
        mod_id: "wing".into(),
        mod_name: "Wing".into(),
        mod_index: 0,
        input_id: id.into(),
        name: id.into(),
        setting_key: format!("modkey.wing.{id}"),
        default_key: None,
        default_gamepad: Some(on.into()),
        default_gamepad_guns: guns.map(String::from),
        kind: ResolvedModInputKind::Held { bit: 16 + bit },
    };
    let inputs = ModInputs {
        entries: [
            (0, "fire", "RT, A", Some("RS, X")),
            (1, "look", "RS", None),
            (2, "wave", "Y", None),
        ]
        .map(input)
        .to_vec(),
        ..Default::default()
    };
    let settings = crate::settings::Settings::defaults();
    let world = |gun: bool| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(settings.mod_keys(&inputs));
        world.0.insert_resource(settings.mod_pads(&inputs));
        world.0.insert_resource(GunMode(gun));
        world.wait(16.0);
        (world, pad)
    };
    let held = |world: &PadWorld| -> Vec<usize> {
        let mut held = world.0.world().resource::<ModActions>().held.clone();
        held.sort_unstable();
        held
    };
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (gun, button, want, game) in [
        (false, RightTrigger2, vec![0], Some(Action::Attack)),
        (false, South, vec![0], Some(Action::Jump)),
        (false, RightThumb, vec![1], Some(Action::LockOn)),
        (false, West, vec![], None),
        (false, North, vec![2], None),
        (true, RightTrigger2, vec![0], Some(Action::Attack)),
        (true, South, vec![0], Some(Action::Jump)),
        (true, RightThumb, vec![0], Some(Action::SaberStyle)),
        (true, West, vec![0], Some(Action::Use)),
        (true, North, vec![2], None),
    ] {
        let (mut world, pad) = world(gun);
        world.button(pad, button, true);
        let first = held(&world);
        let pressed = world.0.world().resource::<ModActions>().pressed.clone();
        let mut too = game.is_some_and(|action| world.actions().pressed(action));
        world.wait(16.0);
        let still = held(&world);
        world.button(pad, button, false);
        too |= game.is_some_and(|action| world.actions().pressed(action));
        let after = held(&world);
        let good = first == want && pressed == want && still == want && after.is_empty() && !too;
        seen.push(format!("gun {gun} {button:?}: {first:?}"));
        if !good {
            wrong.push(format!(
                "gun {gun} {button:?}: {first:?} {pressed:?} {still:?} {after:?}, the game's too {too}"
            ));
        }
    }
    for (from, want) in [(false, vec![1]), (true, vec![0])] {
        let (mut world, pad) = world(from);
        world.button(pad, RightThumb, true);
        world.0.insert_resource(GunMode(!from));
        world.wait(16.0);
        world.wait(16.0);
        if held(&world) != want {
            wrong.push(format!("held from gun {from}: {:?}", held(&world)));
        }
        world.button(pad, RightThumb, false);
        world.button(pad, RightThumb, true);
        if held(&world) == want {
            wrong.push(format!("pressed anew after gun {from}: {want:?}"));
        }
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// What `through_beside_mod` sees went off: Next interaction, Kick, the
/// power wheel and the mod's action.
type Beside = (bool, bool, bool, bool);

/// `through_beside_mod`, and whether Block was held on every frame from
/// the button's press until LB is let go.
fn through_beside_mod_kept(
    map: PadMap,
    modded: Option<&str>,
    button: GamepadButton,
    held: bool,
) -> Result<(Beside, bool), String> {
    use crate::settings::{ModKeyMap, ModPadMap, mod_pad_chord};
    use session::mod_hooks::{ResolvedModInput, ResolvedModInputKind};
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map);
    if let Some(name) = modded {
        let entry = ResolvedModInput {
            mod_id: "probe.mod".to_string(),
            mod_name: "Probe".to_string(),
            mod_index: 0,
            input_id: "go".to_string(),
            name: "Go".to_string(),
            setting_key: "modkey.probe.mod.go".to_string(),
            default_key: None,
            default_gamepad: Some(name.to_string()),
            default_gamepad_guns: None,
            kind: ResolvedModInputKind::Action {
                tag: 3,
                pause_policy: record::ActionPausePolicy::RunZeroDt,
            },
        };
        let chord = mod_pad_chord(name).ok_or_else(|| format!("{name} names no chord"))?;
        world.0.insert_resource(ModKeyMap {
            entries: vec![(entry.clone(), None)],
        });
        world.0.insert_resource(ModPadMap {
            entries: vec![(entry, Some(chord))],
            ..Default::default()
        });
    }
    let mut seen = (false, false, false, false);
    let mut kept = true;
    let mut look = |world: &PadWorld| {
        let actions = world.actions();
        kept &= actions.held(Action::Block);
        seen.0 |= actions.pressed(Action::NextInteraction);
        seen.1 |= actions.pressed(Action::Kick);
        seen.2 |= actions.held(Action::Wheel);
        seen.3 |= !world.0.world().resource::<ModActions>().pressed.is_empty();
    };
    world.button(pad, SHIFT, true);
    world.wait(30.0);
    world.button(pad, button, true);
    look(&world);
    for _ in 0..if held { 20 } else { 4 } {
        world.wait(16.0);
        look(&world);
    }
    world.button(pad, button, false);
    look(&world);
    world.wait(16.0);
    look(&world);
    world.button(pad, SHIFT, false);
    Ok((seen, kept))
}

/// A mod's action on the chord modifier with a button wins over what
/// comes through the block on that button (`THROUGH_BLOCK`), as any chord
/// there does, its click and its hold both, as a mod claims a stock
/// chord's: LB with the D-pad's right bound by a mod does the mod's action
/// and no Next interaction (over layout 18's defaults, where nothing else
/// is there); with LB with RB clicked free (Next feat unbound), one bound
/// by a mod does no kick; with LB with RB held free (Second set unbound), one
/// bound there by a mod opens no power wheel.
/// Without the mod they come through.
fn mod_chord_beats_through() -> Result<String, String> {
    use GamepadButton::DPadRight;
    // The defaults with LB with RB free, so that Kick comes through there.
    let no_feat = || PadMap::with([(Action::NextFeat, None)]);
    // LB with RB held free of the action bar's second set, so that the
    // wheel comes through there.
    let no_set = || PadMap::with([(Action::SecondSet, None)]);
    let cases = [
        (
            "Next, free",
            layout_18(Vec::new()),
            None,
            DPadRight,
            false,
            (true, false, false, false),
        ),
        (
            "Next, mod on LB + D-pad right",
            layout_18(Vec::new()),
            Some("LB+DPadRight"),
            DPadRight,
            false,
            (false, false, false, true),
        ),
        (
            "kick through (no Next feat), free",
            no_feat(),
            None,
            RB,
            false,
            (false, true, false, false),
        ),
        (
            "kick through (no Next feat), mod on LB + RB",
            no_feat(),
            Some("LB+RightTrigger"),
            RB,
            false,
            (false, false, false, true),
        ),
        (
            "wheel (Second set unbound), free",
            no_set(),
            None,
            RB,
            true,
            (false, false, true, false),
        ),
        (
            "wheel (Second set unbound), mod on LB + RB held",
            no_set(),
            Some("LB+RightTrigger:Hold"),
            RB,
            true,
            (false, false, false, true),
        ),
    ];
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (name, map, modded, button, held, wanted) in cases {
        let got = through_beside_mod(map, modded, button, held)?;
        seen.push(format!("{name}: (next, kick, wheel, mod) {got:?}"));
        if got != wanted {
            wrong.push(name);
        }
    }
    check(
        wrong.is_empty(),
        format!("wrong {wrong:?}; {}", seen.join("; ")),
    )
}

/// A join request's answers have chords of their own (`ANSWERS`), by
/// default on Ready's and Quick save's, and act only while a request asks
/// (`Asked`), when they win on their buttons; otherwise the chord does
/// Ready or Quick save. Neither takes a button from what comes through the
/// block (`MOMENT_ONLY`). Each case presses its chord with LB held:
/// - The defaults: Accept on LB with Select, End on LB with Start, none of
///   them on LB with the right stick's click.
/// - LB with Select: Ready, no answer; while a request asks, Accept and no
///   Ready. LB with Start the same for Quick save and End.
/// - LB with the right stick's click locks on, the block held on every
///   frame, a request asking or not: nothing answers there.
/// - Ready moved onto LB with the D-pad's right (Follow unbound): Accept
///   stays on LB with Select and answers there, and Ready on its new chord
///   is Ready even while a request asks.
/// - Quick save unbound: End keeps LB with Start, and answers there.
/// - Lock-On on Select, Ready and the inventory unbound: Accept keeps LB
///   with Select. With no request asking, LB with Select locks on through
///   the block; while one asks, it accepts and does not lock on.
///
/// Each frame: (lock on, End, Accept, Ready, Quick save pressed; Block
/// held).
fn moments_give_way() -> Result<String, String> {
    use GamepadButton::{DPadRight, RightThumb, Select, Start};
    type Frame = (bool, bool, bool, bool, bool, bool);
    let run = |map: PadMap, asked: bool, button: GamepadButton| -> Vec<Frame> {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(map);
        // A ready check waits throughout, which a join request goes before.
        world.0.insert_resource(Asked {
            request: asked,
            ready: true,
        });
        let read = |world: &PadWorld| {
            let actions = world.actions();
            (
                actions.pressed(Action::LockOn),
                actions.pressed(Action::EndCall),
                actions.pressed(Action::AcceptCall),
                actions.pressed(Action::Ready),
                actions.pressed(Action::QuickSave),
                actions.held(Action::Block),
            )
        };
        let mut frames = Vec::new();
        world.button(pad, SHIFT, true);
        frames.push(read(&world));
        world.button(pad, button, true);
        frames.push(read(&world));
        world.wait(80.0);
        frames.push(read(&world));
        world.button(pad, button, false);
        frames.push(read(&world));
        world.wait(16.0);
        frames.push(read(&world));
        frames
    };
    let defaults = PadMap::default;
    let ready_moved = || {
        PadMap::with([
            (Action::Ready, Chord::named("LB+DPadRight")),
            (Action::Follow, None),
        ])
    };
    let unsaved = || PadMap::with([(Action::QuickSave, None)]);
    let lock_on_select = || {
        PadMap::with([
            (Action::LockOn, Chord::named("Select")),
            (Action::Inventory, None),
            (Action::Ready, None),
            (Action::BarSetup, None),
            (Action::SwitchCombatMode, None),
        ])
    };
    let any = |frames: &[Frame], at: fn(&Frame) -> bool| frames.iter().any(at);
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    let mut want = |name: &str, frames: Vec<Frame>, ok: bool| {
        seen.push(format!("{name}: {frames:?}"));
        if !ok {
            wrong.push(name.to_string());
        }
    };
    let chords = |map: &PadMap| {
        (
            map.chord(Action::AcceptCall).map(Chord::name),
            map.chord(Action::EndCall).map(Chord::name),
        )
    };
    let named = |accept: Option<&str>, end: Option<&str>| {
        (accept.map(str::to_string), end.map(str::to_string))
    };
    for (name, map, wanted) in [
        (
            "default chords",
            defaults(),
            named(Some("LB+Select"), Some("LB+Start")),
        ),
        (
            "Ready moved",
            ready_moved(),
            named(Some("LB+Select"), Some("LB+Start")),
        ),
        (
            "Quick save unbound",
            unsaved(),
            named(Some("LB+Select"), Some("LB+Start")),
        ),
        (
            "Ready unbound",
            lock_on_select(),
            named(Some("LB+Select"), Some("LB+Start")),
        ),
    ] {
        let got = chords(&map);
        want(&format!("{name}: {got:?}"), Vec::new(), got == wanted);
    }
    let ready = run(defaults(), false, Select);
    want(
        "LB + Select",
        ready.clone(),
        any(&ready, |f| f.3) && !any(&ready, |f| f.2),
    );
    let accept = run(defaults(), true, Select);
    want(
        "LB + Select, a request asking",
        accept.clone(),
        any(&accept, |f| f.2) && !any(&accept, |f| f.3),
    );
    let save = run(defaults(), false, Start);
    want(
        "LB + Start",
        save.clone(),
        any(&save, |f| f.4) && !any(&save, |f| f.1),
    );
    let end = run(defaults(), true, Start);
    want(
        "LB + Start, a request asking",
        end.clone(),
        any(&end, |f| f.1) && !any(&end, |f| f.4),
    );
    for asked in [false, true] {
        let lock = run(defaults(), asked, RightThumb);
        want(
            &format!("LB + R3, asked {asked}"),
            lock.clone(),
            any(&lock, |f| f.0) && lock.iter().all(|f| f.5) && !any(&lock, |f| f.1),
        );
    }
    let moved = run(ready_moved(), true, DPadRight);
    want(
        "Ready on LB + D-pad right, a request asking",
        moved.clone(),
        any(&moved, |f| f.3) && !any(&moved, |f| f.2),
    );
    let left = run(ready_moved(), true, Select);
    want(
        "Ready moved, LB + Select, a request asking",
        left.clone(),
        any(&left, |f| f.2) && !any(&left, |f| f.3),
    );
    let unsaved_end = run(unsaved(), true, Start);
    want(
        "Quick save unbound, LB + Start, a request asking",
        unsaved_end.clone(),
        any(&unsaved_end, |f| f.1) && !any(&unsaved_end, |f| f.4),
    );
    for asked in [false, true] {
        let select = run(lock_on_select(), asked, Select);
        want(
            &format!("Lock-On on Select, LB + Select, asked {asked}"),
            select.clone(),
            select.iter().all(|f| f.5)
                && if asked {
                    any(&select, |f| f.2) && !any(&select, |f| f.0)
                } else {
                    any(&select, |f| f.0) && !any(&select, |f| f.2)
                },
        );
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// A kick made while blocking keeps the block held, as every LB chord does: the
/// sim holds no block while the kick plays and blocks again once it is
/// over while LB is still down (the sim probes `kick_while_blocking`), so
/// LB need not be pressed again. LB held from before the kick's button to
/// a while after it is let go, wherever Kick comes through the block or is
/// on an LB chord: Kick on LB with RB clicked (`quick_map`), and Kick on LB with the D-pad's
/// right (its default before layout 17). The kick goes off and Block is
/// held on every frame. With a mod's action on LB with RB clicked, the
/// mod's chord wins, no kick goes off, and Block is held on every frame
/// too. So it is for bar slot 1 (LB with A), which kicks nothing. So it is
/// for the defaults' LB with RB clicked, which kicks through the block
/// since layout 21 (Next feat is on the D-pad's up).
fn kick_keeps_block() -> Result<String, String> {
    use GamepadButton::{DPadRight, South};
    let kick_on_right = || {
        PadMap::with([
            (Action::Kick, Chord::named("LB+DPadRight")),
            (Action::Follow, None),
        ])
    };
    let cases = [
        (
            "default, LB + RB (kicks through the block)",
            PadMap::default(),
            None,
            RB,
            (true, true),
        ),
        (
            "Kick on LB + RB, LB + RB",
            quick_map(),
            None,
            RB,
            (true, true),
        ),
        (
            "kick on LB + D-pad right",
            kick_on_right(),
            None,
            DPadRight,
            (true, true),
        ),
        (
            "default, a mod on LB + RB",
            PadMap::default(),
            Some("LB+RightTrigger"),
            RB,
            (false, true),
        ),
        (
            "default, bar slot 1 (LB + A)",
            PadMap::default(),
            None,
            South,
            (false, true),
        ),
    ];
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (name, map, modded, button, wanted) in cases {
        let ((_, kicked, _, _), kept) = through_beside_mod_kept(map, modded, button, false)?;
        seen.push(format!("{name}: kicked {kicked}, block kept {kept}"));
        if (kicked, kept) != wanted {
            wrong.push(name);
        }
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// The controller menu's hold of Y (`hold_rumble_menu`) rumbles light at
/// first and stronger and stronger to its end, smoothly (each step of a
/// tenth no more than a fifth of the whole rise), then once as the warning
/// opens, the save's own pulse (`SAVE_PULSE`): firmer than any point of
/// the hold, short, and never past full. Each step's rumble lasts a little longer than a frame of the
/// refresh, so it never stops between frames.
fn rumble_menu_hold() -> Result<String, String> {
    let curve: Vec<(f32, f32)> = (0..=10)
        .map(|tenth| hold_rumble(tenth as f32 / 10.0))
        .collect();
    let (start, peak) = (curve[0], curve[10]);
    let rising = curve
        .windows(2)
        .all(|pair| pair[1].0 >= pair[0].0 && pair[1].1 >= pair[0].1);
    let smooth = curve.windows(2).all(|pair| {
        pair[1].0 - pair[0].0 <= (peak.0 - start.0) / 5.0
            && pair[1].1 - pair[0].1 <= (peak.1 - start.1) / 5.0
    });
    let beyond = (hold_rumble(-1.0), hold_rumble(2.0));
    let pulse = HOLD_DONE;
    check(
        start.0 > 0.0
            && start.0 < 0.2
            && peak.0 < pulse.strong
            && peak.1 < pulse.weak
            && rising
            && smooth
            && beyond == (start, peak)
            && pulse == SAVE_PULSE
            && pulse.strong <= 1.0
            && pulse.seconds <= 0.2
            && HOLD_STEP > 1.0 / 30.0
            && HOLD_STEP < 0.2,
        format!(
            "from {start:?} to {peak:?} (strong, weak), rising {rising}, smooth {smooth}; pulse {} {} for {} s; refreshed for {HOLD_STEP} s",
            pulse.strong, pulse.weak, pulse.seconds
        ),
    )
}

/// The firm pulse comes only where the hold of Y ran its course into its
/// warning: not where the warning opened some other way while Y was held
/// half way (A or a click on Discard changes, Y still down), nor with no
/// warning, nor with no hold.
fn rumble_menu_pulse() -> Result<String, String> {
    let cases = [
        (Some(0.99), true, true),
        (Some(0.96), true, true),
        (Some(0.5), true, false),
        (Some(0.1), true, false),
        (Some(0.99), false, false),
        (None, true, false),
    ];
    let got: Vec<(Option<f32>, bool, bool)> = cases
        .iter()
        .map(|(last, warned, _)| (*last, *warned, hold_pulses(*last, *warned)))
        .collect();
    check(
        cases
            .iter()
            .zip(&got)
            .all(|((_, _, want), (_, _, pulsed))| want == pulsed),
        format!("(last progress, warned, pulsed) {got:?}"),
    )
}

/// A save on the controller menu pulses once, softly, only the pad whose A
/// pressed it a moment before, and none with Vibration off.
fn rumble_menu_save() -> Result<String, String> {
    let got = [
        save_pulses(Some(0.0), true),
        save_pulses(Some(0.2), true),
        save_pulses(Some(2.0), true),
        save_pulses(None, true),
        save_pulses(Some(0.0), false),
    ];
    check(
        got == [true, true, false, false, false]
            && SAVE_PULSE.strong == 0.35
            && SAVE_PULSE.weak == 0.3
            && SAVE_PULSE.seconds <= 0.12,
        format!("pressed now, 0.2 s, 2 s ago, never, Vibration off: {got:?}"),
    )
}

/// A frame of `gun_sent`: the gun mode, what is in hand, and the button
/// pressed or let go, if any.
type GunStep = (bool, crate::sim_host::InHand, Option<(GamepadButton, bool)>);

/// What a run of pad frames sends the sim (`sim_host::player_command`'s
/// buttons and holds), frame by frame: `map` the bindings, each step the
/// gun mode (`GunMode`), what is in hand, and the button pressed or let go
/// (none: a frame held as it was).
fn gun_sent(map: PadMap, steps: &[GunStep]) -> Vec<(u16, u16)> {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map);
    steps
        .iter()
        .map(|(gun, hand, press)| {
            world.0.insert_resource(GunMode(*gun));
            match press {
                Some((button, down)) => world.button(pad, *button, *down),
                None => world.wait(16.0),
            }
            let actions = world.actions();
            let look = crate::sim_host::Look {
                pitch: 0.0,
                yaw: 0.0,
            };
            let sent = crate::sim_host::player_command(
                &actions,
                look,
                (&Default::default(), &Default::default()),
                || *hand,
            );
            (sent.buttons, sent.holds)
        })
        .collect()
}

/// RB tapped at 240 frames a second against a world stepping 125 times a
/// second, at normal speed and in the slow motion after a perfect block (a
/// quarter of it), 60 taps each, the frames between taps varied so that
/// each tap falls at another place between two steps, and never fewer
/// than a step's worth: taps faster than the steps would put two in one
/// step, which no latch can make two kicks of. With the taps kept
/// (`TapLatch`) every tap kicks, in one step alone; without them many are
/// lost, which is what the latch is for.
fn rb_taps_kick() -> Result<String, String> {
    use GamepadButton::RightTrigger as Rb;
    let saber = crate::sim_host::InHand {
        rules: sim::combat::saber::SaberRules::DuelAdvanced,
        blade: true,
        saber: true,
        blaster: false,
        off_blaster: false,
        bare: false,
        single_blade: true,
    };
    let frame_ms = 1000.0 / 240.0;
    // Taps, and the taps that kicked in exactly one step.
    let run = |speed: f64, latched: bool| -> (usize, usize) {
        let (mut world, pad) = PadWorld::sampling();
        let mut latch = TapLatch::default();
        let tick_ms = 8.0 / speed;
        let (mut clock, mut next_tick) = (0.0, tick_ms);
        let (mut taps, mut once) = (0, 0);
        for tap in 0..60 {
            let mut kicked = 0;
            let rest = (tick_ms / frame_ms).ceil() as usize + tap % 7;
            let frames = [Some(true), Some(false)]
                .into_iter()
                .chain(std::iter::repeat_n(None, rest));
            for press in frames {
                world
                    .0
                    .world_mut()
                    .resource_mut::<Time>()
                    .advance_by(std::time::Duration::from_secs_f64(frame_ms / 1000.0));
                match press {
                    Some(down) => world.button(pad, Rb, down),
                    None => world.0.update(),
                }
                let actions = world.actions();
                if latched {
                    latch.note(&actions);
                }
                clock += frame_ms;
                while clock >= next_tick {
                    next_tick += tick_ms;
                    let taken = latched.then(|| latch.take(&actions)).flatten();
                    let sent = crate::sim_host::player_command(
                        taken.as_ref().unwrap_or(&actions),
                        crate::sim_host::Look {
                            pitch: 0.0,
                            yaw: 0.0,
                        },
                        (&Default::default(), &Default::default()),
                        || saber,
                    );
                    kicked += usize::from(sent.holds & sim::holds::KICK != 0);
                }
            }
            taps += 1;
            once += usize::from(kicked == 1);
        }
        (taps, once)
    };
    let latched = [run(1.0, true), run(0.25, true)];
    let lost = [run(1.0, false), run(0.25, false)];
    check(
        latched.iter().all(|(taps, once)| taps == once)
            && lost.iter().all(|(taps, once)| once < taps),
        format!(
            "kept: normal speed {:?}, slow motion {:?} (taps, kicked once); not kept: {:?}, {:?}",
            latched[0], latched[1], lost[0], lost[1]
        ),
    )
}

/// A tap of a button that a hold shares acts for one drawn frame alone, as
/// RB's does (`rb_taps_kick`): at 240 frames a second each still reaches one
/// step (`Actions::tapped`), for Jump, Crouch and the attacks.
fn taps_beside_holds_act() -> Result<String, String> {
    use GamepadButton::South;
    type Sent = fn(&sim::Command) -> bool;
    let acts: [(Action, Sent); 4] = [
        (Action::Jump, |sent| sent.up > 0),
        (Action::Crouch, |sent| sent.up < 0),
        (Action::Attack, |sent| {
            sent.buttons & sim::buttons::ATTACK != 0
        }),
        (Action::AltAttack, |sent| {
            sent.buttons & sim::buttons::ALT_ATTACK != 0
        }),
    ];
    let frame_ms = 1000.0 / 240.0;
    let mut wrong = Vec::new();
    for (action, sends) in acts {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(PadMap::with([
            (Action::Jump, None),
            (action, Chord::named("South")),
            (Action::Map, Chord::named("South:Hold")),
        ]));
        let mut latch = TapLatch::default();
        let (mut clock, mut next_tick) = (0.0, 8.0);
        for tap in 0..40 {
            let mut sent = 0;
            let frames = [Some(true), Some(false)]
                .into_iter()
                .chain(std::iter::repeat_n(None, 3 + tap % 7));
            for press in frames {
                world
                    .0
                    .world_mut()
                    .resource_mut::<Time>()
                    .advance_by(std::time::Duration::from_secs_f64(frame_ms / 1000.0));
                match press {
                    Some(down) => world.button(pad, South, down),
                    None => world.0.update(),
                }
                let actions = world.actions();
                latch.note(&actions);
                clock += frame_ms;
                while clock >= next_tick {
                    next_tick += 8.0;
                    let taken = latch.take(&actions);
                    let command = crate::sim_host::player_command(
                        taken.as_ref().unwrap_or(&actions),
                        crate::sim_host::Look {
                            pitch: 0.0,
                            yaw: 0.0,
                        },
                        (&Default::default(), &Default::default()),
                        || crate::sim_host::InHand {
                            rules: sim::combat::saber::SaberRules::DuelAdvanced,
                            blade: true,
                            saber: true,
                            blaster: false,
                            off_blaster: false,
                            bare: false,
                            single_blade: true,
                        },
                    );
                    sent += usize::from(sends(&command));
                }
            }
            if sent != 1 {
                wrong.push(format!("{action:?}, tap {tap}: {sent} steps"));
            }
        }
    }
    check(wrong.is_empty(), format!("each tap once; wrong: {wrong:?}"))
}

/// LT Block's commands with a lightsaber (`gun_sent`): LT blocks; LT with
/// RT held blocks and attacks both, the perfect block, as LB with RT does
/// on Default; LB with RT is the kata, the alternate attack and the attack
/// together (`PadMap::kata_too`), with no block, LB being the chord
/// modifier alone; LB with LT is the alternate attack.
fn lt_block_commands() -> Result<String, String> {
    use crate::sim_host::InHand;
    use GamepadButton::{LeftTrigger as Lb, LeftTrigger2 as Lt, RightTrigger2 as Rt};
    use sim::combat::saber::SaberRules::DuelAdvanced;
    use sim::{buttons, holds};
    let saber = InHand {
        rules: DuelAdvanced,
        blade: true,
        saber: true,
        blaster: false,
        off_blaster: false,
        bare: false,
        single_blade: true,
    };
    let mut settings = crate::settings::Settings::defaults();
    settings.apply(ui::screens::key_mapping::PAD_PRESET, "lt_block");
    let map = settings.pads();
    let run = |map: &PadMap, first: GamepadButton, second: GamepadButton| {
        let sent = gun_sent(
            map.clone(),
            &[
                (false, saber, Some((first, true))),
                (false, saber, Some((second, true))),
                (false, saber, None),
            ],
        );
        let (buttons, holds) = sent[2];
        (
            holds & holds::BLOCK != 0,
            buttons & buttons::ATTACK != 0,
            buttons & buttons::ALT_ATTACK != 0,
        )
    };
    let lt = gun_sent(map.clone(), &[(false, saber, Some((Lt, true)))])[0];
    let perfect = run(&map, Lt, Rt);
    let kata = run(&map, Lb, Rt);
    let alt = run(&map, Lb, Lt);
    let on_default = run(PadMap::defaults(), Lb, Rt);
    check(
        lt.1 & holds::BLOCK != 0
            && perfect == (true, true, false)
            && kata == (false, true, true)
            && alt == (false, false, true)
            && on_default.0,
        format!(
            "(block, attack, alternate attack): LT {lt:?}, LT+RT {perfect:?}, LB+RT \
             {kata:?}, LB+LT {alt:?}; Default's LB+RT {on_default:?}"
        ),
    )
}

/// The bindings as main had them, before the "Guns" layer: LT both
/// the alternate attack and Aim with any weapon, no "Guns" binding.
fn main_map() -> PadMap {
    PadMap::with([(Action::Aim, Some(alone(GamepadButton::LeftTrigger2)))]).with_gun(
        true,
        [(Action::Aim, Vec::new()), (Action::SaberStyle, Vec::new())],
    )
}

/// The commands a press of the default preset's LT sends, as main sends
/// them (no "Guns" layer, no gun mode: LT is the alternate attack and
/// Aim both, `main_map`) and as the built-in presets send them now (LT the
/// alternate attack alone with any weapon, Aim with a gun, which holds the
/// alternate attack too, `AIM_ALSO`). With a blaster drawn or put away (the
/// sim tells those apart, the command does not), and a blaster in hand as
/// LT goes down that becomes a lightsaber, the same as main. With a
/// lightsaber, and a lightsaber as LT goes down that becomes a blaster
/// (the press keeps the layer it went down in), main's without Aim's
/// hold, which does nothing without a blaster (`aim_inert`). Aim on RB
/// with guns sends the alternate attack too, and Aim on RB with any weapon
/// pressed with a gun sends the same; without a gun, Aim adds nothing.
pub(crate) fn gun_commands() -> sim::probe::Checks {
    use crate::sim_host::InHand;
    use sim::combat::saber::SaberRules::DuelAdvanced;
    let hand = |blaster: bool| InHand {
        rules: DuelAdvanced,
        blade: !blaster,
        saber: !blaster,
        blaster,
        off_blaster: false,
        bare: false,
        single_blade: !blaster,
    };
    let (saber, gun) = (hand(false), hand(true));
    let lt = GamepadButton::LeftTrigger2;
    let press = |guns: [bool; 4], hands: [InHand; 4]| {
        vec![
            (guns[0], hands[0], Some((lt, true))),
            (guns[1], hands[1], None),
            (guns[2], hands[2], None),
            (guns[3], hands[3], Some((lt, false))),
        ]
    };
    let no_aim = |sent: &[(u16, u16)]| -> Vec<(u16, u16)> {
        (sent.iter())
            .map(|(buttons, holds)| (*buttons, holds & !sim::holds::AIM))
            .collect()
    };
    // Each case, and whether it sends main's commands whole (else main's
    // without Aim's hold).
    let cases = [
        ("lightsaber", [false; 4], [saber; 4], false),
        ("blaster drawn", [true; 4], [gun; 4], true),
        ("blaster put away", [true; 4], [gun; 4], true),
        (
            "lightsaber to blaster mid-press",
            [false, false, true, true],
            [saber, saber, gun, gun],
            false,
        ),
        (
            "blaster to lightsaber mid-press",
            [true, true, false, false],
            [gun, gun, saber, saber],
            true,
        ),
    ];
    let mut seen = Vec::new();
    let mut same = true;
    for (name, guns, hands, whole) in cases {
        let was = gun_sent(main_map(), &press([false; 4], hands));
        let now = gun_sent(PadMap::defaults().clone(), &press(guns, hands));
        let want = if whole { was.clone() } else { no_aim(&was) };
        // Main held Aim on every frame LT was down: the case shows it.
        let aimed = was[..3]
            .iter()
            .all(|(_, holds)| holds & sim::holds::AIM != 0);
        same &= now == want && aimed;
        seen.push(format!("{name}: main {was:?}, now {now:?}"));
    }
    // With a blaster, LT held sends the alternate attack (which draws a gun
    // put away) and Aim (which raises it to the sights).
    let held = gun_sent(PadMap::defaults().clone(), &press([true; 4], [gun; 4]));
    let both = |(buttons, holds): (u16, u16)| {
        buttons & sim::buttons::ALT_ATTACK != 0 && holds & sim::holds::AIM != 0
    };
    let draws = held[..3].iter().all(|sent| both(*sent));
    // Aim on RB: with guns (displacing Kick there), or with any weapon
    // alone (Kick unbound, no "Guns" binding), pressed with a gun.
    let rb = GamepadButton::RightTrigger;
    let tap = |armed: bool| {
        vec![
            (armed, gun, Some((rb, true))),
            (armed, gun, Some((rb, false))),
            (armed, gun, None),
        ]
    };
    let gun_rb = PadMap::defaults()
        .clone()
        .with_gun(true, [(Action::Aim, vec![alone(rb)])]);
    let base_rb = PadMap::with([(Action::Aim, Some(alone(rb))), (Action::Kick, None)]).with_gun(
        true,
        [(Action::Aim, Vec::new()), (Action::SaberStyle, Vec::new())],
    );
    let by_gun = gun_sent(gun_rb, &tap(true));
    let by_base = gun_sent(base_rb.clone(), &tap(true));
    let no_gun = gun_sent(base_rb, &tap(false));
    let rb_ok = by_gun == by_base
        && by_gun.iter().any(|sent| both(*sent))
        && no_gun.iter().any(|(_, holds)| holds & sim::holds::AIM != 0)
        && no_gun
            .iter()
            .all(|(buttons, _)| buttons & sim::buttons::ALT_ATTACK == 0);
    let inert = aim_inert();
    vec![
        (
            "default LT sends what main sends, without Aim where no gun is in hand",
            check(same, seen.join("; ")),
        ),
        (
            "LT with a blaster sends the alternate attack (draws) and Aim",
            check(draws, format!("{held:?}")),
        ),
        (
            "Aim on RB with a gun sends the alternate attack, either layer",
            check(
                rb_ok,
                format!("with guns {by_gun:?}, any weapon {by_base:?}, no gun {no_gun:?}"),
            ),
        ),
        (
            "Aim's hold beside the alternate attack changes nothing without a blaster",
            inert,
        ),
    ]
}

/// What main's LT sent without a gun beside the alternate attack, Aim's
/// hold, changes nothing in the sim without a blaster in hand: the same
/// presses of LT (the alternate attack pressed, then held, let go, and
/// again) with Aim's hold and without leave every snapshot the same, with
/// a lightsaber, a melee weapon, bare hands and nothing in the right hand.
/// With a blaster they differ (the gun rises), so the comparison sees it.
fn aim_inert() -> Result<String, String> {
    use sim::combat::sheet::{Blaster, SaberShape};
    use sim::combat::{Delivery, Sheet};
    let holding = |delivery: Option<Delivery>| {
        let mut sheet = Sheet::dev_soldier();
        match delivery {
            Some(delivery) => {
                if let Some(weapon) = sheet.weapons[0].as_mut() {
                    weapon.delivery = delivery;
                }
            }
            None => sheet.weapons[0] = None,
        }
        sheet
    };
    // The snapshots of a run of LT's presses, with Aim's hold or not.
    let run = |sheet: Sheet, aim: bool| -> Result<Vec<sim::SnapshotHash>, String> {
        let config = sim::WorldConfig {
            sheet,
            ..sim::WorldConfig::one_seat()
        };
        let mut world = sim::SimWorld::new(config, sim::determinism::proving_ground())
            .map_err(|error| error.to_string())?;
        let held = if aim { sim::holds::AIM } else { 0 };
        let mut hashes = Vec::new();
        for frame in 0..240u32 {
            // LT down for 60 frames, up for 30, down for 90, up for 60.
            let down = (10..70).contains(&frame) || (100..190).contains(&frame);
            let command = if down {
                sim::Command {
                    buttons: sim::buttons::ALT_ATTACK,
                    holds: held,
                    ..sim::Command::default()
                }
            } else {
                sim::Command::default()
            };
            let mut input = sim::TickInput::default();
            input.insert(sim::Seat(0), command);
            let tick = world.tick() + 1;
            let mut snapshot = sim::step(&mut world, tick, &input, 8, sim::StepReason::Authority);
            // The command kept with the fighter, which the next save holds,
            // is what was sent: Aim's hold is in it, and is no outcome.
            for entity in &mut snapshot.entities {
                if let Some(fighter) = entity.fighter.as_mut() {
                    fighter.last_command.holds &= !sim::holds::AIM;
                }
            }
            hashes.push(snapshot.hash());
        }
        Ok(hashes)
    };
    let kinds = [
        (
            "lightsaber",
            Some(Delivery::Saber(SaberShape::Single)),
            true,
        ),
        (
            "saber staff",
            Some(Delivery::Saber(SaberShape::Staff)),
            true,
        ),
        (
            "short lightsaber",
            Some(Delivery::Saber(SaberShape::Short)),
            true,
        ),
        ("melee", Some(Delivery::Melee), true),
        ("bare hands", Some(Delivery::Unarmed), true),
        ("nothing", None, true),
        ("blaster", Some(Delivery::Blaster(Blaster::Pistol)), false),
    ];
    let mut seen = Vec::new();
    let mut ok = true;
    for (name, delivery, inert) in kinds {
        let with = run(holding(delivery), true)?;
        let without = run(holding(delivery), false)?;
        let same = with == without;
        ok &= same == inert;
        seen.push(format!("{name}: {}", if same { "same" } else { "differs" }));
    }
    check(ok, seen.join(", "))
}

/// What a tap of `button` does on the default bindings: whether Saber
/// style is pressed and Lock-On held on any frame, with a gun (`gun`) as
/// it goes down and `then` as it comes up, `ms` later.
fn gun_tap(button: GamepadButton, gun: bool, then: bool, ms: f32) -> (bool, bool) {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(PadMap::defaults().clone());
    world.0.insert_resource(GunMode(gun));
    let mut seen = Vec::new();
    world.button(pad, button, true);
    seen.push(world.actions());
    world.wait(16.0);
    seen.push(world.actions());
    world.0.insert_resource(GunMode(then));
    world.wait(ms);
    seen.push(world.actions());
    world.button(pad, button, false);
    seen.push(world.actions());
    world.wait(16.0);
    seen.push(world.actions());
    (
        seen.iter()
            .any(|actions| actions.pressed(Action::SaberStyle)),
        seen.iter().any(|actions| actions.held(Action::LockOn)),
    )
}

/// What LB with a tap of the right stick's click does on the default
/// bindings, with a gun (`gun`) or not: whether Lock-On is held and Swap
/// shoulder pressed on any frame, and Block held on every frame of LB.
fn lb_rs(gun: bool) -> (bool, bool, bool) {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(PadMap::defaults().clone());
    world.0.insert_resource(GunMode(gun));
    let mut seen = Vec::new();
    world.button(pad, SHIFT, true);
    seen.push(world.actions());
    world.button(pad, GamepadButton::RightThumb, true);
    seen.push(world.actions());
    world.wait(16.0);
    seen.push(world.actions());
    world.button(pad, GamepadButton::RightThumb, false);
    seen.push(world.actions());
    world.wait(16.0);
    seen.push(world.actions());
    (
        seen.iter().any(|actions| actions.held(Action::LockOn)),
        seen.iter()
            .any(|actions| actions.pressed(Action::SwapShoulder)),
        seen.iter().all(|actions| actions.held(Action::Block)),
    )
}

/// The default bindings' right stick click with a gun: Saber style, which
/// switches a pistol's grip (`grip_view` reads its press), and not
/// Lock-On; without one, Lock-On. The D-pad's up held is Saber style either
/// way: a button's "Guns" binding adds to the action's buttons. A
/// click that went down with a gun keeps its layer through a change.
pub(crate) fn gun_grip() -> sim::probe::Checks {
    let rs = GamepadButton::RightThumb;
    let up = GamepadButton::DPadUp;
    let long = HOLD_MS + 50.0;
    let cases = [
        (
            "RS with a gun",
            gun_tap(rs, true, true, 16.0),
            (true, false),
        ),
        ("RS without", gun_tap(rs, false, false, 16.0), (false, true)),
        (
            "D-pad up held with a gun",
            gun_tap(up, true, true, long),
            (true, false),
        ),
        (
            "D-pad up held without",
            gun_tap(up, false, false, long),
            (true, false),
        ),
        (
            "RS, gun put away mid-press",
            gun_tap(rs, true, false, 16.0),
            (true, false),
        ),
        (
            "RS, gun drawn mid-press",
            gun_tap(rs, false, true, 16.0),
            (false, true),
        ),
    ];
    let ok = cases.iter().all(|(_, seen, want)| seen == want);
    let seen: Vec<String> = cases
        .iter()
        .map(|(name, (style, lock), _)| format!("{name}: style {style}, lock-on {lock}"))
        .collect();
    vec![
        (
            "RS is Saber style with a gun, Lock-On without; D-pad up held both",
            check(ok, seen.join("; ")),
        ),
        (
            "LB with RS: Lock-On through the block, Swap shoulder with a gun",
            {
                let (melee, gun) = (lb_rs(false), lb_rs(true));
                check(
                    melee == (true, false, true) && gun == (false, true, true),
                    format!(
                        "(lock-on, swap shoulder, block kept): without a gun {melee:?}, with one {gun:?}"
                    ),
                )
            },
        ),
    ]
}

/// An action on more than one button (`PadMap::with_more`): through play's
/// reading of the pads (`sample`), it is held while either of its buttons
/// is, and let go once both are; the button it had alone still does it.
/// A chord the action has twice is kept once, and past `MAX_BUTTONS` the
/// rest are dropped.
pub(super) fn duplicate_held() -> Result<String, String> {
    use GamepadButton::{DPadDown, DPadLeft, RightThumb, South};
    let one = |name: &str| Chord::named(name).expect("a chord");
    let map = PadMap::with([(Action::Jump, Some(one("South")))]).with_more(
        true,
        [(Action::Jump, vec![one("DPadLeft"), one("DPadLeft")])],
    );
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(map.clone());
    let mut seen = Vec::new();
    for (name, button, down) in [
        ("A down", South, true),
        ("A up", South, false),
        ("D-pad left down", DPadLeft, true),
        ("A down too", South, true),
        ("D-pad left up", DPadLeft, false),
        ("A up again", South, false),
        ("D-pad down down", DPadDown, true),
        ("D-pad down up", DPadDown, false),
        ("RS down", RightThumb, true),
        ("RS up", RightThumb, false),
    ] {
        world.button(pad, button, down);
        seen.push((name, world.actions().held(Action::Jump)));
    }
    let wanted = [
        true, false, true, true, true, false, false, false, false, false,
    ];
    let held = seen.iter().map(|(_, held)| *held).eq(wanted);
    let chords = map.chords(Action::Jump);
    let kept = chords == [one("South"), one("DPadLeft")];
    let capped = PadMap::with([(Action::Jump, Some(one("South")))])
        .with_more(
            true,
            [(
                Action::Jump,
                vec![one("DPadUp"), one("DPadDown"), one("RightThumb")],
            )],
        )
        .chords(Action::Jump);
    let cap = capped.len() == MAX_BUTTONS
        && capped[..3] == [one("South"), one("DPadUp"), one("DPadDown")];
    check(
        held && kept && cap,
        format!("held {seen:?}; chords {chords:?}; capped {capped:?}"),
    )
}

/// What a frame of a long hold reads (`long_hold`): whether Quick save and
/// Quick load were pressed, and how far the ring has gone.
fn long_read(world: &PadWorld) -> (bool, bool, Option<f32>) {
    let actions = world.actions();
    let ring = world.0.world().resource::<LongHold>().progress;
    (
        actions.pressed(Action::QuickSave),
        actions.pressed(Action::QuickLoad),
        ring,
    )
}

/// Holds LB, then Start for `ms` in frames of 16 ms, and lets both go:
/// each frame as `long_read` reads it, from Start's press to the frame
/// after it is let go.
fn long_hold_for(world: &mut PadWorld, pad: Entity, ms: f32) -> Vec<(bool, bool, Option<f32>)> {
    world.button(pad, SHIFT, true);
    world.button(pad, GamepadButton::Start, true);
    let mut frames = vec![long_read(world)];
    let mut gone = 0.0;
    while gone + 16.0 <= ms {
        world.wait(16.0);
        gone += 16.0;
        frames.push(long_read(world));
    }
    world.button(pad, GamepadButton::Start, false);
    frames.push(long_read(world));
    world.button(pad, SHIFT, false);
    world.wait(16.0);
    frames.push(long_read(world));
    frames
}

/// Quick load is a long hold of LB with Start by default (`LONG_HOLD`,
/// `LONG_HOLD_MS`), beside Quick save's click there:
/// - a tap (80 ms) quick saves once, as Start is let go, and loads nothing;
/// - a short hold (400 ms, past the Hold Time) quick saves once as it is
///   let go, as the tap does, its ring shown from the Hold Time and gone as
///   it is let go: a slow press saves too (`PadMap::long_beside`);
/// - let go at 1000 ms, the same, the ring part way;
/// - the full hold (1700 ms) quick loads once, as it reaches 1500 ms, and
///   saves nothing; its ring fills from 0 to 1 and is gone after;
/// - a Quick load bound as a click (`LB+Start` in a file) stays one, which
///   acts at once.
fn long_hold_quick_load() -> Result<String, String> {
    let count = |frames: &[(bool, bool, Option<f32>)]| {
        (
            frames.iter().filter(|frame| frame.0).count(),
            frames.iter().filter(|frame| frame.1).count(),
        )
    };
    let run = |ms: f32| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.init_resource::<LongHold>();
        long_hold_for(&mut world, pad, ms)
    };
    let tap = run(80.0);
    let short = run(400.0);
    let cancelled = run(1000.0);
    let full = run(1700.0);
    let rings = |frames: &[(bool, bool, Option<f32>)]| -> Vec<f32> {
        frames.iter().filter_map(|frame| frame.2).collect()
    };
    let full_rings = rings(&full);
    let rising = full_rings.windows(2).all(|pair| pair[1] >= pair[0]);
    let loaded_at = full.iter().position(|frame| frame.1);
    let ends_quiet =
        |frames: &[(bool, bool, Option<f32>)]| frames.last().is_some_and(|frame| frame.2.is_none());
    let defaults = PadMap::defaults().chord(Action::QuickLoad);
    let clicked =
        PadMap::with([(Action::QuickLoad, Chord::named("LB+Start"))]).chord(Action::QuickLoad);
    // Whether it is to be asked about: a tap is, its long hold is not.
    let asks = [
        ("LB+DPadLeft:Hold", LONG_HOLD_MS + 100.0),
        ("LB+DPadLeft", 80.0),
    ]
    .map(|(chord, ms)| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(PadMap::with([
            (Action::PreviousForm, None),
            (Action::QuickLoad, Chord::named(chord)),
        ]));
        let mut asked = false;
        world.button(pad, SHIFT, true);
        world.button(pad, GamepadButton::DPadLeft, true);
        asked |= world.actions().load_tapped;
        for _ in 0..8 {
            world.wait(ms / 8.0);
            asked |= world.actions().load_tapped;
        }
        world.button(pad, GamepadButton::DPadLeft, false);
        asked | world.actions().load_tapped
    });
    check(
        count(&tap) == (1, 0)
            && tap.iter().all(|frame| frame.2.is_none())
            && count(&short) == (1, 0)
            && !rings(&short).is_empty()
            && ends_quiet(&short)
            && count(&cancelled) == (1, 0)
            && rings(&cancelled).iter().all(|ring| *ring < 1.0)
            && ends_quiet(&cancelled)
            && count(&full) == (0, 1)
            && full_rings.first().is_some_and(|ring| *ring < 0.1)
            && full_rings.last() == Some(&1.0)
            && rising
            && loaded_at.is_some_and(|at| (at as f32 * 16.0 - LONG_HOLD_MS).abs() <= 16.0)
            && ends_quiet(&full)
            && defaults == Chord::named("LB+Start:Hold")
            && clicked == Chord::named("LB+Start")
            && asks == [false, true],
        format!(
            "(saves, loads): tap {:?}, 400 ms {:?}, 1000 ms {:?}, 1700 ms {:?} (loaded at frame {loaded_at:?}); rings 400 ms {:?}, full first {:?} last {:?} rising {rising}; default {defaults:?}, a click bound {clicked:?}, asks held and tapped {asks:?}",
            count(&tap),
            count(&short),
            count(&cancelled),
            count(&full),
            rings(&short),
            full_rings.first(),
            full_rings.last()
        ),
    )
}

/// A long hold's rumble (`long_hold_shake`): with Vibration on it rises
/// while the hold goes, stops as it is let go and pulses once at its end;
/// with Vibration off nothing at all.
fn long_hold_rumble_probe() -> Result<String, String> {
    let at = |progress: Option<f32>, done: bool| LongHold {
        progress,
        done,
        ..LongHold::default()
    };
    let shake = |progress, done, was, on| long_hold_shake(&at(progress, done), was, on);
    let rise = |progress: f32| {
        let (strong, weak) = hold_rumble(progress);
        LongShake::Rise(Rumble {
            strong,
            weak,
            seconds: HOLD_STEP,
        })
    };
    let got = [
        shake(Some(0.2), false, None, true),
        shake(Some(0.8), false, Some(0.7), true),
        shake(Some(1.0), true, Some(0.95), true),
        shake(None, false, Some(0.5), true),
        shake(None, false, None, true),
        shake(Some(0.5), false, Some(0.4), false),
        shake(Some(1.0), true, Some(0.95), false),
        shake(None, false, Some(0.5), false),
    ];
    let want = [
        rise(0.2),
        rise(0.8),
        LongShake::Pulse,
        LongShake::Stop,
        LongShake::Quiet,
        LongShake::Quiet,
        LongShake::Quiet,
        LongShake::Quiet,
    ];
    check(
        got == want,
        format!("going, rising, at its end, let go, none; then with Vibration off: {got:?}"),
    )
}

/// The long holds (`LONG_HOLD`) are the ones the screens name so
/// (`ui::screens::key_mapping::LONG_HOLD`).
fn long_hold_names() -> Result<String, String> {
    let names: Vec<&str> = LONG_HOLD
        .iter()
        .filter_map(|(action, _)| {
            crate::settings::ACTIONS
                .iter()
                .find(|(each, ..)| each == action)
                .map(|(_, name, ..)| *name)
        })
        .collect();
    check(
        names == ui::screens::key_mapping::LONG_HOLD,
        format!("{names:?}"),
    )
}

/// A target offering Security or not (`offers_security`), for `sample`.
fn lock_target(lock: bool) -> crate::target_view::Targeted {
    let mut targeted = crate::target_view::Targeted::default();
    targeted.object = Some(7);
    targeted.choices = if lock {
        vec![
            sim::target::Choice::Open,
            sim::target::Choice::Unlock { spike: None },
        ]
    } else {
        vec![sim::target::Choice::Open]
    };
    targeted
}

/// Presses `button` for `ms` in frames of 16 ms and lets it go: each
/// frame's (Use, Security) pressed, from its press to its let-go.
fn use_hold(
    world: &mut PadWorld,
    pad: Entity,
    button: GamepadButton,
    ms: f32,
) -> Vec<(bool, bool)> {
    let read = |world: &PadWorld| {
        let actions = world.actions();
        (
            actions.pressed(Action::Use),
            actions.pressed(Action::Security),
        )
    };
    world.button(pad, button, true);
    let mut frames = vec![read(world)];
    let mut gone = 0.0;
    while gone + 16.0 <= ms {
        world.wait(16.0);
        gone += 16.0;
        frames.push(read(world));
    }
    world.button(pad, button, false);
    frames.push(read(world));
    frames
}

/// Use's button held on a lock is Security (`SECURITY_HOLD`):
/// - on a target offering Security, X held past the Hold Time presses
///   Security once and never Use; X tapped presses Use once, as it is let
///   go, and never Security;
/// - on a target offering none, X presses Use as it goes down, at once,
///   and held long presses no Security;
/// - Use moved to Y, Y held on a lock presses Security and X nothing;
/// - Security's own binding (LB with the D-pad's left, given) still
///   presses it, and the defaults give it none.
fn security_hold() -> Result<String, String> {
    use GamepadButton::{DPadLeft, North, West};
    let run = |lock: bool, bound: Vec<(Action, Option<Chord>)>, button, ms| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(lock_target(lock));
        world.0.insert_resource(PadMap::with(bound));
        use_hold(&mut world, pad, button, ms)
    };
    let count = |frames: &[(bool, bool)]| {
        (
            frames.iter().filter(|frame| frame.0).count(),
            frames.iter().filter(|frame| frame.1).count(),
        )
    };
    let held = run(true, vec![], West, 400.0);
    let tapped = run(true, vec![], West, 80.0);
    let open = run(false, vec![], West, 400.0);
    // Off the party page's hold, which would be Y's.
    let moved = || vec![(Action::Use, Chord::named("North")), (Action::Party, None)];
    let rebound = run(true, moved(), North, 400.0);
    let old_x = run(true, moved(), West, 400.0);
    let (mut own, pad) = PadWorld::sampling();
    own.0.insert_resource(lock_target(false));
    own.0.insert_resource(PadMap::with([(
        Action::Security,
        Chord::named("LB+DPadLeft"),
    )]));
    own.button(pad, SHIFT, true);
    own.button(pad, DPadLeft, true);
    let own_pressed = own.actions().pressed(Action::Security);
    let default_chord = PadMap::defaults().chord(Action::Security);
    // A mod's input on X, clicked or held, has its hold alone.
    let claimed = ["X", "X:Hold"].map(|on| {
        let inputs = crate::settings::ActiveModInputs(session::mod_hooks::ModInputs {
            entries: vec![session::mod_hooks::ResolvedModInput {
                mod_id: "zed.horn".into(),
                mod_name: "Horn".into(),
                mod_index: 0,
                input_id: "horn".into(),
                name: "Horn".into(),
                setting_key: "modkey.zed.horn.horn".into(),
                default_key: None,
                default_gamepad: Some(on.into()),
                default_gamepad_guns: None,
                kind: session::mod_hooks::ResolvedModInputKind::View { tag: 0 },
            }],
            ..Default::default()
        });
        let settings = crate::settings::Settings::defaults();
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(lock_target(true));
        world.0.insert_resource(settings.mod_pads(&inputs.0));
        world.0.insert_resource(settings.mod_keys(&inputs.0));
        count(&use_hold(&mut world, pad, West, 400.0)).1
    });
    check(
        claimed == [0, 0]
            && count(&held) == (0, 1)
            && count(&tapped) == (1, 0)
            && tapped.last() == Some(&(true, false))
            && count(&open) == (1, 0)
            && open.first() == Some(&(true, false))
            && count(&rebound) == (0, 1)
            && count(&old_x) == (0, 0)
            && own_pressed
            && default_chord.is_none(),
        format!(
            "Security with a mod's input on X {claimed:?}; (use, security) presses on a lock held {:?}, tapped {:?} (last frame {:?}); no lock held {:?} (first frame {:?}); Use on Y, Y held {:?}, X held {:?}; Security's own chord {own_pressed}; default {default_chord:?}",
            count(&held),
            count(&tapped),
            tapped.last(),
            count(&open),
            open.first(),
            count(&rebound),
            count(&old_x)
        ),
    )
}

/// Each frame's (Next interaction, Previous interaction, Follow, Follow
/// previous) pressed as a D-pad's right then left are tapped, watching
/// (`spectating`) or playing a body.
fn follow_taps(spectating: bool) -> Vec<[bool; 4]> {
    use GamepadButton::{DPadLeft, DPadRight};
    let (mut world, pad) = PadWorld::sampling();
    let watched = spectating.then_some(sim::SimId(9));
    world
        .0
        .insert_resource(crate::dialogue_view::Watching(watched));
    let read = |world: &PadWorld| {
        let actions = world.actions();
        [
            actions.pressed(Action::NextInteraction),
            actions.pressed(Action::PreviousInteraction),
            actions.pressed(Action::Follow),
            actions.pressed(Action::FollowPrevious),
        ]
    };
    let mut frames = Vec::new();
    for button in [DPadRight, DPadLeft] {
        world.button(pad, button, true);
        frames.push(read(&world));
        world.button(pad, button, false);
        frames.push(read(&world));
        world.wait(16.0);
    }
    frames
}

/// The D-pad's right and left follow the next and the previous party
/// member while the seat watches (`SPECTATING_ONLY`), and swap the
/// interaction while it plays a body; never both. Follow has no LB chord
/// by default now.
fn spectator_follow() -> Result<String, String> {
    let watching = follow_taps(true);
    let playing = follow_taps(false);
    let none = [false; 4];
    let follow_chords = (
        PadMap::defaults().chords(Action::Follow),
        PadMap::defaults().chords(Action::FollowPrevious),
    );
    check(
        watching
            == [
                [false, false, true, false],
                none,
                [false, false, false, true],
                none,
            ]
            && playing
                == [
                    [true, false, false, false],
                    none,
                    [false, true, false, false],
                    none,
                ]
            && follow_chords
                == (
                    vec![alone(GamepadButton::DPadRight)],
                    vec![alone(GamepadButton::DPadLeft)],
                ),
        format!(
            "(next, previous interaction, follow, follow previous) on the D-pad's right and left: watching {watching:?}, playing {playing:?}; chords {follow_chords:?}"
        ),
    )
}

/// The follow line of a watching seat (`play_view::follow_prompt`): none
/// while it plays a body; while it watches, Follow previous's and Follow's
/// buttons on the pad that plays (the D-pad's left and right, drawn as that
/// kind's pictures: Xbox's and PlayStation's differ), a side unbound left
/// empty, Follow previous rebound shown where it is; on the keys, their
/// keys (N for Follow, none for Follow previous by default).
fn follow_line() -> Result<String, String> {
    use crate::play_view::follow_prompt;
    let defaults = PadMap::with(Vec::new());
    let keys = crate::settings::KeyMap::default();
    let pad = |kind| crate::pad::Device::Pad(kind);
    let playing = follow_prompt(
        false,
        b"Bastila".to_vec(),
        (pad(PadKind::Xbox), Some(&defaults), Some(&keys)),
        [0.0; 2],
    );
    let sides = |view: Option<ui::vm::FollowPromptView>| {
        view.map(|view| view.sides.map(|side| (side.buttons, side.key)))
    };
    let watching = sides(follow_prompt(
        true,
        b"Bastila".to_vec(),
        (pad(PadKind::Xbox), Some(&defaults), Some(&keys)),
        [0.0; 2],
    ));
    let pictures = |kind: PadKind| {
        ["DPadLeft", "DPadRight"].map(|button| ui::icons::pad_texture(kind.key(), button))
    };
    let (xbox, playstation) = (pictures(PadKind::Xbox), pictures(PadKind::PlayStation));
    let rebound = PadMap::with([
        (Action::FollowPrevious, Chord::named("LB+West")),
        (Action::Follow, None),
    ]);
    let moved = sides(follow_prompt(
        true,
        Vec::new(),
        (pad(PadKind::PlayStation), Some(&rebound), Some(&keys)),
        [0.0; 2],
    ));
    let keyed = sides(follow_prompt(
        true,
        Vec::new(),
        (crate::pad::Device::Keys, Some(&defaults), Some(&keys)),
        [0.0; 2],
    ));
    let none = (Vec::<String>::new(), Vec::<u8>::new());
    check(
        playing.is_none()
            && watching
                == Some([
                    (vec!["DPadLeft".to_string()], Vec::new()),
                    (vec!["DPadRight".to_string()], Vec::new()),
                ])
            && xbox == ["kjkpad_xbox_dpadleft", "kjkpad_xbox_dpadright"]
            && playstation[0] != xbox[0]
            && playstation[0].contains("playstation")
            && moved
                == Some([
                    (
                        vec!["LeftTrigger".to_string(), "West".to_string()],
                        Vec::new(),
                    ),
                    none.clone(),
                ])
            && keyed == Some([none.clone(), (Vec::new(), b"N".to_vec())]),
        format!(
            "playing {playing:?}; watching {watching:?}; pictures xbox {xbox:?}, playstation \
             {playstation:?}; rebound {moved:?}; keys {keyed:?}"
        ),
    )
}

/// A Security press in play ticks the pad as Use's does (`pad::USED`,
/// `lock_view::security_tick`), whichever binding pressed it: Use's
/// button held on a lock (`SECURITY_HOLD`) or Security's own; none with a
/// screen open or no press. The tick reaches only a pad in play with
/// Vibration on (`rumble`, as Use's).
fn security_ticks() -> Result<String, String> {
    use crate::lock_view::security_tick;
    let got = [
        security_tick(true, false),
        security_tick(true, true),
        security_tick(false, false),
    ];
    check(
        got == [Some(USED), None, None],
        format!("pressed in play, pressed on a screen, not pressed: {got:?}"),
    )
}

/// The power wheel's tick (`wheel_tick`, `WHEEL_OPENED`): once, on the
/// frame it opens; none while it stays open (stepping through it), none as
/// it closes, and none with Vibration off. It is lighter than a cast and a
/// save's pulse.
fn wheel_opened_tick() -> Result<String, String> {
    // Shut, opened, stepped twice, closed, shut, opened again.
    let frames = [false, true, true, true, false, false, true];
    let ticks = |on: bool| {
        let mut was = false;
        frames
            .iter()
            .map(|open| {
                let tick = wheel_tick(was, *open, on);
                was = *open;
                tick
            })
            .collect::<Vec<_>>()
    };
    let (on, off) = (ticks(true), ticks(false));
    let lighter = WHEEL_OPENED.weak < CAST.weak
        && WHEEL_OPENED.weak < SAVE_PULSE.weak
        && WHEEL_OPENED.strong == 0.0
        && WHEEL_OPENED.seconds < CAST.seconds;
    check(
        on == [false, true, false, false, false, false, true]
            && off.iter().all(|tick| !tick)
            && lighter,
        format!(
            "ticks with Vibration on {on:?}, off {off:?}; lighter than a cast and a save {lighter}"
        ),
    )
}

/// What `own_ticks` heard: the pads each rumble request went to.
#[derive(Resource, Default)]
struct Rumbled(Vec<Entity>);

/// Notes every rumble request's pad (`Rumbled`).
fn rumbled(mut requests: MessageReader<GamepadRumbleRequest>, mut heard: ResMut<Rumbled>) {
    for request in requests.read() {
        if let GamepadRumbleRequest::Add { gamepad, .. } = request {
            heard.0.push(*gamepad);
        }
    }
}

/// A tick of the player's own press (Use's and Security's, `OwnRumble`,
/// the X hold on a lock among them) and the power wheel's as it opens go
/// to the pad a button went down on last (`LastPad`, `felt_by`): with two
/// pads connected, X pressed on the first ticks it alone, and RB on the
/// second (the wheel's) ticks the second alone. A hit's shake (`Rumble`)
/// still goes to both. With the pad that pressed not known, an own tick goes to both
/// (the pad not known).
fn own_ticks() -> Result<String, String> {
    let (mut world, first) = PadWorld::sampling();
    let second = world.0.world_mut().spawn_empty().id();
    world.plug(second, true);
    world
        .0
        .add_message::<Rumble>()
        .add_message::<OwnRumble>()
        .add_message::<GamepadRumbleRequest>()
        .init_resource::<LastPad>()
        .init_resource::<Rumbled>()
        .insert_resource(crate::hud_api::ActionWheelState::default())
        .add_systems(PreUpdate, note_last_pad.before(sample))
        .add_systems(Update, (rumble, wheel_opened_rumble, rumbled).chain());
    let heard = |world: &mut PadWorld, send: &dyn Fn(&mut World)| {
        world.0.world_mut().resource_mut::<Rumbled>().0.clear();
        send(world.0.world_mut());
        world.wait(16.0);
        std::mem::take(&mut world.0.world_mut().resource_mut::<Rumbled>().0)
    };
    let own = |world: &mut World| {
        world.write_message(OwnRumble(USED));
    };
    let hit = |world: &mut World| {
        world.write_message(taken(0.5));
    };
    world.button(first, GamepadButton::West, true);
    let used = heard(&mut world, &own);
    world.button(first, GamepadButton::West, false);
    let hits = heard(&mut world, &hit);
    world.0.world_mut().resource_mut::<LastPad>().0 = None;
    let unknown = heard(&mut world, &own);
    world.button(second, RB, true);
    let opened = heard(&mut world, &|world: &mut World| {
        world
            .resource_mut::<crate::hud_api::ActionWheelState>()
            .open = true;
    });
    let both = |got: &[Entity]| got.len() == 2 && got.contains(&first) && got.contains(&second);
    check(
        both(&unknown) && used == [first] && both(&hits) && opened == [second],
        format!(
            "no pad pressed yet {unknown:?}; X on the first {used:?}; a hit {hits:?}; the \
             wheel opened from the second {opened:?} (first {first:?}, second {second:?})"
        ),
    )
}

/// The menu's rule of what a "Guns" binding takes from another action
/// on its button (`ui::screens::key_mapping::gun_takes`) is the game's
/// (`gun_displaces`), for every pair of actions: the join request's
/// answers and Leave take nothing and lose nothing, and actions of
/// different situations (the power wheel's, the item steps) never meet.
fn gun_takes_match() -> Result<String, String> {
    let named: Vec<(Action, &str)> = (crate::settings::ACTIONS.iter())
        .map(|(action, name, ..)| (*action, *name))
        .collect();
    let mut differ = Vec::new();
    for (over, over_name) in &named {
        let menu = ui::screens::key_mapping::situation(over_name);
        if menu != situation(*over) {
            differ.push(format!("{over_name}: the menu's situation {menu}"));
        }
        for (base, base_name) in &named {
            let menu = ui::screens::key_mapping::gun_takes(over_name, base_name);
            if over != base && menu != gun_displaces(*over, *base) {
                differ.push(format!(
                    "{over_name} over {base_name}: the menu says {menu}"
                ));
            }
        }
    }
    if differ.is_empty() {
        Ok(format!("{} pairs agree", named.len() * (named.len() - 1)))
    } else {
        Err(differ.join("; "))
    }
}
