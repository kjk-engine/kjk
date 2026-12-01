//! Scripted navigation inventory, trajectory hashing, seeded position
//! fuzzing, and numerical scorecards (`kjk dialogue check --scorecard`,
//! `--compare`, `--positions N`, and `kjk dialogue moves`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use collision::UNIT;
use fmt_odyssey::ncs::{Ncs, Op};
use script_ncs::Catalog;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sim::module::ObjectKind;
use sim::rng::SimRng;
use sim::script::Library;
use sim::{EntityState, Kind, SimId, Snapshot};
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::script_verbs::{catalog, ncs_type, open};

/// Routines that queue a non-forced scripted walk (`ActionMoveTo*`,
/// `ActionMoveAwayFrom*`).
const MOVE_ROUTINES: &[&str] = &[
    "ActionMoveToObject",
    "ActionMoveToLocation",
    "ActionMoveAwayFromObject",
    "ActionMoveAwayFromLocation",
];

/// Routines that queue a forced scripted walk (`ActionForceMoveTo*`).
const FORCE_MOVE_ROUTINES: &[&str] = &["ActionForceMoveToObject", "ActionForceMoveToLocation"];

/// Routines that jump an actor (`ActionJumpTo*`, `JumpTo*`).
const JUMP_ROUTINES: &[&str] = &[
    "ActionJumpToObject",
    "ActionJumpToLocation",
    "JumpToObject",
    "JumpToLocation",
];

/// Static call-site inventory of scripted moves and jumps in one module.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModuleMoveInventory {
    pub move_call_sites: usize,
    pub force_move_call_sites: usize,
    pub jump_call_sites: usize,
    /// By lowercase script resref: `(move_calls, force_move_calls, jump_calls)`.
    pub by_script: BTreeMap<String, [usize; 3]>,
}

impl ModuleMoveInventory {
    /// Summary JSON paired with the set of scripts executed during a check run.
    pub fn report_json(&self, ran: &BTreeMap<String, usize>) -> Value {
        let mut move_scripts_total = 0usize;
        let mut move_scripts_reached = 0usize;
        let mut walk_sites_total = 0usize;
        let mut walk_sites_in_reached = 0usize;
        for (script, &[mv, force, _jump]) in &self.by_script {
            let walks = mv + force;
            if walks > 0 {
                move_scripts_total += 1;
                walk_sites_total += walks;
                if ran.get(script).copied().unwrap_or(0) > 0 {
                    move_scripts_reached += 1;
                    walk_sites_in_reached += walks;
                }
            }
        }
        json!({
            "move_call_sites": self.move_call_sites,
            "force_move_call_sites": self.force_move_call_sites,
            "jump_call_sites": self.jump_call_sites,
            "walk_call_sites_total": walk_sites_total,
            "walk_call_sites_in_reached_scripts": walk_sites_in_reached,
            "move_scripts_total": move_scripts_total,
            "move_scripts_reached": move_scripts_reached,
        })
    }
}

/// Scans `ncs` bytes against `catalog`, returning `(move, force_move, jump)`
/// call-site counts.
fn count_script_calls(bytes: &[u8], catalog: &Catalog) -> Option<[usize; 3]> {
    let ncs = Ncs::parse(bytes).ok()?;
    let mut counts = [0usize; 3];
    for instruction in &ncs.code {
        let Op::Action { routine, .. } = instruction.op else {
            continue;
        };
        let Some(called) = catalog.routine_by_id(routine) else {
            continue;
        };
        let name = called.name.as_str();
        if MOVE_ROUTINES.contains(&name) {
            counts[0] += 1;
        } else if FORCE_MOVE_ROUTINES.contains(&name) {
            counts[1] += 1;
        } else if JUMP_ROUTINES.contains(&name) {
            counts[2] += 1;
        }
    }
    Some(counts)
}

/// Scans every module-layer `.ncs` in `resolver` plus every script named by
/// `library.dialogues()` (which may live in a shared layer).
pub fn inventory_for_module(
    resolver: &Resolver,
    base: &Resolver,
    library: &Library,
) -> ModuleMoveInventory {
    let Ok(cat) = catalog(resolver).or_else(|_| catalog(base)) else {
        return ModuleMoveInventory::default();
    };
    let shared: BTreeSet<&str> = base.layers.iter().map(|layer| layer.name.as_str()).collect();
    let mut scripts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for layer in resolver
        .layers
        .iter()
        .filter(|layer| !shared.contains(layer.name.as_str()))
    {
        for ((name, restype), location) in &layer.resources {
            if *restype == ncs_type()
                && let Ok(bytes) = location.read()
            {
                scripts
                    .entry(name.to_ascii_lowercase())
                    .or_insert(bytes);
            }
        }
    }
    for (_, dlg) in library.dialogues() {
        for script in dlg.scripts() {
            let key = script.to_ascii_lowercase();
            if key.is_empty() || scripts.contains_key(&key) {
                continue;
            }
            if let Some(found) = resolver.find(&key, ncs_type())
                && let Ok(bytes) = found.location.read()
            {
                scripts.insert(key, bytes);
            }
        }
    }
    let mut out = ModuleMoveInventory::default();
    for (name, bytes) in scripts {
        let Some(counts) = count_script_calls(&bytes, &cat) else {
            continue;
        };
        if counts != [0, 0, 0] {
            out.move_call_sites += counts[0];
            out.force_move_call_sites += counts[1];
            out.jump_call_sites += counts[2];
            out.by_script.insert(name, counts);
        }
    }
    out
}

/// `kjk dialogue moves k1|tsl [MODULE…]`: static inventory of scripted move
/// and jump call sites across module scripts and dialogues.
pub fn moves(discovery: &Discovery, game: &str, filter: &[String]) -> ExitCode {
    let (_, index, base) = match open(discovery, game) {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let cat = match catalog(&base) {
        Ok(cat) => cat,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let shared: BTreeSet<String> = base.layers.iter().map(|layer| layer.name.clone()).collect();
    let all_modules = Resolver::modules(&index);
    let wanted: Vec<String> = if filter.is_empty() {
        all_modules
    } else {
        filter.to_vec()
    };
    let mut rows = Vec::new();
    let (mut total_move, mut total_force, mut total_jump) = (0usize, 0usize, 0usize);
    outln!(
        "{:<14} {:>8} {:>8} {:>8} {:>8}",
        "module",
        "move",
        "force",
        "jump",
        "scripts"
    );
    for name in &wanted {
        let Ok(resolver) = base.with_module(&index, name) else {
            eprintln!("{name}: module not found");
            continue;
        };
        let mut scripts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut dlgs: Vec<Vec<u8>> = Vec::new();
        for layer in resolver
            .layers
            .iter()
            .filter(|layer| !shared.contains(&layer.name))
        {
            for ((resref, restype), location) in &layer.resources {
                if *restype == ncs_type() {
                    if let Ok(bytes) = location.read() {
                        scripts.entry(resref.to_ascii_lowercase()).or_insert(bytes);
                    }
                } else if *restype == fmt_odyssey::ResType::DLG
                    && let Ok(bytes) = location.read()
                {
                    dlgs.push(bytes);
                }
            }
        }
        for bytes in dlgs {
            let Ok(dlg) = fmt_odyssey::dlg::Dlg::parse(&bytes) else {
                continue;
            };
            for script in dlg.scripts() {
                let key = script.to_ascii_lowercase();
                if !key.is_empty()
                    && !scripts.contains_key(&key)
                    && let Some(found) = resolver.find(&key, ncs_type())
                    && let Ok(ncs_bytes) = found.location.read()
                {
                    scripts.insert(key, ncs_bytes);
                }
            }
        }
        let (mut mv, mut force, mut jump, mut with_calls) = (0usize, 0usize, 0usize, 0usize);
        for (_, bytes) in scripts {
            if let Some([m, f, j]) = count_script_calls(&bytes, &cat)
                && (m + f + j) > 0
            {
                mv += m;
                force += f;
                jump += j;
                with_calls += 1;
            }
        }
        total_move += mv;
        total_force += force;
        total_jump += jump;
        outln!("{name:<14} {mv:>8} {force:>8} {jump:>8} {with_calls:>8}");
        rows.push(json!({
            "module": name,
            "move_call_sites": mv,
            "force_move_call_sites": force,
            "jump_call_sites": jump,
            "scripts_with_calls": with_calls,
        }));
    }
    outln!(
        "{:<14} {:>8} {:>8} {:>8}",
        "TOTAL",
        total_move,
        total_force,
        total_jump
    );
    crate::runtime::write_facts(json!({
        "game": game,
        "modules": rows,
        "move_call_sites": total_move,
        "force_move_call_sites": total_force,
        "jump_call_sites": total_jump,
    }));
    ExitCode::SUCCESS
}

/// Serializable per-move telemetry entry stored in each module's report and
/// aggregated into the scorecard.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveRecord {
    pub run: String,
    pub seed: u64,
    pub position_index: usize,
    pub who: String,
    pub dialog: String,
    pub node: String,
    pub directed: bool,
    pub ended: String,
    pub on_mesh: bool,
    pub from_ms: u64,
    pub to_ms: u64,
    pub duration_ms: u64,
    pub expected_ms: u32,
    pub route_mm: u32,
    pub walked_mm: u32,
    pub end_gap_mm: u32,
    pub replans: u16,
    pub bumps: u16,
    pub pushes: u16,
    pub stand_ticks: u16,
    pub door_ticks: u16,
    pub fallback_ticks: u16,
    pub slide_ticks: u16,
    pub pass_ticks: u16,
    pub solid_ticks: u16,
}

impl MoveRecord {
    pub fn ended_label(ended: sim::script::Ended) -> &'static str {
        match ended {
            sim::script::Ended::Arrived => "Arrived",
            sim::script::Ended::ArrivedBeside => "ArrivedBeside",
            sim::script::Ended::NoWay => "NoWay",
            sim::script::Ended::GaveUp => "GaveUp",
            sim::script::Ended::TimedOut => "TimedOut",
            sim::script::Ended::TimedOutWalking => "TimedOutWalking",
        }
    }
}

/// Incremental 1 cm rounded position trajectory hasher per active
/// conversation in one run.
#[derive(Default)]
pub struct TrajectoryHasher {
    active: BTreeMap<String, blake3::Hasher>,
}

impl TrajectoryHasher {
    /// Feeds one step's living actor positions (rounded to 1 cm) for the
    /// active conversation, if any.
    pub fn step(&mut self, snapshot: &Snapshot) {
        let Some(talk) = snapshot.talk.conversations.first() else {
            return;
        };
        let hasher = self.active.entry(talk.dialog.clone()).or_default();
        hasher.update(&snapshot.time_ms.to_le_bytes());
        let mut actors: Vec<(u32, [i32; 3])> = snapshot
            .entities
            .iter()
            .filter(|e| e.is_actor() && e.fighter.as_ref().is_some_and(|f| f.alive()))
            .map(|e| {
                let cm = e.position.map(|v| (v * 100.0).round() as i32);
                (e.id.0, cm)
            })
            .collect();
        actors.sort_by_key(|(id, _)| *id);
        for (id, [x, y, z]) in actors {
            hasher.update(&id.to_le_bytes());
            hasher.update(&x.to_le_bytes());
            hasher.update(&y.to_le_bytes());
            hasher.update(&z.to_le_bytes());
        }
    }

    /// Finalizes `(run::dialog -> blake3 hex)` for this run.
    pub fn finish(self, run_label: &str) -> BTreeMap<String, String> {
        self.active
            .into_iter()
            .map(|(dialog, hasher)| {
                (
                    format!("{run_label}::{dialog}"),
                    hasher.finalize().to_hex().to_string(),
                )
            })
            .collect()
    }
}

/// Deterministic 64-bit seed for `(module, run_label, position_index)`.
pub fn position_seed(module: &str, run_label: &str, position_index: usize) -> u64 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(module.as_bytes());
    hasher.update(&[0]);
    hasher.update(run_label.as_bytes());
    hasher.update(&[0]);
    hasher.update(&(position_index as u64).to_le_bytes());
    let bytes = hasher.finalize();
    u64::from_le_bytes(bytes.as_bytes()[..8].try_into().expect("8 bytes"))
}

/// Picks deterministic walkable `(soles_m, yaw_deg)` placements within 6 m of
/// `anchor` (metres) for the player and `party_extra` companions, prioritizing
/// nearby waypoints, doorway midpoints, and midpoints of run-0 routes before
/// seeded polar samples.
pub fn seeded_party_spots(
    level: &sim::Level,
    anchor: [f32; 3],
    must_reach_from: Option<([f32; 3], bool)>,
    run0_legs: &[([f32; 3], [f32; 3])],
    party_count: usize,
    seed: u64,
) -> Vec<([f32; 3], f32)> {
    let Some(nav) = level.nav() else {
        return Vec::new();
    };
    let flat_m = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let snap = |cand: [f32; 3]| -> Option<[f32; 3]> {
        if flat_m(cand, anchor) > 6.0 || flat_m(cand, anchor) < 0.6 {
            return None;
        }
        nav.locate(cand, 1.5, 1.5)?;
        let z = nav.height(cand, 1.5, 1.5)?;
        let soles = [cand[0], cand[1], z];
        let origin = [
            soles[0] / UNIT,
            soles[1] / UNIT,
            soles[2] / UNIT - sim::motion::SOLE_Z,
        ];
        if !level.fits_put_down(origin) {
            return None;
        }
        // Avoid placing directly on top of a placed creature or placeable.
        let crowded = level.placed().iter().any(|obj| {
            matches!(obj.kind, ObjectKind::Creature | ObjectKind::Placeable)
                && flat_m(obj.position, soles) < 0.85
                && (obj.position[2] - soles[2]).abs() < 2.0
        });
        if crowded {
            return None;
        }
        if let Some((owner_pos, immobile)) = must_reach_from {
            let d = flat_m(owner_pos, soles);
            if immobile && d > sim::script::CONVERSATION_RANGE - 0.25 {
                return None;
            }
            if !immobile && d > sim::script::CONVERSATION_RANGE - 0.25 {
                let owner_origin = [
                    owner_pos[0] / UNIT,
                    owner_pos[1] / UNIT,
                    owner_pos[2] / UNIT - sim::motion::SOLE_Z,
                ];
                let open_doors = |_: u32| sim::ObjectState {
                    state: 1,
                    ..sim::ObjectState::default()
                };
                if !sim::walk::leads(level, owner_origin, origin, &open_doors) {
                    return None;
                }
            }
        }
        Some(soles)
    };

    let mut special: Vec<[f32; 3]> = Vec::new();
    // 1. Scene marks (placed waypoints) within 6 m.
    for obj in level.placed().iter() {
        if obj.kind == ObjectKind::Waypoint
            && let Some(s) = snap(obj.position)
        {
            special.push(s);
        }
    }
    // 2. Nearby doorway midpoints (offset 0.8 m both sides of each door).
    for obj in level.placed().iter() {
        if obj.kind == ObjectKind::Door && flat_m(obj.position, anchor) <= 6.8 {
            let (sin, cos) = sim::math::sin_cos_deg(obj.yaw);
            for sign in [1.0f32, -1.0] {
                let side = [
                    obj.position[0] - sin * 0.8 * sign,
                    obj.position[1] + cos * 0.8 * sign,
                    obj.position[2],
                ];
                if let Some(s) = snap(side) {
                    special.push(s);
                }
            }
        }
    }
    // 3. Midpoints of routes observed in run 0 (origins in units -> metres).
    for &(from_u, to_u) in run0_legs {
        let mid = [
            (from_u[0] + to_u[0]) * 0.5 * UNIT,
            (from_u[1] + to_u[1]) * 0.5 * UNIT,
            ((from_u[2] + to_u[2]) * 0.5 + sim::motion::SOLE_Z) * UNIT,
        ];
        if let Some(s) = snap(mid) {
            special.push(s);
        }
    }
    // Deduplicate special spots within 0.4 m.
    let mut candidates: Vec<[f32; 3]> = Vec::new();
    for s in special {
        if candidates.iter().all(|c| flat_m(*c, s) >= 0.4) {
            candidates.push(s);
        }
    }
    // 4. Deterministic seeded polar spots within 1.2..=5.8 m.
    let mut rng = SimRng::new(seed, 0x6e61_765f_706f_7330);
    for _ in 0..48 {
        let r = 1.2 + (rng.below(460) as f32) * 0.01;
        let deg = rng.below(360) as f32;
        let (sin, cos) = sim::math::sin_cos_deg(deg);
        let cand = [anchor[0] + cos * r, anchor[1] + sin * r, anchor[2]];
        if let Some(s) = snap(cand)
            && candidates.iter().all(|c| flat_m(*c, s) >= 0.5)
        {
            candidates.push(s);
        }
        if candidates.len() >= 24 {
            break;
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }
    let start = (seed as usize) % candidates.len();
    let mut chosen: Vec<([f32; 3], f32)> = Vec::new();
    for step in 0..candidates.len() {
        if chosen.len() >= party_count.max(1) {
            break;
        }
        let soles = candidates[(start + step) % candidates.len()];
        if chosen.iter().any(|(other, _)| flat_m(*other, soles) < 0.9) {
            continue;
        }
        let yaw = (anchor[1] - soles[1]).atan2(anchor[0] - soles[0]).to_degrees();
        chosen.push((soles, yaw));
    }
    chosen
}

fn median_u16(values: &mut [u16]) -> u16 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    values[values.len() / 2]
}

fn median_f64(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    (values[values.len() / 2] * 1000.0).round() / 1000.0
}

fn summarize_moves(moves: &[MoveRecord]) -> Value {
    let mut endings: BTreeMap<&'static str, usize> = BTreeMap::from([
        ("Arrived", 0),
        ("ArrivedBeside", 0),
        ("GaveUp", 0),
        ("NoWay", 0),
        ("TimedOut", 0),
        ("TimedOutWalking", 0),
    ]);
    let mut ratios = Vec::new();
    let mut replans = Vec::new();
    let mut fallback_moves = 0usize;
    let mut slide_moves = 0usize;
    let mut pass_moves = 0usize;
    let mut stand_moves = 0usize;
    let mut fallback_ticks_total = 0u64;
    let mut slide_ticks_total = 0u64;
    let mut pass_ticks_total = 0u64;
    let mut stand_ticks_total = 0u64;
    let mut solid_ticks_total = 0u64;
    let mut bumps_total = 0u64;
    let mut pushes_total = 0u64;
    let mut pass_through = Vec::new();

    for m in moves {
        *endings.entry(match m.ended.as_str() {
            "Arrived" => "Arrived",
            "ArrivedBeside" => "ArrivedBeside",
            "GaveUp" => "GaveUp",
            "NoWay" => "NoWay",
            "TimedOut" => "TimedOut",
            "TimedOutWalking" => "TimedOutWalking",
            _ => "Arrived",
        }).or_insert(0) += 1;
        let door_ms = u64::from(m.door_ticks) * 50;
        let net_ms = m.duration_ms.saturating_sub(door_ms);
        if m.expected_ms > 0 {
            ratios.push(net_ms as f64 / f64::from(m.expected_ms));
        }
        replans.push(m.replans);
        if m.on_mesh && m.fallback_ticks > 0 {
            fallback_moves += 1;
        }
        if m.slide_ticks > 0 {
            slide_moves += 1;
        }
        if m.pass_ticks > 0 {
            pass_moves += 1;
            pass_through.push(json!({
                "run": m.run,
                "who": m.who,
                "dialog": m.dialog,
                "node": m.node,
                "pass_ticks": m.pass_ticks,
                "seed": format!("0x{:016x}", m.seed),
            }));
        }
        if m.stand_ticks > 0 {
            stand_moves += 1;
        }
        fallback_ticks_total += u64::from(m.fallback_ticks);
        slide_ticks_total += u64::from(m.slide_ticks);
        pass_ticks_total += u64::from(m.pass_ticks);
        stand_ticks_total += u64::from(m.stand_ticks);
        solid_ticks_total += u64::from(m.solid_ticks);
        bumps_total += u64::from(m.bumps);
        pushes_total += u64::from(m.pushes);
    }
    let ratio_max = ratios
        .iter()
        .copied()
        .fold(0.0f64, f64::max);
    let ratio_max = (ratio_max * 1000.0).round() / 1000.0;
    let replans_max = replans.iter().copied().max().unwrap_or(0);
    let timed_out = endings["TimedOut"];
    let timed_out_walking = endings["TimedOutWalking"];

    json!({
        "moves_seen": moves.len(),
        "endings": endings,
        "timeout_jumps": timed_out + timed_out_walking,
        "unexpected_timeout_jumps": timed_out,
        "actual_over_expected_median": median_f64(&mut ratios),
        "actual_over_expected_max": ratio_max,
        "moves_with_fallback_ticks": fallback_moves,
        "fallback_ticks_total": fallback_ticks_total,
        "moves_with_slide_ticks": slide_moves,
        "slide_ticks_total": slide_ticks_total,
        "moves_with_pass_ticks": pass_moves,
        "pass_ticks_total": pass_ticks_total,
        "pass_through": pass_through,
        "moves_with_stand_ticks": stand_moves,
        "stand_ticks_total": stand_ticks_total,
        "solid_ticks_total": solid_ticks_total,
        "bumps_total": bumps_total,
        "pushes_total": pushes_total,
        "replans_median": median_u16(&mut replans),
        "replans_max": replans_max,
    })
}

/// Builds the full numerical navigation scorecard from module reports.
pub fn build_scorecard(game: Game, positions: usize, reports: &[Value]) -> Value {
    let mut by_module = BTreeMap::new();
    let mut all_moves: Vec<MoveRecord> = Vec::new();
    let mut walk_sites_total = 0u64;
    let mut walk_sites_reached = 0u64;
    let mut move_scripts_total = 0u64;
    let mut move_scripts_reached = 0u64;
    let mut errored_modules = 0u64;

    for report in reports {
        let Some(module) = report["module"].as_str() else {
            continue;
        };
        let moves: Vec<MoveRecord> = report
            .get("moves")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_else(Vec::new);
        let directed_moves: Vec<MoveRecord> = moves
            .iter()
            .filter(|m| m.directed)
            .cloned()
            .collect();
        let mut entry = summarize_moves(&moves);
        entry["directed"] = summarize_moves(&directed_moves);
        if let Some(err) = report.get("error").and_then(Value::as_str) {
            entry["error"] = json!(err);
            errored_modules += 1;
        }
        if let Some(inv) = report.get("move_inventory") {
            walk_sites_total += inv["walk_call_sites_total"].as_u64().unwrap_or(0);
            walk_sites_reached += inv["walk_call_sites_in_reached_scripts"].as_u64().unwrap_or(0);
            move_scripts_total += inv["move_scripts_total"].as_u64().unwrap_or(0);
            move_scripts_reached += inv["move_scripts_reached"].as_u64().unwrap_or(0);
            entry["inventory"] = inv.clone();
        }
        if let Some(hashes) = report.get("trajectory_hashes") {
            entry["trajectory_hashes"] = hashes.clone();
        }
        entry["invariant_failures"] = json!(report["failures"].as_array().map_or(0, Vec::len));
        all_moves.extend(moves);
        by_module.insert(module.to_string(), entry);
    }

    let all_directed: Vec<MoveRecord> = all_moves
        .iter()
        .filter(|m| m.directed)
        .cloned()
        .collect();
    let mut totals = summarize_moves(&all_moves);
    totals["directed"] = summarize_moves(&all_directed);
    totals["errored_modules"] = json!(errored_modules);
    totals["inventory"] = json!({
        "walk_call_sites_total": walk_sites_total,
        "walk_call_sites_in_reached_scripts": walk_sites_reached,
        "move_scripts_total": move_scripts_total,
        "move_scripts_reached": move_scripts_reached,
    });

    json!({
        "game": game.key(),
        "positions": positions,
        "totals": totals,
        "modules": by_module,
    })
}

/// Compares `after` against `before` (from `--compare`), returning a human-
/// readable markdown summary and whether any module regressed.
pub fn compare_scorecards(before: &Value, after: &Value) -> (String, bool) {
    let mut out = String::new();
    let mut regressed = false;
    out.push_str("\n## Navigation Scorecard Comparison\n\n");
    out.push_str("| module | moves | Arrived+Beside | GaveUp | TimedOut | NoWay | fallback | slide | pass | stand |\n");
    out.push_str("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");

    let Some(after_mods) = after["modules"].as_object() else {
        return ("(no modules in scorecard)\n".into(), false);
    };
    let before_mods = before["modules"].as_object();
    let mut changed_trajectories: Vec<String> = Vec::new();

    for (module, now) in after_mods {
        let was = before_mods.and_then(|m| m.get(module));
        if let Some(err) = now.get("error").and_then(Value::as_str) {
            regressed = true;
            out.push_str(&format!(
                "| {module} | ERROR: {err} | - | - | - | - | - | - | - | - |\n"
            ));
            continue;
        }
        let u = |v: &Value, path: &[&str]| -> i64 {
            let mut cur = v;
            for key in path {
                cur = &cur[*key];
            }
            cur.as_i64().unwrap_or(0)
        };
        let fmt_delta = |now_v: i64, was_v: Option<i64>| match was_v {
            Some(w) if now_v != w => format!("{now_v} ({:+})", now_v - w),
            _ => format!("{now_v}"),
        };
        let arrived_now = u(now, &["endings", "Arrived"]) + u(now, &["endings", "ArrivedBeside"]);
        let arrived_was = was.map(|w| u(w, &["endings", "Arrived"]) + u(w, &["endings", "ArrivedBeside"]));
        let gave_up_now = u(now, &["endings", "GaveUp"]);
        let gave_up_was = was.map(|w| u(w, &["endings", "GaveUp"]));
        let timed_out_now = u(now, &["endings", "TimedOut"]);
        let timed_out_was = was.map(|w| u(w, &["endings", "TimedOut"]));
        let no_way_now = u(now, &["endings", "NoWay"]);
        let no_way_was = was.map(|w| u(w, &["endings", "NoWay"]));
        let fb_now = u(now, &["moves_with_fallback_ticks"]);
        let fb_was = was.map(|w| u(w, &["moves_with_fallback_ticks"]));

        if let Some(w) = was {
            let _ = w;
            if gave_up_was.is_some_and(|b| gave_up_now > b)
                || timed_out_was.is_some_and(|b| timed_out_now > b)
                || no_way_was.is_some_and(|b| no_way_now > b)
                || fb_was.is_some_and(|b| fb_now > b)
            {
                regressed = true;
            }
        }

        out.push_str(&format!(
            "| {module} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            fmt_delta(u(now, &["moves_seen"]), was.map(|w| u(w, &["moves_seen"]))),
            fmt_delta(arrived_now, arrived_was),
            fmt_delta(gave_up_now, gave_up_was),
            fmt_delta(timed_out_now, timed_out_was),
            fmt_delta(no_way_now, no_way_was),
            fmt_delta(fb_now, fb_was),
            fmt_delta(u(now, &["moves_with_slide_ticks"]), was.map(|w| u(w, &["moves_with_slide_ticks"]))),
            fmt_delta(u(now, &["moves_with_pass_ticks"]), was.map(|w| u(w, &["moves_with_pass_ticks"]))),
            fmt_delta(u(now, &["moves_with_stand_ticks"]), was.map(|w| u(w, &["moves_with_stand_ticks"]))),
        ));

        if let (Some(now_h), Some(was_h)) = (
            now["trajectory_hashes"].as_object(),
            was.and_then(|w| w["trajectory_hashes"].as_object()),
        ) {
            for (scene, hash) in now_h {
                if let Some(old_hash) = was_h.get(scene)
                    && old_hash != hash
                {
                    changed_trajectories.push(format!("{module} :: {scene}"));
                }
            }
        }
    }

    if let Some(before_mods) = before_mods {
        for module in before_mods.keys() {
            if !after_mods.contains_key(module) {
                regressed = true;
                out.push_str(&format!(
                    "| {module} | MISSING | - | - | - | - | - | - | - | - |\n"
                ));
            }
        }
    }

    if !changed_trajectories.is_empty() {
        out.push_str(&format!(
            "\nChanged scene trajectories ({}):\n",
            changed_trajectories.len()
        ));
        for scene in &changed_trajectories {
            out.push_str(&format!("- {scene}\n"));
        }
    } else {
        out.push_str("\nChanged scene trajectories: 0\n");
    }
    if regressed {
        out.push_str("\nREGRESSION DETECTED in scorecard module(s).\n");
    }
    (out, regressed)
}

/// Loads a JSON file for `--compare`.
pub fn load_scorecard(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Speaker facing angle off the listener past its head-follow arc (degrees),
/// `500 ms` into a shown line (invariant 25). `None` when exempted.
pub fn speaker_facing_off_deg(
    snapshot: &Snapshot,
    objects: &sim::Instances,
    library: &Library,
    talk: &sim::script::dialogue::Conversation,
) -> Option<(u32, u32, f32)> {
    let dlg = library.dialogue(&talk.dialog)?;
    if dlg.staged() || dlg.animated_cut {
        return None;
    }
    if !talk.replies.is_empty() && talk.until_ms == u64::MAX {
        return None;
    }
    if let Some(node) = dlg.entries.get(talk.entry as usize)
        && node
            .anims
            .iter()
            .any(|(_, anim)| fmt_odyssey::dlg::cut_clip(*anim).is_some())
    {
        return None;
    }
    let pair = kjk_game::cast::line_pair(snapshot, talk);
    let (speaker_id, listener_id) = (pair.speaker, pair.listener);
    if speaker_id == listener_id
        || talk
            .lock_turn
            .contains(&script_ncs::vm::ObjectId(speaker_id.0))
    {
        return None;
    }
    let speaker = snapshot.get(speaker_id)?;
    let listener = snapshot.get(listener_id)?;
    if !matches!(
        speaker.kind,
        Kind::Avatar(_) | Kind::Object(ObjectKind::Creature, _)
    ) {
        return None;
    }
    let player_state = speaker.player.as_ref()?;
    if speaker
        .fighter
        .as_ref()
        .is_some_and(|f| !f.alive() || f.mind.moving)
    {
        return None;
    }
    let (a, b) = (speaker.position, listener.position);
    let dist = (b[0] - a[0]).hypot(b[1] - a[1]);
    if dist < 0.25 {
        return None;
    }
    let aim = sim::math::atan2_deg(b[1] - a[1], b[0] - a[0]);
    let yaw = player_state.view[1];
    let arc = if talk
        .lock_head
        .contains(&script_ncs::vm::ObjectId(speaker_id.0))
    {
        0.0
    } else {
        match objects.of_entity(speaker).and_then(|facts| facts.body) {
            Some(body) => body.head_arc_h,
            None => speaker
                .seat_appearance(&snapshot.personas)
                .map_or(0.0, |app| library.head_arc(app)),
        }
        .max(0.0)
    };
    let diff = ((aim - yaw + 180.0).rem_euclid(360.0) - 180.0).abs();
    let past_arc = (diff - arc - rules::dialogue::cameras::HEAD_MARGIN).max(0.0);
    (past_arc > 30.0).then_some((speaker_id.0, listener_id.0, past_arc))
}

trait EntityPersonaExt {
    fn seat_appearance(&self, personas: &[sim::persona::Persona]) -> Option<u16>;
}

impl EntityPersonaExt for EntityState {
    fn seat_appearance(&self, personas: &[sim::persona::Persona]) -> Option<u16> {
        match self.kind {
            Kind::Avatar(seat) => personas.iter().find(|p| p.seat == seat).map(|p| p.appearance),
            _ => None,
        }
    }
}

/// Anchors `--positions N` around the `--talk` target (if any, returning its
/// position and whether it is immobile) or the module's entry spawn.
pub fn run_anchor(
    level: &sim::Level,
    arrive: Option<&str>,
    talk_tag: Option<&str>,
) -> ([f32; 3], Option<([f32; 3], bool)>) {
    if let Some(tag) = talk_tag
        && let Some(obj) = level
            .placed()
            .iter()
            .find(|o| o.tag.eq_ignore_ascii_case(tag))
    {
        let immobile = obj.kind != ObjectKind::Creature
            || obj.body.is_some_and(|b| b.immobile());
        return (obj.position, Some((obj.position, immobile)));
    }
    let spot = level
        .module()
        .map_or([0.0; 3], |m| m.entry_for(arrive).0.position);
    let _ = SimId(0);
    (spot, None)
}
