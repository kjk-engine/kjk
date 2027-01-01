//! Joysticks, throttles and pedals that steer vehicles.
//!
//! No two joysticks have their axes in the same order, and kjk has no list of
//! them. The player shows kjk which axis does what: `joystick pitch` in the
//! console waits for the axis that moves next. The settings file keeps one line
//! for each use ([`Does`]), with the name of the device.
//!
//! A device that is bound counts only while the player steers a vehicle. The
//! rest of the game does not see the bound axes and buttons then ([`Joystick::takes`]).
//! On foot the device is a controller like any other one (`pad`).

use std::collections::BTreeMap;

use bevy::input::ButtonState;
use bevy::input::gamepad::{
    Gamepad, GamepadAxis, GamepadAxisChangedEvent, GamepadButton, GamepadButtonChangedEvent,
    GamepadInput,
};
use bevy::prelude::*;

use crate::console_view::ConsoleLog;
use crate::pad::Actions;
use crate::settings::{Action as Key, Settings};
use crate::vehicle_use::VehicleUse;

/// The start of the settings' keys, which end with the word of the use.
const SETTING: &str = "joystick.";

/// How long the game waits for the axis or the button, in seconds.
const WAITS_S: f32 = 15.0;

/// How far an axis has to move to be the one that the player means. Its whole
/// way is 2.
const MOVES: f32 = 0.6;

/// A lever within this share of the end of its way is at the end.
const END: f32 = 0.03;

/// The share of a push that counts by its cube. It makes small turns easier.
const FINE: f32 = 0.4;

/// What an axis or a button of a joystick does in a vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Does {
    Pitch,
    Yaw,
    Roll,
    Throttle,
    Side,
    Lift,
    /// A button does what a key does.
    Holds(Key),
}

/// The uses with their words in the console, and what the player has to do.
const USES: [(&str, Does, &str); 14] = [
    (
        "pitch",
        Does::Pitch,
        "Pull the stick back, as you do to raise the nose.",
    ),
    (
        "yaw",
        Does::Yaw,
        "Turn the stick to the right, or push the right pedal.",
    ),
    ("roll", Does::Roll, "Push the stick to the right."),
    (
        "throttle",
        Does::Throttle,
        "Push the throttle all the way forward.",
    ),
    (
        "side",
        Does::Side,
        "Move the axis that moves the ship to the right.",
    ),
    ("lift", Does::Lift, "Move the axis that moves the ship up."),
    (
        "fire",
        Does::Holds(Key::Attack),
        "Press the button that fires.",
    ),
    (
        "altfire",
        Does::Holds(Key::AltAttack),
        "Press the button that fires the other guns.",
    ),
    (
        "boost",
        Does::Holds(Key::Walk),
        "Press the button that boosts.",
    ),
    (
        "assist",
        Does::Holds(Key::Stealth),
        "Press the button that switches the flight assist off.",
    ),
    (
        "dock",
        Does::Holds(Key::Holster),
        "Press the button that docks.",
    ),
    (
        "leave",
        Does::Holds(Key::Use),
        "Press the button that leaves the vehicle.",
    ),
    (
        "up",
        Does::Holds(Key::Jump),
        "Press the button that moves a ship up and makes a bike jump.",
    ),
    (
        "down",
        Does::Holds(Key::Crouch),
        "Press the button that moves a ship down and brakes a bike.",
    ),
];

impl Does {
    fn named(word: &str) -> Option<Self> {
        let mut uses = USES.iter().filter(|(name, ..)| *name == word);
        uses.next().map(|(_, does, _)| *does)
    }

    const fn is_button(self) -> bool {
        matches!(self, Self::Holds(_))
    }
}

/// An axis or a button of a device.
#[derive(Debug, Clone, PartialEq)]
struct Bound {
    /// The name of the device. The second one of two equal devices has `#2` at
    /// the end.
    device: String,
    input: GamepadInput,
    /// Whether the axis counts the other way round.
    reversed: bool,
    /// Whether a throttle stands still in the middle of its way and goes
    /// backward below it.
    middle: bool,
}

fn input_name(input: GamepadInput) -> String {
    match input {
        GamepadInput::Axis(GamepadAxis::Other(number)) => format!("Axis{number}"),
        GamepadInput::Button(GamepadButton::Other(number)) => format!("Button{number}"),
        GamepadInput::Axis(axis) => format!("{axis:?}"),
        GamepadInput::Button(button) => format!("{button:?}"),
    }
}

fn input_named(name: &str) -> Option<GamepadInput> {
    let number = |start: &str| name.strip_prefix(start)?.parse().ok();
    let axes = GamepadAxis::all().map(GamepadInput::Axis).into_iter();
    let buttons = GamepadButton::all().map(GamepadInput::Button);
    (axes.chain(buttons))
        .find(|input| input_name(*input) == name)
        .or_else(|| number("Axis").map(|at| GamepadAxis::Other(at).into()))
        .or_else(|| number("Button").map(|at| GamepadButton::Other(at).into()))
}

impl Bound {
    /// The text in the settings: `LeftStickY,reversed@T.16000M`.
    fn text(&self) -> String {
        let reversed = if self.reversed { ",reversed" } else { "" };
        let middle = if self.middle { ",middle" } else { "" };
        let input = input_name(self.input);
        format!("{input}{reversed}{middle}@{}", self.device)
    }

    fn read(text: &str) -> Option<Self> {
        let (what, device) = text.split_once('@')?;
        let mut words = what.split(',');
        let mut bound = Self {
            device: device.into(),
            input: input_named(words.next()?)?,
            reversed: false,
            middle: false,
        };
        for word in words {
            match word {
                "reversed" => bound.reversed = true,
                "middle" => bound.middle = true,
                _ => return None,
            }
        }
        Some(bound)
    }

    /// What the player reads.
    fn said(&self) -> String {
        let reversed = if self.reversed { ", reversed" } else { "" };
        let middle = if self.middle {
            ", still in the middle"
        } else {
            ""
        };
        format!(
            "{} of {}{reversed}{middle}",
            input_name(self.input),
            self.device
        )
    }
}

/// What the axes of the joysticks ask of a vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Flight {
    /// How fast the nose goes up, how fast it goes to the left, and how fast
    /// the vehicle rolls to the right, each from -1 to 1.
    pub turn: [f32; 3],
    /// The throttle from -1 to 1. There is none until the lever was moved,
    /// because no device says where its levers stand before that.
    pub throttle: Option<f32>,
    /// To the right and up, each from -1 to 1.
    pub side: f32,
    pub lift: f32,
}

/// The game waits for the axis or the button of a use.
#[derive(Debug, Clone)]
struct Wait {
    does: Does,
    word: String,
    left_s: f32,
    /// Where each axis stood when it was first heard of.
    first: Vec<(Entity, GamepadInput, f32)>,
}

/// The joysticks of the player.
#[derive(Resource, Debug, Default)]
pub struct Joystick {
    bound: BTreeMap<Does, Bound>,
    /// The last place of everything that was moved: an axis from -1 to 1 and a
    /// button from 0 to 1.
    places: Vec<(Entity, GamepadInput, f32)>,
    /// The buttons that are held, and those that were pressed in this frame.
    held: Vec<(Entity, GamepadButton)>,
    pressed: Vec<(Entity, GamepadButton)>,
    /// The names of the devices.
    devices: Vec<(Entity, String)>,
    wait: Option<Wait>,
    /// Whether the player steers a vehicle.
    in_use: bool,
    /// The words of the console's `joystick` commands that nobody answered yet.
    asked: Vec<Vec<String>>,
}

impl Joystick {
    /// The bindings of the settings. What cannot be read is left out.
    fn from_settings(settings: &Settings) -> BTreeMap<Does, Bound> {
        let bound = |(word, does, _): &(&str, Does, &str)| {
            let text = settings.value(&format!("{SETTING}{word}"))?;
            Some((*does, Bound::read(text)?))
        };
        USES.iter().filter_map(bound).collect()
    }

    /// Runs the console's `joystick` command in the next frame.
    pub fn ask(&mut self, words: Vec<String>) {
        self.asked.push(words);
    }

    fn device(&self, name: &str) -> Option<Entity> {
        let mut found = self.devices.iter().filter(|(_, own)| own == name);
        found.next().map(|(entity, _)| *entity)
    }

    fn name_of(&self, device: Entity) -> Option<&str> {
        let mut found = self.devices.iter().filter(|(own, _)| *own == device);
        found.next().map(|(_, name)| name.as_str())
    }

    fn place(&self, does: Does) -> Option<(f32, &Bound)> {
        let bound = self.bound.get(&does)?;
        let device = self.device(&bound.device)?;
        let mut found = (self.places.iter())
            .filter(|(entity, input, _)| (*entity, *input) == (device, bound.input));
        let place = way(bound.input, found.next()?.2);
        Some((if bound.reversed { -place } else { place }, bound))
    }

    /// Whether the vehicle has this axis or this button of a device now, and the
    /// rest of the game must not see it.
    pub fn takes(&self, device: Entity, input: GamepadInput) -> bool {
        self.in_use
            && (self.bound.values())
                .any(|bound| bound.input == input && self.device(&bound.device) == Some(device))
    }

    /// What the axes ask of the vehicle.
    pub fn flight(&self) -> Flight {
        let push = |does| self.place(does).map_or(0.0, |(place, _)| fine(place));
        Flight {
            turn: [push(Does::Pitch), -push(Does::Yaw), push(Does::Roll)],
            throttle: self
                .place(Does::Throttle)
                .map(|(place, bound)| lever(place, bound.middle)),
            side: push(Does::Side),
            lift: push(Does::Lift),
        }
    }

    /// Takes in what the devices did since the last frame.
    fn hear(
        &mut self,
        axes: &mut MessageReader<GamepadAxisChangedEvent>,
        buttons: &mut MessageReader<GamepadButtonChangedEvent>,
    ) {
        self.pressed.clear();
        for change in axes.read() {
            self.moved(change.entity, change.axis.into(), change.value);
        }
        for change in buttons.read() {
            let button = (change.entity, change.button);
            let was_held = self.held.contains(&button);
            match (change.state, was_held) {
                (ButtonState::Pressed, false) => {
                    self.held.push(button);
                    self.pressed.push(button);
                }
                (ButtonState::Released, true) => self.held.retain(|held| *held != button),
                _ => {}
            }
            // A trigger and some throttles are buttons with places in between.
            let known = |(entity, input, _): &(Entity, GamepadInput, f32)| {
                (*entity, *input) == (change.entity, change.button.into())
            };
            if change.value.fract() != 0.0 || self.places.iter().any(known) {
                self.moved(change.entity, change.button.into(), change.value);
            }
        }
        // A device that was pulled out has moved nothing.
        let devices: Vec<Entity> = self.devices.iter().map(|(entity, _)| *entity).collect();
        self.places.retain(|(device, ..)| devices.contains(device));
        self.held.retain(|(device, _)| devices.contains(device));
    }

    fn moved(&mut self, device: Entity, input: GamepadInput, value: f32) {
        let same = |(entity, own, _): &&mut (Entity, GamepadInput, f32)| {
            (*entity, *own) == (device, input)
        };
        match self.places.iter_mut().find(same) {
            Some(place) => place.2 = value,
            None => self.places.push((device, input, value)),
        }
        if let Some(wait) = &mut self.wait
            && !(wait.first.iter()).any(|(entity, own, _)| (*entity, *own) == (device, input))
        {
            wait.first.push((device, input, value));
        }
    }

    /// The axis or the button that the player showed.
    fn shown(&self) -> Option<Bound> {
        let wait = self.wait.as_ref()?;
        let (device, input, reversed) = if wait.does.is_button() {
            let (device, button) = *self.pressed.first()?;
            (device, button.into(), false)
        } else {
            let far = |(device, input, first): &(Entity, GamepadInput, f32)| {
                let mut now = (self.places.iter())
                    .filter(|(entity, own, _)| (entity, own) == (device, input));
                let moved = way(*input, now.next()?.2) - way(*input, *first);
                (moved.abs() > MOVES).then_some((*device, *input, moved < 0.0))
            };
            wait.first.iter().find_map(far)?
        };
        Some(Bound {
            device: self.name_of(device)?.into(),
            input,
            reversed,
            middle: false,
        })
    }

    /// Answers a `joystick` command. The first lines are what the player reads.
    /// The others are settings to change.
    fn answer(&mut self, words: &[String]) -> (Vec<String>, Option<(String, String)>) {
        let Some(word) = words.first() else {
            return (self.list(), None);
        };
        let Some(does) = Does::named(word) else {
            return (vec![format!("A joystick has no use \"{word}\".")], None);
        };
        let key = format!("{SETTING}{word}");
        let mut bound = self.bound.get(&does).cloned();
        let said = match (words.get(1).map(String::as_str), &mut bound) {
            (None, _) => {
                if self.devices.is_empty() {
                    return (vec!["No joystick is connected.".into()], None);
                }
                let first = self.places.clone();
                self.wait = Some(Wait {
                    does,
                    word: word.clone(),
                    left_s: WAITS_S,
                    first,
                });
                let ask = USES.iter().find(|(name, ..)| name == word);
                return (vec![ask.map_or("", |(.., ask)| ask).to_string()], None);
            }
            (Some(_), None) => {
                let text = format!("Nothing has the use \"{word}\" yet. Type \"joystick {word}\".");
                return (vec![text], None);
            }
            (Some("off"), Some(_)) => {
                self.bound.remove(&does);
                let text = format!("No axis or button has the use \"{word}\" any more.");
                return (vec![text], Some((key, String::new())));
            }
            (Some("reverse"), Some(bound)) => {
                bound.reversed = !bound.reversed;
                bound.said()
            }
            (Some("middle"), Some(bound)) => {
                bound.middle = !bound.middle;
                bound.said()
            }
            (Some(other), Some(_)) => {
                return (
                    vec![format!("\"{other}\" is no change of a joystick.")],
                    None,
                );
            }
        };
        let bound = bound.expect("every other case has returned");
        let text = bound.text();
        self.bound.insert(does, bound);
        (vec![format!("{word} is {said}.")], Some((key, text)))
    }

    /// The devices, and what each use has.
    fn list(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for (device, name) in &self.devices {
            let moved: Vec<String> = (self.places.iter())
                .filter(|(entity, ..)| entity == device)
                .map(|(_, input, place)| format!("{} {place:.2}", input_name(*input)))
                .collect();
            let moved = if moved.is_empty() {
                "nothing was moved yet".into()
            } else {
                moved.join(", ")
            };
            lines.push(format!("{name}: {moved}"));
        }
        if lines.is_empty() {
            lines.push("No joystick is connected.".into());
        }
        for (word, does, _) in USES {
            let bound = self.bound.get(&does);
            lines.push(format!(
                "{word}: {}",
                bound.map_or("not set".into(), Bound::said)
            ));
        }
        lines
    }
}

/// The place of an axis or a button on a way from -1 to 1.
fn way(input: GamepadInput, value: f32) -> f32 {
    match input {
        GamepadInput::Axis(_) => value,
        GamepadInput::Button(_) => value * 2.0 - 1.0,
    }
}

/// A push from -1 to 1 with small pushes made smaller.
fn fine(push: f32) -> f32 {
    push * (1.0 - FINE) + push * push * push * FINE
}

/// The throttle for a lever at `place`, from -1 at the back to 1 at the front.
fn lever(place: f32, middle: bool) -> f32 {
    let share = if middle { place } else { (place + 1.0) / 2.0 };
    if share.abs() < END {
        0.0
    } else if share > 1.0 - END {
        1.0
    } else {
        share.max(-1.0)
    }
}

/// The names of the devices that are plugged in. Equal ones are told apart by a
/// number. A device in `known` keeps its name until it is pulled out.
fn names(
    mut known: Vec<(Entity, String)>,
    pads: &Query<(Entity, Option<&Name>), With<Gamepad>>,
) -> Vec<(Entity, String)> {
    known.retain(|(device, _)| pads.contains(*device));
    let mut new: Vec<(Entity, &str)> = (pads.iter())
        .filter(|(device, _)| !known.iter().any(|(own, _)| own == device))
        .map(|(device, name)| (device, name.map_or("controller", Name::as_str)))
        .collect();
    // Entities compare with the newest one first.
    new.sort_by_key(|(device, _)| device.index_u32());
    for (device, name) in new {
        let mut own = name.to_string();
        let mut number = 1;
        while known.iter().any(|(_, taken)| *taken == own) {
            number += 1;
            own = format!("{name}#{number}");
        }
        known.push((device, own));
    }
    known
}

/// Whether [`read`] has something to do: a device is there or just went, or the console waits for an
/// answer.
pub(crate) fn is_there(joystick: Res<Joystick>, pads: Query<(), With<Gamepad>>) -> bool {
    !pads.is_empty()
        || !joystick.devices.is_empty()
        || !joystick.asked.is_empty()
        || joystick.wait.is_some()
}

/// Reads the devices, answers the console, and takes the bound axes and buttons
/// away from the rest of the game while the player steers a vehicle.
#[allow(clippy::too_many_arguments)]
pub(crate) fn read(
    mut joystick: ResMut<Joystick>,
    mut axes: MessageReader<GamepadAxisChangedEvent>,
    mut buttons: MessageReader<GamepadButtonChangedEvent>,
    names_of: Query<(Entity, Option<&Name>), With<Gamepad>>,
    mut pads: Query<&mut Gamepad>,
    used: Option<Res<VehicleUse>>,
    (mut settings, mut log): (Option<ResMut<Settings>>, Option<ResMut<ConsoleLog>>),
    time: Res<Time>,
    mut begun: Local<bool>,
) {
    let joystick = &mut *joystick;
    if !std::mem::replace(&mut *begun, true)
        && let Some(settings) = &settings
    {
        joystick.bound = Joystick::from_settings(settings);
    }
    joystick.devices = names(std::mem::take(&mut joystick.devices), &names_of);
    joystick.hear(&mut axes, &mut buttons);
    let mut say = |text: String| {
        info!(target: "joystick", "{text}");
        if let Some(log) = &mut log {
            log.push(text, false);
        }
    };
    let mut keep = |(key, text): (String, String)| {
        if let Some(settings) = &mut settings {
            settings.apply(&key, &text);
        }
    };
    for words in std::mem::take(&mut joystick.asked) {
        let (lines, change) = joystick.answer(&words);
        lines.into_iter().for_each(&mut say);
        change.into_iter().for_each(&mut keep);
    }
    if let Some(bound) = joystick.shown() {
        let wait = joystick.wait.take().expect("it waited for the axis");
        say(format!("{} is {}.", wait.word, bound.said()));
        keep((format!("{SETTING}{}", wait.word), bound.text()));
        joystick.bound.insert(wait.does, bound);
    } else if let Some(wait) = &mut joystick.wait {
        wait.left_s -= time.delta_secs();
        if wait.left_s <= 0.0 {
            say(format!("Nothing was moved for \"{}\".", wait.word));
            joystick.wait = None;
        }
    }
    joystick.in_use = (used.and_then(|used| used.seated)).is_some_and(|seated| seated.steers);
    if joystick.in_use {
        for bound in joystick.bound.values() {
            let pad = joystick.device(&bound.device);
            if let GamepadInput::Button(button) = bound.input
                && let Some(mut pad) = pad.and_then(|pad| pads.get_mut(pad).ok())
            {
                pad.digital_mut().reset(button);
            }
        }
    }
}

/// Holds the keys that the bound buttons stand for.
pub(crate) fn press(joystick: Res<Joystick>, mut actions: ResMut<Actions>) {
    if !joystick.in_use {
        return;
    }
    for (does, bound) in &joystick.bound {
        let (Does::Holds(key), GamepadInput::Button(button)) = (*does, bound.input) else {
            continue;
        };
        let Some(device) = joystick.device(&bound.device) else {
            continue;
        };
        if joystick.held.contains(&(device, button)) {
            actions.set_held(key, true);
        }
        if joystick.pressed.contains(&(device, button)) {
            actions.set_pressed(key);
        }
    }
}

#[cfg(feature = "probes")]
#[path = "joystick_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
