//! The probes of Force powers in Classic combat. `kjk sim probes --only
//! "classic force"` needs no install and uses a made-up script. `kjk sim
//! probes --only "classic force scripts"` uses each game's own scripts, which
//! the program hands to `game_probes`.
//!
//! A power's script finds its own targets there, and its push slides them
//! back (`script::CastDelivery`, `world::slide`). Each probe puts one
//! creature of every sort on a flat floor and casts one power:
//! - `near` and `edge` fail their saves and have a free way behind them.
//!   `edge` stands one metre inside the circle the power reaches;
//! - `walled` fails its saves, and has a wall 1.4 m behind it;
//! - `resister` resists every power;
//! - `saver` makes every save;
//! - `ally` stands inside the circle and belongs to the player's party;
//! - `outside` stands one metre outside the circle.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use collision::{CollisionWorld as _, Contents, LevelBuilder, Tag, UNIT};
use script_ncs::asm::{Expr, call, not, script, when};
use script_ncs::catalog::Catalog;

use super::super::{Clock, Fighting, Id, Player, SimWorld};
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
use crate::math::{self, DetFloat as _};
use crate::module::{ModuleData, ObjectData, ObjectKind, Placement, Repute};
use crate::motion::{AnimTable, MotionState};
use crate::probe::{Checks, check};
use crate::script::{Library, Talent, Talents};
use crate::snapshot::{Kind, SimId};
use crate::{Level, StepReason, WorldConfig};

type Found = Result<String, String>;
type Spot = (f32, f32);

/// A creature of a probe, and where it stands.
#[derive(Clone, Copy)]
struct Creature {
    at: Spot,
    sheet: Sheet,
    resists: bool,
}

/// The floor's half width and the wall's near face (metres).
const FLOOR_HALF_M: f32 = 24.0;
const WALL_X_M: f32 = 5.0;
/// How far a push slides a creature whose way is free, in both games.
const PUSHED_M: f32 = 5.0;
/// How far a slide may end from where it should (metres). A grenade bursts a
/// little above the floor, and at 30 steps a second up to 0.2 m beside its
/// target. The direction of its push is therefore a few degrees off.
const OFF_M: f32 = 0.02;
const GRENADE_OFF_M: f32 = 0.4;
/// How long each probe watches after the cast (ms): past the longest wait in
/// a script and the time a pushed creature needs to get up.
const WATCHED_MS: u64 = 4000;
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
        let mut input = TickInput::default();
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
                let away = [from[0] - centre[0], from[1] - centre[1]];
                let length = (away[0] * away[0] + away[1] * away[1]).sqrt().fmax(1e-6);
                let went = [to[0] - from[0], to[1] - from[1]];
                Ok(Change {
                    back_m: (went[0] * away[0] + went[1] * away[1]) / length,
                    aside_m: ((went[0] * away[1] - went[1] * away[0]) / length).abs(),
                    hurt: was.hp - is.hp,
                    down_ms,
                    up: !is.saber.floored() && !is.force.stunned(now),
                })
            })
            .collect()
    }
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
    /// Whether it slid as `slides` says, to within `off_m`, and took the
    /// damage `hurt` of `full`.
    fn fits(&self, slides: Slides, hurt: Hurt, (full, off_m): (i32, f32)) -> bool {
        let slid = match slides {
            Slides::Not => self.back_m.abs() < off_m,
            Slides::Whole => (self.back_m - PUSHED_M).abs() < off_m,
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
        slid && hurt && down && self.aside_m < off_m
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
    }
}

/// The saves of a creature that fails every one, and of one that makes every
/// one.
const WEAK: i8 = -20;
const TOUGH: i8 = 100;

/// The sorts of `SORTS` round the middle of the floor, for a power that
/// reaches `reach_m`.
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
        enemy((2.5, -2.5), TOUGH),
        ally,
        enemy((0.0, -1.0 - reach_m), WEAK),
    ]
}

/// Checks what `act` did to the crowd against `wanted`. `skipped` creatures
/// at the start of the list are not part of the crowd.
fn told(changes: &[Change], skipped: usize, wanted: &Wanted, off_m: f32) -> Found {
    let crowd = &changes[skipped..];
    let full = crowd[0].hurt;
    let mut ok = true;
    let mut lines = Vec::new();
    for ((name, change), (slides, hurt)) in SORTS.iter().zip(crowd).zip(wanted) {
        let fits = change.fits(*slides, *hurt, (full, off_m));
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
    told(&changes, 0, wanted, OFF_M)
}

/// A power of an area aimed at one enemy in the middle of the crowd. The
/// Jedi stands 9 m away.
fn round_the_target(
    game: (&ModuleData, &Library),
    (act, reach_m): (Aimed, f32),
    wanted: &Wanted,
    msec: u32,
) -> Found {
    let mut creatures = vec![enemy((0.0, 0.0), WEAK)];
    creatures.extend(crowd(reach_m));
    let mut bed = Bed::new(game, (5.0, -7.5), &creatures, msec)?;
    let changes = bed.watch(act(0), Some(0))?;
    let off_m = match act(0) {
        Act::Cast { .. } => OFF_M,
        Act::Throw { .. } => GRENADE_OFF_M,
    };
    let found = told(&changes, 1, wanted, off_m);
    let aimed = format!("the one aimed at: {} damage; ", changes[0].hurt);
    match found {
        Ok(found) if changes[0].hurt > 0 => Ok(aimed + &found),
        Ok(found) | Err(found) => Err(aimed + &found),
    }
}

/// Force Push at each sort of enemy, one at a time. Nobody else near it is
/// hurt or moved.
fn push(game: (&ModuleData, &Library), saver: (Slides, Hurt), msec: u32) -> Found {
    let (slid, full) = (Slides::Whole, Hurt::Full);
    let cases = [
        ("near", slid, full),
        ("walled", Slides::ToTheWall, full),
        ("resister", Slides::Not, Hurt::Not),
        ("saver", saver.0, saver.1),
    ];
    let creatures = crowd(5.0);
    let (mut ok, mut lines, mut full) = (true, Vec::new(), 0);
    for (name, slides, hurt) in cases {
        let at = (SORTS.iter().position(|sort| *sort == name)).ok_or("no such sort")?;
        let mut bed = Bed::new(game, (0.0, 0.0), &creatures, msec)?;
        let row = FORCE_POWER_FORCE_PUSH;
        let changes = bed.watch(Act::Cast { row, at: Some(at) }, None)?;
        if name == "near" {
            full = changes[at].hurt;
        }
        let others = (changes.iter().enumerate())
            .filter(|(n, change)| *n != at && !change.fits(Slides::Not, Hurt::Not, (full, OFF_M)))
            .count();
        let fits = changes[at].fits(slides, hurt, (full, OFF_M)) && others == 0;
        ok &= fits;
        lines.push(format!(
            "{name}{}: {}, {others} others touched",
            if fits { "" } else { " (WRONG)" },
            changes[at]
        ));
    }
    check(ok, lines.join("; "))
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
                round_the_target(game, power, &lifted, msec)
            }),
        ),
        (
            "force_storm_at_a_target",
            all(&|msec| {
                let power = (storm_at as Aimed, 12.0);
                round_the_target(game, power, &storm, msec)
            }),
        ),
        (
            "force_storm_round_the_jedi",
            all(&|msec| round_the_caster(game, (FORCE_POWER_FORCE_STORM, 12.0), &storm, msec)),
        ),
        (
            "thermal_detonator",
            all(&|msec| round_the_target(game, (thermal as Aimed, 4.0), &thermal_wanted, msec)),
        ),
    ])
}

const CATALOG: &str = r#"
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
const SAVE_DC: i32 = 15;
const DAMAGE: i32 = 8;

/// A power's script as KOTOR 2 writes Force Wave: it walks the creatures in
/// a sphere round the place of the cast, and leaves out all but the enemies
/// that do not resist. A creature that fails its save takes the damage and is
/// pushed by `push`. One that makes it takes half. The assembler has no loops
/// and no variables, so each step for the creature number `n` walks to it
/// again.
fn area(push: Expr) -> Result<fmt_odyssey::ncs::Ncs, String> {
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
                Expr::Int(4),
                Expr::Float(REACH_M),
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

/// The powers whose scripts are made up for `probes`: Force Wave's pushes away
/// from the Jedi, and Force Whirlwind's away from the place of the cast.
fn made_up() -> Result<Library, String> {
    let from_place = call(
        "EffectForcePushTargeted",
        [call("GetSpellTargetLocation", []), Expr::Int(0)],
    );
    let scripts = [
        (
            FORCE_POWER_FORCE_WAVE,
            "probe_wave",
            call("EffectForcePushed", []),
        ),
        (FORCE_POWER_FORCE_WHIRLWIND, "probe_whirlwind", from_place),
    ];
    let hostile = Talent {
        hostile: true,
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
    for (row, name, push) in scripts {
        talents.impacts[usize::from(row)] = name.into();
        made.push((name, area(push)?));
    }
    Ok(crate::probe::library_with(CATALOG, made, talents))
}

/// A world saved and loaded while creatures slide goes on as the world that
/// was not saved. A guest in co-op gets its world the same way.
fn saved_half_way() -> Found {
    let (module, library) = (ground_of(None)?, made_up()?);
    let creatures = crowd(REACH_M);
    let bed = || Bed::new((&module, &library), (0.0, 0.0), &creatures, STEPS_MS[1]);
    let mut played = bed()?;
    let near = played.creatures[0];
    let (stood, _) = played.look(near)?;
    let row = FORCE_POWER_FORCE_WAVE;
    played.act(Act::Cast { row, at: None })?;
    let went = |bed: &mut Bed| -> Result<f32, String> {
        let (at, _) = bed.look(near)?;
        Ok(math::length([at[0] - stood[0], at[1] - stood[1], 0.0]))
    };
    for _ in 0..60 {
        played.step();
        if went(&mut played)? > 1.0 {
            break;
        }
    }
    let half_way = went(&mut played)?;
    let saved = played.world.snapshot().encode();
    let snapshot = crate::Snapshot::decode(&saved).map_err(|e| format!("{e:?}"))?;
    let mut loaded = bed()?;
    let level = loaded.world.level().clone();
    (loaded.world.restore_from(&snapshot, &level)).map_err(|e| e.to_string())?;
    (loaded.world).set_script_state(played.world.script_state().clone());
    let mut apart = None;
    for step in 0..100 {
        played.step();
        loaded.step();
        if played.world.snapshot().hash() != loaded.world.snapshot().hash() {
            apart = Some(step);
            break;
        }
    }
    let end = went(&mut loaded)?;
    check(
        (1.0..4.5).contains(&half_way) && (end - PUSHED_M).abs() < 0.05 && apart.is_none(),
        format!("saved {half_way:.2} m back, ended {end:.2} m back, apart at step {apart:?}"),
    )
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
            round_the_target(game, power, &wanted, msec)
        } else {
            round_the_caster(game, (FORCE_POWER_FORCE_WAVE, REACH_M), &wanted, msec)
        }
    };
    let mut checks = crate::script::shape_probes();
    checks.extend([
        ("area_round_the_jedi", run(false, STEPS_MS[0])),
        ("area_round_the_jedi_at_30_hz", run(false, STEPS_MS[1])),
        ("area_round_the_target", run(true, STEPS_MS[0])),
        ("area_round_the_target_at_30_hz", run(true, STEPS_MS[1])),
        ("slide_saved_half_way", saved_half_way()),
    ]);
    checks
}
