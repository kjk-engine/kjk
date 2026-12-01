//! Traps and mines (`docs/COMBAT.md`): KOTOR's
//! rules for finding, disarming, recovering and laying them, and what a
//! trap is (`Trap`, a `traps.2da` row's `TrapRow`). Pure: the authority
//! applies them (`world::traps`).

use crate::module::ObjectData;
use rules::interaction::checks;
use rules::traps::detect;
use rules::traps::disarm;
use rules::traps::door_mines;
use rules::traps::lay;
use rules::traps::recover;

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

/// Whether the party carries a trap kit, as every seat sees the party's
/// items (`Snapshot::goods`). `catalog` is the module's.
pub fn party_has_kit(goods: &crate::inventory::Goods, catalog: &crate::inventory::Catalog) -> bool {
    party_kits(goods, catalog) > 0
}

/// How many trap kits the party carries, counting each kit in a stack.
/// Kits a member has equipped are not counted, as `world::traps::kits`
/// leaves them out. `catalog` is the module's.
pub fn party_kits(goods: &crate::inventory::Goods, catalog: &crate::inventory::Catalog) -> u32 {
    goods
        .carried(crate::inventory::PARTY)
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
/// the best of the kits it carries (`best_kit`), the first in id order of
/// that row, as the lay picks it. `catalog` is the module's.
pub fn laid_kit(
    goods: &crate::inventory::Goods,
    catalog: &crate::inventory::Catalog,
) -> Option<LaidKit> {
    let kits: Vec<(&crate::inventory::Item, u8)> = goods
        .carried(crate::inventory::PARTY)
        .filter_map(|(_, item)| Some((item, goods.facts(catalog, &item.template)?.trap?)))
        .collect();
    let row = best_kit(kits.iter().map(|(_, row)| *row))?;
    let of_row = || kits.iter().filter(move |(_, at)| *at == row);
    let template = of_row().next()?.0.template.clone();
    let left = of_row().map(|(item, _)| u32::from(item.stack)).sum();
    Some(LaidKit {
        template,
        row,
        left,
    })
}

/// A `traps.2da` row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrapRow {
    pub label: String,
    /// `trapscript`: what springing it runs where the trap names none.
    pub script: String,
    /// `setdc`, `detectdcmod`, `disarmdcmod`.
    pub set_dc: u8,
    pub detect_mod: u8,
    pub disarm_mod: u8,
    /// `trapname` (a strref).
    pub name: u32,
    /// `resref`: the kit recovering it gives (empty for none).
    pub kit: String,
    /// `model` and `explosionsound`, lowercase.
    pub model: String,
    pub sound: String,
}

/// A trap's facts: its `traps.2da` row and its template's trap fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Trap {
    pub row: u8,
    pub detectable: bool,
    pub disarmable: bool,
    /// KOTOR's "flagged" trap: seen by every creature without a roll (no
    /// K1 template sets it; scripts and later games may).
    pub flagged: bool,
    pub one_shot: bool,
    pub detect_dc: u8,
    pub disarm_dc: u8,
    /// `KeyName`, lowercase; empty for none.
    pub key: String,
    pub auto_remove_key: bool,
}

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
    awareness + i16::from(d10) + detect::BASE - if running { detect::RUNNING } else { 0 }
        >= i16::from(dc)
}

/// The sum of a check: the die rolled (in combat), else `checks::TAKEN`.
fn sum(total: i16, roll: Option<u8>) -> i16 {
    i16::from(roll.unwrap_or(checks::TAKEN)) + total
}

/// Disarming: a trap the party made yields; else the sum against the DC
/// (0 counts as 1), never past `HOPELESS_DC`; short by more than
/// `disarm::SPRINGS_SHORT_BY`, it springs.
pub fn disarm(total: i16, roll: Option<u8>, dc: u8, own: bool) -> Outcome {
    if own {
        return Outcome::Done;
    }
    let (got, dc) = (sum(total, roll), i16::from(dc.max(1)));
    if dc <= HOPELESS_DC && got >= dc {
        Outcome::Done
    } else if got < dc - disarm::SPRINGS_SHORT_BY {
        Outcome::Sprung
    } else {
        Outcome::Failed
    }
}

/// Recovering: as disarming against `recover::HARDER` more; short by more
/// than `recover::SPRINGS_SHORT_BY`, it springs.
pub fn recover(total: i16, roll: Option<u8>, dc: u8, own: bool) -> Outcome {
    if own {
        return Outcome::Done;
    }
    let (got, dc) = (
        sum(total, roll),
        i16::from(dc.max(1)) + i16::from(recover::HARDER),
    );
    if got >= dc {
        Outcome::Done
    } else if got < dc - recover::SPRINGS_SHORT_BY {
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
    let got = sum(total, roll)
        + if base_ranks >= lay::RANKS_FOR_BONUS {
            lay::RANKS_BONUS
        } else {
            0
        };
    let set = i16::from(row.set_dc);
    let laid = got >= set || (roll.is_some() && got < set - lay::LAYS_ANYWAY_SHORT_BY);
    let dc = |modifier: u8| (i16::from(modifier) + got).clamp(0, 255) as u8;
    (
        got,
        laid.then(|| Laid {
            detect_dc: dc(row.detect_mod),
            disarm_dc: dc(row.disarm_mod),
        }),
    )
}

/// Whether a creature walking in springs a trap: hostile (`standing`
/// toward its creator, else its faction, `HOSTILE_AT_MOST` or less), not
/// of its faction, not immune to traps.
pub fn springs(standing: u8, same_faction: bool, immune: bool) -> bool {
    standing <= rules::world::factions::HOSTILE_AT_MOST && !same_faction && !immune
}

/// Of kits' `traps.2da` rows, the one laid first: the deadliest tier (a
/// row's tier is its place in its type's three), then the later row. The
/// rock falls (12, 13) have no kit.
pub fn best_kit(rows: impl IntoIterator<Item = u8>) -> Option<u8> {
    rows.into_iter()
        .filter(|row| *row < 12)
        .max_by_key(|row| (row % 3, *row))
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
    row.checked_sub(4)
        .and_then(|at| door_mines::STRENGTH.get(usize::from(at)))
        .copied()
        .unwrap_or(0)
}

/// A blast on a lock: the sum (`door_mines::BLAST_BASE`, the setter's
/// Demolitions over `door_mines::DEMOLITIONS_DIVISOR` on a door, over
/// `door_mines::PLACEABLE_DIVISOR` on a placeable, rounded toward zero,
/// and the mine's strength) and whether it reaches the lock's open DC
/// (TSL's line 128535 shows a door's).
pub fn blasts(demolitions: i16, strength: u8, dc: u8, door: bool) -> (i16, bool) {
    let divisor = if door {
        door_mines::DEMOLITIONS_DIVISOR
    } else {
        door_mines::PLACEABLE_DIVISOR
    };
    let sum = door_mines::BLAST_BASE + demolitions / divisor + i16::from(strength);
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
    let rows: Vec<u8> = rows.into_iter().collect();
    let key = |row: &u8| (blast_strength(*row), *row);
    let opens = rows
        .iter()
        .filter(|row| blasts(demolitions, blast_strength(**row), dc, door).1)
        .min_by_key(|row| key(row));
    opens
        .or_else(|| rows.iter().max_by_key(|row| key(row)))
        .copied()
}

/// How far a bolt's box reaches across a mine's middle, each way along
/// the floor, and how high above it (metres): `shot_box`.
pub const SHOT_RADIUS_M: f32 = rules::traps::shooting::RADIUS_M;
pub const SHOT_HEIGHT_M: f32 = rules::traps::shooting::HEIGHT_M;

/// Whether a player's blaster bolt sets off a mine (`world::traps::shot`).
/// `bits` are the mine's snapshot bits (`snapshot::trap`). The party must
/// have found the mine, and it must not be disabled. A mine set on a lock
/// (`on_lock`) blasts by itself and is left alone. The mine's row (`row`)
/// must be a kit's, which leaves out K1's rock falls. The mine's own
/// `OnTrapTriggered` script (`own_script`) must be empty or its row's
/// standard script, compared by name, so a story mine is left alone.
pub fn shootable(bits: u8, on_lock: bool, own_script: Option<&str>, row: Option<&TrapRow>) -> bool {
    use crate::snapshot::trap;
    let Some(row) = row.filter(|row| !row.kit.is_empty() && !row.script.is_empty()) else {
        return false;
    };
    let standard = own_script.is_none_or(|script| {
        script.is_empty() || script == "default" || script.eq_ignore_ascii_case(&row.script)
    });
    bits & trap::PARTY_SEES != 0 && bits & trap::DISABLED == 0 && !on_lock && standard
}

/// The box a bolt meets of a mine whose middle is `middle` (metres): its
/// lowest and its highest corner. It reaches `SHOT_RADIUS_M` each way
/// across the floor and `SHOT_HEIGHT_M` up.
pub fn shot_box(middle: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let [x, y, z] = middle;
    let (half, height) = (SHOT_RADIUS_M, SHOT_HEIGHT_M);
    ([x - half, y - half, z], [x + half, y + half, z + height])
}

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

/// A trap's middle (metres): its outline's mean, relative to `position`;
/// `position` for one without an outline (a laid mine).
pub fn centre(geometry: &[[f32; 3]], position: [f32; 3]) -> [f32; 3] {
    if geometry.is_empty() {
        return position;
    }
    let n = geometry.len() as f32;
    let mut sum = [0.0f32; 3];
    for point in geometry {
        for (total, value) in sum.iter_mut().zip(point) {
            *total += value;
        }
    }
    std::array::from_fn(|axis| position[axis] + sum[axis] / n)
}

/// A trap's middle on `level`'s floor (metres): `centre`, lifted onto the
/// walkable mesh when a placed trigger's outline sits slightly beneath it so
/// its `shot_box` never hides under the floor's collision.
pub fn floor_middle(level: &crate::Level, geometry: &[[f32; 3]], position: [f32; 3]) -> [f32; 3] {
    let mut middle = centre(geometry, position);
    if let Some(floor) = level.nav().and_then(|nav| nav.height(middle, 1.0, 1.0)) {
        middle[2] = middle[2].max(floor);
    }
    middle
}
