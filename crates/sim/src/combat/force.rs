//! The Force (I26): the pool and its regeneration (I22 C13), and each
//! power's JA shape, timing and physics with KOTOR's powers deciding who
//! knows what at which level and what a cast costs (C10, C12;
//! `docs/COMBAT.md`). This module owns `ForceState`, its encoding and the
//! powers' numbers; the step's `force` system (`world::force`) runs them.
//!
//! **KOTOR's impact is its script where it runs.** In KOTOR every power's
//! effect on a target is its `spells.2da` impact script (`k_sp1_generic`);
//! where a level has it, the delivery here only finds whom a power catches
//! and the script does the rest (`world::powers`). Where no script can run
//! (a stage without the games' scripts, a test), a power's damage and
//! healing are JA's own numbers on JA's 100-point scale, turned into the
//! target's pools (a JA point is 1% of the target's maximum hit points, or
//! force points), so a power keeps JA's weight against any KOTOR body.
//! Costs are KOTOR's (`spells.2da` `forcepoints`,
//! `ModuleData::force_costs`); the crowd control rows (stun, stasis, fear
//! and their chains) are KOTOR effects with a saving throw, held by C11.
//!
//! How a character casts (`Command::force` and the force buttons):
//! - `buttons::FORCE_POWER` casts the selected power (`Command::force`: a
//!   `spells.2da` row the character knows, or `PULL` for JA's pull, known
//!   with push). Any row of a chain casts the character's best level of it
//!   (I22's chains become JA levels); a crowd-control row casts itself.
//!   Instant and toggled powers act on the press; a toggle pressed again
//!   (`ja::TOGGLE_MIN_MS` or more after it started) stops.
//! - Grip, lightning and drain run while their button is held (JA's own
//!   buttons, or the power button with them selected).

use crate::combat::fighter::{decode_id, encode_id};
use crate::combat::sheet::{Feats, Powers, Sheet, feats};
use crate::script::Menu;
use crate::script::effects::Hold;
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// The JA powers KOTOR's chains map onto (I22 section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Power {
    Push,
    Pull,
    Lightning,
    Drain,
    Grip,
    Speed,
    /// KOTOR's Cure and Heal: JA's team heal (I22's table).
    Heal,
    Protect,
    Absorb,
    MindTrick,
    /// KOTOR's own crowd control (stun, stasis, fear, …): a KOTOR effect
    /// delivered at the crosshair target or over an area (C11).
    Stun,
    /// TSL's Fury: JA's rage.
    Rage,
    /// TSL's Force Sight: JA's sight.
    Sight,
    /// KOTOR's own effect powers JA has no shape for (`combat::effects`):
    /// Valor on the caster's side, Energy Resistance on the caster (its
    /// side at level 2), Slow's chain and Supress / Breach at the one aimed
    /// at.
    Valor,
    Resist,
    Slow,
    Dispel,
    /// A power a menu of the game offers that JA has no shape for (TSL's
    /// Force Barrier, Battle Meditation, Breath Control, Revitalize, ...):
    /// its impact script does all it does, cast on the caster from its own
    /// menu, or at the one aimed at from a foe's (`script::Menu`).
    Scripted,
}

/// Whether a power whose `spells.2da` row has the masks `(forbid,
/// require)` (`forbiditemmask`, `requireitemmask`) is barred to a
/// character wearing the items `worn` (`Gear::force_items`), as both
/// games' executables decide it when a cast begins: barred when any item
/// worn is one the row forbids (armour, for most powers that work on the
/// caster or its side), or when an item the row requires is not worn (a
/// lightsaber, for the saber throw). Their radial menus grey such a power.
pub fn items_bar((forbid, require): (u8, u8), worn: u8) -> bool {
    worn & forbid != 0 || worn & require != require
}

/// `Command::force` for JA's pull, which KOTOR has no row for: known at
/// the level of push. Row 255 is no Force power in either game's
/// `spells.2da`.
pub const PULL: u16 = 255;

/// The `spells.2da` row whose icon, cost, description and target the power
/// row `row` uses. Pull has no row of its own, so it uses Force Push's row.
/// Every other power uses its own row.
pub fn data_row(row: u16) -> u16 {
    match row {
        PULL => crate::combat::spells::FORCE_POWER_FORCE_PUSH,
        row => row,
    }
}

/// The JA power and level a `spells.2da` row gives (I22's chain table,
/// and TSL's own powers where JA has their shape: Drain Force I–III is JA's
/// drain, which takes force points; Master Heal the heal's third level;
/// Force Crush the grip's third; Mind Trick and Confusion the mind trick's
/// two; Force Scream an area stun; Fury JA's rage; Force Sight JA's
/// sight). Force Deflection and Force Redirection are always in effect
/// and are never cast (`deflection`). Valor, Energy Resistance, Slow's
/// chain and Supress / Breach are KOTOR effects delivered at the caster,
/// its side or the one aimed at (`combat::effects`); TSL's powers JA has no
/// shape for (Battle Meditation, the barriers, Revitalize, ...) map to
/// none here, and their impact scripts alone cast them
/// (`Power::Scripted`, `selected`). Keyed by the rows' labels
/// (`combat::spells`), which K1 and TSL share.
pub fn of_row(row: u16) -> Option<(Power, u8)> {
    use crate::combat::spells::*;
    Some(match row {
        FORCE_POWER_DRAIN_FORCE => (Power::Drain, 1),
        FORCE_POWER_IMPROVED_DRAIN_FORCE => (Power::Drain, 2),
        FORCE_POWER_MASTER_DRAIN_FORCE => (Power::Drain, 3),
        FORCE_POWER_MASTER_HEAL => (Power::Heal, 3),
        FORCE_POWER_FORCE_CRUSH => (Power::Grip, 3),
        FORCE_POWER_MIND_TRICK => (Power::MindTrick, 1),
        FORCE_POWER_CONFUSION => (Power::MindTrick, 2),
        FORCE_POWER_DROID_TRICK => (Power::MindTrick, 1),
        FORCE_POWER_DROID_CONFUSION => (Power::MindTrick, 2),
        FORCE_POWER_FORCE_SCREAM
        | FORCE_POWER_IMPROVED_FORCE_SCREAM
        | FORCE_POWER_MASTER_FORCE_SCREAM => (Power::Stun, 1),
        FORCE_POWER_FURY => (Power::Rage, 1),
        FORCE_POWER_IMPROVED_FURY => (Power::Rage, 2),
        FORCE_POWER_MASTER_FURY => (Power::Rage, 3),
        WOOKIEE_RAGE_I => (Power::Rage, 1),
        WOOKIEE_RAGE_II => (Power::Rage, 2),
        WOOKIEE_RAGE_III => (Power::Rage, 3),
        FORCE_POWER_FORCE_SIGHT => (Power::Sight, 1),
        FORCE_POWER_FORCE_PUSH => (Power::Push, 1),
        FORCE_POWER_FORCE_WHIRLWIND => (Power::Push, 2),
        FORCE_POWER_FORCE_WAVE => (Power::Push, 3),
        FORCE_POWER_SHOCK => (Power::Lightning, 1),
        FORCE_POWER_LIGHTNING => (Power::Lightning, 2),
        FORCE_POWER_FORCE_STORM => (Power::Lightning, 3),
        FORCE_POWER_DRAIN_LIFE => (Power::Drain, 2),
        FORCE_POWER_DEATH_FIELD => (Power::Drain, 3),
        FORCE_POWER_WOUND => (Power::Grip, 1),
        FORCE_POWER_CHOKE => (Power::Grip, 2),
        FORCE_POWER_KILL => (Power::Grip, 3),
        FORCE_POWER_SPEED_BURST => (Power::Speed, 1),
        FORCE_POWER_KNIGHT_SPEED => (Power::Speed, 2),
        FORCE_POWER_SPEED_MASTERY => (Power::Speed, 3),
        FORCE_POWER_CURE => (Power::Heal, 1),
        FORCE_POWER_HEAL => (Power::Heal, 2),
        FORCE_POWER_FORCE_AURA => (Power::Protect, 1),
        FORCE_POWER_FORCE_SHIELD => (Power::Protect, 2),
        FORCE_POWER_FORCE_ARMOR => (Power::Protect, 3),
        FORCE_POWER_RESIST_FORCE => (Power::Absorb, 1),
        FORCE_POWER_FORCE_IMMUNITY => (Power::Absorb, 2),
        FORCE_POWER_AFFECT_MIND => (Power::MindTrick, 1),
        FORCE_POWER_DOMINATE => (Power::MindTrick, 2),
        FORCE_POWER_STUN
        | FORCE_POWER_STASIS
        | FORCE_POWER_MASS_STASIS
        | FORCE_POWER_FEAR
        | FORCE_POWER_HORROR
        | FORCE_POWER_INSANITY
        | FORCE_POWER_DROID_STUN
        | FORCE_POWER_DROID_DISABLE
        | FORCE_POWER_DROID_DESTROY => (Power::Stun, 1),
        FORCE_POWER_FORCE_VALOR => (Power::Valor, 1),
        FORCE_POWER_KNIGHT_VALOR => (Power::Valor, 2),
        FORCE_POWER_MASTER_VALOR => (Power::Valor, 3),
        FORCE_POWER_RESIST_ENERGY_1 => (Power::Resist, 1),
        FORCE_POWER_RESIST_ENERGY_2 => (Power::Resist, 2),
        FORCE_POWER_SLOW => (Power::Slow, 1),
        FORCE_POWER_AFFLICTION => (Power::Slow, 2),
        FORCE_POWER_PLAGUE => (Power::Slow, 3),
        FORCE_POWER_SUPRESS_FORCE => (Power::Dispel, 1),
        FORCE_POWER_FORCE_BREACH => (Power::Dispel, 2),
        _ => return None,
    })
}

/// The shape names a mod's `powers/*.toml` file uses, one for each `Power`.
pub const SHAPE_NAMES: &[(&str, Power)] = &[
    ("push", Power::Push),
    ("pull", Power::Pull),
    ("lightning", Power::Lightning),
    ("drain", Power::Drain),
    ("grip", Power::Grip),
    ("speed", Power::Speed),
    ("heal", Power::Heal),
    ("protect", Power::Protect),
    ("absorb", Power::Absorb),
    ("mind_trick", Power::MindTrick),
    ("stun", Power::Stun),
    ("rage", Power::Rage),
    ("sight", Power::Sight),
    ("valor", Power::Valor),
    ("resist", Power::Resist),
    ("slow", Power::Slow),
    ("dispel", Power::Dispel),
];

/// The power that the shape name `name` stands for (`SHAPE_NAMES`).
pub fn shape_named(name: &str) -> Option<Power> {
    SHAPE_NAMES
        .iter()
        .find(|(named, _)| *named == name)
        .map(|&(_, power)| power)
}

/// The shape name of `power` (`SHAPE_NAMES`).
pub fn shape_name(power: Power) -> &'static str {
    SHAPE_NAMES
        .iter()
        .find(|(_, named)| *named == power)
        .map_or("scripted", |&(name, _)| name)
}

/// How long a toggled power runs at `level` (`1..=3`) according to `book`.
pub fn toggle_length(power: Power, level: u8, book: &rules::RuleBook) -> u64 {
    let index = usize::from(level.clamp(1, 3) - 1);
    match power {
        Power::Speed => book.force.speed.length_ms[index],
        Power::MindTrick => book.force.mind_trick.length_ms[index],
        Power::Rage => book.force.rage.length_ms[index],
        Power::Sight => book.force.sight.length_ms[index],
        _ => book.force.protect.length_ms,
    }
}

/// Why a mod's own `spells.2da` row cannot take the shape of `power`, or
/// `None` when it can. The engine reads facts of specific first-party rows
/// for the shapes it refuses, so a mod row would not cast as the
/// first-party rows of that shape do.
pub fn refusal(power: Power) -> Option<&'static str> {
    Some(match power {
        Power::Pull => "Force Pull is cast from Force Push's row and has no row of its own",
        Power::Stun => {
            "the crowd control shape chooses its effect, reach and splash by the first-party row"
        }
        Power::MindTrick => {
            "the mind trick shape runs an impact script only for the droid rows and KOTOR 2's own rows, which it finds by their row numbers"
        }
        Power::Speed | Power::Protect | Power::Absorb => {
            "the engine matches the lasting effects of a toggled power to its toggle by the first-party rows alone"
        }
        Power::Scripted => "a row with no shape is already cast by its impact script",
        _ => return None,
    })
}

/// The shapes that mods give their own `spells.2da` rows: the row, the
/// power it casts as and the level it casts at. The level's script library
/// keeps the table (`Library::shapes`), built from the mods' `powers/*.toml`
/// files. A row that `of_row` maps keeps its first-party shape, so a mod
/// cannot change a first-party power.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shapes {
    /// Sorted by row, with one entry for each row.
    rows: Vec<(u16, Power, u8)>,
}

/// The table with no mod rows.
static NO_SHAPES: Shapes = Shapes::new();

impl Shapes {
    /// The table with no mod rows.
    pub const fn new() -> Shapes {
        Shapes { rows: Vec::new() }
    }

    /// The table with no mod rows, for a caller with no script library.
    #[inline]
    pub fn none() -> &'static Shapes {
        &NO_SHAPES
    }

    /// The table of `library`, or the table with no mod rows without one.
    #[inline]
    pub fn of(library: Option<&crate::script::Library>) -> &Shapes {
        library.map_or(Shapes::none(), crate::script::Library::shapes)
    }

    /// The table of `rows`, each a row, a power and a level. A later entry
    /// for a row replaces an earlier one, as a later mod's record replaces
    /// an earlier mod's. A row that `of_row` maps, a shape that `refusal`
    /// refuses and a level outside 1 to 3 are left out.
    #[expect(
        clippy::disallowed_methods,
        reason = "the table falls back to the first-party shapes"
    )]
    pub fn from_rows(rows: impl IntoIterator<Item = (u16, Power, u8)>) -> Shapes {
        let mut kept: Vec<(u16, Power, u8)> = Vec::new();
        for (row, power, level) in rows {
            if of_row(row).is_some() || refusal(power).is_some() || !(1..=3).contains(&level) {
                continue;
            }
            kept.retain(|&(old, ..)| old != row);
            kept.push((row, power, level));
        }
        kept.sort_by_key(|&(row, ..)| row);
        Shapes { rows: kept }
    }

    /// The table of the shapes the profile's mods declare (`powers/*.toml`),
    /// each a `spells.2da` label, a shape's name and a level, in load order.
    /// `row_of` gives the number of the row a label names. A label that no
    /// row has and a shape name the engine does not know are left out, and
    /// so is what `from_rows` leaves out. `kjk mod check` reports each.
    pub fn declared<'a>(
        declared: impl IntoIterator<Item = (&'a str, &'a str, u8)>,
        row_of: impl Fn(&str) -> Option<u16>,
    ) -> Shapes {
        Shapes::from_rows(
            declared.into_iter().filter_map(|(label, shape, level)| {
                Some((row_of(label)?, shape_named(shape)?, level))
            }),
        )
    }

    /// The power and level that row `row` casts as: its first-party shape
    /// (`of_row`), else the shape a mod gave it.
    #[expect(
        clippy::disallowed_methods,
        reason = "the table falls back to the first-party shapes"
    )]
    #[inline]
    pub fn of_row(&self, row: u16) -> Option<(Power, u8)> {
        of_row(row).or_else(|| self.of_mod_row(row))
    }

    /// The power and level a mod gave row `row`, or `None` for a row that
    /// no mod gave a shape. First-party rows are never in the table.
    #[inline]
    pub fn of_mod_row(&self, row: u16) -> Option<(Power, u8)> {
        if self.rows.is_empty() {
            return None;
        }
        let at = self
            .rows
            .binary_search_by_key(&row, |&(row, ..)| row)
            .ok()?;
        let (_, power, level) = self.rows[at];
        Some((power, level))
    }

    /// Whether a character who knows `powers` knows the first-party row
    /// `row`, or a mod row that casts as `row` does: the same power at the
    /// same level. The engine treats such a mod row as the first-party row
    /// wherever it tests for that row by its number.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test starts from the first-party row's own shape"
    )]
    pub fn knows_as(&self, powers: &Powers, row: u16) -> bool {
        powers.has(row)
            || of_row(row).is_some_and(|shape| {
                (self.rows.iter())
                    .any(|&(own, power, level)| (power, level) == shape && powers.has(own))
            })
    }

    /// Whether row `row` is a throw: it casts as Force Push. These are Force
    /// Push, Force Whirlwind, Force Wave and a mod's rows of that shape.
    pub fn is_throw(&self, row: u16) -> bool {
        matches!(self.of_row(row), Some((Power::Push, _)))
    }

    /// The mod rows, sorted by row.
    #[inline]
    pub fn rows(&self) -> &[(u16, Power, u8)] {
        &self.rows
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Whether `power` is cast on the caster or the caster's side rather than
/// on an enemy: the heals, speed, protection, absorption, valor, energy
/// resistance, rage and sight. Push, pull, lightning, drain, grip, mind
/// trick, the crowd control powers, slow and dispel are used on enemies.
pub fn on_own_side(power: Power) -> bool {
    matches!(
        power,
        Power::Heal
            | Power::Speed
            | Power::Protect
            | Power::Absorb
            | Power::Valor
            | Power::Resist
            | Power::Rage
            | Power::Sight
    )
}

/// TSL's Force Deflection and Force Redirection (`spells.2da` rows
/// `FORCE_POWER_FORCE_REPULSION` and `FORCE_POWER_FORCE_REDIRECTION`).
/// Neither is cast: TSL's rows have no impact script and mark both powers
/// as always in effect. TSL's own check of whether a projectile can be
/// parried lets a character who knows either one turn a blaster bolt that
/// comes from in front, whatever the character holds. Only Force
/// Redirection lets the bolt go back at its shooter, and it adds to every
/// deflection roll the character makes. Here a character who knows one
/// turns bolts without a lit lightsaber (`world::sabers::bolt_block`).
pub mod deflection {
    use crate::combat::Sheet;
    use crate::combat::saber::defence;
    use crate::combat::spells::{FORCE_POWER_FORCE_REDIRECTION, FORCE_POWER_FORCE_REPULSION};

    /// What Force Redirection adds to the deflection bonus of every weapon
    /// `sheet` holds: nothing without it.
    pub fn bonus(sheet: &Sheet) -> i8 {
        bonus_with_rules(sheet, &rules::DEFAULTS)
    }

    /// [`bonus`] reading a live [`rules::RuleBook`].
    pub fn bonus_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i8 {
        if sheet.powers.has(FORCE_POWER_FORCE_REDIRECTION) {
            book.force.deflection.redirection_bonus
        } else {
            0
        }
    }

    /// The bolt level `sheet` turns bolts at without a lightsaber, with
    /// the deflection bonus `deflect` (its weapon's, `bonus` included); 0
    /// when it knows neither power. Force Deflection never reaches the
    /// level that sends a bolt back at its shooter.
    pub fn bolt_level(sheet: &Sheet, deflect: i8) -> u8 {
        bolt_level_with_rules(sheet, deflect, &rules::DEFAULTS)
    }

    /// [`bolt_level`] reading a live [`rules::RuleBook`].
    pub fn bolt_level_with_rules(sheet: &Sheet, deflect: i8, book: &rules::RuleBook) -> u8 {
        let [deflection, redirection] = book.force.deflection.level;
        if sheet.powers.has(FORCE_POWER_FORCE_REDIRECTION) {
            defence::bolt_level_with_rules(redirection, deflect, book)
        } else if sheet.powers.has(FORCE_POWER_FORCE_REPULSION) {
            defence::bolt_level_with_rules(deflection, deflect, book).min(deflection)
        } else {
            0
        }
    }

    /// Like `bolt_level`, rolling any remainder out of
    /// `sabers::bolts::DEFLECT_PER_LEVEL` with `rng`.
    pub fn bolt_level_roll(sheet: &Sheet, deflect: i8, rng: &mut crate::rng::SimRng) -> u8 {
        bolt_level_roll_with_rules(sheet, deflect, rng, &rules::DEFAULTS)
    }

    /// [`bolt_level_roll`] reading a live [`rules::RuleBook`].
    pub fn bolt_level_roll_with_rules(
        sheet: &Sheet,
        deflect: i8,
        rng: &mut crate::rng::SimRng,
        book: &rules::RuleBook,
    ) -> u8 {
        let [deflection, redirection] = book.force.deflection.level;
        if sheet.powers.has(FORCE_POWER_FORCE_REDIRECTION) {
            defence::bolt_level_roll_with_rules(redirection, deflect, rng, book)
        } else if sheet.powers.has(FORCE_POWER_FORCE_REPULSION) {
            defence::bolt_level_roll_with_rules(deflection, deflect, rng, book).min(deflection)
        } else {
            0
        }
    }
}

/// KOTOR's Force power DC for `caster` (the engine's `GetSpellSaveDC`):
/// base (`force.rolls.dc_base`, or `force.rolls.scream_dc_base_tsl` for TSL
/// Force Scream rows) + level + WIS + CHA + Force Focus (`feats.force_focus.dc`
/// in K1, `feats.force_focus.dc_tsl` in TSL).
pub fn save_dc(caster: &crate::combat::Sheet) -> i32 {
    save_dc_with_rules(caster, &rules::DEFAULTS)
}

/// [`save_dc`] reading a live [`rules::RuleBook`].
pub fn save_dc_with_rules(caster: &crate::combat::Sheet, book: &rules::RuleBook) -> i32 {
    save_dc_for_with_rules(caster, None, book)
}

/// [`save_dc_with_rules`] for a specific `spells.2da` `row` (so TSL Force
/// Scream rows use `force.rolls.scream_dc_base_tsl`).
pub fn save_dc_for_with_rules(
    caster: &crate::combat::Sheet,
    row: Option<u16>,
    book: &rules::RuleBook,
) -> i32 {
    use crate::combat::sheet::{Ability, feats, flags};
    let tsl = caster.flags & flags::TSL != 0;
    let focus_table = if tsl {
        book.feats.force_focus.dc_tsl
    } else {
        book.feats.force_focus.dc
    };
    let focus = feats::FORCE_FOCUS
        .iter()
        .zip(focus_table)
        .filter(|(feat, _)| caster.knows(**feat))
        .map(|(_, bonus)| bonus)
        .max()
        .unwrap_or(0);
    let base = if tsl && row.is_some_and(|r| book.force.rolls.scream_rows_tsl.contains(&r)) {
        book.force.rolls.scream_dc_base_tsl
    } else {
        book.force.rolls.dc_base
    };
    base + i32::from(caster.level)
        + caster.modifier(Ability::Wisdom)
        + caster.modifier(Ability::Charisma)
        + focus
}

/// One's Force resistance (`ResistForce`; 0 for none): the book's
/// `force.rolls` base + a share a tier + its level under Resist Force or
/// Force Immunity (absorb `tier` 1 or 2), or what effects grant it
/// (`granted`), the higher, capped at `force.rolls.resistance_most`. A caster
/// breaks it when d20 + its level reaches it.
pub fn resistance(level: u8, tier: u8, granted: i32) -> i32 {
    resistance_with_rules(level, tier, granted, &rules::DEFAULTS)
}

/// [`resistance`] reading a live [`rules::RuleBook`].
pub fn resistance_with_rules(level: u8, tier: u8, granted: i32, book: &rules::RuleBook) -> i32 {
    let rolls = &book.force.rolls;
    let from_absorb = match tier.min(2) {
        0 => 0,
        tier => {
            rolls.resistance_base + rolls.resistance_per_tier * i32::from(tier) + i32::from(level)
        }
    };
    from_absorb.max(granted).clamp(0, rolls.resistance_most)
}

/// The crowd-control rows: which reach an area (the rest the crosshair
/// target), which frighten (ended by damage, C11), which only droids
/// feel (the rest only the living), the save each allows and the feat
/// that makes one immune (`k_sp1_generic`'s saves; the Sentinel's Force
/// Immunity feats), by the rows' labels. Force Scream's three allow a Will
/// save, as TSL's `k_sp1_generic` asks of them.
pub mod crowd {
    use crate::combat::sheet::feats;
    use crate::combat::spells::*;

    /// The save against `row` (`Sheet::save`'s index): Will for the fear
    /// chain and Force Scream, else Fortitude.
    pub fn save(row: u16) -> usize {
        if fear(row) || scream(row) { 2 } else { 0 }
    }

    /// Force Scream's three rows: a target that fails its save covers its
    /// ears (`ForceState::cover_ears`).
    pub fn scream(row: u16) -> bool {
        matches!(
            row,
            FORCE_POWER_FORCE_SCREAM
                | FORCE_POWER_IMPROVED_FORCE_SCREAM
                | FORCE_POWER_MASTER_FORCE_SCREAM
        )
    }

    /// The `IMMUNITY_TYPE_*` that keeps `row` off (paralysis for stasis,
    /// fear for the fear chain, stun for the rest); mind-affecting
    /// immunity (`MIND_SPELLS`) keeps them all off.
    pub fn immunity_type(row: u16) -> u8 {
        match row {
            FORCE_POWER_FEAR | FORCE_POWER_HORROR | FORCE_POWER_INSANITY => immunity::FEAR,
            FORCE_POWER_STASIS | FORCE_POWER_MASS_STASIS => immunity::PARALYSIS,
            _ => immunity::STUN,
        }
    }

    /// `IMMUNITY_TYPE_*` values.
    pub mod immunity {
        pub const MIND_SPELLS: u8 = 1;
        pub const POISON: u8 = 2;
        pub const FEAR: u8 = 4;
        /// What TSL's program calls its mine immunity.
        pub const TRAP: u8 = 5;
        pub const PARALYSIS: u8 = 6;
        pub const STUN: u8 = 12;
        pub const SLEEP: u8 = 13;
    }

    /// The feat that makes one immune to `row`, if any.
    pub fn immunity(row: u16) -> Option<u16> {
        match row {
            FORCE_POWER_FEAR | FORCE_POWER_HORROR | FORCE_POWER_INSANITY => {
                Some(feats::FORCE_IMMUNITY_FEAR)
            }
            FORCE_POWER_STASIS | FORCE_POWER_MASS_STASIS => Some(feats::FORCE_IMMUNITY_PARALYSIS),
            FORCE_POWER_STUN
            | FORCE_POWER_FORCE_SCREAM
            | FORCE_POWER_IMPROVED_FORCE_SCREAM
            | FORCE_POWER_MASTER_FORCE_SCREAM => Some(feats::FORCE_IMMUNITY_STUN),
            _ => None,
        }
    }

    pub fn area(row: u16) -> bool {
        matches!(
            row,
            FORCE_POWER_MASS_STASIS
                | FORCE_POWER_HORROR
                | FORCE_POWER_INSANITY
                | FORCE_POWER_FORCE_SCREAM
                | FORCE_POWER_IMPROVED_FORCE_SCREAM
                | FORCE_POWER_MASTER_FORCE_SCREAM
        )
    }

    pub fn fear(row: u16) -> bool {
        matches!(
            row,
            FORCE_POWER_FEAR | FORCE_POWER_HORROR | FORCE_POWER_INSANITY
        )
    }

    pub fn droids(row: u16) -> bool {
        matches!(
            row,
            FORCE_POWER_DROID_STUN | FORCE_POWER_DROID_DISABLE | FORCE_POWER_DROID_DESTROY
        )
    }

    /// The sphere (metres) round the one aimed at that `row` also reaches:
    /// `k_sp1_generic`'s Disable Droid and Destroy Droid strike their
    /// target, then every creature within their spheres of it.
    pub fn splash(row: u16) -> Option<f32> {
        splash_with_rules(row, &rules::DEFAULTS)
    }

    /// [`splash`] reading a live [`rules::RuleBook`].
    pub fn splash_with_rules(row: u16, book: &rules::RuleBook) -> Option<f32> {
        match row {
            FORCE_POWER_DROID_DISABLE => Some(book.force.crowd.disable_splash_m),
            FORCE_POWER_DROID_DESTROY => Some(book.force.crowd.destroy_splash_m),
            _ => None,
        }
    }
}

/// The character's best row of `power`'s chain, and its level (push's for
/// pull); `None` if it knows none. `shapes` says which power each row casts
/// as.
pub fn best(powers: &Powers, power: Power, shapes: &Shapes) -> Option<(u16, u8)> {
    let chain = if power == Power::Pull {
        Power::Push
    } else {
        power
    };
    (0..Powers::ROWS)
        .filter(|row| powers.has(*row))
        .filter_map(|row| shapes.of_row(row).map(|(known, level)| (row, known, level)))
        .filter(|(_, known, _)| *known == chain)
        .max_by_key(|(_, _, level)| *level)
        .map(|(row, _, level)| (row, level))
}

impl Channel {
    /// The channel of a snapshot from before channels kept their row, given
    /// the row it ran as then. That was the lowest row of the channel's
    /// power and level that the caster knows (`powers`), else the caster's
    /// best row of the power. Such a snapshot had no mod shapes.
    pub(crate) fn with_row_before(self, powers: &Powers) -> Channel {
        let shapes = Shapes::none();
        let row = (0..Powers::ROWS)
            .find(|&row| powers.has(row) && shapes.of_row(row) == Some((self.power, self.level)))
            .or_else(|| best(powers, self.power, shapes).map(|(row, _)| row));
        Channel {
            row: row.unwrap_or(0),
            ..self
        }
    }
}

/// Whether `row` is a power only its impact script casts
/// (`Power::Scripted`): a row a Force power menu of the game offers
/// (`Library::offered`) that has no shape (`Shapes::of_row`), other than the
/// saber throw. Its impact script finds whom it reaches by its own shapes
/// (`GetFirstObjectInShape`), as both games' do.
pub fn scripted(library: Option<&crate::script::Library>, row: u16) -> bool {
    Shapes::of(library).of_row(row).is_none()
        && library.is_some_and(|library| library.offered(row) != Menu::None)
        && !crate::combat::saber::throw::is_throw(row)
}

/// How far a scripted power (`scripted`) with the facts `talent` reaches
/// the one it is cast at (units): its `spells.2da` range through
/// `ranges.2da` (`Talent::reach_m`), as an item's spell reaches. A row whose
/// range is personal reaches as far as the crowd control does
/// (`ja::STUN_RANGE`).
pub fn scripted_reach(talent: crate::script::Talent) -> f32 {
    scripted_reach_with_rules(talent, &rules::DEFAULTS)
}

/// [`scripted_reach`] reading a live [`rules::RuleBook`].
pub fn scripted_reach_with_rules(talent: crate::script::Talent, book: &rules::RuleBook) -> f32 {
    if talent.reach_dm == 0 {
        book.force.crowd.reach
    } else {
        talent.reach_m() / collision::UNIT
    }
}

/// How far a push or pull of `level` reaches (units): Force Push and Force
/// Pull the one aimed at within `ja::PUSH_PULL_AIMED`, Force Whirlwind and
/// Force Wave everyone within their rank's `ja::PUSH_PULL_RANGE`.
pub fn push_pull_reach(level: u8) -> f32 {
    push_pull_reach_with_rules(level, &rules::DEFAULTS)
}

/// [`push_pull_reach`] reading a live [`rules::RuleBook`].
pub fn push_pull_reach_with_rules(level: u8, book: &rules::RuleBook) -> f32 {
    match level {
        0 | 1 => book.force.push.aimed_reach,
        2 => book.force.push.area_reach[0],
        _ => book.force.push.area_reach[1],
    }
}

/// What the power button casts with `selected` (`Command::force`): the
/// power, its level and the row whose cost it pays. A player's choice
/// (`exact`) casts the row chosen, as KOTOR's quickbar casts the power
/// picked from it (Force Push though Force Wave is known); a creature's
/// casts the best row of its chain. A known row JA has no shape for is
/// `Power::Scripted` where `library` offers it (`Library::offered`).
/// Pull is cast at the level of the best push the character knows, but it
/// costs what Force Push costs (`data_row`), whichever push that is
/// (QUIRKS.md Q-0732).
pub fn selected(
    powers: &Powers,
    selected: u16,
    exact: bool,
    library: Option<&crate::script::Library>,
) -> Option<(Power, u8, u16)> {
    let shapes = Shapes::of(library);
    if selected == PULL {
        return best(powers, Power::Pull, shapes)
            .map(|(_, level)| (Power::Pull, level, data_row(PULL)));
    }
    let row = selected;
    if !powers.has(row) {
        return None;
    }
    let Some((power, level)) = shapes.of_row(row) else {
        return scripted(library, row).then_some((Power::Scripted, 1, row));
    };
    match power {
        Power::Stun => Some((Power::Stun, 1, row)),
        _ if exact => Some((power, level, row)),
        _ => best(powers, power, shapes).map(|(row, level)| (power, level, row)),
    }
}

/// The feat that unlocks a companion activated `spells.2da` ability when the
/// feat is known (Wookiee Rage I–III -> spells 271–273; Droid Trick 234 ->
/// spell 269; Scramble Droid 235 -> spell 201).
pub fn companion_feat_of(spell: u16) -> Option<u16> {
    use crate::combat::spells::*;
    match spell {
        WOOKIEE_RAGE_I => Some(feats::WOOKIEE_RAGE[0]),
        WOOKIEE_RAGE_II => Some(feats::WOOKIEE_RAGE[1]),
        WOOKIEE_RAGE_III => Some(feats::WOOKIEE_RAGE[2]),
        FORCE_POWER_DROID_CONFUSION => Some(feats::DROID_TRICK),
        FORCE_POWER_DROID_TRICK => Some(feats::SCRAMBLE_DROID),
        _ => None,
    }
}

/// Returns `powers` augmented with the companion activated spells unlocked by
/// `feats`. Only the highest known rank of Wookiee Rage is added; Droid Trick
/// and Scramble Droid are each added when their feat is known.
pub fn with_companion_feats(mut powers: Powers, feats: &Feats) -> Powers {
    use crate::combat::spells::*;
    let rage_spells = [WOOKIEE_RAGE_I, WOOKIEE_RAGE_II, WOOKIEE_RAGE_III];
    if let Some((_, spell)) = feats::WOOKIEE_RAGE
        .iter()
        .zip(rage_spells)
        .rfind(|(feat, _)| feats.has(**feat))
    {
        powers.insert(spell);
    }
    if feats.has(feats::DROID_TRICK) {
        powers.insert(FORCE_POWER_DROID_CONFUSION);
    }
    if feats.has(feats::SCRAMBLE_DROID) {
        powers.insert(FORCE_POWER_DROID_TRICK);
    }
    powers
}

/// Effective known powers for `sheet`, including companion activated abilities
/// unlocked by feats (`with_companion_feats`).
pub fn known_powers(sheet: &Sheet) -> Powers {
    with_companion_feats(sheet.powers, &sheet.feats)
}

/// What a player's power button can select (`Command::force`): every
/// power row it knows that it can cast, each chain's ranks together and in
/// rank order (the chains as `Power` lists them, pull after push when push
/// is known), the rows of one rank by row; then the powers only their
/// impact scripts cast (`Power::Scripted`), by row; last the saber throw
/// it knows, which the button throws (`motion::saber`). Every row of the
/// table counts, TSL's past 255 too (Breath Control is row 270), but a row
/// the level's table shows no power at (`Library::lacks_power`), which the
/// bar and the wheel could only show blank, except companion feat abilities
/// whose `spells.2da` row has a live impact script (Wookiee Rage I–III).
pub fn choices(powers: &Powers, library: Option<&crate::script::Library>) -> Vec<u16> {
    let mut rows: Vec<(Power, u8, u16)> = (0..Powers::ROWS)
        .filter(|row| *row != PULL)
        .filter(|row| {
            !library.is_some_and(|library| {
                library.lacks_power(*row)
                    && !(companion_feat_of(*row).is_some() && library.impact(*row).is_some())
            })
        })
        .filter_map(|row| {
            selected(powers, row, true, library).map(|(power, level, _)| (power, level, row))
        })
        .collect();
    if best(powers, Power::Push, Shapes::of(library)).is_some() {
        rows.push((Power::Pull, 1, PULL));
    }
    rows.sort();
    let throw = crate::combat::saber::throw::level(powers).map(|(_, row)| row);
    rows.into_iter().map(|(.., row)| row).chain(throw).collect()
}

/// A power channelled while its button is held (JA's grip, lightning,
/// drain).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    pub power: Power,
    pub level: u8,
    /// The `spells.2da` row the channel started with. The channel pays this
    /// row's cost and runs this row's impact script until it ends, even when
    /// the caster knows another row of the same power and level.
    pub row: u16,
    /// When it runs out unless held on (sim ms), and its next tick.
    pub until: u64,
    pub next_tick: u64,
    /// When it started (sim ms): costs past its first run (C12,
    /// `ja::CHANNEL_MS`), grip's lift (`ja::GRIP_LIFT_EVERY_MS`) and its one
    /// crush (`ja::GRIP_CRUSH_MS`).
    pub from: u64,
    /// The grip's victim.
    pub target: Option<SimId>,
}

impl Channel {
    const BLANK: Channel = Channel {
        power: Power::Push,
        level: 1,
        row: 0,
        until: 0,
        next_tick: 0,
        from: 0,
        target: None,
    };

    fn encode(&self, out: &mut Writer) {
        out.u8(self.power as u8);
        out.u8(self.level);
        out.u16(self.row);
        out.u64(self.until);
        out.u64(self.next_tick);
        out.u64(self.from);
        write_fixed(out, self.target.as_ref(), &SimId(0), encode_id);
    }

    fn decode(input: &mut Reader) -> Result<Channel, DecodeError> {
        let at = input.at();
        let power = POWERS
            .get(usize::from(input.u8()?))
            .copied()
            .ok_or(input.invalid("force power", at))?;
        let at = input.at();
        let level = input.u8()?;
        if !(1..=3).contains(&level) {
            return Err(input.invalid("channel level", at));
        }
        // Older snapshots have no row. `snapshot::decode_entity` gives such
        // a channel the row it ran as then (`Channel::row_before`).
        let row = if input.since(crate::since::snapshot::POWER_REGISTRY_CHANNEL_ROW) {
            input.u16()?
        } else {
            0
        };
        Ok(Channel {
            power,
            level,
            row,
            until: input.u64()?,
            next_tick: input.u64()?,
            from: input.u64()?,
            target: read_fixed(input, &SimId(0), decode_id, "grip target flag")?,
        })
    }
}

/// What a stream of slices takes or gives (`Stream`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Damage of a damage type row (none: untyped), already assessed and
    /// reduced: its slices skip the target's guards.
    Hurt(Option<u8>),
    /// Hit points healed.
    Heal,
    /// Force points gained (a positive amount) or lost (a negative one).
    Pool,
}

/// What one roll of a lightning or drain power's impact script dealt,
/// dealt out in equal slices over `force.channel.impact_every_ms`, one
/// every `force.channel.stream_every_ms` (hundredths left to deal, slices
/// left, when the next is due and who cast it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stream {
    pub by: SimId,
    pub flow: Flow,
    pub left: i32,
    pub slices: u8,
    pub next: u64,
}

/// How many streams a character can take at once: more casters than this
/// streaming at one target deal the extra rolls whole.
pub const STREAMS: usize = 4;

impl Stream {
    /// The slice due now, if one is: an equal part of what is left, the
    /// last slice taking what rounding left over.
    fn take(&mut self, now: u64, every_ms: u64) -> Option<i32> {
        if self.slices == 0 || self.next > now {
            return None;
        }
        let slice = self.left / i32::from(self.slices);
        self.left -= slice;
        self.slices -= 1;
        self.next += every_ms;
        Some(slice)
    }

    fn encode(&self, out: &mut Writer) {
        encode_id(&self.by, out);
        let (code, row) = match self.flow {
            Flow::Hurt(row) => (0, row),
            Flow::Heal => (1, None),
            Flow::Pool => (2, None),
        };
        out.u8(code);
        write_fixed(out, row.as_ref(), &0, |row, out| out.u8(*row));
        out.u32(self.left as u32);
        out.u8(self.slices);
        out.u64(self.next);
    }

    fn decode(input: &mut Reader) -> Result<Stream, DecodeError> {
        let by = decode_id(input)?;
        let at = input.at();
        let code = input.u8()?;
        let row = read_fixed(input, &0, |input| input.u8(), "stream type flag")?;
        let flow = match code {
            0 => Flow::Hurt(row),
            1 => Flow::Heal,
            2 => Flow::Pool,
            _ => return Err(input.invalid("stream flow", at)),
        };
        Ok(Stream {
            by,
            flow,
            left: input.u32()? as i32,
            slices: input.u8()?,
            next: input.u64()?,
        })
    }
}

/// A hand held out (JA's `forceHandExtend`): what it plays on the torso
/// while it lasts. Grip, lightning and drain hold theirs while they run
/// (`Channel`); these are the timed ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// Push, and JA's mind trick and our crowd control, which use its hand.
    Push,
    Pull,
    /// A grip's victim at the crush (the whole body when off the ground).
    Choke,
    /// A power only its impact script casts (`Power::Scripted`): the hand is
    /// busy, and the body shows the row's own cast clips
    /// (`Fighter::acting`, `ForceState::cast_loop`) instead of a JA gesture.
    Cast,
}

const GESTURES: [Gesture; 4] = [Gesture::Push, Gesture::Pull, Gesture::Choke, Gesture::Cast];

/// What a character's Force is doing (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ForceState {
    /// Sim ms at which the pool next regains a point.
    pub regen_at: u64,
    /// The part of a hundredth not yet gained, in thousandths: TSL's
    /// regeneration's (`regenerate_tsl`, the executable's accumulator), or
    /// KOTOR 1's in combat (`regenerate_fighting`).
    pub fp_carry: i32,
    /// The force buttons held last step: instant powers fire on a press.
    pub held: u16,
    /// Running toggles: until when (sim ms; 0 off), and the level cast.
    pub speed_until: u64,
    pub protect_until: u64,
    pub absorb_until: u64,
    pub trick_until: u64,
    pub speed_level: u8,
    pub protect_level: u8,
    pub absorb_level: u8,
    pub trick_level: u8,
    /// A channel under way.
    pub channel: Option<Channel>,
    /// A timed hand, and until when (sim ms).
    pub hand: Option<(Gesture, u64)>,
    /// When each may start again (sim ms): push and pull (shared), grip,
    /// lightning, drain.
    pub push_pull_ready: u64,
    pub grip_ready: u64,
    pub lightning_ready: u64,
    pub drain_ready: u64,
    /// Effects on this character: gripped by whom; stunned (C11's hold),
    /// then immune until; what holds it (fear's ends on damage; the views
    /// show each its way); confused (a creature's mind trick: no enemy)
    /// until.
    pub gripped_by: Option<SimId>,
    pub stunned_until: u64,
    pub immune_until: u64,
    pub hold: Hold,
    pub confused_until: u64,
    /// Seats whose players do not see this character (JA's mind trick on
    /// players: presentation; the view hides it), one bit per seat.
    pub tricked: u64,
    /// A force jump is active (past a normal jump's height, until landing:
    /// `motion::force_jump`), and when it next pays.
    pub jumping: bool,
    pub jump_paid_at: u64,
    /// Rage (TSL's Fury): until when and at what level, when it next costs
    /// health, and until when its recovery lasts after it.
    pub rage_until: u64,
    pub rage_level: u8,
    pub rage_paid_at: u64,
    pub recover_until: u64,
    /// Sight: until when (the view shows others through walls; it breaks
    /// mind tricks on its user).
    pub sight_until: u64,
    /// The KOTOR state holding it (`effects::state`; 0 for none): the
    /// highest of its running state effects as last settled
    /// (`effects::settle`), and until when that effect runs. No cap, no
    /// immune second: it lasts as long as its effect.
    pub state: u8,
    pub state_until: u64,
    /// When this character last uncovered its ears after a Force Scream
    /// (sim ms; 0 for never): `cover_ears` refuses another covering until
    /// `ja::EARS_IMMUNE_MS` after it.
    pub ears_until: u64,
    /// The looped clip of a scripted power's cast (`Gesture::Cast`), the
    /// time its conjuring ends and the time its cast ends (sim ms): the body
    /// plays the row's conjure clip first, then this clip until the cast
    /// ends.
    pub cast_loop: Option<(u16, u64, u64)>,
    /// The saving throw the running hold rolls each round to break free
    /// (`None`: it rolls none), when it next rolls (sim ms), and how many
    /// rolls it failed so far.
    pub save: Option<HoldSave>,
    pub save_due: u64,
    pub rolls: u8,
    /// How many recent holds this character had, and until when the last
    /// one counts as recent (sim ms).
    pub recent: u8,
    pub recent_until: u64,
    /// Until when this character's Force points do not regenerate after a
    /// power it paid for (sim ms; `CAST_PAUSE_MS` after the payment).
    pub cast_pause_until: u64,
    /// The lightning and drain rolls still being dealt out to this
    /// character in slices (`Stream`).
    pub streams: [Option<Stream>; STREAMS],
    /// A Classic-mode Force power conjuring toward its cast point, where its
    /// Force points are spent and its impact script runs (F8).
    pub pending_cast: Option<PendingCast>,
}

/// A Classic-mode Force power cast waiting for its conjure time to reach the
/// cast point (`ForceState::pending_cast`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingCast {
    pub spell_row: u16,
    pub flags: u16,
    pub target: SimId,
    /// Target position in metres stored as `f32::to_bits` so `ForceState`
    /// stays `Eq`.
    pub at_bits: [u32; 3],
    pub due_ms: u64,
}

impl PendingCast {
    const BLANK: PendingCast = PendingCast {
        spell_row: 0,
        flags: 0,
        target: SimId(0),
        at_bits: [0; 3],
        due_ms: 0,
    };

    pub fn at(&self) -> [f32; 3] {
        [
            f32::from_bits(self.at_bits[0]),
            f32::from_bits(self.at_bits[1]),
            f32::from_bits(self.at_bits[2]),
        ]
    }

    fn encode(&self, out: &mut Writer) {
        out.u16(self.spell_row);
        out.u16(self.flags);
        encode_id(&self.target, out);
        for bits in self.at_bits {
            out.u32(bits);
        }
        out.u64(self.due_ms);
    }

    fn decode(input: &mut Reader) -> Result<PendingCast, DecodeError> {
        Ok(PendingCast {
            spell_row: input.u16()?,
            flags: input.u16()?,
            target: decode_id(input)?,
            at_bits: [input.u32()?, input.u32()?, input.u32()?],
            due_ms: input.u64()?,
        })
    }
}

/// How long Force points stop regenerating after a character pays for a
/// Force power (ms). A Force Jump does not count as a power here.
pub const CAST_PAUSE_MS: u64 = rules::force::pool::CAST_PAUSE_MS;

/// The saving throw that first allowed a hold: `Sheet::save`'s index (0
/// Fortitude, 1 Reflex, 2 Will) and its DC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldSave {
    pub index: u8,
    pub dc: i32,
}

/// One roll to break free (`ForceState::roll_free`): the save, the d20,
/// the total it added (the save and the struggle bonus), and whether it
/// broke free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Struggled {
    pub save: HoldSave,
    pub roll: i32,
    pub total: i32,
    pub saved: bool,
}

/// What kind of hold `ForceState::hold` applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldKind {
    /// A combat hold: its own duration, shorter when repeated, and the save
    /// it rolls each round (`None`: it allowed no save).
    Combat(Option<HoldSave>),
    /// A story script's or a friend's hold: today's synthetic round, no
    /// saves, not counted as recent.
    Story,
    /// kjk's own powers where no script runs: a synthetic round, no saves,
    /// counted as recent.
    Own,
}

impl ForceState {
    /// Holds the character for `ms` under C11 (see `HoldKind`), then
    /// immunity (`ja::IMMUNE_MS`). Nothing while immune, nor after
    /// `ja::MOST_RECENT` recent holds. Whether it took hold.
    pub fn hold(&mut self, now: u64, ms: u64, kind: HoldKind) -> bool {
        self.hold_with_rules(now, ms, kind, &rules::DEFAULTS)
    }

    /// [`ForceState::hold`] reading a live [`rules::RuleBook`].
    pub fn hold_with_rules(
        &mut self,
        now: u64,
        ms: u64,
        kind: HoldKind,
        book: &rules::RuleBook,
    ) -> bool {
        let crowd = &book.force.crowd;
        if self.immune_until > now {
            return false;
        }
        let recent = if self.recent_until > now {
            self.recent
        } else {
            0
        };
        let (length, save) = match kind {
            HoldKind::Story | HoldKind::Own => (ms.min(crowd.hold_ms), None),
            HoldKind::Combat(save) => {
                if recent >= crowd.most_recent {
                    return false;
                }
                let full = ms.min(crowd.longest_ms);
                let percent = match recent {
                    0 => 100,
                    1 => crowd.second_percent,
                    _ => crowd.third_percent,
                };
                ((full * percent / 100).max(full.min(crowd.round_ms)), save)
            }
        };
        self.stunned_until = now + length;
        self.immune_until = self.stunned_until + crowd.immune_ms;
        self.save = save;
        self.save_due = now + crowd.round_ms;
        self.rolls = 0;
        if kind != HoldKind::Story {
            self.recent = recent.saturating_add(1);
            self.recent_until = self.stunned_until + crowd.recent_ms;
        }
        true
    }

    /// The saving throw due now to break free of the running hold, and its
    /// struggle bonus (`ja::STRUGGLE_BONUS` for each roll it failed).
    pub fn due(&self, now: u64) -> Option<(HoldSave, i32)> {
        self.due_with_rules(now, &rules::DEFAULTS)
    }

    /// [`ForceState::due`] reading a live [`rules::RuleBook`].
    pub fn due_with_rules(&self, now: u64, book: &rules::RuleBook) -> Option<(HoldSave, i32)> {
        let save = self.save?;
        (self.stunned_until > now && now >= self.save_due).then_some((
            save,
            i32::from(self.rolls) * book.force.crowd.struggle_bonus,
        ))
    }

    /// A due roll's outcome: a save that succeeded ends the hold now; one
    /// that failed waits another round (`ja::ROUND_MS`).
    pub fn struggle(&mut self, now: u64, saved: bool) {
        self.struggle_with_rules(now, saved, &rules::DEFAULTS);
    }

    /// [`ForceState::struggle`] reading a live [`rules::RuleBook`].
    pub fn struggle_with_rules(&mut self, now: u64, saved: bool, book: &rules::RuleBook) {
        if saved {
            self.release_with_rules(now, book);
        } else {
            self.rolls = self.rolls.saturating_add(1);
            self.save_due += book.force.crowd.round_ms;
        }
    }

    /// Rolls the save due now, if any (`due`): `d20()` plus `save(index)`
    /// plus the struggle bonus against its DC (`combat::check`), then
    /// `struggle`. What was rolled.
    pub fn roll_free(
        &mut self,
        now: u64,
        d20: impl FnOnce() -> i32,
        save: impl FnOnce(usize) -> i32,
    ) -> Option<Struggled> {
        self.roll_free_with_rules(now, d20, save, &rules::DEFAULTS)
    }

    /// [`ForceState::roll_free`] reading a live [`rules::RuleBook`].
    pub fn roll_free_with_rules(
        &mut self,
        now: u64,
        d20: impl FnOnce() -> i32,
        save: impl FnOnce(usize) -> i32,
        book: &rules::RuleBook,
    ) -> Option<Struggled> {
        let (hold, bonus) = self.due_with_rules(now, book)?;
        let roll = d20();
        let total = save(usize::from(hold.index)) + bonus;
        let saved = crate::combat::check(roll, total, hold.dc);
        self.struggle_with_rules(now, saved, book);
        Some(Struggled {
            save: hold,
            roll,
            total,
            saved,
        })
    }

    /// Whether a combat hold is refused now for the recent holds alone
    /// (`ja::MOST_RECENT`), not for the immunity after a hold.
    pub fn weary(&self, now: u64) -> bool {
        self.weary_with_rules(now, &rules::DEFAULTS)
    }

    /// [`ForceState::weary`] reading a live [`rules::RuleBook`].
    pub fn weary_with_rules(&self, now: u64, book: &rules::RuleBook) -> bool {
        self.immune_until <= now
            && self.recent_until > now
            && self.recent >= book.force.crowd.most_recent
    }

    /// Ends the running hold now (a fear's on damage, a save that broke
    /// free): no more rolls, immunity from now, and recent from now.
    pub fn release(&mut self, now: u64) {
        self.release_with_rules(now, &rules::DEFAULTS);
    }

    /// [`ForceState::release`] reading a live [`rules::RuleBook`].
    pub fn release_with_rules(&mut self, now: u64, book: &rules::RuleBook) {
        let crowd = &book.force.crowd;
        if self.stunned_until <= now {
            return;
        }
        if self.recent_until == self.stunned_until + crowd.recent_ms {
            self.recent_until = now + crowd.recent_ms;
        }
        self.stunned_until = now;
        self.immune_until = now + crowd.immune_ms;
        self.save = None;
    }

    /// Covers the ears after a failed save against Force Scream: held for
    /// `ja::EARS_MS` (`Hold::Ears`). Nothing while another hold runs, nor
    /// until `ja::EARS_IMMUNE_MS` after the last covering ended (`deaf`).
    /// Whether it took hold.
    pub fn cover_ears(&mut self, now: u64) -> bool {
        self.cover_ears_with_rules(now, &rules::DEFAULTS)
    }

    /// [`ForceState::cover_ears`] reading a live [`rules::RuleBook`].
    pub fn cover_ears_with_rules(&mut self, now: u64, book: &rules::RuleBook) -> bool {
        if self.deaf_with_rules(now, book) || self.stunned_until > now {
            return false;
        }
        self.stunned_until = now + book.force.crowd.ears_ms;
        self.hold = Hold::Ears;
        self.save = None;
        self.rolls = 0;
        self.ears_until = self.stunned_until;
        true
    }

    /// Whether a Force Scream cannot make this character cover its ears
    /// now: it covers them, or uncovered them less than
    /// `ja::EARS_IMMUNE_MS` ago.
    pub fn deaf(&self, now: u64) -> bool {
        self.deaf_with_rules(now, &rules::DEFAULTS)
    }

    /// [`ForceState::deaf`] reading a live [`rules::RuleBook`].
    pub fn deaf_with_rules(&self, now: u64, book: &rules::RuleBook) -> bool {
        self.ears_until > 0 && now < self.ears_until + book.force.crowd.ears_immune_ms
    }

    /// Since when this character covers its ears, while it does.
    pub fn covering_ears(&self, now: u64) -> Option<u64> {
        self.covering_ears_with_rules(now, &rules::DEFAULTS)
    }

    /// [`ForceState::covering_ears`] reading a live [`rules::RuleBook`].
    pub fn covering_ears_with_rules(&self, now: u64, book: &rules::RuleBook) -> Option<u64> {
        (self.hold == Hold::Ears && self.stunned_until > now)
            .then(|| self.stunned_until.saturating_sub(book.force.crowd.ears_ms))
    }

    /// When the running hold began (sim ms). `hold` puts the first saving
    /// throw one round after the hold begins, and each failed throw puts
    /// the next one a round later, so the start is that many rounds before
    /// the next throw. Covering the ears starts `ja::EARS_MS` before it
    /// ends.
    pub fn held_since(&self) -> u64 {
        self.held_since_with_rules(&rules::DEFAULTS)
    }

    /// [`ForceState::held_since`] reading a live [`rules::RuleBook`].
    pub fn held_since_with_rules(&self, book: &rules::RuleBook) -> u64 {
        if self.hold == Hold::Ears {
            return self.stunned_until.saturating_sub(book.force.crowd.ears_ms);
        }
        let rounds = u64::from(self.rolls) + 1;
        self.save_due
            .saturating_sub(rounds * book.force.crowd.round_ms)
    }

    /// Whether regeneration stops now: for `CAST_PAUSE_MS` after a power
    /// was paid for, while a toggled buff or Force Jump is active, or while
    /// a channel other than drain runs.
    pub fn pausing(&self, now: u64) -> bool {
        self.cast_pause_until > now
            || self.speed_until > now
            || self.protect_until > now
            || self.absorb_until > now
            || self.trick_until > now
            || self.rage_until > now
            || self.sight_until > now
            || self.jumping
            || self
                .channel
                .is_some_and(|channel| channel.power != Power::Drain)
    }

    /// Whether a hand is out: no new hand power starts meanwhile.
    pub fn hand_out(&self, now: u64) -> bool {
        self.hand.is_some_and(|(_, until)| until > now) || self.channel.is_some()
    }

    /// Held still: by C11's hold, or by a KOTOR state that holds
    /// (`effects::state::holds`).
    pub fn stunned(&self, now: u64) -> bool {
        self.stunned_until > now
            || (self.state_until > now && crate::combat::effects::state::holds(self.state))
    }

    /// The absorb level against an incoming power, 0 when it is off.
    pub fn absorbing(&self, now: u64) -> u8 {
        if self.absorb_until > now {
            self.absorb_level
        } else {
            0
        }
    }

    /// Ends the running toggles, the channel and the hand (a death).
    pub fn stop(&mut self) {
        self.speed_until = 0;
        self.protect_until = 0;
        self.absorb_until = 0;
        self.trick_until = 0;
        self.channel = None;
        self.hand = None;
        self.cast_loop = None;
        self.tricked = 0;
        self.jumping = false;
        self.rage_until = 0;
        self.sight_until = 0;
        self.pending_cast = None;
    }

    /// Ends every real-time Force effect that only a real-time cast can end
    /// (`modes::transition`, step 4): calls [`Self::stop`] (toggled powers,
    /// channel, hand, `cast_loop`, Mind Trick, jump, Force Rage, Force Sight),
    /// clears `streams`, `held`, `jump_paid_at`, `cast_pause_until`, and rage
    /// recovery timers. If this fighter was held by Force Grip, clears
    /// `gripped_by`, `hold`, and the grip's stun/save and returns `true` so
    /// the caller restores gravity, run speed, and `CARRIED`.
    pub fn stop_realtime(&mut self, now: u64) -> bool {
        self.stop();
        self.speed_level = 0;
        self.protect_level = 0;
        self.absorb_level = 0;
        self.trick_level = 0;
        self.rage_level = 0;
        self.rage_paid_at = 0;
        self.recover_until = 0;
        self.streams = [None; STREAMS];
        self.held = 0;
        self.jump_paid_at = 0;
        self.cast_pause_until = 0;
        let was_gripped = self.gripped_by.take().is_some();
        if was_gripped {
            self.hold = Hold::default();
            self.stunned_until = self.stunned_until.min(now);
            self.save = None;
        }
        was_gripped
    }

    /// Whether rage runs, and at what level (0 when it does not).
    pub fn raging(&self, now: u64) -> u8 {
        if self.rage_until > now {
            self.rage_level
        } else {
            0
        }
    }

    /// The fire time's factor (the weapon step's fire time): `ja::RAGE_REFIRE` raging,
    /// `ja::RECOVER_REFIRE` in rage's recovery.
    pub fn refire(&self, now: u64) -> f32 {
        self.refire_with_rules(now, &rules::DEFAULTS)
    }

    /// [`ForceState::refire`] reading a live [`rules::RuleBook`].
    pub fn refire_with_rules(&self, now: u64, book: &rules::RuleBook) -> f32 {
        if self.rage_until > now {
            book.force.rage.refire
        } else if self.recover_until > now {
            book.force.rage.recover_refire
        } else {
            1.0
        }
    }

    /// Starts dealing out `total` hundredths from `by` in `slices` equal
    /// slices, one every `every_ms`: returns the first slice, which is due
    /// now. A stream already running from `by` of the same flow adds what it
    /// has left to the new one. With no free slot, or a single slice, all of
    /// it is due now.
    pub fn stream(
        &mut self,
        by: SimId,
        flow: Flow,
        total: i32,
        slices: u8,
        (now, every_ms): (u64, u64),
    ) -> i32 {
        let same = |stream: &Option<Stream>| {
            stream.is_some_and(|stream| stream.by == by && stream.flow == flow)
        };
        let slot = match self.streams.iter().position(same) {
            Some(at) => Some(at),
            None => self.streams.iter().position(Option::is_none),
        };
        let Some(slot) = slot.filter(|_| slices > 1) else {
            return total;
        };
        let total = total + self.streams[slot].map_or(0, |old| old.left);
        let mut stream = Stream {
            by,
            flow,
            left: total,
            slices,
            next: now,
        };
        let first = stream.take(now, every_ms).unwrap_or(total);
        self.streams[slot] = Some(stream);
        first
    }

    /// The slices due by `now` (who cast each, what it does and how much),
    /// the streams that dealt their last slice ended.
    ///
    /// The streams still running then move to the first slots, in the order
    /// they had. A snapshot writes only the running streams and a load puts
    /// them in the first slots, so a state with an empty slot before a
    /// running stream would not come back from a snapshot as it was. The
    /// next stream would then take another slot in the loaded world than in
    /// the world that made the snapshot, and the two would deal their
    /// slices in another order.
    pub fn due_slices(&mut self, now: u64, every_ms: u64) -> Vec<(SimId, Flow, i32)> {
        let mut due = Vec::new();
        let mut running = [None; STREAMS];
        let mut count = 0;
        for mut stream in self.streams.into_iter().flatten() {
            while let Some(slice) = stream.take(now, every_ms) {
                due.push((stream.by, stream.flow, slice));
            }
            if stream.slices > 0 {
                running[count] = Some(stream);
                count += 1;
            }
        }
        self.streams = running;
        due
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u64(self.regen_at);
        out.u32(self.fp_carry as u32);
        out.u16(self.held);
        for time in [
            self.speed_until,
            self.protect_until,
            self.absorb_until,
            self.trick_until,
        ] {
            out.u64(time);
        }
        out.bytes(&[
            self.speed_level,
            self.protect_level,
            self.absorb_level,
            self.trick_level,
        ]);
        write_fixed(out, self.channel.as_ref(), &Channel::BLANK, Channel::encode);
        write_fixed(
            out,
            self.hand.as_ref(),
            &(Gesture::Push, 0),
            |(gesture, until), out| {
                out.u8(*gesture as u8);
                out.u64(*until);
            },
        );
        for time in [
            self.push_pull_ready,
            self.grip_ready,
            self.lightning_ready,
            self.drain_ready,
        ] {
            out.u64(time);
        }
        write_fixed(out, self.gripped_by.as_ref(), &SimId(0), encode_id);
        out.u64(self.stunned_until);
        out.u64(self.immune_until);
        out.u8(self.hold.code());
        out.u64(self.confused_until);
        out.u64(self.tricked);
        out.u8(u8::from(self.jumping));
        out.u64(self.jump_paid_at);
        out.u64(self.rage_until);
        out.u8(self.rage_level);
        out.u64(self.rage_paid_at);
        out.u64(self.recover_until);
        out.u64(self.sight_until);
        out.u8(self.state);
        out.u64(self.state_until);
        out.u64(self.ears_until);
        write_fixed(
            out,
            self.cast_loop.as_ref(),
            &(0, 0, 0),
            |(clip, from, until), out| {
                out.u16(*clip);
                out.u64(*from);
                out.u64(*until);
            },
        );
        write_fixed(
            out,
            self.save.as_ref(),
            &HoldSave { index: 0, dc: 0 },
            |save, out| {
                out.u8(save.index);
                out.u32(save.dc as u32);
            },
        );
        out.u64(self.save_due);
        out.u8(self.rolls);
        out.u8(self.recent);
        out.u64(self.recent_until);
        out.u64(self.cast_pause_until);
        let streams: Vec<&Stream> = self.streams.iter().flatten().collect();
        out.u8(streams.len() as u8);
        for stream in streams {
            stream.encode(out);
        }
        write_fixed(
            out,
            self.pending_cast.as_ref(),
            &PendingCast::BLANK,
            PendingCast::encode,
        );
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<ForceState, DecodeError> {
        let regen_at = input.u64()?;
        let fp_carry = input.u32()? as i32;
        let held = input.u16()?;
        let [speed_until, protect_until, absorb_until, trick_until] =
            [input.u64()?, input.u64()?, input.u64()?, input.u64()?];
        let [speed_level, protect_level, absorb_level, trick_level] = input.array()?;
        let channel = read_fixed(input, &Channel::BLANK, Channel::decode, "channel flag")?;
        let hand = read_fixed(
            input,
            &(Gesture::Push, 0),
            |input| {
                let at = input.at();
                let gesture = GESTURES
                    .get(usize::from(input.u8()?))
                    .copied()
                    .ok_or(input.invalid("gesture", at))?;
                Ok((gesture, input.u64()?))
            },
            "hand flag",
        )?;
        let [push_pull_ready, grip_ready, lightning_ready, drain_ready] =
            [input.u64()?, input.u64()?, input.u64()?, input.u64()?];
        let gripped_by = read_fixed(input, &SimId(0), decode_id, "grip flag")?;
        let stunned_until = input.u64()?;
        let immune_until = input.u64()?;
        let at = input.at();
        let hold = Hold::of_code(input.u8()?).ok_or(input.invalid("hold", at))?;
        let confused_until = input.u64()?;
        let tricked = input.u64()?;
        let at = input.at();
        let jumping = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("force jump flag", at)),
        };
        let mut state = ForceState {
            regen_at,
            fp_carry,
            held,
            speed_until,
            protect_until,
            absorb_until,
            trick_until,
            speed_level,
            protect_level,
            absorb_level,
            trick_level,
            channel,
            hand,
            push_pull_ready,
            grip_ready,
            lightning_ready,
            drain_ready,
            gripped_by,
            stunned_until,
            immune_until,
            hold,
            confused_until,
            tricked,
            jumping,
            jump_paid_at: input.u64()?,
            rage_until: input.u64()?,
            rage_level: input.u8()?,
            rage_paid_at: input.u64()?,
            recover_until: input.u64()?,
            sight_until: input.u64()?,
            state: input.u8()?,
            state_until: input.u64()?,
            ears_until: if input.since(crate::since::snapshot::FEAT_FORCE_SCREAM_EARS) {
                input.u64()?
            } else {
                0
            },
            cast_loop: if input.since(crate::since::snapshot::FEAT_POWER_ROWS) {
                read_fixed(
                    input,
                    &(0, 0, 0),
                    |input| Ok((input.u16()?, input.u64()?, input.u64()?)),
                    "cast loop flag",
                )?
            } else {
                None
            },
            ..ForceState::default()
        };
        if input.since(crate::since::snapshot::FEAT_STUN_SAVES) {
            state.save = read_fixed(
                input,
                &HoldSave { index: 0, dc: 0 },
                |input| {
                    Ok(HoldSave {
                        index: input.u8()?,
                        dc: input.u32()? as i32,
                    })
                },
                "hold save flag",
            )?;
            state.save_due = input.u64()?;
            state.rolls = input.u8()?;
            state.recent = input.u8()?;
            state.recent_until = input.u64()?;
        }
        if input.since(crate::since::snapshot::FORCE_REBALANCE_POINTS) {
            state.cast_pause_until = input.u64()?;
        }
        if input.since(crate::since::snapshot::STREAMED_FORCE_CHANNELS) {
            let at = input.at();
            let count = usize::from(input.u8()?);
            if count > STREAMS {
                return Err(input.invalid("stream count", at));
            }
            for slot in &mut state.streams[..count] {
                *slot = Some(Stream::decode(input)?);
            }
        }
        if input.since(crate::since::snapshot::PHASE5_9G_FORCE_RULES) {
            state.pending_cast = read_fixed(
                input,
                &PendingCast::BLANK,
                PendingCast::decode,
                "pending cast flag",
            )?;
        }
        Ok(state)
    }
}

/// `Power`s in their numbering (`as u8`).
const POWERS: [Power; 13] = [
    Power::Push,
    Power::Pull,
    Power::Lightning,
    Power::Drain,
    Power::Grip,
    Power::Speed,
    Power::Heal,
    Power::Protect,
    Power::Absorb,
    Power::MindTrick,
    Power::Stun,
    Power::Rage,
    Power::Sight,
];

/// How long regaining one point takes (ms) for a character knowing `feats`:
/// the whole pool in the book's `force.pool.refill_ms` (C13). Regenerate
/// Force Points adds what it adds in KOTOR 2 on top: `REGENERATE_FEAT_RATE`
/// of the pool every `force.k1_regeneration.force_time_s`.
pub fn regen_every(feats: &crate::combat::sheet::Feats, max_fp: u16) -> u64 {
    regen_every_with_rules(feats, max_fp, &rules::DEFAULTS)
}

/// [`regen_every`] reading a live [`rules::RuleBook`].
pub fn regen_every_with_rules(
    feats: &crate::combat::sheet::Feats,
    max_fp: u16,
    book: &rules::RuleBook,
) -> u64 {
    let max_fp = max_fp.max(1);
    let refill_ms = book.force.pool.refill_ms;
    if !feats.has(REGENERATE_FEAT) {
        return (refill_ms / u64::from(max_fp)).max(1);
    }
    let pools_per_ms = 1.0 / refill_ms as f32
        + book.force.tsl_regeneration.force_feat_rate
            / (book.force.k1_regeneration.force_time_s * 1000.0);
    ((1.0 / (pools_per_ms * f32::from(max_fp))) as u64).max(1)
}

/// TSL's feat that adds to Force point regeneration (`feat.2da` 143,
/// `REGENERATE_FORCE_POINTS`), and how much.
pub const REGENERATE_FEAT: u16 = crate::combat::sheet::feats::REGENERATE_FORCE_POINTS;
pub const REGENERATE_FEAT_RATE: f32 = rules::force::tsl_regeneration::FORCE_FEAT_RATE;

/// TSL's Force point regeneration for one step of `msec` (its executable's
/// `HandleFPRegeneration`, which replaces C13 in TSL): a rate of the
/// table's out-of-combat base, or in a real fight its in-combat base (Niman
/// and Force Affinity a share of the other, `forms::fp_base`); plus its
/// Wisdom modifier times the table's bonus, `REGENERATE_FEAT_RATE` with
/// `REGENERATE_FEAT`, each regeneration effect's percent (`effect_percent`)
/// and Force Focus's (`forms::fp_bonus`); then the room's Force rating
/// (`rating`) takes that share off for the dark or adds it for the light
/// (the book's `force.tsl_regeneration` alignments). The pool is the
/// executable's `GetMaxForcePoints` (`Sheet::force_points`, the Wisdom
/// modifier for each level counted). The pool and its temporary points over it (`over`,
/// whole; the map reads the executable's `maxFP + stats[+0x18a]`, that
/// field unnamed: [verify] whether it is the temporary points) fill at that
/// rate a `table.time` seconds, by hundredths kept in
/// an accumulator (`ForceState::fp_carry`); within 0 and the pool and
/// those points. A negative rate drains it.
#[allow(clippy::too_many_arguments)]
pub fn regenerate_tsl(
    state: &mut ForceState,
    fp: &mut i32,
    sheet: &crate::combat::Sheet,
    table: crate::script::FpRegeneration,
    step: (bool, i32, i32, i32),
    msec: u32,
) {
    regenerate_tsl_with_rules(state, fp, sheet, table, step, msec, &rules::DEFAULTS);
}

/// [`regenerate_tsl`] reading a live [`rules::RuleBook`] in real-time mode
/// (out-of-combat refill accelerated to `force.pool.refill_ms`).
#[allow(clippy::too_many_arguments)]
pub fn regenerate_tsl_with_rules(
    state: &mut ForceState,
    fp: &mut i32,
    sheet: &crate::combat::Sheet,
    table: crate::script::FpRegeneration,
    step: (bool, i32, i32, i32),
    msec: u32,
    book: &rules::RuleBook,
) {
    regenerate_tsl_mode_with_rules(state, fp, sheet, table, step, msec, false, book);
}

/// [`regenerate_tsl_with_rules`] using TSL's authentic out-of-combat rate
/// (`table.out_of_combat` over `table.time` seconds) under `rules.kotor`.
#[allow(clippy::too_many_arguments)]
pub fn regenerate_tsl_classic_with_rules(
    state: &mut ForceState,
    fp: &mut i32,
    sheet: &crate::combat::Sheet,
    table: crate::script::FpRegeneration,
    step: (bool, i32, i32, i32),
    msec: u32,
    book: &rules::RuleBook,
) {
    regenerate_tsl_mode_with_rules(state, fp, sheet, table, step, msec, true, book);
}

#[allow(clippy::too_many_arguments)]
fn regenerate_tsl_mode_with_rules(
    state: &mut ForceState,
    fp: &mut i32,
    sheet: &crate::combat::Sheet,
    table: crate::script::FpRegeneration,
    (fighting, effect_percent, rating, over): (bool, i32, i32, i32),
    msec: u32,
    classic: bool,
    book: &rules::RuleBook,
) {
    use crate::combat::forms;
    use crate::combat::sheet::Ability;
    let tsl = &book.force.tsl_regeneration;
    let dark = tsl.dark_below;
    let light = tsl.light_from;
    let mut rate = if fighting {
        forms::fp_base_with_rules(sheet, table.out_of_combat, table.in_combat, book)
    } else if classic {
        table.out_of_combat
    } else {
        table
            .out_of_combat
            .max(table.time * 1000.0 / book.force.pool.refill_ms as f32)
    };
    rate += table.wis_bonus * sheet.modifier(Ability::Wisdom) as f32;
    if sheet.feats.has(REGENERATE_FEAT) {
        rate += tsl.force_feat_rate;
    }
    rate += effect_percent as f32 / 100.0;
    rate += forms::fp_bonus_with_rules(sheet, book);
    let shift = rating as f32 * rate / 100.0;
    if sheet.good_evil < dark {
        rate -= shift;
    } else if sheet.good_evil >= light {
        rate += shift;
    }
    let most = i32::from(sheet.force_points_with_rules(book)) + over.max(0);
    let max_fp = most * 100;
    if *fp >= max_fp && rate >= 0.0 && state.fp_carry >= 0 {
        if state.fp_carry != 0 {
            state.fp_carry = 0;
        }
        return;
    }
    if *fp <= 0 && rate <= 0.0 && state.fp_carry <= 0 {
        if state.fp_carry != 0 {
            state.fp_carry = 0;
        }
        return;
    }
    let per_second = rate / table.time.max(0.0001) * most as f32;
    let gained = per_second * 100.0 * msec as f32 / 1000.0 + state.fp_carry as f32 / 1000.0;
    let whole = gained.trunc();
    let next = *fp + whole as i32;
    if next > max_fp || (next == max_fp && gained >= 0.0) {
        *fp = max_fp;
        state.fp_carry = 0;
    } else if next < 0 || (next == 0 && gained <= 0.0) {
        *fp = 0;
        state.fp_carry = 0;
    } else {
        *fp = next;
        state.fp_carry = ((gained - whole) * 1000.0).round() as i32;
    }
}

/// K1's authentic Force point regeneration for a living party member under
/// `rules.kotor` (`regeneration.2da`'s `forceregen` row 0 in combat, row 1
/// out of combat or in stealth): each second adds
/// `max(floor_per_s, forceregen * scale * (max_fp + bonus_fp))` up to
/// `max_fp + bonus_fp`, with no cast pause.
pub fn regenerate_k1_with_rules(
    state: &mut ForceState,
    fp: &mut i32,
    sheet: &crate::combat::Sheet,
    rates: crate::script::K1ForceRegeneration,
    (fighting, over): (bool, i32),
    msec: u32,
    book: &rules::RuleBook,
) {
    if state.regen_at != 0 {
        state.regen_at = 0;
    }
    let most = i32::from(sheet.force_points_with_rules(book)) + over.max(0);
    let max_fp = most * 100;
    if max_fp <= 0 || (*fp >= max_fp && state.fp_carry >= 0) {
        if state.fp_carry != 0 {
            state.fp_carry = 0;
        }
        return;
    }
    let row_rate = if fighting {
        rates.in_combat
    } else {
        rates.out_of_combat
    };
    let k1 = &book.force.k1_regeneration;
    let per_second = (row_rate * k1.scale * most as f32).max(k1.floor_per_s);
    let gained = per_second * 100.0 * msec as f32 / 1000.0 + state.fp_carry as f32 / 1000.0;
    let whole = gained.trunc();
    let next = *fp + whole as i32;
    if next >= max_fp {
        *fp = max_fp;
        state.fp_carry = 0;
    } else {
        *fp = next.max(0);
        state.fp_carry = ((gained - whole) * 1000.0).round() as i32;
    }
}

/// One step of regeneration (C13, JA's power upkeep): a point
/// each `regen_every` for a character knowing `feats`, up to the maximum;
/// while `paused` (or full) the clock clears to zero, so it resumes a
/// period after the pause ends.
pub fn regenerate(
    state: &mut ForceState,
    fp: &mut i32,
    pool: (&crate::combat::sheet::Feats, u16),
    paused: bool,
    now: u64,
) {
    regenerate_with_rules(state, fp, pool, paused, now, &rules::DEFAULTS);
}

/// [`regenerate`] reading a live [`rules::RuleBook`].
pub fn regenerate_with_rules(
    state: &mut ForceState,
    fp: &mut i32,
    (feats, max_fp): (&crate::combat::sheet::Feats, u16),
    paused: bool,
    now: u64,
    book: &rules::RuleBook,
) {
    let every = regen_every_with_rules(feats, max_fp, book);
    let max = i32::from(max_fp) * 100;
    if paused || *fp >= max {
        // Keep drain timers past the normal period, while clearing idle
        // cooldowns to 0 so unchanged actors stop churning every tick.
        if state.regen_at != 0 && state.regen_at <= now + every {
            state.regen_at = 0;
        }
        return;
    }
    if state.regen_at == 0 {
        state.regen_at = now + every;
        return;
    }
    while state.regen_at <= now && *fp < max {
        *fp = (*fp + 100).min(max);
        state.regen_at += every;
    }
    if *fp >= max {
        state.regen_at = 0;
    }
}

/// How fast a character with Force points regains them in combat in KOTOR 1,
/// in hundredths of a point a second. The base is `force.pool.combat_rate`
/// plus `force.pool.wisdom_rate` for each point of the Wisdom modifier, and
/// never less than `force.pool.combat_rate`. Regeneration effects then add
/// their `percent` of that rate. The rate is never below 0.
pub fn combat_rate(sheet: &crate::combat::Sheet, percent: i32) -> i32 {
    combat_rate_with_rules(sheet, percent, &rules::DEFAULTS)
}

/// [`combat_rate`] reading a live [`rules::RuleBook`].
pub fn combat_rate_with_rules(
    sheet: &crate::combat::Sheet,
    percent: i32,
    book: &rules::RuleBook,
) -> i32 {
    use crate::combat::sheet::Ability;
    let p = &book.force.pool;
    let base = (p.combat_rate + p.wisdom_rate * sheet.modifier(Ability::Wisdom)).max(p.combat_rate);
    (base * (100 + percent) / 100).max(0)
}

/// One step of `msec` of regeneration in combat in KOTOR 1: `rate`
/// hundredths of a point a second (`combat_rate`), up to the pool of
/// `max_fp` whole points. The part of a hundredth not yet gained waits in
/// `ForceState::fp_carry`, in thousandths, so the step stays exact. While
/// `paused` (or full) nothing is gained and the carry clears. The
/// out-of-combat clock (`regen_at`) clears too, so `regenerate` starts a
/// full period after the fight.
pub fn regenerate_fighting(
    state: &mut ForceState,
    fp: &mut i32,
    (max_fp, rate): (u16, i32),
    paused: bool,
    msec: u32,
) {
    if state.regen_at != 0 {
        state.regen_at = 0;
    }
    let max = i32::from(max_fp) * 100;
    if paused || *fp >= max || rate <= 0 {
        if state.fp_carry != 0 {
            state.fp_carry = 0;
        }
        return;
    }
    let total = rate.saturating_mul(i32::try_from(msec).unwrap_or(i32::MAX)) + state.fp_carry;
    *fp = (*fp + total / 1000).min(max);
    state.fp_carry = if *fp >= max { 0 } else { total % 1000 };
}

/// A channel's cost this step (C12, hundredths of an FP): nothing for its
/// first run (`ja::CHANNEL_MS`: the cast paid it), then `cost` per
/// `force.channel.impact_every_ms` when the power's script runs or `cost`
/// per second when it does not. A scripted grip is paid once when it takes
/// hold and costs nothing past its start (QUIRKS.md Q-0751).
pub fn channel_cost(
    power: Power,
    cost: i32,
    from: u64,
    now: u64,
    msec: u32,
    scripted: bool,
) -> i32 {
    channel_cost_with_rules(power, cost, from, now, msec, scripted, &rules::DEFAULTS)
}

/// [`channel_cost`] reading a live [`rules::RuleBook`].
pub fn channel_cost_with_rules(
    power: Power,
    cost: i32,
    from: u64,
    now: u64,
    msec: u32,
    scripted: bool,
    book: &rules::RuleBook,
) -> i32 {
    let start = from + book.force.channel.run_ms;
    if cost <= 0 || now < start || (scripted && power == Power::Grip) {
        return 0;
    }
    let period_ms = if scripted {
        book.force.channel.impact_every_ms
    } else {
        1000
    };
    let period = i64::try_from(period_ms).unwrap_or(1000).max(1);
    let cost = i64::from(cost);
    let elapsed = now.saturating_sub(start);
    let next_elapsed = elapsed.saturating_add(u64::from(msec));
    let prev_paid = cost.saturating_mul(i64::try_from(elapsed).unwrap_or(0)) / period;
    let next_paid = cost.saturating_mul(i64::try_from(next_elapsed).unwrap_or(0)) / period;
    i32::try_from((next_paid - prev_paid).max(0)).unwrap_or(0)
}

/// Protect at `level` against a hit of `damage` hundredths of health on one
/// with `max_hp` most health and `fp` of its `max_fp` pool (hundredths):
/// the hundredths it prevents and the hundredths of pool it pays. JA counts
/// in its points (1% of the most): a share of the hit up to the level's cap
/// is stopped at the level's rate of pool, and what the pool cannot pay
/// gets through; the part above the cap gets through free (QUIRKS.md
/// Q-0033).
pub fn protect(level: u8, damage: i32, max_hp: u16, fp: i32, max_fp: u16) -> (i32, i32) {
    protect_with_rules(level, damage, max_hp, fp, max_fp, &rules::DEFAULTS)
}

/// [`protect`] reading a live [`rules::RuleBook`].
pub fn protect_with_rules(
    level: u8,
    damage: i32,
    max_hp: u16,
    fp: i32,
    max_fp: u16,
    book: &rules::RuleBook,
) -> (i32, i32) {
    let index = usize::from(level.clamp(1, 3) - 1);
    let max_hp = i64::from(max_hp.max(1));
    let max_fp = i64::from(max_fp.max(1));
    let damage = i64::from(damage);
    let p = &book.force.protect;
    // Hundredths of JA points.
    let hit = damage * 100 / max_hp;
    let counted = hit.min(p.cap[index] * 100);
    let owed = counted * p.rate[index] / 1000;
    let stopped = counted * p.share[index] / 1000;
    let pool = i64::from(fp) * 100 / max_fp;
    let paid = owed.min(pool);
    let prevented = stopped - (owed - paid);
    let prevented = (prevented.max(0) * max_hp / 100).min(damage);
    (prevented as i32, (paid * max_fp / 100) as i32)
}

/// JA's numbers for the powers (I23 section 4), from the book's chapter
/// `force` (`data/rules/force.toml`).
pub mod ja {
    use rules::force::absorb;
    use rules::force::channel;
    use rules::force::crowd;
    use rules::force::drain;
    use rules::force::grip;
    use rules::force::heal;
    use rules::force::lightning;
    use rules::force::mind_trick;
    use rules::force::protect;
    use rules::force::push;
    use rules::force::rage;
    use rules::force::sight;
    use rules::force::speed;

    pub const TICK_MS: u64 = channel::TICK_MS;
    pub const CHANNEL_MS: u64 = channel::RUN_MS;
    pub const DELAY_MS: [u64; 2] = channel::DELAY_MS;
    pub const LINE_RANGE: f32 = channel::LINE_RANGE;
    pub const CONE_DOT: f32 = channel::CONE_DOT;
    pub const IMPACT_EVERY_MS: u64 = channel::IMPACT_EVERY_MS;
    pub const LIGHTNING_RADIUS: f32 = lightning::RADIUS;
    pub const LIGHTNING_POINTS: i32 = lightning::POINTS;
    pub const LIGHTNING_EXTRA: u8 = lightning::EXTRA;
    pub const DRAIN_RADIUS: f32 = drain::RADIUS;
    pub const DRAIN: [i32; 3] = drain::POINTS;
    pub const DRAIN_CASTER_WAIT_MS: u64 = drain::CASTER_WAIT_MS;
    pub const DRAIN_VICTIM_WAIT_MS: u64 = drain::VICTIM_WAIT_MS;
    pub const GRIP_RANGE: f32 = grip::RANGE;
    pub const GRIP_POINTS: i32 = grip::POINTS;
    pub const GRIP_SQUEEZE_MS: u64 = grip::SQUEEZE_EVERY_MS;
    pub const GRIP_HOLD_MS: [u64; 3] = grip::HOLD_MS;
    pub const GRIP_CRUSH_MS: u64 = grip::CRUSH_MS;
    pub const GRIP_CRUSH: [i32; 3] = grip::CRUSH;
    pub const GRIP_CRUSH_HAND_MS: u64 = grip::CRUSH_HAND_MS;
    pub const GRIP_FRONT_DOT: f32 = grip::FRONT_DOT;
    pub const GRIP_LIFT_EVERY_MS: u64 = grip::LIFT_EVERY_MS;
    pub const GRIP_LIFT: f32 = grip::LIFT;
    pub const GRIP_CARRY_AHEAD: f32 = grip::CARRY_AHEAD;
    pub const GRIP_CARRY_UP: f32 = grip::CARRY_UP;
    pub const GRIP_CARRY_WITHIN: [f32; 4] = grip::CARRY_WITHIN;
    pub const GRIP_CARRY_SPEEDS: [f32; 4] = grip::CARRY_SPEEDS;
    pub const GRIP_CARRY_BEYOND: f32 = grip::CARRY_BEYOND;
    pub const GRIP_COOLDOWN_MS: u64 = grip::COOLDOWN_MS;
    pub const GRIP_BROKEN_MS: u64 = grip::BROKEN_MS;
    pub const GRIPPING_SCALE: f32 = grip::GRIPPING_SCALE;
    pub const GRIPPED_SCALE: [f32; 2] = grip::GRIPPED_SCALE;
    pub const PUSH_PULL_AIMED: f32 = push::AIMED_REACH;
    /// The area throws' reach: rank 2's (Force Whirlwind), rank 3's.
    pub const PUSH_PULL_RANGE: [f32; 2] = push::AREA_REACH;
    pub const PUSH_PULL_FIELD: [f32; 2] = push::FIELD;
    pub const PUSH_PULL_FRONT: f32 = push::FRONT_DOT;
    pub const PUSH_PULL_STRENGTH: f32 = push::STRENGTH;
    pub const SHOVE_FALLOFF: f32 = push::FALLOFF;
    pub const SHOVE_MIN: f32 = push::LEAST_SHOVE;
    pub const SHOVE_LIFT: f32 = push::LEAST_LIFT;
    pub const PUSH_HAND_MS: u64 = push::PUSH_HAND_MS;
    pub const PULL_HAND_MS: u64 = push::PULL_HAND_MS;
    pub const PUSH_COOLDOWN_MS: u64 = push::PUSH_COOLDOWN_MS;
    pub const PULL_COOLDOWN_MS: u64 = push::PULL_COOLDOWN_MS;
    pub const KNOCKDOWN_MS: u64 = push::KNOCKDOWN_MS;
    pub const KNOCKDOWN_REACH: f32 = push::KNOCKDOWN_REACH;
    pub const COUNTERED: [f32; 3] = push::COUNTERED;
    pub const SAVED_STRENGTH: f32 = push::SAVED_STRENGTH;
    pub const WHIRLWIND_DIVISOR: u16 = rules::force::push::whirlwind::LEVEL_DIVISOR;
    pub const WHIRLWIND_LEAST: u16 = rules::force::push::whirlwind::LEAST_DAMAGE;
    pub const ABSORB_THROW: i32 = absorb::THROW_GAIN;
    pub const ABSORB_TICK: i32 = absorb::TICK_GAIN;
    pub const SPEED_SCALE: f32 = speed::SCALE;
    pub const SPEED_MS: [u64; 3] = speed::LENGTH_MS;
    pub const TOGGLE_MIN_MS: u64 = rules::force::casting::TOGGLE_MIN_MS;
    pub const GUARD_MS: u64 = protect::LENGTH_MS;
    pub const PROTECT_SHARE: [i64; 3] = protect::SHARE;
    pub const PROTECT_RATE: [i64; 3] = protect::RATE;
    pub const PROTECT_CAP: [i64; 3] = protect::CAP;
    pub const HEAL_RANGE: [f32; 3] = heal::REACH;
    pub const HEAL: [i32; 3] = heal::POINTS;
    pub const TRICK_AIMED: f32 = mind_trick::AIMED_REACH;
    pub const TRICK_AREA: f32 = mind_trick::AREA_REACH;
    pub const TRICK_FIELD: f32 = mind_trick::AREA_FIELD;
    pub const TRICK_MS: [u64; 3] = mind_trick::LENGTH_MS;
    pub const CONFUSE_MS: [u64; 3] = mind_trick::CONFUSE_MS;
    /// The hand a cast puts out (mind trick's, and every KOTOR power's).
    pub const TRICK_HAND_MS: u64 = rules::force::casting::HAND_MS;
    pub const STUN_RANGE: f32 = crowd::REACH;
    pub const STUN_FIELD: f32 = crowd::AREA_FIELD;
    pub const STUN_MS: u64 = crowd::HOLD_MS;
    pub const IMMUNE_MS: u64 = crowd::IMMUNE_MS;
    pub const ROUND_MS: u64 = crowd::ROUND_MS;
    pub const STRUGGLE_BONUS: i32 = crowd::STRUGGLE_BONUS;
    pub const LONGEST_MS: u64 = crowd::LONGEST_MS;
    pub const RECENT_MS: u64 = crowd::RECENT_MS;
    pub const SECOND_PERCENT: u64 = crowd::SECOND_PERCENT;
    pub const THIRD_PERCENT: u64 = crowd::THIRD_PERCENT;
    pub const MOST_RECENT: u8 = crowd::MOST_RECENT;
    pub const EARS_MS: u64 = crowd::EARS_MS;
    pub const EARS_IMMUNE_MS: u64 = crowd::EARS_IMMUNE_MS;
    pub const RAGE_MS: [u64; 3] = rage::LENGTH_MS;
    pub const RAGE_HP_EVERY_MS: [u64; 3] = rage::HP_EVERY_MS;
    pub const RAGE_HP: i32 = rage::HP;
    pub const RAGE_LEAST: i32 = rage::LEAST;
    pub const RAGE_FLOOR_HP: i32 = rage::FLOOR_HP;
    pub const RECOVER_MS: u64 = rage::RECOVER_MS;
    pub const RAGE_SPEED: f32 = rage::SPEED;
    pub const RECOVER_SPEED: f32 = rage::RECOVER_SPEED;
    pub const RAGE_REFIRE: f32 = rage::REFIRE;
    pub const RECOVER_REFIRE: f32 = rage::RECOVER_REFIRE;
    pub const SIGHT_MS: [u64; 3] = sight::LENGTH_MS;
}
