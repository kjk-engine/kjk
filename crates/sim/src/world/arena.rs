//! The combat arena (`kjk play --stage arena`): a test floor where the
//! party fights whatever its players call in. A level is an arena when it
//! has `Rules` (`Level::with_arena`); there:
//!
//! - a player's `Action::Arena` orders are carried out on the authority, in
//!   the scripts' step (`orders`): a creature of a template made ahead of
//!   the seat's body, where its whole body fits the level, and turned
//!   hostile, every creature not of the party
//!   taken away, or the body's god mode (`sheet::flags::IMMORTAL`) turned
//!   on or off;
//! - one whose body falls below the pit's floor dies there (a party member
//!   goes down), and a party member down is back on its feet at the
//!   respawn point, whole, after `Rules::respawn_ms`: nobody revives and
//!   the arena is never lost (`falls`);
//! - the Debug Mode terminal (the placeable tagged `TERMINAL_TAG`) used by
//!   a seat's body opens the character page for that seat alone
//!   (`Screen::DebugTerminal`), and the page's orders change a party
//!   member (`edits`). A seat changes its own character or a
//!   companion no other seat plays, never another seat's character.
//! - on a level without arena rules, the console's `spawn`, `god` and the
//!   character page's orders are carried out for a seat that the cheat
//!   rule lets cheat (`world::cheats`), and they mark the game as cheated.

pub mod edits;

use script_ncs::vm::ObjectId;

use super::cheats::Outcome;
use crate::action::{Action, ArenaOrder};
use crate::combat::Sheet;
use crate::combat::sheet::{factions, flags};
use crate::input::{Seat, TickInput};
use crate::module::ObjectDataSimExt as _;
use crate::module::ObjectKind;
use crate::script::{self, Change, Library, Out, State, View};
use crate::snapshot::SimId;

/// The tag of the Debug Mode map's terminal.
pub const TERMINAL_TAG: &str = "kjk_debug_terminal";
pub const WORKBENCH_TAG: &str = "kjk_sandbox_workbench";

/// An arena's rules (metres, degrees and sim ms).
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    /// Where the party comes back, and the way it then faces.
    pub respawn: [f32; 3],
    pub yaw: f32,
    /// The height under which a body has fallen into the pit.
    pub pit: f32,
    /// How long a party member lies down before it comes back.
    pub respawn_ms: u64,
    /// The Debug Mode terminal, on a level that has one.
    pub terminal: Option<Terminal>,
    pub workbench: Option<Terminal>,
}

/// The Debug Mode terminal of an arena: where it stands, the way it faces,
/// and its facts (made from `TERMINAL_TEMPLATE`, tagged `TERMINAL_TAG`).
/// The arena's step makes it there when the level has none
/// (`place_terminal`), and the level's templates answer for it
/// (`Level::template`).
#[derive(Debug, Clone, PartialEq)]
pub struct Terminal {
    pub at: [f32; 3],
    pub yaw: f32,
    pub facts: std::sync::Arc<crate::module::ObjectData>,
}

impl Rules {
    pub(super) fn digest(&self, hasher: &mut blake3::Hasher) {
        for value in self.respawn.iter().chain([&self.yaw, &self.pit]) {
            hasher.update(&value.to_le_bytes());
        }
        hasher.update(&self.respawn_ms.to_le_bytes());
        for terminal in self.terminal.iter().chain(&self.workbench) {
            for value in terminal.at.iter().chain([&terminal.yaw]) {
                hasher.update(&value.to_le_bytes());
            }
            let mut facts = crate::wire::Writer::default();
            terminal.facts.digest_into(&mut facts);
            hasher.update(&facts.0);
        }
    }
}

/// The template the Debug Mode terminal is made from: KOTOR 1's Rakatan
/// computer, the Star Forge's own.
pub const TERMINAL_TEMPLATE: &str = "plc_rakatcom";

/// How far ahead of the seat's body a creature called in is made (metres).
pub const SPAWN_AHEAD: f32 = rules::world::arena::SPAWN_AHEAD_M;

/// A seat of the step: the seat, its own character, and the body it acts
/// through (a companion it leads, else its own character).
pub(super) type SeatBody = (Seat, ObjectId, ObjectId);

/// The arena's orders this step (see the module documentation), in the
/// order they came, and the terminal's uses (`used`: object, user).
/// `rules` are the level's arena rules. A level without them takes the
/// orders that make sense in a story module (`off_arena_refusal`)
/// from a seat the cheat rule lets cheat (`world::cheats`), and each such
/// order marks the game as cheated. Whether a character page's order
/// changed a character, so that what the players see of the party is
/// gathered again.
#[allow(clippy::too_many_arguments)]
pub(super) fn orders(
    library: &Library,
    view: &View,
    state: &mut State,
    (inputs, used): (&TickInput, &[(SimId, SimId)]),
    seats: &[SeatBody],
    (rules, cheats, out): (Option<&Rules>, &mut super::cheats::Cheats, &mut Out),
    book: &rules::RuleBook,
    aim_at: impl Fn(ObjectId) -> Option<[f32; 3]>,
    aimed_actor: impl Fn(ObjectId) -> Option<ObjectId>,
) -> bool {
    if let Some(rules) = rules {
        for terminal in rules.terminal.iter().chain(&rules.workbench) {
            place_terminal(library, view, state, terminal, out);
        }
        terminal_uses(view, used, seats, out);
    }
    let mut edited = false;
    for (seat, action) in inputs.actions() {
        let Action::Arena(order) = action else {
            continue;
        };
        let Some(&(_, own, acting)) = seats.iter().find(|(of, ..)| of == seat) else {
            continue;
        };
        let Some(body) = view.thing(acting) else {
            continue;
        };
        if rules.is_none()
            && let Some(refused) = off_arena_refusal(library, view, cheats, *seat, order)
        {
            super::cheats::tell(out, own, refused);
            continue;
        }
        match edit(library, view, state, *seat, order, out, book) {
            Some(true) => {
                cheats.used |= rules.is_none();
                edited = true;
                continue;
            }
            Some(false) => {
                if rules.is_none() {
                    super::cheats::tell(out, own, Outcome::Unknown);
                }
                continue;
            }
            None => {}
        }
        match order {
            ArenaOrder::SandboxTool { template, options }
                if state.sandbox_levels.is_some() && rules.is_some() =>
            {
                let tool = crate::inventory::TOOL_BLASTER;
                let holder = crate::inventory::PARTY;
                let existing = state
                    .items
                    .held_by(acting.0)
                    .chain(state.items.held_by(holder))
                    .find(|(_, item)| item.template == tool)
                    .map(|(id, _)| ObjectId(id));
                let Some(item) =
                    existing.or_else(|| state.make_item(library.items(), tool, holder, 1, None))
                else {
                    continue;
                };
                use crate::inventory::slots::{LEFT_WEAPON, RIGHT_WEAPON};
                if state.in_slot(acting.0, RIGHT_WEAPON) != Some(item) {
                    if let Some(offhand) = state.in_slot(acting.0, LEFT_WEAPON) {
                        state.carry(out, offhand, holder);
                    }
                    state.equip(out, item, acting.0, RIGHT_WEAPON, holder);
                }
                state
                    .strings
                    .insert(tool_key(*seat), format!("{options} {template}"));
            }
            ArenaOrder::SandboxClearNpcs if state.sandbox_levels.is_some() && rules.is_some() => {
                for actor in view.things {
                    if state.locals.contains_key(&sandbox_options(actor.id.0))
                        && actor.character.is_some_and(|character| !character.party)
                    {
                        out.changes.push(Change::Destroy {
                            who: actor.id,
                            ms: 0,
                            going: None,
                        });
                    }
                }
            }
            ArenaOrder::SandboxNpcSettings { ai, target_player } => {
                if state.sandbox_levels.is_some() && rules.is_some() {
                    let value = sandbox_option_bits(*ai, *target_player);
                    if let Some(copy) = state.strings.get_mut(&tool_key(*seat))
                        && let Some((bits, template)) = copy.split_once(' ')
                        && let Ok(bits) = bits.parse::<u8>()
                    {
                        let updated = (bits & 1) | ((value as u8) << 1);
                        *copy = format!("{updated} {template}");
                    }
                    for (key, options) in &mut state.locals {
                        if *key == sandbox_options(key.0) {
                            *options = value;
                        }
                    }
                }
            }
            ArenaOrder::Spawn(template) | ArenaOrder::SandboxSpawn { template, .. } => {
                let sandbox = match order {
                    ArenaOrder::SandboxSpawn {
                        hostile,
                        ai,
                        target_player,
                        ..
                    } => {
                        if !state.sandbox_levels.is_some() || rules.is_none() {
                            continue;
                        }
                        Some((*hostile, *ai, *target_player))
                    }
                    _ => None,
                };
                let (template, customization) = template
                    .split_once('\t')
                    .map_or((template.as_str(), None), |(template, data)| {
                        (template, Some(data))
                    });
                if sandbox.is_some()
                    && let Some(data) = customization
                    && let Some(target) = aimed_actor(acting)
                {
                    if state.locals.contains_key(&sandbox_options(target.0))
                        && let Some(actor) = view.thing(target)
                        && !actor.dead()
                        && let Some(character) = actor.character
                        && !character.party
                    {
                        if data == "delete" {
                            out.changes.push(Change::Destroy {
                                who: target,
                                ms: 0,
                                going: None,
                            });
                        } else {
                            customize(library, state, out, actor, character.worn, data, book);
                        }
                    }
                    continue;
                }
                let template = script::key(template);
                let composed = sandbox.and_then(|_| sandbox_creature(library, &template));
                let facts = composed.as_ref().or_else(|| library.creature(&template));
                let Some(mut sheet) = facts.and_then(|facts| facts.sheet) else {
                    continue;
                };
                let (sin, cos) = crate::math::sin_cos_deg(body.yaw);
                let [x, y, z] = body.position;
                let ahead = book.world.arena.spawn_ahead_m;
                let at = if sandbox.is_some() {
                    let Some(at) = aim_at(acting) else {
                        continue;
                    };
                    at
                } else {
                    [x + cos * ahead, y + sin * ahead, z]
                };
                let yaw = body.yaw + 180.0;
                let made = if let Some(facts) = composed {
                    script::make_placed(library, view, state, out, &facts, at, yaw)
                } else if let Some(made) =
                    script::make(library, view, state, out, &template, at, yaw)
                {
                    made
                } else {
                    continue;
                };
                cheats.used |= rules.is_none();
                if let Some(put) = out.made.iter_mut().find(|put| put.id == made) {
                    put.reach = if sandbox.is_some() {
                        crate::install::SANDBOX_AIM
                    } else {
                        crate::install::ARENA
                    };
                }
                // A foe of the party whatever its template's side, killable:
                // its sheet as made (which the snapshot keeps).
                if let Some((hostile, ai, target_player)) = sandbox {
                    sheet.faction = if hostile {
                        factions::HOSTILE_1
                    } else {
                        factions::FRIENDLY_1
                    };
                    state.locals.insert(
                        sandbox_options(made.0),
                        sandbox_option_bits(ai, target_player),
                    );
                } else {
                    sheet.faction = factions::HOSTILE_1;
                }
                sheet.flags &= !(flags::PLOT | flags::MIN_ONE_HP | flags::IMMORTAL);
                out.changes.push(Change::Sheet { who: made, sheet });
            }
            ArenaOrder::Clear => {
                let foes = view.things.iter().filter(|thing| {
                    thing.kind == Some(ObjectKind::Creature)
                        && thing.character.is_some_and(|character| !character.party)
                });
                for thing in foes {
                    out.changes.push(Change::Destroy {
                        who: thing.id,
                        ms: 0,
                        going: None,
                    });
                }
            }
            ArenaOrder::God => {
                let Some(character) = body.character else {
                    continue;
                };
                cheats.used |= rules.is_none();
                let mut sheet = out.sheet(body.id, character.worn);
                sheet.flags ^= flags::IMMORTAL;
                out.changes.push(Change::Sheet {
                    who: body.id,
                    sheet,
                });
            }
            // A fall of the body's own (`falls::arena_falls`). The
            // terminal's orders are `edit`'s.
            _ => {}
        }
    }
    edited
}

/// Why an arena order from `seat` is refused on a level without arena
/// rules, or `None` when it is carried out. `Clear` removes every creature
/// outside the party, quest characters too, and `Restore` and `Down` belong
/// to the Debug Mode map, so those three stay on arena levels.
fn off_arena_refusal(
    library: &Library,
    view: &View,
    cheats: &super::cheats::Cheats,
    seat: Seat,
    order: &ArenaOrder,
) -> Option<Outcome> {
    let who = match order {
        ArenaOrder::Clear
        | ArenaOrder::Restore { .. }
        | ArenaOrder::Down(_)
        | ArenaOrder::SandboxJedi { .. }
        | ArenaOrder::SandboxReset { .. } => {
            return Some(Outcome::ArenaOnly);
        }
        ArenaOrder::SandboxSpawn { .. }
        | ArenaOrder::SandboxNpcSettings { .. }
        | ArenaOrder::SandboxClearNpcs
        | ArenaOrder::SandboxTool { .. } => {
            return Some(Outcome::ArenaOnly);
        }
        ArenaOrder::Spawn(template)
            if library
                .creature(&script::key(template))
                .and_then(|facts| facts.sheet)
                .is_none() =>
        {
            return cheats.refusal(seat).or(Some(Outcome::Unknown));
        }
        ArenaOrder::Spawn(_) | ArenaOrder::God => None,
        ArenaOrder::Rebuild { who, .. }
        | ArenaOrder::Ability { who, .. }
        | ArenaOrder::Skill { who, .. }
        | ArenaOrder::Alignment { who, .. } => Some(ObjectId(who.0)),
    };
    cheats.refusal(seat).or_else(|| {
        who.filter(|who| !super::cheats::may_change(view, seat, *who))
            .map(|_| Outcome::NotYours)
    })
}

/// The Debug Mode terminal made where the rules place it, on a level that
/// has one and has not made it yet. It is made once: a save keeps it, as
/// it keeps every object play made.
fn place_terminal(
    library: &Library,
    view: &View,
    state: &mut State,
    terminal: &Terminal,
    out: &mut Out,
) {
    let tag = &terminal.facts.tag;
    let made = view.things.iter().any(|thing| thing.tag() == tag)
        || out.made.iter().any(|made| made.facts.tag == *tag);
    if !made {
        let facts = &terminal.facts;
        let yaw = facts.kind.yaw_facing(terminal.yaw);
        script::make_placed(library, view, state, out, facts, terminal.at, yaw);
    }
}

/// The terminal used by a seat's body this step: its screen opens for that
/// seat's player alone.
fn terminal_uses(view: &View, used: &[(SimId, SimId)], seats: &[SeatBody], out: &mut Out) {
    let mut told = Vec::new();
    for &(object, user) in used {
        let Some(thing) = view.thing(ObjectId(object.0)) else {
            continue;
        };
        let screen = match thing.tag() {
            TERMINAL_TAG => crate::notice::Screen::DebugTerminal,
            WORKBENCH_TAG => crate::notice::Screen::Upgrade { item: None },
            _ => continue,
        };
        let user = ObjectId(user.0);
        let player = seats
            .iter()
            .find(|(_, own, acting)| *own == user || *acting == user)
            .map(|(_, own, _)| *own);
        if let Some(player) = player.filter(|player| !told.contains(player)) {
            told.push(player);
            out.notices
                .push((Some(player), crate::notice::Notice::Show(screen)));
        }
    }
}

/// The terminal's order `order` from `seat` carried out (`edits`): `None`
/// if it is not a character edit, `Some(true)` if it changed a character,
/// `Some(false)` if it was ignored/invalid.
fn edit(
    library: &Library,
    view: &View,
    state: &mut State,
    seat: Seat,
    order: &ArenaOrder,
    out: &mut Out,
    book: &rules::RuleBook,
) -> Option<bool> {
    let who = match order {
        ArenaOrder::Rebuild { who, .. }
        | ArenaOrder::Ability { who, .. }
        | ArenaOrder::Skill { who, .. }
        | ArenaOrder::Alignment { who, .. }
        | ArenaOrder::SandboxJedi { who, .. }
        | ArenaOrder::SandboxReset { who, .. }
        | ArenaOrder::Restore { who, .. } => ObjectId(who.0),
        ArenaOrder::Spawn(_)
        | ArenaOrder::SandboxNpcSettings { .. }
        | ArenaOrder::SandboxClearNpcs
        | ArenaOrder::SandboxTool { .. }
        | ArenaOrder::SandboxSpawn { .. }
        | ArenaOrder::Clear
        | ArenaOrder::God
        | ArenaOrder::Down(_) => {
            return None;
        }
    };
    let Some(character) = view.thing(who).and_then(|thing| thing.character) else {
        return Some(false);
    };
    if !super::cheats::may_change(view, seat, who) {
        return Some(false);
    }
    let sheet = out.sheet(who, character.worn);
    let persistent = state.sandbox_levels.is_some();
    if persistent
        && matches!(
            order,
            ArenaOrder::Rebuild { .. } | ArenaOrder::Restore { .. }
        )
    {
        return Some(false);
    }
    let changed = match order {
        ArenaOrder::SandboxJedi { class, .. } if persistent => {
            let Some(career) = state.careers.get_mut(&who.0) else {
                return Some(false);
            };
            let Some(&(base, _)) = career.first() else {
                return Some(false);
            };
            if *class == NO_JEDI_CLASS {
                if career.get(1).is_some_and(|(_, levels)| *levels > 0) {
                    return Some(false);
                }
                career.truncate(1);
                return Some(true);
            }
            if !library.classes().second_classes(base).contains(class) {
                return Some(false);
            }
            match career.get_mut(1) {
                Some((row, levels)) if *levels == 0 => *row = *class,
                Some(_) => return Some(false),
                None => career.push((*class, 0)),
            }
            return Some(true);
        }
        ArenaOrder::SandboxReset { all, .. } if persistent => {
            let history = state.sandbox_levels.as_mut().expect("persistent Sandbox");
            let checkpoint = if *all {
                let first = history.first().cloned();
                history.clear();
                first
            } else {
                history.pop()
            };
            let Some((before, career, banked)) = checkpoint else {
                return Some(false);
            };
            let before = edits::alignment_with_rules(&before, sheet.good_evil, book);
            state.careers.insert(who.0, career);
            if banked == 0 {
                state.unspent.remove(&who.0);
            } else {
                state.unspent.insert(who.0, banked);
            }
            whole(library, state, out, who, before);
            return Some(true);
        }
        ArenaOrder::Ability { ability, score, .. } => {
            edits::ability_with_rules(&sheet, *ability, *score, book)
        }
        ArenaOrder::Skill { skill, ranks, .. } => {
            edits::skill_with_rules(&sheet, *skill, *ranks, book)
        }
        ArenaOrder::Alignment { good_evil, .. } => {
            Some(edits::alignment_with_rules(&sheet, *good_evil, book))
        }
        ArenaOrder::Rebuild {
            class,
            level,
            second,
            ..
        } => {
            let classes = library.classes();
            let Some((made, career, banked)) =
                edits::rebuild(classes, &sheet, *class, *level, *second)
            else {
                return Some(false);
            };
            state.careers.insert(who.0, career);
            if banked > 0 {
                state.unspent.insert(who.0, banked);
            } else {
                state.unspent.remove(&who.0);
            }
            let needed = classes.next(made.level.saturating_sub(1)).unwrap_or(0);
            let party = crate::inventory::PARTY;
            if state.xp(party) < needed {
                state.set_xp(party, needed);
            }
            whole(library, state, out, who, made);
            return Some(true);
        }
        // The starting character is a player's: a companion has none the
        // terminal keeps, so it is left as it is.
        ArenaOrder::Restore { .. } if view.thing(who).is_some_and(|thing| thing.kind.is_some()) => {
            return Some(false);
        }
        ArenaOrder::Restore { sheet: start, .. } => {
            // The starting character has no career of its own.
            state.careers.remove(&who.0);
            state.unspent.remove(&who.0);
            whole(library, state, out, who, edits::kept(**start, &sheet));
            return Some(true);
        }
        _ => None,
    };
    if let Some(sheet) = changed {
        out.changes.push(Change::Sheet { who, sheet });
        Some(true)
    } else {
        Some(false)
    }
}

/// `who` as `made`, dressed again by what it wears, with full hit points
/// and Force points.
fn whole(library: &Library, state: &State, out: &mut Out, who: ObjectId, made: Sheet) {
    let sheet = state.dressed(library.items(), who.0, made);
    out.changes.push(Change::Sheet { who, sheet });
    out.changes.push(Change::Whole { who, sheet });
}

/// The Sandbox order that clears an untrained Jedi class.
pub const NO_JEDI_CLASS: u8 = u8::MAX;

/// Place an NPC only where the crosshair ray actually meets a floor.
pub(super) fn crosshair_floor(
    world: &dyn collision::CollisionWorld,
    body: &crate::motion::MotionState,
) -> Option<[f32; 3]> {
    use crate::math::{angle_vectors, mad, scale};
    use collision::{Contents, Extents, UNIT};

    let start = scale(crate::combat::mind::crosshair(body), UNIT);
    let (forward, ..) = angle_vectors(body.view);
    let hit = world.trace(
        start,
        mad(start, 256.0, forward),
        &Extents::POINT,
        Contents::SOLID,
    );
    (hit.hit() && !hit.start_solid && hit.plane.normal[2] >= 0.65).then_some(hit.end)
}

fn customize(
    library: &Library,
    state: &mut State,
    out: &mut Out,
    actor: &script::Thing,
    mut sheet: Sheet,
    data: &str,
    book: &rules::RuleBook,
) {
    let mut fields = data.splitn(6, ':');
    let (Some(hp), Some(fp), Some(feats), Some(weapon)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return;
    };
    let (Ok(hp), Ok(fp)) = (hp.parse::<u16>(), fp.parse::<u16>()) else {
        return;
    };
    let mut chosen = crate::combat::sheet::Feats::default();
    for feat in feats.split(',').filter(|feat| !feat.is_empty()) {
        let Ok(row) = feat.parse::<u16>() else {
            return;
        };
        if row >= crate::combat::sheet::Feats::ROWS {
            return;
        }
        chosen.insert(row);
    }
    let defaults = actor.facts.as_ref().and_then(|facts| facts.sheet);
    if feats.is_empty() {
        chosen = defaults.map_or(sheet.feats, |sheet| sheet.feats);
    }
    let mut powers = sheet.powers;
    if let Some(rows) = fields.next() {
        if rows.is_empty() {
            powers = defaults.map_or(sheet.powers, |sheet| sheet.powers);
        } else {
            powers = crate::combat::sheet::Powers::default();
            for power in rows.split(',') {
                let Ok(row) = power.parse::<u16>() else {
                    return;
                };
                if row >= crate::combat::sheet::Powers::ROWS {
                    return;
                }
                powers.insert(row);
            }
        }
    }
    let faction = match fields.next() {
        Some("1") => factions::FRIENDLY_1,
        Some("2") => factions::HOSTILE_1,
        _ => sheet.faction,
    };
    use crate::inventory::slots::{LEFT_WEAPON, RIGHT_WEAPON};
    let catalog = library.items();
    let who = actor.id;
    let pair = weapon.split_once(',');
    let (main, off) = pair.unwrap_or((weapon, ""));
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
        return;
    }
    if pair.is_some() {
        let right = right.and_then(|item| item.weapon);
        let left = left.and_then(|item| item.weapon);
        if right.is_some_and(|weapon| !crate::inventory::pairs(&weapon, &weapon))
            || left.is_some_and(|weapon| !crate::inventory::pairs(&weapon, &weapon))
            || right
                .zip(left)
                .is_some_and(|(right, left)| !crate::inventory::pairs(&right, &left))
        {
            return;
        }
    }
    let defaults = actor.facts.as_ref().map(|facts| &facts.inventory);
    for (slot, item) in [(RIGHT_WEAPON, right), (LEFT_WEAPON, left)] {
        let desired = if weapon.is_empty() {
            defaults
                .and_then(|items| items.iter().find(|item| item.slot == Some(slot)))
                .map(|item| item.template.as_str())
        } else {
            item.map(|item| item.template.as_str())
        };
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
            state.equip(out, item, who.0, slot, who.0);
        }
    }
    sheet.max_hp = hp.max(1);
    // The picker specifies the visible maximum, which normally includes
    // ability and mastery bonuses in addition to the sheet's base FP.
    use crate::combat::sheet::Ability;
    let mut per_level = sheet.modifier(Ability::Wisdom);
    if sheet.flags & flags::TSL == 0 {
        per_level += sheet.modifier(Ability::Charisma);
    }
    let bonus = per_level * i32::from(sheet.level) + sheet.mastery_fp_with_rules(book);
    let base = (i32::from(fp) - bonus).clamp(1, i32::from(u16::MAX));
    sheet.max_fp = if fp == 0 { 0 } else { base as u16 };
    sheet.bonus_fp = if fp == 0 {
        0
    } else {
        (i32::from(fp) - base - bonus).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    };
    sheet.feats = chosen;
    sheet.powers = powers;
    if sheet.faction != faction {
        sheet.faction = faction;
        out.changes.push(Change::CancelCombat { who });
    }
    out.changes.push(Change::Sheet { who, sheet });
    out.changes.push(Change::Whole { who, sheet });
    out.changes.push(Change::SandboxFlinch { who });
}

fn tool_key(seat: Seat) -> String {
    format!("kjk_tool_blaster_{}", seat.0)
}

pub(super) fn tool_shot(state: &State, seat: Seat) -> Option<Action> {
    let (options, template) = state.strings.get(&tool_key(seat))?.split_once(' ')?;
    let options: u8 = options.parse().ok()?;
    Some(Action::Arena(ArenaOrder::SandboxSpawn {
        template: template.into(),
        hostile: options & 1 != 0,
        ai: options & 2 != 0,
        target_player: options & 4 != 0,
    }))
}

fn sandbox_option_bits(ai: bool, target_player: bool) -> i32 {
    i32::from(ai) | (i32::from(target_player) << 1)
}

/// Sandbox actor settings use a reserved kind outside the script VM's locals.
pub(super) fn sandbox_options(id: u32) -> (u32, u8, i32) {
    (id, u8::MAX, 0)
}

/// Resolve the combat template and the selected look from the native roster.
pub fn sandbox_creature(
    library: &Library,
    template: &str,
) -> Option<std::sync::Arc<crate::module::ObjectData>> {
    let (combat, appearance) = template.split_once('|')?;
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
