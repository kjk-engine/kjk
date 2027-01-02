//! Scripts, logic blocks, conversations, items, quests, and area settings.

#[allow(unused_imports)]
use super::*;

/// `edit number|name|class|feat|power|skill|equip|item|spawn|spawnpoint
/// ...`: a creature's, a store's or an encounter's fields
/// (`studio_core::fields`), on the selected object.
pub(super) fn field_command(state: &mut EditorState, words: &[&str]) -> Result<(), String> {
    use studio_core::fields::{FieldChange, Spawn};
    let target = selected(state)?;
    let number = |word: &str| {
        word.parse::<f64>()
            .map_err(|_| format!("{word:?} is not a number"))
    };
    let whole = |word: &str| {
        word.parse::<u16>()
            .map_err(|_| format!("{word:?} is not a whole number"))
    };
    let place = |word: &str| {
        word.parse::<usize>()
            .map_err(|_| format!("{word:?} is not a place in a list"))
    };
    let on = |word: &str| match word {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(format!("{word:?} is not on or off")),
    };
    let change = match words {
        ["number", label, value] => FieldChange::Number(label.to_string(), number(value)?),
        ["name", label, text @ ..] => FieldChange::Name(label.to_string(), text.join(" ")),
        ["class", at, "-"] => FieldChange::Class(place(at)?, None),
        ["class", at, row, levels] => {
            FieldChange::Class(place(at)?, Some((whole(row)?, whole(levels)?)))
        }
        ["feat", row, switch] => FieldChange::Feat(whole(row)?, on(switch)?),
        ["power", class, row, switch] => {
            FieldChange::Power(place(class)?, whole(row)?, on(switch)?)
        }
        ["skill", at, rank] => FieldChange::Skill(
            place(at)?,
            rank.parse::<u8>()
                .map_err(|_| format!("{rank:?} is not a rank"))?,
        ),
        ["equip", slot, item] => {
            let slot = studio_core::fields::SLOTS
                .iter()
                .find(|(number, name)| {
                    number.to_string() == *slot
                        || name.eq_ignore_ascii_case(&slot.replace('_', " "))
                })
                .map(|(number, _)| *number)
                .ok_or(format!("{slot:?} is not an equipment slot"))?;
            let item = if *item == "-" { "" } else { item };
            FieldChange::Equip(slot, item.to_ascii_lowercase())
        }
        ["item", at, flag, switch] => FieldChange::ItemFlag(
            place(at)?,
            if *flag == "drops" {
                "Dropable"
            } else {
                "Infinite"
            },
            on(switch)?,
        ),
        ["spawn", at, "-"] => FieldChange::Spawn(place(at)?, None),
        ["spawn", at, template, cr, rest @ ..] => FieldChange::Spawn(
            place(at)?,
            Some(Spawn {
                template: template.to_ascii_lowercase(),
                cr: number(cr)? as f32,
                single: rest.first() == Some(&"single"),
            }),
        ),
        ["spawnpoint", "add", x, y, z, facing @ ..] => {
            let Target::Object(Kind::Encounter, index) = target else {
                return Err("only an encounter has spawn points".into());
            };
            let facing = facing.first().map_or(Ok(0.0), |word| number(word))? as f32;
            let mut points = studio_core::git::spawn_points(&state.editor.project.git, index);
            points.push((
                [number(x)? as f32, number(y)? as f32, number(z)? as f32],
                facing,
            ));
            state.apply(Edit::SpawnPoints(target, points));
            return Ok(());
        }
        ["spawnpoint", "remove", at] => {
            let Target::Object(Kind::Encounter, index) = target else {
                return Err("only an encounter has spawn points".into());
            };
            let mut points = studio_core::git::spawn_points(&state.editor.project.git, index);
            let at = place(at)?;
            if at >= points.len() {
                return Err(format!("there is no spawn point {at}"));
            }
            points.remove(at);
            state.apply(Edit::SpawnPoints(target, points));
            return Ok(());
        }
        _ => return Err("that is not a change of a template's fields".into()),
    };
    state.change_template(target, Change::Field(change));
    Ok(())
}

/// What is selected, as a copy's text (`studio_core::clip`).
pub(crate) fn copy_text(state: &mut EditorState) -> Result<String, String> {
    let selection = state.editor.selection();
    let centre = state
        .editor
        .selection_centre()
        .ok_or("nothing is selected")?;
    let mut clip = studio_core::clip::Clip::of(&state.editor.project, &selection, centre);
    // The game's templates the objects use go with them too: a module's own
    // (Belaya's in the enclave's archive) is read nowhere else. A paste
    // leaves out each one the level it goes to reads the same (`paste`).
    for (kind, item) in clip.entries.clone() {
        let Some(restype) = studio_core::template::restype(kind) else {
            continue;
        };
        let label = if kind == Kind::Store {
            "ResRef"
        } else {
            "TemplateResRef"
        };
        let Some(name) = item.resref(label).map(|name| name.to_ascii_lowercase()) else {
            continue;
        };
        if clip.templates.iter().any(|(had, _)| *had == name) {
            continue;
        }
        if let Some(gff) = state
            .setup
            .resolver
            .read(&name, restype)
            .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
        {
            clip.templates.push((
                name.clone(),
                studio_core::Template {
                    restype,
                    from: name,
                    gff,
                },
            ));
        }
    }
    if clip.is_empty() {
        return Err(
            "Selection cannot be copied (only objects, props, boxes, lamps, and lights).".into(),
        );
    }
    let count = clip.entries.len()
        + clip.area.props.len()
        + clip.area.boxes.len()
        + clip.area.lamps.len()
        + clip.area.lights.len();
    state.say(format!(
        "Copied {count} objects ({} templates).",
        clip.templates.len()
    ));
    Ok(clip.write())
}

/// Pastes the copy `text` with its middle where the view looks
/// (`place_point`), as one edit.
pub(crate) fn paste(
    state: &mut EditorState,
    text: &str,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Result<(), String> {
    let mut clip = studio_core::clip::Clip::read(text)?;
    let at = place_point(state, cameras);
    // A copied template this level reads the same already stays out of
    // the project: the game's own shared ones, most often.
    let project = &state.editor.project;
    let resolver = &state.setup.resolver;
    clip.templates.retain(|(name, made)| {
        project.templates.contains_key(name)
            || resolver
                .read(name, made.restype)
                .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
                .is_none_or(|had| had != made.gff)
    });
    // The names a pasted template must keep clear of: the install's, of
    // each copied template's kind, among the names a new one could take.
    let resolver = &state.setup.resolver;
    let series = own_series(&state.editor.project.name);
    let mut taken = Vec::new();
    for (name, made) in &clip.templates {
        // `template::fresh_name`'s names, `kjeN_from` cut to a resref. A
        // number outside the project's own series is taken too
        // (`own_series`).
        let names = std::iter::once((0, name.clone()))
            .chain((1..SERIES * 9).map(|n| (n, studio_core::template::series_name(n, &made.from))));
        for (n, candidate) in names {
            let outside = n != 0 && n % SERIES != series;
            if !state.editor.project.templates.contains_key(&candidate)
                && (outside || resolver.find(&candidate, made.restype).is_some())
            {
                taken.push(candidate);
            }
        }
    }
    let count = clip.entries.len()
        + clip.area.props.len()
        + clip.area.boxes.len()
        + clip.area.lamps.len()
        + clip.area.lights.len();
    state.apply(Edit::Paste {
        clip: Box::new(clip),
        at,
        taken,
    });
    state.say(format!("Pasted {count} objects."));
    Ok(())
}

/// A conversation's line by its words: `line N` or `reply N`.
pub(super) fn node_at(side: &str, n: &str) -> Result<(studio_core::dialog::Side, usize), String> {
    use studio_core::dialog::Side;
    let side = match side {
        "line" | "entry" => Side::Entry,
        "reply" => Side::Reply,
        _ => return Err(format!("{side:?}: a node is a line or a reply")),
    };
    let n = n
        .parse::<usize>()
        .map_err(|_| format!("{n:?} is not a node's number"))?;
    Ok((side, n))
}

/// A link by its words: `start I`, or `line N I` / `reply N I`.
pub(super) fn link_at(words: &[&str]) -> Result<(studio_core::dialog::LinkAt, usize), String> {
    use studio_core::dialog::LinkAt;
    let number = |word: &str| {
        word.parse::<usize>()
            .map_err(|_| format!("{word:?} is not a link's number"))
    };
    match words {
        ["start", i, ..] => Ok((LinkAt::Start(number(i)?), 2)),
        [side, n, i, ..] => {
            let (side, n) = node_at(side, n)?;
            Ok((LinkAt::From(side, n, number(i)?), 3))
        }
        _ => Err("a link is start I, or line N I, or reply N I".into()),
    }
}

/// `edit conversation ...`: the project's conversations made, copied from
/// the game's, changed and tried (`studio_core::dialog`).
pub(super) fn conversation_command(
    state: &mut EditorState,
    words: &[&str],
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Result<(), String> {
    use studio_core::dialog::Edit as Talk;
    let none = |word: &str| {
        if word == "-" {
            String::new()
        } else {
            word.to_ascii_lowercase()
        }
    };
    match words {
        ["new", name] => {
            state.apply(Edit::NewConversation {
                name: name.to_string(),
                base: None,
            });
            state
                .pending_ui
                .push(vec!["conversation".into(), name.to_ascii_lowercase()]);
            return Ok(());
        }
        ["copy", name] => {
            let name = name.to_ascii_lowercase();
            if let Some(file) = state.setup.record_file(ResType::DLG, &name) {
                return Err(by_record("this conversation", file));
            }
            let bytes = state
                .setup
                .resolver
                .read(&name, ResType::DLG)
                .ok_or(format!("the game has no conversation {name}"))?;
            let gff =
                fmt_odyssey::gff::Gff::parse(&bytes).map_err(|error| format!("{name}: {error}"))?;
            state.apply(Edit::NewConversation {
                name: name.clone(),
                base: Some(gff),
            });
            state.pending_ui.push(vec!["conversation".into(), name]);
            return Ok(());
        }
        ["drop", name] => {
            state.apply(Edit::DropConversation(name.to_ascii_lowercase()));
            return Ok(());
        }
        ["try", name, on, picks @ ..] => {
            let picks = picks
                .iter()
                .map(|pick| {
                    pick.parse::<u8>()
                        .map_err(|_| format!("{pick:?} is not a reply's place"))
                })
                .collect::<Result<Vec<u8>, String>>()?;
            return try_conversation(state, name, on, picks, cameras);
        }
        _ => {}
    }
    let [name, rest @ ..] = words else {
        return Err(
            "edit conversation takes new, copy, drop, try, or a conversation's name".into(),
        );
    };
    let name = name.to_ascii_lowercase();
    // How many lines and replies the conversation has: a new node takes
    // the next number of its side.
    let count = |state: &EditorState, list: &str| {
        (state.editor.project.conversations.get(&name)).map(|gff| gff.root.list(list).len())
    };
    let named = |side: studio_core::dialog::Side, at: usize| match side {
        studio_core::dialog::Side::Entry => format!("line {at}"),
        studio_core::dialog::Side::Reply => format!("reply {at}"),
    };
    let list_of = |side: studio_core::dialog::Side| match side {
        studio_core::dialog::Side::Entry => "EntryList",
        studio_core::dialog::Side::Reply => "ReplyList",
    };
    match rest {
        // A node made with its text in one step. `say start TEXT` is a
        // line the conversation starts with. `say reply N TEXT` is the
        // line that answers reply N. `say line N TEXT` is a reply to line
        // N. The answer is the new node's number.
        ["say", "start", text @ ..] | ["say", _, _, text @ ..] if !text.is_empty() => {
            let under = match rest {
                ["say", "start", ..] => None,
                ["say", side, n, ..] => Some(node_at(side, n)?),
                _ => unreachable!("matched above"),
            };
            let side = under.map_or(studio_core::dialog::Side::Entry, |(side, _)| side.other());
            let at = count(state, list_of(side))
                .ok_or(format!("the project has no conversation {name}"))?;
            state.apply_many(vec![
                Edit::Conversation(name.clone(), Talk::Add { under }),
                Edit::Conversation(name.clone(), Talk::Text(side, at, text.join(" "))),
            ]);
            state.answer = Some(named(side, at));
            return Ok(());
        }
        // Several replies to one line, each with its text, in one step:
        // the choices of a question. The answer is their numbers.
        ["replies", "line", n, texts @ ..] if !texts.is_empty() => {
            let under = node_at("line", n)?;
            let first = count(state, "ReplyList")
                .ok_or(format!("the project has no conversation {name}"))?;
            let mut edits = Vec::new();
            for (place, text) in texts.iter().enumerate() {
                edits.push(Edit::Conversation(
                    name.clone(),
                    Talk::Add { under: Some(under) },
                ));
                edits.push(Edit::Conversation(
                    name.clone(),
                    Talk::Text(
                        studio_core::dialog::Side::Reply,
                        first + place,
                        (*text).to_string(),
                    ),
                ));
            }
            state.apply_many(edits);
            state.answer = Some(format!("replies {first} to {}", first + texts.len() - 1));
            return Ok(());
        }
        // Several replies led to one line that is shown elsewhere: the
        // wrong answers of a quiz, which all lead to the same line.
        ["lead", "line", to, "from", replies @ ..] if !replies.is_empty() => {
            let to: usize = to
                .parse()
                .map_err(|_| format!("{to:?} is not a line's number"))?;
            let mut edits = Vec::new();
            for reply in replies {
                edits.push(Edit::Conversation(
                    name.clone(),
                    Talk::LinkTo {
                        from: Some(node_at("reply", reply)?),
                        to,
                    },
                ));
            }
            state.apply_many(edits);
            return Ok(());
        }
        // A skill check on a link (`studio_core::checks`): `check LINK SKILL
        // SCORE [COST]`, or `check LINK none`.
        ["check", link @ ..] => {
            let (at, used) = link_at(link)?;
            let check = match &link[used..] {
                ["none"] => None,
                [skill, score, cost @ ..] if cost.len() <= 1 => {
                    let score =
                        (score.parse::<i32>()).map_err(|_| format!("{score:?} is not a score"))?;
                    let cost = match cost.first() {
                        Some(cost) => (cost.parse::<u32>())
                            .map_err(|_| format!("{cost:?} is not a number of items"))?,
                        None => 0,
                    };
                    Some(studio_core::checks::Check {
                        skill: skill.to_ascii_lowercase(),
                        score,
                        cost,
                    })
                }
                _ => return Err("a check is SKILL SCORE [COST], or none".into()),
            };
            let said = match &check {
                Some(check) => format!("the link's skill check: {}", check.described()),
                None => "the link has no skill check now".to_string(),
            };
            set_check(state, &name, at, check)?;
            state.say(said);
            return Ok(());
        }
        // The script of a line that spends a check's cost is the one it
        // runs once the cost is spent.
        ["script", side, n, script] => {
            let (side, n) = node_at(side, n)?;
            let gff = (state.editor.project.conversations.get(&name))
                .ok_or(format!("the project has no conversation {name}"))?;
            let dlg = studio_core::dialog::read(gff);
            let nodes = match side {
                studio_core::dialog::Side::Entry => &dlg.entries,
                studio_core::dialog::Side::Reply => &dlg.replies,
            };
            let runs = nodes
                .get(n)
                .map_or_else(String::new, |node| node.script.script.clone());
            if payment_of(state, &runs).is_some() {
                return set_payment_then(state, &runs, &none(script));
            }
        }
        // A plain `add` answers the new node's number too.
        ["add"] | ["add", _, _] => {
            let under = match rest {
                ["add", side, n] => Some(node_at(side, n)?),
                _ => None,
            };
            let side = under.map_or(studio_core::dialog::Side::Entry, |(side, _)| side.other());
            if let Some(at) = count(state, list_of(side)) {
                state.answer = Some(named(side, at));
            }
        }
        _ => {}
    }
    let change = match rest {
        ["add"] => Talk::Add { under: None },
        ["add", side, n] => Talk::Add {
            under: Some(node_at(side, n)?),
        },
        ["text", side, n, text @ ..] => {
            let (side, n) = node_at(side, n)?;
            Talk::Text(side, n, text.join(" "))
        }
        ["speaker", side, n, tag] => {
            let (side, n) = node_at(side, n)?;
            Talk::Speaker(
                side,
                n,
                if *tag == "-" {
                    String::new()
                } else {
                    tag.to_string()
                },
            )
        }
        ["listener", side, n, tag] => {
            let (side, n) = node_at(side, n)?;
            Talk::Listener(
                side,
                n,
                if *tag == "-" {
                    String::new()
                } else {
                    tag.to_string()
                },
            )
        }
        ["script", side, n, script] => {
            let (side, n) = node_at(side, n)?;
            Talk::Script(side, n, none(script))
        }
        ["quest", side, n, quest, entry] => {
            let (side, n) = node_at(side, n)?;
            let entry = entry
                .parse::<u32>()
                .map_err(|_| format!("{entry:?} is not an entry's number"))?;
            Talk::Quest(side, n, quest.to_string(), entry)
        }
        ["condition", link @ ..] => {
            let (at, used) = link_at(link)?;
            let script = link
                .get(used)
                .ok_or("a condition names a script, or - for none")?;
            Talk::Condition(at, none(script))
        }
        ["link", "start", to] => Talk::LinkTo {
            from: None,
            to: to
                .parse()
                .map_err(|_| format!("{to:?} is not a line's number"))?,
        },
        ["link", side, n, to] => Talk::LinkTo {
            from: Some(node_at(side, n)?),
            to: to
                .parse()
                .map_err(|_| format!("{to:?} is not a node's number"))?,
        },
        ["unlink", link @ ..] => Talk::Unlink(link_at(link)?.0),
        ["up", link @ ..] => Talk::Shift(link_at(link)?.0, -1),
        ["down", link @ ..] => Talk::Shift(link_at(link)?.0, 1),
        ["delete", side, n] => {
            let (side, n) = node_at(side, n)?;
            Talk::Delete(side, n)
        }
        ["end", script] => Talk::End(none(script)),
        ["screen", kind] => Talk::Screen(match *kind {
            "talk" => 0,
            "computer" => 1,
            "rakatan" => 2,
            _ => return Err("a conversation is shown as talk, computer or rakatan".into()),
        }),
        ["abort", script] => Talk::Abort(none(script)),
        _ => {
            return Err(
                "a conversation's change is add, text, speaker, listener, script, quest, condition, link, unlink, up, down, delete, end or abort"
                    .into(),
            );
        }
    };
    state.apply(Edit::Conversation(name, change));
    Ok(())
}

/// Saves, then plays the project's conversation `name` headless with the
/// player talking to the object tagged `on`, answering by `picks`
/// (`kjk try-conversation`).
pub(crate) fn try_conversation(
    state: &mut EditorState,
    name: &str,
    on: &str,
    picks: Vec<u8>,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Result<(), String> {
    if state.script_try.is_some() {
        return Err("a try is running".into());
    }
    let name = name.to_ascii_lowercase();
    // A conversation is named as a script is.
    if studio_core::checks::script_problem(&name).is_some() {
        return Err(format!(
            "Invalid conversation name {name:?}: use 1–16 letters, digits, _, -, +, or !."
        ));
    }
    command(state, &["save"], cameras)?;
    let project = &state.editor.project;
    let profile = crate::test_play::write_work_profile(project)?;
    let plan = crate::script_edit::Plan {
        program: state.setup.program.clone(),
        profile,
        game: project.game.clone(),
        module: project.module.clone(),
        script: name.clone(),
        on: Some(on.to_string()),
        seconds: 40.0,
        debug: None,
        conversation: Some(picks),
    };
    state.script_try = Some(crate::script_edit::Try::start(plan));
    state.say(format!("trying the conversation {name} with {on}"));
    Ok(())
}

/// The text of the project's script `name`: its draft, else its file in `override/`.
pub(crate) fn script_text(state: &EditorState, name: &str) -> Option<String> {
    if let Some(draft) = state.drafts.get(name) {
        return Some(draft.text.clone());
    }
    let bytes = state.editor.project.source_now(name)?;
    Some(bytes.into_iter().map(char::from).collect())
}

/// The script an object runs on `event`, and its blocks: `None` when the
/// script is no script of blocks (written by hand, or the game's), and
/// none at all when the event runs nothing.
pub(crate) fn event_blocks(
    state: &EditorState,
    target: Target,
    event: &str,
) -> Result<(String, Option<Vec<studio_core::blocks::Block>>), String> {
    let Target::Object(kind, index) = target else {
        return Err("only an object of the area runs scripts".into());
    };
    let entry = state
        .editor
        .entry(kind, index)
        .ok_or("the object is not there")?;
    let gff = state
        .behaviour_source(kind, &entry)
        .ok_or("the object's template does not read")?;
    let script = studio_core::template::scripts(&gff)
        .into_iter()
        .find(|(label, _)| label == event)
        .map(|(_, script)| script)
        .ok_or(format!("the object has no event {event}"))?;
    if script.is_empty() {
        return Ok((script, Some(Vec::new())));
    }
    let blocks = script_text(state, &script).and_then(|text| studio_core::blocks::read(&text));
    Ok((script, blocks))
}

/// Gives an object's `event` the script `blocks` make: the script of blocks
/// it runs already, else a new one (`kjb_N`), written as a draft that the
/// next save writes and compiles.
pub(crate) fn set_blocks(
    state: &mut EditorState,
    target: Target,
    event: &str,
    blocks: Vec<studio_core::blocks::Block>,
) -> Result<(), String> {
    let (script, held) = event_blocks(state, target, event)?;
    let name = if !script.is_empty() && held.is_some() {
        script.clone()
    } else {
        let series = own_series(&state.editor.project.name);
        let taken = |name: &str| {
            outside_series(name, "kjb_", series)
                || state.has_own_script(name)
                || state.drafts.contains_key(name)
                || state.setup.scripts.binary_search(&name.to_string()).is_ok()
        };
        studio_core::blocks::fresh_name(taken)
    };
    let text = studio_core::blocks::write(&blocks);
    let start_id = state.editor.state_id();
    state.apply(Edit::SetDraft(name.to_ascii_lowercase(), Some(text)));
    if script != name {
        state.change_template(target, Change::Script(event.to_string(), name));
        state.editor.join_undo_since_id(start_id);
    }
    state.sync_drafts_from_editor();
    Ok(())
}

/// Holds `text` as the draft of the project's script `name` through `Editor`
/// undo/redo (finding 48), which the next save writes and compiles.
pub(super) fn put_draft(state: &mut EditorState, name: &str, text: String) {
    state.apply(Edit::SetDraft(name.to_ascii_lowercase(), Some(text)));
    state.sync_drafts_from_editor();
}

/// The project's conversation `name`, read, and where its link `at` leads:
/// the side and the number of the line or reply.
pub(super) fn conversation_link(
    state: &EditorState,
    name: &str,
    at: studio_core::dialog::LinkAt,
) -> Result<
    (
        fmt_odyssey::dlg::Dlg,
        studio_core::dialog::Side,
        usize,
        String,
    ),
    String,
> {
    use studio_core::dialog::{LinkAt, Side};
    let gff = (state.editor.project.conversations.get(name))
        .ok_or(format!("the project has no conversation {name}"))?;
    let dlg = studio_core::dialog::read(gff);
    let (side, link) = match at {
        LinkAt::Start(n) => (Side::Entry, dlg.starts.get(n)),
        LinkAt::From(from, parent, n) => {
            let nodes = if from == Side::Entry {
                &dlg.entries
            } else {
                &dlg.replies
            };
            (
                from.other(),
                nodes.get(parent).and_then(|node| node.links.get(n)),
            )
        }
    };
    let link = link.ok_or(format!("the conversation {name} has no such link"))?;
    let (index, condition) = (link.index as usize, link.active.script.to_ascii_lowercase());
    Ok((dlg, side, index, condition))
}

/// The skill check on the link `at` of the project's conversation `name`,
/// if its condition is one (`studio_core::checks`).
pub(crate) fn link_check(
    state: &EditorState,
    name: &str,
    at: studio_core::dialog::LinkAt,
) -> Option<studio_core::checks::Check> {
    let (_, _, _, condition) = conversation_link(state, name, at).ok()?;
    if condition.is_empty() {
        return None;
    }
    studio_core::checks::read_condition(&script_text(state, &condition)?)
}

/// What the script `script` holds when it spends a check's cost: the
/// skill, the cost, and the script it runs after.
pub(crate) fn payment_of(state: &EditorState, script: &str) -> Option<(String, u32, String)> {
    if script.is_empty() {
        return None;
    }
    studio_core::checks::read_payment(&script_text(state, &script.to_ascii_lowercase())?)
}

/// Sets the skill check of the link `at` of the project's conversation
/// `name`, or takes it away (`None`). The check's condition is the link's
/// condition. When the check costs items, the line or reply the link leads
/// to runs a script that spends them, then runs the script it ran before.
/// Taking the check away gives the link no condition, and gives the line
/// or reply back the script it ran before.
pub(crate) fn set_check(
    state: &mut EditorState,
    name: &str,
    at: studio_core::dialog::LinkAt,
    check: Option<studio_core::checks::Check>,
) -> Result<(), String> {
    use studio_core::checks;
    use studio_core::dialog::{Edit as Talk, Side};
    let name = name.to_ascii_lowercase();
    if let Some(why) = check.as_ref().and_then(checks::problem) {
        return Err(why);
    }
    let (dlg, side, index, condition) = conversation_link(state, &name, at)?;
    let node = match side {
        Side::Entry => dlg.entries.get(index),
        Side::Reply => dlg.replies.get(index),
    }
    .ok_or(format!("the conversation {name} has no node {index}"))?;
    let runs = node.script.script.to_ascii_lowercase();
    let held = (!condition.is_empty())
        .then(|| script_text(state, &condition))
        .flatten()
        .is_some_and(|text| checks::is_condition(&text));
    let paid = payment_of(state, &runs);
    // The script the line ran before a check's cost was added to it.
    let then = paid
        .as_ref()
        .map_or_else(|| runs.clone(), |(_, _, then)| then.clone());
    let series = own_series(&state.editor.project.name);
    let fresh = |state: &EditorState, payment: bool| {
        let prefix = if payment { "kjp_" } else { "kjc_" };
        checks::fresh_name(payment, |candidate| {
            outside_series(candidate, prefix, series)
                || state.has_own_script(candidate)
                || state.drafts.contains_key(candidate)
                || state
                    .setup
                    .scripts
                    .binary_search(&candidate.to_string())
                    .is_ok()
        })
    };
    let mut edits = Vec::new();
    match &check {
        Some(check) => {
            let costs = checks::skill(&check.skill).is_some_and(|skill| skill.item.is_some())
                && check.cost > 0;
            // Both scripts are made before either is kept, so a refusal
            // of the second (the line's own script is named with a space
            // or a quote) leaves the first as it was.
            let made = checks::condition(check)?;
            let spends = match costs {
                true => Some(checks::payment(check, &then)?),
                false => None,
            };
            let script = if held {
                condition.clone()
            } else {
                fresh(state, false)
            };
            edits.push(Edit::SetDraft(script.to_ascii_lowercase(), Some(made)));
            if script != condition {
                edits.push(Edit::Conversation(
                    name.clone(),
                    Talk::Condition(at, script),
                ));
            }
            if let Some(spends) = spends {
                let script = if paid.is_some() {
                    runs.clone()
                } else {
                    fresh(state, true)
                };
                edits.push(Edit::SetDraft(script.to_ascii_lowercase(), Some(spends)));
                if script != runs {
                    edits.push(Edit::Conversation(
                        name.clone(),
                        Talk::Script(side, index, script),
                    ));
                }
            } else if paid.is_some() {
                edits.push(Edit::Conversation(
                    name.clone(),
                    Talk::Script(side, index, then.clone()),
                ));
            }
        }
        None => {
            if held {
                edits.push(Edit::Conversation(
                    name.clone(),
                    Talk::Condition(at, String::new()),
                ));
            }
            if paid.is_some() {
                edits.push(Edit::Conversation(
                    name.clone(),
                    Talk::Script(side, index, then.clone()),
                ));
            }
        }
    }
    if !edits.is_empty() {
        state.apply_many(edits);
        state.sync_drafts_from_editor();
    }
    Ok(())
}

/// Sets the script that a line or reply which spends a check's cost runs
/// after it has spent it: the script `payment` spends the cost and then runs
/// `then` (empty for none).
pub(crate) fn set_payment_then(
    state: &mut EditorState,
    payment: &str,
    then: &str,
) -> Result<(), String> {
    let payment = payment.to_ascii_lowercase();
    let (skill, cost, _) =
        payment_of(state, &payment).ok_or(format!("{payment} spends no check's cost"))?;
    let check = studio_core::checks::Check {
        skill,
        score: 0,
        cost,
    };
    let then = then.trim().to_ascii_lowercase();
    let made = studio_core::checks::payment(&check, &then)?;
    put_draft(state, &payment, made);
    Ok(())
}

/// The area's ARE as the project has it now: a new map's, the project's
/// copy of an installed area's, else the install's.
pub(crate) fn area_are(state: &EditorState) -> Option<fmt_odyssey::gff::Gff> {
    let project = &state.editor.project;
    if let Some(are) = &project.are {
        return Some(are.clone());
    }
    install_are(state)
}

/// The installed area's ARE as the install has it.
pub(super) fn install_are(state: &EditorState) -> Option<fmt_odyssey::gff::Gff> {
    let read = || {
        let bytes = state
            .setup
            .resolver
            .read(&state.editor.project.area, ResType::ARE)?;
        fmt_odyssey::gff::Gff::parse(&bytes).ok()
    };
    state.install_are.get_or_init(read).clone()
}

/// Changes one of the area's settings (`studio_core::settings`).
pub(crate) fn change_area(state: &mut EditorState, change: studio_core::settings::AreaChange) {
    let base = (state.editor.project.map.is_none() && state.editor.project.are.is_none())
        .then(|| install_are(state))
        .flatten();
    state.apply(Edit::Area { change, base });
}

/// `change_area` for a change the window makes. A number or a colour of
/// the area is changed once a frame while its slider or picker is dragged,
/// so those changes are a run named by the setting (`apply_run`).
pub(crate) fn change_area_run(state: &mut EditorState, change: studio_core::settings::AreaChange) {
    use studio_core::settings::AreaChange;
    let key = match &change {
        AreaChange::Property(label, _) | AreaChange::Are(label, _) => format!("area {label}"),
        // Every room at once is one step to undo.
        AreaChange::RoomAcoustics(..) => "area echo".to_string(),
        _ => return change_area(state, change),
    };
    let base = (state.editor.project.map.is_none() && state.editor.project.are.is_none())
        .then(|| install_are(state))
        .flatten();
    state.apply_run(&key, Edit::Area { change, base });
}

/// The rooms of the level, each with its number of the kind of room it is, if
/// it has one. A new map's rooms have an entry in its ARE, `are`, once one is
/// set.
pub(crate) fn echoing_rooms(
    state: &EditorState,
    are: &fmt_odyssey::gff::Gff,
) -> Vec<(String, Option<u32>)> {
    let listed = studio_core::settings::room_acoustics(are);
    let project = &state.editor.project;
    match &project.map {
        Some(map) => (0..map.rooms.len())
            .map(|at| {
                let name = map_build::kotor::room_name(&project.module, at);
                let kind = (listed.iter())
                    .find(|(room, _)| room.eq_ignore_ascii_case(&name))
                    .and_then(|(_, kind)| *kind);
                (name, kind)
            })
            .collect(),
        None => listed,
    }
}

/// `edit area ...`: the area's music, ambient sound, fog, ambient light and
/// scripts, and a new map's module scripts.
pub(super) fn area_command(state: &mut EditorState, words: &[&str]) -> Result<(), String> {
    use fmt_odyssey::gff::GffValue;
    use studio_core::settings::{AreaChange, colour_value};
    let row = |word: &str| -> Result<u32, String> {
        word.parse::<u32>()
            .map_err(|_| format!("{word:?} is not a row's number"))
    };
    let colour = |words: &[&str]| -> Result<u32, String> {
        match words {
            [r, g, b] => Ok(colour_value([number(r)?, number(g)?, number(b)?])),
            _ => Err("a colour is three numbers from 0 to 1: R G B".into()),
        }
    };
    let script = |word: &str| {
        if word == "-" {
            String::new()
        } else {
            word.to_ascii_lowercase()
        }
    };
    let change = match words {
        ["music", when @ ("day" | "night" | "battle"), n] => {
            let label = match *when {
                "day" => "MusicDay",
                "night" => "MusicNight",
                _ => "MusicBattle",
            };
            AreaChange::Property(label.into(), row(n)?)
        }
        ["ambience", when @ ("day" | "night"), n] => {
            let label = if *when == "day" {
                "AmbientSndDay"
            } else {
                "AmbientSndNight"
            };
            AreaChange::Property(label.into(), row(n)?)
        }
        ["volume", when @ ("day" | "night"), n] => {
            let label = if *when == "day" {
                "AmbientSndDayVol"
            } else {
                "AmbientSndNitVol"
            };
            AreaChange::Property(label.into(), row(n)?.min(127))
        }
        ["fog", on @ ("on" | "off")] => {
            AreaChange::Are("SunFogOn".into(), GffValue::Byte(u8::from(*on == "on")))
        }
        // Both ends of the fog as one edit, one undo step.
        ["fog", near, far] => {
            let (near, far) = (number(near)?, number(far)?);
            let base = (state.editor.project.map.is_none() && state.editor.project.are.is_none())
                .then(|| install_are(state))
                .flatten();
            let edits = [("SunFogNear", near), ("SunFogFar", far)]
                .into_iter()
                .map(|(label, value)| Edit::Area {
                    change: AreaChange::Are(label.into(), GffValue::Float(value.to_bits())),
                    base: base.clone(),
                })
                .collect();
            state.apply_many(edits);
            return Ok(());
        }
        ["fog", "colour", rgb @ ..] => {
            AreaChange::Are("SunFogColor".into(), GffValue::Dword(colour(rgb)?))
        }
        ["ambient", rgb @ ..] => {
            AreaChange::Are("DynAmbientColor".into(), GffValue::Dword(colour(rgb)?))
        }
        ["script", label, name] => AreaChange::Are(
            (*label).to_string(),
            GffValue::ResRef(script(name).into_bytes()),
        ),
        ["module", "script", label, name] => {
            AreaChange::ModuleScript((*label).to_string(), script(name))
        }
        ["weather", kind, chance] => {
            let label = (studio_core::settings::WEATHER_CHANCES.iter())
                .find(|(_, name)| name == kind)
                .map(|(label, _)| *label)
                .ok_or("edit area weather takes rain, snow or lightning")?;
            let chance = chance
                .parse::<i32>()
                .map_err(|_| format!("{chance:?} is not a chance from 0 to 100"))?;
            AreaChange::Are(label.into(), GffValue::Int(chance))
        }
        ["wind", power] => {
            let power = power
                .parse::<i32>()
                .map_err(|_| format!("{power:?} is not a wind from 0 to 2"))?;
            AreaChange::Are(studio_core::settings::WIND.into(), GffValue::Int(power))
        }
        ["indoors", on @ ("on" | "off")] => {
            let flags = area_are(state)
                .and_then(|are| are.root.uint("Flags"))
                .unwrap_or(0);
            let flags = if *on == "on" {
                flags | studio_core::settings::INDOORS
            } else {
                flags & !studio_core::settings::INDOORS
            };
            AreaChange::Are("Flags".into(), GffValue::Dword(flags))
        }
        ["dry", room, on @ ("on" | "off")] => AreaChange::DryRoom((*room).to_string(), *on == "on"),
        ["echo", room, kind] => {
            let kind = match *kind {
                "none" => None,
                kind => Some(
                    (kind.parse::<u8>())
                        .map_err(|_| format!("{kind:?} is not a kind of room from 0 to 23"))?,
                ),
            };
            if *room == "all" {
                let are = area_are(state).ok_or("the area's ARE was not read")?;
                for (room, _) in echoing_rooms(state, &are) {
                    change_area_run(state, AreaChange::RoomAcoustics(room, kind));
                }
                return Ok(());
            }
            AreaChange::RoomAcoustics(room.to_string(), kind)
        }
        ["sky", "none"] => AreaChange::JaSky(None),
        ["sky", name] => {
            let name = name.to_ascii_lowercase();
            if !state.setup.ja_skies.contains(&name) {
                return Err(format!(
                    "Jedi Academy has no sky box {name}: the catalog's ja_skies lists them"
                ));
            }
            AreaChange::JaSky(Some(name))
        }
        _ => {
            return Err(
                "edit area takes music, ambience, volume, fog, ambient, weather, wind, indoors, dry, echo, script, module script or sky"
                    .into(),
            );
        }
    };
    change_area(state, change);
    Ok(())
}

/// The entry area of `module` and its GIT as the install has it: the
/// project's own area's as the editor has it, another module's read once.
pub(crate) fn module_area(
    state: &mut EditorState,
    module: &str,
) -> Result<(String, fmt_odyssey::gff::Gff), String> {
    let module = module.to_ascii_lowercase();
    if module == state.editor.project.module {
        return Ok((
            state.editor.project.area.clone(),
            state.editor.project.git.clone(),
        ));
    }
    // Another level of the project, a new map among them, as the project
    // has it.
    if let Some(level) = state.editor.project.parked.get(&module) {
        return Ok((level.area.clone(), level.git.clone()));
    }
    if !state.setup.modules.contains(&module) {
        return Err(format!(
            "neither the game nor the project has a level {module}"
        ));
    }
    let game = state.setup.game;
    state
        .module_facts
        .entry(module.clone())
        .or_insert_with(|| {
            let resolver = kjk_game::viewer::resolver(&kjk_game::discover(), game, Some(&module))?;
            let ifo = resolver
                .read("module", ResType::IFO)
                .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
                .ok_or(format!("{module} has no module.ifo"))?;
            let area = ifo
                .root
                .resref("Mod_Entry_Area")
                .map(|area| area.to_ascii_lowercase())
                .ok_or(format!("{module}'s module.ifo names no entry area"))?;
            let git = resolver
                .read(&area, ResType::GIT)
                .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
                .ok_or(format!("{module}'s area {area} has no GIT"))?;
            Ok((area, git))
        })
        .clone()
}

/// The doors and waypoints of `module`'s entry area a link can arrive at.
pub(crate) fn arrivals(
    state: &mut EditorState,
    module: &str,
) -> Result<Vec<(String, bool)>, String> {
    module_area(state, module).map(|(_, git)| studio_core::git::arrivals(&git))
}

/// Leads the selected door or trigger to `module` (nowhere when empty),
/// arriving at the door or waypoint tagged `tag` (the module's entry when
/// empty).
pub(crate) fn link(state: &mut EditorState, module: &str, tag: &str) -> Result<(), String> {
    let target = selected(state)?;
    let Target::Object(kind @ (Kind::Door | Kind::Trigger), _) = target else {
        return Err("select a door or a trigger to lead it somewhere".into());
    };
    let _ = kind;
    let module = module.to_ascii_lowercase();
    let to_door = if module.is_empty() || tag.is_empty() {
        false
    } else {
        let arrivals = arrivals(state, &module)?;
        let found = arrivals
            .iter()
            .find(|(own, _)| own.eq_ignore_ascii_case(tag))
            .ok_or(format!("{module} has no door or waypoint tagged {tag}"))?;
        found.1
    };
    state.change_template(
        target,
        Change::Link(studio_core::template::Link {
            module,
            to: tag.to_string(),
            to_door,
        }),
    );
    Ok(())
}

/// Leads a door or trigger of `module`'s entry area (its kind and its place
/// in that kind's list) into this project's level, arriving at the door or
/// waypoint tagged `tag` here (the entry when empty).
pub(crate) fn entrance(
    state: &mut EditorState,
    module: &str,
    (kind, index): (&str, &str),
    tag: &str,
) -> Result<(), String> {
    let module = module.to_ascii_lowercase();
    if module == state.editor.project.module {
        return Err("that is this level: select the door or trigger and set where it leads".into());
    }
    let kind = match kind {
        "door" => Kind::Door,
        "trigger" => Kind::Trigger,
        _ => return Err(format!("{kind:?}: a way in is a door or a trigger")),
    };
    let index: usize = index
        .parse()
        .map_err(|_| format!("{index:?} is not a place in the list"))?;
    let (area, git) = module_area(state, &module)?;
    let own = state.editor.project.module.clone();
    let to_door = if tag.is_empty() {
        false
    } else {
        let here = studio_core::git::arrivals(&state.editor.project.git);
        here.iter()
            .find(|(own_tag, _)| own_tag.eq_ignore_ascii_case(tag))
            .ok_or(format!("this level has no door or waypoint tagged {tag}"))?
            .1
    };
    let base = (!state.editor.project.others.contains_key(&area)).then_some(git);
    state.apply(Edit::LinkOther {
        module,
        area,
        base,
        kind,
        index,
        link: studio_core::template::Link {
            module: own,
            to: tag.to_string(),
            to_door,
        },
    });
    Ok(())
}

/// The project's item `name`, refused when the project has no such item.
pub(super) fn own_item(state: &EditorState, name: &str) -> Result<studio_core::Template, String> {
    let name = name.to_ascii_lowercase();
    (state.editor.project.templates.get(&name))
        .filter(|made| made.restype == ResType::UTI)
        .cloned()
        .ok_or(format!(
            "the project has no item {name}: item new NAME BASE makes one from one of the game's"
        ))
}

/// How long the editor's work takes (`live.json`'s `timings`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Timings {
    /// A frame's time, smoothed over about the last second, milliseconds.
    pub(crate) frame_ms: f32,
    /// The longest frame among the last `Timings::WINDOW` frames.
    pub(crate) frame_worst_ms: f32,
    /// The longest frame of the window being counted, and how many of its
    /// frames have passed.
    counting: (f32, u32),
    /// How long the scene took to build the last time it was drawn again.
    pub(crate) redraw_ms: f32,
    /// How long the last save took.
    pub(crate) save_ms: f32,
}

impl Timings {
    /// How many frames the longest frame is taken over.
    const WINDOW: u32 = 120;

    /// Takes one frame's time.
    pub(super) fn frame(&mut self, ms: f32) {
        self.frame_ms = if self.frame_ms == 0.0 {
            ms
        } else {
            self.frame_ms * 0.97 + ms * 0.03
        };
        self.counting = (self.counting.0.max(ms), self.counting.1 + 1);
        if self.counting.1 >= Timings::WINDOW {
            self.frame_worst_ms = self.counting.0;
            self.counting = (0.0, 0);
        }
    }
}

/// How many series of numbers the names of copies are dealt into
/// (`own_series`).
pub(super) const SERIES: u32 = 251;

/// The series of numbers the project's copies are named with, from 1 to
/// 250, made from the project's name. The editor names a copy of a
/// template `kjeN_NAME` and a script of logic blocks `kjb_N`. Every project
/// counting N from 1 would give two mods files of one name, and the games
/// read one file of a name. So a project takes only the numbers that leave
/// its series when divided by 251: for the series 117, the numbers 117,
/// 368, 619 and on. Two projects get the same series once in 250 times,
/// and kjk says at its start when two mods bring a file of one name
/// (`studio_core::mods`).
pub(super) fn own_series(project: &str) -> u32 {
    let digest = blake3::hash(project.to_ascii_lowercase().as_bytes());
    let bytes = digest.as_bytes();
    let number = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    1 + number % (SERIES - 1)
}

/// Whether `name` is `PREFIX` and a number of another project's series: a
/// name this project leaves alone.
pub(super) fn outside_series(name: &str, prefix: &str, series: u32) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else {
        return false;
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits
        .parse::<u32>()
        .is_ok_and(|number| number % SERIES != series)
}

/// A row of a table a command names: a whole number from 0.
pub(super) fn row_number(word: &str) -> Result<u16, String> {
    word.parse::<u16>()
        .map_err(|_| format!("{word} is not a row: a whole number from 0"))
}

/// The rows of the 2DA `table` as a picker lists them: each row's number
/// and its name (its talk-table `name`, with its label where that says
/// something else). Rows with neither are left out.
pub(crate) fn table_names(state: &EditorState, table: &str) -> Vec<(u16, String)> {
    let mut rows = Vec::new();
    let Some(two) = state.table(table) else {
        return rows;
    };
    let talk = state.setup.talk.as_deref();
    for row in 0..two.row_labels.len().min(usize::from(u16::MAX)) {
        let named = two
            .text(row, "name")
            .and_then(|cell| cell.parse::<u32>().ok())
            .and_then(|strref| talk?.text(strref))
            .map(|text| studio_core::game_text(text).trim().to_string())
            .filter(|text| !text.is_empty() && !text.starts_with("Bad Strref"));
        let label = two
            .text(row, "label")
            .filter(|label| !label.is_empty() && label != "****");
        let shown = match (named, label) {
            (Some(name), Some(label)) if !name.eq_ignore_ascii_case(&label) => {
                format!("{name} ({label})")
            }
            (Some(name), _) => name,
            (None, Some(label)) => label,
            (None, None) => continue,
        };
        rows.push((row as u16, shown));
    }
    rows
}

/// What the game's `itempropdef.2da` says of one kind of item property.
pub(crate) struct PropertyKind {
    /// Its name, as the editor shows it.
    pub name: String,
    /// The table its subtype is a row of, when it has subtypes.
    pub subtypes: Option<String>,
    /// Its row of `iprp_costtable.2da` and the table that row names, which
    /// its value is a row of.
    pub values: Option<(u8, String)>,
    /// Its row of `iprp_paramtable.2da` and the table that row names, when
    /// the property itself takes a parameter.
    pub params: Option<(u8, String)>,
}

/// The table row `at` of `index` names under `column`, with `at`.
pub(super) fn indexed_table(
    state: &EditorState,
    index: &str,
    at: Option<i64>,
    column: &str,
) -> Option<(u8, String)> {
    let at = u8::try_from(at?).ok().filter(|at| *at != 255)?;
    let table = state.table(index)?.resref(usize::from(at), column)?;
    Some((at, table))
}

/// The kind of item property row `row` of `itempropdef.2da` is, when the
/// game has one there.
pub(crate) fn property_kind(state: &EditorState, row: u16) -> Option<PropertyKind> {
    let def = state.table("itempropdef")?;
    let at = usize::from(row);
    if at >= def.row_labels.len() {
        return None;
    }
    let name = (table_names(state, "itempropdef").into_iter())
        .find(|(found, _)| *found == row)?
        .1;
    Some(PropertyKind {
        name,
        subtypes: def.resref(at, "subtyperesref"),
        values: indexed_table(
            state,
            "iprp_costtable",
            def.int(at, "costtableresref"),
            "name",
        ),
        params: indexed_table(
            state,
            "iprp_paramtable",
            def.int(at, "param1resref"),
            "tableresref",
        ),
    })
}

/// How many rows the 2DA `table` has.
pub(crate) fn table_len(state: &EditorState, table: &str) -> usize {
    state.table(table).map_or(0, |two| two.row_labels.len())
}

/// The parameter table of a property: its own, else the one its subtype's
/// row names (a property that acts on a hit names its duration there).
pub(crate) fn param_table(
    state: &EditorState,
    kind: &PropertyKind,
    subtype: u16,
) -> Option<(u8, String)> {
    kind.params.clone().or_else(|| {
        let table = kind.subtypes.as_deref()?;
        let at = state
            .table(table)?
            .int(usize::from(subtype), "param1resref");
        indexed_table(state, "iprp_paramtable", at, "tableresref")
    })
}

/// The property a command names, checked against the game's tables.
pub(super) fn property_of(
    state: &EditorState,
    row: u16,
    subtype: u16,
    value: u16,
    param: u16,
) -> Result<studio_core::item_props::Property, String> {
    let kind = property_kind(state, row).ok_or(format!(
        "the game has no item property {row}: the command `properties` lists them"
    ))?;
    match &kind.subtypes {
        Some(table) if usize::from(subtype) >= table_len(state, table) => {
            return Err(format!(
                "{} has no subtype {subtype}: its subtypes are the {} rows of {table}",
                kind.name,
                table_len(state, table)
            ));
        }
        None if subtype != 0 => {
            return Err(format!("{} has no subtypes: give 0", kind.name));
        }
        _ => {}
    }
    let cost_table = match &kind.values {
        Some((at, table)) => {
            // A cost table the game names but has no file for (`base1`,
            // of properties that are on or off) takes any value.
            let rows = table_len(state, table);
            if rows > 0 && usize::from(value) >= rows {
                return Err(format!(
                    "{} has no value {value}: its values are the {} rows of {table}",
                    kind.name,
                    table_len(state, table)
                ));
            }
            *at
        }
        None if value != 0 => {
            return Err(format!("{} has no values: give 0", kind.name));
        }
        None => 0,
    };
    let (param_table, param) = match param_table(state, &kind, subtype) {
        Some((at, table)) => {
            if usize::from(param) >= table_len(state, &table) {
                return Err(format!(
                    "{} has no parameter {param}: its parameters are the {} rows of {table}",
                    kind.name,
                    table_len(state, &table)
                ));
            }
            let param_u8 = u8::try_from(param).map_err(|_| {
                format!(
                    "{} parameter {param} exceeds maximum value {}",
                    kind.name,
                    u8::MAX
                )
            })?;
            (at, param_u8)
        }
        None if param != 0 => {
            return Err(format!("{} takes no parameter", kind.name));
        }
        None => (255, 0),
    };
    Ok(studio_core::item_props::Property {
        name: row,
        subtype,
        cost_table,
        value,
        param_table,
        param,
    })
}

/// The name of row `row` of `table`, else the row's number.
pub(super) fn row_shown(state: &EditorState, table: &str, row: u16) -> String {
    (table_names(state, table).into_iter())
        .find(|(at, _)| *at == row)
        .map_or_else(|| format!("row {row}"), |(_, name)| name)
}

/// One property as the editor says it: its kind, its subtype and its value
/// by their names in the game's tables.
pub(crate) fn property_shown(
    state: &EditorState,
    property: &studio_core::item_props::Property,
) -> String {
    let Some(kind) = property_kind(state, property.name) else {
        return format!("property {}", property.name);
    };
    let mut shown = kind.name.clone();
    if let Some(table) = &kind.subtypes {
        shown.push_str(&format!(", {}", row_shown(state, table, property.subtype)));
    }
    // A property that is on or off has a value that says nothing.
    if let Some((_, table)) = &kind.values
        && table_len(state, table) > 0
    {
        shown.push_str(&format!(", {}", row_shown(state, table, property.value)));
    }
    if let Some((_, table)) = param_table(state, &kind, property.subtype) {
        shown.push_str(&format!(
            ", {}",
            row_shown(state, &table, u16::from(property.param))
        ));
    }
    shown
}

/// An item's properties as the editor says them, each after its place in
/// the item's list.
pub(crate) fn properties_shown(state: &EditorState, item: &fmt_odyssey::gff::Gff) -> Vec<String> {
    (studio_core::item_props::properties(item).iter().enumerate())
        .map(|(at, property)| format!("{at}: {}", property_shown(state, property)))
        .collect()
}

/// Every kind of item property the game has, for `properties.json`: each kind with the tables its subtype, value and
/// parameter are rows of, and those tables' rows by name.
pub(crate) fn property_catalog(state: &EditorState) -> serde_json::Value {
    let mut kinds = Vec::new();
    let mut tables = std::collections::BTreeMap::new();
    for (row, _) in table_names(state, "itempropdef") {
        let Some(kind) = property_kind(state, row) else {
            continue;
        };
        let values = kind.values.as_ref().map(|(_, table)| table.clone());
        let params = kind.params.as_ref().map(|(_, table)| table.clone());
        for table in [&kind.subtypes, &values, &params].into_iter().flatten() {
            if !tables.contains_key(table) {
                let rows: Vec<serde_json::Value> = (table_names(state, table).into_iter())
                    .map(|(row, name)| serde_json::json!({"row": row, "name": name}))
                    .collect();
                tables.insert(table.clone(), rows);
            }
        }
        kinds.push(serde_json::json!({
            "row": row,
            "name": kind.name,
            "subtype_table": kind.subtypes,
            "value_table": values,
            "parameter_table": params,
            "add_command": format!(
                "edit item property NAME add {row} {} {}{}",
                if kind.subtypes.is_some() { "SUBTYPE" } else { "0" },
                if values.is_some() { "VALUE" } else { "0" },
                if params.is_some() { " PARAM" } else { "" },
            ),
        }));
    }
    serde_json::json!({
        "note": "SUBTYPE, VALUE and PARAM are rows of the tables named, listed under tables.",
        "properties": kinds,
        "tables": tables,
    })
}

/// Makes `change` in the project's item `name`.
pub(super) fn change_item(
    state: &mut EditorState,
    name: &str,
    change: studio_core::items::ItemChange,
) -> Result<(), String> {
    let mut item = own_item(state, name)?;
    studio_core::items::apply(&mut item.gff, &change)?;
    state.apply(Edit::SetTemplate {
        name: name.to_ascii_lowercase(),
        template: Box::new(item),
    });
    Ok(())
}

/// The quests of the game and of the mods that this mod needs, without the
/// quests of the project itself. The opened game has the saved quests of the
/// project too, so they are taken out. A quest of the project can have the tag
/// of a quest of the game. The game's quest is then put back.
pub(super) fn game_journal(setup: &EditSetup) -> fmt_odyssey::gff::Gff {
    use studio_core::journal::{NAME, category_by_tag, drop_quest, empty, upsert_category};
    let parsed = |bytes: Vec<u8>| fmt_odyssey::gff::Gff::parse(&bytes).ok();
    let all = setup.resolver.read(NAME, ResType::JRL).and_then(parsed);
    let mut jrl = all.unwrap_or_else(empty);
    let own = &setup.project.own_quest_tags;
    if own.is_empty() {
        return jrl;
    }
    let stock = (setup.resolver.read_base(NAME, ResType::JRL)).and_then(parsed);
    for tag in own {
        match stock.as_ref().and_then(|stock| category_by_tag(stock, tag)) {
            Some(quest) => {
                upsert_category(&mut jrl, quest.clone());
            }
            // An error says that the quest is not there, as it must be.
            None => {
                let _ = drop_quest(&mut jrl, tag);
            }
        }
    }
    jrl
}

/// The journal as a player sees it with the project: the quests of the game,
/// and the project's own quests as they are now.
pub(crate) fn journal(state: &EditorState) -> fmt_odyssey::gff::Gff {
    let mut jrl = state.game_journal.clone();
    for quest in state.editor.project.own_quest_categories() {
        studio_core::journal::upsert_category(&mut jrl, quest);
    }
    jrl
}

/// The quest `tag` of `jrl`, with the lines of the talk table that a quest of
/// the game names.
pub(crate) fn shown_quest(
    state: &EditorState,
    jrl: &fmt_odyssey::gff::Gff,
    tag: &str,
) -> Option<studio_core::journal::Shown> {
    let talk = |line| crate::choose::talk_text(state, line);
    studio_core::journal::quest_with(jrl, tag, &talk)
}

/// Whether the project has the quest `tag` itself.
pub(crate) fn own_quest(state: &EditorState, tag: &str) -> bool {
    let own = &state.editor.project.own_quest_tags;
    own.contains(&tag.to_ascii_lowercase())
}

/// The journal, for a change of the quest `tag`. A record takes the place of a
/// whole quest and cannot change one entry of it. A changed quest of the game
/// would therefore be saved as a copy that hides what other mods change in it,
/// so only the project's own quests can be changed.
pub(super) fn journal_to_change(
    state: &EditorState,
    tag: &str,
) -> Result<fmt_odyssey::gff::Gff, String> {
    let jrl = journal(state);
    if !own_quest(state, tag) && studio_core::journal::category_by_tag(&jrl, tag).is_some() {
        return Err(format!(
            "The quest {tag} belongs to the game or to another mod, so kjk Studio does not \
             change it. A mod cannot change one part of such a quest. It can only replace the \
             whole quest, and that would remove the changes that other mods make to it. Make a \
             new quest instead."
        ));
    }
    Ok(jrl)
}

/// Says which file of records makes a thing that Studio only shows.
pub(crate) fn by_record(what: &str, file: &str) -> String {
    format!("The file {file} defines {what}. Edit that file to change this.")
}

/// Makes `jrl` the project's journal, in which the quest `tag` was made,
/// changed or deleted. A save writes only the quests that are the project's
/// own, so the quest becomes one, or stops being one when it was deleted.
pub(super) fn set_journal(state: &mut EditorState, jrl: fmt_odyssey::gff::Gff, tag: &str) {
    let own = match studio_core::journal::quest(&jrl, tag) {
        Some(_) => Edit::MarkQuestOwned(tag.to_string()),
        None => Edit::UnmarkQuestOwned(tag.to_string()),
    };
    let changed = Edit::SetTemplate {
        name: studio_core::journal::NAME.to_string(),
        template: Box::new(studio_core::Template {
            restype: ResType::JRL,
            from: studio_core::journal::NAME.to_string(),
            gff: jrl,
        }),
    };
    state.apply_many(vec![own, changed]);
}

/// Adds a trigger to `module`'s entry area that leads into this project's
/// level: made from the install's trigger template `template`, at `at` in
/// that area. `rest` may name the trigger's tag, then the door or waypoint
/// of this level to arrive at (the level's entry when left out).
pub(super) fn entrance_add(
    state: &mut EditorState,
    module: &str,
    template: &str,
    at: [f32; 3],
    rest: &[&str],
) -> Result<(), String> {
    let module = module.to_ascii_lowercase();
    let template = template.to_ascii_lowercase();
    let own = state.editor.project.module.clone();
    if module == own {
        return Err("that is this level: add the trigger from the asset picker".into());
    }
    if state.setup.triggers.binary_search(&template).is_err() {
        return Err(format!("the install has no trigger template {template}"));
    }
    let (tag, arrival) = match rest {
        [] => (format!("kje_to_{own}"), ""),
        [tag] => ((*tag).to_string(), ""),
        [tag, arrival] => ((*tag).to_string(), *arrival),
        _ => {
            return Err(
                "entrance add takes MODULE TEMPLATE X Y Z, then a tag and an arrival".into(),
            );
        }
    };
    let to_door = if arrival.is_empty() {
        false
    } else {
        let here = studio_core::git::arrivals(&state.editor.project.git);
        here.iter()
            .find(|(own_tag, _)| own_tag.eq_ignore_ascii_case(arrival))
            .ok_or(format!(
                "this level has no door or waypoint tagged {arrival}"
            ))?
            .1
    };
    let (area, git) = module_area(state, &module)?;
    let base = (!state.editor.project.others.contains_key(&area)).then_some(git);
    let trigger_template = state.template_gff(&template, ResType::UTT);
    state.apply(Edit::AddOther {
        module,
        area,
        base,
        template,
        trigger_template,
        position: at,
        tag,
        link: studio_core::template::Link {
            module: own,
            to: arrival.to_string(),
            to_door,
        },
    });
    Ok(())
}

/// A new script of the project, `name`, opened in the viewer: a `main`, or
/// a conversation's `StartingConditional`.
pub(super) fn new_script(
    state: &mut EditorState,
    name: &str,
    conditional: bool,
) -> Result<(), String> {
    let name = name.to_ascii_lowercase();
    let text = crate::script_edit::template(&name, conditional);
    add_script(state, &name, text)
}

/// A new script of the project, `name`, with the text `text`, opened in
/// the viewer. The next save writes and compiles it.
pub(super) fn add_script(state: &mut EditorState, name: &str, text: String) -> Result<(), String> {
    if state.has_own_script(name) || state.drafts.contains_key(name) {
        return Err(format!("the project has a script {name} already"));
    }
    if let Some(problem) = crate::script_edit::name_problem(name) {
        return Err(problem);
    }
    put_draft(state, name, text);
    state.say(format!("new script {name}"));
    state.pending_ui.push(vec!["view".into(), name.to_string()]);
    Ok(())
}

/// A free name for a new script that adds the entry `id` of the quest
/// `tag`: the tag and the number (`kje_vessk_30`), with the tag cut short
/// to fit 16 characters. When that name is taken, a letter goes before the
/// number (`kje_vessk_b30`).
pub(super) fn quest_script_name(state: &EditorState, tag: &str, id: u32) -> Result<String, String> {
    let taken = |name: &str| {
        state.has_own_script(name)
            || state.drafts.contains_key(name)
            || state.setup.scripts.binary_search(&name.to_string()).is_ok()
    };
    let tag: String = (tag.to_ascii_lowercase().chars())
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
        .collect();
    let tag = tag.trim_end_matches('_');
    for letter in std::iter::once(None).chain(('b'..='z').map(Some)) {
        let number = match letter {
            Some(letter) => format!("_{letter}{id}"),
            None => format!("_{id}"),
        };
        let room = 16usize.saturating_sub(number.len());
        let head: String = tag.chars().take(room).collect();
        let name = format!("{}{number}", head.trim_end_matches('_'));
        if crate::script_edit::name_problem(&name).is_none() && !taken(&name) {
            return Ok(name);
        }
    }
    Err(format!("no free name for a script of the quest {tag}"))
}
