//! KOTOR II's enemy scaling (`rules::encounters::balance`, which says the
//! whole rule): a creature whose template names a scaling set
//! (`ObjectData::multiplier_set`, a row of `autobalance.2da`) grows with
//! the main character's level as the scripts keep it (`State::pc_level`).
//!
//! Its sheet is scaled once, as it first stands in the world and before its
//! spawn script runs (`scaled`: TSL's executable does it there too), and is
//! its own from then on (`Change::Sheet`). The dice of its weapon hits are
//! multiplied as each lands (`damage_times`, `world::harm`), whatever it
//! hits with: a held weapon, a beast's strike or its fists. The same hits
//! count at the scaled creatures' own pace (`cadence`). A party member is
//! never scaled.

use super::{Sheet, Weapon};

/// A scaling set: `autobalance.2da`'s `vpmult`, `tohitmult`, `armormult`,
/// `damagemult`, `savemult` and `levelmult` of one row.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Balance {
    pub vitality: f32,
    pub to_hit: f32,
    pub armor: f32,
    pub damage: f32,
    pub save: f32,
    pub level: f32,
}

/// `levels` times a set's multiplier, rounded toward 0 as the executable's
/// conversion does.
fn share(levels: i32, by: f32) -> i32 {
    (levels as f32 * by) as i32
}

/// `value` plus `more`, kept within what the sheet's field holds.
fn grown<T: TryFrom<i32> + Into<i32> + Copy>(value: T, more: i32, (least, most): (T, T)) -> T {
    let sum = value.into().saturating_add(more);
    T::try_from(sum.clamp(least.into(), most.into())).unwrap_or(value)
}

impl Balance {
    /// The columns in a row's order, for the tables' digest.
    pub(crate) fn columns(&self) -> [f32; 6] {
        [
            self.vitality,
            self.to_hit,
            self.armor,
            self.damage,
            self.save,
            self.level,
        ]
    }

    /// `sheet` as this set scales it for a main character of `pc_level`
    /// (0: no script has told it yet).
    pub fn scaled(&self, sheet: Sheet, pc_level: i32) -> Sheet {
        self.scaled_with_rules(sheet, pc_level, &rules::DEFAULTS)
    }

    /// [`Self::scaled`] reading a live [`rules::RuleBook`].
    pub fn scaled_with_rules(
        &self,
        mut sheet: Sheet,
        pc_level: i32,
        book: &rules::RuleBook,
    ) -> Sheet {
        let balance = &book.encounters.balance;
        let told = if pc_level > 0 {
            pc_level
        } else {
            balance.unset_level
        };
        let times = 1 + share((pc_level - balance.vitality_from).max(0), self.vitality);
        let most = i32::from(sheet.max_hp).saturating_mul(times);
        sheet.max_hp = most.clamp(1, i32::from(u16::MAX)) as u16;
        sheet.bab = grown(sheet.bab, share(told, self.to_hit), (u8::MIN, u8::MAX));
        sheet.defence = grown(sheet.defence, share(told, self.armor), (i8::MIN, i8::MAX));
        for save in &mut sheet.saves {
            *save = grown(*save, share(told, self.save), (i8::MIN, i8::MAX));
        }
        let level = i32::from(sheet.level) + share(told, self.level) - balance.level_less;
        let level = if level < 0 {
            balance.least_level
        } else {
            level
        };
        sheet.level = level.clamp(0, i32::from(u8::MAX)) as u8;
        sheet
    }

    /// How many times over the dice of a weapon hit count for a main
    /// character of `pc_level`.
    pub fn damage_times(&self, pc_level: i32) -> u8 {
        self.damage_times_with_rules(pc_level, &rules::DEFAULTS)
    }

    /// [`Self::damage_times`] reading a live [`rules::RuleBook`].
    pub fn damage_times_with_rules(&self, pc_level: i32, book: &rules::RuleBook) -> u8 {
        let times = 1 + share(
            (pc_level - book.encounters.balance.damage_from).max(0),
            self.damage,
        );
        times.clamp(1, i32::from(u8::MAX)) as u8
    }

    /// `weapon` as a scaled creature hits with it: its own dice so many
    /// times over (`damage_times`), its bonus dice and bonuses as they were.
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    pub fn weapon(&self, weapon: Weapon, pc_level: i32) -> Weapon {
        self.weapon_with_rules(weapon, pc_level, &rules::DEFAULTS)
    }

    /// [`Self::weapon`] reading a live [`rules::RuleBook`].
    pub fn weapon_with_rules(
        &self,
        mut weapon: Weapon,
        pc_level: i32,
        book: &rules::RuleBook,
    ) -> Weapon {
        weapon.dice = weapon
            .dice
            .saturating_mul(self.damage_times_with_rules(pc_level, book));
        weapon
    }
}

/// The cadence a scaled creature's weapon hit counts at (ms): its own,
/// shortened so that the creature's round of attacks deals `balance::PACE`
/// rounds' worth of damage where every other attacker's deals
/// `damage::PACE` (`damage::pace` reads the cadence).
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn cadence(cadence_ms: u32) -> u32 {
    cadence_with_rules(cadence_ms, &rules::DEFAULTS)
}

/// [`cadence`] reading a live [`rules::RuleBook`].
pub fn cadence_with_rules(cadence_ms: u32, book: &rules::RuleBook) -> u32 {
    let paced = u64::from(cadence_ms) * book.encounters.balance.pace as u64
        / book.combat.damage.pace as u64;
    u32::try_from(paced).unwrap_or(u32::MAX)
}
