//! The grab with bare hands under the Advanced rules (`world::grapples`):
//! its roll, and the hold two characters are in while a grapple finisher
//! plays (`Grapple`, carried by each fighter).
//!
//! kjk has no roll to hit (a blow always lands, and the chance to hit
//! scales its damage), so the grab has a roll of its own, as KOTOR's
//! attack: a d20 plus the grabber's melee attack bonus against the victim's
//! Defense (`damage::odds`, which counts Strength once). A victim below
//! `HURT_BELOW_PCT` of its health counts its Defense `HURT_DEFENCE` lower,
//! any other `HEALTHY_DEFENCE` higher, so a grab is a finishing move. A
//! natural 20 always holds and a natural 1 always misses.

use crate::combat::sheet::{Ability, Sheet, feats};
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer};

/// Fortitude save DC for a bare-handed grab: `10 + level / 2 + STR modifier +
/// Unarmed Specialist ranks`.
pub fn grab_save_dc(attacker: &Sheet) -> i32 {
    10 + i32::from(attacker.level) / 2
        + attacker.modifier(Ability::Strength)
        + i32::from(attacker.feats.count(&feats::UNARMED_SPECIALIST))
}

/// Whether `target` resists `attacker`'s grab on a Fortitude save roll `d20`
/// (1 to 20). A natural 20 always resists and a natural 1 never does. An
/// `opening` (staggered, tired, hurt, or grabbed from behind) lowers the
/// target's save by `duel.grab.opening_penalty` (non-stacking).
pub fn grab_resisted_with_rules(
    d20: i64,
    attacker: &Sheet,
    target: &Sheet,
    opening: bool,
    book: &rules::RuleBook,
) -> bool {
    match d20 {
        20.. => return true,
        ..=1 => return false,
        _ => {}
    }
    let penalty = if opening {
        book.duel.grab.opening_penalty
    } else {
        0
    };
    let save = i64::from(target.save(0)) - i64::from(penalty);
    d20 + save >= i64::from(grab_save_dc(attacker))
}

/// One side of a grapple: who holds or is held, which finisher plays
/// (1 to 3), whether this is the grabber, when (sim ms) the finisher began,
/// how many of its blows have landed, whether a blow would have killed the
/// victim (its death waits for the finisher to let it go), whether the
/// victim has been thrown and flies (the third finisher's end), and whether
/// this grab uses the full finisher damage cap (vs. healthy clinch).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grapple {
    pub partner: SimId,
    pub finisher: u8,
    pub grabber: bool,
    pub since: u64,
    pub blows: u8,
    pub dead: bool,
    pub flying: bool,
    pub finisher_cap: bool,
}

impl Grapple {
    /// The blank a fighter in no grapple writes in its place.
    pub(crate) const BLANK: Grapple = Grapple {
        partner: SimId(0),
        finisher: 0,
        grabber: false,
        since: 0,
        blows: 0,
        dead: false,
        flying: false,
        finisher_cap: false,
    };

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.partner.0);
        out.u8(self.finisher);
        out.u8(
            u8::from(self.grabber)
                | u8::from(self.dead) << 1
                | u8::from(self.flying) << 2
                | u8::from(self.finisher_cap) << 3,
        );
        out.u64(self.since);
        out.u8(self.blows);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Grapple, DecodeError> {
        let partner = SimId(input.u32()?);
        let at = input.at();
        let finisher = input.u8()?;
        if finisher > 3 {
            return Err(input.invalid("grapple finisher", at));
        }
        let at = input.at();
        let flags = input.u8()?;
        if flags > 0b1111 {
            return Err(input.invalid("grapple flags", at));
        }
        Ok(Grapple {
            partner,
            finisher,
            grabber: flags & 1 != 0,
            dead: flags & 2 != 0,
            flying: flags & 4 != 0,
            finisher_cap: flags & 8 != 0,
            since: input.u64()?,
            blows: input.u8()?,
        })
    }
}

#[cfg(feature = "probes")]
pub fn grab_probes() -> crate::probe::Checks {
    use crate::probe::check;

    let mut grabber = Sheet::commoner();
    grabber.level = 10;
    grabber.abilities[Ability::Strength as usize] = 16; // +3
    let dc_plain = grab_save_dc(&grabber); // 10 + 5 + 3 = 18

    let mut specialist = grabber;
    specialist.feats.insert(feats::UNARMED_SPECIALIST[0]);
    specialist.feats.insert(feats::UNARMED_SPECIALIST[1]);
    let dc_spec = grab_save_dc(&specialist); // 20

    let mut target = Sheet::commoner();
    target.saves[0] = 8; // Fortitude +8

    // Against DC 18 with +8 Fortitude: needs 10 without opening, 15 with opening (-5).
    let least = |opening: bool| {
        (1..=20)
            .find(|&d20| grab_resisted_with_rules(d20, &grabber, &target, opening, &rules::DEFAULTS))
            .unwrap_or(21)
    };
    let plain_need = least(false);
    let open_need = least(true);

    // Natural 20 always resists, natural 1 never resists.
    let mut weak = Sheet::commoner();
    weak.saves[0] = -20;
    let mut tank = Sheet::commoner();
    tank.saves[0] = 50;
    let twenty = grab_resisted_with_rules(20, &specialist, &weak, true, &rules::DEFAULTS);
    let one = grab_resisted_with_rules(1, &grabber, &tank, false, &rules::DEFAULTS);

    vec![
        (
            "dc_scales_with_half_level_str_and_specialist",
            check(
                dc_plain == 18 && dc_spec == 20,
                format!("dc_plain={dc_plain} (want 18), dc_spec={dc_spec} (want 20)"),
            ),
        ),
        (
            "opening_lowers_save_by_five",
            check(
                plain_need == 10 && open_need == 15,
                format!("plain needs {plain_need} (want 10), opening needs {open_need} (want 15)"),
            ),
        ),
        (
            "natural_twenty_and_one",
            check(
                twenty && !one,
                format!("natural 20 resists: {twenty}; natural 1 resists: {one}"),
            ),
        ),
    ]
}
