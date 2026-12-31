//! The editor's window, laid out as a scene editor's: a toolbar along the
//! top, the outliner on the left, the selection's details on the right, the
//! asset picker along the bottom, and the area's view in the middle with
//! labels and a gizmo. Everything here turns clicks, drags and keys into
//! the editor's edits and `edit` commands (`state`).

use std::collections::BTreeMap;

use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use bevy_egui::{
    EguiContexts, EguiGlobalSettings, EguiPlugin, EguiPrimaryContextPass, PrimaryEguiContext, egui,
};
use console::{CameraPose, CameraRequest, ConsoleQueue};
use studio_core::{BoxRole, Kind, Target};
use transform_gizmo_egui::{EnumSet, Gizmo, GizmoMode};

use kjk_game::scene::{FlyCamera, FlyControls, game_to_bevy};

use crate::state::{self, EditorState, STEP_M, TURN_DEG};
use crate::thumbs::{AssetKind, Thumbnails};

/// How many labels the view shows at once: those of the nearest objects.
pub(crate) const LABELS: usize = 24;
/// The asset picker's tiles: the thumbnail's side, in points.
pub(crate) const TILE: f32 = 96.0;
/// How long a frame may spend drawing thumbnails, milliseconds.
pub(crate) const THUMBNAIL_BUDGET_MS: f64 = 12.0;

/// The tool the gizmo shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Move,
    Rotate,
    Scale,
    /// Two clicks in the view measure between the places clicked.
    Measure,
    /// A click or a drag in the view puts the listener there (`hearing`).
    Listen,
}

/// The asset picker's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Lights,
    Lamps,
    Effects,
    Rooms,
    Placeables,
    Creatures,
    Doors,
    Props,
    KotorProps,
    Shapes,
    Waypoints,
    Triggers,
    Sounds,
    Stores,
    Encounters,
}

/// Boxes ready to place: a name, a size in metres and a role.
pub(crate) const SHAPES: [(&str, [f32; 3], BoxRole); 7] = [
    ("Ledge", [2.0, 1.0, 0.3], BoxRole::Solid),
    ("Platform", [4.0, 4.0, 0.3], BoxRole::Walkable),
    ("Wall", [3.0, 0.2, 3.0], BoxRole::Solid),
    ("Pillar", [1.0, 1.0, 3.0], BoxRole::Solid),
    ("Step", [1.0, 1.0, 0.5], BoxRole::Walkable),
    ("Nav blocker", [2.0, 2.0, 2.0], BoxRole::Block),
    ("Nav floor", [2.0, 2.0, 0.1], BoxRole::Floor),
];

/// The Lights tab's ready lights: a shape (`state::light_shape`) and its
/// name.
pub(crate) const LIGHT_SHAPES: [(&str, &str); 4] = [
    ("point", "Point light"),
    ("spot", "Spotlight"),
    ("panel", "Area panel"),
    ("strip", "Strip light (2 m)"),
];

/// A role's name in the panel.
pub(crate) fn role_label(role: BoxRole) -> &'static str {
    match role {
        BoxRole::Solid => "Solid",
        BoxRole::Walkable => "Walkable",
        BoxRole::Block => "Nav blocker",
        BoxRole::Floor => "Nav floor",
    }
}

/// What the picker hands over: an asset by kind and name, or a shape.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Asset {
    Template(AssetKind, String),
    Shape(usize),
    /// A panel, which takes the texture of the surface it is placed on
    /// (`state::match_surface`).
    Panel,
    /// An object with no model of its own: a waypoint, a trigger, a sound
    /// or a store, by its template.
    Object(Kind, String),
    /// A light placed by hand of a ready shape (`state::light_shape`).
    Light(&'static str),
    /// A Jedi Academy ambient effect, by its file's path.
    Effect(String),
}

/// The outliner's rows of the area's objects: each kind with the place and
/// the text of each of its objects the search keeps.
pub(crate) type ObjectRows = std::sync::Arc<Vec<(Kind, Vec<(usize, String)>)>>;

/// The asset picker's items: each asset with the name its tile shows.
pub(crate) type AssetItems = std::sync::Arc<Vec<(Asset, String)>>;

/// Cached sorted 3D viewport labels keyed on `(changes, selected, hidden, quantized eye)`.
pub(crate) type LabelsCacheKey = (u64, Option<Target>, Vec<studio_core::Kind>, [i32; 3]);
pub(crate) type LabelsCache = (LabelsCacheKey, Vec<(String, Vec3, bool)>);

/// The window's own state, apart from the project's.
#[derive(Resource)]
pub struct UiState {
    pub tool: Tool,
    /// The File menu's and the prompt's state (`file`).
    pub(crate) file: crate::file::FileState,
    pub(crate) snapping: bool,
    pub(crate) snap_distance: f32,
    /// The places the measuring tool was clicked on: one, or the two it
    /// measures between.
    pub(crate) measure: Vec<[f32; 3]>,
    pub(crate) snap_angle: f32,
    pub(crate) outliner_search: String,
    /// The outliner's rows of the area's objects, kind by kind, as they
    /// were made for a count of the editor's changes and a search. They
    /// are made again only when one of the two changes.
    pub(crate) outliner_rows: Option<(u64, String, ObjectRows)>,
    /// The asset picker's items as they were made for a tab, a search and
    /// a count of the lamps found.
    pub(crate) asset_items: Option<((Tab, String, usize), AssetItems)>,
    pub(crate) tab: Tab,
    pub(crate) asset_search: String,
    /// Whether the asset picker also lists the templates only the game's
    /// other levels have (`elsewhere`).
    pub(crate) assets_elsewhere: bool,
    /// The asset picked in the picker: what a double-click or Enter places.
    pub(crate) picked: Option<Asset>,
    pub(crate) gizmo: Gizmo,
    /// The modes the gizmo was made for.
    pub(crate) gizmo_modes: Option<EnumSet<GizmoMode>>,
    /// A drag (of the gizmo or of a number) is going on: its edits join the
    /// first one's undo step.
    pub(crate) dragging: bool,
    pub(crate) thumbnails: Thumbnails,
    pub(crate) textures: BTreeMap<(AssetKind, String), egui::TextureHandle>,
    pub(crate) store: Option<store::Store>,
    /// The view's part of the window, in points.
    pub(crate) viewport: egui::Rect,
    /// The markers' icons, made the first time the view is shown.
    pub(crate) icons: Option<crate::markers::Icons>,
    /// The behaviour section's text fields: each event's script, and the
    /// item to add, as typed, for the selection they were typed for.
    pub(crate) typed: BTreeMap<String, String>,
    pub(crate) typed_for: Option<Target>,
    /// The editor's count of changes when the fields were filled.
    pub(crate) typed_at: u64,
    /// The script the viewer shows, its tab, and the scripts read so far.
    pub(crate) viewing: Option<String>,
    pub(crate) view_tab: ViewTab,
    /// The name typed for a new script in the Scripts menu.
    pub(crate) new_script: String,
    /// The module whose doors and triggers Ways in lists, and the door or
    /// waypoint of this level they are led to.
    pub(crate) way_in_module: Option<String>,
    pub(crate) way_in_arrival: String,
    /// The area's and the module's script fields as typed, by label.
    pub(crate) area_typed: BTreeMap<String, String>,
    /// The event whose logic blocks are shown, for the selection.
    pub(crate) blocks_event: Option<(Target, String)>,
    /// The conversation window: the conversation open, its node selected
    /// with the link that led to it, the field being typed in, the name
    /// typed for a new one, and the tag and picks of a try.
    pub(crate) dialog_open: Option<String>,
    /// The conversation open as it was read (`studio_core::dialog::read`),
    /// for a count of the editor's changes and its name.
    pub(crate) dialog_read: Option<(u64, String, std::sync::Arc<fmt_odyssey::dlg::Dlg>)>,
    pub(crate) dialog_selected: Option<(
        studio_core::dialog::Side,
        usize,
        Option<studio_core::dialog::LinkAt>,
    )>,
    pub(crate) dialog_typing: Option<(String, u64)>,
    pub(crate) new_dialog: String,
    pub(crate) dialog_try: (String, String),
    /// What each condition script checks (`condition_checks`), read once.
    pub(crate) talk_checks: BTreeMap<String, String>,
    /// The rows of each 2DA a picker lists (`table_rows`), read once.
    pub(crate) table_rows: BTreeMap<String, std::sync::Arc<Vec<(u16, String)>>>,
    /// What each row picker's filter holds, by the picker's name.
    pub(crate) row_filters: BTreeMap<String, String>,
    /// Whether the window of the project's items and quests is open.
    pub(crate) adventure_open: bool,
    /// What adds each quest entry, as that window shows it under the entry.
    pub(crate) quest_adders: crate::quest_links::Kept,
    /// What the fields of that window hold while they are typed in, by
    /// each field's name.
    pub(crate) texts: BTreeMap<String, String>,
    /// The texts of several lines those fields took in this frame, set
    /// after the panels are laid out (`state::take_typed`).
    pub(crate) typed_texts: Vec<(state::TypedText, String)>,
    /// The property being chosen for each item of that window: its kind,
    /// its subtype, its value and its parameter.
    pub(crate) new_property: BTreeMap<String, (Option<u16>, u16, u16, u16)>,
    /// A number being dragged, by its field's name, with its value so far:
    /// it is made one change when the drag ends.
    pub(crate) number_drag: Option<(Option<Target>, String, f64)>,
    /// The encounter whose spawn points are placed by clicks on the floor.
    pub(crate) spawning: Option<Target>,
    /// Where a drag that selects everything in its box began.
    pub(crate) boxing: Option<egui::Pos2>,
    /// A link between floors being placed: its kind, and where it leaves
    /// once the first click has set it.
    pub(crate) placing_link: Option<(studio_core::LinkKind, Option<[f32; 3]>)>,
    /// AI access while the panels are drawn. It is a resource of its own
    /// for the rest of the frame.
    pub(crate) ai: crate::ai::Ai,
    /// Whether AI access should be on, when somebody chose it in this frame.
    pub(crate) ai_wanted: Option<bool>,
    /// Whether the in-process project picker overlay is open (`file::Leave::Picker`).
    pub(crate) show_picker_overlay: bool,
    /// Recent projects loaded once when `picker_overlay` opens (finding 60).
    pub(crate) picker_overlay_recents: Option<Vec<crate::picker::Found>>,
    /// The rows of the Problems panel.
    pub(crate) problems: Option<crate::problems::Rows>,
    /// The file of a problem that a window shows.
    pub(crate) text_file: Option<crate::problems::TextFile>,
    /// The script and the line that its text field goes to in the next frame.
    pub(crate) go_to_line: Option<(String, usize)>,
    /// Cached sorted 3D viewport labels keyed by `(changes, selected, hidden, quantized eye)` (finding 60).
    pub(crate) labels_cache: Option<LabelsCache>,
    /// Active Studio workspace tab (`Scene`, `Scripts`, or `Agent`).
    pub(crate) workspace: crate::workspace::WorkspaceId,
    /// Whether the collapsible Problems drawer is open.
    pub(crate) show_problems: bool,
    /// True only while a right-click fly-look drag began inside the 3D viewport
    /// and not over any egui panel (finding 52).
    pub(crate) looking_in_view: bool,
    /// `script_round` at which `talk_checks` was populated (finding 55).
    pub(crate) talk_checks_round: u32,
    /// Deferred outliner click `(target, add, frame)` applied after details
    /// finishes so focused inspector fields commit on `lost_focus()` (finding 54).
    pub(crate) pending_select: Option<(Target, bool, bool)>,
    pub(crate) copy_asked: bool,
    /// The profiles that the Play menu lists, and when they were read.
    pub(crate) profiles: Option<(std::time::Instant, crate::test_play::Profiles)>,
    /// The breakpoints by script, as line numbers, and the stop of the
    /// last debugged run shown.
    pub(crate) breakpoints: BTreeMap<String, std::collections::BTreeSet<u32>>,
    pub(crate) debug_at: usize,
    /// An outline being drawn by clicks on the floor: the trigger or
    /// encounter, and the points so far.
    pub(crate) drawing: Option<(Target, Vec<[f32; 3]>)>,
    /// Whether this frame began in one of the view's modes that end with
    /// Enter or Escape: an outline drawn (`drawing`), spawn points placed
    /// (`spawning`) or a link placed (`placing_link`). The two keys are
    /// the mode's then, and not the shortcuts' (`shortcuts`).
    pub(crate) in_mode: bool,
    /// The point of the selected outline being dragged.
    pub(crate) dragging_point: Option<usize>,
    /// The viewer is in a window of its own, not under the details.
    pub(crate) viewer_window: bool,
    pub(crate) read_scripts: BTreeMap<String, crate::script_view::ScriptView>,
    /// The editor's `script_round` the scripts above were read at.
    pub(crate) read_round: u32,
    /// The Keys window (`keys`).
    pub(crate) keys_window: crate::keys::Window,
    /// The conversation window's line text takes the keys on the next
    /// frame: a line was just added, to be written.
    pub(crate) dialog_focus: bool,
    /// A free move of the move tool's gizmo: how far the selection is from
    /// the camera, as a share of how far it was when the drag began. The
    /// mouse wheel changes it.
    pub(crate) free_move: Option<f64>,
}

/// The script viewer's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewTab {
    Source,
    Summary,
    Listing,
    /// What the last try of the script said (`script try`).
    Try,
    /// The last debugged run of the script, stop by stop (`script debug`).
    Debug,
}

impl Default for UiState {
    fn default() -> UiState {
        UiState {
            tool: Tool::Move,
            file: crate::file::FileState::default(),
            snapping: false,
            snap_distance: STEP_M,
            measure: Vec::new(),
            snap_angle: TURN_DEG,
            outliner_search: String::new(),
            outliner_rows: None,
            asset_items: None,
            tab: Tab::Placeables,
            asset_search: String::new(),
            assets_elsewhere: false,
            picked: None,
            gizmo: Gizmo::default(),
            gizmo_modes: None,
            dragging: false,
            thumbnails: Thumbnails::default(),
            textures: BTreeMap::new(),
            store: store::Store::open(),
            viewport: egui::Rect::NOTHING,
            icons: None,
            typed: BTreeMap::new(),
            typed_for: None,
            typed_at: 0,
            viewing: None,
            view_tab: ViewTab::Source,
            new_script: String::new(),
            way_in_module: None,
            way_in_arrival: String::new(),
            area_typed: BTreeMap::new(),
            blocks_event: None,
            dialog_open: None,
            dialog_read: None,
            dialog_selected: None,
            dialog_typing: None,
            new_dialog: String::new(),
            dialog_try: (String::new(), String::new()),
            talk_checks: BTreeMap::new(),
            table_rows: BTreeMap::new(),
            row_filters: BTreeMap::new(),
            adventure_open: false,
            quest_adders: crate::quest_links::Kept::default(),
            texts: BTreeMap::new(),
            typed_texts: Vec::new(),
            new_property: BTreeMap::new(),
            number_drag: None,
            spawning: None,
            placing_link: None,
            boxing: None,
            ai: crate::ai::Ai::default(),
            ai_wanted: None,
            show_picker_overlay: false,
            picker_overlay_recents: None,
            problems: None,
            text_file: None,
            go_to_line: None,
            labels_cache: None,
            workspace: crate::workspace::WorkspaceId::Scene,
            show_problems: false,
            looking_in_view: false,
            talk_checks_round: 0,
            pending_select: None,
            copy_asked: false,
            profiles: None,
            breakpoints: BTreeMap::new(),
            debug_at: 0,
            drawing: None,
            in_mode: false,
            dragging_point: None,
            viewer_window: false,
            read_scripts: BTreeMap::new(),
            read_round: 0,
            keys_window: crate::keys::Window::default(),
            dialog_focus: false,
            free_move: None,
        }
    }
}

/// Registers all editor systems gated on [`EditorState`] being present.
/// Called by both [`install`] and [`crate::picker::install`] so opening a
/// project from the picker switches into the editor in-process.
pub(crate) fn register_systems(app: &mut App) {
    app.init_resource::<crate::film::Films>();
    // A previewed sound echoes as loud as its kind of room says.
    app.insert_resource(kjk_game::sound::RoomEcho(1.0));
    app.add_systems(
        PreUpdate,
        (
            state::redraw,
            crate::character::change_stage
                .run_if(resource_exists::<crate::character::CharacterState>),
        )
            .run_if(resource_exists::<EditorState>),
    )
    .add_systems(PreUpdate, kjk_game::settled::undo_loops)
    .add_systems(
        Update,
        (
            kjk_game::settled::settle_loops,
            crate::settled_live::follow.run_if(resource_exists::<EditorState>),
        )
            .chain()
            .after(kjk_game::scene::animate),
    )
    .add_systems(
        Update,
        crate::character::pose_speech
            .after(kjk_game::scene::animate)
            .after(crate::character::tick_character_motion)
            .run_if(resource_exists::<crate::character::CharacterState>),
    )
    .add_systems(
        Update,
        (
            state::commands_from_console.after(ConsoleQueue),
            // Not before a new stage's models stand, or it takes the old ones.
            crate::character::bind_initial_entities
                .after(kjk_game::scene::SceneSpawn)
                .run_if(resource_exists::<crate::character::CharacterState>),
            crate::film::direct.run_if(resource_exists::<crate::character::CharacterState>),
            crate::character::run_pending_commands
                .run_if(resource_exists::<crate::character::CharacterState>),
            crate::mpfb::tick_mpfb_worker
                .run_if(resource_exists::<crate::character::CharacterState>),
            crate::mpfb::apply_live_mpfb_morph
                .run_if(resource_exists::<crate::character::CharacterState>),
            crate::creator::apply_live.run_if(resource_exists::<crate::character::CharacterState>),
            crate::character::tick_hot_reload,
            crate::character::tick_triptych
                .run_if(resource_exists::<crate::character::CharacterState>),
            (
                crate::character::tick_character_motion,
                crate::face_cmd::tick,
            )
                .chain()
                .run_if(resource_exists::<crate::character::CharacterState>),
            crate::character::orbit_camera
                .run_if(resource_exists::<crate::character::CharacterState>),
            pick_pending,
            match_pending,
            state::follow,
            crate::hearing::hear,
            crate::hearing::listen_there,
            crate::listen::hold,
            crate::assets::make_thumbnails,
            state::publish,
            (
                crate::film::shoot.run_if(resource_exists::<crate::character::CharacterState>),
                crate::picture::hand_over,
                crate::picture::quit_when_written,
            )
                .chain(),
        )
            .chain()
            .run_if(resource_exists::<EditorState>),
    )
    .add_systems(
        PostUpdate,
        (
            crate::character::sync_character_shadow_casters
                .in_set(kjk_game::play_view::ShadowsCast)
                .after(bevy::transform::TransformSystems::Propagate)
                .before(kjk_game::shadows::Uploaded),
            (
                crate::mpfb::tick_soft_body_physics,
                crate::creator::hold_equipment
                    .run_if(resource_exists::<crate::character::CharacterState>),
                crate::creator::move_cloth,
                crate::creator::draw_guide,
                crate::creator::check_clothes,
                crate::character::sync_character_lookdev,
                crate::character::sync_debug_gizmo_config,
                crate::character::draw_character_debug,
            )
                .chain()
                .after(bevy::transform::TransformSystems::Propagate),
        )
            .run_if(resource_exists::<EditorState>)
            .run_if(resource_exists::<crate::character::CharacterState>),
    )
    .add_systems(
        EguiPrimaryContextPass,
        panels.run_if(resource_exists::<EditorState>),
    )
    .add_systems(
        Update,
        crate::file::close_requests.run_if(resource_exists::<EditorState>),
    )
    .add_systems(
        Last,
        crate::file::leave.run_if(resource_exists::<EditorState>),
    );
    crate::ai::register_systems(app);
}

/// Returns `true` when `pos` lies inside the 3D `viewport` and is not covered
/// by any non-background egui layer (windows, popups, menus, or modals).
///
/// Under `egui 0.36.2` and `bevy_egui 0.43`, `Context::is_pointer_over_egui()`
/// counts the full-screen background `root` UI unless `Context::run_ui` was
/// called, so we inspect `layer_id_at` directly instead.
pub(crate) fn pointer_over_3d_viewport(
    ctx: &egui::Context,
    viewport: egui::Rect,
    pos: Option<egui::Pos2>,
) -> bool {
    let Some(pos) = pos else {
        return false;
    };
    viewport.contains(pos)
        && ctx
            .layer_id_at(pos)
            .is_none_or(|layer| layer.order == egui::Order::Background)
}

/// Adds the editor to the game's app: its state, egui, and the systems.
pub(crate) fn install(app: &mut App, state: EditorState, ai: crate::ai::Ai, headless: bool) {
    app.insert_resource(state)
        .insert_resource(ai)
        .insert_resource(crate::file::Headless(headless))
        .insert_resource(kjk_game::scene::KeepSceneTexturePixels)
        // Enhanced lighting by default, plus `ForceHdrTarget(true)` so even if
        // the user switches to Classic lighting, the scene camera keeps its HDR
        // target and `bevy_egui` (`Rgba8UnormSrgb`) never mismatches Classic's
        // `Rgba8Unorm` texture.
        .insert_resource(kjk_game::rolloff::LightingMode::Enhanced)
        .insert_resource(kjk_game::temporal::ForceHdrTarget(true))
        .init_resource::<kjk_game::render_options::CharacterLookDev>()
        .insert_resource(FlyControls {
            keys_need_look: true,
            paused: false,
            keys: None,
        })
        .insert_resource(EguiGlobalSettings {
            auto_create_primary_context: false,
            ..default()
        })
        .add_plugins(EguiPlugin::default())
        .init_resource::<UiState>()
        .add_systems(Startup, egui_writes_gamma)
        .add_systems(Update, attach_egui);
    register_systems(app);
}

/// egui draws on the scene's camera. The scene's cameras keep stored,
/// gamma-encoded values (`kjk_game::scene`, `encoded_view`): under Classic
/// lighting in an `Rgba8Unorm` texture, which egui's pipeline does not
/// take, and under Enhanced lighting (which the editor uses, `install`) in
/// an HDR `Rgba16Float` one, which it does. A camera of egui's own over the
/// scene kept the strokes of earlier frames on its texture.
pub(crate) fn attach_egui(
    mut commands: Commands,
    cameras: Query<(Entity, Has<PrimaryEguiContext>), With<FlyCamera>>,
) {
    for (camera, attached) in &cameras {
        if !attached {
            commands.entity(camera).insert(PrimaryEguiContext);
        }
    }
}

/// egui's shader as it writes onto the scene's texture: its colour as
/// stored, gamma-encoded, as every camera on the world's target writes
/// (`kjk_game::scene`, `encoded_view`). bevy_egui's own shader turns the
/// colour to linear light last, for a texture that keeps linear values,
/// which left the panels too dark.
/// Pure helper patching bevy_egui's WESL fragment shader so panels write
/// gamma-encoded colours matching kjk's scene render target (finding 85).
pub(crate) fn patch_egui_gamma_shader(source: &str) -> Option<String> {
    const LINEAR: &str = "return vec4<f32>(linear_from_gamma_rgb(color_gamma.rgb), color_gamma.a);";
    if !source.contains(LINEAR) {
        return None;
    }
    Some(source.replace(LINEAR, "return color_gamma;"))
}

pub(crate) fn egui_writes_gamma(mut shaders: ResMut<Assets<bevy::shader::Shader>>) {
    let Some(mut shader) = shaders.get_mut(&bevy_egui::render::EGUI_SHADER_HANDLE) else {
        error!(target: "studio", "egui shader not loaded; panel colours may look too dark");
        return;
    };
    let bevy::shader::Source::Wesl(source) = &shader.source else {
        error!(target: "studio", "egui shader is not WESL; gamma patch did not apply");
        return;
    };
    let Some(patched) = patch_egui_gamma_shader(source) else {
        error!(
            target: "studio",
            "bevy_egui shader changed upstream; gamma patch did not match"
        );
        return;
    };
    let path = shader.path.clone();
    *shader = bevy::shader::Shader::from_wesl(patched, path);
}

/// A panel matched to the level's surface nearest to it
/// (`state::match_surface`): a new one placed from the picker, or the one
/// `edit panel match` named. The drawn scene has the rooms' surfaces.
fn match_pending(mut state: ResMut<EditorState>, primary: kjk_game::scene::PrimaryScene) {
    let Some(scene) = primary.get() else { return };
    if state.pending_match.is_none() {
        return;
    }
    let state = &mut *state;
    let Some(wanted) = state.pending_match.take() else {
        return;
    };
    let (Ok(says) | Err(says)) = state::match_surface(state, scene, wanted);
    // A refused edit has said why already (`EditorState::refuse`).
    if state.messages.last() != Some(&says) {
        state.say(says);
    }
}

/// A click `edit pick` asked for, or the view's, at a point of the window.
fn pick_pending(
    mut state: ResMut<EditorState>,
    primary: kjk_game::scene::PrimaryScene,
    cameras: Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    let Some(scene) = primary.get() else { return };
    let state = &mut *state;
    let Some(point) = state.pending_pick.take() else {
        return;
    };
    let adds = state.pending_pick_adds;
    let (Ok(says) | Err(says)) = pick_at(state, scene, &cameras, point, adds);
    state.say(says);
}

/// Selects what the view shows at `point` of the window, and answers what that
/// is. With `adds`, it joins what is selected already.
pub(crate) fn pick_at(
    state: &mut EditorState,
    scene: &kjk_game::viewer::LoadedScene,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
    point: Vec2,
    adds: bool,
) -> Result<String, String> {
    // A marker under the point is picked first, as the view shows it.
    let marker = cameras.iter().next().and_then(|(camera, eye)| {
        let shown = crate::markers::layout(state, camera, eye);
        crate::markers::under(&shown, egui::pos2(point.x, point.y))
    });
    let picked = match marker {
        Some(target) => Some(target),
        None => {
            let ray = state::ray_at(cameras, point).ok_or("Viewport camera is not ready.")?;
            let floor = state::ground(state, ray);
            state::pick(state, scene, ray, floor)
        }
    };
    state.editor.select(picked, adds);
    Ok(match state.editor.selected {
        Some(target) => format!("Selected {}.", target_label(state, target)),
        None => "Nothing under cursor.".to_string(),
    })
}

/// Selects the thing that a list or a problem asked for
/// ([`UiState::pending_select`]).
pub(crate) fn take_select(
    state: &mut EditorState,
    ui: &mut UiState,
    camera_request: &mut CameraRequest,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    if let Some((target, add, frame)) = ui.pending_select.take() {
        state.editor.select(Some(target), add && !frame);
        if frame {
            frame_selection(state, camera_request, cameras);
        }
    }
}

/// Human-readable label for a selected target (finding 78: never print raw Debug).
pub(crate) fn target_label(state: &EditorState, target: Target) -> String {
    match target {
        Target::Object(kind, index) => match state.editor.entry(kind, index) {
            Some(entry) => {
                let tag = state.tag_of(&entry);
                if tag.is_empty() {
                    format!("{} #{index}", state::kind_name(kind))
                } else {
                    format!("{} \"{tag}\"", state::kind_name(kind))
                }
            }
            None => format!("{} #{index}", state::kind_name(kind)),
        },
        Target::Prop(at) => state
            .editor
            .project
            .area_file
            .props
            .get(at)
            .map_or_else(|| format!("prop #{at}"), |p| format!("prop \"{}\"", p.name)),
        Target::Panel(at) => state.editor.project.area_file.panels.get(at).map_or_else(
            || format!("panel #{at}"),
            |p| format!("panel \"{}\"", p.name),
        ),
        Target::Box(at) => state
            .editor
            .project
            .area_file
            .boxes
            .get(at)
            .map_or_else(|| format!("box #{at}"), |b| format!("box \"{}\"", b.name)),
        Target::Room(at) => format!("room #{at}"),
        Target::Entry => "level entry point".to_string(),
        Target::Light(at) => format!("light #{at}"),
        Target::Fitted(at) => format!("fitted light #{at}"),
        Target::Lamp(at) => format!("lamp #{at}"),
        Target::Effect(at) => format!("effect #{at}"),
        Target::Sun => "area sun".to_string(),
    }
}

pub(crate) fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Creature => "Creatures",
        Kind::Door => "Doors",
        Kind::Placeable => "Placeables",
        Kind::Trigger => "Triggers",
        Kind::Waypoint => "Waypoints",
        Kind::Sound => "Sounds",
        Kind::Encounter => "Encounters",
        Kind::Store => "Stores",
    }
}

/// A camera pose that looks at `point` from a few metres away, from where
/// the camera is now.
pub(crate) fn framing(point: Vec3, eye: Vec3) -> CameraPose {
    let away = (eye - point).normalize_or(Vec3::new(-1.0, 0.0, 0.5).normalize());
    let distance = 4.0;
    let position = point + away * distance;
    let look = (point - position).normalize();
    CameraPose {
        position: position.to_array(),
        yaw: look.y.atan2(look.x).to_degrees(),
        // Rounding can leave the unit vector's Z a hair past 1, straight
        // above or below the point, where `asin` gives no number.
        pitch: look.z.clamp(-1.0, 1.0).asin().to_degrees(),
        fov: None,
    }
}

/// `edit ui ...`: the window's own state set by words, from `--cmds` and
/// from AIs. Words that are none of the window's, or that do not
/// read, are refused with the reason.
pub(crate) fn ui_command(
    state: &mut EditorState,
    ui: &mut UiState,
    words: &[&str],
) -> Result<(), String> {
    match words {
        ["tool", "select"] => ui.tool = Tool::Select,
        ["tool", "move"] => ui.tool = Tool::Move,
        ["tool", "rotate"] => ui.tool = Tool::Rotate,
        ["tool", "scale"] => ui.tool = Tool::Scale,
        ["tool", "measure"] => {
            ui.tool = Tool::Measure;
            ui.measure.clear();
        }
        ["tool", "listen"] => ui.tool = Tool::Listen,
        ["tab", "rooms"] => ui.tab = Tab::Rooms,
        ["tab", "placeables"] => ui.tab = Tab::Placeables,
        ["tab", "creatures"] => ui.tab = Tab::Creatures,
        ["tab", "doors"] => ui.tab = Tab::Doors,
        ["tab", "props"] => ui.tab = Tab::Props,
        ["tab", "kotor-props"] => ui.tab = Tab::KotorProps,
        ["tab", "shapes"] => ui.tab = Tab::Shapes,
        ["tab", "waypoints"] => ui.tab = Tab::Waypoints,
        ["tab", "triggers"] => ui.tab = Tab::Triggers,
        ["tab", "sounds"] => ui.tab = Tab::Sounds,
        ["tab", "stores"] => ui.tab = Tab::Stores,
        ["tab", "encounters"] => ui.tab = Tab::Encounters,
        ["tab", "lights"] => ui.tab = Tab::Lights,
        ["tab", "lamps"] => ui.tab = Tab::Lamps,
        ["tab", "effects"] => ui.tab = Tab::Effects,
        ["levels", on @ ("on" | "off")] => state.show_levels = *on == "on",
        ["search", rest @ ..] => ui.asset_search = rest.join(" "),
        ["elsewhere", on @ ("on" | "off")] => ui.assets_elsewhere = *on == "on",
        ["find", rest @ ..] => ui.outliner_search = rest.join(" "),
        ["snap", on @ ("on" | "off")] => ui.snapping = *on == "on",
        ["blocks", event] => {
            ui.blocks_event = state
                .editor
                .selected
                .map(|target| (target, event.to_string()));
        }
        ["blocks"] => ui.blocks_event = None,
        ["mods"] => {
            let said = crate::test_play::manage_mods(&state.editor.project)?;
            state.say(said);
        }
        ["keys"] => ui.keys_window.open = true,
        ["keys", "off"] => ui.keys_window.open = false,
        ["adventure"] => ui.adventure_open = true,
        ["adventure", "off"] => ui.adventure_open = false,
        ["conversation"] => ui.dialog_open = None,
        ["conversation", name] => {
            ui.dialog_open = Some(name.to_ascii_lowercase());
            ui.dialog_selected = None;
        }
        ["conversation", "select", side, n] => {
            let side = if *side == "reply" {
                studio_core::dialog::Side::Reply
            } else {
                studio_core::dialog::Side::Entry
            };
            let n = (n.parse::<usize>()).map_err(|_| format!("{n}: a line's number"))?;
            ui.dialog_selected = Some((side, n, None));
        }
        ["link", on @ ("on" | "off")] => ui.ai_wanted = Some(*on == "on"),
        ["debug", n] => {
            let n = (n.parse::<usize>()).map_err(|_| format!("{n}: a stop's number"))?;
            ui.debug_at = n.saturating_sub(1);
        }
        ["break", script, line] => {
            let line = (line.parse::<u32>()).map_err(|_| format!("{line}: a line's number"))?;
            let marks = ui
                .breakpoints
                .entry(script.to_ascii_lowercase())
                .or_default();
            if !marks.remove(&line) {
                marks.insert(line);
            }
        }
        ["way_in", module] => ui.way_in_module = Some(module.to_ascii_lowercase()),
        ["way_in", module, arrival] => {
            ui.way_in_module = Some(module.to_ascii_lowercase());
            ui.way_in_arrival = arrival.to_string();
        }
        ["workspace", ws] => {
            ui.workspace = match *ws {
                "scene" => crate::workspace::WorkspaceId::Scene,
                "scripts" => crate::workspace::WorkspaceId::Scripts,
                "agent" => crate::workspace::WorkspaceId::Agent,
                _ => return Err("workspace takes scene, scripts or agent".into()),
            };
        }
        ["problems", on @ ("on" | "off")] => ui.show_problems = *on == "on",
        ["problem", n] => {
            let n =
                (n.parse::<usize>()).map_err(|_| format!("{n} is not the number of a problem."))?;
            crate::problems::go_to(state, ui, n)?;
        }
        ["view"] => ui.viewing = None,
        ["view", script] => {
            let script = script.to_ascii_lowercase();
            if let Some(problem) = studio_core::checks::script_problem(&script) {
                return Err(problem);
            }
            ui.viewing = Some(script);
        }
        ["view", "window", on @ ("on" | "off")] => ui.viewer_window = *on == "on",
        ["view", "tab", tab] => {
            ui.view_tab = match *tab {
                "summary" => ViewTab::Summary,
                "listing" => ViewTab::Listing,
                "try" => ViewTab::Try,
                "debug" => ViewTab::Debug,
                _ => ViewTab::Source,
            }
        }
        words => {
            return crate::file::command(state, &mut ui.file, words).unwrap_or_else(|| {
                Err(format!(
                    "edit ui {}: takes tool, tab, search, elsewhere, find, snap, levels, view, way_in, blocks, adventure, conversation, keys, debug, break, link, file, quit or confirm",
                    words.join(" ")
                ))
            });
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn panels(
    mut contexts: EguiContexts,
    mut state: ResMut<EditorState>,
    mut ui_state: ResMut<UiState>,
    mut controls: ResMut<FlyControls>,
    mut camera_request: ResMut<CameraRequest>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    cameras: Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
    (pictures, films): (Res<console::Pictures>, Res<crate::film::Films>),
    mut char_state: Option<ResMut<crate::character::CharacterState>>,
    mut watcher: Option<ResMut<crate::watch::AssetWatcher>>,
    mut ai: ResMut<crate::ai::Ai>,
) {
    let Ok(ctx) = contexts.ctx_mut() else { return };
    let ctx = ctx.clone();
    let state = &mut *state;
    let ui = &mut *ui_state;
    for words in std::mem::take(&mut state.pending_ui) {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        if let Err(why) = ui_command(state, ui, &words) {
            state.say(why);
        }
    }
    let pointer_now = ctx.pointer_hover_pos();
    let over_view_now = pointer_over_3d_viewport(&ctx, ui.viewport, pointer_now);
    let right_down = buttons
        .as_ref()
        .is_some_and(|buttons| buttons.pressed(MouseButton::Right));
    let right_just_pressed = buttons
        .as_ref()
        .is_some_and(|buttons| buttons.just_pressed(MouseButton::Right));
    // Viewer mode draws the view over the whole window, whatever the
    // workspace.
    let has_view = state.viewer || crate::workspace::active(ui.workspace).uses_viewport();
    // Only enter fly-look when right-click starts inside the 3D viewport and
    // not over a floating egui layer; keep it active until released.
    if right_just_pressed && has_view && over_view_now {
        ui.looking_in_view = true;
    } else if !right_down || !has_view {
        ui.looking_in_view = false;
    }
    let looking = ui.looking_in_view;
    // A picture of the view alone is being taken: no panel is drawn over
    // it for these frames.
    if crate::picture::panels_hidden(&mut state.panels, &pictures) || films.busy() {
        ctx.request_repaint();
        return;
    }
    // The fonts are loaded for the first frame that draws a panel, so a
    // run that only takes a picture of the view never loads them.
    if !crate::theme::ready(&ctx) {
        return;
    }

    // The panels show AI access. It goes back at the end of this system.
    std::mem::swap(&mut ui.ai, &mut *ai);
    let mut root = egui::Ui::new(
        ctx.clone(),
        "editor".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    let taken = |ui: &UiState| {
        ui.keys_window.catching()
            || ui.file.asks()
            || ui.file.new_map.is_some()
            || ui.file.closed.is_some()
            || ui.show_picker_overlay
    };
    let elsewhere = taken(ui);
    ui.in_mode = ui.drawing.is_some() || ui.spawning.is_some() || ui.placing_link.is_some();
    // F5 triggers an immediate live asset hot-reload anywhere in Studio.
    if keys.as_ref().is_some_and(|k| k.just_pressed(KeyCode::F5)) {
        state.manual_reload_requested = true;
    }
    if state.viewer {
        crate::viewport::bare(&mut root, state, ui);
        if let Some(cs) = char_state.as_deref_mut() {
            cs.pointer_in_viewport = true;
        }
    } else if let Some(cs) = char_state.as_deref_mut() {
        crate::character::character_panel(&mut root, state, ui, cs, watcher.as_deref_mut());
    } else {
        toolbar(&mut root, state, ui);
        crate::problems::panel(&mut root, state, ui);
        crate::workspace::active(ui.workspace).show(
            &mut root,
            &ctx,
            state,
            ui,
            &cameras,
            &mut camera_request,
            looking,
        );
    }
    crate::workspace::picker_overlay(&ctx, state, ui);
    crate::problems::file_window(&ctx, state, ui);
    crate::file::dialogs(&ctx, state, &mut ui.file);
    recovery_window(&ctx, state);
    crate::keys::window(&ctx, state, &mut ui.keys_window, keys.as_deref());
    let elsewhere = elsewhere || taken(ui);
    // The keys file, changed by hand, is read again. The camera flies by
    // its keys.
    let mut heard = Vec::new();
    state.keys.follow_file(&mut |said| heard.push(said));
    for said in heard {
        state.say(said);
    }
    let fly = crate::keys::fly_keys(&state.keys.map);
    if controls.keys.as_ref() != Some(&fly) {
        controls.keys = Some(fly);
    }
    // The texts the fields took come first: a field left by a click on a
    // button has its text set before the button's command runs.
    state::take_typed(state, std::mem::take(&mut ui.typed_texts));
    // The buttons' commands, run as their keys run them, in the order
    // the panels asked for them.
    for command in std::mem::take(&mut state.pending_commands) {
        let words: Vec<&str> = command.split_whitespace().collect();
        if state.character_mode && crate::character::queues(&words) {
            state
                .pending_char_commands
                .push(words.iter().map(|w| (*w).to_string()).collect());
        } else {
            state::run(state, &words, &cameras);
        }
    }
    // Objects copied go to the window's clipboard; a copy pasted there
    // (Ctrl+V, with no field being typed in) is pasted where the view looks.
    if let Some(text) = state.copied.take() {
        ctx.copy_text(text);
    }
    if !elsewhere && !ctx.egui_wants_keyboard_input() {
        // Character Studio: Ctrl+Shift+C copies a KJK-REPRO/1 snapshot to clipboard.
        if state.character_mode
            && let Some(cs) = char_state.as_deref_mut()
            && ctx
                .input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::C))
        {
            let line = crate::repro::format_repro(cs);
            ctx.copy_text(line);
            cs.repro_copied_at = Some(std::time::Instant::now());
            state.say("Copied KJK-REPRO/1 snapshot to clipboard.");
        }
        let pasted = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            })
        });
        if let Some(text) = pasted {
            let trimmed = text.trim().trim_matches('`').trim_matches('"').trim();
            if state.character_mode && trimmed.starts_with(crate::repro::REPRO_HEADER) {
                state
                    .pending_commands
                    .push(format!("repro apply {trimmed}"));
            } else if text.starts_with(studio_core::clip::HEAD)
                && let Err(why) = state::paste(state, &text, &cameras)
            {
                state.say(why);
            }
        }
    }
    // The selection copied as text for an AI.
    if std::mem::take(&mut ui.copy_asked) {
        ctx.copy_text(crate::agent::selection_text(state, &cameras));
        state.say(match state.editor.selected {
            Some(_) => "Copied selection context to clipboard.",
            None => "Copied level and camera context to clipboard.",
        });
    }
    std::mem::swap(&mut ui.ai, &mut *ai);

    // The keys, when no text field has them and the camera is not flying.
    let typing = ctx.egui_wants_keyboard_input();
    // Finding 52: only allow FlyControls while right-click fly-look began inside
    // the 3D viewport (never over panels) and no dialog/text field owns input.
    controls.paused = typing || elsewhere || !has_view || !ui.looking_in_view;
    if let Some(keys) = keys
        && !typing
        && !looking
        && !elsewhere
    {
        shortcuts(state, ui, &ctx, &keys, &mut camera_request, &cameras);
    }
}

pub(crate) fn shortcuts(
    state: &mut EditorState,
    ui: &mut UiState,
    ctx: &egui::Context,
    keys: &ButtonInput<KeyCode>,
    camera_request: &mut CameraRequest,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    use crate::keys::{Action, Place};
    // The keys file says which keys do what (`keys`).
    for action in state.keys.map.pressed(Place::View, ctx, keys) {
        let command: &[&str] = match action {
            Action::SelectTool => {
                ui.tool = Tool::Select;
                &[]
            }
            Action::MoveTool => {
                ui.tool = Tool::Move;
                &[]
            }
            Action::RotateTool => {
                ui.tool = Tool::Rotate;
                &[]
            }
            Action::ScaleTool => {
                ui.tool = Tool::Scale;
                &[]
            }
            Action::Frame => {
                frame_selection(state, camera_request, cameras);
                &[]
            }
            Action::Delete => &["delete"],
            Action::Duplicate => &["duplicate"],
            Action::DropToFloor => &["drop"],
            Action::SelectAll => {
                select_everything(state);
                &[]
            }
            // Escape and Enter end a mode of the view (`UiState::in_mode`)
            // and do nothing else in that frame. They ran here too: Escape
            // also took the selection away, and Enter at the end of an
            // outline also placed the asset picked in the picker.
            Action::SelectNone => {
                if !ui.in_mode {
                    state.editor.select(None, false);
                }
                &[]
            }
            Action::Undo | Action::Redo if state.character_mode => {
                let step = if action == Action::Undo {
                    "undo"
                } else {
                    "redo"
                };
                (state.pending_char_commands).push(vec!["character".into(), step.into()]);
                &[]
            }
            Action::Undo => &["undo"],
            Action::Redo => &["redo"],
            Action::Save => &["save"],
            Action::Copy => &["copy"],
            Action::CopyForAgent => {
                ui.copy_asked = true;
                &[]
            }
            Action::PlacePicked => {
                if !ui.in_mode
                    && let Some(asset) = ui.picked.clone()
                {
                    let at = state::place_point(state, cameras);
                    crate::assets::place(state, &asset, at, ui.snapping);
                }
                &[]
            }
            Action::ShowCollision => {
                state.show_collision = !state.show_collision;
                &[]
            }
            Action::ShowEcho => {
                state.show_echo = !state.show_echo;
                &[]
            }
            Action::ShowNav => {
                state.show_nav = !state.show_nav;
                &[]
            }
            Action::Viewer => &["viewer", "toggle"],
            Action::ShowLights => {
                state.show_lights = !state.show_lights;
                &[]
            }
            Action::Play => &["play"],
            Action::PlayHere => &["play", "here"],
            Action::Walk => &["walk"],
            Action::Audit => &["audit"],
            // The fly keys work while the right mouse button is held, and
            // the conversation's keys in its window.
            Action::FlyForward
            | Action::FlyBack
            | Action::FlyLeft
            | Action::FlyRight
            | Action::FlyDown
            | Action::FlyUp
            | Action::FlyFaster
            | Action::TalkNext
            | Action::TalkBeside => &[],
        };
        if !command.is_empty() {
            state::run(state, command, cameras);
        }
    }
}

/// Selects every object, prop, collision box and lamp of the level, and
/// every room of a new map.
pub(crate) fn select_everything(state: &mut EditorState) {
    let mut all: Vec<Target> = (state.editor.entries().iter())
        .map(|entry| Target::Object(entry.kind, entry.index))
        .collect();
    let area = &state.editor.project.area_file;
    all.extend((0..area.props.len()).map(Target::Prop));
    all.extend((0..area.panels.len()).map(Target::Panel));
    all.extend((0..area.boxes.len()).map(Target::Box));
    all.extend((0..area.lamps.len()).map(Target::Lamp));
    all.extend((0..area.effects.len()).map(Target::Effect));
    let rooms = (state.editor.project.map.as_ref()).map_or(0, |map| map.rooms.len());
    all.extend((0..rooms).map(Target::Room));
    state.say(format!("{} selected", all.len()));
    state.editor.select_all(all);
}

pub(crate) fn frame_selection(
    state: &EditorState,
    camera_request: &mut CameraRequest,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    let Some(target) = state.editor.selected else {
        return;
    };
    let Some((position, _)) = state.editor.placement(target) else {
        return;
    };
    let Some((_, eye)) = cameras.iter().next() else {
        return;
    };
    let eye = game_to_bevy().inverse() * eye.translation();
    camera_request.0 = Some(framing(Vec3::from_array(position) + Vec3::Z, eye));
}

pub(crate) fn toolbar(root: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    // The menu bar: the menus, then the project's name and the AI access box
    // on the right.
    egui::Panel::top("menus")
        .frame(
            egui::Frame::new()
                .fill(crate::theme::GROUND)
                .inner_margin(egui::Margin::symmetric(8, 4)),
        )
        .show(root, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                crate::file::menu(ui, state, ui_state);
                edit_menu(ui, state, ui_state);
                view_menu(ui, state, ui_state);
                crate::lighting::lighting_menu(ui, state);
                markers_menu(ui, state);
                crate::test_play::menu(ui, state, ui_state);
                crate::scripts_ws::scripts_menu(ui, state, ui_state);
                crate::conversations::conversations_menu(ui, state, ui_state);
                ui.separator();
                crate::workspace::switcher_bar(ui, state, ui_state);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(on) = crate::agent_ws::access_box(ui, ui_state.ai.on()) {
                        ui_state.ai_wanted = Some(on);
                    }
                    ui.separator();
                    let project = &state.editor.project;
                    // Everything that is not saved (`EditorState::unsaved`):
                    // the level's edits, a script changed in the viewer, and
                    // lighting rules a save could not write.
                    if state.unsaved() {
                        ui.label(egui::RichText::new("Unsaved").color(crate::theme::WARN));
                    }
                    ui.label(
                        egui::RichText::new(format!("{} {}", project.game, project.module))
                            .color(crate::theme::INK_MUTED),
                    );
                    ui.label(egui::RichText::new(&project.name).strong());
                });
            });
        });
    // The tool row: the tools and snapping on the left, then Undo and Redo,
    // and Save, Audit, the play lighting, Play here and Play on the right.
    egui::Panel::top("toolbar")
        .frame(
            egui::Frame::new()
                .fill(crate::theme::SURFACE)
                .inner_margin(egui::Margin::symmetric(8, 6)),
        )
        .show(root, |ui| {
            ui.horizontal(|ui| {
                use crate::keys::Action;
                for (tool, label, action) in [
                    (Tool::Select, "Select", Action::SelectTool),
                    (Tool::Move, "Move", Action::MoveTool),
                    (Tool::Rotate, "Rotate", Action::RotateTool),
                    (Tool::Scale, "Scale", Action::ScaleTool),
                ] {
                    let key = state.keys.map.say(action);
                    let tip = if key.is_empty() {
                        label.to_string()
                    } else {
                        format!("{label} ({key})")
                    };
                    ui.selectable_value(&mut ui_state.tool, tool, label)
                        .on_hover_text(tip);
                }
                if ui
                    .selectable_value(&mut ui_state.tool, Tool::Measure, "Measure")
                    .on_hover_text(
                        "Click two points to measure distance. Click a third time to reset.",
                    )
                    .clicked()
                {
                    ui_state.measure.clear();
                }
                ui.selectable_value(&mut ui_state.tool, Tool::Listen, "Listen")
                    .on_hover_text(
                        "Click or drag to put a listener in the level, and see how a sound reaches them.",
                    );
                ui.separator();
                ui.checkbox(&mut ui_state.snapping, "Snap");
                ui.add_enabled(
                    ui_state.snapping,
                    egui::DragValue::new(&mut ui_state.snap_distance)
                        .range(0.01..=10.0)
                        .speed(0.01)
                        .suffix(" m"),
                );
                ui.add_enabled(
                    ui_state.snapping,
                    egui::DragValue::new(&mut ui_state.snap_angle)
                        .range(1.0..=90.0)
                        .speed(0.5)
                        .suffix("°"),
                );
                ui.separator();
                let undo_key = state.keys.map.say(Action::Undo);
                let redo_key = state.keys.map.say(Action::Redo);
                if ui
                    .add_enabled(state.editor.undo_depth() > 0, egui::Button::new("Undo"))
                    .on_hover_text(if undo_key.is_empty() {
                        "Undo".to_string()
                    } else {
                        undo_key
                    })
                    .clicked()
                    && let Err(why) = state::undo(state)
                {
                    state.say(why);
                }
                if ui
                    .add_enabled(state.editor.redo_depth() > 0, egui::Button::new("Redo"))
                    .on_hover_text(if redo_key.is_empty() {
                        "Redo".to_string()
                    } else {
                        redo_key
                    })
                    .clicked()
                    && let Err(why) = state::redo(state)
                {
                    state.say(why);
                }
                if let Some(job) = &state.bake_job {
                    ui.separator();
                    ui.spinner();
                    ui.label(
                        egui::RichText::new(format!(
                            "Baking {} ({} s): {}",
                            job.label,
                            job.started.elapsed().as_secs(),
                            job.status
                        ))
                        .color(crate::theme::INK_MUTED),
                    );
                }
                if let Some((started, _)) = &state.audit_job {
                    ui.separator();
                    ui.spinner();
                    ui.label(
                        egui::RichText::new(format!(
                            "Auditing ({} s)",
                            started.elapsed().as_secs()
                        ))
                        .color(crate::theme::INK_MUTED),
                    );
                }
                let fmt_tip = |text: &str, action: Action| {
                    let key = state.keys.map.say(action);
                    if key.is_empty() {
                        text.to_string()
                    } else {
                        format!("{text} ({key})")
                    }
                };
                let play_tip = fmt_tip("Save and play the project in kjk", Action::Play);
                let play_here_tip = fmt_tip(
                    "Save and play from the floor point under camera center",
                    Action::PlayHere,
                );
                let audit_tip = fmt_tip(
                    "Save and run containment audit to find collision leaks",
                    Action::Audit,
                );
                let save_key = state.keys.map.say(Action::Save);
                let save_tip = if save_key.is_empty() {
                    "Save project".to_string()
                } else {
                    save_key
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(crate::theme::primary_button("Play"))
                        .on_hover_text(&play_tip)
                        .clicked()
                    {
                        state.pending_commands.push("play".to_string());
                    }
                    if ui
                        .button("Play here")
                        .on_hover_text(&play_here_tip)
                        .clicked()
                    {
                        state.pending_commands.push("play here".to_string());
                    }
                    crate::lighting::play_lighting_menu(ui, state);
                    ui.separator();
                    if ui
                        .add_enabled(state.setup.tools, egui::Button::new("Audit"))
                        .on_hover_text(&audit_tip)
                        .on_disabled_hover_text(crate::state::NO_TOOLS)
                        .clicked()
                    {
                        state.pending_commands.push("audit".to_string());
                    }
                    if ui.button("Save").on_hover_text(&save_tip).clicked() {
                        state.pending_commands.push("save".to_string());
                    }
                });
            });
        });
}

/// The Edit menu: Undo, Redo and Copy context.
pub(crate) fn edit_menu(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    use crate::keys::Action;
    ui.menu_button("Edit", |ui| {
        if ui
            .add_enabled(
                state.editor.undo_depth() > 0,
                egui::Button::new("Undo").shortcut_text(state.keys.map.say(Action::Undo)),
            )
            .clicked()
        {
            if let Err(why) = state::undo(state) {
                state.say(why);
            }
            ui.close();
        }
        if ui
            .add_enabled(
                state.editor.redo_depth() > 0,
                egui::Button::new("Redo").shortcut_text(state.keys.map.say(Action::Redo)),
            )
            .clicked()
        {
            if let Err(why) = state::redo(state) {
                state.say(why);
            }
            ui.close();
        }
        ui.separator();
        if ui
            .add(
                egui::Button::new("Copy context")
                    .shortcut_text(state.keys.map.say(Action::CopyForAgent)),
            )
            .on_hover_text(
                "Copy selected object (or level) and camera state as text for an AI agent.",
            )
            .clicked()
        {
            ui_state.copy_asked = true;
            ui.close();
        }
    });
}

/// The View menu: the collision, navmesh, room echo and sound map overlays,
/// and the Items and quests window.
pub(crate) fn view_menu(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    ui.menu_button("View", |ui| {
        ui.checkbox(&mut state.show_collision, "Collision (F2)")
            .on_hover_text(
                "Toggle collision overlay: green = walkable, orange = solid, blue = edge walls.",
            );
        ui.checkbox(&mut state.show_nav, "Nav (F3)").on_hover_text(
            "Toggle navmesh overlay: colors = islands, red = blocked, purple = \
             doors/placeables.",
        );
        ui.checkbox(&mut state.show_echo, "Room echo (F8)")
            .on_hover_text("Color each room's floor by how the room echoes.");
        ui.checkbox(&mut state.show_carry, "Sound map")
            .on_hover_text("Color the floor by how loud the selected sound is there.");
        ui.separator();
        ui.checkbox(&mut ui_state.adventure_open, "Items & quests")
            .on_hover_text("Create and edit custom items and quests for this project.");
    });
}

pub(crate) fn messages(ui: &mut egui::Ui, state: &EditorState) {
    if state.show_nav
        && let Some(nav) = &state.nav_facts
    {
        ui.separator();
        ui.label(egui::RichText::new("Navigation").strong());
        ui.label(format!(
            "{} faces in {} islands, {} portals.",
            nav.faces, nav.islands, nav.portals
        ));
        if nav.entry_off {
            ui.label("Entry point is not on the navmesh.");
        }
        ui.label(if nav.apart == 0 {
            format!("All faces reachable from {}.", nav.from)
        } else {
            format!("{} faces unreachable on foot from {}.", nav.apart, nav.from)
        });
        if nav.by_links > 0 {
            ui.label(format!(
                "{} of those reachable via nav links.",
                nav.by_links
            ));
        }
    }
    ui.separator();
    ui.label(egui::RichText::new("Messages").strong());
    for message in state.messages.iter().rev().take(6) {
        ui.label(egui::RichText::new(message).small());
    }
    let reaches: Vec<&String> = state
        .audit
        .iter()
        .filter(|line| {
            let line = line.trim_start();
            ["walk ", "jump ", "force ", "leaks"]
                .iter()
                .any(|word| line.starts_with(word))
        })
        .collect();
    if !reaches.is_empty() {
        ui.label(egui::RichText::new("Containment audit").strong());
        for line in reaches {
            ui.label(egui::RichText::new(line.trim()).small().monospace());
        }
    }
}

/// The toolbar's Lighting menu: how the view lights the rooms, which bake
/// the Baked view shows, whether the lights are drawn, and walk mode.
/// The Markers menu: which kinds of object show their markers and labels
/// over the view. A hidden kind still shows what is selected of it.
pub(crate) fn markers_menu(ui: &mut egui::Ui, state: &mut EditorState) {
    let label = if state.hidden.is_empty() {
        "Markers".to_string()
    } else {
        format!("Markers ({} hidden)", state.hidden.len())
    };
    ui.menu_button(label, |ui| {
        ui.label(egui::RichText::new("Toggle viewport icons and labels:").small());
        for kind in Kind::ALL {
            let mut shown = !state.hidden.contains(&kind);
            if ui.checkbox(&mut shown, kind_label(kind)).changed() {
                state.hidden.retain(|hidden| *hidden != kind);
                if !shown {
                    state.hidden.push(kind);
                }
            }
        }
        ui.separator();
        if ui.button("Show all").clicked() {
            state.hidden.clear();
        }
        if ui.button("Hide all").clicked() {
            state.hidden = Kind::ALL.to_vec();
        }
    });
}

/// The window that offers the work an editor that did not close left
/// (`recover`): to take it, or to discard it.
pub(crate) fn recovery_window(ctx: &egui::Context, state: &mut EditorState) {
    let Some(folder) = state.recovery.clone() else {
        return;
    };
    let mut command = None;
    egui::Window::new("Recover unsaved changes")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_TOP, [0.0, 48.0])
        .show(ctx, |ui| {
            ui.label(format!(
                "Project \"{}\" closed unexpectedly. An autosave recovery copy was found ({}).",
                state.editor.project.name,
                state.recovery_said(&folder)
            ));
            ui.label(
                egui::RichText::new(
                    "Recover loads it as a single undoable step. Your saved project is untouched \
                     until you save.",
                )
                .small(),
            );
            ui.horizontal(|ui| {
                if ui.button("Recover").clicked() {
                    command = Some("recover");
                }
                if ui.button("Discard").clicked() {
                    command = Some("recover discard");
                }
            });
        });
    if let Some(command) = command {
        state.pending_commands.push(command.to_string());
    }
}
