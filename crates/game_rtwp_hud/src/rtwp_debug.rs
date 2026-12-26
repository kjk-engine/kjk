//! Optional Classic KOTOR RTwP developer diagnostic overlay (`rtwp debug`)
//! and structured `DumpFacts["rtwp"]` / `Breadcrumbs::rtwp` / F12 `rtwp.json`
//! telemetry (Pillar 4).
//!
//! Zero per-frame cost while disabled in windowed play: `hear`, `crumb`, and
//! `draw` are gated by `run_if`, and `gather` runs only while the overlay is
//! enabled or on the rare frames a `dump` / `await` is due.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, RenderTarget};
use bevy::prelude::*;
use console::{DumpDue, DumpFacts};
use golden::diag::{
    Anim, Clip, CursorPick, GuiSoundFact, Me, Round, RtwpFacts, StickyTarget, UiFacts,
};
pub use kjk_game::hud_api::RtwpDebugRequests;
use kjk_game::hud_api::{
    ActiveCombatModes, AnimationRigMode, Cast, ClassicTarget, Headless, HudEvents, ModCursor,
    ModesPublished, OverlayCamera, OwnSeat, PlayView, PresentedSnapshot, RtwpDebugOverlayActive,
    SceneCamera, SceneSwap, Ui, UiSoundsHeard, UiSoundsPlayed, UiStepped, ViewModsStepped,
    register_report_part, set_crash_rtwp,
};
use mod_abi::view::{pick_flags, pick_kind};
use sim::Snapshot;
use ui::bus::BusValue;

const SOUND_RING_CAP: usize = 8;

/// Runtime state of the developer diagnostic overlay and telemetry ring.
#[derive(Resource)]
pub struct RtwpDebug {
    pub on: bool,
    pub facts: Option<RtwpFacts>,
    sounds: VecDeque<GuiSoundFact>,
    last_crumb: Option<Instant>,
    last_crumb_text: Option<String>,
    frame: u64,
}

impl Default for RtwpDebug {
    fn default() -> Self {
        let on = std::env::var("KJK_RTWP_DEBUG")
            .ok()
            .is_some_and(|v| matches!(v.as_str(), "1" | "true" | "TRUE" | "on" | "ON"));
        Self {
            on,
            facts: None,
            sounds: VecDeque::with_capacity(SOUND_RING_CAP),
            last_crumb: None,
            last_crumb_text: None,
            frame: 0,
        }
    }
}

#[derive(Component)]
struct RtwpDebugCamera;

#[derive(Component)]
struct RtwpDebugBox;

#[derive(Component)]
struct RtwpDebugText;

pub struct RtwpDebugPlugin;

impl Plugin for RtwpDebugPlugin {
    fn build(&self, app: &mut App) {
        let initial = RtwpDebug::default();
        let initial_on = initial.on;
        register_report_part(app, gather_report_part);
        app.insert_resource(initial)
            .insert_resource(RtwpDebugOverlayActive(initial_on))
            .init_resource::<RtwpDebugRequests>()
            .add_systems(
                Update,
                (
                    toggle.before(ViewModsStepped).before(gather),
                    hear.after(UiStepped)
                        .before(UiSoundsPlayed)
                        .run_if(wants_sounds),
                    gather
                        .after(ViewModsStepped)
                        .after(ModesPublished)
                        .before(console::ConsoleQueue)
                        .run_if(wants_gather),
                    crumb.after(gather),
                    draw.after(gather),
                ),
            );
    }
}

fn gather_report_part(world: &World) -> Option<(&'static str, Vec<u8>)> {
    let rtwp = gather_now(world);
    serde_json::to_vec_pretty(&rtwp)
        .ok()
        .map(|bytes| ("rtwp.json", bytes))
}

fn wants_sounds(debug: Res<RtwpDebug>, headless: Option<Res<Headless>>) -> bool {
    debug.on || headless.is_some_and(|h| h.0)
}

fn wants_gather(debug: Res<RtwpDebug>, facts: Res<DumpFacts>, due: Res<DumpDue>) -> bool {
    debug.on || (facts.wanted() && due.0)
}

fn toggle(
    mut debug: ResMut<RtwpDebug>,
    mut requests: ResMut<RtwpDebugRequests>,
    mut overlay_active: ResMut<RtwpDebugOverlayActive>,
) {
    debug.frame = debug.frame.wrapping_add(1);
    for cmd in requests.0.drain(..) {
        match cmd.as_str() {
            "on" | "1" | "true" => debug.on = true,
            "off" | "0" | "false" => debug.on = false,
            "toggle" => debug.on = !debug.on,
            "print" => {
                if let Some(facts) = &debug.facts {
                    info!(target: "rtwp", "\n{}", golden::diag::format_overlay(facts));
                } else {
                    info!(target: "rtwp", "RTWP telemetry not gathered yet (run `rtwp debug on` first)");
                }
            }
            _ => {}
        }
    }
    if overlay_active.0 != debug.on {
        overlay_active.0 = debug.on;
    }
}

fn hear(mut debug: ResMut<RtwpDebug>, heard: Option<Res<UiSoundsHeard>>) {
    let Some(heard) = heard else {
        return;
    };
    let frame = debug.frame;
    for sound in &heard.0 {
        if debug.sounds.len() >= SOUND_RING_CAP {
            debug.sounds.pop_front();
        }
        debug.sounds.push_back(GuiSoundFact {
            label: sound.label().to_string(),
            resref: None,
            frame,
        });
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::type_complexity)]
fn gather(
    mut debug: ResMut<RtwpDebug>,
    mut facts_out: ResMut<DumpFacts>,
    due: Res<DumpDue>,
    (presented, swap, own_seat): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<SceneSwap>>,
        Option<Res<OwnSeat>>,
    ),
    (modes, classic_target, mod_cursor, hud_events): (
        Option<Res<ActiveCombatModes>>,
        Option<Res<ClassicTarget>>,
        Option<Res<ModCursor>>,
        Option<Res<HudEvents>>,
    ),
    (ui, view): (Option<Res<Ui>>, Option<Res<PlayView>>),
) {
    let built = build_facts(
        debug.frame,
        debug.on,
        &debug.sounds,
        presented.as_deref(),
        swap.as_deref(),
        own_seat.as_deref(),
        modes.as_deref(),
        classic_target.as_deref(),
        mod_cursor.as_deref(),
        hud_events.as_deref(),
        ui.as_deref(),
        view.as_deref().map(PlayView::cast),
    );
    if due.0
        && facts_out.wanted()
        && let Ok(val) = serde_json::to_value(&built)
    {
        facts_out.0.insert("rtwp".to_string(), val);
    }
    debug.facts = Some(built);
}

fn crumb(mut debug: ResMut<RtwpDebug>) {
    if !debug.on {
        if debug.last_crumb_text.take().is_some() {
            set_crash_rtwp(None);
        }
        return;
    }
    let now = Instant::now();
    if debug
        .last_crumb
        .is_some_and(|t| now.duration_since(t).as_secs_f64() < 0.25)
    {
        return;
    }
    let Some(facts) = &debug.facts else {
        return;
    };
    let text = golden::diag::format_overlay(facts);
    if debug.last_crumb_text.as_deref() != Some(text.as_str()) {
        set_crash_rtwp(Some(text.clone()));
        debug.last_crumb_text = Some(text);
    }
    debug.last_crumb = Some(now);
}

#[allow(clippy::too_many_arguments)]
fn draw(
    mut commands: Commands,
    debug: Res<RtwpDebug>,
    scene: Query<Option<&RenderTarget>, SceneCamera>,
    mut cam_q: Query<(Entity, &mut Camera), With<RtwpDebugCamera>>,
    mut boxes: Query<&mut Visibility, With<RtwpDebugBox>>,
    mut labels: Query<&mut Text, With<RtwpDebugText>>,
) {
    if !debug.on {
        for (_, mut cam) in &mut cam_q {
            if cam.is_active {
                cam.is_active = false;
            }
        }
        for mut vis in &mut boxes {
            *vis = Visibility::Hidden;
        }
        return;
    }
    let cam_entity = if let Some((e, mut cam)) = cam_q.iter_mut().next() {
        if !cam.is_active {
            cam.is_active = true;
        }
        e
    } else {
        let Some(target) = scene.iter().next() else {
            return;
        };
        let mut cam = commands.spawn((
            Camera2d,
            Camera {
                order: 99,
                clear_color: ClearColorConfig::None,
                ..default()
            },
            RenderLayers::none(),
            OverlayCamera,
            RtwpDebugCamera,
        ));
        if let Some(target) = target {
            cam.insert(target.clone());
        }
        cam.id()
    };
    if boxes.is_empty() {
        commands
            .spawn((
                RtwpDebugBox,
                UiTargetCamera(cam_entity),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(10),
                    top: percent(30.0),
                    max_width: px(380),
                    padding: UiRect::axes(px(8), px(5)),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.68)),
                GlobalZIndex(999),
                Visibility::Inherited,
            ))
            .with_child((
                RtwpDebugText,
                Text::new(String::new()),
                TextFont::from_font_size(12.0),
                TextColor(Color::srgb(0.88, 0.96, 1.0)),
            ));
    } else {
        for mut vis in &mut boxes {
            *vis = Visibility::Inherited;
        }
    }
    let Some(facts) = &debug.facts else {
        return;
    };
    let text = golden::diag::format_overlay(facts);
    for mut label in &mut labels {
        if label.0 != text {
            label.0 = text.clone();
        }
    }
}

/// Builds a fresh `RtwpFacts` snapshot directly from `&World` (used by F12 bug
/// reports so `rtwp.json` is always captured even when `rtwp debug` is off).
pub fn gather_now(world: &World) -> RtwpFacts {
    let debug = world.get_resource::<RtwpDebug>();
    let frame = debug.map_or(0, |d| d.frame);
    let on = debug.is_some_and(|d| d.on);
    let empty = VecDeque::new();
    let sounds = debug.map_or(&empty, |d| &d.sounds);
    build_facts(
        frame,
        on,
        sounds,
        world.get_resource::<PresentedSnapshot>(),
        world.get_resource::<SceneSwap>(),
        world.get_resource::<OwnSeat>(),
        world.get_resource::<ActiveCombatModes>(),
        world.get_resource::<ClassicTarget>(),
        world.get_resource::<ModCursor>(),
        world.get_resource::<HudEvents>(),
        world.get_resource::<Ui>(),
        world.get_resource::<PlayView>().map(PlayView::cast),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_facts(
    frame: u64,
    overlay: bool,
    sounds: &VecDeque<GuiSoundFact>,
    presented: Option<&PresentedSnapshot>,
    swap: Option<&SceneSwap>,
    own_seat: Option<&OwnSeat>,
    modes: Option<&ActiveCombatModes>,
    classic_target: Option<&ClassicTarget>,
    mod_cursor: Option<&ModCursor>,
    hud_events: Option<&HudEvents>,
    ui: Option<&Ui>,
    cast: Option<&Cast>,
) -> RtwpFacts {
    let snap = presented.map(|p| p.0.current());
    let mode = modes.and_then(|m| m.0.first().cloned());
    let controls = ui
        .map(|u| ui::screens::combat_options::controls_preset(&u.vm).to_string())
        .unwrap_or_else(|| "default".to_string());

    let tick = snap.map_or(0, |s| s.tick);
    let paused = snap.is_some_and(|s| s.paused_by.is_some());

    let me_id = snap.and_then(|s| {
        let seat = own_seat.map_or(sim::Seat(0), |s| s.0);
        s.standing(seat)
            .or_else(|| s.body(seat))
            .map(|e| e.id)
            .or_else(|| s.entities.first().map(|e| e.id))
    });
    let me_entity = snap.and_then(|s| me_id.and_then(|id| s.entities.iter().find(|e| e.id == id)));

    // The round, the queue and the reticle are the keys of the mod whose
    // mode provides KOTOR's HUD (`UiDataBus::hud_mod_value`).
    let bus = ui.map(|u| &u.vm.bus);

    let cursor_pick = mod_cursor.and_then(|mc| {
        let pick = mc.pick?;
        let entity = (pick.entity_id != mod_abi::NO_ID).then_some(pick.entity_id);
        let (tag, name) = entity
            .and_then(|eid| entity_label(snap, swap, eid))
            .unwrap_or((None, None));
        Some(CursorPick {
            pointer: mc.pointer.unwrap_or([0.0, 0.0]),
            entity,
            tag,
            name,
            kind: pick_kind_name(pick.hit_kind).to_string(),
            flags: pick_flag_names(pick.flags),
            dist_m: pick.distance_m,
            walkable: pick.walkable != 0,
            icon: mc.icon.clone(),
            ui_captured: hud_events.is_some_and(|e| e.captured),
            world_click: mc.world_click,
        })
    });

    let sticky_id = classic_target
        .and_then(|c| c.entity_id)
        .map(|id| (id, "classic"))
        .or_else(|| {
            me_entity
                .and_then(|e| e.fighter.as_ref().and_then(|f| f.target))
                .map(|id| (id.0, "sim"))
        });

    let sticky_target = sticky_id.and_then(|(eid, source)| {
        let snap = snap?;
        let target_ent = snap.entities.iter().find(|e| e.id.0 == eid)?;
        let (tag, name) = entity_label(Some(snap), swap, eid).unwrap_or((None, None));
        let alive = target_ent.fighter.as_ref().is_none_or(|f| f.alive());
        let me_pos = me_entity.map_or([0.0; 3], |m| m.position);
        let dist_m = dist3(me_pos, target_ent.position);
        let los = check_los(snap, swap, me_pos, target_ent.position);
        let reticle = bus.and_then(|b| match b.hud_mod_value("reticle") {
            Some(BusValue::Vec2 { x, y, visible }) if *visible => Some([*x, *y]),
            _ => None,
        });
        let reticle_icon = bus.and_then(|b| match b.hud_mod_value("reticle_icon") {
            Some(BusValue::Icon(icon)) => icon.clone(),
            _ => None,
        });
        let hostile = reticle_icon.as_deref() == Some("hostilereticle")
            || (target_ent.fighter.is_some()
                && swap
                    .and_then(|s| s.level.module().map(|m| (s, m)))
                    .is_some_and(|(s, module)| {
                        let instances = sim::Instances::in_snapshot(&s.level, snap);
                        let standings = snap.standings(module);
                        let faction = target_ent
                            .fighter
                            .as_ref()
                            .and_then(|f| f.faction)
                            .or_else(|| target_ent.sheet.map(|sh| sh.faction))
                            .or_else(|| {
                                instances
                                    .of_entity(target_ent)
                                    .and_then(|f| f.sheet)
                                    .map(|sh| sh.faction)
                            })
                            .unwrap_or(sim::combat::sheet::factions::NEUTRAL);
                        let is_enemy =
                            standings.hostile(sim::combat::sheet::factions::PLAYER, faction);
                        let me = me_entity.map(|me| me.id);
                        sim::target::is_enemy_of(standings, (target_ent, faction), me, is_enemy)
                    }));
        Some(StickyTarget {
            entity: eid,
            tag,
            name,
            hostile,
            alive,
            los,
            dist_m,
            reticle,
            reticle_icon,
            source: source.to_string(),
        })
    });

    let round = build_round(bus);

    let weapon = me_id
        .and_then(|id| cast.and_then(|c| c.rtwp_weapon_state(id)))
        .unwrap_or_else(Default::default);
    let rig = cast
        .map(|c| format!("{:?}", c.anim_rig_mode()))
        .unwrap_or_else(|| "Unknown".to_string());
    // The locomotion the sim runs, from its active modes.
    let locomotion = match (snap, swap) {
        (Some(snap), Some(swap)) => {
            let specs = swap.level.sim_mode_specs();
            let modes = sim::ActiveSimModes::new(snap.active_sim_modes.clone(), &specs);
            format!("{:?}", modes.locomotion_mode())
        }
        _ if mode.is_some() => "GroundNav".to_string(),
        _ => "JaDefault".to_string(),
    };
    let me = Me {
        entity: me_id.map_or(0, |id| id.0),
        pos: me_entity.map_or([0.0; 3], |e| e.position),
        yaw_deg: me_entity.and_then(|e| e.player).map_or(0.0, |p| p.view[1]),
        hp: me_entity
            .and_then(|e| e.fighter.as_ref())
            .map_or(0, |f| f.whole_hp()),
        fp: me_entity
            .and_then(|e| e.fighter.as_ref())
            .map_or(0, |f| f.fp / 100),
        fp_max: me_entity
            .and_then(|e| e.sheet.as_ref())
            .map_or(0, |s| i32::from(s.max_fp)),
        sim_in_combat: snap.is_some_and(|s| s.in_combat),
        weapon,
        locomotion,
        rig,
    };

    // The driver's chosen clips are reported only while the Classic rig
    // draws them. Under Jedi Academy's rig no KOTOR clip is chosen.
    let native = cast.filter(|c| c.anim_rig_mode() == AnimationRigMode::OdysseyNative);
    let chosen = |id: sim::SimId| {
        native
            .and_then(|c| c.odyssey_runtime().selected_clip(id))
            .map(|sel| Clip {
                clip: sel.clip.clone(),
                looping: sel.looping,
                start_ms: sel.start_ms,
                exchange_id: sel.exchange_id,
            })
    };
    let own_clip = me_id.and_then(chosen);
    let target_clip = (sticky_target.as_ref()).and_then(|t| chosen(sim::SimId(t.entity)));
    let drawn = me_id.map_or_else(Vec::new, |id| {
        cast.map_or_else(Vec::new, |c| {
            (c.drawn_clips(id).iter())
                .map(|(clip, weight)| golden::diag::DrawnClip {
                    clip: clip.clone(),
                    weight: *weight,
                })
                .collect()
        })
    });
    let fading = me_id.is_some_and(|id| {
        cast.is_some_and(|c| {
            let now_ms = snap.map_or(0.0, |s| s.time_ms as f64);
            c.odyssey_runtime().is_cross_fading(id, now_ms)
        })
    });

    let ui_facts = UiFacts {
        hovered_hud_tag: ui.and_then(|u| u.hovered_hud_tag()),
        last_gui_sound: sounds.back().cloned(),
        recent_gui_sounds: sounds.iter().cloned().collect(),
        screen: ui.and_then(|u| u.stack.top()).map(|s| s.0.to_string()),
        pause_banners: u8::from(paused),
        overlay,
    };

    RtwpFacts {
        frame,
        tick,
        paused,
        mode,
        controls,
        cursor_pick,
        sticky_target,
        round,
        me,
        anim: Anim {
            own: own_clip,
            target: target_clip,
            fading,
            drawn,
        },
        ui: ui_facts,
    }
}

/// The round of the mod whose mode provides KOTOR's HUD, from its own keys
/// on `bus`. The round is empty while no active mode provides the HUD.
fn build_round(bus: Option<&ui::bus::UiDataBus>) -> Round {
    let Some(bus) = bus else {
        return Round::default();
    };
    let key = |name: &str| bus.hud_mod_value(name);
    let in_combat = matches!(key("in_combat"), Some(BusValue::Bool(true)));
    let progress = match key("round") {
        Some(BusValue::Float(f)) => Some(*f),
        Some(BusValue::Ratio(n, d)) if *d > 0.0 => Some(*n / *d),
        _ => None,
    };
    let mut queue = Vec::new();
    for slot in 0..4 {
        if let Some(BusValue::Icon(Some(icon))) = key(&format!("queue{slot}"))
            && !icon.is_empty()
        {
            queue.push(icon.clone());
        }
    }
    let queue_count = match key("queue_count") {
        Some(BusValue::Int(n)) => (*n).clamp(0, 255) as u8,
        _ => queue.len() as u8,
    };
    let active_slot = queue.first().cloned();
    let banner = match key("banner") {
        Some(BusValue::Text(t)) if !t.is_empty() => Some(t.clone()),
        _ => None,
    };
    let mut mod_debug = BTreeMap::new();
    for key in [
        "debug_round_state",
        "debug_active_slot",
        "debug_next_round_ms",
        "debug_blows",
    ] {
        if let Some(val) = bus.hud_mod_value(key) {
            let text = match val {
                BusValue::Text(s) => s.clone(),
                BusValue::Int(n) => n.to_string(),
                BusValue::Float(f) => format!("{f:.2}"),
                BusValue::Bool(b) => b.to_string(),
                BusValue::Icon(Some(s)) => s.clone(),
                _ => continue,
            };
            mod_debug.insert(key.to_string(), text);
        }
    }
    Round {
        in_combat,
        progress,
        queue_count,
        queue,
        active_slot,
        banner,
        mod_debug,
    }
}

fn entity_label(
    snap: Option<&Snapshot>,
    swap: Option<&SceneSwap>,
    eid: u32,
) -> Option<(Option<String>, Option<String>)> {
    let snap = snap?;
    let swap = swap?;
    let ent = snap.entities.iter().find(|e| e.id.0 == eid)?;
    let instances = sim::Instances::in_snapshot(&swap.level, snap);
    let facts = instances.of_entity(ent)?;
    let tag = (!facts.tag.is_empty()).then(|| facts.tag.clone());
    let name = (!facts.name.is_empty()).then(|| facts.name.clone());
    Some((tag, name))
}

fn check_los(snap: &Snapshot, swap: Option<&SceneSwap>, from_m: [f32; 3], to_m: [f32; 3]) -> bool {
    let Some(swap) = swap else {
        return true;
    };
    let states = swap.level.states_in(snap);
    let eye = [from_m[0], from_m[1], from_m[2] + 1.5];
    let chest = [to_m[0], to_m[1], to_m[2] + 1.1];
    let hit = swap.level.line_unremembered(states.as_deref(), eye, chest);
    hit.fraction >= 0.99 && !hit.start_solid
}

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn pick_kind_name(kind: u32) -> &'static str {
    match kind {
        pick_kind::ACTOR => "actor",
        pick_kind::PLACEABLE => "placeable",
        pick_kind::DOOR => "door",
        pick_kind::TRIGGER => "trigger",
        pick_kind::GROUND => "ground",
        pick_kind::MINE => "mine",
        _ => "none",
    }
}

fn pick_flag_names(flags: u32) -> Vec<String> {
    let mut out = Vec::new();
    if flags & pick_flags::HOSTILE != 0 {
        out.push("hostile".into());
    }
    if flags & pick_flags::PARTY != 0 {
        out.push("party".into());
    }
    if flags & pick_flags::TALKABLE != 0 {
        out.push("talkable".into());
    }
    if flags & pick_flags::LOCKED != 0 {
        out.push("locked".into());
    }
    if flags & pick_flags::USABLE != 0 {
        out.push("usable".into());
    }
    out
}
