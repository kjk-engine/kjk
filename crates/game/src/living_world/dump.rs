//! Module scene dumper (`kjk living-world dump`) and directory validator
//! (`kjk living-world validate`).
//!
//! Reads KOTOR 1 / TSL modules directly from the user's local install via
//! `vfs` + `asset_odyssey` + `fmt_odyssey` + `script_ncs` (read-only) and
//! writes compact, LLM-friendly scene cards + validator inputs for OpenCode.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use asset_odyssey::creature;
use asset_odyssey::module::{AreaIr, Instance, Kind, ModuleIr, Source, Title};
use fmt_odyssey::ResType;
use fmt_odyssey::dlg::Dlg;
use fmt_odyssey::gff::LocString;
use fmt_odyssey::ncs::{Ncs, Op};
use fmt_odyssey::tlk::Tlk;
use script_ncs::Catalog;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

use crate::modules::{ResolverSource, module_names};

use super::schema::{
    BehaviorPreset, ChoreographyPack, NearbyNpc, NearbyPlaceable, NpcAssignment, NpcCard,
    PlaceableCard, RoomSummary, SCHEMA_VERSION, SceneDump, ScriptFlags, Severity, SuggestedCamera,
    validate_pack,
};

const NEARBY_PLACEABLE_M: f32 = 4.5;
const NEARBY_NPC_M: f32 = 4.0;

/// Entry point for `kjk living-world dump <k1|tsl> [module] --out <dir>`.
pub fn run_dump(
    discovery: &Discovery,
    game_key: &str,
    only: Option<&str>,
    out_dir: &Path,
) -> ExitCode {
    let Some(game) = Game::from_key(game_key).filter(|g| *g != Game::JediAcademy) else {
        eprintln!("living-world dump: use k1 or tsl");
        return ExitCode::from(2);
    };
    let Some(install) = discovery.get(game) else {
        eprintln!("{}: not found (set {})", game.key(), game.env_var());
        return ExitCode::FAILURE;
    };
    let index = match DirIndex::of_install(install) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let base = match Resolver::base(game, &index, TextureQuality::Low) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let tlk = base.talk.get();
    let catalog = load_catalog(&ResolverSource(&base));

    let names = match only {
        Some(m) => vec![m.to_ascii_lowercase()],
        None => module_names(&index),
    };

    let mut dumped = 0usize;
    let mut failed = 0usize;
    for name in &names {
        let resolver = match base.with_module(&index, name) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{name}: failed to mount module: {e}");
                failed += 1;
                continue;
            }
        };
        let source = ResolverSource(&resolver);
        let module = match ModuleIr::build(name, &source) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{name}: ModuleIr build failed: {e:?}");
                failed += 1;
                continue;
            }
        };
        let Some(area) = module.areas.first() else {
            eprintln!("{name}: module has no entry area");
            continue;
        };
        let dump = build_scene_dump(
            game.key(),
            name,
            &module,
            area,
            &source,
            tlk.as_deref(),
            catalog.as_ref(),
        );
        if let Err(e) = write_module_dump(out_dir, &dump) {
            eprintln!("{name}: {e}");
            failed += 1;
            continue;
        }
        eprintln!(
            "dumped {name} ({}): {} NPCs ({} safety-locked), {} placeables, {} camera shots",
            dump.area_name,
            dump.npcs.len(),
            dump.npcs
                .iter()
                .filter(|n| n.is_hostile_hint
                    || n.is_hologram
                    || n.script_flags.has_choreography_conflict())
                .count(),
            dump.placeables.len(),
            dump.suggested_cameras.len(),
        );
        dumped += 1;
    }

    eprintln!(
        "living-world dump complete: {dumped} module(s) written to {}, {failed} failed",
        out_dir.display()
    );
    if failed > 0 && dumped == 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Entry point for `kjk living-world validate <path>`.
///
/// Accepts either a single module directory containing `scene_dump.json` +
/// `choreography.json`, or a parent `modules/` directory to validate every
/// module that has a `choreography.json`.
pub fn run_validate(path: &Path) -> ExitCode {
    if path.join("scene_dump.json").is_file() {
        return match validate_module_dir(path) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                ExitCode::FAILURE
            }
        };
    }

    let entries = match std::fs::read_dir(path) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let mut dirs: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join("choreography.json").is_file())
        .collect();
    dirs.sort();
    if dirs.is_empty() {
        eprintln!(
            "{}: no choreography.json found (pass a module dir or modules/ root)",
            path.display()
        );
        return ExitCode::from(2);
    }

    let mut ok = 0usize;
    let mut bad = 0usize;
    for dir in dirs {
        match validate_module_dir(&dir) {
            Ok(true) => ok += 1,
            Ok(false) => bad += 1,
            Err(e) => {
                eprintln!("{}: {e}", dir.display());
                bad += 1;
            }
        }
    }
    eprintln!("living-world validate: {ok} valid, {bad} failed");
    if bad == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn validate_module_dir(dir: &Path) -> Result<bool, String> {
    let dump_path = dir.join("scene_dump.json");
    let pack_path = dir.join("choreography.json");
    let dump_text = std::fs::read_to_string(&dump_path)
        .map_err(|e| format!("reading {}: {e}", dump_path.display()))?;
    let pack_text = std::fs::read_to_string(&pack_path)
        .map_err(|e| format!("reading {}: {e}", pack_path.display()))?;
    let scene: SceneDump =
        serde_json::from_str(&dump_text).map_err(|e| format!("parsing scene_dump.json: {e}"))?;
    let pack: ChoreographyPack =
        serde_json::from_str(&pack_text).map_err(|e| format!("parsing choreography.json: {e}"))?;

    let rep = validate_pack(&scene, &pack);
    for issue in &rep.issues {
        let tag = match issue.severity {
            Severity::Error => "ERROR",
            Severity::Warning => "WARN",
        };
        match &issue.npc_id {
            Some(id) => eprintln!("  [{tag}] {}: {id}: {}", scene.module, issue.message),
            None => eprintln!("  [{tag}] {}: {}", scene.module, issue.message),
        }
    }
    if rep.is_valid() {
        eprintln!(
            "OK {} ({} assignments, {} warnings)",
            scene.module,
            pack.assignments.len(),
            rep.warning_count()
        );
        Ok(true)
    } else {
        eprintln!(
            "FAIL {} ({} errors, {} warnings)",
            scene.module,
            rep.error_count(),
            rep.warning_count()
        );
        Ok(false)
    }
}

fn load_catalog(source: &dyn Source) -> Option<Catalog> {
    let bytes = source.read("nwscript", ResType::NSS)?;
    let text = fmt_odyssey::code_page(&bytes);
    Catalog::parse(&text).ok()
}

fn resolve_title(title: &Title, tlk: Option<&Tlk>) -> String {
    match title {
        Title::StrRef(id) => tlk
            .and_then(|t| t.text(*id))
            .map(fmt_odyssey::code_page)
            .unwrap_or_default(),
        Title::Text(bytes) => fmt_odyssey::code_page(bytes),
        Title::None => String::new(),
    }
    .trim()
    .to_string()
}

fn resolve_locstring(loc: &LocString, tlk: Option<&Tlk>) -> String {
    if let Some((_, bytes)) = loc.strings.first() {
        let s = fmt_odyssey::code_page(bytes);
        if !s.trim().is_empty() {
            return s.trim().to_string();
        }
    }
    if loc.strref != u32::MAX
        && let Some(bytes) = tlk.and_then(|t| t.text(loc.strref))
    {
        return fmt_odyssey::code_page(bytes).trim().to_string();
    }
    String::new()
}

fn sanitize_id_part(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if clean.is_empty() {
        "unnamed".into()
    } else {
        clean
    }
}

fn normalize_deg(mut d: f32) -> f32 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    d
}

fn bearing_deg(from: [f32; 3], facing_rad: f32, to: [f32; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    // KOTOR facing 0 faces +Y, or atan2(dy, dx) - PI/2 depending on convention;
    // `Instance::facing` is radians about Z where 0 = +Y (or atan2(y, x)):
    // compute relative angle consistently against atan2(dy, dx).
    let world_angle = dy.atan2(dx);
    normalize_deg((world_angle - facing_rad).to_degrees())
}

/// Generic Bioware/Obsidian default creature scripts whose compiled bytecode
/// includes unused `ActionPlayAnimation`/`ActionMoveTo*` branches for every
/// static NPC in the game. Skipping them ensures `[LOCK:SCRIPTED]` flags only
/// genuinely custom-animated or custom-patrolling NPCs (and M2's runtime
/// Director still yields instantaneously if any default script plays an
/// `Acting` clip or moves an NPC at runtime).
fn is_generic_default_script(resref: &str) -> bool {
    let s = resref.to_ascii_lowercase();
    s.starts_with("k_def_") || s.starts_with("k_ai_") || s.starts_with("k_hen_")
}

fn scan_scripts(
    scripts: &[(String, String)],
    source: &dyn Source,
    catalog: Option<&Catalog>,
) -> ScriptFlags {
    let mut flags = ScriptFlags::default();
    let Some(cat) = catalog else {
        return flags;
    };
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (event, resref) in scripts {
        if resref.is_empty() || is_generic_default_script(resref) {
            continue;
        }
        // Only spawn, heartbeat, and user-defined scripts drive ongoing idle
        // choreography (combat/death/dialogue scripts run only on those events).
        let ev = event.to_ascii_lowercase();
        if !matches!(
            ev.as_str(),
            "scriptspawn" | "scriptheartbeat" | "scriptuserdefine"
        ) {
            continue;
        }
        let Some(bytes) = source.read(resref, ResType::NCS) else {
            continue;
        };
        let Ok(ncs) = Ncs::parse(&bytes) else {
            continue;
        };
        for ins in &ncs.code {
            if let Op::Action { routine, .. } = ins.op
                && let Some(r) = cat.routines.get(usize::from(routine))
            {
                let name = r.name.as_str();
                let is_anim = matches!(
                    name,
                    "ActionPlayAnimation" | "PlayAnimation" | "ActionSit" | "ActionInteractObject"
                );
                let is_move = matches!(
                    name,
                    "ActionMoveToLocation"
                        | "ActionMoveToObject"
                        | "ActionForceMoveToLocation"
                        | "ActionForceMoveToObject"
                        | "ActionRandomWalk"
                        | "ActionForceFollowObject"
                );
                let is_combat = matches!(
                    name,
                    "ActionAttack" | "DetermineCombatRound" | "ChangeToStandardFaction"
                );
                if is_anim {
                    flags.plays_animation = true;
                    seen.insert(name.to_string());
                }
                if is_move {
                    flags.moves_or_patrols = true;
                    seen.insert(name.to_string());
                }
                if is_combat {
                    flags.starts_combat = true;
                    seen.insert(name.to_string());
                }
            }
        }
    }
    flags.matched_routines = seen.into_iter().collect();
    flags
}

fn sample_dialogue(resref: &str, source: &dyn Source, tlk: Option<&Tlk>) -> Vec<String> {
    if resref.is_empty() {
        return Vec::new();
    }
    let Some(bytes) = source.read(resref, ResType::DLG) else {
        return Vec::new();
    };
    let Ok(dlg) = Dlg::parse(&bytes) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    let mut seen = BTreeSet::new();
    // Prefer starting entries first, then scan early entries.
    let mut order: Vec<usize> = dlg.starts.iter().map(|s| s.index as usize).collect();
    for i in 0..dlg.entries.len().min(12) {
        if !order.contains(&i) {
            order.push(i);
        }
    }
    for idx in order {
        let Some(node) = dlg.entries.get(idx) else {
            continue;
        };
        let line = resolve_locstring(&node.text, tlk)
            .replace(['\r', '\n'], " ")
            .trim()
            .to_string();
        if line.is_empty() || !seen.insert(line.clone()) {
            continue;
        }
        let clipped = if line.chars().count() > 160 {
            let s: String = line.chars().take(157).collect();
            format!("{s}...")
        } else {
            line
        };
        lines.push(clipped);
        if lines.len() >= 3 {
            break;
        }
    }
    lines
}

fn nearest_room(pos: [f32; 3], rooms: &[RoomSummary]) -> Option<String> {
    rooms
        .iter()
        .min_by(|a, b| {
            let da = (a.position[0] - pos[0]).powi(2) + (a.position[1] - pos[1]).powi(2);
            let db = (b.position[0] - pos[0]).powi(2) + (b.position[1] - pos[1]).powi(2);
            da.total_cmp(&db)
        })
        .map(|r| r.model.clone())
}

fn build_scene_dump(
    game: &str,
    module_name: &str,
    module: &ModuleIr,
    area: &AreaIr,
    source: &dyn Source,
    tlk: Option<&Tlk>,
    catalog: Option<&Catalog>,
) -> SceneDump {
    let area_name = area
        .name_strref
        .and_then(|id| tlk.and_then(|t| t.text(id)))
        .map(fmt_odyssey::code_page)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| resolve_title(&module.title, tlk));
    let area_name = if area_name.is_empty() {
        module_name.to_string()
    } else {
        area_name
    };

    let rooms: Vec<RoomSummary> = area
        .rooms
        .iter()
        .map(|r| RoomSummary {
            model: r.model.clone(),
            position: r.position,
        })
        .collect();

    // 1. Collect placeables.
    let mut placeables = Vec::new();
    for (idx, inst) in area
        .instances
        .iter()
        .enumerate()
        .filter(|(_, i)| i.kind == Kind::Placeable)
    {
        let tag = fmt_odyssey::code_page(&inst.tag);
        let id_base = if tag.is_empty() { &inst.template } else { &tag };
        let id = format!("p{:03}_{}", placeables.len(), sanitize_id_part(id_base));
        let name = resolve_title(&inst.name, tlk);
        placeables.push(PlaceableCard {
            id,
            instance_index: idx,
            tag,
            template: inst.template.clone(),
            name: if name.is_empty() {
                inst.template.clone()
            } else {
                name
            },
            position: inst.position,
            facing_deg: normalize_deg(inst.facing.to_degrees()),
            useable: inst.useable.unwrap_or(false),
            container: inst.container.unwrap_or(false),
        });
    }

    // 2. Collect NPCs with appearance, dialogue, and script flags.
    let mut tables = asset_odyssey::tables::Tables::default();
    let mut npcs: Vec<NpcCard> = Vec::new();
    let mut npc_facings_rad: Vec<f32> = Vec::new();

    for (idx, inst) in area
        .instances
        .iter()
        .enumerate()
        .filter(|(_, i)| i.kind == Kind::Creature)
    {
        let tag = fmt_odyssey::code_page(&inst.tag);
        let id_base = if tag.is_empty() { &inst.template } else { &tag };
        let id = format!("c{:02}_{}", npcs.len(), sanitize_id_part(id_base));

        let first = resolve_title(&inst.name, tlk);
        let last = resolve_title(&inst.last_name, tlk);
        let name = match (first.is_empty(), last.is_empty()) {
            (false, false) => format!("{first} {last}"),
            (false, true) => first,
            (true, false) => last,
            (true, true) => inst.template.clone(),
        };

        let look = creature::resolve_with(source, &inst.template, &mut tables).ok();
        let (model_type, body_model, head_model, is_humanoid, is_hologram, armed) = match look {
            Some(l) => {
                // Model types B, F, H, P are humanoid bodies in KOTOR 1 & TSL;
                // S and L are creature/droid/beast models.
                let humanoid = matches!(
                    l.model_type.to_ascii_uppercase().as_str(),
                    "B" | "F" | "H" | "P"
                );
                let armed = l.right_weapon.is_some() || l.left_weapon.is_some();
                (
                    l.model_type,
                    Some(l.body),
                    l.head,
                    humanoid,
                    l.hologram,
                    armed,
                )
            }
            None => (String::new(), None, None, false, false, false),
        };

        // In KOTOR's `repute.2da`, rows 1 (Hostile1) and 3 (Hostile2) are
        // standard hostile factions.
        let faction = inst.faction;
        let is_hostile_hint = matches!(faction, Some(1 | 3));

        let script_flags = scan_scripts(&inst.scripts, source, catalog);
        let dialogue_sample = sample_dialogue(&inst.conversation, source, tlk);

        let mut nearby_placeables: Vec<NearbyPlaceable> = placeables
            .iter()
            .filter_map(|p| {
                let d = ((p.position[0] - inst.position[0]).powi(2)
                    + (p.position[1] - inst.position[1]).powi(2))
                .sqrt();
                (d <= NEARBY_PLACEABLE_M).then(|| NearbyPlaceable {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    tag: p.tag.clone(),
                    template: p.template.clone(),
                    distance_m: (d * 100.0).round() / 100.0,
                    relative_bearing_deg: bearing_deg(inst.position, inst.facing, p.position)
                        .round(),
                    useable: p.useable,
                    container: p.container,
                })
            })
            .collect();
        nearby_placeables.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
        nearby_placeables.truncate(6);

        npcs.push(NpcCard {
            id,
            instance_index: idx,
            tag,
            template: inst.template.clone(),
            name,
            appearance_id: inst.appearance,
            model_type,
            body_model,
            head_model,
            is_humanoid,
            is_hologram,
            faction,
            is_hostile_hint,
            armed,
            position: inst.position,
            facing_deg: normalize_deg(inst.facing.to_degrees()).round(),
            room_hint: nearest_room(inst.position, &rooms),
            conversation: (!inst.conversation.is_empty()).then(|| inst.conversation.clone()),
            dialogue_sample,
            scripts: inst.scripts.clone(),
            script_flags,
            nearby_placeables,
            nearby_npcs: Vec::new(),
        });
        npc_facings_rad.push(inst.facing);
    }

    // 3. Populate nearby NPC social graph.
    let snapshot: Vec<(String, String, [f32; 3], f32, Option<u32>)> = npcs
        .iter()
        .zip(&npc_facings_rad)
        .map(|(n, &f)| (n.id.clone(), n.name.clone(), n.position, f, n.faction))
        .collect();

    for (i, npc) in npcs.iter_mut().enumerate() {
        let mut peers: Vec<NearbyNpc> = snapshot
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .filter_map(|(_, (oid, oname, opos, ofacing, ofaction))| {
                let d = ((opos[0] - npc.position[0]).powi(2) + (opos[1] - npc.position[1]).powi(2))
                    .sqrt();
                if d > NEARBY_NPC_M {
                    return None;
                }
                let b_ab = bearing_deg(npc.position, npc_facings_rad[i], *opos);
                let b_ba = bearing_deg(*opos, *ofacing, npc.position);
                Some(NearbyNpc {
                    id: oid.clone(),
                    name: oname.clone(),
                    distance_m: (d * 100.0).round() / 100.0,
                    relative_bearing_deg: b_ab.round(),
                    mutually_facing: b_ab.abs() <= 65.0 && b_ba.abs() <= 65.0,
                    same_faction: npc.faction.is_some() && npc.faction == *ofaction,
                })
            })
            .collect();
        peers.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
        peers.truncate(6);
        npc.nearby_npcs = peers;
    }

    let suggested_cameras = build_suggested_cameras(&npcs);

    SceneDump {
        schema_version: SCHEMA_VERSION,
        game: game.to_string(),
        module: module_name.to_string(),
        area_resref: area.resref.clone(),
        area_name,
        rooms,
        npcs,
        placeables,
        suggested_cameras,
    }
}

/// Clusters NPCs within 7m into room shots and computes angled camera commands
/// (`camera X Y Z YAW PITCH`) for `kjk module --headless --cmds`.
fn build_suggested_cameras(npcs: &[NpcCard]) -> Vec<SuggestedCamera> {
    let mut visited = vec![false; npcs.len()];
    let mut shots = Vec::new();

    for i in 0..npcs.len() {
        if visited[i] {
            continue;
        }
        let mut cluster = vec![i];
        visited[i] = true;
        let mut head = 0;
        while head < cluster.len() {
            let cur = cluster[head];
            head += 1;
            for j in 0..npcs.len() {
                if !visited[j] {
                    let dx = npcs[j].position[0] - npcs[cur].position[0];
                    let dy = npcs[j].position[1] - npcs[cur].position[1];
                    if (dx * dx + dy * dy).sqrt() <= 7.0 {
                        visited[j] = true;
                        cluster.push(j);
                    }
                }
            }
        }

        let n = cluster.len() as f32;
        let cx = cluster.iter().map(|&k| npcs[k].position[0]).sum::<f32>() / n;
        let cy = cluster.iter().map(|&k| npcs[k].position[1]).sum::<f32>() / n;
        let cz = cluster.iter().map(|&k| npcs[k].position[2]).sum::<f32>() / n;

        // Place camera 4.5m back at 2.4m height looking down slightly (-12°).
        let cam_x = cx;
        let cam_y = cy - 4.5;
        let cam_z = cz + 2.4;
        let yaw_deg = 90.0_f32;
        let pitch_deg = -12.0_f32;
        let label = format!("shot_{:02}", shots.len() + 1);
        let cmd = format!(
            "camera {:.2} {:.2} {:.2} {:.0} {:.0}; wait 10f; screenshot {label}",
            cam_x, cam_y, cam_z, yaw_deg, pitch_deg
        );
        shots.push(SuggestedCamera {
            label,
            position: [cam_x, cam_y, cam_z],
            yaw_deg,
            pitch_deg,
            covers_npcs: cluster.iter().map(|&k| npcs[k].id.clone()).collect(),
            cmd,
        });
    }
    shots
}

/// Renders `scene_dump.json`, `scene_cards.md`, and `choreography.template.json`
/// into `<out_dir>/<module>/`.
pub fn write_module_dump(out_dir: &Path, dump: &SceneDump) -> Result<(), String> {
    let mod_dir = out_dir.join(&dump.module);
    std::fs::create_dir_all(&mod_dir).map_err(|e| format!("mkdir {}: {e}", mod_dir.display()))?;

    let dump_json = serde_json::to_string_pretty(dump)
        .map_err(|e| format!("serializing scene_dump.json: {e}"))?;
    std::fs::write(mod_dir.join("scene_dump.json"), dump_json)
        .map_err(|e| format!("writing scene_dump.json: {e}"))?;

    let cards_md = render_scene_cards_md(dump);
    std::fs::write(mod_dir.join("scene_cards.md"), cards_md)
        .map_err(|e| format!("writing scene_cards.md: {e}"))?;

    let template = build_template_pack(dump);
    let template_json = serde_json::to_string_pretty(&template)
        .map_err(|e| format!("serializing choreography.template.json: {e}"))?;
    std::fs::write(mod_dir.join("choreography.template.json"), template_json)
        .map_err(|e| format!("writing choreography.template.json: {e}"))?;

    Ok(())
}

/// Builds a valid starter `ChoreographyPack` where every NPC is pre-populated
/// with its exact `npc_id` and safety-locked NPCs are pre-marked `do_not_touch`.
pub fn build_template_pack(dump: &SceneDump) -> ChoreographyPack {
    let assignments = dump
        .npcs
        .iter()
        .map(|npc| {
            let reason = if npc.is_hostile_hint {
                "Safety lock: hostile faction"
            } else if npc.is_hologram {
                "Safety lock: hologram"
            } else if npc.script_flags.has_choreography_conflict() {
                "Safety lock: existing script animation/movement"
            } else if !npc.is_humanoid {
                "Non-humanoid rig: keep do_not_touch or casual_idle_variety"
            } else {
                "TODO: infer role from scene_cards.md"
            };
            NpcAssignment {
                npc_id: npc.id.clone(),
                preset: BehaviorPreset::DoNotTouch,
                partner_ids: Vec::new(),
                target_placeable_id: None,
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: if reason.starts_with("Safety lock") {
                    1.0
                } else {
                    0.0
                },
                rationale: reason.to_string(),
            }
        })
        .collect();
    ChoreographyPack {
        schema_version: SCHEMA_VERSION,
        game: dump.game.clone(),
        module: dump.module.clone(),
        assignments,
    }
}

/// Formats compact, room-grouped Markdown scene cards tuned for a 16 GB VRAM
/// local model inside OpenCode.
pub fn render_scene_cards_md(dump: &SceneDump) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Scene Cards — `{}` ({})\n",
        dump.module, dump.area_name
    );
    let _ = writeln!(
        out,
        "- **Game:** `{}` · **Area:** `{}` · **NPCs:** {} · **Placeables:** {}",
        dump.game,
        dump.area_resref,
        dump.npcs.len(),
        dump.placeables.len()
    );
    let _ = writeln!(
        out,
        "- **Validate:** `cargo run -p launcher -- living-world validate living-world/modules/{}`",
        dump.module
    );

    if !dump.suggested_cameras.is_empty() {
        let joined: String = dump
            .suggested_cameras
            .iter()
            .map(|c| c.cmd.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        let _ = writeln!(
            out,
            "- **Vision QA Capture:**\n  ```powershell\n  cargo run -p launcher -- module {} {} --headless --cmds \"{joined}; quit\"\n  ```\n",
            dump.game, dump.module
        );
    }

    // Group NPCs by room_hint for small room-by-room context slices.
    let mut by_room: BTreeMap<String, Vec<&NpcCard>> = BTreeMap::new();
    for npc in &dump.npcs {
        let room = npc
            .room_hint
            .clone()
            .unwrap_or_else(|| "unassigned".to_string());
        by_room.entry(room).or_default().push(npc);
    }

    for (room, npcs) in by_room {
        let _ = writeln!(out, "---\n\n## Room `{room}` ({} NPCs)\n", npcs.len());
        for npc in npcs {
            let lock = if npc.is_hostile_hint {
                "LOCK:HOSTILE"
            } else if npc.is_hologram {
                "LOCK:HOLOGRAM"
            } else if npc.script_flags.has_choreography_conflict() {
                "LOCK:SCRIPTED"
            } else if !npc.is_humanoid {
                "NON-HUMANOID"
            } else {
                "ELIGIBLE"
            };
            let _ = writeln!(
                out,
                "### `{}` — {} (`{}`) [{}]",
                npc.id, npc.name, npc.template, lock
            );
            let _ = writeln!(
                out,
                "- **Rig:** `model_type={}`, `humanoid={}`, `body={}`, `armed={}`",
                npc.model_type,
                npc.is_humanoid,
                npc.body_model.as_deref().unwrap_or("?"),
                npc.armed
            );
            let _ = writeln!(
                out,
                "- **Pos:** `({:.2}, {:.2}, {:.2})` · **Facing:** `{:.0}°` · **Faction:** `{:?}`",
                npc.position[0], npc.position[1], npc.position[2], npc.facing_deg, npc.faction
            );
            if !npc.script_flags.matched_routines.is_empty() {
                let _ = writeln!(
                    out,
                    "- **Script routines:** `{}`",
                    npc.script_flags.matched_routines.join(", ")
                );
            }
            if !npc.dialogue_sample.is_empty() {
                let _ = writeln!(out, "- **Dialogue sample:**");
                for line in &npc.dialogue_sample {
                    let _ = writeln!(out, "  - \"{line}\"");
                }
            }
            if !npc.nearby_placeables.is_empty() {
                let _ = writeln!(out, "- **Nearby placeables (<=4.5m):**");
                for p in &npc.nearby_placeables {
                    let _ = writeln!(
                        out,
                        "  - `{}` — {} (`{}`, {:.2}m, bearing {:+.0}°, useable={})",
                        p.id, p.name, p.template, p.distance_m, p.relative_bearing_deg, p.useable
                    );
                }
            }
            if !npc.nearby_npcs.is_empty() {
                let _ = writeln!(out, "- **Nearby NPCs (<=4.0m):**");
                for o in &npc.nearby_npcs {
                    let _ = writeln!(
                        out,
                        "  - `{}` — {} ({:.2}m, bearing {:+.0}°, mutually_facing={}, same_faction={})",
                        o.id,
                        o.name,
                        o.distance_m,
                        o.relative_bearing_deg,
                        o.mutually_facing,
                        o.same_faction
                    );
                }
            }
            let _ = writeln!(out);
        }
    }
    out
}

#[allow(dead_code)]
fn _use_instance(_: &Instance) {}
