//! The parts of a profile's mods that work on the campaign: the systems that run at a fixed
//! rate, the campaign tables, the encounters and the rules of the session.

use std::collections::BTreeMap;
use std::sync::Arc;

use record::{BetweenGroups, ModuleMoves, ReputationOwner, SystemSection, TableKey, TableValue};
use sim::hooks::{ModEncounter, ModHooks as _};
use sim_core::TransitionRule;
use sim_core::campaign::{
    AbsentRule, Belonging, ClockRule, Conversations, DefeatRule, GuestPlays, HelperRule, Newcomers,
    PauseRule, SessionRules,
};
use sim_core::faction::Regard;
use sim_core::tables::{KeyKind, RowSize, TableSpec, check_specs};

use crate::mod_hooks::ProfileMods;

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
    /// The mods whose code works only while one area is active.
    pub one_area: Vec<String>,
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
        credits: owner(session.credits),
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
        purse_rank: session.purse_rank.and_then(|rank| i16::try_from(rank).ok()),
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
        if manifest.needs_one_area() {
            self.one_area.push(id.clone());
        }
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
            let own_credits = rules.credits == Belonging::Character;
            let flags = [own_credits, fixed_clock].map(u8::from);
            line(&["session", id, &format!("{approval} {flags:?}")]);
            // The hash of a profile without these rules stays the same.
            let own = (rules.reputation, rules.players, rules.attack_mark_ms);
            let none = SessionRules::default();
            if own != (none.reputation, none.players, none.attack_mark_ms) {
                line(&["factions", &format!("{own:?}")]);
            }
            // Whatever else a project decides, all of it at once.
            let known = SessionRules {
                credits: match own_credits {
                    true => rules.credits,
                    false => none.credits,
                },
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
                line(&["rules", &form_of(rules)]);
            }
        }
    }
}

/// The rules as the hash of a profile has them. Credits had two owners at first, and a profile
/// with one of these keeps its hash.
fn form_of(rules: &SessionRules) -> String {
    let (now, was) = match rules.credits {
        Belonging::Group => ("{ credits: Group,", "{ own_credits: false,"),
        Belonging::Character => ("{ credits: Character,", "{ own_credits: true,"),
        Belonging::World => return format!("{rules:?}"),
    };
    format!("{rules:?}").replacen(now, was, 1)
}

fn owner(of: ReputationOwner) -> Belonging {
    match of {
        ReputationOwner::Group => Belonging::Group,
        ReputationOwner::Character => Belonging::Character,
        ReputationOwner::World => Belonging::World,
    }
}

/// The length of a tick in the trials.
pub(crate) const TICK_MS: u32 = 8;

/// A library without a script. The code of mods runs only where there is one.
pub(crate) fn no_scripts() -> Result<sim::script::Library, String> {
    let catalog = script_ncs::catalog::Catalog::parse("").map_err(|why| why.to_string())?;
    Ok(sim::script::Library::new(
        catalog,
        BTreeMap::new(),
        Default::default(),
    ))
}

/// An empty area with one player, in which the code of `mods` runs.
pub(crate) fn empty_area(mods: &Arc<ProfileMods>) -> Result<sim::SimWorld, String> {
    let level = sim::determinism::proving_ground()
        .with_scripts(no_scripts()?)
        .with_stage_plugins(Vec::new())
        .with_mods(Some(mods.clone()));
    sim::SimWorld::new(sim::WorldConfig::one_seat(), level)
        .map_err(|why| format!("The mods cannot be tried: {why}"))
}

/// Gives the player in an empty area one row of each synced component of `mods`, and runs the
/// area for a moment. Every byte of a row is 1, so a point in time is far away and a countdown
/// is long. Gives a warning for each component that changes in every tick, and for each mod that
/// changes too many bytes in a second. `kjk mod check` shows them. A component that is not for
/// characters is not tried.
pub fn components_tried(mods: &Arc<ProfileMods>) -> Result<Vec<String>, String> {
    use sim_core::hooks::{ComponentSize, ComponentSync, EntityKind};
    const TICKS: u64 = 2 * 1_000 / TICK_MS as u64;

    let mut hooks = mods.hooks();
    let synced: Vec<_> = (hooks.components.drain(..))
        .filter(|of| of.sync == ComponentSync::AllPeers)
        .filter(|of| {
            let kinds = hooks.component_kinds.get(&(of.mod_index, of.local_index));
            kinds.is_none_or(|kinds| kinds.has(EntityKind::Character))
        })
        .collect();
    if synced.is_empty() {
        return Ok(Vec::new());
    }
    let mut world = empty_area(mods)?;
    let mut input = sim::TickInput::default();
    input.insert(sim::Seat(0), sim::Command::default());
    world.advance_only(1, &input, TICK_MS, sim::StepReason::Authority);
    let first = world.snapshot();
    let player = (first.body(sim::Seat(0)))
        .ok_or("The empty area has no player")?
        .id;
    let tables = world.mod_components_mut();
    for of in &synced {
        let bytes = match of.size {
            ComponentSize::Fixed(bytes) | ComponentSize::Variable(bytes) => usize::from(bytes),
        };
        if let Some(table) = tables.index_of(of.mod_index, of.local_index) {
            tables.set(table, player, vec![1; bytes]);
        }
    }
    for tick in 2..=TICKS {
        world.advance_only(tick, &input, TICK_MS, sim::StepReason::Authority);
    }
    let costs = world.mod_costs();
    Ok(costs.iter().flat_map(sync_warnings).collect())
}

/// What is wrong with the changes of a mod's synced components.
fn sync_warnings(cost: &sim::events::ModCost) -> Vec<String> {
    use sim::events::MOST_CHANGED_BYTES_PER_SECOND;
    let (id, synced) = (&cost.mod_id, &cost.synced);
    let restless = synced.every_tick.iter().map(|component| {
        format!(
            "{id}: the synced component \"{component}\" changes in every tick, so the game sends it to every player again and again. Store the time at which something ends instead of a number that counts, or keep the number in an `authority_only` component with a `mirror`"
        )
    });
    let large = (synced.over > 0).then(|| {
        format!(
            "{id}: the synced components changed {} bytes in one second for one character. A mod should change at most {MOST_CHANGED_BYTES_PER_SECOND} bytes in a second for all entities together",
            synced.most
        )
    });
    restless.chain(large).collect()
}

/// The functions of a system.
pub(crate) const OF_SYSTEMS: [&str; 2] = [
    mod_abi::campaign::EXPORT_SYSTEM_TICK,
    mod_abi::campaign::EXPORT_TIME_ADVANCE,
];

/// Runs the systems of `mods` for some periods in an empty area with one player, and then after
/// a skip of a day. Gives a warning for each one that fails, that is late or that uses more than
/// half of a limit. `kjk mod check` shows them. A profile without systems is not run.
pub fn tried(mods: &Arc<ProfileMods>) -> Result<Vec<String>, String> {
    use sim_core::systems::Cadence;
    /// The ticks after the skip of time.
    const AFTER_SKIP: u64 = 100;

    let systems = mods.hooks().systems;
    let periods = systems.iter().filter_map(|system| system.cadence.period());
    let ticks = 2 * periods.max().unwrap_or(0) + 1;
    if systems.is_empty() {
        return Ok(Vec::new());
    }
    let mut world = empty_area(mods)?;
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
        let calls = cadence.calls();
        // `mod_trials::calls_tried` tells of the other functions.
        let mut of_system = cost.heavy.clone();
        of_system.retain(|function, _| OF_SYSTEMS.contains(function));
        for text in sim_core::costs::heavy_calls(&of_system) {
            let way = match calls {
                1 => "Do less in one call, or choose a slower cadence",
                _ => "Go on in the next call (`SYSTEM_MORE`)",
            };
            warnings.push(format!("{id}: {text}. {way}"));
        }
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
