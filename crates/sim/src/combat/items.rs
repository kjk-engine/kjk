//! KOTOR's consumables in a fight (`docs/COMBAT.md`): what a character
//! carries (up to four kinds, each a `spells.2da` item-ability row and a
//! count, `Sheet::items`), which button uses one and what it does where no
//! script can (`use_of`), and what it has used and what still runs on it
//! (`Pack`, in the fighter).
//!
//! An item's use is its row's impact script wherever the level has it
//! (`k_sup_healing`, `k_sup_bands`, `k_sup_comshots`, `k_sup_grenade`):
//! cast on its user (`press`, `settle`) or where a grenade bursts. `use_of`
//! names each kind by its row's label (`combat::spells`) and stands in for
//! those scripts only where none can run (the arena, a test's stage), with
//! the numbers K1's scripts use:
//!
//! - **Grenades**: `combat::grenades`, thrown with their button.
//! - **Medpacs**: heal their points + WIS modifier + their points a rank ×
//!   Treat Injury; not for droids. **Repair kits**: their points + INT
//!   modifier + their points a rank × Repair; droids only. A use takes
//!   less time with each rank of the skill (`heal_ms`; the design's "use
//!   time shorter with rank"), the weapon idle meanwhile; the healing lands
//!   at its end.
//! - **Antidote kit**: ends poison and restores lost attributes.
//! - **Squad recovery stim**: its points (`k_sup_healing`'s) to everyone
//!   on the user's side within `SQUAD_REACH`, droids too [verify: the script heals
//!   every party member wherever it stands and raises the fallen; the
//!   reach and the side are this stand-in's].
//! - **Energy shields** (a droid's worn ones too): absorb up to their
//!   points (`forceshields.2da` `amount`, the row `k_sup_bands` gives
//!   each) of the damage types they name [verify: the types are the
//!   design's, not the rows' `damageflags`], in all, for `SHIELD_MS` or
//!   until spent; one at a time.
//! - **Stims**: for `STIM_MS`, adrenals raise STR, DEX or CON; battle stims
//!   add to hit and damage and give vitality, taken before hit points and
//!   gone when they end.
//!
//! - **Items activated where worn** (`Use::Activated`): an item equipped
//!   in a slot to be used, whose row the engine does not name, such as a
//!   mod's datapad worn in a shield's slot. It is used with the shield's
//!   button and clip, and only its row's impact script does anything.
//!
//! The numbers are the book's (`rules::items`).
//!
//! Each has its button (`input::buttons`): `MEDPAC` (an antidote while
//! afflicted, else its own kind of heal, else a squad stim), `SHIELD`,
//! `STIM`; grenades `GRENADE`.

use crate::combat::idle::Acting;
use crate::combat::sheet::{Ability, DAMAGE_TYPES, Sheet, races, skills};
use crate::combat::{Fighter, effects};
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// How many kinds a character carries (one per [`Shelf`]).
pub const KINDS: usize = Shelf::ALL.len();
/// How long a shield and a stim last (ms).
pub const SHIELD_MS: u64 = rules::items::shields::MS;
pub const STIM_MS: u64 = rules::items::stims::MS;
/// A squad stim's reach (units).
pub const SQUAD_REACH: f32 = rules::items::squad_stim::REACH_M / collision::UNIT;
/// How long a use other than a heal takes (ms): an item's `spells.2da`
/// row's conjure and cast time, its impact at the end.
pub const USE_MS: u64 = rules::items::using::USE_MS;

/// The clips a use plays on its user (`ANIMATION_FIREFORGET_…`, whose
/// `animations.2da` rows TSL describes): a shield's band switched on at
/// the wrist (`activate`, "Activate_Wrist"), anything else injected
/// (`inject`, "Inject_Self_In_Leg"; its weapons hidden meanwhile,
/// `hideequippeditems`).
pub mod clips {
    pub const INJECT: u16 = 112;
    pub const ACTIVATE: u16 = 115;
}

/// What a stim does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stim {
    /// An adrenal: an ability (`Ability` as its index) up by `amount`.
    Ability(u8, u8),
    /// A battle stimulant: to hit and damage up by `bonus`, and `vitality`
    /// hit points for its time.
    Battle { bonus: u8, vitality: u8 },
}

/// What using an item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// A grenade (`combat::grenades`).
    Grenade,
    /// Heals its user (living, or a droid for a repair kit): `points` + its
    /// WIS (INT) modifier + `per_rank` × its Treat Injury (Repair).
    Heal {
        points: u8,
        per_rank: u8,
        droid: bool,
    },
    /// Ends poison and restores lost attributes.
    Antidote,
    /// Heals everyone on its user's side nearby.
    Squad {
        points: u8,
    },
    /// Absorbs up to `points` of the damage types `types` (`damageflags`
    /// bits).
    Shield {
        points: u16,
        types: u16,
    },
    Stim(Stim),
    /// A wrist launcher's rocket or dart (`grenades::needs_launcher`).
    Launcher,
    /// An item equipped in a slot to be used, whose row the engine does not
    /// name (a mod's own `spells.2da` row). It is activated where it is
    /// worn, as an energy shield is, and its row's impact script does
    /// everything it does (`inventory::ItemFacts::combat_row`).
    Activated,
}

/// The keys items are used by, each with the kinds it takes; a character
/// picks the kind each uses (`combat::picks`).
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

    /// The button that uses the kind (`0` when it uses [`Shelf::holds`]).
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

    /// The [`crate::input::holds`] bit that uses the kind.
    pub fn holds(self) -> u16 {
        match self {
            Shelf::Launcher => crate::input::holds::LAUNCHER,
            _ => 0,
        }
    }
}

impl Use {
    /// Whether the item is thrown or launched (`Use::Grenade | Use::Launcher`).
    pub fn thrown(self) -> bool {
        matches!(self, Use::Grenade | Use::Launcher)
    }

    /// The key that uses it.
    pub fn shelf(self) -> Shelf {
        match self {
            Use::Grenade => Shelf::Grenade,
            Use::Launcher => Shelf::Launcher,
            Use::Heal { .. } | Use::Antidote | Use::Squad { .. } => Shelf::Medpac,
            Use::Shield { .. } | Use::Activated => Shelf::Shield,
            Use::Stim(_) => Shelf::Stim,
        }
    }

    /// The clip its use plays (`clips`).
    pub fn clip(self) -> u16 {
        match self {
            Use::Shield { .. } | Use::Activated => clips::ACTIVATE,
            _ => clips::INJECT,
        }
    }

    /// Which button uses it.
    pub fn button(self) -> u16 {
        self.shelf().button()
    }
}

/// What the item of `spells.2da` row `row` is, by the row's label: which
/// button takes it, and what it does where no impact script runs; `None`
/// for a row no button takes.
pub fn use_of(row: u16) -> Option<Use> {
    use_of_with_rules(row, &rules::DEFAULTS)
}

/// [`use_of`] reading a live [`rules::RuleBook`].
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

/// How far into an injection (ms) it lands: the `inject` clip's hand on the
/// thigh (`rules::items::using::IMPACT_MS`).
pub fn impact_ms() -> u64 {
    rules::DEFAULTS.items.using.impact_ms
}

/// Whether the item of `row` is injected (`clips::INJECT`): it lands at
/// `impact_ms`, not at its use's end.
fn injected(row: u16, book: &rules::RuleBook) -> bool {
    use_of_with_rules(row, book).is_some_and(|kind| !kind.thrown() && kind.clip() == clips::INJECT)
}

/// When the use under way on `pack` lands (sim ms): an injection's impact
/// (`impact_ms` after it began), anything else its end. `None` with no use
/// under way.
pub fn lands_at(pack: &Pack) -> Option<u64> {
    lands_at_with_rules(pack, &rules::DEFAULTS)
}

/// [`lands_at`] reading a live [`rules::RuleBook`], as `press_with_rules`
/// lands the use: the sound and the screen effect of a use come when the
/// simulation lands it, under a mod's impact time too.
pub fn lands_at_with_rules(pack: &Pack, book: &rules::RuleBook) -> Option<u64> {
    let (row, until) = pack.using?;
    Some(if injected(row, book) && pack.last.0 == row {
        pack.last.1 + book.items.using.impact_ms
    } else {
        until
    })
}

/// How long a heal takes a user of rank `rank` in its skill (ms): less a
/// step a rank, down to the quickest (`rules::items::using`).
pub fn heal_ms(rank: u8) -> u64 {
    heal_ms_with_rules(rank, &rules::DEFAULTS)
}

/// [`heal_ms`] reading a live [`rules::RuleBook`].
pub fn heal_ms_with_rules(rank: u8, book: &rules::RuleBook) -> u64 {
    let using = &book.items.using;
    using
        .heal_ms
        .saturating_sub(using.per_rank_ms * u64::from(rank))
        .max(using.least_ms)
}

/// What a heal restores `sheet` (whole points), matching both games'
/// `k_sup_healing`: `points + ability_mod + per_rank * modified_skill_total`,
/// where the modified skill total already includes ranks, feats, gear, and
/// key ability modifier (so the ability modifier counts `1 + per_rank` times).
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
    pub(crate) const BLANK: Carried = Carried { row: 0, count: 0 };

    /// What using it does. A kind is only ever made by
    /// `inventory::kinds`, which takes a row the engine does not name only
    /// from an item activated where it is worn. So a kind of such a row is
    /// `Use::Activated`.
    pub fn kind(self) -> Use {
        use_of(self.row).unwrap_or(Use::Activated)
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u16(self.row);
        out.u8(self.count);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Carried, DecodeError> {
        Ok(Carried {
            row: input.u16()?,
            count: input.u8()?,
        })
    }
}

/// A poison's course, a `poison.2da` row's (`EffectPoison`; a poison
/// grenade's): hit points a dose, ability points a dose drains (STR, DEX,
/// CON, INT, WIS, CHA, `Ability`'s order), a dose every `every_ms` for
/// `for_ms`, and the Fortitude DC that keeps it off where it lands (0 for
/// none). The drained points come back as the poison ends: both
/// executables read no `abil_dur`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Course {
    pub points: u8,
    pub drains: [u8; 6],
    pub every_ms: u32,
    pub for_ms: u32,
    pub dc: u8,
}

impl Course {
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u8(self.points);
        out.bytes(&self.drains);
        out.u32(self.every_ms);
        out.u32(self.for_ms);
        out.u8(self.dc);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Course, DecodeError> {
        Ok(Course {
            points: input.u8()?,
            drains: input.array()?,
            every_ms: input.u32()?,
            for_ms: input.u32()?,
            dc: {
                if !input.since(crate::since::snapshot::BR_COMBAT) {
                    input.u32()?;
                }
                input.u8()?
            },
        })
    }
}

/// `points` drained of `ability` alone (a sonic grenade's DEX).
pub fn drain(ability: Ability, points: u8) -> [u8; 6] {
    let mut drained = [0; 6];
    drained[ability as usize] = points;
    drained
}

/// A poison running: its course, who poisoned it (the doses' attacker),
/// the next dose and the last (sim ms), and the script effect it came
/// linked in (`EffectLinkEffects`), whose other parts end with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Poisoned {
    pub by: SimId,
    pub course: Course,
    pub next: u64,
    pub until: u64,
    pub link: Option<u32>,
}

impl Poisoned {
    const BLANK: Poisoned = Poisoned {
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

    /// `course` taken at `now`, `by` (in the script effect `link`): its
    /// first dose at once, as it takes.
    pub fn new(by: SimId, course: Course, now: u64, link: Option<u32>) -> Poisoned {
        Poisoned {
            by,
            course,
            next: now,
            until: now + u64::from(course.for_ms),
            link,
        }
    }

    /// No dose given yet: the one as it takes lands even when the poison
    /// lasts no time at all.
    fn first(&self) -> bool {
        self.next + u64::from(self.course.for_ms) == self.until
    }

    fn encode(&self, out: &mut Writer) {
        out.u32(self.by.0);
        self.course.encode(out);
        out.u64(self.next);
        out.u64(self.until);
        write_fixed(out, self.link.as_ref(), &0, |link, out| out.u32(*link));
    }

    fn decode(input: &mut Reader) -> Result<Poisoned, DecodeError> {
        Ok(Poisoned {
            by: SimId(input.u32()?),
            course: Course::decode(input)?,
            next: input.u64()?,
            until: input.u64()?,
            link: read_fixed(input, &0, |input| input.u32(), "poison link flag")?,
        })
    }
}

/// A shield up: its row (`spells.2da`, the item's: how it sounds where it
/// has no look of its own), the damage types it takes (`DAMAGE_TYPE_*`
/// bits), the points it has left, until when; the script effect it is
/// (`EffectForceShield`: its look a lasting visual of the same id;
/// `NO_EFFECT` for an item's own use), the types that spend it faster
/// (`vulnerflags`), the most it takes of one hit, and whether it has no
/// end of points (`amount` 0).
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
    /// An item's own shield (no impact script ran): `points` of `types`,
    /// all of a hit taken, none faster.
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

    /// Whether it took its last points.
    pub fn spent(&self) -> bool {
        self.left == 0 && !self.endless
    }

    /// Takes `points` off what it has left. A `[sim]` mod drains a shield
    /// this way when it sized the shield's part of a blow itself
    /// (`damage::PreResolved::mitigated`). A shield with no end of points
    /// loses nothing.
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

/// What a character has used of what it carries and what still runs on
/// it: how many of each kind it used that its holder's items do not yet
/// show (the authority takes each use from them in the step it is made,
/// `world::item_uses`), the last use, a throw's charge, a use under way,
/// a shield and a stim, what poisons and grenades left on it (a poison,
/// drained abilities), and a use Use Item asked for. Carried in snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pack {
    pub used: [u8; KINDS],
    /// The last item used: its `spells.2da` row and when (sim ms; 0 none).
    pub last: (u16, u64),
    /// When the grenade button began a throw's charge (sim ms).
    pub charging_from: Option<u64>,
    /// A pick dropped the charge: none begins until the button is let go,
    /// and letting it go throws nothing (`grenades::pull`).
    pub charge_off: bool,
    /// A use under way: its row, and when it lands (sim ms).
    pub using: Option<(u16, u64)>,
    pub shield: Option<Shielded>,
    pub stim: Option<Stimmed>,
    pub poison: Option<Poisoned>,
    /// Ability points drained (a poison's doses, a sonic grenade's DEX; in
    /// `Ability`'s order), until when (sim ms).
    pub drained: ([u8; 6], u64),
    /// The item buttons held on the last step (an item is used on a press).
    pub held: u16,
    /// A battle stim's vitality left (hundredths of an HP): taken before
    /// hit points, gone when the stim ends (KOTOR's temporary hit points).
    pub vitality: i32,
    /// A use chosen by its `spells.2da` row: an item a button takes, used
    /// on itself through Use Item or an item talent, begun on the next
    /// press step as its action's (`press`, `ordered`), its item leaving
    /// the goods as the use lands; or a grenade an item talent chose,
    /// thrown with the next throw (`grenades::pull`), leaving the goods
    /// then.
    pub queued: Option<u16>,
    /// The use under way is its action's (Use Item's, an item talent's,
    /// begun from `queued`): its item leaves the goods as it lands, and a
    /// script's `ClearAllActions` before then breaks it off, nothing spent,
    /// as KOTOR's action queue does (the AI's `ClearAllActions` before a
    /// new talent).
    pub ordered: bool,
    /// Whether its player has a grenade readied (`Readied`).
    pub readied: Readied,
    /// Readying the grenade holstered the weapon that was drawn. The weapon
    /// is drawn again when the grenade is thrown or put away, unless the
    /// player's holster key put it away.
    pub redraw: bool,
    /// The injection under way has landed (`press_with_rules`): it lands
    /// once, on the first step past its impact, while its user stays busy
    /// to the use's end.
    pub landed: bool,
}

/// The bit of the readied grenade's byte that holds `Pack::redraw`. Bytes
/// written before it are 0 to 2 and read with no weapon to draw again.
const REDRAW_BIT: u8 = 1 << 2;

/// A grenade readied by a seat's player (`Action::Grenade`,
/// `world::movement::ready_grenades`). While one is readied, the attack
/// button charges and throws the grenade as the grenade button does, and
/// the weapon neither swings nor fires. The weapon's other attack puts the
/// grenade away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Readied {
    /// No grenade is readied.
    #[default]
    Off,
    /// A grenade is readied.
    On,
    /// The grenade was put away while the attack button or the weapon's
    /// other attack was held. Neither does anything until both are let go,
    /// so putting the grenade away never swings or fires the weapon.
    Stowing,
}

impl Readied {
    fn code(self) -> u8 {
        match self {
            Readied::Off => 0,
            Readied::On => 1,
            Readied::Stowing => 2,
        }
    }

    fn of(code: u8) -> Option<Readied> {
        [Readied::Off, Readied::On, Readied::Stowing]
            .get(usize::from(code))
            .copied()
    }
}

impl Pack {
    /// A use under way: KOTOR's use is an action, so a weapon change or a
    /// power with a hand (`motion::weapon::lower_weapon`, the powers' free
    /// hand) waits for it rather than break it off.
    pub fn busy(&self) -> bool {
        self.using.is_some()
    }

    /// Ability points drained at `now`.
    pub fn drained(&self, now: u64) -> [u8; 6] {
        if self.drained.1 > now {
            self.drained.0
        } else {
            [0; 6]
        }
    }

    /// Whether a poison runs on it or drained points stay (what an antidote
    /// cures).
    pub fn afflicted(&self, now: u64) -> bool {
        self.poison.is_some() || self.drained(now).iter().any(|points| *points > 0)
    }

    /// The first kind of `items` it has left that `fits`, and which it is.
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

    /// The kind `sheet`'s wearer picked for `shelf`, if it has one left, and
    /// which it is; else the one the key takes by itself (a medpac's: an
    /// antidote if `afflicted`, a heal for its race, then a squad stim).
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

    /// The grenade row this character is about to throw. It is the row its
    /// mind queued, or else the row its charge will throw when the button
    /// is let go (`grenades::pull`). A player's charge throws the kind the player
    /// picked, else the first kind left.
    pub fn throwing(&self, sheet: &Sheet, now: u64) -> Option<u16> {
        let thrown = |row: &u16| use_of(*row).is_some_and(Use::thrown);
        self.queued.filter(thrown).or_else(|| {
            self.charging_from?;
            let (_, carried) = self.keyed(sheet, Shelf::Grenade, now)?;
            Some(carried.row)
        })
    }

    /// How many items of `row` this character has used or is about to
    /// throw that its holder's goods still count. A use leaves `used` and
    /// the goods together (`world::item_uses`), so the two never count the
    /// same item. A throw about to leave the hand is counted until it does.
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

    /// The kind of `items` of `row`, if it has one left, and which it is.
    pub fn left_of(&self, items: &[Option<Carried>; KINDS], row: u16) -> Option<(usize, Carried)> {
        items.iter().enumerate().find_map(|(at, carried)| {
            carried
                .filter(|carried| carried.row == row && self.used[at] < carried.count)
                .map(|carried| (at, carried))
        })
    }

    /// One of kind `at` (of `row`) used at `now`.
    pub fn spend(&mut self, at: usize, row: u16, now: u64) {
        self.used[at] = self.used[at].saturating_add(1);
        self.last = (row, now);
    }

    /// The poison doses due by `now` (whole hit points each, and who
    /// poisoned it), the schedule moved on: one as it takes, then one a
    /// period while its time lasts (none at its very end). The points each
    /// drains add up and stay until the poison's end; the poison ends at
    /// its end, not at its last dose.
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

    /// Updates which item buttons are held without using any (a fighter
    /// that cannot act this step), so a press during it is a press after.
    pub fn hold(&mut self, held: u16) {
        use crate::input::buttons;
        self.held = held & (buttons::MEDPAC | buttons::SHIELD | buttons::STIM);
    }

    /// What a battle stim's vitality takes of `damage` hundredths: the part
    /// it takes, spent from it. Vitality below 0 takes nothing.
    pub fn soak(&mut self, damage: i32) -> i32 {
        let taken = damage.clamp(0, self.vitality.max(0));
        self.vitality -= taken;
        taken
    }

    /// The stim running, if it is one of `row`'s.
    pub fn stim(&self) -> Option<Stim> {
        match use_of(self.stim?.row)? {
            Use::Stim(stim) => Some(stim),
            _ => None,
        }
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.bytes(&self.used);
        out.u16(self.last.0);
        out.u64(self.last.1);
        write_fixed(out, self.charging_from.as_ref(), &0, |from, out| {
            out.u64(*from)
        });
        write_fixed(out, self.using.as_ref(), &(0, 0), |(row, until), out| {
            out.u16(*row);
            out.u64(*until);
        });
        let blank_shield = Shielded::item(0, 0, 0, 0);
        write_fixed(out, self.shield.as_ref(), &blank_shield, |shield, out| {
            out.u16(shield.row);
            out.u16(shield.types);
            out.u16(shield.left);
            out.u64(shield.until);
            out.u32(shield.id);
            out.u16(shield.vulnerable);
            out.u16(shield.resist);
            out.u8(u8::from(shield.endless));
        });
        let blank_stim = Stimmed { row: 0, until: 0 };
        write_fixed(out, self.stim.as_ref(), &blank_stim, |stim, out| {
            out.u16(stim.row);
            out.u64(stim.until);
        });
        write_fixed(
            out,
            self.poison.as_ref(),
            &Poisoned::BLANK,
            Poisoned::encode,
        );
        out.bytes(&self.drained.0);
        out.u64(self.drained.1);
        out.u16(self.held);
        out.u32(self.vitality as u32);
        write_fixed(out, self.queued.as_ref(), &0, |row, out| out.u16(*row));
        out.u8(u8::from(self.ordered));
        out.u8(u8::from(self.charge_off));
        out.u8(self.readied.code() | if self.redraw { REDRAW_BIT } else { 0 });
        out.u8(u8::from(self.landed));
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Pack, DecodeError> {
        let mut pack = Pack::decode_before_grenade(input)?;
        if input.since(crate::since::snapshot::FEAT_READIED_GRENADE) {
            let at = input.at();
            let byte = input.u8()?;
            pack.readied = Readied::of(byte & !REDRAW_BIT)
                .ok_or_else(|| input.invalid("readied grenade", at))?;
            pack.redraw = byte & REDRAW_BIT != 0;
        }
        // A snapshot from before the flag has no injection landed early: an
        // injection under way in it lands on its next step past its impact.
        if input.since(crate::since::snapshot::DYNAMIC_CAMERA_MEDPAC) {
            pack.landed = input.u8()? != 0;
        }
        Ok(pack)
    }

    /// Everything `decode` reads before the readied grenade.
    fn decode_before_grenade(input: &mut Reader) -> Result<Pack, DecodeError> {
        let mut used = [0; KINDS];
        let count = if input.since(crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05) {
            KINDS
        } else {
            KINDS - 1
        };
        for slot in &mut used[..count] {
            *slot = input.u8()?;
        }
        Ok(Pack {
            used,
            last: (input.u16()?, input.u64()?),
            charging_from: read_fixed(input, &0, |input| input.u64(), "throw flag")?,
            using: read_fixed(
                input,
                &(0, 0),
                |input| Ok((input.u16()?, input.u64()?)),
                "use flag",
            )?,
            shield: read_fixed(
                input,
                &Shielded::item(0, 0, 0, 0),
                |input| {
                    let (row, types, left, until) =
                        (input.u16()?, input.u16()?, input.u16()?, input.u64()?);
                    // An old snapshot's shield reads as an item's own.
                    let mut shield = Shielded::item(row, types, left, until);
                    if input.since(crate::since::snapshot::SITH_BASE_FIXES) {
                        shield.id = input.u32()?;
                        shield.vulnerable = input.u16()?;
                        shield.resist = input.u16()?;
                        shield.endless = input.u8()? != 0;
                    }
                    Ok(shield)
                },
                "shield flag",
            )?,
            stim: read_fixed(
                input,
                &Stimmed { row: 0, until: 0 },
                |input| {
                    Ok(Stimmed {
                        row: input.u16()?,
                        until: input.u64()?,
                    })
                },
                "stim flag",
            )?,
            poison: read_fixed(input, &Poisoned::BLANK, Poisoned::decode, "poison flag")?,
            drained: (input.array()?, input.u64()?),
            held: input.u16()?,
            vitality: input.u32()? as i32,
            queued: read_fixed(input, &0, |input| input.u16(), "queued flag")?,
            ordered: if input.since(crate::since::snapshot::CLAUDE_ITEMS_LOAD) {
                input.u8()? != 0
            } else {
                false
            },
            charge_off: input.since(crate::since::snapshot::ITEM_CYCLE) && input.u8()? != 0,
            readied: Readied::Off,
            redraw: false,
            landed: false,
        })
    }
}

/// `sheet` as what runs on its fighter at `now` changes it: abilities a
/// poison or a grenade drained, an adrenal's ability, a battle stim's attack bonus (its damage
/// rides on the weapon, `stim_damage`).
pub fn affected(mut sheet: Sheet, pack: &Pack, now: u64) -> Sheet {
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
    sheet
}

/// The damage a battle stim adds to every weapon hit.
pub fn stim_damage(pack: &Pack) -> i8 {
    match pack.stim() {
        Some(Stim::Battle { bonus, .. }) => bonus as i8,
        _ => 0,
    }
}

/// What an item button's press did, or a use landing (`press`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pressed {
    /// A squad heal's points to share out (the native rule).
    pub squad: Option<u8>,
    /// A use began: the weapon waits for it.
    pub used: bool,
    /// The `spells.2da` row whose impact script does what the item does,
    /// cast on its user now (`scripted` rows).
    pub cast: Option<u16>,
    /// The row of the item used: one of it leaves the goods now, as a
    /// button's use begins or an action's lands (`Pack::ordered`).
    pub spent: Option<u16>,
}

/// How long the use of the item of `row` takes a user with `sheet` (ms): a
/// heal less with each rank of its skill (`heal_ms`), anything else its
/// row's conjure and cast time (`USE_MS`).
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

/// One step of the item buttons (`held` this step; an item is used on a
/// press) for a fighter with `sheet`. A use runs as KOTOR's: the item
/// leaves the goods as it begins, its user plays its clip (`Use::clip`)
/// for the use's time (`use_ms`), and what the item does lands at the end
/// (`land`). Damage does not break it off; a stun (a choke), a knockdown
/// or a fall does (`break_off`, in the firing step, and `effects::strip`),
/// the item gone with it; a weapon change or a power waits (`busy`). One use
/// at a time: a press meanwhile does nothing. A use Use Item or an item
/// talent asked for (`Pack::queued`) is begun first, once none runs: its
/// item leaves the goods as it lands, and a script's `ClearAllActions`
/// breaks it off before then (`Pack::ordered`).
pub fn press(
    fighter: &mut Fighter,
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
    fighter: &mut Fighter,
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
        // An injection lands as the hand drives the injector into the
        // thigh (`impact_ms` after it began, `Pack::last`): on the first
        // step at or past that moment, once (`Pack::landed`), so a step that
        // skips it (an impact of 0, a body away that step) still lands it.
        // Its user stays busy to the use's end. If its start is no longer
        // known (a script's item cast took `Pack::last`), it lands at its
        // end. Anything else lands at its end.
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

/// The use of the item of `row`, which does `kind`, begun by `fighter`
/// (with `sheet`): its clip played for its time. An injection (a medpac,
/// a stim, an antidote: `clips::INJECT`) lands as the hand drives the
/// injector into the thigh (`impact_ms`, `press_with_rules`) and its user
/// stays busy for the use's time (at least until then) as the arm comes
/// back; anything else lands at its end. A grenade is thrown, not used
/// so: nothing.
fn begin_with_rules(
    fighter: &mut Fighter,
    sheet: &Sheet,
    (row, kind): (u16, Use),
    now: u64,
    book: &rules::RuleBook,
) -> Pressed {
    if kind.thrown() {
        return Pressed::default();
    }
    // An injection lasts at least until it lands.
    let ms = if kind.clip() == clips::INJECT {
        use_ms_with_rules(sheet, row, book).max(book.items.using.impact_ms)
    } else {
        use_ms_with_rules(sheet, row, book)
    };
    fighter.pack.using = Some((row, now + ms));
    fighter.pack.landed = false;
    fighter.pack.last = (row, now);
    fighter.acting = Some(Acting {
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

/// The use under way on `fighter` broken off at `now`: nothing done (a
/// button's item already gone, an action's kept), its clip ended. An
/// injection that has landed but whose arm is still coming back has
/// nothing more to undo.
pub fn break_off(fighter: &mut Fighter, now: u64) {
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

/// The use of the item of `row`, run its time on `fighter` (with `sheet`),
/// lands at `now`. An item whose row is `scripted` (its `spells.2da`
/// impact script, `k_sup_healing`, `k_sup_bands`, `k_sup_comshots`) is
/// cast, its script doing what it does; the rest do as their descriptions
/// say (on the authority where they heal), a shield or a stim in place of
/// one up. A row the engine does not name began only as `Use::Activated`,
/// which its script alone does.
fn land_with_rules(
    fighter: &mut Fighter,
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
            effects::remove(fighter, Some(effects::POISON_ID), now);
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

/// What runs out at `now` on a fighter: a shield and a stim end (a battle
/// stim's vitality left with it).
pub fn settle(fighter: &mut Fighter, now: u64) {
    if (fighter.pack.shield).is_some_and(|shield| shield.until <= now || shield.spent()) {
        drop_shield(fighter, now);
    }
    let pack = &mut fighter.pack;
    if pack.stim.is_some_and(|stim| stim.until <= now) {
        pack.stim = None;
        pack.vitality = 0;
    }
}

/// The shield up on `fighter` taken down, and its look with it (the
/// lasting visual of its effect's id).
pub fn drop_shield(fighter: &mut Fighter, now: u64) {
    if let Some(shield) = fighter.pack.shield.take()
        && shield.id != NO_EFFECT
    {
        effects::remove(fighter, Some(shield.id), now);
    }
}

/// What a shield up on `pack` takes of `damage` hundredths of damage type
/// `row` (K1's damage resistance): at most its `resist` of the hit and
/// what it has left; its points spent by that (whole points rounded up),
/// times `items.shields.vulnerable_drain` for a type it is vulnerable to,
/// none for one with no end. The part it absorbs.
pub fn absorb(pack: &mut Pack, row: Option<usize>, damage: i32) -> i32 {
    absorb_with_rules(pack, row, damage, &rules::DEFAULTS)
}

/// [`absorb`] reading a live [`rules::RuleBook`].
pub fn absorb_with_rules(
    pack: &mut Pack,
    row: Option<usize>,
    damage: i32,
    book: &rules::RuleBook,
) -> i32 {
    absorb_with_extra_rules(pack, row, damage, 0, book)
}

/// [`absorb_with_rules`] adding `extra_drain` shield points per point absorbed
/// (e.g., `items.shields.power_attack_drain` for KOTOR 2 Power Attack).
pub fn absorb_with_extra_rules(
    pack: &mut Pack,
    row: Option<usize>,
    damage: i32,
    extra_drain: u16,
    book: &rules::RuleBook,
) -> i32 {
    let Some(shield) = pack.shield.as_mut() else {
        return 0;
    };
    let has = |types: u16| row.is_some_and(|row| row < DAMAGE_TYPES && types & (1 << row) != 0);
    if !has(shield.types) || damage <= 0 || shield.spent() {
        return 0;
    }
    let mut absorbed = damage.min(i32::from(shield.resist) * 100);
    if !shield.endless {
        absorbed = absorbed.min(i32::from(shield.left) * 100);
        let base_rate = if has(shield.vulnerable) {
            i32::from(book.items.shields.vulnerable_drain)
        } else {
            1
        };
        let rate = base_rate + i32::from(extra_drain);
        let spent = (absorbed.saturating_mul(rate) + 99) / 100;
        shield.left = shield
            .left
            .saturating_sub(spent.min(i32::from(u16::MAX)) as u16);
    }
    absorbed
}

/// The probes of an injection's landing (`kjk sim probes --only "injection
/// lands"`): it lands once, on the first step at or past its impact, even
/// when no step's span holds that moment. An impact of 0 (a mod's) lands on
/// the first step after the use begins; a step that jumps past the impact
/// (a body away that step) still lands it; a use whose start a script's
/// item cast took lands at its end. The use under way keeps its user busy
/// to its end, and an action's item leaves the goods as it lands.
#[cfg(feature = "probes")]
pub fn injection_probes() -> crate::probe::Checks {
    use crate::combat::spells::ITEM_ABILITY_MED_PACK as MEDPAC;
    use crate::probe::check;
    // A use of a medpac asked for by an action, begun at `start`, then
    // stepped at each of `steps` (sim ms, each step `step_ms` long), with
    // `meddle` run on the pack after the use begins. Returns when it landed
    // (each landing), and whether the use still ran after each step.
    let run = |impact_ms: u64, steps: &[u64], meddle: &dyn Fn(&mut Pack)| {
        let mut book = rules::RuleBook::defaults();
        book.items.using.impact_ms = impact_ms;
        let sheet = Sheet::dev_soldier();
        let mut fighter = Fighter::of(&sheet);
        fighter.pack.queued = Some(MEDPAC);
        let start = 1000;
        let step_ms = 50;
        press_with_rules(
            &mut fighter,
            &sheet,
            0,
            (start, step_ms),
            true,
            |_| true,
            &book,
        );
        meddle(&mut fighter.pack);
        let mut landed = Vec::new();
        let mut spent = Vec::new();
        for &now in steps {
            let pressed = press_with_rules(
                &mut fighter,
                &sheet,
                0,
                (now, step_ms),
                true,
                |_| true,
                &book,
            );
            if pressed.cast == Some(MEDPAC) {
                landed.push(now);
            }
            if pressed.spent == Some(MEDPAC) {
                spent.push(now);
            }
        }
        (landed, spent, fighter.pack.using.is_some())
    };
    let every = |from: u64, to: u64| (from..=to).step_by(50).collect::<Vec<_>>();
    let mut cases = Vec::new();
    let usual = run(640, &every(1050, 3000), &|_| {});
    cases.push((
        "lands once at its impact",
        check(
            usual.0 == [1650] && usual.1 == [1650] && !usual.2,
            format!("landed {:?}, spent {:?}", usual.0, usual.1),
        ),
    ));
    let at_once = run(0, &every(1050, 3000), &|_| {});
    cases.push((
        "an impact of 0 lands on the next step",
        check(
            at_once.0 == [1050] && at_once.1 == [1050],
            format!("landed {:?}, spent {:?}", at_once.0, at_once.1),
        ),
    ));
    let skipped: Vec<u64> = every(1050, 1600)
        .into_iter()
        .chain(every(1700, 3000))
        .collect();
    let away = run(640, &skipped, &|_| {});
    cases.push((
        "a step that jumps past the impact still lands it",
        check(away.0 == [1700], format!("landed {:?}", away.0)),
    ));
    let taken = run(640, &every(1050, 4000), &|pack| pack.last = (0, 1020));
    let ends = taken.0.first().copied();
    cases.push((
        "a use whose start was taken lands at its end",
        check(
            taken.0.len() == 1 && ends.is_some_and(|at| at > 1650),
            format!("landed {:?}", taken.0),
        ),
    ));
    cases
}
