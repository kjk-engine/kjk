//! Traps and mines (`docs/COMBAT.md`): KOTOR's
//! rules for finding, disarming, recovering and laying them, and what a
//! trap is (`Trap`, a `traps.2da` row's `TrapRow`). Pure: the authority
//! applies them (`world::traps`).

use crate::math::DetFloat as _;
use crate::module::{ObjectData, Standing};

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use crate::world::traps::probes::{lay_while_running, walk_probes};
#[cfg(feature = "probes")]
pub use probes::probes;

/// How often every creature looks for traps near it (ms), and how far
/// (metres, from the trap's `RADIUS_M` circle).
pub const DETECT_EVERY_MS: u64 = rules::traps::detect::EVERY_MS;
pub const DETECT_RANGE_M: f32 = rules::traps::detect::RANGE_M;
/// `ranges.2da` `TrapRadius` (`ModuleData::ranges`), K1's where a level
/// has none.
pub const RADIUS_M: f32 = crate::module::Ranges::K1.trap_radius_m;
/// How far from a mine's middle (metres, across the floor) it is disarmed
/// or recovered: beside it, outside its circle.
pub const REACH_M: f32 = rules::traps::disarm::REACH_M;
/// How long disarming or recovering takes, and laying (ms).
pub const DISARM_MS: u64 = rules::traps::disarm::MS;
pub const LAY_MS: u64 = rules::traps::lay::MS;
/// The most traps the party may have laid in an area.
pub const LAID_MOST: usize = rules::traps::lay::MOST;
/// A laid mine's area: the square this far each way from where it stands
/// (metres).
pub const LAID_HALF_M: f32 = rules::traps::lay::HALF_M;
/// A disarm DC past this never yields.
pub const HOPELESS_DC: i16 = rules::traps::disarm::HOPELESS_DC;
/// What a laid mine's template is named (no resref holds `*`).
pub const LAID_PREFIX: &str = "*mine";

/// The items that every seat sees, and who carries the kits asked for
/// (`Goods::pack_of`).
type Carried<'a> = (&'a crate::inventory::Goods, u32);

/// Whether the party carries a trap kit, as every seat sees the party's
/// items (`Snapshot::goods`). `catalog` is the module's.
pub fn party_has_kit(carried: Carried, catalog: &crate::inventory::Catalog) -> bool {
    party_kits(carried, catalog) > 0
}

/// How many trap kits the party carries, counting each kit in a stack.
/// Kits a member has equipped are not counted, as `world::traps::kits`
/// leaves them out. `catalog` is the module's.
pub fn party_kits((goods, pack): Carried, catalog: &crate::inventory::Catalog) -> u32 {
    goods
        .carried(pack)
        .filter(|(_, item)| {
            goods
                .facts(catalog, &item.template)
                .is_some_and(|facts| facts.trap.is_some())
        })
        .map(|(_, item)| u32::from(item.stack))
        .sum()
}

/// The kit a lay sets (`world::traps`): its template, its `traps.2da` row
/// and how many kits of that row the party carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaidKit {
    pub template: String,
    pub row: u8,
    pub left: u32,
}

/// The kit the party's next lay sets, as every seat sees the party's items:
/// the kit the layer picked, else the best of the kits it carries
/// (`chosen_kit`), the first in id order of that row, as the lay picks it.
/// `catalog` is the module's item catalog, and `traps` is the module's
/// `traps.2da`. `reach` is the layer's best possible check (`lay_reach`),
/// and `picked` the row of the kit the layer picked (`Picks::mine`).
pub fn laid_kit(
    carried: Carried,
    catalog: &crate::inventory::Catalog,
    traps: &[TrapRow],
    (reach, picked): (Option<i16>, Option<u8>),
) -> Option<LaidKit> {
    let kits = carried_kits(carried, catalog, traps);
    let row = chosen_kit(traps, kits.iter().map(|kit| kit.row), reach, picked)?;
    kits.into_iter().find(|kit| kit.row == row)
}

/// Each kind of mine kit the party carries, as every seat sees the party's
/// items, in `traps.2da` row order: the first item of the row in id order
/// and how many kits of the row the party carries. Both games' mine menu
/// lists each of them. A row that is not a kit (`best_kit`) is left out.
pub fn carried_kits(
    (goods, pack): Carried,
    catalog: &crate::inventory::Catalog,
    traps: &[TrapRow],
) -> Vec<LaidKit> {
    let mut kits: Vec<LaidKit> = Vec::new();
    let carried = goods
        .carried(pack)
        .filter_map(|(_, item)| Some((item, goods.facts(catalog, &item.template)?.trap?)))
        .filter(|(_, row)| is_kit(traps, *row));
    for (item, row) in carried {
        match kits.iter_mut().find(|kit| kit.row == row) {
            Some(kit) => kit.left += u32::from(item.stack),
            None => kits.push(LaidKit {
                template: item.template.clone(),
                row,
                left: u32::from(item.stack),
            }),
        }
    }
    kits.sort_by_key(|kit| kit.row);
    kits
}

pub use sim_world::object::{Trap, TrapRow};

/// How a disarm or recover went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
    /// Failed badly: the trap springs on whoever tried.
    Sprung,
}

/// A laid mine's DCs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Laid {
    pub detect_dc: u8,
    pub disarm_dc: u8,
}

/// Whether a creature finds a trap: Awareness total + its die
/// (`detect::DIE`) + `detect::BASE`, `detect::RUNNING` less while running,
/// reaching its detect DC.
pub fn detects(awareness: i16, d10: u8, running: bool, dc: u8) -> bool {
    detects_with_rules(awareness, d10, running, dc, &rules::DEFAULTS)
}

/// [`detects`] reading a live [`rules::RuleBook`].
pub fn detects_with_rules(
    awareness: i16,
    d10: u8,
    running: bool,
    dc: u8,
    book: &rules::RuleBook,
) -> bool {
    let detect = &book.traps.detect;
    awareness + i16::from(d10) + detect.base - if running { detect.running } else { 0 }
        >= i16::from(dc)
}

/// The sum of a check: the die rolled (in combat), else `checks::TAKEN`.
fn sum(total: i16, roll: Option<u8>, book: &rules::RuleBook) -> i16 {
    i16::from(roll.unwrap_or(book.interaction.checks.taken)) + total
}

/// Disarming: a trap the party made yields; else the sum against the DC
/// (0 counts as 1), never past `HOPELESS_DC`; short by more than
/// `disarm::SPRINGS_SHORT_BY`, it springs.
pub fn disarm(total: i16, roll: Option<u8>, dc: u8, own: bool) -> Outcome {
    disarm_with_rules(total, roll, dc, own, &rules::DEFAULTS)
}

/// [`disarm`] reading a live [`rules::RuleBook`].
pub fn disarm_with_rules(
    total: i16,
    roll: Option<u8>,
    dc: u8,
    own: bool,
    book: &rules::RuleBook,
) -> Outcome {
    if own {
        return Outcome::Done;
    }
    let disarm = &book.traps.disarm;
    let (got, dc) = (sum(total, roll, book), i16::from(dc.max(1)));
    if dc <= disarm.hopeless_dc && got >= dc {
        Outcome::Done
    } else if got < dc - disarm.springs_short_by {
        Outcome::Sprung
    } else {
        Outcome::Failed
    }
}

/// Recovering: as disarming against `recover::HARDER` more; short by more
/// than `recover::SPRINGS_SHORT_BY`, it springs.
pub fn recover(total: i16, roll: Option<u8>, dc: u8, own: bool) -> Outcome {
    recover_with_rules(total, roll, dc, own, &rules::DEFAULTS)
}

/// [`recover`] reading a live [`rules::RuleBook`].
pub fn recover_with_rules(
    total: i16,
    roll: Option<u8>,
    dc: u8,
    own: bool,
    book: &rules::RuleBook,
) -> Outcome {
    if own {
        return Outcome::Done;
    }
    let recover = &book.traps.recover;
    let (got, dc) = (
        sum(total, roll, book),
        i16::from(dc.max(1)) + i16::from(recover.harder),
    );
    if got >= dc {
        Outcome::Done
    } else if got < dc - recover.springs_short_by {
        Outcome::Sprung
    } else {
        Outcome::Failed
    }
}

/// Laying a mine of `row`: the sum (+`lay::RANKS_BONUS` with
/// `lay::RANKS_FOR_BONUS` base ranks) against its `setdc`; the mine's DCs
/// its row's mods plus the sum. A failure lays nothing, but in combat (a
/// roll) a failure by more than `lay::LAYS_ANYWAY_SHORT_BY` lays it all the
/// same (KOTOR's, Q-0142).
pub fn lay(total: i16, base_ranks: u8, roll: Option<u8>, row: &TrapRow) -> (i16, Option<Laid>) {
    lay_with_rules(total, base_ranks, roll, row, &rules::DEFAULTS)
}

/// [`lay`] reading a live [`rules::RuleBook`].
pub fn lay_with_rules(
    total: i16,
    base_ranks: u8,
    roll: Option<u8>,
    row: &TrapRow,
    book: &rules::RuleBook,
) -> (i16, Option<Laid>) {
    let lay = &book.traps.lay;
    let got = lay_sum(total, base_ranks, roll, book);
    let set = i16::from(row.set_dc);
    let laid = got >= set || (roll.is_some() && got < set - lay.lays_anyway_short_by);
    let dc = |modifier: u8| (i16::from(modifier) + got).clamp(0, 255) as u8;
    (
        got,
        laid.then(|| Laid {
            detect_dc: dc(row.detect_mod),
            disarm_dc: dc(row.disarm_mod),
        }),
    )
}

/// The sum of a lay's check, as `lay` adds it up.
fn lay_sum(total: i16, base_ranks: u8, roll: Option<u8>, book: &rules::RuleBook) -> i16 {
    let lay = &book.traps.lay;
    sum(total, roll, book)
        + if base_ranks >= lay.ranks_for_bonus {
            lay.ranks_bonus
        } else {
            0
        }
}

/// The best check a character can make to lay a mine, as `lay` adds it up.
/// `total` is the character's Demolitions total and `base_ranks` its own
/// Demolitions ranks. Out of combat the roll is the one a check takes
/// (`checks.taken`). In combat it is the die's highest face. A kit whose
/// `setdc` is at most this sum can be set.
pub fn lay_reach(total: i16, base_ranks: u8, in_combat: bool) -> i16 {
    lay_reach_with_rules(total, base_ranks, in_combat, &rules::DEFAULTS)
}

/// [`lay_reach`] reading a live [`rules::RuleBook`].
pub fn lay_reach_with_rules(
    total: i16,
    base_ranks: u8,
    in_combat: bool,
    book: &rules::RuleBook,
) -> i16 {
    let best_roll = in_combat.then(|| book.interaction.checks.die.min(255) as u8);
    lay_sum(total, base_ranks, best_roll, book)
}

/// Whether a creature walking in springs a trap: hostile (`standing`
/// toward its creator, else its faction, `HOSTILE_AT_MOST` or less), not
/// of its faction, not immune to traps.
pub fn springs(standing: u8, same_faction: bool, immune: bool) -> bool {
    springs_with_rules(standing, same_faction, immune, &rules::DEFAULTS)
}

/// [`springs`] reading a live [`rules::RuleBook`].
pub fn springs_with_rules(
    standing: u8,
    same_faction: bool,
    immune: bool,
    book: &rules::RuleBook,
) -> bool {
    standing <= book.world.factions.hostile_at_most && !same_faction && !immune
}

/// Whether a trap of faction `trap` is hostile to a character of faction
/// `by`. It is hostile when its faction is not the character's and the
/// character's faction stands to it below friendly. The original offers to
/// disable a mine only when it is hostile in this sense. Recovering a mine
/// has no such condition.
pub fn hostile(standing: &Standing<'_>, by: u8, trap: u8, book: &rules::RuleBook) -> bool {
    trap != by && standing.of(by, trap) < book.world.factions.friendly_at_least
}

/// Of the kits' rows in `traps` (the module's `traps.2da`), the row that is
/// laid first. A kit the layer can set comes before one it cannot: its
/// `setdc` is at most `reach`, the layer's best possible check
/// (`lay_reach`). A layer with no `reach` can set none. Then the kit with
/// the highest `setdc` comes first, and the later row wins a tie. When the
/// layer can set no kit, the deadliest is chosen all the same, and the lay
/// is refused or fails. A row whose `resref` is empty, such as a rock
/// fall, is not a kit.
pub fn best_kit(
    traps: &[TrapRow],
    rows: impl IntoIterator<Item = u8>,
    reach: Option<i16>,
) -> Option<u8> {
    rows.into_iter()
        .filter_map(|row| {
            let trap = traps.get(usize::from(row)).filter(|_| is_kit(traps, row))?;
            let settable = reach.is_some_and(|reach| i16::from(trap.set_dc) <= reach);
            Some((settable, trap.set_dc, row))
        })
        .max()
        .map(|(.., row)| row)
}

/// Whether `traps.2da` row `row` is a mine kit: it names one (`resref`).
fn is_kit(traps: &[TrapRow], row: u8) -> bool {
    traps
        .get(usize::from(row))
        .is_some_and(|trap| !trap.kit.is_empty())
}

/// Of the kits' rows in `traps`, the row a lay sets. Both games' mine menu
/// lists each kit the party carries, and the player lays the one they
/// choose, whether or not they can set it. So the kit the player picked
/// (`picked`, `Picks::mine`) is laid while the party carries one of its
/// row. With no pick, or once its kits are used up, the lay sets the best
/// kit (`best_kit`).
pub fn chosen_kit(
    traps: &[TrapRow],
    rows: impl IntoIterator<Item = u8> + Clone,
    reach: Option<i16>,
    picked: Option<u8>,
) -> Option<u8> {
    picked
        .filter(|picked| {
            is_kit(traps, *picked) && rows.clone().into_iter().any(|row| row == *picked)
        })
        .or_else(|| best_kit(traps, rows, reach))
}

/// TSL's mine on a lock (its exe's set-mine action and door and placeable
/// events): set never rolled (in combat too), it blasts the lock `BLAST_MS`
/// later; a blasted lock opens at once, and a blasted door swings open
/// `OPEN_AFTER_MS` after that. The blast itself hurts nothing and runs no
/// trap script.
pub const BLAST_MS: u64 = rules::traps::door_mines::BLAST_MS;
pub const OPEN_AFTER_MS: u64 = rules::traps::door_mines::OPEN_AFTER_MS;

/// Whether a mine may be set on `facts`' lock, `locked` now: a locked door
/// or placeable its data does not mark `NotBlastable` (both exes' menus
/// list mines only then; the blast reads neither again).
pub fn blastable(facts: &crate::module::ObjectData, locked: bool) -> bool {
    use crate::module::ObjectKind;
    matches!(facts.kind, ObjectKind::Door | ObjectKind::Placeable)
        && locked
        && !facts.toughness.not_blastable
}

/// A kit's blast strength against a lock, by its `traps.2da` row: TSL's
/// exe's table for rows 4 to 26 (`door_mines::STRENGTH`), none for the
/// rest.
pub fn blast_strength(row: u8) -> u8 {
    blast_strength_with_rules(row, &rules::DEFAULTS)
}

/// [`blast_strength`] reading a live [`rules::RuleBook`].
pub fn blast_strength_with_rules(row: u8, book: &rules::RuleBook) -> u8 {
    row.checked_sub(4)
        .and_then(|at| book.traps.door_mines.strength.get(usize::from(at)))
        .copied()
        .unwrap_or(0)
}

/// A blast on a lock: the sum (`door_mines::BLAST_BASE`, the setter's
/// Demolitions over `door_mines::DEMOLITIONS_DIVISOR` on a door, over
/// `door_mines::PLACEABLE_DIVISOR` on a placeable, rounded toward zero,
/// and the mine's strength) and whether it reaches the lock's open DC
/// (TSL's line 128535 shows a door's).
pub fn blasts(demolitions: i16, strength: u8, dc: u8, door: bool) -> (i16, bool) {
    blasts_with_rules(demolitions, strength, dc, door, &rules::DEFAULTS)
}

/// [`blasts`] reading a live [`rules::RuleBook`].
pub fn blasts_with_rules(
    demolitions: i16,
    strength: u8,
    dc: u8,
    door: bool,
    book: &rules::RuleBook,
) -> (i16, bool) {
    let door_mines = &book.traps.door_mines;
    let divisor = if door {
        door_mines.demolitions_divisor
    } else {
        door_mines.placeable_divisor
    };
    let sum = door_mines.blast_base + demolitions / divisor + i16::from(strength);
    (sum, sum >= i16::from(dc))
}

/// The kit a player sets on a lock with DC `dc` (a door's, `door`): the
/// weakest whose blast opens it, else the strongest (TSL's menu lists each
/// kit; the choice is the player's there).
pub fn lock_kit(
    demolitions: i16,
    dc: u8,
    door: bool,
    rows: impl IntoIterator<Item = u8>,
) -> Option<u8> {
    lock_kit_with_rules(demolitions, dc, door, rows, &rules::DEFAULTS)
}

/// [`lock_kit`] reading a live [`rules::RuleBook`].
pub fn lock_kit_with_rules(
    demolitions: i16,
    dc: u8,
    door: bool,
    rows: impl IntoIterator<Item = u8>,
    book: &rules::RuleBook,
) -> Option<u8> {
    let rows: Vec<u8> = rows.into_iter().collect();
    let key = |row: &u8| (blast_strength_with_rules(*row, book), *row);
    let opens = rows
        .iter()
        .filter(|row| {
            blasts_with_rules(
                demolitions,
                blast_strength_with_rules(**row, book),
                dc,
                door,
                book,
            )
            .1
        })
        .min_by_key(|row| key(row));
    opens
        .or_else(|| rows.iter().max_by_key(|row| key(row)))
        .copied()
}

/// How far a bolt's box reaches across a mine's middle, each way along
/// the floor, and how high above it (metres): `shot_box`.
pub const SHOT_RADIUS_M: f32 = rules::traps::shooting::RADIUS_M;
pub const SHOT_HEIGHT_M: f32 = rules::traps::shooting::HEIGHT_M;

pub use sim_world::{
    trap_centre as centre, trap_shootable as shootable, trap_shot_box as shot_box,
    trap_shot_box_with_rules as shot_box_with_rules,
};

/// The template a mine of `row` laid in play is made from.
pub fn laid_template(row: u8) -> String {
    format!("{LAID_PREFIX}{row}")
}

/// The facts of a mine of `template` (`laid_template`) laid in play or
/// spawned by a script: its row's trap script and trap (detectable,
/// disarmable, one shot), no outline (`LAID_HALF_M`).
pub fn laid_facts(module: &crate::module::ModuleData, template: &str) -> Option<ObjectData> {
    use crate::module::ObjectKind;
    let row = laid_row(template)?;
    let facts = module.traps.get(usize::from(row))?;
    Some(ObjectData {
        kind: ObjectKind::Trigger,
        scripts: vec![(
            crate::script::Hook::TrapTriggered
                .label(crate::script::Holder::Object(ObjectKind::Trigger))?
                .into(),
            facts.script.clone(),
        )],
        trap: Some(Trap {
            row,
            detectable: true,
            disarmable: true,
            one_shot: true,
            ..Trap::default()
        }),
        ..ObjectData::unknown(template, [0.0; 3], 0.0)
    })
}

/// The row of a laid mine's template.
pub fn laid_row(template: &str) -> Option<u8> {
    template.strip_prefix(LAID_PREFIX)?.parse().ok()
}

/// KOTOR's own animations for a skill's use on a mine (its disarm,
/// recover and set actions; no script constant names them), drawn as the
/// body's `disablemine` (`DISARM_MS`, as long as the use) and `setmine`
/// (`LAY_MS`).
pub mod animations {
    pub const DISARM: u16 = 10132;
    pub const RECOVER: u16 = 10141;
    pub const SET: u16 = 10140;
}

/// A trap's middle on `level`'s floor (metres): `centre`, lifted onto the
/// walkable mesh and solid floor geometry when a placed trigger's outline
/// sits slightly beneath it so its `shot_box` never hides under collision.
pub fn floor_middle(level: &crate::Level, geometry: &[[f32; 3]], position: [f32; 3]) -> [f32; 3] {
    let mut middle = centre(geometry, position);
    if let Some(floor) = level.nav().and_then(|nav| nav.height(middle, 1.0, 1.0)) {
        middle[2] = middle[2].fmax(floor);
    }
    let top = [middle[0], middle[1], middle[2] + 1.0].map(|m| m / collision::UNIT);
    let bottom = [middle[0], middle[1], middle[2] - 1.0].map(|m| m / collision::UNIT);
    let solid = level.with(None, |world| {
        collision::CollisionWorld::trace(
            world,
            top,
            bottom,
            &collision::Extents::POINT,
            collision::Contents::SOLID,
        )
    });
    if solid.fraction < 1.0 && !solid.start_solid {
        middle[2] = middle[2].fmax(solid.end[2] * collision::UNIT);
    }
    middle
}
