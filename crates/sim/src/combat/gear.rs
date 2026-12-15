//! Worn item property wire encoding and on-hit rolls (data types live in [`sim_world::combat::gear`]).

pub use sim_world::combat::gear::*;

use crate::combat::sheet::{Feats, Sheet, row_words};
use crate::wire::{DecodeError, Reader, Writer};

pub(crate) trait GearWire: Sized {
    fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions);
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl GearWire for Gear {
    fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions) {
        for value in self.abilities.iter().chain(&self.skills).chain(&self.saves) {
            out.i8(*value);
        }
        out.i8(self.defence);
        for versus in &self.defence_vs {
            let (against, by) = versus.unwrap_or((Against::Race(0), 0));
            out.u8(u8::from(versus.is_some()));
            against.encode(out);
            out.i8(by);
        }
        out.bytes(&[self.force_resist, self.regenerate, self.regenerate_fp]);
        out.u64(self.immune);
        let (feat_words, _) =
            row_words(versions.snapshot >= crate::since::snapshot::FEAT_POWER_ROWS.1);
        self.feats.encode_words(out, feat_words);
        out.u8(self.dex_cap);
        out.u16(self.disguise.unwrap_or(u16::MAX));
        out.bytes(&[self.walk, self.traits, self.soak, self.soak_bypass]);
        if versions.snapshot >= crate::since::snapshot::FIX_UI_RULES.1 {
            out.u8(self.force_items);
        }
    }

    fn decode(input: &mut Reader) -> Result<Gear, DecodeError> {
        let mut gear = Gear::default();
        for value in gear
            .abilities
            .iter_mut()
            .chain(&mut gear.skills)
            .chain(&mut gear.saves)
        {
            *value = input.i8()?;
        }
        gear.defence = input.i8()?;
        for versus in &mut gear.defence_vs {
            let at = input.at();
            let flag = input.u8()?;
            let against = Against::decode(input)?;
            let by = input.i8()?;
            *versus = match flag {
                0 if (against, by) == (Against::Race(0), 0) => None,
                1 => Some((against, by)),
                _ => return Err(input.invalid("defence against", at)),
            };
        }
        [gear.force_resist, gear.regenerate, gear.regenerate_fp] = input.array()?;
        gear.immune = input.u64()?;
        let (feat_words, _) = row_words(input.since(crate::since::snapshot::FEAT_POWER_ROWS));
        gear.feats = Feats::decode_words(input, feat_words)?;
        gear.dex_cap = input.u8()?;
        gear.disguise = Some(input.u16()?).filter(|row| *row != u16::MAX);
        [gear.walk, gear.traits, gear.soak, gear.soak_bypass] = input.array()?;
        if input.since(crate::since::snapshot::FIX_UI_RULES) {
            gear.force_items = input.u8()?;
        }
        Ok(gear)
    }
}

/// What a weapon's on-hit property does to the creature it hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Struck {
    Hold {
        ms: u64,
        fear: bool,
        save: crate::combat::force::HoldSave,
    },
    Confuse(u64),
    Slow(u64),
    Drain(u8),
    Poison(u8),
    Knockdown,
    Death,
}

/// How long an on-hit drain lasts (ms).
pub const DRAIN_MS: u64 = rules::items::properties::DRAIN_MS;

pub fn on_hits(
    weapon: &crate::combat::Weapon,
    target: &Sheet,
    fighter: &crate::combat::Fighter,
    (now, share): (u64, u32),
    rng: &mut crate::rng::SimRng,
) -> Vec<Struck> {
    on_hits_with_rules(weapon, target, fighter, (now, share), rng, &rules::DEFAULTS)
}

pub fn on_hits_with_rules(
    weapon: &crate::combat::Weapon,
    target: &Sheet,
    fighter: &crate::combat::Fighter,
    (now, share): (u64, u32),
    rng: &mut crate::rng::SimRng,
    book: &rules::RuleBook,
) -> Vec<Struck> {
    use crate::combat::sheet::feats;
    const FORT: usize = 0;
    const REFLEX: usize = 1;
    const WILL: usize = 2;
    let immune = |kind: u8| fighter.effects.immune_to(kind, now);
    let feat = |feat: u16| target.feats.has(feat);
    let mind = immune(immunity::MIND_SPELLS);
    let mut timed = 0u8;
    let mut struck = Vec::new();
    for on_hit in weapon.on_hit.iter().flatten() {
        let ms = u64::from(on_hit.seconds) * 1000;
        let hold = |fear: bool, index: usize| Struck::Hold {
            ms,
            fear,
            save: crate::combat::force::HoldSave {
                index: index as u8,
                dc: i32::from(on_hit.dc),
            },
        };
        if on_hit.kind <= on_hit::SLOW {
            timed = on_hit.chance;
        }
        let (chance, save, blocked, effect) = match on_hit.kind {
            on_hit::SLEEP => (
                timed,
                Some(WILL),
                mind || immune(immunity::SLEEP),
                hold(false, WILL),
            ),
            on_hit::STUN => (
                timed,
                Some(WILL),
                mind || immune(immunity::STUN) || feat(feats::FORCE_IMMUNITY_STUN),
                hold(false, WILL),
            ),
            on_hit::PARALYZE => (
                timed,
                Some(FORT),
                immune(immunity::PARALYSIS) || feat(feats::FORCE_IMMUNITY_PARALYSIS),
                hold(false, FORT),
            ),
            on_hit::CONFUSION => (
                timed,
                Some(WILL),
                mind || immune(immunity::CONFUSED),
                Struck::Confuse(ms),
            ),
            on_hit::FEAR => (
                timed,
                Some(WILL),
                mind || immune(immunity::FEAR) || feat(feats::FORCE_IMMUNITY_FEAR),
                hold(true, WILL),
            ),
            on_hit::SLOW => (timed, Some(WILL), immune(immunity::SLOW), Struck::Slow(ms)),
            on_hit::ABILITY_DRAIN => (
                100,
                Some(REFLEX),
                mind || immune(immunity::ABILITY_DECREASE),
                Struck::Drain(on_hit.param),
            ),
            on_hit::POISON => (
                100,
                None,
                immune(immunity::POISON),
                Struck::Poison(on_hit.param),
            ),
            on_hit::SLAY_RACE => (
                timed,
                Some(FORT),
                immune(immunity::DEATH) || target.race != on_hit.param,
                Struck::Death,
            ),
            on_hit::DEATH => (100, None, immune(immunity::DEATH), Struck::Death),
            on_hit::KNOCKDOWN => (
                100,
                Some(FORT),
                immune(immunity::KNOCKDOWN),
                Struck::Knockdown,
            ),
            _ => continue,
        };
        let missed = match share {
            1000.. => rng.below(100) >= u32::from(chance),
            _ => rng.below(100 * 1000) >= u32::from(chance) * share,
        };
        if missed {
            continue;
        }
        let saved = save.is_some_and(|save| {
            let d20 = rng.below(book.interaction.checks.die) as i32 + 1;
            crate::combat::check(d20, target.save(save), i32::from(on_hit.dc))
        });
        if !saved && !blocked {
            struck.push(effect);
        }
    }
    struck
}

pub fn round_share(cadence_ms: u32, part: u16) -> u32 {
    round_share_with_rules(cadence_ms, part, &rules::DEFAULTS)
}

pub fn round_share_with_rules(cadence_ms: u32, part: u16, book: &rules::RuleBook) -> u32 {
    let round_ms = book.combat.timing.round_ms;
    ((u64::from(cadence_ms) * u64::from(part) + round_ms / 2) / round_ms).min(1000) as u32
}

pub fn feat_on_hits(
    attacker: &Sheet,
    weapon: &crate::combat::Weapon,
    target: &Sheet,
    fighter: &crate::combat::Fighter,
    (now, share): (u64, u32),
    rng: &mut crate::rng::SimRng,
) -> Vec<Struck> {
    feat_on_hits_with_rules(
        attacker,
        weapon,
        target,
        fighter,
        (now, share),
        rng,
        &rules::DEFAULTS,
    )
}

pub fn feat_on_hits_with_rules(
    attacker: &Sheet,
    weapon: &crate::combat::Weapon,
    target: &Sheet,
    fighter: &crate::combat::Fighter,
    (now, share): (u64, u32),
    rng: &mut crate::rng::SimRng,
    book: &rules::RuleBook,
) -> Vec<Struck> {
    use crate::combat::passive;
    const FORT: usize = 0;
    let level = i32::from(attacker.level);
    let mut struck = Vec::new();
    let entries = [
        (
            passive::echani_strike_knockdown_with_rules(&attacker.feats, weapon, book),
            book.feats.echani_strike.dc_base + level,
            immunity::KNOCKDOWN,
            Struck::Knockdown,
        ),
        (
            passive::repulsor_strike_slow_with_rules(&attacker.feats, weapon, book),
            book.feats.repulsor_strike.dc_base + level,
            immunity::SLOW,
            Struck::Slow(book.feats.repulsor_strike.rounds * book.combat.timing.round_ms),
        ),
    ];
    for (chance, dc, immune, effect) in entries {
        if chance == 0 {
            continue;
        }
        let missed = match share {
            1000.. => rng.below(100) >= u32::from(chance),
            _ => rng.below(100 * 1000) >= u32::from(chance) * share,
        };
        if missed {
            continue;
        }
        let d20 = rng.below(book.interaction.checks.die) as i32 + 1;
        let saved = crate::combat::check(d20, target.save(FORT), dc);
        if !saved && !fighter.effects.immune_to(immune, now) {
            struck.push(effect);
        }
    }
    struck
}

pub fn assassin_protocol_loss(
    attacker: &Sheet,
    target: &Sheet,
    remaining_hp: i32,
    share: u32,
    rng: &mut crate::rng::SimRng,
) -> i32 {
    assassin_protocol_loss_with_rules(attacker, target, remaining_hp, share, rng, &rules::DEFAULTS)
}

pub fn assassin_protocol_loss_with_rules(
    attacker: &Sheet,
    target: &Sheet,
    remaining_hp: i32,
    share: u32,
    rng: &mut crate::rng::SimRng,
    book: &rules::RuleBook,
) -> i32 {
    use crate::combat::passive;
    use crate::combat::sheet::flags;
    let assassin_protocols = &book.feats.assassin_protocols;
    const FORT: usize = 0;
    if remaining_hp <= 0 || target.flags & flags::PLOT != 0 {
        return 0;
    }
    let Some(divisor) = passive::assassin_protocol_divisor_with_rules(&attacker.feats, book) else {
        return 0;
    };
    let chance = u32::from(assassin_protocols.chance);
    let missed = match share {
        1000.. => rng.below(100) >= chance,
        _ => rng.below(100 * 1000) >= chance * share,
    };
    if missed {
        return 0;
    }
    let dc = assassin_protocols.dc_base + i32::from(attacker.level);
    let d20 = rng.below(book.interaction.checks.die) as i32 + 1;
    if crate::combat::check(d20, target.save(FORT), dc) {
        return 0;
    }
    let loss = remaining_hp / divisor;
    if target.flags & (flags::MIN_ONE_HP | flags::IMMORTAL) != 0 {
        loss.min(remaining_hp.saturating_sub(100).max(0))
    } else {
        loss
    }
}
