//! The controller presets (`kjk:pad_presets`): the Layout tab of the
//! controller menu (`pad_menu`). It shows one preset at a time: its
//! name between two arrows, what it is for, and a drawing of a controller
//! with a callout for every button (`components::pad_diagram`). What a
//! preset binds otherwise than the default preset, built-in or saved, is
//! in the presets' colour (`pad_diagram::preset_colour`), and an edit not
//! yet saved in the accent colour over it (`changed_callouts`). A
//! button's panel says which under its rows (`panel_note`).
//!
//! Stepping through the presets only shows them. The arrows step with the
//! mouse, the triggers with a pad (the bumpers step the menu's tabs); Left and
//! Right only move the focus. Apply sets the
//! preset shown (`key_mapping::PAD_PRESET`), and the screen stays open.
//! Bindings that are saved nowhere are asked about before an Apply or
//! Back loses them (`pad_unsaved`). So are edits not yet saved, before a
//! step to another page or the menu is left, and a custom preset saved
//! but not applied, before the menu is left (`pad_unsaved::Ask`).
//!
//! While the bindings in use match no preset, as after a change on the
//! Bindings list, the page of the preset they come from
//! (`ViewModel::pad_base`) is the modified page (`working`). Its name
//! ends with "(modified)", and its drawing shows the bindings in use, with
//! what differs from its own preset in the accent colour. The tab opens
//! on it. It has no Apply. Its buttons are Save to a custom preset, which
//! opens the save box (`pad_unsaved::SaveAs`), and Revert, which the pad's
//! Y presses too and which puts the preset's own bindings back once the
//! player agrees. Once the bindings match a preset again the page is
//! that preset's as before. Every other page shows and applies its own
//! preset, and a built-in preset is never changed.
//!
//! After the built-in presets come the custom presets' slots, Custom #1
//! to Custom #4 (`key_mapping::PAD_CUSTOM_MAX`), which are always there:
//! each holds a preset the player saved or is empty. An empty slot's page
//! says so beside its name and shows the controller faintly with no
//! callouts, and its button saves the bindings in use there, once the
//! player agrees. A saved preset is applied as a built-in one is. Its
//! page has a Delete button as well, which the pad's X and the Delete key
//! press too. Deleting asks first and empties the slot, which keeps its
//! number, as the other slots do.
//! A saved preset's page also has Rename, which the pad's Y and F2 press
//! too. It opens a box (`Rename`) on the preset's name, with the pad's
//! keyboard under it while a pad plays (`keyboard`). The name the player
//! gives it shows wherever the preset is named, and is kept with the slot
//! (`key_mapping::PAD_PRESET_RENAME`) until the preset is deleted. The
//! settings name a preset by its slot's number alone, never by its name.
//!
//! Every callout is a button (`CALLOUT`) over its words, so the keys, the
//! pad and the pointer move among the callouts as among any controls. The
//! callout with the focus is lit in the drawing, with its leader and its
//! button. Pressing one opens a panel beside it: the button's picture and
//! name, and a row for each way the button is pressed (`Slot`) with what
//! it does. A row opens the picker in the same panel: None, then every
//! action under its section's heading, with the slot's own marked. An
//! action chosen is bound as the Bindings list's key entry binds it
//! (`key_mapping::Asking`), so one the slot's actions may not share with
//! is asked for twice and then swapped. Back closes the picker, then the
//! panel.
//!
//! An edit changes neither the preset nor the bindings in use: it is kept
//! apart, not yet saved (`PAD_PRESET_EDIT`, `ViewModel::pad_pending`), and
//! the page shows it as the modified page shows the bindings in use: its
//! name ends with "(modified)", and Revert stands where Delete does, which
//! drops the edits once the player agrees. On a saved preset's page Save
//! stands where Apply does. It saves the edits into that preset
//! (`PAD_PENDING_SAVE`), which the bindings in use take where they were
//! that preset's. On a built-in preset's page Save to a custom preset opens
//! the save box for the edits, and the page steps to the slot they were
//! saved into, with a note beside its name. The tab opens on the page of
//! the edits not yet saved, which a switch of tabs keeps. On the modified
//! page an edit changes the bindings in use, as the Bindings list does.

use fmt_odyssey::gui::{Control, Gui, Rect};

use super::key_mapping::{
    Asking, At, Device, EMPTY_MARK, GUN_SAME, HOLD_SUFFIX, Line, MODIFIED_MARK, PAD_CUSTOM_MAX,
    PAD_GUN_PREFIX, PAD_MODIFIER, PAD_PAGE, PAD_PENDING_DISCARD, PAD_PENDING_SAVE, PAD_PRESET,
    PAD_PRESET_DELETE, PAD_PRESET_EDIT, PAD_PRESET_RENAME, PAD_PRESET_SAVE, PAD_PRESETS,
    PRESET_NAME_LONGEST, SAME_AS_ALL, SECOND_SET, SECOND_SET_NAME, WHEEL_ONLY, bound_key,
    builtin_title, button_paragraphs, button_words, custom_name, custom_number, custom_saved,
    custom_title, pad_token, preset_title, rename_word, sectioned, sentences, slot_name,
};
use super::pad_unsaved::{SAVE_AS, Then};
use crate::components::pad_diagram::{
    Callout, IN_WHEEL, IN_WHEEL_SHORT, LIT_REACH, Segment, Shown, Side, WHEEL_COLOUR, plan_of,
    written,
};
use crate::draw::Textures;
use crate::edit::EditBox;
use crate::input::Key;
use crate::intent::Intent;
use crate::keyboard::Pressed;
use crate::paint::{ControlState, Hint, ListView, Look, Row};
use crate::screen::{ListMode, Pointer, Screen, ScreenId};
use crate::skin::Source;
use crate::strings;
use crate::vm::{KeyRow, ViewModel};

/// The words that name the controller type at the page's foot while the
/// keys play, which a click steps (`next_type`). A pad's Select steps it
/// too, by its raw name (`SELECT_RAW`), and the hints name it.
const TYPE_BUTTON: &str = "BTN_PADTYPE";
const SELECT_RAW: &str = "Pad:Select";

/// The controller type as the hint bar names it, after `buttons` (Select
/// while a pad plays, none while the keys do), with its shorter words.
fn type_hint(vm: &ViewModel, buttons: Vec<&'static str>) -> Hint {
    Hint {
        buttons,
        words: strings::bytes(&super::options::pad_type_words(vm)),
        inputs: Vec::new(),
        shorter: super::options::pad_type_shorter(vm),
        progress: None,
    }
}

/// The controller type stepped on: to the type after the one shown, past
/// Automatic (`options::next_pad_type`).
fn next_type(vm: &ViewModel, out: &mut Vec<Intent>) {
    out.push(Intent::Setting(
        super::options::PAD_TYPE.into(),
        super::options::next_pad_type(vm).into(),
    ));
}

/// The screen's name (`screens::open`).
pub const NAME: &str = "pad_presets";
/// The question's name, opened for the preset to apply.
pub const CONFIRM: &str = "pad_preset_confirm";

const APPLY: &str = "Apply preset";
/// The words on the button itself, which has no room for `APPLY` on one
/// line in a 4:3 window.
const APPLY_BUTTON: &str = "Apply";
const IN_USE: &str = "In use";
/// The Apply button's words, greyed and not pressable, while the page
/// shown is the preset in use with no edits (`PadPresets::active`).
const PRESET_ACTIVE: &str = "Preset active";
/// Its shorter words, where the page's five buttons leave it no more room.
const PRESET_ACTIVE_SHORT: &str = "Active";
/// The modified page's two buttons, and what Revert asks first.
const SAVE_CUSTOM: &str = "Save to a custom preset";
/// The button that saves a saved preset's edits not yet saved into it.
const SAVE_EDITS: &str = "Save";
/// The button beside Save that saves a custom preset's edits as a new
/// preset, and its shorter words.
pub(super) const SAVE_NEW: &str = "Save as new preset";
/// Its shorter words, longest first: the fit picks the longest that fits.
const SAVE_NEW_SHORTER: &str = "Save as new";
const SAVE_NEW_SHORT: &str = "Save new";
/// Its shortest, beside Save in a narrow window (800x600's five buttons).
const SAVE_NEW_SHORTEST: &str = "As new";
/// The tab's Save as new button.
const SAVE_NEW_BUTTON: &str = "BTN_SAVENEW";
/// `SAVE_CUSTOM` where its button, or the hints, are too narrow for it.
const SAVE_CUSTOM_SHORT: &str = "Save as preset";
/// The button that drops edits not yet saved, and the one on the
/// modified page that puts the preset the bindings came from back
/// (`Undo`), with what each asks first. `RESTORE_SHORT` is where the
/// preset's name does not fit the button.
pub(super) const DISCARD_BUTTON: &str = "Discard changes";
/// Its shorter words, where a row of five buttons leaves it too little room.
pub(super) const DISCARD_SHORT: &str = "Discard";
const RESTORE: &str = "Restore {preset}";
const RESTORE_SHORT: &str = "Restore preset";
/// Its shortest words, where even `RESTORE_SHORT` does not fit (a 4:3
/// window), as the words were cut to before.
const RESTORE_SHORTEST: &str = "Restore";
const ASK_DISCARD: &str = "Discard your changes to {preset}?";
const ASK_RESTORE: &str = "Restore {preset}? Your current bindings will be lost.";
/// The hint for a hold of the pad's Y, which does what the button does
/// (`pad_menu::Hold`).
pub(super) const HOLD_DISCARD: &str = "Hold: Discard changes";
const HOLD_RESTORE: &str = "Hold: Restore {preset}";
const HOLD_RESTORE_SHORT: &str = "Hold: Restore";
/// What Default on the Bindings tab asks first, and the question's word
/// (`Confirm`). Yes sets every binding of the preset shown to Default's,
/// as edits that wait for Save; with no preset matched, the bindings in
/// use are set back at once.
const ASK_DEFAULT: &str =
    "Set the bindings of {preset} back to Default's? Nothing is saved until you save it.";
const ASK_DEFAULT_IN_USE: &str = "Set your bindings back to Default's?";
pub const DEFAULT_WORD: &str = "default:";
/// The Layout tab's Default button, after Apply, as the Bindings tab has
/// it, and its words.
const DEFAULT_BUTTON: &str = "BTN_DEFAULT";
const DEFAULT_LABEL: &str = "Default";
/// The questions before the bindings are saved into the empty slot,
/// before a saved preset is deleted, and before one is saved over, where
/// `{preset}` is its name. The delete question names the preset by its
/// slot's number (`ASK_DELETE`), and by the name the player gave it too
/// (`ASK_DELETE_NAMED`, where `{name}` is that name).
const ASK_SAVE: &str = "Save as a new preset?";
const ASK_DELETE: &str = "Are you sure you want to delete custom preset #{number}?";
const ASK_DELETE_NAMED: &str =
    "Are you sure you want to delete custom preset #{number}, \"{name}\"?";
const ASK_OVERWRITE: &str = "Overwrite {preset}?";
const SAVE: &str = "Save current bindings here";
const DELETE: &str = "Delete preset";
/// Its shorter words, where a row of five buttons leaves it too little room.
const DELETE_SHORT: &str = "Delete";
/// The key that deletes a saved preset, as the game names it (`Screen::raw`).
const DELETE_KEY: &str = "Delete";
/// The key that renames a saved preset, as the Rename button does.
const RENAME_KEY: &str = "F2";
/// The button on a saved preset's page that opens the box that renames it
/// (`Rename`), and the box's title.
const RENAME_BUTTON: &str = "Rename";
const RENAME_TITLE: &str = "Rename preset";
/// The box that renames a saved preset (`screens::open`).
pub const RENAME: &str = "pad_preset_rename";
/// What a saved custom preset's page and an empty slot's page say.
const SAVED: &str = "Your saved controller bindings.";
const EMPTY: &str = "An empty slot. Save your current controller bindings here.";
/// What a modified page (`PadPresets::edited`: a built-in or saved preset
/// whose bindings in use, or edits not yet saved, differ from it) says in
/// place of its preset's description, until the bindings match a preset
/// again or another page shows.
pub const MODIFIED_DESC: &str = "You've changed this preset. Save it as a custom preset to keep this layout under its own name.";
/// What a saved custom preset's modified page says in its place: it may be
/// saved over (Save) or into another slot (Save as new).
pub const MODIFIED_CUSTOM_DESC: &str =
    "You've changed this preset. Save over this custom preset or as a new custom preset.";

/// What each preset of `PAD_PRESETS` is for, in its order: what is good
/// about it and what it gives up. `{rb}`, `{lt}` and `{rt}` are the names
/// the pad in use gives the right bumper and the triggers, and `{lb}` its
/// name for the chord modifier as a preset has it, the left bumper, on
/// the modified page too: a description says what the preset does as it
/// ships. `{set}` is Second set's chord as the preset ships it.
const DESCRIPTIONS: [&str; 2] = [
    "The recommended layout. Hold {lb} to block, and press {rt} while blocking for a perfect block. Press {lt} to throw your saber, or {lt} + {rt} for a kata. Tap {rb} to kick, and hold {rb} for the power wheel. Hold {set} to use action bar slots 5-8.",
    "For players who block with a trigger. Hold {lt} to block, and press {rt} while blocking for a perfect block. You can jump and roll while blocking. Press {lb} + {lt} to throw your saber, or {lb} + {rt} for a kata. {lb} is only the chord button.",
];

/// The buttons a description names, by their names in the settings: the
/// right bumper, the triggers, and the chord modifier as a preset has it.
const NAMED: [(&str, &str); 4] = [
    ("{rb}", "RightTrigger"),
    ("{lt}", "LeftTrigger2"),
    ("{rt}", "RightTrigger2"),
    ("{lb}", DEFAULT_MODIFIER),
];

/// A description's sentence of the action bar's second set, which the
/// modified page leaves out while Second set is unbound.
const SET_SENTENCE: &str = " Hold {set} to use action bar slots 5-8.";

/// Second set's chord as a preset has it, by default.
const DEFAULT_SET: &str = "LB+RightTrigger";

/// A description with the pad's names for the buttons it names, the chord
/// modifier's being `modifier` (its name in the settings), and Second
/// set's chords `set` (`set_named`; None while it is unbound).
fn named(words: &str, vm: &ViewModel, (modifier, set): (&str, Option<&str>)) -> String {
    let words = match set {
        Some(set) => words.replace("{set}", set),
        None => words.replace(SET_SENTENCE, ""),
    };
    NAMED.iter().fold(words, |words, (mark, button)| {
        let button = if *mark == "{lb}" { modifier } else { button };
        words.replace(mark, &button_name(vm, button))
    })
}

/// Second set's chords in `rows`, as the pad names their buttons ("LB +
/// RB", each of them where it has more than one: "LB + RB or LB + LT").
/// None while it is unbound.
fn set_named(rows: &[KeyRow], vm: &ViewModel) -> Option<String> {
    let set = (rows.iter()).find(|row| row.action == SECOND_SET && !row.also)?;
    // A chord waiting on an unbound chord modifier ("none+RightTrigger")
    // opens nothing, as the modifier's other chords, which the callouts
    // leave out: it read "With none + RB: Action bar slot 5" and "Hold
    // none + RB to use action bar slots 5-8".
    let chords: Vec<String> = (super::key_mapping::row_keys(set).into_iter())
        .filter(|key| *key != "none")
        .filter(|key| !key.starts_with(super::key_mapping::UNBOUND_MODIFIER_PREFIX))
        .map(|key| chord_named(key.strip_suffix(HOLD_SUFFIX).unwrap_or(key), vm))
        .collect();
    (!chords.is_empty()).then(|| chords.join(SET_CHORDS_OR))
}

/// A chord (`LB+RightTrigger`) as the pad names its buttons: "LB + RB".
fn chord_named(chord: &str, vm: &ViewModel) -> String {
    (chord.split('+'))
        .map(|part| {
            let part = if part == "LB" { DEFAULT_MODIFIER } else { part };
            button_name(vm, part)
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

/// The Default description as every page shows it, as it ships, whatever
/// `vm`'s bindings in use (`named`), for the probes.
pub fn described_for_probe(vm: &ViewModel) -> String {
    let set = chord_named(DEFAULT_SET, vm);
    named(DESCRIPTIONS[0], vm, (DEFAULT_MODIFIER, Some(set.as_str())))
}

/// Every description a page may show (`PadPresets::described`), each as
/// its preset ships, Second set's chords and all.
fn every_description(vm: &ViewModel) -> Vec<Vec<u8>> {
    let default_set = chord_named(DEFAULT_SET, vm);
    let mut every: Vec<Vec<u8>> =
        (DESCRIPTIONS
            .iter()
            .chain([&SAVED, &EMPTY, &MODIFIED_DESC, &MODIFIED_CUSTOM_DESC]))
        .map(|words| {
            strings::bytes(&named(
                words,
                vm,
                (DEFAULT_MODIFIER, Some(default_set.as_str())),
            ))
        })
        .collect();
    every.dedup();
    every
}

/// Short names for the actions on a callout, by their names in the
/// settings. An action without one shows the key mapping's own label.
const SHORT: [(&str, &str); 34] = [
    ("alt_attack", "Alt attack"),
    ("lock_on", "Lock on"),
    ("previous_interaction", "Previous interaction"),
    ("next_interaction", "Next interaction"),
    ("next_feat", "Next feat"),
    ("bar_1", "Slot 1"),
    ("bar_2", "Slot 2"),
    ("bar_3", "Slot 3"),
    ("bar_4", "Slot 4"),
    ("bar_5", "Slot 5"),
    ("bar_6", "Slot 6"),
    ("bar_7", "Slot 7"),
    ("bar_8", "Slot 8"),
    ("bar_9", "Slot 9"),
    ("bar_10", "Slot 10"),
    (SECOND_SET, SET_NAME),
    ("stealth", "Stealth"),
    ("block", "Block"),
    ("duel_alt_attack", "Throw, kata or feat"),
    ("holster", "Low ready or holster"),
    ("next_form", "Next form"),
    ("leader", "Switch leader"),
    ("follow", "Follow next"),
    ("follow_previous", "Follow previous"),
    ("ready", "Ready"),
    ("orbit", "Free look"),
    ("crouch", "Crouch"),
    ("swap_shoulder", "Swap shoulder"),
    ("leave_talk", "Leave conversation"),
    ("previous_power", "Previous power"),
    ("next_power", "Next power"),
    ("wheel_previous_interaction", "Previous interaction"),
    ("wheel_next_interaction", "Next interaction"),
    ("wheel_next_character", "Next character"),
];

/// The actions that only stand in for another on the same button for a
/// moment of their own (leaving a conversation on Crouch's button; the
/// answers to a join request, which the controller binds on Ready's and
/// Quick save's chords and the rows leave out). A callout leaves them out
/// where the button has another action to show.
const MOMENTS: [&str; 3] = ["leave_talk", "accept_call", "end_call"];

/// The button that opens the menu in play, which no preset binds, and what
/// its callout says.
const MENU_BUTTON: &str = "Start";
const MENU: &str = "Menu";
/// What the chord modifier's callout says under what the button does.
const MODIFIER: &str = "Chord modifier";

/// What the callouts name Second set (`key_mapping::SECOND_SET`), and how
/// they say its hold on the chord modifier: "With LB, keep held: Action
/// bar 5-8", as the second set's slots are used while it is held.
const SET_NAME: &str = "Action bar 5-8";
const KEEP_HELD: &str = "With {with}, keep held: {action}";
/// A face button's line for its slot of the second set: "With LB + RB:
/// Action bar slot 5", which the drawing may shorten ("LB+RB: Slot 5",
/// `pad_diagram::shorthand`).
const SET_LINE: &str = "With {set}: {action}";
/// Between Second set's chords in a face button's line, where it has more
/// than one.
const SET_CHORDS_OR: &str = " or ";

/// A pad binding taken apart: its button, whether the chord modifier is
/// held with it, and whether it is a hold.
struct Bound<'a> {
    button: &'a str,
    chorded: bool,
    held: bool,
}

impl<'a> Bound<'a> {
    /// The binding `key` names (`LB+DPadLeft:Hold`), if it names one that
    /// acts.
    fn of(key: &'a str) -> Option<Bound<'a>> {
        let (key, held) = match key.strip_suffix(HOLD_SUFFIX) {
            Some(clicked) => (clicked, true),
            None => (key, false),
        };
        let (modifier, button) = match key.split_once('+') {
            Some((modifier, button)) => (Some(modifier), button),
            None => (None, key),
        };
        // A slot of the second set (`SecondSet+South`) is on no button of the
        // ways a callout reads: its line is its own (`set_lines`).
        let button = if modifier == Some(SECOND_SET_NAME) {
            key
        } else {
            button
        };
        (!button.is_empty() && modifier != Some("none")).then_some(Bound {
            button,
            chorded: modifier.is_some(),
            held,
        })
    }
}

/// The actions whose first-layer chord also works with the chord modifier
/// held, each with whether it is its hold (`Some(true)`), its click
/// (`Some(false)`) or either (`None`) that does, as the game's
/// `pad::THROUGH_BLOCK` has them: the power wheel's hold, Kick's click, and
/// Lock-On and the interaction swaps either way.
const THROUGH_BLOCK: [(&str, Option<bool>); 5] = [
    ("wheel", Some(true)),
    ("kick", Some(false)),
    ("lock_on", None),
    ("previous_interaction", None),
    ("next_interaction", None),
];

/// How the setting of a mod's action begins (`modpad.<mod>.<input>`).
const MOD_PAD: &str = "modpad.";

/// The action that comes through the chord modifier on `slot` of `button`
/// in `rows` (`THROUGH_BLOCK`), while nothing is bound there: its name.
/// A hold of an action that comes through either way also gives way to a
/// click bound there. A mod's action on the modifier with `button` takes
/// both its click and its hold, as the game has a mod claim them. An
/// action only for a moment (`MOMENTS`: End call, Accept call, Leave)
/// takes nothing from it, as the game's `pad::MOMENT_ONLY` has it. None on
/// the modifier's own button, on a slot without the modifier, and on a
/// slot of the power wheel (`Slot::wheel`).
pub fn through(rows: &[KeyRow], button: &str, slot: Slot) -> Option<String> {
    let modifier = modifier(rows)?;
    let modded = rows.iter().any(|row| {
        row.action.starts_with(MOD_PAD)
            && Bound::of(&row.key).is_some_and(|bound| bound.button == button && bound.chorded)
    });
    if slot.wheel
        || !slot.chorded
        || modifier == button
        || modded
        || lasting(rows, button, true, slot.held)
    {
        return None;
    }
    let clicked_taken = lasting(rows, button, true, false);
    rows.iter()
        .filter(|row| {
            THROUGH_BLOCK.iter().any(|(action, kind)| {
                *action == row.action
                    && kind.is_none_or(|held| held == slot.held)
                    && !(kind.is_none() && slot.held && clicked_taken)
            })
        })
        .find(|row| {
            Bound::of(&row.key).is_some_and(|bound| {
                bound.button == button && !bound.chorded && bound.held == slot.held
            })
        })
        .map(|row| short(row).to_string())
}

/// Whether Block is the chord modifier's button alone in `rows`, so that
/// holding the modifier blocks.
fn blocks(rows: &[KeyRow]) -> bool {
    modifier(rows).is_some_and(|button| {
        rows.iter()
            .any(|row| row.action == "block" && row.key == button)
    })
}

/// What the callout names the action of `row`.
fn short(row: &KeyRow) -> &str {
    // Named as a gun's (`key_mapping::gun_rows`): that name as it is.
    if (super::key_mapping::GUN_NAMES.iter())
        .any(|(action, name)| *action == row.action && *name == row.label)
    {
        return &row.label;
    }
    SHORT
        .iter()
        .find(|(action, _)| *action == row.action)
        .map_or(row.label.as_str(), |(_, name)| name)
}

/// The saber throw, kata and ranged feat action, by its settings name.
const DUEL_ALT: &str = "duel_alt_attack";
/// What the callouts and the panel name it on a chord of the chord
/// modifier with the attack's own button, by what the chord makes with a
/// blade there (the game's `pad::PadMap::under_block_too` and
/// `kata_too`): under the block (Block on the modifier alone, as Default
/// has it) the block and the attack together, the perfect block, and
/// with the modifier only a chord button (LT Block) the alternate attack
/// and the attack together, the kata. With a gun it fires the ranged feat
/// (`key_mapping::GUN_NAMES`).
pub const UNDER_BLOCK_NAME: &str = "Perfect block";
pub const KATA_NAME: &str = "Kata";

/// Whether `key`, a binding in `rows`, is the chord modifier with the
/// attack's own button, clicked: `Some(true)` where Block is the modifier
/// alone (the perfect block), `Some(false)` where it is not (the kata),
/// None for any other binding.
pub fn under_block(rows: &[KeyRow], key: &str) -> Option<bool> {
    let modifier = modifier(rows)?;
    let (on, button) = key.split_once('+')?;
    let on_modifier = on == modifier || (on == "LB" && modifier == super::key_mapping::PAD_SHIFT);
    let attack = |row: &&KeyRow| row.action == "attack" && !row.also;
    // Any of the attack's buttons, and any of Block's (`KeyRow::more`).
    let keys = super::key_mapping::row_keys;
    let attacks = rows
        .iter()
        .find(attack)
        .is_some_and(|row| keys(row).contains(&button));
    (on_modifier && attacks).then(|| {
        rows.iter()
            .any(|row| row.action == "block" && !row.also && keys(row).contains(&modifier))
    })
}

/// What the callout names the action of `row` among `rows`: as `short`,
/// but the saber throw, kata and ranged feat action on the chord modifier
/// with the attack's button by what it makes there (`under_block`).
fn named_in<'a>(rows: &[KeyRow], row: &'a KeyRow) -> &'a str {
    let name = short(row);
    if row.action != DUEL_ALT || row.label == super::key_mapping::gun_name(row) {
        return name;
    }
    match under_block(rows, &row.key) {
        Some(true) => UNDER_BLOCK_NAME,
        Some(false) => KATA_NAME,
        None => name,
    }
}

/// What a callout names the action of `row`, for a row a callout always
/// shows: not the chord modifier's, and not an action that only stands in
/// for another for a moment (`MOMENTS`).
pub fn callout_name<'a>(rows: &[KeyRow], row: &'a KeyRow) -> Option<&'a str> {
    (!row.action.is_empty()
        && row.action != PAD_MODIFIER
        && !MOMENTS.contains(&row.action.as_str()))
    .then(|| named_in(rows, row))
}

/// Whether `rows` bind an action that lasts (not one of `MOMENTS`, nor one
/// of the power wheel's, `WHEEL_ONLY`) to `button` with the chord modifier
/// held or not (`chorded`), clicked or held.
fn lasting(rows: &[KeyRow], button: &str, chorded: bool, held: bool) -> bool {
    rows.iter()
        .filter(|row| !row.action.is_empty() && row.action != PAD_MODIFIER)
        .filter(|row| !MOMENTS.contains(&row.action.as_str()))
        .filter(|row| !in_wheel(row))
        .any(|row| {
            Bound::of(&row.key).is_some_and(|bound| {
                bound.button == button && bound.chorded == chorded && bound.held == held
            })
        })
}

/// Whether `row` is an action that acts only while the power wheel is open
/// (`WHEEL_ONLY`).
fn in_wheel(row: &KeyRow) -> bool {
    WHEEL_ONLY.contains(&row.action.as_str())
}

/// Whether `row` is an action that acts only while the seat watches
/// (`key_mapping::SPECTATING_ONLY`): a callout has a line of its own for
/// it (`spectating_lines`).
fn spectating(row: &KeyRow) -> bool {
    super::key_mapping::SPECTATING_ONLY.contains(&row.action.as_str())
}

/// The lines of `button`'s callout in `rows` for what it does while the
/// seat watches (`spectating`), each way it is pressed: "While spectating:
/// Follow next", "While spectating, with LB: ..." and the holds. Only where
/// it shares the slot with an action that acts while the seat plays a body
/// (the interaction swaps): alone there it is the slot's own line.
fn spectating_lines(rows: &[KeyRow], button: &str, vm: &ViewModel) -> Vec<String> {
    let with = modifier(rows).map_or_else(String::new, |button| button_name(vm, button));
    let words = super::key_mapping::SPECTATING_WORDS;
    let shared = |chorded: bool, held: bool| {
        rows.iter().any(|row| {
            !row.action.is_empty()
                && !spectating(row)
                && !MOMENTS.contains(&row.action.as_str())
                && !in_wheel(row)
                && Bound::of(&row.key).is_some_and(|bound| {
                    bound.button == button && bound.chorded == chorded && bound.held == held
                })
        })
    };
    [(false, false), (false, true), (true, false), (true, true)]
        .into_iter()
        .filter_map(|(chorded, held)| {
            let names: Vec<&str> = rows
                .iter()
                .filter(|row| spectating(row))
                .filter(|row| {
                    Bound::of(&row.key).is_some_and(|bound| {
                        bound.button == button && bound.chorded == chorded && bound.held == held
                    })
                })
                .filter(|_| shared(chorded, held))
                .map(short)
                .collect();
            let way = match (chorded, held) {
                (false, false) => String::new(),
                (false, true) => ", hold".to_string(),
                (true, false) => format!(", with {with}"),
                (true, true) => format!(", with {with}, hold"),
            };
            (!names.is_empty()).then(|| format!("{words}{way}: {}", names.join(" or ")))
        })
        .collect()
}

/// What `rows` bind to `button` as `slot` presses it: with the chord
/// modifier held or not, clicked or held, the actions' names, joined. On a
/// slot of the power wheel (`Slot::wheel`) only the wheel's own actions
/// (`WHEEL_ONLY`) count, and on any other only the rest.
fn bound(rows: &[KeyRow], button: &str, slot: Slot) -> Option<String> {
    let Slot {
        chorded,
        held,
        wheel,
    } = slot;
    let on: Vec<&KeyRow> = rows
        .iter()
        .filter(|row| !row.action.is_empty() && row.action != PAD_MODIFIER)
        .filter(|row| in_wheel(row) == wheel)
        .filter(|row| {
            Bound::of(&row.key).is_some_and(|bound| {
                bound.button == button && bound.chorded == chorded && bound.held == held
            })
        })
        .collect();
    // Following while watching, where it shares the slot with what acts
    // while playing, is on a line of its own (`spectating_lines`).
    let on: Vec<&KeyRow> =
        if (on.iter()).all(|row| spectating(row) || MOMENTS.contains(&row.action.as_str())) {
            on
        } else {
            on.into_iter().filter(|row| !spectating(row)).collect()
        };
    let lasting: Vec<&KeyRow> = on
        .iter()
        .copied()
        .filter(|row| !MOMENTS.contains(&row.action.as_str()))
        .collect();
    let shown = if lasting.is_empty() { on } else { lasting };
    (!shown.is_empty()).then(|| {
        shown
            .iter()
            .map(|row| named_in(rows, row))
            .collect::<Vec<_>>()
            .join(" or ")
    })
}

/// The button of the binding `key` (`LB+DPadLeft:Hold`), whose callout the
/// drawing has (`CALLOUT`), for the Layout tab showing an action
/// (`pad_menu::show`). None for a binding of no button.
pub fn callout_button(key: &str) -> Option<&str> {
    if key == "none" {
        return None;
    }
    Bound::of(key).map(|bound| bound.button)
}

/// The action `rows` bind to `slot` of `button`, by its settings' name,
/// as the panel's row shows it (`bound`): the chord modifier on its own
/// button, else the first of the actions there, one that lasts before one
/// for a moment. None for a slot of nothing.
fn slot_action(rows: &[KeyRow], button: &str, slot: Slot) -> Option<String> {
    if modifier(rows) == Some(button) && !slot.wheel {
        return Some(PAD_MODIFIER.to_string());
    }
    let on: Vec<&KeyRow> = (rows.iter())
        .filter(|row| !row.action.is_empty() && row.action != PAD_MODIFIER)
        .filter(|row| in_wheel(row) == slot.wheel)
        .filter(|row| {
            Bound::of(&row.key).is_some_and(|bound| {
                bound.button == button && bound.chorded == slot.chorded && bound.held == slot.held
            })
        })
        .collect();
    let lasting = on
        .iter()
        .find(|row| !MOMENTS.contains(&row.action.as_str()));
    lasting.or(on.first()).map(|row| row.action.clone())
}

/// Whether `button` (with the chord modifier, `chorded`, or not) is the
/// button of Use's own binding in `rows`, clicked: its hold does Security
/// while the target offers it (`key_mapping::SECURITY_HOLD`), where
/// nothing else is held there.
fn security_hold_on(rows: &[KeyRow], button: &str, chorded: bool) -> bool {
    let (by, _) = super::key_mapping::SECURITY_HOLD;
    rows.iter()
        .find(|row| row.action == by && !row.also)
        .and_then(|row| Bound::of(&row.key))
        .is_some_and(|bound| bound.button == button && bound.chorded == chorded && !bound.held)
}

/// Whether an action bound to `button` as `slot` presses it in `rows` acts
/// only on a long hold (`key_mapping::LONG_HOLD`).
fn long_slot(rows: &[KeyRow], button: &str, slot: Slot) -> bool {
    rows.iter()
        .filter(|row| super::key_mapping::long_hold(&row.action))
        .any(|row| {
            Bound::of(&row.key).is_some_and(|bound| {
                bound.button == button && bound.chorded == slot.chorded && bound.held == slot.held
            })
        })
}

/// The pad's name for the button `name` names in the settings.
fn button_name(vm: &ViewModel, name: &str) -> String {
    vm.pad_names
        .iter()
        .find(|(button, _)| button == name)
        .map_or_else(|| name.to_string(), |(_, shown)| shown.clone())
}

/// The chord modifier's button in `rows`, if one is bound.
fn modifier(rows: &[KeyRow]) -> Option<&str> {
    rows.iter()
        .find(|row| row.action == PAD_MODIFIER)
        .map(|row| row.key.as_str())
        .filter(|key| !key.is_empty() && !key.contains('+'))
}

/// The words of one button's callout in `rows`: what it does clicked and
/// held, alone and with the chord modifier, each None where nothing is
/// bound, and then what it does in the power wheel, each way it is pressed
/// (`Slot::wheel`), after the panel's name for that way ("In power
/// wheel", which the drawing may shorten, `pad_diagram::plan`).
fn words(rows: &[KeyRow], button: &str, vm: &ViewModel) -> [Option<String>; 8] {
    let with = modifier(rows).map_or_else(String::new, |button| button_name(vm, button));
    let on = |chorded, held| {
        let slot = Slot {
            chorded,
            held,
            wheel: false,
        };
        bound(rows, button, slot)
    };
    let click = on(false, false)
        .or_else(|| (button == MENU_BUTTON && on(false, true).is_none()).then(|| MENU.to_string()));
    // Use's button, where it has no hold of its own, holds Security on a
    // lock (`key_mapping::SECURITY_HOLD`).
    let context = |chorded: bool| {
        security_hold_on(rows, button, chorded)
            .then(|| super::key_mapping::SECURITY_HOLD_WORDS.to_string())
    };
    let hold = on(false, true)
        .or_else(|| context(false))
        .map(|action| format!("Hold: {action}"));
    let chord_click = on(true, false);
    let chord_hold = on(true, true).or_else(|| context(true));
    let [wheel_click, wheel_hold, wheel_chord, wheel_chord_hold] =
        [(false, false), (false, true), (true, false), (true, true)].map(|(chorded, held)| {
            let slot = Slot {
                chorded,
                held,
                wheel: true,
            };
            bound(rows, button, slot)
                .map(|action| format!("{}: {action}", slot_label(slot, (rows, button), vm, false)))
        });
    let (chord_click, chord_hold) = match (chord_click, chord_hold) {
        // The chord's hold says its chord too, so that it never reads as
        // a hold of the button alone.
        (Some(click), hold) => (
            Some(format!("With {with}: {click}")),
            hold.map(|action| chord_held(&with, &action)),
        ),
        (None, Some(hold)) => (None, Some(chord_held(&with, &hold))),
        (None, None) => (None, None),
    };
    // A long hold (`key_mapping::LONG_HOLD`, Quick load's) says so:
    // "With LB, hold (long): Quick load".
    let long = |chorded: bool, words: Option<String>| {
        let slot = Slot {
            chorded,
            held: true,
            wheel: false,
        };
        words.map(|words| {
            if long_slot(rows, button, slot) {
                super::key_mapping::long_words(&words)
            } else {
                words
            }
        })
    };
    let (hold, chord_hold) = (long(false, hold), long(true, chord_hold));
    [
        click,
        hold,
        chord_click,
        chord_hold,
        wheel_click,
        wheel_hold,
        wheel_chord,
        wheel_chord_hold,
    ]
}

/// A held chord's words on the chord modifier `with`: "With LB, hold:
/// Quick load", but Second set's "With LB, keep held: Action bar 5-8"
/// (`KEEP_HELD`).
fn chord_held(with: &str, action: &str) -> String {
    if action == SET_NAME {
        KEEP_HELD
            .replace("{with}", with)
            .replace("{action}", action)
    } else {
        format!("With {with}, hold: {action}")
    }
}

/// The lines of `button`'s callout in `rows` for the action bar's second
/// set: each action on `button` with Second set's chord held
/// (`SecondSet+South`), "With LB + RB: Action bar slot 5", its chord's
/// buttons as the pad names them, each of its chords where it has more
/// than one ("With LB + RB or LB + LT: Action bar slot 5"). None while
/// Second set is unbound.
fn set_lines(rows: &[KeyRow], button: &str, vm: &ViewModel) -> Vec<String> {
    let Some(named) = set_named(rows, vm) else {
        return Vec::new();
    };
    let key = format!("{SECOND_SET_NAME}+{button}");
    (rows.iter())
        .filter(|row| !row.action.is_empty() && row.key == key)
        .map(|row| {
            SET_LINE
                .replace("{set}", &named)
                .replace("{action}", &row.label)
        })
        .collect()
}

/// The callouts of the preset whose rows are `rows`, with what differs
/// from `default`'s in the presets' colour (`pad_diagram::preset_colour`).
/// What a button does in the power wheel (`Slot::wheel`) is on lines of
/// its own, as faint as those for the chord modifier, after them. A button
/// with nothing bound says so, faintly, so that every button has a callout
/// to edit it by.
pub fn callouts(rows: &[KeyRow], default: &[KeyRow], vm: &ViewModel) -> Vec<Callout> {
    changed_callouts(rows, rows, default, vm)
}

/// `callouts`, with what differs from `saved`'s, the preset's own as it is
/// saved, in the accent colour: a change the player made and has not
/// saved. It stands in place of the presets' colour.
pub fn changed_callouts(
    rows: &[KeyRow],
    saved: &[KeyRow],
    default: &[KeyRow],
    vm: &ViewModel,
) -> Vec<Callout> {
    crate::components::pad_diagram::SPOTS
        .iter()
        .map(|spot| {
            let shown = words(rows, spot.button, vm);
            let own = words(saved, spot.button, vm);
            let usual = words(default, spot.button, vm);
            let mut segments = (shown.iter().zip(&own).zip(&usual)).map(|((shown, own), usual)| {
                shown.as_ref().map(|words| {
                    let accent = Some(words) != own.as_ref();
                    Segment {
                        words: strings::bytes(words),
                        accent,
                        preset: !accent && Some(words) != usual.as_ref(),
                    }
                })
            });
            let alone: Vec<Segment> = segments.by_ref().take(2).flatten().collect();
            let mut chorded: Vec<Segment> = segments.by_ref().take(2).flatten().collect();
            let mut wheel: Vec<Segment> = segments.flatten().collect();
            // What it does while the seat watches, after the wheel's lines
            // and as faint as the chord modifier's (`pad_diagram::SPECTATING`).
            let own_lines = spectating_lines(saved, spot.button, vm);
            let usual_lines = spectating_lines(default, spot.button, vm);
            for words in spectating_lines(rows, spot.button, vm) {
                let accent = !own_lines.contains(&words);
                wheel.push(Segment {
                    preset: !accent && !usual_lines.contains(&words),
                    words: strings::bytes(&words),
                    accent,
                });
            }
            // The second set's slot, after the chord modifier's lines.
            let own_set = set_lines(saved, spot.button, vm);
            let usual_set = set_lines(default, spot.button, vm);
            for words in set_lines(rows, spot.button, vm) {
                let accent = !own_set.contains(&words);
                chorded.push(Segment {
                    preset: !accent && !usual_set.contains(&words),
                    words: strings::bytes(&words),
                    accent,
                });
            }
            let gun = gun_lines(spot.button, (rows, saved, default), vm);
            if modifier(rows) == Some(spot.button) {
                let accent = modifier(saved) != Some(spot.button);
                chorded.push(Segment {
                    words: strings::bytes(MODIFIER),
                    accent,
                    preset: !accent && modifier(default) != Some(spot.button),
                });
            }
            if alone.is_empty() && chorded.is_empty() && wheel.is_empty() {
                let accent = own.iter().any(Option::is_some);
                chorded.push(Segment {
                    words: strings::bytes(NONE),
                    accent,
                    preset: !accent && usual.iter().any(Option::is_some),
                });
            }
            Callout {
                button: spot.button.to_string(),
                alone,
                chorded,
                wheel,
                gun,
            }
        })
        .collect()
}

/// The lines of a button's callout that say what it does otherwise with a
/// gun equipped ("With guns: Aim", "With guns, hold: Reload"), one for each
/// way of pressing it (not the power wheel's) whose "With guns" binding
/// differs from its own, in `rows`, and is an action (a way another's
/// "With guns" binding leaves with nothing has no line); each in the
/// accent colour where it differs from `saved`'s, and the presets' where
/// from `default`'s.
fn gun_lines(
    button: &str,
    (rows, saved, default): (&[KeyRow], &[KeyRow], &[KeyRow]),
    vm: &ViewModel,
) -> Vec<Segment> {
    let lines = |rows: &[KeyRow]| {
        let own = words(rows, button, vm);
        // Whether the button does otherwise with a gun, by the actions as
        // they are named with any weapon; said as a gun's ("Pistol grip").
        let apart = words(&super::key_mapping::gun_rows_as(rows, false), button, vm);
        let gun = words(&super::key_mapping::gun_rows(rows), button, vm);
        let mut lines: [Option<String>; 4] = Default::default();
        for (at, line) in lines.iter_mut().enumerate() {
            // Or where its gun's name says what its own words do not: the
            // chord that blocks or makes the kata with a blade fires the
            // ranged feat with a gun ("With guns, LB: Ranged feat").
            let renamed = gun[at] != apart[at]
                && own[at].as_deref().is_some_and(|own| {
                    [UNDER_BLOCK_NAME, KATA_NAME]
                        .iter()
                        .any(|name| own.ends_with(name))
                });
            if let Some(words) = gun[at].as_deref()
                && (own[at] != apart[at] || renamed)
            {
                *line = Some(gun_line(at, words));
            }
        }
        lines
    };
    let (shown, own, usual) = (lines(rows), lines(saved), lines(default));
    (shown.iter().zip(&own).zip(&usual))
        .filter_map(|((shown, own), usual)| {
            let words = shown.as_ref()?;
            let accent = Some(words) != own.as_ref();
            Some(Segment {
                words: strings::bytes(words),
                accent,
                preset: !accent && Some(words) != usual.as_ref(),
            })
        })
        .collect()
}

/// A callout's line for what a button does with a gun pressed the `at`th
/// way of `words` (clicked, held, with the chord modifier, held with it):
/// `words` the way's own words with a gun ("Hold: Reload", "With LB:
/// Aim"). Each way is a line of its own with the whole prefix, which the
/// drawing never shortens (`pad_diagram::GUN_PREFIX`): "With guns:",
/// "With guns, hold:", "With guns, LB:" and "With guns, LB hold:".
fn gun_line(at: usize, words: &str) -> String {
    let guns = super::key_mapping::WITH_GUNS;
    match at {
        0 => format!("{guns}: {words}"),
        // "Hold: Reload" as "With guns, hold: Reload".
        1 => match words.strip_prefix("Hold") {
            Some(rest) => format!("{guns}, hold{rest}"),
            None => format!("{guns}, {words}"),
        },
        // "With LB: Aim" as "With guns, LB: Aim", and "With LB, hold: Aim"
        // as "With guns, LB hold: Aim".
        _ => {
            let words = words.strip_prefix("With ").unwrap_or(words);
            let words = words
                .replacen(", hold (long):", " long hold:", 1)
                .replacen(", hold:", " hold:", 1);
            format!("{guns}, {words}")
        }
    }
}

/// The rows of the mods' actions among the bindings in use
/// (`ViewModel::pad_keys`), each mod's under its heading. They follow the
/// game's own rows, from the first heading on.
pub fn mod_rows(vm: &ViewModel) -> &[KeyRow] {
    let own = vm
        .pad_keys
        .iter()
        .position(|row| row.action.is_empty())
        .unwrap_or(vm.pad_keys.len());
    &vm.pad_keys[own..]
}

/// A page of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// One of `PAD_PRESETS`, by its place.
    BuiltIn(usize),
    /// A custom preset the player saved, by its slot's number from 1.
    Saved(usize),
    /// A custom preset's slot with nothing saved in it, by its number.
    Empty(usize),
}

impl Page {
    /// The settings' name of the page's preset. An empty slot has the name
    /// its preset will have.
    pub fn name(self) -> String {
        match self {
            Page::BuiltIn(index) => PAD_PRESETS[index].0.to_string(),
            Page::Saved(number) | Page::Empty(number) => custom_name(number),
        }
    }

    /// The name the page is shown by. An empty slot's says that it is
    /// empty.
    fn title(self, vm: &ViewModel) -> String {
        match self {
            Page::BuiltIn(index) => builtin_title(vm, PAD_PRESETS[index].1),
            Page::Saved(number) => custom_title(vm, number),
            Page::Empty(number) => format!("{} {EMPTY_MARK}", slot_name(number)),
        }
    }
}

/// The screen's pages, always the same count: the built-in presets, then
/// the custom presets' slots (`PAD_CUSTOM_MAX`), each saved or empty.
fn pages(vm: &ViewModel) -> Vec<Page> {
    let slot = |number| {
        if custom_saved(vm, number) {
            Page::Saved(number)
        } else {
            Page::Empty(number)
        }
    };
    (0..PAD_PRESETS.len())
        .map(Page::BuiltIn)
        .chain((1..=PAD_CUSTOM_MAX).map(slot))
        .collect()
}

/// One way a button is pressed, which binds an action of its own: alone
/// or with the chord modifier held, and clicked or held. A slot of the
/// power wheel (`wheel`) is the same way pressed while the wheel is open.
/// It binds only the wheel's own actions (`WHEEL_ONLY`), as the others
/// bind only the rest, so an action of each may share the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub chorded: bool,
    pub held: bool,
    pub wheel: bool,
}

impl Slot {
    /// What the panel names it, where `{with}` is the chord modifier's
    /// name. A slot of the power wheel starts with `pad_diagram::IN_WHEEL`,
    /// or with `short` its shorter words.
    fn label(self, short: bool) -> String {
        let way = match (self.chorded, self.held) {
            (false, false) => "Tap",
            (false, true) => "Hold",
            (true, false) => "With {with}",
            (true, true) => "With {with}, hold",
        };
        if !self.wheel {
            return way.to_string();
        }
        let wheel = if short { IN_WHEEL_SHORT } else { IN_WHEEL };
        match way {
            "Tap" => wheel.to_string(),
            _ => format!("{wheel}, {}", way.to_lowercase()),
        }
    }
}

/// The slots of `button` in `rows`, in the panel's order. The chord
/// modifier's button only is the modifier. The button that opens the menu
/// binds nothing alone. No button has a slot with the modifier while the
/// modifier is unbound. After them come the power wheel's slots
/// (`Slot::wheel`): its tap on every button that binds a tap, the chord
/// modifier's too, so that LB may step the wheel, and any other way only
/// where one of the wheel's actions is bound that way.
pub fn slots(rows: &[KeyRow], button: &str) -> Vec<Slot> {
    let modifier = modifier(rows);
    let ways = [(false, false), (false, true), (true, false), (true, true)];
    let own: Vec<Slot> = if modifier == Some(button) {
        vec![Slot {
            chorded: false,
            held: false,
            wheel: false,
        }]
    } else {
        ways.into_iter()
            .filter(|(chorded, _)| {
                if *chorded {
                    modifier.is_some()
                } else {
                    button != MENU_BUTTON
                }
            })
            .map(|(chorded, held)| Slot {
                chorded,
                held,
                wheel: false,
            })
            .collect()
    };
    let tapped = own.iter().any(|slot| !slot.chorded && !slot.held);
    let wheel = ways
        .into_iter()
        .map(|(chorded, held)| Slot {
            chorded,
            held,
            wheel: true,
        })
        .filter(|slot| {
            let tap = !slot.chorded && !slot.held;
            let bound_here = bound(rows, button, *slot).is_some()
                && (!slot.chorded || modifier.is_some_and(|modifier| modifier != button));
            (tap && tapped) || bound_here
        });
    own.into_iter().chain(wheel).collect()
}

/// The binding `slot` of `button` is in `rows`, as the rows name it
/// (`LB+DPadLeft:Hold`). None for a slot with the modifier while the
/// modifier is unbound.
pub fn binding(rows: &[KeyRow], button: &str, slot: Slot) -> Option<String> {
    let with = if slot.chorded {
        let modifier = modifier(rows)?;
        // The default modifier is written as LB in a chord.
        let named = if modifier == DEFAULT_MODIFIER {
            "LB"
        } else {
            modifier
        };
        format!("{named}+")
    } else {
        String::new()
    };
    let held = if slot.held { HOLD_SUFFIX } else { "" };
    Some(format!("{with}{button}{held}"))
}

/// The settings' name of the default chord modifier's button.
const DEFAULT_MODIFIER: &str = "LeftTrigger";

/// A row of the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// In the "With guns" view (`ViewModel::gun_view`), the slot with a
    /// gun as it is with any weapon: its "With guns" bindings cleared
    /// (`key_mapping::SAME_AS_ALL`).
    Same,
    /// Nothing bound to the slot.
    None,
    /// A heading of the Bindings list: a section's, or a mod's name.
    Heading(String),
    /// An action, by its row.
    Action(usize),
}

/// The picker's rows for `slot`: None first, and then the Bindings list's
/// own lines (`key_mapping::sectioned`), so the two have the same headings
/// in the same order: each section's heading and its actions, the actions
/// the table names nowhere under Other, and each mod's actions under the
/// mod's name. A heading with no action to pick is left out. Only a button
/// clicked alone can be the chord modifier. A slot of the power wheel
/// (`Slot::wheel`) has only the wheel's own actions (`WHEEL_ONLY`), under
/// their heading, and every other slot all but those.
///
/// Second set (`key_mapping::SECOND_SET`) is offered only on a slot held
/// with the chord modifier (`set_slot`), and the second set's own slots
/// (`SET_SLOTS`) on none: the Bindings list binds those, and they follow
/// Second set wherever it goes.
pub fn picks(rows: &[KeyRow], slot: Slot) -> Vec<Pick> {
    let plain = !slot.chorded && !slot.held && !slot.wheel;
    let mut picks = vec![Pick::None];
    let mut heading = None;
    for line in sectioned(rows) {
        match line {
            Line::Heading(words) => heading = Some(words),
            Line::Binding(row)
                if (plain || row.action != PAD_MODIFIER) && in_wheel(row) == slot.wheel
                    // A long hold only on a hold (`key_mapping::LONG_HOLD`).
                    && (slot.held || !super::key_mapping::long_hold(&row.action))
                    && (row.action != SECOND_SET || set_slot(slot))
                    && !SET_SLOTS.contains(&row.action.as_str()) =>
            {
                let Some(at) = rows.iter().position(|own| std::ptr::eq(own, row)) else {
                    continue;
                };
                if let Some(words) = heading.take() {
                    picks.push(Pick::Heading(words.to_string()));
                }
                picks.push(Pick::Action(at));
            }
            _ => {}
        }
    }
    picks
}

/// `picks` for `slot` of `button` (its name in the settings): never
/// Second set on a face button (`SET_FACES`), as its slots are on A, B, X
/// and Y with it held: held on one of them, that one's slot could never be
/// pressed ("LB+A: Slot 5").
pub fn picks_on(rows: &[KeyRow], button: &str, slot: Slot) -> Vec<Pick> {
    let mut picks = picks(rows, slot);
    if SET_FACES.contains(&button) {
        picks.retain(|pick| !matches!(pick, Pick::Action(at) if rows[*at].action == SECOND_SET));
    }
    picks
}

/// The action bar's second set's slots, bound to a face button with
/// Second set's chord held (`SecondSet+South`), which the picker does not
/// offer (`picks`).
const SET_SLOTS: [&str; 4] = ["bar_5", "bar_6", "bar_7", "bar_8"];

/// The face buttons, by their names in the settings, which the second
/// set's slots are on with Second set held: the picker never offers
/// Second set on one of them (`picks_on`).
pub const SET_FACES: [&str; 4] = ["South", "East", "West", "North"];

/// Whether the picker offers Second set on `slot`: a button held with the
/// chord modifier ("With LB, hold"), as Second set is kept held while its
/// slots are pressed. A tap, a hold alone, a tap with the modifier or a
/// slot of the power wheel is none.
pub fn set_slot(slot: Slot) -> bool {
    slot.chorded && slot.held && !slot.wheel
}

/// What the screen is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Edit {
    /// Showing a preset.
    Browse,
    /// The panel of a button is open, with a row for each of its slots.
    Panel { button: String },
    /// The picker is open for a slot of a button.
    Picker { button: String, slot: Slot },
}

/// What the callouts' buttons' tags start with, before the button's name
/// in the settings (`BTN_PAD_South`).
pub const CALLOUT: &str = "BTN_PAD_";
/// The panel's controls: its heading, the list of a button's slots, the
/// picker's list of actions, and the picker's words under it.
pub const BOX: &str = "LBL_EDIT_BOX";
pub const HEAD: &str = "LST_EDIT_HEAD";
pub const SLOTS: &str = "LST_EDIT";
pub const PICKS: &str = "LST_PICK";
pub const NOTE: &str = "LST_EDIT_NOTE";
/// Layout pixels: between the panel's edge and its controls, and between
/// the panel and the button it is for.
pub const PANEL_EDGE: i32 = 8;
/// The room over and under the picker's section filter's box, all told.
/// The box stands in from the panel's sides as its rows do, its right
/// edge in line with their scroll bar's, so its dropdown covers that.
const FILTER_ROOM: i32 = 12;
const FILTER_INSET: i32 = 0;
/// How many of the picker's rows show at once: at least these, and as
/// many more as the room by its callout holds, up to the most.
const PICK_ROWS: i32 = 5;
const PICK_ROWS_MOST: i32 = 14;
/// The room the picker's scroll bar takes from its rows.
const SCROLL_ROOM: i32 = 16;
/// A picker row's action, what it shows at its right and its button's
/// picture (`PadPresets::pick_words`).
type PickWords = (Vec<u8>, Vec<u8>, Option<String>);
/// The room a picker row keeps at its right end after what it shows
/// there (the painter's `ROW_END`), in layout pixels.
const PICK_END: f32 = 8.0;
const PANEL_GAP: i32 = 10;
/// The room between the picker's last row and its words under them, which
/// a soft rule divides (`pick_rule`): its line in the middle, as thick as
/// two pixels at 1080 lines (the layout's 600), in the colour of the
/// interface's lines, faded, so that it reads as no heading's rule
/// yet still shows: one faint pixel was lost on the dark panel.
const PICK_RULE_ROOM: i32 = 4;
const PICK_RULE_THICK: f32 = 2.0 * 600.0 / 1080.0;
const PICK_RULE_ALPHA: f32 = 0.6;
/// Layout pixels the picker keeps clear of its leader's dot at the button,
/// lit and thicker while the picker is open (`picker_place`).
const LEADER_CLEAR: f32 = 5.0;
/// Layout pixels the picker narrows by at a time, from as wide as its rows
/// need toward the panel's width, until it has a place (`fit_drawn`).
const WIDTH_STEP: i32 = 8;
/// Layout pixels the preset's name keeps clear at its ends, and the most
/// its label widens by for a long name (`fit_drawn`): to the room between
/// the box's left edge and In use, with the triggers' prompts beside the
/// arrows.
const NAME_ROOM: i32 = 8;
const NAME_GROW: i32 = 160;

const NONE: &str = "None";
const CURRENT: &str = "Current";
const EDIT_HINT: &str = "Edit";
const CHANGE_HINT: &str = "Change";
const BIND_HINT: &str = "Bind";
/// The picker's words while nothing is asked about, where `{binding}` is
/// the slot's buttons.
const CHOOSE: &str = "Choose what {binding} does.";
/// What the picker adds for a slot that an action comes through
/// (`through`), where `{action}` is that action's name in lower case. It
/// shows while the picker's cursor is on an action, not on None, which
/// replaces nothing, and only while Block is the chord modifier's button
/// (`blocks`).
const REPLACES_THROUGH: &str = "Anything chosen here replaces the {action} while blocking.";
/// What the picker of a slot of the power wheel (`Slot::wheel`) says after
/// what it is for: when what is chosen there works. It names no button, so
/// it holds whatever opens the wheel.
const WHEEL_HINT: &str = "These only work while the power wheel is open.";
/// How the picker's question is agreed to, where `{action}` is the action
/// chosen.
const AGAIN: &str = "Select {action} again";
/// The panel's words under its rows about a button's colour
/// (`panel_note`), where `{was}` and `{default}` are what the preset as
/// saved and Default have on the first of its ways that differs, or
/// `NOTHING`.
/// The panel's words for a button with changes not yet saved, each way
/// that has one in `UNSAVED_WAY` (`listed`), and for one whose preset binds
/// it otherwise than Default, each way in `DEFAULT_WAY`.
const UNSAVED_NOTE: &str = "Unsaved change to {ways}. Save to keep it.";
const UNSAVED_NOTES: &str = "Unsaved changes to {ways}. Save to keep them.";
const UNSAVED_WAY: &str = "{way} (was: {was})";
const DEFAULT_NOTE: &str = "Different from Default: {ways}.";
const DEFAULT_WAY: &str = "{way} (Default: {default})";

/// `items` as a list in words: "A", "A and B", "A, B and C".
fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
const NOTHING: &str = "nothing";
/// What the picker says first in the "With guns" view: what the slot does
/// with a gun now and in Default (`gun_does`).
const GUN_NOTE: &str = "{guns}: {now}. Default: {default}.";

/// What `button` pressed as `slot` does with a gun in `rows`, as their
/// "With guns" bindings (`key_mapping::gun_rows`): the action's name,
/// "nothing", or "same as all weapons" where it does as with any weapon.
fn gun_does(rows: &[KeyRow], button: &str, slot: Slot) -> String {
    let own = super::key_mapping::gun_rows(rows);
    let gun = bound(rows, button, slot);
    if gun == bound(&own, button, slot) {
        return SAME_AS_ALL.to_lowercase();
    }
    gun.unwrap_or_else(|| NOTHING.to_string())
}

pub struct PadPresets {
    /// Which of `pages` is shown.
    shown: usize,
    /// The control the focus is put on next (`focus_to`): Apply after a
    /// step by a key, wherever the pointer had left it, and after a press
    /// of Delete, which may be gone when its question closes. A button's
    /// callout after its panel closes.
    focus_next: Option<String>,
    /// The control with the focus.
    focus: Option<String>,
    edit: Edit,
    /// The callouts of the page shown and the slots of the button being
    /// edited, as of this frame's view (`window`). The layout is shaped
    /// for them (`fit_drawn`).
    callouts: Vec<Callout>,
    slots: Vec<Slot>,
    /// The layout is to be shaped again (`reshapes`).
    reshape: bool,
    /// The row the open list's cursor is to be put on (`cursor_to`).
    cursor: Option<usize>,
    /// The picker's row the cursor is on (`select`).
    picked: usize,
    /// The panel's row the cursor is on (`select`).
    slot_at: usize,
    /// The action the picker is asking about, and whose its slot is
    /// (`key_mapping::agreed`).
    clash: Option<(String, Vec<KeyRow>)>,
    /// The panel's box, for the drawing (`pad_diagram::Shown::panel`).
    panel: Option<[i32; 7]>,
    /// The note about where edits were saved, and the seconds it still
    /// shows.
    note: (String, f32),
    /// Whether the bindings are unsaved, as of this frame's view.
    unsaved: bool,
    /// Whether the page shown is the modified one (`working`) or has edits
    /// not yet saved (`pending`), as of this frame's view. Either page has
    /// Save and Revert for its buttons.
    modified: bool,
    /// The page shown is the preset in use as it is (`active`): its Apply
    /// says Preset active, and is wider.
    active: bool,
    /// The page shown is a saved preset's (`Page::Saved`): it has Delete,
    /// and Rename while it has no edits.
    saved_page: bool,
    /// Whether the page shown was the modified one (`working`) last frame.
    working: bool,
    /// The edits not yet saved as of last frame's view, by the preset
    /// edited, and the custom presets then (`ViewModel::pad_customs`):
    /// once the edits are gone, the slot they were saved into is the
    /// one that changed.
    pending_was: Option<String>,
    customs_was: Vec<Vec<KeyRow>>,
    /// The step to another page (to the next, `true`) asked about while the
    /// edits are not yet saved. It is taken once they are saved or dropped,
    /// and forgotten at the screen's next input, as the question was
    /// cancelled then.
    step_after: Option<bool>,
    /// What leaving the menu asks, as of this frame's view, after the
    /// bindings saved nowhere (`pad_unsaved::leaving`), and the page of the
    /// preset saved but not applied that it asks about.
    ask: Option<(Intent, Option<usize>)>,
    /// The picker's words under its list, or the panel's under its rows, a
    /// line each, as of this frame's view. The panel is made tall enough
    /// for all of them (`fit_drawn`).
    noted: Vec<Vec<u8>>,
    /// Those of `noted` with a button's picture in them, with their
    /// pictures. Such a line is drawn on one line, never wrapped, so the
    /// panel is wide enough for it (`fit_drawn`).
    noted_pictured: Vec<(Vec<u8>, Vec<String>)>,
    /// Whether the panel names the power wheel's slots in their shorter
    /// words (`Slot::label`): where the longer ones would not fit its rows
    /// beside what each does (`fit_drawn`).
    short_rows: bool,
    /// Whether the picker leaves out "Current" (`CURRENT`): where a row of
    /// its would not fit its list with it (a small window). The row the slot
    /// has keeps its own colour, which marks it too (`fit_drawn`).
    short_picks: bool,
    /// The picker's section filter (`section_filter`).
    filter: super::section_filter::Filter,
    /// The preset pager's side last stepped, lit for a moment.
    pressed: super::section_filter::Pressed,
    /// Y went down while the picker was open: its letting go there is a
    /// tap for the picker's filter (`raw`), and not one held on the page.
    y_in_picker: bool,
    /// A hold of the pad's Y, which drops the page's edits or restores
    /// its preset (`Undo`), and what it would undo, as of this frame's
    /// view.
    hold: super::pad_menu::Hold,
    undo: Option<Undo>,
    /// How many sections the picker has, and their names, as of this
    /// frame's view.
    section_count: usize,
    section_names: Vec<String>,
    /// The filter's words for each section, as its box has room for them
    /// (`section_filter::labels`).
    filter_labels: Vec<Vec<u8>>,
    /// The dropdown's words, cut to its rows (`section_filter::drop_labels`).
    drop_labels: Vec<Vec<u8>>,
    /// The panel's rows of the power wheel in their longer words, each as
    /// its name and what it does, as of this frame's view: what decides
    /// `short_rows`.
    wheel_words: Vec<(Vec<u8>, Vec<u8>)>,
    /// The panel's rows in their shorter words, each as its name and what
    /// it does, as of this frame's view: the panel is wide enough for the
    /// widest (`fit_drawn`).
    short_words: Vec<(Vec<u8>, Vec<u8>)>,
    /// The picker's rows, each as its action, what it shows at its right
    /// ("Current", or where the action is bound now) and its button's
    /// picture, as of this frame's view: what decides `short_picks`.
    pick_words: Vec<PickWords>,
    /// The picker's switch to the "With guns" bindings, in its heading
    /// (`key_mapping::GunSwitch`).
    gun: super::key_mapping::GunSwitch,
    /// The picker's heading leaves out the button's name, so that its
    /// switch fits beside it (`fit_drawn`, a small window).
    short_head: bool,
    /// The picker's rows' names cut short, where a row's name and what it
    /// shows at its right do not fit even the widest picker that has a
    /// place (a small window): `None` for a row that fits (`fit_drawn`).
    pick_cut: Vec<Option<Vec<u8>>>,
    /// Where each callout's button stands (`fit_drawn`), for Left and
    /// Right among them (`beside_callout`).
    callout_rects: Vec<(String, Rect)>,
    /// Every description a page may show, as of this frame's view (the
    /// built-in presets', a saved one's and an empty slot's). The
    /// description has the room of the tallest, whichever page shows, so
    /// that the drawing stands at one height on every page (`fit_drawn`).
    described: Vec<Vec<u8>>,
    /// The description the page shows, as of this frame's view.
    shown_description: Vec<u8>,
    /// The kind of pad drawn (`icons::Kind::key`), as of this frame's view.
    kind: String,
    /// The preset whose page shows, as of this frame's view (empty on an
    /// empty slot's), and as last told to the game (`PAD_PAGE`), which the
    /// Bindings tab shows too.
    page_name: String,
    page_told: Option<String>,
    /// Whether Save as new shows (`save_new`), as of this frame's view: the
    /// buttons stand otherwise then (`fit_drawn`).
    save_new_shown: bool,
    /// The buttons of the row after Back and their widths, as last placed
    /// (`Foot::wanted`).
    foot: Vec<FootWidth>,
    /// The same buttons with their weights and shortest words, as the row
    /// is fitted at the size it is drawn (`fit_foot`).
    foot_fit: Vec<FootFit>,
    /// A save's note and the light of Save (`SavedNote`).
    saved_note: SavedNote,
    /// The page's name as it shows, as of this frame's view. A long one (a
    /// name the player gave a preset) widens its label (`fit_drawn`).
    titled: Vec<u8>,
}

impl PadPresets {
    /// Opened on the preset in use. While the bindings match none, that
    /// is the preset they come from (`ViewModel::pad_base`), whose page
    /// shows them, or the first where none is named. Edits not yet saved
    /// open their own preset's page, as after a switch of tabs.
    pub fn new(vm: &ViewModel) -> PadPresets {
        // The page the tab showed before in this visit, which the Bindings
        // tab shows too (`PAD_PAGE`).
        let open = opening_page(vm);
        let mut screen = PadPresets {
            shown: pages(vm).iter().position(|page| *page == open).unwrap_or(0),
            focus_next: None,
            focus: None,
            edit: Edit::Browse,
            callouts: Vec::new(),
            slots: Vec::new(),
            reshape: false,
            cursor: None,
            picked: 0,
            slot_at: 0,
            clash: None,
            panel: None,
            note: (String::new(), 0.0),
            unsaved: vm.pad_unsaved,
            modified: false,
            active: false,
            saved_page: false,
            working: false,
            pending_was: vm.pad_pending.as_ref().map(|(edited, _)| edited.clone()),
            customs_was: vm.pad_customs.clone(),
            step_after: None,
            ask: None,
            noted: Vec::new(),
            noted_pictured: Vec::new(),
            short_rows: false,
            short_picks: false,
            filter: super::section_filter::Filter::default(),
            pressed: super::section_filter::Pressed::default(),
            y_in_picker: false,
            hold: super::pad_menu::Hold::default(),
            undo: None,
            section_count: 0,
            section_names: Vec::new(),
            filter_labels: Vec::new(),
            drop_labels: Vec::new(),
            wheel_words: Vec::new(),
            short_words: Vec::new(),
            pick_words: Vec::new(),
            gun: super::key_mapping::GunSwitch::new(vm),
            short_head: false,
            pick_cut: Vec::new(),
            callout_rects: Vec::new(),
            described: Vec::new(),
            shown_description: Vec::new(),
            kind: vm.pad_kind.clone(),
            page_name: String::new(),
            page_told: None,
            save_new_shown: false,
            foot: Vec::new(),
            foot_fit: Vec::new(),
            saved_note: SavedNote::new(vm),
            titled: Vec::new(),
        };
        screen.callouts = screen.drawn(vm);
        screen
    }

    /// The Layout tab showing an action from the Bindings tab
    /// (`pad_menu::show`): `show` as `next_feat:RightThumb`, the focus on
    /// that button's callout, which lights as the focus does. By its name
    /// alone, as it opens by itself.
    pub fn showing(vm: &ViewModel, show: Option<&str>) -> PadPresets {
        let mut screen = PadPresets::new(vm);
        if let Some((_, button)) = show.and_then(|show| show.split_once(':')) {
            screen.focus_next = Some(format!("{CALLOUT}{button}"));
        }
        screen
    }

    /// The action the Bindings tab shows for the row `index` of the open
    /// panel or picker (`pad_menu::show`): the panel's slot's action
    /// (`slot_action`), or the picker's action, in the view shown. None on
    /// a slot of nothing, a heading or None.
    fn bindings_target(&self, index: usize, vm: &ViewModel) -> Option<String> {
        match &self.edit {
            Edit::Browse => None,
            Edit::Panel { button } => {
                let (rows, _) = self.rows(vm);
                let slot = *slots(&rows, button).get(index)?;
                slot_action(&rows, button, slot)
            }
            Edit::Picker { slot, .. } => {
                let (rows, _) = self.picking_rows(vm);
                match self.picks_of(&rows, *slot, vm).get(index)? {
                    Pick::Action(at) => Some(rows.get(*at)?.action.clone()),
                    _ => None,
                }
            }
        }
    }

    /// The open list's row the cursor is on: the panel's or the picker's.
    fn open_row(&self) -> usize {
        match self.edit {
            Edit::Picker { .. } => self.picked,
            _ => self.slot_at,
        }
    }

    /// The Bindings tab showing the action of the open list's row `index`
    /// (`bindings_target`), where it has one.
    fn show_in_bindings(&self, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let Some(action) = self.bindings_target(index, vm) else {
            return false;
        };
        out.extend(super::pad_menu::show(super::pad_menu::BINDINGS, &action));
        true
    }

    /// The action RB shows on the Bindings tab (`tab_carry`): the open
    /// list's row's (`bindings_target`), or on the page the focused
    /// callout's button's first slot's. None where there is none.
    fn carry_target(&self, vm: &ViewModel) -> Option<String> {
        if self.edit != Edit::Browse {
            return self.bindings_target(self.open_row(), vm);
        }
        let button = self.focus.as_deref()?.strip_prefix(CALLOUT)?;
        let (rows, _) = self.rows(vm);
        (slots(&rows, button).into_iter()).find_map(|slot| slot_action(&rows, button, slot))
    }

    /// The page shown.
    pub fn page(&self, vm: &ViewModel) -> Page {
        let pages = pages(vm);
        pages[self.shown.min(pages.len() - 1)]
    }

    /// Steps to the next page (`on`) or the one before, round the ends.
    fn step(&mut self, on: bool, vm: &ViewModel) {
        let count = pages(vm).len();
        let shown = self.shown.min(count - 1);
        self.shown = (shown + if on { 1 } else { count - 1 }) % count;
        // The pager's side that stepped lights for a moment.
        self.pressed.start(on);
    }

    /// The rows of the page shown, and its own preset's as saved, each with
    /// the rows of the mods' actions after them. A mod's binding belongs
    /// to no preset, so every page has the mods' bindings in use. With
    /// them a mod's action is named on the callout of its button, and a
    /// binding picked here that a mod's action has is asked about and
    /// swapped as the Bindings list does it. An empty slot has no rows of
    /// mods, as it shows no callouts.
    fn rows(&self, vm: &ViewModel) -> (Vec<KeyRow>, Vec<KeyRow>) {
        let (rows, default) = self.page_rows(vm);
        let mods: &[KeyRow] = if matches!(self.page(vm), Page::Empty(_)) {
            &[]
        } else {
            mod_rows(vm)
        };
        // What the page's own preset holds: the modified page and a page
        // with edits not yet saved mark what differs from it as the
        // player's own change (`callouts`). An empty slot holds nothing.
        let saved = if matches!(self.page(vm), Page::Empty(_)) {
            default
        } else {
            self.stored_rows(vm)
        };
        // An action on several buttons stands on each (`spread`).
        let with = |rows: &[KeyRow]| -> Vec<KeyRow> {
            super::key_mapping::spread(&rows.iter().chain(mods).cloned().collect::<Vec<_>>())
        };
        (with(rows), with(saved))
    }

    /// Default's rows, with the mods' after them, as `rows` gives the
    /// page's: each action on every one of its buttons (`spread`), so that
    /// a button Default has beside an action's own (LB and LT stepping the
    /// power wheel) matches the page's and is not drawn as differing.
    fn default_rows(&self, vm: &ViewModel) -> Vec<KeyRow> {
        let (_, default) = self.page_rows(vm);
        super::key_mapping::spread(
            &default
                .iter()
                .chain(mod_rows(vm))
                .cloned()
                .collect::<Vec<_>>(),
        )
    }

    /// `rows` as the picker picks among them: in the "With guns" view, as
    /// their "With guns" bindings (`key_mapping::gun_rows`).
    fn picking_rows(&self, vm: &ViewModel) -> (Vec<KeyRow>, Vec<KeyRow>) {
        let (rows, saved) = self.rows(vm);
        if self.gun_picking(vm) {
            return (
                super::key_mapping::gun_rows(&rows),
                super::key_mapping::gun_rows(&saved),
            );
        }
        (rows, saved)
    }

    /// Whether the picker is open in the "With guns" view
    /// (`ViewModel::gun_view`): it picks what the slot does with a gun.
    fn gun_picking(&self, vm: &ViewModel) -> bool {
        vm.gun_view && matches!(self.edit, Edit::Picker { .. })
    }

    /// The picker's rows (`picks`), with `Pick::Same` in place of
    /// `Pick::None` in the "With guns" view: a "With guns" binding is
    /// never none, and clearing it is as with any weapon.
    fn picks_of(&self, rows: &[KeyRow], slot: Slot, vm: &ViewModel) -> Vec<Pick> {
        let mut picks = match &self.edit {
            Edit::Picker { button, .. } => picks_on(rows, button, slot),
            _ => picks(rows, slot),
        };
        if self.gun_picking(vm) {
            for pick in &mut picks {
                if *pick == Pick::None {
                    *pick = Pick::Same;
                }
            }
        }
        picks
    }

    /// The rows of the page shown, and the default preset's, of the
    /// game's own actions. An empty slot has the bindings in use, which
    /// it would save, without the mods' rows that follow them. Its
    /// drawing shows none of them (`drawn`).
    fn page_rows<'a>(&self, vm: &'a ViewModel) -> (&'a [KeyRow], &'a [KeyRow]) {
        let default = vm.pad_presets.first().map_or(&[][..], |(_, rows)| rows);
        let own = || {
            let own = vm
                .pad_keys
                .iter()
                .position(|row| row.action.is_empty())
                .unwrap_or(vm.pad_keys.len());
            &vm.pad_keys[..own]
        };
        if let Some(pending) = self.pending(vm) {
            return (pending, default);
        }
        let rows = match self.page(vm) {
            // The bindings in use, which the Bindings list changed.
            _ if self.working(vm) => own(),
            Page::Empty(_) => own(),
            _ => self.stored_rows(vm),
        };
        (rows, default)
    }

    /// The rows the page's own preset holds. An empty slot holds none.
    fn stored_rows<'a>(&self, vm: &'a ViewModel) -> &'a [KeyRow] {
        match self.page(vm) {
            Page::BuiltIn(index) => vm.pad_presets.get(index).map_or(&[][..], |(_, rows)| rows),
            Page::Saved(number) => vm
                .pad_customs
                .get(number - 1)
                .map_or(&[][..], Vec::as_slice),
            Page::Empty(_) => &[],
        }
    }

    /// The callouts the drawing shows: the page's bindings, and on an
    /// empty slot none, so that its bare, faint drawing reads as empty.
    fn drawn(&self, vm: &ViewModel) -> Vec<Callout> {
        if matches!(self.page(vm), Page::Empty(_)) {
            return Vec::new();
        }
        let (rows, saved) = self.rows(vm);
        let default = self.default_rows(vm);
        changed_callouts(&rows, &saved, &default, vm)
    }

    /// The page's description: its preset's, a built-in one's as it ships
    /// (LB, L1, and Second set's chord), and on a modified page
    /// (`edited`) the words that say it changed (`MODIFIED_DESC`): the
    /// drawing shows the changes.
    fn description(&self, vm: &ViewModel) -> String {
        if self.edited(vm) {
            return match self.page(vm) {
                Page::Saved(_) => MODIFIED_CUSTOM_DESC,
                _ => MODIFIED_DESC,
            }
            .to_string();
        }
        let words = match self.page(vm) {
            Page::BuiltIn(index) => DESCRIPTIONS[index],
            Page::Saved(number) if super::pad_menu::original_kept(vm, number) => {
                super::pad_menu::ORIGINAL_DESC
            }
            Page::Saved(_) => SAVED,
            Page::Empty(_) => EMPTY,
        };
        let set = chord_named(DEFAULT_SET, vm);
        named(words, vm, (DEFAULT_MODIFIER, Some(set.as_str())))
    }

    /// Whether the page shown is a preset the bindings match. Two presets
    /// may hold the same bindings, and then both are in use
    /// (`ViewModel::pad_matched`).
    fn in_use(&self, vm: &ViewModel) -> bool {
        Foot::new(vm, self.page(vm)).in_use()
    }

    /// Whether the page shows the bindings in use where its own preset's
    /// would be. The bindings match no preset then, as after a change on
    /// the Bindings list, and this is the page of the preset they come
    /// from (`ViewModel::pad_base`). So a change on the list shows on the
    /// drawing at once, and an edit on the drawing keeps it
    /// (`commit`).
    fn working(&self, vm: &ViewModel) -> bool {
        Foot::new(vm, self.page(vm)).working()
    }

    /// The rows of the page's preset with its edits not yet saved, where
    /// the page has them (`ViewModel::pad_pending`).
    fn pending<'a>(&self, vm: &'a ViewModel) -> Option<&'a [KeyRow]> {
        Foot::new(vm, self.page(vm)).pending()
    }

    /// A step to another page (`on`: the next), asked about first while
    /// the edits are not yet saved (`pad_unsaved::Ask`). The step is taken
    /// once they are saved or dropped (`window`).
    fn step_asking(&mut self, on: bool, vm: &ViewModel, out: &mut Vec<Intent>) {
        if self.pending(vm).is_some() {
            self.step_after = Some(on);
            out.push(super::pad_unsaved::ask_pending(false));
        } else {
            self.step(on, vm);
        }
    }

    /// Asks before the saved preset shown is deleted. Other pages have
    /// nothing to delete.
    fn delete(&mut self, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let page = self.page(vm);
        if self.edit != Edit::Browse || !matches!(page, Page::Saved(_)) || self.edited(vm) {
            return false;
        }
        self.focus_next = Some("BTN_APPLY".into());
        out.push(Intent::OpenFor(
            CONFIRM,
            format!("{DELETE_WORD}{}", page.name()),
        ));
        true
    }

    /// Whether the page shown is the preset in use as it is, with no edits:
    /// its Apply has nothing to do and reads Preset active, greyed.
    /// Stepping to another page, an edit not yet saved, or bindings that
    /// stop matching it (a change on the Bindings list) make it Apply
    /// again.
    fn active(&self, vm: &ViewModel) -> bool {
        self.in_use(vm) && !self.edited(vm)
    }

    /// What the page's Save button does (`Saving`), where it saves or is
    /// greyed as Preset active.
    fn saving(&self, vm: &ViewModel) -> Option<Saving> {
        Foot::new(vm, self.page(vm)).saving()
    }

    /// What the page has to throw away (`Undo`): its edits not yet saved,
    /// or on the modified page the changes since its preset.
    fn undo_of(&self, vm: &ViewModel) -> Option<Undo> {
        Foot::new(vm, self.page(vm)).undo()
    }

    /// Whether the page shows bindings saved nowhere: it is the modified
    /// page (`working`), or has edits not yet saved (`pending`).
    fn edited(&self, vm: &ViewModel) -> bool {
        self.working(vm) || self.pending(vm).is_some()
    }

    /// The page's name as it shows: the preset's, and on the modified page
    /// or one with edits not yet saved with "(modified)" after it.
    fn name_shown(&self, vm: &ViewModel) -> String {
        let title = self.page(vm).title(vm);
        if self.edited(vm) {
            format!("{title} {MODIFIED_MARK}")
        } else {
            title
        }
    }

    /// Opens the box that renames the saved preset shown (`Rename`). Other
    /// pages have no name to change, and neither has the modified page,
    /// whose bindings are saved nowhere yet.
    fn rename(&mut self, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let page = self.page(vm);
        if self.edit != Edit::Browse || !matches!(page, Page::Saved(_)) || self.edited(vm) {
            return false;
        }
        self.focus_next = Some("BTN_RENAME".into());
        out.push(Intent::OpenFor(RENAME, page.name()));
        true
    }

    /// The button being edited.
    fn button(&self) -> Option<&str> {
        match &self.edit {
            Edit::Browse => None,
            Edit::Panel { button } | Edit::Picker { button, .. } => Some(button),
        }
    }

    /// The list that is open, if one is.
    fn open_list(&self) -> Option<&'static str> {
        match self.edit {
            Edit::Browse => None,
            Edit::Panel { .. } => Some(SLOTS),
            Edit::Picker { .. } => Some(PICKS),
        }
    }

    /// The callout's button `tag` pressed: its panel opens. An empty slot
    /// has no callouts to edit.
    fn open_panel(&mut self, button: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        let page = self.page(vm);
        if matches!(page, Page::Empty(_)) {
            return;
        }
        // The bindings changed on the Bindings list are asked about before
        // another preset is edited, so that leaving the menu never has
        // both those and edits not yet saved to ask about.
        if vm.pad_unsaved && !self.working(vm) {
            out.push(Intent::OpenFor(SAVE_AS, Then::Nothing.word()));
            return;
        }
        let (rows, _) = self.rows(vm);
        let rows = rows.as_slice();
        if slots(rows, button).is_empty() {
            return;
        }
        self.edit = Edit::Panel {
            button: button.to_string(),
        };
        self.cursor = Some(0);
        self.reshape = true;
    }

    /// Back to the panel from the picker, its cursor on `slot`.
    fn back_to_panel(&mut self, slot: Slot) {
        let Some(button) = self.button().map(str::to_string) else {
            return;
        };
        self.cursor = Some(self.slots.iter().position(|own| *own == slot).unwrap_or(0));
        self.edit = Edit::Panel { button };
        self.clash = None;
        self.reshape = true;
    }

    /// The picker's sections, for its filter: none without the picker.
    fn pick_sections(&self, vm: &ViewModel) -> Vec<super::section_filter::Section> {
        let Edit::Picker { slot, .. } = &self.edit else {
            return Vec::new();
        };
        let (rows, _) = self.picking_rows(vm);
        let picks = self.picks_of(&rows, *slot, vm);
        super::section_filter::sections(picks.iter().map(|pick| match pick {
            Pick::Heading(words) => Some(words.as_str()),
            _ => None,
        }))
    }

    /// Closes the picker for the panel, or the panel for the drawing. False
    /// when neither is open.
    fn close_one(&mut self) -> bool {
        if self.filter.close() {
            self.focus_next = Some(PICKS.into());
            return true;
        }
        self.filter = super::section_filter::Filter::default();
        match self.edit.clone() {
            Edit::Browse => false,
            Edit::Picker { slot, .. } => {
                self.back_to_panel(slot);
                true
            }
            Edit::Panel { button } => {
                self.edit = Edit::Browse;
                self.cursor = None;
                self.focus_next = Some(format!("{CALLOUT}{button}"));
                self.reshape = true;
                true
            }
        }
    }

    /// The picker's row `index` chosen. None unbinds what the slot has.
    /// An action picked takes the slot's button beside its others
    /// (`pick_answer`): taken, the question Replace or Swap first; at its
    /// cap, which of its buttons gives way first.
    fn pick(&mut self, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        let Edit::Picker { button, slot } = self.edit.clone() else {
            return;
        };
        let (rows, _) = self.picking_rows(vm);
        let rows = rows.as_slice();
        let Some(binding) = binding(rows, &button, slot) else {
            return;
        };
        let gun = self.gun_picking(vm);
        let changes = match self.picks_of(rows, slot, vm).get(index) {
            Some(Pick::Same) => same_as_all(rows, &binding, slot),
            // Each action on the button loses it alone, keeping its others
            // (`KeyRow::more`).
            Some(Pick::None) => rows
                .iter()
                .filter(|row| !row.action.is_empty() && bound_key(row) == binding)
                .filter(|row| in_wheel(row) == slot.wheel)
                .map(|row| {
                    let kept: Vec<&str> = (rows.iter())
                        .find(|own| own.action == row.action && !own.also)
                        .map_or_else(Vec::new, super::key_mapping::row_keys)
                        .into_iter()
                        .filter(|key| *key != binding)
                        .collect();
                    let value = super::key_mapping::keys_value(&kept);
                    super::key_mapping::layer_setting(Device::Pad, gun, &row.action, &value)
                })
                .collect(),
            Some(Pick::Action(at)) => {
                let row = &rows[*at];
                if (rows.iter())
                    .any(|other| other.action == row.action && bound_key(other) == binding)
                {
                    Vec::new()
                } else {
                    let via = if self.working(vm) {
                        super::bind_more::LIVE.to_string()
                    } else {
                        self.page(vm).name()
                    };
                    let keys = super::key_mapping::row_keys(row);
                    let full = keys.len() >= super::key_mapping::row_cap(row, Device::Pad);
                    // At its cap, which of its buttons gives way asks first
                    // (`bind_more::Choose`, replacing); with guns a button
                    // is added as ever. An action that takes one button
                    // alone (the chord modifier) has none to choose: its
                    // one gives way, as its box on the Bindings list does.
                    let ask = if !gun && full && keys.len() > 1 {
                        let choices: Vec<(String, PickAnswer)> = (0..keys.len())
                            .map(|at| {
                                let answer =
                                    pick_answer(rows, row, &binding, (gun, At::Box(at)), vm, &via);
                                (keys[at].to_string(), answer)
                            })
                            .collect();
                        Some((
                            super::bind_more::CHOOSE,
                            super::bind_more::replacing_word(
                                (&row.label, &binding),
                                &via,
                                &choices,
                            ),
                        ))
                    } else {
                        let at = if !gun && full { At::Box(0) } else { At::Add };
                        match pick_answer(rows, row, &binding, (gun, at), vm, &via) {
                            PickAnswer::Made(changes) => {
                                if !changes.is_empty() {
                                    self.commit(&changes, vm, out);
                                }
                                None
                            }
                            PickAnswer::Ask(word) => Some((super::bind_more::ASK, word)),
                        }
                    };
                    self.back_to_panel(slot);
                    if let Some((screen, word)) = ask {
                        out.push(Intent::OpenFor(screen, word));
                    }
                    return;
                }
            }
            _ => return,
        };
        if !changes.is_empty() {
            self.commit(&changes, vm, out);
        }
        self.back_to_panel(slot);
    }

    /// Keeps `changes` to the page's bindings as edits not yet saved
    /// (`PAD_PRESET_EDIT`): neither the preset nor the bindings in use
    /// change until they are saved. The modified page shows the bindings
    /// in use, which take the changes at once, as on the Bindings list.
    fn commit(&mut self, changes: &[(String, String)], vm: &ViewModel, out: &mut Vec<Intent>) {
        if self.working(vm) {
            out.extend(
                (changes.iter()).map(|(key, value)| Intent::Setting(key.clone(), value.clone())),
            );
            return;
        }
        let mut lines = vec![self.page(vm).name()];
        lines.extend(changes.iter().map(|(key, value)| format!("{key}\t{value}")));
        out.push(Intent::Setting(PAD_PRESET_EDIT.into(), lines.join("\n")));
    }

    /// The panel's heading: the button's picture and its name, and in the
    /// picker the slot's name after them.
    fn heading(&self, vm: &ViewModel) -> ControlState {
        self.heading_with(vm, self.short_head)
    }

    /// `heading`, without the button's name in the picker with `short`.
    fn heading_with(&self, vm: &ViewModel, short: bool) -> ControlState {
        let Some(button) = self.button() else {
            return ControlState::default();
        };
        let (rows, _) = self.rows(vm);
        let rows = rows.as_slice();
        let mut line = format!("{{{button}}} {}", long_name(vm, button));
        if let Edit::Picker { slot, .. } = &self.edit {
            let way = slot_label(*slot, (rows, button), vm, self.short_rows);
            // Without the button's name where the switch at its right
            // would not fit beside it (`short_head`): its picture names it.
            line = if short {
                format!("{{{button}}} {way}")
            } else {
                format!("{line}: {way}")
            };
        }
        let (text, buttons) = button_words(&line, vm);
        let row = Row {
            text,
            buttons,
            ..Row::default()
        };
        // The picker's switch to the "With guns" bindings at its right.
        let row = if matches!(self.edit, Edit::Picker { .. }) {
            self.gun.on_row(row, vm)
        } else {
            row
        };
        ControlState {
            list: Some(ListView {
                rows: vec![row],
                ..ListView::default()
            }),
            ..ControlState::default()
        }
    }

    /// The panel's rows: each slot of the button and what it does.
    fn slot_rows(&self, vm: &ViewModel) -> ControlState {
        if self.button().is_none() {
            return ControlState::default();
        }
        ControlState {
            list: Some(ListView {
                rows: self.panel_rows(vm, self.short_rows),
                ..ListView::default()
            }),
            ..ControlState::default()
        }
    }

    /// `slot_rows`' rows, the power wheel's slots named in their shorter
    /// words with `short`.
    fn panel_rows(&self, vm: &ViewModel, short: bool) -> Vec<Row> {
        let Some(button) = self.button() else {
            return Vec::new();
        };
        let (rows, _) = self.rows(vm);
        let rows = rows.as_slice();
        slots(rows, button)
            .into_iter()
            .map(|slot| {
                let does = if modifier(rows) == Some(button) && !slot.wheel {
                    Some(MODIFIER.to_string())
                } else {
                    bound(rows, button, slot)
                };
                // An action that comes through the modifier shows faintly
                // where nothing else is bound, or only an action for a
                // moment (Leave), which it shows in place of.
                let coming = through(rows, button, slot);
                let does = does.filter(|_| coming.is_none());
                let shown = does.clone().or(coming);
                Row {
                    text: strings::bytes(&slot_label(slot, (rows, button), vm, short)),
                    look: Look {
                        faded: does.is_none(),
                        ..Look::default()
                    },
                    value: Some(strings::bytes(shown.as_deref().unwrap_or(NONE))),
                    // The power wheel's rows in its colour, as on the
                    // callouts (`pad_diagram::WHEEL_COLOUR`).
                    tint: slot.wheel.then_some(WHEEL_COLOUR),
                    ..Row::default()
                }
            })
            .collect()
    }

    /// The picker's rows (`picks`). An action the slot has is marked, and
    /// any other shows where it is bound now, as the Bindings list does.
    fn pick_rows(&self, vm: &ViewModel) -> ControlState {
        let mut state = self.pick_rows_marked(vm, !self.short_picks);
        // An action's name cut where it would run into what its row shows
        // at its right (`fit_drawn`).
        for (row, cut) in
            (state.list.iter_mut().flat_map(|list| &mut list.rows)).zip(&self.pick_cut)
        {
            if let Some(cut) = cut {
                row.text.clone_from(cut);
            }
        }
        state
    }

    /// `pick_rows`, with "Current" on the row the slot has where `marked`.
    fn pick_rows_marked(&self, vm: &ViewModel, marked: bool) -> ControlState {
        let Edit::Picker { button, slot } = &self.edit else {
            return ControlState::default();
        };
        let (rows, _) = self.picking_rows(vm);
        let rows = rows.as_slice();
        let binding = binding(rows, button, *slot).unwrap_or_else(String::new);
        // On the slot, by its row or (with a gun) a row more for it
        // (`KeyRow::also`).
        let has = |row: &KeyRow| {
            (rows.iter()).any(|other| other.action == row.action && bound_key(other) == binding)
        };
        let current = |has: bool| (has && marked).then(|| strings::bytes(CURRENT));
        let same = same_as_all(rows, &binding, *slot).is_empty();
        let list = self
            .picks_of(rows, *slot, vm)
            .into_iter()
            .map(|pick| match pick {
                Pick::Same => Row {
                    text: strings::bytes(SAME_AS_ALL),
                    value: current(same),
                    ..Row::default()
                },
                Pick::None => Row {
                    text: strings::bytes(NONE),
                    value: current(!rows.iter().any(|row| {
                        !row.action.is_empty() && in_wheel(row) == slot.wheel && has(row)
                    })),
                    ..Row::default()
                },
                Pick::Heading(words) => super::key_mapping::heading(&words),
                Pick::Action(at) => {
                    let row = &rows[at];
                    let (value, badge) = if has(row) {
                        (current(true), None)
                    } else {
                        super::key_mapping::pad_shown_of(&row.action, bound_key(row), vm)
                    };
                    Row {
                        text: strings::bytes(&row.label),
                        tint: has(row).then(crate::paint::accent),
                        value,
                        badge,
                        ..Row::default()
                    }
                }
            })
            .collect();
        ControlState {
            list: Some(ListView {
                rows: list,
                ..ListView::default()
            }),
            ..ControlState::default()
        }
    }

    /// The picker's words under its list: what is asked about
    /// (`Asking::clash_words`), or what the picker is for, with
    /// `WHEEL_HINT` for a slot of the power wheel. The panel's rows have
    /// none.
    fn asked(&self, vm: &ViewModel) -> ControlState {
        self.picker_words(vm, false)
    }

    /// The callout nearest the focused one to its right (`right`) or its
    /// left: wholly past its side, the nearest across and down, a step
    /// down counting three times a step across, so that a callout of the other
    /// column at its height comes before one over the controller far
    /// above. None in the column at that edge.
    fn beside_callout(&self, right: bool) -> Option<String> {
        let focus = self.focus.as_deref()?;
        let from = self.callout_rects.iter().find(|(tag, _)| tag == focus)?.1;
        let middle = |rect: &Rect| rect.top + rect.height / 2;
        (self.callout_rects.iter())
            .filter(|(tag, rect)| {
                tag != focus
                    && rect.width > 0
                    && if right {
                        rect.left >= from.left + from.width
                    } else {
                        rect.left + rect.width <= from.left
                    }
            })
            .min_by_key(|(_, rect)| {
                let across = if right {
                    rect.left - (from.left + from.width)
                } else {
                    from.left - (rect.left + rect.width)
                };
                across + 3 * (middle(rect) - middle(&from)).abs()
            })
            .map(|(tag, _)| tag.clone())
    }

    /// The panel's words under its rows, in the colour of the button's
    /// callout, which they explain: a change not yet saved (the accent),
    /// with what the preset has there as saved, or what the preset binds
    /// otherwise than Default (the presets' colour), with what Default has
    /// there. Each names every one of the button's ways that differs, by
    /// its row's name ("Unsaved change to Hold (was: nothing)."), as the
    /// drawing colours those rows alone; a button with both has both, the
    /// change first. The power wheel's ways say so on their own rows, and
    /// are left out. A plain button has none. The words wrap.
    fn panel_note(&self, vm: &ViewModel) -> ControlState {
        let Edit::Panel { button } = &self.edit else {
            return ControlState::default();
        };
        let (rows, saved) = self.rows(vm);
        let default = self.default_rows(vm);
        let does = |rows: &[KeyRow], slot: Slot| {
            if modifier(rows) == Some(button.as_str()) {
                Some(MODIFIER.to_string())
            } else {
                bound(rows, button, slot)
            }
        };
        let ways: Vec<Slot> = (slots(&rows, button).into_iter())
            .filter(|slot| !slot.wheel)
            .collect();
        // Each way that differs, by its row's name, with what the other
        // rows have there: a change not yet saved, else what differs from
        // Default, as the drawing colours its rows.
        let mut unsaved = Vec::new();
        let mut usual = Vec::new();
        for slot in &ways {
            let had = |other: &[KeyRow]| does(other, *slot).unwrap_or_else(|| NOTHING.to_string());
            let way = slot_label(*slot, (rows.as_slice(), button.as_str()), vm, false);
            if does(&rows, *slot) != does(&saved, *slot) {
                unsaved.push(
                    UNSAVED_WAY
                        .replace("{way}", &way)
                        .replace("{was}", &had(&saved)),
                );
            } else if does(&rows, *slot) != does(&default, *slot) {
                usual.push(
                    DEFAULT_WAY
                        .replace("{way}", &way)
                        .replace("{default}", &had(&default)),
                );
            }
        }
        let mut paragraphs = Vec::new();
        if !unsaved.is_empty() {
            let note = if unsaved.len() == 1 {
                UNSAVED_NOTE
            } else {
                UNSAVED_NOTES
            };
            paragraphs.push((
                note.replace("{ways}", &listed(&unsaved)),
                crate::paint::accent(),
            ));
        }
        if !usual.is_empty() {
            paragraphs.push((
                DEFAULT_NOTE.replace("{ways}", &listed(&usual)),
                preset_tint(vm),
            ));
        }
        let mut state = ControlState::default();
        for (words, tint) in paragraphs {
            let mut more = button_paragraphs(&sentences(&words), vm);
            for row in more.list.iter_mut().flat_map(|list| &mut list.rows) {
                row.underline = false;
                row.left = true;
                row.tint = Some(tint);
            }
            match (&mut state.list, more.list) {
                (Some(list), Some(more)) => list.rows.extend(more.rows),
                (list, more) => *list = more,
            }
        }
        state
    }

    /// `asked`, or with `every` its words with the cursor on any row:
    /// the panel is made tall enough for those (`noted`), so that it keeps
    /// its size as the cursor moves.
    fn picker_words(&self, vm: &ViewModel, every: bool) -> ControlState {
        let Edit::Picker { button, slot } = &self.edit else {
            return self.panel_note(vm);
        };
        let (rows, _) = self.picking_rows(vm);
        let rows = rows.as_slice();
        let binding = binding(rows, button, *slot).unwrap_or_else(String::new);
        let shown = pad_token(&binding);
        let asked = self.clash.as_ref().and_then(|(action, others)| {
            let row = rows.iter().find(|row| row.action == *action)?;
            let asking = Asking {
                device: Device::Pad,
                action,
                current: bound_key(row),
                rows,
                gun: self.gun_picking(vm),
                at: At::Box(0),
            };
            Some(asking.clash_words(
                &row.label,
                (&shown, &pad_token(bound_key(row))),
                others,
                &AGAIN.replace("{action}", &row.label),
            ))
        });
        let words = asked.unwrap_or_else(|| {
            let choose = CHOOSE.replace("{binding}", &shown);
            let lit = every
                || matches!(
                    self.picks_of(rows, *slot, vm).get(self.picked),
                    Some(Pick::Action(_))
                );
            let choose = if slot.wheel {
                format!("{choose} {WHEEL_HINT}")
            } else {
                choose
            };
            // In the "With guns" view, what the slot does with a gun now and
            // in Default first.
            let choose = if self.gun_picking(vm) {
                let default = super::key_mapping::gun_rows(&self.default_rows(vm));
                format!(
                    "{} {choose}",
                    GUN_NOTE
                        .replace("{guns}", super::key_mapping::WITH_GUNS)
                        .replace("{now}", &gun_does(rows, button, *slot))
                        .replace("{default}", &gun_does(&default, button, *slot))
                )
            } else {
                choose
            };
            match through(rows, button, *slot).filter(|_| lit && blocks(rows)) {
                Some(action) => format!(
                    "{choose} {}",
                    REPLACES_THROUGH.replace("{action}", &action.to_lowercase())
                ),
                None => choose,
            }
        });
        let mut state = button_paragraphs(&sentences(&words), vm);
        // The words are no heading here, so none is underlined.
        for row in state.list.iter_mut().flat_map(|list| &mut list.rows) {
            row.underline = false;
            row.left = true;
        }
        state
    }
}

/// What the panel names `slot`, with the chord modifier of `rows` by the
/// pad's name for it, a slot of the power wheel in its shorter words with
/// `short` (`Slot::label`).
fn slot_label(
    slot: Slot,
    (rows, button): (&[KeyRow], &str),
    vm: &ViewModel,
    short: bool,
) -> String {
    let with = modifier(rows).map_or_else(String::new, |button| button_name(vm, button));
    let label = slot.label(short).replace("{with}", &with);
    // A long hold (`key_mapping::LONG_HOLD`, Quick load's) says so, as
    // its callout does: "With LB, hold (long)".
    if !slot.wheel && long_slot(rows, button, slot) {
        format!("{label} {}", super::key_mapping::LONG_WORD)
    } else {
        label
    }
}

/// The words a button is named by in its panel's heading, after its
/// picture.
fn long_name(vm: &ViewModel, button: &str) -> String {
    let named = match button {
        "LeftTrigger2" => "Left trigger",
        "RightTrigger2" => "Right trigger",
        "LeftTrigger" => "Left bumper",
        "RightTrigger" => "Right bumper",
        "LeftThumb" => "Left stick click",
        "RightThumb" => "Right stick click",
        "DPadUp" => "D-pad up",
        "DPadDown" => "D-pad down",
        "DPadLeft" => "D-pad left",
        "DPadRight" => "D-pad right",
        _ => return format!("{} button", button_name(vm, button)),
    };
    named.to_string()
}

fn words_state(words: &str) -> ControlState {
    ControlState {
        text: Some(strings::bytes(words)),
        ..ControlState::default()
    }
}

/// A button of the page's foot with shorter words: they take one line, as
/// two lines in a button just tall enough for them touch its frame (a
/// 1024x768 window's "Discard changes").
fn one_line(mut state: ControlState) -> ControlState {
    state.look.one_line = true;
    state
}

fn hidden() -> ControlState {
    ControlState {
        hidden: true,
        ..ControlState::default()
    }
}

/// `control` moved so that its top left corner is at `left`, `top`, with
/// its rows and its scroll bar.
fn move_to(control: &mut Control, left: i32, top: i32) {
    fn shift(control: &mut Control, dx: i32, dy: i32) {
        control.extent.left += dx;
        control.extent.top += dy;
        for inner in control
            .children
            .iter_mut()
            .chain(control.proto.as_deref_mut())
            .chain(control.scrollbar.as_deref_mut())
        {
            shift(inner, dx, dy);
        }
    }
    let (dx, dy) = (left - control.extent.left, top - control.extent.top);
    shift(control, dx, dy);
}

/// `control` and its rows `by` wider, at their right.
fn widen(control: &mut Control, by: i32) {
    control.extent.width += by;
    if let Some(proto) = control.proto.as_deref_mut() {
        proto.extent.width += by;
    }
}

impl Screen for PadPresets {
    fn id(&self) -> ScreenId {
        ScreenId(NAME)
    }

    fn layout(&self) -> &str {
        "kjk:pad_presets"
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if [
            SLOTS,
            PICKS,
            HEAD,
            super::section_filter::BOX,
            super::section_filter::DROP,
        ]
        .contains(&list)
        {
            ListMode::Instant
        } else {
            ListMode::Scroll
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let page = self.page(vm);
        if let Some(tab) = super::pad_menu::state(&control.tag, NAME) {
            return tab;
        }
        if let Some(button) = control.tag.strip_prefix(CALLOUT) {
            let shown = crate::components::pad_diagram::spot(button).is_some()
                && !matches!(page, Page::Empty(_));
            return if shown {
                ControlState::default()
            } else {
                hidden()
            };
        }
        match control.tag.as_str() {
            "LBL_TITLE" => words_state(super::pad_menu::TITLE),
            "LBL_NAME" => words_state(&self.name_shown(vm)),
            // The note about an edit stands where In use does, for a
            // moment.
            "LBL_USE" if self.note.1 > 0.0 => ControlState {
                tint: Some(crate::paint::accent()),
                ..words_state(&self.note.0)
            },
            "LBL_USE" => ControlState {
                hidden: !self.in_use(vm) && !self.working(vm),
                ..words_state(IN_USE)
            },
            "LBL_DESC" => words_state(&self.description(vm)),
            "PAD_DIAGRAM" => {
                let lit = self.button().map(str::to_string).or_else(|| {
                    let focus = self.focus.as_deref()?;
                    Some(focus.strip_prefix(CALLOUT)?.to_string())
                });
                ControlState {
                    text: Some(written(&Shown {
                        callouts: self.drawn(vm),
                        lit,
                        dimmed: self.edit != Edit::Browse || matches!(page, Page::Empty(_)),
                        panel: self.panel,
                        kind: vm.pad_kind.clone(),
                    })),
                    ..ControlState::default()
                }
            }
            HEAD if self.edit != Edit::Browse => self.heading(vm),
            SLOTS if matches!(self.edit, Edit::Panel { .. }) => self.slot_rows(vm),
            PICKS if matches!(self.edit, Edit::Picker { .. }) => self.pick_rows(vm),
            NOTE if self.edit != Edit::Browse => self.asked(vm),
            // In the "With guns" view the picker's panel is washed with the
            // gun's colour (`key_mapping::gun_wash`).
            BOX if self.edit != Edit::Browse => ControlState {
                wash: self
                    .gun_picking(vm)
                    .then(|| super::key_mapping::gun_wash(vm)),
                ..ControlState::default()
            },
            BOX | HEAD | SLOTS | PICKS | NOTE => hidden(),
            // The page's pager is hidden under the picker, whose own
            // triggers step its sections: two sets of triggers would be
            // in doubt. The preset's name stays.
            "BTN_PREV" | "BTN_NEXT" | "LBL_PROMPT_PREV" | "LBL_PROMPT_NEXT"
                if matches!(self.edit, Edit::Picker { .. }) =>
            {
                hidden()
            }
            // Just stepped, a side's arrow and trigger light (`Pressed`).
            "BTN_PREV" | "BTN_NEXT" | "LBL_PROMPT_PREV" | "LBL_PROMPT_NEXT" => ControlState {
                values: self.pressed.values(control.tag.ends_with("NEXT")),
                ..ControlState::default()
            },
            super::section_filter::BOX => {
                (self.filter).box_state(&self.pick_sections(vm), &self.filter_labels, vm)
            }
            super::section_filter::DROP => self
                .filter
                .drop_state(&self.pick_sections(vm), &self.drop_labels),
            super::section_filter::FILL => self.filter.fill_state(),
            super::section_filter::PREV_PROMPT | super::section_filter::NEXT_PROMPT => {
                super::section_filter::prompt_state(
                    &self.filter,
                    &self.pick_sections(vm),
                    control.tag == super::section_filter::NEXT_PROMPT,
                )
            }
            super::section_filter::PREV_ARROW | super::section_filter::NEXT_ARROW => {
                super::section_filter::arrow_state(&self.pick_sections(vm))
            }
            // A saved preset's edits not yet saved are saved into it; a
            // built-in one's, as the modified page's bindings, into a slot.
            // The preset in use is applied already: the button says so,
            // greyed (`Saving::Active`). The focus may rest on it, so that
            // stepping the pages from it keeps it there.
            "BTN_APPLY" => self.saved_note.lit(Foot::new(vm, page).state("BTN_APPLY")),
            // A page with edits not yet saved has Discard changes where a
            // saved preset's page has Delete, and the modified page Restore
            // and its preset's name (`Undo`).
            "BTN_DELETE" | "BTN_RENAME" => Foot::new(vm, page).state(&control.tag),
            "BTN_BACK" => words_state(strings::BACK),
            SAVE_NEW_BUTTON | DEFAULT_BUTTON => Foot::new(vm, page).state(&control.tag),
            // While the keys play, where the pad's hints would be: the
            // controller type, which a click steps (`next_type`). Its
            // words stand on the hint bar's band (`key_hints`), which
            // reads over the frame's art; the button is where they are.
            TYPE_BUTTON => ControlState {
                hidden: vm.pad_playing || self.edit != Edit::Browse,
                text: Some(Vec::new()),
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    /// The bumpers step the menu's tabs, but not from under a panel.
    fn tabs(&self) -> Vec<&'static str> {
        if self.edit == Edit::Browse {
            super::pad_menu::tags()
        } else {
            Vec::new()
        }
    }

    /// RB shows on the Bindings tab what the cursor is on
    /// (`pad_menu::SHOW_LINKS`): the open panel's or picker's row, or on
    /// the page the focused callout's button's first action. From under a
    /// panel the bumpers do nothing else.
    fn tab_carry(&self, by: i32, vm: &ViewModel) -> Option<(Vec<Intent>, &'static str)> {
        if !super::pad_menu::SHOW_LINKS || by != 1 || self.filter.open {
            return None;
        }
        let action = self.carry_target(vm)?;
        Some((
            super::pad_menu::show(super::pad_menu::BINDINGS, &action),
            super::pad_menu::SHOW_IN_BINDINGS,
        ))
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        // The note about a save goes at the next press.
        self.note.1 = 0.0;
        self.saved_note.clear();
        // The question about a step was cancelled, as the page has input.
        self.step_after = None;
        // A click on the picker's filter's arrows steps as the triggers do.
        if [
            super::section_filter::PREV_ARROW,
            super::section_filter::NEXT_ARROW,
        ]
        .contains(&tag)
        {
            if !self.filter.open {
                self.filter.step(
                    tag == super::section_filter::NEXT_ARROW,
                    &self.pick_sections(vm),
                );
            }
            return;
        }
        if self.edit != Edit::Browse {
            return;
        }
        let page = self.page(vm);
        if super::pad_menu::press(tag, NAME, out) {
            return;
        }
        if let Some(button) = tag.strip_prefix(CALLOUT) {
            self.open_panel(button, vm, out);
            return;
        }
        match tag {
            "BTN_PREV" => self.step_asking(false, vm, out),
            "BTN_NEXT" => self.step_asking(true, vm, out),
            "BTN_BACK" => self.back(out),
            // Every binding of the page's preset to Default's, as edits
            // that wait for Save, once the player agrees: as the Bindings
            // tab's Default does.
            SAVE_NEW_BUTTON => {
                if let Some(saving) = save_new(vm) {
                    saving.press_with(vm, out);
                }
            }
            DEFAULT_BUTTON
                if !matches!(page, Page::Empty(_)) && !Foot::new(vm, page).at_default() =>
            {
                self.focus_next = Some(DEFAULT_BUTTON.into());
                out.push(Intent::OpenFor(
                    CONFIRM,
                    format!("{DEFAULT_WORD}{}", page.name()),
                ));
            }
            // The edits not yet saved are dropped once the player agrees.
            "BTN_DELETE" if self.edited(vm) => {
                self.focus_next = Some("BTN_APPLY".into());
                out.extend(self.undo_of(vm).map(|undo| undo.ask()));
            }
            "BTN_DELETE" => {
                self.delete(vm, out);
            }
            "BTN_RENAME" => {
                self.rename(vm, out);
            }
            TYPE_BUTTON => next_type(vm, out),
            // A saved preset's edits are saved into it. A built-in one's,
            // and the modified page's bindings, go into a slot the player
            // picks (`Saving`).
            "BTN_APPLY" if self.saving(vm).is_some() => {
                if let Some(saving) = self.saving(vm) {
                    saving.press_with(vm, out);
                }
            }
            "BTN_APPLY" => match page {
                Page::Empty(_) => {
                    out.push(Intent::OpenFor(
                        CONFIRM,
                        format!("{SAVE_WORD}{}", page.name()),
                    ));
                }
                _ => apply_preset(vm, &page.name(), out),
            },
            _ => {}
        }
    }

    /// A slot's row opens the picker for it, on the action it has. A row
    /// of the picker is chosen (`pick`).
    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if list == PICKS {
            self.picked = index;
        } else if list == SLOTS {
            self.slot_at = index;
        }
    }

    /// A right click on a row of the panel or the picker shows its action
    /// on the Bindings tab (`pad_menu::SHOW_LINKS`), as RB does.
    fn other_click(
        &mut self,
        list: &str,
        index: usize,
        click: crate::screen::RowClick,
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) -> bool {
        super::pad_menu::SHOW_LINKS
            && click == crate::screen::RowClick::Right
            && self.open_list() == Some(list)
            && self.show_in_bindings(index, vm, out)
    }

    /// Without a pad, the hint bar says what a right click on the panel's
    /// or the picker's row does.
    fn mouse_hints(&self, _: &ViewModel) -> Option<Vec<(&'static str, Vec<u8>)>> {
        (super::pad_menu::SHOW_LINKS && self.edit != Edit::Browse).then(|| {
            vec![(
                crate::icons::RIGHT_CLICK,
                strings::bytes(super::pad_menu::SHOW_IN_BINDINGS),
            )]
        })
    }

    /// The picker's switch: a click on "All weapons |" chooses that side.
    fn aside(&mut self, list: &str, _: usize, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        if list != HEAD || !matches!(self.edit, Edit::Picker { .. }) {
            return false;
        }
        super::key_mapping::GunSwitch::choose(false, vm, out);
        true
    }

    /// The picker's switch: a click on "With guns" chooses that side.
    fn value(&mut self, list: &str, _: usize, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        if list != HEAD || !matches!(self.edit, Edit::Picker { .. }) {
            return false;
        }
        super::key_mapping::GunSwitch::choose(true, vm, out);
        true
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        match (list, self.edit.clone()) {
            (SLOTS, Edit::Panel { button }) => {
                let (rows, _) = self.rows(vm);
                let rows = rows.as_slice();
                let Some(slot) = slots(rows, &button).get(index).copied() else {
                    return;
                };
                self.edit = Edit::Picker {
                    button: button.clone(),
                    slot,
                };
                // On the action the slot has, in the view shown.
                let (rows, _) = self.picking_rows(vm);
                let rows = rows.as_slice();
                let binding = binding(rows, &button, slot).unwrap_or_else(String::new);
                let at = self.picks_of(rows, slot, vm).iter().position(
                    |pick| matches!(pick, Pick::Action(at) if bound_key(&rows[*at]) == binding),
                );
                self.cursor = Some(at.unwrap_or(0));
                self.picked = at.unwrap_or(0);
                self.clash = None;
                self.reshape = true;
            }
            (PICKS, Edit::Picker { .. }) => self.pick(index, vm, out),
            // A click elsewhere on the heading (its words, the switch's X
            // picture): the other side, as X.
            (HEAD, Edit::Picker { .. }) => super::key_mapping::GunSwitch::toggle(vm, out),
            (super::section_filter::BOX, Edit::Picker { .. }) => {
                self.filter.toggle(&self.pick_sections(vm));
            }
            (super::section_filter::DROP, Edit::Picker { .. }) => {
                self.filter.chose(index, &self.pick_sections(vm));
            }
            _ => {}
        }
    }

    /// Back closes the picker, then the panel, then the menu. The menu is
    /// not left with unsaved bindings unasked (`pad_unsaved`), nor with
    /// edits not yet saved, nor with a preset saved but not applied, whose
    /// page shows under the question (`pad_unsaved::leaving`).
    fn back(&mut self, out: &mut Vec<Intent>) {
        if self.close_one() {
            return;
        }
        if self.unsaved {
            super::pad_unsaved::back(out);
        } else if let Some((ask, page)) = self.ask.clone() {
            if let Some(page) = page {
                self.shown = page;
                self.focus_next = Some("BTN_APPLY".into());
            }
            out.push(ask);
        } else {
            out.push(Intent::Close);
        }
    }

    /// The triggers (and the keys' page keys) alone step through the
    /// presets, whatever has the focus. Left and Right only move the focus:
    /// to the callout that way, or along the row of buttons under the
    /// drawing. The pad's X is Delete on a saved preset's page
    /// (`pad_x`) and nothing on any other, where it would press what has
    /// the focus as a double click does. Under a panel none of them does
    /// anything.
    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        // The question about a step was cancelled, as the page has input.
        self.step_after = None;
        // The note about a save goes at the next key.
        self.note.1 = 0.0;
        self.saved_note.clear();
        let stepping = matches!(
            key,
            Key::Left | Key::Right | Key::PrevPage | Key::NextPage | Key::Primary
        );
        if let Edit::Picker { .. } = self.edit {
            // The triggers jump the picker a section back or on
            // (`section_filter`), and Y is its filter's (`raw`).
            match key {
                Key::PrevPage | Key::NextPage if !self.filter.open => {
                    self.filter
                        .step(key == Key::NextPage, &self.pick_sections(vm));
                }
                Key::Second => return true,
                // X switches the picker between what the slot does with
                // any weapon and with a gun (`key_mapping::GunSwitch`).
                Key::Primary => {
                    if !self.filter.open {
                        super::key_mapping::GunSwitch::toggle(vm, out);
                    }
                    return true;
                }
                _ => {}
            }
        }
        if self.edit != Edit::Browse {
            return stepping;
        }
        let on_callout = (self.focus.as_deref()).is_some_and(|tag| tag.starts_with(CALLOUT));
        // Left and Right on a callout move to the nearest callout that side
        // of it, and on the column at that edge stay.
        if on_callout && matches!(key, Key::Left | Key::Right) {
            if let Some(next) = self.beside_callout(key == Key::Right) {
                self.focus_next = Some(next);
            }
            return true;
        }
        let on = match key {
            Key::Primary => return !matches!(self.page(vm), Page::Saved(_)) || self.edited(vm),
            Key::PrevPage => false,
            Key::NextPage => true,
            _ => return false,
        };
        self.step_asking(on, vm, out);
        if !on_callout {
            self.focus_next = Some("BTN_APPLY".into());
        }
        true
    }

    /// The Delete key deletes a saved preset, as the Delete button does.
    /// The pad's Select (View, Create, Share, -) steps the controller type
    /// (`TYPE_BUTTON`) while no panel is open.
    fn raw(&mut self, key: &str, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        // On a page with edits, Y held drops them or restores the preset
        // (`Undo`), asked first. Let go sooner, it does nothing.
        if self.edit == Edit::Browse && self.undo.is_some() {
            self.hold.raw(key);
        }
        // A tap of Y opens the picker's section filter, or closes it: Y
        // went down in the picker, not on the page before it opened.
        if key == super::pad_menu::Y_DOWN {
            self.y_in_picker = matches!(self.edit, Edit::Picker { .. });
        }
        if key == super::pad_menu::Y_UP
            && std::mem::take(&mut self.y_in_picker)
            && matches!(self.edit, Edit::Picker { .. })
        {
            if self.filter.open {
                self.close_one();
            } else {
                self.filter.toggle(&self.pick_sections(vm));
            }
            return false;
        }
        // Tab switches the picker as X does (`key`).
        if key == super::key_mapping::SWITCH_KEY && matches!(self.edit, Edit::Picker { .. }) {
            super::key_mapping::GunSwitch::toggle(vm, out);
            return true;
        }
        if key == SELECT_RAW && self.edit == Edit::Browse {
            next_type(vm, out);
            return true;
        }
        (key == DELETE_KEY && self.delete(vm, out)) || (key == RENAME_KEY && self.rename(vm, out))
    }

    /// The pad's Select steps the controller type, named in the hints.
    fn more_hints(&self, vm: &ViewModel) -> Vec<Hint> {
        if self.edit != Edit::Browse {
            return Vec::new();
        }
        vec![type_hint(vm, vec!["Select"])]
    }

    /// While the keys play, the controller type at the page's foot, on the
    /// hint bar's band; a click on it steps it (`TYPE_BUTTON`).
    fn key_hints(&self, vm: &ViewModel) -> Vec<Hint> {
        if self.edit != Edit::Browse {
            return Vec::new();
        }
        vec![type_hint(vm, Vec::new())]
    }

    /// A click outside an open panel closes it. A click on the panel's own
    /// heading or on the picker's words is inside it, and closes nothing.
    /// The wheel turned outside the picker's open section dropdown closes
    /// the dropdown alone, and scrolls the list under it: left open, the
    /// dropdown stood over a list scrolled away from the section it named.
    fn pointer(&mut self, pointer: Pointer<'_>, _: &ViewModel, _: &mut Vec<Intent>) {
        if pointer.notches != 0.0
            && self.filter.open
            && !matches!(
                pointer.under,
                Some(super::section_filter::DROP | super::section_filter::FILL)
            )
        {
            self.close_one();
        }
        let inside = self.panel.zip(pointer.at).is_some_and(|(panel, [x, y])| {
            let [left, top, width, height, ..] = panel.map(|number| number as f32);
            (left..left + width).contains(&x) && (top..top + height).contains(&y)
        });
        if pointer.press
            && self.open_list().is_some()
            && pointer.under != self.open_list()
            && !inside
        {
            self.close_one();
        }
    }

    fn focused(&mut self, tag: &str, _: &ViewModel) {
        self.focus = Some(tag.to_string());
    }

    /// A box over the page (its questions, Rename) takes Y's letting go,
    /// so a hold under way stops.
    fn covered(&mut self) {
        self.hold.stop();
    }

    /// The hold of Y that discards or restores ends in its question.
    fn advance(&mut self, _: f32, out: &mut Vec<Intent>) {
        // The page shown, told to the game for the Bindings tab.
        if self.page_told.as_deref() != Some(self.page_name.as_str()) {
            self.page_told = Some(self.page_name.clone());
            out.push(Intent::Setting(PAD_PAGE.into(), self.page_name.clone()));
        }
        if self.hold.due()
            && self.edit == Edit::Browse
            && let Some(undo) = &self.undo
        {
            self.focus_next = Some("BTN_APPLY".into());
            out.push(undo.ask());
        }
    }

    fn hint_note(&self) -> Option<(Vec<u8>, f32)> {
        self.saved_note.hint()
    }

    fn held(&self) -> Option<f32> {
        if self.edit == Edit::Browse && self.undo.is_some() {
            self.hold.progress()
        } else {
            None
        }
    }

    fn animate(&mut self, dt: f32, focus: Option<&str>) {
        self.hold.tick(dt);
        self.saved_note.tick(dt);
        self.pressed.tick(dt);
        self.gun.tick(dt);
        self.filter.tick(dt);
        self.focus = focus.map(str::to_string);
        self.note.1 = (self.note.1 - dt).max(0.0);
        // The open list has the focus: its cursor is its own again.
        if self.open_list().is_some() && focus == self.open_list() {
            self.cursor = None;
        }
    }

    /// Notes what the page shows this frame, and shapes the layout again
    /// when its callouts or its panel changed.
    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        self.unsaved = vm.pad_unsaved;
        self.saved_note.watch(vm, true);
        // The picker switched: its cursor stays on its row, the first row
        // (`Pick::None` or `Pick::Same`) one or the other.
        if self.gun.changed(vm).is_some() && matches!(self.edit, Edit::Picker { .. }) {
            self.cursor = Some(self.picked);
            self.clash = None;
            self.reshape = true;
        }
        let sections = self.pick_sections(vm);
        self.section_count = sections.len();
        self.section_names = sections.into_iter().map(|section| section.name).collect();
        // The edits not yet saved are gone: saved, or dropped. Saved into
        // another page's slot (a built-in preset's, by the save box), that
        // page is shown, with a note. Else a step asked about is taken.
        let pending = vm.pad_pending.as_ref().map(|(edited, _)| edited.clone());
        if self.pending_was.is_some() && pending.is_none() {
            let saved = (1..=PAD_CUSTOM_MAX).find(|number| {
                custom_saved(vm, *number)
                    && vm.pad_customs.get(number - 1) != self.customs_was.get(number - 1)
            });
            let at = saved.map(|number| PAD_PRESETS.len() + number - 1);
            if let Some(at) = at
                && at != self.shown
            {
                self.shown = at;
                self.step_after = None;
                self.focus_next = Some("BTN_APPLY".into());
            } else if let Some(on) = self.step_after.take() {
                self.step(on, vm);
                self.focus_next = Some("BTN_APPLY".into());
            }
        }
        self.pending_was = pending;
        self.customs_was.clone_from(&vm.pad_customs);
        // What leaving asks, and the page of a preset saved but not
        // applied it asks about.
        let page = self.page(vm);
        self.ask = super::pad_unsaved::leaving(vm, Some(&page.name())).map(|(ask, preset)| {
            let at = preset.and_then(|preset| {
                pages(vm)
                    .iter()
                    .position(|page| !matches!(page, Page::Empty(_)) && page.name() == preset)
            });
            (ask, at)
        });
        // The modified page's bindings were saved into a slot: the page
        // of that slot's preset is shown, which they match now.
        if self.working
            && !vm.pad_preset.is_empty()
            && !self.in_use(vm)
            && let Some(at) = pages(vm)
                .iter()
                .position(|page| !matches!(page, Page::Empty(_)) && page.name() == vm.pad_preset)
        {
            self.shown = at;
            self.focus_next = Some("BTN_APPLY".into());
        }
        self.working = self.working(vm);
        self.undo = self.undo_of(vm);
        // An empty slot's too, so that both tabs show it (`opening_page`).
        self.page_name = self.page(vm).name();
        if self.undo.is_none() || self.edit != Edit::Browse {
            self.hold.stop();
        }
        // The modified page's buttons have their own widths, and so have a
        // page's with edits not yet saved.
        let modified = self.edited(vm);
        if modified != self.modified {
            self.modified = modified;
            self.reshape = true;
        }
        let save_new_shown = save_new(vm).is_some();
        if save_new_shown != self.save_new_shown {
            self.save_new_shown = save_new_shown;
            self.reshape = true;
        }
        let foot = Foot::new(vm, self.page(vm)).wanted();
        if foot != self.foot {
            self.foot = foot;
            self.reshape = true;
        }
        let foot_fit = Foot::new(vm, self.page(vm)).fits();
        if foot_fit != self.foot_fit {
            self.foot_fit = foot_fit;
            self.reshape = true;
        }
        let saved_page = matches!(self.page(vm), Page::Saved(_));
        if saved_page != self.saved_page {
            self.saved_page = saved_page;
            self.reshape = true;
        }
        // So has the preset in use's, whose Apply says Preset active.
        let active = self.active(vm);
        if active != self.active {
            self.active = active;
            self.reshape = true;
        }
        let (rows, _) = self.rows(vm);
        let rows = rows.as_slice();
        let callouts = self.drawn(vm);
        let slots = self
            .button()
            .map_or_else(Vec::new, |button| slots(rows, button));
        if self.edit != Edit::Browse && slots.is_empty() {
            self.edit = Edit::Browse;
            self.reshape = true;
        }
        let noted_rows = (self.picker_words(vm, true).list).map_or_else(Vec::new, |list| list.rows);
        let noted_pictured: Vec<(Vec<u8>, Vec<String>)> = (noted_rows.iter())
            .filter(|row| !row.buttons.is_empty())
            .map(|row| (row.text.clone(), row.buttons.clone()))
            .collect();
        let noted: Vec<Vec<u8>> = noted_rows.into_iter().map(|row| row.text).collect();
        let wheel_words: Vec<(Vec<u8>, Vec<u8>)> = (self.panel_rows(vm, false).into_iter())
            .zip(&slots)
            .filter(|(_, slot)| slot.wheel)
            .map(|(row, _)| (row.text, row.value.unwrap_or_else(Vec::new)))
            .collect();
        let short_words: Vec<(Vec<u8>, Vec<u8>)> = (self.panel_rows(vm, true).into_iter())
            .map(|row| (row.text, row.value.unwrap_or_else(Vec::new)))
            .collect();
        let mut pick_words: Vec<PickWords> =
            (self.pick_rows_marked(vm, true).list).map_or_else(Vec::new, |list| {
                (list.rows.into_iter())
                    .map(|row| (row.text, row.value.unwrap_or_else(Vec::new), row.badge))
                    .collect()
            });
        // The heading's words and its switch at its right, which the
        // picker is as wide as too: the button's picture as a few spaces.
        if matches!(self.edit, Edit::Picker { .. })
            && let Some(head) =
                (self.heading_with(vm, false).list).and_then(|list| list.rows.into_iter().next())
        {
            let text: Vec<u8> = (head.text.iter())
                .flat_map(|byte| {
                    if *byte == crate::paint::BUTTON_MARK {
                        b"     ".to_vec()
                    } else {
                        vec![*byte]
                    }
                })
                .collect();
            let switch = [
                head.aside.first().cloned().unwrap_or_else(Vec::new),
                b"    ".to_vec(),
                head.value.unwrap_or_else(Vec::new),
            ]
            .concat();
            pick_words.push((text, switch, head.badge));
        }
        let described = every_description(vm);
        let shown_description = strings::bytes(&self.description(vm));
        let titled = strings::bytes(&self.name_shown(vm));
        if callouts != self.callouts
            || pick_words != self.pick_words
            || slots != self.slots
            || wheel_words != self.wheel_words
            || short_words != self.short_words
            || noted != self.noted
            || noted_pictured != self.noted_pictured
            || described != self.described
            || shown_description != self.shown_description
            || titled != self.titled
            || vm.pad_kind != self.kind
        {
            self.kind.clone_from(&vm.pad_kind);
            self.callouts = callouts;
            self.slots = slots;
            self.noted = noted;
            self.noted_pictured = noted_pictured;
            self.wheel_words = wheel_words;
            self.short_words = short_words;
            self.pick_words = pick_words;
            self.described = described;
            self.shown_description = shown_description;
            self.titled = titled;
            self.reshape = true;
        }
    }

    fn reshapes(&mut self) -> bool {
        std::mem::take(&mut self.reshape)
    }

    fn reshape_keeps_focus(&self) -> bool {
        true
    }

    /// The panel's lists have a line a row, the action at its left and
    /// what it has at its right, with the focused row a plain bar, as the
    /// Bindings list has its rows.
    fn shape(&self, gui: &mut Gui) {
        use fmt_odyssey::gui::align;
        // The list's frame, for the section filter's box.
        let framed = gui.find(PICKS).and_then(|list| list.border.clone());
        for control in &mut gui.controls {
            if ![HEAD, SLOTS, PICKS, NOTE].contains(&control.tag.as_str()) {
                continue;
            }
            control.border = None;
            control.padding = 0;
            // Only the picker's list is long enough to scroll.
            let scrolls = control.tag == PICKS;
            if !scrolls {
                control.scrollbar = None;
            }
            let extent = control.extent;
            let Some(proto) = control.proto.as_deref_mut() else {
                continue;
            };
            // The rows fill their list from its top, and the picker's
            // leave its scroll bar's room.
            proto.extent.left = extent.left;
            proto.extent.top = extent.top;
            proto.extent.width = extent.width - if scrolls { SCROLL_ROOM } else { 0 };
            proto.border = None;
            for lit in [
                &mut proto.hilight,
                &mut proto.selected,
                &mut proto.hilight_selected,
            ]
            .into_iter()
            .flatten()
            {
                lit.corner.clear();
                lit.edge.clear();
                lit.dimension = 0;
                lit.inner_offset = 0;
                lit.inner_offset_y = Some(0);
            }
            if let Some(text) = proto.text.as_mut() {
                text.alignment = align::LEFT | align::MIDDLE;
            }
        }
        // The picker's section filter, placed with the panel (`fit_drawn`).
        let width = gui.find(PICKS).map_or(0, |list| list.extent.width);
        super::section_filter::add(gui, PICKS, [0, 0, width], PICK_ROWS_MOST as usize);
        for control in &mut gui.controls {
            if control.tag == super::section_filter::BOX {
                control.border.clone_from(&framed);
            }
        }
    }

    /// Puts each callout's button over its words in the drawing, and the
    /// open panel's controls beside the button it is for.
    fn fit_drawn(&mut self, gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
        // A small window draws its words larger, and a description takes
        // two lines or more there. The description grows to the lines of
        // the longest any page has, and the drawing starts as much lower,
        // at one height on every page.
        let more = gui.find("LBL_DESC").map_or(0, |label| {
            let mut tall =
                |words: &[u8]| crate::paint::row_height(textures, source, label, true, words);
            let most = (self.described.iter().chain([&self.shown_description]))
                .map(|words| tall(words))
                .max()
                .unwrap_or(0);
            (most - label.extent.height).max(0)
        });
        // The note about an edit, which stands where In use does, takes
        // two lines in a small window. The label is tall enough for it
        // and ends where the description starts.
        let note_tall = gui.find("LBL_USE").map_or(0, |label| {
            let longest = strings::bytes(&format!("Saved as {}", slot_name(PAD_CUSTOM_MAX)));
            crate::paint::row_height(textures, source, label, true, &longest)
        });
        // A long name, which the player may give a preset, widens its
        // label about its middle, and the arrows and the triggers' prompts
        // move out with it, clear of In use. A note about an edit never
        // stands beside such a name: it is about a slot just filled, which
        // has its slot's own name.
        let grow = gui.find("LBL_NAME").map_or(0, |label| {
            let wide = crate::paint::row_wide(textures, source, label, &self.titled, &[])
                .map_or(0, |wide| wide.ceil() as i32 + NAME_ROOM);
            (wide - label.extent.width).clamp(0, NAME_GROW)
        });
        let half = (grow + 1) / 2;
        for control in &mut gui.controls {
            match control.tag.as_str() {
                "LBL_NAME" => {
                    control.extent.left -= half;
                    control.extent.width += 2 * half;
                }
                "BTN_PREV" | "LBL_PROMPT_PREV" => control.extent.left -= half,
                "BTN_NEXT" | "LBL_PROMPT_NEXT" => control.extent.left += half,
                _ => {}
            }
        }
        let described = gui.find("LBL_DESC").map(|label| label.extent.top);
        for control in &mut gui.controls {
            match control.tag.as_str() {
                "LBL_USE" if note_tall > control.extent.height => {
                    // It grows about its middle, so In use stays in line
                    // with the preset's name.
                    let bottom = control.extent.top + control.extent.height;
                    let end = described.map_or(bottom, |top| top.max(bottom));
                    let top = control.extent.top - (note_tall - control.extent.height) / 2;
                    control.extent.height = note_tall;
                    control.extent.top = top.min(end - note_tall);
                }
                "LBL_DESC" => control.extent.height += more,
                "PAD_DIAGRAM" => {
                    control.extent.top += more;
                    control.extent.height -= more;
                }
                _ => {}
            }
        }
        let Some(diagram) = gui.find("PAD_DIAGRAM").cloned() else {
            return;
        };
        let kind = crate::icons::Kind::named(&self.kind).unwrap_or(crate::icons::Kind::Xbox);
        let plan = plan_of(&diagram, (&self.callouts, kind), textures, source);
        let [across, down] = LIT_REACH;
        for control in &mut gui.controls {
            let Some(button) = control.tag.strip_prefix(CALLOUT) else {
                continue;
            };
            let label =
                (plan.labels.iter()).find(|label| label.button.eq_ignore_ascii_case(button));
            control.extent = match label {
                Some(label) => {
                    let [l, t, w, h] = label.rect;
                    Rect {
                        left: (l - across).floor() as i32,
                        top: (t - down).floor() as i32,
                        width: (w + 2.0 * across).ceil() as i32,
                        height: (h + 2.0 * down).ceil() as i32,
                    }
                }
                None => Rect {
                    width: 0,
                    height: 0,
                    ..diagram.extent
                },
            };
        }
        self.callout_rects = (gui.controls.iter())
            .filter(|control| control.tag.starts_with(CALLOUT))
            .map(|control| (control.tag.clone(), control.extent))
            .collect();
        // The row of buttons (`place_foot`), as the Bindings tab's: inside
        // the panel's frame with even margins, its gaps spread evenly.
        let extent = |tag: &str| gui.find(tag).map(|control| control.extent);
        if let (Some(back), Some(frame)) = (extent("BTN_BACK"), extent("LBL_BOX")) {
            let gap = foot_gap(back.width);
            let wanted: Vec<(&'static str, i32, i32)> = (self.foot.iter())
                .map(|want| (want.role, want.width(back.width, gap), want.weight))
                .collect();
            let placed = place_foot(
                [frame.left, frame.left + frame.width],
                ("BTN_BACK", back.width),
                &wanted,
                gap,
            );
            for control in &mut gui.controls {
                let Some(&(_, left, width)) = placed
                    .iter()
                    .find(|(tag, _, _)| *tag == control.tag.as_str())
                else {
                    if control.tag == SAVE_NEW_BUTTON {
                        control.extent.width = 1;
                    }
                    continue;
                };
                control.extent.left = left;
                control.extent.width = width;
            }
        }
        // The save buttons narrower where another button's words would
        // not fit (`fit_foot`).
        fit_foot(
            gui,
            textures,
            source,
            "LBL_BOX",
            ("BTN_BACK", strings::BACK.as_bytes()),
            &self.foot_fit,
        );
        self.panel = None;
        let (Some(button), Some(list)) = (self.button(), self.open_list()) else {
            return;
        };
        let Some(label) = (plan.labels.iter())
            .find(|label| label.button.eq_ignore_ascii_case(button))
            .cloned()
        else {
            return;
        };
        let extent = |tag: &str| gui.find(tag).map(|control| control.extent);
        let (Some(head), Some(rows), Some(note)) = (extent(HEAD), extent(list), extent(NOTE))
        else {
            return;
        };
        let row = gui
            .find(list)
            .and_then(|list| list.proto.as_deref())
            .map_or(22, |proto| proto.extent.height);
        // The power wheel's slots take their longer names where every one
        // fits its row beside what it does, with a gap of a few letters.
        // Where even the shorter ones do not fit (a small window, where the
        // words are larger), the panel is as much wider as its widest row
        // needs, so that no row's name runs into what it does.
        let mut wider = 0;
        if let Some(proto) = gui.find(SLOTS).and_then(|list| list.proto.as_deref()) {
            let room = crate::paint::row_room(textures, proto, false);
            let wide = |name: &[u8], does: &[u8], textures: &mut dyn Textures| {
                let words = [name, b"    ", does].concat();
                crate::paint::row_wide(textures, source, proto, &words, &[]).unwrap_or(0.0)
            };
            let short =
                (self.wheel_words.iter()).any(|(name, does)| wide(name, does, textures) > room);
            if short != self.short_rows {
                self.short_rows = short;
            }
            let widest = (self.short_words.iter())
                .map(|(name, does)| wide(name, does, textures))
                .fold(0.0, f32::max);
            wider = (widest - room).max(0.0).ceil() as i32;
        }
        // How much wider than its list the picker's widest row is: an
        // action's name, a gap, and what it shows at its right ("Current",
        // or where it is bound now, with its button's picture).
        let mut pick_need = None;
        if list == PICKS
            && let Some(proto) = gui.find(PICKS).and_then(|list| list.proto.as_deref())
        {
            let room = crate::paint::row_room(textures, proto, false);
            let mark = [crate::paint::BUTTON_MARK];
            let widest = (self.pick_words.iter())
                .map(|(name, value, badge)| {
                    let (pictured, buttons): (&[u8], Vec<String>) = match badge {
                        Some(badge) => (&mark, vec![badge.clone()]),
                        None => (&[], Vec::new()),
                    };
                    let words = [name.as_slice(), b"  ", value, pictured].concat();
                    (crate::paint::row_wide(textures, source, proto, &words, &buttons))
                        .unwrap_or(0.0)
                })
                .fold(0.0, f32::max);
            pick_need = Some((widest + PICK_END - room).ceil() as i32);
        }
        let picking = list == PICKS;
        // The picker's words under its list have the room the layout gives
        // them, and more when they take more lines: a question about a
        // binding another action has is three or four lines long.
        let note_lines = gui
            .find(NOTE)
            .and_then(|list| Some((list, list.proto.as_deref()?)))
            .map_or(note.height, |(list, proto)| {
                // The rows start as far down the list as its prototype
                // does, and the list's padding is between them.
                let down = (proto.extent.top - list.extent.top).max(0);
                let between = list.padding * (self.noted.len() as i32 - 1).max(0);
                let lines: i32 = (self.noted.iter())
                    .map(|line| crate::paint::row_height(textures, source, proto, true, line))
                    .sum();
                down + lines + between
            });
        // The picker ends right under its words' one line ("Choose what A
        // does."), with no room left blank: its rows take the rest. A
        // question there takes more lines, which stand over its last rows
        // (`hidden_rows`), so that the picker keeps its size while it is
        // open.
        let one_line = gui
            .find(NOTE)
            .and_then(|list| Some((list, list.proto.as_deref()?)))
            .map_or(note.height, |(list, proto)| {
                let down = (proto.extent.top - list.extent.top).max(0);
                let choose = strings::bytes(&CHOOSE.replace("{binding}", "A"));
                down + crate::paint::row_height(textures, source, proto, true, &choose)
            });
        let below = if picking {
            one_line
        } else if self.noted.is_empty() {
            0
        } else {
            note_lines
        };
        // Never wider than the drawing.
        let most = (diagram.extent.width - rows.width.max(head.width) - 2 * PANEL_EDGE).max(0);
        // A line of the words under the rows with a button's picture in it
        // stands on one line ("Choose what A does."): the panel is wide
        // enough for it.
        let note_need = gui
            .find(NOTE)
            .and_then(|list| list.proto.as_deref())
            .map_or(0, |proto| {
                let room = crate::paint::row_room(textures, proto, true);
                let widest = (self.noted_pictured.iter())
                    .map(|(words, buttons)| {
                        crate::paint::row_wide(textures, source, proto, words, buttons)
                            .unwrap_or(0.0)
                    })
                    .fold(0.0, f32::max);
                (widest + PICK_END - room).ceil().max(0.0) as i32
            });
        let wider = wider.max(note_need).min(most);
        // The picker is as wide as the panel, and wider where a row of its
        // would not fit, up to the drawing's width: a long name beside a
        // chord ("Saber throw/kata/ranged feat" and "With LB:" in a small
        // window) never runs into it. It keeps clear of its callout where it
        // stands (`picker_place`). Where a row still does not fit with
        // "Current", "Current" is left out: the row the slot has is marked
        // by its colour too, and a long name ("Swap to previous
        // interaction") never runs under it.
        let wide = match pick_need {
            Some(need) => wider.max(need.min(most)),
            None => wider,
        };
        let bare = rows.width.max(head.width) + 2 * PANEL_EDGE;
        // Without its rows: its heading, its words under them and its
        // edges.
        // The picker's section filter stands between its heading and its
        // rows (`section_filter`).
        let filter_tall = if picking { row + FILTER_ROOM } else { 0 };
        let fixed = head.height
            + below
            + 3 * PANEL_EDGE
            + filter_tall
            + if picking { 2 * PICK_RULE_ROOM } else { 0 };
        // In the callout's own column, on the callout's side of the
        // controller, which stays in view: under the callout's words, or
        // over them where there is no room under. Its edge is in line
        // with the end of the words that is at their leader.
        let [l, t, w, h] = label.rect.map(|number| number.round() as i32);
        let leftward = match label.side {
            Side::Left => true,
            Side::Right => false,
            Side::Top => l + w / 2 < diagram.extent.left + diagram.extent.width / 2,
        };
        let d = diagram.extent;
        let within =
            |wanted: i32, from: i32, room: i32, size: i32| wanted.min(from + room - size).max(from);
        let under = t + h + PANEL_GAP;
        // The picker may stand past the drawing, over the page's other
        // words and its buttons' row, inside the page's box and the
        // buttons under it: beside its callout, on the drawing's side
        // (`picker_place`), from `PICK_ROWS` to `PICK_ROWS_MOST` rows,
        // never over its callout's words. The callout and the
        // words keep their places while the picker is open, so its size
        // never changes as it scrolls. Where neither holds `PICK_ROWS` the
        // picker stands as the panel does, inside the drawing, as tall as
        // the room there holds.
        // The picker as wide as its rows need where it has a place so, else
        // as wide as it has a place for, else as wide as the panel.
        // The button on the drawing, which the picker keeps clear of.
        let spot = (crate::components::pad_diagram::spots(kind).iter())
            .find(|spot| spot.button.eq_ignore_ascii_case(label.button))
            .map_or([0.0; 4], |spot| {
                let [left, top, wide, _] = plan.pad;
                let [l, t, r, b] = spot.part;
                [
                    left + l * wide,
                    top + t * wide,
                    (r - l) * wide,
                    (b - t) * wide,
                ]
            });
        // Clear of its button at any width first, and over it only where
        // no width is.
        let place = |wider: i32, over: bool| {
            let width = bare + wider;
            picking
                .then(|| picker_place(gui, &label, [l, t, w, h], (spot, over), width, fixed, row))
                .flatten()
        };
        let widths: Vec<i32> = (0..)
            .map(|step| wide - step * WIDTH_STEP)
            .take_while(|tried| *tried > wider)
            .chain([wider])
            .collect();
        let (wider, picked) = [false, true]
            .into_iter()
            .find_map(|over| (widths.iter()).find_map(|tried| Some((*tried, place(*tried, over)?))))
            .map_or((wider, None), |(tried, placed)| (tried, Some(placed)));
        self.short_picks = pick_need.is_some_and(|need| need > wider);
        let width = bare + wider;
        // A row that still does not fit has its action's name cut, so that
        // it never runs into what the row shows at its right.
        self.pick_cut.clear();
        if picking && let Some(proto) = gui.find(PICKS).and_then(|list| list.proto.as_deref()) {
            let room = crate::paint::row_room(textures, proto, false) + wider as f32;
            let mark = [crate::paint::BUTTON_MARK];
            for (name, value, badge) in &self.pick_words {
                let value: &[u8] = if self.short_picks && value.as_slice() == CURRENT.as_bytes() {
                    &[]
                } else {
                    value
                };
                let (pictured, buttons): (&[u8], Vec<String>) = match badge {
                    Some(badge) => (&mark, vec![badge.clone()]),
                    None => (&[], Vec::new()),
                };
                let mut wide = |name: &[u8]| {
                    let words = [name, b"  ", value, pictured].concat();
                    crate::paint::row_wide(textures, source, proto, &words, &buttons)
                        .map_or(0.0, |wide| wide + PICK_END)
                };
                if value.is_empty() || wide(name) <= room {
                    self.pick_cut.push(None);
                    continue;
                }
                let mut kept = name.clone();
                while kept.len() > 1 && wide(&[kept.as_slice(), b"."].concat()) > room {
                    kept.pop();
                }
                kept.push(b'.');
                self.pick_cut.push(Some(kept));
            }
        }
        let shown = match picked {
            Some(placed) => placed.rows,
            // As before: as many rows as the room under or over the callout
            // holds inside the drawing.
            None if picking => {
                let d = diagram.extent;
                let room = (d.top + d.height - (t + h + PANEL_GAP)).max(t - PANEL_GAP - d.top);
                ((room - fixed) / row.max(1)).clamp(PICK_ROWS, PICK_ROWS_MOST)
            }
            None => self.slots.len() as i32,
        };
        let height = fixed + row * shown;
        // The rows a longer question stands over, while it shows.
        let hidden_rows = if picking {
            ((note_lines - below).max(0) + row.max(1) - 1) / row.max(1)
        } else {
            0
        };
        let hidden_rows = hidden_rows.min(shown - 1).max(0);
        let rows_tall = row * (shown - hidden_rows);
        let below = below + row * hidden_rows;
        let over = t - PANEL_GAP - height;
        let column = within(
            if leftward { l + w - width } else { l },
            d.left,
            d.width,
            width,
        );
        // Where the panel stands, and where its notch points: the middle
        // of the words' edge that faces it.
        let (left, top, to) = if let Some(placed) = picked {
            (placed.left, placed.top, placed.to)
        } else if under + height <= d.top + d.height {
            (column, under, [l + w / 2, t + h])
        } else if over >= d.top {
            (column, over, [l + w / 2, t])
        } else {
            // A panel too tall for either stands beside the words, on the
            // controller's side of them.
            let (beside, edge) = if leftward {
                (l + w + PANEL_GAP, l + w)
            } else {
                (l - PANEL_GAP - width, l)
            };
            (
                within(beside, d.left, d.width, width),
                within(t + h / 2 - height / 2, d.top, d.height, height),
                [edge, t + h / 2],
            )
        };
        // The picker's two soft rules (`pick_rules`) have their room: one
        // over the filter, under the heading, and one under the rows.
        let rule_room = if picking { PICK_RULE_ROOM } else { 0 };
        let band = head.height + 2 * PANEL_EDGE + filter_tall + rule_room;
        let drop_rows = (self.section_count as i32).clamp(1, shown.max(1));
        for control in &mut gui.controls {
            // The filter's own box, in from the panel's edges, under its
            // heading.
            let filter_top = top + head.height + PANEL_EDGE + FILTER_ROOM / 2 + rule_room;
            let filter_width = width - 2 * PANEL_EDGE - 2 * FILTER_INSET;
            match control.tag.as_str() {
                super::section_filter::BOX => {
                    move_to(control, left + PANEL_EDGE + FILTER_INSET, filter_top);
                    control.extent.width = filter_width;
                    if let Some(proto) = control.proto.as_deref_mut() {
                        proto.extent.width = filter_width - 8;
                    }
                }
                super::section_filter::DROP | super::section_filter::FILL => {
                    move_to(control, left + PANEL_EDGE + FILTER_INSET, filter_top + row);
                    control.extent.width = filter_width;
                    control.extent.height = row * drop_rows;
                    if let Some(proto) = control.proto.as_deref_mut() {
                        proto.extent.width = filter_width - 8 - SCROLL_ROOM;
                    }
                    if let Some(bar) = control.scrollbar.as_deref_mut() {
                        bar.extent.left =
                            left + PANEL_EDGE + FILTER_INSET + filter_width - bar.extent.width;
                        bar.extent.top = filter_top + row;
                        bar.extent.height = row * drop_rows;
                    }
                }
                _ => {}
            }
        }
        for control in &mut gui.controls {
            match control.tag.as_str() {
                BOX => {
                    control.extent = Rect {
                        left,
                        top,
                        width,
                        height,
                    };
                }
                HEAD => {
                    move_to(control, left + PANEL_EDGE, top + PANEL_EDGE);
                    widen(control, wider);
                }
                tag if tag == list => {
                    move_to(control, left + PANEL_EDGE, top + band);
                    // The picker's list as wide as the panel too, its
                    // scroll bar still at its right end.
                    widen(control, wider);
                    // Exactly its rows tall, whatever the window's size
                    // made of the layout's height.
                    control.extent.height = rows_tall;
                    if let Some(bar) = control.scrollbar.as_deref_mut() {
                        bar.extent.left += wider;
                        bar.extent.height = rows_tall;
                    }
                }
                NOTE => {
                    move_to(
                        control,
                        left + PANEL_EDGE,
                        top + band + rows_tall + rule_room,
                    );
                    widen(control, wider);
                    control.extent.height = below;
                }
                _ => {}
            }
        }
        // The picker's heading leaves out the button's name where it and
        // the switch at its right would not fit side by side.
        self.short_head = picking
            && gui
                .find(HEAD)
                .and_then(|head| head.proto.as_deref())
                .zip(self.pick_words.last())
                .is_some_and(|(proto, (text, _, badge))| {
                    let room = crate::paint::row_room(textures, proto, false);
                    let words = crate::paint::row_wide(textures, source, proto, text, &[]);
                    let switch = crate::paint::aside_row_wide(
                        textures,
                        source,
                        proto,
                        (
                            super::key_mapping::SWITCH_ALL[0].as_bytes(),
                            super::key_mapping::WITH_GUNS.as_bytes(),
                            badge.as_deref(),
                        ),
                    );
                    words
                        .zip(switch)
                        .is_some_and(|(words, switch)| words + switch > room)
                });
        // The panel is drawn over everything else of the page: the picker
        // may stand over its name, its description and its buttons' row,
        // which the layout draws after the drawing. The drawing draws the
        // panel's dark fill (`pad_diagram::Shown::panel`), so those are
        // drawn before it, and the panel's own controls last.
        let (panel, rest): (Vec<Control>, Vec<Control>) = std::mem::take(&mut gui.controls)
            .into_iter()
            .partition(|control| {
                [BOX, HEAD, SLOTS, PICKS, NOTE].contains(&control.tag.as_str())
                    || super::section_filter::TAGS.contains(&control.tag.as_str())
            });
        let (drawing, page): (Vec<Control>, Vec<Control>) = rest
            .into_iter()
            .partition(|control| control.tag == "PAD_DIAGRAM" || control.tag.starts_with(CALLOUT));
        gui.controls = page.into_iter().chain(drawing).chain(panel).collect();
        self.panel = Some([left, top, width, height, band, to[0], to[1]]);
        let inside = left + PANEL_EDGE;
        super::section_filter::fit_box(gui, textures, source, &self.section_names, inside);
        self.filter_labels =
            super::section_filter::labels(gui, textures, source, &self.section_names);
        super::section_filter::widen(gui, textures, source, &self.section_names, inside);
        self.drop_labels =
            super::section_filter::drop_labels(gui, textures, source, &self.section_names);
        let foot = gui
            .find(PICKS)
            .map(|list| list.extent.top + list.extent.height);
        if let Some(foot) = foot {
            super::section_filter::fit_drop(gui, self.section_names.len(), foot);
        }
        if let Some(right) = super::section_filter::rows_right(gui, PICKS) {
            super::section_filter::fill_to(gui, right);
        }
    }

    fn cursor_to(&mut self, _: &ViewModel) -> Option<(&'static str, usize)> {
        if self.filter.open {
            return self.filter.cursor_to();
        }
        Some((self.open_list()?, self.cursor?))
    }

    fn jump_to(&mut self, _: &ViewModel) -> Option<(&'static str, usize, usize)> {
        self.filter.jump_to(PICKS)
    }

    /// The picker's section filter's arrows and its lit heading
    /// (`section_filter::quads`).
    fn quads(
        &self,
        gui: &Gui,
        vm: &ViewModel,
        painter: &mut crate::paint::Painter,
    ) -> Vec<crate::draw::Quad> {
        if !matches!(self.edit, Edit::Picker { .. }) {
            return Vec::new();
        }
        let mut quads = super::section_filter::quads(
            gui,
            &self.filter,
            &self.pick_sections(vm),
            PICKS,
            vm.pad_playing,
            painter,
        );
        let [r, g, b] = painter.interface_colour();
        let grain = painter.textures.sizing().pixel;
        for rule in pick_rules(gui, grain) {
            quads.push(crate::draw::Quad::solid(rule, [r, g, b, PICK_RULE_ALPHA]));
        }
        quads
    }

    fn list_scrolled(&mut self, list: &str, first: usize, row: usize) {
        if list == PICKS {
            self.filter.listed(first, row);
        } else if list == super::section_filter::DROP {
            self.filter.drop_scrolled(row);
        }
    }

    /// In the picker, Y opens its section filter and the triggers jump it a
    /// section (`section_filter`).
    fn pad_hints(&self, vm: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        if self.edit == Edit::Browse
            && let Some(undo) = &self.undo
        {
            return Some(vec![(&["North"], strings::bytes(&undo.hint(vm)))]);
        }
        // The panel has no hints of its own: RB's, where it shows the row
        // on the Bindings tab, is the stack's (`tab_carry`).
        if matches!(self.edit, Edit::Panel { .. }) {
            return Some(Vec::new());
        }
        if !matches!(self.edit, Edit::Picker { .. }) {
            return None;
        }
        // While its dropdown is open, the triggers wait for it to close.
        if self.filter.open {
            return Some(vec![(
                &[super::section_filter::BUTTON],
                strings::bytes(super::section_filter::OPEN_HINT),
            )]);
        }
        let hints = vec![
            super::key_mapping::switch_hint(vm),
            (
                &[super::section_filter::BUTTON],
                strings::bytes(super::section_filter::OPEN_HINT),
            ),
            (
                &["LeftTrigger2", "RightTrigger2"],
                strings::bytes(super::section_filter::JUMP_HINT),
            ),
        ];
        Some(hints)
    }

    fn pad_hint_shorter(&self, words: &[u8]) -> Vec<Vec<u8>> {
        super::key_mapping::switch_hint_shorter(words)
    }

    fn focus_to(&mut self, _: &ViewModel) -> Option<String> {
        self.focus_next.take()
    }

    /// Under a panel only its list takes the focus. The controller type's
    /// words take it never: they are the hints' line, which a click steps.
    fn takes_focus(&self, tag: &str, _: &ViewModel) -> bool {
        if tag == TYPE_BUTTON {
            return false;
        }
        if self.filter.open {
            return tag == super::section_filter::DROP;
        }
        match self.open_list() {
            Some(list) => {
                tag == list
                    || [
                        super::section_filter::BOX,
                        super::section_filter::PREV_ARROW,
                        super::section_filter::NEXT_ARROW,
                    ]
                    .contains(&tag)
            }
            None => !super::section_filter::TAGS.contains(&tag),
        }
    }

    /// The hints name A by what it does: Apply preset, or Save current
    /// bindings here on an empty slot, Edit on a button's callout, Change on a slot and
    /// Bind on an action.
    fn select_hint(&self, focus: &str, vm: &ViewModel) -> Option<String> {
        let hint = match focus {
            "BTN_APPLY" => Foot::new(vm, self.page(vm)).apply_hint(),
            SAVE_NEW_BUTTON => SAVE_NEW,
            SLOTS => CHANGE_HINT,
            PICKS => BIND_HINT,
            _ if focus.starts_with(CALLOUT) => EDIT_HINT,
            _ => return None,
        };
        Some(hint.to_string())
    }

    /// The pad's X deletes a saved preset. The button is hidden on every
    /// other page, so X does nothing there.
    fn pad_x(&self) -> Option<&str> {
        (self.edit == Edit::Browse && !self.modified).then_some("BTN_DELETE")
    }

    /// A tap of the pad's Y renames a saved preset. The Rename button is
    /// hidden on every other page, and on a page with edits, so Y does
    /// nothing there; held there, it discards or restores (`raw`).
    fn second(&self) -> Option<&str> {
        (self.edit == Edit::Browse).then_some("BTN_RENAME")
    }

    fn first_focuses(&self, _: &ViewModel) -> Vec<String> {
        match self.open_list() {
            Some(list) => vec![list.to_string()],
            None => (self.focus_next.clone().into_iter())
                .chain(["BTN_APPLY".to_string()])
                .collect(),
        }
    }
}

/// What the question before the saved preset `number` is replaced is
/// opened for, with what goes on after the save.
pub fn overwrite_word(number: usize, then: &Then) -> String {
    format!("{OVERWRITE_WORD}{};{}", custom_name(number), then.word())
}

/// What a question is opened for (`CONFIRM`): one of these and the
/// preset's settings name. A replaced preset's name is followed by what
/// goes on after the save (`Then::word`).
pub(super) const REVERT_WORD: &str = "revert:";
const SAVE_WORD: &str = "save:";
const DELETE_WORD: &str = "delete:";
const OVERWRITE_WORD: &str = "overwrite:";
pub(super) const DISCARD_WORD: &str = "discard:";
/// Mouse and Keyboard's Discard changes, with the settings it puts back
/// (`key_mapping::read_words`).
pub(super) const KEYS_DISCARD_WORD: &str = "keys_discard:";

/// What the Layout tab's page or the Bindings tab has to throw away: the
/// edits not yet saved of a preset, or on the modified page (bindings that
/// match no preset) the changes since the preset they came from. A hold of
/// the pad's Y, the button or Enter on it asks first (`CONFIRM`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Undo {
    Discard(String),
    Restore(String),
}

impl Undo {
    /// The button's words, with shorter ones where they do not fit.
    pub(super) fn state(&self, vm: &ViewModel) -> ControlState {
        match self {
            Undo::Discard(_) => one_line(ControlState {
                shorter: vec![strings::bytes(DISCARD_SHORT)],
                ..words_state(DISCARD_BUTTON)
            }),
            Undo::Restore(preset) => one_line(ControlState {
                shorter: vec![
                    strings::bytes(RESTORE_SHORT),
                    strings::bytes(RESTORE_SHORTEST),
                ],
                ..words_state(&RESTORE.replace("{preset}", &title_of(vm, preset)))
            }),
        }
    }

    /// The hint for the hold of Y that does it.
    pub(super) fn hint(&self, vm: &ViewModel) -> String {
        match self {
            Undo::Discard(_) => HOLD_DISCARD.to_string(),
            Undo::Restore(preset) => {
                let title = title_of(vm, preset);
                if title.len() > HOLD_NAME_LONGEST {
                    HOLD_RESTORE_SHORT.to_string()
                } else {
                    HOLD_RESTORE.replace("{preset}", &title)
                }
            }
        }
    }

    /// The question first.
    pub(super) fn ask(&self) -> Intent {
        let word = match self {
            Undo::Discard(preset) => format!("{DISCARD_WORD}{preset}"),
            Undo::Restore(preset) => format!("{REVERT_WORD}{preset}"),
        };
        Intent::OpenFor(CONFIRM, word)
    }
}

/// What saves the edits not yet saved of `preset`: into it, a custom
/// preset; a built-in one's into the first empty slot, which is applied
/// ("Save as Custom #1"), or with every slot full into a slot the player
/// picks (`pad_unsaved::SaveAs`, which says the slots are full).
pub(super) fn pending_saving(vm: &ViewModel, preset: &str) -> Saving {
    if custom_number(preset).is_some() {
        return Saving::Into(preset.to_string());
    }
    new_saving(vm)
}

/// Where edits go that are saved as a new preset: the first empty slot,
/// or with every slot full the save box.
pub(super) fn new_saving(vm: &ViewModel) -> Saving {
    match super::key_mapping::custom_free(vm) {
        Some(number) => Saving::NewSlot(number),
        None => Saving::ToSlot { pending: true },
    }
}

/// "Save as new", beside Save, for a custom preset's edits not yet
/// saved: they go to the first empty slot, which is applied, and the
/// preset edited stays as it was. None for a built-in preset's, whose
/// one button saves as a new preset already, and with no edits.
pub(super) fn save_new(vm: &ViewModel) -> Option<Saving> {
    let (preset, _) = vm.pad_pending.as_ref()?;
    custom_number(preset)?;
    Some(new_saving(vm))
}

/// "Save as new preset"'s shorter words, longest first.
fn save_new_shorter() -> Vec<Vec<u8>> {
    [SAVE_NEW_SHORTER, SAVE_NEW_SHORT, SAVE_NEW_SHORTEST]
        .map(strings::bytes)
        .to_vec()
}

/// "Save as new"'s button.
pub(super) fn save_new_state(saving: Option<&Saving>) -> ControlState {
    one_line(ControlState {
        hidden: saving.is_none(),
        shorter: save_new_shorter(),
        ..words_state(SAVE_NEW)
    })
}

/// The edits not yet saved saved into the empty slot `number`, which is
/// then applied: both tabs show it.
pub(super) fn save_new_slot(number: usize, out: &mut Vec<Intent>) {
    let preset = custom_name(number);
    out.push(Intent::Setting(PAD_PENDING_SAVE.into(), preset.clone()));
    out.push(Intent::Setting(PAD_PRESET.into(), preset));
}

/// Applies the preset `preset` (by its settings name), as a page's Apply
/// does. The preset in use is applied already. Bindings that match no
/// preset would be lost, so the player is asked about them first.
pub(super) fn apply_preset(vm: &ViewModel, preset: &str, out: &mut Vec<Intent>) {
    if vm.pad_preset == preset || vm.pad_matched.iter().any(|name| name == preset) {
        return;
    }
    if vm.pad_preset.is_empty() {
        out.push(Intent::OpenFor(
            SAVE_AS,
            Then::Apply(preset.to_string()).word(),
        ));
    } else {
        out.push(Intent::Setting(PAD_PRESET.into(), preset.to_string()));
    }
}

/// The longest name of a preset the hold's hint names in full.
const HOLD_NAME_LONGEST: usize = 12;

fn title_of(vm: &ViewModel, preset: &str) -> String {
    preset_title(vm, preset).unwrap_or_else(|| preset.to_string())
}

/// What the Save button of the Layout tab's page or the Bindings tab does,
/// where it saves: a saved preset's edits into it, a built-in one's or the
/// modified page's into a slot the player picks; or nothing, greyed, as
/// the bindings shown are the preset in use with no edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Saving {
    Into(String),
    ToSlot {
        pending: bool,
    },
    Active,
    /// A built-in preset's edits saved into the first empty slot (by its
    /// number), which is applied: "Save as Custom #1". Also "Save as
    /// new" for a custom preset's edits (`save_new`).
    NewSlot(usize),
}

impl Saving {
    pub(super) fn state(&self) -> ControlState {
        one_line(self.words())
    }

    fn words(&self) -> ControlState {
        match self {
            Saving::Into(_) => words_state(SAVE_EDITS),
            Saving::ToSlot { pending: false } => ControlState {
                shorter: vec![strings::bytes(SAVE_CUSTOM_SHORT)],
                ..words_state(SAVE_CUSTOM)
            },
            // The focus may rest on it, but A does nothing on it and the
            // hints name no A for it.
            Saving::Active => ControlState {
                look: Look {
                    greyed: true,
                    ..Look::default()
                },
                shorter: vec![strings::bytes(PRESET_ACTIVE_SHORT)],
                ..words_state(PRESET_ACTIVE)
            },
            // One concept everywhere: Save as new is the first empty slot.
            Saving::NewSlot(_) | Saving::ToSlot { pending: true } => ControlState {
                shorter: save_new_shorter(),
                ..words_state(SAVE_NEW)
            },
        }
    }

    pub(super) fn press_with(&self, _: &ViewModel, out: &mut Vec<Intent>) {
        match self {
            Saving::Into(preset) => {
                out.push(Intent::Setting(PAD_PENDING_SAVE.into(), preset.clone()));
            }
            Saving::ToSlot { pending: true } => {
                out.push(Intent::OpenFor(SAVE_AS, Then::Pending.word()));
            }
            Saving::ToSlot { pending: false } => {
                out.push(Intent::OpenFor(SAVE_AS, Then::Nothing.word()));
            }
            Saving::Active => {}
            Saving::NewSlot(number) => save_new_slot(*number, out),
        }
    }

    /// The hint for A on it: none while it does nothing.
    pub(super) fn hint(&self) -> &'static str {
        match self {
            Saving::Into(_) => SAVE_EDITS,
            Saving::ToSlot { pending: false } => SAVE_CUSTOM,
            Saving::ToSlot { pending: true } | Saving::NewSlot(_) => SAVE_NEW,
            Saving::Active => "",
        }
    }
}

/// What a question asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Save,
    Delete,
    Overwrite(Then),
    Revert,
    Discard,
    /// Default on the Bindings tab, for the preset named (none: the
    /// bindings in use).
    Default,
    /// Mouse and Keyboard's edits not yet saved, with the settings Yes
    /// puts back.
    KeysDiscard(Vec<(String, String)>),
}

/// A question before the presets change something that is not undone:
/// - Save, into an empty slot. Yes saves the bindings in use as that
///   slot's preset, and the presets screen stays open on it.
/// - Delete, of a saved preset. Yes empties its slot, and the presets
///   screen stays open on it.
/// - Overwrite, from the save box (`pad_unsaved::SaveAs`). Yes saves the
///   bindings in use over that saved preset and closes the save box too.
///
/// - Revert, of the modified page. Yes applies the page's own preset.
/// - Discard, of the edits not yet saved. Yes drops them.
/// - Discard changes on Mouse and Keyboard. Yes puts back its settings as
///   they were when it opened or was last saved.
///
/// No, or Back, closes the question alone.
pub struct Confirm {
    asked: Asked,
    preset: String,
    message: super::message::Message,
}

impl Confirm {
    /// For what `word` says: `save:custom_1`, `delete:custom_2`,
    /// `overwrite:custom_2;leave`, `discard:default`.
    pub fn new(word: &str, vm: &ViewModel) -> Option<Confirm> {
        if let Some(words) = word.strip_prefix(KEYS_DISCARD_WORD) {
            return Some(Confirm {
                asked: Asked::KeysDiscard(super::key_mapping::read_words(words)),
                preset: String::new(),
                message: super::message::Message::new(super::key_mapping::KBM_ASK_DISCARD),
            });
        }
        if let Some(preset) = word.strip_prefix(DEFAULT_WORD) {
            let ask = match preset_title(vm, preset) {
                Some(title) => ASK_DEFAULT.replace("{preset}", &title),
                None => ASK_DEFAULT_IN_USE.to_string(),
            };
            return Some(Confirm {
                asked: Asked::Default,
                preset: preset.to_string(),
                message: super::message::Message::new(&ask),
            });
        }
        if let Some(rest) = word.strip_prefix(OVERWRITE_WORD) {
            let (preset, then) = rest.split_once(';')?;
            let title = preset_title(vm, preset)?;
            return Some(Confirm {
                asked: Asked::Overwrite(Then::read(then)),
                preset: preset.to_string(),
                message: super::message::Message::new(&ASK_OVERWRITE.replace("{preset}", &title)),
            });
        }
        if let Some(preset) = word.strip_prefix(DELETE_WORD) {
            let number = custom_number(preset)?;
            return Some(Confirm {
                asked: Asked::Delete,
                preset: preset.to_string(),
                message: super::message::Message::new(&ask_delete(vm, number)),
            });
        }
        let (asked, preset, ask) = [
            (Asked::Save, SAVE_WORD, ASK_SAVE),
            (Asked::Revert, REVERT_WORD, ASK_RESTORE),
            (Asked::Discard, DISCARD_WORD, ASK_DISCARD),
        ]
        .into_iter()
        .find_map(|(asked, start, ask)| Some((asked, word.strip_prefix(start)?, ask)))?;
        let title = preset_title(vm, preset)?;
        Some(Confirm {
            asked,
            preset: preset.to_string(),
            message: super::message::Message::new(&ask.replace("{preset}", &title)),
        })
    }
}

/// The question before the saved preset `number` is deleted: "Are you
/// sure you want to delete custom preset #1?", with the name the player
/// gave it after the number where it has one: `... custom preset #1,
/// "Duel"?`.
pub fn ask_delete(vm: &ViewModel, number: usize) -> String {
    let title = custom_title(vm, number);
    let ask = if title == slot_name(number) {
        ASK_DELETE.to_string()
    } else {
        ASK_DELETE_NAMED.replace("{name}", &title)
    };
    ask.replace("{number}", &number.to_string())
}

impl Screen for Confirm {
    fn id(&self) -> ScreenId {
        ScreenId(CONFIRM)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match (control.tag.as_str(), &self.asked) {
            ("BTN_OK", _) => words_state(strings::YES),
            ("BTN_CANCEL", _) => words_state(strings::NO),
            _ => self.message.state(control, vm),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_OK" => {
                out.push(Intent::Close);
                match &self.asked {
                    Asked::Save => {
                        out.push(Intent::Setting(PAD_PRESET_SAVE.into(), self.preset.clone()));
                    }
                    Asked::Delete => {
                        out.push(Intent::Setting(
                            PAD_PRESET_DELETE.into(),
                            self.preset.clone(),
                        ));
                    }
                    Asked::Overwrite(then) => super::pad_unsaved::saved(&self.preset, then, out),
                    // The stored preset applied puts its bindings back.
                    Asked::Revert => {
                        out.push(Intent::Setting(PAD_PRESET.into(), self.preset.clone()));
                    }
                    Asked::Discard => {
                        out.push(Intent::Setting(PAD_PENDING_DISCARD.into(), String::new()));
                    }
                    Asked::Default => out.extend(super::key_mapping::defaults(vm, &self.preset)),
                    Asked::KeysDiscard(before) => out.extend(super::key_mapping::restored(before)),
                }
            }
            "BTN_CANCEL" => out.push(Intent::Close),
            _ => {}
        }
    }

    /// The pad's X does nothing here. The hint bar names A alone, and a
    /// stray X must not save, replace or discard anything.
    fn key(&mut self, key: crate::input::Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        key == crate::input::Key::Primary
    }

    /// No is focused first, so that a stray press changes nothing.
    fn first_focus(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }

    fn fit_drawn(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        // Wider before its words wrap, as the boxes about edits not yet
        // saved are (`pad_unsaved`).
        self.message.widen_first(
            gui,
            textures,
            source,
            super::pad_unsaved::MOST_LINES,
            super::pad_unsaved::WIDEST,
        );
        self.message.fit_drawn(gui, textures, source);
    }
}

/// The box that renames a saved custom preset (`RENAME`), in KOTOR's box
/// for a save's name (`savename`). It opens holding the preset's name, and
/// what is typed goes after it, on the keyboard as on the pad, as in the
/// save's rename box (`NameBox::holding`). OK keeps the name
/// typed (`PAD_PRESET_RENAME`); an empty one gives the slot its own name
/// back ("Custom #2"). Cancel and Back change nothing.
///
/// While a pad plays, the pad's keyboard stands under the box, as under
/// the save's rename box (`save_groups::NameBox`), and the focus starts on
/// its first letter key. Its keys, and the pad's X (a letter taken away)
/// and Y (a space typed), edit the name's end. Done does what OK does.
/// Without a pad, the pad's X and Y do nothing here. A pad's player also
/// gets Steam's keyboard on the screen where Steam shows one (`typing`).
pub struct Rename {
    number: usize,
    named: super::save_groups::NameBox,
    /// OK or Cancel was pressed, and the box is closing. A second press in
    /// the same frame (Enter and A at once) does nothing, so that it
    /// neither renames twice nor closes the presets under the box.
    done: bool,
}

impl Rename {
    /// For the saved preset `word` names (`custom_2`). An empty slot or a
    /// built-in preset has no name to change.
    pub fn new(word: &str, vm: &ViewModel) -> Option<Rename> {
        let number = custom_number(word).filter(|number| custom_saved(vm, *number))?;
        let mut name = EditBox::new(PRESET_NAME_LONGEST);
        name.set(&custom_title(vm, number));
        Some(Rename {
            number,
            named: super::save_groups::NameBox::of(name),
            done: false,
        })
    }

    /// OK: the name typed kept, once.
    fn ok(&mut self, out: &mut Vec<Intent>) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        out.push(Intent::Close);
        out.push(Intent::Setting(
            PAD_PRESET_RENAME.into(),
            rename_word(self.number, &self.named.name.as_str()),
        ));
    }
}

impl Screen for Rename {
    fn id(&self) -> ScreenId {
        ScreenId(RENAME)
    }

    fn layout(&self) -> &str {
        "savename"
    }

    /// The keyboard's Done is always there: an empty name gives the slot
    /// its own name back.
    fn state(&self, control: &Control, _: &ViewModel) -> ControlState {
        if let Some(state) = self.named.state(&control.tag, true) {
            return state;
        }
        match control.tag.as_str() {
            "LBL_TITLE" => words_state(RENAME_TITLE),
            "BTN_OK" => words_state(strings::OK),
            "BTN_CANCEL" => words_state(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if self.done {
            return;
        }
        match self.named.press(tag) {
            Some(Pressed::Done) => return self.ok(out),
            Some(Pressed::Typed) => return,
            None => {}
        }
        match tag {
            "BTN_OK" => self.ok(out),
            "BTN_CANCEL" => {
                self.done = true;
                out.push(Intent::Close);
            }
            _ => {}
        }
    }

    /// Back closes the box as Cancel does, once.
    fn back(&mut self, out: &mut Vec<Intent>) {
        if !std::mem::replace(&mut self.done, true) {
            out.push(Intent::Close);
        }
    }

    /// While a pad plays, its X takes a letter away and its Y types a
    /// space (`keyboard`). Either way they stop here, so that they never
    /// reach a button of the box, or the presets' Delete and Rename.
    fn key(&mut self, key: Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        let pad_key = matches!(key, Key::Primary | Key::Second);
        if pad_key && !self.done && self.named.pad() {
            self.named.key(key);
        }
        pad_key
    }

    /// X and Y named by what they do while a pad plays.
    fn pad_hints(&self, _: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        self.named.pad_hints()
    }

    fn edit(&mut self, tag: &str) -> Option<&mut EditBox> {
        (tag == "EDITBOX").then_some(&mut self.named.name)
    }

    fn typing(&self) -> Option<&str> {
        Some("EDITBOX")
    }

    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        self.named.window(vm);
    }

    fn reshapes(&mut self) -> bool {
        self.named.reshapes()
    }

    fn shape(&self, gui: &mut Gui) {
        self.named.shape(gui);
    }

    fn first_focus(&self) -> Option<&str> {
        Some(self.named.first_focus("BTN_OK"))
    }
}

/// The colour of what a preset binds otherwise than Default, in the game
/// whose screens show (`pad_diagram::preset_colour`).
pub fn preset_tint(vm: &ViewModel) -> [f32; 3] {
    let game = vm.session.campaign.unwrap_or(vfs::Game::Kotor1);
    crate::components::pad_diagram::preset_colour(crate::paint::Palette::of(game).base)
}

/// Where the picker stands (`picker_place`): its left edge and its top,
/// the point of its callout's words its notch points at, and how many
/// rows it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Placed {
    left: i32,
    top: i32,
    to: [i32; 2],
    rows: i32,
}

/// Where the picker stands (`fit_drawn`) for the callout `label`, whose
/// words are at `[l, t, w, h]` and whose button on the drawing is at
/// `button` (left, top, width, height), with `over_button` where it may
/// stand over the button, `width` wide and `fixed` tall
/// without its rows, which are `row` tall each.
///
/// Beside the callout, on the drawing's side of it: a callout of the left
/// column opens to its right, toward the controller, one of the right
/// column to its left, and one over the controller to the side with more
/// room. Centred on the callout's words across, kept inside the page's box
/// (`LBL_BOX`) and down over the buttons' row under it (`BTN_BACK`'s
/// foot), as tall as that lets it be, from `PICK_ROWS` to
/// `PICK_ROWS_MOST` rows. It may stand over the drawing, the other
/// callouts, the description and the buttons, and over its own leader,
/// but never over its callout's words, nor over its button where it can
/// help it: next to the words where the button is clear of it, else past
/// the button, else next to the words over the button. The other side
/// only where the drawing's side has no room for it, and under or over
/// the words in their column only where neither side has. `None` where no
/// place holds `PICK_ROWS`. A layout with no page box keeps it inside the
/// drawing.
fn picker_place(
    gui: &Gui,
    label: &crate::components::pad_diagram::Label,
    [l, t, w, h]: [i32; 4],
    (button, over_button): ([f32; 4], bool),
    width: i32,
    fixed: i32,
    row: i32,
) -> Option<Placed> {
    // A layout with no page box (the probes') keeps it in the drawing.
    let (page, foot) = match gui.find("LBL_BOX") {
        Some(page) => {
            let page = page.extent;
            let foot = (gui.find("BTN_BACK"))
                .map_or(0, |back| back.extent.top + back.extent.height)
                .max(page.top + page.height)
                .min(gui.extent.height);
            (page, foot)
        }
        None => {
            let drawing = gui.find("PAD_DIAGRAM")?.extent;
            (drawing, drawing.top + drawing.height)
        }
    };
    let (from, to) = (
        page.left.max(0),
        (page.left + page.width).min(gui.extent.width),
    );
    if to - from < width {
        return None;
    }
    let rows_in = |room: i32| (room - fixed) / row.max(1);
    let tall = |rows: i32| fixed + row * rows;
    // Beside: as tall as the page, centred on the words.
    let rows = rows_in(foot - page.top).min(PICK_ROWS_MOST);
    let top = (t + h / 2 - tall(rows) / 2)
        .min(foot - tall(rows))
        .max(page.top);
    let [bl, bt, bw, bh] = button;
    let clear = LEADER_CLEAR.ceil() as i32;
    let (bl, bt, br, bb) = (
        bl.floor() as i32 - clear,
        bt.floor() as i32 - clear,
        (bl + bw).ceil() as i32 + clear,
        (bt + bh).ceil() as i32 + clear,
    );
    // Whether a box `left` across, as tall as `rows` from `top`, stays in
    // the page and off the words and the button.
    let fits_over = |left: i32, top: i32, rows: i32, button: bool| {
        let (right, bottom) = (left + width, top + tall(rows));
        let off = |[l, t, r, b]: [i32; 4]| right <= l || left >= r || bottom <= t || top >= b;
        left >= from
            && right <= to
            && off([l, t, l + w, t + h])
            && (button || off([bl, bt, br, bb]))
    };
    let fits = |left: i32, top: i32, rows: i32| fits_over(left, top, rows, false);
    let gap = PANEL_GAP.max(PANEL_EDGE);
    // To the right of the words: next to them, else past the button where
    // it stands to their right; and to their left the same way.
    let rightward = [l + w + gap, br + gap];
    let leftward = [l - gap - width, bl - gap - width];
    let toward_drawing = match label.side {
        Side::Left => true,
        Side::Right => false,
        // A callout over the controller: the side with more room.
        Side::Top => to - (l + w) >= l - from,
    };
    let (first, second) = if toward_drawing {
        (rightward, leftward)
    } else {
        (leftward, rightward)
    };
    let edge = |left: i32| if left >= l + w { l + w } else { l };
    // Over the button only where no place beside the words is clear of
    // it (D-pad down's at 800x600, whose button stands by its words): next
    // to the words on the drawing's side.
    let beside = (first.into_iter().chain(second))
        .find(|left| fits(*left, top, rows))
        .or_else(|| {
            (first.into_iter().chain(second))
                .find(|left| over_button && fits_over(*left, top, rows, true))
        })
        .map(|left| Placed {
            left,
            top,
            to: [edge(left), t + h / 2],
            rows,
        });
    if let Some(beside) = beside.filter(|beside| beside.rows >= PICK_ROWS) {
        return Some(beside);
    }
    if !over_button {
        return None;
    }
    // The last resort: in the words' column, under them or over them,
    // whichever holds more rows, clear of the button.
    let left = (if label.side == Side::Left {
        l + w - width
    } else {
        l
    })
    .min(to - width)
    .max(from);
    let under_top = t + h + PANEL_GAP;
    let under = (PICK_ROWS..=rows_in(foot - under_top).min(PICK_ROWS_MOST))
        .rev()
        .find(|rows| fits(left, under_top, *rows))
        .unwrap_or(0);
    let bottom = t - PANEL_GAP;
    let over = (PICK_ROWS..=rows_in(bottom - page.top).min(PICK_ROWS_MOST))
        .rev()
        .find(|rows| fits(left, bottom - tall(*rows), *rows))
        .unwrap_or(0);
    let column = if under >= over {
        Placed {
            left,
            top: under_top,
            to: [l + w / 2, t + h],
            rows: under,
        }
    } else {
        Placed {
            left,
            top: bottom - tall(over),
            to: [l + w / 2, t],
            rows: over,
        }
    };
    (column.rows >= PICK_ROWS).then_some(column)
}

/// The picker's two soft rules (`PICK_RULE_ROOM`), as wide as its rows and
/// short of its scroll bar: one under its heading ("A button: Tap"), over
/// its section filter, and one in the middle of the room between its last
/// row shown and its words under them. The lower one moves up with the
/// words where a longer question stands over the last rows, as the list
/// is then shorter. Each `[left, top, width, height]` in layout pixels,
/// its top and thickness on whole physical pixels of the display, `grain`
/// layout pixels each (`draw::Sizing::pixel`), so that the two are drawn
/// alike: unsnapped, one could cover a pixel fewer than the other.
pub fn pick_rules(gui: &Gui, grain: f32) -> Vec<[f32; 4]> {
    let grain = if grain > 0.0 { grain } else { 1.0 };
    let thick = (PICK_RULE_THICK / grain).round().max(1.0) * grain;
    let Some(list) = gui.find(PICKS) else {
        return Vec::new();
    };
    let Some(proto) = list.proto.as_deref() else {
        return Vec::new();
    };
    let left = proto.extent.left as f32;
    let mut right = (proto.extent.left + proto.extent.width) as f32;
    if let Some(bar) = list.scrollbar.as_deref() {
        right = right.min(bar.extent.left as f32 - 2.0);
    }
    let rule = |middle: f32| {
        [
            left,
            ((middle - thick / 2.0) / grain).round() * grain,
            (right - left).max(0.0),
            thick,
        ]
    };
    let mut rules = Vec::new();
    if let (Some(head), Some(filter)) = (gui.find(HEAD), gui.find(super::section_filter::BOX)) {
        let foot = (head.extent.top + head.extent.height) as f32;
        rules.push(rule((foot + filter.extent.top as f32) / 2.0));
    }
    let foot = (list.extent.top + list.extent.height) as f32;
    rules.push(rule(foot + PICK_RULE_ROOM as f32 / 2.0));
    rules
}

/// How long a save's note shows at the hint bar's left end, the last part
/// of it fading, and how long the button that saved lights.
const SAVED_SECONDS: f32 = 3.0;
const SAVED_FADE: f32 = 0.6;
const FLASH_SECONDS: f32 = 0.35;

/// The note a save on the controller menu leaves at the hint bar's left
/// end (`Screen::hint_note`), the same on the Layout and Bindings tabs, and
/// the light of their Save button (Preset active once saved). Each tab
/// notes a save it has not seen (`ViewModel::pad_saved`), so a tab opened
/// after it shows none. The next press or key ends the note.
#[derive(Debug, Clone, Default)]
pub(super) struct SavedNote {
    seen: u32,
    words: String,
    left: f32,
    flash: f32,
}

impl SavedNote {
    pub(super) fn new(vm: &ViewModel) -> SavedNote {
        SavedNote {
            seen: vm.pad_saved.as_ref().map_or(0, |(count, _, _)| *count),
            ..SavedNote::default()
        }
    }

    /// Notes a new save, on the Layout tab (`layout`) or the Bindings tab.
    pub(super) fn watch(&mut self, vm: &ViewModel, layout: bool) {
        let Some((count, how, preset)) = &vm.pad_saved else {
            self.seen = 0;
            return;
        };
        if *count == self.seen {
            return;
        }
        self.seen = *count;
        self.words = saved_words(vm, *how, preset, layout);
        self.left = SAVED_SECONDS;
        self.flash = FLASH_SECONDS;
    }

    pub(super) fn tick(&mut self, dt: f32) {
        self.left = (self.left - dt).max(0.0);
        self.flash = (self.flash - dt).max(0.0);
    }

    /// The next action ends the note (the light runs its course).
    pub(super) fn clear(&mut self) {
        self.left = 0.0;
    }

    pub(super) fn hint(&self) -> Option<(Vec<u8>, f32)> {
        (self.left > 0.0).then(|| {
            (
                strings::bytes(&self.words),
                (self.left / SAVED_FADE).min(1.0),
            )
        })
    }

    /// Whether the Save button lights.
    pub(super) fn flashing(&self) -> bool {
        self.flash > 0.0
    }

    /// The Save button's state `state` lit while it flashes: as focused,
    /// not greyed.
    pub(super) fn lit(&self, mut state: ControlState) -> ControlState {
        if self.flashing() {
            state.focused = true;
            state.look.greyed = false;
        }
        state
    }
}

/// A save's note: into a custom preset, "Saved to Custom #1." (a renamed
/// one by its name in quotes); as a new preset from a built-in one's edits,
/// "Saved as Custom #1." with where it is renamed; as new from a custom
/// one's, "Saved as new: Custom #2."; over a saved preset, "Saved over
/// Custom #3.".
pub(super) fn saved_words(
    vm: &ViewModel,
    how: crate::vm::PadSaved,
    preset: &str,
    layout: bool,
) -> String {
    use crate::vm::PadSaved;
    let title = custom_number(preset).map_or_else(
        || preset.to_string(),
        |number| {
            let title = custom_title(vm, number);
            if title == slot_name(number) {
                title
            } else {
                format!("\"{title}\"")
            }
        },
    );
    match how {
        PadSaved::To => format!("Saved to {title}."),
        // Renamed by the pad's Y as the pad in use names it (Triangle on a
        // PlayStation pad), or by F2 while the keys play.
        PadSaved::As if layout => {
            let key = if vm.pad_playing {
                (vm.pad_names.iter())
                    .find(|(button, _)| button == "North")
                    .map_or_else(|| "Y".to_string(), |(_, shown)| shown.clone())
            } else {
                RENAME_KEY.to_string()
            };
            format!("Saved as {title}. Press {key} to rename.")
        }
        PadSaved::As => format!("Saved as {title}. Rename it on the Layout tab."),
        PadSaved::New => format!("Saved as new: {title}."),
        PadSaved::Over => format!("Saved over {title}."),
        PadSaved::Keys => super::key_mapping::KBM_SAVED_NOTE.to_string(),
    }
}

/// The page a tab of the controller menu shows its buttons for, and what
/// they say and do: the Layout tab's page, which the Bindings tab shows
/// too (`key_mapping::pad_rows`). Both tabs' rows of buttons come from
/// here, so that they read alike: the same buttons, words and widths
/// (`place_foot`).
#[derive(Clone, Copy)]
pub(super) struct Foot<'a> {
    pub vm: &'a ViewModel,
    pub page: Page,
}

impl<'a> Foot<'a> {
    pub fn new(vm: &'a ViewModel, page: Page) -> Foot<'a> {
        Foot { vm, page }
    }

    /// The page the Layout tab opens on (`PadPresets::new`), which the
    /// Bindings tab shows: the one with edits not yet saved, else the one
    /// the Layout tab showed last (an empty slot's too), else the preset
    /// in use, or the one the bindings come from.
    pub fn shown(vm: &'a ViewModel) -> Foot<'a> {
        Foot::new(vm, opening_page(vm))
    }

    fn empty(&self) -> bool {
        matches!(self.page, Page::Empty(_))
    }

    /// The page is a preset the bindings match.
    pub fn in_use(&self) -> bool {
        let name = self.page.name();
        !self.empty() && (name == self.vm.pad_preset || self.vm.pad_matched.contains(&name))
    }

    /// The page shows the bindings in use where its preset's would be (the
    /// modified page).
    pub fn working(&self) -> bool {
        !self.empty()
            && self.vm.pad_preset.is_empty()
            && self.vm.pad_matched.is_empty()
            && self.page.name() == self.vm.pad_base
            && self.pending().is_none()
    }

    /// The rows of the page's preset with its edits not yet saved.
    pub fn pending(&self) -> Option<&'a [KeyRow]> {
        let (edited, rows) = self.vm.pad_pending.as_ref()?;
        (!self.empty() && *edited == self.page.name()).then_some(rows.as_slice())
    }

    /// The page shows bindings saved nowhere.
    pub fn edited(&self) -> bool {
        self.working() || self.pending().is_some()
    }

    /// The preset in use as it is: its Apply reads Preset active.
    pub fn active(&self) -> bool {
        self.in_use() && !self.edited()
    }

    /// What the page's Save button does, where it saves or is Preset
    /// active.
    pub fn saving(&self) -> Option<Saving> {
        if self.pending().is_some() {
            Some(pending_saving(self.vm, &self.page.name()))
        } else if self.working() {
            Some(Saving::ToSlot { pending: false })
        } else if self.active() {
            Some(Saving::Active)
        } else {
            None
        }
    }

    /// What the page has to throw away.
    pub fn undo(&self) -> Option<Undo> {
        if self.pending().is_some() {
            Some(Undo::Discard(self.page.name()))
        } else if self.working() {
            Some(Undo::Restore(self.page.name()))
        } else {
            None
        }
    }

    /// The rows the page's preset holds. An empty slot holds none.
    pub fn stored(&self) -> &'a [KeyRow] {
        match self.page {
            Page::BuiltIn(index) => self
                .vm
                .pad_presets
                .get(index)
                .map_or(&[][..], |(_, rows)| rows),
            Page::Saved(number) => self
                .vm
                .pad_customs
                .get(number - 1)
                .map_or(&[][..], Vec::as_slice),
            Page::Empty(_) => &[],
        }
    }

    /// The page's bindings of the game's own actions: its edits, the
    /// bindings in use on the modified page and an empty slot, else its
    /// preset's.
    pub fn rows(&self) -> &'a [KeyRow] {
        if let Some(pending) = self.pending() {
            return pending;
        }
        if self.working() || self.empty() {
            let keys = &self.vm.pad_keys;
            let own = keys
                .iter()
                .position(|row| row.action.is_empty())
                .unwrap_or(keys.len());
            return &keys[..own];
        }
        self.stored()
    }

    /// The page's bindings are Default's already: its Default has nothing
    /// to do, and is greyed.
    pub fn at_default(&self) -> bool {
        let Some((_, default)) = self.vm.pad_presets.first() else {
            return false;
        };
        !self.empty() && same_bindings(self.rows(), default)
    }

    /// The state of the Layout tab's button `role` (`BTN_APPLY`,
    /// `SAVE_NEW_BUTTON`, `DEFAULT_BUTTON`, `BTN_DELETE`, `BTN_RENAME`),
    /// before a save's note lights it.
    pub fn state(&self, role: &str) -> ControlState {
        match role {
            "BTN_APPLY" => match self.saving() {
                Some(saving) => saving.state(),
                None => one_line(words_state(if self.empty() { SAVE } else { APPLY_BUTTON })),
            },
            SAVE_NEW_BUTTON => save_new_state(save_new(self.vm).as_ref()),
            // Greyed, as Preset active is, where it has nothing to do.
            DEFAULT_BUTTON => ControlState {
                hidden: self.empty(),
                disabled: self.at_default(),
                look: Look {
                    greyed: self.at_default(),
                    ..Look::default()
                },
                ..words_state(DEFAULT_LABEL)
            },
            "BTN_DELETE" if self.edited() => self
                .undo()
                .map_or_else(ControlState::default, |undo| undo.state(self.vm)),
            "BTN_DELETE" => ControlState {
                hidden: !matches!(self.page, Page::Saved(_)),
                shorter: vec![strings::bytes(DELETE_SHORT)],
                ..one_line(words_state(DELETE))
            },
            "BTN_RENAME" => ControlState {
                hidden: !matches!(self.page, Page::Saved(_)) || self.edited(),
                ..one_line(words_state(RENAME_BUTTON))
            },
            _ => ControlState::default(),
        }
    }

    /// The buttons after Back that show, in order, each with the width it
    /// wants in Backs (`plain`) and the layout's gap (`gap`): an empty
    /// slot's Save over three places, the modified page's two buttons
    /// wider, Preset active on one line in a 4:3 window.
    pub fn wanted(&self) -> Vec<FootWidth> {
        let save_new_shown = save_new(self.vm).is_some();
        let modified = self.edited();
        let apply = if self.empty() {
            (30, 2)
        } else if save_new_shown {
            (10, 0)
        } else if modified {
            (21, 0)
        } else if self.active() {
            (15, 0)
        } else {
            (10, 0)
        };
        let undo = if modified { (18, 0) } else { (10, 0) };
        let saved = matches!(self.page, Page::Saved(_));
        [
            ("BTN_APPLY", apply, true),
            (SAVE_NEW_BUTTON, (14, 0), save_new_shown),
            (DEFAULT_BUTTON, (10, 0), !self.empty()),
            ("BTN_DELETE", undo, saved || modified),
            ("BTN_RENAME", (10, 0), saved && !modified),
        ]
        .into_iter()
        .filter(|&(_, _, shows)| shows)
        .map(|(role, (tenths, gaps), _)| FootWidth {
            role,
            tenths,
            gaps,
            // Apply, Preset active, Save, or Save as new as the one save:
            // always the first button after Back. Save as new beside Save
            // weighs as much, so the two read as equal choices.
            weight: if role == "BTN_APPLY" || role == SAVE_NEW_BUTTON {
                MAIN_WEIGHT
            } else {
                PLAIN_WEIGHT
            },
        })
        .collect()
    }
}

/// Whether two sets of rows bind the game's own actions alike (a mod's
/// actions belong to no preset).
fn same_bindings(rows: &[KeyRow], other: &[KeyRow]) -> bool {
    let ours = |row: &&KeyRow| !row.action.is_empty() && !row.action.starts_with("modpad.");
    // Each action's binding and its "With guns" binding alike.
    let key_of = |rows: &[KeyRow], action: &str| {
        (rows.iter()).find(|row| row.action == action).map_or_else(
            || (String::new(), String::new()),
            |row| {
                (
                    bound_key(row).to_string(),
                    super::key_mapping::gun_binding(row).to_string(),
                )
            },
        )
    };
    let own = |row: &KeyRow| {
        (
            bound_key(row).to_string(),
            super::key_mapping::gun_binding(row).to_string(),
        )
    };
    (rows.iter().filter(ours)).all(|row| key_of(other, &row.action) == own(row))
        && (other.iter().filter(ours)).all(|row| key_of(rows, &row.action) == own(row))
}

/// The page the Layout tab opens on: the one with edits not yet saved,
/// else the one it showed last in this visit (`PAD_PAGE`, an empty slot's
/// too), else the preset in use, or the one the bindings come from.
pub(super) fn opening_page(vm: &ViewModel) -> Page {
    let pages = pages(vm);
    let find = |name: &str, empty_too: bool| {
        (pages.iter())
            .find(|page| (empty_too || !matches!(page, Page::Empty(_))) && page.name() == name)
            .copied()
    };
    if let Some((edited, _)) = &vm.pad_pending
        && let Some(page) = find(edited, false)
    {
        return page;
    }
    if !vm.pad_page.is_empty()
        && let Some(page) = find(&vm.pad_page, true)
    {
        return page;
    }
    let own = if vm.pad_preset.is_empty() {
        &vm.pad_base
    } else {
        &vm.pad_preset
    };
    find(own, false).unwrap_or(pages[0])
}

/// How wide the buttons of the tabs' row are (`place_foot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootWidths {
    /// All one width, filling the frame between its margins whatever the
    /// count of buttons; a button whose words do not fit shows their
    /// shorter forms.
    Equal,
    /// Each as wide as its words want (`Foot::wanted`): an empty slot's
    /// Save over three places, the modified page's two buttons wider,
    /// Preset active on one line in a 4:3 window; the gaps spread evenly.
    Natural,
    /// The row filled as `Equal` fills it, the room shared by weight: the
    /// row's main action (Apply, Preset active, Save, or Save as new where
    /// it is the one save) `MAIN_WEIGHT` times as wide as each other
    /// button, so that it draws the eye. Where Save and Save as new both
    /// show, both weigh `MAIN_WEIGHT`, as equal choices.
    Weighted,
}
/// The tabs' row's button widths.
pub const FOOT_WIDTHS: FootWidths = FootWidths::Weighted;
/// How wide the row's main action is under `FootWidths::Weighted`, of the
/// others, in tenths.
pub const MAIN_WEIGHT: i32 = 15;
/// Every other button's weight, in tenths.
pub const PLAIN_WEIGHT: i32 = 10;

/// The tabs' row of buttons placed in their frame, `[left, right]`, as
/// `FOOT_WIDTHS` says (`place_foot_as`).
pub(super) fn place_foot(
    frame: [i32; 2],
    back: (&'static str, i32),
    wanted: &[(&'static str, i32, i32)],
    gap: i32,
) -> Vec<(&'static str, i32, i32)> {
    place_foot_as(FOOT_WIDTHS, frame, back, wanted, gap)
}

/// The tabs' row of buttons placed in their frame, `[left, right]`:
/// Back (`back`, its width the plain one) and the buttons after it
/// (`wanted`, each with the width it wants and its weight, in tenths),
/// with even margins to the
/// frame either side, as wide as the layout's gap (`gap`), and the gaps
/// between them spread evenly. `FootWidths::Equal` makes them all one
/// width; `FootWidths::Weighted` shares the room by weight (the main
/// action wider). `FootWidths::Natural` gives each the width it wants; where the
/// row wants more room than that leaves, the wider buttons give up what
/// they have over Back's width first, then all alike (their shorter words
/// then). Each `(tag, left, width)`, Back's first.
pub fn place_foot_as(
    widths: FootWidths,
    [left, right]: [i32; 2],
    back: (&'static str, i32),
    wanted: &[(&'static str, i32, i32)],
    gap: i32,
) -> Vec<(&'static str, i32, i32)> {
    let plain = back.1;
    let row: Vec<(&'static str, i32)> = std::iter::once(back)
        .chain(wanted.iter().map(|&(tag, width, _)| (tag, width)))
        .collect();
    let weights: Vec<i32> = std::iter::once(PLAIN_WEIGHT)
        .chain(wanted.iter().map(|&(_, _, weight)| weight.max(1)))
        .collect();
    let count = row.len() as i32;
    let room = (right - left - 2 * gap).max(0);
    let least_gaps = gap * (count - 1);
    let wanted_sum: i32 = row.iter().map(|(_, width)| width).sum();
    let extra: i32 = row.iter().map(|(_, width)| (width - plain).max(0)).sum();
    let equal = ((room - least_gaps) / count).max(1);
    // A plain button's share of the room by weight, and each one's.
    let weight_sum: i32 = weights.iter().sum();
    let share = ((room - least_gaps) * PLAIN_WEIGHT / weight_sum.max(1)).max(1);
    let kind = widths;
    let natural = widths == FootWidths::Natural;
    let over = (wanted_sum + least_gaps - room).max(0);
    let widths: Vec<i32> = row
        .iter()
        .zip(&weights)
        .map(|(&(_, width), &weight)| {
            if kind == FootWidths::Weighted {
                share * weight / PLAIN_WEIGHT
            } else if !natural {
                equal
            } else if over == 0 {
                width
            } else if over <= extra {
                let more = (width - plain).max(0);
                width - (more * over + extra - 1) / extra.max(1)
            } else {
                (room - least_gaps) / count
            }
        })
        .collect();
    let used: i32 = widths.iter().sum();
    // The gaps spread evenly, the last button's right edge on the margin.
    let spare = (room - used).max(0);
    let gaps = (count - 1).max(1);
    let mut at = left + gap;
    let mut placed = Vec::new();
    for (index, (&(tag, _), width)) in row.iter().zip(widths).enumerate() {
        placed.push((tag, at, width));
        let index = index as i32;
        let before = spare * index / gaps;
        let after = spare * (index + 1) / gaps;
        at += width + (after - before);
    }
    // One button alone stands at the left margin.
    placed
}

/// A button of the tabs' row as `fit_foot` fits it: its tag, its weight
/// (`MAIN_WEIGHT` for a save button) and its shortest words.
pub(super) type FootFit = (&'static str, i32, Vec<u8>);

/// The tabs' row at the size it is drawn, under `FootWidths::Weighted`:
/// the save buttons keep `MAIN_WEIGHT` where every other button's words,
/// its shortest, fit its width; where one would not, they give up weight,
/// both alike, just enough for each to fit, and never below
/// `PLAIN_WEIGHT`. With so little room that even that is too little, the
/// row stays at `PLAIN_WEIGHT` and the words show their shortest forms.
/// `back` is Back's tag and its words, `row` the buttons after it that
/// show, left to right. The margins are as the row was placed (`place_foot`,
/// Back's left edge from the frame's). Returns the save buttons' weight.
pub(super) fn fit_foot(
    gui: &mut Gui,
    textures: &mut dyn Textures,
    source: Source,
    frame: &str,
    back: (&'static str, &[u8]),
    row: &[FootFit],
) -> i32 {
    if FOOT_WIDTHS != FootWidths::Weighted {
        return MAIN_WEIGHT;
    }
    let mains = row
        .iter()
        .filter(|(_, weight, _)| *weight > PLAIN_WEIGHT)
        .count() as i32;
    let (Some(frame), Some(back_control)) = (gui.find(frame).cloned(), gui.find(back.0).cloned())
    else {
        return MAIN_WEIGHT;
    };
    if mains == 0 {
        return MAIN_WEIGHT;
    }
    // How wide a plain button must be for its words: their width and the
    // room its frame takes.
    let mut need = 0.0_f32;
    for (tag, words) in std::iter::once((back.0, back.1)).chain(
        row.iter()
            .filter(|(_, weight, _)| *weight <= PLAIN_WEIGHT)
            .map(|(tag, _, words)| (*tag, words.as_slice())),
    ) {
        let Some(control) = gui.find(tag) else {
            continue;
        };
        let Some(wide) = crate::paint::row_wide(textures, source, control, words, &[]) else {
            continue;
        };
        let frame_room =
            control.extent.width as f32 - crate::paint::row_room(textures, control, false);
        need = need.max(wide + frame_room);
    }
    let gap = (back_control.extent.left - frame.extent.left).max(1);
    let count = row.len() as i32 + 1;
    let plains = count - mains;
    let free = (frame.extent.width - 2 * gap - gap * (count - 1)).max(0);
    // A plain button's width at a weight, as `place_foot_as` shares it.
    let plain_at = |weight: i32| free * PLAIN_WEIGHT / (plains * PLAIN_WEIGHT + mains * weight);
    let weight = (PLAIN_WEIGHT..=MAIN_WEIGHT)
        .rev()
        .find(|weight| plain_at(*weight) as f32 >= need.ceil())
        .unwrap_or(PLAIN_WEIGHT);
    if weight == MAIN_WEIGHT {
        return weight;
    }
    let wanted: Vec<(&'static str, i32, i32)> = (row.iter())
        .map(|(tag, main, _)| {
            (
                *tag,
                0,
                if *main > PLAIN_WEIGHT {
                    weight
                } else {
                    PLAIN_WEIGHT
                },
            )
        })
        .collect();
    let placed = place_foot_as(
        FootWidths::Weighted,
        [frame.extent.left, frame.extent.left + frame.extent.width],
        (back.0, back_control.extent.width),
        &wanted,
        gap,
    );
    for control in &mut gui.controls {
        if let Some(&(_, left, width)) = placed.iter().find(|(tag, ..)| *tag == control.tag) {
            control.extent.left = left;
            control.extent.width = width;
        }
    }
    weight
}

/// How wide a button of the tabs' row wants to be (`Foot::wanted`):
/// `tenths` of Back's width and `gaps` of the layout's gaps (an empty
/// slot's Save over three places).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FootWidth {
    pub role: &'static str,
    pub tenths: i32,
    pub gaps: i32,
    /// Its weight under `FootWidths::Weighted`, in tenths (`MAIN_WEIGHT`
    /// for the row's main action).
    pub weight: i32,
}

impl FootWidth {
    /// Its width for Back's `plain` width and the layout's `gap`.
    pub fn width(self, plain: i32, gap: i32) -> i32 {
        plain * self.tenths / 10 + gap * self.gaps
    }
}

impl Foot<'_> {
    /// The buttons after Back that show, each by its role, with its weight
    /// and its shortest words, for `fit_foot`.
    pub fn fits(&self) -> Vec<FootFit> {
        (self.wanted().into_iter())
            .map(|want| (want.role, want.weight, shortest(&self.state(want.role))))
            .collect()
    }
}

/// The shortest words a button shows (`ControlState::shorter`), else its own.
pub(super) fn shortest(state: &ControlState) -> Vec<u8> {
    (state.shorter.last().cloned())
        .or_else(|| state.text.clone())
        .unwrap_or_else(Vec::new)
}

impl Foot<'_> {
    /// What A on Save or Apply does, for the hint bar: Apply preset, or
    /// Save current bindings here on an empty slot, else what it saves.
    pub fn apply_hint(&self) -> &'static str {
        match (self.saving(), self.page) {
            (Some(saving), _) => saving.hint(),
            (None, Page::Empty(_)) => SAVE,
            (None, _) => APPLY,
        }
    }

    /// The button `role` of the row pressed, as the Layout tab presses it
    /// (Default aside, which each tab asks about itself): Save or Apply,
    /// Save as new, Delete preset or Discard changes or Restore, Rename.
    pub fn press(&self, role: &str, out: &mut Vec<Intent>) {
        let name = self.page.name();
        match role {
            "BTN_APPLY" => match (self.saving(), self.page) {
                (Some(saving), _) => saving.press_with(self.vm, out),
                (None, Page::Empty(_)) => {
                    out.push(Intent::OpenFor(CONFIRM, format!("{SAVE_WORD}{name}")));
                }
                (None, _) => apply_preset(self.vm, &name, out),
            },
            SAVE_NEW_BUTTON => {
                if let Some(saving) = save_new(self.vm) {
                    saving.press_with(self.vm, out);
                }
            }
            "BTN_DELETE" if self.edited() => out.extend(self.undo().map(|undo| undo.ask())),
            "BTN_DELETE" if matches!(self.page, Page::Saved(_)) => {
                out.push(Intent::OpenFor(CONFIRM, format!("{DELETE_WORD}{name}")));
            }
            "BTN_RENAME" if matches!(self.page, Page::Saved(_)) && !self.edited() => {
                out.push(Intent::OpenFor(RENAME, name));
            }
            _ => {}
        }
    }
}

/// The Layout tab's tags of its row's buttons, for the Bindings tab's
/// own (`key_mapping`).
pub(super) const FOOT_APPLY: &str = "BTN_APPLY";
pub(super) const FOOT_SAVE_NEW: &str = SAVE_NEW_BUTTON;
pub(super) const FOOT_DEFAULT: &str = DEFAULT_BUTTON;
pub(super) const FOOT_UNDO: &str = "BTN_DELETE";
pub(super) const FOOT_RENAME: &str = "BTN_RENAME";

/// The gap between the tabs' buttons and their margin to the frame, for
/// Back `back` wide: the game's own, 10 pixels to a 120 pixel button at
/// 800x600. Both tabs reckon it from Back's width alone, which is the same
/// on both, so that their rows stand alike to the pixel.
pub fn foot_gap(back: i32) -> i32 {
    ((back + 6) / 12).max(1)
}

/// The settings that make `binding` (a way of pressing a button, `slot`)
/// do with a gun what it does with any weapon (`Pick::Same`), among `rows`
/// as their "With guns" bindings (`key_mapping::gun_rows`): each action
/// with a "With guns" binding of its own, there or away from there, has it
/// cleared (`GUN_SAME`). None where it already does.
fn same_as_all(rows: &[KeyRow], binding: &str, slot: Slot) -> Vec<(String, String)> {
    rows.iter()
        .filter(|row| super::key_mapping::gunned(row) && in_wheel(row) == slot.wheel)
        .filter(|row| {
            row.gun.is_some() && (row.key == binding || row.gun_key.as_deref() == Some(binding))
        })
        .map(|row| {
            (
                format!("{PAD_GUN_PREFIX}{}", row.action),
                GUN_SAME.to_string(),
            )
        })
        .collect()
}

/// What picking an action for a button does (`pick_answer`): its settings
/// made at once, or the question asked first (`bind_more::Ask`'s words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickAnswer {
    Made(Vec<(String, String)>),
    Ask(String),
}

/// Picking `row`'s action for `binding` in the Layout tab's picker, its
/// buttons taking it at `at` (`At::Add`, or a box's place where the action
/// is at its cap), with guns or not: added beside its others where no
/// other action is on it (or one it shares it with; with guns, the
/// actions on it with a gun); else the question, "Replace" taking it from the others and
/// "Swap", only where the action has one button, giving them that one
/// (`bind_more::pick_word`), answered through `via`.
pub fn pick_answer(
    rows: &[KeyRow],
    row: &KeyRow,
    binding: &str,
    (gun, at): (bool, At),
    vm: &ViewModel,
    via: &str,
) -> PickAnswer {
    let asking = |at: At| Asking {
        device: Device::Pad,
        action: &row.action,
        current: bound_key(row),
        rows,
        gun,
        at,
    };
    let adding = asking(at);
    let others = adding.others(binding);
    if others.is_empty() {
        return PickAnswer::Made(adding.settings(binding, &others));
    }
    let one = super::key_mapping::row_keys(row).len() == 1;
    let swapping = asking(At::Box(0));
    let swapping = (one && at == At::Add).then_some(&swapping);
    PickAnswer::Ask(super::bind_more::pick_word(
        (&adding, swapping),
        &row.label,
        binding,
        &others,
        vm,
        via,
    ))
}
