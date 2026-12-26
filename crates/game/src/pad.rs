//! Gamepads in play, and the keys beside them: every frame the keys (as
//! the key map binds them) and the pads (as the pad map binds them) are
//! read once into `Actions`, which play, the screens' hotkeys and the HUD's
//! prompts all read. A pad's left stick moves as far as it is pushed (the
//! sim scales the step by the command's axes, walking below
//! `WALK_AXIS`), its right stick turns the view at a rate, faster the
//! longer it is held over. The triggers attack. RB held opens the power
//! wheel, and LB held blocks.
//! The mouse's buttons are bindings as the keys are (`settings::Input`).
//!
//! A pad has two layers (`Layer`): its buttons alone, and its buttons with
//! LB held, which use the action bar and the actions the first layer has no
//! room for. LB is both the second layer's button and, alone, Block by
//! default. RB is no layer. While a screen, a conversation or a movie has
//! the pad, play sees none
//! of it. The screens read it instead (`ui_input`, `dialogue_view`). What
//! is still held when they let it go is taken (`swallow`), so the A that
//! closed a screen does not make the character jump.
//!
//! A stick axis whose first change since its pad connected lands off its
//! middle counts only once it has come back to the middle (`Settle`): a controller that is no gamepad
//! (a flight throttle, pedals) shows up as one, its parked axis read as a
//! stick, and would otherwise turn the view or walk on its own.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::input::gamepad::{
    Gamepad, GamepadAxis, GamepadAxisChangedEvent, GamepadButton, GamepadRumbleIntensity,
    GamepadRumbleRequest,
};
use bevy::prelude::*;

use sim::combat::bar::{Bar, Content};
use sim::combat::items::Shelf;

use crate::input_devices::{Echoes, Reading, Source};
use crate::settings::{Action, BAR, Input, KeyMap, Mods};

/// LB, the default button held for a chord's second layer, which has the
/// action bar. LB alone may also be bound to one action, Block by default.
pub(crate) const DEFAULT_MODIFIER: GamepadButton = GamepadButton::LeftTrigger;
/// Alias used by pad probes.
pub(crate) const SHIFT: GamepadButton = DEFAULT_MODIFIER;

/// RB, the power wheel's button by default. It is an ordinary button and no
/// layer.
pub(crate) const RB: GamepadButton = GamepadButton::RightTrigger;

/// A pad binding: a button, alone or with a modifier button held (`modifier`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub modifier: Option<GamepadButton>,
    pub button: GamepadButton,
}

const fn alone(button: GamepadButton) -> Chord {
    Chord {
        modifier: None,
        button,
    }
}

const fn shifted(button: GamepadButton) -> Chord {
    Chord {
        modifier: Some(DEFAULT_MODIFIER),
        button,
    }
}

/// Whether a chord's name (`RightTrigger`, `LB+RightTrigger`) has RB as its
/// button. Before layout 4 RB was free, and layout 4 held it for the action
/// bar's layer, so a file of a layout before 4 drops such chords
/// (`bar_layout`).
pub(crate) fn names_rb(chord: &str) -> bool {
    chord.rsplit('+').next() == Some(button_name(RB).as_str())
}

/// Each action's default chord. Movement is the left stick's; Walk is how
/// far it is pushed. Two actions share a chord where their keys do (Ready
/// and Accept on Y, Follow and End on N) or where the screens take the
/// chord's other meaning (Leave on a conversation or a watched pazaak
/// table, Crouch in play). Start opens the menu and Select the inventory,
/// whose bumpers step through the other tabs, so the journal, map, party
/// and abilities have no chord of their own. The two hands, quick load,
/// the view, a break (the menu's too) and the bug report stay the
/// keyboard's.
///
/// RB held alone keeps the power wheel open. LB held alone blocks. A player
/// may rebind both, as every other action. LB is also the layer's button,
/// so a chord with LB held is named `LB+` and another button. LB held with
/// A, B, X or Y uses the action bar's first four slots. LB held with the
/// right trigger attacks while the block is held (`UNDER_BLOCK`), which
/// aims the block. The D-pad's left and right turn the target's action
/// (Swap to previous and next interaction), as KOTOR's pad does. The right
/// stick's click locks the camera onto an enemy, or lets go of it
/// (`lock_on`). The camera's orbit, which the right stick's click used to
/// hold, is LB with the D-pad's left, and Saber style shares it, as both
/// shared the stick's click: holding it orbits and its stick pushed up or
/// down zooms, and tapping it changes the style as it is let go
/// (`TAP_ON_ORBIT`). LB with the D-pad's right kicks.
///
/// The left trigger is both the alternate attack and Aim. LB held with the
/// right trigger is also the saber throw, kata and ranged feat action
/// (`HELD_UNDER_BLOCK`). The weapon in hand picks which one counts, because
/// a blaster aims and makes the feat attack, and a blade uses the alternate
/// attack and attacks while blocking.
const PAD: [(Action, Chord); 33] = {
    use GamepadButton::*;
    [
        (Action::Attack, alone(RightTrigger2)),
        (Action::AltAttack, alone(LeftTrigger2)),
        (Action::Aim, alone(LeftTrigger2)),
        (Action::DuelAltAttack, shifted(RightTrigger2)),
        (Action::Kick, shifted(DPadRight)),
        (Action::Jump, alone(South)),
        (Action::Crouch, alone(East)),
        (Action::LeaveTalk, alone(East)),
        (Action::Use, alone(West)),
        (Action::PreviousInteraction, alone(DPadLeft)),
        (Action::NextInteraction, alone(DPadRight)),
        (Action::Leader, alone(North)),
        (Action::Stealth, alone(LeftThumb)),
        (Action::LockOn, alone(RightThumb)),
        (Action::Wheel, alone(RB)),
        (Action::Block, alone(SHIFT)),
        (Action::Inventory, alone(Select)),
        (Action::NextFeat, alone(DPadUp)),
        (Action::Holster, alone(DPadDown)),
        (Action::Bar1, shifted(South)),
        (Action::Bar2, shifted(East)),
        (Action::Bar3, shifted(West)),
        (Action::Bar4, shifted(North)),
        (Action::SwitchWeapons, shifted(DPadUp)),
        (Action::Security, shifted(DPadDown)),
        (Action::Solo, shifted(LeftTrigger2)),
        (Action::Form, shifted(LeftThumb)),
        (Action::Follow, shifted(RightThumb)),
        (Action::Orbit, shifted(DPadLeft)),
        (Action::SaberStyle, shifted(DPadLeft)),
        (Action::QuickSave, shifted(Start)),
        (Action::Ready, shifted(Select)),
        (Action::SandboxPicker, shifted(RB)),
    ]
};

/// The action whose first-layer chord also works with LB held, as long as
/// no LB chord uses the same button. By default it is the attack on the
/// right trigger. With LB held it is the attack made while blocking, which
/// the combat rules take as aiming the block.
const UNDER_BLOCK: Action = Action::Attack;

/// The action whose LB chord may be the chord of the attack made while
/// blocking: LB held with `UNDER_BLOCK`'s button. By default it is the saber
/// throw, kata and ranged feat action on LB with the right trigger. While
/// its chord is on that button (`PadMap::under_block_too`), the chord does
/// not stop the attack under the block, and it does not count as a chord
/// that lets go of the block (`PadMap::on_lb`). The chord then makes only
/// the feat attack of a blaster (`Actions::feat_under_block`), because a
/// blade attacks while it blocks there and throws nothing.
const HELD_UNDER_BLOCK: Action = Action::DuelAltAttack;

/// The action that shares the orbit's chord (`PAD`): it fires as the chord
/// is let go, unless the stick turned the camera meanwhile.
const TAP_ON_ORBIT: Action = Action::SaberStyle;

/// The chords that answer a join request, beside `PAD`'s Ready and Follow
/// (an action has one chord there).
const SHARED: [(Action, Chord); 2] = [
    (Action::AcceptCall, shifted(GamepadButton::Select)),
    (Action::EndCall, shifted(GamepadButton::RightThumb)),
];

/// The chords of Swap to previous and next interaction as the target block
/// shows them: back, then on, drawn as the buttons of the pad that plays.
/// None while the keys play (the mouse wheel has no hint), or while either
/// action has no chord.
pub(crate) fn cycle_badges(
    actions: Option<&Actions>,
    pad_map: Option<&PadMap>,
) -> Option<[String; 2]> {
    let Device::Pad(kind) = actions?.device else {
        return None;
    };
    let map = pad_map.unwrap_or_else(|| PadMap::defaults());
    let back = map.chord(Action::PreviousInteraction)?;
    let on = map.chord(Action::NextInteraction)?;
    Some([back, on].map(|chord| ui::icons::pad_texture(kind.key(), &chord.name())))
}

/// The power wheel's bumper badges as the wheel shows them beside its two
/// arrows: back, then on, drawn as the buttons of the pad that plays. No
/// bumper steps back, so the back badge is an empty name, which draws
/// nothing. The configured modifier button steps on (unless the wheel
/// itself is bound to it). None while the keys play (the mouse wheel has
/// no hint).
pub fn wheel_badges(actions: Option<&Actions>, pad_map: Option<&PadMap>) -> Option<[String; 2]> {
    let Device::Pad(kind) = actions?.device else {
        return None;
    };
    let map = pad_map.unwrap_or_else(|| PadMap::defaults());
    let step = map.modifier();
    let on = if map.chord(Action::Wheel) == Some(alone(step)) {
        String::new()
    } else {
        ui::icons::pad_texture(kind.key(), &alone(step).name())
    };
    Some([String::new(), on])
}

/// A button's name as the settings file keeps it (`South`, `DPadUp`).
pub fn button_name(button: GamepadButton) -> String {
    format!("{button:?}")
}

/// Whether `button` is a standard gamepad button (`BUTTONS`) that a chord or
/// the key mapping screen may bind. Bevy 0.20 surfaces unmapped controller
/// inputs as `GamepadButton::Other(code)` (for instance, DualShock 4 and
/// DualSense emit `Other(6)` / `Other(7)` on Windows WGI — and platform-specific
/// raw codes elsewhere — on a light pull of L2/R2 before `LeftTrigger2` /
/// `RightTrigger2`), which must not be captured as bindings.
pub(crate) fn is_bindable(button: GamepadButton) -> bool {
    BUTTONS.contains(&button)
}

/// Whether `button` is a mapped standard button rather than an unmapped raw
/// code (`GamepadButton::Other`).
pub(crate) fn is_known(button: GamepadButton) -> bool {
    !matches!(button, GamepadButton::Other(_))
}

/// The buttons a chord may name.
const BUTTONS: [GamepadButton; 17] = {
    use GamepadButton::*;
    [
        South,
        East,
        West,
        North,
        LeftTrigger,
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

impl Chord {
    /// As the settings file keeps it: `South`, `RightTrigger`, `LB+South`,
    /// `LeftTrigger2+South`.
    pub fn name(self) -> String {
        let button = button_name(self.button);
        match self.modifier {
            Some(DEFAULT_MODIFIER) => format!("LB+{button}"),
            Some(modifier) => format!("{}+{button}", button_name(modifier)),
            None => button,
        }
    }

    /// The chord a name names (`Chord::name`), if it names one. Every button
    /// may be bound alone, and any button in `BUTTONS` may be a modifier for
    /// another distinct button (`LB+South`, `LeftTrigger2+South`). A button
    /// with itself (`LB+LeftTrigger`), or legacy `RB+...` from layout 4,
    /// names no chord.
    pub fn named(name: &str) -> Option<Chord> {
        let find_button = |btn: &str| {
            BUTTONS
                .iter()
                .copied()
                .find(|candidate| button_name(*candidate) == btn)
        };
        if let Some((mod_part, btn_part)) = name.split_once('+') {
            let modifier = if mod_part == "LB" {
                DEFAULT_MODIFIER
            } else {
                find_button(mod_part)?
            };
            let button = find_button(btn_part).filter(|button| *button != modifier)?;
            Some(Chord {
                modifier: Some(modifier),
                button,
            })
        } else {
            let button = find_button(name)?;
            Some(Chord {
                modifier: None,
                button,
            })
        }
    }
}

/// Which chords do what, and which button is the configured chord modifier.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct PadMap {
    pub(crate) bindings: BTreeMap<Action, Chord>,
    modifier: GamepadButton,
}

impl Default for PadMap {
    fn default() -> PadMap {
        PadMap {
            bindings: PAD.iter().chain(&SHARED).copied().collect(),
            modifier: DEFAULT_MODIFIER,
        }
    }
}

impl PadMap {
    /// The defaults, made once: for a frame read with no settings in place
    /// (`kjk sim view`, a headless run).
    pub fn defaults() -> &'static PadMap {
        static DEFAULTS: std::sync::LazyLock<PadMap> = std::sync::LazyLock::new(PadMap::default);
        &DEFAULTS
    }

    /// The defaults with `bound` over them (`pad.<action>` in the settings,
    /// by the action's settings name); `None` there unbinds it.
    pub fn with(bound: impl IntoIterator<Item = (Action, Option<Chord>)>) -> PadMap {
        PadMap::with_modifier(DEFAULT_MODIFIER, bound)
    }

    /// `with` using `modifier` as the configured chord modifier button.
    pub fn with_modifier(
        modifier: GamepadButton,
        bound: impl IntoIterator<Item = (Action, Option<Chord>)>,
    ) -> PadMap {
        let mut map = PadMap {
            modifier,
            ..PadMap::default()
        };
        for (action, chord) in bound {
            match chord {
                Some(chord) => map.bindings.insert(action, chord),
                None => map.bindings.remove(&action),
            };
        }
        map
    }

    /// The configured chord modifier button (`LeftTrigger` / LB by default).
    pub fn modifier(&self) -> GamepadButton {
        self.modifier
    }

    pub fn chord(&self, action: Action) -> Option<Chord> {
        self.bindings.get(&action).copied()
    }

    /// Whether any chord bound to `Start` has its modifier held on `pad`
    /// (e.g. `LB+Start` or `LeftTrigger2+Start` for Quick save).
    pub(crate) fn is_start_chord_held(&self, pad: &Gamepad) -> bool {
        self.bindings.values().any(|chord| {
            chord.button == GamepadButton::Start
                && chord.modifier.is_some_and(|modifier| pad.pressed(modifier))
        })
    }

    /// Whether an action is bound to `button` with `modifier` held. Such a
    /// button does not fall through to `UNDER_BLOCK` while `modifier` is
    /// held, and pressing it with `modifier` makes a chord
    /// (`Pressed::chorded`). The chord of `HELD_UNDER_BLOCK` does not count
    /// while it is on the attack's button (`under_block_too`).
    fn on_modifier(&self, modifier: GamepadButton, button: GamepadButton, sandbox: bool) -> bool {
        self.bindings.iter().any(|(action, chord)| {
            (sandbox
                || !matches!(
                    action,
                    Action::SandboxPicker | Action::SandboxGod | Action::Noclip
                ))
                && !self.under_block_too(*action, *chord)
                && chord.modifier == Some(modifier)
                && chord.button == button
        })
    }

    /// Whether `chord` is `HELD_UNDER_BLOCK`'s and is the block button held
    /// with the button of `UNDER_BLOCK`'s first-layer chord, so that it is
    /// also the chord of the attack made while blocking.
    fn under_block_too(&self, action: Action, chord: Chord) -> bool {
        action == HELD_UNDER_BLOCK
            && chord.modifier.is_some()
            && self.chord(Action::Block) == chord.modifier.map(alone)
            && self.chord(UNDER_BLOCK) == Some(alone(chord.button))
    }

    /// Which modifier button (if any) applies to a fresh press of `button` on
    /// `pad`. Prefers a held modifier that actually forms a chord with
    /// `button` (starting with the configured `self.modifier`), then falls
    /// back to `self.modifier` if it is held so `self.modifier` stays a
    /// dedicated second layer (suppressing the `Alone` bindings, except
    /// `UNDER_BLOCK`).
    fn chord_modifier_for(&self, pad: &Gamepad, button: GamepadButton) -> Option<GamepadButton> {
        if pad.pressed(self.modifier)
            && button != self.modifier
            && self
                .bindings
                .values()
                .any(|chord| chord.modifier == Some(self.modifier) && chord.button == button)
        {
            return Some(self.modifier);
        }
        if let Some(modifier) = self.bindings.values().find_map(|chord| {
            chord
                .modifier
                .filter(|&m| m != button && pad.pressed(m) && chord.button == button)
        }) {
            return Some(modifier);
        }
        (pad.pressed(self.modifier) && button != self.modifier).then_some(self.modifier)
    }
}

/// The default look speed (degrees a second across at the stick's edge),
/// the middle of the options' Look Speed. With the stick held at its edge
/// and the boost (`BOOST`) grown over `BOOST_SECONDS`, the view turns a
/// full circle in 1.8 seconds, measured in play (`ui stick 1 0`) from the
/// press, the frame before the view first moves (about 70 ms) included.
/// The options run from 0.4 to 1.6 times it, about 71 to 283. ADS turns at
/// `ADS` of it by default.
pub(crate) const TURN: f32 = 177.0;

/// The default ADS look speed (`PadFeel::ads`): down the sights the stick
/// turns the view at this share of its speed from the hip (the options' ADS
/// Look Speed, 100%): `ZOOM_MATCHED`, at which a push moves the view across
/// the screen as fast down the sights as from the hip, whatever the zoom.
pub(crate) const ADS: f32 = ZOOM_MATCHED;

/// The ADS look speed at which a turn down the sights matches the sights'
/// zoom (`aimed_turn`): the view crosses the screen as fast as from the hip,
/// for the sights' zoom now (75%, `camera_tune::AIM_FOV`) or any deeper
/// one (a scope). Every other setting is a share of that matched speed: at
/// 150% the view crosses the screen half as fast again as from the hip. The
/// turn's boost at the stick's edge (`BOOST`) is the same share both ways,
/// so it keeps the match.
pub(crate) const ZOOM_MATCHED: f32 = 1.0;

/// How a pad turns the view and how far its sticks rest.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct PadFeel {
    /// Degrees a second the view turns across at the stick's edge.
    pub turn: f32,
    pub invert: bool,
    /// How far a stick is pushed before it counts (0 to 1).
    pub dead: f32,
    pub rumble: bool,
    /// How fast the right stick turns the view with the gun raised to aim
    /// down its sights, as a share of the speed that matches the sights' zoom
    /// (`aimed_turn`): 1 (the default, `ADS`) crosses the screen as fast as
    /// from the hip.
    pub ads: f32,
    /// How the right stick's push becomes a turn (`LookCurve`).
    pub curve: LookCurve,
    /// The pad's Crouch chord toggles crouching on and off (Crouch
    /// (toggle)) instead of crouching while held: the controller page's
    /// "Toggle crouch", off by default.
    pub crouch_toggle: bool,
}

/// The Non-linear look curve (`LookCurve::NonLinear`): the share of the turn
/// that grows evenly with the push, and the power of the rest.
const NONLINEAR_LINEAR: f32 = 0.15;
const NONLINEAR_POWER: f32 = 2.6;

/// How the right stick's push (0 to 1, past the dead middle) becomes the
/// speed it turns the view at, as a share of `PadFeel::turn`: the options'
/// Look Curve, Non-linear by default, as in Battlefield.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LookCurve {
    /// The push itself: the speed grows evenly across the stick.
    Linear,
    /// After Battlefield's Non-linear, as players describe it (its numbers
    /// are not published): mostly the push to the 2.6th power, slow and
    /// fine through the middle and quickening hard toward the edge, with a
    /// little of the push itself (`NONLINEAR_LINEAR`) so the smallest push
    /// still answers at once. A half push turns at 22% of the full speed.
    #[default]
    NonLinear,
    /// The push cubed: finer still near the middle, the speed held back
    /// until the stick nears its edge.
    Exponential,
}

impl LookCurve {
    /// The curve a setting names (`linear`, `nonlinear`, `exponential`):
    /// Non-linear for anything else.
    pub fn named(name: &str) -> LookCurve {
        match name {
            "linear" => LookCurve::Linear,
            "exponential" => LookCurve::Exponential,
            _ => LookCurve::NonLinear,
        }
    }

    /// What a push of `length` (0 to 1) is multiplied by for the turn: the
    /// turn's speed is `length` times this.
    fn factor(self, length: f32) -> f32 {
        match self {
            LookCurve::Linear => 1.0,
            LookCurve::NonLinear => {
                NONLINEAR_LINEAR + (1.0 - NONLINEAR_LINEAR) * length.powf(NONLINEAR_POWER - 1.0)
            }
            LookCurve::Exponential => length * length,
        }
    }
}

impl Default for PadFeel {
    fn default() -> PadFeel {
        PadFeel {
            turn: TURN,
            invert: false,
            dead: 0.13,
            rumble: true,
            ads: ADS,
            curve: LookCurve::NonLinear,
            crouch_toggle: false,
        }
    }
}

/// The view turns up and down this much of its turn across.
const PITCH_SHARE: f32 = 0.65;

/// Held at the stick's edge, the turn grows by this share of itself over
/// `BOOST_SECONDS` (a long turn speeds up; aiming near stays fine): 20%,
/// near Battlefield's default aim acceleration (20 of 100).
const BOOST: f32 = 0.2;
const BOOST_SECONDS: f32 = 0.45;
const EDGE: f32 = 0.92;

/// The stick past this is all the way over (worn sticks never reach 1).
const OUTER: f32 = 0.95;

/// The least band a push grows across past the dead zone (`rest`).
const LEAST_SPAN: f32 = 0.001;

/// `stick` with the dead middle taken out, its length rescaled from there
/// to the edge (0 to 1), its direction kept.
pub(crate) fn rest(stick: Vec2, dead: f32) -> Vec2 {
    let length = stick.length();
    // A dead zone of 100% holds the stick still, even pushed on a diagonal
    // past its edge.
    if length <= dead || dead >= 1.0 {
        return Vec2::ZERO;
    }
    // Past `OUTER` (a dead zone of 96% to 99%) the push grows across what
    // is left up to the stick's edge, never across none or a reversed band.
    let span = if dead < OUTER {
        OUTER - dead
    } else {
        (1.0 - dead).max(LEAST_SPAN)
    };
    let scaled = ((length - dead) / span).min(1.0);
    stick * (scaled / length)
}

/// Whether play takes a stick axis of a pad. A gamepad's sticks spring back
/// to the middle, so an axis whose first change since the pad connected
/// lands off its middle (by more than the dead middle) is parked (a
/// throttle, a pedal) and reads as the middle until a change brings it back
/// there; one whose first change lands in the middle, as a gamepad's does
/// when its stick starts to move, counts at once and from then on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Settle {
    /// No change heard since the pad connected: its axes read as at rest.
    #[default]
    Unheard,
    Parked,
    Live,
}

impl Settle {
    /// Moves on for a change of the axis to `value`.
    pub(crate) fn hear(&mut self, value: f32, dead: f32) {
        let centred = value.abs() <= dead;
        *self = match *self {
            Settle::Unheard | Settle::Parked if !centred => Settle::Parked,
            _ => Settle::Live,
        };
    }

    /// What play takes of the axis's `reading`.
    pub(crate) fn take(self, reading: f32) -> f32 {
        if self == Settle::Live { reading } else { 0.0 }
    }
}

/// The least middle (0 to 1) inside which an axis's first change reads as
/// a stick starting to move (`Settle`), whatever the dead zone.
const SETTLE_MIDDLE: f32 = 0.15;

/// The sticks' axes in `Settle` order: the left stick's x and y, the right's.
const STICK_AXES: [GamepadAxis; 4] = [
    GamepadAxis::LeftStickX,
    GamepadAxis::LeftStickY,
    GamepadAxis::RightStickX,
    GamepadAxis::RightStickY,
];

/// A pad's sticks as play and the screens take them (`Settle`), read each
/// frame before either. Every pad has one (`SticksPlugin`).
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Sticks {
    settle: [Settle; 4],
    pub left: Vec2,
    pub right: Vec2,
    /// The farthest the left stick reached this frame on each axis, which
    /// a flick out and back within one frame leaves away from `left`.
    pub left_reach: Vec2,
}

/// The pads with their sticks as play takes them, for the screens.
pub(crate) type Pads<'w, 's> = Query<'w, 's, (Entity, &'static Gamepad, &'static Sticks)>;

/// Each pad's `Sticks` for this frame, from the axes' changes heard since
/// it connected; a parked axis in the run's log, to tell from a report
/// which device would turn the view on its own.
fn settle(
    mut pads: Query<(Entity, Ref<Gamepad>, &mut Sticks)>,
    mut changes: MessageReader<GamepadAxisChangedEvent>,
    feel: Option<Res<PadFeel>>,
) {
    // Never under `SETTLE_MIDDLE`, so a dead zone of None does not take a
    // stick's first small move for a parked axis.
    let dead = feel
        .map_or(PadFeel::default().dead, |feel| feel.dead)
        .max(SETTLE_MIDDLE);
    // A pad (re)connected is heard afresh: its axes start at rest.
    for (_, pad, mut sticks) in &mut pads {
        if pad.is_added() {
            *sticks = Sticks::default();
        }
        sticks.left_reach = Vec2::ZERO;
    }
    for change in changes.read() {
        let Some(i) = STICK_AXES.iter().position(|axis| *axis == change.axis) else {
            continue;
        };
        let Ok((entity, _, mut sticks)) = pads.get_mut(change.entity) else {
            continue;
        };
        let was = sticks.settle[i];
        sticks.settle[i].hear(change.value, dead);
        let value = sticks.settle[i].take(change.value);
        if i < 2 && value.abs() > sticks.left_reach[i].abs() {
            sticks.left_reach[i] = value;
        }
        if was == Settle::Unheard && sticks.settle[i] == Settle::Parked {
            info!(target: "pad", ?entity, axis = ?change.axis, value = change.value,
                "axis off its middle, ignored until it comes back");
        }
    }
    for (_, pad, mut sticks) in &mut pads {
        let [lx, ly, rx, ry] =
            std::array::from_fn(|i| sticks.settle[i].take(pad.get(STICK_AXES[i]).unwrap_or(0.0)));
        sticks.left = Vec2::new(lx, ly);
        sticks.right = Vec2::new(rx, ry);
    }
}

/// Gives every pad its `Sticks` and reads them each frame, after bevy's
/// input: for play (`PadPlugin`) and the setup's screen.
pub struct SticksPlugin;

impl Plugin for SticksPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<Gamepad, Sticks>()
            .add_message::<GamepadAxisChangedEvent>()
            .add_systems(
                PreUpdate,
                settle.in_set(Settled).after(bevy::input::InputSystems),
            );
    }
}

/// Where `Sticks` are read.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Settled;

/// The least share of a full step a stick pushed past its middle asks for:
/// the slowest walk, not a crawl in place.
const LEAST_STEP: f32 = 0.2;

/// How far below sideways the stick still strafes (the tangent of 30°):
/// the sim backpedals for any backward push, so a stick held sideways and a
/// little down would turn the run into a backpedal.
const STRAFE_SLOPE: f32 = 0.577;

/// The buttons whose moves the sim picks by the keys' directions (a roll,
/// a flip or cartwheel): while one is held the stick reads as the keys
/// would, one of eight ways.
const DIRECTED: [Action; 2] = [Action::Jump, Action::Crouch];

/// The attack buttons. The sim picks a saber's lunge or kick, or a move
/// with empty hands, by the keys' directions, so while one is held the
/// stick snaps as with `DIRECTED`. A blaster's shot has no direction.
const ATTACKS: [Action; 2] = [Action::Attack, Action::AltAttack];

/// The command's forward and right axes: the movement keys' (`WALK_AXIS`
/// with `walk` held, as JA's client sends for a walk), or the stick's when
/// no key is held: from `LEAST_STEP` just past its middle to a full run at
/// its edge, the sim stepping as far as the axes ask. While a `DIRECTED`
/// button is held the stick snaps to the nearest of the keys' eight ways
/// (its push kept): the sim reads a move's direction from each axis' sign,
/// and a stick pushed left is rarely without some forward, which rolled
/// forward, or pushed forward without some side, which cartwheeled.
///
/// A stick pushed all the way asks for a full run at any angle: the longer
/// of the two axes carries the push, and the shorter one keeps the angle.
/// The sim moves a body at the speed its longer axis asks for. If both
/// axes were the stick's own, a stick pushed all the way along a diagonal
/// would give each axis 90 out of 127. The body would then run at 71% of
/// its speed, and a crouch from that run would start no roll, because a
/// roll needs nearly the full run speed. The roll would work only with the
/// stick dead on forward, left or right.
///
/// The attack buttons (`ATTACKS`) snap the stick the same way, except
/// while `blaster` says a blaster is in hand. The alternate attack's
/// button then aims (`Action::Aim`), and a character who aims and fires
/// walks wherever the stick points. `blaster` is asked only when an attack
/// button is held and the stick is pushed.
pub fn step(actions: &Actions, walk: bool, blaster: impl FnOnce() -> bool) -> (i8, i8) {
    let speed = if walk {
        rules::movement::keys::WALK_AXIS as i8
    } else {
        127
    };
    let axis =
        |plus, minus| speed * i8::from(actions.held(plus)) - speed * i8::from(actions.held(minus));
    let keys = (
        axis(Action::Forward, Action::Backward),
        axis(Action::Right, Action::Left),
    );
    let mut stick = actions.stick;
    let length = stick.length();
    if keys != (0, 0) || length == 0.0 {
        return keys;
    }
    let any_held = |buttons: &[Action]| buttons.iter().any(|action| actions.held(*action));
    let directed = any_held(&DIRECTED) || any_held(&ATTACKS) && !blaster();
    if !directed && stick.y < 0.0 && stick.y.abs() < stick.x.abs() * STRAFE_SLOPE {
        // Sideways and a little down strafes: no backpedal.
        stick = Vec2::new(stick.x.signum() * length, 0.0);
    }
    if directed {
        let eighth = std::f32::consts::FRAC_PI_4;
        let way = (stick.y.atan2(stick.x) / eighth).round() * eighth;
        let (y, x) = way.sin_cos();
        // As the keys hold both of a diagonal's axes full.
        let snap = |value: f32| {
            if value.abs() < 0.5 {
                0.0
            } else {
                value.signum() * length
            }
        };
        stick = Vec2::new(snap(x), snap(y));
    }
    let scale = (LEAST_STEP + (1.0 - LEAST_STEP) * length) / length;
    // The longer axis carries the push, at any angle. The sim moves a body
    // by its longer axis (`walk::pushed_speed`), so the shorter axis only
    // says which way.
    let longest = stick.x.abs().max(stick.y.abs());
    let square = if longest > 0.0 { length / longest } else { 1.0 };
    let axis = |value: f32| {
        (value * scale * square * 127.0)
            .round()
            .clamp(-127.0, 127.0) as i8
    };
    (axis(stick.y), axis(stick.x))
}

/// Whether axes this short walk (the walking legs, not a slow run): the
/// sim runs any over `WALK_AXIS`, walk held or not.
pub(crate) fn walks(forward: i8, right: i8) -> bool {
    let most = forward.unsigned_abs().max(right.unsigned_abs());
    most > 0 && most <= rules::movement::keys::WALK_AXIS
}

/// The kind of pad, for its buttons' names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadKind {
    #[default]
    Xbox,
    PlayStation,
    Nintendo,
    Deck,
}

impl PadKind {
    /// By the pad's maker (a Steam Deck's own controls are Valve's, and
    /// Steam Input shows any pad as Valve's virtual one: on a Deck, the
    /// Deck's names).
    fn of(vendor: Option<u16>, product: Option<u16>) -> PadKind {
        match (vendor, product) {
            (Some(0x054c), _) => PadKind::PlayStation,
            (Some(0x057e), _) => PadKind::Nintendo,
            (Some(0x28de), Some(0x1205)) => PadKind::Deck,
            (Some(0x28de), _) if on_deck() => PadKind::Deck,
            _ => PadKind::Xbox,
        }
    }

    /// The kind `key` names (`PadKind::key`).
    pub fn named(key: &str) -> Option<PadKind> {
        [
            PadKind::Xbox,
            PadKind::PlayStation,
            PadKind::Nintendo,
            PadKind::Deck,
        ]
        .into_iter()
        .find(|kind| kind.key() == key)
    }

    /// Each button's name in the settings and as this kind names it, for
    /// the key mapping (`ui::vm::ViewModel::pad_names`).
    pub fn names(self) -> Vec<(String, String)> {
        BUTTONS
            .iter()
            .map(|button| (button_name(*button), self.name(*button).to_string()))
            .collect()
    }

    /// As the screens' icons name it (`ui::icons`).
    pub fn key(self) -> &'static str {
        match self {
            PadKind::Xbox => "xbox",
            PadKind::PlayStation => "playstation",
            PadKind::Nintendo => "nintendo",
            PadKind::Deck => "deck",
        }
    }

    /// A button's name on this kind of pad, as its prompts show it.
    pub fn name(self, button: GamepadButton) -> &'static str {
        use GamepadButton::*;
        use PadKind::*;
        match (self, button) {
            (PlayStation, South) => "Cross",
            (PlayStation, East) => "Circle",
            (PlayStation, West) => "Square",
            (PlayStation, North) => "Triangle",
            (PlayStation, Select) => "Create",
            (PlayStation, Start) => "Options",
            // Nintendo's face buttons are where Xbox's are, named across.
            (Nintendo, South) => "B",
            (Nintendo, East) => "A",
            (Nintendo, West) => "Y",
            (Nintendo, North) => "X",
            (Nintendo, LeftTrigger) => "L",
            (Nintendo, RightTrigger) => "R",
            (Nintendo, LeftTrigger2) => "ZL",
            (Nintendo, RightTrigger2) => "ZR",
            (Nintendo, Select) => "-",
            (Nintendo, Start) => "+",
            (Xbox, LeftTrigger) => "LB",
            (Xbox, RightTrigger) => "RB",
            (Xbox, LeftTrigger2) => "LT",
            (Xbox, RightTrigger2) => "RT",
            (Xbox, LeftThumb) => "LS",
            (Xbox, RightThumb) => "RS",
            (Xbox | Deck, Select) => "View",
            (Xbox | Deck, Start) => "Menu",
            (_, LeftTrigger) => "L1",
            (_, RightTrigger) => "R1",
            (_, LeftTrigger2) => "L2",
            (_, RightTrigger2) => "R2",
            (_, LeftThumb) => "L3",
            (_, RightThumb) => "R3",
            (_, South) => "A",
            (_, East) => "B",
            (_, West) => "X",
            (_, North) => "Y",
            (_, DPadUp) => "Up",
            (_, DPadDown) => "Down",
            (_, DPadLeft) => "Left",
            (_, DPadRight) => "Right",
            (_, Mode) => "Guide",
            _ => "?",
        }
    }

    /// A chord as its prompts show it: `X`, `RB`, `LB+A`, `L1+Cross`, `LT+A`.
    pub fn chord(self, chord: Chord) -> String {
        let button = self.name(chord.button);
        match chord.modifier {
            Some(modifier) => format!("{}+{button}", self.name(modifier)),
            None => button.to_string(),
        }
    }
}

/// Whether this runs on a Steam Deck: Steam sets `SteamDeck` for its own
/// games, and the machine names itself Valve's Jupiter (LCD) or Galileo
/// (OLED) to all (a non-Steam game gets no `SteamDeck`).
pub(crate) fn on_deck() -> bool {
    static DECK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DECK.get_or_init(|| {
        let read = |name: &str| std::fs::read_to_string(format!("/sys/class/dmi/id/{name}"));
        let valve = read("board_vendor").is_ok_and(|vendor| vendor.trim() == "Valve");
        let model =
            read("product_name").is_ok_and(|name| ["Jupiter", "Galileo"].contains(&name.trim()));
        std::env::var("SteamDeck").is_ok_and(|value| value == "1") || valve && model
    })
}

/// The pad a headless run's commands say is played with (`ui pad KIND`,
/// `ui pad off`). A headless run reads no device, so its frames show the
/// keys' prompts unless the commands name a pad.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct ScriptedPad(pub Option<PadKind>);

/// What the player last played with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Device {
    #[default]
    Keys,
    Pad(PadKind),
}

/// This frame's actions, from the keys and the pads alike.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct Actions {
    held: Bits,
    pressed: Bits,
    /// The left stick, rested (`rest`): x right, y forward.
    pub stick: Vec2,
    /// Degrees the right stick turns the view this frame (x to the right,
    /// y down, as `Look::turn` takes them).
    pub turn: Vec2,
    /// Exact degrees from scripted `ui look` and stepped-target turns
    /// (`LookTurn`) that must not be scaled by `aimed_turn`.
    pub look: Vec2,
    /// Steps the item key held takes through its kinds this frame
    /// (`PICK_STEPS`, `pick_view`).
    pub pick_step: i8,
    /// The right stick, rested (`rest`), from 0 to 1 each way: x right, y
    /// up. The power wheel's pointer follows it (`wheel_view`).
    pub aim: Vec2,
    /// Steps LB takes while the power wheel is open, 1 for each press
    /// (`WHEEL_STEPS`, `wheel_view`).
    pub wheel_step: i8,
    pub device: Device,
    /// Block and the alternate attack are bound to one key or mouse button
    /// (the right mouse button by default, `sim_host::share_button`).
    pub block_shared: bool,
    /// A pad holds the chord of `HELD_UNDER_BLOCK` while that chord is also
    /// the attack made while blocking (`PadMap::under_block_too`), LB with
    /// the right trigger by default. The chord does not hold the action
    /// itself then. With a blaster in hand it makes the feat attack. With a
    /// blade it is only the attack under the block.
    pub feat_under_block: bool,
    /// Held mod input bits currently down (bits 16..64 for `Command::extra`).
    pub mod_extra: u64,
    pub(crate) noclip: bool,
    pub(crate) flight_up: i8,
    pub(crate) fast_flight: bool,
}

/// Mod inputs (`ModKeyMap::entries` indices) currently held or pressed this
/// frame, sampled beside [`Actions`].
#[derive(Resource, Debug, Clone, Default)]
pub struct ModActions {
    pub held: Vec<usize>,
    pub pressed: Vec<usize>,
}

/// The bits `Actions` keeps its held and pressed actions in, one for each
/// `settings::Action`. There are more actions than 64.
pub type Bits = u128;

pub const fn bit(action: Action) -> Bits {
    1 << action as u32
}

impl Actions {
    pub fn held(&self, action: Action) -> bool {
        self.held & bit(action) != 0
    }

    /// Pressed this frame.
    pub fn pressed(&self, action: Action) -> bool {
        self.pressed & bit(action) != 0
    }

    /// Pressed this frame as `pick_view` has it (a run's commands).
    pub fn set_pressed(&mut self, action: Action) {
        self.pressed |= bit(action);
    }

    /// Clears a pressed edge for `action` (e.g. when Classic KOTOR controls
    /// repurpose `Q`/`E`/`Z`/`C` while a switchable combat mode is active).
    pub fn clear_pressed(&mut self, action: Action) {
        self.pressed &= !bit(action);
    }

    /// Held or not as `pick_view` has it, whatever the device says.
    pub fn set_held(&mut self, action: Action, on: bool) {
        self.held = if on {
            self.held | bit(action)
        } else {
            self.held & !bit(action)
        };
    }
}

/// The bindings as the prompts show them (the HUD's slots, the request
/// card, a conversation's Leave): the pad's while one plays.
#[derive(SystemParam)]
pub struct Prompts<'w> {
    keys: Option<Res<'w, KeyMap>>,
    pads: Option<Res<'w, PadMap>>,
    actions: Option<Res<'w, Actions>>,
}

impl Prompts<'_> {
    /// `action`'s binding: its chord while a pad plays (its key when it
    /// has none), else its key.
    pub(crate) fn shown(&self, action: Action) -> Vec<u8> {
        let keys = self.keys.as_deref().unwrap_or(KeyMap::defaults());
        let device = self
            .actions
            .as_ref()
            .map_or(Device::Keys, |actions| actions.device);
        let chord = self.pads.as_ref().and_then(|pads| pads.chord(action));
        match (device, chord) {
            (Device::Pad(kind), Some(chord)) => kind.chord(chord).into_bytes(),
            _ => keys.shown(action),
        }
    }

    /// A control's token in the games' text (`<abutton>`, `<ActionUp>`;
    /// `stringtokens.2da`, action codes 24 and 25) as this player's
    /// binding of what it asks for: the executable writes
    /// the key `keymap.2da` binds to the row's action (25), and for the
    /// Xbox's buttons (24) the font's glyph of the button, so each is the
    /// binding of the action the button does there (A uses, Y switches
    /// weapons, Black changes the leader). The medical and mines buttons
    /// are the key of the bar slot that holds medpacs or mines on `bar`,
    /// the player's own (`token_action`). The rest stay as written.
    pub(crate) fn token(&self, token: &str, bar: Option<&Bar>) -> Option<String> {
        let action = token_action(token, bar)?;
        Some(self.shown(action).into_iter().map(char::from).collect())
    }

    /// Whether `action` was pressed this frame.
    pub(crate) fn pressed(&self, action: Action) -> bool {
        self.actions
            .as_ref()
            .is_some_and(|actions| actions.pressed(action))
    }

    /// `action`'s binding as `label` draws it. It is `None` while a pad
    /// plays and binds it to no button (the journal, by default), and while
    /// the keys play and bind it to no key (action bar setup, by default).
    /// A prompt then shows no binding at all rather than an empty one or a
    /// key the player is not using.
    pub fn bound_label(&self, action: Action) -> Option<ui::vm::KeyLabel> {
        let chord = self.pads.as_ref().and_then(|pads| pads.chord(action));
        let label = self.label(action);
        let shown = label.badge.is_some() || !label.words.is_empty();
        ((!self.pad() || chord.is_some()) && shown).then_some(label)
    }

    /// The key or mouse button bound to `action`, named as a screen hears a
    /// press of it (`ui::input::UiInput::raw`, `Input::name`). An action
    /// with no key has an empty name.
    pub fn raw_key(&self, action: Action) -> String {
        let keys = self.keys.as_deref().unwrap_or(KeyMap::defaults());
        keys.input(action).map_or(String::new(), Input::name)
    }

    /// Whether a controller is in use, rather than the keyboard and mouse.
    pub fn pad(&self) -> bool {
        self.actions
            .as_ref()
            .is_some_and(|actions| matches!(actions.device, Device::Pad(_)))
    }

    /// `action`'s binding over a HUD slot: while a pad plays, its buttons
    /// drawn (`ui::icons`, compact where words would overflow); else its
    /// key, a mouse button as `M1` (`M4` the side's first): short enough
    /// to fit a slot's top on one line. An action with no key has no words.
    pub(crate) fn label(&self, action: Action) -> ui::vm::KeyLabel {
        let device = self
            .actions
            .as_ref()
            .map_or(Device::Keys, |actions| actions.device);
        let chord = self.pads.as_ref().and_then(|pads| pads.chord(action));
        let badge = match (device, chord) {
            (Device::Pad(kind), Some(chord)) => {
                Some(ui::icons::pad_texture(kind.key(), &chord.name()))
            }
            _ => None,
        };
        let keys = self.keys.as_deref().unwrap_or(KeyMap::defaults());
        let words = keys.binding(action).map_or_else(Vec::new, |binding| {
            let input = match binding.input {
                Input::Mouse(button) => format!("M{}", mouse_number(button)),
                Input::Key(_) => ui::screens::key_mapping::key_name(&binding.input.name()),
            };
            format!("{}{input}", short_mods(binding.mods)).into_bytes()
        });
        ui::vm::KeyLabel { words, badge }
    }
}

/// The controls' tokens of `stringtokens.2da` the games' text uses, each
/// with the action it asks for here (`Prompts::token`). `MGshoot` is the
/// minigames' shoot key, which shifts a swoop's gears. Attack does that
/// here.
const CONTROL_TOKENS: [(&str, Action); 20] = [
    ("abutton", Action::Use),
    ("MGshoot", Action::Attack),
    ("ybutton", Action::SwitchWeapons),
    ("blbutton", Action::Leader),
    ("ActionUp", Action::Forward),
    ("ActionDown", Action::Backward),
    ("ActionLeft", Action::Left),
    ("ActionRight", Action::Right),
    ("MGActionLeft", Action::Left),
    ("MGActionRight", Action::Right),
    ("ChangeChar", Action::Leader),
    ("PartyActive", Action::Solo),
    ("Equip", Action::Inventory),
    ("Inventory", Action::Inventory),
    ("Map", Action::Map),
    ("Quests", Action::Journal),
    ("Quicksave", Action::QuickSave),
    ("QUICKLOAD", Action::QuickLoad),
    ("STEALTH", Action::Stealth),
    ("PersonalPowerAct", Action::Wheel),
];

/// The tokens of KOTOR's medical and mines buttons, each with what the
/// button used. A bar slot holds that now (`token_action`).
const BAR_TOKENS: [(&str, Content); 2] = [
    ("PersonalMedicalAct", Content::Item(Shelf::Medpac)),
    ("PersonalMinesAct", Content::Mine),
];

/// The action a control's token asks for (`Prompts::token`). A token of
/// `BAR_TOKENS` asks for the bar slot on `bar` that holds its content. When
/// no slot holds it, the token asks for the power wheel, which lists it.
fn token_action(token: &str, bar: Option<&Bar>) -> Option<Action> {
    let fixed = CONTROL_TOKENS.iter().find(|(name, _)| *name == token);
    if let Some((_, action)) = fixed {
        return Some(*action);
    }
    let (_, content) = BAR_TOKENS.iter().find(|(name, _)| *name == token)?;
    let slot = bar.and_then(|bar| bar.slot_of(*content));
    Some(slot.map_or(Action::Wheel, |slot| BAR[slot]))
}

/// A binding's modifiers as a HUD slot shows them: the first letter of each,
/// then a plus sign (`S+` for Shift, `CA+` for Ctrl and Alt). No modifiers
/// show as nothing.
fn short_mods(mods: Mods) -> String {
    let letters: String = mods
        .names()
        .filter_map(|name| name.chars().next())
        .collect();
    if letters.is_empty() {
        letters
    } else {
        letters + "+"
    }
}

/// A mouse button's number, as players count them (the side buttons 4 and
/// 5).
fn mouse_number(button: MouseButton) -> u16 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 3,
        MouseButton::Back => 4,
        MouseButton::Forward => 5,
        MouseButton::Other(n) => n,
    }
}

/// The pad presses the screens read (`dialogue_view`, `movie_view`): the
/// first layer's, this frame, from any pad, and the left stick flicked
/// (each axis -1 or 1 the frame it is pushed past `FLICK`, up and right).
#[derive(Resource, Debug, Clone, Default)]
pub struct PadPresses {
    pressed: Vec<GamepadButton>,
    shifted_pressed: Vec<GamepadButton>,
    /// Whether any connected gamepad is currently holding the pad modifier
    /// button (`LB` by default).
    pub modifier_held: bool,
    pub flick: IVec2,
}

impl PadPresses {
    pub fn any(&self, buttons: &[GamepadButton]) -> bool {
        buttons.iter().any(|button| self.pressed.contains(button))
    }

    pub fn any_shifted(&self, buttons: &[GamepadButton]) -> bool {
        buttons
            .iter()
            .any(|button| self.shifted_pressed.contains(button))
    }
}

/// With an item's chord held and kinds to choose among, the buttons that step
/// back and on through them (`pick_view`): the D-pad's left and right. Until
/// it is let go, a button that stepped does nothing else.
const PICK_STEPS: [(GamepadButton, i8); 2] =
    [(GamepadButton::DPadLeft, -1), (GamepadButton::DPadRight, 1)];

/// Whether `button` steps through an item's kinds (`PICK_STEPS`).
fn steps(button: GamepadButton) -> bool {
    PICK_STEPS.iter().any(|(step, _)| *step == button)
}

/// How far the stick is pushed to flick.
const FLICK: f32 = 0.6;

/// What a pad keeps while the screens have it: their hotkeys (Select
/// closes the inventory it opened), and Leave, which a watched pazaak
/// table's screen takes (`pazaak_view::watch`).
const SCREEN_ACTIONS: [Action; 10] = [
    Action::Inventory,
    Action::Equipment,
    Action::Character,
    Action::Messages,
    Action::Journal,
    Action::Map,
    Action::Party,
    Action::Abilities,
    Action::BarSetup,
    Action::LeaveTalk,
];

/// What the keys keep while the screens have them, beside the screens'
/// own actions: the bug report, the screenshot, and quick save and quick
/// load, which their own screens refuse where they must (`report`,
/// `save_view`).
const SCREEN_KEYS: [Action; 4] = [
    Action::Report,
    Action::Screenshot,
    Action::QuickSave,
    Action::QuickLoad,
];

/// What a conversation with no screen over it leaves to the keys, beside
/// the screens' actions: answering a guest's join request, a break and a
/// ready check, following the next party member while watching, and photo
/// mode.
const TALK_KEYS: [Action; 6] = [
    Action::AcceptCall,
    Action::EndCall,
    Action::Break,
    Action::Ready,
    Action::Follow,
    Action::PhotoMode,
];

/// What a conversation with no screen over it leaves to a pad, beside
/// `SCREEN_ACTIONS`: photo mode, which has no button unless the player binds
/// one.
const TALK_PAD: [Action; 1] = [Action::PhotoMode];

/// What has the keys this frame instead of play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    Play,
    /// A conversation, with no screen or movie over it.
    Talk,
    /// A screen or a movie.
    Screens,
    /// Photo mode (`photo_mode`), in play or in a conversation. It has
    /// every action, as play does, and play gets none of them
    /// (`photo_mode::take_keys`).
    Photo,
}

impl Taken {
    pub(crate) fn of((ui, replies, showing): crate::leader_view::Busy) -> Taken {
        if ui.is_some_and(|ui| ui.stack.is_open()) || showing.is_some_and(|showing| showing.0) {
            Taken::Screens
        } else if replies.is_some_and(|replies| replies.active) {
            Taken::Talk
        } else {
            Taken::Play
        }
    }

    /// What has the keys with photo mode on (`photo`) or off. Photo mode
    /// is never on under a screen or a movie.
    pub(crate) fn with_photo(self, photo: bool) -> Taken {
        match self {
            Taken::Play | Taken::Talk if photo => Taken::Photo,
            taken => taken,
        }
    }

    /// Whether a pad's chord of `action` comes through while this has the
    /// pad. In play and in photo mode every chord does. A screen or a movie
    /// keeps `SCREEN_ACTIONS`, and a conversation keeps `TALK_PAD` too.
    pub(crate) fn keeps_pad(self, action: Action) -> bool {
        match self {
            Taken::Play | Taken::Photo => true,
            Taken::Screens => SCREEN_ACTIONS.contains(&action),
            Taken::Talk => SCREEN_ACTIONS.contains(&action) || TALK_PAD.contains(&action),
        }
    }
}

/// The bits of `actions` in `Actions`.
fn bits<'a>(actions: impl IntoIterator<Item = &'a Action>) -> Bits {
    actions
        .into_iter()
        .fold(0, |bits, action| bits | bit(*action))
}

/// The actions the keys keep while `taken` has them, or `None` in play,
/// where every action counts. Photo mode keeps every action, but as
/// something other than play, so what is still held as it ends stays out of
/// play until it is let go (`gate_keys`). A screen or a movie keeps
/// `SCREEN_ACTIONS` and `SCREEN_KEYS`. A conversation keeps `TALK_KEYS` too, except one
/// bound to a key the conversation reads itself (`dialogue_view::reads`:
/// a reply's number, or a key that moves through the replies or the
/// lines). The conversation's use of that key wins.
pub fn open_keys(taken: Taken, keys: &KeyMap) -> Option<Bits> {
    let screens = bits(SCREEN_ACTIONS.iter().chain(&SCREEN_KEYS));
    let talk = TALK_KEYS.iter().filter(|action| {
        keys.key(**action)
            .is_none_or(|key| !crate::dialogue_view::reads(key))
    });
    match taken {
        Taken::Play => None,
        Taken::Photo => Some(Bits::MAX),
        Taken::Screens => Some(screens),
        Taken::Talk => Some(screens | bits(talk)),
    }
}

/// The movement keys' bits: each action that `settings::ACTIONS` marks as
/// a movement key.
const MOVEMENT: Bits = {
    let (mut bits, mut at) = (0, 0);
    while at < crate::settings::ACTIONS.len() {
        if crate::settings::ACTIONS[at].4 {
            bits |= bit(crate::settings::ACTIONS[at].0);
        }
        at += 1;
    }
    bits
};

/// The actions held (`held`) and pressed (`down`) as play takes them.
/// While something else has the keys, only the actions in `open`
/// (`open_keys`) come through, so a number key that picks a reply uses no
/// action bar slot. Every other action held meanwhile (`kept`) then stays
/// out of play until its key is let go, as a pad's buttons do (`sample`).
/// The key that picked the last reply is often still down as play resumes.
/// The movement keys are never kept. A player who holds W as a screen
/// closes goes on moving.
pub fn gate_keys(open: Option<Bits>, kept: &mut Bits, held: Bits, down: Bits) -> (Bits, Bits) {
    let held_kept = held & !MOVEMENT;
    *kept = if open.is_some() {
        held_kept
    } else {
        *kept & held_kept
    };
    let open = open.unwrap_or(!*kept);
    (held & open, down & open)
}

/// The keyboard and the mouse, and whether the mouse holds the cursor.
#[derive(SystemParam)]
pub(crate) struct Desk<'w, 's> {
    keys: Option<Res<'w, ButtonInput<KeyCode>>>,
    mouse: Option<Res<'w, ButtonInput<MouseButton>>>,
    cursors: Query<'w, 's, &'static bevy::window::CursorOptions, With<bevy::window::PrimaryWindow>>,
}

/// Stock JA keyboard and gamepad actions suppressed while a switchable combat
/// mode provides `input.kotor_controls` (such as Classic KOTOR RTwP), so
/// classic combat controls do not simultaneously jump, crouch, block, open the
/// power wheel, cycle saber forms/styles, use the JA action bar keys 1–10, or
/// trigger JA attacks. Every action is restored the instant the mode turns off.
pub fn classic_mode_suppressed(action: Action) -> bool {
    matches!(
        action,
        Action::Jump
            | Action::Crouch
            | Action::Block
            | Action::Wheel
            | Action::LockOn
            | Action::Orbit
            | Action::Attack
            | Action::AltAttack
            | Action::Aim
            | Action::DuelAltAttack
            | Action::Kick
            | Action::NextFeat
            | Action::Form
            | Action::SaberStyle
            | Action::PreviousInteraction
            | Action::NextInteraction
            | Action::Bar1
            | Action::Bar2
            | Action::Bar3
            | Action::Bar4
            | Action::Bar5
            | Action::Bar6
            | Action::Bar7
            | Action::Bar8
            | Action::Bar9
            | Action::Bar10
    )
}

/// Bitmask of every action suppressed by [`classic_mode_suppressed`].
fn classic_suppressed_mask() -> Bits {
    let mut mask: Bits = 0;
    for action in [
        Action::Jump,
        Action::Crouch,
        Action::Block,
        Action::Wheel,
        Action::LockOn,
        Action::Orbit,
        Action::Attack,
        Action::AltAttack,
        Action::Aim,
        Action::DuelAltAttack,
        Action::Kick,
        Action::NextFeat,
        Action::Form,
        Action::SaberStyle,
        Action::PreviousInteraction,
        Action::NextInteraction,
        Action::Bar1,
        Action::Bar2,
        Action::Bar3,
        Action::Bar4,
        Action::Bar5,
        Action::Bar6,
        Action::Bar7,
        Action::Bar8,
        Action::Bar9,
        Action::Bar10,
    ] {
        mask |= bit(action);
    }
    mask
}

/// The bindings and the pad's feel, as the settings have them, and
/// whether the run has no window (a headless run reads no device: it
/// plays only what its script says).
type Bound<'w> = (
    Option<Res<'w, KeyMap>>,
    Option<Res<'w, crate::settings::ModKeyMap>>,
    Option<Res<'w, crate::settings::ModPadMap>>,
    Option<Res<'w, PadMap>>,
    Option<Res<'w, PadFeel>>,
    Res<'w, crate::scene::Headless>,
);

/// What `sample` keeps from frame to frame: the stick's boost, whether the
/// screens had the pad, the last flick, a pick's step under way, and
/// whether each pad's stick turned the camera while the orbit's chord was
/// held, and the layer each pad's held buttons went down on (`Pressed`).
/// The last is whether the right stick is still pushed from the time the
/// power wheel was open.
type SessionInput<'w, 's> = (
    Option<Res<'w, Reading>>,
    Local<'s, Echoes<Press>>,
    Option<Res<'w, crate::save_view::SandboxSession>>,
);

type Kept<'s> = (
    Local<'s, f32>,
    Local<'s, bool>,
    Local<'s, IVec2>,
    Local<'s, bool>,
    Local<'s, BTreeMap<Entity, bool>>,
    Local<'s, Pressed>,
    Local<'s, bool>,
);

/// What `sample` reads of the view: a pick under way, the power wheel,
/// photo mode, the active switchable combat modes, and what the active
/// modes provide.
type Overlays<'w> = (
    Option<Res<'w, crate::hud_api::ActionPickState>>,
    Option<Res<'w, crate::scripted_input::ScriptedPlayInput>>,
    Option<Res<'w, crate::hud_api::ActionWheelState>>,
    Option<Res<'w, crate::photo_mode::PhotoMode>>,
    Option<Res<'w, crate::combat_modes::CombatModeIds>>,
    Option<Res<'w, crate::combat_modes::ActiveCombatModes>>,
    Option<Res<'w, crate::combat_modes::ActiveModeCapabilities>>,
    Option<Res<'w, crate::sim_host::PresentedSnapshot>>,
);

/// The layer each held button of each pad went down on. A button keeps that
/// layer until it is let go, whatever LB does meanwhile. So a player who
/// lets go of LB a moment before A still has the first bar slot held, and
/// the character does not jump. A layer of `None` means the button went
/// down on no layer: it is LB pressed while the power wheel was open, which
/// only steps the wheel and does nothing else until it is let go.
///
/// It also keeps the pads whose held LB has made a chord (`chorded`).
#[derive(Default)]
pub(crate) struct Pressed {
    /// For each held `(entity, button)`, `Some(Some(mod_btn))` if it went down
    /// with `mod_btn`, `Some(None)` if alone, or `None` if swallowed (e.g.
    /// the wheel-step button pressed while the power wheel was open).
    layers: std::collections::HashMap<(Entity, GamepadButton), Option<Option<GamepadButton>>>,
    /// `(entity, modifier)` pairs where another button was pressed while
    /// `modifier` was held and that chord used an action (a bar slot, Solo,
    /// Form, Switch weapons and the rest). On such a pad, the action bound to
    /// `modifier` alone (Block by default) is not held until `modifier` is let
    /// go.
    chorded: std::collections::HashSet<(Entity, GamepadButton)>,
}

/// The modifier (if any) a press of `button` on `pad` counts on now. While the
/// power wheel is open (`wheeling`), the modifier steps the wheel and is no
/// layer; every other button counts as pressed alone.
fn layer_now(
    pad: &Gamepad,
    button: GamepadButton,
    wheeling: bool,
    pad_map: &PadMap,
) -> Option<Option<GamepadButton>> {
    let modifier = pad_map.modifier();
    if wheeling {
        if button == modifier && pad_map.chord(Action::Wheel) != Some(alone(modifier)) {
            None
        } else {
            Some(None)
        }
    } else {
        Some(pad_map.chord_modifier_for(pad, button))
    }
}

impl Pressed {
    /// Records the modifier of the buttons `pad` pressed this frame
    /// (`layer_now`), and whether one of them made a chord of `pad_map`
    /// (`chorded`).
    fn press(
        &mut self,
        entity: Entity,
        pad: &Gamepad,
        wheeling: bool,
        pad_map: &PadMap,
        sandbox: bool,
    ) {
        for button in pad
            .digital()
            .get_just_pressed()
            .filter(|button| is_known(**button))
        {
            let layer = layer_now(pad, *button, wheeling, pad_map);
            self.layers.insert((entity, *button), layer);
            if let Some(Some(modifier)) = layer
                && pad_map.on_modifier(modifier, *button, sandbox)
            {
                self.chorded.insert((entity, modifier));
            }
        }
    }

    /// The modifier `button` of `pad` went down with, while it is held or on
    /// the frame it is let go.
    fn layer(
        &self,
        entity: Entity,
        pad: &Gamepad,
        button: GamepadButton,
        wheeling: bool,
        pad_map: &PadMap,
    ) -> Option<Option<GamepadButton>> {
        self.layers
            .get(&(entity, button))
            .copied()
            .unwrap_or_else(|| layer_now(pad, button, wheeling, pad_map))
    }

    /// Whether `entity`'s held `modifier` has made a chord since it went down
    /// (`chorded`).
    fn chorded(&self, entity: Entity, modifier: GamepadButton) -> bool {
        self.chorded.contains(&(entity, modifier))
    }

    /// Forgets the buttons no pad holds any longer, and the chords of the
    /// modifiers that have been let go.
    fn release(&mut self, held: impl Fn(Entity, GamepadButton) -> bool) {
        self.layers
            .retain(|(entity, button), _| held(*entity, *button));
        self.chorded
            .retain(|(entity, modifier)| held(*entity, *modifier));
    }
}

/// Reads this frame's `Actions` (after bevy's input, before play). The
/// screens have the pad while one of `Busy` is up (a screen, a
/// conversation, a movie). Photo mode has the whole pad, the sticks too, in
/// a conversation as well. As it ends, what is still held reads as up until
/// it is let go, as when a screen closes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample(
    desk: Desk,
    (key_map, mod_key_map, mod_pad_map, pad_map, feel, headless): Bound,
    mut gamepads: Query<(Entity, &mut Gamepad, &Sticks)>,
    taken: crate::leader_view::Busy,
    time: Res<Time>,
    mut actions: ResMut<Actions>,
    mut mod_actions: ResMut<ModActions>,
    mut presses: ResMut<PadPresses>,
    (mut boost, mut was_busy, mut flicked, mut stepping, mut orbited, mut pressed, mut wheeled): Kept,
    (picking, scripted_play, wheel, photo, mode_ids, active_modes, mode_caps, presented): Overlays,
    scripted: Option<Res<ScriptedPad>>,
    (mut kept_keys, mut kept_mods, mut crouched, mut roll_left): (
        Local<Bits>,
        Local<Vec<usize>>,
        Local<bool>,
        Local<f32>,
    ),
    aim: Option<Res<crate::play_view::Aim>>,
    (reading, mut echoes, session): SessionInput,
) {
    let sandbox = session.is_some();
    if headless.0 && !scripted_play.as_ref().is_some_and(|p| p.keys_scripted()) {
        let pad = scripted.and_then(|scripted| scripted.0);
        // A right stick a run's commands hold (`ui stick`) turns the view as
        // a pad's does, so its speed can be timed.
        let feel = feel.as_deref().copied().unwrap_or_else(PadFeel::default);
        let look = scripted_play
            .and_then(|picking| picking.stick_by_script())
            .map_or(Vec2::ZERO, |stick| rest(stick, feel.dead));
        *actions = Actions {
            device: pad.map_or(Device::Keys, Device::Pad),
            aim: look,
            turn: stick_turn(look, &feel, &mut boost, time.delta_secs()),
            ..Actions::default()
        };
        mod_actions.held.clear();
        mod_actions.pressed.clear();
        *presses = PadPresses::default();
        return;
    }
    let key_map = key_map.as_deref().unwrap_or(KeyMap::defaults());
    let pad_map = pad_map.as_deref().unwrap_or(PadMap::defaults());
    let feel = feel.as_deref().copied().unwrap_or_else(PadFeel::default);
    let reading = reading.as_deref().copied().unwrap_or(Reading::ALL);
    echoes.tick(time.delta_secs());
    let taken = Taken::of(taken).with_photo(photo.is_some_and(|photo| photo.is_on()));
    let menus = !matches!(taken, Taken::Play | Taken::Photo);
    // The wheel's state is the frame before's: `wheel_view::steer` runs
    // after this.
    let wheeling = !menus && wheel.is_some_and(|wheel| wheel.open);
    // Let go by the screens: what is still held reads as up until released.
    // The bumpers too, because RB opens the power wheel and LB blocks, and
    // the screens use both to step through their tabs.
    if *was_busy && taken == Taken::Play {
        for (_, mut pad, _) in &mut gamepads {
            let held: Vec<GamepadButton> = pad.digital().get_pressed().copied().collect();
            for button in held {
                pad.digital_mut().reset(button);
            }
        }
    }
    *was_busy = taken != Taken::Play;

    let mut next = Actions {
        device: actions.device,
        block_shared: key_map.input(Action::Block).is_some()
            && key_map.input(Action::Block) == key_map.input(Action::AltAttack),
        ..Actions::default()
    };
    // The mouse's buttons count while it holds the cursor: the click that
    // takes it (`swallow`) and one on a free pointer are the pointer's.
    let grabbed = crate::sim_host::grabbed(desk.cursors.iter());
    let mouse = desk.mouse.as_deref().filter(|_| grabbed);
    let mod_bindings: Vec<crate::settings::Binding> =
        mod_key_map.as_deref().map_or_else(Vec::new, |m| {
            m.entries.iter().filter_map(|(_, b)| *b).collect()
        });
    let (mut held, mut down) = (0, 0);
    for (action, on, pressed) in key_map.read_with_extra(desk.keys.as_deref(), mouse, &mod_bindings)
    {
        held |= Bits::from(on) * bit(action);
        down |= Bits::from(pressed) * bit(action);
    }
    // Every key is a binding the player can change: no key walks or
    // crouches unless it is bound to Walk or Crouch.
    let open = open_keys(taken, key_map);
    (next.held, next.pressed) = gate_keys(open, &mut kept_keys, held, down);
    mod_actions.held.clear();
    mod_actions.pressed.clear();
    let in_minigame = presented
        .as_deref()
        .is_some_and(|p| p.0.current().minigame.is_some());
    let classic_active = !in_minigame
        && mode_caps
            .as_deref()
            .is_some_and(|caps| caps.has(sim::hooks::ModeCaps::KOTOR_CONTROLS));
    if !menus && classic_active {
        let mask = classic_suppressed_mask();
        next.held &= !mask;
        next.pressed &= !mask;
    }
    next.pressed = fresh_actions(&mut echoes, next.pressed, Source::Keys);
    let mut active_mod_pad_chords: Vec<Chord> = Vec::new();
    let mut raw_held = Vec::new();
    if let Some(mod_keys) = mod_key_map.as_deref()
        && !mod_keys.entries.is_empty()
    {
        let base_bindings = key_map.bindings();
        for (idx, on, went) in mod_keys.read_with_extra(desk.keys.as_deref(), mouse, &base_bindings)
        {
            if !crate::combat_modes::mod_input_active(
                &mod_keys.entries[idx].0.mod_id,
                mode_ids.as_deref(),
                active_modes.as_deref(),
            ) {
                continue;
            }
            if on {
                raw_held.push(idx);
            }
            if open.is_none() && !kept_mods.contains(&idx) {
                if on {
                    if let session::mod_hooks::ResolvedModInputKind::Held { bit } =
                        mod_keys.entries[idx].0.kind
                    {
                        next.mod_extra |= 1u64 << bit;
                    }
                    mod_actions.held.push(idx);
                }
                if went && echoes.fresh(Press::Mod(idx), Source::Keys) {
                    mod_actions.pressed.push(idx);
                }
            }
        }
        // Route gamepad bindings (`modpad.<mod>.<input>` or `default_gamepad`)
        // for every active mod input (Action, Cast, Held, and View) through
        // `ModActions` so gameplay & pause-safe mod actions work on controller.
        for (idx, (entry, _)) in mod_keys.entries.iter().enumerate() {
            if !crate::combat_modes::mod_input_active(
                &entry.mod_id,
                mode_ids.as_deref(),
                active_modes.as_deref(),
            ) {
                continue;
            }
            let chord = if let Some(pad_map) = mod_pad_map.as_deref() {
                pad_map.entries.get(idx).and_then(|(_, chord)| *chord)
            } else {
                entry
                    .default_gamepad
                    .as_deref()
                    .and_then(crate::settings::mod_pad_chord)
            };
            let Some(chord) = chord else {
                continue;
            };
            if !active_mod_pad_chords.contains(&chord) {
                active_mod_pad_chords.push(chord);
            }
            let pad_modifier = pad_map.modifier();
            let on = gamepads.iter().any(|(_, gp, _)| {
                crate::settings::ModPadMap::chord_held_with_modifier(chord, gp, pad_modifier)
            });
            // The pad that pressed the chord this frame, if one did.
            let went = gamepads
                .iter()
                .find(|(_, gp, _)| {
                    crate::settings::ModPadMap::chord_just_pressed_with_modifier(
                        chord,
                        gp,
                        pad_modifier,
                    )
                })
                .map(|(entity, ..)| entity);
            if on && !raw_held.contains(&idx) {
                raw_held.push(idx);
            }
            if open.is_none() && !kept_mods.contains(&idx) {
                if on {
                    if let session::mod_hooks::ResolvedModInputKind::Held { bit } = entry.kind {
                        next.mod_extra |= 1u64 << bit;
                    }
                    if !mod_actions.held.contains(&idx) {
                        mod_actions.held.push(idx);
                    }
                }
                if let Some(pad) = went
                    && echoes.fresh(Press::Mod(idx), Source::Pad(pad))
                    && !mod_actions.pressed.contains(&idx)
                {
                    mod_actions.pressed.push(idx);
                }
            }
        }
        if open.is_some() {
            *kept_mods = raw_held;
        } else {
            kept_mods.retain(|idx| raw_held.contains(idx));
        }
    } else {
        kept_mods.clear();
    }
    let typed = desk
        .keys
        .as_deref()
        .is_some_and(|keys| keys.get_just_pressed().next().is_some());
    let clicked = desk
        .mouse
        .as_deref()
        .is_some_and(|mouse| mouse.get_just_pressed().next().is_some());
    if typed || clicked || !reading.pads {
        next.device = Device::Keys;
    }
    // Controller only: the prompts are a pad's from the start.
    if !reading.keys
        && next.device == Device::Keys
        && let Some((_, pad, _)) = gamepads.iter().next()
    {
        next.device = Device::Pad(PadKind::of(pad.vendor_id(), pad.product_id()));
    }

    presses.pressed.clear();
    presses.shifted_pressed.clear();
    presses.modifier_held = false;
    let mut pushed = IVec2::ZERO;
    let mut look = Vec2::ZERO;
    // The action sharing the orbit's chord, if one does (`TAP_ON_ORBIT`).
    let tap = pad_map
        .chord(Action::Orbit)
        .filter(|orbit| pad_map.chord(TAP_ON_ORBIT) == Some(*orbit));
    // A stick counts as pushed (the pad in use, the orbit's button turning)
    // only past `SETTLE_MIDDLE` too, whatever the dead zone: with None, a
    // stick resting a little off its middle would otherwise take the device
    // from the mouse each frame, and keep the orbit's tap (Lock-On on the
    // right stick's click) from ever firing.
    let pushed_past = feel.dead.max(SETTLE_MIDDLE);
    for (entity, pad, sticks) in &gamepads {
        let (left, right) = (sticks.left, sticks.right);
        let used = pad
            .digital()
            .get_just_pressed()
            .any(|button| is_known(*button))
            || rest(left, pushed_past) != Vec2::ZERO
            || rest(right, pushed_past) != Vec2::ZERO;
        if used {
            next.device = Device::Pad(PadKind::of(pad.vendor_id(), pad.product_id()));
        }
        let modifier = pad_map.modifier();
        let shifted = pad.pressed(modifier);
        presses.modifier_held |= shifted;
        if shifted {
            presses.shifted_pressed.extend(
                pad.digital()
                    .get_just_pressed()
                    .filter(|button| **button != modifier && is_known(**button))
                    .copied(),
            );
        } else {
            presses.pressed.extend(
                pad.digital()
                    .get_just_pressed()
                    .filter(|button| is_known(**button))
                    .copied(),
            );
        }
        let axis = |value: f32| i32::from(value > FLICK) - i32::from(value < -FLICK);
        if pushed == IVec2::ZERO {
            pushed = IVec2::new(axis(left.x), axis(left.y));
        }
        let choosing = picking
            .as_ref()
            .filter(|_| !menus)
            .and_then(|picking| picking.choosing);
        let source = Source::Pad(entity);
        for (button, step) in PICK_STEPS {
            if choosing.is_some()
                && pad.just_pressed(button)
                && echoes.fresh(Press::Pick(step), source)
            {
                next.pick_step += step;
                *stepping = true;
            }
        }
        let wheel_step_button = pad_map.modifier();
        if wheeling
            && pad_map.chord(Action::Wheel) != Some(alone(wheel_step_button))
            && pad.just_pressed(wheel_step_button)
            && echoes.fresh(Press::WheelStep, source)
        {
            next.wheel_step += 1;
        }
        // The actions this pad pressed this frame, kept apart from the
        // other devices' until their echoes are dropped.
        let mut pad_pressed: Bits = 0;
        pressed.press(entity, pad, wheeling, pad_map, sandbox);
        let layer = |button| pressed.layer(entity, pad, button, wheeling, pad_map);
        for (action, chord) in &pad_map.bindings {
            // While a switchable combat mode (e.g. Classic KOTOR RTwP) is on
            // during play, suppress conflicting JA gamepad combat bindings,
            // LB+D-Pad chords repurposed for the Classic personal action bar,
            // and any stock chord claimed by an active mod's gamepad binding.
            // Classic mode also remaps the default bare D-pad Down Holster
            // binding to `LB+Y` so bare D-pad Down stays dedicated to the
            // target menu while keeping custom non-D-pad Holster bindings.
            let effective_chord = if !menus
                && classic_active
                && *action == Action::Holster
                && *chord == alone(GamepadButton::DPadDown)
            {
                Chord {
                    modifier: Some(modifier),
                    button: GamepadButton::North,
                }
            } else {
                *chord
            };
            if !menus
                && ((classic_active
                    && (classic_mode_suppressed(*action)
                        || matches!(action, Action::SwitchWeapons | Action::Security)))
                    || active_mod_pad_chords.contains(&effective_chord))
            {
                continue;
            }
            // A modifier's alone action (Block by default) waits for that
            // modifier to be let go once it has made a chord
            // (`Pressed::chorded`).
            if effective_chord.modifier.is_none() && pressed.chorded(entity, effective_chord.button)
            {
                continue;
            }
            let on = layer(effective_chord.button);
            // The attack's first-layer chord also attacks while the block/modifier
            // button is held, unless another chord uses its button there.
            let under_block = *action == UNDER_BLOCK
                && effective_chord.modifier.is_none()
                && matches!(
                    on,
                    Some(Some(modifier)) if !pad_map.on_modifier(modifier, effective_chord.button, sandbox)
                );
            let live =
                on == Some(effective_chord.modifier) || under_block || choosing == Some(*action);
            if !taken.keeps_pad(*action) || !live {
                continue;
            }
            if *stepping && steps(effective_chord.button) {
                continue;
            }
            if pad_map.under_block_too(*action, effective_chord) {
                next.feat_under_block |= pad.pressed(effective_chord.button);
                continue;
            }
            // The tap on the orbit's chord fires as it is let go (below).
            let on_release = *action == TAP_ON_ORBIT && tap == Some(effective_chord);
            // With "Toggle crouch" on, the pad's Crouch chord toggles.
            let action = if *action == Action::Crouch && feel.crouch_toggle {
                Action::CrouchToggle
            } else {
                *action
            };
            next.held |= Bits::from(pad.pressed(effective_chord.button)) * bit(action);
            pad_pressed |=
                Bits::from(pad.just_pressed(effective_chord.button) && !on_release) * bit(action);
        }
        next.pressed |= fresh_actions(&mut echoes, pad_pressed, source);
        if menus {
            continue;
        }
        if let Some(orbit) = tap {
            // Each pad's own hold: whether its stick turned the camera.
            let turned = orbited.entry(entity).or_default();
            if pad.just_pressed(orbit.button) {
                *turned = false;
            }
            *turned |= pad.pressed(orbit.button) && rest(right, pushed_past) != Vec2::ZERO;
            if Some(orbit.modifier) == layer(orbit.button)
                && pad.just_released(orbit.button)
                && !*turned
            {
                next.pressed |= fresh_actions(&mut echoes, bit(TAP_ON_ORBIT), source);
            }
        }
        let stick = rest(left, feel.dead);
        if stick.length() > next.stick.length() {
            next.stick = stick;
        }
        let right = rest(right, feel.dead);
        if right.length() > look.length() {
            look = right;
        }
    }

    pressed.release(|entity, button| {
        gamepads
            .get(entity)
            .is_ok_and(|(_, pad, _)| pad.pressed(button))
    });
    *stepping = *stepping
        && gamepads
            .iter()
            .any(|(_, pad, _)| PICK_STEPS.iter().any(|(button, _)| pad.pressed(*button)));
    presses.flick = IVec2::select(pushed.cmpne(*flicked), pushed, IVec2::ZERO);
    *flicked = pushed;

    // The right stick moved the power wheel's pointer while the wheel was
    // open. After the wheel closes, the stick turns nothing until it has
    // been back in its middle, so the camera does not jump as the player
    // lets go of the wheel's key.
    *wheeled = wheeling || (*wheeled && look != Vec2::ZERO);
    if *wheeled && !wheeling {
        look = Vec2::ZERO;
    }
    next.aim = look;
    next.turn = stick_turn(look, &feel, &mut boost, time.delta_secs());
    // Crouch (toggle) turns crouching on or off; a jump or a press of Crouch
    // (hold) ends it, and so does a screen or a conversation taking the
    // keys. While it is on, Crouch reads as held. Pressed while running, it
    // rolls as a tap of Crouch (hold) does (`sim::motion`'s roll from a
    // crouch at a run): Crouch is held for `ROLL_TAP_MS` and crouching is
    // not left on, so every press while running is one roll. A character
    // aiming (the aim key held, or a blaster up to its sights, a Sniper
    // Shot's steadying among them) walks whatever the keys say and never
    // rolls, so a press then toggles crouching as at a walk.
    if menus || next.pressed(Action::Jump) || next.pressed(Action::Crouch) {
        *crouched = false;
    }
    if next.pressed(Action::CrouchToggle) {
        let (forward, right) = step(&next, next.held(Action::Walk), || false);
        let aiming = next.held(Action::Aim)
            || aim
                .as_deref()
                .is_some_and(|aim| aim.1 == crate::play_view::Hands::BlasterAds);
        let running = (forward, right) != (0, 0) && !walks(forward, right) && !aiming;
        if running && !*crouched {
            *roll_left = ROLL_TAP_MS;
        } else {
            *crouched = !*crouched;
        }
    }
    if *crouched || *roll_left > 0.0 {
        next.held |= bit(Action::Crouch);
    }
    *roll_left = (*roll_left - time.delta_secs() * 1000.0).max(0.0);
    *actions = next;
}

/// What a press did in play, as `Echoes` tells a press from its echo: an
/// action (by its bit, `bit`), a mod's input (by its index in
/// `ModKeyMap::entries`), a step of the item picker, or a step of the
/// power wheel.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Press {
    Action(u32),
    Mod(usize),
    Pick(i8),
    WheelStep,
}

impl std::fmt::Debug for Press {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let named = |index: u32| {
            crate::settings::ACTIONS
                .iter()
                .find(|(action, ..)| *action as u32 == index)
                .map(|(action, ..)| *action)
        };
        match self {
            Press::Action(index) => match named(*index) {
                Some(action) => write!(f, "{action:?}"),
                None => write!(f, "action {index}"),
            },
            Press::Mod(index) => write!(f, "mod input {index}"),
            Press::Pick(step) => write!(f, "item picker step {step}"),
            Press::WheelStep => write!(f, "power wheel step"),
        }
    }
}

/// The actions of `pressed` that `source` pressed anew, without the echoes
/// of presses another device made a moment before (`Echoes::fresh`).
pub(crate) fn fresh_actions(echoes: &mut Echoes<Press>, pressed: Bits, source: Source) -> Bits {
    let mut fresh = 0;
    let mut left = pressed;
    while left != 0 {
        let index = left.trailing_zeros();
        left &= left - 1;
        if echoes.fresh(Press::Action(index), source) {
            fresh |= 1 << index;
        }
    }
    fresh
}

/// How long a press of Crouch (toggle) while running holds Crouch, so that
/// the character rolls as for a tap of Crouch (hold) (ms).
const ROLL_TAP_MS: f32 = 150.0;

/// The turn (degrees, x to the right, y down) the right stick at `look`
/// (past its dead middle) makes over `seconds`: its push shaped by the look
/// curve (`LookCurve`), growing while it is held at the edge (`boost`, kept
/// from frame to frame).
fn stick_turn(look: Vec2, feel: &PadFeel, boost: &mut f32, seconds: f32) -> Vec2 {
    *boost = if look.length() >= EDGE {
        (*boost + seconds / BOOST_SECONDS).min(1.0)
    } else {
        0.0
    };
    let rate = feel.turn * (1.0 + BOOST * *boost);
    let down = if feel.invert { 1.0 } else { -1.0 };
    let shaped = feel.curve.factor(look.length());
    Vec2::new(
        look.x * shaped * rate * seconds,
        down * look.y * shaped * rate * PITCH_SHARE * seconds,
    )
}

/// Scale stick look as the gun rises or falls. Fully raised, the turn is the
/// hip's times the sights' `zoom` (their field of view as a share of the
/// default camera's, `camera_tune::aimed_zoom`, the same in every camera) and the ADS look speed (`PadFeel::ads`) over
/// `ZOOM_MATCHED`: at 100% the view crosses the screen as fast as from the
/// default camera's hip, whatever the zoom and whichever camera aims. On the way up it eases there as the field of
/// view does (`camera_tune::Framing::aimed`), so the match holds mid-raise.
pub(crate) fn aimed_turn(turn: Vec2, raised: f32, ads: f32, zoom: f32) -> Vec2 {
    let full = zoom * ads / ZOOM_MATCHED;
    turn * (1.0 + (full - 1.0) * crate::aim_pose::eased(raised))
}

/// The pad's buttons as the key mapping names them (`South` as `A`,
/// `Cross`), for the pad played with last (an Xbox pad's until one plays),
/// and whether a pad is what plays (the key mapping opens on its tab).
fn pad_names(
    actions: Res<Actions>,
    ui: Option<ResMut<crate::ui_view::Ui>>,
    mut named: Local<Option<(PadKind, bool)>>,
) {
    let kind = match actions.device {
        Device::Pad(kind) => kind,
        Device::Keys => named.map_or(PadKind::Xbox, |(kind, _)| kind),
    };
    let now = (kind, matches!(actions.device, Device::Pad(_)));
    let Some(mut ui) = ui.filter(|_| *named != Some(now)) else {
        return;
    };
    *named = Some(now);
    ui.vm.pad_kind = kind.key().to_string();
    ui.vm.pad_names = kind.names();
    ui.vm.pad_playing = now.1;
}

/// A shake of the pad the player plays with, if it shakes. A pad has two
/// motors that feel different: the strong one (the left grip's) a heavy,
/// low thud, the weak one (the right grip's) a light, quick buzz. Each kind
/// of shake mixes them its own way, so a blow, a hit taken and the Force
/// are told apart by feel as well as by strength.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rumble {
    /// The strong motor, 0 to 1.
    pub strong: f32,
    /// The weak motor, 0 to 1.
    pub weak: f32,
    pub seconds: f32,
}

/// A hit taken shakes the pad hardest of anything but a perfect block,
/// both motors, and the more of the player's health it takes the harder and
/// longer (`taken`). A shot or a power of the player's that lands on an
/// enemy only ticks the weak motor (`DEALT`).
/// The shake of a hit taken that costs `share` of the player's most health
/// (0 to 1): a graze thuds at 0.5 for 0.15 seconds, a hit of a quarter of
/// the health or more at 0.9 for 0.3 seconds.
fn taken(share: f32) -> Rumble {
    let heavy = (share * 4.0).clamp(0.0, 1.0);
    Rumble {
        strong: 0.5 + 0.4 * heavy,
        weak: 0.35,
        seconds: 0.15 + 0.15 * heavy,
    }
}
const DEALT: Rumble = Rumble {
    strong: 0.0,
    weak: 0.18,
    seconds: 0.05,
};

/// A melee blow of the player's that meets an enemy (`melee_contact`) thumps
/// the pad: mostly the strong motor, a short, solid knock, firmer than a
/// shot's tick that lands and lighter than a hit taken. A critical blow
/// knocks harder (`MELEE_CRITICAL`).
/// A bolt the player's blade turns, deflected or reflected, chosen or
/// wild: an energy flick, the weak motor alone and the shortest shake of
/// all, so a run of them stays a crackle rather than a hum. A blow blocked
/// (`BLOCKED`) has weight a bolt does not.
const DEFLECTED: Rumble = Rumble {
    strong: 0.0,
    weak: 0.3,
    seconds: 0.035,
};
/// A bolt sent back at its shooter by an aimed deflection (block and
/// attack held, `Duel::aimed`), the skilled turn the game rewards: a
/// sharper, brighter crack than a plain one (`DEFLECTED`), mostly the weak
/// motor with a little weight, still well under a perfect block.
const AIMED_DEFLECTED: Rumble = Rumble {
    strong: 0.2,
    weak: 0.5,
    seconds: 0.06,
};
/// A blow the player's guard turns (a blade, a sword, a staff): a short
/// clash with some weight and a crisp edge, the weak motor a little ahead.
/// A hit taken is a long thud led by the strong motor (`taken`), so a block
/// and a wound never feel alike, and a turned bolt (`DEFLECTED`) is a
/// lighter flick with no weight. Well under a perfect block. One knock at a
/// time, so a flurry blocked stays separate knocks.
const BLOCKED: Rumble = Rumble {
    strong: 0.3,
    weak: 0.35,
    seconds: 0.07,
};
const MELEE_CONTACT: Rumble = Rumble {
    strong: 0.45,
    weak: 0.15,
    seconds: 0.08,
};
const MELEE_CRITICAL: Rumble = Rumble {
    strong: 0.65,
    weak: 0.2,
    seconds: 0.1,
};

/// How far the world's clock moved on since the frame before (sim ms),
/// noting `now` in `last`. None on the first frame, and when the clock went
/// back or leapt more than `JUMP_MS` ahead: a save loaded, a new level, a
/// session joined. A shake system then forgets what it saw, so what a save
/// holds (its last shot, its last perfect block, the hits in its log) is
/// never felt as new. A world held still (the pause menu, a conversation
/// holding it) moves 0.
pub(crate) fn moved(last: &mut Option<u64>, now: u64) -> Option<u64> {
    let step = last
        .filter(|was| now >= *was && now - *was <= JUMP_MS)
        .map(|was| now - was);
    *last = Some(now);
    step
}

/// The most the world's clock moves in a frame of play (`moved`): far more
/// than a slow frame's steps, far less than a load's leap.
const JUMP_MS: u64 = 1000;

/// Whether `event` is a melee blow meeting its target: a blade, a
/// lightsaber, a stun baton or a fist that lands, or that the target's
/// blade turns aside (it met the enemy all the same). A blow that could
/// not harm the target (friendly fire off, a neutral) is no contact with an
/// enemy, and a bolt, a power or a blast is no melee.
fn melee_contact(event: &sim::combat::Event) -> bool {
    use sim::combat::{Delivery, Outcome};
    let melee = matches!(
        event.weapon,
        Some(Delivery::Unarmed | Delivery::Baton | Delivery::Melee | Delivery::Saber(_))
    );
    melee
        && matches!(
            event.result,
            Outcome::Hit | Outcome::Critical | Outcome::Automatic | Outcome::Parried
        )
}

/// Whether `event` is a hit of the player's thrown lightsaber: one with a
/// saber while the player's saber is out of the hand (`away`). The throw is
/// felt as it leaves the hand and as it is caught (`forced`), not as it
/// strikes.
fn thrown_hit(event: &sim::combat::Event, away: bool) -> bool {
    away && matches!(event.weapon, Some(sim::combat::Delivery::Saber(_)))
}

/// Whether the last `shake`, sent at sim ms `last`, has ended by `now`, so
/// a new one does not overlap it (the motors add shakes that overlap).
pub(crate) fn ended(last: Option<u64>, shake: Rumble, now: u64) -> bool {
    let lasts = (shake.seconds * 1000.0).round() as u64;
    last.is_none_or(|last| now < last || now - last >= lasts)
}

/// What `felt` keeps from frame to frame, all cleared when the world's
/// clock jumps (a loaded save, a new area).
#[derive(Default)]
struct FeltKept {
    /// Whose saber was out of the hand and whose power held, last frame.
    was_away: Option<(sim::SimId, bool, bool)>,
    /// When the last turned bolt's shake ends (sim ms).
    zapped: Option<u64>,
    /// Whose block and attack were both held (an aimed deflection) last
    /// frame.
    aimed: Option<(sim::SimId, bool)>,
    /// When the last blocked blow's knock was sent (sim ms).
    blocked: Option<u64>,
    /// When the last hit's shake ends (sim ms) and its strength.
    hurting: Option<(u64, f32)>,
    /// Whose last perfect block it saw, and when it was.
    perfect_at: Option<(sim::SimId, u64)>,
}

/// The player's own character's hits, as the damage numbers follow them
/// (`floaty_view`): each fighter's events not yet seen, those that landed
/// on the player or that the player dealt, and the player's melee blows that
/// met an enemy (`melee_contact`).
fn felt(
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    seat: Option<Res<crate::sim_host::OwnSeat>>,
    mut seen: Local<BTreeMap<sim::SimId, u16>>,
    mut kept: Local<FeltKept>,
    mut clock: Local<Option<u64>>,
    mut shakes: MessageWriter<Rumble>,
) {
    let Some(presented) = presented else {
        if !seen.is_empty() {
            seen.clear();
        }
        return;
    };
    let snapshot = presented.0.current();
    if moved(&mut clock, snapshot.time_ms).is_none() {
        seen.clear();
        *kept = FeltKept::default();
    }
    let Some(me) = crate::cast::me(snapshot, seat.map_or(sim::Seat(0), |seat| seat.0)) else {
        return;
    };
    // The player's saber out of the hand: thrown, on its way back, or
    // knocked away. And a power held (lightning, drain), whose shake is its
    // steady hum (`forced`), not a tick for each of its hits. Last frame's
    // count too, so a hit on the step the saber is caught, or the power let
    // go, is still theirs.
    let fighter = (snapshot.entities.iter())
        .find(|entity| entity.id == me)
        .and_then(|entity| entity.fighter.as_ref());
    let away_now = fighter.is_some_and(|fighter| fighter.saber.thrown.is_some());
    let held_now = fighter.is_some_and(|fighter| fighter.force.channel.is_some());
    let (away, held) = match kept.was_away {
        Some((id, away, held)) if id == me => (away_now || away, held_now || held),
        _ => (away_now, held_now),
    };
    kept.was_away = Some((me, away_now, held_now));
    // A perfect block this frame shakes as one (`perfected`), not also as
    // an ordinary block.
    let perfect_at = fighter.map_or(0, |fighter| fighter.saber.duel.perfect_at);
    let perfect = kept
        .perfect_at
        .is_some_and(|(id, was)| id == me && perfect_at > was);
    kept.perfect_at = Some((me, perfect_at));
    // Block and attack held: a bolt turned now is an aimed deflection, sent
    // back at its shooter. Last frame's counts too, so a bolt met on the
    // step they are let go is still the aimed one.
    let aimed_now =
        fighter.is_some_and(|fighter| fighter.saber.duel.aimed && fighter.saber.duel.block_held);
    let aimed = aimed_now || kept.aimed.is_some_and(|(id, was)| id == me && was);
    kept.aimed = Some((me, aimed_now));
    let landed = |event: &sim::combat::Event| {
        event.damage > 0
            && matches!(
                event.result,
                sim::combat::Outcome::Hit
                    | sim::combat::Outcome::Critical
                    | sim::combat::Outcome::Automatic
            )
    };
    // One melee kick a frame at most: a swing that lands twice in a step
    // (a crit, a blade in each hand) is one blow to the hands. One tick a
    // frame of a shot or power landing too: a grenade or a power that
    // strikes a crowd is one tick, not one for each it strikes.
    let mut struck = false;
    let mut dealt = false;
    let mut turned = false;
    let mut blocked = false;
    // The share of the player's most health its hits took this frame: one
    // shake for them all, however many struck.
    let mut hurt = 0.0f32;
    for entity in &snapshot.entities {
        let Some(fighter) = entity.fighter.as_ref() else {
            continue;
        };
        let Some(last) = seen.insert(entity.id, fighter.next_event) else {
            continue;
        };
        let fresh = fighter.next_event.wrapping_sub(last);
        if fresh > u16::MAX / 2 {
            continue;
        }
        for event in fighter.newest().take(usize::from(fresh)) {
            if entity.id == me {
                if landed(event) {
                    let most = entity.sheet.as_ref().map_or(0, |sheet| sheet.max_hp);
                    hurt += event.damage as f32 / (f32::from(most.max(1)) * 100.0);
                } else if event.result == sim::combat::Outcome::Deflected
                    && !turned
                    && kept.zapped.is_none_or(|until| snapshot.time_ms >= until)
                {
                    // A bolt turned: one shake at a time, so a burst turned
                    // at once, or bolts turned on steps closer together than
                    // a shake lasts, never add up in the motors. An aimed
                    // deflection (not a wild one) cracks harder.
                    let shake = if aimed && !event.wild {
                        AIMED_DEFLECTED
                    } else {
                        DEFLECTED
                    };
                    shakes.write(shake);
                    turned = true;
                    kept.zapped = Some(snapshot.time_ms + (shake.seconds * 1000.0).round() as u64);
                } else if event.result == sim::combat::Outcome::Parried
                    && !blocked
                    && !perfect
                    && ended(kept.blocked, BLOCKED, snapshot.time_ms)
                {
                    // A blow the player's guard turned: one knock at a time,
                    // as a turned bolt's zap.
                    shakes.write(BLOCKED);
                    blocked = true;
                    kept.blocked = Some(snapshot.time_ms);
                }
            } else if event.by == Some(me) && !thrown_hit(event, away) {
                if melee_contact(event) {
                    if !struck {
                        let critical = event.result == sim::combat::Outcome::Critical;
                        shakes.write(if critical {
                            MELEE_CRITICAL
                        } else {
                            MELEE_CONTACT
                        });
                        struck = true;
                    }
                } else if landed(event) && !dealt && !(held && event.weapon.is_none()) {
                    shakes.write(DEALT);
                    dealt = true;
                }
            }
        }
    }
    if hurt > 0.0
        && let Some(shake) = hurt_shake(kept.hurting, hurt, snapshot.time_ms)
    {
        shakes.write(shake);
        let ends = snapshot.time_ms + (shake.seconds * 1000.0).round() as u64;
        kept.hurting = Some((ends, shake.strong + shake.weak));
    }
}

/// The shake for hits that took `share` of the player's most health at sim
/// ms `now`, if any, given the last hit's shake (`running`: when it ends and
/// its strength). The motors add shakes that overlap, so hits do not stack:
/// while the last hit's shake still runs, a new one is sent only if it is
/// stronger, so a heavy hit still cuts through a graze, while a stream of
/// fire drums as separate hits rather than holding the motors at full.
pub(crate) fn hurt_shake(running: Option<(u64, f32)>, share: f32, now: u64) -> Option<Rumble> {
    let shake = taken(share);
    let strength = shake.strong + shake.weak;
    let busy = running.is_some_and(|(ends, was)| now < ends && strength <= was);
    (!busy).then_some(shake)
}

/// The kick a shot the player fires gives the pad, by the gun: a pistol's
/// light and sharp (mostly the weak motor), a rifle's (and every other
/// gun's) firmer, a repeater's the firmest and heaviest, though lighter than
/// a melee blow, as it fires ten a second. Each is short, so
/// a gun that fires fast buzzes rather than shaking for as long as the
/// trigger is held.
fn shot_kick(blaster: sim::combat::sheet::Blaster) -> Rumble {
    use sim::combat::sheet::Blaster;
    match blaster {
        Blaster::Pistol => Rumble {
            strong: 0.1,
            weak: 0.25,
            seconds: 0.05,
        },
        Blaster::Repeater => Rumble {
            strong: 0.3,
            weak: 0.3,
            seconds: 0.06,
        },
        _ => Rumble {
            strong: 0.2,
            weak: 0.3,
            seconds: 0.06,
        },
    }
}

/// The gun the player's last shot left from: the hand `hands` names (bit 0
/// the right, bit 1 the left), or the first gun in hand when it names none.
fn shot_gun(sheet: &sim::combat::Sheet, hands: u8) -> Option<sim::combat::sheet::Blaster> {
    let gun = |weapon: &Option<sim::combat::Weapon>| match weapon.map(|w| w.delivery) {
        Some(sim::combat::Delivery::Blaster(blaster)) => Some(blaster),
        _ => None,
    };
    let named = (0..2)
        .filter(|hand| hands & (1 << hand) != 0)
        .find_map(|hand| gun(&sheet.weapons[hand]));
    named.or_else(|| sheet.weapons.iter().find_map(gun))
}

/// Each shot the player's own character fires kicks the pad (`shot_kick`),
/// hit or miss: a new `Shooting::fired_at` is a shot. The first frame a
/// character is seen only notes when it last fired.
fn fired(
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    seat: Option<Res<crate::sim_host::OwnSeat>>,
    mut last: Local<Option<(sim::SimId, u64)>>,
    mut clock: Local<Option<u64>>,
    mut shakes: MessageWriter<Rumble>,
) {
    let Some(presented) = presented else {
        return;
    };
    let snapshot = presented.0.current();
    if moved(&mut clock, snapshot.time_ms).is_none() {
        *last = None;
    }
    let Some(me) = crate::cast::me(snapshot, seat.map_or(sim::Seat(0), |seat| seat.0)) else {
        *last = None;
        return;
    };
    let Some(entity) = snapshot.entities.iter().find(|entity| entity.id == me) else {
        return;
    };
    let Some(shooting) = entity.fighter.as_ref().map(|fighter| &fighter.shooting) else {
        return;
    };
    let now = shooting.fired_at;
    let shot = last.is_some_and(|(id, was)| id == me && now > was);
    *last = Some((me, now));
    if shot
        && let Some(blaster) =
            (entity.sheet.as_ref()).and_then(|sheet| shot_gun(sheet, shooting.hands))
    {
        shakes.write(shot_kick(blaster));
    }
}

/// Pressing to use a door, a container, a person or anything else the
/// reticle is on gives the pad a soft tick, the weak motor alone, the
/// lightest shake of all (`target_view`).
pub(crate) const USED: Rumble = Rumble {
    strong: 0.0,
    weak: 0.15,
    seconds: 0.04,
};

/// A Force power the player casts hums through the pad once: mostly the weak
/// motor, softer and longer than a blow, a surge rather than a knock.
const CAST: Rumble = Rumble {
    strong: 0.1,
    weak: 0.4,
    seconds: 0.15,
};

/// A held power (lightning, drain, grip) buzzes in the pad all the while it
/// is held, the weak motor alone, lighter than its cast: a shake of `HELD`
/// asked for every `HELD_EVERY` seconds, each as long as the wait, so they
/// join end to end and never overlap (the motors add shakes that do).
const HELD: Rumble = Rumble {
    strong: 0.0,
    weak: 0.3,
    seconds: 0.1,
};
const HELD_EVERY: f32 = 0.1;

/// A lightsaber leaving the hand: a light flick, mostly the weak motor.
const SABER_THROWN: Rumble = Rumble {
    strong: 0.1,
    weak: 0.25,
    seconds: 0.06,
};
/// A lightsaber caught again: a firmer thump into the palm, mostly the
/// heavy motor, about as hard as a melee blow. Its hits on the way out and
/// back shake nothing (`thrown_hit`).
const SABER_CAUGHT: Rumble = Rumble {
    strong: 0.4,
    weak: 0.2,
    seconds: 0.09,
};

/// What `forced` keeps from frame to frame: whose saber it watched and
/// whether it was flying, and how long until the next held shake.
#[derive(Default)]
struct ForceKept {
    saber: Option<(sim::SimId, bool)>,
    held_wait: f32,
    clock: Option<u64>,
}

/// The pad's shakes for the Force, for the player's own character alone: a
/// kick as it casts a power (`power_fx::ForceCasts`), a steady shake while
/// it holds one, and a kick as its lightsaber leaves the hand on a throw
/// and as it is caught again. A saber knocked away and picked up is no throw.
fn forced(
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    seat: Option<Res<crate::sim_host::OwnSeat>>,
    casts: Option<Res<crate::power_fx::ForceCasts>>,
    mut kept: Local<ForceKept>,
    mut shakes: MessageWriter<Rumble>,
) {
    let Some(presented) = presented else {
        return;
    };
    let snapshot = presented.0.current();
    // The world's time, not the screen's: a held power's shake waits while
    // the world is held still (the pause menu, a conversation), and a
    // loaded save starts afresh.
    let Some(step) = moved(&mut kept.clock, snapshot.time_ms) else {
        let clock = kept.clock;
        *kept = ForceKept {
            clock,
            ..ForceKept::default()
        };
        return;
    };
    let Some(me) = crate::cast::me(snapshot, seat.map_or(sim::Seat(0), |seat| seat.0)) else {
        *kept = ForceKept::default();
        return;
    };
    if step > 0 && casts.is_some_and(|casts| casts.0.contains(&me)) {
        shakes.write(CAST);
    }
    let Some(fighter) = (snapshot.entities.iter())
        .find(|entity| entity.id == me)
        .and_then(|entity| entity.fighter.as_ref())
    else {
        return;
    };
    // The held power: a shake now, then one every `HELD_EVERY` seconds.
    if fighter.force.channel.is_some() {
        kept.held_wait -= step as f32 / 1000.0;
        if step > 0 && kept.held_wait <= 0.0 {
            shakes.write(HELD);
            kept.held_wait = HELD_EVERY;
        }
    } else {
        kept.held_wait = 0.0;
    }
    // The saber thrown: in the air on its own way now, not before. Caught:
    // gone from the air back to the hand. The first frame a character is
    // seen only notes where its saber is.
    let thrown = fighter.saber.thrown.as_ref();
    let flying = thrown.is_some_and(|thrown| thrown.flight.flies());
    if let Some((id, was_flying)) = kept.saber
        && id == me
    {
        if was_flying && thrown.is_none() {
            shakes.write(SABER_CAUGHT);
        } else if flying && !was_flying {
            shakes.write(SABER_THROWN);
        }
    }
    kept.saber = Some((me, flying));
}

/// A perfect block the player makes shakes the pad hardest of all, both
/// motors: a punchy pop, shorter than the heaviest hit taken's long thud.
const PERFECT_BLOCK: Rumble = Rumble {
    strong: 0.9,
    weak: 0.6,
    seconds: 0.2,
};

/// The shake of a medpac, a stim or a repair kit the player injects, as its
/// sound plays and the Medpac and Stim Effect starts: one short thump, as
/// of a pen tapped on the thigh, mostly on the heavy motor. It is lighter
/// and shorter than a melee blow.
pub(crate) const INJECTED: Rumble = Rumble {
    strong: 0.35,
    weak: 0.1,
    seconds: 0.07,
};

/// Each injection of the player's that lands (`StimFx::injections`, counted
/// as the effect would start, whether the effect is on or not) shakes the
/// pad (`INJECTED`). The first frame only notes the count.
pub(crate) fn injected(
    fx: Option<Res<crate::stim_fx::StimFx>>,
    mut last: Local<Option<u32>>,
    mut shakes: MessageWriter<Rumble>,
) {
    let Some(fx) = fx else {
        return;
    };
    if last.is_some_and(|was| was != fx.injections) {
        shakes.write(INJECTED);
    }
    *last = Some(fx.injections);
}

/// Each perfect block the player's own character makes shakes the pad
/// (`PERFECT_BLOCK`): a new `Duel::perfect_at` is one. The first frame a
/// character is seen only notes when it last blocked perfectly.
fn perfected(
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    seat: Option<Res<crate::sim_host::OwnSeat>>,
    mut last: Local<Option<(sim::SimId, u64)>>,
    mut clock: Local<Option<u64>>,
    mut shakes: MessageWriter<Rumble>,
) {
    let Some(presented) = presented else {
        return;
    };
    let snapshot = presented.0.current();
    if moved(&mut clock, snapshot.time_ms).is_none() {
        *last = None;
    }
    let Some(me) = crate::cast::me(snapshot, seat.map_or(sim::Seat(0), |seat| seat.0)) else {
        *last = None;
        return;
    };
    let Some(fighter) = (snapshot.entities.iter())
        .find(|entity| entity.id == me)
        .and_then(|entity| entity.fighter.as_ref())
    else {
        return;
    };
    let now = fighter.saber.duel.perfect_at;
    if last.is_some_and(|(id, was)| id == me && now > was) {
        shakes.write(PERFECT_BLOCK);
    }
    *last = Some((me, now));
}

/// An energy shield coming up on the player: a soft swell, three light
/// steps rising one after another (sim ms after it came up), each ending as
/// the next begins.
const SHIELD_UP: [(u64, Rumble); 3] = [
    (
        0,
        Rumble {
            strong: 0.0,
            weak: 0.15,
            seconds: 0.08,
        },
    ),
    (
        80,
        Rumble {
            strong: 0.05,
            weak: 0.2,
            seconds: 0.08,
        },
    ),
    (
        160,
        Rumble {
            strong: 0.1,
            weak: 0.25,
            seconds: 0.1,
        },
    ),
];
/// A hit the shield takes: a light shimmer, the weak motor alone, in place
/// of a hit taken's thud (a hit it takes whole does the player no harm).
const SHIELD_ABSORBED: Rumble = Rumble {
    strong: 0.0,
    weak: 0.2,
    seconds: 0.05,
};
/// The shield failing (spent, or broken by a shield breaker): a short
/// crackle that sputters out.
const SHIELD_FAILED: [(u64, Rumble); 2] = [
    (
        0,
        Rumble {
            strong: 0.25,
            weak: 0.35,
            seconds: 0.06,
        },
    ),
    (
        60,
        Rumble {
            strong: 0.0,
            weak: 0.2,
            seconds: 0.08,
        },
    ),
];
/// The shield running out at its time: one soft fade, gentler than a
/// failure, so the player knows it is gone.
const SHIELD_EXPIRED: Rumble = Rumble {
    strong: 0.0,
    weak: 0.15,
    seconds: 0.1,
};

/// What `shielded` keeps from frame to frame: whose shield it saw last and
/// how it stood, and the steps of a swell or a sputter still to send (sim
/// ms).
#[derive(Default)]
struct ShieldKept {
    seen: Option<(sim::SimId, Option<sim::combat::items::Shielded>)>,
    due: Vec<(u64, Rumble)>,
    /// When the last shimmer ends (sim ms): hits taken closer together
    /// than it lasts shimmer once, so they never add up in the motors.
    shimmer_until: Option<u64>,
}

/// What the player's shield did between two frames, `was` and `now`, at
/// sim ms `now_ms`: the shakes it asks for and when (sim ms).
pub(crate) fn shield_shakes(
    was: Option<sim::combat::items::Shielded>,
    now: Option<sim::combat::items::Shielded>,
    now_ms: u64,
) -> Vec<(u64, Rumble)> {
    let same = |a: &sim::combat::items::Shielded, b: &sim::combat::items::Shielded| {
        (a.row, a.id, a.until) == (b.row, b.id, b.until)
    };
    let up = || {
        SHIELD_UP
            .iter()
            .map(|(after, shake)| (now_ms + after, *shake))
            .collect()
    };
    let failed = || {
        SHIELD_FAILED
            .iter()
            .map(|(after, shake)| (now_ms + after, *shake))
            .collect()
    };
    match (was, now) {
        (None, Some(_)) => up(),
        (Some(was), Some(now)) if !same(&was, &now) => up(),
        (Some(was), Some(now)) if now.left < was.left => vec![(now_ms, SHIELD_ABSORBED)],
        (Some(was), None) if now_ms >= was.until => vec![(now_ms, SHIELD_EXPIRED)],
        (Some(_), None) => failed(),
        _ => Vec::new(),
    }
}

/// The player's own energy shield felt in the pad: a swell as it comes up,
/// a shimmer for each hit it takes, a sputter as it fails, a soft fade as it
/// runs out (`shield_shakes`). Nothing hums while it is up. The first frame
/// a character is seen, and the first after the world's clock jumps (a
/// loaded save, a new area), only note its shield, so one already up does
/// not swell again.
fn shielded(
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    seat: Option<Res<crate::sim_host::OwnSeat>>,
    mut kept: Local<ShieldKept>,
    mut clock: Local<Option<u64>>,
    mut shakes: MessageWriter<Rumble>,
) {
    let Some(presented) = presented else {
        return;
    };
    let snapshot = presented.0.current();
    if moved(&mut clock, snapshot.time_ms).is_none() {
        *kept = ShieldKept::default();
    }
    let Some(me) = crate::cast::me(snapshot, seat.map_or(sim::Seat(0), |seat| seat.0)) else {
        *kept = ShieldKept::default();
        return;
    };
    let shield = (snapshot.entities.iter())
        .find(|entity| entity.id == me)
        .and_then(|entity| entity.fighter.as_ref())
        .and_then(|fighter| fighter.pack.shield);
    if let Some((id, was)) = kept.seen
        && id == me
    {
        let asked = shield_shakes(was, shield, snapshot.time_ms);
        let now = snapshot.time_ms;
        if asked == [(now, SHIELD_ABSORBED)] {
            // A shimmer goes out at once, beside any swell under way, once
            // the last has ended.
            if kept.shimmer_until.is_none_or(|until| now >= until) {
                shakes.write(SHIELD_ABSORBED);
                kept.shimmer_until = Some(now + (SHIELD_ABSORBED.seconds * 1000.0).round() as u64);
            }
        } else if !asked.is_empty() {
            // A new swell or sputter replaces one still under way.
            kept.due = asked;
        }
    } else {
        kept.due.clear();
    }
    kept.seen = Some((me, shield));
    let now = snapshot.time_ms;
    kept.due.retain(|(at, shake)| {
        let send = *at <= now;
        if send {
            shakes.write(*shake);
        }
        !send
    });
}

/// Each pad as it connects, in the run's log: its name and maker, to tell
/// from a report which device a player's buttons came from.
fn connected(pads: Query<(Entity, &Gamepad, Option<&Name>), Added<Gamepad>>) {
    for (entity, pad, name) in &pads {
        let kind = PadKind::of(pad.vendor_id(), pad.product_id());
        info!(
            target: "pad",
            ?entity,
            name = name.map_or("?", |name| name.as_str()),
            vendor = ?pad.vendor_id().map(|id| format!("{id:04x}")),
            product = ?pad.product_id().map(|id| format!("{id:04x}")),
            ?kind,
            "pad connected"
        );
    }
}

/// How many presses a run's log keeps (`heard`): separate limits for pad
/// buttons, keyboard keys, mouse clicks, unmapped `GamepadButton::Other`
/// presses, and unmapped `GamepadAxis::Other` movements so menu clicks or
/// unmapped inputs cannot crowd out mapped pad input.
const PRESSES_LOGGED: u32 = 40;
const MOUSE_LOGGED: u32 = 16;
const OTHER_LOGGED: u32 = 8;
const OTHER_AXES_LOGGED: usize = 8;

#[derive(Default)]
struct HeardLog {
    pad_presses: u32,
    key_presses: u32,
    mouse_presses: u32,
    other: u32,
    sticks: Vec<(Entity, bool)>,
    other_axes: Vec<(Entity, u32)>,
}

/// The first presses (a pad's buttons, keys and mouse clicks) and each pad's
/// first push of either stick (plus unmapped `GamepadAxis::Other` axes), in
/// the run's log: what a player's pad sends, by the names it arrives as.
fn heard(
    pads: Query<(Entity, &Gamepad)>,
    mut axis_changes: MessageReader<GamepadAxisChangedEvent>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut logged: Local<HeardLog>,
) {
    // Keys and mouse clicks too: Steam Input can turn a pad's buttons into
    // keyboard keys and mouse clicks (a keyboard-and-mouse layout).
    for key in keys.iter().flat_map(|keys| keys.get_just_pressed()) {
        if logged.key_presses < PRESSES_LOGGED {
            logged.key_presses += 1;
            info!(target: "pad", ?key, "key pressed");
        }
    }
    for button in mouse.iter().flat_map(|mouse| mouse.get_just_pressed()) {
        if logged.mouse_presses < MOUSE_LOGGED {
            logged.mouse_presses += 1;
            info!(target: "pad", ?button, "mouse pressed");
        }
    }
    for change in axis_changes.read() {
        if let GamepadAxis::Other(code) = change.axis
            && change.value.abs() > 0.5
            && logged.other_axes.len() < OTHER_AXES_LOGGED
            && !logged.other_axes.contains(&(change.entity, code))
        {
            logged.other_axes.push((change.entity, code));
            info!(
                target: "pad",
                entity = ?change.entity,
                axis = ?change.axis,
                value = change.value,
                "unmapped axis moved"
            );
        }
    }
    for (entity, pad) in &pads {
        for button in pad.digital().get_just_pressed() {
            if is_known(*button) {
                if logged.pad_presses < PRESSES_LOGGED {
                    logged.pad_presses += 1;
                    info!(target: "pad", ?entity, ?button, "pressed");
                }
            } else if logged.other < OTHER_LOGGED {
                logged.other += 1;
                info!(target: "pad", ?entity, ?button, "unmapped button pressed");
            }
        }
        for (right, stick) in [(false, pad.left_stick()), (true, pad.right_stick())] {
            if stick.length() > 0.5 && !logged.sticks.contains(&(entity, right)) {
                logged.sticks.push((entity, right));
                let side = if right { "right" } else { "left" };
                info!(target: "pad", ?entity, side, x = stick.x, y = stick.y, "stick moved");
            }
        }
    }
}

fn rumble(
    mut asked: MessageReader<Rumble>,
    feel: Option<Res<PadFeel>>,
    actions: Res<Actions>,
    gamepads: Query<Entity, With<Gamepad>>,
    mut requests: MessageWriter<GamepadRumbleRequest>,
) {
    let on = feel.is_none_or(|feel| feel.rumble) && matches!(actions.device, Device::Pad(_));
    for shake in asked.read().filter(|_| on) {
        for gamepad in &gamepads {
            requests.write(GamepadRumbleRequest::Add {
                gamepad,
                duration: std::time::Duration::from_secs_f32(shake.seconds),
                intensity: GamepadRumbleIntensity {
                    strong_motor: shake.strong.clamp(0.0, 1.0),
                    weak_motor: shake.weak.clamp(0.0, 1.0),
                },
            });
        }
    }
}

/// Where `Actions` is read: play's systems run after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Sampled;

/// A pad's player coming to an edit box (a save's name, the character's,
/// an address) gets Steam's keyboard on the screen, where Steam shows one
/// (a Steam Deck, Big Picture); elsewhere STEAM + X or a keyboard types.
#[cfg(feature = "steam")]
fn on_screen_keyboard(
    ui: Option<ResMut<crate::ui_view::Ui>>,
    actions: Res<Actions>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut shown: Local<bool>,
) {
    let typing = ui.is_some_and(|mut ui| ui.bypass_change_detection().stack.typing());
    if typing && !*shown && matches!(actions.device, Device::Pad(_)) {
        // The keyboard keeps clear of the top third, where the screens'
        // edit boxes sit.
        let field = windows.iter().next().map_or([0, 0, 1280, 240], |window| {
            let (width, height) = (window.physical_width(), window.physical_height());
            [0, 0, width as i32, height as i32 / 3]
        });
        if !net::io::steam::floating_keyboard(field) {
            debug!(target: "pad", "no keyboard on the screen here");
        }
    }
    *shown = typing;
}

/// Clears per-session action / input buffers when returning to the main menu.
pub(crate) fn reset_session(world: &mut World) {
    if let Some(mut r) = world.get_resource_mut::<Actions>() {
        *r = Actions::default();
    }
    if let Some(mut r) = world.get_resource_mut::<ModActions>() {
        *r = ModActions::default();
    }
    if let Some(mut r) = world.get_resource_mut::<PadPresses>() {
        *r = PadPresses::default();
    }
}

pub struct PadPlugin;

#[derive(Resource, Default)]
pub(crate) struct Noclip {
    pub(crate) toggle: bool,
    pub(crate) active: bool,
    key_down: bool,
}

fn noclip(
    (pad_map, map): (Option<Res<PadMap>>, Res<KeyMap>),
    mut state: ResMut<Noclip>,
    mut actions: ResMut<Actions>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    (view, pads): (Option<Res<crate::sim_host::PresentedSnapshot>>, Pads),
    (own, sandbox): (
        Option<Res<crate::sim_host::OwnSeat>>,
        Option<Res<crate::save_view::SandboxSession>>,
    ),
    open: Option<Res<crate::ui_view::UiOpen>>,
) {
    let requested = std::mem::take(&mut state.toggle);
    if view.is_none() || own.is_none() || sandbox.is_none() {
        state.active = false;
        state.key_down = false;
        return;
    }
    let bindings = map.read(keys.as_deref(), None);
    let down = bindings
        .iter()
        .any(|(action, down, _)| *action == Action::Noclip && *down);
    let was_down = std::mem::replace(&mut state.key_down, down);
    let pressed = (down && !was_down) || actions.pressed(Action::Noclip);
    let menu = open.is_some_and(|open| open.is_open);
    if requested || (pressed && !menu) {
        state.active = !state.active;
    }
    actions.noclip = state.active;
    if !state.active || menu {
        return;
    }
    let sampled = *actions;
    let held = |action| {
        sampled.held(action) || bindings.iter().any(|(of, down, _)| *of == action && *down)
    };
    actions.flight_up = (i8::from(held(Action::Jump)) - i8::from(held(Action::Crouch))) * 127;
    let map = pad_map.as_deref().unwrap_or(PadMap::defaults());
    let boost = pads.iter().any(|(_, pad, _)| {
        pad.pressed(map.modifier())
            && !map.chord(Action::SandboxPicker).is_some_and(|chord| {
                crate::settings::ModPadMap::chord_held_with_modifier(chord, pad, map.modifier())
            })
    });
    if boost {
        actions.set_held(Action::Block, false);
    }
    actions.fast_flight = held(Action::Walk) || boost;
    let axis = |plus, minus| f32::from(i8::from(held(plus)) - i8::from(held(minus)));
    let x = axis(Action::Right, Action::Left);
    let y = axis(Action::Forward, Action::Backward);
    if x != 0.0 {
        actions.stick.x = x;
    }
    if y != 0.0 {
        actions.stick.y = y;
    }
}

impl Plugin for PadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SticksPlugin)
            .init_resource::<Actions>()
            .init_resource::<ModActions>()
            .init_resource::<ScriptedPad>()
            .init_resource::<PadPresses>()
            .init_resource::<crate::input_devices::Reading>()
            .add_message::<Rumble>()
            // Bevy's, which a run without its gamepad plugin (headless)
            // lacks.
            .add_message::<GamepadRumbleRequest>()
            // The devices the player chose are the only ones any reader
            // hears (`input_devices`).
            .add_systems(
                PreUpdate,
                crate::input_devices::lock
                    .after(bevy::input::InputSystems)
                    .before(Settled)
                    .before(crate::swallow::hold_up),
            )
            .add_systems(
                PreUpdate,
                // Photo mode keeps the actions for itself and leaves play
                // none while it is on.
                (sample, crate::photo_mode::take_keys)
                    .chain()
                    .in_set(Sampled)
                    .after(Settled)
                    .after(crate::swallow::hold_up),
            )
            .add_systems(
                Update,
                (
                    (felt, fired, forced, perfected, injected, shielded, rumble).chain(),
                    pad_names,
                    connected,
                    heard,
                ),
            );
        app.init_resource::<Noclip>().add_systems(
            PreUpdate,
            noclip.after(Sampled).before(crate::hud_api::Picked),
        );
        #[cfg(feature = "steam")]
        app.add_systems(Update, on_screen_keyboard.after(crate::ui_view::Stepped));
    }
}

pub mod linux;

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let mut checks = probes::checks();
    checks.extend(linux::probes());
    checks
}

#[cfg(feature = "probes")]
pub(crate) mod probes;
