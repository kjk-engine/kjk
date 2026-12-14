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

pub use sim_world::combat::force::{
    Channel, Flow, ForceState, Gesture, HoldKind, HoldSave, PendingCast, Power, STREAMS, Stream,
    Struggled, of_row,
};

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

    /// What Force Redirection adds to the deflection bonus of every weapon
    /// `sheet` holds: nothing without it.
    pub fn bonus(sheet: &Sheet) -> i8 {
        bonus_with_rules(sheet, &rules::DEFAULTS)
    }

    /// [`bonus`] reading a live [`rules::RuleBook`].
    pub fn bonus_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i8 {
        combat_rules::deflect::force_redirection_bonus_with_rules(&sheet.powers, book)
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
        combat_rules::deflect::force_bolt_level_with_rules(&sheet.powers, deflect, book)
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
        combat_rules::deflect::force_bolt_level_roll_with_rules(&sheet.powers, deflect, rng, book)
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

    pub use sim_world::combat::force::immunity;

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

pub(crate) trait ChannelSimExt {
    fn with_row_before(self, powers: &Powers) -> Channel;
}

impl ChannelSimExt for Channel {
    /// The channel of a snapshot from before channels kept their row, given
    /// the row it ran as then. That was the lowest row of the channel's
    /// power and level that the caster knows (`powers`), else the caster's
    /// best row of the power. Such a snapshot had no mod shapes.
    fn with_row_before(self, powers: &Powers) -> Channel {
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

fn encode_channel(channel: &Channel, out: &mut Writer) {
    out.u8(channel.power as u8);
    out.u8(channel.level);
    out.u16(channel.row);
    out.u64(channel.until);
    out.u64(channel.next_tick);
    out.u64(channel.from);
    write_fixed(out, channel.target.as_ref(), &SimId(0), encode_id);
}

fn decode_channel(input: &mut Reader) -> Result<Channel, DecodeError> {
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

fn encode_stream(stream: &Stream, out: &mut Writer) {
    encode_id(&stream.by, out);
    let (code, row) = match stream.flow {
        Flow::Hurt(row) => (0, row),
        Flow::Heal => (1, None),
        Flow::Pool => (2, None),
    };
    out.u8(code);
    write_fixed(out, row.as_ref(), &0, |row, out| out.u8(*row));
    out.u32(stream.left as u32);
    out.u8(stream.slices);
    out.u64(stream.next);
}

fn decode_stream(input: &mut Reader) -> Result<Stream, DecodeError> {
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

const GESTURES: [Gesture; 4] = [Gesture::Push, Gesture::Pull, Gesture::Choke, Gesture::Cast];

fn encode_pending_cast(cast: &PendingCast, out: &mut Writer) {
    out.u16(cast.spell_row);
    out.u16(cast.flags);
    encode_id(&cast.target, out);
    for bits in cast.at_bits {
        out.u32(bits);
    }
    out.u64(cast.due_ms);
}

fn decode_pending_cast(input: &mut Reader) -> Result<PendingCast, DecodeError> {
    Ok(PendingCast {
        spell_row: input.u16()?,
        flags: input.u16()?,
        target: decode_id(input)?,
        at_bits: [input.u32()?, input.u32()?, input.u32()?],
        due_ms: input.u64()?,
    })
}

/// How long Force points stop regenerating after a character pays for a
/// Force power (ms). A Force Jump does not count as a power here.
pub const CAST_PAUSE_MS: u64 = rules::force::pool::CAST_PAUSE_MS;

pub(crate) trait ForceStateWire {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<ForceState, DecodeError>;
}

impl ForceStateWire for ForceState {
    fn encode(&self, out: &mut Writer) {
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
        write_fixed(out, self.channel.as_ref(), &Channel::BLANK, encode_channel);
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
            encode_stream(stream, out);
        }
        write_fixed(
            out,
            self.pending_cast.as_ref(),
            &PendingCast::BLANK,
            encode_pending_cast,
        );
    }

    fn decode(input: &mut Reader) -> Result<ForceState, DecodeError> {
        let regen_at = input.u64()?;
        let fp_carry = input.u32()? as i32;
        let held = input.u16()?;
        let [speed_until, protect_until, absorb_until, trick_until] =
            [input.u64()?, input.u64()?, input.u64()?, input.u64()?];
        let [speed_level, protect_level, absorb_level, trick_level] = input.array()?;
        let channel = read_fixed(input, &Channel::BLANK, decode_channel, "channel flag")?;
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
                *slot = Some(decode_stream(input)?);
            }
        }
        if input.since(crate::since::snapshot::PHASE5_9G_FORCE_RULES) {
            state.pending_cast = read_fixed(
                input,
                &PendingCast::BLANK,
                decode_pending_cast,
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
