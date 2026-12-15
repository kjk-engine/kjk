//! Creatures' minds each step (I27; `combat::ai` has the state and the
//! rules), in id order, on the authority and in replays, and a guest's
//! party member's while a script or a conversation moves it (`Mind::steered`,
//! which the snapshot carries); prediction repeats the last command of each
//! creature and of each steered party member.
//!
//! **Observe**, on its look ticks (every `LOOK_EVERY_MS`, each creature
//! at its own moment): the nearest hostile character it can see, or the
//! one it has (its script's attack first: `ActionAttack`, I22 C14) while
//! that one lives, stays hostile (a script's need not be), within the
//! fight's reach (`ranges.2da` PartyCombat; a script's however far) and in
//! sight; where
//! it last saw it. In a level the games' scripts run, no mind picks a foe
//! itself: only its script's, or the one it is fighting while the fight
//! lasts. **Choose** its task (`ai::Task`).
//! **Route** with its `Walker` over the navigation mesh, through doors it
//! can open. **Act**: the command for this step, as a player's hands
//! would send it, with its script's non-generic talents. A companion chooses
//! its own powers, grenades and feats on a look tick (`combat::choose`), and
//! an enemy on a generic combat script chooses its own powers, items,
//! grenades and feats in the same way. On a stage without scripts every
//! creature chooses its own powers, items and grenades. A blade wielder
//! paced as JA's Jedi (`fight`, `combat::pace`), a gunner as its troopers
//! (`shoot`, `combat::troop`), each deciding on its think ticks and turning
//! at its rate; a blade in a scene that can block holds off in some windows
//! (`GUARD_SHARE`), and one caught in a saber lock hammers attack.
//! In pain, stunned or confused it starts nothing new (JA's pain debounce,
//! C11); confused it has no enemy (a mind trick).

mod choices;
mod perch;

#[cfg(feature = "probes")]
pub(super) use choices::probe_choice;

use std::collections::BTreeMap;

use collision::UNIT;

use super::{
    Avatar, Clock, Fighting, Id, Object, Player, PlayerSheet, Static, door_states, faction_of,
    grapples, held_with_rules, sheet_of,
};
use crate::combat::ai::FeatUse;
use crate::combat::ai::{self, Cast, Mind, Task};
use crate::combat::bar::FeatLine;
use crate::combat::choose;
use crate::combat::items;
use crate::combat::mind;
use crate::combat::pace::{self, Way};
use crate::combat::picks::Picks;
use crate::combat::saber::{Kit, Style};
use crate::combat::sheet::{Delivery, skills};
use crate::combat::specials::{self, Special};
use crate::combat::troop::Troop;
use crate::input::{Command, Seat, buttons};
use crate::math::{self, Vec3};
use crate::motion::MotionState;
use crate::script::actions::Use;
use crate::snapshot::{ObjectState, SimId};
use bevy_ecs::prelude::*;
use script_ncs::vm::ObjectId;

/// Someone a mind may see.
#[derive(Clone, Copy)]
struct Seen {
    id: SimId,
    ps: MotionState,
    faction: u8,
    alive: bool,
    /// A party member that has fallen and lies at 0 hit points
    /// (`Fighter::downed`).
    downed: bool,
    /// Its hit points as a part of its maximum, from 0 to 1.
    health: f32,
    /// It fights as a Boss (`pace::Tier::Boss`).
    boss: bool,
    stunned: bool,
    /// It lies knocked down.
    floored: bool,
    /// Who hit it last, and when (`Fighter::last_attacker`).
    hit_by: Option<(SimId, u64)>,
    /// A Force Scream cannot make it cover its ears now
    /// (`ForceState::deaf`).
    deaf: bool,
    /// The lowest level of the powers it could be dispelled of.
    buff: Option<u8>,
    /// What it has used of what it carries, and the grenade it is about to
    /// throw (`Pack::not_yet_taken`).
    pack: items::Pack,
    /// Its body is a creature model's (`appearance.2da` model type S or
    /// L), which fights with its own strike (`world::strikes`).
    beast: bool,
    droid: bool,
    /// Slow's chain is on it.
    slowed: bool,
    /// Whether an active, unspent energy shield is up on it.
    shielded: bool,
    seat: Option<Seat>,
    /// In the party (a player or a companion), and whom it fights.
    party: bool,
    target: Option<SimId>,
    /// Its Stealth total while in stealth mode, whether it is hidden by
    /// `EnableRendering(FALSE)` / `WillNotRender` or invisible
    /// (`Modifies::Invisibility`), whether it stands still, and its
    /// `appearance.2da` size (what a spot check reads).
    stealth: Option<i16>,
    hidden: bool,
    invisible: bool,
    still: bool,
    size: u8,
    /// Where its model is drawn, if JA does not pose it (`world::body`).
    bulk: Option<crate::module::Bulk>,
    /// Its personal space (metres, `movement::personal_space`).
    space: f32,
    /// Its sheet as what runs on it changes it (a round's roll and damage
    /// are against it).
    sheet: crate::combat::Sheet,
    /// What it holds, and whether its swing is under way (a blade
    /// wielder's mind paces itself by them, `combat::pace`).
    arms: pace::Arms,
    /// The damage types of the weapon it holds (`Weapon::damage_types`),
    /// with the types its properties add to each hit (`Weapon::extras`).
    /// Empty hands deal bludgeoning damage.
    damage: u16,
    swinging: bool,
    /// What a duelling creature reads of its swing and its guard
    /// (`pace::Sight`): a kata or a spin, a stagger or an empty block, a
    /// bounce, a held block, a tired fighter.
    special: bool,
    reeling: bool,
    swing_bounced: bool,
    blocking: bool,
    tired: bool,
    /// Whom its charge, or the wind-up of one, is at.
    charging_at: Option<SimId>,
    /// When it last fired a shot (sim ms; 0: it has not).
    shot_at: u64,
    /// When it last used each kind of use that its side waits for
    /// (`Mind::used_at`).
    used_at: [u64; 5],
    /// Below `grab::HURT_BELOW_PCT` of its health, and free to be grabbed
    /// (standing on the ground, not down, held or in a saber lock): a mind
    /// with bare hands under the Advanced rules grabs it (`grapples`).
    hurt: bool,
    /// Hurt, yet holding a ready blade that parries a grab from in front
    /// (`grapples::blade_ready`). Worked out only for a hurt one.
    parries: bool,
}

impl Seen {
    /// What others aim at of it (`mind::chest_of`).
    fn chest(&self) -> Vec3 {
        mind::chest_of(&self.ps, self.bulk.as_ref())
    }

    fn side(&self) -> crate::module::Side {
        crate::module::Side {
            id: self.id.0,
            faction: self.faction,
            party: self.party,
        }
    }
}

/// What a mind's eyes see through when it looks for foes. The default is
/// no Awareness, no True Seeing and no sight of invisible creatures.
#[derive(Debug, Clone, Copy, Default)]
struct Eyes {
    /// Its Awareness total, read by the spot check against a character in
    /// stealth mode.
    awareness: i16,
    /// Its worn items have True Seeing. It then sees every character in
    /// stealth mode, as the scripts' perception does (`perceiving`).
    true_seeing: bool,
    /// It sees invisible creatures (`Effects::sees_invisible`). True Seeing
    /// on its worn items does this, and so does an `EffectTrueSeeing` or
    /// `EffectSeeInvisible` on it. Only the worn True Seeing also beats
    /// stealth mode.
    sees_invisible: bool,
}

/// Whether a mind picking its own foes (no scripts' perception) spots
/// `entry` from `ps` with `eyes`. It never spots a creature hidden by
/// `EnableRendering(FALSE)` or `WillNotRender`. It spots an invisible
/// creature only when its eyes see invisible creatures. It spots any other
/// creature that is not in stealth mode. It spots a creature in stealth mode
/// when the spot check succeeds, with every roll at its middle
/// (`stealth::Rolls::MEAN`).
fn spots(
    ps: &MotionState,
    eyes: Eyes,
    in_combat: bool,
    entry: &Seen,
    book: &rules::RuleBook,
) -> bool {
    if entry.hidden || (entry.invisible && !eyes.sees_invisible) {
        return false;
    }
    let Some(stealth) = entry.stealth else {
        return true;
    };
    let (still, running) = crate::stealth::pace_with_rules(ps.velocity, book);
    let (sin, cos) = math::sin_cos_deg(ps.view[1]);
    let watcher = crate::stealth::Watcher {
        awareness: eyes.awareness,
        rolls: crate::stealth::Rolls::MEAN,
        in_combat,
        running,
        still,
        npc: true,
        facing: [cos, sin],
        true_seeing: eyes.true_seeing,
    };
    let sneaker = crate::stealth::Sneaker {
        stealth,
        rolls: crate::stealth::Rolls::MEAN,
        still: entry.still,
        player: entry.seat.is_some(),
        size: entry.size,
        silent: false,
    };
    let toward = [
        (entry.ps.origin[0] - ps.origin[0]) * collision::UNIT,
        (entry.ps.origin[1] - ps.origin[1]) * collision::UNIT,
    ];
    crate::stealth::spot_score_with_rules(&watcher, &sneaker, toward, book) > 0
}

/// Whether a mind standing at `ps`, which sees `sight` units far, sees
/// `entry`. The entry must stand within its sight, the mind must have a
/// line of sight from its eye to the entry's chest (`visible`), and the mind
/// must spot the entry (`spots`, with the mind's `eyes` and whether it is
/// `in_combat`). A mind picking its own foes uses this test, and an enemy
/// tactic hook sees only the characters that pass it (`tactic_view`).
fn in_sight(
    (ps, sight): (&MotionState, f32),
    (eyes, in_combat): (Eyes, bool),
    visible: &dyn Fn(Vec3, Vec3) -> bool,
    entry: &Seen,
    book: &rules::RuleBook,
) -> bool {
    math::length(math::sub(entry.ps.origin, ps.origin)) <= sight
        && visible(mind::eye(ps), entry.chest())
        && spots(ps, eyes, in_combat, entry, book)
}

/// What runs on a character that only a chooser reads (`run_chooser`): the
/// power rows of its lasting effects, and a bit of `hooks::status` for each
/// of the engine's own effects on it. `think` lists a character only when
/// something runs on it, and only when a script library is loaded or an
/// enemy tactic hook is registered.
#[derive(Clone, Copy)]
struct OnIt {
    id: SimId,
    spells: choose::RunningSpells,
    statuses: u16,
}

impl OnIt {
    /// What runs on `fighter` at `now`, if anything does.
    fn of(id: SimId, fighter: &crate::combat::Fighter, now: u64) -> Option<OnIt> {
        use crate::hooks::status;
        let (force, effects) = (&fighter.force, &fighter.effects);
        let statuses = [
            (effects.valor(now) > 0, status::VALOR),
            (effects.resisting(now) > 0, status::RESIST),
            (effects.slow(now) > 0, status::SLOWED),
            (force.stunned(now), status::STUNNED),
            (fighter.saber.floored(), status::FLOORED),
            (force.speed_until > now, status::SPEED),
            (force.protect_until > now, status::PROTECT),
            (force.absorb_until > now, status::ABSORB),
        ]
        .into_iter()
        .fold(0, |bits, (on, bit)| if on { bits | bit } else { bits });
        let spells = choose::RunningSpells::of(effects, now);
        (statuses != 0 || !spells.is_empty()).then_some(OnIt {
            id,
            spells,
            statuses,
        })
    }

    /// What runs on the character `id` of `on_them`, which is sorted by ID.
    fn find(on_them: &[OnIt], id: SimId) -> Option<&OnIt> {
        let at = on_them.binary_search_by_key(&id, |on| on.id).ok()?;
        Some(&on_them[at])
    }

    /// The power rows running on the character `id` of `on_them`, none when
    /// `on_them` does not list it.
    fn spells(on_them: &[OnIt], id: SimId) -> choose::RunningSpells {
        OnIt::find(on_them, id).map_or(choose::RunningSpells::default(), |on| on.spells)
    }
}

/// A test of a character a mind may see.
type Test<'a> = &'a dyn Fn(&Seen) -> bool;

/// A number in [0, 1) from `window`, `id` and `salt`: a mind's dice.
fn pick(window: u64, id: SimId, salt: u64) -> f32 {
    crate::rng::hashed(window, id.0, salt.wrapping_mul(0x94D0_49BB_1331_11EB))
}

/// The think system (see the module documentation).
#[allow(clippy::type_complexity)]
pub(super) fn think(
    clock: Res<Clock>,
    level: Res<Static>,
    scripts: Res<super::scripts::Scripts>,
    (
        mut driven,
        mut item_talents,
        mut feat_talents,
        mut rounds,
        mut swaps,
        mut move_meter,
        mut mod_nav_goals,
        mut facing_goals,
    ): (
        ResMut<super::Driven>,
        ResMut<super::scripts::ItemTalents>,
        ResMut<super::scripts::FeatTalents>,
        ResMut<super::scripts::Rounds>,
        ResMut<super::scripts::WeaponSwaps>,
        ResMut<super::scripts::MoveMeter>,
        ResMut<super::sim_v7::ModNavGoals>,
        ResMut<super::sim_v7::ModFacingGoals>,
    ),
    (talking, world_held, made_walls, rules, rulebook, hooks, modes, inputs, personas): (
        Res<super::Talking>,
        Res<super::scene::Held>,
        Res<super::MadeFaces>,
        Res<super::Rules>,
        Res<super::RuleBookRes>,
        Res<crate::hooks::Hooks>,
        Res<super::modes::ActiveSimModes>,
        Res<super::Inputs>,
        Res<super::Personas>,
    ),
    (objects, placed, bolts): (
        Query<&Object>,
        Query<(&Id, &super::Placed), Without<Player>>,
        Query<&super::Bolt>,
    ),
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &Player,
        &mut Fighting,
    )>,
) {
    let rulebook = &rulebook.0;
    // An active `[sim]` mod that replaces `"decide.combat_ai"` picks the
    // combat targets and paces the fights (PR 5.1). The minds then pick no
    // target, join no fight and chase no foe, but still walk, follow their
    // leader and carry out their scripts' moves. While a conversation holds
    // the world, the minds pick the targets of its fight again.
    let combat_ai_replaced = modes.combat_ai_replaced_now(world_held.world);
    let scene_held = &*world_held;
    let talks = |id: SimId| scene_held.talks(&talking.0, id);
    // A conversation holding the world (S1) runs every mind of the area on
    // KOTOR's rules (S4).
    let world_held = scene_held.world;
    // A body KOTOR's walker carried on last step (`walk::kotor_step`): its
    // walk never stalls, and it goes round bodies as it bumps into them, not
    // after a stall. A walk move_body steps (no floor on the mesh ahead), or one
    // the walker held still, stalls and gives up as it always has.
    let carried = |ps: &MotionState| {
        ps.flags & crate::motion::motion_flags::CARRIED != 0 && ps.velocity != [0.0; 3]
    };
    // A party member a guest drives thinks only while its script or a
    // conversation moves it (`Mind::steered`); else its seat's commands do.
    let steers = |id: SimId| {
        scripts.state.goals.contains_key(&id.0)
            || scripts.state.intents.contains_key(&id.0)
            || talks(id)
    };
    // What its script queue holds, for the steps that move it
    // (`world::move_actors`), carried by the snapshot to the clients, which
    // run no scripts.
    let state = &scripts.state;
    for (id, avatar, object, _, _, mut fighting) in &mut actors {
        let steered = avatar.is_some() && object.is_some() && steers(id.0);
        let who = id.0.0;
        let moving = state.goals.contains_key(&who) || mod_nav_goals.0.contains_key(&who);
        let actions = state.actions.get(&who);
        let queued = moving
            || state.intents.contains_key(&who)
            || actions.is_some_and(|queue| !queue.is_empty());
        let wandering = actions
            .and_then(|queue| queue.first())
            .is_some_and(|front| {
                matches!(
                    front.action,
                    crate::script::actions::Action::RandomWalk { .. }
                )
            });
        let waits_at_shut = crate::script::actions::walks_to_doors(actions, false);
        let mind = &fighting.0.mind;
        if (
            mind.steered,
            mind.queued,
            mind.moving,
            mind.wandering,
            mind.waits_at_shut,
        ) != (steered, queued, moving, wandering, waits_at_shut)
        {
            let mind = &mut fighting.0.mind;
            (
                mind.steered,
                mind.queued,
                mind.moving,
                mind.wandering,
                mind.waits_at_shut,
            ) = (steered, queued, moving, wandering, waits_at_shut);
        }
    }
    item_talents.0.clear();
    let _ = &mut move_meter;
    feat_talents.0.clear();
    rounds.0.clear();
    swaps.0.clear();
    let has_links = level.0.nav().is_some_and(|nav| !nav.links.is_empty());
    let ground_nav = modes.ground_nav();
    let table = super::move_rates(&level.0);
    let Some(module) = level.0.module.clone() else {
        driven.0.clear();
        if !mod_nav_goals.0.is_empty() {
            let now = clock.time_ms;
            let live_positions: BTreeMap<u32, Vec3> = actors
                .iter()
                .filter(|(.., f)| f.0.alive())
                .map(|(id, .., p, _)| (id.0.0, p.0.origin))
                .collect();
            let mut rows: Vec<_> = actors.iter_mut().collect();
            rows.sort_by_key(|(id, ..)| id.0);
            for (id, avatar, object, sheet, player, mut fighting) in rows {
                let Some(mut entry) = mod_nav_goals.0.get(&id.0.0).copied() else {
                    continue;
                };
                if !fighting.0.alive() {
                    mod_nav_goals.0.remove(&id.0.0);
                    continue;
                }
                if super::ground_nav::cancel_nav_goal_on_manual_input(
                    id.0,
                    avatar,
                    None,
                    &inputs,
                    &mut mod_nav_goals,
                    &mut fighting.0.mind,
                ) {
                    continue;
                }
                if let Some(target_id) = entry.target
                    && let Some(&target_pos) = live_positions.get(&target_id.0)
                {
                    entry.goal.point = target_pos;
                    mod_nav_goals.0.insert(id.0.0, entry);
                }
                let goal = entry.goal;
                let dx = goal.point[0] - player.0.origin[0];
                let dy = goal.point[1] - player.0.origin[1];
                let dist_sq = dx * dx + dy * dy;
                let same_floor =
                    !has_links || crate::walk::on_floor_of(player.0.origin, goal.point, rulebook);
                if dist_sq <= goal.range * goal.range && same_floor {
                    mod_nav_goals.0.remove(&id.0.0);
                    fighting.0.mind.walker = None;
                    let mut stop = if entry.face_target && dist_sq > 1e-6 {
                        face_on_arrival(
                            &player.0,
                            (id.0.0, dx, dy),
                            entry.owner_mod,
                            ground_nav,
                            &mut facing_goals,
                        )
                    } else {
                        Command {
                            angles: player.0.command_angles,
                            ..Command::default()
                        }
                    };
                    stop.forward = 0;
                    stop.right = 0;
                    fighting.0.last_command = stop;
                    if avatar.is_some() && entry.face_target && dist_sq > 1e-6 {
                        driven.0.push(id.0);
                    }
                    continue;
                }
                if has_links {
                    let actor_sheet = super::sheet_of(sheet, object);
                    let own_body = object
                        .and_then(|object| object.facts.as_ref())
                        .and_then(|facts| facts.body.as_ref());
                    let appearance = own_body.map(|body| body.appearance).or_else(|| {
                        avatar
                            .and_then(|avatar| crate::persona::of(&personas.0, avatar.0))
                            .map(|persona| persona.appearance)
                    });
                    let rates = crate::walk::rates(
                        own_body,
                        avatar.is_some() || object.is_none(),
                        None,
                        table,
                    );
                    let is_legless =
                        appearance.is_some_and(|app| super::legless(&level.0, app, rulebook));
                    let walk_only = fighting.0.effects.worn_traits
                        & crate::combat::gear::traits::WALK_ONLY
                        != 0;
                    let stealth_walk = fighting.0.covert.stealth
                        && !actor_sheet
                            .feats
                            .has(crate::combat::sheet::feats::STEALTH_RUN);
                    let (caps, eff_run_mps) = super::ground_nav::actor_link_caps(
                        rates,
                        &fighting.0,
                        &player.0,
                        is_legless,
                        walk_only,
                        stealth_walk,
                        fighting.0.mind.wandering,
                        ground_nav,
                        now,
                        rulebook,
                    );
                    let open_doors = |_: u32| crate::snapshot::ObjectState::default();
                    let ways =
                        crate::walk::WithLinks::new(&open_doors, caps, ground_nav, eff_run_mps);
                    fighting.0.mind.moving = true;
                    let cmd = scripted_walk(
                        &mut fighting.0.mind,
                        &level.0,
                        &player.0,
                        &goal,
                        now,
                        &ways,
                        id.0,
                        &[],
                        rulebook,
                    );
                    fighting.0.last_command = cmd;
                    if avatar.is_some() {
                        driven.0.push(id.0);
                    }
                    continue;
                }
                let yaw = math::atan2_deg(dy, dx);
                let mut cmd = mind::looking(&player.0, 0.0, yaw);
                cmd.forward = if goal.run { 127 } else { 64 };
                if !goal.run {
                    cmd.buttons |= buttons::WALKING;
                }
                fighting.0.last_command = cmd;
                if avatar.is_some() {
                    driven.0.push(id.0);
                }
            }
        }
        return;
    };
    let now = clock.time_ms;
    let walkers_push = super::movement::pushes_aside(&module);
    let mut avoid_raw: Vec<(SimId, Vec3, f32, bool, Option<crate::module::Side>)> = actors
        .iter()
        .filter(|(.., fighting)| fighting.0.alive())
        .map(|(id, avatar, object, sheet, player, fighting)| {
            let fighter = &fighting.0;
            let active_yield = fighter.mind.yield_step.filter(|ys| now < ys.until_ms);
            let still = fighter.mind.walker.is_none()
                && active_yield.is_none()
                && player.0.velocity == [0.0; 3];
            let idle = avatar.is_none()
                && object.is_some()
                && !super::in_party(avatar, fighter)
                && fighter.mind.walker.is_none()
                && active_yield.is_none()
                && fighter.mind.task == Task::Idle
                && !fighter.acting.is_some_and(|a| a.playing(now))
                && fighter.combat_until <= now
                && !fighter.mind.queued
                && talking
                    .0
                    .holding(script_ncs::vm::ObjectId(id.0.0))
                    .is_none()
                && !object
                    .and_then(|o| o.facts.as_ref()?.body)
                    .is_some_and(|b| b.immobile());
            let idle_side = idle.then(|| {
                let s = sheet_of(sheet, object);
                crate::module::Side {
                    id: id.0.0,
                    faction: faction_of(fighter, &s),
                    party: super::in_party(avatar, fighter),
                }
            });
            (
                id.0,
                player.0.origin,
                super::movement::personal_space(object),
                still,
                idle_side,
            )
        })
        .collect();
    avoid_raw.sort_by_key(|(id, ..)| *id);
    let states = door_states(&level.0, &objects);
    let doors: BTreeMap<u32, ObjectState> = objects
        .iter()
        .map(|object| (object.index, object.state))
        .collect();
    let door_state = |index: u32| doors.get(&index).copied().unwrap_or(ObjectState::GONE);
    // While the world is held the party opens no door (S4): its walks route
    // round a closed one, or nowhere, and give up.
    let shut_state = |index: u32| crate::walk::opening_none(door_state(index));
    let party_doors: &dyn Fn(u32) -> ObjectState =
        if world_held { &shut_state } else { &door_state };
    // Their routes keep off the placeables play made (`walk::MadeWalls`),
    // as the navigation mesh, baked before, does not know them.
    let walled = &made_walls.0;
    let party_ways = crate::walk::Walled {
        doors: party_doors,
        walled,
    };
    let door_ways = crate::walk::Walled {
        doors: &door_state,
        walled,
    };
    // What runs on each of them, which a chooser reads only for its target
    // and for an enemy tactic hook's view (`OnIt`). With no script library
    // no power is cast by its script alone (`choose::repeats`), so without
    // a library and a tactic hook nothing is read.
    let reads_effects = level.0.scripts().is_some() || !hooks.tactic.is_empty();
    let mut on_them: Vec<OnIt> = Vec::new();
    // Everyone as they stand before this step, by id.
    let mut seen: Vec<Seen> = actors
        .iter()
        .map(|(id, avatar, object, sheet, player, fighting)| {
            if reads_effects && let Some(on) = OnIt::of(id.0, &fighting.0, now) {
                on_them.push(on);
            }
            let sheet = sheet_of(sheet, object);
            let now_sheet =
                crate::combat::effects::sheet_now_with_rules(sheet, &fighting.0, now, rulebook);
            let swing = fighting.0.saber.current_move;
            let party = super::in_party(avatar, &fighting.0);
            let in_hand = held_with_rules(&sheet, &fighting.0, rulebook);
            let tag = object
                .and_then(|object| object.facts.as_ref())
                .map_or("", |facts| facts.tag.as_str());
            let hurt_below = rulebook.duel.grab.hurt_below_pct;
            let hurt = grapples::health_vs(&fighting.0, &sheet, hurt_below).is_lt()
                && player.0.ground.is_some()
                && !fighting.0.saber.floored()
                && fighting.0.grapple.is_none()
                && fighting.0.saber.lock.is_none();
            Seen {
                id: id.0,
                ps: player.0,
                faction: faction_of(&fighting.0, &sheet),
                alive: fighting.0.alive(),
                downed: fighting.0.downed(),
                health: choices::health(&fighting.0, &sheet),
                boss: pace::found_tier(
                    matches!(in_hand.delivery, Delivery::Saber(_)),
                    sheet.powers.rows().count(),
                    (tag, party),
                    fighting.0.mind.pace.forced,
                ) == pace::Tier::Boss,
                stunned: fighting.0.force.stunned(now),
                floored: fighting.0.saber.floored(),
                hit_by: fighting.0.last_attacker,
                deaf: fighting.0.force.deaf_with_rules(now, rulebook),
                buff: crate::combat::effects::weakest_buff(&fighting.0, now),
                shielded: fighting
                    .0
                    .pack
                    .shield
                    .is_some_and(|shield| shield.until > now && !shield.spent()),
                pack: fighting.0.pack,
                slowed: fighting.0.effects.slow(now) > 0,
                droid: sheet.flags & crate::combat::sheet::flags::DROID != 0,
                beast: object
                    .and_then(|object| object.facts.as_ref())
                    .is_some_and(|facts| facts.strike.is_some()),
                bulk: super::object_bulk(object).copied(),
                space: super::movement::personal_space(object),
                seat: avatar.map(|a| a.0),
                party,
                target: fighting.0.target,
                stealth: fighting.0.covert.stealth.then(|| {
                    let tsl = sheet.flags & crate::combat::sheet::flags::TSL != 0;
                    crate::stealth::rank_with_rules(
                        None,
                        &sheet,
                        &now_sheet,
                        skills::STEALTH,
                        tsl,
                        rulebook,
                    )
                    .clamp(i16::MIN as i32, i16::MAX as i32) as i16
                }),
                hidden: fighting.0.hidden,
                invisible: fighting.0.effects.invisible(now).0,
                sheet: now_sheet,
                arms: match in_hand.delivery {
                    Delivery::Saber(_) => pace::Arms::Saber {
                        lit: fighting.0.saber.on,
                    },
                    Delivery::Blaster(_) => pace::Arms::Gun {
                        firing: fighting.0.last_command.buttons & buttons::ATTACK != 0,
                    },
                    _ => pace::Arms::Other,
                },
                damage: (in_hand.extras.iter().flatten())
                    .fold(in_hand.damage_types, |types, extra| {
                        types | choices::type_bit(extra.damage_type)
                    }),
                swinging: swing_under_way(swing),
                special: swing.winds_up(),
                reeling: swing.reeling()
                    || matches!(
                        player.0.torso.anim,
                        crate::motion::Anim::BOTH_PAIN1
                            | crate::motion::Anim::BOTH_PAIN2
                            | crate::motion::Anim::BOTH_PAIN3
                    ),
                swing_bounced: swing.bounce(),
                blocking: fighting.0.saber.duel.block_held,
                tired: fighting.0.saber.duel.tired(),
                charging_at: fighting.0.mind.pace.charging_at(),
                shot_at: fighting.0.shooting.fired_at,
                used_at: fighting.0.mind.used_at,
                hurt,
                parries: hurt
                    && grapples::blade_ready(
                        &fighting.0,
                        &sheet,
                        fighting.0.saber.duel.tired(),
                        now,
                        rulebook,
                    ),
                still: crate::stealth::pace_with_rules(player.0.velocity, rulebook).0,
                size: object
                    .and_then(|object| object.facts.as_ref())
                    .and_then(|facts| facts.body)
                    .map_or(3, |body| body.size),
            }
        })
        .collect();
    seen.sort_by_key(|entry| entry.id);
    on_them.sort_by_key(|on| on.id);
    // The doors and placeables a scene's shot is decided at, where it is
    // aimed: a little above where each stands [verify: the height].
    let object_aims: BTreeMap<SimId, Vec3> = placed
        .iter()
        .filter(|(id, _)| (scripts.state.strikes.iter()).any(|strike| strike.target.0 == id.0.0))
        .map(|(id, placed)| {
            let mut aim = math::scale(placed.0, 1.0 / UNIT);
            aim[2] += rulebook.minds.scenes.object_aim_up_m / UNIT;
            (id.0, aim)
        })
        .collect();
    let visible = |from: Vec3, to: Vec3| level.0.sees(states.as_deref(), from, to);
    // Where the games' scripts run, creatures fight whom they name
    // (`ActionAttack`, KOTOR's AI in `k_ai_master`), as the original engine
    // starts no fight of its own: a scene keeps its creatures idle until it
    // plays (`SW_FLAG_AI_OFF`), and one with no AI scripts never fights.
    // On a stage without scripts (probes, duels) each picks its own.
    let own_choice = level.0.scripts().is_none();
    // The companion leading the party takes the first seat's commands, and
    // that seat's own character, nobody's now, goes with it as a companion
    // does: following the one led and joining its fights (`joins`).
    let lent = super::lent(&scripts.state.party);
    let unmanned = |avatar: Option<&Avatar>| {
        lent.is_some() && avatar.is_some_and(|avatar| avatar.0 == super::LEADER_SEAT)
    };
    let solo = scripts.state.party.solo;
    // A scene plays on those taking part in a conversation under way (a
    // cutscene's camera is on them): a fighter is in one when it or its
    // target is. While the world is held, everyone is (S4). Another seat's
    // own conversation elsewhere holds no one here.
    let in_scene = |id: SimId| scene_held.scene(&talking.0, id);
    // A player a script walks (a move it queued while the player is held in
    // a conversation): its route, walked as a creature's. A companion a
    // guest drives is its mind's while a script steers it (below).
    driven.0.clear();
    let link_caps_for = |id: SimId,
                         avatar: Option<&Avatar>,
                         object: Option<&Object>,
                         sheet: Option<&PlayerSheet>,
                         ps: &MotionState,
                         fighter: &super::Fighter|
     -> (collision::nav::LinkCaps, f32) {
        if !has_links {
            return (
                collision::nav::LinkCaps::NONE,
                collision::jumps::KOTOR_RUN_SPEED_MPS,
            );
        }
        let actor_sheet = super::sheet_of(sheet, object);
        let own_body = object
            .and_then(|object| object.facts.as_ref())
            .and_then(|facts| facts.body.as_ref());
        let appearance = own_body.map(|body| body.appearance).or_else(|| {
            avatar
                .and_then(|avatar| crate::persona::of(&personas.0, avatar.0))
                .map(|persona| persona.appearance)
        });
        let disguise = fighter
            .effects
            .disguise(now)
            .or(actor_sheet.gear.disguise)
            .and_then(|app| super::disguise_rates(&level.0, app, fighter.covert.stealth));
        let rates = if disguise.is_some() {
            disguise
        } else {
            let drive_walk = appearance
                .filter(|_| fighter.covert.stealth)
                .and_then(|app| super::drive_walk(&level.0, app));
            let is_player_body = avatar.is_some() || object.is_none() || lent == Some(id);
            crate::walk::rates(own_body, is_player_body, drive_walk, table)
        };
        let is_legless = appearance.is_some_and(|app| super::legless(&level.0, app, rulebook));
        let walk_only = fighter.effects.worn_traits & crate::combat::gear::traits::WALK_ONLY != 0;
        let stealth_walk = fighter.covert.stealth
            && !actor_sheet
                .feats
                .has(crate::combat::sheet::feats::STEALTH_RUN);
        super::ground_nav::actor_link_caps(
            rates,
            fighter,
            ps,
            is_legless,
            walk_only,
            stealth_walk,
            fighter.mind.wandering,
            ground_nav,
            now,
            rulebook,
        )
    };
    let mut players: Vec<_> = actors
        .iter_mut()
        .filter(|(_, avatar, object, ..)| {
            avatar.is_some() && object.is_none() && !unmanned(*avatar)
        })
        .collect();
    players.sort_by_key(|(id, ..)| id.0);
    for (id, avatar, object, sheet, player, mut fighting) in players {
        // Back in its player's hands: what it was doing unmanned is over.
        if fighting.0.mind.task != Task::Idle {
            fighting.0.mind.task = Task::Idle;
            fighting.0.target = None;
        }
        let held_still = immobilized(&fighting.0, &player.0, now);
        let script_goal = scripts.state.goals.get(&id.0.0).copied();
        let mod_goal = if script_goal.is_none()
            && let Some(mut entry) = mod_nav_goals.0.get(&id.0.0).copied()
        {
            if super::ground_nav::cancel_nav_goal_on_manual_input(
                id.0,
                avatar,
                lent,
                &inputs,
                &mut mod_nav_goals,
                &mut fighting.0.mind,
            ) {
                None
            } else {
                if let Some(target_id) = entry.target
                    && let Some(target_seen) = seen.iter().find(|s| s.id == target_id && s.alive)
                {
                    entry.goal.point = target_seen.ps.origin;
                    mod_nav_goals.0.insert(id.0.0, entry);
                }
                let goal = entry.goal;
                let dx = goal.point[0] - player.0.origin[0];
                let dy = goal.point[1] - player.0.origin[1];
                let dist_sq = dx * dx + dy * dy;
                let same_floor =
                    !has_links || crate::walk::on_floor_of(player.0.origin, goal.point, rulebook);
                if dist_sq <= goal.range * goal.range && same_floor {
                    mod_nav_goals.0.remove(&id.0.0);
                    if entry.face_target && dist_sq > 1e-6 {
                        fighting.0.last_command = face_on_arrival(
                            &player.0,
                            (id.0.0, dx, dy),
                            entry.owner_mod,
                            ground_nav,
                            &mut facing_goals,
                        );
                        driven.0.push(id.0);
                    }
                    None
                } else {
                    Some(goal)
                }
            }
        } else {
            None
        };
        let (link_caps, eff_run_mps) =
            link_caps_for(id.0, avatar, object, sheet, &player.0, &fighting.0);
        let mind = &mut fighting.0.mind;
        let Some(goal) = script_goal.or(mod_goal) else {
            mind.walker = None;
            continue;
        };
        if let Some(walker) = mind.walker.as_mut().filter(|_| carried(&player.0)) {
            walker.keep_headway(now, &player.0);
        }
        if let Some(walker) = mind.walker.as_mut().filter(|_| held_still) {
            walker.pause_stall(now);
        }
        let waits =
            crate::script::actions::walks_to_doors(scripts.state.actions.get(&id.0.0), false);
        let through_shut = crate::walk::ThroughShut(&party_ways, waits);
        let ways = crate::walk::WithLinks::new(&through_shut, link_caps, ground_nav, eff_run_mps);
        let player_avoid: Vec<crate::walk::AvoidBody> = avoid_raw
            .iter()
            .map(|&(who, at, space, still, _)| crate::walk::AvoidBody {
                who,
                at,
                space,
                still_unpushable: still,
            })
            .collect();
        let command = scripted_walk(
            mind,
            &level.0,
            &player.0,
            &goal,
            now,
            &ways,
            id.0,
            &player_avoid,
            rulebook,
        );
        fighting.0.last_command = command;
        driven.0.push(id.0);
    }
    // Manned companion avatars (`avatar.is_some() && object.is_some()` and not
    // cutscene-steered, e.g. a co-op guest playing a companion) also steer along
    // active `[sim]` mod navigation goals (`ModNavGoals`), cancelling on manual
    // movement input symmetrically with Seat 0's own character above.
    if !mod_nav_goals.0.is_empty() {
        let mut manned_companions: Vec<_> = actors
            .iter_mut()
            .filter(|(id, avatar, object, _, _, fighting)| {
                avatar.is_some()
                    && object.is_some()
                    && !fighting.0.mind.steered
                    && !unmanned(*avatar)
                    && mod_nav_goals.0.contains_key(&id.0.0)
            })
            .collect();
        manned_companions.sort_by_key(|(id, ..)| id.0);
        for (id, avatar, object, sheet, player, mut fighting) in manned_companions {
            if !fighting.0.alive() {
                mod_nav_goals.0.remove(&id.0.0);
                continue;
            }
            if super::ground_nav::cancel_nav_goal_on_manual_input(
                id.0,
                avatar,
                lent,
                &inputs,
                &mut mod_nav_goals,
                &mut fighting.0.mind,
            ) {
                continue;
            }
            let Some(mut entry) = mod_nav_goals.0.get(&id.0.0).copied() else {
                continue;
            };
            if let Some(target_id) = entry.target
                && let Some(target_seen) = seen.iter().find(|s| s.id == target_id && s.alive)
            {
                entry.goal.point = target_seen.ps.origin;
                mod_nav_goals.0.insert(id.0.0, entry);
            }
            let goal = entry.goal;
            let dx = goal.point[0] - player.0.origin[0];
            let dy = goal.point[1] - player.0.origin[1];
            let dist_sq = dx * dx + dy * dy;
            let same_floor =
                !has_links || crate::walk::on_floor_of(player.0.origin, goal.point, rulebook);
            if dist_sq <= goal.range * goal.range && same_floor {
                mod_nav_goals.0.remove(&id.0.0);
                fighting.0.mind.walker = None;
                if entry.face_target && dist_sq > 1e-6 {
                    fighting.0.last_command = face_on_arrival(
                        &player.0,
                        (id.0.0, dx, dy),
                        entry.owner_mod,
                        ground_nav,
                        &mut facing_goals,
                    );
                    driven.0.push(id.0);
                }
                continue;
            }
            let held_still = immobilized(&fighting.0, &player.0, now);
            let (link_caps, eff_run_mps) =
                link_caps_for(id.0, avatar, object, sheet, &player.0, &fighting.0);
            let mind = &mut fighting.0.mind;
            if let Some(walker) = mind.walker.as_mut().filter(|_| carried(&player.0)) {
                walker.keep_headway(now, &player.0);
            }
            if let Some(walker) = mind.walker.as_mut().filter(|_| held_still) {
                walker.pause_stall(now);
            }
            let waits =
                crate::script::actions::walks_to_doors(scripts.state.actions.get(&id.0.0), false);
            let through_shut = crate::walk::ThroughShut(&party_ways, waits);
            let ways =
                crate::walk::WithLinks::new(&through_shut, link_caps, ground_nav, eff_run_mps);
            let companion_avoid: Vec<crate::walk::AvoidBody> = avoid_raw
                .iter()
                .map(|&(who, at, space, still, _)| crate::walk::AvoidBody {
                    who,
                    at,
                    space,
                    still_unpushable: still,
                })
                .collect();
            let command = scripted_walk(
                mind,
                &level.0,
                &player.0,
                &goal,
                now,
                &ways,
                id.0,
                &companion_avoid,
                rulebook,
            );
            fighting.0.last_command = command;
            driven.0.push(id.0);
        }
    }
    // The companion leading, a script walking it, goes by its mind's walk
    // (below), not by its player's keys, as the first seat's own character
    // does above. Its keys move nothing during its own conversation. With
    // one seat that conversation holds the world, and KOTOR's walker carried
    // it anyway. With two it holds no one else, so the walk was never made:
    // the companion stayed where it stood while Taris's Matrik ran out of
    // his apartment before it blew (`k_ptar_matrik30x`), and the rubble
    // shut it in.
    if let Some(body) = lent.filter(|body| {
        scripts.state.goals.contains_key(&body.0)
            || (mod_nav_goals.0.contains_key(&body.0)
                && !super::ground_nav::seat_has_manual_movement(&inputs, super::LEADER_SEAT))
    }) {
        driven.0.push(body);
    }
    // A companion a guest drives (`Seat(1+)`) following a scripted move goal
    // also enters `driven`, symmetrically with Seat 0's PC and `lent`, so its
    // walk runs on KOTOR's walker (`kotor_step`) with walkmesh sliding and
    // crowd pass-through even when a non-cutscene conversation holds no other
    // seats (e.g. a guest initiating Taris Undercity's gate dialogue
    // `tar04_outwom043` / `k_ptar_opengate`). Seat 0's own/switched body is
    // intentionally excluded so single-player switched-character sequences
    // keep their existing behaviour.
    for (id, avatar, object, _, _, fighting) in &actors {
        if let Some(seat) = avatar.filter(|seat| seat.0 != super::LEADER_SEAT)
            && object.is_some()
            && fighting.0.mind.steered
            && (scripts.state.goals.contains_key(&id.0.0)
                || (mod_nav_goals.0.contains_key(&id.0.0)
                    && !super::ground_nav::seat_has_manual_movement(&inputs, seat.0)))
            && !driven.0.contains(&id.0)
        {
            driven.0.push(id.0);
        }
    }
    let mut minds: Vec<_> = actors
        .iter_mut()
        .filter(|(_, avatar, .., fighting)| {
            avatar.is_none() || fighting.0.mind.steered || unmanned(*avatar)
        })
        .collect();
    minds.sort_by_key(|(id, ..)| id.0);
    // The grenades the minds queue this step, by thrower and row. `seen`
    // was taken before the step, so a companion that looks later in the
    // same step counts these as about to be thrown too.
    let mut thrown_now: Vec<(SimId, u16)> = Vec::new();
    // The kinds of use that the minds choose this step, by user. `seen` was
    // taken before the step, so an ally that looks later in the same step
    // waits for these too (`choose::side_allows`).
    let mut used_now: Vec<(SimId, choose::SideKind)> = Vec::new();
    for (id, avatar, object, sheet, player, mut fighting) in minds {
        let fighter = &mut fighting.0;
        // KOTOR's companions are knocked out, not killed: a party member at
        // 0 HP is downed and gets up when the fight is over (`falls`).
        if !fighter.alive() {
            mark_charge(fighter, id.0, now, None, rulebook);
            continue;
        }
        let ps = &player.0;
        // Idle, it keeps its heading and looks level again, not down at a
        // target that is gone (JA's navigator levels a walking mind's pitch,
        // its troopers' and Jedi's minds do once they stop aiming; standing
        // idle [verify]).
        let mut idle = Command {
            angles: ps.command_angles,
            ..Command::default()
        };
        idle.angles[0] = mind::looking(ps, 0.0, 0.0).angles[0];
        if fighter.force.confused_until > now {
            fighter.target = None;
        }
        // In a grapple finisher, holding or held, it starts nothing new
        // either: no shot, no talent and no change of weapons.
        if fighter.pain_until > now
            || fighter.force.stunned(now)
            || fighter.force.confused_until > now
            || fighter.grapple.is_some()
        {
            if let Some(walker) = fighter.mind.walker.as_mut() {
                walker.pause_stall(now);
            }
            mark_charge(fighter, id.0, now, None, rulebook);
            fighter.last_command = idle;
            continue;
        }
        let me = sheet_of(sheet, object);
        let mine = faction_of(fighter, &me);
        let me_now = crate::combat::effects::sheet_now_with_rules(me, fighter, now, rulebook);
        // What its powers cost it where it stands (hundredths; TSL's
        // adjustments, `ModuleData::power_cost`).
        let party = super::in_party(avatar, fighter);
        let place = crate::math::scale(ps.origin, collision::UNIT);
        let library = level.0.scripts().map(|library| &**library);
        let shapes = crate::combat::force::Shapes::of(library);
        let cost = |row: u16| {
            module
                .power_cost_with_rules(row, &me_now, party, place, shapes, rulebook)
                .map(|cost| cost * 100)
        };
        // The powers only their impact scripts cast (`force::scripted`).
        let scripted_row = |row: u16| {
            library
                .filter(|library| crate::combat::force::scripted(Some(library), row))
                .map(|library| library.spell(row))
        };
        let awareness = crate::stealth::total(
            level.0.scripts().map(|library| &**library),
            &me,
            &me_now,
            skills::AWARENESS,
        )
        .unwrap_or(0);
        let true_seeing = me_now.gear.has(crate::combat::gear::traits::TRUE_SEEING);
        let eyes = Eyes {
            awareness,
            true_seeing,
            sees_invisible: true_seeing || fighter.effects.sees_invisible(now),
        };
        // Bare hands punch and a stun baton swings, closer in, and a beast
        // strikes within its own reach (`strikes`): each walks up and stands
        // there attacking, as KOTOR's creatures do, not stepping about as a
        // swing's keys would.
        let facts = object.and_then(|object| object.facts.as_ref());
        let space = facts.map_or(0.0, |facts| facts.personal_space);
        // Its personal space as bodies keep it (`scene_stop`).
        let kept_space = super::movement::personal_space(object);
        let unarmed = held_with_rules(&me, fighter, rulebook).delivery == Delivery::Unarmed;
        // A stun baton closes in to punching distance as bare hands do.
        // Only bare hands can start a grab.
        let closes_in = matches!(
            held_with_rules(&me, fighter, rulebook).delivery,
            Delivery::Unarmed | Delivery::Baton
        );
        // It can start a grab now: Stamina enough (under Advanced rules), its weapon timer out.
        let grab_ready = (!rules.0.block_points()
            || crate::combat::saber::duel::meter::can_grab_with_rules(
                i32::from(fighter.saber.duel.points),
                rulebook,
            ))
            && fighter.weapon_wait_ms <= 0;
        let close = match facts.and_then(|facts| facts.strike) {
            _ if !closes_in => mind::Attack::Swing,
            Some(strike) => mind::Attack::Blow(super::strikes::strike_reach_with_rules(
                &strike, space, rulebook,
            )),
            None => mind::Attack::Blow(super::strikes::punch_reach_with_rules(space, rulebook)),
        };
        let eye = mind::eye(ps);
        let distance = |other: &MotionState| math::length(math::sub(other.origin, ps.origin));
        let standing = module.repute.with(&scripts.state.reputation);
        let me_side = crate::module::Side {
            id: id.0.0,
            faction: mine,
            party: super::in_party(avatar, fighter),
        };
        let hostile = |entry: &Seen| {
            entry.alive
                && crate::module::relation(Some(standing), me_side, entry.side())
                    == crate::combat::Relation::Hostile
        };
        // How far it spots a foe (its `PerceptionRange`'s sight) and how far
        // a fight it is in reaches (`ranges.2da` PartyCombat), units.
        let sight = facts
            .and_then(|facts| facts.senses)
            .map_or(mind::SIGHT, |senses| senses.sight / UNIT);
        let reach = module.ranges.party_combat_m / UNIT;
        // Observe.
        let looking = (now + u64::from(id.0.0) * 37) % rulebook.minds.looking.look_every_ms
            < u64::from(clock.msec);
        // A script's attack (C14: `ActionAttack`) names the one it keeps
        // while it lives, however far (KOTOR's attack walks to its target),
        // hostile or not: both games' script attack asks no standing, nor
        // does the attack as it runs (Taris's Undercity, `k_ptar_repsoldie`:
        // the rakghouls set on the cured soldier stood idle where a mod's
        // factions left him no enemy of theirs; his death never came, and
        // the conversation it resumes held the player for good). Never
        // itself, and a talent's target only while hostile: a talent used
        // on oneself or an ally is no attack (Korriban's Uthar, buffing
        // himself as the exam's fight began, fought himself). Else the one
        // it had while it stays hostile, within the fight's reach.
        let intent = scripts.state.intents.get(&id.0.0);
        // A party member nobody plays, out of a scene and not moved by a
        // script, joins a fight the party is in when its script names no
        // foe: KOTOR's AI scripts answer only the moments they are told of,
        // and a foe seen before the fight began is told of no more. It
        // starts no fight of its own.
        let follows = fighter.mind.leader.is_some() || unmanned(avatar);
        let joins = follows
            && !solo
            && !world_held
            && !in_scene(id.0)
            && !scripts.state.goals.contains_key(&id.0.0);
        // In the party's fight: it aims at one of the party, or one of them
        // at it.
        let in_fight = |entry: &Seen| {
            let party = |aim: SimId| {
                seen.binary_search_by_key(&aim, |other| other.id)
                    .is_ok_and(|at| seen[at].party)
            };
            entry.target.is_some_and(party)
                || seen
                    .iter()
                    .any(|other| other.party && other.target == Some(entry.id))
        };
        // A scripted one keeps whom it fought only while the fight goes on.
        let kept = fighter
            .target
            .filter(|_| own_choice || joins || fighter.combat_until > now);
        let known = intent
            .map(|intent| SimId(intent.target.0))
            .or(kept)
            .and_then(|target| seen.binary_search_by_key(&target, |entry| entry.id).ok())
            .map(|at| &seen[at])
            .filter(|entry| match intent {
                Some(intent) if intent.talent.is_none() => entry.alive && entry.id != id.0,
                Some(_) => hostile(entry),
                None => {
                    hostile(entry)
                        && !entry.hidden
                        && (!entry.invisible || eyes.sees_invisible)
                        && distance(&entry.ps) <= reach
                }
            });
        // Whether it sees a character, as it picks its own foes and as an
        // enemy tactic hook's view lists them (`in_sight`).
        let sees = |entry: &Seen, in_combat: bool| {
            in_sight((ps, sight), (eyes, in_combat), &visible, entry, rulebook)
        };
        // A script's attack keeps its target out of sight too, walking to
        // it, as KOTOR's attack does (reone's follows it until in range): a
        // Star Forge freezer told to attack lost the player behind a
        // railing, stood idle, and the door it held stayed shut.
        let target = match known {
            _ if combat_ai_replaced => None,
            Some(entry)
                if !looking
                    || intent.is_some()
                    || fighter.mind.pace.off_floor_since != 0
                    || visible(eye, entry.chest()) =>
            {
                Some(*entry)
            }
            _ if looking && own_choice => seen
                .iter()
                .filter(|entry| hostile(entry) && sees(entry, fighter.combat_until > now))
                .min_by(|a, b| distance(&a.ps).total_cmp(&distance(&b.ps)))
                .copied(),
            _ if looking && joins && intent.is_none() => seen
                .iter()
                .filter(|entry| hostile(entry) && in_fight(entry))
                .filter(|entry| sees(entry, fighter.combat_until > now))
                .min_by(|a, b| distance(&a.ps).total_cmp(&distance(&b.ps)))
                .copied(),
            _ => None,
        };
        // A foe newly spotted, with no fight under way (none hit it or
        // was attacked by it lately, `combat_until`): it takes a moment to
        // act, by its Awareness. A hit, or seeing its foe again after a
        // moment out of sight, gives no such moment.
        let spotted = fighter.target.is_none() && fighter.combat_until <= now;
        if !combat_ai_replaced {
            fighter.target = target.map(|entry| entry.id);
        }
        let in_party = super::in_party(avatar, fighter);
        let opens_held = avatar.is_none_or(|a| a.0 != super::LEADER_SEAT)
            && crate::script::actions::walks_to_doors(scripts.state.actions.get(&id.0.0), true);
        // The doors as this mind's walks may meet them: a party member's
        // shut while the world is held (S4), unless a companion is following
        // a scripted `ActionMoveToObject` or `ActionOpenDoor`.
        let opening: &dyn crate::walk::Ways = if in_party && !opens_held {
            &party_ways
        } else {
            &door_ways
        };
        let in_hand = held_with_rules(&me, fighter, rulebook);
        let gun_target = rules.0.paced_enemies()
            && target.is_some_and(|entry| matches!(entry.arms, pace::Arms::Gun { .. }));
        // A companion nobody drives or leads (`companion`).
        let leading = lent == Some(id.0);
        let companion = in_party && avatar.is_none() && !leading;
        // A creature its scripts set to attack with its weapon only
        // (`NPC_AISTYLE_MELEE_ATTACK`) chooses nothing, as its own combat
        // script gives it no talent. The Dark Jedi and Jedi staged on the
        // Star Forge are set so. One of them choked its Jedi, which moved
        // the Jedi, and its script then attacked a nearer one who could not
        // die yet, so the scene never went on.
        let attacks_only = scripts.state.party.ai_styles.get(&id.0.0)
            == Some(&crate::script::party::NPC_AISTYLE_MELEE_ATTACK);
        let tag = facts.map_or("", |facts| facts.tag.as_str());
        let kit_now =
            crate::combat::saber::Kit::of_with_styles(&me, rulebook, level.0.style_unlocks());
        // A melee weapon that is not a lightsaber (swords and vibroblades;
        // batons use KOTOR's baton strikes rather than saber pacing), and a
        // second or third rank of a melee feat attack (`pace::elite`).
        let melee_in_hand = in_hand.delivery == Delivery::Melee;
        let second_rank = {
            use crate::combat::sheet::feats;
            [
                &feats::POWER_ATTACK[1..],
                &feats::CRITICAL_STRIKE[1..],
                &feats::FLURRY_RANKS[1..],
            ]
        }
        .into_iter()
        .flatten()
        .any(|row| me.feats.has(*row));
        let cap = crate::combat::saber::duel::standing::cap_with_rules(me.level, rulebook);
        let (_, right, _) = math::angle_vectors([0.0, ps.view[1], 0.0]);
        let mut own = Own {
            id: id.0,
            saber_move: fighter.saber.current_move,
            busy: fighter.weapon_wait_ms > 0,
            pain_until: fighter.pain_until,
            health: fighter.hp as f32 / 100.0,
            ally: in_party,
            duel: rules.0.paced_enemies(),
            points: i32::from(fighter.saber.duel.points),
            tier: pace::lifted_tier(
                pace::found_tier(
                    matches!(in_hand.delivery, Delivery::Saber(_)),
                    me.powers.rows().count(),
                    (tag, in_party),
                    fighter.mind.pace.forced,
                ),
                fighter.mind.pace.forced,
                pace::elite(melee_in_hand, second_rank, tag),
                companion,
            ),
            kata_cost: (fighter.saber.style != Some(crate::combat::saber::Style::Dual)
                || me.max_fp > 0)
                .then(|| {
                    crate::combat::saber::duel::standing::special_cost(
                        i32::from(rulebook.saber_moves.costs.kata),
                        cap,
                    )
                }),
            knows_push: shapes.knows_as(&me.powers, crate::combat::spells::FORCE_POWER_FORCE_PUSH),
            can_jump: !facts.is_some_and(|facts| facts.strike.is_some()),
            has_force: me.max_fp > 0,
            gunner: matches!(in_hand.delivery, Delivery::Blaster(_)),
            push: ai::push_cast_with_rules(&me, fighter, &cost, (now, shapes), rulebook),
            aware: true,
            locked: fighter.saber.lock.is_some(),
            ducked: ps.ducked(),
            ready: fighter.weapon_wait_ms <= 0,
            style: fighter.saber.style,
            lunge_cost: crate::combat::saber::duel::standing::special_cost(
                i32::from(rulebook.saber_moves.costs.forward_back),
                cap,
            ),
            swinging: swing_under_way(fighter.saber.current_move),
            others_charge: target.is_some_and(|entry| {
                seen.iter().any(|other| {
                    other.alive && other.id != id.0 && other.charging_at == Some(entry.id)
                })
            }),
            free: ps.ground.is_some() && !fighter.saber.floored() && fighter.saber.lock.is_none(),
            kicking: crate::motion::anim::is_kick(ps.legs.anim)
                || crate::motion::anim::is_kick(ps.torso.anim),
            deflects: crate::combat::saber::duel::shots::deflects(&kit_now, fighter),
            bolt_incoming: gun_target
                && target.is_some_and(|entry| {
                    pace::bolt_headed_at_with_rules(
                        bolts.iter().map(|bolt| &bolt.0),
                        entry.id,
                        now,
                        ps.origin,
                        rulebook,
                    )
                }),
            aimed_at: gun_target
                && target.is_some_and(|entry| {
                    let (forward, ..) = math::angle_vectors(entry.ps.view);
                    entry.target == Some(id.0)
                        || pace::aimed_at_with_rules(entry.ps.origin, forward, ps.origin, rulebook)
                }),
            veteran: pace::veteran_with_rules(companion, me.level, rulebook),
            restrained: attacks_only || world_held,
            older: fighter.fp,
            pool: kit_now.charged_pool_with_rules(rulebook),
            side_cost: crate::combat::saber::duel::standing::special_cost(
                i32::from(rulebook.saber_moves.costs.side),
                cap,
            ),
            grenade: grenade_near(
                bolts.iter().map(|bolt| &bolt.0),
                id.0,
                ps.origin,
                now,
                rulebook,
            )
            .map(|at| math::dot(right, math::sub(at, ps.origin))),
            running: crate::motion::anim::is_run(ps.legs.anim)
                && math::dot(ps.velocity, ps.velocity)
                    >= rulebook.movement.rolls.from_speed_squared,
            rolling: crate::motion::anim::is_roll(ps.legs.anim)
                || crate::motion::anim::is_cartwheel(ps.legs.anim),
            drawn: fighter.saber.on,
        };
        // When its last round's swing began (sim ms): its next round waits
        // a round on (`begin_round`).
        let swung_at = scripts.state.swung.get(&id.0.0).copied();
        let held_still = immobilized(fighter, ps, now);
        let (link_caps, eff_run_mps) = link_caps_for(id.0, avatar, object, sheet, ps, fighter);
        let mind = &mut fighter.mind;
        // What it did last step, for its leash (`ai::leashed`).
        let was = mind.task;
        // In a scene a script's attack swings at once: KOTOR's round has no
        // moment of awareness.
        let scene = target.is_some_and(|entry| in_scene(id.0) || in_scene(entry.id));
        if spotted && target.is_some() && !scene {
            let awareness = me.skill(skills::AWARENESS).clamp(0, 255) as u8;
            mind.aware_at = now + ai::reaction_ms_with_rules(awareness, rulebook);
        }
        // It starts no charge and no Force Push while it has just spotted its
        // enemy, nor a push while a power of its own waits or is held.
        own.aware = mind.aware_at <= now;
        own.push = own
            .push
            .filter(|_| own.aware && mind.cast_after <= now && mind.hold_until <= now);
        if looking && let Some(entry) = target {
            mind.last_seen = Some((entry.ps.origin, now));
        }
        // A companion that sees no one joins the party's fight: the
        // nearest hostile fighting one of the party, within the fight's reach,
        // is where it goes until it sees it. Not while the world is held (S4).
        let joining = !combat_ai_replaced
            && ((own_choice && mind.leader.is_some()) || joins)
            && target.is_none()
            && looking
            && !world_held;
        let threat = joining
            .then(|| {
                seen.iter()
                    .filter(|entry| hostile(entry) && distance(&entry.ps) <= reach)
                    .filter(|entry| {
                        entry.target.is_some_and(|aim| {
                            seen.binary_search_by_key(&aim, |other| other.id)
                                .is_ok_and(|at| seen[at].party)
                        })
                    })
                    .min_by(|a, b| distance(&a.ps).total_cmp(&distance(&b.ps)))
            })
            .flatten();
        if let Some(entry) = threat {
            mind.last_seen = Some((entry.ps.origin, now));
            if mind.task == Task::Follow || mind.task == Task::Idle {
                mind.task = Task::Chase;
            }
        }
        // Choose.
        // Whom it follows: its seat's body, the companion that seat leads
        // through while it does (`lent`); none for the one led.
        let led = |seat: Seat| lent.filter(|_| seat == super::LEADER_SEAT);
        let leader = mind
            .leader
            .or(unmanned(avatar).then_some(super::LEADER_SEAT))
            .filter(|seat| led(*seat) != Some(id.0))
            .and_then(|seat| {
                seen.iter().find(|entry| match led(seat) {
                    Some(body) => entry.id == body,
                    None => entry.seat == Some(seat),
                })
            })
            .map(|entry| entry.ps);
        let leashed = leader.is_some_and(|leader| {
            ai::leashed_with_rules(was, math::flat_distance(leader.origin, ps.origin), rulebook)
        });
        let chasing = !combat_ai_replaced
            && mind
                .last_seen
                .is_some_and(|(_, when)| now < when + rulebook.combat.timing.combat_ms)
            && matches!(mind.task, Task::Engage | Task::Chase);
        mind.task = match (target, leader) {
            (Some(_), _) if !leashed => Task::Engage,
            _ if chasing && !leashed => Task::Chase,
            (_, Some(_)) => Task::Follow,
            _ => Task::Idle,
        };
        // When a combat AI replacement mod (e.g. Classic RTwP) owns combat and
        // this companion is actively engaged in combat (or has a combat target),
        // hold `Task::Idle` instead of yanking them back to the leader's
        // formation the instant their `ModNavGoals` melee chase stops.
        if combat_ai_replaced
            && mind.task == Task::Follow
            && !leashed
            && (fighter.combat_until > now || fighter.target.is_some())
        {
            mind.task = Task::Idle;
        }
        // While the world is held a companion keeps no formation (S4): it
        // neither follows nor chases, and stands. A script's move still
        // moves it (below).
        if world_held && follows && matches!(mind.task, Task::Follow | Task::Chase) {
            mind.task = Task::Idle;
        }
        if mind.task != Task::Engage {
            mind.pace.forget_perch(now);
        }
        // Nor does anyone run after a foe it lost while the world is held:
        // a scene's creatures fight as its scripts tell them, and stand
        // when their foe is gone (Taris's duel: Gerlon, Deadeye Duncan down
        // and out of the fight, ran up to him).
        if world_held && mind.task == Task::Chase {
            mind.task = Task::Idle;
        }
        // What its script chose outlasts the fight: a throw in a held scene
        // (end_m01aa's thrower, out of combat by `CancelCombat`, charges it
        // still), and a talent its script ordered, its round's until the
        // script clears it (the Star Forge's Malak, `k_psta_malaklght`,
        // channels his lightning).
        let scene_throw = world_held && mind.hold == buttons::GRENADE;
        let ordered = intent.is_some_and(|intent| intent.talent.is_some());
        if mind.task != Task::Engage && mind.hold_until > now && !scene_throw && !ordered {
            mind.hold_until = 0;
            if mind.hold == buttons::GRENADE
                && fighter.pack.charging_from.is_none()
                && fighter.pack.queued.is_some_and(|row| {
                    items::use_of_with_rules(row, rulebook).is_some_and(items::Use::thrown)
                })
            {
                fighter.pack.queued = None;
            }
        }
        // A body standing in its way, gone round: by move_body's walks after a
        // stall; KOTOR's walker goes round as it bumps (`walk::kotor_step`),
        // and never stalls.
        let kotor = carried(ps);
        if let Some(walker) = mind.walker.as_mut().filter(|_| kotor) {
            walker.keep_headway(now, ps);
        }
        if let Some(walker) = mind.walker.as_mut().filter(|_| held_still) {
            walker.pause_stall(now);
        }
        if let Some(walker) = mind
            .walker
            .as_mut()
            .filter(|walker| !kotor && walker.stalls > 0)
        {
            // A player's body is gone round too: the party walks through
            // its other members once stuck (`jams`), but a companion that
            // pressed on into a player bent the player's run aside.
            let bodies: Vec<Vec3> = seen
                .iter()
                .filter(|entry| entry.alive && entry.id != id.0)
                .filter(|entry| {
                    super::keyed_by(entry.seat, entry.id, lent).is_some()
                        || !super::bodies_pass(&level.0, in_party, entry.party)
                })
                .map(|entry| entry.ps.origin)
                .collect();
            walker.around(&level.0, ps, &bodies);
        }
        // A script's move (`script::actions`) or mod nav goal (`SimCmd::SetNavGoal`)
        // when it is not fighting: its mind routes there, walking unless told to run.
        let mod_goal = if mind.task != Task::Engage
            && !scripts.state.goals.contains_key(&id.0.0)
            && let Some(mut entry) = mod_nav_goals.0.get(&id.0.0).copied()
        {
            if super::ground_nav::cancel_nav_goal_on_manual_input(
                id.0,
                avatar,
                lent,
                &inputs,
                &mut mod_nav_goals,
                mind,
            ) {
                None
            } else {
                if let Some(target_id) = entry.target
                    && let Some(target_seen) = seen.iter().find(|s| s.id == target_id && s.alive)
                {
                    entry.goal.point = target_seen.ps.origin;
                    mod_nav_goals.0.insert(id.0.0, entry);
                }
                let goal = entry.goal;
                let dx = goal.point[0] - ps.origin[0];
                let dy = goal.point[1] - ps.origin[1];
                let dist_sq = dx * dx + dy * dy;
                let same_floor =
                    !has_links || crate::walk::on_floor_of(ps.origin, goal.point, rulebook);
                if dist_sq <= goal.range * goal.range && same_floor {
                    mod_nav_goals.0.remove(&id.0.0);
                    if entry.face_target && dist_sq > 1e-6 {
                        fighter.last_command = face_on_arrival(
                            ps,
                            (id.0.0, dx, dy),
                            entry.owner_mod,
                            modes.ground_nav(),
                            &mut facing_goals,
                        );
                    }
                    None
                } else {
                    Some(goal)
                }
            }
        } else {
            None
        };
        let scripted = scripts
            .state
            .goals
            .get(&id.0.0)
            .copied()
            .filter(|_| mind.task != Task::Engage)
            .or(mod_goal);
        // Route and act. A gunner with a passive attack (a scene's) fires
        // only the shots decided for it (`decides`).
        let mut decides = None;
        let mut paced_fight = false;
        let mut out_of_reach = false;
        let mut command = match mind.task {
            _ if let Some(ref goal) = scripted => {
                let waits = crate::script::actions::walks_to_doors(
                    scripts.state.actions.get(&id.0.0),
                    false,
                );
                let through_shut = crate::walk::ThroughShut(opening, waits);
                let ways =
                    crate::walk::WithLinks::new(&through_shut, link_caps, ground_nav, eff_run_mps);
                let leader =
                    avatar.is_some_and(|a| a.0 == super::LEADER_SEAT) || lent == Some(id.0);
                let pusher = walkers_push && !leader && (avatar.is_none() || object.is_some());
                let mind_avoid: Vec<crate::walk::AvoidBody> = avoid_raw
                    .iter()
                    .map(|&(who, at, space, still, idle_side)| {
                        let pushable_body = pusher
                            && idle_side.is_some_and(|their| {
                                crate::module::relation(None, me_side, their)
                                    != super::Relation::Hostile
                            });
                        crate::walk::AvoidBody {
                            who,
                            at,
                            space,
                            still_unpushable: still && !pushable_body,
                        }
                    })
                    .collect();
                #[cfg(feature = "probes")]
                let tracks_move =
                    super::scripts::MoveMeter::active_move(&scripts.state, id.0.0).is_some();
                #[cfg(feature = "probes")]
                if tracks_move {
                    crate::walk::reset_replans();
                }
                let out = scripted_walk(
                    mind,
                    &level.0,
                    ps,
                    goal,
                    now,
                    &ways,
                    id.0,
                    &mind_avoid,
                    rulebook,
                );
                #[cfg(feature = "probes")]
                if tracks_move {
                    move_meter.add_replans(id.0.0, crate::walk::take_replans());
                }
                out
            }
            Task::Engage => {
                let entry = target.expect("engaging a target");
                let weapon = in_hand;
                // A gun's reach in units (none known: as far as it sees).
                let reach = weapon.delivery.ranged().then(|| match weapon.reach_m {
                    0 => f32::MAX,
                    metres => f32::from(metres) / UNIT,
                });
                let kit = Kit::of_with_styles(&me, rulebook, level.0.style_unlocks());
                // A creature model strikes by its own clips (`strikes`).
                let beast = facts.is_some_and(|facts| facts.strike.is_some());
                let passive = intent.is_some_and(|intent| intent.passive);
                // A creature's script attack (`ActionAttack`) on another
                // outside the party runs in KOTOR's combat rounds (reone's
                // `Combat`), as every fight of the original does; the party's
                // fights run on JA's swings (I22). It fights as a scene's
                // fighters do, wherever its camera looks.
                let duel = intent.is_some() && !entry.party && !in_party;
                let guards = kit.blade(0).is_some_and(|blade| kit.defence(blade) > 0);
                // KOTOR's fighting: a scene's, a scripted attack's, a round's.
                let kotor = scene || passive || duel;
                // A blade in hand, out of a scene: JA's Jedi minds' pacing.
                let paced = close == mind::Attack::Swing
                    && reach.is_none()
                    && !kotor
                    && matches!(weapon.delivery, Delivery::Melee | Delivery::Saber(_));
                paced_fight = paced;
                // A target off the walkable floor: it strikes up at it, jumps
                // onto its perch, pushes it off, shoots it or hides.
                let aloft = if kotor {
                    perch::Plan::Floor
                } else {
                    let ranged_set = level.0.scripts().is_some_and(|library| {
                        scripts.state.ranged_in_second_set(library.items(), id.0.0)
                    });
                    let facts = perch::Facts {
                        level: &level.0,
                        weapon: match close {
                            mind::Attack::Blow(reach) => {
                                mind::blow_from_with_rules(reach, rulebook)
                            }
                            _ => pace::tip_with_rules(rulebook),
                        },
                        ranged_set,
                    };
                    perch::plan(
                        (mind, id.0),
                        (ps, &own, &entry),
                        &facts,
                        now,
                        &mut swaps.0,
                        rulebook,
                    )
                };
                out_of_reach = aloft.out_of_reach();
                let moments = (now, clock.msec);
                let ring_ok = |land_m: Vec3| {
                    ring_allows(
                        &level.0,
                        ps.origin,
                        entry.ps.origin,
                        crate::walk::floor_to_origin(land_m),
                    )
                };
                let combat_ways =
                    crate::walk::WithLinks::new(opening, link_caps, ground_nav, eff_run_mps)
                        .with_allow_land(&ring_ok);
                let mut command = match (aloft, reach, weapon.delivery) {
                    (perch::Plan::Jump(spot), ..) => perch::jump(
                        (mind, ps, &entry),
                        spot,
                        moments,
                        (&level.0, &combat_ways),
                        rulebook,
                    ),
                    (perch::Plan::Push(spot), ..) => perch::push(
                        (mind, ps, &own, &entry),
                        spot,
                        (now, clock.msec),
                        (&level.0, &combat_ways),
                        rulebook,
                    ),
                    (perch::Plan::Hide, ..) => perch::hide(
                        (mind, ps, &entry),
                        moments,
                        (&level.0, &combat_ways),
                        &|| hide_spot(&level.0, ps, &entry, &visible, &combat_ways, rulebook),
                        rulebook,
                    ),
                    // A scene's gunner fires its script's shots (below).
                    (_, Some(_), _) if passive => idle,
                    (_, Some(reach), Delivery::Blaster(blaster)) => {
                        let gun = Gun {
                            reach,
                            blaster,
                            pair: me.pistol_pair(),
                            ally: in_party,
                            still: scene,
                        };
                        let others: Vec<Vec3> = seen
                            .iter()
                            .filter(|other| other.alive && other.id != id.0)
                            .map(|other| other.ps.origin)
                            .collect();
                        shoot(
                            mind,
                            id.0,
                            ps,
                            &entry,
                            gun,
                            (now, clock.msec),
                            (&level.0, states.as_deref(), &combat_ways),
                            (&visible, &others),
                            rulebook,
                        )
                    }
                    _ if paced => {
                        let command = fight(
                            mind,
                            id.0,
                            ps,
                            &own,
                            (&entry, aloft),
                            (now, clock.msec),
                            &level.0,
                            &combat_ways,
                            rulebook,
                        );
                        choices::log_told(tag, now, mind.pace.take_told());
                        command
                    }
                    _ => grab_if_hurt(
                        engage(
                            mind,
                            id.0,
                            ps,
                            (&entry, aloft.stand_at()),
                            (
                                close,
                                scene_stop_with_rules(
                                    close,
                                    beast,
                                    kept_space + entry.space,
                                    rulebook,
                                ),
                            ),
                            (now, kotor, world_held),
                            &level.0,
                            &combat_ways,
                            rulebook,
                        ),
                        &entry,
                        ps.origin,
                        unarmed && !beast && !kotor && grab_ready,
                    ),
                };
                command = inside_exit_triggers(&level.0, ps, entry.ps.origin, command, rulebook);
                // A passive attack (a scene's, `CutsceneAttack`) faces its
                // target and starts nothing: a gunner fires only the shots
                // its script decided, a melee attacker steps into reach and
                // stands, its swing the animation the script named
                // (`script::effects::blows`).
                // A melee fight between creatures nobody plays runs in
                // KOTOR's rounds, not the saber's own swings: its script's
                // attack, and any while a scene plays it (between the
                // script's attacks too); none while it closes in either (a
                // swing there lands nothing, Taris's gang war), a round once
                // its target is within reach.
                let in_rounds = (duel || (scene && !entry.party && !in_party))
                    && !passive
                    && !beast
                    && matches!(
                        weapon.delivery,
                        Delivery::Melee | Delivery::Saber(_) | Delivery::Baton | Delivery::Unarmed
                    );
                if in_rounds {
                    command.buttons &= !buttons::ATTACK;
                }
                if in_rounds && math::flat_distance(entry.ps.origin, ps.origin) <= mind::STRIKE {
                    let strikes = scripts.state.strikes.iter().chain(&rounds.0);
                    let feat = intent.and_then(|intent| match intent.talent {
                        Some(crate::script::actions::Use::Feat(row)) => Some(row),
                        _ => None,
                    });
                    let me_side = (&me_now, beast);
                    if let Some(round) = level.0.scripts().and_then(|library| {
                        begin_round(
                            id.0,
                            (me_side, feat, swung_at),
                            &entry,
                            strikes,
                            (now, level.0.game()),
                            library.rounds(),
                            rulebook,
                        )
                    }) {
                        rounds.0.push(round);
                    }
                }
                if passive {
                    // A gunner's: its decided shots (below).
                    if weapon.delivery.ranged() {
                        decides = Some(entry);
                    } else if reach.is_some() {
                        let aim = (entry.id, entry.chest());
                        command = scene_attack(id.0, ps, aim, &[], None, now, clock.msec, rulebook);
                    } else {
                        command.buttons &= !buttons::ATTACK;
                    }
                }
                // A blade that can block by state (C6) holds off now and then:
                // not attacking, it turns blows and bolts in its arc (a paced
                // one parries when its enemy swings instead). KOTOR's
                // fighters attack every round.
                let guarding = &rulebook.minds.guarding;
                if guards
                    && !paced
                    && !kotor
                    && pick(now / guarding.guard_ms, id.0, 9) < guarding.guard_share
                {
                    command.buttons &= !buttons::ATTACK;
                }
                command
            }
            Task::Chase => {
                let (spot, _) = mind.last_seen.expect("chasing a place");
                let tasks = &rulebook.minds.tasks;
                let same_floor = !has_links || crate::walk::on_floor_of(ps.origin, spot, rulebook);
                if math::flat_distance(spot, ps.origin)
                    <= crate::walk::REACHED * tasks.chase_arrived
                    && same_floor
                {
                    mind.last_seen = None;
                    mind.walker = None;
                    idle
                } else {
                    let ways =
                        crate::walk::WithLinks::new(opening, link_caps, ground_nav, eff_run_mps);
                    mind.walk_to_with_links(spot, tasks.replan, has_links)
                        .command_with_rules(&level.0, ps, now, &ways, rulebook)
                }
            }
            Task::Follow => {
                let mut leader = leader.expect("following a leader");
                // A leader in the air is followed from the floor under it. A
                // Force jump rises past the drop `walk::stands` allows.
                if leader.ground.is_none() {
                    leader.origin =
                        crate::walk::floor_under_with_rules(&level.0, leader.origin, rulebook);
                }
                // Each makes for its own place beside the leader (`follow_slot`)
                // once it falls behind or stands in another's place or the
                // leader's way, and goes on until it is there; with no place
                // to have, it runs back to the leader. In solo mode the
                // companions stand where they are.
                let followers: Vec<(SimId, Vec3)> = seen
                    .iter()
                    .filter(|entry| entry.party && entry.alive)
                    .filter(|entry| {
                        Some(entry.id) != lent
                            && entry
                                .seat
                                .is_none_or(|seat| lent.is_some() && seat == super::LEADER_SEAT)
                    })
                    .map(|entry| (entry.id, entry.ps.origin))
                    .collect();
                let tasks = &rulebook.minds.tasks;
                let crossing_link = mind.walker.is_some_and(|walker| walker.is_crossing_link());
                let far = math::flat_distance(leader.origin, ps.origin) > tasks.follow_near
                    || (has_links && !crate::walk::on_floor_of(ps.origin, leader.origin, rulebook));
                let crowded = crowds(id.0, ps.origin, leader.origin, &followers, rulebook);
                let walking = mind.walker.is_some_and(|walker| !walker.stuck());
                // A leader walking keeps its party moving at its pace, not
                // standing until far behind and then running (K1's).
                let (leads_walking, leader_runs) = leader_pace(&level.0, &leader, rulebook);
                let slot = (far || crowded || walking || leads_walking)
                    .then(|| follow_slot(&level.0, &leader, id.0, &followers, rulebook))
                    .flatten();
                let short = |slot: Vec3| {
                    math::flat_distance(slot, ps.origin)
                        > rulebook.walking.route.arrived * crate::walk::REACHED
                        || (has_links && !crate::walk::on_floor_of(ps.origin, slot, rulebook))
                };
                let goal = if crossing_link {
                    mind.walker.map(|walker| walker.goal)
                } else {
                    match slot {
                        Some(slot)
                            if far || crowded || leads_walking || (walking && short(slot)) =>
                        {
                            Some(slot)
                        }
                        None if far => Some(leader.origin),
                        _ => None,
                    }
                };
                // A walk ended short of a place that has moved on since is
                // planned afresh to where the place is now.
                let ended = mind
                    .walker
                    .is_some_and(|walker| walker.arrived_with_rules(&level.0, ps, rulebook));
                let moved = if ended { 0.0 } else { tasks.follow_replan };
                // Within `FOLLOW_PACE` of its place and its leader not
                // running, it walks there (at its leader's walk,
                // `world::move_actors`); farther off it runs.
                let keeps_pace = |goal: Vec3| {
                    !leader_runs && math::flat_distance(goal, ps.origin) * UNIT <= tasks.follow_pace
                };
                let follow_ways =
                    crate::walk::WithLinks::new(opening, link_caps, ground_nav, eff_run_mps);
                match goal.filter(|_| !scripts.state.party.solo || crossing_link) {
                    Some(goal) if keeps_pace(goal) => {
                        let walker = mind.walk_to_with_links(goal, moved, has_links);
                        let mut command =
                            walker.command_with_rules(&level.0, ps, now, &follow_ways, rulebook);
                        if !walker.crossing_jump_link() {
                            command.walk_with_rules(rulebook);
                        }
                        command
                    }
                    Some(goal) => mind
                        .walk_to_with_links(goal, moved, has_links)
                        .command_with_rules(&level.0, ps, now, &follow_ways, rulebook),
                    None => {
                        mind.walker = None;
                        idle
                    }
                }
            }
            Task::Idle => {
                mind.walker = None;
                idle
            }
        };
        // A blow decided for a gunner (a scene's `CutsceneAttack`, an
        // assured hit) goes out as its shot, whatever its mind is about: it
        // stands facing its target through the round, as KOTOR's round
        // holds its attacker, and fires as the blow falls due.
        // A blow at an object that is no fighter (end_m01aa's Sith shoot
        // the power conduit, `end_explosion`) is aimed at the object.
        let mut fires_decided = false;
        if let Delivery::Blaster(blaster) = in_hand.delivery {
            let strikes = &scripts.state.strikes;
            // Its target a character's chest, or a door's or placeable's
            // place (a scene's shot at a fuel cylinder that then blows).
            let decided = strikes
                .iter()
                .find(|strike| strike.by.0 == id.0.0)
                .and_then(|strike| {
                    let target = SimId(strike.target.0);
                    match seen.binary_search_by_key(&target, |entry| entry.id) {
                        Ok(at) => Some((target, seen[at].chest())),
                        Err(_) => object_aims.get(&target).map(|aim| (target, *aim)),
                    }
                });
            let decided = decided.or(decides.map(|entry| (entry.id, entry.chest())));
            if let Some(target) = decided {
                command = scene_attack(
                    id.0,
                    ps,
                    target,
                    strikes,
                    Some(blaster),
                    now,
                    clock.msec,
                    rulebook,
                );
                fires_decided = true;
            }
        }

        // Powers, grenades and feat specials. A mind uses its script's
        // talent when the script chose one (C14). Otherwise a companion the
        // AI controls, and every creature outside the party, chooses its own
        // on a look tick (`combat::choose`). The generic combat scripts'
        // Force powers and items are left to that choice
        // (`Engine::leaves_talent_to_chooser`), so the script's talent here
        // is a feat, a droid's weapon or a boss's own power. It is also a
        // power or an item that a creature outside the party uses on
        // itself while it fights no one, because only a creature that
        // fights someone chooses. While a
        // conversation holds the world, the chooser chooses nothing and the
        // script's talent is always kept. On a stage
        // without AI scripts every creature chooses. The button of a
        // channel, a throw or a special is held down for its time.
        //
        if (companion || !in_party) && looking {
            update_intense(
                &mut fighter.mind,
                (id.0, in_party, mine),
                now,
                &seen,
                &hostile,
                &in_fight,
                rulebook,
            );
        }
        let mind = &fighter.mind;
        let ready = mind.aware_at <= now && mind.cast_after <= now && mind.hold_until <= now;
        let engaged = mind.task == Task::Engage;
        let dice = pick(now / rulebook.minds.looking.look_every_ms, id.0, 7);
        let gun_special = match held_with_rules(&me, fighter, rulebook).delivery {
            Delivery::Blaster(blaster) => Special::of(&me, blaster),
            _ => None,
        };
        // In a scene its script moves it, by JA's rules (`saber_rules`).
        let saber_rules = scene_held.saber_rules(&talking.0, id.0, rules.0);
        let talent = intent.and_then(|intent| intent.talent);
        let grenade_target = intent
            .map(|intent| SimId(intent.target.0))
            .filter(|on| *on != id.0)
            .and_then(
                |on| match seen.binary_search_by_key(&on, |entry| entry.id) {
                    Ok(at) => Some((seen[at].ps.origin, seen[at].chest())),
                    Err(_) => object_aims.get(&on).map(|aim| (*aim, *aim)),
                },
            );
        // Under the Advanced rules a paced fighter starts a Force power only
        // between exchanges.
        let spaced = paced_fight && saber_rules.paced_enemies();
        // Whether its script's talent ends this step's choosing. A feat
        // that only chose a line or pressed the style button put no cast
        // into the command, so the chooser below still runs.
        let mut talent_ends_step = false;
        let throw_facing = rulebook.minds.powers.throw_facing;
        // Whether it faces `them` closely enough to begin a throw at them.
        let faces = |them: &Seen| {
            let (_, yaw) = mind::aim(eye, them.chest());
            mind::turn(yaw, ps.view[1]).abs() <= throw_facing
        };
        let round_ms = rulebook.combat.timing.round_ms;
        if let Some(talent) = talent.filter(|_| ready) {
            talent_ends_step = !matches!(talent, Use::Feat(_));
            let fighter_now = *fighter;
            match talent {
                // A grenade it carries, at another (creature or placeable):
                // thrown at it as its button throws one, the row chosen, once
                // it faces it; its burst casts the row's impact script. Once a
                // round.
                Use::Power(row)
                    if grenade_target.is_some()
                        && items::use_of_with_rules(row, rulebook)
                            .is_some_and(items::Use::thrown)
                        && fighter.pack.left_of(&me.items, row).is_some() =>
                {
                    let (at_pos, aim_pos) = grenade_target.expect("checked above");
                    let far = math::flat_distance(ps.origin, at_pos);
                    let (_, yaw) = mind::aim(eye, aim_pos);
                    if world_held || fighter_now.mind.task == Task::Idle {
                        command.angles[1] = mind::looking(ps, 0.0, yaw).angles[1];
                    }
                    let facing = mind::turn(yaw, ps.view[1]).abs() <= throw_facing;
                    if facing
                        && cast_into(
                            &mut fighter.mind,
                            &mut command,
                            Some(if world_held {
                                ai::scripted_throw_with_rules(far, rulebook)
                            } else {
                                ai::throw_with_rules(far, rulebook)
                            }),
                            now,
                            dice,
                            rulebook,
                        )
                    {
                        fighter.pack.queued = Some(row);
                        let wait = u64::from(fighter.weapon_wait_ms.max(0) as u32);
                        let mind = &mut fighter.mind;
                        mind.hold_until = mind.hold_until.saturating_add(wait);
                        mind.cast_after = mind.cast_after.max(now + round_ms + wait);
                    }
                }
                // An item's spell (a medpac, a droid's utility item): used
                // through its item in the scripts' step, which ends its
                // action (one item an action, as KOTOR's); not while a use
                // runs or waits.
                Use::Power(row) if !crate::combat::force::known_powers(&me).has(row) => {
                    if fighter.pack.using.is_none() && fighter.pack.queued.is_none() {
                        let on = intent.map_or(id.0, |intent| SimId(intent.target.0));
                        item_talents.0.push((id.0, row, on));
                    }
                }
                // Within its reach of whom it is used on (its script's
                // target, or itself).
                Use::Power(row) => {
                    let on = intent
                        .map(|intent| SimId(intent.target.0))
                        .filter(|on| *on != id.0);
                    let near = on
                        .and_then(|on| seen.binary_search_by_key(&on, |entry| entry.id).ok())
                        .is_none_or(|at| {
                            distance(&seen[at].ps)
                                <= ai::power_reach_with_rules(row, &scripted_row, shapes, rulebook)
                        });
                    // Its script chooses a refused power again next round.
                    let cast = (near
                        && waited_for(
                            (spaced, out_of_reach),
                            (ps, &own, target.as_ref()),
                            (now, fighter.mind.pace.power_at),
                            rulebook,
                        ))
                    .then(|| {
                        ai::power_cast_with_rules(
                            row,
                            &me,
                            &fighter_now,
                            &cost,
                            (&scripted_row, shapes),
                            rulebook,
                        )
                    })
                    .flatten();
                    // Once a round: the talent's action lasts the round.
                    if cast_into(&mut fighter.mind, &mut command, cast, now, dice, rulebook) {
                        let mind = &mut fighter.mind;
                        mind.cast_after = mind.cast_after.max(now + round_ms);
                        note_power(spaced, mind, (id.0, &own), now, rulebook);
                    }
                }
                Use::Feat(row) => {
                    if row == crate::combat::sheet::feats::SHIELD_BREAKER {
                        if me.knows(row)
                            && !held_with_rules(&me, fighter, rulebook).delivery.ranged()
                        {
                            fighter.shield_breaker = true;
                        }
                    } else {
                        // The line its script chose, as the next-feat key
                        // chooses one (`combat::picks`), kept by the scripts'
                        // step: this step's trigger still reads the old sheet,
                        // so the talent, which lasts its round, goes on the next.
                        let mut chosen = me;
                        if Picks::choose(&mut chosen, fighter.hand, row) {
                            feat_talents.0.push((id.0, fighter.hand, row, false));
                        } else {
                            match ai::feat_use_with_rules(
                                row,
                                &me,
                                &fighter_now,
                                gun_special,
                                saber_rules.paced_enemies(),
                                rulebook,
                            ) {
                                Some(FeatUse::Cast(cast)) => {
                                    talent_ends_step = cast_into(
                                        &mut fighter.mind,
                                        &mut command,
                                        Some(cast),
                                        now,
                                        dice,
                                        rulebook,
                                    );
                                    let mind = &mut fighter.mind;
                                    mind.cast_after = mind.cast_after.max(now + round_ms);
                                }
                                Some(FeatUse::Style(style))
                                    if wants_style(&me, fighter, style, rulebook) =>
                                {
                                    command.buttons |= buttons::SABER_STYLE;
                                }
                                Some(FeatUse::Style(_)) => {}
                                None => {}
                            }
                        }
                    }
                }
            }
        }
        // Every creature that fights chooses, and so does a companion the AI
        // controls. A character a player drives or leads never does. Nobody
        // chooses while a conversation holds the world or a scene plays on
        // it.
        let calm = !world_held && !scene;
        // A creature its scripts set to attack with its weapon only chooses
        // nothing (`attacks_only` above).
        let chooses = (companion || own_choice || (!in_party && !attacks_only))
            && !leading
            && calm
            && engaged
            && looking;
        if !talent_ends_step
            && chooses
            && ready
            && fighter.pack.using.is_none()
            && fighter.pack.queued.is_none()
        {
            if target.is_some_and(|entry| entry.shielded)
                && me.knows(crate::combat::sheet::feats::SHIELD_BREAKER)
                && !held_with_rules(&me, fighter, rulebook).delivery.ranged()
            {
                fighter.shield_breaker = true;
            }
            let in_combat = fighter.combat_until > now;
            let ctx = ChoiceStep {
                book: rulebook,
                sheet: &me,
                own: &own,
                ps,
                tag,
                target: target.as_ref(),
                seen: &seen,
                library,
                now,
                dice,
                companion,
                in_party,
                mine,
                own_choice,
                spaced,
                out_of_reach,
                duel: saber_rules.paced_enemies(),
                gun_special,
                cost: &cost,
                scripted: &scripted_row,
                hostile: &hostile,
                in_fight: &in_fight,
                faces: &faces,
                tactics: &hooks.tactic,
                on_them: &on_them,
                sees: &|entry: &Seen| sees(entry, in_combat),
            };
            run_chooser(&ctx, fighter, &mut command, &mut thrown_now, &mut used_now);
        }
        // Its feat line of its own choice, where scripts run
        // (`ai.choices.feats`). A feat that its script's talent used this
        // step decides instead. A single blade's style is queued. The swing
        // under way keeps its style, and the new one applies when the
        // weapon is ready or, for a creature that chains its swings, as its
        // next swing begins (`motion::saber`). Another weapon's line is kept
        // in the scripts' step.
        let script_feat = matches!(talent, Some(Use::Feat(_)));
        if chooses
            && !own_choice
            && !script_feat
            && let Some(entry) = target.as_ref()
        {
            run_feat_choice(
                fighter,
                &mut command,
                &mut feat_talents.0,
                (id.0, &me, ps, entry, tag),
                (
                    now,
                    dice,
                    ready,
                    talent_ends_step,
                    saber_rules.paced_enemies(),
                ),
                gun_special,
                rulebook,
            );
        }
        // A Force Push its mind starts itself (`Pace::request_push`, or to push
        // a target off its perch, `perch::push`), when
        // its script's talent started no power this step.
        let waits = fighter.mind.pace.take_push_waits();
        if fighter.mind.pace.take_push() && command.buttons & buttons::FORCE_POWER == 0 {
            let cast = own.push.map(|(cast, _)| cast);
            if cast_into(&mut fighter.mind, &mut command, cast, now, dice, rulebook) && waits {
                let boss = own.tier == pace::Tier::Boss;
                fighter.mind.pace.start_power_with_rules(
                    boss,
                    now,
                    &mut pace::Dice::new(now, id.0),
                    rulebook,
                );
            }
        }
        if fighter.mind.hold_until > now {
            // The alternate attack is the weapon's other mode, which is a
            // blaster's feat attack.
            command.buttons |= fighter.mind.hold;
            if fighter.mind.hold & buttons::ALT_ATTACK != 0 {
                command.other_mode();
            }
        }
        // Keep the Force button pressed while a thrown lightsaber flies out,
        // so it reaches its full range and steers onto the target at rank 2
        // instead of returning after `saber_throw.out.hold_ms`.
        if fighter.saber.thrown.is_some_and(|thrown| {
            matches!(
                thrown.flight,
                crate::combat::saber::throw::Flight::Leaving
                    | crate::combat::saber::throw::Flight::Out
            )
        }) && let Some(known) = Kit::of_with_rules(&me, rulebook).throw
        {
            command.buttons |= buttons::FORCE_POWER;
            command.force = known.row;
            if let Some(entry) = target.as_ref() {
                let (pitch, yaw) = mind::aim(eye, entry.chest());
                command.angles = mind::looking(ps, pitch, yaw).angles;
            }
        }
        // A held scene's lob looks up as its charge runs, to the step that
        // lets it go (its row queued, `Pack::queued`, until then).
        if world_held
            && fighter.mind.hold == buttons::GRENADE
            && fighter.pack.queued.is_some()
            && (fighter.mind.hold_until > now || fighter.pack.charging_from.is_some())
        {
            let up = -rulebook.grenades.throw.lob_degrees;
            if let Some((_, aim_pos)) = grenade_target {
                let (_, yaw) = mind::aim(eye, aim_pos);
                command.angles = mind::looking(ps, up, yaw).angles;
            } else {
                command.angles[0] = mind::looking(ps, up, 0.0).angles[0];
            }
        }
        // Caught in a saber lock it hammers attack, a press every two
        // `LOCK_TAP_MS` (JA's NPCs push their locks; the rate is a stand-in).
        if fighter.saber.lock.is_some() {
            command.buttons &= !buttons::ATTACK;
            if (now / rulebook.minds.guarding.lock_tap_ms + u64::from(id.0.0)).is_multiple_of(2) {
                command.buttons |= buttons::ATTACK;
            }
        }
        // Not yet aware: it turns to look, and nothing more (a scene's
        // attack, a decided shot, is its script's).
        let decided = intent.is_some_and(|intent| intent.passive) || fires_decided;
        if fighter.mind.aware_at > now && !decided && !scene {
            command = Command {
                angles: command.angles,
                ..Command::default()
            };
        }
        // While the world is held a party member rolls no attack of its own
        // (S4), not even a blaster's feat attack or aim. A scene's attack
        // fires the shots its script decided.
        if world_held && in_party && !decided {
            command.buttons &= !super::scene::ROLLS;
            command.drop_attacks();
        }
        if saber_rules.paced_enemies()
            && Kit::of_with_rules(&me, rulebook)
                .blade(fighter.hand)
                .is_some()
        {
            let saber_foe = seen
                .iter()
                .filter(|entry| hostile(entry) && matches!(entry.arms, pace::Arms::Saber { .. }))
                .map(|entry| distance(&entry.ps))
                .min_by(f32::total_cmp);
            let mind = Duelling {
                me: id.0,
                target: target.as_ref(),
                saber_foe,
                cap,
                now,
                book: rulebook,
            };
            mind.fence(fighter, ps, &mut command);
        } else {
            fighter.saber.duel.stance = false;
            mark_charge(fighter, id.0, now, None, rulebook);
        }
        super::modes::strip_command(&mut command, &modes, world_held);
        fighter.last_command = command;
        // Whoever thinks next this step sees the charge this one began.
        if let Ok(at) = seen.binary_search_by_key(&id.0, |entry| entry.id) {
            seen[at].charging_at = fighter.mind.pace.charging_at();
        }
    }
}

/// A creature's saber under the Advanced rules (`docs/SABER-RULES.md` 10),
/// after its mind has chosen: near a saber user it holds a block stance (its
/// ground, facing it: still parrying and attacking), and idle with no saber
/// user near and its block points low it meditates for more, now and then.
/// Not in a scene (`scene::Held::saber_rules`).
struct Duelling<'a> {
    me: SimId,
    target: Option<&'a Seen>,
    /// How far the nearest hostile saber user is.
    saber_foe: Option<f32>,
    /// The most block points its level lets it hold
    /// (`duel::standing::cap`).
    cap: u8,
    now: u64,
    book: &'a rules::RuleBook,
}

impl Duelling<'_> {
    fn fence(&self, fighter: &mut crate::combat::Fighter, ps: &MotionState, command: &mut Command) {
        let npc = &self.book.duel.npc;
        mark_charge(
            fighter,
            self.me,
            self.now,
            self.target.map(|entry| entry.id),
            self.book,
        );
        let state = &mut fighter.saber.duel;
        // A target on a perch is struck at from the floor below it, not
        // fenced with: no stance holds its attacker back.
        let perched = fighter
            .mind
            .pace
            .target_perched_with_rules(self.now, self.book);
        let foe = self
            .target
            .filter(|entry| matches!(entry.arms, pace::Arms::Saber { .. }) && !perched);
        let apart = foe.map(|entry| math::flat_distance(entry.ps.origin, ps.origin));
        let [blade, widths, pad, leave] = npc.stance;
        let reach = blade + widths * crate::motion::HALF_WIDTH + pad;
        let unblockable = crate::combat::saber::duel::unblockable(fighter.saber.current_move);
        // Hunting its foe along a route (no straight way to it, `fight`), it
        // takes no stance: held there, short of a wall's corner, it could
        // neither reach its foe nor swing at it.
        let hunting = fighter.mind.pace.hunting;
        let state_now = state.stance;
        let winding_up = state.windup_until > 0;
        state.stance = winding_up
            || !unblockable
                && !hunting
                && apart.is_some_and(|apart| {
                    if state_now {
                        apart <= reach + leave
                    } else {
                        apart <= reach
                    }
                });
        // It holds its ground only within reach: pushed past it (a bounce,
        // a kick), it steps back in, or its swings would cut the air. A
        // special move's keys keep their forward key: a lunge, a spin and a
        // jump attack ask for it (`Pace::special`).
        let special = fighter.mind.pace.special != 0;
        if state.stance
            && !special
            && command.forward >= 0
            && apart.is_some_and(|apart| apart <= reach)
        {
            command.forward = 0;
            command.right = 0;
        }
        let [under, gain] = npc.meditate;
        let far = self.saber_foe.is_none_or(|apart| apart >= npc.meditate_far);
        if self.target.is_none()
            && far
            && i32::from(state.points) < under
            && self.now >= state.meditate_at
        {
            crate::combat::saber::duel::meter::shift_points(state, gain, self.cap);
            let [least, most] = npc.meditate_ms;
            let roll = pick(self.now, self.me, MEDITATE_SALT);
            state.meditate_at = self.now + least + ((most - least) as f32 * roll) as u64;
        }
    }
}

/// Keeps a fighter's two charge marks (`Duel::windup_until`,
/// `Duel::charging`) as its mind's charge stands. A charge ends with its
/// target gone or replaced, and when the run has gone on past its time. `foe`
/// is its target now, none when it has none or fights as KOTOR does.
/// The command a body stops with when it reaches its mod nav goal with
/// `FACE_TARGET`, the goal lying `dx`, `dy` (metres) away from it. Under
/// `ground_nav` the body stops as it stands, and the movement step then
/// turns it toward the goal at the ground-nav turn rate (`ModFacingGoals`).
/// A player's body turns without moving the player's camera heading there.
/// Under Jedi Academy's movement the body turns at once, as it always did.
fn face_on_arrival(
    ps: &MotionState,
    (id, dx, dy): (u32, f32, f32),
    owner_mod: u16,
    ground_nav: bool,
    facing_goals: &mut super::sim_v7::ModFacingGoals,
) -> Command {
    let yaw = math::atan2_deg(dy, dx);
    if !ground_nav {
        return mind::looking(ps, 0.0, yaw);
    }
    facing_goals.0.insert(
        id,
        super::ground_nav::FacingGoalEntry {
            yaw_deg: yaw,
            owner_mod,
        },
    );
    Command {
        angles: ps.command_angles,
        ..Command::default()
    }
}

fn mark_charge(
    fighter: &mut crate::combat::Fighter,
    me: SimId,
    now: u64,
    foe: Option<SimId>,
    book: &rules::RuleBook,
) {
    let pace = &mut fighter.mind.pace;
    if pace.charging_at().is_some_and(|aimed| Some(aimed) != foe) || pace.charge_late(now) {
        pace.end_charge_with_rules(now, &mut pace::Dice::new(now, me), book);
    }
    fighter.saber.duel.windup_until = pace.windup_until();
    fighter.saber.duel.charging = pace.charging();
}

/// The dice's salt for the pick among equally good choices.
const CHOICE_SALT: u64 = 0x6368_6f69;

/// The dice's salt for a meditation's wait.
const MEDITATE_SALT: u64 = 0x6d65_6469;

/// A script's move for a body standing as `ps`: its mind routes to the
/// goal, walking unless told to run. Within the walker's arrival but short
/// of the move's range (its spot to `minds.tasks.script_spot_m`,
/// `script::actions`), the last step
/// goes straight in, as KOTOR's mover stops on the spot itself: the walker
/// stood 0.3 m off the Unknown World's elder's mark, his move never done
/// and his conversation paused on it.
fn immobilized(fighter: &super::Fighter, ps: &MotionState, now: u64) -> bool {
    fighter.pain_until > now
        || fighter.force.stunned(now)
        || fighter.force.confused_until > now
        || fighter.grapple.is_some()
        || ps.ground.is_none()
        || ps.flags & crate::motion::motion_flags::KNOCKBACK_HOLD != 0
}

#[allow(clippy::too_many_arguments)]
fn scripted_walk(
    mind: &mut Mind,
    level: &super::Level,
    ps: &MotionState,
    goal: &crate::script::actions::Goal,
    now: u64,
    state: &dyn crate::walk::Ways,
    me: SimId,
    avoid_bodies: &[crate::walk::AvoidBody],
    book: &rules::RuleBook,
) -> Command {
    let tasks = &book.minds.tasks;
    let point = crate::walk::on_floor_walkmesh_with_rules(level, goal.point, book);
    let short = math::flat_distance(point, ps.origin) > goal.range.max(tasks.script_spot_m / UNIT);
    let has_links = level.nav().is_some_and(|nav| !nav.links.is_empty());
    let walker = mind.walk_to_with_links(point, tasks.script_goal_moved, has_links);
    let mut command = if short && walker.arrived_with_rules(level, ps, book) {
        crate::walk::toward(ps, point)
    } else {
        walker.command_walkmesh_avoid_with_rules(level, ps, now, state, me, avoid_bodies, book)
    };
    // A script's move without its run flag walks, as in KOTOR
    // (`ActionMoveToObject(.., FALSE)`, `ActionRandomWalk`). On a jump link,
    // temporarily use the actor's own effective run speed (Finding 17); drop
    // links keep walk speed.
    if !goal.run && !walker.crossing_jump_link() {
        command.walk_with_rules(book);
    }
    command
}

/// Whether `leader` walks (moving, slower than `FOLLOW_WALK_SHARE` of the
/// `PLAYER` row's run: K1 plays the walk below it) and whether it runs, for
/// its party keeping its pace (`Task::Follow`).
fn leader_pace(level: &super::Level, leader: &MotionState, book: &rules::RuleBook) -> (bool, bool) {
    let tasks = &book.minds.tasks;
    let speed = math::flat_length(leader.velocity) * UNIT;
    let run = super::move_rates(level)
        .player
        .map_or(book.walking.pace.least_run, |(_, run)| run);
    let runs = speed >= tasks.follow_walk_share * run;
    (speed > tasks.follow_moving && !runs, runs)
}

/// Where a following party member `me` stands beside `leader` (its origin,
/// units), among `followers` (every party member nobody plays, by id):
/// behind the way the leader faces (steady through a stalled walk's
/// sidesteps, where the way it moves swings round), the first
/// to its left, the second to its right, a second pair a row further back,
/// as a squad keeps formation. The other side or straight behind when its
/// own place is no straight walk from the leader (a wall, a ledge) or a
/// follower before it stands there; none when no place is.
fn follow_slot(
    level: &crate::Level,
    leader: &MotionState,
    me: SimId,
    followers: &[(SimId, Vec3)],
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let tasks = &book.minds.tasks;
    let rank = followers.iter().position(|(id, _)| *id == me).unwrap_or(0);
    let before = &followers[..rank];
    let (ahead, right, _) = math::angle_vectors([0.0, leader.view[1], 0.0]);
    let back = tasks.follow_back * (rank / 2 + 1) as f32;
    let side = if rank % 2 == 0 { -1.0 } else { 1.0 } * tasks.follow_side;
    [side, -side, 0.0]
        .into_iter()
        .map(|side| {
            let behind = math::mad(leader.origin, -back, ahead);
            math::mad(behind, side, right)
        })
        .find(|spot| {
            before
                .iter()
                .all(|(_, at)| math::flat_distance(*at, *spot) > tasks.follow_apart)
                && crate::walk::straight_with_rules(level, leader.origin, *spot, book)
        })
}

/// Whether a follower at `at` stands within `FOLLOW_APART` of its leader
/// (in its way) or of one before it among `followers` (`follow_slot`): the
/// later of two moves.
fn crowds(
    me: SimId,
    at: Vec3,
    leader: Vec3,
    followers: &[(SimId, Vec3)],
    book: &rules::RuleBook,
) -> bool {
    let apart = book.minds.tasks.follow_apart;
    let near = |other: Vec3| math::flat_distance(other, at) <= apart;
    near(leader)
        || followers
            .iter()
            .take_while(|(id, _)| *id != me)
            .any(|(_, other)| near(*other))
}

/// Updates whether this character's fight is intense until `choose::held_until(now)`.
fn update_intense(
    mind: &mut Mind,
    (me, in_party, mine): (SimId, bool, u8),
    now: u64,
    seen: &[Seen],
    hostile: &dyn Fn(&Seen) -> bool,
    in_fight: &dyn Fn(&Seen) -> bool,
    book: &rules::RuleBook,
) {
    let living = |entry: &&Seen| entry.alive;
    let own_side = |entry: &Seen| {
        if in_party {
            entry.party
        } else {
            !entry.party && entry.faction == mine && (entry.id == me || entry.target.is_some())
        }
    };
    let side: Vec<&Seen> = (seen.iter().filter(living))
        .filter(|entry| own_side(entry))
        .collect();
    let in_its_fight = |entry: &Seen| {
        if in_party {
            in_fight(entry)
        } else {
            side.iter()
                .any(|own| own.target == Some(entry.id) || entry.target == Some(own.id))
        }
    };
    let hostiles: Vec<_> = (seen.iter().filter(living))
        .filter(|entry| hostile(entry) && in_its_fight(entry))
        .map(choices::member)
        .collect();
    let side: Vec<_> = side.into_iter().map(choices::member).collect();
    if choose::intense_now_with_rules(&side, &hostiles, book) {
        mind.intense_until = choose::held_until_with_rules(now, book);
    }
}

/// Inputs gathered for one chooser look (`run_chooser`).
struct ChoiceStep<'a> {
    book: &'a rules::RuleBook,
    sheet: &'a crate::combat::Sheet,
    own: &'a Own,
    ps: &'a MotionState,
    tag: &'a str,
    target: Option<&'a Seen>,
    seen: &'a [Seen],
    library: Option<&'a crate::script::Library>,
    now: u64,
    dice: f32,
    companion: bool,
    in_party: bool,
    mine: u8,
    own_choice: bool,
    spaced: bool,
    out_of_reach: bool,
    duel: bool,
    gun_special: Option<Special>,
    cost: &'a dyn Fn(u16) -> Option<i32>,
    scripted: &'a dyn Fn(u16) -> Option<crate::script::Talent>,
    hostile: &'a dyn Fn(&Seen) -> bool,
    in_fight: &'a dyn Fn(&Seen) -> bool,
    faces: &'a dyn Fn(&Seen) -> bool,
    /// The enemy tactic hooks (`hooks::best_bid`).
    tactics: &'a crate::hooks::HookList<dyn crate::hooks::AiTactic>,
    /// What runs on the characters it may see, by ID (`OnIt`).
    on_them: &'a [OnIt],
    /// Whether it sees a character (`in_sight`).
    sees: &'a dyn Fn(&Seen) -> bool,
}

/// What the enemy tactic hooks see of a chooser's look (`hooks::AiView`):
/// the chooser itself, and the living foes and allies (`ally`) it sees
/// (`ChoiceStep::sees`), nearest first.
fn tactic_view(ctx: &ChoiceStep<'_>, ally: &dyn Fn(&Seen) -> bool) -> crate::hooks::AiView {
    let me = ctx.own.id;
    let listed = |entry: &Seen| in_view(me, entry, (ctx.hostile, ally), ctx.sees);
    let target = ctx.target.map(|entry| entry.id);
    view_of(
        (ctx.now, me, ctx.ps.origin, target),
        ctx.seen,
        &listed,
        ctx.on_them,
    )
}

/// Whether a chooser with ID `me` lists `entry` in an enemy tactic hook's
/// view, and if so whether as a foe. It lists itself, not as a foe. It
/// lists a living character it sees (`sees`) that is `hostile` (a foe) or
/// an `ally`.
fn in_view(
    me: SimId,
    entry: &Seen,
    (hostile, ally): (Test<'_>, Test<'_>),
    sees: Test<'_>,
) -> Option<bool> {
    if entry.id == me {
        return Some(false);
    }
    let foe = hostile(entry);
    (entry.alive && (foe || ally(entry)) && sees(entry)).then_some(foe)
}

/// An enemy tactic hook's view (`hooks::AiView`) at `now` of the chooser
/// `me`, standing at `origin` and fighting `target`: the characters of
/// `seen` that `listed` lists, the chooser first and then nearest first, at
/// most `hooks::MOST_AI_SEEN`. `on_them` says what runs on each.
fn view_of(
    (now, me, origin, target): (u64, SimId, Vec3, Option<SimId>),
    seen: &[Seen],
    listed: &dyn Fn(&Seen) -> Option<bool>,
    on_them: &[OnIt],
) -> crate::hooks::AiView {
    use crate::hooks::{AiSeen, AiView, MOST_AI_SEEN, MOST_AI_SPELLS, NO_ID};
    let mut near: Vec<(f32, &Seen, bool)> = (seen.iter())
        .filter_map(|entry| {
            let distance = math::length(math::sub(entry.ps.origin, origin)) * UNIT;
            listed(entry).map(|foe| (distance, entry, foe))
        })
        .collect();
    near.sort_by(|a, b| {
        let others = |entry: &Seen| entry.id != me;
        (others(a.1).cmp(&others(b.1)))
            .then(a.0.total_cmp(&b.0))
            .then(a.1.id.cmp(&b.1.id))
    });
    let mut view = AiView {
        now_ms: now,
        me: me.0,
        target: target.map_or(NO_ID, |id| id.0),
        ..AiView::default()
    };
    for (slot, (distance_m, entry, foe)) in view.seen.iter_mut().zip(&near) {
        let running = OnIt::spells(on_them, entry.id);
        let mut spells = [0; MOST_AI_SPELLS];
        let mut spells_left_ms = [0; MOST_AI_SPELLS];
        let rows = running.rows().iter().zip(running.ends());
        for ((row, left), (&of, &until)) in spells.iter_mut().zip(&mut spells_left_ms).zip(rows) {
            *row = of;
            *left = u32::try_from(until.saturating_sub(now)).unwrap_or(u32::MAX);
        }
        *slot = AiSeen {
            id: entry.id.0,
            distance_m: *distance_m,
            vitality_permille: crate::combat::choose::permille(entry.health) as u16,
            spell_count: running.rows().len().min(MOST_AI_SPELLS) as u16,
            spells,
            spells_left_ms,
            statuses: OnIt::find(on_them, entry.id).map_or(0, |on| on.statuses),
            foe: u8::from(*foe),
        };
    }
    view.seen_count = near.len().min(MOST_AI_SEEN) as u32;
    view
}

/// Scores and applies a Force power, item or grenade of the character's own
/// choice on a look tick, or falls back to a gunner special without scripts.
fn run_chooser(
    ctx: &ChoiceStep<'_>,
    fighter: &mut crate::combat::Fighter,
    command: &mut Command,
    thrown_now: &mut Vec<(SimId, u16)>,
    used_now: &mut Vec<(SimId, choose::SideKind)>,
) {
    let fighter_now = *fighter;
    let me_id = ctx.own.id;
    let distance = |other: &MotionState| math::length(math::sub(other.origin, ctx.ps.origin));
    let spell_facts = |row: u16| ctx.library.and_then(|library| library.spell_facts(row));
    let shapes = crate::combat::force::Shapes::of(ctx.library);
    // Its side: the party for a party member, else its faction outside the party.
    let side =
        |entry: &Seen| entry.party == ctx.in_party && (ctx.in_party || entry.faction == ctx.mine);
    let hooked = !ctx.tactics.is_empty();
    let mark = ctx.target.map(|entry| choose::Mark {
        deaf: entry.deaf,
        buff: entry.buff,
        beast: entry.beast,
        running: OnIt::spells(ctx.on_them, entry.id),
    });
    // With an enemy tactic hook, the chooser also lists a power whose
    // effect on the target is about to end (`choose::renewable`), which
    // only a bid may choose.
    let listed_mark = mark.map(|mark| match hooked {
        true => choose::renewable(mark, ctx.now),
        false => mark,
    });
    let chooser = choices::Chooser {
        book: ctx.book,
        sheet: ctx.sheet,
        fighter: &fighter_now,
        companion: ctx.companion,
        now: ctx.now,
        target: ctx
            .target
            .zip(listed_mark)
            .map(|(entry, mark)| (distance(&entry.ps), mark)),
        untaken: &|row| {
            let others = ctx
                .seen
                .iter()
                .filter(|entry| entry.party && entry.id != me_id);
            let before: u32 = others
                .map(|entry| u32::from(entry.pack.not_yet_taken(&entry.sheet, row, ctx.now)))
                .sum();
            let queued = thrown_now.iter().filter(|(_, of)| *of == row).count();
            let queued = u32::try_from(queued).unwrap_or(u32::MAX);
            u8::try_from(before.saturating_add(queued)).unwrap_or(u8::MAX)
        },
        cost: ctx.cost,
        scripted: ctx.scripted,
        shapes,
        spell_facts: &spell_facts,
        prerequisites: ctx.library.map(|library| &library.classes().prerequisites),
        fallen: ctx
            .seen
            .iter()
            .filter(|entry| entry.downed && side(entry))
            .map(|entry| distance(&entry.ps))
            .reduce(f32::min),
    };
    let options = chooser.options();
    let ally = |entry: &Seen| entry.alive && side(entry) && !(ctx.hostile)(entry);
    let own_health = choices::health(&fighter_now, ctx.sheet);
    let scene = choose::Scene {
        now: ctx.now,
        fight_ms: ctx.now.saturating_sub(fighter_now.mind.aware_at),
        intense: choose::intense(ctx.now, fighter_now.mind.intense_until),
        companion: ctx.companion,
        own_health,
        lowest_ally_health: choices::lowest_ally_health(
            ctx.sheet,
            (ctx.ps.origin, own_health),
            ctx.seen,
            &ally,
            (shapes, ctx.book),
        ),
        own_droid: ctx.sheet.flags & crate::combat::sheet::flags::DROID != 0,
        own_blade: !held_with_rules(ctx.sheet, &fighter_now, ctx.book)
            .delivery
            .ranged(),
        intense_buff: chooser.intense_buff(),
        foes: choices::foes(
            ctx.seen,
            &|entry| {
                (ctx.hostile)(entry)
                    && ((ctx.in_fight)(entry)
                        || entry.target == Some(me_id)
                        || ctx.target.is_some_and(|aimed| aimed.id == entry.id))
            },
            (shapes, &spell_facts),
            ctx.book,
        ),
        target: ctx.target.map(|entry| {
            let in_reach = pace::within_reach_with_rules(
                &sight_of(ctx.ps, ctx.own, entry, ctx.book),
                ctx.book,
            );
            choices::target(entry, in_reach, ctx.seen, me_id, ctx.hostile, &ally)
        }),
    };
    let tie = pick(
        ctx.now / ctx.book.minds.looking.look_every_ms,
        me_id,
        CHOICE_SALT,
    );
    // The engine's own choice never renews a power that only a bid may
    // renew (`listed_mark` above).
    let renewal = |option: &choose::Option_| match (option.choice, mark) {
        (choose::Choice::Power(row), Some(mark)) => {
            let at_target = matches!(
                option.kind,
                choose::Kind::Disable | choose::Kind::Damage | choose::Kind::AreaDamage
            );
            at_target && (ctx.scripted)(row).is_some() && choose::repeats(row, &mark)
        }
        _ => false,
    };
    let plain: Vec<choose::Option_> = (options.iter().map(|(option, _)| *option))
        .filter(|option| !(hooked && renewal(option)))
        .collect();
    let allies_used = |kind: choose::SideKind| {
        let others = ctx
            .seen
            .iter()
            .filter(|entry| entry.id == me_id || ally(entry));
        let earlier = others.clone().map(|entry| entry.used_at[kind as usize]);
        let this_step = (used_now.iter())
            .filter(|(by, used)| *used == kind && others.clone().any(|entry| entry.id == *by))
            .map(|_| ctx.now);
        earlier.chain(this_step).filter(|at| *at > 0).max()
    };
    let eye = mind::eye(ctx.ps);
    let aimed_at = |them: &Seen, cone: f32| {
        let (pitch, yaw) = mind::aim(eye, them.chest());
        mind::turn(yaw, ctx.ps.view[1]).abs() <= cone
            && mind::turn(pitch, ctx.ps.view[0]).abs() <= cone
    };
    let doable = |option: &choose::Option_| {
        let side_waited =
            choose::side_kind_with_rules(option.choice, ctx.book).is_none_or(|kind| {
                choose::side_allows_with_rules(kind, ctx.now, allies_used(kind), ctx.book)
            });
        let lull = !ctx.own.swinging
            && ctx.now >= fighter.mind.pace.power_at
            && (ctx.own.tier == pace::Tier::Boss || ctx.target.is_none_or(|entry| !entry.swinging));
        let hostile_power = matches!(
            option.kind,
            choose::Kind::Disable | choose::Kind::Damage | choose::Kind::AreaDamage
        );
        side_waited
            && match option.choice {
                choose::Choice::Power(row) => {
                    let ray_aimed = row == crate::combat::force::PULL
                        || crate::combat::saber::throw::is_throw(row);
                    let cone = if ray_aimed {
                        mind::FIRE_CONE
                    } else {
                        ctx.book.minds.powers.throw_facing
                    };
                    fighter_now.hand_free(ctx.now, false)
                        && (row != crate::combat::force::PULL || !ctx.out_of_reach)
                        && (!hostile_power || ctx.target.is_some_and(|them| aimed_at(them, cone)))
                        && fighter.mind.pace.charging_at().is_none()
                        && (waited_for(
                            (ctx.spaced, ctx.out_of_reach),
                            (ctx.ps, ctx.own, ctx.target),
                            (ctx.now, fighter.mind.pace.power_at),
                            ctx.book,
                        ) || lull)
                }
                choose::Choice::Grenade(_) => ctx.target.is_some_and(ctx.faces),
                choose::Choice::Item(_) => true,
            }
    };
    let used = choose::ranked_with_rules(&plain, &scene, tie, ctx.book)
        .into_iter()
        .filter_map(|choice| options.iter().find(|(option, _)| option.choice == choice))
        .find(|(option, _)| doable(option));
    let used = match hooked {
        true => tactic_choice(ctx, &options, &doable, (&scene, &ally), shapes, used),
        false => used,
    };
    if let Some((option, cast)) = used {
        let (applied, held_ms) = match option.choice {
            choose::Choice::Item(row) if !ctx.own_choice => {
                fighter.pack.queued = Some(row);
                (true, 0)
            }
            _ => {
                let applied = cast_into(
                    &mut fighter.mind,
                    command,
                    Some(*cast),
                    ctx.now,
                    ctx.dice,
                    ctx.book,
                );
                if applied && matches!(option.choice, choose::Choice::Power(_)) {
                    note_power(
                        ctx.spaced,
                        &mut fighter.mind,
                        (me_id, ctx.own),
                        ctx.now,
                        ctx.book,
                    );
                }
                let held_ms = match cast {
                    Cast::Hold(_, ms) => *ms,
                    Cast::Press(_) => 0,
                };
                (applied, held_ms)
            }
        };
        if applied {
            if let choose::Choice::Grenade(row) = option.choice {
                fighter.pack.queued = Some(row);
                let wait = u64::from(fighter.weapon_wait_ms.max(0) as u32);
                fighter.mind.hold_until = fighter.mind.hold_until.saturating_add(wait);
                thrown_now.push((me_id, row));
            }
            if let Some(kind) = choose::side_kind_with_rules(option.choice, ctx.book) {
                fighter.mind.used_at[kind as usize] = ctx.now.max(1);
                used_now.push((me_id, kind));
            }
            let tier = if ctx.own.veteran {
                pace::Tier::Boss
            } else {
                ctx.own.tier
            };
            fighter.mind.cast_after =
                ctx.now + held_ms + choose::wait_ms_with_rules(tier, ctx.dice, ctx.book);
            choices::log(ctx.tag, option, &scene);
        }
    } else if ctx.own_choice {
        let special = ai::choose_special_with_rules(
            ctx.gun_special,
            specials::Bar::of_with_rules(ctx.sheet, &fighter_now, ctx.duel, ctx.book),
            ctx.book,
        );
        cast_into(
            &mut fighter.mind,
            command,
            special,
            ctx.now,
            ctx.dice,
            ctx.book,
        );
    }
}

/// The option a character uses when its enemy tactic hooks bid, given the
/// engine's own choice `used`. A chooser with no power it can cast now
/// (`doable`) runs no hook and keeps `used`. A bid counts only when it names
/// such a power, `choose::bid_refusal` does not refuse it, and
/// `choose::bid_wins` says it replaces `used`. The highest qualifying bid
/// (`hooks::winning_bid`) replaces `used`.
fn tactic_choice<'o>(
    ctx: &ChoiceStep<'_>,
    options: &'o [(choose::Option_, Cast)],
    doable: &dyn Fn(&choose::Option_) -> bool,
    (scene, ally): (&choose::Scene, Test<'_>),
    shapes: &crate::combat::force::Shapes,
    used: Option<&'o (choose::Option_, Cast)>,
) -> Option<&'o (choose::Option_, Cast)> {
    let power = |row: u16| {
        options
            .iter()
            .find(|(option, _)| option.choice == choose::Choice::Power(row) && doable(option))
    };
    let casts = |(option, _): &(choose::Option_, Cast)| {
        matches!(option.choice, choose::Choice::Power(_)) && doable(option)
    };
    if !options.iter().any(casts) {
        return used;
    }
    // A healing power works on the living, not on droids, so a heal bid
    // needs a hurt character that is not a droid within its reach.
    let own_health = if scene.own_droid {
        1.0
    } else {
        scene.own_health
    };
    let living = |entry: &Seen| ally(entry) && !entry.droid;
    let heal_scene = choose::Scene {
        lowest_ally_health: choices::lowest_ally_health(
            ctx.sheet,
            (ctx.ps.origin, own_health),
            ctx.seen,
            &living,
            (shapes, ctx.book),
        ),
        ..*scene
    };
    let own = used.map(|(option, _)| {
        let score = choose::score_with_rules(option, scene, ctx.book);
        (option.kind == choose::Kind::Heal, choose::permille(score))
    });
    let view = tactic_view(ctx, ally);
    let option = |row: u16| power(row).map(|(option, _)| option);
    crate::hooks::winning_bid(ctx.tactics, &view, &option, &heal_scene, own, ctx.book)
        .and_then(|bid| power(bid.row))
        .or(used)
}

/// Switches feat lines or single-blade saber styles of the mind's own choice,
/// and fires a gunner's feat special when its reason holds.
fn run_feat_choice(
    fighter: &mut crate::combat::Fighter,
    command: &mut Command,
    feat_talents: &mut Vec<(SimId, u8, u16, bool)>,
    (me, sheet, ps, target, tag): (SimId, &crate::combat::Sheet, &MotionState, &Seen, &str),
    (now, dice, ready, talent_ends_step, duel): (u64, f32, bool, bool, bool),
    gun_special: Option<Special>,
    book: &rules::RuleBook,
) {
    let distance_m = math::length(math::sub(target.ps.origin, ps.origin)) * UNIT;
    let sight = choices::feat_sight(target, me, distance_m);
    let change = choices::feat_change(sheet, fighter, &sight, book)
        .filter(|_| !choose::feat_kept_with_rules(now, fighter.mind.feat_at, book));
    if let Some((line, why, change)) = change {
        match change {
            choices::FeatChange::Style(style) => fighter.saber.queued = Some(style),
            choices::FeatChange::Line(row) => {
                feat_talents.push((me, fighter.hand, row, true));
            }
        }
        fighter.mind.feat_at = now.max(1);
        choices::log_feat(tag, now, "takes", line, why);
    }
    let line = gun_special.and_then(|special| FeatLine::of(special.row()));
    let knows = |line: FeatLine| line.known(sheet).is_some();
    let why = line.and_then(|line| choose::fire_reason_with_rules(line, &sight, knows, book));
    if let (Some(line), Some(why)) = (line, why)
        && ready
        && !talent_ends_step
        && fighter.mind.cast_after <= now
    {
        let fighter_now = *fighter;
        let bar = specials::Bar::of_with_rules(sheet, &fighter_now, duel, book);
        let special = ai::choose_special_with_rules(gun_special, bar, book);
        if cast_into(&mut fighter.mind, command, special, now, dice, book) {
            let mind = &mut fighter.mind;
            mind.cast_after = mind.cast_after.max(now + book.combat.timing.round_ms);
            choices::log_feat(tag, now, "fires", line, why);
        }
    }
}

/// Whether a Force power its script or chooser picked may start now: under
/// the Advanced rules (`spaced`) while the target is out of reach, or once
/// any swing has ended and the wait since the last power is over.
fn waited_for(
    (spaced, out_of_reach): (bool, bool),
    (ps, own, target): (&MotionState, &Own, Option<&Seen>),
    (now, power_at): (u64, u64),
    book: &rules::RuleBook,
) -> bool {
    !spaced
        || pace::power_allowed(
            out_of_reach,
            own.swinging,
            target.is_some_and(|entry| {
                pace::within_reach_with_rules(&sight_of(ps, own, entry, book), book)
            }),
            now,
            power_at,
        )
}

/// A Force power started: under the Advanced rules (`spaced`) the next waits
/// a while.
fn note_power(
    spaced: bool,
    mind: &mut Mind,
    (me, own): (SimId, &Own),
    now: u64,
    book: &rules::RuleBook,
) {
    if spaced {
        let boss = own.tier == pace::Tier::Boss;
        mind.pace
            .start_power_with_rules(boss, now, &mut pace::Dice::new(now, me), book);
    }
}

/// Puts `cast` into this step's command: a power pressed with its row
/// selected, or a button held on; the next cast waits a while after it, by
/// `dice` (`minds.powers.cast_wait_ms`). Whether there was one.
fn cast_into(
    mind: &mut Mind,
    command: &mut Command,
    cast: Option<Cast>,
    now: u64,
    dice: f32,
    book: &rules::RuleBook,
) -> bool {
    let powers = &book.minds.powers;
    match cast {
        Some(Cast::Press(row)) => {
            command.buttons |= buttons::FORCE_POWER;
            command.force = row;
            mind.cast_after = now + powers.cast_wait_ms + (dice * powers.cast_spread_ms) as u64;
        }
        Some(Cast::Hold(button, ms)) => {
            (mind.hold, mind.hold_until) = (button, now + ms);
            mind.cast_after =
                now + ms + powers.hold_wait_ms + (dice * powers.cast_spread_ms) as u64;
        }
        None => return false,
    }
    true
}

/// Whether to press the style button toward `style` this step: a single
/// blade in hand that has it, not in it nor queued for it, the button let
/// go last step (one style a press).
fn wants_style(
    sheet: &crate::combat::Sheet,
    fighter: &crate::combat::Fighter,
    style: Style,
    book: &rules::RuleBook,
) -> bool {
    let kit = Kit::of_with_rules(sheet, book);
    let saber = &fighter.saber;
    kit.blade(fighter.hand).is_some_and(|blade| {
        kit.forced_style(fighter.hand).is_none()
            && kit.singles(blade).contains(&style)
            && saber.style != Some(style)
            && saber.queued != Some(style)
            && !saber.cycle_held
    })
}

/// A scene attacker's command (a passive attack: `CutsceneAttack`'s; a
/// gunner's decided blow, an assured one too): it stands facing its
/// target's chest and starts nothing, as KOTOR's scene attack plays where
/// it stands; a gunner fires each blow decided on `target` as its shots
/// (`Strike::shot_times`: as its clip fires them), the last carrying the
/// blow; a blow without them as one shot, on the step that has its bolt
/// meet the target as the blow falls due. The shot carrying a hit goes at
/// the chest, the rest past the shoulder (`world::fly` lands the blow);
/// with a pistol in each hand, each from the hand its clip fires it from.
#[allow(clippy::too_many_arguments)]
fn scene_attack(
    me: SimId,
    ps: &MotionState,
    (target, chest): (SimId, Vec3),
    strikes: &[crate::script::effects::Strike],
    blaster: Option<crate::combat::sheet::Blaster>,
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) -> Command {
    let eye = mind::eye(ps);
    let speed =
        blaster.and_then(|blaster| crate::combat::weapons::primary_with_rules(blaster, book).speed);
    let flight_ms = speed.map_or(0, |speed| {
        (math::length(math::sub(chest, eye)) / speed * 1000.0) as u64
    });
    let now_fired = |at: u64| (at..at + u64::from(msec)).contains(&now);
    // The strike fired at now, and whether this shot carries its blow.
    let shot = blaster.and_then(|_| {
        strikes
            .iter()
            .filter(|strike| strike.by.0 == me.0 && strike.target.0 == target.0)
            .find_map(|strike| {
                let count = strike.shots.times().len();
                if count == 0 {
                    return now_fired(strike.due_ms.saturating_sub(flight_ms)).then_some((
                        strike,
                        0,
                        strike.landed,
                    ));
                }
                let index = strike.shot_times().position(now_fired)?;
                Some((strike, index, strike.landed && index + 1 == count))
            })
    });
    let scenes = &book.minds.scenes;
    let miss_aside = scenes.miss_aside_m / UNIT;
    let miss_up = scenes.miss_up_m / UNIT;
    let point = match shot {
        Some((strike, index, false)) => {
            let toward = math::sub(chest, eye);
            let flat = (toward[0] * toward[0] + toward[1] * toward[1])
                .sqrt()
                .max(1.0);
            let side = if pick(strike.due_ms, me, 13 + index as u64) < 0.5 {
                -1.0
            } else {
                1.0
            };
            [
                chest[0] - toward[1] / flat * miss_aside * side,
                chest[1] + toward[0] / flat * miss_aside * side,
                chest[2] + miss_up,
            ]
        }
        _ => chest,
    };
    let (pitch, yaw) = mind::aim(eye, point);
    let mut command = mind::looking(ps, pitch, yaw);
    if let Some((strike, index, _)) = shot {
        command.buttons |= buttons::ATTACK;
        // The hand its clip fires this shot from (`Discharge::hand`): a
        // pair fires the gun the command names (`world::fire`).
        command.weapon = strike.shots.hand(index);
    }
    command
}

/// A mind with bare hands under the Advanced rules (`grabs`) grabs a
/// humanoid target below `grab::HURT_BELOW_PCT` of its health where it
/// would punch it: alt attack in place of attack (`grapples`). It never
/// grabs a healthy one, nor one in front of it (at `from`) whose ready
/// blade would parry the grab. A mind that cannot grab now (`grabs` false:
/// too little Stamina, its weapon timer running) punches instead.
fn grab_if_hurt(mut command: Command, target: &Seen, from: Vec3, grabs: bool) -> Command {
    let punches = command.buttons & buttons::ATTACK != 0;
    let parried = target.parries && !grapples::behind(&target.ps, from);
    if grabs && punches && target.hurt && !parried && !target.beast && !target.droid {
        command.buttons &= !buttons::ATTACK;
        command.holds |= crate::input::holds::GRAB;
    }
    command
}

/// An engaging melee mind's command (a gunner's is `shoot`'s, a paced blade
/// wielder's `fight`'s): a saber or melee fighter, or one with its fists
/// (`close`), routes to its target when it is farther than
/// `ai::ROUTE_BEYOND` or out of sight a moment ago, and otherwise walks in
/// and swings or punches (`mind::engage`).
///
/// In a scene (`scene`: it or its target takes part in a conversation under
/// way, so a cutscene plays its camera on them, or one holds the world)
/// KOTOR's fighters hold their ground as its combat rounds
/// do, a creature in a round not moving: they close in, then stand and fight
/// where they are, not strafing, flanking or stepping with a swing, so they
/// stay in the shot. While the world is held (`held`) its aim doesn't
/// wander either, so nothing carries it sideways.
#[allow(clippy::too_many_arguments)]
fn engage(
    mind: &mut Mind,
    me: SimId,
    ps: &MotionState,
    (target, stand_at): (&Seen, Option<Vec3>),
    (close, stop): (mind::Attack, f32),
    (now, scene, held): (u64, bool, bool),
    level: &crate::Level,
    doors: &dyn crate::walk::Ways,
    book: &rules::RuleBook,
) -> Command {
    let tasks = &book.minds.tasks;
    let apart = math::flat_distance(target.ps.origin, ps.origin);
    let seen_lately = mind
        .last_seen
        .is_some_and(|(_, when)| now < when + tasks.seen_lately_ms);
    // A scene's fighter within its blow's reach stands where it is, seen
    // lately or not: a route's walker would carry it into its target.
    let crossing_link = mind.walker.is_some_and(|w| w.is_crossing_link());
    let standing = scene && apart <= mind::STRIKE;
    if crossing_link || apart > tasks.route_beyond || (!seen_lately && !standing) {
        let profile = if held {
            collision::nav::NavProfile::Walkmesh
        } else {
            collision::nav::NavProfile::JaBox
        };
        let has_links = level.nav().is_some_and(|nav| !nav.links.is_empty());
        mind.walk_to_with_links(
            stand_at.unwrap_or(target.ps.origin),
            replan_for(stand_at, book),
            has_links,
        )
        .command_profile_with_rules(level, ps, now, doors, profile, book)
    } else {
        mind.walker = None;
        let at = mind::look_at(&target.ps, close);
        let mut command =
            mind::engage_with_rules(me, ps, mind::eye(ps), at, close, now, held, book);
        if scene {
            // Within its blow's reach it stands, swinging with no step
            // (the swing's movement keys would carry it off): the swing
            // is the one a standing fighter makes. It comes to a stop at
            // `stop` (`scene_stop`), letting go of its run as far before
            // that as it and its target, coming at it, slide.
            if apart <= book.ai.hands.strike {
                let mut toward = math::sub(ps.origin, target.ps.origin);
                toward[2] = 0.0;
                math::normalize(&mut toward);
                let coming = math::dot(target.ps.velocity, toward).max(0.0);
                let slides = crate::motion::stopping_distance(math::flat_length(ps.velocity))
                    + crate::motion::stopping_distance(coming);
                command.forward = if apart - stop > slides { 127 } else { 0 };
                command.right = 0;
            }
        } else if apart > tasks.flank_from {
            // Closing in, it bears off to one side (by its id), so several
            // come at a target from its flanks rather than in a line.
            command.right = if me.0.is_multiple_of(2) {
                tasks.flank_axis
            } else {
                -tasks.flank_axis
            };
        }
        on_the_mesh(level, ps, command, book)
    }
}

/// Where a scene's fighter attacking by `close` comes to a stop (units,
/// centre to centre): `mind::SCENE_REACH`, the spacing KOTOR's round clips
/// are made for; a creature model (`beast`), whose blows are its own strike
/// and never a round's (`strikes`), nearer where they reach less (its
/// personal space and `hitdist`), as KOTOR's creature closes until it can
/// attack. Stopped short of its blow, it stood before its foe and never
/// struck: the Upper Sewers' Gamorreans and rakghouls, 1.4 m apart. It
/// never comes nearer than its own personal space and its foe's (`spaces`,
/// metres), as KOTOR's creatures keep apart: a katarn (`perspace` 1.3 m)
/// brought to 1.4 m stood with its head through Jolee on Kashyyyk.
#[cfg(feature = "probes")]
fn scene_stop(close: mind::Attack, beast: bool, spaces: f32) -> f32 {
    scene_stop_with_rules(close, beast, spaces, &rules::DEFAULTS)
}

/// [`scene_stop`] reading a live [`rules::RuleBook`].
fn scene_stop_with_rules(
    close: mind::Attack,
    beast: bool,
    spaces: f32,
    book: &rules::RuleBook,
) -> f32 {
    let scene_reach = book.ai.hands.scene_reach_m / UNIT;
    let stop = match close {
        mind::Attack::Blow(reach) if beast => {
            scene_reach.min(mind::blow_from_with_rules(reach, book))
        }
        _ => scene_reach,
    };
    stop.max(spaces / UNIT)
}

/// `command` without its steps where they would carry the body standing as
/// `ps` off the navigation mesh it stands on: KOTOR's creatures keep to
/// their walkmesh and never step off a walkway's edge (reone's and xoreos's
/// movers stay on walkable faces). Fighting in place, a mind's strafe or
/// swing step does not leave it either: Saul Karath, swinging at the player
/// by the Leviathan bridge's rail, stepped down into the crew pit and fought
/// on from where nothing reached him.
fn on_the_mesh(
    level: &crate::Level,
    ps: &MotionState,
    command: Command,
    book: &rules::RuleBook,
) -> Command {
    if (command.forward == 0 && command.right == 0)
        || !crate::walk::on_mesh_with_rules(level, ps.origin, book)
    {
        return command;
    }
    let ledge_ahead = crate::motion::HALF_WIDTH + book.minds.tasks.ledge_margin;
    let yaw = math::short_to_degrees(command.angles[1].wrapping_add(ps.view_offset[1]));
    let (sin, cos) = math::sin_cos_deg(yaw);
    let (forward, right) = (f32::from(command.forward), f32::from(command.right));
    // JA's forward is (cos, sin) of the yaw, its right (sin, −cos).
    let way = [cos * forward + sin * right, sin * forward - cos * right];
    let length = math::flat_length([way[0], way[1], 0.0]);
    let ahead = [
        ps.origin[0] + way[0] / length * ledge_ahead,
        ps.origin[1] + way[1] / length * ledge_ahead,
        ps.origin[2],
    ];
    if crate::walk::on_mesh_with_rules(level, ahead, book) {
        command
    } else {
        Command {
            forward: 0,
            right: 0,
            ..command
        }
    }
}

/// Whether stepping to `ahead` (units) stays inside every non-trap, non-exit
/// `OnExit` trigger (such as Dxun's Mandalorian battle circle `tr_circle`)
/// that currently contains both the fighter at `origin` and its `target`.
fn ring_allows(level: &crate::Level, origin: Vec3, target: Vec3, ahead: Vec3) -> bool {
    let Some(module) = level.module() else {
        return true;
    };
    let origin = math::scale(origin, UNIT);
    let target = math::scale(target, UNIT);
    let ahead = math::scale(ahead, UNIT);
    let nav = level.nav().map(|nav| &**nav);
    for placement in &module.placements {
        let crate::module::Placement::Own(facts) = placement else {
            continue;
        };
        if facts.kind != crate::module::ObjectKind::Trigger
            || facts.trap.is_some()
            || facts.exit().is_some()
            || crate::script::Hook::Exit.of(facts).is_none()
        {
            continue;
        }
        if facts.contains(origin, nav) && facts.contains(target, nav) && !facts.contains(ahead, nav)
        {
            return false;
        }
    }
    true
}

/// Keeps a fighting mind from voluntarily walking, strafing or sliding out
/// of an `OnExit` ring trigger that holds both it and its target, while
/// leaving external knockback velocity free to push it out.
fn inside_exit_triggers(
    level: &crate::Level,
    ps: &MotionState,
    target: Vec3,
    command: Command,
    book: &rules::RuleBook,
) -> Command {
    if command.forward == 0 && command.right == 0 {
        return command;
    }
    let ledge_ahead = crate::motion::HALF_WIDTH + book.minds.tasks.ledge_margin;
    let yaw = math::short_to_degrees(command.angles[1].wrapping_add(ps.view_offset[1]));
    let (sin, cos) = math::sin_cos_deg(yaw);
    let (forward, right) = (f32::from(command.forward), f32::from(command.right));
    let way = [cos * forward + sin * right, sin * forward - cos * right];
    let length = math::flat_length([way[0], way[1], 0.0]);
    let step = ledge_ahead + crate::motion::stopping_distance(math::flat_length(ps.velocity));
    let ahead = [
        ps.origin[0] + way[0] / length * step,
        ps.origin[1] + way[1] / length * step,
        ps.origin[2],
    ];
    if ring_allows(level, ps.origin, target, ahead) {
        command
    } else {
        Command {
            forward: 0,
            right: 0,
            ..command
        }
    }
}

/// What a gunner fights with (`shoot`).
#[derive(Clone, Copy)]
struct Gun {
    /// Its weapon's reach (units: KOTOR's `maxattackrange`).
    reach: f32,
    blaster: crate::combat::sheet::Blaster,
    /// A pistol in each hand (`combat::pair`).
    pair: bool,
    ally: bool,
    /// In a scene: it holds its ground.
    still: bool,
}

/// Whether a gunner standing at `(origin, eye_height)` aiming at `chest`
/// has both line of sight from its eye and a clear bolt path from its
/// muzzle(s) (`firing::hand_muzzle`, with `spec.half_size`) to the
/// target's body.
fn shot_clear(
    level: &crate::Level,
    states: Option<&[u8]>,
    (origin, eye_height): (Vec3, f32),
    chest: Vec3,
    (blaster, pair): (crate::combat::sheet::Blaster, bool),
    book: &rules::RuleBook,
) -> bool {
    let eye = [origin[0], origin[1], origin[2] + eye_height];
    if !level.sees(states, eye, chest) {
        return false;
    }
    let spec = crate::combat::weapons::primary_with_rules(blaster, book);
    if spec.speed.is_none() {
        // Hitscan blasters (disruptors) fire from the eye.
        return true;
    }
    let (pitch, yaw) = mind::aim(eye, chest);
    let (forward, right, up) = math::angle_vectors([pitch, yaw, 0.0]);
    let [f, r_base, u] = spec.muzzle;
    let dist = math::length(math::sub(chest, eye));
    let travel = (dist - f - crate::motion::HALF_WIDTH).max(0.0);
    let half = spec.half_size * UNIT;
    let extents = collision::Extents {
        mins: [-half; 3],
        maxs: [half; 3],
    };
    let hands: &[u8] = if pair { &[0, 1] } else { &[0] };
    for &hand in hands {
        let r = if hand == 1 { -r_base } else { r_base };
        let muzzle = math::add(
            math::add(math::mad(eye, f, forward), math::scale(right, r)),
            math::scale(up, u),
        )
        .map(f32::round_ties_even);
        if !level.sees(states, eye, muzzle) {
            return false;
        }
        let end = math::mad(muzzle, travel, forward);
        let trace = level.with(states, |world| {
            world.trace(
                math::scale(muzzle, UNIT),
                math::scale(end, UNIT),
                &extents,
                collision::Contents::SOLID,
            )
        });
        if !super::level::unobstructed(&trace) {
            return false;
        }
    }
    true
}

/// A gunner's command against `target`, paced as JA's troopers are
/// (`combat::troop`): beyond its weapon's reach it routes in (KOTOR's
/// `maxattackrange`, I22 section 7); within it, it stands, faces its
/// target's chest squarely and fires on its spacing while it has a clear
/// shot from eye and muzzle (`shot_clear`). On its think ticks it settles
/// its aim and, every few seconds (`ai.gunners.sight_check_ms`), checks it
/// still has a clear shot; when it does not it runs for a spot that does
/// (`spot_for`), firing on the way once its shot is clear, and stands
/// there, holding its fire a moment as it settles. JA's troopers also move
/// off a near enemy; KOTOR's gunner holds its ground against a blade
/// instead (one that backed off, Calo Nord at the krayt's cave, could never
/// be caught; the Rakatan guard droid in Dantooine's ruins kept a party in
/// its fight three minutes so), and so does this one. In a scene, it holds
/// its ground.
#[allow(clippy::too_many_arguments)]
fn shoot(
    mind: &mut Mind,
    me: SimId,
    ps: &MotionState,
    target: &Seen,
    gun: Gun,
    (now, msec): (u64, u32),
    (level, states, doors): (&crate::Level, Option<&[u8]>, &dyn crate::walk::Ways),
    (visible, others): (&dyn Fn(Vec3, Vec3) -> bool, &[Vec3]),
    book: &rules::RuleBook,
) -> Command {
    let gunners = &book.ai.gunners;
    let thinking = (now + u64::from(me.0) * 53) % book.ai.tempo.think_ms < u64::from(msec);
    let eye = mind::eye(ps);
    let chest = target.chest();
    let apart = math::flat_distance(target.ps.origin, ps.origin);
    let mut dice = pace::Dice::new(now, me);
    let troop = &mut mind.troop;
    if thinking {
        troop.rate_with_rules(target.id.0, gun.ally, &mut dice, book);
        troop.sees = shot_clear(
            level,
            states,
            (ps.origin, ps.eye_height),
            chest,
            (gun.blaster, gun.pair),
            book,
        );
        let aim = &book.ai.gunners.aim;
        let change = if troop.sees { aim.settle } else { aim.lose };
        troop.adjust_aim_with_rules(change, now, &mut dice, book);
        let [least, most] = gunners.sight_check_ms;
        if troop.spot.is_none()
            && !gun.still
            && apart <= gun.reach
            && Troop::due(&mut troop.sight_check_at, now, (least, most), &mut dice)
            && !troop.sees
        {
            let clear = |at: Vec3| {
                shot_clear(
                    level,
                    states,
                    (at, ps.eye_height),
                    chest,
                    (gun.blaster, gun.pair),
                    book,
                )
            };
            troop.spot = spot_for(
                level,
                ps,
                target,
                SpotChecks {
                    visible,
                    clear: &clear,
                    others,
                },
                doors,
                book,
            );
        }
    }
    let has_links = level.nav().is_some_and(|nav| !nav.links.is_empty());
    let crossing_link = mind.walker.is_some_and(|w| w.is_crossing_link());
    let spot_reached = gunners.spots.reached * crate::walk::REACHED;
    let step = if crossing_link {
        let goal = mind.walker.map_or(target.ps.origin, |w| w.goal);
        Some(
            mind.walk_to_with_links(goal, spot_reached, has_links)
                .command_with_rules(level, ps, now, doors, book),
        )
    } else {
        match mind.troop.spot {
            Some(spot) if math::flat_distance(spot, ps.origin) > spot_reached => {
                let step = mind
                    .walk_to_with_links(spot, spot_reached, has_links)
                    .command_with_rules(level, ps, now, doors, book);
                // No way there: it stands where it is.
                if mind.walker.is_some_and(|walker| walker.waypoint.is_none()) {
                    mind.troop.spot = None;
                    None
                } else {
                    Some(step)
                }
            }
            Some(_) => {
                // There: it settles before it fires (`attackDelay`).
                let troop = &mut mind.troop;
                troop.spot = None;
                let [least, most] = gunners.settle_ms;
                troop.shot_at = troop.shot_at.max(now + dice.ms(least, most));
                None
            }
            None if apart > gun.reach => Some(
                mind.walk_to_with_links(
                    target.ps.origin,
                    gun.reach * gunners.replan_share,
                    has_links,
                )
                .command_with_rules(level, ps, now, doors, book),
            ),
            None => None,
        }
    };
    if step.is_none() {
        mind.walker = None;
    }
    let troop = &mut mind.troop;
    // It faces its target while it sees it, else the way it goes.
    let (pitch, yaw) = match step {
        Some(step) if !troop.sees => (
            0.0,
            math::short_to_degrees(step.angles[1].wrapping_add(ps.view_offset[1])),
        ),
        _ => mind::aim(eye, chest),
    };
    let (pitch, yaw) = mind::turned(ps, (pitch, yaw), book.ai.tempo.gun_turn_rate, msec);
    let (forward, right) = step.map_or((0, 0), |step| crate::walk::rebased(ps, &step, yaw));
    let mut command = Command {
        forward,
        right,
        up: step.map_or(0, |step| step.up),
        ..mind::looking(ps, pitch, yaw)
    };
    let walking_in = apart > gun.reach && troop.spot.is_none();
    let refire = crate::combat::weapons::primary_with_rules(gun.blaster, book).refire_ms;
    if troop.sees
        && !walking_in
        && mind::turn(ps.view[1], yaw).abs() < mind::FIRE_CONE
        && troop.fire_with_rules((gun.blaster, gun.pair), refire, now, &mut dice, book)
    {
        command.buttons |= buttons::ATTACK;
    }
    command
}

/// Visibility, muzzle clearance, and ally occupancy checks for [`spot_for`].
struct SpotChecks<'a> {
    visible: &'a dyn Fn(Vec3, Vec3) -> bool,
    clear: &'a dyn Fn(Vec3) -> bool,
    others: &'a [Vec3],
}

/// Where a gunner at `ps` makes for to fight `target` from
/// (JA's NPCs pick a combat point; KOTOR's areas have no combat points, so spots
/// round it stand in for them): the nearest where a body stands on the
/// navigation mesh, no nearer `target` than `troop::AVOID`, not taken by
/// another (`others`, a body's width and a half), with a clear shot (`clear`)
/// and which a way leads to; one `target` cannot see the middle of first
/// (cover), else any. If no spot passes the avoidance check (e.g. a narrow
/// doorway or close-quarters fight), falls back to a close sidestep or any
/// unobstructed spot not taken by another.
fn spot_for(
    level: &crate::Level,
    ps: &MotionState,
    target: &Seen,
    checks: SpotChecks<'_>,
    doors: &dyn crate::walk::Ways,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let SpotChecks {
        visible,
        clear,
        others,
    } = checks;
    let from = ps.origin;
    let ring = ring_spots(level, from, f32::MAX, book);
    let taken = book.ai.gunners.spots.taken * 2.0 * crate::motion::HALF_WIDTH;
    let open = |at: &Vec3| {
        others
            .iter()
            .all(|other| math::flat_distance(*other, *at) > taken)
    };
    let spots: Vec<Vec3> = ring
        .iter()
        .copied()
        .filter(|at| math::flat_distance(*at, target.ps.origin) >= book.ai.gunners.spots.avoid)
        .filter(open)
        .collect();
    let covered = |at: &Vec3| !visible(mind::eye(&target.ps), *at);
    let routed =
        |at: &Vec3| crate::walk::route_ways_with_rules(level, from, *at, doors, book).is_some();
    spots
        .iter()
        .find(|at| clear(**at) && covered(at) && routed(at))
        .or_else(|| spots.iter().find(|at| clear(**at) && routed(at)))
        .copied()
        .or_else(|| {
            let sidestep = book.ai.gunners.spots.rings[0] * 0.5;
            ring_at(level, from, sidestep, book)
                .into_iter()
                .chain(ring)
                .filter(open)
                .find(|at| clear(*at) && routed(at))
        })
}

/// Standable spots on a 16-direction circle of radius `far` (units) round `from`.
fn ring_at(level: &crate::Level, from: Vec3, far: f32, book: &rules::RuleBook) -> Vec<Vec3> {
    (0..16)
        .map(|k| {
            let (sin, cos) = math::sin_cos_deg(22.5 * k as f32);
            [from[0] + cos * far, from[1] + sin * far, from[2]]
        })
        .map(|at| crate::walk::on_floor_with_rules(level, at, book))
        .filter(|at| crate::walk::stands_with_rules(level, *at, book))
        .collect()
}

/// The spots a body at `from` may make for, on the rings round it that are no
/// farther than `within` (units): where a body stands on the navigation mesh,
/// nearest ring first.
fn ring_spots(level: &crate::Level, from: Vec3, within: f32, book: &rules::RuleBook) -> Vec<Vec3> {
    book.ai
        .gunners
        .spots
        .rings
        .iter()
        .copied()
        .filter(|&far| far <= within)
        .flat_map(|far| ring_at(level, from, far, book))
        .collect()
}

/// Where a creature at `ps` hides from `target` (`perch::hide`): the nearest
/// spot within `reach.hide_within` that a way leads to and that `target`
/// cannot see (`visible`); with none, the one a way leads to that is
/// farthest from `target`.
fn hide_spot(
    level: &crate::Level,
    ps: &MotionState,
    target: &Seen,
    visible: &dyn Fn(Vec3, Vec3) -> bool,
    doors: &dyn crate::walk::Ways,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let routable: Vec<Vec3> =
        ring_spots(level, ps.origin, book.ai.duelling.reach.hide_within, book)
            .into_iter()
            .filter(|at| {
                crate::walk::route_ways_with_rules(level, ps.origin, *at, doors, book).is_some()
            })
            .collect();
    let hidden = |at: &Vec3| !visible(mind::eye(&target.ps), [at[0], at[1], at[2] + ps.eye_height]);
    routable.iter().find(|at| hidden(at)).copied().or_else(|| {
        routable.iter().copied().max_by(|a, b| {
            math::flat_distance(*a, target.ps.origin)
                .total_cmp(&math::flat_distance(*b, target.ps.origin))
        })
    })
}

/// What a blade wielder's mind knows of itself (`fight`).
struct Own {
    saber_move: crate::combat::saber::Move,
    busy: bool,
    pain_until: u64,
    health: f32,
    ally: bool,
    /// The Advanced rules play (`SaberRules::duel`).
    duel: bool,
    id: SimId,
    /// Its Stamina, its tier and whether it is in a saber lock.
    points: i32,
    tier: pace::Tier,
    /// What its kata costs (none when it has none) and whether it knows
    /// Force Push.
    kata_cost: Option<i32>,
    knows_push: bool,
    /// Its body can jump (a creature model has no jump clip), it has Force
    /// points, and it holds a blaster.
    can_jump: bool,
    has_force: bool,
    gunner: bool,
    /// It has had its moment of awareness of its enemy (`ai::reaction_ms`).
    aware: bool,
    /// A Force Push it can start now (it is aware of its enemy and no power
    /// of its own is waiting or held), and how far it reaches.
    push: Option<(Cast, f32)>,
    locked: bool,
    ducked: bool,
    ready: bool,
    /// On the ground, not floored and not in a lock.
    free: bool,
    /// Its legs or torso play a kick.
    kicking: bool,
    /// Its saber style, what its lunge costs, whether its own attack is under
    /// way, and whether another fighter charges at its target.
    style: Option<crate::combat::saber::Style>,
    lunge_cost: i32,
    swinging: bool,
    others_charge: bool,
    /// It turns bolts (`shots::deflects`), and a bolt from its target is on
    /// its way to it.
    deflects: bool,
    bolt_incoming: bool,
    /// Its target, a gun, aims at it.
    aimed_at: bool,
    /// It is a companion that takes the Boss chance and the Boss wait
    /// (`pace::veteran`).
    veteran: bool,
    /// It starts no escape, and a special move only as a Boss
    /// (`pace::Sight::restrained`).
    restrained: bool,
    /// Its older bar now (hundredths) and the bar's size (whole points).
    older: i32,
    pool: u16,
    /// What its cartwheel costs under the Advanced rules (Stamina).
    side_cost: i32,
    /// How far a grenade near it lies to its right (units), if one does.
    grenade: Option<f32>,
    /// It runs fast enough to roll, and a roll or a cartwheel of its own
    /// plays.
    running: bool,
    rolling: bool,
    /// Its weapon is drawn.
    drawn: bool,
}

/// Whether a swing (an attack, its start or its transition) is under way.
fn swing_under_way(swing: crate::combat::saber::Move) -> bool {
    swing.attack() || swing.start() || swing.transition()
}

/// How far (units) from the spot below a target's perch a creature makes
/// the last steps to it straight, not along a route.
const LAST_STEPS: f32 = 96.0;

/// How near (units) a creature stands to the spot it strikes up from before
/// it stands still.
const STAND_AT: f32 = 4.0;

/// How far a goal moves before a walk is planned again: a spot below a
/// target's perch (`stand_at`) is a goal of its own, a little way from the
/// target's.
fn replan_for(stand_at: Option<Vec3>, book: &rules::RuleBook) -> f32 {
    if stand_at.is_some() {
        1.0
    } else {
        book.minds.tasks.replan
    }
}

/// A blade wielder's command against `target`, paced as JA's Jedi minds
/// are (`combat::pace`): it decides on its think ticks (`pace::THINK_MS`,
/// at its own moment), holding its keys between them, and turns its view
/// at `pace::TURN_RATE`. With no straight way to its target
/// (`walk::straight`), or having lost sight of it a moment, it hunts along a route
/// at a run, facing the way it goes; else it faces its target's eyes and
/// advances, holds or backs off by its aggression, the keys the walker's
/// way toward the target turned to its facing (reversed backing off).
#[allow(clippy::too_many_arguments)]
fn fight(
    mind: &mut Mind,
    me: SimId,
    ps: &MotionState,
    own: &Own,
    (target, aloft): (&Seen, perch::Plan),
    (now, msec): (u64, u32),
    level: &crate::Level,
    doors: &dyn crate::walk::Ways,
    book: &rules::RuleBook,
) -> Command {
    let tempo = &book.ai.tempo;
    let (stand_at, atop) = (aloft.stand_at(), aloft == perch::Plan::Atop);
    // Striking up at a target on a perch it walks to the floor beside it.
    let goal = stand_at.unwrap_or(target.ps.origin);
    let replan = replan_for(stand_at, book);
    if atop {
        // A body walking a route passes through the perch's shape and falls
        // off it: on the perch it walks by its keys.
        mind.walker = None;
        mind.pace.hunting = false;
    }
    let crossing_link = mind.walker.is_some_and(|w| w.is_crossing_link());
    if crossing_link {
        // Finding 20: while crossing a link (`AlignAndRunUp` or `InTransit`),
        // force `hunting = true` so rolls, evades, circles, and sidesteps
        // never bypass ledge or duel-ring guards.
        mind.pace.hunting = true;
        mind.pace.keys = pace::Keys::default();
        mind.pace
            .end_charge_with_rules(now, &mut pace::Dice::new(now, me), book);
    }
    let thinking = (now + u64::from(me.0) * 53) % tempo.think_ms < u64::from(msec);
    if thinking && !crossing_link {
        // On the perch itself no mesh lies under it: the target is straight
        // ahead.
        let straight = atop || crate::walk::straight_with_rules(level, ps.origin, goal, book);
        let seen_lately = mind
            .last_seen
            .is_some_and(|(_, when)| now < when + book.ai.blades.seen_lately_ms);
        mind.pace.hunting = !straight || !seen_lately;
        if mind.pace.hunting {
            mind.pace.keys = pace::Keys::default();
            mind.pace
                .end_charge_with_rules(now, &mut pace::Dice::new(now, me), book);
        }
    }
    let has_links = level.nav().is_some_and(|nav| !nav.links.is_empty());
    if mind.pace.hunting {
        let step = mind
            .walk_to_with_links(goal, replan, has_links)
            .command_with_rules(level, ps, now, doors, book);
        let looks = math::short_to_degrees(step.angles[1].wrapping_add(ps.view_offset[1]));
        let (pitch, yaw) = mind::turned(ps, (0.0, looks), tempo.turn_rate, msec);
        let (forward, right) = crate::walk::rebased(ps, &step, yaw);
        return Command {
            forward,
            right,
            up: step.up,
            ..mind::looking(ps, pitch, yaw)
        };
    }
    let face = mind::aim(mind::eye(ps), mind::eye(&target.ps));
    let mv = own.saber_move;
    let turn_rate = if mv.attack() || mv.special() {
        tempo.swing_turn_rate
    } else if mv.bounce() || mv.broken() || mv.parry() || mv.knockaway() {
        tempo.recover_turn_rate
    } else {
        tempo.turn_rate
    };
    let (pitch, yaw) = mind::turned(ps, face, turn_rate, msec);
    if thinking {
        let sight = sight_of(ps, own, target, book);
        let ledge_ahead = crate::motion::HALF_WIDTH + book.minds.tasks.ledge_margin;
        // The floor beside a perch ends at the edge of the crate's hole in
        // the mesh, where it stands to strike up. On the perch no mesh lies
        // under it: it keeps to the top it stands on.
        let clear = |forward: i8, right: i8| {
            let mesh_clear = stand_at.is_some()
                || if atop {
                    crate::walk::way_aloft_with_rules(level, ps, forward, right, book)
                } else {
                    crate::walk::way_clear_with_rules(level, ps, forward, right, book)
                };
            if !mesh_clear || (forward == 0 && right == 0) {
                return mesh_clear;
            }
            let (sin, cos) = math::sin_cos_deg(ps.view[1]);
            let (f, r) = (f32::from(forward), f32::from(right));
            let way = [cos * f + sin * r, sin * f - cos * r];
            let length = math::flat_length([way[0], way[1], 0.0]);
            let ahead = [
                ps.origin[0] + way[0] / length * ledge_ahead,
                ps.origin[1] + way[1] / length * ledge_ahead,
                ps.origin[2],
            ];
            ring_allows(level, ps.origin, target.ps.origin, ahead)
        };
        let mut dice = pace::Dice::new(now, me);
        let (way, reaction) = mind
            .pace
            .decide_with_rules(&sight, now, &mut dice, &clear, book);
        let (forward, right) = match way {
            Way::Hold => (0, 0),
            Way::Advance | Way::Retreat => {
                // A charge runs straight at its target.
                let near_spot =
                    stand_at.filter(|spot| math::flat_distance(ps.origin, *spot) <= LAST_STEPS);
                let step = if mind.pace.charging() || atop {
                    crate::walk::toward(ps, target.ps.origin)
                } else if let Some(spot) = near_spot {
                    // The last steps to the edge of the floor are its own.
                    mind.walker = None;
                    crate::walk::toward(ps, spot)
                } else {
                    let step = mind
                        .walk_to_with_links(goal, replan, has_links)
                        .command_with_rules(level, ps, now, doors, book);
                    if mind.walker.is_some_and(|w| w.is_crossing_link()) {
                        // Entering a link crossing on this think tick: switch
                        // straight into hunting mode so `pace::finish_with_rules`
                        // never rolls or sidesteps off the ledge (Finding 20).
                        mind.pace.hunting = true;
                        mind.pace.keys = pace::Keys::default();
                        mind.pace.end_charge_with_rules(now, &mut dice, book);
                        let looks =
                            math::short_to_degrees(step.angles[1].wrapping_add(ps.view_offset[1]));
                        let (pitch, yaw) = mind::turned(ps, (0.0, looks), tempo.turn_rate, msec);
                        let (forward, right) = crate::walk::rebased(ps, &step, yaw);
                        return Command {
                            forward,
                            right,
                            up: step.up,
                            ..mind::looking(ps, pitch, yaw)
                        };
                    }
                    step
                };
                let (forward, right) = crate::walk::rebased(ps, &step, yaw);
                if way == Way::Retreat {
                    (forward.saturating_neg(), right.saturating_neg())
                } else {
                    (forward, right)
                }
            }
        };
        // JA reads its enemy's side off its own angles taken for a point
        // (QUIRKS.md Q-0160).
        let (_, side, _) = math::angle_vectors([0.0, ps.view[1], 0.0]);
        let from_foe = math::dot(side, math::sub(target.ps.origin, [0.0, ps.view[1], 0.0]));
        let keys = pace::Keys {
            forward,
            right,
            ..pace::Keys::default()
        };
        let turn = mind::turn(face.1, ps.view[1]);
        mind.pace.finish_with_rules(
            keys, &sight, reaction, now, &mut dice, &clear, turn, from_foe, book,
        );
    }
    let keys = mind.pace.keys;
    let mut command = Command {
        forward: keys.forward,
        right: keys.right,
        ..mind::looking(ps, pitch, yaw)
    };
    if keys.walk {
        command.walk_with_rules(book);
    }
    // Jump counts as pressed from `movement.keys.jump_axis`, a crouch at any
    // value below 0.
    command.up = if keys.up > 0 { i8::MAX } else { keys.up };
    // A leap or a jump attack is chosen while the body rises just off the
    // ground, so attack goes down on the tick the jump has begun.
    let rising = ps.ground.is_none() && ps.velocity[2] > 0.0;
    if keys.attack && (keys.up <= 0 || rising) {
        command.buttons |= buttons::ATTACK;
    }
    if keys.alt {
        command.other_mode();
    }
    if keys.kick {
        command.holds |= crate::input::holds::KICK;
    }
    // Below a target's perch it steps to the edge of the floor, whatever its
    // swing's keys say, and stands there and swings.
    if let Some(spot) = stand_at {
        let apart = math::flat_distance(ps.origin, spot);
        if apart <= STAND_AT {
            command.forward = 0;
            command.right = 0;
        } else if apart <= LAST_STEPS {
            (command.forward, command.right) =
                crate::walk::rebased(ps, &crate::walk::toward(ps, spot), yaw);
        }
    }
    command
}

/// Where the nearest grenade near a fighter `me` at `origin` lies at `now`:
/// one that someone else threw, that rests or falls, within
/// `ai.choices.escapes.grenade_within_m` of it on the flat.
fn grenade_near<'a>(
    missiles: impl IntoIterator<Item = &'a crate::combat::Missile>,
    me: SimId,
    origin: Vec3,
    now: u64,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let within = book.ai.choices.escapes.grenade_within_m / UNIT;
    missiles
        .into_iter()
        .filter(|missile| missile.owner != me)
        .filter(|missile| {
            missile
                .lob
                .is_some_and(|lob| lob.resting || missile.velocity_at(now)[2] <= 0.0)
        })
        .map(|missile| missile.at(now))
        .map(|at| (math::flat_distance(at, origin), at))
        .filter(|(apart, _)| *apart <= within)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, at)| at)
}

/// What a blade wielder at `ps` sees of `target` on a think (`pace::Sight`).
fn sight_of(ps: &MotionState, own: &Own, target: &Seen, book: &rules::RuleBook) -> pace::Sight {
    let speed = |velocity: Vec3| math::length(velocity);
    let unit = |mut v: Vec3| {
        math::normalize(&mut v);
        v
    };
    let lead = math::mad(
        target.ps.origin,
        book.ai.blades.lead_ms / 1000.0,
        target.ps.velocity,
    );
    let toward = math::sub(lead, ps.origin);
    let gap = math::length(toward) - pace::tip_with_rules(book);
    let toward = unit(toward);
    // Its view (`InFOV`).
    let (pitch, yaw) = mind::aim(ps.origin, target.ps.origin);
    let [across, up] = book.ai.blades.view;
    let in_view = mind::turn(yaw, ps.view[1]).abs() <= across && pitch.abs() <= up;
    let me_to_it = unit(math::sub(target.ps.origin, ps.origin));
    let it_to_me = math::scale(me_to_it, -1.0);
    let closing = if speed(ps.velocity) > 1.0 {
        Some(math::dot(me_to_it, ps.velocity))
    } else if speed(target.ps.velocity) > 1.0 {
        Some(math::dot(it_to_me, target.ps.velocity))
    } else {
        None
    };
    let moving = speed(target.ps.velocity) > 1.0;
    let coming = if moving {
        math::dot(unit(target.ps.velocity), it_to_me)
    } else {
        let (ahead, ..) = math::angle_vectors(target.ps.view);
        math::dot(ahead, it_to_me)
    };
    let (ahead, ..) = math::angle_vectors(ps.view);
    let swing = own.saber_move;
    let receding = pace::moving_away_with_rules(target.ps.velocity, me_to_it, book);
    // The target's speed away from it and across, on the flat.
    let flat = |v: Vec3| [v[0], v[1], 0.0];
    let foe_away = math::dot(flat(target.ps.velocity), flat(me_to_it));
    let foe_around = math::length(math::sub(
        flat(target.ps.velocity),
        math::scale(flat(me_to_it), foe_away),
    ));
    let (target_ahead, ..) = math::angle_vectors(target.ps.view);
    pace::Sight {
        foe: target.id,
        gap,
        in_view,
        closing,
        arms: target.arms,
        swinging: target.swinging,
        grounded: target.ps.ground.is_some(),
        moving,
        coming,
        facing: math::dot(ahead, toward),
        busy: own.busy,
        ally: own.ally,
        duel: own.duel,
        ranged: matches!(target.arms, pace::Arms::Gun { .. }),
        deflects: own.deflects,
        shot_at: if own.aimed_at { target.shot_at } else { 0 },
        bolt_incoming: own.bolt_incoming,
        receding,
        blocking: target.blocking,
        tired: target.tired,
        reeling: target.reeling,
        facing_away: math::dot(target_ahead, it_to_me) < 0.0,
        special: target.special,
        foe_bounced: target.swing_bounced && target.target == Some(own.id),
        own_points: own.points,
        tier: own.tier,
        own_lock: own.locked,
        own_ducked: own.ducked,
        own_ready: own.ready,
        own_free: own.free,
        own_kicking: own.kicking,
        style: own.style,
        kata_cost: own.kata_cost,
        lunge_cost: own.lunge_cost,
        knows_push: own.knows_push,
        push_reach: own.push.map_or(0.0, |(_, reach)| reach),
        aware: own.aware,
        own_swinging: own.swinging,
        other_charging: own.others_charge,
        health: own.health,
        saber_move: swing as u8,
        bounced: swing.bounce(),
        broken: swing.broken(),
        parried: swing.parry(),
        pain_until: own.pain_until,
        veteran: own.veteran,
        restrained: own.restrained,
        older: own.older,
        pool: own.pool,
        side_cost: own.side_cost,
        can_jump: own.can_jump,
        grenade: own.grenade,
        own_running: own.running,
        own_rolling: own.rolling,
        own_drawn: own.drawn,
        foe_away,
        foe_around,
        foe_disabled: target.stunned || target.floored,
        foe_hit_at: target
            .hit_by
            .filter(|(by, _)| *by == own.id)
            .map_or(0, |(_, at)| at),
    }
}

/// The round a melee fighter begins on `target` (KOTOR's combat round), if
/// it has none under way (`strikes`: the blows waiting): its attack roll
/// (`damage::odds`, `combat::check`: d20 + attack bonus against the
/// target's defence, a natural 20 always hits and a 1 always misses; a
/// critical as every hit's, `damage::critical`), the hit's damage as every
/// weapon hit's (`damage::weapon_roll`, `damage::weapon_damage`: the target's
/// guards and toughness, sneak attacks aside), and its clips as K1's
/// executable picks them (`combat::rounds`): the swing of its feat (`feat`,
/// a talent its script uses) or of its round's set, the target's answer to
/// it from `combatanimations.2da`, and the blow landing at the swing's
/// `hit1`. It attacks once a round: its next swing a round after its last
/// began (`swung_at`), and half a round after its target's waiting one
/// began, so the two alternate as a duel's attacks do. The dice are
/// the mind's own hash (`pick`), not the sim's stream: minds draw nothing.
/// The executable rerolls a choreographed swing that repeats either of the
/// attacker's last two; this draw does not [verify how often it shows].
fn begin_round<'a>(
    me: SimId,
    ((sheet, beast), feat, swung_at): (
        (&crate::combat::sheet::Sheet, bool),
        Option<u16>,
        Option<u64>,
    ),
    target: &Seen,
    strikes: impl Iterator<Item = &'a crate::script::effects::Strike> + Clone,
    (now, game): (u64, crate::combat::passive::Game),
    table: &crate::combat::rounds::Table,
    book: &rules::RuleBook,
) -> Option<crate::script::effects::Strike> {
    use crate::combat::damage;
    use crate::combat::rounds::{Answer, HALF_ROUND_MS, NONE, Side};
    use crate::script::effects::Strike;
    let (by, at) = (ObjectId(me.0), ObjectId(target.id.0));
    if strikes.clone().any(|strike| strike.by == by) {
        return None;
    }
    let half = u64::from(HALF_ROUND_MS);
    let answering = strikes
        .filter(|strike| strike.by == at && strike.target == by && strike.animation != 0)
        .map(|strike| strike.starts_ms() + half)
        .max();
    let begins = [Some(now), answering, swung_at.map(|at| at + 2 * half)]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(now);
    let weapon = crate::combat::forms::weapon_with_rules(sheet, sheet.main_weapon(), book);
    let defending =
        crate::combat::forms::defending_with_rules(&target.sheet, target.target == Some(me), book);
    let die = |salt: u64, sides: u8| {
        1 + ((pick(now, me, salt) * f32::from(sides)) as i64).min(i64::from(sides) - 1)
    };
    let mut salt = 30;
    let mut next = |sides: u8| {
        salt += 1;
        die(salt, sides)
    };
    let odds = damage::odds_with_rules(sheet, &weapon, &defending, game, book);
    let roll = die(21, 20);
    // An assured hit (`EffectAssuredHit`) lands whatever the roll.
    let assured = sheet.flags & crate::combat::sheet::flags::ASSURED_HIT != 0;
    let landed = assured || crate::combat::check(roll as i32, odds.0, odds.1);
    let confirm = damage::confirming_with_rules(sheet, odds, book);
    let critical = landed
        && damage::critical(roll, &weapon, &defending, Some(confirm), &mut || {
            die(22, 20)
        });
    let rolled = damage::weapon_roll_with_rules(&weapon, Some(sheet), &mut next, book);
    let (hurt, _) = damage::weapon_damage_with_rules(
        &weapon,
        Some(sheet),
        &target.sheet,
        rolled,
        critical,
        0,
        game,
        &mut next,
        book,
    );
    let damage = i32::try_from(hurt).unwrap_or(i32::MAX);
    let sides = (
        Side {
            sheet,
            creature: beast,
        },
        Side {
            sheet: &target.sheet,
            creature: target.beast,
        },
    );
    let swing = table.swing(sides, feat, |count| die(23, count) as u8)?;
    Some(Strike {
        target: at,
        by,
        amount: crate::script::effects::amount(damage),
        due_ms: begins + u64::from(table.hit_ms(swing).unwrap_or(HALF_ROUND_MS)),
        assured: false,
        landed,
        animation: swing,
        answer: table
            .answer(swing, Answer::of_round(landed, sides.1), sides.1)
            .unwrap_or(NONE),
        hit_ms: table.hit_ms(swing).unwrap_or(HALF_ROUND_MS),
        began: false,
        shots: Default::default(),
    })
}

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use probes::{battle_ring_probes, probes, tactic_probes};
