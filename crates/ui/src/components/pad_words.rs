//! What the lines of the controller's drawing (`pad_diagram`) say, long and
//! short: the names the drawing shortens, each beside its shorter wording
//! (`Name`), and the patterns of the lines ("With LB, hold: ...").
//!
//! The bindings (the game's `settings`), the Layout tab (`pad_presets`) and
//! the drawing all take their words from here, so the drawing never looks for
//! a word that nothing else says, and a name in another language brings its
//! own shorter wording.

use crate::screens::key_mapping::WITH_GUNS;

/// A name, and its shorter wording for where the drawing is short of room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Name {
    pub words: &'static str,
    pub shorter: &'static str,
}

const fn name(words: &'static str, shorter: &'static str) -> Name {
    Name { words, shorter }
}

pub const BAR_SETUP: Name = name("Action bar setup", "Action setup");
/// Its shortest, where even the shorter words run into another callout's
/// (`tightest`).
const BAR_SETUP_SHORTEST: &str = "Bar setup";
pub const QUICK_SAVE: Name = name("Quick save", "Save");
pub const QUICK_LOAD: Name = name("Quick load", "Load");
pub const PREVIOUS_INTERACTION: Name = name("Previous interaction", "Prev. interaction");
pub const DUEL_ALT_ATTACK: Name = name("Throw, kata or feat", "Throw/kata/feat");
pub const HOLSTER: Name = name("Low ready or holster", "Lower/holster");
/// The saber style's name everywhere but on the drawing, and what the
/// drawing always says instead (`drawn`).
pub const SABER_STYLE: Name = name("Saber style or pistol grip", SABER_STYLE_DRAWN.words);
const SABER_STYLE_DRAWN: Name = name("Saber style/pistol grip", "Style/grip");
pub const DPAD_UP: Name = name("D-pad up", "Up");
pub const DPAD_DOWN: Name = name("D-pad down", "Down");
pub const DPAD_LEFT: Name = name("D-pad left", "Left");
pub const DPAD_RIGHT: Name = name("D-pad right", "Right");
pub const PREVIOUS_ITEM: &str = "Previous item";

/// The names the drawing shortens, wherever a line has them, in the order it
/// tries them alone (`pad_diagram::full_size`). The button's panel always has
/// the longer. The D-pad's buttons are last (`DPAD_NAMES`).
pub const SHORTHANDS: [Name; 11] = [
    // The top callouts (Select's, Menu's), whose lines run into the
    // bumpers' in a small window (800x600) at their whole length.
    BAR_SETUP,
    QUICK_SAVE,
    QUICK_LOAD,
    PREVIOUS_INTERACTION,
    DUEL_ALT_ATTACK,
    HOLSTER,
    SABER_STYLE_DRAWN,
    DPAD_UP,
    DPAD_DOWN,
    DPAD_LEFT,
    DPAD_RIGHT,
];
/// How many of `SHORTHANDS` are the D-pad's buttons.
pub const DPAD_NAMES: usize = 4;

/// The action bar's slots, from the first: their name in the bindings, and on
/// the drawing.
pub const BAR_SLOTS: [Name; 10] = [
    name("Action bar slot 1", "Slot 1"),
    name("Action bar slot 2", "Slot 2"),
    name("Action bar slot 3", "Slot 3"),
    name("Action bar slot 4", "Slot 4"),
    name("Action bar slot 5", "Slot 5"),
    name("Action bar slot 6", "Slot 6"),
    name("Action bar slot 7", "Slot 7"),
    name("Action bar slot 8", "Slot 8"),
    name("Action bar slot 9", "Slot 9"),
    name("Action bar slot 10", "Slot 10"),
];
/// What the callouts name Second set (`key_mapping::SECOND_SET`).
pub const SET_NAME: Name = name("Action bar 5-8", "Bar 5-8");

/// The patterns of the lines: with another button held, `WITH` and that
/// button before `CLICKS`, or before how it is pressed.
const WITH: &str = "With ";
const CLICKS: &str = ": ";
const HOLDS: &str = ", hold: ";
/// A long hold's (`key_mapping::LONG_HOLD`).
const HOLDS_LONG: &str = ", hold (long): ";
/// The second set's hold, whose slots are used while it is held.
const KEEPS_HELD: &str = ", keep held: ";
/// The same where the line goes without its `WITH` (`unwith`).
const HOLDS_SHORT: &str = " hold: ";
const HOLDS_LONG_SHORT: &str = " long hold: ";
const KEEPS_HELD_SHORT: &str = " keep held: ";
/// Between two buttons held together, and shorter.
pub const AND: &str = " + ";
const AND_SHORT: &str = "+";

/// "With LB: Next feat".
pub fn with(button: &str, action: &str) -> String {
    format!("{WITH}{button}{CLICKS}{action}")
}

/// "With LB, hold: Quick save".
pub fn with_hold(button: &str, action: &str) -> String {
    format!("{WITH}{button}{HOLDS}{action}")
}

/// "With LB, hold (long): Quick load".
fn with_long_hold(button: &str, action: &str) -> String {
    format!("{WITH}{button}{HOLDS_LONG}{action}")
}

/// "With LB, keep held: Action bar 5-8".
pub fn with_kept(button: &str, action: &str) -> String {
    format!("{WITH}{button}{KEEPS_HELD}{action}")
}

/// A line made by one of the four above without its `WITH`: "LB: Next feat",
/// "LB hold: Quick save", "LB long hold: Quick load" and "LB keep held: Action
/// bar 5-8". Any other as it is.
pub fn unwith(line: &str) -> Option<String> {
    let rest = line.strip_prefix(WITH)?;
    Some(
        rest.replacen(HOLDS_LONG, HOLDS_LONG_SHORT, 1)
            .replacen(HOLDS, HOLDS_SHORT, 1)
            .replacen(KEEPS_HELD, KEEPS_HELD_SHORT, 1),
    )
}

/// `line` as the drawing always has it, whatever its room.
pub fn drawn(line: &str) -> String {
    line.replace(SABER_STYLE.words, SABER_STYLE.shorter)
}

/// `line` with the shorter wording of each of `names`.
pub fn with_shorter(line: &str, names: &[Name]) -> String {
    (names.iter()).fold(line.to_string(), |line, name| {
        line.replace(name.words, name.shorter)
    })
}

/// `line` with its long hold as any hold's: the button's panel and the
/// Bindings list still say it is long, as its ring on the screen does.
pub fn hold_alone(line: &str) -> String {
    line.replace(HOLDS_LONG_SHORT, HOLDS_SHORT)
}

/// `line` in its shorter words: the names' (`SHORTHANDS`), an action bar
/// slot's ("With LB + RB: Action bar slot 5" as "LB+RB: Slot 5"), and a hold
/// with one button held without its `WITH`. A gun's line keeps its prefix, as a
/// gun is no button.
pub fn shorthand(line: &str) -> String {
    let line = with_shorter(line, &SHORTHANDS);
    if let Some(slot) = slot_line(&line) {
        return slot;
    }
    let one_held = |pattern: &str| {
        (line.strip_prefix(WITH))
            .and_then(|rest| rest.split_once(pattern))
            .is_some_and(|(button, _)| !button.contains(' '))
    };
    if one_held(HOLDS) || one_held(HOLDS_LONG) {
        return unwith(&line).unwrap_or(line);
    }
    line
}

/// `line` of an action bar slot by its shorter name, its buttons closer
/// together. None of any other.
fn slot_line(line: &str) -> Option<String> {
    let line = line.strip_prefix(WITH).unwrap_or(line);
    BAR_SLOTS.iter().find_map(|slot| {
        let buttons = line.strip_suffix(slot.words)?.strip_suffix(CLICKS)?;
        let buttons = buttons.replace(AND, AND_SHORT);
        Some(format!("{buttons}{CLICKS}{}", slot.shorter))
    })
}

/// Whether `line` is of an action bar slot with other buttons held, by either
/// of its names.
pub fn is_slot_line(line: &str) -> bool {
    (BAR_SLOTS.iter())
        .flat_map(|slot| [slot.words, slot.shorter])
        .any(|slot| {
            line.strip_suffix(slot)
                .is_some_and(|rest| rest.ends_with(CLICKS))
        })
}

/// A line of the action bar's second set for a column too narrow for it: a
/// slot's (`slot_line`), and Second set's own, "With LB, keep held: Action bar
/// 5-8" as "LB, keep held: Bar 5-8". None for any other.
pub fn compact(line: &str) -> Option<String> {
    let rest = line.strip_prefix(WITH)?;
    slot_line(line).or_else(|| {
        let (button, set) = rest.split_once(KEEPS_HELD)?;
        (set == SET_NAME.words).then(|| format!("{button}{KEEPS_HELD}{}", SET_NAME.shorter))
    })
}

/// `line`, in its shorter words, in its shortest.
pub fn tightest(line: &str) -> String {
    line.replace(BAR_SETUP.shorter, BAR_SETUP_SHORTEST)
}

/// The longest lines the game's own names make, one of each kind
/// (`pad_diagram::widest_segment`).
pub fn longest() -> [String; 4] {
    use super::pad_diagram::{IN_WHEEL, PICKING};
    [
        format!("{IN_WHEEL}{CLICKS}{}", PREVIOUS_INTERACTION.words),
        with("LB", SABER_STYLE.words),
        with_long_hold("LB", QUICK_LOAD.words),
        // The item step on the chord modifier, the button named.
        format!("LB{PICKING}{CLICKS}{PREVIOUS_ITEM}"),
    ]
}

/// How a callout's line for a gun's binding starts ("Guns:", "Guns,
/// LB hold:"). Such a line keeps its whole prefix wherever it is drawn: a small
/// window takes smaller words (`pad_diagram::CLEAR_SIZES`) rather than a
/// shorter prefix.
pub const GUN_PREFIX: &str = WITH_GUNS;

/// The line for a gun's binding of what `line` says of the button's own, `guns`
/// what the mode calls guns: "With LB, hold: Aim" as "Guns, LB hold: Aim".
pub fn gun_with(guns: &str, line: &str) -> String {
    let rest = line.strip_prefix(WITH).unwrap_or(line);
    let rest = (rest.replacen(HOLDS_LONG, HOLDS_LONG_SHORT, 1)).replacen(HOLDS, HOLDS_SHORT, 1);
    format!("{guns}, {rest}")
}
