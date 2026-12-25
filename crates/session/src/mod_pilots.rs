//! The functions of mods that think for AI pilots, AI gunners and missiles, as the catalogue of the
//! vehicles knows them (`mod_abi::pilots`). They only calculate, so every world and every thread
//! can ask them.

use std::sync::Arc;

use mod_abi::NO_ID;
use mod_abi::interop::method;
use mod_abi::pilots::{
    ChoiceRow, GuideRow, GunnerRow, MOST_PREY_OF_GUNNER, PreyRow, choice, choice_state,
};
use sim_core::SimId;
use sim_world::craft::{Cargo, Choice};
use vehicle_api::{
    ChoiceAsk, ChoiceModel, Guided, GuidedMissile, GunnerView, MissileGuide, Prey, TurretPolicy,
};
use wasm_host::GuestPool;

use crate::mod_plugins::kept;

// A module knows the choices by the numbers in `mod_abi`.
const _: () = {
    assert!(choice::FIGHT == Choice::Fight as u32);
    assert!(choice::FLEE == Choice::Flee as u32);
    assert!(choice::DROP_CARGO == Choice::DropCargo as u32);
    assert!(choice::SURRENDER == Choice::Surrender as u32);
    assert!(choice::CALL_FOR_HELP == Choice::CallForHelp as u32);
    assert!(choice::BY_RECORD as usize == Choice::ALL.len());
};

fn number_of(id: Option<SimId>) -> u32 {
    id.map_or(NO_ID, |id| id.0)
}

/// The name by which the records of a game know the function `name` of the mod `mod_id`, and the
/// number by which the module knows it.
fn names(mod_id: &str, name: &str) -> (&'static str, u32) {
    (kept(&format!("{mod_id}:{name}")), method(name))
}

/// `kjk_pilot_decide`. A pilot does what its record says when the call fails.
pub(crate) struct ModChoices {
    id: &'static str,
    number: u32,
    guests: Arc<GuestPool>,
}

impl ModChoices {
    pub(crate) fn new(mod_id: &str, name: &str, guests: Arc<GuestPool>) -> Self {
        let (id, number) = names(mod_id, name);
        Self { id, number, guests }
    }
}

impl ChoiceModel for ModChoices {
    fn id(&self) -> &str {
        self.id
    }

    fn choose(&self, asked: &[ChoiceAsk<'_>], out: &mut [Option<Choice>]) {
        let row = |ask: &ChoiceAsk<'_>| {
            let now = &ask.now;
            let states = [
                (choice_state::CARGO, now.cargo == Cargo::Own),
                (choice_state::LOOT, now.cargo == Cargo::Loot),
                (choice_state::FRIENDS, now.has_friends),
                (choice_state::CALLED, now.has_called),
            ];
            let state = states.into_iter().filter(|(_, is_so)| *is_so);
            ChoiceRow {
                pilot: ask.pilot.id.0,
                choices: self.number,
                now: now.now as u32,
                hull: now.hull,
                odds: now.odds,
                speed: now.speed,
                state: state.fold(0, |bits, (bit, _)| bits | bit),
            }
        };
        let rows: Vec<ChoiceRow> = asked.iter().map(row).collect();
        for (out, answer) in out.iter_mut().zip(self.guests.choices(&rows)) {
            *out = answer.and_then(|answer| Choice::ALL.get(answer as usize).copied());
        }
    }
}

/// `kjk_turret_choose`.
pub(crate) struct ModPolicy {
    id: &'static str,
    number: u32,
    guests: Arc<GuestPool>,
    /// What gunners do when the call fails.
    usual: Option<Arc<dyn TurretPolicy>>,
}

impl ModPolicy {
    pub(crate) fn new(
        mod_id: &str,
        name: &str,
        guests: Arc<GuestPool>,
        usual: Option<Arc<dyn TurretPolicy>>,
    ) -> Self {
        let (id, number) = names(mod_id, name);
        Self {
            id,
            number,
            guests,
            usual,
        }
    }

    fn row(&self, view: &GunnerView<'_>) -> (GunnerRow, Vec<PreyRow>) {
        let mut found: Vec<&Prey> = view.found.iter().collect();
        if found.len() > MOST_PREY_OF_GUNNER {
            found.sort_by(|a, b| a.far_share.total_cmp(&b.far_share).then(a.id.cmp(&b.id)));
            found.truncate(MOST_PREY_OF_GUNNER);
            found.sort_unstable_by_key(|prey| prey.id);
        }
        let prey = found.into_iter().map(|prey| PreyRow {
            craft: prey.id.0,
            far_share: prey.far_share,
            hull_share: prey.hull_share,
            attacks_us: u32::from(prey.attacks_us),
        });
        let gunner = GunnerRow {
            gunner: view.gunner.0,
            policy: self.number,
            craft: view.own.0,
            now: number_of(view.now),
            ..GunnerRow::default()
        };
        (gunner, prey.collect())
    }
}

impl TurretPolicy for ModPolicy {
    fn id(&self) -> &'static str {
        self.id
    }

    fn choose(&self, view: &GunnerView<'_>) -> Option<SimId> {
        self.choose_all(std::slice::from_ref(view)).pop().flatten()
    }

    fn choose_all(&self, asked: &[GunnerView<'_>]) -> Vec<Option<SimId>> {
        // Without an enemy there is nothing to choose, so the module is not asked.
        let has_choice = |view: &&GunnerView<'_>| !view.found.is_empty();
        let rows: Vec<_> = (asked.iter().filter(has_choice))
            .map(|view| self.row(view))
            .collect();
        let mut answers = self.guests.gunners(&rows).into_iter();
        let pick = |view: &GunnerView<'_>| {
            if !has_choice(&view) {
                return None;
            }
            match answers.next().flatten() {
                Some(NO_ID) => None,
                Some(id) => Some(SimId(id)),
                None => self.usual.as_ref()?.choose(view),
            }
        };
        asked.iter().map(pick).collect()
    }
}

/// `kjk_missile_guide`. A missile does what its record says when the call fails.
pub(crate) struct ModGuide {
    id: &'static str,
    number: u32,
    guests: Arc<GuestPool>,
}

impl ModGuide {
    pub(crate) fn new(mod_id: &str, name: &str, guests: Arc<GuestPool>) -> Self {
        let (id, number) = names(mod_id, name);
        Self { id, number, guests }
    }
}

impl MissileGuide for ModGuide {
    fn id(&self) -> &str {
        self.id
    }

    fn guide(
        &self,
        now_ms: u64,
        msec: u32,
        missiles: &[GuidedMissile<'_>],
        out: &mut [Option<Guided>],
    ) {
        let rows = missiles.iter().map(|missile| GuideRow {
            guidance: missile.record.0,
            missile: missile.id.0,
            guide: self.number,
            shooter: missile.shooter.0,
            target: number_of(missile.target),
            age_ms: missile.age_ms,
            to: missile.to,
            vel: missile.vel,
            target_vel: missile.target_vel,
            turn_deg_s: missile.guidance.turn_deg_s,
            seeker_deg: missile.guidance.seeker_deg,
        });
        let rows: Vec<GuideRow> = rows.collect();
        let answers = self.guests.guides((now_ms, msec), &rows);
        for (out, answer) in out.iter_mut().zip(answers) {
            *out = answer.map(|answer| match answer.is_lost {
                0 => Guided::Toward(answer.way),
                _ => Guided::Lost,
            });
        }
    }
}
