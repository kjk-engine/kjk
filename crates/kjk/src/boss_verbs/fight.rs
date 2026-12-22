//! A staged fight on the grey-box arena's floor (`kjk_game::arena`, on the
//! data of a module of the game), stepped headless on the authority with
//! nothing drawn, and the Force's numbers read off it.
//!
//! - **Sides.** The heroes stand at the arena's spawn and the foes
//!   `APART_M` ahead of them, side by side. Every foe is a creature of the
//!   game's own template, killable, on a hostile faction. A hero is a
//!   creature in the party, played by the companion AI as the game plays a
//!   companion, or the seat's own character, played by a driver (`Drive`).
//!   With no hero on the seat, the seat stands aside, neutral and
//!   unkillable, as in `kjk combat balance`.
//! - **Drivers.** `Drive::Powers` uses only Force powers, the first of its
//!   list that the character knows, can pay for and may use now. A held
//!   power (lightning, drain, a grip) is held for `HOLD_MS` at most.
//!   `Drive::SaberSpeed` is the balance bot with a lightsaber
//!   (`balance_verbs::bot`), and it uses its best Force Speed whenever no
//!   speed is running.
//! - **Measures.** A power is counted as used when the character pressed
//!   the Force button with that power chosen, or held it, and its Force
//!   points fell within `PAID_MS` of the press. The Force points it fell by
//!   are that power's. Points that fall at other times (saber specials,
//!   jumps) are counted apart. Damage a hero or foe deals with a weapon is
//!   the weapon's. Damage without a weapon is the power its dealer used
//!   last, when that use was at most `LINGER_MS` before, and otherwise
//!   other damage (a script, a grenade, a fall).
//!
//! The fight ends when every foe or every hero is dead, or at the time cap.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use sim::combat::fighter::Outcome;
use sim::combat::saber::{SaberRules, Style};
use sim::combat::sheet::{factions, flags};
use sim::combat::{Fighter, Sheet, effects, force, mind, spells};
use sim::motion::MotionState;
use sim::{Command, Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, TickRate, buttons, step};

use crate::balance_verbs::bot::{Bot, SKILLS};
use crate::balance_verbs::{call_in, edited, entity_mut, metres, sided};

/// How far ahead of the heroes the foes start, and how far apart
/// (metres) the members of a side stand.
const APART_M: f32 = 8.0;
const ABREAST_M: f32 = 2.0;
/// Where the seat stands aside when no hero is on it (metres on the floor).
const ASIDE_M: [f32; 2] = [8.0, -12.0];
/// The longest a driver holds a held power (ms).
const HOLD_MS: u64 = 2000;
/// How long after a press a fall in Force points is that press's (ms): a
/// KOTOR 2 power is paid as its cast gesture ends.
const PAID_MS: u64 = 2000;
/// How long after a use damage without a weapon is that power's (ms).
const LINGER_MS: u64 = 4000;
/// KOTOR 2's global for the player's level.
const PC_LEVEL: &str = "G_PC_LEVEL";
/// A driver walks toward its foe past this distance (metres).
const CLOSE_M: f32 = 9.0;

/// Who plays a hero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Drive {
    /// The companion AI, the character in the party.
    Ai,
    /// The seat, using only these powers, the first ready one first.
    Powers(Vec<u16>),
    /// The seat with the balance bot's lightsaber and Force Speed.
    SaberSpeed,
}

impl Drive {
    fn seat(&self) -> bool {
        *self != Drive::Ai
    }
}

/// One fighter of a staged fight.
#[derive(Debug, Clone)]
pub(super) struct Entrant {
    pub name: String,
    /// The template it is called in as (its body, and for a foe its sheet).
    pub template: String,
    /// The sheet put in place of the template's, if any.
    pub sheet: Option<Sheet>,
    /// Hit points and Force points to start with (hundredths), else full.
    pub points: Option<(i32, i32)>,
    pub style: Option<Style>,
    pub drive: Drive,
}

/// A fight as it is staged, the same for every seed.
pub(super) struct Staged {
    pub label: String,
    pub level: Level,
    pub heroes: Vec<Entrant>,
    pub foes: Vec<Entrant>,
    pub rules: SaberRules,
    pub cap_ms: u64,
    /// The player's level KOTOR 2's scripts keep (`G_PC_LEVEL`), which a
    /// scaled enemy grows with as it is called in (`combat::balance`).
    pub pc_level: Option<i32>,
}

/// What one fighter did in one fight.
#[derive(Debug, Clone, Default, Serialize)]
pub(super) struct Record {
    pub name: String,
    pub hero: bool,
    /// Its most Force points or Stamina, and what it had at the start and
    /// the end (hundredths), and the least it had.
    pub pool: u16,
    pub force_user: bool,
    pub fp_start: i32,
    pub fp_end: i32,
    pub fp_least: i32,
    pub hp_start: i32,
    pub hp_end: i32,
    pub died_ms: Option<u64>,
    /// Uses, Force points spent (hundredths) and the times (ms) of each
    /// use, by `spells.2da` row.
    pub uses: BTreeMap<u16, u32>,
    pub spent: BTreeMap<u16, i64>,
    pub used_at: Vec<u64>,
    /// Force points that fell with no power used (specials, jumps).
    pub other_spent: i64,
    /// Items used (medpacs, stims, grenades), by their `spells.2da` row.
    pub items: BTreeMap<u16, u32>,
    /// Damage dealt to the other side (hundredths), by what dealt it: a
    /// power's row, `weapon` or `other`.
    pub damage: BTreeMap<String, i64>,
}

/// One fight's outcome.
#[derive(Debug, Clone, Serialize)]
pub(super) struct Fought {
    pub seed: u64,
    /// `won`, `lost`, `both` or `time`.
    pub result: &'static str,
    pub ms: u64,
    pub fighters: Vec<Record>,
}

/// What the tally keeps of a fighter between ticks.
#[derive(Default)]
struct Watch {
    pressed: bool,
    /// A press not yet paid for: its row and when.
    press: Option<(u16, u64)>,
    /// The power used last and when, for its damage.
    last: Option<(u16, u64)>,
    fp: i32,
    /// The item used last and when (`Pack::last`).
    item: (u16, u64),
    seen: BTreeSet<u16>,
    gone: bool,
}

/// The damage key of a power row.
pub(super) fn power_key(row: u16) -> String {
    row.to_string()
}

/// Whether power `row` can harm, so that damage without a weapon after it
/// is its: a throw, lightning, a drain, a grip, a hold, or a power only its
/// script makes. Speed, healing and shields are not.
fn harms(row: u16) -> bool {
    use force::Power;
    match force::of_row(row) {
        Some((power, _)) => matches!(
            power,
            Power::Push | Power::Pull | Power::Lightning | Power::Drain | Power::Grip | Power::Stun | Power::Scripted
        ),
        // Pull's own row, and KOTOR 2's powers only their scripts cast.
        None => true,
    }
}

/// The damage key of an item's `spells.2da` row.
pub(super) fn item_key(row: u16) -> String {
    format!("item {row}")
}

/// `fighter`'s sheet as it fights, with what it wears and what runs on it.
fn sheet_of(snapshot: &Snapshot, id: SimId) -> Option<(Sheet, Fighter)> {
    let entity = snapshot.get(id)?;
    let (sheet, fighter) = (entity.sheet?, entity.fighter?);
    Some((effects::sheet_now(sheet, &fighter, snapshot.time_ms), fighter))
}

/// `entrant` set at `origin` facing `yaw` on `faction`'s side, in the party
/// when it is a hero the AI plays.
fn place(snapshot: &mut Snapshot, id: SimId, entrant: &Entrant, hero: bool, origin: sim::math::Vec3, yaw: f32) -> Result<(), String> {
    let now = snapshot.time_ms;
    let seat_body = snapshot.own(Seat(0)).is_some_and(|seat| seat.id == id);
    let entity = entity_mut(snapshot, id)?;
    let faction = if hero { factions::PLAYER } else { factions::HOSTILE_1 };
    entity.player = Some(MotionState::standing(origin, yaw));
    let sheet = sided(entrant.sheet.or(entity.sheet).ok_or("a fighter without a sheet")?, faction);
    let mut fighter = match (entity.fighter, entrant.sheet) {
        (Some(fighter), None) => fighter,
        _ => {
            let mut fresh = Fighter::of(&sheet);
            fresh.force.regen_at = now + force::regen_every(&sheet.feats, sheet.pool());
            if let Some(made) = entity.fighter {
                fresh.mind = made.mind;
            }
            fresh
        }
    };
    if let Some((hp, fp)) = entrant.points {
        (fighter.hp, fighter.fp) = (hp.max(1), fp.max(0));
    }
    fighter.faction = Some(faction);
    if hero && !seat_body {
        fighter.mind.leader = Some(Seat(0));
    }
    if entrant.style.is_some() {
        fighter.saber.style = entrant.style;
    }
    entity.sheet = Some(sheet);
    entity.fighter = Some(fighter);
    Ok(())
}

/// The fight's world from `seed`: its snapshot, the scripts' state, and the
/// ids of the heroes and of the foes.
fn start(staged: &Staged, seed: u64) -> Result<(SimWorld, Vec<SimId>, Vec<SimId>), String> {
    let on_seat = staged.heroes.iter().find(|hero| hero.drive.seat());
    let seat_sheet = match on_seat.and_then(|hero| hero.sheet) {
        Some(sheet) => sided(sheet, factions::PLAYER),
        None => Sheet {
            faction: factions::NEUTRAL,
            flags: flags::IMMORTAL,
            ..Sheet::dev_soldier()
        },
    };
    let config = sim::WorldConfig {
        seed,
        seats: 1,
        wanderers: 0,
        spawn: kjk_game::arena::SPAWN,
        yaw: kjk_game::arena::YAW,
        sheet: seat_sheet,
        guests: sim::Guests::Avatars,
    };
    let mut world = SimWorld::new(config, staged.level.clone()).map_err(|e| e.to_string())?;
    world.set_saber_rules(staged.rules);
    if let Some(level) = staged.pc_level {
        let mut state = world.script_state().clone();
        sim::script::set_global(&mut state.numbers, PC_LEVEL, level);
        world.set_script_state(state);
    }
    let snapshot = world.snapshot();
    let seat = snapshot.own(Seat(0)).ok_or("no seat")?;
    let seat_id = seat.id;
    let here = seat.player.ok_or("the seat has no body")?.origin;
    let yaw = kjk_game::arena::YAW;
    let (sin, cos) = sim::math::sin_cos_deg(yaw);
    let ahead = [cos, sin, 0.0];
    let across = [-sin, cos, 0.0];
    let at_b = sim::math::mad(here, metres(APART_M), ahead);
    // The n-th member of a side stands this far to the side of its first.
    let abreast = |at: sim::math::Vec3, n: usize| {
        let rank = n.div_ceil(2) as f32;
        let aside = if n % 2 == 1 { rank } else { -rank };
        sim::math::mad(at, metres(ABREAST_M * aside), across)
    };
    let mut heroes = Vec::new();
    for (n, hero) in staged.heroes.iter().enumerate() {
        let at = abreast(here, n);
        let id = if hero.drive.seat() {
            seat_id
        } else {
            let made = call_in(&mut world, Some(&hero.template), 2);
            let &[id] = &made[..] else {
                return Err(format!("{}: {} creatures stand", hero.name, made.len()));
            };
            id
        };
        world = edited(&mut world, &staged.level, |s| place(s, id, hero, true, at, yaw))?;
        heroes.push(id);
    }
    let mut foes = Vec::new();
    for (n, foe) in staged.foes.iter().enumerate() {
        let made = call_in(&mut world, Some(&foe.template), 2);
        let &[id] = &made[..] else {
            return Err(format!("{}: {} creatures stand", foe.name, made.len()));
        };
        let at = abreast(at_b, n);
        world = edited(&mut world, &staged.level, |s| place(s, id, foe, false, at, yaw + 180.0))?;
        foes.push(id);
    }
    if on_seat.is_none() {
        world = edited(&mut world, &staged.level, |s| {
            let seat = entity_mut(s, seat_id)?;
            seat.player = Some(MotionState::standing([metres(ASIDE_M[0]), metres(ASIDE_M[1]), here[2]], yaw));
            Ok(())
        })?;
    }
    Ok((world, heroes, foes))
}

/// The nearest living one of `ids` to `from`, and how far (units).
fn nearest(snapshot: &Snapshot, from: sim::math::Vec3, ids: &[SimId]) -> Option<(SimId, f32)> {
    ids.iter()
        .filter_map(|&id| {
            let entity = snapshot.get(id)?;
            entity.fighter.filter(Fighter::alive)?;
            let at = entity.player?.origin;
            Some((id, sim::math::length(sim::math::sub(at, from))))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Whether `row`'s power may start now for `fighter` (its hand is free and
/// its family's wait is over) and it can pay `cost` (hundredths).
fn ready(fighter: &Fighter, row: u16, cost: i32, now: u64) -> bool {
    let force = &fighter.force;
    let hand_free = force.hand.is_none_or(|(_, until)| until <= now);
    let family = match force::of_row(row).map(|(power, _)| power) {
        Some(force::Power::Push | force::Power::Pull) => force.push_pull_ready,
        Some(force::Power::Grip) => force.grip_ready,
        Some(force::Power::Lightning) => force.lightning_ready,
        Some(force::Power::Drain) => force.drain_ready,
        _ => 0,
    };
    hand_free && family <= now && fighter.fp >= cost
}

/// The seat's driver for one fight.
struct Driver {
    drive: Drive,
    bot: Option<Bot>,
    /// The row held and since when, while a held power runs.
    holding: Option<(u16, u64)>,
    pressed: bool,
}

impl Driver {
    fn new(drive: &Drive, rules: SaberRules, seed: u64) -> Driver {
        let expert = SKILLS.iter().find(|skill| skill.name == "expert").copied().unwrap_or(SKILLS[0]);
        Driver {
            drive: drive.clone(),
            bot: (*drive == Drive::SaberSpeed).then(|| Bot::new(expert, rules, seed)),
            holding: None,
            pressed: false,
        }
    }

    /// The seat's command this tick, `me` its body, `foes` the other side.
    fn command(&mut self, last: &Snapshot, me: SimId, foes: &[SimId], costs: &dyn Fn(u16) -> i32, tick_ms: f64) -> Command {
        let Some(entity) = last.get(me) else {
            return Command::default();
        };
        let (Some(ps), Some(mine), Some(sheet)) = (entity.player, entity.fighter, entity.sheet) else {
            return Command::default();
        };
        let Some((foe_id, apart)) = nearest(last, ps.origin, foes) else {
            return Command::default();
        };
        let Some(foe) = last.get(foe_id) else {
            return Command::default();
        };
        let (Some(them), Some(theirs)) = (foe.player, foe.fighter) else {
            return Command::default();
        };
        let now = last.time_ms;
        let (pitch, yaw) = mind::aim(mind::eye(&ps), mind::chest(&them));
        let mut command = mind::looking(&ps, pitch, yaw);
        match self.drive.clone() {
            Drive::Ai => {}
            Drive::Powers(rows) => {
                if apart > metres(CLOSE_M) {
                    command.forward = 127;
                }
                self.powers(&mut command, &mine, &rows, sheet, costs, now);
            }
            Drive::SaberSpeed => {
                if let Some(bot) = self.bot.as_mut() {
                    let keys = bot.keys(now, tick_ms, &mine, (foe_id, &theirs), apart);
                    command.forward = keys.forward;
                    command.right = keys.right;
                    command.buttons = keys.buttons;
                    command.holds = keys.holds;
                }
                let speed = [spells::FORCE_POWER_SPEED_MASTERY, spells::FORCE_POWER_KNIGHT_SPEED, spells::FORCE_POWER_SPEED_BURST]
                    .into_iter()
                    .find(|&row| sheet.powers.has(row));
                let press = speed.filter(|&row| mine.force.speed_until <= now && ready(&mine, row, costs(row), now) && !self.pressed);
                if let Some(row) = press {
                    command.force = row;
                    command.buttons |= buttons::FORCE_POWER;
                }
                self.pressed = press.is_some();
            }
        }
        command
    }

    /// Only powers: hold a held one for `HOLD_MS`, else press the first of
    /// `rows` that is ready, one tick in two.
    fn powers(&mut self, command: &mut Command, mine: &Fighter, rows: &[u16], sheet: Sheet, costs: &dyn Fn(u16) -> i32, now: u64) {
        if let Some((row, since)) = self.holding {
            if mine.force.channel.is_some() && now < since + HOLD_MS {
                command.force = row;
                command.buttons |= buttons::FORCE_POWER;
                return;
            }
            self.holding = None;
            self.pressed = false;
            return;
        }
        if self.pressed {
            self.pressed = false;
            return;
        }
        let Some(row) = rows
            .iter()
            .copied()
            .find(|&row| sheet.powers.has(row) && ready(mine, row, costs(row), now))
        else {
            return;
        };
        command.force = row;
        command.buttons |= buttons::FORCE_POWER;
        self.pressed = true;
        let held = matches!(
            force::of_row(row).map(|(power, _)| power),
            Some(force::Power::Lightning | force::Power::Drain | force::Power::Grip)
        );
        if held {
            self.holding = Some((row, now));
        }
    }
}

/// One fight of `staged` from `seed`.
pub(super) fn fight(staged: &Staged, seed: u64) -> Result<Fought, String> {
    let (mut world, heroes, foes) = start(staged, seed)?;
    let rate = TickRate::default();
    let tick_ms = 1000.0 / f64::from(rate.hz());
    let costs = |row: u16| {
        staged
            .level
            .module()
            .and_then(|module| module.force_costs.get(usize::from(force::data_row(row))).copied())
            .map_or(0, |cost| i32::from(cost) * 100)
    };
    let seat_hero = staged.heroes.iter().position(|hero| hero.drive.seat());
    let mut driver = seat_hero.map(|at| Driver::new(&staged.heroes[at].drive, staged.rules, seed));
    let first = world.snapshot();
    let members: Vec<(SimId, bool, &Entrant)> = heroes
        .iter()
        .zip(&staged.heroes)
        .map(|(&id, entrant)| (id, true, entrant))
        .chain(foes.iter().zip(&staged.foes).map(|(&id, entrant)| (id, false, entrant)))
        .collect();
    let mut records: Vec<Record> = members
        .iter()
        .map(|&(id, hero, entrant)| {
            let (sheet, fighter) = sheet_of(&first, id).unzip();
            Record {
                name: entrant.name.clone(),
                hero,
                pool: sheet.map_or(0, |sheet| sheet.pool()),
                force_user: sheet.is_some_and(|sheet| sheet.max_fp > 0),
                fp_start: fighter.map_or(0, |f| f.fp),
                fp_least: fighter.map_or(0, |f| f.fp),
                hp_start: fighter.map_or(0, |f| f.hp),
                ..Record::default()
            }
        })
        .collect();
    let mut watch: Vec<Watch> = records
        .iter()
        .zip(&members)
        .map(|(record, &(id, _, _))| Watch {
            fp: record.fp_start,
            item: first.get(id).and_then(|e| e.fighter).map_or((0, 0), |f| f.pack.last),
            ..Watch::default()
        })
        .collect();
    let start_ms = first.time_ms;
    let mut last = first;
    let mut result = "time";
    while last.time_ms < start_ms + staged.cap_ms {
        let mut input = TickInput::default();
        let command = match (driver.as_mut(), seat_hero) {
            (Some(driver), Some(at)) => driver.command(&last, heroes[at], &foes, &costs, tick_ms),
            _ => Command::default(),
        };
        input.insert(Seat(0), command);
        let tick = last.tick + 1;
        last = step(&mut world, tick, &input, rate.msec(tick), StepReason::Authority);
        let now = last.time_ms - start_ms;
        tally(&last, now, &members, &mut records, &mut watch);
        let standing = |hero: bool| (0..members.len()).any(|at| members[at].1 == hero && !watch[at].gone);
        let (heroes_up, foes_up) = (standing(true), standing(false));
        if !heroes_up || !foes_up {
            result = match (heroes_up, foes_up) {
                (true, false) => "won",
                (false, true) => "lost",
                _ => "both",
            };
            break;
        }
    }
    for ((record, &(id, _, _)), seen) in records.iter_mut().zip(&members).zip(&watch) {
        let fighter = last.get(id).and_then(|e| e.fighter);
        record.fp_end = fighter.filter(|_| record.died_ms.is_none()).map_or(seen.fp, |f| f.fp);
        record.hp_end = fighter.map_or(0, |f| f.hp.max(0));
    }
    Ok(Fought {
        seed,
        result,
        ms: last.time_ms - start_ms,
        fighters: records,
    })
}

/// One tick's measures (see the module documentation).
fn tally(last: &Snapshot, now: u64, members: &[(SimId, bool, &Entrant)], records: &mut [Record], watch: &mut [Watch]) {
    for at in 0..members.len() {
        let (id, hero, _) = members[at];
        let Some(fighter) = last.get(id).and_then(|e| e.fighter).filter(|f| f.alive()) else {
            if !watch[at].gone {
                watch[at].gone = true;
                records[at].died_ms = Some(now);
            }
            continue;
        };
        let seen = &mut watch[at];
        let record = &mut records[at];
        let pressed = fighter.last_command.buttons & buttons::FORCE_POWER != 0;
        let row = fighter.last_command.force;
        if pressed && !seen.pressed && row != 0 {
            seen.press = Some((row, now));
        }
        seen.pressed = pressed;
        let fell = seen.fp - fighter.fp;
        if fell > 0 {
            match seen.press.filter(|&(_, at)| now <= at + PAID_MS) {
                Some((row, _)) => {
                    *record.uses.entry(row).or_default() += 1;
                    *record.spent.entry(row).or_default() += i64::from(fell);
                    record.used_at.push(now);
                    seen.last = Some((row, now));
                    seen.press = None;
                }
                None => match seen.last.filter(|_| pressed || fighter.force.channel.is_some()) {
                    Some((row, _)) => {
                        *record.spent.entry(row).or_default() += i64::from(fell);
                        seen.last = Some((row, now));
                    }
                    None => record.other_spent += i64::from(fell),
                },
            }
        }
        seen.fp = fighter.fp;
        if fighter.pack.last != seen.item && fighter.pack.last.0 != 0 {
            *record.items.entry(fighter.pack.last.0).or_default() += 1;
            seen.item = fighter.pack.last;
        }
        record.fp_least = record.fp_least.min(fighter.fp);
        // Blows that reached it, each once: credited to its dealer.
        for event in fighter.events.iter().flatten() {
            if !watch[at].seen.insert(event.sequence) || event.damage <= 0 {
                continue;
            }
            if !matches!(event.result, Outcome::Hit | Outcome::Critical | Outcome::Automatic) {
                continue;
            }
            let Some(by) = event.by.and_then(|by| members.iter().position(|m| m.0 == by)) else {
                continue;
            };
            if members[by].1 == hero {
                continue;
            }
            let key = if event.weapon.is_some() {
                "weapon".to_string()
            } else {
                let power = watch[by]
                    .last
                    .filter(|&(row, at)| now <= at + LINGER_MS && harms(row));
                let (item, item_at) = watch[by].item;
                let item = (item != 0 && now <= item_at + LINGER_MS).then_some((item, item_at));
                match (power, item) {
                    (Some((_, power_at)), Some((row, at))) if at > power_at => item_key(row),
                    (None, Some((row, _))) => item_key(row),
                    (Some((row, _)), _) => power_key(row),
                    (None, None) => "other".to_string(),
                }
            };
            *records[by].damage.entry(key).or_default() += i64::from(event.damage);
        }
    }
}
