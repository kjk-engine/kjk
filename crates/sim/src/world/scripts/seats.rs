//! The players' own actions for the scripts: trades, equipping and items,
//! answers, and talking to what they use.

use super::*;
use crate::action::Fitting;

/// The players' trading, equipping and item actions (`script::stores`,
/// `script::items`; whose a member's equipment and items are,
/// `items::may_dress`) in the order they came: whether any came to
/// something, and the items' casts; a refusal is told to its player.
pub(super) fn seat_actions(
    state: &mut State,
    (library, _hooks, _mod_components, book): (
        &script::Library,
        &crate::hooks::Hooks,
        &mut crate::components::ModComponentTables,
        &rules::RuleBook,
    ),
    view: &View,
    (inputs, blacked_out, force_cast_replaced, rules_kotor_replaced, items_combat_replaced): (
        &crate::input::TickInput,
        bool,
        bool,
        bool,
        bool,
    ),
    party: &[(crate::input::Seat, ObjectId)],
    notices: &mut Vec<(Option<ObjectId>, crate::notice::Notice)>,
    out: &mut Out,
) -> (bool, Vec<script::Cast>) {
    let catalog = library.items();
    let mut handled = false;
    let mut casts = Vec::new();
    // The guests' characters that picked a second class this step, once
    // for each pick (`second_class`).
    let mut picked: Vec<ObjectId> = Vec::new();
    for (seat, action) in inputs.actions() {
        // Containers are `world::containers`'.
        if action.container().is_some() {
            continue;
        }
        let Some(&(_, player)) = party.iter().find(|(of, _)| of == seat) else {
            continue;
        };
        if blacked_out
            && (refused(state, catalog, action) || matches!(action, Action::UseItem { .. }))
        {
            continue;
        }
        if state.party.restrict && refused(state, catalog, action) {
            notices.push((
                Some(player),
                crate::notice::Notice::Line(crate::world::SUITED),
            ));
            continue;
        }
        let done = match action {
            Action::Equip { .. } | Action::Unequip(_) => {
                let wearer = script::items::wearer(library, view, state, out, player);
                state
                    .wear_with_rules(catalog, out, (player.0, &wearer), action.clone(), book)
                    .inspect(|()| equipped(library, view, state, player, action))
            }
            // Another party member's equipment (I30 P14).
            Action::EquipOn { who, .. } | Action::UnequipFrom { who, .. } => {
                let (who, wearer) = (
                    ObjectId(*who),
                    script::items::wearer(library, view, state, out, ObjectId(*who)),
                );
                script::items::may_dress(view, state, *seat, player, who)
                    .and_then(|()| {
                        state.wear_with_rules(catalog, out, (who.0, &wearer), action.clone(), book)
                    })
                    .inspect(|()| equipped(library, view, state, who, action))
            }
            // Security is `world::locks`'; a Use is `world::uses`'.
            Action::Unlock { .. } | Action::Use { .. } => continue,
            // Checked as the step's scripts run (`script::levelling`).
            Action::LevelUp(choices) => {
                state.levelling.push((player.0, choices.clone()));
                Ok(())
            }
            Action::LevelUpOn { who, choices } => {
                script::items::may_dress(view, state, *seat, player, ObjectId(*who))
                    .map(|()| state.levelling.push((*who, choices.clone())))
            }
            // The table told to the seat: as a script's open screen shows
            // it, else as the screen opened in play, with why it may not
            // change the party, if it may not.
            Action::ShowParty => {
                let refusal = script::party_refusal(view, state, player);
                let good_evil = |id| {
                    script::influence::sheet(view, out, ObjectId(id)).map(|sheet| sheet.good_evil)
                };
                let roster = state.party.roster(refusal, &state.items, &good_evil);
                let screen = crate::notice::Screen::PartySelection(roster);
                notices.push((Some(player), crate::notice::Notice::Show(screen)));
                continue;
            }
            // The scripts' own step takes these (`script::run_due`).
            Action::ChooseParty(_)
            | Action::SetLeader(_)
            | Action::Lead(_)
            | Action::AiStyle { .. }
            | Action::Solo(_)
            | Action::Travel(_)
            | Action::Pazaak(_)
            | Action::Request { .. }
            | Action::Watch { .. } => continue,
            // A seat taking a companion is `world::drivers`'.
            Action::Play(_) => continue,
            // The party's calls are `world::party`'s.
            Action::Break | Action::Resume | Action::Ready | Action::Force => continue,
            // A switch of `[sim]` modes is `world::modes`'.
            Action::SetModMode { .. } | Action::CrossLink { .. } => continue,
            // A revive is `world::falls`'.
            // Traps' (`world::traps`), which also runs a bash.
            Action::Revive(_)
            | Action::Disarm(_)
            | Action::Recover(_)
            | Action::Mine { .. }
            | Action::Bash(_) => {
                continue;
            }
            // The holster key is the moves' (`world::move_actors`), a race's
            // quit the minigame's (`world::minigame`).
            // The arena's orders are `world::arena`'s.
            // A stance set's pick is `world::stances`'.
            // A readied grenade is the moves' (`movement::ready_grenades`).
            Action::Holster
            | Action::Forfeit
            | Action::Arena(_)
            | Action::PickStance { .. }
            | Action::Grenade(_) => {
                continue;
            }
            // The seat's acting body's sets, or a member's it dresses.
            Action::SwitchWeapons => {
                swap(
                    library,
                    view,
                    state,
                    out,
                    acting(view, seat.0, player),
                    rules_kotor_replaced,
                );
                Ok(())
            }
            Action::SwitchWeaponsOn { who } => {
                let who = ObjectId(*who);
                script::items::may_dress(view, state, *seat, player, who)
                    .map(|()| swap(library, view, state, out, who, rules_kotor_replaced))
            }
            // TSL's Form chosen from the HUD (`combat::forms`): the seat's
            // acting body's, at once, one it knows, told by the game's line
            // for it.
            Action::Form(row) => {
                let body = acting(view, seat.0, player);
                let known = view
                    .thing(body)
                    .and_then(|thing| thing.character)
                    .map(|c| out.sheet(body, c.worn))
                    .filter(|sheet| {
                        crate::combat::forms::ALL.contains(row) && sheet.powers.has(*row)
                    });
                match known {
                    Some(mut sheet) => {
                        sheet.form = *row;
                        out.changes.push(Change::Sheet { who: body, sheet });
                        let line = crate::combat::forms::initiated(*row);
                        notices.push((Some(player), crate::notice::Notice::Line(line)));
                        Ok(())
                    }
                    None => continue,
                }
            }
            // The next feat attack (`combat::picks`): the seat's acting
            // body's, at once; the HUD shows it.
            Action::NextFeat { hand } => {
                let body = acting(view, seat.0, player);
                let next = |sheet: &mut Sheet| crate::combat::picks::Picks::next(sheet, *hand);
                if !changed(view, out, body, next) {
                    continue;
                }
                Ok(())
            }
            // A feat attack chosen from the action bar (`Picks::set`): the
            // seat's acting body's, at once. A line already in use changes
            // nothing the player sees, but the sheet is kept for the mark
            // that the player picked the line (`Picks::player`).
            Action::Feat { hand, line } => {
                let body = acting(view, seat.0, player);
                let mut line_changed = false;
                let set = |sheet: &mut Sheet| {
                    let before = sheet.picks;
                    line_changed = crate::combat::picks::Picks::set(sheet, *hand, *line);
                    sheet.picks != before
                };
                changed(view, out, body, set);
                if !line_changed {
                    continue;
                }
                Ok(())
            }
            // An action bar's edit: a party member's the seat may dress, at
            // once. An edit the bar refuses changes nothing and tells nothing.
            Action::Bar { who, edit } => {
                let who = ObjectId(*who);
                match script::items::may_dress(view, state, *seat, player, who) {
                    Err(notice) => Err(notice),
                    Ok(()) if edit_bar(library, view, state, out, who, *edit) => Ok(()),
                    Ok(()) => continue,
                }
            }
            // The kind an item key uses (`combat::picks`): the seat's acting
            // body's, at once. One not carried is never found by the key.
            Action::PickItem { row } => {
                let body = acting(view, seat.0, player);
                let Some(worn) = view.thing(body).and_then(|thing| thing.character) else {
                    continue;
                };
                let mut sheet = out.sheet(body, worn.worn);
                let Some(shelf) = sheet.picks.pick_item(*row, &sheet.items) else {
                    continue;
                };
                out.changes.push(Change::Sheet { who: body, sheet });
                if matches!(
                    shelf,
                    crate::combat::items::Shelf::Grenade | crate::combat::items::Shelf::Launcher
                ) {
                    out.changes.push(Change::DropCharge { who: body });
                }
                Ok(())
            }
            // The mine kit the mine key lays (`Picks::mine`): the seat's
            // acting body's, at once. A row the party carries no kit of
            // changes nothing.
            Action::PickMine { row } => {
                let body = acting(view, seat.0, player);
                let carried =
                    (crate::world::traps::kits(state, catalog).iter()).any(|(_, kit)| kit == row);
                let character = view.thing(body).and_then(|thing| thing.character);
                let Some(worn) = character.filter(|_| carried) else {
                    continue;
                };
                let mut sheet = out.sheet(body, worn.worn);
                if sheet.picks.mine == Some(*row) {
                    continue;
                }
                sheet.picks.mine = Some(*row);
                out.changes.push(Change::Sheet { who: body, sheet });
                Ok(())
            }
            // A power cast from KOTOR's power list: queued on the seat's
            // acting body as `ActionCastSpellAtObject` queues it, the cast's
            // step refusing one it does not know or cannot pay for.
            Action::Cast { row, target } => {
                if force_cast_replaced {
                    continue;
                }
                let cast = script::actions::Action::Cast {
                    row: *row,
                    target: script::actions::Target::Object(ObjectId(*target)),
                    fake: false,
                    cheat: false,
                };
                state.queue(acting(view, seat.0, player), cast);
                Ok(())
            }
            // Live `Action::Mod` runs in `Stage::ModCombat` with full ABI v7
            // `SimV7Host` access (and paused `Action::Mod` runs in
            // `Stage::ModPausedActions`).
            Action::Mod { .. } => continue,
            // The upgrade bench a script showed, closed by the first seat:
            // what that script deferred after showing it runs on.
            Action::ScreenClosed => {
                if *seat == crate::world::LEADER_SEAT {
                    state.bench_closed(view.now_ms);
                }
                continue;
            }
            // KOTOR runs its screen script each time an in-game screen opens.
            // Shared across the session, so only the leader's seat passes.
            Action::ScreenOpened => {
                if *seat == crate::world::LEADER_SEAT {
                    let script = script::presentation::SCREEN_OPENED;
                    state
                        .pending
                        .push_back(Pending::new(script, script::MODULE));
                }
                continue;
            }
            // The page it shows, for `GetSubScreenID`; one shown or turned
            // to runs the games' screen-change script with no caller (both
            // executables' `CGuiInGame` run it whatever the module: only
            // K1's Endar Spire has one, its tutorial's). Shared across the
            // session, so only the leader's seat passes.
            Action::SubScreen(page) => {
                if *seat == crate::world::LEADER_SEAT {
                    state.subscreen = *page;
                    if *page != 0 {
                        let script = script::presentation::SCREEN_CHANGED;
                        state
                            .pending
                            .push_back(Pending::new(script, ObjectId::INVALID));
                    }
                }
                continue;
            }
            // The seat's own options and screens, for the conversations it
            // may join by standing near them (`script::dialogue`).
            Action::JoinTalks(on) => {
                match on {
                    true => state.talk.quiet.remove(&seat.0),
                    false => state.talk.quiet.insert(seat.0),
                };
                continue;
            }
            Action::Screen(open) => {
                match open {
                    true => state.talk.screens.insert(seat.0),
                    false => state.talk.screens.remove(&seat.0),
                };
                continue;
            }
            // The map page's return to the Ebon Hawk, its question answered
            // yes: the first seat's (the story is the host's), where the
            // scripts let the button show and the area lets the party
            // leave; the page checked the party together and no foe near
            // (`Snapshot::transit_refusal`).
            Action::ReturnToShip => {
                if *seat == crate::world::LEADER_SEAT
                    && state.return_button.0
                    && !state.transit_barred(Some(view.module))
                {
                    let script = script::presentation::RETURN_TO_SHIP;
                    state
                        .pending
                        .push_back(Pending::new(script, ObjectId::INVALID));
                }
                continue;
            }
            // An upgrade bench's visit, made whole; its wearer's as it was.
            // One change alone is a visit of one, so that it too changes one
            // of a stack and not every item in it.
            Action::Fit { .. } | Action::Unfit { .. } | Action::Assemble { .. } => {
                let alone;
                let (item, changes): (&u32, &[Fitting]) = match action {
                    Action::Fit {
                        item,
                        upgrade,
                        replace,
                    } => {
                        alone = [Fitting::In {
                            upgrade: *upgrade,
                            replace: *replace,
                        }];
                        (item, &alone)
                    }
                    Action::Unfit { item, row } => {
                        alone = [Fitting::Out(*row)];
                        (item, &alone)
                    }
                    Action::Assemble { item, changes } => (item, changes),
                    _ => unreachable!("matched above"),
                };
                script::items::may_upgrade(view, state, *seat, player, *item).and_then(|()| {
                    let wearer = state
                        .items
                        .get(item)
                        .filter(|held| held.slot.is_some())
                        .map(|held| {
                            script::items::wearer(library, view, state, out, ObjectId(held.holder))
                        });
                    state.assemble(catalog, out, (*item, changes), (wearer.as_ref(), book))
                })
            }
            // TSL's workbench: done, the bench told again as it stands, with
            // its sound. Only the seat that opened the bench may break down
            // or create items at it.
            Action::Breakdown { bench, item } => state
                .breakdown(library, view, acting(view, seat.0, player), bench, *item)
                .map(|()| notices.extend(told(state, bench, player, script::workbench::BROKEN))),
            Action::Create { bench, row } => state
                .create(library, view, acting(view, seat.0, player), bench, *row)
                .map(|()| notices.extend(told(state, bench, player, script::workbench::MADE))),
            Action::UseItem { who, item, target } => {
                // While `items.combat` is replaced, non-plot combat consumables
                // were routed to the active `items.combat` mode in `Stage::ModCombat`.
                if items_combat_replaced
                    && state
                        .items
                        .get(item)
                        .and_then(|held| state.item_facts(catalog, &held.template))
                        .is_some_and(crate::inventory::ItemFacts::used_by_combat_mode)
                {
                    continue;
                }
                let who = ObjectId(*who);
                script::items::may_dress(view, state, *seat, player, who)
                    .and_then(|()| {
                        state.use_item(library, view, out, who, *item, ObjectId(*target))
                    })
                    .map(|cast| casts.extend(cast))
            }
            // A guest's making, claiming and warping of its own character,
            // and the host's orders about who sits where, are
            // `world::co_pcs`'.
            Action::CreateCharacter { .. }
            | Action::ClaimPc { .. }
            | Action::WarpToLeader
            | Action::Host(_) => {
                continue;
            }
            Action::PickMulticlass { who, class } => {
                let who = ObjectId(who.0);
                let before = picked.iter().filter(|&&id| id == who).count();
                match view.co_pc(who) {
                    Some(pc) if pc.seat == Some(seat.0) => {
                        second_class(library, view, state, out, pc, *class, before)
                            .inspect(|()| picked.push(who))
                    }
                    Some(pc) => Err(crate::notice::Notice::NotYours {
                        by: pc.seat.map(crate::input::Seat),
                    }),
                    None => Err(crate::notice::Notice::PcRefused(
                        crate::notice::PcRefusal::NoSuchCharacter,
                    )),
                }
            }
            // A trade is the body's the seat acts through (`open_store`): the
            // companion leading, for the first seat while one leads.
            _ => state
                .trade(library, acting(view, seat.0, player).0, action.clone())
                .map(|got| notices.extend(got.told().map(|notice| (None, notice)))),
        };
        match done {
            Ok(()) => handled = true,
            Err(notice) => notices.push((Some(player), notice)),
        }
    }
    (handled, casts)
}

/// Whether the player restrict mode (`world::restrict_seats`) refuses
/// `action`: both executables let the player change no equipment nor
/// weapon set, cast no power from its list, and use only plot items on
/// the user itself (the Manaan sea floor's sonic emitter). Medpacs, stims,
/// other items and any item used on a foe are refused.
fn refused(state: &State, catalog: &crate::inventory::Catalog, action: &Action) -> bool {
    match action {
        Action::Equip { .. }
        | Action::Unequip(_)
        | Action::EquipOn { .. }
        | Action::UnequipFrom { .. }
        | Action::SwitchWeapons
        | Action::SwitchWeaponsOn { .. }
        | Action::Cast { .. } => true,
        Action::UseItem { who, item, target } => {
            let plot = state
                .items
                .get(item)
                .and_then(|held| state.item_facts(catalog, &held.template))
                .is_some_and(|facts| facts.plot);
            !plot || who != target
        }
        _ => false,
    }
}

/// Runs `change` on the sheet of `who` and keeps the sheet when `change`
/// says it changed it. Whether it did. A body that is not a character
/// changes nothing.
fn changed(
    view: &View,
    out: &mut Out,
    who: ObjectId,
    change: impl FnOnce(&mut Sheet) -> bool,
) -> bool {
    let Some(character) = view.thing(who).and_then(|thing| thing.character) else {
        return false;
    };
    let mut sheet = out.sheet(who, character.worn);
    let changed = change(&mut sheet);
    if changed {
        out.changes.push(Change::Sheet { who, sheet });
    }
    changed
}

/// Makes `edit` to the action bar of `who`; whether the bar changed. A
/// content is put on the bar only when `bar::assignable` lists it, and a
/// power is hidden or shown only when it lists that power. Mines count as
/// carried when the party has a trap kit (`world::traps`), and devices when
/// the party carries them (`item_uses::party_devices`).
fn edit_bar(
    library: &script::Library,
    view: &View,
    state: &State,
    out: &mut Out,
    who: ObjectId,
    edit: crate::action::BarEdit,
) -> bool {
    use crate::action::BarEdit;
    use crate::combat::bar::{Content, Rules, assignable};
    let mines = !crate::world::traps::kits(state, library.items()).is_empty();
    let game = crate::combat::passive::Game::named(&view.module.game);
    changed(view, out, who, |sheet| {
        let mut bar = sheet.bar;
        let devices = crate::world::item_uses::party_devices(state, library, sheet.race);
        Rules::with(game, Some(library), (mines, &devices), |rules| {
            let listed = |content| assignable(sheet, rules).contains(&content);
            match edit {
                BarEdit::Put { slot, content } if listed(content) => {
                    bar.put(usize::from(slot), content);
                }
                BarEdit::Clear { slot } => {
                    bar.clear(usize::from(slot));
                }
                BarEdit::Hide { row, hide } if listed(Content::Power(row)) => {
                    bar.hide(sheet, rules, row, hide);
                }
                BarEdit::Put { .. } | BarEdit::Hide { .. } => {}
            }
        });
        let edited = bar != sheet.bar;
        sheet.bar = bar;
        edited
    })
}

/// The single body seat `seat` controls now: for the leader's seat, the
/// companion leading the party (`lent`) if present in `avatars`, else the body
/// carrying `Avatar(seat)`; for any other seat, the body carrying
/// `Avatar(seat)`. Each seat maps to at most one body.
pub(crate) fn body_of(
    seat: crate::input::Seat,
    avatars: impl IntoIterator<Item = (crate::snapshot::SimId, Option<crate::input::Seat>)>,
    lent: Option<crate::snapshot::SimId>,
) -> Option<crate::snapshot::SimId> {
    let mut own = None;
    let mut lent_present = false;
    for (id, avatar) in avatars {
        if lent == Some(id) {
            lent_present = true;
        }
        if avatar == Some(seat) && own.is_none() {
            own = Some(id);
        }
    }
    if seat == crate::world::LEADER_SEAT && lent_present {
        lent
    } else {
        own
    }
}

/// The unique seat controlling `body`, if any (the inverse of [`body_of`]).
pub(crate) fn seat_of(
    body: crate::snapshot::SimId,
    avatars: impl IntoIterator<Item = (crate::snapshot::SimId, Option<crate::input::Seat>)> + Clone,
    lent: Option<crate::snapshot::SimId>,
) -> Option<crate::input::Seat> {
    let candidate = if lent == Some(body) {
        Some(crate::world::LEADER_SEAT)
    } else {
        avatars
            .clone()
            .into_iter()
            .find_map(|(id, avatar)| (id == body).then_some(avatar)?)
    }?;
    (body_of(candidate, avatars, lent) == Some(body)).then_some(candidate)
}

/// The body seat `seat` acts through: the companion it leads, else
/// `player`, its own character.
pub(super) fn acting(view: &View, seat: u8, player: ObjectId) -> ObjectId {
    view.seats
        .iter()
        .find(|(of, _)| *of == seat)
        .map_or(player, |(_, body)| *body)
}

/// A player's swap of `who`'s weapon sets (TSL's `AddSwitchWeaponsAction`):
/// none while it takes part in a conversation (nwscript.nss: "does not
/// work in dialogs"), quietly; else the sets exchanged now, and in a fight
/// the round's second it takes (`Change::Swapped`).
pub(super) fn swap(
    library: &script::Library,
    view: &View,
    state: &mut State,
    out: &mut Out,
    who: ObjectId,
    rules_kotor_replaced: bool,
) {
    if rules_kotor_replaced
        && crate::combat::passive::Game::named(&view.module.game)
            == crate::combat::passive::Game::K1
    {
        return;
    }
    if state.talk.with(who, view.host(&state.party)).is_some() {
        return;
    }
    script::switch_weapons(library, view, state, out, who);
    out.changes.push(Change::Swapped { who });
}

/// The workbench `bench` as it stands and the bench's sound `sound`, told
/// to its player after a breakdown or an item made (its screen keeps what
/// it opened with).
pub(super) fn told(
    state: &State,
    bench: &crate::action::Workbench,
    player: ObjectId,
    sound: &str,
) -> [(Option<ObjectId>, crate::notice::Notice); 2] {
    let shown = crate::notice::Notice::Show(state.bench(bench, None, false));
    [
        (Some(player), shown),
        (Some(player), script::workbench::sound(sound)),
    ]
}

/// Each seat's new answer byte: its command's when the count in it moved
/// since the last one heard from that seat (the first heard is where
/// counting starts), with the body the seat drives (`INVALID` for a
/// watching seat, I30 P3). `dialogue::advance` lets a conversation's
/// player answer it and any other seat mark. `universe` tells which seats
/// play in other cells.
pub(super) fn answers(
    state: &mut State,
    inputs: &crate::input::TickInput,
    bodies: &[(crate::input::Seat, ObjectId)],
    universe: Option<&sim_world::UniversePartyView>,
) -> BTreeMap<u8, Answer> {
    // A seat with no command has dropped, or it plays in another cell. Its
    // marks go. The next byte of a seat that dropped starts the count again,
    // and the other cell goes on counting for a seat that plays there.
    let gone: Vec<crate::input::Seat> = (state.talk.heard.keys())
        .filter_map(|seat| u8::try_from(*seat).ok().map(crate::input::Seat))
        .filter(|seat| inputs.get(*seat).is_none())
        .collect();
    for seat in gone {
        if !universe.is_some_and(|universe| universe.commands.contains(&seat)) {
            state.talk.heard.remove(&u32::from(seat.0));
        }
        for c in &mut state.talk.conversations {
            c.marks.retain(|marker, _| *marker != seat.0);
        }
    }
    let mut answers = BTreeMap::new();
    for (seat, command) in inputs.iter() {
        let last = state.talk.heard.insert(u32::from(seat.0), command.reply);
        if last.is_some_and(|last| last != command.reply)
            && let Some(pick) = script::dialogue::pick_of(command.reply)
        {
            let by = bodies
                .iter()
                .find(|(of, _)| *of == seat)
                .map_or(ObjectId::INVALID, |(_, body)| *body);
            answers.insert(seat.0, Answer { by, pick });
        }
    }
    for (seat, action) in inputs.actions() {
        if let crate::action::Action::DialogPick(pick) = *action {
            let by = bodies
                .iter()
                .find(|(of, _)| *of == *seat)
                .map_or(ObjectId::INVALID, |(_, body)| *body);
            answers.insert(seat.0, Answer { by, pick });
        }
    }
    answers
}

/// A player used `object`.
/// - A creature with a dialogue hook runs it as the Aurora engine's
///   click: pattern −1 ("no string matched", nwscript.nss's
///   `GetListenPatternNumber`, kept on it for its other scripts), the PC
///   its last speaker. The games'
///   handlers answer with `BeginConversation` (`k_def_dialogue01` →
///   `k_ai_master`). reone starts the creature's conversation itself.
/// - A placeable with an `OnUsed` runs it, which starts what conversation
///   it will (Taris's sewer console: Mission's when she is with you, else
///   its own), the user its last user. reone starts a placeable's
///   conversation before its `OnUsed` [verify in the game].
/// - One with neither starts its conversation.
///
/// One that takes part in a conversation under way (`Talk::with`) runs
/// neither: as in KOTOR, a creature talking answers no click. The use asks
/// for that conversation's DLG, which joins the user to it where joining
/// may (R3, `Step::join`) and is refused ("already talking") where not. K1's
/// `k_ai_master` clears the clicked creature's queue before it begins a
/// conversation, which would drop a resume its line queued and hold it for
/// good (Lyn's dance, `k_ptar_dancedemo`; Kandon Ark's, `k_ptar_partyent`).
///
/// A door is talked to only when it stays locked (`world::interact`). The
/// conversation's PC is the user's own character, or the host's when a
/// guest's companion used it (I30 P8, `View::pc_for`). The user is
/// remembered as who asked.
pub(super) fn talk_to(view: &View, state: &mut State, object: ObjectId, user: ObjectId) {
    // A use of a body at a pazaak table asks to watch its match
    // (`View::watches`, R9a), as a use of a listener joins its conversation.
    if state.plays_pazaak(object) {
        return;
    }
    let player = view.pc_for(&state.party, user);
    let host = view.host(&state.party);
    if let Some(dialog) = state.talk.with(object, host).map(|c| c.dialog.clone()) {
        state.talk.asked.push(script::dialogue::Start {
            owner: object,
            pc: player,
            asker: user,
            partner: ObjectId::INVALID,
            dialog,
            bark: false,
            cue: None,
            after_talk: None,
        });
        return;
    }
    let kind = view.thing(object).and_then(|thing| thing.kind);
    let hook = view.hook(object, Hook::Dialogue);
    let on_used = view.hook(object, Hook::Used);
    if let Some(script) = hook {
        // The run carries who asked, each use its own: the conversation
        // the hook begins takes it (`BeginConversation`, `Event::asker`).
        let mut pending = Pending::new(&script, object);
        pending.entering = Some(player);
        pending.number = -1;
        pending.leads = guest_body(view, user);
        pending.asker = Some(user);
        state
            .last
            .insert((object.0, script::last::SPEAKER), player.0);
        state.pending.push_back(pending);
    } else if let Some(script) = on_used {
        state.last.insert((object.0, script::last::USED), user.0);
        // Its run carries who asked too: a conversation it begins or
        // queues is the user's own (R1; Taris's sewer console queues one).
        // A guest's companion that used it leads the party in it, as in
        // `raise_by`.
        let mut pending = Pending::new(&script, object);
        pending.entering = Some(user);
        pending.leads = guest_body(view, user);
        pending.asker = Some(user);
        state.pending.push_back(pending);
    } else if let Some(dialog) = view.conversation(object) {
        if kind == Some(ObjectKind::Creature) {
            state.clear_queue(object, host);
        }
        state.talk.asked.push(script::dialogue::Start {
            owner: object,
            pc: player,
            asker: user,
            partner: ObjectId::INVALID,
            dialog: dialog.to_string(),
            bark: false,
            cue: None,
            after_talk: None,
        });
    } else if kind == Some(ObjectKind::Placeable) {
        state.last.insert((object.0, script::last::USED), user.0);
        raise_by(view, state, object, Hook::Used, Some(user), user);
    }
}

/// A guest's character `pc` takes up `class` as a second class
/// (`Action::PickMulticlass`), with no levels in it yet, as the
/// protagonist's `AddMultiClass` took one up. Refused unless it has a pick
/// left (`CoPc::pending_tier`, less the `picked` it made this step), the
/// class is a second class its own classes lead to
/// (`Classes::second_classes`), and it has not taken that class already.
/// The pick spends one (`Change::ConsumePcTier`). It gives no XP: the
/// protagonist's unlock gave the party the XP of the protagonist's next
/// level, and a guest's character levels on the party's XP as every member
/// does, so a pick can never add XP to the party.
fn second_class(
    library: &script::Library,
    view: &View,
    state: &mut State,
    out: &mut Out,
    pc: &script::CoPc,
    class: u8,
    picked: usize,
) -> Result<(), crate::notice::Notice> {
    let refused = crate::notice::Notice::PcRefused(crate::notice::PcRefusal::NoClassToPick);
    if usize::from(pc.pending_tier) <= picked {
        return Err(refused);
    }
    let character = (view.thing(pc.id))
        .and_then(|thing| thing.character)
        .ok_or_else(|| refused.clone())?;
    let sheet = out.sheet(pc.id, character.worn);
    let mut career = script::levelling::career(view, state, pc.id, &sheet, 0);
    let classes = library.classes();
    let leads_to = career
        .iter()
        .any(|&(base, _)| classes.second_classes(base).contains(&class));
    if !leads_to || career.iter().any(|&(had, _)| had == class) {
        return Err(refused);
    }
    career.push((class, 0));
    state.careers.insert(pc.id.0, career);
    out.changes
        .push(script::Change::ConsumePcTier { slot: pc.slot });
    Ok(())
}
