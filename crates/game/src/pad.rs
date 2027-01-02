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
use ui::components::pad_words;

use crate::input_devices::{Echoes, Reading, Source};
use crate::settings::{Action, BAR, Input, KeyMap, Mods};

/// LB, the default button held for a chord's second layer, which has the
/// action bar. LB alone may also be bound to one action, Block by default.
pub(crate) const DEFAULT_MODIFIER: GamepadButton = GamepadButton::LeftTrigger;
/// The most buttons a controller action may have (`PadMap::with_more`).
pub use ui::screens::key_mapping::MAX_BUTTONS;
/// Alias used by pad probes.
pub(crate) const SHIFT: GamepadButton = DEFAULT_MODIFIER;

/// RB, the power wheel's button by default. It is an ordinary button and no
/// layer.
pub(crate) const RB: GamepadButton = GamepadButton::RightTrigger;

/// The second set of the action bar's slots (5 to 8) is a layer of its
/// own: Second set's chord (`Action::SecondSet`, LB with RB held by
/// default) held, A, B, X and Y use slots 5, 6, 7 and 8 at once, on their
/// press. Their chords name this stand-in for a modifier
/// (`SecondSet+South`), which no pad has: the layer is Second set's chord,
/// wherever it is bound, so moving it moves the four (`Pressed`).
pub(crate) const SECOND_SET: GamepadButton = GamepadButton::Other(0xF5);
/// Its name in a chord's name (`SecondSet+South`).
pub(crate) const SECOND_SET_NAME: &str = ui::screens::key_mapping::SECOND_SET_NAME;

/// The face buttons, whose presses with Second set's chord down are the
/// second set's, a slot bound there or not (`Pressed::press`).
pub(crate) const SET_FACES: [GamepadButton; 4] = [
    GamepadButton::South,
    GamepadButton::East,
    GamepadButton::West,
    GamepadButton::North,
];

/// `button` on the second set's layer (`SECOND_SET`).
const fn second_set(button: GamepadButton) -> Chord {
    Chord {
        modifier: Some(SECOND_SET),
        button,
        held: false,
    }
}

/// The buttons the actions have beside their own by default
/// (`PadMap::extra`): in the open power wheel B steps on (Next power)
/// and X back (Previous power), beside the D-pad's down and up, so that the
/// player steps with the right thumb and keeps moving and blocking.
const PAD_MORE: [(Action, Chord); 2] = [
    (Action::NextPower, alone(GamepadButton::East)),
    (Action::PreviousPower, alone(GamepadButton::West)),
];

/// A pad binding: a button, alone or with a modifier button held
/// (`modifier`), clicked or held (`held`). A clicked chord acts as its
/// button goes down. A held chord acts once its button has been down for
/// the hold time (`PadMap::hold_ms`), and stays on until the button is let
/// go. A click and a hold may share one button: the click then acts as the
/// button is let go before the hold time, and the hold once it is held that
/// long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub modifier: Option<GamepadButton>,
    pub button: GamepadButton,
    pub held: bool,
}

/// How long (ms) a button must be held down for a held chord to act
/// (`Chord::held`) by default. The controller options set it from
/// `HOLD_MS_LEAST` to `HOLD_MS_MOST` (`PadMap::hold_ms`). A deliberate
/// click of a controller button lasts about 80 to 150 ms, so 200 ms leaves
/// room for a deliberate click while the power wheel opens with little
/// wait. A relaxed click can reach 200 ms, so a slow tap may now and then
/// count as a hold.
pub const HOLD_MS: f32 = 200.0;

/// The shortest and longest hold times the controller options offer (ms).
pub const HOLD_MS_LEAST: f32 = 25.0;
pub const HOLD_MS_MOST: f32 = 500.0;

/// What the settings file adds to a held chord's name (`RB:Hold`,
/// `LB+South:Hold`).
pub const HOLD_SUFFIX: &str = ui::screens::key_mapping::HOLD_SUFFIX;

/// How long (ms) a long hold lasts (`LONG_HOLD`): an action too costly to
/// set off by mistake, as Quick load is, acts only once its button has been
/// held this long, whatever the Hold Time. A ring fills on the screen
/// while it goes (`LongHold`, `ui::vm::LongHoldView`) and, with Vibration
/// on, the pad rumbles more and more strongly (`long_hold_rumble`). Let go
/// sooner, nothing happens.
pub const LONG_HOLD_MS: f32 = 1500.0;
/// The same for Switch combat mode: longer than any Hold Time, and shorter
/// than Quick load's, as a switch by mistake is soon switched back.
pub const MODE_HOLD_MS: f32 = 1000.0;

/// The actions whose hold on a controller is a long one, each with how long
/// (ms): a held chord of theirs acts once held that long, not the Hold Time. The presets give them holds; a
/// click is the player's to choose, and acts as any other. A click sharing its
/// buttons (Quick save on LB with Start, beside Quick load's long hold)
/// acts as the button is let go at any time before the long hold acts
/// (`PadMap::long_beside`), not only before the Hold Time.
/// The Bindings list and the Layout tab name them by
/// `ui::screens::key_mapping::LONG_HOLD`.
pub(crate) const LONG_HOLD: [(Action, f32); 2] = [
    (Action::QuickLoad, LONG_HOLD_MS),
    (Action::SwitchCombatMode, MODE_HOLD_MS),
];

/// How long `action` is held where it is a long hold (`LONG_HOLD`).
pub(crate) fn long_hold_ms(action: Action) -> Option<f32> {
    (LONG_HOLD.iter())
        .find(|(long, _)| *long == action)
        .map(|(_, ms)| *ms)
}

const fn alone(button: GamepadButton) -> Chord {
    Chord {
        modifier: None,
        button,
        held: false,
    }
}

/// `button` alone, held for the hold time.
const fn held(button: GamepadButton) -> Chord {
    Chord {
        modifier: None,
        button,
        held: true,
    }
}

const fn shifted(button: GamepadButton) -> Chord {
    Chord {
        modifier: Some(DEFAULT_MODIFIER),
        button,
        held: false,
    }
}

/// `button` with the chord modifier held, held for the hold time.
const fn shifted_held(button: GamepadButton) -> Chord {
    Chord {
        modifier: Some(DEFAULT_MODIFIER),
        button,
        held: true,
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
/// table, Crouch in play). Start opens the menu. Select tapped opens it on
/// the equipment page and held on the map; the bumpers step through the
/// other pages, so the journal and abilities have no chord of their own, and
/// nor has the inventory. The party page is on Y held, beside the switch of
/// the leader. Quick load is a long hold of LB with
/// Start (`LONG_HOLD`), beside Quick save's tap there. The two hands, a
/// break (the menu's too) and the bug report stay the keyboard's.
///
/// RB held for the hold time opens the power wheel and keeps it open, and RB
/// clicked kicks, as RB is let go, also through the block: LB with RB has
/// no click of its own, so a player blocking kicks with a tap of RB. LB with
/// RB held is Second set (`SECOND_SET`), so its hold does not open the
/// wheel through the block (`THROUGH_BLOCK`, `PadMap::through`). The right
/// stick's click locks the camera onto an enemy, or lets go of it
/// (`lock_on`), also through the block, as LB with it is free.
/// LB held alone blocks. A player
/// may rebind both, as every other action. LB is also the layer's button,
/// so a chord with LB held is named `LB+` and another button. LB held with
/// A, B, X or Y uses the action bar's first four slots. LB held with the
/// right trigger attacks while the block is held (`UNDER_BLOCK`), which
/// aims the block. The D-pad's left and right turn the target's action
/// (Swap to previous and next interaction), as KOTOR's pad does. Its up
/// tapped is Next feat, as on `main`, and held changes the saber style
/// (with a single blade the two change the same style); its down tapped
/// switches weapons and held puts the weapon away (`Action::Holster` from a
/// hold acts at once, `holster_view`). A tap of a button with a hold acts
/// as it is let go. LB with the D-pad's left and right picks the previous
/// and the next Form, so the interaction swaps do not come through the
/// block there.
/// While the power wheel is open the D-pad's up and down step its highlight
/// on and back instead (Next and Previous power), and its left and right
/// swap the interaction by the wheel's own two (`WHEEL_ONLY`), and X and
/// B step it back and on too (`PAD_MORE`). Block blocks there. LB with the D-pad's up tapped turns between the own eyes
/// and the camera behind (View), and held is the camera's orbit (Free
/// look): holding it orbits and its stick pushed up or down zooms. LB with
/// the D-pad's down swaps the camera's shoulder. LB with the left stick's
/// click is Solo mode, and LB with Select tapped opens the action bar's
/// setup (Co-op ready while a check waits) and long held switches the
/// combat mode.
/// Security has no chord: X (Use's button) held on a lock picks it
/// (`SECURITY_HOLD`). While the seat watches (spectating), the D-pad's
/// right and left follow the next and the previous party member instead of
/// swapping the interaction (`SPECTATING_ONLY`).
///
/// The left trigger is the alternate attack. With a gun it is Aim instead
/// (`GUN`), which presses the alternate attack too (`AIM_ALSO`), so a gun
/// put away comes out as it rises: Aim has no chord with any weapon. LB
/// held with the right trigger is also the saber throw, kata and ranged
/// feat action (`HELD_UNDER_BLOCK`). The weapon in hand picks which one
/// counts, because a blaster makes the feat attack, and a blade attacks
/// while blocking.
const PAD: [(Action, Chord); 54] = {
    use GamepadButton::*;
    [
        (Action::Attack, alone(RightTrigger2)),
        (Action::AltAttack, alone(LeftTrigger2)),
        (Action::DuelAltAttack, shifted(RightTrigger2)),
        (Action::Kick, alone(RB)),
        (Action::Jump, alone(South)),
        (Action::Crouch, alone(East)),
        (Action::LeaveTalk, alone(East)),
        (Action::Use, alone(West)),
        (Action::PreviousInteraction, alone(DPadLeft)),
        (Action::NextInteraction, alone(DPadRight)),
        (Action::Leader, alone(North)),
        (Action::Party, held(North)),
        (Action::Stealth, alone(LeftThumb)),
        (Action::LockOn, alone(RightThumb)),
        (Action::Wheel, held(RB)),
        (Action::PreviousPower, alone(DPadUp)),
        (Action::NextPower, alone(DPadDown)),
        (Action::WheelPreviousInteraction, alone(DPadLeft)),
        (Action::WheelNextInteraction, alone(DPadRight)),
        (Action::WheelNextCharacter, alone(North)),
        (Action::WheelCancel, alone(Select)),
        (Action::Block, alone(SHIFT)),
        (Action::Equipment, alone(Select)),
        (Action::Map, held(Select)),
        (Action::NextFeat, alone(DPadUp)),
        (Action::SaberStyle, held(DPadUp)),
        (Action::SwitchWeapons, alone(DPadDown)),
        (Action::Holster, held(DPadDown)),
        (Action::PreviousForm, shifted(DPadLeft)),
        // The item steps, while an item slot is held (`PICKING`).
        (Action::PreviousItem, alone(DPadLeft)),
        (Action::NextItem, alone(DPadRight)),
        (Action::Form, shifted(DPadRight)),
        (Action::Bar1, shifted(South)),
        (Action::Bar2, shifted(East)),
        (Action::Bar3, shifted(West)),
        (Action::Bar4, shifted(North)),
        (Action::SecondSet, shifted_held(RB)),
        (Action::Bar5, second_set(South)),
        (Action::Bar6, second_set(East)),
        (Action::Bar7, second_set(West)),
        (Action::Bar8, second_set(North)),
        (Action::Solo, shifted(LeftThumb)),
        (Action::View, shifted(DPadUp)),
        (Action::Orbit, shifted_held(DPadUp)),
        (Action::SwapShoulder, shifted(DPadDown)),
        (Action::Follow, alone(DPadRight)),
        (Action::FollowPrevious, alone(DPadLeft)),
        (Action::QuickSave, shifted(Start)),
        (Action::QuickLoad, shifted_held(Start)),
        // Ready while a ready check waits, the action bar's setup otherwise.
        (Action::Ready, shifted(Select)),
        (Action::BarSetup, shifted(Select)),
        (Action::SwitchCombatMode, shifted_held(Select)),
        // A join request's answers: they win on their chords while one asks
        // (`Asked`), and do nothing otherwise (`sample`).
        (Action::AcceptCall, shifted(Select)),
        (Action::EndCall, shifted(Start)),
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
/// not stop the attack under the block (`PadMap::on_modifier`). The chord
/// then makes only
/// the feat attack of a blaster (`Actions::feat_under_block`), because a
/// blade attacks while it blocks there and throws nothing.
const HELD_UNDER_BLOCK: Action = Action::DuelAltAttack;

/// The actions that act only while the power wheel is open: Previous and
/// Next power step its highlight back and on by one item, wrapping round
/// (and turn the ring of more than 28 entries), as the mouse wheel steps
/// it (`Actions::wheel_step`), and the wheel's Previous and Next
/// interaction swap the interaction (and switch the lock) as Swap to
/// previous and next interaction do outside it. Those two, and Switch leader,
/// act in the open wheel as well, on a button that none of these is on. The wheel's Switch leader (Y) leads through the next party
/// member who can act, as Switch leader does outside it, and the wheel
/// stays open on their powers (`wheel_view::Wheel::led`). Its Cancel (View)
/// shuts it with nothing used (`wheel_view::Wheel::cancel`). While the wheel is open, a press of a button
/// one of them is bound to (with its modifier held, for a chord) does only
/// that, and nothing else bound to the button acts until it is let go
/// (`layer_now`). Outside the wheel they do nothing, so the button does
/// what it always does. So they share their chords with any other action,
/// and take no part in what the other chords do: no chord of theirs takes
/// a button from what comes through the block (`PadMap::through`) or makes
/// a click wait for a hold. Bound to the modifier alone, a press of it in
/// the wheel steps and does not block; otherwise LB blocks there.
pub(crate) const WHEEL_ONLY: [Action; 6] = [
    Action::PreviousPower,
    Action::NextPower,
    Action::WheelPreviousInteraction,
    Action::WheelNextInteraction,
    Action::WheelNextCharacter,
    Action::WheelCancel,
];

/// What an action of `WHEEL_ONLY` does in the open power wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WheelStep {
    /// Steps the wheel's highlight by this much.
    Power(i8),
    /// Presses this interaction swap.
    Swap(Action),
    /// Leads through the next party member who can act, the wheel staying
    /// open on their powers (`wheel_view::Wheel::led`).
    Lead,
    /// Shuts the wheel, nothing used (`wheel_view::Wheel::cancel`).
    Cancel,
}

/// What each action of `WHEEL_ONLY` does in the open power wheel.
const WHEEL_STEPS: [(Action, WheelStep); 6] = [
    (Action::PreviousPower, WheelStep::Power(-1)),
    (Action::NextPower, WheelStep::Power(1)),
    (
        Action::WheelPreviousInteraction,
        WheelStep::Swap(Action::PreviousInteraction),
    ),
    (
        Action::WheelNextInteraction,
        WheelStep::Swap(Action::NextInteraction),
    ),
    (Action::WheelNextCharacter, WheelStep::Lead),
    (Action::WheelCancel, WheelStep::Cancel),
];

/// The actions of `WHEEL_ONLY` that step the power wheel's highlight: back,
/// then on.
const WHEEL_POWER: [Action; 2] = [Action::PreviousPower, Action::NextPower];

/// The actions whose first-layer chord also works with the chord modifier
/// held ("through the block"), each with the kind of chord that does:
/// - the power wheel's hold (RB held by default); a clicked wheel does not
///   come through;
/// - Kick's click where Kick is on a button alone (RB clicked by default);
/// - Lock-On, and Swap to previous and next interaction (which also switch
///   the lock), clicked or held.
///
/// None of them lets go of the modifier's own action (Block), as no chord
/// of the modifier does (`Pressed`).
///
/// One works there only while no other action is bound to the modifier
/// with the same button the same way (`PadMap::through`): a chord there
/// that does something else always wins. An action only for a moment
/// (`MOMENT_ONLY`: End call and the rest) does not count, but a join
/// request asking wins on its answers' buttons (`Asked`). A hold of the last three also
/// gives way to a click bound there, since such a click acts from its
/// press (Free look on LB with the D-pad's left). The Layout panel
/// follows the list (`ui::screens::pad_presets::through`).
const THROUGH_BLOCK: [Through; 5] = [
    Through {
        action: Action::Wheel,
        kind: Some(true),
    },
    Through {
        action: Action::Kick,
        kind: Some(false),
    },
    Through {
        action: Action::LockOn,
        kind: None,
    },
    Through {
        action: Action::PreviousInteraction,
        kind: None,
    },
    Through {
        action: Action::NextInteraction,
        kind: None,
    },
];

/// An action of `THROUGH_BLOCK`.
struct Through {
    action: Action,
    /// The kind of its chord that comes through: held (`Some(true)`),
    /// clicked (`Some(false)`), or either (`None`).
    kind: Option<bool>,
}

impl Through {
    /// `action`'s entry, when `chord`'s kind of it comes through.
    fn of(action: Action, chord: Chord) -> Option<&'static Through> {
        THROUGH_BLOCK.iter().find(|through| {
            through.action == action && through.kind.is_none_or(|held| held == chord.held)
        })
    }
}

/// The action that may share the orbit's chord, if a player gives it that
/// chord: it then fires as the chord is let go, unless the stick turned the
/// camera meanwhile.
const TAP_ON_ORBIT: Action = Action::SaberStyle;

/// The actions that act only while the seat watches (spectating: its own
/// body down or none, I30 P3), each with the one that acts only while it
/// does not, which shares its button by default: Follow (next) and Follow
/// previous on the D-pad's right and left, beside Swap to next and
/// previous interaction (`settings::SHARES`). Only one of a pair ever
/// acts (`sample`).
pub(crate) const SPECTATING_ONLY: [(Action, Action); 2] = [
    (Action::Follow, Action::NextInteraction),
    (Action::FollowPrevious, Action::PreviousInteraction),
];

/// A context hold: while the target offers Security (a lock the body
/// could pick, `target_view`'s `Choice::Unlock`), the first action's first
/// button held for the Hold Time does the second (`PadMap::security_hold`):
/// Use's button (X by default) held picks the lock, and a tap of it, let
/// go before the Hold Time, still uses the target, as it is let go. With
/// no Security offered the button has no hold and Use acts as it goes
/// down. It follows Use wherever Use is bound, and Security keeps any
/// binding of its own.
pub(crate) const SECURITY_HOLD: (Action, Action) = (Action::Use, Action::Security);

/// Whether the target `targeted` offers Security (`SECURITY_HOLD`).
pub(crate) fn offers_security(targeted: &crate::target_view::Targeted) -> bool {
    targeted.object.is_some()
        && (targeted.choices.iter())
            .any(|choice| matches!(choice, sim::target::Choice::Unlock { .. }))
}

/// The actions that act only for a moment the game shows: answering a
/// join request (the host's request card) and leaving a conversation.
/// Their chords on the modifier take no button from what comes through
/// the block (`PadMap::through`). While a join request asks (`Asked`), its
/// answers' chords win there, and nothing comes through on their buttons. A conversation
/// keeps nothing of play from the pad (`Taken::keeps_pad`), so Leave wins
/// in one.
const MOMENT_ONLY: [Action; 3] = [Action::AcceptCall, Action::EndCall, Action::LeaveTalk];

/// The actions that answer a join request (`Asked`).
const ANSWERS: [Action; 2] = [Action::AcceptCall, Action::EndCall];

/// What waits for this player's answer now (`dialogue_view::note_asked`).
#[derive(Resource, Default, Clone, Copy, PartialEq)]
pub(crate) struct Asked {
    /// A join request, which its answers' keys would answer: the host's
    /// request card is up and nothing keeps the answer waiting.
    pub request: bool,
    /// A ready check, which Ready would answer.
    pub ready: bool,
}

/// Whether the body the player moves has a gun equipped in its right hand,
/// drawn or put away (`sim_host::note_gun_mode`): the "Guns"
/// bindings then act (`PadMap::gunned`). What the
/// hands hold for a moment (a medpac, a stim, an energy shield, a Force
/// power) does not change it: only the equipped weapon does. When in
/// doubt (no body, unarmed, a blade), not a gun.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GunMode(pub bool);

/// The map in use as it acts with a gun (`PadMap::gunned`), made once as
/// the map changes (`keep_gunned`), with the map it was made of: none
/// while it has no "Guns" binding. Made anew for each prompt it
/// would cost a copy of every binding, many times a frame.
#[derive(Resource, Debug, Default)]
pub struct GunnedMap(Option<(PadMap, PadMap)>);

impl GunnedMap {
    /// `map` as it acts with a gun: the one kept where it was made of
    /// `map`, else made now.
    pub fn of<'a>(&'a self, map: &PadMap) -> std::borrow::Cow<'a, PadMap> {
        match &self.0 {
            Some((from, gunned)) if from == map => std::borrow::Cow::Borrowed(gunned),
            _ => std::borrow::Cow::Owned(map.gunned()),
        }
    }
}

/// The map in use as `sample` reads it, with any weapon and with a gun, made
/// once as the map, KOTOR's controls or its camera changes: a copy of every
/// binding or two each frame otherwise.
#[derive(Default)]
pub(crate) struct PlayedMaps(Option<PlayedMap>);

struct PlayedMap {
    /// What the rest was made of: the map, and in KOTOR's controls whether its
    /// camera is on.
    from: (PadMap, Option<bool>),
    /// `PadMap::kotor_played`: none where the map acts as it is.
    kotor: Option<PadMap>,
    /// `PadMap::gunned`: none without a "Guns" binding.
    gun: Option<PadMap>,
}

impl PlayedMaps {
    /// `map` as it acts with any weapon, and with a gun where it has a "Guns"
    /// binding. In KOTOR's controls
    /// (`rig`: with its camera), without what does nothing there, before the
    /// guns' bindings: Pistol grip would take the right stick's click from
    /// First person.
    fn of<'a>(
        &'a mut self,
        map: &'a PadMap,
        rig: Option<bool>,
    ) -> (&'a PadMap, Option<&'a PadMap>) {
        let made = (self.0.take())
            .filter(|made| made.from.1 == rig && made.from.0 == *map)
            .unwrap_or_else(|| {
                let kotor = rig.map(|rig| map.kotor_played(rig));
                let gun = (map.has_gun()).then(|| kotor.as_ref().unwrap_or(map).gunned());
                PlayedMap {
                    from: (map.clone(), rig),
                    kotor,
                    gun,
                }
            });
        let made = self.0.insert(made);
        (made.kotor.as_ref().unwrap_or(map), made.gun.as_ref())
    }
}

/// Makes the map in use as it acts with a gun again as it changes
/// (`GunnedMap`).
fn keep_gunned(pad_map: Option<Res<PadMap>>, mut gunned: ResMut<GunnedMap>) {
    let Some(map) = pad_map.filter(|map| map.is_changed()) else {
        return;
    };
    gunned.0 = map.has_gun().then(|| ((*map).clone(), map.gunned()));
}

/// `pad_map` as it acts now: with a gun equipped (`gun`, `GunMode`), its
/// "Guns" bindings over the rest (`PadMap::gunned`), so that a badge
/// names the button that does the action with the gun in hand. It is the one
/// `gunned` keeps, not made anew each frame.
pub fn map_now<'a>(
    pad_map: Option<&'a PadMap>,
    gun: bool,
    gunned: Option<&'a GunnedMap>,
) -> Option<std::borrow::Cow<'a, PadMap>> {
    let map = pad_map?;
    Some(if gun && map.has_gun() {
        gunned.map_or_else(
            || std::borrow::Cow::Owned(map.gunned()),
            |gunned| gunned.of(map),
        )
    } else {
        std::borrow::Cow::Borrowed(map)
    })
}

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
    Some([back, on].map(|chord| ui::icons::pad_texture(kind.key(), &chord.button_names())))
}

/// The power wheel's step badges as the wheel shows them beside its two
/// arrows: back, then on, the chords of Previous and Next power
/// (`WHEEL_POWER`) drawn as the buttons of the pad that plays. Of an action
/// on several buttons the badge is one off the D-pad (`wheel_chord`): by default X
/// and B (`PAD_MORE`), not the D-pad's up and down. An action with no
/// chord has an empty name, which draws nothing. None while the keys play
/// (the mouse wheel has no hint).
pub fn wheel_badges(actions: Option<&Actions>, pad_map: Option<&PadMap>) -> Option<[String; 2]> {
    let Device::Pad(kind) = actions?.device else {
        return None;
    };
    let map = pad_map.unwrap_or_else(|| PadMap::defaults());
    Some(WHEEL_POWER.map(|action| {
        wheel_chord(map, action).map_or_else(String::new, |chord| {
            ui::icons::pad_texture(kind.key(), &chord.button_names())
        })
    }))
}

/// The chord a power wheel step badge shows for `action`: its first off
/// the D-pad, as they leave the thumb on the left stick, and
/// the D-pad's only when it has no other (none while it has none).
fn wheel_chord(map: &PadMap, action: Action) -> Option<Chord> {
    use GamepadButton::{DPadDown, DPadLeft, DPadRight, DPadUp};
    let chords = map.chords(action);
    let on_dpad = |chord: &Chord| matches!(chord.button, DPadUp | DPadDown | DPadLeft | DPadRight);
    (chords.iter().find(|chord| !on_dpad(chord)))
        .or(chords.first())
        .copied()
}

/// Whether each of the power wheel's step badges (`wheel_badges`) is a
/// held chord, which the wheel marks "Hold".
pub fn wheel_badges_held(pad_map: Option<&PadMap>) -> [bool; 2] {
    let map = pad_map.unwrap_or_else(|| PadMap::defaults());
    WHEEL_POWER.map(|action| wheel_chord(map, action).is_some_and(|chord| chord.held))
}

/// A button's name as the settings file keeps it (`South`, `DPadUp`).
pub fn button_name(button: GamepadButton) -> String {
    if button == SECOND_SET {
        return SECOND_SET_NAME.to_string();
    }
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
    /// `LeftTrigger2+South`, and held `RightTrigger:Hold` (`HOLD_SUFFIX`).
    pub fn name(self) -> String {
        format!(
            "{}{}",
            self.clicked().button_names(),
            if self.held { HOLD_SUFFIX } else { "" }
        )
    }

    /// The chord's buttons by their settings names, without `HOLD_SUFFIX`:
    /// what its button badge draws (`ui::icons::pad_texture`).
    pub fn button_names(self) -> String {
        let button = button_name(self.button);
        match self.modifier {
            Some(DEFAULT_MODIFIER) => format!("LB+{button}"),
            Some(modifier) => format!("{}+{button}", button_name(modifier)),
            None => button,
        }
    }

    /// The same buttons, clicked.
    pub fn clicked(self) -> Chord {
        Chord {
            held: false,
            ..self
        }
    }

    /// The chord a name names (`Chord::name`), if it names one. Every button
    /// may be bound alone, and any button in `BUTTONS` may be a modifier for
    /// another distinct button (`LB+South`, `LeftTrigger2+South`). A button
    /// with itself (`LB+LeftTrigger`), or legacy `RB+...` from layout 4,
    /// names no chord.
    pub fn named(name: &str) -> Option<Chord> {
        let (name, held) = match name.strip_suffix(HOLD_SUFFIX) {
            Some(name) => (name, true),
            None => (name, false),
        };
        let find_button = |btn: &str| {
            BUTTONS
                .iter()
                .copied()
                .find(|candidate| button_name(*candidate) == btn)
        };
        if let Some((mod_part, btn_part)) = name.split_once('+') {
            let modifier = if mod_part == "LB" {
                DEFAULT_MODIFIER
            } else if mod_part == SECOND_SET_NAME {
                SECOND_SET
            } else {
                find_button(mod_part)?
            };
            let button = find_button(btn_part).filter(|button| *button != modifier)?;
            Some(Chord {
                modifier: Some(modifier),
                button,
                held,
            })
        } else {
            let button = find_button(name)?;
            Some(Chord {
                modifier: None,
                button,
                held,
            })
        }
    }
}

/// Which chords do what, which button is the configured chord modifier
/// (none when the player unbinds it, `without_modifier`), and how long a
/// held chord must be held (`hold_ms`).
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct PadMap {
    pub(crate) bindings: BTreeMap<Action, Chord>,
    modifier: Option<GamepadButton>,
    /// How long (ms) a button must be held for a held chord to act.
    hold_ms: f32,
    /// The "Guns" bindings (`GunMode`): the chords each action has
    /// besides its own while the body the player moves has a gun equipped,
    /// none empty. Each is a button's with a gun: what was on it is not,
    /// then (`gunned`), but the action keeps its own chord unless another's
    /// takes that.
    gun: BTreeMap<Action, Vec<Chord>>,
    /// The chords each action has beside its own in `bindings`, its second
    /// and third buttons (`MAX_BUTTONS`, `with_more`), in order, and in a
    /// map as it acts with a gun (`gunned`) its "Guns" ones too. An
    /// action is held while any of its chords is.
    extra: Vec<(Action, Chord)>,
    /// The actions that had a chord on the chord modifier while it is
    /// unbound (`without_modifier`): their chords wait on it, so the HUD
    /// and the action bar setup page still show their slots (`reaches`),
    /// which a modifier bound again gives back.
    waiting: Vec<Action>,
    /// The left stick does not walk (`ui::vm::PadSet::still`).
    pub(crate) still: bool,
}

impl Default for PadMap {
    fn default() -> PadMap {
        PadMap {
            bindings: PAD.iter().copied().collect(),
            modifier: Some(DEFAULT_MODIFIER),
            hold_ms: HOLD_MS,
            gun: GUN
                .iter()
                .map(|(action, chord)| (*action, vec![*chord]))
                .collect(),
            extra: {
                let mut extra = PAD_MORE.to_vec();
                extra.sort_by_key(|(action, _)| *action);
                extra
            },
            waiting: Vec::new(),
            still: false,
        }
    }
}

/// The "Guns" overrides the default bindings have (`PadMap::gun`):
/// - Aim on the left trigger alone, the alternate attack's with any
///   weapon, so that with a gun it aims (and draws a gun put away,
///   `AIM_ALSO`). Aim has no chord of its own (`PAD`).
/// - Saber style on the right stick's click, which with a pistol switches
///   its grip (`grip_view`), where Lock-On is without one: a gun has no
///   use for Lock-On.
/// - Swap shoulder on LB with the right stick's click, a chord, which
///   with any weapon is free so that Lock-On comes through the block there
///   (`THROUGH_BLOCK`): a gun keeps its own click for its grip.
pub(crate) const GUN: [(Action, Chord); 3] = [
    (Action::Aim, alone(GamepadButton::LeftTrigger2)),
    (Action::SaberStyle, alone(GamepadButton::RightThumb)),
    (Action::SwapShoulder, shifted(GamepadButton::RightThumb)),
];

/// The action a gun's Aim holds too, and Aim (`sample`): with a gun the
/// alternate attack draws a gun put away (an attack raises it), which
/// Aim alone does not. So the built-in presets' LT, the alternate attack
/// alone with any weapon and Aim with a gun (`GUN`), sends both with a
/// gun, as it did before the "Guns" layer, when it was both always.
/// Without a gun Aim does nothing (`sim::world::firing` aims a blaster
/// alone), so LT without one sends the alternate attack alone.
pub(crate) const AIM_ALSO: (Action, Action) = (Action::AltAttack, Action::Aim);

/// Whether a "Guns" override of `over` on a chord leaves `base`, an
/// action without one on the same chord, unbound there with a gun: the
/// override wins, except where their moments never meet. The power
/// wheel's own actions (`WHEEL_ONLY`) and the rest share chords by
/// design, and an action only for a moment (`MOMENT_ONLY`: Leave, a join
/// request's answers) takes nothing from another.
pub(crate) fn gun_displaces(over: Action, base: Action) -> bool {
    situation(over) == situation(base)
        && !MOMENT_ONLY.contains(&over)
        && !MOMENT_ONLY.contains(&base)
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
        PadMap::with_modifier_held(modifier, true, bound)
    }

    /// `with_modifier`, the modifier only held (`only_held`) or, while it
    /// is unbound, left with any hold bound to its button, which acts as
    /// any other button does then (`without_modifier`).
    pub fn with_modifier_held(
        modifier: GamepadButton,
        only_held: bool,
        bound: impl IntoIterator<Item = (Action, Option<Chord>)>,
    ) -> PadMap {
        let mut map = PadMap {
            modifier: Some(modifier),
            ..PadMap::default()
        };
        for (action, chord) in bound {
            // The modifier only makes chords: it has no hold of its own, so
            // a held chord on it acts as it goes down, as Block on LB does.
            let chord = chord.map(|chord| {
                if only_held && chord.modifier.is_none() && chord.button == modifier {
                    chord.clicked()
                } else {
                    chord
                }
            });
            match chord {
                Some(chord) => map.bindings.insert(action, chord),
                None => map.bindings.remove(&action),
            };
        }
        map
    }

    /// The same map without the actions that `plays` leaves out, and without
    /// their "Guns" bindings, which then take no button from another action.
    pub(crate) fn only(&self, plays: impl Fn(Action) -> bool) -> PadMap {
        let mut map = self.clone();
        map.bindings.retain(|action, _| plays(*action));
        map.extra.retain(|(action, _)| plays(*action));
        map.gun.retain(|action, _| plays(*action));
        map
    }

    /// The same map as KOTOR's controls have it act: without the actions
    /// that do nothing on the pad there (`classic_mode_suppressed`,
    /// `classic_mode_inert`), so that none keeps a button from what does.
    /// Under KOTOR's camera (`rig`), nor what turns Jedi Academy's.
    fn kotor_played(&self, rig: bool) -> PadMap {
        let camera = [Action::ZoomIn, Action::ZoomOut, Action::SwapShoulder];
        let plays = |action: Action| {
            !classic_mode_suppressed(action)
                && !classic_mode_inert(action)
                && !(rig && camera.contains(&action))
        };
        self.only(plays)
    }

    /// The bindings that act in play: every one but those of the power
    /// wheel's own actions (`WHEEL_ONLY`), which act only while it is open,
    /// and the item steps (`PICKING`), which act only while an item slot is
    /// held: neither takes part in what the other chords do.
    fn played(&self) -> impl Iterator<Item = (&Action, &Chord)> {
        self.bindings
            .iter()
            .chain(self.extra.iter().map(|(action, chord)| (action, chord)))
            .filter(|(action, _)| situation(**action) == 0)
    }

    /// The power wheel's actions (`WHEEL_STEPS`) bound to `button`, each
    /// with its chord and what it does there.
    fn wheel_steps_on(
        &self,
        button: GamepadButton,
    ) -> impl Iterator<Item = (Chord, WheelStep)> + '_ {
        // Each of its buttons (`more`).
        WHEEL_STEPS.iter().flat_map(move |(action, step)| {
            (self.chords(*action).into_iter())
                .filter(move |chord| chord.button == button)
                .map(move |chord| (chord, *step))
        })
    }

    /// Whether a held chord shares the buttons of `chord`, a clicked one, so
    /// that a click of them acts only as they are let go (`Chord::held`).
    /// A held chord that comes through the chord modifier (`through`) shares
    /// the buttons of that modifier with its button.
    fn held_beside(&self, chord: Chord) -> bool {
        self.holds_beside(chord).next().is_some()
    }

    /// The actions of the held chords beside `chord` (`held_beside`).
    fn holds_beside(&self, chord: Chord) -> impl Iterator<Item = Action> + '_ {
        (self.played())
            .filter(move |(action, other)| {
                !chord.held
                    && other.held
                    && (other.clicked() == chord
                        || (chord.modifier.is_some()
                            && other.button == chord.button
                            && self.through(**action, **other) == chord.modifier))
            })
            .map(|(action, _)| *action)
    }

    /// Whether the held chords beside `chord` (`held_beside`) are all long
    /// holds (`LONG_HOLD`): Quick save's LB with Start, beside Quick
    /// load's. Its click then acts as the buttons are let go at any time
    /// before the long hold acts, not only before the Hold Time, so that a
    /// slow press saves too. How long the shortest of them lasts (ms).
    fn long_beside(&self, chord: Chord) -> Option<f32> {
        (self.holds_beside(chord).map(long_hold_ms))
            .reduce(|one, two| Some(one?.min(two?)))
            .flatten()
    }

    /// The chord modifier that `chord`, `action`'s, also works with held
    /// (`THROUGH_BLOCK`): the configured one, while `chord` is a first-layer
    /// chord of a kind `THROUGH_BLOCK` names for `action` and no other
    /// action is bound to the modifier with its button the same way (nor
    /// clicked, for a hold of an action that comes through either way).
    fn through(&self, action: Action, chord: Chord) -> Option<GamepadButton> {
        let modifier = self.modifier?;
        let entry = Through::of(action, chord)?;
        let taken = self.played().any(|(other_action, other)| {
            *other_action != action
                && !MOMENT_ONLY.contains(other_action)
                && other.modifier == Some(modifier)
                && other.button == chord.button
                && (other.held == chord.held || (entry.kind.is_none() && chord.held))
        });
        (chord.modifier.is_none() && chord.button != modifier && !taken).then_some(modifier)
    }

    /// Whether what waits for the player's answer has `chord` before anything
    /// else on it: a join request's answers (`ANSWERS`) with its modifier and
    /// button, tapped or held, and a ready check's Ready on the chord itself.
    fn waits_on(&self, asking: Asked, chord: Chord) -> bool {
        let answers = |action: &Action| {
            (self.chords(*action).iter())
                .any(|own| own.modifier == chord.modifier && own.button == chord.button)
        };
        (asking.request && ANSWERS.iter().any(answers))
            || (asking.ready && self.chords(Action::Ready).contains(&chord))
    }

    /// Whether another action than `action`, and no join request's answer, is
    /// on `chord` too.
    fn shared(&self, action: Action, chord: Chord) -> bool {
        (self.bindings.iter().map(|(other, own)| (*other, *own)))
            .chain(self.extra.iter().copied())
            .any(|(other, own)| own == chord && other != action && !ANSWERS.contains(&other))
    }

    /// Whether a join request's answer (`ANSWERS`) is bound to `modifier`
    /// with `button`, by any of its buttons.
    fn answers_on(&self, modifier: GamepadButton, button: GamepadButton) -> bool {
        ANSWERS.iter().any(|action| {
            (self.chords(*action).iter())
                .any(|chord| chord.modifier == Some(modifier) && chord.button == button)
        })
    }

    /// The same map with no chord modifier: the chords on its modifier
    /// are left unbound, and that button acts as any other does. The
    /// settings keep those chords for when a modifier is chosen again.
    pub fn without_modifier(mut self) -> PadMap {
        if let Some(modifier) = self.modifier.take() {
            let on = |chord: &Chord| chord.modifier == Some(modifier);
            let mut waiting: Vec<Action> = (self.bindings.iter())
                .filter(|(_, chord)| on(chord))
                .map(|(action, _)| *action)
                .chain(
                    (self.extra.iter())
                        .filter(|(_, chord)| on(chord))
                        .map(|(action, _)| *action),
                )
                .chain(
                    (self.gun.iter())
                        .filter(|(_, chords)| chords.iter().any(on))
                        .map(|(action, _)| *action),
                )
                .collect();
            waiting.sort();
            waiting.dedup();
            self.waiting = waiting;
            self.bindings
                .retain(|_, chord| chord.modifier != Some(modifier));
            self.extra
                .retain(|(_, chord)| chord.modifier != Some(modifier));
            for chords in self.gun.values_mut() {
                chords.retain(|chord| chord.modifier != Some(modifier));
            }
            self.gun.retain(|_, chords| !chords.is_empty());
            self.promote();
        }
        self
    }

    /// The map with `more` over the buttons its actions have beside their
    /// own (`extra`), by action: each one's second and third chords, in
    /// order, none to have its own alone. At most `MAX_BUTTONS` all told:
    /// the rest are dropped, and so is one the action has already. A held
    /// chord on the modifier is its click, as `with_modifier_held` has it
    /// (`only_held`). An action with no chord of its own takes the first.
    pub fn with_more(
        mut self,
        only_held: bool,
        more: impl IntoIterator<Item = (Action, Vec<Chord>)>,
    ) -> PadMap {
        let modifier = self.modifier;
        for (action, chords) in more {
            self.extra.retain(|(extra, _)| *extra != action);
            let mut kept: Vec<Chord> = self.bindings.get(&action).copied().into_iter().collect();
            for chord in chords {
                let chord =
                    if only_held && chord.modifier.is_none() && Some(chord.button) == modifier {
                        chord.clicked()
                    } else {
                        chord
                    };
                if !kept.contains(&chord) && kept.len() < MAX_BUTTONS {
                    kept.push(chord);
                }
            }
            let mut kept = kept.into_iter();
            if let Some(first) = kept.next() {
                self.bindings.insert(action, first);
            }
            self.extra.extend(kept.map(|chord| (action, chord)));
        }
        // In the actions' order, each one's in its own, so that the same
        // buttons make the same map however they were set.
        self.extra.sort_by_key(|(action, _)| *action);
        self
    }

    /// Each action left without a chord of its own that has more takes
    /// the first of those as its own.
    fn promote(&mut self) {
        let mut at = 0;
        while at < self.extra.len() {
            let (action, chord) = self.extra[at];
            match self.bindings.entry(action) {
                std::collections::btree_map::Entry::Occupied(_) => at += 1,
                std::collections::btree_map::Entry::Vacant(own) => {
                    own.insert(chord);
                    self.extra.remove(at);
                }
            }
        }
    }

    /// The chords `action` has beside its own (`extra`), in order: none in
    /// a map with one button an action.
    pub fn more(&self, action: Action) -> Vec<Chord> {
        (self.extra.iter())
            .filter(|(extra, _)| *extra == action)
            .map(|(_, chord)| *chord)
            .collect()
    }

    /// The same map with held chords acting after `ms` (clamped to
    /// `HOLD_MS_LEAST` to `HOLD_MS_MOST`).
    pub fn with_hold_ms(mut self, ms: f32) -> PadMap {
        self.hold_ms = ms.clamp(HOLD_MS_LEAST, HOLD_MS_MOST);
        self
    }

    /// How long (ms) a button must be held for a held chord to act
    /// (`HOLD_MS` by default).
    pub fn hold_ms(&self) -> f32 {
        self.hold_ms
    }

    /// Whether `other` binds the same chords to the same actions with the
    /// same chord modifier, whatever its hold time.
    pub fn same_bindings(&self, other: &PadMap) -> bool {
        self.bindings == other.bindings
            && self.modifier == other.modifier
            && self.gun == other.gun
            && self.extra == other.extra
    }

    /// The configured chord modifier button (`LeftTrigger` / LB by default),
    /// none when it is unbound.
    pub fn modifier(&self) -> Option<GamepadButton> {
        self.modifier
    }

    pub fn chord(&self, action: Action) -> Option<Chord> {
        self.bindings.get(&action).copied()
    }

    /// The buttons of `chord` by their settings names
    /// (`Chord::button_names`), what its badge draws; a chord of the action
    /// bar's second set (`SECOND_SET`) as Second set's buttons with its own
    /// (`LB+RightTrigger+South`).
    pub(crate) fn button_names(&self, chord: Chord) -> String {
        match (chord.modifier, self.chord(Action::SecondSet)) {
            (Some(SECOND_SET), Some(set)) => {
                format!("{}+{}", set.button_names(), button_name(chord.button))
            }
            _ => chord.button_names(),
        }
    }

    /// Whether a button of the controller's reaches `action`: it has a
    /// chord (with a gun too), and one of the second set
    /// (`SECOND_SET`) only while Second set has one. The HUD and the action
    /// bar setup page show the bar's slots a controller reaches alone.
    ///
    /// While the chord modifier is unbound, a chord on it reaches its
    /// action as it will once a modifier is bound (`waiting`), and so does
    /// Second set's: the slots stay shown, with no button, so the player
    /// can bind a modifier and have them back.
    pub fn reaches(&self, action: Action) -> bool {
        let set =
            self.chord(Action::SecondSet).is_some() || self.waiting.contains(&Action::SecondSet);
        self.waiting.contains(&action)
            || (self.chords(action).iter())
                .chain(self.gun_chords(action))
                .any(|chord| set || chord.modifier != Some(SECOND_SET))
    }

    /// Whether `chord` acts now: a slot of the second set (`SECOND_SET`)
    /// only while Second set has a chord (not one waiting on an unbound
    /// chord modifier).
    pub(crate) fn acts(&self, chord: Chord) -> bool {
        chord.modifier != Some(SECOND_SET) || self.chord(Action::SecondSet).is_some()
    }

    /// The chords `action` has besides its own with a gun (`gun`): none
    /// where it has no "Guns" binding.
    pub fn gun_chords(&self, action: Action) -> &[Chord] {
        self.gun.get(&action).map_or(&[], Vec::as_slice)
    }

    /// Whether any action has a "Guns" override.
    pub fn has_gun(&self) -> bool {
        !self.gun.is_empty()
    }

    /// The map with no "Guns" binding: the same with every weapon.
    pub fn without_guns(mut self) -> PadMap {
        self.gun.clear();
        self
    }

    /// The map with `overrides` over its "Guns" bindings, by action:
    /// the chords it has with a gun besides its own, none to have no
    /// "Guns" binding. A held chord on the modifier is its click, as
    /// `with_modifier_held` has it (`only_held`).
    pub fn with_gun(
        mut self,
        only_held: bool,
        overrides: impl IntoIterator<Item = (Action, Vec<Chord>)>,
    ) -> PadMap {
        let modifier = self.modifier;
        for (action, chords) in overrides {
            let mut kept: Vec<Chord> = Vec::new();
            for chord in chords {
                let chord =
                    if only_held && chord.modifier.is_none() && Some(chord.button) == modifier {
                        chord.clicked()
                    } else {
                        chord
                    };
                if !kept.contains(&chord) {
                    kept.push(chord);
                }
            }
            if kept.is_empty() {
                self.gun.remove(&action);
            } else {
                self.gun.insert(action, kept);
            }
        }
        self
    }

    /// The map as it acts with a gun (`GunMode`): each "Guns"
    /// binding's chord does its action (beside the action's own chord), and
    /// another action on that chord is left unbound there, as the button's
    /// "Guns" binding wins (`gun_displaces`). The rest keep their
    /// chords.
    pub fn gunned(&self) -> PadMap {
        let mut map = self.clone();
        map.gun.clear();
        if self.gun.is_empty() {
            return map;
        }
        let claimed: Vec<(Action, Chord)> = (self.gun.iter())
            .flat_map(|(action, chords)| chords.iter().map(|chord| (*action, *chord)))
            .collect();
        let displaced = |action: &Action, chord: &Chord| {
            claimed.iter().any(|(over, taken)| {
                over != action && taken == chord && gun_displaces(*over, *action)
            })
        };
        map.bindings
            .retain(|action, chord| !displaced(action, chord));
        map.extra
            .retain(|(action, chord)| !displaced(action, chord));
        // An action whose own chord a gun's takes keeps its others.
        map.promote();
        for (action, chord) in claimed {
            if map.chords(action).contains(&chord) {
                continue;
            }
            match map.bindings.entry(action) {
                std::collections::btree_map::Entry::Occupied(_) => map.extra.push((action, chord)),
                std::collections::btree_map::Entry::Vacant(own) => {
                    own.insert(chord);
                }
            }
        }
        map
    }

    /// Every chord `action` has: its own, then its others (`more`), and in
    /// a map as it acts with a gun (`gunned`) any more with a gun.
    pub fn chords(&self, action: Action) -> Vec<Chord> {
        (self.bindings.get(&action).copied().into_iter())
            .chain(
                (self.extra.iter())
                    .filter(|(extra, _)| *extra == action)
                    .map(|(_, chord)| *chord),
            )
            .collect()
    }

    /// The chord whose hold does Security while the target offers it
    /// (`SECURITY_HOLD`): Use's own chord (its first button), clicked,
    /// where no hold of another action shares its buttons. None where
    /// Use has no such chord.
    pub(crate) fn security_hold(&self) -> Option<Chord> {
        self.chord(SECURITY_HOLD.0)
            .filter(|chord| !chord.held && !self.held_beside(*chord))
    }

    /// Whether any chord bound to `Start` has its modifier held on `pad`
    /// (e.g. `LB+Start` or `LeftTrigger2+Start` for Quick save).
    pub(crate) fn is_start_chord_held(&self, pad: &Gamepad) -> bool {
        self.is_chord_held(pad, GamepadButton::Start)
    }

    /// Whether any chord bound to `button` has its modifier held on `pad`
    /// (e.g. `LB+View` for Ready and a join request's answer).
    pub(crate) fn is_chord_held(&self, pad: &Gamepad, button: GamepadButton) -> bool {
        self.played().any(|(_, chord)| {
            chord.button == button && chord.modifier.is_some_and(|modifier| pad.pressed(modifier))
        })
    }

    /// Whether an action is bound to `button` with `modifier` held. Such a
    /// button does not fall through to `UNDER_BLOCK` while `modifier` is
    /// held. The chord of `HELD_UNDER_BLOCK` does not count while it is on
    /// the attack's button (`under_block_too`). Nor does an action that does
    /// nothing there now: a join request's answer while none asks, Leave, and
    /// Ready where it gives way to another action on its chord (`asking`).
    fn on_modifier(&self, asking: Asked, modifier: GamepadButton, button: GamepadButton) -> bool {
        self.played().any(|(action, chord)| {
            let acts = if MOMENT_ONLY.contains(action) {
                asking.request && ANSWERS.contains(action)
            } else {
                *action != Action::Ready || asking.ready || !self.shared(*action, *chord)
            };
            acts && !self.under_block_too(*action, *chord)
                && !self.kata_too(*action, *chord)
                && chord.modifier == Some(modifier)
                && chord.button == button
        })
    }

    /// Whether `chord` is `HELD_UNDER_BLOCK`'s and is the block button held
    /// with the button of `UNDER_BLOCK`'s first-layer chord, so that it is
    /// also the chord of the attack made while blocking.
    pub(crate) fn under_block_too(&self, action: Action, chord: Chord) -> bool {
        action == HELD_UNDER_BLOCK
            && chord.modifier.is_some()
            && chord
                .modifier
                .is_some_and(|modifier| self.blocks_on(modifier))
            && self.attacks_on(chord.button)
    }

    /// Whether Block is on `button` alone, by any of its chords (a second
    /// or third button too).
    fn blocks_on(&self, button: GamepadButton) -> bool {
        self.chords(Action::Block).contains(&alone(button))
    }

    /// Whether `button` alone is the alternate attack's and neither Block's nor
    /// Aim's: LT by default without a gun. Pressed in the open power wheel it
    /// does nothing (`layer_now`), as a throw there would be a slip.
    fn throws_on(&self, button: GamepadButton) -> bool {
        let on = |action| self.chords(action).contains(&alone(button));
        on(Action::AltAttack) && !on(Action::Block) && !on(Action::Aim)
    }

    /// Whether `UNDER_BLOCK` (the attack) is on `button` alone, by any of
    /// its chords.
    fn attacks_on(&self, button: GamepadButton) -> bool {
        self.chords(UNDER_BLOCK).contains(&alone(button))
    }

    /// Whether `chord` is `HELD_UNDER_BLOCK`'s on the chord modifier with the
    /// button of `UNDER_BLOCK`'s first-layer chord while Block is not the
    /// modifier alone (the LT Block preset's LB with RT): the chord then
    /// holds both, the action and the attack, so that a blade makes the
    /// kata (the alternate attack with the attack). It also holds
    /// `Actions::feat_under_block`, so that a blaster makes only the feat
    /// attack and bare hands only grab, as under the block.
    pub(crate) fn kata_too(&self, action: Action, chord: Chord) -> bool {
        action == HELD_UNDER_BLOCK
            && chord.modifier.is_some()
            && chord.modifier == self.modifier
            && !chord
                .modifier
                .is_some_and(|modifier| self.blocks_on(modifier))
            && self.attacks_on(chord.button)
    }

    /// Which modifier button (if any) applies to a fresh press of `button` on
    /// `pad`. Prefers a held modifier that actually forms a chord with
    /// `button` (starting with the configured `self.modifier`), then falls
    /// back to `self.modifier` if it is held so `self.modifier` stays a
    /// dedicated second layer (suppressing the `Alone` bindings, except
    /// `UNDER_BLOCK`). The chords of the mods' inputs that act now (`mods`)
    /// count as the map's own do, so that one may have a modifier that none of
    /// the game's has.
    fn chord_modifier_for(
        &self,
        pad: &Gamepad,
        button: GamepadButton,
        mods: &[Chord],
    ) -> Option<GamepadButton> {
        let chords = || (self.played().map(|(_, chord)| chord)).chain(mods);
        // The configured modifier, held, and not the button itself.
        let held = self
            .modifier
            .filter(|&modifier| pad.pressed(modifier) && button != modifier);
        if let Some(modifier) = held
            && chords().any(|chord| chord.modifier == Some(modifier) && chord.button == button)
        {
            return Some(modifier);
        }
        if let Some(modifier) = chords().find_map(|chord| {
            chord
                .modifier
                .filter(|&m| m != button && pad.pressed(m) && chord.button == button)
        }) {
            return Some(modifier);
        }
        held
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
    /// The kind of pad the controller menu's "Controller Type" chooses
    /// (`ui::screens::options::PAD_TYPE`), None for Automatic: the pad's
    /// own kind (`PadKind::of`). It names the buttons in every prompt and
    /// picks the Layout page's drawing; the bindings stay as they are.
    pub kind: Option<PadKind>,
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
            kind: None,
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

/// The kind of pad, for its buttons' names and the Layout page's drawing.
/// `PlayStation` is the PlayStation 5's DualSense, `PlayStation4` the
/// DualShock 4, `SteamController` Valve's Steam Controller of 2026.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadKind {
    #[default]
    Xbox,
    PlayStation,
    PlayStation4,
    Nintendo,
    Deck,
    SteamController,
}

/// Sony's vendor id, and the product ids of its pads told apart: the
/// DualSense and the DualSense Edge (the PlayStation 5's), the DualShock 4
/// of both makes and its wireless adapter (the PlayStation 4's). Another
/// Sony pad is drawn as the PlayStation 5's: its buttons are PlayStation's
/// either way.
const SONY: u16 = 0x054c;
const PS5_PADS: [u16; 2] = [0x0ce6, 0x0df2];
const PS4_PADS: [u16; 3] = [0x05c4, 0x09cc, 0x0ba0];
/// Nintendo's vendor id.
const NINTENDO: u16 = 0x057e;
/// Valve's vendor id, the Steam Deck's own controls, and the Steam
/// Controller of 2026 (SDL's `controller_list.h` names them "Steam Triton":
/// wired, Bluetooth, and through its two dongles), with SDL's "Steam
/// Controller V2" ("HEADCRAB", wired 0x1201 and Bluetooth 0x1202) beside
/// it. Steam Input's virtual pad (0x11ff) and the Steam Controller of 2015
/// (0x1101, 0x1102, 0x1105, 0x1106, 0x1142) are none of these: off a Deck
/// they are Xbox's, unless Steam says what is behind the virtual pad
/// (`PadKind::with_steam`).
const VALVE: u16 = 0x28de;
const DECK_PAD: u16 = 0x1205;
const STEAM_VIRTUAL_PAD: u16 = 0x11ff;
const STEAM_CONTROLLER_PADS: [u16; 6] = [0x1302, 0x1303, 0x1304, 0x1305, 0x1201, 0x1202];

impl PadKind {
    /// Every kind, in the order the controller type setting offers them
    /// (`TYPE_CHOICES`, after Automatic).
    pub const ALL: [PadKind; 6] = [
        PadKind::Xbox,
        PadKind::PlayStation,
        PadKind::PlayStation4,
        PadKind::Deck,
        PadKind::SteamController,
        PadKind::Nintendo,
    ];

    /// By the pad's maker and model (a Steam Deck's own controls are
    /// Valve's, and Steam Input shows any pad as Valve's virtual one: on a
    /// Deck, the Deck's names). Steam's virtual pad is what Steam Input
    /// says is behind it, where Steam answers (`SteamPads::answer`). A pad
    /// that says nothing of itself is Xbox's.
    pub fn of(vendor: Option<u16>, product: Option<u16>, steam: Option<PadKind>) -> PadKind {
        PadKind::with_steam(vendor, product, on_deck(), steam)
    }

    /// `detected`, with Steam Input's answer first for Steam's virtual pad
    /// (Valve's 0x11ff): Steam's answer where it gives one, else the pad's
    /// own ids, else Xbox. Any other pad is told by its ids alone.
    pub fn with_steam(
        vendor: Option<u16>,
        product: Option<u16>,
        deck: bool,
        steam: Option<PadKind>,
    ) -> PadKind {
        match steam {
            Some(kind) if (vendor, product) == (Some(VALVE), Some(STEAM_VIRTUAL_PAD)) => kind,
            _ => PadKind::detected(vendor, product, deck),
        }
    }

    /// The kind Steam Input's name for a controller (`ESteamInputType`, as
    /// `net::io::steam::input_types` gives it) is drawn as; None for a kind
    /// without a drawing of its own (unknown, generic, PS3, Joy-Cons, touch).
    /// Steam's `SteamController` is drawn as the Steam Controller: Steam
    /// means the one of 2015 by it, and this Steamworks SDK has no name of
    /// its own for the one of 2026 (Steam gives it the nearest it knows, or
    /// `Unknown`; the log on connect shows which).
    pub fn from_steam(name: &str) -> Option<PadKind> {
        match name {
            "PS5Controller" => Some(PadKind::PlayStation),
            "PS4Controller" => Some(PadKind::PlayStation4),
            "XBox360Controller" | "XBoxOneController" => Some(PadKind::Xbox),
            "SwitchProController" => Some(PadKind::Nintendo),
            "SteamDeckController" => Some(PadKind::Deck),
            "SteamController" => Some(PadKind::SteamController),
            _ => None,
        }
    }

    /// `of`, told whether it runs on a Steam Deck.
    pub fn detected(vendor: Option<u16>, product: Option<u16>, deck: bool) -> PadKind {
        match (vendor, product) {
            (Some(SONY), Some(product)) if PS4_PADS.contains(&product) => PadKind::PlayStation4,
            (Some(SONY), Some(product)) if PS5_PADS.contains(&product) => PadKind::PlayStation,
            (Some(SONY), _) => PadKind::PlayStation,
            (Some(NINTENDO), _) => PadKind::Nintendo,
            (Some(VALVE), Some(DECK_PAD)) => PadKind::Deck,
            (Some(VALVE), Some(product)) if STEAM_CONTROLLER_PADS.contains(&product) => {
                PadKind::SteamController
            }
            (Some(VALVE), _) if deck => PadKind::Deck,
            _ => PadKind::Xbox,
        }
    }

    /// The kind `key` names (`PadKind::key`).
    pub fn named(key: &str) -> Option<PadKind> {
        PadKind::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// The kind the controller type setting's value (`TYPE_SETTING`)
    /// chooses, None for Automatic (or a value that is no kind's).
    pub fn chosen(value: &str) -> Option<PadKind> {
        PadKind::ALL
            .into_iter()
            .find(|kind| kind.setting() == value)
    }

    /// The controller type setting's value for this kind.
    pub fn setting(self) -> &'static str {
        match self {
            PadKind::Xbox => "xbox",
            PadKind::PlayStation => "ps5",
            PadKind::PlayStation4 => "ps4",
            PadKind::Nintendo => "nintendo",
            PadKind::Deck => "deck",
            PadKind::SteamController => "steam",
        }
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
            PadKind::PlayStation4 => "ps4",
            PadKind::SteamController => "steam",
        }
    }

    /// A button's name on this kind of pad, as its prompts show it.
    pub fn name(self, button: GamepadButton) -> &'static str {
        use GamepadButton::*;
        use PadKind::*;
        match (self, button) {
            (PlayStation | PlayStation4, South) => "Cross",
            (PlayStation | PlayStation4, East) => "Circle",
            (PlayStation | PlayStation4, West) => "Square",
            (PlayStation | PlayStation4, North) => "Triangle",
            (PlayStation, Select) => "Create",
            (PlayStation4, Select) => "Share",
            (PlayStation | PlayStation4, Start) => "Options",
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
            (Xbox | Deck | SteamController, Select) => "View",
            (Xbox | Deck | SteamController, Start) => "Menu",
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
            (_, DPadUp) => pad_words::DPAD_UP.words,
            (_, DPadDown) => pad_words::DPAD_DOWN.words,
            (_, DPadLeft) => pad_words::DPAD_LEFT.words,
            (_, DPadRight) => pad_words::DPAD_RIGHT.words,
            (_, Mode) => "Guide",
            _ => "?",
        }
    }

    /// A chord as its prompts show it: `X`, `RB`, `LB+A`, `L1+Cross`, `LT+A`,
    /// and a held one as `RB (hold)`.
    pub fn chord(self, chord: Chord) -> String {
        let button = self.name(chord.button);
        let buttons = match chord.modifier {
            Some(modifier) => format!("{}+{button}", self.name(modifier)),
            None => button.to_string(),
        };
        if chord.held {
            format!("{buttons} (hold)")
        } else {
            buttons
        }
    }
}

/// Steam's name for each controller's kind, or why Steam gives none.
pub type SteamHeard = Result<Vec<&'static str>, &'static str>;

/// What Steam Input says the controllers it handles are
/// (`net::io::steam::input_types`, asked by `steam_join` twice a second
/// where Steam is open): an assist to Automatic for Steam's virtual pad
/// (`PadKind::with_steam`), never needed. Without Steam (no `steam`
/// feature, Steam not running, a headless run) it holds why not, and the
/// pads are told by their ids as they always were.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct SteamPads {
    /// Steam's name for each controller's kind, or why Steam gives none.
    pub heard: SteamHeard,
}

impl Default for SteamPads {
    fn default() -> SteamPads {
        SteamPads {
            heard: Err(if cfg!(feature = "steam") {
                "Steam is not asked in this run"
            } else {
                "this build has no Steam"
            }),
        }
    }
}

impl SteamPads {
    /// The kind Steam's virtual pad is: the one kind every controller
    /// Steam lists is drawn as (one controller, or all of one kind). None
    /// where Steam lists none, any of a kind without a drawing
    /// (`PadKind::from_steam`), or kinds that differ: a virtual pad cannot
    /// be told from another, so the pads' ids decide then.
    pub fn answer(&self) -> Option<PadKind> {
        let names = self.heard.as_ref().ok()?;
        let mut kinds = names.iter().map(|name| PadKind::from_steam(name));
        let first = kinds.next()??;
        kinds.all(|kind| kind == Some(first)).then_some(first)
    }

    /// For the run's log: what Steam lists, and the kind it makes the
    /// virtual pad, or why there is no answer.
    pub fn describe(&self) -> String {
        match (&self.heard, self.answer()) {
            (Err(why), _) => format!("no answer ({why})"),
            (Ok(names), Some(kind)) => format!("{names:?} -> {kind:?}"),
            (Ok(names), None) if names.is_empty() => "no answer (no controllers)".into(),
            (Ok(names), None) => format!("{names:?} -> no answer (unknown or mixed)"),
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
    /// Pressed this frame by a pad's click that waited for its button to be
    /// let go, as a hold shares it: on for this one frame (`TapLatch`).
    tapped: Bits,
    /// The left stick, rested (`rest`): x right, y forward.
    pub stick: Vec2,
    /// Degrees the right stick turns the view this frame (x to the right,
    /// y down, as `Look::turn` takes them).
    pub turn: Vec2,
    /// Exact degrees from scripted `ui look` and stepped-target turns
    /// (`LookTurn`) that must not be scaled by `aimed_turn`.
    pub look: Vec2,
    /// Steps the item key held takes through its kinds this frame
    /// (`PICKING`, `pick_view`).
    pub pick_step: i8,
    /// The right stick, rested (`rest`), from 0 to 1 each way: x right, y
    /// up. The power wheel's pointer follows it (`wheel_view`).
    pub aim: Vec2,
    /// Steps Previous and Next power take while the power wheel is open,
    /// -1 and 1 for each press (`WHEEL_STEPS`, `wheel_view`).
    pub wheel_step: i8,
    pub device: Device,
    /// The kind of the pad played with last, as it says it is
    /// (`PadKind::of`), Xbox's until one plays. `device` names the kind
    /// the controller type setting chooses (`PadFeel::kind`), else this.
    pub detected: PadKind,
    /// Block and the alternate attack are bound to one key or mouse button
    /// (the right mouse button by default, `sim_host::share_button`).
    pub block_shared: bool,
    /// A pad holds the chord of `HELD_UNDER_BLOCK` while that chord is also
    /// the attack made while blocking (`PadMap::under_block_too`), LB with
    /// the right trigger by default. The chord does not hold the action
    /// itself then. With a blaster in hand it makes the feat attack. With a
    /// blade it is only the attack under the block.
    pub feat_under_block: bool,
    /// Holster was pressed this frame by a held chord (the D-pad's down held
    /// by default): the press is a hold already, so it puts the weapon away
    /// at once (`holster_view`), not after a hold of its own.
    pub holster_hold: bool,
    /// Quick load was pressed this frame by a tapped chord, not its long hold:
    /// asked about first (`save_view`).
    pub load_tapped: bool,
    /// Held mod input bits currently down (bits 16..64 for `Command::extra`).
    pub mod_extra: u64,
    /// A pad holds the chord modifier down (LB by default): the HUD lights
    /// the main set's buttons (`ui::vm::HudView::set_lit`).
    pub modifier_held: bool,
}

/// Mod inputs (`ModKeyMap::entries` indices) currently held or pressed this
/// frame, sampled beside [`Actions`].
#[derive(Resource, Debug, Clone, Default)]
pub struct ModActions {
    pub held: Vec<usize>,
    pub pressed: Vec<usize>,
    /// A step (-1 or 1) through what the slot of this input has, its button
    /// held on a pad (`Pressed::picked`).
    pub pick: Option<(usize, i8)>,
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

/// The actions a pad's tap can press for one drawn frame alone (RB tapped:
/// Kick; Saber style; Next feat, which is Saber style with a single blade; and
/// any other whose button a hold shares, `Actions::tapped`), kept until a
/// simulation step takes them. A tap acts as its button is let
/// go, for that frame, and a frame may have no step: at 240 frames a second,
/// or in the slow motion after a perfect block, many have none. The
/// stealth button keeps its click so too (`combat_modes::StealthToggleLatch`).
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct TapLatch {
    pending: Bits,
}

impl TapLatch {
    /// The actions a tap may press for a single frame, whatever their button.
    pub const ACTIONS: [Action; 3] = [Action::Kick, Action::SaberStyle, Action::NextFeat];

    /// Keeps this frame's presses of the actions (`ACTIONS`), and its taps.
    pub fn note(&mut self, actions: &Actions) {
        self.pending |= actions.tapped & actions.held;
        for action in Self::ACTIONS {
            if actions.pressed(action) {
                self.pending |= bit(action);
            }
        }
    }

    /// `actions` with every kept press held and pressed too, for a step's
    /// command, or none with nothing kept.
    pub fn with(&self, actions: &Actions) -> Option<Actions> {
        (self.pending != 0).then_some(Actions {
            held: actions.held | self.pending,
            pressed: actions.pressed | self.pending,
            ..*actions
        })
    }

    /// A step took the kept presses.
    pub fn clear(&mut self) {
        self.pending = 0;
    }

    /// `with`, and the presses taken.
    pub fn take(&mut self, actions: &Actions) -> Option<Actions> {
        let with = self.with(actions);
        self.clear();
        with
    }
}

/// The bindings as the prompts show them (the HUD's slots, the request
/// card, a conversation's Leave): the pad's while one plays.
#[derive(SystemParam)]
pub struct Prompts<'w> {
    keys: Option<Res<'w, KeyMap>>,
    pads: Option<Res<'w, PadMap>>,
    actions: Option<Res<'w, Actions>>,
    gun: Option<Res<'w, GunMode>>,
    gunned: Option<Res<'w, GunnedMap>>,
}

impl Prompts<'_> {
    /// The chord `action` acts by now: with a gun equipped, its "With
    /// guns" binding (`PadMap::gunned`), so that the HUD's slots name the
    /// buttons that use them with a gun in hand.
    fn chord_now(&self, action: Action) -> Option<Chord> {
        let pads = self.pads.as_deref()?;
        if self.gun.as_ref().is_some_and(|gun| gun.0) && pads.has_gun() {
            match self.gunned.as_deref() {
                Some(gunned) => gunned.of(pads).chord(action),
                None => pads.gunned().chord(action),
            }
        } else {
            pads.chord(action)
        }
    }

    /// `action`'s binding: its chord while a pad plays (its key when it
    /// has none), else its key.
    pub(crate) fn shown(&self, action: Action) -> Vec<u8> {
        let keys = self.keys.as_deref().unwrap_or(KeyMap::defaults());
        let device = self
            .actions
            .as_ref()
            .map_or(Device::Keys, |actions| actions.device);
        let pads = self.pads.as_deref().unwrap_or(PadMap::defaults());
        let shown = match device {
            Device::Pad(kind) => pads
                .chord(action)
                .and_then(|chord| prompt_chord(kind, pads, chord)),
            Device::Keys => None,
        };
        shown.map_or_else(|| keys.shown(action), String::into_bytes)
    }

    /// Whether `action` has a binding on the device in play.
    fn bound(&self, action: Action) -> bool {
        let keys = self.keys.as_deref().unwrap_or(KeyMap::defaults());
        let pads = self.pads.as_deref().unwrap_or(PadMap::defaults());
        if self.pad() {
            pads.chord(action).is_some_and(|chord| pads.acts(chord))
        } else {
            keys.input(action).is_some()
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
    /// the player's own (`token_action`). The equipment's and the
    /// inventory's buttons each name the other page's where their own has no
    /// binding on the device in play, as the two pages lead to each other.
    /// The rest stay as written.
    pub(crate) fn token(&self, token: &str, bar: Option<&Bar>) -> Option<String> {
        let action = match token_action(token, bar)? {
            Action::Equipment if !self.bound(Action::Equipment) => Action::Inventory,
            Action::Inventory
                if !self.bound(Action::Inventory) && self.bound(Action::Equipment) =>
            {
                Action::Equipment
            }
            action => action,
        };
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
        // A slot of the second set while Second set's chord waits on an
        // unbound chord modifier shows, with no button (`PadMap::reaches`).
        let pads = self.pads.as_deref().unwrap_or_else(|| PadMap::defaults());
        let chord = self.chord_now(action).filter(|chord| pads.acts(*chord));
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

    /// Whether the bindings in use reach `action` (`PadMap::reaches`) while
    /// a controller plays; the keys reach every slot.
    pub fn reaches(&self, action: Action) -> bool {
        !self.pad()
            || (self.pads.as_deref())
                .unwrap_or_else(|| PadMap::defaults())
                .reaches(action)
    }

    /// Whether a pad holds the chord modifier down this frame
    /// (`Actions::modifier_held`).
    pub fn modifier_held(&self) -> bool {
        self.actions
            .as_ref()
            .is_some_and(|actions| actions.modifier_held)
    }

    /// Whether `action` is held this frame.
    pub fn held(&self, action: Action) -> bool {
        self.actions
            .as_ref()
            .is_some_and(|actions| actions.held(action))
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
        let chord = self.chord_now(action);
        let badge = match (device, chord) {
            (Device::Pad(kind), Some(chord)) => {
                let names = (self.pads.as_ref())
                    .map_or_else(|| chord.button_names(), |pads| pads.button_names(chord));
                Some(ui::icons::pad_texture(kind.key(), &names))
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

/// `chord` of `pads` as a prompt names it on a `kind` of pad ("LB+A"): a
/// slot of the second set (`SECOND_SET`) is its button with Second set's
/// chord held ("LB+RB+A"), and none while Second set is unbound, which
/// leaves it unreached.
pub(crate) fn prompt_chord(kind: PadKind, pads: &PadMap, chord: Chord) -> Option<String> {
    if chord.modifier != Some(SECOND_SET) {
        return Some(kind.chord(chord));
    }
    let set = pads.chord(Action::SecondSet)?;
    Some(format!(
        "{}+{}",
        kind.chord(set.clicked()),
        kind.name(chord.button)
    ))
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
    ("Equip", Action::Equipment),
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
    /// Whether any connected gamepad is currently holding the pad modifier
    /// button (`LB` by default).
    pub modifier_held: bool,
    pub flick: IVec2,
}

impl PadPresses {
    pub fn any(&self, buttons: &[GamepadButton]) -> bool {
        buttons.iter().any(|button| self.pressed.contains(button))
    }
}

/// With an item's chord held and kinds to choose among, the actions that
/// step back and on through them (`pick_view`), by default on the D-pad's
/// left and right, as on `main`. They act nowhere else, so they share
/// their buttons with any other action, as the power wheel's do
/// (`situation`). Until it is let go, a button that stepped does nothing
/// else.
pub(crate) const PICKING: [(Action, i8); 2] = [(Action::PreviousItem, -1), (Action::NextItem, 1)];

/// Where `action` acts: everywhere (0), only in the open power wheel
/// (`WHEEL_ONLY`, 1) or only while an item slot is held (`PICKING`, 2).
/// Actions of two different ones never meet, so they may share chords.
pub(crate) fn situation(action: Action) -> u8 {
    if WHEEL_ONLY.contains(&action) {
        1
    } else if PICKING.iter().any(|(picks, _)| *picks == action) {
        2
    } else {
        0
    }
}

/// Whether `button` steps through an item's kinds in `map` (`PICKING`).
fn steps(map: &PadMap, button: GamepadButton) -> bool {
    PICKING.iter().any(|(action, _)| {
        map.chords(*action)
            .iter()
            .any(|chord| chord.button == button)
    })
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
const TALK_KEYS: [Action; 7] = [
    Action::AcceptCall,
    Action::EndCall,
    Action::Break,
    Action::Ready,
    Action::Follow,
    Action::FollowPrevious,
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

/// The keyboard and the mouse, and whether the mouse holds the cursor:
/// its motion and its wheel too, with how far it has moved since the pad
/// took the device (`pointer_used`).
#[derive(SystemParam)]
pub(crate) struct Desk<'w, 's> {
    keys: Option<Res<'w, ButtonInput<KeyCode>>>,
    mouse: Option<Res<'w, ButtonInput<MouseButton>>>,
    cursors: Query<'w, 's, &'static bevy::window::CursorOptions, With<bevy::window::PrimaryWindow>>,
    motion: Option<Res<'w, bevy::input::mouse::AccumulatedMouseMotion>>,
    scroll: Option<Res<'w, bevy::input::mouse::AccumulatedMouseScroll>>,
    travelled: Local<'s, f32>,
    /// The pads whose sticks were pushed as the keys or the mouse took the
    /// device (`sample`): a stick of theirs takes it back only once it has
    /// rested and is pushed anew, so that a worn stick resting off its
    /// middle does not take it in every frame, hiding the pointer.
    stuck: Local<'s, Vec<Entity>>,
}

/// How far the mouse moves (its counts, summed since the pad was last
/// used) before it takes the device back: a hand resting on it, or a
/// desk knocked, moves it a count or two.
pub(crate) const POINTER_TAKES: f32 = 6.0;

/// Whether the mouse takes the device from the pad this frame while the
/// pointer is free (a screen, a conversation): moved past
/// `POINTER_TAKES` in all since the pad was last used (`travelled`), or its wheel
/// turned. A held (locked) pointer's motion turns the view, and does not
/// take the device, as before.
pub(crate) fn pointer_used(
    free: bool,
    pad: bool,
    moved: Vec2,
    wheel: Vec2,
    travelled: &mut f32,
) -> bool {
    if !free || !pad {
        *travelled = 0.0;
        return false;
    }
    *travelled += moved.length();
    let used = *travelled > POINTER_TAKES || wheel != Vec2::ZERO;
    if used {
        *travelled = 0.0;
    }
    used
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
            | Action::CrouchToggle
            | Action::Block
            | Action::Wheel
            | Action::LockOn
            | Action::Orbit
            | Action::Attack
            | Action::AltAttack
            | Action::Aim
            | Action::DuelAltAttack
            | Action::Kata
            | Action::Kick
            | Action::NextFeat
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

/// The actions that do nothing on the pad while a mode provides KOTOR's
/// controls, though `classic_mode_suppressed` leaves them the keyboard:
/// Switch weapons (KOTOR 2's has an input of the mode's own, and K1 has one
/// weapon set), the holster, which follows the combat as K1's does
/// (`holster_view`), those of the power wheel (`WHEEL_ONLY`), which cannot
/// open, the hands, which Jedi Academy's combat alone tells apart, and the
/// second set, the item steps and the action bar's setup, which
/// serve the action bar it turns off.
pub(crate) fn classic_mode_inert(action: Action) -> bool {
    WHEEL_ONLY.contains(&action)
        || matches!(
            action,
            Action::SwitchWeapons
                | Action::Holster
                | Action::RightHand
                | Action::LeftHand
                | Action::BarSetup
                | Action::SecondSet
                | Action::PreviousItem
                | Action::NextItem
        )
}

/// Bitmask of every action suppressed by [`classic_mode_suppressed`].
fn classic_suppressed_mask() -> Bits {
    (crate::settings::ACTIONS.iter())
        .filter(|(action, ..)| classic_mode_suppressed(*action))
        .fold(0, |mask, (action, ..)| mask | bit(*action))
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
/// down on no layer: it was pressed while the power wheel was open, and it
/// only steps the wheel (`WHEEL_ONLY`) and does nothing else until it is
/// let go.
///
/// No chord of the modifier lets go of the action bound to the modifier
/// alone (Block by default): a player holding LB keeps blocking through
/// every LB chord, a bar slot, Switch weapons, Solo, Quick save and the
/// rest. The sim lowers the guard while what the chord makes the character
/// do plays (a power's or an item's use, a kick, a weapon swap) and raises
/// it again the tick after, while LB is still held.
#[derive(Default)]
pub(crate) struct Pressed {
    /// For each held `(entity, button)`, `Some(Some(mod_btn))` if it went down
    /// with `mod_btn`, `Some(None)` if alone, or `None` if swallowed (a
    /// button that steps the power wheel, pressed while it was open).
    layers: std::collections::HashMap<(Entity, GamepadButton), Option<Option<GamepadButton>>>,
    /// For each held `(entity, button)`, when it went down and whether it
    /// has been held for the hold time (`Down`). Kept on the frame it is let
    /// go.
    down: std::collections::HashMap<(Entity, GamepadButton), Down>,
    /// For each held `(entity, button)` pressed while the power wheel was
    /// open that steps it (`wheel_layer`): the modifier it went down with,
    /// if a chord of the wheel's steps has it. It steps the wheel as its
    /// chord is clicked or held (`wheel_steps`), and does nothing else.
    wheel: std::collections::HashMap<(Entity, GamepadButton), Option<GamepadButton>>,
    /// For each held `(entity, button)`, whether it went down with a gun
    /// (`GunMode`): it acts by that mode's map until it is let go
    /// (`gun_of`), as a layer does.
    guns: std::collections::HashMap<(Entity, GamepadButton), bool>,
    /// For each held `(entity, button)`, whether the target offered
    /// Security as it went down (`security_hold`): its hold does Security
    /// until it is let go, whatever the target does meanwhile.
    locks: std::collections::HashMap<(Entity, GamepadButton), bool>,
    /// The pads whose second set of the action bar's slots (`SECOND_SET`)
    /// used a slot while Second set's chord is down: its let-go never
    /// makes the click of the same buttons (Next feat), however soon.
    set_used: std::collections::HashSet<Entity>,
    /// The held `(entity, button)`s that chose what a mode's slot has
    /// (`ModActions::pick`): the slot's own and the one that stepped it,
    /// and those down as KOTOR's controls came on. They do nothing else until
    /// pressed again.
    picked: std::collections::HashSet<(Entity, GamepadButton)>,
    /// Whether KOTOR's controls were on the frame before.
    classic: bool,
}

/// Whether the button of a mode's input `id` chooses what it uses while held
/// (`ModActions::pick`): a slot's (`combat_modes::NUMBERED`), as an item
/// slot's does in Jedi Academy's controls (`PICKING`).
fn picks_with(id: &str) -> bool {
    crate::combat_modes::NUMBERED
        .iter()
        .any(|slot| id.starts_with(slot))
}

/// A button held down: when it went down (ms of `Time`), whether it has
/// been held for the hold time (`PadMap::hold_ms`), and whether it got
/// there this frame.
#[derive(Debug, Clone, Copy, Default)]
struct Down {
    at: f64,
    long: bool,
    crossed: bool,
    /// How long it has been held (ms), this frame and the frame before.
    held: f64,
    was: f64,
}

impl Down {
    /// Whether it has been held for `ms`, a long hold's time, and whether it
    /// got there this frame.
    fn longer(&self, ms: f32) -> (bool, bool) {
        let ms = f64::from(ms);
        (self.held >= ms, self.held >= ms && self.was < ms)
    }
}

/// The modifier (if any) a press of `button` on `pad` counts on now. While the
/// power wheel is open (`wheeling`), every button counts as pressed alone, so
/// LB blocks there where it steps nothing, and a button that steps the wheel (`wheel_layer`) is no
/// layer: it only steps the wheel until it is let go (`Pressed::wheel`). Nor is
/// one that would throw the lightsaber there (`PadMap::throws_on`): it does
/// nothing until it is let go. `mods` are the chords of the mods' inputs that
/// act now.
fn layer_now(
    pad: &Gamepad,
    button: GamepadButton,
    wheeling: bool,
    pad_map: &PadMap,
    mods: &[Chord],
) -> Option<Option<GamepadButton>> {
    if wheeling {
        if wheel_layer(pad, button, pad_map).is_some() || pad_map.throws_on(button) {
            None
        } else {
            Some(None)
        }
    } else {
        Some(pad_map.chord_modifier_for(pad, button, mods))
    }
}

/// Whether a press of `button` on `pad` acts in the open power wheel, and on
/// which layer: with the modifier held that a chord of one of the wheel's
/// own actions (`WHEEL_ONLY`) on `button` has, or alone where one of them is on
/// `button` alone, whatever else is held. None where neither is.
fn wheel_layer(
    pad: &Gamepad,
    button: GamepadButton,
    pad_map: &PadMap,
) -> Option<Option<GamepadButton>> {
    let chords: Vec<Chord> = pad_map
        .wheel_steps_on(button)
        .map(|(chord, _)| chord)
        .collect();
    chords
        .iter()
        .find_map(|chord| chord.modifier.filter(|modifier| pad.pressed(*modifier)))
        .map(Some)
        .or_else(|| {
            chords
                .iter()
                .any(|chord| chord.modifier.is_none())
                .then_some(None)
        })
}

impl Pressed {
    /// Records the modifier of the buttons `pad` pressed this frame
    /// (`layer_now`), with the chords of the mods' inputs that act now
    /// (`mods`). It also times the buttons held at `now` (ms of `Time`,
    /// `Down`).
    fn press(
        &mut self,
        entity: Entity,
        pad: &Gamepad,
        (wheeling, now): (bool, f64),
        pad_map: &PadMap,
        mods: &[Chord],
    ) {
        for (_, down) in self
            .down
            .iter_mut()
            .filter(|((owner, _), _)| *owner == entity)
        {
            let long = now - down.at >= f64::from(pad_map.hold_ms());
            down.crossed = long && !down.long;
            down.long = long;
            down.was = down.held;
            down.held = now - down.at;
        }
        // Second set's chords: its own and any other buttons it is on.
        let sets = pad_map.chords(Action::SecondSet);
        // Second set's chords let go: the next one starts afresh.
        if !sets.is_empty()
            && (sets.iter()).all(|set| !pad.pressed(set.button) && !pad.just_released(set.button))
        {
            self.set_used.remove(&entity);
        }
        // Either order (`second_set_join`): the set's button down on its own a
        // moment, then its modifier, is Second set's chord.
        for set in &sets {
            self.second_set_join(entity, pad, *set, (wheeling, now));
        }
        // The wheel shut while a button that stepped it is still held: where
        // Block is on that button alone (LB by default), it blocks again from
        // now, as the block comes back after any action while LB is held, so
        // that the player need not let LB go and press it again. Any of
        // Block's buttons alike.
        if !wheeling {
            for block in pad_map.chords(Action::Block) {
                let key = (entity, block.button);
                if block.modifier.is_none() && self.wheel.remove(&key).is_some() {
                    self.layers
                        .insert(key, layer_now(pad, block.button, false, pad_map, mods));
                }
            }
        }
        for button in pad
            .digital()
            .get_just_pressed()
            .filter(|button| is_known(**button))
        {
            self.down.insert(
                (entity, *button),
                Down {
                    at: now,
                    ..Down::default()
                },
            );
            let layer = layer_now(pad, *button, wheeling, pad_map, mods);
            self.layers.insert((entity, *button), layer);
            match wheel_layer(pad, *button, pad_map).filter(|_| wheeling) {
                Some(wheel) => self.wheel.insert((entity, *button), wheel),
                None => self.wheel.remove(&(entity, *button)),
            };
        }
        // With Second set's chord down, A, B, X and Y are its slots: a slot
        // used, the chord's let-go makes nothing.
        if !wheeling && (sets.iter()).any(|set| self.second_set_down(entity, pad, *set)) {
            for button in pad.digital().get_just_pressed() {
                // A face button is the set's even where its slot is
                // unbound: it then does nothing, rather than LB's slot.
                let on_set = SET_FACES.contains(button)
                    || (pad_map.played().map(|(_, chord)| chord))
                        .chain(mods)
                        .any(|chord| chord.modifier == Some(SECOND_SET) && chord.button == *button);
                if on_set {
                    self.layers
                        .insert((entity, *button), Some(Some(SECOND_SET)));
                    self.set_used.insert(entity);
                }
            }
        }
    }

    /// Second set's chord `set` begun the other way round: its button (RB)
    /// went down on its own no longer than the Hold Time ago (the frame it
    /// is reached included), and its modifier (LB) goes down now,
    /// with the power wheel shut. The button then counts as pressed with
    /// the modifier, and its hold is timed from now. LB pressed once the
    /// wheel is open blocks instead.
    fn second_set_join(
        &mut self,
        entity: Entity,
        pad: &Gamepad,
        set: Chord,
        (wheeling, now): (bool, f64),
    ) {
        let Some(modifier) = set.modifier.filter(|modifier| pad.just_pressed(*modifier)) else {
            return;
        };
        let key = (entity, set.button);
        let alone = self.layers.get(&key) == Some(&Some(None));
        // Not yet held long, or long from this very frame (`Down::crossed`).
        let soon = (self.down.get(&key)).is_some_and(|down| !down.long || down.crossed);
        if wheeling || !alone || !soon || !pad.pressed(set.button) {
            return;
        }
        self.layers.insert(key, Some(Some(modifier)));
        self.down.insert(
            key,
            Down {
                at: now,
                ..Down::default()
            },
        );
    }

    /// Whether Second set's chord `set` is down on `pad`: its button held on
    /// its modifier's layer, and the modifier held.
    fn second_set_down(&self, entity: Entity, pad: &Gamepad, set: Chord) -> bool {
        pad.pressed(set.button)
            && self.layers.get(&(entity, set.button)) == Some(&Some(set.modifier))
            && set.modifier.is_none_or(|modifier| pad.pressed(modifier))
    }

    /// Whether `entity` used a slot of the second set while Second set's
    /// chord is (or was, on its let-go's frame) down.
    fn second_set_used(&self, entity: Entity) -> bool {
        self.set_used.contains(&entity)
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
            .unwrap_or_else(|| layer_now(pad, button, wheeling, pad_map, &[]))
    }

    /// Whether `button` of `entity` went down with `modifier`, while it is
    /// held or on the frame it is let go.
    fn went_with(
        &self,
        entity: Entity,
        button: GamepadButton,
        modifier: Option<GamepadButton>,
    ) -> bool {
        self.layers.get(&(entity, button)) == Some(&Some(modifier))
    }

    /// Whether the press of `button` of `entity` only steps the open power
    /// wheel, or uses a slot of the action bar's second set: it does nothing
    /// else until the button is let go.
    fn apart(&self, entity: Entity, button: GamepadButton) -> bool {
        matches!(
            self.layers.get(&(entity, button)),
            Some(None | Some(Some(SECOND_SET)))
        )
    }

    /// How long ago `button` of `entity` went down (seconds), for an echo of
    /// that press (`Echoes::fresh_after`).
    fn ago(&self, entity: Entity, button: GamepadButton) -> f32 {
        self.down(entity, button)
            .map_or(0.0, |down| (down.held / 1000.0) as f32)
    }

    /// How long `button` of `entity` has been down (`Down`), while it is
    /// held or on the frame it is let go.
    fn down(&self, entity: Entity, button: GamepadButton) -> Option<Down> {
        self.down.get(&(entity, button)).copied()
    }

    /// Forgets the buttons no pad holds any longer.
    fn release(&mut self, held: impl Fn(Entity, GamepadButton) -> bool) {
        self.layers
            .retain(|(entity, button), _| held(*entity, *button));
        self.down
            .retain(|(entity, button), _| held(*entity, *button));
        self.wheel
            .retain(|(entity, button), _| held(*entity, *button));
        self.guns
            .retain(|(entity, button), _| held(*entity, *button));
        self.locks
            .retain(|(entity, button), _| held(*entity, *button));
    }

    /// Notes whether the target offered Security (`lock`) as the buttons
    /// `pad` pressed this frame went down.
    fn lock_press(&mut self, entity: Entity, pad: &Gamepad, lock: bool) {
        for button in pad.digital().get_just_pressed() {
            self.locks.insert((entity, *button), lock);
        }
    }

    /// Whether `button` of `entity` went down while the target offered
    /// Security, while it is held or on the frame it is let go, else
    /// whether it does now.
    fn lock_of(&self, entity: Entity, button: GamepadButton, now: bool) -> bool {
        self.locks.get(&(entity, button)).copied().unwrap_or(now)
    }

    /// Notes the mode (`gun`) the buttons `pad` pressed this frame went
    /// down in.
    fn gun_press(&mut self, entity: Entity, pad: &Gamepad, gun: bool) {
        for button in pad.digital().get_just_pressed() {
            self.guns.insert((entity, *button), gun);
        }
    }

    /// Whether `button` of `entity` acts with a gun: as it went down, while
    /// it is held or on the frame it is let go, else as the mode is now.
    fn gun_of(&self, entity: Entity, button: GamepadButton, now: bool) -> bool {
        self.guns.get(&(entity, button)).copied().unwrap_or(now)
    }

    /// What `entity`'s presses in the open power wheel do this frame
    /// (`wheel`), on `pad`: the steps of its highlight they take, and the
    /// interaction swaps they press (`WheelStep`). A clicked chord of the
    /// wheel's own acts as its button goes down, or as it is let go before
    /// the hold time where a held one shares its buttons; a held one once it
    /// is held for the hold time.
    fn wheel_steps(&self, entity: Entity, pad: &Gamepad, pad_map: &PadMap) -> (i8, Bits) {
        let (mut steps, mut swaps) = (0, 0);
        for (&(owner, button), &layer) in &self.wheel {
            if owner != entity {
                continue;
            }
            let on: Vec<(Chord, WheelStep)> = pad_map
                .wheel_steps_on(button)
                .filter(|(chord, _)| chord.modifier == layer)
                .collect();
            let beside = on.iter().any(|(chord, _)| chord.held);
            let down = self.down(entity, button);
            for (chord, step) in on {
                let went = if chord.held {
                    pad.pressed(button) && down.is_some_and(|down| down.crossed)
                } else if beside {
                    // Let go on the very frame the hold time is reached: the
                    // hold never acted (the button is up), so it is a click.
                    pad.just_released(button) && down.is_some_and(|down| !down.long || down.crossed)
                } else {
                    pad.just_pressed(button)
                };
                match step {
                    WheelStep::Power(by) if went => steps += by,
                    WheelStep::Swap(action) if went => swaps |= bit(action),
                    WheelStep::Lead if went => swaps |= bit(Action::WheelNextCharacter),
                    WheelStep::Cancel if went => swaps |= bit(Action::WheelCancel),
                    _ => {}
                }
            }
        }
        (steps, swaps)
    }
}

/// Reads this frame's `Actions` (after bevy's input, before play). The
/// screens have the pad while one of `Busy` is up (a screen, a
/// conversation, a movie). Photo mode has the whole pad, the sticks too, in
/// a conversation as well. As it ends, what is still held reads as up until
/// it is let go, as when a screen closes.
/// Whether the body has a gun (`GunMode`), and the pad's bindings as they
/// act (`PlayedMaps`).
type Guns<'w, 's> = (Option<Res<'w, GunMode>>, Local<'s, PlayedMaps>);

/// A long hold under way on a pad (`LONG_HOLD`), as `sample` read it this
/// frame: how far it has gone (0 to 1, from the Hold Time to
/// `LONG_HOLD_MS`, so that a click let go sooner never shows it), its
/// action and chord, and the pad holding it; `done` on the frame it
/// reaches its end and its action acts. None of it while no long hold
/// goes. The ring on the screen (`long_hold_view`) and the rumble
/// (`long_hold_rumble`) follow it.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct LongHold {
    pub progress: Option<f32>,
    pub action: Option<Action>,
    pub chord: Option<Chord>,
    pub pad: Option<Entity>,
    pub done: bool,
}

/// What `sample` tells play of what it reads besides `Actions`: the long
/// hold under way (`LongHold`).
type Context<'w> = (
    Option<ResMut<'w, LongHold>>,
    Option<Res<'w, crate::target_view::Targeted>>,
    Option<Res<'w, crate::dialogue_view::Watching>>,
);

#[allow(clippy::too_many_arguments)]
pub(crate) fn sample(
    mut desk: Desk,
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
    (asked, steam, (gun_mode, mut played_maps)): (Option<Res<Asked>>, Option<Res<SteamPads>>, Guns),
    (mut long_hold, targeted, watching): Context,
    (reading, mut echoes): (Option<Res<Reading>>, Local<Echoes<Press>>),
) {
    let mut held_long = LongHold::default();
    let asking = asked.as_deref().copied().unwrap_or_else(Asked::default);
    let asked = asking.request;
    let steam = steam.and_then(|steam| steam.answer());
    if headless.0 && !scripted_play.as_ref().is_some_and(|p| p.keys_scripted()) {
        let pad = scripted.and_then(|scripted| scripted.0);
        // A right stick a run's commands hold (`ui stick`) turns the view as
        // a pad's does, so its speed can be timed.
        let feel = feel.as_deref().copied().unwrap_or_else(PadFeel::default);
        let look = scripted_play
            .and_then(|picking| picking.stick_by_script())
            .map_or(Vec2::ZERO, |stick| rest(stick, feel.dead));
        *actions = Actions {
            device: pad.map_or(Device::Keys, |pad| Device::Pad(feel.kind.unwrap_or(pad))),
            detected: pad.unwrap_or(PadKind::Xbox),
            aim: look,
            turn: stick_turn(look, &feel, &mut boost, time.delta_secs()),
            ..Actions::default()
        };
        mod_actions.held.clear();
        mod_actions.pressed.clear();
        *presses = PadPresses::default();
        if let Some(long_hold) = long_hold.as_deref_mut() {
            *long_hold = LongHold::default();
        }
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
    // With a gun equipped, in play, the "Guns" overrides act
    // (`PadMap::gunned`, `KeyMap::gunned`); a key or a button held keeps
    // the mode it went down in.
    let gun_now = !menus && gun_mode.is_some_and(|gun| gun.0);
    let in_minigame = presented
        .as_deref()
        .is_some_and(|p| p.0.current().minigame.is_some());
    let classic_active = !in_minigame
        && mode_caps
            .as_deref()
            .is_some_and(|caps| caps.has(sim::hooks::ModeCaps::KOTOR_CONTROLS));
    // KOTOR's controls have buttons and actions of their own (`kotor_played`).
    let kotor = !menus && classic_active;
    let rig = (mode_caps.as_deref()).is_some_and(|caps| caps.has(sim::hooks::ModeCaps::KOTOR_RIG));
    let watching = watching.filter(|watching| watching.0.is_some());
    let (pad_map, gun_pad) = played_maps.of(pad_map, kotor.then_some(rig));
    // The target offers Security (a lock the body could pick): Use's
    // button held does it (`SECURITY_HOLD`).
    let lock_offered = !menus && targeted.is_some_and(|targeted| offers_security(&targeted));
    let maps = [(pad_map, false), (gun_pad.unwrap_or(pad_map), true)];
    // Whether Aim is held by a button that went down with a gun
    // (`AIM_ALSO`).
    let mut aim_gunned = false;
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
        detected: actions.detected,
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
    mod_actions.pick = None;
    // A minigame has buttons of its own (fire, jump, steering), and the
    // combat mode does nothing there: none of a mode's inputs is read, nor
    // takes a button from the minigame.
    let active = |mod_id: &str| {
        let of_mode = (mode_ids.as_deref()).is_some_and(|ids| ids.index_of(mod_id).is_some());
        !(in_minigame && of_mode)
            && crate::combat_modes::mod_input_active(
                mod_id,
                mode_ids.as_deref(),
                active_modes.as_deref(),
            )
    };
    if !menus && classic_active {
        // The mode's own key pauses in place of the game's.
        let pauses = mod_key_map.as_deref().is_some_and(|map| {
            (map.entries.iter()).any(|(entry, _)| {
                entry.input_id == crate::combat_modes::PAUSE_KEY && active(&entry.mod_id)
            })
        });
        let own = if pauses { bit(Action::Break) } else { 0 };
        let mask = classic_suppressed_mask() | own;
        next.held &= !mask;
        next.pressed &= !mask;
    }
    next.pressed = fresh_actions(&mut echoes, next.pressed, Source::Keys);
    let now = time.elapsed_secs_f64() * 1000.0;
    // The mode each button went down in, with a gun or not (`Pressed::gun_of`).
    for (entity, gp, _) in &gamepads {
        pressed.gun_press(entity, gp, gun_now);
    }
    // The buttons of the mods' controls that act now, in the mode played, each
    // with a gun or not as it went down.
    let own: Vec<(usize, &str, Chord)> = {
        let entries = (mod_key_map.as_deref()).map_or(&[][..], |map| map.entries.as_slice());
        let gunned = |button: GamepadButton| {
            (gamepads.iter())
                .find(|(_, gp, _)| gp.pressed(button) || gp.just_released(button))
                .map_or(gun_now, |(entity, ..)| {
                    pressed.gun_of(entity, button, gun_now)
                })
        };
        let acts = |idx: usize| (entries.get(idx)).is_some_and(|(entry, _)| active(&entry.mod_id));
        // None with no button down, nor let go this frame: they do nothing.
        let any = gamepads.iter().any(|(_, gp, _)| {
            gp.digital().get_pressed().next().is_some()
                || gp.digital().get_just_released().next().is_some()
        });
        (entries.iter().enumerate())
            .filter(|(idx, _)| any && acts(*idx))
            .flat_map(|(idx, (entry, _))| {
                let chords = match mod_pad_map.as_deref() {
                    Some(pad_map) => pad_map.acting(idx, gunned, acts),
                    None => (entry.default_gamepad.as_deref())
                        .and_then(crate::settings::mod_pad_chords)
                        .unwrap_or_else(Vec::new),
                };
                (chords.into_iter()).map(move |chord| (idx, &*entry.input_id, chord))
            })
            .collect()
    };
    // A button goes down on the layer of the map it acts by: with a gun,
    // a "Guns" chord of another modifier (LT + A) is that modifier's layer as
    // the map without guns has none of it. The mods' inputs read these layers
    // and times too, below.
    let layered = match &gun_pad {
        Some(gunned) if gun_now => gunned,
        _ => pad_map,
    };
    let own_chords: Vec<Chord> = (own.iter().filter(|_| !menus))
        .map(|(.., chord)| *chord)
        .collect();
    for (entity, pad, _) in &gamepads {
        pressed.press(entity, pad, (wheeling, now), layered, &own_chords);
    }
    let mut active_mod_pad_chords: Vec<Chord> = Vec::new();
    let mut raw_held = Vec::new();
    if let Some(mod_keys) = mod_key_map.as_deref()
        && !mod_keys.entries.is_empty()
    {
        let base_bindings = key_map.bindings();
        for (idx, on, went) in mod_keys.read_with_extra(desk.keys.as_deref(), mouse, &base_bindings)
        {
            if !active(&mod_keys.entries[idx].0.mod_id) {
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
        for (entity, gp, _) in &gamepads {
            pressed.picked.retain(|(owner, button)| {
                *owner != entity || gp.pressed(*button) || gp.just_released(*button)
            });
            // Pressed anew, it is another press.
            for button in gp.digital().get_just_pressed() {
                pressed.picked.remove(&(entity, *button));
            }
            // Down since before KOTOR's controls were on, where a button acts
            // as it is let go, it does nothing there.
            if classic_active && !pressed.classic {
                let down = (gp.digital().get_pressed())
                    .filter(|button| !gp.just_pressed(**button))
                    .map(|button| (entity, *button));
                pressed.picked.extend(down);
            }
        }
        pressed.classic = classic_active;
        // With a slot's button held, the D-pad's up and down (or what steps the
        // target menu) choose what the slot has, and do nothing else until let
        // go, whatever the modifier does meanwhile.
        if kotor {
            let steps = |id: &str, usual: GamepadButton| {
                (own.iter().find(|(_, own, _)| *own == id))
                    .map_or(usual, |(.., chord)| chord.button)
            };
            let steps = [
                (steps("target_up", GamepadButton::DPadUp), -1),
                (steps("target_down", GamepadButton::DPadDown), 1),
            ];
            for (entity, gp, _) in &gamepads {
                let slot = own.iter().find(|(_, id, chord)| {
                    picks_with(id)
                        && !chord.held
                        && gp.pressed(chord.button)
                        && !gp.just_pressed(chord.button)
                        && pressed.layers.get(&(entity, chord.button))
                            == Some(&Some(chord.modifier))
                });
                let Some((idx, _, chord)) = slot else {
                    continue;
                };
                for (button, step) in steps {
                    if gp.just_pressed(button) && button != chord.button {
                        pressed.picked.insert((entity, chord.button));
                        pressed.picked.insert((entity, button));
                        if open.is_none() && echoes.fresh(Press::Pick(step), Source::Pad(entity)) {
                            mod_actions.pick = Some((*idx, step));
                        }
                    }
                }
            }
        }
        // Route gamepad bindings (`modpad.<mod>.<input>` or `default_gamepad`)
        // for every active mod input (Action, Cast, Held, and View) through
        // `ModActions` so gameplay & pause-safe mod actions work on controller.
        for &(idx, _, chord) in &own {
            let entry = &mod_keys.entries[idx].0;
            // What waits for an answer has its button before a mode's own too.
            if pad_map.waits_on(asking, chord) {
                continue;
            }
            if !active_mod_pad_chords.contains(&chord) {
                active_mod_pad_chords.push(chord);
            }
            let pad_modifier = pad_map.modifier();
            // A click beside a hold, and a hold, wait as the game's own do: the
            // click acts as its button is let go before the hold's time. The game's
            // holds are beside it in
            // KOTOR's controls alone: elsewhere a mod's click has its button
            // whole, and they do nothing.
            let beside = !chord.held
                && (pad_map.played().filter(|_| kotor).map(|(_, own)| own))
                    .chain(own.iter().map(|(.., own)| own))
                    .any(|own| own.held && own.clicked() == chord.clicked());
            let waits = beside || chord.held;
            // Beside long holds alone it acts let go at any time before
            // theirs, as the game's own does (`PadMap::long_beside`).
            let long_beside = (pad_map.long_beside(chord)).filter(|_| {
                !(own.iter()).any(|(.., own)| own.held && own.clicked() == chord.clicked())
            });
            let slot = kotor && !chord.held && picks_with(&entry.input_id);
            let layer = |entity: Entity| pressed.went_with(entity, chord.button, chord.modifier);
            let waited = |entity: Entity, gp: &Gamepad| {
                layer(entity)
                    && pressed.down(entity, chord.button).is_some_and(|down| {
                        if chord.held {
                            gp.pressed(chord.button) && down.crossed
                        } else {
                            // Let go on the very frame the hold's time is
                            // reached, the hold never acted: a click.
                            gp.just_released(chord.button)
                                && (!down.long
                                    || down.crossed
                                    || long_beside.is_some_and(|ms| !down.longer(ms).0))
                        }
                    })
            };
            // A slot's button acts as it is let go, unless it chose what the
            // slot has meanwhile (`Pressed::pick`).
            let let_go = |entity: Entity, gp: &Gamepad| {
                gp.just_released(chord.button)
                    && layer(entity)
                    && !pressed.picked.contains(&(entity, chord.button))
                    && (!beside || waited(entity, gp))
            };
            // Any other acts as it goes down, but for a press that steps the
            // open power wheel or uses a slot of the second set: it does that
            // alone.
            let plain = |entity: Entity, gp: &Gamepad, down: bool| {
                if chord.modifier == Some(SECOND_SET) {
                    down && layer(entity)
                } else {
                    down && !pressed.apart(entity, chord.button)
                        && crate::settings::ModPadMap::chord_held_with_modifier(
                            chord,
                            gp,
                            pad_modifier,
                        )
                }
            };
            let mut on = gamepads.iter().any(|(entity, gp, _)| {
                if pressed.picked.contains(&(entity, chord.button)) {
                    false
                } else if slot {
                    let_go(entity, gp)
                } else if chord.held {
                    // On from the hold's time until its button is let go.
                    gp.pressed(chord.button)
                        && layer(entity)
                        && (pressed.down(entity, chord.button)).is_some_and(|down| down.long)
                } else if waits {
                    waited(entity, gp)
                } else {
                    plain(entity, gp, gp.pressed(chord.button))
                }
            });
            // The pad that pressed the chord this frame, if one did.
            let went = gamepads
                .iter()
                .find(|(entity, gp, _)| {
                    if pressed.picked.contains(&(*entity, chord.button)) {
                        return false;
                    }
                    if slot {
                        return let_go(*entity, gp);
                    }
                    if waits {
                        return waited(*entity, gp);
                    }
                    plain(*entity, gp, gp.just_pressed(chord.button))
                })
                .map(|(entity, ..)| entity);
            if on && !raw_held.contains(&idx) {
                raw_held.push(idx);
            }
            if open.is_none() && !kept_mods.contains(&idx) {
                // One that acts as its button is let go, or held, was pressed
                // when the button went down: another device's press then is the
                // same one.
                let fresh = went.is_some_and(|pad| {
                    let ago = pressed.ago(pad, chord.button);
                    echoes.fresh_after(Press::Mod(idx), Source::Pad(pad), ago)
                });
                on &= fresh || !(slot || beside);
                if on {
                    if let session::mod_hooks::ResolvedModInputKind::Held { bit } = entry.kind {
                        next.mod_extra |= 1u64 << bit;
                    }
                    if !mod_actions.held.contains(&idx) {
                        mod_actions.held.push(idx);
                    }
                }
                if fresh && !mod_actions.pressed.contains(&idx) {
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
    let pointed = pointer_used(
        !crate::sim_host::grabbed(desk.cursors.iter()),
        matches!(next.device, Device::Pad(_)),
        desk.motion
            .as_deref()
            .map_or(Vec2::ZERO, |motion| motion.delta),
        desk.scroll
            .as_deref()
            .map_or(Vec2::ZERO, |scroll| scroll.delta),
        &mut desk.travelled,
    );
    let desk_took = typed || clicked || pointed;
    if desk_took || !reading.pads {
        next.device = Device::Keys;
    }
    // Controller only: the prompts are a pad's from the start.
    if !reading.keys
        && next.device == Device::Keys
        && let Some((_, pad, _)) = gamepads.iter().next()
    {
        next.device = Device::Pad(PadKind::of(pad.vendor_id(), pad.product_id(), steam));
    }

    presses.pressed.clear();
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
        // A stick takes the device only pushed anew since the keys or the
        // mouse took it (`Desk::stuck`); a button at once.
        let stick_pushed =
            rest(left, pushed_past) != Vec2::ZERO || rest(right, pushed_past) != Vec2::ZERO;
        if !stick_pushed {
            desk.stuck.retain(|stuck| *stuck != entity);
        } else if desk_took && !desk.stuck.contains(&entity) {
            desk.stuck.push(entity);
        }
        let used = pad
            .digital()
            .get_just_pressed()
            .any(|button| is_known(*button))
            || (stick_pushed && !desk.stuck.contains(&entity));
        if used {
            next.detected = PadKind::of(pad.vendor_id(), pad.product_id(), steam);
            next.device = Device::Pad(next.detected);
            // The mouse's stray counts start again: a knock now and then
            // over a long while on the pad never sums to a hand on it.
            *desk.travelled = 0.0;
        }
        let modifier = pad_map.modifier();
        let shifted = modifier.is_some_and(|modifier| pad.pressed(modifier));
        let first_layer = !shifted;
        presses.modifier_held |= shifted;
        if !shifted {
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
        if choosing.is_some() {
            for (action, step) in PICKING {
                let stepped = (pad_map.chords(action).iter()).any(|chord| {
                    pad.just_pressed(chord.button)
                        && chord.modifier.is_none_or(|modifier| pad.pressed(modifier))
                });
                if stepped && echoes.fresh(Press::Pick(step), source) {
                    next.pick_step += step;
                    *stepping = true;
                }
            }
        }
        // The chord modifier held lights the main set only where its
        // buttons fire slots 1 to 4: not in the open wheel (every press
        // there is on the first layer), nor in a menu, nor while Second
        // set's chord is down, whose slots the face buttons fire then.
        let set_down = (layered.chords(Action::SecondSet).iter())
            .any(|set| pressed.second_set_down(entity, pad, *set));
        next.modifier_held |= !first_layer && !wheeling && !menus && !set_down;
        pressed.lock_press(entity, pad, lock_offered);
        // Only while the wheel is open: a press made in it that is held, or
        // let go, after it closes does nothing.
        if wheeling {
            let (wheel_steps, swaps) = pressed.wheel_steps(entity, pad, layered);
            if wheel_steps != 0 && echoes.fresh(Press::WheelStep, source) {
                next.wheel_step += wheel_steps;
            }
            next.pressed |= fresh_actions(&mut echoes, swaps, source);
        }
        // The actions this pad pressed this frame, kept apart from the
        // other devices' until their echoes are dropped.
        let mut pad_pressed: Bits = 0;
        let layer = |button| pressed.layer(entity, pad, button, wheeling, pad_map);
        let mod_claims = |chord: Chord| {
            active_mod_pad_chords.iter().any(|claimed| {
                claimed.clicked() == chord.clicked()
                    && (claimed.held == chord.held || !kotor && !claimed.held)
            })
        };
        // Whether a mod's input has `button` with `modifier` held.
        let mod_on = |modifier: GamepadButton, button: GamepadButton| {
            !menus
                && (active_mod_pad_chords.iter())
                    .any(|claimed| claimed.modifier == Some(modifier) && claimed.button == button)
        };
        for (map, gunned) in maps.iter().take(if gun_pad.is_some() { 2 } else { 1 }) {
            for (action, chord) in map.played() {
                // Only a button down, or let go this frame, does anything.
                if !pad.pressed(chord.button) && !pad.just_released(chord.button) {
                    continue;
                }
                // A button acts by the map of the mode it went down in, with a
                // gun or not (`Pressed::gun`), whatever the mode is now.
                if gun_pad.is_some() && pressed.gun_of(entity, chord.button, gun_now) != *gunned {
                    continue;
                }
                // It chose what a mode's slot has (`Pressed::picked`).
                if !menus && pressed.picked.contains(&(entity, chord.button)) {
                    continue;
                }
                // While a switchable combat mode (e.g. Classic KOTOR RTwP) is on
                // during play, suppress conflicting JA gamepad combat bindings and
                // any stock chord claimed by an active mod's gamepad binding. A
                // mod that claims a click claims both the buttons' click and
                // their hold (RB's Lock-On and power wheel); one that claims
                // their hold leaves the click.
                // A chord an active mod's input has (Classic's targets on LT and
                // RT, its cancel on B) is that input's alone, clicked and held;
                // in KOTOR's controls clicked alone, where the input waits for a
                // hold beside it.
                // Following while watching keeps its buttons: the mode has nothing
                // to act on then.
                let watches =
                    watching.is_some() && SPECTATING_ONLY.iter().any(|(only, _)| only == action);
                if !menus && !watches && mod_claims(*chord) {
                    continue;
                }
                // A join request's answers (`ANSWERS`) act only while one
                // asks, and then win on their buttons, wherever they are: another
                // action whose chord has an answer's modifier and button (tapped
                // or held) does nothing meanwhile. So does Ready on its own chord
                // while a ready check waits. Otherwise those act as ever, and
                // Ready gives way to one it shares its chord with.
                let gives_way = if ANSWERS.contains(action) {
                    !asked
                } else if *action == Action::Ready {
                    let request = Asked {
                        ready: false,
                        ..asking
                    };
                    map.waits_on(request, *chord) || (!asking.ready && map.shared(*action, *chord))
                } else {
                    map.waits_on(asking, *chord)
                };
                if gives_way {
                    continue;
                }
                let on = layer(chord.button);
                // The attack's first-layer chord also attacks while the block/modifier
                // button is held, unless another chord uses its button there, a
                // mod's too.
                let under_block = *action == UNDER_BLOCK
                    && chord.modifier.is_none()
                    && matches!(
                        on,
                        Some(Some(modifier)) if !map.on_modifier(asking, modifier, chord.button)
                            && !mod_on(modifier, chord.button)
                    );
                // The chords of `THROUGH_BLOCK` (the power wheel's hold, Lock-On,
                // the interaction swaps and the rest) also act with the modifier
                // held, unless a chord there takes their button (`PadMap::through`),
                // a mod's too: a mod that claims the modifier with that button
                // claims both its click and its hold, as it does a stock chord.
                // A join request asking wins on its answers' buttons (`Asked`).
                let through = matches!(
                    on,
                    Some(Some(modifier)) if map.through(*action, *chord) == Some(modifier)
                        && !(asked && map.answers_on(modifier, chord.button))
                        && !mod_on(modifier, chord.button)
                );
                let live = on == Some(chord.modifier)
                    || under_block
                    || through
                    || choosing == Some(*action);
                if !taken.keeps_pad(*action) || !live {
                    continue;
                }
                if *stepping && steps(pad_map, chord.button) {
                    continue;
                }
                // A slot of the second set used: Second set's chord let go makes
                // no click of its button, with the modifier or through the
                // block (Kick, on RB alone, comes through it).
                if !chord.held
                    && pressed.second_set_used(entity)
                    && (map.chords(Action::SecondSet).iter()).any(|set| set.button == chord.button)
                {
                    continue;
                }
                if map.under_block_too(*action, *chord) {
                    next.feat_under_block |= pad.pressed(chord.button);
                    continue;
                }
                if map.kata_too(*action, *chord) {
                    next.feat_under_block |= pad.pressed(chord.button);
                }
                // The tap on the orbit's chord fires as it is let go (below).
                let on_release = *action == TAP_ON_ORBIT && tap == Some(*chord);
                // With "Toggle crouch" on, the pad's Crouch chord toggles.
                let action = if *action == Action::Crouch && feel.crouch_toggle {
                    Action::CrouchToggle
                } else {
                    *action
                };
                // A held chord acts once its button has been down for the hold
                // time. A clicked chord that shares its buttons with a held
                // one acts for the frame its button is let go before then. A
                // click through the modifier shares its buttons with the held
                // chords of the modifier and its button too.
                // Use's button on a lock: its click waits for the let-go,
                // as its hold does Security (`SECURITY_HOLD`).
                let lock_beside = action == SECURITY_HOLD.0
                    && map.security_hold() == Some(*chord)
                    && pressed.lock_of(entity, chord.button, lock_offered);
                let beside = map.held_beside(*chord)
                    || lock_beside
                    // A mod's hold on it, the mode's own or another's.
                    || (!menus
                        && !chord.held
                        && (active_mod_pad_chords.iter())
                            .any(|own| own.held && own.clicked() == *chord))
                    || (through
                        && on.flatten().is_some_and(|modifier| {
                            map.held_beside(Chord {
                                modifier: Some(modifier),
                                ..*chord
                            })
                        }));
                let down = pressed.down(entity, chord.button);
                let long = down.is_some_and(|down| down.long);
                // One that acts later than its button goes down is an echo of
                // another device's press made as the button went down.
                let mut fresh = || {
                    let what = Press::Action(bit(action).trailing_zeros());
                    echoes.fresh_after(what, source, pressed.ago(entity, chord.button))
                };
                let (on, went) = if chord.held
                    && let Some(ms) = long_hold_ms(action)
                {
                    // A long hold acts at its own time (`LONG_HOLD`); from the
                    // Hold Time until then its ring fills (`LongHold`).
                    let pressing = pad.pressed(chord.button);
                    let (longer, crossed) = down.map_or((false, false), |down| down.longer(ms));
                    let on = pressing && longer;
                    let went = on && crossed;
                    if let Some(down) = down.filter(|_| pressing && long && (!longer || went)) {
                        let span = f64::from(ms - map.hold_ms()).max(1.0);
                        let gone = (now - down.at - f64::from(map.hold_ms())) / span;
                        held_long = LongHold {
                            progress: Some(gone.clamp(0.0, 1.0) as f32),
                            action: Some(action),
                            chord: Some(*chord),
                            pad: Some(entity),
                            done: went,
                        };
                    }
                    (on, went)
                } else if chord.held {
                    let on = pad.pressed(chord.button) && long;
                    (
                        on,
                        on && !on_release && down.is_some_and(|down| down.crossed) && fresh(),
                    )
                } else if beside {
                    // Let go on the very frame the hold time is reached, the
                    // hold never acted (it wants the button down): a click, as
                    // the menus take it, not nothing.
                    let long_beside = map.long_beside(*chord);
                    let click = pad.just_released(chord.button)
                        && down.is_some_and(|down| {
                            !down.long
                                || down.crossed
                                || long_beside.is_some_and(|ms| !down.longer(ms).0)
                        })
                        && fresh();
                    next.tapped |= Bits::from(click) * bit(action);
                    (click, click)
                } else {
                    (
                        pad.pressed(chord.button),
                        pad.just_pressed(chord.button) && !on_release,
                    )
                };
                next.held |= Bits::from(on) * bit(action);
                pad_pressed |= Bits::from(went) * bit(action);
                aim_gunned |= *gunned && on && action == Action::Aim;
                // A held chord's Holster is the hold already (`holster_view`).
                next.holster_hold |= went && chord.held && action == Action::Holster;
                next.load_tapped |= went && !chord.held && action == Action::QuickLoad;
            }
            // Use's button held on a lock does Security (`SECURITY_HOLD`),
            // by the map of the mode it went down in. A mod's input on that
            // hold, or on the button itself, has it alone, and so does a button
            // that chose what a mode's slot has.
            if !menus
                && let Some(chord) = map.security_hold()
                && (gun_pad.is_none() || pressed.gun_of(entity, chord.button, gun_now) == *gunned)
                && pressed.lock_of(entity, chord.button, lock_offered)
                && !mod_claims(chord)
                && !mod_claims(Chord {
                    held: true,
                    ..chord
                })
                && !pressed.picked.contains(&(entity, chord.button))
                && layer(chord.button) == Some(chord.modifier)
                && pad.pressed(chord.button)
                && let Some(down) = pressed.down(entity, chord.button).filter(|down| down.long)
            {
                next.held |= bit(SECURITY_HOLD.1);
                let went = down.crossed
                    && echoes.fresh_after(
                        Press::Action(bit(SECURITY_HOLD.1).trailing_zeros()),
                        source,
                        pressed.ago(entity, chord.button),
                    );
                pad_pressed |= Bits::from(went) * bit(SECURITY_HOLD.1);
            }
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
                // A hold that turns the camera: a tap there is another's.
                && (!orbit.held || pressed.down(entity, orbit.button).is_some_and(|down| down.long))
                && !*turned
                && echoes.fresh_after(
                    Press::Action(bit(TAP_ON_ORBIT).trailing_zeros()),
                    source,
                    pressed.ago(entity, orbit.button),
                )
            {
                next.pressed |= fresh_actions(&mut echoes, bit(TAP_ON_ORBIT), source);
            }
        }
        let stick = rest(left, feel.dead);
        if !pad_map.still && stick.length() > next.stick.length() {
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
        && gamepads.iter().any(|(_, pad, _)| {
            PICKING.iter().any(|(action, _)| {
                (pad_map.chords(*action).iter()).any(|chord| pad.pressed(chord.button))
            })
        });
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
    // With a gun, Aim also holds the alternate attack (`AIM_ALSO`), from
    // any binding: so a gun put away comes out as Aim raises it, as LT's
    // two actions do with any weapon. A button that went down with a gun
    // keeps it while held, as its "Guns" binding does.
    if !menus && (gun_now || aim_gunned) {
        let (also, by) = AIM_ALSO;
        next.held |= Bits::from(next.held(by)) * bit(also);
        next.pressed |= Bits::from(next.pressed(by)) * bit(also);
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
    // KOTOR's controls have no crouch.
    if menus || kotor || next.pressed(Action::Jump) || next.pressed(Action::Crouch) {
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
    // The controller type setting names a pad's buttons as its kind's, at
    // once when it changes.
    if let Device::Pad(_) = next.device {
        next.device = Device::Pad(feel.kind.unwrap_or(next.detected));
    }
    // Following acts only while the seat watches, and the interaction swaps
    // only while it plays a body (`SPECTATING_ONLY`): they share buttons.
    let spectating = watching.is_some();
    let gated = if spectating {
        bits(&SPECTATING_ONLY.map(|(_, apart)| apart))
    } else {
        bits(&SPECTATING_ONLY.map(|(only, _)| only))
    };
    next.held &= !gated;
    next.pressed &= !gated;
    if let Some(long_hold) = long_hold.as_deref_mut() {
        *long_hold = if menus {
            LongHold::default()
        } else {
            held_long
        };
    }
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
    feel: Option<Res<PadFeel>>,
    ui: Option<ResMut<crate::ui_view::Ui>>,
    mut named: Local<Option<(PadKind, bool, PadKind)>>,
) {
    let chosen = feel.and_then(|feel| feel.kind);
    let kind = match actions.device {
        Device::Pad(kind) => kind,
        Device::Keys => chosen.unwrap_or(actions.detected),
    };
    let now = (
        kind,
        matches!(actions.device, Device::Pad(_)),
        actions.detected,
    );
    let Some(mut ui) = ui.filter(|_| *named != Some(now)) else {
        return;
    };
    *named = Some(now);
    ui.vm.pad_kind = kind.key().to_string();
    ui.vm.pad_detected = actions.detected.key().to_string();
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

/// A shake of a press of the player's own (Use's and Security's tick,
/// `USED`): felt only on the pad that pressed (`LastPad`, `felt_by`), as
/// the power wheel's tick is, not on every pad as a hit's is.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub(crate) struct OwnRumble(pub Rumble);

/// The pad a button went down on last (`note_last_pad`), none until one
/// does: the one a tick of the player's own press goes to (`felt_by`).
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct LastPad(pub Option<Entity>);

/// Notes the pad a button went down on this frame, the first such where
/// two do; with none, the last stays.
fn note_last_pad(gamepads: Query<(Entity, &Gamepad)>, mut last: ResMut<LastPad>) {
    if let Some((gamepad, _)) =
        (gamepads.iter()).find(|(_, pad)| pad.get_just_pressed().next().is_some())
    {
        last.0 = Some(gamepad);
    }
}

/// The pads a tick of the player's own press goes to: the one pressed
/// last (`LastPad`) where it is still among `pads`, else every one of
/// them, as where it is not known.
pub(crate) fn felt_by(last: Option<Entity>, pads: &[Entity]) -> Vec<Entity> {
    match last.filter(|last| pads.contains(last)) {
        Some(last) => vec![last],
        None => pads.to_vec(),
    }
}

/// A Force power the player casts hums through the pad once: mostly the weak
/// motor, softer and longer than a blow, a surge rather than a knock.
const CAST: Rumble = Rumble {
    strong: 0.1,
    weak: 0.4,
    seconds: 0.15,
};

/// The power wheel opening: a light tick, the weak motor alone, gentler
/// than a cast (`CAST`) and a save's pulse (`SAVE_PULSE`). Closing it has
/// none (`wheel_tick`); a step has its own, lighter (`WHEEL_STEPPED`).
const WHEEL_OPENED: Rumble = Rumble {
    strong: 0.0,
    weak: 0.15,
    seconds: 0.04,
};

/// A step of the open power wheel (the D-pad, LB, LT) that lands its
/// highlight on another power: a tick half as strong and half as long as
/// its opening's, on the pad that stepped alone (`felt_by`), at most one
/// each `WHEEL_STEP_EVERY` seconds; a step that changes nothing (one
/// power) has none (`step_tick`).
pub(crate) const WHEEL_STEPPED: Rumble = Rumble {
    strong: 0.0,
    weak: 0.075,
    seconds: 0.02,
};
/// The least time between two of those ticks (seconds).
pub(crate) const WHEEL_STEP_EVERY: f64 = 0.06;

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
/// from a report which device a player's buttons came from, and what
/// Steam Input says the controllers are (`SteamPads`: Steam's list, or why
/// it gave no answer). `kind` is the kind Automatic takes for it, `by_ids`
/// the kind its ids alone say.
fn connected(
    pads: Query<(Entity, &Gamepad, Option<&Name>), Added<Gamepad>>,
    steam: Option<Res<SteamPads>>,
) {
    let none = SteamPads::default();
    let steam = steam.as_deref().unwrap_or(&none);
    for (entity, pad, name) in &pads {
        let kind = PadKind::of(pad.vendor_id(), pad.product_id(), steam.answer());
        let by_ids = PadKind::of(pad.vendor_id(), pad.product_id(), None);
        info!(
            target: "pad",
            ?entity,
            name = name.map_or("?", |name| name.as_str()),
            vendor = ?pad.vendor_id().map(|id| format!("{id:04x}")),
            product = ?pad.product_id().map(|id| format!("{id:04x}")),
            ?kind,
            ?by_ids,
            steam = %steam.describe(),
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

impl Rumble {
    /// The request that shakes `gamepad` so.
    fn on(self, gamepad: Entity) -> GamepadRumbleRequest {
        GamepadRumbleRequest::Add {
            gamepad,
            duration: std::time::Duration::from_secs_f32(self.seconds),
            intensity: GamepadRumbleIntensity {
                strong_motor: self.strong.clamp(0.0, 1.0),
                weak_motor: self.weak.clamp(0.0, 1.0),
            },
        }
    }
}

fn rumble(
    (mut asked, mut own): (MessageReader<Rumble>, MessageReader<OwnRumble>),
    feel: Option<Res<PadFeel>>,
    (actions, last): (Res<Actions>, Option<Res<LastPad>>),
    gamepads: Query<Entity, With<Gamepad>>,
    mut requests: MessageWriter<GamepadRumbleRequest>,
) {
    let on = feel.is_none_or(|feel| feel.rumble) && matches!(actions.device, Device::Pad(_));
    let every: Vec<Entity> = gamepads.iter().collect();
    let pressing = felt_by(last.and_then(|last| last.0), &every);
    let shakes = (asked.read().map(|shake| (*shake, &every)))
        .chain(own.read().map(|own| (own.0, &pressing)))
        .filter(|_| on)
        .collect::<Vec<_>>();
    for (shake, pads) in shakes {
        for &gamepad in pads {
            requests.write(shake.on(gamepad));
        }
    }
}

/// The rumble of a hold of Y in the controller menu at `progress` (0 to 1,
/// `ui::screens::pad_menu::Hold`), as its strong and weak motors: rising
/// smoothly (eased in) from a light 0.08 and 0.1 to 0.3 and 0.25 at the
/// hold's end, just under its end pulse (`HOLD_DONE`).
pub fn hold_rumble(progress: f32) -> (f32, f32) {
    let eased = {
        let p = progress.clamp(0.0, 1.0);
        p * p * (3.0 - 2.0 * p)
    };
    (0.08 + 0.22 * eased, 0.1 + 0.15 * eased)
}

/// The pulse at a hold's end, as the warning opens or Quick load acts:
/// the save's soft pulse (`SAVE_PULSE`), so that no menu pulse is
/// stronger than another.
const HOLD_DONE: Rumble = SAVE_PULSE;

/// How long each frame's rumble of a hold lasts: a frame or so past the
/// next, so that it never gaps, and stops soon after the menu stops
/// asking (a tab switched, the menu closed, the pad gone).
const HOLD_STEP: f32 = 0.08;

/// The pad holding Y in the controller menu rumbles while the hold goes
/// (`Stack::held`), more and more strongly (`hold_rumble`), and once
/// softly, as a save does, when the hold ends and its warning opens.
/// Letting go stops it at once. Only the pads with Y down rumble, and
/// none with Vibration off.
/// The menu runs while play is paused, so this does too.
fn hold_rumble_menu(
    ui: Option<Res<crate::ui_view::Ui>>,
    feel: Option<Res<PadFeel>>,
    gamepads: Query<(Entity, &Gamepad)>,
    mut requests: MessageWriter<GamepadRumbleRequest>,
    mut was: Local<Option<f32>>,
    mut was_button: Local<Option<GamepadButton>>,
) {
    let on = feel.is_none_or(|feel| feel.rumble);
    let held = ui.as_ref().and_then(|ui| ui.stack.held());
    // The button held: Y, or a question's A (`Screen::held_button`).
    let button = (ui.as_ref())
        .and_then(|ui| ui.stack.held_button())
        .and_then(Chord::named)
        .map(|chord| chord.button)
        .unwrap_or(GamepadButton::North);
    let warned = ui.as_ref().is_some_and(|ui| {
        ui.stack.top().map(|screen| screen.0) == Some(ui::screens::pad_presets::CONFIRM)
    });
    match held {
        Some(progress) if on => {
            let (strong, weak) = hold_rumble(progress);
            for (gamepad, pad) in &gamepads {
                if pad.pressed(button) {
                    let shake = Rumble {
                        strong,
                        weak,
                        seconds: HOLD_STEP,
                    };
                    requests.write(shake.on(gamepad));
                }
            }
        }
        _ if was.is_some() => {
            // The hold over: stopped at once, then, where it ran its
            // course into the warning, one pulse.
            // A question's hold of A ends in what it does, its box closing.
            let last = was_button.unwrap_or(GamepadButton::North);
            let ran = warned || last != GamepadButton::North;
            for (gamepad, pad) in &gamepads {
                requests.write(GamepadRumbleRequest::Stop { gamepad });
                if on && hold_pulses(*was, ran) && pad.pressed(last) {
                    requests.write(HOLD_DONE.on(gamepad));
                }
            }
        }
        _ => {}
    }
    if held.is_some() {
        *was_button = Some(button);
    }
    *was = held;
}

/// What a long hold's rumble does on a frame (`long_hold_shake`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LongShake {
    /// Nothing: no hold goes, or Vibration is off.
    Quiet,
    /// The pad holding rumbles this much for the frame, rising as the hold
    /// goes (`hold_rumble`), as a hold of Y in the controller menu does.
    Rise(Rumble),
    /// The hold was let go before its end: the rumble stops at once.
    Stop,
    /// The hold reached its end and its action acted: the rumble stops,
    /// then one pulse (`HOLD_DONE`).
    Pulse,
}

/// A long hold's rumble (`LongHold`) this frame, with Vibration `on`,
/// where `was` is the hold's progress the frame before (None: none
/// went).
pub(crate) fn long_hold_shake(now: &LongHold, was: Option<f32>, on: bool) -> LongShake {
    if !on {
        return LongShake::Quiet;
    }
    match now.progress {
        Some(_) if now.done => LongShake::Pulse,
        Some(progress) => {
            let (strong, weak) = hold_rumble(progress);
            LongShake::Rise(Rumble {
                strong,
                weak,
                seconds: HOLD_STEP,
            })
        }
        None if was.is_some() => LongShake::Stop,
        None => LongShake::Quiet,
    }
}

/// Whether the power wheel ticks the pad this frame (`WHEEL_OPENED`): on
/// the frame it opens, shut the frame before (`was`), any way it opens,
/// while a pad plays with Vibration on (`on`); never as it steps or
/// closes.
pub(crate) fn wheel_tick(was: bool, open: bool, on: bool) -> bool {
    on && open && !was
}

/// Whether a step of the open power wheel ticks the pad (`WHEEL_STEPPED`)
/// at `now` (seconds): its highlight landed on a power it was not on since
/// the frame before (`landed`, the wheel's count then and now,
/// `Wheel::landed`), and the last tick was at `last` or none came yet, at
/// least `WHEEL_STEP_EVERY` before. None with `on` false (Vibration off,
/// the keys playing).
pub(crate) fn step_tick((was, landed): (u32, u32), now: f64, last: Option<f64>, on: bool) -> bool {
    on && landed != was && last.is_none_or(|last| now - last >= WHEEL_STEP_EVERY)
}

/// The power wheel's tick as it opens (`wheel_tick`), and the lighter one
/// of a step that lands its highlight on another power (`step_tick`), on
/// the pad that opened or stepped it: the one a button went down on last
/// (`LastPad`, `felt_by`), else every pad. None with Vibration off or
/// while the keys play.
#[allow(clippy::too_many_arguments)]
fn wheel_opened_rumble(
    wheel: Option<Res<crate::hud_api::ActionWheelState>>,
    feel: Option<Res<PadFeel>>,
    (actions, last): (Res<Actions>, Option<Res<LastPad>>),
    gamepads: Query<Entity, With<Gamepad>>,
    mut requests: MessageWriter<GamepadRumbleRequest>,
    mut was: Local<bool>,
    time: Option<Res<Time<Real>>>,
    mut stepped: Local<(u32, Option<f64>)>,
) {
    let open = wheel.as_ref().is_some_and(|wheel| wheel.open);
    let landed = wheel.as_ref().map_or(stepped.0, |wheel| wheel.landed);
    let on = feel.is_none_or(|feel| feel.rumble) && matches!(actions.device, Device::Pad(_));
    let now = time.map_or(0.0, |time| time.elapsed_secs_f64());
    let shake = if wheel_tick(*was, open, on) {
        Some(WHEEL_OPENED)
    } else if open && step_tick((stepped.0, landed), now, stepped.1, on) {
        stepped.1 = Some(now);
        Some(WHEEL_STEPPED)
    } else {
        None
    };
    *was = open;
    stepped.0 = landed;
    let Some(shake) = shake else {
        return;
    };
    let every: Vec<Entity> = gamepads.iter().collect();
    let pads = felt_by(last.and_then(|last| last.0), &every);
    for gamepad in pads {
        requests.write(shake.on(gamepad));
    }
}

/// The pad holding a long hold in play (`LongHold`, Quick load's) rumbles
/// while it goes, more and more strongly, and once, as a save does, as
/// its action acts; letting go sooner stops it at once. None with
/// Vibration off.
fn long_hold_rumble(
    long: Option<Res<LongHold>>,
    feel: Option<Res<PadFeel>>,
    mut requests: MessageWriter<GamepadRumbleRequest>,
    mut was: Local<(Option<f32>, Option<Entity>)>,
) {
    let now = long.as_deref().copied().unwrap_or_else(LongHold::default);
    let on = feel.is_none_or(|feel| feel.rumble);
    let pad = now.pad.or(was.1);
    match (long_hold_shake(&now, was.0, on), pad) {
        (LongShake::Rise(shake), Some(gamepad)) => {
            requests.write(shake.on(gamepad));
        }
        (LongShake::Stop, Some(gamepad)) => {
            requests.write(GamepadRumbleRequest::Stop { gamepad });
        }
        (LongShake::Pulse, Some(gamepad)) => {
            requests.write(GamepadRumbleRequest::Stop { gamepad });
            requests.write(HOLD_DONE.on(gamepad));
        }
        _ => {}
    }
    *was = (now.progress.filter(|_| !now.done), now.pad);
}

/// The ring of a long hold under way in play (`LongHold`) on the HUD
/// (`ui::vm::LongHoldView`): the chord's buttons, the action's name and
/// how far it has gone.
fn long_hold_view(long: Option<Res<LongHold>>, ui: Option<ResMut<crate::ui_view::Ui>>) {
    let Some(mut ui) = ui else {
        return;
    };
    let shown = long.as_deref().and_then(|long| {
        let progress = long.progress.filter(|_| !long.done)?;
        let chord = long.chord?;
        let action = long.action?;
        let words = crate::settings::ACTIONS
            .iter()
            .find(|(each, ..)| *each == action)
            .map_or("", |(_, _, label, ..)| label);
        Some(ui::vm::LongHoldView {
            buttons: chord
                .modifier
                .into_iter()
                .chain([chord.button])
                .map(button_name)
                .collect(),
            words: ui::strings::bytes(words),
            progress,
            low: action == Action::SwitchCombatMode,
        })
    });
    if ui.vm.long_hold != shown {
        ui.vm.long_hold = shown;
    }
}

/// The soft pulse of a save on the controller menu (`ViewModel::pad_saved`).
const SAVE_PULSE: Rumble = Rumble {
    strong: 0.35,
    weak: 0.3,
    seconds: 0.12,
};

/// How long after its A was pressed a pad is the one that saved.
const SAVE_PRESS_SECONDS: f32 = 0.5;

/// A save on the controller menu pulses once, softly, the pad whose A
/// pressed it (`save_pulses`), and none with Vibration off: a save by the
/// mouse or the keys none.
fn save_rumble_menu(
    ui: Option<Res<crate::ui_view::Ui>>,
    feel: Option<Res<PadFeel>>,
    time: Res<Time>,
    gamepads: Query<(Entity, &Gamepad)>,
    mut requests: MessageWriter<GamepadRumbleRequest>,
    mut seen: Local<Option<u32>>,
    mut since: Local<std::collections::HashMap<Entity, f32>>,
) {
    for (gamepad, pad) in &gamepads {
        if pad.just_pressed(GamepadButton::South) {
            since.insert(gamepad, 0.0);
        } else if let Some(seconds) = since.get_mut(&gamepad) {
            *seconds += time.delta_secs();
        }
    }
    let count = ui
        .as_ref()
        .and_then(|ui| ui.vm.pad_saved.as_ref())
        .map(|(count, _, _)| *count);
    let saved = count.is_some() && count != *seen;
    *seen = count;
    if !saved {
        return;
    }
    let on = feel.is_none_or(|feel| feel.rumble);
    for (gamepad, _) in &gamepads {
        if save_pulses(since.get(&gamepad).copied(), on) {
            requests.write(SAVE_PULSE.on(gamepad));
            since.remove(&gamepad);
        }
    }
}

/// Whether a save pulses a pad whose A was pressed `since` seconds ago
/// (None: not lately), with Vibration `on`.
pub fn save_pulses(since: Option<f32>, on: bool) -> bool {
    on && since.is_some_and(|seconds| seconds <= SAVE_PRESS_SECONDS)
}

/// Whether a hold of Y just over (its last progress `last`) ran its course
/// into its warning (`warned`, the warning on top), and so ends in the
/// pulse (`HOLD_DONE`).
pub fn hold_pulses(last: Option<f32>, warned: bool) -> bool {
    // The warning opened some other way while Y was held (A on Discard
    // changes, or a click on it) is no hold run its course: the frame
    // before it opens is that far on only at a hold's end.
    warned && last.is_some_and(|progress| progress >= HOLD_PULSE_FROM)
}

/// How far a hold of Y has gone on its last frame for its end's pulse: at
/// ten frames a second the last frame before two seconds is 0.95 on.
const HOLD_PULSE_FROM: f32 = 0.9;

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

impl Plugin for PadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SticksPlugin)
            .init_resource::<Actions>()
            .init_resource::<TapLatch>()
            .init_resource::<ModActions>()
            .init_resource::<ScriptedPad>()
            .init_resource::<PadPresses>()
            .init_resource::<Asked>()
            .init_resource::<GunMode>()
            .init_resource::<GunnedMap>()
            .init_resource::<SteamPads>()
            .init_resource::<LongHold>()
            .init_resource::<crate::input_devices::Reading>()
            .add_message::<Rumble>()
            .add_message::<OwnRumble>()
            .init_resource::<LastPad>()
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
                (note_last_pad, sample, crate::photo_mode::take_keys)
                    .chain()
                    .in_set(Sampled)
                    .after(Settled)
                    .after(crate::swallow::hold_up),
            )
            .add_systems(Update, note_gun_mode)
            .add_systems(PreUpdate, keep_gunned.before(Sampled))
            .add_systems(
                Update,
                (
                    (felt, fired, forced, perfected, injected, shielded, rumble).chain(),
                    pad_names,
                    hold_rumble_menu.after(crate::ui_view::Stepped),
                    save_rumble_menu.after(crate::ui_view::Stepped),
                    long_hold_rumble,
                    wheel_opened_rumble,
                    long_hold_view.before(crate::ui_view::Stepped),
                    connected,
                    heard,
                ),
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

/// Whether `sheet` has a gun equipped (`GunMode`): a blaster in its right
/// hand, drawn or put away. A blade, bare hands, nothing, or a blaster in
/// the left hand alone is no gun. It reads the equipped weapon only, so
/// what the hands hold for a moment (a medpac, a stim, an energy shield)
/// and a Force power changes nothing.
pub(crate) fn gun_equipped(sheet: &sim::combat::Sheet) -> bool {
    sheet.weapons[0]
        .is_some_and(|weapon| matches!(weapon.delivery, sim::combat::Delivery::Blaster(_)))
}

/// Notes whether the body the player moves has a gun equipped
/// (`gun_equipped`), for the "Guns" bindings (`GunMode`). With no
/// body, or no world yet, it has none.
fn note_gun_mode(
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    own: Option<Res<crate::sim_host::OwnSeat>>,
    swap: Option<Res<crate::sim_host::SceneSwap>>,
    mut gun: ResMut<GunMode>,
) {
    let now = match (presented, own, swap) {
        (Some(presented), Some(own), Some(swap)) => {
            crate::cast::body_sheet(presented.0.current(), own.0, &swap.level)
                .is_some_and(|(_, sheet)| gun_equipped(&sheet))
        }
        _ => false,
    };
    if gun.0 != now {
        gun.0 = now;
    }
}

/// The "Guns" bindings (`GunMode`, `PadMap::gunned`, `Pressed::guns`)
/// and their settings (`settings::gun_setting_checks`).
#[cfg(feature = "probes")]
pub fn gun_probes() -> sim::probe::Checks {
    use sim::combat::sheet::{Blaster, SaberShape};
    use sim::combat::{Delivery, Sheet, Weapon};
    use sim::probe::check;
    let armed = |right: Option<Delivery>, left: Option<Delivery>| {
        let mut sheet = Sheet::commoner();
        let weapon = |delivery| Weapon {
            delivery,
            ..Weapon::UNARMED
        };
        sheet.weapons = [right.map(weapon), left.map(weapon)];
        sheet
    };
    let pistol = Some(Delivery::Blaster(Blaster::Pistol));
    let saber = Some(Delivery::Saber(SaberShape::Single));
    let kinds = [
        ("blaster in the right hand", armed(pistol, None), true),
        ("two blasters", armed(pistol, pistol), true),
        ("lightsaber", armed(saber, None), false),
        ("lightsaber with a blaster", armed(saber, pistol), false),
        ("melee", armed(Some(Delivery::Melee), None), false),
        ("unarmed", armed(Some(Delivery::Unarmed), None), false),
        ("nothing equipped", armed(None, None), false),
        ("left hand only", armed(None, pistol), false),
    ];
    let seen: Vec<String> = kinds
        .iter()
        .map(|(name, sheet, _)| format!("{name}: {}", gun_equipped(sheet)))
        .collect();
    let detected = kinds
        .iter()
        .all(|(_, sheet, want)| gun_equipped(sheet) == *want);
    // What the character carries or casts is no part of it: a medpac, a
    // stim, a shield and a power known change nothing.
    let mut carrying = armed(pistol, None);
    carrying.items =
        [Some(sim::combat::items::Carried { row: 1, count: 3 }); sim::combat::items::KINDS];
    let mut bare = armed(None, None);
    bare.items = carrying.items;
    let items_kept = gun_equipped(&carrying) && !gun_equipped(&bare);
    // Every ranged weapon the data can make is a gun, so LT never loses Aim
    // with one out: each kind of blaster, each `baseitems.2da` row the
    // games share that fires, and a row a mod adds that fires, read from
    // its columns, whatever its wield and bolt.
    let kinds_of_blaster = [
        Blaster::Pistol,
        Blaster::Rifle,
        Blaster::Repeater,
        Blaster::Bowcaster,
        Blaster::Disruptor,
        Blaster::Ion,
        Blaster::Sonic,
    ]
    .map(Delivery::Blaster);
    let rows = (0..=u16::from(u8::MAX)).filter_map(Delivery::of_base_item);
    let columns = [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]
        .into_iter()
        .flat_map(|wield| {
            [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]
                .into_iter()
                .map(move |ammunition| sim::combat::sheet::WeaponColumns {
                    wield,
                    ammunition,
                    ranged: true,
                    ..Default::default()
                })
        })
        .filter_map(|columns| Delivery::of_columns(&columns));
    let ranged: Vec<Delivery> = (kinds_of_blaster.into_iter())
        .chain(rows)
        .chain(columns)
        .filter(|delivery| delivery.ranged())
        .collect();
    let unguarded: Vec<String> = (ranged.iter())
        .filter(|delivery| !gun_equipped(&armed(Some(**delivery), None)))
        .map(|delivery| format!("{delivery:?}"))
        .collect();
    let lt_aims = PadMap::defaults()
        .gunned()
        .chords(Action::Aim)
        .contains(&alone(GamepadButton::LeftTrigger2));
    let every_gun = unguarded.is_empty() && ranged.len() > kinds_of_blaster.len() && lt_aims;
    let pad = PadMap::defaults();
    // An override wins with a gun; an action with none inherits.
    let south = alone(GamepadButton::South);
    let moved = pad.clone().with_gun(true, [(Action::Bar1, vec![south])]);
    let moved_gun = moved.gunned();
    // Slot 1 keeps its own chord with a gun, A as well.
    let overrides = moved_gun.chords(Action::Bar1)
        == [pad.chord(Action::Bar1), Some(south)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
        && moved.chord(Action::Bar1) == pad.chord(Action::Bar1)
        && moved_gun.chord(Action::Jump).is_none()
        && moved_gun.chord(Action::Crouch) == pad.chord(Action::Crouch);
    // A button pressed without a gun keeps acting so while held, though
    // the gun comes; one pressed after acts with it.
    let entity = Entity::PLACEHOLDER;
    let mut pressed = Pressed::default();
    let mut gamepad = Gamepad::default();
    gamepad.digital_mut().press(GamepadButton::LeftTrigger2);
    pressed.gun_press(entity, &gamepad, false);
    let held = pressed.gun_of(entity, GamepadButton::LeftTrigger2, true);
    let other = pressed.gun_of(entity, GamepadButton::South, true);
    pressed.release(|_, _| false);
    let after = pressed.gun_of(entity, GamepadButton::LeftTrigger2, true);
    let kept = !held && other && after;
    let mut checks = vec![
        (
            "gun mode: a ranged weapon in the right hand, else none",
            check(detected, seen.join("; ")),
        ),
        (
            "gun mode: medpacs, stims and shields carried change nothing",
            check(items_kept, format!("{items_kept}")),
        ),
        (
            "gun mode: every ranged weapon kind is a gun, so LT aims with it",
            check(
                every_gun,
                format!(
                    "{} ranged kinds, not guns {unguarded:?}, LT aims with a gun {lt_aims}",
                    ranged.len()
                ),
            ),
        ),
        (
            "a button's gun binding wins there, the action keeps its own",
            check(overrides, format!("{:?}", moved_gun.chords(Action::Bar1))),
        ),
        (
            "a button held through a change keeps its layer",
            check(kept, format!("held {held}, other {other}, after {after}")),
        ),
    ];
    // What LT and Aim send the sim (`AIM_ALSO`).
    checks.extend(probes::gun_commands());
    checks.extend(probes::gun_grip());
    checks.extend(crate::settings::gun_setting_checks());
    checks
}
