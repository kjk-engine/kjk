//! The messages page's combat log (render side, from the presented
//! snapshot): each event new to a character's ring (by sequence number)
//! told as a line: who struck whom for how much, a critical, a blade or a
//! bolt turned. The dialog log is `dialogue_view`'s.

use std::collections::BTreeMap;

use bevy::prelude::*;
pub use session::combat_mode::{decode_mod_combat_log_notice, format_mod_combat_log};
use sim::Instances;
use sim::combat::Outcome;
use sim::hooks::ModCombatLogEntry;
use ui::draw::Textures as _;
use ui::skin::Source;

use crate::dialogue_view::name_of;
use crate::sim_host::{PresentedSnapshot, SceneSwap};
use crate::ui_view::Ui;

/// How many lines a log keeps.
const MOST: usize = 300;

/// Structured combat log entries emitted by ABI v7 mods via
/// `SimCmd::EmitCombatLog` (`SimWorld::take_mod_combat_logs` on the authority,
/// or `MOD_NOTICE_TAG_COMBAT_LOG` on co-op clients), drained into
/// `ui.vm.combat_log` each frame.
#[derive(Resource, Default, Debug, Clone)]
pub struct IncomingModCombatLogs(pub Vec<ModCombatLogEntry>);

pub struct MessageLogPlugin;

impl Plugin for MessageLogPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<IncomingModCombatLogs>().add_systems(
            Update,
            combat
                .run_if(resource_exists::<PresentedSnapshot>)
                .before(crate::ui_view::Stepped),
        );
    }
}

/// A line added to a log, the oldest dropped past `MOST`.
pub fn push(log: &mut Vec<String>, line: String) {
    log.push(line);
    let over = log.len().saturating_sub(MOST);
    log.drain(..over);
}

fn combat(
    presented: Res<PresentedSnapshot>,
    swap: Option<Res<SceneSwap>>,
    ui: Option<ResMut<Ui>>,
    mut incoming_mod: Option<ResMut<IncomingModCombatLogs>>,
    mut seen: Local<BTreeMap<sim::SimId, u16>>,
    session_gen: Option<Res<crate::session_flow::SessionGen>>,
    mut seen_gen: Local<u64>,
) {
    let generation = session_gen.map_or(0, |session| session.0);
    if *seen_gen != generation {
        *seen_gen = generation;
        seen.clear();
    }
    let (Some(swap), Some(mut ui)) = (swap, ui) else {
        return;
    };
    let snapshot = presented.0.current();
    let objects = Instances::in_snapshot(&swap.level, snapshot);
    let name = |id: sim::SimId| {
        let name =
            fmt_odyssey::code_page(&name_of(snapshot, &objects, script_ncs::vm::ObjectId(id.0)));
        if name.is_empty() {
            "Someone".to_string()
        } else {
            name
        }
    };
    for entity in &snapshot.entities {
        let Some(fighter) = entity.fighter.as_ref() else {
            continue;
        };
        // A character first seen has seen its ring already.
        let before = seen
            .insert(entity.id, fighter.next_event)
            .unwrap_or(fighter.next_event);
        let fresh = crate::cast::events_since(fighter.next_event, before);
        if fresh == 0 {
            continue;
        }
        let mut events: Vec<_> = fighter
            .events
            .iter()
            .flatten()
            .filter(|event| event.sequence.wrapping_sub(before) < fresh)
            .collect();
        events.sort_by_key(|event| event.sequence.wrapping_sub(before));
        for event in events {
            let target = name(entity.id);
            let by = event.by.map_or_else(|| "Something".to_string(), name);
            let line = match (event.result, event.whole_damage()) {
                (Outcome::Hit | Outcome::Automatic | Outcome::Critical, None) => {
                    format!("{target} was struck by a death effect")
                }
                (Outcome::Hit | Outcome::Automatic, Some(damage)) => {
                    format!("{by} hit {target}: {damage} damage")
                }
                (Outcome::Critical, Some(damage)) => {
                    format!("{by} scored a critical hit on {target}: {damage} damage")
                }
                (Outcome::Parried, _) => format!("{target} parried {by}'s attack"),
                (Outcome::Deflected, _) => format!("{target} deflected {by}'s shot"),
                (Outcome::Miss, _) => format!("{by} missed {target}"),
                (Outcome::Dodged, _) => format!("{target} dodged {by}'s attack"),
                (Outcome::Refused | Outcome::Visual, _) => continue,
            };
            push(&mut ui.vm.combat_log, line);
        }
    }
    if let Some(incoming) = incoming_mod.as_deref_mut()
        && !incoming.0.is_empty()
    {
        let entries = std::mem::take(&mut incoming.0);
        let Ui { assets, vm, .. } = &mut *ui;
        let tlk = |strref: u32| {
            assets
                .as_ref()
                .and_then(|a| a.text(Source::Campaign, strref))
                .map(|raw| fmt_odyssey::code_page(&fmt_odyssey::tlk::unbraced(&raw)))
        };
        for entry in entries {
            let line = format_mod_combat_log(&entry, &name, &tlk);
            push(&mut vm.combat_log, line);
        }
    }
}
