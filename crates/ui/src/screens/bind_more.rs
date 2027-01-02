//! An action on more than one controller button (`key_mapping::MAX_BUTTONS`):
//! the question when a button pressed for it is another action's (`ask`),
//! and the Layout tab's picker's question at its cap, which of its buttons
//! the one picked replaces (`choose`). Both are `question::Question`s.

use super::key_mapping::{
    Asking, At, Device, HOLD_SUFFIX, LONG_HELD_WORD, PAD_MODIFIER, Refused, Taken, chord_name,
    listed, long_hold, pad_changes, pad_token, row_keys,
};
use crate::intent::Intent;
use crate::vm::KeyRow;
use crate::vm::ViewModel;

use super::pad_presets::PickAnswer;
use super::question::{Answer, First, Had, Question};

/// The question's screen (`ask`).
pub const ASK: &str = "pad_bind_ask";
/// The question at the cap (`choose`).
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
/// The result line (`question::RESULT`) for the dimmed Replace, where the button is
/// another action's last, and how it is had anyway: held
/// (`question::CONFIRM_HOLD_SECONDS`).
pub const HOLD_WORDS: &str = "{other} will have no button. Hold {confirm} to replace anyway.";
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
/// The keyboard's key named for that hold.
const CONFIRM_KEY: &str = "Enter";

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
/// (`label`), is `others'`, as `ask` reads it: its words, the reason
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

/// The words `ask` reads: the question, the result line of the other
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
    // unbinding an action always needs the hold (`Had::Held`).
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
        .replace("{button}", &named(asking.device, binding, vm));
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
        pad_token("South")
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
        let named_for = |action: &str| {
            let long = long_hold(action);
            move |button: &str| match button.strip_suffix(HOLD_SUFFIX) {
                Some(clicked) if long => {
                    format!("{} {LONG_HELD_WORD}", named(asking.device, clicked, vm))
                }
                _ => named(asking.device, button, vm),
            }
        };
        let name = named_for(asking.action);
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
                sentence(&listed(names), changed, &named_for(action)).map(|words| {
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
/// mouse's button on it) held for
/// `question::CONFIRM_HOLD_SECONDS` fills the ring on
/// A's hint, as the controller menu's holds of Y do, and then replaces,
/// leaving the other action unbound; let go sooner, nothing changes.
///
/// With no Swap, Replace has the focus first. B, Back or Cancel changes
/// nothing. The two answers stop at their ends (no wrapping round).
///
/// None where `word` is not what `ask_word` or `pick_word` wrote.
pub fn ask(word: &str, vm: &ViewModel) -> Option<Question> {
    let mut lines = word.lines();
    let question = lines.next()?;
    let other_says = lines.next()?;
    let flags = lines.next()?;
    let had = match flags.chars().next()? {
        '1' => Had::Chosen,
        'H' => Had::Held,
        _ => Had::Greyed,
    };
    // Empty where the answers go live, the last line where no
    // settings follow (none at the cap with no Swap).
    let via = lines.next().unwrap_or("");
    let (mut swap, mut replace, mut swap_says) = (Vec::new(), Vec::new(), "");
    for line in lines {
        let mut parts = line.splitn(3, '\t');
        let (Some(mark), Some(key), Some(value)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let change = (key.to_string(), value.to_string());
        match mark {
            "S" => swap.push(change),
            "A" => replace.push(change),
            "W" => swap_says = value,
            _ => {}
        }
    }
    let swap = (!flags.contains('N'))
        .then(|| Answer::new(SWAP, made_via(via, &swap, vm)).saying(swap_says));
    let replace = Answer::new(REPLACE, made_via(via, &replace, vm))
        .had(had)
        .saying(other_says);
    Some(Question::explained(ASK, question, (swap, replace), vm))
}

/// `changes` made through `via` (`LIVE`, a preset's name, or the Bindings
/// list's edits).
fn made_via(via: &str, changes: &[(String, String)], vm: &ViewModel) -> Vec<Intent> {
    let changes = changes.to_vec();
    match via {
        VIA_LIST => pad_changes(vm, changes),
        LIVE => (changes.into_iter())
            .map(|(key, value)| Intent::Setting(key, value))
            .collect(),
        // The Layout tab's page: in use at once, its preset applied
        // first where it is another than the one in use.
        preset => {
            // The preset the Custom bindings in use come from is another: its
            // page shows its own buttons, which the changes are made of.
            let own = vm.pad_preset == preset || vm.pad_matched.iter().any(|name| name == preset);
            super::key_mapping::pad_changes_on(vm, (!own).then_some(preset), changes)
        }
    }
}

/// A binding as the question names it: a pad's button by its picture
/// (`pad_token`), a key by its name.
fn named(device: Device, binding: &str, vm: &ViewModel) -> String {
    match device {
        Device::Pad => pad_token(binding),
        Device::Keys => chord_name(binding, vm),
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

/// The words `choose` reads for the picker's question when `label`'s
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

/// The Layout tab's picker's question at an action's cap, from
/// `replacing_word`'s words: the action's buttons, each a row, and Cancel. A on
/// a button gives it up for the button picked, which the heading names.
pub fn choose(word: &str, vm: &ViewModel) -> Option<Question> {
    let mut lines = word.strip_prefix(REPLACING)?.lines();
    let label = lines.next()?;
    let binding = lines.next()?;
    // Empty where the answers go live, the last line where no
    // settings follow (none at the cap with no Swap).
    let via = lines.next().unwrap_or("");
    let rows: Vec<Answer> = lines
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (key, mark, payload) = (parts.next()?, parts.next()?, parts.next()?);
            let makes = if mark == "M" {
                let changes: Vec<(String, String)> = (payload.split(PART))
                    .filter_map(|setting| setting.split_once(SETTING))
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect();
                made_via(via, &changes, vm)
            } else {
                vec![Intent::OpenFor(ASK, payload.replace(PART, "\n"))]
            };
            Some(Answer::of_button(key, makes))
        })
        .collect();
    let heading = |button: &str| {
        REPLACING_WORDS
            .replace("{action}", label)
            .replace("{most}", &rows.len().to_string())
            .replace("{button}", button)
    };
    let named = heading(&chord_name(binding, vm));
    let heading = heading(&pad_token(binding));
    let heading = (heading.as_str(), Some(named));
    Some(Question::list(CHOOSE, heading, rows, First::Answer))
}
