//! The action bar's second set of slots on a controller (`SECOND_SET`):
//! LB with RB, tapped, is Next feat; held, A, B, X and Y use slots 5 to 8;
//! and the power wheel's steps on LB and LT. Each case drives play's reading
//! of the pad (`sample`) frame by frame through bevy's own pad messages.

use super::*;

/// What a frame reads of the second set: (Next feat pressed, Second set
/// held, slot 5 pressed, slot 1 pressed, Jump pressed, Kick pressed,
/// power wheel held).
type Read = (bool, bool, bool, bool, bool, bool, bool);

fn read(world: &PadWorld) -> Read {
    let actions = world.actions();
    // A tap of LB with RB kicks, through the block (layout 21); Next feat
    // has no chord there now and must never fire.
    (
        actions.pressed(Action::Kick),
        actions.held(Action::SecondSet),
        actions.pressed(Action::Bar5),
        actions.pressed(Action::Bar1),
        actions.pressed(Action::Jump),
        actions.pressed(Action::NextFeat),
        actions.held(Action::Wheel),
    )
}

/// Whether any frame of `frames` kicked (the chord's tap).
fn feat(frames: &[Read]) -> bool {
    frames.iter().any(|frame| frame.0)
}

/// Whether any frame of `frames` pressed slot 5, slot 1, Jump or Next
/// feat, or held the wheel: anything but the tap's Kick and Second set.
fn other(frames: &[Read]) -> bool {
    frames
        .iter()
        .any(|frame| frame.2 || frame.3 || frame.4 || frame.5 || frame.6)
}

/// A world reading the pad with the hold time `hold` (ms).
fn world(hold: f32) -> (PadWorld, Entity) {
    let (mut world, pad) = PadWorld::sampling();
    world
        .0
        .insert_resource(PadMap::default().with_hold_ms(hold));
    (world, pad)
}

/// Presses or lets go `button` on `pad` on the frame `ms` from the last:
/// the time passes and the press lands on the same frame.
fn button_after(world: &mut PadWorld, pad: Entity, (button, down): (GamepadButton, bool), ms: f32) {
    use bevy::input::gamepad::{RawGamepadButtonChangedEvent, RawGamepadEvent};
    world
        .0
        .world_mut()
        .write_message(RawGamepadEvent::Button(RawGamepadButtonChangedEvent::new(
            pad,
            button,
            if down { 1.0 } else { 0.0 },
        )));
    world
        .0
        .world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_secs_f32(ms / 1000.0));
    world.0.update();
}

/// A run of steps on one pad: each a button pressed (`true`) or let go a
/// number of ms after the step before (0: the next frame at once), and
/// every frame read.
fn run(hold: f32, steps: &[(GamepadButton, bool, f32)]) -> Vec<Read> {
    let (mut world, pad) = world(hold);
    let mut frames = Vec::new();
    for (button, down, after) in steps {
        if *after > 0.0 {
            button_after(&mut world, pad, (*button, *down), *after);
        } else {
            world.button(pad, *button, *down);
        }
        frames.push(read(&world));
        // The wheel opens as play holds it, and shuts as it lets it go.
        let open = read(&world).6;
        let wheel = if open {
            crate::hud_api::ActionWheelState {
                open: true,
                ..Default::default()
            }
        } else {
            crate::hud_api::ActionWheelState::default()
        };
        world.0.insert_resource(wheel);
    }
    world.wait(16.0);
    frames.push(read(&world));
    frames
}

/// The second set's chord, case by case, each with the default hold time
/// and at the shortest and longest the options offer (`HOLD_MS_LEAST`,
/// `HOLD_MS_MOST`), a "moment" being a third of it:
/// - LB then RB, let go within the hold time, no face button: Kick, once,
///   as RB is let go (through the block), and nothing else (no Next feat,
///   no wheel).
/// - LB then RB, held past it, no face button: Second set held from the
///   hold time; let go, nothing (no Kick).
/// - LB then RB, then A at once: slot 5 on A's own frame (not Jump, not slot
///   1); then RB let go within the hold time: no Kick.
/// - RB then LB a moment later (within the grace, the hold time): the
///   same chord: a tap is one Kick, A is slot 5.
/// - RB then LB on the very frame the hold time is reached: still the
///   chord (A is slot 5, no wheel).
/// - RB then LB after the hold time: the wheel, held; LB is no layer, and
///   A jumps.
/// - LB let go a frame before RB, within the hold time: Kick as RB is let
///   go; RB let go first: Kick then, and LB's let-go nothing.
/// - LB let go and pressed again while RB is held, then A: slot 5, and no
///   Kick at the end.
/// - RB tapped and pressed again while LB is held: Kick for the tap; the
///   second press held past the hold time: Second set, no Kick.
pub(super) fn second_set_chord() -> Result<String, String> {
    use GamepadButton::South as A;
    let mut seen = Vec::new();
    let mut ok = true;
    for hold in [HOLD_MS, HOLD_MS_LEAST, HOLD_MS_MOST] {
        let moment = hold / 3.0;
        let mut case = |name: &str, frames: Vec<Read>, good: &dyn Fn(&[Read]) -> bool| {
            let fine = good(&frames);
            ok &= fine;
            if !fine || hold == HOLD_MS {
                seen.push(format!(
                    "{hold} ms {name}: {} {frames:?}",
                    if fine { "ok" } else { "WRONG" }
                ));
            }
        };
        // 1. A tap.
        case(
            "LB, RB tapped",
            run(
                hold,
                &[
                    (SHIFT, true, 0.0),
                    (RB, true, 0.0),
                    (RB, false, moment),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[2].0 && !f[1].0 && !f[3].0 && !other(f) && !f.iter().any(|r| r.1),
        );
        // 2. Held past the hold time.
        case(
            "LB, RB held past",
            run(
                hold,
                &[
                    (SHIFT, true, 0.0),
                    (RB, true, 0.0),
                    (RB, true, hold + moment),
                    (RB, false, 0.0),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[2].1 && !feat(f) && !other(f),
        );
        // 3. A face button.
        case(
            "LB, RB, A",
            run(
                hold,
                &[
                    (SHIFT, true, 0.0),
                    (RB, true, 0.0),
                    (A, true, 0.0),
                    (A, false, 0.0),
                    (RB, false, moment),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[2].2 && !f[2].3 && !f[2].4 && !feat(f) && f.iter().filter(|r| r.2).count() == 1,
        );
        // 4. RB first, then LB within the grace.
        case(
            "RB, LB a moment later, tapped",
            run(
                hold,
                &[
                    (RB, true, 0.0),
                    (SHIFT, true, moment),
                    (RB, false, moment),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[2].0 && !other(f) && f.iter().filter(|r| r.0).count() == 1,
        );
        case(
            "RB, LB a moment later, A",
            run(
                hold,
                &[
                    (RB, true, 0.0),
                    (SHIFT, true, moment),
                    (A, true, 0.0),
                    (A, false, 0.0),
                    (RB, false, 0.0),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[2].2 && !feat(f) && !f.iter().any(|r| r.4 || r.5 || r.6),
        );
        // 5. LB on the frame the hold time is reached.
        case(
            "RB, LB as the hold time is reached, A",
            run(
                hold,
                &[
                    (RB, true, 0.0),
                    (SHIFT, true, hold),
                    (A, true, 0.0),
                    (A, false, 0.0),
                    (RB, false, 0.0),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[2].2 && !feat(f) && !f.iter().any(|r| r.4 || r.5 || r.6),
        );
        // 6. LB after the hold time: the wheel.
        case(
            "RB, LB after the hold time, A",
            run(
                hold,
                &[
                    (RB, true, 0.0),
                    (RB, true, hold + moment),
                    (SHIFT, true, 0.0),
                    (A, true, 0.0),
                    (A, false, 0.0),
                    (SHIFT, false, 0.0),
                    (RB, false, 0.0),
                ],
            ),
            &|f| f[1].6 && f[3].4 && !f.iter().any(|r| r.1 || r.2 || r.0),
        );
        // 7. Let go on different frames.
        case(
            "LB, RB; LB let go, then RB",
            run(
                hold,
                &[
                    (SHIFT, true, 0.0),
                    (RB, true, 0.0),
                    (SHIFT, false, moment),
                    (RB, false, 0.0),
                ],
            ),
            &|f| f[3].0 && !f[2].0 && !other(f),
        );
        case(
            "LB, RB; RB let go, then LB",
            run(
                hold,
                &[
                    (SHIFT, true, 0.0),
                    (RB, true, 0.0),
                    (RB, false, moment),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[2].0 && !f[3].0 && !other(f),
        );
        // 8. One let go and pressed again while the other is held.
        case(
            "LB, RB; LB again, A",
            run(
                hold,
                &[
                    (SHIFT, true, 0.0),
                    (RB, true, 0.0),
                    (SHIFT, false, 0.0),
                    (SHIFT, true, 0.0),
                    (A, true, 0.0),
                    (A, false, 0.0),
                    (RB, false, 0.0),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[4].2 && !feat(f) && !f.iter().any(|r| r.4),
        );
        case(
            "LB, RB tapped; RB again, held past",
            run(
                hold,
                &[
                    (SHIFT, true, 0.0),
                    (RB, true, 0.0),
                    (RB, false, moment),
                    (RB, true, 0.0),
                    (RB, true, hold + moment),
                    (RB, false, 0.0),
                    (SHIFT, false, 0.0),
                ],
            ),
            &|f| f[2].0 && f[4].1 && f.iter().filter(|r| r.0).count() == 1 && !other(f),
        );
    }
    check(ok, seen.join("; "))
}

/// The wheel's steps on X and B (`PAD_MORE`): in the open wheel X steps back
/// (Previous power) and uses nothing, and B steps on (Next power) and does not
/// crouch; the D-pad's up steps back and its down on. Block's button blocks
/// there and steps nothing: LB by default, and LT in LT Block. LT by default
/// makes no alternate attack in the wheel, nor as it shuts with LT held; with a
/// gun it aims there. With the wheel shut X uses, B crouches, LB blocks and LT
/// makes the alternate attack.
pub(super) fn wheel_face_steps() -> Result<String, String> {
    use GamepadButton::{DPadDown, DPadUp, East, LeftTrigger2 as Lt, West};
    let read = |world: &PadWorld| {
        let actions = world.actions();
        let held = [
            Action::Block,
            Action::AltAttack,
            Action::Use,
            Action::Crouch,
        ]
        .map(|action| actions.held(action) || actions.pressed(action));
        (actions.wheel_step, held)
    };
    let wheel = |world: &mut PadWorld, open: bool| {
        world.0.insert_resource(crate::hud_api::ActionWheelState {
            open,
            ..Default::default()
        });
    };
    let world = |map: PadMap, gun: bool| {
        let (mut world, pad) = PadWorld::sampling();
        world.0.insert_resource(map).insert_resource(GunMode(gun));
        world.button(pad, RB, true);
        world.wait(HOLD_MS);
        wheel(&mut world, true);
        world.wait(16.0);
        (world, pad)
    };
    let steps = |map: PadMap| {
        let (mut world, pad) = world(map, false);
        let tap = |world: &mut PadWorld, button| {
            world.button(pad, button, true);
            let down = read(world);
            world.button(pad, button, false);
            let up = read(world);
            (
                down.0 + up.0,
                std::array::from_fn::<bool, 4, _>(|at| down.1[at] || up.1[at]),
            )
        };
        let open = [West, East, DPadUp, DPadDown, SHIFT, Lt].map(|button| tap(&mut world, button));
        wheel(&mut world, false);
        world.button(pad, RB, false);
        world.wait(16.0);
        let shut = [West, East, SHIFT, Lt].map(|button| tap(&mut world, button));
        (open, shut)
    };
    let (none, block, alt) = (
        [false; 4],
        [true, false, false, false],
        [false, true, false, false],
    );
    let default = steps(PadMap::default());
    let lt_block = steps(PadMap::with([
        (Action::Block, Some(alone(Lt))),
        (Action::AltAttack, Chord::named("LB+LeftTrigger2")),
    ]));
    let stepped = [(-1, none), (1, none), (-1, none), (1, none)];
    // LT pressed in the wheel and held as it shuts.
    let (mut held, pad) = world(PadMap::default(), false);
    held.button(pad, Lt, true);
    let in_wheel = read(&held).1[1];
    wheel(&mut held, false);
    held.button(pad, RB, false);
    held.wait(50.0);
    let after = read(&held).1[1];
    let (mut gun, pad) = world(PadMap::default(), true);
    gun.button(pad, Lt, true);
    let aims = gun.actions().held(Action::Aim);
    check(
        default.0[..4] == stepped
            && default.0[4..] == [(0, block), (0, none)]
            && default.1
                == [
                    (0, [false, false, true, false]),
                    (0, [false, false, false, true]),
                    (0, block),
                    (0, alt),
                ]
            && lt_block.0[..4] == stepped
            && lt_block.0[4..] == [(0, none), (0, block)]
            && lt_block.1[3] == (0, block)
            && !in_wheel
            && !after
            && aims,
        format!(
            "(steps, [block, alt attack, use, crouch]) for X, B, D-pad up and down, LB, LT in the open wheel {:?}, X, B, LB, LT with it shut {:?}; with LT blocking {:?}, {:?}; LT held in it and as it shuts: alt attack {in_wheel} {after}; with a gun LT aims {aims}",
            default.0, default.1, lt_block.0, lt_block.1
        ),
    )
}

/// The open wheel's step tick (`step_tick`, `WHEEL_STEPPED`): a step that
/// lands on another power ticks once; one that changes nothing (the count
/// the same) none; a second within `WHEEL_STEP_EVERY` none, and one after
/// it one; Vibration off none. It goes to the pad that stepped alone
/// (`felt_by`), every pad only where none is known.
pub(super) fn wheel_step_tick() -> Result<String, String> {
    let every = WHEEL_STEP_EVERY;
    let first = step_tick((0, 1), 1.0, None, true);
    let same = step_tick((1, 1), 2.0, None, true);
    let soon = step_tick((1, 2), 1.0 + every / 2.0, Some(1.0), true);
    let later = step_tick((1, 2), 1.0 + every, Some(1.0), true);
    let off = step_tick((0, 1), 1.0, None, false);
    let mut world = World::new();
    let pads = [world.spawn_empty().id(), world.spawn_empty().id()];
    let felt = felt_by(Some(pads[1]), &pads);
    let all = felt_by(None, &pads);
    let shake = WHEEL_STEPPED;
    check(
        first
            && !same
            && !soon
            && later
            && !off
            && felt == [pads[1]]
            && all == pads
            && (shake.strong, shake.weak, shake.seconds) == (0.0, 0.075, 0.02),
        format!(
            "landed {first}, unchanged {same}, again within {every} s {soon}, after it {later}, Vibration off {off}; the pad that stepped {felt:?} of {pads:?}, none known {all:?}; {shake:?}"
        ),
    )
}

/// Which slots of the action bar a controller reaches (`PadMap::reaches`):
/// by default slots 1 to 8, not 9 and 10; slot 9 once a button is bound to
/// it; with Second set unbound, not 5 to 8, which keep their chords.
pub(super) fn bar_reached() -> Result<String, String> {
    let reached = |map: &PadMap| BAR.map(|action| map.reaches(action));
    let default = reached(&PadMap::default());
    let nine = reached(&PadMap::with([(
        Action::Bar9,
        Some(alone(GamepadButton::DPadLeft)),
    )]));
    let unset = PadMap::with([(Action::SecondSet, None)]);
    let kept = unset.chord(Action::Bar5);
    let unset = reached(&unset);
    let want = |upto: usize, nine: bool| {
        std::array::from_fn::<bool, 10, _>(|at| at < upto || (nine && at == 8))
    };
    let no_set = std::array::from_fn::<bool, 10, _>(|at| at < 4);
    check(
        default == want(8, false) && nine == want(8, true) && unset == no_set && kept.is_some(),
        format!(
            "by default {default:?}; slot 9 bound {nine:?}; Second set unbound {unset:?}, slot 5 keeps {kept:?}"
        ),
    )
}
