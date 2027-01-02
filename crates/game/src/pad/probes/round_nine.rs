//! What the mods' inputs, a join request's answers and Classic do on the
//! controller where two of them meet, each checked here so that it stays so.

use super::*;
use crate::combat_modes::{ActiveCombatModes, ActiveModeCapabilities, CombatModeIds};
use bevy::ecs::system::RunSystemOnce;
use sim::hooks::{ModeCaps, SimModeSpec};

/// A pad's world with the inputs of one mod that acts in every mode, each on
/// its button (`inputs`), read as the settings have them.
fn with_mod(inputs: &[&str]) -> (PadWorld, Entity) {
    let (mut world, pad) = PadWorld::sampling();
    let entries = (inputs.iter().zip(0..))
        .map(|(on, tag)| session::mod_hooks::ResolvedModInput {
            mod_id: "zed.horn".into(),
            mod_name: "Horn".into(),
            mod_index: 0,
            input_id: format!("horn_{tag}"),
            name: "Horn".into(),
            setting_key: format!("modkey.zed.horn.horn_{tag}"),
            default_key: None,
            default_gamepad: Some((*on).into()),
            default_gamepad_guns: None,
            kind: session::mod_hooks::ResolvedModInputKind::View { tag },
        })
        .collect();
    let inputs = session::mod_hooks::ModInputs {
        entries,
        ..Default::default()
    };
    let settings = crate::settings::Settings::defaults();
    world
        .0
        .insert_resource(settings.mod_pads(&inputs))
        .insert_resource(settings.mod_keys(&inputs));
    (world, pad)
}

/// Holds `first` in turn, then presses the last button for `ms` in frames of
/// 16 ms and lets it go: how many times each of `actions` was pressed, and the
/// mod inputs pressed, in order.
fn press_seen(
    world: &mut PadWorld,
    pad: Entity,
    (first, last): (&[GamepadButton], GamepadButton),
    ms: f32,
    actions: &[Action],
) -> (Vec<usize>, Vec<usize>) {
    let mut seen = (vec![0; actions.len()], Vec::new());
    let mut look = |world: &PadWorld| {
        let read = world.actions();
        for (count, action) in seen.0.iter_mut().zip(actions) {
            *count += usize::from(read.pressed(*action));
        }
        (seen.1).extend(&world.0.world().resource::<ModActions>().pressed);
    };
    for button in first {
        world.button(pad, *button, true);
        look(world);
        world.wait(16.0);
        look(world);
    }
    world.button(pad, last, true);
    look(world);
    for _ in 0..(ms / 16.0) as usize {
        world.wait(16.0);
        look(world);
    }
    world.button(pad, last, false);
    look(world);
    for button in first {
        world.button(pad, *button, false);
        look(world);
    }
    world.wait(300.0);
    look(world);
    seen
}

/// A mod's input on LT with X held, a modifier that none of the game's own
/// chords has, begins once as the Hold Time is reached, and one on LT with X
/// beside it begins once on a tap. Use, on X alone, does nothing in either.
pub(super) fn mod_own_modifier() -> Result<String, String> {
    use GamepadButton::{LeftTrigger2, West};
    let run = |ms: f32, inputs: &[&str]| {
        let (mut world, pad) = with_mod(inputs);
        press_seen(&mut world, pad, (&[LeftTrigger2], West), ms, &[Action::Use])
    };
    let alone = run(400.0, &["LT+X:Hold"]);
    let held = run(400.0, &["LT+X", "LT+X:Hold"]);
    let tapped = run(64.0, &["LT+X", "LT+X:Hold"]);
    check(
        alone == (vec![0], vec![0]) && held == (vec![0], vec![1]) && tapped == (vec![0], vec![0]),
        format!(
            "(Use, the mod's inputs) the hold alone {alone:?}; beside a tap's, held {held:?}, tapped {tapped:?}"
        ),
    )
}

/// A mod's inputs on LB with B (0) and on B alone (1) each act on their own
/// buttons, and neither does on a press that uses slot 6 (LB and RB held, B)
/// or that steps the open power wheel.
pub(super) fn mod_beside_set_and_wheel() -> Result<String, String> {
    use GamepadButton::East;
    let run = |first: &[GamepadButton], open: bool| {
        let (mut world, pad) = with_mod(&["LB+B", "B"]);
        if open {
            world.0.insert_resource(crate::hud_api::ActionWheelState {
                open: true,
                ..Default::default()
            });
        }
        let seen = press_seen(&mut world, pad, (first, East), 48.0, &[Action::Bar6]);
        (seen.0[0], seen.1)
    };
    let shifted = run(&[SHIFT], false);
    let plain = run(&[], false);
    let set = run(&[SHIFT, RB], false);
    let wheel = run(&[], true);
    let wheel_shifted = run(&[SHIFT], true);
    check(
        shifted == (0, vec![0])
            && plain == (0, vec![1])
            && set == (1, vec![])
            && wheel == (0, vec![])
            && wheel_shifted == (0, vec![]),
        format!(
            "(slot 6, the mod's inputs) LB + B {shifted:?}, B {plain:?}, LB + RB + B {set:?}; in the open wheel B {wheel:?}, LB + B {wheel_shifted:?}"
        ),
    )
}

/// A join request's answer, or Leave, on LB with RT leaves the attack made
/// while blocking there while nothing asks. While a request asks, Accept has
/// those buttons, and the character does not attack.
pub(super) fn answers_leave_attack() -> Result<String, String> {
    use GamepadButton::RightTrigger2;
    let run = |action: Action, request: bool| {
        let (mut world, pad) = PadWorld::sampling();
        world
            .0
            .insert_resource(PadMap::with([(action, Some(shifted(RightTrigger2)))]))
            .insert_resource(Asked {
                request,
                ready: false,
            });
        let pressed = press_seen(
            &mut world,
            pad,
            (&[SHIFT], RightTrigger2),
            48.0,
            &[Action::Attack, Action::AcceptCall],
        );
        pressed.0
    };
    let quiet = [
        Action::AcceptCall,
        Action::EndCall,
        Action::LeaveTalk,
        Action::Ready,
    ]
    .map(|action| run(action, false));
    let asked = run(Action::AcceptCall, true);
    check(
        quiet.iter().all(|seen| *seen == [1, 0]) && asked == [0, 1],
        format!(
            "(attack, accept) with Accept, Decline, Leave and Ready on LB + RT {quiet:?}; Accept there while a request asks {asked:?}"
        ),
    )
}

/// Accept's second button (LB with RB) answers a join request and does not
/// kick too, and its third (LB with the right stick's click) does not lock on
/// too. With no request asking, each does what comes through the block.
pub(super) fn answers_any_button() -> Result<String, String> {
    use GamepadButton::RightThumb;
    let run = |button: GamepadButton, request: bool| {
        let (mut world, pad) = PadWorld::sampling();
        let more = vec![shifted(RB), shifted(RightThumb)];
        world
            .0
            .insert_resource(PadMap::default().with_more(true, [(Action::AcceptCall, more)]))
            .insert_resource(Asked {
                request,
                ready: false,
            });
        press_seen(
            &mut world,
            pad,
            (&[SHIFT], button),
            64.0,
            &[Action::AcceptCall, Action::Kick, Action::LockOn],
        )
        .0
    };
    let asked = [run(RB, true), run(RightThumb, true)];
    let quiet = [run(RB, false), run(RightThumb, false)];
    check(
        asked == [[1, 0, 0], [1, 0, 0]] && quiet == [[0, 1, 0], [0, 0, 1]],
        format!("(accept, kick, lock on) asked {asked:?}, with none asking {quiet:?}"),
    )
}

/// Classic's spec and id, on, with KOTOR's controls.
fn classic_on(world: &mut PadWorld) {
    let ids = CombatModeIds([(0, "kjk.kotor.classic_rtwp".to_string())].into());
    let classic = SimModeSpec {
        mod_index: 0,
        caps: ModeCaps::COMBAT_ACTION | ModeCaps::KOTOR_HUD | ModeCaps::KOTOR_CONTROLS,
        ground_nav: true,
        switchable: true,
    };
    let caps = ActiveModeCapabilities::of(&[classic], &[0], &ids);
    world
        .0
        .insert_resource(ids)
        .insert_resource(ActiveCombatModes(vec!["kjk.kotor.classic_rtwp".into()]))
        .insert_resource(caps);
}

/// In Classic, X held on a lock does Security once, and with a mod's input on
/// X it does the mod's alone.
pub(super) fn classic_security_or_mod() -> Result<String, String> {
    use GamepadButton::West;
    let run = |inputs: &[&str]| {
        let (mut world, pad) = with_mod(inputs);
        classic_on(&mut world);
        world.0.insert_resource(lock_target(true));
        press_seen(
            &mut world,
            pad,
            (&[], West),
            400.0,
            &[Action::Use, Action::Security],
        )
    };
    let free = run(&[]);
    let taken = run(&["X"]);
    check(
        free == (vec![0, 1], vec![]) && taken == (vec![0, 0], vec![0]),
        format!("(Use and Security, the mod's inputs) without a mod {free:?}, with one {taken:?}"),
    )
}

/// In a minigame Classic's own inputs read no button and take none: A is
/// Jump (a swoop's gears) and RT the attack (its guns), on a pad as with
/// Classic off. Outside one the mode has both.
pub(super) fn classic_leaves_minigame() -> Result<String, String> {
    use GamepadButton::{RightTrigger2, South};
    let arena = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let (keys, pads) = rtwp_mod_inputs()?;
    let run = |minigame: bool, button: GamepadButton| {
        let (mut world, pad) = PadWorld::sampling();
        classic_on(&mut world);
        let mut snapshot = arena.clone();
        snapshot.minigame = minigame.then(sim::minigame::Course::default);
        world
            .0
            .insert_resource(keys.clone())
            .insert_resource(pads.clone())
            .insert_resource(crate::sim_host::PresentedSnapshot(
                sim::Presented::new(snapshot),
                Vec::new(),
            ));
        let (pressed, own) = press_seen(
            &mut world,
            pad,
            (&[], button),
            48.0,
            &[Action::Jump, Action::Attack],
        );
        (pressed, own.len())
    };
    let race = [run(true, South), run(true, RightTrigger2)];
    let play = [run(false, South), run(false, RightTrigger2)];
    check(
        race == [(vec![1, 0], 0), (vec![0, 1], 0)] && play == [(vec![0, 0], 1), (vec![0, 0], 1)],
        format!(
            "(jump and attack, Classic's inputs) on A and RT in a minigame {race:?}, in play {play:?}"
        ),
    )
}

/// The games' `<Equip>` and `<Inventory>` name a button of the pad in play:
/// View, which opens the equipment, for both by default, as the inventory has
/// no button; the inventory's own once it has one; and its button for both
/// where the equipment has none. At the keyboard each names its own key, and
/// the other page's where it has none.
pub(super) fn page_tokens() -> Result<String, String> {
    use GamepadButton::{DPadUp, Select};
    let named = |map: PadMap, device: Device| -> Result<[String; 2], String> {
        let (mut world, _) = PadWorld::sampling();
        let world = world.0.world_mut();
        world.insert_resource(map);
        world.insert_resource(Actions {
            device,
            ..Actions::default()
        });
        world
            .run_system_once(|prompts: Prompts| {
                ["Equip", "Inventory"].map(|token| prompts.token(token, None).unwrap_or_default())
            })
            .map_err(|why| why.to_string())
    };
    let pad = Device::Pad(PadKind::Xbox);
    let chord = |button| PadKind::Xbox.chord(alone(button));
    let usual = named(PadMap::default(), pad)?;
    let both = named(
        PadMap::with([(Action::Inventory, Some(alone(DPadUp)))]),
        pad,
    )?;
    let moved = named(
        PadMap::with([
            (Action::Equipment, None),
            (Action::Inventory, Some(alone(Select))),
        ]),
        pad,
    )?;
    let keys = named(PadMap::default(), Device::Keys)?;
    let key = |action| -> String {
        let shown = KeyMap::defaults().shown(action);
        shown.into_iter().map(char::from).collect()
    };
    let inventory = key(Action::Inventory);
    let equipment = match KeyMap::defaults().input(Action::Equipment) {
        Some(_) => key(Action::Equipment),
        None => inventory.clone(),
    };
    check(
        usual == [chord(Select), chord(Select)]
            && both == [chord(Select), chord(DPadUp)]
            && moved == [chord(Select), chord(Select)]
            && keys == [equipment, inventory],
        format!(
            "(Equip, Inventory) on a pad {usual:?}, with the inventory on D-pad up {both:?}, with it alone on View {moved:?}; at the keyboard {keys:?}"
        ),
    )
}

/// One controller seen as two pads times a hold as long as one pad does: a
/// press of two thirds of the Hold Time is sent to the screens as no hold.
pub(super) fn menu_hold_two_pads() -> Result<String, String> {
    use ui::screens::key_mapping::HELD_RAW;
    let (mut world, first) = PadWorld::screens();
    let second = world.0.world_mut().spawn_empty().id();
    world.plug(second, true);
    world.screen_raw(1);
    let hold = HOLD_MS / 1000.0 / SCREEN_FRAME;
    let run = |world: &mut PadWorld, frames: usize| {
        world.button(first, RB, true);
        world.button(second, RB, true);
        let raw = world.screen_raw(frames);
        world.button(first, RB, false);
        world.button(second, RB, false);
        world.screen_raw(2);
        raw.iter().filter(|name| name.starts_with(HELD_RAW)).count()
    };
    let short = run(&mut world, (hold * 2.0 / 3.0) as usize);
    let long = run(&mut world, hold as usize + 3);
    check(
        short == 0 && long >= 1,
        format!("holds sent: {short} for two thirds of the Hold Time, {long} past it"),
    )
}
