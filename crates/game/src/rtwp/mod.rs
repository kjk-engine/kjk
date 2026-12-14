//! Client-side Classic KOTOR combat (RTwP) HUD, cursor picking, reticles,
//! gamepad target cycling, action bar model and diagnostics.
//!
//! Runs natively in `Update` inside [`crate::view_mods::ViewModsStepped`]
//! whenever the Classic mode is active, without depending on `combat_rtwp`.

pub mod controls;
pub mod cursor_pick;
pub mod kotor_hud_model;
pub mod rows;
pub mod rtwp_debug;
pub mod ui_data;

use bevy::prelude::*;
use mod_abi::view::{
    ViewEntity, ViewPointerState, ViewScreenPoint, WorldPickResult, cursor_mode, pointer_buttons,
    pointer_flags,
};
use ui::bus::UiDataBus;
use ui::rtwp::HudInput;

/// Returns the mod ID of an active mode that provides `ui.kotor_hud` natively
/// (without mounting its own `[view_wasm]` guest).
pub(crate) fn active_native_hud_mod<'a>(
    caps: Option<&'a crate::combat_modes::ActiveModeCapabilities>,
    view_runtime: Option<&crate::view_mods::ViewModRuntime>,
) -> Option<&'a str> {
    let mod_id = caps?.provider(sim::hooks::ModeCaps::KOTOR_HUD)?;
    let has_view_wasm = view_runtime.is_some_and(|rt| {
        rt.mounted_mod_ids()
            .iter()
            .any(|mounted| mounted.eq_ignore_ascii_case(mod_id))
    });
    (!has_view_wasm).then_some(mod_id)
}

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

impl ClassicFrameHost for crate::view_mods::FrameWorld {
    fn entity(&self, id: u32) -> Option<ViewEntity> {
        self.entity(id)
    }

    fn entities(&self) -> &[ViewEntity] {
        &self.entities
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

/// Plugin registering the Classic HUD resources, diagnostic overlay and
/// per-frame update system.
pub struct RtwpPlugin;

impl Plugin for RtwpPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(rtwp_debug::RtwpDebugPlugin)
            .init_resource::<RtwpHudState>()
            .init_resource::<kotor_hud_model::KotorHudModel>()
            .init_resource::<kotor_hud_model::KotorHudLayouts>()
            .add_systems(
                Update,
                step_classic_hud
                    .in_set(crate::view_mods::ViewModsStepped)
                    .after(crate::view_mods::step_view_mods)
                    .after(crate::combat_modes::ModesPublished)
                    .before(crate::ui_view::Stepped),
            );
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn step_classic_hud(
    time: Res<Time>,
    mut state: ResMut<RtwpHudState>,
    mut notices: ResMut<crate::view_mods::IncomingModNotices>,
    (mut input_tracker, last_cam, mut hud_events, mut mod_cursor): (
        ResMut<crate::view_mods::ViewInputTracker>,
        Res<crate::view_mods::LastSceneCamera>,
        ResMut<crate::view_mods::HudEvents>,
        ResMut<crate::view_mods::ModCursor>,
    ),
    (presented, own_seat, swap, targeted, drawn): (
        Option<Res<crate::sim_host::PresentedSnapshot>>,
        Option<Res<crate::sim_host::OwnSeat>>,
        Option<Res<crate::sim_host::SceneSwap>>,
        Option<Res<crate::target_view::Targeted>>,
        Option<Res<crate::target_view::DrawnTargets>>,
    ),
    mut ui: Option<ResMut<crate::ui_view::Ui>>,
    (mod_inputs, mut outgoing, mod_keys, mod_pads, mod_actions): (
        Option<Res<crate::settings::ActiveModInputs>>,
        Option<ResMut<crate::loot::Outgoing>>,
        Option<Res<crate::settings::ModKeyMap>>,
        Option<Res<crate::settings::ModPadMap>>,
        Option<Res<crate::pad::ModActions>>,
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
        Option<Res<crate::combat_modes::CombatModeIds>>,
        Res<crate::combat_modes::ActiveCombatModes>,
        Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
        Option<Res<crate::view_mods::ViewModRuntime>>,
        Option<Res<crate::combat_modes::ClassicTarget>>,
        Option<Res<rtwp_debug::RtwpDebug>>,
        Option<Res<crate::scripted_input::ScriptedPointer>>,
        Option<Res<crate::combat_modes::ModeGeneration>>,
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
    let held_by_mod = crate::view_mods::sample_held_view_inputs(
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
    let pointer = crate::view_mods::pointer_state(
        win_opt,
        scripted_ptr.as_deref(),
        mouse_buttons.as_deref(),
        scroll.as_deref(),
        live_hud_captured || ui_open,
        &mut state.drag_from,
    );

    let camera = crate::view_mods::view_camera_of(&last_cam);
    let hover_hold = ui
        .as_deref()
        .is_some_and(|u| ui::screens::combat_options::hover_hold(&u.vm));
    let held_hover = (mod_cursor.pick)
        .filter(|pick| hover_hold && pick.entity_id != mod_abi::NO_ID)
        .map(|pick| pick.entity_id);
    let targeted_object = crate::view_mods::resolve_targeted_object(
        current,
        classic_target.as_deref(),
        targeted.as_deref(),
    );
    let mut world = crate::view_mods::build_frame_world(crate::view_mods::FrameWorldArgs {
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
    let next_cursor = crate::view_mods::ModCursor {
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
