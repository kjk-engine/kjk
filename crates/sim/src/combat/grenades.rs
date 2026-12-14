//! Grenade affliction on a fighter (data types and physics live in [`sim_world::combat::grenades`]).

pub use sim_world::combat::grenades::*;

use crate::combat::Fighter;
use crate::combat::items::{self, Course, Poisoned};
use crate::combat::sheet::Ability;
use crate::snapshot::SimId;

pub fn afflict(
    fighter: &mut Fighter,
    secondary: Secondary,
    dc: Option<u8>,
    by: SimId,
    now: u64,
) -> bool {
    afflict_with_rules(fighter, secondary, dc, by, now, &rules::DEFAULTS)
}

pub fn afflict_with_rules(
    fighter: &mut Fighter,
    secondary: Secondary,
    dc: Option<u8>,
    by: SimId,
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    match secondary {
        Secondary::None => {}
        Secondary::Held(ms) => {
            let save = dc.map(|dc| crate::combat::force::HoldSave {
                index: 1,
                dc: i32::from(dc),
            });
            let kind = crate::combat::force::HoldKind::Combat(save);
            if !fighter.force.hold_with_rules(now, ms, kind, book) {
                return fighter.force.weary_with_rules(now, book);
            }
        }
        Secondary::Fear(ms) => {
            let save = dc.map(|dc| crate::combat::force::HoldSave {
                index: 1,
                dc: i32::from(dc),
            });
            let kind = crate::combat::force::HoldKind::Combat(save);
            if fighter.force.hold_with_rules(now, ms, kind, book) {
                fighter.force.hold = crate::script::effects::Hold::Fear;
            } else {
                return fighter.force.weary_with_rules(now, book);
            }
        }
        Secondary::Knockdown => fighter.knock_down(now, book.force.push.knockdown_ms),
        Secondary::Poison { .. }
            if fighter.effects.poison_immune(now) || fighter.pack.poison.is_some() => {}
        Secondary::Poison {
            points,
            every_ms,
            for_ms,
        } => {
            let course = Course {
                points,
                every_ms: every_ms as u32,
                for_ms: for_ms as u32,
                ..Course::default()
            };
            fighter.pack.poison = Some(Poisoned::new(by, course, now, None));
        }
        Secondary::Weaken { points, for_ms } => {
            fighter.pack.drained = (items::drain(Ability::Dexterity, points), now + for_ms);
        }
    }
    false
}
