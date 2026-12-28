//! The parts of a profile's mods that work on the campaign: the systems that run at a fixed
//! rate, the campaign tables, the encounters and the rules of the session.

use std::collections::BTreeMap;

use record::{BetweenGroups, ModuleMoves, ReputationOwner, SystemSection, TableKey, TableValue};
use sim::hooks::ModEncounter;
use sim_core::TransitionRule;
use sim_core::campaign::{
    AbsentRule, Belonging, ClockRule, Conversations, DefeatRule, GuestPlays, HelperRule, Newcomers,
    PauseRule, SessionRules,
};
use sim_core::faction::Regard;
use sim_core::tables::{KeyKind, RowSize, TableSpec, check_specs};

/// What the mods of a profile declare for the campaign.
#[derive(Clone, Debug, Default)]
pub struct Campaign {
    /// `[wasm.system]` of each mod, by its `sim_mod_index`.
    pub systems: BTreeMap<u32, SystemSection>,
    /// The components of `[wasm.actors]` of each mod, by its `sim_mod_index`.
    pub actors: BTreeMap<u32, Vec<u16>>,
    /// In the load order of the mods.
    pub tables: Vec<TableSpec>,
    /// In the load order of the mods.
    pub encounters: Vec<ModEncounter>,
    /// `[session]` with the mod that has it.
    pub session: Option<(String, SessionRules)>,
}

/// The rules of the project among mods with these manifests, without loading the mods. A lobby
/// needs them before there is a world. No project gives the rules of KOTOR.
pub fn session_rules<'a>(mods: impl IntoIterator<Item = &'a record::ModManifest>) -> SessionRules {
    let mut sections = mods.into_iter().map(|manifest| &manifest.campaign.session);
    let section = sections.find_map(|section| section.as_ref());
    section.map_or_else(SessionRules::default, rules_of)
}

/// What the section `[session]` of a mod says.
fn rules_of(session: &record::SessionSection) -> SessionRules {
    SessionRules {
        own_credits: session.own_credits,
        approval_ms: session.trade_approval_s.map(|seconds| seconds * 1000),
        clock: match session.clock {
            record::ClockRule::Free => ClockRule::Free,
            record::ClockRule::Agreed => ClockRule::Agreed,
            record::ClockRule::Fixed => ClockRule::Fixed,
        },
        reputation: owner(session.reputation),
        players: match session.players {
            BetweenGroups::Friends => Regard::Friend,
            BetweenGroups::Neutral => Regard::Neutral,
            BetweenGroups::Enemies => Regard::Enemy,
        },
        attack_mark_ms: session.attack_mark_s.map(|seconds| seconds * 1000),
        seats: session.seats.and_then(|seats| u8::try_from(seats).ok()),
        guests: match session.guests {
            record::GuestPlays::Companion => GuestPlays::Companion,
            record::GuestPlays::Character => GuestPlays::Character,
            record::GuestPlays::Nobody => GuestPlays::Nobody,
        },
        items: owner(session.items),
        experience: owner(session.experience),
        conversations: match session.conversations {
            record::Conversations::Gather => Conversations::Gather,
            record::Conversations::StopPlace => Conversations::StopPlace,
            record::Conversations::Private => Conversations::Private,
        },
        pause: match session.pause {
            record::PauseRule::Anyone => PauseRule::Anyone,
            record::PauseRule::Host => PauseRule::Host,
            record::PauseRule::Nobody => PauseRule::Nobody,
        },
        defeat: match session.defeat {
            record::DefeatRule::LoadSave => DefeatRule::LoadSave,
            record::DefeatRule::SafePlace => DefeatRule::SafePlace,
            record::DefeatRule::Script => DefeatRule::Script,
        },
        absent: match session.absent {
            record::AbsentRule::Stays => AbsentRule::Stays,
            record::AbsentRule::Disappears => AbsentRule::Disappears,
            record::AbsentRule::SleepsAboard => AbsentRule::SleepsAboard,
            record::AbsentRule::Companion => AbsentRule::Companion,
        },
        new_module: match session.new_module {
            ModuleMoves::Everybody => TransitionRule::Everybody,
            ModuleMoves::Place => TransitionRule::CallersCell,
            ModuleMoves::Group => TransitionRule::CallersGroup,
        },
        save_every_ms: session.save_every_min.map(|minutes| minutes * 60_000),
        newcomers: session.newcomers.map(|newcomers| Newcomers {
            items: newcomers.items,
            most_credits: newcomers.credits,
        }),
        helpers: match session.helpers {
            record::HelperRule::Free => HelperRule::Free,
            record::HelperRule::Joins => HelperRule::Joins,
            record::HelperRule::Refused => HelperRule::Refused,
        },
        needs_consent: session.needs_consent,
    }
}

impl Campaign {
    /// Adds what the mod with this manifest declares. Two mods with a `[session]` section are
    /// refused, because a session has one set of rules.
    pub(crate) fn add(
        &mut self,
        manifest: &record::ModManifest,
        load_index: u32,
    ) -> Result<(), String> {
        let (id, sections) = (&manifest.id, &manifest.campaign);
        if let Some(system) = &sections.system {
            self.systems.insert(load_index, system.clone());
        }
        if !sections.actors.is_empty() {
            self.actors.insert(load_index, sections.actors.clone());
        }
        let tables = sections.tables.iter().map(|table| TableSpec {
            mod_id: id.clone(),
            name: table.name.clone(),
            key: match table.key {
                TableKey::U64 => KeyKind::U64,
                TableKey::Text(most) => KeyKind::Text(most),
            },
            value: match table.value {
                TableValue::Fixed(bytes) => RowSize::Fixed(bytes),
                TableValue::Most(bytes) => RowSize::Most(bytes),
            },
            max_rows: table.max_rows,
        });
        self.tables.extend(tables);
        let encounters = sections.encounters.iter().map(|encounter| ModEncounter {
            mod_id: id.clone(),
            name: encounter.name.clone(),
            creatures: encounter.creatures.clone(),
            range_m: encounter.range_m,
        });
        self.encounters.extend(encounters);
        let Some(session) = &sections.session else {
            return Ok(());
        };
        if let Some((other, _)) = &self.session {
            return Err(format!(
                "The mods {other} and {id} both decide how a session works (`[session]` in `mod.toml`). Take one of them out of the profile."
            ));
        }
        let rules = rules_of(session);
        self.session = Some((id.clone(), rules));
        Ok(())
    }

    /// Checks what only the whole profile shows: the size of all tables together.
    pub(crate) fn check(&self) -> Result<(), String> {
        check_specs(&self.tables)
    }

    /// The templates of the creatures that the mods can bring into an area.
    pub fn creatures(&self) -> Vec<String> {
        let kinds = self.encounters.iter().flat_map(|of| &of.creatures);
        let mut names: Vec<String> = kinds.map(|(template, _)| template.clone()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.systems.is_empty()
            && self.actors.is_empty()
            && self.tables.is_empty()
            && self.encounters.is_empty()
            && self.session.is_none()
    }

    /// Adds everything here that decides how the simulation runs to the profile's digest.
    pub(crate) fn hash(&self, hasher: &mut blake3::Hasher) {
        let mut line = |parts: &[&str]| {
            for part in parts {
                hasher.update(&(part.len() as u64).to_le_bytes());
                hasher.update(part.as_bytes());
            }
        };
        for (index, system) in &self.systems {
            let flags = [system.run_in_dialogue, system.on_time_advance].map(u8::from);
            let numbers = format!("{index} {flags:?}");
            line(&["system", &numbers, &system.cadence]);
        }
        for (index, components) in &self.actors {
            line(&["actors", &format!("{index} {components:?}")]);
        }
        for table in &self.tables {
            let form = format!("{:?} {:?} {}", table.key, table.value, table.max_rows);
            line(&["table", &table.mod_id, &table.name, &form]);
        }
        for encounter in &self.encounters {
            let range = encounter.range_m.to_bits().to_string();
            line(&["encounter", &encounter.mod_id, &encounter.name, &range]);
            for (template, count) in &encounter.creatures {
                line(&["creatures", template, &count.to_string()]);
            }
        }
        if let Some((id, rules)) = &self.session {
            let approval = rules.approval_ms.map_or(0, u64::from);
            let fixed_clock = rules.clock == ClockRule::Fixed;
            let flags = [rules.own_credits, fixed_clock].map(u8::from);
            line(&["session", id, &format!("{approval} {flags:?}")]);
            // The hash of a profile without these rules stays the same.
            let own = (rules.reputation, rules.players, rules.attack_mark_ms);
            let none = SessionRules::default();
            if own != (none.reputation, none.players, none.attack_mark_ms) {
                line(&["factions", &format!("{own:?}")]);
            }
            // Whatever else a project decides, all of it at once.
            let known = SessionRules {
                own_credits: rules.own_credits,
                approval_ms: rules.approval_ms,
                reputation: rules.reputation,
                players: rules.players,
                attack_mark_ms: rules.attack_mark_ms,
                clock: if fixed_clock {
                    ClockRule::Fixed
                } else {
                    none.clock
                },
                ..none
            };
            if *rules != known {
                line(&["rules", &format!("{rules:?}")]);
            }
        }
    }
}

fn owner(of: ReputationOwner) -> Belonging {
    match of {
        ReputationOwner::Group => Belonging::Group,
        ReputationOwner::Character => Belonging::Character,
        ReputationOwner::World => Belonging::World,
    }
}

/// Runs the systems of `mods` for some periods in an empty area with one player, and then after
/// a skip of a day. Gives a warning for each one that fails, that is late or that uses more than
/// half of a limit. `kjk mod check` shows them. A profile without systems is not run.
pub fn tried(mods: crate::mod_hooks::ProfileMods) -> Result<Vec<String>, String> {
    use sim::hooks::ModHooks as _;
    use sim_core::systems::{Cadence, MOST_FUEL_OF_CALL};
    const TICK_MS: u32 = 8;
    /// The ticks after the skip of time.
    const AFTER_SKIP: u64 = 100;

    let systems = mods.hooks().systems;
    let periods = systems.iter().filter_map(|system| system.cadence.period());
    let ticks = 2 * periods.max().unwrap_or(0) + 1;
    if systems.is_empty() {
        return Ok(Vec::new());
    }
    let catalog = script_ncs::catalog::Catalog::parse("").map_err(|why| why.to_string())?;
    let library = sim::script::Library::new(catalog, BTreeMap::new(), Default::default());
    let level = sim::determinism::proving_ground()
        .with_scripts(library)
        .with_stage_plugins(Vec::new())
        .with_mods(Some(std::sync::Arc::new(mods)));
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level)
        .map_err(|why| format!("The systems cannot be tried: {why}"))?;
    for tick in 1..=ticks + AFTER_SKIP {
        let mut input = sim::TickInput::default();
        input.insert(sim::Seat(0), sim::Command::default());
        if tick == ticks {
            let seconds = 24 * 3_600;
            input.act(sim::Seat(0), sim::action::Action::SkipTime { seconds });
        }
        world.advance_only(tick, &input, TICK_MS, sim::StepReason::Authority);
    }
    let mut warnings = Vec::new();
    for cost in world.mod_costs() {
        let Some(system) = systems.iter().find(|of| of.mod_index == cost.mod_index) else {
            continue;
        };
        let (id, tally, cadence) = (&cost.mod_id, &cost.system, system.cadence);
        if let Some(fault) = &tally.last_fault {
            warnings.push(format!(
                "{id}: {} calls of the system failed in an empty area. The last one said: {fault}",
                tally.faults
            ));
        }
        if tally.late > 0 {
            warnings.push(format!(
                "{id}: the system was late {} times in an empty area. It needs too many calls for its cadence \"{}\"",
                tally.late,
                cadence.name()
            ));
        }
        if tally.most_fuel > MOST_FUEL_OF_CALL / 2 {
            warnings.push(format!(
                "{id}: a call of the system used {} units of fuel, and one call has {MOST_FUEL_OF_CALL}. Stay below half of it, and go on in the next call (`SYSTEM_MORE`)",
                tally.most_fuel
            ));
        }
        let calls = cadence.calls();
        if cadence != Cadence::EveryTick && tally.most_calls > calls / 2 {
            warnings.push(format!(
                "{id}: the system needs {} calls for one period, and the cadence \"{}\" has {calls}. Stay below half of them",
                tally.most_calls,
                cadence.name()
            ));
        }
    }
    Ok(warnings)
}
