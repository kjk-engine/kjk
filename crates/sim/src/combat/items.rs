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

pub use sim_world::combat::items::*;

use crate::combat::idle::Acting;
use crate::combat::sheet::{DAMAGE_TYPES, Sheet, races, skills};
use crate::combat::{Fighter, effects};
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// The bit of the readied grenade's byte that holds `Pack::redraw`.
const REDRAW_BIT: u8 = 1 << 2;

pub(crate) trait CourseWire: Sized {
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl CourseWire for Course {
    fn decode(input: &mut Reader) -> Result<Course, DecodeError> {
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

fn encode_poisoned(poisoned: &Poisoned, out: &mut Writer) {
    out.u32(poisoned.by.0);
    poisoned.course.encode(out);
    out.u64(poisoned.next);
    out.u64(poisoned.until);
    write_fixed(out, poisoned.link.as_ref(), &0, |link, out| out.u32(*link));
}

fn decode_poisoned(input: &mut Reader) -> Result<Poisoned, DecodeError> {
    Ok(Poisoned {
        by: SimId(input.u32()?),
        course: Course::decode(input)?,
        next: input.u64()?,
        until: input.u64()?,
        link: read_fixed(input, &0, |input| input.u32(), "poison link flag")?,
    })
}

pub(crate) trait PackWire: Sized {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl PackWire for Pack {
    fn encode(&self, out: &mut Writer) {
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
        write_fixed(out, self.poison.as_ref(), &Poisoned::BLANK, encode_poisoned);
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

    fn decode(input: &mut Reader) -> Result<Pack, DecodeError> {
        let mut pack = decode_pack_before_grenade(input)?;
        if input.since(crate::since::snapshot::FEAT_READIED_GRENADE) {
            let at = input.at();
            let byte = input.u8()?;
            pack.readied = Readied::of(byte & !REDRAW_BIT)
                .ok_or_else(|| input.invalid("readied grenade", at))?;
            pack.redraw = byte & REDRAW_BIT != 0;
        }
        if input.since(crate::since::snapshot::DYNAMIC_CAMERA_MEDPAC) {
            pack.landed = input.u8()? != 0;
        }
        Ok(pack)
    }
}

fn decode_pack_before_grenade(input: &mut Reader) -> Result<Pack, DecodeError> {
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
        poison: read_fixed(input, &Poisoned::BLANK, decode_poisoned, "poison flag")?,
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
