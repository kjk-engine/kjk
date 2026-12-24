//! Shared combat world resources and deterministic targeting/geometry helpers
//! needed by `combat.bolts` and later extracted combat stages.

use crate::math::DetFloat as _;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::*;
use collision::{Body, Contents, UNIT};
use sim_core::SimId;

use crate::bulk::Bulk;
use crate::combat::damage::{FriendlyFire, Relation};
use crate::combat::fighter::Fighter;
use crate::combat::sheet::{PlayerSheet, Sheet, factions};
use crate::input::{Command, Seat};
use crate::level::CombatLevel;
use crate::math::scale;
use crate::motion::{MotionState, SOLE_Z};
use crate::muzzle::chest_of;
use crate::object::{
    Adjustments, Boarding, Object, ObjectData, ObjectKind, ObjectState, Repute, Side, Standing,
    TrapRow, relation, trap,
};
use crate::saber::{Blades, SaberRules};
use crate::step::{Avatar, BODY, Id, Placed, SABER, humanoid_space};

/// The seat whose player the party table's leader stands for: KOTOR's party is
/// the first player's.
pub const LEADER_SEAT: Seat = Seat(0);

/// What a shot stops at: the level and bodies (not the containment's player
/// clip).
pub const SHOT: Contents = Contents(Contents::SOLID.0 | Contents::BODY.0);

/// A door's half width and height (metres): what a fist or a blast meets of
/// it, matching `sim::target`'s pick volumes.
pub const DOOR_BODY: (f32, f32) = (
    ::rules::targeting::volumes::DOOR_RADIUS,
    ::rules::targeting::volumes::DOOR_HEIGHT,
);

/// A placeable's half width and height (metres): what a fist, bolt, or blast
/// meets of it, matching `sim::target`'s pick volumes.
pub const PLACEABLE_BODY: (f32, f32) = (
    ::rules::targeting::volumes::PLACEABLE_RADIUS,
    ::rules::targeting::volumes::PLACEABLE_HEIGHT,
);

/// Per-seat commands and view lag for the current tick, exposed below `sim`
/// without pulling `Action` or `TickInput` codecs into `sim_world`.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct SeatInputs {
    commands: Vec<(Seat, Command)>,
    views: Vec<(Seat, u16)>,
}

impl SeatInputs {
    /// Replaces commands and view lags from canonical sorted seat iterators
    /// while reusing the backing buffers.
    pub fn set_from(
        &mut self,
        commands: impl IntoIterator<Item = (Seat, Command)>,
        views: impl IntoIterator<Item = (Seat, u16)>,
    ) {
        self.commands.clear();
        self.commands.extend(commands);
        self.commands.sort_unstable_by_key(|(seat, _)| *seat);
        self.views.clear();
        self.views.extend(views);
        self.views.sort_unstable_by_key(|(seat, _)| *seat);
    }

    /// Inserts or updates a seat's command in canonical seat order.
    #[inline]
    pub fn insert(&mut self, seat: Seat, command: Command) {
        match self.commands.binary_search_by_key(&seat, |(s, _)| *s) {
            Ok(at) => self.commands[at].1 = command,
            Err(at) => self.commands.insert(at, (seat, command)),
        }
    }

    /// Returns `seat`'s command for this tick, if any.
    #[inline]
    pub fn get(&self, seat: Seat) -> Option<&Command> {
        let at = self
            .commands
            .binary_search_by_key(&seat, |(s, _)| *s)
            .ok()?;
        Some(&self.commands[at].1)
    }

    /// Returns `seat`'s view lag (ms), or `0` when none was reported.
    #[inline]
    pub fn view_lag(&self, seat: Seat) -> u16 {
        self.views
            .binary_search_by_key(&seat, |(s, _)| *s)
            .ok()
            .map_or(0, |at| self.views[at].1)
    }
}

/// Action-bar combat actions consumed by extracted pre-motion combat stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatAction {
    PickStance {
        whom: SimId,
        set: u8,
    },
    Feat {
        hand: u8,
        line: crate::combat::bar::FeatLine,
    },
}

/// Per-tick combat actions from seats, synced from `Inputs` at step start.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct SeatActions(pub Vec<(Seat, CombatAction)>);

/// Thin conversation-participant view synced from `Talking` in `scene::hold`,
/// so combat stages below `sim` can test scene participation without depending
/// on `script::dialogue::Told`.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct ConversationHold {
    /// Sorted, deduplicated IDs of every entity taking part in an active
    /// conversation (`Told::with`).
    pub speakers: Vec<SimId>,
}

impl ConversationHold {
    /// Whether `id` takes part in a conversation under way (`Told::with`).
    #[inline]
    pub fn talks(&self, id: SimId) -> bool {
        !self.speakers.is_empty() && self.speakers.binary_search(&id).is_ok()
    }
}

/// Whether a conversation holds the world this step (`world::scene::hold`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SceneHeld {
    pub world: bool,
    /// Number of world-holding conversations started so far
    /// (`Snapshot::world_conversations`).
    pub world_conversations: u32,
    /// The host's two bodies (`host_bodies`), as conversations count who takes
    /// part in them (`None` when invalid / absent).
    pub host: [Option<SimId>; 2],
}

impl SceneHeld {
    /// Whether `id` plays by KOTOR's scene rules (S1, S4) using the thin
    /// [`ConversationHold`] view.
    #[inline]
    pub fn in_scene(&self, hold: &ConversationHold, id: SimId) -> bool {
        self.world || hold.talks(id)
    }

    /// The saber rules `id` plays by: the session's (`rules`), or `Ja` while
    /// `id` is in a scene.
    #[inline]
    pub fn saber_rules_held(
        &self,
        hold: &ConversationHold,
        id: SimId,
        rules: SaberRules,
    ) -> SaberRules {
        if self.in_scene(hold, id) {
            SaberRules::Ja
        } else {
            rules
        }
    }
}

/// Body of the companion currently leading the party (`world::lent`).
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyLeader(pub Option<SimId>);

/// Script faction-reputation adjustments (`script::State::reputation`).
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct FactionReputation(pub Arc<Adjustments>);

/// Script faction overrides on doors and placeables (`script::State::factions`).
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct BashableRegard(pub BTreeMap<u32, u8>);

/// Mine `SimId`s currently placed on door or placeable locks
/// (`script::State::door_mines`), which players' blaster bolts leave alone.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct ShootableMines(pub BTreeSet<u32>);

/// Minimal view of a pending `CutsceneAttack` / `EffectAssuredHit` strike
/// needed by `combat.bolts::scripted_hit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneStrike {
    pub by: SimId,
    pub target: SimId,
    pub amount: u16,
    pub answer: u16,
    pub landed: bool,
}

/// Pending scripted strikes and passive cutscene-attack intents visible to
/// extracted combat stages (`combat.fire`, `combat.bolts`). Indices removed
/// during `combat.bolts` are recorded in `removed` (in removal order) so `sim`
/// replays the exact same removals onto `scripts.state.strikes` before scripts
/// run.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct SceneStrikes {
    pub entries: Vec<SceneStrike>,
    pub removed: Vec<usize>,
    /// Entity IDs whose `scripts.state.intents` entry has `passive == true`.
    pub passive_intents: BTreeSet<SimId>,
}

impl SceneStrikes {
    /// Whether `id` is executing a passive cutscene attack or has a waiting
    /// scripted strike.
    #[inline]
    pub fn is_scripted_shooter(&self, id: SimId) -> bool {
        self.passive_intents.contains(&id) || self.entries.iter().any(|strike| strike.by == id)
    }

    /// Removes the first landed strike matching `(by, target)` and returns it,
    /// recording its index for replay onto `scripts.state.strikes`.
    pub fn take_landed(&mut self, by: SimId, target: SimId) -> Option<SceneStrike> {
        let index = self
            .entries
            .iter()
            .position(|strike| strike.by == by && strike.target == target && strike.landed)?;
        let strike = self.entries.remove(index);
        self.removed.push(index);
        Some(strike)
    }
}

/// A scripted grenade / item impact cast queued by `combat.bolts` for the
/// scripts stage (`StoryScripts`), without referencing `script_ncs::ObjectId`.
#[derive(Debug, Clone, PartialEq)]
pub struct SpellCast {
    pub caster: SimId,
    pub row: u16,
    pub target: Option<SimId>,
    pub at: [f32; 3],
    pub caught: Vec<SimId>,
    pub from_item: bool,
}

/// Impact casts emitted by extracted combat stages this step and drained by
/// `sim::world::scripts` in canonical stage order.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct Casts(pub Vec<SpellCast>);

/// One spell-cast-at notification emitted by powers or thrown sabers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellAt {
    pub caster: SimId,
    pub target: SimId,
    pub row: u16,
    pub harmful: bool,
}

/// Authority-only spell-cast-at notifications consumed by `StoryScripts`.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct SpellsAt(pub Vec<SpellAt>);

/// The body of character `id` standing as `player` is (metres): what shots,
/// blades and uses meet.
#[inline]
pub fn body(id: SimId, player: &MotionState, bulk: Option<&Bulk>) -> Body {
    body_with(id, player, bulk, &::rules::DEFAULTS)
}

/// [`body`] reading a live [`rules::RuleBook`].
#[inline]
pub fn body_with(
    id: SimId,
    player: &MotionState,
    bulk: Option<&Bulk>,
    rules: &::rules::RuleBook,
) -> Body {
    let [x, y, z] = player.origin;
    let sole_z = rules.movement.body.sole_z;
    let (min, max) = match bulk {
        Some(bulk) => bulk.placed(scale([x, y, z + sole_z], UNIT), player.view[1]),
        None => {
            let half = rules.movement.body.half_width;
            (
                scale([x - half, y - half, z + sole_z], UNIT),
                scale([x + half, y + half, z + player.maxs_z], UNIT),
            )
        }
    };
    Body {
        entity: id.0 | BODY,
        min,
        max,
        contents: Contents::BODY,
    }
}

/// The horizontal centre and radius of `body` in JA units.
#[inline]
pub fn round_of(body: &Body) -> ([f32; 2], f32) {
    (
        [
            (body.min[0] + body.max[0]) * 0.5 / UNIT,
            (body.min[1] + body.max[1]) * 0.5 / UNIT,
        ],
        (body.max[0] - body.min[0]) * 0.5 / UNIT,
    )
}

/// Where `facts`' model is drawn, if it is not posed as JA's player (`body`).
#[inline]
pub fn bulk_of(facts: Option<&ObjectData>) -> Option<&Bulk> {
    facts?.body.as_ref()?.bulk.as_ref()
}

/// `bulk_of` an object's facts.
#[inline]
pub fn object_bulk(object: Option<&Object>) -> Option<&Bulk> {
    bulk_of(object?.facts.as_deref())
}

/// A character's personal space (metres), read from its facts.
#[inline]
pub fn personal_space_of(facts: Option<&ObjectData>) -> f32 {
    humanoid_space(facts.map_or(0.0, |facts| facts.personal_space))
}

/// Whether a character is in the party: a player, or a companion of one
/// (`Mind::leader`).
#[inline]
pub fn in_party(avatar: Option<&Avatar>, fighter: &Fighter) -> bool {
    avatar.is_some() || fighter.mind.leader.is_some()
}

/// A character's sheet: a player's own, or one a creature's equipment changed;
/// else a creature's from its facts (a commoner's when they could not be read).
#[inline]
pub fn sheet_of(sheet: Option<&PlayerSheet>, object: Option<&Object>) -> Sheet {
    match (sheet, object) {
        (Some(sheet), _) => sheet.0,
        (None, Some(object)) => object
            .facts
            .as_ref()
            .and_then(|facts| facts.sheet)
            .unwrap_or_else(Sheet::commoner),
        (None, None) => Sheet::commoner(),
    }
}

/// The faction a character fights for: the one a script set, else its sheet's.
#[inline]
pub fn faction_of(fighter: &Fighter, sheet: &Sheet) -> u8 {
    fighter.faction.unwrap_or(sheet.faction)
}

/// A character as `object::relation` reads it.
#[inline]
pub fn side_of(id: SimId, avatar: Option<&Avatar>, fighter: &Fighter, sheet: &Sheet) -> Side {
    Side {
        id: id.0,
        faction: faction_of(fighter, sheet),
        party: in_party(avatar, fighter),
    }
}

/// The body seat `seat`'s commands act through: its own, or for the leader's
/// seat the companion leading the party (`lent`).
#[inline]
pub fn acting_body(seat: Seat, own: SimId, lent: Option<SimId>) -> SimId {
    lent.filter(|_| seat == LEADER_SEAT).unwrap_or(own)
}

/// The seat whose commands act through the body `id`, if a seat's do.
#[inline]
pub fn keyed_by(avatar: Option<Seat>, id: SimId, lent: Option<SimId>) -> Option<Seat> {
    if lent == Some(id) {
        return Some(LEADER_SEAT);
    }
    avatar.filter(|seat| !(*seat == LEADER_SEAT && lent.is_some()))
}

/// Whether a seat plays the body `id`, which carries `avatar`.
#[inline]
pub fn played(id: SimId, avatar: Option<&Avatar>, lent: Option<SimId>) -> bool {
    keyed_by(avatar.map(|avatar| avatar.0), id, lent).is_some()
}

/// What a blast may reach of one thing (units): its chest, what the blast must
/// see and pushes away, and the height of its body's bottom.
#[derive(Debug, Clone, Copy)]
pub struct Reached {
    pub id: SimId,
    pub chest: [f32; 3],
    pub bottom: f32,
}

impl Reached {
    /// A creature's body (`chest_of`): from its soles, or the bottom of its
    /// model's box, up to its chest.
    #[inline]
    pub fn body(id: SimId, player: &MotionState, bulk: Option<&Bulk>) -> Reached {
        let chest = chest_of(player, bulk);
        let soles = player.origin[2] + SOLE_Z;
        let bottom = soles + bulk.map_or(0.0, |bulk| bulk.min[2] / UNIT);
        Reached {
            id,
            chest,
            bottom: bottom.fmin(chest[2]),
        }
    }

    /// A thing reached at one point (a placeable's middle).
    #[inline]
    pub fn point(id: SimId, at: [f32; 3]) -> Reached {
        Reached {
            id,
            chest: at,
            bottom: at[2],
        }
    }
}

/// What shots meet: the living bodies, by entity number, and the same without
/// the party's.
pub struct Targets {
    all: Vec<Body>,
    outside: Vec<Body>,
    party: Vec<SimId>,
    /// What the shots of somebody meet whose crew boards a ship or is boarded, by rising
    /// number. Those are the bodies outside of the party and the enemies in it.
    boarding: Vec<(SimId, Vec<Body>)>,
    friendly_fire: FriendlyFire,
}

impl Targets {
    /// From each actor's id, movement, bulk, life, and party membership.
    pub fn of<'a>(
        friendly_fire: FriendlyFire,
        actors: impl Iterator<Item = (SimId, &'a MotionState, Option<&'a Bulk>, bool, bool)>,
    ) -> Targets {
        Targets::of_bodies(
            friendly_fire,
            actors.map(|(id, player, bulk, alive, party)| {
                (id, alive.then(|| body(id, player, bulk)), party)
            }),
        )
    }

    /// From each character's id, body (if alive), and party membership.
    pub fn of_bodies(
        friendly_fire: FriendlyFire,
        actors: impl Iterator<Item = (SimId, Option<Body>, bool)>,
    ) -> Targets {
        let mut targets = Targets {
            all: Vec::new(),
            outside: Vec::new(),
            party: Vec::new(),
            boarding: Vec::new(),
            friendly_fire,
        };
        for (id, body, party) in actors {
            if party {
                targets.party.push(id);
            }
            if let Some(body) = body {
                targets.all.push(body);
                if !party {
                    targets.outside.push(body);
                }
            }
        }
        targets.all.sort_by_key(|body| body.entity);
        targets.outside.sort_by_key(|body| body.entity);
        targets.party.sort();
        targets
    }

    /// The same while crews board each other's ships. Two characters of the party can hurt
    /// each other when they are in crews that fight for a ship.
    pub fn with_boardings(mut self, boardings: &[Boarding]) -> Targets {
        let crews = boardings.iter().flat_map(|boarding| &boarding.crews);
        let mut all: Vec<u32> = crews.flatten().copied().collect();
        all.sort_unstable();
        all.dedup();
        self.boarding = (all.into_iter())
            .map(|who| {
                let is_met = |body: &&Body| {
                    let id = body.entity & !BODY;
                    self.party.binary_search(&SimId(id)).is_err()
                        || (boardings.iter()).any(|boarding| boarding.parts(who, id))
                };
                (
                    SimId(who),
                    self.all.iter().filter(is_met).copied().collect(),
                )
            })
            .collect();
        self
    }

    /// What the shots of `shooter` meet when its crew fights for a ship.
    fn boarded(&self, shooter: SimId) -> Option<&[Body]> {
        let at = self.boarding.binary_search_by_key(&shooter, |(id, _)| *id);
        Some(&self.boarding[at.ok()?].1)
    }

    /// Whether `shooter`'s shots may meet `target`'s body or blade.
    #[inline]
    pub fn meets(&self, shooter: SimId, target: SimId) -> bool {
        let both = [shooter, target];
        let of_party = (both.iter()).all(|id| self.party.binary_search(id).is_ok());
        let is_boarded = || {
            let met = self.boarded(shooter).unwrap_or_default();
            met.iter().any(|body| body.entity & !BODY == target.0)
        };
        self.friendly_fire != FriendlyFire::Off || !of_party || is_boarded()
    }

    /// The bodies `shooter`'s shots meet.
    #[inline]
    pub fn met_by(&self, shooter: SimId) -> &[Body] {
        if self.friendly_fire == FriendlyFire::Off && self.party.binary_search(&shooter).is_ok() {
            self.boarded(shooter).unwrap_or(&self.outside)
        } else {
            &self.all
        }
    }
}

/// Whom a shot may stop on: its shooter's foes, the one its shooter's mind
/// attacks, and the party's own when friendly fire lets `Targets::met_by` keep
/// them.
pub struct Sides {
    of: Vec<(Side, Option<SimId>)>,
    foes: Vec<(u32, u32)>,
}

impl Sides {
    pub fn of(
        repute: Option<&Repute>,
        adjusted: &Adjustments,
        actors: impl Iterator<Item = (Side, Option<SimId>)>,
    ) -> Sides {
        let mut of: Vec<_> = actors.collect();
        of.sort_by_key(|(side, _)| side.id);
        let standing = repute.map(|repute| repute.with(adjusted));
        let foes = of
            .iter()
            .flat_map(|(a, _)| of.iter().map(move |(b, _)| (*a, *b)))
            .filter(|(a, b)| relation(standing, *a, *b) == Relation::Hostile)
            .map(|(a, b)| (a.id, b.id))
            .collect();
        Sides { of, foes }
    }

    /// Builds `Sides` directly from actor components, the level's reputation
    /// table, and script reputation adjustments.
    pub fn of_actors<'a>(
        repute: Option<&Repute>,
        adjusted: &Adjustments,
        actors: impl Iterator<
            Item = (
                SimId,
                Option<&'a Avatar>,
                Option<&'a Object>,
                Option<&'a PlayerSheet>,
                &'a crate::combat::Fighting,
            ),
        >,
    ) -> Sides {
        Sides::of(
            repute,
            adjusted,
            actors.map(|(id, avatar, object, sheet, fighting)| {
                let fighter = &fighting.0;
                (
                    side_of(id, avatar, fighter, &sheet_of(sheet, object)),
                    fighter.target,
                )
            }),
        )
    }

    #[inline]
    pub fn side(&self, id: SimId) -> Option<&(Side, Option<SimId>)> {
        let at = self
            .of
            .binary_search_by_key(&id.0, |(side, _)| side.id)
            .ok()?;
        Some(&self.of[at])
    }

    /// Whether `shooter`'s shots may stop on `target`'s body or blade.
    #[inline]
    pub fn meets(&self, shooter: SimId, target: SimId) -> bool {
        let Some(&(from, aim)) = self.side(shooter) else {
            return true;
        };
        self.side(target).is_none_or(|&(to, _)| {
            aim == Some(target)
                || (from.party && to.party)
                || self.foes.binary_search(&(from.id, to.id)).is_ok()
        })
    }

    /// Of `bodies` (`Targets::met_by`'s), those `shooter`'s shot may stop on.
    pub fn met(&self, shooter: SimId, bodies: &[Body]) -> Vec<Body> {
        bodies
            .iter()
            .filter(|body| self.meets(shooter, SimId(body.entity & !BODY)))
            .copied()
            .collect()
    }
}

impl Blades {
    /// The lit saber boxes in `self` that `owner`'s bolt may clip against.
    #[inline]
    pub fn bodies_for<'a>(
        &'a self,
        owner: SimId,
        targets: &'a Targets,
        sides: &'a Sides,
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

/// What `shooter`'s shot stops on: `creatures`, hostile lit saber boxes (when
/// `blades` is given), and, when `player` is true, bashable placeables and
/// (unless `scripted`) shootable `mines`.
pub fn shot_targets(
    creatures: &[Body],
    blades: Option<&Blades>,
    (targets, sides): (&Targets, &Sides),
    shooter: SimId,
    (player, scripted): (bool, bool),
    bashable: &[Body],
    mines: &[Body],
) -> Vec<Body> {
    let mut out = creatures.to_vec();
    if let Some(blades) = blades {
        out.extend(blades.bodies_for(shooter, targets, sides));
    }
    if player {
        out.extend(bashable.iter().cloned());
        if !scripted {
            out.extend(mines.iter().copied());
        }
    }
    out.sort_by_key(|body| body.entity);
    out
}

#[inline]
fn hostile_placeable(facts: &ObjectData, state: &ObjectState) -> bool {
    facts.kind == ObjectKind::Placeable && facts.toughness.hostile && !state.broken(facts)
}

/// Whether the party attacks `facts`, locked or not: a placeable of a
/// `hostile` appearance whose faction now (`faction`, as scripts leave it) the
/// player regards as hostile in `standing`.
#[inline]
pub fn attackable(
    facts: &ObjectData,
    state: &ObjectState,
    faction: u8,
    standing: Option<Standing>,
) -> bool {
    hostile_placeable(facts, state)
        && standing.is_some_and(|standing| standing.hostile(factions::PLAYER, faction))
}

/// How the party regards the area's objects now: the standings as scripts left
/// them, and the factions scripts gave doors and placeables.
#[derive(Clone, Copy)]
pub struct Regard<'a> {
    standing: Option<Standing<'a>>,
    factions: &'a BTreeMap<u32, u8>,
}

impl<'a> Regard<'a> {
    #[inline]
    pub fn of(
        repute: Option<&'a Repute>,
        adjusted: &'a Adjustments,
        factions: &'a BTreeMap<u32, u8>,
    ) -> Regard<'a> {
        Regard {
            standing: repute.map(|repute| repute.with(adjusted)),
            factions,
        }
    }

    /// Whether the party attacks `id`, its faction as scripts leave it.
    #[inline]
    pub fn attacks(&self, id: SimId, facts: &ObjectData, state: &ObjectState) -> bool {
        let faction = self.factions.get(&id.0).copied().unwrap_or(facts.faction);
        attackable(facts, state, faction, self.standing)
    }

    /// Whether a party member's blow meets `object`.
    #[inline]
    pub fn meets(&self, id: SimId, object: &Object) -> bool {
        (object.facts.as_deref()).is_some_and(|facts| {
            object.state.bashable(facts) || self.attacks(id, facts, &object.state)
        })
    }
}

/// Each object a party member's blow meets among `objects`, in id order.
pub fn bashable_objects<'a>(
    objects: impl Iterator<Item = (&'a Id, &'a Object)>,
    regard: Regard,
) -> Vec<(u32, SimId)> {
    let mut all: Vec<(u32, SimId)> = objects
        .filter(|(id, object)| regard.meets(id.0, object))
        .map(|(id, object)| (object.index, id.0))
        .collect();
    all.sort_by_key(|(_, id)| *id);
    all
}

/// The bodies of what a party member's blow meets among `objects` (metres, in
/// id order).
pub fn object_bodies<'a>(
    objects: impl Iterator<Item = (&'a Id, &'a Object)>,
    regard: Regard,
) -> Vec<Body> {
    object_bodies_where(objects, |id, object, _| regard.meets(id, object))
}

/// The bodies of every one of `objects` there is (metres, in id order).
pub fn placeable_bodies<'a>(objects: impl Iterator<Item = (&'a Id, &'a Object)>) -> Vec<Body> {
    object_bodies_where(objects, |_, _, _| true)
}

fn object_bodies_where<'a>(
    objects: impl Iterator<Item = (&'a Id, &'a Object)>,
    keep: impl Fn(SimId, &Object, &ObjectData) -> bool,
) -> Vec<Body> {
    let mut all: Vec<Body> = objects
        .filter_map(|(id, object)| {
            let facts = object.facts.as_deref()?;
            keep(id.0, object, facts).then_some(())?;
            let (half, height) = if object.kind == ObjectKind::Door {
                DOOR_BODY
            } else {
                PLACEABLE_BODY
            };
            let [x, y, z] = facts.position;
            Some(Body {
                entity: id.0.0 | BODY,
                min: [x - half, y - half, z],
                max: [x + half, y + half, z + height],
                contents: Contents::BODY,
            })
        })
        .collect();
    all.sort_by_key(|body| body.entity);
    all
}

/// Where a body is in the middle (units, as characters' places are).
#[inline]
pub fn object_middle(body: &Body) -> [f32; 3] {
    std::array::from_fn(|i| (body.min[i] + body.max[i]) * 0.5 / UNIT)
}

/// Whether a player's blaster bolt sets off a mine (`world::traps::shot`).
pub fn trap_shootable(
    bits: u8,
    on_lock: bool,
    own_script: Option<&str>,
    row: Option<&TrapRow>,
) -> bool {
    let Some(row) = row.filter(|row| !row.kit.is_empty() && !row.script.is_empty()) else {
        return false;
    };
    let standard = own_script.is_none_or(|script| {
        script.is_empty() || script == "default" || script.eq_ignore_ascii_case(&row.script)
    });
    bits & trap::PARTY_SEES != 0 && bits & trap::DISABLED == 0 && !on_lock && standard
}

/// The box a bolt meets of a mine whose middle is `middle` (metres).
#[inline]
pub fn trap_shot_box(middle: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    trap_shot_box_with_rules(middle, &::rules::DEFAULTS)
}

/// [`trap_shot_box`] reading a live [`rules::RuleBook`].
#[inline]
pub fn trap_shot_box_with_rules(
    middle: [f32; 3],
    book: &::rules::RuleBook,
) -> ([f32; 3], [f32; 3]) {
    let [x, y, z] = middle;
    let shooting = &book.traps.shooting;
    let (half, height) = (shooting.radius_m, shooting.height_m);
    ([x - half, y - half, z], [x + half, y + half, z + height])
}

/// The boxes of the mines in `mines` that a player's shot can set off now, in
/// entity order.
pub fn shootable_mine_bodies_with_rules<'a>(
    level: &CombatLevel,
    mines_on_locks: &ShootableMines,
    mines: impl Iterator<Item = (&'a Id, &'a Object, &'a Placed)>,
    book: &::rules::RuleBook,
) -> Vec<Body> {
    let table = &level.traps[..];
    let mut out: Vec<Body> = mines
        .filter(|(_, object, _)| object.kind == ObjectKind::Trigger)
        .filter_map(|(id, object, placed)| {
            let facts = object.facts.as_deref()?;
            if facts.kind != ObjectKind::Trigger {
                return None;
            }
            let found = facts.trap.as_ref()?;
            let on_lock = mines_on_locks.0.contains(&id.0.0);
            let own = facts
                .scripts
                .iter()
                .find(|(hook, _)| hook == "OnTrapTriggered")
                .map(|(_, script)| script.as_str());
            trap_shootable(
                object.state.trap,
                on_lock,
                own,
                table.get(usize::from(found.row)),
            )
            .then_some(())?;
            let middle = level.floor_middle(&facts.geometry, placed.0);
            let (min, max) = trap_shot_box_with_rules(middle, book);
            Some(Body {
                entity: id.0.0 | BODY,
                min,
                max,
                contents: Contents::BODY,
            })
        })
        .collect();
    out.sort_by_key(|body| body.entity);
    out
}

/// The single body controlled by `seat`: for the leader's seat, the companion
/// leading the party (`lent`) when present in `avatars`, otherwise the body
/// carrying `Avatar(seat)`; for any other seat, the body carrying
/// `Avatar(seat)`.
#[inline]
pub fn body_of(
    seat: Seat,
    avatars: impl IntoIterator<Item = (SimId, Option<Seat>)>,
    lent: Option<SimId>,
) -> Option<SimId> {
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
    if seat == LEADER_SEAT && lent_present {
        lent
    } else {
        own
    }
}

/// The unique seat controlling `body`, if any (the inverse of [`body_of`]).
#[inline]
pub fn seat_of(
    body: SimId,
    avatars: impl IntoIterator<Item = (SimId, Option<Seat>)> + Clone,
    lent: Option<SimId>,
) -> Option<Seat> {
    let candidate = if lent == Some(body) {
        Some(LEADER_SEAT)
    } else {
        avatars
            .clone()
            .into_iter()
            .find_map(|(id, avatar)| (id == body).then_some(avatar)?)
    }?;
    (body_of(candidate, avatars, lent) == Some(body)).then_some(candidate)
}
