//! Sheet wire encoding and `Classes`-table Force-level helper (data types live
//! in [`sim_world::combat::sheet`]).

pub use sim_world::combat::sheet::*;

use crate::combat::gear::{Extra, Gear, GearWire, OnHit, Roll};
use crate::combat::items::{Carried, KINDS};
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

pub(crate) trait SheetSimExt: Sized {
    fn force_levels_of(classes: &[(u8, u8)], table: Option<&crate::levels::Classes>) -> [u8; 4];
    fn encode(&self, out: &mut Writer);
    fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions);
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl SheetSimExt for Sheet {
    fn force_levels_of(classes: &[(u8, u8)], table: Option<&crate::levels::Classes>) -> [u8; 4] {
        Sheet::force_levels_with(classes, |class| {
            table
                .filter(|t| !t.classes.is_empty())
                .and_then(|t| t.classes.get(usize::from(class)))
                .map_or_else(|| Sheet::standard_force_die(class), |c| c.force_die)
        })
    }

    fn encode(&self, out: &mut Writer) {
        self.encode_as(out, crate::wire::Versions::THIS_BUILD);
    }

    fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions) {
        out.bytes(&self.abilities);
        out.u8(self.level);
        out.u8(self.bab);
        for save in self.saves {
            out.i8(save);
        }
        out.u16(self.max_hp);
        out.u16(self.max_fp);
        out.i8(self.defence);
        out.u8(self.dex_cap.unwrap_or(u8::MAX));
        let (feat_words, power_words) =
            row_words(versions.snapshot >= crate::since::snapshot::FEAT_POWER_ROWS.1);
        self.feats.encode_words(out, feat_words);
        self.powers.encode_words(out, power_words);
        out.u8(self.faction);
        out.u8(self.race);
        for immunity in self.guards.immunity {
            out.i8(immunity);
        }
        out.bytes(&self.guards.resist);
        out.u8(self.flags as u8);
        for weapon in &self.weapons {
            write_fixed(out, weapon.as_ref(), &Weapon::UNARMED, encode_weapon);
        }
        let kinds = if versions.snapshot
            >= crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1
        {
            KINDS
        } else {
            KINDS - 1
        };
        for carried in &self.items[..kinds] {
            write_fixed(out, carried.as_ref(), &Carried::BLANK, Carried::encode);
        }
        out.bytes(&self.skills);
        self.gear.encode_as(out, versions);
        out.i8(self.attack);
        out.u8(self.good_evil);
        out.u16(self.bonus_fp as u16);
        for bonus in self.save_bonus {
            out.i8(bonus);
        }
        out.u16(self.form);
    }

    fn decode(input: &mut Reader) -> Result<Sheet, DecodeError> {
        let abilities = input.array()?;
        let level = input.u8()?;
        let bab = input.u8()?;
        let saves = [input.i8()?, input.i8()?, input.i8()?];
        let max_hp = input.u16()?;
        let max_fp = input.u16()?;
        let defence = input.i8()?;
        let dex_cap = Some(input.u8()?).filter(|cap| *cap != u8::MAX);
        let (feat_words, power_words) =
            row_words(input.since(crate::since::snapshot::FEAT_POWER_ROWS));
        let feats = Feats::decode_words(input, feat_words)?;
        let powers = Powers::decode_words(input, power_words)?;
        let faction = input.u8()?;
        let race = input.u8()?;
        let mut guards = Guards::default();
        for immunity in &mut guards.immunity {
            *immunity = input.i8()?;
        }
        guards.resist = input.array()?;
        let flags = u16::from(input.u8()?);
        let mut weapons = [None; 2];
        for weapon in &mut weapons {
            *weapon = read_fixed(input, &Weapon::UNARMED, decode_weapon, "weapon flag")?;
        }
        let mut items = [None; KINDS];
        let kinds = if input.since(crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05) {
            KINDS
        } else {
            KINDS - 1
        };
        for carried in &mut items[..kinds] {
            *carried = read_fixed(input, &Carried::BLANK, |r| Carried::decode(r), "item flag")?;
        }
        let skills = input.array()?;
        let gear = Gear::decode(input)?;
        let attack = input.i8()?;
        let good_evil = input.u8()?;
        let bonus_fp = input.u16()? as i16;
        let save_bonus = [input.i8()?, input.i8()?, input.i8()?];
        let form = input.u16()?;
        Ok(Sheet {
            abilities,
            level,
            bab,
            saves,
            max_hp,
            max_fp,
            defence,
            dex_cap,
            feats,
            powers,
            faction,
            race,
            guards,
            flags,
            weapons,
            items,
            skills,
            gear,
            attack,
            good_evil,
            bonus_fp,
            save_bonus,
            form,
            weapon_master_level: 0,
            mastery: 0,
            force_levels: [0; 4],
            picks: Default::default(),
            bar: Default::default(),
        })
    }
}

fn feat_of(value: u16) -> Option<u16> {
    (value != u16::MAX).then_some(value)
}

pub(crate) fn encode_weapon(weapon: &Weapon, out: &mut Writer) {
    out.u16(weapon.base_item);
    out.u8(weapon.delivery.index());
    out.bytes(&[
        weapon.dice,
        weapon.die,
        weapon.crit_threat,
        weapon.crit_mult,
        weapon.bonus_dice,
        weapon.bonus_die,
    ]);
    out.u16(weapon.damage_types);
    out.i8(weapon.attack_bonus);
    out.i8(weapon.damage_bonus);
    out.i8(weapon.deflect);
    for feat in [weapon.proficiency, weapon.focus, weapon.specialization] {
        out.u16(feat.unwrap_or(u16::MAX));
    }
    write_fixed(out, weapon.versus.as_ref(), &Versus::BLANK, Versus::encode);
    for extra in &weapon.extras {
        write_fixed(out, extra.as_ref(), &Extra::BLANK, Extra::encode);
    }
    weapon.massive.encode(out);
    for on_hit in &weapon.on_hit {
        write_fixed(out, on_hit.as_ref(), &OnHit::BLANK, OnHit::encode);
    }
    out.u8(weapon.mighty.unwrap_or(u8::MAX));
    out.bytes(&[weapon.enhancement, weapon.traits]);
    out.u8(weapon.reach_m);
    out.u8(weapon.build);
}

pub(crate) fn decode_weapon(input: &mut Reader) -> Result<Weapon, DecodeError> {
    let base_item = input.u16()?;
    let at = input.at();
    let delivery = Delivery::from_index(input.u8()?).ok_or(input.invalid("weapon delivery", at))?;
    let [dice, die, crit_threat, crit_mult, bonus_dice, bonus_die] = input.array()?;
    Ok(Weapon {
        base_item,
        delivery,
        dice,
        die,
        crit_threat,
        crit_mult,
        bonus_dice,
        bonus_die,
        damage_types: input.u16()?,
        attack_bonus: input.i8()?,
        damage_bonus: input.i8()?,
        deflect: input.i8()?,
        proficiency: feat_of(input.u16()?),
        focus: feat_of(input.u16()?),
        specialization: feat_of(input.u16()?),
        versus: read_fixed(input, &Versus::BLANK, |r| Versus::decode(r), "versus flag")?,
        extras: {
            let mut extras = [None; EXTRAS];
            for extra in &mut extras {
                *extra = read_fixed(input, &Extra::BLANK, |r| Extra::decode(r), "extra flag")?;
            }
            extras
        },
        massive: Roll::decode(input)?,
        on_hit: {
            let mut on_hit = [None; ON_HITS];
            for one in &mut on_hit {
                *one = read_fixed(input, &OnHit::BLANK, |r| OnHit::decode(r), "on-hit flag")?;
            }
            on_hit
        },
        mighty: Some(input.u8()?).filter(|most| *most != u8::MAX),
        enhancement: input.u8()?,
        traits: input.u8()?,
        reach_m: input.u8()?,
        build: input.u8()?,
    })
}
