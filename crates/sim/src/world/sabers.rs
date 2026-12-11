//! The step's blades (`docs/COMBAT.md`), after
//! the moves and the shots, before the bolts fly: what the server does
//! with every saber each frame, once per tick.
//!
//! 1. **Pose** (everywhere): each character's copy of the server's skeleton
//!    follows its animations (`blades::Posed`), frozen on its frame in a
//!    lock.
//! 2. **Place** (everywhere): the blades of a lit weapon in hand, when
//!    anyone else or a bolt is near enough to matter (`NEAR`, `BOLT_NEAR`;
//!    the rest keep their last place, which goes stale), from the pose;
//!    each with where it was a tick ago (its trail, if fresh).
//! 3. **Swings** (everywhere): a new move starts a new swing; what the old
//!    one still owed is delivered (on the authority).
//! 4. On the authority and in replays only (I22 C20: prediction shows no
//!    hits, blocks, clashes or locks):
//!    - **Grace** (C19, `saber::grace`): the hits held for remote players
//!      become blocks, or land;
//!    - **Locks** (`saber::lock`): presses, advances, breaks;
//!    - **Sweeps**: each attacking blade's sweep (`saber::sweep`) tested
//!      against the others' blades (a clash, `saber::clash`, with a lock
//!      tried first) and traced through the bodies it may harm; a body its
//!      holder turns by state (C6, `saber::defence`) blocks it (a clash
//!      from the tree's third branch, a lock tried sometimes:
//!      `rules::saber_locks::start`). A clash or block happens only on KOTOR's
//!      chance to miss, drawn once a swing a body (`Step::turned`); any
//!      other becomes a contact the swing
//!      owes, delivered as one hit once the blade leaves it (C5), held
//!      first for a remote player who could block it (C19). A player's
//!      sweep meets the others' blades, guards and bodies as it saw them
//!      (C18, `History`);
//!    - **Kicks** (`saber::kick`).
//! 5. **Throws** (`saber::throw`): the flight everywhere (the owner's
//!    prediction flies its own saber), hits and blocks on the authority.
//! 6. The blades' trails, the tick's saber boxes for `fly` (`Blades`), and
//!    on the authority everyone's blades and guard for the history.
//!
//! Every roll is the server's (the `authority` stream), in id order.
//!
//! `seen_cuts` is the sweep (`sweeping`, the segments, `cut`) run by a
//! client over its own predictions and the bodies it draws: where its
//! contact sparks go (I22 C20).

pub(crate) mod duel;

use bevy_ecs::prelude::*;
use collision::{Body, Contents, Extents, UNIT};

use super::firing::{held_with_rules, in_hand_with_rules};
use super::history::{Fence, History, Stand};
use super::{
    Avatar, BODY, Bolt, Clock, Fighting, Hit, Hits, Id, Inputs, Object, Player, PlayerSheet,
    Static, StepReason, Streams, Targets, door_states, faction_of, in_hand, in_party, sheet_of,
};
use crate::combat::damage::{self, FriendlyFire, Source};
use crate::combat::fighter::{Event, Location, Outcome};
use crate::combat::passive;
use crate::combat::saber::blades::{self, Slot, Sweep};
use crate::combat::saber::clash::{self, Fencer, roll_between};
use crate::combat::saber::defence::{self, Against, BoltFate, Guard};
use crate::combat::saber::grace::{self, Held};
use crate::combat::saber::lock::{self, Lock, Stance};
use crate::combat::saber::sweep::{self, Swing};
use crate::combat::saber::throw::{self, Flight, Thrown};
use crate::combat::saber::{Blade, Blocked, Hand, Kit, Move, SaberRules, Style, kick, power};
use crate::combat::sheet::{Ability, Delivery, flags, type_rows};
use crate::combat::{Fighter, Sheet, mind};
use crate::hooks::MoveMod;
use crate::input::buttons;
use crate::math::{self, Vec3, scale};
use crate::motion::{self, Anim, MotionState};
use crate::rng::SimRng;
use crate::skeleton;
use crate::snapshot::SimId;

/// A saber entity's entity number in bolt traces: its holder's body's with
/// this bit too.
pub(super) const SABER: u32 = 1 << 30;
/// How far a thrown saber's steering looks along its owner's view (units):
/// beyond any level's reach.
const VIEW_REACH: f32 = 4096.0;

/// The tick's saber boxes (units), by holder: what bolts clip against
/// (rulebook 5.6), for `fly`.
#[derive(Resource, Default)]
pub(super) struct Blades(pub Vec<(SimId, Vec3, Vec3)>);

impl Blades {
    /// The saber boxes `owner`'s shots may meet (metres): neither `owner`'s
    /// own nor an ally's that `Targets` or `Sides` lets the shot pass
    /// through.
    pub(super) fn bodies_for<'a>(
        &'a self,
        owner: SimId,
        targets: &'a super::firing::Targets,
        sides: &'a super::firing::Sides,
    ) -> impl Iterator<Item = Body> + 'a {
        self.0
            .iter()
            .filter(move |&&(id, ..)| {
                id != owner && targets.meets(owner, id) && sides.meets(owner, id)
            })
            .map(|&(id, min, max)| Body {
                entity: id.0 | BODY | SABER,
                min: scale(min, UNIT),
                max: scale(max, UNIT),
                contents: Contents::BODY,
            })
    }
}

/// A character as the blades see it, copied out for the step and written
/// back at its end.
struct Man {
    id: SimId,
    avatar: bool,
    /// A seat's keys act through it: a player's own character, or the
    /// companion its player leads. The duel modes' player rules (the block
    /// button, the meters) go by this, so a companion the player leads
    /// blocks by the player's button and never guards by itself.
    keyed: bool,
    /// A player's view lag (ms): its blades cut the others as it saw them,
    /// and blows on it are held for its grace; and whether its seat sent a
    /// command this tick.
    lag_ms: u16,
    commanded: bool,
    party: bool,
    /// It plays by KOTOR's rules (`scene::Held::scene`): no lock or kick
    /// takes it, as KOTOR has neither.
    scene: bool,
    faction: u8,
    sheet: Sheet,
    kit: Kit,
    ps: MotionState,
    f: Fighter,
    /// Where its model is drawn, if JA does not pose it (`world::body`).
    bulk: Option<crate::module::Bulk>,
}

impl Man {
    /// How far past its origin its body reaches across (units): JA's half
    /// width, or its model's (`Bulk::reach`).
    fn reach(&self) -> f32 {
        self.bulk
            .map_or(motion::HALF_WIDTH, |bulk| bulk.reach() / UNIT)
    }

    fn blade(&self) -> Option<Blade> {
        self.kit.blade(self.f.hand)
    }

    /// A lightsaber lit in hand (not thrown or knocked away).
    fn saber_out(&self) -> bool {
        self.f.alive() && self.f.saber.on && self.f.saber.thrown.is_none() && self.blade().is_some()
    }

    fn style(&self) -> Style {
        self.f.saber.style.unwrap_or(Style::Medium)
    }

    fn offence(&self, book: &rules::RuleBook) -> i32 {
        self.blade().map_or(0, |blade| {
            i32::from(
                self.kit
                    .offence_with_rules(self.style(), blade, self.f.hand, book),
            )
        })
    }

    fn defence(&self) -> u8 {
        self.blade().map_or(0, |blade| self.kit.defence(blade))
    }

    /// A player standing still, pressing nothing.
    fn player_at_rest(&self) -> bool {
        let c = &self.f.last_command;
        self.avatar && c.forward == 0 && c.right == 0 && c.up == 0 && c.buttons == 0
    }

    fn guard(&self, level: u8, now: u64) -> Guard<'_> {
        Guard {
            saber: &self.f.saber,
            ps: &self.ps,
            weapon_wait_ms: self.f.weapon_wait_ms,
            level,
            attack_held: self.f.last_command.buttons & buttons::ATTACK != 0,
            hand_out: self.f.force.hand_out(now),
        }
    }

    /// As a lock's checks read it.
    fn stance(&self, now: u64) -> Stance<'_> {
        Stance {
            ps: &self.ps,
            player: self.avatar,
            blocking: self.f.saber.blocking,
            weapon_wait_ms: self.f.weapon_wait_ms,
            busy: self.f.saber.floored()
                || self.f.force.hand_out(now)
                || motion::is_leap(self.ps.legs.anim)
                || motion::roll_playing(&self.ps, self.ps.legs.anim),
        }
    }

    /// The weapon in hand as a block names it.
    fn delivery(&self) -> Delivery {
        in_hand(&self.sheet, &self.f, self.f.hand).delivery
    }

    /// A block by `by` (its `weapon` turned) at `at` (units). No late press
    /// of attack can make a parry recorded here perfect, unless the duel's
    /// exchange sets `Duel::late_swing` afterwards.
    fn record(&mut self, by: SimId, result: Outcome, tick: u64, weapon: Delivery, at: Vec3) {
        if result == Outcome::Parried {
            self.f.saber.duel.late_swing = None;
        }
        self.f.record(Event {
            sequence: 0,
            tick,
            by: Some(by),
            result,
            location: Location::None,
            damage: 0,
            weapon: Some(weapon),
            at: Some(Event::units(at)),
            visual: None,
            wild: false,
        });
    }
}

/// The step's view of the level and everyone.
struct Step<'a> {
    level: &'a crate::Level,
    /// How the factions stand (none without a module).
    standing: Option<crate::module::Standing<'a>>,
    states: Option<Vec<u8>>,
    men: Vec<Man>,
    now: u64,
    tick: u64,
    msec: u32,
    rng: &'a mut SimRng,
    hits: &'a mut Vec<Hit>,
    spells: &'a mut Vec<super::scripts::SpellAt>,
    authority: bool,
    /// The tick's blades, by character (step 2).
    placed: Vec<[Option<Sweep>; 2]>,
    /// The bodies as they stand after the moves (`Targets`).
    bodies: Option<Targets>,
    /// What the party's blades may bash (`objects`): each door's or
    /// placeable's number among the level's entities, and its id.
    bashable: Vec<(u32, SimId)>,
    /// The pick volumes (metres) of the placeables among them: what a
    /// blade meets of one with no brushes of its own (a locker, a
    /// footlocker), as a fist or a bolt does.
    bashable_bodies: Vec<Body>,
    /// Hostile placeables and their pick centres (JA units), in id order.
    hostile_placeables: Vec<(SimId, Vec3)>,
    history: &'a History,
    /// The rules the blades play by (the session's): a duel mode's paths
    /// run only under one (`duel`).
    rules: SaberRules,
    /// The session plays with targeted blocks (`world::Rules::targeted`).
    targeted: bool,
    /// Live runtime rules (`RuleBookRes`).
    book: &'a rules::RuleBook,
    /// What scales the lightsaber moves (`hooks::MoveSite`).
    moves: crate::hooks::MoveSite<'a>,
}

/// The blades system (see the module documentation).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn sabers(
    clock: Res<Clock>,
    level: Res<Static>,
    inputs: Res<Inputs>,
    mut history: ResMut<History>,
    mut streams: ResMut<Streams>,
    mut hits: ResMut<Hits>,
    mut spells: ResMut<super::scripts::SpellsAt>,
    mut cache: ResMut<Blades>,
    scripts: Res<super::scripts::Scripts>,
    (scene, talking, rules, rulebook, hooks, mod_components): (
        Res<super::scene::Held>,
        Res<super::Talking>,
        Res<super::Rules>,
        Res<super::RuleBookRes>,
        Res<crate::hooks::Hooks>,
        Res<crate::components::ModComponentTables>,
    ),
    objects: Query<&Object>,
    placed: Query<(&Id, &Object)>,
    bolts: Query<&Bolt>,
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &mut Fighting,
    )>,
) {
    let book = &rulebook.0;
    let authority = clock.reason != StepReason::Predict;
    let now = clock.time_ms;
    let mut rows: Vec<_> = actors.iter_mut().collect();
    rows.sort_by_key(|(id, ..)| id.0);
    // Under the Advanced rules the companion leading the party fights as a
    // player; under Jedi Academy's it is as it always was.
    let lent = super::lent(&scripts.state.party).filter(|_| rules.0.duel());
    let men: Vec<Man> =
        rows.iter()
            .map(|(id, avatar, object, sheet, player, fighting)| {
                // The companion leading the party answers to the leader's seat
                // as a player's own character does.
                let seat = if lent == Some(id.0) {
                    Some(super::LEADER_SEAT)
                } else {
                    avatar.map(|avatar| avatar.0)
                };
                let sheet = sheet_of(*sheet, *object);
                let mut kit = Kit::of_with_styles(&sheet, book, level.0.style_unlocks());
                // A throw the items worn bar is not thrown (both executables'
                // cast action, `ModuleData::power_barred`).
                let barred = kit.throw.as_ref().zip(level.0.module.as_ref()).is_some_and(
                    |(throw, module)| module.power_barred(throw.row, sheet.gear.force_items),
                );
                if barred {
                    kit.throw = None;
                }
                if let (Some(throw), Some(module)) = (kit.throw.as_mut(), level.0.module.as_ref())
                    && let Some(cost) = module.force_costs.get(usize::from(throw.row))
                {
                    throw.cost = i32::from(*cost) * 100;
                }
                Man {
                    id: id.0,
                    avatar: seat.is_some(),
                    keyed: super::played(id.0, *avatar, lent),
                    lag_ms: seat.map_or(0, |seat| inputs.0.view_lag(seat)),
                    commanded: seat.is_some_and(|seat| inputs.0.get(seat).is_some()),
                    party: in_party(*avatar, &fighting.0),
                    scene: scene.scene(&talking.0, id.0),
                    faction: faction_of(&fighting.0, &sheet),
                    sheet,
                    kit,
                    ps: player.0,
                    f: fighting.0,
                    bulk: super::object_bulk(*object).copied(),
                }
            })
            .collect();
    let mut near: Vec<Vec3> = bolts.iter().map(|bolt| bolt.0.at(now)).collect();
    near.extend(
        men.iter()
            .filter_map(|man| man.f.saber.thrown.filter(Thrown::flying).map(|t| t.at)),
    );
    // What may be bashed draws blades too (`Step::bash`).
    near.extend(
        super::objects::bodies(
            placed.iter(),
            super::objects::Regard::of(&level.0, &scripts.state),
        )
        .iter()
        .map(super::objects::middle),
    );
    let regard = super::objects::Regard::of(&level.0, &scripts.state);
    let (_, placeable_height) = super::objects::PLACEABLE_BODY;
    let mut hostile_placeables: Vec<(SimId, Vec3)> = placed
        .iter()
        .filter_map(|(id, object)| {
            let facts = object.facts.as_deref()?;
            regard.attacks(id.0, facts, &object.state).then(|| {
                let [x, y, z] = scale(facts.position, 1.0 / UNIT);
                (id.0, [x, y, z + placeable_height / (2.0 * UNIT)])
            })
        })
        .collect();
    hostile_placeables.sort_by_key(|(id, _)| *id);
    let mut step = Step {
        level: &level.0,
        standing: (level.0.module.as_ref())
            .map(|module| module.repute.with(&scripts.state.reputation)),
        states: door_states(&level.0, &objects),
        men,
        now,
        tick: clock.tick,
        msec: clock.msec,
        rng: &mut streams.authority,
        hits: &mut hits.0,
        spells: &mut spells.0,
        authority,
        placed: Vec::new(),
        bodies: None,
        bashable: super::objects::bashable(placed.iter(), regard),
        bashable_bodies: super::objects::bodies(
            placed
                .iter()
                .filter(|(_, object)| object.kind == crate::module::ObjectKind::Placeable),
            regard,
        ),
        hostile_placeables,
        history: &history,
        rules: rules.0,
        targeted: rules.targeted(),
        book: &rulebook.0,
        moves: crate::hooks::MoveSite {
            hooks: &hooks.saber_move,
            styles: level.0.styles(),
            unlocks: level.0.style_unlocks(),
            input_ranges: &hooks.input_ranges,
            components: Some(&mod_components),
        },
    };
    step.pose();
    step.placed = step.place(&near);
    step.bodies = Some(Targets::of(
        step.level.friendly_fire(),
        step.men
            .iter()
            .map(|man| (man.id, &man.ps, man.bulk.as_ref(), man.f.alive(), man.party)),
    ));
    step.swings(authority);
    if authority {
        if step.rules.block_points() {
            step.duel_upkeep();
        }
        step.graces();
        step.locks();
        step.sweeps();
        step.kicks();
        step.deliver();
    }
    step.throws(authority);
    cache.0 = step.boxes();
    let fences = if authority { step.fences() } else { Vec::new() };
    step.trails();
    for (row, man) in rows.iter_mut().zip(step.men) {
        row.4.0 = man.ps;
        row.5.0 = man.f;
    }
    for (id, fence) in fences {
        history.fence(clock.tick, id, fence);
    }
}

impl Step<'_> {
    fn find(&self, id: SimId) -> Option<usize> {
        self.men.binary_search_by_key(&id, |man| man.id).ok()
    }

    /// Whether `a` and `b` may fight blade to blade and blade to body: not
    /// one side (the party, or friendly factions) unless friendly fire is
    /// on (JA: no clashes between teammates without friendly sabers).
    fn foes(&self, a: usize, b: usize) -> bool {
        let side = |man: &Man| crate::module::Side {
            id: man.id.0,
            faction: man.faction,
            party: man.party,
        };
        let relation =
            crate::module::relation(self.standing, side(&self.men[a]), side(&self.men[b]));
        !self.level.friendly_fire().spares(relation)
    }

    /// The rules `at`'s blade plays by: the session's, JA's in a scene
    /// (`scene::Held::saber_rules`).
    fn own_rules(&self, at: usize) -> SaberRules {
        if self.men[at].scene {
            SaberRules::Ja
        } else {
            self.rules
        }
    }

    /// The rules a meeting of `a` and `b` plays by: JA's when either is in
    /// a scene (KOTOR's rounds there, the same under every rule set), else
    /// the session's.
    fn pair_rules(&self, a: usize, b: usize) -> SaberRules {
        if self.men[a].scene || self.men[b].scene {
            SaberRules::Ja
        } else {
            self.rules
        }
    }

    /// Two players lock only in a duel: with friendly fire full (a
    /// delegated decision standing for JA's duel). No one in a scene locks.
    fn may_lock(&self, a: usize, b: usize) -> bool {
        let (a, b) = (&self.men[a], &self.men[b]);
        !(a.scene || b.scene)
            && (!(a.avatar && b.avatar) || self.level.friendly_fire() == FriendlyFire::Full)
    }

    fn trace(&self, from: Vec3, to: Vec3, half: f32, mask: Contents) -> collision::Trace {
        let h = half * UNIT;
        let extents = Extents {
            mins: [-h; 3],
            maxs: [h; 3],
        };
        self.level.with(self.states.as_deref(), |world| {
            world.trace(scale(from, UNIT), scale(to, UNIT), &extents, mask)
        })
    }

    /// `cut` through the level as this step has it.
    fn cut(
        &self,
        bodies: &[Body],
        segments: &[sweep::Segment],
        half: f32,
    ) -> Vec<(SimId, f32, Vec3, Vec3)> {
        let states = self.states.as_deref();
        cut(bodies, segments, half, |from, to| {
            walled(self.level, states, half, from, to)
        })
    }

    /// Step 1: Each skeleton follows its animations, or its lock's frame.
    /// Under MDA each fighter's stance chooses what its parts play. The
    /// session's rules decide, not the fighter's own, so a fighter in a
    /// scene keeps its stance.
    fn pose(&mut self) {
        let anims = &self.level.anims;
        if anims.skeleton().is_none() {
            return;
        }
        let duel = self.rules.stance_sets();
        for man in &mut self.men {
            if !man.f.alive() {
                continue;
            }
            match man.f.saber.lock {
                Some(lock) if man.f.saber.locked(self.now) => {
                    man.f
                        .pose
                        .freeze_with_rules(lock.anim, lock.frame, anims, self.now, self.book);
                }
                _ => {
                    let speed = motion::play_speed_with_rules(
                        man.f.saber.style,
                        man.ps.torso.anim,
                        self.book,
                    );
                    let stance = duel.then(|| blades::Stance {
                        sets: anims.stances(),
                        set: man.f.stance_set,
                        wield: wield(&man.f, self.now),
                    });
                    man.f
                        .pose
                        .follow_with_rules(&man.ps, speed, anims, stance, self.now, self.book);
                }
            }
        }
    }

    /// Step 2: The blades of everyone with someone or something near.
    fn place(&self, near: &[Vec3]) -> Vec<[Option<Sweep>; 2]> {
        let Some(data) = self.level.anims.skeleton() else {
            return vec![[None; 2]; self.men.len()];
        };
        let close = |a: Vec3, b: Vec3, reach: f32| {
            let d = math::sub(a, b);
            math::dot(d, d) <= reach * reach
        };
        let blades = &self.book.sabers.blades;
        self.men
            .iter()
            .map(|man| {
                let slots = blades::slots_with_rules(&man.kit, &man.f.saber, man.f.hand, self.book);
                if !man.f.alive() || slots.iter().all(Option::is_none) {
                    return [None; 2];
                }
                // Someone near enough: its body (a beast's reaches past
                // JA's) within a blade's reach and a step.
                let someone = self.men.iter().any(|other| {
                    other.id != man.id
                        && other.f.alive()
                        && close(
                            other.ps.origin,
                            man.ps.origin,
                            blades.near + other.reach() - motion::HALF_WIDTH,
                        )
                });
                let something = near
                    .iter()
                    .any(|at| close(*at, man.ps.origin, blades.bolt_near));
                if !someone && !something {
                    return [None; 2];
                }
                let saber = (&man.f.saber, man.f.alive());
                let Some((pose, legs_yaw)) = man
                    .f
                    .pose
                    .pose_with_rules(data, &man.ps, saber, self.now, self.book)
                else {
                    return [None; 2];
                };
                let placement =
                    blades::placement_with_rules(&man.ps, self.msec, legs_yaw, self.book);
                let sweep = |i: usize, slot: &Slot| {
                    let now = blades::place(data, &pose, self.now, &placement, slot)?;
                    Some(Sweep {
                        before: blades::fresh_with_rules(man.f.trails[i], self.now, self.book),
                        now,
                        length: math::length(math::sub(now.tip, now.muzzle)),
                    })
                };
                std::array::from_fn(|i| slots[i].as_ref().and_then(|slot| sweep(i, slot)))
            })
            .collect()
    }

    /// Step 3: A new move starts a new swing (an attack started over too); what
    /// the old one owed is delivered.
    fn swings(&mut self, authority: bool) {
        let mut due = Vec::new();
        for man in &mut self.men {
            if man.blade().is_none() {
                continue;
            }
            let mv = man.f.saber.current_move;
            let flip = mv.attack() && man.ps.torso.flip;
            if man.f.swing.is(mv, flip) {
                continue;
            }
            if authority {
                due.extend(owed(man, self.now, true, self.book));
            }
            if self.rules.duel_attacks() {
                let before = man.f.swing.saber_move;
                let winding = before.start() || before.transition();
                if (mv.start() || mv.transition() || mv.attack()) && !winding {
                    man.f.saber.duel.swing_began = self.now;
                }
            }
            let hold_ms = man.f.weapon_wait_ms.max(1) as u32;
            let whole_ms = Kit::whole_ms_with_rules(man.f.saber.style, self.book);
            // A mod style or a move hook stretches each swing by its swing-time
            // factor (`motion::saber`). Scale the elapsed time and hold back by
            // that factor before the whole-cadence cap so swing speed does not
            // change per-blow damage on chained swings.
            let swing_time_permille = (mv.attack() || mv.start())
                .then(|| {
                    self.moves.eval_for_kit(
                        man.id,
                        man.f.saber.style,
                        man.f.stance_set,
                        mv,
                        man.f.last_command.extra,
                        &man.kit,
                    )
                })
                .flatten()
                .map_or(1000, |moves| moves.swing_time_permille);
            man.f.swing = Swing::begin_scaled(
                &man.f.swing,
                mv,
                flip,
                hold_ms,
                whole_ms,
                self.now,
                swing_time_permille,
            );
        }
        for (by, delivery, swung) in due {
            self.strike(by, delivery, swung);
        }
    }

    /// A delivery of the swing of the move `swung` as a hit of the holder's
    /// weapon, held first for a target with grace (C19) unless the move is a
    /// special (unblockable).
    fn strike(&mut self, by: SimId, delivery: sweep::Delivery, swung: Move) {
        let Some(at) = self.find(by) else {
            return;
        };
        let man = &self.men[at];
        let blow = Held {
            by,
            tick: self.tick,
            wait: 0,
            hand: man.f.hand,
            style: man.style(),
            share: delivery.share,
            cadence_ms: delivery.cadence_ms,
            point: delivery.point,
            direction: delivery.direction,
            swung,
        };
        let graced = (!swung.special())
            .then(|| self.find(delivery.victim))
            .flatten()
            .filter(|&d| self.graced(d));
        match graced {
            Some(d) => {
                let wait = grace::wait(self.men[d].lag_ms, self.msec);
                let blow = Held { wait, ..blow };
                if let Some(oldest) = grace::hold(&mut self.men[d].f.grace, blow) {
                    self.land(delivery.victim, oldest);
                }
            }
            None => self.land(delivery.victim, blow),
        }
    }

    /// Whether blows on `d` are held for its grace: a remote player (its
    /// view lags) with a blade that could block them (`block_level`).
    fn graced(&self, d: usize) -> bool {
        let level = self.block_level(d);
        let man = &self.men[d];
        man.avatar && grace::wait(man.lag_ms, self.msec) > 0 && man.saber_out() && level > 0
    }

    /// A blow landing on `victim` as a hit of its striker's weapon, in the
    /// hand and style it struck with (none if the striker is gone).
    fn land(&mut self, victim: SimId, blow: Held) {
        let Some(at) = self.find(blow.by) else {
            return;
        };
        let rules = self
            .find(victim)
            .map_or(self.own_rules(at), |d| self.pair_rules(at, d));
        let man = &self.men[at];
        let game = self.level.game();
        let swung = |hand: u8| {
            man.kit.swing_with_rules(
                blow.style,
                in_hand_with_rules(&man.sheet, &man.f, hand, self.book),
                game,
                self.book,
            )
        };
        // Both blades out under the duel modes: the second's own attack
        // (`damage::Second`), the pair's other hand, the staff's other end;
        // or an off-hand stun baton / plasma torch paired with a main-hand blade.
        let off_baton = blow.hand == 0
            && man.sheet.weapons[1]
                .is_some_and(|w| w.delivery == crate::combat::sheet::Delivery::Baton);
        let second = (blow.style.second_attack_with_rules(self.book))
            .filter(|_| rules.duel_attacks() && man.f.saber.thrown.is_none())
            .map(|share| damage::Second {
                weapon: match blow.style {
                    Style::Dual => swung(1 - blow.hand.min(1)),
                    _ => swung(blow.hand),
                },
                share,
            })
            .or_else(|| {
                (off_baton && man.f.saber.thrown.is_none()).then(|| damage::Second {
                    weapon: swung(1),
                    share: Style::Dual
                        .second_attack_with_rules(self.book)
                        .unwrap_or(1000),
                })
            });
        // A blow's damage follows its cadence (`damage::pace`), so a mod
        // style or a move hook scales the cadence (`hooks::MoveSite`).
        let paced = man
            .kit
            .paced_with_rules(blow.style, blow.cadence_ms, self.book);
        let paced = match self.moves.eval_for_kit(
            blow.by,
            Some(blow.style),
            man.f.stance_set,
            blow.swung,
            man.f.last_command.extra,
            &man.kit,
        ) {
            Some(moves) => MoveMod::apply(i64::from(paced), moves.damage_permille) as u32,
            None => paced,
        };
        self.hits.push(Hit {
            attacker: blow.by,
            target: victim,
            source: Source::Weapon {
                weapon: swung(blow.hand),
                cadence_ms: paced,
                share: blow.share,
                area: false,
                second,
                sure: false,
            },
            point: Some(blow.point),
            direction: Some(blow.direction),
        });
        let confirms = self
            .find(victim)
            .map_or(self.own_rules(at), |d| self.pair_rules(at, d));
        if confirms.blade_exchange() {
            self.confirmed(at, victim);
        }
    }

    /// MDA's hit-confirm (`docs/SABER-RULES.md` 4.7): a blow that lands
    /// halves its striker's weapon timer (at least `hits::CONFIRM_LEAST`),
    /// and one on a foe winding up a swing cancels it.
    fn confirmed(&mut self, at: usize, victim: SimId) {
        let hits = &self.book.duel.hits;
        let striker = &mut self.men[at].f;
        if striker.weapon_wait_ms > 0 {
            let halved = (striker.weapon_wait_ms as f32 * hits.confirm) as i32;
            striker.weapon_wait_ms = halved.max(hits.confirm_least);
        }
        if let Some(d) = self.find(victim)
            && self.men[d].f.saber.current_move.start()
        {
            let saber = &mut self.men[d].f.saber;
            saber.current_move = Move::READY;
            saber.blocked = Blocked::None;
            self.men[d].f.weapon_wait_ms = 0;
        }
    }

    /// Step 4: The held blows (C19): one that this tick's command, made
    /// while its player saw the world before the blow, leaves blocking it
    /// by state is blocked (as the sweep's state block); one whose hold is
    /// over lands.
    fn graces(&mut self) {
        for d in 0..self.men.len() {
            for slot in 0..grace::HELD {
                let Some(blow) = self.men[d].f.grace[slot] else {
                    continue;
                };
                let man = &self.men[d];
                let saw =
                    man.commanded && grace::saw_before(self.tick, man.lag_ms, self.msec, blow.tick);
                // Judged from where the attacker stands (QUIRKS.md Q-0084).
                let attacker = self.find(blow.by);
                let from = attacker.map_or(blow.point, |a| self.men[a].ps.origin);
                let rules = attacker.map_or(self.own_rules(d), |a| self.pair_rules(a, d));
                let by = attacker.map(|a| (a, blow.swung));
                let guard = (saw && rules.block_button())
                    .then(|| self.duel_guard_blade(d, from, blow.point, blow.direction, by));
                let blocking = match guard {
                    Some(guard) => guard != crate::combat::saber::duel::exchange::Guard::None,
                    None => saw && self.blocks_blade(d, from, blow.point, blow.direction),
                };
                if !blocking && self.tick < blow.until() {
                    continue;
                }
                self.men[d].f.grace[slot] = None;
                // A blow its block would turn is turned on the chance to
                // miss (`turned`), drawn the once: either way the hold ends.
                match (blocking, attacker, guard) {
                    (true, Some(a), Some(guard)) => {
                        if !self.duel_meet(a, d, blow.point, false, guard, blow.swung) {
                            self.land(self.men[d].id, blow);
                        }
                    }
                    (true, Some(a), None) if self.misses(a, d) => {
                        self.state_block(a, d, blow.point)
                    }
                    (true, None, _) => {}
                    _ => self.land(self.men[d].id, blow),
                }
            }
        }
    }

    /// End of the tick: what every swing owes for contacts the blade left, plus
    /// mid-swing early lethal delivery when a blade has crossed an unshielded
    /// enemy's centerline with guaranteed-lethal minimum damage (Option A).
    fn deliver(&mut self) {
        let mut due = Vec::new();
        for a in 0..self.men.len() {
            let pay = self.men[a].f.swing.pay_with_rules(self.book);
            let mut early_victims = [None; sweep::CONTACTS];
            let mut n_early = 0usize;
            for contact in self.men[a].f.swing.contacts.iter().flatten() {
                if let Some(share) = contact.due_share_with_rules(pay, self.book)
                    && self.early_lethal(a, contact, share)
                {
                    early_victims[n_early] = Some(contact.victim);
                    n_early += 1;
                }
            }
            let man = &mut self.men[a];
            let swung = man.f.swing.saber_move;
            for delivery in man
                .f
                .swing
                .due_with_early(self.now, false, self.book, |c, _| {
                    early_victims[..n_early].contains(&Some(c.victim))
                })
            {
                due.push((man.id, delivery, swung));
            }
        }
        for (by, delivery, swung) in due {
            self.strike(by, delivery, swung);
        }
    }

    /// Whether an in-progress contact from `a` onto `contact.victim` is
    /// guaranteed lethal right now at `share` and has reached mid-body (or full
    /// `NOMINAL` sweep), so delivering immediately slices on contact instead of
    /// waiting for blade exit (preserving C5 for all non-lethal & graced hits).
    fn early_lethal(&self, a: usize, contact: &sweep::Contact, share: u16) -> bool {
        if contact.delivered > 0 || contact.turned {
            return false;
        }
        let Some(d) = self.find(contact.victim) else {
            return false;
        };
        let (att, def) = (&self.men[a], &self.men[d]);
        if !def.f.alive() || def.f.hp <= 0 || def.party || self.graced(d) || !self.foes(a, d) {
            return false;
        }
        // Skip plot/immortal/shielded/vitality/Force-Protected/DR targets so
        // early delivery never triggers on a blow that won't actually kill.
        if def.sheet.flags & (flags::PLOT | flags::MIN_ONE_HP | flags::IMMORTAL) != 0
            || def.f.pack.shield.is_some()
            || def.f.pack.vitality > 0
            || def.f.force.protect_until > self.now
            || def
                .f
                .effects
                .sum(crate::combat::effects::Modifies::DamageReduction, self.now)
                > 0
        {
            return false;
        }
        // Require the blade to have crossed the victim's centerline along the
        // swing direction (or already reached full `NOMINAL` sweep travel), so
        // deep swings cleave right through the torso rather than at outer skin.
        let body = super::body_with(def.id, &def.ps, def.bulk.as_ref(), self.book);
        let min = scale(body.min, 1.0 / UNIT);
        let max = scale(body.max, 1.0 / UNIT);
        let center = [
            (min[0] + max[0]) * 0.5,
            (min[1] + max[1]) * 0.5,
            (min[2] + max[2]) * 0.5,
        ];
        let full_sweep = contact.pending >= self.book.sabers.sweep.nominal;
        let dir_sq = math::dot(contact.direction, contact.direction);
        let passed_center = dir_sq > 0.0
            && self.placed[a].iter().flatten().any(|sweep| {
                let p0 = sweep.now.muzzle;
                let ab = math::sub(sweep.now.tip, p0);
                let ab_sq = math::dot(ab, ab);
                let t = if ab_sq > 0.0 {
                    (math::dot(math::sub(center, p0), ab) / ab_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let closest = math::mad(p0, t, ab);
                math::dot(math::sub(closest, center), contact.direction) >= 0.0
            });
        if !full_sweep && !passed_center {
            return false;
        }
        // Compute guaranteed minimum damage (all dice = 1, no crit/sneak/second)
        // with zero RNG consumption.
        let style = att.style();
        let game = self.level.game();
        let weapon = att.kit.swing_with_rules(
            style,
            in_hand_with_rules(&att.sheet, &att.f, att.f.hand, self.book),
            game,
            self.book,
        );
        let paced = att
            .kit
            .paced_with_rules(style, att.f.swing.cadence_ms, self.book);
        let paced = match self.moves.eval(
            att.id,
            Some(style),
            att.f.stance_set,
            att.f.swing.saber_move,
            att.f.last_command.extra,
        ) {
            Some(moves) => MoveMod::apply(i64::from(paced), moves.damage_permille) as u32,
            None => paced,
        };
        let location = crate::combat::location::locate_with_rules(
            contact.point,
            min,
            max,
            def.ps.view[1],
            self.book,
        );
        let defending = crate::combat::forms::defending_with_rules(
            &def.sheet,
            def.f.target == Some(att.id),
            self.book,
        );
        let min_centi = damage::min_weapon_centi(
            &weapon,
            Some(&att.sheet),
            &defending,
            paced,
            share,
            location,
            game,
            self.book,
        );
        min_centi >= i64::from(def.f.hp)
    }

    /// The tick `a` saw the others at: a player's view, rewound within
    /// C18's bound (`History::view_tick`); none for a creature, or a player
    /// on the host, who meet the others as they stand.
    fn view(&self, a: usize) -> Option<u64> {
        let me = &self.men[a];
        me.avatar
            .then(|| {
                self.history
                    .view_tick(self.tick, me.lag_ms, self.msec, self.book)
            })
            .flatten()
    }

    /// What `d` was at `view` for an attacker who saw it then: its fence
    /// that tick, if the history kept one.
    fn seen(&self, d: usize, view: Option<u64>) -> Option<&Fence> {
        view.and_then(|tick| self.history.fence_at(tick, self.men[d].id))
    }

    /// The bodies (metres) `a` may cut, near enough for its blades: a
    /// player's as it saw them (C18, one world per attacker).
    fn targets(&self, a: usize, reach: f32) -> Vec<Body> {
        let me = &self.men[a];
        let view = self.view(a);
        let rewound = view.map(|tick| self.history.targets_at(tick, self.level.friendly_fire()));
        let Some(bodies) = rewound.as_ref().or(self.bodies.as_ref()) else {
            return Vec::new();
        };
        bodies
            .met_by(me.id)
            .iter()
            .filter(|body| body.entity != me.id.0 | BODY)
            .filter(|body| {
                let centre: Vec3 =
                    std::array::from_fn(|i| (body.min[i] + body.max[i]) * 0.5 / UNIT);
                let d = math::sub(centre, me.ps.origin);
                math::dot(d, d) <= reach * reach
            })
            .copied()
            .collect()
    }

    /// Step 4: The sweeps (see the module documentation).
    fn sweeps(&mut self) {
        let anims = &self.level.anims;
        for a in 0..self.men.len() {
            for i in 0..2 {
                let Some(blade) = self.placed[a][i] else {
                    continue;
                };
                let man = &self.men[a];
                if man.f.saber.locked(self.now) {
                    break;
                }
                let torso = man.ps.torso;
                let Some((strength, arcs)) = sweeping(anims, &man.ps, &man.f, self.book) else {
                    continue;
                };
                let (b0, d0) = blade.start();
                let (b1, d1) = (blade.now.muzzle, blade.now.direction);
                let view = self.view(a);
                // Blade against blade (a super-break's win cuts through, but
                // under a duel mode, which decides it, `duel_turned`). Under
                // JA rules, physical 3D blade meetings always clash unless
                // the blow is assured (`EffectAssuredHit`) or already hurt
                // the victim. A meeting with one in a scene plays by JA's
                // rules (`pair_rules`).
                let broke_through = power::final_break_won(torso.anim);
                let assured = self.men[a]
                    .f
                    .effects
                    .sum(crate::combat::effects::Modifies::AssuredHit, self.now)
                    > 0;
                let met = (self.own_rules(a).blade_exchange() || !broke_through)
                    .then(|| self.meets(a, &blade, view))
                    .flatten();
                if let Some((d, point)) = met {
                    if self.pair_rules(a, d).blade_exchange() {
                        if self.duel_turned(a, d, point, None, true) {
                            continue;
                        }
                    } else if !broke_through && !assured {
                        let victim = self.men[d].id;
                        if !self.men[a].f.swing.has_hurt(victim) {
                            self.men[a].f.swing.turn(victim, point, self.now);
                            self.clash(a, d, point, true);
                            continue;
                        }
                    }
                }
                let segments =
                    sweep::segments_with_rules(b0, d0, b1, d1, blade.length, arcs, self.book);
                if segments.is_empty() {
                    continue;
                }
                self.strike_thrown(a, &segments, strength);
                let half = sweep_half(&self.men[a].f, self.book);
                if self.men[a].party {
                    self.bash(a, &segments, half);
                }
                let bodies = self.targets(a, blade.length + 64.0 + motion::HALF_WIDTH * 2.0);
                if bodies.is_empty() {
                    continue;
                }
                let cuts = self.cut(&bodies, &segments, half);
                self.contacts(a, &cuts, view);
            }
        }
    }

    /// A party member's blade through a door or placeable that may be
    /// bashed (`objects`), JA's way: each segment meeting its collision is
    /// a contact of the swing, worth as a cut through a body is; a
    /// placeable's pick volume where it meets that first, before any wall
    /// (a locker or a footlocker has no brushes: a fist and a bolt meet
    /// that volume too).
    fn bash(&mut self, a: usize, segments: &[sweep::Segment], half: f32) {
        if self.bashable.is_empty() {
            return;
        }
        for segment in segments {
            let met = self.trace(segment.from, segment.to, half, Contents::SOLID);
            let struck = met
                .entity
                .filter(|_| met.fraction < 1.0)
                .and_then(|entity| {
                    (self.bashable.iter()).find_map(|&(at, id)| (at == entity).then_some(id))
                })
                .map(|id| (id, met.fraction));
            let picked = || {
                (self.bashable_bodies.iter())
                    .filter_map(|body| {
                        let fraction = sweep::enters(segment, body, half)?;
                        (fraction < met.fraction).then_some((SimId(body.entity & !BODY), fraction))
                    })
                    .min_by(|x, y| x.1.total_cmp(&y.1))
            };
            if let Some((object, fraction)) = struck.or_else(picked) {
                let direction = blades::toward(segment.from, segment.to).unwrap_or([0.0; 3]);
                let (worth, point) = (segment.worth(fraction), segment.at(fraction));
                self.men[a]
                    .f
                    .swing
                    .touch(object, worth, point, direction, self.now);
            }
        }
    }

    /// The first other blade `a`'s sweep meets, by id, and where: each as
    /// `a` saw it at `view` (C18), where the history kept it then.
    fn meets(&self, a: usize, blade: &Sweep, view: Option<u64>) -> Option<(usize, Vec3)> {
        let (b0, d0) = blade.start();
        let mine = sweep::sweep_quad_with_rules(
            b0,
            d0,
            blade.now.muzzle,
            blade.now.direction,
            blade.length,
            self.book,
        );
        (0..self.men.len())
            .filter(|&d| d != a && self.foes(a, d))
            .find_map(|d| {
                let (blades, solid) = self
                    .seen(d, view)
                    .map_or((&self.placed[d], self.solid(d)), |fence| {
                        (&fence.blades, fence.solid)
                    });
                if !solid {
                    return None;
                }
                blades.iter().flatten().find_map(|theirs| {
                    let (c0, e0) = theirs.start();
                    let quad = sweep::sweep_quad_with_rules(
                        c0,
                        e0,
                        theirs.now.muzzle,
                        theirs.now.direction,
                        theirs.length,
                        self.book,
                    );
                    sweep::quads_meet(&mine, &quad).then(|| (d, midpoint(&blade.now, &theirs.now)))
                })
            })
    }

    /// A swinging blade meeting another's flying saber (rulebook 10.6):
    /// knocked out of the air, along the striker's facing, when the striker
    /// is in an extra-defence move (the spins, the katas, the pair's jump
    /// attack) or the stroke would deal JA more than `smash::THRESHOLD`
    /// (SP-style damage, the tick's travel taken over JA's frame).
    fn strike_thrown(&mut self, a: usize, segments: &[sweep::Segment], strength: i32) {
        let smash = &self.book.sabers.smash;
        let mv = self.men[a].f.saber.current_move;
        let extra = mv.kata()
            || matches!(
                mv,
                Move::SPINATTACK | Move::SPINATTACK_DUAL | Move::JUMPATTACK_DUAL
            );
        let frame = power::ja_frame_ms(self.book) as f32 / self.msec.max(1) as f32;
        for d in 0..self.men.len() {
            if d == a || !self.foes(a, d) {
                continue;
            }
            let Some(t) = self.men[d].f.saber.thrown.filter(Thrown::flying) else {
                continue;
            };
            let struck = segments.iter().find(|segment| {
                sweep::distance_to_segment(t.at, segment.from, segment.to)
                    <= self.book.saber_throw.hits.half_size + smash.reach
            });
            let Some(segment) = struck else {
                continue;
            };
            let ja = (smash.per_power
                * strength as f32
                * smash.outside_duel
                * segment.length
                * frame
                * smash.scale
                * smash.share)
                .ceil();
            if extra || ja > smash.threshold {
                let (forward, ..) = math::angle_vectors([0.0, self.men[a].ps.view[1], 0.0]);
                let fall = math::scale(forward, self.book.saber_throw.down.knocked_speed);
                self.men[d].f.saber.thrown = Some(Thrown::knocked(t.at, fall, self.now));
            }
        }
    }

    /// Whether `d`'s blade blocks others (rulebook 5.6): a creature's
    /// always, a player's with offence; not in a broken parry or a lost
    /// super-break.
    fn solid(&self, d: usize) -> bool {
        let man = &self.men[d];
        man.saber_out()
            && (!man.avatar || man.offence(self.book) > 0)
            && !man.f.saber.current_move.broken()
            && !power::final_break_lost(man.ps.torso.anim)
    }

    /// What `a`'s cuts do: a body that blocks by state (C6) as `a` saw it
    /// at `view`, its arc judged from where `a` stands (QUIRKS.md Q-0084),
    /// blocks; the rest are contacts of the swing. A stab down cuts only
    /// those lying.
    fn contacts(&mut self, a: usize, cuts: &[(SimId, f32, Vec3, Vec3)], view: Option<u64>) {
        let mut seen: Vec<SimId> = Vec::new();
        for &(victim, _, point, direction) in cuts {
            if seen.contains(&victim) {
                continue;
            }
            seen.push(victim);
            let worth: f32 = cuts
                .iter()
                .filter(|cut| cut.0 == victim)
                .map(|cut| cut.1)
                .sum();
            let Some(d) = self.find(victim) else {
                continue;
            };
            let mv = self.men[a].f.saber.current_move;
            if matches!(
                mv,
                Move::STABDOWN | Move::STABDOWN_STAFF | Move::STABDOWN_DUAL
            ) && !self.men[d].f.saber.floored()
            {
                continue;
            }
            let from = self.men[a].ps.origin;
            // A blow assured (`EffectAssuredHit`, a scene's killing blow)
            // is not turned.
            let assured = self.men[a]
                .f
                .effects
                .sum(crate::combat::effects::Modifies::AssuredHit, self.now)
                > 0;
            // Under a duel mode a swing made with block held harms no one,
            // and a body that blocks it decides it (`duel_turned`); with one
            // in a scene, JA's rules (`pair_rules`).
            if self.pair_rules(a, d).block_button() {
                let blocking = self.men[a].f.saber.duel.block_held;
                if blocking
                    || (!assured
                        && self.foes(a, d)
                        && self.duel_turned(a, d, point, Some(direction), false))
                {
                    continue;
                }
            } else if !mv.special()
                && !assured
                && self.turns(d, from, point, direction, view)
                && self.foes(a, d)
                && self.turned(a, d, point)
            {
                self.state_block(a, d, point);
                continue;
            }
            self.men[a]
                .f
                .swing
                .touch(victim, worth, point, direction, self.now);
        }
    }

    /// Whether `d`'s blade, which would turn `a`'s blow (by state or by
    /// meeting it) at `point`, does: on KOTOR's chance to miss
    /// (`damage::chance`), drawn once a swing a body (the owner's balance of
    /// 2026-10-15; JA's state block and clash turn every such blow). The
    /// swing keeps the verdict (`Swing::verdict`).
    fn turned(&mut self, a: usize, d: usize, point: Vec3) -> bool {
        let victim = self.men[d].id;
        if let Some(turned) = self.men[a].f.swing.verdict(victim) {
            return turned;
        }
        let turned = self.misses(a, d);
        let swing = &mut self.men[a].f.swing;
        if turned {
            swing.turn(victim, point, self.now);
        } else {
            swing.pass(victim, point, self.now);
        }
        turned
    }

    /// A draw of KOTOR's chance that `a`'s blow, with what it swings, misses
    /// `d` (`damage::chance`).
    fn misses(&mut self, a: usize, d: usize) -> bool {
        let (att, def) = (&self.men[a], &self.men[d]);
        let weapon = att.kit.swing_with_rules(
            att.style(),
            in_hand_with_rules(&att.sheet, &att.f, att.f.hand, self.book),
            self.level.game(),
            self.book,
        );
        let defending = crate::combat::forms::defending_with_rules(
            &def.sheet,
            def.f.target == Some(att.id),
            self.book,
        );
        i64::from(self.rng.below(1000))
            >= damage::chance_with_rules(
                &att.sheet,
                &weapon,
                &defending,
                self.level.game(),
                self.book,
            )
    }

    /// The defence level `d`'s block against a blade plays at. Under the
    /// Advanced rules every melee weapon in hand blocks alike, so a blade
    /// in hand stands at 1, the level a proficient blade has, whatever the
    /// Jedi Defense feat and the weapon's proficiency feat say; a hand
    /// without a blade stands at 0, as it did. Under JA's rules the blade's
    /// own level decides (`Kit::defence`). A bolt is a different rule: the
    /// Jedi Defense feat is the bolt rule under both rule sets, so no bolt
    /// path reads this.
    fn block_level(&self, d: usize) -> u8 {
        let man = &self.men[d];
        if self.own_rules(d).blade_exchange() {
            u8::from(man.blade().is_some())
        } else {
            man.defence()
        }
    }

    /// Whether `d` blocks at `point` by state (C6). A fighter who cannot
    /// defend itself (`Fighter::can_defend`) blocks nothing.
    fn blocks(&self, d: usize, point: Vec3, against: Against) -> bool {
        let man = &self.men[d];
        if !man.saber_out() || !man.f.can_defend(self.now) {
            return false;
        }
        let level = self.block_level(d);
        defence::can_block_with_rules(
            &man.guard(level, self.now),
            point,
            against,
            self.now,
            self.book,
        )
    }

    /// Whether `d` blocks a swinging blade from `from` entering at `point`
    /// along `direction` by state (C6), using the hybrid torso-cylinder arc.
    fn blocks_blade(&self, d: usize, from: Vec3, point: Vec3, direction: Vec3) -> bool {
        let man = &self.men[d];
        if !man.saber_out() || !man.f.can_defend(self.now) {
            return false;
        }
        let level = self.block_level(d);
        defence::can_block_blade_with_rules(
            &man.guard(level, self.now),
            from,
            point,
            direction,
            self.now,
            self.book,
        )
    }

    /// Whether `d` blocks by state a blade swung from `from` entering at
    /// `point` along `direction` as an attacker who saw it at `view` saw it
    /// (C18): its guard then, where the history kept it; else as it stands.
    fn turns(&self, d: usize, from: Vec3, point: Vec3, direction: Vec3, view: Option<u64>) -> bool {
        match self.seen(d, view) {
            Some(fence) => fence.guard.is_some_and(|guard| {
                defence::blade_in_arc_with_rules(
                    guard.origin,
                    guard.yaw,
                    guard.level,
                    from,
                    point,
                    direction,
                    self.book,
                )
            }),
            None => self.blocks_blade(d, from, point, direction),
        }
    }

    /// A blow `d` turned by state: JA's legacy block (rulebook 7.2), a lock
    /// sometimes (`start::BLOCK_ODDS`, `start::BLOCK_ODDS_UP` for a defender
    /// well above), else the clash tree from its third branch.
    fn state_block(&mut self, a: usize, d: usize, point: Vec3) {
        let start = &self.book.saber_locks.start;
        let (att, def) = (&self.men[a], &self.men[d]);
        let odds = if def.offence(self.book) > att.offence(self.book) + start.up_levels {
            roll_between(self.rng, 1, 10) <= start.block_odds_up
        } else {
            roll_between(self.rng, 1, 20) <= start.block_odds
        };
        let tick = self.tick;
        let (by, weapon) = (self.men[a].id, self.men[a].delivery());
        let at = self.parried_at(d, point);
        self.men[d].record(by, Outcome::Parried, tick, weapon, at);
        #[cfg(feature = "probes")]
        crate::combat::saber::duel::tap::tell(crate::combat::saber::duel::tap::Tapped::Block {
            tick,
            a: by,
            d: self.men[d].id,
        });
        self.men[d].f.combat_until = self.now + super::COMBAT_MS;
        if odds && !self.men[d].player_at_rest() && self.try_lock(a, d) {
            return;
        }
        self.tree(a, d, point, false);
    }

    /// Where `d`'s blade turned a blow that met it by state at `point` (on
    /// its body): the nearest point of its first blade, where a view shows
    /// the parry; `point` without a placed blade.
    fn parried_at(&self, d: usize, point: Vec3) -> Vec3 {
        self.placed[d][0].map_or(point, |blade| {
            sweep::closest_on_segment(point, blade.now.muzzle, blade.now.tip)
        })
    }

    /// Two blades met (rulebook 8): a lock sometimes (`start::CLASH_ODDS`;
    /// neither in a special, the other not an idle player), else the tree.
    fn clash(&mut self, a: usize, d: usize, point: Vec3, met: bool) {
        let tick = self.tick;
        let (ida, idd) = (self.men[a].id, self.men[d].id);
        let (wa, wd) = (self.men[a].delivery(), self.men[d].delivery());
        self.men[a].record(idd, Outcome::Parried, tick, wd, point);
        self.men[d].record(ida, Outcome::Parried, tick, wa, point);
        #[cfg(feature = "probes")]
        crate::combat::saber::duel::tap::tell(crate::combat::saber::duel::tap::Tapped::Clash {
            tick,
            a: ida,
            d: idd,
        });
        let special = self.men[a].f.saber.current_move.special()
            || self.men[d].f.saber.current_move.special();
        if met
            && !special
            && roll_between(self.rng, 1, 20) <= self.book.saber_locks.start.clash_odds
            && !self.men[d].player_at_rest()
            && self.try_lock(a, d)
        {
            return;
        }
        self.tree(a, d, point, met);
    }

    /// The fencer `at` is in a clash, swinging (`defending` false) or met.
    fn fencer(&self, at: usize, defending: bool) -> Fencer {
        let man = &self.men[at];
        let anims = &self.level.anims;
        let torso = man.ps.torso;
        let attacking = power::attacking(
            man.f.saber.current_move,
            man.f.saber.blocked,
            man.f.weapon_wait_ms,
        );
        let hilt = hilt_motion(&self.placed[at], self.msec, self.book).map(math::length);
        Fencer {
            saber: man.f.saber,
            ps: man.ps,
            style: man.style(),
            offence: man.offence(self.book),
            defence: i32::from(man.defence()),
            power: power::attack_with_rules(man.style(), attacking, hilt, self.book),
            attacking,
            anim_power: power::animation_with_rules(
                anims,
                torso.anim,
                torso.timer,
                defending,
                self.book,
            ) + power::kata_bonus_with_rules(torso.anim, self.book),
            weapon_wait_ms: man.f.weapon_wait_ms,
        }
    }

    /// The tree (`saber::clash`) on copies of both, written back; then a
    /// disarm for whoever lost a knockaway or a broken parry.
    fn tree(&mut self, a: usize, d: usize, point: Vec3, met: bool) {
        let mut att = self.fencer(a, false);
        let mut def = self.fencer(d, true);
        let result = clash::resolve_with_rules(&mut att, &mut def, point, met, self.rng, self.book);
        self.men[a].f.saber = att.saber;
        self.men[d].f.saber = def.saber;
        for man in [a, d] {
            self.men[man].f.combat_until = self.now + super::COMBAT_MS;
        }
        if result.disarm_a {
            self.disarm(a, d);
        }
        if result.disarm_d {
            self.disarm(d, a);
        }
    }

    /// `loser`'s lightsaber knocked out of its hand by `winner` (rulebook
    /// 8.4): by the styles' odds, along the winner's hilt's motion (the
    /// loser's own when the winner's is still), none without motion.
    fn disarm(&mut self, loser: usize, winner: usize) {
        let (l, w) = (&self.men[loser], &self.men[winner]);
        if !l.saber_out() || !l.blade().is_some_and(|b| b.saber) || l.f.saber.lock.is_some() {
            return;
        }
        if !clash::disarm_with_rules(l.style(), w.style(), self.rng, self.book) {
            return;
        }
        let motion = hilt_motion(&self.placed[winner], self.msec, self.book).or(hilt_motion(
            &self.placed[loser],
            self.msec,
            self.book,
        ));
        let (Some(motion), Some(hilt)) = (motion, self.placed[loser][0]) else {
            return;
        };
        let down = &self.book.saber_throw.down;
        let speed = math::length(motion).max(down.disarm_least) * down.disarm_times;
        let mut way = motion;
        math::normalize(&mut way);
        let knocked = Thrown::knocked(hilt.now.muzzle, math::scale(way, speed), self.now);
        self.men[loser].f.saber.thrown = Some(knocked);
    }

    /// `a`'s blade met `d`'s (or its guard) and the clash asked for a lock
    /// (rulebook 9.2): whether one began. When it does, both are set into
    /// the opening M4's pick chose, turned to face each other and moved to
    /// the lock's distance. A refusal after the pick keeps its draw.
    fn try_lock(&mut self, a: usize, d: usize) -> bool {
        if !self.may_lock(a, d) || !self.men[a].saber_out() || !self.men[d].saber_out() {
            return false;
        }
        let now = self.now;
        let (stance_a, stance_d) = (self.men[a].stance(now), self.men[d].stance(now));
        if !lock::can_lock_with_rules(&stance_a, &stance_d, self.book) {
            return false;
        }
        let Some((a_leads, kind)) =
            lock::pick_with_rules(&stance_a, &stance_d, self.rng, self.book)
        else {
            return false;
        };
        let (leader, follower) = if a_leads { (a, d) } else { (d, a) };
        let opening = lock::opening_with_rules(
            kind,
            self.men[leader].style(),
            self.men[follower].style(),
            self.book,
        );
        let anims = &self.level.anims;
        if anims.get(opening.attacker.0).missing() || anims.get(opening.defender.0).missing() {
            return false;
        }
        let sides = [
            (leader, follower, opening.attacker),
            (follower, leader, opening.defender),
        ];
        for (at, other, (anim, fraction)) in sides {
            let enemy = self.men[other].id;
            let man = &mut self.men[at];
            motion::react(&mut man.ps, anims, anim, false);
            man.ps.velocity = [0.0; 3];
            let saber = &mut man.f.saber;
            saber.lock = Some(Lock {
                enemy,
                anim,
                frame: lock::first_frame(anims, anim, fraction),
                hits: 0,
                advance: false,
                pressed: man.f.last_command.buttons & buttons::ATTACK != 0,
                checked_ms: now,
            });
            saber.lock_until = now + self.book.saber_locks.contest.lock_ms;
            saber.blocked = Blocked::None;
            saber.current_move = Move::NONE;
            man.f.weapon_wait_ms = 0;
        }
        self.face(leader, follower, true);
        self.close_in(leader, follower, opening.distance);
        true
    }

    /// `a` looks straight at `d` (level, its pitch kept) and `d` straight
    /// back, its pitch `a`'s turned over when `mirror`, else its own.
    fn face(&mut self, a: usize, d: usize, mirror: bool) {
        let yaw = sweep::yaw_to(self.men[a].ps.origin, self.men[d].ps.origin);
        let pitch = self.men[a].ps.view[0];
        self.men[a].ps.set_view([pitch, yaw, 0.0]);
        let back = blades::normalize_180(yaw + 180.0);
        let theirs = &mut self.men[d].ps;
        let their_pitch = if mirror { 0.0 - pitch } else { theirs.view[0] };
        theirs.set_view([their_pitch, back, 0.0]);
    }

    /// Brings `att` and `def` to `ideal` units apart along the line between
    /// them: `att` takes half the error, then `def` all that is left. Each
    /// moves as far as its box goes through the level, not at all from
    /// inside a solid.
    fn close_in(&mut self, att: usize, def: usize, ideal: f32) {
        for (mover, other, share) in [(att, def, 0.5), (def, att, 1.0)] {
            let from = self.men[mover].ps.origin;
            let mut way = math::sub(self.men[other].ps.origin, from);
            let error = math::normalize(&mut way) - ideal;
            let goal = math::mad(from, error * share, way);
            let extents = Extents {
                mins: [
                    -motion::HALF_WIDTH * UNIT,
                    -motion::HALF_WIDTH * UNIT,
                    motion::SOLE_Z * UNIT,
                ],
                maxs: [
                    motion::HALF_WIDTH * UNIT,
                    motion::HALF_WIDTH * UNIT,
                    self.men[mover].ps.maxs_z * UNIT,
                ],
            };
            let trace = self.level.with(self.states.as_deref(), |world| {
                world.trace(
                    scale(from, UNIT),
                    scale(goal, UNIT),
                    &extents,
                    Contents::SOLID,
                )
            });
            if !trace.start_solid && !trace.all_solid {
                self.men[mover].ps.origin = scale(trace.end, 1.0 / UNIT);
            }
        }
    }

    /// Step 4: The locks: each pair once, the lower id first (rulebook 9.3, 9.4).
    fn locks(&mut self) {
        for a in 0..self.men.len() {
            let Some(mine) = self.men[a].f.saber.lock else {
                continue;
            };
            let d = self.find(mine.enemy).filter(|&d| {
                self.men[d]
                    .f
                    .saber
                    .lock
                    .is_some_and(|l| l.enemy == self.men[a].id)
            });
            let Some(d) = d else {
                self.unlock(a);
                continue;
            };
            if d < a {
                continue;
            }
            self.contest(a, d);
        }
    }

    /// A lock that lost its other side.
    fn unlock(&mut self, at: usize) {
        let saber = &mut self.men[at].f.saber;
        saber.lock = None;
        saber.lock_until = 0;
        saber.hand = Hand::Risen;
    }

    /// One tick of the lock between `a` and `d` (`a` the lower id;
    /// rulebook 9.3): a break, the presses banking hits, a hit spent once
    /// a JA frame to push the lock a step, a win at its end; else both held
    /// facing, still, on their frames.
    fn contest(&mut self, a: usize, d: usize) {
        let now = self.now;
        let (ma, md) = (&self.men[a], &self.men[d]);
        let broken = now >= ma.f.saber.lock_until
            || !ma.f.alive()
            || !md.f.alive()
            || !lock::in_lock_pose(ma.ps.torso.anim)
            || !lock::in_lock_pose(md.ps.torso.anim)
            || !lock::in_reach_with_rules(ma.ps.origin, md.ps.origin, self.book);
        if broken {
            self.end_lock(a, d, false, 0);
            return;
        }
        for at in [a, d] {
            self.bank(at);
        }
        let level = self.level;
        let anims = &level.anims;
        for (me, them) in [(a, d), (d, a)] {
            let Some(mut mine) = self.men[me].f.saber.lock else {
                return;
            };
            if !mine.advance {
                continue;
            }
            mine.advance = false;
            let strength =
                self.men[me].offence(self.book) + self.book.saber_locks.contest.strength_bonus;
            match lock::advance(anims, &mine, strength) {
                None => {
                    self.men[me].f.saber.lock = Some(mine);
                    self.end_lock(me, them, true, strength);
                    return;
                }
                Some((frame, remaining)) => {
                    mine.frame = frame;
                    self.men[me].f.saber.lock = Some(mine);
                    if let Some(theirs) = self.men[them].f.saber.lock.as_mut() {
                        theirs.frame = lock::mirror(anims, theirs.anim, remaining);
                    }
                }
            }
        }
        self.face(a, d, false);
        for at in [a, d] {
            let man = &mut self.men[at];
            let Some(mine) = man.f.saber.lock else {
                continue;
            };
            let left = man
                .f
                .saber
                .lock_until
                .wrapping_sub(now)
                .min(i32::MAX as u64) as i32;
            man.ps.velocity = [0.0; 3];
            for part in [&mut man.ps.legs, &mut man.ps.torso] {
                part.anim = mine.anim;
                part.timer = left;
            }
            man.f.weapon_wait_ms = 0;
            man.f.pose.freeze(mine.anim, mine.frame, anims, now);
        }
    }

    /// A locked fighter's presses: a new press banks hits (more with a
    /// strong arm), and once a JA frame a banked hit is taken up to push.
    fn bank(&mut self, at: usize) {
        let contest = &self.book.saber_locks.contest;
        let advance_ms = u64::from(power::ja_frame_ms(self.book));
        let man = &mut self.men[at];
        let Some(mut mine) = man.f.saber.lock else {
            return;
        };
        let held = man.f.last_command.buttons & buttons::ATTACK != 0;
        if held && !mine.pressed {
            let strong = man.sheet.modifier(Ability::Strength) >= contest.strong_arm;
            let hits = lock::press_hits_with_rules(man.style(), strong, self.rng, self.book);
            mine.hits = mine.hits.saturating_add(hits);
        }
        mine.pressed = held;
        if mine.hits > 0 && self.now >= mine.checked_ms + advance_ms {
            mine.checked_ms = self.now;
            if !mine.advance {
                mine.hits -= 1;
            }
            mine.advance = true;
        }
        man.f.saber.lock = Some(mine);
    }

    /// The lock between `w` and `l` ends (rulebook 9.4): won by `w` with
    /// `strength` when `victory`, else broken with `w` the lower id. Both
    /// play their breaks; a won lock's loser may be floored, shoved and
    /// killed, a broken one's pair pushed apart.
    fn end_lock(&mut self, w: usize, l: usize, victory: bool, strength: i32) {
        let now = self.now;
        let banked = self.men[w].f.saber.lock.map_or(0, |mine| mine.hits);
        let duel = self.pair_rules(w, l).blade_exchange();
        let super_break = if duel {
            victory && self.duel_super_break(l, strength)
        } else {
            lock::super_breaks_with_rules(strength, banked, self.rng, self.book)
        };
        let anim_of = |man: &Man| man.f.saber.lock.map_or(man.ps.torso.anim, |mine| mine.anim);
        let (won, lost) = lock::breaks(
            anim_of(&self.men[w]),
            anim_of(&self.men[l]),
            victory,
            super_break,
        );
        let anims = &self.level.anims;
        for (at, outcome, loser) in [(w, won, false), (l, lost, true)] {
            let man = &mut self.men[at];
            if man.f.alive() {
                motion::react(&mut man.ps, anims, outcome.anim, false);
                if let Some(mv) = outcome.saber_move {
                    man.f.saber.current_move = mv;
                }
                if outcome.defenceless {
                    man.ps.torso.timer += self.book.saber_locks.end.defenceless_ms;
                }
            }
            let saber = &mut man.f.saber;
            saber.lock = None;
            saber.lock_until = 0;
            saber.blocked = Blocked::None;
            let broken = loser && victory && outcome.saber_move.is_some_and(Move::broken);
            man.f.weapon_wait_ms = if broken { man.ps.torso.timer } else { 0 };
        }
        let from = self.men[w].ps.origin;
        let to = self.men[l].ps.origin;
        if victory && duel {
            if self.men[l].f.alive() {
                self.duel_lock_won(w, l, strength);
            }
        } else if victory {
            if banked > 0 && !super_break && self.men[l].f.alive() {
                let winner = self.men[w].id;
                let loss_down_ms = self.book.saber_locks.end.loss_down_ms;
                let loser = &mut self.men[l];
                loser.f.knock_down(now, loss_down_ms);
                loser.ps.velocity = lock::shove_with_rules(from, to, true, self.book);
                loser.f.last_attacker = Some((winner, now));
                if loser.sheet.flags & flags::PLOT == 0 {
                    let most = i32::from(loser.sheet.max_hp.max(1));
                    let percent = loser.f.hp / most;
                    if lock::loss_kills_with_rules(percent, self.rng, self.book) {
                        self.hits.push(Hit {
                            attacker: winner,
                            target: self.men[l].id,
                            source: Source::Script {
                                damage: u16::MAX,
                                damage_type: None,
                                cast: false,
                                shot: None,
                                staged: false,
                            },
                            point: None,
                            direction: None,
                        });
                    }
                }
            }
        } else {
            self.men[l].ps.velocity = lock::shove_with_rules(from, to, false, self.book);
            self.men[w].ps.velocity = lock::shove_with_rules(to, from, false, self.book);
            self.men[l].f.saber.hand = Hand::Risen;
        }
        self.men[w].f.saber.hand = Hand::Risen;
    }

    /// Step 4: The kicks (rulebook 10.2): each kick in its striking window,
    /// in id order, hits the first body ahead of the kicker's middle once;
    /// a foe is also shoved, lifted and perhaps floored.
    fn kicks(&mut self) {
        for a in 0..self.men.len() {
            if !self.men[a].f.alive() {
                continue;
            }
            let man = &self.men[a];
            let Some(kick) = kick::kick_with_rules(
                &man.ps,
                &self.level.anims,
                self.now,
                man.kit.bare,
                self.book,
            ) else {
                continue;
            };
            self.land_kick(a, kick);
        }
    }

    /// `a`'s kick traced ahead, and what it does to whoever it meets.
    fn land_kick(&mut self, a: usize, kick: kick::Kick) {
        let now = self.now;
        let kicks = &self.book.saber_moves.kicks;
        let ps = &self.men[a].ps;
        let bare = self.men[a].kit.bare;
        let air_kick = matches!(
            ps.legs.anim,
            motion::Anim::BOTH_A7_KICK_F_AIR
                | motion::Anim::BOTH_A7_KICK_B_AIR
                | motion::Anim::BOTH_A7_KICK_L_AIR
                | motion::Anim::BOTH_A7_KICK_R_AIR
        );
        // A kick traces from the middle of the kicker's box. A bare-handed
        // kicker's split kick (in the air on its hop) and air kicks trace
        // lower, where its feet are (`duel::kicks::BARE_KICK_HEIGHT`).
        let [split_height, air_height] = self.book.duel.kicks.bare_kick_height;
        let height = match (bare, ps.legs.anim) {
            (true, motion::Anim::BOTH_A7_KICK_RL) => split_height,
            (true, _) if air_kick => air_height,
            _ => 0.5,
        };
        let reach = if air_kick && bare {
            kick.reach.min(self.book.duel.kicks.bare_air_reach)
        } else {
            kick.reach
        };
        let start = math::add(ps.origin, [0.0, 0.0, ps.maxs_z * height]);
        let segment = sweep::Segment {
            from: start,
            to: math::mad(start, reach, kick.direction),
            length: reach,
        };
        let bodies = self.targets(a, reach + 32.0);
        let Some(&(victim, _, point, _)) = self.cut(&bodies, &[segment], kicks.r#box).first()
        else {
            return;
        };
        let Some(d) = self.find(victim) else {
            return;
        };
        if self.men[a].scene || self.men[d].scene {
            return;
        }
        if self.men[a]
            .f
            .saber
            .kicked
            .is_some_and(|(id, until)| id == victim && until > now)
        {
            return;
        }
        let kicker = &mut self.men[a];
        let legs_ms = u64::try_from(kicker.ps.legs.timer).unwrap_or(0);
        kicker.f.saber.kicked = Some((victim, now + legs_ms));
        let hardest = roll_between(self.rng, 1, kicks.hardest_one_in) == kicks.hardest_one_in;
        let points = kicks.points[usize::from(hardest)];
        self.hits.push(Hit {
            attacker: self.men[a].id,
            target: victim,
            source: Source::Power {
                points,
                extra: 0,
                area: false,
                pushes: false,
                damage_type: Some(type_rows::BLUDGEONING),
            },
            point: Some(point),
            direction: Some(kick.direction),
        });
        // A kick with bare hands also deals what the kicker's Strength and
        // Unarmed Specialist add to a punch, under both rule sets.
        if let Some(weapon) = kick_bonus(&self.men[a], self.book) {
            self.hits.push(Hit {
                attacker: self.men[a].id,
                target: victim,
                source: Source::Weapon {
                    weapon,
                    cadence_ms: damage::whole_cadence_ms(self.book),
                    share: 1000,
                    area: false,
                    second: None,
                    sure: true,
                },
                point: Some(point),
                direction: Some(kick.direction),
            });
        }
        // A grapple finisher holds its pair where it put them
        // (`world::grapples`): a kick hurts them but neither moves nor
        // staggers nor floors them.
        if !self.foes(a, d)
            || self.men[d].ps.flags & motion::motion_flags::KNOCKBACK_HOLD != 0
            || self.men[d].f.grapple.is_some()
        {
            return;
        }
        if self.pair_rules(a, d).duel_kicks() && self.men[d].saber_out() {
            self.duel_kicked(a, d, kick);
            return;
        }
        let (low, high) = kick.push;
        let mut shove = self.rng.range(low, high).trunc();
        if shove >= kicks.shove_from && roll_between(self.rng, 0, kicks.shove_one_in - 1) == 0 {
            shove = kicks.shove;
        }
        let quick_bare = self.men[a].kit.bare && self.men[a].f.unarmed.kick_power_ms == 0;
        let kicker = self.men[a].id;
        let victim = &self.men[d];
        let mut floored = !quick_bare
            && kick::floors(
                &victim.ps,
                victim.f.weapon_wait_ms,
                victim.saber_out(),
                victim.f.saber.floored(),
            );
        // Under the Advanced rules, and from bare hands under either rule
        // set, a kick that floors guards its victim against the next.
        let guarded = self.pair_rules(a, d).duel_kicks() || self.men[a].kit.bare;
        if guarded && self.duel_kick_guard(d, floored) {
            floored = false;
        }
        let victim = &mut self.men[d];
        victim.ps.velocity = math::mad(victim.ps.velocity, shove, kick.direction);
        victim.ps.velocity[2] = kicks.lift;
        if victim.f.alive() && floored {
            victim.f.knock_down(now, kicks.down_ms);
        } else if victim.f.alive() && quick_bare && victim.f.unarmed.stagger_guard_until <= now {
            victim.f.unarmed.stagger_guard_until = now + self.book.duel.kicks.stagger_guard_ms;
            let anims = &self.level.anims;
            motion::react(&mut victim.ps, anims, motion::Anim::BOTH_PAIN1, false);
        }
        victim.f.last_attacker = Some((kicker, now));
    }

    /// Step 5: The thrown sabers (see `saber::throw`).
    fn throws(&mut self, authority: bool) {
        let dt = self.msec as f32 / 1000.0;
        for a in 0..self.men.len() {
            let Some(mut t) = self.men[a].f.saber.thrown else {
                continue;
            };
            let man = &self.men[a];
            if !man.f.alive() {
                self.men[a].f.saber.thrown = None;
                continue;
            }
            let hand = hand_of(man);
            let alt = man.f.last_command.buttons & buttons::ALT_ATTACK != 0
                || throw::by_power(&man.f.last_command);
            let attack = man.f.last_command.buttons & buttons::ATTACK != 0;
            let cannot = man.f.force.gripped_by.is_some() || man.f.force.stunned(self.now);
            let out_ms = self.now.saturating_sub(t.since);
            let out = &self.book.saber_throw.out;
            let back = &self.book.saber_throw.back;
            let down = &self.book.saber_throw.down;
            match t.flight {
                Flight::Leaving => {
                    // From the hilt, where the blade last was.
                    t.at = self.placed[a][0]
                        .map(|sweep| sweep.now.muzzle)
                        .or(
                            blades::fresh_with_rules(man.f.trails[0], self.now, self.book)
                                .map(|trail| trail.muzzle),
                        )
                        .unwrap_or(hand);
                    let (forward, ..) = math::angle_vectors(man.ps.view);
                    t.velocity = math::scale(forward, out.out_speed);
                    t.flight = Flight::Out;
                    t.since = self.now;
                    t.aim_at = self.now
                        + if t.level >= 3 {
                            out.aim_l3_ms
                        } else {
                            out.aim_l2_ms
                        };
                }
                Flight::Out => {
                    let reach = out.range_per_level * f32::from(t.level.max(1));
                    let too_far = math::length(math::sub(t.at, man.ps.origin)) > reach;
                    let let_go = out_ms >= out.hold_ms && (!alt || out_ms >= out.max_out_ms);
                    if cannot || let_go || too_far {
                        t.turn_back(self.now);
                    } else if t.level >= 2 && self.now >= t.aim_at {
                        t.steer(self.crosshair(a), out.aimed_speed);
                        t.aim_at = self.now
                            + if t.level >= 3 {
                                out.aim_l3_ms
                            } else {
                                out.aim_l2_ms
                            };
                    }
                    if t.flight == Flight::Out && !self.fly(&mut t, dt, false) {
                        t.turn_back(self.now);
                    }
                }
                Flight::Back => {
                    let distance = math::length(math::sub(hand, t.at));
                    if distance < back.catch {
                        let f = &mut self.men[a].f;
                        f.saber.thrown = None;
                        f.weapon_wait_ms = back.catch_ms;
                        continue;
                    }
                    if self.now >= t.aim_at {
                        t.steer(
                            hand,
                            Thrown::home_speed_with_rules(t.level, distance, self.book),
                        );
                        t.aim_at = self.now + back.aim_back_ms;
                    }
                    self.fly(&mut t, dt, true);
                }
                Flight::Falling => {
                    t.velocity[2] -= down.gravity * dt;
                    if out_ms >= down.auto_return_ms {
                        t.flight = Flight::Back;
                        t.since = self.now;
                        t.aim_at = self.now;
                    } else if !self.fall(&mut t, dt) {
                        t.flight = Flight::Lying;
                        t.velocity = [0.0; 3];
                        t.since = self.now;
                    }
                }
                Flight::Lying => {
                    if (out_ms >= down.retrieve_ms && attack) || out_ms >= down.auto_return_ms {
                        t.flight = Flight::Back;
                        t.since = self.now;
                        t.aim_at = self.now;
                    }
                }
            }
            if authority
                && matches!(t.flight, Flight::Out | Flight::Back)
                && self.now >= t.hit_until
            {
                self.throw_hit(a, &mut t);
            }
            self.men[a].f.saber.thrown = Some(t);
        }
    }

    /// Moves a thrown saber one tick; `false` when the level stopped it
    /// (it stays where it met the level). Coming home it goes through.
    fn fly(&self, t: &mut Thrown, dt: f32, through: bool) -> bool {
        let next = math::mad(t.at, dt, t.velocity);
        if through {
            t.at = next;
            return true;
        }
        let trace = self.trace(
            t.at,
            next,
            self.book.saber_throw.hits.half_size,
            Contents::SOLID,
        );
        if trace.start_solid || trace.fraction < 1.0 {
            t.at = scale(trace.end, 1.0 / UNIT);
            return false;
        }
        t.at = next;
        true
    }

    /// Moves a falling saber one tick; `false` when it came to rest. It
    /// bounces off what it meets (`throw::bounce`), so a saber knocked into
    /// a wall drops to the floor below instead of staying in the air there.
    /// A saber that starts inside a solid lies where it is.
    fn fall(&self, t: &mut Thrown, dt: f32) -> bool {
        let next = math::mad(t.at, dt, t.velocity);
        let trace = self.trace(
            t.at,
            next,
            self.book.saber_throw.hits.half_size,
            Contents::SOLID,
        );
        if trace.start_solid {
            return false;
        }
        if trace.fraction >= 1.0 {
            t.at = next;
            return true;
        }
        let at = scale(trace.end, 1.0 / UNIT);
        let normal = trace.plane.normal;
        match throw::bounce_with_rules(t.velocity, normal, self.book) {
            Some(velocity) => {
                // One unit off the surface, as JA's bounce moves it, so the
                // next trace starts clear.
                t.at = math::add(at, normal);
                t.velocity = velocity;
                true
            }
            None => {
                t.at = at;
                false
            }
        }
    }

    /// Where `a`'s view meets the world (units): from a player's crosshair
    /// point, a creature's eye, along its view as far as any throw reaches.
    fn crosshair(&self, a: usize) -> Vec3 {
        let man = &self.men[a];
        let from = if man.avatar {
            mind::crosshair(&man.ps)
        } else {
            mind::eye(&man.ps)
        };
        let (forward, ..) = math::angle_vectors(man.ps.view);
        let end = math::mad(from, VIEW_REACH, forward);
        scale(self.trace(from, end, 0.0, Contents::SOLID).end, 1.0 / UNIT)
    }

    /// A flying saber's hit: the nearest character whose origin is within
    /// reach in clear sight and whom its owner may harm; a block parries
    /// (and may knock it down).
    fn throw_hit(&mut self, a: usize, t: &mut Thrown) {
        let hits = &self.book.saber_throw.hits;
        let reach = t.reach_with_rules(self.book);
        let victim = (0..self.men.len())
            .filter(|&d| d != a && self.men[d].f.alive() && self.foes(a, d))
            .map(|d| (d, math::length(math::sub(t.at, self.men[d].ps.origin))))
            .filter(|&(_, distance)| distance <= reach)
            .filter(|&(d, _)| {
                (self.level).sees(self.states.as_deref(), t.at, self.men[d].ps.origin)
            })
            .min_by(|x, y| x.1.total_cmp(&y.1));
        let placeable = self.men[a]
            .party
            .then(|| {
                self.hostile_placeables
                    .iter()
                    .map(|&(oid, pos)| (oid, math::length(math::sub(t.at, pos)), pos))
                    .filter(|&(_, distance, _)| distance <= reach)
                    .filter(|&(_, _, pos)| self.level.sees(self.states.as_deref(), t.at, pos))
                    .min_by(|x, y| x.1.total_cmp(&y.1))
            })
            .flatten();
        if let Some((oid, p_dist, _)) = placeable
            && victim.is_none_or(|(_, c_dist)| p_dist < c_dist)
        {
            t.hit_until = self.now + hits.hit_every_ms;
            let man = &self.men[a];
            let mut direction = t.velocity;
            math::normalize(&mut direction);
            self.hits.push(Hit {
                attacker: man.id,
                target: oid,
                source: Source::Weapon {
                    weapon: held_with_rules(&man.sheet, &man.f, self.book),
                    cadence_ms: hits.cadence_ms,
                    share: 1000,
                    area: false,
                    second: None,
                    sure: false,
                },
                point: Some(t.at),
                direction: Some(direction),
            });
            if self.authority {
                let row = if t.level >= 2 {
                    crate::combat::spells::FORCE_POWER_LIGHT_SABER_THROW_ADVANCED
                } else {
                    crate::combat::spells::FORCE_POWER_LIGHT_SABER_THROW
                };
                self.spells.push(super::scripts::SpellAt {
                    caster: man.id,
                    target: oid,
                    row,
                    harmful: true,
                });
            }
            t.turn_back(self.now);
            return;
        }
        let Some((d, _)) = victim else {
            return;
        };
        t.hit_until = self.now + hits.hit_every_ms;
        let (thrower, weapon) = (self.men[a].id, self.men[a].delivery());
        let duel = self.pair_rules(a, d).block_button();
        let parried = if duel {
            self.duel_guard(d, t.at, None) != crate::combat::saber::duel::exchange::Guard::None
        } else {
            self.blocks(d, t.at, Against::Thrown)
        };
        if parried {
            let tick = self.tick;
            let at = self.parried_at(d, t.at);
            // Whether the block knocks the flying saber down is read at the
            // blocker's level, which under the Advanced rules is the same
            // for every melee weapon in hand (`block_level`).
            let level = self.block_level(d);
            let defender = &mut self.men[d];
            defender.f.saber.blocked =
                defence::parry_for_with_rules(&defender.ps, t.at, false, self.book);
            defender.record(thrower, Outcome::Parried, tick, weapon, at);
            if throw::blocked_down_with_rules(
                level,
                t.level,
                roll_between(self.rng, 1, 10),
                self.book,
            ) {
                let (forward, ..) = math::angle_vectors([0.0, self.men[d].ps.view[1], 0.0]);
                *t = Thrown::knocked(
                    t.at,
                    math::scale(forward, self.book.saber_throw.down.knocked_speed),
                    self.now,
                );
                return;
            }
            t.turn_back(self.now);
            return;
        }
        if duel && self.men[d].saber_out() {
            self.duel_thrown_hit(d);
        }
        let man = &self.men[a];
        let mut direction = t.velocity;
        math::normalize(&mut direction);
        self.hits.push(Hit {
            attacker: thrower,
            target: self.men[d].id,
            source: Source::Weapon {
                weapon: held_with_rules(&man.sheet, &man.f, self.book),
                cadence_ms: hits.cadence_ms,
                share: 1000,
                area: false,
                second: None,
                sure: false,
            },
            point: Some(t.at),
            direction: Some(direction),
        });
        t.turn_back(self.now);
    }

    /// Step 6: The saber boxes bolts clip against: lit lightsabers of those who
    /// block with them, each blade a row of small boxes (`blades::bolt_boxes`).
    fn boxes(&self) -> Vec<(SimId, Vec3, Vec3)> {
        let book = self.book;
        (0..self.men.len())
            .filter(|&at| self.solid(at) && self.men[at].blade().is_some_and(|b| b.saber))
            .flat_map(|at| {
                let id = self.men[at].id;
                self.placed[at]
                    .iter()
                    .flatten()
                    .flat_map(move |slot| blades::bolt_boxes_with_rules(&slot.now, book))
                    .map(move |(min, max)| (id, min, max))
            })
            .collect()
    }

    /// Step 6: What the history keeps of everyone this tick (C18): its
    /// blades, whether they stop others', and its guard against blades
    /// ready to block (the arc left for the attacker's point).
    fn fences(&self) -> Vec<(SimId, Fence)> {
        (0..self.men.len())
            .map(|at| {
                let level = self.block_level(at);
                let man = &self.men[at];
                let ready = man.saber_out()
                    && level > 0
                    && defence::ready(&man.guard(level, self.now), self.now);
                let guard = ready.then_some(Stand {
                    level,
                    origin: man.ps.origin,
                    yaw: man.ps.view[1],
                });
                let fence = Fence {
                    blades: self.placed[at],
                    solid: self.solid(at),
                    guard,
                };
                (man.id, fence)
            })
            .collect()
    }

    /// Step 6: Each placed blade's place, for the next tick's sweep, kept
    /// only while a swing is under way (a start, an attack, a transition or
    /// a return): an idle blade sweeps nothing, and a place that changes
    /// every tick would cost every snapshot its bytes (a delegated decision:
    /// JA keeps every blade's; an idle blade's sweep then starts from where
    /// it is, and its clash test sees the blade as it stands).
    fn trails(&mut self) {
        for (man, sweeps) in self.men.iter_mut().zip(&self.placed) {
            let mv = man.f.saber.current_move;
            let swinging = mv.attack() || mv.in_between();
            for (trail, sweep) in man.f.trails.iter_mut().zip(sweeps) {
                *trail = sweep
                    .filter(|_| swinging)
                    .map(|sweep| sweep.trail(self.now));
            }
        }
    }
}

pub(super) fn could_turn_with_rules(
    rules: SaberRules,
    fighter: &Fighter,
    sheet: &Sheet,
    bolt: &crate::combat::Missile,
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    if !bolt.blockable || !fighter.can_defend(now) {
        return false;
    }
    let kit = Kit::of(sheet);
    match kit
        .blade(fighter.hand)
        .filter(|_| saber_out(fighter, sheet))
    {
        Some(_) if rules.bolt_blocks() => kit.jedi_defense > 0,
        Some(blade) => defence::can_turn_bolt_with_rules(
            kit.defence(blade),
            held_with_rules(sheet, fighter, book).deflect,
            book,
        ),
        None => bare_level(fighter, sheet, 0, book) > 0,
    }
}

/// Whether a bolt gets past `fighter`, an NPC with `sheet`, at tick `tick`
/// (each `msec` long) because of the bolts it turned lately
/// (`defence::overwhelm_percent`). The roll is made only when the chance is
/// above 0.
pub(super) fn overwhelmed_with_rules(
    fighter: &Fighter,
    sheet: &Sheet,
    (tick, msec): (u64, u32),
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> bool {
    let turned = defence::bolts_turned_lately_with_rules(fighter, tick, msec, book);
    let percent = defence::overwhelm_percent_with_rules(Kit::of(sheet).jedi_defense, turned, book);
    percent > 0 && rng.below(100) < percent
}

/// A bolt's `fate` after an NPC with `sheet` turned it: a turned bolt
/// strays by the NPC's spread (`defence::creature_stray`).
pub(super) fn creature_fate_with_rules(
    fate: BoltFate,
    sheet: &Sheet,
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> BoltFate {
    match fate {
        BoltFate::Turned(way) => BoltFate::Turned(defence::creature_stray_with_rules(
            way,
            Kit::of(sheet).jedi_defense,
            rng,
            book,
        )),
        BoltFate::Absorbed => BoltFate::Absorbed,
    }
}

/// A lit lightsaber in `fighter`'s hand, not thrown.
fn saber_out(fighter: &Fighter, sheet: &Sheet) -> bool {
    Kit::of(sheet)
        .blade(fighter.hand)
        .is_some_and(|blade| blade.saber)
        && fighter.saber.on
        && fighter.saber.thrown.is_none()
}

/// The bolt level `fighter` turns bolts at without a lightsaber: its Force
/// Deflection's or Force Redirection's, moved by its weapon's deflection
/// bonus less `penalty` (the shooter's Precise Shot's, `force::deflection`);
/// 0 when it knows neither.
fn bare_level(fighter: &Fighter, sheet: &Sheet, penalty: i8, book: &rules::RuleBook) -> u8 {
    let deflect = passive::deflect_after(held_with_rules(sheet, fighter, book).deflect, penalty);
    crate::combat::force::deflection::bolt_level_with_rules(sheet, deflect, book)
}

/// A bolt that met `fighter` on its body at `at`, turned without a
/// lightsaber by TSL's Force Deflection or Force Redirection
/// (`force::deflection`), under either saber rules: when the fighter is
/// not knocked down, holds no attack, holds no hand out for a power and is
/// past its bolt cooldown, and the bolt comes from inside the arc of its
/// bolt level. It is absorbed or sent on as a blade's would be
/// (`defence::bolt`), the cooldown set and the event recorded.
#[allow(clippy::too_many_arguments)]
fn bare_block(
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    bolt: &crate::combat::Missile,
    at: Vec3,
    (shooter, penalty): (Option<Vec3>, i8),
    (now, tick): (u64, u64),
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> Option<BoltFate> {
    let deflect = passive::deflect_after(held_with_rules(sheet, fighter, book).deflect, penalty);
    let level =
        crate::combat::force::deflection::bolt_level_roll_with_rules(sheet, deflect, rng, book);
    let now_level = defence::bolt_level_now(ps, fighter.last_command.forward < 0, level);
    let ready = !fighter.saber.floored()
        && fighter.last_command.buttons & buttons::ATTACK == 0
        && !fighter.force.hand_out(now)
        && fighter.saber.bolt_block_until < now;
    if !ready
        || !defence::in_arc_with_rules(ps.origin, ps.view[1], now_level, at, Against::Bolt, book)
    {
        return None;
    }
    let away = shooter.unwrap_or_else(|| math::sub(math::scale(at, 2.0), ps.origin));
    let (fate, cooldown) = defence::bolt_with_rules(ps, now_level, at, away, rng, now, book);
    fighter.saber.bolt_block_until = cooldown;
    fighter.record(Event {
        sequence: 0,
        tick,
        by: Some(bolt.owner),
        result: Outcome::Deflected,
        location: Location::None,
        damage: 0,
        weapon: Some(bolt.weapon.delivery),
        at: Some(Event::units(at)),
        visual: None,
        wild: false,
    });
    Some(fate)
}

/// A bolt that met `fighter` (standing as `ps`, with `sheet`) at `at`, on
/// its body or, `on_blade`, on its saber box (rulebook 7.5, I23 2.5): a lit
/// lightsaber in hand turns a blockable bolt, on the body only by state
/// (C6's arc for bolts, the level moved by the saber's deflect property,
/// the cooldown out, a level left as it stands), on the blade always
/// (QUIRKS.md Q-0047). The bolt is absorbed or sent on
/// (`defence::bolt`), the cooldown set, the reflect parry played (on the
/// blade only with the weapon idle), the event recorded. `None` when it
/// is not turned. Without a lit lightsaber, TSL's Force Deflection or
/// Force Redirection may turn it on the body (`bare_block`). A fighter
/// who cannot defend itself (`Fighter::can_defend`) turns no bolt under
/// either rule set, on its body or on its blade. The shooter's Precise
/// Shot takes `penalty` off the deflection bonus under both rule sets
/// (`passive::deflect_penalty`).
#[allow(clippy::too_many_arguments)]
pub(super) fn bolt_block_with_rules(
    (rules, player): (SaberRules, bool),
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    bolt: &crate::combat::Missile,
    at: Vec3,
    on_blade: bool,
    (shooter, penalty): (Option<Vec3>, i8),
    (now, tick): (u64, u64),
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> Option<BoltFate> {
    if !bolt.blockable || !fighter.can_defend(now) {
        return None;
    }
    let lit_saber = saber_out(fighter, sheet);
    if let Some(reflect) = fighter.effects.assured_deflection(now)
        && (lit_saber || !on_blade)
    {
        let away = shooter.unwrap_or_else(|| math::sub(math::scale(at, 2.0), ps.origin));
        let level = if reflect > 0 && shooter.is_some() {
            3
        } else {
            2
        };
        let (fate, _) = defence::bolt_with_rules(ps, level, at, away, rng, now, book);
        fighter.saber.bolt_block_until = 0;
        if lit_saber && (!on_blade || fighter.weapon_wait_ms <= 0) {
            fighter.saber.blocked = defence::parry_for_with_rules(ps, at, true, book);
        }
        fighter.record(Event {
            sequence: 0,
            tick,
            by: Some(bolt.owner),
            result: Outcome::Deflected,
            location: Location::None,
            damage: 0,
            weapon: Some(bolt.weapon.delivery),
            at: Some(Event::units(at)),
            visual: None,
            wild: false,
        });
        return Some(fate);
    }
    if !lit_saber {
        // Without a lit lightsaber, only on the body (a blade has no box).
        let shot = (shooter, penalty);
        return (!on_blade)
            .then(|| bare_block(fighter, ps, sheet, bolt, at, shot, (now, tick), rng, book))
            .flatten();
    }
    let kit = Kit::of(sheet);
    let blade = kit.blade(fighter.hand)?;
    let deflect = passive::deflect_after(held_with_rules(sheet, fighter, book).deflect, penalty);
    if rules.bolt_blocks() {
        // The Advanced rules decide who turns a bolt (the Jedi Defense feat
        // and its arc, for a player and a creature alike), what it costs,
        // where it goes and the pose. A creature's pause before it blocks a
        // blade again still follows JA's bolt level.
        let fate = duel::bolt_block_with_rules(
            player,
            fighter,
            ps,
            sheet,
            bolt,
            at,
            on_blade,
            (shooter, penalty),
            (now, tick),
            rng,
            book,
        );
        if !player && fate.is_some() {
            let level = defence::bolt_level_roll_with_rules(kit.defence(blade), deflect, rng, book);
            let now_level = defence::bolt_level_now(ps, fighter.last_command.forward < 0, level);
            fighter.saber.bolt_block_until = defence::cooldown_with_rules(now_level, now, book);
        }
        return fate;
    }
    let level = defence::bolt_level_roll_with_rules(kit.defence(blade), deflect, rng, book);
    let now_level = defence::bolt_level_now(ps, fighter.last_command.forward < 0, level);
    let guard = Guard {
        saber: &fighter.saber,
        ps,
        weapon_wait_ms: fighter.weapon_wait_ms,
        level,
        attack_held: fighter.last_command.buttons & buttons::ATTACK != 0,
        hand_out: fighter.force.hand_out(now),
    };
    if !(on_blade
        || (now_level > 0 && defence::can_block_with_rules(&guard, at, Against::Bolt, now, book)))
    {
        return None;
    }
    let away = shooter.unwrap_or_else(|| math::sub(math::scale(at, 2.0), ps.origin));
    let (fate, cooldown) = defence::bolt_with_rules(ps, now_level, at, away, rng, now, book);
    fighter.saber.bolt_block_until = cooldown;
    if !on_blade || fighter.weapon_wait_ms <= 0 {
        fighter.saber.blocked = defence::parry_for_with_rules(ps, at, true, book);
    }
    fighter.record(Event {
        sequence: 0,
        tick,
        by: Some(bolt.owner),
        result: Outcome::Deflected,
        location: Location::None,
        damage: 0,
        weapon: Some(bolt.weapon.delivery),
        at: Some(Event::units(at)),
        visual: None,
        wild: false,
    });
    Some(fate)
}

/// A beast's attack as the blade it meets reads it (`strike_block`).
#[derive(Debug, Clone, Copy)]
pub(super) struct StrikeBlow {
    /// Where the beast stands.
    pub from: Vec3,
    /// Where its blow meets the body.
    pub at: Vec3,
    /// The beast's Strength modifier less the blocker's.
    pub stronger: i32,
    /// KOTOR's attack roll made it a critical hit.
    pub critical: bool,
    /// KOTOR's chance that it hits, in thousandths (`damage::chance`).
    pub chance: i64,
}

/// What blocking `blow` takes from a player's bar under the Advanced rules:
/// `beasts::BLOCK`, `beasts::BLOCK_STRENGTH` more for each point the beast's
/// Strength modifier is over the blocker's, and `block::CRITICAL_TIMES`
/// times that for a critical hit.
fn strike_cost(blow: &StrikeBlow, book: &rules::RuleBook) -> i32 {
    let b = &book.creatures.beasts;
    let cost = b.block + b.block_strength * blow.stronger.max(0);
    if blow.critical {
        cost * book.duel.block.critical_times
    } else {
        cost
    }
}

/// Whether `fighter` (its sheet; its body `ps`) turns a beast's attack
/// with the blade in its hand, and what that takes (`rules::creatures::beasts`).
/// It must be able to defend, hold a lightsaber (lit, not thrown), a sword
/// or a staff, and face the beast (`duel::in_front`). A player under the
/// Advanced rules must hold block, not be swinging, and have the Stamina
/// the block takes (`strike_cost`), which it then loses. Under JA's rules,
/// and for a creature under either, the blade must be free to block
/// (`defence::ready`) and KOTOR's attack roll must miss; the roll is drawn
/// here from `rng`. The blade shows the parry that meets the blow.
#[cfg(feature = "probes")]
pub(super) fn strike_block(
    mode: (SaberRules, bool),
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    blow: StrikeBlow,
    now: u64,
    rng: &mut SimRng,
) -> bool {
    strike_block_with_rules(mode, fighter, ps, sheet, blow, now, rng, &rules::DEFAULTS)
}

/// [`strike_block`] reading a live [`rules::RuleBook`].
#[allow(clippy::too_many_arguments)]
pub(super) fn strike_block_with_rules(
    (rules, player): (SaberRules, bool),
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    blow: StrikeBlow,
    now: u64,
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> bool {
    let Some(blade) = Kit::of(sheet).blade(fighter.hand) else {
        return false;
    };
    let in_hand = !blade.saber || (fighter.saber.on && fighter.saber.thrown.is_none());
    let ahead =
        crate::combat::saber::duel::in_front_with_rules(ps.origin, ps.view[1], blow.from, book);
    if !in_hand || !ahead || !fighter.can_defend(now) {
        return false;
    }
    use crate::combat::saber::duel::{meter, standing};
    let current = fighter.saber.current_move;
    if rules.block_points() && player {
        let cost = strike_cost(&blow, book);
        let steady = !(current.broken() || current.kick() || current.attack());
        if !(fighter.saber.duel.block_held && steady && meter::meter(fighter) >= cost) {
            return false;
        }
        meter::spend(fighter, cost, standing::cap_with_rules(sheet.level, book));
    } else {
        let guard = Guard {
            saber: &fighter.saber,
            ps,
            weapon_wait_ms: fighter.weapon_wait_ms,
            level: 0,
            attack_held: fighter.last_command.buttons & buttons::ATTACK != 0,
            hand_out: fighter.force.hand_out(now),
        };
        if !defence::ready(&guard, now) || i64::from(rng.below(1000)) < blow.chance {
            return false;
        }
    }
    if fighter.weapon_wait_ms <= 0 {
        fighter.saber.blocked = defence::parry_for_with_rules(ps, blow.at, false, book);
    }
    true
}

/// What a fighter's stance shows at `now` (`skeleton::Wield`). A perfect
/// parry (`Duel::parry`) shows until it ends, while the fighter stays in
/// the ready move and is not down. While a held block's perfect block
/// window is open, the guard shows as aimed even after attack is let go,
/// and the stance shows the attempt from the press (`Duel::aimed_at`).
fn wield(f: &Fighter, now: u64) -> skeleton::Wield {
    let command = f.last_command;
    let saber = &f.saber;
    let duel = &saber.duel;
    let attempting = duel.block_held && now < duel.perfect_until;
    let parrying = duel.parry > 0
        && now < duel.parry_until
        && saber.current_move == crate::combat::saber::Move::READY
        && !saber.floored();
    skeleton::Wield {
        lit: saber.on,
        guard: duel.block_held.then(|| {
            skeleton::Guard::new(duel.aimed || attempting, command.forward, command.right)
        }),
        parry: parrying.then(|| skeleton::Parry {
            index: duel.parry - 1,
            at: duel.parry_at,
        }),
        pushed: parries_held(f),
        attempt: attempting.then_some(duel.aimed_at),
    }
}

/// Whether a fighter's held block is parrying an ordinary blow: the block
/// is held and the saber plays a parry. Only a player's body holds a block,
/// and a perfect block plays a knockaway, not a parry.
pub(crate) fn parries_held(f: &Fighter) -> bool {
    f.saber.duel.block_held && f.saber.current_move.parry()
}

/// Whether a fighter (standing as `ps`) sweeps to cut this tick: an
/// attack, or a special in its animation's power window, a super-break's
/// win, a spin. Its animation's strength, and whether its sweep arcs.
fn sweeping(
    anims: &motion::AnimTable,
    ps: &MotionState,
    f: &Fighter,
    book: &rules::RuleBook,
) -> Option<(i32, bool)> {
    let torso = ps.torso;
    let mv = f.saber.current_move;
    let spin = matches!(torso.anim, Anim::BOTH_SPINATTACK6 | Anim::BOTH_SPINATTACK7);
    let attacking = power::attacking(mv, f.saber.blocked, f.weapon_wait_ms)
        || power::final_break_won(torso.anim);
    let strength = power::animation_with_rules(anims, torso.anim, torso.timer, false, book);
    if !attacking || (strength == 0 && !spin) {
        return None;
    }
    let arcs = mv.attack()
        || motion::is_special_move(torso.anim)
        || motion::is_spin(torso.anim)
        || motion::is_leap(torso.anim);
    Some((strength, arcs))
}

/// How far each way a fighter's sweep traces a box (units): a melee
/// weapon's `rules::sabers::sweep::MELEE_BOX`, a saber's a line.
fn sweep_half(f: &Fighter, book: &rules::RuleBook) -> f32 {
    if f.weapon_wait_ms > 0 {
        book.sabers.sweep.melee_box
    } else {
        0.0
    }
}

/// Whether the level stops a box `half` units each way going from `from`
/// to `to` (units), as a sweep's cut stops at a wall.
fn walled(level: &crate::Level, states: Option<&[u8]>, half: f32, from: Vec3, to: Vec3) -> bool {
    let h = half * UNIT;
    let extents = Extents {
        mins: [-h; 3],
        maxs: [h; 3],
    };
    let wall = level.with(states, |world| {
        world.trace(
            scale(from, UNIT),
            scale(to, UNIT),
            &extents,
            Contents::SOLID,
        )
    });
    wall.fraction < 1.0 || wall.start_solid
}

/// Each segment's nearest body and where it entered, stopping at a wall
/// in front of one (`walled`: the way from a segment's start to where it
/// meets the body is not clear): who, the sweep's worth, the point, the
/// blade's way.
fn cut(
    bodies: &[Body],
    segments: &[sweep::Segment],
    half: f32,
    walled: impl Fn(Vec3, Vec3) -> bool,
) -> Vec<(SimId, f32, Vec3, Vec3)> {
    let mut out = Vec::new();
    for segment in segments {
        let nearest = bodies
            .iter()
            .filter_map(|body| Some((body.entity, sweep::enters(segment, body, half)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((entity, fraction)) = nearest else {
            continue;
        };
        let point = segment.at(fraction);
        if walled(segment.from, point) {
            break;
        }
        let direction = blades::toward(segment.from, segment.to).unwrap_or([0.0; 3]);
        out.push((
            SimId(entity & !BODY),
            segment.worth(fraction),
            point,
            direction,
        ));
    }
    out
}

/// Where a client's own blades cut the bodies it sees (I22 C20, the
/// contact sparks): its fighter `before` and `now` (its predictions a tick
/// apart, `now_ms` the later's time, standing as `ps`, with `sheet`)
/// swept as the authority sweeps (the same segments, box and walls),
/// through `bodies` as the client draws them (`sim::body`). Each body cut
/// once, where it was first met, with the blade's way there. What the
/// authority decides from the same view (C18) unless a blade or a guard
/// turns it; prediction shows neither.
pub fn seen_cuts(
    level: &crate::Level,
    states: Option<&[u8]>,
    (ps, sheet): (&MotionState, &Sheet),
    before: &Fighter,
    now: &Fighter,
    now_ms: u64,
    bodies: &[Body],
) -> Vec<(SimId, Vec3, Vec3)> {
    seen_cuts_with_rules(
        level,
        states,
        (ps, sheet),
        before,
        now,
        now_ms,
        bodies,
        &rules::DEFAULTS,
    )
}

/// [`seen_cuts`] reading a live [`rules::RuleBook`].
#[allow(clippy::too_many_arguments)]
pub fn seen_cuts_with_rules(
    level: &crate::Level,
    states: Option<&[u8]>,
    (ps, sheet): (&MotionState, &Sheet),
    before: &Fighter,
    now: &Fighter,
    now_ms: u64,
    bodies: &[Body],
    book: &rules::RuleBook,
) -> Vec<(SimId, Vec3, Vec3)> {
    let anims = &level.anims;
    let Some(data) = anims.skeleton() else {
        return Vec::new();
    };
    if bodies.is_empty() || !now.alive() || now.saber.locked(now_ms) {
        return Vec::new();
    }
    let Some((_, arcs)) = sweeping(anims, ps, now, book) else {
        return Vec::new();
    };
    let half = sweep_half(now, book);
    let walled = |from: Vec3, to: Vec3| walled(level, states, half, from, to);
    let slots =
        blades::slots_with_rules(&Kit::of_with_rules(sheet, book), &now.saber, now.hand, book);
    let mut out: Vec<(SimId, Vec3, Vec3)> = Vec::new();
    for (i, slot) in slots.iter().enumerate() {
        let (Some(slot), Some(trail)) =
            (slot, blades::fresh_with_rules(now.trails[i], now_ms, book))
        else {
            continue;
        };
        let Some(length) =
            slot.length_with_rules(data.saber_blade(slot.id).map(|b| b.length), book)
        else {
            continue;
        };
        let (b0, d0) = blades::fresh_with_rules(before.trails[i], now_ms, book)
            .map_or((trail.muzzle, trail.direction), |t| (t.muzzle, t.direction));
        let segments =
            sweep::segments_with_rules(b0, d0, trail.muzzle, trail.direction, length, arcs, book);
        for (victim, _, point, direction) in cut(bodies, &segments, half, walled) {
            if out.iter().all(|(seen, ..)| *seen != victim) {
                out.push((victim, point, direction));
            }
        }
    }
    out
}

/// What `man`'s swing owes at `now` (all of it when `ending`): who owes it,
/// each delivery, and the swing's move.
fn owed(
    man: &mut Man,
    now: u64,
    ending: bool,
    book: &rules::RuleBook,
) -> Vec<(SimId, sweep::Delivery, Move)> {
    let swung = man.f.swing.saber_move;
    man.f
        .swing
        .due_with_rules(now, ending, book)
        .into_iter()
        .map(|delivery| (man.id, delivery, swung))
        .collect()
}

/// Where a character's hand is, for a saber coming home (a stand-in: its
/// chest, the skeleton's hand being posed only near others).
fn hand_of(man: &Man) -> Vec3 {
    mind::chest(&man.ps)
}

/// The first blade's hilt's travel over the last tick, scaled to a JA
/// server frame (`power::JA_FRAME_MS`), if it had a fresh place.
fn hilt_motion(sweeps: &[Option<Sweep>; 2], msec: u32, book: &rules::RuleBook) -> Option<Vec3> {
    let sweep = sweeps[0]?;
    let before = sweep.before?;
    let scale = power::ja_frame_ms(book) as f32 / msec.max(1) as f32;
    let motion = math::scale(math::sub(sweep.now.muzzle, before.muzzle), scale);
    (motion != [0.0; 3]).then_some(motion)
}

/// Where two blades come nearest (the middle of their nearest points):
/// where they met.
fn midpoint(a: &crate::skeleton::Blade, b: &crate::skeleton::Blade) -> Vec3 {
    let (p, q) = (a.muzzle, b.muzzle);
    let (u, v) = (math::sub(a.tip, p), math::sub(b.tip, q));
    let w = math::sub(p, q);
    let (uu, uv, vv) = (math::dot(u, u), math::dot(u, v), math::dot(v, v));
    let (uw, vw) = (math::dot(u, w), math::dot(v, w));
    let denominator = uu * vv - uv * uv;
    let s = if denominator > 0.0 {
        ((uv * vw - vv * uw) / denominator).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let t = if vv > 0.0 {
        ((uv * s + vw) / vv).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let on_a = math::mad(p, s, u);
    let on_b = math::mad(q, t, v);
    math::scale(math::add(on_a, on_b), 0.5)
}

/// What a kick of `man` with bare hands deals beside a kick's own damage
/// (`kicks::POINTS`): a blow of no dice of its own, to which the damage roll
/// adds the kicker's Strength and its Unarmed Specialist dice
/// (`damage::weapon_roll`). None with a weapon in hand, or with neither a
/// Strength bonus nor the feat.
fn kick_bonus(man: &Man, book: &rules::RuleBook) -> Option<crate::combat::sheet::Weapon> {
    use crate::combat::sheet::Weapon;
    let fists = Weapon {
        dice: 0,
        ..Weapon::UNARMED
    };
    let adds = man.sheet.modifier(Ability::Strength) > 0
        || passive::unarmed_dice_with_rules(&man.sheet.feats, &fists, book) > 0;
    (man.delivery() == Delivery::Unarmed && adds).then_some(fists)
}
