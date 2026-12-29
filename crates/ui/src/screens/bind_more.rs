//! An action on more than one controller button (`key_mapping::MAX_BUTTONS`):
//! the question when a button pressed for it is another action's (`Ask`),
//! and the Layout tab's picker's question at its cap, which of its buttons
//! the one picked replaces (`Choose`).

use fmt_odyssey::gui::Control;

use super::key_mapping::{
    Asking, At, HOLD_SUFFIX, LONG_HELD_WORD, PAD_MODIFIER, Refused, Taken, chord_name, long_hold,
    pad_changes, pad_shown, row_keys,
};
use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::strings;
use crate::vm::KeyRow;
use crate::vm::ViewModel;

use super::pad_presets::PickAnswer;

/// The question's screen (`Ask`).
pub const ASK: &str = "pad_bind_ask";
/// The question at the cap (`Choose`).
pub const CHOOSE: &str = "pad_bind_choose";

/// The question's two answers: Swap, and Replace, which takes the button
/// from the others (`Taken::Replace`), the same in the Bindings list and
/// the Layout tab's picker.
pub const SWAP: &str = "Swap";
pub const REPLACE: &str = "Replace";
/// "Kick is already on RB." ("are" for more than one action): the actions
/// an answer changes alone.
pub const ASK_WORDS: &str = "{others} {is} already on {button}.";
/// How the question ends with guns ("Pistol grip is already on RS with
/// guns."), in the "Guns" view of the Bindings list and the picker.
pub const GUN_ASK_WORDS: &str = " with {guns}.";
/// The result line (`RESULT`) for the dimmed Replace, where the button is
/// another action's last, and how it is had anyway: held
/// (`CONFIRM_HOLD_SECONDS`).
pub const HOLD_WORDS: &str = "{other} will have no button. Hold {confirm} to replace anyway.";
/// A's hint on that answer.
pub const HOLD_REPLACE: &str = "Hold: Replace";
/// The result line for the greyed Replace: the action has as many buttons
/// as it may.
pub const FULL_WORDS: &str = "{action} already has {most} buttons.";
/// The result line's sentences, each answer's from the settings it makes
/// (`said`): an action given the button beside its others, moved from its
/// only button, one of its several buttons changed, one taken away, and
/// the last taken away. "{is}" is "is" or "are" and so on for one action
/// or more.
const ADDED_WORDS: &str = "{action} is added to {button}.";
const MOVES_WORDS: &str = "{actions} {moves} to {button}.";
const BECOMES_WORDS: &str = "{action} moves from {old} to {button}.";
const LOSES_WORDS: &str = "{actions} {loses} {button}.";
const NONE_WORDS: &str = "{actions} will have no button.";
/// An action whose buttons change otherwise, by the buttons it ends on.
const ON_WORDS: &str = "{action} will be on {buttons}.";
/// The most lines the result line wraps to: the box widens first.
const RESULT_LINES: usize = 2;
/// How much smaller the result line's words may be made, a step at a
/// time, where they take more lines than that in the widest box.
const RESULT_STEP: f32 = 0.05;
const RESULT_SMALLEST: f32 = 0.75;
/// How long the dimmed answer is held to be had anyway (seconds): half
/// the controller menu's hold of Y (`pad_menu::HOLD_SECONDS`, 2 s), as
/// this one undoes less.
pub const CONFIRM_HOLD_SECONDS: f32 = 1.0;
/// The keyboard's key named for that hold.
const CONFIRM_KEY: &str = "Enter";
/// How long the reason line flashes after a tap on the dimmed answer
/// (seconds).
const NUDGE_SECONDS: f32 = 0.3;

/// The key entry's heading for one more button, and the hint on "+ Add".
pub const ADD_BUTTON: &str = "Add a button";
pub const ADD_GUN_BUTTON: &str = "Add a gun button";
/// `ADD_GUN_BUTTON`, or what adds one where a mode has a name of its own for
/// guns (`control_sets::weapon_words`).
pub fn add_gun_button(vm: &ViewModel) -> String {
    let [_, guns] = super::control_sets::weapon_words(vm);
    if guns == super::key_mapping::WITH_GUNS {
        ADD_GUN_BUTTON.to_string()
    } else {
        ADD_BUTTON.to_string()
    }
}

/// Where the question's answer goes: the Bindings list's edits
/// (`pad_changes`), or the Layout tab's page (`pad_presets::commit`), by
/// the preset's name, or the bindings in use (`LIVE`).
const VIA_LIST: &str = "";
pub const LIVE: &str = "live";

/// The question asked when `binding`, pressed for `asking`'s action
/// (`label`), is `others'`, as `Ask::new` reads it: its words, the reason
/// Replace is greyed (or none), and the settings each answer
/// makes, which the Bindings list makes as its edits.
pub fn ask_word(
    asking: &Asking<'_>,
    label: &str,
    binding: &str,
    others: &[KeyRow],
    vm: &ViewModel,
) -> String {
    ask_word_via(asking, label, binding, others, vm, VIA_LIST)
}

/// `ask_word`, the answer made through `via` (`LIVE`, or a preset's name
/// for the Layout tab's page).
pub fn ask_word_via(
    asking: &Asking<'_>,
    label: &str,
    binding: &str,
    others: &[KeyRow],
    vm: &ViewModel,
    via: &str,
) -> String {
    let answers = Answers {
        swap: Some(asking),
        other: (asking, Taken::Replace),
        picker: false,
    };
    question(answers, label, binding, others, vm, via)
}

/// The Layout tab's picker's question when `binding`, picked for
/// `adding`'s action (`label`), is `others'`: "Replace" gives the action
/// the button (beside its others, or in a box's place where `adding` is
/// at one) and takes it from the others (`Taken::Replace`); "Swap", only
/// where `swapping` is given (the action on one button alone), gives the
/// others the action's old button.
pub fn pick_word(
    (adding, swapping): (&Asking<'_>, Option<&Asking<'_>>),
    label: &str,
    binding: &str,
    others: &[KeyRow],
    vm: &ViewModel,
    via: &str,
) -> String {
    let answers = Answers {
        swap: swapping,
        other: (adding, Taken::Replace),
        picker: true,
    };
    question(answers, label, binding, others, vm, via)
}

/// A question's answers: Swap's binding, where it is offered, and the
/// other's (Replace).
struct Answers<'a, 'r> {
    swap: Option<&'a Asking<'r>>,
    picker: bool,
    other: (&'a Asking<'r>, Taken),
}

/// The words `Ask::new` reads: the question, the result line of the other
/// answer (Replace), the flags (the other answer `1` chosen, `0` greyed,
/// `H` had by a hold; `P` the picker's; `N` no Swap), where its answer
/// goes, Swap's result line (`W`), and each answer's settings.
///
/// The question names only the actions an answer changes, and each
/// answer's result line says what it does, from the settings it makes
/// (`said`).
fn question(
    answers: Answers<'_, '_>,
    label: &str,
    binding: &str,
    others: &[KeyRow],
    vm: &ViewModel,
    via: &str,
) -> String {
    // A swap that would leave another action with no button is no swap:
    // unbinding an action always needs the hold (`Other::Held`).
    let answers = Answers {
        swap: (answers.swap).filter(|swapping| !swapping.swap_unbinds(binding, others)),
        ..answers
    };
    let (asking, taken) = answers.other;
    // Replacing in a box takes no more buttons; only one more (`At::Add`)
    // may be refused at the cap.
    let adds = asking.at == At::Add;
    let full = adds && asking.keys().len() >= asking.cap();
    let refused = match asking.add_refused(binding, others) {
        Some(Refused::Full) if !adds => None,
        // At the cap the button is never added (`settings_as` keeps the
        // cap), so a hold would only take it from the other: greyed.
        Some(Refused::Last(_)) if full => Some(Refused::Full),
        refused => refused,
    };
    let flag = match &refused {
        Some(Refused::Last(_)) => 'H',
        Some(Refused::Full) => '0',
        None => '1',
    };
    let swapped = (answers.swap)
        .map(|swapping| swapping.settings_as(binding, others, Taken::Swap))
        .unwrap_or_else(Vec::new);
    let replaced = if flag == '0' {
        Vec::new()
    } else {
        asking.settings_as(binding, others, taken)
    };
    let shown_swapped =
        (answers.swap).map_or_else(Vec::new, |swapping| swapping.shown_as(others, &swapped));
    let shown_replaced = asking.shown_as(others, &replaced);
    let swap_said = Said::of(label, (asking, false), others, &shown_swapped, vm);
    let other_said = Said::of(label, (asking, true), others, &shown_replaced, vm);
    // The actions either answer changes; all of them where neither is
    // to be had.
    let touched: Vec<&str> = (others.iter().enumerate())
        .filter(|(at, _)| swap_said.touched[*at] || other_said.touched[*at])
        .map(|(_, other)| other.label.as_str())
        .collect();
    let names: Vec<&str> = if touched.is_empty() {
        others.iter().map(|other| other.label.as_str()).collect()
    } else {
        touched
    };
    let question = ASK_WORDS
        .replace("{others}", &listed(&names))
        .replace("{is}", if names.len() > 1 { "are" } else { "is" })
        .replace("{button}", &chord_name(binding, vm));
    // Guns the question says so: the button is theirs with a gun alone.
    let question = if asking.gun {
        format!(
            "{}{}",
            question.strip_suffix('.').unwrap_or(&question),
            GUN_ASK_WORDS.replace(
                "{guns}",
                &super::control_sets::weapon_words(vm)[1].to_lowercase()
            )
        )
    } else {
        question
    };
    let confirm = if vm.pad_playing {
        chord_name("South", vm)
    } else {
        CONFIRM_KEY.to_string()
    };
    let other_words = match &refused {
        Some(Refused::Last(last)) => {
            let unbound = if other_said.unbound.is_empty() {
                last.clone()
            } else {
                listed(&other_said.unbound)
            };
            let mut words = other_said.kept.clone();
            words.push(
                HOLD_WORDS
                    .replace("{confirm}", &confirm)
                    .replace("{other}", &unbound),
            );
            words.join(" ")
        }
        Some(Refused::Full) => FULL_WORDS
            .replace("{action}", label)
            .replace("{most}", &asking.cap().to_string()),
        None => other_said.words(),
    };
    let mut flags = flag.to_string();
    if answers.picker {
        flags.push('P');
    }
    if answers.swap.is_none() {
        flags.push('N');
    }
    let mut lines = vec![question, other_words, flags, via.to_string()];
    if answers.swap.is_some() {
        lines.push(format!("W\t\t{}", swap_said.words()));
    }
    lines.extend((swapped.iter()).map(|(key, value)| format!("S\t{key}\t{value}")));
    lines.extend((replaced.iter()).map(|(key, value)| format!("A\t{key}\t{value}")));
    lines.join("\n")
}

/// What an answer's settings (`settings_as`: each other action's, in
/// order, then the action's own) do to the action's buttons and the
/// others', as the result line says it.
struct Said<'a> {
    /// The action's own sentence ("Jump is added to B."), if it changes.
    own: Option<String>,
    /// The others' sentences but for those left with no button, alike ones
    /// as one ("Crouch and Leave a conversation lose B.").
    kept: Vec<String>,
    /// The others left with no button.
    unbound: Vec<&'a str>,
    /// Which of the others it changes.
    touched: Vec<bool>,
}

impl<'a> Said<'a> {
    fn of(
        label: &str,
        (asking, replaces): (&Asking<'_>, bool),
        others: &'a [KeyRow],
        settings: &[(String, String)],
        vm: &ViewModel,
    ) -> Said<'a> {
        // Each action's buttons as its row names them: an action only on a
        // long hold (Quick load) by "(long hold)", not "(hold)".
        let named = |action: &str| {
            let long = long_hold(action);
            move |button: &str| match button.strip_suffix(HOLD_SUFFIX) {
                Some(clicked) if long => {
                    format!("{} {LONG_HELD_WORD}", chord_name(clicked, vm))
                }
                _ => chord_name(button, vm),
            }
        };
        let name = named(asking.action);
        let mut said = Said {
            own: None,
            kept: Vec::new(),
            unbound: Vec::new(),
            touched: vec![false; others.len()],
        };
        if settings.len() != others.len() + 1 {
            return said;
        }
        let mine = asking.keys();
        let mine: Vec<&str> = mine.iter().map(String::as_str).collect();
        let own = match change(&mine, &settings[others.len()].1) {
            // Replace names the button it replaces, one or not.
            Change::Moves(button) if replaces => Change::Becomes(
                mine.first().map_or_else(String::new, |was| was.to_string()),
                button,
            ),
            own => own,
        };
        said.own = sentence(label, &own, &name);
        // Alike changes, in the order the others come, as one sentence.
        let mut groups: Vec<(Change, Vec<&str>, &str)> = Vec::new();
        for (at, other) in others.iter().enumerate() {
            let changed = change(&row_keys(other), &settings[at].1);
            if changed == Change::Same {
                continue;
            }
            said.touched[at] = true;
            if changed == Change::Unbound {
                said.unbound.push(&other.label);
                continue;
            }
            // A long hold's change is said apart (its own words).
            let joins =
                matches!(changed, Change::Moves(_) | Change::Loses(_)) && !long_hold(&other.action);
            match groups
                .iter_mut()
                .find(|(alike, _, _)| joins && *alike == changed)
            {
                Some((_, names, _)) => names.push(&other.label),
                None => groups.push((changed, vec![&other.label], other.action.as_str())),
            }
        }
        said.kept = (groups.iter())
            .filter_map(|(changed, names, action)| {
                sentence(&listed(names), changed, &named(action)).map(|words| {
                    if names.len() > 1 {
                        words
                            .replacen(" moves ", " move ", 1)
                            .replacen(" loses ", " lose ", 1)
                    } else {
                        words
                    }
                })
            })
            .collect();
        said
    }

    /// The result line: the action's sentence, then the others'.
    fn words(&self) -> String {
        let mut words: Vec<String> = self.own.iter().cloned().collect();
        words.extend(self.kept.iter().cloned());
        if !self.unbound.is_empty() {
            words.push(NONE_WORDS.replace("{actions}", &listed(&self.unbound)));
        }
        words.join(" ")
    }
}

/// How a setting's value changes an action's buttons (`old`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    Same,
    /// A button beside its others.
    Added(String),
    /// From its only button to another.
    Moves(String),
    /// One of its several buttons, for another.
    Becomes(String, String),
    /// One of its several buttons taken away.
    Loses(String),
    /// Its last taken away.
    Unbound,
    /// Otherwise: the buttons it ends on.
    On(Vec<String>),
}

fn change(old: &[&str], value: &str) -> Change {
    let new: Vec<&str> = (value.split(super::key_mapping::GUN_SEPARATOR))
        .filter(|key| !key.is_empty() && *key != "none")
        .collect();
    if new.is_empty() {
        return if old.is_empty() {
            Change::Same
        } else {
            Change::Unbound
        };
    }
    let added: Vec<&str> = (new.iter())
        .filter(|key| !old.contains(key))
        .copied()
        .collect();
    let gone: Vec<&str> = (old.iter())
        .filter(|key| !new.contains(key))
        .copied()
        .collect();
    match (gone.as_slice(), added.as_slice()) {
        ([], []) => Change::Same,
        ([], [button]) => Change::Added(button.to_string()),
        ([_], [button]) if old.len() == 1 => Change::Moves(button.to_string()),
        ([was], [button]) => Change::Becomes(was.to_string(), button.to_string()),
        ([was], []) => Change::Loses(was.to_string()),
        _ => Change::On(new.iter().map(|key| key.to_string()).collect()),
    }
}

/// `changed` said of `who` (an action, or several listed), buttons named
/// by `name`.
fn sentence(who: &str, changed: &Change, name: &dyn Fn(&str) -> String) -> Option<String> {
    Some(match changed {
        Change::Same => return None,
        Change::Added(button) => ADDED_WORDS
            .replace("{action}", who)
            .replace("{button}", &name(button)),
        Change::Moves(button) => MOVES_WORDS
            .replace("{actions}", who)
            .replace("{moves}", "moves")
            .replace("{button}", &name(button)),
        Change::Becomes(was, button) => BECOMES_WORDS
            .replace("{action}", who)
            .replace("{old}", &name(was))
            .replace("{button}", &name(button)),
        Change::Loses(button) => LOSES_WORDS
            .replace("{actions}", who)
            .replace("{loses}", "loses")
            .replace("{button}", &name(button)),
        Change::Unbound => NONE_WORDS.replace("{actions}", who),
        Change::On(buttons) => {
            let named: Vec<String> = buttons.iter().map(|button| name(button)).collect();
            let named: Vec<&str> = named.iter().map(String::as_str).collect();
            ON_WORDS
                .replace("{action}", who)
                .replace("{buttons}", &listed(&named))
        }
    })
}

/// Names as a sentence lists them: "a", "a and b", "a, b and c".
fn listed(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// How the question's other answer (Replace) may be had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Other {
    /// Chosen as any button is.
    Chosen,
    /// Greyed, with its reason: the action has as many buttons as it may.
    Greyed,
    /// Dimmed, with its reason: the button is the other action's last. A
    /// tap does nothing; held `CONFIRM_HOLD_SECONDS` it is had anyway, and
    /// the other action is left with no button.
    Held,
}

/// "Crouch is already on B." [ Swap ] [ Replace ], and under them one line
/// that says what the answer focused (or under the mouse) does: a button
/// pressed for an action that another is on, in the questions' box. The
/// question names only the actions an answer changes.
///
/// Swap has the focus first, so A, A swaps as the twice-asked press did;
/// Swap gives the other action the old button of the box bound
/// (`Taken::Swap`): "Jump moves to B. Crouch moves to D-pad up." It is not
/// offered where it would leave the other with no button (one more, an
/// empty box: `Asking::swap_unbinds`): unbinding always takes the hold.
///
/// Replace takes the button from the others: a button never does two
/// actions by it (`Taken::Replace`). In the Bindings list a box's button
/// is replaced ("Jump's A becomes B. Crouch loses B.") and `+` adds one
/// ("Jump is added to B."); the Layout tab's picker (`pick_word`) adds
/// it beside the action's others, or in a box's place at its cap, and
/// offers Swap only where the action has one button. Where one more
/// would pass the action's cap, Replace is greyed, the focus
/// lands on it only where there is no Swap, and its line says so ("Jump already has 3
/// buttons."). Where the button is the other's only one, it is dimmed,
/// and its line says "Crouch will have no button. Hold A to replace
/// anyway.": a tap does nothing but flash that line, and A (Enter, or the
/// mouse's button on it) held for `CONFIRM_HOLD_SECONDS` fills the ring on
/// A's hint, as the controller menu's holds of Y do, and then replaces,
/// leaving the other action unbound; let go sooner, nothing changes.
///
/// With no Swap, Replace has the focus first. B, Back or Cancel changes
/// nothing. The two answers stop at their ends (no wrapping round).
pub struct Ask {
    message: super::message::Message,
    other: Other,
    swaps: bool,
    via: String,
    swap: Vec<(String, String)>,
    add_too: Vec<(String, String)>,
    /// Each answer's result line: Swap's, and the other's.
    swap_says: String,
    other_says: String,
    /// The result lines wrapped to the box, Swap's and the other's, once
    /// it is fitted (`fit_drawn`).
    wrapped: Option<[Vec<Vec<u8>>; 2]>,
    /// The answers' buttons where they are drawn, for the mouse.
    buttons: Vec<(&'static str, fmt_odyssey::gui::Rect)>,
    /// The answer the mouse last moved onto, greyed or not, until the
    /// focus moves.
    hover: Option<&'static str>,
    /// The focused control.
    focus: Option<String>,
    /// Seconds the dimmed answer has been held, while it is.
    held: Option<f32>,
    /// The mouse's button went down on the dimmed answer.
    pressed: bool,
    /// The result line flashes for this much longer.
    nudge: f32,
    /// What the hold's end makes, ready from its start (`start_hold`).
    on_hold: Vec<Intent>,
}

/// The buttons: Swap, and the other answer.
const SWAP_BUTTON: &str = "BTN_OK";
const OTHER_BUTTON: &str = "BTN_CANCEL";
/// The result line under them, a copy of the question's list
/// (`Screen::shape`).
pub const RESULT: &str = "LB_RESULT";

impl Ask {
    /// For what `ask_word` or `pick_word` wrote.
    pub fn new(word: &str) -> Option<Ask> {
        let mut lines = word.lines();
        let question = lines.next()?;
        let other_says = lines.next()?.to_string();
        let flags = lines.next()?;
        let other = match flags.chars().next()? {
            '1' => Other::Chosen,
            'H' => Other::Held,
            _ => Other::Greyed,
        };
        // Empty where the answers go live, the last line where no
        // settings follow (none at the cap with no Swap).
        let via = lines.next().unwrap_or("").to_string();
        let mut swap = Vec::new();
        let mut add_too = Vec::new();
        let mut swap_says = String::new();
        for line in lines {
            let mut parts = line.splitn(3, '\t');
            let (Some(mark), Some(key), Some(value)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let change = (key.to_string(), value.to_string());
            match mark {
                "S" => swap.push(change),
                "A" => add_too.push(change),
                "W" => swap_says = value.to_string(),
                _ => {}
            }
        }
        Some(Ask {
            message: super::message::Message::new(question),
            other,
            swaps: !flags.contains('N'),
            via,
            swap,
            add_too,
            swap_says,
            other_says,
            wrapped: None,
            buttons: Vec::new(),
            hover: None,
            focus: None,
            held: None,
            pressed: false,
            nudge: 0.0,
            on_hold: Vec::new(),
        })
    }

    /// The answer whose result line shows: the one the mouse moved onto
    /// last, else the focused one.
    fn shown(&self) -> &str {
        let first = if self.swaps {
            SWAP_BUTTON
        } else {
            OTHER_BUTTON
        };
        (self.hover)
            .or(self.focus.as_deref())
            .filter(|tag| *tag == SWAP_BUTTON || *tag == OTHER_BUTTON)
            .unwrap_or(first)
    }

    /// The shown answer's result line (`shown`), Swap's being the first.
    fn shows_swap(&self) -> bool {
        self.swaps && self.shown() == SWAP_BUTTON
    }

    /// What the result line says now, for the probes.
    pub fn says(&self) -> &str {
        if self.shows_swap() {
            &self.swap_says
        } else {
            &self.other_says
        }
    }

    /// `changes` made where the question came from.
    fn made(&self, changes: &[(String, String)], vm: &ViewModel, out: &mut Vec<Intent>) {
        made_via(&self.via, changes, vm, out);
    }
}

/// `changes` made through `via` (`LIVE`, a preset's name, or the Bindings
/// list's edits).
fn made_via(via: &str, changes: &[(String, String)], vm: &ViewModel, out: &mut Vec<Intent>) {
    {
        let changes = changes.to_vec();
        match via {
            VIA_LIST => out.extend(pad_changes(vm, changes)),
            LIVE => {
                out.extend((changes.into_iter()).map(|(key, value)| Intent::Setting(key, value)))
            }
            // The Layout tab's page: in use at once, its preset applied
            // first where it is another than the one in use.
            preset => {
                let modified = vm.pad_preset.is_empty() && vm.pad_matched.is_empty();
                let own = vm.pad_preset == preset
                    || vm.pad_matched.iter().any(|name| name == preset)
                    || (modified && vm.pad_base == preset);
                out.extend(super::key_mapping::pad_changes_on(
                    vm,
                    (!own).then_some(preset),
                    changes,
                ));
            }
        }
    }
}

impl Ask {
    /// Whether Replace may be chosen with a press.
    pub fn adds(&self) -> bool {
        self.other == Other::Chosen
    }

    /// Whether it is dimmed and had by a hold.
    pub fn holds(&self) -> bool {
        self.other == Other::Held
    }

    /// Whether Swap is offered.
    pub fn swaps(&self) -> bool {
        self.swaps
    }

    /// Whether the reason line is flashing after a tap.
    pub fn nudged(&self) -> bool {
        self.nudge > 0.0
    }

    /// The other answer's hold starts, where it is had by one, with what
    /// its end makes.
    fn start_hold(&mut self, vm: &ViewModel) {
        if self.holds() {
            self.held = Some(0.0);
            self.on_hold.clear();
            let mut made = Vec::new();
            self.made(&self.add_too, vm, &mut made);
            self.on_hold = made;
        }
    }
}

impl Screen for Ask {
    fn still(&self) -> bool {
        self.nudge <= 0.0
    }

    fn id(&self) -> ScreenId {
        ScreenId(ASK)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            SWAP_BUTTON => ControlState {
                text: Some(strings::bytes(SWAP)),
                hidden: !self.swaps,
                ..ControlState::default()
            },
            OTHER_BUTTON => {
                let dim = !self.adds();
                ControlState {
                    text: Some(strings::bytes(REPLACE)),
                    disabled: self.other == Other::Greyed && self.swaps,
                    look: crate::paint::Look {
                        greyed: dim,
                        faded: dim,
                        ..crate::paint::Look::default()
                    },
                    ..ControlState::default()
                }
            }
            RESULT => {
                let mut state = match &self.wrapped {
                    Some([swap, other]) => ControlState {
                        list: Some(ListView {
                            rows: (if self.shows_swap() { swap } else { other }.iter())
                                .map(|line| Row {
                                    text: line.clone(),
                                    ..Row::default()
                                })
                                .collect(),
                            fit: true,
                            ..ListView::default()
                        }),
                        ..ControlState::default()
                    },
                    None => super::pages::description(&strings::bytes(self.says())),
                };
                // A tap on the dimmed answer flashes its line.
                if self.nudged() {
                    state.tint = Some(crate::paint::accent());
                }
                state
            }
            _ => self.message.state(control, vm),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            SWAP_BUTTON if self.swaps => {
                out.push(Intent::Close);
                self.made(&self.swap, vm, out);
            }
            OTHER_BUTTON if self.adds() => {
                out.push(Intent::Close);
                self.made(&self.add_too, vm, out);
            }
            // A tap on the dimmed answer does nothing but flash its line.
            OTHER_BUTTON if self.holds() => self.nudge = NUDGE_SECONDS,
            _ => {}
        }
    }

    /// The result line follows the focus once it moves.
    fn focused(&mut self, tag: &str, _: &ViewModel) {
        self.focus = Some(tag.to_string());
        self.hover = None;
    }

    /// A (or Enter) down on the dimmed answer starts its hold, and let go
    /// ends it.
    fn raw(&mut self, key: &str, vm: &ViewModel, _: &mut Vec<Intent>) -> bool {
        let on = self.focus.as_deref() == Some(OTHER_BUTTON);
        match key {
            "Pad:South" | "Enter" | "NumpadEnter" if on => self.start_hold(vm),
            "Released:Pad:South" | "Released:Enter" | "Released:NumpadEnter" => {
                self.held = None;
            }
            _ => return false,
        }
        false
    }

    /// The mouse's button held on the dimmed answer holds it too. The
    /// mouse moved onto an answer shows its result line, the greyed one's
    /// too (which takes no focus).
    fn pointer(
        &mut self,
        pointer: crate::screen::Pointer<'_>,
        vm: &ViewModel,
        _: &mut Vec<Intent>,
    ) {
        if pointer.moved
            && let Some([x, y]) = pointer.at
        {
            let on = |rect: &fmt_odyssey::gui::Rect| {
                x >= rect.left as f32
                    && y >= rect.top as f32
                    && x < (rect.left + rect.width) as f32
                    && y < (rect.top + rect.height) as f32
            };
            if let Some((tag, _)) = self.buttons.iter().find(|(_, rect)| on(rect)) {
                self.hover = Some(tag);
            }
        }
        if pointer.press && pointer.under == Some(OTHER_BUTTON) {
            self.pressed = true;
            self.start_hold(vm);
        }
        if self.pressed && (!pointer.held || pointer.under != Some(OTHER_BUTTON)) {
            self.pressed = false;
            self.held = None;
        }
    }

    /// The hold's time, and its end: the other answer had, the other
    /// action left with no button.
    fn advance(&mut self, dt: f32, out: &mut Vec<Intent>) {
        self.nudge = (self.nudge - dt.max(0.0)).max(0.0);
        let Some(held) = self.held.as_mut() else {
            return;
        };
        *held += dt.max(0.0);
        if *held >= CONFIRM_HOLD_SECONDS {
            self.held = None;
            out.push(Intent::Close);
            out.append(&mut self.on_hold);
        }
    }

    fn held(&self) -> Option<f32> {
        self.held
            .map(|held| (held / CONFIRM_HOLD_SECONDS).clamp(0.0, 1.0))
    }

    fn held_button(&self) -> &'static str {
        "South"
    }

    /// On the answer had only by a hold, A's hint says so, as the words
    /// above do ("Hold A to replace anyway").
    fn select_hint(&self, focus: &str, _: &ViewModel) -> Option<String> {
        (focus == OTHER_BUTTON && self.other == Other::Held).then(|| HOLD_REPLACE.to_string())
    }

    /// Greyed, the other answer takes no focus beside Swap; alone it does, and its
    /// line says why it cannot be had. Dimmed for a hold, it does too.
    fn takes_focus(&self, tag: &str, _: &ViewModel) -> bool {
        match tag {
            SWAP_BUTTON => self.swaps,
            OTHER_BUTTON => self.other != Other::Greyed || !self.swaps,
            RESULT => false,
            _ => true,
        }
    }

    /// The pad's X does nothing here, as in the other questions.
    fn key(&mut self, key: crate::input::Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        key == crate::input::Key::Primary
    }

    /// Back changes nothing.
    fn back(&mut self, out: &mut Vec<Intent>) {
        out.push(Intent::Close);
    }

    /// Swap is focused first, so A, A swaps as before; with no Swap, the
    /// other answer.
    fn first_focus(&self) -> Option<&str> {
        Some(if self.swaps {
            SWAP_BUTTON
        } else {
            OTHER_BUTTON
        })
    }

    /// The result line, under the answers: a copy of the question's list.
    fn shape(&self, gui: &mut fmt_odyssey::gui::Gui) {
        if let Some(list) = gui.find("LB_MESSAGE").cloned() {
            gui.controls.push(Control {
                tag: RESULT.to_string(),
                scrollbar: None,
                ..list
            });
        }
    }

    /// The box widens first while a result line would wrap to more than
    /// `RESULT_LINES` lines (as the question does, `widen_first`), grows to
    /// the question, and then grows taller by the longer result line, which
    /// stands under the answers, about a line's height from them and from
    /// the box's edge.
    fn fit_drawn(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        self.message.widen_first(
            gui,
            textures,
            source,
            super::pad_unsaved::MOST_LINES,
            super::pad_unsaved::WIDEST,
        );
        let Some(at) = (gui.controls.iter()).position(|control| control.tag == "LB_MESSAGE") else {
            return;
        };
        let Some(font) = (gui.controls[at].proto.as_ref())
            .and_then(|proto| proto.text.as_ref())
            .map(|text| text.font.clone())
        else {
            return;
        };
        let Some((_, font)) = textures.font(source, &font) else {
            return;
        };
        let says = [
            strings::bytes(if self.swaps { &self.swap_says } else { "" }),
            strings::bytes(&self.other_says),
        ];
        let room = |gui: &fmt_odyssey::gui::Gui| {
            (gui.controls[at].proto.as_deref()).map_or(0, |proto| proto.extent.width) as f32
        };
        let screen = 2 * gui.extent.left + gui.extent.width;
        let widest = (screen as f32 * super::pad_unsaved::WIDEST) as i32;
        let step = (8.0 * textures.sizing().pixel).round().max(1.0) as i32;
        while (says.iter())
            .any(|words| crate::paint::wrap(&font, words, room(gui)).len() > RESULT_LINES)
            && gui.extent.width + step <= widest
        {
            super::message::wider(gui, at, step);
        }
        self.message.fit_drawn(gui, textures, source);
        // With no Swap, Replace stands in its place, and the box is as
        // much shorter: no empty row over the one answer.
        if !self.swaps
            && let (Some(swap), Some(other)) = (gui.find(SWAP_BUTTON), gui.find(OTHER_BUTTON))
        {
            let (top, gone) = (swap.extent.top, other.extent.top - swap.extent.top);
            if gone > 0 {
                for control in &mut gui.controls {
                    if control.tag == OTHER_BUTTON {
                        control.extent.top = top;
                    } else if control.tag != SWAP_BUTTON && control.extent.top > top {
                        control.extent.top -= gone;
                    }
                }
                gui.extent.height -= gone;
                gui.extent.top += gone / 2;
            }
        }
        // Still too long at the widest box: smaller words, a step at a
        // time, down to `RESULT_SMALLEST`.
        let width = room(gui);
        let fits = |scale: f32| {
            (says.iter())
                .all(|words| crate::paint::wrap(&font, words, width / scale).len() <= RESULT_LINES)
        };
        let mut scale = 1.0;
        while !fits(scale) && scale - RESULT_STEP >= RESULT_SMALLEST - f32::EPSILON {
            scale -= RESULT_STEP;
        }
        let wrapped = says.map(|words| crate::paint::wrap(&font, &words, width / scale));
        let Some(mut list) = gui.controls.get(at).cloned() else {
            return;
        };
        if let Some(proto) = list.proto.as_deref_mut()
            && scale < 1.0
        {
            proto.own.text_size = Some(proto.own.text_size.unwrap_or(1.0) * scale);
        }
        let Some(proto) = list.proto.as_deref() else {
            return;
        };
        let tall = (wrapped.iter())
            .map(|lines| {
                (lines.iter())
                    .map(|line| crate::paint::row_height(textures, source, proto, true, line))
                    .sum::<i32>()
                    + list.padding * (lines.len() as i32 - 1).max(0)
            })
            .max()
            .unwrap_or(0);
        let bottom = [SWAP_BUTTON, OTHER_BUTTON]
            .iter()
            .filter_map(|tag| gui.find(tag))
            .map(|button| button.extent.top + button.extent.height)
            .max()
            .unwrap_or(gui.extent.height);
        // Most of a line's height between the answers and the line, and a
        // line's height under it.
        let pitch = font.line_height().ceil().max(1.0) as i32;
        let room = pitch.max(gui.extent.height - bottom);
        let down = proto.extent.top - list.extent.top;
        let top = bottom + room * 3 / 4;
        let grown = top + tall + room - gui.extent.height;
        gui.extent.height += grown;
        gui.extent.top -= grown / 2;
        let proto = proto.clone();
        for control in &mut gui.controls {
            if control.tag != RESULT {
                continue;
            }
            control.extent = fmt_odyssey::gui::Rect {
                top: top - down,
                height: tall + 2 * down,
                ..list.extent
            };
            control.proto = Some(Box::new(fmt_odyssey::gui::Control {
                extent: fmt_odyssey::gui::Rect {
                    top: proto.extent.top - list.extent.top + top - down,
                    ..proto.extent
                },
                ..proto.clone()
            }));
        }
        self.buttons = (if self.swaps {
            vec![SWAP_BUTTON, OTHER_BUTTON]
        } else {
            vec![OTHER_BUTTON]
        })
        .into_iter()
        .filter_map(|tag| Some((tag, gui.find(tag)?.extent)))
        .collect();
        self.wrapped = Some(wrapped);
    }
}

/// The Layout tab's picker's question at an action's cap: its buttons, each
/// a row, and Cancel. A on a button gives it up for the button picked.
pub struct Choose {
    replacing: Replacing,
    label: String,
    /// The action's buttons, by their settings' words.
    entries: Vec<String>,
    /// The entries' words as they read when it opened (`words`), which the
    /// box is made tall enough for.
    shown: Vec<(String, bool)>,
    placed: bool,
}

/// The question's list and its Cancel.
const LIST: &str = "LB_MESSAGE";
const CANCEL: &str = "BTN_CANCEL";

impl Choose {
    /// From `replacing_word`'s words.
    pub fn new(word: &str, vm: &ViewModel) -> Option<Choose> {
        Choose::replacing(word.strip_prefix(REPLACING)?, vm)
    }

    /// The list's words a row each, and whether each is greyed (none is).
    fn words(&self, vm: &ViewModel) -> Vec<(String, bool)> {
        (self.entries.iter())
            .map(|key| {
                // The button's picture after how it is pressed, as the
                // list shows it (`pad_shown`): "Hold: {X}".
                let pressed = key.strip_suffix(HOLD_SUFFIX).unwrap_or(key);
                let button = pressed.rsplit('+').next().unwrap_or(pressed);
                let words = match pad_shown(key, vm).0 {
                    Some(how) => format!("{} {{{button}}}", String::from_utf8_lossy(&how)),
                    None => format!("{{{button}}}"),
                };
                (words, false)
            })
            .collect()
    }

    /// The question's rows as they read, for the probes: each entry's
    /// words and whether it is greyed.
    pub fn rows(&self, vm: &ViewModel) -> Vec<(String, bool)> {
        self.words(vm)
    }
}

impl Screen for Choose {
    fn still(&self) -> bool {
        true
    }

    fn id(&self) -> ScreenId {
        ScreenId(CHOOSE)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn list_mode(&self, _: &str) -> ListMode {
        ListMode::Instant
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            LIST => {
                let heading = Row {
                    text: strings::bytes(&self.label),
                    section: true,
                    underline: true,
                    ..Row::default()
                };
                let rows = (self.words(vm).into_iter()).map(|(words, greyed)| {
                    let (text, buttons) = super::key_mapping::button_words(&words, vm);
                    let mut row = Row {
                        text,
                        buttons,
                        // The menus' colour, but a greyed one's own.
                        tint: (!greyed).then(|| crate::paint::Palette::tsl().base),
                        ..Row::default()
                    };
                    row.look.greyed = greyed;
                    row
                });
                ControlState {
                    list: Some(ListView {
                        rows: std::iter::once(heading).chain(rows).collect(),
                        fit: true,
                        pick: true,
                        bar_while_scrolls: true,
                        ..ListView::default()
                    }),
                    ..ControlState::default()
                }
            }
            "BTN_OK" => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            CANCEL => ControlState {
                text: Some(strings::bytes(strings::CANCEL)),
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if tag == CANCEL {
            out.push(Intent::Close);
        }
    }

    /// A button gives it up for the button picked.
    fn row(&mut self, _: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        let Some(answer) = index
            .checked_sub(1)
            .and_then(|at| self.replacing.answers.get(at))
        else {
            return;
        };
        out.push(Intent::Close);
        match answer {
            PickAnswer::Made(changes) => made_via(&self.replacing.via, changes, vm, out),
            PickAnswer::Ask(word) => out.push(Intent::OpenFor(ASK, word.clone())),
        }
    }

    /// The cursor starts on the first button.
    fn cursor_to(&mut self, _: &ViewModel) -> Option<(&'static str, usize)> {
        if std::mem::replace(&mut self.placed, true) {
            return None;
        }
        Some((LIST, 1))
    }

    fn key(&mut self, key: crate::input::Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        key == crate::input::Key::Primary
    }

    fn first_focus(&self) -> Option<&str> {
        Some(LIST)
    }

    fn list_entry(&self, from: &str, key: crate::input::Key) -> Option<(&'static str, bool)> {
        use crate::input::Key;
        match (from, key) {
            (LIST, Key::Down) => Some((CANCEL, false)),
            (CANCEL, Key::Up) => Some((LIST, true)),
            _ => None,
        }
    }

    fn shape(&self, gui: &mut fmt_odyssey::gui::Gui) {
        super::pad_unsaved::shape_box(gui, self.entries.len());
    }

    fn fit_drawn(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        let rows: Vec<(&str, bool)> = (self.shown.iter())
            .map(|(words, _)| (words.as_str(), false))
            .collect();
        super::pad_unsaved::fit_box_lines(gui, textures, source, &self.label, &rows, 1);
    }
}

/// Whether the modifier row: never more than one button.
pub fn single(row: &KeyRow) -> bool {
    row.action == PAD_MODIFIER
}

/// What `replacing_word` starts with.
const REPLACING: &str = "replacing\n";
/// The question's heading at the cap: "Jump is on 3 buttons. Which one
/// does RB replace?"
pub const REPLACING_WORDS: &str = "{action} is on {most} buttons. Which one does {button} replace?";
/// What separates the parts of an answer in `replacing_word`'s lines.
const PART: char = '\u{1f}';
const SETTING: char = '\u{1e}';

/// The Layout tab's picker's question at an action's cap (`Choose`,
/// replacing): which of its buttons the button picked replaces.
struct Replacing {
    via: String,
    answers: Vec<PickAnswer>,
}

/// The words `Choose::new` reads for the picker's question when `label`'s
/// action, at its cap, is picked for a button: through `via`, each of its
/// buttons with what replacing it with `binding` does (`pad_presets::pick_answer`).
pub fn replacing_word(
    (label, binding): (&str, &str),
    via: &str,
    choices: &[(String, PickAnswer)],
) -> String {
    let mut lines = vec![label.to_string(), binding.to_string(), via.to_string()];
    for (key, answer) in choices {
        let (mark, payload) = match answer {
            PickAnswer::Made(changes) => (
                'M',
                (changes.iter())
                    .map(|(key, value)| format!("{key}{SETTING}{value}"))
                    .collect::<Vec<_>>()
                    .join(&PART.to_string()),
            ),
            PickAnswer::Ask(word) => ('A', word.replace('\n', &PART.to_string())),
        };
        lines.push(format!("{key}\t{mark}\t{payload}"));
    }
    format!("{REPLACING}{}", lines.join("\n"))
}

impl Choose {
    /// The picker's question at the cap, from `replacing_word`'s words
    /// after `REPLACING`. Its heading names the button picked, which each
    /// answer's settings hold.
    fn replacing(word: &str, vm: &ViewModel) -> Option<Choose> {
        let mut lines = word.lines();
        let label = lines.next()?.to_string();
        let binding = lines.next()?.to_string();
        // Empty where the answers go live, the last line where no
        // settings follow (none at the cap with no Swap).
        let via = lines.next().unwrap_or("").to_string();
        let mut entries = Vec::new();
        let mut answers = Vec::new();
        for line in lines {
            let mut parts = line.splitn(3, '\t');
            let (Some(key), Some(mark), Some(payload)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let answer = match mark {
                "M" => PickAnswer::Made(
                    (payload.split(PART))
                        .filter_map(|setting| setting.split_once(SETTING))
                        .map(|(key, value)| (key.to_string(), value.to_string()))
                        .collect(),
                ),
                _ => PickAnswer::Ask(payload.replace(PART, "\n")),
            };
            entries.push(key.to_string());
            answers.push(answer);
        }
        let most = entries.len();
        let mut choose = Choose {
            label: REPLACING_WORDS
                .replace("{action}", &label)
                .replace("{most}", &most.to_string())
                .replace("{button}", &chord_name(&binding, vm)),
            entries,
            shown: Vec::new(),
            placed: false,
            replacing: Replacing { via, answers },
        };
        choose.shown = choose.words(vm);
        Some(choose)
    }
}
