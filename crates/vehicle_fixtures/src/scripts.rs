//! What the checks in `vehicle_probes::scripts` and in other crates begin with.

use crate::CELL;
use crate::Drive;
use crate::empty_module;
use collision::CollisionWorld;
use collision::nav::NavMesh;
use script_ncs::catalog::Catalog;
use script_ncs::compile::compile;
use script_ncs::vm::ObjectId;
use sim::module::{ObjectData, Placement};
use sim::motion::AnimTable;
use sim::script::{Library, Pending, Talents};
use sim::{Command, Level};
use sim_core::{CellId, SimId};
use sim_world::combat::sheet::{Sheet, factions};
use std::collections::BTreeMap;
use std::sync::Arc;
use vehicle_api::VehicleCatalog;

/// The routines of the games that the scripts of these checks call.
pub const GAME: &str = r#"
#define ENGINE_STRUCTURE_0 location
int TRUE = 1;
int FALSE = 0;
// 0
void SetGlobalString(string sIdentifier, string sValue);
// 1
string GetGlobalString(string sIdentifier);
// 2
string IntToString(int nInteger);
// 3
string FloatToString(float fFloat, int nWidth = 18, int nDecimals = 9);
// 4
string ObjectToString(object oObject);
// 5
location GetLocation(object oObject);
// 6
location Location(vector vPosition, float fOrientation);
// 7
vector Vector(float x = 0.0, float y = 0.0, float z = 0.0);
// 8
vector GetPosition(object oTarget);
// 9
float GetFacing(object oTarget);
// 10
int GetIsObjectValid(object oObject);
// 11
float GetDistanceBetween(object oObjectA, object oObjectB);
// 12
object GetObjectByTag(string sTag, int nNth = 0);
// 13
void AssignCommand(object oActionSubject, action aActionToAssign);
// 14
object GetEnteringObject();
// 15
object GetExitingObject();
// 16
object GetLastDamager();
// 17
object GetLastKiller();
// 18
int GetTotalDamageDealt();
// 19
object GetLastUsedBy();
// 20
void DelayCommand(float fSeconds, action aActionToDelay);
// 21
int AddAvailableNPCByObject(int nNPC, object oCreature);
// 22
int AddPartyMember(int nNPC, object oCreature);
// 23
void GiveGoldToCreature(object oCreature, int nGP);
// 24
object GetFirstPC();
// 25
void ActionAttack(object oAttackee, int bPassive = FALSE);
// 26
void StartNewModule(string sModuleName, string sWayPoint = "");
"#;

/// What stands at the top of each script.
pub const TOP: &str = r#"
#include "kjk_vehicles"
void Text(string sName, string sText) { SetGlobalString(sName, sText); }
void Number(string sName, int nNumber) { SetGlobalString(sName, IntToString(nNumber)); }
void Amount(string sName, float fNumber) { SetGlobalString(sName, FloatToString(fNumber)); }
void Thing(string sName, object oThing) { SetGlobalString(sName, ObjectToString(oThing)); }
"#;

/// A library of `scripts`, each with its name and the text of its `main`. A script that decides
/// something has the whole function `StartingConditional` instead.
pub fn library(scripts: &[(&str, &str)]) -> Result<Library, String> {
    let catalog = Catalog::parse(GAME).map_err(|error| error.to_string())?;
    let mut compiled = BTreeMap::new();
    for (name, body) in scripts {
        let source = match body.contains("StartingConditional") {
            true => format!("{TOP}\n{body}"),
            false => format!("{TOP}\nvoid main()\n{{\n{body}\n}}\n"),
        };
        let ncs = compile(name, source.as_bytes(), &|_| None, &catalog);
        let ncs = ncs.map_err(|error| error.to_string())?;
        compiled.insert((*name).to_string(), ncs);
    }
    Ok(Library::new(catalog, compiled, Talents::default()))
}

/// A level of `solids` with `scripts`, the vehicles of `catalog` and `people`.
pub fn level(
    solids: impl CollisionWorld + Send + Sync + 'static,
    catalog: VehicleCatalog,
    scripts: &[(&str, &str)],
    people: Vec<ObjectData>,
) -> Result<Level, String> {
    let mut module = empty_module()?;
    let people = people.into_iter().map(Placement::Own);
    module.placements.extend(people);
    let level = Level::new("ground", Arc::new(solids), Arc::new(AnimTable::stand_in()))
        .with_stage_plugins(Vec::new())
        .with_module(module)
        .with_scripts(library(scripts)?)
        .with_vehicles(Arc::new(catalog));
    Ok(level)
}

impl Drive {
    /// Lets `script` of `cell` run in the next step, called by `caller`.
    pub fn calls(&mut self, cell: CellId, script: &str, caller: SimId) -> Result<(), String> {
        let mut pending = Pending::new(script, ObjectId(caller.0));
        pending.origin_cell = cell;
        let queue = |state: &mut sim::script::State| state.pending.push_back(pending);
        let done = self.universe.with_cell_script_state_mut(cell, queue);
        done.ok_or_else(|| "there is no such cell".to_string())
    }

    /// Runs `script` in the next step, called by the player.
    pub fn script(&mut self, script: &str) -> Result<(), String> {
        let player = self.player;
        self.calls(CELL, script, player)?;
        self.step(Command::default(), None);
        Ok(())
    }

    /// What a script wrote down under `name`.
    pub fn said(&self, name: &str) -> String {
        self.said_in(CELL, name)
    }

    pub fn said_in(&self, cell: CellId, name: &str) -> String {
        let state = self.universe.cell_script_state(cell);
        let text = state.and_then(|state| state.strings.get(name).cloned());
        text.unwrap_or_else(|| "nothing".to_string())
    }

    /// The things that the scripts wrote down under `names`.
    pub fn list(&self, names: &[&str]) -> Vec<String> {
        names.iter().map(|name| self.said(name)).collect()
    }

    pub fn number(&self, name: &str) -> f64 {
        self.said(name).trim().parse().unwrap_or(f64::NAN)
    }

    pub fn thing(&self, name: &str) -> SimId {
        SimId(u32::from_str_radix(&self.said(name), 16).unwrap_or(u32::MAX))
    }

    /// The lines of the scripts' log that have `word` in them.
    pub fn log(&self, word: &str) -> Vec<String> {
        let cell = self.universe.cell(CELL);
        let report = cell.map(|cell| cell.sim().script_report());
        let lines = report.into_iter().flat_map(|report| report.trace_lines());
        lines.filter(|line| line.contains(word)).collect()
    }

    /// What went wrong with the scripts.
    pub fn faults(&self) -> Vec<String> {
        let mut faults = Vec::new();
        for cell in self.universe.active_cell_ids() {
            let Some(cell) = self.universe.cell(cell) else {
                continue;
            };
            let report = cell.sim().script_report();
            faults.extend(report.faults.iter().cloned());
            faults.extend(report.aborted.iter().cloned());
            faults.extend(report.gaps.keys().map(|gap| format!("no {gap}")));
            faults.extend(
                report
                    .missing
                    .keys()
                    .map(|name| format!("no script {name}")),
            );
        }
        faults
    }
}

/// A creature that stands `at`, in metres from the player.
pub fn walker(at: [f32; 3]) -> ObjectData {
    let sheet = Sheet {
        faction: factions::NEUTRAL,
        ..Sheet::commoner()
    };
    ObjectData {
        sheet: Some(sheet),
        faction: factions::NEUTRAL,
        tag: "probe_walker".to_string(),
        ..ObjectData::unknown("probe_walker", at, 0.0)
    }
}

/// The floor around the start on which a creature finds its way.
pub fn floor() -> NavMesh {
    let [p, q, r, s] =
        [[-30.0, -30.0], [30.0, -30.0], [30.0, 30.0], [-30.0, 30.0]].map(|[x, y]| [x, y, 0.0]);
    NavMesh::build(
        &[[p, q, r], [p, r, s]],
        sim::walk::CLEARANCE * collision::UNIT,
    )
}
