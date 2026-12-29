//! The step's Force (I26), between the minds and the moves: each
//! character in the move order casts what its command asks (`combat::force`
//! has the rules, the state and JA's numbers), then every character's
//! upkeep: regeneration, its speed and gravity under speed and grip, and
//! the hand it holds out.
//!
//! Who is caught is decided on everyone as they stood before the powers,
//! so the order of casting changes only who acts on what was already
//! changed (a stun lands before a later caster's turn). What the powers do
//! to bodies (shoves, the grip's lift and carry, speed) and what they cost
//! the caster run everywhere, prediction included; what they do to hit
//! points, to another's pool, and what needs a roll (saving throws, a
//! creature's confusion) run on the authority and in replays only, as
//! `hurt` does (I22 C20). Damage goes through `hurt` as hits whose source
//! is a power.
//!
//! Not yet: pushing bolts back and pull's disarm (with I24's bolt
//! deflection), rage and sight (KOTOR has no rows for them).

use crate::math::DetFloat as _;
use collision::{Bodies, Extents, UNIT};

use super::scene::HeldExt as _;
use super::{
    Avatar, BODY, Clock, Fighting, Hit, Hits, Id, Inputs, Object, Player, PlayerSheet, SHOT,
    Static, Streams, Targets, command_for, faction_of, sheet_of,
};
use crate::combat::damage::{Relation, Source};
use crate::combat::effects::Modifies;
use crate::combat::force::{self, Channel, Gesture, Power, crowd};
use crate::combat::sheet::{flags, type_rows};
use crate::combat::{Fighter, Sheet, effects, items, mind};
use crate::input::{Seat, buttons};
use crate::math::{self, Vec3, scale};
use crate::motion::{self, Anim, MotionState};
use crate::script::effects::Hold;
use crate::snapshot::SimId;
use crate::world::StepReason;
use bevy_ecs::prelude::*;

/// The buttons the Force reads.
const FORCE_BUTTONS: u16 =
    buttons::FORCE_POWER | buttons::FORCE_GRIP | buttons::FORCE_LIGHTNING | buttons::FORCE_DRAIN;

/// The powers that run while held, each with a button of its own.
const HELD: [Power; 3] = [Power::Grip, Power::Lightning, Power::Drain];

/// A held power's own button (none for the rest).
fn held_button(power: Power) -> u16 {
    match power {
        Power::Grip => buttons::FORCE_GRIP,
        Power::Lightning => buttons::FORCE_LIGHTNING,
        Power::Drain => buttons::FORCE_DRAIN,
        _ => 0,
    }
}

/// Creatures and hostile placeables caught by a beam or cone power.
struct BeamTargets {
    creatures: Vec<(usize, Vec3)>,
    placeables: Vec<(SimId, Vec3)>,
}

/// Creatures and hostile placeables caught by a crowd-control power.
struct CrowdTargets {
    creatures: Vec<usize>,
    aimed_placeable: Option<(SimId, Vec3)>,
    placeables: Vec<(SimId, Vec3)>,
}

/// A character as the powers see it, unchanging through the step.
struct Person {
    id: SimId,
    seat: Option<Seat>,
    /// A player or a companion of one.
    party: bool,
    /// Its commands its player's own (a seat's, not steered by a script),
    /// so the powers it uses are its player's orders.
    ordered: bool,
    /// Its sheet as what runs on it changes it (`effects::sheet_now`).
    sheet: Sheet,
    /// Its bar's size (`Sheet::pool`), as what runs on it changes its
    /// Wisdom, Charisma or Constitution.
    pool: u16,
    /// The hit points and bar points that what runs on it and what it wears
    /// add to its own sheet's most (`effects::follow_maxima`).
    added: (i16, i16),
    faction: u8,
    /// Where it stood before the powers.
    ps: MotionState,
    /// Alive before the powers: an area power takes no corpse.
    alive: bool,
    /// Where its model is drawn, if JA does not pose it (`world::body`).
    bulk: Option<crate::module::Bulk>,
    /// The rules its blades play by (`scene::Held::saber_rules`): the duel
    /// modes hold the Force while block is held.
    rules: crate::combat::saber::SaberRules,
}

impl Person {
    fn eye(&self) -> Vec3 {
        mind::eye(&self.ps)
    }

    /// Its box (units).
    fn bounds(&self) -> (Vec3, Vec3) {
        let [x, y, z] = self.ps.origin;
        let half = motion::HALF_WIDTH;
        (
            [x - half, y - half, z + motion::SOLE_Z],
            [x + half, y + half, z + self.ps.maxs_z],
        )
    }

    fn centre(&self) -> Vec3 {
        let (min, max) = self.bounds();
        std::array::from_fn(|axis| (min[axis] + max[axis]) * 0.5)
    }

    /// The view's full direction.
    fn forward(&self) -> Vec3 {
        math::angle_vectors(self.ps.view).0
    }
}

/// A placeable a party member may target with an offensive power (JA units),
/// kept in id order (`SimId`) for deterministic splash/area lists.
#[derive(Clone, Copy)]
struct HostilePlaceable {
    id: SimId,
    pos: Vec3,
    min: Vec3,
    max: Vec3,
}

/// What the casters look through: the level, the doors, everyone, and any
/// placeables the party currently regards as hostile.
struct Scene<'a> {
    level: &'a crate::Level,
    /// How the factions stand (none without a module).
    standing: Option<crate::module::Standing<'a>>,
    states: Option<&'a [u8]>,
    people: &'a [Person],
    targets: Targets,
    /// The bodies each player saw, when it saw the world behind the
    /// authority (I25, C18): its aimed powers find their target there.
    views: Vec<Option<Targets>>,
    hostile_placeables: Vec<HostilePlaceable>,
}

impl Scene<'_> {
    fn find(&self, id: SimId) -> Option<usize> {
        self.people.iter().position(|person| person.id == id)
    }

    /// How `a` stands to `b` (`module::relation`).
    fn relation(&self, a: usize, b: usize) -> Relation {
        let side = |person: &Person| crate::module::Side {
            id: person.id.0,
            faction: person.faction,
            party: person.party,
        };
        crate::module::relation(self.standing, side(&self.people[a]), side(&self.people[b]))
    }

    /// One side: the same character, the party, or friends by faction.
    fn side(&self, a: usize, b: usize) -> bool {
        matches!(self.relation(a, b), Relation::Itself | Relation::Party)
    }

    /// Whether `a` and `b` are hostile by faction.
    fn hostile(&self, a: usize, b: usize) -> bool {
        self.relation(a, b) == Relation::Hostile
    }

    /// Whether the rules of a duel or a war let `a` heal `b`.
    fn lets_help(&self, a: usize, b: usize) -> bool {
        let (a, b) = (self.people[a].id.0, self.people[b].id.0);
        self.standing
            .is_none_or(|standing| standing.adjusted().lets_help(a, b))
    }

    /// Whether somebody here has more than a faction of the game.
    fn has_allegiances(&self) -> bool {
        let has = |standing: crate::module::Standing<'_>| standing.adjusted().allegiances.is_some();
        self.standing.is_some_and(has)
    }

    /// Whether a power that friendly fire governs may take `b` from `a`.
    fn harms(&self, a: usize, b: usize) -> bool {
        !self.level.friendly_fire().spares(self.relation(a, b))
    }

    /// Nothing of the level between two points (units).
    fn clear(&self, from: Vec3, to: Vec3) -> bool {
        self.level.sees(self.states, from, to)
    }

    /// The first body a line from `from` along `caster`'s view meets
    /// within `range`, with where (units): among the bodies as the caster
    /// saw them, if it is a player behind the authority. A body whose box
    /// the line starts in is met where it starts (`Bodies::shot`).
    ///
    /// For a player-ordered caster, the trace runs first along the
    /// third-person crosshair line (`mind::crosshair`) and falls back to
    /// `from` (`mind::eye`), matching interaction and ranged targeting.
    fn aimed(&self, caster: usize, from: Vec3, range: f32) -> Option<(usize, Vec3)> {
        let me = &self.people[caster];
        if me.ordered
            && let Some(hit) = self.aimed_from(caster, mind::crosshair(&me.ps), range)
        {
            return Some(hit);
        }
        self.aimed_from(caster, from, range)
    }

    fn aimed_from(&self, caster: usize, from: Vec3, range: f32) -> Option<(usize, Vec3)> {
        let me = &self.people[caster];
        let end = math::mad(from, range, me.forward());
        let targets = self.views[caster].as_ref().unwrap_or(&self.targets);
        let trace = self.level.with(self.states, |world| {
            Bodies::new(world, targets.met_by(me.id))
                .skipping(me.id.0 | BODY)
                .shot(scale(from, UNIT), scale(end, UNIT), &Extents::POINT, SHOT)
        });
        let id = trace.entity.filter(|entity| entity & BODY != 0)?;
        let at = self.find(SimId(id & !BODY))?;
        Some((at, scale(trace.end, 1.0 / UNIT)))
    }

    /// Everyone alive around `caster` that an area power reaches: nearer
    /// than `range` (to the nearest point of its box), within `field`
    /// degrees of the view in yaw and pitch from the eye (if given), its
    /// box's centre in front (a dot of at least `front` with the view,
    /// from the origin) and in clear sight from the origin or the eye.
    fn around(&self, caster: usize, range: f32, field: Option<f32>, front: f32) -> Vec<usize> {
        let origin = self.people[caster].ps.origin;
        self.around_from(caster, origin, range, field, front)
    }

    /// `around`, its reach and its front measured from `from`.
    fn around_from(
        &self,
        caster: usize,
        from: Vec3,
        range: f32,
        field: Option<f32>,
        front: f32,
    ) -> Vec<usize> {
        (0..self.people.len())
            .filter(|&at| at != caster && self.people[at].alive)
            .filter(|&at| {
                let them = &self.people[at];
                let (min, max) = them.bounds();
                self.box_in_area(
                    caster,
                    from,
                    range,
                    field,
                    front,
                    them.ps.origin,
                    them.centre(),
                    min,
                    max,
                )
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn box_in_area(
        &self,
        caster: usize,
        from: Vec3,
        range: f32,
        field: Option<f32>,
        front: f32,
        aim_at: Vec3,
        centre: Vec3,
        min: Vec3,
        max: Vec3,
    ) -> bool {
        let me = &self.people[caster];
        if let Some(field) = field {
            let (pitch, yaw) = mind::aim(me.eye(), aim_at);
            if mind::turn(me.ps.view[1], yaw).abs() > field
                || mind::turn(me.ps.view[0], pitch).abs() > field
            {
                return false;
            }
        }
        let mut toward = math::sub(centre, from);
        math::normalize(&mut toward);
        if math::dot(toward, me.forward()) < front {
            return false;
        }
        let nearest: Vec3 = std::array::from_fn(|axis| from[axis].clamp(min[axis], max[axis]));
        math::length(math::sub(nearest, from)) < range
            && (self.clear(me.ps.origin, centre) || self.clear(me.eye(), centre))
    }

    fn ray_aabb(from: Vec3, forward: Vec3, range: f32, min: Vec3, max: Vec3) -> Option<Vec3> {
        let (mut enter, mut leave) = (0.0_f32, range);
        for axis in 0..3 {
            let (origin, dir) = (from[axis], forward[axis]);
            if dir.abs() < f32::EPSILON {
                if origin < min[axis] || origin > max[axis] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((min[axis] - origin) / dir, (max[axis] - origin) / dir);
            enter = enter.fmax(a.fmin(b));
            leave = leave.fmin(a.fmax(b));
        }
        (enter <= leave).then(|| math::mad(from, enter.fmax(0.0), forward))
    }

    /// Nearest hostile placeable aimed at by `caster` from `from` within `range`
    /// (JA units), returning `(id, centre_units, hit_distance_units)`.
    fn aimed_placeable_from(
        &self,
        caster: usize,
        from: Vec3,
        range: f32,
    ) -> Option<(SimId, Vec3, f32)> {
        if !self.people[caster].party {
            return None;
        }
        let forward = self.people[caster].forward();
        self.hostile_placeables
            .iter()
            .filter_map(|hp| {
                let hit = Self::ray_aabb(from, forward, range, hp.min, hp.max)?;
                (self.clear(from, hit) || self.clear(from, hp.pos))
                    .then(|| (hp.id, hp.pos, math::length(math::sub(hit, from))))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
    }

    /// Hostile placeables reached in an area/cone from `from` (JA units).
    fn placeables_around(
        &self,
        caster: usize,
        from: Vec3,
        range: f32,
        field: Option<f32>,
        front: f32,
    ) -> Vec<(SimId, Vec3)> {
        if !self.people[caster].party {
            return Vec::new();
        }
        self.hostile_placeables
            .iter()
            .filter(|hp| {
                self.box_in_area(
                    caster, from, range, field, front, hp.pos, hp.pos, hp.min, hp.max,
                )
            })
            .map(|hp| (hp.id, hp.pos))
            .collect()
    }
}

/// A JA point of `max` (whole points) in hundredths: 1% of it.
fn points(count: i32, max: u16) -> i32 {
    count * i32::from(max)
}

/// How long a toggled power runs at `level`.
fn toggle_length(power: Power, level: u8, book: &rules::RuleBook) -> u64 {
    crate::combat::force::toggle_length(power, level, book)
}

/// The Force system (see the module documentation).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn force(
    clock: Res<Clock>,
    inputs: Res<Inputs>,
    level: Res<Static>,
    mut streams: ResMut<Streams>,
    mut hits: ResMut<Hits>,
    mut spells: ResMut<super::scripts::SpellsAt>,
    (mut casts, mut bolt_casts): (ResMut<super::scripts::Casts>, ResMut<sim_world::Casts>),
    (mut shaped, mut stand_ins): (
        ResMut<super::scripts::ShapedCasts>,
        ResMut<super::scripts::StandIns>,
    ),
    mut ordered: ResMut<super::scripts::Ordered>,
    (mut let_go, mut helped): (ResMut<super::scripts::LetGo>, ResMut<sim_world::Helped>),
    scripts: Res<super::scripts::Scripts>,
    (history, rules, held, talking, in_combat, book, modes): (
        Res<super::history::History>,
        Res<super::Rules>,
        Res<super::scene::Held>,
        Res<super::Talking>,
        Res<super::InCombat>,
        Res<super::RuleBookRes>,
        Res<super::modes::ActiveSimModes>,
    ),
    objects: Query<(&Id, &Object)>,
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &mut Fighting,
    )>,
) {
    spells.0.clear();
    casts.0.clear();
    bolt_casts.0.clear();
    shaped.0.clear();
    stand_ins.0.clear();
    ordered.0.clear();
    let_go.0.clear();
    let mut actors: Vec<_> = actors.iter_mut().collect();
    actors.sort_by_key(|(id, avatar, ..)| (avatar.is_none(), avatar.map(|a| a.0), id.0));
    // The seat whose commands each body casts by, as `move_actors` has it:
    // the companion leading takes the first seat's, and that seat's own
    // character, unmanned meanwhile, none.
    let lent = super::lent(&scripts.state.party);
    let seats: Vec<Option<Avatar>> = actors
        .iter()
        .map(|(id, avatar, ..)| match (avatar, lent) {
            (Some(avatar), Some(_)) if avatar.0 == super::LEADER_SEAT => None,
            (Some(avatar), _) => Some(Avatar(avatar.0)),
            (None, Some(body)) if body == id.0 => Some(Avatar(super::LEADER_SEAT)),
            (None, _) => None,
        })
        .collect();
    let people: Vec<Person> = actors
        .iter()
        .zip(&seats)
        .map(|((id, avatar, object, sheet, player, fighting), seat)| {
            // What runs on it changes its sheet (saves, defence, abilities).
            let base = sheet_of(*sheet, *object);
            let sheet = effects::sheet_now_with_rules(base, &fighting.0, clock.time_ms, &book.0);
            let added = |now: u16, own: u16| (i32::from(now) - i32::from(own)) as i16;
            Person {
                pool: sheet.pool_with_rules(&book.0),
                added: (
                    added(sheet.max_hp, base.max_hp),
                    added(
                        sheet.pool_with_rules(&book.0),
                        base.pool_with_rules(&book.0),
                    ),
                ),
                id: id.0,
                seat: seat.as_ref().map(|a| a.0),
                party: super::in_party(*avatar, &fighting.0),
                ordered: seat.is_some() && !fighting.0.mind.steered,
                faction: faction_of(&fighting.0, &sheet),
                sheet,
                ps: player.0,
                alive: fighting.0.alive(),
                bulk: super::object_bulk(*object).copied(),
                rules: held.saber_rules(&talking.0, id.0, rules.0),
            }
        })
        .collect();
    let mut bodies: Vec<MotionState> = people.iter().map(|person| person.ps).collect();
    // Not copies: a fighter is more than 4 KB.
    let mut fighters: Vec<&mut Fighter> = actors.iter_mut().map(|row| &mut row.5.0).collect();
    let states = level.0.states(
        objects
            .iter()
            .map(|(_, object)| (object.index, &object.state)),
    );
    let regard = super::objects::Regard::of(&level.0, &scripts.state);
    let (half, height) = super::objects::PLACEABLE_BODY;
    let (half, height) = (half / UNIT, height / UNIT);
    let mut hostile_placeables: Vec<HostilePlaceable> = objects
        .iter()
        .filter(|(id, object)| {
            object
                .facts
                .as_deref()
                .is_some_and(|facts| regard.attacks(id.0, facts, &object.state))
        })
        .filter_map(|(id, object)| {
            let [x, y, z] = scale(object.facts.as_deref()?.position, 1.0 / UNIT);
            Some(HostilePlaceable {
                id: id.0,
                pos: [x, y, z + height * 0.5],
                min: [x - half, y - half, z],
                max: [x + half, y + half, z + height],
            })
        })
        .collect();
    hostile_placeables.sort_by_key(|hp| hp.id);
    let scene = Scene {
        level: &level.0,
        standing: (level.0.module.as_ref())
            .map(|module| module.repute.with(&scripts.state.reputation)),
        states: states.as_deref(),
        people: &people,
        targets: Targets::of(
            level.0.friendly_fire(),
            people.iter().zip(&fighters).map(|(person, fighter)| {
                let bulk = person.bulk.as_ref();
                (person.id, &person.ps, bulk, fighter.alive(), person.party)
            }),
        )
        .with_rivals(&scripts.state.reputation),
        views: people
            .iter()
            .map(|person| {
                let seat = person
                    .seat
                    .filter(|_| clock.reason != StepReason::Predict)?;
                let view =
                    history.view_tick(clock.tick, inputs.0.view_lag(seat), clock.msec, &book.0)?;
                let then = history.targets_at(view, level.0.friendly_fire());
                Some(then.with_rivals(&scripts.state.reputation))
            })
            .collect(),
        hostile_placeables,
    };
    let mut cast = Cast {
        scene: &scene,
        bodies: &mut bodies,
        fighters: &mut fighters,
        hits: &mut hits.0,
        spells: &mut spells.0,
        casts: &mut casts.0,
        shaped: &mut shaped.0,
        payments: 0,
        ordered: &mut ordered.0,
        let_go: &mut let_go.0,
        helped: &mut helped.0,
        deferred: &scripts.state.delayed,
        library: level.0.scripts().map(|library| &**library),
        regeneration: level
            .0
            .scripts()
            .and_then(|library| library.regeneration())
            .filter(|_| !scripts.state.party.no_regen),
        fp_regeneration: level
            .0
            .scripts()
            .and_then(|library| library.regeneration())
            .map(|regeneration| regeneration.fp)
            .filter(|fp| fp.time > 0.0),
        health_regeneration: level
            .0
            .scripts()
            .and_then(|library| library.health_regeneration()),
        k1_fp_regeneration: level
            .0
            .scripts()
            .and_then(|library| library.k1_force_regeneration()),
        row: 0,
        rng: &mut streams.authority,
        now: clock.time_ms,
        tick: clock.tick,
        msec: clock.msec,
        authority: clock.reason != StepReason::Predict,
        in_combat: in_combat.0,
        force_cast_replaced: modes.replaced_now(crate::hooks::ModeCaps::FORCE_CAST, held.world),
        rules_kotor: modes.replaced_now(crate::hooks::ModeCaps::RULES_KOTOR, held.world),
        book: &book.0,
    };
    // The dead let go first, so no victim of theirs stays held a step.
    for at in 0..people.len() {
        if !cast.fighters[at].alive()
            && let Some(channel) = cast.fighters[at].force.channel
        {
            cast.end(at, channel);
        }
    }
    if !cast.force_cast_replaced {
        for at in 0..people.len() {
            let command = command_for(
                &inputs.0,
                seats[at].as_ref(),
                &people[at].ps,
                cast.fighters[at],
                clock.time_ms,
            );
            cast.turn(at, command.buttons, command.force);
        }
    }
    for at in 0..people.len() {
        cast.upkeep(at);
    }
    for (row, body) in actors.iter_mut().zip(bodies) {
        row.4.0 = body;
    }
}

/// TSL's feat that adds to its healing (`feat.2da` 196,
/// `REGENERATE_VITALITY_POINTS`).
const REGENERATE_FEAT: u16 = crate::combat::sheet::feats::REGENERATE_VITALITY_POINTS;

/// TSL's natural healing of a living party member short of its maximum
/// (`CSWSCreature`'s regeneration in its executable): a rate of the
/// table's base out of combat or in it, plus its Constitution modifier and
/// its rank in Treat Injury (Repair for a droid) times their bonuses, plus
/// `healing_feat_rate` with `REGENERATE_FEAT`, doubled for each
/// vitality regeneration modifier running on it whatever its percentage
/// (QUIRKS.md Q-0242: Battle Meditation's 50 % doubles); that many hit
/// points every `time_per_hp` seconds. The original
/// adds `rate / time_per_hp` a second through an accumulator every frame;
/// given at each `time_per_hp` here, so no fraction needs keeping. [verify] that a stealthed body counts as out of
/// combat as the executable's second test suggests.
fn regenerate(
    fighter: &mut Fighter,
    sheet: &Sheet,
    table: crate::script::Regeneration,
    (now, msec): (u64, u32),
    book: &rules::RuleBook,
) {
    use crate::combat::sheet::{Ability, races, skills};
    let max = i32::from(sheet.max_hp) * 100;
    if !fighter.alive() || fighter.hp <= 0 || fighter.hp >= max {
        return;
    }
    let every = (table.time_per_hp.fmax(0.0001) * 1000.0) as u64;
    if every == 0 || now / every == now.saturating_sub(u64::from(msec)) / every {
        return;
    }
    let base = if fighter.combat_until > now {
        table.in_combat
    } else {
        table.out_of_combat
    };
    let skill = if sheet.race == races::DROID {
        skills::REPAIR
    } else {
        skills::TREAT_INJURY
    };
    let mut rate = base
        + sheet.modifier(Ability::Constitution) as f32 * table.con_bonus
        + f32::from(sheet.skills[skill]) * table.skill_bonus;
    if sheet.feats.has(REGENERATE_FEAT) {
        rate += book.force.tsl_regeneration.healing_feat_rate;
    }
    for _ in 0..fighter.effects.healing_doubled(now) {
        rate += rate;
    }
    if rate <= 0.0 {
        return;
    }
    fighter.hp = (fighter.hp + (rate * 100.0).round() as i32).min(max);
}

/// K1's natural healing of a living party member short of its maximum
/// (`HealthRegeneration`: the creature's update in its executable, which
/// adds the rate a frame into a carry and gives its whole points): a whole
/// hit point each `every_ms`, fighting or not as `regenerate` tells them
/// apart, sooner with `REGENERATE_FEAT`, so no fraction needs keeping.
fn regenerate_k1(
    fighter: &mut Fighter,
    sheet: &Sheet,
    rates: crate::script::HealthRegeneration,
    (now, msec): (u64, u32),
    book: &rules::RuleBook,
) {
    let max = i32::from(sheet.max_hp) * 100;
    if !fighter.alive() || fighter.hp <= 0 || fighter.hp >= max {
        return;
    }
    let feat = sheet.feats.has(REGENERATE_FEAT);
    let every = rates.every_ms_with_rules(sheet.max_hp, fighter.combat_until > now, feat, book);
    let points = now / every - now.saturating_sub(u64::from(msec)) / every;
    let gained = i32::try_from(points)
        .unwrap_or(i32::MAX)
        .saturating_mul(100);
    fighter.hp = fighter.hp.saturating_add(gained).min(max);
}

/// One step's casting over a copy of everyone's movement and over their fights.
struct Cast<'a, 'b> {
    scene: &'a Scene<'b>,
    bodies: &'a mut [MotionState],
    fighters: &'a mut [&'b mut Fighter],
    hits: &'a mut Vec<Hit>,
    /// Whom powers reached (`scripts::SpellsAt`), and the `spells.2da` row
    /// the one acting now uses.
    spells: &'a mut Vec<super::scripts::SpellAt>,
    /// The casts whose impact scripts decide them (C10), and the library
    /// that has those scripts.
    casts: &'a mut Vec<crate::script::Cast>,
    /// The casts of mod rows with a shape and no impact script
    /// (`scripts::ShapedCasts`), for the power hooks.
    shaped: &'a mut Vec<crate::script::Cast>,
    /// How many times a caster paid for a power this step (`pay`). A press
    /// that changes it cast its power.
    payments: u32,
    /// The party members whose players ordered a power
    /// (`scripts::Ordered`).
    ordered: &'a mut Vec<SimId>,
    /// The scripted grips let go (`scripts::LetGo`), and the scripts'
    /// deferred code, whose ticks a scripted grip holds for.
    let_go: &'a mut Vec<(script_ncs::vm::ObjectId, u16, script_ncs::vm::ObjectId)>,
    /// Who healed whom, for the rules of duels and wars (`sim_world::Helped`).
    helped: &'a mut Vec<(SimId, SimId)>,
    deferred: &'a [crate::script::Delayed],
    library: Option<&'a crate::script::Library>,
    /// TSL's natural healing, unless a script turned it off
    /// (`DisableHealthRegen`), and its Force point regeneration
    /// (`force::regenerate_tsl`; none in K1, which keeps C13).
    regeneration: Option<crate::script::Regeneration>,
    fp_regeneration: Option<crate::script::FpRegeneration>,
    /// K1's natural healing (`regenerate_k1`; no script turns it off).
    health_regeneration: Option<crate::script::HealthRegeneration>,
    /// K1's `regeneration.2da` `forceregen` rates for Classic mode (`rules.kotor`).
    k1_fp_regeneration: Option<crate::script::K1ForceRegeneration>,
    row: u16,
    rng: &'a mut crate::rng::SimRng,
    now: u64,
    tick: u64,
    msec: u32,
    authority: bool,
    in_combat: bool,
    force_cast_replaced: bool,
    rules_kotor: bool,
    book: &'a rules::RuleBook,
}

/// What an aimed power strikes first: a creature by index or a hostile
/// placeable by id and centre (JA units).
enum AimTarget {
    Creature(usize),
    Placeable(SimId, Vec3),
}

impl Cast<'_, '_> {
    fn person(&self, at: usize) -> &Person {
        &self.scene.people[at]
    }

    /// Which power each row casts as: the level's script library's table
    /// (`force::Shapes`).
    fn shapes(&self) -> &force::Shapes {
        force::Shapes::of(self.library)
    }

    /// What `row` costs `at` (hundredths; `ModuleData::power_cost`, TSL's
    /// adjustments); `None` where the module lists none.
    fn cost(&self, at: usize, row: u16) -> Option<i32> {
        let module = self.scene.level.module.as_ref()?;
        let person = self.person(at);
        let place = scale(person.ps.origin, collision::UNIT);
        module
            .power_cost_with_rules(
                row,
                &person.sheet,
                person.party,
                place,
                self.shapes(),
                self.book,
            )
            .map(|cost| cost * 100)
    }

    /// Whether the items `at` wears bar `row` (`ModuleData::power_barred`):
    /// both executables' cast action then does nothing.
    fn barred(&self, at: usize, row: u16) -> bool {
        self.scene
            .level
            .module
            .as_ref()
            .is_some_and(|module| module.power_barred(row, self.person(at).sheet.gear.force_items))
    }

    /// Pays `cost` from `at`'s pool if it holds what it takes from it (TSL's
    /// Force Body: a share, and as much from its health; `effects::pay`).
    /// A power that cost something stops `at`'s regeneration for
    /// `force::CAST_PAUSE_MS`.
    fn pay(&mut self, at: usize, cost: i32) -> bool {
        let fighter = &mut self.fighters[at];
        let paid = effects::pay_with_rules(fighter, cost, self.now, self.book);
        if paid && cost > 0 {
            fighter.force.cast_pause_until = self.now + self.book.force.pool.cast_pause_ms;
        }
        self.payments += u32::from(paid);
        paid
    }

    /// Whether the power `at` uses now (`row`) has an impact script that
    /// decides what it does (C10: "JA delivers, KOTOR decides"): its
    /// delivery here only finds whom it catches (and shoves, lifts or
    /// carries them); the script, run in the scripts' step, does the rest.
    fn scripted(&self) -> bool {
        self.library
            .is_some_and(|library| library.impact(self.row).is_some())
    }

    /// Whether KOTOR keeps the power `at` uses now (`row`) off `them`. One
    /// `spells.2da` marks hostile (`hostilesetting`) is offered on enemies
    /// alone, and its impact script trusts that: Shock, Drain Life, Choke,
    /// Whirlwind and Stasis never ask `GetIsEnemy`. So it takes a hostile,
    /// one of its own side only where friendly fire lets it (a duel), and
    /// never a neutral outsider. JA's powers (no `spells.2da`) answer to
    /// friendly fire alone.
    fn spared(&self, at: usize, them: usize) -> bool {
        let hostile = self
            .library
            .is_some_and(|library| library.spell(self.row).hostile);
        hostile
            && match self.scene.relation(at, them) {
                Relation::Hostile => false,
                Relation::Outsider { .. } => true,
                side => self.scene.level.friendly_fire().spares(side),
            }
    }

    /// `at`'s cast of the power it uses now, at `target` (id and position in
    /// JA units) catching `caught` (ids), for its impact script (authority
    /// only).
    fn cast_at_ids(&mut self, at: usize, target: Option<(SimId, Vec3)>, caught: &[SimId]) {
        if !self.authority {
            return;
        }
        let cast = self.cast_of(at, target, caught);
        self.casts.push(cast);
    }

    /// `at`'s cast of the power it uses now, at `target` (id and position in
    /// JA units) catching `caught` (ids).
    fn cast_of(
        &self,
        at: usize,
        target: Option<(SimId, Vec3)>,
        caught: &[SimId],
    ) -> crate::script::Cast {
        let where_at = target.map_or(self.person(at).ps.origin, |(_, pos)| pos);
        crate::script::Cast {
            caster: script_ncs::vm::ObjectId(self.person(at).id.0),
            row: self.row,
            target: target.map_or(script_ncs::vm::ObjectId::INVALID, |(id, _)| {
                script_ncs::vm::ObjectId(id.0)
            }),
            at: scale(where_at, collision::UNIT),
            caught: caught
                .iter()
                .map(|id| script_ncs::vm::ObjectId(id.0))
                .collect(),
            rolled: Vec::new(),
            from_item: false,
            area_effect: None,
            delivery: crate::script::CastDelivery::RealTime,
        }
    }

    /// Records `at`'s cast of the power it uses now (`row`) for the power
    /// hooks (`scripts::ShapedCasts`), when a mod gave the row a shape and
    /// the row has no impact script (authority only). A first-party row and
    /// a scripted row are never recorded here. The cast catches the
    /// characters and placeables the power reached since `reached_from` (an
    /// index into `spells`). Its target is `aimed`, else the first of them,
    /// else none.
    fn shaped_cast(&mut self, at: usize, reached_from: usize, aimed: Option<SimId>) {
        if !self.authority || self.shapes().of_mod_row(self.row).is_none() || self.scripted() {
            return;
        }
        let me = self.person(at).id;
        let mut caught: Vec<SimId> = Vec::new();
        for spell in &self.spells[reached_from..] {
            if spell.caster == me && spell.row == self.row && !caught.contains(&spell.target) {
                caught.push(spell.target);
            }
        }
        let target = aimed.or(caught.first().copied()).map(|id| {
            let person = self.scene.find(id).map(|them| self.person(them).ps.origin);
            let placeable = || {
                (self.scene.hostile_placeables.iter())
                    .find(|placeable| placeable.id == id)
                    .map(|placeable| placeable.pos)
            };
            (
                id,
                person
                    .or_else(placeable)
                    .unwrap_or(self.person(at).ps.origin),
            )
        });
        let cast = self.cast_of(at, target, &caught);
        self.shaped.push(cast);
    }

    /// `at`'s cast of the power it uses now, at `target` (the one aimed
    /// at, if any) catching `caught`, for its impact script (authority
    /// only).
    fn cast_at(&mut self, at: usize, target: Option<usize>, caught: &[usize]) {
        let target = target.map(|them| (self.person(them).id, self.person(them).ps.origin));
        let caught: Vec<SimId> = caught.iter().map(|&them| self.person(them).id).collect();
        self.cast_at_ids(at, target, &caught);
    }

    /// That `at`'s power (`row`) reached `target` (authority only); a scripted
    /// power's impact script signals this itself.
    fn reached_id(&mut self, at: usize, target: SimId, harmful: bool) {
        if self.authority && self.person(at).id != target && !self.scripted() {
            self.spells.push(super::scripts::SpellAt {
                caster: self.person(at).id,
                target,
                row: self.row,
                harmful,
            });
        }
    }

    /// That `at`'s power (`row`) reached `them` (authority only); a
    /// scripted power's impact script signals this itself.
    fn reached(&mut self, at: usize, them: usize, harmful: bool) {
        self.reached_id(at, self.person(them).id, harmful);
    }

    /// Nearest creature or hostile placeable along `at`'s aim within `reach`
    /// (JA units), checking the crosshair line first for player-ordered
    /// casters before falling back to `eye`.
    fn aimed_creature_or_placeable(&self, at: usize, eye: Vec3, reach: f32) -> Option<AimTarget> {
        let from_origin = |origin: Vec3| -> Option<AimTarget> {
            let creature = self
                .scene
                .aimed_from(at, origin, reach)
                .map(|(them, hit)| (them, math::length(math::sub(hit, origin))));
            let placeable = self.scene.aimed_placeable_from(at, origin, reach);
            match (creature, placeable) {
                (Some((_, cd)), Some((oid, pos, pd))) if pd < cd => {
                    Some(AimTarget::Placeable(oid, pos))
                }
                (Some((them, _)), _) => Some(AimTarget::Creature(them)),
                (None, Some((oid, pos, _))) => Some(AimTarget::Placeable(oid, pos)),
                (None, None) => None,
            }
        };
        let me = self.person(at);
        if me.ordered
            && let Some(hit) = from_origin(mind::crosshair(&me.ps))
        {
            return Some(hit);
        }
        from_origin(eye)
    }

    /// A power's hit from `from` on `to` of `points` JA points (and up to
    /// `extra` more by the roll); `aimed` is where it struck and the way it
    /// pushes (a grip's squeeze has neither).
    fn hit(
        &mut self,
        from: usize,
        to: usize,
        (points, extra, damage_type): (i32, u8, Option<u8>),
        aimed: Option<(Vec3, Vec3, bool)>,
    ) {
        self.reached(from, to, true);
        self.hits.push(Hit {
            attacker: self.person(from).id,
            target: self.person(to).id,
            source: Source::Power {
                points,
                extra,
                area: aimed.is_some_and(|(_, _, area)| area),
                pushes: aimed.is_some(),
                damage_type,
            },
            point: aimed.map(|(point, ..)| point),
            direction: aimed.map(|(_, push, _)| push),
        });
    }

    /// `at`'s turn: its channel runs or ends, a held channel power starts,
    /// the power button's press casts.
    fn turn(&mut self, at: usize, held: u16, selected: u16) {
        if !self.fighters[at].alive() {
            return;
        }
        let force = self.fighters[at].force;
        let pressed = held & !force.held;
        self.fighters[at].force.held = held & FORCE_BUTTONS;
        let powers = force::known_powers(&self.person(at).sheet);
        let chosen = force::selected(&powers, selected, self.person(at).ordered, self.library);
        let shapes = force::Shapes::of(self.library);
        let holding = |power: Power| {
            held & held_button(power) != 0
                || (held & buttons::FORCE_POWER != 0 && chosen.is_some_and(|(p, ..)| p == power))
        };
        // The powers pressed now: the chosen one, and each held power whose
        // own button went down.
        let orders = chosen
            .filter(|_| pressed & buttons::FORCE_POWER != 0)
            .map(|(.., row)| row)
            .into_iter()
            .chain(
                HELD.into_iter()
                    .filter(|power| pressed & held_button(*power) != 0)
                    .filter_map(|power| force::best(&powers, power, shapes).map(|(row, _)| row)),
            );
        self.order(at, orders);
        if let Some(channel) = force.channel {
            self.row = channel.row;
            self.run(at, channel, holding(channel.power));
        } else {
            for power in HELD {
                // The power button holds the row chosen; the power's own
                // button its best.
                let (row, level) = match chosen {
                    Some((p, level, row)) if p == power && held & held_button(power) == 0 => {
                        (row, level)
                    }
                    _ => force::best(&powers, power, shapes).unwrap_or((0, 1)),
                };
                self.row = row;
                let reached_from = self.spells.len();
                if holding(power) && self.start(at, power, row, level) {
                    if let Some(channel) = self.fighters[at]
                        .force
                        .channel
                        .filter(|channel| channel.power != Power::Grip)
                    {
                        self.run(at, channel, true);
                    }
                    let aimed = self.fighters[at].force.channel.and_then(|c| c.target);
                    self.shaped_cast(at, reached_from, aimed);
                    break;
                }
            }
        }
        if pressed & buttons::FORCE_POWER != 0
            && let Some((power, level, row)) = chosen
        {
            self.row = row;
            let (reached_from, payments) = (self.spells.len(), self.payments);
            self.press(at, power, level, row);
            if self.payments != payments {
                self.shaped_cast(at, reached_from, None);
            }
        }
    }

    /// TSL's forfeit rule on `at`'s player's order of a power, of `rows`
    /// pressed now (authority only): a party member whose player orders one
    /// it knows and can pay for now (the executable's `GetSpellUsesLeft`,
    /// its order's test), once a step, whether or not the power then goes
    /// out (`scripts::Ordered`).
    fn order(&mut self, at: usize, mut rows: impl Iterator<Item = u16>) {
        let &Person {
            id, ordered, party, ..
        } = self.person(at);
        if !self.authority || !ordered || !party {
            return;
        }
        let fighter = &self.fighters[at];
        let payable = |cost: i32| {
            effects::can_pay_with_rules(
                &fighter.effects.lasting,
                (fighter.fp, fighter.hp),
                cost,
                self.now,
                self.book,
            )
        };
        if rows.any(|row| self.cost(at, row).is_some_and(payable)) {
            self.ordered.push(id);
        }
    }

    /// Whether `at` may put a hand out now (`Fighter::hand_free`).
    fn free_hand(&self, at: usize, throwing: bool) -> bool {
        self.fighters[at].hand_free(self.now, throwing)
    }

    /// Starts a held power if it can: known, its wait over, a free hand,
    /// the cost in the pool (C12: paid now for its first `ja::CHANNEL_MS`); a
    /// grip also needs someone to latch onto. A scripted grip is paid only
    /// here, when it takes hold (QUIRKS.md Q-0751).
    fn start(&mut self, at: usize, power: Power, row: u16, level: u8) -> bool {
        if !force::known_powers(&self.person(at).sheet).has(row) || self.barred(at, row) {
            return false;
        }
        let ready = match power {
            Power::Grip => self.fighters[at].force.grip_ready,
            Power::Lightning => self.fighters[at].force.lightning_ready,
            _ => self.fighters[at].force.drain_ready,
        };
        let Some(cost) = self.cost(at, row) else {
            return false;
        };
        let fighter = &self.fighters[at];
        let payable = effects::can_pay_with_rules(
            &fighter.effects.lasting,
            (fighter.fp, fighter.hp),
            cost,
            self.now,
            self.book,
        );
        if ready > self.now || !self.free_hand(at, false) || !payable {
            return false;
        }
        let mut target = None;
        let mut until = self.now + self.book.force.channel.run_ms;
        if power == Power::Grip {
            let grip = &self.book.force.grip;
            let eye = self.person(at).eye();
            let victim = match self.aimed_creature_or_placeable(at, eye, grip.range) {
                Some(AimTarget::Placeable(oid, pos)) => {
                    if !self.pay(at, cost) {
                        return false;
                    }
                    let hand_ms = self.book.force.casting.hand_ms;
                    let force = &mut self.fighters[at].force;
                    force.hand = Some((Gesture::Push, self.now + hand_ms));
                    force.grip_ready = self.now + grip.cooldown_ms;
                    force.tricked = 0;
                    if self.scripted() {
                        self.cast_at_ids(at, Some((oid, pos)), &[oid]);
                    } else {
                        self.reached_id(at, oid, true);
                    }
                    return true;
                }
                Some(AimTarget::Creature(victim)) => victim,
                None => return false,
            };
            let them = &self.fighters[victim];
            // Wound, Choke, Kill and Crush take only the living: a droid has
            // no throat to close.
            if !them.alive()
                || self.person(victim).sheet.flags & flags::DROID != 0
                || them.force.gripped_by.is_some()
                || them.force.absorbing(self.now) > 0
                || !self.scene.harms(at, victim)
                || self.spared(at, victim)
            {
                return false;
            }
            self.fighters[victim].force.gripped_by = Some(self.person(at).id);
            target = Some(self.person(victim).id);
            // JA's grip lasts its level's time; a scripted one while its
            // impact's ticks still wait (`squeeze`).
            until = if self.scripted() {
                self.cast_at(at, Some(victim), &[victim]);
                u64::MAX
            } else {
                self.now + grip.hold_ms[usize::from(level - 1)]
            };
        }
        self.pay(at, cost);
        let force = &mut self.fighters[at].force;
        force.tricked = 0;
        force.channel = Some(Channel {
            power,
            level,
            row,
            until,
            next_tick: self.now,
            from: self.now,
            target,
        });
        true
    }

    /// A channel's step: held on (every channel ends on release, JA's; a
    /// level-1 lightning or drain runs at most `ja::CHANNEL_MS`, above that
    /// on while held), paid for (C12), its ticks, or its end. A caster
    /// knocked down lets go. When a lightning or drain power's script runs,
    /// it strikes at once and then every `force.channel.impact_every_ms`
    /// while kept going, paying its cost over each `impact_every_ms` past
    /// its first `ja::CHANNEL_MS` (QUIRKS.md Q-0750).
    fn run(&mut self, at: usize, mut channel: Channel, held: bool) {
        let channel_rule = &self.book.force.channel;
        let cost = self.cost(at, channel.row).unwrap_or(0);
        let scripted = self.scripted();
        if channel.power != Power::Grip && channel.level > 1 && held {
            channel.until = self.now + channel_rule.run_ms;
        }
        let owed = force::channel_cost_with_rules(
            channel.power,
            cost,
            channel.from,
            self.now,
            self.msec,
            scripted,
            self.book,
        );
        let mut going = self.now < channel.until
            && held
            && !self.fighters[at].saber.floored()
            && self.pay(at, owed);
        if going && channel.power == Power::Grip {
            going = self.squeeze(at, &mut channel);
        } else if going && scripted {
            if channel.power == Power::Drain {
                let rested = self.now + self.book.force.drain.caster_wait_ms;
                let own = &mut self.fighters[at].force;
                own.regen_at = own.regen_at.max(rested);
            }
            if channel.next_tick <= self.now {
                let struck = match channel.power {
                    Power::Lightning => self.lightning(at, channel.level, true),
                    _ => self.drain(at, channel.level, true),
                };
                let step_ms = if struck {
                    channel_rule.impact_every_ms
                } else {
                    channel_rule.tick_ms
                };
                channel.next_tick = self.now + step_ms;
            }
        } else if going {
            while going && channel.next_tick <= self.now {
                match channel.power {
                    Power::Lightning => {
                        self.lightning(at, channel.level, false);
                    }
                    _ => {
                        self.drain(at, channel.level, false);
                    }
                }
                channel.next_tick += channel_rule.tick_ms;
            }
        }
        if going {
            self.fighters[at].force.channel = Some(channel);
        } else {
            self.end(at, channel);
        }
    }

    /// Whether code the impact of `at`'s power now (`row`) on `victim`
    /// deferred still waits to run.
    fn ticking(&self, at: usize, victim: usize) -> bool {
        let id = |them: usize| script_ncs::vm::ObjectId(self.person(them).id.0);
        let cast = (id(at), self.row, id(victim));
        self.deferred.iter().any(|delayed| {
            delayed
                .spell
                .as_ref()
                .is_some_and(|by| (by.caster, by.row, by.target) == cast)
        })
    }

    /// Ends `at`'s channel: its wait starts, a grip's victim goes free (a
    /// scripted grip's, of its impact's ticks still to come and its hold).
    fn end(&mut self, at: usize, channel: Channel) {
        if channel.power == Power::Grip
            && let Some(victim) = channel.target.and_then(|id| self.scene.find(id))
            && self
                .library
                .is_some_and(|library| library.impact(channel.row).is_some())
            && self.fighters[victim].force.gripped_by == Some(self.person(at).id)
        {
            if self.authority {
                let id = |them: usize| script_ncs::vm::ObjectId(self.person(them).id.0);
                self.let_go.push((id(at), channel.row, id(victim)));
            }
            let theirs = &mut self.fighters[victim].force;
            theirs.stunned_until = theirs.stunned_until.min(self.now);
        }
        let delay = self.book.force.channel.delay_ms[usize::from(channel.level > 1)];
        let grip_cooldown = self.book.force.grip.cooldown_ms;
        let force = &mut self.fighters[at].force;
        force.channel = None;
        match channel.power {
            Power::Grip => force.grip_ready = self.now + grip_cooldown,
            Power::Lightning => force.lightning_ready = self.now + delay,
            _ => force.drain_ready = self.now + delay,
        }
        if let Some(victim) = channel.target.and_then(|id| self.scene.find(id))
            && self.fighters[victim].force.gripped_by == Some(self.person(at).id)
        {
            self.fighters[victim].force.gripped_by = None;
        }
    }

    /// A running grip's tick (I23 4.6.4): whether it holds on, and if so
    /// its squeezes, at levels 2 and 3 its one crush, and its lift (level 2)
    /// or carry (level 3). False lets go (the caller ends the channel).
    fn squeeze(&mut self, at: usize, channel: &mut Channel) -> bool {
        let Some(victim) = channel.target.and_then(|id| self.scene.find(id)) else {
            return false;
        };
        if self.lets_go(at, victim, channel.level) {
            return false;
        }
        let grip = &self.book.force.grip;
        let scripted = self.scripted();
        // A scripted grip holds through its first run, then for as long as
        // its impact's deferred code still waits.
        if scripted
            && self.now >= channel.from + self.book.force.channel.run_ms
            && !self.ticking(at, victim)
        {
            return false;
        }
        let squeeze_ms = grip.squeeze_every_ms;
        let crush_at = channel.from + grip.crush_ms;
        let lift_every_ms = grip.lift_every_ms;
        let lift = grip.lift;
        let grip_points = grip.points;
        // Every squeeze due by now; a scripted grip's script deals its own.
        while channel.next_tick <= self.now {
            if !scripted {
                self.hit(at, victim, (grip_points, 0, None), None);
            }
            channel.next_tick += squeeze_ms;
        }
        if !scripted
            && channel.level > 1
            && crush_at <= self.now
            && self.now < crush_at + u64::from(self.msec)
        {
            self.crush(at, victim, channel.level);
        }
        let held_for = self.now.saturating_sub(channel.from);
        if held_for % lift_every_ms < u64::from(self.msec) {
            match channel.level {
                2 => self.bodies[victim].velocity[2] = lift,
                3 => self.carry(at, victim),
                _ => {}
            }
        }
        true
    }

    /// Whether `at`'s grip of `level` on `victim` slips, judged where both
    /// stood before the powers: the victim dead, its absorb taking all the
    /// level, out of reach, out of the front (below level 3), or out of
    /// sight.
    fn lets_go(&self, at: usize, victim: usize, level: u8) -> bool {
        let grip = &self.book.force.grip;
        let me = self.person(at);
        let them = self.person(victim);
        let fighter = &self.fighters[victim];
        let effective = level.saturating_sub(fighter.force.absorbing(self.now));
        let mut toward = math::sub(them.ps.origin, me.ps.origin);
        let distance = math::length(toward);
        let forward = me.forward();
        let mut facing = [forward[0], forward[1], 0.0];
        math::normalize(&mut facing);
        toward[2] = 0.0;
        math::normalize(&mut toward);
        !fighter.alive()
            || effective == 0
            || distance > grip.range
            || (effective < 3 && math::dot(facing, toward) <= grip.front_dot)
            || !self.scene.clear(me.ps.origin, them.ps.origin)
    }

    /// The crush of a grip of `level` (2 or 3): its points, the victim's
    /// hand to its throat, and any grip of the victim's own let go.
    fn crush(&mut self, at: usize, victim: usize, level: u8) {
        let points = self.book.force.grip.crush[usize::from(level - 1)];
        let crush_hand_ms = self.book.force.grip.crush_hand_ms;
        self.hit(at, victim, (points, 0, None), None);
        let theirs = &mut self.fighters[victim].force;
        theirs.hand = Some((Gesture::Choke, self.now + crush_hand_ms));
        if let Some(own) = theirs.channel.filter(|own| own.power == Power::Grip) {
            self.end(victim, own);
        }
    }

    /// A level-3 grip carries its victim's body toward a point ahead of
    /// and above the caster, faster the further it has to go.
    fn carry(&mut self, at: usize, victim: usize) {
        let grip = &self.book.force.grip;
        let me = self.person(at);
        let ahead = math::mad(me.ps.origin, grip.carry_ahead, me.forward());
        let point = math::add(ahead, [0.0, 0.0, grip.carry_up]);
        let body = &mut self.bodies[victim];
        let mut way = math::sub(point, body.origin);
        let away = math::normalize(&mut way);
        let speed = grip
            .carry_within
            .iter()
            .position(|&band| away < band)
            .map_or(grip.carry_beyond, |band| grip.carry_speeds[band]);
        body.velocity = scale(way, speed);
    }

    /// Who a line or level-3 cone power reaches this tick, with where: both
    /// from the eye, where the caster aims (JA's from the origin, QUIRKS.md
    /// Q-0032, fixed); none KOTOR spares (`spared`).
    fn caught(&self, at: usize, level: u8, radius: f32) -> Vec<(usize, Vec3)> {
        let ch = &self.book.force.channel;
        let eye = self.person(at).eye();
        let caught: Vec<(usize, Vec3)> = if level < 3 {
            self.scene
                .aimed(at, eye, ch.line_range)
                .into_iter()
                .collect()
        } else {
            self.scene
                .around_from(at, eye, radius, None, ch.cone_dot)
                .into_iter()
                .filter(|&them| self.scene.harms(at, them))
                .map(|them| (them, self.person(them).centre()))
                .collect()
        };
        caught
            .into_iter()
            .filter(|&(them, _)| !self.spared(at, them))
            .collect()
    }

    /// A lightning tick (I23 4.6.5): `ja::LIGHTNING_POINTS` and up to
    /// `ja::LIGHTNING_EXTRA` more JA points to each caught, pushing along
    /// the view; absorb takes off the roll or all of it and feeds the
    /// absorber's pool. Returns whether a scripted impact cast ran.
    fn lightning(&mut self, at: usize, level: u8, impact: bool) -> bool {
        let forward = self.person(at).forward();
        let l = &self.book.force.lightning;
        let l_points = l.points;
        let l_extra = l.extra;
        let tick_gain = self.book.force.absorb.tick_gain;
        let targets = self.beam_targets(at, level, l.radius);
        if self.scripted() {
            // Its impact script's damage, once per `impact_every_ms` (`impact`).
            let (target, all) =
                self.combine_beam_targets(at, &targets.creatures, &targets.placeables);
            if impact && !all.is_empty() {
                self.cast_at_ids(at, target, &all);
                return true;
            }
            return false;
        }
        for (them, point) in targets.creatures {
            let absorb = self.fighters[them].force.absorbing(self.now);
            let (points, extra) = match (absorb, level.saturating_sub(absorb)) {
                (0, _) => (l_points, l_extra),
                (_, 0) => (0, 0),
                _ => (l_points, 0),
            };
            if absorb > 0 {
                self.feed(them, self.tick_cost(at), tick_gain);
            }
            if points > 0 {
                // KOTOR's lightning is electrical: energy shields take it.
                self.hit(
                    at,
                    them,
                    (points, extra, Some(type_rows::ELECTRICAL)),
                    Some((point, forward, level == 3)),
                );
            }
        }
        for (oid, _) in targets.placeables {
            self.reached_id(at, oid, true);
        }
        false
    }

    /// Creatures and hostile placeables caught by a line (`level < 3`, preferring
    /// whichever is closer along aim) or level-3 cone power.
    fn beam_targets(&self, at: usize, level: u8, radius: f32) -> BeamTargets {
        let ch = &self.book.force.channel;
        let eye = self.person(at).eye();
        if level < 3 {
            if let Some(AimTarget::Placeable(oid, pos)) =
                self.aimed_creature_or_placeable(at, eye, ch.line_range)
            {
                return BeamTargets {
                    creatures: Vec::new(),
                    placeables: vec![(oid, pos)],
                };
            }
            return BeamTargets {
                creatures: self.caught(at, level, radius),
                placeables: Vec::new(),
            };
        }
        BeamTargets {
            creatures: self.caught(at, level, radius),
            placeables: self
                .scene
                .placeables_around(at, eye, radius, None, ch.cone_dot),
        }
    }

    /// Combines caught creature indices and hostile placeables into `(primary, all_ids)`
    /// for scripted beam/cone powers (`lightning`, `drain`).
    fn combine_beam_targets(
        &self,
        at: usize,
        creatures: &[(usize, Vec3)],
        placeables: &[(SimId, Vec3)],
    ) -> (Option<(SimId, Vec3)>, Vec<SimId>) {
        let primary = placeables
            .first()
            .copied()
            .filter(|_| creatures.is_empty())
            .or_else(|| {
                creatures
                    .first()
                    .map(|&(them, _)| (self.person(them).id, self.person(them).ps.origin))
            });
        let all: Vec<SimId> = creatures
            .iter()
            .map(|&(them, _)| self.person(them).id)
            .chain(placeables.iter().map(|&(oid, _)| oid))
            .collect();
        let _ = at;
        (primary, all)
    }

    /// A drain tick (I23 4.6.6): the caster's own regeneration waits; each
    /// caught one with a pool it may harm loses `ja::DRAIN` JA points of it
    /// by level and the caster heals as many of its health, both on the
    /// authority. Absorb feeds the drained, and what gets through is the
    /// levels it does not cover, taken as the points themselves (as the
    /// game plays it). Returns whether a scripted impact cast ran.
    fn drain(&mut self, at: usize, level: u8, impact: bool) -> bool {
        let d = &self.book.force.drain;
        let drain_radius = d.radius;
        let drain_points = d.points;
        let victim_wait_ms = d.victim_wait_ms;
        let tick_gain = self.book.force.absorb.tick_gain;
        let rested = self.now + d.caster_wait_ms;
        let own = &mut self.fighters[at].force;
        own.regen_at = own.regen_at.max(rested);
        let targets = self.beam_targets(at, level, drain_radius);
        if self.scripted() {
            // Its impact script's work, once per `impact_every_ms` (`impact`).
            let harmed: Vec<(usize, Vec3)> = targets
                .creatures
                .iter()
                .copied()
                .filter(|&(them, _)| self.scene.harms(at, them))
                .collect();
            let (target, all) = self.combine_beam_targets(at, &harmed, &targets.placeables);
            if impact && !all.is_empty() {
                self.cast_at_ids(at, target, &all);
                return true;
            }
            return false;
        }
        for (them, _) in targets.creatures {
            let pool = self.person(them).sheet.max_fp;
            if pool == 0 || self.fighters[them].fp <= 0 || !self.scene.harms(at, them) {
                continue;
            }
            self.reached(at, them, true);
            let absorb = self.fighters[them].force.absorbing(self.now);
            let amount = if absorb > 0 {
                self.feed(them, self.tick_cost(at), tick_gain);
                i32::from(level.saturating_sub(absorb))
            } else {
                drain_points[usize::from(level.clamp(1, 3) - 1)]
            };
            if amount == 0 || !self.authority {
                continue;
            }
            let victim = &mut self.fighters[them];
            victim.fp -= points(amount, pool).min(victim.fp);
            victim.force.regen_at = victim.force.regen_at.max(self.now + victim_wait_ms);
            let max_hp = self.person(at).sheet.max_hp;
            let caster = &mut self.fighters[at];
            caster.hp = (caster.hp + points(amount, max_hp)).min(i32::from(max_hp) * 100);
        }
        for (oid, _) in targets.placeables {
            self.reached_id(at, oid, true);
        }
        false
    }

    /// An absorber gains `percent` of `cost`, the hundredths of a Force
    /// point the caster of the power it absorbed paid for it, up to its own
    /// maximum (authority only: it changes another's pool). A throw passes
    /// its whole cost and `ja::ABSORB_THROW`; a lightning or drain tick
    /// passes what the caster pays for one tick's time held and
    /// `ja::ABSORB_TICK` (`tick_cost`). The gain no longer depends on the
    /// absorber's own pool (QUIRKS.md Q-0733).
    fn feed(&mut self, at: usize, cost: i32, percent: i32) {
        if !self.authority {
            return;
        }
        let max_fp = self.person(at).sheet.force_points();
        let fighter = &mut self.fighters[at];
        fighter.fp = (fighter.fp + cost * percent / 100).min(i32::from(max_fp) * 100);
    }

    /// What `at` pays (hundredths of a Force point) for one `ja::TICK_MS`
    /// tick of the channel it runs now (`row`). The cast pays the whole cost
    /// for the first `ja::CHANNEL_MS`, so a tick then is that share of it.
    /// Held on past that, the channel costs the whole cost a second
    /// (`force::channel_cost`).
    fn tick_cost(&self, at: usize) -> i32 {
        let ch = &self.book.force.channel;
        let cost = i64::from(self.cost(at, self.row).unwrap_or(0));
        let from = self.fighters[at]
            .force
            .channel
            .map_or(0, |channel| channel.from);
        let paid_for = if self.now < from + ch.run_ms {
            ch.run_ms.max(1)
        } else {
            1000
        };
        let share =
            cost * i64::try_from(ch.tick_ms).unwrap_or(0) / i64::try_from(paid_for).unwrap_or(1);
        i32::try_from(share).unwrap_or(0)
    }

    /// The power button pressed with `power` selected.
    fn press(&mut self, at: usize, power: Power, level: u8, row: u16) {
        let Some(cost) = self.cost(at, row).filter(|_| !self.barred(at, row)) else {
            return;
        };
        use crate::combat::spells::{
            FORCE_POWER_CONFUSION, FORCE_POWER_DROID_CONFUSION, FORCE_POWER_DROID_TRICK,
            FORCE_POWER_MIND_TRICK,
        };
        match power {
            // Droid Trick and Scramble Droid only take a hostile droid target.
            Power::MindTrick
                if matches!(row, FORCE_POWER_DROID_TRICK | FORCE_POWER_DROID_CONFUSION) =>
            {
                let stun_range = self.book.force.crowd.reach;
                let hand_ms = self.book.force.casting.hand_ms;
                let stun_ms = self.book.force.crowd.hold_ms;
                if self.free_hand(at, false)
                    && let Some((them, _)) = self.scene.aimed(at, self.person(at).eye(), stun_range)
                    && !self.scene.side(at, them)
                    && !self.spared(at, them)
                    && self.fighters[them].alive()
                    && self.person(them).sheet.flags & flags::DROID != 0
                    && self.pay(at, cost)
                {
                    let force = &mut self.fighters[at].force;
                    force.hand = Some((Gesture::Push, self.now + hand_ms));
                    force.tricked = 0;
                    if self.authority {
                        if self.scripted() {
                            self.cast_at(at, Some(them), &[them]);
                        } else {
                            self.reached(at, them, true);
                            self.fighters[them].force.confused_until = self.now + stun_ms;
                        }
                    }
                }
            }
            // TSL's Mind Trick and Confusion and its Fury are their scripts'
            // where they run (TSL's rules over JA's toggles, the owner's
            // call): the one aimed at frozen or turned (`EffectMindTrick`,
            // `EffectFactionModifier`), the caster's Fury.
            Power::MindTrick
                if self.scripted()
                    && matches!(row, FORCE_POWER_MIND_TRICK | FORCE_POWER_CONFUSION) =>
            {
                let stun_range = self.book.force.crowd.reach;
                if let Some(them) = self.aim_effect(at, cost, stun_range)
                    && self.authority
                {
                    self.cast_at(at, Some(them), &[them]);
                }
            }
            Power::Rage if self.scripted() => {
                let hand_ms = self.book.force.casting.hand_ms;
                if self.free_hand(at, false) && self.pay(at, cost) {
                    self.fighters[at].force.hand = Some((Gesture::Push, self.now + hand_ms));
                    self.cast_at(at, Some(at), &[at]);
                }
            }
            Power::Speed
            | Power::Protect
            | Power::Absorb
            | Power::MindTrick
            | Power::Rage
            | Power::Sight => {
                self.toggle(at, power, level, cost);
            }
            Power::Push | Power::Pull => self.push_pull(at, power, level, cost),
            Power::Heal => self.heal(at, level, cost),
            Power::Stun => self.crowd(at, row, cost),
            Power::Valor | Power::Resist => self.bless(at, power, level, cost),
            Power::Slow => self.slow(at, level, cost),
            Power::Dispel => self.dispel(at, level, cost),
            Power::Scripted => self.scripted_power(at, cost),
            // Held powers start while held (`turn`).
            Power::Grip | Power::Lightning | Power::Drain => {}
        }
    }

    /// A toggled power (speed, protect, absorb, mind trick): pressed while
    /// it runs, it stops if it has run `ja::TOGGLE_MIN_MS`; else it starts,
    /// paid now.
    /// JA's protect and absorb exclude each other; KOTOR's do not.
    fn toggle(&mut self, at: usize, power: Power, level: u8, cost: i32) {
        let force = self.fighters[at].force;
        let (until, running_level) = match power {
            Power::Speed => (force.speed_until, force.speed_level),
            Power::Protect => (force.protect_until, force.protect_level),
            Power::Absorb => (force.absorb_until, force.absorb_level),
            Power::Rage => (force.rage_until, force.rage_level),
            Power::Sight => (force.sight_until, 1),
            _ => (force.trick_until, force.trick_level),
        };
        // Cast again at its running level it turns off (after its least
        // time); another rank replaces it, as K1's scripts replace a weaker
        // speed or shield with the one cast.
        if until > self.now && level == running_level {
            if self.now + toggle_length(power, running_level, self.book)
                >= until + self.book.force.casting.toggle_min_ms
            {
                self.set_toggle(at, power, 0, 0);
            }
            return;
        }
        if power == Power::MindTrick && !self.free_hand(at, false) {
            return;
        }
        // Rage needs `ja::RAGE_LEAST` JA points of health left and its
        // recovery over.
        let max_hp = self.person(at).sheet.max_hp;
        if power == Power::Rage
            && (force.recover_until > self.now
                || self.fighters[at].hp < points(self.book.force.rage.least, max_hp))
        {
            return;
        }
        if !self.pay(at, cost) {
            return;
        }
        let len = toggle_length(power, level, self.book);
        self.set_toggle(at, power, self.now + len, level);
        // Its script adds KOTOR's side (defence, saves, resistance; the
        // native stand-ins give way to it, `effects::sheet_now`). Mind
        // trick's KOTOR rows aim at another (Affect Mind), not JA's shape.
        if power != Power::MindTrick && self.scripted() {
            self.cast_at(at, Some(at), &[at]);
        }
        // JA's protect, absorb and rage exclude each other. KOTOR's scripts
        // replace only the powers of the cast power's own tree (Force Aura,
        // Shield and Armor; Resist Force and Force Immunity), so a power
        // cast through its script leaves the other trees running.
        let excluded: &[Power] = match power {
            _ if self.scripted() => &[],
            Power::Protect => &[Power::Absorb, Power::Rage],
            Power::Absorb => &[Power::Protect, Power::Rage],
            Power::Rage => &[Power::Protect, Power::Absorb],
            _ => &[],
        };
        for &other in excluded {
            self.set_toggle(at, other, 0, 0);
        }
        match power {
            Power::Rage => {
                let every = self.book.force.rage.hp_every_ms[usize::from(level.clamp(1, 3) - 1)];
                self.fighters[at].force.rage_paid_at = self.now + every;
            }
            Power::MindTrick => self.trick(at, level),
            _ => {}
        }
    }

    fn set_toggle(&mut self, at: usize, power: Power, until: u64, level: u8) {
        let now = self.now;
        if until == 0 {
            effects::end_power(
                self.fighters[at],
                power,
                now,
                force::Shapes::of(self.library),
            );
        }
        let force = &mut self.fighters[at].force;
        match power {
            Power::Speed => (force.speed_until, force.speed_level) = (until, level),
            Power::Protect => (force.protect_until, force.protect_level) = (until, level),
            Power::Absorb => (force.absorb_until, force.absorb_level) = (until, level),
            Power::Rage => {
                // Turned off, it ends now and its recovery starts.
                if until == 0 {
                    force.rage_until = force.rage_until.min(now);
                } else {
                    (force.rage_until, force.rage_level) = (until, level);
                }
            }
            Power::Sight => force.sight_until = until,
            _ => {
                (force.trick_until, force.trick_level) = (until, level);
                if until == 0 {
                    force.tricked = 0;
                }
            }
        }
    }

    /// Mind trick's cast (I23 4.6.11): the hand (`ja::TRICK_HAND_MS`);
    /// level 1 the one aimed at within `ja::TRICK_AIMED`, level 2 everyone
    /// not on its side within `ja::TRICK_AREA` and `ja::TRICK_FIELD` of the
    /// view. Players stop seeing the caster (the view hides it); a creature
    /// that is no Force user loses its enemy for `ja::CONFUSE_MS` by level
    /// (authority only).
    fn trick(&mut self, at: usize, level: u8) {
        let trick = &self.book.force.mind_trick;
        self.fighters[at].force.hand =
            Some((Gesture::Push, self.now + self.book.force.casting.hand_ms));
        let caught: Vec<usize> = if level < 2 {
            let eye = self.person(at).eye();
            self.scene
                .aimed(at, eye, trick.aimed_reach)
                .map(|(them, _)| them)
                .into_iter()
                .collect()
        } else {
            self.scene
                .around(at, trick.area_reach, Some(trick.area_field), -1.0)
        };
        for them in caught {
            if self.scene.side(at, them) || self.spared(at, them) {
                continue;
            }
            self.reached(at, them, true);
            match self.person(them).seat {
                Some(seat) => self.fighters[at].force.tricked |= super::party::bit(seat),
                None if self.authority && self.person(them).sheet.max_fp == 0 => {
                    let theirs = &mut self.fighters[them];
                    theirs.force.confused_until =
                        self.now + trick.confuse_ms[usize::from(level.clamp(1, 3) - 1)];
                    theirs.target = None;
                }
                None => {}
            }
        }
    }

    /// Push or pull (I23 4.6.2, 4.6.3) at `level`, costing `cost`: the
    /// caster's hand and wait, then everyone caught in turn but those still
    /// down from a throw (`thrown_down`). Each one's absorb gains from the
    /// cost, it rolls KOTOR's Force Resistance (resisting, it is left
    /// alone) and Reflex save (saving, it is thrown at
    /// `ja::SAVED_STRENGTH` and stays up), counters what it can, and the
    /// push breaks a grip on the caster, knocks down, whirls (push 2) and
    /// shoves. A scripted push hands whom it shoved, and their rolls, to its
    /// impact script.
    fn push_pull(&mut self, at: usize, power: Power, level: u8, cost: i32) {
        if self.fighters[at].force.push_pull_ready > self.now
            || !self.free_hand(at, true)
            || !self.pay(at, cost)
        {
            return;
        }
        let push = &self.book.force.push;
        let pull = power == Power::Pull;
        let (gesture, hand, wait) = if pull {
            (Gesture::Pull, push.pull_hand_ms, push.pull_cooldown_ms)
        } else {
            (Gesture::Push, push.push_hand_ms, push.push_cooldown_ms)
        };
        let force = &mut self.fighters[at].force;
        force.hand = Some((gesture, self.now + hand));
        force.push_pull_ready = self.now + wait;
        force.tricked = 0;
        let caught: Vec<usize> = if level < 2 {
            let eye = self.person(at).eye();
            self.scene
                .aimed(at, eye, push.aimed_reach)
                .map(|(them, _)| them)
                .into_iter()
                .collect()
        } else {
            let field = push.field[usize::from(level >= 3)];
            self.scene.around(
                at,
                force::push_pull_reach_with_rules(level, self.book),
                Some(field),
                push.front_dot,
            )
        };
        let scripted = !pull && self.scripted();
        let dc = self.power_dc(at);
        let mut shoved = Vec::new();
        for them in caught {
            if self.scene.side(at, them)
                || self.spared(at, them)
                || !self.fighters[them].alive()
                // One still down or held by a throw is not thrown again,
                // and its script never sees it (QUIRKS.md Q-0735).
                || self.thrown_down(them)
                // A grapple finisher holds its pair where it put them
                // (`world::grapples`).
                || self.fighters[them].is_held()
            {
                continue;
            }
            self.reached(at, them, true);
            let absorb = self.fighters[them].force.absorbing(self.now);
            if absorb > 0 {
                self.feed(them, cost, self.book.force.absorb.throw_gain);
            }
            // KOTOR's checks before the throw (QUIRKS.md Q-0734), rolled on
            // the authority alone: one that resists the Force is left
            // alone, one that makes its Reflex save is thrown at
            // `ja::SAVED_STRENGTH` and stays on its feet.
            let resisted = self.authority && self.resists(at, them);
            if resisted {
                continue;
            }
            let saved = self.authority && self.saves(them, 1, dc);
            shoved.push((them, saved));
            let effective = level.saturating_sub(absorb);
            if effective == 0 {
                continue;
            }
            let share = self.countered(them, power, effective, gesture, hand);
            self.break_grip(at, them, effective);
            if !saved {
                self.knock(at, them, power, effective);
                if !pull && level == 2 && share > 0.0 && !scripted {
                    self.whirlwind(at, them, dc);
                }
            }
            let push = &self.book.force.push;
            let saving = if saved { push.saved_strength } else { 1.0 };
            let strength = (push.strength * f32::from(effective)) * share * saving;
            if strength > 0.0 {
                self.shove(at, them, strength, pull);
            }
        }
        if scripted && !shoved.is_empty() {
            let caught: Vec<usize> = shoved.iter().map(|&(them, _)| them).collect();
            let target = if level < 3 {
                self.throw_target(at, &caught, level)
            } else {
                None
            };
            self.cast_at(at, target, &caught);
            // The impact script's own `ResistForce` and `ReflexSave` on these
            // answer as the throw's rolls did: no target rolls twice.
            if let Some(cast) = self.casts.last_mut().filter(|_| self.authority) {
                let id = |them: usize| script_ncs::vm::ObjectId(self.scene.people[them].id.0);
                cast.rolled = shoved
                    .iter()
                    .map(|&(them, saved)| (id(them), saved))
                    .collect();
            }
        }
    }

    /// Whether `them` is still down or held by a throw: knocked down (by a
    /// throw's own knockdown or its script's), held by Force Whirlwind's
    /// delivery, or held by a state that the script of a throw applied
    /// (`Lasting::spell`). The throws are the rows that cast as Force Push:
    /// Force Push, Force Whirlwind, Force Wave and a mod's rows of that shape.
    fn thrown_down(&self, them: usize) -> bool {
        let fighter = &self.fighters[them];
        let now = self.now;
        let throw = |row: u16| self.shapes().is_throw(row);
        fighter.saber.floored()
            || (fighter.force.stunned_until > now && fighter.force.hold == Hold::Whirlwind)
            || fighter
                .effects
                .running(now)
                .any(|l| l.modifies == Modifies::State && throw(l.spell))
    }

    /// A gripped caster's throw at its gripper of no higher a grip level
    /// than `effective` breaks the grip, and the gripper waits
    /// `ja::GRIP_BROKEN_MS` for its next.
    fn break_grip(&mut self, at: usize, them: usize, effective: u8) {
        if self.fighters[at].force.gripped_by != Some(self.person(them).id) {
            return;
        }
        let Some(grip) = self.fighters[them]
            .force
            .channel
            .filter(|grip| grip.power == Power::Grip && grip.level <= effective)
        else {
            return;
        };
        self.end(them, grip);
        self.fighters[them].force.grip_ready = self.now + self.book.force.grip.broken_ms;
    }

    /// A full-strength throw (`effective` 3) knocks down one that is not
    /// level 3 against it, within `ja::KNOCKDOWN_REACH` for each level it
    /// is short of 2, and it gets up the quick way.
    fn knock(&mut self, at: usize, them: usize, power: Power, effective: u8) {
        let push = &self.book.force.push;
        let own = self.push_pull_level(them, power);
        let reach = push.knockdown_reach * f32::from(2u8.saturating_sub(own));
        let caster = self.person(at).ps.origin;
        let distance = math::length(math::sub(self.bodies[them].origin, caster));
        let saber = &mut self.fighters[them].saber;
        if effective == 3 && own < 3 && distance <= reach && !saber.floored() {
            saber.quicker = true;
            saber.knock_down(self.now, push.knockdown_ms);
        }
    }

    /// Sends `them`'s body away from the caster (toward it on a pull) at
    /// `strength`, less with distance, at least `ja::SHOVE_MIN`; one
    /// standing still vertically is lifted at least `ja::SHOVE_LIFT`.
    fn shove(&mut self, at: usize, them: usize, strength: f32, pull: bool) {
        let push = &self.book.force.push;
        let caster = self.person(at).ps.origin;
        let body = &mut self.bodies[them];
        let mut direction = math::sub(body.origin, caster);
        let distance = math::normalize(&mut direction);
        if pull {
            direction = scale(direction, -1.0);
        }
        let speed = (strength - push.falloff * distance).fmax(push.least_shove);
        let up = direction[2] * speed;
        let rise = if body.velocity[2] == 0.0 {
            up.fmax(push.least_lift)
        } else {
            up
        };
        body.velocity = [direction[0] * speed, direction[1] * speed, rise];
    }

    /// A scripted push's target below level 3: the one aimed at within the
    /// level's reach (`force::push_pull_reach`) if it was shoved, else the
    /// shoved one nearest the caster (the first of equals).
    fn throw_target(&self, at: usize, shoved: &[usize], level: u8) -> Option<usize> {
        let eye = self.person(at).eye();
        let caster = self.person(at).ps.origin;
        self.scene
            .aimed(at, eye, force::push_pull_reach_with_rules(level, self.book))
            .map(|(them, _)| them)
            .filter(|them| shoved.contains(them))
            .or_else(|| {
                let away = |them: usize| math::length(math::sub(self.bodies[them].origin, caster));
                shoved
                    .iter()
                    .copied()
                    .min_by(|&a, &b| away(a).total_cmp(&away(b)))
            })
    }

    /// `them`'s level against a push or pull: its push chain's best, one
    /// less while it moves (a forward or side key held).
    fn push_pull_level(&self, them: usize, power: Power) -> u8 {
        let known = force::best(&self.person(them).sheet.powers, power, self.shapes())
            .map_or(0, |(_, level)| level);
        let command = &self.fighters[them].last_command;
        let moving = command.forward != 0 || command.right != 0;
        known.saturating_sub(u8::from(moving))
    }

    /// How much of a throw at `effective` level reaches `them`: all of it
    /// unless it can counter (it knows the power, stands on the ground with
    /// a free hand, its own throw wait over, not held). Countering, it
    /// throws the caster's `gesture` back for `hand` ms and stops all of it
    /// at its level or above, else lets through `ja::COUNTERED` by how far
    /// short it falls.
    fn countered(
        &mut self,
        them: usize,
        power: Power,
        effective: u8,
        gesture: Gesture,
        hand: u64,
    ) -> f32 {
        let level = self.push_pull_level(them, power);
        let force = &self.fighters[them].force;
        let counters = level > 0
            && self.bodies[them].ground.is_some()
            && self.free_hand(them, false)
            && force.push_pull_ready <= self.now
            && !force.stunned(self.now);
        if !counters {
            return 1.0;
        }
        self.fighters[them].force.hand = Some((gesture, self.now + hand));
        if level >= effective {
            0.0
        } else {
            self.book.force.push.countered[usize::from((effective - level).min(2))]
        }
    }

    /// KOTOR's Cure and Heal as JA's team heal (a stand-in):
    /// everyone on the caster's side within `ja::HEAL_RANGE` by level who is
    /// hurt, the caster too, gains `ja::HEAL` JA points by how many are
    /// healed; paid only if someone is hurt. The caster needs a free hand
    /// and holds it out for `ja::TRICK_HAND_MS`, as for every other KOTOR
    /// power (QUIRKS.md Q-0731).
    fn heal(&mut self, at: usize, level: u8, cost: i32) {
        if !self.free_hand(at, false) {
            return;
        }
        let heal = &self.book.force.heal;
        let reach = heal.reach[usize::from(level.clamp(1, 3) - 1)];
        let origin = self.person(at).ps.origin;
        let hurt: Vec<usize> = (0..self.fighters.len())
            .filter(|&them| self.scene.side(at, them) && self.fighters[them].alive())
            .filter(|&them| self.scene.lets_help(at, them))
            .filter(|&them| {
                self.fighters[them].hp < i32::from(self.person(them).sheet.max_hp) * 100
            })
            .filter(|&them| math::length(math::sub(self.person(them).ps.origin, origin)) <= reach)
            .collect();
        if hurt.is_empty() || !self.pay(at, cost) {
            return;
        }
        self.fighters[at].force.hand =
            Some((Gesture::Push, self.now + self.book.force.casting.hand_ms));
        if !self.authority {
            return;
        }
        if self.scripted() {
            // Its script heals (KOTOR's amounts, its party in range).
            self.cast_at(at, Some(at), &hurt);
            return;
        }
        let each = heal.points[hurt.len().min(3) - 1];
        for them in hurt {
            self.reached(at, them, false);
            let max_hp = self.person(them).sheet.max_hp;
            let fighter = &mut self.fighters[them];
            fighter.hp = (fighter.hp + points(each, max_hp)).min(i32::from(max_hp) * 100);
            if them != at && self.scene.has_allegiances() {
                let (by, to) = (self.person(at).id, self.person(them).id);
                self.helped.push((by, to));
            }
        }
    }

    /// KOTOR's crowd control (C11): the hand (`ja::TRICK_HAND_MS`); the one
    /// aimed at within `ja::STUN_RANGE`, or for the area rows everyone not
    /// on the caster's side within it, `ja::STUN_FIELD` of the view and in
    /// front; each one not immune (C11's second, or the row's Force Immunity
    /// feat) that does not resist the Force (`resists`) and fails its save
    /// (`crowd::save`, against `power_dc`) is held for `ja::STUN_MS`, then
    /// immune for `ja::IMMUNE_MS`; fear ends on damage. One that fails its
    /// save against Force Scream covers its ears instead
    /// (`ForceState::cover_ears`). The droid powers only take droids, and go out only at one
    /// aimed at (KOTOR offers them at no other target); the rest only the
    /// living (authority only: the rolls).
    fn crowd(&mut self, at: usize, row: u16, cost: i32) {
        if !self.free_hand(at, false) {
            return;
        }
        let droid = |cast: &Self, them: usize| cast.person(them).sheet.flags & flags::DROID != 0;
        let targets = self.crowd_targets(at, row);
        let valid_droid_target = targets
            .creatures
            .first()
            .is_some_and(|&them| droid(self, them))
            || targets.aimed_placeable.is_some()
            || (crowd::area(row) && !targets.placeables.is_empty());
        if crowd::droids(row) && !valid_droid_target {
            return;
        }
        if !self.pay(at, cost) {
            return;
        }
        let force = &mut self.fighters[at].force;
        force.hand = Some((Gesture::Push, self.now + self.book.force.casting.hand_ms));
        force.tricked = 0;
        if !self.authority {
            return;
        }
        let alive: Vec<usize> = targets
            .creatures
            .into_iter()
            .filter(|&them| {
                !self.scene.side(at, them) && !self.spared(at, them) && self.fighters[them].alive()
            })
            .filter(|&them| !crowd::droids(row) || droid(self, them))
            .collect();
        if self.scripted() {
            // Its impact script decides each one (droids or the living,
            // saves, holds).
            let aimed = if crowd::area(row) {
                None
            } else {
                targets.aimed_placeable.or_else(|| {
                    alive
                        .first()
                        .map(|&them| (self.person(them).id, self.person(them).ps.origin))
                })
            };
            let ids: Vec<SimId> = alive
                .iter()
                .map(|&them| self.person(them).id)
                .chain(targets.placeables.iter().map(|&(oid, _)| oid))
                .collect();
            self.cast_at_ids(at, aimed, &ids);
            return;
        }
        let dc = self.power_dc(at);
        let save = crowd::save(row);
        for them in alive {
            let sheet = self.person(them).sheet;
            if droid(self, them) != crowd::droids(row) {
                continue;
            }
            // Signalled before its resistance and save, as KOTOR's is.
            self.reached(at, them, true);
            let scream = crowd::scream(row);
            if (!scream && self.fighters[them].force.immune_until > self.now)
                || crowd::immunity(row).is_some_and(|feat| sheet.feats.has(feat))
                || [crowd::immunity_type(row), crowd::immunity::MIND_SPELLS]
                    .iter()
                    .any(|kind| self.fighters[them].effects.immune_to(*kind, self.now))
                || self.resists(at, them)
                || self.saves(them, save, dc)
            {
                continue;
            }
            let theirs = &mut self.fighters[them].force;
            if scream {
                theirs.cover_ears_with_rules(self.now, self.book);
                continue;
            }
            theirs.hold_with_rules(
                self.now,
                self.book.force.crowd.hold_ms,
                force::HoldKind::Own,
                self.book,
            );
            theirs.hold = if crowd::fear(row) {
                Hold::Fear
            } else {
                Hold::Stun
            };
        }
        for (oid, _) in targets.placeables {
            self.reached_id(at, oid, true);
        }
    }

    /// Whom crowd control row `row` from `at` catches: creatures (using
    /// `crowd_caught` when a creature or area is aimed at, or splash around
    /// a targeted hostile placeable), the aimed hostile placeable if any, and
    /// all caught hostile placeables.
    fn crowd_targets(&self, at: usize, row: u16) -> CrowdTargets {
        let crowd_rules = &self.book.force.crowd;
        if crowd::area(row) {
            let placeables = self.scene.placeables_around(
                at,
                self.person(at).ps.origin,
                crowd_rules.reach,
                Some(crowd_rules.area_field),
                self.book.force.push.front_dot,
            );
            return CrowdTargets {
                creatures: self.crowd_caught(at, row),
                aimed_placeable: None,
                placeables,
            };
        }
        let eye = self.person(at).eye();
        let splash = crowd::splash_with_rules(row, self.book);
        if let Some(AimTarget::Placeable(oid, pos)) =
            self.aimed_creature_or_placeable(at, eye, crowd_rules.reach)
        {
            let (creatures, mut placeables) = match splash {
                Some(metres) => (
                    self.scene.around_from(at, pos, metres / UNIT, None, -1.0),
                    self.scene
                        .placeables_around(at, pos, metres / UNIT, None, -1.0),
                ),
                None => (Vec::new(), Vec::new()),
            };
            if !placeables.iter().any(|&(id, _)| id == oid) {
                placeables.insert(0, (oid, pos));
            }
            return CrowdTargets {
                creatures,
                aimed_placeable: Some((oid, pos)),
                placeables,
            };
        }
        let creatures = self.crowd_caught(at, row);
        let placeables = match (creatures.first(), splash) {
            (Some(&them), Some(metres)) => self.scene.placeables_around(
                at,
                self.person(them).ps.origin,
                metres / UNIT,
                None,
                -1.0,
            ),
            _ => Vec::new(),
        };
        CrowdTargets {
            creatures,
            aimed_placeable: None,
            placeables,
        }
    }

    /// Whom crowd control row `row` from `at` catches: the one aimed at
    /// within `ja::STUN_RANGE` (first) and, for a splash, everyone round it;
    /// for the area rows everyone within it, `ja::STUN_FIELD` of the view
    /// and in front.
    fn crowd_caught(&self, at: usize, row: u16) -> Vec<usize> {
        let crowd_rules = &self.book.force.crowd;
        if crowd::area(row) {
            self.scene.around(
                at,
                crowd_rules.reach,
                Some(crowd_rules.area_field),
                self.book.force.push.front_dot,
            )
        } else {
            let eye = self.person(at).eye();
            let aimed = self
                .scene
                .aimed(at, eye, crowd_rules.reach)
                .map(|(them, _)| them);
            match (aimed, crowd::splash_with_rules(row, self.book)) {
                // The one aimed at first, then everyone round it.
                (Some(them), Some(metres)) => std::iter::once(them)
                    .chain(
                        self.scene
                            .around_from(at, self.person(them).ps.origin, metres / UNIT, None, -1.0)
                            .into_iter()
                            .filter(|&near| near != them),
                    )
                    .collect(),
                _ => aimed.into_iter().collect(),
            }
        }
    }

    /// Valor or Energy Resistance (`combat::effects`): on the caster, and
    /// its side within `effects::PARTY_REACH` for Valor and the improved
    /// resistance; the hand (`ja::TRICK_HAND_MS`).
    fn bless(&mut self, at: usize, power: Power, level: u8, cost: i32) {
        if !self.free_hand(at, false) || !self.pay(at, cost) {
            return;
        }
        self.fighters[at].force.hand =
            Some((Gesture::Push, self.now + self.book.force.casting.hand_ms));
        let party = power == Power::Valor || level >= 2;
        let origin = self.person(at).ps.origin;
        let party_reach = self.book.force_effects.valor.party_reach_m / UNIT;
        let blessed: Vec<usize> = (0..self.fighters.len())
            .filter(|&them| {
                them == at
                    || (party
                        && self.scene.side(at, them)
                        && self.fighters[them].alive()
                        && math::length(math::sub(self.person(them).ps.origin, origin))
                            <= party_reach)
            })
            .collect();
        if self.scripted() {
            // Its script grants the bonuses (KOTOR's, for their time).
            self.cast_at(at, Some(at), &blessed);
            return;
        }
        let valor_ms = self.book.force_effects.valor.length_ms;
        let resist_ms = self.book.force_effects.energy_resistance.length_ms;
        for them in blessed {
            self.reached(at, them, false);
            let theirs = &mut self.fighters[them].effects;
            match power {
                // A stronger one running stays.
                Power::Valor if theirs.valor(self.now) <= level => {
                    theirs.valor = (level, self.now + valor_ms)
                }
                Power::Resist if theirs.resisting(self.now) <= level => {
                    theirs.resist = (level, self.now + resist_ms)
                }
                _ => {}
            }
        }
    }

    /// A power only its impact script casts (`Power::Scripted`), by the
    /// menu that offers it (`script::Menu`). One from the character's own
    /// menu goes on the caster. One from a foe's menu goes at the one aimed
    /// at within the row's own range (`force::scripted_reach`), and does nothing
    /// without one: KOTOR casts a power at a creature, never at a place. The
    /// impact script's own shapes then find whom it reaches (Battle
    /// Meditation and the barriers its caster's side, Breath Control its
    /// caster alone, Crush Opposition the enemies round the one aimed at).
    /// The cost is paid and the hand is busy for the row's cast time
    /// (`cast_clips`).
    fn scripted_power(&mut self, at: usize, cost: i32) {
        let Some(library) = self.library.filter(|_| self.scripted()) else {
            return;
        };
        match library.offered(self.row) {
            crate::script::Menu::Friendly => {
                if !self.free_hand(at, false) || !self.pay(at, cost) {
                    return;
                }
                self.cast_clips(at, library.spell(self.row));
                self.cast_at(at, Some(at), &[]);
            }
            crate::script::Menu::Hostile => {
                let reach = force::scripted_reach_with_rules(library.spell(self.row), self.book);
                match self.aim_effect_target(at, cost, reach) {
                    Some(AimTarget::Creature(aimed)) => {
                        self.cast_clips(at, library.spell(self.row));
                        self.cast_at(at, Some(aimed), &[]);
                    }
                    Some(AimTarget::Placeable(oid, pos)) => {
                        self.cast_clips(at, library.spell(self.row));
                        self.cast_at_ids(at, Some((oid, pos)), &[oid]);
                    }
                    None => {}
                }
            }
            crate::script::Menu::None => {}
        }
    }

    /// The hand of `at`'s scripted power busy for the row's cast time
    /// (`spells.2da` `conjtime` + `casttime`; the rulebook's raised hand
    /// time for a row with none), and its clips shown: the conjure clip for
    /// the conjure time, then the looped clip to the end
    /// (`ForceState::cast_loop`), or the conjure clip held for the whole
    /// cast when the row has no loop.
    fn cast_clips(&mut self, at: usize, talent: crate::script::Talent) {
        let now = self.now;
        let ms = match u64::from(talent.cast_ms) {
            0 => self.book.force.casting.hand_ms,
            ms => ms,
        };
        let conjured = now + u64::from(talent.conjure_ms);
        let fighter = &mut self.fighters[at];
        fighter.force.hand = Some((Gesture::Cast, now + ms));
        let [once, looped] = talent.cast_clips;
        let (first, first_ms) = match (once, looped) {
            (0, 0) => return,
            (once, 0) => (once, ms),
            (0, looped) => (looped, ms),
            (_, _) if talent.conjure_ms == 0 => (looped, ms),
            (once, _) => (once, u64::from(talent.conjure_ms)),
        };
        fighter.acting = Some(crate::combat::idle::Acting {
            animation: first,
            since: now,
            ms: first_ms as u32,
            origin: crate::combat::idle::ActingOrigin::Combat,
        });
        fighter.force.cast_loop =
            (first == once && looped != 0 && first_ms < ms).then_some((looped, conjured, now + ms));
    }

    /// The creature or hostile placeable a KOTOR effect power aims at within
    /// `reach` (units); the hand (`ja::TRICK_HAND_MS`), the cost paid either way.
    fn aim_effect_target(&mut self, at: usize, cost: i32, reach: f32) -> Option<AimTarget> {
        if !self.free_hand(at, false) || !self.pay(at, cost) {
            return None;
        }
        let force = &mut self.fighters[at].force;
        force.hand = Some((Gesture::Push, self.now + self.book.force.casting.hand_ms));
        force.tricked = 0;
        let eye = self.person(at).eye();
        match self.aimed_creature_or_placeable(at, eye, reach)? {
            AimTarget::Creature(them) => {
                let reached = !self.scene.side(at, them)
                    && !self.spared(at, them)
                    && self.fighters[them].alive();
                if reached {
                    self.reached(at, them, true);
                }
                reached.then_some(AimTarget::Creature(them))
            }
            AimTarget::Placeable(oid, pos) => {
                self.reached_id(at, oid, true);
                Some(AimTarget::Placeable(oid, pos))
            }
        }
    }

    /// The one a KOTOR effect power aims at within `reach` (units), if it is
    /// a creature not on the caster's side and alive; the hand
    /// (`ja::TRICK_HAND_MS`), the cost paid either way.
    fn aim_effect(&mut self, at: usize, cost: i32, reach: f32) -> Option<usize> {
        match self.aim_effect_target(at, cost, reach) {
            Some(AimTarget::Creature(them)) => Some(them),
            _ => None,
        }
    }

    /// The caster's DC for its powers, KOTOR's engine rule (`GetSpellSaveDC`;
    /// `k_sp1_generic` asks it: `force::save_dc_for_with_rules`).
    fn power_dc(&self, at: usize) -> i32 {
        force::save_dc_for_with_rules(&self.person(at).sheet, Some(self.row), self.book)
    }

    /// KOTOR's Force Resistance (`ResistForce`, before any save): one under
    /// Resist Force or Force Immunity (absorb at 1 or 2) has a resistance
    /// (`force::resistance`), a script's `EffectForceResistanceIncrease` its
    /// amount (the higher counts, up to `resistance_most`), minus any penalty,
    /// and resists unless the caster's d20 + level reaches it (authority only).
    fn resists(&mut self, at: usize, them: usize) -> bool {
        let tier = self.fighters[them].force.absorbing(self.now);
        // Effects' (highest positive, non-stacking) and worn items', the higher.
        let cap = self.book.force.rolls.resistance_most;
        let effect_inc = self.fighters[them]
            .effects
            .lasting
            .iter()
            .flatten()
            .filter(|l| {
                l.until > self.now && l.modifies == Modifies::ForceResistance && l.amount > 0
            })
            .map(|l| i32::from(l.amount))
            .max()
            .unwrap_or(0)
            .min(cap);
        let effect_dec = self.fighters[them]
            .effects
            .lasting
            .iter()
            .flatten()
            .filter(|l| {
                l.until > self.now && l.modifies == Modifies::ForceResistance && l.amount < 0
            })
            .map(|l| -i32::from(l.amount))
            .max()
            .unwrap_or(0);
        let granted = effect_inc.max(i32::from(self.person(them).sheet.gear.force_resist));
        let base =
            force::resistance_with_rules(self.person(them).sheet.level, tier, granted, self.book);
        let resistance = (base - effect_dec).max(0);
        if resistance <= 0 {
            return false;
        }
        let d20 = i32::try_from(self.rng.below(self.book.interaction.checks.die)).unwrap_or(0) + 1;
        d20 + i32::from(self.person(at).sheet.level) < resistance
    }

    /// A d20 save of `them`'s (`Sheet::save`'s `index`) against `dc`
    /// (`combat::check`; authority only: a roll).
    fn saves(&mut self, them: usize, index: usize, dc: i32) -> bool {
        let total = self.person(them).sheet.save(index);
        let d20 = i32::try_from(self.rng.below(self.book.interaction.checks.die)).unwrap_or(0) + 1;
        crate::combat::check(d20, total, dc)
    }

    /// Slow, Affliction or Plague at the one aimed at (not droids;
    /// `combat::effects`): spared by resisting the Force (`resists`), Slow
    /// also by a Will save, Affliction by a Fortitude save at
    /// `effects::AFFLICTION_DC`, Plague by none (authority only).
    fn slow(&mut self, at: usize, level: u8, cost: i32) {
        let target = self.aim_effect_target(at, cost, self.book.force.crowd.reach);
        let them = match target {
            Some(AimTarget::Placeable(oid, pos)) if self.scripted() => {
                self.cast_at_ids(at, Some((oid, pos)), &[oid]);
                return;
            }
            Some(AimTarget::Creature(them)) => them,
            _ => return,
        };
        if self.scripted() {
            self.cast_at(at, Some(them), &[them]);
            return;
        }
        if !self.authority || self.person(them).sheet.flags & flags::DROID != 0 {
            return;
        }
        let slow_rules = &self.book.force_effects.slow;
        let spared = self.resists(at, them)
            || match level {
                1 => {
                    let dc = self.power_dc(at);
                    self.saves(them, 2, dc)
                }
                // Affliction and Plague are poisons: Knight Valor and up and
                // the improved resistance keep them off.
                _ if self.fighters[them].effects.poison_immune(self.now) => true,
                2 => self.saves(them, 0, slow_rules.affliction_dc),
                _ => false,
            };
        if spared {
            return;
        }
        let length = match level {
            1 => slow_rules.length_ms,
            _ => {
                let sapping = usize::from(level.min(3) - 2);
                u64::from(slow_rules.sap_most[sapping])
                    * u64::from(slow_rules.sap_every_ms[sapping])
            }
        };
        let theirs = &mut self.fighters[them].effects;
        theirs.slowed = (level.clamp(1, 3), self.now + length);
        // The first point goes at once: all `most` within its time.
        theirs.sapped = (0, self.now);
    }

    /// Supress Force (level 1) or Force Breach (2) at the one aimed at:
    /// its first- and second-tier powers end, or all of them.
    fn dispel(&mut self, at: usize, level: u8, cost: i32) {
        // The cost and the hand are predicted; another's powers end on the
        // authority (I22 section 10).
        match self.aim_effect_target(at, cost, self.book.force.crowd.reach) {
            Some(AimTarget::Creature(them)) if self.authority => {
                if self.scripted() {
                    self.cast_at(at, Some(them), &[them]);
                    if level >= 2 {
                        effects::end_mod_bonuses(self.fighters[them]);
                    }
                } else {
                    effects::dispel_with_rules(
                        self.fighters[them],
                        level >= 2,
                        self.now,
                        self.book,
                    );
                }
            }
            Some(AimTarget::Placeable(oid, pos)) if self.authority && self.scripted() => {
                self.cast_at_ids(at, Some((oid, pos)), &[oid]);
            }
            _ => {}
        }
    }

    /// Whirlwind (push's second level) on one it caught that neither
    /// resisted the Force nor made its Reflex save against the caster's DC
    /// `dc` (`push_pull` rolled both, once for the throw and this): held
    /// (C11) and the caster's level ÷ `ja::WHIRLWIND_DIVISOR` in damage, at
    /// least `ja::WHIRLWIND_LEAST` (authority only).
    fn whirlwind(&mut self, at: usize, them: usize, dc: i32) {
        // Only a hostile that is no plot creature (C17: neutrals and plot
        // creatures take nothing from the party's powers).
        let plot = self.person(them).sheet.flags & flags::PLOT != 0;
        if !self.authority
            || plot
            || !self.scene.hostile(at, them)
            || self.fighters[them].force.immune_until > self.now
        {
            return;
        }
        let kind = force::HoldKind::Combat(Some(force::HoldSave { index: 1, dc }));
        if self.fighters[them].force.hold_with_rules(
            self.now,
            self.book.force.crowd.hold_ms,
            kind,
            self.book,
        ) {
            self.fighters[them].force.hold = Hold::Whirlwind;
        }
        let whirlwind = &self.book.force.push.whirlwind;
        let damage = (u16::from(self.person(at).sheet.level) / whirlwind.level_divisor)
            .max(whirlwind.least_damage);
        self.hits.push(Hit {
            attacker: self.person(at).id,
            target: self.person(them).id,
            source: Source::Script {
                damage,
                damage_type: None,
                cast: false,
                shot: None,
                staged: false,
            },
            point: None,
            direction: None,
        });
    }

    /// Rage's running (I23 4.6.9): `ja::RAGE_HP` JA points of health every
    /// `ja::RAGE_HP_EVERY_MS` by level (authority only), stopping at
    /// `ja::RAGE_FLOOR_HP`; once it has ended (run out, turned off, or out
    /// of health) its recovery (`ja::RECOVER_MS`).
    fn rage(&mut self, at: usize) {
        let now = self.now;
        let max_hp = self.person(at).sheet.max_hp;
        let authority = self.authority;
        let rage = &self.book.force.rage;
        let fighter = &mut self.fighters[at];
        let force = &mut fighter.force;
        if force.rage_level > 0 && force.rage_until <= now {
            force.recover_until = force.rage_until + rage.recover_ms;
            force.rage_level = 0;
            return;
        }
        if force.rage_until <= now {
            return;
        }
        let every = rage.hp_every_ms[usize::from(force.rage_level.clamp(1, 3) - 1)];
        while force.rage_paid_at <= now {
            force.rage_paid_at += every;
            if !authority {
                continue;
            }
            let cost = points(rage.hp, max_hp);
            if fighter.hp - cost < rage.floor_hp * 100 {
                fighter.hp = rage.floor_hp * 100;
                force.rage_until = now;
                break;
            }
            fighter.hp -= cost;
        }
    }

    /// `at`'s upkeep after everyone's turn: the dead let go of everything;
    /// a hand or trick that ran out is put away; a victim whose gripper
    /// let go is free; regeneration; its speed (`ja::SPEED_SCALE` speeding,
    /// `ja::GRIPPING_SCALE` gripping, `ja::GRIPPED_SCALE` gripped) and
    /// gravity (none while lifted or carried); the hand it holds out.
    fn upkeep(&mut self, at: usize) {
        let now = self.now;
        if !self.fighters[at].alive() {
            if let Some(channel) = self.fighters[at].force.channel {
                self.end(at, channel);
            }
            self.fighters[at].force.stop();
            // The dead fall and lie as anyone does (a lifted body would
            // float on).
            let body = &mut self.bodies[at];
            body.gravity = self.book.movement.air.gravity;
            body.run_speed = self.book.movement.ground.base_speed;
            return;
        }
        let me = self.person(at).id;
        // A scripted power's conjuring over, its cast clip loops to its end,
        // unless something else took the body meanwhile (its conjure clip no
        // longer the one shown).
        let fighter = &mut self.fighters[at];
        if let Some((clip, from, until)) = fighter.force.cast_loop
            && now >= from
        {
            fighter.force.cast_loop = None;
            let conjured = fighter
                .acting
                .is_some_and(|acting| acting.since + u64::from(acting.ms) == from);
            if conjured && now < until {
                fighter.acting = Some(crate::combat::idle::Acting {
                    animation: clip,
                    since: from,
                    ms: (until - from) as u32,
                    origin: crate::combat::idle::ActingOrigin::Combat,
                });
            }
        }
        if !self.force_cast_replaced {
            let force = &mut self.fighters[at].force;
            if force.hand.is_some_and(|(_, until)| until <= now) {
                force.hand = None;
            }
            if force.trick_until <= now {
                force.tricked = 0;
            } else if force.tricked == 0 {
                // No one left tricked: the power stops (JA).
                force.trick_until = 0;
            }
        }
        let gripped_by = self.fighters[at].force.gripped_by;
        let gripper = gripped_by
            .and_then(|id| self.scene.find(id))
            .and_then(|by| {
                self.fighters[by]
                    .force
                    .channel
                    .filter(|grip| grip.power == Power::Grip && grip.target == Some(me))
            });
        if gripper.is_none() {
            self.fighters[at].force.gripped_by = None;
        }
        if !self.force_cast_replaced {
            self.rage(at);
            // A player using sight sees through every mind trick on it.
            if let Some(seat) = self.person(at).seat
                && self.fighters[at].force.sight_until > now
            {
                for fighter in self.fighters.iter_mut() {
                    fighter.force.tricked &= !super::party::bit(seat);
                }
            }
        }
        let sheet = self.person(at).sheet;
        let pool = self.person(at).pool;
        let added = self.person(at).added;
        let origin = self.person(at).ps.origin;
        let fighter = &mut self.fighters[at];
        // Items run out: a shield or a stim ends (a use lands in the
        // firing step, `items::press`); Affliction and Plague sap.
        items::settle(fighter, now);
        fighter.effects.sap_with_rules(now, self.book);
        effects::follow_maxima(fighter, added);
        effects::worn_with_rules(fighter, &sheet, pool, (now, self.tick), self.book);
        if self.authority {
            effects::regenerate_with_rules(
                fighter,
                (sheet.max_hp, pool),
                (now, self.msec),
                self.book,
            );
        }
        if self.person(at).party
            && let Some(regeneration) = self.regeneration
        {
            regenerate(
                self.fighters[at],
                &sheet,
                regeneration,
                (now, self.msec),
                self.book,
            );
        }
        if self.person(at).party
            && let Some(rates) = self.health_regeneration
        {
            regenerate_k1(
                self.fighters[at],
                &sheet,
                rates,
                (now, self.msec),
                self.book,
            );
        }
        let party = self.person(at).party;
        let module = self.scene.level.module.as_ref();
        let fighter = &mut self.fighters[at];
        // A real fight ends a fake one (TSL's combat reason).
        if fighter.combat_until > now {
            fighter.fake_until = 0;
        }
        let over = fighter.effects.sum(Modifies::ForcePoints, now).max(0);
        let duel = self.person(at).rules.block_points();
        let fighter = &mut self.fighters[at];
        let has_outsiders = self.scene.people.iter().any(|person| !person.party);
        let fighting = if party && module.is_some() && has_outsiders {
            self.in_combat
        } else {
            self.in_combat
                || fighter.target.is_some()
                || matches!(
                    fighter.mind.task,
                    crate::combat::ai::Task::Engage | crate::combat::ai::Task::Chase
                )
                || fighter.combat_until > now
        };
        let fighting_fp = if self.rules_kotor {
            fighting && !fighter.covert.stealth
        } else {
            fighting
        };
        let has_fp = sheet.max_fp > 0 || sheet.force_levels.iter().any(|&count| count > 0);
        match self.fp_regeneration.filter(|_| has_fp) {
            // TSL's: its party's Force users alone regenerate, by its rule
            // (its other creatures never do). Under `rules.kotor`, out of
            // combat uses TSL's 90-second refill and stealth counts as OOC.
            Some(table) => {
                if party {
                    let percent = fighter.effects.sum(Modifies::FpRegen, now);
                    let rating = module.map_or(0, |module| {
                        module.force.rating(scale(origin, collision::UNIT))
                    });
                    let (force, fp) = (&mut fighter.force, &mut fighter.fp);
                    let step = (fighting_fp, percent, rating, over);
                    if self.rules_kotor {
                        force::regenerate_tsl_classic_with_rules(
                            force, fp, &sheet, table, step, self.msec, self.book,
                        );
                    } else {
                        force::regenerate_tsl_with_rules(
                            force, fp, &sheet, table, step, self.msec, self.book,
                        );
                    }
                }
            }
            None if self.rules_kotor && has_fp => {
                // K1 Classic (`rules.kotor`): only party members regenerate
                // Force points, using `regeneration.2da`'s `forceregen` column
                // with no cast pause, and stealth counts as out of combat.
                if party {
                    let rates = self
                        .k1_fp_regeneration
                        .unwrap_or(crate::script::K1ForceRegeneration::K1_SHIPPED);
                    let (force, fp) = (&mut fighter.force, &mut fighter.fp);
                    force::regenerate_k1_with_rules(
                        force,
                        fp,
                        &sheet,
                        rates,
                        (fighting_fp, over),
                        self.msec,
                        self.book,
                    );
                }
            }
            None => {
                // Under JA's rules, a saber special or flying saber holds JA's
                // shared Force pool; under Advanced combat, Stamina is its own
                // bar and saber moves or blocks never pause Force regeneration.
                let paused = fighter.force.pausing(now)
                    || (!duel && (fighter.saber.in_special() || fighter.saber.flying()));
                // In a KOTOR 1 fight a character with Force points regains
                // a flat rate a second (`force::combat_rate`). Stamina, and
                // stages that run no scripts, keep the out-of-combat refill.
                let (force, fp) = (&mut fighter.force, &mut fighter.fp);
                if has_fp && self.library.is_some() && fighting {
                    let percent = fighter.effects.sum(Modifies::FpRegen, now);
                    let rate = force::combat_rate_with_rules(&sheet, percent, self.book);
                    force::regenerate_fighting(force, fp, (pool, rate), paused, self.msec);
                } else {
                    force::regenerate_with_rules(
                        force,
                        fp,
                        (&sheet.feats, pool),
                        paused,
                        now,
                        self.book,
                    );
                }
            }
        }
        // Temporary Force points past the pool go when their effect ends;
        // temporary hit points too (a battle stim's own, the native rule's,
        // go with the stim).
        fighter.fp = fighter.fp.min(i32::from(pool) * 100 + over * 100);
        if fighter.pack.stim.is_none() {
            let vitality = fighter.effects.sum(Modifies::Vitality, now).max(0) * 100;
            fighter.pack.vitality = fighter.pack.vitality.min(vitality);
        }
        let force = fighter.force;
        let two_hands = two_handed_lightning(&sheet) || fighter.weapon_away(now);
        let slowed = fighter.effects.slowed_down(now);
        // KOTOR 2's Force Enlightenment casts Speed with its own row, so it
        // moves the caster as Speed does and adds nothing beside it.
        let speeding = force.speed_until > now || fighter.effects.scripted_speed(now);
        let mut speed = if speeding {
            self.book.force.speed.scale
        } else {
            1.0
        };
        if slowed {
            speed *= self.book.force_effects.slow.movement;
        }
        // Scripts' speed effects: percent more or less. The speed powers'
        // own (K1's +99 %) are JA's speed's while it runs: it moves the
        // caster (C10). KOTOR's pace puts them back
        // (`effects::kotor_multiplier`).
        speed *= fighter
            .effects
            .speed_factor_with_rules(now, !speeding, self.book);
        if force.raging(now) > 0 {
            speed *= self.book.force.rage.speed;
        } else if force.recover_until > now {
            speed *= self.book.force.rage.recover_speed;
        }
        if force
            .channel
            .is_some_and(|channel| channel.power == Power::Grip)
        {
            speed *= self.book.force.grip.gripping_scale;
        }
        if gripper.is_some() {
            speed *= self.book.force.grip.gripped_scale[usize::from(speeding)];
        }
        let body = &mut self.bodies[at];
        body.run_speed = self.book.movement.ground.base_speed * speed;
        body.gravity = if gripper.is_some_and(|grip| grip.level > 1) {
            0.0
        } else {
            self.book.movement.air.gravity
        };
        // A grip's victim clutches its throat while held (JA's choke, the
        // whole body once it is off the ground), as KOTOR's choked do.
        let choke = Some((Anim::BOTH_CHOKE3, body.ground.is_none()));
        // One covering its ears against a Force Scream raises its hands to
        // them (JA's sonic pain), then holds them there, with its whole body.
        let anims = &self.scene.level.anims;
        let ears = force.covering_ears_with_rules(now, self.book).map(|since| {
            let raise = anims.get(Anim::BOTH_SONICPAIN_START).length_ms();
            let raising = now < since + u64::try_from(raise).unwrap_or(0);
            let anim = if raising {
                Anim::BOTH_SONICPAIN_START
            } else {
                Anim::BOTH_SONICPAIN_HOLD
            };
            (anim, true)
        });
        let gesture = match (force.hand, force.channel) {
            _ if gripper.is_some() => choke,
            _ if ears.is_some() => ears,
            _ if self.force_cast_replaced => None,
            (Some((Gesture::Choke, _)), _) => choke,
            (Some((Gesture::Push, _)), _) => Some((Anim::BOTH_FORCEPUSH, false)),
            (Some((Gesture::Pull, _)), _) => Some((Anim::BOTH_FORCEPULL, false)),
            // The row's own clips show it (`Fighter::acting`).
            (Some((Gesture::Cast, _)), _) => None,
            // A character with no weapon in its hands casts lightning with
            // both hands.
            (None, Some(channel)) if channel.power == Power::Lightning => {
                let anim = if two_hands {
                    Anim::BOTH_FORCE_2HANDEDLIGHTNING_HOLD
                } else {
                    Anim::BOTH_FORCELIGHTNING_HOLD
                };
                Some((anim, false))
            }
            (None, Some(_)) => Some((Anim::BOTH_FORCEGRIP_HOLD, false)),
            (None, None) => None,
        };
        if let Some((anim, whole)) = gesture {
            motion::hold(body, anims, anim, whole, self.msec);
        }
    }
}

/// Whether a character has no weapon equipped in either hand. A creature's
/// own unarmed weapon counts as no weapon. A character with no weapon, or
/// with its weapon put away, casts lightning with both hands.
pub(crate) fn two_handed_lightning(sheet: &Sheet) -> bool {
    use crate::combat::sheet::Delivery;
    let [right, left] = &sheet.weapons;
    right.is_none_or(|weapon| weapon.delivery == Delivery::Unarmed) && left.is_none()
}
