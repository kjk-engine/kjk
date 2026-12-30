//! KOTOR's consumables data types (`Carried`, `Shelf`, `Use`, `Stim`, `Course`,
//! `Poisoned`, `Shielded`, `Stimmed`, `Pack`, `Readied`) and pure lookup helpers.

use sim_core::SimId;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::combat::sheet::{Ability, DAMAGE_TYPES, Sheet, races, skills};

/// How many kinds a character carries (one per [`Shelf`]).
pub const KINDS: usize = Shelf::ALL.len();
pub const SHIELD_MS: u64 = rules::items::shields::MS;
pub const STIM_MS: u64 = rules::items::stims::MS;
pub const SQUAD_REACH: f32 = rules::items::squad_stim::REACH_M / collision::UNIT;
pub const USE_MS: u64 = rules::items::using::USE_MS;

/// The clips a use plays on its user (`animations.2da` rows).
pub mod clips {
    pub const INJECT: u16 = 112;
    pub const ACTIVATE: u16 = 115;
}

/// What a stim does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stim {
    Ability(u8, u8),
    Battle { bonus: u8, vitality: u8 },
}

/// What using an item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Grenade,
    Heal {
        points: u8,
        per_rank: u8,
        droid: bool,
    },
    Antidote,
    Squad {
        points: u8,
    },
    Shield {
        points: u16,
        types: u16,
    },
    Stim(Stim),
    Launcher,
    Activated,
}

/// The keys items are used by, each with the kinds it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shelf {
    Medpac,
    Stim,
    Shield,
    Grenade,
    Launcher,
}

impl Shelf {
    pub const ALL: [Shelf; 5] = [
        Shelf::Medpac,
        Shelf::Stim,
        Shelf::Shield,
        Shelf::Grenade,
        Shelf::Launcher,
    ];

    #[inline]
    pub fn button(self) -> u16 {
        use crate::input::buttons;
        match self {
            Shelf::Medpac => buttons::MEDPAC,
            Shelf::Stim => buttons::STIM,
            Shelf::Shield => buttons::SHIELD,
            Shelf::Grenade => buttons::GRENADE,
            Shelf::Launcher => 0,
        }
    }

    #[inline]
    pub fn holds(self) -> u16 {
        match self {
            Shelf::Launcher => crate::input::holds::LAUNCHER,
            _ => 0,
        }
    }
}

impl Use {
    #[inline]
    pub fn thrown(self) -> bool {
        matches!(self, Use::Grenade | Use::Launcher)
    }

    #[inline]
    pub fn shelf(self) -> Shelf {
        match self {
            Use::Grenade => Shelf::Grenade,
            Use::Launcher => Shelf::Launcher,
            Use::Heal { .. } | Use::Antidote | Use::Squad { .. } => Shelf::Medpac,
            Use::Shield { .. } | Use::Activated => Shelf::Shield,
            Use::Stim(_) => Shelf::Stim,
        }
    }

    #[inline]
    pub fn clip(self) -> u16 {
        match self {
            Use::Shield { .. } | Use::Activated => clips::ACTIVATE,
            _ => clips::INJECT,
        }
    }

    #[inline]
    pub fn button(self) -> u16 {
        self.shelf().button()
    }
}

pub fn use_of(row: u16) -> Option<Use> {
    use_of_with_rules(row, &rules::DEFAULTS)
}

#[inline]
pub fn use_of_with_rules(row: u16, book: &rules::RuleBook) -> Option<Use> {
    use crate::combat::sheet::damage_types as t;
    const ELECTRICAL: u16 = 128;
    const COLD: u16 = 32;
    const FIRE: u16 = 256;
    let physical = t::BLUDGEONING | t::PIERCING | t::SLASHING;
    let shield = |points: u16, types: u16| Use::Shield { points, types };
    let heal = |points, per_rank, droid| Use::Heal {
        points,
        per_rank,
        droid,
    };
    let adrenal = |ability: Ability, amount| Use::Stim(Stim::Ability(ability as u8, amount));
    let battle = |bonus, vitality| Use::Stim(Stim::Battle { bonus, vitality });
    if crate::combat::grenades::needs_launcher(row) {
        return Some(Use::Launcher);
    }
    if crate::combat::grenades::is_grenade_with_rules(row, book) {
        return Some(Use::Grenade);
    }
    use crate::combat::spells::*;
    let medpacs = &book.items.medpacs;
    let repair_kits = &book.items.repair_kits;
    let shields = &book.items.shields;
    let squad_stim = &book.items.squad_stim;
    let stims = &book.items.stims;
    let hazard = t::ENERGY | t::SONIC | COLD | FIRE | ELECTRICAL;
    Some(match row {
        ITEM_ABILITY_MED_PACK => heal(medpacs.points[0], medpacs.per_rank[0], false),
        ITEM_ABILITY_ADVANCED_MED_PACK => heal(medpacs.points[1], medpacs.per_rank[1], false),
        ITEM_ABILITY_LIFE_SUPPORT_KIT => heal(medpacs.points[2], medpacs.per_rank[2], false),
        ITEM_ABILITY_REMOVE_POISON => Use::Antidote,
        ITEM_ABILITY_DROID_REPAIR_KIT => heal(repair_kits.points[0], repair_kits.per_rank[0], true),
        ITEM_ABILITY_DROID_REPAIR_KIT_ADV => {
            heal(repair_kits.points[1], repair_kits.per_rank[1], true)
        }
        ITEM_ABILITY_DROID_CONSTRUCTION_KIT => {
            heal(repair_kits.points[2], repair_kits.per_rank[2], true)
        }
        ITEM_ABILITY_RECOVERY_STIM => Use::Squad {
            points: squad_stim.points,
        },
        ITEM_ABILITY_ADRENAL_SHOT_STRENGTH => adrenal(Ability::Strength, stims.adrenal),
        ITEM_ABILITY_ADRENAL_SHOT_ALACRITY => adrenal(Ability::Dexterity, stims.adrenal),
        ITEM_ABILITY_ADRENAL_SHOT_STAMINA => adrenal(Ability::Constitution, stims.adrenal),
        ITEM_ABILITY_HYPER_ADRENAL_SHOT_STRENGTH => adrenal(Ability::Strength, stims.hyper_adrenal),
        ITEM_ABILITY_HYPER_ADRENAL_SHOT_ALACRITY => {
            adrenal(Ability::Dexterity, stims.hyper_adrenal)
        }
        ITEM_ABILITY_HYPER_ADRENAL_SHOT_STAMINA => {
            adrenal(Ability::Constitution, stims.hyper_adrenal)
        }
        ITEM_ABILITY_COMBAT_SHOT_1 => battle(stims.battle_bonus[0], stims.battle_vitality[0]),
        ITEM_ABILITY_COMBAT_SHOT_2 => battle(stims.battle_bonus[1], stims.battle_vitality[1]),
        ITEM_ABILITY_COMBAT_SHOT_3 => battle(stims.battle_bonus[2], stims.battle_vitality[2]),
        ITEM_ABILITY_ENERGY_SHIELD => shield(shields.energy, t::ENERGY | ELECTRICAL),
        ITEM_ABILITY_SITH_ENERGY_SHIELD => shield(shields.sith, t::ENERGY | t::SONIC | ELECTRICAL),
        ITEM_ABILITY_ARKANIAN_ENERGY_SHIELD => shield(shields.arkanian, hazard),
        ITEM_ABILITY_ECHANI_SHIELD => shield(shields.echani, t::ENERGY | t::SONIC | ELECTRICAL),
        ITEM_ABILITY_MANDLORIAN_MELEE_SHIELD => shield(shields.mandalorian_melee, physical),
        ITEM_ABILITY_MANDLORIAN_POWER_SHIELD => {
            shield(shields.mandalorian_power, t::ENERGY | physical | ELECTRICAL)
        }
        ITEM_ABILITY_ECHANI_DUELING_SHIELD => {
            shield(shields.echani_dueling, t::ENERGY | ELECTRICAL)
        }
        ITEM_ABILITY_YUSANIS_DUELING_SHIELD => shield(shields.yusanis, t::ENERGY | ELECTRICAL),
        ITEM_ABILITY_VERPINE_ENERGY_SHIELD => shield(shields.verpine, hazard),
        DROID_ITEM_ENERGY_SHIELD_1 => shield(shields.droid_energy[0], t::ENERGY | ELECTRICAL),
        DROID_ITEM_ENERGY_SHIELD_2 => shield(shields.droid_energy[1], t::ENERGY | ELECTRICAL),
        DROID_ITEM_ENERGY_SHIELD_3 => shield(shields.droid_energy[2], t::ENERGY | ELECTRICAL),
        DROID_ITEM_HAZARD_SHIELD_1 => shield(shields.droid_hazard[0], hazard),
        DROID_ITEM_HAZARD_SHIELD_2 => shield(shields.droid_hazard[1], hazard),
        DROID_ITEM_HAZARD_SHIELD_3 => shield(shields.droid_hazard[2], hazard),
        ITEM_ABILITY_HEAT_SHIELD => shield(shields.heat, t::ENERGY | t::ION | FIRE),
        ITEM_ABILITY_DREXL_SHIELD => shield(shields.drexl, (1 << DAMAGE_TYPES) - 1),
        _ => return None,
    })
}

#[inline]
pub fn impact_ms() -> u64 {
    rules::DEFAULTS.items.using.impact_ms
}

#[inline]
pub fn injected(row: u16, book: &rules::RuleBook) -> bool {
    use_of_with_rules(row, book).is_some_and(|kind| !kind.thrown() && kind.clip() == clips::INJECT)
}

#[inline]
pub fn lands_at(pack: &Pack) -> Option<u64> {
    lands_at_with_rules(pack, &rules::DEFAULTS)
}

#[inline]
pub fn lands_at_with_rules(pack: &Pack, book: &rules::RuleBook) -> Option<u64> {
    let (row, until) = pack.using?;
    Some(if injected(row, book) && pack.last.0 == row {
        pack.last.1 + book.items.using.impact_ms
    } else {
        until
    })
}

#[inline]
pub fn heal_ms(rank: u8) -> u64 {
    heal_ms_with_rules(rank, &rules::DEFAULTS)
}

#[inline]
pub fn heal_ms_with_rules(rank: u8, book: &rules::RuleBook) -> u64 {
    let using = &book.items.using;
    using
        .heal_ms
        .saturating_sub(using.per_rank_ms * u64::from(rank))
        .max(using.least_ms)
}

pub fn healing(sheet: &Sheet, points: u8, per_rank: u8, droid: bool) -> i32 {
    let (ability, skill) = if droid {
        (Ability::Intelligence, skills::REPAIR)
    } else {
        (Ability::Wisdom, skills::TREAT_INJURY)
    };
    let ability_mod = sheet.modifier(ability);
    let gear_skill = i32::from(sheet.gear.skills.get(skill).copied().unwrap_or(0));
    let skill_total = (sheet.skill(skill) + gear_skill + ability_mod).max(0);
    (i32::from(points) + ability_mod + i32::from(per_rank) * skill_total).max(1)
}

/// An item kind a character carries: its `spells.2da` row and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Carried {
    pub row: u16,
    pub count: u8,
}

impl Carried {
    pub const BLANK: Carried = Carried { row: 0, count: 0 };

    #[inline]
    pub fn kind(self) -> Use {
        use_of(self.row).unwrap_or(Use::Activated)
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u16(self.row);
        out.u8(self.count);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Carried, DecodeError> {
        Ok(Carried {
            row: input.u16()?,
            count: input.u8()?,
        })
    }
}

/// A poison's course, a `poison.2da` row's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Course {
    pub points: u8,
    pub drains: [u8; 6],
    pub every_ms: u32,
    pub for_ms: u32,
    pub dc: u8,
}

impl Course {
    pub fn encode(&self, out: &mut Writer) {
        out.u8(self.points);
        out.bytes(&self.drains);
        out.u32(self.every_ms);
        out.u32(self.for_ms);
        out.u8(self.dc);
    }
}

/// `points` drained of `ability` alone.
#[inline]
pub fn drain(ability: Ability, points: u8) -> [u8; 6] {
    let mut drained = [0; 6];
    drained[ability as usize] = points;
    drained
}

/// A poison running on a fighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Poisoned {
    pub by: SimId,
    pub course: Course,
    pub next: u64,
    pub until: u64,
    pub link: Option<u32>,
}

impl Poisoned {
    pub const BLANK: Poisoned = Poisoned {
        by: SimId(0),
        course: Course {
            points: 0,
            drains: [0; 6],
            every_ms: 0,
            for_ms: 0,
            dc: 0,
        },
        next: 0,
        until: 0,
        link: None,
    };

    #[inline]
    pub fn new(by: SimId, course: Course, now: u64, link: Option<u32>) -> Poisoned {
        Poisoned {
            by,
            course,
            next: now,
            until: now + u64::from(course.for_ms),
            link,
        }
    }

    #[inline]
    fn first(&self) -> bool {
        self.next + u64::from(self.course.for_ms) == self.until
    }
}

/// A shield up on a fighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shielded {
    pub row: u16,
    pub types: u16,
    pub left: u16,
    pub until: u64,
    pub id: u32,
    pub vulnerable: u16,
    pub resist: u16,
    pub endless: bool,
}

/// The id of a shield that is no script effect.
pub const NO_EFFECT: u32 = u32::MAX;

impl Shielded {
    #[inline]
    pub fn item(row: u16, types: u16, points: u16, until: u64) -> Shielded {
        Shielded {
            row,
            types,
            left: points,
            until,
            id: NO_EFFECT,
            vulnerable: 0,
            resist: u16::MAX,
            endless: false,
        }
    }

    #[inline]
    pub fn spent(&self) -> bool {
        self.left == 0 && !self.endless
    }

    #[inline]
    pub fn drain(&mut self, points: u16) {
        if !self.endless {
            self.left = self.left.saturating_sub(points);
        }
    }
}

/// A stim running: its row, and until when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stimmed {
    pub row: u16,
    pub until: u64,
}

/// A grenade readied by a seat's player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Readied {
    #[default]
    Off,
    On,
    Stowing,
}

impl Readied {
    #[inline]
    pub fn code(self) -> u8 {
        match self {
            Readied::Off => 0,
            Readied::On => 1,
            Readied::Stowing => 2,
        }
    }

    #[inline]
    pub fn of(code: u8) -> Option<Readied> {
        [Readied::Off, Readied::On, Readied::Stowing]
            .get(usize::from(code))
            .copied()
    }
}

/// What a character has used of what it carries and what still runs on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pack {
    pub used: [u8; KINDS],
    pub last: (u16, u64),
    pub charging_from: Option<u64>,
    pub charge_off: bool,
    pub using: Option<(u16, u64)>,
    pub shield: Option<Shielded>,
    pub stim: Option<Stimmed>,
    pub poison: Option<Poisoned>,
    pub drained: ([u8; 6], u64),
    pub held: u16,
    pub vitality: i32,
    pub queued: Option<u16>,
    pub ordered: bool,
    pub readied: Readied,
    pub redraw: bool,
    pub landed: bool,
}

impl Pack {
    #[inline]
    pub fn busy(&self) -> bool {
        self.using.is_some()
    }

    #[inline]
    pub fn drained(&self, now: u64) -> [u8; 6] {
        if self.drained.1 > now {
            self.drained.0
        } else {
            [0; 6]
        }
    }

    #[inline]
    pub fn afflicted(&self, now: u64) -> bool {
        self.poison.is_some() || self.drained(now).iter().any(|points| *points > 0)
    }

    pub fn next(
        &self,
        items: &[Option<Carried>; KINDS],
        fits: impl Fn(Use) -> bool,
    ) -> Option<(usize, Carried)> {
        items.iter().enumerate().find_map(|(at, carried)| {
            carried
                .filter(|carried| self.used[at] < carried.count)
                .filter(|carried| fits(carried.kind()))
                .map(|carried| (at, carried))
        })
    }

    pub fn keyed(&self, sheet: &Sheet, shelf: Shelf, now: u64) -> Option<(usize, Carried)> {
        if shelf == Shelf::Launcher && !sheet.gear.has(super::gear::traits::WRIST_LAUNCHER) {
            return None;
        }
        let items = &sheet.items;
        let droid = sheet.race == races::DROID;
        let of_shelf = |u: Use| u.shelf() == shelf;
        sheet
            .picks
            .item(shelf)
            .and_then(|row| self.left_of(items, row))
            .filter(|(_, carried)| of_shelf(carried.kind()))
            .or_else(|| match shelf {
                Shelf::Medpac => self
                    .next(items, |u| u == Use::Antidote)
                    .filter(|_| self.afflicted(now))
                    .or_else(|| {
                        self.next(
                            items,
                            |u| matches!(u, Use::Heal { droid: kit, .. } if kit == droid),
                        )
                    })
                    .or_else(|| self.next(items, |u| matches!(u, Use::Squad { .. }))),
                _ => self.next(items, of_shelf),
            })
    }

    pub fn throwing(&self, sheet: &Sheet, now: u64) -> Option<u16> {
        let thrown = |row: &u16| use_of(*row).is_some_and(Use::thrown);
        self.queued.filter(thrown).or_else(|| {
            self.charging_from?;
            let (_, carried) = self.keyed(sheet, Shelf::Grenade, now)?;
            Some(carried.row)
        })
    }

    pub fn not_yet_taken(&self, sheet: &Sheet, row: u16, now: u64) -> u8 {
        let used = sheet
            .items
            .iter()
            .zip(self.used)
            .filter(|(carried, _)| carried.is_some_and(|carried| carried.row == row))
            .map(|(_, used)| used)
            .fold(0, u8::saturating_add);
        used.saturating_add(u8::from(self.throwing(sheet, now) == Some(row)))
    }

    pub fn left_of(&self, items: &[Option<Carried>; KINDS], row: u16) -> Option<(usize, Carried)> {
        items.iter().enumerate().find_map(|(at, carried)| {
            carried
                .filter(|carried| carried.row == row && self.used[at] < carried.count)
                .map(|carried| (at, carried))
        })
    }

    #[inline]
    pub fn spend(&mut self, at: usize, row: u16, now: u64) {
        self.used[at] = self.used[at].saturating_add(1);
        self.last = (row, now);
    }

    pub fn doses(&mut self, now: u64) -> Vec<(u8, SimId)> {
        let mut due = Vec::new();
        while let Some(poison) = self
            .poison
            .as_mut()
            .filter(|poison| poison.next <= now && (poison.next < poison.until || poison.first()))
        {
            let (course, by, at, until) = (poison.course, poison.by, poison.next, poison.until);
            poison.next += u64::from(course.every_ms.max(1));
            if course.points > 0 {
                due.push((course.points, by));
            }
            if course.drains.iter().any(|points| *points > 0) {
                let mut drained = self.drained(at);
                for (lost, more) in drained.iter_mut().zip(course.drains) {
                    *lost = lost.saturating_add(more);
                }
                self.drained = (drained, until);
            }
        }
        if self.poison.is_some_and(|poison| poison.until <= now) {
            self.poison = None;
        }
        due
    }

    #[inline]
    pub fn hold(&mut self, held: u16) {
        use crate::input::buttons;
        self.held = held & (buttons::MEDPAC | buttons::SHIELD | buttons::STIM);
    }

    #[inline]
    pub fn soak(&mut self, damage: i32) -> i32 {
        let taken = damage.clamp(0, self.vitality.max(0));
        self.vitality -= taken;
        taken
    }

    #[inline]
    pub fn stim(&self) -> Option<Stim> {
        match use_of(self.stim?.row)? {
            Use::Stim(stim) => Some(stim),
            _ => None,
        }
    }
}

/// Applies drained abilities and active stims from `pack` onto `sheet` at `now`
/// in place.
#[inline]
pub fn apply_affected(sheet: &mut Sheet, pack: &Pack, now: u64) {
    for (score, lost) in sheet.abilities.iter_mut().zip(pack.drained(now)) {
        *score = score.saturating_sub(lost).max(1);
    }
    match pack.stim() {
        Some(Stim::Ability(ability, amount)) => {
            if let Some(score) = sheet.abilities.get_mut(usize::from(ability)) {
                *score = score.saturating_add(amount);
            }
        }
        Some(Stim::Battle { bonus, .. }) => sheet.attack = sheet.attack.saturating_add(bonus as i8),
        None => {}
    }
}

/// Applies drained abilities and active stims from `pack` onto `sheet` at `now`.
#[inline]
pub fn affected(mut sheet: Sheet, pack: &Pack, now: u64) -> Sheet {
    apply_affected(&mut sheet, pack, now);
    sheet
}

/// Extra weapon damage bonus from an active battle stim in `pack`.
#[inline]
pub fn stim_damage(pack: &Pack) -> i8 {
    match pack.stim() {
        Some(Stim::Battle { bonus, .. }) => bonus as i8,
        _ => 0,
    }
}

/// Outcome of one item-use step (`press_with_rules`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pressed {
    /// Squad stim heal points to share among nearby allies.
    pub squad: Option<u8>,
    /// True when a new item use started this step.
    pub used: bool,
    /// `spells.2da` row whose impact script must be cast on the user.
    pub cast: Option<u16>,
    /// Item row spent from inventory this step.
    pub spent: Option<u16>,
}

fn use_ms_with_rules(sheet: &Sheet, row: u16, book: &rules::RuleBook) -> u64 {
    match use_of_with_rules(row, book) {
        Some(Use::Heal { .. }) => {
            let skill = if sheet.race == races::DROID {
                skills::REPAIR
            } else {
                skills::TREAT_INJURY
            };
            heal_ms_with_rules(
                sheet.skill_with_rules(skill, book).clamp(0, 255) as u8,
                book,
            )
        }
        _ => book.items.using.use_ms,
    }
}

/// Runs one step of item button presses and in-progress item uses on `fighter`.
pub fn press(
    fighter: &mut crate::combat::Fighter,
    sheet: &Sheet,
    held: u16,
    (now, step_ms): (u64, u64),
    authority: bool,
    scripted: impl Fn(u16) -> bool,
) -> Pressed {
    press_with_rules(
        fighter,
        sheet,
        held,
        (now, step_ms),
        authority,
        scripted,
        &rules::DEFAULTS,
    )
}

/// [`press`] reading a live [`rules::RuleBook`].
pub fn press_with_rules(
    fighter: &mut crate::combat::Fighter,
    sheet: &Sheet,
    held: u16,
    (now, _step_ms): (u64, u64),
    authority: bool,
    scripted: impl Fn(u16) -> bool,
    book: &rules::RuleBook,
) -> Pressed {
    use crate::input::buttons;
    let alive = fighter.alive();
    let items = buttons::MEDPAC | buttons::SHIELD | buttons::STIM;
    let pressed = held & items & !fighter.pack.held;
    fighter.pack.held = held & items;
    if let Some((row, until)) = fighter.pack.using {
        let impact = injected(row, book).then(|| {
            if fighter.pack.last.0 == row {
                fighter.pack.last.1 + book.items.using.impact_ms
            } else {
                until
            }
        });
        let lands_now = impact.is_some_and(|at| at <= now && !fighter.pack.landed);
        if !alive {
            break_off(fighter, now);
        } else if lands_now || (impact.is_none() && until <= now) {
            if until <= now {
                fighter.pack.using = None;
                fighter.pack.landed = false;
            } else {
                fighter.pack.landed = true;
            }
            let ordered = std::mem::take(&mut fighter.pack.ordered);
            let landed = land_with_rules(fighter, sheet, row, now, authority, scripted(row), book);
            return Pressed {
                spent: ordered.then_some(row),
                ..landed
            };
        } else if until <= now {
            fighter.pack.using = None;
            fighter.pack.landed = false;
        }
        return Pressed::default();
    }
    let pack = &mut fighter.pack;
    if let Some((row, kind)) = (pack.queued)
        .and_then(|row| Some((row, use_of_with_rules(row, book)?)))
        .filter(|(_, kind)| alive && !kind.thrown())
    {
        pack.queued = None;
        fighter.pack.ordered = true;
        return Pressed {
            spent: None,
            ..begin_with_rules(fighter, sheet, (row, kind), now, book)
        };
    }
    let found = (pressed & buttons::MEDPAC != 0)
        .then(|| pack.keyed(sheet, Shelf::Medpac, now))
        .flatten()
        .or_else(|| {
            (pressed & buttons::SHIELD != 0 && pack.shield.is_none())
                .then(|| pack.keyed(sheet, Shelf::Shield, now))
                .flatten()
        })
        .or_else(|| {
            (pressed & buttons::STIM != 0 && pack.stim.is_none())
                .then(|| pack.keyed(sheet, Shelf::Stim, now))
                .flatten()
        });
    let Some((at, carried)) = found.filter(|_| alive) else {
        return Pressed::default();
    };
    pack.spend(at, carried.row, now);
    begin_with_rules(fighter, sheet, (carried.row, carried.kind()), now, book)
}

fn begin_with_rules(
    fighter: &mut crate::combat::Fighter,
    sheet: &Sheet,
    (row, kind): (u16, Use),
    now: u64,
    book: &rules::RuleBook,
) -> Pressed {
    if kind.thrown() {
        return Pressed::default();
    }
    let ms = if kind.clip() == clips::INJECT {
        use_ms_with_rules(sheet, row, book).max(book.items.using.impact_ms)
    } else {
        use_ms_with_rules(sheet, row, book)
    };
    fighter.pack.using = Some((row, now + ms));
    fighter.pack.landed = false;
    fighter.pack.last = (row, now);
    fighter.acting = Some(crate::combat::idle::Acting {
        animation: kind.clip(),
        since: now,
        ms: ms as u32,
        origin: crate::combat::idle::ActingOrigin::Combat,
    });
    Pressed {
        used: true,
        spent: Some(row),
        ..Pressed::default()
    }
}

/// Cancels any item use in progress on `fighter` at `now`.
#[inline]
pub fn break_off(fighter: &mut crate::combat::Fighter, now: u64) {
    fighter.pack.ordered = false;
    fighter.pack.landed = false;
    if fighter.pack.using.take().is_none() {
        return;
    }
    if fighter.acting.is_some_and(|acting| {
        acting.playing(now) && [clips::INJECT, clips::ACTIVATE].contains(&acting.animation)
    }) {
        fighter.acting = None;
    }
}

fn land_with_rules(
    fighter: &mut crate::combat::Fighter,
    sheet: &Sheet,
    row: u16,
    now: u64,
    authority: bool,
    scripted: bool,
    book: &rules::RuleBook,
) -> Pressed {
    match use_of_with_rules(row, book) {
        Some(Use::Grenade | Use::Launcher) => Pressed::default(),
        _ if scripted => Pressed {
            cast: Some(row),
            ..Pressed::default()
        },
        None | Some(Use::Activated) => Pressed::default(),
        Some(Use::Heal {
            points,
            per_rank,
            droid,
        }) => {
            if authority {
                let max_hp = i32::from(sheet.max_hp) * 100;
                let healed = healing(sheet, points, per_rank, droid) * 100;
                fighter.hp = (fighter.hp + healed).min(max_hp).max(fighter.hp);
            }
            Pressed::default()
        }
        Some(Use::Antidote) => {
            crate::combat::effects::remove(fighter, Some(crate::combat::effects::POISON_ID), now);
            Pressed::default()
        }
        Some(Use::Squad { points }) => {
            let squad_points = if sheet.flags & crate::combat::sheet::flags::TSL != 0 {
                book.items.squad_stim.points_tsl
            } else {
                points
            };
            Pressed {
                squad: authority.then_some(squad_points),
                ..Pressed::default()
            }
        }
        Some(Use::Shield { points, types }) => {
            drop_shield(fighter, now);
            fighter.pack.shield = Some(Shielded::item(
                row,
                types,
                points,
                now + book.items.shields.ms,
            ));
            Pressed::default()
        }
        Some(Use::Stim(stim)) => {
            fighter.pack.stim = Some(Stimmed {
                row,
                until: now + book.items.stims.ms,
            });
            fighter.pack.vitality = match stim {
                Stim::Battle { vitality, .. } => i32::from(vitality) * 100,
                Stim::Ability(..) => 0,
            };
            Pressed::default()
        }
    }
}

/// Removes the active energy shield on `fighter` and its linked lasting visual.
#[inline]
pub fn drop_shield(fighter: &mut crate::combat::Fighter, now: u64) {
    if let Some(shield) = fighter.pack.shield.take()
        && shield.id != NO_EFFECT
    {
        crate::combat::effects::remove(fighter, Some(shield.id), now);
    }
}

/// Puts away a readied grenade on `fighter`, redrawing the holstered weapon
/// unless `keep_holstered` is true.
#[inline]
pub fn stow_grenade(fighter: &mut crate::combat::Fighter, to: Readied, keep_holstered: bool) {
    if fighter.pack.readied == Readied::On {
        fighter.pack.charging_from = None;
    }
    fighter.pack.readied = to;
    if std::mem::take(&mut fighter.pack.redraw) && !keep_holstered {
        fighter.sheath = crate::combat::Sheath::Drawn;
    }
}
