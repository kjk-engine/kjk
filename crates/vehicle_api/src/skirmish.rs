//! Fights between AI pilots that no player sees, worked out without a craft.
//!
//! A [`CombatProfile`] says what a ship with its pilot can do. A [`Skirmish`] lets two groups
//! of such ships fight in steps of a second. It does not know where the ships are. It knows
//! only who attacks whom, and how many points such an attack takes away in a second on
//! average. The pilots choose with the same function as in the full simulation
//! ([`crate::PilotModel::decide`]).
//!
//! How well one ship hits another comes from the record `duel` of the two. The numbers there
//! were measured in full fights. A pilot without a record uses that of another pilot in the same
//! ship. When nobody has measured the ship, its numbers are estimated from its parts and from its
//! pilot.
//!
//! A full fight goes like this, and so does a quick one:
//!
//! 1. The groups meet head on and pass each other ([`PASS_S`]).
//! 2. All ships turn around, and nobody hits anything for a while ([`Aim::turn_s`]).
//! 3. Every ship flies one attack run after the other. The hits of a run come within a few
//!    seconds, and the pauses between the runs are almost regular ([`Hits`]).
//!
//! These things decide who wins:
//!
//! - The ships of a group mostly attack the same enemy. Now and then a whole group turns on
//!   another enemy, or a single ship loses sight of its target ([`Aim::keeps_s`]).
//! - When a ship turns on its attacker, both meet head on once and hit each other
//!   ([`Aim::meet_s`]). After that they circle and hardly hit at all.
//! - A ship is hit most often while it fights with somebody else ([`Attack::Busy`]).
//! - Turrets hit mostly the enemies that are on an attack run against their ship. They also
//!   fire at other enemies than the pilot ([`Attack::Beside`]).

use std::sync::Arc;

use rules::RuleBook;
use sim_core::math::{fclamp, fmax, fmin};
use sim_core::{InternId, SimRng};
use sim_world::craft::{Cargo, Choice, CraftState, Load};

use crate::catalog::{PilotDef, VehicleCatalog, VehicleDef};
use crate::choice::{ChoiceAsk, Situation, choices};
use crate::damage::{MOST_SIDES, Shield};
use crate::pilot::PilotRules;
use crate::power::PartRules;
use crate::records::{ArmourClass, DuelRecord, HitsRecord};

/// How far apart the leaders of the two groups are at the start, in metres.
pub const APART_M: f32 = 3_000.0;

/// The groups pass each other after so many seconds.
pub const PASS_S: u32 = 8;

/// The hits of the first so many seconds belong to the pass.
pub const BACK_S: u32 = 14;

/// So many seconds after a ship has turned on its attacker, the two circle each other.
pub const TURN_S: u32 = 15;

/// Two hits that are farther apart than so many milliseconds belong to two attack runs.
pub const RUN_MS: u64 = 5_000;

/// A ship that flees has got away when every enemy is farther away than this, in metres.
pub const GONE_M: f32 = 10_000.0;

/// How far away the enemies of a ship are in the middle of a fight, in metres.
const NEAR_M: f32 = 1_000.0;

/// So many ships attack the same enemy while there are others.
const ATTACKERS: usize = 2;

/// The engines of so many ships break when less than the share [`LAME_HULL`] of the hull is
/// left. Then they do not get away any longer.
const LAME: f32 = 0.15;
const LAME_HULL: f32 = 0.25;

/// A whole ship takes so many times as many points away as the records say, because they were
/// measured with worn ships too. Hits break the guns of some ships ([`BREAKS`]). Such a ship
/// has lost the share [`WORN`] of its fire when none of its hull is left.
const FRESH: f32 = 1.1;
const BREAKS: f32 = 0.5;
const WORN: f32 = 0.7;

/// So many ships are never found again when they are the last of their side and most of their
/// hull is gone. They fly at the edge of what the enemies see, and nobody hits anybody. Such
/// a fight has no winner. Only a pilot who would flee does that.
const HIDES: f32 = 0.04;

/// A function of a mod that chooses for pilots gets the shares of a fight in so many steps.
const SHARES: f32 = 64.0;

/// The share of the attack runs that end in each second after their target began to flee.
const SHAKES_OFF: f32 = 0.3;

/// Two ships that attack each other fly at each other, so both of them hit at the same time.
/// A ship begins an attack run so many times as often while its enemy is on one against it.
const HEAD_ON: f32 = 25.0;

/// A ship with turrets turns too slowly to fly at others. It waits until they come. This is
/// the chance that it hits one in a second who does not attack it now.
const WAITS: f32 = 0.1;

/// How often ships lose sight of the enemy that they attack, compared with [`Aim::keeps_s`].
/// The first number of a row is for how many seconds the attack goes on at most. The second
/// one counts while there are several enemies. The third one counts for the last enemy, which
/// the ships hardly lose any more when they have attacked it for a while.
const LOSES: [(u32, f32, f32); 5] = [
    (10, 0.2, 0.05),
    (20, 1.4, 1.9),
    (30, 1.0, 0.8),
    (150, 1.1, 0.2),
    (u32::MAX, 1.1, 0.03),
];

/// The share of the cases in which all ships that attack an enemy lose sight of it at the same
/// moment. Then they turn on another one. Otherwise only the last one of them does, because
/// the enemy is too far away from the leader of its squad.
const TOGETHER: f32 = 0.6;

/// The enemies are as far away from the ships as the ships from them. So in this share of the
/// cases the enemy and those that attack the same ship lose sight of it too.
const BOTH: f32 = 0.35;

/// Such a ship follows its leader for so many seconds and attacks nobody.
const FOLLOWS_S: u32 = 8;

/// The share of the runs that hit the front of a ship, by [`Attack`].
const FRONT: [f32; ATTACKS] = [0.5, 0.92, 0.9, 0.95, 0.3, 0.65, 0.65];

/// The share of those runs that hit the left or the right of a ship with four shields.
const ACROSS: f32 = 0.3;

/// How an attack stands. The pilots hit more often or less often because of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attack {
    /// The target attacks somebody who does not attack it, or nobody. It flies straight on.
    Open = 0,
    /// The target has just turned on the ship that attacks it.
    Held = 1,
    /// The ship has just turned on a target that attacked it already.
    Late = 2,
    /// Both have attacked each other for a while, or both began at the same moment.
    Duel = 3,
    /// The target flees.
    Chase = 4,
    /// The turrets fire at an enemy that is not the target of the ship.
    Beside = 5,
    /// The target and another ship attack each other, and so it turns all the time.
    Busy = 6,
}

/// How many sizes of attack runs a record has.
pub const SIZES: usize = 5;

/// The sizes of the attack runs of ships that nobody has measured. They are 1 on average.
const RUNS: [f32; SIZES] = [0.3, 0.6, 0.9, 1.25, 1.95];

/// How many kinds of [`Attack`] there are.
pub const ATTACKS: usize = 7;

impl Attack {
    /// How the attack on an enemy stands that attacks the ship too. The ship began `own_ms`
    /// ago, and the enemy `back_ms` ago.
    pub fn mutual(own_ms: u64, back_ms: u64) -> Self {
        let is_fresh = own_ms.min(back_ms) < u64::from(TURN_S) * 1_000;
        match is_fresh {
            true if own_ms < back_ms => Self::Late,
            true => Self::Held,
            false => Self::Duel,
        }
    }
}

/// What became of a ship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fate {
    #[default]
    Fights,
    /// It is out of action.
    Down,
    Fled,
    Surrendered,
}

/// A ship at the end of a fight.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShipEnd {
    pub fate: Fate,
    /// The share of the hull that it has left.
    pub hull: f32,
    /// How long it took part, in seconds.
    pub until_s: f32,
    /// It has thrown its cargo away.
    pub has_dropped: bool,
    pub has_called: bool,
}

/// How often the shots of an attack hit.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hits {
    /// How many points they take away in a second, before the shields and the armour. For
    /// the pass at the start, it is how many points a ship takes away in all of it.
    pub points: f32,
    /// How many points a single hit takes away.
    pub hit: f32,
    /// How many points an attack run takes away. Each of these sizes is as likely as the
    /// others.
    pub runs: [f32; SIZES],
    /// How long a run of each size takes, in seconds.
    pub lasts: [f32; SIZES],
}

impl From<&HitsRecord> for Hits {
    fn from(record: &HitsRecord) -> Self {
        Self {
            points: record.points,
            hit: record.hit,
            runs: record.runs,
            lasts: record.lasts,
        }
    }
}

impl Hits {
    /// The same when `share` of the points hit.
    fn worse(self, share: f32) -> Self {
        Self {
            points: self.points * share,
            runs: self.runs.map(|run| fmax(run * share, self.hit)),
            ..self
        }
    }

    /// How many points a run takes away on average.
    pub fn run(&self) -> f32 {
        self.runs.iter().sum::<f32>() / SIZES as f32
    }

    /// How long a run takes on average, in seconds.
    fn last(&self) -> f32 {
        self.lasts.iter().sum::<f32>() / SIZES as f32
    }

    /// How many points a new run takes away, and how many of them in a second.
    fn roll(&self, dice: &mut SimRng) -> (f32, f32) {
        let nth = dice.below(SIZES as u32) as usize;
        (self.runs[nth], self.runs[nth] / fmax(self.lasts[nth], 0.05))
    }

    /// The share of the pause between two runs that goes by in a second.
    fn pause(&self) -> f32 {
        if self.points <= 0.0 || self.hit <= 0.0 {
            return 0.0;
        }
        let run = fmax(self.run(), self.hit);
        1.0 / fmax(run / self.points - self.last(), 1.0)
    }

    /// The share of the seconds in which a run goes on.
    fn share(&self) -> f32 {
        let run = fmax(self.run(), self.hit);
        fclamp((self.last() + 1.0) * self.points / fmax(run, 1.0), 0.0, 1.0)
    }
}

/// How well a ship hits another one.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Aim {
    pub pass: Hits,
    /// How long a ship needs from the start until its first attack run after the pass, in
    /// seconds.
    pub turn_s: f32,
    /// How many seconds after one of two ships has turned on the other one they meet.
    pub meet_s: f32,
    /// How many seconds a ship keeps its target in sight on average, while both fight.
    pub keeps_s: f32,
    /// By [`Attack`]. For [`Attack::Held`] and [`Attack::Late`], the points are those of the
    /// whole meeting and not of a second.
    pub attack: [Hits; ATTACKS],
}

impl Aim {
    /// All of its numbers, each with the name of the field in the record.
    pub fn named(&self) -> [(&'static str, Hits); ATTACKS + 1] {
        let of = |attack: Attack| self.attack[attack as usize];
        [
            ("pass", self.pass),
            ("open", of(Attack::Open)),
            ("busy", of(Attack::Busy)),
            ("held", of(Attack::Held)),
            ("late", of(Attack::Late)),
            ("duel", of(Attack::Duel)),
            ("chase", of(Attack::Chase)),
            ("beside", of(Attack::Beside)),
        ]
    }
}

impl Aim {
    /// The same when `share` of the points hit. With more than 1 it is better.
    fn worse(self, share: f32) -> Self {
        Self {
            pass: self.pass.worse(share),
            attack: self.attack.map(|hits| hits.worse(share)),
            ..self
        }
    }
}

impl From<&DuelRecord> for Aim {
    fn from(record: &DuelRecord) -> Self {
        let hits = |of: &Option<HitsRecord>| of.as_ref().map_or(Hits::default(), Hits::from);
        Self {
            pass: hits(&record.pass),
            turn_s: record.turn_s,
            meet_s: record.meet_s,
            keeps_s: record.keeps_s,
            attack: [
                &record.open,
                &record.held,
                &record.late,
                &record.duel,
                &record.chase,
                &record.beside,
                &record.busy,
            ]
            .map(hits),
        }
    }
}

/// What a ship with its parts and its pilot can do in a fight.
#[derive(Debug, Clone, PartialEq)]
pub struct CombatProfile {
    /// The record of the vehicle.
    pub vehicle: InternId,
    /// The record of the pilot.
    pub pilot: InternId,
    /// The points of the whole hull.
    pub hull: f32,
    pub armour: ArmourClass,
    pub shield: Shield,
    /// How many shields there are.
    pub sides: usize,
    /// The damage that all guns can do in a second.
    pub per_s: f32,
    /// The part of it that comes from guns without a guided missile.
    pub guns_per_s: f32,
    /// The damage of a single shot of these guns, on average over the shots of a second, and the
    /// same for a guided missile.
    pub gun_hit: f32,
    pub missile_hit: f32,
    /// The damage of one guided missile from each launcher.
    pub salvo: f32,
    /// How much of the damage counts against a shield, and against a hull of each class of
    /// armour ([`ArmourClass`]).
    pub against_shield: f32,
    pub against_hull: [f32; 4],
    /// The share of the damage that its turrets do.
    pub turrets: f32,
    /// How far the guns without a guided missile reach, in metres.
    pub reach_m: f32,
    pub top_m_s: f32,
    pub boost_m_s: f32,
    /// The radius of a sphere that is as large as the ship, in metres.
    pub size_m: f32,
    /// How far the pilot aims past an enemy, in degrees.
    pub error_deg: f32,
}

impl VehicleCatalog {
    /// What `craft` can do in a fight with the pilot `pilot`. There is no answer for a craft
    /// that cannot fly or be damaged.
    pub fn profile(
        &self,
        craft: &CraftState,
        pilot: InternId,
        rules: &PartRules,
    ) -> Option<CombatProfile> {
        let (body, systems) = (craft.body.as_ref()?, craft.systems.as_ref()?);
        let vehicle = self.vehicle(body.class)?;
        let stats = self.stats(body, Some(systems), Load::default(), rules)?;
        let skill = self.pilot(pilot)?;
        let supply = self.supply(systems, rules);
        let guns = (systems.parts.iter().enumerate())
            .filter(|(nth, _)| supply.works(*nth))
            .filter_map(|(_, part)| Some((part.hardpoint, self.gun(part.part)?)));
        let turns = |hardpoint: InternId| {
            let own = vehicle.hardpoints.iter().find(|own| own.id == hardpoint);
            own.is_some_and(|own| own.record.arc.is_some())
        };
        let mut own = CombatProfile {
            vehicle: vehicle.id,
            pilot,
            hull: vehicle.record.hull_points as f32,
            armour: vehicle.record.armour,
            shield: self.shield(systems, rules),
            sides: vehicle.sides(),
            per_s: 0.0,
            guns_per_s: 0.0,
            gun_hit: 0.0,
            missile_hit: 0.0,
            salvo: 0.0,
            against_shield: 0.0,
            against_hull: [0.0; 4],
            turrets: 0.0,
            reach_m: 0.0,
            top_m_s: stats.top_speed,
            boost_m_s: stats.boost_speed,
            size_m: size(vehicle),
            error_deg: skill.model.aim_error_deg(&skill.numbers),
        };
        for (hardpoint, gun) in guns {
            let shot = &gun.shot.record;
            let per_s = f32::from(shot.damage) * 1_000.0 / f32::from(gun.interval_ms.max(1));
            let kind = self.damage_type(gun.shot);
            let share = |of: u16| f32::from(of) / 1_000.0;
            let (shield, hull) = kind.map_or((1.0, [1.0; 4]), |kind| {
                let hull = std::array::from_fn(|class| {
                    let armour = kind.armour_thousandths.of(ArmourClass::ALL[class]);
                    share(armour) * share(kind.hull_thousandths)
                });
                (share(kind.shield_thousandths), hull)
            });
            own.per_s += per_s;
            own.turrets += if turns(hardpoint) { per_s } else { 0.0 };
            own.against_shield += per_s * shield;
            for (all, one) in own.against_hull.iter_mut().zip(hull) {
                *all += per_s * one;
            }
            let damage = f32::from(shot.damage);
            if self.guidance(gun.shot).is_some() {
                own.salvo += damage;
                own.missile_hit += per_s * damage;
            } else {
                own.guns_per_s += per_s;
                own.gun_hit += per_s * damage;
                let reach = shot.speed_m_s * shot.life_ms as f32 / 1_000.0;
                own.reach_m = fmax(own.reach_m, reach);
            }
        }
        own.gun_hit /= fmax(own.guns_per_s, f32::MIN_POSITIVE);
        own.missile_hit /= fmax(own.per_s - own.guns_per_s, f32::MIN_POSITIVE);
        if own.per_s > 0.0 {
            own.turrets /= own.per_s;
            own.against_shield /= own.per_s;
            own.against_hull = own.against_hull.map(|share| share / own.per_s);
        }
        (own.hull > 0.0 && own.top_m_s > 0.0).then_some(own)
    }

    /// How well a ship with the profile `own` hits one with the profile `target`. When there is no
    /// record of its pilot, the record of another pilot of such a ship counts, and the numbers are
    /// a little better or worse. Without such a record they are estimated.
    pub fn aim(&self, own: &CombatProfile, target: &CombatProfile) -> Aim {
        let ends = (target.vehicle, target.pilot);
        if let Some(known) = self.duel((own.vehicle, own.pilot), ends) {
            return Aim::from(known);
        }
        let error_deg = |pilot: InternId| {
            let skill = self.pilot(pilot)?;
            Some(skill.model.aim_error_deg(&skill.numbers))
        };
        // The pilot whose mistakes are the most like those of this one.
        let mut best: Option<(f32, InternId)> = None;
        for (pilot, error) in (self.duelists(own.vehicle, target.vehicle))
            .filter_map(|pilot| Some((pilot, error_deg(pilot)?)))
        {
            let apart = |error: f32| (error - own.error_deg).abs();
            if best.is_none_or(|(best, _)| apart(error) < apart(best)) {
                best = Some((error, pilot));
            }
        }
        let known = best.and_then(|(error, pilot)| {
            let known = self.duel((own.vehicle, pilot), ends)?;
            Some(Aim::from(known).worse(spread_deg(error) / spread_deg(own.error_deg)))
        });
        known.unwrap_or_else(|| estimate(own, target))
    }
}

/// The radius of a sphere that is as large as the vehicle, in metres.
fn size(vehicle: &VehicleDef) -> f32 {
    (vehicle.ball).map_or(vehicle.reach, |ball| ball.radius())
}

/// How far the shots of the guns of a ship miss, compared with others. It grows with the mistakes
/// of its pilot. The rest comes from the speed of the target.
fn spread_deg(error_deg: f32) -> f32 {
    error_deg + 1.5
}

/// What the guns of a ship do in an attack of each kind ([`Attack`]) when nobody has measured it.
/// The first number is how much of their damage counts, with guns that look forward. The second
/// one is added when all of them are turrets. The third one is how many seconds of their fire an
/// attack run has. For [`Attack::Held`] and [`Attack::Late`] the first two are seconds as well.
///
/// The numbers follow those that were measured for a courier, a freighter and a small fighter.
const GUNS: [(f32, f32, f32); ATTACKS] = [
    (0.08, 0.06, 4.0),
    (0.60, 0.80, 1.9),
    (0.80, 1.30, 2.0),
    (0.01, 0.05, 1.5),
    (0.01, 0.0, 1.0),
    (0.0, 0.12, 2.5),
    (0.15, 0.02, 3.0),
];

/// The same for the pass at the start.
const GUNS_OF_PASS: (f32, f32, f32) = (0.50, 0.90, 1.1);

/// What the missiles of a ship do in an attack of each kind when nobody has measured it. It is
/// the share of those that it could fire that hit. For [`Attack::Held`], [`Attack::Late`] and the
/// pass at the start it is a share of one salvo.
const MISSILES: [f32; ATTACKS] = [0.05, 0.75, 0.6, 0.2, 0.1, 0.0, 0.1];
const MISSILES_OF_PASS: f32 = 0.85;

/// How well `own` hits `target` when nobody has measured it.
fn estimate(own: &CombatProfile, target: &CombatProfile) -> Aim {
    // How much of the target the shots of a gun find from the usual distance.
    let far = fmax(own.reach_m * 0.35, 50.0);
    let spread = far * spread_deg(own.error_deg) * std::f32::consts::PI / 180.0;
    let guns = own.guns_per_s * fclamp(target.size_m / fmax(spread, 0.1), 0.0, 1.0);
    let hits = |(ahead, turned, run_s): (f32, f32, f32), missiles: f32| {
        let of_guns = guns * (ahead + turned * own.turrets);
        let points = of_guns + missiles;
        // A missile is a run of its own.
        let mean = |gun: f32, missile: f32| {
            (of_guns * gun + missiles * missile) / fmax(points, f32::MIN_POSITIVE)
        };
        let hit = fmax(mean(own.gun_hit, own.missile_hit), 1.0);
        let run = mean(guns * run_s, own.missile_hit);
        Hits {
            points,
            hit,
            runs: RUNS.map(|size| fmax(run * size, hit)),
            lasts: RUNS.map(|size| size * 2.0),
        }
    };
    let missiles_per_s = own.per_s - own.guns_per_s;
    let attack = std::array::from_fn(|at| {
        let missiles = match at == Attack::Held as usize || at == Attack::Late as usize {
            true => own.salvo,
            false => missiles_per_s,
        };
        hits(GUNS[at], MISSILES[at] * missiles)
    });
    Aim {
        pass: hits(GUNS_OF_PASS, MISSILES_OF_PASS * own.salvo),
        turn_s: 30.0,
        meet_s: 6.0,
        keeps_s: 100.0,
        attack,
    }
}

/// A ship that goes into a fight.
#[derive(Debug, Clone, PartialEq)]
pub struct Entrant {
    pub profile: Arc<CombatProfile>,
    /// The share of its hull that it has.
    pub hull: f32,
    pub cargo: Cargo,
}

/// The attack runs of a ship.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Runs {
    /// How much of the pause since the last run is over, and at how much the next one begins.
    ready: f32,
    due: f32,
    /// The run that goes on now.
    now: Option<Run>,
}

/// An attack run that goes on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Run {
    /// The place of the enemy on the other side.
    at: usize,
    attack: Attack,
    /// How many points are left of it, how many of them a second takes away, and how many a
    /// single hit does.
    left: f32,
    per_s: f32,
    hit: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct Ship {
    /// The place of its profile in the list of the fight.
    kind: usize,
    /// In points.
    hull: f32,
    shields: [f32; MOST_SIDES],
    /// How long each shield waits until it gets points back, in seconds.
    waits: [f32; MOST_SIDES],
    cargo: Cargo,
    choice: Choice,
    /// The place of its target on the other side.
    target: Option<usize>,
    /// The second of the fight in which it began to attack the target.
    began: u32,
    /// When it came into the fight, and how much sooner or later than usual it begins with
    /// its first attack run.
    came: u32,
    slow: f32,
    /// The second in which it has turned around after the pass at the start.
    back: Option<u32>,
    /// Its engines break when little of the hull is left, and then it does not get away.
    is_lame: bool,
    /// Nobody finds it when it is the last one ([`HIDES`]).
    hides: bool,
    /// How much of its fire it loses with its hull ([`WORN`]).
    wears: f32,
    /// The enemy that it has lost sight of, and the second in which it finds it again.
    lost: Option<(usize, u32)>,
    /// Until that second it sees no other enemy either.
    is_blind: bool,
    /// When it meets an enemy, because one of the two has turned on the other one.
    meets: Option<u32>,
    /// How many attack runs it still flies in this meeting. A part of one is a chance.
    meeting: f32,
    /// The runs of its pilot, and those of its turrets on other enemies.
    runs: [Runs; 2],
    /// The enemy that its pilot hits in this second, and the one of the second before.
    hits: Option<usize>,
    hit: Option<usize>,
    /// How far away the nearest enemy is, in metres. Only the way of a ship that flees
    /// counts.
    gap_m: f32,
    /// How the fight stood when its pilot chose the last time, and what it chose then.
    asked: Option<(Situation, Choice)>,
    end: ShipEnd,
}

impl Ship {
    fn fights(&self) -> bool {
        self.end.fate == Fate::Fights
    }

    fn flees(&self) -> bool {
        matches!(self.choice, Choice::Flee | Choice::DropCargo)
    }

    /// What its pilot chose when the fight stood just as in `now` before.
    fn chosen(&self, now: &Situation) -> Option<Choice> {
        let (before, choice) = self.asked.as_ref()?;
        (before == now).then_some(*choice)
    }

    /// Whether it is on an attack run on the ship `at`.
    fn is_on_run(&self, at: usize) -> bool {
        self.hit == Some(at)
    }
}

/// Whether the other side attacks this ship.
fn is_foe(ship: &Ship) -> bool {
    ship.fights() && ship.choice != Choice::Surrender
}

/// The hits of a ship on another one in one second.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Blow {
    /// The side of the ship that fires, and its place there.
    from: (usize, usize),
    /// The place of the other ship on the other side.
    to: usize,
    attack: Attack,
    /// How many points all of the hits take away, and how many a single one does.
    points: f32,
    hit: f32,
}

/// What the pilots of a side know about the fight when they choose.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct View {
    odds: f32,
    /// How fast the fastest enemy is, in metres per second.
    fastest: f32,
    has_friends: bool,
}

/// The rules for a [`Skirmish`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkirmishRules {
    pub pilots: PilotRules,
    /// A ship that has lost sight of an enemy finds one again after so many seconds.
    pub finds_again_s: u32,
}

impl SkirmishRules {
    pub fn of(book: &RuleBook) -> Self {
        Self {
            pilots: PilotRules::of(book),
            finds_again_s: book.space.fights.finds_again_s,
        }
    }
}

/// A fight between two groups of ships.
#[derive(Debug, Clone, PartialEq)]
pub struct Skirmish {
    rules: SkirmishRules,
    kinds: Vec<Arc<CombatProfile>>,
    /// How well each kind hits each other one, in rows.
    aims: Vec<Aim>,
    sides: [Vec<Ship>; 2],
    seconds: u32,
    dice: SimRng,
    views: [View; 2],
}

impl Skirmish {
    /// Two groups meet. Another `seed` gives another course of the fight.
    pub fn new(
        catalog: &VehicleCatalog,
        rules: SkirmishRules,
        groups: [&[Entrant]; 2],
        seed: u64,
    ) -> Self {
        let mut own = Self {
            rules,
            kinds: Vec::new(),
            aims: Vec::new(),
            sides: [Vec::new(), Vec::new()],
            seconds: 0,
            dice: SimRng::new(seed, 0),
            views: [View::default(); 2],
        };
        for (side, group) in groups.into_iter().enumerate() {
            for entrant in group {
                own.enter(side, entrant);
            }
        }
        own.find_aims(catalog);
        own
    }

    fn enter(&mut self, side: usize, new: &Entrant) {
        let known = (self.kinds.iter()).position(|kind| Arc::ptr_eq(kind, &new.profile));
        let kind = known.unwrap_or_else(|| {
            self.kinds.push(Arc::clone(&new.profile));
            self.kinds.len() - 1
        });
        let mut shields = [0.0; MOST_SIDES];
        shields[..new.profile.sides].fill(new.profile.shield.points as f32);
        self.sides[side].push(Ship {
            kind,
            hull: new.profile.hull * new.hull,
            shields,
            waits: [0.0; MOST_SIDES],
            cargo: new.cargo,
            choice: Choice::Fight,
            target: None,
            began: 0,
            came: self.seconds,
            slow: self.dice.range(0.8, 1.2),
            back: None,
            meets: None,
            meeting: 0.0,
            lost: None,
            is_blind: false,
            is_lame: self.dice.unit() < LAME,
            hides: self.dice.unit() < HIDES,
            wears: if self.dice.unit() < BREAKS { WORN } else { 0.0 },
            // The first run begins as soon as the ship is back.
            runs: [Runs::default(); 2],
            hits: None,
            hit: None,
            gap_m: NEAR_M,
            asked: None,
            end: ShipEnd {
                hull: new.hull,
                ..ShipEnd::default()
            },
        });
    }

    fn find_aims(&mut self, catalog: &VehicleCatalog) {
        let pairs = (self.kinds.iter()).flat_map(|a| self.kinds.iter().map(move |b| (a, b)));
        self.aims = pairs.map(|(a, b)| catalog.aim(a, b)).collect();
    }

    /// Others come to help the side `side`.
    pub fn join(&mut self, catalog: &VehicleCatalog, side: usize, group: &[Entrant]) {
        for entrant in group {
            self.enter(side, entrant);
        }
        self.find_aims(catalog);
    }

    /// How long the fight goes on, in seconds.
    pub fn seconds(&self) -> u32 {
        self.seconds
    }

    /// The ships of a side, in the order in which they came.
    pub fn ships(&self, side: usize) -> impl Iterator<Item = &ShipEnd> {
        self.sides[side].iter().map(|ship| &ship.end)
    }

    /// What the ship `nth` of a side has on board.
    pub fn cargo(&self, side: usize, nth: usize) -> Cargo {
        self.sides[side][nth].cargo
    }

    /// What its pilot does about the fight.
    pub fn choice(&self, side: usize, nth: usize) -> Choice {
        self.sides[side][nth].choice
    }

    /// The place of the ship of the other side that it attacks.
    pub fn target(&self, side: usize, nth: usize) -> Option<usize> {
        let ship = &self.sides[side][nth];
        ship.target.filter(|_| ship.fights())
    }

    /// Whether one side has no ship in the fight any longer.
    pub fn is_over(&self) -> bool {
        self.sides
            .iter()
            .any(|ships| !ships.iter().any(Ship::fights))
    }

    /// The side that still has ships in the fight when the other one has none.
    pub fn winner(&self) -> Option<usize> {
        let there = [0, 1].map(|side: usize| self.sides[side].iter().any(Ship::fights));
        (there != [true, true]).then(|| there.iter().position(|is_there| *is_there))?
    }

    /// Goes on until the fight is over, but not for more than `most_s` seconds of it.
    pub fn run(&mut self, catalog: &VehicleCatalog, most_s: u32) {
        while !self.is_over() && self.seconds < most_s {
            self.step(catalog, [false; 2]);
        }
    }

    /// One second goes by. `helpers` says for each side whether somebody is near who could
    /// come to help it. The answer is which sides have called them now.
    pub fn step(&mut self, catalog: &VehicleCatalog, helpers: [bool; 2]) -> [bool; 2] {
        self.seconds += 1;
        for ship in self.sides.iter_mut().flatten() {
            recharge(&self.kinds[ship.kind].shield, ship);
            ship.hit = ship.hits.take();
        }
        let called = [0, 1].map(|side| self.choose(catalog, side, helpers[side]));
        self.lose_sight();
        for side in [0, 1] {
            self.share_out(side);
        }
        if [0, 1]
            .iter()
            .any(|side| self.hidden(catalog, *side).is_some())
        {
            for ship in self.sides.iter_mut().flatten() {
                (ship.target, ship.gap_m) = (None, NEAR_M);
            }
        }
        self.turn();
        // The turrets fire last, because they fire at those that attack in this second.
        let order = [(0, false), (1, false), (0, true), (1, true)];
        let mut blows = order
            .map(|(side, has_turrets)| self.fire(side, has_turrets))
            .concat();
        // They come in any order, and a ship that is out of action fires no more.
        while !blows.is_empty() {
            let next = self.dice.below(blows.len() as u32) as usize;
            let blow = blows.swap_remove(next);
            if self.sides[blow.from.0][blow.from.1].hull > 0.0 {
                self.strike(catalog, &blow);
            }
        }
        self.part();
        let seconds = self.seconds as f32;
        for ship in self.sides.iter_mut().flatten().filter(|ship| ship.fights()) {
            let whole = self.kinds[ship.kind].hull;
            ship.end.hull = fmax(ship.hull, 0.0) / whole;
            ship.end.until_s = seconds;
            ship.end.fate = match ship.choice {
                _ if ship.hull <= 0.0 => Fate::Down,
                Choice::Surrender => Fate::Surrendered,
                Choice::Flee | Choice::DropCargo if ship.gap_m > GONE_M => Fate::Fled,
                _ => Fate::Fights,
            };
        }
        called
    }

    /// How strong a ship is ([`VehicleCatalog::strength`]).
    fn strength(&self, ship: &Ship) -> f32 {
        let kind = &self.kinds[ship.kind];
        let shields: f32 = ship.shields[..kind.sides].iter().sum();
        (kind.per_s * fmax(ship.hull + shields, 0.0)).sqrt()
    }

    /// Whether the pilot of a ship chooses what to do about the fight.
    fn has_choice(&self, catalog: &VehicleCatalog, ship: &Ship) -> bool {
        let pilot = catalog.pilot(self.kinds[ship.kind].pilot);
        pilot.is_some_and(PilotDef::has_choice)
    }

    /// How the fight stands for a ship, when the record of its pilot lets it choose.
    fn ask<'c>(
        &self,
        catalog: &'c VehicleCatalog,
        ship: &Ship,
        view: &View,
    ) -> Option<ChoiceAsk<'c>> {
        let kind = &self.kinds[ship.kind];
        let pilot = (catalog.pilot(kind.pilot)).filter(|pilot| pilot.has_choice())?;
        let hull = ship.hull / kind.hull;
        let speed = kind.boost_m_s / view.fastest;
        let is_slow = ship.is_lame && hull < LAME_HULL;
        let speed = if is_slow { speed * 0.5 } else { speed };
        // A function of a mod takes longer than the model of a pilot. It is asked again only when
        // something has really changed.
        let [hull, odds, speed] = match pilot.choices.is_some() {
            true => [hull, view.odds, speed].map(|share| (share * SHARES).round() / SHARES),
            false => [hull, view.odds, speed],
        };
        Some(ChoiceAsk {
            pilot,
            now: Situation {
                hull,
                odds,
                speed,
                cargo: ship.cargo,
                has_friends: view.has_friends,
                has_called: ship.end.has_called,
                now: ship.choice,
            },
        })
    }

    /// The pilots of a side choose whether to fight on. The answer is whether one of them has
    /// called for help.
    fn choose(&mut self, catalog: &VehicleCatalog, side: usize, has_friends: bool) -> bool {
        let own = self.sides[side].iter().filter(|ship| ship.fights());
        if !own.into_iter().any(|ship| self.has_choice(catalog, ship)) {
            return false;
        }
        let strong = [0, 1].map(|side: usize| {
            let ships = self.sides[side].iter().filter(|ship| ship.fights());
            ships.map(|ship| self.strength(ship)).sum::<f32>()
        });
        let foes = self.sides[1 - side].iter().filter(|ship| ship.fights());
        let fastest = foes.fold(1.0, |most, ship| {
            fmax(most, self.kinds[ship.kind].boost_m_s)
        });
        let view = View {
            odds: strong[side] / fmax(strong[0] + strong[1], f32::MIN_POSITIVE),
            fastest,
            has_friends,
        };
        self.views[side] = view;
        let asks: Vec<Option<ChoiceAsk<'_>>> = (self.sides[side].iter())
            .map(|ship| self.ask(catalog, ship, &view).filter(|_| ship.fights()))
            .collect();
        let new: Vec<ChoiceAsk<'_>> = (self.sides[side].iter().zip(&asks))
            .filter_map(|(ship, ask)| ask.filter(|ask| ship.chosen(&ask.now).is_none()))
            .collect();
        let mut new = choices(&new, &self.rules.pilots).into_iter();
        let (mut has_called, mut has_dropped) = (false, false);
        for (ship, ask) in self.sides[side].iter_mut().zip(asks) {
            let Some(ask) = ask else { continue };
            let Some(chosen) = ship.chosen(&ask.now).or_else(|| new.next()) else {
                continue;
            };
            ship.asked = Some((ask.now, chosen));
            if !ship.flees() {
                ship.gap_m = NEAR_M;
            }
            ship.choice = chosen;
            match chosen {
                Choice::DropCargo => {
                    ship.cargo = Cargo::Dropped;
                    (ship.end.has_dropped, has_dropped) = (true, true);
                }
                Choice::CallForHelp => (ship.end.has_called, has_called) = (true, true),
                _ => {}
            }
        }
        if has_dropped {
            for foe in self.sides[1 - side].iter_mut().filter(|foe| foe.fights()) {
                foe.cargo = Cargo::Loot;
            }
        }
        has_called
    }

    /// The last ship of a side when nobody finds it any more ([`HIDES`]).
    fn hidden(&self, catalog: &VehicleCatalog, side: usize) -> Option<usize> {
        let mut left = (self.sides[side].iter().enumerate()).filter(|(_, ship)| ship.fights());
        let (nth, ship) = left.next()?;
        let is_last = left.next().is_none() && ship.hides;
        let is_worn = ship.hull < LAME_HULL * self.kinds[ship.kind].hull;
        (is_last && is_worn && self.has_choice(catalog, ship)).then_some(nth)
    }

    /// The ships of both sides lose sight of an enemy now and then. They look for another one.
    fn lose_sight(&mut self) {
        for side in [0, 1] {
            let left = [side, 1 - side]
                .map(|side| self.sides[side].iter().filter(|ship| ship.fights()).count());
            // A ship without a squad attacks whom it wants, and it never loses its target.
            if left[0] < 2 {
                continue;
            }
            for at in 0..self.sides[1 - side].len() {
                let attackers = self.attackers(side, at);
                let Some(first) = attackers.first() else {
                    continue;
                };
                let began = attackers.iter().map(|nth| self.sides[side][*nth].began);
                let ago = self.seconds - began.max().unwrap_or(self.seconds);
                let row = LOSES.iter().find(|(most, ..)| ago < *most);
                let often = row.map_or(1.0, |row| if left[1] > 1 { row.1 } else { row.2 });
                // Every ship loses its target once in `keeps_s`, alone or with the others.
                let foe = &self.sides[1 - side][at];
                let row = self.sides[side][*first].kind * self.kinds.len();
                let keeps_s = self.aims[row + foe.kind].keeps_s;
                let more = TOGETHER * (1.0 + BOTH) + (1.0 - TOGETHER) / attackers.len() as f32;
                if self.dice.unit() * fmax(keeps_s, 1.0) * more >= often {
                    continue;
                }
                let own = foe.target;
                let finds_again_s = self.rules.finds_again_s;
                if attackers.len() < 2 || self.dice.unit() < TOGETHER {
                    self.lose(side, at, &attackers, finds_again_s);
                    if let Some(own) = own.filter(|_| self.dice.unit() < BOTH) {
                        self.lose(1 - side, own, &self.attackers(1 - side, own), finds_again_s);
                    }
                } else {
                    self.lose(side, at, &attackers[attackers.len() - 1..], FOLLOWS_S);
                }
            }
        }
    }

    /// The ships of a side that attack the enemy `at` and have come back after the pass.
    fn attackers(&self, side: usize, at: usize) -> Vec<usize> {
        let ships = self.sides[side].iter().enumerate();
        ships
            .filter(|(_, ship)| ship.fights() && ship.target == Some(at) && ship.back.is_some())
            .map(|(nth, _)| nth)
            .collect()
    }

    /// The ships `own` of a side do not see the enemy `at` for some seconds.
    fn lose(&mut self, side: usize, at: usize, own: &[usize], after: u32) {
        for own in own {
            let ship = &mut self.sides[side][*own];
            (ship.target, ship.lost) = (None, Some((at, self.seconds + after)));
            ship.is_blind = after == FOLLOWS_S;
        }
    }

    /// Every ship of a side keeps its target, or gets one with few attackers. The ships of a
    /// squad are close to each other, so the same enemy is the nearest one for all of them.
    fn share_out(&mut self, side: usize) {
        let now = self.seconds;
        // At the start the leader of the other squad is the nearest enemy. Later it can be any
        // of them.
        let count = self.sides[1 - side].len();
        let nearest = match now {
            0..PASS_S => 0,
            _ => self.dice.below(count.max(1) as u32) as usize,
        };
        let (left, right) = self.sides.split_at_mut(1);
        let (own, foes) = match side {
            0 => (&mut left[0], &right[0]),
            _ => (&mut right[0], &left[0]),
        };
        let mut busy = vec![0; foes.len()];
        let before: Vec<Option<usize>> = own.iter().map(|ship| ship.target).collect();
        for ship in own.iter_mut() {
            let kept = (ship.target)
                .filter(|at| is_foe(&foes[*at]) && busy[*at] < ATTACKERS)
                .filter(|_| ship.fights() && !ship.flees() && ship.choice != Choice::Surrender);
            ship.target = kept;
            kept.into_iter().for_each(|at| busy[at] += 1);
        }
        let attacks = |ship: &Ship| {
            let is_free = ship.fights() && !ship.flees() && ship.choice != Choice::Surrender;
            is_free && ship.target.is_none()
        };
        for (ship, before) in own.iter_mut().zip(before).filter(|(ship, _)| attacks(ship)) {
            let lost = ship.lost.filter(|(_, until)| now < *until);
            let is_blind = ship.is_blind;
            let free = (foes.iter().enumerate())
                .filter(|(_, foe)| is_foe(foe))
                .filter(|(at, _)| lost.is_none_or(|(lost, _)| lost != *at && !is_blind));
            ship.target = free
                .map(|(at, _)| {
                    let has_room = busy[at] % ATTACKERS != 0;
                    let far = (at + count - nearest) % count;
                    (busy[at] / ATTACKERS, !has_room, far, at)
                })
                .min()
                .map(|(.., at)| at);
            if ship.target.is_none() || ship.target != before {
                ship.began = now;
            }
            ship.target.into_iter().for_each(|at| busy[at] += 1);
        }
    }

    /// Two ships that attack each other from now on fly at each other and meet soon.
    fn turn(&mut self) {
        for side in [0, 1] {
            for nth in 0..self.sides[side].len() {
                let own = &self.sides[side][nth];
                let Some(target) = own.target else { continue };
                let foe = &self.sides[1 - side][target];
                let is_new = own.began.max(foe.began) == self.seconds;
                if !is_new || foe.target != Some(nth) || own.back.is_none() || foe.back.is_none() {
                    continue;
                }
                let aim = &self.aims[own.kind * self.kinds.len() + foe.kind];
                let after = (aim.meet_s * self.dice.range(0.6, 1.4)).round();
                let ship = &mut self.sides[side][nth];
                (ship.meets, ship.meeting) = (Some(self.seconds + after as u32), 0.0);
            }
        }
    }

    /// How the attack of the ship `nth` of a side on its target stands.
    fn attack(&self, (side, nth): (usize, usize), target: usize) -> Attack {
        let (own, foes) = (&self.sides[side], &self.sides[1 - side]);
        let foe = &foes[target];
        let ago = |ship: &Ship| u64::from(self.seconds - ship.began) * 1_000;
        match foe.target {
            _ if foe.flees() => Attack::Chase,
            Some(other) if other == nth => Attack::mutual(ago(&own[nth]), ago(foe)),
            Some(other) if own[other].target == Some(target) => Attack::Busy,
            _ => Attack::Open,
        }
    }

    /// The hits of a side in this second, by the ships with turrets or by the others.
    fn fire(&mut self, side: usize, has_turrets: bool) -> Vec<Blow> {
        let mut blows = Vec::new();
        for nth in 0..self.sides[side].len() {
            let ship = &self.sides[side][nth];
            if (self.kinds[ship.kind].turrets > 0.0) != has_turrets {
                continue;
            }
            let Some(target) = ship.target else { continue };
            let foes = &self.sides[1 - side];
            let aim = |at: usize| &self.aims[ship.kind * self.kinds.len() + foes[at].kind];
            if self.seconds == PASS_S {
                let pass = aim(target).pass;
                if pass.hit > 0.0 {
                    // Most ships hit once in the pass or not at all.
                    let runs = pass.points / fmax(pass.run(), pass.hit);
                    let count = runs.floor() + f32::from(self.dice.unit() < runs - runs.floor());
                    for _ in 0..count as u32 {
                        blows.push(Blow {
                            from: (side, nth),
                            to: target,
                            attack: Attack::Duel,
                            points: pass.roll(&mut self.dice).0,
                            hit: pass.hit,
                        });
                    }
                }
            }
            // It turns around and comes back.
            let is_back = (self.seconds - ship.came) as f32 >= aim(target).turn_s * ship.slow;
            if ship.back.is_none() && !is_back {
                continue;
            }
            let attack = self.attack((side, nth), target);
            let others: Vec<usize> = (0..foes.len())
                .filter(|at| *at != target && is_foe(&foes[*at]))
                .collect();
            let main = Some((target, attack, aim(target).attack[attack as usize]));
            // Turrets fire at whoever comes close to attack the ship.
            let comes = |foe: &Ship| foe.is_on_run(nth) || has_turrets && foe.hits == Some(nth);
            let near: Vec<usize> = (others.iter().copied())
                .filter(|at| comes(&foes[*at]))
                .collect();
            let is_near = !near.is_empty();
            let near = if is_near { near } else { others.clone() };
            let beside = (!near.is_empty()).then(|| {
                let at = near[self.dice.below(near.len() as u32) as usize];
                let kind = Attack::Beside;
                (at, kind, aim(at).attack[kind as usize])
            });
            let is_met = [comes(&foes[target]), is_near];
            let easy = self.easy((side, nth), target, is_met[0]);
            let opens = is_met.map(|is_met| !has_turrets || is_met || self.dice.unit() < WAITS);
            let seconds = self.seconds;
            let hull = ship.hull / self.kinds[ship.kind].hull;
            let fire = FRESH - ship.wears * (1.0 - hull);
            let mut meeting = ship.meeting;
            if ship.meets == Some(seconds) {
                let hits = aim(target).attack[attack as usize];
                meeting = hits.points / fmax(hits.run(), fmax(hits.hit, 1.0));
            }
            self.sides[side][nth].back.get_or_insert(seconds);
            for (which, new) in [main, beside].into_iter().enumerate() {
                let mut runs = self.sides[side][nth].runs[which];
                let mut time = 1.0;
                // A ship that begins to flee gets out of the run sooner or later.
                let stays = attack != Attack::Chase || self.dice.unit() >= SHAKES_OFF;
                let goes_on = |at: usize, on: Attack| match which {
                    0 => at == target && (stays || on == Attack::Chase),
                    _ => others.contains(&at),
                };
                runs.now = runs.now.filter(|run| goes_on(run.at, run.attack));
                let new = new.filter(|(.., hits)| hits.points > 0.0);
                if let (None, Some((at, attack, hits))) = (runs.now, new) {
                    let begins = match attack {
                        _ if !opens[which] => {
                            runs.ready += hits.pause();
                            false
                        }
                        Attack::Held | Attack::Late => {
                            let share = meeting;
                            meeting = fmax(meeting - 1.0, 0.0);
                            self.dice.unit() < share
                        }
                        _ => {
                            runs.ready += hits.pause() * easy;
                            runs.ready >= runs.due
                        }
                    };
                    if begins {
                        if !matches!(attack, Attack::Held | Attack::Late) {
                            (runs.ready, runs.due) = (0.0, next_run(&mut self.dice));
                        }
                        let (left, per_s) = hits.roll(&mut self.dice);
                        runs.now = Some(Run {
                            at,
                            attack,
                            left: left * fire,
                            per_s: per_s * fire,
                            hit: hits.hit,
                        });
                        // It begins at any moment of the second.
                        time = self.dice.unit();
                    }
                }
                if let Some(run) = &mut runs.now {
                    if which == 0 {
                        self.sides[side][nth].hits = Some(run.at);
                    }
                    let points = fmin(fmax(run.per_s * time, run.hit), run.left);
                    blows.push(Blow {
                        from: (side, nth),
                        to: run.at,
                        attack: run.attack,
                        points,
                        hit: run.hit,
                    });
                    run.left -= points;
                }
                runs.now = runs.now.filter(|run| run.left > 0.0);
                self.sides[side][nth].runs[which] = runs;
                self.sides[side][nth].meeting = meeting;
            }
        }
        blows
    }

    /// How many times as often as usual the ship `nth` of a side begins an attack run on its
    /// target now ([`HEAD_ON`]). `is_met` says that the target is on a run against the ship.
    fn easy(&self, (side, nth): (usize, usize), target: usize, is_met: bool) -> f32 {
        let own = &self.sides[side][nth];
        let foe = &self.sides[1 - side][target];
        if self.kinds[own.kind].turrets > 0.0 || foe.target != Some(nth) || !foe.fights() {
            return 1.0;
        }
        let attack = self.attack((1 - side, target), nth);
        let aim = &self.aims[foe.kind * self.kinds.len() + own.kind];
        let whole = 1.0 + (HEAD_ON - 1.0) * aim.attack[attack as usize].share();
        if is_met { HEAD_ON / whole } else { 1.0 / whole }
    }

    /// Hits take the shield of one side away and then the hull. The pilot can give up after
    /// each of them.
    fn strike(&mut self, catalog: &VehicleCatalog, blow: &Blow) {
        let (side, from) = blow.from;
        let own = Arc::clone(&self.kinds[self.sides[side][from].kind]);
        let kind = &self.kinds[self.sides[1 - side][blow.to].kind];
        let is_front = self.dice.unit() < FRONT[blow.attack as usize];
        let is_across = kind.sides > 2 && self.dice.unit() < ACROSS;
        let hit = match (is_across, is_front) {
            (true, _) => 2 + self.dice.below(2) as usize,
            (_, true) => 0,
            (_, false) => 1,
        };
        let foe = &mut self.sides[1 - side][blow.to];
        foe.waits[hit] = f32::from(kind.shield.recharge_after_ms) / 1_000.0;
        let to_shield = fmax(own.against_shield, f32::MIN_POSITIVE);
        let to_hull = own.against_hull[kind.armour as usize];
        // The shield takes the first hits, and a part of the last one of them.
        let points = blow.points;
        let taken = fmin(points, foe.shields[hit] / to_shield);
        foe.shields[hit] = fmax(foe.shields[hit] - taken * to_shield, 0.0);
        let mut through = points - taken;
        let view = self.views[1 - side];
        while through > 0.0 {
            let part = fmin(through, blow.hit);
            through -= part;
            let foe = &mut self.sides[1 - side][blow.to];
            foe.hull -= part * to_hull;
            if foe.hull <= 0.0 {
                return;
            }
            let foe = &self.sides[1 - side][blow.to];
            let Some(ask) = self.ask(catalog, foe, &view) else {
                continue;
            };
            let known = foe.chosen(&ask.now);
            let Some(chosen) = known.or_else(|| choices(&[ask], &self.rules.pilots).pop()) else {
                continue;
            };
            let foe = &mut self.sides[1 - side][blow.to];
            foe.asked = Some((ask.now, chosen));
            if chosen == Choice::Surrender {
                foe.choice = Choice::Surrender;
                return;
            }
        }
    }

    /// The ships that flee get away from the others.
    fn part(&mut self) {
        for side in [0, 1] {
            // How fast the nearest enemy follows. One that flees too gets away by itself.
            let foes = self.sides[1 - side].iter().filter(|ship| ship.fights());
            let nearest = foes.fold(f32::MIN, |most, foe| {
                let kind = &self.kinds[foe.kind];
                fmax(
                    most,
                    match foe.flees() {
                        true => -kind.boost_m_s,
                        false => kind.top_m_s,
                    },
                )
            });
            for ship in self.sides[side].iter_mut().filter(|ship| ship.fights()) {
                if ship.flees() {
                    let more = self.kinds[ship.kind].boost_m_s - nearest;
                    ship.gap_m = fmax(ship.gap_m + fmin(more, GONE_M), 0.0);
                }
            }
        }
    }
}

/// How long the pause before the next run is. It is 1 on average.
fn next_run(dice: &mut SimRng) -> f32 {
    dice.range(0.6, 1.4)
}

/// The shields of a ship get points back in a second.
fn recharge(shield: &Shield, ship: &mut Ship) {
    if !ship.fights() {
        return;
    }
    for (points, wait) in ship.shields.iter_mut().zip(&mut ship.waits) {
        let time = fclamp(1.0 - *wait, 0.0, 1.0);
        *wait = fmax(*wait - 1.0, 0.0);
        if *points < shield.points as f32 {
            let more = shield.recharge_per_s as f32 * time;
            *points = fmin(*points + more, shield.points as f32);
        }
    }
}
