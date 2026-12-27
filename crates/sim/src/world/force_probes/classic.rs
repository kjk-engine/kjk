//! The probes of Force powers in Classic combat. `kjk sim probes --only
//! "classic force"` needs no install and uses a made-up script. `kjk sim
//! probes --only "classic force scripts"` uses each game's own scripts, which
//! the program hands to `game_probes`.
//!
//! A power's script finds its own targets there, and its push slides them
//! back (`script::CastDelivery`, `world::slide`). Most probes put one
//! creature of every sort on a flat floor and cast one power:
//! - `near` and `edge` fail their saves and have a free way behind them.
//!   `edge` stands one metre inside the circle the power reaches;
//! - `walled` fails its saves, and has a wall 1.4 m behind it;
//! - `resister` resists every power;
//! - `saver` makes every save;
//! - `ally` stands inside the circle and belongs to the player's party;
//! - `outside` stands one metre outside the circle.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::Has;
use collision::{CollisionWorld as _, Contents, LevelBuilder, Tag, UNIT};
use script_ncs::asm::{Expr, call, not, script, when};
use script_ncs::catalog::Catalog;
use script_ncs::vm::{Deferred, ObjectId};

use super::super::{Away, Clock, Fighting, Id, Player, SimWorld, pace_probes, slide};
use super::fixes::{jedi, target};
use crate::combat::effects::{Lasting, Modifies};
use crate::combat::passive::Game;
use crate::combat::sheet::factions;
use crate::combat::spells::{
    FORCE_POWER_FORCE_PUSH, FORCE_POWER_FORCE_STORM, FORCE_POWER_FORCE_WAVE,
    FORCE_POWER_FORCE_WHIRLWIND,
};
use crate::combat::{Fighter, Sheet};
use crate::determinism::ground_point;
use crate::hooks::{
    CombatStepCtx, HookKey, Hooks, ModeCaps, SimCmdStartCastPower, SimCmdUseConsumable,
    SimModeSpec, SimV7Host, ValidatedSimCmd, consumable_flags,
};
use crate::input::{Command, Seat, TickInput};
use crate::inventory::{Catalog as Catalogue, ItemFacts, ItemSpell};
use crate::math::{self, DetFloat as _};
use crate::module::{Body, ModuleData, ObjectData, ObjectKind, Placement, Repute};
use crate::motion::{AnimTable, MotionState};
use crate::probe::{Checks, check};
use crate::script::actions::{Action, Queued, Target};
use crate::script::{Cast, CastDelivery, Delayed, Library, State, Talent, Talents};
use crate::snapshot::{Kind, SimId};
use crate::wire::Writer;
use crate::{Level, Recorder, Recording, Save, StepReason, WorldConfig};

type Found = Result<String, String>;
type Spot = (f32, f32);

/// A creature of a probe, and where it stands.
#[derive(Clone, Copy)]
struct Creature {
    at: Spot,
    sheet: Sheet,
    resists: bool,
    /// Its appearance does not let it move.
    turret: bool,
}

/// The floor's half width and the wall's near face (metres).
const FLOOR_HALF_M: f32 = 24.0;
const WALL_X_M: f32 = 5.0;
/// How far a push slides a creature whose way is free, in both games.
const PUSHED_M: f32 = 5.0;
/// How far a slide may end from where it should (metres).
const OFF_M: f32 = 0.02;
/// How long each probe watches after the cast (ms): past the longest wait in
/// a script, the time a pushed creature needs to get up, and the 12 s for which
/// KOTOR 2's Force Whirlwind lifts its target.
const WATCHED_MS: u64 = 15_000;
/// The step lengths (ms) the probes run at: a fast one, and one of 30 Hz.
const STEPS_MS: [u32; 2] = [8, 33];
/// The thermal detonator's row in both games' `spells.2da`.
const THERMAL_DETONATOR: u16 = 89;

/// What the player does in one probe.
#[derive(Clone, Copy)]
enum Act {
    Cast { row: u16, at: Option<usize> },
    Throw { row: u16, at: usize },
}

/// An act aimed at the creature of a number.
type Aimed = fn(usize) -> Act;

fn whirlwind(at: usize) -> Act {
    Act::Cast {
        row: FORCE_POWER_FORCE_WHIRLWIND,
        at: Some(at),
    }
}

fn storm_at(at: usize) -> Act {
    Act::Cast {
        row: FORCE_POWER_FORCE_STORM,
        at: Some(at),
    }
}

fn thermal(at: usize) -> Act {
    Act::Throw {
        row: THERMAL_DETONATOR,
        at,
    }
}

/// The proving ground's flat floor in Classic combat, with the player's Jedi
/// and the creatures of one probe.
struct Bed {
    world: SimWorld,
    msec: u32,
    caster: SimId,
    creatures: Vec<SimId>,
    order: Arc<Mutex<Option<ValidatedSimCmd>>>,
}

/// The floor with one wall, all of it in the walkmesh too.
fn floor(module: ModuleData, library: Library) -> Level {
    let corner = |x: f32, y: f32| ground_point(x * FLOOR_HALF_M, y * FLOOR_HALF_M, 0.0);
    let [a, b, c, d] =
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| corner(x, y));
    let triangles = [[a, b, c], [a, c, d]];
    let mut builder = LevelBuilder::new();
    for triangle in triangles {
        builder.triangle(triangle, Tag::level(Contents::SOLID, 1));
    }
    // The wall is 4 m long and 3 m high, and faces the middle of the floor.
    let wall = |y: f32, z: f32| ground_point(WALL_X_M, y, z);
    let [low, high, top, foot] =
        [(2.0, 0.0), (2.0, 3.0), (-2.0, 3.0), (-2.0, 0.0)].map(|(y, z)| wall(y, z));
    for triangle in [
        [low, high, top],
        [low, top, foot],
        [low, top, high],
        [low, foot, top],
    ] {
        builder.triangle(triangle, Tag::level(Contents::SOLID, 2));
    }
    let built = Arc::new(builder.build());
    let mut nav = collision::nav::NavMesh::build(&triangles, crate::walk::CLEARANCE * UNIT);
    if let Some(level) = built.level() {
        nav.mark(level);
    }
    Level::new("classic_force", built, Arc::new(AnimTable::stand_in()))
        .with_nav(nav)
        .with_module(module)
        .with_scripts(library)
}

impl Bed {
    fn new(
        (module, library): (&ModuleData, &Library),
        caster_at: Spot,
        creatures: &[Creature],
        msec: u32,
    ) -> Result<Bed, String> {
        let module = ModuleData {
            placements: creatures
                .iter()
                .enumerate()
                .map(|(n, creature)| {
                    Placement::Own(ObjectData {
                        sheet: Some(creature.sheet),
                        body: Some(match pace_probes::body() {
                            body if creature.turret => Body {
                                movement: Body::NOMOVE,
                                ..body
                            },
                            body => body,
                        }),
                        ..ObjectData::bare(
                            ObjectKind::Creature,
                            &format!("creature{n}"),
                            ground_point(creature.at.0, creature.at.1, 0.0),
                        )
                    })
                })
                .collect(),
            repute: Repute::at_war([factions::PLAYER, factions::HOSTILE_1]),
            ..module.clone()
        };
        let mut sheet = jedi(
            400,
            &[
                FORCE_POWER_FORCE_PUSH,
                FORCE_POWER_FORCE_WHIRLWIND,
                FORCE_POWER_FORCE_WAVE,
                FORCE_POWER_FORCE_STORM,
            ],
        );
        // A world does not load a blaster pistol beside a lightsaber, so the
        // Jedi has the lightsaber alone (`saved_half_way`).
        sheet.weapons[1] = None;
        let config = WorldConfig {
            sheet,
            ..WorldConfig::one_seat()
        };
        let mut world =
            SimWorld::new(config, floor(module, library.clone())).map_err(|e| e.to_string())?;
        let order = Arc::new(Mutex::new(None));
        let mut hooks = Hooks {
            sim_modes: vec![SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::COMBAT_ACTION
                    | ModeCaps::COMBAT_AI
                    | ModeCaps::FORCE_CAST
                    | ModeCaps::RULES_KOTOR,
                ground_nav: true,
                switchable: false,
            }],
            ..Hooks::default()
        };
        let orders = Arc::clone(&order);
        let key = HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        };
        hooks
            .combat_tick
            .insert(
                key,
                Box::new(move |_: &CombatStepCtx, host: &mut dyn SimV7Host| {
                    let next = orders.lock().ok().and_then(|mut orders| orders.take());
                    if let Some(command) = next {
                        // A refused command shows as a cast that did nothing.
                        let _ = host.emit_sim_cmd(0, command);
                    }
                }),
            )
            .map_err(|key| format!("two hooks at {key:?}"))?;
        world.set_hooks(hooks);
        let start = world.snapshot();
        let caster = start.body(Seat(0)).ok_or("no player")?.id;
        let mut placed: BTreeMap<u32, SimId> = BTreeMap::new();
        for entity in &start.entities {
            if let Kind::Object(ObjectKind::Creature, index) = entity.kind {
                placed.insert(index, entity.id);
            }
        }
        if placed.len() != creatures.len() {
            return Err(format!("{} creatures placed", placed.len()));
        }
        let mut bed = Bed {
            world,
            msec,
            caster,
            creatures: placed.into_values().collect(),
            order,
        };
        let at = crate::script::standing(ground_point(caster_at.0, caster_at.1, 0.0));
        bed.alter(caster, |body, _| body.origin[..2].copy_from_slice(&at[..2]));
        let resisting: Vec<SimId> = (bed.creatures.iter().zip(creatures))
            .filter(|(_, creature)| creature.resists)
            .map(|(who, _)| *who)
            .collect();
        for who in resisting {
            bed.alter(who, |_, fighter| {
                fighter.effects.lasting[0] = Some(Lasting {
                    modifies: Modifies::ForceResistance,
                    amount: 100,
                    until: u64::MAX,
                    ..Lasting::BLANK
                });
            });
        }
        bed.step();
        bed.step();
        Ok(bed)
    }

    fn step(&mut self) {
        self.step_with(TickInput::default());
    }

    /// One step in which the player also does `action`.
    fn press(&mut self, action: crate::action::Action) {
        let mut input = TickInput::default();
        input.act(Seat(0), action);
        self.step_with(input);
    }

    fn step_with(&mut self, mut input: TickInput) {
        input.insert(Seat(0), Command::default());
        let tick = self.world.tick() + 1;
        crate::step(
            &mut self.world,
            tick,
            &input,
            self.msec,
            StepReason::Authority,
        );
    }

    fn now(&self) -> u64 {
        self.world.world.resource::<Clock>().time_ms
    }

    fn alter(&mut self, who: SimId, change: impl FnOnce(&mut MotionState, &mut Fighter)) {
        let mut bodies = (self.world.world).query::<(&Id, &mut Player, &mut Fighting)>();
        for (id, mut body, mut fighting) in bodies.iter_mut(&mut self.world.world) {
            if id.0 == who {
                change(&mut body.0, &mut fighting.0);
                return;
            }
        }
    }

    /// Where `who` stands on the floor (metres) and how it is.
    fn look(&mut self, who: SimId) -> Result<([f32; 2], Fighter), String> {
        let mut bodies = (self.world.world).query::<(&Id, &Player, &Fighting)>();
        bodies
            .iter(&self.world.world)
            .find(|(id, ..)| id.0 == who)
            .map(|(_, body, fighting)| {
                let [x, y, _] = math::scale(body.0.origin, UNIT);
                ([x, y], fighting.0)
            })
            .ok_or_else(|| format!("no body {}", who.0))
    }

    /// Steps for `ms`.
    fn pass(&mut self, ms: u64) {
        for _ in 0..ms / u64::from(self.msec) {
            self.step();
        }
    }

    /// The hit points of `who`, wherever it is.
    fn health(&mut self, who: SimId) -> Result<i32, String> {
        let mut fighters = (self.world.world).query::<(&Id, &Fighting, Has<Away>)>();
        (fighters.iter(&self.world.world))
            .find(|(id, ..)| id.0 == who)
            .map(|(_, fighting, _)| fighting.0.hp)
            .ok_or_else(|| format!("no fighter {}", who.0))
    }

    /// Puts `action` alone in the queue of `who`, as a script does.
    fn queue(&mut self, who: SimId, action: Action) {
        let mut state = self.world.script_state().clone();
        let queued = Queued {
            action,
            started_ms: None,
        };
        state.actions.insert(who.0, vec![queued]);
        self.world.set_script_state(state);
    }

    /// Steps until `who` has slid a metre from where it stood, for 2 s at the
    /// most. The distance it has gone then (metres).
    fn until_sliding(&mut self, who: SimId) -> Result<f32, String> {
        let (stood, _) = self.look(who)?;
        for _ in 0..2000 / self.msec {
            self.step();
            let gone = apart(self.look(who)?.0, stood);
            if gone > 1.0 {
                return Ok(gone);
            }
        }
        Err(format!("{} did not slide", who.0))
    }

    /// Gives the order to do `act` in the next step.
    fn act(&mut self, act: Act) -> Result<(), String> {
        let command = match act {
            Act::Cast { row, at } => ValidatedSimCmd::StartCastPower(SimCmdStartCastPower {
                caster: self.caster.0,
                target: at.map_or(self.caster, |at| self.creatures[at]).0,
                spell_row: row,
                ..SimCmdStartCastPower::default()
            }),
            Act::Throw { row, at } => ValidatedSimCmd::UseConsumable(SimCmdUseConsumable {
                flags: consumable_flags::FREE_ACTION,
                actor: self.caster.0,
                target: self.creatures[at].0,
                spell_row: row,
                ..SimCmdUseConsumable::default()
            }),
        };
        *self.order.lock().map_err(|_| "the order was poisoned")? = Some(command);
        Ok(())
    }

    /// What `act` does to each creature over `WATCHED_MS`. The push's centre
    /// is where `centre` stands, or the caster when there is none.
    fn watch(&mut self, act: Act, centre: Option<usize>) -> Result<Vec<Change>, String> {
        let centre = centre.map_or(self.caster, |centre| self.creatures[centre]);
        let (centre, _) = self.look(centre)?;
        let all = self.creatures.clone();
        let mut before = Vec::new();
        for &who in &all {
            before.push(self.look(who)?);
        }
        let mut down_ms = vec![0u64; all.len()];
        self.act(act)?;
        for _ in 0..WATCHED_MS / u64::from(self.msec) {
            self.step();
            for (n, &who) in all.iter().enumerate() {
                if self.look(who)?.1.saber.floored() {
                    down_ms[n] += u64::from(self.msec);
                }
            }
        }
        let now = self.now();
        all.iter()
            .zip(before)
            .zip(down_ms)
            .map(|((&who, (from, was)), down_ms)| {
                let (to, is) = self.look(who)?;
                // One that stands on the centre is pushed along +X.
                let length = apart(from, centre);
                let away = if length > 0.0 {
                    [0, 1].map(|axis| (from[axis] - centre[axis]) / length)
                } else {
                    [1.0, 0.0]
                };
                let went = [to[0] - from[0], to[1] - from[1]];
                Ok(Change {
                    back_m: went[0] * away[0] + went[1] * away[1],
                    aside_m: (went[0] * away[1] - went[1] * away[0]).abs(),
                    hurt: was.hp - is.hp,
                    down_ms,
                    up: !is.saber.floored() && !is.force.stunned(now),
                })
            })
            .collect()
    }
}

/// How far `a` is from `b` (metres).
fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    math::length([a[0] - b[0], a[1] - b[1], 0.0])
}

/// What one power did to one creature: how far it went straight back from the
/// centre and aside from that line (metres), the damage, how long it was
/// down, and whether it can act at the end.
#[derive(Clone, Copy)]
struct Change {
    back_m: f32,
    aside_m: f32,
    hurt: i32,
    down_ms: u64,
    up: bool,
}

/// How far a push slides a creature.
#[derive(Clone, Copy, PartialEq)]
enum Slides {
    Not,
    Whole,
    ToTheWall,
}

/// How much damage a creature takes, against what `near` takes.
#[derive(Clone, Copy, PartialEq)]
enum Hurt {
    Not,
    Half,
    Full,
    /// The probe does not say.
    Any,
}

impl Change {
    /// Whether it slid as `slides` says, took the damage `hurt` of `full`,
    /// and can act again.
    fn fits(&self, (slides, hurt): (Slides, Hurt), full: i32) -> bool {
        let slid = match slides {
            Slides::Not => self.back_m.abs() < OFF_M,
            Slides::Whole => (self.back_m - PUSHED_M).abs() < OFF_M,
            // The wall is 1.4 m behind the body's middle, and the body is
            // some 0.4 m thick on that side.
            Slides::ToTheWall => (0.7..1.2).contains(&self.back_m),
        };
        let hurt = match hurt {
            Hurt::Not => self.hurt == 0,
            // The scripts halve whole hit points and round down.
            Hurt::Half => self.hurt > 0 && self.hurt == full / 200 * 100,
            Hurt::Full => self.hurt == full && full > 0,
            Hurt::Any => true,
        };
        // A pushed creature is down until it has got up, some 2.6 s later.
        let down = (slides == Slides::Not) == (self.down_ms == 0)
            && (self.down_ms == 0 || (2500..3000).contains(&self.down_ms));
        slid && hurt && down && self.up && self.aside_m < OFF_M
    }
}

impl std::fmt::Display for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "{:.2} m back, {:.2} m aside, {} damage, down {} ms, up again {}",
            self.back_m, self.aside_m, self.hurt, self.down_ms, self.up
        )
    }
}

/// The sorts of creature that stand round the centre.
const SORTS: [&str; 7] = [
    "near", "edge", "walled", "resister", "saver", "ally", "outside",
];

/// What a probe expects of the sorts, in the order of `SORTS`.
type Wanted = [(Slides, Hurt); 7];

/// An enemy without a weapon at `at`, with `save` for each of its saves.
fn enemy(at: Spot, save: i8) -> Creature {
    let mut sheet = target(100, save, 0);
    sheet.faction = factions::HOSTILE_1;
    sheet.saves = [save; 3];
    sheet.max_hp = 200;
    Creature {
        at,
        sheet,
        resists: false,
        turret: false,
    }
}

/// The saves of a creature that fails every one, and of one that makes every
/// one.
const WEAK: i8 = -20;
const TOUGH: i8 = 100;

/// The sorts of `SORTS` round the middle of the floor, for a power that
/// reaches `reach_m`. Nobody stands in the way of one in the middle, which a
/// push slides along the area's +X. The floor is turned from that.
fn crowd(reach_m: f32) -> Vec<Creature> {
    let resister = Creature {
        resists: true,
        ..enemy((-2.5, -2.5), WEAK)
    };
    let mut ally = enemy((2.5, 2.5), WEAK);
    ally.sheet.faction = factions::PLAYER;
    vec![
        enemy((0.0, 3.0), WEAK),
        enemy((1.0 - reach_m, 0.0), WEAK),
        enemy((WALL_X_M - 1.4, 0.0), WEAK),
        resister,
        enemy((-2.5, 2.5), TOUGH),
        ally,
        enemy((0.0, -1.0 - reach_m), WEAK),
    ]
}

/// Checks what `act` did to the crowd against `wanted`. `skipped` creatures
/// at the start of the list are not part of the crowd.
fn told(changes: &[Change], skipped: usize, wanted: &Wanted) -> Found {
    let crowd = &changes[skipped..];
    let full = crowd[0].hurt;
    let mut ok = true;
    let mut lines = Vec::new();
    for ((name, change), wanted) in SORTS.iter().zip(crowd).zip(wanted) {
        let fits = change.fits(*wanted, full);
        ok &= fits;
        lines.push(format!(
            "{name}{}: {change}",
            if fits { "" } else { " (WRONG)" }
        ));
    }
    check(ok, lines.join("; "))
}

/// A power of an area cast by a Jedi who stands in the middle of the crowd
/// and aims at nobody.
fn round_the_caster(
    game: (&ModuleData, &Library),
    (row, reach_m): (u16, f32),
    wanted: &Wanted,
    msec: u32,
) -> Found {
    let mut bed = Bed::new(game, (0.0, 0.0), &crowd(reach_m), msec)?;
    let changes = bed.watch(Act::Cast { row, at: None }, None)?;
    told(&changes, 0, wanted)
}

/// A power of an area aimed at one enemy in the middle of the crowd, which is
/// hurt and slides as `slides` says. The Jedi stands 9 m away.
fn round_the_target(
    game: (&ModuleData, &Library),
    (act, reach_m): (Aimed, f32),
    (slides, wanted): (Slides, &Wanted),
    msec: u32,
) -> Found {
    let mut creatures = vec![enemy((0.0, 0.0), WEAK)];
    creatures.extend(crowd(reach_m));
    let mut bed = Bed::new(game, (5.0, -7.5), &creatures, msec)?;
    let changes = bed.watch(act(0), Some(0))?;
    let found = told(&changes, 1, wanted);
    let aimed = format!("the one aimed at: {}; ", changes[0]);
    match found {
        Ok(found)
            if changes[0].hurt > 0 && changes[0].fits((slides, wanted[0].1), changes[1].hurt) =>
        {
            Ok(aimed + &found)
        }
        Ok(found) | Err(found) => Err(aimed + &found),
    }
}

/// Force Push at each sort of enemy, one at a time. Nobody else near it is
/// hurt or moved.
fn push(game: (&ModuleData, &Library), saver: (Slides, Hurt), msec: u32) -> Found {
    let untouched = (Slides::Not, Hurt::Not);
    let cases = [
        ("near", (Slides::Whole, Hurt::Full)),
        ("walled", (Slides::ToTheWall, Hurt::Full)),
        ("resister", untouched),
        ("saver", saver),
    ];
    let creatures = crowd(5.0);
    let (mut ok, mut lines, mut full) = (true, Vec::new(), 0);
    for (name, wanted) in cases {
        let at = (SORTS.iter().position(|sort| *sort == name)).ok_or("no such sort")?;
        let mut bed = Bed::new(game, (0.0, 0.0), &creatures, msec)?;
        let row = FORCE_POWER_FORCE_PUSH;
        let changes = bed.watch(Act::Cast { row, at: Some(at) }, None)?;
        if name == "near" {
            full = changes[at].hurt;
        }
        let others = (changes.iter().enumerate())
            .filter(|(n, change)| *n != at && !change.fits(untouched, full))
            .count();
        let fits = changes[at].fits(wanted, full) && others == 0;
        ok &= fits;
        lines.push(format!(
            "{name}{}: {}, {others} others touched",
            if fits { "" } else { " (WRONG)" },
            changes[at]
        ));
    }
    check(ok, lines.join("; "))
}

/// The rows of `spells.2da` for the grenades that both games have, and for the
/// two more that KOTOR 2 has.
const GRENADES: std::ops::RangeInclusive<u16> = 87..=95;
const TSL_GRENADES: std::ops::RangeInclusive<u16> = 186..=187;

/// Each of `rows` thrown at an enemy that fails its saves. The grenade's
/// script finds the enemy where it stands: it is hurt, or an effect is on it.
fn grenades(game: (&ModuleData, &Library), rows: impl Iterator<Item = u16>, msec: u32) -> Found {
    let (mut thrown, mut missed) = (0, Vec::new());
    for row in rows {
        let mut bed = Bed::new(game, (5.0, -7.5), &[enemy((0.0, 0.0), WEAK)], msec)?;
        let at = bed.creatures[0];
        let (_, was) = bed.look(at)?;
        bed.act(Act::Throw { row, at: 0 })?;
        let mut hit = false;
        for _ in 0..WATCHED_MS / u64::from(msec) {
            bed.step();
            let now = bed.now();
            let (_, is) = bed.look(at)?;
            hit |= is.hp < was.hp || is.effects != was.effects || is.force.stunned(now);
        }
        thrown += 1;
        if !hit {
            missed.push(row);
        }
    }
    check(
        missed.is_empty(),
        format!("{thrown} grenades thrown, without an effect: {missed:?}"),
    )
}

/// The proving ground's module with the name, the costs and the Force rules
/// of `game`'s module.
fn ground_of(game: Option<&ModuleData>) -> Result<ModuleData, String> {
    let ground = crate::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    if let Some(game) = game {
        module.game = game.game.clone();
        module.force_costs = game.force_costs.clone();
        module.force_items = game.force_items.clone();
        module.force = crate::module::ForceRules {
            rooms: Vec::new(),
            ..game.force.clone()
        };
    }
    Ok(module)
}

/// The probes with a game's own scripts, from any `level` of the game.
///
/// In KOTOR a target that makes its save against Force Push or Force Wave is
/// pushed all the same. In KOTOR 2 it is not. Both games push every enemy a
/// thermal detonator reaches.
pub fn game_probes(level: &Level) -> Result<Checks, String> {
    let own = level.module().ok_or("the level has no module")?;
    let library = level.scripts().ok_or("the level has no scripts")?;
    let module = ground_of(Some(own))?;
    let tsl = Game::named(&own.game) == Game::Tsl;
    let game = (&module, &**library);
    let saver = if tsl {
        (Slides::Not, Hurt::Half)
    } else {
        (Slides::Whole, Hurt::Half)
    };
    let (none, whole, wall) = (
        (Slides::Not, Hurt::Not),
        (Slides::Whole, Hurt::Full),
        (Slides::ToTheWall, Hurt::Full),
    );
    let wave = [whole, whole, wall, none, saver, none, none];
    let whirled = |slides| (slides, Hurt::Any);
    let lifted = [
        whirled(Slides::Whole),
        whirled(Slides::Whole),
        whirled(Slides::ToTheWall),
        none,
        whirled(Slides::Not),
        none,
        none,
    ];
    let (struck, spared) = ((Slides::Not, Hurt::Full), (Slides::Not, Hurt::Half));
    let storm = [struck, struck, struck, none, spared, none, none];
    let blast = |slides| (slides, Hurt::Any);
    let thermal_wanted = [
        blast(Slides::Whole),
        blast(Slides::Whole),
        blast(Slides::ToTheWall),
        blast(Slides::Whole),
        blast(Slides::Whole),
        blast(Slides::Whole),
        none,
    ];
    let all = |run: &dyn Fn(u32) -> Found| -> Found {
        STEPS_MS
            .map(|msec| run(msec).map_err(|e| format!("at {msec} ms a step: {e}")))
            .into_iter()
            .collect::<Result<Vec<_>, _>>()
            .map(|mut said| said.swap_remove(0))
    };
    Ok(vec![
        ("force_push", all(&|msec| push(game, saver, msec))),
        (
            "force_wave",
            all(&|msec| round_the_caster(game, (FORCE_POWER_FORCE_WAVE, 15.0), &wave, msec)),
        ),
        (
            "force_whirlwind",
            all(&|msec| {
                let power = (whirlwind as Aimed, 5.0);
                round_the_target(game, power, (Slides::Not, &lifted), msec)
            }),
        ),
        (
            "force_storm_at_a_target",
            all(&|msec| {
                let power = (storm_at as Aimed, 12.0);
                round_the_target(game, power, (Slides::Not, &storm), msec)
            }),
        ),
        (
            "force_storm_round_the_jedi",
            all(&|msec| round_the_caster(game, (FORCE_POWER_FORCE_STORM, 12.0), &storm, msec)),
        ),
        (
            "thermal_detonator",
            all(&|msec| {
                let grenade = (thermal as Aimed, 4.0);
                round_the_target(game, grenade, (Slides::Whole, &thermal_wanted), msec)
            }),
        ),
        (
            "every_grenade",
            all(&|msec| {
                let more = TSL_GRENADES.filter(|_| tsl);
                grenades(game, GRENADES.chain(more), msec)
            }),
        ),
    ])
}

const CATALOG: &str = r#"
int SHAPE_SPELLCYLINDER = 0;
int SHAPE_SPHERE = 4;
int OBJECT_TYPE_CREATURE = 1;
int DURATION_TYPE_INSTANT = 0;
int DURATION_TYPE_TEMPORARY = 1;
int DAMAGE_TYPE_UNIVERSAL = 8;
// 0
object GetFirstObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight = FALSE, int nObjectFilter = 1, vector vOrigin = [0.0,0.0,0.0]);
// 1
object GetNextObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight = FALSE, int nObjectFilter = 1, vector vOrigin = [0.0,0.0,0.0]);
// 2
location GetSpellTargetLocation();
// 3
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);
// 4
effect EffectDamage(int nDamageAmount, int nDamageType = DAMAGE_TYPE_UNIVERSAL, int nDamagePower = 0);
// 5
effect EffectForcePushed();
// 6
int ReflexSave(object oCreature, int nDC, int nSaveType = 0, object oSaveVersus = OBJECT_SELF);
// 7
int ResistForce(object oSource, object oTarget);
// 8
int GetIsEnemy(object oTarget, object oSource = OBJECT_SELF);
// 9
effect EffectForcePushTargeted(location lCentre, int nIgnoreTestDirectLine = 0);
"#;

/// How far the made-up script of a power reaches (metres), the DC of its
/// save, and its damage. A creature that makes the save takes half.
const REACH_M: f32 = 6.0;
/// How far the made-up script of an item reaches: not from the middle of a
/// body to its feet.
const RAY_M: f32 = 0.3;
/// An item's row in both games' `spells.2da`.
const RAY: u16 = 116;
const SAVE_DC: i32 = 15;
const DAMAGE: i32 = 8;
/// The whole damage as hit points count it, in hundredths.
const FULL: i32 = DAMAGE * 100;

/// A power's script as KOTOR 2 writes Force Wave: it walks the creatures in
/// the `shape` of a number and a size, for the place of the cast, and leaves
/// out all but the enemies that do not resist. A creature that fails its save
/// takes the damage and is pushed by `push`. One that makes it takes half. The
/// assembler has no loops and no variables, so each step for the creature
/// number `n` walks to it again.
fn area((shape, size): (i32, f32), push: Expr) -> Result<fmt_odyssey::ncs::Ncs, String> {
    let catalog = Catalog::parse(CATALOG).map_err(|e| format!("{e:?}"))?;
    let found = |n: usize| {
        let routine = if n == 0 {
            "GetFirstObjectInShape"
        } else {
            "GetNextObjectInShape"
        };
        call(
            routine,
            [
                Expr::Int(shape),
                Expr::Float(size),
                call("GetSpellTargetLocation", []),
                Expr::Int(0),
                Expr::Int(1),
                Expr::Vector([0.0; 3]),
            ],
        )
    };
    // The statement `last`, which asks for the creature number `n` once,
    // after the walk to the one before it.
    let at = |n: usize, last: Expr| (0..n).map(found).chain([last]).collect::<Vec<_>>();
    let apply = |n: usize, (kind, seconds): (i32, f32), effect: Expr| {
        let args = [Expr::Int(kind), effect, found(n), Expr::Float(seconds)];
        at(n, call("ApplyEffectToObject", args))
    };
    let damage = |n: usize, amount: i32| {
        let made = [Expr::Int(amount), Expr::Int(8), Expr::Int(0)];
        apply(n, (0, 0.0), call("EffectDamage", made))
    };
    let half = DAMAGE / 2;
    let statements: Vec<Expr> = (0..8)
        .flat_map(|n| {
            let mut unsaved = damage(n, DAMAGE - half);
            unsaved.extend(apply(n, (1, 0.2), push.clone()));
            let save = [found(n), Expr::Int(SAVE_DC), Expr::Int(0), Expr::Me];
            let mut caught = damage(n, half);
            caught.extend(at(n, when(not(call("ReflexSave", save)), unsaved)));
            let resists = call("ResistForce", [Expr::Me, found(n)]);
            let enemy = call("GetIsEnemy", [found(n), Expr::Me]);
            at(n, when(enemy, at(n, when(not(resists), caught))))
        })
        .collect();
    script(&catalog, &statements)
}

/// The powers whose scripts are made up for `probes`. Force Wave's pushes away
/// from the Jedi, and Force Whirlwind's away from the place of the cast. Force
/// Storm's pushes away from the Jedi in a line. An item's pushes as Force
/// Whirlwind's, but only right at the place of the cast.
fn made_up() -> Result<Library, String> {
    let from_place = call(
        "EffectForcePushTargeted",
        [call("GetSpellTargetLocation", []), Expr::Int(0)],
    );
    let from_jedi = call("EffectForcePushed", []);
    let (line, sphere) = (0, 4);
    let whirlwind = FORCE_POWER_FORCE_WHIRLWIND;
    let scripts = [
        (
            FORCE_POWER_FORCE_WAVE,
            "wave",
            (sphere, REACH_M),
            from_jedi.clone(),
        ),
        (
            whirlwind,
            "whirlwind",
            (sphere, REACH_M),
            from_place.clone(),
        ),
        (FORCE_POWER_FORCE_STORM, "storm", (line, LINE_M), from_jedi),
        (RAY, "ray", (sphere, RAY_M), from_place),
    ];
    let hostile = Talent {
        hostile: true,
        reach_dm: 150,
        ..Talent::default()
    };
    let rows = 1 + scripts
        .iter()
        .map(|(row, ..)| usize::from(*row))
        .fold(0, usize::max);
    let mut talents = Talents {
        spells: vec![hostile; rows],
        impacts: vec![String::new(); rows],
        ..Talents::default()
    };
    let mut made = Vec::new();
    for (row, name, shape, push) in scripts {
        talents.impacts[usize::from(row)] = name.into();
        made.push((name, area(shape, push)?));
    }
    Ok(crate::probe::library_with(CATALOG, made, talents))
}

/// The Jedi in the middle of `creatures`, at 30 steps a second.
fn made_up_bed(creatures: &[Creature], library: Library) -> Result<Bed, String> {
    let module = ground_of(None)?;
    Bed::new((&module, &library), (0.0, 0.0), creatures, STEPS_MS[1])
}

/// A world saved and loaded while creatures slide goes on as the world that
/// was not saved. A guest in co-op gets its world the same way.
fn saved_half_way() -> Found {
    let library = made_up()?;
    let bed = || made_up_bed(&crowd(REACH_M), library.clone());
    let mut played = bed()?;
    let near = played.creatures[0];
    let (stood, _) = played.look(near)?;
    played.act(WAVE)?;
    let half_way = played.until_sliding(near)?;
    let saved = played.world.snapshot().encode();
    let snapshot = crate::Snapshot::decode(&saved).map_err(|e| format!("{e:?}"))?;
    let mut loaded = bed()?;
    let level = loaded.world.level().clone();
    (loaded.world.restore_from(&snapshot, &level)).map_err(|e| e.to_string())?;
    (loaded.world).set_script_state(played.world.script_state().clone());
    let mut parted = None;
    for step in 0..100 {
        played.step();
        loaded.step();
        if played.world.snapshot().hash() != loaded.world.snapshot().hash() {
            parted = Some(step);
            break;
        }
    }
    let end = apart(loaded.look(near)?.0, stood);
    check(
        (1.0..4.5).contains(&half_way) && (end - PUSHED_M).abs() < 0.05 && parted.is_none(),
        format!("saved {half_way:.2} m back, ended {end:.2} m back, apart at step {parted:?}"),
    )
}

/// A cast whose script waits keeps in a save, and in a recording, who finds
/// its targets. A file from before it said so reads as a real-time cast.
fn delayed_cast_kept() -> Found {
    let mut bed = made_up_bed(&crowd(REACH_M), made_up()?)?;
    let snapshot = bed.world.snapshot();
    let world = &bed.world;
    let waits = |delivery| {
        let mut state = world.script_state().clone();
        state.delayed.push(Delayed {
            due_ms: 500,
            order: 1,
            caller: ObjectId(bed.caster.0),
            script: "wave".into(),
            deferred: Deferred {
                resume: 0,
                globals: Vec::new(),
                locals: Vec::new(),
            },
            spell: Some(Cast {
                caster: ObjectId(bed.caster.0),
                row: FORCE_POWER_FORCE_WAVE,
                target: ObjectId(bed.creatures[0].0),
                at: [0.0; 3],
                caught: Vec::new(),
                rolled: Vec::new(),
                from_item: false,
                area_effect: None,
                delivery,
            }),
            talk: None,
            cue: None,
            run: None,
            ai: false,
            code: None,
            bench: false,
            origin_cell: crate::CellId::ROOT,
        });
        state
    };
    let kept = |state: &State| {
        state
            .delayed
            .first()?
            .spell
            .as_ref()
            .map(|cast| cast.delivery)
    };
    let written = |state: &State| {
        let mut out = Writer::default();
        state.encode(&mut out);
        out.0
    };
    let state = waits(CastDelivery::Script);
    let (now, real_time) = (written(&state), written(&waits(CastDelivery::RealTime)));
    // The only byte that differs says who finds the targets. The older version
    // has no such byte.
    let at = (now.iter().zip(&real_time))
        .position(|(now, then)| now != then)
        .ok_or("nothing says who finds the targets")?;
    let older = |file: &[u8], since: u32, has_delivery: bool| -> Result<Vec<u8>, String> {
        let section = |script: &[u8]| {
            let mut out = Writer::default();
            out.section(script);
            out.0
        };
        let new = section(&now);
        // Both older formats predate the trailing Sandbox presence flag.
        let legacy = now.strip_suffix(&[0]).ok_or("expected Story scripts")?;
        let old = if has_delivery {
            section(legacy)
        } else {
            section(&[&legacy[..at], &legacy[at + 1..]].concat())
        };
        let start = (file.windows(new.len()))
            .position(|part| part == new)
            .ok_or("the file has no scripts")?;
        let mut file = [&file[..start], &old, &file[start + new.len()..]].concat();
        // The version comes after the four letters that name the format.
        file[4..8].copy_from_slice(&(since - 1).to_le_bytes());
        Ok(file)
    };
    let hz = crate::TickRate::default().hz();
    let save = Save {
        hz,
        level: world.level().id(),
        snapshot: snapshot.clone(),
        script: state.clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    }
    .encode();
    let recording = Recorder::new(hz, snapshot.clone(), world.level(), 1, world.stance_ids())
        .with_script(state)
        .finish(&snapshot)
        .encode();
    let saved = |file: &[u8]| Save::decode(file).map(|save| kept(&save.script));
    let recorded = |file: &[u8]| Recording::decode_converting(file).map(|r| kept(&r.script));
    let found = [
        saved(&save),
        saved(&older(
            &save,
            crate::since::save::CLASSIC_FORCE_PUSH.1,
            false,
        )?),
        recorded(&recording),
        recorded(&older(&recording, Recording::CLASSIC_FORCE_PUSH, false)?),
    ];
    let before_sandbox = recorded(&older(&recording, Recording::SANDBOX_PROGRESSION, true)?);
    let wanted = [CastDelivery::Script, CastDelivery::RealTime];
    check(
        matches!(before_sandbox, Ok(Some(CastDelivery::Script)))
            && (found.iter().zip(wanted.iter().cycle()))
                .all(|(found, wanted)| found.as_ref().is_ok_and(|found| *found == Some(*wanted))),
        format!(
            "a save, an older save, a recording and an older recording: {found:?}, pre-Sandbox recording: {before_sandbox:?}"
        ),
    )
}

/// The Jedi's own Force Wave.
const WAVE: Act = Act::Cast {
    row: FORCE_POWER_FORCE_WAVE,
    at: None,
};

/// A push hurts a turret, and does not move it or knock it down.
fn turret() -> Found {
    let mut creatures = crowd(REACH_M);
    creatures[1].turret = true;
    let mut bed = made_up_bed(&creatures, made_up()?)?;
    let changes = bed.watch(WAVE, None)?;
    let (free, fixed) = (changes[0], changes[1]);
    check(
        free.fits((Slides::Whole, Hurt::Full), free.hurt)
            && fixed.fits((Slides::Not, Hurt::Full), free.hurt),
        format!("the turret: {fixed}; another creature: {free}"),
    )
}

/// Where the scripts below send the creature nearest the Jedi. Nobody stands in
/// its way there.
const ELSEWHERE: Spot = (-15.0, 15.0);

/// A script that moves a sliding creature to a place ends its slide there.
fn moved_half_way() -> Found {
    let mut bed = made_up_bed(&crowd(REACH_M), made_up()?)?;
    let near = bed.creatures[0];
    bed.act(WAVE)?;
    bed.until_sliding(near)?;
    let place @ [x, y, _] = ground_point(ELSEWHERE.0, ELSEWHERE.1, 0.0);
    let to = Target::Point(place, 0.0);
    bed.queue(near, Action::Jump { to });
    bed.step();
    let mut slides = false;
    bed.alter(near, |body, _| slides = slide::sliding(body));
    bed.pass(500);
    let off = apart(bed.look(near)?.0, [x, y]);
    check(
        off < OFF_M && !slides,
        format!("{off:.2} m from the place, still sliding {slides}"),
    )
}

/// A creature that a script sends somewhere is pushed on its way. It lies where
/// the slide ended. The clocks of its walk wait until it is up again, and then
/// it goes there.
fn sent_on_its_way() -> Found {
    let mut bed = made_up_bed(&crowd(REACH_M), made_up()?)?;
    let near = bed.creatures[0];
    let place @ [x, y, _] = ground_point(ELSEWHERE.0, ELSEWHERE.1, 0.0);
    let walk = Action::Move {
        to: Target::Point(place, 0.0),
        run: true,
        range: 0.5,
        force_ms: None,
    };
    bed.queue(near, walk);
    bed.act(WAVE)?;
    bed.until_sliding(near)?;
    let started = |bed: &Bed| {
        let queues = &bed.world.script_state().actions;
        queues
            .get(&near.0)
            .and_then(|queue| queue.first()?.started_ms)
    };
    // How old the clock of the script's action gets, and how old the one that
    // says that the walk is blocked.
    let (mut down_ms, mut late_ms) = (0, [0; 2]);
    // Where the slide ended, and how far from there the creature gets while it
    // is down.
    let (mut lies, mut crept_m) = (None, 0.0f32);
    loop {
        bed.step();
        let (at, fighter) = bed.look(near)?;
        if !fighter.saber.floored() {
            break;
        }
        let mut slides = false;
        bed.alter(near, |body, _| slides = slide::sliding(body));
        if !slides {
            crept_m = crept_m.fmax(apart(at, *lies.get_or_insert(at)));
        }
        down_ms += bed.msec;
        let blocked = fighter.mind.walker.map(|walker| walker.since_ms);
        for (late_ms, since) in late_ms.iter_mut().zip([started(&bed), blocked]) {
            *late_ms = since.map_or(0, |since| bed.now() - since).max(*late_ms);
        }
    }
    bed.pass(10_000);
    let off = apart(bed.look(near)?.0, [x, y]);
    check(
        down_ms > 2000
            && lies.is_some()
            && crept_m < 0.01
            && late_ms.iter().all(|ms| *ms <= 2 * u64::from(bed.msec))
            && off < 1.0,
        format!(
            "down {down_ms} ms, moved {crept_m:.2} m while down, its clocks {late_ms:?} ms old, \
             {off:.2} m from the place"
        ),
    )
}

/// How far the made-up line of Force Storm reaches (metres).
const LINE_M: f32 = 9.0;

/// The script's search for a line finds the enemies on a line that leans, and
/// neither one beside it nor one that is out of the area.
fn line_through_the_script() -> Found {
    let creatures = [(2.0, 1.5), (5.2, 3.9), (4.0, -1.0), (3.6, 2.7)].map(|at| enemy(at, WEAK));
    let mut bed = made_up_bed(&creatures, made_up()?)?;
    let away = bed.creatures[3];
    let mut bodies = bed.world.world.query::<(bevy_ecs::prelude::Entity, &Id)>();
    let gone = (bodies.iter(&bed.world.world))
        .find(|(_, id)| id.0 == away)
        .map(|(entity, _)| entity)
        .ok_or("no creature")?;
    bed.world.world.entity_mut(gone).insert(Away);
    let mut before = Vec::new();
    for who in bed.creatures.clone() {
        before.push(bed.health(who)?);
    }
    bed.act(storm_at(0))?;
    let mut found_away = false;
    for _ in 0..WATCHED_MS / u64::from(bed.msec) {
        bed.step();
        let applied = &bed.world.script_state().applied;
        found_away |= applied.iter().any(|effect| effect.target.0 == away.0);
    }
    let mut hurt = Vec::new();
    for (who, before) in bed.creatures.clone().into_iter().zip(before) {
        hurt.push(before - bed.health(who)?);
    }
    check(
        hurt == [FULL, FULL, 0, 0] && !found_away,
        format!(
            "damage on the line, further along it, beside it and out of the area: {hurt:?}, \
             found the one out of the area {found_away}"
        ),
    )
}

/// The script of an item that a player uses on a creature gets the creature's
/// feet as the place.
fn item_at_the_feet() -> Found {
    let ray = ItemFacts {
        stacking: 10,
        spell: Some(ItemSpell { row: RAY, cost: 1 }),
        ..super::super::containers::plain("ray")
    };
    let catalog = Catalogue::new([ray]);
    let library = made_up()?.with_items(catalog.clone());
    let mut bed = made_up_bed(&[enemy((0.0, 3.0), WEAK)], library)?;
    let mut state = bed.world.script_state().clone();
    let item = state
        .make_item(&catalog, "ray", crate::inventory::PARTY, 1, None)
        .ok_or("no item")?;
    bed.world.set_script_state(state);
    let (who, target) = (bed.caster.0, bed.creatures[0]);
    let before = bed.health(target)?;
    bed.press(crate::action::Action::UseItem {
        who,
        item: item.0,
        target: target.0,
    });
    bed.pass(1000);
    let hurt = before - bed.health(target)?;
    check(hurt == FULL, format!("{hurt} damage"))
}

/// The probes without an install, with made-up scripts.
pub fn probes() -> Checks {
    let whole = (Slides::Whole, Hurt::Full);
    let none = (Slides::Not, Hurt::Not);
    let wanted = [
        whole,
        whole,
        (Slides::ToTheWall, Hurt::Full),
        none,
        (Slides::Not, Hurt::Half),
        none,
        none,
    ];
    let run = |aimed: bool, msec: u32| -> Found {
        let (module, library) = (ground_of(None)?, made_up()?);
        let game = (&module, &library);
        if aimed {
            let power = (whirlwind as Aimed, REACH_M);
            round_the_target(game, power, (Slides::Whole, &wanted), msec)
        } else {
            round_the_caster(game, (FORCE_POWER_FORCE_WAVE, REACH_M), &wanted, msec)
        }
    };
    let mut checks = crate::script::shape_probes();
    checks.extend(super::super::slide::probes::probes());
    checks.extend([
        ("area_round_the_jedi", run(false, STEPS_MS[0])),
        ("area_round_the_jedi_at_30_hz", run(false, STEPS_MS[1])),
        ("area_round_the_target", run(true, STEPS_MS[0])),
        ("area_round_the_target_at_30_hz", run(true, STEPS_MS[1])),
        ("slide_saved_half_way", saved_half_way()),
        ("delayed_cast_kept", delayed_cast_kept()),
        ("slide_ends_where_a_script_moves_it", moved_half_way()),
        ("scripted_walk_waits_for_the_fall", sent_on_its_way()),
        ("turret_is_not_moved", turret()),
        ("line_through_the_script", line_through_the_script()),
        ("item_aims_at_the_feet", item_at_the_feet()),
    ]);
    checks
}
