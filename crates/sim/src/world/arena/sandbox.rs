//! Sandbox actor changes and Tool Blaster dispatch.
use super::{
    Action, Change, Library, ObjectId, Out, Seat, SeatBody, Sheet, State, TickInput, View,
    factions, flags, script,
};

pub(super) fn customize(
    library: &Library,
    state: &mut State,
    out: &mut Out,
    actor: &script::Thing,
    mut sheet: Sheet,
    data: &crate::sandbox::Customization,
    book: &rules::RuleBook,
) -> bool {
    let mut chosen = crate::combat::sheet::Feats::default();
    for &row in &data.feats {
        if row >= crate::combat::sheet::Feats::ROWS {
            return false;
        }
        chosen.insert(row);
    }
    if data.feats.is_empty() {
        chosen = sheet.feats;
    }
    let mut powers = crate::combat::sheet::Powers::default();
    for &row in &data.powers {
        if row >= crate::combat::sheet::Powers::ROWS {
            return false;
        }
        powers.insert(row);
    }
    if data.powers.is_empty() {
        powers = sheet.powers;
    }
    let faction = match data.hostility {
        crate::sandbox::Hostility::Friendly => factions::FRIENDLY_1,
        crate::sandbox::Hostility::Hostile => factions::HOSTILE_1,
        crate::sandbox::Hostility::Keep => sheet.faction,
    };
    let who = actor.id;
    if !equip_custom_weapons(library, state, out, who, data, book) {
        return false;
    }
    let health = data.hp != 0;
    let force = data.fp != u16::MAX;
    if health {
        sheet.max_hp = data.hp;
    }
    if force {
        sheet.flags |= flags::FIXED_FORCE_POOL;
        sheet.force_levels.fill(0);
        sheet.max_fp = data.fp;
        sheet.bonus_fp = 0;
    }
    sheet.feats = chosen;
    sheet.powers = powers;
    if sheet.faction != faction {
        sheet.faction = faction;
        out.changes.push(Change::CancelCombat { who });
    }
    out.changes.push(Change::Sheet { who, sheet });
    out.changes.push(Change::Flinch {
        who,
        sheet,
        health,
        force,
    });
    true
}

/// A Tool Blaster equipped in the active weapon set.
pub(in crate::world) fn is_tool(item: &crate::inventory::Item) -> bool {
    item.template == crate::inventory::TOOL_BLASTER
        && item
            .slot
            .is_some_and(|slot| crate::inventory::slots::SETS[0].contains(&slot))
}

/// Convert a fresh trigger press into an arena order without editing the recorded input.
pub(in crate::world) fn tool_commands(
    state: &mut State,
    view: &View,
    bodies: &[SeatBody],
    sandbox_commands: &crate::sandbox::Commands,
    inputs: &TickInput,
    out: &mut Out,
) -> Option<TickInput> {
    if sandbox_commands.paused {
        return None;
    }
    let mut tool_input = None;
    if state.sandbox.is_some() {
        for &(seat, _, body) in bodies {
            let equipped = sandbox_commands.equipped.contains(&body.0);
            let alive = view.thing(body).is_some_and(|actor| !actor.dead());
            let pressed = sandbox_commands
                .inputs
                .get(&seat)
                .is_some_and(|command| command.buttons & crate::input::buttons::ATTACK != 0);
            let Some(sandbox) = &mut state.sandbox else {
                continue;
            };
            if sandbox.trigger(body.0, equipped && alive && pressed) {
                let Some(order) = tool_shot(state, seat) else {
                    out.notices.push((
                        None,
                        crate::notice::Notice::Said(
                            "Copy an NPC from the Sandbox Menu first.".into(),
                        ),
                    ));
                    continue;
                };
                tool_input
                    .get_or_insert_with(|| inputs.clone())
                    .act(seat, order);
            }
        }
    }
    tool_input
}

fn tool_shot(state: &State, seat: Seat) -> Option<Action> {
    let tool = state.sandbox.as_ref()?.tools.get(&seat.0)?;
    Some(Action::Arena(
        tool.operation.order(tool.hostile, tool.settings),
    ))
}

/// Resolve the combat template and the selected look from the native roster.
pub fn sandbox_creature(
    library: &Library,
    template: &str,
) -> Option<std::sync::Arc<crate::module::ObjectData>> {
    let (combat, appearance) = crate::sandbox::appearance_parts(template)?;
    let mut facts = library.creature(combat)?.as_ref().clone();
    let look = library.creature(appearance)?;
    let body = look.body?;
    // Keep movement and combat facts from the selected combat build.
    facts.body = Some(crate::module::Body {
        appearance: body.appearance,
        ..facts.body?
    });
    facts.template = template.into();
    Some(std::sync::Arc::new(facts))
}

fn equip_custom_weapons(
    library: &Library,
    state: &mut State,
    out: &mut Out,
    who: ObjectId,
    data: &crate::sandbox::Customization,
    book: &rules::RuleBook,
) -> bool {
    use crate::inventory::slots::{LEFT_WEAPON, RIGHT_WEAPON};
    let catalog = library.items();

    let (main, off) = match &data.weapons {
        crate::sandbox::Weapons::Default => ("", ""),
        crate::sandbox::Weapons::Single(main) => (main.as_str(), ""),
        crate::sandbox::Weapons::Dual { main, off } => {
            (main.as_deref().unwrap_or(""), off.as_deref().unwrap_or(""))
        }
    };
    let valid = |template: &str, slot: u8| {
        catalog.get(template).filter(|item| {
            item.weapon.is_some()
                && item.slots & (1u32 << slot) != 0
                && item.template != crate::inventory::TOOL_BLASTER
        })
    };
    let right = valid(main, RIGHT_WEAPON);
    let left = valid(off, LEFT_WEAPON);
    if (!main.is_empty() && right.is_none()) || (!off.is_empty() && left.is_none()) {
        return false;
    }
    if matches!(data.weapons, crate::sandbox::Weapons::Dual { .. }) {
        let right = right.and_then(|item| item.weapon);
        let left = left.and_then(|item| item.weapon);
        if right.is_some_and(|weapon| !crate::inventory::pairs_with_rules(&weapon, &weapon, book))
            || left
                .is_some_and(|weapon| !crate::inventory::pairs_with_rules(&weapon, &weapon, book))
            || right.zip(left).is_some_and(|(right, left)| {
                !crate::inventory::pairs_with_rules(&right, &left, book)
            })
        {
            return false;
        }
    }
    for (slot, item) in [(RIGHT_WEAPON, right), (LEFT_WEAPON, left)] {
        if matches!(data.weapons, crate::sandbox::Weapons::Default) {
            break;
        }
        let desired = item.map(|item| item.template.as_str());
        let previous = state.in_slot(who.0, slot);
        if previous
            .and_then(|id| state.items.get(&id.0))
            .map(|item| item.template.as_str())
            == desired
        {
            continue;
        }
        if let Some(item) = previous {
            state.destroy_item(out, item);
        }
        if let Some(template) = desired
            && let Some(item) = state.make_item(catalog, template, who.0, 1, None)
        {
            state.equip(catalog, out, item, who.0, slot, who.0);
        }
    }
    true
}
