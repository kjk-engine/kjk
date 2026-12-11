//! Creatures' minds (`docs/COMBAT.md`: a mind turns
//! an intent into commands, as a player's hands would, and submits them
//! like a player). The layering of iw4L's bots: **observe** (on its look
//! ticks, what it can see: `world::minds`), **choose a task**, **route**
//! (`sim::walk` over the level's navigation mesh) and **act** (aim, fire,
//! swing, cast):
//!
//! - **Engage** a visible hostile (the one it had, else the nearest):
//!   gunners stand and fire, moving to another spot only when their target
//!   goes out of sight (`combat::troop`); saber and
//!   melee fighters route to it and swing within reach, a blade wielder
//!   paced as JA's Jedi (`combat::pace`). A companion chooses its own
//!   powers, grenades and feat lines (`combat::choose`), and an enemy on a
//!   generic combat script chooses its own powers, items, grenades and
//!   feats as well. On a stage without scripts, every creature chooses its
//!   own powers, items and grenades.
//! - **Chase** to where it last saw its target, for `CHASE_MS`.
//! - **Follow** its leader (a companion of a seat) when nothing else calls,
//!   and come back to it before straying `LEASH` away.
//! - **Idle** otherwise: stand, looking where it looks.
//!
//! The state is fixed-size and rides in the snapshot (`Fighter::mind`);
//! everything a mind draws comes from a hash of the time and its id, not a
//! stream. Minds run on the authority only; prediction repeats each
//! creature's last command.

use crate::combat::Fighter;
use crate::combat::force::{self, Power, Shapes};
use crate::combat::grenades;
use crate::combat::pace::Pace;
use crate::combat::saber::Style;
use crate::combat::sheet::{Sheet, feats};
use crate::combat::specials::Special;
use crate::combat::troop::Troop;
use crate::input::{Seat, buttons};
use crate::math::Vec3;
use crate::script::{Menu, Talent};
use crate::snapshot::SimId;
use crate::walk::Walker;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// How long a mind chases the last place it saw its target (ms): as long
/// as a fight lasts past its last blow (`COMBAT_MS`) [verify].
pub const CHASE_MS: u64 = crate::combat::COMBAT_MS;
/// How far a companion strays from its leader before it goes back (units),
/// and how near it keeps when following.
pub const LEASH: f32 = rules::minds::tasks::LEASH;
/// How near its leader (units) a companion that is going back comes before
/// it fights again.
pub const LEASH_BACK: f32 = rules::minds::tasks::LEASH_BACK;
pub const FOLLOW_NEAR: f32 = rules::minds::tasks::FOLLOW_NEAR;

/// Whether a companion `distance` units from its leader, whose task last
/// step was `task`, goes back to its leader rather than fighting. One that
/// strays more than `LEASH` goes back. One already going back keeps going
/// until it is within `LEASH_BACK`. A companion standing at the edge of the
/// leash so no longer turns between its foe and its leader on every step.
pub fn leashed(task: Task, distance: f32) -> bool {
    leashed_with_rules(task, distance, &rules::DEFAULTS)
}

/// [`leashed`] reading a live [`rules::RuleBook`].
pub fn leashed_with_rules(task: Task, distance: f32, book: &rules::RuleBook) -> bool {
    let tasks = &book.minds.tasks;
    let reach = if task == Task::Follow {
        tasks.leash_back
    } else {
        tasks.leash
    };
    distance > reach
}
/// A melee fighter routes (rather than walking straight) beyond this.
pub const ROUTE_BEYOND: f32 = rules::minds::tasks::ROUTE_BEYOND;
/// A melee fighter closing in farther than this (units) bears off to a
/// flank (`world::minds`).
pub const FLANK_FROM: f32 = rules::minds::tasks::FLANK_FROM;

/// What a mind is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Task {
    #[default]
    Idle,
    Engage,
    Chase,
    Follow,
}

const TASKS: [Task; 4] = [Task::Idle, Task::Engage, Task::Chase, Task::Follow];

/// Smooth step-aside target for an idle bystander nudged out of a walker's way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YieldStep {
    pub to: Vec3,
    pub by: SimId,
    pub until_ms: u64,
}

impl YieldStep {
    pub(crate) const BLANK: YieldStep = YieldStep {
        to: [0.0; 3],
        by: SimId(0),
        until_ms: 0,
    };
}

/// A mind's state (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mind {
    pub task: Task,
    /// The seat it follows and fights for (a companion), if any.
    pub leader: Option<Seat>,
    /// The seat whose player drives it (a companion a guest plays, I30 P2):
    /// it moves by that seat's command instead of its own choices.
    pub driver: Option<Seat>,
    /// Driven, moved this step by its script or a conversation it is in, not
    /// its driver (`world::minds::think`, on the authority): it acts on its
    /// mind's command, and a client predicts it so, as a creature.
    pub steered: bool,
    /// Its script queue holds something (an action, a move, an attack), as
    /// the authority's scripts left it this step (`world::minds`): what a
    /// client, which runs no scripts, knows of it. A body with nothing
    /// queued may be pushed aside (`walk::Met`).
    pub queued: bool,
    /// A script's move is under way for it (`script::actions::Goal`), as
    /// the authority's scripts left it: it walks at KOTOR's pace.
    pub moving: bool,
    /// Its front queued action is `ActionRandomWalk`, so a stalled walk picks
    /// a new wander destination rather than entering pass-through.
    pub wandering: bool,
    /// Its front queued move waits before locked doors (`ActionMoveToObject`).
    pub waits_at_shut: bool,
    /// Where it is walking to, if anywhere.
    pub walker: Option<Walker>,
    /// Active step-aside glide when a walker nudges this idle bystander aside.
    pub yield_step: Option<YieldStep>,
    /// Where it last saw its target, and when (sim ms).
    pub last_seen: Option<(Vec3, u64)>,
    /// No new power before this (sim ms).
    pub cast_after: u64,
    /// Force buttons it holds for a channel, until when, and the power
    /// selected meanwhile.
    pub hold: u16,
    pub hold_until: u64,
    pub selected: u8,
    /// When it is aware of the foe it last spotted (sim ms): until then it
    /// is caught unaware (sneak-attackable) and has not begun to fight
    /// (I22 section 5's Awareness, `reaction_ms`).
    pub aware_at: u64,
    /// A blade wielder's pacing in a fight (`combat::pace`).
    pub pace: Pace,
    /// A gunner's (`combat::troop`).
    pub troop: Troop,
    /// The fight is intense for it until this time (sim ms,
    /// `combat::choose::intense`). A look that finds the fight intense moves
    /// it to `combat::choose::held_until`.
    pub intense_until: u64,
    /// When it last used each kind of use that its side waits for (sim ms,
    /// indexed by `combat::choose::SideKind as usize`). Zero means never.
    /// Its allies read it (`combat::choose::side_allows`).
    pub used_at: [u64; 5],
    /// When it last changed its feat line or saber style of its own choice
    /// (sim ms, `combat::choose::feat_kept`). Zero means never.
    pub feat_at: u64,
}

impl Mind {
    /// A companion of `seat`.
    pub fn companion(seat: Seat) -> Mind {
        Mind {
            leader: Some(seat),
            ..Mind::default()
        }
    }

    /// Walks to `goal`: a new walk if it had none or the goal moved more
    /// than `moved` units (seen from above) from the one it had. When a
    /// walk is rebuilt because its moving target shifted, its bump and
    /// blocker memory carries over while resetting the route-progress
    /// baseline for the new goal without counting against `reroutes`.
    pub fn walk_to(&mut self, goal: Vec3, moved: f32) -> &mut Walker {
        self.walk_to_with_links(goal, moved, false)
    }

    /// Like [`Self::walk_to`], additionally replanning on vertical storey
    /// shifts when `has_links` is true (Finding 22) while keeping zero-link
    /// levels identical to the flat check.
    pub fn walk_to_with_links(&mut self, goal: Vec3, moved: f32, has_links: bool) -> &mut Walker {
        self.yield_step = None;
        if self.walker.is_some_and(|walker| walker.is_crossing_link()) {
            // Defer target-moved replans until the active link crossing finishes
            // or aborts; keep the latest goal so the next segment routes to it.
            let walker = self.walker.as_mut().expect("checked above");
            walker.goal = goal;
            return walker;
        }
        let carry = self.walker.filter(|walker| {
            let d = [walker.goal[0] - goal[0], walker.goal[1] - goal[1]];
            let dz = (walker.goal[2] - goal[2]).abs();
            d[0] * d[0] + d[1] * d[1] > moved * moved || (has_links && dz > 2.0 / collision::UNIT)
        });
        if self.walker.is_none() || carry.is_some() {
            let mut next = Walker::new(goal);
            if let Some(prev) = carry.filter(|prev| !prev.stuck()) {
                next.bumps = prev.bumps;
                next.bumped = prev.bumped;
                next.avoid = prev.avoid;
                next.progress_ms = prev.progress_ms;
                next.stage2_start_mm = if prev.stage == 2 { u32::MAX } else { 0 };
                next.reroutes = prev.reroutes;
                next.stage = prev.stage;
                next.replanned_ms = prev.replanned_ms;
                next.stage2_left_ms = prev.stage2_left_ms;
            }
            self.walker = Some(next);
        }
        self.walker.as_mut().expect("set above")
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        self.encode_as(out, true);
    }

    /// Its bytes, with `intense_until`, `used_at`, `feat_at` and pace escape/
    /// drift/special fields only when `with_choices`, as a build from before
    /// them wrote it.
    pub(crate) fn encode_as(&self, out: &mut Writer, with_choices: bool) {
        out.u8(self.task as u8);
        for seat in [self.leader, self.driver] {
            write_fixed(out, seat.as_ref(), &Seat(0), |seat, out| out.u8(seat.0));
        }
        // Its flags in one byte: steered, queued, moving, wandering, waits_at_shut.
        out.u8(u8::from(self.steered)
            | u8::from(self.queued) << 1
            | u8::from(self.moving) << 2
            | u8::from(self.wandering) << 3
            | u8::from(self.waits_at_shut) << 4);
        write_fixed(out, self.walker.as_ref(), &Walker::BLANK, Walker::encode);
        write_fixed(
            out,
            self.last_seen.as_ref(),
            &([0.0; 3], 0),
            |(at, when), out| {
                for value in at {
                    out.f32(*value);
                }
                out.u64(*when);
            },
        );
        out.u64(self.cast_after);
        out.u16(self.hold);
        out.u64(self.hold_until);
        out.u8(self.selected);
        out.u64(self.aware_at);
        self.pace.encode_as(out, with_choices);
        self.troop.encode(out);
        write_fixed(
            out,
            self.yield_step.as_ref(),
            &YieldStep::BLANK,
            |ys, out| {
                for value in ys.to {
                    out.f32(value);
                }
                out.u32(ys.by.0);
                out.u64(ys.until_ms);
            },
        );
        if with_choices {
            out.u64(self.intense_until);
            for at in self.used_at {
                out.u64(at);
            }
            out.u64(self.feat_at);
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Mind, DecodeError> {
        let at = input.at();
        let task = TASKS
            .get(usize::from(input.u8()?))
            .copied()
            .ok_or(input.invalid("mind task", at))?;
        let seat = |input: &mut Reader, what| {
            read_fixed(input, &Seat(0), |input| Ok(Seat(input.u8()?)), what)
        };
        let (leader, driver) = (seat(input, "leader flag")?, seat(input, "driver flag")?);
        let at = input.at();
        let flags = input.u8()?;
        let max_flags = if input.since(crate::since::snapshot::SCRIPTED_NAVIGATION_OVERHAUL) {
            31
        } else {
            7
        };
        if flags > max_flags {
            return Err(input.invalid("mind flags", at));
        }
        let (steered, queued, moving, wandering, waits_at_shut) = (
            flags & 1 != 0,
            flags & 2 != 0,
            flags & 4 != 0,
            flags & 8 != 0,
            flags & 16 != 0,
        );
        let choices = input.since(crate::since::snapshot::AI_CHOICES);
        Ok(Mind {
            task,
            leader,
            driver,
            steered,
            queued,
            moving,
            wandering,
            waits_at_shut,
            walker: read_fixed(input, &Walker::BLANK, Walker::decode, "walker flag")?,
            last_seen: read_fixed(
                input,
                &([0.0; 3], 0),
                |input| Ok(([input.f32()?, input.f32()?, input.f32()?], input.u64()?)),
                "last seen flag",
            )?,
            cast_after: input.u64()?,
            hold: input.u16()?,
            hold_until: input.u64()?,
            selected: input.u8()?,
            aware_at: input.u64()?,
            pace: Pace::decode(input)?,
            troop: Troop::decode(input)?,
            yield_step: if input.since(crate::since::snapshot::SCRIPTED_NAVIGATION_OVERHAUL) {
                read_fixed(
                    input,
                    &YieldStep::BLANK,
                    |input| {
                        Ok(YieldStep {
                            to: [input.f32()?, input.f32()?, input.f32()?],
                            by: SimId(input.u32()?),
                            until_ms: input.u64()?,
                        })
                    },
                    "yield step flag",
                )?
            } else {
                None
            },
            // A snapshot from before AI choices reads a calm fight, in which
            // nobody has used anything yet or changed its feat line.
            intense_until: if choices { input.u64()? } else { 0 },
            used_at: if choices {
                [
                    input.u64()?,
                    input.u64()?,
                    input.u64()?,
                    input.u64()?,
                    input.u64()?,
                ]
            } else {
                [0; 5]
            },
            feat_at: if choices { input.u64()? } else { 0 },
        })
    }
}

/// The mind's encoding (`sim::combat::ai`), checked by the approved tests.
#[cfg(feature = "probes")]
pub fn probes() -> crate::probe::Checks {
    vec![("intense_until_kept", intense_until_kept())]
}

/// A mind written now reads back with `intense_until`, `used_at`, `feat_at`
/// and its pace choices fields kept. A mind written before `AI_CHOICES`
/// reads them as zero / `None`, as a default mind has.
#[cfg(feature = "probes")]
fn intense_until_kept() -> Result<String, String> {
    use crate::combat::pace::{ActiveEscape, Escape};
    use crate::wire::Versions;
    let mut mind = Mind {
        cast_after: 3_000,
        intense_until: 12_000,
        used_at: [1_000, 0, 2_000, 0, 3_000],
        feat_at: 4_000,
        ..Mind::default()
    };
    mind.pace.escape = Some(ActiveEscape {
        kind: Escape::Cartwheel,
        side: 1,
        since: 5_000,
    });
    mind.pace.escape_after = 6_000;
    mind.pace.drift = [40.0, -2.5];
    mind.pace.special_began = 7_000;
    let mut out = Writer::default();
    mind.encode(&mut out);
    let mut current = Reader::new("mind", &out.0);
    let again = Mind::decode(&mut current).map_err(|e| e.to_string())?;
    current.finish().map_err(|e| e.to_string())?;
    let mut wrong = Vec::new();
    if again != mind {
        wrong.push(format!("read back {again:?}"));
    }
    let mut old_out = Writer::default();
    mind.encode_as(&mut old_out, false);
    let versions = Versions {
        snapshot: crate::since::snapshot::AI_CHOICES.1 - 1,
        ..Versions::THIS_BUILD
    };
    let mut old_in = Reader::new("mind", &old_out.0).with_versions(versions);
    let before = Mind::decode(&mut old_in).map_err(|e| e.to_string())?;
    old_in.finish().map_err(|e| e.to_string())?;
    let mut plain = Mind {
        cast_after: 3_000,
        ..Mind::default()
    };
    plain.pace = mind.pace;
    plain.pace.escape = None;
    plain.pace.escape_after = 0;
    plain.pace.drift = [0.0; 2];
    plain.pace.special_began = 0;
    if before != plain {
        wrong.push(format!("before AI_CHOICES {before:?}"));
    }
    crate::probe::check(wrong.is_empty(), format!("wrong: {wrong:?}"))
}

/// How long a creature that has just spotted a foe takes to act (ms), less
/// a little a rank of Awareness (I22 section 5's Awareness;
/// `minds.looking.reaction_ms`) [verify: KOTOR's AI starts on its
/// perception event, with no delay of its own the references show].
pub fn reaction_ms(awareness: u8) -> u64 {
    reaction_ms_with_rules(awareness, &rules::DEFAULTS)
}

/// [`reaction_ms`] reading a live [`rules::RuleBook`].
pub fn reaction_ms_with_rules(awareness: u8, book: &rules::RuleBook) -> u64 {
    let looking = &book.minds.looking;
    looking
        .reaction_ms
        .saturating_sub(looking.reaction_per_rank_ms * u64::from(awareness))
}

/// A power a mind uses: pressed once with its row selected, or a channel's
/// button held for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cast {
    Press(u16),
    Hold(u16, u64),
}

/// What a mind reads of a power only its impact script casts
/// (`force::scripted`): its row's talent facts, or `None` for any other row.
/// The minds' step answers it from the scripts' library, for a row with an
/// impact script.
pub type Scripted<'a> = &'a dyn Fn(u16) -> Option<Talent>;

/// No row is scripted (no scripts run).
pub fn no_scripted(_: u16) -> Option<Talent> {
    None
}

/// How far a push or a pull at `level` still moves its target (units): its
/// strength times `level` over the shove's fall-off per unit, capped at the
/// power's own reach (`force::push_pull_reach`).
pub fn pull_reach(level: u8) -> f32 {
    pull_reach_with_rules(level, &rules::DEFAULTS)
}

/// [`pull_reach`] reading a live [`rules::RuleBook`].
pub fn pull_reach_with_rules(level: u8, book: &rules::RuleBook) -> f32 {
    let push = &book.force.push;
    let shoves = push.strength * f32::from(level) / push.falloff;
    shoves.min(force::push_pull_reach_with_rules(level, book))
}

/// How near its target a mind casts `row` (units). A mind casts grip
/// within grip's reach. It casts lightning and drain within drain's area,
/// and the level-3 lightning within its cone. It casts the crowd-control
/// rows within their aimed reach. It casts a push or a pull where the
/// shove still moves the target (`pull_reach`). It throws a lightsaber
/// within its rank's throw range (`saber::throw::RANGE_PER_LEVEL`). It
/// casts a power on itself or its side at any distance. It casts a
/// scripted power from a foe's menu within the row's range
/// (`force::scripted_reach`). `shapes` says which power each row casts as.
pub fn power_reach(row: u16, scripted: Scripted, shapes: &Shapes) -> f32 {
    power_reach_with_rules(row, scripted, shapes, &rules::DEFAULTS)
}

/// [`power_reach`] reading a live [`rules::RuleBook`].
pub fn power_reach_with_rules(
    row: u16,
    scripted: Scripted,
    shapes: &Shapes,
    book: &rules::RuleBook,
) -> f32 {
    if crate::combat::saber::throw::is_throw(row) {
        let ranks: u8 = if row == crate::combat::spells::FORCE_POWER_LIGHT_SABER_THROW_ADVANCED {
            2
        } else {
            1
        };
        return book.saber_throw.out.range_per_level * f32::from(ranks);
    }
    if let Some(talent) = scripted(row) {
        return match talent.menu {
            Menu::Friendly => f32::MAX,
            _ => force::scripted_reach_with_rules(talent, book),
        };
    }
    match shapes.of_row(row) {
        Some((Power::Grip, _)) => book.force.grip.range,
        Some((Power::Lightning, 3)) => book.force.lightning.radius,
        Some((Power::Lightning | Power::Drain, _)) => book.force.drain.radius,
        Some((Power::Push | Power::Pull, level)) => pull_reach_with_rules(level, book),
        Some((power, _)) if force::on_own_side(power) => f32::MAX,
        _ => book.force.crowd.reach,
    }
}

/// The power button with `row` selected; `None` for pull's value, which
/// no row of the table is.
fn press(row: u16) -> Option<Cast> {
    Some(row).filter(|row| *row != force::PULL).map(Cast::Press)
}

/// How a mind casts a power that its script picked (C14,
/// `ActionUseTalentOnObject`) or that it chose itself (`combat::choose`).
/// It casts the power only when it knows the power and has at least
/// `cost` of the row in Force points. Force Pull (`force::PULL`) is known
/// at the character's push rank and pays Force Push's cost. Throw
/// Lightsaber also needs a drawn, lit lightsaber in hand with no throw in
/// flight. It holds the button for grip, lightning and drain. It presses
/// the button once for every other power, a scripted power too. `shapes`
/// says which power each row casts as.
pub fn power_cast(
    row: u16,
    sheet: &Sheet,
    fighter: &Fighter,
    cost: &dyn Fn(u16) -> Option<i32>,
    (scripted, shapes): (Scripted, &Shapes),
) -> Option<Cast> {
    power_cast_with_rules(
        row,
        sheet,
        fighter,
        cost,
        (scripted, shapes),
        &rules::DEFAULTS,
    )
}

/// [`power_cast`] reading a live [`rules::RuleBook`].
pub fn power_cast_with_rules(
    row: u16,
    sheet: &Sheet,
    fighter: &Fighter,
    cost: &dyn Fn(u16) -> Option<i32>,
    (scripted, shapes): (Scripted, &Shapes),
    book: &rules::RuleBook,
) -> Option<Cast> {
    if row == force::PULL {
        let _ = force::best(&sheet.powers, Power::Pull, shapes)?;
        let affords = cost(force::data_row(row)).is_some_and(|cost| fighter.fp >= cost);
        return affords.then_some(Cast::Press(force::PULL));
    }
    if crate::combat::saber::throw::is_throw(row) {
        let kit = crate::combat::saber::Kit::of_with_rules(sheet, book);
        let known = kit.throw.filter(|known| known.row == row)?;
        let ready = kit.blade(fighter.hand).is_some_and(|blade| blade.saber)
            && fighter.saber.on
            && fighter.saber.thrown.is_none()
            && fighter.weapon_wait_ms < 1
            && fighter.force.gripped_by.is_none();
        let affords = fighter.fp >= known.cost && cost(row).is_some_and(|cost| fighter.fp >= cost);
        return (ready && affords).then_some(Cast::Press(row));
    }
    let affords = cost(row).is_some_and(|cost| fighter.fp >= cost);
    if !force::known_powers(sheet).has(row) || !affords {
        return None;
    }
    if scripted(row).is_some() {
        return press(row);
    }
    let powers = &book.minds.powers;
    match shapes.of_row(row)?.0 {
        Power::Grip => Some(Cast::Hold(
            buttons::FORCE_GRIP,
            powers.scripted_grip_hold_ms,
        )),
        Power::Lightning => Some(Cast::Hold(buttons::FORCE_LIGHTNING, powers.channel_hold_ms)),
        Power::Drain => Some(Cast::Hold(buttons::FORCE_DRAIN, powers.channel_hold_ms)),
        _ => press(row),
    }
}

/// A Force Push a mind starts itself now (`Pace::may_push`), with how far it
/// reaches (units), if it knows the power, can pay for it and its wait since
/// its last push or pull is over. `shapes` says which power each row casts
/// as.
pub fn push_cast(
    sheet: &Sheet,
    fighter: &Fighter,
    cost: &dyn Fn(u16) -> Option<i32>,
    (now, shapes): (u64, &Shapes),
) -> Option<(Cast, f32)> {
    push_cast_with_rules(sheet, fighter, cost, (now, shapes), &rules::DEFAULTS)
}

/// [`push_cast`] reading a live [`rules::RuleBook`].
pub fn push_cast_with_rules(
    sheet: &Sheet,
    fighter: &Fighter,
    cost: &dyn Fn(u16) -> Option<i32>,
    (now, shapes): (u64, &Shapes),
    book: &rules::RuleBook,
) -> Option<(Cast, f32)> {
    let (row, _) = force::best(&sheet.powers, Power::Push, shapes)?;
    if fighter.force.push_pull_ready > now {
        return None;
    }
    Some((
        power_cast_with_rules(row, sheet, fighter, cost, (&no_scripted, shapes), book)?,
        power_reach_with_rules(row, &no_scripted, shapes, book),
    ))
}

/// What a feat its script chose comes to (C14): a melee feat's saber
/// style (Power Attack strong, Critical Strike medium, Flurry fast: C8;
/// two blades or a double-bladed weapon carry it instead, `combat::picks`);
/// a ranged feat's alternate, the special its gun takes (`special`,
/// `Special::of`, the line chosen first) when the bar can pay.
pub enum FeatUse {
    Style(Style),
    Cast(Cast),
}

pub fn feat_use(
    row: u16,
    sheet: &Sheet,
    fighter: &Fighter,
    special: Option<Special>,
    duel: bool,
) -> Option<FeatUse> {
    feat_use_with_rules(row, sheet, fighter, special, duel, &rules::DEFAULTS)
}

/// [`feat_use`] reading a live [`rules::RuleBook`].
pub fn feat_use_with_rules(
    row: u16,
    sheet: &Sheet,
    fighter: &Fighter,
    special: Option<Special>,
    duel: bool,
    book: &rules::RuleBook,
) -> Option<FeatUse> {
    let styles: [(&[u16], Style); 3] = [
        (&feats::POWER_ATTACK, Style::Strong),
        (&feats::CRITICAL_STRIKE, Style::Medium),
        (&feats::FLURRY_RANKS, Style::Fast),
    ];
    if let Some((_, style)) = styles.iter().find(|(rows, _)| rows.contains(&row)) {
        return Some(FeatUse::Style(*style));
    }
    let ranged: [&[u16]; 3] = [&feats::POWER_BLAST, &feats::RAPID_SHOT, &feats::SNIPER_SHOT];
    if !ranged.iter().any(|rows| rows.contains(&row)) {
        return None;
    }
    let bar = crate::combat::specials::Bar::of_with_rules(sheet, fighter, duel, book);
    choose_special_with_rules(special, bar, book).map(FeatUse::Cast)
}

/// A gunner's feat special (`combat::specials`) when its `bar` can pay:
/// the weapon's other mode (`Command::other_mode`, the feat attack with a
/// blaster) held for a full Power Blast charge or for the steadying of a
/// Sniper Shot from the hip, or pressed once for a Rapid Shot's burst.
pub fn choose_special(special: Option<Special>, bar: crate::combat::specials::Bar) -> Option<Cast> {
    choose_special_with_rules(special, bar, &rules::DEFAULTS)
}

/// [`choose_special`] reading a live [`rules::RuleBook`].
pub fn choose_special_with_rules(
    special: Option<Special>,
    bar: crate::combat::specials::Bar,
    book: &rules::RuleBook,
) -> Option<Cast> {
    let special = special.filter(|_| bar.affordable())?;
    let past = book.minds.items.charge_past_ms;
    let ms = match special {
        // A tick past the last charge step.
        Special::PowerBlast(_) => {
            let pb = &book.feats.specials.power_blast;
            pb.step_ms * pb.steps + past
        }
        Special::RapidShot(_) => 1,
        Special::SniperShot(_) => book.feats.specials.sniper_shot.steady_ms[0] + past,
    };
    Some(Cast::Hold(buttons::ALT_ATTACK, ms))
}

/// How far off its view a target may stand for a mind to begin a throw at
/// it (degrees) [verify: the engine's own; KOTOR's thrower turns to face].
pub const THROW_FACING: f32 = rules::minds::powers::THROW_FACING;

/// A grenade thrown at a target `distance` units away: the button held for
/// a charge that grows with the distance, full at the farthest a mind
/// throws.
pub fn throw(distance: f32) -> Cast {
    throw_with_rules(distance, &rules::DEFAULTS)
}

/// [`throw`] reading a live [`rules::RuleBook`].
pub fn throw_with_rules(distance: f32, book: &rules::RuleBook) -> Cast {
    let far = book.minds.items.grenade_farthest_m / collision::UNIT;
    let charge_ms = book.grenades.throw.charge_ms;
    let charge = (distance / far * charge_ms as f32) as u64;
    Cast::Hold(buttons::GRENADE, charge.clamp(1, charge_ms))
}

/// A grenade thrown in a held scene at a target `distance` units away, however
/// far (KOTOR's thrower has no farthest throw): the button held for the
/// charge that lobs it there (`grenades::lob_strength`), looking up as it
/// charges.
pub fn scripted_throw(distance: f32) -> Cast {
    scripted_throw_with_rules(distance, &rules::DEFAULTS)
}

/// [`scripted_throw`] reading a live [`rules::RuleBook`].
pub fn scripted_throw_with_rules(distance: f32, book: &rules::RuleBook) -> Cast {
    let charge_ms = book.grenades.throw.charge_ms;
    let charge = grenades::lob_strength_with_rules(distance, book) * charge_ms as f32;
    Cast::Hold(buttons::GRENADE, (charge as u64).clamp(1, charge_ms))
}
