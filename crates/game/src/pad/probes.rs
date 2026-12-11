//! The probes of `pad` (`kjk sim probes`, group "pad").

use super::*;
use sim::probe::check;

pub(super) fn checks() -> sim::probe::Checks {
    vec![
        ("stick rest", stick_rest()),
        ("rumble clock", rumble_clock()),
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
        ("parked axis", parked_axis()),
        ("stick step", stick_step()),
        ("keys over stick", keys_over_stick()),
        ("stick directed", stick_directed()),
        ("stick strafes", stick_strafes()),
        ("chord names", chord_names()),
        ("chords apart", chords_apart()),
        ("pad names", pad_names()),
        ("target cycle", target_cycle()),
        ("item step", item_step()),
        ("wheel bumpers", wheel_bumpers()),
        ("RB click and hold", rb_click_and_hold()),
        ("hold edges", hold_edges()),
        ("hold time setting", hold_time_setting()),
        ("menu hold time setting", menu_hold_time_setting()),
        ("hold-only chord", hold_only_chord()),
        ("click and hold on an LB chord", lb_chord_click_and_hold()),
        ("clicks not delayed", clicks_not_delayed()),
        ("menu hold sent once", menu_hold_sent_once()),
        ("modifier only held", modifier_only_held()),
        ("souls-like RB and RS", souls_like()),
        ("wheel-first preset acts as before layout 16", wheel_first()),
        ("wheel-first (alt) preset", wheel_first_alt()),
        ("block on LB", block_on_lb()),
        ("feat attack chord", feat_chord()),
        ("remapped modifier", remapped_modifier()),
        ("stick after the wheel", stick_after_wheel()),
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

/// Through bevy's own pad messages: with the power wheel's key (RB) held
/// and the wheel open, LB steps the wheel on by one entry and the wheel's
/// key stays held. LB pressed while the wheel is open neither blocks nor
/// is a layer, so A pressed with it jumps and does not use the first bar
/// slot. The wheel's badges show nothing beside the back arrow and LB
/// beside the on arrow.
fn wheel_bumpers() -> Result<String, String> {
    use GamepadButton::South;
    let (mut world, pad) = PadWorld::sampling();
    world.button(pad, RB, true);
    world.wait(HOLD_MS);
    world.0.insert_resource(crate::wheel_view::Wheel::opened());
    world.button(pad, SHIFT, true);
    let stepped = world.actions();
    let step = (
        stepped.wheel_step,
        stepped.held(Action::Wheel),
        stepped.held(Action::Block),
    );
    world.button(pad, South, true);
    let actions = world.actions();
    let layered = (actions.held(Action::Jump), actions.held(BAR[0]));
    let badges = wheel_badges(Some(&actions), None);
    let wanted = [String::new(), "kjkpad_xbox_lefttrigger".into()];
    check(
        step == (1, true, false) && layered == (true, false) && badges.as_ref() == Some(&wanted),
        format!(
            "(step, wheel key held, block held) for LB {step:?}, (jump, bar slot 1) for A with LB held {layered:?}, badges {badges:?}"
        ),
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
        ("X pressed with LB", X, true, [false, false, true]),
        ("X let go, LB still held", X, false, [false, false, false]),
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
/// the block stays held. Once LB has made a chord with X (the third bar
/// slot), it does not block again until it is let go and pressed again,
/// even after X is let go (`BLOCK_FRAMES`).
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
/// uses the first bar slot and asks for no feat attack.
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
        trigger == [true, true, false, true, false] && a == [false, false, false, false, true],
        format!(
            "(attack, block, throw, feat attack, bar slot 1) held for LB with the right trigger {trigger:?}, for LB with A {a:?}"
        ),
    )
}

/// Through bevy's own pad messages: the right stick pushed to the side
/// while the power wheel is open moves the wheel's pointer. When the wheel
/// closes with the stick still pushed, the stick turns nothing. The stick
/// turns the camera again once it has been back in its middle.
fn stick_after_wheel() -> Result<String, String> {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(crate::wheel_view::Wheel::opened());
    let look = |world: &mut PadWorld, x: f32| {
        world.across(pad, x);
        // Play reads the stick on the frame after it moved.
        world.0.update();
        world.actions().aim.x
    };
    // A stick's first change is small, so that it does not read as parked.
    look(&mut world, 0.1);
    let open = look(&mut world, 0.9);
    world.0.insert_resource(crate::wheel_view::Wheel::default());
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
    world
        .0
        .insert_resource(crate::pick_view::Picking::choosing_medpacs(slot));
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
        use bevy::input::gamepad::{GamepadConnection, GamepadConnectionEvent};
        let connection = if plugged {
            GamepadConnection::Connected {
                name: "probe".into(),
                vendor_id: None,
                product_id: None,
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
            );
            seen.0.extend(input.keys);
            seen.1.extend(input.raw);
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

/// The moves and raw input names the screens were sent (`PadWorld::screens`).
#[derive(Resource, Default)]
struct ScreenKeys(Vec<ui::input::Key>, Vec<String>);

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
        .chain(&SHARED)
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

/// No two actions share a chord but where their keys do (or a screen takes
/// the chord's other meaning), and none is the target's cycle. No LB chord
/// is on the attack's button, so the attack still works with LB held.
fn chords_apart() -> Result<String, String> {
    let shared = crate::settings::SHARES;
    let map = PadMap::default();
    let mut clashes = Vec::new();
    for (a, x) in &map.bindings {
        for (b, y) in map.bindings.iter().filter(|(b, y)| a < *b && x == *y) {
            if !shared
                .iter()
                .any(|pair| pair.contains(a) && pair.contains(b))
            {
                clashes.push(format!("{a:?} and {b:?} on {}", y.name()));
            }
        }
    }
    if let Some(attack) = map.chord(UNDER_BLOCK).filter(|attack| {
        map.modifier()
            .is_some_and(|modifier| map.on_modifier(modifier, attack.button))
    }) {
        clashes.push(format!("an LB chord on the attack's {}", attack.name()));
    }
    check(
        clashes.is_empty(),
        format!("{} chords; clashes {clashes:?}", map.bindings.len()),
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
/// `Block = LT`, `Aim`/`AltAttack = LB`, `Solo = LT+LB`, `Bar1 = LT+A`,
/// `Bar3 = LT+X`, `DuelAltAttack = LT+RT`, `QuickSave = LT+Start`), LT alone
/// blocks, LT+X uses slot 3 and suppresses Block until LT is released, LT+RT
/// attacks and sets `feat_under_block` while keeping Block held, LT+A uses
/// slot 1 without jumping even if LT is released first, LT+LB triggers Solo
/// without Aim, LB+RT both aims and attacks, LT+DPadRight does not cycle,
/// wheel badges show LT, and LT+Start in play triggers QuickSave without
/// opening the menu.
fn remapped_modifier() -> Result<String, String> {
    use GamepadButton::{
        DPadRight, LeftTrigger as Lb, LeftTrigger2 as Lt, RightTrigger2 as Rt, South as A, Start,
        West as X,
    };
    let mut settings = crate::settings::Settings::defaults();
    // Making LT the modifier alone moves Block to LT and Aim and the
    // alternate attack to LB (`Settings::migrate_pad_modifier`).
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

    // 2. LT+X -> Bar3 and suppresses Block until LT released.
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

    // 4. LT+LB -> Solo without Aim/AltAttack; LB+RT -> Aim + AltAttack + Attack.
    world.button(pad, Lt, true);
    world.button(pad, Lb, true);
    let lt_lb = world.actions();
    let solo = (
        lt_lb.held(Action::Solo),
        lt_lb.held(Action::Aim),
        lt_lb.held(Action::AltAttack),
    );
    world.button(pad, Lb, false);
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

    // 5. LT+DPadRight does not cycle target; wheel badges show LT.
    world.button(pad, Lt, true);
    world.button(pad, DPadRight, true);
    let cycled = cycled(&world.actions());
    world.button(pad, DPadRight, false);
    world.button(pad, Lt, false);
    let badges = wheel_badges(Some(&world.actions()), Some(&pad_map));
    let wanted_badges = [String::new(), "kjkpad_xbox_lefttrigger2".into()];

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
            && chord_bar3 == (true, false)
            && !after_x
            && bar1_down
            && bar1_kept == (true, false)
            && solo == (true, false, false)
            && aim_attack == (true, true, true)
            && cycled == 0
            && badges.as_ref() == Some(&wanted_badges)
            && !lt_start_keys.contains(&ui::input::Key::Back)
            && start_alone_keys.contains(&ui::input::Key::Back)
            && lt_start_raw.contains(&"Pad:Start".to_string())
            && lt_released_raw.contains(&"Released:Pad:LeftTrigger2".to_string()),
        format!(
            "lt_block={lt_block}, feat={feat:?}, chord_bar3={chord_bar3:?}, after_x={after_x}, \
             bar1=({bar1_down}, {bar1_kept:?}), solo={solo:?}, aim_attack={aim_attack:?}, \
             cycled={cycled}, badges={badges:?}, lt_start_keys={lt_start_keys:?}, \
             start_alone_keys={start_alone_keys:?}, lt_released_raw={lt_released_raw:?}"
        ),
    )
}

/// Through bevy's own pad messages and play's reading of them (`sample`): the
/// D-pad's right alone moves the target's chosen action on, and its left
/// alone moves it back, the same on every object. With LB held the D-pad's
/// right moves nothing. Once that pad has played, the target block's hint
/// names those two buttons as its own. While the keys play there is no
/// hint.
fn target_cycle() -> Result<String, String> {
    use GamepadButton::{DPadLeft, DPadRight};
    let (mut world, pad) = PadWorld::sampling();
    let keys_hint = cycle_badges(world.0.world().get_resource::<Actions>(), None);
    let cycle = |world: &mut PadWorld, shift: bool, button: GamepadButton| {
        if shift {
            world.button(pad, SHIFT, true);
        }
        world.button(pad, button, true);
        let moved = cycled(&world.actions());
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
        moved == [1, -1, 0] && keys_hint.is_none() && pad_hint.as_ref() == Some(&wanted),
        format!("moved {moved:?}; hint with the keys {keys_hint:?}, with the pad {pad_hint:?}"),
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
/// default bindings (key layout 16): LB with the D-pad's left holds the
/// camera's orbit, and let go it changes no saber style, which is on the
/// right stick's click now; LB with its right kicks; and none of them steps
/// the target's interaction. The D-pad's left alone steps it back and
/// orbits nothing. The right stick's click changes the style at once. On the keys, the left Ctrl swaps the camera's
/// shoulder and does not crouch, and the right Shift does not walk: no key
/// does what it is not bound to.
fn camera_chords() -> Result<String, String> {
    use GamepadButton::{DPadLeft, DPadRight};
    let (mut world, pad) = PadWorld::sampling();
    let read = |actions: &Actions| {
        (
            actions.held(Action::Orbit),
            actions.pressed(Action::SaberStyle),
            actions.held(Action::Kick),
            cycled(actions),
        )
    };
    world.button(pad, SHIFT, true);
    world.button(pad, DPadLeft, true);
    let orbit = read(&world.actions());
    world.button(pad, DPadLeft, false);
    let style = read(&world.actions());
    world.button(pad, DPadRight, true);
    let kick = read(&world.actions());
    world.button(pad, DPadRight, false);
    world.button(pad, SHIFT, false);
    world.button(pad, DPadLeft, true);
    let step = read(&world.actions());
    world.button(pad, DPadLeft, false);
    world.button(pad, GamepadButton::RightThumb, true);
    let stick = read(&world.actions());
    world.button(pad, GamepadButton::RightThumb, false);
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
            && kick == (false, false, true, 0)
            && step == (false, false, false, -1)
            && stick == (false, true, false, 0)
            && ctrl == [false, true, false]
            && caps == [true, false, false]
            && shift == [false, false, false]
            && walk == [false, false, true]
            && toggle == [true, true, false, false, false],
        format!(
            "LB+left {orbit:?}, let go {style:?}, LB+right {kick:?}, left alone {step:?}, \
             right stick's click {stick:?} (orbit, style, kick, step); \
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
            kind,
        };
        let chord = mod_pad_chord(pad_name)
            .ok_or_else(|| format!("default_gamepad `{pad_name}` failed to parse"))?;
        keys.push((entry.clone(), None));
        pads.push((entry, Some(chord)));
    }
    Ok((ModKeyMap { entries: keys }, ModPadMap { entries: pads }))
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
        (GamepadButton::DPadDown, 6usize, Action::Holster),   // DPadDown -> slot down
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
    // letting it go locks on to nothing: the mode has RB.
    press(&mut app, GamepadButton::RightTrigger, true);
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_secs_f32(
            (HOLD_MS + 50.0) / 1000.0,
        ));
    app.update();
    let wheel_held = app.world().resource::<Actions>().held(Action::Wheel);
    press(&mut app, GamepadButton::RightTrigger, false);
    let locked_on = app.world().resource::<Actions>().pressed(Action::LockOn);
    if wheel_held || locked_on {
        return Err(format!(
            "RB held in Classic mode: wheel held {wheel_held}, lock-on on release {locked_on}"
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

    press(&mut app, GamepadButton::Select, true);
    let select_inventory = app.world().resource::<Actions>().pressed(Action::Inventory);
    press(&mut app, GamepadButton::Select, false);
    if !select_inventory {
        return Err("non-conflicting Select -> Inventory stopped working".into());
    }

    // Switch back to JA/Advanced: Classic mode inputs stop firing and JA buttons restore.
    app.world_mut()
        .resource_mut::<ActiveCombatModes>()
        .0
        .clear();
    *app.world_mut().resource_mut::<ActiveModeCapabilities>() = ActiveModeCapabilities::default();
    for (btn, _, restored_ja) in classic_checks {
        // RB's own actions are a click (Lock-On, as it is let go) and a hold
        // (the power wheel, after `HOLD_MS`), so a tap brings back Lock-On.
        if btn == GamepadButton::RightTrigger {
            press(&mut app, btn, true);
            let fired = {
                let mod_acts = app.world().resource::<ModActions>();
                !mod_acts.pressed.is_empty() || !mod_acts.held.is_empty()
            };
            press(&mut app, btn, false);
            let lock_on = app.world().resource::<Actions>().pressed(Action::LockOn);
            if fired || !lock_on {
                return Err(format!(
                    "RB tapped did not restore JA Lock-On when switched back to JA (mod input \
                     {fired}, lock-on {lock_on})"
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

/// Lock-On pressed, and the power wheel held, as play reads them.
fn lock_and_wheel(world: &PadWorld) -> (bool, bool) {
    let actions = world.actions();
    (actions.pressed(Action::LockOn), actions.held(Action::Wheel))
}

/// With the default chords, RB clicked locks on and RB held opens the power
/// wheel, and neither does the other's job:
/// - Clicked (down for 100 ms): no frame holds the wheel, and Lock-On is
///   pressed only on the frame RB is let go, once.
/// - Held for `HOLD_MS` (200 ms): the wheel is held from then on, through
///   a long hold, and Lock-On is never pressed, not even as RB is let go.
///   The wheel lets go with RB.
fn rb_click_and_hold() -> Result<String, String> {
    let (mut world, pad) = PadWorld::sampling();
    let mut click = Vec::new();
    world.button(pad, RB, true);
    click.push(lock_and_wheel(&world));
    world.wait(100.0);
    click.push(lock_and_wheel(&world));
    world.button(pad, RB, false);
    click.push(lock_and_wheel(&world));
    world.wait(16.0);
    click.push(lock_and_wheel(&world));
    let mut hold = Vec::new();
    world.button(pad, RB, true);
    hold.push(lock_and_wheel(&world));
    world.wait(150.0);
    hold.push(lock_and_wheel(&world));
    world.wait(150.0);
    hold.push(lock_and_wheel(&world));
    for _ in 0..5 {
        world.wait(200.0);
        hold.push(lock_and_wheel(&world));
    }
    world.button(pad, RB, false);
    hold.push(lock_and_wheel(&world));
    world.wait(16.0);
    hold.push(lock_and_wheel(&world));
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
        format!("(lock-on pressed, wheel held) clicked {click:?}; held {hold:?}"),
    )
}

/// RB let go 10 ms before `HOLD_MS` is a click (Lock-On, no wheel), and RB
/// held 10 ms past it is a hold (the wheel, no Lock-On).
fn hold_edges() -> Result<String, String> {
    edges_at(None)
}

/// RB down for a moment short of the hold time, or past it, with the hold
/// time `hold_ms` (the default's when none), as the frames of
/// `lock_and_wheel` in turn: pressed, after the wait, and let go. The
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
        let mut frames = vec![lock_and_wheel(&world)];
        world.wait(down_ms);
        frames.push(lock_and_wheel(&world));
        world.button(pad, RB, false);
        frames.push(lock_and_wheel(&world));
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
            "hold time {hold} ms: (lock-on pressed, wheel held) down just short {short:?}, \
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
/// for the other. Block, on LB alone, lets go as soon as A makes a chord
/// with it, in both.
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
                (false, false, false),
                (false, false, false),
                (true, false, false),
            ]
            && hold
                == [
                    (false, false, false),
                    (false, true, false),
                    (false, false, false),
                ],
        format!("(slot 1 pressed, slot 2 held, block held) clicked {click:?}; held {hold:?}"),
    )
}

/// The default clicks with no hold on their buttons act on the frame their
/// button goes down, with no wait: A jumps, the right stick's click changes
/// the saber style, and the right trigger attacks. Holding RB for the wheel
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
            actions.pressed(Action::SaberStyle),
            actions.held(Action::Attack),
        ]);
        world.button(pad, button, false);
    }
    world.button(pad, RB, true);
    world.wait(HOLD_MS);
    world.button(pad, South, true);
    let both = (
        world.actions().pressed(Action::Jump),
        lock_and_wheel(&world),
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
            "(jump, style, attack) on A, the stick's click, RT {seen:?}; A with RB held: \
             (jump, (lock-on, wheel)) {both:?}"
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

/// The Souls-like preset's chords (Lock-On on the right stick's click,
/// Saber style on RB clicked, the power wheel on RB held). RB clicked
/// changes the style once, as it is let go, and opens no wheel. RB held
/// opens the wheel and changes no style. The right stick's click locks on
/// as it goes down.
fn souls_like() -> Result<String, String> {
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(PadMap::with([
        (Action::LockOn, Chord::named("RightThumb")),
        (Action::SaberStyle, Chord::named("RightTrigger")),
    ]));
    let read = |world: &PadWorld| {
        let actions = world.actions();
        (
            actions.pressed(Action::SaberStyle),
            actions.held(Action::Wheel),
            actions.pressed(Action::LockOn),
        )
    };
    let mut click = Vec::new();
    world.button(pad, RB, true);
    click.push(read(&world));
    world.wait(100.0);
    world.button(pad, RB, false);
    click.push(read(&world));
    let mut hold = Vec::new();
    world.button(pad, RB, true);
    world.wait(HOLD_MS);
    hold.push(read(&world));
    world.button(pad, RB, false);
    hold.push(read(&world));
    world.button(pad, GamepadButton::RightThumb, true);
    let stick = read(&world);
    world.button(pad, GamepadButton::RightThumb, false);
    check(
        click == [(false, false, false), (true, false, false)]
            && hold == [(false, true, false), (false, false, false)]
            && stick == (false, false, true),
        format!(
            "(style pressed, wheel held, lock-on pressed) RB clicked {click:?}, RB held {hold:?}, RS {stick:?}"
        ),
    )
}

/// The Wheel-first preset's chords, the defaults before key layout 16, act as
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

/// The Wheel-first (alt) preset's chords: Wheel-first with Saber style and
/// Lock-On swapped. RB opens the power wheel as it goes down. The right
/// stick's click changes the saber style as it goes down. LB with the
/// D-pad's left clicked locks on as it is let go, and held for `HOLD_MS` it
/// orbits until let go and locks nothing on.
fn wheel_first_alt() -> Result<String, String> {
    use GamepadButton::{DPadLeft, RightThumb};
    let (mut world, pad) = PadWorld::sampling();
    world.0.insert_resource(PadMap::with([
        (Action::LockOn, Chord::named("LB+DPadLeft")),
        (Action::Wheel, Chord::named("RightTrigger")),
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
    world.button(pad, RB, true);
    let wheel = read(&world);
    world.button(pad, RB, false);
    world.button(pad, RightThumb, true);
    let style = read(&world);
    world.button(pad, RightThumb, false);
    world.button(pad, SHIFT, true);
    let mut clicked = Vec::new();
    world.button(pad, DPadLeft, true);
    clicked.push(read(&world));
    world.wait(100.0);
    world.button(pad, DPadLeft, false);
    clicked.push(read(&world));
    let mut held = Vec::new();
    world.button(pad, DPadLeft, true);
    world.wait(HOLD_MS + 50.0);
    held.push(read(&world));
    world.button(pad, DPadLeft, false);
    held.push(read(&world));
    world.button(pad, SHIFT, false);
    let none = (false, false, false, false);
    check(
        wheel == (true, false, false, false)
            && style == (false, false, false, true)
            && clicked == [none, (false, true, false, false)]
            && held == [(false, false, true, false), none],
        format!(
            "(wheel held, lock-on pressed, orbit held, style pressed) RB {wheel:?}, RS \
             {style:?}, LB with the D-pad's left clicked {clicked:?}, held {held:?}"
        ),
    )
}
