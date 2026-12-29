//! Client-side Classic KOTOR combat (RTwP) HUD, cursor picking, reticles,
//! gamepad target cycling, action bar model and diagnostics.
//!
//! Runs natively in `Update` inside [`kjk_game::hud_api::ViewModsStepped`]
//! whenever the Classic mode is active, without depending on `combat_rtwp`.

pub mod controls;
pub mod cursor_pick;
pub mod kotor_hud_model;
pub mod rows;
pub mod rtwp_debug;
pub mod ui_data;

use bevy::prelude::*;
pub use kjk_game::hud_api::active_native_hud_mod;
use kjk_game::hud_api::{
    Acted, Actions, ActiveCombatModes, ActiveModInputs, ActiveModeCapabilities, ClassicTarget,
    ClassicTargetContext, ClassicTargetKind, CombatModeIds, Device, DrawnTargets, FrameWorld,
    FrameWorldArgs, HudEvents, HudEventsDispatched, HudShown, IncomingModNotices, KeyAction,
    KotorHudLayouts, LastSceneCamera, ModActions, ModCursor, ModKeyMap, ModPadMap, ModeGeneration,
    ModesPublished, MovieShowing, NativeKotorHudRegistered, Outgoing, OwnSeat, PadMap, PadPresses,
    PhotoMode, PresentedSnapshot, ReplyInput, SceneSwap, ScriptedPointer, TargetViewProjected,
    TargetViewUpdated, Targeted, Ui, UiFloated, UiStepped, ViewInputTracker, ViewModRuntime,
    ViewModsBaseStepped, ViewModsStepped, body_sheet, build_frame_world, hud_installed,
    photo_mode_off, pointer_state, register_builtin_ui_layer, resolve_targeted_object,
    sample_held_view_inputs, view_camera_of,
};
use mod_abi::view::{
    ViewEntity, ViewPointerState, ViewScreenPoint, WorldPickResult, cursor_mode, pointer_buttons,
    pointer_flags, ui_event_kind,
};
use ui::bus::{UiDataBus, UiEventKind};
use ui::rtwp::HudInput;

/// `MOD_NOTICE_TAG_PAUSE_REASON`: the sim notice tag carrying the autopause reason.
pub const NOTICE_PAUSE_REASON: u16 = 0xFF03;

/// Host queries the Classic HUD makes for one frame.
pub trait ClassicFrameHost {
    fn entity(&self, id: u32) -> Option<ViewEntity>;
    fn entities(&self) -> &[ViewEntity];
    fn pick_world(&self, x: f32, y: f32, max_m: f32) -> Option<WorldPickResult>;
    fn project_to_screen(&self, point: [f32; 3]) -> Option<ViewScreenPoint>;
    fn reticle_point(&self, entity_id: u32) -> Option<[f32; 3]>;
    fn has_los(&self, a: [f32; 3], b: [f32; 3]) -> bool;
}

impl ClassicFrameHost for FrameWorld {
    fn entity(&self, id: u32) -> Option<ViewEntity> {
        self.entity(id)
    }

    fn entities(&self) -> &[ViewEntity] {
        self.entities()
    }

    fn pick_world(&self, x: f32, y: f32, max_m: f32) -> Option<WorldPickResult> {
        self.pick_world(x, y, max_m)
    }

    fn project_to_screen(&self, point: [f32; 3]) -> Option<ViewScreenPoint> {
        self.project(point)
    }

    fn reticle_point(&self, entity_id: u32) -> Option<[f32; 3]> {
        self.reticle_point(entity_id)
    }

    fn has_los(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        self.has_los(a, b)
    }
}

/// Per-frame inputs passed to [`RtwpHudState::step_frame`].
pub struct ClassicFrameInput<'a> {
    pub view_ms: u64,
    pub dt_secs: f32,
    pub own_entity: u32,
    pub target_entity: u32,
    pub tsl: bool,
    pub paused: bool,
    pub in_combat: bool,
    pub debug_overlay: bool,
    pub pointer: ViewPointerState,
    pub camera_pos: Option<[f32; 3]>,
    pub view_pressed_mask: u64,
    pub ui_events: &'a [(u16, String, i32)],
    pub pause_reason_notice: Option<u16>,
    pub hud_row: Option<rows::HudSync>,
}

/// Cursor and raw world pick produced by one frame of the Classic HUD.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassicFrameOutput {
    pub cursor_mode: u32,
    pub cursor_icon: &'static str,
    pub raw_pick: Option<WorldPickResult>,
    pub over_world: bool,
}

/// Persistent client state of the Classic HUD across frames.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct RtwpHudState {
    pub pause_reason: Option<u16>,
    pub move_cancelled_at: Option<u64>,
    pub debug_published: bool,
    pub controls: controls::ViewControlState,
    pub zoom: cursor_pick::Zoom,
    pub active_mod: Option<String>,
    pub drag_from: Option<[f32; 2]>,
}

impl RtwpHudState {
    /// Clears all per-session Classic HUD state.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Current gamepad soft-lock target ID (or `mod_abi::NO_ID`).
    pub fn soft_target(&self) -> u32 {
        self.controls.soft_target()
    }

    /// Runs one frame of Classic cursor picking, controls, reticles and
    /// `UiDataBus` publishing for `mod_id`.
    pub fn step_frame(
        &mut self,
        mod_id: &str,
        input: &ClassicFrameInput<'_>,
        host: &impl ClassicFrameHost,
        bus: &mut UiDataBus,
        send: impl FnMut(&str, Vec<u8>),
    ) -> ClassicFrameOutput {
        let (pointer, raw_pick, over_world, cursor_icon) = cursor_pick::update(input, host);
        controls::update(&mut self.controls, input, &pointer, host, send);
        cursor_pick::update_reticle(
            &mut self.zoom,
            input,
            &pointer,
            self.controls.soft_target(),
            host,
            bus,
            mod_id,
        );

        if let Some(reason) = input.pause_reason_notice {
            self.pause_reason = Some(reason);
        }
        if !input.paused {
            self.pause_reason = None;
        }
        let row = input.hud_row.unwrap_or_else(Default::default);
        self.move_cancelled_at = match (row.move_cancelled, self.move_cancelled_at) {
            (false, _) => None,
            (true, None) => Some(input.view_ms),
            (true, at) => at,
        };
        let clear_debug = !input.debug_overlay && self.debug_published;
        self.debug_published = input.debug_overlay;

        let hud_input = HudInput {
            view_ms: input.view_ms,
            tsl: input.tsl,
            paused: input.paused,
            pause_reason: self.pause_reason,
            in_round: row.in_round,
            auto_attack: row.auto_attack,
            closing: row.closing,
            move_cancelled_at: self.move_cancelled_at,
            queue_len: row.queue_len,
            queue: rows::queued_slots(&row),
            round_start_ms: row.round_start_ms,
            round_ms: row.round_ms,
            debug_overlay: input.debug_overlay,
            clear_debug,
        };
        ui::rtwp::publish(bus, mod_id, &hud_input);

        ClassicFrameOutput {
            cursor_mode: cursor_mode::FREE_RMB_ORBIT,
            cursor_icon,
            raw_pick,
            over_world,
        }
    }
}

/// Plugin registering the Classic HUD resources, built-in UI layer,
/// diagnostic overlay, and per-frame update systems.
pub struct RtwpPlugin;

impl Plugin for RtwpPlugin {
    fn build(&self, app: &mut App) {
        register_builtin_ui_layer(app, ui_data::builtin_ui_layer());
        app.insert_resource(NativeKotorHudRegistered)
            .add_plugins(rtwp_debug::RtwpDebugPlugin)
            .init_resource::<RtwpHudState>()
            .init_resource::<kotor_hud_model::KotorHudModel>()
            .init_resource::<KotorHudLayouts>()
            .add_systems(
                Update,
                (
                    reset_classic_hud_state
                        .after(ModesPublished)
                        .before(ViewModsStepped)
                        .before(HudShown)
                        .before(UiStepped),
                    step_classic_hud
                        .in_set(ViewModsStepped)
                        .after(ViewModsBaseStepped)
                        .after(ModesPublished)
                        .before(UiStepped),
                    sync_classic_bar
                        .run_if(hud_installed)
                        .after(HudShown)
                        .before(console::ConsoleQueue)
                        .before(UiStepped),
                    dispatch_classic_hud_events
                        .in_set(HudEventsDispatched)
                        .after(UiStepped),
                    navigate_kotor_hud
                        .after(HudEventsDispatched)
                        .after(dispatch_classic_hud_events),
                ),
            )
            .add_systems(
                kjk_game::hud_api::SessionTransition,
                teardown_on_session_end.after(kjk_game::hud_api::SessionLifecycle),
            )
            .add_systems(
                PostUpdate,
                sync_classic_target
                    .run_if(photo_mode_off)
                    .after(TargetViewUpdated)
                    .before(TargetViewProjected)
                    .before(UiFloated),
            );
    }
}

/// Resets Classic HUD resources whenever [`ModeGeneration`] reports a scene
/// change or combat mode switch.
fn reset_classic_hud_state(
    mode_gen: Option<Res<ModeGeneration>>,
    mut hud_model: ResMut<kotor_hud_model::KotorHudModel>,
    mut rtwp_state: ResMut<RtwpHudState>,
    mut ui: Option<ResMut<Ui>>,
) {
    let changed = mode_gen
        .as_deref()
        .is_some_and(|g| g.scene_changed || g.mode_changed);
    if !changed {
        return;
    }
    *hud_model = Default::default();
    let prev_mod = rtwp_state.active_mod.take();
    rtwp_state.reset();
    if let (Some(prev), Some(ui)) = (prev_mod, ui.as_deref_mut()) {
        ui.vm.bus.clear_mod(&prev);
    }
}

/// Resets Classic HUD resources when `SessionGen` advances on an in-process
/// return to the main menu.
fn teardown_on_session_end(
    session_gen: Option<Res<kjk_game::hud_api::SessionGen>>,
    mut hud_model: ResMut<kotor_hud_model::KotorHudModel>,
    mut rtwp_state: ResMut<RtwpHudState>,
    mut seen: Local<u64>,
) {
    let current = session_gen.as_deref().map_or(0, |g| g.0);
    if current == *seen {
        return;
    }
    *seen = current;
    *hud_model = Default::default();
    rtwp_state.reset();
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn step_classic_hud(
    time: Res<Time>,
    mut state: ResMut<RtwpHudState>,
    mut notices: ResMut<IncomingModNotices>,
    (mut input_tracker, last_cam, mut hud_events, mut mod_cursor): (
        ResMut<ViewInputTracker>,
        Res<LastSceneCamera>,
        ResMut<HudEvents>,
        ResMut<ModCursor>,
    ),
    (presented, own_seat, swap, targeted, drawn): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<SceneSwap>>,
        Option<Res<Targeted>>,
        Option<Res<DrawnTargets>>,
    ),
    mut ui: Option<ResMut<Ui>>,
    (mod_inputs, mut outgoing, mod_keys, mod_pads, mod_actions): (
        Option<Res<ActiveModInputs>>,
        Option<ResMut<Outgoing>>,
        Option<Res<ModKeyMap>>,
        Option<Res<ModPadMap>>,
        Option<Res<ModActions>>,
    ),
    (windows, mouse_buttons, scroll, gamepads): (
        Query<(&Window, &bevy::window::CursorOptions), With<bevy::window::PrimaryWindow>>,
        Option<Res<ButtonInput<MouseButton>>>,
        Option<Res<bevy::input::mouse::AccumulatedMouseScroll>>,
        Query<&Gamepad>,
    ),
    (
        mode_ids,
        active_modes,
        active_caps,
        view_runtime,
        classic_target,
        rtwp_debug,
        scripted_ptr,
        mode_gen,
    ): (
        Option<Res<CombatModeIds>>,
        Res<ActiveCombatModes>,
        Option<Res<ActiveModeCapabilities>>,
        Option<Res<ViewModRuntime>>,
        Option<Res<ClassicTarget>>,
        Option<Res<rtwp_debug::RtwpDebug>>,
        Option<Res<ScriptedPointer>>,
        Option<Res<ModeGeneration>>,
    ),
) {
    let scene_changed = mode_gen.as_deref().is_some_and(|g| g.scene_changed);
    let mode_changed = mode_gen.as_deref().is_some_and(|g| g.mode_changed);
    if scene_changed || mode_changed {
        let prev_mod = state.active_mod.take();
        state.reset();
        if let (Some(prev), Some(ui)) = (prev_mod, ui.as_deref_mut()) {
            ui.vm.bus.clear_mod(&prev);
        }
    }

    let Some(mod_id) = active_native_hud_mod(active_caps.as_deref(), view_runtime.as_deref())
    else {
        if let Some(prev) = state.active_mod.take() {
            state.reset();
            if let Some(ui) = ui.as_deref_mut() {
                ui.vm.bus.clear_mod(&prev);
            }
        }
        return;
    };
    if let Some(prev) = state.active_mod.as_deref()
        && !prev.eq_ignore_ascii_case(mod_id)
    {
        let prev_owned = prev.to_string();
        state.reset();
        if let Some(ui) = ui.as_deref_mut() {
            ui.vm.bus.clear_mod(&prev_owned);
        }
    }
    if state.active_mod.as_deref() != Some(mod_id) {
        state.active_mod = Some(mod_id.to_string());
    }

    let Some(presented) = presented.as_deref() else {
        return;
    };
    let current = presented.0.current();

    let drained = {
        let shared = notices.take_drained();
        if !shared.is_empty() {
            shared
        } else {
            notices.drain_through(current.tick)
        }
    };
    let classic_mod_index = mode_ids.as_deref().and_then(|ids| {
        ids.0
            .iter()
            .find(|(_, id)| id.eq_ignore_ascii_case(mod_id))
            .map(|(&idx, _)| idx)
    });
    let mut pause_reason_notice = None;
    for notice in drained {
        if classic_mod_index.is_none_or(|idx| notice.mod_index == idx)
            && notice.tag == NOTICE_PAUSE_REASON
            && notice.payload.len() >= 2
        {
            pause_reason_notice = Some(u16::from_le_bytes([notice.payload[0], notice.payload[1]]));
        }
    }

    let ui_events = std::mem::take(&mut hud_events.view);
    hud_events.wanted = true;

    let ui_open = ui.as_deref().is_some_and(|u| u.stack.is_open());
    let talking = !current.talk.conversations.is_empty();
    let held_by_mod = sample_held_view_inputs(
        mod_keys.as_deref(),
        mod_actions.as_deref(),
        mod_pads.as_deref(),
        mode_ids.as_deref(),
        &active_modes,
        &gamepads,
        !ui_open && !talking,
    );
    let held = held_by_mod.get(mod_id).copied().unwrap_or(0);
    let prev = input_tracker
        .prev_held
        .insert(mod_id.to_string(), held)
        .unwrap_or(0);
    let view_pressed_mask = held & !prev;

    let win_opt = windows.iter().next();
    let cur_pt = scripted_ptr
        .as_deref()
        .and_then(|s| s.resolved)
        .or_else(|| {
            win_opt
                .filter(|(_, opts)| opts.visible)
                .and_then(|(w, _)| w.cursor_position())
                .map(|v| [v.x, v.y])
        });
    let live_hud_captured =
        cur_pt.is_some_and(|pt| ui.as_deref_mut().is_some_and(|u| u.captures_hud_point(pt)));
    let pointer = pointer_state(
        win_opt,
        scripted_ptr.as_deref(),
        mouse_buttons.as_deref(),
        scroll.as_deref(),
        live_hud_captured || ui_open,
        &mut state.drag_from,
    );

    let camera = view_camera_of(&last_cam);
    let hover_hold = ui
        .as_deref()
        .is_some_and(|u| ui::screens::combat_options::hover_hold(&u.vm));
    let held_hover = (mod_cursor.pick)
        .filter(|pick| hover_hold && pick.entity_id != mod_abi::NO_ID)
        .map(|pick| pick.entity_id);
    let targeted_object =
        resolve_targeted_object(current, classic_target.as_deref(), targeted.as_deref());
    let mut world = build_frame_world(FrameWorldArgs {
        current,
        prev: presented.0.previous(),
        alpha: presented.0.alpha(),
        level: swap.as_deref().map(|s| &s.level),
        own_seat: own_seat.as_deref().map(|s| s.0),
        targeted_object,
        camera,
        drawn: drawn.as_deref(),
        held_hover,
        build_ext: false,
    });
    if let Some(id) = classic_target.as_deref().and_then(|ct| ct.entity_id)
        && world.target_entity == mod_abi::NO_ID
        && world.entity(id).is_some()
    {
        world.target_entity = id;
    }

    // Target cycling on LT/RT is unified through `combat_modes::cycle_classic_target`
    // when `ClassicTarget` is present so triggers cycle hostiles in combat and
    // all selectable objects out of combat without double-sending `target_changed`.
    let view_pressed_mask = if classic_target.is_some() {
        view_pressed_mask & !(controls::BIT_TARGET_PREV | controls::BIT_TARGET_NEXT)
    } else {
        view_pressed_mask
    };

    let hud_row = rows::own_hud_row(current, mod_id, world.own_entity);
    let paused = current.paused_by.is_some();
    let frame_input = ClassicFrameInput {
        view_ms: current.time_ms,
        dt_secs: time.delta_secs(),
        own_entity: world.own_entity,
        target_entity: world.target_entity,
        tsl: world.tsl,
        paused,
        in_combat: current.in_combat,
        debug_overlay: rtwp_debug.is_some_and(|d| d.on),
        pointer,
        camera_pos: Some(last_cam.pos),
        view_pressed_mask,
        ui_events: &ui_events,
        pause_reason_notice,
        hud_row,
    };
    let mut bus_fallback = UiDataBus::default();
    let bus = match ui.as_deref_mut() {
        Some(u) => &mut u.vm.bus,
        None => &mut bus_fallback,
    };
    let send = |input_id: &str, payload: Vec<u8>| {
        if let (Some(inputs), Some(out)) = (mod_inputs.as_deref(), outgoing.as_deref_mut())
            && let Some(resolved) = inputs.0.resolve_action(mod_id, input_id)
        {
            out.0.extend(session::mod_hooks::mod_input_actions(
                resolved, payload, paused,
            ));
        }
    };
    let out = state.step_frame(mod_id, &frame_input, &world, bus, send);

    let has_pick = out.over_world && out.raw_pick.is_some();
    let next_cursor = ModCursor {
        mode: Some(out.cursor_mode),
        icon: Some(out.cursor_icon.to_string()),
        pick: out.raw_pick,
        pointer: has_pick.then_some([pointer.cursor_x, pointer.cursor_y]),
        world_click: has_pick
            && pointer.pressed(pointer_buttons::LEFT)
            && pointer.flags & pointer_flags::DRAGGING == 0,
    };
    if *mod_cursor != next_cursor {
        *mod_cursor = next_cursor;
    }
}

/// The mode's inputs that use a slot of the bar, and a column of the target
/// menu, at once: the original games' number keys.
const BAR_SLOTS: [&str; 6] = [
    "key_bar_1",
    "key_bar_2",
    "key_bar_3",
    "key_bar_4",
    "key_bar_5",
    "key_bar_6",
];
const TARGET_COLUMNS: [&str; 3] = ["key_target_1", "key_target_2", "key_target_3"];

/// The chord the player has the mode's input `id` on, if any.
fn input_chord(pads: Option<&ModPadMap>, id: &str) -> Option<kjk_game::pad::Chord> {
    (pads?.entries.iter())
        .find(|(entry, _)| entry.input_id == id)
        .and_then(|(_, chord)| *chord)
}

/// The picture of `chord` for a prompt: whole, or with the modifier `held`
/// its button alone.
fn chord_badge(chord: kjk_game::pad::Chord, held: bool, pad_kind: &str) -> String {
    let kind = if pad_kind.is_empty() {
        "xbox"
    } else {
        pad_kind
    };
    let shown = kjk_game::pad::Chord {
        held: false,
        modifier: chord.modifier.filter(|_| !held),
        ..chord
    };
    ui::icons::pad_texture(kind, &shown.name())
}

/// Sets gamepad prompt badges on the Classic personal action bar when a
/// controller is in use. A slot with a button of its own (`BAR_SLOTS`) shows
/// it. Else the modifier badge (`LB`) rests on the selected slot until held,
/// and switches to Use bar item's button (`A`) with the slot lit while held.
#[allow(clippy::too_many_arguments)]
fn apply_classic_bar_pad_prompts(
    slots: &mut [ui::vm::BarSlot],
    selected: usize,
    nav_active: bool,
    pad_playing: bool,
    pad_kind: &str,
    modifier: GamepadButton,
    pads: Option<&ModPadMap>,
) {
    let kind = if pad_kind.is_empty() {
        "xbox"
    } else {
        pad_kind
    };
    let uses = match pads {
        Some(_) => input_chord(pads, "bar_use").map(|chord| chord_badge(chord, true, pad_kind)),
        None => Some(ui::icons::pad_texture(kind, "South")),
    };
    let badge = if nav_active {
        uses
    } else {
        Some(ui::icons::pad_texture(kind, &format!("{modifier:?}")))
    }
    .filter(|_| pad_playing);
    for (i, slot) in slots.iter_mut().enumerate() {
        slot.lit = nav_active && i == selected;
        let own = (BAR_SLOTS.get(i))
            .and_then(|id| input_chord(pads, id))
            .filter(|_| pad_playing);
        slot.key = if let Some(own) = own {
            ui::vm::KeyLabel {
                badge: Some(chord_badge(own, nav_active, pad_kind)),
                words: Vec::new(),
            }
        } else if i == selected {
            ui::vm::KeyLabel {
                badge: badge.clone(),
                words: Vec::new(),
            }
        } else {
            ui::vm::KeyLabel::default()
        };
    }
}

/// Populates the Classic personal action bar on `ui.vm.hud` and publishes its
/// selected icons onto the UI data bus right after `hud::show`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn sync_classic_bar(
    presented: Option<Res<PresentedSnapshot>>,
    own: Option<Res<OwnSeat>>,
    swap: Option<Res<SceneSwap>>,
    (presses, pad_map, mod_pads): (
        Option<Res<PadPresses>>,
        Option<Res<PadMap>>,
        Option<Res<ModPadMap>>,
    ),
    (replies, showing, photo): (
        Option<Res<ReplyInput>>,
        Option<Res<MovieShowing>>,
        Option<Res<PhotoMode>>,
    ),
    mut ui: Option<ResMut<Ui>>,
    mut hud_model: ResMut<kotor_hud_model::KotorHudModel>,
    hud_layouts: Option<Res<KotorHudLayouts>>,
) {
    let (Some(presented), Some(own), Some(ui)) = (presented, own, ui.as_deref_mut()) else {
        return;
    };
    if !ui::screens::hud::classic(&ui.vm) {
        hud_model.active = false;
        hud_model.bar_nav_active = false;
        return;
    }
    let busy = ui.stack.is_open()
        || showing.is_some_and(|s| s.0)
        || replies.is_some_and(|r| r.active)
        || photo.is_some_and(|p| p.is_on());
    let by_keys = hud_model.by_keys == Some(kotor_hud_model::ByKeys::ActionBar);
    hud_model.bar_nav_active =
        !busy && (by_keys || presses.as_deref().is_some_and(|p| p.modifier_held));
    let snapshot = presented.0.current();
    let Some((entity, sheet)) = swap
        .as_ref()
        .and_then(|swap| body_sheet(snapshot, own.0, &swap.level))
    else {
        return;
    };
    let Some(fighter) = entity.fighter.as_ref() else {
        return;
    };
    let library = swap.as_ref().and_then(|swap| swap.level.scripts());
    let tsl = swap
        .as_ref()
        .and_then(|swap| swap.level.module())
        .is_some_and(|module| module.game == "tsl");
    let hud_mod = ui.vm.bus.hud_mod();
    let layout = hud_layouts.as_deref().map_or_else(
        || kotor_hud_model::KotorHudModel::default_layout(tsl),
        |layouts| layouts.for_mod(hud_mod.as_deref(), tsl),
    );
    let mut slots = hud_model.rebuild_bar(
        ui.assets.as_mut(),
        snapshot,
        (entity.id, &sheet, fighter),
        library,
        &layout,
    );
    let modifier = pad_map
        .as_deref()
        .and_then(PadMap::modifier)
        .unwrap_or(GamepadButton::LeftTrigger);
    apply_classic_bar_pad_prompts(
        &mut slots,
        hud_model.selected_bar_slot,
        hud_model.bar_nav_active,
        ui.vm.pad_playing,
        &ui.vm.pad_kind,
        modifier,
        mod_pads.as_deref(),
    );
    if let Some(mod_id) = hud_mod.as_deref() {
        hud_model.publish_to_bus(&mut ui.vm.bus, mod_id);
    }
    if let Some(hud) = ui.vm.hud.as_mut() {
        hud.classic_bar = slots;
    }
}

/// Rebuilds the Classic 3-column target menu right after `target_view::target`
/// and writes the selected columns onto `ui.vm.target` and the UI data bus.
#[allow(clippy::too_many_arguments)]
fn sync_classic_target(
    mut classic_ctx: Option<ResMut<ClassicTargetContext>>,
    presented: Option<Res<PresentedSnapshot>>,
    swap: Option<Res<SceneSwap>>,
    mut ui: Option<ResMut<Ui>>,
    mut hud_model: ResMut<kotor_hud_model::KotorHudModel>,
    mod_pads: Option<Res<ModPadMap>>,
) {
    let direct = |vm: &ui::vm::ViewModel| -> Vec<Option<String>> {
        (TARGET_COLUMNS.iter().filter(|_| vm.pad_playing))
            .map(|id| {
                let chord = input_chord(mod_pads.as_deref(), id)?;
                Some(chord_badge(chord, false, &vm.pad_kind))
            })
            .collect()
    };
    let Some(classic_ctx) = classic_ctx.as_deref_mut() else {
        return;
    };
    let kind = std::mem::take(&mut classic_ctx.0);
    match kind {
        ClassicTargetKind::Inactive => {
            hud_model.target_active = false;
        }
        ClassicTargetKind::Cleared => {
            hud_model.target_active = false;
            hud_model.target_entity = mod_abi::NO_ID;
            if let Some(ui) = ui.as_deref_mut()
                && let Some(hud_mod) = ui.vm.bus.hud_mod()
            {
                hud_model.publish_to_bus(&mut ui.vm.bus, &hud_mod);
            }
        }
        ClassicTargetKind::HostileCreature {
            me_id,
            target_id,
            sheet,
        } => {
            let (Some(presented), Some(swap), Some(ui)) =
                (presented.as_deref(), swap.as_deref(), ui.as_deref_mut())
            else {
                return;
            };
            let snapshot = presented.0.current();
            let Some(me) = snapshot.entities.iter().find(|e| e.id == me_id) else {
                return;
            };
            let built = hud_model.rebuild_target_cols(
                ui.assets.as_mut(),
                snapshot,
                &swap.level,
                me,
                sheet,
                target_id,
            );
            if let Some(hud_mod) = ui.vm.bus.hud_mod() {
                hud_model.publish_to_bus(&mut ui.vm.bus, &hud_mod);
            }
            let direct = direct(&ui.vm);
            if let Some(target) = ui.vm.target.as_mut() {
                target.actions = built;
                target.direct = direct;
                target.classic_columns = hud_model.target_active;
                target.by_keys = hud_model.by_keys.is_some();
                if hud_model.target_active {
                    target.selected = hud_model.selected_target_col;
                }
            }
        }
        ClassicTargetKind::BashableObject {
            target_id,
            sheet,
            primary_label,
            extra_cols,
            hostile,
        } => {
            let Some(ui) = ui.as_deref_mut() else {
                return;
            };
            let extra = extra_cols.map(|col| {
                col.into_iter()
                    .map(|choice| kotor_hud_model::HudTargetEntry {
                        icon: choice.icon,
                        label: choice.label,
                        action: kotor_hud_model::HudTargetAction::EngineChoice(choice.menu_idx),
                        count: None,
                    })
                    .collect()
            });
            let built = hud_model.rebuild_object_target_cols(
                ui.assets.as_mut(),
                sheet,
                target_id,
                primary_label,
                extra,
                hostile,
            );
            if let Some(hud_mod) = ui.vm.bus.hud_mod() {
                hud_model.publish_to_bus(&mut ui.vm.bus, &hud_mod);
            }
            let direct = direct(&ui.vm);
            if let Some(target) = ui.vm.target.as_mut() {
                target.actions = built;
                target.direct = direct;
                target.classic_columns = hud_model.target_active;
                target.by_keys = hud_model.by_keys.is_some();
                if hud_model.target_active {
                    target.selected = hud_model.selected_target_col;
                }
            }
        }
    }
}

fn event_kind_from_abi(kind: u16) -> Option<UiEventKind> {
    match kind {
        ui_event_kind::CLICK => Some(UiEventKind::Click),
        ui_event_kind::RIGHT_CLICK => Some(UiEventKind::RightClick),
        ui_event_kind::WHEEL_UP => Some(UiEventKind::WheelUp),
        ui_event_kind::WHEEL_DOWN => Some(UiEventKind::WheelDown),
        _ => None,
    }
}

/// Handles Classic KOTOR HUD action-bar and 3-column target-menu click and
/// wheel events right after `ui_view::Stepped`.
#[allow(clippy::too_many_arguments)]
fn dispatch_classic_hud_events(
    mut hud_events: Option<ResMut<HudEvents>>,
    mut ui: Option<ResMut<Ui>>,
    mut hud_model: ResMut<kotor_hud_model::KotorHudModel>,
    mut acted: Option<ResMut<Acted>>,
    presented: Option<Res<PresentedSnapshot>>,
    own_seat: Option<Res<OwnSeat>>,
    mod_inputs: Option<Res<ActiveModInputs>>,
    mut outgoing: Option<ResMut<Outgoing>>,
) {
    let (Some(hud_events), Some(ui)) = (hud_events.as_deref_mut(), ui.as_deref_mut()) else {
        return;
    };
    if hud_events.view.is_empty() {
        return;
    }
    let incoming = std::mem::take(&mut hud_events.view);
    let hud_mod = ui.vm.bus.hud_mod();
    for (kind_abi, input_id, arg) in incoming {
        let handled = event_kind_from_abi(kind_abi).is_some_and(|kind| {
            handle_classic_hud_view_event(
                kind,
                (&input_id, arg),
                hud_mod.as_deref(),
                &mut hud_model,
                acted.as_deref_mut(),
                &mut ui.vm.bus,
                presented.as_deref(),
                own_seat.as_deref(),
                mod_inputs.as_deref(),
                outgoing.as_deref_mut(),
            )
        });
        if !handled {
            hud_events.view.push((kind_abi, input_id, arg));
        }
    }
}

/// Handles one Classic KOTOR HUD action-bar or hostile 3-column target-menu
/// event through [`kotor_hud_model::KotorHudModel`], returning `true` when
/// handled.
#[allow(clippy::too_many_arguments)]
fn handle_classic_hud_view_event(
    kind: UiEventKind,
    (input_id, arg): (&str, i32),
    hud_mod: Option<&str>,
    model: &mut kotor_hud_model::KotorHudModel,
    acted: Option<&mut Acted>,
    bus: &mut UiDataBus,
    presented: Option<&PresentedSnapshot>,
    own_seat: Option<&OwnSeat>,
    mod_inputs: Option<&ActiveModInputs>,
    mut outgoing: Option<&mut Outgoing>,
) -> bool {
    let paused = presented.is_some_and(|p| p.0.current().paused_by.is_some());
    let own_entity = presented
        .zip(own_seat)
        .and_then(|(p, seat)| p.0.current().standing(seat.0))
        .map_or(mod_abi::NO_ID, |e| e.id.0);

    // Clicking a non-combat engine choice column (e.g. Security or Lock Mine)
    // on a bashable door/placeable dispatches directly to `target_view::Acted`.
    if kind == UiEventKind::Click {
        model.by_keys = None;
    }
    if kind == UiEventKind::Click
        && input_id == "rtwp_target_slot"
        && let Ok(col) = usize::try_from(arg)
        && let Some(menu_idx) = model.selected_engine_choice(col)
    {
        if col < 3 {
            model.selected_target_col = col;
        }
        if let Some(acted) = acted {
            acted.0 = true;
            acted.1 = Some(menu_idx);
        }
        if let Some(mod_id) = hud_mod {
            model.publish_to_bus(bus, mod_id);
        }
        return true;
    }

    let send = |name: &str, payload: Vec<u8>| {
        // `menu_used` exists only to trigger the optional "Auto-Pause: Menu Used"
        // pause; skipping it while already paused avoids waking the paused sim
        // for zero-time steps on every target/action arrow click.
        if paused && name == "menu_used" {
            return;
        }
        if let (Some(inputs), Some(out), Some(hud_mod)) =
            (mod_inputs, outgoing.as_deref_mut(), hud_mod)
            && let Some(resolved) = inputs.0.resolve_action(hud_mod, name)
        {
            out.0.extend(session::mod_hooks::mod_input_actions(
                resolved, payload, paused,
            ));
        }
    };

    // A device's use is the engine's own action, not a mod input.
    let mut used = Vec::new();
    let handled = model.handle_ui_event(kind, input_id, arg, own_entity, send, |action| {
        used.push(action);
    });
    if let Some(out) = outgoing {
        out.0.extend(used);
    }
    if handled && let Some(mod_id) = hud_mod {
        model.publish_to_bus(bus, mod_id);
    }
    handled
}

/// Processes Classic KOTOR HUD target-menu and personal action-bar navigation
/// from the gamepad while `input.kotor_controls` is provided and no screen,
/// dialogue, movie, or photo mode takes input (`Part 4.4`):
/// - Bare D-pad Left/Right selects the target column (or steps non-hostile
///   target choices such as mine Disarm/Recover).
/// - Bare D-pad Up/Down cycles entries inside the selected target column.
/// - `A`, the keyboard's `R` or Use's button, `X` by default, queues the selected Classic target column
///   action; on a non-hostile target, `A` performs its interaction (Talk, Open,
///   Loot, Use, Disarm, Revive).
/// - Holding `LB` focuses the personal action bar (Medpacs, Stims, Shields,
///   Self Force Powers, Mines, TSL Forms): `LB` + D-pad Left/Right picks the
///   slot, `LB` + D-pad Up/Down cycles its entries, and `LB` + `A` uses or
///   queues it.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn navigate_kotor_hud(
    (presses, pad_map, mod_pads): (
        Option<Res<PadPresses>>,
        Option<Res<PadMap>>,
        Option<Res<ModPadMap>>,
    ),
    (mod_keys, mod_actions): (Option<Res<ModKeyMap>>, Option<Res<ModActions>>),
    (replies, showing, photo): (
        Option<Res<ReplyInput>>,
        Option<Res<MovieShowing>>,
        Option<Res<PhotoMode>>,
    ),
    mode_caps: Option<Res<ActiveModeCapabilities>>,
    mut hud_model: ResMut<kotor_hud_model::KotorHudModel>,
    mut ui: Option<ResMut<Ui>>,
    (presented, own_seat): (Option<Res<PresentedSnapshot>>, Option<Res<OwnSeat>>),
    mod_inputs: Option<Res<ActiveModInputs>>,
    (mut outgoing, mut acted, mut targeted, mut actions): (
        Option<ResMut<Outgoing>>,
        Option<ResMut<Acted>>,
        Option<ResMut<Targeted>>,
        Option<ResMut<Actions>>,
    ),
) {
    let Some(presses) = presses else {
        return;
    };
    let kotor_controls = mode_caps
        .as_deref()
        .is_some_and(|caps| caps.has(sim::hooks::ModeCaps::KOTOR_CONTROLS));
    if !kotor_controls {
        return;
    }
    let busy = ui.as_deref().is_some_and(|ui| ui.stack.is_open())
        || showing.is_some_and(|s| s.0)
        || replies.is_some_and(|r| r.active)
        || photo.is_some_and(|p| p.is_on());
    if busy {
        hud_model.bar_nav_active = false;
        return;
    }

    let hud_mod = mode_caps
        .as_deref()
        .and_then(|caps| caps.provider(sim::hooks::ModeCaps::KOTOR_HUD))
        .map(str::to_owned)
        .or_else(|| ui.as_deref().and_then(|u| u.vm.bus.hud_mod()));
    let paused = presented
        .as_deref()
        .is_some_and(|p| p.0.current().paused_by.is_some());
    let own_entity = presented
        .as_deref()
        .zip(own_seat.as_deref())
        .and_then(|(p, seat)| p.0.current().standing(seat.0))
        .map_or(mod_abi::NO_ID, |e| e.id.0);

    // What a slot of the bar sends: a Classic action, or one of the game's own
    // (`KotorHudModel::confirm_bar`).
    let outgoing = std::cell::RefCell::new(outgoing);
    let act = |action| {
        if let Some(out) = outgoing.borrow_mut().as_deref_mut() {
            out.0.push(action);
        }
    };
    let mut send = |name: &str, payload: Vec<u8>| {
        if paused && name == "menu_used" {
            return;
        }
        if let (Some(inputs), Some(out), Some(mod_id)) = (
            mod_inputs.as_deref(),
            outgoing.borrow_mut().as_deref_mut(),
            hud_mod.as_deref(),
        ) && let Some(resolved) = inputs.0.resolve_action(mod_id, name)
        {
            out.0.extend(session::mod_hooks::mod_input_actions(
                resolved, payload, paused,
            ));
        }
    };

    // The mode's own inputs (`combat_rtwp`'s `classic_inputs`), on whatever
    // button or key the player has them.
    let pressed = |id: &str| {
        (mod_keys.as_deref().zip(mod_actions.as_deref()))
            .is_some_and(|(keys, actions)| keys.any_named(&actions.pressed, id))
    };
    // The number keys, or a button put on one, use a slot of the bar, or a
    // column of the target menu, at once.
    let number = |ids: &[&str]| ids.iter().position(|id| pressed(id));
    let medpac = (pressed("use_medpac"))
        .then(|| hud_model.medpac_slot())
        .flatten();
    let slot = medpac.or_else(|| number(&BAR_SLOTS));
    if let Some(slot) = slot {
        hud_model.use_bar_slot(slot, own_entity, &mut send, act);
    }
    let column = number(&TARGET_COLUMNS);
    // A slot's button held on a pad, the D-pad steps through what it has.
    let picked = (mod_keys.as_deref().zip(mod_actions.as_deref())).and_then(|(keys, actions)| {
        let (index, step) = actions.pick?;
        Some((keys.entries.get(index)?.0.input_id.clone(), i32::from(step)))
    });
    if let Some((id, step)) = picked {
        let at = |ids: &[&str]| ids.iter().position(|own| *own == id);
        let changed = if let Some(slot) = at(&BAR_SLOTS) {
            hud_model.selected_bar_slot = slot;
            hud_model.cycle_bar(slot, step)
        } else if let Some(column) = at(&TARGET_COLUMNS).filter(|_| hud_model.target_active) {
            hud_model.selected_target_col = column;
            hud_model.cycle_target(column, step)
        } else {
            false
        };
        if changed {
            send(kotor_hud_model::MENU_USED, Vec::new());
            if let (Some(ui), Some(mod_id)) = (ui.as_deref_mut(), hud_mod.as_deref()) {
                hud_model.publish_to_bus(&mut ui.vm.bus, mod_id);
            }
        }
    }
    let [left, right, up, down, confirm] =
        ["bar_left", "bar_right", "bar_up", "bar_down", "bar_use"].map(&pressed);
    let on_bar = left || right || up || down || confirm;
    let on_menu = ["target_left", "target_right", "target_up", "target_down"]
        .into_iter()
        .any(&pressed);
    if on_bar || on_menu {
        let keys = (actions.as_deref()).is_some_and(|actions| actions.device == Device::Keys);
        hud_model.by_keys = keys.then_some(if on_bar {
            kotor_hud_model::ByKeys::ActionBar
        } else {
            kotor_hud_model::ByKeys::TargetMenu
        });
    }
    hud_model.bar_nav_active = presses.modifier_held || on_bar;
    if on_bar {
        hud_model
            .handle_bar_gamepad_nav(left, right, up, down, confirm, own_entity, &mut send, act);
        if let Some(ui) = ui.as_deref_mut() {
            if let Some(mod_id) = hud_mod.as_deref() {
                hud_model.publish_to_bus(&mut ui.vm.bus, mod_id);
            }
            let pad_playing = ui.vm.pad_playing;
            let pad_kind = ui.vm.pad_kind.clone();
            let modifier = pad_map
                .as_deref()
                .and_then(PadMap::modifier)
                .unwrap_or(GamepadButton::LeftTrigger);
            if let Some(hud) = ui.vm.hud.as_mut() {
                apply_classic_bar_pad_prompts(
                    &mut hud.classic_bar,
                    hud_model.selected_bar_slot,
                    true,
                    pad_playing,
                    &pad_kind,
                    modifier,
                    mod_pads.as_deref(),
                );
            }
        }
        return;
    }

    let [left, right, up, down, a_pressed] = [
        "target_left",
        "target_right",
        "target_up",
        "target_down",
        "target_use",
    ]
    .map(&pressed);
    // Use's button on the pad, wherever it is bound (`X` by default): on a
    // lock it acts as it is let go, since its hold does Security
    // (`pad::SECURITY_HOLD`).
    let use_pressed = actions.as_deref().is_some_and(|actions| {
        matches!(actions.device, Device::Pad(_)) && actions.pressed(KeyAction::Use)
    });
    let r_pressed = pressed("key_target_use");
    let acts = a_pressed || use_pressed || r_pressed || column.is_some();
    if !(left || right || up || down || acts) {
        return;
    }

    if hud_model.target_active {
        // A number key uses its column and leaves the choice where it was, so
        // that R stays the default action.
        let chosen = hud_model.selected_target_col;
        if let Some(column) = column {
            hud_model.selected_target_col = column;
        }
        hud_model.handle_gamepad_nav(left, right, up, down, acts, &mut send);
        if acts
            && let Some(menu_idx) =
                hud_model.selected_engine_choice(hud_model.selected_target_col.min(2))
            && let Some(acted) = acted.as_deref_mut()
        {
            acted.0 = true;
            acted.1 = Some(menu_idx);
        }
        if column.is_some() {
            hud_model.selected_target_col = chosen;
        }
        if use_pressed && let Some(actions) = actions.as_deref_mut() {
            actions.clear_pressed(KeyAction::Use);
        }
        if let (Some(ui), Some(mod_id)) = (ui.as_deref_mut(), hud_mod.as_deref()) {
            hud_model.publish_to_bus(&mut ui.vm.bus, mod_id);
        }
    } else if let Some(targeted) = targeted.as_deref_mut()
        && targeted.object.is_some()
    {
        if (left || right) && targeted.choices.len() > 1 {
            let len = targeted.choices.len() as isize;
            let delta = if right { 1 } else { -1 };
            targeted.selected = (targeted.selected as isize + delta).rem_euclid(len) as usize;
        }
        if let Some(column) = column.filter(|column| *column < targeted.choices.len()) {
            targeted.selected = column;
        }
        // R is the original games' default action: on what is no foe it talks,
        // opens or loots, as `A` does.
        let here = column.is_some_and(|column| column < targeted.choices.len());
        if (a_pressed || r_pressed || here)
            && let Some(acted) = acted.as_deref_mut()
        {
            acted.0 = true;
        }
    }
}

/// Headless Bevy probes verifying that `KotorHudModel` and `RtwpHudState` reset
/// on combat mode switches and scene changes.
#[cfg(feature = "probes")]
pub fn mode_reset_probes() -> sim::probe::Checks {
    let dirty = |app: &mut App| {
        let mut model = app
            .world_mut()
            .resource_mut::<kotor_hud_model::KotorHudModel>();
        model.active = true;
        model.target_active = true;
        model.target_entity = 42;
        let mut state = app.world_mut().resource_mut::<RtwpHudState>();
        state.active_mod = Some("test.classic".to_string());
        state.pause_reason = Some(1);
        state.drag_from = Some([12.0, 24.0]);
    };

    let mut checks: sim::probe::Checks = Vec::new();
    checks.push(("a Form on the action bar is taken, not cast", {
        let bar = |row: u16| {
            let mut model = kotor_hud_model::KotorHudModel {
                active: true,
                bar_slots: vec![vec![kotor_hud_model::HudBarEntry {
                    icon: String::new(),
                    count: None,
                    dim: false,
                    action: kotor_hud_model::HudBarAction::Power(row),
                }]],
                bar_indices: vec![0],
                ..kotor_hud_model::KotorHudModel::default()
            };
            let mut used = (Vec::new(), Vec::new());
            model.handle_bar_gamepad_nav(
                false,
                false,
                false,
                false,
                true,
                1,
                |name, _| used.0.push(name.to_string()),
                |action| used.1.push(action),
            );
            used
        };
        let taken = sim::combat::forms::ALL
            .clone()
            .all(|row| bar(row) == (Vec::new(), vec![sim::action::Action::Form(row)]));
        // A Force power is still cast.
        let cast = bar(1) == (vec!["use_power".to_string()], Vec::new());
        if taken && cast {
            Ok("each Form is taken at once, and a Force power is cast".to_string())
        } else {
            Err(format!("Forms taken: {taken}, a Force power cast: {cast}"))
        }
    }));
    checks.push((
        "reset_classic_hud_state clears KotorHudModel and RtwpHudState on mode and scene change",
        {
            let mut app = App::new();
            app.insert_resource(ModeGeneration::default())
                .insert_resource(kotor_hud_model::KotorHudModel::default())
                .insert_resource(RtwpHudState::default())
                .add_systems(Update, reset_classic_hud_state);

            dirty(&mut app);
            app.world_mut()
                .resource_mut::<ModeGeneration>()
                .mode_changed = true;
            app.update();
            let mode_model = app.world().resource::<kotor_hud_model::KotorHudModel>();
            let mode_cols = !mode_model.target_active && mode_model.target_entity == 0;
            let mode_bar = !mode_model.active;
            let mode_rtwp = *app.world().resource::<RtwpHudState>() == RtwpHudState::default();

            dirty(&mut app);
            {
                let mut mode_gen = app.world_mut().resource_mut::<ModeGeneration>();
                mode_gen.scene_changed = true;
                mode_gen.mode_changed = false;
            }
            app.update();
            let scene_model = app.world().resource::<kotor_hud_model::KotorHudModel>();
            let scene_cols = !scene_model.target_active && scene_model.target_entity == 0;
            let scene_bar = !scene_model.active;
            let scene_rtwp = *app.world().resource::<RtwpHudState>() == RtwpHudState::default();

            sim::probe::check(
                mode_cols && mode_bar && mode_rtwp && scene_cols && scene_bar && scene_rtwp,
                format!(
                    "mode=({mode_cols},{mode_bar},{mode_rtwp}) \
                     scene=({scene_cols},{scene_bar},{scene_rtwp})"
                ),
            )
        },
    ));
    checks
}
