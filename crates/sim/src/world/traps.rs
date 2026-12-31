//! Traps in play (`docs/COMBAT.md`), on the
//! authority within the scripts' step (`world::scripts`).
//!
//! Springing (S6): a creature coming into a trap's area (`scripts::triggers`
//! tells who came in), or opening or using a trapped door or placeable,
//! springs it unless it is of the trap's faction, not hostile to it (its
//! creator's then, for a laid mine; else its own), is immune to it
//! (`immune`: an immunity effect, TSL's Mine Immunity, or a leader with TSL's
//! Point Guard), or carries its key (which disarms it instead). Springing runs the trap's `OnTrapTriggered`, else its
//! `traps.2da` row's `trapscript`, as the trap with the creature entering,
//! tells every player that it went off (`explode`), and takes a one-shot
//! trap away. Whether the
//! party detected it is not asked: a detected trap still springs.
//!
//! Detecting (S5): every creature, each `traps::DETECT_EVERY_MS`, looks for
//! the armed, detectable traps within `traps::DETECT_RANGE_M` of their
//! `traps::RADIUS_M` circle that are not its faction's nor friendly to it,
//! and finds each by `traps::detects` (Awareness, a die and a base, less
//! while running: `rules::traps::detect`; a flagged trap is found anyway). A party member's find is the
//! party's: every member has it, the players see it and are told.
//! After the detections, each step sets which traps the party sees
//! (`party_sight`). A trap is seen while it is flagged, the party has
//! detected it, or its faction is the party's or friendly to the party.
//!
//! Disarming and recovering (S7, S8): a seat's `Action::Disarm` or
//! `Recover` on a trap the party sees, within reach, with Demolitions,
//! takes `traps::DISARM_MS`. A trap that is not hostile to the party may
//! only be recovered, and a disarm of it is refused (`disarmable`).
//! Moving off, attacking or falling ends the attempt with no check. Then `traps::disarm` or `recover` (out of combat taking
//! `rules::interaction::checks::TAKEN`) decides: done, the trap gone (a disarm runs its `OnDisarm`, a recover
//! gives the party its kit); failed; or sprung on whoever tried.
//!
//! Laying (S9): a seat's `buttons::LAY_MINE` press sets the best kit the
//! party carries (`traps::best_kit`) at its feet over `traps::LAY_MS`, up
//! to `traps::LAID_MOST` of the party's in the area; then `traps::lay`
//! decides: a mine made (a trigger of its row's template,
//! `traps::laid_template`), the layer's and its faction's, its DCs from the
//! check, seen by the party, the kit used up; a failure keeps the kit.
//! TSL's mines on locks: a seat's `Action::Mine` on a locked door or
//! placeable that takes one (`traps::blastable`) sets a kit there
//! (`traps::lock_kit`) over `traps::LAY_MS`, never rolling; set, the mine
//! stands at the object and `traps::BLAST_MS` later blasts its lock
//! (`traps::blasts`; a door's told as TSL's line 128535, a placeable's
//! setter told "You triggered a Mine!" as the exe does). The mine explodes
//! whether the blast opens the lock or not (`explode`). A blasted lock,
//! plot or not, runs its `OnUnlock` at once (the setter its last unlocker):
//! a placeable is unlocked then, a door unlocked and opened
//! `traps::OPEN_AFTER_MS` after that.
//!
//! Shooting: a blaster bolt fired by a character that a player controls
//! sets off a mine the party has found (`shootable`; `bolts::fly` records
//! it in `Shot`). The mine's row script runs as the mine with no creature
//! entering, and the mine explodes and is taken away (`shot`). A story
//! mine, a disabled mine and a mine on a lock are left alone.
//!
//! A trap taken away in a step (sprung, disarmed, recovered, shot) is spent for
//! the rest of it: no second spring, no use resolved on it.
//!
//! A seat's use is its body's, the companion leading the party's for the
//! first seat; Security is a use alike (`world::locks`).

use script_ncs::vm::ObjectId;

use super::Level;
use super::locks::lines;
use crate::action::Action;
use crate::combat::sheet::skills;
use crate::input::{Seat, TickInput};
use crate::inventory::Catalog;
use crate::kept::KeepsQueries as _;
use crate::math::flat_distance as across;
use crate::module::{ObjectData, Standing};
use crate::notice::{Explosion, Notice, Sound};
use crate::rng::SimRng;
use crate::script::{
    Change, Library, Made, Out, Pending, SkillUse, State, Thing, TrapState, UseKind, View, last,
};
use crate::snapshot::trap;
use crate::traps::Outcome;

/// How far a skill's user may move from where it began (metres) before
/// the use breaks off.
#[cfg(feature = "probes")]
pub const STAY_M: f32 = rules::interaction::skill_uses::STAY_M;

/// Whether `thing` is a trap that still springs: one with a trap's facts,
/// not disabled.
pub(crate) fn armed(thing: &Thing) -> bool {
    thing
        .facts
        .as_ref()
        .is_some_and(|facts| facts.trap.is_some())
        && thing.trap & trap::DISABLED == 0
}

/// Whether a body at `point` (metres) is in a trap's area: a laid mine's is
/// the square round where it stands (`at`), as high as a trigger reaches;
/// any other trigger's its outline.
pub(crate) fn holds(
    level: &Level,
    facts: &ObjectData,
    at: [f32; 3],
    point: [f32; 3],
    book: &rules::RuleBook,
) -> bool {
    if !facts.geometry.is_empty() || crate::traps::laid_row(&facts.template).is_none() {
        return level.in_trigger(facts, point);
    }
    let feet = point[2] + crate::motion::SOLE_Z * collision::UNIT;
    let half = book.traps.lay.half_m;
    (point[0] - at[0]).abs() <= half
        && (point[1] - at[1]).abs() <= half
        && (feet - at[2]).abs() <= crate::module::TRIGGER_REACH_M
}

/// The faction a trap spares and is hostile by: its creator's when it was
/// laid, else its own, as a script may have changed it (a trapped door's or
/// placeable's, `State::factions`).
fn faction(state: &State, id: ObjectId, facts: &ObjectData) -> u8 {
    state
        .traps
        .get(&id.0)
        .and_then(|kept| kept.faction)
        .or_else(|| state.factions.get(&id.0).copied())
        .unwrap_or(facts.faction)
}

/// Takes a trap away: destroyed. Its state stays until the step's scripts
/// have run (`forget`): a sprung mine's script asks its faction.
fn gone(out: &mut Out, id: ObjectId) {
    out.changes.push(Change::destroy(id));
}

/// Whether this step already took trap `id` away (sprung, disarmed or
/// recovered): nothing more happens to it.
fn spent(out: &Out, id: ObjectId) -> bool {
    out.changes
        .iter()
        .any(|change| matches!(change, Change::Destroy { who, .. } if *who == id))
}

/// The state of the traps this step took away, forgotten once its
/// scripts have run.
pub(crate) fn forget(state: &mut State, changes: &[Change]) {
    for change in changes {
        if let Change::Destroy { who, .. } = change {
            state.traps.remove(&who.0);
        }
    }
}

/// The trap `trap` goes off, and every player is told. A mine (a trap that
/// is a trigger) is told as an explosion with its `traps.2da` row and the
/// middle of its area. Each view plays the row's explosion sound there and
/// the `activate` clip of the row's model. A trapped door or placeable has
/// no mine to show. It plays its row's explosion sound itself, as before.
/// Every way a trap goes off comes through here: a creature springing it
/// (`spring`), a mine on a lock blasting (`blasts`), and a script's
/// `DetonateMine`. Taking the trap away is the caller's.
pub(crate) fn explode(view: &View, out: &mut Out, trap: &Thing) {
    let Some(facts) = trap.facts.as_deref() else {
        return;
    };
    let Some(found) = facts.trap.as_ref() else {
        return;
    };
    if trap.kind == Some(crate::module::ObjectKind::Trigger) {
        let at = crate::traps::centre(&facts.geometry, trap.position);
        let explosion = Explosion::new(trap.id.0, found.row, at);
        out.notices.push((None, Notice::Explosion(explosion)));
        return;
    }
    let row = view.module.traps.get(usize::from(found.row));
    if let Some(row) = row.filter(|row| !row.sound.is_empty()) {
        out.notices
            .push((None, Notice::Sound(Sound::new(trap.id.0, &row.sound))));
    }
}

/// `by` disarmed the trap `id`: its `OnDisarm` runs with `by` its last
/// disarmer (`GetLastDisarmed`), and it is taken away.
pub(crate) fn disarmed(view: &View, state: &mut State, out: &mut Out, id: ObjectId, by: ObjectId) {
    state.last.insert((id.0, last::DISARMED), by.0);
    super::scripts::raise(view, state, id, crate::script::Hook::Disarm, None);
    gone(out, id);
}

/// Whether a trap spares `character` whatever its faction, as TSL's program
/// decides. An effect that makes a character immune to traps, or immune to
/// everything, spares it from every trap. In TSL a mine also spares a
/// character with the Mine Immunity feat. A TSL mine also spares every party
/// member while the party's leader has the Point Guard feat. The leader is
/// the body the first seat plays. A trapped door or placeable checks only the
/// effects. K1's feat table has neither feat.
fn immune(view: &View, trap: &Thing, character: &crate::script::Character) -> bool {
    use crate::combat::force::crowd::immunity;
    use crate::combat::passive::Game;
    use crate::combat::sheet::feats;
    if crate::script::immune_effect(character, immunity::TRAP, view.now_ms) {
        return true;
    }
    let mine = trap.kind == Some(crate::module::ObjectKind::Trigger);
    if !mine || Game::named(&view.module.game) != Game::Tsl {
        return false;
    }
    let leader_guards = || {
        view.seats
            .iter()
            .find(|(seat, _)| *seat == super::LEADER_SEAT.0)
            .and_then(|(_, leader)| view.thing(*leader)?.character.as_ref())
            .is_some_and(|leader| leader.sheet.feats.has(feats::POINT_GUARD))
    };
    character.sheet.feats.has(feats::MINE_IMMUNITY) || character.party && leader_guards()
}

/// `creature` springs the trap `trap` (see the module documentation):
/// coming into it, or opening or using it; `forced` (a failed disarm) asks
/// no faction, but an immunity still spares it (`immune`).
pub(crate) fn spring(
    (view, catalog): (&View, &Catalog),
    state: &mut State,
    out: &mut Out,
    trap: &Thing,
    creature: &Thing,
    forced: bool,
    book: &rules::RuleBook,
) {
    let (Some(facts), Some(character)) = (trap.facts.as_deref(), creature.character) else {
        return;
    };
    let Some(found) = facts
        .trap
        .as_ref()
        .filter(|_| armed(trap) && !spent(out, trap.id))
    else {
        return;
    };
    let faction = faction(state, trap.id, facts);
    let standing = view
        .module
        .repute
        .with(&state.reputation)
        .of(character.faction, faction);
    let immune = immune(view, trap, &character);
    let spared = if forced {
        immune
    } else {
        !crate::traps::springs_with_rules(standing, character.faction == faction, immune, book)
    };
    if spared {
        return;
    }
    if !found.key.is_empty() {
        let holder = if character.party {
            state.pack_of(creature.id.0)
        } else {
            creature.id.0
        };
        if let Some(key) = super::locks::carried_tagged(state, catalog, holder, &found.key) {
            if found.auto_remove_key {
                state.use_one(key);
            }
            disarmed(view, state, out, trap.id, creature.id);
            return;
        }
    }
    let row = view.module.traps.get(usize::from(found.row));
    let script = view
        .hook(trap.id, crate::script::Hook::TrapTriggered)
        .filter(|script| !script.is_empty() && script != "default")
        .or_else(|| row.map(|row| row.script.clone()))
        .filter(|script| !script.is_empty());
    if let Some(script) = script {
        let mut pending = Pending::new(&script, trap.id);
        pending.entering = Some(creature.id);
        state.pending.push_back(pending);
    }
    explode(view, out, trap);
    if character.party {
        out.notices
            .push((Some(creature.id), Notice::Line(lines::MINE_TRIGGERED)));
    }
    if found.one_shot {
        gone(out, trap.id);
    }
}

pub(crate) use sim_world::ShotTraps as Shot;

/// Whether a player's bolt sets off the object `id` now
/// (`traps::shootable`): a mine (a trigger of `facts`, its snapshot bits
/// `bits`) that the party sees, armed, not set on a lock, with its row's
/// own script. `traps` is the module's `traps.2da`.
pub(crate) fn shootable(
    traps: &[crate::traps::TrapRow],
    state: &State,
    id: u32,
    facts: &ObjectData,
    bits: u8,
) -> bool {
    use crate::module::ObjectKind;
    use crate::script::{Holder, Hook};
    let Some(found) = facts
        .trap
        .as_ref()
        .filter(|_| facts.kind == ObjectKind::Trigger)
    else {
        return false;
    };
    let on_lock = state.door_mines.values().any(|mine| mine.mine == id);
    let own = Hook::TrapTriggered.in_scripts(Holder::Object(facts.kind), &facts.scripts);
    crate::traps::shootable(bits, on_lock, own, traps.get(usize::from(found.row)))
}

/// The boxes (`traps::shot_box`) of the mines in `mines` that a player's shot
/// can set off now (`shootable`), in entity order.
#[allow(dead_code)]
pub(super) fn shootable_bodies<'a>(
    level: &Level,
    state: &State,
    mines: impl Iterator<Item = (&'a super::Id, &'a super::Object, &'a super::Placed)>,
) -> Vec<collision::Body> {
    shootable_bodies_with_rules(level, state, mines, &rules::DEFAULTS)
}

/// [`shootable_bodies`] reading a live [`rules::RuleBook`].
pub(super) fn shootable_bodies_with_rules<'a>(
    level: &Level,
    state: &State,
    mines: impl Iterator<Item = (&'a super::Id, &'a super::Object, &'a super::Placed)>,
    book: &rules::RuleBook,
) -> Vec<collision::Body> {
    use crate::module::ObjectKind;
    use collision::{Body, Contents};
    let table = level
        .script_module()
        .map_or(&[][..], |module| &module.traps[..]);
    let mut out: Vec<Body> = mines
        .filter(|(_, object, _)| object.kind == ObjectKind::Trigger)
        .filter_map(|(id, object, placed)| {
            let facts = object.facts.as_deref()?;
            shootable(table, state, id.0.0, facts, object.state.trap).then_some(())?;
            let middle = crate::traps::floor_middle(level, &facts.geometry, placed.0);
            let (min, max) = crate::traps::shot_box_with_rules(middle, book);
            Some(Body {
                entity: id.0.0 | super::BODY,
                min,
                max,
                contents: Contents::BODY,
            })
        })
        .collect();
    out.sort_by_key(|body| body.entity);
    out
}

/// The mines that players' bolts met this step go off (`Shot`), as
/// KOTOR 2's droid powers set off a found mine. The row's script runs as
/// the mine, with no creature entering it, and decides who is hurt. Then
/// the mine explodes (`explode`) and is taken away. Nobody is told "You
/// triggered a Mine!", and nobody receives experience or a kit. A mine
/// already taken away this step, or one that no longer qualifies
/// (`shootable`), is left alone, so two bolts on one mine set it off once.
pub(crate) fn shot(view: &View, state: &mut State, out: &mut Out, shot: &[crate::SimId]) {
    let traps = &view.module.traps;
    for id in shot {
        let Some((trap, facts)) = view
            .thing(ObjectId(id.0))
            .filter(|trap| armed(trap) && !spent(out, trap.id))
            .and_then(|trap| Some((trap, trap.facts.as_deref()?)))
            .filter(|(trap, facts)| shootable(traps, state, id.0, facts, trap.trap))
        else {
            continue;
        };
        let row = (facts.trap.as_ref()).and_then(|found| traps.get(usize::from(found.row)));
        if let Some(row) = row {
            state.pending.push_back(Pending::new(&row.script, trap.id));
        }
        explode(view, out, trap);
        gone(out, trap.id);
    }
}

/// Doors and containers opened and placeables used this step that are
/// trapped spring on whoever opened or used them, once (a container used
/// as it opens is both).
pub(crate) fn opened_and_used(
    view: &View,
    catalog: &Catalog,
    state: &mut State,
    out: &mut Out,
    opened: &[(crate::SimId, Option<crate::SimId>, super::scripts::Opening)],
    used: &[(crate::SimId, crate::SimId)],
    book: &rules::RuleBook,
) {
    let doors = opened
        .iter()
        .filter(|(_, _, opening)| opening.opened())
        .filter_map(|(door, by, _)| Some((*door, (*by)?)));
    let users = used.iter().copied();
    let mut sprung = Vec::new();
    for (object, by) in doors.chain(users) {
        if sprung.contains(&(object, by)) {
            continue;
        }
        sprung.push((object, by));
        if let (Some(trap), Some(creature)) =
            (view.thing(ObjectId(object.0)), view.thing(ObjectId(by.0)))
            && armed(trap)
        {
            spring((view, catalog), state, out, trap, creature, false, book);
        }
    }
}

/// A trap's middle (metres): its outline's, else where it stands.
fn middle(thing: &Thing) -> [f32; 3] {
    let geometry = thing
        .facts
        .as_ref()
        .map_or(&[][..], |facts| &facts.geometry[..]);
    crate::traps::centre(geometry, thing.position)
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    crate::math::length(crate::math::sub(a, b))
}

/// A skill's total for a character: its ranks as effects and items leave
/// them, its key ability, its feats (`stealth::total`).
fn total(library: &Library, thing: &Thing, skill: usize) -> Option<i16> {
    let character = thing.character?;
    crate::stealth::total(Some(library), &character.worn, &character.sheet, skill)
}

/// The traps that still spring, in id order.
fn armed_traps<'a>(view: &'a View) -> impl Iterator<Item = &'a Thing> {
    view.things.iter().filter(|thing| armed(thing))
}

/// Every creature's look for traps this step (see the module
/// documentation).
pub(crate) fn detect(
    view: &View,
    library: &Library,
    state: &mut State,
    out: &mut Out,
    rng: &mut SimRng,
    book: &rules::RuleBook,
) {
    let msec =
        (view.now_ms - state.last_detect_ms.min(view.now_ms)).min(u64::from(u32::MAX)) as u32;
    state.last_detect_ms = view.now_ms;
    let party: Vec<u32> = view
        .things
        .iter()
        .filter(|thing| thing.character.is_some_and(|c| c.party))
        .map(|thing| thing.id.0)
        .collect();
    let standing = view.module.repute.with(&state.reputation);
    let mut found_now = Vec::new();
    for looker in view.things.iter().filter(|thing| {
        thing.hp.is_some_and(|(hp, _)| hp > 0) && thing.character.is_some_and(|c| !c.downed)
    }) {
        let Some(character) = looker.character else {
            continue;
        };
        if !super::scripts::moment(
            view.now_ms,
            msec.max(1),
            book.traps.detect.every_ms,
            u64::from(looker.id.0) * 37,
        ) {
            continue;
        }
        let awareness = total(library, looker, skills::AWARENESS).unwrap_or(0);
        for found in armed_traps(view) {
            let (Some(facts), id) = (found.facts.as_deref(), found.id) else {
                continue;
            };
            let Some(kind) = facts.trap.as_ref().filter(|trap| trap.detectable) else {
                continue;
            };
            let kept = state.traps.get(&id.0);
            let faction = faction(state, id, facts);
            if kept.is_some_and(|kept| kept.detected_by.contains(&looker.id.0))
                || !crate::traps::hostile(&standing, character.faction, faction, book)
                || distance(middle(found), looker.position) - view.module.ranges.trap_radius_m
                    > book.traps.detect.range_m
            {
                continue;
            }
            let dc = kept
                .and_then(|kept| kept.laid)
                .map_or(kind.detect_dc, |laid| laid.detect_dc);
            let d10 = 1 + rng.below(book.traps.detect.die) as u8;
            if !(kind.flagged
                || crate::traps::detects_with_rules(awareness, d10, character.running, dc, book))
            {
                continue;
            }
            state.last.insert((looker.id.0, last::TRAP_DETECTED), id.0);
            let kept = state.traps.entry(id.0).or_default();
            if !character.party {
                kept.detected_by.push(looker.id.0);
                continue;
            }
            for member in &party {
                if !kept.detected_by.contains(member) {
                    kept.detected_by.push(*member);
                }
            }
            if found.trap & trap::PARTY_SEES == 0 {
                found_now.push(id);
                out.changes.push(Change::Trap {
                    object: id,
                    bits: found.trap | trap::PARTY_SEES,
                });
                let name = view
                    .module
                    .traps
                    .get(usize::from(kind.row))
                    .map_or(u32::MAX, |row| row.name);
                out.notices.push((None, Notice::TrapSeen { name }));
            }
        }
    }
    party_sight(
        view,
        state,
        out,
        (&party[..], &found_now[..]),
        &standing,
        book,
    );
}

/// Sets which traps the party sees, after this step's detections. The
/// original shows a trap to the player while the trap is flagged, the
/// party has detected it, or the trap's faction is the party's or friendly
/// to the party. A trap seen only for its faction is hidden again when its
/// faction turns hostile. A trap the party detected or laid stays seen,
/// because laying a mine counts the whole party as having detected it. The
/// player is not told of a trap seen for its faction. TSL's Khoonda needs
/// this: the militia's minefield there is spawned by a script and is
/// friendly to the party. `found_now` holds the traps this step's
/// detections already showed. A seen trap also carries `trap::HOSTILE`
/// while it is hostile to the party by its real faction.
fn party_sight(
    view: &View,
    state: &State,
    out: &mut Out,
    (party, found_now): (&[u32], &[ObjectId]),
    standing: &Standing<'_>,
    book: &rules::RuleBook,
) {
    let Some(party_faction) = party_faction(view) else {
        return;
    };
    for found in armed_traps(view) {
        let Some(facts) = found.facts.as_deref() else {
            continue;
        };
        let flagged = facts.trap.as_ref().is_some_and(|trap| trap.flagged);
        let detected = state
            .traps
            .get(&found.id.0)
            .is_some_and(|kept| kept.detected_by.iter().any(|id| party.contains(id)));
        let trap_faction = faction(state, found.id, facts);
        let hostile = crate::traps::hostile(standing, party_faction, trap_faction, book);
        let shown_now = found_now.contains(&found.id);
        let sees = shown_now || flagged || detected || !hostile;
        let before = if shown_now {
            found.trap | trap::PARTY_SEES
        } else {
            found.trap
        };
        let mut bits = found.trap & !(trap::PARTY_SEES | trap::HOSTILE);
        if sees {
            bits |= trap::PARTY_SEES;
        }
        if sees && hostile {
            bits |= trap::HOSTILE;
        }
        if bits != before {
            out.changes.push(Change::Trap {
                object: found.id,
                bits,
            });
        }
    }
}

/// The party's faction: its first member's.
fn party_faction(view: &View) -> Option<u8> {
    view.things
        .iter()
        .find_map(|thing| thing.character.filter(|c| c.party).map(|c| c.faction))
}

/// Whether the party may disarm the trap `target`. A mine of the party's
/// own faction, or of a faction friendly to it, may only be recovered. The
/// party's faction is the one `party_sight` judges `trap::HOSTILE` by, so
/// the views never offer a disarm that the sim refuses.
fn disarmable(view: &View, state: &State, target: &Thing, book: &rules::RuleBook) -> bool {
    let (Some(facts), Some(party)) = (target.facts.as_deref(), party_faction(view)) else {
        return false;
    };
    let standing = view.module.repute.with(&state.reputation);
    crate::traps::hostile(&standing, party, faction(state, target.id, facts), book)
}

/// The kit a character lays next, as the lay picks it
/// (`traps::laid_kit`): the kit the player picked for it while the party
/// carries one, else the deadliest kit the character can set. `worn` is
/// the character's own sheet, and `fighter` holds what changes it at
/// `now_ms`. The catalog and `traps.2da` are those of `level`.
pub fn next_kit(
    (goods, who): (&crate::inventory::Goods, crate::SimId),
    level: &Level,
    (worn, fighter): (&crate::combat::sheet::Sheet, &crate::combat::Fighter),
    now_ms: u64,
    book: &rules::RuleBook,
) -> Option<crate::traps::LaidKit> {
    let (library, module) = level.scripts().zip(level.script_module())?;
    let now = crate::combat::effects::sheet_now_with_rules(*worn, fighter, now_ms, book);
    let in_combat = fighter.in_combat(now_ms);
    let reach = character_reach(library, (worn, &now), in_combat, book);
    let picked = worn.picks.mine;
    let kits = (goods, goods.pack_of(who.0));
    crate::traps::laid_kit(kits, library.items(), &module.traps, (reach, picked))
}

/// Each kind of mine kit that `who` can lay (`traps::carried_kits`), with
/// the catalog and `traps.2da` of `level`: what the power wheel's mine arc
/// lists.
pub fn carried_kits(
    goods: &crate::inventory::Goods,
    level: &Level,
    who: crate::SimId,
) -> Vec<crate::traps::LaidKit> {
    let Some((library, module)) = level.scripts().zip(level.script_module()) else {
        return Vec::new();
    };
    let kits = (goods, goods.pack_of(who.0));
    crate::traps::carried_kits(kits, library.items(), &module.traps)
}

/// A character's best check to lay a mine (`traps::lay_reach`), or none
/// when it cannot use Demolitions (`stealth::total`). `worn` is the
/// character's own sheet, and `now` is the sheet as its effects and items
/// leave it.
fn character_reach(
    library: &Library,
    (worn, now): (&crate::combat::sheet::Sheet, &crate::combat::sheet::Sheet),
    in_combat: bool,
    book: &rules::RuleBook,
) -> Option<i16> {
    let total = crate::stealth::total(Some(library), worn, now, skills::DEMOLITIONS)?;
    let ranks = worn.skills[skills::DEMOLITIONS];
    Some(crate::traps::lay_reach_with_rules(
        total, ranks, in_combat, book,
    ))
}

/// Whether the trap `id` was made by a party member.
fn own(view: &View, state: &State, id: ObjectId) -> bool {
    state
        .traps
        .get(&id.0)
        .and_then(|kept| kept.creator)
        .and_then(|creator| view.thing(ObjectId(creator)))
        .is_some_and(|creator| creator.character.is_some_and(|c| c.party))
}

/// The trap kits that `who`, a character of the party, can use
/// (`State::pack_of`): item id and `traps.2da` row.
pub(super) fn kits(state: &State, catalog: &Catalog, who: u32) -> Vec<(u32, u8)> {
    state
        .items
        .held_by(state.pack_of(who))
        .filter(|(_, item)| item.slot.is_none())
        .filter_map(|(id, item)| Some((id, state.item_facts(catalog, &item.template)?.trap?)))
        .collect()
}

/// How many mines the party laid that stand in the area.
fn laid_standing(view: &View, state: &State) -> usize {
    state
        .traps
        .iter()
        .filter(|(id, kept)| {
            kept.laid.is_some()
                && view.thing(ObjectId(**id)).is_some()
                && kept
                    .creator
                    .and_then(|creator| view.thing(ObjectId(creator)))
                    .is_some_and(|creator| creator.character.is_some_and(|c| c.party))
        })
        .count()
}

fn refuse(out: &mut Out, body: ObjectId) {
    out.notices
        .push((Some(body), Notice::Line(lines::CANNOT_USE_SKILL)));
}

/// A use begun: its user turned to face `toward` (metres; a lay faces
/// where it stands) and playing KOTOR's animation for it for `ms` (a
/// trap's here, Security's in `world::locks`).
pub(super) fn act(out: &mut Out, user: &Thing, toward: Option<[f32; 3]>, animation: u16, ms: u64) {
    if let Some(at) = toward {
        let yaw = crate::math::atan2_deg(at[1] - user.position[1], at[0] - user.position[0]);
        out.changes.push(Change::Face { who: user.id, yaw });
    }
    out.changes.push(Change::Animate {
        who: user.id,
        play: (animation, ms as u32),
        origin: crate::combat::idle::ActingOrigin::Skill,
    });
}

/// Cancels any mine-laying skill use (`UseKind::Lay`) under way at a mode
/// switch (`modes::transition`, step 7): removes the seat's `skill_uses`
/// entry and clears the actor's mine-setting clip while leaving the mine kit
/// untouched in inventory.
pub(crate) fn cancel_laying(world: &mut bevy_ecs::prelude::World) {
    let mut cancelled_actors = Vec::new();
    {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        scripts.state.skill_uses.retain(|_, used| {
            if used.kind == UseKind::Lay {
                cancelled_actors.push(used.by);
                false
            } else {
                true
            }
        });
    }
    if cancelled_actors.is_empty() {
        return;
    }
    let mut q = world.kept::<(&super::Id, &mut super::Fighting)>();
    for (id, mut fighting) in q.iter_mut(world) {
        if cancelled_actors.contains(&id.0.0)
            && fighting
                .0
                .acting
                .is_some_and(|acting| acting.animation == crate::traps::animations::SET)
        {
            fighting.0.acting = None;
        }
    }
}

/// The lay key's presses this step: a use begun, or refused. Each press
/// names the body its seat controls (`world::covert`). The seat's player is
/// told through the seat's own body (`seats`), because a companion that
/// leads the party carries no seat to tell.
fn begin_laying(
    view: &View,
    library: &Library,
    state: &mut State,
    presses: &[(Seat, crate::SimId, u16)],
    seats: &[(Seat, ObjectId)],
    out: &mut Out,
    book: &rules::RuleBook,
) {
    for (seat, body, pressed) in presses {
        if pressed & crate::input::buttons::LAY_MINE == 0 {
            continue;
        }
        let body = ObjectId(body.0);
        let Some(user) = view.thing(body) else {
            continue;
        };
        let tell = seats
            .iter()
            .find(|(of, _)| of == seat)
            .map_or(body, |&(_, own)| own);
        let reach = user.character.and_then(|character| {
            let sheets = (&character.worn, &character.sheet);
            character_reach(library, sheets, character.in_combat, book)
        });
        let kits = kits(state, library.items(), body.0);
        let rows = kits.iter().map(|(_, row)| *row);
        let picked = user
            .character
            .and_then(|character| character.worn.picks.mine);
        let chosen = crate::traps::chosen_kit(&view.module.traps, rows, reach, picked);
        let kit = chosen.and_then(|chosen| kits.iter().find(|(_, row)| *row == chosen));
        let (Some(&(item, _)), Some(_)) = (kit, reach) else {
            refuse(out, tell);
            continue;
        };
        if state.skill_uses.contains_key(&seat.0)
            || laid_standing(view, state) >= book.traps.lay.most
        {
            refuse(out, tell);
            continue;
        }
        let lay_ms = book.traps.lay.ms;
        state.skill_uses.insert(
            seat.0,
            SkillUse {
                kind: UseKind::Lay,
                by: body.0,
                object: item,
                tool: None,
                from: user.position,
                until: view.now_ms + lay_ms,
            },
        );
        // A character that was running stops at once, so what is left of
        // its run does not carry it further than `STAY_M` and break the lay
        // off.
        out.changes.push(Change::Halt { who: user.id });
        act(out, user, None, crate::traps::animations::SET, lay_ms);
    }
}

/// A lay done: the check; the mine made and the kit used up if laid (a
/// failure keeps the kit, S9).
#[allow(clippy::too_many_arguments)]
fn lay(
    view: &View,
    level: &Level,
    library: &Library,
    state: &mut State,
    out: &mut Out,
    rng: &mut SimRng,
    (user, tell): (&Thing, ObjectId),
    item: u32,
    book: &rules::RuleBook,
) {
    let (Some(character), Some(total)) =
        (user.character, total(library, user, skills::DEMOLITIONS))
    else {
        return;
    };
    // A mine that could not be numbered is not laid, and its kit is kept.
    if !out.ids.any_left() {
        return;
    }
    let row = state
        .items
        .get(&item)
        .filter(|kit| kit.holder == state.pack_of(user.id.0))
        .and_then(|kit| state.item_facts(library.items(), &kit.template))
        .and_then(|facts| facts.trap);
    let Some((row, trap_row)) =
        row.and_then(|row| Some((row, view.module.traps.get(usize::from(row))?.clone())))
    else {
        return;
    };
    let roll = character
        .in_combat
        .then(|| 1 + rng.below(book.interaction.checks.die) as u8);
    let ranks = character.worn.skills[skills::DEMOLITIONS];
    let (got, laid) = crate::traps::lay_with_rules(total, ranks, roll, &trap_row, book);
    if laid.is_some() {
        state.use_kit_telling_module(view.module, item);
    }
    out.notices.push((
        Some(tell),
        Notice::Check {
            skill: lines::SET_MINE,
            roll,
            total: got - i16::from(roll.unwrap_or(book.interaction.checks.taken)),
            dc: trap_row.set_dc,
            success: got >= i16::from(trap_row.set_dc),
        },
    ));
    let Some(laid) = laid else {
        return;
    };
    let feet = [
        user.position[0],
        user.position[1],
        user.position[2] + crate::motion::SOLE_Z * collision::UNIT,
    ];
    make_mine(view, level, state, out, user, (row, laid, total), feet);
}

/// A mine of `traps.2da` row `row` made at `feet` (metres), `user`'s and
/// its faction's, with `laid`'s DCs and its Demolitions total as it set it
/// (`demolitions`, TSL's `OwnerDemolitionsSkill`), seen by the party: its
/// id.
fn make_mine(
    view: &View,
    level: &Level,
    state: &mut State,
    out: &mut Out,
    user: &Thing,
    (row, laid, demolitions): (u8, crate::traps::Laid, i16),
    feet: [f32; 3],
) -> Option<ObjectId> {
    let character = user.character?;
    let template = level.template(
        crate::module::ObjectKind::Trigger,
        &crate::traps::laid_template(row),
    )?;
    let mut facts = (*template).clone();
    facts.position = feet;
    let id = out.number()?;
    out.made.push(Made {
        id,
        facts: std::sync::Arc::new(facts),
        at: feet,
        yaw: 0.0,
        kept: None,
        reach: crate::install::JUMP,
    });
    let party = view
        .things
        .iter()
        .filter(|thing| thing.character.is_some_and(|c| c.party))
        .map(|thing| thing.id.0)
        .collect();
    state.traps.insert(
        id.0,
        TrapState {
            detected_by: party,
            creator: Some(user.id.0),
            faction: Some(character.faction),
            laid: Some(laid),
            disabled: false,
            owner_demolitions: demolitions.clamp(-128, 127) as i8,
        },
    );
    out.changes.push(Change::Trap {
        object: id,
        bits: trap::PARTY_SEES,
    });
    Some(id)
}

/// TSL's mine set on lock `index` asked by a seat (`Action::Mine`): the
/// kit item the player chose from the menu, else the kit a player would
/// pick (`traps::lock_kit`), set by `user` within reach
/// with Demolitions over `traps::LAY_MS`; refused outside TSL, while the
/// player is restricted (`SetPlayerRestrictMode`: TSL's menu lists no mine
/// then), on a lock that takes none (`traps::blastable`) or already mined,
/// or with no kit.
#[allow(clippy::too_many_arguments)]
fn begin_lock_mine(
    view: &View,
    library: &Library,
    state: &mut State,
    out: &mut Out,
    seat: Seat,
    user: &Thing,
    tell: ObjectId,
    (index, chosen): (u32, Option<u32>),
    book: &rules::RuleBook,
) {
    let target = super::locks::lock_of(view, index)
        .filter(|(target, facts)| crate::traps::blastable(facts, target.locked == Some(true)));
    let demolitions = total(library, user, skills::DEMOLITIONS);
    let kits = kits(state, library.items(), user.id.0);
    let (Some((target, facts)), Some(demolitions)) = (target, demolitions) else {
        return refuse(out, tell);
    };
    let dc = state.lock_dc(facts);
    let door = facts.kind == crate::module::ObjectKind::Door;
    let kit = match chosen {
        Some(chosen) => kits.iter().find(|(item, _)| *item == chosen),
        None => crate::traps::lock_kit_with_rules(
            demolitions,
            dc,
            door,
            kits.iter().map(|(_, row)| *row),
            book,
        )
        .and_then(|best| kits.iter().find(|(_, row)| *row == best)),
    };
    let Some(&(item, _)) = kit.filter(|_| {
        view.module.game == "tsl"
            && !state.party.restrict
            && !state.skill_uses.contains_key(&seat.0)
            && !state.door_mines.contains_key(&target.id.0)
    }) else {
        return refuse(out, tell);
    };
    if across(facts.position, user.position) > book.items.containers.reach {
        out.notices.push((Some(tell), Notice::OutOfReach));
        return;
    }
    let lay_ms = book.traps.lay.ms;
    state.skill_uses.insert(
        seat.0,
        SkillUse {
            kind: UseKind::MineDoor,
            by: user.id.0,
            object: target.id.0,
            tool: Some(item),
            from: user.position,
            until: view.now_ms + lay_ms,
        },
    );
    act(
        out,
        user,
        Some(facts.position),
        crate::traps::animations::SET,
        lay_ms,
    );
}

/// A mine set on a lock done: the set check, never rolled; on a success the
/// kit used up, the mine made at the door or placeable and its blast to
/// come (`blasts`). Whether the party's goods changed.
#[allow(clippy::too_many_arguments)]
fn mine_door(
    view: &View,
    level: &Level,
    library: &Library,
    state: &mut State,
    out: &mut Out,
    user: &Thing,
    tell: ObjectId,
    used: &SkillUse,
    book: &rules::RuleBook,
) -> bool {
    let door = view.thing(ObjectId(used.object));
    let (Some(door), Some(item), Some(character), Some(total)) = (
        door,
        used.tool,
        user.character,
        total(library, user, skills::DEMOLITIONS),
    ) else {
        return false;
    };
    let row = state
        .items
        .get(&item)
        .filter(|kit| kit.holder == state.pack_of(user.id.0))
        .and_then(|kit| state.item_facts(library.items(), &kit.template))
        .and_then(|facts| facts.trap);
    let Some((row, trap_row)) =
        row.and_then(|row| Some((row, view.module.traps.get(usize::from(row))?.clone())))
    else {
        return false;
    };
    if state.door_mines.contains_key(&door.id.0) || !out.ids.any_left() {
        return false;
    }
    let ranks = character.worn.skills[skills::DEMOLITIONS];
    let (got, laid) = crate::traps::lay_with_rules(total, ranks, None, &trap_row, book);
    out.notices.push((
        Some(tell),
        Notice::Check {
            skill: lines::SET_MINE,
            roll: None,
            total: got - i16::from(book.interaction.checks.taken),
            dc: trap_row.set_dc,
            success: laid.is_some(),
        },
    ));
    let Some(laid) = laid else {
        return false;
    };
    state.use_kit_telling_module(view.module, item);
    let set = (row, laid, total);
    if let Some(mine) = make_mine(view, level, state, out, user, set, door.position) {
        state.door_mines.insert(
            door.id.0,
            crate::script::DoorMine {
                setter: user.id.0,
                mine: mine.0,
                strength: crate::traps::blast_strength_with_rules(row, book),
                blast_at: view.now_ms + book.traps.door_mines.blast_ms,
                open_at: None,
            },
        );
    }
    true
}

/// The mines set on locks whose time came: a blast on the lock
/// (`traps::blasts`, by the Demolitions its setter had as it set it, the
/// mine's `TrapState::owner_demolitions`), told to the setter's player, the
/// mine exploding (`explode`) and taken away whether the lock held or not.
/// A blasted lock's `OnUnlock` runs at once, the setter
/// its last unlocker; a placeable's lock is undone then, a door's
/// `traps::OPEN_AFTER_MS` later, as it opens by itself (no opener). A mine no longer
/// there when its time comes (recovered, disarmed, set off) blasts nothing.
fn blasts(view: &View, state: &mut State, out: &mut Out, book: &rules::RuleBook) {
    let due: Vec<(u32, crate::script::DoorMine)> = state
        .door_mines
        .iter()
        .filter(|(_, mine)| mine.open_at.unwrap_or(mine.blast_at) <= view.now_ms)
        .map(|(door, mine)| (*door, *mine))
        .collect();
    for (id, mine) in due {
        state.door_mines.remove(&id);
        let Some((target, facts)) = view
            .thing(ObjectId(id))
            .and_then(|target| Some((target, target.facts.as_deref()?)))
        else {
            continue;
        };
        if mine.open_at.is_some() {
            out.changes.push(Change::Lock {
                door: target.id,
                locked: false,
            });
            if target.open == Some(0) {
                out.changes.push(Change::Door {
                    door: target.id,
                    open: true,
                    by: target.id,
                });
            }
            continue;
        }
        let laid = ObjectId(mine.mine);
        let Some(standing) = view.thing(laid).filter(|_| !spent(out, laid)) else {
            continue;
        };
        let demolitions = state
            .traps
            .get(&laid.0)
            .map_or(0, |kept| i16::from(kept.owner_demolitions));
        let dc = state.lock_dc(facts);
        let door = facts.kind == crate::module::ObjectKind::Door;
        let (sum, success) =
            crate::traps::blasts_with_rules(demolitions, mine.strength, dc, door, book);
        let setter = ObjectId(mine.setter);
        let told = if door {
            Notice::Blast {
                sum,
                demolitions,
                strength: mine.strength,
                dc,
                success,
            }
        } else {
            Notice::Line(lines::MINE_TRIGGERED)
        };
        out.notices.push((Some(setter), told));
        explode(view, out, standing);
        gone(out, laid);
        if !success {
            continue;
        }
        state
            .last
            .insert((target.id.0, last::UNLOCKED), mine.setter);
        super::scripts::raise(view, state, target.id, crate::script::Hook::Unlock, None);
        if door {
            let open_at = Some(view.now_ms + book.traps.door_mines.open_after_ms);
            state
                .door_mines
                .insert(id, crate::script::DoorMine { open_at, ..mine });
        } else {
            out.changes.push(Change::Lock {
                door: target.id,
                locked: false,
            });
        }
    }
}

/// The seats' Disarm, Recover and Security (`world::locks`) asked this
/// step, the lay key's presses, and the uses under way (see the module
/// documentation). A seat's use is its body's, the companion leading the
/// party's for the first seat (`acting_body`); its player is told. Whether
/// the party's goods changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn skill_uses(
    view: &View,
    level: &Level,
    library: &Library,
    state: &mut State,
    (input, presses): (&TickInput, &[(Seat, crate::SimId, u16)]),
    seats: &[(Seat, ObjectId)],
    out: &mut Out,
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> bool {
    begin_laying(view, library, state, presses, seats, out, book);
    blasts(view, state, out, book);
    let lent = super::lent(&state.party);
    let body_of = |seat: Seat| {
        let &(_, own) = seats.iter().find(|(of, _)| *of == seat)?;
        let body = super::acting_body(seat, crate::SimId(own.0), lent);
        Some((own, ObjectId(body.0)))
    };
    for (seat, action) in input.actions() {
        let Some((tell, body)) = body_of(*seat) else {
            continue;
        };
        let Some(user) = view.thing(body) else {
            continue;
        };
        let busy = |state: &State, object: Option<ObjectId>| {
            state.skill_uses.contains_key(&seat.0)
                || object.is_some_and(|object| {
                    state
                        .skill_uses
                        .values()
                        .any(|used| used.object == object.0)
                })
        };
        let (kind, index) = match *action {
            Action::Disarm(index) => (UseKind::Disarm, index),
            Action::Recover(index) => (UseKind::Recover, index),
            Action::Mine { object, kit } => {
                let asked = (object, kit);
                begin_lock_mine(view, library, state, out, *seat, user, tell, asked, book);
                continue;
            }
            Action::Bash(object) => {
                super::locks::bash(view, state, user, object);
                continue;
            }
            Action::Unlock { object, spike } => {
                let lock = super::locks::lock_of(view, object);
                if busy(state, lock.map(|(lock, _)| lock.id)) {
                    refuse(out, tell);
                } else if let Some(used) =
                    super::locks::begin(view, library, state, out, user, tell, object, spike, book)
                {
                    state.skill_uses.insert(seat.0, used);
                }
                continue;
            }
            _ => continue,
        };
        let target = view
            .things
            .iter()
            .find(|thing| thing.index == Some(index) && armed(thing));
        let Some(target) = target.filter(|target| {
            target.trap & trap::PARTY_SEES != 0
                && target
                    .facts
                    .as_ref()
                    .and_then(|facts| facts.trap.as_ref())
                    .is_some_and(|trap| trap.disarmable)
        }) else {
            refuse(out, tell);
            continue;
        };
        if busy(state, Some(target.id))
            || total(library, user, skills::DEMOLITIONS).is_none()
            || (kind == UseKind::Disarm && !disarmable(view, state, target, book))
        {
            refuse(out, tell);
            continue;
        }
        if across(middle(target), user.position) > book.traps.disarm.reach_m {
            out.notices.push((Some(tell), Notice::OutOfReach));
            continue;
        }
        let disarm_ms = book.traps.disarm.ms;
        state.skill_uses.insert(
            seat.0,
            SkillUse {
                kind,
                by: body.0,
                object: target.id.0,
                tool: None,
                from: user.position,
                until: view.now_ms + disarm_ms,
            },
        );
        let animation = match kind {
            UseKind::Recover => crate::traps::animations::RECOVER,
            _ => crate::traps::animations::DISARM,
        };
        act(out, user, Some(middle(target)), animation, disarm_ms);
    }
    let mut goods = false;
    let uses: Vec<(u8, SkillUse)> = state
        .skill_uses
        .iter()
        .map(|(seat, used)| (*seat, *used))
        .collect();
    for (seat, used) in uses {
        let user = view.thing(ObjectId(used.by));
        let stays = user.is_some_and(|user| {
            user.hp.is_some_and(|(hp, _)| hp > 0)
                && user.character.is_some_and(|c| !c.downed && !c.attacking)
                && across(user.position, used.from) <= book.interaction.skill_uses.stay_m
        });
        if !stays {
            state.skill_uses.remove(&seat);
            // Broken off: its animation with it.
            out.changes.push(Change::Clear {
                who: ObjectId(used.by),
            });
            continue;
        }
        if view.now_ms < used.until {
            continue;
        }
        state.skill_uses.remove(&seat);
        let tell = body_of(Seat(seat)).map_or(ObjectId(used.by), |(tell, _)| tell);
        match (used.kind, user) {
            (UseKind::Lay, Some(user)) => {
                lay(
                    view,
                    level,
                    library,
                    state,
                    out,
                    rng,
                    (user, tell),
                    used.object,
                    book,
                );
                goods = true;
                continue;
            }
            (UseKind::Unlock, Some(user)) => {
                goods |=
                    super::locks::unlock(view, library, state, out, rng, user, tell, &used, book);
                continue;
            }
            (UseKind::MineDoor, Some(user)) => {
                goods |= mine_door(view, level, library, state, out, user, tell, &used, book);
                continue;
            }
            (UseKind::Lay | UseKind::Unlock | UseKind::MineDoor, None) => continue,
            _ => {}
        }
        let (Some(user), Some(target)) = (user, view.thing(ObjectId(used.object))) else {
            continue;
        };
        let Some(found) = target.facts.as_ref().and_then(|facts| facts.trap.clone()) else {
            continue;
        };
        let (Some(total), Some(character)) =
            (total(library, user, skills::DEMOLITIONS), user.character)
        else {
            continue;
        };
        // Gone this step already: sprung by another, or used by a lower
        // seat.
        if !armed(target) || spent(out, target.id) {
            continue;
        }
        let roll = character
            .in_combat
            .then(|| 1 + rng.below(book.interaction.checks.die) as u8);
        let dc = state
            .traps
            .get(&target.id.0)
            .and_then(|kept| kept.laid)
            .map_or(found.disarm_dc, |laid| laid.disarm_dc);
        let own = own(view, state, target.id);
        let (outcome, skill, shown) = match used.kind {
            UseKind::Recover => (
                crate::traps::recover_with_rules(total, roll, dc, own, book),
                lines::RECOVER_MINE,
                dc.max(1).saturating_add(book.traps.recover.harder),
            ),
            _ => (
                crate::traps::disarm_with_rules(total, roll, dc, own, book),
                lines::DISARM_MINE,
                dc.max(1),
            ),
        };
        out.notices.push((
            Some(tell),
            Notice::Check {
                skill,
                roll,
                total,
                dc: shown,
                success: outcome == Outcome::Done,
            },
        ));
        let sprung = outcome == Outcome::Sprung;
        out.feedback.extend(
            crate::locks::floats_with_rules(
                skill,
                roll,
                shown,
                outcome == Outcome::Done,
                sprung,
                book,
            )
            .map(|words| (user.id, words)),
        );
        if outcome == Outcome::Done {
            crate::script::xp::reward_skill_with_rules(
                library,
                view,
                state,
                out,
                (user.id, crate::script::xp::SkillXp::Mine),
                i16::from(shown),
                book,
            );
        }
        match (outcome, used.kind) {
            (Outcome::Done, UseKind::Recover) => {
                if let Some(row) = view.module.traps.get(usize::from(found.row))
                    && !row.kit.is_empty()
                {
                    let pack = state.pack_of(user.id.0);
                    state.make_item(library.items(), &row.kit, pack, 1, None);
                    goods = true;
                }
                gone(out, target.id);
            }
            (Outcome::Done, _) => disarmed(view, state, out, target.id, user.id),
            (Outcome::Sprung, _) => spring(
                (view, library.items()),
                state,
                out,
                target,
                user,
                true,
                book,
            ),
            (Outcome::Failed, _) => {}
        }
    }
    goods
}
