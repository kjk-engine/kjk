//! Active saber sweep debt types carried on `Fighter`.

use sim_core::SimId;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use super::Move;
use crate::combat::damage;
use crate::math::Vec3;
use crate::{read_fixed, write_fixed};

/// Most bodies one attack keeps count of.
pub const CONTACTS: usize = 4;

/// A blade back in a body within this long of leaving it is the same pass
/// (ms), in a move of several (`Swing::pass_share`).
pub const PASS_GAP_MS: u64 = rules::sabers::sweep::PASS_GAP_MS;

/// One pass of a move of several swings is worth up to this many blows
/// (thousandths; `Swing::pass_share`).
pub const PASS_BLOWS: u32 = rules::sabers::sweep::PASS_BLOWS;

/// A move of several swings pays up to this many rolls in all
/// (thousandths; `Swing::budget`).
pub const SEVERAL_BUDGET: u32 = rules::sabers::sweep::SEVERAL_BUDGET;

/// A body an attack is cutting, or has cut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    pub victim: SimId,
    pub pending: f32,
    pub delivered: u16,
    pub touched_ms: u64,
    pub point: Vec3,
    pub direction: Vec3,
    pub turned: bool,
    pub drawn: bool,
}

impl Contact {
    /// The share of a roll this contact is owed, if any (thousandths).
    #[inline]
    pub fn due_share(&self, pay: Pay) -> Option<u16> {
        self.due_share_with_rules(pay, &rules::DEFAULTS)
    }

    #[inline]
    pub fn due_share_with_rules(&self, pay: Pay, book: &rules::RuleBook) -> Option<u16> {
        if self.pending <= 0.0 {
            return None;
        }
        let sweep = &book.sabers.sweep;
        let pass = u32::from(pay.pass);
        let least = if self.delivered == 0 || pay.several {
            (sweep.least_share * pass / 1000).max(1)
        } else {
            1
        };
        let share = ((self.pending / sweep.nominal * pass as f32) as u32)
            .clamp(least, pass)
            .min(u32::from(pay.budget.saturating_sub(self.delivered))) as u16;
        (share > 0).then_some(share)
    }
}

/// What a swing pays a body (thousandths of a roll).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pay {
    pub pass: u16,
    pub budget: u16,
    pub several: bool,
}

impl Pay {
    /// A single swing's: one roll, all of it at once.
    pub const ONE: Pay = Pay {
        pass: 1000,
        budget: 1000,
        several: false,
    };
}

/// The moves whose blade passes through a body in front of it more than
/// once (`kjk combat duel --only multi_swings`): the katas, the butterflies,
/// the spins and the two-bladed jump attacks.
#[inline]
fn several_swings(saber_move: Move) -> bool {
    saber_move.kata()
        || matches!(
            saber_move,
            Move::BUTTERFLY_LEFT
                | Move::BUTTERFLY_RIGHT
                | Move::SPINATTACK
                | Move::SPINATTACK_DUAL
                | Move::JUMPATTACK_DUAL
                | Move::JUMPATTACK_STAFF_LEFT
                | Move::JUMPATTACK_STAFF_RIGHT
        )
}

/// The attack under way and what it owes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Swing {
    pub saber_move: Move,
    pub flip: bool,
    pub cadence_ms: u32,
    pub struck_ms: u64,
    pub contacts: [Option<Contact>; CONTACTS],
}

impl Swing {
    pub fn begin(
        last: &Swing,
        saber_move: Move,
        flip: bool,
        hold_ms: u32,
        whole_ms: u32,
        now: u64,
    ) -> Swing {
        Self::begin_scaled(last, saber_move, flip, hold_ms, whole_ms, now, 1000)
    }

    pub fn begin_scaled(
        last: &Swing,
        saber_move: Move,
        flip: bool,
        hold_ms: u32,
        whole_ms: u32,
        now: u64,
        swing_time_permille: u32,
    ) -> Swing {
        let permille = match swing_time_permille {
            0 => 1000,
            value => u64::from(value),
        };
        let unscale = |ms: u64| {
            if permille == 1000 {
                ms
            } else {
                ms.saturating_mul(1000) / permille
            }
        };
        let hold = if hold_ms == 0 {
            0
        } else {
            unscale(u64::from(hold_ms)).max(1)
        };
        let (cadence_ms, struck_ms) = if saber_move.attack() {
            let since = match last.struck_ms {
                0 => u64::MAX,
                then => unscale(now.saturating_sub(then)),
            };
            (since.min(u64::from(whole_ms)).max(hold) as u32, now)
        } else {
            (hold as u32, last.struck_ms)
        };
        Swing {
            saber_move,
            flip,
            cadence_ms,
            struck_ms,
            contacts: [None; CONTACTS],
        }
    }

    #[inline]
    pub fn pass_share(&self) -> u16 {
        self.pass_share_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    pub fn pass_share_with_rules(&self, book: &rules::RuleBook) -> u16 {
        if !several_swings(self.saber_move) {
            return 1000;
        }
        let whole =
            u64::from(damage::whole_cadence_ms(book)) * u64::from(book.sabers.sweep.pass_blows);
        (whole / u64::from(self.cadence_ms.max(1))).min(1000) as u16
    }

    #[inline]
    pub fn budget(&self) -> u16 {
        self.budget_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    pub fn budget_with_rules(&self, book: &rules::RuleBook) -> u16 {
        if several_swings(self.saber_move) {
            book.sabers.sweep.several_budget as u16
        } else {
            1000
        }
    }

    #[inline]
    pub fn pay(&self) -> Pay {
        self.pay_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    pub fn pay_with_rules(&self, book: &rules::RuleBook) -> Pay {
        if !several_swings(self.saber_move) {
            return Pay::ONE;
        }
        Pay {
            pass: self.pass_share_with_rules(book),
            budget: self.budget_with_rules(book),
            several: true,
        }
    }

    #[inline]
    pub fn due_share(&self, contact: &Contact) -> Option<u16> {
        self.due_share_with_rules(contact, &rules::DEFAULTS)
    }

    #[inline]
    pub fn due_share_with_rules(&self, contact: &Contact, book: &rules::RuleBook) -> Option<u16> {
        contact.due_share_with_rules(self.pay_with_rules(book), book)
    }

    #[inline]
    pub fn is(&self, saber_move: Move, flip: bool) -> bool {
        self.saber_move == saber_move && self.flip == flip
    }

    pub fn contact(
        &mut self,
        victim: SimId,
        point: Vec3,
        direction: Vec3,
        now: u64,
    ) -> Option<&mut Contact> {
        let at = (self.contacts.iter())
            .position(|c| c.is_some_and(|c| c.victim == victim))
            .or_else(|| self.contacts.iter().position(Option::is_none))?;
        Some(self.contacts[at].get_or_insert(Contact {
            victim,
            pending: 0.0,
            delivered: 0,
            touched_ms: now,
            point,
            direction,
            turned: false,
            drawn: false,
        }))
    }

    pub fn touch(&mut self, victim: SimId, worth: f32, point: Vec3, direction: Vec3, now: u64) {
        if let Some(contact) = self.contact(victim, point, direction, now)
            && !contact.turned
        {
            if contact.pending == 0.0 {
                contact.point = point;
                contact.direction = direction;
            }
            contact.pending += worth;
            contact.touched_ms = now;
        }
    }

    pub fn turn(&mut self, victim: SimId, point: Vec3, now: u64) {
        if let Some(contact) = self.contact(victim, point, [0.0; 3], now) {
            contact.turned = true;
            contact.drawn = true;
            contact.pending = 0.0;
        }
    }

    pub fn pass(&mut self, victim: SimId, point: Vec3, now: u64) {
        self.touch(victim, 0.0, point, [0.0; 3], now);
        if let Some(contact) = self.contact(victim, point, [0.0; 3], now) {
            contact.drawn = true;
        }
    }

    #[inline]
    pub fn verdict(&self, victim: SimId) -> Option<bool> {
        (self.contacts.iter().flatten())
            .find(|c| c.victim == victim && c.drawn)
            .map(|c| c.turned)
    }

    #[inline]
    pub fn has_hurt(&self, victim: SimId) -> bool {
        (self.contacts.iter().flatten()).any(|c| c.victim == victim && c.delivered > 0)
    }

    pub fn drop_pending(&mut self, victim: SimId) {
        for contact in self.contacts.iter_mut().flatten() {
            if contact.victim == victim {
                contact.pending = 0.0;
            }
        }
    }

    pub fn due(&mut self, now: u64, ending: bool) -> Vec<Delivery> {
        self.due_with_rules(now, ending, &rules::DEFAULTS)
    }

    pub fn due_with_rules(
        &mut self,
        now: u64,
        ending: bool,
        book: &rules::RuleBook,
    ) -> Vec<Delivery> {
        self.due_with_early(now, ending, book, |_, _| false)
    }

    pub fn due_with_early(
        &mut self,
        now: u64,
        ending: bool,
        book: &rules::RuleBook,
        mut early: impl FnMut(&Contact, u16) -> bool,
    ) -> Vec<Delivery> {
        let (cadence_ms, pay) = (self.cadence_ms, self.pay_with_rules(book));
        let gap_ms = if pay.several {
            book.sabers.sweep.pass_gap_ms
        } else {
            0
        };
        let mut out = Vec::new();
        for contact in self.contacts.iter_mut().flatten() {
            let left = ending || contact.touched_ms + gap_ms < now;
            let due = contact.due_share_with_rules(pay, book);
            let Some(share) = due else {
                if left {
                    contact.pending = 0.0;
                }
                continue;
            };
            let is_early = !left && early(contact, share);
            if !left && !is_early {
                continue;
            }
            contact.pending = 0.0;
            // On a single-swing early lethal delivery, spend the swing's full
            // budget so the same swing can never double-hit if a hook reduces damage.
            contact.delivered = if is_early && !pay.several {
                pay.budget
            } else {
                contact.delivered.saturating_add(share)
            };
            out.push(Delivery {
                victim: contact.victim,
                share,
                point: contact.point,
                direction: contact.direction,
                cadence_ms,
            });
        }
        out
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u8(self.saber_move as u8);
        out.u8(u8::from(self.flip));
        out.u32(self.cadence_ms);
        out.u64(self.struck_ms);
        for contact in &self.contacts {
            write_fixed(out, contact.as_ref(), &BLANK_CONTACT, |c, out| {
                out.u32(c.victim.0);
                out.f32(c.pending);
                out.u16(c.delivered);
                out.u64(c.touched_ms);
                for value in c.point.iter().chain(&c.direction) {
                    out.f32(*value);
                }
                out.u8(u8::from(c.turned));
                out.u8(u8::from(c.drawn));
            });
        }
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Swing, DecodeError> {
        let at = input.at();
        let saber_move =
            Move::from_index(u16::from(input.u8()?)).ok_or(input.invalid("swing move", at))?;
        let at = input.at();
        let flip = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("swing flip", at)),
        };
        let cadence_ms = input.u32()?;
        let struck_ms = input.u64()?;
        let mut contacts = [None; CONTACTS];
        for slot in &mut contacts {
            *slot = read_fixed(
                input,
                &BLANK_CONTACT,
                |input| {
                    let victim = SimId(input.u32()?);
                    let pending = input.f32()?;
                    let delivered = input.u16()?;
                    let touched_ms = input.u64()?;
                    let mut values = [0.0f32; 6];
                    for value in &mut values {
                        *value = input.f32()?;
                    }
                    let turned = input.u8()? != 0;
                    let drawn = input.u8()? != 0;
                    Ok(Contact {
                        victim,
                        pending,
                        delivered,
                        touched_ms,
                        point: [values[0], values[1], values[2]],
                        direction: [values[3], values[4], values[5]],
                        turned,
                        drawn,
                    })
                },
                "contact flag",
            )?;
        }
        Ok(Swing {
            saber_move,
            flip,
            cadence_ms,
            struck_ms,
            contacts,
        })
    }
}

const BLANK_CONTACT: Contact = Contact {
    victim: SimId(0),
    pending: 0.0,
    delivered: 0,
    touched_ms: 0,
    point: [0.0; 3],
    direction: [0.0; 3],
    turned: false,
    drawn: false,
};

/// A delivery: `victim` takes `share` thousandths of a roll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Delivery {
    pub victim: SimId,
    pub share: u16,
    pub point: Vec3,
    pub direction: Vec3,
    pub cadence_ms: u32,
}

/// The horizontal yaw from `from` to `to` in degrees within `(-180, 180]`.
#[inline]
pub fn yaw_to(from: Vec3, to: Vec3) -> f32 {
    super::blades::normalize_180(crate::math::atan2_deg(to[1] - from[1], to[0] - from[0]))
}
